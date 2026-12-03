//! UI modules for the settings window and the floating dictation pill.

pub mod overlay;
pub mod pill;
pub mod settings;

use crate::engine::{EngineHandle, Status};
use crate::settings::Settings;
use dioxus::prelude::*;

/// Embedded app icon bytes so window and tray icons work regardless of working directory.
pub const APP_ICON_PNG: &[u8] = include_bytes!("../../assets/icon.png");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeKind {
    Info,
    Success,
    Error,
    Working,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub kind: NoticeKind,
    pub text: String,
}

impl Notice {
    pub fn info(text: impl Into<String>) -> Self {
        Self {
            kind: NoticeKind::Info,
            text: text.into(),
        }
    }

    pub fn success(text: impl Into<String>) -> Self {
        Self {
            kind: NoticeKind::Success,
            text: text.into(),
        }
    }

    pub fn error(text: impl Into<String>) -> Self {
        Self {
            kind: NoticeKind::Error,
            text: text.into(),
        }
    }

    pub fn working(text: impl Into<String>) -> Self {
        Self {
            kind: NoticeKind::Working,
            text: text.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranscriptEntry {
    pub id: u64,
    pub text: String,
    pub words: usize,
    pub elapsed_ms: u64,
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
    pub history: Signal<Vec<TranscriptEntry>>,
}
