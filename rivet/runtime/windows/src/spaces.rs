//! The spaces of one browser window and the tabs each of them keeps.
//!
//! A window shows the tabs of one space. Leaving a space stores its tabs here, and coming back
//! restores them. The store lives in memory while the window does, and a copy in a Rivet-owned file
//! outlives the browser, so a restart or an update of the browser brings the spaces back.
//!
//! The file holds names, colours, addresses and titles only. Passwords, cookies and anything else
//! the browser keeps for a profile stay in the browser's own profile folder.

/// A tab as a space remembers it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedTab {
    pub url: String,
    /// Kept with the address so a space can list its tabs without loading them.
    #[allow(dead_code)]
    pub title: String,
    pub active: bool,
    /// The tab group the tab was in. Tabs with the same `key` were one group.
    pub group: Option<SavedGroup>,
}

/// A tab group as a space remembers it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedGroup {
    /// Names the group among the tabs of one space, as hex of the browser's id.
    pub key: String,
    pub title: String,
    /// The browser's colour number for the group.
    pub color: i32,
    pub collapsed: bool,
}

/// A Chromium browser a space can be based on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrowserKind {
    Chrome,
    Edge,
    Whale,
    Brave,
    Samsung,
}

impl BrowserKind {
    pub const ALL: [Self; 5] = [
        Self::Chrome,
        Self::Edge,
        Self::Whale,
        Self::Brave,
        Self::Samsung,
    ];

    /// The name the file keeps. It is also the key Rivet's paths know the browser's own user data
    /// folder by.
    pub fn key(self) -> &'static str {
        match self {
            Self::Chrome => "chrome",
            Self::Edge => "edge",
            Self::Whale => "whale",
            Self::Brave => "brave",
            Self::Samsung => "samsung",
        }
    }

    /// The name the appbar shows.
    pub fn label(self) -> &'static str {
        match self {
            Self::Chrome => "Chrome",
            Self::Edge => "Edge",
            Self::Whale => "Whale",
            Self::Brave => "Brave",
            Self::Samsung => "Samsung",
        }
    }

    /// The program name, which is also the App Paths name the browser's installer registers.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn executable(self) -> &'static str {
        match self {
            Self::Chrome => "chrome.exe",
            Self::Edge => "msedge.exe",
            Self::Whale => "whale.exe",
            Self::Brave => "brave.exe",
            Self::Samsung => "samsunginternet.exe",
        }
    }

    /// The folder the browser's installer puts the program in, below Program Files or the local
    /// application data folder. Used when the installer registered no App Paths entry, so a
    /// browser the setup found where it is installed can still be opened.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn install_folder(self) -> [&'static str; 3] {
        match self {
            Self::Chrome => ["Google", "Chrome", "Application"],
            Self::Edge => ["Microsoft", "Edge", "Application"],
            Self::Whale => ["Naver", "Naver Whale", "Application"],
            Self::Brave => ["BraveSoftware", "Brave-Browser", "Application"],
            Self::Samsung => ["Samsung", "Internet", "Application"],
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.key() == key)
    }

    /// The browser a program path is, or `None` for one a space cannot be based on.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn from_program(path: &str) -> Option<Self> {
        let name = path.rsplit(['\\', '/']).next()?.to_ascii_lowercase();
        Self::ALL.into_iter().find(|kind| kind.executable() == name)
    }
}

/// What a space is called, how it is coloured and which browser and profile it opens in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpaceInfo {
    pub name: String,
    pub tint: u32,
    pub browser: BrowserKind,
    /// The browser's own profile the space opens, by its folder in the browser's user data, such
    /// as `Default` or `Profile 2`.
    pub profile: String,
}

impl SpaceInfo {
    #[cfg(test)]
    /// The badge text, such as `Edge · Lab`.
    pub fn badge(&self) -> String {
        self.badge_named(&self.profile)
    }

    /// The badge with `profile_name`, the name the browser shows for the space's profile folder.
    pub fn badge_named(&self, profile_name: &str) -> String {
        format!("{} \u{b7} {}", self.browser.label(), profile_name)
    }

    #[cfg(test)]
    /// The colour of the window's ground in this space.
    pub fn frame(&self) -> u32 {
        rivet_core::space_frame(self.tint)
    }

    #[cfg(test)]
    /// The strong colour of marks and active controls in this space.
    pub fn accent(&self) -> u32 {
        rivet_core::space_accent(self.tint)
    }
}

/// Whether the tabs a window shows are all start pages and any of them was made for something else
/// than `start`, the start page of the window's space.
pub fn start_pages_stale(urls: &[&str], start: &str) -> bool {
    let query = |url: &'_ str| url.split_once('?').map(|(_, query)| query.to_owned());
    !urls.is_empty()
        && urls.iter().all(|url| is_start_page(url))
        && urls.iter().any(|url| query(url) != query(start))
}

/// A switch to a space that lives in another browser.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HandOver {
    pub browser: BrowserKind,
    /// The other browser's own user data folder.
    pub user_data_dir: std::path::PathBuf,
    /// The space's profile folder inside it.
    pub profile_directory: String,
}

/// Whether showing `target` needs another browser than `current`, the browser of this window.
/// A window whose browser is not one a space can be based on (`None`) never hands over. Spaces of
/// the same browser switch inside the window. `data_root` is the folder the `paths` module puts
/// every browser's user data folder below.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn hand_over(
    target: &SpaceInfo,
    current: Option<BrowserKind>,
    data_root: &std::path::Path,
) -> Option<HandOver> {
    let current = current?;
    if target.browser == current {
        return None;
    }
    Some(HandOver {
        browser: target.browser,
        user_data_dir: rivet_core::paths::browser_user_data_under(data_root, target.browser.key())?,
        profile_directory: profile_directory(&target.profile),
    })
}

/// The profile folder a space's profile names, or the first profile for one that is not a plain
/// folder name, so a profile can never point outside the browser's user data folder.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn profile_directory(profile: &str) -> String {
    let profile = profile.trim();
    if rivet_core::browser_profiles::is_profile_directory(profile) {
        profile.to_owned()
    } else {
        DEFAULT_PROFILE.to_owned()
    }
}

/// The arguments of `rivet session start` for a hand-over.
pub fn start_arguments(
    hand_over: &HandOver,
    browser: &std::path::Path,
    runtime: Option<&std::path::Path>,
    url: &str,
) -> Vec<String> {
    let mut arguments: Vec<String> = ["session", "start", "--browser"].map(String::from).into();
    arguments.push(browser.to_string_lossy().into_owned());
    arguments.push("--user-data-dir".into());
    arguments.push(hand_over.user_data_dir.to_string_lossy().into_owned());
    arguments.push("--profile-directory".into());
    arguments.push(hand_over.profile_directory.clone());
    if let Some(runtime) = runtime {
        arguments.push("--runtime".into());
        arguments.push(runtime.to_string_lossy().into_owned());
    }
    arguments.push("--url".into());
    arguments.push(url.into());
    arguments
}

/// What a switch to a space of another browser does. A window that already runs the profile is
/// brought forward and nothing starts; otherwise a new session starts. The window switched from is
/// never closed and keeps its own current space.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Show {
    BringForward,
    Start,
}

pub fn show_for(running: bool) -> Show {
    if running {
        Show::BringForward
    } else {
        Show::Start
    }
}

/// A top-level window of a browser process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub window: isize,
    /// Shown or minimised, so not a hidden helper window.
    pub shown: bool,
    /// Owned by another window, such as a popup.
    pub owned: bool,
}

/// The window to bring forward among a process's windows given topmost first: the first browser
/// window that is shown and not an owned popup.
pub fn pick_window(windows: &[Candidate]) -> Option<isize> {
    windows
        .iter()
        .find(|candidate| candidate.shown && !candidate.owned)
        .map(|candidate| candidate.window)
}

/// Whether the launcher got the other browser's window up. A browser the runtime cannot attach to
/// yet still opens, without the Rivet frame, and that counts as started.
pub fn handover_started(success: bool, stderr: &str) -> bool {
    success || stderr.contains("could not load the Rivet runtime")
}

/// The most spaces the footer has room for.
pub const MAX_SPACES: usize = 6;

pub const TINTS: [u32; MAX_SPACES] = [0xd08a52, 0x5b8bab, 0xc0577f, 0x6a9f58, 0x8a6fc4, 0xc9a227];

/// The profile a space opens in when nothing chose another: the browser's first profile folder.
pub const DEFAULT_PROFILE: &str = rivet_core::browser_profiles::FIRST_PROFILE;

/// The longest space name, in characters.
pub const MAX_NAME: usize = 32;

/// What the setup saved: the browser it opens and the folder of the browser's profile it opens.
/// The setup window opened for a new space leaves its choice in the same format.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetupChoice {
    /// `None` for a browser no space can be based on.
    pub browser: Option<BrowserKind>,
    pub profile: Option<String>,
    /// The name the person chose for the profile or the browser showed for it.
    pub profile_name: Option<String>,
}

/// Reads the setup file's text. `None` when it is not a setup at all.
pub fn setup_choice(text: &str) -> Option<SetupChoice> {
    let root = json::parse(text)?;
    let browser = root
        .get("browser")
        .and_then(|browser| browser.as_str())
        .and_then(BrowserKind::from_program);
    let text_of = |key: &str| {
        root.get(key)
            .and_then(|value| value.as_str())
            .map(str::trim)
            .filter(|value| !value.is_empty() && value.len() <= MAX_TEXT)
            .map(str::to_owned)
    };
    Some(SetupChoice {
        browser,
        profile: text_of("profile"),
        profile_name: text_of("profile_name"),
    })
}

/// What a finished setup for a new space comes to in `spaces`: the index of the space it added,
/// or `None` when the setup window was closed and left nothing (`left` is `None`), or left
/// something that is not a choice. Only a finished choice ever adds a space.
pub fn finished_new_space(spaces: &mut Spaces, left: Option<&str>) -> Option<usize> {
    let choice = setup_choice(left?)?;
    spaces.add_chosen(&choice)
}

/// The launcher program and its arguments that open the setup window for a new space. It is the
/// installed `rivet-launcher.exe` beside the runtime, the program a first run shows that window
/// from. `request` names the file the launcher leaves the choice in.
pub fn new_space_launch(
    runtime_directory: &std::path::Path,
    request: &str,
) -> (std::path::PathBuf, Vec<String>) {
    (
        runtime_directory.join("rivet-launcher.exe"),
        vec!["--new-space".to_owned(), request.to_owned()],
    )
}

#[derive(Clone, Debug)]
pub struct Spaces {
    list: Vec<SpaceInfo>,
    current: usize,
    /// The tabs of every space but the current one, in the same order as `list`.
    saved: Vec<Vec<SavedTab>>,
}

impl Spaces {
    /// The spaces of a window that has none saved: one space, in the first colour, named after
    /// its profile. There are no sample spaces. The window shows this space, so the window's own
    /// browser and profile folder come first; the setup's choice fills in what the window cannot
    /// say, which is the same choice for a window the setup opened.
    pub fn fresh(
        window: Option<BrowserKind>,
        window_profile: Option<String>,
        setup: Option<SetupChoice>,
    ) -> Self {
        let (setup_browser, setup_profile) =
            setup.map_or((None, None), |setup| (setup.browser, setup.profile));
        let browser = window.or(setup_browser).unwrap_or(BrowserKind::Chrome);
        let profile = window_profile
            .or(setup_profile)
            .unwrap_or_else(|| DEFAULT_PROFILE.to_owned());
        let name: String = profile.trim().chars().take(MAX_NAME).collect();
        Self {
            list: vec![SpaceInfo {
                name: name.trim().to_owned(),
                tint: TINTS[0],
                browser,
                profile,
            }],
            current: 0,
            saved: vec![Vec::new()],
        }
    }

    /// The three sample spaces earlier builds started every window with. Only a version 1 file
    /// that still holds them moves to these; a new window starts with `fresh` instead.
    fn sample() -> Self {
        let space = |name: &str, tint: u32, browser: BrowserKind, profile: &str| SpaceInfo {
            name: name.into(),
            tint,
            browser,
            profile: profile.into(),
        };
        Self {
            list: vec![
                space("Work", TINTS[0], BrowserKind::Chrome, "Work"),
                space("Research", TINTS[1], BrowserKind::Edge, "Lab"),
                space("Personal", TINTS[2], BrowserKind::Whale, "Personal"),
            ],
            current: 0,
            saved: vec![Vec::new(); 3],
        }
    }

    pub fn list(&self) -> &[SpaceInfo] {
        &self.list
    }

    /// A window shows its current space, so that space is based on the window's browser whatever
    /// the defaults or an older file say. `None` is a browser no space can be based on.
    pub fn adopt_browser(&mut self, window: Option<BrowserKind>) {
        if let Some(browser) = window {
            self.list[self.current].browser = browser;
        }
    }

    pub fn current(&self) -> usize {
        self.current
    }

    /// Changes what space `index` is called, how it is coloured or where it opens. False when there
    /// is no such space.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn edit(&mut self, index: usize, edit: impl FnOnce(&mut SpaceInfo)) -> bool {
        match self.list.get_mut(index) {
            Some(space) => {
                edit(space);
                true
            }
            None => false,
        }
    }

    pub fn can_add(&self) -> bool {
        self.list.len() < MAX_SPACES
    }

    /// Adds an empty space after the others in the browser and profile that the setup window
    /// opened for a new space chose, and returns its index. Nothing is taken from the space shown
    /// now. The space is named after its profile and gets a colour no other space has. A choice
    /// of a browser no space can be based on, or without a plain profile folder, makes no space,
    /// and neither does a full footer: nothing is ever recorded as another browser than the one
    /// chosen. The space does not become current here: showing it is a switch like any other.
    pub fn add_chosen(&mut self, choice: &SetupChoice) -> Option<usize> {
        if !self.can_add() {
            return None;
        }
        let browser = choice.browser?;
        let profile = choice
            .profile
            .as_deref()
            .map(str::trim)
            .filter(|profile| rivet_core::browser_profiles::is_profile_directory(profile))?
            .to_owned();
        let index = self.list.len();
        let taken = |name: &str| {
            self.list
                .iter()
                .any(|space| space.name.eq_ignore_ascii_case(name))
        };
        let shown = choice.profile_name.as_deref().unwrap_or(&profile);
        let base: String = shown.trim().chars().take(MAX_NAME).collect();
        let base = base.trim().to_owned();
        let name = std::iter::once(base.clone())
            .chain((2..).map(|n| {
                let suffix = format!(" {n}");
                let room = MAX_NAME.saturating_sub(suffix.chars().count());
                let stem: String = base.chars().take(room).collect();
                format!("{}{suffix}", stem.trim_end())
            }))
            .find(|name| !name.trim().is_empty() && !taken(name.as_str()))
            .unwrap_or_default();
        let tint = TINTS
            .into_iter()
            .find(|tint| self.list.iter().all(|space| space.tint != *tint))
            .unwrap_or(TINTS[index]);
        self.list.push(SpaceInfo {
            name,
            tint,
            browser,
            profile,
        });
        self.saved.push(Vec::new());
        Some(index)
    }

    /// Makes `index` the current space. `open` are the tabs the window shows now, which this
    /// space keeps. Returns the tabs to show instead: the ones the target kept, or one start page
    /// at `start_url` for a space that has none. Returns `None` when there is nothing to switch.
    pub fn switch_to(
        &mut self,
        index: usize,
        open: Vec<SavedTab>,
        start_url: &str,
    ) -> Option<Vec<SavedTab>> {
        if index >= self.list.len() || index == self.current {
            return None;
        }
        self.saved[self.current] = open;
        self.current = index;
        let mut tabs = std::mem::take(&mut self.saved[index]);
        if tabs.is_empty() {
            tabs.push(SavedTab {
                url: start_url.into(),
                title: String::new(),
                active: true,
                group: None,
            });
        }
        if !tabs.iter().any(|tab| tab.active) {
            tabs[0].active = true;
        }
        Some(tabs)
    }
}

/// Whether a tab shows nothing of the user's own: no address yet, a new tab page or a Rivet start
/// page. A window that shows only such tabs may be given the tabs of the saved spaces.
pub fn is_blank_tab(url: &str) -> bool {
    url.is_empty()
        || url == "about:blank"
        || url.starts_with("chrome://newtab")
        || url.starts_with("chrome-search://")
        || is_start_page(url)
}

/// Whether `url` is a Rivet start page, whichever space and browser it was made for.
pub fn is_start_page(url: &str) -> bool {
    url.starts_with("file:") && url.contains("/start.html?space=")
}

/// The address to open for a saved tab: a start page always opens as the current space's, so an
/// older one takes the space's name, browser and colours.
pub fn restored_url<'a>(url: &'a str, start: &'a str) -> &'a str {
    if is_start_page(url) {
        start
    } else {
        url
    }
}

/// The tabs of one space kept in the file, at most.
const MAX_STORED_TABS: usize = 500;
/// The longest address or title the file keeps.
const MAX_TEXT: usize = 4096;
/// The file format version. A file of an unknown version is ignored rather than guessed at.
/// Version 1 is still read, and its sample spaces get the browsers the samples were given later.
const FORMAT: u64 = 2;

/// What the file holds besides the spaces.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stored {
    pub spaces: Spaces,
    /// The appbar width in device-independent pixels, as it was saved.
    pub width: i32,
    pub hidden: bool,
}

impl Spaces {
    /// The tabs of the current space as the file held them. The window shows them once, and the
    /// current space keeps no copy afterwards because its tabs are the window's own.
    pub fn take_current_tabs(&mut self) -> Vec<SavedTab> {
        std::mem::take(&mut self.saved[self.current])
    }

    /// The file text for these spaces. `open` are the tabs the window shows now, which belong to
    /// the current space.
    pub fn to_json(
        &self,
        open: &[SavedTab],
        width: i32,
        hidden: bool,
        user_data_dir: &str,
    ) -> String {
        let mut out = String::new();
        out.push_str(&format!(
            "{{\n  \"version\": {FORMAT},\n  \"user_data_dir\": "
        ));
        quote(&mut out, user_data_dir);
        out.push_str(&format!(
            ",\n  \"current\": {},\n  \"appbar\": {{\"width\": {width}, \"hidden\": {hidden}}},\n  \"spaces\": [",
            self.current
        ));
        for (index, info) in self.list.iter().enumerate() {
            out.push_str(if index == 0 { "\n    {" } else { ",\n    {" });
            out.push_str("\"name\": ");
            quote(&mut out, &info.name);
            out.push_str(&format!(
                ", \"tint\": {}, \"browser\": \"{}\", \"profile\": ",
                info.tint,
                info.browser.key()
            ));
            quote(&mut out, &info.profile);
            out.push_str(", \"tabs\": [");
            let tabs: &[SavedTab] = if index == self.current {
                open
            } else {
                &self.saved[index]
            };
            for (n, tab) in tabs.iter().take(MAX_STORED_TABS).enumerate() {
                out.push_str(if n == 0 { "\n      {" } else { ",\n      {" });
                out.push_str("\"url\": ");
                quote(&mut out, &tab.url);
                out.push_str(", \"title\": ");
                quote(&mut out, &tab.title);
                out.push_str(&format!(", \"active\": {}", tab.active));
                if let Some(group) = &tab.group {
                    out.push_str(", \"group\": {\"id\": ");
                    quote(&mut out, &group.key);
                    out.push_str(", \"title\": ");
                    quote(&mut out, &group.title);
                    out.push_str(&format!(
                        ", \"color\": {}, \"collapsed\": {}}}",
                        group.color, group.collapsed
                    ));
                }
                out.push('}');
            }
            out.push_str(if tabs.is_empty() { "]}" } else { "\n    ]}" });
        }
        out.push_str("\n  ]\n}\n");
        out
    }

    /// Reads the file text. Anything that is not a whole, sane file gives `None`, which makes the
    /// window start with the default spaces.
    pub fn from_json(text: &str) -> Option<Stored> {
        let root = json::parse(text)?;
        let version = root.get("version")?.as_u64()?;
        if version != FORMAT && version != 1 {
            return None;
        }
        let items = root.get("spaces")?.as_array()?;
        if items.is_empty() || items.len() > MAX_SPACES {
            return None;
        }
        let current = root.get("current")?.as_u64()? as usize;
        if current >= items.len() {
            return None;
        }
        let mut list = Vec::new();
        let mut saved = Vec::new();
        for item in items {
            let name = item.get("name")?.as_str()?;
            let profile = item.get("profile")?.as_str()?;
            let tint = item.get("tint")?.as_u64()?;
            // Files written before spaces had a browser hold the badge text, such as
            // "Chrome \u{b7} Work", as the profile.
            let (browser, profile) = match item.get("browser") {
                None | Some(json::Json::Null) => (
                    BrowserKind::Chrome,
                    profile.strip_prefix("Chrome \u{b7} ").unwrap_or(profile),
                ),
                Some(browser) => (
                    BrowserKind::from_key(browser.as_str()?).unwrap_or(BrowserKind::Chrome),
                    profile,
                ),
            };
            if name.trim().is_empty()
                || name.len() > MAX_TEXT
                || profile.len() > MAX_TEXT
                || tint > 0xff_ffff
            {
                return None;
            }
            let mut tabs = Vec::new();
            for tab in item.get("tabs")?.as_array()?.iter().take(MAX_STORED_TABS) {
                let url = tab.get("url")?.as_str()?;
                let title = tab.get("title")?.as_str()?;
                if url.len() > MAX_TEXT || title.len() > MAX_TEXT {
                    return None;
                }
                // Files written before groups were kept have no `group`, which is no group.
                let group = match tab.get("group") {
                    None | Some(json::Json::Null) => None,
                    Some(group) => {
                        let (key, name) =
                            (group.get("id")?.as_str()?, group.get("title")?.as_str()?);
                        if key.len() > MAX_TEXT || name.len() > MAX_TEXT {
                            return None;
                        }
                        Some(SavedGroup {
                            key: key.into(),
                            title: name.into(),
                            color: group.get("color")?.as_u64()?.min(i32::MAX as u64) as i32,
                            collapsed: group.get("collapsed")?.as_bool()?,
                        })
                    }
                };
                tabs.push(SavedTab {
                    url: url.into(),
                    title: title.into(),
                    active: tab.get("active")?.as_bool()?,
                    group,
                });
            }
            list.push(SpaceInfo {
                name: name.into(),
                tint: tint as u32,
                browser,
                profile: profile.into(),
            });
            saved.push(tabs);
        }
        let appbar = root.get("appbar")?;
        let width = appbar.get("width")?.as_u64()?.min(i32::MAX as u64) as i32;
        let hidden = appbar.get("hidden")?.as_bool()?;
        let mut spaces = Spaces {
            list,
            current,
            saved,
        };
        if version == 1 {
            spaces.migrate_sample();
        }
        Some(Stored {
            spaces,
            width,
            hidden,
        })
    }

    /// Version 1 files either had no browser at all or were rewritten with every space on Chrome,
    /// so a file holding exactly the old sample spaces Work, Personal and Research on Chrome
    /// never chose those browsers. It moves to the samples as they were later given, Research in
    /// Edge and Personal in Whale, and keeps each space's tabs by name. Any other set of spaces is
    /// the user's own and stays as it was.
    fn migrate_sample(&mut self) {
        let mut names: Vec<&str> = self.list.iter().map(|info| info.name.as_str()).collect();
        names.sort_unstable();
        let is_sample = names == ["Personal", "Research", "Work"]
            && self
                .list
                .iter()
                .all(|info| info.browser == BrowserKind::Chrome);
        if !is_sample {
            return;
        }
        let current_name = self.list[self.current].name.clone();
        let mut migrated = Spaces::sample();
        for index in 0..migrated.list.len() {
            let old = self
                .list
                .iter()
                .position(|old| old.name == migrated.list[index].name)
                .unwrap();
            migrated.saved[index] = std::mem::take(&mut self.saved[old]);
        }
        migrated.current = migrated
            .list
            .iter()
            .position(|info| info.name == current_name)
            .unwrap();
        *self = migrated;
    }
}

impl PartialEq for Spaces {
    fn eq(&self, other: &Self) -> bool {
        self.list == other.list && self.current == other.current && self.saved == other.saved
    }
}
impl Eq for Spaces {}

fn quote(out: &mut String, value: &str) {
    out.push('"');
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

/// Where the file of a browser profile lives: `<key>.json` in the layout's spaces folder, with the
/// key made from the profile's `--user-data-dir`, or `default` when the browser has none.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn store_path(root: &std::path::Path, user_data_dir: Option<&str>) -> std::path::PathBuf {
    let key = match user_data_dir {
        Some(dir) => {
            let normal = dir
                .trim_end_matches(['\\', '/'])
                .replace('/', "\\")
                .to_lowercase();
            let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
            for byte in normal.bytes() {
                hash = (hash ^ byte as u64).wrapping_mul(0x100_0000_01b3);
            }
            format!("{hash:016x}")
        }
        None => "default".into(),
    };
    rivet_core::paths::Layout::under(root)
        .spaces()
        .join(format!("{key}.json"))
}

/// The `--user-data-dir` among a process's arguments.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn user_data_dir_of(args: impl IntoIterator<Item = String>) -> Option<String> {
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        if let Some(value) = arg.strip_prefix("--user-data-dir=") {
            return Some(value.trim_matches('"').to_owned());
        }
        if arg == "--user-data-dir" {
            return args.next();
        }
    }
    None
}

/// `path` with `suffix` added to its file name, such as `p.json` to `p.json.bak`.
fn beside(path: &std::path::Path, suffix: &str) -> std::path::PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(suffix);
    path.with_file_name(name)
}

/// Writes one file whole or not at all: the text goes to a neighbour file first, which then
/// replaces the old one in one step, so a crash leaves the old file or the new one.
fn write_whole(path: &std::path::Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    let temporary = beside(path, ".tmp");
    let mut file = std::fs::File::create(&temporary)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&temporary, path)
}

/// Writes the file whole or not at all, then a copy of it beside it. The browser can be stopped
/// or updated at any moment, and a file damaged by something else can be read back from the copy.
/// The copy is written after the file, so a crash between the two leaves a good file.
pub fn write_atomic(path: &std::path::Path, text: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    write_whole(path, text)?;
    write_whole(&beside(path, ".bak"), text)
}

/// Reads a file `write_atomic` wrote, with `parse`. A neighbour left by a write that was cut short
/// is removed. A file that does not parse is kept aside under another name, and the copy beside it
/// takes its place when that one parses. `None` when neither gives a value.
pub fn read_recovering<T>(path: &std::path::Path, parse: impl Fn(&str) -> Option<T>) -> Option<T> {
    let copy = beside(path, ".bak");
    for leftover in [beside(path, ".tmp"), beside(&copy, ".tmp")] {
        let _ = std::fs::remove_file(leftover);
    }
    match std::fs::read_to_string(path) {
        Ok(text) => {
            if let Some(value) = parse(&text) {
                return Some(value);
            }
            let _ = std::fs::rename(path, beside(path, ".corrupt"));
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => {
            // Unreadable, not missing: keep it aside so the copy can take its place.
            let _ = std::fs::rename(path, beside(path, ".corrupt"));
        }
    }
    let text = std::fs::read_to_string(&copy).ok()?;
    let value = parse(&text)?;
    let _ = write_whole(path, &text);
    Some(value)
}

/// A small JSON reader, enough for the file above.
mod json {
    #[derive(Debug)]
    pub enum Json {
        Null,
        Bool(bool),
        Num(f64),
        Str(String),
        Arr(Vec<Json>),
        Obj(Vec<(String, Json)>),
    }

    impl Json {
        pub fn get(&self, key: &str) -> Option<&Json> {
            match self {
                Json::Obj(fields) => fields.iter().find(|(k, _)| k == key).map(|(_, v)| v),
                _ => None,
            }
        }
        pub fn as_str(&self) -> Option<&str> {
            match self {
                Json::Str(s) => Some(s),
                _ => None,
            }
        }
        pub fn as_bool(&self) -> Option<bool> {
            match self {
                Json::Bool(b) => Some(*b),
                _ => None,
            }
        }
        pub fn as_u64(&self) -> Option<u64> {
            match self {
                Json::Num(n) if *n >= 0.0 && n.fract() == 0.0 && *n < 1e15 => Some(*n as u64),
                _ => None,
            }
        }
        pub fn as_array(&self) -> Option<&[Json]> {
            match self {
                Json::Arr(items) => Some(items),
                _ => None,
            }
        }
    }

    pub fn parse(text: &str) -> Option<Json> {
        let mut reader = Reader {
            bytes: text.as_bytes(),
            at: 0,
        };
        let value = reader.value(0)?;
        reader.space();
        (reader.at == reader.bytes.len()).then_some(value)
    }

    struct Reader<'a> {
        bytes: &'a [u8],
        at: usize,
    }

    impl Reader<'_> {
        fn space(&mut self) {
            while matches!(self.bytes.get(self.at), Some(b' ' | b'\n' | b'\r' | b'\t')) {
                self.at += 1;
            }
        }
        fn eat(&mut self, byte: u8) -> Option<()> {
            self.space();
            (self.bytes.get(self.at) == Some(&byte)).then(|| self.at += 1)
        }
        fn word(&mut self, word: &str, value: Json) -> Option<Json> {
            let end = self.at + word.len();
            (self.bytes.get(self.at..end)? == word.as_bytes()).then(|| {
                self.at = end;
                value
            })
        }
        fn value(&mut self, depth: usize) -> Option<Json> {
            if depth > 8 {
                return None;
            }
            self.space();
            match *self.bytes.get(self.at)? {
                b'{' => {
                    self.at += 1;
                    let mut fields = Vec::new();
                    self.space();
                    if self.bytes.get(self.at) == Some(&b'}') {
                        self.at += 1;
                        return Some(Json::Obj(fields));
                    }
                    loop {
                        self.space();
                        let key = self.string()?;
                        self.eat(b':')?;
                        fields.push((key, self.value(depth + 1)?));
                        self.space();
                        match self.bytes.get(self.at)? {
                            b',' => self.at += 1,
                            b'}' => {
                                self.at += 1;
                                return Some(Json::Obj(fields));
                            }
                            _ => return None,
                        }
                    }
                }
                b'[' => {
                    self.at += 1;
                    let mut items = Vec::new();
                    self.space();
                    if self.bytes.get(self.at) == Some(&b']') {
                        self.at += 1;
                        return Some(Json::Arr(items));
                    }
                    loop {
                        items.push(self.value(depth + 1)?);
                        self.space();
                        match self.bytes.get(self.at)? {
                            b',' => self.at += 1,
                            b']' => {
                                self.at += 1;
                                return Some(Json::Arr(items));
                            }
                            _ => return None,
                        }
                    }
                }
                b'"' => self.string().map(Json::Str),
                b't' => self.word("true", Json::Bool(true)),
                b'f' => self.word("false", Json::Bool(false)),
                b'n' => self.word("null", Json::Null),
                _ => {
                    let start = self.at;
                    while matches!(
                        self.bytes.get(self.at),
                        Some(b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E')
                    ) {
                        self.at += 1;
                    }
                    std::str::from_utf8(&self.bytes[start..self.at])
                        .ok()?
                        .parse()
                        .ok()
                        .map(Json::Num)
                }
            }
        }
        fn hex4(&mut self) -> Option<u32> {
            let digits = self.bytes.get(self.at..self.at + 4)?;
            self.at += 4;
            u32::from_str_radix(std::str::from_utf8(digits).ok()?, 16).ok()
        }
        fn string(&mut self) -> Option<String> {
            if self.bytes.get(self.at) != Some(&b'"') {
                return None;
            }
            self.at += 1;
            let mut out: Vec<u8> = Vec::new();
            loop {
                let byte = *self.bytes.get(self.at)?;
                self.at += 1;
                match byte {
                    b'"' => return String::from_utf8(out).ok(),
                    b'\\' => {
                        let escape = *self.bytes.get(self.at)?;
                        self.at += 1;
                        let c = match escape {
                            b'"' => '"',
                            b'\\' => '\\',
                            b'/' => '/',
                            b'b' => '\u{8}',
                            b'f' => '\u{c}',
                            b'n' => '\n',
                            b'r' => '\r',
                            b't' => '\t',
                            b'u' => {
                                let mut unit = self.hex4()?;
                                if (0xd800..0xdc00).contains(&unit) {
                                    if self.bytes.get(self.at..self.at + 2)? != b"\\u" {
                                        return None;
                                    }
                                    self.at += 2;
                                    let low = self.hex4()?;
                                    if !(0xdc00..0xe000).contains(&low) {
                                        return None;
                                    }
                                    unit = 0x10000 + ((unit - 0xd800) << 10) + (low - 0xdc00);
                                }
                                char::from_u32(unit)?
                            }
                            _ => return None,
                        };
                        let mut buffer = [0u8; 4];
                        out.extend_from_slice(c.encode_utf8(&mut buffer).as_bytes());
                    }
                    0..=0x1f => return None,
                    other => out.push(other),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab(url: &str, active: bool) -> SavedTab {
        SavedTab {
            url: url.into(),
            title: format!("Title of {url}"),
            active,
            group: None,
        }
    }

    #[test]
    fn fr3_old_start_page_is_reopened_with_the_spaces_browser() {
        let start = "file:///C:/Rivet/start.html?space=Research&browser=Edge&profile=Lab&tint=5b8bab&accent=2f5f80";
        assert_eq!(
            restored_url("file:///C:/Rivet/start.html?space=Research", start),
            start
        );
        // A page saved before start pages carried colours follows the space too.
        assert_eq!(
            restored_url(
                "file:///C:/Rivet/start.html?space=Research&browser=Edge&profile=Lab",
                start
            ),
            start
        );
        assert_eq!(
            restored_url("https://example.com/", start),
            "https://example.com/"
        );
    }

    #[test]
    fn fr3_a_window_names_its_own_browser_for_the_space_it_shows() {
        let mut spaces = Spaces::sample();
        spaces.adopt_browser(Some(BrowserKind::Whale));
        assert_eq!(spaces.list()[0].badge(), "Whale \u{b7} Work");
        assert_eq!(
            spaces.list()[1].badge(),
            "Edge \u{b7} Lab",
            "other spaces keep their browser"
        );
        let mut samsung = Spaces::sample();
        samsung.adopt_browser(Some(BrowserKind::Samsung));
        assert_eq!(samsung.list()[0].badge(), "Samsung \u{b7} Work");
        let mut unknown = Spaces::sample();
        unknown.adopt_browser(None);
        assert_eq!(unknown.list()[0].badge(), "Chrome \u{b7} Work");
    }

    #[test]
    fn fr3_every_space_has_colours_of_its_own() {
        let spaces = Spaces::sample();
        let research = &spaces.list()[1];
        assert_eq!((research.frame(), research.accent()), (0xe6e9ec, 0x2f5f80));
    }

    #[test]
    fn fr3_a_start_page_made_for_another_space_is_stale() {
        let start = "file:///C:/R/start.html?space=Research&browser=Edge&profile=Lab&tint=5b8bab&accent=2f5f80";
        let other = "file:///C:/R/start.html?space=Work&browser=Chrome&profile=Work&tint=d08a52&accent=9a5424";
        assert!(start_pages_stale(&[other], start));
        assert!(!start_pages_stale(&[start], start));
        assert!(
            !start_pages_stale(&[other, "https://a.test/"], start),
            "a page of the user's own stays"
        );
        assert!(!start_pages_stale(&[], start));
    }

    fn setup(browser: Option<BrowserKind>, profile: Option<&str>) -> Option<SetupChoice> {
        Some(SetupChoice {
            browser,
            profile: profile.map(str::to_owned),
            profile_name: None,
        })
    }

    /// What the setup window opened for a new space leaves, in the setup file's format.
    fn chosen(program: &str, profile: &str, name: &str) -> SetupChoice {
        let text = format!(
            "{{\"version\":2,\"browser\":\"{}\",\"profile\":\"{profile}\",\"profile_name\":\"{name}\",\"credentials\":\"browser\"}}",
            program.replace('\\', "\\\\")
        );
        setup_choice(&text).unwrap()
    }

    #[test]
    fn fr3_first_start_has_one_space_in_the_setups_browser_and_profile() {
        let text = "{\"version\":1,\"browser\":\"C:\\\\Program Files\\\\Microsoft\\\\Edge\\\\Application\\\\msedge.exe\",\"profile\":\"Lab\",\"credentials\":\"browser\"}";
        let choice = setup_choice(text);
        assert_eq!(choice, setup(Some(BrowserKind::Edge), Some("Lab")));
        let spaces = Spaces::fresh(None, None, choice);
        assert_eq!(spaces.current(), 0);
        assert_eq!(
            spaces.list(),
            [SpaceInfo {
                name: "Lab".into(),
                tint: TINTS[0],
                browser: BrowserKind::Edge,
                profile: "Lab".into(),
            }],
            "one space and no samples"
        );
        assert_eq!(spaces.saved, [Vec::<SavedTab>::new()]);
    }

    #[test]
    fn fr3_first_space_follows_the_window_it_is_shown_in() {
        // A window the setup opened runs the setup's browser in the setup's profile folder.
        let spaces = Spaces::fresh(
            Some(BrowserKind::Whale),
            Some("Work".into()),
            setup(Some(BrowserKind::Chrome), Some("Default")),
        );
        assert_eq!(spaces.list().len(), 1);
        assert_eq!(spaces.list()[0].badge(), "Whale \u{b7} Work");
        assert_eq!(spaces.list()[0].name, "Work");
        // Without a setup and a profile folder the space is Chrome's first profile.
        let bare = Spaces::fresh(None, None, None);
        assert_eq!(bare.list()[0].badge(), "Chrome \u{b7} Default");
        // A long profile name gives a name the settings card takes.
        let long = Spaces::fresh(None, Some("x".repeat(40)), None);
        assert_eq!(long.list()[0].name.chars().count(), MAX_NAME);
        assert_eq!(long.list()[0].profile.len(), 40);
        // A setup file that is not one, or names an unknown browser, leaves the rest.
        assert_eq!(setup_choice("not json"), None);
        assert_eq!(
            setup_choice("{\"browser\":\"D:\\\\V\\\\vivaldi.exe\",\"profile\":\"  \"}"),
            setup(None, None)
        );
    }

    #[test]
    fn fr3_a_space_names_its_profile_by_the_browsers_profile_folder() {
        assert_eq!(profile_directory("Profile 2"), "Profile 2");
        assert_eq!(profile_directory(" Default "), "Default");
        assert_eq!(profile_directory("..\\..\\evil:*"), DEFAULT_PROFILE);
        assert_eq!(profile_directory(""), DEFAULT_PROFILE);
    }

    #[test]
    fn fr3_new_space_button_opens_the_first_setup_window() {
        let (program, arguments) =
            new_space_launch(std::path::Path::new(r"C:\Program Files\Rivet"), "4242-1");
        assert_eq!(
            program,
            std::path::Path::new(r"C:\Program Files\Rivet").join("rivet-launcher.exe"),
            "the installed launcher that shows the first setup"
        );
        assert_eq!(arguments, ["--new-space", "4242-1"]);
    }

    #[test]
    fn fr3_finished_new_space_setup_adds_the_chosen_browser_and_profile() {
        let mut spaces = Spaces::fresh(Some(BrowserKind::Chrome), Some("Default".into()), None);
        let edge = r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe";
        let choice = chosen(edge, "Profile 2", "Lab");
        assert_eq!(
            choice,
            SetupChoice {
                browser: Some(BrowserKind::Edge),
                profile: Some("Profile 2".into()),
                profile_name: Some("Lab".into()),
            }
        );
        let index = spaces.add_chosen(&choice).unwrap();
        assert_eq!(index, 1);
        assert_eq!(
            spaces.list()[1],
            SpaceInfo {
                name: "Lab".into(),
                tint: TINTS[1],
                browser: BrowserKind::Edge,
                profile: "Profile 2".into(),
            }
        );
        // The new space then becomes the current one by an ordinary switch.
        let shown = spaces
            .switch_to(index, vec![tab("a", true)], "start")
            .unwrap();
        assert_eq!((spaces.current(), shown[0].url.as_str()), (1, "start"));
        // A second space on a profile of the same name gets a name no other space has.
        let again = spaces
            .add_chosen(&chosen(edge, "Profile 3", "lab"))
            .unwrap();
        assert_eq!(spaces.list()[again].name, "lab 2");
        assert_eq!(spaces.list()[again].tint, TINTS[2]);
    }

    #[test]
    fn fr3_new_space_is_not_made_until_setup_finishes() {
        // Nothing but a finished choice adds a space: there is no way to add one without it.
        let spaces = Spaces::fresh(Some(BrowserKind::Edge), Some("Lab".into()), None);
        assert_eq!(spaces.list().len(), 1);
        // A choice that names no profile folder, or a browser no space can be based on, makes
        // nothing, and nothing is guessed for it.
        let mut refused = spaces.clone();
        let mut bad = chosen(r"C:\B\chrome.exe", "Default", "Me");
        bad.profile = Some(r"..\..\Windows".into());
        assert_eq!(refused.add_chosen(&bad), None);
        bad.profile = None;
        assert_eq!(refused.add_chosen(&bad), None);
        let unknown = chosen(r"D:\V\vivaldi.exe", "Default", "Me");
        assert_eq!(refused.add_chosen(&unknown), None);
        assert_eq!(refused.list(), spaces.list());
    }

    #[test]
    fn fr3_a_new_space_can_be_based_on_samsung_internet() {
        let program = r"C:\Program Files\Samsung\Internet\Application\samsunginternet.exe";
        let choice = chosen(program, "Profile 2", "Home");
        assert_eq!(
            choice.browser,
            Some(BrowserKind::Samsung),
            "never recorded as Chrome"
        );
        let mut spaces = Spaces::fresh(Some(BrowserKind::Chrome), Some("Default".into()), None);
        let index = spaces.add_chosen(&choice).unwrap();
        assert_eq!(spaces.list()[index].browser, BrowserKind::Samsung);
        assert_eq!(spaces.list()[index].badge(), "Samsung \u{b7} Profile 2");
        // The space keeps its browser through the file.
        let text = spaces.to_json(&[], 280, false, "");
        let back = Spaces::from_json(&text).unwrap().spaces;
        assert_eq!(back.list()[index].browser, BrowserKind::Samsung);
        assert_eq!(BrowserKind::from_key("samsung"), Some(BrowserKind::Samsung));
        // Switching to it from a Chrome window opens Samsung Internet's own window.
        let root = std::path::Path::new(r"D:\Data");
        let hand = hand_over(&spaces.list()[index], Some(BrowserKind::Chrome), root).unwrap();
        assert_eq!(hand.browser, BrowserKind::Samsung);
        assert_eq!(
            (hand.user_data_dir, hand.profile_directory.as_str()),
            (
                rivet_core::paths::browser_user_data_under(root, "samsung").unwrap(),
                "Profile 2"
            )
        );
        // Every browser a space can be based on is one Rivet's paths and labels know, so the
        // setup's choice of it is never read as another browser.
        for kind in BrowserKind::ALL {
            assert!(rivet_core::paths::browser_user_data_under(root, kind.key()).is_some());
            assert_eq!(BrowserKind::from_program(kind.executable()), Some(kind));
            let path = std::path::Path::new(kind.executable());
            assert_eq!(rivet_core::browser_label(path), Some(kind.label()));
            assert_eq!(rivet_core::browser_key(path), Some(kind.key()));
        }
    }

    #[test]
    fn fr3_cancelled_new_space_setup_makes_no_space() {
        // A setup window that was closed leaves no file, and a file that is not a setup is no
        // choice: either way the spaces stay as they were.
        let mut spaces = Spaces::fresh(Some(BrowserKind::Chrome), None, None);
        let before = spaces.list().to_vec();
        assert_eq!(finished_new_space(&mut spaces, None), None);
        assert_eq!(finished_new_space(&mut spaces, Some("")), None);
        assert_eq!(finished_new_space(&mut spaces, Some("not json")), None);
        assert_eq!(spaces.list(), before.as_slice());
        assert_eq!(spaces.current(), 0);
        // A finished one, in the setup file's format, is the only thing that adds a space.
        let left = r#"{"version":2,"browser":"C:\\B\\chrome.exe","profile":"Profile 1","profile_name":"Work"}"#;
        assert_eq!(finished_new_space(&mut spaces, Some(left)), Some(1));
        assert_eq!(spaces.list()[1].profile, "Profile 1");
    }

    #[test]
    fn fr3_a_new_space_takes_nothing_from_the_space_shown_now() {
        let mut sample = Spaces::sample();
        sample.switch_to(2, vec![tab("a", true)], "start");
        let index = sample
            .add_chosen(&chosen(r"C:\B\chrome.exe", "Profile 1", "Work"))
            .unwrap();
        assert_eq!(sample.list()[index].badge(), "Chrome \u{b7} Profile 1");
        assert_eq!(sample.list()[index].name, "Work 2", "Work is taken");
        assert_eq!(sample.current(), 2, "adding does not switch");
    }

    #[test]
    fn fr3_switching_stores_the_open_tabs_and_shows_a_start_page_for_an_empty_space() {
        let mut spaces = Spaces::sample();
        let open = vec![tab("https://a.test/", true), tab("https://b.test/", false)];
        let shown = spaces.switch_to(1, open, "file:///start.html?space=Personal");
        assert_eq!(spaces.current(), 1);
        assert_eq!(
            shown,
            Some(vec![SavedTab {
                url: "file:///start.html?space=Personal".into(),
                title: String::new(),
                active: true,
                group: None,
            }])
        );
    }

    #[test]
    fn fr3_coming_back_restores_urls_titles_order_and_the_active_tab() {
        let mut spaces = Spaces::sample();
        let work = vec![
            tab("https://a.test/", false),
            tab("https://b.test/", true),
            tab("https://c.test/", false),
        ];
        spaces.switch_to(2, work.clone(), "start");
        let back = spaces.switch_to(0, vec![tab("start", true)], "start");
        assert_eq!(back, Some(work));
        // The space left in between kept its start page.
        let again = spaces.switch_to(2, vec![tab("https://a.test/", true)], "start");
        assert_eq!(again, Some(vec![tab("start", true)]));
    }

    #[test]
    fn fr3_switching_to_the_current_or_a_missing_space_does_nothing() {
        let mut spaces = Spaces::sample();
        assert_eq!(spaces.switch_to(0, vec![tab("x", true)], "start"), None);
        assert_eq!(spaces.switch_to(9, vec![tab("x", true)], "start"), None);
        assert_eq!(spaces.current(), 0);
    }

    #[test]
    fn fr3_a_restored_space_always_has_an_active_tab() {
        let mut spaces = Spaces::sample();
        spaces.switch_to(1, vec![tab("a", false), tab("b", false)], "start");
        let shown = spaces
            .switch_to(0, vec![tab("start", true)], "start")
            .unwrap();
        assert_eq!(shown.iter().filter(|t| t.active).count(), 1);
        assert!(shown[0].active);
    }

    #[test]
    fn fr3_new_spaces_stop_at_the_footer_limit_and_start_empty() {
        let mut spaces = Spaces::sample();
        let choice = chosen(r"C:\B\chrome.exe", "Default", "Me");
        assert_eq!(spaces.add_chosen(&choice), Some(3));
        assert_eq!(spaces.list()[3].name, "Me");
        assert_eq!(spaces.add_chosen(&choice), Some(4));
        assert_eq!(spaces.add_chosen(&choice), Some(5));
        assert!(!spaces.can_add());
        assert_eq!(spaces.add_chosen(&choice), None);
        let tints: std::collections::HashSet<_> = spaces.list().iter().map(|s| s.tint).collect();
        assert_eq!(tints.len(), MAX_SPACES);
        let shown = spaces.switch_to(3, vec![tab("a", true)], "start").unwrap();
        assert_eq!(shown[0].url, "start");
    }

    fn sample() -> Spaces {
        let mut spaces = Spaces::sample();
        spaces.list[1].name = "Caf\u{e9} \"two\"\\".into();
        spaces.switch_to(
            1,
            vec![
                tab("https://a.test/?q=1&r=\u{d55c}", false),
                tab("https://b.test/", true),
            ],
            "start",
        );
        spaces
    }

    #[test]
    fn fr3_file_keeps_names_tints_tabs_and_the_current_space_across_a_restart() {
        let spaces = sample();
        let open = vec![
            tab("https://c.test/", true),
            tab("https://d.test/\ttab", false),
        ];
        let text = spaces.to_json(&open, 300, true, "D:\\Profiles\\Work");
        let stored = Spaces::from_json(&text).expect("a file this module wrote must load");
        assert_eq!((stored.width, stored.hidden), (300, true));
        assert_eq!(stored.spaces.current(), 1);
        assert_eq!(stored.spaces.list(), spaces.list());
        let mut loaded = stored.spaces;
        assert_eq!(loaded.take_current_tabs(), open);
        // The space left earlier keeps its tabs, order and active tab.
        let back = loaded.switch_to(0, vec![tab("x", true)], "start");
        assert_eq!(back, Some(spaces.saved[0].clone()));
        assert_eq!(back.unwrap().len(), 2);
    }

    #[test]
    fn fr3_file_holds_no_more_than_names_tints_profiles_urls_and_titles() {
        let text = sample().to_json(&[], 268, false, "D:\\p");
        for key in [
            "version",
            "user_data_dir",
            "current",
            "appbar",
            "spaces",
            "name",
            "tint",
            "browser",
            "profile",
            "tabs",
        ] {
            assert!(text.contains(&format!("\"{key}\"")), "{key}");
        }
        for banned in ["password", "cookie", "passkey"] {
            assert!(!text.to_lowercase().contains(banned));
        }
    }

    #[test]
    fn fr3_corrupt_or_foreign_files_fall_back_to_defaults() {
        let good = Spaces::sample().to_json(&[], 268, false, "d");
        assert!(Spaces::from_json(&good).is_some());
        let cut = &good[..good.len() / 2];
        let empty =
            "{\"version\":1,\"current\":0,\"appbar\":{\"width\":1,\"hidden\":false},\"spaces\":[]}";
        for bad in [
            "",
            "not json",
            "{}",
            "[]",
            cut,
            &good.replace("\"version\": 2", "\"version\": 3"),
            &good.replace("\"current\": 0", "\"current\": 7"),
            &good.replace("\"tint\": 13666898", "\"tint\": -1"),
            &good.replace("\"hidden\": false", "\"hidden\": \"no\""),
            &format!("{good} trailing"),
            empty,
        ] {
            assert!(Spaces::from_json(bad).is_none(), "{bad:?}");
        }
        assert!(Spaces::from_json(&"[".repeat(5000)).is_none());
    }

    #[test]
    fn fr3_tab_groups_survive_the_file_and_older_files_have_none() {
        let group = |key: &str, collapsed| {
            Some(SavedGroup {
                key: key.into(),
                title: "Read \"later\"".into(),
                color: 3,
                collapsed,
            })
        };
        let mut a = tab("https://a.test/", true);
        a.group = group("0a1b", false);
        let mut b = tab("https://b.test/", false);
        b.group = group("0a1b", false);
        let mut c = tab("https://c.test/", false);
        c.group = group("ff", true);
        let open = vec![a, b, c, tab("https://d.test/", false)];
        let text = Spaces::sample().to_json(&open, 268, false, "d");
        let mut loaded = Spaces::from_json(&text).unwrap().spaces;
        assert_eq!(loaded.take_current_tabs(), open);
        // A tab line without a group, as the first file version wrote it, still loads.
        let old = text.replace(", \"group\"", ", \"x\"");
        assert!(Spaces::from_json(&old).is_some());
        let broken = text.replace("\"collapsed\": true", "\"collapsed\": 1");
        assert!(Spaces::from_json(&broken).is_none());
    }

    #[test]
    fn fr3_older_sample_spaces_keep_their_names_tints_browsers_and_badges() {
        let spaces = Spaces::sample();
        let rows: Vec<_> = spaces
            .list()
            .iter()
            .map(|s| (s.name.clone(), s.tint, s.badge()))
            .collect();
        assert_eq!(
            rows,
            [
                ("Work".to_owned(), 0xd08a52, "Chrome \u{b7} Work".to_owned()),
                (
                    "Research".to_owned(),
                    0x5b8bab,
                    "Edge \u{b7} Lab".to_owned()
                ),
                (
                    "Personal".to_owned(),
                    0xc0577f,
                    "Whale \u{b7} Personal".to_owned()
                ),
            ]
        );
    }

    #[test]
    fn fr3_browsers_round_trip_through_the_file_and_older_files_default_to_chrome() {
        let spaces = Spaces::sample();
        let text = spaces.to_json(&[], 268, false, "d");
        assert!(text.contains("\"browser\": \"edge\""));
        assert_eq!(
            Spaces::from_json(&text).unwrap().spaces.list(),
            spaces.list()
        );
        // A file from before spaces had a browser: no field, and the badge text as the profile.
        let old = "{\"version\":1,\"current\":0,\"appbar\":{\"width\":268,\"hidden\":false},\"spaces\":[{\"name\":\"Work\",\"tint\":1,\"profile\":\"Chrome \u{b7} Work\",\"tabs\":[]},{\"name\":\"B\",\"tint\":2,\"profile\":\"Mine\",\"tabs\":[]}]}";
        let loaded = Spaces::from_json(old).unwrap().spaces;
        assert_eq!(loaded.list()[0].browser, BrowserKind::Chrome);
        assert_eq!(loaded.list()[0].badge(), "Chrome \u{b7} Work");
        assert_eq!(loaded.list()[1].badge(), "Chrome \u{b7} Mine");
        // A browser this version does not know is read as Chrome rather than losing the file.
        let future = text.replace("\"edge\"", "\"vivaldi\"");
        assert_eq!(
            Spaces::from_json(&future).unwrap().spaces.list()[1].browser,
            BrowserKind::Chrome
        );
        assert!(Spaces::from_json(&text.replace("\"edge\"", "7")).is_none());
    }

    fn v1_file(spaces: &[String], current: usize) -> String {
        format!(
            "{{\"version\":1,\"current\":{current},\"appbar\":{{\"width\":310,\"hidden\":false}},\"spaces\":[{}]}}",
            spaces.join(",")
        )
    }

    fn v1_space(name: &str, tint: u32, browser: Option<&str>, profile: &str, url: &str) -> String {
        let browser = browser
            .map(|b| format!("\"browser\":\"{b}\","))
            .unwrap_or_default();
        format!(
            "{{\"name\":\"{name}\",\"tint\":{tint},{browser}\"profile\":\"{profile}\",\"tabs\":[{{\"url\":\"{url}\",\"title\":\"t\",\"active\":true}}]}}"
        )
    }

    fn rows(spaces: &Spaces) -> Vec<(String, u32, String)> {
        spaces
            .list()
            .iter()
            .map(|s| (s.name.clone(), s.tint, s.badge()))
            .collect()
    }

    #[test]
    fn fr3_version_1_sample_file_without_browsers_migrates_to_the_samples_and_keeps_tabs() {
        let text = v1_file(
            &[
                v1_space(
                    "Work",
                    13666898,
                    None,
                    "Chrome \u{b7} Work",
                    "https://w.test/",
                ),
                v1_space(
                    "Personal",
                    5999531,
                    None,
                    "Chrome \u{b7} Personal",
                    "https://p.test/",
                ),
                v1_space(
                    "Research",
                    12605311,
                    None,
                    "Chrome \u{b7} Research",
                    "https://r.test/",
                ),
            ],
            1,
        );
        let mut loaded = Spaces::from_json(&text).unwrap().spaces;
        assert_eq!(rows(&loaded), rows(&Spaces::sample()));
        // The current space was Personal, which now sits third.
        assert_eq!(loaded.current(), 2);
        assert_eq!(loaded.take_current_tabs()[0].url, "https://p.test/");
        assert_eq!(loaded.saved[0][0].url, "https://w.test/");
        assert_eq!(loaded.saved[1][0].url, "https://r.test/");
        assert!(loaded
            .to_json(&[], 310, false, "d")
            .contains("\"version\": 2"));
    }

    #[test]
    fn fr3_the_owners_rewritten_all_chrome_sample_file_migrates() {
        let text = v1_file(
            &[
                v1_space("Work", 13666898, Some("chrome"), "Work", "https://w.test/"),
                v1_space(
                    "Personal",
                    5999531,
                    Some("chrome"),
                    "Default",
                    "https://p.test/",
                ),
                v1_space(
                    "Research",
                    12605311,
                    Some("chrome"),
                    "Default",
                    "https://r.test/",
                ),
            ],
            0,
        );
        let loaded = Spaces::from_json(&text).unwrap().spaces;
        assert_eq!(rows(&loaded), rows(&Spaces::sample()));
        assert_eq!(loaded.current(), 0);
        assert_eq!(loaded.list()[1].browser, BrowserKind::Edge);
        assert_eq!(loaded.list()[2].browser, BrowserKind::Whale);
        assert_eq!(loaded.saved[1][0].url, "https://r.test/");
    }

    #[test]
    fn fr3_custom_spaces_in_an_older_file_keep_their_data_and_default_to_chrome() {
        let renamed = v1_file(
            &[
                v1_space("Work", 1, Some("chrome"), "Work", "https://w.test/"),
                v1_space("Play", 2, Some("chrome"), "Default", "https://p.test/"),
                v1_space("Research", 3, Some("chrome"), "Default", "https://r.test/"),
            ],
            1,
        );
        let loaded = Spaces::from_json(&renamed).unwrap().spaces;
        assert_eq!(
            rows(&loaded)[1],
            ("Play".to_owned(), 2, "Chrome \u{b7} Default".to_owned())
        );
        assert!(loaded
            .list()
            .iter()
            .all(|s| s.browser == BrowserKind::Chrome));
        assert_eq!(loaded.current(), 1);
        let added = v1_file(
            &[
                v1_space("Work", 1, None, "Chrome \u{b7} Work", "https://w.test/"),
                v1_space("Mine", 2, None, "Chrome \u{b7} Mine", "https://m.test/"),
            ],
            0,
        );
        let loaded = Spaces::from_json(&added).unwrap().spaces;
        assert_eq!(loaded.list()[1].badge(), "Chrome \u{b7} Mine");
        assert_eq!(loaded.list()[0].tint, 1);
    }

    #[test]
    fn fr3_version_2_round_trips_and_is_not_migrated() {
        // A version 2 file with the sample names on Chrome is the user's choice.
        let mut spaces = Spaces::sample();
        for info in &mut spaces.list {
            info.browser = BrowserKind::Chrome;
        }
        let text = spaces.to_json(&[], 268, false, "d");
        assert!(text.contains("\"version\": 2"));
        let loaded = Spaces::from_json(&text).unwrap();
        assert_eq!(loaded.spaces.list(), spaces.list());
        assert_eq!(loaded.spaces.to_json(&[], 268, false, "d"), text);
    }

    #[cfg(windows)]
    #[test]
    fn fr3_programs_map_to_their_browser() {
        let kind = |path| BrowserKind::from_program(path);
        assert_eq!(
            kind("C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe"),
            Some(BrowserKind::Chrome)
        );
        assert_eq!(kind("C:/Edge/MSEdge.exe"), Some(BrowserKind::Edge));
        assert_eq!(kind("whale.exe"), Some(BrowserKind::Whale));
        assert_eq!(kind("C:\\Brave\\brave.exe"), Some(BrowserKind::Brave));
        assert_eq!(
            kind("C:\\Program Files\\Samsung\\Internet\\Application\\SamsungInternet.exe"),
            Some(BrowserKind::Samsung)
        );
        assert_eq!(kind("C:\\Vivaldi\\vivaldi.exe"), None);
    }

    #[cfg(windows)]
    #[test]
    fn fr3_a_space_of_another_browser_hands_over_with_its_own_profile_folder() {
        let spaces = Spaces::sample();
        let root = std::path::Path::new("D:\\Data");
        let own = |key: &str| rivet_core::paths::browser_user_data_under(root, key).unwrap();
        let current = Some(BrowserKind::Chrome);
        assert_eq!(hand_over(&spaces.list()[0], current, root), None);
        let edge = hand_over(&spaces.list()[1], current, root).unwrap();
        assert_eq!(edge.browser, BrowserKind::Edge);
        assert_eq!(
            (edge.user_data_dir.clone(), edge.profile_directory.as_str()),
            (own("edge"), "Lab"),
            "the browser's own user data folder and the space's profile folder in it"
        );
        let whale = hand_over(&spaces.list()[2], current, root).unwrap();
        assert_eq!(whale.user_data_dir, own("whale"));
        let brave = SpaceInfo {
            name: "Lab".into(),
            tint: 0,
            browser: BrowserKind::Brave,
            profile: "Profile 3".into(),
        };
        let brave = hand_over(&brave, current, root).unwrap();
        assert_eq!(
            (brave.browser, BrowserKind::from_key("brave")),
            (BrowserKind::Brave, Some(BrowserKind::Brave))
        );
        assert_eq!(
            (
                brave.user_data_dir.clone(),
                brave.profile_directory.as_str()
            ),
            (own("brave"), "Profile 3")
        );
        // From an Edge window the Research space stays, and the Chrome one hands back.
        assert_eq!(
            hand_over(&spaces.list()[1], Some(BrowserKind::Edge), root),
            None
        );
        assert!(hand_over(&spaces.list()[0], Some(BrowserKind::Edge), root).is_some());
        // A window of a browser no space is based on never hands over.
        assert_eq!(hand_over(&spaces.list()[1], None, root), None);
    }

    #[cfg(windows)]
    #[test]
    fn fr3_profile_names_cannot_leave_the_profile_folder() {
        let root = std::path::Path::new("D:\\Data");
        let space = SpaceInfo {
            name: "Evil".into(),
            tint: 0,
            browser: BrowserKind::Edge,
            profile: "..\\..\\evil:*".into(),
        };
        let edge = hand_over(&space, Some(BrowserKind::Chrome), root).unwrap();
        assert_eq!(edge.profile_directory, DEFAULT_PROFILE);
    }

    #[test]
    fn fr3_hand_over_starts_the_session_through_the_launcher_with_profile_and_runtime() {
        let hand = HandOver {
            browser: BrowserKind::Edge,
            user_data_dir: "D:\\P\\edge".into(),
            profile_directory: "Profile 2".into(),
        };
        let args = start_arguments(
            &hand,
            std::path::Path::new("C:\\Edge\\msedge.exe"),
            Some(std::path::Path::new("D:\\R\\rivet_runtime_windows.dll")),
            "file:///start.html?space=Research",
        );
        assert_eq!(
            args,
            [
                "session",
                "start",
                "--browser",
                "C:\\Edge\\msedge.exe",
                "--user-data-dir",
                "D:\\P\\edge",
                "--profile-directory",
                "Profile 2",
                "--runtime",
                "D:\\R\\rivet_runtime_windows.dll",
                "--url",
                "file:///start.html?space=Research"
            ]
        );
        assert!(
            !start_arguments(&hand, std::path::Path::new("e"), None, "u")
                .contains(&"--runtime".into())
        );
    }

    #[test]
    fn fr3_a_running_window_of_the_profile_is_brought_forward_instead_of_starting_again() {
        assert_eq!(show_for(true), Show::BringForward);
        assert_eq!(show_for(false), Show::Start);
    }

    #[test]
    fn fr3_the_window_brought_forward_is_a_shown_browser_window_not_a_popup() {
        let one = |window, shown, owned| Candidate {
            window,
            shown,
            owned,
        };
        let windows = [
            one(1, true, true),
            one(2, false, false),
            one(3, true, false),
            one(4, true, false),
        ];
        assert_eq!(pick_window(&windows), Some(3));
        assert_eq!(pick_window(&windows[..2]), None);
        assert_eq!(pick_window(&[]), None);
    }

    #[test]
    fn fr3_a_launch_counts_as_started_even_when_the_runtime_cannot_attach() {
        assert!(handover_started(true, ""));
        // The browser opened but the runtime could not attach yet: it still counts.
        assert!(handover_started(
            false,
            "could not load the Rivet runtime into browser task 7: x"
        ));
        assert!(!handover_started(
            false,
            "could not start C:\\missing.exe: not found"
        ));
    }

    #[test]
    fn fr3_only_empty_new_tab_and_start_pages_count_as_blank() {
        assert!(is_blank_tab(""));
        assert!(is_blank_tab("chrome://newtab/"));
        assert!(is_blank_tab("file:///C:/Rivet/start.html?space=Work"));
        assert!(!is_blank_tab("https://a.test/"));
        assert!(!is_blank_tab("file:///C:/notes.html"));
    }

    #[test]
    fn fr3_escapes_and_surrogate_pairs_round_trip() {
        let text = "{\"version\":1,\"current\":0,\"appbar\":{\"width\":268,\"hidden\":false},\"spaces\":[{\"name\":\"a\\ud83d\\ude00\\u00e9\",\"tint\":1,\"profile\":\"p\",\"tabs\":[]}]}";
        let stored = Spaces::from_json(text).unwrap();
        assert_eq!(stored.spaces.list()[0].name, "a\u{1f600}\u{e9}");
        assert!(Spaces::from_json(&text.replace("\\ude00", "\\u0041")).is_none());
    }

    #[cfg(windows)]
    #[test]
    fn fr3_store_is_keyed_by_the_profile_directory() {
        let root = std::path::Path::new("C:\\Local");
        let a = store_path(root, Some("D:\\Profiles\\Work\\"));
        assert_eq!(a, store_path(root, Some("d:/profiles/work")));
        assert_ne!(a, store_path(root, Some("D:\\Profiles\\Home")));
        assert!(a.starts_with("C:\\Local\\Rivet\\state\\spaces"));
        assert!(store_path(root, None).ends_with("default.json"));
        let args = |list: &[&str]| user_data_dir_of(list.iter().map(|s| s.to_string()));
        assert_eq!(
            args(&["c.exe", "--user-data-dir=D:\\x"]),
            Some("D:\\x".into())
        );
        assert_eq!(
            args(&["c.exe", "--user-data-dir", "D:\\y"]),
            Some("D:\\y".into())
        );
        assert_eq!(args(&["c.exe"]), None);
    }

    fn names_in(dir: &std::path::Path) -> Vec<String> {
        let mut names: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    /// A parser for the tests below: a file is good when it starts with `ok`.
    fn good(text: &str) -> Option<String> {
        text.starts_with("ok").then(|| text.to_owned())
    }

    #[test]
    fn fr3_atomic_write_replaces_the_file_and_leaves_no_temporary() {
        let dir = rivet_core::paths::TestDir::new("rivet-spaces-test");
        let path = dir.join("nested").join("p.json");
        write_atomic(&path, "first").unwrap();
        write_atomic(&path, "second").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "second");
        assert_eq!(names_in(path.parent().unwrap()), ["p.json", "p.json.bak"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn fr3_a_damaged_file_is_recovered_from_its_copy_with_the_latest_tabs() {
        let dir = rivet_core::paths::TestDir::new("rivet-spaces-recover");
        let path = dir.join("p.json");
        write_atomic(&path, "ok one").unwrap();
        write_atomic(&path, "ok two").unwrap();
        // The browser stopped, or something else wrote over the file.
        std::fs::write(&path, "{\"version\":2,\"spa").unwrap();
        assert_eq!(read_recovering(&path, good), Some("ok two".into()));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "ok two");
        assert_eq!(
            names_in(&dir),
            ["p.json", "p.json.bak", "p.json.corrupt"],
            "the damaged file is kept aside, never deleted"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn fr3_a_write_cut_short_leaves_the_last_file_and_its_leftover_goes() {
        let dir = rivet_core::paths::TestDir::new("rivet-spaces-cut");
        let path = dir.join("p.json");
        write_atomic(&path, "ok saved").unwrap();
        // A write stopped before its rename leaves only the neighbour, half written.
        std::fs::write(dir.join("p.json.tmp"), "ok half").unwrap();
        std::fs::write(dir.join("p.json.bak.tmp"), "o").unwrap();
        assert_eq!(read_recovering(&path, good), Some("ok saved".into()));
        assert_eq!(names_in(&dir), ["p.json", "p.json.bak"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn fr3_a_damaged_file_without_a_good_copy_gives_the_defaults_and_is_kept_aside() {
        let dir = rivet_core::paths::TestDir::new("rivet-spaces-lost");
        let path = dir.join("p.json");
        assert_eq!(read_recovering(&path, good), None, "no file at all");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&path, "broken").unwrap();
        std::fs::write(dir.join("p.json.bak"), "also broken").unwrap();
        assert_eq!(read_recovering(&path, good), None);
        assert_eq!(names_in(&dir), ["p.json.bak", "p.json.corrupt"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn fr3_a_written_spaces_file_reads_back_through_recovery() {
        let dir = rivet_core::paths::TestDir::new("rivet-spaces-roundtrip");
        let path = dir.join("p.json");
        let spaces = Spaces::sample();
        let open = vec![tab("https://a.test/", true), tab("https://b.test/", false)];
        write_atomic(&path, &spaces.to_json(&open, 300, true, "d")).unwrap();
        std::fs::write(&path, "").unwrap();
        let stored = read_recovering(&path, Spaces::from_json).expect("the copy must load");
        assert_eq!((stored.width, stored.hidden), (300, true));
        let mut loaded = stored.spaces;
        assert_eq!(loaded.take_current_tabs(), open);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
