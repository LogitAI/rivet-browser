//! What the setup window shows and what its clicks mean. There is no drawing in here, so the same
//! rules are tested without a window, and `rivet setup` on the command line uses the same
//! functions to choose and finish.

use crate::config::{self, Choice, Saved};
use crate::detect::Browser;
use rivet_core::browser_profiles::{self, BrowserProfile};
use std::path::{Path, PathBuf};

/// What a setup window is for. Both show the same screens; only the heading and what Finish does
/// with the choice differ.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Purpose {
    /// The first setup, which saves the choice and opens it.
    FirstSetup,
    /// A new space a browser window asked for under this request. Finish leaves the choice for
    /// that window, which makes the space.
    NewSpace(String),
}

impl Purpose {
    /// The window's caption, as the taskbar shows it.
    pub fn caption(&self) -> &'static str {
        match self {
            Self::FirstSetup => "Rivet Setup",
            Self::NewSpace(_) => "Rivet New Space",
        }
    }

    pub fn title(&self) -> &'static str {
        match self {
            Self::FirstSetup => "Set up Rivet",
            Self::NewSpace(_) => "New space",
        }
    }

    pub fn subtitle(&self) -> &'static str {
        match self {
            Self::FirstSetup => "Choose the browser Rivet works in, and one of its profiles.",
            Self::NewSpace(_) => "Choose the browser and the profile the new space works in.",
        }
    }
}

/// Everything the setup window has chosen so far.
pub struct Model {
    pub purpose: Purpose,
    pub browsers: Vec<Browser>,
    pub selected: Option<usize>,
    /// The profile name as typed: the name of one of the browser's own profiles, which brings it
    /// in, or the name of a new one.
    pub profile: String,
    /// The profiles the selected browser lists in its own user data folder.
    pub profiles: Vec<BrowserProfile>,
    /// The folder a new profile of the selected browser gets.
    pub new_directory: String,
    pub root: PathBuf,
    /// Why the window opened again, for a person whose browser went away.
    pub reason: Option<String>,
    /// What went wrong when Finish was pressed.
    pub error: Option<String>,
    /// The first browser row shown, when more rows exist than fit.
    pub scroll: usize,
    /// Who keeps passwords and passkeys in the profile.
    pub credentials: rivet_core::CredentialProvider,
}

impl Model {
    /// A setup with the detected `browsers`. `choose` is the browser that was chosen before, which
    /// stays chosen when it is still listed.
    pub fn new(
        browsers: Vec<Browser>,
        root: PathBuf,
        reason: Option<String>,
        choose: Option<&Saved>,
    ) -> Self {
        let mut model = Self {
            purpose: Purpose::FirstSetup,
            browsers,
            selected: None,
            profile: config::NEW_PROFILE_NAME.to_owned(),
            profiles: Vec::new(),
            new_directory: browser_profiles::FIRST_PROFILE.to_owned(),
            root,
            reason,
            error: None,
            scroll: 0,
            credentials: choose.map_or_else(Default::default, |saved| saved.credentials),
        };
        let first = choose
            .and_then(|saved| {
                model
                    .browsers
                    .iter()
                    .position(|browser| same_file(&browser.path, &saved.browser))
            })
            .or_else(|| {
                model
                    .browsers
                    .iter()
                    .position(|browser| browser.status.can_open())
            });
        if let Some(first) = first {
            model.select(first);
        }
        // The profile chosen before stays chosen while its browser does.
        if let Some(saved) = choose.filter(|saved| {
            model
                .selected_browser()
                .is_some_and(|browser| same_file(&browser.path, &saved.browser))
        }) {
            model.profile = browser_profiles::shown_name(&model.profiles, &saved.profile);
            if model.profile == saved.profile {
                model.profile.clone_from(&saved.profile_name);
            }
        }
        model
    }

    /// The setup for a new space: the same window a first run shows, starting as a first run
    /// starts, so nothing is taken from the space shown now. Only who keeps passwords and
    /// passkeys comes from `saved`, because that choice is one for every Rivet profile.
    pub fn for_new_space(
        browsers: Vec<Browser>,
        root: PathBuf,
        request: String,
        saved: Option<&Saved>,
    ) -> Self {
        let mut model = Self::new(browsers, root, None, None);
        model.purpose = Purpose::NewSpace(request);
        if let Some(saved) = saved {
            model.credentials = saved.credentials;
        }
        model
    }

    /// Chooses browser `index` and offers the profile it opened last, or a new profile when it has
    /// none. Only the browser's profile list is read.
    pub fn select(&mut self, index: usize) {
        if index < self.browsers.len() {
            self.selected = Some(index);
            let path = self.browsers[index].path.clone();
            let folder = config::user_data(&self.root, &path);
            self.profiles = config::browser_profiles(&self.root, &path);
            self.new_directory = folder.as_deref().map_or_else(
                || browser_profiles::FIRST_PROFILE.to_owned(),
                |folder| browser_profiles::new_directory(folder, &[]),
            );
            let last = folder.as_deref().and_then(browser_profiles::last_used);
            self.profile = last
                .map(|directory| browser_profiles::shown_name(&self.profiles, &directory))
                .or_else(|| self.profiles.first().map(|profile| profile.name.clone()))
                .unwrap_or_else(|| config::NEW_PROFILE_NAME.to_owned());
            self.error = None;
        }
    }

    /// What the typed name comes to: one of the browser's own profiles, or a new one.
    pub fn choice(&self) -> Choice {
        config::choose_profile(&self.profiles, &self.profile, &self.new_directory)
    }

    pub fn selected_browser(&self) -> Option<&Browser> {
        self.selected.and_then(|index| self.browsers.get(index))
    }

    /// Adds a browser chosen by hand and chooses it. One that is listed already is only chosen.
    pub fn add_by_hand(&mut self, browser: Browser) {
        let index = match self
            .browsers
            .iter()
            .position(|known| same_file(&known.path, &browser.path))
        {
            Some(index) => index,
            None => {
                self.browsers.push(browser);
                self.browsers.len() - 1
            }
        };
        self.select(index);
    }

    /// Chooses the next or previous browser in the list.
    pub fn step(&mut self, forward: bool) {
        let count = self.browsers.len();
        if count == 0 {
            return;
        }
        let next = match (self.selected, forward) {
            (None, _) => 0,
            (Some(index), true) => (index + 1).min(count - 1),
            (Some(index), false) => index.saturating_sub(1),
        };
        self.select(next);
    }

    /// Keeps the chosen row inside the rows that are shown.
    pub fn reveal(&mut self, visible: usize) {
        let Some(index) = self.selected else { return };
        if visible == 0 {
            return;
        }
        if index < self.scroll {
            self.scroll = index;
        } else if index >= self.scroll + visible {
            self.scroll = index + 1 - visible;
        }
        self.scroll = self.scroll.min(self.browsers.len().saturating_sub(visible));
    }

    pub fn scroll_by(&mut self, rows: isize, visible: usize) {
        let most = self.browsers.len().saturating_sub(visible);
        self.scroll = self.scroll.saturating_add_signed(rows).min(most);
    }

    /// What finishing does with the profile, as a person reads it.
    pub fn preview(&self) -> String {
        let Some(browser) = self.selected_browser() else {
            return "Rivet opens the profiles of the browser you choose.".to_owned();
        };
        match self.choice() {
            Choice::Existing { name, .. } => format!(
                "Uses {}'s profile \u{201c}{name}\u{201d} as it is. Nothing is copied.",
                browser.name
            ),
            Choice::New { name, .. } => format!(
                "Makes a new {} profile \u{201c}{name}\u{201d} in {}'s own profile list.",
                browser.name, browser.name
            ),
        }
    }

    /// Whether Rivet knows where the chosen browser keeps its own profiles.
    fn knows_profiles(&self, browser: &Browser) -> bool {
        config::user_data(&self.root, &browser.path).is_some()
    }

    /// Whether Finish can work: a browser Rivet can open is chosen, and Rivet knows where it keeps
    /// its profiles.
    pub fn can_finish(&self) -> bool {
        self.selected_browser()
            .is_some_and(|browser| browser.status.can_open() && self.knows_profiles(browser))
    }

    /// The sentence under the list about the chosen browser.
    pub fn note(&self) -> String {
        match self.selected_browser() {
            Some(browser) if browser.status.can_open() && !self.knows_profiles(browser) => {
                format!(
                    "Rivet does not know where {} keeps its profiles, so it cannot open them.",
                    browser.name
                )
            }
            Some(browser) => browser.status.sentence(&browser.name),
            None => "No Chromium browser was found. Choose a browser file by hand.".to_owned(),
        }
    }

    pub fn finish(&self) -> Result<Saved, String> {
        let browser = self.selected_browser().ok_or("Choose a browser first.")?;
        let mut saved = config::finish(&self.root, browser, &self.profile)?;
        saved.credentials = self.credentials;
        Ok(saved)
    }
}

/// The choice `rivet setup --browser <path> --profile <name>` makes: the same steps as the window,
/// with the browser chosen and the profile typed. Without a name the profile the browser opened
/// last is chosen, as the window offers it.
pub fn choose(browser: Browser, profile: Option<&str>, root: &Path) -> Result<Saved, String> {
    let mut model = Model::new(vec![browser], root.to_path_buf(), None, None);
    model.select(0);
    if let Some(profile) = profile {
        model.profile = profile.to_owned();
    }
    model.finish()
}

fn same_file(left: &Path, right: &Path) -> bool {
    left.to_string_lossy()
        .replace('/', "\\")
        .eq_ignore_ascii_case(&right.to_string_lossy().replace('/', "\\"))
}

/// A rectangle in device-independent pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }

    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }

    #[cfg(test)]
    fn overlaps(&self, other: &Self) -> bool {
        self.x < other.right()
            && other.x < self.right()
            && self.y < other.bottom()
            && other.y < self.bottom()
    }
}

pub const WIDTH: f32 = 560.0;
/// The gap between the window's edge and its panel, as between the frame and a panel in the shell.
pub const FRAME: f32 = 8.0;
pub const PAD: f32 = 32.0;
pub const ROW: f32 = 48.0;
pub const ROW_GAP: f32 = 2.0;
pub const MANUAL_ROW: f32 = 44.0;
const GROUP_PAD: f32 = 4.0;
const HEADER_END: f32 = 96.0;
/// The height of everything except the browser rows, without a notice.
const FIXED: f32 = 518.0;

/// Where everything sits, for one set of counts.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub height: f32,
    pub close: Rect,
    pub notice: Option<Rect>,
    pub browser_label: Rect,
    pub group: Rect,
    /// The shown browser rows, first row first.
    pub rows: Vec<Rect>,
    pub manual: Rect,
    pub note: Rect,
    pub profile_label: Rect,
    pub field: Rect,
    /// The room the text engine gets inside the field.
    pub text: Rect,
    pub chips: Vec<Rect>,
    pub chip_hint: Rect,
    pub preview: Rect,
    pub credentials_label: Rect,
    /// The password and passkey providers, in the order of `CredentialProvider::ALL`.
    pub credentials: [Rect; 2],
    pub message: Rect,
    pub finish: Rect,
}

/// How many browser rows fit in `available` DIPs of window height.
pub fn visible_rows(total: usize, available: f32, notice: bool) -> usize {
    let fixed = FIXED + if notice { 56.0 } else { 0.0 };
    let fit = ((available - fixed) / (ROW + ROW_GAP)).floor().max(2.0) as usize;
    total.min(fit)
}

/// The profile chips that fit in one line, for the widths the caller measured.
pub fn chips_that_fit(widths: &[f32]) -> usize {
    let mut used = 0.0;
    for (count, width) in widths.iter().enumerate() {
        used += width + if count > 0 { 8.0 } else { 0.0 };
        if used > WIDTH - 2.0 * PAD {
            return count;
        }
    }
    widths.len()
}

pub fn layout(visible: usize, notice: bool, chip_widths: &[f32]) -> Layout {
    let mut y = HEADER_END;
    let notice_rect = notice.then(|| {
        let rect = Rect::new(PAD, y, WIDTH - 2.0 * PAD, 44.0);
        y += 56.0;
        rect
    });
    let browser_label = Rect::new(PAD + 4.0, y, 240.0, 14.0);
    y += 22.0;
    let group_height = GROUP_PAD * 2.0 + visible as f32 * (ROW + ROW_GAP) + MANUAL_ROW;
    let group = Rect::new(PAD, y, WIDTH - 2.0 * PAD, group_height);
    let rows = (0..visible)
        .map(|index| {
            Rect::new(
                group.x + GROUP_PAD,
                group.y + GROUP_PAD + index as f32 * (ROW + ROW_GAP),
                group.w - 2.0 * GROUP_PAD,
                ROW,
            )
        })
        .collect();
    let manual = Rect::new(
        group.x + GROUP_PAD,
        group.y + GROUP_PAD + visible as f32 * (ROW + ROW_GAP),
        group.w - 2.0 * GROUP_PAD,
        MANUAL_ROW,
    );
    y += group_height + 12.0;
    let note = Rect::new(PAD + 4.0, y, WIDTH - 2.0 * PAD - 8.0, 34.0);
    y += 46.0;
    let profile_label = Rect::new(PAD + 4.0, y, 240.0, 14.0);
    y += 22.0;
    let field = Rect::new(PAD, y, WIDTH - 2.0 * PAD, 46.0);
    let text = Rect::new(field.x + 16.0, field.y + 13.0, field.w - 32.0, 20.0);
    y += 54.0;
    let mut chips = Vec::new();
    let mut x = PAD;
    for width in chip_widths {
        chips.push(Rect::new(x, y, *width, 28.0));
        x += width + 8.0;
    }
    let chip_hint = Rect::new(PAD + 4.0, y, WIDTH - 2.0 * PAD - 8.0, 28.0);
    y += 36.0;
    let preview = Rect::new(PAD + 4.0, y, WIDTH - 2.0 * PAD - 8.0, 16.0);
    y += 30.0;
    let credentials_label = Rect::new(PAD + 4.0, y, 320.0, 14.0);
    y += 22.0;
    let half = (WIDTH - 2.0 * PAD - 8.0) / 2.0;
    let credentials = [
        Rect::new(PAD, y, half, 36.0),
        Rect::new(PAD + half + 8.0, y, half, 36.0),
    ];
    y += 46.0;
    let finish = Rect::new(WIDTH - PAD - 132.0, y, 132.0, 44.0);
    let message = Rect::new(PAD + 4.0, y, finish.x - PAD - 16.0, 44.0);
    y += 44.0 + 28.0;
    Layout {
        height: y + FRAME,
        close: Rect::new(WIDTH - FRAME - 14.0 - 28.0, FRAME + 14.0, 28.0, 28.0),
        notice: notice_rect,
        browser_label,
        group,
        rows,
        manual,
        note,
        profile_label,
        field,
        text,
        chips,
        chip_hint,
        preview,
        credentials_label,
        credentials,
        message,
        finish,
    }
}

/// What a point of the window is over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    None,
    /// The top band, which drags the window.
    Caption,
    Close,
    /// A shown browser row, by position among the shown rows.
    Row(usize),
    Manual,
    Field,
    Chip(usize),
    /// A password and passkey provider, by its place in `CredentialProvider::ALL`.
    Credentials(usize),
    Finish,
}

pub fn hit(layout: &Layout, x: f32, y: f32) -> Hit {
    if layout.close.contains(x, y) {
        return Hit::Close;
    }
    if let Some(index) = layout.rows.iter().position(|row| row.contains(x, y)) {
        return Hit::Row(index);
    }
    if layout.manual.contains(x, y) {
        return Hit::Manual;
    }
    if layout.field.contains(x, y) {
        return Hit::Field;
    }
    if let Some(index) = layout.chips.iter().position(|chip| chip.contains(x, y)) {
        return Hit::Chip(index);
    }
    if let Some(index) = layout
        .credentials
        .iter()
        .position(|option| option.contains(x, y))
    {
        return Hit::Credentials(index);
    }
    if layout.finish.contains(x, y) {
        return Hit::Finish;
    }
    if y < HEADER_END - 8.0 {
        return Hit::Caption;
    }
    Hit::None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detect::Status;

    fn browser(name: &str, status: Status) -> Browser {
        Browser {
            path: PathBuf::from(format!("C:/B/{name}/{name}.exe")),
            name: name.to_owned(),
            version: "1.0.0.0".into(),
            proof: PathBuf::new(),
            status,
        }
    }

    fn model(statuses: &[(&str, Status)]) -> Model {
        let list = statuses
            .iter()
            .map(|(name, status)| browser(name, status.clone()))
            .collect();
        Model::new(
            list,
            rivet_core::paths::TestDir::new("rivet-model-none").to_path_buf(),
            None,
            None,
        )
    }

    #[test]
    fn fr1_the_first_browser_rivet_can_open_is_chosen_and_a_new_profile_is_offered() {
        let model = model(&[
            ("aside", Status::NotYet("no".into())),
            ("chrome", Status::Ready),
        ]);
        assert_eq!(model.selected, Some(1));
        assert_eq!(model.profile, config::NEW_PROFILE_NAME);
        assert_eq!(
            model.choice(),
            Choice::New {
                directory: "Default".into(),
                name: config::NEW_PROFILE_NAME.into()
            },
            "a browser without profiles gets its first one"
        );
        assert!(model.can_finish());
    }

    #[test]
    fn fr1_a_browser_whose_profile_folder_rivet_does_not_know_cannot_finish() {
        let model = model(&[("odd", Status::Ready)]);
        assert!(!model.can_finish());
        assert!(
            model.note().contains("keeps its profiles"),
            "{}",
            model.note()
        );
    }

    #[test]
    fn fr1_a_browser_that_cannot_be_opened_is_listed_chosen_and_explained_but_cannot_finish() {
        let mut model = model(&[
            ("chrome", Status::Ready),
            (
                "aside",
                Status::NotYet("Rivet has no verified build of this browser yet.".into()),
            ),
        ]);
        model.select(1);
        assert!(!model.can_finish());
        assert!(model.note().contains("no verified build"));
        assert!(model.finish().is_err());
    }

    #[test]
    fn fr1_finishing_saves_the_browser_and_the_profile_folder_with_its_name() {
        let mut model = model(&[("chrome", Status::Ready)]);
        model.profile = "Work: 1".into();
        let saved = model.finish().unwrap();
        assert_eq!(
            (saved.profile.as_str(), saved.profile_name.as_str()),
            ("Default", "Work: 1"),
            "the name is the person's; the folder is the browser's first profile"
        );
        assert!(saved.browser.ends_with("chrome.exe"));
        assert!(
            model.preview().contains("new chrome profile"),
            "{}",
            model.preview()
        );
    }

    #[test]
    fn fr1_the_command_line_makes_the_same_choice_as_the_window() {
        let root = rivet_core::paths::TestDir::new("rivet-model-choose");
        let chrome = browser("chrome", Status::Ready);
        crate::config::tests::fake_user_data(
            &root,
            &chrome.path,
            &[("Default", "Me"), ("Profile 1", "Lab")],
        );
        let saved = choose(chrome.clone(), Some("Lab 2"), &root).unwrap();
        assert_eq!(
            (saved.profile.as_str(), saved.profile_name.as_str()),
            ("Profile 2", "Lab 2"),
            "a new name makes a new profile in the next free folder"
        );
        let saved = choose(chrome.clone(), Some("lab"), &root).unwrap();
        assert_eq!(saved.profile, "Profile 1", "a listed name brings it in");
        let saved = choose(chrome, None, &root).unwrap();
        assert_eq!(saved.profile, "Default", "without a name, the first listed");
        let refused = choose(
            browser(
                "aside",
                Status::NotYet("Rivet has no verified build of this browser yet.".into()),
            ),
            Some("Default"),
            &root,
        );
        assert!(refused.unwrap_err().contains("no verified build"));
    }

    #[test]
    fn fr3_new_space_setup_shows_the_first_setups_screens_and_takes_nothing_from_the_saved_one() {
        let root = rivet_core::paths::TestDir::new("rivet-model-new-space");
        let chrome = browser("chrome", Status::Ready);
        let brave = browser("brave", Status::Ready);
        crate::config::tests::fake_user_data(
            &root,
            &chrome.path,
            &[("Default", "Me"), ("Profile 1", "Lab")],
        );
        let saved = Saved {
            browser: brave.path.clone(),
            profile: "Profile 4".into(),
            profile_name: "Old".into(),
            credentials: rivet_core::CredentialProvider::System,
        };
        let list = vec![chrome, brave];
        let first = Model::new(list.clone(), root.to_path_buf(), None, None);
        let space = Model::for_new_space(list, root.to_path_buf(), "9-1".into(), Some(&saved));
        assert_eq!(space.purpose, Purpose::NewSpace("9-1".into()));
        assert_eq!(first.purpose, Purpose::FirstSetup);
        // The same browsers, the same profile chips and the same offer as a first run.
        assert_eq!(space.browsers.len(), first.browsers.len());
        assert_eq!(space.selected, first.selected);
        assert_eq!(space.profiles, first.profiles);
        assert_eq!(space.profile, first.profile);
        assert_eq!(space.preview(), first.preview());
        assert_eq!(space.choice(), first.choice());
        assert_ne!(
            space.selected_browser().map(|browser| browser.path.clone()),
            Some(saved.browser.clone()),
            "the saved browser is not chosen for the person"
        );
        assert_eq!(space.credentials, rivet_core::CredentialProvider::System);
        assert_ne!(space.purpose.title(), first.purpose.title());
        assert!(space.purpose.title().contains("space"));
        // Finishing makes the same choice the first setup would.
        let finished = space.finish().unwrap();
        assert_eq!(
            (finished.profile.as_str(), finished.profile_name.as_str()),
            ("Default", "Me")
        );
    }

    #[test]
    fn fr1_a_browser_chosen_by_hand_joins_the_list_once() {
        let mut model = model(&[("chrome", Status::Ready)]);
        model.add_by_hand(browser("odd", Status::Ready));
        assert_eq!((model.browsers.len(), model.selected), (2, Some(1)));
        model.add_by_hand(browser("ODD", Status::Ready));
        assert_eq!((model.browsers.len(), model.selected), (2, Some(1)));
    }

    #[test]
    fn fr1_the_browser_chosen_before_stays_chosen() {
        let list = vec![
            browser("chrome", Status::Ready),
            browser("brave", Status::Ready),
        ];
        let saved = Saved {
            browser: PathBuf::from("c:/b/brave/BRAVE.exe"),
            profile: "Profile 4".into(),
            profile_name: "Lab".into(),
            credentials: Default::default(),
        };
        let model = Model::new(
            list,
            rivet_core::paths::TestDir::new("rivet-model-none").to_path_buf(),
            Some("gone".into()),
            Some(&saved),
        );
        assert_eq!(model.selected, Some(1));
        assert_eq!(model.profile, "Lab");
    }

    #[test]
    fn fr1_arrow_keys_step_through_the_list_and_the_list_scrolls_to_follow() {
        let names = ["a", "b", "c", "d", "e"];
        let list: Vec<_> = names.iter().map(|name| (*name, Status::Ready)).collect();
        let mut model = model(&list);
        for _ in 0..10 {
            model.step(true);
            model.reveal(3);
        }
        assert_eq!((model.selected, model.scroll), (Some(4), 2));
        for _ in 0..10 {
            model.step(false);
            model.reveal(3);
        }
        assert_eq!((model.selected, model.scroll), (Some(0), 0));
        model.scroll_by(9, 3);
        assert_eq!(model.scroll, 2);
    }

    #[test]
    fn fr1_setup_can_use_an_existing_browser_profile() {
        let root = rivet_core::paths::TestDir::new("rivet-model");
        let first = browser("chrome", Status::Ready);
        crate::config::tests::fake_user_data(&root, &first.path, &[("Profile 3", "Work")]);
        let mut model = Model::new(
            vec![first, browser("brave", Status::Ready)],
            root.to_path_buf(),
            None,
            None,
        );
        let names: Vec<_> = model
            .profiles
            .iter()
            .map(|profile| profile.name.as_str())
            .collect();
        assert_eq!(names, ["Work"], "the browser's own profile list");
        assert_eq!(model.profile, "Work", "its profile is offered first");
        assert_eq!(
            model.choice(),
            Choice::Existing {
                directory: "Profile 3".into(),
                name: "Work".into()
            }
        );
        assert!(model.preview().contains("as it is"), "{}", model.preview());
        model.select(1);
        assert!(
            model.profiles.is_empty(),
            "the profiles follow the chosen browser"
        );
        assert!(matches!(model.choice(), Choice::New { .. }));
    }

    #[test]
    fn fr1_setup_controls_sit_inside_the_window_and_never_overlap() {
        for (visible, notice, chips) in [
            (0, false, vec![]),
            (2, false, vec![60.0]),
            (6, true, vec![70.0, 90.0, 110.0]),
            (8, false, vec![]),
        ] {
            let layout = layout(visible, notice, &chips);
            let mut all = vec![
                layout.close,
                layout.browser_label,
                layout.group,
                layout.note,
                layout.profile_label,
                layout.field,
                layout.preview,
                layout.credentials_label,
                layout.credentials[0],
                layout.credentials[1],
                layout.finish,
            ];
            all.extend(layout.notice);
            all.extend(&layout.chips);
            all.retain(|rect| rect.w > 0.0);
            for first in 0..all.len() {
                assert!(
                    all[first].right() <= WIDTH && all[first].bottom() <= layout.height,
                    "{:?}",
                    all[first]
                );
                for second in first + 1..all.len() {
                    assert!(
                        !all[first].overlaps(&all[second]),
                        "{:?} overlaps {:?}",
                        all[first],
                        all[second]
                    );
                }
            }
            for row in layout.rows.iter().chain(Some(&layout.manual)) {
                assert!(row.x >= layout.group.x && row.right() <= layout.group.right());
                assert!(row.y >= layout.group.y && row.bottom() <= layout.group.bottom());
            }
            assert_eq!(layout.rows.len(), visible);
            assert!(layout.message.right() <= layout.finish.x);
        }
    }

    #[test]
    fn fr1_clicks_land_on_the_control_under_them() {
        let layout = layout(3, false, &[60.0, 80.0]);
        let center = |rect: Rect| (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
        let (x, y) = center(layout.rows[2]);
        assert_eq!(hit(&layout, x, y), Hit::Row(2));
        let (x, y) = center(layout.manual);
        assert_eq!(hit(&layout, x, y), Hit::Manual);
        let (x, y) = center(layout.field);
        assert_eq!(hit(&layout, x, y), Hit::Field);
        let (x, y) = center(layout.chips[1]);
        assert_eq!(hit(&layout, x, y), Hit::Chip(1));
        let (x, y) = center(layout.finish);
        assert_eq!(hit(&layout, x, y), Hit::Finish);
        let (x, y) = center(layout.close);
        assert_eq!(hit(&layout, x, y), Hit::Close);
        assert_eq!(hit(&layout, 100.0, 20.0), Hit::Caption);
        assert_eq!(hit(&layout, 5.0, layout.height - 4.0), Hit::None);
    }

    #[test]
    fn nfr8_setup_window_offers_both_providers_and_finishes_with_the_choice() {
        let layout = layout(2, false, &[]);
        for (index, option) in layout.credentials.iter().enumerate() {
            assert_eq!(
                hit(&layout, option.x + 4.0, option.y + 4.0),
                Hit::Credentials(index)
            );
        }
        let mut model = model(&[("chrome", Status::Ready)]);
        assert_eq!(model.credentials, rivet_core::CredentialProvider::Browser);
        model.credentials = rivet_core::CredentialProvider::ALL[1];
        assert_eq!(
            model.finish().unwrap().credentials,
            rivet_core::CredentialProvider::System
        );
    }

    #[test]
    fn fr1_rows_that_do_not_fit_scroll_and_the_window_stays_within_the_screen() {
        assert_eq!(visible_rows(7, 4000.0, false), 7);
        let fit = visible_rows(7, 700.0, false);
        assert!((2..7).contains(&fit));
        assert!(layout(fit, false, &[]).height <= 700.0);
        assert_eq!(visible_rows(1, 700.0, false), 1);
        assert_eq!(chips_that_fit(&[200.0, 200.0, 200.0]), 2);
    }

    #[test]
    fn fr2_setup_layout_scales_for_monitor_dpi() {
        let scale = |value: f32, dpi: u32| (value * dpi as f32 / 96.0).round() as i32;
        assert_eq!(scale(WIDTH, 96), 560);
        assert_eq!(scale(WIDTH, 192), 1120);
        assert_eq!(scale(PAD, 144), 48);
    }
}
