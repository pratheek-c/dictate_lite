//! Activity tab: the recorder control and the session transcript history.

use crate::engine::{Command, Status};
use crate::inject;
use crate::ui::atoms::{LevelMeter, MicGlyph, RecordingTimer, CARD};
use crate::ui::{AppCtx, NoticeKind, HISTORY_LIMIT};
use dioxus::prelude::*;

#[component]
pub fn ActivityTab() -> Element {
    let ctx = use_context::<AppCtx>();
    let mut history = ctx.history;
    let mut copied_id = use_signal(|| None::<u64>);

    let current = (ctx.settings)();
    let status = (ctx.status)();
    let configured = current.is_configured();
    let items = history();

    rsx! {
        div { class: "flex flex-col gap-3",
            // Live Recorder Control Card
            section { class: "{CARD} p-4",
                div { class: "flex items-center justify-between gap-3",
                    div { class: "flex items-center gap-3",
                        button {
                            class: if status == Status::Recording {
                                "grid h-11 w-11 shrink-0 place-items-center rounded-full bg-red-600 text-white shadow-sm transition hover:bg-red-700 active:scale-95"
                            } else {
                                "grid h-11 w-11 shrink-0 place-items-center rounded-full bg-zinc-900 text-white shadow-sm transition hover:bg-zinc-800 active:scale-95 disabled:cursor-not-allowed disabled:opacity-40"
                            },
                            disabled: !configured || matches!(status, Status::Starting | Status::Transcribing),
                            onclick: move |_| {
                                ctx.persist(false);
                                ctx.send(Command::Toggle);
                            },
                            if status == Status::Recording {
                                span { class: "h-3.5 w-3.5 rounded-[3px] bg-white" }
                            } else {
                                MicGlyph { size: 18 }
                            }
                        }

                        div {
                            div { class: "text-[13px] font-semibold text-zinc-900",
                                match status {
                                    Status::Idle => "Ready to dictate",
                                    Status::Starting => "Opening microphone…",
                                    Status::Recording => "Listening…",
                                    Status::Transcribing => "Transcribing audio…",
                                }
                            }
                            div { class: "mt-0.5 truncate font-mono text-[11px] text-zinc-500",
                                "{current.model}"
                            }
                        }
                    }

                    // Live waveform & timer / cancel
                    div { class: "flex items-center gap-2.5",
                        if status == Status::Recording {
                            LevelMeter {}
                            RecordingTimer {}
                            button {
                                class: "rounded-md border border-zinc-200 px-2 py-1 text-[11px] font-medium text-zinc-600 transition hover:bg-zinc-50 hover:text-zinc-900",
                                onclick: move |_| {
                                    ctx.send(Command::Cancel);
                                    ctx.notify(NoticeKind::Info, "Recording cancelled");
                                },
                                "Cancel"
                            }
                        } else {
                            div { class: "flex items-center gap-1 text-[11px] text-zinc-400",
                                kbd { class: "rounded border border-zinc-200 bg-zinc-50 px-1.5 py-0.5 font-mono text-[10.5px] text-zinc-600",
                                    "Ctrl"
                                }
                                "+"
                                kbd { class: "rounded border border-zinc-200 bg-zinc-50 px-1.5 py-0.5 font-mono text-[10.5px] text-zinc-600",
                                    "Space"
                                }
                            }
                        }
                    }
                }
            }

            // Recent Transcripts Card
            section { class: "{CARD} overflow-hidden",
                div { class: "flex items-center justify-between border-b border-zinc-100 px-4 py-2.5",
                    span { class: "text-[12px] font-semibold text-zinc-900",
                        "Recent transcripts"
                    }
                    span { class: "text-[10.5px] text-zinc-400",
                        if items.is_empty() {
                            "Session only"
                        } else {
                            "Last {HISTORY_LIMIT} · session only"
                        }
                    }
                    if !items.is_empty() {
                        button {
                            class: "text-[11px] font-medium text-zinc-400 transition hover:text-zinc-700",
                            onclick: move |_| {
                                history.write().clear();
                                copied_id.set(None);
                            },
                            "Clear"
                        }
                    }
                }

                if items.is_empty() {
                    div { class: "flex flex-col items-center justify-center px-6 py-12 text-center",
                        div { class: "mb-2.5 grid h-9 w-9 place-items-center rounded-full bg-zinc-100 text-zinc-400",
                            MicGlyph { size: 16 }
                        }
                        div { class: "text-[12.5px] font-medium text-zinc-700",
                            "No transcripts yet"
                        }
                        p { class: "mt-1 max-w-[260px] text-[11.5px] leading-relaxed text-zinc-400",
                            "Press Ctrl + Space in any app to dictate. Your recent transcripts from this session appear here for easy re-copying."
                        }
                    }
                } else {
                    div { class: "divide-y divide-zinc-100",
                        for item in items.iter() {
                            {
                                let id = item.id;
                                let text = item.text.clone();
                                let words = item.words;
                                let pasted = item.pasted;
                                let latency = format!("{:.1}s", item.elapsed_ms as f64 / 1000.0);
                                let is_copied = copied_id() == Some(id);
                                rsx! {
                                    div {
                                        key: "{id}",
                                        class: "group flex items-start justify-between gap-3 px-4 py-3 transition hover:bg-zinc-50/70",
                                        div { class: "min-w-0 flex-1",
                                            p { class: "select-text text-[12.5px] leading-relaxed text-zinc-800",
                                                "{text}"
                                            }
                                            span { class: "mt-1 inline-block text-[10.5px] tabular-nums text-zinc-400",
                                                "#{id} · {words} word"
                                                if words != 1 { "s" }
                                                " · {latency}"
                                                if !pasted { " · copied only" }
                                            }
                                        }
                                        button {
                                            class: if is_copied {
                                                "shrink-0 rounded-md border border-emerald-200 bg-emerald-50 px-2.5 py-1 text-[11px] font-medium text-emerald-700 transition"
                                            } else {
                                                "shrink-0 rounded-md border border-zinc-200 bg-white px-2.5 py-1 text-[11px] font-medium text-zinc-600 transition hover:border-zinc-300 hover:bg-zinc-50 hover:text-zinc-900"
                                            },
                                            onclick: move |_| {
                                                match inject::copy_to_clipboard(&text) {
                                                    Ok(()) => {
                                                        copied_id.set(Some(id));
                                                        ctx.notify(NoticeKind::Success, "Copied to clipboard");
                                                        spawn(async move {
                                                            tokio::time::sleep(std::time::Duration::from_millis(1600)).await;
                                                            if *copied_id.peek() == Some(id) {
                                                                copied_id.set(None);
                                                            }
                                                        });
                                                    }
                                                    Err(e) => ctx.notify(NoticeKind::Error, e),
                                                }
                                            },
                                            if is_copied { "Copied" } else { "Copy" }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
