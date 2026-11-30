//! A small notice in the notification area while Rivet prepares a browser build and has nothing
//! else on screen to say so.
//!
//! The notice is a balloon of a notification area icon, which Windows shows as a toast. Its icon
//! belongs to a message-only window that is never visible, so Rivet adds no window to the desktop.
//! Work that ends quickly shows nothing: the notice waits for [`DELAY`] first.

use crate::hold::{self, Version};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::Duration;

/// How long the work may take before the notice shows. Shorter work stays silent.
pub const DELAY: Duration = Duration::from_secs(1);

/// How often a shown notice looks after its window while the work goes on.
const TEND: Duration = Duration::from_millis(100);

/// The title of the notice.
pub const TITLE: &str = "Rivet Browser";

/// What the notice says while the build of `executable` is prepared.
pub fn text(executable: &str, version: Option<Version>) -> String {
    let name = hold::display_name(executable);
    match version {
        Some(version) => format!(
            "Preparing Rivet for {name} {}...",
            hold::format_version(version)
        ),
        None => format!("Preparing Rivet for {name}..."),
    }
}

/// Something on screen for as long as it lives. Dropping it takes it off the screen.
pub trait Surface {
    /// Called now and then while the work goes on.
    fn tend(&mut self) {}
}

/// A notice that shows once its delay has passed. Dropping it ends the wait, removes what was
/// shown and returns only when nothing is left on screen.
pub struct Pending {
    done: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Pending {
    /// A notice that never shows.
    pub fn none() -> Self {
        Self {
            done: None,
            thread: None,
        }
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        // Closing the channel wakes the thread, whether it still waits or already shows.
        self.done = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Calls `show` after `delay`, unless the returned value is dropped first. What `show` gives stays
/// until the returned value is dropped. `show` runs on a thread of its own and its surface never
/// leaves that thread.
pub fn after<S: Surface + 'static>(
    delay: Duration,
    show: impl FnOnce() -> Option<S> + Send + 'static,
) -> Pending {
    let (done, wait) = mpsc::channel::<()>();
    let thread = std::thread::Builder::new()
        .name("rivet-notice".into())
        .spawn(move || {
            if !matches!(wait.recv_timeout(delay), Err(RecvTimeoutError::Timeout)) {
                return;
            }
            let Some(mut shown) = show() else {
                return;
            };
            while matches!(wait.recv_timeout(TEND), Err(RecvTimeoutError::Timeout)) {
                shown.tend();
            }
        })
        .ok();
    Pending {
        done: Some(done),
        thread,
    }
}

/// Copies `text` into a fixed field of UTF-16 units, cut to fit and always ended with a zero.
pub fn fill(field: &mut [u16], text: &str) {
    let Some(room) = field.len().checked_sub(1) else {
        return;
    };
    let mut used = 0;
    for character in text.chars() {
        let mut units = [0u16; 2];
        let units = character.encode_utf16(&mut units);
        if used + units.len() > room {
            break;
        }
        field[used..used + units.len()].copy_from_slice(units);
        used += units.len();
    }
    field[used..].fill(0);
}

/// Shows `text` in the notification area once [`DELAY`] has passed, until the returned value is
/// dropped. A test run that keeps its windows off-screen shows nothing, because a toast cannot be
/// kept off the person's screen.
pub fn making(text: String) -> Pending {
    if crate::focus::keep_offscreen() {
        return Pending::none();
    }
    #[cfg(windows)]
    return after(DELAY, move || os::Balloon::show(&text));
    #[cfg(not(windows))]
    {
        let _ = text;
        Pending::none()
    }
}

#[cfg(windows)]
mod os {
    use super::{fill, Surface, TITLE};
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Shell::{
        Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_REALTIME, NIF_TIP, NIIF_NOSOUND, NIIF_USER,
        NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyIcon, DestroyWindow, DispatchMessageW, LoadIconW, LoadImageW,
        PeekMessageW, HICON, HWND_MESSAGE, IDI_APPLICATION, IMAGE_ICON, LR_DEFAULTSIZE,
        LR_LOADFROMFILE, MSG, PM_REMOVE,
    };

    /// The one icon this process puts in the notification area.
    const ICON_ID: u32 = 1;

    fn wide(value: &str) -> Vec<u16> {
        value.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// A notification area icon with its balloon, and the message-only window that owns it.
    pub struct Balloon {
        window: HWND,
        icon: HICON,
        /// Whether the icon was loaded from Rivet's file and is this value's to destroy.
        own_icon: bool,
    }

    impl Balloon {
        fn data(window: HWND) -> NOTIFYICONDATAW {
            let mut data: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
            data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
            data.hWnd = window;
            data.uID = ICON_ID;
            data
        }

        /// Rivet's icon from the file beside the running program, or the plain program icon of
        /// Windows when that file is not there, as in a build that was not installed.
        fn icon() -> (HICON, bool) {
            let file = std::env::current_exe()
                .ok()
                .map(|program| program.with_file_name("rivet.ico"));
            if let Some(file) = file {
                let file = wide(&file.to_string_lossy());
                let loaded = unsafe {
                    LoadImageW(
                        std::ptr::null_mut(),
                        file.as_ptr(),
                        IMAGE_ICON,
                        0,
                        0,
                        LR_LOADFROMFILE | LR_DEFAULTSIZE,
                    )
                };
                if !loaded.is_null() {
                    return (loaded, true);
                }
            }
            let plain = unsafe { LoadIconW(std::ptr::null_mut(), IDI_APPLICATION) };
            (plain, false)
        }

        pub fn show(text: &str) -> Option<Self> {
            unsafe {
                // A message-only window is never drawn, listed or given focus. The icon needs an
                // owner, and this is one that adds nothing to the desktop.
                let class = wide("Static");
                let window = CreateWindowExW(
                    0,
                    class.as_ptr(),
                    std::ptr::null(),
                    0,
                    0,
                    0,
                    0,
                    0,
                    HWND_MESSAGE,
                    std::ptr::null_mut(),
                    GetModuleHandleW(std::ptr::null()),
                    std::ptr::null(),
                );
                if window.is_null() {
                    return None;
                }
                let (icon, own_icon) = Self::icon();
                let mut data = Self::data(window);
                // Real time: a balloon that cannot show now is dropped, not shown late.
                data.uFlags = NIF_ICON | NIF_TIP | NIF_INFO | NIF_REALTIME;
                data.hIcon = icon;
                data.dwInfoFlags = NIIF_USER | NIIF_NOSOUND;
                fill(&mut data.szTip, text);
                fill(&mut data.szInfo, text);
                fill(&mut data.szInfoTitle, TITLE);
                let shown = Self {
                    window,
                    icon,
                    own_icon,
                };
                // Dropping `shown` on a failure removes the window and the icon handle.
                (Shell_NotifyIconW(NIM_ADD, &data) != 0).then_some(shown)
            }
        }
    }

    impl Surface for Balloon {
        fn tend(&mut self) {
            unsafe {
                let mut message: MSG = std::mem::zeroed();
                while PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                    DispatchMessageW(&message);
                }
            }
        }
    }

    impl Drop for Balloon {
        fn drop(&mut self) {
            unsafe {
                Shell_NotifyIconW(NIM_DELETE, &Self::data(self.window));
                DestroyWindow(self.window);
                if self.own_icon {
                    DestroyIcon(self.icon);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    /// Counts how often it was shown and removed.
    struct Counted(Arc<AtomicUsize>);

    impl Surface for Counted {}

    impl Drop for Counted {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    #[test]
    fn nfr6_the_notice_names_the_browser_and_the_build_being_prepared() {
        assert_eq!(
            text("chrome.exe", Some([158, 0, 8200, 12])),
            format!(
                "Preparing Rivet for {} 158.0.8200.12...",
                hold::display_name("chrome.exe")
            )
        );
        assert_eq!(
            text("msedge.exe", None),
            format!(
                "Preparing Rivet for {}...",
                hold::display_name("msedge.exe")
            )
        );
        // The house style has no em dash, and the dots are plain ones.
        let said = text("chrome.exe", Some([158, 0, 8200, 12]));
        assert!(said.is_ascii(), "{said}");
    }

    #[test]
    fn nfr6_work_that_ends_before_the_delay_shows_no_notice() {
        let shows = Arc::new(AtomicUsize::new(0));
        let removals = Arc::new(AtomicUsize::new(0));
        let (counted, removed) = (shows.clone(), removals.clone());
        let pending = after(Duration::from_secs(3600), move || {
            counted.fetch_add(1, Ordering::SeqCst);
            Some(Counted(removed))
        });
        // The work ends at once. Dropping returns without waiting for the delay.
        drop(pending);
        assert_eq!(shows.load(Ordering::SeqCst), 0);
        assert_eq!(removals.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn nfr6_work_that_outlasts_the_delay_shows_one_notice_and_removes_it_at_the_end() {
        let removals = Arc::new(AtomicUsize::new(0));
        let removed = removals.clone();
        let (shown, seen) = mpsc::channel();
        let pending = after(Duration::ZERO, move || {
            let _ = shown.send(());
            Some(Counted(removed))
        });
        // The work goes on until the notice is up, and for a while after.
        seen.recv_timeout(Duration::from_secs(30))
            .expect("the notice shows while the work goes on");
        assert_eq!(removals.load(Ordering::SeqCst), 0);
        drop(pending);
        // The drop returned, so the notice is gone, whether the work ended well or not.
        assert_eq!(removals.load(Ordering::SeqCst), 1);
        assert!(seen.try_recv().is_err(), "the notice shows only once");
    }

    #[test]
    fn nfr6_a_notice_that_cannot_show_leaves_the_work_alone() {
        let (tried, seen) = mpsc::channel();
        let pending = after(Duration::ZERO, move || {
            let _ = tried.send(());
            None::<Counted>
        });
        seen.recv_timeout(Duration::from_secs(30)).unwrap();
        drop(pending);
        drop(Pending::none());
    }

    #[test]
    fn nfr6_the_notice_text_is_cut_to_the_field_windows_gives_it() {
        let mut field = [0xFFFFu16; 8];
        fill(&mut field, "Rivet");
        assert_eq!(field, [82, 105, 118, 101, 116, 0, 0, 0]);
        // Too long: cut, with the last unit left for the ending zero.
        let mut field = [0xFFFFu16; 4];
        fill(&mut field, "Rivet");
        assert_eq!(field, [82, 105, 118, 0]);
        // A character of two units is kept whole or left out, never split.
        let mut field = [0xFFFFu16; 3];
        fill(&mut field, "R\u{1F600}");
        assert_eq!(field, [82, 0, 0]);
        let mut none: [u16; 0] = [];
        fill(&mut none, "Rivet");
    }
}
