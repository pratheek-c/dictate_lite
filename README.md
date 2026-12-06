# Dictate Lite

A lightweight Windows dictation app that lives in the tray. Press **Ctrl + Space** anywhere, speak,
and the transcript is pasted into whatever app has focus.

Works with any **OpenAI-compatible** speech-to-text endpoint (OpenAI, Groq, DeepInfra, local Whisper
servers, LM Studio…) or with **Cartesia's realtime WebSocket STT**, so you can pick your own base
URL, API key and model.

## Features

- **Global hotkey** — Ctrl+Space, in *tap to start/stop* or *hold to talk* mode. Detected by a
  15 ms poll, not a busy-spin, so holding the key does not burn a CPU core.
- **Floating pill overlay** — appears only while dictating (and briefly on errors), then unmounts
  its DOM so the compositor sleeps.
- **Provider presets** — OpenAI, Groq, DeepInfra, Cartesia, and Local. Each provider keeps its own
  API key and last-used model, so switching back and forth never loses credentials.
- **Two transports** — HTTP `POST /audio/transcriptions` or Cartesia realtime STT over a
  WebSocket (chosen per endpoint, stored in settings).
- **Keeps going when the network does not** — recording, injection and the hotkey stay responsive
  while a request is in flight; requests time out after 30 s and can be cancelled.
- **Clean transcripts** — optional filler-word removal (`um`, `uh`) and tidy formatting.
- **Credentials encrypted at rest** with Windows DPAPI (per-user).
- **Session history** — the last 25 transcripts, each re-copyable with one click.

## Setup

```bash
dx serve --platform desktop    # development
dx build --platform desktop --release
```

On first launch, open the settings window and either click a provider preset or fill in:

| Field     | Example                        |
|-----------|--------------------------------|
| Base URL  | `https://api.openai.com/v1`    |
| API Key   | `sk-…`                         |
| Model     | `whisper-1`                    |

Values are saved as you type (on blur) and again on **Save**. They live in
`%APPDATA%\dictate_lite\settings.json`; API keys are encrypted with DPAPI before they are written.

### How text gets inserted

The transcript is placed on the clipboard and Ctrl+V is synthesized for you. It is **left on the
clipboard**, so pressing Ctrl+V again re-pastes the last transcript, and every entry in the
Activity tab has its own **Copy** button.

If Dictate Lite itself has focus when a transcript is ready (for example while you are editing
settings), nothing is pasted — the text goes to the clipboard and the app tells you so, rather than
typing into a settings field.

### Tray and startup

Closing the window hides it to the tray; **Quit** lives in the tray menu and in the settings
footer. **Launch at Windows login** writes `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`
and starts the app with `--hidden`; the checkbox is read back from the registry at startup.

## Architecture

The hotkey, audio capture, and all network calls run on native threads, never inside the webview,
so the UI stays flat when idle and a slow endpoint cannot stall dictation.

```
┌───────────── tao event loop / Dioxus webviews ─────────────┐
│  main window  : settings + activity                        │
│  pill window  : frameless, transparent, always on top       │
└────────────────────────────────────────────────────────────┘
        ▲ EngineEvent                    │ Command
        │                                ▼
┌──────────────── background threads ────────────────────────┐
│  hotkey  : 15 ms GetAsyncKeyState poll (press + release)   │
│  worker  : cpal capture → WAV → spawn request → inject     │
│  request : HTTP transcriptions, or Cartesia WS finalize    │
└────────────────────────────────────────────────────────────┘
```

| File | Role |
|------|------|
| `src/engine.rs` | Commands, events, worker loop, dictation state machine |
| `src/hotkey.rs` | Global Ctrl+Space press/release detection |
| `src/audio.rs` | `cpal` capture, resample, silence/level handling, WAV encoding |
| `src/transcribe.rs` | OpenAI-compatible `/audio/transcriptions` + `/models` |
| `src/cartesia.rs` | Cartesia realtime STT WebSocket client |
| `src/inject.rs` | Clipboard + Ctrl+V insertion (with a focus guard) |
| `src/format.rs` | Filler removal and formatting |
| `src/settings.rs` | Persisted configuration, DPAPI secrets, autostart |
| `src/single_instance.rs` | Named-event guard that wakes the existing window |
| `src/log.rs` | Rotating debug log (`DICTATE_DEBUG=1`) |
| `src/ui/settings.rs` | Window shell: header, tabs, footer |
| `src/ui/{endpoint,transcription,behaviour,activity}.rs` | Settings cards and the Activity tab |
| `src/ui/atoms.rs` | Shared class strings, toggle row, meter, timer |
| `src/ui/overlay.rs`, `src/ui/pill.rs` | Floating recording indicator |

Debug logging to `%APPDATA%\dictate_lite\debug.log` (rotated at 5 MB):

```bash
set DICTATE_DEBUG=1 && dictate_lite.exe
```

## Development

```bash
cargo test                       # unit tests
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```

### Tailwind

`assets/tailwind.css` is **generated** and committed so `dx build` needs no Node toolchain.
After changing a class in RSX, regenerate it:

```bash
npm install
./scripts/tailwind.sh          # or: npm run build:css
./scripts/tailwind.sh --check  # what CI runs
```

### Icons

`assets/icon.png` and `assets/icon.ico` are generated from source by an example:

```bash
cargo run --example make_icon
```

## Tests

`cargo test` covers filler removal (including Malayalam input), transcript formatting, settings
persistence and migration, provider key switching, DPAPI secret round-tripping, WAV headers,
anti-aliased resampling, silence rejection, stream-rate selection, hotkey mode mapping, Cartesia
URL building, turn accumulation, and error-envelope parsing.
