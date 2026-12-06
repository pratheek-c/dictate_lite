//! Tiny debug log, enabled with `DICTATE_DEBUG=1`.
//!
//! Writes next to settings.json so the log survives re-launches and is easy to
//! find. The file handle is opened once and rotated at 5 MB, so leaving debug
//! logging on cannot fill the disk or cost a syscall per line.

use std::io::Write;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

const MAX_BYTES: u64 = 5 * 1024 * 1024;

struct Logger {
    file: Option<std::fs::File>,
    written: u64,
}

static ENABLED: OnceLock<bool> = OnceLock::new();
static LOGGER: OnceLock<Mutex<Logger>> = OnceLock::new();

fn enabled() -> bool {
    *ENABLED.get_or_init(|| {
        std::env::var("DICTATE_DEBUG")
            .map(|v| v == "1")
            .unwrap_or(false)
    })
}

fn path() -> Option<PathBuf> {
    dirs::config_dir().map(|d| d.join("dictate_lite").join("debug.log"))
}

fn open(path: &std::path::Path) -> (Option<std::fs::File>, u64) {
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .ok();
    let written = file
        .as_ref()
        .and_then(|f| f.metadata().ok())
        .map(|m| m.len())
        .unwrap_or(0);
    (file, written)
}

fn rotate_if_needed(logger: &mut Logger) {
    if logger.written < MAX_BYTES {
        return;
    }
    let Some(base) = path() else { return };
    let backup = base.with_extension("log.1");
    let _ = std::fs::rename(&base, &backup);
    let (file, written) = open(&base);
    logger.file = file;
    logger.written = written;
}

fn logger() -> &'static Mutex<Logger> {
    LOGGER.get_or_init(|| {
        let (mut file, mut written) = match path() {
            Some(p) => {
                if let Some(parent) = p.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                open(&p)
            }
            None => (None, 0),
        };
        if written >= MAX_BYTES {
            let mut probe = Logger { file, written };
            rotate_if_needed(&mut probe);
            file = probe.file;
            written = probe.written;
        }
        Mutex::new(Logger { file, written })
    })
}

/// Append a line to the debug log when enabled.
pub fn log(args: std::fmt::Arguments<'_>) {
    if !enabled() {
        return;
    }
    let Ok(mut guard) = logger().lock() else {
        return;
    };
    rotate_if_needed(&mut guard);
    let Some(file) = guard.file.as_mut() else {
        return;
    };
    let mut buf = String::with_capacity(96);
    // Timestamp without pulling in a date crate: seconds since the epoch.
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    use std::fmt::Write as _;
    let _ = write!(buf, "[{secs}] ");
    let _ = std::fmt::write(&mut buf, args);
    buf.push('\n');
    if file.write_all(buf.as_bytes()).is_ok() {
        guard.written = guard.written.saturating_add(buf.len() as u64);
    }
}

#[macro_export]
macro_rules! dlog {
    ($($arg:tt)*) => {
        $crate::log::log(format_args!($($arg)*))
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_helpers_are_disabled_without_env() {
        // Logging must be a no-op (and must not panic) when disabled.
        std::env::remove_var("DICTATE_DEBUG");
        log(format_args!("no-op {}", 1));
    }

    #[test]
    fn rotation_threshold_is_sane() {
        const { assert!(MAX_BYTES >= 1024 * 1024) };
    }
}
