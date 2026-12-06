//! Small shared UI pieces: class strings, the toggle row, the mic glyph, the
//! status badge mapping, and the two widgets that subscribe to the live meter.

use crate::engine::Status;
use crate::ui::AppCtx;
use dioxus::prelude::*;

pub const INPUT: &str = "h-8 w-full rounded-lg border border-zinc-200 bg-zinc-50/70 px-2.5 text-[12.5px] text-zinc-900 placeholder:text-zinc-400 outline-none transition focus:border-zinc-900 focus:bg-white focus:ring-2 focus:ring-zinc-900/10";
pub const MONO_INPUT: &str = "h-8 w-full rounded-lg border border-zinc-200 bg-zinc-50/70 px-2.5 font-mono text-[12px] text-zinc-900 placeholder:font-sans placeholder:text-zinc-400 outline-none transition focus:border-zinc-900 focus:bg-white focus:ring-2 focus:ring-zinc-900/10";
pub const CARD: &str =
    "rounded-xl border border-zinc-200/90 bg-white shadow-[0_1px_2px_rgba(0,0,0,0.03)]";
pub const FIELD_LABEL: &str = "text-[11px] font-medium text-zinc-600";
pub const SECONDARY_BTN: &str = "inline-flex items-center gap-1.5 rounded-md border border-zinc-200 bg-white px-2.5 py-0.5 text-[11px] font-medium text-zinc-700 transition hover:border-zinc-300 hover:bg-zinc-50 hover:text-zinc-900 disabled:cursor-not-allowed disabled:opacity-45";

#[component]
pub fn ToggleRow(
    title: &'static str,
    subtitle: &'static str,
    checked: bool,
    on_toggle: EventHandler<bool>,
) -> Element {
    rsx! {
        div {
            class: "flex cursor-pointer items-center justify-between gap-3 px-3.5 py-2 transition hover:bg-zinc-50/70",
            onclick: move |_| on_toggle.call(!checked),
            div {
                div { class: "text-[12.5px] font-medium text-zinc-900", "{title}" }
                div { class: "text-[11px] text-zinc-500", "{subtitle}" }
            }
            button {
                r#type: "button",
                role: "switch",
                aria_checked: "{checked}",
                class: if checked {
                    "relative inline-flex h-5 w-9 shrink-0 items-center rounded-full bg-zinc-900 transition-colors"
                } else {
                    "relative inline-flex h-5 w-9 shrink-0 items-center rounded-full bg-zinc-200 transition-colors"
                },
                onclick: move |e| {
                    e.stop_propagation();
                    on_toggle.call(!checked);
                },
                span {
                    class: if checked {
                        "inline-block h-3.5 w-3.5 translate-x-[18px] rounded-full bg-white shadow-xs transition-transform"
                    } else {
                        "inline-block h-3.5 w-3.5 translate-x-[3px] rounded-full bg-white shadow-xs transition-transform"
                    },
                }
            }
        }
    }
}

#[component]
pub fn MicGlyph(size: u32) -> Element {
    rsx! {
        svg {
            width: "{size}",
            height: "{size}",
            view_box: "0 0 24 24",
            fill: "none",
            stroke: "currentColor",
            stroke_width: "2",
            stroke_linecap: "round",
            stroke_linejoin: "round",
            path { d: "M12 2a3 3 0 0 0-3 3v7a3 3 0 0 0 6 0V5a3 3 0 0 0-3-3Z" }
            path { d: "M19 10v2a7 7 0 0 1-14 0v-2" }
            line { x1: "12", x2: "12", y1: "19", y2: "22" }
        }
    }
}

/// Live recording bars. Subscribes to the meter signals itself so only this
/// widget re-renders at 20 Hz, not the surrounding cards.
#[component]
pub fn LevelMeter() -> Element {
    let ctx = use_context::<AppCtx>();
    let level = (ctx.level)();
    let tick = (ctx.tick)();
    rsx! {
        div { class: "flex h-6 items-center gap-[2.5px]",
            for i in 0..9usize {
                span {
                    class: "w-[2.5px] rounded-full bg-red-500 transition-[height] duration-75",
                    style: studio_bar_style(i, level, tick),
                }
            }
        }
    }
}

/// Elapsed recording time, from the engine's single clock.
#[component]
pub fn RecordingTimer() -> Element {
    let ctx = use_context::<AppCtx>();
    rsx! {
        span { class: "font-mono text-[12px] font-medium tabular-nums text-zinc-700",
            "{format_timer((ctx.elapsed)())}"
        }
    }
}

pub fn status_meta(status: Status, configured: bool) -> (&'static str, &'static str, &'static str) {
    if !configured {
        return (
            "Needs setup",
            "bg-amber-500",
            "border-amber-200 bg-amber-50 text-amber-700",
        );
    }
    match status {
        Status::Idle => (
            "Ready",
            "bg-emerald-500",
            "border-zinc-200 bg-zinc-50 text-zinc-700",
        ),
        Status::Starting => (
            "Starting",
            "bg-amber-500",
            "border-amber-200 bg-amber-50 text-amber-700",
        ),
        Status::Recording => (
            "Listening",
            "bg-red-500",
            "border-red-200 bg-red-50 text-red-700",
        ),
        Status::Transcribing => (
            "Transcribing",
            "bg-indigo-500",
            "border-indigo-200 bg-indigo-50 text-indigo-700",
        ),
    }
}

pub fn format_timer(secs: u64) -> String {
    format!("{}:{:02}", secs / 60, secs % 60)
}

pub fn studio_bar_style(index: usize, level: f32, tick: u64) -> String {
    const ENVELOPE: [f32; 9] = [0.35, 0.58, 0.80, 0.95, 1.0, 0.95, 0.80, 0.58, 0.35];
    let phase = (tick as f32 * 0.45 + index as f32 * 0.85).sin() * 0.5 + 0.5;
    let energy = level.clamp(0.0, 1.0);
    let h = 4.0 + (16.0 * ENVELOPE[index] * (0.14 + energy * (0.55 + 0.45 * phase)));
    format!("height: {:.1}px;", h.clamp(4.0, 20.0))
}
