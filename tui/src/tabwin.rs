//! which tabs of a too-long horizontal bar are drawn. whole tabs only, never one cut mid-name, and the
//! focused tab is always among them; a `‹` / `›` at an end says there is more that way.

/// the tabs `start..end` to draw out of `widths` (each tab's columns, its trailing gap included) in
/// `width` columns, keeping `focus` in view. `start > 0` needs a `‹` (one column), `end < len` a `›`.
pub(crate) fn window(widths: &[usize], focus: usize, width: usize) -> (usize, usize) {
    let n = widths.len();
    let reach = |s: usize| {
        let mut used = usize::from(s > 0);
        let mut e = s;
        while e < n && used + widths[e] + usize::from(e + 1 < n) <= width {
            used += widths[e];
            e += 1;
        }
        e
    };
    let focus = focus.min(n.saturating_sub(1));
    let start = (0..=focus).find(|&s| reach(s) > focus).unwrap_or(focus);
    // a focused tab wider than the bar still shows (cut by the edge) rather than vanish
    (start, reach(start).max((start + 1).min(n)))
}

/// the first row of a list of `len` rows shown in `height` rows with `focus` in view: the list stays
/// put until the focus would fall off the bottom, then scrolls just enough (a vertical bar, the manage list).
pub(crate) fn first(len: usize, focus: usize, height: usize) -> usize {
    let focus = focus.min(len.saturating_sub(1));
    (focus + 1).saturating_sub(height.max(1))
}

#[cfg(test)]
mod tests {
    use super::{first, window};

    #[test]
    fn a_list_scrolls_only_as_far_as_the_focus_needs() {
        assert_eq!(first(30, 3, 12), 0);
        assert_eq!(first(30, 11, 12), 0);
        assert_eq!(first(30, 25, 12), 14);
        assert_eq!(first(30, 29, 12), 18);
        assert_eq!(first(0, 0, 12), 0);
        assert_eq!(first(5, 4, 0), 4);
    }

    #[test]
    fn all_fit_means_no_marks() {
        assert_eq!(window(&[5, 5, 5], 0, 15), (0, 3));
    }

    #[test]
    fn a_tab_that_does_not_fit_is_left_out_whole() {
        // 10 columns: two tabs and the › mark
        assert_eq!(window(&[5, 5, 5], 0, 11), (0, 2));
    }

    #[test]
    fn the_bar_scrolls_to_keep_the_focused_tab_in_view() {
        let w = [5; 6];
        let (s, e) = window(&w, 5, 16);
        assert!(s > 0 && e == 6, "{s}..{e}");
        let (s, e) = window(&w, 3, 16);
        assert!(s <= 3 && 3 < e, "{s}..{e}");
    }

    #[test]
    fn a_tab_wider_than_the_bar_still_shows() {
        assert_eq!(window(&[40, 5], 0, 10), (0, 1));
        assert_eq!(window(&[5, 40], 1, 10), (1, 2));
    }

    #[test]
    fn no_tabs_is_nothing() {
        assert_eq!(window(&[], 0, 10), (0, 0));
    }
}
