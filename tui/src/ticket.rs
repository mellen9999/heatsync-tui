//! the emote ticket on a line sent with no heatsync login (shared/emote-ticket.ts). the terminal files the
//! line's picks with heatsync.org first (`POST /api/emote-tickets`, no login, no origin) and the line goes out with
//! the number it gets back on its end, invisible: every heatsync app that reads the line looks the picks up and
//! draws them, and the sender's name carries the heatsync mark. a line with no picks files a hello instead
//! (`hello: true`), the first one each day for each name it is sent as.
//!
//! never blocks and never costs a send: the sender thread waits at most `WAIT` for the number, and a refusal, a
//! slow answer, a line with no room for it, or any trouble at all sends the line plain, exactly as it was typed.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use heatsync_core::dupe;
use heatsync_core::emote::{Emote, EmoteSet};
use heatsync_core::sendto;
use heatsync_core::Platform;
use serde_json::{json, Map, Value};

use crate::hsauth::{self, Timed, Transport};

/// how long a send waits for its number.
const WAIT: Duration = Duration::from_millis(1500);
/// the server keeps a ticket two hours: one filed less than this long ago is used again for the same picks.
const KEEP: Duration = Duration::from_secs(90 * 60);
/// a name that has said hello does not say it again for this long (the extension's "once a day").
const HELLO_EVERY: Duration = Duration::from_secs(20 * 3600);
/// what the server takes in one ticket.
const MAX_REFS: usize = 40;
const MAX_NAME: usize = 50;
const CACHE: usize = 20;

/// the picks of one line, as the server files them: `{word: {p, id, a?}}`. empty = no picks.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Tag {
    pub refs: Map<String, Value>,
}

/// the emotes of a third-party set or our own uploads that `text` names, once per word, as the law's one send
/// reads the line (`EmoteSet::ship`): a pick, the room's own, then yours, then a global. `mine` is your own
/// list (a saved emote under a private alias is filed under the picture's own name, the word the line ships).
/// platform emotes (twitch, kick) are not picks: the platform draws them itself. `picked` are the
/// pictures put in the line on purpose (heatsync's emote search found them: `found.rs`): a word that is
/// one of them is that picture, whatever the tab's set says of the name.
pub fn picks(set: &EmoteSet, picked: &[Emote], mine: &[Emote], text: &str) -> Tag {
    let mut refs = Map::new();
    for (w, e) in set.ship(text, mine, picked).refs {
        if refs.len() >= MAX_REFS || w.chars().count() > MAX_NAME || refs.contains_key(&w) {
            continue;
        }
        let p = match e.provider.as_str() {
            p @ ("7tv" | "bttv" | "ffz") => p,
            "hs" | "heatsync" | "upload" | "inventory" => "hs",
            _ => continue,
        };
        if e.id.is_empty() {
            continue;
        }
        let mut r = json!({ "p": p, "id": e.id });
        // only a known animation is claimed: the server knows the rest
        if e.animated {
            r["a"] = json!(true);
        }
        refs.insert(w, r);
    }
    Tag { refs }
}

/// `POST /api/emote-tickets`: the number the server answers with (201 `{id}`), or `None` for anything else.
pub fn mint(t: &dyn Transport, base: &str, body: &Value) -> Option<u32> {
    match t.call(
        "POST",
        &format!("{base}/api/emote-tickets"),
        None,
        Some(body),
    ) {
        Ok((201, v)) => dupe::parse_ticket_id(v.get("id")?.as_str()?),
        _ => None,
    }
}

/// what to file for a line: its picks, or a hello when this name has not said one lately, or nothing.
fn request(tag: &Tag, who: &str, hello: &HashMap<String, Instant>, now: Instant) -> Option<Value> {
    if !tag.refs.is_empty() {
        return Some(json!({ "refs": tag.refs }));
    }
    let due = hello
        .get(who)
        .is_none_or(|at| now.duration_since(*at) >= HELLO_EVERY);
    due.then(|| json!({ "refs": {}, "hello": true }))
}

/// puts tickets on the lines one sender thread posts.
pub struct Stamper {
    /// `None` = never (a pasted token, or no server to ask).
    base: Option<String>,
    t: Arc<dyn Transport>,
    /// the picks filed lately → (number, when).
    filed: HashMap<String, (u32, Instant)>,
    /// the names that have said hello → when.
    hello: HashMap<String, Instant>,
}

impl Stamper {
    /// `on` = this login was made by `login twitch|kick`: only that kind carries a ticket.
    pub fn new(on: bool) -> Stamper {
        Stamper::with(
            on.then(|| hsauth::base_url().ok()).flatten(),
            Arc::new(Timed(WAIT)),
        )
    }

    pub fn with(base: Option<String>, t: Arc<dyn Transport>) -> Stamper {
        Stamper {
            base,
            t,
            filed: HashMap::new(),
            hello: HashMap::new(),
        }
    }

    /// `text` as it goes on the wire for `who` on `platform`: with its ticket when there is one and it fits,
    /// as it is otherwise.
    pub fn stamp(
        &mut self,
        platform: Platform,
        who: &str,
        text: String,
        tag: Option<&Tag>,
    ) -> String {
        self.stamp_at(platform, who, text, tag, Instant::now())
    }

    fn stamp_at(
        &mut self,
        platform: Platform,
        who: &str,
        text: String,
        tag: Option<&Tag>,
        now: Instant,
    ) -> String {
        let (Some(base), Some(tag)) = (self.base.clone(), tag) else {
            return text;
        };
        let who = format!("{}:{}", platform.id(), who.to_lowercase());
        let Some(body) = request(tag, &who, &self.hello, now) else {
            return text;
        };
        let key = body.to_string();
        let held = self
            .filed
            .get(&key)
            .filter(|(_, at)| now.duration_since(*at) < KEEP)
            .map(|(n, _)| *n);
        let Some(n) = held.or_else(|| mint(self.t.as_ref(), &base, &body)) else {
            return text;
        };
        let ticketed = dupe::with_ticket(&text, n);
        // the platform's own limit counts the ticket too: no room for it, no ticket (and no hello said)
        if sendto::too_long(platform, &ticketed) {
            return text;
        }
        if held.is_none() {
            if self.filed.len() >= CACHE {
                if let Some(old) = self
                    .filed
                    .iter()
                    .min_by_key(|(_, (_, at))| *at)
                    .map(|(k, _)| k.clone())
                {
                    self.filed.remove(&old);
                }
            }
            self.filed.insert(key, (n, now));
        }
        // a line with picks counts as the day's hello too
        self.hello.insert(who, now);
        ticketed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hsauth::testkit::Fake;

    fn emote(name: &str, provider: &str, id: &str, animated: bool) -> Emote {
        Emote {
            name: name.into(),
            url: "u".into(),
            provider: provider.into(),
            id: id.into(),
            animated,
            zero_width: false,
            global: false,
            kind: Default::default(),
            season: None,
            pop: 0,
            real: None,
        }
    }

    fn set(list: Vec<Emote>) -> EmoteSet {
        EmoteSet::from_list(list)
    }

    fn tag(word: &str) -> Tag {
        let mut refs = Map::new();
        refs.insert(word.into(), json!({"p":"7tv","id":"x"}));
        Tag { refs }
    }

    const MINTED: u32 = 12345; // base 36: 9ix

    fn ok_fake(n: usize) -> Arc<Fake> {
        Fake::new((0..n).map(|_| Ok((201, json!({"id": "9ix"})))).collect())
    }

    fn stamper(f: &Arc<Fake>) -> Stamper {
        Stamper::with(Some("https://h.test".into()), f.clone())
    }

    #[test]
    fn picks_are_the_third_party_and_own_emotes_a_line_names_once_each() {
        let s = set(vec![
            emote("KEKW", "7tv", "AAA", true),
            emote("monkaS", "bttv", "BBB", false),
            emote("OMEGALUL", "ffz", "12", false),
            emote("mine", "heatsync", "hash1", false),
            emote("Kappa", "twitch", "25", false),
            emote("KomodoHype", "kick", "9", false),
            emote("noid", "7tv", "", false),
        ]);
        let t = picks(
            &s,
            &[],
            &[],
            "KEKW KEKW monkaS OMEGALUL mine Kappa KomodoHype noid hello",
        );
        let names: Vec<&str> = t.refs.keys().map(String::as_str).collect();
        assert_eq!(names.len(), 4, "{names:?}");
        assert_eq!(t.refs["KEKW"], json!({"p":"7tv","id":"AAA","a":true}));
        assert_eq!(t.refs["monkaS"], json!({"p":"bttv","id":"BBB"}));
        assert_eq!(t.refs["OMEGALUL"], json!({"p":"ffz","id":"12"}));
        assert_eq!(
            t.refs["mine"],
            json!({"p":"hs","id":"hash1"}),
            "our own name for our own"
        );
        assert!(picks(&s, &[], &[], "just words").refs.is_empty());
    }

    #[test]
    fn a_saved_emote_under_your_own_name_is_filed_under_the_pictures_name() {
        // `kek` is yours for KEKW: the line ships KEKW, so the gate sees a name the picture carries
        let mut mine = emote("kek", "7tv", "AAA", false);
        mine.real = Some("KEKW".into());
        let t = picks(&set(vec![]), &[], &[mine.clone()], "kek hi");
        assert_eq!(t.refs.len(), 1, "{:?}", t.refs);
        assert_eq!(t.refs["KEKW"], json!({"p":"7tv","id":"AAA"}));
        // the room's own word wins over yours (law v2): the alias is the room's emote there
        let room = set(vec![emote("kek", "bttv", "ROOM", false)]);
        let t = picks(&room, &[], &[mine], "kek hi");
        assert_eq!(t.refs["kek"], json!({"p":"bttv","id":"ROOM"}));
    }

    #[test]
    fn a_name_the_server_cannot_hold_is_never_asked_about() {
        let long = "x".repeat(51);
        let s = set(vec![emote(&long, "7tv", "A", false)]);
        assert!(picks(&s, &[], &[], &long).refs.is_empty());
        let many: Vec<Emote> = (0..60)
            .map(|i| emote(&format!("e{i}"), "7tv", "A", false))
            .collect();
        let text: Vec<String> = (0..60).map(|i| format!("e{i}")).collect();
        assert_eq!(
            picks(&set(many), &[], &[], &text.join(" ")).refs.len(),
            MAX_REFS
        );
    }

    #[test]
    fn a_pick_files_its_refs_and_the_line_ends_in_the_number() {
        let f = ok_fake(1);
        let mut s = stamper(&f);
        let out = s.stamp(
            Platform::Twitch,
            "Amy",
            "KEKW hi".into(),
            Some(&tag("KEKW")),
        );
        assert_eq!(out, dupe::with_ticket("KEKW hi", MINTED));
        assert_eq!(dupe::strip(&out), "KEKW hi", "nobody sees it");
        let seen = f.seen.lock().unwrap();
        assert_eq!(seen[0].0, "POST");
        assert_eq!(seen[0].1, "https://h.test/api/emote-tickets");
        assert_eq!(seen[0].2, None, "no login rides along");
        assert_eq!(
            seen[0].3,
            Some(json!({"refs": {"KEKW": {"p":"7tv","id":"x"}}}))
        );
    }

    #[test]
    fn a_line_with_no_picks_says_hello_once_per_name_then_goes_plain() {
        let f = ok_fake(2);
        let mut s = stamper(&f);
        let t0 = Instant::now();
        let none = Tag::default();
        let a = s.stamp_at(Platform::Twitch, "amy", "hi".into(), Some(&none), t0);
        assert_eq!(a, dupe::with_ticket("hi", MINTED));
        assert_eq!(
            f.seen.lock().unwrap()[0].3,
            Some(json!({"refs": {}, "hello": true}))
        );
        // the same name again: plain, nothing asked
        let b = s.stamp_at(
            Platform::Twitch,
            "AMY",
            "yo".into(),
            Some(&none),
            t0 + Duration::from_secs(60),
        );
        assert_eq!(b, "yo");
        // another name (another platform) says its own, with the hello already filed
        let c = s.stamp_at(
            Platform::Kick,
            "amy",
            "hi".into(),
            Some(&none),
            t0 + Duration::from_secs(61),
        );
        assert_eq!(c, dupe::with_ticket("hi", MINTED));
        // a day on, it says it again
        let d = s.stamp_at(
            Platform::Twitch,
            "amy",
            "hi".into(),
            Some(&none),
            t0 + HELLO_EVERY,
        );
        assert_eq!(d, dupe::with_ticket("hi", MINTED));
        assert_eq!(
            f.seen.lock().unwrap().len(),
            2,
            "the hello ticket serves every name, and is filed again once the server has let it go"
        );
    }

    #[test]
    fn a_line_with_picks_counts_as_the_days_hello() {
        let f = ok_fake(1);
        let mut s = stamper(&f);
        let t0 = Instant::now();
        s.stamp_at(
            Platform::Twitch,
            "amy",
            "KEKW".into(),
            Some(&tag("KEKW")),
            t0,
        );
        let plain = s.stamp_at(
            Platform::Twitch,
            "amy",
            "hi".into(),
            Some(&Tag::default()),
            t0,
        );
        assert_eq!(plain, "hi");
        assert_eq!(f.seen.lock().unwrap().len(), 1);
    }

    #[test]
    fn the_same_picks_use_the_number_already_filed_and_ask_nothing() {
        let f = ok_fake(1);
        let mut s = stamper(&f);
        let t0 = Instant::now();
        let a = s.stamp_at(
            Platform::Twitch,
            "amy",
            "KEKW a".into(),
            Some(&tag("KEKW")),
            t0,
        );
        let b = s.stamp_at(
            Platform::Twitch,
            "amy",
            "KEKW b".into(),
            Some(&tag("KEKW")),
            t0 + Duration::from_secs(600),
        );
        assert!(a.ends_with(&dupe::encode_ticket(MINTED).unwrap()));
        assert!(b.ends_with(&dupe::encode_ticket(MINTED).unwrap()));
        assert_eq!(f.seen.lock().unwrap().len(), 1);
        // past the server's keep, it is filed again
        let f2 = Fake::new(vec![Ok((201, json!({"id": "a"})))]);
        s.t = f2.clone();
        let c = s.stamp_at(
            Platform::Twitch,
            "amy",
            "KEKW c".into(),
            Some(&tag("KEKW")),
            t0 + KEEP,
        );
        assert_eq!(c, dupe::with_ticket("KEKW c", 10));
    }

    #[test]
    fn any_trouble_sends_the_line_exactly_as_typed() {
        for reply in [
            Err("offline".to_string()),
            Ok((429, json!({"error_code":"busy"}))),
            Ok((403, json!({}))),
            Ok((422, json!({"error_code":"no_refs"}))),
            Ok((201, json!({}))),
            Ok((201, json!({"id": "ZZZZZ"}))),
            Ok((201, json!({"id": "past-the-space"}))),
            Ok((200, json!({"id": "9ix"}))),
        ] {
            let f = Fake::new(vec![reply.clone()]);
            let mut s = stamper(&f);
            let out = s.stamp(
                Platform::Twitch,
                "amy",
                "KEKW hi".into(),
                Some(&tag("KEKW")),
            );
            assert_eq!(out, "KEKW hi", "{reply:?}");
        }
    }

    #[test]
    fn a_failed_ask_is_asked_again_by_the_next_line() {
        let f = Fake::new(vec![Err("offline".into()), Ok((201, json!({"id": "9ix"})))]);
        let mut s = stamper(&f);
        assert_eq!(
            s.stamp(Platform::Twitch, "amy", "KEKW".into(), Some(&tag("KEKW"))),
            "KEKW"
        );
        assert_eq!(
            s.stamp(Platform::Twitch, "amy", "KEKW".into(), Some(&tag("KEKW"))),
            dupe::with_ticket("KEKW", MINTED)
        );
    }

    #[test]
    fn nothing_is_asked_without_a_login_made_here_or_without_a_tag() {
        let f = ok_fake(0);
        let mut off = Stamper::with(None, f.clone());
        assert_eq!(
            off.stamp(Platform::Twitch, "amy", "hi".into(), Some(&tag("KEKW"))),
            "hi"
        );
        let mut on = stamper(&f);
        assert_eq!(on.stamp(Platform::Twitch, "amy", "hi".into(), None), "hi");
        assert!(f.seen.lock().unwrap().is_empty());
        assert!(Stamper::new(false).base.is_none());
    }

    #[test]
    fn a_line_with_no_room_for_the_ticket_goes_without_it_and_says_no_hello() {
        let f = ok_fake(2);
        let mut s = stamper(&f);
        let full = "a".repeat(499);
        // the ticket is a space and three characters: 499 + 4 is over twitch's 500
        let out = s.stamp(Platform::Twitch, "amy", full.clone(), Some(&Tag::default()));
        assert_eq!(out, full);
        // so the name has not said hello yet: the next short line does
        let next = s.stamp(Platform::Twitch, "amy", "hi".into(), Some(&Tag::default()));
        assert_eq!(next, dupe::with_ticket("hi", MINTED));
        // exactly fitting is fine
        let fits = "a".repeat(496);
        let out = Stamper::with(Some("https://h.test".into()), ok_fake(1)).stamp(
            Platform::Twitch,
            "bob",
            fits.clone(),
            Some(&Tag::default()),
        );
        assert_eq!(out, dupe::with_ticket(&fits, MINTED));
    }

    #[test]
    fn a_me_line_and_a_bypass_char_keep_the_ticket_in_its_place() {
        let f = ok_fake(1);
        let mut s = stamper(&f);
        let out = s.stamp(
            Platform::Kick,
            "amy",
            "\u{1}ACTION waves\u{1}".into(),
            Some(&Tag::default()),
        );
        assert_eq!(out, dupe::with_ticket("\u{1}ACTION waves\u{1}", MINTED));
        assert!(out.ends_with('\u{1}'));
    }

    #[test]
    fn a_kick_emote_token_survives_with_the_ticket_after_it() {
        let f = ok_fake(1);
        let mut s = stamper(&f);
        let wire = "[emote:37226:KEKW] gg";
        let out = s.stamp(Platform::Kick, "amy", wire.into(), Some(&Tag::default()));
        assert_eq!(
            out,
            format!("{wire}{}", dupe::encode_ticket(MINTED).unwrap())
        );
        assert_eq!(dupe::strip(&out), wire);
    }

    #[test]
    fn the_cache_holds_a_handful_and_drops_the_oldest() {
        let mut s = stamper(&ok_fake(0));
        let t0 = Instant::now();
        for i in 0..CACHE + 5 {
            let f = Fake::new(vec![Ok((201, json!({"id": "9ix"})))]);
            s.t = f;
            let w = format!("w{i}");
            s.stamp_at(
                Platform::Twitch,
                "amy",
                "x".into(),
                Some(&tag(&w)),
                t0 + Duration::from_secs(i as u64),
            );
        }
        assert_eq!(s.filed.len(), CACHE);
    }
}
