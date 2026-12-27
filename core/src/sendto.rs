//! where a line typed in a tab goes, and how long it may be: the site's rules, one for every app
//! (`shared/send-targets.vectors.json` and `shared/send-limits.vectors.json`, run by
//! `core/tests/send_targets_vectors.rs` and `core/tests/send_limits_vectors.rs`).
//!
//! a tab sends to ONE channel until you choose more. nothing chosen = the first joined platform's first
//! channel (its primary) that is live and you can send on, else the first you can send on (a tab opened
//! for a live kick stream whose twitch namesake is offline talks to kick). a live extra channel never
//! takes the default from its platform's primary, and a choice is never overridden by live. a reply goes
//! where the line it answers came from: ALONE when that platform has several channels in the tab (a copy
//! to a sibling channel is a double post), otherwise also, beside the legs chosen, unless you can't send
//! there and another joined leg you can send on is left (then the tab sends where it would anyway and
//! the line opens with the author's @name). a line never goes nowhere.
//!
//! a leg is a channel, not a platform: a tab's primaries keep their platform name as their id
//! (`twitch`), an extra channel is its leg key (`twitch:f_one1`). every rule runs on those ids; the
//! order is the tab's own (twitch, kick, youtube, then the extras as written). `skip` names a platform
//! (every leg of it sits out) or one leg; `live` and `reply` name legs.

use crate::Platform;
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use unicode_segmentation::UnicodeSegmentation;

/// the three platform names, a primary's id and the order the primaries come in.
pub const ORDER: [&str; 3] = ["twitch", "kick", "youtube"];

/// kick takes 500 grapheme clusters AND 2048 utf-8 bytes (docs.kick.com/apis/chat).
const KICK_BYTES: usize = 2048;

/// what a line costs against `p`'s cap, in that cap's own units (`send-limits`): twitch and youtube
/// count characters; kick counts grapheme clusters, its byte ceiling folded in as bytes * 500 / 2048
/// rounded up, so `cost > p.max_chars()` means too long for either reason. the text is the trimmed line.
pub fn cost(p: Platform, text: &str) -> usize {
    if p != Platform::Kick {
        return text.chars().count();
    }
    let (g, bytes) = (text.graphemes(true).count(), text.len());
    g.max(kick_bytes_cost(bytes))
}

fn kick_bytes_cost(bytes: usize) -> usize {
    (bytes * Platform::Kick.max_chars()).div_ceil(KICK_BYTES)
}

/// is the line too long for `p`?
pub fn too_long(p: Platform, text: &str) -> bool {
    cost(p, text) > p.max_chars()
}

/// youtube has no reply threading, so the youtube copy of an answer opens with the `@name` it answers (the
/// extension's `ytReplyText`, the desktop app's `yt_reply_text`). `author` is the name as the row shows it, with or
/// without its `@` (a youtube chatter's name already has one). left alone when the line already opens with the
/// name, when there is no name, and when the name would push the line past youtube's cap. a `/me` line keeps its
/// `/me` in front: the name goes into the action.
pub fn yt_reply_text(text: &str, author: &str) -> String {
    let author = author.trim().trim_start_matches('@');
    if author.is_empty() {
        return text.to_string();
    }
    let (lead, body) = match text.strip_prefix("/me ") {
        Some(rest) => ("/me ", rest),
        None => ("", text),
    };
    let head = format!("@{author}");
    let t = body.trim_start();
    let already = t
        .get(..head.len())
        .is_some_and(|h| h.eq_ignore_ascii_case(&head))
        && t[head.len()..]
            .chars()
            .next()
            .is_none_or(char::is_whitespace);
    let with = format!("{head} {body}");
    if already || too_long(Platform::Youtube, with.trim()) {
        text.to_string()
    } else {
        format!("{lead}{with}")
    }
}

/// where, in characters, a line first goes past what the tightest of `legs` takes: everything from
/// there on is too long. `None` = it all fits. no feed counts as the common 500.
pub fn over_at(text: &str, legs: &[Platform]) -> Option<usize> {
    let legs = if legs.is_empty() {
        &[Platform::Twitch][..]
    } else {
        legs
    };
    let (mut chars, mut bytes, mut graphemes) = (0, 0, 0);
    for g in text.graphemes(true) {
        let n = g.chars().count();
        chars += n;
        bytes += g.len();
        graphemes += 1;
        let past = legs.iter().any(|p| {
            let cost = if *p == Platform::Kick {
                graphemes.max(kick_bytes_cost(bytes))
            } else {
                chars
            };
            cost > p.max_chars()
        });
        if past {
            return Some(chars - n);
        }
    }
    None
}

/// one source of a tab as the send rule names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Leg<'a> {
    /// a primary's platform (`twitch`), an extra's leg key (`twitch:f_one1`).
    pub id: String,
    pub platform: Platform,
    pub name: &'a str,
}

/// `platform:name` as two legs are compared: logins lowercased, a youtube handle lowercased with its
/// `@`, a youtube channel or video id exactly as it is.
pub fn leg_key(platform: Platform, name: &str) -> String {
    let n = name.trim();
    // a youtube video or channel id is case sensitive; only a handle and the other platforms' logins fold
    let n = if platform == Platform::Youtube && !n.starts_with('@') {
        n.to_string()
    } else {
        n.to_lowercase()
    };
    format!("{}:{n}", platform.id())
}

/// the id of the leg of `legs` a line from (platform, room) came from; a line that names no room is the
/// platform's first leg.
pub fn leg_of<'a>(legs: &'a [Leg], from: (Platform, &str)) -> Option<&'a str> {
    let (platform, room) = from;
    let mut of_platform = legs.iter().filter(|l| l.platform == platform);
    if room.is_empty() {
        return of_platform.next().map(|l| l.id.as_str());
    }
    of_platform
        .find(|l| l.name.eq_ignore_ascii_case(room))
        .map(|l| l.id.as_str())
}

/// the platform a leg id belongs to (`twitch:f_one1` -> `twitch`).
pub fn platform_of(id: &str) -> &str {
    id.split(':').next().unwrap_or(id)
}

/// the tab's joined legs in the tab's order: the primaries (twitch, kick, youtube), then the extras as written.
fn joined_of<'a>(linked: &[&'a str]) -> Vec<&'a str> {
    let mut out: Vec<&str> = ORDER
        .into_iter()
        .filter_map(|p| linked.iter().copied().find(|l| *l == p))
        .collect();
    for k in linked {
        if k.contains(':') && !out.contains(k) {
            out.push(k);
        }
    }
    out
}

/// a platform in `skip` is every leg of it; a leg id is that leg alone.
fn skipped(skip: &[&str], id: &str) -> bool {
    skip.contains(&id) || (id.contains(':') && skip.contains(&platform_of(id)))
}

/// the one leg an untouched tab sends to: a platform's first channel (its primary) that is live and
/// sendable, else sendable, else any channel you can send on, else the first joined. an extra never
/// outranks its own platform's first channel, live or not: where an untouched tab sends is the channel
/// it opened on.
fn default_leg<'a>(joined: &[&'a str], skip: &[&str], live: &[&str]) -> &'a str {
    let heads: Vec<&str> = joined
        .iter()
        .enumerate()
        .filter(|(i, p)| joined.iter().position(|q| platform_of(q) == platform_of(p)) == Some(*i))
        .map(|(_, p)| *p)
        .collect();
    heads
        .iter()
        .find(|p| !skipped(skip, p) && live.contains(p))
        .or_else(|| heads.iter().find(|p| !skipped(skip, p)))
        .or_else(|| joined.iter().find(|p| !skipped(skip, p)))
        .or(joined.first())
        .copied()
        .unwrap_or("")
}

/// the joined leg a reply also goes to: the leg of the line it answers. not when you can't send there
/// and another joined leg you can send on is left (a reply to a kick line while signed out of kick): the
/// answered leg steps aside, the tab sends where it would anyway, and the line carries the author as an
/// @name. with no other leg you can send on it stays, so it says how to link.
pub fn answered<'a>(joined: &[&'a str], skip: &[&str], reply: Option<&str>) -> Option<&'a str> {
    let p = joined.iter().copied().find(|l| Some(*l) == reply)?;
    (!skipped(skip, p) || !joined.iter().any(|l| *l != p && !skipped(skip, l))).then_some(p)
}

/// the one leg a reply goes to ALONE: the answered leg, when its platform has more than one channel in
/// the tab (and the reply can go there at all). a tab with one channel per platform has none: its reply
/// also goes to the legs chosen.
pub fn reply_alone<'a>(joined: &[&'a str], skip: &[&str], reply: Option<&str>) -> Option<&'a str> {
    answered(joined, skip, reply).filter(|p| {
        joined
            .iter()
            .filter(|l| platform_of(l) == platform_of(p))
            .count()
            > 1
    })
}

/// what a tab says about each leg: true = chosen; false and absent are the same (not chosen).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Targets(BTreeMap<String, bool>);

impl Targets {
    /// the entry's `sendTargets`; anything that isn't an object of booleans is read as untouched.
    pub fn from_value(v: Option<&Value>) -> Targets {
        let mut t = Targets::default();
        if let Some(o) = v.and_then(Value::as_object) {
            for (k, v) in o {
                if let Some(b) = v.as_bool().filter(|_| ORDER.contains(&platform_of(k))) {
                    t.0.insert(k.clone(), b);
                }
            }
        }
        t
    }

    /// written onto an entry's `sendTargets`: the legs this holds change, any other key stays. an
    /// untouched tab writes nothing.
    pub fn write(&self, entry: &mut Map<String, Value>) {
        if self.0.is_empty() {
            return;
        }
        let mut o = entry
            .get("sendTargets")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        for (k, b) in &self.0 {
            o.insert(k.clone(), Value::Bool(*b));
        }
        entry.insert("sendTargets".into(), Value::Object(o));
    }

    fn on(&self, id: &str) -> bool {
        self.0.get(id) == Some(&true)
    }

    /// has the person chosen anything in this tab?
    pub fn chosen(&self) -> bool {
        self.0.values().any(|b| *b)
    }

    /// the legs a send reaches, in the tab's order. `linked` = the tab's legs; `skip` = legs (or whole
    /// platforms) known not to take a send from this account; `live` = legs whose stream is live now
    /// (empty = unknown: the order alone decides); `reply` = the leg of the line being answered.
    pub fn resolve(
        &self,
        linked: &[&str],
        skip: &[&str],
        live: &[&str],
        reply: Option<&str>,
    ) -> Vec<String> {
        let joined = joined_of(linked);
        if joined.is_empty() {
            return Vec::new();
        }
        let mut on: Vec<&str> = joined.iter().copied().filter(|p| self.on(p)).collect();
        // a chosen leg you can't send on sits out while another chosen one carries the line
        let able: Vec<&str> = on.iter().copied().filter(|p| !skipped(skip, p)).collect();
        if !able.is_empty() {
            on = able;
        }
        let answer = answered(&joined, skip, reply);
        if let Some(alone) = reply_alone(&joined, skip, reply) {
            on = vec![alone];
        } else if on.is_empty() {
            on.push(answer.unwrap_or_else(|| default_leg(&joined, skip, live)));
        } else if let Some(r) = answer.filter(|r| !on.contains(r)) {
            on.push(r);
        }
        joined
            .into_iter()
            .filter(|p| on.contains(p))
            .map(str::to_owned)
            .collect()
    }

    /// one leg switched: every joined leg is written out from what the tab resolves to now, or from its
    /// own choice when it has one, so what you saw is what is kept. `None` = refused: not joined, or it
    /// would switch the last leg off.
    pub fn toggled(
        &self,
        linked: &[&str],
        skip: &[&str],
        live: &[&str],
        leg: &str,
        on: bool,
    ) -> Option<Targets> {
        if !linked.contains(&leg) {
            return None;
        }
        let joined = joined_of(linked);
        let now = (!self.chosen()).then(|| self.resolve(linked, skip, live, None));
        let next: BTreeMap<String, bool> = joined
            .iter()
            .map(|p| {
                let is = if *p == leg {
                    on
                } else {
                    now.as_ref()
                        .map_or_else(|| self.on(p), |n| n.iter().any(|x| x == p))
                };
                ((*p).to_owned(), is)
            })
            .collect();
        next.values().any(|b| *b).then_some(Targets(next))
    }

    /// the tab sending to this one leg and no other (what stepping to it chooses).
    pub fn only(linked: &[&str], leg: &str) -> Targets {
        Targets(
            joined_of(linked)
                .into_iter()
                .map(|p| (p.to_owned(), p == leg))
                .collect(),
        )
    }

    /// the leg the target key steps to: the next joined leg after the one the line goes to now, in the
    /// tab's order, wrapping, passing over a leg that sits out. `None` when there are fewer than two
    /// legs, or nothing else can carry it.
    pub fn next_leg(&self, linked: &[&str], skip: &[&str], live: &[&str]) -> Option<String> {
        let joined = joined_of(linked);
        if joined.len() < 2 {
            return None;
        }
        let now = self.resolve(linked, skip, live, None);
        let from = joined
            .iter()
            .position(|p| now.iter().any(|n| n == p))
            .unwrap_or(0);
        (1..=joined.len())
            .map(|i| joined[(from + i) % joined.len()])
            .find(|id| !skipped(skip, id))
            .filter(|id| *id != joined[from])
            .map(str::to_owned)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Platform::{Kick, Twitch, Youtube};

    fn ids(v: Vec<String>) -> Vec<String> {
        v
    }

    #[test]
    fn a_youtube_answer_opens_with_the_name_it_answers_once_and_only_when_it_fits() {
        // a youtube chatter's name comes with its @, a twitch login without: one @ either way
        assert_eq!(yt_reply_text("gg", "@Bob"), "@Bob gg");
        assert_eq!(yt_reply_text("gg", "bob"), "@bob gg");
        assert_eq!(yt_reply_text("/me waves", "@Bob"), "/me @Bob waves");
        // already opening with the name (any case, then a space or nothing) it is left alone
        assert_eq!(yt_reply_text("@bob gg", "@Bob"), "@bob gg");
        assert_eq!(yt_reply_text("@Bob", "@Bob"), "@Bob");
        assert_eq!(yt_reply_text("@bobby gg", "@Bob"), "@Bob @bobby gg");
        assert_eq!(yt_reply_text("gg", ""), "gg");
        assert_eq!(yt_reply_text("gg", "@"), "gg");
        // the name must not push the line past youtube's 200
        let full = "a".repeat(200);
        assert_eq!(yt_reply_text(&full, "@Bob"), full);
        let snug = "a".repeat(195);
        assert_eq!(yt_reply_text(&snug, "@Bob").chars().count(), 200);
    }

    #[test]
    fn an_untouched_tab_sends_to_one_channel() {
        let t = Targets::default();
        assert_eq!(
            ids(t.resolve(&["twitch", "kick"], &[], &[], None)),
            ["twitch"]
        );
        assert_eq!(
            ids(t.resolve(&["twitch", "kick"], &[], &["kick"], None)),
            ["kick"]
        );
    }

    #[test]
    fn a_leg_flips_on_and_off_and_the_last_one_cannot_go() {
        let l = ["twitch", "kick", "youtube"];
        let t = Targets::default()
            .toggled(&l, &[], &[], "kick", true)
            .unwrap();
        assert_eq!(t.resolve(&l, &[], &[], None), ["twitch", "kick"]);
        let t = t.toggled(&l, &[], &[], "twitch", false).unwrap();
        assert_eq!(t.resolve(&l, &[], &[], None), ["kick"]);
        assert_eq!(
            t.toggled(&l, &[], &[], "kick", false),
            None,
            "never the last one out"
        );
        assert_eq!(
            Targets::default().toggled(&["twitch"], &[], &[], "kick", true),
            None
        );
    }

    #[test]
    fn the_step_goes_leg_by_leg_and_wraps() {
        let l = ["twitch", "kick"];
        let t = Targets::default();
        assert_eq!(t.next_leg(&l, &[], &[]).as_deref(), Some("kick"));
        let t = Targets::only(&l, "kick");
        assert_eq!(t.next_leg(&l, &[], &[]).as_deref(), Some("twitch"));
        assert_eq!(t.next_leg(&["twitch"], &[], &[]), None);
    }

    #[test]
    fn a_reply_goes_where_the_line_came_from() {
        let t = Targets::default();
        let l = ["twitch", "kick"];
        assert_eq!(t.resolve(&l, &[], &[], Some("kick")), ["kick"]);
        let both = Targets::default()
            .toggled(&l, &[], &[], "kick", true)
            .unwrap();
        assert_eq!(both.resolve(&l, &[], &[], Some("kick")), ["twitch", "kick"]);
    }

    #[test]
    fn the_cap_counts_what_each_platform_counts() {
        assert_eq!(cost(Twitch, &"😂".repeat(500)), 500);
        assert!(!too_long(Twitch, &"a".repeat(500)));
        assert!(too_long(Twitch, &"a".repeat(501)));
        assert!(too_long(Youtube, &"a".repeat(201)));
        // a kick family emoji is one grapheme but 25 bytes
        assert_eq!(cost(Kick, &"👨‍👩‍👧‍👦".repeat(81)), 495);
        assert!(too_long(Kick, &"👨‍👩‍👧‍👦".repeat(82)));
    }

    #[test]
    fn red_starts_where_the_tightest_leg_runs_out() {
        assert_eq!(over_at(&"a".repeat(500), &[Twitch]), None);
        assert_eq!(over_at(&"a".repeat(502), &[Twitch]), Some(500));
        assert_eq!(over_at(&"a".repeat(202), &[Twitch, Youtube]), Some(200));
        assert_eq!(over_at(&"a".repeat(501), &[]), Some(500));
        // 82 families: the 82nd is the one past the byte cap, 81 families of 7 chars before it
        assert_eq!(over_at(&"👨‍👩‍👧‍👦".repeat(82), &[Kick]), Some(81 * 7));
    }
}
