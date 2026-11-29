//! The `views::Widget` of each Rivet window. Code that runs inside the browser's paint and layout
//! is handed views and widgets, not windows, and asks here whether one belongs to Rivet.

use std::ffi::c_void;
use std::sync::Mutex;

use windows_sys::Win32::Foundation::HWND;

type Pointer = unsafe extern "system" fn(*const c_void) -> *mut c_void;

/// Every Rivet window's widget with its window handle.
static WIDGETS: Mutex<Vec<(usize, usize)>> = Mutex::new(Vec::new());

/// Rivet windows whose widget was not known yet when they were registered, with when that was.
/// The widget is found in the window's views, which the view walk may not have read yet.
static PENDING: Mutex<Vec<(usize, std::time::Instant)>> = Mutex::new(Vec::new());

/// How long a window's widget is looked for after it was registered.
const PENDING_FOR: std::time::Duration = std::time::Duration::from_secs(30);

fn row() -> &'static crate::builds::Toolbar {
    &crate::builds::get().toolbar
}

fn all() -> std::sync::MutexGuard<'static, Vec<(usize, usize)>> {
    WIDGETS.lock().unwrap_or_else(|error| error.into_inner())
}

/// The widget of `window`. A row without the browser's toolbar functions has none. Otherwise it
/// is the widget the root of the window's view tree names, as `View::GetWidget` gives it, and where
/// the row has `Widget::GetWidgetForNativeView`, the widget that function gives must be the same.
pub(crate) unsafe fn widget_of(window: HWND) -> usize {
    if row().content_window_for_hwnd == crate::builds::ABSENT {
        return 0;
    }
    let by_row = widget_by_row(window);
    let by_views = widget_by_views(window);
    let widget = agreed_widget(by_row, by_views);
    if widget.is_none() {
        crate::trace::trace(&format!(
            "widgets: the window's views name widget {by_views:#x} where the row's function \
             gives {by_row:#x}, so neither is used"
        ));
    }
    widget.unwrap_or(0)
}

/// The window's widget through `DesktopWindowTreeHostWin::GetContentWindowForHWND` and
/// `Widget::GetWidgetForNativeView`. Zero when the row records no such function.
unsafe fn widget_by_row(window: HWND) -> usize {
    let row = row();
    let Some(widget_for) = row
        .widget_for_window
        .filter(|rva| *rva != crate::builds::ABSENT && *rva != 0)
    else {
        return 0;
    };
    let Some(image) = crate::chromium::image::recorded() else {
        return 0;
    };
    let content: Pointer = std::mem::transmute(image.base + row.content_window_for_hwnd);
    let widget_for: Pointer = std::mem::transmute(image.base + widget_for);
    let aura = content(window as *const c_void);
    if aura.is_null() {
        return 0;
    }
    widget_for(aura) as usize
}

/// The widget that holds the window's browser view. Zero until the browser view and the fields of
/// a view are known.
unsafe fn widget_by_views(window: HWND) -> usize {
    let view = crate::features::tabs::browser_view(window)
        .map(|view| view as usize)
        .or_else(|| crate::chromium::window_views::browser_view_of(window))
        .unwrap_or(0);
    if view == 0 {
        return 0;
    }
    widget_holding(view as *mut c_void)
}

/// The widget from the row's function and from the window's views. Both must agree when both are
/// known; `None` when they differ. Zero when neither knows it yet.
pub(crate) fn agreed_widget(by_row: usize, by_views: usize) -> Option<usize> {
    match (by_row, by_views) {
        (0, widget) | (widget, 0) => Some(widget),
        (by_row, by_views) => (by_row == by_views).then_some(by_row),
    }
}

/// Records `window` as a Rivet window. Returns its widget, or zero when it is not known yet: then
/// the window is looked at again when a widget is asked about.
pub(crate) unsafe fn register(window: HWND) -> usize {
    let widget = widget_of(window);
    if widget == 0 {
        if row().content_window_for_hwnd != crate::builds::ABSENT {
            let mut pending = pending();
            pending.retain(|(known, _)| *known != window as usize);
            pending.push((window as usize, std::time::Instant::now()));
        }
        return 0;
    }
    remember(widget, window as usize);
    widget
}

fn remember(widget: usize, window: usize) {
    let mut widgets = all();
    widgets.retain(|(known, _)| *known != widget);
    widgets.push((widget, window));
}

fn pending() -> std::sync::MutexGuard<'static, Vec<(usize, std::time::Instant)>> {
    PENDING.lock().unwrap_or_else(|error| error.into_inner())
}

/// Looks again for the widgets of windows registered before theirs were known, and gives up on a
/// window after a while. Widgets are asked about on the browser's UI thread, where this runs.
fn settle_pending() {
    let waiting: Vec<(usize, std::time::Instant)> = {
        let mut pending = pending();
        if pending.is_empty() {
            return;
        }
        pending.retain(|(_, since)| since.elapsed() < PENDING_FOR);
        pending.clone()
    };
    for (window, _) in waiting {
        let widget = unsafe { widget_of(window as HWND) };
        if widget != 0 {
            pending().retain(|(known, _)| *known != window);
            remember(widget, window);
        }
    }
}

/// Forgets a Rivet window that is going away.
pub(crate) fn forget(window: HWND) {
    all().retain(|(_, known)| *known != window as usize);
    pending().retain(|(known, _)| *known != window as usize);
}

/// Whether `widget` is the widget of a Rivet window.
pub(crate) fn is_rivet(widget: usize) -> bool {
    if widget == 0 {
        return false;
    }
    settle_pending();
    all().iter().any(|(known, _)| *known == widget)
}

/// The widgets of Rivet windows.
pub(crate) fn rivet_widgets() -> Vec<usize> {
    settle_pending();
    all().iter().map(|(widget, _)| *widget).collect()
}

/// The widget that holds `view`, which must point at a `views::View`: the widget the root of its
/// view tree names, as `View::GetWidget` returns it. Where the row has `GetWidget`'s vtable slot,
/// the slot confirms the path once.
pub(crate) unsafe fn widget_holding(view: *mut c_void) -> usize {
    let by_slot = |view: usize| {
        let Some(slot) = row().get_widget_slot else {
            return 0;
        };
        let table = *(view as *const usize);
        let get_widget: Pointer = std::mem::transmute(*(table as *const usize).add(slot));
        get_widget(view as *const c_void) as usize
    };
    let by_slot: Option<&dyn Fn(usize) -> usize> = row()
        .get_widget_slot
        .map(|_| &by_slot as &dyn Fn(usize) -> usize);
    crate::chromium::window_views::widget_holding(view as usize, by_slot)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nfr6_the_widget_from_the_views_must_agree_with_the_rows_function() {
        assert_eq!(agreed_widget(0x5000, 0x5000), Some(0x5000));
        assert_eq!(agreed_widget(0, 0x5000), Some(0x5000));
        assert_eq!(agreed_widget(0x5000, 0), Some(0x5000));
        assert_eq!(agreed_widget(0, 0), Some(0));
        assert_eq!(agreed_widget(0x5000, 0x6000), None);
    }

    #[test]
    fn fr12_a_widget_is_rivet_only_while_its_window_is_registered() {
        all().push((0x5000, 0x77));
        assert!(is_rivet(0x5000));
        assert!(!is_rivet(0));
        forget(0x77 as HWND);
        assert!(!is_rivet(0x5000));
    }
}
