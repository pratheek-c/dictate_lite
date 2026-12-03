mod audio;
mod engine;
mod format;
mod inject;
mod log;
mod settings;
mod transcribe;
mod ui;

use dioxus::desktop::tao::dpi::LogicalSize;
use dioxus::desktop::tao::window::WindowBuilder;
use dioxus::desktop::{Config, WindowCloseBehaviour};
use dioxus::prelude::*;
use futures_util::StreamExt;
use std::sync::{Mutex, OnceLock};

use crate::engine::{EngineEvent, EngineHandle, Status};
use crate::settings::Settings;
use crate::ui::overlay::{Overlay, SharedStatus};
use crate::ui::settings::{AppCtx, SettingsWindow};

const TAILWIND_CSS: Asset = asset!("/assets/tailwind.css");

/// Bridge from the native engine threads to the Dioxus runtime. Filled in `main`
/// before launch and taken exactly once by the root component.
static BRIDGE: OnceLock<Mutex<Option<futures_channel::mpsc::UnboundedReceiver<EngineEvent>>>> =
    OnceLock::new();

/// Startup values handed to the root component, which `launch` can only call as a
/// plain `fn`.
static BOOT: OnceLock<(Settings, EngineHandle)> = OnceLock::new();
fn main() {
    let settings = Settings::load();
    let (engine, events) = engine::start(settings.clone());

    // Convert the engine's sync channel into a futures channel the UI can await,
    // so the webview only wakes when something actually happens.
    let (tx, rx) = futures_channel::mpsc::unbounded::<EngineEvent>();
    std::thread::Builder::new()
        .name("dictate-bridge".into())
        .spawn(move || {
            while let Ok(event) = events.recv() {
                if tx.unbounded_send(event).is_err() {
                    break;
                }
            }
        })
        .expect("spawn bridge thread");

    let _ = BRIDGE.set(Mutex::new(Some(rx)));
    let _ = BOOT.set((settings, engine));

    let window = WindowBuilder::new()
        .with_title("Dictate Lite")
        .with_inner_size(LogicalSize::new(560.0, 760.0))
        .with_min_inner_size(LogicalSize::new(460.0, 560.0))
        .with_always_on_top(false)
        .with_window_icon(dioxus::desktop::icon_from_path(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/icon.ico"), None).ok())
        .with_theme(Some(dioxus::desktop::tao::window::Theme::Light));

    let config = Config::new()
        .with_menu(None)
        .with_window(window)
        .with_background_color((250, 243, 238, 255))
        .with_close_behaviour(WindowCloseBehaviour::WindowHides)
        .with_exits_when_last_window_closes(false);

    dioxus::LaunchBuilder::new()
        .with_cfg(config)
        .launch(App);
}

#[component]
fn App() -> Element {
    let (settings, engine) = BOOT
        .get()
        .cloned()
        .expect("BOOT initialised before launch");

    let mut settings_signal = use_signal(|| settings);
    let mut status = use_signal(|| Status::Idle);
    let mut models = use_signal(Vec::<String>::new);
    let mut notice = use_signal(|| None::<String>);
    let engine_signal = use_signal(|| Some(engine.clone()));

    // Single source of truth for the status, readable from the pill's webview.
    let shared: SharedStatus = use_hook(|| SharedStatus::new(Status::Idle));
    let overlay = use_hook(|| Overlay::new(shared.clone()));

    use_context_provider(|| AppCtx {
        engine: engine_signal,
        settings: settings_signal,
        status,
        models,
        notice,
    });

    use_hook(move || {
        let receiver = BRIDGE
            .get()
            .and_then(|slot| slot.lock().ok().and_then(|mut guard| guard.take()));

        let Some(mut events) = receiver else {
            return;
        };

        spawn(async move {
            while let Some(event) = events.next().await {
                match event {
                    EngineEvent::Status(s) => {
                        status.set(s);
                        shared.set(s);
                        overlay.sync(s);
                    }
                    EngineEvent::Transcript(text) => {
                        notice.set(Some(format!("Inserted: {}", truncate(&text, 60))));
                    }
                    EngineEvent::Error(e) => notice.set(Some(e)),
                    EngineEvent::Models(list) => {
                        models.set(list);
                        notice.set(Some("Models loaded".into()));
                    }
                    EngineEvent::ModelsError(e) => notice.set(Some(e)),
                }
            }
        });
    });

    let _ = &mut settings_signal;

    rsx! {
        document::Stylesheet { href: TAILWIND_CSS }
        SettingsWindow {}
    }
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        s.chars().take(max).collect::<String>() + "…"
    }
}
