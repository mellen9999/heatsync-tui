//! runs core/tests/send-fold.vectors.json against the real channel: one send is one row, for
//! every viewer, on twitch + kick + youtube. the file is the site's contract (vendored byte
//! for byte, see scripts/sync-send-fold-vectors.sh); its `about` is the vocabulary.
//!
//! each ingestion path of the terminal maps to the input kind that sits where it sits: a
//! twitch / kick / youtube line is `echo` (`Channel::meet`, then `record`), the server's
//! `chat:origin` is `origin` (`Channel::filed`), its origins answer is `seed`, a history batch
//! is `history` (`Channel::backfill`), youtube's backlog is `replay` (`meet`, then `place_cold`).
//! a kind, field, persona or value this runner does not know is a failure, never a skip.

use std::collections::{BTreeSet, HashMap};

use heatsync_core::{Channel, Extra, Message, Platform, SendLeg, SendMark};
use serde_json::{Map, Value};

mod common;
use common::{known, sha256, Res};

const FILE: &str = include_str!("send-fold.vectors.json");
const T0: u64 = 1_700_000_000_000;
const CAP: usize = 200;

fn file() -> Value {
    serde_json::from_str(FILE).expect("the vector file is json")
}

#[test]
fn the_vendored_file_has_a_known_hash() {
    let got = sha256(FILE.as_bytes());
    assert_eq!(
        got,
        include_str!("send-fold.vectors.sha256").trim(),
        "the vendored vectors were edited: refresh them with scripts/sync-send-fold-vectors.sh"
    );
}

/// the parts of the fold a client could lose. each one broken must turn the vectors red.
#[derive(Clone, Copy, PartialEq)]
enum Fault {
    None,
    /// no fold pass: every copy is a row of its own
    NoFold,
    /// the server's chat:origin is ignored
    NoOrigin,
    /// the origins answer is ignored
    NoSeed,
    /// the youtube poller's tag never reaches the row
    NoYoutubeTag,
}

/// a line the server named: platform, message id, send id, how many chats the send went to
type Named = (Platform, String, String, u32);
/// what the case has done to one send: the legs filed, the legs the server named, the highest count it said
type SendState = (BTreeSet<&'static str>, Vec<&'static str>, u32);

const LEGS: [&str; 3] = ["twitch", "kick", "youtube"];

fn plat(s: &str) -> Platform {
    match s {
        "twitch" => Platform::Twitch,
        "kick" => Platform::Kick,
        _ => Platform::Youtube,
    }
}

fn name(p: Platform) -> &'static str {
    match p {
        Platform::Twitch => "twitch",
        Platform::Kick => "kick",
        Platform::Youtube => "youtube",
    }
}

fn mark(p: Platform) -> &'static str {
    match p {
        Platform::Twitch => "T",
        Platform::Kick => "K",
        Platform::Youtube => "Y",
    }
}

struct Run<'a> {
    name: &'a str,
    who: &'a str,
    room: Vec<&'a str>,
    plain: bool,
    ch: Channel,
    /// message ids the server has filed, with their send ids and how many chats each send went to: what a seed
    /// answers with
    filed: Vec<Named>,
    /// per send (number, by a stranger): the legs the case has filed, the legs the server has named, and the
    /// highest count it has announced
    sends: HashMap<(u64, bool), SendState>,
    fault: Fault,
}

impl Run<'_> {
    fn login(&self, leg: &str, by: &str) -> String {
        match (by, self.plain, leg) {
            ("stranger", _, _) => "viewer".into(),
            (_, true, _) => "me_own".into(),
            (_, _, "twitch") => "me_own".into(),
            (_, _, "kick") => "me_own2".into(),
            _ => "me_own3".into(),
        }
    }

    fn mine(&self, by: &str) -> bool {
        by == "me" && (self.who == "sender" || self.who == "other-device")
    }

    fn msg(&self, leg: &str, by: &str, id: Option<String>, words: &str, said: u64) -> Message {
        Message {
            platform: plat(leg),
            user: self.login(leg, by),
            text: words.into(),
            color: None,
            badges: Vec::new(),
            id,
            gone: None,
            reply_to: None,
            note: None,
            extra: Extra {
                ts: (T0 + said) / 1000,
                said_ms: T0 + said,
                mine: self.mine(by),
                ..Extra::default()
            },
            emotes: None,
            tags: Vec::new(),
            heat: 0.0,
            uid: None,
        }
    }

    /// the identity of one line: platform id, send id, words, by who said it
    fn line(&self, s: &Map<String, Value>) -> Res<(String, String, String, &'static str)> {
        let by = s.get("by").and_then(Value::as_str).unwrap_or("me");
        if by != "me" && by != "stranger" {
            return Err(format!("{}: by \"{by}\"", self.name));
        }
        let leg = s.get("leg").and_then(Value::as_str).unwrap_or("");
        if !LEGS.contains(&leg) {
            return Err(format!("{}: leg \"{leg}\"", self.name));
        }
        if !self.room.contains(&leg) {
            return Err(format!("{}: the room does not carry {leg}", self.name));
        }
        let n = s.get("send").and_then(Value::as_u64).unwrap_or(1);
        let pre = if by == "me" { "" } else { "s" };
        let words = s.get("words").and_then(Value::as_str).unwrap_or("hi");
        Ok((
            format!("{pre}{leg}-{n}"),
            format!("sid-{pre}{n}"),
            words.into(),
            if by == "me" { "me" } else { "stranger" },
        ))
    }

    fn arrive(&mut self, mut m: Message, cold: bool) {
        let (p, id) = (m.platform, m.id.clone());
        if !self.ch.first_sight(p, "room", id.as_deref()) {
            return;
        }
        if self.fault != Fault::NoFold {
            match self.ch.meet(m) {
                Some(x) => m = x,
                None => return,
            }
        }
        if cold {
            self.ch.place_cold(m);
        } else {
            self.ch.record(m, 1);
        }
    }

    fn filed_now(&mut self, p: Platform, id: &str, sid: &str, legs: u32) {
        if self.fault != Fault::NoOrigin && self.fault != Fault::NoFold {
            self.ch.filed_legs(p, id, sid, legs);
        }
    }

    /// the server posted these legs of a send: it names each with how many chats the send went to (`legs` when the
    /// case says, else the legs filed so far in the case). when the count rises, or on a seed (`always`), it names
    /// the earlier legs again with the new count. the count it has said only rises on this side, so a lower number
    /// arriving late is delivered as said. returns the lines named, to deliver
    fn announce(
        &mut self,
        s: &Map<String, Value>,
        legs: &[&'static str],
        count: Option<u64>,
        always: bool,
    ) -> Vec<Named> {
        let n = s.get("send").and_then(Value::as_u64).unwrap_or(1);
        let stranger = s.get("by").and_then(Value::as_str) == Some("stranger");
        let pre = if stranger { "s" } else { "" };
        let st = self.sends.entry((n, stranger)).or_default();
        st.0.extend(legs.iter().copied());
        let count = count.map_or(st.0.len() as u32, |c| c as u32);
        let earlier: Vec<&'static str> =
            st.1.iter().filter(|e| !legs.contains(e)).copied().collect();
        let rose = count > st.2;
        st.2 = st.2.max(count);
        for l in legs {
            if !st.1.contains(l) {
                st.1.push(l);
            }
        }
        let named: Vec<&'static str> = if rose || always {
            legs.iter().copied().chain(earlier).collect()
        } else {
            legs.to_vec()
        };
        let mut out = Vec::new();
        for l in named {
            let (p, id, sid) = (plat(l), format!("{pre}{l}-{n}"), format!("sid-{pre}{n}"));
            match self.filed.iter_mut().find(|f| f.1 == id) {
                Some(f) => f.3 = count,
                None => self.filed.push((p, id.clone(), sid.clone(), count)),
            }
            out.push((p, id, sid, count));
        }
        out
    }

    fn step(&mut self, s: &Map<String, Value>) -> Res<()> {
        let at = s
            .get("at")
            .and_then(Value::as_u64)
            .ok_or("step without at")?;
        let kind = s
            .get("in")
            .and_then(Value::as_str)
            .ok_or("step without in")?;
        let allowed: &[&str] = match kind {
            "place" => &["at", "in", "send", "words"],
            "echo" => &["at", "in", "leg", "send", "by", "sid", "said", "words"],
            "origin" => &["at", "in", "leg", "send", "by", "legs"],
            "tag" => &["at", "in", "send", "by", "words"],
            "seed" => &["at", "in", "send", "by", "sees", "legs"],
            "history" | "replay" | "look" => &["at", "in", "rows"],
            k => {
                return Err(format!(
                    "{}: step kind \"{k}\" is not one this runner understands",
                    self.name
                ))
            }
        };
        known(s, allowed, &format!("{} {kind}", self.name))?;
        let n = s.get("send").and_then(Value::as_u64).unwrap_or(1);
        match kind {
            "place" => {
                if self.who != "sender" {
                    return Err(format!(
                        "{}: only the sending device has a placeholder",
                        self.name
                    ));
                }
                let first = LEGS
                    .iter()
                    .find(|l| self.room.contains(l))
                    .copied()
                    .ok_or("empty room")?;
                let words = s.get("words").and_then(Value::as_str).unwrap_or("hi");
                let mut m = self.msg(first, "me", None, words, at);
                // the sending device knows how many chats its own send went to, from the first frame on
                m.extra.send_legs = LEGS
                    .iter()
                    .filter(|l| self.room.contains(l))
                    .map(|l| SendLeg {
                        platform: plat(l),
                        channel: "room".into(),
                        user: self.login(l, "me"),
                        mark: Some(SendMark::Pending),
                    })
                    .collect();
                self.ch
                    .stand(m, &format!("sid-{n}"), &format!("nonce-sid-{n}"));
            }
            "echo" => {
                let (id, sid, words, by) = self.line(s)?;
                let leg = s["leg"].as_str().unwrap_or("");
                let said = s.get("said").and_then(Value::as_u64).unwrap_or(at);
                let mut m = self.msg(
                    leg,
                    if by == "me" { "me" } else { "stranger" },
                    Some(id),
                    &words,
                    said,
                );
                if s.get("sid").and_then(Value::as_bool).unwrap_or(false) {
                    match leg {
                        "twitch" => m.extra.nonce = format!("nonce-{sid}"),
                        "youtube" if self.fault != Fault::NoYoutubeTag => m.extra.sid = sid,
                        "youtube" => {}
                        _ => {
                            return Err(format!(
                                "{}: only a twitch echo carries the send id on the wire",
                                self.name
                            ))
                        }
                    }
                }
                self.arrive(m, false);
            }
            "origin" => {
                self.line(s)?;
                let leg = LEGS[LEGS
                    .iter()
                    .position(|l| Some(*l) == s["leg"].as_str())
                    .unwrap_or(0)];
                let count = s.get("legs").and_then(Value::as_u64);
                for (p, id, sid, legs) in self.announce(s, &[leg], count, false) {
                    self.filed_now(p, &id, &sid, legs);
                }
            }
            "tag" => {
                let words = s.get("words").and_then(Value::as_str).unwrap_or("hi");
                let by = s.get("by").and_then(Value::as_str).unwrap_or("me");
                self.ch.announce(
                    &format!("sid-{}{n}", if by == "me" { "" } else { "s" }),
                    words,
                    T0 + at,
                );
            }
            "seed" => {
                let mut sees = Vec::new();
                for l in s
                    .get("sees")
                    .and_then(Value::as_array)
                    .ok_or("seed without sees")?
                {
                    let l = l.as_str().unwrap_or("");
                    match LEGS.iter().find(|x| **x == l) {
                        Some(x) => sees.push(*x),
                        None => return Err(format!("{}: seed leg \"{l}\"", self.name)),
                    }
                }
                let count = s.get("legs").and_then(Value::as_u64);
                self.announce(s, &sees, count, true);
                if self.fault != Fault::NoSeed {
                    for (p, id, sid, legs) in self.filed.clone() {
                        self.filed_now(p, &id, &sid, legs);
                    }
                }
            }
            "history" | "replay" => {
                let rows = s
                    .get("rows")
                    .and_then(Value::as_array)
                    .ok_or("batch without rows")?;
                let mut cold = Vec::new();
                for r in rows {
                    let r = r.as_object().ok_or("row")?;
                    known(
                        r,
                        &["leg", "send", "by", "sid", "said", "words"],
                        &format!("{} {kind} row", self.name),
                    )?;
                    let (id, sid, words, by) = self.line(r)?;
                    let leg = r["leg"].as_str().unwrap_or("");
                    if (kind == "replay") != (leg == "youtube") {
                        return Err(format!(
                            "{}: youtube's backlog is a replay, the rest is history",
                            self.name
                        ));
                    }
                    let said = r.get("said").and_then(Value::as_u64).unwrap_or(at);
                    let mut m = self.msg(leg, by, Some(id), &words, said);
                    if r.get("sid").and_then(Value::as_bool).unwrap_or(false)
                        && leg == "youtube"
                        && self.fault != Fault::NoYoutubeTag
                    {
                        m.extra.sid = sid;
                    }
                    cold.push(m);
                }
                if kind == "history" && self.fault != Fault::NoFold {
                    self.ch.backfill("room", cold);
                } else {
                    for m in cold {
                        self.arrive(m, true);
                    }
                }
            }
            "look" => {
                let rows = s
                    .get("rows")
                    .and_then(Value::as_array)
                    .ok_or("look without rows")?;
                self.check(rows, &format!("{} at {at}", self.name))?;
            }
            _ => unreachable!(),
        }
        Ok(())
    }

    fn who_of(&self, m: &Message) -> String {
        let u = m.user.to_ascii_lowercase();
        let u = u.trim_start_matches('@');
        if u == "viewer" {
            "stranger".into()
        } else if ["me_own", "me_own2", "me_own3"].contains(&u) {
            "me".into()
        } else {
            format!("?{u}")
        }
    }

    fn check(&self, rows: &[Value], at: &str) -> Res<()> {
        let words_too = rows.iter().any(|r| r.get("words").is_some());
        let mut want = Vec::new();
        for r in rows {
            let r = r.as_object().ok_or("row")?;
            known(r, &["mark", "legs", "who", "words"], &format!("{at} row"))?;
            let mut legs: Vec<String> = common::strs(r.get("legs"));
            legs.sort();
            let mut w = format!(
                "{} {} {}",
                r["mark"].as_str().unwrap_or(""),
                legs.join("+"),
                r["who"].as_str().unwrap_or("")
            );
            if words_too {
                w += &format!(" {}", r.get("words").and_then(Value::as_str).unwrap_or(""));
            }
            want.push(w);
        }
        let mut got: Vec<String> = self
            .ch
            .messages
            .iter()
            .map(|m| {
                // the mark is the app's own rule (what the terminal draws): [H] once the row is one message sent
                // to two or more chats, else the one chat it is in
                let mk = if heatsync_core::sendfold::multi(m) {
                    "H"
                } else {
                    mark(m.platform)
                };
                let mut legs = match &m.extra.sent {
                    Some(s) => s
                        .legs
                        .iter()
                        .map(|p| name(*p).to_string())
                        .collect::<Vec<_>>(),
                    None => vec![name(m.platform).to_string()],
                };
                legs.sort();
                let mut w = format!("{mk} {} {}", legs.join("+"), self.who_of(m));
                if words_too {
                    w += &format!(" {}", m.text);
                }
                w
            })
            .collect();
        // the file is about WHICH rows stand, not where: a live line lands at the bottom in arrival order
        // (not by the time its platform says), so the extension and the desktop app compare the rows as a set
        got.sort();
        want.sort();
        if got == want {
            Ok(())
        } else {
            Err(format!("{at}: wanted {want:?}, the tab shows {got:?}"))
        }
    }
}

fn run_case(c: &Value, fault: Fault) -> Res<()> {
    let c = c.as_object().ok_or("case")?;
    let name = c.get("name").and_then(Value::as_str).unwrap_or("?");
    known(
        c,
        &["name", "about", "room", "who", "account", "steps", "rows"],
        name,
    )?;
    let who = c
        .get("who")
        .and_then(Value::as_str)
        .ok_or("case without who")?;
    if !["sender", "other-device", "viewer", "anon"].contains(&who) {
        return Err(format!(
            "{name}: persona \"{who}\" is not one this runner understands"
        ));
    }
    let plain = match c.get("account").and_then(Value::as_str) {
        None | Some("merged") => false,
        Some("plain") => true,
        Some(a) => return Err(format!("{name}: account \"{a}\"")),
    };
    let room: Vec<&str> = c["room"]
        .as_array()
        .ok_or("room")?
        .iter()
        .filter_map(Value::as_str)
        .collect();
    for p in &room {
        if !LEGS.contains(p) {
            return Err(format!("{name}: room platform \"{p}\""));
        }
    }
    let mut run = Run {
        name,
        who,
        room,
        plain,
        ch: Channel::new("room", Platform::Twitch, CAP),
        filed: Vec::new(),
        sends: HashMap::new(),
        fault,
    };
    let mut last = 0;
    for s in c["steps"].as_array().ok_or("steps")? {
        let s = s.as_object().ok_or("step")?;
        let at = s.get("at").and_then(Value::as_u64).unwrap_or(0);
        if at < last {
            return Err(format!("{name}: steps go forward in time"));
        }
        last = at;
        run.step(s)?;
    }
    run.check(
        c["rows"].as_array().ok_or("rows")?,
        &format!("{name} at the end"),
    )
}

#[test]
fn the_file_is_a_version_this_runner_knows() {
    let f = file();
    assert_eq!(f["version"], 2);
    let cases = f["cases"].as_array().unwrap();
    assert!(cases.len() >= 60);
    let mut names: Vec<&str> = cases.iter().filter_map(|c| c["name"].as_str()).collect();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), cases.len(), "a case name is used twice");
}

#[test]
fn every_case_passes() {
    let f = file();
    let bad: Vec<String> = f["cases"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|c| run_case(c, Fault::None).err())
        .collect();
    assert!(
        bad.is_empty(),
        "{} of {} cases fail:\n{}",
        bad.len(),
        f["cases"].as_array().unwrap().len(),
        bad.join("\n")
    );
}

/// a green run says nothing unless the runner goes red when the fold is broken.
#[test]
fn a_broken_fold_turns_the_vectors_red() {
    let f = file();
    for (what, fault) in [
        ("no fold pass at all", Fault::NoFold),
        ("the chat:origin announcement is ignored", Fault::NoOrigin),
        ("the origins answer is ignored", Fault::NoSeed),
        (
            "the youtube poll line loses its send id",
            Fault::NoYoutubeTag,
        ),
    ] {
        let red = f["cases"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|c| run_case(c, fault).is_err())
            .count();
        assert!(
            red > 0,
            "the vectors stayed green with a broken fold: {what}"
        );
    }
}
