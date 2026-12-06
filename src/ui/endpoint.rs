//! Endpoint card: provider presets, base URL, and credentials.

use crate::settings::{Settings, Transport};
use crate::ui::atoms::{CARD, FIELD_LABEL, MONO_INPUT};
use crate::ui::{AppCtx, NoticeKind};
use dioxus::prelude::*;

struct ProviderPreset {
    name: &'static str,
    base_url: &'static str,
    model: &'static str,
    transport: Transport,
}

const PRESETS: &[ProviderPreset] = &[
    ProviderPreset {
        name: "OpenAI",
        base_url: "https://api.openai.com/v1",
        model: "whisper-1",
        transport: Transport::OpenAiHttp,
    },
    ProviderPreset {
        name: "Groq",
        base_url: "https://api.groq.com/openai/v1",
        model: "whisper-large-v3-turbo",
        transport: Transport::OpenAiHttp,
    },
    ProviderPreset {
        name: "DeepInfra",
        base_url: "https://api.deepinfra.com/v1/openai",
        model: "openai/whisper-large-v3-turbo",
        transport: Transport::OpenAiHttp,
    },
    ProviderPreset {
        name: "Cartesia",
        base_url: "wss://api.cartesia.ai/stt/turns/websocket",
        model: "ink-2",
        transport: Transport::CartesiaWs,
    },
    ProviderPreset {
        name: "Local",
        base_url: "http://localhost:8000/v1",
        model: "whisper-1",
        transport: Transport::OpenAiHttp,
    },
];

#[component]
pub fn EndpointCard() -> Element {
    let ctx = use_context::<AppCtx>();
    let mut settings = ctx.settings;
    let mut show_key = use_signal(|| false);

    let current = settings();
    let normalized_url = current.normalized_base_url();

    rsx! {
        section { class: "{CARD} p-3.5",
            div { class: "mb-2.5 flex items-center justify-between gap-2",
                h2 { class: "text-[12px] font-semibold tracking-[-0.01em] text-zinc-900",
                    "Endpoint"
                }
                div { class: "flex items-center gap-1",
                    for preset in PRESETS.iter() {
                        {
                            let is_active = normalized_url.eq_ignore_ascii_case(preset.base_url);
                            let has_saved_key = current.has_key_for(preset.base_url);
                            let preset_url = preset.base_url;
                            let preset_model = preset.model;
                            let preset_name = preset.name;
                            let preset_transport = preset.transport;
                            rsx! {
                                button {
                                    class: if is_active {
                                        "inline-flex items-center gap-1 rounded-md border border-zinc-900 bg-zinc-900 px-2 py-0.5 text-[11px] font-medium text-white transition"
                                    } else {
                                        "inline-flex items-center gap-1 rounded-md border border-zinc-200 bg-white px-2 py-0.5 text-[11px] font-medium text-zinc-600 transition hover:border-zinc-300 hover:bg-zinc-50 hover:text-zinc-900"
                                    },
                                    onclick: move |_| {
                                        settings.with_mut(|s| {
                                            s.switch_provider(preset_url, preset_model, preset_transport);
                                        });
                                        ctx.persist(false);
                                        ctx.notify(NoticeKind::Info, format!("Switched preset to {preset_name}"));
                                    },
                                    if has_saved_key {
                                        span {
                                            class: if is_active {
                                                "h-1.5 w-1.5 rounded-full bg-emerald-400"
                                            } else {
                                                "h-1.5 w-1.5 rounded-full bg-emerald-500"
                                            },
                                        }
                                    }
                                    "{preset_name}"
                                }
                            }
                        }
                    }
                }
            }

            div { class: "flex flex-col gap-2",
                label { class: "flex flex-col gap-1",
                    div { class: "flex items-center justify-between",
                        span { class: FIELD_LABEL, "Base URL" }
                        span { class: "text-[10.5px] text-zinc-400",
                            if current.is_cartesia_ws() { "Realtime WebSocket" } else { "HTTP endpoint" }
                        }
                    }
                    input {
                        class: MONO_INPUT,
                        r#type: "text",
                        spellcheck: false,
                        placeholder: "https://api.openai.com/v1",
                        value: "{current.base_url}",
                        oninput: move |e| {
                            let value = e.value();
                            let implied = Settings::transport_for_url(&value);
                            settings.with_mut(|s| {
                                s.base_url = value;
                                s.transport = implied;
                            });
                            ctx.clear_notice();
                        },
                        onblur: move |_| ctx.persist(false),
                    }
                }

                label { class: "flex flex-col gap-1",
                    div { class: "flex items-center justify-between",
                        span { class: FIELD_LABEL, "API Key" }
                        span { class: "text-[10.5px] text-zinc-400", "Encrypted on this device" }
                    }
                    div { class: "relative",
                        input {
                            class: "{MONO_INPUT} pr-14",
                            r#type: if show_key() { "text" } else { "password" },
                            spellcheck: false,
                            placeholder: "sk-…",
                            value: "{current.api_key}",
                            oninput: move |e| {
                                settings.write().api_key = e.value().into();
                                ctx.clear_notice();
                            },
                            onblur: move |_| ctx.persist(false),
                        }
                        button {
                            r#type: "button",
                            class: "absolute top-1/2 right-1.5 -translate-y-1/2 rounded-md px-2 py-1 text-[11px] font-medium text-zinc-500 transition hover:bg-zinc-100 hover:text-zinc-800",
                            onclick: move |_| show_key.toggle(),
                            if show_key() { "Hide" } else { "Show" }
                        }
                    }
                }

                if !current.provider_keys.is_empty() {
                    div { class: "flex items-center justify-between",
                        span { class: "text-[10.5px] text-zinc-400",
                            "{current.provider_keys.len()} provider key(s) saved"
                        }
                        button {
                            r#type: "button",
                            class: "rounded-md px-1.5 py-0.5 text-[10.5px] font-medium text-zinc-500 transition hover:bg-zinc-100 hover:text-zinc-800",
                            onclick: move |_| {
                                settings.write().forget_keys();
                                ctx.persist(false);
                                ctx.notify(NoticeKind::Info, "Saved API keys cleared");
                            },
                            "Forget keys"
                        }
                    }
                }
            }
        }
    }
}
