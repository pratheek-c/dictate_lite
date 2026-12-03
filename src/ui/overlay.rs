//! The floating "dictation pill" overlay window.
//!
//! The pill lives in its own frameless, transparent, always-on-top window that is
//! created on first use and then only shown/hidden, so an idle app costs at most
//! one hidden webview.

use crate::engine::Status;
use crate::ui::APP_ICON_PNG;
use dioxus::desktop::tao::dpi::{LogicalPosition, LogicalSize};
use dioxus::desktop::tao::window::WindowBuilder;
use dioxus::desktop::{icon_from_memory, Config, DesktopContext, WindowCloseBehaviour};
use dioxus::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::watch;

const PILL_W: f64 = 296.0;
const PILL_H: f64 = 64.0;
const TAILWIND_CSS: Asset = asset!("/assets/tailwind.css");

/// Status + live audio level + active language tag shared between the main window and the pill window.
#[derive(Clone)]
pub struct SharedOverlay {
    tx: Arc<watch::Sender<Status>>,
    level: Arc<AtomicU32>,
    language: Arc<Mutex<String>>,
}

impl SharedOverlay {
    pub fn new(level: Arc<AtomicU32>, initial_language: String) -> Self {
        let (tx, _rx) = watch::channel(Status::Idle);
        Self {
            tx: Arc::new(tx),
            level,
            language: Arc::new(Mutex::new(initial_language)),
        }
    }

    pub fn status(&self) -> Status {
        *self.tx.borrow()
    }

    pub fn set_status(&self, status: Status) {
        self.tx.send_replace(status);
    }

    pub fn set_language(&self, lang: String) {
        if let Ok(mut guard) = self.language.lock() {
            *guard = lang;
        }
    }

    pub fn language(&self) -> String {
        self.language
            .lock()
            .map(|g| g.trim().to_ascii_uppercase())
            .unwrap_or_default()
    }

    pub fn subscribe(&self) -> watch::Receiver<Status> {
        self.tx.subscribe()
    }

    pub fn audio_level(&self) -> f32 {
        f32::from_bits(self.level.load(Ordering::Relaxed))
    }
}

impl PartialEq for SharedOverlay {
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

/// Owns the overlay window and mirrors the engine status into it.
pub struct Overlay {
    handle: RefCell<Option<DesktopContext>>,
    visible: RefCell<bool>,
    creating: RefCell<bool>,
    shared: SharedOverlay,
}

impl Overlay {
    pub fn new(shared: SharedOverlay) -> Rc<Self> {
        Rc::new(Self {
            handle: RefCell::new(None),
            visible: RefCell::new(false),
            creating: RefCell::new(false),
            shared,
        })
    }

    /// Show or hide the pill for the given engine status.
    pub fn sync(self: &Rc<Self>, status: Status) {
        let should_show = matches!(
            status,
            Status::Starting | Status::Recording | Status::Transcribing
        );

        if let Some(win) = self.handle.borrow().as_ref() {
            if should_show != *self.visible.borrow() {
                if should_show {
                    win.set_outer_position(bottom_center(PILL_W, PILL_H));
                }
                win.set_visible(should_show);
                *self.visible.borrow_mut() = should_show;
            }
            return;
        }

        if !should_show || *self.creating.borrow() {
            return;
        }
        *self.creating.borrow_mut() = true;

        let pos = bottom_center(PILL_W, PILL_H);
        let shared = self.shared.clone();

        #[allow(unused_mut)]
        let mut window = WindowBuilder::new()
            .with_title("Dictate")
            .with_decorations(false)
            .with_transparent(true)
            .with_resizable(false)
            .with_always_on_top(true)
            .with_focusable(false)
            .with_visible(false)
            .with_window_icon(icon_from_memory(APP_ICON_PNG).ok())
            .with_inner_size(LogicalSize::new(PILL_W, PILL_H))
            .with_position(pos);

        #[cfg(target_os = "windows")]
        {
            use dioxus::desktop::tao::platform::windows::WindowBuilderExtWindows;
            window = window.with_undecorated_shadow(false).with_skip_taskbar(true);
        }

        let cfg = Config::new()
            .with_window(window)
            .with_background_color((0, 0, 0, 0))
            .with_custom_head(
                "<style>html,body,#main{margin:0;height:100%;background:transparent!important;background-color:transparent!important;overflow:hidden;}</style>"
                    .to_string(),
            )
            .with_close_behaviour(WindowCloseBehaviour::WindowHides);

        let me = self.clone();
        spawn(async move {
            let dom = VirtualDom::new_with_props(PillWindow, PillWindowProps { shared });
            let win = dioxus::desktop::window().new_window(dom, cfg).await;
            let still_show = matches!(
                me.shared.status(),
                Status::Starting | Status::Recording | Status::Transcribing
            );
            if still_show {
                win.set_outer_position(bottom_center(PILL_W, PILL_H));
            }
            win.set_visible(still_show);
            *me.visible.borrow_mut() = still_show;
            *me.handle.borrow_mut() = Some(win);
            *me.creating.borrow_mut() = false;
        });
    }
}

/// Place the pill centered near the bottom of the current (or primary) monitor,
/// accounting for multi-monitor offsets and DPI scaling.
fn bottom_center(w: f64, h: f64) -> LogicalPosition<f64> {
    let main_win = dioxus::desktop::window();
    if let Some(monitor) = main_win
        .current_monitor()
        .or_else(|| main_win.primary_monitor())
    {
        let scale = monitor.scale_factor().max(1.0);
        let pos = monitor.position();
        let size = monitor.size();
        let origin_x = pos.x as f64 / scale;
        let origin_y = pos.y as f64 / scale;
        let mon_w = size.width as f64 / scale;
        let mon_h = size.height as f64 / scale;
        return LogicalPosition::new(
            origin_x + (mon_w - w) / 2.0,
            origin_y + mon_h - h - 76.0,
        );
    }
    LogicalPosition::new((1920.0 - w) / 2.0, 1080.0 - h - 76.0)
}

/// Root component of the overlay window: renders the pill and reacts to status
/// changes via a watch channel (0% CPU while idle) and smooth 22 Hz metering
/// only while actively recording.
#[component]
fn PillWindow(shared: SharedOverlay) -> Element {
    let mut current = use_signal(|| shared.status());
    let mut lang = use_signal(|| shared.language());
    let mut level = use_signal(|| 0.0f32);
    let mut elapsed_secs = use_signal(|| 0u64);
    let mut tick = use_signal(|| 0u64);

    use_future(move || {
        let shared = shared.clone();
        async move {
            let mut rx = shared.subscribe();
            let mut started_at: Option<Instant> =
                (*rx.borrow() == Status::Recording).then(Instant::now);
            current.set(*rx.borrow());
            lang.set(shared.language());

            loop {
                let status = *rx.borrow();
                if status == Status::Recording {
                    let start = *started_at.get_or_insert_with(Instant::now);
                    tokio::select! {
                        changed = rx.changed() => {
                            if changed.is_err() { break; }
                            let next = *rx.borrow_and_update();
                            current.set(next);
                            lang.set(shared.language());
                            if next != Status::Recording {
                                started_at = None;
                                level.set(0.0);
                                elapsed_secs.set(0);
                            }
                        }
                        _ = tokio::time::sleep(Duration::from_millis(45)) => {
                            level.set(shared.audio_level());
                            elapsed_secs.set(start.elapsed().as_secs());
                            tick.with_mut(|t| *t = t.wrapping_add(1));
                        }
                    }
                } else {
                    started_at = None;
                    if rx.changed().await.is_err() {
                        break;
                    }
                    let next = *rx.borrow_and_update();
                    current.set(next);
                    lang.set(shared.language());
                    if next == Status::Recording {
                        started_at = Some(Instant::now());
                        elapsed_secs.set(0);
                        level.set(shared.audio_level());
                    } else {
                        level.set(0.0);
                        elapsed_secs.set(0);
                    }
                }
            }
        }
    });

    rsx! {
        document::Stylesheet { href: TAILWIND_CSS }
        crate::ui::pill::Pill {
            status: current(),
            language: lang(),
            level: level(),
            elapsed_secs: elapsed_secs(),
            tick: tick(),
        }
    }
}
