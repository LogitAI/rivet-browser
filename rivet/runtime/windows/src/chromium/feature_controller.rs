//! Finds a window's `WindowFeatureController` among the window's live objects, so a new-tab command
//! can read an app window as a normal one on a build whose `chrome::NewTab` keeps the controller's
//! window feature answer inside it, where no function of the controller can be hooked.
//!
//! Each step follows public Chromium source (`150.0.7871.252` and `main`):
//!
//! - `Browser` owns `std::unique_ptr<BrowserWindowFeatures> features_`
//!   (`chrome/browser/ui/browser.h`), and its members follow all of its bases, so they lie past the
//!   pointer a browser view keeps for it.
//! - `BrowserWindowFeatures` owns `app_browser_controller_`, `fullscreen_controller_` and
//!   `window_feature_controller_`, each a `std::unique_ptr`
//!   (`chrome/browser/ui/browser_window/public/browser_window_features.h`). Their order changes
//!   between milestones, so no order is assumed.
//! - `WindowFeatureController` has no virtual function and declares, in this order,
//!   `raw_ref<BrowserWindowFullscreenController> fullscreen_controller_`,
//!   `raw_ptr<web_app::AppBrowserController> app_controller_`, which is null for a window that is no
//!   web app, `BrowserWindowInterface::Type browser_type_` and `bool is_trusted_source_`
//!   (`chrome/browser/ui/window_feature_controller/window_feature_controller.h`). Its constructor is
//!   given the features' own fullscreen and app controllers (`browser_window_features.cc`).
//! - `BrowserWindowFullscreenController` has no virtual function and declares
//!   `raw_ref<BrowserWindowInterface> browser_` first
//!   (`chrome/browser/ui/fullscreen/browser_window_fullscreen_controller.h`). The features make it
//!   with the browser they are given, so its first word is the window's browser.
//! - `WindowFeatureController::SupportsWindowFeatureImpl` switches on `browser_type_`, and both the
//!   new-tab command's question and the navigation's `CanSupportWindowFeature` end there.
//!
//! So the controller is the object the features hold whose first word is a fullscreen controller
//! the features hold too and that holds the window's browser back, whose second word is null or
//! another object the features hold, and that keeps the window's type at the row's offset with a
//! flag of 0 or 1 right after it. Two such objects give nothing. Learning only reads memory.

/// Reads of the browser's memory the search needs.
pub(crate) trait Words {
    /// The word at `address`, or `None` when it cannot be read.
    fn word(&self, address: usize) -> Option<usize>;
}

/// How far into the browser its features field is looked for. The rows Rivet holds put it between
/// 0x98 and 0xd8.
pub(crate) const BROWSER_REACH: usize = 0x400;
/// How far into the features their controller fields are looked for. `BrowserWindowFeatures`
/// holds a few hundred owned features.
pub(crate) const FEATURES_REACH: usize = 0x1000;
/// The browser types `BrowserWindowInterface::Type` names on Windows: normal, popup, app, devtools,
/// app popup and picture in picture.
const TYPES: [i32; 6] = [0, 1, 2, 3, 4, 5];

/// Where a window keeps its controller, as offsets from the pointer its browser view holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ControllerPath {
    pub features_in_browser: usize,
    pub controller_in_features: usize,
}

/// The window a controller is looked for in.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Window<'a> {
    /// The pointer the browser view keeps for the browser.
    pub browser: usize,
    /// The pointers its fullscreen controller may hold back as its browser: the browser and the
    /// browser window interface the new-tab command was given.
    pub backs: &'a [usize],
    /// Where the controller keeps the browser type.
    pub kind_at: usize,
    /// The types the controller may hold.
    pub kinds: &'a [i32],
}

/// Why no controller was found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Why {
    /// No object of the browser's features has the controller's shape for this window.
    NoController,
    /// Two different objects have it.
    TwoControllers([usize; 2]),
}

impl std::fmt::Display for Why {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Why::NoController => write!(
                f,
                "no object of the browser's features holds a fullscreen controller of this window, \
                 then nothing or another feature, then the window's type"
            ),
            Why::TwoControllers([first, second]) => write!(
                f,
                "two objects {first:#x} and {second:#x} both have the controller's shape"
            ),
        }
    }
}

fn is_pointer(word: usize, owner: usize) -> bool {
    word != 0 && word % 8 == 0 && word != owner
}

/// The words of `object` within `reach`, up to where its memory stops.
fn words_of<M: Words>(memory: &M, object: usize, reach: usize) -> Vec<usize> {
    (0..reach)
        .step_by(8)
        .map_while(|field| memory.word(object.wrapping_add(field)))
        .collect()
}

fn byte_at<M: Words>(memory: &M, address: usize) -> Option<u8> {
    let word = memory.word(address & !7)?;
    Some((word >> ((address & 7) * 8)) as u8)
}

fn i32_at<M: Words>(memory: &M, address: usize) -> Option<i32> {
    let mut bytes = [0u8; 4];
    for (index, byte) in bytes.iter_mut().enumerate() {
        *byte = byte_at(memory, address.wrapping_add(index))?;
    }
    Some(i32::from_le_bytes(bytes))
}

/// Whether `controller`, held by features whose words are `features`, has the controller's shape
/// for `window`. The checks that read least come first, since nearly every word fails them.
fn has_shape<M: Words>(memory: &M, features: &[usize], controller: usize, window: &Window) -> bool {
    // The two pointers come first, so the type cannot lie before them.
    if window.kind_at < 0x10 || window.kind_at % 4 != 0 {
        return false;
    }
    let Some(fullscreen) = memory.word(controller) else {
        return false;
    };
    if !is_pointer(fullscreen, controller) {
        return false;
    }
    if !memory
        .word(fullscreen)
        .is_some_and(|browser| window.backs.contains(&browser))
    {
        return false;
    }
    if !features.contains(&fullscreen) {
        return false;
    }
    let Some(app) = memory.word(controller.wrapping_add(8)) else {
        return false;
    };
    if app != 0 && (app == fullscreen || app == controller || !features.contains(&app)) {
        return false;
    }
    let kind_at = controller.wrapping_add(window.kind_at);
    let kind = i32_at(memory, kind_at);
    let flag = byte_at(memory, kind_at.wrapping_add(4));
    kind.is_some_and(|kind| window.kinds.contains(&kind)) && matches!(flag, Some(0 | 1))
}

/// The window's controller and the path to it: the one object of the browser's features that has
/// the controller's shape. Several paths to the same object give the first.
pub(crate) fn find<M: Words>(memory: &M, window: &Window) -> Result<(ControllerPath, usize), Why> {
    let mut found: Option<(ControllerPath, usize)> = None;
    let browser_words = words_of(memory, window.browser, BROWSER_REACH);
    for (index, features) in browser_words.into_iter().enumerate() {
        if !is_pointer(features, window.browser) {
            continue;
        }
        let words = words_of(memory, features, FEATURES_REACH);
        for (slot, controller) in words.iter().enumerate() {
            if !is_pointer(*controller, features) || !has_shape(memory, &words, *controller, window)
            {
                continue;
            }
            match found {
                Some((_, known)) if known != *controller => {
                    return Err(Why::TwoControllers([known, *controller]));
                }
                Some(_) => {}
                None => {
                    found = Some((
                        ControllerPath {
                            features_in_browser: index * 8,
                            controller_in_features: slot * 8,
                        },
                        *controller,
                    ));
                }
            }
        }
    }
    found.ok_or(Why::NoController)
}

/// The controller at a known path of `window`, when it still has the controller's shape.
pub(crate) fn at<M: Words>(memory: &M, path: ControllerPath, window: &Window) -> Option<usize> {
    let features = memory.word(window.browser.wrapping_add(path.features_in_browser))?;
    if !is_pointer(features, window.browser) {
        return None;
    }
    let words = words_of(memory, features, FEATURES_REACH);
    let controller = *words.get(path.controller_in_features / 8)?;
    (is_pointer(controller, features) && has_shape(memory, &words, controller, window))
        .then_some(controller)
}

/// Whether every other window, given as its browser and the pointers its fullscreen controller may
/// hold back, gives through the same path a controller of its own with any browser type. A path
/// that only one window's objects happened to fit is refused, so the object found is the class's
/// member and not a chance match. `Err` names the browser that did not fit.
pub(crate) fn others_agree<M: Words>(
    memory: &M,
    path: ControllerPath,
    kind_at: usize,
    others: &[(usize, [usize; 2])],
) -> Result<(), usize> {
    for (browser, backs) in others {
        let window = Window {
            browser: *browser,
            backs,
            kind_at,
            kinds: &TYPES,
        };
        if at(memory, path, &window).is_none() {
            return Err(*browser);
        }
    }
    Ok(())
}

/// The browser's memory, read only where it can be read.
pub(crate) struct Live;

impl Words for Live {
    fn word(&self, address: usize) -> Option<usize> {
        crate::chromium::memory::read_word(address)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    /// Browser memory as plain words in blocks of 0x10000 bytes: every address inside a block that
    /// has a word reads, zero where nothing is set.
    #[derive(Default)]
    struct Memory {
        words: HashMap<usize, usize>,
    }

    impl Memory {
        fn set(&mut self, address: usize, value: usize) {
            self.words.insert(address, value);
        }
    }

    impl Words for Memory {
        fn word(&self, address: usize) -> Option<usize> {
            let block = address & !0xFFFF;
            self.words
                .keys()
                .any(|known| (known & !0xFFFF) == block)
                .then(|| self.words.get(&address).copied().unwrap_or(0))
        }
    }

    const BROWSER: usize = 0x10_0000;
    const INTERFACE: usize = BROWSER + 0x68;
    const FEATURES: usize = 0x20_0000;
    const FULLSCREEN: usize = 0x30_0000;
    const CONTROLLER: usize = 0x40_0000;
    const APP_TYPE: i32 = 2;

    /// A window as Chromium 150 lays it out: the browser holds its features at 0x98, and the
    /// features hold the fullscreen controller and the window feature controller side by side.
    fn window() -> Memory {
        let mut memory = Memory::default();
        memory.set(BROWSER, 0x1_4000_0000);
        memory.set(BROWSER + 0x98, FEATURES);
        memory.set(FEATURES + 0x40, FULLSCREEN);
        memory.set(FEATURES + 0x48, CONTROLLER);
        memory.set(FULLSCREEN, INTERFACE);
        memory.set(CONTROLLER, FULLSCREEN);
        // No app controller, the app type, and a window that is not from a trusted source.
        memory.set(CONTROLLER + 0x10, APP_TYPE as usize);
        memory
    }

    fn app_window(backs: &[usize]) -> Window<'_> {
        Window {
            browser: BROWSER,
            backs,
            kind_at: 0x10,
            kinds: &[APP_TYPE],
        }
    }

    #[test]
    fn fr13_the_new_tab_command_finds_the_app_window_s_feature_controller_by_its_public_shape() {
        let memory = window();
        let backs = [BROWSER, INTERFACE];
        let path = ControllerPath {
            features_in_browser: 0x98,
            controller_in_features: 0x48,
        };
        assert_eq!(find(&memory, &app_window(&backs)), Ok((path, CONTROLLER)));
        assert_eq!(at(&memory, path, &app_window(&backs)), Some(CONTROLLER));
        // A web app's controller also holds its app controller, which the features own too.
        let mut memory = window();
        memory.set(FEATURES + 0x38, 0x50_0000);
        memory.set(CONTROLLER + 8, 0x50_0000);
        memory.set(CONTROLLER + 0x10, (1usize << 32) | APP_TYPE as usize);
        assert_eq!(find(&memory, &app_window(&backs)), Ok((path, CONTROLLER)));
    }

    #[test]
    fn fr13_no_object_but_the_window_s_own_controller_is_taken() {
        let backs = [BROWSER, INTERFACE];
        // A controller of a normal window is not an app window's.
        let mut memory = window();
        memory.set(CONTROLLER + 0x10, 0);
        assert_eq!(find(&memory, &app_window(&backs)), Err(Why::NoController));
        // A fullscreen controller that holds another browser belongs to another window.
        let mut memory = window();
        memory.set(FULLSCREEN, 0x70_0000);
        assert_eq!(find(&memory, &app_window(&backs)), Err(Why::NoController));
        // A first word the features do not own is no fullscreen controller of theirs.
        let mut memory = window();
        memory.set(FEATURES + 0x40, 0);
        assert_eq!(find(&memory, &app_window(&backs)), Err(Why::NoController));
        // An app controller the features do not own, or a flag that is no bool, is no controller.
        let mut memory = window();
        memory.set(CONTROLLER + 8, 0x60_0000);
        assert_eq!(find(&memory, &app_window(&backs)), Err(Why::NoController));
        let mut memory = window();
        memory.set(CONTROLLER + 0x10, (7usize << 32) | APP_TYPE as usize);
        assert_eq!(find(&memory, &app_window(&backs)), Err(Why::NoController));
        // A type offset inside the two pointers is not one the controller can have.
        let memory = window();
        let early = Window {
            kind_at: 8,
            ..app_window(&backs)
        };
        assert_eq!(find(&memory, &early), Err(Why::NoController));
    }

    #[test]
    fn fr13_two_objects_of_the_controller_s_shape_give_none() {
        let backs = [BROWSER, INTERFACE];
        let mut memory = window();
        memory.set(FEATURES + 0x50, 0x41_0000);
        memory.set(0x41_0000, FULLSCREEN);
        memory.set(0x41_0010, APP_TYPE as usize);
        assert_eq!(
            find(&memory, &app_window(&backs)),
            Err(Why::TwoControllers([CONTROLLER, 0x41_0000]))
        );
        // The same object held twice is one controller, at its first path.
        let mut memory = window();
        memory.set(FEATURES + 0x58, CONTROLLER);
        assert_eq!(
            find(&memory, &app_window(&backs)).map(|(path, _)| path.controller_in_features),
            Ok(0x48)
        );
    }

    #[test]
    fn nfr6_a_learned_controller_path_is_confirmed_by_the_other_windows() {
        let mut memory = window();
        let path = ControllerPath {
            features_in_browser: 0x98,
            controller_in_features: 0x48,
        };
        // A normal window laid out the same way, with its own objects.
        let other = 0x80_0000;
        memory.set(other + 0x98, 0x81_0000);
        memory.set(0x81_0040, 0x82_0000);
        memory.set(0x81_0048, 0x83_0000);
        memory.set(0x82_0000, other);
        memory.set(0x83_0000, 0x82_0000);
        assert_eq!(
            others_agree(&memory, path, 0x10, &[(other, [other, other])]),
            Ok(())
        );
        // A window whose objects do not fit the path refuses it.
        memory.set(0x83_0000, 0);
        assert_eq!(
            others_agree(&memory, path, 0x10, &[(other, [other, other])]),
            Err(other)
        );
        assert_eq!(others_agree(&memory, path, 0x10, &[]), Ok(()));
    }
}
