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
use dioxus::desktop::trayicon::menu::{Menu, MenuItem, PredefinedMenuItem};
use dioxus::desktop::trayicon::{
    init_tray_icon, DioxusTrayIcon, MouseButton, MouseButtonState, TrayIconEvent,
};
use dioxus::desktop::{
    icon_from_memory, use_tray_icon_event_handler, use_tray_menu_event_handler, Config,
    WindowCloseBehaviour,
};
use dioxus::prelude::*;
use futures_util::StreamExt;
use std::sync::{Mutex, OnceLock};

use crate::engine::{Command, EngineEvent, EngineHandle, Status};
use crate::settings::Settings;
use crate::ui::overlay::{Overlay, SharedOverlay};
use crate::ui::settings::SettingsWindow;
use crate::ui::{AppCtx, Notice, TranscriptEntry, APP_ICON_PNG};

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
    let start_hidden = settings.start_hidden;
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
        .with_inner_size(LogicalSize::new(540.0, 710.0))
        .with_min_inner_size(LogicalSize::new(460.0, 560.0))
        .with_always_on_top(false)
        .with_visible(!start_hidden)
        .with_window_icon(icon_from_memory(APP_ICON_PNG).ok())
        .with_theme(Some(dioxus::desktop::tao::window::Theme::Light));

    let config = Config::new()
        .with_menu(None)
        .with_window(window)
        .with_background_color((247, 247, 248, 255))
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

    let mut settings_signal = use_signal(|| settings.clone());
    let mut saved_settings = use_signal(|| settings);
    let mut status = use_signal(|| Status::Idle);
    let mut models = use_signal(Vec::<String>::new);
    let mut fetching_models = use_signal(|| false);
    let mut notice = use_signal(|| None::<Notice>);
    let mut history = use_signal(Vec::<TranscriptEntry>::new);
    let engine_signal = use_signal(|| Some(engine.clone()));

    // Register a system tray icon so hiding the main window never strands the user.
    use_hook(|| {
        let menu = Menu::new();
        let show = MenuItem::with_id("show", "Open Dictate Lite", true, None);
        let toggle = MenuItem::with_id("toggle", "Start / Stop Dictation", true, None);
        let sep1 = PredefinedMenuItem::separator();
        let lang_auto = MenuItem::with_id("lang_auto", "Language: Auto", true, None);
        let lang_en = MenuItem::with_id("lang_en", "Language: English (en)", true, None);
        let lang_ml = MenuItem::with_id("lang_ml", "Language: Malayalam (ml)", true, None);
        let sep2 = PredefinedMenuItem::separator();
        let quit = MenuItem::with_id("quit", "Quit", true, None);
        let _ = menu.append_items(&[
            &show, &toggle, &sep1, &lang_auto, &lang_en, &lang_ml, &sep2, &quit,
        ]);

        let icon = icon_from_memory::<DioxusTrayIcon>(APP_ICON_PNG).ok();
        let tray = init_tray_icon(menu, icon);
        let _ = tray.set_tooltip(Some("Dictate Lite — Ctrl + Space"));
    });

    use_tray_icon_event_handler(move |event| {
        let should_show = matches!(
            event,
            TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } | TrayIconEvent::DoubleClick {
                button: MouseButton::Left,
                ..
            }
        );
        if should_show {
            let win = dioxus::desktop::window();
            win.set_minimized(false);
            win.set_visible(true);
            win.set_focus();
        }
    });

    {
        let engine_for_menu = engine.clone();
        use_tray_menu_event_handler(move |event| match event.id().as_ref() {
            "show" => {
                let win = dioxus::desktop::window();
                win.set_minimized(false);
                win.set_visible(true);
                win.set_focus();
            }
            "toggle" => engine_for_menu.send(Command::Toggle),
            "lang_auto" | "lang_en" | "lang_ml" => {
                let (code, label) = match event.id().as_ref() {
                    "lang_en" => ("en", "English (en)"),
                    "lang_ml" => ("ml", "Malayalam (ml)"),
                    _ => ("", "Auto"),
                };
                settings_signal.write().language = code.to_string();
                let current = settings_signal();
                engine_for_menu.send(Command::Update(current.clone()));
                if current.save().is_ok() {
                    saved_settings.set(current);
                }
                notice.set(Some(Notice::info(format!("Language: {label}"))));
            }
            "quit" => std::process::exit(0),
            _ => {}
        });
    }

    // Single source of truth for status + audio level + language, readable from the pill's webview.
    let shared: SharedOverlay = use_hook(|| {
        SharedOverlay::new(engine.audio_level_cell(), settings_signal.peek().language.clone())
    });
    let overlay = use_hook(|| Overlay::new(shared.clone()));

    {
        let shared = shared.clone();
        use_effect(move || {
            shared.set_language(settings_signal().language);
        });
    }

    use_context_provider(|| AppCtx {
        engine: engine_signal,
        settings: settings_signal,
        saved_settings,
        status,
        models,
        fetching_models,
        notice,
        history,
    });

    use_hook(move || {
        let receiver = BRIDGE
            .get()
            .and_then(|slot| slot.lock().ok().and_then(|mut guard| guard.take()));

        let Some(mut events) = receiver else {
            return;
        };

        spawn(async move {
            let mut next_id = 1u64;
            while let Some(event) = events.next().await {
                match event {
                    EngineEvent::Status(s) => {
                        status.set(s);
                        shared.set_status(s);
                        overlay.sync(s);
                    }
                    EngineEvent::Transcript { text, elapsed_ms } => {
                        let words = text.split_whitespace().count();
                        let entry = TranscriptEntry {
                            id: next_id,
                            text: text.clone(),
                            words,
                            elapsed_ms,
                        };
                        next_id += 1;
                        history.with_mut(|list| {
                            list.insert(0, entry);
                            list.truncate(25);
                        });
                        let secs = elapsed_ms as f64 / 1000.0;
                        notice.set(Some(Notice::success(format!(
                            "Inserted ({secs:.1}s): {}",
                            truncate(&text, 48)
                        ))));
                    }
                    EngineEvent::Error(e) => notice.set(Some(Notice::error(e))),
                    EngineEvent::Models(list) => {
                        let count = list.len();
                        models.set(list);
                        fetching_models.set(false);
                        notice.set(Some(Notice::success(format!(
                            "Loaded {count} model{}",
                            if count == 1 { "" } else { "s" }
                        ))));
                    }
                    EngineEvent::ModelsError(e) => {
                        fetching_models.set(false);
                        notice.set(Some(Notice::error(e)));
                    }
                }
            }
        });
    });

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
