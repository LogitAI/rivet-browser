//! Opening a session from a saved setup, the way the launcher always did: through
//! `rivet session start`, so the window and the command line share one path.

use crate::config::{self, Saved};
use crate::detect::Browser;
use rivet_core::browser_profiles::{close_first, Use};
use rivet_platform_windows::background::hidden;
use rivet_platform_windows::hold;
use rivet_platform_windows::local_rows::{self, Outcome};
use rivet_platform_windows::notice;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The arguments of `rivet session start` for a browser, its own user data folder and the profile
/// folder in it. Every launch argument is chosen here.
pub fn session_arguments(
    browser: &Path,
    user_data_dir: &Path,
    profile_directory: &str,
    credentials: rivet_core::CredentialProvider,
) -> Vec<String> {
    // No URL: a session without one opens the Rivet start page.
    vec![
        "session".to_owned(),
        "start".to_owned(),
        "--browser".to_owned(),
        browser.to_string_lossy().into_owned(),
        "--user-data-dir".to_owned(),
        user_data_dir.to_string_lossy().into_owned(),
        "--profile-directory".to_owned(),
        profile_directory.to_owned(),
        "--display".to_owned(),
        "visible".to_owned(),
        "--credentials".to_owned(),
        credentials.as_str().to_owned(),
    ]
}

/// The user data folder a saved setup opens, the browser's own.
fn saved_user_data(saved: &Saved, root: &Path) -> Result<PathBuf, String> {
    config::user_data(root, &saved.browser).ok_or_else(|| {
        format!(
            "Rivet does not know where {} keeps its profiles, so it cannot open them.",
            saved.browser.display()
        )
    })
}

/// Refuses a launch on a user data folder that a browser Rivet did not start holds. The browser
/// would hand the launch to that process, which is the person's own and which Rivet never enters.
/// A folder that a browser Rivet started holds is fine: the new window opens in that process.
pub fn refuse_outside(browser: &Path, found: Use) -> Result<(), String> {
    match found {
        Use::Other => {
            let label = rivet_core::browser_label(browser).unwrap_or("The browser");
            Err(close_first(label))
        }
        Use::Free | Use::Rivet(_) => Ok(()),
    }
}

/// Whether the saved setup's browser can open now, and the reason to tell the person when it runs
/// outside Rivet.
pub fn check_free(saved: &Saved, root: &Path) -> Result<(), String> {
    let folder = saved_user_data(saved, root)?;
    refuse_outside(
        &saved.browser,
        rivet_platform_windows::user_data_use(&folder),
    )
}

/// Where `rivet.exe` is: beside whichever Rivet program is running.
fn rivet_executable() -> Result<PathBuf, String> {
    Ok(std::env::current_exe()
        .map_err(|error| format!("could not resolve the Rivet launcher location: {error}"))?
        .with_file_name("rivet.exe"))
}

/// The user data folders Rivet's spaces files were written for, one for each browser a Rivet
/// window ran in. Only Rivet's own files are read.
fn folders_with_spaces(root: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(rivet_core::paths::Layout::under(root).spaces()) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().ends_with(".json"))
        .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
        .filter_map(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .filter_map(|value| value["user_data_dir"].as_str().map(str::to_owned))
        .filter(|folder| !folder.is_empty())
        .collect()
}

/// The browsers that were already opened with Rivet: the saved one, and the detected ones a Rivet
/// window kept spaces for.
pub fn browsers_in_use<'a>(root: &Path, detected: &'a [Browser]) -> Vec<&'a Browser> {
    let saved = config::load(root).ok().flatten().map(|saved| saved.browser);
    let folders = folders_with_spaces(root);
    detected
        .iter()
        .filter(|browser| {
            saved.as_deref() == Some(browser.path.as_path())
                || config::user_data(root, &browser.path).is_some_and(|own| {
                    let own = own.to_string_lossy();
                    folders
                        .iter()
                        .any(|folder| rivet_platform_windows::same_folder(folder, &own))
                })
        })
        .collect()
}

/// Where the held browser builds live below `root`, the same folder `rivet` itself uses. The older
/// place, Rivet\browsers, is moved there on a start, so a launcher that still read it found no held
/// build and refused a browser it could open.
fn held_folder(root: &Path) -> PathBuf {
    rivet_core::paths::Layout::under(root).held_browsers()
}

/// Keeps the installed build of every browser this person already opens with Rivet, so that a copy
/// exists before the browser's next update replaces the build. Nothing waits for the copy.
pub fn keep_used_builds(root: &Path, detected: &[Browser]) {
    let Ok(rivet) = rivet_executable() else {
        return;
    };
    for browser in browsers_in_use(root, detected) {
        let _ = hidden(&mut Command::new(&rivet))
            .args(["hold", "refresh", "--browser"])
            .arg(&browser.path)
            .arg("--hold")
            .arg(held_folder(root))
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
    }
}

/// Makes the rows of the builds this person opens with Rivet before they are needed: a build
/// with no verified row, and one a browser update placed beside it for the next start. Nothing
/// waits for it. `opening` is the browser this launch opens, whose row the launch itself makes.
pub fn prepare_used_builds(root: &Path, detected: &[Browser], opening: &Path) {
    let Ok(rivet) = rivet_executable() else {
        return;
    };
    for browser in browsers_in_use(root, detected) {
        if browser.path == opening {
            continue;
        }
        let _ = hidden(&mut Command::new(&rivet))
            .args(["builds", "make", "--browser"])
            .arg(&browser.path)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
    }
}

/// What a person who waits is told before Rivet prepares the build `browser` loads, when that
/// takes time. `None` when the build has a row already, or cannot get one.
pub fn wait_note(browser: &Path) -> Option<String> {
    let version = local_rows::would_make(browser)?;
    Some(format!(
        "Preparing this browser build ({}) for Rivet on this computer. This takes up to a minute.",
        hold::format_version(version)
    ))
}

/// Decides where a window of `browser` opens from. A build with no verified row gets its row
/// made first, from the installed browser alone, and `note` is told when that takes time. When no
/// row can be made the hold policy decides as before: a held build, or a refusal with the reason.
pub fn plan(
    browser: &Path,
    held: &Path,
    now: u64,
    note: &mut dyn FnMut(&str),
) -> Result<hold::Launch, String> {
    let outcome = local_rows::ensure(browser, note);
    let planned = hold::plan(browser, held, now).map_err(|refusal| refusal.to_string());
    gate(planned, &outcome)
}

/// The last word before a window opens. A build that has no row and could not get one never
/// opens as installed, whatever the plan says, because the runtime would not attach to it and
/// the window would be a plain browser. A refusal also says why no row could be made.
pub fn gate(
    planned: Result<hold::Launch, String>,
    outcome: &Outcome,
) -> Result<hold::Launch, String> {
    let Outcome::Unmade { version, reason } = outcome else {
        return planned;
    };
    let why = format!("Rivet could not prepare this build on this computer: {reason}");
    match planned {
        Ok(hold::Launch::Installed { .. }) => Err(format!(
            "Rivet has no row for the installed build {}. Rivet will not open it without its window surface. {why}",
            hold::format_version(*version)
        )),
        Ok(held) => Ok(held),
        Err(refusal) => Err(format!("{refusal} {why}")),
    }
}

/// What the notification area says while the build that `browser` loads is prepared.
pub fn notice_text(browser: &Path) -> String {
    let executable = browser
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    let version = hold::installed_module(browser).map(|(_, version)| version);
    notice::text(executable, version)
}

/// [`plan`] for a launch with nothing on screen. `begin` is called once, with what to say, when a
/// row has to be made, and what it gives is kept until the row is made or could not be. A build
/// that has its row never calls it.
pub fn plan_unseen<N>(
    browser: &Path,
    held: &Path,
    now: u64,
    begin: impl FnOnce(String) -> N,
) -> Result<hold::Launch, String> {
    let mut begin = Some(begin);
    let mut shown = None;
    // Only making a row says anything, so the first word is the start of the wait.
    let planned = plan(browser, held, now, &mut |_| {
        if let Some(begin) = begin.take() {
            shown = Some(begin(notice_text(browser)));
        }
    });
    drop(shown);
    planned
}

/// Opens the session of a saved setup. A refusal of the hold policy comes back as the reason, and
/// nothing opens in that case, because a window without Rivet's surface is never an answer. A
/// browser that already runs outside Rivet on its user data folder is refused too, with what to
/// do. The caller has a window and says what takes time there, with `wait_note`.
pub fn start(saved: &Saved, root: &Path) -> Result<(), String> {
    check_free(saved, root)?;
    let held = held_folder(root);
    planned_for_own_profiles(plan(&saved.browser, &held, unix_now(), &mut |_| {})?)?;
    open_session(saved, root)
}

/// [`start`] for a launcher with no window and no terminal. While a row is made, a notice in the
/// notification area says so. It shows only when making takes a while and goes when making ends.
pub fn start_unseen(saved: &Saved, root: &Path) -> Result<(), String> {
    check_free(saved, root)?;
    let held = held_folder(root);
    planned_for_own_profiles(plan_unseen(
        &saved.browser,
        &held,
        unix_now(),
        notice::making,
    )?)?;
    open_session(saved, root)
}

/// A held copy is an older build of the browser. On the browser's own user data folder it would
/// meet profiles a newer build already wrote, which Chromium treats as a downgrade, so a saved
/// setup never opens with one. The reason says so instead.
pub fn planned_for_own_profiles(planned: hold::Launch) -> Result<hold::Launch, String> {
    match planned {
        hold::Launch::Held { version, .. } => Err(held_refusal(version)),
        installed => Ok(installed),
    }
}

/// Why a held copy does not open the browser's own profiles.
pub fn held_refusal(version: hold::Version) -> String {
    format!(
        "Rivet would have to open the held build {} on your browser's own profiles, which a newer \
         build already used. Rivet does not do that, because the browser treats it as a downgrade.",
        hold::format_version(version)
    )
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

fn open_session(saved: &Saved, root: &Path) -> Result<(), String> {
    hidden(&mut Command::new(rivet_executable()?))
        .args(session_arguments(
            &saved.browser,
            &saved_user_data(saved, root)?,
            &saved.profile,
            saved.credentials,
        ))
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("could not start Rivet: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detect::Status;

    #[test]
    #[cfg(windows)]
    fn nfr6_the_launcher_plans_and_keeps_held_builds_where_rivet_keeps_them() {
        let root = Path::new(r"C:\Local");
        assert_eq!(
            held_folder(root),
            Path::new(r"C:\Local\Rivet\cache\browsers")
        );
        assert_eq!(
            held_folder(root),
            rivet_core::paths::Layout::under(root).held_browsers()
        );
    }

    #[test]
    fn nfr6_a_build_that_could_not_get_a_row_never_opens_as_installed() {
        let version = [158, 0, 8200, 12];
        let unmade = Outcome::Unmade {
            version,
            reason: "the window needs values this build did not give".into(),
        };
        // Whatever let the plan say installed, no row means no window from the installed build.
        for keep in [false, true] {
            let refused = gate(Ok(hold::Launch::Installed { keep }), &unmade).unwrap_err();
            assert!(refused.contains("158.0.8200.12"), "{refused}");
            assert!(refused.contains("without its window surface"), "{refused}");
            assert!(refused.contains("did not give"), "{refused}");
        }
        // The held build still opens, as before.
        let held = hold::Launch::Held {
            program: PathBuf::from(r"C:\Held\chrome.exe"),
            version: [156, 0, 8078, 74],
        };
        assert_eq!(gate(Ok(held.clone()), &unmade), Ok(held.clone()));
        // A refusal keeps its reason and says why the build could not be prepared.
        let refusal = gate(Err("Rivet does not support it yet.".into()), &unmade).unwrap_err();
        assert!(refusal.starts_with("Rivet does not support it yet."));
        assert!(refusal.contains("could not prepare") && refusal.contains("did not give"));
    }

    #[test]
    fn nfr6_a_build_with_a_row_opens_as_the_plan_says() {
        let version = [158, 0, 8200, 12];
        let installed = hold::Launch::Installed { keep: true };
        for outcome in [
            Outcome::NotNeeded,
            Outcome::Verified(version),
            Outcome::Reused(version),
            Outcome::Made {
                version,
                seconds: 40,
            },
        ] {
            assert_eq!(gate(Ok(installed.clone()), &outcome), Ok(installed.clone()));
            assert_eq!(
                gate(Err("refused".into()), &outcome),
                Err("refused".to_owned())
            );
        }
    }

    #[test]
    fn nfr6_a_program_rivet_does_not_integrate_with_is_planned_without_a_row() {
        let root = rivet_core::paths::TestDir::new("rivet-launch-plan");
        let mut notes = 0;
        let planned = plan(&root.join("other.exe"), &root.join("held"), 1, &mut |_| {
            notes += 1
        });
        assert_eq!(planned, Ok(hold::Launch::Installed { keep: false }));
        assert_eq!(notes, 0);
        assert_eq!(wait_note(&root.join("other.exe")), None);
    }

    #[test]
    fn nfr6_a_launch_that_makes_no_row_shows_no_notice() {
        let root = rivet_core::paths::TestDir::new("rivet-launch-unseen");
        let mut notices = 0;
        let planned = plan_unseen(&root.join("other.exe"), &root.join("held"), 1, |_| {
            notices += 1
        });
        assert_eq!(planned, Ok(hold::Launch::Installed { keep: false }));
        assert_eq!(notices, 0);
    }

    #[test]
    fn nfr6_the_notice_of_an_unseen_launch_names_the_browser() {
        // No such browser is installed here, so there is no version to name.
        let root = rivet_core::paths::TestDir::new("rivet-launch-notice");
        assert_eq!(
            notice_text(&root.join("chrome.exe")),
            notice::text("chrome.exe", None)
        );
        assert!(notice_text(&root.join("chrome.exe")).starts_with("Preparing Rivet for "));
    }

    #[test]
    // The paths here are Windows paths, which only Windows splits into folders.
    #[cfg(windows)]
    fn fr3_setup_opens_the_start_page_in_the_chosen_browser_profile() {
        let root = Path::new(r"C:\Data");
        let browser = Path::new(r"C:\B\chrome.exe");
        let saved = Saved {
            browser: browser.to_path_buf(),
            profile: "Profile 2".into(),
            profile_name: "Work".into(),
            credentials: Default::default(),
        };
        let own = saved_user_data(&saved, root).unwrap();
        assert_eq!(
            Some(own.clone()),
            rivet_core::paths::browser_user_data_under(root, "chrome")
        );
        let arguments = session_arguments(browser, &own, &saved.profile, Default::default());
        assert!(!arguments.iter().any(|argument| argument == "--url"));
        let after = |name: &str| {
            let at = arguments
                .iter()
                .position(|argument| argument == name)
                .unwrap();
            arguments[at + 1].clone()
        };
        assert_eq!(after("--user-data-dir"), own.to_string_lossy());
        assert_eq!(after("--profile-directory"), "Profile 2");
        assert_eq!(after("--browser"), r"C:\B\chrome.exe");
        assert_eq!(&arguments[..2], ["session", "start"]);
    }

    #[test]
    fn fr1_running_browser_on_the_same_user_data_is_not_entered() {
        let chrome = Path::new("C:/B/chrome.exe");
        assert_eq!(refuse_outside(chrome, Use::Free), Ok(()));
        assert_eq!(
            refuse_outside(chrome, Use::Rivet(42)),
            Ok(()),
            "a browser Rivet started takes the new window"
        );
        let refused = refuse_outside(chrome, Use::Other).unwrap_err();
        assert!(refused.contains("close every Chrome window"), "{refused}");
    }

    #[test]
    fn nfr6_a_held_build_never_opens_the_browsers_own_profiles() {
        let installed = hold::Launch::Installed { keep: true };
        assert_eq!(planned_for_own_profiles(installed.clone()), Ok(installed));
        let refused = planned_for_own_profiles(hold::Launch::Held {
            program: PathBuf::from(r"C:\Held\chrome.exe"),
            version: [156, 0, 8078, 74],
        })
        .unwrap_err();
        assert!(refused.contains("156.0.8078.74") && refused.contains("downgrade"));
    }

    #[test]
    fn nfr8_setup_opens_the_session_with_the_chosen_provider() {
        let browser = Path::new(r"C:\B\chrome.exe");
        let arguments = session_arguments(
            browser,
            Path::new(r"C:\P"),
            "Default",
            rivet_core::CredentialProvider::System,
        );
        let at = arguments
            .iter()
            .position(|argument| argument == "--credentials")
            .unwrap();
        assert_eq!(arguments[at + 1], "system");
    }

    #[test]
    fn nfr6_only_browsers_already_opened_with_rivet_keep_their_build() {
        let root = rivet_core::paths::TestDir::new("rivet-launch");
        let used = Browser {
            path: PathBuf::from("C:/B/chrome.exe"),
            name: "Chrome".into(),
            version: String::new(),
            proof: PathBuf::new(),
            status: Status::Ready,
        };
        let unused = Browser {
            path: PathBuf::from("C:/E/msedge.exe"),
            name: "Edge".into(),
            ..used.clone()
        };
        let both = [used.clone(), unused];
        assert!(browsers_in_use(&root, &both).is_empty());
        // A Rivet window of the browser kept its spaces for the browser's own user data folder.
        let spaces = rivet_core::paths::Layout::under(&root).spaces();
        std::fs::create_dir_all(&spaces).unwrap();
        let own = config::user_data(&root, &used.path).unwrap();
        std::fs::write(
            spaces.join("0123456789abcdef.json"),
            serde_json::json!({ "version": 2, "user_data_dir": own.to_string_lossy() }).to_string(),
        )
        .unwrap();
        let kept = browsers_in_use(&root, &both);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].path, used.path);
    }
}
