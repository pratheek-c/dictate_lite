//! Transcription card: model selection, model discovery, and vocabulary/keyterms.

use crate::engine::Command;
use crate::ui::atoms::{CARD, FIELD_LABEL, INPUT, MONO_INPUT, SECONDARY_BTN};
use crate::ui::{AppCtx, NoticeKind};
use dioxus::prelude::*;

const CARTESIA_MODELS: &[&str] = &["ink-2", "ink-preview"];

#[component]
pub fn TranscriptionCard() -> Element {
    let ctx = use_context::<AppCtx>();
    let mut settings = ctx.settings;

    let current = settings();
    let is_cartesia = current.is_cartesia_ws();
    let normalized_url = current.normalized_base_url();
    let model_list = (ctx.models)();
    let is_fetching = (ctx.fetching_models)();

    rsx! {
        section { class: "{CARD} p-3.5",
            div { class: "mb-2.5 flex items-center justify-between gap-2",
                div { class: "flex items-center gap-2",
                    h2 { class: "text-[12px] font-semibold tracking-[-0.01em] text-zinc-900",
                        "Transcription"
                    }
                    if is_cartesia {
                        span { class: "rounded bg-emerald-50 px-1.5 py-0.5 font-mono text-[10px] font-medium text-emerald-700",
                            "Realtime WS"
                        }
                    }
                }
                if is_cartesia {
                    div { class: "flex items-center gap-1",
                        for &cm in CARTESIA_MODELS.iter() {
                            {
                                let active = current.model.trim().eq_ignore_ascii_case(cm);
                                rsx! {
                                    button {
                                        r#type: "button",
                                        class: if active {
                                            "rounded-md border border-zinc-900 bg-zinc-900 px-2 py-0.5 font-mono text-[11px] font-medium text-white transition"
                                        } else {
                                            "rounded-md border border-zinc-200 bg-white px-2 py-0.5 font-mono text-[11px] font-medium text-zinc-600 transition hover:border-zinc-300 hover:bg-zinc-50 hover:text-zinc-900"
                                        },
                                        onclick: move |_| {
                                            settings.write().model = cm.to_string();
                                            ctx.persist(false);
                                        },
                                        "{cm}"
                                    }
                                }
                            }
                        }
                    }
                } else {
                    button {
                        class: SECONDARY_BTN,
                        disabled: normalized_url.is_empty() || is_fetching,
                        onclick: move |_| {
                            ctx.persist(false);
                            ctx.set_fetching(true);
                            ctx.notify(NoticeKind::Working, "Fetching models…");
                            ctx.send(Command::FetchModels);
                        },
                        if is_fetching {
                            span {
                                class: "inline-block h-2.5 w-2.5 rounded-full border-[1.5px] border-zinc-300 border-t-zinc-700",
                                style: "animation: dl-spin 0.7s linear infinite;",
                            }
                            "Fetching…"
                        } else {
                            "Fetch models"
                        }
                    }
                }
            }

            div { class: "flex flex-col gap-2",
                label { class: "flex flex-col gap-1",
                    span { class: FIELD_LABEL, "Model" }
                    input {
                        class: MONO_INPUT,
                        r#type: "text",
                        spellcheck: false,
                        placeholder: if is_cartesia { "ink-2" } else { "whisper-1" },
                        value: "{current.model}",
                        oninput: move |e| {
                            settings.write().model = e.value();
                            ctx.clear_notice();
                        },
                        onblur: move |_| ctx.persist(false),
                    }
                }

                if !is_cartesia && !model_list.is_empty() {
                    div { class: "relative",
                        select {
                            class: "h-8 w-full cursor-pointer appearance-none rounded-lg border border-zinc-200 bg-zinc-50 px-2.5 pr-8 font-mono text-[11.5px] text-zinc-700 outline-none transition hover:border-zinc-300 focus:border-zinc-900 focus:bg-white",
                            value: "{current.model}",
                            onchange: move |e| {
                                let picked = e.value();
                                if !picked.is_empty() {
                                    settings.write().model = picked;
                                    ctx.persist(false);
                                }
                            },
                            option { value: "", disabled: true, selected: !model_list.contains(&current.model),
                                "Pick from {model_list.len()} fetched models…"
                            }
                            for m in model_list.iter() {
                                option {
                                    value: "{m}",
                                    selected: *m == current.model,
                                    "{m}"
                                }
                            }
                        }
                        span { class: "pointer-events-none absolute top-1/2 right-2.5 -translate-y-1/2 text-[10px] text-zinc-400",
                            "▾"
                        }
                    }
                }

                label { class: "flex flex-col gap-1",
                    span { class: FIELD_LABEL,
                        if is_cartesia { "Keyterms" } else { "Vocabulary prompt" }
                    }
                    input {
                        class: INPUT,
                        r#type: "text",
                        placeholder: if is_cartesia {
                            "Comma-separated keyterms (e.g. Cartesia, Ink 2…)"
                        } else {
                            "Optional names, acronyms, jargon…"
                        },
                        value: "{current.prompt}",
                        oninput: move |e| {
                            settings.write().prompt = e.value();
                            ctx.clear_notice();
                        },
                        onblur: move |_| ctx.persist(false),
                    }
                }

                if is_cartesia {
                    label { class: "flex flex-col gap-1",
                        div { class: "flex items-center justify-between",
                            span { class: FIELD_LABEL, "API version" }
                            span { class: "text-[10.5px] text-zinc-400", "Override if Cartesia rejects the request" }
                        }
                        input {
                            class: MONO_INPUT,
                            r#type: "text",
                            spellcheck: false,
                            placeholder: "2026-08-14",
                            value: "{current.cartesia_version}",
                            oninput: move |e| {
                                settings.write().cartesia_version = e.value();
                                ctx.clear_notice();
                            },
                            onblur: move |_| ctx.persist(false),
                        }
                    }
                }
            }
        }
    }
}
