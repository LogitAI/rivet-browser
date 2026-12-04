//! Rivet's app window: tabs kept in an app window through Chromium's own tab strip functions.
//!
//! An app window has no maker tab strip, but its `Browser` still owns a `TabStripModel`. The
//! functions below are Chromium's. Their addresses come from the build row's `app_window` part.
//! The part's second page view places every page of a Rivet window, so the part is used only once
//! every prologue of the page view matches the loaded module. The window feature answer, the tab
//! moves and the page focus are parts of their own: a part whose function differs, or that the row
//! does not record, is off alone, and the window keeps its pages. A checked test profile may name
//! other addresses in `rivet-spike.txt` among its debug switches (`name 0xRVA` per line), which goes
//! first, so an address can be measured before a row changes.
use std::ffi::c_void;
use windows_sys::Win32::Foundation::HWND;

use crate::builds::AppWindow;

/// An address or value of the app window, as an RVA of the browser module where it is a function.
/// A value of a part that is off is not given.
pub(crate) fn recorded(name: &str) -> Option<usize> {
    switched(name).or_else(|| match name {
        "vparent" | "vchildren" => {
            checked_row()?;
            let (parent, children) = view_fields(crate::builds::current()?)?;
            Some(if name == "vparent" { parent } else { children })
        }
        "vbounds" => {
            checked_row()?;
            crate::builds::current()?.layout.view_bounds_offset
        }
        _ => checked_row().and_then(|checked| value_of(checked.row, &checked.off, name)),
    })
}

/// The parts of a row's app window. Each value belongs to one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Part {
    /// The second `views::WebView` and the view calls that make it, give it a page and place it.
    /// Rivet places every page of its window this way, so without it no Rivet window opens.
    PageView,
    /// `SupportsWindowFeatureImpl`, which keeps a new tab in the app window's own tab strip, or
    /// `SupportsWindowFeature` on a build that keeps the Impl inside it.
    WindowFeature,
    /// Where the window's `WindowFeatureController` keeps its browser type, for a build whose
    /// new-tab command keeps the controller's answer inside it: the window then reads as a normal
    /// one for the whole command.
    NewTabType,
    /// `DetachTabAtForInsertion` and `InsertDetachedTabAt`, which move a tab between windows.
    TabMoves,
    /// `View::RequestFocus`, which gives a page of a split the keyboard.
    PageFocus,
}

impl Part {
    /// The part of a value, by the name the runtime asks for it.
    pub(crate) fn of(name: &str) -> Part {
        match name {
            "feature_impl" | "feature_len" | "kind" | "feature_titlebar" | "feature_tabstrip"
            | "feature_outer" | "outer_len" | "outer_kind" => Part::WindowFeature,
            "new_tab_kind" => Part::NewTabType,
            "detach" | "insert" => Part::TabMoves,
            "request_focus" | "focus_slot" => Part::PageFocus,
            _ => Part::PageView,
        }
    }

    /// What a person does without while the part is off.
    pub(crate) fn loss(self) -> &'static str {
        match self {
            Part::PageView => "no Rivet window opens",
            Part::WindowFeature | Part::NewTabType => {
                "a new tab of a Rivet window first opens in a normal browser window, which tab moves take back"
            }
            Part::TabMoves => {
                "links that open a new window stay in that window, and the Mini Window and tab moves between Rivet windows are off"
            }
            Part::PageFocus => {
                "pressing a page's row in a split does not give that page the keyboard; a click in the page does"
            }
        }
    }
}

/// The row's app window part once it is checked, and its parts that are off.
pub(crate) struct Checked {
    pub row: &'static AppWindow,
    pub off: Vec<Part>,
}

/// The parts of `row` that are off, given the functions whose prologues differ from the module:
/// each part with such a function, a window feature answer without the browser type it reads, and
/// tab moves the row records only half of. `None` when a function of the page view differs, which
/// turns the whole part off.
pub(crate) fn parts_off(row: &AppWindow, wrong: &[&str]) -> Option<Vec<Part>> {
    if wrong.iter().any(|name| Part::of(name) == Part::PageView) {
        return None;
    }
    let mut off: Vec<Part> = Vec::new();
    let mut add = |part: Part| {
        if !off.contains(&part) {
            off.push(part);
        }
    };
    wrong.iter().for_each(|name| add(Part::of(name)));
    if row.feature_impl.is_some() && row.browser_type == 0 {
        add(Part::WindowFeature);
    }
    if row
        .feature_outer
        .as_ref()
        .is_some_and(|outer| outer.browser_type == 0)
    {
        add(Part::WindowFeature);
    }
    if row
        .new_tab_type
        .as_ref()
        .is_some_and(|turn| turn.browser_type == 0)
    {
        add(Part::NewTabType);
    }
    if row.detach.is_some() != row.insert.is_some() {
        add(Part::TabMoves);
    }
    Some(off)
}

/// The parts the row does not record at all. A row with none of the three ways to keep a new tab
/// in the app window records no window feature.
pub(crate) fn parts_absent(row: &AppWindow) -> Vec<Part> {
    let mut absent = Vec::new();
    if row.feature_impl.is_none() && row.feature_outer.is_none() && row.new_tab_type.is_none() {
        absent.push(Part::WindowFeature);
    }
    if row.detach.is_none() && row.insert.is_none() {
        absent.push(Part::TabMoves);
    }
    if row.request_focus.is_none() && row.request_focus_slot.is_none() {
        absent.push(Part::PageFocus);
    }
    absent
}

/// One value of a checked row, unless its part is off.
pub(crate) fn value_of(row: &AppWindow, off: &[Part], name: &str) -> Option<usize> {
    if off.contains(&Part::of(name)) {
        return None;
    }
    row_value(row, name)
}

/// Where a view of `build` keeps its parent and its children. They follow from where the view
/// keeps its bounds, which the row reads from the build's own `View::SetBoundsRect`, by the member
/// order of `views::View`. So they are not values of the build's row. Only for a row without the
/// bounds offset does the view walk of `reflect` give them, from the window's own views: each child
/// of the browser view names it as its parent right before its list of children.
pub(crate) fn view_fields(build: &crate::builds::Build) -> Option<(usize, usize)> {
    use crate::chromium::view::View;
    let by_bounds = build
        .layout
        .view_bounds_offset
        .and_then(View::parent_offset)
        .map(|parent| (parent, View::children_offset(parent)));
    chosen_view_fields(by_bounds, crate::chromium::window_views::walked_view_fields)
}

/// The view fields from the row's bounds offset, or from the walk when the row has none.
pub(crate) fn chosen_view_fields(
    by_bounds: Option<(usize, usize)>,
    walked: impl FnOnce() -> Option<(usize, usize)>,
) -> Option<(usize, usize)> {
    by_bounds.or_else(walked)
}

/// A value named in the test profile's `rivet-spike.txt`.
///
/// The addresses there are unchecked and belong to one build, so only the profile's own debug
/// folder may hold them. A file left in the shared folder would hand them to every browser Rivet
/// opens, on any build, and a wrong address crashes the browser. The file is read once per process
/// because the layout asks for these values many times a second.
fn switched(name: &str) -> Option<usize> {
    static TEXT: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    let text = TEXT.get_or_init(|| spike_text(crate::frame::own_debug_directory().as_deref()));
    spike_value(text.as_deref()?, name)
}

/// The text of `rivet-spike.txt` in a profile's own debug folder.
fn spike_text(own: Option<&std::path::Path>) -> Option<String> {
    std::fs::read_to_string(own?.join("rivet-spike.txt")).ok()
}

/// The value of `name` in the text of a spike file: `name 0xRVA` per line.
fn spike_value(text: &str, name: &str) -> Option<usize> {
    text.lines().find_map(|line| {
        let mut words = line.split_whitespace();
        (words.next()? == name)
            .then(|| usize::from_str_radix(words.next()?.trim_start_matches("0x"), 16).ok())?
    })
}

/// The functions a row records, with their prologues. A function without a prologue cannot be
/// checked, so it fails the check.
pub(crate) fn prologues(row: &AppWindow) -> Vec<(&'static str, usize, &'static [u8])> {
    let mut all = vec![
        (
            "operator_new",
            Some(row.operator_new),
            row.operator_new_prologue,
        ),
        (
            "web_view_ctor",
            Some(row.web_view_ctor),
            row.web_view_ctor_prologue,
        ),
        ("add_child", Some(row.add_child), row.add_child_prologue),
        (
            "set_contents",
            Some(row.set_contents),
            row.set_contents_prologue,
        ),
        ("feature_impl", row.feature_impl, row.feature_impl_prologue),
        (
            "feature_outer",
            row.feature_outer.as_ref().map(|outer| outer.function),
            row.feature_outer
                .as_ref()
                .map_or(&[] as &[u8], |outer| outer.prologue),
        ),
        ("detach", row.detach, row.detach_prologue),
        ("insert", row.insert, row.insert_prologue),
        (
            "browser_context",
            row.browser_context,
            row.browser_context_prologue,
        ),
        ("set_bounds", row.set_bounds, row.set_bounds_prologue),
        (
            "focus_behavior",
            row.focus_behavior,
            row.focus_behavior_prologue,
        ),
        (
            "request_focus",
            row.request_focus,
            row.request_focus_prologue,
        ),
    ];
    all.retain(|(_, rva, _)| rva.is_some());
    all.into_iter()
        .map(|(name, rva, bytes)| (name, rva.unwrap_or_default(), bytes))
        .collect()
}

/// The row's app window part, when every prologue of its page view matches the loaded module, with
/// the parts that are off because one of their prologues differs.
fn checked_row() -> Option<&'static Checked> {
    static CHECKED: std::sync::OnceLock<Option<Checked>> = std::sync::OnceLock::new();
    if let Some(known) = CHECKED.get() {
        return known.as_ref();
    }
    let row = crate::builds::current()?.app_window.as_ref();
    let image = crate::chromium::image::recorded()?;
    let verdict = row.and_then(|row| {
        let wrong: Vec<&str> = prologues(row)
            .into_iter()
            .filter(|(_, rva, bytes)| {
                bytes.is_empty() || unsafe { image.bytes(*rva, bytes.len()) } != Some(*bytes)
            })
            .map(|(name, _, _)| name)
            .collect();
        let Some(off) = parts_off(row, &wrong) else {
            crate::trace::trace(&format!(
                "app window: the row is off, so {}: these page view functions differ: {wrong:?}",
                Part::PageView.loss()
            ));
            return None;
        };
        for part in &off {
            crate::trace::trace(&format!(
                "app window: {part:?} is off, so {}; these functions differ: {wrong:?}",
                part.loss()
            ));
        }
        for part in parts_absent(row) {
            crate::trace::trace(&format!(
                "app window: the row records no {part:?}, so {}",
                part.loss()
            ));
        }
        Some(Checked { row, off })
    });
    CHECKED.get_or_init(|| verdict).as_ref()
}

/// One value of the row by the name the runtime asks for.
pub(crate) fn row_value(row: &AppWindow, name: &str) -> Option<usize> {
    match name {
        "feature_impl" => row.feature_impl,
        "feature_len" => row.feature_impl.map(|_| row.feature_impl_prologue.len()),
        "kind" => Some(row.browser_type),
        "feature_outer" => row.feature_outer.as_ref().map(|outer| outer.function),
        "outer_len" => row.feature_outer.as_ref().map(|outer| outer.prologue.len()),
        "outer_kind" => row.feature_outer.as_ref().map(|outer| outer.browser_type),
        "new_tab_kind" => row.new_tab_type.as_ref().map(|turn| turn.browser_type),
        "detach" => row.detach,
        "insert" => row.insert,
        "new" => Some(row.operator_new),
        "ctor" => Some(row.web_view_ctor),
        "size" => Some(row.web_view_size),
        "ctx" => row.browser_context,
        "ctxoff" => row.browser_context_offset,
        "add_child" => Some(row.add_child),
        "set_contents" => Some(row.set_contents),
        "set_bounds" => row.set_bounds,
        "focus_behavior" => row.focus_behavior,
        "request_focus" => row.request_focus,
        "focus_slot" => row.request_focus_slot,
        "dtor_slot" => Some(row.destructor_slot),
        "bounds_slot" => row.bounds_changed_slot,
        "feature_titlebar" => Some(
            row.window_features
                .map_or(FEATURE_TITLEBAR, |numbers| numbers.0) as usize,
        ),
        "feature_tabstrip" => Some(
            row.window_features
                .map_or(FEATURE_TABSTRIP, |numbers| numbers.1) as usize,
        ),
        // Everything else is a measuring aid that only a test profile names.
        _ => None,
    }
}

/// `chrome::AddAndReturnTabAt(window interface, url, index, foreground, group, group, window action)`.
type AddAndReturnTabAt = unsafe extern "system" fn(
    *mut c_void,
    *const c_void,
    i32,
    bool,
    *const [u64; 8],
    *const [u64; 8],
    u64,
) -> *mut c_void;

/// Opens `url` as a new foreground tab of this window's own tab strip, whatever the window's type.
pub(crate) unsafe fn add_tab(window: HWND, url: &str) -> bool {
    let Some(base) = crate::features::tabs::base() else {
        return false;
    };
    let Some(rva) = recorded("add_tab") else {
        return false;
    };
    let Some(browser) = crate::features::tabs::browser(base, window) else {
        return false;
    };
    let none = [0u64; 8];
    let opened = crate::features::navigation::with_address(url, |gurl| {
        crate::features::tabs::function::<AddAndReturnTabAt>(base, rva)(
            browser, gurl, -1, true, &none, &none, 0,
        )
    });
    crate::trace::trace(&format!("app window add_tab {url}: {opened:?}"));
    let Some(contents) = opened.filter(|contents| !contents.is_null()) else {
        return false;
    };
    let _ = contents;
    true
}

/// Chromium puts a tab of an app window into a tabbed window. This moves the last tab of the first
/// other window back with Chromium's own move-to-window function, so the app window's own tab strip
/// model owns it.
pub(crate) unsafe fn move_tab_in(window: HWND) -> bool {
    let Some(base) = crate::features::tabs::base() else {
        return false;
    };
    let Some(browser) = crate::features::tabs::browser(base, window) else {
        return false;
    };
    let move_rva = recorded("move_tabs").unwrap_or(0);
    let mut moved = false;
    for other in crate::frame::browser_windows_of_process() {
        crate::trace::trace(&format!("app window move: candidate {other:?}"));
        if other == window {
            continue;
        }
        let Some(from) = crate::features::tabs::browser(base, other) else {
            continue;
        };
        let Some(model) = crate::features::tabs::tab_model(base, other) else {
            continue;
        };
        crate::trace::trace(&format!("app window move: from {from:?} model {model:?}"));
        let count = crate::features::tabs::count(base, model).unwrap_or(0);
        crate::trace::trace(&format!("app window move: count {count}"));
        if count < 1 {
            continue;
        }
        if can_move_tabs() {
            move_tab(other, (count - 1) as usize, window, true);
        } else {
            let indices: [i32; 2] = [count - 1, 0];
            let vector: [usize; 3] = [
                indices.as_ptr() as usize,
                indices.as_ptr() as usize + 4,
                indices.as_ptr() as usize + 4,
            ];
            type Move = unsafe extern "system" fn(*mut c_void, *mut c_void, *const [usize; 3]);
            crate::features::tabs::function::<Move>(base, move_rva)(from, browser, &vector);
        }
        crate::trace::trace(&format!(
            "app window moved tab {} of window {other:?}",
            count - 1
        ));
        moved = true;
        break;
    }
    moved
}

/// `TabStripModel::DetachTabAtForInsertion` and `TabStripModel::InsertDetachedTabAt`.
type Detach = unsafe extern "system" fn(*mut c_void, *mut usize, i32) -> *mut usize;
type Insert = unsafe extern "system" fn(
    *mut c_void,
    i32,
    *mut usize,
    i32,
    *const [u64; 8],
    *const [u64; 16],
) -> i32;

/// Whether this build can move a tab from one window's tab strip model to another's.
pub(crate) fn can_move_tabs() -> bool {
    recorded("detach").is_some() && recorded("insert").is_some()
}

/// Moves tab `index` of window `from` to the end of window `to`'s own tab strip with Chromium's
/// own detach and insert, so the page keeps its history, its state and its profile. `active` makes
/// it the tab `to` shows. A window whose last tab leaves is closed by the browser itself.
pub(crate) unsafe fn move_tab(from: HWND, index: usize, to: HWND, active: bool) -> bool {
    let Some(base) = crate::features::tabs::base() else {
        return false;
    };
    let (Some(detach), Some(insert)) = (recorded("detach"), recorded("insert")) else {
        return false;
    };
    let (Some(source), Some(target)) = (
        crate::features::tabs::tab_model(base, from),
        crate::features::tabs::tab_model(base, to),
    ) else {
        return false;
    };
    let count = |model| crate::features::tabs::count(base, model).unwrap_or(0);
    if index as i32 >= count(source) {
        return false;
    }
    // The tab model of `from` gives the tab up, and the model of `to` takes it.
    let mut tab: usize = 0;
    crate::features::tabs::function::<Detach>(base, detach)(source, &mut tab, index as i32);
    crate::trace::trace(&format!("app window move: detached {tab:#x}"));
    if tab == 0 {
        return false;
    }
    let none = [0u64; 8];
    // A build whose insert takes one more optional after the group reads this empty one.
    let no_more = [0u64; 16];
    // At the end of the strip: `ADD_FORCE_INDEX`, with `ADD_ACTIVE` when it is to be shown.
    let flags = if active { 1 | 4 } else { 4 };
    let at = crate::features::tabs::function::<Insert>(base, insert)(
        target,
        count(target),
        &mut tab,
        flags,
        &none,
        &no_more,
    );
    crate::trace::trace(&format!("app window move: inserted at {at}"));
    true
}

pub(crate) use crate::browsers::chromium::commands::move_command;

/// Moves the active tab of `window` into a new browser window with the browser's own command
/// `command`, as its tab menu does, and returns the top-level windows the browser made while it ran
/// it.
pub(crate) unsafe fn move_active_tab_to_new_window(window: HWND, command: usize) -> Vec<HWND> {
    let created = crate::os::win32::send_command_collecting_windows(window, command);
    crate::trace::trace(&format!(
        "app window: move command {command} made windows {created:?}"
    ));
    created
}

/// The window among `created` that the browser made for the moved tab: the first that `holds` it.
pub(crate) fn window_made_for(created: &[HWND], holds: impl Fn(HWND) -> bool) -> Option<HWND> {
    created.iter().copied().find(|window| holds(*window))
}

/// Offsets of the browser object that hold the browser type of an app window (`TYPE_APP`, 2).
pub(crate) unsafe fn scan_type(window: HWND) -> bool {
    let Some(base) = crate::features::tabs::base() else {
        return false;
    };
    let Some(browser) = crate::features::tabs::browser(base, window) else {
        return false;
    };
    let mut hits = Vec::new();
    for offset in (0..0x600usize).step_by(4) {
        if *(browser.cast::<u8>().add(offset) as *const i32) == 2 {
            hits.push(offset);
        }
    }
    crate::trace::trace(&format!(
        "app window type scan: browser {browser:?} offsets holding 2: {hits:x?}"
    ));
    true
}

/// For every browser window of the process, the small values (0 to 6) its browser object holds in
/// its first 0x600 bytes. The app window's type is where it differs from a normal window's.
pub(crate) unsafe fn dump_small(_window: HWND) -> bool {
    let Some(base) = crate::features::tabs::base() else {
        return false;
    };
    for other in crate::frame::browser_windows_of_process() {
        let Some(browser) = crate::features::tabs::browser(base, other) else {
            continue;
        };
        let mut values = String::new();
        for offset in (0..0x600usize).step_by(4) {
            let value = *(browser.cast::<u8>().add(offset) as *const i32);
            if (0..=6).contains(&value) {
                values.push_str(&format!("{offset:x}={value} "));
            }
        }
        let own = crate::frame::rivet_windows().contains(&other);
        crate::trace::trace(&format!(
            "app window dump: window {other:?} rivet {own}: {values}"
        ));
    }
    true
}

/// Opens a new tab with the browser type of this window set to a normal window's for the call, so the
/// browser's own new-tab code keeps the tab in this window. The type is put back afterwards.
pub(crate) unsafe fn flip_new_tab(window: HWND, offsets: &[usize]) -> bool {
    let Some(base) = crate::features::tabs::base() else {
        return false;
    };
    let Some(browser) = crate::features::tabs::browser(base, window) else {
        return false;
    };
    for offset in offsets {
        let value = *(browser.cast::<u8>().add(*offset) as *const i32);
        if value != 2 {
            crate::trace::trace(&format!(
                "app window flip: offset {offset:#x} holds {value}, not 2"
            ));
            return false;
        }
    }
    for offset in offsets {
        *(browser.cast::<u8>().add(*offset) as *mut i32) = 0;
    }
    let opened = crate::features::tabs::new_tab(window);
    for offset in offsets {
        *(browser.cast::<u8>().add(*offset) as *mut i32) = 2;
    }
    crate::trace::trace(&format!(
        "app window flip: offsets {offsets:x?} opened {opened}"
    ));
    opened
}

/// A word of memory that may not be mapped.
unsafe fn safe_word(address: usize) -> Option<usize> {
    use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    if let Some(value) = crate::chromium::memory::read_word(address) {
        return Some(value);
    }
    let mut value = 0usize;
    let mut done = 0usize;
    let ok = ReadProcessMemory(
        GetCurrentProcess(),
        address as *const c_void,
        (&mut value as *mut usize).cast(),
        8,
        &mut done,
    );
    (ok != 0 && done == 8).then_some(value)
}

/// Where a View keeps its parent and its child list in this build, as recorded for the spike.
fn view_offsets() -> (usize, usize) {
    (
        recorded("vparent").unwrap_or(0x198),
        recorded("vchildren").unwrap_or(0x1A0),
    )
}

/// The children of a view. The list is (begin, end, capacity) or (begin, count, capacity), by build.
unsafe fn children_of(view: usize, offset: usize) -> Vec<usize> {
    let begin = safe_word(view + offset).unwrap_or(0);
    let second = safe_word(view + offset + 8).unwrap_or(0);
    let capacity = safe_word(view + offset + 16).unwrap_or(0);
    if begin < 0x10000 {
        return Vec::new();
    }
    let count = if second >= begin && (second - begin) % 8 == 0 && (second - begin) / 8 <= 512 {
        (second - begin) / 8
    } else if second <= 512 && second <= capacity {
        second
    } else {
        return Vec::new();
    };
    (0..count)
        .filter_map(|index| safe_word(begin + index * 8))
        .collect()
}

/// A word that points into the browser module.
fn in_image(word: usize, base: usize, end: usize) -> bool {
    word > base && word < end
}

/// The browser view's `views::View`, found in the object the window part points into: a View with
/// a child list of views, whose own vtable and its children's are in the module.
unsafe fn find_browser_view(
    window_part: usize,
    base: usize,
    end: usize,
    children_offset: usize,
) -> Option<usize> {
    for step in (0..0x2000usize).step_by(8) {
        let q = window_part.wrapping_sub(0x1000).wrapping_add(step);
        if !safe_word(q).is_some_and(|vptr| in_image(vptr, base, end)) {
            continue;
        }
        let children = children_of(q, children_offset);
        if (3..=64).contains(&children.len())
            && children
                .iter()
                .all(|child| safe_word(*child).is_some_and(|vptr| in_image(vptr, base, end)))
        {
            crate::trace::trace(&format!(
                "view tree: the browser view's View is {:+#x} from the window part, {} children",
                q as isize - window_part as isize,
                children.len()
            ));
            return Some(q);
        }
    }
    None
}

/// Traces the views below the browser view with their vtables and the page pointer they hold.
pub(crate) unsafe fn view_tree(window: HWND) -> bool {
    let Some(base) = crate::features::tabs::base() else {
        return false;
    };
    let end = base + crate::chromium::image::recorded().map_or(0, |image| image.size);
    let (parent_offset, children_offset) = view_offsets();
    let Some(part) = crate::features::tabs::browser_view(window) else {
        return false;
    };
    let Some(root) = find_browser_view(part as usize, base, end, children_offset) else {
        crate::trace::trace("view tree: the browser view's View was not found");
        return false;
    };
    let Some(model) = crate::features::tabs::tab_model(base, window) else {
        return false;
    };
    let contents = crate::features::tabs::contents_at(base, model, 0) as usize;
    let mut queue = vec![(root, 0usize)];
    let mut seen = 0;
    while let Some((view, depth)) = queue.pop() {
        seen += 1;
        if seen > 300 || depth > 6 {
            continue;
        }
        let vptr = safe_word(view).unwrap_or(0);
        let mut holds = Vec::new();
        for offset in (8..0x700usize).step_by(8) {
            let word = safe_word(view + offset).unwrap_or(0);
            if contents != 0 && word == contents {
                holds.push(format!("{offset:#x}"));
            }
        }
        let parent = safe_word(view + parent_offset).unwrap_or(0);
        let kids = children_of(view, children_offset);
        crate::trace::trace(&format!("view tree: {}{view:#x} vtable {:#x} parent_ {parent:#x} children {} holds the first page at [{}] bounds_ {:?}", "  ".repeat(depth), vptr.wrapping_sub(base), kids.len(), holds.join(","), [0usize, 4, 8, 12].map(|o| safe_word(view + parent_offset + 0x30 + (o & !7)).map_or(0, |w| if o % 8 == 0 { w as u32 as i32 } else { (w >> 32) as u32 as i32 }))));
        if !holds.is_empty() && kids.len() == 1 {
            // A pointer the page and this view both hold, whose own first word points into the module,
            // is the browser context (a Profile), which the view keeps from its constructor.
            let mut shared = Vec::new();
            for view_offset in (8..0x540usize).step_by(8) {
                let word = safe_word(view + view_offset).unwrap_or(0);
                if word < 0x10000 || word == contents {
                    continue;
                }
                for page_offset in (0..0x700usize).step_by(8) {
                    if safe_word(contents + page_offset) == Some(word)
                        && safe_word(word).is_some_and(|vptr| in_image(vptr, base, end))
                    {
                        shared.push(format!(
                            "view+{view_offset:#x}=page+{page_offset:#x}={word:#x}"
                        ));
                    }
                }
            }
            crate::trace::trace(&format!(
                "view tree: shared pointers of the page and the page view: {}",
                shared.join(" ")
            ));
        }
        for kid in kids {
            queue.push((kid, depth + 1));
        }
    }
    true
}

use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

/// The trampoline that runs `WindowFeatureController::SupportsWindowFeatureImpl` as the browser wrote it.
static ORIGINAL_FEATURE: AtomicUsize = AtomicUsize::new(0);
/// The window features an app window answers yes to, one bit per `WindowFeature` value.
static FEATURE_MASK: AtomicU32 = AtomicU32::new(0);
static FEATURE_CALLS: AtomicU32 = AtomicU32::new(0);

type FeatureImpl = unsafe extern "system" fn(*mut u8, u32, u8) -> u8;

/// Chromium's `Browser::WindowFeature` values that Rivet answers for an app window. A build that
/// numbers them otherwise records its own values in its row.
const FEATURE_TITLEBAR: u32 = 1;
const FEATURE_TABSTRIP: u32 = 2;
/// The loaded build's title bar and tab strip values.
static TITLEBAR: AtomicU32 = AtomicU32::new(FEATURE_TITLEBAR);
static TABSTRIP: AtomicU32 = AtomicU32::new(FEATURE_TABSTRIP);

/// The title bar and tab strip values of a build's `WindowFeature`.
#[derive(Clone, Copy)]
pub(crate) struct Features {
    pub title_bar: u32,
    pub tab_strip: u32,
}
/// `BrowserWindowInterface::TYPE_APP`.
const TYPE_APP: i32 = 2;

/// What an app window answers. `check` is set for `CanSupportWindowFeature`, which Chromium's
/// navigation asks before it puts a new tab into a window: yes keeps every tab Rivet or a page
/// opens inside the app window's own tab strip model, so no normal window is made. Layout asks
/// `SupportsWindowFeature` (no `check`), which stays no, so no tab strip is drawn. The title bar
/// is never asked for, because Rivet's frame draws the top of the window.
pub(crate) fn app_feature_answer(
    numbers: Features,
    kind: i32,
    feature: u32,
    check: bool,
    opening_tab: bool,
    original: bool,
) -> bool {
    if kind != TYPE_APP {
        return original;
    }
    // The browser's new-tab command asks `SupportsWindowFeature` before it adds the tab.
    if feature == numbers.tab_strip && (check || opening_tab) {
        return true;
    }
    if feature == numbers.title_bar {
        return false;
    }
    original
}

/// Answers the browser's window feature question. The controller keeps the browser type at `+0x10`
/// (`kind` in `rivet-spike.txt` names another offset).
unsafe extern "system" fn feature_hook(this: *mut u8, feature: u32, check: u8) -> u8 {
    let original: FeatureImpl = std::mem::transmute_copy(&ORIGINAL_FEATURE.load(Ordering::Acquire));
    let answer = original(this, feature, check);
    let kind = *(this.add(KIND_OFFSET.load(Ordering::Relaxed)) as *const i32);
    let numbers = Features {
        title_bar: TITLEBAR.load(Ordering::Relaxed),
        tab_strip: TABSTRIP.load(Ordering::Relaxed),
    };
    let mut result = app_feature_answer(
        numbers,
        kind,
        feature,
        check != 0,
        crate::features::tabs::opening_tab(),
        answer != 0,
    );
    if kind == TYPE_APP
        && feature < 32
        && FEATURE_MASK.load(Ordering::Relaxed) & (1 << feature) != 0
    {
        result = !result;
    }
    if FEATURE_CALLS.fetch_add(1, Ordering::Relaxed) < 400 {
        crate::trace::trace(&format!("window feature: type {kind} feature {feature} check {check} answer {answer} gives {result}"));
    }
    u8::from(result)
}
static KIND_OFFSET: AtomicUsize = AtomicUsize::new(0x10);

/// The trampoline that runs `WindowFeatureController::SupportsWindowFeature` as the browser wrote
/// it, on a build that keeps `SupportsWindowFeatureImpl` inside it.
static ORIGINAL_OUTER: AtomicUsize = AtomicUsize::new(0);
/// The controller whose browser type reads as a normal window's while a new-tab command runs, or 0.
static TURNED: AtomicUsize = AtomicUsize::new(0);

type FeatureOuterFn = unsafe extern "system" fn(*mut u8, u32) -> u8;

/// `BrowserWindowInterface::TYPE_NORMAL`.
const TYPE_NORMAL: i32 = 0;

/// What `SupportsWindowFeature` answers on a build that keeps the Impl inside it, or whose Impl
/// starts with code a detour cannot copy. `chrome::NewTab` asks it whether the window has a tab
/// strip before it adds the tab, so an app window says yes while a new-tab command runs. Every
/// other question keeps the browser's own answer, so layout still draws no tab strip.
pub(crate) fn outer_feature_answer(
    numbers: Features,
    kind: i32,
    feature: u32,
    opening_tab: bool,
    original: bool,
) -> bool {
    if kind == TYPE_APP && feature == numbers.tab_strip && opening_tab {
        return true;
    }
    original
}

/// Whether a question turns the controller's browser type to a normal window's until the new-tab
/// command ends: the command asks an app window's controller about its tab strip, and no other
/// controller is turned. The navigation that places the new tab asks `CanSupportWindowFeature`,
/// which reads the browser type in the Impl, or in the copy of it such a build keeps inside the
/// navigation, and keeps the tab in a window of normal type. Only window feature questions read
/// the controller's copy of the type.
pub(crate) fn turns_type(
    numbers: Features,
    kind: i32,
    feature: u32,
    opening_tab: bool,
    turned: usize,
) -> bool {
    kind == TYPE_APP && feature == numbers.tab_strip && opening_tab && turned == 0
}

/// Answers `SupportsWindowFeature` on a build that keeps the Impl inside it. A turned controller is
/// given its own type back while the browser's code answers, so it still answers as the app window
/// it is.
unsafe extern "system" fn outer_hook(this: *mut u8, feature: u32) -> u8 {
    let original: FeatureOuterFn =
        std::mem::transmute_copy(&ORIGINAL_OUTER.load(Ordering::Acquire));
    let kind_at = this.add(KIND_OFFSET.load(Ordering::Relaxed)).cast::<i32>();
    let turned = TURNED.load(Ordering::Relaxed) == this as usize;
    if turned {
        *kind_at = TYPE_APP;
    }
    let answer = original(this, feature);
    let kind = *kind_at;
    if turned {
        *kind_at = TYPE_NORMAL;
    }
    let numbers = Features {
        title_bar: TITLEBAR.load(Ordering::Relaxed),
        tab_strip: TABSTRIP.load(Ordering::Relaxed),
    };
    let opening = crate::features::tabs::opening_tab();
    if turns_type(
        numbers,
        kind,
        feature,
        opening,
        TURNED.load(Ordering::Relaxed),
    ) {
        TURNED.store(this as usize, Ordering::Relaxed);
        *kind_at = TYPE_NORMAL;
        crate::trace::trace(&format!(
            "window feature: the controller {this:?} reads as a normal window while the new tab opens"
        ));
    }
    let result = outer_feature_answer(numbers, kind, feature, opening, answer != 0);
    if FEATURE_CALLS.fetch_add(1, Ordering::Relaxed) < 400 {
        crate::trace::trace(&format!(
            "window feature outer: type {kind} feature {feature} answer {answer} gives {result}"
        ));
    }
    u8::from(result)
}

/// Gives the controller the new-tab command turned its own browser type back. Called once no
/// new-tab command runs any more.
pub(crate) fn new_tab_ended() {
    let controller = TURNED.swap(0, Ordering::Relaxed);
    if controller == 0 {
        return;
    }
    // The command ran on this thread and its window is still open: the controller is alive.
    unsafe {
        *((controller + KIND_OFFSET.load(Ordering::Relaxed)) as *mut i32) = TYPE_APP;
    }
    crate::trace::trace(&format!(
        "window feature: the controller {controller:#x} reads as an app window again"
    ));
}

/// Where the controller keeps its browser type when the whole new-tab command turns it: only on a
/// row with neither window feature function, so one way of answering is used at a time.
pub(crate) fn whole_command_kind(
    feature_impl: Option<usize>,
    feature_outer: Option<usize>,
    new_tab_kind: Option<usize>,
) -> Option<usize> {
    if feature_impl.is_some() || feature_outer.is_some() {
        return None;
    }
    new_tab_kind.filter(|kind| *kind != 0)
}

/// Turns `controller` to a normal window's type until no new-tab command runs. Only one controller
/// is turned at a time, so a command that runs inside another changes nothing.
fn begin_turn(controller: usize, kind_at: usize) -> bool {
    if TURNED
        .compare_exchange(0, controller, Ordering::Relaxed, Ordering::Relaxed)
        .is_err()
    {
        return false;
    }
    KIND_OFFSET.store(kind_at, Ordering::Relaxed);
    // The controller belongs to the window the command runs for, on this thread.
    unsafe {
        *((controller + kind_at) as *mut i32) = TYPE_NORMAL;
    }
    true
}

/// Turns the controller of the Rivet window a new-tab command runs for, `target` being the browser
/// the command was given, to a normal window's type for the whole command, on a build whose
/// `chrome::NewTab` keeps the window feature answer inside it. The command's own question and the
/// navigation that places the tab then keep the tab in this window. The type reads as an app
/// window's again once the command ends, before layout asks. No other window is turned.
pub(crate) unsafe fn turn_for_new_tab(target: *mut c_void) {
    let Some(kind_at) = whole_command_kind(
        recorded("feature_impl"),
        recorded("feature_outer"),
        recorded("new_tab_kind"),
    ) else {
        return;
    };
    if TURNED.load(Ordering::Relaxed) != 0 {
        return;
    }
    let Some(controller) = rivet_controller(target as usize, kind_at) else {
        return;
    };
    if begin_turn(controller, kind_at) {
        crate::trace::trace(&format!(
            "window feature: the controller {controller:#x} reads as a normal window for the new-tab command"
        ));
    }
}

/// What this process learned of where windows keep their controller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Learning {
    /// Not learned yet, after this many tries.
    Waiting(u32),
    Known(crate::chromium::feature_controller::ControllerPath),
    /// Every try gave nothing, so new tabs keep the browser's own answer.
    Refused,
}

static LEARNING: std::sync::Mutex<Learning> = std::sync::Mutex::new(Learning::Waiting(0));
/// How many new-tab commands may try to learn the controller's path.
const LEARN_TRIES: u32 = 5;

/// The Rivet windows' browsers, each with the pointers its fullscreen controller may hold back
/// and whether the new-tab command was given that browser. Where it was, the browser or the browser
/// window interface the command took is held back; any other window is the command's only when its
/// fullscreen controller holds `target` itself.
unsafe fn rivet_browsers(base: usize, target: usize) -> Vec<(usize, [usize; 2], bool)> {
    let past = crate::builds::get().tabs.new_tab_address;
    let mut browsers: Vec<(usize, [usize; 2], bool)> = crate::frame::rivet_windows()
        .into_iter()
        .filter_map(|window| crate::features::tabs::browser(base, window))
        .map(|holder| {
            let holder = holder as usize;
            let own = holder == target
                || crate::features::tabs::browser_interface(holder, past) == target;
            let backs = if own {
                [holder, target]
            } else {
                [target, target]
            };
            (holder, backs, own)
        })
        .collect();
    // The window the command names is tried first.
    browsers.sort_by_key(|(_, _, own)| !*own);
    browsers
}

/// Every browser window of the process but `except`, with the pointer its fullscreen controller
/// holds back: `past` bytes from its browser, as in the window the controller was found in, since
/// every window's browser is the same class.
unsafe fn other_browsers(base: usize, except: usize, past: usize) -> Vec<(usize, [usize; 2])> {
    crate::frame::browser_windows_of_process()
        .into_iter()
        .filter_map(|window| crate::features::tabs::browser(base, window))
        .map(|holder| holder as usize)
        .filter(|holder| *holder != except)
        .map(|holder| {
            let back = holder.wrapping_add(past);
            (holder, [back, back])
        })
        .collect()
}

/// The controller of the Rivet window the new-tab command runs for, through the path learned once
/// for the process. The first commands learn it from the window's live objects, and the path is
/// used only once every other browser window holds a controller of its own at the same place.
unsafe fn rivet_controller(target: usize, kind_at: usize) -> Option<usize> {
    use crate::chromium::feature_controller::{self, Window, Words};
    let base = crate::features::tabs::base()?;
    let memory = feature_controller::Live;
    let browsers = rivet_browsers(base, target);
    fn window_of(each: &(usize, [usize; 2], bool), kind_at: usize) -> Window<'_> {
        Window {
            browser: each.0,
            backs: &each.1,
            kind_at,
            kinds: &[TYPE_APP],
        }
    }
    let state = *LEARNING.lock().unwrap_or_else(|error| error.into_inner());
    let tries = match state {
        Learning::Refused => return None,
        Learning::Known(path) => {
            return browsers
                .iter()
                .find_map(|each| feature_controller::at(&memory, path, &window_of(each, kind_at)));
        }
        Learning::Waiting(tries) => tries,
    };
    // Only the window the command names is searched when it is known. Otherwise a Rivet window is
    // the command's only when its fullscreen controller holds the command's browser, and a command
    // for a window that is not Rivet's finds none, which is no failed try.
    let named = browsers.iter().any(|(_, _, own)| *own);
    let mut tried = named;
    let mut why = String::from("no Rivet window's browser is known");
    for each in browsers.iter().filter(|(_, _, own)| *own || !named) {
        match feature_controller::find(&memory, &window_of(each, kind_at)) {
            Ok((path, controller)) => {
                // Where the fullscreen controller holds the browser back, from the browser.
                let past = memory
                    .word(controller)
                    .and_then(|fullscreen| memory.word(fullscreen))
                    .map_or(0, |back| back.wrapping_sub(each.0));
                match feature_controller::others_agree(
                    &memory,
                    path,
                    kind_at,
                    &other_browsers(base, each.0, past),
                ) {
                    Ok(()) => {
                        *LEARNING.lock().unwrap_or_else(|error| error.into_inner()) =
                            Learning::Known(path);
                        crate::trace::trace(&format!(
                            "window feature: the controller lies at {path:x?} of the browser, \
                             confirmed by every other browser window"
                        ));
                        return Some(controller);
                    }
                    Err(browser) => {
                        tried = true;
                        why = format!(
                            "the controller {controller:#x} lies at {path:x?}, but the browser \
                             {browser:#x} holds none there"
                        );
                    }
                }
            }
            Err(not) => {
                tried |= not != feature_controller::Why::NoController;
                why = not.to_string();
            }
        }
    }
    if !tried {
        crate::trace::trace_changed(
            "window feature controller",
            "window feature: the new-tab command runs for a window that is not Rivet's",
        );
        return None;
    }
    let next = if tries + 1 >= LEARN_TRIES {
        Learning::Refused
    } else {
        Learning::Waiting(tries + 1)
    };
    *LEARNING.lock().unwrap_or_else(|error| error.into_inner()) = next;
    crate::trace::trace_changed(
        "window feature controller",
        &format!("window feature: the window's controller was not found: {why}"),
    );
    if next == Learning::Refused {
        crate::trace::trace(&format!(
            "window feature: no controller after {LEARN_TRIES} tries, so {}",
            Part::NewTabType.loss()
        ));
    }
    None
}

/// Installs the feature answer as soon as the browser module is loaded, before any window exists.
pub(crate) fn start_early() {
    std::thread::spawn(|| unsafe {
        use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
        for _ in 0..4000 {
            let loaded = crate::builds::all().iter().any(|build| {
                let name: Vec<u16> = build.module.encode_utf16().chain(Some(0)).collect();
                !GetModuleHandleW(name.as_ptr()).is_null()
            });
            if loaded {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        install_features();
    });
}

/// Installs the window feature answer once, at attach or before the first window.
pub(crate) fn install_features() {
    crate::features::bubble_anchor::install();
    let Some(image) = crate::chromium::image::recorded() else {
        crate::trace::trace("app window features: no recorded image");
        return;
    };
    // The Impl answers where the row records it. A row without it, for a build that keeps the Impl
    // inside SupportsWindowFeature or whose Impl a detour cannot take, is answered there instead.
    let by_impl = (recorded("feature_impl"), recorded("feature_len"));
    let by_outer = (recorded("feature_outer"), recorded("outer_len"));
    let (rva, length, kind, hook, original) = match (by_impl, by_outer) {
        ((Some(rva), Some(length)), _) => (
            rva,
            length,
            recorded("kind"),
            feature_hook as *const () as usize,
            &ORIGINAL_FEATURE,
        ),
        (_, (Some(rva), Some(length))) => (
            rva,
            length,
            recorded("outer_kind"),
            outer_hook as *const () as usize,
            &ORIGINAL_OUTER,
        ),
        _ => {
            match recorded("new_tab_kind") {
                Some(kind) => crate::trace::trace(&format!(
                    "app window features: no window feature function, so a new-tab command turns \
                     its window's browser type at {kind:#x} of the controller"
                )),
                None => crate::trace::trace(&format!(
                    "app window features: no window feature answer, so {}",
                    Part::WindowFeature.loss()
                )),
            }
            return;
        }
    };
    let installed = |trampoline: &AtomicUsize| trampoline.load(Ordering::Acquire) != 0;
    if installed(&ORIGINAL_FEATURE) || installed(&ORIGINAL_OUTER) {
        return;
    }
    FEATURE_MASK.store(
        recorded("feature_mask").unwrap_or(0) as u32,
        Ordering::Relaxed,
    );
    KIND_OFFSET.store(kind.unwrap_or(0x10), Ordering::Relaxed);
    TITLEBAR.store(
        recorded("feature_titlebar").map_or(FEATURE_TITLEBAR, |value| value as u32),
        Ordering::Relaxed,
    );
    TABSTRIP.store(
        recorded("feature_tabstrip").map_or(FEATURE_TABSTRIP, |value| value as u32),
        Ordering::Relaxed,
    );
    let Some(prologue) = (unsafe { image.bytes(rva, length) }) else {
        return;
    };
    // A row's prologue was already compared with the module. An address from a test profile is
    // patched with the bytes it finds, which only a test run accepts.
    let result = unsafe {
        crate::targets::transaction(|| {
            crate::targets::detour(image.base, rva, prologue, hook, original)
        })
    };
    crate::trace::trace(&format!(
        "app window features: hook {rva:#x} {result:?} pid {} mask {:#x} by {}",
        std::process::id(),
        FEATURE_MASK.load(Ordering::Relaxed),
        if by_impl.0.is_some() && by_impl.1.is_some() {
            "SupportsWindowFeatureImpl"
        } else {
            "SupportsWindowFeature"
        }
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nfr6_the_rows_bounds_offset_gives_the_view_fields_before_the_view_walk() {
        // A row with the bounds offset is used as it is, and the walk is not asked.
        assert_eq!(
            chosen_view_fields(Some((0x198, 0x1A0)), || panic!("the walk was asked")),
            Some((0x198, 0x1A0))
        );
        // Only a row without it takes what the walk found, or nothing.
        assert_eq!(
            chosen_view_fields(None, || Some((0x190, 0x198))),
            Some((0x190, 0x198))
        );
        assert_eq!(chosen_view_fields(None, || None), None);
    }

    #[test]
    fn fr9_the_mini_window_is_the_window_the_browser_created_for_the_tab() {
        let tooltip = 0x10 as HWND;
        let mini = 0x20 as HWND;
        let later = 0x30 as HWND;
        // Of the windows made during the command, the one that holds the moved tab is taken, never
        // a window that only happened to exist.
        assert_eq!(
            window_made_for(&[tooltip, mini, later], |window| window == mini),
            Some(mini)
        );
        assert_eq!(window_made_for(&[tooltip], |window| window == mini), None);
        assert_eq!(window_made_for(&[], |_| true), None);
    }

    /// Chrome 156.0.8078.80's app window part, read again from its data form with `edit` applied.
    fn chrome_part_with(edit: impl FnOnce(&mut serde_json::Value)) -> AppWindow {
        use crate::row_data::RowValue;
        let mut part = crate::builds::CHROME_156_80
            .app_window
            .as_ref()
            .unwrap()
            .to_row();
        edit(&mut part);
        AppWindow::from_row(&part).unwrap()
    }

    #[test]
    fn nfr6_a_differing_page_view_function_turns_the_whole_app_window_off() {
        let row = chrome_part_with(|_| {});
        for name in ["operator_new", "web_view_ctor", "add_child", "set_contents"] {
            assert_eq!(parts_off(&row, &[name]), None, "{name}");
        }
        assert_eq!(parts_off(&row, &[]), Some(vec![]));
    }

    #[test]
    fn nfr6_each_app_window_part_beside_the_page_view_turns_off_alone() {
        let row = chrome_part_with(|_| {});
        assert_eq!(parts_off(&row, &["detach"]), Some(vec![Part::TabMoves]));
        assert_eq!(
            parts_off(&row, &["feature_impl", "request_focus", "insert"]),
            Some(vec![Part::WindowFeature, Part::PageFocus, Part::TabMoves])
        );
        // A part that is off gives none of its values, and the page view keeps all of its own.
        let off = [Part::TabMoves];
        assert_eq!(value_of(&row, &off, "detach"), None);
        assert_eq!(value_of(&row, &off, "insert"), None);
        assert_eq!(value_of(&row, &off, "ctor"), row_value(&row, "ctor"));
        assert!(value_of(&row, &off, "kind").is_some());
        let off = [Part::WindowFeature];
        for name in [
            "feature_impl",
            "feature_len",
            "kind",
            "feature_titlebar",
            "feature_tabstrip",
        ] {
            assert_eq!(value_of(&row, &off, name), None, "{name}");
        }
        assert!(value_of(&row, &off, "request_focus").is_some());
        let off = [Part::PageFocus];
        assert_eq!(value_of(&row, &off, "request_focus"), None);
        assert_eq!(value_of(&row, &off, "focus_slot"), None);
        assert!(value_of(&row, &off, "add_child").is_some());
        assert!(value_of(&row, &off, "detach").is_some());
    }

    #[test]
    fn nfr6_a_made_row_without_the_optional_parts_keeps_the_page_view() {
        // A row made from one build alone, whose window feature, tab moves and focus were not found.
        let row = chrome_part_with(|part| {
            for key in [
                "feature_impl",
                "detach",
                "insert",
                "request_focus",
                "request_focus_slot",
                "window_features",
            ] {
                part[key] = serde_json::Value::Null;
            }
            for key in [
                "feature_impl_prologue",
                "detach_prologue",
                "insert_prologue",
                "request_focus_prologue",
            ] {
                part[key] = serde_json::json!("");
            }
            part["browser_type"] = serde_json::json!("0x0");
        });
        assert_eq!(parts_off(&row, &[]), Some(vec![]));
        assert_eq!(
            parts_absent(&row),
            vec![Part::WindowFeature, Part::TabMoves, Part::PageFocus]
        );
        // Only the page view's functions are compared with the module, so none of the cleared
        // ones can turn the window off.
        let names: Vec<&str> = prologues(&row)
            .into_iter()
            .map(|(name, _, _)| name)
            .collect();
        assert!(
            names.iter().all(|name| Part::of(name) == Part::PageView),
            "{names:?}"
        );
        for name in [
            "new",
            "ctor",
            "size",
            "add_child",
            "set_contents",
            "dtor_slot",
        ] {
            assert!(value_of(&row, &[], name).is_some(), "{name}");
        }
        for name in [
            "feature_impl",
            "detach",
            "insert",
            "request_focus",
            "focus_slot",
        ] {
            assert_eq!(value_of(&row, &[], name), None, "{name}");
        }
    }

    #[test]
    fn nfr6_half_recorded_tab_moves_and_a_feature_without_its_type_are_off() {
        let half = chrome_part_with(|part| part["insert"] = serde_json::Value::Null);
        assert_eq!(parts_off(&half, &[]), Some(vec![Part::TabMoves]));
        let untyped = chrome_part_with(|part| part["browser_type"] = serde_json::json!("0x0"));
        assert_eq!(parts_off(&untyped, &[]), Some(vec![Part::WindowFeature]));
        // Every part says what a person does without while it is off.
        for part in [
            Part::PageView,
            Part::WindowFeature,
            Part::TabMoves,
            Part::PageFocus,
        ] {
            assert!(!part.loss().is_empty());
        }
    }

    const CHROMIUM: Features = Features {
        title_bar: FEATURE_TITLEBAR,
        tab_strip: FEATURE_TABSTRIP,
    };

    #[test]
    fn nfr3_unchecked_spike_addresses_apply_only_from_the_profiles_own_debug_folder() {
        let shared = rivet_core::paths::TestDir::new("spike-shared");
        std::fs::write(shared.join("rivet-spike.txt"), "ctx 06AC7B40\n").unwrap();
        // A browser started without its own `rivet-debug` folder never reads a spike file, so the
        // shared folder's file cannot reach it.
        assert_eq!(spike_text(None), None);
        let own = rivet_core::paths::TestDir::new("spike-own");
        assert_eq!(spike_text(Some(own.path())), None);
        std::fs::write(
            own.join("rivet-spike.txt"),
            "new 06F4DE00\nctx 0x06AC7B40\n",
        )
        .unwrap();
        let text = spike_text(Some(own.path())).expect("the own file is read");
        assert_eq!(spike_value(&text, "ctx"), Some(0x06AC_7B40));
        assert_eq!(spike_value(&text, "new"), Some(0x06F4_DE00));
        assert_eq!(spike_value(&text, "size"), None);
    }

    #[test]
    fn app_window_new_tabs_stay_in_the_app_window_without_a_drawn_tab_strip() {
        // Navigation asks with `check`: yes, so a new tab is not sent to a normal window.
        assert!(app_feature_answer(
            CHROMIUM,
            TYPE_APP,
            FEATURE_TABSTRIP,
            true,
            false,
            false
        ));
        // The new-tab command asks without `check` while it runs.
        assert!(app_feature_answer(
            CHROMIUM,
            TYPE_APP,
            FEATURE_TABSTRIP,
            false,
            true,
            false
        ));
        // Layout asks without `check`: the app window still draws no tab strip.
        assert!(!app_feature_answer(
            CHROMIUM,
            TYPE_APP,
            FEATURE_TABSTRIP,
            false,
            false,
            false
        ));
        // No title bar strip above the page.
        assert!(!app_feature_answer(
            CHROMIUM,
            TYPE_APP,
            FEATURE_TITLEBAR,
            false,
            false,
            true
        ));
        // A normal window is answered as the browser wrote it.
        assert!(app_feature_answer(
            CHROMIUM,
            0,
            FEATURE_TITLEBAR,
            false,
            false,
            true
        ));
        assert!(!app_feature_answer(
            CHROMIUM,
            0,
            FEATURE_TABSTRIP,
            true,
            true,
            false
        ));
    }

    #[test]
    fn fr13_a_build_that_keeps_the_impl_inside_keeps_new_tabs_in_the_app_window() {
        // The new-tab command asks SupportsWindowFeature about the tab strip: yes while it runs.
        assert!(outer_feature_answer(
            CHROMIUM,
            TYPE_APP,
            FEATURE_TABSTRIP,
            true,
            false
        ));
        // Layout asks the same without a new tab: the browser's answer, so no tab strip is drawn.
        assert!(!outer_feature_answer(
            CHROMIUM,
            TYPE_APP,
            FEATURE_TABSTRIP,
            false,
            false
        ));
        // Every other question, and every normal window, keeps the browser's own answer.
        assert!(outer_feature_answer(
            CHROMIUM,
            TYPE_APP,
            FEATURE_TITLEBAR,
            true,
            true
        ));
        assert!(!outer_feature_answer(
            CHROMIUM,
            TYPE_NORMAL,
            FEATURE_TABSTRIP,
            true,
            false
        ));
        // Navigation reads the type itself there, so the app window's controller reads as a normal
        // window's while the command runs: only when the command asks about its tab strip, and only
        // one controller at a time.
        assert!(turns_type(CHROMIUM, TYPE_APP, FEATURE_TABSTRIP, true, 0));
        assert!(!turns_type(CHROMIUM, TYPE_APP, FEATURE_TABSTRIP, false, 0));
        assert!(!turns_type(CHROMIUM, TYPE_APP, FEATURE_TITLEBAR, true, 0));
        assert!(!turns_type(
            CHROMIUM,
            TYPE_NORMAL,
            FEATURE_TABSTRIP,
            true,
            0
        ));
        assert!(!turns_type(
            CHROMIUM,
            TYPE_APP,
            FEATURE_TABSTRIP,
            true,
            0x1000
        ));
    }

    #[test]
    fn nfr6_a_row_answers_the_window_feature_through_supports_window_feature_alone() {
        // A row made for a build that keeps the Impl inside SupportsWindowFeature.
        let row = chrome_part_with(|part| {
            part["feature_impl"] = serde_json::Value::Null;
            part["feature_impl_prologue"] = serde_json::json!("");
            part["browser_type"] = serde_json::json!("0x0");
            part["feature_outer"] = serde_json::json!({
                "function": "0x1dfbb0",
                "prologue": "56574883ec5889d64889cf488b057ea4eb11",
                "browser_type": "0x10",
            });
        });
        assert_eq!(parts_off(&row, &[]), Some(vec![]));
        assert!(!parts_absent(&row).contains(&Part::WindowFeature));
        assert_eq!(value_of(&row, &[], "feature_outer"), Some(0x1D_FBB0));
        assert_eq!(value_of(&row, &[], "outer_len"), Some(18));
        assert_eq!(value_of(&row, &[], "outer_kind"), Some(0x10));
        assert_eq!(value_of(&row, &[], "feature_impl"), None);
        // Its start is compared with the module like any other, and a differing one turns the
        // window feature off with nothing else.
        assert!(prologues(&row).iter().any(|(name, rva, bytes)| {
            *name == "feature_outer" && *rva == 0x1D_FBB0 && bytes.len() == 18
        }));
        assert_eq!(
            parts_off(&row, &["feature_outer"]),
            Some(vec![Part::WindowFeature])
        );
        assert_eq!(
            value_of(&row, &[Part::WindowFeature], "feature_outer"),
            None
        );
        // Without where the controller keeps the type, the outer answer is off.
        let untyped = chrome_part_with(|part| {
            part["feature_impl"] = serde_json::Value::Null;
            part["feature_outer"] = serde_json::json!({
                "function": "0x1dfbb0",
                "prologue": "5657",
                "browser_type": "0x0",
            });
        });
        assert_eq!(parts_off(&untyped, &[]), Some(vec![Part::WindowFeature]));
        // A row without either answer has no window feature, and the built-in rows answer by Impl.
        let neither = chrome_part_with(|part| part["feature_impl"] = serde_json::Value::Null);
        assert!(parts_absent(&neither).contains(&Part::WindowFeature));
        assert!(crate::builds::CHROME_156_80
            .app_window
            .as_ref()
            .unwrap()
            .feature_outer
            .is_none());
    }

    #[test]
    fn fr13_whale_new_tab_is_added_to_the_app_window_by_chromium_add_tab_at() {
        // Only the Whale row records `AddTabAt`, the Chromium function its new tabs need.
        let (rva, prologue) =
            crate::builds::add_tab_at_for(&crate::builds::WHALE).expect("Whale records AddTabAt");
        assert_eq!(rva, 0x0E93_5CA0);
        assert_eq!(prologue.len(), 15);
        assert!(crate::builds::add_tab_at_for(&crate::builds::BRAVE_63).is_none());
        assert!(crate::builds::add_tab_at_for(&crate::builds::EDGE).is_none());
    }

    #[test]
    fn fr13_app_window_answers_with_the_build_s_own_window_feature_numbers() {
        let whale = crate::builds::WHALE.app_window.as_ref().unwrap();
        let (title_bar, tab_strip, toolbar) = whale
            .window_features
            .expect("Whale records its own numbers");
        assert_eq!((title_bar, tab_strip, toolbar), (1, 5, 6));
        let numbers = Features {
            title_bar,
            tab_strip,
        };
        // The row's tab strip number is 5. Number 2 is another feature there and keeps its answer.
        assert!(app_feature_answer(numbers, TYPE_APP, 5, true, false, false));
        assert!(!app_feature_answer(
            numbers, TYPE_APP, 2, true, false, false
        ));
        assert!(!app_feature_answer(
            numbers, TYPE_APP, 1, false, false, true
        ));
        assert_eq!(row_value(whale, "feature_tabstrip"), Some(5));
        // A row without its own numbers uses Chromium's.
        let brave = crate::builds::BRAVE_63.app_window.as_ref().unwrap();
        assert_eq!(row_value(brave, "feature_tabstrip"), Some(2));
        assert_eq!(row_value(brave, "feature_titlebar"), Some(1));
    }

    #[test]
    fn fr13_a_new_tab_command_that_keeps_the_answer_inside_reads_its_window_as_a_normal_one() {
        // Only a row with neither window feature function turns the type for the whole command.
        assert_eq!(whole_command_kind(None, None, Some(0x10)), Some(0x10));
        assert_eq!(whole_command_kind(Some(0x1E_54E0), None, Some(0x10)), None);
        assert_eq!(whole_command_kind(None, Some(0x1D_FBB0), Some(0x10)), None);
        assert_eq!(whole_command_kind(None, None, None), None);
        assert_eq!(whole_command_kind(None, None, Some(0)), None);
        // The controller reads as a normal window's while the command runs.
        let mut controller = [0usize; 4];
        let mut inner = [0usize; 4];
        controller[2] = TYPE_APP as usize;
        inner[2] = TYPE_APP as usize;
        let at = controller.as_mut_ptr() as usize;
        let inner_at = inner.as_mut_ptr() as usize;
        let kind = |address: usize| unsafe { *((address + 0x10) as *const i32) };
        assert!(begin_turn(at, 0x10));
        assert_eq!(kind(at), TYPE_NORMAL);
        // A command that runs inside it turns nothing more.
        assert!(!begin_turn(inner_at, 0x10));
        assert_eq!(kind(inner_at), TYPE_APP);
        // Once no command runs, the window reads as the app window it is, and layout draws no tab
        // strip.
        new_tab_ended();
        assert_eq!(kind(at), TYPE_APP);
        assert_eq!(TURNED.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn nfr6_a_row_without_either_window_feature_function_turns_the_type_for_new_tabs() {
        let row = chrome_part_with(|part| {
            part["feature_impl"] = serde_json::Value::Null;
            part["feature_impl_prologue"] = serde_json::json!("");
            part["browser_type"] = serde_json::json!("0x0");
            part["new_tab_type"] = serde_json::json!({"browser_type": "0x10"});
        });
        assert_eq!(parts_off(&row, &[]), Some(vec![]));
        assert!(!parts_absent(&row).contains(&Part::WindowFeature));
        assert_eq!(value_of(&row, &[], "new_tab_kind"), Some(0x10));
        // It is a part of its own: it turns off alone, and another part that is off leaves it.
        assert_eq!(value_of(&row, &[Part::NewTabType], "new_tab_kind"), None);
        assert_eq!(
            value_of(&row, &[Part::WindowFeature], "new_tab_kind"),
            Some(0x10)
        );
        assert!(!Part::NewTabType.loss().is_empty());
        // It calls no function of its own, so no start of it is compared with the module.
        assert!(prologues(&row)
            .iter()
            .all(|(name, _, _)| Part::of(name) != Part::NewTabType));
        // Without where the controller keeps the type, it is off.
        let untyped = chrome_part_with(|part| {
            part["feature_impl"] = serde_json::Value::Null;
            part["new_tab_type"] = serde_json::json!({"browser_type": "0x0"});
        });
        assert_eq!(parts_off(&untyped, &[]), Some(vec![Part::NewTabType]));
        // Every built-in row, Chrome, Edge and Brave among them, answers by its own functions.
        for build in crate::builds::compiled() {
            if let Some(part) = build.app_window.as_ref() {
                assert!(
                    part.new_tab_type.is_none(),
                    "{} {:?}",
                    build.browser,
                    build.version
                );
            }
        }
    }
}
