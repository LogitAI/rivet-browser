//! The Appbar's new space button.
//!
//! The button opens the setup window a first run shows, from the installed `rivet-launcher.exe`
//! beside the runtime, and makes no space itself. The launcher leaves the chosen browser and
//! profile, in the setup file's own format, in a scratch file named by the request, and exits. A
//! worker thread waits for it, reads that file and hands its text to the window's own thread,
//! which makes the space and shows it. A setup window that is closed leaves no file, so no space
//! is made.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};
use windows_sys::Win32::Foundation::HWND;

/// One setup window at a time for this browser process.
static OPEN: AtomicBool = AtomicBool::new(false);
static SEQUENCE: AtomicU32 = AtomicU32::new(1);
/// Finished choices waiting for their window's thread: the window and the text the launcher left.
static FINISHED: Mutex<Vec<(isize, String)>> = Mutex::new(Vec::new());

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(Some(0)).collect()
}

/// The registered message that tells a window its new space setup finished.
pub(crate) fn message() -> u32 {
    static MESSAGE: OnceLock<u32> = OnceLock::new();
    *MESSAGE.get_or_init(|| unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::RegisterWindowMessageW(
            wide("Rivet.NewSpace").as_ptr(),
        )
    })
}

/// Brings the setup window that is open already to the front, as a second press of the button
/// asks. A test run keeps every window where it is.
unsafe fn raise_open_setup() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, SetForegroundWindow};
    if rivet_platform_windows::focus::keep_offscreen() {
        return;
    }
    let found = FindWindowW(wide("RivetSetup").as_ptr(), std::ptr::null());
    if !found.is_null() {
        SetForegroundWindow(found);
    }
}

/// Opens the setup window for a new space of `window`. Nothing is made until it finishes.
pub(crate) unsafe fn open_setup(window: HWND) {
    if OPEN.swap(true, Ordering::AcqRel) {
        raise_open_setup();
        return;
    }
    let refuse = |message: String| {
        crate::frame::log(&message);
        crate::trace::trace(&message);
        OPEN.store(false, Ordering::Release);
    };
    let Some(directory) = crate::frame::runtime_directory() else {
        return refuse("rivet: the runtime folder is unknown, so no setup opened".into());
    };
    let Some(layout) = rivet_core::paths::Layout::current() else {
        return refuse("rivet: the local application data folder is unknown".into());
    };
    let request = format!(
        "{}-{}",
        std::process::id(),
        SEQUENCE.fetch_add(1, Ordering::Relaxed)
    );
    let Some(file) = layout.new_space_choice(&request) else {
        return refuse(format!("rivet: {request} cannot name a new space request"));
    };
    let (launcher, arguments) = crate::spaces::new_space_launch(&directory, &request);
    if !launcher.is_file() {
        return refuse(format!(
            "rivet: the launcher {} is missing, so no setup opened",
            launcher.display()
        ));
    }
    let _ = std::fs::remove_file(&file);
    let window = window as isize;
    crate::trace::trace(&format!("space: new space setup {request} opened"));
    std::thread::spawn(move || {
        let status = std::process::Command::new(&launcher)
            .args(&arguments)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
        let left = std::fs::read_to_string(&file).ok();
        let _ = std::fs::remove_file(&file);
        match (status, left) {
            (Err(error), _) => {
                let message = format!("rivet: could not open the new space setup: {error}");
                crate::frame::log(&message);
                crate::trace::trace(&message);
            }
            (Ok(_), None) => {
                crate::trace::trace(&format!("space: new space setup {request} closed"));
            }
            (Ok(_), Some(text)) => {
                FINISHED
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .push((window, text));
                windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW(
                    window as HWND,
                    message(),
                    0,
                    0,
                );
            }
        }
        OPEN.store(false, Ordering::Release);
    });
}

/// The choice the setup left for `window`, taken once. Called on the window's own thread.
pub(crate) fn take(window: HWND) -> Option<String> {
    let mut finished = FINISHED
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let at = finished
        .iter()
        .position(|(owner, _)| *owner == window as isize)?;
    Some(finished.remove(at).1)
}
