//! the per-rule hide / highlight engine, the setting `chatFilterRules` of the site, the extension and the
//! desktop app (`shared/filter-rules.vectors.json`, run by `core/tests/filter_rules_vectors.rs`). the list
//! is the `rules` line of the filters file, a JSON array in the desktop's shape, so the apps share the
//! file: a rule is kept exactly as it came (what this app does not read survives a round trip, and one it
//! cannot read stays in the list) and each is compiled once.
//!
//! a line meets the rules in order: rules for every channel first, then the channel's own; the first hide
//! wins outright, otherwise the first highlight lights the line (its colour and sound), and any matching
//! highlight can ask to notify. a rule is a keyword (a whole word or phrase), a regex, a user, a badge, a
//! message type or a boolean expression of those. a rule scoped to a channel applies only to lines of the
//! tab with that id (the tab's twitch name, else its kick slug).

mod engine;
mod expr;
pub mod foreign;
mod pat;

use crate::Message;
use expr::{bare, has_badge, Node, Ty};
use pat::{safe_regex, scan, word_at, Pat};
use serde_json::{json, Value};
use std::cell::OnceCell;

/// the whole list is no bigger than this (the desktop's limit), and no longer than this many rules.
pub const MAX_JSON: usize = 32 * 1024;
pub const MAX_RULES: usize = 200;

/// the colours a highlight can wear: ansi 0-7 as the app paints them, in the bit order of a line's verdict.
pub const INKS: [(&str, &str, [u8; 3]); 7] = [
    ("red", "#ff0000", [255, 0, 0]),
    ("green", "#00ff00", [0, 255, 0]),
    ("yellow", "#ffff00", [255, 255, 0]),
    ("blue", "#8888ff", [136, 136, 255]),
    ("magenta", "#ff00ff", [255, 0, 255]),
    ("cyan", "#00ffff", [0, 255, 255]),
    ("white", "#ffffff", [255, 255, 255]),
];

/// the colour a highlight wears when none is given.
pub const DEFAULT_INK: &str = "yellow";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Verdict {
    #[default]
    Pass,
    Hide,
    Mark,
}

/// the sounds a rule can name (the extension's presets). a terminal has one: the bell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sound {
    Ping,
    Blip,
    Knock,
    Chime,
}

impl Sound {
    pub fn parse(name: &str) -> Option<Sound> {
        match name {
            "ping" => Some(Sound::Ping),
            "blip" => Some(Sound::Blip),
            "knock" => Some(Sound::Knock),
            "chime" => Some(Sound::Chime),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Sound::Ping => "ping",
            Sound::Blip => "blip",
            Sound::Knock => "knock",
            Sound::Chime => "chime",
        }
    }
}

/// what the rules say of a line: the verdict and, for a highlight, its colour (an index into `INKS`;
/// `None` = a colour that is not one of the seven, which reads as the plain highlight), its sound and
/// whether it asks to notify. `custom`: its sound is a file of yours (a terminal has none: it rings the
/// bell). `volume`: its own 0..100, `None` = follow the shared volume.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Judged {
    pub verdict: Verdict,
    pub ink: Option<usize>,
    pub sound: Option<Sound>,
    pub custom: bool,
    pub volume: Option<u8>,
    pub notify: bool,
}

/// a line as the rules look at it: the whole body (a keyword and `contains` read all of it), its first
/// `SCAN` characters for a regex, and lowercased once if anything needs it.
pub struct Line<'a> {
    pub(crate) m: &'a Message,
    text: &'a str,
    pub(crate) head: &'a str,
    low: OnceCell<String>,
}

impl<'a> Line<'a> {
    pub fn new(m: &'a Message) -> Self {
        Line {
            m,
            text: &m.text,
            head: scan(&m.text),
            low: OnceCell::new(),
        }
    }

    pub(crate) fn low(&self) -> &str {
        self.low.get_or_init(|| self.text.to_lowercase())
    }
}

#[derive(Clone, Debug)]
enum Test {
    /// a whole word or phrase, between spaces / punctuation / the line's ends.
    Keyword {
        val: String,
        cs: bool,
    },
    Re(Pat),
    Expr(Node),
    User {
        val: String,
        cs: bool,
    },
    Badge(String),
    Type(Option<Ty>),
}

/// where a rule applies.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Scope {
    All,
    /// a channel tab's id, lowercased.
    Chan(Box<str>),
    /// a scope that is not text: names no channel, so it applies nowhere.
    Nowhere,
}

#[derive(Clone, Debug)]
struct Compiled {
    hide: bool,
    scope: Scope,
    ink: Option<usize>,
    sound: Option<Sound>,
    custom: bool,
    volume: Option<u8>,
    notify: bool,
    test: Test,
}

#[derive(Clone, Debug)]
struct Rule {
    /// the rule exactly as the file holds it, so what this app does not use survives a round trip.
    raw: Value,
    /// None = off, or one the extension would drop too (no id, unknown type, bad expression): kept, never applied.
    c: Option<Compiled>,
}

#[derive(Clone, Debug, Default)]
pub struct Rules {
    list: Vec<Rule>,
}

/// js truthiness, for the fields the extension tests with `!x`.
fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|x| x != 0.0 && !x.is_nan()),
        Some(Value::String(s)) => !s.is_empty(),
        Some(_) => true,
    }
}

/// the nearest of the seven colours to `#rgb` / `#rrggbb` (alpha dropped); one nearer black than any of
/// them is too dark to see and is no colour.
fn ink_of(v: Option<&Value>) -> Option<usize> {
    let hex = v?.as_str()?.strip_prefix('#')?;
    let d: Vec<u32> = hex.chars().map(|c| c.to_digit(16)).collect::<Option<_>>()?;
    let [r, g, b] = match d.len() {
        3 | 4 => [d[0] * 17, d[1] * 17, d[2] * 17],
        6 | 8 => [d[0] * 16 + d[1], d[2] * 16 + d[3], d[4] * 16 + d[5]],
        _ => return None,
    };
    let dist = |c: [u8; 3]| {
        let sq = |a: u32, b: u8| a.abs_diff(u32::from(b)).pow(2);
        sq(r, c[0]) + sq(g, c[1]) + sq(b, c[2])
    };
    let (best, d) = INKS
        .iter()
        .enumerate()
        .map(|(i, c)| (i, dist(c.2)))
        .min_by_key(|(_, d)| *d)?;
    (d < dist([0, 0, 0])).then_some(best)
}

fn compile(raw: &Value) -> Option<Compiled> {
    let o = raw.as_object()?;
    if !truthy(o.get("id")) || !truthy(o.get("enabled")) {
        return None;
    }
    let m = o.get("match")?.as_object()?;
    let (ty, val) = (m.get("type")?.as_str()?, m.get("value")?.as_str()?.trim());
    if val.is_empty() {
        return None;
    }
    let hide = match o.get("action")?.as_str()? {
        "hide" => true,
        "highlight" => false,
        _ => return None,
    };
    let scope = match o.get("scope") {
        v if !truthy(v) => Scope::All,
        Some(Value::String(s)) if s == "all" => Scope::All,
        Some(Value::String(s)) => Scope::Chan(s.to_lowercase().into()),
        _ => Scope::Nowhere,
    };
    let cs = truthy(m.get("caseSensitive"));
    let lower = |s: &str| if cs { s.to_owned() } else { s.to_lowercase() };
    let test = match ty {
        "keyword" => Test::Keyword {
            val: lower(val),
            cs,
        },
        // a pattern the engine refuses is kept and matches nothing, until it is fixed
        "regex" => Test::Re(safe_regex(val, !cs).unwrap_or(Pat::Never)),
        "expr" => Test::Expr(expr::parse(val)?),
        "user" => Test::User {
            val: bare(&lower(val)).to_owned(),
            cs,
        },
        "badge" => Test::Badge(val.to_lowercase()),
        "msgtype" => Test::Type(Ty::parse(&val.to_lowercase(), false)),
        _ => return None,
    };
    // a hide rule has neither colour nor sound (the extension reads them off highlights only)
    let ink = if hide { None } else { ink_of(o.get("color")) };
    let named = if hide {
        None
    } else {
        o.get("sound").and_then(Value::as_str)
    };
    let (sound, custom) = (named.and_then(Sound::parse), named == Some("custom"));
    // 0..100 whole numbers; absent or junk follows the shared volume, and only a rule that has a sound has one
    let volume = (sound.is_some() || custom)
        .then(|| {
            o.get("soundVolume")
                .and_then(Value::as_f64)
                .filter(|v| v.is_finite())
        })
        .flatten()
        .map(|v| v.round().clamp(0.0, 100.0) as u8);
    let notify = !hide && o.get("notify") == Some(&Value::Bool(true));
    Some(Compiled {
        hide,
        scope,
        ink,
        sound,
        custom,
        volume,
        notify,
        test,
    })
}

impl Compiled {
    fn applies(&self, chan: &str) -> bool {
        match &self.scope {
            Scope::All => true,
            Scope::Chan(c) => !chan.is_empty() && chan.eq_ignore_ascii_case(c),
            Scope::Nowhere => false,
        }
    }

    fn hits(&self, l: &Line) -> bool {
        match &self.test {
            Test::Keyword { val, cs } => word_at(if *cs { l.text } else { l.low() }, val),
            Test::Re(re) => re.is_match(l.head),
            Test::Expr(n) => n.eval(l),
            Test::User { val, cs } => {
                !l.m.user.is_empty()
                    && if *cs {
                        bare(&l.m.user) == val
                    } else {
                        bare(&l.m.user).to_lowercase() == *val
                    }
            }
            Test::Badge(v) => has_badge(l.m, v),
            Test::Type(t) => t.is_some_and(|t| t.holds(l.m)),
        }
    }
}

/// what [`Rules::merge`] did with each rule it was given.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Merged {
    pub added: usize,
    pub duplicate: usize,
    pub no_room: usize,
}

/// two rules that do the same thing: action, kind, value (any case unless it is case-sensitive), scope.
fn same(raw: &Value) -> String {
    let m = raw.get("match");
    let ms = |k: &str| {
        m.and_then(|m| m.get(k))
            .and_then(Value::as_str)
            .unwrap_or("")
    };
    let cs = truthy(m.and_then(|m| m.get("caseSensitive")));
    let v = if cs {
        ms("value").to_owned()
    } else {
        ms("value").to_lowercase()
    };
    let scope = raw.get("scope").and_then(Value::as_str).unwrap_or("all");
    let action = raw.get("action").and_then(Value::as_str).unwrap_or("");
    format!("{action}\0{}\0{v}\0{cs}\0{scope}", ms("type"))
}

static NONE: Rules = Rules { list: Vec::new() };

impl Rules {
    /// no rules, for a judging that has none.
    pub fn none() -> &'static Rules {
        &NONE
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    pub fn len(&self) -> usize {
        self.list.len()
    }

    /// the file's text in. None = not usable (too big, too many, not a JSON array): the caller keeps what
    /// it had. a rule that can't be read is kept as it came.
    pub fn parse(text: &str) -> Option<Rules> {
        let text = text.trim();
        if text.len() > MAX_JSON {
            return None;
        }
        if text.is_empty() {
            return Some(Rules::default());
        }
        let Value::Array(a) = serde_json::from_str(text).ok()? else {
            return None;
        };
        if a.len() > MAX_RULES {
            return None;
        }
        Some(Rules {
            list: a
                .into_iter()
                .map(|raw| Rule {
                    c: compile(&raw),
                    raw,
                })
                .collect(),
        })
    }

    /// the ids that start with `prefix`.
    pub fn ids_with(&self, prefix: &str) -> Vec<String> {
        self.list
            .iter()
            .filter_map(|r| r.raw.get("id").and_then(Value::as_str))
            .filter(|i| i.starts_with(prefix))
            .map(str::to_string)
            .collect()
    }

    /// the rules whose id is in `gone` are dropped. true = some were.
    pub fn drop_ids(&mut self, gone: &std::collections::HashSet<String>) -> bool {
        let n = self.list.len();
        self.list.retain(|r| {
            !r.raw
                .get("id")
                .and_then(Value::as_str)
                .is_some_and(|i| gone.contains(i))
        });
        self.list.len() != n
    }

    /// the account's rules replaced ours: the rules of `mine` whose id starts with `prefix` (the ones only
    /// this app could have made) that the account does not hold go back after its own, as long as the list
    /// and its text stay within the caps, unless `acked` has the id: the account held it once, so its
    /// absence now is a delete made elsewhere. true = some went back.
    pub fn keep_missing_of(
        &mut self,
        mine: &Rules,
        prefix: &str,
        acked: &std::collections::HashSet<String>,
    ) -> bool {
        let id = |r: &Rule| r.raw.get("id").and_then(Value::as_str).map(str::to_string);
        let mut put = false;
        for r in &mine.list {
            let Some(rid) = id(r).filter(|i| i.starts_with(prefix) && !acked.contains(i)) else {
                continue;
            };
            if self.list.iter().any(|x| id(x).as_deref() == Some(&rid))
                || self.list.len() >= MAX_RULES
            {
                continue;
            }
            self.list.push(r.clone());
            if self.json().len() > MAX_JSON {
                self.list.pop();
            } else {
                put = true;
            }
        }
        put
    }

    /// the text out, as the desktop reads it.
    pub fn json(&self) -> String {
        Value::Array(self.list.iter().map(|r| r.raw.clone()).collect()).to_string()
    }

    /// the verdict on one line in the tab `chan` ("" = none): rules for every channel go before a
    /// channel's own, the first hide wins, else the first highlight (whose colour and sound it keeps; any
    /// matching highlight can ask to notify).
    pub fn judge(&self, m: &Message, chan: &str) -> Judged {
        let l = Line::new(m);
        let live = || self.list.iter().filter_map(|r| r.c.as_ref());
        let all = live().filter(|c| c.scope == Scope::All);
        let own = live().filter(|c| c.scope != Scope::All);
        let mut first: Option<&Compiled> = None;
        let mut notify = false;
        for c in all.chain(own).filter(|c| c.applies(chan) && c.hits(&l)) {
            if c.hide {
                return Judged {
                    verdict: Verdict::Hide,
                    ..Judged::default()
                };
            }
            notify |= c.notify;
            first.get_or_insert(c);
        }
        match first {
            Some(c) => Judged {
                verdict: Verdict::Mark,
                ink: c.ink,
                sound: c.sound,
                custom: c.custom,
                volume: c.volume,
                notify,
            },
            None => Judged::default(),
        }
    }

    /// a new word rule at the end. `ink` = a name from `INKS` (a highlight only). Err = the locale key of why not.
    pub fn add(
        &mut self,
        id: String,
        action: &str,
        ink: Option<&str>,
        phrase: &str,
    ) -> Result<(), &'static str> {
        if self.list.len() >= MAX_RULES {
            return Err("rule.full");
        }
        let phrase = phrase.trim();
        if phrase.is_empty() || phrase.chars().any(char::is_control) {
            return Err("rule.usage");
        }
        let mut raw = json!({
            "id": id,
            "enabled": true,
            "scope": "all",
            "match": { "type": "keyword", "value": phrase, "caseSensitive": false },
            "action": action,
        });
        if action == "highlight" {
            let hex = INKS
                .iter()
                .find(|c| Some(c.0) == ink.or(Some(DEFAULT_INK)))
                .map_or("#ffff00", |c| c.1);
            raw["color"] = json!(hex);
        }
        let Some(c) = compile(&raw) else {
            return Err("rule.usage");
        };
        self.list.push(Rule { raw, c: Some(c) });
        if self.json().len() > MAX_JSON {
            self.list.pop();
            return Err("rule.full");
        }
        Ok(())
    }

    /// rules from another tool's file ([`foreign`]) at the end: one the list already has is not added
    /// twice, and none goes past the caps. `id` names each new one by its place in the list.
    pub fn merge(&mut self, incoming: Vec<Value>, mut id: impl FnMut(usize) -> String) -> Merged {
        let mut seen: std::collections::HashSet<String> =
            self.list.iter().map(|r| same(&r.raw)).collect();
        let mut m = Merged::default();
        for mut raw in incoming {
            if !seen.insert(same(&raw)) {
                m.duplicate += 1;
                continue;
            }
            if self.list.len() >= MAX_RULES {
                m.no_room += 1;
                continue;
            }
            if let Some(o) = raw.as_object_mut() {
                o.insert("id".into(), json!(id(self.list.len())));
            }
            self.list.push(Rule {
                c: compile(&raw),
                raw,
            });
            if self.json().len() > MAX_JSON {
                self.list.pop();
                m.no_room += 1;
                continue;
            }
            m.added += 1;
        }
        m
    }

    /// the rule a person means: its number in the list, or its id.
    fn find(&self, key: &str) -> Option<usize> {
        match key.parse::<usize>() {
            Ok(n) if (1..=self.list.len()).contains(&n) => Some(n - 1),
            _ => self
                .list
                .iter()
                .position(|r| r.raw.get("id").and_then(Value::as_str) == Some(key)),
        }
    }

    pub fn remove(&mut self, key: &str) -> bool {
        self.find(key).map(|i| self.list.remove(i)).is_some()
    }

    /// a hit also lands in the mentions tab (the desktop's `/rule notify`). a highlight only: a hide has no
    /// line to ring for. Err = the locale key of why not.
    pub fn set_notify(&mut self, key: &str, on: bool) -> Result<(), &'static str> {
        let i = self.find(key).ok_or("rule.no_such")?;
        let r = &mut self.list[i];
        if r.raw.get("action").and_then(Value::as_str) != Some("highlight") {
            return Err("rule.notify_hide");
        }
        if let Some(o) = r.raw.as_object_mut() {
            if on {
                o.insert("notify".into(), json!(true));
            } else {
                o.remove("notify");
            }
        }
        r.c = compile(&r.raw);
        Ok(())
    }

    pub fn enable(&mut self, key: &str, on: bool) -> bool {
        let Some(i) = self.find(key) else {
            return false;
        };
        let r = &mut self.list[i];
        if let Some(o) = r.raw.as_object_mut() {
            o.insert("enabled".into(), json!(on));
        }
        r.c = compile(&r.raw);
        true
    }

    /// earlier = wins; up / down moves a rule one place.
    pub fn shift(&mut self, key: &str, up: bool) -> bool {
        let Some(i) = self.find(key) else {
            return false;
        };
        let j = if up {
            i.checked_sub(1)
        } else {
            Some(i + 1).filter(|&j| j < self.list.len())
        };
        j.map(|j| self.list.swap(i, j)).is_some()
    }

    /// one short line per rule: `number action [colour] phrase`, with what it is not doing said.
    /// `off` / `other` = the words for a rule that is off / not applied here, `ping` = for one that also
    /// lands in mentions.
    pub fn describe(&self, off: &str, other: &str, ping: &str) -> Vec<String> {
        self.list
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let s = |k: &str| r.raw.get(k).and_then(Value::as_str).unwrap_or("?");
                let m = r.raw.get("match");
                let ms = |k: &str| {
                    m.and_then(|m| m.get(k))
                        .and_then(Value::as_str)
                        .unwrap_or("?")
                };
                let val: String = ms("value").chars().take(60).collect();
                let val = match ms("type") {
                    "keyword" | "?" => val,
                    ty => format!("{ty}:{val}"),
                };
                let ink = match &r.c {
                    Some(c) if !c.hide => c.ink.map(|i| INKS[i].0),
                    _ => None,
                };
                let state = match (&r.c, truthy(r.raw.get("enabled"))) {
                    (Some(_), _) => String::new(),
                    (None, false) => format!(" ({off})"),
                    (None, true) => format!(" ({other})"),
                };
                let ink = ink.map(|n| format!(" {n}")).unwrap_or_default();
                let ping = match &r.c {
                    Some(c) if c.notify => format!(" ({ping})"),
                    _ => String::new(),
                };
                format!("{} {}{ink} {val}{state}{ping}", i + 1, s("action"))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Platform;

    fn line(text: &str) -> Message {
        Message {
            platform: Platform::Twitch,
            user: "amy".into(),
            text: text.into(),
            color: None,
            badges: Vec::new(),
            id: None,
            gone: None,
            reply_to: None,
            note: None,
            extra: Default::default(),
            emotes: None,
            tags: Vec::new(),
            heat: 0.0,
            uid: None,
        }
    }

    fn rules(rs: &[Value]) -> Rules {
        Rules::parse(&Value::Array(rs.to_vec()).to_string()).unwrap()
    }

    fn rule(action: &str, val: &str, extra: Value) -> Value {
        let mut r = json!({"id": "x", "enabled": true, "scope": "all", "action": action,
            "match": {"type": "keyword", "value": val}});
        if let Some(o) = extra.as_object() {
            for (k, v) in o {
                r[k] = v.clone();
            }
        }
        r
    }

    #[test]
    fn a_keyword_is_a_whole_word_or_phrase_in_any_case() {
        let r = rules(&[rule("hide", "spoiler alert", json!({}))]);
        assert_eq!(
            r.judge(&line("SPOILER ALERT: he dies"), "").verdict,
            Verdict::Hide
        );
        assert_eq!(
            r.judge(&line("a spoiler alerts"), "").verdict,
            Verdict::Pass
        );
        let r = rules(&[rule("hide", "here", json!({}))]);
        assert_eq!(r.judge(&line("(here)"), "").verdict, Verdict::Hide);
        assert_eq!(r.judge(&line("there hereby"), "").verdict, Verdict::Pass);
        let cs = rules(&[rule(
            "hide",
            "GG",
            json!({"match": {"type": "keyword", "value": "GG", "caseSensitive": true}}),
        )]);
        assert_eq!(cs.judge(&line("gg"), "").verdict, Verdict::Pass);
        assert_eq!(cs.judge(&line("GG"), "").verdict, Verdict::Hide);
    }

    #[test]
    fn the_first_hide_wins_else_the_first_highlight_with_its_colour() {
        let r = rules(&[
            rule("highlight", "gg", json!({"color": "#ff0000"})),
            rule("highlight", "gg", json!({"color": "#00ff00"})),
            rule("hide", "boo", json!({})),
        ]);
        let j = r.judge(&line("gg wp"), "");
        assert_eq!((j.verdict, j.ink), (Verdict::Mark, Some(0)));
        assert_eq!(
            r.judge(&line("gg boo"), "").verdict,
            Verdict::Hide,
            "a hide beats a highlight anywhere in the list"
        );
        assert_eq!(r.judge(&line("hello"), "").verdict, Verdict::Pass);
    }

    #[test]
    fn a_colour_is_the_nearest_of_the_seven_and_too_dark_is_none() {
        let near = |hex: &str| {
            let r = rules(&[rule("highlight", "a", json!({"color": hex}))]);
            r.judge(&line("a"), "").ink
        };
        assert_eq!(near("#f00"), Some(0));
        assert_eq!(near("#ffcc00"), Some(2), "orange reads as yellow");
        assert_eq!(near("#101010"), None, "too dark to see");
        assert_eq!(near("nonsense"), None);
    }

    #[test]
    fn a_rule_the_app_does_not_apply_is_kept_as_it_came() {
        let text = r#"[{"id":"a","enabled":true,"scope":"all","action":"hide","match":{"type":"regex","value":"x+"},"extra":1},
            {"id":"b","enabled":true,"scope":"somechan","action":"hide","match":{"type":"keyword","value":"yo"}},
            {"id":"c","enabled":false,"scope":"all","action":"hide","match":{"type":"keyword","value":"yo"}},
            {"id":"d","enabled":true,"scope":"all","action":"hide","match":{"type":"expr","value":"user:"}}]"#;
        let r = Rules::parse(text).unwrap();
        assert_eq!(
            r.judge(&line("xxx"), "").verdict,
            Verdict::Hide,
            "a regex applies"
        );
        // the channel's own rule, only in its tab; a disabled rule and a malformed expression never
        assert_eq!(r.judge(&line("yo"), "").verdict, Verdict::Pass);
        assert_eq!(r.judge(&line("yo"), "other").verdict, Verdict::Pass);
        assert_eq!(r.judge(&line("yo"), "SomeChan").verdict, Verdict::Hide);
        assert_eq!(Rules::parse(&r.json()).unwrap().json(), r.json());
        assert!(
            r.json().contains(r#""extra":1"#),
            "a field it never reads survives"
        );
        assert_eq!(r.describe("off", "elsewhere", "pings").len(), 4);
        assert!(r.describe("off", "elsewhere", "pings")[3].ends_with("(elsewhere)"));
    }

    #[test]
    fn a_channel_rule_goes_after_the_every_channel_ones() {
        let r = rules(&[
            rule(
                "highlight",
                "gg",
                json!({"scope": "forsen", "color": "#00ff00"}),
            ),
            rule("highlight", "gg", json!({"color": "#ff0000"})),
        ]);
        assert_eq!(
            r.judge(&line("gg"), "forsen").ink,
            Some(0),
            "the global one first"
        );
        assert_eq!(r.judge(&line("gg"), "xqc").ink, Some(0));
        let r = rules(&[
            rule(
                "highlight",
                "gg",
                json!({"scope": "forsen", "color": "#00ff00"}),
            ),
            rule("hide", "gg", json!({"scope": "forsen"})),
        ]);
        assert_eq!(r.judge(&line("gg"), "forsen").verdict, Verdict::Hide);
    }

    #[test]
    fn a_highlight_can_be_made_to_notify_and_a_hide_cannot() {
        let mut r = Rules::default();
        r.add("a".into(), "highlight", None, "gg").unwrap();
        r.add("b".into(), "hide", None, "spoiler").unwrap();
        assert!(!r.judge(&line("gg"), "").notify);
        assert_eq!(r.set_notify("1", true), Ok(()));
        assert!(r.judge(&line("gg"), "").notify);
        assert!(r.describe("off", "x", "pings")[0].ends_with("(pings)"));
        assert!(!r.describe("off", "x", "pings")[1].contains("pings"));
        // the id names it too, and the switch goes back off, leaving no key behind
        assert_eq!(r.set_notify("a", false), Ok(()));
        assert!(!r.judge(&line("gg"), "").notify);
        assert!(!r.json().contains("notify"));
        // a hide has no line to ring for; a rule that is not there is not a hide
        assert_eq!(r.set_notify("2", true), Err("rule.notify_hide"));
        assert_eq!(r.set_notify("3", true), Err("rule.no_such"));
        assert!(!r.json().contains("notify"));
    }

    #[test]
    fn a_highlight_that_notifies_or_has_a_sound_says_so() {
        let r = rules(&[
            rule(
                "highlight",
                "gg",
                json!({"sound": "chime", "soundVolume": 40}),
            ),
            rule("highlight", "wp", json!({"notify": true})),
        ]);
        let j = r.judge(&line("gg wp"), "");
        assert_eq!(
            (j.sound, j.volume, j.notify),
            (Some(Sound::Chime), Some(40), true)
        );
        assert_eq!(r.judge(&line("wp"), "").sound, None);
    }

    #[test]
    fn add_remove_switch_and_move_work_by_number_or_id() {
        let mut r = Rules::default();
        r.add("one".into(), "hide", None, "spoilers").unwrap();
        r.add("two".into(), "highlight", Some("cyan"), "gg wp")
            .unwrap();
        assert_eq!(r.judge(&line("gg wp"), "").ink, Some(5));
        assert_eq!(
            r.add("t".into(), "hide", None, "  ").unwrap_err(),
            "rule.usage"
        );
        assert!(r.shift("2", true));
        assert_eq!(r.describe("off", "x", "pings")[0], "1 highlight cyan gg wp");
        assert!(r.enable("one", false));
        assert_eq!(r.judge(&line("spoilers"), "").verdict, Verdict::Pass);
        assert!(r.enable("one", true));
        assert_eq!(r.judge(&line("spoilers"), "").verdict, Verdict::Hide);
        assert!(r.remove("two") && !r.remove("9"));
        assert_eq!(r.len(), 1);
    }

    #[test]
    fn the_list_is_bounded() {
        let mut r = Rules::default();
        for i in 0..MAX_RULES {
            r.add(format!("i{i}"), "hide", None, &format!("w{i}"))
                .unwrap();
        }
        assert_eq!(
            r.add("z".into(), "hide", None, "more").unwrap_err(),
            "rule.full"
        );
        assert!(Rules::parse(&"[".repeat(10)).is_none());
    }

    #[test]
    fn rules_only_this_app_made_go_back_after_the_accounts_and_nothing_else_does() {
        let mut mine = Rules::default();
        mine.add("tui1".into(), "hide", None, "mine").unwrap();
        mine.add("tui2".into(), "hide", None, "both").unwrap();
        mine.add("d3".into(), "hide", None, "desktops").unwrap();
        let mut theirs = Rules::default();
        theirs.add("tui2".into(), "hide", None, "both").unwrap();
        theirs.add("w9".into(), "highlight", None, "site").unwrap();
        assert!(theirs.keep_missing_of(&mine, "tui", &Default::default()));
        let ids: Vec<_> = serde_json::from_str::<Vec<Value>>(&theirs.json())
            .unwrap()
            .iter()
            .map(|r| r["id"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(
            ids,
            ["tui2", "w9", "tui1"],
            "after the account's, never the desktop's"
        );
        assert!(
            !theirs.keep_missing_of(&mine, "tui", &Default::default()),
            "once"
        );
        // one the account held once and no longer does was deleted elsewhere: it stays gone
        let mut again = Rules::default();
        again.add("w9".into(), "highlight", None, "site").unwrap();
        let acked: std::collections::HashSet<String> =
            ["tui1".to_string(), "tui2".to_string()].into();
        assert!(!again.keep_missing_of(&mine, "tui", &acked));
        assert_eq!(again.len(), 1);
    }
}
