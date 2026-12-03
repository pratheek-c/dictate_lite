//! Main desktop window: crisp neutral utility layout with Settings and Activity views.

use crate::engine::{Command, Status};
use crate::inject;
use crate::settings::HotkeyMode;
use crate::ui::{AppCtx, Notice, NoticeKind};
use dioxus::prelude::*;
use std::time::{Duration, Instant};

const INPUT: &str = "h-8 w-full rounded-lg border border-zinc-200 bg-zinc-50/70 px-2.5 text-[12.5px] text-zinc-900 placeholder:text-zinc-400 outline-none transition focus:border-zinc-900 focus:bg-white focus:ring-2 focus:ring-zinc-900/10";
const MONO_INPUT: &str = "h-8 w-full rounded-lg border border-zinc-200 bg-zinc-50/70 px-2.5 font-mono text-[12px] text-zinc-900 placeholder:font-sans placeholder:text-zinc-400 outline-none transition focus:border-zinc-900 focus:bg-white focus:ring-2 focus:ring-zinc-900/10";
const CARD: &str = "rounded-xl border border-zinc-200/90 bg-white shadow-[0_1px_2px_rgba(0,0,0,0.03)]";
const FIELD_LABEL: &str = "text-[11px] font-medium text-zinc-600";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Settings,
    Activity,
}

struct ProviderPreset {
    name: &'static str,
    base_url: &'static str,
    model: &'static str,
}

struct LanguagePreset {
    code: &'static str,
    short: &'static str,
    label: &'static str,
}

const LANG_PRESETS: &[LanguagePreset] = &[
    LanguagePreset {
        code: "",
        short: "Auto",
        label: "Auto (EN / ML)",
    },
    LanguagePreset {
        code: "en",
        short: "EN",
        label: "English (en)",
    },
    LanguagePreset {
        code: "ml",
        short: "ML",
        label: "Malayalam (ml)",
    },
];

const PRESETS: &[ProviderPreset] = &[
    ProviderPreset {
        name: "OpenAI",
        base_url: "https://api.openai.com/v1",
        model: "whisper-1",
    },
    ProviderPreset {
        name: "Groq",
        base_url: "https://api.groq.com/openai/v1",
        model: "whisper-large-v3-turbo",
    },
    ProviderPreset {
        name: "DeepInfra",
        base_url: "https://api.deepinfra.com/v1/openai",
        model: "openai/whisper-large-v3-turbo",
    },
    ProviderPreset {
        name: "Local",
        base_url: "http://localhost:8000/v1",
        model: "whisper-1",
    },
];

#[component]
pub fn SettingsWindow() -> Element {
    let ctx = use_context::<AppCtx>();
    let mut settings = ctx.settings;
    let mut saved_settings = ctx.saved_settings;
    let mut notice = ctx.notice;
    let mut fetching_models = ctx.fetching_models;
    let mut history = ctx.history;
    let status = ctx.status;
    let models = ctx.models;

    let mut active_tab = use_signal(|| Tab::Settings);
    let mut show_key = use_signal(|| false);
    let mut copied_id = use_signal(|| None::<u64>);

    // Live audio level & timer in the main window, active ONLY while recording.
    let mut live_level = use_signal(|| 0.0f32);
    let mut live_elapsed = use_signal(|| 0u64);
    let mut live_tick = use_signal(|| 0u64);

    use_effect(move || {
        let current_status = status();
        if current_status != Status::Recording {
            live_level.set(0.0);
            live_elapsed.set(0);
            return;
        }
        let Some(engine) = (ctx.engine)() else {
            return;
        };
        spawn(async move {
            let started = Instant::now();
            while *status.peek() == Status::Recording {
                live_level.set(engine.audio_level());
                live_elapsed.set(started.elapsed().as_secs());
                live_tick.with_mut(|t| *t = t.wrapping_add(1));
                tokio::time::sleep(Duration::from_millis(55)).await;
            }
        });
    });

    // Register Ctrl+Space through Dioxus's shortcut registry. Dioxus installs its
    // own GlobalHotKeyEvent handler at startup, so the crate's receiver channel is
    // inert here; this hook is the path that actually receives presses.
    {
        let engine = (ctx.engine)();
        let mut notice = notice;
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
            notice.set(Some(Notice::error(format!(
                "Ctrl+Space could not be registered: {e:?}"
            ))));
        }
    }

    // Push the current form values to the engine and persist them to disk.
    let mut persist = move |confirm: bool| {
        let current = settings();
        if let Some(engine) = (ctx.engine)() {
            engine.send(Command::Update(current.clone()));
        }
        match current.save() {
            Ok(()) => {
                saved_settings.set(current);
                if confirm {
                    notice.set(Some(Notice::success("Settings saved")));
                }
            }
            Err(e) => notice.set(Some(Notice::error(format!("Could not save: {e}")))),
        }
    };

    let current_settings = settings();
    let dirty = current_settings != saved_settings();
    let configured = current_settings.is_configured();
    let current_status = status();
    let model_list = models();
    let history_items = history();
    let is_fetching = fetching_models();
    let normalized_url = current_settings.normalized_base_url();

    let (status_label, status_dot, status_pill) = status_meta(current_status, configured);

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
                        if !history_items.is_empty() {
                            span { class: "rounded-full bg-zinc-200/80 px-1.5 py-0 text-[10px] font-semibold tabular-nums text-zinc-700",
                                "{history_items.len()}"
                            }
                        }
                    }
                }

                // Status badge
                div { class: "inline-flex items-center gap-1.5 rounded-full border px-2.5 py-1 text-[11px] font-medium {status_pill}",
                    if current_status == Status::Transcribing {
                        span {
                            class: "inline-block h-2.5 w-2.5 rounded-full border-[1.5px] border-indigo-200 border-t-indigo-600",
                            style: "animation: dl-spin 0.7s linear infinite;",
                        }
                    } else {
                        span {
                            class: "h-1.5 w-1.5 rounded-full {status_dot}",
                            style: if matches!(current_status, Status::Recording | Status::Starting) {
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
                                    match current_settings.hotkey_mode {
                                        HotkeyMode::Tap => "Tap",
                                        HotkeyMode::Hold => "Hold",
                                    }
                                }
                            }

                            div { class: "flex items-center gap-2",
                                // Quick EN / ML / Auto switcher
                                div { class: "inline-flex items-center rounded-md bg-zinc-100 p-0.5 text-[11px] font-medium",
                                    for lp in LANG_PRESETS.iter() {
                                        {
                                            let active = current_settings.language.trim().eq_ignore_ascii_case(lp.code);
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
                                                        persist(false);
                                                        notice.set(Some(Notice::info(format!("Language: {label}"))));
                                                    },
                                                    "{short}"
                                                }
                                            }
                                        }
                                    }
                                }

                                if current_status == Status::Recording {
                                    span { class: "mr-1 font-mono text-[11px] tabular-nums text-red-600",
                                        {format_timer(live_elapsed())}
                                    }
                                    button {
                                        class: "rounded-md border border-zinc-200 bg-white px-2 py-1 text-[11.5px] font-medium text-zinc-600 transition hover:bg-zinc-50 hover:text-zinc-900",
                                        onclick: move |_| {
                                            if let Some(engine) = (ctx.engine)() {
                                                engine.send(Command::Cancel);
                                                notice.set(Some(Notice::info("Recording cancelled")));
                                            }
                                        },
                                        "Cancel"
                                    }
                                    button {
                                        class: "inline-flex items-center gap-1.5 rounded-md bg-red-600 px-2.5 py-1 text-[11.5px] font-medium text-white transition hover:bg-red-700",
                                        onclick: move |_| {
                                            if let Some(engine) = (ctx.engine)() {
                                                engine.send(Command::StopRecording);
                                            }
                                        },
                                        span { class: "h-1.5 w-1.5 rounded-[1px] bg-white" }
                                        "Stop"
                                    }
                                } else {
                                    button {
                                        class: "inline-flex items-center gap-1.5 rounded-md border border-zinc-200 bg-zinc-50 px-2.5 py-1 text-[11.5px] font-medium text-zinc-700 transition hover:border-zinc-300 hover:bg-zinc-100 hover:text-zinc-900 disabled:cursor-not-allowed disabled:opacity-45",
                                        disabled: !configured || current_status != Status::Idle,
                                        onclick: move |_| {
                                            persist(false);
                                            if let Some(engine) = (ctx.engine)() {
                                                engine.send(Command::Toggle);
                                            }
                                        },
                                        span { class: "h-1.5 w-1.5 rounded-full bg-red-500" }
                                        if current_status == Status::Transcribing {
                                            "Working…"
                                        } else {
                                            "Test mic"
                                        }
                                    }
                                }
                            }
                        }

                        // ── Endpoint Card ───────────────────────────
                        section { class: "{CARD} p-3.5",
                            div { class: "mb-2.5 flex items-center justify-between gap-2",
                                h2 { class: "text-[12px] font-semibold tracking-[-0.01em] text-zinc-900",
                                    "Endpoint"
                                }
                                div { class: "flex items-center gap-1",
                                    for preset in PRESETS.iter() {
                                        {
                                            let is_active = normalized_url.eq_ignore_ascii_case(preset.base_url);
                                            let preset_url = preset.base_url;
                                            let preset_model = preset.model;
                                            let preset_name = preset.name;
                                            rsx! {
                                                button {
                                                    class: if is_active {
                                                        "rounded-md border border-zinc-900 bg-zinc-900 px-2 py-0.5 text-[11px] font-medium text-white transition"
                                                    } else {
                                                        "rounded-md border border-zinc-200 bg-white px-2 py-0.5 text-[11px] font-medium text-zinc-600 transition hover:border-zinc-300 hover:bg-zinc-50 hover:text-zinc-900"
                                                    },
                                                    onclick: move |_| {
                                                        settings.with_mut(|s| {
                                                            s.base_url = preset_url.to_string();
                                                            s.model = preset_model.to_string();
                                                        });
                                                        persist(false);
                                                        notice.set(Some(Notice::info(format!("Switched preset to {preset_name}"))));
                                                    },
                                                    "{preset_name}"
                                                }
                                            }
                                        }
                                    }
                                }
                            }

                            div { class: "flex flex-col gap-2",
                                label { class: "flex flex-col gap-1",
                                    span { class: FIELD_LABEL, "Base URL" }
                                    input {
                                        class: MONO_INPUT,
                                        r#type: "text",
                                        spellcheck: false,
                                        placeholder: "https://api.openai.com/v1",
                                        value: "{current_settings.base_url}",
                                        oninput: move |e| {
                                            settings.write().base_url = e.value();
                                            notice.set(None);
                                        },
                                        onblur: move |_| persist(false),
                                    }
                                }

                                label { class: "flex flex-col gap-1",
                                    div { class: "flex items-center justify-between",
                                        span { class: FIELD_LABEL, "API Key" }
                                        span { class: "text-[10.5px] text-zinc-400", "Stored locally on this device" }
                                    }
                                    div { class: "relative",
                                        input {
                                            class: "{MONO_INPUT} pr-14",
                                            r#type: if show_key() { "text" } else { "password" },
                                            spellcheck: false,
                                            placeholder: "sk-…",
                                            value: "{current_settings.api_key}",
                                            oninput: move |e| {
                                                settings.write().api_key = e.value();
                                                notice.set(None);
                                            },
                                            onblur: move |_| persist(false),
                                        }
                                        button {
                                            r#type: "button",
                                            class: "absolute top-1/2 right-1.5 -translate-y-1/2 rounded-md px-2 py-1 text-[11px] font-medium text-zinc-500 transition hover:bg-zinc-100 hover:text-zinc-800",
                                            onclick: move |_| show_key.toggle(),
                                            if show_key() { "Hide" } else { "Show" }
                                        }
                                    }
                                }
                            }
                        }

                        // ── Transcription Card ──────────────────────
                        section { class: "{CARD} p-3.5",
                            div { class: "mb-2.5 flex items-center justify-between gap-2",
                                h2 { class: "text-[12px] font-semibold tracking-[-0.01em] text-zinc-900",
                                    "Transcription"
                                }
                                button {
                                    class: "inline-flex items-center gap-1.5 rounded-md border border-zinc-200 bg-white px-2.5 py-0.5 text-[11px] font-medium text-zinc-700 transition hover:border-zinc-300 hover:bg-zinc-50 hover:text-zinc-900 disabled:cursor-not-allowed disabled:opacity-45",
                                    disabled: normalized_url.is_empty() || is_fetching,
                                    onclick: move |_| {
                                        persist(false);
                                        if let Some(engine) = (ctx.engine)() {
                                            fetching_models.set(true);
                                            notice.set(Some(Notice::working("Fetching models…")));
                                            engine.send(Command::FetchModels);
                                        }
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

                            div { class: "flex flex-col gap-2",
                                label { class: "flex flex-col gap-1",
                                    span { class: FIELD_LABEL, "Model" }
                                    input {
                                        class: MONO_INPUT,
                                        r#type: "text",
                                        spellcheck: false,
                                        placeholder: "whisper-1",
                                        value: "{current_settings.model}",
                                        oninput: move |e| {
                                            settings.write().model = e.value();
                                            notice.set(None);
                                        },
                                        onblur: move |_| persist(false),
                                    }
                                }

                                if !model_list.is_empty() {
                                    div { class: "relative",
                                        select {
                                            class: "h-8 w-full cursor-pointer appearance-none rounded-lg border border-zinc-200 bg-zinc-50 px-2.5 pr-8 font-mono text-[11.5px] text-zinc-700 outline-none transition hover:border-zinc-300 focus:border-zinc-900 focus:bg-white",
                                            value: "{current_settings.model}",
                                            onchange: move |e| {
                                                let picked = e.value();
                                                if !picked.is_empty() {
                                                    settings.write().model = picked;
                                                    persist(false);
                                                }
                                            },
                                            option { value: "", disabled: true, selected: !model_list.contains(&current_settings.model),
                                                "Pick from {model_list.len()} fetched models…"
                                            }
                                            for m in model_list.iter() {
                                                option {
                                                    value: "{m}",
                                                    selected: *m == current_settings.model,
                                                    "{m}"
                                                }
                                            }
                                        }
                                        span { class: "pointer-events-none absolute top-1/2 right-2.5 -translate-y-1/2 text-[10px] text-zinc-400",
                                            "▾"
                                        }
                                    }
                                }

                                div { class: "grid grid-cols-3 gap-2.5",
                                    label { class: "col-span-1 flex flex-col gap-1",
                                        div { class: "flex items-center justify-between",
                                            span { class: FIELD_LABEL, "Language" }
                                            span { class: "text-[10px] text-zinc-400", "en / ml" }
                                        }
                                        input {
                                            class: MONO_INPUT,
                                            r#type: "text",
                                            spellcheck: false,
                                            placeholder: "auto (en, ml…)",
                                            value: "{current_settings.language}",
                                            oninput: move |e| {
                                                settings.write().language = e.value();
                                                notice.set(None);
                                            },
                                            onblur: move |_| persist(false),
                                        }
                                    }
                                    label { class: "col-span-2 flex flex-col gap-1",
                                        span { class: FIELD_LABEL, "Vocabulary prompt" }
                                        input {
                                            class: INPUT,
                                            r#type: "text",
                                            placeholder: "Optional names, acronyms, jargon…",
                                            value: "{current_settings.prompt}",
                                            oninput: move |e| {
                                                settings.write().prompt = e.value();
                                                notice.set(None);
                                            },
                                            onblur: move |_| persist(false),
                                        }
                                    }
                                }
                            }
                        }

                        // ── Behaviour Card ──────────────────────────
                        section { class: "{CARD} divide-y divide-zinc-100",
                            // Hotkey Mode Row
                            div { class: "flex items-center justify-between gap-3 px-3.5 py-2",
                                div {
                                    div { class: "text-[12.5px] font-medium text-zinc-900", "Trigger mode" }
                                    div { class: "text-[11px] text-zinc-500", "How Ctrl + Space activates recording" }
                                }
                                div { class: "inline-flex rounded-lg bg-zinc-100 p-0.5 text-[11.5px] font-medium",
                                    for (mode, label) in [
                                        (HotkeyMode::Tap, "Tap"),
                                        (HotkeyMode::Hold, "Hold to talk"),
                                    ] {
                                        button {
                                            class: if current_settings.hotkey_mode == mode {
                                                "rounded-md bg-white px-2.5 py-1 text-zinc-900 shadow-xs transition"
                                            } else {
                                                "rounded-md px-2.5 py-1 text-zinc-500 transition hover:text-zinc-800"
                                            },
                                            onclick: move |_| {
                                                settings.write().hotkey_mode = mode;
                                                persist(false);
                                            },
                                            "{label}"
                                        }
                                    }
                                }
                            }

                            ToggleRow {
                                title: "Remove filler words",
                                subtitle: "Strip standalone um, uh, erm, and hmm",
                                checked: current_settings.clean_filler,
                                on_toggle: move |val| {
                                    settings.write().clean_filler = val;
                                    persist(false);
                                },
                            }

                            ToggleRow {
                                title: "Smart formatting",
                                subtitle: "Capitalize the start and tidy spacing",
                                checked: current_settings.smart_format,
                                on_toggle: move |val| {
                                    settings.write().smart_format = val;
                                    persist(false);
                                },
                            }

                            ToggleRow {
                                title: "Start in system tray",
                                subtitle: "Launch hidden in the background",
                                checked: current_settings.start_hidden,
                                on_toggle: move |val| {
                                    settings.write().start_hidden = val;
                                    persist(false);
                                },
                            }
                        }
                    }
                } else {
                    // ── Activity / Studio Tab ───────────────────────
                    div { class: "flex flex-col gap-3",
                        // Live Recorder Control Card
                        section { class: "{CARD} p-4",
                            div { class: "flex items-center justify-between gap-3",
                                div { class: "flex items-center gap-3",
                                    button {
                                        class: if current_status == Status::Recording {
                                            "grid h-11 w-11 shrink-0 place-items-center rounded-full bg-red-600 text-white shadow-sm transition hover:bg-red-700 active:scale-95"
                                        } else {
                                            "grid h-11 w-11 shrink-0 place-items-center rounded-full bg-zinc-900 text-white shadow-sm transition hover:bg-zinc-800 active:scale-95 disabled:cursor-not-allowed disabled:opacity-40"
                                        },
                                        disabled: !configured || matches!(current_status, Status::Starting | Status::Transcribing),
                                        onclick: move |_| {
                                            persist(false);
                                            if let Some(engine) = (ctx.engine)() {
                                                engine.send(Command::Toggle);
                                            }
                                        },
                                        if current_status == Status::Recording {
                                            span { class: "h-3.5 w-3.5 rounded-[3px] bg-white" }
                                        } else {
                                            MicGlyph { size: 18 }
                                        }
                                    }

                                    div {
                                        div { class: "text-[13px] font-semibold text-zinc-900",
                                            match current_status {
                                                Status::Idle => "Ready to dictate",
                                                Status::Starting => "Opening microphone…",
                                                Status::Recording => "Listening…",
                                                Status::Transcribing => "Transcribing audio…",
                                            }
                                        }
                                        div { class: "mt-0.5 truncate font-mono text-[11px] text-zinc-500",
                                            "{current_settings.model}"
                                        }
                                    }
                                }

                                // Live waveform & timer / cancel
                                div { class: "flex items-center gap-2.5",
                                    if current_status == Status::Recording {
                                        div { class: "flex h-6 items-center gap-[2.5px]",
                                            for i in 0..9usize {
                                                span {
                                                    class: "w-[2.5px] rounded-full bg-red-500 transition-[height] duration-75",
                                                    style: studio_bar_style(i, live_level(), live_tick()),
                                                }
                                            }
                                        }
                                        span { class: "font-mono text-[12px] font-medium tabular-nums text-zinc-700",
                                            {format_timer(live_elapsed())}
                                        }
                                        button {
                                            class: "rounded-md border border-zinc-200 px-2 py-1 text-[11px] font-medium text-zinc-600 transition hover:bg-zinc-50 hover:text-zinc-900",
                                            onclick: move |_| {
                                                if let Some(engine) = (ctx.engine)() {
                                                    engine.send(Command::Cancel);
                                                    notice.set(Some(Notice::info("Recording cancelled")));
                                                }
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
                                if !history_items.is_empty() {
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

                            if history_items.is_empty() {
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
                                    for item in history_items.iter() {
                                        {
                                            let id = item.id;
                                            let text = item.text.clone();
                                            let words = item.words;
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
                                                                    notice.set(Some(Notice::success("Copied to clipboard")));
                                                                    spawn(async move {
                                                                        tokio::time::sleep(Duration::from_millis(1600)).await;
                                                                        if *copied_id.peek() == Some(id) {
                                                                            copied_id.set(None);
                                                                        }
                                                                    });
                                                                }
                                                                Err(e) => notice.set(Some(Notice::error(e))),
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

            // ── Sticky Footer ───────────────────────────────────────
            footer { class: "flex h-11 shrink-0 items-center justify-between gap-3 border-t border-zinc-200 bg-white px-4",
                div { class: "flex min-w-0 flex-1 items-center gap-2 text-[11.5px]",
                    if let Some(n) = notice() {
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

                button {
                    class: if dirty {
                        "shrink-0 rounded-lg bg-zinc-900 px-4 py-1.5 text-[12px] font-medium text-white shadow-xs transition hover:bg-zinc-800 active:scale-[0.98]"
                    } else {
                        "shrink-0 rounded-lg border border-zinc-200 bg-white px-4 py-1.5 text-[12px] font-medium text-zinc-700 transition hover:bg-zinc-50 active:scale-[0.98]"
                    },
                    onclick: move |_| persist(true),
                    if dirty { "Save changes" } else { "Save" }
                }
            }
        }
    }
}

#[component]
fn ToggleRow(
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

fn status_meta(status: Status, configured: bool) -> (&'static str, &'static str, &'static str) {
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

fn format_timer(secs: u64) -> String {
    format!("{}:{:02}", secs / 60, secs % 60)
}

fn studio_bar_style(index: usize, level: f32, tick: u64) -> String {
    const ENVELOPE: [f32; 9] = [0.35, 0.58, 0.80, 0.95, 1.0, 0.95, 0.80, 0.58, 0.35];
    let phase = (tick as f32 * 0.45 + index as f32 * 0.85).sin() * 0.5 + 0.5;
    let energy = level.clamp(0.0, 1.0);
    let h = 4.0 + (16.0 * ENVELOPE[index] * (0.14 + energy * (0.55 + 0.45 * phase)));
    format!("height: {:.1}px;", h.clamp(4.0, 20.0))
}

#[component]
fn MicGlyph(size: u32) -> Element {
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
