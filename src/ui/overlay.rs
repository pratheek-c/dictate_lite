//! The floating "dictation pill" overlay window.
//!
//! The pill lives in its own frameless, transparent, always-on-top window that is
//! created on first use and then only shown/hidden, so an idle app costs at most
//! one hidden webview.

use crate::engine::Status;
use dioxus::desktop::tao::dpi::{LogicalPosition, LogicalSize};
use dioxus::desktop::tao::window::WindowBuilder;
use dioxus::desktop::{Config, DesktopContext, WindowCloseBehaviour};
use dioxus::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

const PILL_W: f64 = 300.0;
const PILL_H: f64 = 76.0;
const TAILWIND_CSS: Asset = asset!("/assets/tailwind.css");

/// Status cell shared between the settings window and the pill window.
///
/// Wrapped in a newtype so it can be used as a component prop, which requires
/// `PartialEq` (an `Arc<Mutex<_>>` does not implement it).
#[derive(Clone)]
pub struct SharedStatus(Arc<Mutex<Status>>);

impl SharedStatus {
    pub fn new(status: Status) -> Self {
        Self(Arc::new(Mutex::new(status)))
    }

    pub fn get(&self) -> Status {
        self.0.lock().map(|s| *s).unwrap_or(Status::Idle)
    }

    pub fn set(&self, status: Status) {
        if let Ok(mut cell) = self.0.lock() {
            *cell = status;
        }
    }
}

impl PartialEq for SharedStatus {
    fn eq(&self, _other: &Self) -> bool {
        // Every clone points at the same cell, so they are interchangeable.
        true
    }
}

/// Owns the overlay window and mirrors the engine status into it.
pub struct Overlay {
    handle: RefCell<Option<DesktopContext>>,
    visible: RefCell<bool>,
    status: SharedStatus,
}

impl Overlay {
    pub fn new(status: SharedStatus) -> Rc<Self> {        Rc::new(Self {
            handle: RefCell::new(None),
            visible: RefCell::new(false),
            status,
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
                win.set_visible(should_show);
                *self.visible.borrow_mut() = should_show;
            }
            return;
        }

        if !should_show {
            return;
        }

        let (x, y) = bottom_center(PILL_W, PILL_H);
        let status_cell = self.status.clone();

        let window = WindowBuilder::new()
            .with_title("Dictate")
            .with_decorations(false)
            .with_transparent(true)
            .with_resizable(false)
            .with_always_on_top(true)
            .with_focusable(false)
            .with_visible(false)
            .with_window_icon(dioxus::desktop::icon_from_path(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/icon.ico"), None).ok())
            .with_inner_size(LogicalSize::new(PILL_W, PILL_H))
            .with_position(LogicalPosition::new(x, y));

        let cfg = Config::new()
            .with_window(window)
            .with_background_color((0, 0, 0, 0))
            .with_close_behaviour(WindowCloseBehaviour::WindowHides);

        let me = self.clone();
        spawn(async move {
            let dom = VirtualDom::new_with_props(
                PillWindow,
                PillWindowProps {
                    status: status_cell,
                },
            );
            let win = dioxus::desktop::window().new_window(dom, cfg).await;
            win.set_visible(true);
            *me.visible.borrow_mut() = true;
            *me.handle.borrow_mut() = Some(win);
        });
    }
}

/// Place the pill near the bottom-centre of the screen.
fn bottom_center(w: f64, h: f64) -> (f64, f64) {
    // Best effort; tao does not expose monitor size without a window handle here.
    let (screen_w, screen_h) = (1920.0, 1080.0);
    ((screen_w - w) / 2.0, screen_h - h - 120.0)
}

/// Root component of the overlay window: renders the pill and tracks status.
#[component]
fn PillWindow(status: SharedStatus) -> Element {
    let current = use_signal(|| Status::Idle);

    // A cheap poll keeps this window independent of the main VirtualDom, which is
    // the simplest correct way to bridge two webviews. 10 Hz costs nothing.
    use_future(move || {
        let status = status.clone();
        let mut current = current;
        async move {
            loop {
                let latest = status.get();
                if latest != *current.peek() {
                    current.set(latest);
                }
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            }
        }
    });

    rsx! {
        document::Stylesheet { href: TAILWIND_CSS }
        crate::ui::pill::Pill { status: current() }
    }
}
