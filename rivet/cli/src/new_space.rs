//! A new space chosen in the setup window.
//!
//! The Appbar's new space button starts the launcher with `--new-space <request>`, which shows the
//! same setup window as the first run. Finishing it leaves the chosen browser and profile, in the
//! setup file's own format, in a scratch file named by the request. The browser window that asked
//! reads that file when the launcher exits and only then makes the space. Closing the window
//! leaves no file, so no space is made. The first setup's browser and profile stay as they were.

use crate::config::{self, Saved};
use std::path::{Path, PathBuf};

/// The launcher and `rivet setup` option that opens the setup for a new space.
pub const OPTION: &str = "--new-space";

/// The request `--new-space <request>` names, or `None` when the arguments do not ask for a new
/// space.
pub fn from_arguments(arguments: &[String]) -> Option<Result<String, String>> {
    let at = arguments.iter().position(|argument| argument == OPTION)?;
    Some(match arguments.get(at + 1) {
        // Only the name is checked here; no folder is read.
        Some(request) => choice_file(Path::new(""), request).map(|_| request.clone()),
        None => Err(format!("{OPTION} needs the request it answers")),
    })
}

/// The file the choice for `request` goes to, below `root`, the local application data folder.
pub fn choice_file(root: &Path, request: &str) -> Result<PathBuf, String> {
    rivet_core::paths::Layout::under(root)
        .new_space_choice(request)
        .ok_or_else(|| format!("{request:?} does not name a new space request"))
}

/// Leaves the finished choice for the window that asked. The file gets its name only when it is
/// complete, so the window never reads half a choice.
pub fn save(root: &Path, request: &str, saved: &Saved) -> Result<PathBuf, String> {
    let path = choice_file(root, request)?;
    let folder = path.parent().ok_or("the new space choice has no folder")?;
    std::fs::create_dir_all(folder)
        .map_err(|error| format!("could not make {}: {error}", folder.display()))?;
    let temporary = path.with_extension("json.tmp");
    std::fs::write(&temporary, config::to_json(saved))
        .map_err(|error| format!("could not write {}: {error}", temporary.display()))?;
    std::fs::rename(&temporary, &path)
        .map_err(|error| format!("could not save {}: {error}", path.display()))?;
    Ok(path)
}

/// What Finish does in the setup for a new space. `check` refuses a browser that already runs
/// outside Rivet on its own profiles, as the first setup does, and then nothing is left for the
/// window that asked. Who keeps passwords and passkeys is one choice for every Rivet profile, kept
/// in the setup file, so only that key changes there, and only when the person changed it. The
/// first setup's browser and profile are never replaced.
pub fn finish(
    root: &Path,
    request: &str,
    saved: &Saved,
    check: impl FnOnce(&Saved) -> Result<(), String>,
) -> Result<PathBuf, String> {
    choice_file(root, request)?;
    check(saved)?;
    let setup = config::setup_file(root);
    if rivet_core::credentials::load_from_setup(&setup) != saved.credentials {
        rivet_core::credentials::save_to_setup(&setup, saved.credentials)?;
    }
    save(root, request, saved)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(words: &[&str]) -> Vec<String> {
        words.iter().map(|word| (*word).to_owned()).collect()
    }

    fn chosen(browser: &str, profile: &str, name: &str) -> Saved {
        Saved {
            browser: PathBuf::from(browser),
            profile: profile.into(),
            profile_name: name.into(),
            credentials: Default::default(),
        }
    }

    #[test]
    fn fr3_new_space_button_opens_the_first_setup_window() {
        assert_eq!(
            from_arguments(&words(&["--new-space", "4242-1"])),
            Some(Ok("4242-1".to_owned()))
        );
        assert_eq!(
            from_arguments(&words(&[])),
            None,
            "a plain run is the first setup"
        );
        assert_eq!(
            from_arguments(&words(&["--open-link", "https://a.test/"])),
            None
        );
        assert!(from_arguments(&words(&["--new-space"])).unwrap().is_err());
        assert!(from_arguments(&words(&["--new-space", "..\\x"]))
            .unwrap()
            .is_err());
    }

    #[test]
    fn fr3_finished_new_space_setup_adds_the_chosen_browser_and_profile() {
        let root = rivet_core::paths::TestDir::new("rivet-new-space-finish");
        let first = chosen(r"C:\B\chrome.exe", "Default", "Me");
        config::save(&root, &first).unwrap();
        let space = chosen(r"C:\E\msedge.exe", "Profile 2", "Lab");
        let path = finish(&root, "7-1", &space, |_| Ok(())).unwrap();
        assert_eq!(path, choice_file(&root, "7-1").unwrap());
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(
            config::from_json(&text),
            Ok(Some(space)),
            "the choice is in the setup file's own format"
        );
        assert_eq!(
            config::load(&root),
            Ok(Some(first)),
            "the first setup's choice stays"
        );
        assert!(!path.with_extension("json.tmp").exists());
    }

    #[test]
    fn fr3_new_space_setup_changes_only_the_shared_password_choice_of_the_first_setup() {
        let root = rivet_core::paths::TestDir::new("rivet-new-space-credentials");
        let first = chosen(r"C:\B\chrome.exe", "Default", "Me");
        config::save(&root, &first).unwrap();
        let mut space = chosen(r"C:\B\chrome.exe", "Profile 1", "Work");
        space.credentials = rivet_core::CredentialProvider::System;
        finish(&root, "7-2", &space, |_| Ok(())).unwrap();
        let after = config::load(&root).unwrap().unwrap();
        assert_eq!(
            (after.browser, after.profile, after.profile_name),
            (first.browser, first.profile, first.profile_name)
        );
        assert_eq!(after.credentials, rivet_core::CredentialProvider::System);
    }

    #[test]
    fn fr3_new_space_setup_refuses_a_browser_running_outside_rivet() {
        let root = rivet_core::paths::TestDir::new("rivet-new-space-refused");
        let space = chosen(r"C:\B\chrome.exe", "Default", "Me");
        let refused = finish(&root, "7-3", &space, |_| {
            Err("close every Chrome window".to_owned())
        });
        assert_eq!(refused, Err("close every Chrome window".to_owned()));
        assert!(
            !choice_file(&root, "7-3").unwrap().exists(),
            "nothing is left, so no space is made"
        );
        assert!(!config::setup_file(&root).exists());
    }

    #[test]
    fn fr3_cancelled_new_space_setup_makes_no_space() {
        // Closing the window calls nothing here, so the window that asked finds no choice.
        let root = rivet_core::paths::TestDir::new("rivet-new-space-cancel");
        assert!(!choice_file(&root, "7-4").unwrap().exists());
        assert!(finish(&root, "../7", &chosen("c.exe", "Default", "Me"), |_| Ok(())).is_err());
    }
}
