//! Chromium's browser command ids that Rivet runs, per Chromium milestone.
//!
//! A browser window runs these ids from its own `WM_COMMAND`, as its own menu and keys do, so they
//! need no address or member of the build. They are defined in `chrome/app/chrome_command_ids.h`,
//! and each value below was read from that header at the milestone's branch on
//! chromium.googlesource.com (`refs/branch-heads/<branch>/chrome/app/chrome_command_ids.h`). They
//! are public and stable, so they are not values of a build row: the row generator and the
//! runtime both take them from here. A milestone without a read value has no id, and what needs it
//! stays off, because a wrong id runs another command.

/// `IDC_DEV_TOOLS_INSPECT` and `IDC_DEV_TOOLS_CONSOLE` per Chromium milestone, with the branch the
/// header was read at. They are the commands of the Ctrl+Shift+C and Ctrl+Shift+J keys.
pub const DEV_TOOLS: &[(u16, u16, u32, u32)] = &[
    (150, 7871, 40023, 40005),
    (151, 7922, 40023, 40005),
    (152, 7977, 40023, 40005),
    (153, 8010, 40023, 40005),
    (154, 8037, 40023, 40005),
    (155, 8059, 40023, 40005),
    (156, 8078, 40023, 40005),
    (157, 8103, 40023, 40005),
    (158, 8127, 40023, 40005),
    (159, 8154, 40023, 40005),
];

/// `IDC_NEW_TAB` per Chromium milestone, with the branch the header was read at. It is the command
/// of Ctrl+T and of the browser's own new tab button. Milestone 143 is the base of Samsung
/// Internet 30.
pub const NEW_TAB: &[(u16, u16, usize)] = &[
    (143, 7499, 34014),
    (150, 7871, 34014),
    (151, 7922, 34014),
    (152, 7977, 34014),
    (153, 8010, 34014),
    (154, 8037, 34014),
    (155, 8059, 34014),
    (156, 8078, 34014),
    (157, 8103, 34014),
    (158, 8127, 34014),
    (159, 8154, 34014),
];

/// The new tab command id of a Chromium milestone.
pub fn new_tab(milestone: u16) -> Option<usize> {
    NEW_TAB
        .iter()
        .find(|(known, _, _)| *known == milestone)
        .map(|(_, _, id)| *id)
}

/// The paths of a row's values that are these command ids. A row generator never carries them:
/// it writes the value this table gives, or zero for a milestone it does not know.
pub const ROW_PATHS: &[&str] = &["toolbar.dev.inspect", "toolbar.dev.console"];

/// The inspect and console command ids of a Chromium milestone.
pub fn dev_tools(milestone: u16) -> Option<(u32, u32)> {
    DEV_TOOLS
        .iter()
        .find(|(known, _, _, _)| *known == milestone)
        .map(|(_, _, inspect, console)| (*inspect, *console))
}

/// The commands of the browser's own menu that Rivet's browser menu runs, as Chromium names
/// them in `chrome_command_ids.h`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MenuIds {
    /// `IDC_SHOW_HISTORY`, the command of Ctrl+H.
    pub history: usize,
    /// `IDC_SHOW_DOWNLOADS`, the command of Ctrl+J.
    pub downloads: usize,
    /// `IDC_SHOW_BOOKMARK_MANAGER`, the command of Ctrl+Shift+O.
    pub bookmarks: usize,
    /// `IDC_EXTENSIONS_SUBMENU_MANAGE_EXTENSIONS`, the browser menu's own entry for the extensions
    /// page. The browser enables it in every window, where `IDC_MANAGE_EXTENSIONS` follows the
    /// profile's extension policy.
    pub extensions: usize,
    /// `IDC_PRINT`, the command of Ctrl+P.
    pub print: usize,
    /// `IDC_FIND`, the command of Ctrl+F.
    pub find: usize,
    /// `IDC_ZOOM_MINUS` and `IDC_ZOOM_PLUS`, the two buttons of the browser menu's zoom row.
    pub zoom_minus: usize,
    pub zoom_plus: usize,
    /// `IDC_DEV_TOOLS_TOGGLE`, the command of F12, which opens DevTools or closes them.
    pub dev_tools: usize,
    /// `IDC_OPTIONS`, the browser's settings page.
    pub settings: usize,
}

/// The menu ids every read header gives. Each milestone below was read on its own, and a
/// milestone gets this value only after its header was read.
const MENU_IDS: MenuIds = MenuIds {
    history: 40010,
    downloads: 40012,
    bookmarks: 40011,
    extensions: 40268,
    print: 35003,
    find: 37000,
    zoom_minus: 38003,
    zoom_plus: 38001,
    dev_tools: 40237,
    settings: 40015,
};

/// The browser menu's command ids per Chromium milestone, with the branch the header was read at.
/// Milestone 143 is the base of Samsung Internet 30.
pub const BROWSER_MENU: &[(u16, u16, MenuIds)] = &[
    (143, 7499, MENU_IDS),
    (150, 7871, MENU_IDS),
    (151, 7922, MENU_IDS),
    (152, 7977, MENU_IDS),
    (153, 8010, MENU_IDS),
    (154, 8037, MENU_IDS),
    (155, 8059, MENU_IDS),
    (156, 8078, MENU_IDS),
    (157, 8103, MENU_IDS),
    (158, 8127, MENU_IDS),
    (159, 8154, MENU_IDS),
];

/// The browser menu's command ids of a Chromium milestone.
pub fn browser_menu(milestone: u16) -> Option<MenuIds> {
    BROWSER_MENU
        .iter()
        .find(|(known, _, _)| *known == milestone)
        .map(|(_, _, ids)| *ids)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fr11_developer_commands_come_from_chromium_command_ids() {
        for milestone in 150..=159u16 {
            assert_eq!(dev_tools(milestone), Some((40023, 40005)), "{milestone}");
        }
        // An unread milestone never borrows a neighbour's value.
        assert_eq!(dev_tools(149), None);
        assert_eq!(dev_tools(160), None);
        // Each milestone appears once, in branch order.
        assert!(DEV_TOOLS
            .windows(2)
            .all(|pair| pair[0].0 + 1 == pair[1].0 && pair[0].1 < pair[1].1));
    }

    #[test]
    fn nfr6_the_new_tab_command_comes_from_chromium_command_ids() {
        for milestone in (150..=159u16).chain([143]) {
            assert_eq!(new_tab(milestone), Some(34014), "{milestone}");
        }
        // An unread milestone never borrows a neighbour's value.
        for milestone in [142, 144, 149, 160] {
            assert_eq!(new_tab(milestone), None, "{milestone}");
        }
        assert!(NEW_TAB
            .windows(2)
            .all(|pair| pair[0].0 < pair[1].0 && pair[0].1 < pair[1].1));
        // The same branches as the developer commands, which were read from the same headers.
        for (milestone, branch, _) in NEW_TAB {
            if let Some(dev) = DEV_TOOLS.iter().find(|dev| dev.0 == *milestone) {
                assert_eq!(dev.1, *branch, "{milestone}");
            }
        }
    }

    #[test]
    fn fr12_browser_menu_ids_come_from_chromium_command_ids() {
        for milestone in (150..=159u16).chain([143]) {
            let ids = browser_menu(milestone).unwrap_or_else(|| panic!("{milestone}"));
            assert_eq!(
                [
                    ids.history,
                    ids.downloads,
                    ids.bookmarks,
                    ids.extensions,
                    ids.print,
                    ids.find,
                    ids.zoom_minus,
                    ids.zoom_plus,
                    ids.dev_tools,
                    ids.settings,
                ],
                [40010, 40012, 40011, 40268, 35003, 37000, 38003, 38001, 40237, 40015],
                "{milestone}"
            );
        }
        // An unread milestone never borrows a neighbour's value.
        for milestone in [142, 144, 149, 160] {
            assert_eq!(browser_menu(milestone), None, "{milestone}");
        }
        // The same branches as the other tables, which were read from the same headers.
        assert!(BROWSER_MENU
            .windows(2)
            .all(|pair| pair[0].0 < pair[1].0 && pair[0].1 < pair[1].1));
        for (milestone, branch, _) in BROWSER_MENU {
            let tab = NEW_TAB.iter().find(|tab| tab.0 == *milestone);
            assert_eq!(tab.map(|tab| tab.1), Some(*branch), "{milestone}");
        }
    }
}
