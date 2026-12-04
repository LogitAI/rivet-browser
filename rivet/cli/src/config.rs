//! The saved setup: which browser Rivet opens and which of that browser's own profiles.
//!
//! The window and `rivet setup` both end here, so they cannot disagree. Profiles are the browser's
//! own and live in its user data folder, which only `rivet_core::paths` locates. A person brings
//! in an existing profile, which Rivet then opens as it is, or names a new one, which the browser
//! makes in its own folder the first time Rivet opens it. Nothing here copies, moves or writes
//! anything of a profile. From the browser's folder only the profile list is read.

use crate::detect::{Browser, Files};
use rivet_core::browser_profiles::{self, BrowserProfile};
use std::path::{Path, PathBuf};

/// The name offered for a new profile when the person types none.
pub const NEW_PROFILE_NAME: &str = "Rivet";
const LONGEST_NAME: usize = 40;
/// The setup file format. Version 1 named Rivet-only profiles, which Rivet no longer opens.
const FORMAT: u64 = 2;

/// Why an older setup is not opened: it named a profile Rivet made for itself.
pub const OLD_SETUP: &str =
    "Rivet now opens your browser's own profiles. Choose the profile Rivet opens.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Saved {
    pub browser: PathBuf,
    /// The profile's folder in the browser's user data folder, such as `Default` or `Profile 2`.
    pub profile: String,
    /// The name the person chose or the browser showed, which Rivet shows until the browser
    /// lists the profile under a name of its own.
    pub profile_name: String,
    /// Who keeps passwords and passkeys in the profile.
    pub credentials: rivet_core::CredentialProvider,
}

/// The setup file below `root`, the local application data folder.
pub fn setup_file(root: &Path) -> PathBuf {
    rivet_core::paths::Layout::under(root).setup_file()
}

/// The local application data folder, which tests replace to keep real settings untouched.
pub fn data_root() -> Result<PathBuf, String> {
    rivet_core::paths::data_home()
        .ok_or_else(|| "could not find the local application data folder.".to_owned())
}

pub fn to_json(saved: &Saved) -> String {
    serde_json::json!({
        "version": FORMAT,
        "browser": saved.browser.to_string_lossy(),
        "profile": saved.profile,
        "profile_name": saved.profile_name,
        "credentials": saved.credentials.as_str(),
    })
    .to_string()
}

pub fn from_json(text: &str) -> Result<Saved, String> {
    let value: serde_json::Value = serde_json::from_str(text).map_err(|error| error.to_string())?;
    if value["version"].as_u64().unwrap_or(1) < FORMAT {
        return Err(OLD_SETUP.to_owned());
    }
    let browser = value["browser"]
        .as_str()
        .filter(|path| !path.is_empty())
        .ok_or("the browser is missing")?;
    let profile = value["profile"]
        .as_str()
        .filter(|profile| browser_profiles::is_profile_directory(profile))
        .ok_or("the profile folder is missing")?;
    let profile_name = value["profile_name"]
        .as_str()
        .map(clean_name)
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| profile.to_owned());
    let credentials = rivet_core::credentials::from_setup(&value);
    Ok(Saved {
        browser: PathBuf::from(browser),
        profile: profile.to_owned(),
        profile_name,
        credentials,
    })
}

/// The saved setup, `None` when nothing was saved, and an error when the file cannot be read or
/// is a setup of Rivet-only profiles.
pub fn load(root: &Path) -> Result<Option<Saved>, String> {
    let path = setup_file(root);
    match std::fs::read_to_string(&path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("could not read {}: {error}", path.display())),
        Ok(text) => from_json(&text).map(Some).map_err(|error| {
            if error == OLD_SETUP {
                error
            } else {
                format!("{} is not a valid setup: {error}", path.display())
            }
        }),
    }
}

/// Saves the setup. The file gets its name only when it is complete.
pub fn save(root: &Path, saved: &Saved) -> Result<(), String> {
    let path = setup_file(root);
    let folder = path.parent().ok_or("the setup file has no folder")?;
    std::fs::create_dir_all(folder)
        .map_err(|error| format!("could not make {}: {error}", folder.display()))?;
    let temporary = folder.join("setup.json.tmp");
    std::fs::write(&temporary, to_json(saved))
        .map_err(|error| format!("could not write {}: {error}", temporary.display()))?;
    std::fs::rename(&temporary, &path)
        .map_err(|error| format!("could not save {}: {error}", path.display()))
}

/// A profile name as typed: trimmed, without control characters, at most 40 characters. It is a
/// name to show, never a folder name, so any other letter may stay.
pub fn clean_name(text: &str) -> String {
    let name: String = text
        .chars()
        .filter(|c| !c.is_control())
        .take(LONGEST_NAME)
        .collect();
    name.trim().to_owned()
}

/// The user data folder that holds `browser`'s own profiles, below `root`, the local application
/// data folder or a test run's own folder. `None` for a browser whose folder Rivet does not know.
pub fn user_data(root: &Path, browser: &Path) -> Option<PathBuf> {
    rivet_core::paths::browser_user_data_under(root, rivet_core::browser_key(browser)?)
}

/// The profiles `browser` lists in its own user data folder below `root`.
pub fn browser_profiles(root: &Path, browser: &Path) -> Vec<BrowserProfile> {
    user_data(root, browser).map_or_else(Vec::new, |folder| browser_profiles::list(&folder))
}

/// What a typed profile name comes to among the profiles a browser lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Choice {
    /// The browser's own profile in this folder, used as it is.
    Existing { directory: String, name: String },
    /// A new profile of the browser in this folder, which the browser makes.
    New { directory: String, name: String },
}

impl Choice {
    pub fn directory(&self) -> &str {
        match self {
            Self::Existing { directory, .. } | Self::New { directory, .. } => directory,
        }
    }
    pub fn name(&self) -> &str {
        match self {
            Self::Existing { name, .. } | Self::New { name, .. } => name,
        }
    }
}

/// The choice a typed name makes. A name or folder the browser lists brings that profile in; any
/// other name makes a new profile in `new_directory`, the folder the browser would give it.
pub fn choose_profile(profiles: &[BrowserProfile], typed: &str, new_directory: &str) -> Choice {
    let typed = clean_name(typed);
    let found = profiles.iter().find(|profile| {
        profile.name.eq_ignore_ascii_case(&typed) || profile.directory.eq_ignore_ascii_case(&typed)
    });
    match found {
        Some(profile) => Choice::Existing {
            directory: profile.directory.clone(),
            name: profile.name.clone(),
        },
        None => Choice::New {
            directory: new_directory.to_owned(),
            name: if typed.is_empty() {
                NEW_PROFILE_NAME.to_owned()
            } else {
                typed
            },
        },
    }
}

/// The choice a typed name makes for `browser`, whose profiles live below `root`.
pub fn choice_for(root: &Path, browser: &Path, typed: &str) -> Result<Choice, String> {
    let folder = user_data(root, browser).ok_or_else(|| {
        format!(
            "Rivet does not know where {} keeps its profiles, so it cannot open them.",
            browser.display()
        )
    })?;
    let profiles = browser_profiles::list(&folder);
    let new = browser_profiles::new_directory(&folder, &[]);
    Ok(choose_profile(&profiles, typed, &new))
}

/// What the choices in the window or on the command line come to when they are finished.
pub fn finish(root: &Path, browser: &Browser, typed: &str) -> Result<Saved, String> {
    if !browser.status.can_open() {
        return Err(browser.status.sentence(&browser.name));
    }
    let choice = choice_for(root, &browser.path, typed)?;
    Ok(Saved {
        browser: browser.path.clone(),
        profile: choice.directory().to_owned(),
        profile_name: choice.name().to_owned(),
        credentials: Default::default(),
    })
}

/// What a run does: open the saved setup, or ask first and say why.
#[derive(Debug, PartialEq, Eq)]
pub enum Start {
    Open(Saved),
    Setup { reason: Option<String> },
}

pub fn start(root: &Path, files: &dyn Files) -> Start {
    match load(root) {
        Ok(None) => Start::Setup { reason: None },
        Err(error) => Start::Setup {
            reason: Some(error),
        },
        Ok(Some(saved)) if !files.is_file(&saved.browser) => Start::Setup {
            reason: Some(format!(
                "The browser you chose is not at {} any more. Choose it again.",
                saved.browser.display()
            )),
        },
        Ok(Some(saved)) => Start::Open(saved),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::detect::fake::Memory;
    use crate::detect::Status;

    fn scratch(name: &str) -> rivet_core::paths::TestDir {
        rivet_core::paths::TestDir::new(&format!("rivet-setup-{name}"))
    }

    fn browser(status: Status) -> Browser {
        Browser {
            path: PathBuf::from("C:/B/chrome.exe"),
            name: "Chrome".into(),
            version: "1.2.3.4".into(),
            proof: PathBuf::new(),
            status,
        }
    }

    fn saved(profile: &str, name: &str) -> Saved {
        Saved {
            browser: PathBuf::from(r"C:\B\chrome.exe"),
            profile: profile.into(),
            profile_name: name.into(),
            credentials: Default::default(),
        }
    }

    /// A browser user data folder below `root` that lists `profiles`, as the browser writes it.
    pub(crate) fn fake_user_data(root: &Path, browser: &Path, profiles: &[(&str, &str)]) {
        let folder = user_data(root, browser).unwrap();
        std::fs::create_dir_all(&folder).unwrap();
        let cache: serde_json::Map<String, serde_json::Value> = profiles
            .iter()
            .map(|(directory, name)| ((*directory).to_owned(), serde_json::json!({ "name": name })))
            .collect();
        let state = serde_json::json!({
            "profile": { "info_cache": cache, "profiles_created": profiles.len() }
        });
        std::fs::write(
            folder.join(browser_profiles::LOCAL_STATE),
            state.to_string(),
        )
        .unwrap();
    }

    #[test]
    fn nfr8_the_chosen_provider_is_saved_with_the_setup() {
        let mut chosen = saved("Profile 2", "Work");
        chosen.credentials = rivet_core::CredentialProvider::System;
        assert_eq!(from_json(&to_json(&chosen)), Ok(chosen));
        let plain = from_json(
            r#"{"version":2,"browser":"C:\\B\\chrome.exe","profile":"Default","profile_name":"Me"}"#,
        )
        .unwrap();
        assert_eq!(plain.credentials, rivet_core::CredentialProvider::Browser);
    }

    #[test]
    fn fr1_a_saved_setup_comes_back_as_it_was_saved() {
        let root = scratch("roundtrip");
        assert_eq!(load(&root), Ok(None));
        let chosen = saved("Profile 3", "한국어 작업");
        save(&root, &chosen).unwrap();
        assert_eq!(load(&root), Ok(Some(chosen)));
        assert!(!setup_file(&root).with_extension("json.tmp").exists());
    }

    #[test]
    fn fr1_a_setup_of_rivet_only_profiles_asks_for_a_browser_profile_again() {
        let root = scratch("old");
        std::fs::create_dir_all(setup_file(&root).parent().unwrap()).unwrap();
        std::fs::write(
            setup_file(&root),
            r#"{"version":1,"browser":"C:\\B\\chrome.exe","profile":"Work"}"#,
        )
        .unwrap();
        assert_eq!(load(&root), Err(OLD_SETUP.to_owned()));
        let mut files = Memory::default();
        files.data(r"C:\B\chrome.exe");
        assert_eq!(
            start(&root, &files),
            Start::Setup {
                reason: Some(OLD_SETUP.to_owned())
            }
        );
    }

    #[test]
    fn fr1_an_unreadable_setup_file_is_reported_and_not_replaced_by_a_guess() {
        let root = scratch("broken");
        std::fs::create_dir_all(setup_file(&root).parent().unwrap()).unwrap();
        std::fs::write(setup_file(&root), "{ nope").unwrap();
        assert!(load(&root).unwrap_err().contains("setup.json"));
        let files = Memory::default();
        assert!(matches!(
            start(&root, &files),
            Start::Setup { reason: Some(_) }
        ));
        std::fs::write(
            setup_file(&root),
            r#"{"version":2,"browser":"C:\\B\\chrome.exe","profile":"..\\..\\Windows"}"#,
        )
        .unwrap();
        assert!(
            load(&root).unwrap_err().contains("profile folder"),
            "a profile is a folder name, never a path"
        );
    }

    #[test]
    fn fr1_profile_names_are_names_to_show() {
        assert_eq!(clean_name("  Work 2 "), "Work 2");
        assert_eq!(clean_name("작업"), "작업");
        assert_eq!(clean_name("a\u{7}b"), "ab");
        assert_eq!(clean_name(&"a".repeat(100)).chars().count(), 40);
    }

    #[test]
    // The paths here are Windows paths, which only Windows splits into folders.
    #[cfg(windows)]
    fn fr1_new_profile_lives_in_the_browsers_user_data() {
        let root = Path::new(r"C:\Data");
        let chrome = Path::new(r"C:\B\Chrome.exe");
        let folder = user_data(root, chrome).unwrap();
        assert_eq!(
            Some(folder.clone()),
            rivet_core::paths::browser_user_data_under(root, "chrome")
        );
        assert!(
            !folder.starts_with(rivet_core::paths::Layout::under(root).root()),
            "a profile is the browser's, not a Rivet file"
        );
        assert_eq!(user_data(root, Path::new(r"C:\O\other.exe")), None);
    }

    #[test]
    fn fr1_setup_can_use_an_existing_browser_profile() {
        let root = scratch("existing");
        let chrome = Path::new("C:/B/chrome.exe");
        assert!(browser_profiles(&root, chrome).is_empty());
        fake_user_data(&root, chrome, &[("Default", "Me"), ("Profile 1", "Work")]);
        let names: Vec<_> = browser_profiles(&root, chrome)
            .into_iter()
            .map(|profile| profile.name)
            .collect();
        assert_eq!(names, ["Me", "Work"]);
        assert_eq!(
            choice_for(&root, chrome, "work"),
            Ok(Choice::Existing {
                directory: "Profile 1".into(),
                name: "Work".into()
            }),
            "a listed name brings that profile in as it is"
        );
        assert_eq!(
            choice_for(&root, chrome, "Profile 1").unwrap().directory(),
            "Profile 1"
        );
        let finished = finish(&root, &browser(Status::Ready), "Me").unwrap();
        assert_eq!(
            (finished.profile.as_str(), finished.profile_name.as_str()),
            ("Default", "Me")
        );
        // Only the profile list was read: nothing was added to the browser's folder.
        let folder = user_data(&root, chrome).unwrap();
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
    }

    #[test]
    fn fr1_a_new_profile_is_made_by_the_browser_in_its_own_folder() {
        let root = scratch("new");
        let chrome = Path::new("C:/B/chrome.exe");
        assert_eq!(
            choice_for(&root, chrome, ""),
            Ok(Choice::New {
                directory: "Default".into(),
                name: NEW_PROFILE_NAME.into()
            }),
            "a browser with no profile gets its first one"
        );
        fake_user_data(&root, chrome, &[("Default", "Me")]);
        assert_eq!(
            choice_for(&root, chrome, "Lab"),
            Ok(Choice::New {
                directory: "Profile 1".into(),
                name: "Lab".into()
            })
        );
        assert!(
            !user_data(&root, chrome).unwrap().join("Profile 1").exists(),
            "Rivet makes no folder; the browser does when it opens the profile"
        );
        assert!(choice_for(&root, Path::new("C:/O/other.exe"), "Lab").is_err());
    }

    #[test]
    fn fr1_finishing_needs_a_browser_rivet_can_open() {
        let root = scratch("finish");
        let ready = finish(&root, &browser(Status::Ready), "").unwrap();
        assert_eq!(ready.profile, "Default");
        let refused = finish(
            &root,
            &browser(Status::NotYet("Rivet has not verified 9.0.0.0 yet.".into())),
            "Work",
        )
        .unwrap_err();
        assert!(refused.contains("9.0.0.0"));
    }

    #[test]
    fn fr1_later_runs_open_the_saved_browser_without_a_window() {
        let root = scratch("later");
        let mut files = Memory::default();
        files.data(r"C:\B\chrome.exe");
        assert_eq!(start(&root, &files), Start::Setup { reason: None });
        let chosen = saved("Profile 1", "Work");
        save(&root, &chosen).unwrap();
        assert_eq!(start(&root, &files), Start::Open(chosen.clone()));
        let nothing = Memory::default();
        let Start::Setup {
            reason: Some(reason),
        } = start(&root, &nothing)
        else {
            panic!("a missing browser must ask again")
        };
        assert!(reason.contains(r"C:\B\chrome.exe"));
    }
}
