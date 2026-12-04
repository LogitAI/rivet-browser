//! Finding the browsers a space can be based on, and showing a space of another one.
//!
//! Different browsers are different processes and a window cannot be moved between them, so a
//! space of another browser lives in its own window. Switching to it brings that window forward
//! when Rivet already runs that browser, and otherwise asks the `rivet` launcher to start it on its
//! own user data folder and the space's profile folder, with the Rivet runtime. When that browser
//! already runs outside Rivet, nothing is brought forward and nothing starts. The window switched
//! from stays open.

use crate::spaces::{BrowserKind, HandOver};
use std::path::PathBuf;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::System::Registry::{
    RegGetValueW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_NOEXPAND, RRF_RT_REG_SZ,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetWindow, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
    SetForegroundWindow, ShowWindow, GW_OWNER, SW_RESTORE,
};

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

/// The default value of an App Paths key, which is where an installer registers its browser.
/// Nothing is guessed when the key is absent or points at a missing file.
fn registered(root: HKEY, name: &str) -> Option<PathBuf> {
    let key = wide(&format!(
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\{name}"
    ));
    let flags = RRF_RT_REG_SZ | RRF_NOEXPAND;
    let mut bytes = 0u32;
    let status = unsafe {
        RegGetValueW(
            root,
            key.as_ptr(),
            std::ptr::null(),
            flags,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut bytes,
        )
    };
    if status != 0 || bytes < 2 {
        return None;
    }
    let mut value = vec![0u16; bytes as usize / 2 + 1];
    let status = unsafe {
        RegGetValueW(
            root,
            key.as_ptr(),
            std::ptr::null(),
            flags,
            std::ptr::null_mut(),
            value.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    if status != 0 {
        return None;
    }
    let length = value.iter().position(|unit| *unit == 0)?;
    let path = PathBuf::from(String::from_utf16_lossy(&value[..length]).trim_matches('"'));
    path.is_file().then_some(path)
}

/// Where the browser is installed: its App Paths registration, or else the folder its installer
/// uses below Program Files or the local application data folder, which are also where the setup
/// looks for browsers.
pub(crate) fn installed(browser: BrowserKind) -> Option<PathBuf> {
    [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER]
        .into_iter()
        .find_map(|root| registered(root, browser.executable()))
        .or_else(|| {
            ["ProgramFiles", "ProgramW6432", "ProgramFiles(x86)"]
                .into_iter()
                .filter_map(|variable| std::env::var_os(variable).map(PathBuf::from))
                .chain(rivet_core::paths::local_app_data())
                .map(|root| {
                    browser
                        .install_folder()
                        .iter()
                        .fold(root, |path, part| path.join(part))
                        .join(browser.executable())
                })
                .find(|path| path.is_file())
        })
        .map(|path| rivet_platform_windows::resolve_browser_executable(&path))
}

/// The browser this window belongs to.
pub(crate) fn current() -> Option<BrowserKind> {
    let program = std::env::current_exe().ok()?;
    BrowserKind::from_program(&program.to_string_lossy())
}

/// The user data folder that holds `browser`'s own profiles. For this window's own browser it is
/// the folder the session was started with. For another browser it comes from the `paths` module,
/// which in a test run places it below the run's own folder.
pub(crate) fn user_data(browser: BrowserKind) -> Option<PathBuf> {
    if current() == Some(browser) {
        if let Some(own) = rivet_core::paths::session_user_data_dir(
            std::env::args_os().map(|argument| argument.to_string_lossy().into_owned()),
        ) {
            return Some(own);
        }
    }
    rivet_core::paths::browser_user_data(browser.key())
}

/// The profiles `browser` lists in its own user data folder, read again at most every few seconds
/// because the appbar asks for their names whenever it draws.
pub(crate) fn profiles(browser: BrowserKind) -> Vec<rivet_core::browser_profiles::BrowserProfile> {
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::time::{Duration, Instant};
    type Seen = HashMap<&'static str, (Instant, Vec<rivet_core::browser_profiles::BrowserProfile>)>;
    thread_local! {
        static SEEN: RefCell<Seen> = RefCell::new(HashMap::new());
    }
    SEEN.with(|seen| {
        let mut seen = seen.borrow_mut();
        let fresh = seen
            .get(browser.key())
            .is_some_and(|(read, _)| read.elapsed() < Duration::from_secs(5));
        if !fresh {
            let listed = user_data(browser)
                .map(|folder| rivet_core::browser_profiles::list(&folder))
                .unwrap_or_default();
            seen.insert(browser.key(), (Instant::now(), listed));
        }
        seen.get(browser.key())
            .map(|(_, listed)| listed.clone())
            .unwrap_or_default()
    })
}

/// The name `browser` shows for the profile folder `directory`, or the folder name when the
/// browser does not list it yet.
pub(crate) fn profile_name(browser: BrowserKind, directory: &str) -> String {
    rivet_core::browser_profiles::shown_name(&profiles(browser), directory)
}

/// The browser windows of a process, topmost first.
fn windows_of(process: u32) -> Vec<crate::spaces::Candidate> {
    struct Search {
        process: u32,
        found: Vec<crate::spaces::Candidate>,
    }
    unsafe extern "system" fn visit(window: HWND, parameter: isize) -> i32 {
        let search = &mut *(parameter as *mut Search);
        let mut owner = 0u32;
        GetWindowThreadProcessId(window, &mut owner);
        if owner != search.process {
            return 1;
        }
        let mut class = [0u16; 64];
        let length = GetClassNameW(window, class.as_mut_ptr(), class.len() as i32);
        if length <= 0
            || String::from_utf16_lossy(&class[..length as usize]) != "Chrome_WidgetWin_1"
        {
            return 1;
        }
        search.found.push(crate::spaces::Candidate {
            window: window as isize,
            shown: IsWindowVisible(window) != 0 || IsIconic(window) != 0,
            owned: !GetWindow(window, GW_OWNER).is_null(),
        });
        1
    }
    let mut search = Search {
        process,
        found: Vec::new(),
    };
    unsafe { EnumWindows(Some(visit), &mut search as *mut Search as isize) };
    search.found
}

/// What a switch to a space of another browser found on that browser's user data folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Found {
    /// A Rivet window of that browser came to the front.
    Raised,
    /// No browser runs there, so a session can start.
    Nothing,
    /// The browser runs there outside Rivet. Rivet neither brings it forward nor starts anything,
    /// because a launch would be handed to that process, which Rivet did not start.
    Outside,
}

/// Brings a Rivet window of the browser that holds the user data folder `directory` to the front.
/// Chromium names the message-only window of its process singleton after the folder, so the folder
/// finds the process without reading anything of its command line or memory. A process without
/// the Rivet runtime's mark is the person's own browser and is left alone. Only the window found is
/// touched, and nothing is moved into another window. Under a test run the window is found but
/// never restored or brought forward, so it stays off-screen and the person's own window keeps the
/// keyboard.
pub(crate) fn raise_existing(directory: &std::path::Path) -> Found {
    use rivet_core::browser_profiles::Use;
    let process = match rivet_platform_windows::user_data_use(directory) {
        Use::Rivet(process) => process,
        Use::Free => return Found::Nothing,
        Use::Other => return Found::Outside,
    };
    let Some(window) = crate::spaces::pick_window(&windows_of(process)) else {
        return Found::Nothing;
    };
    if rivet_platform_windows::focus::keep_offscreen() {
        return Found::Raised;
    }
    let window = window as HWND;
    unsafe {
        if IsIconic(window) != 0 {
            ShowWindow(window, SW_RESTORE);
        }
        SetForegroundWindow(window);
    }
    Found::Raised
}

/// Starts the other browser's session through the launcher. The wait happens off the window's
/// thread, and the window it was started from stays open whatever the outcome.
pub(crate) fn start(hand_over: HandOver, url: String, directory: PathBuf) {
    use std::os::windows::process::CommandExt;
    use std::sync::atomic::{AtomicBool, Ordering};
    // One start at a time, so a double click starts one session.
    static BUSY: AtomicBool = AtomicBool::new(false);
    if BUSY.swap(true, Ordering::AcqRel) {
        return;
    }
    std::thread::spawn(move || {
        let outcome = (|| {
            let program = installed(hand_over.browser)
                .ok_or_else(|| format!("{} is not installed", hand_over.browser.label()))?;
            let launcher = directory.join("rivet.exe");
            if !launcher.is_file() {
                return Err(format!("the launcher {} is missing", launcher.display()));
            }
            let runtime = directory.join("rivet_runtime_windows.dll");
            let arguments = crate::spaces::start_arguments(
                &hand_over,
                &program,
                runtime.is_file().then_some(runtime.as_path()),
                &url,
            );
            // The launcher's error goes to a file, not a pipe: the browser it starts inherits the
            // launcher's handles, and a pipe would stay open until that browser exits.
            let scratch = rivet_core::paths::Layout::current()
                .ok_or("the local application data folder is unknown")?
                .scratch();
            std::fs::create_dir_all(&scratch)
                .map_err(|error| format!("could not make {}: {error}", scratch.display()))?;
            let report = scratch.join(format!("handover-{}.txt", std::process::id()));
            let file = std::fs::File::create(&report)
                .map_err(|error| format!("could not make {}: {error}", report.display()))?;
            let status = std::process::Command::new(&launcher)
                .args(arguments)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(file)
                .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
                .status()
                .map_err(|error| format!("could not run the launcher: {error}"))?;
            let stderr = std::fs::read_to_string(&report).unwrap_or_default();
            let _ = std::fs::remove_file(&report);
            if crate::spaces::handover_started(status.success(), &stderr) {
                Ok(())
            } else {
                Err(stderr)
            }
        })();
        if let Err(error) = outcome {
            let message = format!(
                "rivet: could not hand over to {}: {error}",
                hand_over.browser.label()
            );
            crate::frame::log(&message);
            crate::trace::trace(&message);
        }
        BUSY.store(false, Ordering::Release);
    });
}
