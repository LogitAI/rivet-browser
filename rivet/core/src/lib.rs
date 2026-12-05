//! Browser-launch rules shared by the native runtime and the `rivet` command.
//!
//! This crate deliberately models a browser launch rather than opening a debugging endpoint.
//! The runtime that will directly integrate with Chromium is a later Windows-only component.

use std::fmt;
use std::path::PathBuf;

pub mod browser_profiles;
pub mod control;
pub mod credentials;
pub mod link_rules;
pub mod paths;
pub mod session;

pub use credentials::CredentialProvider;

/// The tint of the first space a window starts with.
pub const WORK_TINT: u32 = 0xd08a52;

/// The frame and accent colours designed for a tint. A tint without a design gets a frame and an
/// accent made the same way: a grey that leans a little to the tint, and the tint darkened.
const DESIGNED: [(u32, u32, u32); 3] = [
    (WORK_TINT, 0xece8e2, 0x9a5424),
    (0x5b8bab, 0xe6e9ec, 0x2f5f80),
    (0xc0577f, 0xece9e6, 0x8a2f56),
];

fn channels(colour: u32, each: impl Fn(u32) -> u32) -> u32 {
    each((colour >> 16) & 0xff) << 16 | each((colour >> 8) & 0xff) << 8 | each(colour & 0xff)
}

/// The colour of the window's ground in a space of this tint.
pub fn space_frame(tint: u32) -> u32 {
    DESIGNED.iter().find(|row| row.0 == tint).map_or_else(
        || channels(tint, |channel| (0xe9 * 19 + channel + 10) / 20),
        |row| row.1,
    )
}

/// The strong colour of marks and active controls in a space of this tint.
pub fn space_accent(tint: u32) -> u32 {
    DESIGNED.iter().find(|row| row.0 == tint).map_or_else(
        || channels(tint, |channel| channel.saturating_sub(0x30)),
        |row| row.2,
    )
}

/// The short name of the browser a program path is, or `None` for a program Rivet does not know.
pub fn browser_label(program: &std::path::Path) -> Option<&'static str> {
    let name = program.file_name()?.to_str()?.to_ascii_lowercase();
    Some(match name.as_str() {
        "chrome.exe" => "Chrome",
        "msedge.exe" => "Edge",
        "whale.exe" => "Whale",
        "brave.exe" => "Brave",
        "samsunginternet.exe" => "Samsung",
        _ => return None,
    })
}

/// The short key of the browser a program path is, the one Rivet's files and the browser's user
/// data folder are kept under, or `None` for a program Rivet does not know.
pub fn browser_key(program: &std::path::Path) -> Option<&'static str> {
    Some(match browser_label(program)? {
        "Chrome" => "chrome",
        "Edge" => "edge",
        "Whale" => "whale",
        "Brave" => "brave",
        "Samsung" => "samsung",
        _ => return None,
    })
}

/// URL of the local start page shipped alongside Rivet binaries. The page is a file, so its
/// space's colours travel in the address.
pub fn start_page_url(
    directory: &std::path::Path,
    space: &str,
    browser: &str,
    profile: &str,
    tint: u32,
) -> String {
    fn encode(value: &str, path: bool) -> String {
        let mut result = String::new();
        for b in value.bytes() {
            if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) || (path && b"/:".contains(&b)) {
                result.push(b as char);
            } else {
                use std::fmt::Write;
                write!(result, "%{b:02X}").unwrap();
            }
        }
        result
    }
    let path = directory
        .join("start.html")
        .to_string_lossy()
        .replace('\\', "/");
    let prefix = if path.starts_with("//") {
        "file:"
    } else if path.starts_with('/') {
        "file://"
    } else {
        "file:///"
    };
    format!(
        "{prefix}{}?space={}&browser={}&profile={}&tint={tint:06x}&accent={:06x}",
        encode(&path, true),
        encode(space, false),
        encode(browser, false),
        encode(profile, false),
        space_accent(tint)
    )
}

/// The environment variable `rivet session start` sets on every browser process it starts. A
/// person's own browser never has it, because Rivet did not start it.
pub const LAUNCH_VARIABLE: &str = "RIVET_LAUNCHED";
/// The value of `LAUNCH_VARIABLE` in a browser Rivet started.
pub const LAUNCH_VALUE: &str = "1";

/// Whether Rivet may enter a process whose environment holds `launched` as `LAUNCH_VARIABLE`.
///
/// Rivet opens the browser's own profiles, so the profile folder no longer tells a person's own
/// browser from Rivet's. What tells them apart is who started the process: Rivet enters only a
/// browser process it started itself, and every such process carries the variable from its start.
pub fn launched_by_rivet(launched: Option<&std::ffi::OsStr>) -> bool {
    launched.is_some_and(|value| value == LAUNCH_VALUE)
}

/// Whether a browser task creates a visible Rivet surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisplayMode {
    /// Create an app window for a person or visual UI automation.
    Visible,
    /// Run a Chromium page without a visible browser window or frame stream.
    Hidden,
    /// Let a future policy layer choose. The first CLI resolves this to `Visible`.
    Auto,
}

impl DisplayMode {
    /// Parses the stable CLI spelling.
    pub fn parse(value: &str) -> Result<Self, LaunchError> {
        match value {
            "visible" => Ok(Self::Visible),
            "hidden" => Ok(Self::Hidden),
            "auto" => Ok(Self::Auto),
            _ => Err(LaunchError::InvalidDisplayMode(value.to_owned())),
        }
    }

    /// Returns the stable CLI spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Visible => "visible",
            Self::Hidden => "hidden",
            Self::Auto => "auto",
        }
    }
}

/// Inputs selected by the caller for one browser task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchRequest {
    pub browser: PathBuf,
    pub url: String,
    pub user_data_dir: Option<PathBuf>,
    /// The profile folder inside the user data folder, such as `Default` or `Profile 2`. The
    /// browser makes it when it does not exist yet.
    pub profile_directory: Option<String>,
    pub display: DisplayMode,
    /// Who keeps the profile's passwords and passkeys.
    pub credentials: CredentialProvider,
}

/// The exact process invocation Rivet gives to a Chromium browser.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchPlan {
    pub program: PathBuf,
    pub arguments: Vec<String>,
    pub display: DisplayMode,
}

/// A rejected caller input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LaunchError {
    InvalidDisplayMode(String),
    MissingBrowser,
    InvalidUrl(String),
    UnsafeArgument(String),
    InvalidProfileDirectory(String),
}

impl fmt::Display for LaunchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidDisplayMode(value) => {
                write!(f, "display must be visible, hidden or auto, not {value:?}")
            }
            Self::MissingBrowser => {
                write!(f, "a browser executable is required; pass --browser <path>")
            }
            Self::InvalidUrl(value) => {
                write!(
                    f,
                    "URL must use https://, http://, file:// or about:, not {value:?}"
                )
            }
            Self::UnsafeArgument(value) => {
                write!(f, "value contains a control character: {value:?}")
            }
            Self::InvalidProfileDirectory(value) => {
                write!(
                    f,
                    "a profile directory is one folder name such as Default or \"Profile 2\", not {value:?}"
                )
            }
        }
    }
}

impl std::error::Error for LaunchError {}

/// Where a hidden window that the runtime controls opens: outside every monitor, so nothing shows
/// in the moment before the runtime cloaks it.
pub const HIDDEN_WINDOW_POSITION: &str = "--window-position=-32000,-32000";

/// The switches that place or size a browser window from its command line.
const WINDOW_PLACEMENT_SWITCHES: [&str; 2] = ["--window-position=", "--window-size="];

/// `arguments` without the switches that place or size the window. Chromium gives a window placed
/// or sized from its command line the normal show state, and it shows a normal window with
/// activation, so the window takes the foreground whatever show command the browser process was
/// started with. Without them the window keeps the default show state, which shows with that
/// start command. A test run starts its browsers this way and moves the window off every monitor
/// once the runtime attaches.
pub fn without_window_placement(arguments: Vec<String>) -> Vec<String> {
    arguments
        .into_iter()
        .filter(|argument| {
            !WINDOW_PLACEMENT_SWITCHES
                .iter()
                .any(|switch| argument.starts_with(switch))
        })
        .collect()
}

/// Builds a Chromium invocation without opening a debugging port.
pub fn build_launch_plan(request: &LaunchRequest) -> Result<LaunchPlan, LaunchError> {
    plan_launch(request, false)
}

/// Builds the invocation for a window the Rivet runtime will control. A hidden session is then an
/// app window that the runtime cloaks, so its pages still navigate and run scripts in the browser
/// and a later command can show it. Without the runtime a hidden session stays headless.
pub fn build_controlled_launch_plan(request: &LaunchRequest) -> Result<LaunchPlan, LaunchError> {
    plan_launch(request, true)
}

fn plan_launch(request: &LaunchRequest, controlled: bool) -> Result<LaunchPlan, LaunchError> {
    if request.browser.as_os_str().is_empty() {
        return Err(LaunchError::MissingBrowser);
    }
    reject_control_characters(&request.url)?;
    if !is_supported_url(&request.url) {
        return Err(LaunchError::InvalidUrl(request.url.clone()));
    }

    let display = match request.display {
        // `auto` is intentionally deterministic until the visual-evidence policy exists.
        DisplayMode::Auto => DisplayMode::Visible,
        mode => mode,
    };
    let mut arguments = vec![
        "--no-first-run".to_owned(),
        "--no-default-browser-check".to_owned(),
    ];
    if let Some(dir) = &request.user_data_dir {
        let value = dir.to_string_lossy().into_owned();
        reject_control_characters(&value)?;
        arguments.push(format!("--user-data-dir={value}"));
    }
    if let Some(directory) = &request.profile_directory {
        if !browser_profiles::is_profile_directory(directory) {
            return Err(LaunchError::InvalidProfileDirectory(directory.clone()));
        }
        arguments.push(format!("--profile-directory={directory}"));
    }
    arguments.extend(request.credentials.launch_arguments());
    match display {
        // A controlled hidden launch is an off-screen app window, so Rivet can still drive it.
        DisplayMode::Visible | DisplayMode::Hidden
            if controlled || matches!(display, DisplayMode::Visible) =>
        {
            if display == DisplayMode::Hidden {
                arguments.push(HIDDEN_WINDOW_POSITION.to_owned());
            }
            // An app window has no maker tab strip or toolbar.
            arguments.push(format!("--app={}", request.url));
        }
        DisplayMode::Visible | DisplayMode::Hidden => {
            arguments.push("--headless=new".to_owned());
            arguments.push(request.url.clone());
        }
        DisplayMode::Auto => unreachable!("auto is resolved above"),
    }
    // Chromium keeps only the last `--disable-features` list, which would drop the provider's.
    let arguments = credentials::merge_disabled_features(arguments);
    Ok(LaunchPlan {
        program: request.browser.clone(),
        arguments,
        display,
    })
}

pub(crate) fn is_supported_url(value: &str) -> bool {
    value.starts_with("https://")
        || value.starts_with("http://")
        || value.starts_with("file://")
        || value.starts_with("about:")
}

fn reject_control_characters(value: &str) -> Result<(), LaunchError> {
    if value.chars().any(char::is_control) {
        Err(LaunchError::UnsafeArgument(value.to_owned()))
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(display: DisplayMode) -> LaunchRequest {
        LaunchRequest {
            browser: PathBuf::from("C:/Browser/chrome.exe"),
            url: "https://example.test/".into(),
            user_data_dir: Some(PathBuf::from("C:/Profiles/rivet")),
            profile_directory: None,
            display,
            credentials: CredentialProvider::Browser,
        }
    }

    #[test]
    fn nfr8_launch_has_one_disable_features_list_with_the_provider_feature() {
        let plan = build_launch_plan(&LaunchRequest {
            credentials: CredentialProvider::System,
            ..request(DisplayMode::Visible)
        })
        .unwrap();
        let lists: Vec<&String> = plan
            .arguments
            .iter()
            .filter(|argument| argument.starts_with("--disable-features="))
            .collect();
        assert_eq!(lists.len(), 1);
        assert!(lists[0].contains("WebAuthenticationEnclaveAuthenticator"));
    }

    #[test]
    fn nfr8_launch_carries_the_chosen_provider_switches() {
        let mut input = request(DisplayMode::Visible);
        input.credentials = CredentialProvider::System;
        let plan = build_launch_plan(&input).unwrap();
        assert!(plan
            .arguments
            .contains(&"--disable-features=WebAuthenticationEnclaveAuthenticator".into()));
        let plan = build_launch_plan(&request(DisplayMode::Visible)).unwrap();
        assert!(!plan
            .arguments
            .iter()
            .any(|argument| argument.starts_with("--disable-features")));
    }

    #[test]
    fn fr1_rivet_enters_only_a_process_it_started() {
        use std::ffi::OsStr;
        assert!(!launched_by_rivet(None), "a person's own browser");
        assert!(!launched_by_rivet(Some(OsStr::new(""))));
        assert!(!launched_by_rivet(Some(OsStr::new("0"))));
        assert!(launched_by_rivet(Some(OsStr::new(LAUNCH_VALUE))));
    }

    #[test]
    fn fr1_setup_can_use_an_existing_browser_profile() {
        let plan = build_launch_plan(&LaunchRequest {
            user_data_dir: Some(PathBuf::from("C:/Local/Google/Chrome/User Data")),
            profile_directory: Some("Profile 3".into()),
            ..request(DisplayMode::Visible)
        })
        .unwrap();
        assert!(plan
            .arguments
            .contains(&"--user-data-dir=C:/Local/Google/Chrome/User Data".into()));
        assert!(plan
            .arguments
            .contains(&"--profile-directory=Profile 3".into()));
        let refused = build_launch_plan(&LaunchRequest {
            profile_directory: Some(r"..\..\Other".into()),
            ..request(DisplayMode::Visible)
        });
        assert!(matches!(
            refused,
            Err(LaunchError::InvalidProfileDirectory(_))
        ));
    }

    #[cfg(windows)]
    #[test]
    fn fr1_browser_keys_name_the_folders_rivet_keeps_per_browser() {
        for (program, key) in [
            (r"C:\G\chrome.exe", Some("chrome")),
            (r"C:\E\msedge.exe", Some("edge")),
            (r"C:\N\whale.exe", Some("whale")),
            (r"C:\B\brave.exe", Some("brave")),
            (r"C:\S\SamsungInternet.exe", Some("samsung")),
            (r"C:\O\other.exe", None),
        ] {
            assert_eq!(browser_key(std::path::Path::new(program)), key);
        }
    }

    #[test]
    fn fr3_start_page_url_encodes_path_and_space() {
        assert_eq!(
            start_page_url(std::path::Path::new("C:/Rivet files"), "Work & Play", "Edge", "Research", 0x5b8bab),
            "file:///C:/Rivet%20files/start.html?space=Work%20%26%20Play&browser=Edge&profile=Research&tint=5b8bab&accent=2f5f80"
        );
    }

    #[test]
    fn fr3_space_colours_match_the_design_and_other_tints_get_their_own() {
        for (tint, frame, accent) in [
            (0xd08a52, 0xece8e2, 0x9a5424),
            (0x5b8bab, 0xe6e9ec, 0x2f5f80),
            (0xc0577f, 0xece9e6, 0x8a2f56),
        ] {
            assert_eq!((space_frame(tint), space_accent(tint)), (frame, accent));
        }
        assert_eq!(space_accent(0x6a9f58), 0x3a6f28);
        assert_ne!(space_frame(0x6a9f58), space_frame(0x8a6fc4));
    }

    #[cfg(windows)]
    #[test]
    fn fr3_browser_label_names_all_five_browsers() {
        for (program, label) in [
            (
                r"C:\Program Files\Google\Chrome\Application\chrome.exe",
                Some("Chrome"),
            ),
            (r"C:\Edge\MSEDGE.EXE", Some("Edge")),
            (r"C:\Naver\whale.exe", Some("Whale")),
            (r"C:\Brave\brave.exe", Some("Brave")),
            (r"C:\Samsung\samsunginternet.exe", Some("Samsung")),
            (r"C:\Other\notepad.exe", None),
        ] {
            assert_eq!(browser_label(std::path::Path::new(program)), label);
        }
    }

    #[test]
    fn fr12_visible_opens_an_app_window_without_a_debugging_port() {
        let plan = build_launch_plan(&request(DisplayMode::Visible)).unwrap();
        assert!(plan
            .arguments
            .contains(&"--app=https://example.test/".into()));
        assert!(!plan
            .arguments
            .iter()
            .any(|argument| argument.starts_with("--remote-debugging")));
    }

    #[test]
    fn fr2_browser_frame_does_not_require_fullscreen() {
        let plan = build_launch_plan(&request(DisplayMode::Visible)).unwrap();
        assert!(!plan.arguments.contains(&"--start-fullscreen".into()));
        assert!(!plan.arguments.contains(&"--kiosk".into()));
    }

    #[test]
    fn fr5_hidden_uses_headless_without_a_visible_app_window() {
        let plan = build_launch_plan(&request(DisplayMode::Hidden)).unwrap();
        assert!(plan.arguments.contains(&"--headless=new".into()));
        assert!(!plan
            .arguments
            .iter()
            .any(|argument| argument.starts_with("--app=")));
        assert!(plan.arguments.contains(&"https://example.test/".into()));
    }

    #[test]
    fn fr5_controlled_hidden_session_is_an_app_window_off_every_screen() {
        let plan = build_controlled_launch_plan(&request(DisplayMode::Hidden)).unwrap();
        assert_eq!(plan.display, DisplayMode::Hidden);
        assert!(plan
            .arguments
            .contains(&"--app=https://example.test/".into()));
        assert!(plan.arguments.contains(&HIDDEN_WINDOW_POSITION.into()));
        assert!(!plan.arguments.contains(&"--headless=new".into()));
        let visible = build_controlled_launch_plan(&request(DisplayMode::Visible)).unwrap();
        assert!(!visible.arguments.contains(&HIDDEN_WINDOW_POSITION.into()));
    }

    #[test]
    fn nfr5_test_launch_keeps_the_default_show_state() {
        let mut plan = build_controlled_launch_plan(&request(DisplayMode::Hidden)).unwrap();
        plan.arguments.push("--window-position=9000,1000".into());
        plan.arguments.push("--window-size=1600,1000".into());
        let kept = without_window_placement(plan.arguments.clone());
        assert!(!kept.iter().any(|argument| {
            argument.starts_with("--window-position=") || argument.starts_with("--window-size=")
        }));
        let expected: Vec<String> = plan
            .arguments
            .iter()
            .filter(|argument| !argument.starts_with("--window-"))
            .cloned()
            .collect();
        assert_eq!(kept, expected);
        assert!(kept.contains(&"--app=https://example.test/".into()));
        assert!(kept.contains(&"--no-first-run".into()));
    }

    #[test]
    fn fr1_rejects_an_unsupported_navigation_target() {
        let mut input = request(DisplayMode::Visible);
        input.url = "javascript:alert(1)".into();
        assert_eq!(
            build_launch_plan(&input),
            Err(LaunchError::InvalidUrl(input.url))
        );
    }

    #[test]
    fn fr5_auto_is_visible_until_a_policy_engine_can_decide() {
        let plan = build_launch_plan(&request(DisplayMode::Auto)).unwrap();
        assert_eq!(plan.display, DisplayMode::Visible);
    }
}
