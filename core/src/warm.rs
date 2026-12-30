//! the pictures a first tab is likeliest to land on, in the order to load them before the tab: the emotes this
//! person sends most, their own (saved, and what twitch lets them use in the room), then the global sets. the
//! open room's own set follows the globals, one of each in turn, short names first and at most [`ROOM_MAX`] (a big
//! room is thousands of files; the next steps of every tab are loaded as it walks). a flagged emote, a blocked one
//! and an address that is not https are never listed, and no file twice. at most [`MAX`] and the room's share.
//!
//! pure: it reads sets and says which files; what loads them, and when, is the face's (never on a key).

use std::collections::{HashMap, HashSet};

use crate::emote::{Emote, EmoteSet, RefKind};
use crate::usage::Usage;

/// files listed at most: a viewer's globals and own emotes are a few hundred.
pub const MAX: usize = 600;
/// and the open room's own set on top of them, taken in turn with the globals.
pub const ROOM_MAX: usize = 300;
/// of them, the pictures sent most come first.
pub const USED: usize = 80;
/// the global sets in the order a first tab is likeliest to land in them; any other provider after.
const SETS: [&str; 4] = ["twitch", "7tv", "bttv", "ffz"];

/// the files, best first. `here` is the focused tab's set (only read for the pictures you use), `globals` the
/// pooled global sets, `mine` your saved emotes as tab offers them.
pub fn files<'a>(
    here: &'a EmoteSet,
    globals: &'a EmoteSet,
    mine: &'a [Emote],
    usage: Option<(&Usage, u64)>,
) -> Vec<String> {
    let (mut out, mut seen) = (Vec::<String>::new(), HashSet::<String>::new());
    // true when the file was taken
    let mut take = |e: &Emote, cap: usize| {
        let ok = out.len() < cap
            && e.url.starts_with("https://")
            && e.kind != RefKind::Gone
            && !crate::block::is_blocked(e)
            && seen.insert(e.url.clone());
        if ok {
            out.push(e.url.clone());
        }
        ok
    };
    if let Some((u, now)) = usage {
        let keys = u.top(USED, now);
        let rank: HashMap<(&str, &str), usize> = keys
            .iter()
            .enumerate()
            .filter_map(|(i, k)| Some((k.split_once(':')?, i)))
            .collect();
        let pools = here.each_shown().chain(mine).chain(here.native().iter());
        let mut hits: Vec<(usize, &'a Emote)> = pools
            .filter_map(|e| {
                let at = rank.get(&(e.provider.as_str(), e.id.as_str()))?;
                Some((*at, e))
            })
            .collect();
        hits.sort_by_key(|h| h.0);
        hits.into_iter().for_each(|h| {
            take(h.1, MAX);
        });
    }
    mine.iter().for_each(|e| {
        take(e, MAX);
    });
    here.native().iter().for_each(|e| {
        take(e, MAX);
    });
    let set = |e: &Emote| {
        SETS.iter()
            .position(|p| *p == e.provider)
            .unwrap_or(SETS.len())
    };
    let mut all: Vec<&'a Emote> = globals.globals_shown().collect();
    // short names first (the ones typed most), then by name: the same order every time, whatever the map holds
    all.sort_by(|a, b| {
        set(a)
            .cmp(&set(b))
            .then_with(|| a.name.len().cmp(&b.name.len()))
            .then_with(|| a.name.cmp(&b.name))
    });
    // the open room's own set, short names first as the globals are
    let mut room = here.room_emotes();
    room.sort_by(|a, b| {
        a.name
            .len()
            .cmp(&b.name.len())
            .then_with(|| a.name.cmp(&b.name))
    });
    // one of each in turn, so a big room never waits behind the globals nor the globals behind it
    let (mut g, mut r) = (all.into_iter(), room.iter().take(ROOM_MAX));
    let mut held = 0;
    loop {
        let (a, b) = (g.next(), r.next());
        if a.is_none() && b.is_none() {
            break;
        }
        if let Some(e) = a {
            take(e, MAX + held);
        }
        if let Some(e) = b {
            held += usize::from(take(e, MAX + ROOM_MAX));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emote::msg_ref;

    fn em(name: &str, provider: &str, n: usize) -> Emote {
        let mut e = msg_ref(
            name,
            &format!("https://cdn.test/{provider}/{n}.webp"),
            provider,
            false,
        )
        .unwrap();
        e.id = format!("{n}");
        e
    }

    fn globals(n: usize) -> EmoteSet {
        EmoteSet::from_global_list((0..n).map(|i| em(&format!("Gl{i:04}Kappa"), "7tv", i)))
    }

    #[test]
    fn used_then_yours_then_the_globals_twitch_first_each_once_and_capped() {
        let mut g: Vec<Emote> = (0..1500)
            .map(|i| em(&format!("Gl{i:04}Kappa"), "7tv", i))
            .collect();
        g.push(em("Kappa", "twitch", 25));
        let globals = EmoteSet::from_global_list(g);
        let mine = [em("Mine", "hs", 9001)];
        let mut usage = Usage::default();
        usage.note("7tv:7", 1000);
        usage.note("7tv:7", 1000);
        usage.note("7tv:3", 1000);
        let files = files(&globals, &globals, &mine, Some((&usage, 1000)));
        assert_eq!(files.len(), MAX);
        assert_eq!(
            files[0], "https://cdn.test/7tv/7.webp",
            "what you send most"
        );
        assert_eq!(files[1], "https://cdn.test/7tv/3.webp");
        assert_eq!(files[2], "https://cdn.test/hs/9001.webp", "then yours");
        assert_eq!(
            files[3], "https://cdn.test/twitch/25.webp",
            "then the twitch globals"
        );
        let uniq: HashSet<_> = files.iter().collect();
        assert_eq!(uniq.len(), files.len(), "each file once");
        // the same every time
        assert_eq!(
            files,
            super::files(&globals, &globals, &mine, Some((&usage, 1000)))
        );
    }

    #[test]
    fn a_blocked_a_plain_http_and_a_flagged_emote_are_never_listed() {
        let mut http = em("Plain", "7tv", 1);
        http.url = "http://cdn.test/7tv/1.webp".into();
        let blocked = em("Blocked", "7tv", 2);
        let mut gone = em("Gone", "7tv", 3);
        gone.kind = RefKind::Gone;
        let ok = em("Fine", "7tv", 4);
        let set = EmoteSet::from_global_list([http, blocked.clone(), gone, ok.clone()]);
        let mine = [em("Mine", "hs", 5)];
        // the block set is the process's: filed under a key of its own, taken back after
        assert!(crate::block::block(&blocked));
        let key = crate::block::key(&blocked).unwrap();
        let got = files(&set, &set, &mine, None);
        crate::block::unblock_key(&key);
        assert_eq!(
            got,
            ["https://cdn.test/hs/5.webp", "https://cdn.test/7tv/4.webp"]
        );
    }

    #[test]
    fn a_big_room_is_listed_short_names_first_capped_in_turn_with_the_globals_and_quick() {
        let mut room =
            EmoteSet::from_list((0..2500).map(|i| em(&format!("Po{i:04}Room"), "ffz", 5000 + i)));
        room.merge(globals(1500));
        let g = globals(1500);
        let t0 = std::time::Instant::now();
        let got = files(&room, &g, &[], None);
        let ms = t0.elapsed().as_secs_f64() * 1e3;
        println!("the listing, 1.5k globals + 2.5k room: {ms:.1}ms");
        let at = |n: usize| {
            got.iter()
                .position(|u| *u == format!("https://cdn.test/ffz/{n}.webp"))
        };
        assert_eq!(got.len(), MAX + ROOM_MAX, "the globals keep their {MAX}");
        let in_room = got.iter().filter(|u| u.contains("/ffz/")).count();
        assert_eq!(in_room, ROOM_MAX, "the room's share is capped");
        assert_eq!(
            at(5000),
            Some(1),
            "the room's first follows the globals' first"
        );
        assert!(
            at(5000 + ROOM_MAX - 1).is_some(),
            "short names, then by name"
        );
        assert!(at(5000 + ROOM_MAX).is_none(), "and no more than its share");
        let uniq: HashSet<_> = got.iter().collect();
        assert_eq!(uniq.len(), got.len(), "each file once");
        assert!(
            ms < if cfg!(debug_assertions) { 400.0 } else { 40.0 },
            "{ms:.1}ms"
        );
    }
}
