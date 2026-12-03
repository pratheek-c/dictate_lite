//! Tiny append-only debug log, enabled with `DICTATE_DEBUG=1`.
//!
//! Writes next to settings.json so the log survives re-launches and is easy to find.

use std::io::Write;
use std::sync::OnceLock;

static ENABLED: OnceLock<bool> = OnceLock::new();
static PATH: OnceLock<Option<std::path::PathBuf>> = OnceLock::new();

fn enabled() -> bool {
    *ENABLED.get_or_init(|| std::env::var("DICTATE_DEBUG").map(|v| v == "1").unwrap_or(false))
}

fn path() -> Option<&'static std::path::PathBuf> {
    PATH.get_or_init(|| {
        dirs::config_dir().map(|d| {
            let dir = d.join("dictate_lite");
            let _ = std::fs::create_dir_all(&dir);
            dir.join("debug.log")
        })
    })
    .as_ref()
}

/// Append a line to the debug log when enabled.
pub fn log(args: std::fmt::Arguments<'_>) {
    if !enabled() {
        return;
    }
    let Some(path) = path() else { return };
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{args}");
    }
}

#[macro_export]
macro_rules! dlog {
    ($($arg:tt)*) => {
        $crate::log::log(format_args!($($arg)*))
    };
}
