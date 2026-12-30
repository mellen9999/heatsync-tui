//! one stream start (or one switch into a game) is ONE row, whichever platforms tell it. the first platform to
//! report draws its row at once; another platform telling the same person's same news inside [`JOIN_MS`] adds its
//! mark to that row in place (no second row, no jump; the first title and game stay). past the window the other
//! platform's news is a row of its own. pure: the clock is passed in.

use std::collections::VecDeque;

use crate::proto::{ChatLine, StreamKind};
use crate::Platform;

/// how long after a row was drawn another platform's telling of it still joins that row.
pub const JOIN_MS: u64 = 10 * 60 * 1000;
const CAP: usize = 64;

struct Open {
    at: u64,
    kind: StreamKind,
    game: String,
    id: String,
    /// every platform the row stands for, with the channel it heard it on.
    on: Vec<(Platform, String)>,
}

#[derive(Default)]
pub struct Joins {
    open: VecDeque<Open>,
    seq: u64,
}

/// a channel's name as the person: a youtube `@` and the case dropped.
fn name(c: &str) -> String {
    c.trim_start_matches('@').to_lowercase()
}

/// the marks a row wears, in the one fixed order [T][K][Y]: its own platform and the ones that joined.
pub fn marks(first: Platform, also: &[Platform]) -> Vec<Platform> {
    [Platform::Twitch, Platform::Kick, Platform::Youtube]
        .into_iter()
        .filter(|p| *p == first || also.contains(p))
        .collect()
}

impl Joins {
    /// a go-live or a switch is about to be drawn: it either joins the open row of the same news (the line is
    /// marked `joins`, tabs add its platform to that row), or it is the row later tellings join (it is given the
    /// row's id). anything else is left alone.
    pub fn tell(&mut self, l: &mut ChatLine, now_ms: u64) {
        let Some(ev) = l.stream.as_ref().filter(|_| l.note.is_some()) else {
            return;
        };
        let (kind, game) = (ev.kind, ev.game.clone());
        if kind == StreamKind::Offline {
            return;
        }
        self.open.retain(|o| now_ms.saturating_sub(o.at) < JOIN_MS);
        let who = name(&l.channel);
        let at = self.open.iter().rposition(|o| {
            o.kind == kind
                && (kind == StreamKind::Online || o.game == game)
                && !o.on.iter().any(|(p, _)| *p == l.platform)
                && o.on.iter().any(|(_, c)| name(c) == who)
        });
        if let Some(i) = at {
            let o = &mut self.open[i];
            o.on.push((l.platform, l.channel.clone()));
            l.extra.row = o.id.clone();
            l.extra.joins = true;
            return;
        }
        if self.open.len() >= CAP {
            self.open.pop_front();
        }
        self.seq += 1;
        let id = format!("golive:{}", self.seq);
        l.extra.row = id.clone();
        self.open.push_back(Open {
            at: now_ms,
            kind,
            game,
            id,
            on: vec![(l.platform, l.channel.clone())],
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proto::{parse, Event};

    fn line(platform: &str, ch: &str, kind: &str, game: &str) -> ChatLine {
        let prev = if kind == "update" {
            r#","prevGame":"Old""#
        } else {
            ""
        };
        let raw = format!(
            r#"{{"type":"follow:stream:{kind}","platform":"{platform}","channel":"{ch}","game":"{game}","title":"t"{prev}}}"#
        );
        match parse(&raw) {
            Event::Chat(l) => l,
            e => panic!("not a line: {e:?}"),
        }
    }

    #[test]
    fn a_second_platform_inside_ten_minutes_joins_the_first_row_and_after_that_it_is_its_own() {
        let mut j = Joins::default();
        let mut k = line("kick", "peanut", "online", "Chat");
        j.tell(&mut k, 0);
        assert!(
            !k.extra.joins && !k.extra.row.is_empty(),
            "the first teller draws at once"
        );
        let mut t = line("twitch", "Peanut", "online", "Chat");
        j.tell(&mut t, JOIN_MS - 1);
        assert!(t.extra.joins && t.extra.row == k.extra.row);
        let mut again = line("twitch", "peanut", "online", "Chat");
        j.tell(&mut again, JOIN_MS);
        assert!(!again.extra.joins, "its platform is on the row already");
        let mut late = Joins::default();
        let mut k = line("kick", "peanut", "online", "Chat");
        late.tell(&mut k, 0);
        let mut t = line("twitch", "peanut", "online", "Chat");
        late.tell(&mut t, JOIN_MS);
        assert!(
            !t.extra.joins && t.extra.row != k.extra.row,
            "ten minutes on, a row of its own"
        );
    }

    #[test]
    fn another_person_another_kind_or_another_game_never_joins() {
        let mut j = Joins::default();
        let mut k = line("kick", "peanut", "update", "Dune");
        j.tell(&mut k, 0);
        for l in [
            line("twitch", "walnut", "update", "Dune"),
            line("twitch", "peanut", "update", "Stonewards"),
            line("twitch", "peanut", "online", "Dune"),
        ] {
            let mut l = l;
            j.tell(&mut l, 1000);
            assert!(!l.extra.joins);
        }
        let mut same = line("twitch", "peanut", "update", "Dune");
        j.tell(&mut same, 2000);
        assert!(same.extra.joins);
    }

    #[test]
    fn marks_come_in_one_order_whoever_told_first() {
        assert_eq!(
            marks(Platform::Kick, &[Platform::Twitch]),
            vec![Platform::Twitch, Platform::Kick]
        );
        assert_eq!(marks(Platform::Twitch, &[]), vec![Platform::Twitch]);
    }
}
