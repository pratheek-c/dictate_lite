#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audio;
mod cartesia;
mod engine;
mod format;
mod hotkey;
mod inject;
mod log;
mod settings;
mod single_instance;
mod transcribe;
mod ui;

use dioxus::desktop::tao::dpi::LogicalSize;
use dioxus::desktop::tao::window::WindowBuilder;
use dioxus::desktop::trayicon::menu::{Menu, MenuItem, PredefinedMenuItem};
use dioxus::desktop::trayicon::{
    DioxusTrayIcon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent,
};
use dioxus::desktop::{
    icon_from_memory, use_tray_icon_event_handler, use_tray_menu_event_handler, Config,
    WindowCloseBehaviour,
};
use dioxus::prelude::*;
use futures_util::StreamExt;
use std::sync::atomic::AtomicBool;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use crate::engine::{Command, EngineEvent, EngineHandle, Status};
use crate::settings::Settings;
use crate::ui::overlay::{Overlay, SharedOverlay};
use crate::ui::settings::SettingsWindow;
use crate::ui::{AppCtx, NoticeKind, TranscriptEntry, APP_ICON_PNG};

const TAILWIND_CSS: Asset = asset!("/assets/tailwind.css");

/// Bridge from the native engine threads to the Dioxus runtime. Filled in `main`
/// before launch and taken exactly once by the root component.
static BRIDGE: OnceLock<Mutex<Option<futures_channel::mpsc::UnboundedReceiver<EngineEvent>>>> =
    OnceLock::new();

/// Startup values handed to the root component, which `launch` can only call as a
/// plain `fn`.
static BOOT: OnceLock<(Settings, EngineHandle)> = OnceLock::new();

/// Kept alive so the detector can be stopped on shutdown if that is ever needed.
static HOTKEY: OnceLock<std::sync::Arc<AtomicBool>> = OnceLock::new();

/// Meter cadence for both the in-window meter and the pill.
const METER_INTERVAL: Duration = Duration::from_millis(50);

fn main() {
    // A panic in any thread must leave a trace: release builds have no console.
    std::panic::set_hook(Box::new(|info| {
        crate::dlog!("[panic] {info}");
    }));

    let wake_handle = match single_instance::acquire() {
        single_instance::Instance::Primary(h) => h,
        single_instance::Instance::AlreadyRunning => return,
    };

    let settings = Settings::load();
    // Only start hidden when launched via Windows startup (`--hidden`); manual launches
    // from the Start Menu or shortcut always open the window visibly.
    let start_hidden = std::env::args().any(|arg| arg == "--hidden");
    let (engine, events) = engine::start(settings.clone());

    // Global Ctrl+Space detection feeds commands straight into the engine.
    let hotkey_engine = engine.clone();
    let _ = HOTKEY.set(hotkey::spawn(move |state| {
        hotkey_engine.send(Command::Hotkey(state));
    }));

    // Convert the engine's sync channel into a futures channel the UI can await,
    // so the webview only wakes when something actually happens.
    let (tx, rx) = futures_channel::mpsc::unbounded::<EngineEvent>();
    {
        let wake_tx = tx.clone();
        single_instance::watch_for_wake(wake_handle, move || {
            let _ = wake_tx.unbounded_send(EngineEvent::ShowWindow);
        });
    }
    if let Err(e) = std::thread::Builder::new()
        .name("dictate-bridge".into())
        .spawn(move || {
            while let Ok(event) = events.recv() {
                if tx.unbounded_send(event).is_err() {
                    break;
                }
            }
        })
    {
        crate::dlog!("[boot] could not start the bridge thread: {e}");
    }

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
        .with_tray_icon_show_window_on_click(false)
        .with_close_behaviour(WindowCloseBehaviour::WindowHides)
        .with_exits_when_last_window_closes(false);

    dioxus::LaunchBuilder::new().with_cfg(config).launch(App);
}

#[component]
fn App() -> Element {
    let Some((settings, engine)) = BOOT.get().cloned() else {
        return rsx! {
            div { class: "grid h-screen place-items-center bg-[#f7f7f8] text-zinc-700",
                "Dictate Lite failed to start — check debug.log."
            }
        };
    };

    let mut settings_signal = use_signal(|| settings.clone());
    let saved_settings = use_signal(|| settings);
    let mut status = use_signal(|| Status::Idle);
    let mut models = use_signal(Vec::<String>::new);
    let mut fetching_models = use_signal(|| false);
    let notice = use_signal(|| None::<crate::ui::Notice>);
    let notice_seq = use_signal(|| 0u64);
    let history = use_signal(Vec::<TranscriptEntry>::new);
    let mut level = use_signal(|| 0.0f32);
    let mut elapsed = use_signal(|| 0u64);
    let mut tick = use_signal(|| 0u64);
    let engine_signal = use_signal(|| Some(engine.clone()));

    let ctx = AppCtx {
        engine: engine_signal,
        settings: settings_signal,
        saved_settings,
        status,
        models,
        fetching_models,
        notice,
        notice_seq,
        history,
        level,
        elapsed,
        tick,
    };
    use_context_provider(|| ctx);

    // Single source of truth for status + audio level, readable from the pill's webview.
    let shared: SharedOverlay = use_hook(|| SharedOverlay::new(engine.audio_level_cell()));
    let overlay = use_hook(|| Overlay::new(shared.clone()));

    // Create the pill window up-front (hidden) so the first dictation is instant.
    {
        let overlay = overlay.clone();
        use_effect(move || overlay.prepare());
    }

    // One metering loop for the whole window; cards subscribe to the signals they use.
    {
        let shared = shared.clone();
        use_effect(move || {
            if status() != Status::Recording {
                if *level.peek() != 0.0 {
                    level.set(0.0);
                }
                if *elapsed.peek() != 0 {
                    elapsed.set(0);
                }
                return;
            }
            let Some(engine) = (engine_signal)() else {
                return;
            };
            let shared = shared.clone();
            spawn(async move {
                while *status.peek() == Status::Recording {
                    level.set(engine.audio_level());
                    elapsed.set(shared.elapsed_secs());
                    tick.with_mut(|t| *t = t.wrapping_add(1));
                    tokio::time::sleep(METER_INTERVAL).await;
                }
                level.set(0.0);
                elapsed.set(0);
            });
        });
    }

    // Register a system tray icon without panicking if the shell tray isn't ready yet.
    use_hook(|| {
        let menu = Menu::new();
        let show = MenuItem::with_id("show", "Open Dictate Lite", true, None);
        let toggle = MenuItem::with_id("toggle", "Start / Stop Dictation", true, None);
        let sep1 = PredefinedMenuItem::separator();
        let lang_en = MenuItem::with_id("lang_en", "Language: English", true, None);
        let lang_auto = MenuItem::with_id("lang_auto", "Language: Auto", true, None);
        let sep2 = PredefinedMenuItem::separator();
        let quit = MenuItem::with_id("quit", "Quit", true, None);
        let _ = menu.append_items(&[&show, &toggle, &sep1, &lang_en, &lang_auto, &sep2, &quit]);

        let mut builder = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .with_tooltip("Dictate Lite — Ctrl + Space");
        if let Ok(icon) = icon_from_memory::<DioxusTrayIcon>(APP_ICON_PNG) {
            builder = builder.with_icon(icon);
        }
        match builder.build() {
            Ok(tray) => {
                provide_context(tray);
            }
            Err(e) => {
                // Quit is still reachable from the settings footer.
                crate::dlog!("[tray] failed to create tray icon: {e}");
                ctx.notify(
                    NoticeKind::Error,
                    "System tray unavailable — use Quit in the footer",
                );
            }
        }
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
            show_main_window();
        }
    });

    {
        let engine_for_menu = engine.clone();
        use_tray_menu_event_handler(move |event| match event.id().as_ref() {
            "show" => show_main_window(),
            "toggle" => engine_for_menu.send(Command::Toggle),
            "lang_en" | "lang_auto" => {
                let (code, label) = if event.id().as_ref() == "lang_en" {
                    ("en", "English")
                } else {
                    ("", "Auto")
                };
                settings_signal.write().language = code.to_string();
                ctx.persist(false);
                ctx.notify(NoticeKind::Info, format!("Language: {label}"));
            }
            "quit" => std::process::exit(0),
            _ => {}
        });
    }

    // Drain engine events inside the Dioxus runtime.
    use_hook(move || {
        let receiver = BRIDGE
            .get()
            .and_then(|slot| slot.lock().ok().and_then(|mut guard| guard.take()));

        let Some(mut events) = receiver else {
            crate::dlog!("[boot] engine event bridge was already taken");
            return;
        };

        spawn(async move {
            let mut next_id = 1u64;
            while let Some(event) = events.next().await {
                match event {
                    EngineEvent::Status(next) => {
                        status.set(next);
                        shared.set_status(next);
                        overlay.refresh();
                    }
                    EngineEvent::Transcript {
                        text,
                        elapsed_ms,
                        pasted,
                    } => {
                        let words = text.split_whitespace().count();
                        ctx.push_history(TranscriptEntry {
                            id: next_id,
                            text: text.clone(),
                            words,
                            elapsed_ms,
                            pasted,
                        });
                        next_id += 1;
                        let secs = elapsed_ms as f64 / 1000.0;
                        if pasted {
                            ctx.notify(
                                NoticeKind::Success,
                                format!("Inserted ({secs:.1}s): {}", truncate(&text, 48)),
                            );
                        } else {
                            ctx.notify(
                                NoticeKind::Info,
                                format!("Copied ({secs:.1}s): {}", truncate(&text, 48)),
                            );
                        }
                    }
                    EngineEvent::Error(message) => {
                        ctx.notify(NoticeKind::Error, message.clone());
                        overlay.show_error(message);
                    }
                    EngineEvent::Models(list) => {
                        let count = list.len();
                        models.set(list);
                        fetching_models.set(false);
                        ctx.notify(
                            NoticeKind::Success,
                            format!("Loaded {count} model{}", if count == 1 { "" } else { "s" }),
                        );
                    }
                    EngineEvent::ModelsError(e) => {
                        fetching_models.set(false);
                        ctx.notify(NoticeKind::Error, e);
                    }
                    EngineEvent::ShowWindow => show_main_window(),
                }
            }
        });
    });

    rsx! {
        document::Stylesheet { href: TAILWIND_CSS }
        SettingsWindow {}
    }
}

fn show_main_window() {
    let win = dioxus::desktop::window();
    win.set_minimized(false);
    win.set_visible(true);
    win.set_focus();
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        s.chars().take(max).collect::<String>() + "…"
    }
}
