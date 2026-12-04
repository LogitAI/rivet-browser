//! Finding the browsers a space can be based on, and showing a space of another window.
//!
//! Different browsers are different processes and a window cannot be moved between them, and in
//! Chromium a profile belongs to a window, so a space of another browser or of another profile
//! lives in its own window. Switching to it brings the Rivet window of that profile forward when
//! there is one, and otherwise asks the `rivet` launcher to start the browser on its user data
//! folder and the space's profile folder, with the Rivet runtime. When the browser already runs
//! there in Rivet, the browser hands that start to the running process as a new window of the
//! profile. When it runs there outside Rivet, nothing is brought forward and nothing starts. The
//! window switched from stays open.

use crate::spaces::{BrowserKind, HandOver};
use std::path::PathBuf;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::System::Registry::{
    RegGetValueW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_NOEXPAND, RRF_RT_REG_SZ,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetPropW, GetWindow, GetWindowThreadProcessId, IsIconic,
    IsWindowVisible, RemovePropW, SetForegroundWindow, SetPropW, ShowWindow, GW_OWNER, SW_RESTORE,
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

/// The profile folder each Rivet window of this process shows, as read from the window.
static WINDOW_PROFILES: std::sync::Mutex<Vec<(isize, String)>> = std::sync::Mutex::new(Vec::new());

fn window_profiles() -> std::sync::MutexGuard<'static, Vec<(isize, String)>> {
    WINDOW_PROFILES
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The profile folder this browser process was started on, from its `--profile-directory`.
fn process_profile() -> Option<String> {
    rivet_core::paths::session_profile_directory(
        std::env::args_os().map(|argument| argument.to_string_lossy().into_owned()),
    )
    .filter(|profile| rivet_core::browser_profiles::is_profile_directory(profile))
}

/// Notes which profile folder `window` shows, from the taskbar app id Chromium gave it, and marks
/// the window with it so the runtime in any browser process can find the window of a profile.
/// Rivet gives its windows its own app id, so this runs as the window attaches and whenever the
/// browser writes its own id again, before Rivet's replaces it. A window whose id says nothing of
/// a profile keeps what was noted before.
pub(crate) unsafe fn note_window_profile(window: HWND) {
    let Some(profile) = read_window_profile(window) else {
        return;
    };
    let mut noted = window_profiles();
    if let Some(at) = noted
        .iter()
        .position(|(known, _)| *known == window as isize)
    {
        if crate::spaces::same_profile(&noted[at].1, &profile) {
            return;
        }
        let (_, old) = noted.remove(at);
        RemovePropW(window, wide(&crate::spaces::profile_mark(&old)).as_ptr());
    }
    SetPropW(
        window,
        wide(&crate::spaces::profile_mark(&profile)).as_ptr(),
        1usize as _,
    );
    crate::trace::trace(&format!(
        "space: window {:#x} shows profile {profile}",
        window as usize
    ));
    noted.push((window as isize, profile));
}

/// The profile folder Chromium's own taskbar id of `window` names, read now. `None` when the
/// browser has not given the window its id yet or Rivet already replaced it.
pub(crate) unsafe fn read_window_profile(window: HWND) -> Option<String> {
    let browser = current()?;
    let app_id = crate::taskbar::current_id(window as isize)
        .filter(|id| !id.is_empty() && id != crate::taskbar::APP_ID)?;
    let folder = user_data(browser)?;
    let candidates: Vec<String> = profiles(browser)
        .into_iter()
        .map(|profile| profile.directory)
        .chain(process_profile())
        .collect();
    crate::spaces::profile_from_app_id(&app_id, &folder, &candidates)
}

/// Removes the profile mark before the window is destroyed, as Windows asks of every property a
/// window was given.
pub(crate) unsafe fn forget_window_profile(window: HWND) {
    let mut noted = window_profiles();
    if let Some(at) = noted
        .iter()
        .position(|(known, _)| *known == window as isize)
    {
        let (_, old) = noted.remove(at);
        RemovePropW(window, wide(&crate::spaces::profile_mark(&old)).as_ptr());
    }
}

/// The profile folder read from `window` itself, if any.
pub(crate) fn noted_profile(window: HWND) -> Option<String> {
    window_profiles()
        .iter()
        .find(|(known, _)| *known == window as isize)
        .map(|(_, profile)| profile.clone())
}

/// The profile folder `window` shows: the one read from the window, or else the one its browser
/// process was started on. `None` when neither says.
pub(crate) fn window_profile(window: HWND) -> Option<String> {
    noted_profile(window).or_else(process_profile)
}

/// What `window` runs in, for a switch that starts from it. `shown` is the profile of the space
/// the window shows, which stands in when nothing says which profile the window has. `None` in a
/// window of a browser no space can be based on.
pub(crate) fn window_place(window: HWND, shown: &str) -> Option<crate::spaces::WindowProfile> {
    Some(crate::spaces::WindowProfile {
        browser: current()?,
        profile: window_profile(window).unwrap_or_else(|| shown.to_owned()),
        user_data_dir: rivet_core::paths::session_user_data_dir(
            std::env::args_os().map(|argument| argument.to_string_lossy().into_owned()),
        ),
    })
}

/// The browser windows of a process, topmost first. `profile` picks out the Rivet windows that
/// show that profile folder.
fn windows_of(process: u32, profile: &str) -> Vec<crate::spaces::Candidate> {
    struct Search {
        process: u32,
        mark: Vec<u16>,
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
            profile: !GetPropW(window, search.mark.as_ptr()).is_null(),
        });
        1
    }
    let mut search = Search {
        process,
        mark: wide(&crate::spaces::profile_mark(profile)),
        found: Vec::new(),
    };
    unsafe { EnumWindows(Some(visit), &mut search as *mut Search as isize) };
    search.found
}

/// What a switch to a space of another window found on the space's user data folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Found {
    /// The Rivet window of the space's profile came to the front.
    Raised,
    /// No browser runs there, so a session can start.
    Nothing,
    /// A browser Rivet started runs there, the process given, with no Rivet window of the space's
    /// profile. A session start is handed to that process as a new window of the profile.
    Running(u32),
    /// The browser runs there outside Rivet. Rivet neither brings it forward nor starts anything,
    /// because a launch would be handed to that process, which Rivet did not start.
    Outside,
}

/// Brings the Rivet window of `profile` in the browser that holds the user data folder `directory`
/// to the front. Chromium names the message-only window of its process singleton after the folder,
/// so the folder finds the process without reading anything of its command line or memory. A
/// process without the Rivet runtime's mark is the person's own browser and is left alone. One
/// process runs the windows of all the profiles of its folder, and every Rivet window carries the
/// mark of the profile it shows, so only a window of that profile is brought forward. Only the
/// window found is touched, and nothing is moved into another window. Under a test run the window
/// is found but never restored or brought forward, so it stays off-screen and the person's own
/// window keeps the keyboard.
pub(crate) fn raise_existing(directory: &std::path::Path, profile: &str) -> Found {
    use rivet_core::browser_profiles::Use;
    let process = match rivet_platform_windows::user_data_use(directory) {
        Use::Rivet(process) => process,
        Use::Free => return Found::Nothing,
        Use::Other => return Found::Outside,
    };
    let Some(window) = crate::spaces::pick_window(&windows_of(process, profile)) else {
        return Found::Running(process);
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

/// Starts the session of the space's window through the launcher. The wait happens off the
/// window's thread, and the window it was started from stays open whatever the outcome. `program`
/// is the browser program to name when the start is handed to a process that runs already, which
/// is the program that process runs; the launcher finds the new window among that program's
/// windows. Otherwise the installed browser is started.
pub(crate) fn start(
    hand_over: HandOver,
    url: String,
    directory: PathBuf,
    program: Option<PathBuf>,
) {
    use std::os::windows::process::CommandExt;
    use std::sync::atomic::{AtomicBool, Ordering};
    // One start at a time, so a double click starts one session.
    static BUSY: AtomicBool = AtomicBool::new(false);
    if BUSY.swap(true, Ordering::AcqRel) {
        return;
    }
    std::thread::spawn(move || {
        let outcome = (|| {
            let program = program
                .or_else(|| installed(hand_over.browser))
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
