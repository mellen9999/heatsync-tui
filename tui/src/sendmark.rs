//! where a line you just sent stands. typing a line puts a stand-in row in the tab
//! at once, marked pending; the line's own echo takes its place (and the mark goes),
//! a refusal turns it into the reason, and a send nobody echoed after 20 seconds says
//! so. the site, the extension and the desktop app tell the same three things.

use crate::sendfan as fan;
use heatsync_core::i18n::tr;
use heatsync_core::{Channel, Extra, Message, Platform, SendMark};

/// how long a send may go unechoed before it says so (the ext's PENDING_ECHO_TIMEOUT_MS).
pub(crate) const TIMEOUT_SECS: u64 = 20;
/// a held line is given up on after this long (seconds). twitch sends nothing when a hold lapses
/// and documents no duration; clients assume about 5 minutes, so this is twice that: a late
/// allow is never mislabelled.
pub(crate) const HOLD_SECS: u64 = 600;
/// a stand-in is always near the live end: look no further back than this.
const WINDOW: usize = 64;

/// a fresh send id for one submit: every feed the line goes to carries it, and the server files
/// each posted leg under it. what the server takes: 1-64 of letters, digits and dashes.
pub(crate) fn mint() -> String {
    use std::sync::atomic::{AtomicU32, Ordering};
    static N: AtomicU32 = AtomicU32::new(0);
    format!(
        "tui-{:x}-{:x}-{:x}",
        crate::clock::now_ms().unsigned_abs(),
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    )
}

/// the stand-in row for `text`, sent to `channel` on `platform` as `user`.
pub(crate) fn stand_in(
    platform: Platform,
    channel: &str,
    user: &str,
    text: &str,
    now: u64,
) -> Message {
    Message {
        platform,
        user: user.to_string(),
        text: text.to_string(),
        color: None,
        badges: Vec::new(),
        id: None,
        gone: None,
        reply_to: None,
        note: None,
        extra: Extra {
            ts: now,
            channel: channel.to_string(),
            send: Some(SendMark::Pending),
            sent: Some(heatsync_core::sendfold::Sent::default()),
            mine: true,
            said_ms: now.saturating_mul(1000),
            ..Extra::default()
        },
        emotes: None,
        tags: Vec::new(),
        heat: 0.0,
        uid: None,
    }
}

/// the words as an echo reads them: no `/me `, no `@parent ` a reply puts in front.
pub(crate) fn bare(t: &str) -> &str {
    let t = t.trim();
    let t = t.strip_prefix("/me ").map_or(t, str::trim_start);
    match t.strip_prefix('@').and_then(|r| r.split_once(' ')) {
        Some((_, rest)) => rest.trim_start(),
        None => t,
    }
}

/// a place a line of yours may still be waiting: row `.0`, and `.1` = its feed when the row
/// is a send to several (None = the row is a single send).
type Slot = (usize, Option<usize>);

/// every slot from row `from` on.
fn slots(ch: &Channel, from: usize) -> impl Iterator<Item = Slot> + '_ {
    ch.messages
        .iter()
        .enumerate()
        .skip(from)
        .flat_map(|(i, m)| {
            let n = m.extra.send_legs.len();
            (n == 0)
                .then_some((i, None))
                .into_iter()
                .chain((0..n).map(move |k| (i, Some(k))))
        })
}

fn mark_of(m: &Message, k: Option<usize>) -> Option<&SendMark> {
    match k {
        None => m.extra.send.as_ref(),
        Some(k) => m.extra.send_legs[k].mark.as_ref(),
    }
}

fn set_mark(m: &mut Message, k: Option<usize>, mark: SendMark) {
    match k {
        None => m.extra.send = Some(mark),
        Some(k) => {
            m.extra.send_legs[k].mark = Some(mark);
            fan::refresh(m);
        }
    }
}

fn room_of(m: &Message, k: Option<usize>) -> (Platform, &str) {
    match k {
        None => (m.platform, m.extra.channel.as_str()),
        Some(k) => (
            m.extra.send_legs[k].platform,
            m.extra.send_legs[k].channel.as_str(),
        ),
    }
}

fn open(m: &Message, k: Option<usize>) -> bool {
    matches!(
        mark_of(m, k),
        Some(SendMark::Pending | SendMark::Held | SendMark::Unconfirmed)
    )
}

fn pending(m: &Message, k: Option<usize>) -> bool {
    mark_of(m, k) == Some(&SendMark::Pending)
}

/// the slot an echo of yours (`platform`, `channel`, `text`) settles: the one with the same
/// words, else the oldest still open in that room. a refused one never is.
pub(crate) fn claim(ch: &Channel, platform: Platform, channel: &str, text: &str) -> Option<Slot> {
    let from = ch.messages.len().saturating_sub(WINDOW);
    let rows = || {
        slots(ch, from).filter(|&(i, k)| {
            let m = &ch.messages[i];
            let (p, c) = room_of(m, k);
            open(m, k) && p == platform && c.eq_ignore_ascii_case(channel)
        })
    };
    let want = bare(text);
    rows()
        .find(|&(i, _)| {
            let t = &ch.messages[i].text;
            bare(t) == want || t.trim() == text.trim()
        })
        .or_else(|| rows().next())
}

/// your own line came back from a feed: it settles the stand-in (or the feed's leg of the one
/// row a send to several made) typed a moment ago. `Some` = nothing of yours was waiting for it.
pub(crate) fn settle(ch: &mut Channel, msg: Message) -> Option<Message> {
    let chan = msg.extra.channel.clone();
    let Some((i, k)) = claim(ch, msg.platform, &chan, &msg.text) else {
        return Some(msg);
    };
    // the echo keeps the stand-in's stripe
    let stripe = ch.messages[i].extra.stripe;
    match k {
        None => {
            let mut msg = msg;
            heatsync_core::sendfold::took(ch.messages[i].extra.sent.take(), &mut msg);
            keep_picks(&ch.messages[i], &mut msg);
            keep_context(&ch.messages[i], &mut msg);
            ch.messages[i] = msg;
        }
        Some(k) => fan::land(&mut ch.messages[i], k, msg),
    }
    ch.messages[i].extra.stripe = stripe;
    None
}

/// the echo of a line of yours names a twitch emote by its id, always the 2.0 picture; the stand-in drew the same
/// word from the room's list, which holds another size of it. A different address is a different picture to the
/// loader: the stand-in's was drawn, the echo's was not fetched yet, and the emote went back to its word until
/// it landed. An echo's ref that is the list's emote of that word, the same picture, takes the list's address.
pub(crate) fn like_the_list(
    list: &heatsync_core::emote::EmoteSet,
    refs: &mut [heatsync_core::emote::Emote],
) {
    for e in refs {
        if let Some(c) = list.get(&e.name) {
            if c.url != e.url
                && heatsync_core::emote::picture_of(&c.url)
                    == heatsync_core::emote::picture_of(&e.url)
            {
                e.url.clone_from(&c.url);
            }
        }
    }
}

/// the line a reply of yours answers stays on its row when the echo takes the stand-in's place: the stand-in drew
/// it, and an echo that does not carry what was said (twitch names who, not always what) would take a line from the
/// row as it lands.
pub(crate) fn keep_context(stand_in: &Message, echo: &mut Message) {
    if echo.reply_to.is_none() {
        echo.reply_to.clone_from(&stand_in.reply_to);
    }
    if echo.reply_to.is_some() && echo.extra.reply_text.is_empty() {
        echo.extra.reply_text.clone_from(&stand_in.extra.reply_text);
    }
}

/// the emotes picked in a line you sent stay on it when its echo takes the stand-in's place: the
/// stand-in drew them, and the echo alone would not know them until heatsync told it (a ticket's answer,
/// your emotes read again). a pick never replaces what the line itself carries.
pub(crate) fn keep_picks(stand_in: &Message, echo: &mut Message) {
    let Some(set) = stand_in
        .emotes
        .as_deref()
        .and_then(|picked| echo.refs().with_picks_of(picked))
    else {
        return;
    };
    echo.emotes = Some(std::sync::Arc::new(set));
}

/// the oldest stand-in still pending on `platform` in `channel` (a tab can read two channels of one platform:
/// the answer belongs to the one it names). no channel named = any channel of that platform.
fn oldest_pending(ch: &Channel, platform: Platform, channel: &str) -> Option<Slot> {
    let from = ch.messages.len().saturating_sub(WINDOW);
    slots(ch, from).find(|&(i, k)| {
        let (p, c) = room_of(&ch.messages[i], k);
        pending(&ch.messages[i], k)
            && p == platform
            && (channel.is_empty() || c.eq_ignore_ascii_case(channel))
    })
}

/// the room turned a send down: the oldest stand-in still pending there says why.
/// the words of that line come back (they may belong in the box again); none = there was no
/// such stand-in (the caller says it some other way).
pub(crate) fn refuse(
    ch: &mut Channel,
    platform: Platform,
    channel: &str,
    why: &str,
) -> Option<String> {
    let (i, k) = oldest_pending(ch, platform, channel)?;
    let m = &mut ch.messages[i];
    set_mark(m, k, SendMark::Refused(why.to_string()));
    Some(m.text.clone())
}

/// the server turned down a line it relays (kick, youtube) and did not say which: the oldest stand-in
/// still pending for one of those rooms says why. its room and words come back (the words may belong
/// in the box again); none = nothing of that kind was pending in this tab.
pub(crate) fn refuse_relayed(ch: &mut Channel, why: &str) -> Option<(Platform, String, String)> {
    let from = ch.messages.len().saturating_sub(WINDOW);
    let (i, k) = slots(ch, from).find(|&(i, k)| {
        pending(&ch.messages[i], k) && room_of(&ch.messages[i], k).0 != Platform::Twitch
    })?;
    let (p, c) = room_of(&ch.messages[i], k);
    let room = (p, c.to_string());
    let m = &mut ch.messages[i];
    set_mark(m, k, SendMark::Refused(why.to_string()));
    Some((room.0, room.1, m.text.clone()))
}

/// automod is holding a line of yours: the oldest stand-in still pending on `platform` says so
/// and stays, open, for the room's echo to settle if a mod lets it through. unlike a refusal
/// the words do not go back to the box: the line may still post, and sending it again would
/// post it twice. false = there was no such stand-in.
pub(crate) fn hold(ch: &mut Channel, platform: Platform, channel: &str) -> bool {
    let Some((i, k)) = oldest_pending(ch, platform, channel) else {
        return false;
    };
    set_mark(&mut ch.messages[i], k, SendMark::Held);
    true
}

/// would this echo settle a line automod was holding? asked before `settle`, which takes the
/// mark away: it is how "a mod let it through" is known.
pub(crate) fn held_for(ch: &Channel, platform: Platform, channel: &str, text: &str) -> bool {
    claim(ch, platform, channel, text)
        .is_some_and(|(i, k)| mark_of(&ch.messages[i], k) == Some(&SendMark::Held))
}

/// a line of yours the room turned down after its stand-in was gone (it timed out first): the words as a
/// red ✗ row all the same, so a refusal is never a bare note.
pub(crate) fn refused_row(
    platform: Platform,
    channel: &str,
    user: &str,
    text: &str,
    why: &str,
    now: u64,
) -> Message {
    let mut m = stand_in(platform, channel, user, text, now);
    m.extra.send = Some(SendMark::Refused(why.to_string()));
    m
}

/// alt-enter: the legs of the newest line that was turned down, to be sent again. one leg per
/// room, the newest: an older ✗ row of the same words stays, so a line is never posted twice
/// to one room. a leg whose platform is in `skip` (no linked account) is left alone. a single
/// send's ✗ row is taken out of the tab (its next send puts a fresh stand-in); a feed of a
/// several-feed row stays in its row, out again (`absorb` takes the stand-in the send adds), and
/// comes back as a one-leg row to say which. the rows come back whole, to be put back if a leg
/// cannot go.
pub(crate) fn redo(
    ch: &mut Channel,
    skip: &std::collections::HashSet<Platform>,
    now: u64,
) -> Vec<Message> {
    let from = ch.messages.len().saturating_sub(WINDOW);
    let refused = |m: &Message, k: Option<usize>| {
        matches!(mark_of(m, k), Some(SendMark::Refused(_))) && !skip.contains(&room_of(m, k).0)
    };
    let Some(words) = slots(ch, from)
        .filter(|&(i, k)| refused(&ch.messages[i], k))
        .last()
        .map(|(i, _)| ch.messages[i].text.trim().to_string())
    else {
        return Vec::new();
    };
    let mut seen: Vec<(Platform, String)> = Vec::new();
    let mut take: Vec<Slot> = Vec::new();
    let mut all: Vec<Slot> = slots(ch, from).collect();
    all.reverse();
    for (i, k) in all {
        let m = &ch.messages[i];
        if !(refused(m, k) && m.text.trim() == words) {
            continue;
        }
        let (p, c) = room_of(m, k);
        let room = (p, c.to_ascii_lowercase());
        if seen.contains(&room) {
            continue;
        }
        seen.push(room);
        take.push((i, k));
    }
    // newest row first, so a removal never moves one still to come
    let mut out = Vec::new();
    for (i, k) in take {
        match k {
            None => {
                if let Some(gone) = ch.remove_line(i) {
                    out.push(gone);
                }
            }
            Some(k) => {
                let row = &mut ch.messages[i];
                let mut leg = row.clone();
                leg.extra.send_legs = vec![row.extra.send_legs[k].clone()];
                let (p, c, u) = {
                    let l = &row.extra.send_legs[k];
                    (l.platform, l.channel.clone(), l.user.clone())
                };
                (leg.platform, leg.extra.channel, leg.user) = (p, c, u);
                leg.id = None;
                row.extra.send_legs[k].mark = Some(SendMark::Pending);
                row.extra.ts = now;
                fan::refresh(row);
                out.push(leg);
            }
        }
    }
    out.reverse();
    out
}

/// the send of a leg `redo` kept in its row went out: the stand-in that send put at the live end
/// is not a second row, it goes.
pub(crate) fn absorb(ch: &mut Channel, leg: &Message) {
    let same = ch.messages.back().is_some_and(|m| {
        m.extra.send == Some(SendMark::Pending)
            && m.extra.send_legs.is_empty()
            && m.platform == leg.platform
            && m.text.trim() == leg.text.trim()
    });
    if same {
        ch.remove_line(ch.messages.len() - 1);
    }
}

/// a leg `redo` kept in its row could not go: it says what it said before.
pub(crate) fn restore(ch: &mut Channel, leg: &Message) {
    let Some(l) = leg.extra.send_legs.first() else {
        return;
    };
    let from = ch.messages.len().saturating_sub(WINDOW);
    let Some((i, k)) = slots(ch, from).find(|&(i, k)| {
        k.is_some()
            && pending(&ch.messages[i], k)
            && ch.messages[i].text.trim() == leg.text.trim()
            && room_of(&ch.messages[i], k) == (l.platform, l.channel.as_str())
    }) else {
        return;
    };
    if let Some(mark) = l.mark.clone() {
        set_mark(&mut ch.messages[i], k, mark);
    }
}

/// pending sends past the timeout become unconfirmed; a line automod held this long was
/// not posted (twitch says nothing; the row only claims what we know). true when any changed.
pub(crate) fn lapse(ch: &mut Channel, now: u64) -> bool {
    let from = ch.messages.len().saturating_sub(WINDOW);
    let mut any = false;
    for m in ch.messages.iter_mut().skip(from) {
        let age = now.saturating_sub(m.extra.ts);
        if age >= HOLD_SECS {
            let denied = || SendMark::Refused(tr("send.held_lapsed").into());
            if m.extra.send == Some(SendMark::Held) {
                m.extra.send = Some(denied());
                any = true;
            }
            let mut fanned = false;
            for l in m.extra.send_legs.iter_mut() {
                if l.mark == Some(SendMark::Held) {
                    l.mark = Some(denied());
                    fanned = true;
                }
            }
            if fanned {
                fan::refresh(m);
                any = true;
            }
        }
        if age < TIMEOUT_SECS {
            continue;
        }
        if m.extra.send == Some(SendMark::Pending) {
            m.extra.send = Some(SendMark::Unconfirmed);
            any = true;
        }
        let mut fanned = false;
        for l in m.extra.send_legs.iter_mut() {
            if l.mark == Some(SendMark::Pending) {
                l.mark = Some(SendMark::Unconfirmed);
                fanned = true;
            }
        }
        if fanned {
            fan::refresh(m);
            any = true;
        }
    }
    any
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stand_in_carrying_the_send_id_takes_a_copy_that_names_it_at_any_distance() {
        let mut ch = Channel::new("x", Platform::Twitch, 100);
        let mut row = stand_in(Platform::Twitch, "x", "me", "hi", 1);
        row.extra.sent.as_mut().unwrap().id = "tui-1".into();
        ch.system(row);
        // a youtube poll line an hour later, tagged by the poller, with different words' time
        let mut copy = stand_in(Platform::Youtube, "x", "me", "hi", 3600);
        (copy.extra.send, copy.extra.sent) = (None, None);
        copy.extra.sid = "tui-1".into();
        assert!(ch.meet(copy).is_none(), "folded into the stand-in's row");
        assert_eq!(ch.messages.len(), 1);
        let legs = &ch.messages[0].extra.sent.as_ref().unwrap().legs;
        assert_eq!(legs, &[Platform::Youtube]);
    }

    #[test]
    fn a_minted_send_id_is_one_the_server_takes_and_never_repeats() {
        let (a, b) = (mint(), mint());
        assert_ne!(a, b);
        for id in [&a, &b] {
            assert!((1..=64).contains(&id.len()), "{id}");
            assert!(
                id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-'),
                "{id}"
            );
        }
    }

    fn tab() -> Channel {
        Channel::new("x_7", Platform::Twitch, 100)
    }

    fn sent(ch: &mut Channel, text: &str, at: u64) {
        ch.system(stand_in(Platform::Twitch, "x_7", "me", text, at));
    }

    fn marks(ch: &Channel) -> Vec<Option<SendMark>> {
        ch.messages.iter().map(|m| m.extra.send.clone()).collect()
    }

    #[test]
    fn an_echo_settles_the_stand_in_with_its_words_not_just_the_oldest() {
        let mut ch = tab();
        sent(&mut ch, "first", 0);
        sent(&mut ch, "second", 1);
        assert_eq!(
            claim(&ch, Platform::Twitch, "X_7", "second"),
            Some((1, None))
        );
        assert_eq!(
            claim(&ch, Platform::Twitch, "x_7", "@bob second"),
            Some((1, None))
        );
        assert_eq!(
            claim(&ch, Platform::Twitch, "x_7", "/me second"),
            Some((1, None))
        );
    }

    #[test]
    fn an_echo_with_other_words_settles_the_oldest_and_a_stranger_room_settles_nothing() {
        let mut ch = tab();
        sent(&mut ch, "hi [emote:1:KEKW]", 0);
        assert_eq!(
            claim(&ch, Platform::Twitch, "x_7", "hi KEKW"),
            Some((0, None))
        );
        assert_eq!(claim(&ch, Platform::Kick, "x_7", "hi"), None);
        assert_eq!(claim(&ch, Platform::Twitch, "other", "hi"), None);
    }

    #[test]
    fn a_refused_line_stays_refused_and_is_never_claimed() {
        let mut ch = tab();
        sent(&mut ch, "hello", 0);
        assert_eq!(
            refuse(&mut ch, Platform::Twitch, "x_7", "slow mode: wait 30s").as_deref(),
            Some("hello")
        );
        assert_eq!(
            marks(&ch),
            vec![Some(SendMark::Refused("slow mode: wait 30s".into()))]
        );
        assert_eq!(claim(&ch, Platform::Twitch, "x_7", "hello"), None);
        assert!(
            refuse(&mut ch, Platform::Twitch, "x_7", "again").is_none(),
            "nothing pending is left"
        );
    }

    #[test]
    fn a_relayed_refusal_finds_the_kick_or_youtube_stand_in_by_its_own_room() {
        let mut ch = tab();
        ch.system(stand_in(Platform::Twitch, "x_7", "me", "to twitch", 0));
        ch.system(stand_in(Platform::Kick, "ex_p5", "me", "to kick", 1));
        let got = refuse_relayed(&mut ch, "slow mode");
        assert_eq!(
            got,
            Some((Platform::Kick, "ex_p5".into(), "to kick".into())),
            "twitch is not relayed: the kick line is the one"
        );
        assert_eq!(
            marks(&ch),
            vec![
                Some(SendMark::Pending),
                Some(SendMark::Refused("slow mode".into()))
            ]
        );
        assert!(refuse_relayed(&mut ch, "again").is_none());
    }

    #[test]
    fn redo_takes_the_newest_refused_lines_legs_and_only_those() {
        let none = std::collections::HashSet::new();
        let mut ch = tab();
        let row = |p, t: &str| stand_in(p, "x_7", "me", t, 0);
        ch.system(row(Platform::Twitch, "old"));
        ch.system(row(Platform::Kick, "old"));
        ch.system(row(Platform::Twitch, "new"));
        ch.system(row(Platform::Kick, "new"));
        ch.system(row(Platform::Youtube, "new"));
        for m in ch.messages.iter_mut() {
            m.extra.send = Some(SendMark::Refused("no".into()));
        }
        // the echo of the youtube leg landed: that leg is not refused
        ch.messages[4].extra.send = None;
        let got = redo(&mut ch, &none, 0);
        let mut who: Vec<_> = got.iter().map(|g| (g.platform, g.text.as_str())).collect();
        who.sort_by_key(|g| g.0.id());
        assert_eq!(who, [(Platform::Kick, "new"), (Platform::Twitch, "new")]);
        assert_eq!(
            ch.messages.len(),
            3,
            "the old line's rows and the settled one stay"
        );
        // nothing refused newer: the older line is next, and then nothing
        assert_eq!(redo(&mut ch, &none, 0).len(), 2);
        assert!(redo(&mut ch, &none, 0).is_empty());
    }

    #[test]
    fn redo_sends_one_leg_per_room_and_leaves_an_older_refusal_of_the_same_words() {
        let mut ch = tab();
        for _ in 0..2 {
            ch.system(stand_in(Platform::Twitch, "x_7", "me", "hi", 0));
        }
        for m in ch.messages.iter_mut() {
            m.extra.send = Some(SendMark::Refused("slow mode".into()));
        }
        ch.messages[0].text = "hi ".into();
        let got = redo(&mut ch, &Default::default(), 0);
        assert_eq!(got.len(), 1, "one post, not two");
        assert_eq!(got[0].text, "hi", "the newest");
        assert_eq!(ch.messages.len(), 1);
        assert_eq!(ch.messages[0].text, "hi ", "the older x row stays");
    }

    #[test]
    fn redo_leaves_a_leg_with_no_linked_account_alone() {
        let mut ch = tab();
        ch.system(stand_in(Platform::Kick, "x_7", "me", "hi", 0));
        ch.messages[0].extra.send = Some(SendMark::Refused("log in".into()));
        let skip = [Platform::Kick].into_iter().collect();
        assert!(redo(&mut ch, &skip, 0).is_empty());
        assert_eq!(ch.messages.len(), 1);
    }

    #[test]
    fn a_silent_send_says_so_after_the_timeout_and_a_late_echo_still_settles_it() {
        let mut ch = tab();
        sent(&mut ch, "hello", 100);
        assert!(!lapse(&mut ch, 100 + TIMEOUT_SECS - 1));
        assert!(lapse(&mut ch, 100 + TIMEOUT_SECS));
        assert_eq!(marks(&ch), vec![Some(SendMark::Unconfirmed)]);
        assert!(!lapse(&mut ch, 999), "told once");
        assert_eq!(
            claim(&ch, Platform::Twitch, "x_7", "hello"),
            Some((0, None))
        );
    }
}
