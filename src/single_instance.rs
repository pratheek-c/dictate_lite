//! Single-instance guard so relaunching Dictate Lite from the Start Menu or
//! desktop shortcut wakes and focuses the existing window instead of spawning
//! a duplicate process that fights over Ctrl+Space.

#[cfg(windows)]
mod imp {
    use windows::core::w;
    use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, HANDLE};
    use windows::Win32::System::Threading::{
        CreateEventW, SetEvent, WaitForSingleObject, INFINITE,
    };

    struct SendHandle(usize);

    impl SendHandle {
        fn raw(&self) -> HANDLE {
            HANDLE(self.0 as *mut core::ffi::c_void)
        }
    }

    pub enum Instance {
        /// This is the primary instance; call `watch_for_wake` to listen for
        /// relaunch signals from secondary invocations.
        Primary(usize),
        /// Another instance is already running and has been signaled to show its window.
        AlreadyRunning,
    }

    pub fn acquire() -> Instance {
        // SAFETY: Win32 CreateEventW with a valid static UTF-16 name and null security descriptor.
        let Ok(handle) =
            (unsafe { CreateEventW(None, false, false, w!("Local\\DictateLiteWakeWindow")) })
        else {
            return Instance::Primary(0);
        };
        let exists = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
        if exists {
            let _ = unsafe { SetEvent(handle) };
            return Instance::AlreadyRunning;
        }
        Instance::Primary(handle.0 as usize)
    }

    pub fn watch_for_wake(raw_handle: usize, on_wake: impl Fn() + Send + 'static) {
        if raw_handle == 0 {
            return;
        }
        let handle = SendHandle(raw_handle);
        let _ = std::thread::Builder::new()
            .name("dictate-wake".into())
            .spawn(move || loop {
                // SAFETY: `handle` is a valid event handle kept open for the lifetime of the process.
                let wait = unsafe { WaitForSingleObject(handle.raw(), INFINITE) };
                if wait.0 == 0 {
                    on_wake();
                } else {
                    break;
                }
            });
    }
}

#[cfg(not(windows))]
mod imp {
    pub enum Instance {
        Primary(usize),
        AlreadyRunning,
    }

    pub fn acquire() -> Instance {
        Instance::Primary(0)
    }

    pub fn watch_for_wake(_raw_handle: usize, _on_wake: impl Fn() + Send + 'static) {}
}

pub use imp::{acquire, watch_for_wake, Instance};
