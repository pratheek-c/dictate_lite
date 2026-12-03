//! Typing/pasting the transcript into the app that currently has focus.
//!
//! Strategy: put text on the clipboard (saving the previous clipboard text), then
//! synthesize Ctrl+V. Direct keyboard synthesis is unreliable for non-ASCII and
//! slow for long text, so paste is used when possible, with a keystroke fallback.

use arboard::Clipboard;

/// Copy `text` directly to the system clipboard (used by the history copy button).
pub fn copy_to_clipboard(text: &str) -> Result<(), String> {
    let mut clipboard = Clipboard::new().map_err(|e| format!("clipboard unavailable: {e}"))?;
    clipboard
        .set_text(text.to_string())
        .map_err(|e| format!("could not write to clipboard: {e}"))
}

/// Insert `text` into the focused window. Returns a description of what happened.
pub fn insert_text(text: &str) -> Result<(), String> {
    if text.is_empty() {
        return Ok(());
    }

    let mut clipboard = Clipboard::new().map_err(|e| format!("clipboard unavailable: {e}"))?;
    // Preserve whatever the user had copied so we can restore it after pasting.
    let previous = clipboard.get_text().ok();

    clipboard
        .set_text(text.to_string())
        .map_err(|e| format!("could not write to clipboard: {e}"))?;

    let pasted = send_paste();

    if !pasted {
        return Err("transcript is on the clipboard — press Ctrl+V to paste".into());
    }

    // Give the target app a moment to read the clipboard before restoring (best-effort)
    // on a detached thread so the overlay hides immediately after pasting.
    if let Some(prev) = previous {
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(250));
            let _ = clipboard.set_text(prev);
        });
    }

    Ok(())
}

#[cfg(windows)]
fn send_paste() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP,
        VK_CONTROL, VK_V,
    };

    let key = |vk: u16, flags: KEYBD_EVENT_FLAGS| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY(vk),
                wScan: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };

    let inputs = [
        key(VK_CONTROL.0, KEYBD_EVENT_FLAGS(0)),
        key(VK_V.0, KEYBD_EVENT_FLAGS(0)),
        key(VK_V.0, KEYEVENTF_KEYUP),
        key(VK_CONTROL.0, KEYEVENTF_KEYUP),
    ];

    // SAFETY: `inputs` is a valid contiguous array of `INPUT` structs with exact element size.
    let sent = unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
    sent == inputs.len() as u32
}

#[cfg(not(windows))]
fn send_paste() -> bool {
    false
}
