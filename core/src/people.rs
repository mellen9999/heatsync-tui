//! the people you silenced: blocked (their lines are gone), muted (the line stays, the words go,
//! for a while or for good), no-pings (the line stays whole, it just never pings you). one law for the tui, kept the way the desktop app keeps it: a person
//! is `twitch:bob` (met on one platform) or a bare `bob` (everywhere), and the file is the desktop's
//! `filters` file: `block <key>`, `mute <key> <ms-or-->` and `noping <key>` lines, every other line kept as it is.

use crate::Platform;
use std::collections::{BTreeMap, BTreeSet};

/// a day, like the desktop (`/mute bob` with no length).
pub const DEFAULT_MUTE_MS: i64 = 24 * 3600 * 1000;
/// the longest mute `/mute` takes, in seconds: a year.
pub const MAX_SPAN: u64 = 365 * 86400;
/// a hostile or huge file must not grow the lists without bound.
const MAX_NAMES: usize = 5000;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct People {
    blocks: BTreeSet<String>,
    mutes: BTreeMap<String, Option<i64>>,
    /// people whose lines never ping you: always `platform:login`, one login on one platform.
    nopings: BTreeSet<String>,
    /// lines of the file that are not ours (unknown kinds, a mute whose time does not read), written back untouched.
    keep: Vec<String>,
    /// the `rules` line: the word rules as JSON (see `rules`), kept and written back as it is.
    rules: String,
}

fn name_of(p: Platform) -> &'static str {
    match p {
        Platform::Twitch => "twitch",
        Platform::Kick => "kick",
        Platform::Youtube => "youtube",
    }
}

fn platform_of(s: &str) -> Option<Platform> {
    match s {
        "twitch" => Some(Platform::Twitch),
        "kick" => Some(Platform::Kick),
        "youtube" | "yt" => Some(Platform::Youtube),
        _ => None,
    }
}

/// `@Bob` → `bob`.
pub fn key(name: &str) -> String {
    name.trim().trim_start_matches('@').to_lowercase()
}

/// a typed name, if it is a plausible login (the desktop's rule).
pub fn login(w: &str) -> Option<String> {
    let n = w.trim_start_matches('@').to_lowercase();
    (!n.is_empty() && n.len() <= 64 && n.chars().all(|c| c.is_alphanumeric() || "_-.".contains(c)))
        .then_some(n)
}

/// a person as the lists keep them: on the platform they were met (`twitch:bob`), bare when the
/// platform is unknown. a key that already names a platform is left as it is.
pub fn ukey(p: Option<Platform>, who: &str) -> String {
    let k = key(who);
    match p {
        Some(p) if split(&k).0.is_none() => format!("{}:{k}", name_of(p)),
        _ => k,
    }
}

/// a key's platform and bare name.
pub fn split(k: &str) -> (Option<Platform>, &str) {
    match k
        .split_once(':')
        .and_then(|(p, n)| Some((platform_of(p)?, n)))
    {
        Some((p, n)) => (Some(p), n),
        None => (None, k),
    }
}

/// the server takes a mute of a name of `[A-Za-z0-9_-]`, up to 32; anything else stays on this machine.
pub fn syncable(key: &str) -> bool {
    let n = split(key).1;
    !n.is_empty()
        && n.len() <= 32
        && n.bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
}

/// a key as the server wants it: the name, and the platform it is for (None = every platform).
pub fn parts(key: &str) -> (&str, Option<&'static str>) {
    let (p, n) = split(key);
    (n, p.map(name_of))
}

/// one account row's person as the lists keep one (`twitch:bob`, bare when the row names no platform).
/// a row that names a platform this app does not know is nothing here: reading it as bare would
/// mute (or un-mute) that name on every platform it does know.
fn who(e: &serde_json::Value) -> Option<String> {
    let name = e.get("username")?.as_str()?;
    let p = match e.get("platform").and_then(serde_json::Value::as_str) {
        None | Some("") => None,
        Some(s) => Some(platform_of(s)?),
    };
    (!name.trim().is_empty() && name.len() <= 64).then(|| ukey(p, name))
}

/// the account's mutes (`{"mutes":[{username, platform, expires_at}]}`, or a bare array) as the lists
/// keep a person, with when it ends in ms.
pub fn mutes_of(v: &serde_json::Value) -> Vec<(String, Option<i64>)> {
    let rows = v
        .get("mutes")
        .unwrap_or(v)
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    rows.iter()
        .take(MAX_NAMES)
        .filter_map(|e| Some((who(e)?, until_of(e))))
        .collect()
}

/// when a mute row ends, in ms (None = for good).
fn until_of(e: &serde_json::Value) -> Option<i64> {
    e.get("expires_at")
        .and_then(serde_json::Value::as_str)
        .and_then(crate::iso::parse)
        .map(|s| s * 1000)
}

/// the account's blocks (`{"blocked_users":[{username, platform}]}`): a row with a platform is that
/// platform's, one without meets everyone. rows that are not a name are dropped.
pub fn blocks_of(v: &serde_json::Value) -> Vec<String> {
    v.get("blocked_users")
        .and_then(serde_json::Value::as_array)
        .map_or(&[][..], Vec::as_slice)
        .iter()
        .take(MAX_NAMES)
        .filter_map(who)
        .collect()
}

/// the account's no-pings list (`{"ignores":[{username, platform}]}`): one login on one platform, so a row
/// with no known platform is dropped, as is anything that is not a plain name.
pub fn nopings_of(v: &serde_json::Value) -> Vec<String> {
    v.get("ignores")
        .and_then(serde_json::Value::as_array)
        .map_or(&[][..], Vec::as_slice)
        .iter()
        .take(MAX_NAMES)
        .filter_map(noping_key)
        .collect()
}

/// one no-pings row as the list keeps it (`twitch:bob`). a row that names no platform is nothing.
fn noping_key(e: &serde_json::Value) -> Option<String> {
    let k = who(e)?;
    (split(&k).0.is_some() && login(split(&k).1).is_some()).then_some(k)
}

/// a mute change the account pushed over the socket.
#[derive(Clone, Debug, PartialEq)]
pub enum Push {
    Added(String, Option<i64>),
    Removed(String),
    Cleared,
    /// a no-pings entry added or lifted on another device (`pingignore:added` / `pingignore:removed`).
    PingOff(String),
    PingOn(String),
}

/// a `mute:added` / `mute:removed` / `mute:expired` / `mute:cleared` / `pingignore:added` / `pingignore:removed` frame. frames are hostile input:
/// a row that is not a plain bounded name is nothing. (a mute that has already ended is the caller's to skip.)
pub fn push_of(v: &serde_json::Value, ty: &str) -> Option<Push> {
    if ty == "mute:cleared" {
        return Some(Push::Cleared);
    }
    match ty {
        "pingignore:added" => return noping_key(v).map(Push::PingOff),
        "pingignore:removed" => return noping_key(v).map(Push::PingOn),
        _ => {}
    }
    let name = who(v)?;
    match ty {
        "mute:added" => Some(Push::Added(name, until_of(v))),
        "mute:removed" | "mute:expired" => Some(Push::Removed(name)),
        _ => None,
    }
}

/// `90`, `30s`, `10m`, `2h`, `3d` → seconds.
pub fn span(s: &str) -> Option<u64> {
    let s = s.trim().to_ascii_lowercase();
    let (num, mult) = match s.chars().last()? {
        'd' => (&s[..s.len() - 1], 86400),
        'h' => (&s[..s.len() - 1], 3600),
        'm' => (&s[..s.len() - 1], 60),
        's' => (&s[..s.len() - 1], 1),
        c if c.is_ascii_digit() => (&s[..], 1),
        _ => return None,
    };
    num.parse::<u64>().ok()?.checked_mul(mult)
}

impl People {
    /// `who` as kept: a platform key also meets a bare entry of the same name.
    pub fn muted(&self, who: &str, now: i64) -> bool {
        let live = |k: &str| {
            self.mutes
                .get(k)
                .is_some_and(|exp| exp.is_none_or(|e| e > now))
        };
        live(who) || (split(who).0.is_some() && live(split(who).1))
    }

    pub fn blocked(&self, who: &str) -> bool {
        self.blocks.contains(who) || (split(who).0.is_some() && self.blocks.contains(split(who).1))
    }

    /// a person met on `p`, by their login.
    pub fn is_muted(&self, p: Platform, login: &str, now: i64) -> bool {
        !self.mutes.is_empty() && self.muted(&ukey(Some(p), login), now)
    }

    pub fn is_blocked(&self, p: Platform, login: &str) -> bool {
        !self.blocks.is_empty() && self.blocked(&ukey(Some(p), login))
    }

    /// a person met on `p` whose lines never ping you.
    pub fn is_noping(&self, p: Platform, login: &str) -> bool {
        !self.nopings.is_empty() && self.nopings.contains(&ukey(Some(p), login))
    }

    /// is this `platform:login` key on the no-pings list?
    pub fn is_noping_key(&self, k: &str) -> bool {
        self.nopings.contains(&key(k))
    }

    /// the one question every ping asks first: may a line from this person ping you? no for someone you
    /// blocked and for someone on the no-pings list. (their lines may still show.)
    pub fn quiet_pings(&self, p: Platform, login: &str) -> bool {
        self.is_blocked(p, login) || self.is_noping(p, login)
    }

    /// when the soonest timed mute ends, so the view can be redone then.
    pub fn next_expiry(&self, now: i64) -> Option<i64> {
        self.mutes
            .values()
            .flatten()
            .copied()
            .filter(|&e| e > now)
            .min()
    }

    pub fn mute(&mut self, who: &str, until: Option<i64>) -> bool {
        let k = key(who);
        if k.is_empty() || (self.mutes.len() >= MAX_NAMES && !self.mutes.contains_key(&k)) {
            return false;
        }
        self.mutes.insert(k, until);
        true
    }

    /// lifting a platform's entry lifts a bare one of the name too. true = something was lifted.
    pub fn unmute(&mut self, who: &str) -> bool {
        let k = key(who);
        let bare = split(&k).0.is_some().then(|| split(&k).1.to_owned());
        let gone = self.mutes.remove(&k).is_some();
        bare.is_some_and(|b| self.mutes.remove(&b).is_some()) || gone
    }

    /// the account's mutes folded into ours: one we already hold (or that has already ended) is left as it
    /// is, nothing here is ever removed because the account lacks it. how many were new.
    pub fn merge_mutes(&mut self, theirs: Vec<(String, Option<i64>)>, now: i64) -> usize {
        let mut n = 0;
        for (k, until) in theirs {
            if until.is_none_or(|u| u > now) && !self.muted(&k, now) && self.mute(&k, until) {
                n += 1;
            }
        }
        n
    }

    /// the account's blocks folded into ours (nothing is ever removed because the account lacks it).
    /// how many were new.
    pub fn merge_blocks(&mut self, theirs: Vec<String>) -> usize {
        theirs.iter().filter(|k| self.block(k)).count()
    }

    /// every mute gone (blocks stay).
    pub fn clear_mutes(&mut self) -> bool {
        let had = !self.mutes.is_empty();
        self.mutes.clear();
        had
    }

    /// drop mutes that ran out. true = something changed.
    pub fn prune(&mut self, now: i64) -> bool {
        let n = self.mutes.len();
        self.mutes.retain(|_, e| e.is_none_or(|e| e > now));
        self.mutes.len() != n
    }

    /// false = already blocked (or the list is full).
    pub fn block(&mut self, who: &str) -> bool {
        let k = key(who);
        !k.is_empty()
            && (self.blocks.len() < MAX_NAMES || self.blocks.contains(&k))
            && self.blocks.insert(k)
    }

    pub fn unblock(&mut self, who: &str) -> bool {
        let k = key(who);
        let bare = split(&k).0.is_some().then(|| split(&k).1.to_owned());
        let gone = self.blocks.remove(&k);
        bare.is_some_and(|b| self.blocks.remove(&b)) || gone
    }

    /// no pings from `who`, a `platform:login` key. false = not a platform key, or the list is full.
    /// (one already on the list is true.)
    pub fn noping(&mut self, who: &str) -> bool {
        let k = key(who);
        split(&k).0.is_some()
            && login(split(&k).1).is_some()
            && (self.nopings.len() < MAX_NAMES || self.nopings.contains(&k))
            && {
                self.nopings.insert(k);
                true
            }
    }

    /// pings from `who` count again. true = they were on the list.
    pub fn ping(&mut self, who: &str) -> bool {
        self.nopings.remove(&key(who))
    }

    /// the account's no-pings folded into ours (nothing is ever removed because the account lacks it).
    /// how many were new.
    pub fn merge_nopings(&mut self, theirs: Vec<String>) -> usize {
        theirs
            .iter()
            .filter(|k| !self.nopings.contains(*k) && self.noping(k))
            .count()
    }

    pub fn nopings(&self) -> Vec<String> {
        self.nopings.iter().cloned().collect()
    }

    /// the word rules as the file holds them (JSON), empty = none.
    pub fn rules_text(&self) -> &str {
        &self.rules
    }

    pub fn set_rules_text(&mut self, t: String) {
        self.rules = t;
    }

    pub fn blocks(&self) -> Vec<String> {
        self.blocks.iter().cloned().collect()
    }

    pub fn mutes(&self) -> Vec<String> {
        self.mutes.keys().cloned().collect()
    }

    /// the file in. `sblock` / `smute` are the desktop's account-synced twins: kept as plain ones.
    pub fn parse(s: &str) -> Self {
        let mut p = Self::default();
        for l in s.lines() {
            let (kind, rest) = l.split_once(' ').unwrap_or((l, ""));
            match kind {
                "block" | "sblock" => _ = p.block(rest),
                "rules" => p.rules = rest.trim().to_owned(),
                "noping" => _ = p.noping(rest),
                "mute" | "smute" => {
                    let (name, until) = rest.rsplit_once(' ').unwrap_or((rest, "-"));
                    // only `-` means for good: a time that does not read is a line this app can't
                    // read (a cut-short write, a hand edit) — kept as it is, never turned into a
                    // mute that never ends
                    match until {
                        "-" => _ = p.mute(name, None),
                        t => match t.parse() {
                            Ok(at) => _ = p.mute(name, Some(at)),
                            Err(_) => p.keep.push(l.to_owned()),
                        },
                    }
                }
                _ if !l.trim().is_empty() => p.keep.push(l.to_owned()),
                _ => {}
            }
        }
        p
    }

    pub fn render(&self) -> String {
        let mut s = String::new();
        for l in &self.keep {
            s.push_str(l);
            s.push('\n');
        }
        if !self.rules.is_empty() {
            s.push_str(&format!("rules {}\n", self.rules));
        }
        for b in &self.blocks {
            s.push_str(&format!("block {b}\n"));
        }
        for k in &self.nopings {
            s.push_str(&format!("noping {k}\n"));
        }
        for (name, until) in &self.mutes {
            match until {
                Some(e) => s.push_str(&format!("mute {name} {e}\n")),
                None => s.push_str(&format!("mute {name} -\n")),
            }
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mute_with_a_time_that_does_not_read_is_kept_not_made_permanent() {
        let p = People::parse("mute bob 17x1\nmute al -\nmute cy 99\n");
        assert!(!p.is_muted(Platform::Twitch, "bob", 5));
        assert!(p.is_muted(Platform::Twitch, "al", 5), "a dash is for good");
        assert!(p.render().contains("mute bob 17x1\n"), "kept as written");
        assert!(p.render().contains("mute al -\n"));
    }

    #[test]
    fn a_person_is_kept_on_the_platform_they_were_met() {
        assert_eq!(ukey(Some(Platform::Twitch), "@Bob"), "twitch:bob");
        assert_eq!(ukey(Some(Platform::Kick), "twitch:bob"), "twitch:bob");
        assert_eq!(ukey(None, "Bob"), "bob");
        assert_eq!(split("kick:bob"), (Some(Platform::Kick), "bob"));
        assert_eq!(split("bob"), (None, "bob"));
    }

    #[test]
    fn a_block_or_mute_is_for_one_platform_and_a_bare_one_meets_every_platform() {
        let mut p = People::default();
        p.block("twitch:troll");
        assert!(p.is_blocked(Platform::Twitch, "Troll"));
        assert!(!p.is_blocked(Platform::Kick, "troll"));
        p.mute("bob", None);
        assert!(p.is_muted(Platform::Kick, "bob", 0));
        assert!(p.is_muted(Platform::Twitch, "BOB", 0));
    }

    #[test]
    fn a_timed_mute_ends_and_is_pruned() {
        let mut p = People::default();
        p.mute("twitch:bob", Some(1000));
        assert!(p.muted("twitch:bob", 999));
        assert!(!p.muted("twitch:bob", 1000));
        assert_eq!(p.next_expiry(0), Some(1000));
        assert!(p.prune(1000));
        assert!(p.mutes().is_empty());
    }

    #[test]
    fn lifting_a_platform_entry_lifts_the_bare_one_too() {
        let mut p = People::default();
        p.mute("bob", None);
        p.block("bob");
        assert!(p.unmute("twitch:bob"));
        assert!(p.unblock("twitch:bob"));
        assert!(!p.unblock("twitch:bob"));
    }

    #[test]
    fn the_file_round_trips_and_keeps_lines_that_are_not_ours() {
        let mut p = People::default();
        p.block("twitch:troll");
        p.mute("kick:bob", Some(5));
        p.mute("al", None);
        p.set_rules_text("[]".into());
        let text = format!("hide spoilers\n{}", p.render());
        let q = People::parse(&text);
        assert_eq!(q.render(), text);
        assert!(q.blocked("twitch:troll") && q.muted("al", 0) && q.muted("kick:bob", 4));
        assert_eq!(People::parse("sblock x\nsmute y -\n").blocks(), ["x"]);
    }

    #[test]
    fn the_lists_are_bounded() {
        let mut p = People::default();
        for i in 0..MAX_NAMES + 10 {
            p.block(&format!("u{i}"));
            p.mute(&format!("u{i}"), None);
        }
        assert_eq!((p.blocks().len(), p.mutes().len()), (MAX_NAMES, MAX_NAMES));
    }

    #[test]
    fn pushed_mute_frames_are_read_bounded_and_the_dead_ones_ignored() {
        use serde_json::json;
        assert_eq!(
            push_of(
                &json!({"username": "Bob", "platform": "kick"}),
                "mute:added"
            ),
            Some(Push::Added("kick:bob".into(), None))
        );
        assert_eq!(
            push_of(
                &json!({"username": "bob", "expires_at": "2026-10-30T22:26:51.099Z"}),
                "mute:added"
            ),
            Some(Push::Added("bob".into(), Some(1793399211000)))
        );
        for ty in ["mute:removed", "mute:expired"] {
            assert_eq!(
                push_of(&json!({"username": "bob"}), ty),
                Some(Push::Removed("bob".into()))
            );
        }
        assert_eq!(push_of(&json!({}), "mute:cleared"), Some(Push::Cleared));
        assert_eq!(push_of(&json!({"username": 5}), "mute:added"), None);
        assert_eq!(
            push_of(&json!({"username": "x".repeat(65)}), "mute:added"),
            None
        );
        assert_eq!(push_of(&json!({"username": "bob"}), "mute:other"), None);
    }

    #[test]
    fn the_accounts_blocks_read_by_platform_and_fold_in_without_removing_anything() {
        let v = serde_json::json!({"blocked_users": [
            {"id": "1", "username": "Troll", "platform": "twitch", "display_name": "T"},
            {"username": "Pest", "platform": null},
            {"id": "2"}, {"username": "  "}]});
        assert_eq!(blocks_of(&v), vec!["twitch:troll", "pest"]);
        assert!(blocks_of(&serde_json::json!({"x": 1})).is_empty());
        let mut p = People::default();
        p.block("mine");
        assert_eq!(p.merge_blocks(blocks_of(&v)), 2);
        assert_eq!(p.merge_blocks(blocks_of(&v)), 0);
        assert!(p.blocked("mine") && p.blocked("twitch:troll") && p.blocked("pest"));
    }

    #[test]
    fn the_accounts_mutes_read_and_fold_in_without_removing_anything() {
        let v = serde_json::json!({"mutes": [
            {"username": "Bob", "platform": "kick", "expires_at": "2026-10-30T22:26:51.099Z"},
            {"username": "al", "platform": null, "expires_at": null},
            {"x": 1}]});
        let got = mutes_of(&v);
        assert_eq!(
            got,
            vec![
                ("kick:bob".into(), Some(1793399211000)),
                ("al".into(), None)
            ]
        );
        assert_eq!(mutes_of(&serde_json::json!([{"username": "z"}])).len(), 1);
        // a platform this app does not know is not "everywhere": the row is left out
        let odd = serde_json::json!([{"username": "z", "platform": "tiktok"}]);
        assert!(mutes_of(&odd).is_empty());
        assert_eq!(push_of(&odd[0], "mute:removed"), None);
        assert_eq!(push_of(&odd[0], "mute:added"), None);
        let mut p = People::default();
        p.mute("mine", None);
        p.mute("al", Some(i64::MAX));
        assert_eq!(
            p.merge_mutes(got.clone(), 1793399211000 - 1),
            1,
            "al is already held"
        );
        assert!(p.muted("kick:bob", 0) && p.muted("mine", 0));
        assert_eq!(
            People::default().merge_mutes(got, 1793399211000 + 1),
            1,
            "an ended mute is not taken"
        );
        assert!(syncable("twitch:ok_name-1") && !syncable("a b") && !syncable(&"x".repeat(33)));
        assert_eq!(parts("kick:bob"), ("bob", Some("kick")));
        assert_eq!(parts("bob"), ("bob", None));
    }

    #[test]
    fn a_noping_is_one_login_on_one_platform_and_a_block_is_quiet_too() {
        let mut p = People::default();
        assert!(!p.noping("bob"), "a bare name is not a platform's person");
        assert!(!p.noping("twitch:a b"));
        assert!(p.noping("Twitch:Bob") && p.noping("twitch:bob"));
        assert!(p.is_noping(Platform::Twitch, "BOB"));
        assert!(
            !p.is_noping(Platform::Kick, "bob"),
            "only the platform it was set on"
        );
        assert!(!p.quiet_pings(Platform::Kick, "bob"));
        assert!(p.quiet_pings(Platform::Twitch, "bob"));
        p.block("troll");
        assert!(p.quiet_pings(Platform::Kick, "troll") && !p.is_noping(Platform::Kick, "troll"));
        assert!(p.ping("twitch:bob") && !p.ping("twitch:bob"));
        assert!(!p.quiet_pings(Platform::Twitch, "bob"));
    }

    #[test]
    fn nopings_round_trip_the_file_and_are_bounded() {
        let mut p = People::default();
        p.noping("kick:amy");
        p.mute("al", None);
        let q = People::parse(&format!("hide x\n{}", p.render()));
        assert!(q.is_noping(Platform::Kick, "amy") && q.muted("al", 0));
        assert_eq!(q.nopings(), ["kick:amy"]);
        assert!(People::parse("noping bob\nnoping \n").nopings().is_empty());
        let mut p = People::default();
        for i in 0..MAX_NAMES + 10 {
            p.noping(&format!("twitch:u{i}"));
        }
        assert_eq!(p.nopings().len(), MAX_NAMES);
        assert!(!p.noping("twitch:one-more") && p.noping("twitch:u0"));
    }

    #[test]
    fn the_accounts_nopings_read_by_platform_and_fold_in_without_removing_anything() {
        use serde_json::json;
        let v = json!({"ignores": [
            {"username": "Bob", "platform": "twitch"},
            {"username": "amy", "platform": "yt"},
            {"username": "nowhere", "platform": null},
            {"username": "a b", "platform": "kick"},
            {"x": 1}]});
        assert_eq!(nopings_of(&v), vec!["twitch:bob", "youtube:amy"]);
        assert!(nopings_of(&json!({"ignores": 5})).is_empty());
        let mut p = People::default();
        p.noping("kick:mine");
        assert_eq!(p.merge_nopings(nopings_of(&v)), 2);
        assert_eq!(p.merge_nopings(nopings_of(&v)), 0);
        assert!(p.is_noping(Platform::Kick, "mine") && p.is_noping(Platform::Youtube, "amy"));
    }

    #[test]
    fn pushed_noping_frames_are_read_and_bounded() {
        use serde_json::json;
        let f = |ty, v| push_of(&v, ty);
        assert_eq!(
            f(
                "pingignore:added",
                json!({"username": "Bob", "platform": "kick"})
            ),
            Some(Push::PingOff("kick:bob".into()))
        );
        assert_eq!(
            f(
                "pingignore:removed",
                json!({"username": "bob", "platform": "kick"})
            ),
            Some(Push::PingOn("kick:bob".into()))
        );
        assert_eq!(f("pingignore:added", json!({"username": "bob"})), None);
        assert_eq!(
            f(
                "pingignore:added",
                json!({"username": "x".repeat(65), "platform": "kick"})
            ),
            None
        );
        assert_eq!(f("pingignore:added", json!({"username": 7})), None);
    }

    #[test]
    fn lengths_read_like_the_desktops() {
        assert_eq!(span("10m"), Some(600));
        assert_eq!(span("2H"), Some(7200));
        assert_eq!(span("90"), Some(90));
        assert_eq!(span("soon"), None);
        assert_eq!(login("@Bob"), Some("bob".into()));
        assert_eq!(login("a b"), None);
    }
}
