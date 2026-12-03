//! The main settings window, styled after a warm, minimal dictation app:
//! cream background, soft white cards, serif headings, coral accent.

use crate::engine::{Command, EngineHandle, Status};
use crate::settings::{HotkeyMode, Settings};
use dioxus::prelude::*;

/// Shared context so child components can reach the engine.
#[derive(Clone, Copy)]
pub struct AppCtx {
    pub engine: Signal<Option<EngineHandle>>,
    pub settings: Signal<Settings>,
    pub status: Signal<Status>,
    pub models: Signal<Vec<String>>,
    pub notice: Signal<Option<String>>,
}

const SERIF: &str = "'Iowan Old Style','Palatino Linotype','Book Antiqua',Georgia,serif";

const INPUT: &str = "w-full rounded-2xl border border-[#e8ddd6] bg-white/80 px-4 py-3 text-[13px] text-[#2b2320] placeholder:text-[#b6a79f] outline-none transition focus:border-[#ee8f6b] focus:ring-4 focus:ring-[#ee8f6b]/15";
const CARD: &str = "flex flex-col gap-3 rounded-[26px] border border-white/70 bg-white/70 p-5 shadow-[0_8px_30px_rgba(190,160,140,0.12)] backdrop-blur";
const H2: &str = "m-0 text-[10.5px] font-semibold uppercase tracking-[0.16em] text-[#b09a8d]";
const LABEL: &str = "text-[12px] font-semibold text-[#4a3f39]";

#[component]
pub fn SettingsWindow() -> Element {
    let ctx = use_context::<AppCtx>();
    let mut settings = ctx.settings;
    let mut notice = ctx.notice;
    let status = ctx.status;
    let models = ctx.models;

    // Register Ctrl+Space through Dioxus's shortcut registry. Dioxus installs its
    // own GlobalHotKeyEvent handler at startup, so the crate's receiver channel is
    // inert here; this hook is the path that actually receives presses.
    {
        let engine = (ctx.engine)();
        let mut notice = notice;
        // Accelerator syntax follows the shortcut registry: "ctrl+space".
        let result = dioxus::desktop::use_global_shortcut("ctrl+space", move |state| {
            let Some(engine) = engine.clone() else {
                return;
            };
            let mode = settings().hotkey_mode;
            if let Some(cmd) = crate::engine::command_for_hotkey(mode, state) {
                crate::dlog!("[hotkey] state={state:?} mode={mode:?} -> {cmd:?}");
                engine.send(cmd);
            }
        });
        if let Err(e) = result {
            notice.set(Some(format!("Ctrl+Space could not be registered: {e:?}")));
        }
    }

    let save = move |_| {
        let current = settings();
        match current.save() {
            Ok(()) => {
                let engine = (ctx.engine)();
                if let Some(engine) = engine {
                    engine.send(Command::Update(current));
                }
                notice.set(Some("Saved".into()));
            }
            Err(e) => notice.set(Some(format!("Could not save: {e}"))),
        }
    };

    // Push the current form values to the engine and persist them. Called when a
    // field loses focus so dictation always uses what is on screen, even if the
    // user never presses Save.
    let mut persist = move || {
        let current = settings();
        let engine = (ctx.engine)();
        if let Some(engine) = engine {
            engine.send(Command::Update(current.clone()));
        }
        if let Err(e) = current.save() {
            notice.set(Some(format!("Could not save: {e}")));
        }
    };

    let configured = settings().is_configured();
    let model_list = models();
    let (status_text, status_tone) = status_badge(status(), configured);

    rsx! {
        div {
            class: "flex h-screen flex-col text-[#2b2320] antialiased",
            style: "background: linear-gradient(180deg, #fbf6f2 0%, #faece4 55%, #f9e2d6 100%); font-family: 'Inter','Segoe UI',system-ui,sans-serif;",

            // ── Header ──────────────────────────────────────────────
            header { class: "flex items-center justify-between gap-4 px-7 pt-6 pb-2",
                div { class: "flex items-center gap-3",
                    div {
                        class: "grid h-11 w-11 place-items-center rounded-2xl text-white shadow-[0_6px_18px_rgba(238,143,107,0.45)]",
                        style: "background: linear-gradient(145deg, #f7a582 0%, #ea7d55 100%);",
                        MicGlyph {}
                    }
                    div {
                        h1 {
                            class: "m-0 text-[19px] leading-tight tracking-tight",
                            style: "font-family: {SERIF};",
                            "Dictate Lite"
                        }
                        p { class: "mt-0.5 text-[11.5px] text-[#a3918a]", "Ctrl + Space anywhere to dictate" }
                    }
                }
                div { class: "inline-flex items-center gap-1.5 rounded-full border border-[#ead9d0] bg-white/70 px-3 py-1.5 text-[11px] font-semibold {status_tone}",
                    span { class: "h-1.5 w-1.5 rounded-full bg-current" }
                    "{status_text}"
                }
            }

            // ── Body ────────────────────────────────────────────────
            main { class: "flex flex-1 flex-col gap-3.5 overflow-y-auto px-7 pt-4 pb-3",

                section { class: CARD,
                    h2 { class: H2, "Connection" }
                    p { class: "m-0 text-[11.5px] leading-relaxed text-[#a3918a]",
                        "Works with any OpenAI-compatible transcription endpoint."
                    }

                    label { class: "flex flex-col gap-1.5",
                        span { class: LABEL, "Base URL" }
                        input {
                            class: INPUT,
                            r#type: "text",
                            placeholder: "https://api.openai.com/v1",
                            value: "{settings().base_url}",
                            oninput: move |e| {
                                settings.write().base_url = e.value();
                                notice.set(None);
                            },
                            onblur: move |_| persist(),
                        }
                    }

                    label { class: "flex flex-col gap-1.5",
                        span { class: LABEL, "API Key" }
                        input {
                            class: INPUT,
                            r#type: "password",
                            placeholder: "sk-…",
                            value: "{settings().api_key}",
                            oninput: move |e| {
                                settings.write().api_key = e.value();
                                notice.set(None);
                            },
                            onblur: move |_| persist(),
                        }
                        small { class: "px-1 text-[11px] text-[#b6a79f]", "Stored locally on this device." }
                    }
                }

                section { class: CARD,
                    div { class: "flex items-center justify-between gap-3",
                        h2 { class: H2, "Speech model" }
                        button {
                            class: "rounded-full border border-[#ead9d0] bg-white/80 px-3.5 py-1.5 text-[11px] font-semibold text-[#6b5a51] transition hover:border-[#ee8f6b] hover:text-[#d96b3f] disabled:cursor-not-allowed disabled:opacity-40",
                            disabled: !configured,
                            onclick: move |_| {
                                let engine = (ctx.engine)();
                                if let Some(engine) = engine {
                                    notice.set(Some("Fetching models…".into()));
                                    engine.send(Command::FetchModels);
                                }
                            },
                            "Fetch models"
                        }
                    }

                    if model_list.is_empty() {
                        input {
                            class: INPUT,
                            r#type: "text",
                            placeholder: "whisper-1",
                            value: "{settings().model}",
                            oninput: move |e| {
                                settings.write().model = e.value();
                                notice.set(None);
                            },
                            onblur: move |_| persist(),
                        }
                    } else {
                        div { class: "relative",
                            select {
                                class: "{INPUT} appearance-none pr-10 cursor-pointer",
                                value: "{settings().model}",
                                onchange: move |e| { settings.write().model = e.value(); },
                                for m in model_list.iter() {
                                    option { value: "{m}", selected: *m == settings().model, "{m}" }
                                }
                            }
                            span { class: "pointer-events-none absolute top-1/2 right-4 -translate-y-1/2 text-[10px] text-[#b6a79f]", "▾" }
                        }
                    }

                    label { class: "flex flex-col gap-1.5",
                        span { class: LABEL,
                            "Language "
                            span { class: "font-normal text-[#b6a79f]", "(optional)" }
                        }
                        input {
                            class: INPUT,
                            r#type: "text",
                            placeholder: "en — leave blank to auto-detect",
                            value: "{settings().language}",
                            oninput: move |e| { settings.write().language = e.value(); },
                            onblur: move |_| persist(),
                        }
                    }
                }

                section { class: CARD,
                    h2 { class: H2, "Behaviour" }

                    div { class: "flex gap-1 rounded-full border border-[#f0e2da] bg-[#faf1ea] p-1",
                        for (mode , label) in [
                            (HotkeyMode::Tap, "Tap to start / stop"),
                            (HotkeyMode::Hold, "Hold to talk"),
                        ] {
                            button {
                                class: if settings().hotkey_mode == mode {
                                    "flex-1 rounded-full bg-white px-3 py-2 text-[12px] font-semibold text-[#2b2320] shadow-[0_2px_8px_rgba(190,160,140,0.25)] transition"
                                } else {
                                    "flex-1 rounded-full bg-transparent px-3 py-2 text-[12px] font-medium text-[#a3918a] transition hover:text-[#6b5a51]"
                                },
                                onclick: move |_| {
                                    settings.write().hotkey_mode = mode;
                                    persist();
                                },
                                "{label}"
                            }
                        }
                    }

                    label { class: "flex cursor-pointer items-center gap-3 rounded-2xl px-1 py-1 text-[12.5px] text-[#4a3f39] select-none",
                        input {
                            class: "h-4 w-4 cursor-pointer accent-[#ea7d55]",
                            r#type: "checkbox",
                            checked: settings().clean_filler,
                            onchange: move |e| {
                                settings.write().clean_filler = e.checked();
                                persist();
                            },
                        }
                        span { "Remove filler words (um, uh)" }
                    }
                    label { class: "flex cursor-pointer items-center gap-3 rounded-2xl px-1 py-1 text-[12.5px] text-[#4a3f39] select-none",
                        input {
                            class: "h-4 w-4 cursor-pointer accent-[#ea7d55]",
                            r#type: "checkbox",
                            checked: settings().smart_format,
                            onchange: move |e| {
                                settings.write().smart_format = e.checked();
                                persist();
                            },
                        }
                        span { "Capitalize and tidy spacing" }
                    }
                }
            }

            // ── Footer ──────────────────────────────────────────────
            footer { class: "flex items-center justify-between gap-4 px-7 pt-1 pb-6",
                div { class: "flex-1 truncate text-[11.5px] text-[#a3918a]", "{notice().unwrap_or_default()}" }
                button {
                    class: "rounded-full bg-[#221c19] px-7 py-3 text-[13px] font-semibold text-white shadow-[0_8px_20px_rgba(34,28,25,0.25)] transition hover:bg-[#33291f] active:scale-[0.98]",
                    onclick: save,
                    "Save"
                }
            }
        }
    }
}

fn status_badge(status: Status, configured: bool) -> (&'static str, &'static str) {
    if !configured {
        return ("Needs setup", "text-[#c98a52]");
    }
    match status {
        Status::Idle => ("Ready", "text-[#5f9e6e]"),
        Status::Starting => ("Starting mic…", "text-[#ea7d55]"),
        Status::Recording => ("Listening…", "text-[#ea7d55]"),
        Status::Transcribing => ("Transcribing…", "text-[#b06ad8]"),
    }
}

/// Small inline microphone, drawn as SVG so it scales crisply.
#[component]
fn MicGlyph() -> Element {
    rsx! {
        svg {
            width: "20",
            height: "20",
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
