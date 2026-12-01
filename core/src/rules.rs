//! word rules: hide a line or light it up when it holds a word or phrase. the desktop app's rules list,
//! the keyword kind of it (`model/rules.rs`): the list is kept as the `rules` line of the filters file, a
//! JSON array in the desktop's shape, so the two apps can share the file. a rule of another kind
//! (regex, user, badge, expression, one scoped to a channel) is kept as it came and never applied here.
//! a line meets the rules in order: the first hide wins outright, otherwise the first highlight lights it.

use crate::Message;
use serde_json::{json, Value};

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

/// what the rules say of a line: the verdict and, for a highlight, its colour (an index into `INKS`;
/// None = a colour that is not one of the seven, which reads as the plain highlight).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Judged {
    pub verdict: Verdict,
    pub ink: Option<usize>,
}

#[derive(Clone, Debug)]
struct Compiled {
    hide: bool,
    ink: Option<usize>,
    val: String,
    cs: bool,
}

#[derive(Clone, Debug)]
struct Rule {
    /// the rule exactly as the file holds it, so what this app does not use survives a round trip.
    raw: Value,
    /// None = off, or not a word rule for every channel: kept, never applied.
    c: Option<Compiled>,
}

#[derive(Clone, Debug, Default)]
pub struct Rules {
    list: Vec<Rule>,
}

/// what a word is made of, for a keyword's edges: letters, digits, the underscore and combining marks.
fn is_word(c: char) -> bool {
    c.is_alphanumeric()
        || c == '_'
        || matches!(c, '\u{300}'..='\u{36f}' | '\u{1ab0}'..='\u{1aff}' | '\u{1dc0}'..='\u{1dff}' | '\u{20d0}'..='\u{20ff}' | '\u{fe20}'..='\u{fe2f}')
}

/// a keyword is a whole word: on a side where it is itself a word character it may not run on into
/// another, so "here" is in "(here)" and "here-ish" and not in "there" or "hereby". a keyword that
/// starts or ends with a mark or an emoji needs no edge on that side (the desktop's rule).
fn word_at(text: &str, val: &str) -> bool {
    let (pre, post) = (
        val.chars().next().is_some_and(is_word),
        val.chars().next_back().is_some_and(is_word),
    );
    text.match_indices(val).any(|(i, _)| {
        (!pre || !text[..i].chars().next_back().is_some_and(is_word))
            && (!post || !text[i + val.len()..].chars().next().is_some_and(is_word))
    })
}

/// js truthiness, for the fields the desktop tests with `!x`.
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
    if ty != "keyword" || val.is_empty() {
        return None;
    }
    // a rule for one channel is the desktop's; here every rule is for every channel
    match o.get("scope") {
        v if !truthy(v) => {}
        Some(Value::String(s)) if s == "all" => {}
        _ => return None,
    }
    let hide = match o.get("action")?.as_str()? {
        "hide" => true,
        "highlight" => false,
        _ => return None,
    };
    let cs = truthy(m.get("caseSensitive"));
    Some(Compiled {
        hide,
        ink: if hide { None } else { ink_of(o.get("color")) },
        val: if cs {
            val.to_owned()
        } else {
            val.to_lowercase()
        },
        cs,
    })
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

    /// the text out, as the desktop reads it.
    pub fn json(&self) -> String {
        Value::Array(self.list.iter().map(|r| r.raw.clone()).collect()).to_string()
    }

    /// the verdict on one line: the first hide wins, else the first highlight (whose colour it keeps).
    pub fn judge(&self, m: &Message) -> Judged {
        let mut low: Option<String> = None;
        let mut first = None;
        for c in self.list.iter().filter_map(|r| r.c.as_ref()) {
            let hit = if c.cs {
                word_at(&m.text, &c.val)
            } else {
                word_at(low.get_or_insert_with(|| m.text.to_lowercase()), &c.val)
            };
            if !hit {
                continue;
            }
            if c.hide {
                return Judged {
                    verdict: Verdict::Hide,
                    ink: None,
                };
            }
            first.get_or_insert(c.ink);
        }
        match first {
            Some(ink) => Judged {
                verdict: Verdict::Mark,
                ink,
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
    /// `off` / `other` = the words for a rule that is off / not applied here.
    pub fn describe(&self, off: &str, other: &str) -> Vec<String> {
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
                format!("{} {}{ink} {val}{state}", i + 1, s("action"))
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
            r.judge(&line("SPOILER ALERT: he dies")).verdict,
            Verdict::Hide
        );
        assert_eq!(r.judge(&line("a spoiler alerts")).verdict, Verdict::Pass);
        let r = rules(&[rule("hide", "here", json!({}))]);
        assert_eq!(r.judge(&line("(here)")).verdict, Verdict::Hide);
        assert_eq!(r.judge(&line("there hereby")).verdict, Verdict::Pass);
        let cs = rules(&[rule(
            "hide",
            "GG",
            json!({"match": {"type": "keyword", "value": "GG", "caseSensitive": true}}),
        )]);
        assert_eq!(cs.judge(&line("gg")).verdict, Verdict::Pass);
        assert_eq!(cs.judge(&line("GG")).verdict, Verdict::Hide);
    }

    #[test]
    fn the_first_hide_wins_else_the_first_highlight_with_its_colour() {
        let r = rules(&[
            rule("highlight", "gg", json!({"color": "#ff0000"})),
            rule("highlight", "gg", json!({"color": "#00ff00"})),
            rule("hide", "boo", json!({})),
        ]);
        let j = r.judge(&line("gg wp"));
        assert_eq!((j.verdict, j.ink), (Verdict::Mark, Some(0)));
        assert_eq!(
            r.judge(&line("gg boo")).verdict,
            Verdict::Hide,
            "a hide beats a highlight anywhere in the list"
        );
        assert_eq!(r.judge(&line("hello")).verdict, Verdict::Pass);
    }

    #[test]
    fn a_colour_is_the_nearest_of_the_seven_and_too_dark_is_none() {
        let near = |hex: &str| {
            let r = rules(&[rule("highlight", "a", json!({"color": hex}))]);
            r.judge(&line("a")).ink
        };
        assert_eq!(near("#f00"), Some(0));
        assert_eq!(near("#ffcc00"), Some(2), "orange reads as yellow");
        assert_eq!(near("#101010"), None, "too dark to see");
        assert_eq!(near("nonsense"), None);
    }

    #[test]
    fn what_this_app_does_not_apply_is_kept_as_it_came() {
        let text = r#"[{"id":"a","enabled":true,"scope":"all","action":"hide","match":{"type":"regex","value":"x+"},"extra":1},
            {"id":"b","enabled":true,"scope":"somechan","action":"hide","match":{"type":"keyword","value":"yo"}},
            {"id":"c","enabled":false,"scope":"all","action":"hide","match":{"type":"keyword","value":"yo"}}]"#;
        let r = Rules::parse(text).unwrap();
        for t in ["xxx", "yo"] {
            assert_eq!(r.judge(&line(t)).verdict, Verdict::Pass, "{t}");
        }
        assert_eq!(Rules::parse(&r.json()).unwrap().json(), r.json());
        assert!(
            r.json().contains(r#""extra":1"#),
            "a field it never reads survives"
        );
        assert_eq!(r.describe("off", "elsewhere").len(), 3);
    }

    #[test]
    fn add_remove_switch_and_move_work_by_number_or_id() {
        let mut r = Rules::default();
        r.add("one".into(), "hide", None, "spoilers").unwrap();
        r.add("two".into(), "highlight", Some("cyan"), "gg wp")
            .unwrap();
        assert_eq!(r.judge(&line("gg wp")).ink, Some(5));
        assert_eq!(
            r.add("t".into(), "hide", None, "  ").unwrap_err(),
            "rule.usage"
        );
        assert!(r.shift("2", true));
        assert_eq!(r.describe("off", "x")[0], "1 highlight cyan gg wp");
        assert!(r.enable("one", false));
        assert_eq!(r.judge(&line("spoilers")).verdict, Verdict::Pass);
        assert!(r.enable("one", true));
        assert_eq!(r.judge(&line("spoilers")).verdict, Verdict::Hide);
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
}
