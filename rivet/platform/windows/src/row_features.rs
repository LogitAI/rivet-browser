//! Which feature of a row each value belongs to, and how a row turns that feature off.
//!
//! A row value that could not be read from its own build must never reach a browser. When it
//! belongs to a feature the runtime can do without, the row turns that feature off and clears the
//! value, and the rest of the row can still ship once its checks pass. A value of a part the
//! window cannot do without (the frame, tab control, and the app window's second page view, which
//! places every page) has no switch here, so it still stops the row and the browser opens with
//! Rivet's held build.
//!
//! The switches are the ones the runtime already obeys: a section's `supported` flag, an optional
//! part left `null`, an empty list of colour ids, and the frame colour's `provider_verified`. Each
//! one was checked against every reader of the values it covers, so a feature that is off reads
//! none of them. The same switches work in older runtimes, which read the same row fields.

use serde_json::{json, Value};

/// The address a build records for what it does not have.
const ABSENT: &str = "0x7fff0000";

/// What turns a feature off in a row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Off {
    /// A `supported` or `provider_verified` flag set to false.
    Flag(&'static str),
    /// An optional part set to `null`.
    Part(&'static str),
    /// An optional field of a part set to `null`, as `app_window.detach`. A row without the part
    /// is left as it is.
    Field(&'static str),
}

/// What a value of a feature that is off becomes, so the row holds nothing of another build.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Clear {
    /// Every number in it becomes zero, in the form it was written.
    Zero,
    /// The address the build does not have, which a reader takes as nothing there.
    Absent,
    /// An empty list.
    Empty,
    /// Nothing: an optional value set to `null`.
    Null,
    /// No instruction bytes: an empty prologue, which no check accepts.
    NoBytes,
}

/// A feature of a row and the values only it reads.
pub struct RowFeature {
    /// The feature's name, as the runtime and the report give it.
    pub name: &'static str,
    /// Row paths of its values. A path that ends with `.` covers the whole section.
    pub paths: &'static [&'static str],
    pub off: &'static [Off],
    pub clear: Clear,
    /// The checks of `scripts/tests/windows-features.ps1` that need the feature. A row that has the
    /// feature off is not expected to pass them. A prefix ending with `-` covers its family.
    pub checks: &'static [&'static str],
}

pub const ROW_FEATURES: &[RowFeature] = &[
    RowFeature {
        name: "split view",
        paths: &["split."],
        off: &[Off::Flag("split.supported")],
        clear: Clear::Zero,
        checks: &["split", "split-"],
    },
    RowFeature {
        // Only whether the build has it is read, and only for the rows of a browser split, which
        // exist only while split view is on. Without it the address stays in the top line.
        name: "split view",
        paths: &["toolbar.toolbar_layout"],
        off: &[Off::Flag("split.supported")],
        clear: Clear::Absent,
        checks: &["split", "split-"],
    },
    RowFeature {
        name: "sidebar",
        paths: &[
            // Where the browser view's `BrowserWindow` part lies. Only the Sidebar's search of a
            // window's objects reads it.
            "layout.browser_window_in_view",
            "side_panel.color_source",
            "side_panel.source_in_widget",
            "side_panel.entry_count",
            "side_panel.extension_entry",
            "side_panel.features_coordinator",
            "side_panel.features_offset",
        ],
        off: &[Off::Flag("side_panel.supported")],
        clear: Clear::Zero,
        checks: &["sidebar", "sidebar-", "fullscreen-sidebar"],
    },
    RowFeature {
        name: "sidebar",
        paths: &["side_panel.hidden_entries"],
        off: &[Off::Flag("side_panel.supported")],
        clear: Clear::Empty,
        checks: &["sidebar", "sidebar-", "fullscreen-sidebar"],
    },
    RowFeature {
        // The Sidebar's own functions and class tables. Only `features/side_panel.rs` reads them,
        // and only once the Sidebar's targets are all recorded.
        name: "sidebar",
        paths: &[
            "side_panel.side_panel_vtable",
            "side_panel.coordinator_vtable",
            "side_panel.browser_view_view_vtable",
            "side_panel.show",
            "side_panel.entry_id_to_string",
            "side_panel.toggle",
            "side_panel.entry_showing",
            "side_panel.registry_from",
            "side_panel.get_color_provider",
            "side_panel.generate_colors_css",
            "side_panel.event_handler_for_point",
        ],
        off: &[Off::Flag("side_panel.supported")],
        clear: Clear::Absent,
        checks: &["sidebar", "sidebar-", "fullscreen-sidebar"],
    },
    RowFeature {
        // The browser's own tab groups. Only the tab list's group rows, a space's saved groups and
        // the group a folder row folds read these, and each reads them only while `tabs.groups` is
        // true. Rivet's own folders do not need them. The allocator of the tabs section is called
        // only to hand the browser a new group's tab list or a long group title.
        name: "tab groups",
        paths: &[
            "tabs.get_group",
            "tabs.has_group",
            "tabs.lookup_group",
            "tabs.change_group",
            "tabs.add_to_new_group",
            "tabs.allocate",
        ],
        off: &[Off::Flag("tabs.groups")],
        clear: Clear::Absent,
        checks: &[],
    },
    // The app window's second page view is how Rivet places every page, so its values have no
    // switch: without them a Rivet window cannot open. The three parts below turn off alone.
    RowFeature {
        // The window feature answer that keeps a new tab in the app window's own tab strip. Without
        // it Chromium opens such a tab in a normal window, which tab moves then take back.
        name: "window feature",
        paths: &["app_window.feature_impl", "app_window.window_features"],
        off: &[
            Off::Field("app_window.feature_impl"),
            Off::Field("app_window.window_features"),
        ],
        clear: Clear::Null,
        checks: &[],
    },
    RowFeature {
        name: "window feature",
        paths: &["app_window.feature_impl_prologue"],
        off: &[Off::Field("app_window.feature_impl")],
        clear: Clear::NoBytes,
        checks: &[],
    },
    RowFeature {
        // Only the window feature answer reads where the controller keeps the browser type.
        name: "window feature",
        paths: &["app_window.browser_type"],
        off: &[Off::Field("app_window.feature_impl")],
        clear: Clear::Zero,
        checks: &[],
    },
    RowFeature {
        // `SupportsWindowFeature` itself, for a build that keeps `SupportsWindowFeatureImpl` inside
        // it or whose Impl a detour cannot take, with where the controller keeps the browser type.
        // It answers the new-tab command and turns the browser type to a normal window's while the
        // command opens its tab. A row whose Impl answers does not need it, so `NOT_NEEDED` leaves
        // it off there without naming it.
        name: "window feature outer",
        paths: &[
            "app_window.feature_outer.function",
            "app_window.feature_outer.prologue",
            "app_window.feature_outer.browser_type",
        ],
        off: &[Off::Field("app_window.feature_outer")],
        clear: Clear::Null,
        checks: &[],
    },
    RowFeature {
        // Where `WindowFeatureController` keeps its browser type, for a build whose `chrome::NewTab`
        // keeps the controller's answer inside it, so neither function above can answer. The
        // runtime finds the window's controller among its live objects and turns its type to a
        // normal window's for the whole new-tab command. It reads it only on a row without either
        // function, so a row whose Impl or outer answer is on keeps it unread.
        name: "new tab window type",
        paths: &["app_window.new_tab_type.browser_type"],
        off: &[Off::Field("app_window.new_tab_type")],
        clear: Clear::Null,
        checks: &[],
    },
    RowFeature {
        // `DetachTabAtForInsertion` and `InsertDetachedTabAt`: link tabs, the Mini Window and a tab
        // moved between Rivet windows.
        name: "tab moves",
        paths: &["app_window.detach", "app_window.insert"],
        off: &[
            Off::Field("app_window.detach"),
            Off::Field("app_window.insert"),
        ],
        clear: Clear::Null,
        checks: &["mini-", "tab-moves", "link-new-tab"],
    },
    RowFeature {
        name: "tab moves",
        paths: &["app_window.detach_prologue", "app_window.insert_prologue"],
        off: &[
            Off::Field("app_window.detach"),
            Off::Field("app_window.insert"),
        ],
        clear: Clear::NoBytes,
        checks: &["mini-", "tab-moves", "link-new-tab"],
    },
    RowFeature {
        // `View::RequestFocus`, which gives a page of a split the keyboard when its row is pressed.
        name: "page focus",
        paths: &["app_window.request_focus", "app_window.request_focus_slot"],
        off: &[
            Off::Field("app_window.request_focus"),
            Off::Field("app_window.request_focus_slot"),
        ],
        clear: Clear::Null,
        checks: &[],
    },
    RowFeature {
        name: "page focus",
        paths: &["app_window.request_focus_prologue"],
        off: &[
            Off::Field("app_window.request_focus"),
            Off::Field("app_window.request_focus_slot"),
        ],
        clear: Clear::NoBytes,
        checks: &[],
    },
    RowFeature {
        // The browser's own autocomplete of the profile, for typed text and suggestions.
        name: "address suggestions",
        paths: &["suggest."],
        off: &[Off::Part("suggest")],
        clear: Clear::Zero,
        checks: &["address-suggest"],
    },
    RowFeature {
        // The older part for typed text and suggestions, with an autocomplete Rivet builds itself,
        // and on rows without the security chip's own part, the chip. A row with the suggestions'
        // own part does not need it, and one without that part has them off, so it excuses no
        // check of its own.
        name: "address bar functions",
        paths: &["omnibox."],
        off: &[Off::Part("omnibox")],
        clear: Clear::Zero,
        checks: &[],
    },
    RowFeature {
        // The page's security level and the page info bubble the security chip opens. A row whose
        // address bar functions are on has them there as well, and the runtime reads them from
        // that part when this one is off.
        name: "security chip",
        paths: &["page_info."],
        off: &[Off::Part("page_info")],
        clear: Clear::Zero,
        checks: &["security-chip"],
    },
    RowFeature {
        // DevTools on a chosen panel and the link under the pointer. Without them DevTools opens
        // as the browser opens it, and a long press on a link stays a click.
        name: "page tools",
        paths: &["page_tools."],
        off: &[Off::Part("page_tools")],
        clear: Clear::Zero,
        checks: &["link-preview"],
    },
    RowFeature {
        // Without it a bubble keeps the place the browser gives it.
        name: "bubble anchor",
        paths: &["bubble_anchor"],
        off: &[Off::Part("bubble_anchor")],
        clear: Clear::Zero,
        checks: &["permission-bubble", "password-bubble"],
    },
    RowFeature {
        // `ConvertPointToScreen`, which only the bubble anchor reads, to put a bubble where
        // Chromium itself puts the view. Without it the bubble is placed from the window's
        // monitor, so no check needs it and the window does not wait for it.
        name: "screen origin",
        paths: &["screen_origin"],
        off: &[Off::Part("screen_origin")],
        clear: Clear::Zero,
        checks: &[],
    },
    RowFeature {
        // An empty list is a build without developer colours, whose page keeps the browser's own.
        name: "developer colours",
        paths: &["toolbar.dev.colours"],
        off: &[],
        clear: Clear::Empty,
        checks: &["dev-row"],
    },
    RowFeature {
        name: "frame colour",
        paths: &["layout.frame_ids", "layout.caption_ink_ids"],
        off: &[Off::Flag("layout.provider_verified")],
        clear: Clear::Empty,
        checks: &[],
    },
    RowFeature {
        // The paint of the title bar, the caption buttons and the corner wedges in the window's
        // colours. Each is installed only on a build whose colour provider layout is verified,
        // and without it the browser paints its own frame. A build without `GetColor` records
        // the absent address, which is what a cleared one becomes. The corner wedges' class
        // table is read only to put their paint in its slot, so a build without that class, or
        // whose table was not found, still opens its window and keeps the browser's wedges.
        name: "frame colour",
        paths: &[
            "layout.on_paint",
            "layout.draw_color",
            "layout.get_color_provider",
            "layout.caption_paint",
            "layout.corner_paint",
            "layout.corner_vtable",
            "toolbar.get_color",
        ],
        off: &[Off::Flag("layout.provider_verified")],
        clear: Clear::Absent,
        checks: &[],
    },
    RowFeature {
        name: "frame colour",
        paths: &["layout.on_paint_slot", "layout.caption_paint_slot"],
        off: &[Off::Flag("layout.provider_verified")],
        clear: Clear::Zero,
        checks: &[],
    },
];

/// Values the runtime finds in the browser's own memory by Chromium's class names and the shape of
/// the view tree, so a row needs none of them. Where a row has one, the runtime only compares it
/// with what it found. A value no instruction of the new build gave is left out of the row rather
/// than carried from the prior build, and does not stop the row: the frame view's field is the one
/// that holds a view named `BrowserView`, and a view's widget, also a window's, is the one the root
/// of its view tree names. The browser view's browser, the browser's tab strip model and the
/// model's active page are learned from the window's live objects: the one browser among the
/// view's fields whose model
/// holds a delegate that holds the browser back and holds one tab, which holds its model and one
/// page, confirmed by the model's own `GetWebContentsAt`. The frame view's class table is the first
/// word of the window's live frame view, the child of the browser view's parent named as a frame
/// view, confirmed by its client view slot holding `frame.client_view_bounds` and its paint slot
/// holding `layout.on_paint`. A view's window is the Rivet window whose browser view is in the same
/// widget, so `views::HWNDForView` is not needed. A runtime from before this cannot read a row
/// without them, so it refuses the row and opens its held build instead of guessing. Where a view
/// keeps its bounds is not among them: it is read from `View::SetBoundsRect` in the build.
pub const REFLECTED: &[&str] = &[
    "layout.frame_browser_window_offset",
    "toolbar.get_widget_slot",
    "toolbar.widget_for_window",
    "tabs.browser_in_view",
    "tabs.get_tab_model",
    "tabs.active_web_contents",
    "navigation.active_web_contents",
    "side_panel.browser_offset",
    "layout.frame_vtable",
    "frame.frame_view_vtable",
    "frame.hwnd_for_view",
    "frame.hwnd_for_view_prologue",
];

/// Values the runtime finds itself, or does without, only while other values of the row say so,
/// and a row may then leave them out as it leaves out a reflected value. Unlike a value
/// `UNUSED_WHEN` names, the row does not hold zero for them: a runtime from before this would call
/// a zero address, while a row without the field is one it refuses.
pub const REFLECTED_WHEN: &[(&str, When, &str)] = &[
    (
        "tabs.tab_count",
        When::Recorded("tabs.tab_at"),
        "the runtime counts the tabs where GetWebContentsAt first answers null",
    ),
    (
        "navigation.open_url_params",
        When::AllRecorded(OWN_WAYS_TO_OPEN),
        OPENS_WITHOUT_PARAMS,
    ),
    (
        "navigation.open_url_params_drop",
        When::AllRecorded(OWN_WAYS_TO_OPEN),
        OPENS_WITHOUT_PARAMS,
    ),
    (
        // `WebView::SetWebContents` ends in `UpdateCrashedOverlayView`, which sets the focus
        // behaviour to ALWAYS for a live page. Rivet gives every view it makes its page that way.
        "app_window.focus_behavior",
        When::Recorded("app_window.set_contents"),
        "SetWebContents gives a view with a page the focus behaviour ALWAYS itself",
    ),
    (
        // `View::RequestFocus` is virtual. With its slot the runtime calls it through the page
        // view's own class table, as Chromium's own `view->RequestFocus()` does.
        "app_window.request_focus",
        When::Valued("app_window.request_focus_slot"),
        "the runtime calls RequestFocus through the page view's class table at the row's slot",
    ),
];

/// The functions the runtime opens an address with in place of `OpenURLParams`: the page's
/// controller and its `LoadURL` for the current tab, and `AddAndReturnTabAt` for a new tab.
const OWN_WAYS_TO_OPEN: &[&str] = &[
    "navigation.get_controller",
    "navigation.load_url",
    "navigation.add_tab_at",
];
const OPENS_WITHOUT_PARAMS: &str =
    "the runtime opens addresses through GetController, LoadURL and AddAndReturnTabAt";

/// Whether the runtime finds a value by reflection, so a row may leave it out.
pub fn is_reflected(path: &str) -> bool {
    REFLECTED.contains(&field_of(path))
}

/// Why a row may leave out a value that is not found: the runtime finds it in the browser's
/// memory, or another value of the row lets the runtime find it or do without it. `None` when
/// the row needs it.
pub fn left_out_why(build: &Value, path: &str) -> Option<&'static str> {
    if is_reflected(path) {
        return Some("the runtime finds it in the browser's memory");
    }
    REFLECTED_WHEN
        .iter()
        .find(|(rule, when, _)| covers(rule, path) && holds(build, *when))
        .map(|(_, _, why)| *why)
}

/// Whether the runtime finds a value of this row by reflection: always, or because another value
/// of the row lets it.
pub fn is_reflected_in(build: &Value, path: &str) -> bool {
    is_reflected(path)
        || REFLECTED_WHEN
            .iter()
            .any(|(rule, when, _)| covers(rule, path) && holds(build, *when))
}

/// Leaves the field a value path names out of a row's build part.
pub fn leave_out(build: &mut Value, path: &str) {
    let field = field_of(path);
    let (parent, key) = match field.rsplit_once('.') {
        Some((parent, key)) => (Some(parent), key),
        None => (None, field),
    };
    let holder = match parent {
        Some(parent) => at_mut(build, parent),
        None => Some(build),
    };
    if let Some(object) = holder.and_then(Value::as_object_mut) {
        object.remove(key);
    }
}

/// Values the runtime does not read while another value of the row says so: then they are not
/// values of the build at all, and a row holds zero for them.
pub struct UnusedWhen {
    pub paths: &'static [&'static str],
    /// The value of the row that decides it.
    pub when: When,
    pub why: &'static str,
}

/// What a deciding value of a row must be for other values to be unused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum When {
    /// An address the build records.
    Recorded(&'static str),
    /// Addresses the build records, every one of them.
    AllRecorded(&'static [&'static str]),
    /// An address the build does not record.
    Absent(&'static str),
    /// A number the row holds, such as a slot or an offset, which an address need not be.
    Valued(&'static str),
    /// A flag that is false.
    False(&'static str),
    /// A flag that is not true: false, null or missing.
    NotTrue(&'static str),
}

pub const UNUSED_WHEN: &[UnusedWhen] = &[UnusedWhen {
    paths: &["tabs.tab_collection", "tabs.tab_contents"],
    when: When::Recorded("tabs.tab_at"),
    why: "the build has its own GetWebContentsAt",
}];

/// Features a row leaves off without naming them among its switched-off features, while another
/// value found in the build says the build answers the same question another way. The values of
/// such a feature are then not values of the build, so one that is not found stops nothing.
pub const NOT_NEEDED: &[(&str, When, &str)] = &[
    (
        "window feature outer",
        // The browser type is read from the Impl, so it is found only where the Impl is a function.
        When::Valued("app_window.browser_type"),
        "the build's own SupportsWindowFeatureImpl answers the window feature",
    ),
    (
        "address bar functions",
        When::AllRecorded(&[
            "suggest.classifier_for_profile",
            "suggest.input_new",
            "suggest.start",
        ]),
        "the suggestions use the autocomplete the browser keeps for the profile",
    ),
];

/// The features of `NOT_NEEDED` that a row of these values does not need.
pub fn not_needed(build: &Value) -> Vec<&'static str> {
    not_needed_while(build, &|_| false)
}

/// Features that answer in place of another one: `(feature, the one it stands in for)`. The values
/// found may say the other one answers, but a row can still turn the other one off, as when a
/// detour cannot copy its start. The feature that stands in is then needed after all.
pub const STANDS_IN: &[(&str, &str)] = &[("window feature outer", "window feature")];

/// The features of `NOT_NEEDED` that a row of these values does not need, where `cannot` tells
/// which features the row cannot keep on. A feature that stands in for one of those is needed.
pub fn not_needed_while(build: &Value, cannot: &dyn Fn(&str) -> bool) -> Vec<&'static str> {
    NOT_NEEDED
        .iter()
        .filter(|(_, when, _)| holds(build, *when))
        .map(|(name, _, _)| *name)
        .filter(|name| {
            !STANDS_IN
                .iter()
                .any(|(stand_in, other)| stand_in == name && cannot(other))
        })
        .collect()
}

/// The field a value path names: `layout.frame_ids[2]` names `layout.frame_ids`.
pub fn field_of(path: &str) -> &str {
    path.split('[').next().unwrap_or(path)
}

fn covers(rule: &str, path: &str) -> bool {
    let field = field_of(path);
    if rule.ends_with('.') {
        field.starts_with(rule)
    } else {
        field == rule
    }
}

/// The feature a value belongs to, when the row can turn it off.
pub fn feature_of(path: &str) -> Option<&'static RowFeature> {
    ROW_FEATURES
        .iter()
        .find(|feature| feature.paths.iter().any(|rule| covers(rule, path)))
}

fn at<'a>(build: &'a Value, path: &str) -> Option<&'a Value> {
    path.split('.').try_fold(build, |value, key| value.get(key))
}

fn at_mut<'a>(build: &'a mut Value, path: &str) -> Option<&'a mut Value> {
    path.split('.')
        .try_fold(build, |value, key| value.get_mut(key))
}

fn is_recorded(value: &Value) -> bool {
    crate::row_recipe::number(value).is_some_and(|value| (0x10_0000..0x7FFF_0000).contains(&value))
}

/// Why the runtime does not read a value in this row, or `None` when it does.
pub fn unused(build: &Value, path: &str) -> Option<&'static str> {
    UNUSED_WHEN
        .iter()
        .find(|rule| rule.paths.iter().any(|each| covers(each, path)) && holds(build, rule.when))
        .map(|rule| rule.why)
}

/// Whether the deciding value of a row is as `when` says.
fn holds(build: &Value, when: When) -> bool {
    match when {
        When::Recorded(address) => at(build, address).is_some_and(is_recorded),
        When::AllRecorded(addresses) => addresses
            .iter()
            .all(|address| at(build, address).is_some_and(is_recorded)),
        When::Absent(address) => at(build, address).is_some_and(|value| !is_recorded(value)),
        When::Valued(path) => at(build, path)
            .and_then(crate::row_recipe::number)
            .is_some(),
        When::False(flag) => at(build, flag).and_then(Value::as_bool) == Some(false),
        When::NotTrue(flag) => at(build, flag).and_then(Value::as_bool) != Some(true),
    }
}

fn zero(value: &mut Value) {
    if let Value::Array(items) = value {
        items.iter_mut().for_each(zero);
        return;
    }
    let cleared = match &*value {
        Value::String(text) if text.starts_with("0x") => json!("0x0"),
        Value::Number(_) => json!(0),
        _ => return,
    };
    *value = cleared;
}

/// Clears the field a value path names, as `clear` says.
pub fn clear(build: &mut Value, path: &str, how: Clear) {
    let Some(value) = at_mut(build, field_of(path)) else {
        return;
    };
    match how {
        Clear::Zero => zero(value),
        Clear::Absent => *value = json!(ABSENT),
        Clear::Empty => *value = json!([]),
        Clear::Null => *value = Value::Null,
        Clear::NoBytes => *value = json!(""),
    }
}

/// Turns a feature off in a row's build part.
pub fn switch_off(build: &mut Value, feature: &RowFeature) {
    for off in feature.off {
        match *off {
            Off::Flag(path) => {
                if let Some(flag) = at_mut(build, path) {
                    *flag = json!(false);
                }
            }
            Off::Part(name) => build[name] = Value::Null,
            Off::Field(path) => {
                if let Some(field) = at_mut(build, path) {
                    *field = Value::Null;
                }
            }
        }
    }
}

/// Turns off the feature of that name, through every part of the row it has, and clears each of
/// its values that a path names, so a feature that is off holds nothing of another build.
pub fn turn_off(build: &mut Value, name: &str) {
    for feature in ROW_FEATURES.iter().filter(|feature| feature.name == name) {
        switch_off(build, feature);
        for path in feature.paths.iter().filter(|path| !path.ends_with('.')) {
            clear(build, path, feature.clear);
        }
    }
}

/// How a value of a feature that is off is cleared where it sits: an address inside a list of
/// signatures becomes zero with the rest of that list, since a list holds no single address.
pub fn clear_value(build: &mut Value, path: &str, feature: &RowFeature) {
    let how = match feature.clear {
        Clear::Absent if path.contains('[') => Clear::Zero,
        how => how,
    };
    clear(build, path, how);
}

/// The key of a row that names the features it has off and the values that turned them off. The
/// runtime reads only `frame` and `build`, so it changes nothing in a browser; the feature gate
/// reads it.
pub const SWITCHED_OFF: &str = "switched_off";

/// The feature checks a row's switched-off features excuse, by the names the row gives.
pub fn excused_checks(row: &Value) -> Vec<(&'static str, &'static str)> {
    let names: Vec<&str> = row[SWITCHED_OFF]
        .as_array()
        .map_or(&[][..], Vec::as_slice)
        .iter()
        .filter_map(|entry| entry["feature"].as_str())
        .collect();
    let mut out = Vec::new();
    for feature in ROW_FEATURES
        .iter()
        .filter(|feature| names.contains(&feature.name))
    {
        for check in feature.checks {
            if !out.contains(&(feature.name, *check)) {
                out.push((feature.name, *check));
            }
        }
    }
    out
}

/// The switched-off feature that excuses a feature check, if one does.
pub fn excuses(excused: &[(&'static str, &'static str)], check: &str) -> Option<&'static str> {
    excused
        .iter()
        .find(|(_, rule)| {
            if rule.ends_with('-') {
                check.starts_with(rule)
            } else {
                check == *rule
            }
        })
        .map(|(name, _)| *name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nfr6_every_row_value_of_a_feature_has_one_switch() {
        assert_eq!(
            feature_of("split.flex_layout_host").unwrap().name,
            "split view"
        );
        assert_eq!(
            feature_of("toolbar.dev.colours[3][0]").unwrap().name,
            "developer colours"
        );
        assert_eq!(
            feature_of("layout.frame_ids[1]").unwrap().name,
            "frame colour"
        );
        assert_eq!(
            feature_of("suggest.match_size").unwrap().name,
            "address suggestions"
        );
        assert_eq!(
            feature_of("omnibox.match_size").unwrap().name,
            "address bar functions"
        );
        // The frame has no switch: the window cannot do without it.
        for core in ["frame.client_view_bounds", "tabs.tab_count"] {
            assert!(feature_of(core).is_none(), "{core}");
            assert!(!is_reflected(core), "{core}");
        }
        // The window's views and widget have no switch either; the runtime finds them itself.
        for reflected in REFLECTED {
            assert!(feature_of(reflected).is_none(), "{reflected}");
            assert!(is_reflected(reflected), "{reflected}");
        }
        // A value that only looks like a section's name is not in it.
        assert!(feature_of("splitter.width").is_none());
    }

    #[test]
    fn nfr6_a_value_only_one_feature_reads_turns_that_feature_off() {
        for (path, name) in [
            ("layout.on_paint", "frame colour"),
            ("layout.on_paint_slot", "frame colour"),
            ("layout.draw_color", "frame colour"),
            ("layout.get_color_provider", "frame colour"),
            ("layout.caption_paint", "frame colour"),
            ("layout.caption_paint_slot", "frame colour"),
            ("layout.corner_paint", "frame colour"),
            ("layout.corner_vtable", "frame colour"),
            ("toolbar.get_color", "frame colour"),
            ("layout.browser_window_in_view", "sidebar"),
            ("toolbar.toolbar_layout", "split view"),
        ] {
            assert_eq!(
                feature_of(path).map(|feature| feature.name),
                Some(name),
                "{path}"
            );
        }
        let mut build = json!({
            "layout": {
                "provider_verified": true,
                "frame_ids": [1, 2],
                "draw_color": "0x349cc90",
                "caption_paint_slot": "0x72",
                "on_paint": "0x14ebf30",
            },
            "toolbar": {"get_color": "0x52b06d0", "toolbar_layout": "0x13094d0"},
            "split": {"supported": true},
        });
        turn_off(&mut build, "frame colour");
        assert_eq!(build["layout"]["provider_verified"], false);
        assert_eq!(build["layout"]["frame_ids"], json!([]));
        assert_eq!(build["layout"]["draw_color"], ABSENT);
        assert_eq!(build["layout"]["caption_paint_slot"], "0x0");
        assert_eq!(build["toolbar"]["get_color"], ABSENT);
        assert_eq!(build["layout"]["on_paint"], ABSENT);
        turn_off(&mut build, "split view");
        assert_eq!(build["split"]["supported"], false);
        assert_eq!(build["toolbar"]["toolbar_layout"], ABSENT);
    }

    #[test]
    fn nfr6_a_reflected_value_is_left_out_of_the_row() {
        let mut build = json!({
            "layout": {"frame_browser_window_offset": "0x340", "frame_vtable": "0x8d2b3c0"},
            "toolbar": {"get_widget_slot": "0xb"},
        });
        leave_out(&mut build, "layout.frame_browser_window_offset");
        leave_out(&mut build, "toolbar.get_widget_slot");
        assert_eq!(
            build,
            json!({"layout": {"frame_vtable": "0x8d2b3c0"}, "toolbar": {}})
        );
        leave_out(&mut build, "layout.frame_vtable");
        assert_eq!(build, json!({"layout": {}, "toolbar": {}}));
        // Where a view keeps its bounds is read from the build, so a made row keeps it.
        assert!(!is_reflected("layout.view_bounds_offset"));
        assert!(feature_of("layout.view_bounds_offset").is_none());
    }

    #[test]
    fn nfr6_the_tab_model_values_are_learned_so_a_row_may_leave_them_out() {
        for path in [
            "tabs.browser_in_view",
            "tabs.get_tab_model",
            "tabs.active_web_contents",
            "navigation.active_web_contents",
            "side_panel.browser_offset",
        ] {
            assert!(is_reflected(path), "{path}");
            assert!(feature_of(path).is_none(), "{path}");
        }
        // The tab count is found only where the build has GetWebContentsAt to count with.
        let with = json!({"tabs": {"tab_at": "0x31122a0", "tab_count": "0x369cbe0"}});
        let without = json!({"tabs": {"tab_at": "0x7fff0000", "tab_count": "0x322a1f0"}});
        assert!(is_reflected_in(&with, "tabs.tab_count"));
        assert!(!is_reflected_in(&without, "tabs.tab_count"));
        assert!(is_reflected_in(&without, "tabs.get_tab_model"));
        // It is left out, not zeroed: no rule of the unused values names it.
        assert!(unused(&with, "tabs.tab_count").is_none());
        // Tab control still has no switch.
        assert!(!is_reflected_in(&with, "tabs.tab_at"));
    }

    #[test]
    fn nfr6_the_frame_table_and_hwnd_for_view_are_found_live_so_a_row_may_leave_them_out() {
        for path in [
            "layout.frame_vtable",
            "frame.frame_view_vtable",
            "frame.hwnd_for_view",
            "frame.hwnd_for_view_prologue",
        ] {
            assert!(is_reflected(path), "{path}");
            assert!(feature_of(path).is_none(), "{path}");
        }
        // The values that confirm them stay values of the row.
        for path in [
            "frame.client_view_bounds",
            "frame.client_view_slot",
            "layout.on_paint",
            "layout.on_paint_slot",
        ] {
            assert!(!is_reflected(path), "{path}");
        }
    }

    #[test]
    fn nfr6_open_url_params_are_left_out_once_the_row_has_its_own_ways_to_open() {
        let own = json!({"navigation": {
            "get_controller": "0x81ba2e0",
            "load_url": "0xcd5330",
            "add_tab_at": "0xbaab620",
        }});
        let no_new_tab = json!({"navigation": {
            "get_controller": "0x81ba2e0",
            "load_url": "0xcd5330",
            "add_tab_at": "0x7fff0000",
        }});
        for path in [
            "navigation.open_url_params",
            "navigation.open_url_params_drop",
        ] {
            assert!(is_reflected_in(&own, path), "{path}");
            assert_eq!(left_out_why(&own, path), Some(OPENS_WITHOUT_PARAMS));
            assert!(!is_reflected_in(&no_new_tab, path), "{path}");
            assert!(!is_reflected_in(&json!({}), path), "{path}");
            assert!(left_out_why(&no_new_tab, path).is_none());
            // Opening addresses has no switch: the row keeps needing a way to open.
            assert!(feature_of(path).is_none(), "{path}");
        }
        // The ways themselves stay values of the row.
        for path in OWN_WAYS_TO_OPEN.iter().chain(&["navigation.open_url"]) {
            assert!(!is_reflected_in(&own, path), "{path}");
        }
        assert_eq!(
            left_out_why(&own, "tabs.get_tab_model"),
            Some("the runtime finds it in the browser's memory")
        );
    }

    #[test]
    fn nfr6_the_focus_behaviour_is_left_out_once_the_row_gives_pages_through_set_web_contents() {
        let with = json!({"app_window": {"set_contents": "0x1148b60", "focus_behavior": null}});
        let without = json!({"app_window": {"set_contents": "0x7fff0000"}});
        let path = "app_window.focus_behavior";
        assert!(is_reflected_in(&with, path));
        assert_eq!(
            left_out_why(&with, path),
            Some("SetWebContents gives a view with a page the focus behaviour ALWAYS itself")
        );
        assert!(!is_reflected_in(&without, path));
        assert!(!is_reflected_in(&json!({}), path));
        // It is left out, not zeroed, and belongs to the second page view, which has no switch.
        assert!(unused(&with, path).is_none());
        assert!(feature_of(path).is_none());
        // The function that gives the page stays a value of the row.
        assert!(!is_reflected_in(&with, "app_window.set_contents"));
    }

    #[test]
    fn nfr6_the_request_focus_address_is_left_out_once_the_row_gives_its_slot() {
        let with = json!({"app_window": {"request_focus": null, "request_focus_slot": "0x31"}});
        let without = json!({"app_window": {"request_focus_slot": null}});
        let path = "app_window.request_focus";
        assert!(is_reflected_in(&with, path));
        assert_eq!(
            left_out_why(&with, path),
            Some("the runtime calls RequestFocus through the page view's class table at the row's slot")
        );
        assert!(!is_reflected_in(&without, path));
        assert!(!is_reflected_in(&json!({}), path));
        // A slot is a number below any address, and still counts.
        assert!(is_reflected_in(
            &json!({"app_window": {"request_focus_slot": 49}}),
            path
        ));
        // The slot stays a value of the row, and the address still belongs to page focus.
        assert!(!is_reflected_in(&with, "app_window.request_focus_slot"));
        assert_eq!(
            feature_of(path).map(|feature| feature.name),
            Some("page focus")
        );
        assert!(unused(&with, path).is_none());
    }

    #[test]
    fn nfr6_the_app_window_parts_beside_the_page_view_turn_off_alone() {
        for (path, name) in [
            ("app_window.feature_impl", "window feature"),
            ("app_window.feature_impl_prologue", "window feature"),
            ("app_window.browser_type", "window feature"),
            ("app_window.window_features", "window feature"),
            ("app_window.detach", "tab moves"),
            ("app_window.insert_prologue", "tab moves"),
            ("app_window.request_focus", "page focus"),
            ("app_window.request_focus_slot", "page focus"),
            ("app_window.request_focus_prologue", "page focus"),
        ] {
            assert_eq!(
                feature_of(path).map(|feature| feature.name),
                Some(name),
                "{path}"
            );
        }
        // What the second page view needs has no switch: a Rivet window places its pages with it.
        for core in [
            "app_window.operator_new",
            "app_window.web_view_ctor",
            "app_window.web_view_size",
            "app_window.add_child",
            "app_window.set_contents",
            "app_window.browser_context",
            "app_window.set_bounds",
            "app_window.destructor_slot",
            "app_window.bounds_changed_slot",
        ] {
            assert!(feature_of(core).is_none(), "{core}");
            assert_eq!(crate::row_find::group_of(core), crate::row_find::WINDOW);
        }
        let mut build = json!({"app_window": {
            "add_child": "0x1105eae",
            "feature_impl": "0x1012888",
            "feature_impl_prologue": "5657534883ec204489c389d64889cf",
            "browser_type": "0x10",
            "window_features": [1, 5, 6],
            "detach": "0xa408856",
            "detach_prologue": "5657534883ec4048",
            "insert": "0xa408332",
            "insert_prologue": "4157415641554154",
            "request_focus": "0x2dd71a0",
            "request_focus_prologue": "564883ec204889ce",
            "request_focus_slot": null,
        }});
        turn_off(&mut build, "window feature");
        let part = &build["app_window"];
        assert!(part["feature_impl"].is_null());
        assert!(part["window_features"].is_null());
        assert_eq!(part["feature_impl_prologue"], "");
        assert_eq!(part["browser_type"], "0x0");
        assert_eq!(part["detach"], "0xa408856");
        turn_off(&mut build, "tab moves");
        let part = &build["app_window"];
        assert!(part["detach"].is_null() && part["insert"].is_null());
        assert_eq!(part["detach_prologue"], "");
        assert_eq!(part["insert_prologue"], "");
        assert_eq!(part["request_focus"], "0x2dd71a0");
        turn_off(&mut build, "page focus");
        let part = &build["app_window"];
        assert!(part["request_focus"].is_null() && part["request_focus_slot"].is_null());
        assert_eq!(part["request_focus_prologue"], "");
        // The part itself stays: the second page view still has its values.
        assert_eq!(part["add_child"], "0x1105eae");
        // Only tab moves excuse checks: link tabs and the Mini Window need them.
        let row = json!({"switched_off": [
            {"feature": "window feature"}, {"feature": "tab moves"}, {"feature": "page focus"}
        ]});
        let excused = excused_checks(&row);
        assert_eq!(excuses(&excused, "mini-pop-out"), Some("tab moves"));
        assert_eq!(excuses(&excused, "tab-moves"), Some("tab moves"));
        assert_eq!(excuses(&excused, "link-new-tab"), Some("tab moves"));
        assert_eq!(excuses(&excused, "split"), None);
        assert_eq!(excuses(&excused, "view-keys"), None);
    }

    #[test]
    fn nfr6_the_outer_window_feature_is_needed_only_where_the_impl_has_no_browser_type() {
        for path in [
            "app_window.feature_outer.function",
            "app_window.feature_outer.prologue",
            "app_window.feature_outer.browser_type",
        ] {
            assert_eq!(
                feature_of(path).map(|feature| feature.name),
                Some("window feature outer"),
                "{path}"
            );
        }
        // A build whose Impl gave the browser type answers through the Impl.
        let impl_answers = json!({"app_window": {
            "feature_impl": "0x1e54e0",
            "browser_type": "0x10",
        }});
        assert_eq!(not_needed(&impl_answers), vec!["window feature outer"]);
        // A build that keeps the Impl inside SupportsWindowFeature gives no browser type there.
        let kept_inside = json!({"app_window": {
            "feature_impl": "0x1dfeb0",
            "feature_outer": {"function": "0x1dfbb0", "browser_type": "0x10"},
        }});
        assert!(not_needed(&kept_inside).is_empty());
        assert!(not_needed(&json!({})).is_empty());
        // An Impl that gave the browser type but cannot be kept on does not answer, so the outer
        // answer is needed. Another feature that is off changes nothing.
        assert!(not_needed_while(&impl_answers, &|name| name == "window feature").is_empty());
        assert_eq!(
            not_needed_while(&impl_answers, &|name| name == "tab moves"),
            vec!["window feature outer"]
        );
        // Every feature that stands in, and the one it stands in for, is a feature of a row.
        for (stand_in, other) in STANDS_IN {
            for name in [stand_in, other] {
                assert!(ROW_FEATURES.iter().any(|each| each.name == *name), "{name}");
            }
            assert!(NOT_NEEDED.iter().any(|(name, _, _)| name == stand_in));
        }
        // A build whose own autocomplete was found does not need the older address bar part.
        let own_autocomplete = json!({"suggest": {
            "classifier_for_profile": "0xa1fe010",
            "input_new": "0x3267fa0",
            "start": "0xbe043d0",
        }});
        assert_eq!(not_needed(&own_autocomplete), vec!["address bar functions"]);
        let without_start = json!({"suggest": {
            "classifier_for_profile": "0xa1fe010",
            "input_new": "0x3267fa0",
        }});
        assert!(not_needed(&without_start).is_empty());
        // Turned off, the outer answer is one null field, and the Impl's fields stay.
        let mut build = json!({"app_window": {
            "feature_impl": "0x1e54e0",
            "browser_type": "0x10",
            "feature_outer": {
                "function": "0x1dfbb0",
                "prologue": "56574883ec5889d64889cf488b057ea4eb11",
                "browser_type": "0x10",
            },
        }});
        turn_off(&mut build, "window feature outer");
        let part = &build["app_window"];
        assert!(part["feature_outer"].is_null());
        assert_eq!(part["feature_impl"], "0x1e54e0");
        assert_eq!(part["browser_type"], "0x10");
        // It excuses no check: the new-tab checks hold for it as for the Impl.
        let row = json!({"switched_off": [{"feature": "window feature outer"}]});
        assert!(excused_checks(&row).is_empty());
    }

    #[test]
    fn fr13_the_new_tab_window_type_turns_off_alone() {
        assert_eq!(
            feature_of("app_window.new_tab_type.browser_type").map(|feature| feature.name),
            Some("new tab window type")
        );
        let mut build = json!({"app_window": {
            "feature_impl": null,
            "feature_outer": {"function": "0x1dfbb0", "browser_type": "0x10"},
            "new_tab_type": {"browser_type": "0x10"},
            "detach": "0xa408856",
        }});
        turn_off(&mut build, "new tab window type");
        let part = &build["app_window"];
        assert!(part["new_tab_type"].is_null());
        assert_eq!(part["feature_outer"]["function"], "0x1dfbb0");
        assert_eq!(part["detach"], "0xa408856");
        // Turning the other window feature answers off leaves it.
        let mut build = json!({"app_window": {
            "feature_impl": "0x1e54e0",
            "browser_type": "0x10",
            "new_tab_type": {"browser_type": "0x10"},
        }});
        turn_off(&mut build, "window feature");
        turn_off(&mut build, "window feature outer");
        assert_eq!(build["app_window"]["new_tab_type"]["browser_type"], "0x10");
        // It excuses no check: the new-tab checks hold for it as for the Impl.
        let row = json!({"switched_off": [{"feature": "new tab window type"}]});
        assert!(excused_checks(&row).is_empty());
    }

    #[test]
    fn nfr6_a_value_the_runtime_does_not_read_is_not_a_value_of_the_build() {
        let build = json!({
            "tabs": {"tab_at": "0x326a00", "tab_collection": "0x30"},
        });
        assert!(unused(&build, "tabs.tab_collection").is_some());
        let build = json!({
            "tabs": {"tab_at": "0x7fff0000"},
        });
        assert!(unused(&build, "tabs.tab_collection").is_none());
    }

    #[test]
    fn nfr6_tab_groups_turn_off_without_tab_control() {
        for path in [
            "tabs.get_group",
            "tabs.has_group",
            "tabs.lookup_group",
            "tabs.change_group",
            "tabs.add_to_new_group",
            "tabs.allocate",
        ] {
            assert_eq!(feature_of(path).unwrap().name, "tab groups", "{path}");
        }
        // Tab control itself has no switch.
        for core in [
            "tabs.tab_count",
            "tabs.get_tab_model",
            "tabs.active_web_contents",
        ] {
            assert!(feature_of(core).is_none(), "{core}");
        }
        let mut build = json!({"tabs": {
            "supported": true,
            "groups": true,
            "get_group": "0x2f5ba40",
            "lookup_group": "0x9fa4a10",
            "tab_count": "0x3481560",
        }});
        turn_off(&mut build, "tab groups");
        assert_eq!(build["tabs"]["groups"], false);
        assert_eq!(build["tabs"]["supported"], true);
        assert_eq!(build["tabs"]["get_group"], ABSENT);
        assert_eq!(build["tabs"]["lookup_group"], ABSENT);
        assert_eq!(build["tabs"]["tab_count"], "0x3481560");
    }

    #[test]
    fn nfr6_page_tools_and_the_bubble_anchor_are_switched_off_as_parts() {
        assert_eq!(
            feature_of("page_tools.toggle_devtools[0]").unwrap().name,
            "page tools"
        );
        assert_eq!(
            feature_of("bubble_anchor[1]").unwrap().name,
            "bubble anchor"
        );
        let mut build = json!({
            "page_tools": {"update_target_url": ["0x2f475d0", "41574156"]},
            "bubble_anchor": ["0xaa72dc0", "41574156"],
            "omnibox": {"match_size": "0x1c8"},
        });
        turn_off(&mut build, "page tools");
        turn_off(&mut build, "bubble anchor");
        assert!(build["page_tools"].is_null());
        assert!(build["bubble_anchor"].is_null());
        assert_eq!(build["omnibox"]["match_size"], "0x1c8");
        let row = json!({"switched_off": [{"feature": "bubble anchor"}]});
        let excused = excused_checks(&row);
        assert_eq!(
            excuses(&excused, "permission-bubble"),
            Some("bubble anchor")
        );
        assert_eq!(excuses(&excused, "security-chip"), None);
    }

    #[test]
    fn nfr6_the_security_chip_turns_on_without_the_address_suggestions() {
        assert_eq!(
            feature_of("page_info.show_dialog[0]").unwrap().name,
            "security chip"
        );
        assert_eq!(
            feature_of("page_info.security_level").unwrap().name,
            "security chip"
        );
        assert_eq!(
            feature_of("omnibox.show_page_info").unwrap().name,
            "address bar functions"
        );
        let mut build = json!({
            "page_info": {
                "security_level": ["0x4c001a0", "565753"],
                "show_dialog": ["0xa6d3210", "4157"],
            },
            "omnibox": {"match_size": "0x1c8"},
            "suggest": {"match_size": "0x690"},
        });
        turn_off(&mut build, "address bar functions");
        assert!(build["omnibox"].is_null());
        assert_eq!(build["suggest"]["match_size"], "0x690");
        assert_eq!(build["page_info"]["show_dialog"][0], "0xa6d3210");
        // The older part excuses no check: suggestions and the chip have parts of their own.
        let row = json!({"switched_off": [{"feature": "address bar functions"}]});
        assert!(excused_checks(&row).is_empty());
        turn_off(&mut build, "address suggestions");
        assert!(build["suggest"].is_null());
        // Suggestions that are off excuse their own check and not the chip's.
        let row = json!({"switched_off": [{"feature": "address suggestions"}]});
        let excused = excused_checks(&row);
        assert_eq!(
            excuses(&excused, "address-suggest"),
            Some("address suggestions")
        );
        assert_eq!(excuses(&excused, "security-chip"), None);
        turn_off(&mut build, "security chip");
        assert!(build["page_info"].is_null());
        let row = json!({"switched_off": [{"feature": "security chip"}]});
        let excused = excused_checks(&row);
        assert_eq!(excuses(&excused, "security-chip"), Some("security chip"));
        assert_eq!(excuses(&excused, "address-suggest"), None);
    }

    #[test]
    fn nfr6_the_screen_origin_has_a_switch_of_its_own_and_is_no_window_value() {
        assert_eq!(feature_of("screen_origin").unwrap().name, "screen origin");
        assert_eq!(
            feature_of("screen_origin[1]").unwrap().name,
            "screen origin"
        );
        // The finder's report counts it apart from the values the window cannot do without.
        assert_eq!(crate::row_find::group_of("screen_origin"), "screen origin");
        let mut build = json!({
            "screen_origin": ["0x9397b0", "41565657534881ece8000000"],
            "bubble_anchor": ["0xaa72dc0", "41574156"],
        });
        turn_off(&mut build, "screen origin");
        assert!(build["screen_origin"].is_null());
        assert_eq!(build["bubble_anchor"][0], "0xaa72dc0");
        // Turning it off excuses no check: a bubble is still placed, from the window's monitor.
        let row = json!({"switched_off": [{"feature": "screen origin"}]});
        assert!(excused_checks(&row).is_empty());
    }

    #[test]
    fn nfr6_a_switched_off_feature_excuses_only_its_own_checks() {
        let row =
            json!({"switched_off": [{"feature": "split view"}, {"feature": "developer colours"}]});
        let excused = excused_checks(&row);
        assert_eq!(excuses(&excused, "split-grid-4"), Some("split view"));
        assert_eq!(excuses(&excused, "split"), Some("split view"));
        assert_eq!(excuses(&excused, "dev-row"), Some("developer colours"));
        assert_eq!(excuses(&excused, "sidebar"), None);
        assert_eq!(excuses(&excused, "bar-layout"), None);
        assert!(excused_checks(&json!({})).is_empty());
    }
}
