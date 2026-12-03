//! Persisted user settings: OpenAI-compatible endpoint, credentials, model, and hotkey.
//!
//! Stored as JSON in the platform config directory so the app remembers everything
//! between launches.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// How the dictation hotkey behaves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HotkeyMode {
    /// Press once to start, press again to stop (default: Ctrl+Space tap).
    #[default]
    Tap,
    /// Hold while speaking, release to transcribe (push-to-talk).
    Hold,
}

fn default_base_url() -> String {
    "https://api.openai.com/v1".to_string()
}

fn default_model() -> String {
    "whisper-1".to_string()
}

/// All persisted configuration for the app.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Base URL of an OpenAI-compatible API, without a trailing slash
    /// (e.g. `https://api.openai.com/v1`).
    pub base_url: String,
    /// API key sent as a Bearer token. Empty means "no auth header".
    pub api_key: String,
    /// Speech-to-text model name (e.g. `whisper-1`, `gpt-4o-mini-transcribe`).
    pub model: String,
    /// BCP-47 language hint; empty lets the server auto-detect.
    pub language: String,
    /// Optional prompt that biases transcription toward names/jargon.
    pub prompt: String,
    /// How the global hotkey behaves.
    pub hotkey_mode: HotkeyMode,
    /// Remove filler words ("um", "uh") from the transcript.
    pub clean_filler: bool,
    /// Trim whitespace and capitalize the first letter of the transcript.
    pub smart_format: bool,
    /// Launch minimized to the tray-ish background state on startup.
    pub start_hidden: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            base_url: default_base_url(),
            api_key: String::new(),
            model: default_model(),
            language: String::new(),
            prompt: String::new(),
            hotkey_mode: HotkeyMode::default(),
            clean_filler: true,
            smart_format: true,
            start_hidden: false,
        }
    }
}

impl Settings {
    /// True once the user has supplied enough to actually transcribe something.
    pub fn is_configured(&self) -> bool {
        !self.base_url.trim().is_empty() && !self.model.trim().is_empty()
    }

    /// Normalized base URL with any trailing slashes removed.
    pub fn normalized_base_url(&self) -> String {
        self.base_url.trim().trim_end_matches('/').to_string()
    }

    /// Directory that holds settings.json.
    fn config_dir() -> Option<PathBuf> {
        dirs::config_dir().map(|d| d.join("dictate_lite"))
    }

    fn path() -> Option<PathBuf> {
        Self::config_dir().map(|d| d.join("settings.json"))
    }

    /// Load settings from disk, falling back to defaults on any error.
    pub fn load() -> Self {
        let Some(path) = Self::path() else {
            return Self::default();
        };
        std::fs::read_to_string(&path)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default()
    }

    /// Persist settings to disk atomically, creating the config directory if needed.
    pub fn save(&self) -> Result<(), String> {
        let path = Self::path().ok_or("could not resolve a config directory")?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let raw = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, &raw).map_err(|e| e.to_string())?;
        if std::fs::rename(&tmp, &path).is_err() {
            let _ = std::fs::remove_file(&tmp);
            std::fs::write(&path, raw).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_sane() {
        let s = Settings::default();
        assert_eq!(s.normalized_base_url(), "https://api.openai.com/v1");
        assert_eq!(s.model, "whisper-1");
        assert!(s.is_configured());
    }

    #[test]
    fn base_url_is_normalised() {
        let s = Settings {
            base_url: "  https://example.com/v1///  ".into(),
            ..Default::default()
        };
        assert_eq!(s.normalized_base_url(), "https://example.com/v1");
    }

    #[test]
    fn json_round_trips_and_tolerates_missing_fields() {
        let s = Settings {
            api_key: "sk-test".into(),
            hotkey_mode: HotkeyMode::Hold,
            ..Default::default()
        };
        let raw = serde_json::to_string(&s).unwrap();
        let back: Settings = serde_json::from_str(&raw).unwrap();
        assert_eq!(back, s);

        // Older/hand-written files missing keys should still load.
        let partial: Settings = serde_json::from_str(r#"{"base_url":"https://x/v1"}"#).unwrap();
        assert_eq!(partial.base_url, "https://x/v1");
        assert_eq!(partial.model, "whisper-1");
    }
}
