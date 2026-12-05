//! The ids of the timers Rivet sets on a browser window. Every one is in this list, because they
//! all share the window's one timer namespace: two parts with the same id stop each other's timer,
//! as the link preview once stopped the floating appbar's slide before it began.

pub(crate) const ATTACH_LAYOUT_TIMER: usize = 0x5249_414C;
pub(crate) const PEEK_TIMER: usize = 0x5249_5650;
pub(crate) const PRESS_TIMER: usize = 0x5249_5652;
pub(crate) const DRAG_TIMER: usize = 0x5249_5654;
pub(crate) const TAB_REFRESH_TIMER: usize = 0x5249_5645;
pub(crate) const OPEN_LATER_TIMER: usize = 0x5249_5646;
pub(crate) const SECOND_VIEW_TIMER: usize = 0x5249_5647;
pub(crate) const RAIL_POLL_TIMER: usize = 0x5249_5253;
pub(crate) const ADDRESS_REFRESH_TIMER: usize = 0x5281;
pub(crate) const LINK_PREVIEW_HOLD_TIMER: usize = 0x5249_4C50;
pub(crate) const FIRST_LOOK_TIMER: usize = 0x5249_4631;
pub(crate) const MINI_OPEN_TIMER: usize = 0x5249_4D4F;
pub(crate) const MINI_TITLE_TIMER: usize = 0x5249_4D57;
pub(crate) const MINI_REVEAL_TIMER: usize = 0x5249_4D52;
pub(crate) const LINK_HOLD_TIMER: usize = 0x5249_564C;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fr3_the_floating_appbar_slide_timer_has_its_own_id() {
        let ids = [
            ATTACH_LAYOUT_TIMER,
            PEEK_TIMER,
            PRESS_TIMER,
            DRAG_TIMER,
            TAB_REFRESH_TIMER,
            OPEN_LATER_TIMER,
            SECOND_VIEW_TIMER,
            RAIL_POLL_TIMER,
            ADDRESS_REFRESH_TIMER,
            LINK_PREVIEW_HOLD_TIMER,
            FIRST_LOOK_TIMER,
            MINI_OPEN_TIMER,
            MINI_TITLE_TIMER,
            MINI_REVEAL_TIMER,
            LINK_HOLD_TIMER,
        ];
        for (index, id) in ids.iter().enumerate() {
            assert!(
                !ids[index + 1..].contains(id),
                "timer id {id:#x} is used twice"
            );
        }
    }

    #[test]
    fn fr3_every_window_timer_id_is_in_the_checked_list() {
        // A new timer must be added to the list above, so the test above sees it.
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut stack = vec![root];
        let mut found = Vec::new();
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    stack.push(path);
                } else if path.extension().is_some_and(|e| e == "rs")
                    && !path.ends_with("timer_ids.rs")
                {
                    let text = std::fs::read_to_string(&path).unwrap();
                    for line in text.lines() {
                        let line = line.trim();
                        if line.starts_with("const ") || line.starts_with("pub(crate) const ") {
                            if line.contains("TIMER") && line.contains(": usize") {
                                found.push(format!("{}: {line}", path.display()));
                            }
                        }
                    }
                }
            }
        }
        assert!(found.is_empty(), "timer ids outside timer_ids.rs: {found:?}");
    }
}
