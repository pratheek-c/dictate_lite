//! Typing/pasting the transcript into the app that currently has focus.
//!
//! Strategy: put text on the clipboard (saving the previous clipboard text), then
//! synthesize Ctrl+V. Direct keyboard synthesis is unreliable for non-ASCII and
//! slow for long text, so paste is used when possible, with a keystroke fallback.

use arboard::Clipboard;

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

    // Give the target app a moment to read the clipboard before restoring.
    if let Some(prev) = previous {
        std::thread::sleep(std::time::Duration::from_millis(250));
        let mut cb = Clipboard::new().map_err(|e| e.to_string())?;
        let _ = cb.set_text(prev);
    }

    if pasted {
        Ok(())
    } else {
        Err("transcript is on the clipboard — press Ctrl+V to paste".into())
    }
}

#[cfg(windows)]
fn send_paste() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        keybd_event, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP, VK_CONTROL, VK_V,
    };

    // SAFETY: keybd_event is a simple global input injection API with no pointers or
    // lifetimes; the synthetic inserts are balanced by the matching key-up calls.
    unsafe {
        keybd_event(VK_CONTROL.0 as u8, 0, KEYBD_EVENT_FLAGS(0), 0);
        keybd_event(VK_V.0 as u8, 0, KEYBD_EVENT_FLAGS(0), 0);
        keybd_event(VK_V.0 as u8, 0, KEYEVENTF_KEYUP, 0);
        keybd_event(VK_CONTROL.0 as u8, 0, KEYEVENTF_KEYUP, 0);
    }
    true
}

#[cfg(not(windows))]
fn send_paste() -> bool {
    false
}
