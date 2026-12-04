//! The first Rivet command surface.
//!
//! It only opens a caller-selected Chromium executable. Future commands talk to the local Rivet
//! runtime over the versioned control protocol instead of adding a remote-debugging port.

mod links;

use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rivet_core::browser_profiles::Use;
use rivet_core::paths::is_browser_user_data;
use rivet_core::session::{SessionRecord, SessionRegistry};
use rivet_core::{
    build_controlled_launch_plan, build_launch_plan, without_window_placement, DisplayMode,
    LaunchRequest,
};
use rivet_platform_windows::hold::{self, Launch};
use rivet_platform_windows::signed_table;
use rivet_platform_windows::{
    browser_windows, close_browser_window, inject_runtime, launch_clock, post_window_command,
    process_tree_is_alive, process_was_launched, resolve_browser_executable,
    wait_for_new_browser_window, BrowserWindow,
};

const USAGE: &str = "\
Usage:
  rivet setup [--browser <path> [--profile <name>] [--credentials browser|system]] [--list] [--json]
      [--new-space <request>]
      --profile names one of the browser's own profiles to use as it is, or a new profile that
      the browser makes in its own profile folder. --new-space chooses the browser and profile of
      a new space for the Rivet window that asked under <request>, and leaves the first setup.
  rivet session start --browser <path> [--url <url>] [--user-data-dir <path>] \\
      [--profile-directory <folder>] [--display visible|hidden|auto] [--runtime <path>] \\
      [--state <path>] [--hold <path>] [--credentials browser|system] [--json]
      Without --user-data-dir the browser's own profile folder is used. Rivet does not start or
      enter a browser that already runs on that folder outside Rivet.
  rivet session list [--state <path>] [--json]
  rivet session close --id <id> [--state <path>] [--json]
  rivet session mini-window --id <id> [--state <path>] \\
      pop-out | close | return left|right|top|bottom | move <x> <y> | resize <width> <height>
  rivet session open --id <id> [--state <path>] <http or https address>
  rivet link-rules list | set <pattern> <space>|mini-window|current-space | remove <pattern>
      | route <address> [--rules <path>] [--json]
  rivet hold refresh --browser <path> [--hold <path>]
  rivet builds make --browser <path>
{control}
The browser executable is always explicit in this first release. Rivet does not guess a browser
path or open a remote debugging port.\n";

fn usage() -> String {
    USAGE.replace("{control}", rivet_cli::control::USAGE)
}

#[derive(Debug, PartialEq, Eq)]
struct StartOptions {
    browser: PathBuf,
    url: String,
    user_data_dir: Option<PathBuf>,
    /// The profile folder inside the user data folder, such as `Default` or `Profile 2`.
    profile_directory: Option<String>,
    display: DisplayMode,
    runtime: Option<PathBuf>,
    state: Option<PathBuf>,
    /// Where held browser builds live, instead of the folder below local application data.
    hold: Option<PathBuf>,
    /// Who keeps passwords and passkeys, when the caller chose. Otherwise the saved setup decides.
    credentials: Option<rivet_core::CredentialProvider>,
    json: bool,
}

#[derive(Debug, PartialEq, Eq)]
struct QueryOptions {
    state: Option<PathBuf>,
    json: bool,
}

#[derive(Debug, PartialEq, Eq)]
struct CloseOptions {
    id: String,
    state: Option<PathBuf>,
    json: bool,
}

fn main() {
    tidy_files();
    let result = run(env::args().skip(1));
    if let Err(error) = result {
        eprintln!("rivet: {error}");
        eprintln!("{}", usage());
        std::process::exit(2);
    }
}

fn run(arguments: impl IntoIterator<Item = String>) -> Result<(), String> {
    let arguments = arguments.into_iter().collect::<Vec<_>>();
    if arguments.first().is_some_and(|command| command == "setup") {
        return run_setup(&arguments[1..]);
    }
    if arguments
        .first()
        .is_some_and(|command| command == "link-rules")
    {
        let options = links::parse_rules(&arguments[1..])?;
        let path = links::rules_path(options.rules)?;
        println!("{}", links::run_rules_at(&path, options.request)?);
        return Ok(());
    }
    if arguments
        .first()
        .is_some_and(|word| rivet_cli::control::GROUPS.contains(&word.as_str()))
    {
        let options = rivet_cli::control::parse(&arguments)?;
        let json = options.json;
        match run_control(options) {
            Ok(text) => {
                println!("{text}");
                return Ok(());
            }
            // A command the browser refused is reported alone, without the usage text.
            Err(text) => {
                if json {
                    println!("{text}");
                } else {
                    eprintln!("rivet: {text}");
                }
                std::process::exit(1);
            }
        }
    }
    match arguments.get(0..2) {
        Some(command) if command == ["session", "start"] => run_start(parse_start(arguments)?),
        Some(command) if command == ["session", "list"] => run_list(parse_query(arguments)?),
        Some(command) if command == ["session", "close"] => run_close(parse_close(arguments)?),
        Some(command) if command == ["session", "mini-window"] => run_mini_window(parse_mini_window(arguments)?),
        Some(command) if command == ["session", "open"] => run_open(links::parse_open(&arguments)?),
        Some(command) if command == ["builds", "update"] => run_builds_update(&arguments[2..]),
        Some(command) if command == ["builds", "apply"] => run_builds_apply(&arguments[2..]),
        Some(command) if command == ["builds", "make"] => run_builds_make(&arguments[2..]),
        Some(command) if command == ["hold", "refresh"] => run_hold_refresh(arguments),
        _ => Err("expected `setup`, `session start`, `session list`, `session close`, `session mini-window`, `session open`, `link-rules`, `builds update`, `builds apply`, `builds make` or `hold refresh`".into()),
    }
}

/// What `rivet setup` was asked to do.
#[derive(Debug, PartialEq, Eq)]
enum SetupRequest {
    /// Open the setup window.
    Window,
    /// Open the setup window for a new space a Rivet window asked for under `request`.
    NewSpaceWindow {
        request: String,
    },
    List {
        json: bool,
    },
    Choose {
        browser: PathBuf,
        /// The name or folder of one of the browser's profiles, or the name of a new one. Without
        /// it the setup takes the profile the browser opened last.
        profile: Option<String>,
        credentials: rivet_core::CredentialProvider,
        /// The request of the Rivet window a new space is chosen for. Without it the choice is
        /// the first setup's.
        new_space: Option<String>,
        json: bool,
    },
}

fn parse_setup(arguments: &[String]) -> Result<SetupRequest, String> {
    let mut browser = None;
    let mut profile = None;
    let mut credentials = None;
    let mut list = false;
    let mut json = false;
    let mut new_space = None;
    let mut index = 0;
    while index < arguments.len() {
        match arguments[index].as_str() {
            "--browser" => {
                browser = Some(PathBuf::from(next_value(
                    arguments,
                    &mut index,
                    "--browser",
                )?))
            }
            "--profile" => profile = Some(next_value(arguments, &mut index, "--profile")?),
            "--credentials" => {
                credentials = Some(parse_credentials(&next_value(
                    arguments,
                    &mut index,
                    "--credentials",
                )?)?)
            }
            "--list" => list = true,
            "--json" => json = true,
            "--new-space" => {
                let request = next_value(arguments, &mut index, "--new-space")?;
                rivet_cli::new_space::choice_file(std::path::Path::new(""), &request)?;
                new_space = Some(request);
            }
            option => return Err(format!("unknown option {option:?}")),
        }
        index += 1;
    }
    match (list, browser, profile) {
        (true, None, None) if new_space.is_none() => Ok(SetupRequest::List { json }),
        (true, _, _) => {
            Err("--list cannot be combined with --browser, --profile or --new-space".into())
        }
        (false, Some(browser), profile) => Ok(SetupRequest::Choose {
            browser,
            profile,
            credentials: credentials.unwrap_or_default(),
            new_space,
            json,
        }),
        (false, None, Some(_)) => Err("--profile needs --browser".into()),
        (false, None, None) => Ok(match new_space {
            Some(request) => SetupRequest::NewSpaceWindow { request },
            None => SetupRequest::Window,
        }),
    }
}

/// `rivet setup` opens the setup window. With `--browser` and `--profile` it makes the same choice
/// without a window, and `--list` shows the Chromium browsers it found.
fn run_setup(arguments: &[String]) -> Result<(), String> {
    use rivet_cli::{config, model, system};
    match parse_setup(arguments)? {
        SetupRequest::Window => {
            #[cfg(windows)]
            return rivet_cli::window::open(None);
            #[cfg(not(windows))]
            Err("the setup window is only available on Windows".into())
        }
        SetupRequest::NewSpaceWindow { request } => {
            #[cfg(windows)]
            return rivet_cli::window::open_new_space(&request);
            #[cfg(not(windows))]
            {
                let _ = request;
                Err("the setup window is only available on Windows".into())
            }
        }
        SetupRequest::List { json } => {
            let browsers = system::detect_all();
            // Only the browsers' profile lists are read, never anything inside a profile.
            let root = config::data_root().ok();
            let profiles_of = |browser: &std::path::Path| {
                root.as_deref()
                    .map(|root| config::browser_profiles(root, browser))
                    .unwrap_or_default()
            };
            if json {
                let rows: Vec<_> = browsers
                    .iter()
                    .map(|browser| {
                        let profiles: Vec<_> = profiles_of(&browser.path)
                            .into_iter()
                            .map(|profile| {
                                serde_json::json!({
                                    "directory": profile.directory,
                                    "name": profile.name,
                                })
                            })
                            .collect();
                        serde_json::json!({
                            "name": browser.name,
                            "version": browser.version,
                            "path": browser.path.to_string_lossy(),
                            "proof": browser.proof.to_string_lossy(),
                            "can_open": browser.status.can_open(),
                            "status": browser.status.sentence(&browser.name),
                            "profiles": profiles,
                        })
                    })
                    .collect();
                println!("{}", serde_json::Value::Array(rows));
            } else if browsers.is_empty() {
                println!("no Chromium browser found");
            } else {
                for browser in &browsers {
                    println!(
                        "{}  {}  {}",
                        browser.name,
                        browser.version,
                        browser.path.display()
                    );
                    println!("    {}", browser.status.sentence(&browser.name));
                    for profile in profiles_of(&browser.path) {
                        println!("    profile {}  ({})", profile.name, profile.directory);
                    }
                }
            }
            Ok(())
        }
        SetupRequest::Choose {
            browser,
            profile,
            credentials,
            new_space,
            json,
        } => {
            let found = system::inspect(&browser)
                .map_err(|rejection| format!("{}: {rejection}", browser.display()))?;
            let root = config::data_root()?;
            let mut saved = model::choose(found, profile.as_deref(), &root)?;
            saved.credentials = credentials;
            match &new_space {
                // A new space is made by the Rivet window that asked; the first setup stays.
                Some(request) => {
                    rivet_cli::new_space::finish(&root, request, &saved, |saved| {
                        rivet_cli::launch::check_free(saved, &root)
                    })?;
                }
                None => config::save(&root, &saved)?,
            }
            if json {
                println!("{}", config::to_json(&saved));
            } else {
                println!(
                    "saved {} with its profile {} ({})",
                    saved.browser.display(),
                    saved.profile_name,
                    saved.profile
                );
            }
            Ok(())
        }
    }
}

/// The key this build trusts tables under.
fn table_key() -> Result<&'static str, String> {
    signed_table::RELEASE_KEY.ok_or_else(|| "this build of Rivet has no table key".to_owned())
}

fn table_store() -> Result<PathBuf, String> {
    signed_table::default_store()
        .ok_or_else(|| "the local application data folder is unknown".to_owned())
}

/// `rivet builds apply <file>` applies a signed table that is already on this computer.
fn run_builds_apply(arguments: &[String]) -> Result<(), String> {
    let [file] = arguments else {
        return Err("usage: rivet builds apply <file>".into());
    };
    let bytes = fs::read(file).map_err(|error| format!("could not read {file}: {error}"))?;
    let sequence = signed_table::install(&table_store()?, table_key()?, &bytes)?;
    println!("applied build table {sequence}");
    Ok(())
}

/// `rivet builds update [--url <address>]` downloads the signed table and applies it now.
fn run_builds_update(arguments: &[String]) -> Result<(), String> {
    let url = match arguments {
        [] => signed_table::RELEASE_URL
            .ok_or("this build of Rivet has no table address; pass --url")?,
        [flag, url] if flag == "--url" => url.as_str(),
        _ => return Err("usage: rivet builds update [--url <address>]".into()),
    };
    let anytime = std::time::Duration::ZERO;
    match signed_table::refresh(&table_store()?, table_key()?, url, anytime, 30_000)? {
        Some(sequence) => println!("applied build table {sequence}"),
        None => println!("the build table is current"),
    }
    Ok(())
}

/// `rivet builds make --browser <path>` makes the row of every build beside an installed browser
/// that has no verified row, from that browser's own module, and keeps it on this computer. A
/// launch does the same for the build it opens. This one runs ahead of it, so the launch need not
/// wait.
fn run_builds_make(arguments: &[String]) -> Result<(), String> {
    use rivet_platform_windows::local_rows::{self, Outcome};
    let [flag, browser] = arguments else {
        return Err("usage: rivet builds make --browser <path>".into());
    };
    if flag != "--browser" {
        return Err("usage: rivet builds make --browser <path>".into());
    }
    let browser = PathBuf::from(browser);
    let outcomes = local_rows::ensure_all(&browser, &mut |note| eprintln!("rivet: {note}"));
    if outcomes.is_empty() {
        return Err(format!(
            "Rivet found no browser build it integrates with beside {}",
            browser.display()
        ));
    }
    for outcome in outcomes {
        match outcome {
            Outcome::NotNeeded => {}
            Outcome::Verified(version) => {
                println!("{}: verified row", hold::format_version(version));
            }
            Outcome::Reused(version) => {
                println!("{}: row made earlier", hold::format_version(version));
            }
            Outcome::Made { version, seconds } => {
                println!("{}: row made in {seconds} s", hold::format_version(version));
            }
            Outcome::Unmade { version, reason } => {
                println!("{}: no row: {reason}", hold::format_version(version));
            }
        }
    }
    Ok(())
}

fn run_start(options: StartOptions) -> Result<(), String> {
    signed_table::refresh_before_start();
    // Without a folder of the caller's the browser opens its own profiles, from the folder only
    // the paths module locates.
    let user_data_dir = options.user_data_dir.clone().or_else(|| {
        rivet_core::browser_key(&options.browser).and_then(rivet_core::paths::browser_user_data)
    });
    let request = LaunchRequest {
        browser: options.browser.clone(),
        url: options.url.clone(),
        user_data_dir,
        profile_directory: options.profile_directory.clone(),
        display: options.display,
        credentials: options.credentials.unwrap_or_else(saved_credentials),
    };
    // Who holds the folder now, asked before anything else takes time. The browser hands a launch
    // on a folder in use to the process that holds it, so a folder held outside Rivet is refused
    // before anything starts, and a folder a Rivet browser holds gives that process the window.
    let found = request
        .user_data_dir
        .as_deref()
        .map_or(Use::Free, rivet_platform_windows::user_data_use);
    rivet_cli::launch::refuse_outside(&options.browser, found)?;
    let holder = match found {
        Use::Rivet(process) => Some(process),
        Use::Free | Use::Other => None,
    };
    // Only a window with Rivet's surface may open. A hidden session has no window to protect.
    let held_root = options.hold.clone().or_else(hold::default_root);
    let launch = match (
        &held_root,
        build_launch_plan(&request).map(|plan| plan.display),
    ) {
        // A build with no verified row gets its row made first, from the installed browser alone.
        // That takes up to a minute once for each build, and the notes say so while it runs.
        (Some(root), Ok(DisplayMode::Visible)) => {
            rivet_cli::launch::plan(&request.browser, root, unix_now(), &mut |note| {
                eprintln!("rivet: {note}")
            })?
        }
        _ => {
            // A hidden session's runtime needs the row as well, to attach at all.
            rivet_platform_windows::local_rows::ensure(&request.browser, &mut |note| {
                eprintln!("rivet: {note}")
            });
            Launch::Installed { keep: false }
        }
    };
    let mut request = request;
    let mut held_version = None;
    if let Launch::Held { program, version } = &launch {
        // An older copy on the browser's own profiles would meet data a newer build wrote.
        if !held_may_open(request.user_data_dir.as_deref()) {
            return Err(rivet_cli::launch::held_refusal(*version));
        }
        request.browser.clone_from(program);
        held_version = Some(hold::format_version(*version));
    }
    let runtime = resolve_runtime(options.runtime.as_deref());
    if runtime.is_some() && request.user_data_dir.is_none() {
        return Err(
            "Rivet does not know where this browser keeps its profiles; pass --user-data-dir with its user data folder"
                .into(),
        );
    }
    // With the runtime a hidden session is a cloaked app window it can control and later show.
    let mut plan = if runtime.is_some() {
        build_controlled_launch_plan(&request)
    } else {
        build_launch_plan(&request)
    }
    .map_err(|error| error.to_string())?;
    // A test run's window keeps the default show state, so its first show takes the start command
    // and never the foreground. It shows minimized and the runtime brings it back off every
    // monitor as it attaches.
    if rivet_platform_windows::focus::keep_offscreen() {
        plan.arguments = without_window_placement(std::mem::take(&mut plan.arguments));
    }
    let app_window = plan
        .arguments
        .iter()
        .any(|argument| argument.starts_with("--app="));
    plan.program = resolve_browser_executable(&plan.program);
    if let (Launch::Installed { keep: true }, Some(root)) = (&launch, &held_root) {
        keep_build_in_background(&options.browser, root);
    }
    // The provider's preferences are written only into a separate profile folder a caller named,
    // before the browser reads them. A browser's own profiles are the person's, and Rivet writes
    // nothing into them.
    if let Some(dir) = request
        .user_data_dir
        .as_deref()
        .filter(|dir| !is_browser_user_data(dir))
    {
        if let Err(error) = rivet_core::credentials::prepare_profile(dir, request.credentials) {
            eprintln!("rivet: {error}");
        }
    }
    let launch_started = launch_clock();
    let existing_windows = if runtime.is_some() && app_window {
        browser_windows(&plan.program).map_err(|error| error.to_string())?
    } else {
        Vec::new()
    };
    // Every browser this launch starts carries the mark of a Rivet launch, which the runtime
    // checks before it changes anything. A person's own browser never has it.
    let mut environment = vec![(rivet_core::LAUNCH_VARIABLE, rivet_core::LAUNCH_VALUE)];
    if app_window && plan.display == DisplayMode::Hidden {
        // The runtime reads this as it attaches and cloaks the window before it is ever shown.
        environment.push((rivet_protocol::window::HIDDEN_START_VARIABLE, "1"));
    }
    // Under a test run the browser's first window shows without taking the foreground.
    let task_id = rivet_platform_windows::start::spawn_browser(
        &plan.program,
        &plan.arguments,
        &environment,
        0,
    )
    .map_err(|error| format!("could not start {}: {error}", plan.program.display()))?;
    // Spike: load the runtime before the browser builds its first window, so window feature
    // answers are in place when the window is made.
    if std::env::var_os("RIVET_SPIKE_EARLY").is_some() {
        if let Some(runtime) = &runtime {
            let _ = inject_runtime(task_id, None, runtime);
        }
    }

    let window = if app_window {
        // Rivet enters only what this launch started, or the Rivet browser this launch was handed
        // to. Anything else may be the person's own browser.
        let ours = |process: u32| {
            runtime.is_none()
                || process_was_launched(process, task_id, launch_started)
                || holder == Some(process)
        };
        // A launch handed to a running Rivet browser exits at once, so the wait ends only when
        // the process that takes the window is gone.
        let mut gone = move || match holder {
            Some(process) => !process_tree_is_alive(process),
            None => !process_tree_is_alive(task_id),
        };
        Some(
            wait_for_new_browser_window(
                &plan.program,
                &existing_windows,
                Duration::from_secs(30),
                &ours,
                &mut gone,
            )
            .map_err(|error| {
                format!("could not identify the launched Rivet browser window: {error}")
            })?,
        )
    } else {
        None
    };

    if let Some(runtime) = &runtime {
        let target_id = window.map_or(task_id, |window| window.process_id);
        inject_runtime(target_id, window.map(|item| item.handle), runtime).map_err(|error| {
            format!("could not load the Rivet runtime into browser task {target_id}: {error}")
        })?;
    }

    let session_id = window
        .map(|window| {
            record_session(
                &options,
                &plan.program,
                &request.url,
                plan.display.as_str(),
                window,
            )
        })
        .transpose()?;

    // A browser that was already running took the window from this launch without the variable,
    // so the session is hidden over the control channel too.
    if let (Some(window), Some(id), DisplayMode::Hidden) = (window, &session_id, plan.display) {
        if runtime.is_some() {
            let mut hide = rivet_protocol::generated::SetVisibility::default();
            hide.set_visibility(rivet_protocol::Visibility::Hidden);
            let request = rivet_protocol::ControlRequest {
                command: Some(rivet_protocol::control_request::Command::SetVisibility(
                    hide,
                )),
                ..Default::default()
            };
            let session = SessionRecord {
                id: id.clone(),
                browser: plan.program.clone(),
                window_handle: window.handle,
                process_id: window.process_id,
                url: String::new(),
                display: "hidden".into(),
            };
            if let Err(error) = send_control(&session, &request) {
                eprintln!("rivet: the hidden window may show: {error}");
            }
        }
    }

    if options.json {
        println!(
            "{}",
            start_json(
                task_id,
                plan.display.as_str(),
                &request.url,
                runtime.is_some(),
                session_id.as_deref(),
                held_version.as_deref(),
            )
        );
    } else {
        println!(
            "started Rivet browser task {} ({}){}",
            task_id,
            plan.display.as_str(),
            session_id.map_or(String::new(), |id| format!(", session {id}"))
        );
    }
    Ok(())
}

/// The provider in the saved setup, the browser's when nothing is saved.
fn saved_credentials() -> rivet_core::CredentialProvider {
    rivet_cli::config::data_root()
        .ok()
        .and_then(|root| rivet_cli::config::load(&root).ok().flatten())
        .map_or_else(Default::default, |saved| saved.credentials)
}

fn parse_credentials(value: &str) -> Result<rivet_core::CredentialProvider, String> {
    rivet_core::CredentialProvider::parse(value)
        .ok_or_else(|| format!("--credentials must be browser or system, not {value:?}"))
}

fn resolve_runtime(explicit: Option<&std::path::Path>) -> Option<PathBuf> {
    if let Some(path) = explicit {
        return Some(path.to_path_buf());
    }
    let executable = env::current_exe().ok()?;
    let sibling = executable.parent()?.join("rivet_runtime_windows.dll");
    sibling.is_file().then_some(sibling)
}

fn parse_start(arguments: Vec<String>) -> Result<StartOptions, String> {
    if arguments.len() < 2 || arguments[0] != "session" || arguments[1] != "start" {
        return Err("expected `session start`".into());
    }
    let mut browser = None;
    let mut url = None;
    let mut user_data_dir = None;
    let mut profile_directory = None;
    let mut display = DisplayMode::Auto;
    let mut runtime = None;
    let mut state = None;
    let mut hold = None;
    let mut credentials = None;
    let mut json = false;
    let mut index = 2;
    while index < arguments.len() {
        match arguments[index].as_str() {
            "--hold" => hold = Some(PathBuf::from(next_value(&arguments, &mut index, "--hold")?)),
            "--credentials" => {
                credentials = Some(parse_credentials(&next_value(
                    &arguments,
                    &mut index,
                    "--credentials",
                )?)?)
            }
            "--browser" => {
                browser = Some(PathBuf::from(next_value(
                    &arguments,
                    &mut index,
                    "--browser",
                )?))
            }
            "--url" => url = Some(next_value(&arguments, &mut index, "--url")?),
            "--user-data-dir" => {
                user_data_dir = Some(PathBuf::from(next_value(
                    &arguments,
                    &mut index,
                    "--user-data-dir",
                )?))
            }
            "--profile-directory" => {
                profile_directory = Some(next_value(&arguments, &mut index, "--profile-directory")?)
            }
            "--display" => {
                display = DisplayMode::parse(&next_value(&arguments, &mut index, "--display")?)
                    .map_err(|error| error.to_string())?
            }
            "--runtime" => {
                runtime = Some(PathBuf::from(next_value(
                    &arguments,
                    &mut index,
                    "--runtime",
                )?))
            }
            "--state" => {
                state = Some(PathBuf::from(next_value(
                    &arguments, &mut index, "--state",
                )?))
            }
            "--json" => json = true,
            option => return Err(format!("unknown option {option:?}")),
        }
        index += 1;
    }
    let browser = browser.ok_or_else(|| "--browser is required".to_owned())?;
    Ok(StartOptions {
        url: match url {
            Some(url) => url,
            None => {
                let exe = env::current_exe()
                    .map_err(|e| format!("could not locate Rivet executable: {e}"))?;
                let directory = exe
                    .parent()
                    .ok_or("Rivet executable has no parent directory")?;
                let directory = if directory.file_name().is_some_and(|name| name == "deps") {
                    directory.parent().unwrap_or(directory)
                } else {
                    directory
                };
                // The runtime replaces this page when the profile's saved space is another one.
                let label = rivet_core::browser_label(&browser).unwrap_or("Browser");
                rivet_core::start_page_url(directory, "Work", label, "Work", rivet_core::WORK_TINT)
            }
        },
        browser,
        user_data_dir,
        profile_directory,
        display,
        runtime,
        state,
        hold,
        credentials,
        json,
    })
}

fn parse_query(arguments: Vec<String>) -> Result<QueryOptions, String> {
    let mut state = None;
    let mut json = false;
    let mut index = 2;
    while index < arguments.len() {
        match arguments[index].as_str() {
            "--state" => {
                state = Some(PathBuf::from(next_value(
                    &arguments, &mut index, "--state",
                )?))
            }
            "--json" => json = true,
            option => return Err(format!("unknown option {option:?}")),
        }
        index += 1;
    }
    Ok(QueryOptions { state, json })
}

fn parse_close(arguments: Vec<String>) -> Result<CloseOptions, String> {
    let mut id = None;
    let mut state = None;
    let mut json = false;
    let mut index = 2;
    while index < arguments.len() {
        match arguments[index].as_str() {
            "--id" => id = Some(next_value(&arguments, &mut index, "--id")?),
            "--state" => {
                state = Some(PathBuf::from(next_value(
                    &arguments, &mut index, "--state",
                )?))
            }
            "--json" => json = true,
            option => return Err(format!("unknown option {option:?}")),
        }
        index += 1;
    }
    Ok(CloseOptions {
        id: id.ok_or_else(|| "--id is required".to_owned())?,
        state,
        json,
    })
}

fn record_session(
    options: &StartOptions,
    browser: &std::path::Path,
    url: &str,
    display: &str,
    window: BrowserWindow,
) -> Result<String, String> {
    let state = state_path(options.state.as_deref())?;
    let mut registry = SessionRegistry::load(&state).map_err(|error| error.to_string())?;
    let created = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| format!("system clock is before the Unix epoch: {error}"))?
        .as_nanos();
    let id = format!("{}-{:x}-{created}", window.process_id, window.handle);
    registry
        .insert(SessionRecord {
            id: id.clone(),
            browser: browser.to_path_buf(),
            window_handle: window.handle,
            process_id: window.process_id,
            url: url.to_owned(),
            display: display.to_owned(),
        })
        .map_err(|error| error.to_string())?;
    registry.save(&state).map_err(|error| error.to_string())?;
    Ok(id)
}

fn run_list(options: QueryOptions) -> Result<(), String> {
    let registry = SessionRegistry::load(&state_path(options.state.as_deref())?)
        .map_err(|error| error.to_string())?;
    let sessions = registry.list().collect::<Vec<_>>();
    if options.json {
        println!(
            "{}",
            serde_json::to_string(&sessions).map_err(|error| error.to_string())?
        );
    } else if sessions.is_empty() {
        println!("no Rivet sessions");
    } else {
        for session in sessions {
            println!("{}  {}  {}", session.id, session.process_id, session.url);
        }
    }
    Ok(())
}

/// What `rivet session mini-window` was asked to do.
#[derive(Debug, PartialEq, Eq)]
struct MiniWindowOptions {
    id: String,
    state: Option<PathBuf>,
    command: rivet_protocol::window::MiniWindowCommand,
}

fn parse_mini_window(arguments: Vec<String>) -> Result<MiniWindowOptions, String> {
    let mut id = None;
    let mut state = None;
    let mut words = Vec::new();
    let mut index = 2;
    while index < arguments.len() {
        match arguments[index].as_str() {
            "--id" => id = Some(next_value(&arguments, &mut index, "--id")?),
            "--state" => {
                state = Some(PathBuf::from(next_value(
                    &arguments, &mut index, "--state",
                )?))
            }
            option if option.starts_with("--") => return Err(format!("unknown option {option:?}")),
            word => words.push(word.to_owned()),
        }
        index += 1;
    }
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    Ok(MiniWindowOptions {
        id: id.ok_or_else(|| "--id is required".to_owned())?,
        state,
        command: rivet_protocol::window::MiniWindowCommand::parse(&words)?,
    })
}

/// Sends a Mini Window command to the window of one Rivet session, the same command the window's
/// own buttons run.
fn run_mini_window(options: MiniWindowOptions) -> Result<(), String> {
    let registry = SessionRegistry::load(&state_path(options.state.as_deref())?)
        .map_err(|error| error.to_string())?;
    let session = registry
        .list()
        .find(|session| session.id == options.id)
        .ok_or_else(|| format!("Rivet session {:?} does not exist", options.id))?;
    let (wparam, lparam) = options.command.encode();
    post_window_command(
        &session.browser,
        BrowserWindow {
            handle: session.window_handle,
            process_id: session.process_id,
        },
        rivet_protocol::window::MINI_WINDOW_MESSAGE,
        wparam,
        lparam,
    )
    .map_err(|error| error.to_string())
}

/// Sends a link into the window of one Rivet session. The window routes it by its link rules,
/// exactly as it routes a link a page opened in a new window.
fn run_open(options: links::OpenOptions) -> Result<(), String> {
    let registry = SessionRegistry::load(&state_path(options.state.as_deref())?)
        .map_err(|error| error.to_string())?;
    let session = registry
        .list()
        .find(|session| session.id == options.id)
        .ok_or_else(|| format!("Rivet session {:?} does not exist", options.id))?;
    let bytes = rivet_protocol::window::encode_open_link(&options.url)?;
    rivet_platform_windows::send_window_data(
        &session.browser,
        BrowserWindow {
            handle: session.window_handle,
            process_id: session.process_id,
        },
        rivet_protocol::window::OPEN_LINK_DATA,
        &bytes,
    )
    .map_err(|error| error.to_string())
}

/// The session a control command names, or the only one there is.
fn control_session(
    id: Option<&str>,
    state: Option<&std::path::Path>,
) -> Result<SessionRecord, String> {
    let registry = SessionRegistry::load(&state_path(state)?).map_err(|error| error.to_string())?;
    let mut sessions = registry.list();
    match id {
        Some(id) => sessions
            .find(|session| session.id == id)
            .cloned()
            .ok_or_else(|| format!("Rivet session {id:?} does not exist")),
        None => match (sessions.next(), sessions.next()) {
            (Some(only), None) => Ok(only.clone()),
            (None, _) => {
                Err("there is no Rivet session; start one with `rivet session start`".into())
            }
            _ => Err("there is more than one Rivet session; pass --id <session>".into()),
        },
    }
}

/// Sends one control command to its session's window and returns what to print.
fn send_control(
    session: &SessionRecord,
    request: &rivet_protocol::ControlRequest,
) -> Result<rivet_protocol::ControlResponse, String> {
    let window = BrowserWindow {
        handle: session.window_handle,
        process_id: session.process_id,
    };
    if !browser_windows(&session.browser)
        .map_err(|error| error.to_string())?
        .contains(&window)
    {
        return Err(format!(
            "the window of Rivet session {} is gone; close the session",
            session.id
        ));
    }
    let mut pipe = rivet_platform_windows::control::connect(window, Duration::from_secs(10))?;
    rivet_protocol::channel::call(&mut pipe, request).map_err(|error| error.to_string())
}

fn run_control(options: rivet_cli::control::ControlOptions) -> Result<String, String> {
    let session = control_session(options.id.as_deref(), options.state.as_deref())?;
    let response = send_control(&session, &options.request)?;
    rivet_cli::control::render(&response, options.json, options.out.as_deref())
}

fn run_close(options: CloseOptions) -> Result<(), String> {
    let state = state_path(options.state.as_deref())?;
    let mut registry = SessionRegistry::load(&state).map_err(|error| error.to_string())?;
    let session = registry
        .remove(&options.id)
        .ok_or_else(|| format!("Rivet session {:?} does not exist", options.id))?;
    close_browser_window(
        &session.browser,
        BrowserWindow {
            handle: session.window_handle,
            process_id: session.process_id,
        },
    )
    .map_err(|error| error.to_string())?;
    registry.save(&state).map_err(|error| error.to_string())?;
    if options.json {
        println!("{}", close_json(&session.id));
    } else {
        println!("closed Rivet session {}", session.id);
    }
    Ok(())
}

fn state_path(override_path: Option<&std::path::Path>) -> Result<PathBuf, String> {
    if let Some(path) = override_path {
        return Ok(path.to_path_buf());
    }
    rivet_core::paths::Layout::current()
        .map(|layout| layout.sessions_file())
        .ok_or_else(|| {
            "the local application data folder is unknown; pass --state <path>".to_owned()
        })
}

/// Moves files older builds left elsewhere into the layout and removes what is past its limit.
/// A move that fails because a file is open is tried again on the next start.
fn tidy_files() {
    let Some(local) = rivet_core::paths::data_home() else {
        return;
    };
    rivet_core::paths::migrate(&local);
    rivet_core::paths::prune(&rivet_core::paths::Layout::under(&local), SystemTime::now());
}

fn next_value(arguments: &[String], index: &mut usize, option: &str) -> Result<String, String> {
    *index += 1;
    arguments
        .get(*index)
        .cloned()
        .ok_or_else(|| format!("{option} needs a value"))
}

fn start_json(
    pid: u32,
    display: &str,
    url: &str,
    runtime_loaded: bool,
    session_id: Option<&str>,
    held_version: Option<&str>,
) -> String {
    serde_json::json!({
        "pid": pid,
        "display": display,
        "url": url,
        "runtime_loaded": runtime_loaded,
        "session_id": session_id,
        "held_version": held_version,
    })
    .to_string()
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

/// Whether a held copy of a browser may open this user data folder: only a separate folder a
/// caller named, such as a test profile. A held copy is older than the installed build, so on the
/// browser's own profiles it would meet data a newer build wrote, which Chromium treats as a
/// downgrade.
fn held_may_open(user_data: Option<&std::path::Path>) -> bool {
    user_data.is_some_and(|folder| !is_browser_user_data(folder))
}

/// Copies the build that just proved itself, without delaying the window that opens from it.
fn keep_build_in_background(browser: &std::path::Path, root: &std::path::Path) {
    let Ok(rivet) = env::current_exe() else {
        return;
    };
    let _ = rivet_platform_windows::background::hidden(&mut Command::new(rivet))
        .args(["hold", "refresh", "--browser"])
        .arg(browser)
        .arg("--hold")
        .arg(root)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
}

fn run_hold_refresh(arguments: Vec<String>) -> Result<(), String> {
    let mut browser = None;
    let mut root = None;
    let mut index = 2;
    while index < arguments.len() {
        match arguments[index].as_str() {
            "--browser" => {
                browser = Some(PathBuf::from(next_value(
                    &arguments,
                    &mut index,
                    "--browser",
                )?))
            }
            "--hold" => root = Some(PathBuf::from(next_value(&arguments, &mut index, "--hold")?)),
            option => return Err(format!("unknown option {option:?}")),
        }
        index += 1;
    }
    let browser = browser.ok_or("--browser is required")?;
    let root = root
        .or_else(hold::default_root)
        .ok_or("could not find the local application data folder")?;
    match hold::refresh(&browser, &root)? {
        Some(version) => println!("held {}", hold::format_version(version)),
        None => println!("nothing to hold"),
    }
    Ok(())
}

fn close_json(id: &str) -> String {
    serde_json::json!({ "closed": id }).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fr9_cli_names_a_session_and_a_mini_window_command() {
        use rivet_protocol::window::{Edge, MiniWindowCommand};
        let words = |words: &[&str]| {
            words
                .iter()
                .map(|word| (*word).to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            parse_mini_window(words(&[
                "session",
                "mini-window",
                "--id",
                "s1",
                "return",
                "left"
            ])),
            Ok(MiniWindowOptions {
                id: "s1".into(),
                state: None,
                command: MiniWindowCommand::Return(Edge::Left)
            })
        );
        assert_eq!(
            parse_mini_window(words(&["session", "mini-window", "pop-out", "--id", "s2"]))
                .map(|options| options.command),
            Ok(MiniWindowCommand::PopOut)
        );
        assert!(
            parse_mini_window(words(&["session", "mini-window", "close"])).is_err(),
            "the session is required"
        );
        assert!(
            parse_mini_window(words(&["session", "mini-window", "--id", "s1"])).is_err(),
            "a command is required"
        );
    }

    #[test]
    fn fr1_setup_without_options_opens_the_window() {
        assert_eq!(parse_setup(&[]), Ok(SetupRequest::Window));
    }

    #[test]
    fn fr1_setup_chooses_a_browser_and_profile_without_a_window() {
        let words = |words: &[&str]| {
            words
                .iter()
                .map(|word| (*word).to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            parse_setup(&words(&[
                "--browser",
                r"C:\B\chrome.exe",
                "--profile",
                "Work",
                "--json"
            ])),
            Ok(SetupRequest::Choose {
                browser: PathBuf::from(r"C:\B\chrome.exe"),
                profile: Some("Work".into()),
                credentials: Default::default(),
                new_space: None,
                json: true
            })
        );
        assert_eq!(
            parse_setup(&words(&["--browser", r"C:\B\chrome.exe"])),
            Ok(SetupRequest::Choose {
                browser: PathBuf::from(r"C:\B\chrome.exe"),
                profile: None,
                credentials: Default::default(),
                new_space: None,
                json: false
            }),
            "without a profile the setup takes the one the browser opened last"
        );
        assert_eq!(
            parse_setup(&words(&["--browser", "b.exe", "--credentials", "system"])),
            Ok(SetupRequest::Choose {
                browser: PathBuf::from("b.exe"),
                profile: None,
                credentials: rivet_core::CredentialProvider::System,
                new_space: None,
                json: false
            })
        );
        assert!(parse_setup(&words(&["--browser", "b.exe", "--credentials", "vault"])).is_err());
        assert_eq!(
            parse_setup(&words(&["--list", "--json"])),
            Ok(SetupRequest::List { json: true })
        );
        assert!(parse_setup(&words(&["--profile", "Work"])).is_err());
        assert!(parse_setup(&words(&["--list", "--browser", "x"])).is_err());
        assert!(parse_setup(&words(&["--nope"])).is_err());
    }

    #[test]
    fn fr3_setup_for_a_new_space_opens_the_same_window_or_makes_the_same_choice() {
        let words = |words: &[&str]| {
            words
                .iter()
                .map(|word| (*word).to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            parse_setup(&words(&["--new-space", "12-3"])),
            Ok(SetupRequest::NewSpaceWindow {
                request: "12-3".into()
            })
        );
        assert_eq!(
            parse_setup(&words(&[
                "--new-space",
                "12-3",
                "--browser",
                r"C:\B\chrome.exe",
                "--profile",
                "Lab"
            ])),
            Ok(SetupRequest::Choose {
                browser: PathBuf::from(r"C:\B\chrome.exe"),
                profile: Some("Lab".into()),
                credentials: Default::default(),
                new_space: Some("12-3".into()),
                json: false
            })
        );
        assert!(parse_setup(&words(&["--new-space"])).is_err());
        assert!(parse_setup(&words(&["--new-space", r"..\setup"])).is_err());
        assert!(parse_setup(&words(&["--list", "--new-space", "1"])).is_err());
    }

    #[test]
    fn fr1_setup_refuses_a_file_that_is_not_a_chromium_browser() {
        let error = run_setup(&[
            "--browser".to_owned(),
            r"C:\Windows\System32\notepad.exe".to_owned(),
        ])
        .unwrap_err();
        assert!(error.contains("notepad.exe"), "{error}");
    }

    #[test]
    fn nfr6_builds_commands_name_what_they_need() {
        let run_words = |words: &[&str]| run(words.iter().map(|word| (*word).to_owned()));
        assert!(run_words(&["builds", "apply"])
            .unwrap_err()
            .contains("usage"));
        assert!(run_words(&["builds", "update", "--nope"])
            .unwrap_err()
            .contains("usage"));
        assert!(run_words(&["builds", "apply", "no-such-file"])
            .unwrap_err()
            .contains("no-such-file"));
        assert!(run_words(&["builds", "make"])
            .unwrap_err()
            .contains("usage"));
        assert!(run_words(&["builds", "make", "--module", "chrome.dll"])
            .unwrap_err()
            .contains("usage"));
        // A program Rivet does not integrate with has no build to make a row for.
        assert!(run_words(&["builds", "make", "--browser", "other.exe"])
            .unwrap_err()
            .contains("other.exe"));
    }

    #[test]
    fn fr3_session_start_defaults_to_local_page() {
        let options = parse_start(vec![
            "session".into(),
            "start".into(),
            "--browser".into(),
            "chrome.exe".into(),
        ])
        .unwrap();
        assert!(options.url.starts_with("file:///"));
        assert!(options.url.ends_with(
            "/start.html?space=Work&browser=Chrome&profile=Work&tint=d08a52&accent=9a5424"
        ));
        // A Windows path only names its file on Windows.
        #[cfg(windows)]
        {
            let whale = parse_start(vec![
                "session".into(),
                "start".into(),
                "--browser".into(),
                r"C:\Naver\whale.exe".into(),
            ])
            .unwrap();
            assert!(
                whale.url.contains("&browser=Whale&"),
                "the page names the browser it opens in"
            );
        }
        assert!(build_launch_plan(&LaunchRequest {
            browser: options.browser,
            url: options.url,
            user_data_dir: None,
            profile_directory: None,
            display: DisplayMode::Visible,
            credentials: Default::default(),
        })
        .is_ok());
    }

    #[test]
    fn fr4_parses_machine_readable_hidden_start() {
        let options = parse_start(vec![
            "session".into(),
            "start".into(),
            "--browser".into(),
            "C:/Chrome/chrome.exe".into(),
            "--url".into(),
            "https://example.test/".into(),
            "--display".into(),
            "hidden".into(),
            "--runtime".into(),
            "C:/Rivet/rivet-runtime-windows.dll".into(),
            "--json".into(),
        ])
        .unwrap();
        assert_eq!(options.display, DisplayMode::Hidden);
        assert_eq!(
            options.runtime,
            Some(PathBuf::from("C:/Rivet/rivet-runtime-windows.dll"))
        );
        assert!(options.json);
    }

    #[test]
    fn fr4_requires_an_explicit_browser_path() {
        let error = parse_start(vec![
            "session".into(),
            "start".into(),
            "--url".into(),
            "https://example.test/".into(),
        ])
        .unwrap_err();
        assert_eq!(error, "--browser is required");
    }

    #[test]
    fn fr1_parses_session_close_without_a_browser_guess() {
        let options = parse_close(vec![
            "session".into(),
            "close".into(),
            "--id".into(),
            "123-abc".into(),
            "--state".into(),
            "C:/Rivet/sessions.json".into(),
            "--json".into(),
        ])
        .unwrap();
        assert_eq!(options.id, "123-abc");
        assert_eq!(options.state, Some(PathBuf::from("C:/Rivet/sessions.json")));
        assert!(options.json);
    }

    #[test]
    fn nfr6_session_output_names_the_held_build() {
        let parsed: serde_json::Value = serde_json::from_str(&start_json(
            1,
            "visible",
            "u",
            true,
            None,
            Some("156.0.8078.74"),
        ))
        .unwrap();
        assert_eq!(parsed["held_version"], "156.0.8078.74");
    }

    #[test]
    fn nfr6_a_held_build_never_gets_the_browsers_own_profile() {
        let own =
            rivet_core::paths::browser_user_data_under(std::path::Path::new("C:/Data"), "chrome");
        assert!(!held_may_open(own.as_deref()));
        assert!(!held_may_open(None));
        assert!(
            held_may_open(Some(std::path::Path::new("D:/Runs/profiles/chrome-tabs"))),
            "a test's own profile folder"
        );
    }

    #[test]
    fn fr1_session_start_takes_the_profile_folder_of_the_browsers_own_profiles() {
        let options = parse_start(
            [
                "session",
                "start",
                "--browser",
                "C:/Chrome/chrome.exe",
                "--profile-directory",
                "Profile 2",
                "--url",
                "https://example.test/",
            ]
            .map(str::to_owned)
            .to_vec(),
        )
        .unwrap();
        assert_eq!(options.profile_directory.as_deref(), Some("Profile 2"));
        assert_eq!(
            options.user_data_dir, None,
            "the browser's own folder is resolved later"
        );
    }

    #[test]
    fn nfr6_parses_the_hold_folder() {
        let options = parse_start(
            [
                "session",
                "start",
                "--browser",
                "C:/B/chrome.exe",
                "--url",
                "about:blank",
                "--hold",
                "C:/H",
            ]
            .map(str::to_owned)
            .to_vec(),
        )
        .unwrap();
        assert_eq!(options.hold, Some(PathBuf::from("C:/H")));
    }

    #[test]
    fn fr4_json_output_escapes_control_characters() {
        let url = "https://example.test/\"a\"\nb\t\u{1}";
        let parsed: serde_json::Value = serde_json::from_str(&start_json(
            7,
            "visible",
            url,
            true,
            Some("id\n\"x\""),
            None,
        ))
        .unwrap();
        assert_eq!(parsed["url"], url);
        assert_eq!(parsed["session_id"], "id\n\"x\"");
        assert_eq!(parsed["pid"], 7);
        let parsed: serde_json::Value = serde_json::from_str(&close_json("a\nb\"c")).unwrap();
        assert_eq!(parsed["closed"], "a\nb\"c");
        let none: serde_json::Value =
            serde_json::from_str(&start_json(1, "hidden", "u", false, None, None)).unwrap();
        assert!(none["session_id"].is_null());
    }

    #[test]
    fn fr2_explicit_runtime_wins_over_an_installed_sibling() {
        let runtime = resolve_runtime(Some(std::path::Path::new("C:/Rivet/custom-runtime.dll")));
        assert_eq!(runtime, Some(PathBuf::from("C:/Rivet/custom-runtime.dll")));
    }
}
