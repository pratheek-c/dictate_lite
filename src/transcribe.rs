//! OpenAI-compatible speech-to-text client.
//!
//! Posts a WAV buffer to `{base_url}/audio/transcriptions` as multipart form data
//! and returns the transcript text.

use crate::settings::Settings;
use reqwest::blocking::multipart::{Form, Part};
use reqwest::blocking::Client;
use serde::Deserialize;
use std::time::Duration;

#[derive(Debug, Deserialize)]
struct TranscriptionResponse {
    text: String,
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
            Self::NotFound(e) => write!(f, "endpoint or model not found — check the base URL and model name ({e})"),
            Self::Server(code, e) => write!(f, "server error {code}: {e}"),
            Self::Empty => write!(f, "the server returned an empty transcript"),
        }
    }
}

impl std::error::Error for TranscribeError {}

fn http_client() -> Client {
    Client::builder()
        .timeout(Duration::from_secs(120))
        .build()
        .unwrap_or_else(|_| Client::new())
}

/// Blocking helper for use on the network thread.
pub fn transcribe_blocking(settings: &Settings, wav: Vec<u8>) -> Result<String, TranscribeError> {
    let url = format!("{}/audio/transcriptions", settings.normalized_base_url());

    let audio = Part::bytes(wav)
        .file_name("dictation.wav")
        .mime_str("audio/wav")
        .map_err(|e| TranscribeError::BadRequest(e.to_string()))?;

    let mut form = Form::new()
        .part("file", audio)
        .text("model", settings.model.trim().to_string())
        .text("response_format", "json");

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

    let response = request.send().map_err(|e| TranscribeError::Network(e.to_string()))?;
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
        .map(|r| r.text)
        .map_err(|_| TranscribeError::BadRequest(format!("unexpected response: {}", truncate(&body, 200))))?;

    let text = text.trim().to_string();
    if text.is_empty() {
        return Err(TranscribeError::Empty);
    }
    Ok(text)
}

/// List models from the endpoint so the settings page can offer a dropdown.
pub fn list_models_blocking(settings: &Settings) -> Result<Vec<String>, String> {
    #[derive(Deserialize)]
    struct ModelEntry {
        id: String,
    }
    #[derive(Deserialize)]
    struct ModelsResponse {
        data: Vec<ModelEntry>,
    }

    let url = format!("{}/models", settings.normalized_base_url());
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
    ids.sort();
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
