# Dictate Lite

A lightweight Windows dictation app that lives in the background. Press **Ctrl + Space** anywhere,
speak, and the transcript is pasted into whatever app has focus.

Works with any **OpenAI-compatible** speech-to-text endpoint (OpenAI, Groq, local Whisper servers,
LM Studio, etc.), so you can pick your own base URL, API key, and model.

## Features

- **Global hotkey** — Ctrl + Space, in either *tap to start/stop* or *hold to talk* mode.
- **Floating pill overlay** — a small recording indicator appears while you speak.
- **Configurable endpoint** — base URL, API key, model, optional language hint.
- **Model discovery** — `Fetch models` lists what your endpoint offers.
- **Clean transcripts** — optional filler-word removal (`um`, `uh`) and tidy formatting.
- **Low overhead** — the microphone stream only opens while recording; an idle app uses ~35 MB and no CPU.

## Setup

```bash
dx serve --platform desktop    # development
dx build --platform desktop --release
```

On first launch, open the settings window and fill in:

| Field     | Example                        |
|-----------|--------------------------------|
| Base URL  | `https://api.openai.com/v1`    |
| API Key   | `sk-…`                         |
| Model     | `whisper-1`                    |

Values are saved to `%APPDATA%\dictate_lite\settings.json` as you type (on blur), and again on **Save**.

You can paste the most recent transcript with Ctrl+V — the app puts it on the clipboard and
sends Ctrl+V for you.

## Architecture

The hotkey, audio capture, and HTTP calls all run on native threads, never inside the webview,
so the UI stays flat when idle.

```
┌───────────── tao event loop / Dioxus webviews ─────────────┐
│  main window  : connection + behaviour settings            │
│  pill window  : frameless, transparent, always on top      │
└────────────────────────────────────────────────────────────┘
        ▲ EngineEvent                    │ Command
        │                                ▼
┌──────────────── background threads ────────────────────────┐
│  hotkey : Dioxus shortcut registry (Ctrl+Space)            │
│  worker : cpal capture → 16 kHz mono WAV → POST → paste    │
└────────────────────────────────────────────────────────────┘
```

| File | Role |
|------|------|
| `src/engine.rs` | Commands, events, worker thread, dictation state machine |
| `src/audio.rs` | `cpal` capture, linear resample, in-memory WAV encoding |
| `src/transcribe.rs` | OpenAI-compatible `/audio/transcriptions` + `/models` |
| `src/inject.rs` | Clipboard + Ctrl+V text insertion |
| `src/format.rs` | Filler removal and formatting |
| `src/settings.rs` | Persisted configuration |
| `src/ui/settings.rs` | Main window (Tailwind) |
| `src/ui/pill.rs`, `overlay.rs` | Floating recording indicator |

Debug logging to `%APPDATA%\dictate_lite\debug.log`:

```bash
set DICTATE_DEBUG=1 && dictate_lite.exe
```

## Tests

```bash
cargo test
```

Covers filler removal, transcript formatting, and settings persistence/round-tripping.
