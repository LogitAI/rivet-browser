//! What the browser's own address bar would do with typed text, the page's security state and its
//! page info bubble, done by Chromium's functions for Rivet's address bar.
//!
//! An app window has no `OmniboxView`, but the services behind it belong to the profile:
//! `AutocompleteClassifier` turns typed text into the address the browser would open, with the
//! profile's default search engine for a search, and owns the `AutocompleteController` that does
//! it. Rivet's suggestions are a query on that controller, built as the classifier builds its own.
//! The addresses come from the build's row, each checked against its first bytes before any call.

use std::ffi::c_void;
use std::sync::OnceLock;

use windows_sys::Win32::Foundation::HWND;

use crate::builds::Omnibox as Functions;
use crate::builds::PageInfo;
use crate::builds::Suggest;

/// The loaded build's address bar functions and module base, when its row records them and every
/// first byte matches the loaded module.
fn loaded() -> Option<(&'static Functions, usize)> {
    static LOADED: OnceLock<Option<(&'static Functions, usize)>> = OnceLock::new();
    *LOADED.get_or_init(|| unsafe {
        let functions = crate::builds::current()?.omnibox.as_ref()?;
        let image = crate::chromium::image::recorded()?;
        let ok = functions
            .signatures
            .iter()
            .all(|(rva, bytes)| image.bytes(*rva, bytes.len()) == Some(*bytes));
        crate::trace::trace(&format!("omnibox: recorded functions match: {ok}"));
        ok.then_some((functions, image.base))
    })
}

/// The loaded build's security chip functions and module base, when its row carries them in a part
/// of their own and the first bytes of both match the loaded module.
fn chip() -> Option<(&'static PageInfo, usize)> {
    static CHIP: OnceLock<Option<(&'static PageInfo, usize)>> = OnceLock::new();
    *CHIP.get_or_init(|| unsafe {
        let part = crate::builds::current()?.page_info.as_ref()?;
        let image = crate::chromium::image::recorded()?;
        let ok = first_bytes_match(&[part.security_level, part.show_dialog], |rva, length| {
            image.bytes(rva, length)
        });
        crate::trace::trace(&format!("security chip: recorded functions match: {ok}"));
        ok.then_some((part, image.base))
    })
}

/// The loaded build's part for the autocomplete the browser keeps for the profile, and the module
/// base, when its row carries the part, its input constructor takes a known shape and the first
/// bytes of every function in it match the loaded module.
fn own() -> Option<(&'static Suggest, usize)> {
    static OWN: OnceLock<Option<(&'static Suggest, usize)>> = OnceLock::new();
    *OWN.get_or_init(|| unsafe {
        let part = crate::builds::current()?.suggest.as_ref()?;
        let image = crate::chromium::image::recorded()?;
        let ok = fits(part)
            && first_bytes_match(
                &[
                    part.browser_context,
                    part.classifier_for_profile,
                    part.input_new,
                    part.input_drop,
                    part.start,
                ],
                |rva, length| image.bytes(rva, length),
            );
        crate::trace::trace(&format!(
            "suggestions: the browser's autocomplete functions match: {ok}"
        ));
        ok.then_some((part, image.base))
    })
}

/// Whether the part's input constructor takes a known shape and its flags lie inside the room
/// Rivet gives the input.
fn fits(part: &Suggest) -> bool {
    input_shape(part.input_page_argument).is_some()
        && part.input_prevent_inline < INPUT_ROOM
        && part.input_omit_asynchronous < INPUT_ROOM
        && part.match_size > 0
}

/// Whether every function starts with its recorded bytes. A function recorded without bytes is
/// never taken as checked.
fn first_bytes_match<'a>(
    functions: &[(usize, &[u8])],
    read: impl Fn(usize, usize) -> Option<&'a [u8]>,
) -> bool {
    functions
        .iter()
        .all(|(rva, bytes)| !bytes.is_empty() && read(*rva, bytes.len()) == Some(*bytes))
}

unsafe fn at<T: Copy>(base: usize, rva: usize) -> T {
    std::mem::transmute_copy(&(base + rva))
}

type Pointer = unsafe extern "system" fn(*mut c_void) -> *mut c_void;
/// `Classify(this, text, prefer_keyword, allow_exact_keyword_match, page_classification, match,
/// alternate_nav_url)`. Edge's takes the current page's address and a flag after them. Chromium's
/// leaves the two extra arguments on the stack unread, so both get them.
type Classify = unsafe extern "system" fn(
    *mut c_void,
    *const [usize; 3],
    bool,
    bool,
    i32,
    *mut c_void,
    *mut c_void,
    *const c_void,
    bool,
);
type Construct = unsafe extern "system" fn(*mut c_void) -> *mut c_void;
type ReturnsInto = unsafe extern "system" fn(*mut *mut c_void, *mut c_void) -> *mut *mut c_void;
type Level = unsafe extern "system" fn(*const c_void) -> i32;
/// `chrome_security_state::GetSecurityLevel(WebContents*)`.
type PageLevel = unsafe extern "system" fn(*mut c_void) -> i32;
type Free = unsafe extern "system" fn(*mut c_void);
type ShowPageInfo = unsafe extern "system" fn(*mut c_void, *mut usize, i32, u64) -> bool;

/// `metrics::OmniboxEventProto::OTHER`: a page that is not the new tab page.
const PAGE_OTHER: i32 = 4;

/// Storage for a Chromium object built in place, aligned like any C++ object.
#[repr(C, align(16))]
struct Raw<const N: usize>([u8; N]);

/// A `std::u16string` that borrows `text`. libc++ marks its long form by the top bit of the last
/// byte, and the callee only reads it.
fn borrowed_u16(text: &[u16]) -> [usize; 3] {
    [
        text.as_ptr() as usize,
        text.len(),
        (text.len() + 1) | (1usize << 63),
    ]
}

/// The text of a `GURL`'s spec, a `std::string` at its start.
unsafe fn spec(gurl: *const u8) -> Option<String> {
    let last = *gurl.add(23);
    let (data, size) = if last & 0x80 != 0 {
        (*(gurl as *const *const u8), *(gurl.add(8) as *const usize))
    } else {
        (gurl, last as usize)
    };
    (size <= 1 << 16)
        .then(|| String::from_utf8_lossy(std::slice::from_raw_parts(data, size)).into_owned())
}

unsafe fn active_contents(window: HWND) -> Option<*mut c_void> {
    crate::features::navigation::active_contents(window)
}

/// The address the browser's address bar would open for `text`: a typed address as the browser
/// completes it, a search on the profile's default search engine for anything else. `None` when the
/// build has no recorded classifier.
pub(crate) unsafe fn classify(window: HWND, text: &str) -> Option<String> {
    classify_in(active_contents(window)?, text)
}

/// The address the browser's address bar would open for `text`, with the profile of the page
/// `contents`.
unsafe fn classify_in(contents: *mut c_void, text: &str) -> Option<String> {
    if own().is_some() {
        // `Classify` asks this query of the same controller: no inline completion and only the
        // providers that answer at once. The default match comes first.
        let found = query_in(contents, text, false, false, true)?;
        return found
            .into_iter()
            .next()
            .map(|first| first.destination)
            .filter(|url| !url.is_empty());
    }
    let (f, base) = loaded()?;
    let context = at::<Pointer>(base, f.browser_context)(contents);
    let profile = at::<Pointer>(base, f.profile_from_context)(context);
    let classifier = at::<Pointer>(base, f.classifier_for_profile)(profile);
    if classifier.is_null() {
        return None;
    }
    let wide: Vec<u16> = text.encode_utf16().collect();
    let string = borrowed_u16(&wide);
    let mut found = Box::new(Raw::<0x1000>([0; 0x1000]));
    debug_assert!(f.match_size <= 0x1000);
    let found = found.0.as_mut_ptr().cast::<c_void>();
    at::<Construct>(base, f.match_new)(found);
    // An empty address stands for the current page: the text alone decides what opens.
    crate::features::navigation::with_address("", |current| {
        at::<Classify>(base, f.classify)(
            classifier,
            &string,
            false,
            false,
            PAGE_OTHER,
            found,
            std::ptr::null_mut(),
            current,
            false,
        )
    })?;
    let url = spec(found.cast::<u8>().add(f.match_destination));
    at::<Construct>(base, f.match_drop)(found);
    url.filter(|url| !url.is_empty())
}

/// Opens what was typed as the browser's address bar would.
pub(crate) unsafe fn open_typed(window: HWND, text: &str) -> Option<bool> {
    open_typed_in(window, None, text)
}

/// Opens what was typed as the browser's address bar would, in `page`, the page of a tab Rivet just
/// opened in `window`, where it is known, and otherwise in the window's active page.
pub(crate) unsafe fn open_typed_in(
    window: HWND,
    page: Option<*mut c_void>,
    text: &str,
) -> Option<bool> {
    let url = match page {
        Some(page) => classify_in(page, text)?,
        None => classify(window, text)?,
    };
    crate::trace::trace(&format!("omnibox: {text:?} classified as {url:?}"));
    Some(crate::features::navigation::open_new(window, page, &url))
}

/// The page's `security_state::SecurityLevel` as Chromium computes it for its own address bar.
pub(crate) unsafe fn security_level(window: HWND) -> Option<i32> {
    if let Some((part, base)) = chip() {
        let contents = active_contents(window)?;
        return Some(at::<PageLevel>(base, part.security_level.0)(contents));
    }
    let (f, base) = loaded()?;
    let contents = active_contents(window)?;
    let mut state: *mut c_void = std::ptr::null_mut();
    at::<ReturnsInto>(base, f.visible_security_state)(&mut state, contents);
    if state.is_null() {
        return None;
    }
    let level = at::<Level>(base, f.security_level)(state);
    at::<Construct>(base, f.security_state_drop)(state);
    at::<Free>(base, f.delete)(state);
    Some(level)
}

/// Opens the browser's page info bubble for the active page. The anchor is the location bar's, which
/// an app window resolves to its own frame.
pub(crate) unsafe fn page_info(window: HWND) -> bool {
    let (base, show) = match (chip(), loaded()) {
        (Some((part, base)), _) => (base, part.show_dialog.0),
        (None, Some((f, base))) => (base, f.show_page_info),
        (None, None) => return false,
    };
    let Some(contents) = active_contents(window) else {
        return false;
    };
    // An empty `base::OnceCallback`, passed by address and consumed by the callee, and no setting to
    // highlight: an empty `std::optional`.
    let mut callback: usize = 0;
    const ANCHOR_LOCATION_BAR: i32 = 0;
    crate::features::bubble_anchor::with_page_info(window, || {
        at::<ShowPageInfo>(base, show)(contents, &mut callback, ANCHOR_LOCATION_BAR, 0)
    })
}

/// One suggestion of the browser's autocomplete, as its own dropdown shows it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Suggestion {
    pub contents: String,
    pub description: String,
    pub destination: String,
    /// `fill_into_edit`: the text the browser puts in its field for this match.
    pub fill: String,
    /// `inline_autocompletion`: what the browser shows selected after the typed text when this match
    /// is the default one. Empty when nothing is completed.
    pub inline: String,
}

/// `AutocompleteMatch` starts with its provider, relevance, typed count and deletable flag, then
/// `fill_into_edit`, two more `std::u16string` members and two flags before `destination_url`.
/// Every recorded build keeps `destination_url` at 0x68, so this head is the same in all of them.
/// Chromium has kept `additional_text` or `prefix_autocompletion` next to `inline_autocompletion`
/// over the years, so both strings are read and only the one that completes the typed text into
/// `fill_into_edit` counts.
const MATCH_DESTINATION_WITH_HEAD: usize = 0x68;
const MATCH_FILL_INTO_EDIT: usize = 0x18;
const MATCH_TEXT_AFTER_FILL: [usize; 2] = [0x30, 0x48];

/// The inline completion of `typed` that a default match with `fill_into_edit` and the candidate
/// strings after it stands for: the candidate that, after the typed text, makes the fill. Chromium
/// matches the typed text without regard to case.
pub(crate) fn inline_completion(typed: &str, fill: &str, candidates: &[String]) -> Option<String> {
    if typed.is_empty() || typed.chars().last()?.is_whitespace() {
        return None;
    }
    let lower = |text: &str| {
        text.chars()
            .flat_map(char::to_lowercase)
            .collect::<String>()
    };
    candidates
        .iter()
        .find(|inline| {
            !inline.is_empty()
                && fill.len() == typed.len() + inline.len()
                && fill.ends_with(inline.as_str())
                && fill
                    .get(..typed.len())
                    .is_some_and(|start| lower(start) == lower(typed))
        })
        .cloned()
}

type Allocate = unsafe extern "system" fn(usize) -> *mut c_void;
type WithProfile = unsafe extern "system" fn(*mut c_void, *mut c_void) -> *mut c_void;
/// Chromium returns an `int`, some builds an `int64_t`. Only the
/// low half is kept, which both read the same.
type DefaultProviders = unsafe extern "system" fn(bool) -> i32;
type ControllerNew =
    unsafe extern "system" fn(*mut c_void, *mut *mut c_void, *const Config) -> *mut c_void;
type InputNew = unsafe extern "system" fn(
    *mut c_void,
    *const [usize; 3],
    i32,
    *const c_void,
    bool,
    i32,
    bool,
) -> *mut c_void;
type Start = unsafe extern "system" fn(*mut c_void, *const c_void);

/// `AutocompleteControllerConfig`: the providers, how long a query may run, and three switches.
#[repr(C)]
struct Config {
    /// Chromium reads an `int` here and some builds an `int64_t`, so the upper half is written as zero.
    provider_types: i64,
    stop_timer_duration_us: i64,
    unscoped_open_tab_suggestions: bool,
    disable_ml: bool,
    show_iph_matches: bool,
}

/// The browser's autocomplete of one profile, made once and kept, as the browser keeps the one of
/// its address bar. Building its providers is far slower than a query.
struct Autocomplete {
    profile: usize,
    controller: usize,
    scheme_classifier: usize,
}

thread_local! {
    static AUTOCOMPLETE: std::cell::RefCell<Vec<Autocomplete>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// How many bytes Rivet gives an `AutocompleteInput` it builds.
const INPUT_ROOM: usize = 0x1000;

/// Where the input constructor takes the page classification: right after the text, or after a
/// cursor position that follows the text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InputShape {
    AfterText,
    AfterCursor,
}

/// The shape of a constructor that takes the page classification as this argument, counting
/// `this` as 0.
fn input_shape(page_argument: usize) -> Option<InputShape> {
    match page_argument {
        2 => Some(InputShape::AfterText),
        3 => Some(InputShape::AfterCursor),
        _ => None,
    }
}

/// `AutocompleteInput(text, page_classification, scheme_classifier, https, port, fake_https)`.
/// Every argument after the scheme classifier is a zero word, which reads as false or 0 at any
/// width, and one more zero word than these is harmless to a constructor that reads fewer.
type InputAfterText = unsafe extern "system" fn(
    *mut c_void,
    *const [usize; 3],
    u64,
    *const c_void,
    u64,
    u64,
    u64,
    u64,
) -> *mut c_void;
/// The same constructor with `cursor_position` after the text.
type InputAfterCursor = unsafe extern "system" fn(
    *mut c_void,
    *const [usize; 3],
    u64,
    u64,
    *const c_void,
    u64,
    u64,
    u64,
    u64,
) -> *mut c_void;

/// `std::u16string::npos`: the input does not come with a cursor.
const NO_CURSOR: u64 = u64::MAX;

/// The controller and scheme classifier the profile's `AutocompleteClassifier` owns, for the
/// profile of the page `contents`. A classifier that was shut down holds no controller.
unsafe fn own_autocomplete(
    part: &Suggest,
    base: usize,
    contents: *mut c_void,
) -> Option<(*mut c_void, *const c_void)> {
    // `Profile` has `content::BrowserContext` as its only base, so the page's browser context is
    // its profile.
    let profile = at::<Pointer>(base, part.browser_context.0)(contents);
    if profile.is_null() {
        return None;
    }
    let classifier = at::<Pointer>(base, part.classifier_for_profile.0)(profile);
    if classifier.is_null() {
        return None;
    }
    let classifier = classifier.cast::<u8>();
    let controller = classifier
        .add(part.classifier_controller)
        .cast::<*mut c_void>()
        .read_unaligned();
    let scheme = classifier
        .add(part.classifier_scheme)
        .cast::<*const c_void>()
        .read_unaligned();
    (!controller.is_null() && !scheme.is_null()).then_some((controller, scheme))
}

/// Starts a query of `text` on the browser's own controller, with an input built as `Classify`
/// builds its own: a page that is not the new tab page and no cursor, then the two flags as the
/// caller asks.
unsafe fn start_own(
    part: &Suggest,
    base: usize,
    controller: *mut c_void,
    scheme: *const c_void,
    text: &str,
    inline: bool,
    asynchronous: bool,
) -> Option<()> {
    let shape = input_shape(part.input_page_argument)?;
    let wide: Vec<u16> = text.encode_utf16().collect();
    let string = borrowed_u16(&wide);
    let mut input = Box::new(Raw::<INPUT_ROOM>([0; INPUT_ROOM]));
    let input = input.0.as_mut_ptr().cast::<c_void>();
    let page = PAGE_OTHER as u64;
    match shape {
        InputShape::AfterText => {
            at::<InputAfterText>(base, part.input_new.0)(input, &string, page, scheme, 0, 0, 0, 0);
        }
        InputShape::AfterCursor => {
            at::<InputAfterCursor>(base, part.input_new.0)(
                input, &string, NO_CURSOR, page, scheme, 0, 0, 0, 0,
            );
        }
    }
    *input.cast::<u8>().add(part.input_prevent_inline) = u8::from(!inline);
    *input.cast::<u8>().add(part.input_omit_asynchronous) = u8::from(!asynchronous);
    at::<Start>(base, part.start.0)(controller, input);
    at::<Construct>(base, part.input_drop.0)(input);
    Some(())
}

unsafe fn profile_in(f: &Functions, base: usize, contents: *mut c_void) -> Option<*mut c_void> {
    let context = at::<Pointer>(base, f.browser_context)(contents);
    let profile = at::<Pointer>(base, f.profile_from_context)(context);
    (!profile.is_null()).then_some(profile)
}

unsafe fn autocomplete_for(f: &Functions, base: usize, profile: *mut c_void) -> (usize, usize) {
    if let Some(found) = AUTOCOMPLETE.with(|all| {
        all.borrow()
            .iter()
            .find(|known| known.profile == profile as usize)
            .map(|known| (known.controller, known.scheme_classifier))
    }) {
        return found;
    }
    let allocate = at::<Allocate>(base, f.allocate);
    let client = allocate(f.provider_client_size);
    at::<WithProfile>(base, f.provider_client_new)(client, profile);
    let classifier = allocate(f.scheme_classifier_size);
    at::<WithProfile>(base, f.scheme_classifier_new)(classifier, profile);
    let config = Config {
        provider_types: at::<DefaultProviders>(base, f.default_providers)(false) as u32 as i64,
        stop_timer_duration_us: 1_500_000,
        unscoped_open_tab_suggestions: false,
        disable_ml: false,
        show_iph_matches: false,
    };
    let controller = allocate(f.controller_size);
    // The client goes in as a `std::unique_ptr` passed by address, which the controller takes.
    let mut owned = client;
    at::<ControllerNew>(base, f.controller_new)(controller, &mut owned, &config);
    crate::trace::trace(&format!(
        "omnibox: autocomplete made with providers {:#x}",
        config.provider_types
    ));
    AUTOCOMPLETE.with(|all| {
        all.borrow_mut().push(Autocomplete {
            profile: profile as usize,
            controller: controller as usize,
            scheme_classifier: classifier as usize,
        })
    });
    (controller as usize, classifier as usize)
}

unsafe fn u16_text(value: *const u8) -> String {
    let last = *value.add(23);
    let (data, size) = if last & 0x80 != 0 {
        (
            *(value as *const *const u16),
            *(value.add(8) as *const usize),
        )
    } else {
        (value as *const u16, last as usize)
    };
    if size > 1 << 14 {
        return String::new();
    }
    String::from_utf16_lossy(std::slice::from_raw_parts(data, size))
}

/// The browser's suggestions for `text`, history and typed addresses included, from the providers
/// that answer at once. Suggestions that need the network are left out, so typing never waits.
pub(crate) unsafe fn suggest(window: HWND, text: &str) -> Option<Vec<Suggestion>> {
    suggest_with(window, text, false, false, true)
}

/// The browser's suggestions for `text`, as [`suggest`], letting the browser complete the typed
/// text inline when `inline` is set. Its own address bar asks so while the person types at the end
/// of the text and did not just delete.
pub(crate) unsafe fn suggest_with(
    window: HWND,
    text: &str,
    inline: bool,
    asynchronous: bool,
    start: bool,
) -> Option<Vec<Suggestion>> {
    query_in(active_contents(window)?, text, inline, asynchronous, start)
}

/// Where a match keeps what the list shows, and how far apart the matches lie.
#[derive(Debug, Clone, Copy)]
struct MatchLayout {
    size: usize,
    destination: usize,
    contents: usize,
    description: usize,
}

/// The browser's suggestions for `text` with the profile of the page `contents`, as
/// [`suggest_with`] asks.
unsafe fn query_in(
    contents: *mut c_void,
    text: &str,
    inline: bool,
    asynchronous: bool,
    start: bool,
) -> Option<Vec<Suggestion>> {
    if let Some((part, base)) = own() {
        let (controller, scheme) = own_autocomplete(part, base, contents)?;
        // Without `start` the result of the query last started is read again, as its
        // asynchronous providers add to it, and nothing new is asked.
        if start {
            start_own(part, base, controller, scheme, text, inline, asynchronous)?;
        }
        let layout = MatchLayout {
            size: part.match_size,
            destination: part.match_destination,
            contents: part.match_contents,
            description: part.match_description,
        };
        let result = (controller as usize + part.controller_published_result) as *const usize;
        return read_result(result, layout, text, inline);
    }
    let (f, base) = loaded()?;
    let profile = profile_in(f, base, contents)?;
    let (controller, classifier) = autocomplete_for(f, base, profile);
    if start {
        let wide: Vec<u16> = text.encode_utf16().collect();
        let string = borrowed_u16(&wide);
        let mut input = Box::new(Raw::<0x800>([0; 0x800]));
        let input = input.0.as_mut_ptr().cast::<c_void>();
        at::<InputNew>(base, f.input_new)(
            input,
            &string,
            PAGE_OTHER,
            classifier as *const c_void,
            false,
            0,
            false,
        );
        *input.cast::<u8>().add(f.input_prevent_inline) = u8::from(!inline);
        // The history providers' slower pass and the search engine's suggestions answer after Start
        // returns. With `asynchronous` the browser runs them, as its own address bar does, and their
        // matches reach the published result later, read again without `start`.
        *input.cast::<u8>().add(f.input_omit_asynchronous) = u8::from(!asynchronous);
        at::<Start>(base, f.start)(controller as *mut c_void, input);
        at::<Construct>(base, f.input_drop)(input);
    }

    let layout = MatchLayout {
        size: f.match_size,
        destination: f.match_destination,
        contents: f.match_contents,
        description: f.match_description,
    };
    let result = (controller + f.controller_published_result) as *const usize;
    read_result(result, layout, text, inline)
}

/// The suggestions an `AutocompleteResult` at `result` holds, for the typed `text`.
/// `AutocompleteResult` starts with its `std::vector<AutocompleteMatch>`.
unsafe fn read_result(
    result: *const usize,
    layout: MatchLayout,
    text: &str,
    inline: bool,
) -> Option<Vec<Suggestion>> {
    let count = match_count(*result, *result.add(1), layout.size)?;
    let begin = *result;
    let mut out = Vec::new();
    for index in 0..count {
        let one = (begin + index * layout.size) as *const u8;
        let head = layout.destination == MATCH_DESTINATION_WITH_HEAD;
        let fill = if head {
            u16_text(one.add(MATCH_FILL_INTO_EDIT))
        } else {
            String::new()
        };
        // Only the default match, the first one, is completed inline.
        let inline = if head && inline && index == 0 {
            let candidates: Vec<String> = MATCH_TEXT_AFTER_FILL
                .iter()
                .map(|at| u16_text(one.add(*at)))
                .collect();
            inline_completion(text, &fill, &candidates).unwrap_or_default()
        } else {
            String::new()
        };
        out.push(Suggestion {
            contents: u16_text(one.add(layout.contents)),
            description: u16_text(one.add(layout.description)),
            destination: spec(one.add(layout.destination)).unwrap_or_default(),
            fill,
            inline,
        });
    }
    Some(out)
}

/// How many matches a `std::vector<AutocompleteMatch>` whose first two words are `begin` and
/// `second` holds. Recent Chromium builds libc++ with the vector that keeps its size: data, size,
/// capacity. Older ones keep its end: begin, end, capacity. A size is never an address, so the
/// second word tells which. More than 64 matches is not a result.
pub(crate) fn match_count(begin: usize, second: usize, match_size: usize) -> Option<usize> {
    if begin == 0 || match_size == 0 {
        return None;
    }
    let count = if second >= begin && second > 64 {
        let bytes = second - begin;
        (bytes % match_size == 0).then_some(bytes / match_size)?
    } else {
        second
    };
    (count <= 64).then_some(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fr12_suggestions_are_counted_from_a_sized_or_an_ended_vector() {
        let begin = 0x1000_0000;
        assert_eq!(match_count(begin, 3, 0x6C0), Some(3));
        assert_eq!(match_count(begin, begin + 3 * 0x6F0, 0x6F0), Some(3));
        assert_eq!(match_count(begin, begin, 0x6F0), Some(0));
        assert_eq!(match_count(begin, begin + 5, 0x6F0), None);
        assert_eq!(match_count(begin, begin + 65 * 0x6F0, 0x6F0), None);
        assert_eq!(match_count(0, 3, 0x6C0), None);
    }

    /// Writes a libc++ string in its long form, `length` units at `data`, at `at` of a match.
    fn put_string(words: &mut [usize], at: usize, data: usize, length: usize) {
        words[at / 8] = data;
        words[at / 8 + 1] = length;
        words[at / 8 + 2] = (length + 1) | (1usize << 63);
    }

    #[test]
    fn fr12_suggestions_are_read_from_a_published_result_with_the_rows_match_layout() {
        let layout = MatchLayout {
            size: 0x100,
            destination: MATCH_DESTINATION_WITH_HEAD,
            contents: 0xA0,
            description: 0xB8,
        };
        let units = |text: &str| -> Vec<u16> { text.encode_utf16().collect() };
        let (fill, rest, shown, title, typed) = (
            units("example.com"),
            units("mple.com"),
            units("example.com"),
            units("Example"),
            units("exa"),
        );
        let page = b"https://example.com/";
        let search = b"https://search.example/?q=exa";
        let mut words = vec![0usize; 2 * 0x100 / 8];
        put_string(
            &mut words,
            MATCH_FILL_INTO_EDIT,
            fill.as_ptr() as usize,
            fill.len(),
        );
        put_string(&mut words, 0x30, rest.as_ptr() as usize, rest.len());
        put_string(&mut words, 0x68, page.as_ptr() as usize, page.len());
        put_string(&mut words, 0xA0, shown.as_ptr() as usize, shown.len());
        put_string(&mut words, 0xB8, title.as_ptr() as usize, title.len());
        let second = &mut words[0x100 / 8..];
        put_string(second, 0x68, search.as_ptr() as usize, search.len());
        put_string(second, 0xA0, typed.as_ptr() as usize, typed.len());
        // A sized vector: its data, two matches and its capacity.
        let result = [words.as_ptr() as usize, 2, 2];
        let found = unsafe { read_result(result.as_ptr(), layout, "exa", true) }.unwrap();
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].destination, "https://example.com/");
        assert_eq!(found[0].contents, "example.com");
        assert_eq!(found[0].description, "Example");
        assert_eq!(found[0].fill, "example.com");
        assert_eq!(found[0].inline, "mple.com");
        assert_eq!(found[1].destination, "https://search.example/?q=exa");
        assert_eq!(found[1].contents, "exa");
        assert_eq!(found[1].description, "");
        // Only the default match completes the typed text.
        assert_eq!(found[1].inline, "");
        let found = unsafe { read_result(result.as_ptr(), layout, "exa", false) }.unwrap();
        assert_eq!(found[0].inline, "");
    }

    const CODE: &[u8] = &[0x56, 0x57];

    fn suggest_part(page_argument: usize, prevent_inline: usize) -> Suggest {
        let function = (0x1000, CODE);
        Suggest {
            browser_context: function,
            classifier_for_profile: function,
            classifier_controller: 0x8,
            classifier_scheme: 0x10,
            input_new: function,
            input_page_argument: page_argument,
            input_drop: function,
            input_prevent_inline: prevent_inline,
            input_omit_asynchronous: prevent_inline + 3,
            start: function,
            controller_published_result: 0x648,
            match_size: 0x690,
            match_destination: 0x68,
            match_contents: 0x2A0,
            match_description: 0x2D0,
        }
    }

    #[test]
    fn fr12_the_input_is_built_with_the_page_classification_where_the_constructor_takes_it() {
        assert_eq!(input_shape(2), Some(InputShape::AfterText));
        assert_eq!(input_shape(3), Some(InputShape::AfterCursor));
        for unknown in [0, 1, 4, 0x58] {
            assert_eq!(input_shape(unknown), None, "{unknown}");
        }
        assert!(fits(&suggest_part(2, 0x1B0)));
        assert!(fits(&suggest_part(3, 0x228)));
        // An unknown shape, or a flag past the room the input gets, leaves the part unused.
        assert!(!fits(&suggest_part(0x58, 0x1B0)));
        assert!(!fits(&suggest_part(2, INPUT_ROOM - 1)));
    }

    #[test]
    fn fr12_inline_completion_is_the_rest_of_the_default_match_after_the_typed_text() {
        let fill = "example.com/page-a.html";
        let found = |typed: &str, candidates: &[&str]| {
            let candidates: Vec<String> = candidates.iter().map(|c| c.to_string()).collect();
            inline_completion(typed, fill, &candidates)
        };
        assert_eq!(
            found("exa", &["", "mple.com/page-a.html"]),
            Some("mple.com/page-a.html".into())
        );
        assert_eq!(
            found("EXA", &["mple.com/page-a.html", ""]),
            Some("mple.com/page-a.html".into())
        );
        // A string that does not complete the typed text into the fill is not the completion.
        assert_eq!(found("exa", &["Example", "page-a.html"]), None);
        assert_eq!(found("exa", &["", ""]), None);
        assert_eq!(found("", &["example.com/page-a.html"]), None);
        assert_eq!(found("exa ", &["mple.com/page-a.html"]), None);
    }

    #[test]
    fn fr12_every_recorded_match_keeps_the_head_inline_completion_is_read_from() {
        for build in crate::builds::compiled() {
            if let Some(known) = build.omnibox.as_ref() {
                assert_eq!(
                    known.match_destination, MATCH_DESTINATION_WITH_HEAD,
                    "{}",
                    build.browser
                );
            }
        }
    }

    #[test]
    fn fr12_controller_config_keeps_its_switches_after_a_64_bit_provider_field() {
        // Chromium's `int` and the `int64_t` of some builds both start the config, and the timer sits at 8 in both.
        assert_eq!(std::mem::offset_of!(Config, provider_types), 0);
        assert_eq!(std::mem::offset_of!(Config, stop_timer_duration_us), 8);
        assert_eq!(
            std::mem::offset_of!(Config, unscoped_open_tab_suggestions),
            0x10
        );
        assert_eq!(std::mem::offset_of!(Config, show_iph_matches), 0x12);
    }

    #[test]
    fn fr12_typed_text_is_passed_to_chromium_as_a_borrowed_long_u16string() {
        let text: Vec<u16> = "검색 words".encode_utf16().collect();
        let string = borrowed_u16(&text);
        assert_eq!(string[0], text.as_ptr() as usize);
        assert_eq!(string[1], text.len());
        assert_eq!(string[2].to_le_bytes()[7] & 0x80, 0x80);
    }

    #[test]
    fn fr12_a_security_chip_function_is_called_only_after_its_first_bytes_match() {
        let code = [0x56u8, 0x57, 0x53, 0x48];
        let read = |rva: usize, length: usize| code.get(rva..rva + length);
        assert!(first_bytes_match(
            &[(0, &code[..2]), (1, &code[1..3])],
            read
        ));
        // A part that was cleared keeps no bytes, and nothing is checked against no bytes.
        assert!(!first_bytes_match(&[(0, &code[..2]), (2, &[][..])], read));
        assert!(!first_bytes_match(&[(0, &[0x41u8][..])], read));
        assert!(!first_bytes_match(&[(3, &code[..2])], read));
    }

    #[test]
    fn fr12_every_recorded_function_has_its_first_bytes() {
        for build in crate::builds::compiled() {
            let Some(known) = build.omnibox.as_ref() else {
                continue;
            };
            assert!(known.match_size <= 0x1000);
            for rva in [
                known.classify,
                known.classifier_for_profile,
                known.show_page_info,
                known.security_level,
            ] {
                assert!(
                    known.signatures.iter().any(|(at, _)| *at == rva),
                    "{} {:?}",
                    build.browser,
                    build.version
                );
            }
        }
    }
}
