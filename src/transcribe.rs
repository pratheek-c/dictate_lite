//! OpenAI-compatible speech-to-text client.
//!
//! Posts a WAV buffer to `{base_url}/audio/transcriptions` as multipart form data
//! and returns the transcript text.

use crate::settings::Settings;
use reqwest::blocking::multipart::{Form, Part};
use reqwest::blocking::Client;
use serde::Deserialize;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

static HTTP_CLIENT: OnceLock<Client> = OnceLock::new();
static LAST_WARMED: OnceLock<Mutex<Option<(String, Instant)>>> = OnceLock::new();

#[derive(Debug, Deserialize)]
struct Segment {
    #[serde(default)]
    text: String,
}

#[derive(Debug, Deserialize)]
struct TranscriptionResponse {
    #[serde(default)]
    text: String,
    #[serde(default)]
    segments: Vec<Segment>,
}

impl TranscriptionResponse {
    fn into_text(self) -> String {
        let trimmed = self.text.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
        self.segments
            .into_iter()
            .map(|s| s.text.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// Errors surfaced to the UI, each mapped to an actionable message.
#[derive(Debug)]
pub enum TranscribeError {
    Network(String),
    Unauthorized,
    BadRequest(String),
    NotFound(String),
    Server(u16, String),
    Empty,
}

impl std::fmt::Display for TranscribeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Network(e) => write!(f, "network error: {e}"),
            Self::Unauthorized => write!(f, "invalid API key — check it in settings"),
            Self::BadRequest(e) => write!(f, "the request was rejected: {e}"),
            Self::NotFound(e) => {
                write!(
                    f,
                    "endpoint or model not found — check the base URL and model name ({e})"
                )
            }
            Self::Server(code, e) => write!(f, "server error {code}: {e}"),
            Self::Empty => write!(f, "the server returned an empty transcript"),
        }
    }
}

impl std::error::Error for TranscribeError {}

fn http_client() -> &'static Client {
    HTTP_CLIENT.get_or_init(|| {
        Client::builder()
            // A dictation request that has not answered in 30 s is a failure the
            // user needs to know about, not something to wait two minutes for.
            .timeout(Duration::from_secs(30))
            .connect_timeout(Duration::from_secs(10))
            .tcp_nodelay(true)
            .pool_idle_timeout(Duration::from_secs(90))
            .build()
            .unwrap_or_else(|_| Client::new())
    })
}

/// Pre-warm DNS + TCP + TLS for the configured endpoint on a background thread
/// while the user is still speaking, shaving 200-600ms off cold requests.
pub fn prewarm_connection(settings: &Settings) {
    let base = settings.normalized_base_url();
    if validate_base_url(&base).is_err() {
        return;
    }

    let slot = LAST_WARMED.get_or_init(|| Mutex::new(None));
    let should_warm = {
        let Ok(mut guard) = slot.lock() else {
            return;
        };
        let fresh = guard
            .as_ref()
            .is_some_and(|(u, t)| *u == base && t.elapsed() < Duration::from_secs(25));
        if fresh {
            false
        } else {
            *guard = Some((base.clone(), Instant::now()));
            true
        }
    };

    if !should_warm {
        return;
    }

    std::thread::spawn(move || {
        let _ = http_client()
            .head(&base)
            .timeout(Duration::from_secs(5))
            .send();
    });
}

fn validate_base_url(base_url: &str) -> Result<(), String> {
    if base_url.starts_with("http://") || base_url.starts_with("https://") {
        Ok(())
    } else {
        Err("base URL must start with http:// or https://".into())
    }
}

/// Blocking helper for use on the network thread.
pub fn transcribe_blocking(settings: &Settings, wav: Vec<u8>) -> Result<String, TranscribeError> {
    let base = settings.normalized_base_url();
    validate_base_url(&base).map_err(TranscribeError::BadRequest)?;
    let url = format!("{base}/audio/transcriptions");

    let audio = Part::bytes(wav)
        .file_name("dictation.wav")
        .mime_str("audio/wav")
        .map_err(|e| TranscribeError::BadRequest(e.to_string()))?;

    let mut form = Form::new()
        .part("file", audio)
        .text("model", settings.model.trim().to_string())
        .text("response_format", "json")
        .text("temperature", "0");

    if !settings.language.trim().is_empty() {
        form = form.text("language", settings.language.trim().to_string());
    }
    if !settings.prompt.trim().is_empty() {
        form = form.text("prompt", settings.prompt.trim().to_string());
    }

    let client = http_client();
    let mut request = client.post(&url).multipart(form);
    if !settings.api_key.trim().is_empty() {
        request = request.bearer_auth(settings.api_key.trim());
    }

    let response = request
        .send()
        .map_err(|e| TranscribeError::Network(e.to_string()))?;
    let status = response.status();

    let body = response
        .text()
        .map_err(|e| TranscribeError::Network(e.to_string()))?;

    if !status.is_success() {
        let detail = extract_error(&body);
        return Err(match status.as_u16() {
            401 | 403 => TranscribeError::Unauthorized,
            400 | 422 => TranscribeError::BadRequest(detail),
            404 => TranscribeError::NotFound(detail),
            code => TranscribeError::Server(code, detail),
        });
    }

    let text = serde_json::from_str::<TranscriptionResponse>(&body)
        .map(TranscriptionResponse::into_text)
        .map_err(|_| {
            TranscribeError::BadRequest(format!("unexpected response: {}", truncate(&body, 200)))
        })?;

    if text.is_empty() {
        return Err(TranscribeError::Empty);
    }
    Ok(text)
}

fn is_speech_model(id: &str) -> bool {
    let lower = id.to_ascii_lowercase();
    lower.contains("whisper")
        || lower.contains("transcribe")
        || lower.contains("stt")
        || lower.contains("asr")
        || lower.contains("speech")
        || lower.contains("audio")
}

/// List models from the endpoint so the settings page can offer a dropdown.
/// Speech/transcription models are prioritized at the top.
pub fn list_models_blocking(settings: &Settings) -> Result<Vec<String>, String> {
    #[derive(Deserialize)]
    struct ModelEntry {
        id: String,
    }
    #[derive(Deserialize)]
    struct ModelsResponse {
        data: Vec<ModelEntry>,
    }

    let base = settings.normalized_base_url();
    validate_base_url(&base)?;
    let url = format!("{base}/models");
    let client = http_client();
    let mut request = client.get(&url);
    if !settings.api_key.trim().is_empty() {
        request = request.bearer_auth(settings.api_key.trim());
    }

    let response = request.send().map_err(|e| format!("network error: {e}"))?;
    let status = response.status();
    let body = response.text().map_err(|e| e.to_string())?;

    if !status.is_success() {
        return Err(match status.as_u16() {
            401 | 403 => "invalid API key".to_string(),
            code => format!("server returned {code}: {}", extract_error(&body)),
        });
    }

    let mut ids: Vec<String> = serde_json::from_str::<ModelsResponse>(&body)
        .map_err(|_| "unexpected response from /models".to_string())?
        .data
        .into_iter()
        .map(|m| m.id)
        .collect();
    ids.sort_by(|a, b| {
        let a_stt = is_speech_model(a);
        let b_stt = is_speech_model(b);
        b_stt.cmp(&a_stt).then_with(|| a.cmp(b))
    });
    ids.dedup();
    Ok(ids)
}

/// Pull a human-readable message out of `{"error": {"message": ...}}` or similar.
fn extract_error(body: &str) -> String {
    #[derive(Deserialize)]
    struct ErrorEnvelope {
        error: ErrorBody,
    }
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum ErrorBody {
        Object { message: String },
        Text(String),
    }

    if let Ok(env) = serde_json::from_str::<ErrorEnvelope>(body) {
        return match env.error {
            ErrorBody::Object { message } => message,
            ErrorBody::Text(text) => text,
        };
    }
    truncate(body, 200)
}

fn truncate(s: &str, max: usize) -> String {
    let s = s.trim();
    if s.chars().count() <= max {
        s.to_string()
    } else {
        s.chars().take(max).collect::<String>() + "…"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_openai_error_messages() {
        assert_eq!(
            extract_error(r#"{"error":{"message":"invalid model"}}"#),
            "invalid model"
        );
        assert_eq!(extract_error(r#"{"error":"bad key"}"#), "bad key");
    }

    #[test]
    fn recognizes_speech_models() {
        assert!(is_speech_model("openai/whisper-large-v3-turbo"));
        assert!(is_speech_model("gpt-4o-mini-transcribe"));
        assert!(!is_speech_model("gpt-4o"));
    }

    #[test]
    fn validates_base_url_scheme() {
        assert!(validate_base_url("https://api.openai.com/v1").is_ok());
        assert!(validate_base_url("http://localhost:8000/v1").is_ok());
        assert!(validate_base_url("api.openai.com/v1").is_err());
    }

    #[test]
    fn falls_back_to_segments_when_text_is_empty() {
        let raw = r#"{"text":"","segments":[{"text":"Hello"},{"text":"world"}]}"#;
        let parsed: TranscriptionResponse = serde_json::from_str(raw).unwrap();
        assert_eq!(parsed.into_text(), "Hello world");
    }
}
