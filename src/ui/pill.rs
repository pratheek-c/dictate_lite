//! Floating dictation indicator pill — sleek dark capsule with live
//! audio-reactive bars, a tabular recording timer, and a brief error state so
//! failures are visible while the main window is hidden.

use crate::engine::Status;
use dioxus::prelude::*;

/// Compact recording indicator: status dot, label, live waveform, and timer.
#[component]
pub fn Pill(
    status: Status,
    level: f32,
    elapsed_secs: u64,
    tick: u64,
    error: Option<String>,
) -> Element {
    // Unmount all elements and CSS animations while idle/hidden so WebView2's
    // GPU compositor stays completely asleep (0% CPU).
    if error.is_none() && status == Status::Idle {
        return rsx! {};
    }

    rsx! {
        style {
            dangerous_inner_html: "html,body,#main{{margin:0;height:100%;background:transparent!important;background-color:transparent!important;overflow:hidden;font-family:'Segoe UI Variable','Segoe UI','Inter',system-ui,sans-serif;user-select:none;-webkit-font-smoothing:antialiased;}}@keyframes dl-spin{{to{{transform:rotate(360deg)}}}}@keyframes dl-wave{{0%,100%{{transform:scaleY(0.32);opacity:.45}}50%{{transform:scaleY(1);opacity:.95}}}}@keyframes dl-pulse{{0%,100%{{opacity:1;transform:scale(1)}}}}"
        }

        div { class: "grid h-full w-full place-items-center",
            if let Some(message) = error {
                // Error capsule: always visible where the user is looking.
                div {
                    class: "inline-flex max-w-[270px] items-center gap-2.5 rounded-full px-4 py-2 text-[#fafafa]",
                    style: "background-color:rgba(30,14,16,0.96);border:1px solid rgba(248,113,113,0.45);box-shadow:0 10px 28px rgba(0,0,0,0.45);",
                    span {
                        style: "width:8px;height:8px;flex:0 0 auto;border-radius:9999px;background-color:#ef4444;box-shadow:0 0 8px rgba(239,68,68,0.85);",
                    }
                    span {
                        style: "font-size:12.5px;font-weight:500;line-height:1.25;overflow:hidden;display:-webkit-box;-webkit-line-clamp:2;-webkit-box-orient:vertical;color:#fecaca;",
                        "{message}"
                    }
                }
            } else {
                div {
                    class: "inline-flex items-center gap-3 rounded-full border border-white/12 bg-[#141417]/95 px-4 py-2 text-[#fafafa] shadow-[0_10px_28px_rgba(0,0,0,0.45)]",

                    // Status dot / spinner
                    if status == Status::Transcribing {
                        span {
                            class: "inline-block h-3.5 w-3.5 shrink-0 rounded-full border-2 border-white/20 border-t-[#a5b4fc]",
                            style: "animation: dl-spin 0.7s linear infinite;",
                        }
                    } else {
                        span {
                            class: if status == Status::Recording {
                                "h-2 w-2 shrink-0 rounded-full bg-[#ef4444] shadow-[0_0_8px_rgba(239,68,68,0.85)]"
                            } else {
                                "h-2 w-2 shrink-0 rounded-full bg-[#f59e0b]"
                            },
                            style: "animation: dl-pulse 1.2s ease-in-out infinite;",
                        }
                    }

                    // Label
                    span { class: "whitespace-nowrap text-[12.5px] font-medium tracking-[-0.01em] text-[#f4f4f5]",
                        "{status_label(status)}"
                    }

                    // Audio-reactive waveform
                    div { class: "flex h-5 items-center gap-[2.5px]",
                        for i in 0..9usize {
                            span {
                                class: match status {
                                    Status::Recording => "w-[2.5px] rounded-full bg-[#f87171] transition-[height] duration-75",
                                    Status::Transcribing => "w-[2.5px] rounded-full bg-[#a5b4fc]",
                                    _ => "w-[2.5px] rounded-full bg-[#a1a1aa]",
                                },
                                style: bar_style(i, status, level, tick),
                            }
                        }
                    }

                    // Live elapsed timer during recording
                    if status == Status::Recording {
                        span {
                            class: "min-w-[30px] text-right font-mono text-[11px] font-medium tabular-nums text-[#a1a1aa]",
                            "{format_timer(elapsed_secs)}"
                        }
                    }
                }
            }
        }
    }
}

fn status_label(status: Status) -> &'static str {
    match status {
        Status::Idle => "",
        Status::Starting => "Starting…",
        Status::Recording => "Listening",
        Status::Transcribing => "Transcribing",
    }
}

fn format_timer(secs: u64) -> String {
    format!("{}:{:02}", secs / 60, secs % 60)
}

fn bar_style(index: usize, status: Status, level: f32, tick: u64) -> String {
    match status {
        Status::Recording => {
            // Symmetric bell curve across 9 bars, modulated gently by tick + live RMS level.
            const ENVELOPE: [f32; 9] = [0.32, 0.55, 0.78, 0.94, 1.0, 0.94, 0.78, 0.55, 0.32];
            let phase = (tick as f32 * 0.42 + index as f32 * 0.85).sin() * 0.5 + 0.5;
            let energy = level.clamp(0.0, 1.0);
            let h = 4.0 + (15.0 * ENVELOPE[index] * (0.14 + energy * (0.55 + 0.45 * phase)));
            let opacity = 0.5 + energy * 0.5;
            format!(
                "height: {:.1}px; opacity: {:.2};",
                h.clamp(4.0, 19.0),
                opacity
            )
        }
        Status::Transcribing | Status::Starting => {
            let delay = index as f32 * 0.08;
            format!(
                "height: 16px; transform-origin: center; animation: dl-wave 0.95s ease-in-out infinite; animation-delay: {delay:.2}s;"
            )
        }
        Status::Idle => "height: 4px; opacity: 0.35;".to_string(),
    }
}
