//! The window side of the browser menu: where its button sits on a browser window, the window's
//! messages it takes, and the pointer and keyboard it holds while the menu is open.
//!
//! The button and the menu are visuals of the browser window (see `appbar`), and their input
//! comes from the window's own messages, as the developer bar's does. What the menu does with that
//! input is `features::browser_menu`.

use std::cell::RefCell;
use std::collections::HashMap;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetClientRect, WM_ACTIVATE, WM_CAPTURECHANGED, WM_CHAR, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDBLCLK,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEMOVE,
    WM_MOUSEWHEEL, WM_RBUTTONDOWN, WM_RBUTTONUP,
};

/// `WM_MOUSELEAVE`, which `windows-sys` does not export.
const WM_MOUSELEAVE: u32 = 0x02A3;

use crate::features::browser_menu::{self as menu, Event, Hit, Menu, Outcome, Placement, View};
use crate::features::split::{CAPTION_ROOM, ROW_HEIGHT};
use crate::os::WindowId;

#[derive(Default)]
struct State {
    menu: Menu,
    /// The window that had the keyboard before the menu opened.
    previous_focus: isize,
}

thread_local! {
    static STATES: RefCell<HashMap<isize, State>> = RefCell::new(HashMap::new());
}

/// Whether the menu is inside one of its own calls now.
pub(crate) fn busy() -> bool {
    STATES.with(|states| states.try_borrow_mut().is_err())
}

fn with_state<R>(window: HWND, work: impl FnOnce(&mut State) -> R) -> R {
    STATES.with(|states| work(states.borrow_mut().entry(window as isize).or_default()))
}

/// Drops what the menu kept for a window that has gone.
pub(crate) fn forget(window: HWND) {
    STATES.with(|states| states.borrow_mut().remove(&(window as isize)));
}

/// Where the button and the menu of `window` go. The button sits on the row under the caption
/// buttons: the single page's top row, or the row of the split's page at the window's top right.
unsafe fn placement(window: HWND) -> Option<Placement> {
    let panes = crate::features::split::panes(window);
    let (caption_left, top, faded) = if panes.is_empty() {
        let [x, y, width] = crate::features::address_bar::place(window)?;
        (x + width - CAPTION_ROOM, y, false)
    } else {
        let pane = panes.iter().find(|pane| pane.caption > 0.0)?;
        (
            (pane.x + pane.width) as f32 - pane.caption,
            pane.row_y as f32,
            !pane.active,
        )
    };
    let scale = crate::frame::layout_dpi(window) as f32 / 96.0;
    let mut client: RECT = std::mem::zeroed();
    GetClientRect(window, &mut client);
    let top = top + (ROW_HEIGHT as f32 - menu::BUTTON) / 2.0;
    Some(Placement {
        button: [
            menu::button_left(caption_left),
            top,
            menu::BUTTON,
            menu::BUTTON,
        ],
        client_width: client.right as f32 / scale,
        scale,
        // Only a single page's row turns dark in developer mode; a split's rows stay light.
        dark: panes.is_empty() && crate::features::dev_page::window_in_dev_mode(window),
        faded,
    })
}

/// Whether a point in client pixels is on the button. The window's hit test asks it too, so the
/// button takes its clicks wherever the browser would put its own title bar.
pub(crate) unsafe fn button_at(window: HWND, point: POINT) -> bool {
    if !crate::frame::attached_window(window) || !crate::frame::framed(window) {
        return false;
    }
    placement(window).is_some_and(|placement| {
        menu::in_box(
            placement.button,
            point.x as f32 / placement.scale,
            point.y as f32 / placement.scale,
        )
    })
}

/// What a point in client pixels is on of the menu, were it open.
unsafe fn menu_hit(window: HWND, point: POINT) -> Hit {
    let Some(placement) = placement(window) else {
        return Hit::Outside;
    };
    let area = menu::place(placement.button, placement.client_width);
    menu::hit_in(
        point.x as f32 / placement.scale - area[0],
        point.y as f32 / placement.scale - area[1],
    )
}

/// What to draw of the button and the menu of `window`.
pub(crate) unsafe fn view(window: HWND) -> Option<View> {
    let placement = placement(window)?;
    Some(with_state(window, |state| {
        let off = if state.menu.open {
            menu::off_commands(&crate::frame::BROWSER)
        } else {
            Vec::new()
        };
        state.menu.view(placement, off)
    }))
}

/// Whether another of Rivet's menus or cards has the pointer and the keyboard now.
unsafe fn others_open(window: HWND) -> bool {
    crate::frame::menu_open(window)
        || crate::features::settings::is_open(window)
        || crate::features::command_bar::is_open(window)
        || crate::features::link_rules::is_open(window)
}

fn point_of(lparam: LPARAM) -> POINT {
    POINT {
        x: (lparam & 0xffff) as i16 as i32,
        y: ((lparam >> 16) & 0xffff) as i16 as i32,
    }
}

/// The menu's event for a window message, or none for a message it has nothing to do with.
unsafe fn event_of(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    open: bool,
) -> Option<Event> {
    let at = || {
        let point = point_of(lparam);
        // While another card is open the button takes no click, so that card closes first.
        let on_button = button_at(window, point) && (open || !others_open(window));
        let hit = if open {
            menu_hit(window, point)
        } else {
            Hit::Outside
        };
        (on_button, hit)
    };
    Some(match message {
        WM_MOUSEMOVE => {
            let (on_button, hit) = at();
            Event::Move { on_button, hit }
        }
        WM_MOUSELEAVE => Event::Leave,
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            let (on_button, hit) = at();
            Event::Press { on_button, hit }
        }
        WM_LBUTTONUP => {
            let (on_button, hit) = at();
            Event::Release { on_button, hit }
        }
        WM_RBUTTONDOWN | WM_MBUTTONDOWN if open => Event::OtherPress { hit: at().1 },
        WM_RBUTTONUP | WM_MBUTTONUP | WM_MOUSEWHEEL if open => Event::OtherPointer,
        WM_KEYDOWN if open => Event::Key {
            escape: wparam == 0x1b,
        },
        WM_KEYUP | WM_CHAR if open => Event::Key { escape: false },
        // The menu's own capture ends only when it closes, so another taker closes it.
        WM_CAPTURECHANGED if open && lparam as HWND != window => Event::Lost,
        WM_ACTIVATE if open && wparam & 0xffff == 0 => Event::Lost,
        _ => return None,
    })
}

/// Takes the window's messages for the button and the open menu. Returns `None` for a message
/// the menu leaves to the rest of the window.
pub(crate) unsafe fn message(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> Option<LRESULT> {
    if busy() || !crate::frame::attached_window(window) {
        return None;
    }
    let open = with_state(window, |state| state.menu.open);
    if open && others_open(window) {
        // Another card opened from the keyboard: it takes the window from here.
        let outcome = with_state(window, |state| {
            state.menu.handle(Event::Lost, &crate::frame::BROWSER)
        });
        apply(window, outcome, false);
        return None;
    }
    let event = event_of(window, message, wparam, lparam, open)?;
    let outcome = with_state(window, |state| {
        state.menu.handle(event, &crate::frame::BROWSER)
    });
    // A menu that lost the pointer or the window's activation leaves the keyboard where it went.
    apply(window, outcome, event != Event::Lost);
    outcome.taken.then_some(0)
}

/// Does what the menu asked for: takes the pointer and the keyboard when it opened, gives them
/// back when it closed, then runs the chosen command and draws the change. The keyboard goes back
/// to the window that had it only when `restore_focus` is set, so a closing menu never activates
/// a window that was just left.
unsafe fn apply(window: HWND, outcome: Outcome, restore_focus: bool) {
    if outcome.opened {
        let previous = GetFocus();
        with_state(window, |state| state.previous_focus = previous as isize);
        // The keyboard comes to the window for Escape, and the pointer for a click anywhere else.
        SetFocus(window);
        rivet_platform_windows::focus::capture_for_menu(window);
        crate::trace::trace("browser menu: open");
    }
    if outcome.closed {
        let previous = with_state(window, |state| std::mem::take(&mut state.previous_focus));
        rivet_platform_windows::focus::release(window);
        if restore_focus && previous != 0 && previous != window as isize {
            SetFocus(previous as HWND);
        }
        crate::trace::trace("browser menu: closed");
    }
    if let Some(command) = outcome.run {
        let ran = menu::run(
            &crate::frame::OS,
            &crate::frame::BROWSER,
            WindowId::from_hwnd(window),
            command,
        );
        crate::trace::trace(&format!("browser menu: {command:?}: {ran}"));
    }
    if outcome.redraw || outcome.opened || outcome.closed {
        crate::frame::update_appbar(window);
    }
}
