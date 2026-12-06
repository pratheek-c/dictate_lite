//! Behaviour card: trigger mode, transcript cleanup, and Windows startup.

use crate::settings::HotkeyMode;
use crate::ui::atoms::{ToggleRow, CARD};
use crate::ui::{AppCtx, NoticeKind};
use dioxus::prelude::*;

#[component]
pub fn BehaviourCard() -> Element {
    let ctx = use_context::<AppCtx>();
    let mut settings = ctx.settings;
    let current = settings();

    rsx! {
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
                            class: if current.hotkey_mode == mode {
                                "rounded-md bg-white px-2.5 py-1 text-zinc-900 shadow-xs transition"
                            } else {
                                "rounded-md px-2.5 py-1 text-zinc-500 transition hover:text-zinc-800"
                            },
                            onclick: move |_| {
                                settings.write().hotkey_mode = mode;
                                ctx.persist(false);
                            },
                            "{label}"
                        }
                    }
                }
            }

            ToggleRow {
                title: "Remove filler words",
                subtitle: "Strip standalone um, uh, erm, and hmm",
                checked: current.clean_filler,
                on_toggle: move |val| {
                    settings.write().clean_filler = val;
                    ctx.persist(false);
                },
            }

            ToggleRow {
                title: "Smart formatting",
                subtitle: "Capitalize the start and tidy spacing",
                checked: current.smart_format,
                on_toggle: move |val| {
                    settings.write().smart_format = val;
                    ctx.persist(false);
                },
            }

            ToggleRow {
                title: "Launch at Windows login",
                subtitle: "Start quietly in the system tray on sign-in",
                checked: current.launch_at_login,
                on_toggle: move |val| {
                    match crate::settings::sync_windows_autostart(val) {
                        Ok(()) => {
                            // Re-read the registry so the checkbox shows reality.
                            let actual = crate::settings::windows_autostart_enabled();
                            settings.write().launch_at_login = actual;
                            ctx.persist(false);
                            ctx.notify(
                                NoticeKind::Info,
                                if actual { "Starting at login" } else { "No longer starting at login" },
                            );
                        }
                        Err(e) => ctx.notify(NoticeKind::Error, e),
                    }
                },
            }
        }
    }
}
