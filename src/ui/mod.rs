//! UI modules for the settings window and the floating dictation pill.

pub mod activity;
pub mod atoms;
pub mod behaviour;
pub mod endpoint;
pub mod overlay;
pub mod pill;
pub mod settings;
pub mod transcription;

use crate::engine::{Command, EngineHandle, Status};
use crate::settings::Settings;
use dioxus::prelude::*;

/// Embedded app icon bytes so window and tray icons work regardless of working directory.
pub const APP_ICON_PNG: &[u8] = include_bytes!("../../assets/icon.png");

/// How many transcripts the Activity tab keeps in memory.
pub const HISTORY_LIMIT: usize = 25;

/// How long a non-error notice stays on screen.
const NOTICE_TTL: std::time::Duration = std::time::Duration::from_secs(4);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeKind {
    Info,
    Success,
    Error,
    Working,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    /// Monotonic id so a timer only clears the notice it belongs to.
    pub id: u64,
    pub kind: NoticeKind,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranscriptEntry {
    pub id: u64,
    pub text: String,
    pub words: usize,
    pub elapsed_ms: u64,
    /// False when the text only reached the clipboard.
    pub pasted: bool,
}

/// Shared context so child components can reach the engine and app state.
#[derive(Clone, Copy)]
pub struct AppCtx {
    pub engine: Signal<Option<EngineHandle>>,
    pub settings: Signal<Settings>,
    pub saved_settings: Signal<Settings>,
    pub status: Signal<Status>,
    pub models: Signal<Vec<String>>,
    pub fetching_models: Signal<bool>,
    pub notice: Signal<Option<Notice>>,
    pub notice_seq: Signal<u64>,
    pub history: Signal<Vec<TranscriptEntry>>,
    /// Live microphone level, written by the single metering loop.
    pub level: Signal<f32>,
    /// Seconds since recording started (shared clock with the pill).
    pub elapsed: Signal<u64>,
    /// Bumped every meter tick so waveforms can animate without a timer.
    pub tick: Signal<u64>,
}

impl AppCtx {
    /// Send a command to the engine, ignoring a dead channel.
    pub fn send(&self, cmd: Command) {
        if let Some(engine) = (self.engine)() {
            engine.send(cmd);
        }
    }

    /// Push the current form values to the engine and persist them to disk.
    pub fn persist(&self, confirm: bool) {
        let mut settings = self.settings;
        {
            settings.write().sync_provider_store();
        }
        let current = settings();
        self.send(Command::Update(current.clone()));
        match current.save() {
            Ok(()) => {
                let mut saved = self.saved_settings;
                saved.set(current);
                if confirm {
                    self.notify(NoticeKind::Success, "Settings saved");
                }
            }
            Err(e) => self.notify(NoticeKind::Error, format!("Could not save: {e}")),
        }
    }

    /// Clear the footer notice (called on every keystroke in a form field).
    pub fn clear_notice(&self) {
        let mut notice = self.notice;
        notice.set(None);
    }

    /// Set the “fetching models” spinner state.
    pub fn set_fetching(&self, fetching: bool) {
        let mut signal = self.fetching_models;
        signal.set(fetching);
    }

    /// Show a notice. Errors stay until the next action; everything else expires.
    pub fn notify(&self, kind: NoticeKind, text: impl Into<String>) {
        let mut notice = self.notice;
        let mut seq = self.notice_seq;
        let id = *seq.peek() + 1;
        seq.set(id);
        notice.set(Some(Notice {
            id,
            kind,
            text: text.into(),
        }));

        if matches!(kind, NoticeKind::Error) {
            return;
        }
        spawn(async move {
            tokio::time::sleep(NOTICE_TTL).await;
            let still_current = notice.read().as_ref().map(|n| n.id) == Some(id);
            if still_current {
                notice.set(None);
            }
        });
    }

    /// Record a finished transcript in the session history.
    pub fn push_history(&self, entry: TranscriptEntry) {
        let mut history = self.history;
        history.with_mut(|list| {
            list.insert(0, entry);
            list.truncate(HISTORY_LIMIT);
        });
    }

    pub fn is_dirty(&self) -> bool {
        (self.settings)() != (self.saved_settings)()
    }
}
