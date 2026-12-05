//! The profiles a Chromium browser keeps in its own user data folder.
//!
//! Rivet opens the browser's own profiles. It reads their list from the browser's `Local State`
//! file at the top of the user data folder, and takes only each profile's folder name and the name
//! the browser shows for it. Rivet never writes into the user data folder. A new profile is made by
//! the browser itself, the first time Rivet starts it with `--profile-directory` naming a folder
//! that does not exist yet, so the browser lists it like any profile it made.
//!
//! Whether the browser already runs on a user data folder comes from Chromium's process singleton
//! as the public Chromium source describes it. The browser process keeps the folder's `lockfile`
//! open without letting anyone else write it, and makes a message-only window of class
//! `Chrome_MessageWindow` titled with the folder. A second launch on that folder is handed to the
//! process that holds it, so Rivet must know who holds it before it starts anything.

use std::path::Path;

use serde_json::Value;

/// The file at the top of a user data folder that lists its profiles.
pub const LOCAL_STATE: &str = "Local State";
/// The file the running browser of a user data folder keeps open.
pub const LOCK_FILE: &str = "lockfile";
/// The class of the message-only window that names the user data folder of a running browser.
pub const MESSAGE_WINDOW_CLASS: &str = "Chrome_MessageWindow";
/// The folder of the first profile of a user data folder.
pub const FIRST_PROFILE: &str = "Default";
/// Chromium names every later profile folder `Profile <n>`.
const PROFILE_PREFIX: &str = "Profile ";
/// The longest profile folder name Rivet accepts.
const LONGEST_DIRECTORY: usize = 64;

/// One profile of a browser, as its `Local State` lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrowserProfile {
    /// The profile's folder inside the user data folder, such as `Default` or `Profile 2`. This is
    /// what `--profile-directory` takes and what a space keeps.
    pub directory: String,
    /// The name the browser shows for the profile.
    pub name: String,
}

/// Whether `name` can be a profile folder that Rivet passes to the browser: one plain folder name,
/// never a path. Letters, digits, spaces, `-` and `_` only.
pub fn is_profile_directory(name: &str) -> bool {
    !name.is_empty()
        && name.chars().count() <= LONGEST_DIRECTORY
        && name.trim() == name
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_'))
}

fn local_state(user_data: &Path) -> Option<Value> {
    let text = std::fs::read_to_string(user_data.join(LOCAL_STATE)).ok()?;
    serde_json::from_str(&text).ok()
}

/// The profiles the `Local State` value lists, `Default` first and then by number.
pub fn profiles_in(state: &Value) -> Vec<BrowserProfile> {
    let Some(cache) = state["profile"]["info_cache"].as_object() else {
        return Vec::new();
    };
    let mut list: Vec<BrowserProfile> = cache
        .iter()
        .filter(|(directory, _)| is_profile_directory(directory))
        .map(|(directory, info)| BrowserProfile {
            directory: directory.clone(),
            name: info["name"]
                .as_str()
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .unwrap_or(directory.as_str())
                .to_owned(),
        })
        .collect();
    list.sort_by_key(|profile| order(&profile.directory));
    list
}

fn order(directory: &str) -> (u8, u64, String) {
    if directory == FIRST_PROFILE {
        return (0, 0, String::new());
    }
    match directory
        .strip_prefix(PROFILE_PREFIX)
        .and_then(|number| number.parse::<u64>().ok())
    {
        Some(number) => (1, number, String::new()),
        None => (2, 0, directory.to_lowercase()),
    }
}

/// The profiles of the browser whose user data folder is `user_data`. Empty when the browser has
/// not made the folder yet or its list cannot be read.
pub fn list(user_data: &Path) -> Vec<BrowserProfile> {
    local_state(user_data).map_or_else(Vec::new, |state| profiles_in(&state))
}

/// The profile the browser opened last, which the setup offers first.
pub fn last_used(user_data: &Path) -> Option<String> {
    local_state(user_data)?["profile"]["last_used"]
        .as_str()
        .filter(|directory| is_profile_directory(directory))
        .map(str::to_owned)
}

/// The name the browser shows for the profile in `directory`, or the folder name itself when the
/// browser does not list it yet, as for a profile Rivet asked for and the browser has not made.
pub fn shown_name(profiles: &[BrowserProfile], directory: &str) -> String {
    profiles
        .iter()
        .find(|profile| profile.directory.eq_ignore_ascii_case(directory))
        .map_or_else(|| directory.to_owned(), |profile| profile.name.clone())
}

/// The folder a new profile of this user data folder gets, chosen the way Chromium chooses it: the
/// first profile is `Default`, and every later one is `Profile <n>` from the count of profiles the
/// browser made so far. A folder the browser lists, a folder that exists, and a folder in
/// `reserved` (one a space asked for and the browser has not made yet) are skipped.
pub fn new_directory(user_data: &Path, reserved: &[String]) -> String {
    let state = local_state(user_data);
    let known = state.as_ref().map(profiles_in).unwrap_or_default();
    let created = state
        .as_ref()
        .and_then(|state| state["profile"]["profiles_created"].as_u64());
    new_directory_from(&known, created, |name| {
        reserved
            .iter()
            .any(|taken| taken.eq_ignore_ascii_case(name))
            || user_data.join(name).exists()
    })
}

/// As `new_directory`, with the listed profiles, the browser's count of made profiles and a test
/// for a folder that is taken otherwise given.
pub fn new_directory_from(
    known: &[BrowserProfile],
    created: Option<u64>,
    taken_otherwise: impl Fn(&str) -> bool,
) -> String {
    let taken = |name: &str| {
        known
            .iter()
            .any(|profile| profile.directory.eq_ignore_ascii_case(name))
            || taken_otherwise(name)
    };
    if known.is_empty() && !taken(FIRST_PROFILE) {
        return FIRST_PROFILE.to_owned();
    }
    let mut number = created.unwrap_or(1).max(1);
    loop {
        let name = format!("{PROFILE_PREFIX}{number}");
        if !taken(&name) {
            return name;
        }
        number += 1;
    }
}

/// Whether a running browser holds the user data folder's lock file. The file is opened for
/// reading without letting anyone write it, which fails while the browser has it open for writing.
/// Nothing is read or written. Any failure other than a missing file counts as held, so a doubt
/// never lets Rivet start a launch that the person's browser would take.
pub fn lock_held(user_data: &Path) -> bool {
    let path = user_data.join(LOCK_FILE);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_READ: u32 = 0x1;
        const FILE_SHARE_DELETE: u32 = 0x4;
        match std::fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE)
            .open(&path)
        {
            Ok(_) => false,
            Err(error) => error.kind() != std::io::ErrorKind::NotFound,
        }
    }
    #[cfg(not(windows))]
    {
        path.exists()
    }
}

/// Who uses a browser's user data folder now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Use {
    /// No browser runs on it. A launch starts a browser process of its own.
    Free,
    /// A browser process that Rivet started and entered holds it. A launch is handed to it.
    Rivet(u32),
    /// A browser that Rivet did not start holds it. Rivet starts nothing and enters nothing.
    Other,
}

/// Who uses a user data folder, from whether its lock is held, the process its message window
/// belongs to, and a test for a process that carries Rivet's runtime mark.
pub fn user_data_use(lock_held: bool, holder: Option<u32>, is_rivet: impl Fn(u32) -> bool) -> Use {
    match holder {
        Some(process) if is_rivet(process) => Use::Rivet(process),
        Some(_) => Use::Other,
        None if lock_held => Use::Other,
        None => Use::Free,
    }
}

/// What a person is told when `browser` runs outside Rivet on the user data folder Rivet needs.
pub fn close_first(browser: &str) -> String {
    format!(
        "{browser} is already open outside Rivet. Rivet uses {browser}'s own profiles and only \
         opens a browser it starts itself, so close every {browser} window and try again."
    )
}

/// The name of the kernel object the Rivet runtime makes in a browser process it attached to.
/// The object goes with the process, so a process id used again by another program never has it.
pub fn runtime_mark(process: u32) -> String {
    format!(r"Local\Rivet.Runtime.{process}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::TestDir;

    const STATE: &str = r#"{
        "os_crypt": {"encrypted_key": "not for Rivet"},
        "profile": {
            "last_used": "Profile 3",
            "profiles_created": 4,
            "info_cache": {
                "Profile 3": {"name": "Work", "gaia_id": "123", "user_name": "me@example.test"},
                "Default": {"name": "Person 1"},
                "Profile 10": {"name": ""},
                "..\\Windows": {"name": "Escape"}
            }
        }
    }"#;

    fn user_data(name: &str) -> TestDir {
        let folder = TestDir::new(name);
        std::fs::write(folder.join(LOCAL_STATE), STATE).unwrap();
        folder
    }

    #[test]
    fn fr1_setup_can_use_an_existing_browser_profile() {
        let folder = user_data("fr1-existing-profiles");
        let profiles = list(&folder);
        assert_eq!(
            profiles,
            [
                BrowserProfile {
                    directory: "Default".into(),
                    name: "Person 1".into()
                },
                BrowserProfile {
                    directory: "Profile 3".into(),
                    name: "Work".into()
                },
                BrowserProfile {
                    directory: "Profile 10".into(),
                    name: "Profile 10".into()
                },
            ],
            "only folder names and shown names, and never a path"
        );
        assert_eq!(last_used(&folder).as_deref(), Some("Profile 3"));
        assert_eq!(shown_name(&profiles, "profile 3"), "Work");
        assert_eq!(shown_name(&profiles, "Profile 7"), "Profile 7");
        assert!(list(&folder.join("missing")).is_empty());
    }

    #[test]
    fn fr1_a_new_profile_gets_the_next_free_profile_folder() {
        let folder = user_data("fr1-new-profile");
        assert_eq!(new_directory(&folder, &[]), "Profile 4");
        std::fs::create_dir_all(folder.join("Profile 4")).unwrap();
        assert_eq!(
            new_directory(&folder, &["profile 5".to_owned()]),
            "Profile 6"
        );

        let empty = TestDir::new("fr1-new-profile-empty");
        assert_eq!(new_directory(&empty, &[]), "Default", "the first profile");
        assert_eq!(
            new_directory(&empty, &["Default".to_owned()]),
            "Profile 1",
            "a space already asked for the first one"
        );
        assert!(is_profile_directory("Profile 4"));
        let long = "a".repeat(65);
        for bad in ["", " Default", "..", r"..\x", "a/b", "C:", long.as_str()] {
            assert!(!is_profile_directory(bad), "{bad:?}");
        }
    }

    #[test]
    fn fr1_nothing_is_written_into_the_browsers_user_data() {
        let folder = user_data("fr1-read-only");
        std::fs::write(folder.join(LOCK_FILE), "").unwrap();
        let before: Vec<_> = std::fs::read_dir(&folder)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name())
            .collect();
        let _ = list(&folder);
        let _ = last_used(&folder);
        let _ = new_directory(&folder, &[]);
        let _ = lock_held(&folder);
        let after: Vec<_> = std::fs::read_dir(&folder)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name())
            .collect();
        assert_eq!(before, after);
        assert_eq!(
            std::fs::read_to_string(folder.join(LOCAL_STATE)).unwrap(),
            STATE
        );
    }

    #[test]
    fn fr1_running_browser_on_the_same_user_data_is_not_entered() {
        let rivet = |process: u32| process == 7;
        assert_eq!(user_data_use(false, None, rivet), Use::Free);
        assert_eq!(user_data_use(true, None, rivet), Use::Other);
        assert_eq!(user_data_use(true, Some(9), rivet), Use::Other);
        assert_eq!(user_data_use(false, Some(9), rivet), Use::Other);
        assert_eq!(user_data_use(true, Some(7), rivet), Use::Rivet(7));
        let told = close_first("Chrome");
        assert!(told.contains("close every Chrome window"), "{told}");
        assert_ne!(runtime_mark(7), runtime_mark(8));
    }

    #[cfg(windows)]
    #[test]
    fn fr1_a_browser_holding_the_lock_file_counts_as_running() {
        use std::os::windows::fs::OpenOptionsExt;
        let folder = TestDir::new("fr1-lock");
        assert!(!lock_held(&folder), "no browser ran here");
        // The browser keeps the file open for writing and lets others only read it.
        let held = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(0x1)
            .open(folder.join(LOCK_FILE))
            .unwrap();
        assert!(lock_held(&folder));
        drop(held);
        assert!(
            !lock_held(&folder),
            "a lock file nobody holds is left from a browser that is gone"
        );
    }
}
