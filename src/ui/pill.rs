//! The floating "dictation pill" overlay, styled to match the app's warm,
//! minimal look: soft cream card, coral waveform, dark label pill.

use crate::engine::Status;
use dioxus::prelude::*;

const SERIF: &str = "'Iowan Old Style','Palatino Linotype','Book Antiqua',Georgia,serif";

/// Compact recording indicator: animated bars plus a short label.
#[component]
pub fn Pill(status: Status) -> Element {
    let (label, bar_tint, pulse) = match status {
        Status::Idle => ("", "bg-[#d9c9c0]", false),
        Status::Starting => ("Starting mic…", "bg-[#b06ad8]", true),
        Status::Recording => ("Listening", "bg-[#ea7d55]", true),
        Status::Transcribing => ("Transcribing…", "bg-[#b06ad8]", true),
    };

    rsx! {
        style { dangerous_inner_html: "html,body{{margin:0;height:100%;background:transparent;overflow:hidden;font-family:'Inter','Segoe UI',system-ui,sans-serif;user-select:none;-webkit-font-smoothing:antialiased;}}@keyframes dl-bounce{{0%,100%{{transform:scaleY(0.35);opacity:.55}}50%{{transform:scaleY(1);opacity:1}}}}" }

        div { class: "grid h-full w-full place-items-center",
            div {
                class: "inline-flex items-center gap-3.5 rounded-full border border-white/80 bg-[#fdf7f3]/95 py-2.5 pr-3 pl-5 shadow-[0_14px_40px_rgba(120,80,60,0.28)] backdrop-blur-xl",

                // Waveform
                div { class: "flex h-6 items-center gap-[3px]",
                    for i in 0..9 {
                        span {
                            class: "w-[3px] rounded-full {bar_tint}",
                            style: bar_style(i, pulse),
                        }
                    }
                }

                // Label pill
                div { class: "flex items-center gap-2 rounded-full bg-[#221c19] px-4 py-2",
                    span { class: "h-1.5 w-1.5 rounded-full bg-[#f0937a]" }
                    span {
                        class: "whitespace-nowrap text-[12.5px] font-medium text-[#fdf7f3]",
                        style: "font-family: {SERIF};",
                        "{label}"
                    }
                }
            }
        }
    }
}

/// Per-bar style string; staggered so the waveform reads as live audio.
fn bar_style(index: usize, animated: bool) -> String {
    let delay = index as f32 * 0.07;
    if animated {
        format!(
            "height: 22px; transform-origin: center; animation: dl-bounce 0.9s ease-in-out infinite; animation-delay: {delay}s; opacity: 1;"
        )
    } else {
        "height: 22px; transform-origin: center; opacity: 0.5;".to_string()
    }
}
