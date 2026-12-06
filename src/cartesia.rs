//! Cartesia Realtime Speech-to-Text (`/stt/turns/websocket`) streaming client.
//!
//! Streams mono `pcm_s16le` audio frames over a WebSocket while the user speaks,
//! sends `{"type":"close"}` when recording stops, and collects all finalized
//! turn transcripts (`turn.end`, falling back to `turn.update` / `turn.eager_end`
//! if the stream ends mid-turn).
//!
//! Audio arrives as `f32` at the device rate and is resampled/encoded *on this
//! thread*, never on the realtime audio callback.

use crate::audio;
use crate::settings::Settings;
use crate::transcribe::TranscribeError;
use serde::Deserialize;
use std::io::ErrorKind;
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, TryRecvError};
use std::sync::{Arc, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use tungstenite::client::IntoClientRequest;
use tungstenite::http::HeaderValue;
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Connector, Error as WsError, HandshakeError, Message, WebSocket};
use url::Url;

static RUSTLS_CONFIG: OnceLock<Arc<rustls::ClientConfig>> = OnceLock::new();

fn rustls_config() -> Arc<rustls::ClientConfig> {
    RUSTLS_CONFIG
        .get_or_init(|| {
            let mut roots = rustls::RootCertStore::empty();
            roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
            let cfg = rustls::ClientConfig::builder()
                .with_root_certificates(roots)
                .with_no_client_auth();
            Arc::new(cfg)
        })
        .clone()
}

pub const DEFAULT_VERSIONS: &str = "2026-08-14";
pub const DEFAULT_WS_URL: &str = "wss://api.cartesia.ai/stt/turns/websocket";

/// How long `finish` is willing to wait for the server to flush before giving up.
const FINALIZE_TIMEOUT: Duration = Duration::from_secs(12);

/// Handle to a live background Cartesia WebSocket transcription session.
pub struct CartesiaSession {
    /// Signals “audio is over, flush now”.
    stop: Arc<AtomicBool>,
    /// Signals “throw the whole thing away”.
    cancel: Arc<AtomicBool>,
    handle: Option<JoinHandle<Result<String, TranscribeError>>>,
}

impl CartesiaSession {
    /// Start streaming audio chunks (`f32`, mono, `device_rate` Hz) from `audio_rx`.
    pub fn start(settings: Settings, device_rate: u32, audio_rx: Receiver<Vec<f32>>) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let cancel = Arc::new(AtomicBool::new(false));
        let stop_bg = stop.clone();
        let cancel_bg = cancel.clone();
        let handle = thread::Builder::new()
            .name("dictate-cartesia-ws".into())
            .spawn(move || run_session(&settings, device_rate, audio_rx, &stop_bg, &cancel_bg))
            .ok();
        Self {
            stop,
            cancel,
            handle,
        }
    }

    /// Flag that aborts the session from outside (used by `Command::Cancel`).
    pub fn cancel_flag(&self) -> Arc<AtomicBool> {
        self.cancel.clone()
    }

    /// Wait for the session to flush and return the final transcript.
    ///
    /// Bounded on purpose: a wedged socket must never block the engine forever.
    /// On timeout the thread is detached and a network error is returned.
    pub fn finish(mut self) -> Result<String, TranscribeError> {
        self.stop.store(true, Ordering::Relaxed);
        let Some(handle) = self.handle.take() else {
            return Err(TranscribeError::Network(
                "Cartesia stream could not be started".into(),
            ));
        };

        let deadline = Instant::now() + FINALIZE_TIMEOUT;
        while !handle.is_finished() {
            if Instant::now() >= deadline {
                self.cancel.store(true, Ordering::Relaxed);
                drop(handle);
                return Err(TranscribeError::Network(
                    "timed out waiting for Cartesia to finish the transcript".into(),
                ));
            }
            thread::sleep(Duration::from_millis(10));
        }

        handle.join().unwrap_or_else(|_| {
            Err(TranscribeError::Network(
                "Cartesia stream thread panicked".into(),
            ))
        })
    }
}

/// Build the full Cartesia `/stt/turns/websocket` URL with query parameters.
pub fn build_ws_url(settings: &Settings, sample_rate: u32) -> Result<Url, TranscribeError> {
    let raw = settings.normalized_base_url();
    let ws_base = if raw.is_empty() {
        DEFAULT_WS_URL.to_string()
    } else if let Some(rest) = raw.strip_prefix("https://") {
        format!("wss://{rest}")
    } else if let Some(rest) = raw.strip_prefix("http://") {
        format!("ws://{rest}")
    } else if raw.starts_with("wss://") || raw.starts_with("ws://") {
        raw
    } else {
        return Err(TranscribeError::BadRequest(
            "WebSocket URL must start with wss://, ws://, or https://".into(),
        ));
    };

    let mut url = Url::parse(&ws_base)
        .map_err(|e| TranscribeError::BadRequest(format!("invalid Cartesia URL: {e}")))?;

    if url.path().is_empty() || url.path() == "/" {
        url.set_path("/stt/turns/websocket");
    }

    let model = {
        let m = settings.model.trim();
        if m.is_empty() {
            "ink-2"
        } else {
            m
        }
    };
    let is_preview = model.eq_ignore_ascii_case("ink-preview");
    let rate = sample_rate.clamp(8_000, 48_000);
    let version = {
        let v = settings.cartesia_version.trim();
        if v.is_empty() {
            DEFAULT_VERSIONS
        } else {
            v
        }
    };

    {
        let mut pairs = url.query_pairs_mut();
        pairs.clear();
        pairs.append_pair("model", model);
        pairs.append_pair("encoding", "pcm_s16le");
        pairs.append_pair("sample_rate", &rate.to_string());
        pairs.append_pair("cartesia_version", version);

        // Per Cartesia docs, `language_hint` is supported on `ink-preview` only (`ink-2` errors).
        let lang = settings.language.trim();
        if is_preview && !lang.is_empty() {
            pairs.append_pair("language_hint", lang);
        }

        // Keyterms from the vocabulary prompt (comma or newline separated).
        let (max_terms, max_chars) = if is_preview { (500, 5000) } else { (100, 1200) };
        let mut count = 0usize;
        let mut total_chars = 0usize;
        for term in settings.prompt.split([',', '\n']) {
            let term = term.trim();
            if term.is_empty() {
                continue;
            }
            let chars = term.chars().count();
            if count >= max_terms || total_chars + chars > max_chars {
                break;
            }
            pairs.append_pair("keyterm", term);
            count += 1;
            total_chars += chars;
        }
    }

    // Cartesia's docs specify `%20` for spaces inside multi-word keyterms.
    if let Some(q) = url.query() {
        let percent_spaces = q.replace('+', "%20");
        url.set_query(Some(&percent_spaces));
    }

    if url.as_str().len() > 7800 {
        return Err(TranscribeError::BadRequest(
            "Vocabulary prompt is too long for Cartesia WebSocket URL (max ~8 KB)".into(),
        ));
    }

    Ok(url)
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type")]
enum ServerEvent {
    #[serde(rename = "connected")]
    Connected {},
    #[serde(rename = "turn.start")]
    TurnStart {},
    #[serde(rename = "turn.update")]
    TurnUpdate {
        #[serde(default)]
        transcript: String,
    },
    #[serde(rename = "turn.eager_end")]
    TurnEagerEnd {
        #[serde(default)]
        transcript: String,
    },
    #[serde(rename = "turn.resume")]
    TurnResume {},
    #[serde(rename = "turn.end")]
    TurnEnd {
        #[serde(default)]
        transcript: String,
    },
    #[serde(rename = "error")]
    Error {
        #[serde(default)]
        status_code: u16,
        #[serde(default)]
        title: String,
        #[serde(default)]
        message: String,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Default)]
struct TurnAccumulator {
    completed: Vec<String>,
    current: String,
}

impl TurnAccumulator {
    fn handle_text(&mut self, payload: &str) -> Result<(), TranscribeError> {
        let Ok(event) = serde_json::from_str::<ServerEvent>(payload) else {
            return Ok(());
        };
        match event {
            ServerEvent::Connected {}
            | ServerEvent::TurnStart {}
            | ServerEvent::TurnResume {}
            | ServerEvent::Unknown => Ok(()),
            ServerEvent::TurnUpdate { transcript } | ServerEvent::TurnEagerEnd { transcript } => {
                if !transcript.trim().is_empty() {
                    self.current = transcript;
                }
                Ok(())
            }
            ServerEvent::TurnEnd { transcript } => {
                let text = transcript.trim();
                if !text.is_empty() {
                    self.completed.push(text.to_string());
                } else if !self.current.trim().is_empty() {
                    self.completed.push(self.current.trim().to_string());
                }
                self.current.clear();
                Ok(())
            }
            ServerEvent::Error {
                status_code,
                title,
                message,
            } => {
                let detail = match (title.trim().is_empty(), message.trim().is_empty()) {
                    (false, false) => format!("{}: {}", title.trim(), message.trim()),
                    (false, true) => title.trim().to_string(),
                    (true, false) => message.trim().to_string(),
                    (true, true) => "Cartesia returned an error".to_string(),
                };
                Err(match status_code {
                    401 | 403 => TranscribeError::Unauthorized,
                    400 | 422 => TranscribeError::BadRequest(detail),
                    404 => TranscribeError::NotFound(detail),
                    0 => TranscribeError::BadRequest(detail),
                    code => TranscribeError::Server(code, detail),
                })
            }
        }
    }

    fn finish(mut self) -> Result<String, TranscribeError> {
        let trailing = self.current.trim();
        if !trailing.is_empty() {
            self.completed.push(trailing.to_string());
        }
        let joined = self.completed.join(" ");
        let trimmed = joined.trim().to_string();
        if trimmed.is_empty() {
            Err(TranscribeError::Empty)
        } else {
            Ok(trimmed)
        }
    }
}

/// Open a TCP connection and explicitly upgrade with `Connector::Rustls` (or `Plain`
/// for `ws://`) so Cargo feature unification with `native-tls` never swaps out the
/// stream type behind our back.
fn connect_ws(
    url: &Url,
    api_key: &str,
    version: &str,
) -> Result<WebSocket<MaybeTlsStream<TcpStream>>, TranscribeError> {
    let host = url
        .host_str()
        .ok_or_else(|| TranscribeError::BadRequest("Cartesia URL is missing a host".into()))?;
    let port = url
        .port_or_known_default()
        .ok_or_else(|| TranscribeError::BadRequest("Cartesia URL has unknown port".into()))?;

    let addrs: Vec<_> = (host, port)
        .to_socket_addrs()
        .map_err(|e| TranscribeError::Network(format!("DNS lookup failed: {e}")))?
        .collect();

    let mut tcp = None;
    let mut last_err = None;
    for addr in addrs {
        match TcpStream::connect_timeout(&addr, Duration::from_secs(10)) {
            Ok(s) => {
                tcp = Some(s);
                break;
            }
            Err(e) => last_err = Some(e),
        }
    }
    let tcp = tcp.ok_or_else(|| {
        TranscribeError::Network(format!(
            "could not connect to {host}:{port}: {}",
            last_err
                .map(|e| e.to_string())
                .unwrap_or_else(|| "no addresses resolved".into())
        ))
    })?;

    let _ = tcp.set_nodelay(true);
    let _ = tcp.set_read_timeout(Some(Duration::from_secs(15)));
    let _ = tcp.set_write_timeout(Some(Duration::from_secs(15)));

    let mut request = url
        .as_str()
        .into_client_request()
        .map_err(|e| TranscribeError::BadRequest(format!("invalid WebSocket request: {e}")))?;

    let key_hdr = HeaderValue::from_str(api_key)
        .map_err(|_| TranscribeError::BadRequest("API key contains invalid characters".into()))?;
    request.headers_mut().insert("X-API-Key", key_hdr);
    let version_hdr = HeaderValue::from_str(version).map_err(|_| {
        TranscribeError::BadRequest("Cartesia version has invalid characters".into())
    })?;
    request
        .headers_mut()
        .insert("Cartesia-Version", version_hdr);

    let connector = if url.scheme() == "wss" {
        Connector::Rustls(rustls_config())
    } else {
        Connector::Plain
    };

    let (ws, _) = tungstenite::client_tls_with_config(request, tcp, None, Some(connector))
        .map_err(|e| match e {
            HandshakeError::Failure(err) => map_connect_error(err),
            HandshakeError::Interrupted(_) => {
                TranscribeError::Network("WebSocket handshake interrupted".into())
            }
        })?;

    Ok(ws)
}

fn raw_tcp(ws: &WebSocket<MaybeTlsStream<TcpStream>>) -> &TcpStream {
    match ws.get_ref() {
        MaybeTlsStream::Plain(s) => s,
        MaybeTlsStream::Rustls(s) => s.get_ref(),
        _ => {
            // connect_ws only ever constructs Plain or Rustls streams; anything
            // else means a feature-unification surprise. Fail soft, not panic.
            unreachable!("connect_ws only constructs Plain or Rustls streams")
        }
    }
}

/// Send a message, tolerating short write stalls but never pretending success
/// when the frame is still sitting in the buffer.
fn send_nonblocking(
    ws: &mut WebSocket<MaybeTlsStream<TcpStream>>,
    msg: Message,
) -> Result<(), WsError> {
    match ws.write(msg) {
        Ok(()) => {}
        Err(ref e) if is_would_block(e) => {}
        Err(e) => return Err(e),
    }
    for _ in 0..50 {
        match ws.flush() {
            Ok(()) => return Ok(()),
            Err(ref e) if is_would_block(e) => thread::sleep(Duration::from_millis(2)),
            Err(e) => return Err(e),
        }
    }
    // Not flushed: let the caller treat it as a network failure rather than
    // silently dropping the tail of the recording.
    Err(WsError::Io(std::io::Error::new(
        ErrorKind::TimedOut,
        "websocket send stalled",
    )))
}

fn is_would_block(err: &WsError) -> bool {
    matches!(
        err,
        WsError::Io(io_err)
            if matches!(io_err.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut)
    )
}

fn is_read_timeout(err: &WsError) -> bool {
    matches!(
        err,
        WsError::Io(io_err) if io_err.kind() == ErrorKind::TimedOut
    )
}

fn map_connect_error(err: WsError) -> TranscribeError {
    match err {
        WsError::Http(resp) => {
            let code = resp.status().as_u16();
            let body = resp
                .body()
                .as_deref()
                .map(|b| String::from_utf8_lossy(b).trim().to_string())
                .unwrap_or_default();
            match code {
                401 | 403 => TranscribeError::Unauthorized,
                400 | 422 => TranscribeError::BadRequest(if body.is_empty() {
                    format!("HTTP {code}")
                } else {
                    body
                }),
                404 => TranscribeError::NotFound(if body.is_empty() {
                    format!("HTTP {code}")
                } else {
                    body
                }),
                _ => TranscribeError::Server(code, body),
            }
        }
        other => TranscribeError::Network(other.to_string()),
    }
}

fn run_session(
    settings: &Settings,
    device_rate: u32,
    audio_rx: Receiver<Vec<f32>>,
    stop: &AtomicBool,
    cancel: &AtomicBool,
) -> Result<String, TranscribeError> {
    if settings.api_key.trim().is_empty() {
        return Err(TranscribeError::Unauthorized);
    }

    let wire_rate = audio::streaming_rate_for(device_rate).clamp(8_000, 48_000);
    let url = build_ws_url(settings, wire_rate)?;
    let version = {
        let v = settings.cartesia_version.trim();
        if v.is_empty() {
            DEFAULT_VERSIONS
        } else {
            v
        }
    };
    let mut ws = connect_ws(&url, settings.api_key.trim(), version)?;
    let _ = raw_tcp(&ws).set_nonblocking(true);

    let mut acc = TurnAccumulator::default();
    let mut sent_bytes = 0usize;
    let mut audio_done = false;

    let push_audio = |ws: &mut WebSocket<MaybeTlsStream<TcpStream>>,
                      chunk: &[f32],
                      sent: &mut usize|
     -> Result<(), TranscribeError> {
        let pcm = audio::chunk_to_pcm(chunk, device_rate, wire_rate);
        if pcm.is_empty() {
            return Ok(());
        }
        *sent += pcm.len();
        send_nonblocking(ws, Message::Binary(pcm.into()))
            .map_err(|e| TranscribeError::Network(format!("failed sending audio chunk: {e}")))
    };

    // Phase 1: stream live audio while continuously draining server events.
    while !audio_done {
        if cancel.load(Ordering::Relaxed) {
            let _ = raw_tcp(&ws).set_nonblocking(false);
            let _ = ws.close(None);
            return Err(TranscribeError::Empty);
        }
        // Explicit stop beats waiting for the sender to be dropped.
        if stop.load(Ordering::Relaxed) {
            break;
        }

        match audio_rx.recv_timeout(Duration::from_millis(30)) {
            Ok(chunk) => {
                push_audio(&mut ws, &chunk, &mut sent_bytes)?;
                loop {
                    match audio_rx.try_recv() {
                        Ok(more) => push_audio(&mut ws, &more, &mut sent_bytes)?,
                        Err(TryRecvError::Empty) => break,
                        Err(TryRecvError::Disconnected) => {
                            audio_done = true;
                            break;
                        }
                    }
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                audio_done = true;
            }
        }

        // Drain all server events immediately without blocking.
        loop {
            match ws.read() {
                Ok(Message::Text(text)) => acc.handle_text(&text)?,
                Ok(Message::Close(_)) => return acc.finish(),
                Ok(_) => {}
                Err(ref e) if is_would_block(e) => break,
                Err(WsError::ConnectionClosed | WsError::AlreadyClosed) => return acc.finish(),
                Err(e) => return Err(TranscribeError::Network(e.to_string())),
            }
        }
    }

    // Drain anything the recorder flushed after the stop flag was raised.
    while let Ok(chunk) = audio_rx.try_recv() {
        push_audio(&mut ws, &chunk, &mut sent_bytes)?;
    }

    let _ = raw_tcp(&ws).set_nonblocking(false);

    if cancel.load(Ordering::Relaxed) {
        let _ = ws.close(None);
        return Err(TranscribeError::Empty);
    }

    // Require at least ~100 ms of audio at `wire_rate` Hz (2 bytes per sample).
    let chunk_100ms_bytes = (wire_rate as usize * 2) / 10;
    if sent_bytes < chunk_100ms_bytes {
        let _ = ws.close(None);
        return Err(TranscribeError::BadRequest(
            "recording was too short — hold the key a moment longer".into(),
        ));
    }

    // Pad 300 ms of trailing silence so the streaming decoder cleanly emits the
    // final word instead of clipping on abrupt key release.
    let silence_chunk = vec![0u8; chunk_100ms_bytes];
    for _ in 0..3 {
        let _ = ws.send(Message::Binary(silence_chunk.clone().into()));
    }

    // Phase 2: send Cartesia's close command so the server flushes all buffered audio.
    let _ = raw_tcp(&ws).set_read_timeout(Some(Duration::from_secs(12)));
    let _ = ws.flush();
    ws.send(Message::Text(r#"{"type":"close"}"#.into()))
        .map_err(|e| TranscribeError::Network(format!("failed closing Cartesia stream: {e}")))?;

    loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = ws.close(None);
            return Err(TranscribeError::Empty);
        }
        match ws.read() {
            Ok(Message::Text(text)) => acc.handle_text(&text)?,
            Ok(Message::Close(_)) => break,
            Ok(_) => {}
            Err(WsError::ConnectionClosed | WsError::AlreadyClosed) => break,
            Err(ref e) if is_read_timeout(e) => {
                return Err(TranscribeError::Network(
                    "timed out waiting for Cartesia to finish the transcript".into(),
                ))
            }
            Err(ref e) if is_would_block(e) => break,
            Err(WsError::Io(ref io_err))
                if matches!(
                    io_err.kind(),
                    ErrorKind::UnexpectedEof | ErrorKind::ConnectionReset
                ) =>
            {
                break;
            }
            Err(e) => return Err(TranscribeError::Network(e.to_string())),
        }
    }

    acc.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings_with(model: &str, url: &str, language: &str) -> Settings {
        Settings {
            base_url: url.into(),
            model: model.into(),
            language: language.into(),
            prompt: "Cartesia, Ink 2".into(),
            ..Default::default()
        }
    }

    #[test]
    fn builds_ink2_url_without_language_hint() {
        let s = settings_with("ink-2", "wss://api.cartesia.ai/stt/turns/websocket", "en");
        let url = build_ws_url(&s, 48_000).unwrap();
        let q = url.query().unwrap();
        assert!(q.contains("model=ink-2"));
        assert!(q.contains("encoding=pcm_s16le"));
        assert!(q.contains("sample_rate=48000"));
        assert!(q.contains("cartesia_version=2026-08-14"));
        assert!(!q.contains("language_hint"));
        assert!(q.contains("keyterm=Cartesia"));
        assert!(q.contains("keyterm=Ink%202"));
    }

    #[test]
    fn builds_ink_preview_url_with_language_hint_and_https_normalization() {
        let s = settings_with("ink-preview", "https://api.cartesia.ai", "en");
        let url = build_ws_url(&s, 16_000).unwrap();
        assert_eq!(url.scheme(), "wss");
        assert_eq!(url.path(), "/stt/turns/websocket");
        assert!(url.query().unwrap().contains("language_hint=en"));
    }

    #[test]
    fn api_version_is_configurable() {
        let mut s = settings_with("ink-2", "wss://api.cartesia.ai", "");
        s.cartesia_version = "2099-01-01".into();
        let url = build_ws_url(&s, 16_000).unwrap();
        assert!(url.query().unwrap().contains("cartesia_version=2099-01-01"));
    }

    #[test]
    fn accumulates_multiple_turns_and_handles_errors() {
        let mut acc = TurnAccumulator::default();
        acc.handle_text(r#"{"type":"connected","request_id":"1"}"#)
            .unwrap();
        acc.handle_text(r#"{"type":"turn.update","transcript":"Hello","request_id":"1"}"#)
            .unwrap();
        acc.handle_text(r#"{"type":"turn.end","transcript":"Hello world.","request_id":"1"}"#)
            .unwrap();
        acc.handle_text(r#"{"type":"turn.end","transcript":"","request_id":"1"}"#)
            .unwrap();
        acc.handle_text(r#"{"type":"turn.update","transcript":"Second turn","request_id":"1"}"#)
            .unwrap();
        assert_eq!(acc.finish().unwrap(), "Hello world. Second turn");

        let mut err_acc = TurnAccumulator::default();
        let err = err_acc
            .handle_text(
                r#"{"type":"error","status_code":401,"title":"Unauthorized","message":"bad key"}"#,
            )
            .unwrap_err();
        assert!(matches!(err, TranscribeError::Unauthorized));
    }

    #[test]
    fn finish_without_a_thread_fails_instead_of_hanging() {
        let cancel = Arc::new(AtomicBool::new(false));
        let session = CartesiaSession {
            stop: Arc::new(AtomicBool::new(false)),
            cancel,
            handle: None,
        };
        assert!(matches!(session.finish(), Err(TranscribeError::Network(_))));
    }
}
