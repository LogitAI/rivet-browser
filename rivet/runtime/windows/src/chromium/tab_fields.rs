//! Learns, from a browser window's live objects, where the window keeps its browser, its tab strip
//! model and its active tab, so a row needs no getter for them.
//!
//! Each step follows public Chromium source:
//!
//! - `BrowserView` keeps its browser in `raw_ptr<BrowserWindowInterface> browser_`
//!   (`chrome/browser/ui/views/frame/browser_view.h`).
//! - `Browser` owns `std::unique_ptr<TabStripModel> tab_strip_model_` and the model's delegate
//!   (`chrome/browser/ui/browser.h`). The model keeps that delegate in `delegate_`
//!   (`chrome/browser/ui/tabs/tab_strip_model.h`), and the delegate, a
//!   `BrowserTabStripModelDelegate`, keeps the same `raw_ptr<BrowserWindowInterface> browser_`
//!   (`chrome/browser/ui/browser_tab_strip_model_delegate.h`). So the browser's model holds an
//!   object that holds the browser back.
//! - The model keeps its selection in a `TabStripModelSelectionState`, which declares
//!   `active_tab_` right before `anchor_tab_` and holds no other tab by itself
//!   (`chrome/browser/ui/tabs/tab_strip_model_selection_state.h`). Of the model's fields that
//!   hold its tab, the first is the active one.
//! - A tab is a `TabModel`. It keeps its page in `contents_owned_` and `contents_` and its model in
//!   `owning_model_` (`chrome/browser/ui/tabs/tab_model.h`).
//! - A page is a `WebContentsImpl`. Its class table holds `GetTitle` and `GetLastCommittedURL`,
//!   which the row records, so a page is known by its first word.
//!
//! Learning only reads memory. Every step takes the one object its fields hold: two different
//! objects leave the step unknown, and learning tries again later. What is learned is then
//! confirmed by a second fact: the model's own `GetWebContentsAt` must give the active tab's page
//! among its pages. Where the row still has the getters, they must give the same objects.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Reads of the browser's memory that learning needs.
pub(crate) trait Memory {
    /// The word at `address`, or `None` when it cannot be read.
    fn word(&self, address: usize) -> Option<usize>;
    /// Whether the object at `address` begins with a class table of the browser module.
    fn is_object(&self, address: usize) -> bool;
    /// Whether the object at `address` is a page, a `WebContentsImpl`.
    fn is_page(&self, address: usize) -> bool;
}

/// How far into the browser view its browser field is looked for. The browser allocates objects of
/// one size side by side, so a reach longer than the object would read the next window's view.
const VIEW_REACH: usize = 0x800;
/// How far into the browser its model field is looked for.
const BROWSER_REACH: usize = 0x400;
/// How far into the model its tab and delegate fields are looked for.
const MODEL_REACH: usize = 0x200;
/// How far into a tab its page and model fields are looked for. They follow the tab's two bases,
/// and the reach stays inside the tab, so the next tab's page is never read as this one's.
const TAB_REACH: usize = 0x100;
/// How far into the delegate its browser field is looked for.
const DELEGATE_REACH: usize = 0x80;

/// Where a window keeps what the tab calls need, as offsets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TabFields {
    /// The browser view's field that holds the browser.
    pub browser_in_view: usize,
    /// The browser's field that holds its tab strip model, from the pointer the view holds.
    pub model_in_browser: usize,
    /// The model's field that holds its active tab.
    pub active_in_model: usize,
    /// The tab's field that holds its page.
    pub page_in_tab: usize,
}

/// What learning found in one window: the fields and the objects they led to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Learned {
    pub fields: TabFields,
    /// Every field of the browser view that holds the browser.
    pub browser_fields: Vec<usize>,
    pub browser: usize,
    pub model: usize,
    pub tab: usize,
    pub page: usize,
}

/// The fields of `object` within `reach` whose word is `value`. Reading stops where the object's
/// memory stops.
pub(crate) fn fields_holding<M: Memory>(
    memory: &M,
    object: usize,
    reach: usize,
    value: usize,
) -> Vec<usize> {
    (0..reach)
        .step_by(8)
        .map_while(|field| memory.word(object + field).map(|word| (field, word)))
        .filter(|(_, word)| *word == value)
        .map(|(field, _)| field)
        .collect()
}

fn holds<M: Memory>(memory: &M, object: usize, reach: usize, value: usize) -> bool {
    value != 0 && !fields_holding(memory, object, reach, value).is_empty()
}

/// The one object that fields hold, from (field, object, what was found with it) in field order:
/// every field that holds it, the object, and what was found with its first field. `None` when no
/// field holds one, or when two fields hold different objects.
pub(crate) fn only_one<T>(candidates: Vec<(usize, usize, T)>) -> Option<(Vec<usize>, usize, T)> {
    let mut found: Option<(Vec<usize>, usize, T)> = None;
    for (field, object, with) in candidates {
        if let Some((fields, known, _)) = found.as_mut() {
            if *known != object {
                return None;
            }
            fields.push(field);
            continue;
        }
        found = Some((vec![field], object, with));
    }
    found
}

/// The pointer-like words of `object` within `reach`, as (field, word), that `accept` takes.
fn pointers<M: Memory>(
    memory: &M,
    object: usize,
    reach: usize,
    accept: &mut dyn FnMut(usize) -> bool,
) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    for field in (0..reach).step_by(8) {
        let Some(word) = memory.word(object + field) else {
            break;
        };
        if word == 0 || word == object || word % 8 != 0 {
            continue;
        }
        if accept(word) {
            out.push((field, word));
        }
    }
    out
}

/// The page a tab holds, as (first field, page), when the object at `tab` holds `model` and exactly
/// one page.
fn page_of<M: Memory>(memory: &M, tab: usize, model: usize) -> Option<(usize, usize)> {
    if !holds(memory, tab, TAB_REACH, model) {
        return None;
    }
    let pages = pointers(memory, tab, TAB_REACH, &mut |word: usize| {
        memory.is_page(word)
    });
    let candidates: Vec<_> = pages
        .into_iter()
        .map(|(field, page)| (field, page, ()))
        .collect();
    only_one(candidates).map(|(fields, page, ())| (fields[0], page))
}

/// What a model gave: the fields that hold its tab, the tab, and its page as (field, page).
type TabFound = (Vec<usize>, usize, (usize, usize));

/// The active tab among the tabs a model's fields hold. One tab, held at one or more fields, is
/// the active tab. Two tabs are the active and the anchor tab of the selection only when each is
/// held at one field and those fields are next to each other: `ListSelectionModel` declares
/// `active_tab_` right before `anchor_tab_`, so the first is the active one. Anything else gives
/// nothing.
pub(crate) fn active_of<T>(candidates: Vec<(usize, usize, T)>) -> Option<(Vec<usize>, usize, T)> {
    let objects: std::collections::BTreeSet<usize> =
        candidates.iter().map(|(_, object, _)| *object).collect();
    if objects.len() != 2 || candidates.len() != 2 {
        return only_one(candidates);
    }
    let mut sorted = candidates;
    sorted.sort_by_key(|(field, _, _)| *field);
    let (first, second) = (sorted[0].0, sorted[1].0);
    if second != first + 8 {
        return None;
    }
    let (field, object, with) = sorted.swap_remove(0);
    Some((vec![field], object, with))
}

/// What a browser's model gave: the fields that hold it, the model, and its tab.
type ModelFound = (Vec<usize>, usize, TabFound);

/// One search over a window's objects. The same object is reached along many paths: the view
/// holds its browser and many other objects, and each of them holds the profile, the widget and
/// more. What one object gave is kept for the rest of the search, so it is read once. Keeping it
/// changes no answer, since every step depends only on the object it reads.
struct Search<'a, M: Memory> {
    memory: &'a M,
    /// The objects an object holds within the model reach, as (field, object).
    objects: RefCell<HashMap<usize, Vec<(usize, usize)>>>,
    /// The words of an object within the delegate reach, up to where its memory stops.
    words: RefCell<HashMap<usize, Vec<usize>>>,
    /// What each model gave as its tab.
    tabs: RefCell<HashMap<usize, Option<TabFound>>>,
    /// What each browser gave as its model.
    models: RefCell<HashMap<usize, Option<ModelFound>>>,
}

impl<'a, M: Memory> Search<'a, M> {
    fn new(memory: &'a M) -> Self {
        Self {
            memory,
            objects: RefCell::new(HashMap::new()),
            words: RefCell::new(HashMap::new()),
            tabs: RefCell::new(HashMap::new()),
            models: RefCell::new(HashMap::new()),
        }
    }

    /// The objects `object` holds within the model reach.
    fn objects_in(&self, object: usize) -> Vec<(usize, usize)> {
        let known = self.objects.borrow().get(&object).cloned();
        if let Some(known) = known {
            return known;
        }
        let memory = self.memory;
        let found = pointers(memory, object, MODEL_REACH, &mut |word: usize| {
            memory.is_object(word)
        });
        self.objects.borrow_mut().insert(object, found.clone());
        found
    }

    /// Whether `delegate` holds `browser` within the delegate reach.
    fn holds_browser(&self, delegate: usize, browser: usize) -> bool {
        let known = self.words.borrow().get(&delegate).cloned();
        let words = match known {
            Some(words) => words,
            None => {
                let words: Vec<usize> = (0..DELEGATE_REACH)
                    .step_by(8)
                    .map_while(|field| self.memory.word(delegate + field))
                    .collect();
                self.words.borrow_mut().insert(delegate, words.clone());
                words
            }
        };
        browser != 0 && words.contains(&browser)
    }

    /// Whether `model` holds an object other than the browser that holds `browser` back, as the
    /// model's delegate does.
    fn has_delegate(&self, model: usize, browser: usize) -> bool {
        self.objects_in(model)
            .into_iter()
            .filter(|(_, delegate)| *delegate != browser)
            .any(|(_, delegate)| self.holds_browser(delegate, browser))
    }

    /// The tab a model holds: the fields of `model` that hold it, the tab, and its page as (field,
    /// page). A tab is an object that holds the model back and one page.
    fn tab_of(&self, model: usize) -> Option<TabFound> {
        let known = self.tabs.borrow().get(&model).cloned();
        if let Some(known) = known {
            return known;
        }
        let mut candidates = Vec::new();
        for (field, tab) in self.objects_in(model) {
            if let Some(page) = page_of(self.memory, tab, model) {
                candidates.push((field, tab, page));
            }
        }
        let found = active_of(candidates);
        self.tabs.borrow_mut().insert(model, found.clone());
        found
    }

    /// The model a browser holds: an object whose delegate holds the browser back and which holds
    /// one tab.
    fn model_of(&self, browser: usize) -> Option<ModelFound> {
        let known = self.models.borrow().get(&browser).cloned();
        if let Some(known) = known {
            return known;
        }
        let memory = self.memory;
        let mut candidates = Vec::new();
        for (field, model) in pointers(memory, browser, BROWSER_REACH, &mut |_: usize| true) {
            if !self.has_delegate(model, browser) {
                continue;
            }
            if let Some(tab) = self.tab_of(model) {
                candidates.push((field, model, tab));
            }
        }
        let found = only_one(candidates);
        self.models.borrow_mut().insert(browser, found.clone());
        found
    }
}

/// Learns the tab fields from the browser view at `view`: the one object among its fields whose
/// model is found, that model, the model's tab and the tab's page.
pub(crate) fn learn<M: Memory>(memory: &M, view: usize) -> Option<Learned> {
    let search = Search::new(memory);
    let mut candidates = Vec::new();
    for (field, browser) in pointers(memory, view, VIEW_REACH, &mut |word: usize| {
        memory.is_object(word)
    }) {
        if let Some(model) = search.model_of(browser) {
            candidates.push((field, browser, model));
        }
    }
    let (browser_fields, browser, (model_fields, model, (tab_fields, tab, (page_field, page)))) =
        only_one(candidates)?;
    Some(Learned {
        fields: TabFields {
            browser_in_view: browser_fields[0],
            model_in_browser: model_fields[0],
            active_in_model: tab_fields[0],
            page_in_tab: page_field,
        },
        browser_fields,
        browser,
        model,
        tab,
        page,
    })
}

/// The pages `page_at` gives from index 0 until it gives none, as `GetWebContentsAt` answers
/// null for an index past the last tab. `None` when it gives more than `most`.
pub(crate) fn pages_until_none(
    page_at: &mut dyn FnMut(i32) -> usize,
    most: i32,
) -> Option<Vec<usize>> {
    let mut pages = Vec::new();
    for index in 0..=most {
        match page_at(index) {
            0 => return Some(pages),
            page => pages.push(page),
        }
    }
    None
}

/// The second fact: the active tab's page is one of the model's pages, each of which is a page and
/// none twice.
pub(crate) fn confirm(page: usize, pages: &[usize], is_page: &dyn Fn(usize) -> bool) -> bool {
    let distinct = pages
        .iter()
        .enumerate()
        .all(|(index, each)| !pages[..index].contains(each));
    page != 0 && pages.contains(&page) && distinct && pages.iter().all(|each| is_page(*each))
}

/// What the tab fields became in this process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Settled {
    /// Not learned yet. A row value stands meanwhile, and a feature without one waits.
    Waiting,
    /// Learned, confirmed and, where the row has the getters, agreed with them.
    Known(TabFields),
    /// Learning gave nothing after every try, so the row's values stand alone.
    RowAlone,
    /// Learning and the row disagree, so neither is used.
    Refused,
}

/// How many times learning is tried before a row that has the values decides alone.
const TRIES: u32 = 20;
/// How long after a try the next one may come, and after that many tries, for a row without the
/// values, which has to keep waiting for them.
const PAUSE: Duration = Duration::from_millis(500);
const LONG_PAUSE: Duration = Duration::from_secs(5);
/// How many words one search may read.
const MOST_READS: usize = 4_000_000;
/// How many tabs the model's pages are read for at most.
pub(crate) const MOST_TABS: i32 = 4096;

struct State {
    settled: Settled,
    tries: u32,
    last: Option<Instant>,
}

static STATE: std::sync::Mutex<State> = std::sync::Mutex::new(State {
    settled: Settled::Waiting,
    tries: 0,
    last: None,
});

fn state() -> std::sync::MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|error| error.into_inner())
}

/// What the tab fields are now.
pub(crate) fn settled() -> Settled {
    state().settled
}

/// What a try checks besides the memory it reads.
pub(crate) struct Checks<'a> {
    /// The page the model at the first argument gives at an index through its own
    /// `GetWebContentsAt`, or zero.
    pub page_at: &'a dyn Fn(usize, i32) -> usize,
    /// Whether the row's own getters, where the row has them, give the same objects and the same
    /// tab count. `Err` says which one did not.
    pub row_agrees: &'a dyn Fn(&Learned, usize) -> Result<(), String>,
    /// Whether the row has every value learning stands in for, so it may decide alone once
    /// learning has given nothing after every try.
    pub row_decides: bool,
}

/// The browser's memory, read only where it can be read.
struct Live {
    ranges: crate::chromium::reflect::Ranges,
    /// `GetTitle` and `GetLastCommittedURL` of a page, as addresses.
    title: usize,
    committed: usize,
    /// Class tables already judged, and whether each is a page's.
    tables: RefCell<HashMap<usize, bool>>,
    reads: Cell<usize>,
}

/// How many slots of a class table are read when telling a page.
const PAGE_SLOTS: usize = 256;

impl Live {
    fn exhausted(&self) -> bool {
        self.reads.get() > MOST_READS
    }

    fn in_code(&self, address: usize) -> bool {
        address >= self.ranges.text.0 && address < self.ranges.text.1
    }
}

impl Memory for Live {
    fn word(&self, address: usize) -> Option<usize> {
        let reads = self.reads.get() + 1;
        self.reads.set(reads);
        if reads > MOST_READS {
            return None;
        }
        crate::chromium::memory::read_word(address)
    }

    fn is_object(&self, address: usize) -> bool {
        crate::chromium::reflect::is_object(&self.ranges, address)
    }

    fn is_page(&self, address: usize) -> bool {
        if !self.is_object(address) {
            return false;
        }
        let Some(table) = crate::chromium::memory::read_word(address) else {
            return false;
        };
        if let Some(known) = self.tables.borrow().get(&table) {
            return *known;
        }
        // The table ends where its slots stop pointing at code.
        let slots: Vec<usize> = (0..PAGE_SLOTS)
            .map_while(|slot| crate::chromium::memory::read_word(table + slot * 8))
            .take_while(|slot| self.in_code(*slot))
            .collect();
        let page = slots.contains(&self.title) && slots.contains(&self.committed);
        self.tables.borrow_mut().insert(table, page);
        page
    }
}

/// A row address that the build has.
fn recorded(value: usize) -> Option<usize> {
    (value != 0 && value != crate::builds::ABSENT).then_some(value)
}

/// The search a worker thread ran last, waiting for the UI thread to confirm it: the view it
/// started from and what it found.
static FOUND: std::sync::Mutex<Option<(usize, Option<Learned>)>> = std::sync::Mutex::new(None);
/// Whether a search is running on a worker thread.
static SEARCHING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Tries once to learn the tab fields from the browser view at `view`, unless they are settled or
/// the last try was too recent. The search reads many words, so it runs on a worker thread and
/// only reads memory; the browser's UI thread then confirms what it found with the model's own
/// calls on a later try, since only that thread may call into the browser's objects.
pub(crate) fn try_learn(view: usize, checks: &Checks) {
    let found = FOUND
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .take();
    if let Some((searched, learned)) = found {
        let outcome = match learned {
            Some(learned) if searched == view => confirm_now(&learned, checks),
            _ => Ok(None),
        };
        settle(outcome, checks);
        return;
    }
    {
        let mut state = state();
        let pause = if state.tries < TRIES {
            PAUSE
        } else {
            LONG_PAUSE
        };
        if state.settled != Settled::Waiting
            || state.last.is_some_and(|last| last.elapsed() < pause)
        {
            return;
        }
        if SEARCHING.swap(true, std::sync::atomic::Ordering::AcqRel) {
            return;
        }
        state.last = Some(Instant::now());
        state.tries += 1;
    }
    let spawned = std::thread::Builder::new()
        .name("rivet-tab-fields".into())
        .spawn(move || {
            let began = Instant::now();
            let learned = search(view);
            crate::trace::trace(&format!(
                "tab fields: search took {} us on a worker thread",
                began.elapsed().as_micros()
            ));
            *FOUND.lock().unwrap_or_else(|error| error.into_inner()) = Some((view, learned));
            SEARCHING.store(false, std::sync::atomic::Ordering::Release);
        });
    if spawned.is_err() {
        SEARCHING.store(false, std::sync::atomic::Ordering::Release);
    }
}

/// Records what one try gave.
fn settle(outcome: Result<Option<TabFields>, String>, checks: &Checks) {
    let mut state = state();
    match outcome {
        Ok(Some(fields)) => {
            crate::trace::trace(&format!("tab fields: learned {fields:x?}"));
            state.settled = Settled::Known(fields);
        }
        Ok(None) if state.tries >= TRIES && checks.row_decides => {
            crate::trace::trace("tab fields: not learned after every try, so the row decides");
            state.settled = Settled::RowAlone;
        }
        Ok(None) => {}
        Err(why) => {
            crate::trace::trace(&format!(
                "tab fields: {why}, so neither they nor the row's getters are used"
            ));
            state.settled = Settled::Refused;
        }
    }
}

/// The browser's memory as the build lets it be read, or `None` before the module is known.
fn live() -> Option<Live> {
    let (Some(image), Some(ranges)) = (
        crate::chromium::image::recorded(),
        crate::chromium::window_views::module_ranges(),
    ) else {
        return None;
    };
    let tabs = &crate::builds::get().tabs;
    let (Some(title), Some(committed)) = (recorded(tabs.title), recorded(tabs.last_committed_url))
    else {
        return None;
    };
    Some(Live {
        ranges,
        title: image.base + title,
        committed: image.base + committed,
        tables: RefCell::new(HashMap::new()),
        reads: Cell::new(0),
    })
}

/// The search of one try, which only reads memory.
fn search(view: usize) -> Option<Learned> {
    let live = live()?;
    let learned = learn(&live, view);
    if live.exhausted() {
        crate::trace::trace("tab fields: a try read too much and was dropped");
        return None;
    }
    learned
}

/// Confirms on the UI thread what a search found: `Ok(None)` when it does not hold.
fn confirm_now(learned: &Learned, checks: &Checks) -> Result<Option<TabFields>, String> {
    let Some(live) = live() else {
        return Ok(None);
    };
    let mut page_at = |index: i32| (checks.page_at)(learned.model, index);
    let Some(pages) = pages_until_none(&mut page_at, MOST_TABS) else {
        return Ok(None);
    };
    if !confirm(learned.page, &pages, &|page: usize| live.is_page(page)) {
        crate::trace::trace(&format!(
            "tab fields: the model's pages {pages:x?} do not confirm the active page {:#x}",
            learned.page
        ));
        return Ok(None);
    }
    (checks.row_agrees)(learned, pages.len())?;
    crate::trace::trace(&format!(
        "tab fields: browser {:#x} at {:x?} of the view, model {:#x}, active tab {:#x}, page {:#x}          among {} pages",
        learned.browser,
        learned.browser_fields,
        learned.model,
        learned.tab,
        learned.page,
        pages.len()
    ));
    Ok(Some(learned.fields))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Browser memory as plain words, with the objects that have a class table and the pages.
    #[derive(Default)]
    struct Words {
        words: HashMap<usize, usize>,
        objects: Vec<usize>,
        pages: Vec<usize>,
    }

    impl Words {
        fn set(&mut self, address: usize, value: usize) {
            self.words.insert(address, value);
        }
        fn object(&mut self, at: usize) {
            self.objects.push(at);
            self.set(at, 0x1_4000_0000 + at);
        }
        fn page(&mut self, at: usize) {
            self.object(at);
            self.pages.push(at);
        }
    }

    impl Memory for Words {
        fn word(&self, address: usize) -> Option<usize> {
            // Objects are blocks of 0x10000 bytes: every address inside one reads, zero where
            // nothing is set.
            let block = address & !0xFFFF;
            self.words
                .keys()
                .any(|known| (known & !0xFFFF) == block)
                .then(|| self.words.get(&address).copied().unwrap_or(0))
        }
        fn is_object(&self, address: usize) -> bool {
            self.objects.contains(&address)
        }
        fn is_page(&self, address: usize) -> bool {
            self.pages.contains(&address)
        }
    }

    const VIEW: usize = 0x10_0000;
    const BROWSER: usize = 0x20_0000;
    const MODEL: usize = 0x30_0000;
    const DELEGATE: usize = 0x40_0000;
    const TAB: usize = 0x50_0000;
    const PAGE: usize = 0x60_0000;
    const OTHER_TAB: usize = 0x70_0000;
    const OTHER_PAGE: usize = 0x80_0000;
    const TOOLBAR: usize = 0x90_0000;
    const PROFILE: usize = 0xA0_0000;

    /// A window laid out as Chrome 156 keeps it: the view's browser at 0x560, the model 0x30 into
    /// the browser, the delegate right before it, the selection's active and anchor tab, and a tab
    /// that holds its page three times and its model once.
    fn window() -> Words {
        let mut memory = Words::default();
        for object in [VIEW, BROWSER, DELEGATE, TOOLBAR, PROFILE] {
            memory.object(object);
        }
        memory.object(TAB);
        memory.object(OTHER_TAB);
        memory.page(PAGE);
        memory.page(OTHER_PAGE);
        // The model has no class table: its first word is its tab collection.
        memory.set(MODEL, 0xB0_0000);
        memory.set(VIEW + 0x560, BROWSER);
        // A toolbar the view holds, which holds the browser too.
        memory.set(VIEW + 0x2A0, TOOLBAR);
        memory.set(TOOLBAR + 0x40, BROWSER);
        memory.set(BROWSER + 0x10, PROFILE);
        memory.set(BROWSER + 0x28, DELEGATE);
        memory.set(BROWSER + 0x30, MODEL);
        memory.set(DELEGATE + 8, BROWSER);
        memory.set(MODEL + 0x10, DELEGATE);
        memory.set(MODEL + 0x40, PROFILE);
        memory.set(MODEL + 0x70, TAB);
        memory.set(MODEL + 0x78, TAB);
        memory.set(MODEL + 0xC0, MODEL);
        memory.set(TAB + 0x18, PAGE);
        memory.set(TAB + 0x30, PAGE);
        memory.set(TAB + 0x38, PAGE);
        memory.set(TAB + 0x40, MODEL);
        // A tab of the same model that is not selected, which only the collection holds.
        memory.set(OTHER_TAB + 0x38, OTHER_PAGE);
        memory.set(OTHER_TAB + 0x40, MODEL);
        memory
    }

    #[test]
    fn nfr6_a_pointer_is_found_among_an_objects_words() {
        let memory = window();
        assert_eq!(
            fields_holding(&memory, TAB, 0x200, PAGE),
            [0x18, 0x30, 0x38]
        );
        assert_eq!(fields_holding(&memory, MODEL, 0x200, TAB), [0x70, 0x78]);
        assert!(fields_holding(&memory, MODEL, 0x200, OTHER_TAB).is_empty());
        // Reading stops where the object's memory stops.
        assert!(fields_holding(&memory, 0xF0_0000, 0x200, PAGE).is_empty());
    }

    #[test]
    fn nfr6_a_field_is_taken_only_when_one_object_holds_it() {
        assert_eq!(
            only_one(vec![(0x70, TAB, 'a'), (0x78, TAB, 'b')]),
            Some((vec![0x70, 0x78], TAB, 'a'))
        );
        assert_eq!(only_one(vec![(0x70, TAB, ()), (0x78, OTHER_TAB, ())]), None);
        assert_eq!(only_one::<()>(Vec::new()), None);
    }

    #[test]
    fn nfr6_the_tab_fields_are_learned_from_live_objects() {
        let memory = window();
        let learned = learn(&memory, VIEW).expect("the window's tab fields");
        assert_eq!(
            learned.fields,
            TabFields {
                browser_in_view: 0x560,
                model_in_browser: 0x30,
                active_in_model: 0x70,
                page_in_tab: 0x18,
            }
        );
        assert_eq!(learned.browser_fields, [0x560]);
        assert_eq!(
            (learned.browser, learned.model, learned.tab, learned.page),
            (BROWSER, MODEL, TAB, PAGE)
        );
    }

    #[test]
    fn nfr6_the_active_tab_is_the_first_of_a_selection_with_another_anchor() {
        // A selection whose anchor is another tab holds two tabs side by side: the first field,
        // `active_tab_`, gives the active tab.
        assert_eq!(
            active_of(vec![(0x78, 0xB000, ()), (0x70, 0xA000, ())]),
            Some((vec![0x70], 0xA000, ()))
        );
        // Two tabs apart, or a tab held twice beside another, give nothing.
        assert_eq!(
            active_of(vec![(0x70, 0xA000, ()), (0x88, 0xB000, ())]),
            None
        );
        assert_eq!(
            active_of(vec![
                (0x70, 0xA000, ()),
                (0x78, 0xB000, ()),
                (0x80, 0xA000, ())
            ]),
            None
        );
        // One tab is the active one wherever it is held.
        assert_eq!(
            active_of(vec![(0x70, 0xA000, ()), (0x78, 0xA000, ())]),
            Some((vec![0x70, 0x78], 0xA000, ()))
        );
    }

    #[test]
    fn nfr6_learning_needs_the_delegate_that_holds_the_browser_back() {
        let mut memory = window();
        memory.set(DELEGATE + 8, 0);
        assert_eq!(learn(&memory, VIEW), None);
        // A second object in the view whose model is found leaves the browser unknown.
        let mut memory = window();
        memory.set(VIEW + 0x5A0, TOOLBAR);
        memory.set(TOOLBAR + 0x48, MODEL);
        memory.set(DELEGATE + 0x10, TOOLBAR);
        assert_eq!(learn(&memory, VIEW), None);
    }

    /// `Words` that counts what is read.
    struct Counted<'a> {
        inner: &'a Words,
        reads: Cell<usize>,
    }

    impl Memory for Counted<'_> {
        fn word(&self, address: usize) -> Option<usize> {
            self.reads.set(self.reads.get() + 1);
            self.inner.word(address)
        }
        fn is_object(&self, address: usize) -> bool {
            self.inner.is_object(address)
        }
        fn is_page(&self, address: usize) -> bool {
            self.inner.is_page(address)
        }
    }

    fn reads_to_learn(memory: &Words) -> (Option<Learned>, usize) {
        let counted = Counted {
            inner: memory,
            reads: Cell::new(0),
        };
        (learn(&counted, VIEW), counted.reads.get())
    }

    #[test]
    fn nfr6_an_object_reached_again_is_not_read_again() {
        let (once, reads_once) = reads_to_learn(&window());
        // The view holds its browser at a second field: the same answer, with both fields, and
        // the browser and everything behind it are not read again.
        let mut memory = window();
        memory.set(VIEW + 0x568, BROWSER);
        let (twice, reads_twice) = reads_to_learn(&memory);
        let (once, twice) = (once.expect("learned"), twice.expect("learned"));
        assert_eq!(twice.fields, once.fields);
        assert_eq!(twice.browser_fields, [0x560, 0x568]);
        assert_eq!(reads_twice, reads_once);
    }

    #[test]
    fn nfr6_a_tab_holds_one_page_and_its_model() {
        let mut memory = window();
        memory.set(TAB + 0x50, OTHER_PAGE);
        assert_eq!(learn(&memory, VIEW), None);
        let mut memory = window();
        memory.set(TAB + 0x40, 0);
        assert_eq!(learn(&memory, VIEW), None);
    }

    #[test]
    fn nfr6_the_tab_count_is_where_the_model_first_gives_no_page() {
        let pages = [PAGE, OTHER_PAGE];
        let mut at = |index: i32| pages.get(index as usize).copied().unwrap_or(0);
        assert_eq!(pages_until_none(&mut at, 16), Some(vec![PAGE, OTHER_PAGE]));
        assert_eq!(pages_until_none(&mut |_: i32| PAGE, 16), None);
        assert_eq!(pages_until_none(&mut |_: i32| 0, 16), Some(Vec::new()));
    }

    #[test]
    fn nfr6_learned_fields_are_confirmed_by_the_models_own_pages() {
        let memory = window();
        let is_page = |page: usize| memory.is_page(page);
        assert!(confirm(PAGE, &[OTHER_PAGE, PAGE], &is_page));
        assert!(!confirm(PAGE, &[OTHER_PAGE], &is_page));
        assert!(!confirm(PAGE, &[PAGE, PAGE], &is_page));
        assert!(!confirm(PAGE, &[PAGE, TAB], &is_page));
        assert!(!confirm(0, &[], &is_page));
    }
}
