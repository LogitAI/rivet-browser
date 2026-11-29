//! Rivet's own look inside the browser window: its colours, a helper that lends a colour
//! provider Rivet's colours for one call, and the first look of a window.
//!
//! A browser lays a window out for its own frame first, with its title strip above the page, and
//! only takes Rivet's layout once Rivet has attached and the browser has laid out again. Rivet keeps
//! the window cloaked through that change, so no frame with the browser's own strip is composed
//! after Rivet holds the window. Cloaking hides the window from the screen only: it keeps its size,
//! its taskbar button and its activation, and the browser keeps painting it.

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_CLOAK};
use windows_sys::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

/// The timer that shows a window once Rivet's look is in place. It spells "RIF1".
const FIRST_LOOK_TIMER: usize = 0x5249_4631;

/// How long after Rivet's surfaces are created the window stays cloaked. The browser lays out
/// again for Rivet's frame within a few frames of the attach; this leaves it a handful more.
const REVEAL_AFTER_MS: u32 = 120;

/// The latest a window may stay cloaked while the browser has not laid it out for Rivet's frame. A
/// window must never stay hidden because a step after the attach failed.
pub(crate) const LONGEST_HIDE_MS: u32 = 1500;

/// The latest a window the browser laid out for Rivet's frame stays cloaked while what its first
/// look shows is not settled yet: its active page, and with it the tab list and the address, and
/// the view that keeps the bar row free above the page. A build without the tab getters learns
/// where a window keeps its tabs from live objects, which takes a moment after the attach.
pub(crate) const LONGEST_SETTLE_MS: u32 = 3000;

/// How often a cloaked window looks again whether its first look is settled.
const SETTLE_POLL_MS: u32 = 40;

/// What the reveal timer does next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    /// Show the window now.
    Show,
    /// Look again after this many milliseconds, still cloaked.
    Again(u32),
    /// Draw the settled look now and show it after this many milliseconds.
    DrawThenShow(u32),
    /// Show the window although its look is not settled: the wait ran out.
    GiveUp,
}

/// What the reveal timer does, from whether the browser laid the window out for Rivet's frame,
/// whether its first look is settled now and was at the last look, if there was one, and how long
/// it has been since the attach reached the window's UI thread.
///
/// A window that was never laid out for Rivet's frame shows at the longest hide, as it always did.
/// A settled look shows at once, unless it only just settled: then it is drawn first and shown a
/// moment later, so no frame holds the look from before. An unsettled look is looked at again
/// until the longest settle, and then shown anyway.
pub(crate) fn step(
    laid_out: bool,
    settled: bool,
    was_settled: Option<bool>,
    waited_ms: u32,
) -> Step {
    if !laid_out {
        return Step::Show;
    }
    match (settled, was_settled) {
        (true, Some(false)) if waited_ms < LONGEST_SETTLE_MS => Step::DrawThenShow(REVEAL_AFTER_MS),
        (true, _) => Step::Show,
        (false, _) if waited_ms >= LONGEST_SETTLE_MS => Step::GiveUp,
        (false, _) => Step::Again(SETTLE_POLL_MS.min(LONGEST_SETTLE_MS - waited_ms)),
    }
}

/// Where a cloaked window's first look stands.
struct Waiting {
    /// When the attach reached the window's UI thread.
    since: std::time::Instant,
    /// Whether the browser laid the window out for Rivet's frame.
    laid_out: bool,
    /// Whether its look was settled at the last look, if there was one.
    was_settled: Option<bool>,
}

thread_local! {
    /// The windows of this UI thread that are cloaked for their first look.
    static WAITING: std::cell::RefCell<std::collections::HashMap<isize, Waiting>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

/// Set once a window was shown before its look settled. A build where that happened once is not
/// waited for again, so later windows show after their layout as before.
static SETTLE_GAVE_UP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether the first look of `window` is settled: its active page is known, or never will be, and
/// a bar row it asked for has its view.
unsafe fn look_settled(window: HWND) -> bool {
    if SETTLE_GAVE_UP.load(std::sync::atomic::Ordering::Relaxed) {
        return true;
    }
    crate::features::tabs::page_known_or_never(window)
        && !crate::features::second_view::opens_later(window)
}

/// Forgets a window's first look, as when the window is destroyed.
pub(crate) fn forget(window: HWND) {
    WAITING.with(|all| all.borrow_mut().remove(&(window as isize)));
}

/// A moment in a window's first look.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FirstLook {
    /// Rivet has subclassed the window, on the thread that attached it, and posted the attach to
    /// the window's UI thread. A timer can only be set on the UI thread.
    Attached,
    /// The window's UI thread took the attach and is about to create Rivet's surfaces.
    UiThread,
    /// The attach could not go on; the window stays the browser's.
    AttachFailed,
    /// The browser laid the window out for Rivet's frame, at its own scale, after Rivet's surfaces
    /// were drawn. Until then a frame can still hold the browser's own title strip.
    LaidOut,
    /// The reveal timer fired.
    Timer,
}

/// What a window's cloak does at a moment of its first look: `Some(true)` hides it, `Some(false)`
/// shows it and `None` leaves it. The hide at the attach is followed by the UI thread's timer, so
/// every path ends shown.
pub(crate) fn cloak_at(moment: FirstLook) -> Option<bool> {
    match moment {
        FirstLook::Attached => Some(true),
        FirstLook::AttachFailed | FirstLook::Timer => Some(false),
        FirstLook::UiThread | FirstLook::LaidOut => None,
    }
}

/// When the reveal timer fires after a moment of the first look, in milliseconds.
pub(crate) fn reveal_in(moment: FirstLook) -> Option<u32> {
    match moment {
        FirstLook::UiThread => Some(LONGEST_HIDE_MS),
        FirstLook::LaidOut => Some(REVEAL_AFTER_MS),
        FirstLook::Attached | FirstLook::AttachFailed | FirstLook::Timer => None,
    }
}

/// Moves a window's first look on. `Attached` runs on the thread that attached the window, every
/// other moment on the window's UI thread.
pub(crate) unsafe fn first_look(window: HWND, moment: FirstLook) {
    match moment {
        FirstLook::UiThread => WAITING.with(|all| {
            all.borrow_mut().insert(
                window as isize,
                Waiting {
                    since: std::time::Instant::now(),
                    laid_out: false,
                    was_settled: None,
                },
            );
        }),
        FirstLook::LaidOut => WAITING.with(|all| {
            if let Some(waiting) = all.borrow_mut().get_mut(&(window as isize)) {
                waiting.laid_out = true;
            }
        }),
        FirstLook::AttachFailed | FirstLook::Timer => forget(window),
        FirstLook::Attached => {}
    }
    if let Some(hidden) = cloak_at(moment) {
        let value: i32 = i32::from(hidden);
        DwmSetWindowAttribute(
            window,
            DWMWA_CLOAK as u32,
            (&value as *const i32).cast(),
            std::mem::size_of::<i32>() as u32,
        );
    }
    match reveal_in(moment) {
        Some(ms) => {
            SetTimer(window, FIRST_LOOK_TIMER, ms, None);
        }
        None if moment != FirstLook::Attached => {
            KillTimer(window, FIRST_LOOK_TIMER);
        }
        None => {}
    }
}

/// Handles the reveal timer. Returns whether `timer` was it.
pub(crate) unsafe fn on_timer(window: HWND, timer: usize) -> bool {
    if timer != FIRST_LOOK_TIMER {
        return false;
    }
    let state = WAITING.with(|all| {
        all.borrow()
            .get(&(window as isize))
            .map(|waiting| (waiting.since, waiting.laid_out, waiting.was_settled))
    });
    // A window whose first look is not tracked shows as it always did.
    let Some((since, laid_out, was_settled)) = state else {
        first_look(window, FirstLook::Timer);
        return true;
    };
    let settled = laid_out && look_settled(window);
    let waited = u32::try_from(since.elapsed().as_millis()).unwrap_or(u32::MAX);
    match step(laid_out, settled, was_settled, waited) {
        Step::Show => first_look(window, FirstLook::Timer),
        Step::Again(ms) => {
            remember_settled(window, settled);
            SetTimer(window, FIRST_LOOK_TIMER, ms, None);
        }
        Step::DrawThenShow(ms) => {
            remember_settled(window, settled);
            crate::trace::trace(&format!(
                "first look: window {:#x} settled after {waited} ms",
                window as usize
            ));
            crate::frame::update_appbar(window);
            SetTimer(window, FIRST_LOOK_TIMER, ms, None);
        }
        Step::GiveUp => {
            SETTLE_GAVE_UP.store(true, std::sync::atomic::Ordering::Relaxed);
            crate::trace::trace(&format!(
                "first look: warning, window {:#x} shown after waiting {waited} ms for its look to \
                 settle: tab fields {:?}, active page known {}, bar row view to open {}",
                window as usize,
                crate::chromium::tab_fields::settled(),
                crate::features::tabs::page_known_or_never(window),
                crate::features::second_view::opens_later(window)
            ));
            first_look(window, FirstLook::Timer);
        }
    }
    true
}

/// Records whether the first look of `window` was settled at this look.
fn remember_settled(window: HWND, settled: bool) {
    WAITING.with(|all| {
        if let Some(waiting) = all.borrow_mut().get_mut(&(window as isize)) {
            waiting.was_settled = Some(settled);
        }
    });
}

/// Runs `work` with every colour of the provider at `provider` replaced by what `map` returns for
/// its id and value, then puts the provider's own values back. Used where a Rivet surface reads
/// colours outside a view's paint.
pub(crate) unsafe fn with_colour_map<R>(
    provider: *const u8,
    map: impl Fn(i32, u32) -> Option<u32>,
    work: impl FnOnce() -> R,
) -> R {
    fn collect(node: *mut u8, out: &mut Vec<*mut u8>, depth: usize) {
        if node.is_null() || depth > 40 {
            return;
        }
        unsafe {
            collect(*(node as *const *mut u8), out, depth + 1);
            out.push(node);
            collect(*(node.add(8) as *const *mut u8), out, depth + 1);
        }
    }
    let mut nodes = Vec::new();
    collect(*(provider.add(0x18) as *const *mut u8), &mut nodes, 0);
    let mut saved = Vec::new();
    for node in nodes {
        let slot = node.add(0x24) as *mut u32;
        let original = slot.read();
        if let Some(colour) = map(*(node.add(0x20) as *const i32), original) {
            slot.write(colour);
            saved.push((slot, original));
        }
    }
    let result = work();
    for (slot, original) in saved {
        slot.write(original);
    }
    result
}

/// Traces every colour a provider holds as `id=value`, in id order, for a checked build.
pub(crate) unsafe fn dump_colours(provider: *const u8) {
    fn walk(node: *const u8, out: &mut Vec<String>, depth: usize) {
        if node.is_null() || depth > 40 {
            return;
        }
        unsafe {
            walk(*(node as *const *const u8), out, depth + 1);
            out.push(format!(
                "{}={:08x}",
                *(node.add(0x20) as *const i32),
                *(node.add(0x24) as *const u32)
            ));
            walk(*(node.add(8) as *const *const u8), out, depth + 1);
        }
    }
    let mut out = Vec::new();
    walk(*(provider.add(0x18) as *const *const u8), &mut out, 0);
    crate::trace::trace(&format!("colours {} {}", out.len(), out.join(" ")));
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [FirstLook; 5] = [
        FirstLook::Attached,
        FirstLook::UiThread,
        FirstLook::AttachFailed,
        FirstLook::LaidOut,
        FirstLook::Timer,
    ];

    #[test]
    fn fr12_window_is_cloaked_from_the_attach_until_rivets_look_is_drawn() {
        assert_eq!(cloak_at(FirstLook::Attached), Some(true));
        // Taking the attach on the UI thread does not show the window: the browser still has to lay
        // it out for Rivet's frame, and until it does a frame can hold its own title strip at
        // another scale. Only the longest hide shows it without that layout.
        assert_eq!(cloak_at(FirstLook::UiThread), None);
        assert_eq!(reveal_in(FirstLook::UiThread), Some(LONGEST_HIDE_MS));
        // The browser's layout for Rivet's frame starts the short reveal.
        assert_eq!(cloak_at(FirstLook::LaidOut), None);
        assert_eq!(reveal_in(FirstLook::LaidOut), Some(REVEAL_AFTER_MS));
        assert_eq!(cloak_at(FirstLook::Timer), Some(false));
    }

    #[test]
    fn fr12_a_failed_attach_shows_the_window_at_once() {
        assert_eq!(cloak_at(FirstLook::AttachFailed), Some(false));
        assert_eq!(reveal_in(FirstLook::AttachFailed), None);
    }

    #[test]
    fn fr12_every_hide_is_followed_by_a_reveal_within_the_longest_hide() {
        // Only the attach hides, and the attach thread cannot set a timer: the UI thread sets the
        // longest one as soon as it takes the attach, before anything that could fail.
        let hides: Vec<_> = ALL
            .into_iter()
            .filter(|m| cloak_at(*m) == Some(true))
            .collect();
        assert_eq!(hides, vec![FirstLook::Attached]);
        assert_eq!(reveal_in(FirstLook::UiThread), Some(LONGEST_HIDE_MS));
        assert_eq!(cloak_at(FirstLook::UiThread), None);
        for moment in ALL {
            if let Some(due) = reveal_in(moment) {
                assert!(due <= LONGEST_HIDE_MS, "{moment:?} hides for {due} ms");
            }
        }
        const { assert!(REVEAL_AFTER_MS < LONGEST_HIDE_MS) };
        // The timer itself shows the window and stops.
        assert_eq!(reveal_in(FirstLook::Timer), None);
    }

    #[test]
    fn fr12_a_laid_out_window_stays_cloaked_until_its_look_settles() {
        // Settled at the first look after the layout: shown at once, as before.
        assert_eq!(step(true, true, None, REVEAL_AFTER_MS), Step::Show);
        // Not settled: looked at again, still cloaked.
        assert_eq!(
            step(true, false, None, REVEAL_AFTER_MS),
            Step::Again(SETTLE_POLL_MS)
        );
        assert_eq!(
            step(true, false, Some(false), 900),
            Step::Again(SETTLE_POLL_MS)
        );
        // Just settled: drawn first, then shown a moment later.
        assert_eq!(
            step(true, true, Some(false), 900),
            Step::DrawThenShow(REVEAL_AFTER_MS)
        );
        assert_eq!(step(true, true, Some(true), 1020), Step::Show);
    }

    #[test]
    fn fr12_a_window_never_laid_out_shows_at_the_longest_hide_as_before() {
        for settled in [false, true] {
            for was in [None, Some(false), Some(true)] {
                assert_eq!(step(false, settled, was, LONGEST_HIDE_MS), Step::Show);
            }
        }
    }

    #[test]
    fn fr12_an_unsettled_look_is_shown_after_the_longest_settle() {
        assert_eq!(
            step(true, false, Some(false), LONGEST_SETTLE_MS),
            Step::GiveUp
        );
        assert_eq!(
            step(true, false, None, LONGEST_SETTLE_MS + 500),
            Step::GiveUp
        );
        // A look that settles only then shows at once rather than waiting longer.
        assert_eq!(step(true, true, Some(false), LONGEST_SETTLE_MS), Step::Show);
        // The last poll never reaches past the longest settle.
        assert_eq!(
            step(true, false, Some(false), LONGEST_SETTLE_MS - 10),
            Step::Again(10)
        );
        // Every wait ends: walking the timer from the layout on with a look that never settles
        // gives up, and no window stays cloaked longer than the longest settle and one draw.
        let mut waited = REVEAL_AFTER_MS;
        let mut was = None;
        loop {
            match step(true, false, was, waited) {
                Step::Again(ms) => {
                    assert!(ms > 0);
                    waited += ms;
                    was = Some(false);
                }
                Step::GiveUp => break,
                other => panic!("{other:?} at {waited} ms"),
            }
        }
        assert_eq!(waited, LONGEST_SETTLE_MS);
        const { assert!(LONGEST_HIDE_MS < LONGEST_SETTLE_MS) };
        const { assert!(SETTLE_POLL_MS < REVEAL_AFTER_MS) };
    }

    #[test]
    fn fr12_first_look_timer_differs_from_rivets_other_timers() {
        // Every other timer Rivet sets on the browser window.
        for other in [
            0x5249_5253usize,
            0x5249_5645,
            0x5249_5646,
            0x5249_5647,
            0x5249_564C,
            0x5249_5650,
            0x5249_5652,
            0x5249_5654,
            // The Mini Window opening's timer on the Rivet window it pops out of.
            0x5249_4d4f,
        ] {
            assert_ne!(FIRST_LOOK_TIMER, other);
        }
    }
}
