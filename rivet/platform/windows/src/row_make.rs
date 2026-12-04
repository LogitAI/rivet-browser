//! Makes a whole row for one browser build from that build alone.
//!
//! Every address, member offset and slot of the row is a value the finder found in the build
//! (`row_find`), from descriptions written from public Chromium source and the readers of
//! `row_recipe`. The instruction bytes the runtime compares before a call, or copies for a detour,
//! are read from the same build at those addresses. A value the runtime finds in the browser's own
//! memory is left out. A feature with a value that was not found is turned off as `row_features`
//! turns it off, and its values are cleared. The rest are the runtime's own settings, the same for
//! every build, and facts of Chromium's public source. Nothing is read from another build or from
//! any other row. A value the window cannot do without that was not found stops the row.

use std::collections::BTreeMap;

use serde_json::{json, Value};

use crate::chrome_build::{ChromeBuild, PeFile};
use crate::row_features;
use crate::row_find::Found;
use crate::x64;

/// The address a build records for what it does not have.
const ABSENT: &str = "0x7fff0000";
/// The lowest value taken for an address. Offsets and slots lie below it.
const LOWEST_ADDRESS: u64 = 0x10_0000;
const ABSENT_ADDRESS: u64 = 0x7FFF_0000;
/// How many bytes of a function the runtime compares before it calls it.
const CHECK_BYTES: usize = 16;
/// The fewest bytes compared, so a check still tells functions apart.
const CHECK_LEAST: usize = 4;
/// How many bytes a detour writes over the start of a function: `mov rax, hook; jmp rax`.
const HOOK_BYTES: usize = 12;
/// How far a function that is compared whole is read for its `ret`.
const WHOLE_MOST: usize = 64;

/// A setting of the runtime, the same for every build, or a fact of Chromium's public source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Set {
    True,
    False,
    Null,
    /// A count or a number of milliseconds.
    Number(u64),
    Text(&'static str),
    /// The address a build records for what it does not have.
    Absent,
    /// An empty list.
    Empty,
    /// A member offset that public source fixes for every build, written as the runtime reads one.
    Offset(u64),
}

impl Set {
    fn value(self) -> Value {
        match self {
            Set::Offset(offset) => address(offset),
            Set::True => json!(true),
            Set::False => json!(false),
            Set::Null => Value::Null,
            Set::Number(number) => json!(number),
            Set::Text(text) => json!(text),
            Set::Absent => json!(ABSENT),
            Set::Empty => json!([]),
        }
    }
}

/// How the instruction bytes of a function are read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bytes {
    /// The first bytes, which the runtime compares before it calls the function.
    Check,
    /// The first whole instructions, which a detour copies to run the original.
    Hook,
    /// The whole function up to its first `ret`, compared whole.
    Whole,
}

/// Where the value of a row field comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// An address the finder found.
    Address,
    /// A member offset, a table slot or an object size the finder found.
    Value,
    /// An address or value the finder may find, and `null` when it does not.
    Optional,
    /// A value the runtime finds in the browser's own memory, which the row leaves out.
    Reflected,
    /// The bytes of the function at the field named.
    BytesOf(&'static str, Bytes),
    /// The bytes a detour of the new tab command copies, or none. Without them the new tab
    /// command is left to the browser.
    NewTabHook(&'static str),
    /// `[address, bytes]` for each of these functions that the row records.
    Signatures(&'static [&'static str]),
    /// A function as `[address, bytes]`, found at this path.
    Function(Bytes),
    /// A setting of the runtime or a fact of public source.
    Setting(Set),
    /// A fact of the build that no description reads yet. The feature named turns off, and the
    /// field holds the value given.
    Unread(Set, &'static str),
}

/// One field of the build part of a row.
pub struct Field {
    pub path: &'static str,
    pub kind: Kind,
}

const fn f(path: &'static str, kind: Kind) -> Field {
    Field { path, kind }
}

const A: Kind = Kind::Address;
const V: Kind = Kind::Value;
const O: Kind = Kind::Optional;
const R: Kind = Kind::Reflected;

const fn check(of: &'static str) -> Kind {
    Kind::BytesOf(of, Bytes::Check)
}

const fn hook(of: &'static str) -> Kind {
    Kind::BytesOf(of, Bytes::Hook)
}

const fn set(value: Set) -> Kind {
    Kind::Setting(value)
}

/// Every field of a row's build part but its name, module and version, as the runtime reads it.
pub const FIELDS: &[Field] = &[
    // The top row.
    f("toolbar.get_widget_slot", R),
    f(
        "toolbar.dev.colours",
        Kind::Unread(Set::Empty, "developer colours"),
    ),
    f("toolbar.content_window_for_hwnd", A),
    f("toolbar.widget_for_window", R),
    // No part of the top row is left to the browser.
    f("toolbar.skip", set(Set::Text(""))),
    f("toolbar.toolbar_layout", A),
    f("toolbar.get_color", A),
    // Opening addresses. Its values have no switch.
    f("navigation.supported", set(Set::True)),
    f("navigation.content_window_for_hwnd", A),
    f("navigation.browser_view_for_window", A),
    f("navigation.active_web_contents", R),
    f("navigation.gurl_from_text", A),
    // The description finds `GURL::GURL(std::string_view)`, which reads 8-bit text.
    f("navigation.gurl_wide", set(Set::False)),
    f("navigation.gurl_empty", A),
    f("navigation.gurl_drop", A),
    f("navigation.open_url_params", A),
    f("navigation.open_url_params_drop", A),
    f("navigation.open_url", A),
    f("navigation.get_controller", O),
    f("navigation.load_url", O),
    f("navigation.add_tab_at", O),
    f(
        "navigation.signatures",
        Kind::Signatures(&[
            "navigation.content_window_for_hwnd",
            "navigation.browser_view_for_window",
            "navigation.gurl_from_text",
            "navigation.gurl_empty",
            "navigation.gurl_drop",
            "navigation.open_url_params",
            "navigation.open_url_params_drop",
            "navigation.open_url",
            "navigation.get_controller",
            "navigation.load_url",
            "navigation.add_tab_at",
        ]),
    ),
    // Tab control. Its values have no switch but the tab groups.
    f("tabs.supported", set(Set::True)),
    f("tabs.content_window_for_hwnd", A),
    f("tabs.browser_view_for_window", A),
    f("tabs.active_web_contents", R),
    f("tabs.browser_in_view", R),
    f("tabs.groups", set(Set::True)),
    f("tabs.get_tab_model", R),
    f("tabs.tab_count", A),
    f("tabs.tab_at", A),
    // Read only by a build without its own `GetWebContentsAt`, which this row's `tab_at` is.
    f("tabs.tab_object", set(Set::Absent)),
    f("tabs.tab_collection", V),
    f("tabs.tab_contents", V),
    f("tabs.activate_tab", A),
    f("tabs.close_tab", A),
    f("tabs.title", A),
    f("tabs.new_tab", A),
    f("tabs.new_tab_prologue", Kind::NewTabHook("tabs.new_tab")),
    // `chrome::NewTab(BrowserWindowInterface*, NewTabTypes)` takes no address in public source.
    f("tabs.new_tab_address", set(Set::Null)),
    f("tabs.new_tab_takes_address", set(Set::False)),
    // The start page opens in the new tab command itself.
    f("tabs.new_tab_delay_ms", set(Set::Number(0))),
    f("tabs.new_tab_by_open_url", set(Set::Null)),
    f("tabs.last_committed_url", A),
    f("tabs.visible_url", A),
    f("tabs.get_group", A),
    f("tabs.has_group", A),
    f("tabs.lookup_group", A),
    f("tabs.change_group", A),
    f("tabs.allocate", A),
    f("tabs.add_to_new_group", A),
    f("tabs.allocate_prologue", check("tabs.allocate")),
    f(
        "tabs.add_to_new_group_prologue",
        check("tabs.add_to_new_group"),
    ),
    f(
        "tabs.signatures",
        Kind::Signatures(&[
            "tabs.get_group",
            "tabs.has_group",
            "tabs.lookup_group",
            "tabs.change_group",
            "tabs.content_window_for_hwnd",
            "tabs.browser_view_for_window",
            "tabs.tab_at",
            "tabs.activate_tab",
            "tabs.close_tab",
            "tabs.title",
            // The new tab command is left out: Rivet detours it before tab control checks its
            // functions, and its own prologue check covers it.
            "tabs.last_committed_url",
            "tabs.visible_url",
        ]),
    ),
    // Split view.
    f("split.supported", set(Set::True)),
    f("split.add_to_new_split", A),
    f(
        "split.split_adds_active",
        Kind::Unread(Set::False, "split view"),
    ),
    f(
        "split.split_vector_ends_by_pointer",
        Kind::Unread(Set::False, "split view"),
    ),
    f("split.remove_split", A),
    f("split.get_split_for_tab", A),
    f("split.allocate", A),
    f("split.set_rounded_corners", A),
    f(
        "split.set_rounded_corners_prologue",
        hook("split.set_rounded_corners"),
    ),
    f("split.set_rounded_corners_changed", A),
    f("split.set_rounded_corners_parity", A),
    f("split.update_border", A),
    f("split.update_border_prologue", hook("split.update_border")),
    f("split.set_border_slot", V),
    f("split.set_visible_slot", V),
    f("split.outline_member", V),
    f("split.calculate_layout", A),
    f(
        "split.calculate_layout_prologue",
        hook("split.calculate_layout"),
    ),
    f("split.layout_delegate_offset", V),
    f("split.split_insets_member", V),
    f("split.containers_member", V),
    f("split.container_count_member", V),
    f("split.active_member", V),
    f("split.schedule_paint", A),
    f(
        "split.schedule_paint_prologue",
        hook("split.schedule_paint"),
    ),
    f("split.web_contents_focused", A),
    f(
        "split.web_contents_focused_prologue",
        hook("split.web_contents_focused"),
    ),
    f("split.container_layout", A),
    f("split.container_delegate_offset", V),
    f("split.mini_toolbar_member", V),
    f("split.flex_layout", A),
    f("split.flex_layout_host", V),
    f("split.location_bar_vtable", A),
    f(
        "split.signatures",
        Kind::Signatures(&[
            "split.add_to_new_split",
            "split.remove_split",
            "split.get_split_for_tab",
            "split.allocate",
        ]),
    ),
    // The Sidebar.
    f("side_panel.supported", set(Set::True)),
    f("side_panel.side_panel_vtable", A),
    f("side_panel.browser_offset", R),
    f("side_panel.features_offset", V),
    f("side_panel.features_coordinator", V),
    f("side_panel.browser_view_view_vtable", A),
    f("side_panel.coordinator_vtable", A),
    f("side_panel.show", A),
    f("side_panel.show_prologue", check("side_panel.show")),
    f("side_panel.entry_id_to_string", A),
    f(
        "side_panel.entry_id_to_string_prologue",
        check("side_panel.entry_id_to_string"),
    ),
    f(
        "side_panel.extension_entry",
        Kind::Unread(Set::Number(0), "sidebar"),
    ),
    f(
        "side_panel.entry_count",
        Kind::Unread(Set::Number(0), "sidebar"),
    ),
    f(
        "side_panel.hidden_entries",
        Kind::Unread(Set::Empty, "sidebar"),
    ),
    f("side_panel.toggle", A),
    f("side_panel.toggle_prologue", check("side_panel.toggle")),
    f("side_panel.entry_showing", A),
    f(
        "side_panel.entry_showing_prologue",
        check("side_panel.entry_showing"),
    ),
    f("side_panel.registry_from", A),
    f(
        "side_panel.registry_from_prologue",
        check("side_panel.registry_from"),
    ),
    f("side_panel.get_color_provider", A),
    f(
        "side_panel.get_color_provider_prologue",
        check("side_panel.get_color_provider"),
    ),
    f("side_panel.source_in_widget", V),
    f("side_panel.color_source", V),
    f("side_panel.generate_colors_css", A),
    f(
        "side_panel.generate_colors_css_prologue",
        check("side_panel.generate_colors_css"),
    ),
    // Unset, each means what the runtime documents for it.
    f("side_panel.registry_end", set(Set::Null)),
    f("side_panel.registry_in_coordinator", set(Set::Null)),
    f("side_panel.registry_entries", set(Set::Null)),
    f("side_panel.coordinator_browser", set(Set::Null)),
    f("side_panel.entry_key_size", set(Set::Null)),
    f("side_panel.extensions_by_toggle", set(Set::Null)),
    f("side_panel.event_handler_for_point", A),
    // The frame. Whether the colour provider's tree layout holds on this build is not read from it.
    f(
        "layout.provider_verified",
        Kind::Unread(Set::False, "frame colour"),
    ),
    f("layout.on_paint_slot", V),
    f("layout.on_paint", A),
    f("layout.get_color_provider", A),
    f("layout.draw_color", A),
    f("layout.frame_ids", Kind::Unread(Set::Empty, "frame colour")),
    f("layout.corner_vtable", A),
    f("layout.corner_paint", A),
    f("layout.caption_vtable", A),
    f("layout.caption_paint_slot", V),
    f("layout.caption_paint", A),
    f("layout.view_bounds_offset", V),
    f("layout.frame_vtable", R),
    f("layout.on_paint_prologue", check("layout.on_paint")),
    f("layout.draw_color_prologue", check("layout.draw_color")),
    f(
        "layout.get_color_provider_prologue",
        check("layout.get_color_provider"),
    ),
    f("layout.corner_paint_prologue", check("layout.corner_paint")),
    f("layout.frame_browser_window_offset", R),
    f("layout.browser_window_in_view", V),
    f(
        "layout.caption_paint_prologue",
        check("layout.caption_paint"),
    ),
    f(
        "layout.caption_ink_ids",
        Kind::Unread(Set::Empty, "frame colour"),
    ),
    // The app window. Its second page view has no switch.
    f("app_window.feature_impl", A),
    f(
        "app_window.feature_impl_prologue",
        hook("app_window.feature_impl"),
    ),
    f("app_window.browser_type", V),
    // `SupportsWindowFeature`, which answers in place of an Impl the build keeps inside it.
    f("app_window.feature_outer.function", A),
    f(
        "app_window.feature_outer.prologue",
        hook("app_window.feature_outer.function"),
    ),
    f("app_window.feature_outer.browser_type", V),
    // Where `WindowFeatureController` keeps `browser_type_`, for a build whose `chrome::NewTab` keeps
    // the controller's answer inside it. The controller has no virtual function and declares a
    // `raw_ref` and a `raw_ptr` before it, so it lies at 0x10 on every build. The runtime finds the
    // window's controller in its live objects, and takes it only where the type is there.
    f(
        "app_window.new_tab_type.browser_type",
        set(Set::Offset(0x10)),
    ),
    f("app_window.detach", A),
    f("app_window.detach_prologue", check("app_window.detach")),
    f("app_window.insert", A),
    f("app_window.insert_prologue", check("app_window.insert")),
    f("app_window.operator_new", A),
    f(
        "app_window.operator_new_prologue",
        check("app_window.operator_new"),
    ),
    f("app_window.web_view_ctor", A),
    f(
        "app_window.web_view_ctor_prologue",
        check("app_window.web_view_ctor"),
    ),
    f("app_window.web_view_size", V),
    f("app_window.browser_context", A),
    f(
        "app_window.browser_context_prologue",
        check("app_window.browser_context"),
    ),
    f("app_window.browser_context_offset", O),
    f("app_window.add_child", A),
    f(
        "app_window.add_child_prologue",
        check("app_window.add_child"),
    ),
    f("app_window.set_contents", A),
    f(
        "app_window.set_contents_prologue",
        check("app_window.set_contents"),
    ),
    f("app_window.set_bounds", A),
    f(
        "app_window.set_bounds_prologue",
        check("app_window.set_bounds"),
    ),
    f("app_window.focus_behavior", A),
    f(
        "app_window.focus_behavior_prologue",
        check("app_window.focus_behavior"),
    ),
    f("app_window.request_focus", A),
    f(
        "app_window.request_focus_prologue",
        check("app_window.request_focus"),
    ),
    f("app_window.request_focus_slot", O),
    f("app_window.destructor_slot", V),
    f("app_window.bounds_changed_slot", V),
    // Unset means Chromium's own `WindowFeature` numbers.
    f("app_window.window_features", set(Set::Null)),
    // The address bar's suggestions and page info.
    f("omnibox.profile_from_context", A),
    f("omnibox.browser_context", A),
    f("omnibox.classifier_for_profile", A),
    f("omnibox.classify", A),
    f("omnibox.match_new", A),
    f("omnibox.match_drop", A),
    f("omnibox.match_size", V),
    f("omnibox.match_destination", V),
    f("omnibox.visible_security_state", A),
    f("omnibox.security_level", A),
    f("omnibox.security_state_drop", A),
    f("omnibox.delete", A),
    f("omnibox.show_page_info", A),
    f("omnibox.provider_client_new", A),
    f("omnibox.provider_client_size", V),
    f("omnibox.scheme_classifier_new", A),
    f("omnibox.scheme_classifier_size", V),
    f("omnibox.default_providers", A),
    f("omnibox.controller_new", A),
    f("omnibox.controller_size", V),
    f("omnibox.controller_published_result", V),
    f("omnibox.input_new", A),
    f("omnibox.input_drop", A),
    f("omnibox.input_prevent_inline", V),
    f("omnibox.input_omit_asynchronous", V),
    f("omnibox.start", A),
    f("omnibox.allocate", A),
    f("omnibox.match_contents", V),
    f("omnibox.match_description", V),
    f(
        "omnibox.signatures",
        Kind::Signatures(&[
            "omnibox.profile_from_context",
            "omnibox.browser_context",
            "omnibox.classifier_for_profile",
            "omnibox.classify",
            "omnibox.match_new",
            "omnibox.match_drop",
            "omnibox.visible_security_state",
            "omnibox.security_level",
            "omnibox.security_state_drop",
            "omnibox.delete",
            "omnibox.show_page_info",
            "omnibox.provider_client_new",
            "omnibox.scheme_classifier_new",
            "omnibox.default_providers",
            "omnibox.controller_new",
            "omnibox.input_new",
            "omnibox.input_drop",
            "omnibox.start",
            "omnibox.allocate",
        ]),
    ),
    // Typed text and suggestions, from the autocomplete the browser keeps for the profile.
    f("suggest.browser_context", Kind::Function(Bytes::Check)),
    f(
        "suggest.classifier_for_profile",
        Kind::Function(Bytes::Check),
    ),
    f("suggest.classifier_controller", V),
    f("suggest.classifier_scheme", V),
    f("suggest.input_new", Kind::Function(Bytes::Check)),
    f("suggest.input_page_argument", V),
    f("suggest.input_drop", Kind::Function(Bytes::Check)),
    f("suggest.input_prevent_inline", V),
    f("suggest.input_omit_asynchronous", V),
    f("suggest.start", Kind::Function(Bytes::Check)),
    f("suggest.controller_published_result", V),
    f("suggest.match_size", V),
    f("suggest.match_destination", V),
    f("suggest.match_contents", V),
    f("suggest.match_description", V),
    // The security chip: the page's security level and the page info bubble it opens.
    f("page_info.security_level", Kind::Function(Bytes::Check)),
    f("page_info.show_dialog", Kind::Function(Bytes::Check)),
    // DevTools on a chosen panel and the link under the pointer.
    f("page_tools.toggle_devtools", Kind::Function(Bytes::Check)),
    f("page_tools.show_action", Kind::Function(Bytes::Whole)),
    f("page_tools.update_target_url", Kind::Function(Bytes::Hook)),
    // Bubbles and where Chromium puts a view on the screen.
    f("bubble_anchor", Kind::Function(Bytes::Hook)),
    f("screen_origin", Kind::Function(Bytes::Check)),
];

/// The frame values of a row, which the window cannot do without.
pub const FRAME: &[&str] = &["frame.client_view_slot", "frame.client_view_bounds"];

/// The build a row is made for.
pub struct Identity {
    /// The browser's name, as the launcher names it.
    pub browser: String,
    /// The module that holds the browser UI.
    pub module: String,
    pub version: [u16; 4],
}

/// The browser that keeps its UI in `module`, where only one does. Brave keeps its UI in a
/// `chrome.dll` too, so its name is given.
pub fn browser_of(module: &str) -> Option<&'static str> {
    match module.to_ascii_lowercase().as_str() {
        "chrome.dll" => Some("Google Chrome"),
        "msedge.dll" => Some("Microsoft Edge"),
        "whale.dll" => Some("Naver Whale"),
        "samsunginternet.dll" => Some("Samsung Internet"),
        _ => None,
    }
}

/// A version as `a.b.c.d`.
pub fn parse_version(text: &str) -> Option<[u16; 4]> {
    let parts: Vec<u16> = text
        .split('.')
        .map(|part| part.parse().ok())
        .collect::<Option<_>>()?;
    parts.try_into().ok()
}

/// What was made of one build.
#[derive(Debug)]
pub struct Made {
    /// The row: `{frame, build, switched_off}`.
    pub row: Value,
    /// Each feature turned off, with the values that turned it off.
    pub off: BTreeMap<&'static str, Vec<String>>,
    /// What else the row does without, a sentence each.
    pub notes: Vec<String>,
}

/// Reads the instruction bytes of the build at an address.
pub trait Code {
    fn bytes(&self, rva: u32, how: Bytes) -> Result<Vec<u8>, String>;
}

impl Code for PeFile<'_> {
    fn bytes(&self, rva: u32, how: Bytes) -> Result<Vec<u8>, String> {
        if !self.is_code(rva) {
            return Err(format!("{rva:#x} is not code"));
        }
        match how {
            Bytes::Check => check_bytes(self.read(rva, CHECK_BYTES), rva),
            Bytes::Hook => hook_bytes(self.read(rva, HOOK_BYTES + 32), rva),
            Bytes::Whole => whole_bytes(self.read(rva, WHOLE_MOST), rva),
        }
    }
}

/// The bytes compared before a call: the first `CHECK_BYTES`, ending before an instruction that
/// holds an absolute 64-bit address, which moves when the module loads elsewhere.
pub fn check_bytes(bytes: Option<&[u8]>, rva: u32) -> Result<Vec<u8>, String> {
    let bytes = bytes.ok_or_else(|| format!("{rva:#x} lies outside the module"))?;
    let mut at = 0;
    while at < bytes.len() {
        if matches!(&bytes[at..], [0x48 | 0x49, 0xB8..=0xBF, ..]) {
            break;
        }
        match x64::decode_body(&bytes[at..]) {
            Some(instruction) => at += instruction.length,
            None => at = bytes.len(),
        }
    }
    let end = at.min(bytes.len());
    if end < CHECK_LEAST {
        return Err(format!("{rva:#x} starts with an absolute address"));
    }
    Ok(bytes[..end].to_vec())
}

/// The first whole instructions a detour copies, at least `HOOK_BYTES` of them. The copy runs
/// elsewhere, so none may branch or read memory relative to itself, but a last stack cookie load
/// `mov rax, [rip + cookie]`, which the detour redoes from its absolute address.
pub fn hook_bytes(bytes: Option<&[u8]>, rva: u32) -> Result<Vec<u8>, String> {
    let bytes = bytes.ok_or_else(|| format!("{rva:#x} lies outside the module"))?;
    let mut at = 0;
    while at < HOOK_BYTES {
        let rest = &bytes[at..];
        let instruction = x64::decode(rest)
            .filter(|instruction| instruction.length <= rest.len())
            .ok_or_else(|| {
                format!("{rva:#x}: the instruction {at} bytes in is not one a detour may copy")
            })?;
        let piece = &rest[..instruction.length];
        at += instruction.length;
        if piece.len() == 7 && piece[..3] == [0x48, 0x8B, 0x05] {
            if at >= HOOK_BYTES {
                break;
            }
            return Err(format!(
                "{rva:#x} loads its stack cookie {at} bytes in, inside the {HOOK_BYTES} a detour writes"
            ));
        }
        if instruction.relative.is_some() || ends_flow(piece) {
            return Err(format!(
                "{rva:#x} branches, returns or reads memory relative to itself in its first {HOOK_BYTES} bytes"
            ));
        }
    }
    Ok(bytes[..at].to_vec())
}

/// Whether an instruction leaves the function: `ret`, `int3` or an indirect `call` or `jmp`.
fn ends_flow(piece: &[u8]) -> bool {
    let mut at = 0;
    while at < piece.len() && matches!(piece[at], 0x66 | 0xF2 | 0xF3) {
        at += 1;
    }
    if at < piece.len() && piece[at] & 0xF0 == 0x40 {
        at += 1;
    }
    match piece.get(at) {
        Some(0xC3 | 0xC2 | 0xCC) => true,
        Some(0xFF) => piece
            .get(at + 1)
            .is_some_and(|modrm| (2..=5).contains(&((modrm >> 3) & 7))),
        _ => false,
    }
}

/// A whole short function, up to and with its first `ret`.
pub fn whole_bytes(bytes: Option<&[u8]>, rva: u32) -> Result<Vec<u8>, String> {
    let bytes = bytes.ok_or_else(|| format!("{rva:#x} lies outside the module"))?;
    let mut at = 0;
    while at < bytes.len() {
        let instruction = x64::decode_body(&bytes[at..])
            .ok_or_else(|| format!("{rva:#x}: an instruction {at} bytes in is not known"))?;
        let ret = bytes[at] == 0xC3;
        at += instruction.length;
        if ret {
            return Ok(bytes[..at.min(bytes.len())].to_vec());
        }
    }
    Err(format!(
        "{rva:#x} does not return within {WHOLE_MOST} bytes"
    ))
}

fn hex_bytes(bytes: &[u8]) -> Value {
    Value::String(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

fn address(value: u64) -> Value {
    Value::String(format!("{value:#x}"))
}

/// The value the finder found for a field, or for the address of a pair at that field.
fn found_at(found: &Found, path: &str) -> Option<u64> {
    found
        .values
        .get(path)
        .or_else(|| found.values.get(&format!("{path}[0]")))
        .copied()
}

/// The address a row records at a path, when it records one.
fn recorded(build: &Value, path: &str) -> Option<u32> {
    crate::row_recipe::number(at(build, path)?)
        .filter(|value| (LOWEST_ADDRESS..ABSENT_ADDRESS).contains(value))
        .and_then(|value| u32::try_from(value).ok())
}

fn at<'a>(build: &'a Value, path: &str) -> Option<&'a Value> {
    path.split('.').try_fold(build, |value, key| value.get(key))
}

/// Puts a value at a path, making the objects on the way.
fn put(build: &mut Value, path: &str, value: Value) {
    let mut keys: Vec<&str> = path.split('.').collect();
    let Some(last) = keys.pop() else { return };
    let holder = keys.into_iter().try_fold(build, |holder, key| {
        holder.as_object_mut().map(|object| {
            object
                .entry(key)
                .or_insert_with(|| Value::Object(serde_json::Map::new()))
        })
    });
    if let Some(object) = holder.and_then(Value::as_object_mut) {
        object.insert(last.to_owned(), value);
    }
}

/// Replaces the value at a path that holds one, and leaves a part that is off as it is.
fn replace(build: &mut Value, path: &str, value: Value) {
    let target = path
        .split('.')
        .try_fold(build, |value, key| value.get_mut(key));
    if let Some(target) = target.filter(|target| !target.is_null()) {
        *target = value;
    }
}

/// Why a field cannot be filled from the build, or `None` when it can.
fn unreadable(field: &Field, found: &Found, code: &dyn Code) -> Option<String> {
    match field.kind {
        Kind::Address | Kind::Value => match found_at(found, field.path) {
            None => Some("not found".to_owned()),
            Some(_) => None,
        },
        Kind::Function(how) => match found_at(found, field.path) {
            None => Some("not found".to_owned()),
            Some(at) => code
                .bytes(at as u32, how)
                .err()
                .map(|why| format!("its bytes: {why}")),
        },
        Kind::BytesOf(of, Bytes::Hook) => found_at(found, of).and_then(|at| {
            code.bytes(at as u32, Bytes::Hook)
                .err()
                .map(|why| format!("a detour cannot copy its start: {why}"))
        }),
        _ => None,
    }
}

/// Makes the row of one build from the values the finder found in it and the build's own code.
pub fn assemble(identity: &Identity, found: &Found, code: &dyn Code) -> Result<Made, String> {
    let found_row = found.as_row();
    let left_out = |path: &str| row_features::left_out_why(&found_row, path).is_some();
    let unused = |path: &str| row_features::unused(&found_row, path).is_some();
    let mut off: BTreeMap<&'static str, Vec<String>> = BTreeMap::new();
    let mut missing: Vec<String> = FRAME
        .iter()
        .filter(|path| !found.values.contains_key(**path))
        .map(|path| format!("{path}: not found"))
        .collect();
    // Each field the runtime reads on this build that cannot be filled, with why.
    let mut unfilled: Vec<(&Field, String)> = Vec::new();
    for field in FIELDS {
        if let Kind::Unread(_, feature) = field.kind {
            off.entry(feature)
                .or_default()
                .push(format!("{}: no description reads it", field.path));
            continue;
        }
        let Some(why) = unreadable(field, found, code) else {
            continue;
        };
        if left_out(field.path) || unused(field.path) {
            continue;
        }
        unfilled.push((field, why));
    }
    // A feature the build answers another way is left off, and its values stop nothing. One that
    // stands in for a feature this row cannot keep on is needed, whatever was found.
    let not_needed = row_features::not_needed_while(&found_row, &|name| {
        off.contains_key(name)
            || unfilled.iter().any(|(field, _)| {
                row_features::feature_of(field.path).is_some_and(|feature| feature.name == name)
            })
    });
    for (field, why) in unfilled {
        match row_features::feature_of(field.path) {
            Some(feature) if not_needed.contains(&feature.name) => {}
            Some(feature) => off
                .entry(feature.name)
                .or_default()
                .push(format!("{}: {why}", field.path)),
            None => missing.push(format!("{}: {why}", field.path)),
        }
    }
    if !missing.is_empty() {
        return Err(format!(
            "the window needs values this build did not give: {}",
            missing.join("; ")
        ));
    }

    let mut build = json!({
        "browser": identity.browser,
        "module": identity.module,
        "version": identity.version,
    });
    for field in FIELDS {
        // A feature that is off holds none of its values, not even the ones that were found.
        let feature_off = row_features::feature_of(field.path)
            .is_some_and(|feature| off.contains_key(feature.name));
        let value = match feature_off {
            true => None,
            false => found_at(found, field.path),
        };
        let written = match field.kind {
            Kind::Address | Kind::Value => match value {
                Some(value) => Some(address(value)),
                None if left_out(field.path) => None,
                None if unused(field.path) => Some(json!("0x0")),
                None if field.kind == Kind::Address => Some(json!(ABSENT)),
                None => Some(json!("0x0")),
            },
            Kind::Optional => match value {
                Some(value) => Some(address(value)),
                None if left_out(field.path) => None,
                None => Some(Value::Null),
            },
            Kind::Reflected => None,
            Kind::Setting(value) | Kind::Unread(value, _) => Some(value.value()),
            Kind::BytesOf(..) | Kind::NewTabHook(_) => Some(json!("")),
            Kind::Signatures(_) => Some(json!([])),
            Kind::Function(_) => Some(json!([value.map_or(json!(ABSENT), address), ""])),
        };
        if let Some(written) = written {
            put(&mut build, field.path, written);
        }
    }
    for name in off.keys().chain(&not_needed) {
        row_features::turn_off(&mut build, name);
    }

    // The bytes, read at the addresses the row keeps once its features are set.
    let mut notes = Vec::new();
    for field in FIELDS {
        let bytes_at = |path: &str, how: Bytes| -> Result<Value, String> {
            match recorded(&build, path) {
                Some(at) => code.bytes(at, how).map(|bytes| hex_bytes(&bytes)),
                None => Ok(json!("")),
            }
        };
        let written = match field.kind {
            Kind::BytesOf(of, how) => bytes_at(of, how)?,
            Kind::NewTabHook(of) => {
                match recorded(&build, of).map(|at| code.bytes(at, Bytes::Hook)) {
                    Some(Ok(bytes)) => hex_bytes(&bytes),
                    Some(Err(why)) => {
                        notes.push(format!(
                        "a new tab of a Rivet window opens the browser's own new tab page, since {why}"
                    ));
                        json!("")
                    }
                    None => json!(""),
                }
            }
            Kind::Signatures(paths) => {
                let mut list = Vec::new();
                for path in paths {
                    if let Some(at) = recorded(&build, path) {
                        list.push(json!([
                            address(u64::from(at)),
                            hex_bytes(&code.bytes(at, Bytes::Check)?)
                        ]));
                    }
                }
                Value::Array(list)
            }
            Kind::Function(how) => {
                // A pair keeps its address first. A part that is off holds no pair.
                let start = at(&build, field.path)
                    .and_then(|pair| pair.get(0))
                    .and_then(crate::row_recipe::number)
                    .filter(|value| (LOWEST_ADDRESS..ABSENT_ADDRESS).contains(value))
                    .and_then(|value| u32::try_from(value).ok());
                match start {
                    Some(start) => json!([
                        address(u64::from(start)),
                        hex_bytes(&code.bytes(start, how)?)
                    ]),
                    None => continue,
                }
            }
            _ => continue,
        };
        replace(&mut build, field.path, written);
    }

    let number = |path: &str| -> Result<u32, String> {
        found
            .values
            .get(path)
            .and_then(|value| u32::try_from(*value).ok())
            .ok_or_else(|| format!("{path} is not a 32-bit value"))
    };
    let frame = ChromeBuild {
        browser: identity.browser.clone(),
        version: identity
            .version
            .iter()
            .map(u16::to_string)
            .collect::<Vec<_>>()
            .join("."),
        module: identity.module.clone(),
        frame_view_vtable: None,
        client_view_slot: number("frame.client_view_slot")?,
        client_view_bounds: number("frame.client_view_bounds")?,
        hwnd_for_view: None,
        hwnd_for_view_prologue: None,
    };
    let switched_off: Vec<Value> = off
        .iter()
        .map(|(feature, values)| json!({"feature": feature, "values": values}))
        .collect();
    let mut row = json!({
        "frame": serde_json::to_value(&frame).map_err(|error| error.to_string())?,
        "build": build,
    });
    row[row_features::SWITCHED_OFF] = Value::Array(switched_off);
    Ok(Made { row, off, notes })
}

/// Reads every value of the made row that has a recipe again from the build, which must give the
/// value the finder found.
pub fn recheck(build: &Value, pe: &PeFile) -> Result<(), String> {
    let mut copy = build.clone();
    let derived = crate::row_recipe::derive_row(&mut copy, pe);
    let changed: Vec<&String> = derived
        .read
        .iter()
        .filter(|line| line.contains("->"))
        .collect();
    if !derived.failed.is_empty() || !changed.is_empty() {
        return Err(format!(
            "the recipes do not confirm the row: failed {:?}, changed {changed:?}",
            derived.failed
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Code whose bytes at an address are made from the address, so a test can tell where bytes
    /// were read. Addresses in `no_hook` hold a function a detour cannot copy.
    struct Fake {
        no_hook: Vec<u32>,
    }

    impl Code for Fake {
        fn bytes(&self, rva: u32, how: Bytes) -> Result<Vec<u8>, String> {
            if how == Bytes::Hook && self.no_hook.contains(&rva) {
                return Err("it starts with a branch".to_owned());
            }
            let mut bytes = vec![0x56, 0x57];
            bytes.extend(rva.to_le_bytes());
            Ok(bytes)
        }
    }

    /// The values the finder found on a build like Edge 157: the window, the second page view and
    /// a few values of features it cannot finish.
    fn window_values() -> Found {
        let mut found = Found::default();
        let mut next = 0x0100_0000u64;
        for field in FIELDS {
            let wanted = matches!(field.kind, Kind::Address | Kind::Value)
                && row_features::feature_of(field.path).is_none()
                && !row_features::is_reflected(field.path)
                && field.path != "tabs.tab_count"
                && field.path != "tabs.tab_collection"
                && field.path != "tabs.tab_contents"
                && field.path != "navigation.open_url_params"
                && field.path != "navigation.open_url_params_drop"
                && field.path != "app_window.focus_behavior";
            if wanted {
                let value = if field.kind == Kind::Value {
                    0x58
                } else {
                    next
                };
                found.values.insert(field.path.to_owned(), value);
                next += 0x100;
            }
        }
        for path in [
            "navigation.get_controller",
            "navigation.load_url",
            "navigation.add_tab_at",
        ] {
            found.values.insert(path.to_owned(), next);
            next += 0x100;
        }
        found.values.insert("tabs.get_group".into(), 0x0200_0000);
        found.values.insert("layout.on_paint".into(), 0x0200_0100);
        found.values.insert("frame.client_view_slot".into(), 0x73);
        found
            .values
            .insert("frame.client_view_bounds".into(), 0x0300_0000);
        found
    }

    fn edge() -> Identity {
        Identity {
            browser: "Microsoft Edge".into(),
            module: "msedge.dll".into(),
            version: [157, 0, 4341, 60],
        }
    }

    #[test]
    fn nfr6_every_field_with_a_feature_names_one_the_row_can_turn_off() {
        for field in FIELDS {
            if let Kind::Unread(_, feature) = field.kind {
                assert!(
                    row_features::ROW_FEATURES
                        .iter()
                        .any(|each| each.name == feature),
                    "{}",
                    field.path
                );
            }
            // A detour's bytes that cannot be read turn their feature off; only the new tab
            // command's are left to the browser instead.
            if let Kind::BytesOf(_, Bytes::Hook) = field.kind {
                assert!(
                    row_features::feature_of(field.path).is_some(),
                    "{}",
                    field.path
                );
            }
        }
        // Every value a feature switch clears is a field of the row.
        for feature in row_features::ROW_FEATURES {
            for path in feature.paths.iter().filter(|path| !path.ends_with('.')) {
                assert!(FIELDS.iter().any(|field| field.path == *path), "{path}");
            }
        }
        // Every reflected value is left out.
        for path in row_features::REFLECTED
            .iter()
            .filter(|path| !path.starts_with("frame."))
        {
            let field = FIELDS.iter().find(|field| field.path == *path).unwrap();
            assert_eq!(field.kind, Kind::Reflected, "{path}");
        }
    }

    #[test]
    fn nfr6_a_row_is_made_from_the_window_values_with_the_rest_switched_off() {
        let found = window_values();
        let made = assemble(&edge(), &found, &Fake { no_hook: vec![] }).unwrap();
        let build = &made.row["build"];
        assert_eq!(build["browser"], "Microsoft Edge");
        assert_eq!(build["module"], "msedge.dll");
        assert_eq!(build["version"], json!([157, 0, 4341, 60]));
        assert_eq!(made.row["frame"]["version"], "157.0.4341.60");
        assert_eq!(made.row["frame"]["client_view_slot"], 0x73);
        assert!(made.row["frame"].get("frame_view_vtable").is_none());
        // Each feature whose values were not all found is off, and named with why.
        for feature in [
            "window feature",
            "tab moves",
            "page focus",
            "split view",
            "sidebar",
            "frame colour",
            "developer colours",
            "tab groups",
            "address suggestions",
            "address bar functions",
            "security chip",
            "page tools",
            "bubble anchor",
            "screen origin",
        ] {
            assert!(made.off.contains_key(feature), "{feature}");
        }
        let names: Vec<&str> = made.row["switched_off"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|entry| entry["feature"].as_str())
            .collect();
        assert_eq!(names.len(), made.off.len());
        // A feature turned off holds none of its values.
        assert!(build["split"]["supported"] == false);
        assert_eq!(build["split"]["add_to_new_split"], ABSENT);
        assert_eq!(build["split"]["signatures"], json!([]));
        assert!(build["side_panel"]["supported"] == false);
        assert!(build["layout"]["provider_verified"] == false);
        assert_eq!(build["layout"]["on_paint"], ABSENT);
        assert_eq!(build["layout"]["on_paint_prologue"], "");
        // The corner wedges' class table serves only their paint, so a build that gave none, as
        // one without the class, still has its row.
        assert!(!found.values.contains_key("layout.corner_vtable"));
        assert_eq!(build["layout"]["corner_vtable"], ABSENT);
        assert!(build["tabs"]["groups"] == false);
        assert_eq!(build["tabs"]["get_group"], ABSENT);
        assert!(build["omnibox"].is_null());
        assert!(build["suggest"].is_null());
        assert!(build["page_info"].is_null());
        assert!(build["page_tools"].is_null());
        assert!(build["bubble_anchor"].is_null());
        assert!(build["screen_origin"].is_null());
        let part = &build["app_window"];
        assert!(part["feature_impl"].is_null());
        assert_eq!(part["browser_type"], "0x0");
        assert!(part["detach"].is_null() && part["insert"].is_null());
        assert!(part["request_focus"].is_null());
        assert_eq!(part["detach_prologue"], "");
        // The second page view keeps every value, with bytes read at its own address.
        let new = found.values["app_window.operator_new"];
        assert_eq!(part["operator_new"], address(new));
        let mut expected = vec![0x56, 0x57];
        expected.extend((new as u32).to_le_bytes());
        assert_eq!(part["operator_new_prologue"], hex_bytes(&expected));
        // Values the runtime finds itself, or does without here, are left out.
        for (section, key) in [
            ("tabs", "tab_count"),
            ("tabs", "get_tab_model"),
            ("tabs", "browser_in_view"),
            ("navigation", "open_url_params"),
            ("navigation", "active_web_contents"),
            ("toolbar", "widget_for_window"),
            ("app_window", "focus_behavior"),
        ] {
            assert!(build[section].get(key).is_none(), "{section}.{key}");
        }
        assert_eq!(build["app_window"]["focus_behavior_prologue"], "");
        // Where a view keeps its bounds is read from the build, and the row keeps it.
        assert_eq!(build["layout"]["view_bounds_offset"], "0x58");
        // A value only another value's absence would read holds zero.
        assert_eq!(build["tabs"]["tab_collection"], "0x0");
        // Tab control checks the functions it calls, and none of the tab groups.
        let signed: Vec<&str> = build["tabs"]["signatures"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|pair| pair[0].as_str())
            .collect();
        let tab_at = address(found.values["tabs.tab_at"]);
        assert!(signed.contains(&tab_at.as_str().unwrap()));
        assert!(!signed.contains(&"0x2000000"));
        // A function Rivet detours changes once hooked, so it is never one tab control checks.
        let new_tab = address(found.values["tabs.new_tab"]);
        assert!(!signed.contains(&new_tab.as_str().unwrap()));
        // The new tab command is hooked with bytes read where the finder found it.
        assert!(!build["tabs"]["new_tab_prologue"]
            .as_str()
            .unwrap()
            .is_empty());
        assert!(made.notes.is_empty());
    }

    #[test]
    fn nfr6_a_row_without_a_window_value_is_not_made() {
        let mut found = window_values();
        found.values.remove("tabs.close_tab");
        found.values.remove("app_window.add_child");
        let error = assemble(&edge(), &found, &Fake { no_hook: vec![] }).unwrap_err();
        assert!(error.contains("tabs.close_tab: not found"), "{error}");
        assert!(error.contains("app_window.add_child: not found"), "{error}");
        // Without where a view keeps its bounds, a page would be placed by a guessed offset.
        let mut found = window_values();
        found.values.remove("layout.view_bounds_offset");
        let error = assemble(&edge(), &found, &Fake { no_hook: vec![] }).unwrap_err();
        assert!(
            error.contains("layout.view_bounds_offset: not found"),
            "{error}"
        );
        let mut found = window_values();
        found.values.remove("frame.client_view_bounds");
        let error = assemble(&edge(), &found, &Fake { no_hook: vec![] }).unwrap_err();
        assert!(error.contains("frame.client_view_bounds"), "{error}");
        // Without its own ways to open, a row needs `OpenURLParams`.
        let mut found = window_values();
        found.values.remove("navigation.add_tab_at");
        let error = assemble(&edge(), &found, &Fake { no_hook: vec![] }).unwrap_err();
        assert!(error.contains("navigation.open_url_params"), "{error}");
    }

    #[test]
    fn nfr6_a_found_feature_stays_on_and_a_detour_it_cannot_copy_turns_it_off() {
        let mut found = window_values();
        found
            .values
            .insert("app_window.feature_impl".into(), 0x0400_0000);
        found.values.insert("app_window.browser_type".into(), 0x10);
        found.values.insert("app_window.detach".into(), 0x0400_0100);
        found.values.insert("app_window.insert".into(), 0x0400_0200);
        found
            .values
            .insert("app_window.request_focus".into(), 0x0400_0300);
        let made = assemble(&edge(), &found, &Fake { no_hook: vec![] }).unwrap();
        let part = &made.row["build"]["app_window"];
        for feature in ["window feature", "tab moves", "page focus"] {
            assert!(!made.off.contains_key(feature), "{feature}");
        }
        assert_eq!(part["feature_impl"], "0x4000000");
        assert_eq!(part["browser_type"], "0x10");
        assert_eq!(part["detach"], "0x4000100");
        assert!(!part["feature_impl_prologue"].as_str().unwrap().is_empty());
        // The Impl answers, so the outer answer is not needed and not named as off.
        assert!(part["feature_outer"].is_null());
        assert!(!made.off.contains_key("window feature outer"));
        // A window feature whose start a detour cannot copy is off, and the rest stays.
        let made = assemble(
            &edge(),
            &found,
            &Fake {
                no_hook: vec![0x0400_0000],
            },
        )
        .unwrap();
        assert!(made.off["window feature"][0].contains("a detour cannot copy"));
        let part = &made.row["build"]["app_window"];
        assert!(part["feature_impl"].is_null());
        assert_eq!(part["detach"], "0x4000100");
        // A new tab command a detour cannot copy is left to the browser, which a note says.
        let new_tab = found.values["tabs.new_tab"] as u32;
        let made = assemble(
            &edge(),
            &found,
            &Fake {
                no_hook: vec![new_tab],
            },
        )
        .unwrap();
        assert_eq!(made.row["build"]["tabs"]["new_tab_prologue"], "");
        assert_eq!(made.notes.len(), 1);
    }

    #[test]
    fn fr12_suggestions_from_the_browser_autocomplete_leave_the_older_part_off_unnamed() {
        let mut found = window_values();
        let mut next = 0x0500_0000u64;
        for field in FIELDS
            .iter()
            .filter(|field| field.path.starts_with("suggest."))
        {
            let value = match field.kind {
                Kind::Function(_) => {
                    next += 0x100;
                    next
                }
                _ => 0x2,
            };
            found.values.insert(field.path.to_owned(), value);
        }
        let made = assemble(&edge(), &found, &Fake { no_hook: vec![] }).unwrap();
        assert!(!made.off.contains_key("address suggestions"));
        // The older part needs constructors no description reads, and it is not needed here.
        assert!(!made.off.contains_key("address bar functions"));
        let build = &made.row["build"];
        assert!(build["omnibox"].is_null());
        assert_eq!(build["suggest"]["input_page_argument"], "0x2");
        assert_eq!(build["suggest"]["browser_context"][0], "0x5000100");
        assert!(!build["suggest"]["start"][1].as_str().unwrap().is_empty());
        // Without its constructor the part is off and named, and so is the older one.
        found.values.remove("suggest.input_new");
        let made = assemble(&edge(), &found, &Fake { no_hook: vec![] }).unwrap();
        assert!(made.off.contains_key("address suggestions"));
        assert!(made.off.contains_key("address bar functions"));
        assert!(made.row["build"]["suggest"].is_null());
    }

    #[test]
    fn nfr6_a_build_that_keeps_the_impl_inside_answers_through_supports_window_feature() {
        // As on Chrome 158: the first branch of SupportsWindowFeature reads no browser type, and
        // SupportsWindowFeature reads it itself.
        let mut found = window_values();
        found
            .values
            .insert("app_window.feature_impl".into(), 0x0400_0000);
        found
            .values
            .insert("app_window.feature_outer.function".into(), 0x0400_0400);
        found
            .values
            .insert("app_window.feature_outer.browser_type".into(), 0x10);
        let made = assemble(&edge(), &found, &Fake { no_hook: vec![] }).unwrap();
        assert!(made.off["window feature"]
            .iter()
            .any(|why| why.starts_with("app_window.browser_type")));
        assert!(!made.off.contains_key("window feature outer"));
        let part = &made.row["build"]["app_window"];
        assert!(part["feature_impl"].is_null());
        assert_eq!(part["browser_type"], "0x0");
        let outer = &part["feature_outer"];
        assert_eq!(outer["function"], "0x4000400");
        assert_eq!(outer["browser_type"], "0x10");
        let mut expected = vec![0x56, 0x57];
        expected.extend(0x0400_0400u32.to_le_bytes());
        assert_eq!(outer["prologue"], hex_bytes(&expected));
        // Without the browser type, or with a start a detour cannot copy, it is off and named.
        let mut untyped = found.clone();
        untyped
            .values
            .remove("app_window.feature_outer.browser_type");
        let made = assemble(&edge(), &untyped, &Fake { no_hook: vec![] }).unwrap();
        assert!(made.off.contains_key("window feature outer"));
        assert!(made.row["build"]["app_window"]["feature_outer"].is_null());
        let made = assemble(
            &edge(),
            &found,
            &Fake {
                no_hook: vec![0x0400_0400],
            },
        )
        .unwrap();
        assert!(made.off["window feature outer"][0].contains("a detour cannot copy"));
        assert!(made.row["build"]["app_window"]["feature_outer"].is_null());
        // A build whose Impl gives the browser type keeps the Impl, even where the outer one was
        // found too, and its wrapper's start need not be one a detour can copy.
        found.values.insert("app_window.browser_type".into(), 0x10);
        let made = assemble(
            &edge(),
            &found,
            &Fake {
                no_hook: vec![0x0400_0400],
            },
        )
        .unwrap();
        assert!(!made.off.contains_key("window feature"));
        assert!(!made.off.contains_key("window feature outer"));
        let part = &made.row["build"]["app_window"];
        assert_eq!(part["feature_impl"], "0x4000000");
        assert!(part["feature_outer"].is_null());
    }

    #[test]
    fn fr13_a_made_row_without_either_window_feature_function_turns_the_type_for_new_tabs() {
        // As on a build whose `chrome::NewTab` keeps the window feature answer inside it: the finder
        // found neither SupportsWindowFeature nor its Impl.
        let made = assemble(&edge(), &window_values(), &Fake { no_hook: vec![] }).unwrap();
        let part = &made.row["build"]["app_window"];
        assert!(part["feature_impl"].is_null());
        assert!(part["feature_outer"].is_null());
        // Where the controller keeps its type is public source's, so it needs no description, and
        // the new-tab command turns it.
        assert_eq!(part["new_tab_type"], json!({"browser_type": "0x10"}));
        assert!(!made.off.contains_key("new tab window type"));
        let field = FIELDS
            .iter()
            .find(|field| field.path == "app_window.new_tab_type.browser_type")
            .unwrap();
        assert_eq!(field.kind, Kind::Setting(Set::Offset(0x10)));
        // A row whose Impl answers carries it too, and the runtime leaves it unread there.
        let mut found = window_values();
        found
            .values
            .insert("app_window.feature_impl".into(), 0x0400_0000);
        found.values.insert("app_window.browser_type".into(), 0x10);
        let made = assemble(&edge(), &found, &Fake { no_hook: vec![] }).unwrap();
        let part = &made.row["build"]["app_window"];
        assert_eq!(part["feature_impl"], "0x4000000");
        assert_eq!(part["new_tab_type"]["browser_type"], "0x10");
    }

    #[test]
    fn nfr6_an_impl_a_detour_cannot_copy_leaves_the_answer_to_supports_window_feature() {
        // The Impl is a function of its own and gives the browser type, but it starts with a
        // branch. SupportsWindowFeature, which calls it, starts with code a detour can copy.
        let mut found = window_values();
        found
            .values
            .insert("app_window.feature_impl".into(), 0x0400_0000);
        found.values.insert("app_window.browser_type".into(), 0x18);
        found
            .values
            .insert("app_window.feature_outer.function".into(), 0x0400_0400);
        found
            .values
            .insert("app_window.feature_outer.browser_type".into(), 0x18);
        let made = assemble(
            &edge(),
            &found,
            &Fake {
                no_hook: vec![0x0400_0000],
            },
        )
        .unwrap();
        assert!(made.off["window feature"][0].contains("a detour cannot copy"));
        assert!(!made.off.contains_key("window feature outer"));
        let part = &made.row["build"]["app_window"];
        assert!(part["feature_impl"].is_null());
        assert_eq!(part["feature_impl_prologue"], "");
        assert_eq!(part["browser_type"], "0x0");
        let outer = &part["feature_outer"];
        assert_eq!(outer["function"], "0x4000400");
        assert_eq!(outer["browser_type"], "0x18");
        let mut expected = vec![0x56, 0x57];
        expected.extend(0x0400_0400u32.to_le_bytes());
        assert_eq!(outer["prologue"], hex_bytes(&expected));
        // Neither start can be copied: both are off and named.
        let made = assemble(
            &edge(),
            &found,
            &Fake {
                no_hook: vec![0x0400_0000, 0x0400_0400],
            },
        )
        .unwrap();
        assert!(made.off.contains_key("window feature"));
        assert!(made.off["window feature outer"][0].contains("a detour cannot copy"));
        let part = &made.row["build"]["app_window"];
        assert!(part["feature_impl"].is_null());
        assert!(part["feature_outer"].is_null());
        // The Impl's start can be copied: the Impl answers and the outer answer is off unnamed.
        let made = assemble(&edge(), &found, &Fake { no_hook: vec![] }).unwrap();
        assert!(!made.off.contains_key("window feature"));
        assert!(!made.off.contains_key("window feature outer"));
        let part = &made.row["build"]["app_window"];
        assert_eq!(part["feature_impl"], "0x4000000");
        assert_eq!(part["browser_type"], "0x18");
        assert!(part["feature_outer"].is_null());
    }

    #[test]
    fn nfr6_a_start_that_ends_in_a_conditional_jump_is_not_one_a_detour_copies() {
        // `sub rsp, 28h; mov eax, [rcx+18h]; cmp rax, 5; ja +0xc4`: the jump starts 11 bytes in,
        // inside the 12 a detour writes, and the copy could not reach its target.
        let impl_start = [
            0x48, 0x83, 0xEC, 0x28, 0x8B, 0x41, 0x18, 0x48, 0x83, 0xF8, 0x05, 0x0F, 0x87, 0xC4,
            0x00, 0x00, 0x00, 0x4C, 0x8D, 0x0D, 0xD0, 0x68, 0x1F, 0x12,
        ];
        assert!(hook_bytes(Some(&impl_start), 0x1000)
            .unwrap_err()
            .contains("branches"));
        // `push rsi; push rdi; push rbx; sub rsp, 50h; mov esi, edx; mov rdi, rcx`, then the
        // stack cookie load: the first 12 bytes are whole instructions and are copied alone.
        let outer_start = [
            0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x50, 0x89, 0xD6, 0x48, 0x89, 0xCF, 0x48, 0x8B,
            0x05, 0x0D, 0xED, 0x65, 0x13, 0x48, 0x31, 0xE0, 0x48, 0x89, 0x44, 0x24, 0x48,
        ];
        assert_eq!(
            hook_bytes(Some(&outer_start), 0x1000).unwrap(),
            outer_start[..12].to_vec()
        );
    }

    #[test]
    fn nfr6_page_focus_stays_on_with_the_request_focus_slot_alone() {
        // The finder reads the slot of the virtual View::RequestFocus, and no address of it.
        let mut found = window_values();
        found
            .values
            .insert("app_window.request_focus_slot".into(), 0x31);
        let made = assemble(&edge(), &found, &Fake { no_hook: vec![] }).unwrap();
        assert!(!made.off.contains_key("page focus"), "{:?}", made.off);
        let part = &made.row["build"]["app_window"];
        assert_eq!(part["request_focus_slot"], "0x31");
        // The runtime calls through the page view's class table, so the address is left out and
        // nothing is compared.
        assert!(part.get("request_focus").is_none());
        assert_eq!(part["request_focus_prologue"], "");
        // Without the slot, page focus is off as before.
        let made = assemble(&edge(), &window_values(), &Fake { no_hook: vec![] }).unwrap();
        assert!(made.off.contains_key("page focus"));
        assert!(made.row["build"]["app_window"]["request_focus_slot"].is_null());
    }

    #[test]
    fn nfr6_a_detour_copies_whole_instructions_that_hold_no_relative_address() {
        // push rsi; push rdi; push rbx; sub rsp, 20h; mov ebx, r8d; mov esi, edx; mov rdi, rcx
        let plain = crate::chrome_build::hex("5657534883ec204489c389d64889cf90909090").unwrap();
        assert_eq!(hook_bytes(Some(&plain), 0x1000).unwrap(), plain[..12]);
        // The stack cookie load may end the copy: sub rsp, 28h; mov rbx, rcx; mov rax, [cookie].
        let cookie = crate::chrome_build::hex("4883ec284889cb488b05e1f4f3094889").unwrap();
        assert_eq!(hook_bytes(Some(&cookie), 0x1000).unwrap(), cookie[..14]);
        let early = crate::chrome_build::hex("4883ec28488b05e1f4f3094889c8c3").unwrap();
        assert!(hook_bytes(Some(&early), 0x1000).is_err());
        // A call, a jump or a return inside the copy cannot run elsewhere.
        let call = crate::chrome_build::hex("564883ec20e8000000004889c6909090").unwrap();
        assert!(hook_bytes(Some(&call), 0x1000).is_err());
        let ret = crate::chrome_build::hex("4889c8c3cccccccccccccccccccccccc").unwrap();
        assert!(hook_bytes(Some(&ret), 0x1000).is_err());
    }

    #[test]
    fn nfr6_compared_bytes_end_before_an_absolute_address() {
        let plain = crate::chrome_build::hex("4157415641554154565755534883ec68").unwrap();
        assert_eq!(check_bytes(Some(&plain), 0x1000).unwrap(), plain);
        // sub rsp, 28h; mov rax, imm64
        let absolute = crate::chrome_build::hex("4883ec2848b8efcdab8967452301c3cc").unwrap();
        assert_eq!(check_bytes(Some(&absolute), 0x1000).unwrap(), absolute[..4]);
        assert!(check_bytes(None, 0x1000).is_err());
        let show = crate::chrome_build::hex("4889c8c70100000000c3cccccccc").unwrap();
        assert_eq!(whole_bytes(Some(&show), 0x1000).unwrap(), show[..10]);
    }

    #[test]
    fn nfr6_a_version_and_a_browser_are_read_from_the_command() {
        assert_eq!(parse_version("157.0.4341.60"), Some([157, 0, 4341, 60]));
        assert_eq!(parse_version("157.0.4341"), None);
        assert_eq!(parse_version("157.0.x.60"), None);
        assert_eq!(browser_of("msedge.dll"), Some("Microsoft Edge"));
        assert_eq!(browser_of("chrome.dll"), Some("Google Chrome"));
        assert_eq!(browser_of("other.dll"), None);
    }
}
