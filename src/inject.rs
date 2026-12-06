//! Typing/pasting the transcript into the app that currently has focus.
//!
//! Strategy: put text on the clipboard, then synthesize Ctrl+V. Direct keyboard
//! synthesis is unreliable for non-ASCII and slow for long text, so paste is
//! used. The transcript is left on the clipboard on purpose: that is the
//! documented “press Ctrl+V to paste the last transcript” behaviour, and
//! restoring an old clipboard afterwards would both lose the text and destroy
//! any non-text content the user had copied.

use arboard::Clipboard;

/// Copy `text` directly to the system clipboard (used by the history copy button).
pub fn copy_to_clipboard(text: &str) -> Result<(), String> {
    let mut clipboard = Clipboard::new().map_err(|e| format!("clipboard unavailable: {e}"))?;
    clipboard
        .set_text(text.to_string())
        .map_err(|e| format!("could not write to clipboard: {e}"))
}

/// Insert `text` into the focused window.
///
/// Returns `Err` with a user-facing message when the text could not be pasted;
/// in that case it is still on the clipboard so the user can paste it manually.
pub fn insert_text(text: &str) -> Result<(), String> {
    if text.is_empty() {
        return Ok(());
    }

    // Pasting into our own window is never what the user meant: it would land in
    // whichever settings field happens to be focused, and that field persists on
    // blur. Keep the text on the clipboard instead.
    if foreground_belongs_to_us() {
        let _ = copy_to_clipboard(text);
        return Err("Dictate Lite had focus — transcript copied to the clipboard".into());
    }

    copy_to_clipboard(text)?;

    if send_paste() {
        Ok(())
    } else {
        Err("transcript is on the clipboard — press Ctrl+V to paste".into())
    }
}

/// True when the foreground window belongs to this process.
#[cfg(windows)]
fn foreground_belongs_to_us() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

    // SAFETY: both calls are read-only queries on a window handle.
    unsafe {
        let window = GetForegroundWindow();
        if window.0.is_null() {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(window, Some(&mut pid));
        pid != 0 && pid == std::process::id()
    }
}

#[cfg(not(windows))]
fn foreground_belongs_to_us() -> bool {
    false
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
