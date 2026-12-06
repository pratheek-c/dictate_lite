//! Global Ctrl+Space detection.
//!
//! `global-hotkey` (used indirectly by Dioxus) implements key *release* by
//! spawning a thread that busy-spins on `GetAsyncKeyState` until the key comes
//! up — a whole CPU core while the user holds the shortcut. It also waits for
//! the *Space* key rather than the modifiers, so releasing Ctrl first never ends
//! a hold-to-talk recording.
//!
//! This module polls instead: one thread, 15 ms cadence, edge-detected, and it
//! understands both keys. It costs well under 0.1% of a core and gives exact
//! press/release semantics for both hotkey modes.

use crate::settings::HotkeyMode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Press/release edge of the global hotkey.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeyState {
    Pressed,
    Released,
}

/// Decide what a hotkey edge means for the current mode.
///
/// Kept as a pure function so the hotkey rules are testable.
pub fn command_for_hotkey(mode: HotkeyMode, state: HotkeyState) -> Option<Action> {
    match (mode, state) {
        (HotkeyMode::Tap, HotkeyState::Pressed) => Some(Action::Toggle),
        (HotkeyMode::Hold, HotkeyState::Pressed) => Some(Action::Start),
        (HotkeyMode::Hold, HotkeyState::Released) => Some(Action::Stop),
        // Tap mode acts on press only; ignore the release.
        (HotkeyMode::Tap, HotkeyState::Released) => None,
    }
}

/// The three actions a hotkey press can produce.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Toggle,
    Start,
    Stop,
}

/// Start the polling detector. The thread lives for the process lifetime.
pub fn spawn(on_event: impl Fn(HotkeyState) + Send + 'static) -> Arc<AtomicBool> {
    let running = Arc::new(AtomicBool::new(true));
    let flag = running.clone();
    let spawned = std::thread::Builder::new()
        .name("dictate-hotkey".into())
        .spawn(move || poll_loop(&flag, on_event));
    if let Err(e) = spawned {
        // Never take the app down over this: the on-screen buttons still work.
        crate::dlog!("[hotkey] could not start the detector: {e}");
    }
    running
}

#[cfg(windows)]
fn poll_loop(running: &AtomicBool, on_event: impl Fn(HotkeyState)) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, VK_CONTROL, VK_LCONTROL, VK_RCONTROL, VK_SPACE,
    };

    let mut was_down = false;
    while running.load(Ordering::Relaxed) {
        // SAFETY: GetAsyncKeyState is a pure query for a virtual-key code.
        let down = |vk: u16| (unsafe { GetAsyncKeyState(vk as i32) } as u16 & 0x8000) != 0;
        let ctrl = down(VK_CONTROL.0) || down(VK_LCONTROL.0) || down(VK_RCONTROL.0);
        let is_down = ctrl && down(VK_SPACE.0);

        if is_down != was_down {
            was_down = is_down;
            on_event(if is_down {
                HotkeyState::Pressed
            } else {
                HotkeyState::Released
            });
        }
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
}

#[cfg(not(windows))]
fn poll_loop(running: &AtomicBool, _on_event: impl Fn(HotkeyState)) {
    while running.load(Ordering::Relaxed) {
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tap_mode_toggles_on_press_only() {
        assert_eq!(
            command_for_hotkey(HotkeyMode::Tap, HotkeyState::Pressed),
            Some(Action::Toggle)
        );
        assert_eq!(
            command_for_hotkey(HotkeyMode::Tap, HotkeyState::Released),
            None
        );
    }

    #[test]
    fn hold_mode_brackets_the_recording() {
        assert_eq!(
            command_for_hotkey(HotkeyMode::Hold, HotkeyState::Pressed),
            Some(Action::Start)
        );
        assert_eq!(
            command_for_hotkey(HotkeyMode::Hold, HotkeyState::Released),
            Some(Action::Stop)
        );
    }
}
