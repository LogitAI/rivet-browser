//! The browser menu: the ⋮ button left of the caption buttons and the menu it opens.
//!
//! An app window has no toolbar of the browser, so Rivet's top row carries the way to the
//! browser's history, downloads, bookmarks, extensions, printing, find, zoom, DevTools and
//! settings. Every entry runs the browser's own command id, as its keyboard shortcut or its own
//! menu does, so the browser decides what opens. An entry whose id is not confirmed for the build
//! is drawn off and does nothing, because a wrong id runs another command.
//!
//! This module holds the entries, their layout and what the menu does with the window's input.
//! `crate::browser_menu_window` places it on a window, feeds it the window's messages and draws it
//! through the appbar.

use crate::browser::{MenuCommand, MenuCommands};
use crate::os::{WindowCommands, WindowId};

/// An entry of the menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Item {
    History,
    Downloads,
    Bookmarks,
    Extensions,
    Print,
    Find,
    Zoom,
    DevTools,
    Settings,
}

/// A line of the menu: an entry, or the rule between two groups.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Line {
    Item(Item),
    Rule,
}

/// The menu from top to bottom, as the shell study lists it.
pub(crate) const LINES: [Line; 12] = [
    Line::Item(Item::History),
    Line::Item(Item::Downloads),
    Line::Item(Item::Bookmarks),
    Line::Item(Item::Extensions),
    Line::Rule,
    Line::Item(Item::Print),
    Line::Item(Item::Find),
    Line::Item(Item::Zoom),
    Line::Rule,
    Line::Item(Item::DevTools),
    Line::Rule,
    Line::Item(Item::Settings),
];

impl Item {
    /// The entry's Segoe Fluent glyph.
    pub(crate) fn glyph(self) -> char {
        match self {
            Item::History => '\u{E81C}',
            Item::Downloads => '\u{E896}',
            Item::Bookmarks => '\u{E728}',
            Item::Extensions => '\u{EA86}',
            Item::Print => '\u{E749}',
            Item::Find => '\u{E721}',
            Item::Zoom => '\u{E8A3}',
            Item::DevTools => '\u{E943}',
            Item::Settings => '\u{E713}',
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Item::History => "History",
            Item::Downloads => "Downloads",
            Item::Bookmarks => "Bookmarks",
            Item::Extensions => "Extensions",
            Item::Print => "Print",
            Item::Find => "Find on page",
            Item::Zoom => "Zoom",
            Item::DevTools => "Developer tools",
            Item::Settings => "Browser settings",
        }
    }

    /// The browser's own key for the entry, shown at the row's right end. The zoom row shows its
    /// two buttons there instead.
    pub(crate) fn shortcut(self) -> &'static str {
        match self {
            Item::History => "Ctrl H",
            Item::Downloads => "Ctrl J",
            Item::Bookmarks => "Ctrl Shift O",
            Item::Print => "Ctrl P",
            Item::Find => "Ctrl F",
            Item::DevTools => "Ctrl Shift I",
            Item::Extensions | Item::Zoom | Item::Settings => "",
        }
    }

    /// The browser commands the entry runs: one, or the zoom row's out and in.
    pub(crate) fn commands(self) -> &'static [MenuCommand] {
        match self {
            Item::History => &[MenuCommand::History],
            Item::Downloads => &[MenuCommand::Downloads],
            Item::Bookmarks => &[MenuCommand::Bookmarks],
            Item::Extensions => &[MenuCommand::Extensions],
            Item::Print => &[MenuCommand::Print],
            Item::Find => &[MenuCommand::Find],
            Item::Zoom => &[MenuCommand::ZoomOut, MenuCommand::ZoomIn],
            Item::DevTools => &[MenuCommand::DevTools],
            Item::Settings => &[MenuCommand::Settings],
        }
    }
}

/// The Segoe Fluent glyph of a zoom button.
pub(crate) fn zoom_glyph(command: MenuCommand) -> char {
    if command == MenuCommand::ZoomOut {
        '\u{E738}'
    } else {
        '\u{E710}'
    }
}

/// The study's `.icon`: a 28 DIP button. Its glyph is E712 turned a quarter.
pub(crate) const BUTTON: f32 = 28.0;
/// The study's `.caption { margin-left: 4px }` between the button and the caption buttons.
const CAPTION_MARGIN: f32 = 4.0;
/// The room the button takes from the row before the caption buttons' margin.
pub(crate) const ROOM: f32 = BUTTON;
/// The study's `.browser-menu-pop`: at least 232 DIPs wide with 6 DIPs of padding, 12 DIP
/// corners, rows 32 tall with 10 DIPs of padding and 8 DIP corners, and rules of one DIP with 5
/// above and below.
pub(crate) const WIDTH: f32 = 232.0;
pub(crate) const PAD: f32 = 6.0;
pub(crate) const ROW: f32 = 32.0;
pub(crate) const RULE: f32 = 11.0;
pub(crate) const RADIUS: f32 = 12.0;
pub(crate) const ITEM_RADIUS: f32 = 8.0;
pub(crate) const ITEM_PAD: f32 = 10.0;
/// The glyph's 16 DIP column and the 10 DIP gap after it.
pub(crate) const GLYPH: f32 = 16.0;
pub(crate) const GLYPH_GAP: f32 = 10.0;
/// The menu opens 6 DIPs under the button, its right edge on the button's, and stays 8 DIPs from
/// the window's sides.
const BELOW: f32 = 6.0;
const EDGE: f32 = 8.0;
/// The zoom row's buttons: 28 by 24 DIPs, 2 apart, 4 from the row's right end.
const ZOOM_WIDTH: f32 = 28.0;
const ZOOM_HEIGHT: f32 = 24.0;
const ZOOM_GAP: f32 = 2.0;
const ZOOM_INSET: f32 = 4.0;

/// The button's left edge in a row whose caption buttons start at `caption_left`.
pub(crate) fn button_left(caption_left: f32) -> f32 {
    caption_left - CAPTION_MARGIN - BUTTON
}

/// The lines of the menu as (line, top, height), with the tops from the menu's top edge.
pub(crate) fn lines() -> Vec<(Line, f32, f32)> {
    let mut top = PAD;
    LINES
        .iter()
        .map(|line| {
            let height = match line {
                Line::Item(_) => ROW,
                Line::Rule => RULE,
            };
            let laid = (*line, top, height);
            top += height;
            laid
        })
        .collect()
}

/// The menu's height in DIPs.
pub(crate) fn height() -> f32 {
    lines()
        .last()
        .map_or(2.0 * PAD, |(_, top, height)| top + height + PAD)
}

/// The menu as left, top, width and height in window DIPs, under `button` (left, top, width,
/// height) of a window `client_width` DIPs wide.
pub(crate) fn place(button: [f32; 4], client_width: f32) -> [f32; 4] {
    let right_most = (client_width - EDGE - WIDTH).max(EDGE);
    let left = (button[0] + button[2] - WIDTH).min(right_most).max(EDGE);
    [left, button[1] + button[3] + BELOW, WIDTH, height()]
}

/// The zoom row's buttons as (command, [left, top, width, height]) from the row's left edge at the
/// menu's left and the row's top.
pub(crate) fn zoom_boxes() -> [(MenuCommand, [f32; 4]); 2] {
    let top = (ROW - ZOOM_HEIGHT) / 2.0;
    let plus = WIDTH - PAD - ZOOM_INSET - ZOOM_WIDTH;
    let minus = plus - ZOOM_GAP - ZOOM_WIDTH;
    [
        (MenuCommand::ZoomOut, [minus, top, ZOOM_WIDTH, ZOOM_HEIGHT]),
        (MenuCommand::ZoomIn, [plus, top, ZOOM_WIDTH, ZOOM_HEIGHT]),
    ]
}

/// Whether `x`, `y` lies in `area` (left, top, width, height).
pub(crate) fn in_box(area: [f32; 4], x: f32, y: f32) -> bool {
    x >= area[0] && x < area[0] + area[2] && y >= area[1] && y < area[1] + area[3]
}

/// What a point of the open menu is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Hit {
    Item(Item),
    Zoom(MenuCommand),
    /// Inside the menu but on nothing that acts: its padding, a rule or the zoom row's label.
    Card,
    Outside,
}

/// What lies at `x`, `y` DIPs from the menu's top left corner.
pub(crate) fn hit_in(x: f32, y: f32) -> Hit {
    if x < 0.0 || x >= WIDTH || y < 0.0 || y >= height() {
        return Hit::Outside;
    }
    if x < PAD || x >= WIDTH - PAD {
        return Hit::Card;
    }
    let Some((line, top, _)) = lines()
        .into_iter()
        .find(|(_, top, height)| y >= *top && y < top + height)
    else {
        return Hit::Card;
    };
    match line {
        Line::Rule => Hit::Card,
        Line::Item(Item::Zoom) => zoom_boxes()
            .into_iter()
            .find(|(_, area)| in_box(*area, x, y - top))
            .map_or(Hit::Card, |(command, _)| Hit::Zoom(command)),
        Line::Item(item) => Hit::Item(item),
    }
}

/// The browser command a hit runs, if any.
pub(crate) fn command_of(hit: Hit) -> Option<MenuCommand> {
    match hit {
        Hit::Item(Item::Zoom) | Hit::Card | Hit::Outside => None,
        Hit::Item(item) => item.commands().first().copied(),
        Hit::Zoom(command) => Some(command),
    }
}

/// Whether choosing a hit closes the menu. Every entry does, apart from the zoom buttons, which
/// can be pressed again while the page changes size behind the menu, as in the browser's own
/// menu.
pub(crate) fn closes_after(hit: Hit) -> bool {
    !matches!(hit, Hit::Zoom(_))
}

/// The menu's commands that have no confirmed id in the loaded build. Their entries are drawn off.
pub(crate) fn off_commands(browser: &impl MenuCommands) -> Vec<MenuCommand> {
    LINES
        .iter()
        .filter_map(|line| match line {
            Line::Item(item) => Some(item.commands()),
            Line::Rule => None,
        })
        .flatten()
        .copied()
        .filter(|command| browser.menu_command_id(*command).is_none())
        .collect()
}

/// Whether an entry is drawn off: none of its commands has a confirmed id.
pub(crate) fn item_off(item: Item, off: &[MenuCommand]) -> bool {
    item.commands().iter().all(|command| off.contains(command))
}

/// Runs a menu command on `window` with the build's own id. Returns whether the build has one.
pub(crate) fn run(
    os: &impl WindowCommands,
    browser: &impl MenuCommands,
    window: WindowId,
    command: MenuCommand,
) -> bool {
    let Some(id) = browser.menu_command_id(command) else {
        return false;
    };
    // Posted, so the browser runs it after Rivet's own handling of the click has ended, as it
    // runs the command of its own key.
    os.post_command(window, id);
    true
}

/// What the window tells the menu. `on_button` says whether the pointer is on the button and
/// `hit` what it is on of the menu, were the menu open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Event {
    Move {
        on_button: bool,
        hit: Hit,
    },
    /// The pointer left the window.
    Leave,
    /// The primary button goes down.
    Press {
        on_button: bool,
        hit: Hit,
    },
    /// The primary button comes up.
    Release {
        on_button: bool,
        hit: Hit,
    },
    /// Another button goes down.
    OtherPress {
        hit: Hit,
    },
    /// Any other pointer message: another button coming up, or the wheel.
    OtherPointer,
    /// A key goes down, up or types.
    Key {
        escape: bool,
    },
    /// Another window took the pointer, or the window was deactivated.
    Lost,
}

/// What the window does after the menu took an event.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Outcome {
    /// The message is the menu's: the rest of the window does not see it.
    pub taken: bool,
    /// What the menu shows changed.
    pub redraw: bool,
    /// The menu opened: it takes the pointer and the keyboard.
    pub opened: bool,
    /// The menu closed: it gives them back.
    pub closed: bool,
    /// The browser command to run once the menu has given the window back.
    pub run: Option<MenuCommand>,
}

/// The button and the menu of one window.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Menu {
    pub open: bool,
    /// The pointer is on the button.
    pub on_button: bool,
    /// What the pointer is on of the open menu.
    pub hover: Option<Hit>,
    /// A press began on the button while the menu was closed.
    button_press: bool,
    /// What a press began on in the open menu.
    press: Option<Hit>,
    /// The press that closed the menu from outside it, whose release belongs to nobody.
    swallow_release: bool,
}

impl Menu {
    /// Takes one event. The window's own controls see every event the outcome does not take.
    pub(crate) fn handle(&mut self, event: Event, browser: &impl MenuCommands) -> Outcome {
        if self.open {
            self.handle_open(event, browser)
        } else {
            self.handle_closed(event)
        }
    }

    /// The button while the menu is closed. Only a click on the button is taken.
    fn handle_closed(&mut self, event: Event) -> Outcome {
        let mut out = Outcome::default();
        match event {
            Event::Move { on_button, .. } => {
                out.redraw = std::mem::replace(&mut self.on_button, on_button) != on_button;
            }
            Event::Leave => out.redraw = std::mem::replace(&mut self.on_button, false),
            Event::Press { on_button, .. } => {
                self.swallow_release = false;
                self.button_press = on_button;
                out.taken = on_button;
            }
            Event::Release { on_button, .. } => {
                let pressed = std::mem::take(&mut self.button_press);
                let swallow = std::mem::take(&mut self.swallow_release);
                if pressed && on_button {
                    self.open = true;
                    self.hover = None;
                    self.press = None;
                    out.opened = true;
                    out.redraw = true;
                }
                out.taken = pressed || swallow;
            }
            Event::OtherPress { .. } | Event::OtherPointer | Event::Key { .. } | Event::Lost => {}
        }
        out
    }

    /// The open menu takes every pointer and key event of the window.
    fn handle_open(&mut self, event: Event, browser: &impl MenuCommands) -> Outcome {
        let mut out = Outcome {
            taken: true,
            ..Outcome::default()
        };
        match event {
            Event::Move { on_button, hit } => {
                let before = (self.hover, self.on_button);
                self.hover = Some(hit);
                self.on_button = on_button;
                out.redraw = before != (self.hover, self.on_button);
            }
            Event::Leave | Event::OtherPointer => {}
            Event::Press { hit, .. } => {
                if hit == Hit::Outside {
                    // A press outside closes the menu, the button's own as well, and does
                    // nothing else.
                    self.swallow_release = true;
                    self.close(&mut out);
                } else {
                    self.press = Some(hit);
                }
            }
            Event::Release { hit, .. } => {
                let chosen = self.press.take() == Some(hit);
                let command = command_of(hit)
                    .filter(|command| chosen && browser.menu_command_id(*command).is_some());
                if let Some(command) = command {
                    if closes_after(hit) {
                        self.close(&mut out);
                    }
                    out.run = Some(command);
                }
            }
            Event::OtherPress { hit } => {
                if hit == Hit::Outside {
                    self.close(&mut out);
                }
            }
            Event::Key { escape } => {
                if escape {
                    self.close(&mut out);
                }
            }
            Event::Lost => {
                self.close(&mut out);
                out.taken = false;
            }
        }
        out
    }

    fn close(&mut self, out: &mut Outcome) {
        self.open = false;
        self.hover = None;
        self.press = None;
        out.closed = true;
        out.redraw = true;
    }
}

/// What the appbar draws of the button, in window pixels.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ButtonView {
    /// Left, top, width and height.
    pub area: [f32; 4],
    /// The row is the dark one of a page in developer mode.
    pub dark: bool,
    /// The row belongs to a page of a split that is not focused, which is drawn faded.
    pub faded: bool,
    /// The pointer is on the button, or its menu is open.
    pub lit: bool,
}

/// What the appbar draws of the open menu.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct MenuView {
    /// Left, top, width and height in window pixels.
    pub area: [f32; 4],
    pub hover: Option<Hit>,
    /// The commands without a confirmed id in this build.
    pub off: Vec<MenuCommand>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct View {
    pub button: ButtonView,
    pub menu: Option<MenuView>,
}

/// Where the button and the menu of a window go, in window DIPs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Placement {
    /// The button as left, top, width and height.
    pub button: [f32; 4],
    pub client_width: f32,
    /// Pixels per DIP.
    pub scale: f32,
    pub dark: bool,
    pub faded: bool,
}

impl Menu {
    /// What to draw of the button and the menu at `placement`, with the commands the build has no
    /// id for.
    pub(crate) fn view(&self, placement: Placement, off: Vec<MenuCommand>) -> View {
        let pixels = |area: [f32; 4]| area.map(|value| value * placement.scale);
        View {
            button: ButtonView {
                area: pixels(placement.button),
                dark: placement.dark,
                faded: placement.faded,
                lit: self.on_button || self.open,
            },
            menu: self.open.then(|| MenuView {
                area: pixels(place(placement.button, placement.client_width)),
                hover: self.hover,
                off,
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    /// A build that confirms every menu id but print's, with ids of its own.
    struct TestBrowser;

    impl MenuCommands for TestBrowser {
        fn menu_command_id(&self, command: MenuCommand) -> Option<usize> {
            match command {
                MenuCommand::Print => None,
                MenuCommand::History => Some(101),
                MenuCommand::ZoomIn => Some(108),
                MenuCommand::Settings => Some(110),
                _ => Some(199),
            }
        }
    }

    /// A build whose milestone header was not read.
    struct UnreadBrowser;

    impl MenuCommands for UnreadBrowser {
        fn menu_command_id(&self, _command: MenuCommand) -> Option<usize> {
            None
        }
    }

    /// An operating system layer that records what it is asked to send and post.
    #[derive(Default)]
    struct TestOs {
        sent: RefCell<Vec<(WindowId, usize)>>,
        posted: RefCell<Vec<(WindowId, usize)>>,
    }

    impl WindowCommands for TestOs {
        fn send_command(&self, window: WindowId, id: usize) {
            self.sent.borrow_mut().push((window, id));
        }

        fn post_command(&self, window: WindowId, id: usize) {
            self.posted.borrow_mut().push((window, id));
        }
    }

    fn row_centre(item: Item) -> (f32, f32) {
        let (_, top, height) = lines()
            .into_iter()
            .find(|line| line.0 == Line::Item(item))
            .unwrap();
        (WIDTH / 3.0, top + height / 2.0)
    }

    /// A menu opened by a click on its button.
    fn opened() -> Menu {
        let mut menu = Menu::default();
        let (on_button, hit) = (true, Hit::Outside);
        menu.handle(Event::Press { on_button, hit }, &TestBrowser);
        menu.handle(Event::Release { on_button, hit }, &TestBrowser);
        assert!(menu.open);
        menu
    }

    /// Presses and releases the primary button on `hit` of an open menu.
    fn click(menu: &mut Menu, hit: Hit, browser: &impl MenuCommands) -> Outcome {
        let on_button = false;
        let down = menu.handle(Event::Press { on_button, hit }, browser);
        assert!(down.taken);
        let up = menu.handle(Event::Release { on_button, hit }, browser);
        Outcome {
            redraw: down.redraw || up.redraw,
            closed: down.closed || up.closed,
            ..up
        }
    }

    #[test]
    fn fr12_browser_menu_lists_the_items_of_the_mockup() {
        let shown: Vec<(char, &str, &str)> = LINES
            .iter()
            .filter_map(|line| match line {
                Line::Item(item) => Some((item.glyph(), item.label(), item.shortcut())),
                Line::Rule => None,
            })
            .collect();
        assert_eq!(
            shown,
            [
                ('\u{E81C}', "History", "Ctrl H"),
                ('\u{E896}', "Downloads", "Ctrl J"),
                ('\u{E728}', "Bookmarks", "Ctrl Shift O"),
                ('\u{EA86}', "Extensions", ""),
                ('\u{E749}', "Print", "Ctrl P"),
                ('\u{E721}', "Find on page", "Ctrl F"),
                ('\u{E8A3}', "Zoom", ""),
                ('\u{E943}', "Developer tools", "Ctrl Shift I"),
                ('\u{E713}', "Browser settings", ""),
            ]
        );
        // Rules after extensions, after zoom and before the settings, as the study's `hr`s.
        let rules: Vec<usize> = LINES
            .iter()
            .enumerate()
            .filter(|(_, line)| **line == Line::Rule)
            .map(|(index, _)| index)
            .collect();
        assert_eq!(rules, [4, 8, 10]);
        // Nine 32 DIP rows, three 11 DIP rules and 6 DIPs of padding above and below.
        assert_eq!(height(), 9.0 * ROW + 3.0 * RULE + 2.0 * PAD);
    }

    #[test]
    fn fr12_browser_menu_opens_under_its_button_on_the_window() {
        // The button sits 4 DIPs left of the caption buttons.
        assert_eq!(button_left(1000.0), 1000.0 - 4.0 - 28.0);
        // The menu's right edge is the button's, 6 DIPs under it.
        let button = [800.0, 16.0, BUTTON, BUTTON];
        assert_eq!(
            place(button, 1200.0),
            [828.0 - WIDTH, 50.0, WIDTH, height()]
        );
        // A narrow window keeps the menu 8 DIPs from its left edge.
        assert_eq!(place([100.0, 16.0, BUTTON, BUTTON], 300.0)[0], 8.0);
        // The view is in window pixels, and shows the menu only while it is open.
        let placement = Placement {
            button,
            client_width: 1200.0,
            scale: 1.5,
            dark: false,
            faded: false,
        };
        let closed = Menu::default().view(placement, Vec::new());
        assert_eq!(closed.button.area, [1200.0, 24.0, 42.0, 42.0]);
        assert!(closed.menu.is_none() && !closed.button.lit);
        let open = opened().view(placement, Vec::new());
        assert!(open.button.lit);
        assert_eq!(
            open.menu.map(|menu| menu.area),
            Some(place(button, 1200.0).map(|value| value * 1.5))
        );
    }

    #[test]
    fn fr12_browser_menu_hit_finds_every_entry() {
        for line in LINES {
            let Line::Item(item) = line else { continue };
            let (x, y) = row_centre(item);
            let expected = if item == Item::Zoom {
                Hit::Card
            } else {
                Hit::Item(item)
            };
            assert_eq!(hit_in(x, y), expected, "{item:?}");
        }
        for (command, [x, y, w, h]) in zoom_boxes() {
            let (_, centre) = row_centre(Item::Zoom);
            let top = centre - ROW / 2.0;
            assert_eq!(hit_in(x + w / 2.0, top + y + h / 2.0), Hit::Zoom(command));
        }
        // The padding and the rules act on nothing, and the menu ends at its edges.
        assert_eq!(hit_in(2.0, 40.0), Hit::Card);
        assert_eq!(hit_in(WIDTH / 2.0, 2.0), Hit::Card);
        let (_, rule, _) = lines()[4];
        assert_eq!(hit_in(WIDTH / 2.0, rule + 5.0), Hit::Card);
        assert_eq!(hit_in(-1.0, 40.0), Hit::Outside);
        assert_eq!(hit_in(WIDTH / 2.0, height()), Hit::Outside);
    }

    #[test]
    fn fr12_browser_menu_opens_from_its_button() {
        let mut menu = Menu::default();
        // The pointer over the button lights it, and the window's controls still see the move.
        let over = menu.handle(
            Event::Move {
                on_button: true,
                hit: Hit::Outside,
            },
            &TestBrowser,
        );
        assert!(over.redraw && !over.taken);
        // A press elsewhere is the window's, and a press that leaves the button opens nothing.
        let elsewhere = Event::Press {
            on_button: false,
            hit: Hit::Outside,
        };
        assert!(!menu.handle(elsewhere, &TestBrowser).taken);
        let down = Event::Press {
            on_button: true,
            hit: Hit::Outside,
        };
        assert!(menu.handle(down, &TestBrowser).taken);
        let away = Event::Release {
            on_button: false,
            hit: Hit::Outside,
        };
        assert!(!menu.handle(away, &TestBrowser).opened);
        assert!(!menu.open);
        // A click on the button opens it.
        assert!(menu.handle(down, &TestBrowser).taken);
        let up = menu.handle(
            Event::Release {
                on_button: true,
                hit: Hit::Outside,
            },
            &TestBrowser,
        );
        assert!(up.taken && up.opened && menu.open);
    }

    #[test]
    fn fr12_browser_menu_closes_on_escape_an_outside_press_or_a_lost_pointer() {
        let mut menu = opened();
        // Other keys are kept from the page while the menu is open.
        let key = menu.handle(Event::Key { escape: false }, &TestBrowser);
        assert!(key.taken && !key.closed && menu.open);
        let escape = menu.handle(Event::Key { escape: true }, &TestBrowser);
        assert!(escape.taken && escape.closed && !menu.open);

        let mut menu = opened();
        let outside = menu.handle(
            Event::Press {
                on_button: false,
                hit: Hit::Outside,
            },
            &TestBrowser,
        );
        assert!(outside.taken && outside.closed && outside.run.is_none());
        // The release of that press belongs to nobody, and opens nothing.
        let release = menu.handle(
            Event::Release {
                on_button: true,
                hit: Hit::Outside,
            },
            &TestBrowser,
        );
        assert!(release.taken && !release.opened && !menu.open);

        let mut menu = opened();
        let right = menu.handle(Event::OtherPress { hit: Hit::Outside }, &TestBrowser);
        assert!(right.closed);

        let mut menu = opened();
        let lost = menu.handle(Event::Lost, &TestBrowser);
        assert!(lost.closed && !lost.taken && !menu.open);
    }

    #[test]
    fn fr12_browser_menu_items_without_a_confirmed_id_are_disabled() {
        let off = off_commands(&TestBrowser);
        assert_eq!(off, [MenuCommand::Print]);
        assert!(item_off(Item::Print, &off));
        assert!(!item_off(Item::History, &off));
        // Choosing an entry that is off neither runs anything nor closes the menu.
        let mut menu = opened();
        let print = click(&mut menu, Hit::Item(Item::Print), &TestBrowser);
        assert!(print.run.is_none() && !print.closed && menu.open);
        // A build whose header was not read has every entry off, and runs nothing.
        let off = off_commands(&UnreadBrowser);
        for line in LINES {
            if let Line::Item(item) = line {
                assert!(item_off(item, &off), "{item:?}");
            }
        }
        let history = click(&mut menu, Hit::Item(Item::History), &UnreadBrowser);
        assert!(history.run.is_none() && menu.open);
        let os = TestOs::default();
        let window = WindowId::from_raw(7);
        assert!(!run(&os, &UnreadBrowser, window, MenuCommand::History));
        assert!(!run(&os, &TestBrowser, window, MenuCommand::Print));
        assert!(os.posted.borrow().is_empty() && os.sent.borrow().is_empty());
    }

    #[test]
    fn fr12_browser_menu_runs_the_command_id_of_the_build() {
        // Choosing an entry closes the menu and runs its command.
        let mut menu = opened();
        let chosen = click(&mut menu, Hit::Item(Item::History), &TestBrowser);
        assert!(chosen.closed && !menu.open);
        assert_eq!(chosen.run, Some(MenuCommand::History));
        // A zoom button runs its command and leaves the menu open for the next press.
        let mut menu = opened();
        let zoom = click(&mut menu, Hit::Zoom(MenuCommand::ZoomIn), &TestBrowser);
        assert!(!zoom.closed && menu.open);
        assert_eq!(zoom.run, Some(MenuCommand::ZoomIn));
        // A press that ends on another entry, the zoom row's label or the padding runs nothing.
        menu.handle(
            Event::Press {
                on_button: false,
                hit: Hit::Item(Item::History),
            },
            &TestBrowser,
        );
        let moved = menu.handle(
            Event::Release {
                on_button: false,
                hit: Hit::Item(Item::Downloads),
            },
            &TestBrowser,
        );
        assert!(moved.run.is_none() && menu.open);
        for hit in [Hit::Item(Item::Zoom), Hit::Card] {
            assert!(click(&mut menu, hit, &TestBrowser).run.is_none(), "{hit:?}");
        }
        // The command goes to the window with the build's own id, posted after the click.
        let os = TestOs::default();
        let window = WindowId::from_raw(7);
        for (command, id) in [
            (MenuCommand::History, 101),
            (MenuCommand::ZoomIn, 108),
            (MenuCommand::Settings, 110),
        ] {
            assert!(run(&os, &TestBrowser, window, command));
            assert_eq!(os.posted.borrow().last(), Some(&(window, id)));
        }
        assert!(os.sent.borrow().is_empty());
        // Every entry runs its own command.
        assert_eq!(
            command_of(Hit::Item(Item::DevTools)),
            Some(MenuCommand::DevTools)
        );
        assert_eq!(
            command_of(Hit::Item(Item::Extensions)),
            Some(MenuCommand::Extensions)
        );
    }
}
