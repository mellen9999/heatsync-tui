//! the emote list with nothing typed: what the law's `browse` gives, as sections a screen can draw. a child of
//! `emote` to read the set's room and globals; the order, the leaving-out and every mark are the law's.

use super::*;
use crate::law::{self, Tier};
use std::collections::HashSet;

/// a section of the list, in the law's order: what you pinned, what you sent last, yours, this room's, then
/// the pooled globals of one provider.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shelf {
    Favorites,
    Recent,
    Yours,
    Room,
    Global(String),
}

/// one emote of a section, and the letter that says who sees it when it is sent here (`mark::tile_says`):
/// `None` for an emote everyone sees.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub emote: Emote,
    pub mark: Option<char>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    pub shelf: Shelf,
    pub rows: Vec<Row>,
}

/// pooled globals are shown a provider at a time, the biggest sets first.
fn provider_rank(p: &str) -> (u8, &str) {
    let r = match p {
        "7tv" => 0,
        "bttv" => 1,
        "ffz" => 2,
        "twitch" => 3,
        "kick" => 4,
        _ => 5,
    };
    (r, p)
}

impl EmoteSet {
    /// the sections of the emote list for this room: `favorites` (whole records, your order), the last
    /// `recents` (picture keys, newest first), `mine` (your saved emotes), the room's own and the globals.
    /// every section but the pins and the recents leads with what you use most (`usage`, `(usage, now)`;
    /// none = a-z only, as before). an
    /// emote this room would send as another picture, a blocked one and a taken-down one are left out; a
    /// favorite is never left out for being unloaded here, it is a search-style pick. empty sections are
    /// not returned. `here` is the site's "here" chip: only what this room already holds (its own, yours, the
    /// globals), so a favorite nothing here holds is left out too.
    pub fn browse(
        &self,
        mine: &[Emote],
        favorites: &[Emote],
        recents: &[String],
        usage: Option<(&crate::usage::Usage, u64)>,
        season: Option<crate::seasons::Season>,
        here: bool,
    ) -> Vec<Section> {
        let own = self.own_for(mine);
        let used = self.used_by(usage, mine);
        let usage_fn: &dyn Fn(&str) -> f64 = &used;
        let ctx = law::OfferCtx {
            room: Some(&self.room),
            own: &own,
            globals: &self.globals,
            catalog: &[],
            emoji: &[],
            usage: usage.map(|_| usage_fn),
            pop: None,
            blocked: None,
            suggest_own: true,
            favorites,
            emoji_first: false,
            emoji_only: false,
            emoji_exact: false,
            season,
            variants: None,
        };
        let send = law::SendCtx {
            room: Some(&self.room),
            legs: &[],
            own: &own,
            globals: &self.globals,
            picks: None,
            fold: false,
            season,
        };
        let b = law::browse(&ctx, recents);
        let rows = |list: Vec<law::Candidate<'_, Emote>>, pinned: bool| -> Vec<Row> {
            list.into_iter()
                .filter(|c| {
                    // the chip: a favorite nothing here holds is the only catalog copy in these lists
                    let away = here && c.tier == Tier::Catalog;
                    !away
                        && !crate::block::is_blocked(c.emote)
                        && !self.held_back(&c.emote.name)
                        && (pinned || crate::mark::offered(&send, c.emote))
                })
                .map(|c| Row {
                    mark: crate::mark::tile_says(&send, c.emote, c.tier.as_str())
                        .mark
                        .letter(),
                    emote: c.emote.clone(),
                })
                .collect()
        };
        let mut out = vec![
            Section {
                shelf: Shelf::Favorites,
                rows: rows(b.favorite, true),
            },
            Section {
                shelf: Shelf::Recent,
                rows: rows(b.recent, false),
            },
            Section {
                shelf: Shelf::Yours,
                rows: rows(b.own, false),
            },
            Section {
                shelf: Shelf::Room,
                rows: rows(b.room, false),
            },
        ];
        let mut by: Vec<(String, Vec<Row>)> = Vec::new();
        for r in rows(b.global, false) {
            let p = r.emote.provider.clone();
            match by.iter_mut().find(|(q, _)| *q == p) {
                Some((_, l)) => l.push(r),
                None => by.push((p, vec![r])),
            }
        }
        by.sort_by(|a, b| provider_rank(&a.0).cmp(&provider_rank(&b.0)));
        out.extend(by.into_iter().map(|(p, rows)| Section {
            shelf: Shelf::Global(p),
            rows,
        }));
        out.retain(|s| !s.rows.is_empty());
        out
    }

    /// the letters that say who sees an emote when it is sent in this room, for a list that draws many
    /// (`None` = everyone): the emote's tier is read off what is here (yours, the room's, a global, else a
    /// search answer: heatsync users only). yours is built once, not for each emote asked about.
    pub fn marker<'a>(&'a self, mine: &[Emote]) -> impl Fn(&Emote) -> Option<char> + 'a {
        let own = self.own_for(mine);
        let keys: HashSet<String> = mine.iter().map(law::key_of).collect();
        move |e| {
            let send = law::SendCtx {
                room: Some(&self.room),
                legs: &[],
                own: &own,
                globals: &self.globals,
                picks: None,
                fold: false,
                season: None,
            };
            let k = law::key_of(e);
            let same = |o: &Emote| law::key_of(o) == k;
            let tier = if keys.contains(&k) {
                Tier::Own
            } else if self.room.names.values().any(same) {
                Tier::Room
            } else if self.globals.values().any(same) {
                Tier::Global
            } else {
                Tier::Catalog
            };
            crate::mark::tile_says(&send, e, tier.as_str())
                .mark
                .letter()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn em(name: &str, provider: &str) -> Emote {
        let mut e = msg_ref(
            name,
            &format!("https://cdn.example/{provider}/{name}.webp"),
            provider,
            false,
        )
        .unwrap();
        e.id = format!("{provider}{name}");
        e
    }

    fn set() -> EmoteSet {
        let mut s = EmoteSet::from_list([em("RoomA", "7tv"), em("RoomB", "bttv")]);
        s.merge(EmoteSet::from_global_list([
            em("GlobB", "bttv"),
            em("GlobA", "7tv"),
            em("GlobT", "twitch"),
        ]));
        s
    }

    fn names(s: &Section) -> Vec<&str> {
        s.rows.iter().map(|r| r.emote.name.as_str()).collect()
    }

    #[test]
    fn the_list_runs_favorites_recent_yours_room_then_each_providers_globals() {
        let s = set();
        let mine = [em("Mine", "hs")];
        let fav = [em("GlobT", "twitch"), em("Away", "7tv")];
        let recent = ["7tv:7tvRoomA".to_string(), "bttv:bttvGone".to_string()];
        let got = s.browse(&mine, &fav, &recent, None, None, false);
        let shelves: Vec<_> = got.iter().map(|s| s.shelf.clone()).collect();
        assert_eq!(
            shelves,
            [
                Shelf::Favorites,
                Shelf::Recent,
                Shelf::Yours,
                Shelf::Room,
                Shelf::Global("7tv".into()),
                Shelf::Global("bttv".into()),
                Shelf::Global("twitch".into()),
            ]
        );
        assert_eq!(
            names(&got[0]),
            ["GlobT", "Away"],
            "a favorite unloaded here is still listed"
        );
        assert_eq!(
            names(&got[1]),
            ["RoomA"],
            "a recent nothing here holds is absent"
        );
        assert_eq!(names(&got[2]), ["Mine"]);
        assert_eq!(names(&got[3]), ["RoomA", "RoomB"]);
        assert_eq!(names(&got[4]), ["GlobA"]);
    }

    #[test]
    fn the_here_chip_drops_a_favorite_nothing_here_holds_and_nothing_else() {
        let s = set();
        let mine = [em("Mine", "hs")];
        let fav = [em("GlobT", "twitch"), em("Away", "7tv"), em("Mine", "hs")];
        let recent = ["7tv:7tvRoomA".to_string()];
        let all = s.browse(&mine, &fav, &recent, None, None, false);
        let here = s.browse(&mine, &fav, &recent, None, None, true);
        assert_eq!(names(&all[0]), ["GlobT", "Away", "Mine"]);
        assert_eq!(
            names(&here[0]),
            ["GlobT", "Mine"],
            "the one nothing here holds is left out; one a global or yours holds stays"
        );
        // every other section is what it was
        assert_eq!(all[1..], here[1..]);
    }

    #[test]
    fn nothing_is_listed_for_an_empty_room_and_no_one() {
        assert!(EmoteSet::new()
            .browse(&[], &[], &[], None, None, false)
            .is_empty());
    }

    #[test]
    fn the_mark_says_who_sees_it_here() {
        let s = set();
        // a 7tv emote of the room goes out as the word: only an addon's users see 7tv's picture
        let got = s.browse(&[], &[], &[], None, None, false);
        let room = got.iter().find(|x| x.shelf == Shelf::Room).unwrap();
        assert_eq!(room.rows[0].mark, Some('7'));
        assert_eq!(room.rows[1].mark, Some('B'));
        let none = s.marker(&[]);
        assert_eq!(
            none(&em("Away", "7tv")),
            Some('H'),
            "not loaded here: heatsync users only"
        );
        assert_eq!(none(&em("RoomA", "7tv")), Some('7'));
        let mine = [em("Mine", "hs")];
        assert_eq!(s.marker(&mine)(&mine[0]), Some('H'));
    }
}
