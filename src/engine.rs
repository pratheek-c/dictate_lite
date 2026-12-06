//! Dictation engine: owns the recorder, the request thread, and the state machine.
//!
//! Everything here runs on native threads, never inside the Dioxus runtime, so
//! the webview stays at ~0% CPU while idle. The UI talks to it through two
//! channels:
//!
//! * [`EngineHandle`] — commands from UI → engine
//! * [`EngineEvent`] — status pushes from engine → UI
//!
//! Network work always happens on its own thread, so a slow endpoint can never
//! block the hotkey, `Cancel`, or a settings update.

use crate::audio::Recorder;
use crate::cartesia::CartesiaSession;
use crate::format::finish_transcript;
use crate::hotkey::{command_for_hotkey, Action, HotkeyState};
use crate::inject;
use crate::settings::Settings;
use crate::transcribe::{
    list_models_blocking, prewarm_connection, transcribe_blocking, TranscribeError,
};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

/// Snapshot of the engine state, used to render the overlay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// Mic closed, waiting for the hotkey.
    Idle,
    /// Hotkey pressed, mic still warming up.
    Starting,
    /// Actively recording.
    Recording,
    /// Audio captured, waiting on the API.
    Transcribing,
}

/// Message the engine sends to the UI.
#[derive(Debug, Clone)]
pub enum EngineEvent {
    Status(Status),
    /// A finished, cleaned transcript.
    Transcript {
        text: String,
        elapsed_ms: u64,
        /// False when the text landed on the clipboard but could not be pasted.
        pasted: bool,
    },
    /// Something went wrong; the string is user-facing.
    Error(String),
    /// Models fetched from the endpoint.
    Models(Vec<String>),
    /// Model fetch failed.
    ModelsError(String),
    /// A secondary launch signaled us to show and focus the main window.
    ShowWindow,
}

/// Command the UI (or the hotkey detector) sends to the engine.
#[derive(Debug, Clone)]
pub enum Command {
    /// Apply new settings.
    Update(Settings),
    /// Global hotkey edge.
    Hotkey(HotkeyState),
    /// Start/stop in one call (UI buttons).
    Toggle,
    /// Stop and transcribe.
    StopRecording,
    /// Abort an in-progress recording or request without transcribing.
    Cancel,
    /// Fetch the model list using the current settings.
    FetchModels,
}

/// Public handle the UI holds. Cheap to clone (Sender + atomic level meter).
#[derive(Clone)]
pub struct EngineHandle {
    tx: Sender<Command>,
    audio_level: Arc<AtomicU32>,
}

impl PartialEq for EngineHandle {
    fn eq(&self, _other: &Self) -> bool {
        // All handles point at the same engine, so they are interchangeable.
        true
    }
}

impl EngineHandle {
    /// Send a command; ignore if the engine has shut down.
    pub fn send(&self, cmd: Command) {
        let _ = self.tx.send(cmd);
    }

    /// Current normalized microphone RMS level (`0.0..=1.0`).
    pub fn audio_level(&self) -> f32 {
        f32::from_bits(self.audio_level.load(Ordering::Relaxed))
    }

    /// Raw atomic cell so the floating overlay can read live audio level directly.
    pub fn audio_level_cell(&self) -> Arc<AtomicU32> {
        self.audio_level.clone()
    }
}

/// What is currently held in the "active" slot while dictation is in progress.
///
/// Each variant carries the settings that were in force when recording started,
/// so editing settings mid-recording cannot redirect audio to another provider.
enum Active {
    Recording {
        recorder: Recorder,
        settings: Settings,
    },
    RecordingCartesia {
        recorder: Recorder,
        session: CartesiaSession,
        settings: Settings,
    },
}

/// A transcribe request running on its own thread.
struct Job {
    cancel: Arc<AtomicBool>,
    rx: Receiver<Result<String, TranscribeError>>,
    started: Instant,
    settings: Settings,
}

/// Spin up the engine. Returns the handle plus a receiver the UI drains.
pub fn start(initial: Settings) -> (EngineHandle, Receiver<EngineEvent>) {
    let (cmd_tx, cmd_rx) = mpsc::channel();
    let (evt_tx, evt_rx) = mpsc::channel();

    let audio_level = Arc::new(AtomicU32::new(0.0f32.to_bits()));
    let handle = EngineHandle {
        tx: cmd_tx,
        audio_level: audio_level.clone(),
    };

    if let Err(e) = thread::Builder::new()
        .name("dictate-worker".into())
        .spawn(move || worker_loop(initial, audio_level, cmd_rx, evt_tx))
    {
        // Never abort the process over a thread spawn: the UI can still explain.
        crate::dlog!("[engine] could not start worker thread: {e}");
    }

    (handle, evt_rx)
}

struct Worker {
    settings: Settings,
    level: Arc<AtomicU32>,
    active: Option<Active>,
    job: Option<Job>,
    evt: Sender<EngineEvent>,
}

impl Worker {
    fn emit(&self, event: EngineEvent) {
        let _ = self.evt.send(event);
    }

    fn status(&self, status: Status) {
        self.emit(EngineEvent::Status(status));
    }

    fn error(&self, message: impl Into<String>) {
        self.emit(EngineEvent::Error(message.into()));
    }

    /// Error sink handed to the audio stream so a dead microphone is visible.
    fn audio_error_sink(&self) -> impl Fn(String) + Send + 'static {
        let evt = self.evt.clone();
        move |message| {
            let _ = evt.send(EngineEvent::Error(message));
        }
    }

    fn handle(&mut self, cmd: Command) {
        match cmd {
            Command::Update(new) => self.settings = new,
            Command::Hotkey(state) => {
                if let Some(action) = command_for_hotkey(self.settings.hotkey_mode, state) {
                    crate::dlog!("[hotkey] {state:?} -> {action:?}");
                    match action {
                        Action::Toggle => self.toggle(),
                        Action::Start => self.start(),
                        Action::Stop => self.stop(),
                    }
                }
            }
            Command::Toggle => self.toggle(),
            Command::StopRecording => self.stop(),
            Command::Cancel => self.cancel(),
            Command::FetchModels => self.fetch_models(),
        }
    }

    /// Tap semantics: stop if recording, start if free, ignore while a request
    /// is in flight (so a queued press cannot resurrect a stale recording).
    fn toggle(&mut self) {
        if self.active.is_some() {
            self.stop();
        } else if self.job.is_none() {
            self.start();
        }
    }

    fn start(&mut self) {
        if self.active.is_some() || self.job.is_some() {
            return;
        }
        if !self.settings.is_configured() {
            self.error("Configure your Base URL and Model in Settings first");
            return;
        }

        let settings = self.settings.clone();
        self.status(Status::Starting);

        if settings.is_cartesia_ws() {
            let (chunk_tx, chunk_rx) = mpsc::channel();
            let on_error = self.audio_error_sink();
            match Recorder::start_streaming(self.level.clone(), chunk_tx, on_error) {
                Ok(recorder) => {
                    let rate = recorder.sample_rate();
                    crate::dlog!("[audio] streaming recording started (Cartesia WS @ {rate}Hz)");
                    let session = CartesiaSession::start(settings.clone(), rate, chunk_rx);
                    self.active = Some(Active::RecordingCartesia {
                        recorder,
                        session,
                        settings,
                    });
                    self.status(Status::Recording);
                }
                Err(e) => {
                    crate::dlog!("[audio] streaming recorder failed: {e}");
                    self.status(Status::Idle);
                    self.error(e);
                }
            }
            return;
        }

        let on_error = self.audio_error_sink();
        match Recorder::start(self.level.clone(), on_error) {
            Ok(recorder) => {
                crate::dlog!("[audio] recording started");
                prewarm_connection(&settings);
                self.active = Some(Active::Recording { recorder, settings });
                self.status(Status::Recording);
            }
            Err(e) => {
                crate::dlog!("[audio] recorder failed: {e}");
                self.status(Status::Idle);
                self.error(e);
            }
        }
    }

    fn stop(&mut self) {
        let Some(active) = self.active.take() else {
            return;
        };
        self.status(Status::Transcribing);

        match active {
            Active::Recording { recorder, settings } => {
                let wav = match recorder.finish() {
                    Ok(wav) => wav,
                    Err(e) => {
                        self.status(Status::Idle);
                        self.error(e);
                        return;
                    }
                };
                let cancel = Arc::new(AtomicBool::new(false));
                self.spawn_job(settings.clone(), cancel, move || {
                    transcribe_blocking(&settings, wav)
                });
            }
            Active::RecordingCartesia {
                recorder,
                session,
                settings,
            } => {
                recorder.finish_streaming();
                let cancel = session.cancel_flag();
                self.spawn_job(settings, cancel, move || session.finish());
            }
        }
    }

    fn cancel(&mut self) {
        if let Some(active) = self.active.take() {
            match active {
                Active::Recording { recorder, .. } => recorder.cancel(),
                Active::RecordingCartesia {
                    recorder, session, ..
                } => {
                    recorder.cancel();
                    session.cancel_flag().store(true, Ordering::Relaxed);
                }
            }
            self.status(Status::Idle);
        }
        if let Some(job) = self.job.take() {
            // The thread cannot be interrupted mid-request; it is abandoned and
            // its result is dropped when it eventually finishes.
            job.cancel.store(true, Ordering::Relaxed);
            self.status(Status::Idle);
        }
    }

    fn spawn_job<F>(&mut self, settings: Settings, cancel: Arc<AtomicBool>, work: F)
    where
        F: FnOnce() -> Result<String, TranscribeError> + Send + 'static,
    {
        let (tx, rx) = mpsc::channel();
        let spawned = thread::Builder::new()
            .name("dictate-request".into())
            .spawn(move || {
                let result = work();
                let _ = tx.send(result);
            });

        match spawned {
            Ok(_) => {
                self.job = Some(Job {
                    cancel,
                    rx,
                    started: Instant::now(),
                    settings,
                });
            }
            Err(e) => {
                crate::dlog!("[engine] could not start request thread: {e}");
                self.status(Status::Idle);
                self.error("could not start the transcription request");
            }
        }
    }

    /// Returns true when the job finished and was consumed.
    fn poll_job(&mut self) -> bool {
        let Some(job) = self.job.as_ref() else {
            return false;
        };
        match job.rx.try_recv() {
            Ok(result) => {
                let Some(job) = self.job.take() else {
                    return false;
                };
                self.complete(result, &job.settings, job.started);
                true
            }
            Err(TryRecvError::Empty) => false,
            Err(TryRecvError::Disconnected) => {
                // The thread vanished without reporting (panic/abort path).
                self.job = None;
                self.status(Status::Idle);
                self.error("transcription stopped unexpectedly — try again");
                true
            }
        }
    }

    fn complete(
        &mut self,
        result: Result<String, TranscribeError>,
        settings: &Settings,
        started: Instant,
    ) {
        match result {
            Ok(raw) => {
                let elapsed_ms = started.elapsed().as_millis() as u64;
                let text = finish_transcript(&raw, settings.clean_filler, settings.smart_format);
                if text.is_empty() {
                    self.error("Nothing to insert after cleaning transcript");
                } else {
                    // Inject first so the reported outcome matches reality.
                    let pasted = inject::insert_text(&text);
                    self.emit(EngineEvent::Transcript {
                        text,
                        elapsed_ms,
                        pasted: pasted.is_ok(),
                    });
                    if let Err(e) = pasted {
                        self.error(e);
                    }
                }
            }
            Err(e) => self.error(e.to_string()),
        }
        self.status(Status::Idle);
    }

    fn fetch_models(&self) {
        let settings = self.settings.clone();
        let evt = self.evt.clone();
        let spawned = thread::Builder::new()
            .name("dictate-models".into())
            .spawn(move || match list_models_blocking(&settings) {
                Ok(models) => {
                    let _ = evt.send(EngineEvent::Models(models));
                }
                Err(e) => {
                    let _ = evt.send(EngineEvent::ModelsError(e));
                }
            });
        if let Err(e) = spawned {
            crate::dlog!("[engine] could not start model fetch: {e}");
            self.error("could not start the model request");
        }
    }
}

/// Worker thread: serializes commands, never blocks on the network.
fn worker_loop(
    initial: Settings,
    level: Arc<AtomicU32>,
    cmd_rx: Receiver<Command>,
    evt_tx: Sender<EngineEvent>,
) {
    let mut worker = Worker {
        settings: initial,
        level,
        active: None,
        job: None,
        evt: evt_tx,
    };

    loop {
        if worker.poll_job() {
            continue;
        }
        // While a request is in flight, wake up regularly so a finished job is
        // reported promptly without polling at full speed.
        let timeout = if worker.job.is_some() {
            Duration::from_millis(20)
        } else {
            Duration::from_secs(3600)
        };
        match cmd_rx.recv_timeout(timeout) {
            Ok(cmd) => worker.handle(cmd),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tap_mode_toggle_maps_to_hotkey_actions() {
        use crate::settings::HotkeyMode;
        assert_eq!(
            command_for_hotkey(HotkeyMode::Tap, HotkeyState::Pressed),
            Some(Action::Toggle)
        );
        assert_eq!(
            command_for_hotkey(HotkeyMode::Hold, HotkeyState::Released),
            Some(Action::Stop)
        );
    }

    #[test]
    fn status_is_comparable_for_the_ui() {
        assert_eq!(Status::Idle, Status::Idle);
        assert_ne!(Status::Recording, Status::Transcribing);
    }
}
