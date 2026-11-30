//! Opens pinned destinations through Chromium on the browser UI thread. The calls into the
//! browser live in the browser access layer, `chromium::navigate`.

pub(crate) use crate::chromium::navigate::{
    active_contents, needs, open_in_background_tab, open_in_new_tab, open_waiting, with_address,
};
pub use crate::chromium::navigate::{open, open_if_active, open_new, open_page};
