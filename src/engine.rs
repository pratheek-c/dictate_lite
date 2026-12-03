//! Dictation engine: owns the hotkey listener, the recorder, and a worker that
//! transcribes and injects text.
//!
//! Everything here runs on native threads, never inside the Dioxus runtime, so
//! the webview stays at ~0% CPU while idle. The UI talks to it through two
//! channels:
//!
//! * [`EngineHandle`] — commands from UI → engine
//! * [`EngineEvent`] — status pushes from engine → UI

use crate::audio::Recorder;
use crate::format::finish_transcript;
use crate::inject;
use crate::settings::{HotkeyMode, Settings};
use crate::transcribe::{list_models_blocking, prewarm_connection, transcribe_blocking};
use global_hotkey::HotKeyState;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Instant;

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
    /// A finished, cleaned transcript ready to show and inject.
    Transcript { text: String, elapsed_ms: u64 },
    /// Something went wrong; the string is user-facing.
    Error(String),
    /// Models fetched from the endpoint.
    Models(Vec<String>),
    /// Model fetch failed.
    ModelsError(String),
}

/// Command the UI sends to the engine.
#[derive(Debug, Clone)]
pub enum Command {
    /// Apply new settings.
    Update(Settings),
    /// Hotkey toggled (tap mode) or pushed in from the UI button.
    Toggle,
    /// Push-to-talk: start recording.
    StartRecording,
    /// Push-to-talk: stop and transcribe.
    StopRecording,
    /// Abort an in-progress recording without transcribing.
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
enum Active {
    Starting,
    Recording(Recorder),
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
    let shared = Arc::new(Shared::new(initial, audio_level));

    // Worker owns the recorder and the blocking API calls.
    {
        let shared = shared.clone();
        let evt_tx = evt_tx.clone();
        thread::Builder::new()
            .name("dictate-worker".into())
            .spawn(move || worker_loop(shared, cmd_rx, evt_tx))
            .expect("spawn worker thread");
    }

    // The global hotkey is registered through Dioxus's shortcut registry (see
    // `ui::settings`), because Dioxus installs its own `GlobalHotKeyEvent` handler
    // at startup, which makes the crate's receiver channel inert.
    (handle, evt_rx)
}

/// Decide what a hotkey state means for the current mode and queue the command.
///
/// Kept here so the hotkey rules live next to the engine they drive.
pub fn command_for_hotkey(mode: HotkeyMode, state: HotKeyState) -> Option<Command> {
    match (mode, state) {
        (HotkeyMode::Tap, HotKeyState::Pressed) => Some(Command::Toggle),
        (HotkeyMode::Hold, HotKeyState::Pressed) => Some(Command::StartRecording),
        (HotkeyMode::Hold, HotKeyState::Released) => Some(Command::StopRecording),
        // Tap mode acts on press only; ignore the release.
        (HotkeyMode::Tap, HotKeyState::Released) => None,
    }
}

/// State shared between the hotkey thread and the worker thread.
struct Shared {
    settings: Mutex<Settings>,
    active: Mutex<Option<Active>>,
    audio_level: Arc<AtomicU32>,
}

impl Shared {
    fn new(settings: Settings, audio_level: Arc<AtomicU32>) -> Self {
        Self {
            settings: Mutex::new(settings),
            active: Mutex::new(None),
            audio_level,
        }
    }
}

/// Worker thread: serializes recording and transcription.
fn worker_loop(shared: Arc<Shared>, cmd_rx: Receiver<Command>, evt_tx: Sender<EngineEvent>) {
    while let Ok(cmd) = cmd_rx.recv() {
        match cmd {
            Command::Toggle => {
                let recording = shared
                    .active
                    .lock()
                    .map(|a| matches!(*a, Some(Active::Recording(_))))
                    .unwrap_or(false);
                if recording {
                    stop_and_transcribe(&shared, &cmd_rx, &evt_tx);
                } else {
                    start_recording(&shared, &evt_tx);
                }
            }
            Command::StartRecording => start_recording(&shared, &evt_tx),
            Command::StopRecording => stop_and_transcribe(&shared, &cmd_rx, &evt_tx),
            Command::Cancel => cancel_recording(&shared, &evt_tx),
            Command::Update(new) => {
                if let Ok(mut s) = shared.settings.lock() {
                    *s = new;
                }
            }
            Command::FetchModels => spawn_fetch_models(&shared, &evt_tx),
        }
    }
}

fn spawn_fetch_models(shared: &Arc<Shared>, evt_tx: &Sender<EngineEvent>) {
    let settings = match shared.settings.lock() {
        Ok(s) => s.clone(),
        Err(_) => return,
    };
    let evt_tx = evt_tx.clone();
    thread::spawn(move || match list_models_blocking(&settings) {
        Ok(models) => {
            let _ = evt_tx.send(EngineEvent::Models(models));
        }
        Err(e) => {
            let _ = evt_tx.send(EngineEvent::ModelsError(e));
        }
    });
}

fn start_recording(shared: &Arc<Shared>, evt_tx: &Sender<EngineEvent>) {
    let settings = match shared.settings.lock() {
        Ok(s) => s.clone(),
        Err(_) => return,
    };
    if !settings.is_configured() {
        let _ = evt_tx.send(EngineEvent::Error(
            "Configure your Base URL and Model in Settings first".into(),
        ));
        return;
    }

    {
        let Ok(mut active) = shared.active.lock() else {
            return;
        };
        // Already recording or busy transcribing — do not open a second mic stream.
        if active.is_some() {
            return;
        }
        *active = Some(Active::Starting);
    }

    let _ = evt_tx.send(EngineEvent::Status(Status::Starting));

    match Recorder::start(shared.audio_level.clone()) {
        Ok(recorder) => {
            crate::dlog!("[audio] recording started");
            prewarm_connection(&settings);
            if let Ok(mut active) = shared.active.lock() {
                *active = Some(Active::Recording(recorder));
            }
            let _ = evt_tx.send(EngineEvent::Status(Status::Recording));
        }
        Err(e) => {
            crate::dlog!("[audio] Recorder::start failed: {e}");
            if let Ok(mut active) = shared.active.lock() {
                *active = None;
            }
            let _ = evt_tx.send(EngineEvent::Status(Status::Idle));
            let _ = evt_tx.send(EngineEvent::Error(e));
        }
    }
}

fn cancel_recording(shared: &Arc<Shared>, evt_tx: &Sender<EngineEvent>) {
    let holder = shared.active.lock().ok().and_then(|mut a| a.take());
    if let Some(Active::Recording(recorder)) = holder {
        recorder.cancel();
        let _ = evt_tx.send(EngineEvent::Status(Status::Idle));
    }
}

fn stop_and_transcribe(
    shared: &Arc<Shared>,
    cmd_rx: &Receiver<Command>,
    evt_tx: &Sender<EngineEvent>,
) {
    let holder = shared.active.lock().ok().and_then(|mut a| a.take());
    let Some(Active::Recording(recorder)) = holder else {
        return;
    };

    let _ = evt_tx.send(EngineEvent::Status(Status::Transcribing));

    let started = Instant::now();
    let wav = match recorder.finish() {
        Ok(w) => w,
        Err(e) => {
            let _ = evt_tx.send(EngineEvent::Status(Status::Idle));
            let _ = evt_tx.send(EngineEvent::Error(e));
            return;
        }
    };
    let encode_ms = started.elapsed().as_millis();
    let wav_kb = wav.len() / 1024;

    let settings = match shared.settings.lock() {
        Ok(s) => s.clone(),
        Err(_) => Settings::default(),
    };

    // Runs on this thread so the next hotkey press cannot start a new recording
    // before the previous one is finished.
    let api_start = Instant::now();
    match transcribe_blocking(&settings, wav) {
        Ok(raw) => {
            let api_ms = api_start.elapsed().as_millis();
            let elapsed_ms = started.elapsed().as_millis() as u64;
            crate::dlog!(
                "[perf] wav={wav_kb}KB encode={encode_ms}ms api={api_ms}ms total={elapsed_ms}ms"
            );
            let text = finish_transcript(&raw, settings.clean_filler, settings.smart_format);
            if text.is_empty() {
                let _ = evt_tx.send(EngineEvent::Error(
                    "Nothing to insert after cleaning transcript".into(),
                ));
            } else {
                let _ = evt_tx.send(EngineEvent::Transcript {
                    text: text.clone(),
                    elapsed_ms,
                });
                if let Err(e) = inject::insert_text(&text) {
                    let _ = evt_tx.send(EngineEvent::Error(e));
                }
            }
        }
        Err(e) => {
            let _ = evt_tx.send(EngineEvent::Error(e.to_string()));
        }
    }

    // Drop any stray hotkey commands queued while waiting on transcription,
    // while still applying settings updates or model fetches.
    while let Ok(queued) = cmd_rx.try_recv() {
        match queued {
            Command::Update(new) => {
                if let Ok(mut s) = shared.settings.lock() {
                    *s = new;
                }
            }
            Command::FetchModels => spawn_fetch_models(shared, evt_tx),
            Command::Toggle
            | Command::StartRecording
            | Command::StopRecording
            | Command::Cancel => {}
        }
    }

    let _ = evt_tx.send(EngineEvent::Status(Status::Idle));
}
