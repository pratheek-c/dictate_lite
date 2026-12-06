//! The floating "dictation pill" overlay window.
//!
//! The pill lives in its own frameless, transparent, always-on-top window. It is
//! created **eagerly at startup** (hidden) so the first dictation does not pay
//! WebView2 creation latency, and then only shown/hidden.

use crate::engine::Status;
use crate::ui::APP_ICON_PNG;
use dioxus::desktop::tao::dpi::{PhysicalPosition, PhysicalSize};
use dioxus::desktop::tao::window::WindowBuilder;
use dioxus::desktop::{icon_from_memory, Config, DesktopContext, WindowCloseBehaviour};
use dioxus::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::watch;

/// Logical (DPI-independent) pill size.
const PILL_W: f64 = 276.0;
const PILL_H: f64 = 64.0;
/// Gap between the pill and the bottom of the screen, in logical pixels.
const PILL_BOTTOM_GAP: f64 = 76.0;
/// How long an error stays on screen.
const ERROR_TTL: Duration = Duration::from_millis(3200);
const TAILWIND_CSS: Asset = asset!("/assets/tailwind.css");

/// Everything the pill renders from.
#[derive(Clone, PartialEq, Eq)]
pub struct OverlayState {
    pub status: Status,
    pub error: Option<String>,
}

impl OverlayState {
    fn idle() -> Self {
        Self {
            status: Status::Idle,
            error: None,
        }
    }

    pub fn should_show(&self) -> bool {
        self.status != Status::Idle || self.error.is_some()
    }
}

/// Status, error and live audio level shared between the main window and the pill.
#[derive(Clone)]
pub struct SharedOverlay {
    tx: Arc<watch::Sender<OverlayState>>,
    level: Arc<AtomicU32>,
    /// When the current recording started, so every view uses one clock.
    since: Arc<std::sync::Mutex<Option<Instant>>>,
}

impl SharedOverlay {
    pub fn new(level: Arc<AtomicU32>) -> Self {
        let (tx, _rx) = watch::channel(OverlayState::idle());
        Self {
            tx: Arc::new(tx),
            level,
            since: Arc::new(std::sync::Mutex::new(None)),
        }
    }

    pub fn state(&self) -> OverlayState {
        self.tx.borrow().clone()
    }

    pub fn set_status(&self, status: Status) {
        if let Ok(mut since) = self.since.lock() {
            match status {
                Status::Recording => {
                    if since.is_none() {
                        *since = Some(Instant::now());
                    }
                }
                Status::Idle => *since = None,
                _ => {}
            }
        }
        let mut next = self.state();
        // A new dictation dismisses a stale error, but an error raised while
        // idle (e.g. “invalid API key”) must survive the Idle transition that
        // immediately follows it.
        if status == Status::Starting {
            next.error = None;
        }
        next.status = status;
        self.tx.send_replace(next);
    }

    pub fn set_error(&self, error: Option<String>) {
        let mut next = self.state();
        next.error = error;
        self.tx.send_replace(next);
    }

    pub fn subscribe(&self) -> watch::Receiver<OverlayState> {
        self.tx.subscribe()
    }

    pub fn audio_level(&self) -> f32 {
        f32::from_bits(self.level.load(Ordering::Relaxed))
    }

    /// Seconds since recording started, shared by every view.
    pub fn elapsed_secs(&self) -> u64 {
        self.since
            .lock()
            .ok()
            .and_then(|s| *s)
            .map(|start| start.elapsed().as_secs())
            .unwrap_or(0)
    }
}

impl PartialEq for SharedOverlay {
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

/// Owns the overlay window and mirrors the engine state into it.
pub struct Overlay {
    handle: RefCell<Option<DesktopContext>>,
    visible: RefCell<bool>,
    creating: RefCell<bool>,
    /// Bumped on every show/hide so stale timers do nothing.
    generation: Cell<u64>,
    shared: SharedOverlay,
}

impl Overlay {
    pub fn new(shared: SharedOverlay) -> Rc<Self> {
        Rc::new(Self {
            handle: RefCell::new(None),
            visible: RefCell::new(false),
            creating: RefCell::new(false),
            generation: Cell::new(0),
            shared,
        })
    }

    /// Create the window up-front, hidden, so the first dictation is instant.
    pub fn prepare(self: &Rc<Self>) {
        self.ensure_window();
    }

    /// Show or hide the pill for the current state.
    pub fn refresh(self: &Rc<Self>) {
        let state = self.shared.state();
        if state.should_show() {
            self.show();
        } else {
            self.hide_soon();
        }
    }

    /// Surface a failure where the user is actually looking.
    pub fn show_error(self: &Rc<Self>, text: String) {
        self.shared.set_error(Some(text.clone()));
        self.refresh();

        let me = self.clone();
        let generation = self.generation.get();
        spawn(async move {
            tokio::time::sleep(ERROR_TTL).await;
            let current = me.shared.state().error;
            if current.as_deref() == Some(text.as_str()) && me.generation.get() == generation {
                me.shared.set_error(None);
                me.refresh();
            }
        });
    }

    fn show(self: &Rc<Self>) {
        self.generation.set(self.generation.get() + 1);
        match self.handle.borrow().as_ref() {
            Some(win) => {
                if !*self.visible.borrow() {
                    win.set_outer_position(place_pill());
                    win.set_visible(true);
                    *self.visible.borrow_mut() = true;
                }
            }
            None => self.ensure_window(),
        }
    }

    fn hide_soon(self: &Rc<Self>) {
        if !*self.visible.borrow() {
            return;
        }
        let generation = self.generation.get();
        let me = self.clone();
        // Give the pill a beat to flush its empty DOM (stopping all CSS
        // animations) before hiding the HWND so WebView2's compositor sleeps.
        spawn(async move {
            tokio::time::sleep(Duration::from_millis(45)).await;
            if me.generation.get() != generation || me.shared.state().should_show() {
                return;
            }
            if let Some(win) = me.handle.borrow().as_ref() {
                win.set_visible(false);
                *me.visible.borrow_mut() = false;
            }
        });
    }

    fn ensure_window(self: &Rc<Self>) {
        if self.handle.borrow().is_some() || *self.creating.borrow() {
            return;
        }
        *self.creating.borrow_mut() = true;

        let shared = self.shared.clone();
        let scale = current_scale();
        let (w, h) = pill_size(scale);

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
            .with_inner_size(PhysicalSize::new(w, h))
            .with_position(place_pill());

        #[cfg(target_os = "windows")]
        {
            use dioxus::desktop::tao::platform::windows::WindowBuilderExtWindows;
            window = window
                .with_undecorated_shadow(false)
                .with_skip_taskbar(true);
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
            let show = me.shared.state().should_show();
            if show {
                win.set_outer_position(place_pill());
            }
            win.set_visible(show);
            *me.visible.borrow_mut() = show;
            *me.handle.borrow_mut() = Some(win);
            *me.creating.borrow_mut() = false;
        });
    }
}

/// DPI scale factor of the window we are anchored to.
fn current_scale() -> f64 {
    let win = dioxus::desktop::window();
    win.current_monitor()
        .or_else(|| win.primary_monitor())
        .map(|m| m.scale_factor())
        .unwrap_or(1.0)
        .max(0.5)
}

fn pill_size(scale: f64) -> (u32, u32) {
    (
        (PILL_W * scale).round() as u32,
        (PILL_H * scale).round() as u32,
    )
}

/// Bottom-centre of the current monitor, in **physical** pixels so mixed-DPI
/// setups place the pill correctly.
fn place_pill() -> PhysicalPosition<i32> {
    let win = dioxus::desktop::window();
    let monitor = win.current_monitor().or_else(|| win.primary_monitor());

    let Some(monitor) = monitor else {
        return PhysicalPosition::new(880, 940);
    };

    let scale = monitor.scale_factor().max(0.5);
    let (w, h) = pill_size(scale);
    let pos = monitor.position();
    let size = monitor.size();
    let gap = (PILL_BOTTOM_GAP * scale).round() as i32;

    PhysicalPosition::new(
        pos.x + (size.width as i32 - w as i32) / 2,
        pos.y + size.height as i32 - h as i32 - gap,
    )
}

/// Root component of the overlay window: renders the pill and reacts to state
/// changes via a watch channel (0% CPU while idle).
#[component]
fn PillWindow(shared: SharedOverlay) -> Element {
    let mut state = use_signal(|| shared.state());
    let mut level = use_signal(|| 0.0f32);
    let mut elapsed_secs = use_signal(|| 0u64);
    let mut tick = use_signal(|| 0u64);

    use_future(move || {
        let shared = shared.clone();
        async move {
            let mut rx = shared.subscribe();
            loop {
                let current = rx.borrow_and_update().clone();
                let recording = current.status == Status::Recording;
                state.set(current);

                if recording {
                    level.set(shared.audio_level());
                    elapsed_secs.set(shared.elapsed_secs());
                    tick.with_mut(|t| *t = t.wrapping_add(1));
                    // Wake on a state change, otherwise tick at 20 Hz for the meter.
                    if let Ok(Err(_)) =
                        tokio::time::timeout(Duration::from_millis(50), rx.changed()).await
                    {
                        break;
                    }
                } else if rx.changed().await.is_err() {
                    break;
                }
            }
        }
    });

    let current = state();
    rsx! {
        document::Stylesheet { href: TAILWIND_CSS }
        crate::ui::pill::Pill {
            status: current.status,
            level: level(),
            elapsed_secs: elapsed_secs(),
            tick: tick(),
            error: current.error.clone(),
        }
    }
}
