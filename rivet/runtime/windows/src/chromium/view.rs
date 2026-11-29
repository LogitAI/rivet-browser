//! A typed look at `views::View`, instead of raw offsets scattered through the features.
//!
//! The offsets are those of the Chromium 156 builds, where `views::View` keeps its parent at
//! `+0x198` and its bounds as x, y, width and height at `+0x1C8`. The view walk of `reflect` finds
//! the parent in the window's own views, and the bounds follow from it. A row may also record the
//! bounds, and then the two must agree.

/// A view of the browser, by address. Reading one is only as safe as the address: callers hold
/// views the browser handed them, or check with `readable` first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct View(usize);

impl View {
    /// Where a view keeps its parent.
    pub(crate) const PARENT: usize = 0x198;

    /// Where a view keeps its parent, from where its build keeps the bounds. In `views::View` the
    /// parent pointer lies 0x30 before the bounds: `parent_`, the `children_` vector, two flags and
    /// the optional preferred size come between (`ui/views/view.h`). `None` for a build that records
    /// no bounds offset.
    pub(crate) fn parent_offset(bounds_offset: usize) -> Option<usize> {
        (bounds_offset >= 0x30).then(|| bounds_offset - 0x30)
    }

    /// Where a view keeps its bounds, from where it keeps its parent, by the same member order.
    pub(crate) const fn bounds_offset(parent_offset: usize) -> usize {
        parent_offset + 0x30
    }

    /// Where a view of the loaded build keeps its bounds: from the parent field the view walk
    /// found, or from the row's bounds offset before the walk has run. The two must agree when both
    /// are known. `None` when neither is known yet.
    pub(crate) fn bounds_field() -> Option<usize> {
        crate::features::app_window::view_fields(crate::builds::get())
            .map(|(parent, _)| Self::bounds_offset(parent))
    }

    /// Where a view keeps its children, from where it keeps its parent: `children_`, a
    /// `std::vector` of views, comes right after `parent_` in `ui/views/view.h`. The view walk of
    /// `reflect` finds the same pair at run time, each child naming the view 8 bytes before its list.
    pub(crate) const fn children_offset(parent_offset: usize) -> usize {
        parent_offset + 8
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nfr3_a_views_parent_lies_0x30_before_its_bounds() {
        // Chrome 156 and later, Brave and Edge record their bounds at 0x1C8: the parent at 0x198.
        assert_eq!(View::parent_offset(0x1C8), Some(View::PARENT));
        // Whale 5.39 and Chrome 150 record 0x1C0; the view walk found their parent at 0x190.
        assert_eq!(View::parent_offset(0x1C0), Some(0x190));
        // A build that records no bounds offset has no parent offset either.
        assert_eq!(View::parent_offset(0), None);
    }

    #[test]
    fn nfr6_a_views_bounds_follow_from_the_parent_the_walk_finds() {
        for parent in [0x190, 0x198, 0x1A0] {
            assert_eq!(
                View::parent_offset(View::bounds_offset(parent)),
                Some(parent)
            );
        }
        assert_eq!(View::bounds_offset(View::PARENT), 0x1C8);
    }
}
