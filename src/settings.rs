//! Persisted user settings: endpoint, credentials, model, hotkey, and autostart.
//!
//! Credentials are encrypted at rest with Windows DPAPI (per-user, per-machine)
//! before being written to JSON. Older plaintext files still load and are
//! transparently upgraded on the next save.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::ops::Deref;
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

/// How transcripts are obtained from the configured endpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Transport {
    /// OpenAI-compatible HTTP `POST /audio/transcriptions` (Whisper, Groq, …).
    #[default]
    OpenAiHttp,
    /// Cartesia realtime STT over a WebSocket.
    CartesiaWs,
}

fn default_base_url() -> String {
    "https://api.openai.com/v1".to_string()
}

fn default_model() -> String {
    "whisper-1".to_string()
}

fn default_language() -> String {
    "en".to_string()
}

/// Cartesia API version sent as a query parameter and header. Overridable in
/// settings so a server-side version bump does not require a new build.
fn default_cartesia_version() -> String {
    "2026-08-14".to_string()
}

/// A string that is encrypted on the way to disk and decrypted on the way in.
///
/// JSON written by older builds (or by hand) is plain text and is accepted as
/// such, so upgrades never lose a key.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Secret(String);

const SEALED_PREFIX: &str = "dpapi1:";

impl Secret {
    pub fn is_blank(&self) -> bool {
        self.0.trim().is_empty()
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }
}

impl Deref for Secret {
    type Target = str;
    fn deref(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never let a key reach a log line.
        if self.0.is_empty() {
            f.write_str("Secret(<empty>)")
        } else {
            f.write_str("Secret(<redacted>)")
        }
    }
}

impl std::fmt::Display for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<String> for Secret {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl From<&str> for Secret {
    fn from(value: &str) -> Self {
        Self(value.to_string())
    }
}

impl PartialEq<str> for Secret {
    fn eq(&self, other: &str) -> bool {
        self.0 == other
    }
}

impl PartialEq<&str> for Secret {
    fn eq(&self, other: &&str) -> bool {
        self.0 == *other
    }
}

impl Serialize for Secret {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self.0.is_empty() {
            return serializer.serialize_str("");
        }
        let sealed = seal(&self.0);
        serializer.serialize_str(&format!("{SEALED_PREFIX}{sealed}"))
    }
}

impl<'de> Deserialize<'de> for Secret {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Ok(match raw.strip_prefix(SEALED_PREFIX) {
            Some(sealed) => match unseal(sealed) {
                Some(plain) => Self(plain),
                None => {
                    // Wrong user/machine, or a corrupted blob: fail closed but say so.
                    crate::dlog!(
                        "[settings] could not decrypt a stored secret; re-enter the API key"
                    );
                    Self(String::new())
                }
            },
            // Legacy plaintext file, or an empty value.
            None => Self(raw),
        })
    }
}

#[cfg(windows)]
fn seal(plain: &str) -> String {
    use windows::Win32::Foundation::LocalFree;
    use windows::Win32::Security::Cryptography::{CryptProtectData, CRYPT_INTEGER_BLOB};

    let bytes = plain.as_bytes();
    let input = CRYPT_INTEGER_BLOB {
        cbData: bytes.len() as u32,
        pbData: bytes.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    // SAFETY: `input` points at a live slice for the duration of the call; on
    // success Windows allocates `output.pbData`, which we copy and free below.
    let ok = unsafe { CryptProtectData(&input, None, None, None, None, 0, &mut output) };
    if ok.is_err() || output.pbData.is_null() {
        return hex_encode(bytes);
    }
    let sealed = unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize) };
    let encoded = hex_encode(sealed);
    // SAFETY: `output.pbData` came from LocalAlloc inside CryptProtectData.
    unsafe {
        let _ = LocalFree(Some(windows::Win32::Foundation::HLOCAL(
            output.pbData as *mut _,
        )));
    }
    encoded
}

#[cfg(windows)]
fn unseal(sealed_hex: &str) -> Option<String> {
    use windows::Win32::Foundation::LocalFree;
    use windows::Win32::Security::Cryptography::{CryptUnprotectData, CRYPT_INTEGER_BLOB};

    let mut bytes = hex_decode(sealed_hex)?;
    let input = CRYPT_INTEGER_BLOB {
        cbData: bytes.len() as u32,
        pbData: bytes.as_mut_ptr(),
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    // SAFETY: `input` is a live buffer; DPAPI allocates `output.pbData`.
    let ok = unsafe { CryptUnprotectData(&input, None, None, None, None, 0, &mut output) };
    if ok.is_err() || output.pbData.is_null() {
        return None;
    }
    let plain =
        unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize) }.to_vec();
    // SAFETY: allocated by DPAPI; caller owns it.
    unsafe {
        let _ = LocalFree(Some(windows::Win32::Foundation::HLOCAL(
            output.pbData as *mut _,
        )));
    }
    bytes.fill(0);
    String::from_utf8(plain).ok()
}

#[cfg(not(windows))]
fn seal(plain: &str) -> String {
    hex_encode(plain.as_bytes())
}

#[cfg(not(windows))]
fn unseal(sealed_hex: &str) -> Option<String> {
    String::from_utf8(hex_decode(sealed_hex)?).ok()
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

fn hex_decode(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    let mut out = Vec::with_capacity(text.len() / 2);
    let bytes = text.as_bytes();
    for pair in bytes.as_chunks::<2>().0 {
        let hi = (pair[0] as char).to_digit(16)?;
        let lo = (pair[1] as char).to_digit(16)?;
        out.push(((hi << 4) | lo) as u8);
    }
    Some(out)
}

/// All persisted configuration for the app.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Base URL of the endpoint, without a trailing slash
    /// (e.g. `https://api.openai.com/v1`).
    pub base_url: String,
    /// API key. Encrypted at rest by [`Secret`].
    pub api_key: Secret,
    /// Speech-to-text model name (e.g. `whisper-1`, `ink-2`).
    pub model: String,
    /// Language hint: `"en"` for English (default), or empty for Auto-detect.
    pub language: String,
    /// Optional prompt that biases transcription toward names/jargon.
    pub prompt: String,
    /// How the global hotkey behaves.
    pub hotkey_mode: HotkeyMode,
    /// Which protocol the endpoint speaks.
    pub transport: Transport,
    /// Remove filler words ("um", "uh") from the transcript.
    pub clean_filler: bool,
    /// Trim whitespace and capitalize the first letter of the transcript.
    pub smart_format: bool,
    /// Start with the window hidden (mirrors the Windows startup entry).
    #[serde(alias = "start_hidden")]
    pub launch_at_login: bool,
    /// Cartesia API version string.
    pub cartesia_version: String,
    /// Saved API keys keyed by normalized lowercase base URL so switching
    /// providers keeps every provider's credentials intact.
    pub provider_keys: BTreeMap<String, Secret>,
    /// Last-used model name per normalized lowercase base URL.
    pub provider_models: BTreeMap<String, String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            base_url: default_base_url(),
            api_key: Secret::default(),
            model: default_model(),
            language: default_language(),
            prompt: String::new(),
            hotkey_mode: HotkeyMode::default(),
            transport: Transport::default(),
            clean_filler: true,
            smart_format: true,
            launch_at_login: false,
            cartesia_version: default_cartesia_version(),
            provider_keys: BTreeMap::new(),
            provider_models: BTreeMap::new(),
        }
    }
}

impl Settings {
    fn provider_slot(url: &str) -> String {
        url.trim().trim_end_matches('/').to_ascii_lowercase()
    }

    /// Record the currently active `api_key` and `model` under the current `base_url`.
    pub fn sync_provider_store(&mut self) {
        let slot = Self::provider_slot(&self.base_url);
        if slot.is_empty() {
            return;
        }
        if self.api_key.is_blank() {
            self.provider_keys.remove(&slot);
        } else {
            self.provider_keys
                .insert(slot.clone(), self.api_key.clone());
        }
        if !self.model.trim().is_empty() {
            self.provider_models.insert(slot, self.model.clone());
        }
    }

    /// Switch to another provider URL, saving the outgoing provider's API key & model
    /// and restoring any previously saved API key & model for the new provider.
    pub fn switch_provider(&mut self, new_url: &str, default_model: &str, transport: Transport) {
        self.sync_provider_store();
        self.base_url = new_url.to_string();
        self.transport = transport;
        let next = Self::provider_slot(new_url);
        self.api_key = self.provider_keys.get(&next).cloned().unwrap_or_default();
        self.model = self
            .provider_models
            .get(&next)
            .cloned()
            .filter(|m| !m.trim().is_empty())
            .unwrap_or_else(|| default_model.to_string());
    }

    /// True if a non-empty API key is saved for the given provider URL.
    pub fn has_key_for(&self, url: &str) -> bool {
        let slot = Self::provider_slot(url);
        if Self::provider_slot(&self.base_url) == slot && !self.api_key.is_blank() {
            return true;
        }
        self.provider_keys.get(&slot).is_some_and(|k| !k.is_blank())
    }

    /// Forget every stored credential (current key + all provider slots).
    pub fn forget_keys(&mut self) {
        self.api_key.clear();
        self.provider_keys.clear();
    }

    /// True once the user has supplied enough to actually transcribe something.
    pub fn is_configured(&self) -> bool {
        !self.base_url.trim().is_empty() && !self.model.trim().is_empty()
    }

    /// Normalized base URL with any trailing slashes removed.
    pub fn normalized_base_url(&self) -> String {
        self.base_url.trim().trim_end_matches('/').to_string()
    }

    /// True when the configured endpoint uses the Cartesia realtime protocol.
    pub fn is_cartesia_ws(&self) -> bool {
        matches!(self.transport, Transport::CartesiaWs)
    }

    /// Guess the transport from a URL, used when the user edits the URL by hand.
    pub fn transport_for_url(url: &str) -> Transport {
        let lower = url.trim().to_ascii_lowercase();
        if lower.starts_with("ws://") || lower.starts_with("wss://") {
            Transport::CartesiaWs
        } else {
            Transport::OpenAiHttp
        }
    }

    /// Directory that holds settings.json.
    fn config_dir() -> Option<PathBuf> {
        dirs::config_dir().map(|d| d.join("dictate_lite"))
    }

    pub fn path() -> Option<PathBuf> {
        Self::config_dir().map(|d| d.join("settings.json"))
    }

    /// Load settings from disk, falling back to defaults on any error.
    pub fn load() -> Self {
        let Some(path) = Self::path() else {
            return Self::default();
        };
        let mut settings: Self = std::fs::read_to_string(&path)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        // Only English ("en") and Auto ("") are supported; normalize stale codes.
        let lang = settings.language.trim().to_string();
        settings.language = if lang.is_empty() {
            String::new()
        } else {
            "en".to_string()
        };
        // Files written before `transport` existed: infer it from the URL.
        if settings.transport == Transport::OpenAiHttp
            && Self::transport_for_url(&settings.base_url) == Transport::CartesiaWs
        {
            settings.transport = Transport::CartesiaWs;
        }
        if settings.cartesia_version.trim().is_empty() {
            settings.cartesia_version = default_cartesia_version();
        }
        // The startup checkbox must reflect reality, not a stale copy.
        settings.launch_at_login = windows_autostart_enabled();
        settings.sync_provider_store();
        settings
    }

    /// Persist settings to disk atomically, creating the config directory if needed.
    pub fn save(&self) -> Result<(), String> {
        let mut snapshot = self.clone();
        snapshot.sync_provider_store();
        let path = Self::path().ok_or("could not resolve a config directory")?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let raw = serde_json::to_string_pretty(&snapshot).map_err(|e| e.to_string())?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, &raw).map_err(|e| e.to_string())?;
        if std::fs::rename(&tmp, &path).is_err() {
            let _ = std::fs::remove_file(&tmp);
            std::fs::write(&path, raw).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

#[cfg(windows)]
const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
#[cfg(windows)]
const RUN_VALUE: &str = "DictateLite";

#[cfg(windows)]
fn run_reg(args: &[&str]) -> Option<std::process::Output> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let mut cmd = std::process::Command::new("reg");
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd.args(args);
    cmd.output().ok()
}

/// True when the per-user Run entry exists (source of truth for the checkbox).
pub fn windows_autostart_enabled() -> bool {
    #[cfg(windows)]
    {
        run_reg(&["query", RUN_KEY, "/v", RUN_VALUE])
            .map(|o| o.status.success())
            .unwrap_or(false)
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Register or unregister Dictate Lite in Windows per-user startup
/// (`HKCU\...\Run`) using `--hidden` so background startup launches quietly
/// while manual Start Menu launches always open the window visibly.
pub fn sync_windows_autostart(enabled: bool) -> Result<(), String> {
    #[cfg(windows)]
    {
        if enabled {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let value = format!("\"{}\" --hidden", exe.display());
            let output = run_reg(&[
                "add", RUN_KEY, "/v", RUN_VALUE, "/t", "REG_SZ", "/d", &value, "/f",
            ])
            .ok_or("could not run reg.exe")?;
            if !output.status.success() {
                return Err("could not update the Windows startup entry".into());
            }
        } else {
            // Deleting a missing value is not an error.
            let _ = run_reg(&["delete", RUN_KEY, "/v", RUN_VALUE, "/f"]);
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = enabled;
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
        assert_eq!(s.language, "en");
        assert_eq!(s.transport, Transport::OpenAiHttp);
        assert!(s.is_configured());
        assert!(!s.is_cartesia_ws());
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
        // The key must not be readable in the serialized form.
        assert!(!raw.contains("sk-test"), "api key leaked into JSON: {raw}");
        assert!(raw.contains(SEALED_PREFIX));

        // Older/hand-written files missing keys should still load.
        let partial: Settings = serde_json::from_str(r#"{"base_url":"https://x/v1"}"#).unwrap();
        assert_eq!(partial.base_url, "https://x/v1");
        assert_eq!(partial.model, "whisper-1");
    }

    #[test]
    fn legacy_plaintext_keys_still_load() {
        let raw = r#"{"api_key":"sk-legacy","provider_keys":{"https://x/v1":"sk-x"}}"#;
        let s: Settings = serde_json::from_str(raw).unwrap();
        assert_eq!(s.api_key, "sk-legacy");
        assert_eq!(s.provider_keys["https://x/v1"], "sk-x");
    }

    #[test]
    fn switching_providers_preserves_separate_api_keys_and_models() {
        let mut s = Settings {
            base_url: "https://api.openai.com/v1".into(),
            api_key: "sk-openai".into(),
            model: "gpt-4o-mini-transcribe".into(),
            ..Default::default()
        };
        s.switch_provider(
            "wss://api.cartesia.ai/stt/turns/websocket",
            "ink-2",
            Transport::CartesiaWs,
        );
        assert!(s.api_key.is_blank());
        assert_eq!(s.model, "ink-2");
        assert_eq!(s.transport, Transport::CartesiaWs);
        assert!(s.has_key_for("https://api.openai.com/v1"));

        s.api_key = "sk_car_test".into();
        s.model = "ink-preview".into();
        s.switch_provider(
            "https://api.openai.com/v1",
            "whisper-1",
            Transport::OpenAiHttp,
        );
        assert_eq!(s.api_key, "sk-openai");
        assert_eq!(s.model, "gpt-4o-mini-transcribe");

        s.switch_provider(
            "wss://api.cartesia.ai/stt/turns/websocket",
            "ink-2",
            Transport::CartesiaWs,
        );
        assert_eq!(s.api_key, "sk_car_test");
        assert_eq!(s.model, "ink-preview");
    }

    #[test]
    fn transport_is_inferred_from_the_url() {
        assert_eq!(
            Settings::transport_for_url("wss://api.cartesia.ai/stt/turns/websocket"),
            Transport::CartesiaWs
        );
        assert_eq!(
            Settings::transport_for_url("ws://localhost:9000"),
            Transport::CartesiaWs
        );
        assert_eq!(
            Settings::transport_for_url("https://api.groq.com/openai/v1"),
            Transport::OpenAiHttp
        );
    }

    #[test]
    fn forgetting_keys_clears_every_slot() {
        let mut s = Settings {
            api_key: "sk-a".into(),
            ..Default::default()
        };
        s.sync_provider_store();
        s.forget_keys();
        assert!(s.api_key.is_blank());
        assert!(s.provider_keys.is_empty());
        assert!(!s.has_key_for("https://api.openai.com/v1"));
    }

    #[test]
    fn secret_round_trips_and_redacts_debug() {
        let secret = Secret::from("sk-very-secret");
        assert_eq!(format!("{secret:?}"), "Secret(<redacted>)");
        let json = serde_json::to_string(&secret).unwrap();
        assert!(json.starts_with('"') && !json.contains("sk-very-secret"));
        let back: Secret = serde_json::from_str(&json).unwrap();
        assert_eq!(back, secret);
    }
}
