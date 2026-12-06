//! Main desktop window: crisp neutral utility layout with Settings and Activity views.
//!
//! This module is the shell only — header, tab routing, footer — and delegates
//! each card to its own module so a level-meter tick cannot re-render the whole
//! settings form.

use crate::engine::{Command, Status};
use crate::settings::HotkeyMode;
use crate::ui::activity::ActivityTab;
use crate::ui::atoms::{status_meta, MicGlyph};
use crate::ui::behaviour::BehaviourCard;
use crate::ui::endpoint::EndpointCard;
use crate::ui::transcription::TranscriptionCard;
use crate::ui::{AppCtx, NoticeKind};
use dioxus::prelude::*;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Settings,
    Activity,
}

struct LanguagePreset {
    code: &'static str,
    short: &'static str,
    label: &'static str,
}

const LANG_PRESETS: &[LanguagePreset] = &[
    LanguagePreset {
        code: "en",
        short: "English",
        label: "English",
    },
    LanguagePreset {
        code: "",
        short: "Auto",
        label: "Auto",
    },
];

#[component]
pub fn SettingsWindow() -> Element {
    let ctx = use_context::<AppCtx>();
    let mut settings = ctx.settings;
    let mut active_tab = use_signal(|| Tab::Settings);

    let current = settings();
    let status = (ctx.status)();
    let configured = current.is_configured();
    let dirty = ctx.is_dirty();
    let history_len = (ctx.history)().len();
    let (status_label, status_dot, status_pill) = status_meta(status, configured);

    rsx! {
        div { class: "flex h-screen flex-col overflow-hidden bg-[#f7f7f8] text-zinc-900 select-none",

            // ── Top Bar ─────────────────────────────────────────────
            header { class: "flex h-12 shrink-0 items-center justify-between gap-3 border-b border-zinc-200 bg-white px-4",
                // Brand
                div { class: "flex items-center gap-2.5",
                    div { class: "grid h-7 w-7 place-items-center rounded-lg bg-zinc-900 text-white shadow-xs",
                        MicGlyph { size: 15 }
                    }
                    span { class: "text-[13.5px] font-semibold tracking-[-0.015em] text-zinc-900",
                        "Dictate Lite"
                    }
                }

                // Segmented Navigation
                nav { class: "inline-flex items-center rounded-lg bg-zinc-100 p-0.5 text-[12px] font-medium",
                    button {
                        class: if active_tab() == Tab::Settings {
                            "rounded-md bg-white px-3 py-1 text-zinc-900 shadow-xs transition"
                        } else {
                            "rounded-md px-3 py-1 text-zinc-500 transition hover:text-zinc-800"
                        },
                        onclick: move |_| active_tab.set(Tab::Settings),
                        "Settings"
                    }
                    button {
                        class: if active_tab() == Tab::Activity {
                            "inline-flex items-center gap-1.5 rounded-md bg-white px-3 py-1 text-zinc-900 shadow-xs transition"
                        } else {
                            "inline-flex items-center gap-1.5 rounded-md px-3 py-1 text-zinc-500 transition hover:text-zinc-800"
                        },
                        onclick: move |_| active_tab.set(Tab::Activity),
                        "Activity"
                        if history_len > 0 {
                            span { class: "rounded-full bg-zinc-200/80 px-1.5 py-0 text-[10px] font-semibold tabular-nums text-zinc-700",
                                "{history_len}"
                            }
                        }
                    }
                }

                // Status badge
                div { class: "inline-flex items-center gap-1.5 rounded-full border px-2.5 py-1 text-[11px] font-medium {status_pill}",
                    if status == Status::Transcribing {
                        span {
                            class: "inline-block h-2.5 w-2.5 rounded-full border-[1.5px] border-indigo-200 border-t-indigo-600",
                            style: "animation: dl-spin 0.7s linear infinite;",
                        }
                    } else {
                        span {
                            class: "h-1.5 w-1.5 rounded-full {status_dot}",
                            style: if matches!(status, Status::Recording | Status::Starting) {
                                "animation: dl-pulse-dot 1.1s ease-in-out infinite;"
                            } else {
                                ""
                            },
                        }
                    }
                    "{status_label}"
                }
            }

            // ── Main Content ────────────────────────────────────────
            main { class: "flex-1 overflow-y-auto px-4 py-3",
                if active_tab() == Tab::Settings {
                    div { class: "flex flex-col gap-2.5",

                        // Quick Dictation / Hotkey Strip
                        div { class: "flex items-center justify-between gap-2 rounded-xl border border-zinc-200/90 bg-white px-3.5 py-2 shadow-[0_1px_2px_rgba(0,0,0,0.03)]",
                            div { class: "flex items-center gap-1.5 text-[12px] text-zinc-600",
                                kbd { class: "rounded border border-zinc-200 bg-zinc-50 px-1.5 py-0.5 font-mono text-[10.5px] font-medium text-zinc-700 shadow-[0_1px_0_rgba(0,0,0,0.05)]",
                                    "Ctrl"
                                }
                                span { class: "text-zinc-400", "+" }
                                kbd { class: "rounded border border-zinc-200 bg-zinc-50 px-1.5 py-0.5 font-mono text-[10.5px] font-medium text-zinc-700 shadow-[0_1px_0_rgba(0,0,0,0.05)]",
                                    "Space"
                                }
                                span { class: "ml-1 hidden text-zinc-500 sm:inline",
                                    match current.hotkey_mode {
                                        HotkeyMode::Tap => "Tap",
                                        HotkeyMode::Hold => "Hold",
                                    }
                                }
                            }

                            div { class: "flex items-center gap-2",
                                // Quick language switcher
                                div { class: "inline-flex items-center rounded-md bg-zinc-100 p-0.5 text-[11px] font-medium",
                                    for lp in LANG_PRESETS.iter() {
                                        {
                                            let active = current.language.trim().eq_ignore_ascii_case(lp.code);
                                            let code = lp.code;
                                            let short = lp.short;
                                            let label = lp.label;
                                            rsx! {
                                                button {
                                                    r#type: "button",
                                                    title: "{label}",
                                                    class: if active {
                                                        "rounded bg-white px-2 py-0.5 text-zinc-900 shadow-xs transition"
                                                    } else {
                                                        "rounded px-2 py-0.5 text-zinc-500 transition hover:text-zinc-800"
                                                    },
                                                    onclick: move |_| {
                                                        settings.write().language = code.to_string();
                                                        ctx.persist(false);
                                                        ctx.notify(NoticeKind::Info, format!("Language: {label}"));
                                                    },
                                                    "{short}"
                                                }
                                            }
                                        }
                                    }
                                }

                                if status == Status::Recording {
                                    crate::ui::atoms::RecordingTimer {}
                                    button {
                                        class: "rounded-md border border-zinc-200 bg-white px-2 py-1 text-[11.5px] font-medium text-zinc-600 transition hover:bg-zinc-50 hover:text-zinc-900",
                                        onclick: move |_| {
                                            ctx.send(Command::Cancel);
                                            ctx.notify(NoticeKind::Info, "Recording cancelled");
                                        },
                                        "Cancel"
                                    }
                                    button {
                                        class: "inline-flex items-center gap-1.5 rounded-md bg-red-600 px-2.5 py-1 text-[11.5px] font-medium text-white transition hover:bg-red-700",
                                        onclick: move |_| ctx.send(Command::StopRecording),
                                        span { class: "h-1.5 w-1.5 rounded-[1px] bg-white" }
                                        "Stop"
                                    }
                                } else {
                                    button {
                                        class: "inline-flex items-center gap-1.5 rounded-md border border-zinc-200 bg-zinc-50 px-2.5 py-1 text-[11.5px] font-medium text-zinc-700 transition hover:border-zinc-300 hover:bg-zinc-100 hover:text-zinc-900 disabled:cursor-not-allowed disabled:opacity-45",
                                        disabled: !configured || status != Status::Idle,
                                        onclick: move |_| {
                                            ctx.persist(false);
                                            ctx.send(Command::Toggle);
                                        },
                                        span { class: "h-1.5 w-1.5 rounded-full bg-red-500" }
                                        if status == Status::Transcribing {
                                            "Working…"
                                        } else {
                                            "Test mic"
                                        }
                                    }
                                }
                            }
                        }

                        EndpointCard {}
                        TranscriptionCard {}
                        BehaviourCard {}
                    }
                } else {
                    ActivityTab {}
                }
            }

            // ── Sticky Footer ───────────────────────────────────────
            footer { class: "flex h-11 shrink-0 items-center justify-between gap-3 border-t border-zinc-200 bg-white px-4",
                div { class: "flex min-w-0 flex-1 items-center gap-2 text-[11.5px]",
                    if let Some(n) = (ctx.notice)() {
                        {
                            let (dot_cls, text_cls) = match n.kind {
                                NoticeKind::Success => ("bg-emerald-500", "text-emerald-700"),
                                NoticeKind::Error => ("bg-red-500", "text-red-600"),
                                NoticeKind::Working => ("bg-indigo-500", "text-indigo-600"),
                                NoticeKind::Info => ("bg-zinc-400", "text-zinc-600"),
                            };
                            rsx! {
                                span { class: "h-1.5 w-1.5 shrink-0 rounded-full {dot_cls}" }
                                span { class: "truncate font-medium {text_cls}", title: "{n.text}", "{n.text}" }
                            }
                        }
                    } else if dirty {
                        span { class: "h-1.5 w-1.5 shrink-0 rounded-full bg-amber-500" }
                        span { class: "truncate text-zinc-500", "Unsaved changes" }
                    } else {
                        span { class: "truncate text-zinc-400", "Close hides to system tray" }
                    }
                }

                div { class: "flex shrink-0 items-center gap-1.5",
                    button {
                        class: "rounded-lg px-2 py-1.5 text-[12px] font-medium text-zinc-500 transition hover:bg-zinc-100 hover:text-zinc-800",
                        onclick: move |_| quit_app(),
                        "Quit"
                    }
                    button {
                        class: if dirty {
                            "shrink-0 rounded-lg bg-zinc-900 px-4 py-1.5 text-[12px] font-medium text-white shadow-xs transition hover:bg-zinc-800 active:scale-[0.98]"
                        } else {
                            "shrink-0 rounded-lg border border-zinc-200 bg-white px-4 py-1.5 text-[12px] font-medium text-zinc-700 transition hover:bg-zinc-50 active:scale-[0.98]"
                        },
                        onclick: move |_| ctx.persist(true),
                        if dirty { "Save changes" } else { "Save" }
                    }
                }
            }
        }
    }
}

/// Exit the process from the UI (the tray menu may be unavailable).
fn quit_app() {
    std::process::exit(0);
}
