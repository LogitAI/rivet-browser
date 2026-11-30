//! Opens addresses through Chromium on the browser UI thread, for the features that open pages.
//!
//! An address opens in the current tab through the page's own `NavigationController::LoadURL`,
//! and in a new tab through `chrome::AddAndReturnTabAt`, the call the browser's new-tab command
//! makes. A row from before those opens both through `WebContents::OpenURL` with an
//! `OpenURLParams` the browser's own constructor builds.

use std::cell::RefCell;
use std::ffi::c_void;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use crate::builds::Build;
use crate::chromium::image;
use crate::feature::Needs;
use crate::targets::Target;
use windows_sys::Win32::Foundation::HWND;

/// Size of a `GURL`, which Chromium 156 lays out the same way in every build it ships.
const GURL_SIZE: usize = 0x78;
/// Size of a `content::Referrer`: its `GURL`, then its policy.
const REFERRER_SIZE: usize = GURL_SIZE + 8;

/// The values of the loaded browser build.
fn bv() -> &'static crate::builds::Navigation {
    &crate::builds::get().navigation
}

/// What opening an address needs from the browser.
pub(crate) fn needs(build: &Build) -> Needs {
    let row = &build.navigation;
    Needs::checked(
        row.supported,
        crate::builds::unchecked_reason(build, "opening addresses"),
        row.signatures
            .iter()
            .map(|(rva, bytes)| Target::new("navigation function", *rva, bytes))
            .collect(),
    )
}

const REFERRER_POLICY_DEFAULT: i32 = 1;
const CURRENT_TAB: i32 = 1;
/// `WindowOpenDisposition::NEW_FOREGROUND_TAB` and `NEW_BACKGROUND_TAB`.
const NEW_FOREGROUND_TAB: i32 = 3;
const NEW_BACKGROUND_TAB: i32 = 4;
/// `ui::PAGE_TRANSITION_TYPED | ui::PAGE_TRANSITION_FROM_ADDRESS_BAR`.
const TYPED_IN_ADDRESS_BAR: u32 = 0x0200_0001;

/// Where `WebContents` keeps its virtuals: `PageNavigator`'s destructor and `OpenURL` first, then
/// `GetDelegate`, `SetDelegate` and `GetSurfaceEmbedConnector`, then the two `GetController`
/// overloads, which return the same controller.
const OPEN_URL_SLOT: usize = 1;
const GET_CONTROLLER_SLOT: usize = 5;
/// How many slots of the controller's class table are looked through for `LoadURL`. Chromium
/// declares it as the seventeenth virtual of `NavigationController`, and a browser may declare
/// virtuals of its own before it, so its slot is not fixed.
const LOAD_URL_REACH: usize = 64;
const _: () = assert!(LOAD_URL_REACH > 17, "LoadURL lies past slot 16 in Chromium");

type Pointer = unsafe extern "system" fn(*const c_void) -> *mut c_void;
type GurlFromText = unsafe extern "system" fn(*mut c_void, *const [usize; 2]) -> *mut c_void;
type Construct = unsafe extern "system" fn(*mut c_void) -> *mut c_void;
type OpenUrlParams = unsafe extern "system" fn(
    *mut c_void,
    *const c_void,
    *const c_void,
    i32,
    u32,
    bool,
) -> *mut c_void;
type OpenUrl = unsafe extern "system" fn(*mut c_void, *const c_void, *mut usize) -> *mut c_void;
/// `NavigationController::LoadURL(url, referrer, transition, extra_headers)`. It returns a
/// `base::WeakPtr<NavigationHandle>`, which a member function writes through the pointer that
/// follows `this`.
type LoadUrl = unsafe extern "system" fn(
    *mut c_void,
    *mut [usize; 2],
    *const c_void,
    *const c_void,
    u32,
    *const [usize; 3],
) -> *mut [usize; 2];
/// `chrome::AddAndReturnTabAt(browser, url, index, foreground, group, pinned, window_action)`.
/// The group is a `std::optional<tab_groups::TabGroupId>` passed by address and the window action
/// a `std::optional<NavigateParams::WindowAction>` passed in one word. Both are empty when zero.
type AddTab = unsafe extern "system" fn(
    *mut c_void,
    *const c_void,
    i32,
    bool,
    *const [usize; 3],
    bool,
    u64,
) -> *mut c_void;

/// Storage for a Chromium object built in place, aligned like any C++ object.
#[repr(C, align(16))]
struct Raw<const N: usize>([u8; N]);

impl<const N: usize> Raw<N> {
    fn zeroed() -> Box<Self> {
        Box::new(Raw([0; N]))
    }
    fn at(&mut self) -> *mut c_void {
        self.0.as_mut_ptr().cast()
    }
}

static BASE: OnceLock<Option<usize>> = OnceLock::new();

fn base() -> Option<usize> {
    *BASE.get_or_init(|| unsafe {
        let image = image::recorded()?;
        crate::feature::needs_here(needs)
            .verify(&image)
            .ok()
            .map(|()| image.base)
    })
}

unsafe fn function<T: Copy>(base: usize, rva: usize) -> T {
    std::mem::transmute_copy(&(base + rva))
}

/// A row address the build has: present, not zero and not the absent marker.
fn recorded(value: Option<usize>) -> Option<usize> {
    value.filter(|value| *value != 0 && *value != crate::builds::ABSENT)
}

/// A way of the browser's to open an address.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Way {
    /// `NavigationController::LoadURL` of the page itself.
    LoadUrl,
    /// `chrome::AddAndReturnTabAt` in the page's window.
    AddTab,
    /// `WebContents::OpenURL` with an `OpenURLParams` the browser's constructor builds.
    OpenUrl,
}

/// The ways a row records for opening an address with `disposition`, in the order they are tried.
fn ways(row: &crate::builds::Navigation, disposition: i32) -> Vec<Way> {
    let mut ways = Vec::new();
    if disposition == CURRENT_TAB {
        if recorded(row.get_controller).is_some() && recorded(row.load_url).is_some() {
            ways.push(Way::LoadUrl);
        }
    } else if recorded(row.add_tab_at).is_some() {
        ways.push(Way::AddTab);
    }
    if recorded(row.open_url_params).is_some()
        && recorded(row.open_url_params_drop).is_some()
        && recorded(Some(row.open_url)).is_some()
    {
        ways.push(Way::OpenUrl);
    }
    ways
}

/// Whether a class table read from a live object holds each function at its slot, as
/// `(slot, rva)` pairs, in the image at `base`.
fn holds_at(words: &[usize], base: usize, expected: &[(usize, usize)]) -> bool {
    expected
        .iter()
        .all(|(slot, rva)| words.get(*slot) == Some(&(base + rva)))
}

/// Whether the class table words hold the function at `rva` in any slot.
fn holds_anywhere(words: &[usize], base: usize, rva: usize) -> bool {
    words.contains(&(base + rva))
}

/// The first `count` words of the class table of the live object at `object`.
unsafe fn table_words(object: usize, count: usize) -> Option<Vec<usize>> {
    let table = crate::chromium::memory::read_word(object)?;
    if !crate::chromium::memory::readable(table, count * 8) {
        return None;
    }
    Some(std::slice::from_raw_parts(table as *const usize, count).to_vec())
}

/// The active page of `window`: through the row's `GetActiveWebContents` where the row has it,
/// else the page tab control learned from the window's live objects.
unsafe fn web_contents(base: usize, window: HWND) -> Option<*mut c_void> {
    let Some(getter) = bv()
        .active_web_contents
        .filter(|rva| *rva != 0 && *rva != crate::builds::ABSENT)
    else {
        return crate::features::tabs::active_contents(window);
    };
    let content = function::<Pointer>(base, bv().content_window_for_hwnd)(window);
    if content.is_null() {
        return None;
    }
    let view = function::<Pointer>(base, bv().browser_view_for_window)(content);
    if view.is_null() {
        return None;
    }
    let contents = function::<Pointer>(base, getter)(view);
    (!contents.is_null()).then_some(contents)
}

/// Opens `url` in the active page of `window`, as if typed in the address bar. While that page is
/// not known yet but may become known, the address waits for it, and true says it was kept.
pub unsafe fn open(window: HWND, url: &str) -> bool {
    let Some(base) = base() else { return false };
    let Some(contents) = web_contents(base, window) else {
        return wait_for_page(window, None, url);
    };
    forget_waiting(window, url);
    open_in(base, contents, url)
}

/// Opens `url` in a tab Rivet just opened in `window`: in `page`, the tab's page, where the new tab
/// command handed it back, and otherwise in the window's active page, which the new tab is. Opening
/// in the tab's own page needs no active page, so the address never waits for it to be known. An
/// address that waits for whatever page is active was asked for the page active before this tab,
/// so it gives way and never lands in this tab later.
pub unsafe fn open_new(window: HWND, page: Option<*mut c_void>, url: &str) -> bool {
    let Some(page) = page else {
        return open(window, url);
    };
    let Some(base) = base() else { return false };
    let older = WAITING.with(|waiting| waiting.borrow_mut().give_way(window as isize));
    for wait in older {
        crate::trace::trace(&format!(
            "navigation: {} waited for the active page and gives way to {url} in a new tab",
            wait.url
        ));
    }
    crate::trace::trace(&format!(
        "navigation: {url} opens in the new tab's own page"
    ));
    open_in(base, page, url)
}

/// Opens `url` in the page `contents`, for a page that is not yet the window's active one.
pub unsafe fn open_page(contents: *mut c_void, url: &str) -> bool {
    let Some(base) = base() else { return false };
    open_in(base, contents, url)
}

/// Opens `url` in `contents` when it is still the active page of `window`. The page may have been
/// closed since the pointer was taken, so only its address is compared and it is never read. While
/// the active page is not known yet, the address waits to be compared once it is.
pub unsafe fn open_if_active(window: HWND, contents: usize, url: &str) -> bool {
    let Some(base) = base() else { return false };
    match web_contents(base, window) {
        Some(active) if active as usize == contents => open_in(base, active, url),
        Some(_) => false,
        None => wait_for_page(window, Some(contents), url),
    }
}

/// How many addresses may wait for active pages at once.
const MOST_WAITING: usize = 16;
/// How long an address waits for the active page at most. Learning where a window keeps its
/// active page takes about half a second a try, and is tried every half second.
const LONGEST_WAIT: Duration = Duration::from_secs(15);

/// An address Rivet opened in a window before the window's active page was known.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Wait {
    pub window: isize,
    /// The page it opens in only while that is the active page, or `None` for any active page.
    pub page: Option<usize>,
    pub url: String,
    since: Instant,
}

impl Wait {
    /// Whether it opens in the active page `active`.
    pub(crate) fn opens_in(&self, active: usize) -> bool {
        self.page.is_none_or(|page| page == active)
    }
}

/// What keeping an address for a window did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Kept {
    /// It waits.
    Waits,
    /// It waits in place of this address, which had waited for the same window.
    Replaced(String),
    /// As many windows wait already, so it was not kept.
    Full,
}

/// The addresses that wait for active pages, one per window.
pub(crate) struct Waiting {
    waits: Vec<Wait>,
}

impl Waiting {
    pub(crate) const fn new() -> Self {
        Self { waits: Vec::new() }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.waits.is_empty()
    }

    /// Keeps `url` for `window` from `now`. Each address is asked for the page active at the time,
    /// and a tab opened in between becomes the active one, so the page active once it is known is
    /// the one the last address was asked for. That address takes the place of an older one.
    pub(crate) fn push(
        &mut self,
        window: isize,
        page: Option<usize>,
        url: &str,
        now: Instant,
    ) -> Kept {
        let wait = Wait {
            window,
            page,
            url: url.to_owned(),
            since: now,
        };
        if let Some(older) = self.waits.iter_mut().find(|wait| wait.window == window) {
            let older = std::mem::replace(older, wait);
            return Kept::Replaced(older.url);
        }
        if self.waits.len() >= MOST_WAITING {
            return Kept::Full;
        }
        self.waits.push(wait);
        Kept::Waits
    }

    /// Takes what is due at `now`, as (ready, dropped): the address of `window` when its active
    /// page is `known`, and the address of any window that waited too long.
    pub(crate) fn take(
        &mut self,
        window: isize,
        known: bool,
        now: Instant,
    ) -> (Vec<Wait>, Vec<Wait>) {
        let (dropped, rest): (Vec<Wait>, Vec<Wait>) = self
            .waits
            .drain(..)
            .partition(|wait| now.duration_since(wait.since) > LONGEST_WAIT);
        let (ready, rest): (Vec<Wait>, Vec<Wait>) = rest
            .into_iter()
            .partition(|wait| known && wait.window == window);
        self.waits = rest;
        (ready, dropped)
    }

    /// Takes the address of `window` that waits for whatever page is active, now that a tab Rivet
    /// opened has become the active page. An address named for one page keeps waiting, since it
    /// opens only while that page is active.
    pub(crate) fn give_way(&mut self, window: isize) -> Vec<Wait> {
        let (older, rest): (Vec<Wait>, Vec<Wait>) = self
            .waits
            .drain(..)
            .partition(|wait| wait.window == window && wait.page.is_none());
        self.waits = rest;
        older
    }
}

thread_local! {
    /// The addresses that wait on this thread, the browser's UI thread.
    static WAITING: RefCell<Waiting> = const { RefCell::new(Waiting::new()) };
}

/// Keeps `url` until the active page of `window` is known, when it may become known. Opening the
/// address at once would drop it, as happens to a link that starts a saved session.
unsafe fn wait_for_page(window: HWND, page: Option<usize>, url: &str) -> bool {
    if !crate::features::tabs::page_may_become_known() {
        return false;
    }
    let kept = WAITING.with(|waiting| {
        waiting
            .borrow_mut()
            .push(window as isize, page, url, Instant::now())
    });
    let how = match &kept {
        Kept::Waits => "waits for it".to_owned(),
        Kept::Replaced(older) => format!("waits for it in place of {older}"),
        Kept::Full => format!("cannot wait, as {MOST_WAITING} windows wait already"),
    };
    crate::trace::trace(&format!(
        "navigation: the active page of window {:#x} is not known yet, so {url} {how}",
        window as usize
    ));
    kept != Kept::Full
}

/// Drops the address that waited for `window`, now that `url` opens in its active page: the older
/// one was asked for the page active then, and the newer one takes its place there.
fn forget_waiting(window: HWND, url: &str) {
    let (older, _) = WAITING.with(|waiting| {
        waiting
            .borrow_mut()
            .take(window as isize, true, Instant::now())
    });
    for wait in older {
        crate::trace::trace(&format!(
            "navigation: {} waited for the active page and gives way to {url}",
            wait.url
        ));
    }
}

/// Opens the addresses that wait for the active page of `window`, once it is known, and drops
/// those that waited too long. The window's tab tick calls it.
pub(crate) unsafe fn open_waiting(window: HWND) {
    if WAITING.with(|waiting| waiting.borrow().is_empty()) {
        return;
    }
    let Some(base) = base() else { return };
    let active = web_contents(base, window);
    let (ready, dropped) = WAITING.with(|waiting| {
        waiting
            .borrow_mut()
            .take(window as isize, active.is_some(), Instant::now())
    });
    for wait in dropped {
        crate::trace::trace(&format!(
            "navigation: {} waited {LONGEST_WAIT:?} for the active page of window {:#x} and is \
             dropped",
            wait.url, wait.window as usize
        ));
    }
    let Some(active) = active else { return };
    for wait in ready {
        let opened = wait.opens_in(active as usize) && open_in(base, active, &wait.url);
        crate::trace::trace(&format!(
            "navigation: {} opened once the active page was known: {opened}",
            wait.url
        ));
    }
}

/// `url` as a new `GURL`, which the caller drops with `drop_gurl`.
unsafe fn new_gurl(base: usize, url: &str) -> Box<Raw<GURL_SIZE>> {
    let mut target = Raw::<GURL_SIZE>::zeroed();
    let wide: Vec<u16> = url.encode_utf16().collect();
    let text = if bv().gurl_wide {
        [wide.as_ptr() as usize, wide.len()]
    } else {
        [url.as_ptr() as usize, url.len()]
    };
    // The constructor copies the text, so `wide` may go after it.
    function::<GurlFromText>(base, bv().gurl_from_text)(target.at(), &text);
    target
}

/// Drops the `GURL` at `gurl`, which may also be the start of a `content::Referrer`.
unsafe fn drop_gurl(base: usize, gurl: *mut c_void) {
    function::<Construct>(base, bv().gurl_drop)(gurl);
}

/// An empty `content::Referrer` with the default policy. Its `GURL` comes first, and the caller
/// drops it.
unsafe fn empty_referrer(base: usize) -> Box<Raw<REFERRER_SIZE>> {
    let mut referrer = Raw::<REFERRER_SIZE>::zeroed();
    function::<Construct>(base, bv().gurl_empty)(referrer.at());
    *(referrer.at().cast::<u8>().add(GURL_SIZE) as *mut i32) = REFERRER_POLICY_DEFAULT;
    referrer
}

/// Runs `work` with `url` as a `GURL`, which lives only for the call.
pub(crate) unsafe fn with_address<R>(
    url: &str,
    work: impl FnOnce(*const c_void) -> R,
) -> Option<R> {
    let base = base()?;
    let mut target = new_gurl(base, url);
    let result = work(target.at() as *const c_void);
    drop_gurl(base, target.at());
    Some(result)
}

/// Opens `url` in the page `contents` with a typed transition, so the page it leaves stays in
/// its back history.
unsafe fn open_in(base: usize, contents: *mut c_void, url: &str) -> bool {
    for way in ways(bv(), CURRENT_TAB) {
        let opened = match way {
            Way::LoadUrl => load_in(base, contents, url),
            Way::OpenUrl => Some(!open_as(base, contents, url, CURRENT_TAB).is_null()),
            Way::AddTab => None,
        };
        if let Some(opened) = opened {
            return opened;
        }
    }
    false
}

/// The navigation controller of the page `contents`, once the page's live class table holds
/// `OpenURL` and `GetController` and the controller's holds `LoadURL`, each in its slot. `None`
/// for anything else, which is then never called.
unsafe fn controller(base: usize, contents: *mut c_void) -> Option<*mut c_void> {
    let row = bv();
    let get = recorded(row.get_controller)?;
    let load = recorded(row.load_url)?;
    let page = table_words(contents as usize, GET_CONTROLLER_SLOT + 1)?;
    let expected = [(OPEN_URL_SLOT, row.open_url), (GET_CONTROLLER_SLOT, get)];
    if !holds_at(&page, base, &expected) {
        crate::trace::trace("navigation: the page's class table does not hold GetController");
        return None;
    }
    let controller = function::<Pointer>(base, get)(contents);
    if controller.is_null() {
        return None;
    }
    let table = table_words(controller as usize, LOAD_URL_REACH)?;
    if !holds_anywhere(&table, base, load) {
        crate::trace::trace("navigation: the controller's class table does not hold LoadURL");
        return None;
    }
    Some(controller)
}

/// Opens `url` in `contents` through its controller's `LoadURL`. `None` when the page's controller
/// cannot be confirmed, so another way may be tried.
unsafe fn load_in(base: usize, contents: *mut c_void, url: &str) -> Option<bool> {
    let load = recorded(bv().load_url)?;
    let controller = controller(base, contents)?;
    let mut target = new_gurl(base, url);
    let mut referrer = empty_referrer(base);
    // An empty `std::string` of libc++: all of its bytes zero.
    let extra_headers = [0usize; 3];
    // The returned weak pointer keeps one reference to the navigation's small validity flag.
    // Releasing it needs the browser's own destructor, so that one flag stays allocated.
    let mut handle = [0usize; 2];
    function::<LoadUrl>(base, load)(
        controller,
        &mut handle,
        target.at(),
        referrer.at(),
        TYPED_IN_ADDRESS_BAR,
        &extra_headers,
    );
    drop_gurl(base, referrer.at());
    drop_gurl(base, target.at());
    let started = handle[1] != 0;
    crate::trace::trace(&format!(
        "navigation: LoadURL started a navigation: {started}"
    ));
    // `OpenURL` answered the page it opened in whether or not the navigation started, and so
    // does this.
    Some(true)
}

/// Opens `url` in a new foreground tab of `window` and returns the new tab's page or null. The
/// tab's first page is `url`, so the browser's new tab page never loads in it.
pub(crate) unsafe fn open_in_new_tab(window: HWND, url: &str) -> *mut c_void {
    open_tab(window, url, NEW_FOREGROUND_TAB)
}

/// Opens `url` in a new background tab of `window` and returns the new tab's page or null. The
/// active tab stays active.
pub(crate) unsafe fn open_in_background_tab(window: HWND, url: &str) -> *mut c_void {
    open_tab(window, url, NEW_BACKGROUND_TAB)
}

unsafe fn open_tab(window: HWND, url: &str, disposition: i32) -> *mut c_void {
    let Some(base) = base() else {
        return std::ptr::null_mut();
    };
    let foreground = disposition == NEW_FOREGROUND_TAB;
    for way in ways(bv(), disposition) {
        let page = match way {
            Way::AddTab => add_tab(base, window, url, foreground),
            Way::OpenUrl => {
                web_contents(base, window).map(|contents| open_as(base, contents, url, disposition))
            }
            Way::LoadUrl => None,
        };
        if let Some(page) = page {
            return page;
        }
    }
    std::ptr::null_mut()
}

/// Adds a tab that opens `url` at the end of `window`'s tab strip, as the browser's new-tab
/// command adds one, and returns its page or null. `None` when the window's browser is not known.
unsafe fn add_tab(base: usize, window: HWND, url: &str, foreground: bool) -> Option<*mut c_void> {
    let add = recorded(bv().add_tab_at)?;
    let browser = browser_argument(window)?;
    let no_group = [0usize; 3];
    let mut target = new_gurl(base, url);
    let page =
        function::<AddTab>(base, add)(browser, target.at(), -1, foreground, &no_group, false, 0);
    drop_gurl(base, target.at());
    Some(page)
}

/// The pointer `chrome::NewTab` takes for the browser of `window`. `chrome::AddAndReturnTabAt`,
/// which the command calls, takes the same one.
unsafe fn browser_argument(window: HWND) -> Option<*mut c_void> {
    use crate::features::tabs;
    let holder = tabs::browser(tabs::base()?, window)?;
    let past = crate::builds::get().tabs.new_tab_address;
    Some(tabs::browser_interface(holder as usize, past) as *mut c_void)
}

unsafe fn open_as(base: usize, contents: *mut c_void, url: &str, disposition: i32) -> *mut c_void {
    let (Some(construct), Some(destroy)) = (
        recorded(bv().open_url_params),
        recorded(bv().open_url_params_drop),
    ) else {
        return std::ptr::null_mut();
    };
    let mut target = new_gurl(base, url);
    let mut referrer = empty_referrer(base);
    // Generously sized: the constructor writes the whole object.
    let mut params = Raw::<0x1000>::zeroed();
    function::<OpenUrlParams>(base, construct)(
        params.at(),
        target.at(),
        referrer.at(),
        disposition,
        TYPED_IN_ADDRESS_BAR,
        false,
    );
    // An empty `base::OnceCallback`, passed by address and consumed by the callee.
    let mut callback: usize = 0;
    let opened = function::<OpenUrl>(base, bv().open_url)(contents, params.at(), &mut callback);
    function::<Construct>(base, destroy)(params.at());
    drop_gurl(base, referrer.at());
    drop_gurl(base, target.at());
    opened
}

/// The active page of `window`, for Chromium functions that act on a page.
pub(crate) unsafe fn active_contents(window: HWND) -> Option<*mut c_void> {
    web_contents(base()?, window)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builds::{Navigation, ABSENT, CHROME, SAMSUNG};

    fn own_ways(row: &Navigation) -> Navigation {
        Navigation {
            get_controller: Some(0x5567f90),
            load_url: Some(0xcd5330),
            add_tab_at: Some(0xbaab620),
            ..*row
        }
    }

    #[test]
    fn fr3_a_row_with_its_own_ways_opens_without_open_url_params() {
        let row = Navigation {
            open_url_params: None,
            open_url_params_drop: None,
            ..own_ways(&CHROME.navigation)
        };
        assert_eq!(ways(&row, CURRENT_TAB), [Way::LoadUrl]);
        assert_eq!(ways(&row, NEW_FOREGROUND_TAB), [Way::AddTab]);
        assert_eq!(ways(&row, NEW_BACKGROUND_TAB), [Way::AddTab]);
    }

    #[test]
    fn fr3_a_row_from_before_keeps_opening_through_open_url_params() {
        for row in [&CHROME.navigation, &SAMSUNG.navigation] {
            assert_eq!(ways(row, CURRENT_TAB), [Way::OpenUrl]);
            assert_eq!(ways(row, NEW_BACKGROUND_TAB), [Way::OpenUrl]);
        }
        // With both, the row's own ways come first and the constructor stays the fallback.
        let both = own_ways(&CHROME.navigation);
        assert_eq!(ways(&both, CURRENT_TAB), [Way::LoadUrl, Way::OpenUrl]);
        assert_eq!(ways(&both, NEW_FOREGROUND_TAB), [Way::AddTab, Way::OpenUrl]);
    }

    #[test]
    fn fr3_a_row_without_any_way_opens_nothing() {
        let row = Navigation {
            open_url_params: None,
            get_controller: Some(ABSENT),
            load_url: Some(0xcd5330),
            add_tab_at: Some(0),
            ..CHROME.navigation
        };
        assert!(ways(&row, CURRENT_TAB).is_empty());
        assert!(ways(&row, NEW_BACKGROUND_TAB).is_empty());
        // Half of LoadURL's pair is not enough either.
        let row = Navigation {
            get_controller: None,
            ..own_ways(&CHROME.navigation)
        };
        assert_eq!(ways(&row, CURRENT_TAB), [Way::OpenUrl]);
    }

    #[test]
    fn fr3_a_row_that_leaves_out_open_url_params_is_read() {
        use crate::row_data::RowValue;
        let mut row = CHROME.to_row();
        let navigation = row["navigation"].as_object_mut().unwrap();
        navigation.remove("open_url_params");
        navigation.remove("open_url_params_drop");
        navigation.insert("get_controller".into(), "0x5567f90".into());
        navigation.insert("load_url".into(), "0xcd5330".into());
        navigation.insert("add_tab_at".into(), "0xbaab620".into());
        let build = crate::builds::Build::from_row(&row).unwrap();
        assert_eq!(build.navigation.open_url_params, None);
        assert_eq!(build.navigation.load_url, Some(0xcd5330));
        assert_eq!(ways(&build.navigation, CURRENT_TAB), [Way::LoadUrl]);
        assert_eq!(ways(&build.navigation, NEW_BACKGROUND_TAB), [Way::AddTab]);
        // A row from before the three still reads, and opens as it did.
        let older = crate::builds::Build::from_row(&CHROME.to_row()).unwrap();
        assert_eq!(older.navigation.get_controller, None);
        assert_eq!(ways(&older.navigation, CURRENT_TAB), [Way::OpenUrl]);
    }

    #[test]
    fn fr3_a_live_class_table_confirms_a_function_only_at_its_slot() {
        let base = 0x7ff6_0000_0000;
        let mut table = vec![base + 0x10; 17];
        table[OPEN_URL_SLOT] = base + 0x81c7a40;
        table[GET_CONTROLLER_SLOT] = base + 0x81ba2e0;
        let expected = [(OPEN_URL_SLOT, 0x81c7a40), (GET_CONTROLLER_SLOT, 0x81ba2e0)];
        assert!(holds_at(&table, base, &expected));
        // The getter one slot off, or a table too short to have the slot, is refused.
        assert!(!holds_at(
            &table,
            base,
            &[(GET_CONTROLLER_SLOT + 1, 0x81ba2e0)]
        ));
        assert!(!holds_at(&table[..GET_CONTROLLER_SLOT], base, &expected));
        // So is the same function in another image.
        assert!(!holds_at(&table, base + 0x1000, &expected));
        // LoadURL may sit in any slot of the controller's table, where a browser adds virtuals.
        table[16] = base + 0x7a7fae0;
        assert!(holds_anywhere(&table, base, 0x7a7fae0));
        assert!(!holds_anywhere(&table, base, 0x7a7faf0));
    }

    #[test]
    fn fr3_a_link_opened_before_the_active_page_is_known_waits_for_it() {
        let (window, other) = (0x1a2b, 0x3c4d);
        let start = Instant::now();
        let mut waiting = Waiting::new();
        assert!(waiting.is_empty());
        let link = "http://127.0.0.1:9/handoff-start";
        assert_eq!(waiting.push(window, None, link, start), Kept::Waits);
        assert_eq!(
            waiting.push(other, None, "http://127.0.0.1:9/b", start),
            Kept::Waits
        );
        // While the window's page is not known, nothing opens and nothing is lost.
        let (ready, dropped) = waiting.take(window, false, start + Duration::from_secs(1));
        assert!(ready.is_empty() && dropped.is_empty());
        // Once it is known, the window's address opens; the other window's address keeps waiting
        // for its own page.
        let (ready, dropped) = waiting.take(window, true, start + Duration::from_secs(2));
        let urls: Vec<&str> = ready.iter().map(|wait| wait.url.as_str()).collect();
        assert_eq!(urls, [link]);
        assert!(dropped.is_empty());
        assert!(ready[0].opens_in(0x9000));
        assert!(!waiting.is_empty());
        let (ready, _) = waiting.take(window, true, start + Duration::from_secs(2));
        assert!(ready.is_empty());
    }

    #[test]
    fn fr3_only_the_last_address_waits_for_a_windows_active_page() {
        // Tabs opened one after another, each with its address, before the page was known: the
        // active page once known is the last tab, so only the last address can be meant for it.
        let start = Instant::now();
        let mut waiting = Waiting::new();
        assert_eq!(
            waiting.push(1, None, "http://127.0.0.1:9/a", start),
            Kept::Waits
        );
        assert_eq!(
            waiting.push(1, Some(0x7000), "http://127.0.0.1:9/c", start),
            Kept::Replaced("http://127.0.0.1:9/a".to_owned())
        );
        let (ready, _) = waiting.take(1, true, start + Duration::from_secs(1));
        assert_eq!(ready.len(), 1);
        assert_eq!(ready[0].url, "http://127.0.0.1:9/c");
        // An address named for one page opens only while that page is the active one.
        assert!(ready[0].opens_in(0x7000));
        assert!(!ready[0].opens_in(0x9000));
    }

    #[test]
    fn fr3_a_waiting_link_is_bounded_in_time_and_number() {
        let start = Instant::now();
        let mut waiting = Waiting::new();
        assert_eq!(
            waiting.push(1, None, "http://127.0.0.1:9/late", start),
            Kept::Waits
        );
        // It is dropped once it waited too long, even on another window's tick, and never opens
        // late.
        let (ready, dropped) = waiting.take(2, true, start + LONGEST_WAIT + Duration::from_secs(1));
        assert!(ready.is_empty());
        assert_eq!(dropped.len(), 1);
        assert_eq!(dropped[0].url, "http://127.0.0.1:9/late");
        assert!(waiting.is_empty());
        let (ready, _) = waiting.take(1, true, start + LONGEST_WAIT + Duration::from_secs(2));
        assert!(ready.is_empty());
        // At most so many windows wait at once.
        for window in 0..MOST_WAITING as isize {
            assert_eq!(
                waiting.push(window, None, "http://127.0.0.1:9/a", start),
                Kept::Waits
            );
        }
        let more = MOST_WAITING as isize;
        assert_eq!(
            waiting.push(more, None, "http://127.0.0.1:9/more", start),
            Kept::Full
        );
        // A window that waits already still gets its newer address.
        assert!(matches!(
            waiting.push(0, None, "http://127.0.0.1:9/b", start),
            Kept::Replaced(_)
        ));
    }

    #[test]
    fn fr3_a_link_opened_in_a_new_tabs_own_page_is_not_replaced_by_an_older_waiting_address() {
        // An address that waited for whatever page was active, then a new tab whose page Rivet
        // knows: the older address was meant for the page active before, so it gives way and never
        // opens in the new tab later.
        let (window, other) = (0x1a2b, 0x3c4d);
        let start = Instant::now();
        let mut waiting = Waiting::new();
        let older = "http://127.0.0.1:9/older";
        assert_eq!(waiting.push(window, None, older, start), Kept::Waits);
        assert_eq!(
            waiting.push(other, None, "http://127.0.0.1:9/b", start),
            Kept::Waits
        );
        let gave_way = waiting.give_way(window);
        let urls: Vec<&str> = gave_way.iter().map(|wait| wait.url.as_str()).collect();
        assert_eq!(urls, [older]);
        let (ready, dropped) = waiting.take(window, true, start + Duration::from_secs(1));
        assert!(ready.is_empty() && dropped.is_empty());
        // Another window's address still waits for its own page.
        let (ready, _) = waiting.take(other, true, start + Duration::from_secs(1));
        assert_eq!(ready.len(), 1);
        assert!(waiting.is_empty());
        // An address named for one page keeps waiting: it opens only while that page is active.
        assert_eq!(
            waiting.push(window, Some(0x7000), "http://127.0.0.1:9/start", start),
            Kept::Waits
        );
        assert!(waiting.give_way(window).is_empty());
        assert!(!waiting.is_empty());
    }

    #[test]
    fn fr3_the_controller_slots_follow_the_public_headers() {
        // WebContents: PageNavigator's destructor and OpenURL, three getters and setters, then
        // the two GetController overloads before GetBrowserContext in slot 7.
        assert_eq!(OPEN_URL_SLOT, 1);
        assert_eq!(GET_CONTROLLER_SLOT, 5);
        assert_eq!(REFERRER_SIZE, 0x80);
    }
}
