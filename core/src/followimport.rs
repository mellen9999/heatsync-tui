//! live follows → tabs, all at once (the site's "add live follows"): which of the live follows to open.
//! pure: the picker's following rows in, the ones to open out. busiest first, one a channel already open
//! as a tab is skipped, and the tabs stop at the site's own cap.

use crate::Platform;

/// the most channel tabs an import fills up to: the site's (its chat buffers connect ten rooms).
pub const TAB_CAP: usize = 10;

/// what to open of `rows` (platform, name, viewers): `open` says whether a channel is already a tab,
/// `tabs` is how many channel tabs are open. the answer is how many live follows are not open yet, and
/// the indexes into `rows` of the ones that fit, busiest first.
pub fn plan(
    rows: &[(Platform, &str, u64)],
    open: impl Fn(Platform, &str) -> bool,
    tabs: usize,
) -> (usize, Vec<usize>) {
    let mut fresh: Vec<usize> = Vec::new();
    for (i, (p, name, _)) in rows.iter().enumerate() {
        let dup = fresh
            .iter()
            .any(|&j| rows[j].0 == *p && rows[j].1.eq_ignore_ascii_case(name));
        if !name.is_empty() && !dup && !open(*p, name) {
            fresh.push(i);
        }
    }
    // a stable sort: rows with the same count keep the server's order
    fresh.sort_by(|&a, &b| rows[b].2.cmp(&rows[a].2));
    let total = fresh.len();
    fresh.truncate(TAB_CAP.saturating_sub(tabs));
    (total, fresh)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_busiest_open_first_an_open_one_or_a_repeat_is_skipped_and_the_cap_holds() {
        let rows = [
            (Platform::Twitch, "small", 10),
            (Platform::Twitch, "Big", 900),
            (Platform::Twitch, "open", 5000),
            (Platform::Kick, "big", 50),
            (Platform::Twitch, "big", 900),
        ];
        let open = |p: Platform, n: &str| p == Platform::Twitch && n == "open";
        let (total, take) = plan(&rows, open, 0);
        assert_eq!(total, 3, "the open one and the repeat are not counted");
        assert_eq!(
            take,
            [1, 3, 0],
            "busiest first; kick's big is its own channel"
        );
        let (total, take) = plan(&rows, open, TAB_CAP - 2);
        assert_eq!((total, take), (3, vec![1, 3]), "only two tabs left");
        assert_eq!(plan(&rows, open, TAB_CAP + 3).1, Vec::<usize>::new());
        assert_eq!(plan(&[], open, 0), (0, vec![]));
    }
}
