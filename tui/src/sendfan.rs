//! one send, one row. a line typed on a merged tab goes to every feed the tab sends to, and
//! the tab shows it once: the first leg's name (twitch, else kick, else youtube), the words
//! once, and each feed's own echo folds into that row instead of adding one. the row says
//! where the line stands per feed only while some feed has not answered or has refused.
//! the single-feed stand-in and its echo live in `sendmark`; this is the several-feed half.

use heatsync_core::i18n::trf;
use heatsync_core::{Channel, Message, Platform, SendLeg, SendMark};

/// how far behind a send an echo may land and still be that send's (seconds).
const SLACK: u64 = 2;
/// a send is always near the live end.
const WINDOW: usize = 64;

/// twitch leads, then kick, then youtube (core law: the first leg of a fan-out).
fn rank(p: Platform) -> u8 {
    match p {
        Platform::Twitch => 0,
        Platform::Kick => 1,
        Platform::Youtube => 2,
    }
}

/// a leg's short name on a row: its platform (`twitch`), or with its room (`twitch:poke`) when two legs of this send
/// are on the same platform, so a note never says "twitch" of two.
fn named(l: &SendLeg, all: &[SendLeg]) -> String {
    if all.iter().filter(|o| o.platform == l.platform).count() > 1 {
        format!("{}:{}", l.platform.id(), l.channel)
    } else {
        l.platform.id().to_string()
    }
}

fn tags(legs: &[&SendLeg], all: &[SendLeg]) -> String {
    legs.iter()
        .map(|l| named(l, all))
        .collect::<Vec<_>>()
        .join("+")
}

/// the row's mark and note from what each feed has said. every feed echoed: the row is a
/// plain line again.
pub(crate) fn refresh(m: &mut Message) {
    let legs = &m.extra.send_legs;
    if legs.iter().all(|l| l.mark.is_none()) {
        m.extra.send_legs.clear();
        m.extra.send = None;
        m.extra.send_note.clear();
        return;
    }
    let of = |f: &dyn Fn(&Option<SendMark>) -> bool| -> Vec<&SendLeg> {
        legs.iter().filter(|l| f(&l.mark)).collect()
    };
    let done = of(&|k| k.is_none());
    let pending = of(&|k| matches!(k, Some(SendMark::Pending)));
    let held = of(&|k| matches!(k, Some(SendMark::Held)));
    let quiet = of(&|k| matches!(k, Some(SendMark::Unconfirmed)));
    let refused = of(&|k| matches!(k, Some(SendMark::Refused(_))));
    let (send, note) = if !refused.is_empty() {
        let mut parts = Vec::new();
        if !done.is_empty() {
            parts.push(trf("send.fan_sent", &[("on", &tags(&done, legs))]));
        }
        for l in &refused {
            if let Some(SendMark::Refused(why)) = &l.mark {
                parts.push(trf(
                    "send.fan_refused",
                    &[("on", &named(l, legs)), ("why", why)],
                ));
            }
        }
        let open: Vec<&SendLeg> = pending.iter().chain(&held).chain(&quiet).copied().collect();
        if !open.is_empty() {
            parts.push(trf("send.fan_out", &[("on", &tags(&open, legs))]));
        }
        (SendMark::Refused(parts.join(" · ")), String::new())
    } else if !pending.is_empty() {
        let on = tags(&pending, legs);
        (SendMark::Pending, trf("send.fan_out", &[("on", &on)]))
    } else if !held.is_empty() {
        let on = tags(&held, legs);
        let note = format!(
            "{on}: {}",
            heatsync_core::i18n::tr("input.notice_msg_rejected")
        );
        (SendMark::Held, note)
    } else {
        let on = tags(&quiet, legs);
        (SendMark::Unconfirmed, trf("send.fan_quiet", &[("on", &on)]))
    };
    m.extra.send = Some(send);
    m.extra.send_note = note;
}

/// feed `k`'s echo `msg` lands on the fan row `row`. the first leg's echo is the real line
/// (its id, badges, colour, emotes) and takes the row's place; another feed's only settles
/// its leg.
pub(crate) fn land(row: &mut Message, k: usize, mut msg: Message) {
    row.extra.send_legs[k].mark = None;
    if k == 0 {
        let legs = std::mem::take(&mut row.extra.send_legs);
        let sent = row.extra.ts;
        heatsync_core::sendfold::took(row.extra.sent.take(), &mut msg);
        crate::sendmark::keep_picks(row, &mut msg);
        crate::sendmark::keep_context(row, &mut msg);
        *row = msg;
        row.extra.send_legs = legs;
        row.extra.ts = sent;
    } else {
        heatsync_core::sendfold::join(row, &msg);
    }
    refresh(row);
}

/// the stand-ins a send of `went` feeds just put at the live end become one row. nothing
/// changes when they are not exactly that (a single feed is never folded). `mine` = the
/// names you chat under: an echo of this very send that landed before the stand-in was
/// drawn is folded in too, never left as a second row.
pub(crate) fn fold(ch: &mut Channel, went: usize, mine: &[String]) {
    let n = ch.messages.len();
    if went < 2 || n < went {
        return;
    }
    let tail = n - went;
    let first = &ch.messages[tail];
    let whole = ch.messages.iter().skip(tail).all(|m| {
        m.extra.send == Some(SendMark::Pending)
            && m.extra.send_legs.is_empty()
            && m.text == first.text
            && m.extra.ts == first.extra.ts
    });
    if !whole {
        return;
    }
    let mut legs: Vec<SendLeg> = ch
        .messages
        .iter()
        .skip(tail)
        .map(|m| SendLeg {
            platform: m.platform,
            channel: m.extra.channel.clone(),
            user: m.user.clone(),
            mark: Some(SendMark::Pending),
        })
        .collect();
    legs.sort_by_key(|l| rank(l.platform));
    let lead = &legs[0];
    let Some(mut row) = ch
        .messages
        .iter()
        .skip(tail)
        .find(|m| m.platform == lead.platform && m.extra.channel == lead.channel)
        .cloned()
    else {
        return;
    };
    while ch.messages.len() > tail {
        ch.remove_line(ch.messages.len() - 1);
    }
    row.extra.send_legs = legs;
    // an echo that beat the stand-in: take the newest of each feed's, and let it settle that leg
    for k in 0..row.extra.send_legs.len() {
        let (p, c) = (
            row.extra.send_legs[k].platform,
            row.extra.send_legs[k].channel.clone(),
        );
        let from = ch.messages.len().saturating_sub(WINDOW);
        let at = (from..ch.messages.len()).rev().find(|&i| {
            let m = &ch.messages[i];
            m.extra.send.is_none()
                && m.extra.send_legs.is_empty()
                && m.id.is_some()
                && m.platform == p
                && m.extra.channel.eq_ignore_ascii_case(&c)
                && mine.iter().any(|n| n.eq_ignore_ascii_case(&m.user))
                && crate::sendmark::bare(&m.text) == crate::sendmark::bare(&row.text)
                && m.extra.ts + SLACK >= row.extra.ts
        });
        if let Some(i) = at {
            if let Some(early) = ch.remove_line(i) {
                land(&mut row, k, early);
            }
        }
    }
    refresh(&mut row);
    ch.messages.push_back(row);
    ch.seq += 1;
}

/// a fan row without leg `k` (that feed has no linked account, so it never went). one feed
/// left = a plain single send again; if the first leg went, the next one is the row's name.
/// true = the row has nothing left to wait on and goes.
pub(crate) fn drop_leg(row: &mut Message, k: usize) -> bool {
    row.extra.send_legs.remove(k);
    match row.extra.send_legs.len() {
        0 => return true,
        1 => {
            let l = row.extra.send_legs.remove(0);
            (row.platform, row.extra.channel, row.user) = (l.platform, l.channel, l.user);
            row.extra.send = l.mark;
            row.extra.send_note.clear();
            return false;
        }
        _ => {}
    }
    if k == 0 {
        let l = &row.extra.send_legs[0];
        (row.platform, row.extra.channel, row.user) =
            (l.platform, l.channel.clone(), l.user.clone());
    }
    refresh(row);
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sendmark::stand_in;

    fn sent(ch: &mut Channel, to: &[(Platform, &str, &str)], text: &str, at: u64) {
        for (p, c, u) in to {
            ch.system(stand_in(*p, c, u, text, at));
        }
    }

    fn real(p: Platform, c: &str, u: &str, text: &str, id: &str, ts: u64) -> Message {
        let mut m = stand_in(p, c, u, text, ts);
        m.extra.send = None;
        m.id = Some(id.into());
        m
    }

    #[test]
    fn the_row_is_named_for_twitch_else_kick_else_youtube() {
        let me = vec!["a".to_string(), "b".to_string()];
        let mut ch = Channel::new("v", Platform::Youtube, 100);
        sent(
            &mut ch,
            &[
                (Platform::Youtube, "v", "yt_me"),
                (Platform::Kick, "k", "kk_me"),
            ],
            "hi",
            5,
        );
        fold(&mut ch, 2, &me);
        assert_eq!(ch.messages.len(), 1);
        assert_eq!(
            (ch.messages[0].platform, ch.messages[0].user.as_str()),
            (Platform::Kick, "kk_me")
        );
        assert_eq!(
            ch.messages[0].extra.send_legs[1].platform,
            Platform::Youtube
        );
    }

    #[test]
    fn a_single_feed_or_unlike_rows_are_never_folded() {
        let mut ch = Channel::new("x", Platform::Twitch, 100);
        sent(&mut ch, &[(Platform::Twitch, "x", "me")], "hi", 5);
        fold(&mut ch, 1, &[]);
        assert!(ch.messages[0].extra.send_legs.is_empty());
        sent(&mut ch, &[(Platform::Kick, "x", "me")], "other words", 5);
        fold(&mut ch, 2, &[]);
        assert_eq!(ch.messages.len(), 2, "two different lines stay two rows");
    }

    #[test]
    fn folding_a_send_leaves_a_parked_view_and_read_mark_on_their_lines() {
        let me = vec!["me_tw".to_string(), "me_kk".to_string()];
        let mut ch = Channel::new("x", Platform::Twitch, 100);
        for i in 0..6 {
            ch.system(real(
                Platform::Twitch,
                "x",
                "bob",
                &format!("l{i}"),
                &format!("b{i}"),
                i,
            ));
        }
        let at = |ch: &Channel, abs: u64| {
            let i = heatsync_core::scroll::index_of(ch.seq, ch.messages.len(), abs).unwrap();
            ch.messages[i].text.clone()
        };
        let seq = ch.seq;
        let (view, read) = (seq - 4, seq - 2);
        sent(
            &mut ch,
            &[
                (Platform::Twitch, "x", "me_tw"),
                (Platform::Kick, "x", "me_kk"),
            ],
            "hi",
            9,
        );
        fold(&mut ch, 2, &me);
        assert_eq!(ch.messages.len(), 7, "one row for the two stand-ins");
        assert_eq!((at(&ch, view), at(&ch, read)), ("l2".into(), "l4".into()));
        assert_eq!(ch.seq, seq + 1, "one line was added");
    }

    #[test]
    fn an_echo_that_beat_the_stand_in_is_folded_into_the_one_row() {
        let me = vec!["me_tw".to_string(), "me_kk".to_string()];
        let mut ch = Channel::new("x", Platform::Twitch, 100);
        // an older identical line of yours, a minute back: not this send
        ch.system(real(Platform::Kick, "x", "me_kk", "hi", "old", 100));
        ch.system(real(Platform::Kick, "x", "me_kk", "hi", "k1", 200));
        ch.system(real(Platform::Twitch, "x", "bob", "hi", "b1", 200));
        sent(
            &mut ch,
            &[
                (Platform::Twitch, "x", "me_tw"),
                (Platform::Kick, "x", "me_kk"),
            ],
            "hi",
            200,
        );
        fold(&mut ch, 2, &me);
        let users: Vec<_> = ch
            .messages
            .iter()
            .map(|m| (m.user.as_str(), m.id.as_deref()))
            .collect();
        assert_eq!(
            users,
            [("me_kk", Some("old")), ("bob", Some("b1")), ("me_tw", None)],
            "the kick echo is the row's kick leg; twitch is still out"
        );
        let row = &ch.messages[2];
        assert_eq!(row.extra.send_note, "out on twitch");
    }

    #[test]
    fn the_first_legs_echo_takes_the_rows_place_and_keeps_the_other_feeds_waiting() {
        let me = vec!["me_tw".to_string()];
        let mut ch = Channel::new("x", Platform::Twitch, 100);
        sent(
            &mut ch,
            &[
                (Platform::Twitch, "x", "me_tw"),
                (Platform::Kick, "x", "me_kk"),
            ],
            "hi",
            7,
        );
        fold(&mut ch, 2, &me);
        let mut row = ch.messages.pop_back().unwrap();
        land(
            &mut row,
            0,
            real(Platform::Twitch, "x", "me_tw", "hi", "t1", 9),
        );
        assert_eq!(row.id.as_deref(), Some("t1"));
        assert_eq!(row.extra.ts, 7, "the clock stays the send's");
        assert_eq!(row.extra.send_legs.len(), 2);
        assert_eq!(row.extra.send_note, "out on kick");
    }
}
