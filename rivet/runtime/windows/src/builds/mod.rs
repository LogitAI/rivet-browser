//! The supported-build table: every address, vtable, slot, member offset, instruction prologue and
//! enum value the runtime reads from one exact browser module.
//!
//! One row describes one browser build. The runtime picks the row whose module is loaded and
//! whose file version resource matches, and touches nothing when no row matches. Chrome and Edge
//! share Chromium's source, but each build is compiled on its own, so every row is filled from
//! that build's own public symbols and checked against its own instruction bytes.

#![allow(clippy::unreadable_literal)]

use std::sync::OnceLock;

use crate::row_data::row_struct;

mod brave;
mod chrome;
mod edge;
mod omnibox_rows;
pub mod page_tool_rows;
mod samsung;
mod whale;

pub use brave::{BRAVE, BRAVE_157_55, BRAVE_63};
pub use chrome::{CHROME, CHROME_150, CHROME_156_74, CHROME_156_80, CHROME_157_38};
pub use edge::EDGE;
pub use samsung::SAMSUNG;
pub use whale::{WHALE, WHALE_ADD_TAB_AT};

/// An address the build does not have. Every check against it fails, so the feature that needs it
/// stays off.
pub(crate) const ABSENT: usize = 0x7FFF_0000;

row_struct! {
/// One browser build.
pub struct Build {
    pub browser: &'static str,
    /// The module that holds the browser UI.
    pub module: &'static str,
    pub version: [u16; 4],
    pub toolbar: Toolbar,
    pub navigation: Navigation,
    pub tabs: Tabs,
    pub split: Split,
    pub side_panel: SidePanel,
    pub layout: Layout,
    /// Chromium's tab model and page view functions an app window needs, for the builds whose
    /// addresses were found and checked.
    pub app_window: Option<AppWindow>,
    /// Chromium's address bar functions, for the builds whose addresses were found.
    pub omnibox: Option<Omnibox>,
    /// The autocomplete the browser keeps for the profile, for typed text and suggestions, when
    /// the row carries it in a part of its own.
    pub suggest: Option<Suggest>,
    /// The page's security level and its page info bubble, for the security chip, when the row
    /// carries them apart from the address bar's functions.
    pub page_info: Option<PageInfo>,
    /// Chromium's DevTools and link-under-the-pointer functions, when the row carries them. A
    /// built-in row keeps them in `page_tool_rows` instead.
    pub page_tools: Option<page_tool_rows::PageTools>,
    /// `BubbleDialogDelegate::GetAnchorRect` and its first bytes, when the row carries them. A
    /// built-in row keeps it in the bubble anchor's own list instead.
    pub bubble_anchor: Option<(usize, &'static [u8])>,
    /// `views::View::ConvertPointToScreen(const View*, gfx::Point*)` and its first bytes, when the
    /// row carries them: where Chromium itself puts a view in screen DIPs. Without it, bubbles are
    /// placed from the window's monitor.
    pub screen_origin: Option<(usize, &'static [u8])>,
}
}

row_struct! {
/// Chromium's functions and member offsets behind the address bar Rivet draws in an app window:
/// what typed text opens, the browser's suggestions, the page's security level and its page info
/// bubble. Every function is Chromium's, so every browser has the same address bar.
pub struct Omnibox {
    /// `Profile::FromBrowserContext` and `content::WebContentsImpl::GetBrowserContext`.
    pub profile_from_context: usize,
    pub browser_context: usize,
    /// `AutocompleteClassifierFactory::GetForProfile` and `AutocompleteClassifier::Classify`.
    pub classifier_for_profile: usize,
    pub classify: usize,
    /// `AutocompleteMatch::AutocompleteMatch()` and its destructor, its size and where it keeps
    /// `destination_url`.
    pub match_new: usize,
    pub match_drop: usize,
    pub match_size: usize,
    pub match_destination: usize,
    /// `chrome_security_state::GetVisibleSecurityState`, `security_state::GetSecurityLevel`, the
    /// state's destructor and `operator delete`.
    pub visible_security_state: usize,
    pub security_level: usize,
    pub security_state_drop: usize,
    pub delete: usize,
    /// `ShowPageInfoDialog(contents, closed callback, anchor, highlighted setting)`.
    pub show_page_info: usize,
    /// `ChromeAutocompleteProviderClient(Profile*)`, `ChromeAutocompleteSchemeClassifier(Profile*)`,
    /// `AutocompleteClassifier::DefaultOmniboxProviders`, `AutocompleteController(client, config)`
    /// and where it keeps `published_result_`, `AutocompleteInput(text, page, classifier, https,
    /// port, fake https)` and its destructor with its flags, `AutocompleteController::Start` and
    /// `operator new`. A match keeps `contents` and `description` as `std::u16string`.
    pub provider_client_new: usize,
    pub provider_client_size: usize,
    pub scheme_classifier_new: usize,
    pub scheme_classifier_size: usize,
    pub default_providers: usize,
    pub controller_new: usize,
    pub controller_size: usize,
    pub controller_published_result: usize,
    pub input_new: usize,
    pub input_drop: usize,
    pub input_prevent_inline: usize,
    pub input_omit_asynchronous: usize,
    pub start: usize,
    pub allocate: usize,
    pub match_contents: usize,
    pub match_description: usize,
    /// The first bytes of every function above, compared with the loaded module before any call.
    pub signatures: &'static [(usize, &'static [u8])],
}
}

row_struct! {
/// What Rivet's address bar asks of the autocomplete the browser keeps for the profile: its
/// `AutocompleteClassifier`, the `AutocompleteController` and scheme classifier that classifier
/// owns, the query Rivet builds as `AutocompleteClassifier::Classify` builds its own, and the
/// matches of the controller's published result. Each first-bytes check is made against the
/// loaded module before any call.
#[derive(Debug, Clone, Copy)]
pub struct Suggest {
    /// `WebContents::GetBrowserContext`. A `Profile` is its own `BrowserContext`.
    pub browser_context: page_tool_rows::Function,
    /// `AutocompleteClassifierFactory::GetForProfile`, and where the classifier keeps its
    /// controller and its scheme classifier.
    pub classifier_for_profile: page_tool_rows::Function,
    pub classifier_controller: usize,
    pub classifier_scheme: usize,
    /// The `AutocompleteInput` constructor `Classify` calls, which argument it takes the page
    /// classification in, counting `this` as 0, its destructor and where it keeps
    /// `prevent_inline_autocomplete_` and `omit_asynchronous_matches_`. A constructor that takes
    /// the page classification third takes a cursor position before it.
    pub input_new: page_tool_rows::Function,
    pub input_page_argument: usize,
    pub input_drop: page_tool_rows::Function,
    pub input_prevent_inline: usize,
    pub input_omit_asynchronous: usize,
    /// `AutocompleteController::Start` and where the controller keeps `published_result_`.
    pub start: page_tool_rows::Function,
    pub controller_published_result: usize,
    /// The size of an `AutocompleteMatch`, and where it keeps `destination_url`, `contents` and
    /// `description`.
    pub match_size: usize,
    pub match_destination: usize,
    pub match_contents: usize,
    pub match_description: usize,
}
}

row_struct! {
/// What the security chip of Rivet's address bar calls in Chromium: the level the browser's own
/// address bar shows for a page, and the page info bubble its own chip opens. Each first-bytes
/// check is made against the loaded module before any call.
#[derive(Debug, Clone, Copy)]
pub struct PageInfo {
    /// `chrome_security_state::GetSecurityLevel(WebContents*)`, which builds the page's visible
    /// security state, reads its `security_state::SecurityLevel` and frees the state.
    pub security_level: page_tool_rows::Function,
    /// `ShowPageInfoDialog(contents, closing callback, anchor, highlighted setting)`.
    pub show_dialog: page_tool_rows::Function,
}
}

row_struct! {
/// `WindowFeatureController::SupportsWindowFeature(this, feature)` of a build that keeps
/// `SupportsWindowFeatureImpl` inside it, and where the controller keeps its browser type.
pub struct FeatureOuter {
    pub function: usize,
    /// Exactly the bytes the detour copies.
    pub prologue: &'static [u8],
    pub browser_type: usize,
}
}

row_struct! {
/// Where `WindowFeatureController` keeps its browser type, for a build whose `chrome::NewTab` keeps
/// the controller's answer inside it, so neither `SupportsWindowFeature` nor its Impl can answer.
/// The window's controller is then found among its live objects, and reads as a normal window's for
/// the whole new-tab command.
pub struct NewTabType {
    pub browser_type: usize,
}
}

row_struct! {
/// What a Rivet app window calls in Chromium: the window feature answer that keeps new tabs in the
/// app window's own tab strip model, the tab moves into it, and the second `views::WebView` that
/// shows a split or sidebar page. Every function is Chromium's. An address the build does not
/// have is `None`, and the part that needs it stays off. Each prologue is compared with the loaded
/// module before anything is called or patched.
pub struct AppWindow {
    /// The window feature function: `WindowFeatureController::SupportsWindowFeatureImpl(this,
    /// feature, check)`, or `Browser::SupportsWindowFeatureImpl` on builds that keep it there.
    /// Its prologue is exactly the bytes the detour copies.
    pub feature_impl: Option<usize>,
    pub feature_impl_prologue: &'static [u8],
    /// Where the object the feature function is called on keeps its browser type.
    pub browser_type: usize,
    /// `WindowFeatureController::SupportsWindowFeature(this, feature)`, for a build that keeps the
    /// Impl inside it and so has no Impl to answer. `None` where the Impl answers.
    pub feature_outer: Option<FeatureOuter>,
    /// Where the window's controller keeps its browser type, for a build without either function
    /// above. `None` where one of them answers.
    pub new_tab_type: Option<NewTabType>,
    /// `TabStripModel::DetachTabAtForInsertion(this, out, index, reason)` and
    /// `TabStripModel::InsertDetachedTabAt(this, index, tab, flags, group)`.
    pub detach: Option<usize>,
    pub detach_prologue: &'static [u8],
    pub insert: Option<usize>,
    pub insert_prologue: &'static [u8],
    /// `operator new(size)`, `views::WebView::WebView(this, context)` and the object's size.
    pub operator_new: usize,
    pub operator_new_prologue: &'static [u8],
    pub web_view_ctor: usize,
    pub web_view_ctor_prologue: &'static [u8],
    pub web_view_size: usize,
    /// `WebContentsImpl::GetBrowserContext(page)`, or, where the build inlines it, the offset in the
    /// web contents where the browser context is kept.
    pub browser_context: Option<usize>,
    pub browser_context_prologue: &'static [u8],
    pub browser_context_offset: Option<usize>,
    /// `views::View::AddChildViewAtImpl(this, view, index)`.
    pub add_child: usize,
    pub add_child_prologue: &'static [u8],
    /// `views::WebView::SetWebContents(this, contents)`.
    pub set_contents: usize,
    pub set_contents_prologue: &'static [u8],
    /// `views::View::SetBoundsRect(this, &rect)`. A build without it gets bounds written directly.
    pub set_bounds: Option<usize>,
    pub set_bounds_prologue: &'static [u8],
    /// `views::View::SetFocusBehavior(this, behavior)`.
    pub focus_behavior: Option<usize>,
    pub focus_behavior_prologue: &'static [u8],
    /// `views::View::RequestFocus(this)`, by address or by its vtable slot.
    pub request_focus: Option<usize>,
    pub request_focus_prologue: &'static [u8],
    pub request_focus_slot: Option<usize>,
    /// The vtable slot of the view's deleting destructor.
    pub destructor_slot: usize,
    /// The vtable slot of `views::View::OnBoundsChanged`, which lets the second view follow the
    /// bounds the browser gives the window's page view. Without it the pages are not laid out side
    /// by side.
    pub bounds_changed_slot: Option<usize>,
    /// The build's `WindowFeature` values for the title bar, the tab strip and the toolbar, when they
    /// are not Chromium's 1, 2 and 3.
    pub window_features: Option<(u32, u32, u32)>,
}
}

row_struct! {
/// Values for `chrome_toolbar.rs`.
pub struct Toolbar {
    /// `views::View::GetWidget`'s entry in every view's vtable, only to confirm the widget the root
    /// of a view's tree names. `None` when the row does not have it: the widget is then found
    /// through the view tree alone.
    pub get_widget_slot: Option<usize>,
    /// What this build needs to show a page in developer mode.
    pub dev: DevMode,
    /// `ui::ColorProvider::GetColor(this, id)`. A provider makes a colour the first time it is asked
    /// for it, so one that was never asked for is asked for before its value is replaced.
    pub get_color: usize,
    /// `views::DesktopWindowTreeHostWin::GetContentWindowForHWND` and
    /// `views::Widget::GetWidgetForNativeWindow`. The widget is also found in the window's own
    /// views, so a row may leave the second out; where it has one, the two must agree.
    pub content_window_for_hwnd: usize,
    pub widget_for_window: Option<usize>,
    /// Features this build leaves alone: "toolbar" (the whole top row), "address", "icon" and "updateicon".
    pub skip: &'static str,
    /// The toolbar view's own `Layout`, when the browser lays the toolbar out outside the window's
    /// layout pass. `ABSENT` when not needed.
    pub toolbar_layout: usize,
}
}

row_struct! {
/// Values for `chrome_navigation.rs`.
pub struct Navigation {
    /// Whether this build has been checked for this feature. When it is false the feature is left alone.
    pub supported: bool,
    /// `views::DesktopWindowTreeHostWin::GetContentWindowForHWND`.
    pub content_window_for_hwnd: usize,
    /// `BrowserView::GetBrowserViewForNativeWindow`.
    pub browser_view_for_window: usize,
    /// `BrowserView::GetActiveWebContents`. The runtime also learns the active page from the
    /// window's live objects, so a row may leave it out (`None`).
    pub active_web_contents: Option<usize>,
    /// `GURL::GURL(std::string_view)`, `GURL::GURL()` and `GURL::~GURL`.
    pub gurl_from_text: usize,
    /// Whether that constructor reads UTF-16 text, which is what the one Samsung's build has takes.
    pub gurl_wide: bool,
    pub gurl_empty: usize,
    pub gurl_drop: usize,
    /// `content::OpenURLParams::OpenURLParams(url, referrer, disposition, transition, renderer)`
    /// and its destructor. The runtime opens addresses through the three functions below where
    /// the row has them, so such a row may leave these out (`None`).
    pub open_url_params: Option<usize>,
    pub open_url_params_drop: Option<usize>,
    /// `content::WebContentsImpl::OpenURL`. A page whose class table holds it in its slot is a
    /// `WebContentsImpl`, which is how the runtime confirms a page before it asks for its controller.
    pub open_url: usize,
    /// `WebContents::GetController` and `NavigationController::LoadURL`, which open an address in
    /// the current tab, and `chrome::AddAndReturnTabAt`, which opens one in a new tab. The first
    /// two are called only once the live page's and controller's class tables hold them in their
    /// slots. A row from before them leaves them out (`None`) and opens addresses through
    /// `OpenURLParams`.
    pub get_controller: Option<usize>,
    pub load_url: Option<usize>,
    pub add_tab_at: Option<usize>,
    /// The first instructions of the functions the navigation calls need.
    pub signatures: &'static [(usize, &'static [u8])],
}
}

row_struct! {
/// Values for `chrome_tabs.rs`.
pub struct Tabs {
    /// Whether this build has been checked for this feature. When it is false the feature is left alone.
    pub supported: bool,
    pub content_window_for_hwnd: usize,
    pub browser_view_for_window: usize,
    /// `BrowserView::GetActiveWebContents`, where the browser view keeps its `Browser`,
    /// `Browser::GetTabStripModel` and `TabStripModel::count`. The runtime learns the first three
    /// from the window's live objects, and counts the tabs with `GetWebContentsAt` where the build
    /// has it, so a row may leave them out (`None`). Where a row has them, they must agree with
    /// what was learned.
    pub active_web_contents: Option<usize>,
    pub browser_in_view: Option<usize>,
    /// Whether the tab groups of this build are read.
    pub groups: bool,
    pub get_tab_model: Option<usize>,
    pub tab_count: Option<usize>,
    pub tab_at: usize,
    /// For a build that has no `GetWebContentsAt` of its own: `tab_object(collection, index)` answers
    /// the tab object, the collection sits `tab_collection` bytes into the model and the tab keeps
    /// its web contents `tab_contents` bytes in. A build that records `tab_at` leaves these unused.
    pub tab_object: usize,
    pub tab_collection: usize,
    pub tab_contents: usize,
    pub activate_tab: usize,
    pub close_tab: usize,
    pub title: usize,
    pub new_tab: usize,
    /// The first instructions of `chrome::NewTab`, which every new-tab command of the browser
    /// ends in. When this is not empty, a new tab in a Rivet window opens the Rivet start page.
    pub new_tab_prologue: &'static [u8],
    /// Set when `chrome::NewTab` of this build takes the address to open as a third argument, which is
    /// empty when the command asks for the browser's own new tab page. The value is how far past the
    /// browser object the first argument points, since that build passes its window interface.
    pub new_tab_address: Option<usize>,
    /// Whether `chrome::NewTab` takes an address as its third argument, which only an empty one sends
    /// to the new tab page. A build whose command has two arguments leaves the third unread.
    pub new_tab_takes_address: bool,
    /// How long after `chrome::NewTab` returns the start page is opened, for a build that loads its
    /// own new tab page after the command and would replace an address opened at once. Zero opens it
    /// in the command itself.
    pub new_tab_delay_ms: u32,
    /// Whether a new tab of a Rivet window opens its first page through `WebContents::OpenURL`
    /// with a new foreground tab, in place of the browser's new-tab command. Set for a build whose
    /// own new tab page crashes the browser beside Rivet's second page view; the start page loads
    /// first, so that page never loads in a Rivet window.
    pub new_tab_by_open_url: Option<bool>,
    /// `WebContentsImpl::GetLastCommittedURL` and `GetVisibleURL`, which return a `const GURL&`.
    pub last_committed_url: usize,
    pub visible_url: usize,
    pub get_group: usize,
    pub has_group: usize,
    pub lookup_group: usize,
    pub change_group: usize,
    /// `operator new` of the browser and `TabStripModel::AddToNewGroup`, which the group probe uses.
    pub allocate: usize,
    pub add_to_new_group: usize,
    pub allocate_prologue: &'static [u8],
    pub add_to_new_group_prologue: &'static [u8],
    /// The first instructions of the functions the tab calls need.
    pub signatures: &'static [(usize, &'static [u8])],
}
}

row_struct! {
/// Values for `chrome_split.rs`.
pub struct Split {
    /// Whether this build has been checked for this feature. When it is false the feature is left alone.
    pub supported: bool,
    pub add_to_new_split: usize,
    /// Whether `AddToNewSplit` adds the active tab to the split by itself. Then it takes only the other
    /// tab's index and refuses a list that holds the active tab. Newer builds take both indices.
    pub split_adds_active: bool,
    /// How the index vector `AddToNewSplit` takes is laid out: begin, end and capacity as pointers, or
    /// begin, size and capacity. libc++ changed it between Chrome 150 and 156.
    pub split_vector_ends_by_pointer: bool,
    pub remove_split: usize,
    pub get_split_for_tab: usize,
    /// PartitionAlloc's operator new, which frees the index vector the callee takes over.
    pub allocate: usize,
    /// `ContentsContainerView::SetRoundedCorners(this, const RoundedCornersF*)`. It starts with
    /// `movss xmm0, [rdx]; ucomiss xmm0, [rcx + 0x484]; jne changed`, 13 bytes.
    pub set_rounded_corners: usize,
    pub set_rounded_corners_prologue: &'static [u8],
    /// Where the `jne` goes when the corners differ, and the `jp` after it.
    pub set_rounded_corners_changed: usize,
    pub set_rounded_corners_parity: usize,
    /// `ContentsContainerView::UpdateBorderAndOverlay(this, show, a, b)`. Chrome rings the page it
    /// works in with a 1 DIP outline and keeps 4 DIPs of space inside the ring. A Rivet panel has no
    /// ring, so the page takes that space and the panel's depth marks it instead.
    pub update_border: usize,
    pub update_border_prologue: &'static [u8],
    /// `views::View::SetBorder` and `SetVisible` in the view's vtable.
    pub set_border_slot: usize,
    pub set_visible_slot: usize,
    /// The member of the container that holds Chrome's outline view.
    pub outline_member: usize,
    /// `MultiContentsView::CalculateProposedLayout`, a method of the layout delegate that sits
    /// `LAYOUT_DELEGATE_OFFSET` bytes into the view.
    pub calculate_layout: usize,
    pub calculate_layout_prologue: &'static [u8],
    pub layout_delegate_offset: usize,
    /// The insets Chrome keeps around the pages of a split, as top, left, bottom and right.
    pub split_insets_member: usize,
    /// The container vector, its length and the active index of a `MultiContentsView`.
    pub containers_member: usize,
    pub container_count_member: usize,
    pub active_member: usize,
    /// `views::View::SchedulePaint(this)`. The background only paints again when it is told to, so a
    /// change of the pages or of the focused one must tell it.
    pub schedule_paint: usize,
    pub schedule_paint_prologue: &'static [u8],
    /// `MultiContentsView::OnWebContentsFocused(this, web view)`, which changes the focused page.
    pub web_contents_focused: usize,
    pub web_contents_focused_prologue: &'static [u8],
    pub container_layout: usize,
    pub container_delegate_offset: usize,
    /// The member of a contents container that holds its mini toolbar.
    pub mini_toolbar_member: usize,
    /// `views::FlexLayout::CalculateProposedLayout`, which lays out the children of the browser's
    /// top row. It is a method of a layout manager that keeps its host view at `flex_layout_host`.
    pub flex_layout: usize,
    pub flex_layout_host: usize,
    /// The primary vtable of `LocationBarView`, which tells the top row's container among all hosts.
    pub location_bar_vtable: usize,
    /// The first instructions of the functions the split and group calls need.
    pub signatures: &'static [(usize, &'static [u8])],
}
}

row_struct! {
/// Values for `chrome_side_panel.rs`.
pub struct SidePanel {
    /// Whether this build has been checked for this feature. When it is false the feature is left alone.
    pub supported: bool,
    /// `SidePanel`'s own vtable, which its `views::View` base shares as the object's first word.
    pub side_panel_vtable: usize,
    /// Where the browser view keeps its `Browser`, as `tabs.browser_in_view`. A row may leave it
    /// out (`None`), and the Sidebar then reads the field the tab fields learned.
    pub browser_offset: Option<usize>,
    pub features_offset: usize,
    /// Where `BrowserWindowFeatures` keeps its `SidePanelCoordinator`.
    pub features_coordinator: usize,
    /// The vtable of the `views::View` part of `BrowserView`.
    pub browser_view_view_vtable: usize,
    /// `SidePanelCoordinator`'s vtable.
    pub coordinator_vtable: usize,
    /// `SidePanelUIBase::Show(this, SidePanelEntryId, optional<SidePanelOpenTrigger>, bool)`.
    pub show: usize,
    pub show_prologue: &'static [u8],
    /// `SidePanelEntryIdToString(std::string*, SidePanelEntryId)`.
    pub entry_id_to_string: usize,
    pub entry_id_to_string_prologue: &'static [u8],
    /// The id of the entries that extensions register.
    pub extension_entry: u32,
    /// How many entry ids this build defines.
    pub entry_count: u32,
    /// Entries the build registers and cannot show, which the Sidebar leaves out. Opening one of
    /// them stops the browser.
    pub hidden_entries: &'static [u32],
    /// `SidePanelCoordinator::Toggle(this, key*, trigger)`, or the coordinator's own override of it in
    /// the vtable's slot 5, opens an entry or closes it when it is
    /// showing, and `SidePanelUIBase::IsSidePanelEntryShowing(this, key*)` tells which.
    pub toggle: usize,
    pub toggle_prologue: &'static [u8],
    pub entry_showing: usize,
    pub entry_showing_prologue: &'static [u8],
    /// `SidePanelRegistry::From(BrowserWindowInterface*)` returns the window's global registry. It
    /// keeps its entries as a pointer at +0x38 and a count at +0x40, and each entry keeps its
    /// `SidePanelEntryKey` at +0x30.
    pub registry_from: usize,
    pub registry_from_prologue: &'static [u8],
    /// `WebContentsImpl::GetColorProvider`, which hands back the provider of the window's widget.
    pub get_color_provider: usize,
    pub get_color_provider_prologue: &'static [u8],
    /// Where the colour provider source lies in the widget.
    pub source_in_widget: usize,
    /// Where `WebContentsImpl` keeps the colour provider source it asks.
    pub color_source: usize,
    /// `ThemeSource::GenerateColorsCss(out, provider, url, flag, flag)`, which writes the style sheet.
    pub generate_colors_css: usize,
    pub generate_colors_css_prologue: &'static [u8],
    /// The registry keeps its entries as begin and end pointers at +0x38 and +0x40, where newer
    /// builds keep a pointer and a count.
    pub registry_end: Option<bool>,
    /// Where the coordinator keeps the window's registry, for builds without
    /// `SidePanelRegistry::From`. Unset means the registry comes from `registry_from`.
    pub registry_in_coordinator: Option<usize>,
    /// Where the registry keeps its entries' vector. Unset means +0x38.
    pub registry_entries: Option<usize>,
    /// Where the coordinator keeps its browser, which `registry_from` takes. Unset means +8.
    pub coordinator_browser: Option<usize>,
    /// The size of a `SidePanelEntryKey`. Unset means 0x28.
    pub entry_key_size: Option<usize>,
    /// The build's show by id stops the browser for an extension's entry, which then opens with
    /// toggle and its key.
    pub extensions_by_toggle: Option<bool>,
    /// `views::View::GetEventHandlerForPoint`, which the click diagnostic calls.
    pub event_handler_for_point: usize,
}
}

row_struct! {
/// Values for `chrome_layout.rs`.
pub struct Layout {
    /// Experiment, Chrome 156.0.8078.48 only. The frame view paints its title bar with colours from
    /// a colour provider that other windows of the profile share. Rivet wraps the frame view's
    /// `OnPaint` and swaps the frame colours in that provider only while a Rivet window paints.
    ///
    /// `views::View::GetColorProvider` returns the provider. It keeps generated colours in a tree
    /// whose nodes hold the colour id at `+0x20` and the colour at `+0x24`.
    /// Whether the colour provider's tree layout (head at +0x18, id at +0x20, colour at +0x24) and
    /// `toolbar.get_color` were checked on this build. Only then does Rivet read, create or swap
    /// provider colours. A build that is not verified paints the browser's own frame.
    pub provider_verified: bool,
    pub on_paint_slot: usize,
    pub on_paint: usize,
    pub get_color_provider: usize,
    pub draw_color: usize,
    /// The active, inactive and unthemed-inactive frame colour ids. The last one fills the band
    /// behind the top row, which the panel's rounded corners now reveal. An active window with an
    /// unthemed frame may read 0x13D and 0x144, which hold the same blue as the active colour.
    pub frame_ids: &'static [i32],
    /// Experiment, Chrome 156.0.8078.48 only. `CustomFloatingCorner::OnPaint`: the browser view's two
    /// corner views at the page's left edge fill a wedge with the browser's frame colour, which
    /// rounds the page's corners against the frame. In a Rivet window the frame is Rivet's, so the
    /// wedge is painted with Rivet's frame colour instead of Chrome's blue.
    pub corner_vtable: usize,
    pub corner_paint: usize,
    /// `WindowsCaptionButton::PaintButtonContents` in the caption button's vtable, which paints the
    /// native caption buttons with the window's colours.
    pub caption_vtable: usize,
    pub caption_paint_slot: usize,
    pub caption_paint: usize,
    /// Where a view keeps its bounds. The runtime also finds it in the window's own views: it lies
    /// 0x30 after the parent field the view walk finds. `None` when the row leaves it out.
    pub view_bounds_offset: Option<usize>,
    /// The `views::View` vtable of the frame view the browser window uses. The runtime reads it from
    /// the window's live frame view, so a row may leave it out (`None`). Where a row has it, the two
    /// must agree.
    pub frame_vtable: Option<usize>,
    pub on_paint_prologue: &'static [u8],
    pub draw_color_prologue: &'static [u8],
    pub get_color_provider_prologue: &'static [u8],
    pub corner_paint_prologue: &'static [u8],
    /// `BrowserFrameViewWin` holds the `BrowserView`'s `BrowserWindow` subobject here, and the
    /// subobject lies this many bytes after the start of the `BrowserView`. The field is also found
    /// as the one that holds the browser view, and a row value only confirms it.
    pub frame_browser_window_offset: Option<usize>,
    pub browser_window_in_view: usize,
    pub caption_paint_prologue: &'static [u8],
    /// Colour ids `WindowsCaptionButton::PaintButtonContents` reads for its glyphs: active, inactive
    /// and on the toolbar. Ids shift between milestones.
    pub caption_ink_ids: &'static [i32],
}
}

row_struct! {
/// What a build needs to show a page in developer mode.
pub struct DevMode {
    /// Colour ids of this build and the colours the row takes in developer mode, as `0xAARRGGBB`.
    /// An id that `colours` does not hold is asked of the provider first, like the ones that it does.
    /// A build with no colours has no developer bar. The bar's browser commands are Chromium's
    /// public command ids, which come from `browsers::chromium::commands`, not from the row.
    pub colours: &'static [(i32, u32)],
}
}

const UNCHECKED_DEV: DevMode = DevMode { colours: &[] };

const DEV_GROUND: u32 = 0xFF2A_2C31;
const DEV_RULE: u32 = 0xFF17_181B;
const DEV_ICON: u32 = 0xFFC4_C7CE;
const DEV_ICON_HOT: u32 = 0xFFFF_FFFF;
const DEV_ICON_OFF: u32 = 0xFF70_737B;
const DEV_HOVER: u32 = 0x17FF_FFFF;
const DEV_RIPPLE: u32 = 0x24FF_FFFF;

const UNCHECKED_TOOLBAR: Toolbar = Toolbar {
    get_widget_slot: None,
    dev: UNCHECKED_DEV,
    content_window_for_hwnd: ABSENT,
    widget_for_window: None,
    skip: "",
    toolbar_layout: ABSENT,
    get_color: ABSENT,
};

const UNCHECKED_NAVIGATION: Navigation = Navigation {
    supported: false,
    content_window_for_hwnd: ABSENT,
    browser_view_for_window: ABSENT,
    active_web_contents: None,
    gurl_from_text: ABSENT,
    gurl_wide: false,
    gurl_empty: ABSENT,
    gurl_drop: ABSENT,
    open_url_params: None,
    open_url_params_drop: None,
    open_url: ABSENT,
    get_controller: None,
    load_url: None,
    add_tab_at: None,
    signatures: &[],
};

const UNCHECKED_TABS: Tabs = Tabs {
    supported: false,
    content_window_for_hwnd: ABSENT,
    browser_view_for_window: ABSENT,
    active_web_contents: None,
    get_tab_model: None,
    tab_count: None,
    tab_at: ABSENT,
    tab_object: ABSENT,
    tab_collection: 0,
    tab_contents: 0,
    activate_tab: ABSENT,
    close_tab: ABSENT,
    title: ABSENT,
    new_tab: ABSENT,
    new_tab_prologue: &[],
    new_tab_address: None,
    new_tab_takes_address: false,
    new_tab_delay_ms: 0,
    new_tab_by_open_url: None,
    last_committed_url: ABSENT,
    visible_url: ABSENT,
    get_group: ABSENT,
    has_group: ABSENT,
    lookup_group: ABSENT,
    change_group: ABSENT,
    allocate: ABSENT,
    add_to_new_group: ABSENT,
    allocate_prologue: &[0],
    add_to_new_group_prologue: &[0],
    signatures: &[],
    browser_in_view: None,
    groups: false,
};

const UNCHECKED_SPLIT: Split = Split {
    supported: false,
    add_to_new_split: ABSENT,
    split_adds_active: false,
    split_vector_ends_by_pointer: false,
    remove_split: ABSENT,
    get_split_for_tab: ABSENT,
    allocate: ABSENT,
    set_rounded_corners: ABSENT,
    set_rounded_corners_prologue: &[0],
    set_rounded_corners_changed: ABSENT,
    set_rounded_corners_parity: ABSENT,
    update_border: ABSENT,
    update_border_prologue: &[0],
    set_border_slot: 0,
    set_visible_slot: 0,
    outline_member: 0,
    calculate_layout: ABSENT,
    calculate_layout_prologue: &[0],
    layout_delegate_offset: 0,
    split_insets_member: 0,
    containers_member: 0,
    container_count_member: 0,
    active_member: 0,
    schedule_paint: ABSENT,
    schedule_paint_prologue: &[0],
    web_contents_focused: ABSENT,
    web_contents_focused_prologue: &[0],
    container_layout: ABSENT,
    container_delegate_offset: 0,
    mini_toolbar_member: 0,
    flex_layout: ABSENT,
    flex_layout_host: 0,
    location_bar_vtable: ABSENT,
    signatures: &[],
};

const UNCHECKED_SIDEPANEL: SidePanel = SidePanel {
    supported: false,
    side_panel_vtable: ABSENT,
    browser_offset: None,
    features_offset: 0,
    features_coordinator: 0,
    browser_view_view_vtable: ABSENT,
    coordinator_vtable: ABSENT,
    show: ABSENT,
    show_prologue: &[0],
    entry_id_to_string: ABSENT,
    entry_id_to_string_prologue: &[0],
    extension_entry: 0,
    entry_count: 0,
    hidden_entries: &[],
    toggle: ABSENT,
    toggle_prologue: &[0],
    entry_showing: ABSENT,
    entry_showing_prologue: &[0],
    registry_from: ABSENT,
    registry_from_prologue: &[0],
    get_color_provider: ABSENT,
    get_color_provider_prologue: &[0],
    source_in_widget: 0,
    color_source: 0,
    generate_colors_css: ABSENT,
    generate_colors_css_prologue: &[0],
    registry_end: None,
    registry_in_coordinator: None,
    registry_entries: None,
    coordinator_browser: None,
    entry_key_size: None,
    extensions_by_toggle: None,
    event_handler_for_point: ABSENT,
};

/// A layout section that records no address, so every frame hook stays off.
const UNCHECKED_LAYOUT: Layout = Layout {
    on_paint_slot: 0,
    provider_verified: false,
    on_paint: ABSENT,
    get_color_provider: ABSENT,
    draw_color: ABSENT,
    frame_ids: &[],
    corner_vtable: ABSENT,
    corner_paint: ABSENT,
    caption_vtable: ABSENT,
    caption_paint_slot: 0,
    caption_paint: ABSENT,
    view_bounds_offset: None,
    frame_vtable: None,
    on_paint_prologue: &[0],
    draw_color_prologue: &[0],
    get_color_provider_prologue: &[0],
    corner_paint_prologue: &[0],
    frame_browser_window_offset: None,
    browser_window_in_view: 0,
    caption_paint_prologue: &[0],
    caption_ink_ids: &[],
};

/// Why a row leaves a feature off though it may record some of its addresses. A feature whose
/// addresses are all missing needs no reason of its own.
pub fn unchecked_reason(build: &Build, feature: &str) -> &'static str {
    match (build.browser, feature) {
        ("Microsoft Edge", "sidebar") => "the only panel Edge registers has no page behind it, so the Sidebar has nothing to show on Edge",
        ("Samsung Internet", "split view") => {
            "split view is not checked on Samsung Internet: its split call stops inside the tab collection"
        }
        (_, "split view") => "split view is not checked on this browser build",
        (_, "sidebar") => "the Sidebar is not checked on this browser build",
        (_, "opening addresses") => "opening addresses is not checked on this browser build",
        _ => "tab control is not checked on this browser build",
    }
}

/// The builds Rivet supports, in the order they are tried.
static TABLE: [&Build; 11] = [
    &CHROME_156_74,
    &CHROME_156_80,
    &CHROME_157_38,
    &CHROME,
    &EDGE,
    &CHROME_150,
    &WHALE,
    &BRAVE,
    &BRAVE_63,
    &BRAVE_157_55,
    &SAMSUNG,
];

static CURRENT: OnceLock<Option<&'static Build>> = OnceLock::new();

/// The row for the browser module loaded in this process, if any row matches its version.
pub fn current() -> Option<&'static Build> {
    *CURRENT.get_or_init(crate::chromium::image::recorded_build)
}

/// The row of the verified build. Only code that already holds a recorded image calls this.
/// Chromium's `chrome::AddTabAt` for a build whose `chrome::NewTab` sends an app window's new tab to
/// another window without asking the window feature question, as its address and prologue.
pub fn add_tab_at_for(build: &Build) -> Option<(usize, &'static [u8])> {
    (build.browser == WHALE.browser && build.version == WHALE.version).then_some(WHALE_ADD_TAB_AT)
}

pub fn get() -> &'static Build {
    #[cfg(test)]
    return &CHROME;
    #[cfg(not(test))]
    current().expect("a recorded build is loaded before its table is read")
}

/// The `GetAnchorRect` of a build and its first bytes: the row's own when it carries them, else
/// the built-in list's.
pub fn bubble_anchor_of(build: &Build) -> Option<(usize, &'static [u8])> {
    build.bubble_anchor.or_else(|| {
        crate::features::bubble_anchor::row_for(build.browser, build.version)
            .map(|row| (row.get_anchor_rect, row.prologue))
    })
}

/// The rows that came as data with this binary, which needed no code change to add.
pub const CHECKED_IN: &str = include_str!("../../rows/table.json");

/// How many optional parts a row has: the app window, the suggestions and the security chip.
/// The address bar functions give both the suggestions and the chip, and the suggestions' own part
/// gives the suggestions.
pub(crate) fn parts(build: &Build) -> usize {
    usize::from(build.app_window.is_some())
        + usize::from(build.omnibox.is_some() || build.suggest.is_some())
        + usize::from(build.page_info.is_some() || build.omnibox.is_some())
}

/// The rows in the order they are tried: a signed row first, since it can replace one that shipped.
/// A signed row with fewer parts than the row that shipped for the same build never replaces it,
/// so a table made by an older generator cannot turn features off.
pub fn in_order(signed: Vec<&'static Build>, compiled: &[&'static Build]) -> Vec<&'static Build> {
    signed
        .into_iter()
        .filter(|row| {
            !compiled.iter().any(|known| {
                known.browser == row.browser
                    && known.module == row.module
                    && known.version == row.version
                    && parts(row) < parts(known)
            })
        })
        .chain(compiled.iter().copied())
        .collect()
}

#[derive(Clone)]
struct Loaded {
    builds: Vec<&'static Build>,
    frames: Vec<rivet_platform_windows::chrome_build::ChromeBuild>,
    note: String,
}

/// The verified rows: the signed table's, the checked-in table's and the ones built in.
fn verified_rows() -> Loaded {
    use rivet_platform_windows::{chrome_build, signed_table};
    let (signed, note) = match signed_table::default_store().filter(|_| !cfg!(test)) {
        Some(store) => crate::row_data::signed_rows(&store, signed_table::RELEASE_KEY),
        None => Default::default(),
    };
    let checked_in = signed_table::parse(CHECKED_IN.as_bytes())
        .map(|table| crate::row_data::table_rows(&table))
        .unwrap_or_default();
    let compiled: Vec<_> = checked_in.builds.into_iter().chain(TABLE).collect();
    let mut frames = signed.frames;
    frames.extend(checked_in.frames);
    frames.extend(chrome_build::builds(chrome_build::TABLE));
    Loaded {
        builds: in_order(signed.builds, &compiled),
        frames,
        note,
    }
}

/// The module that holds the UI of the browser this process belongs to, by the program's name.
fn browser_module() -> Option<&'static str> {
    static MODULE: OnceLock<Option<&'static str>> = OnceLock::new();
    *MODULE.get_or_init(|| {
        let program = std::env::current_exe().ok()?;
        rivet_platform_windows::hold::module_of(program.file_name()?.to_str()?)
    })
}

/// The rows of this process. A row made on this computer is told by the loaded browser module,
/// so it joins the verified rows once that module is loaded, and the list stays as it is from
/// then on. Before that only the verified rows are known.
fn loaded() -> &'static Loaded {
    static VERIFIED: OnceLock<Loaded> = OnceLock::new();
    static WITH_LOCAL: OnceLock<Loaded> = OnceLock::new();
    if let Some(rows) = WITH_LOCAL.get() {
        return rows;
    }
    let verified = VERIFIED.get_or_init(verified_rows);
    if cfg!(test) {
        return verified;
    }
    let Some(module) = browser_module() else {
        return verified;
    };
    let Some((version, fingerprint)) = crate::chromium::image::loaded_module(module) else {
        return verified;
    };
    WITH_LOCAL.get_or_init(|| {
        let mut rows = verified.clone();
        let (local, note) = local_row(&rows.builds, module, version, fingerprint);
        // A row made on this computer comes last, so a verified row of the same build wins.
        rows.builds.extend(local.builds);
        rows.frames.extend(local.frames);
        rows.note = format!("{}; {note}", rows.note);
        rows
    })
}

/// The row Rivet made on this computer for the browser module loaded in this process, when no
/// verified row in `verified` names that build. It is read from Rivet's own folder of made rows
/// and from nowhere else.
fn local_row(
    verified: &[&'static Build],
    module: &str,
    version: [u16; 4],
    fingerprint: rivet_platform_windows::local_rows::Fingerprint,
) -> (crate::row_data::TableRows, String) {
    use rivet_platform_windows::local_rows;
    let none = |why: &str| (crate::row_data::TableRows::default(), why.to_owned());
    let known = verified
        .iter()
        .any(|build| build.version == version && build.module.eq_ignore_ascii_case(module));
    if known {
        return none("the build has a verified row");
    }
    let Some(executable) = std::env::current_exe()
        .ok()
        .and_then(|path| Some(path.file_name()?.to_str()?.to_ascii_lowercase()))
    else {
        return none("no local row: this program has no name");
    };
    let Some(store) = local_rows::default_store() else {
        return none("no local row: Rivet's data folder is unknown");
    };
    let loaded = crate::row_data::LoadedModule {
        executable: &executable,
        version,
        fingerprint,
    };
    crate::row_data::local_rows(&store, &loaded, local_rows::MAKER)
}

/// Every supported row, in the order they are tried.
pub fn all() -> &'static [&'static Build] {
    &loaded().builds
}

/// The frame layout entries of every supported row, in the order they are tried.
pub fn frame_rows() -> &'static [rivet_platform_windows::chrome_build::ChromeBuild] {
    &loaded().frames
}

/// What happened to the signed table in this process, and to a row made on this computer.
pub fn table_note() -> &'static str {
    &loaded().note
}

/// The rows built into this binary.
pub fn compiled() -> &'static [&'static Build] {
    &TABLE
}

#[cfg(test)]
mod tests;
