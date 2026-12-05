//! The first setup of Rivet: finding Chromium browsers, choosing one and one of its own profiles,
//! saving the choice and opening the session. A new space is chosen in the same window. The `rivet` command and the launcher share this
//! crate, so the window and the command line cannot disagree.

pub mod config;
pub mod control;
pub mod detect;
pub mod launch;
pub mod model;
pub mod new_space;
pub mod open_link;
pub mod pe;
pub mod system;
#[cfg(windows)]
pub use rivet_platform_windows::textservices;
#[cfg(windows)]
pub mod window;
