//! where a line you just sent stands. typing a line puts a stand-in row in the tab
//! at once, marked pending; the line's own echo takes its place (and the mark goes),
//! a refusal turns it into the reason, and a send nobody echoed after 20 seconds says
//! so. the site, the extension and the desktop app tell the same three things.

use heatsync_core::{Channel, Extra, Message, Platform, SendMark};

/// how long a send may go unechoed before it says so (the ext's PENDING_ECHO_TIMEOUT_MS).
pub(crate) const TIMEOUT_SECS: u64 = 20;
/// a stand-in is always near the live end: look no further back than this.
const WINDOW: usize = 64;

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
            ..Extra::default()
        },
        emotes: None,
        tags: Vec::new(),
        heat: 0.0,
        uid: None,
    }
}

/// the words as an echo reads them: no `/me `, no `@parent ` a reply puts in front.
fn bare(t: &str) -> &str {
    let t = t.trim();
    let t = t.strip_prefix("/me ").map_or(t, str::trim_start);
    match t.strip_prefix('@').and_then(|r| r.split_once(' ')) {
        Some((_, rest)) => rest.trim_start(),
        None => t,
    }
}

fn open(m: &Message) -> bool {
    matches!(
        m.extra.send,
        Some(SendMark::Pending | SendMark::Unconfirmed)
    )
}

fn here(m: &Message, platform: Platform, channel: &str) -> bool {
    m.platform == platform && m.extra.channel.eq_ignore_ascii_case(channel)
}

/// the stand-in an echo of yours (`platform`, `channel`, `text`) settles: the one with
/// the same words, else the oldest still open in that room. a refused one never is.
pub(crate) fn claim(ch: &Channel, platform: Platform, channel: &str, text: &str) -> Option<usize> {
    let from = ch.messages.len().saturating_sub(WINDOW);
    let rows = || {
        ch.messages
            .iter()
            .enumerate()
            .skip(from)
            .filter(|(_, m)| open(m) && here(m, platform, channel))
    };
    let want = bare(text);
    rows()
        .find(|(_, m)| bare(&m.text) == want || m.text.trim() == text.trim())
        .or_else(|| rows().next())
        .map(|(i, _)| i)
}

/// the room turned a send down: the oldest stand-in still pending there says why.
/// the words of that line come back (they may belong in the box again); none = there was no
/// such stand-in (the caller says it some other way).
pub(crate) fn refuse(ch: &mut Channel, platform: Platform, why: &str) -> Option<String> {
    let from = ch.messages.len().saturating_sub(WINDOW);
    let m = ch
        .messages
        .iter_mut()
        .skip(from)
        .find(|m| m.extra.send == Some(SendMark::Pending) && m.platform == platform)?;
    m.extra.send = Some(SendMark::Refused(why.to_string()));
    Some(m.text.clone())
}

/// a leg that was skipped for want of a link: its stand-in goes, with no row in its place.
pub(crate) fn retire(ch: &mut Channel, platform: Platform) -> bool {
    let from = ch.messages.len().saturating_sub(WINDOW);
    let Some(i) = (from..ch.messages.len()).find(|&i| {
        let m = &ch.messages[i];
        m.extra.send == Some(SendMark::Pending) && m.platform == platform
    }) else {
        return false;
    };
    ch.messages.remove(i);
    ch.seq += 1;
    true
}

/// alt-enter: the legs of the newest line that was turned down, taken out of the tab to be sent again
/// (their ✗ rows go; each send puts a fresh stand-in). one row per room, the newest: an older ✗ row of
/// the same words stays, so a line is never posted twice to one room. a leg whose platform is in `skip`
/// (no linked account) is left alone. the rows come back whole, to be put back if a leg cannot go.
pub(crate) fn redo(
    ch: &mut Channel,
    skip: &std::collections::HashSet<Platform>,
) -> Vec<Message> {
    let from = ch.messages.len().saturating_sub(WINDOW);
    let refused = |m: &Message| {
        matches!(m.extra.send, Some(SendMark::Refused(_))) && !skip.contains(&m.platform)
    };
    let Some(words) = ch
        .messages
        .iter()
        .skip(from)
        .rev()
        .find(|m| refused(m))
        .map(|m| m.text.trim().to_string())
    else {
        return Vec::new();
    };
    let mut seen: Vec<(Platform, String)> = Vec::new();
    let mut out = Vec::new();
    for i in (from..ch.messages.len()).rev() {
        let m = &ch.messages[i];
        if !(refused(m) && m.text.trim() == words) {
            continue;
        }
        let room = (m.platform, m.extra.channel.to_ascii_lowercase());
        if seen.contains(&room) {
            continue;
        }
        seen.push(room);
        if let Some(gone) = ch.messages.remove(i) {
            out.push(gone);
        }
    }
    out.reverse();
    ch.seq += 1;
    out
}

/// pending sends past the timeout become unconfirmed. true when any changed.
pub(crate) fn lapse(ch: &mut Channel, now: u64) -> bool {
    let from = ch.messages.len().saturating_sub(WINDOW);
    let mut any = false;
    for m in ch.messages.iter_mut().skip(from) {
        if m.extra.send == Some(SendMark::Pending) && now.saturating_sub(m.extra.ts) >= TIMEOUT_SECS
        {
            m.extra.send = Some(SendMark::Unconfirmed);
            any = true;
        }
    }
    any
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab() -> Channel {
        Channel::new("xqc", Platform::Twitch, 100)
    }

    fn sent(ch: &mut Channel, text: &str, at: u64) {
        ch.system(stand_in(Platform::Twitch, "xqc", "me", text, at));
    }

    fn marks(ch: &Channel) -> Vec<Option<SendMark>> {
        ch.messages.iter().map(|m| m.extra.send.clone()).collect()
    }

    #[test]
    fn an_echo_settles_the_stand_in_with_its_words_not_just_the_oldest() {
        let mut ch = tab();
        sent(&mut ch, "first", 0);
        sent(&mut ch, "second", 1);
        assert_eq!(claim(&ch, Platform::Twitch, "XQC", "second"), Some(1));
        assert_eq!(claim(&ch, Platform::Twitch, "xqc", "@bob second"), Some(1));
        assert_eq!(claim(&ch, Platform::Twitch, "xqc", "/me second"), Some(1));
    }

    #[test]
    fn an_echo_with_other_words_settles_the_oldest_and_a_stranger_room_settles_nothing() {
        let mut ch = tab();
        sent(&mut ch, "hi [emote:1:KEKW]", 0);
        assert_eq!(claim(&ch, Platform::Twitch, "xqc", "hi KEKW"), Some(0));
        assert_eq!(claim(&ch, Platform::Kick, "xqc", "hi"), None);
        assert_eq!(claim(&ch, Platform::Twitch, "other", "hi"), None);
    }

    #[test]
    fn a_refused_line_stays_refused_and_is_never_claimed() {
        let mut ch = tab();
        sent(&mut ch, "hello", 0);
        assert_eq!(
            refuse(&mut ch, Platform::Twitch, "slow mode: wait 30s").as_deref(),
            Some("hello")
        );
        assert_eq!(
            marks(&ch),
            vec![Some(SendMark::Refused("slow mode: wait 30s".into()))]
        );
        assert_eq!(claim(&ch, Platform::Twitch, "xqc", "hello"), None);
        assert!(
            refuse(&mut ch, Platform::Twitch, "again").is_none(),
            "nothing pending is left"
        );
    }

    #[test]
    fn redo_takes_the_newest_refused_lines_legs_and_only_those() {
        let none = std::collections::HashSet::new();
        let mut ch = tab();
        let row = |p, t: &str| stand_in(p, "xqc", "me", t, 0);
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
        let got = redo(&mut ch, &none);
        let mut who: Vec<_> = got.iter().map(|g| (g.platform, g.text.as_str())).collect();
        who.sort_by_key(|g| g.0.tag());
        assert_eq!(who, [(Platform::Kick, "new"), (Platform::Twitch, "new")]);
        assert_eq!(
            ch.messages.len(),
            3,
            "the old line's rows and the settled one stay"
        );
        // nothing refused newer: the older line is next, and then nothing
        assert_eq!(redo(&mut ch, &none).len(), 2);
        assert!(redo(&mut ch, &none).is_empty());
    }

    #[test]
    fn redo_sends_one_leg_per_room_and_leaves_an_older_refusal_of_the_same_words() {
        let mut ch = tab();
        for _ in 0..2 {
            ch.system(stand_in(Platform::Twitch, "xqc", "me", "hi", 0));
        }
        for m in ch.messages.iter_mut() {
            m.extra.send = Some(SendMark::Refused("slow mode".into()));
        }
        ch.messages[0].text = "hi ".into();
        let got = redo(&mut ch, &Default::default());
        assert_eq!(got.len(), 1, "one post, not two");
        assert_eq!(got[0].text, "hi", "the newest");
        assert_eq!(ch.messages.len(), 1);
        assert_eq!(ch.messages[0].text, "hi ", "the older x row stays");
    }

    #[test]
    fn redo_leaves_a_leg_with_no_linked_account_alone() {
        let mut ch = tab();
        ch.system(stand_in(Platform::Kick, "xqc", "me", "hi", 0));
        ch.messages[0].extra.send = Some(SendMark::Refused("log in".into()));
        let skip = [Platform::Kick].into_iter().collect();
        assert!(redo(&mut ch, &skip).is_empty());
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
        assert_eq!(claim(&ch, Platform::Twitch, "xqc", "hello"), Some(0));
    }
}
