//! a setup brought over from another chat tool, as the site's settings › import reads it
//! (`client/settings/import-foreign.js`): the file each tool writes for its own backup
//!   ffz         backup & restore → save to file   `{version: 2, type: "full", values}`
//!   bttv        settings → export                 `{bttv_settings: {highlightKeywords, blacklistKeywords}}`
//!   chatterino  its settings.json                 `{highlighting, ignore}`
//!   7tv         settings → export                 `{timestamp, settings: [{key, type, value}]}`
//! and its highlights, hidden words and hidden people as rules in the shared shape. what has no rule to
//! land in is counted as left out, never bent into something broader.

use super::pat::reads;
use super::{truthy, INKS};
use serde_json::{json, Value};

const MAX_VALUE: usize = 500;

/// what a file holds: the tool's name, its rules (no id yet) and how many were left out.
#[derive(Debug, Default)]
pub struct Found {
    pub tool: &'static str,
    pub rules: Vec<Value>,
    pub skipped: usize,
}

/// which tool wrote this file, or None.
pub fn tool(d: &Value) -> Option<&'static str> {
    let o = d.as_object()?;
    if o.get("version").and_then(Value::as_f64) == Some(2.0)
        && o.get("type").and_then(Value::as_str) == Some("full")
        && o.get("values").is_some_and(Value::is_object)
    {
        return Some("ffz");
    }
    if o.get("bttv_settings").is_some_and(Value::is_object) {
        return Some("bttv");
    }
    if let Some(Value::Array(s)) = o.get("settings") {
        if s.iter().all(|e| {
            e.get("key").is_some_and(Value::is_string)
                && e.get("type").is_some()
                && e.get("timestamp").is_some()
        }) {
            return Some("7tv");
        }
    }
    if o.get("highlighting").is_some_and(Value::is_object)
        || d.pointer("/ignore/phrases").is_some_and(Value::is_array)
    {
        return Some("chatterino");
    }
    None
}

pub fn read(d: &Value) -> Option<Found> {
    let tool = tool(d)?;
    let mut out = Found {
        tool,
        ..Found::default()
    };
    match tool {
        "ffz" => ffz(d, &mut out),
        "bttv" => bttv(d, &mut out),
        "7tv" => seventv(d, &mut out),
        _ => chatterino(d, &mut out),
    }
    Some(out)
}

fn list(v: Option<&Value>) -> &[Value] {
    v.and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

fn s<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    v.get(k).and_then(Value::as_str)
}

/// ffz keeps an entry's fields under `v`.
fn inner<'a>(e: &'a Value, k: &str) -> Option<&'a str> {
    e.get("v").and_then(|v| s(v, k))
}

fn ffz(d: &Value, out: &mut Found) {
    let Some(v) = d.get("values").and_then(Value::as_object) else {
        return;
    };
    // a profile other than the default is on for some channels only; here it would apply everywhere
    for (k, val) in v {
        let other = k
            .strip_prefix("p:")
            .and_then(|r| r.split_once(':'))
            .is_some_and(|(n, rest)| {
                !n.is_empty()
                    && n.bytes().all(|b| b.is_ascii_digit())
                    && n != "0"
                    && rest.starts_with("chat.filtering.highlight-basic-")
            });
        if other {
            out.skipped += list(Some(val)).len();
        }
    }
    let get = |name: &str| list(v.get(&format!("p:0:chat.filtering.{name}")));
    let term = |out: &mut Found, e: &Value, action: &str| {
        let Some(t) = e.get("v") else { return };
        let Some(val) = s(t, "v") else { return };
        if action == "highlight" && t.get("h") == Some(&Value::Bool(false)) {
            out.skipped += 1;
            return;
        }
        let cs = truthy(t.get("s"));
        let c = s(t, "c");
        match s(t, "t").filter(|t| !t.is_empty()).unwrap_or("text") {
            "glob" => out.skipped += 1,
            "regex" | "raw" => add(out, action, "regex", Some(val), cs, c, Extra::default()),
            // whole-word unless switched off (ffz's default for a text term)
            _ if t.get("w") == Some(&Value::Bool(false)) => {
                let re = regex::escape(val);
                add(out, action, "regex", Some(&re), cs, c, Extra::default());
            }
            _ => add(out, action, "keyword", Some(val), cs, c, Extra::default()),
        }
    };
    for e in get("highlight-basic-terms") {
        term(out, e, "highlight");
    }
    for e in get("highlight-basic-blocked") {
        term(out, e, "hide");
    }
    for e in get("highlight-basic-users") {
        person(
            out,
            "highlight",
            inner(e, "v"),
            inner(e, "c"),
            inner(e, "t"),
        );
    }
    for e in get("highlight-basic-users-blocked") {
        person(out, "hide", inner(e, "v"), None, inner(e, "t"));
    }
    for e in get("highlight-basic-badges") {
        let (v, c) = (inner(e, "v"), inner(e, "c"));
        add(out, "highlight", "badge", v, false, c, Extra::default());
    }
    for e in get("highlight-basic-badges-blocked") {
        add(
            out,
            "hide",
            "badge",
            inner(e, "v"),
            false,
            None,
            Extra::default(),
        );
    }
}

fn bttv(d: &Value, out: &mut Found) {
    let Some(st) = d.get("bttv_settings") else {
        return;
    };
    for (bag, action) in [
        ("highlightKeywords", "highlight"),
        ("blacklistKeywords", "hide"),
    ] {
        let Some(bag) = st.get(bag).and_then(Value::as_object) else {
            continue;
        };
        for k in bag.values() {
            let Some(kw) = s(k, "keyword").map(str::trim) else {
                continue;
            };
            let c = s(k, "color");
            if !list(k.get("channels")).is_empty() {
                out.skipped += 1;
                continue;
            }
            // `~/body/flags`
            let re = kw
                .strip_prefix("~/")
                .and_then(|r| r.rsplit_once('/'))
                .filter(|(_, f)| f.bytes().all(|b| b.is_ascii_lowercase()))
                .map(|(b, _)| b);
            match k.get("type").and_then(Value::as_f64) {
                Some(3.0) => person(out, action, Some(kw), c, Some("text")),
                Some(4.0) if re.is_some() => out.skipped += 1,
                Some(4.0) => add(out, action, "badge", Some(kw), false, c, Extra::default()),
                Some(0.0 | 1.0 | 2.0) => {
                    // bttv matches every keyword without regard to case
                    if let Some(re) = re {
                        add(out, action, "regex", Some(re), false, c, Extra::default());
                    } else if let Some(exact) = kw
                        .strip_prefix('<')
                        .and_then(|r| r.strip_suffix('>'))
                        .filter(|e| !e.is_empty())
                    {
                        let re = format!("^{}$", regex::escape(exact));
                        add(out, action, "regex", Some(&re), false, c, Extra::default());
                    } else if kw.contains('*') {
                        out.skipped += 1;
                    } else {
                        add(out, action, "keyword", Some(kw), false, c, Extra::default());
                    }
                }
                _ => out.skipped += 1,
            }
        }
    }
    if st.get("highlightKeywords").is_some_and(Value::is_string)
        || st.get("blacklistKeywords").is_some_and(Value::is_string)
    {
        out.skipped += 1;
    }
}

fn chatterino(d: &Value, out: &mut Found) {
    let h = d.get("highlighting");
    // rows chatterino draws by itself (your name, whispers, subs, first messages) are its own built-ins
    const BUILTIN: [&str; 8] = [
        "yourusername",
        "whispers",
        "subscriptions",
        "redeemedhighlight",
        "firstmessage",
        "elevatedmessage",
        "threadmessage",
        "automod",
    ];
    let builtin = |r: &Value, k: &str| s(r, k).is_some_and(|v| BUILTIN.contains(&v));
    if let Some(rows) = h
        .and_then(|h| h.get("highlights2"))
        .and_then(Value::as_array)
    {
        for r in rows.iter().filter(|r| r.is_object()) {
            if builtin(r, "id") || builtin(r, "type") {
                continue;
            }
            let c = argb(r.get("backgroundColor"));
            let c = c.as_deref();
            let x = Extra {
                notify: r.get("showInMentions") == Some(&Value::Bool(true)),
                off: r.get("enabled") == Some(&Value::Bool(false)),
            };
            match s(r, "type") {
                Some("message") => {
                    let ty = if truthy(r.get("regex")) {
                        "regex"
                    } else {
                        "keyword"
                    };
                    let cs = truthy(r.get("caseSensitive"));
                    add(out, "highlight", ty, s(r, "pattern"), cs, c, x);
                }
                Some("user") => add(out, "highlight", "user", s(r, "username"), false, c, x),
                Some("badge") => add(out, "highlight", "badge", s(r, "badgeName"), false, c, x),
                // a kind of its own (a filter) counts only when something was written into it
                _ if s(r, "pattern").is_some_and(|p| !p.trim().is_empty()) => out.skipped += 1,
                _ => {}
            }
        }
    } else {
        let old = |k: &str| list(h.and_then(|h| h.get(k)));
        let x = |r: &Value| Extra {
            notify: r.get("showInMentions") == Some(&Value::Bool(true)),
            off: false,
        };
        for r in old("highlights") {
            let ty = if truthy(r.get("regex")) {
                "regex"
            } else {
                "keyword"
            };
            let (p, cs, c) = (s(r, "pattern"), truthy(r.get("case")), argb(r.get("color")));
            add(out, "highlight", ty, p, cs, c.as_deref(), x(r));
        }
        for r in old("users") {
            let ty = if truthy(r.get("regex")) {
                "regex_user"
            } else {
                "user"
            };
            let c = argb(r.get("color"));
            add(
                out,
                "highlight",
                ty,
                s(r, "pattern"),
                false,
                c.as_deref(),
                x(r),
            );
        }
        for r in old("badges") {
            let c = argb(r.get("color"));
            add(
                out,
                "highlight",
                "badge",
                s(r, "name"),
                false,
                c.as_deref(),
                x(r),
            );
        }
    }
    for p in list(d.pointer("/ignore/phrases")) {
        let Some(pat) = s(p, "pattern") else { continue };
        if p.get("isBlock") == Some(&Value::Bool(false)) {
            out.skipped += 1;
            continue;
        }
        let ty = if truthy(p.get("regex")) {
            "regex"
        } else {
            "keyword"
        };
        let cs = truthy(p.get("caseSensitive"));
        add(out, "hide", ty, Some(pat), cs, None, Extra::default());
    }
    out.skipped += list(h.and_then(|h| h.get("blacklist")))
        .iter()
        .filter(|b| s(b, "pattern").is_some())
        .count();
}

fn seventv(d: &Value, out: &mut Found) {
    let entry = list(d.get("settings"))
        .iter()
        .find(|e| s(e, "key") == Some("highlights.custom"));
    for pair in list(entry.and_then(|e| e.get("value"))) {
        let Some(e) = pair.get(1).filter(|_| pair.is_array()) else {
            continue;
        };
        let Some(p) = s(e, "pattern") else { continue };
        let c = s(e, "color");
        let x = Extra::default();
        if truthy(e.get("username")) {
            add(out, "highlight", "user", Some(p), false, c, x);
        } else if truthy(e.get("badge")) {
            add(out, "highlight", "badge", Some(p), false, c, x);
        } else if truthy(e.get("regexp")) {
            // 7tv runs a regex without regard to case
            add(out, "highlight", "regex", Some(p), false, c, x);
        } else {
            // and finds a phrase anywhere in a line, not as a whole word
            let cs = truthy(e.get("caseSensitive"));
            add(out, "highlight", "regex", Some(&regex::escape(p)), cs, c, x);
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Extra {
    notify: bool,
    off: bool,
}

fn person(out: &mut Found, action: &str, name: Option<&str>, c: Option<&str>, ty: Option<&str>) {
    if name.is_none() {
        return;
    }
    if ty.is_some_and(|t| !t.is_empty() && t != "text") {
        out.skipped += 1;
        return;
    }
    add(out, action, "user", name, false, c, Extra::default());
}

fn add(
    out: &mut Found,
    action: &str,
    ty: &str,
    value: Option<&str>,
    cs: bool,
    color: Option<&str>,
    x: Extra,
) {
    let Some(v) = value.map(str::trim) else {
        return;
    };
    if ty == "regex_user" {
        out.skipped += 1;
        return;
    }
    let v = match ty {
        "user" => v.strip_prefix('@').unwrap_or(v).to_lowercase(),
        "badge" => v.to_lowercase(),
        _ => v.to_owned(),
    };
    if v.is_empty() {
        return;
    }
    if v.chars().count() > MAX_VALUE || v.chars().any(char::is_control) {
        out.skipped += 1;
        return;
    }
    if ty == "regex" && !reads(&v, !cs) {
        out.skipped += 1;
        return;
    }
    let mut rule = json!({
        "enabled": !x.off,
        "match": { "type": ty, "value": v, "caseSensitive": cs },
        "action": action,
        "scope": "all",
    });
    if action == "highlight" {
        rule["color"] = json!(nearest(color));
        if x.notify {
            rule["notify"] = json!(true);
        }
    }
    out.rules.push(rule);
}

/// chatterino writes a colour alpha first (`#AARRGGBB`, qt's order), or `none`.
fn argb(c: Option<&Value>) -> Option<String> {
    let c = c?.as_str()?.trim();
    match c.strip_prefix('#') {
        _ if c == "none" => None,
        Some(h) if h.len() == 8 && h.bytes().all(|b| b.is_ascii_hexdigit()) => {
            Some(format!("#{}", &h[2..]))
        }
        _ => Some(c.to_owned()),
    }
}

/// `#rgb`, `#rrggbb`, `#rrggbbaa` or `rgb()` / `rgba()`: the nearest of the rule colours;
/// none is the default yellow.
fn nearest(c: Option<&str>) -> &'static str {
    let Some([r, g, b]) = c.and_then(rgb) else {
        return "#ffff00";
    };
    let d = |p: [u8; 3]| {
        let sq = |a: i64, b: u8| (a - i64::from(b)).pow(2);
        sq(r, p[0]) + sq(g, p[1]) + sq(b, p[2])
    };
    INKS.iter()
        .min_by_key(|i| d(i.2))
        .map_or("#ffff00", |i| i.1)
}

fn rgb(c: &str) -> Option<[i64; 3]> {
    let c = c.trim();
    if let Some(h) = c.strip_prefix('#') {
        let d: Vec<i64> = h
            .chars()
            .map(|c| c.to_digit(16).map(i64::from))
            .collect::<Option<_>>()?;
        return match d.len() {
            3 => Some([d[0] * 17, d[1] * 17, d[2] * 17]),
            6 | 8 => Some([d[0] * 16 + d[1], d[2] * 16 + d[3], d[4] * 16 + d[5]]),
            _ => None,
        };
    }
    let low = c.to_ascii_lowercase();
    let body = low
        .strip_prefix("rgba(")
        .or_else(|| low.strip_prefix("rgb("))?;
    let mut parts = body.splitn(4, ',');
    let mut n = || -> Option<i64> {
        let p = parts.next()?.trim_start();
        let digits: String = p.chars().take_while(char::is_ascii_digit).collect();
        digits.parse().ok()
    };
    Some([n()?, n()?, n()?])
}

#[cfg(test)]
mod tests {
    use super::super::{Rules, Verdict, MAX_RULES};
    use super::*;
    use crate::{Message, Platform};

    fn fx(name: &str) -> Value {
        let text = match name {
            "ffz" => include_str!("../../tests/fixtures/settings-import/ffz.json"),
            "bttv" => include_str!("../../tests/fixtures/settings-import/bttv.json"),
            "chatterino" => {
                include_str!("../../tests/fixtures/settings-import/chatterino-settings.json")
            }
            _ => include_str!("../../tests/fixtures/settings-import/7tv.json"),
        };
        serde_json::from_str(text).unwrap()
    }

    fn has(f: &Found, action: &str, ty: &str, v: &str) -> Option<Value> {
        f.rules
            .iter()
            .find(|r| r["action"] == action && r["match"]["type"] == ty && r["match"]["value"] == v)
            .cloned()
    }

    /// these rules alone, on a line by `user`: (hidden, lit).
    fn verdict(f: &Found, user: &str, text: &str) -> (bool, bool) {
        let mut rules = Rules::default();
        let mut n = 0;
        rules.merge(f.rules.clone(), |_| {
            n += 1;
            format!("t{n}")
        });
        let m = Message {
            platform: Platform::Twitch,
            user: user.into(),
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
        };
        let v = rules.judge(&m, "").verdict;
        (v == Verdict::Hide, v == Verdict::Mark)
    }

    #[test]
    fn knows_each_tool_by_its_own_file_and_nothing_else() {
        assert_eq!(tool(&fx("ffz")), Some("ffz"));
        assert_eq!(tool(&fx("bttv")), Some("bttv"));
        assert_eq!(tool(&fx("chatterino")), Some("chatterino"));
        assert_eq!(tool(&fx("7tv")), Some("7tv"));
        let no = |v: Value| assert_eq!(tool(&v), None, "{v}");
        no(json!({"kind": "heatsync-settings", "version": 1, "settings": {}}));
        no(json!({"version": 2, "type": "profile", "values": {}}));
        no(json!([]));
        no(Value::Null);
    }

    #[test]
    fn ffz_brings_words_people_and_badges_and_counts_a_glob() {
        let f = read(&fx("ffz")).unwrap();
        assert_eq!(
            has(&f, "highlight", "keyword", "examplestreamer").unwrap()["color"],
            "#ff0000"
        );
        assert_eq!(
            has(&f, "highlight", "keyword", "GG").unwrap()["match"]["caseSensitive"],
            true
        );
        assert!(has(&f, "highlight", "regex", "^!(?:giveaway|raffle)\\b").is_some());
        assert!(has(&f, "highlight", "user", "examplefriend").is_some());
        assert!(has(&f, "highlight", "badge", "vip").is_some());
        assert!(has(&f, "hide", "keyword", "examplespam").is_some());
        assert!(has(&f, "hide", "user", "examplespammer").is_some());
        assert!(has(&f, "hide", "badge", "bits").is_some());
        assert_eq!(f.skipped, 1);
        assert!(verdict(&f, "x", "hi examplestreamer!").1);
        assert!(!verdict(&f, "x", "gg").1, "GG is case-sensitive");
        assert!(verdict(&f, "x", "buy examplespam now").0);
        assert!(verdict(&f, "examplespammer", "hello").0);
        assert!(verdict(&f, "examplefriend", "hello").1);

        let mut d = fx("ffz");
        d["values"]["p:3:chat.filtering.highlight-basic-terms"] =
            json!([{"v": {"t": "text", "v": "onlyhere"}}]);
        let f = read(&d).unwrap();
        assert!(has(&f, "highlight", "keyword", "onlyhere").is_none());
        assert_eq!(f.skipped, 2);
    }

    #[test]
    fn bttv_reads_its_syntax_and_leaves_out_what_would_reach_wider() {
        let f = read(&fx("bttv")).unwrap();
        assert!(has(&f, "highlight", "keyword", "examplestreamer").is_some());
        assert!(has(&f, "highlight", "regex", "^!(?:giveaway|raffle)\\b").is_some());
        assert_eq!(
            has(&f, "highlight", "user", "examplefriend").unwrap()["color"],
            "#00ff00"
        );
        assert!(has(&f, "hide", "keyword", "examplespam").is_some());
        assert!(has(&f, "hide", "user", "examplespammer").is_some());
        // one channel only, a glob, a badge pattern
        assert_eq!(f.skipped, 3);
        let one = read(
            &json!({"bttv_settings": {"highlightKeywords": {"0": {"type": 0, "keyword": "<gg>"}}}}),
        )
        .unwrap();
        assert!(verdict(&one, "x", "GG").1);
        assert!(
            !verdict(&one, "x", "gg wp").1,
            "an exact phrase is the whole line"
        );
    }

    #[test]
    fn chatterino_brings_colour_and_mentions_and_leaves_its_built_ins() {
        let f = read(&fx("chatterino")).unwrap();
        let s = has(&f, "highlight", "keyword", "examplestreamer").unwrap();
        assert_eq!(
            (s["color"].as_str(), s["notify"].as_bool()),
            (Some("#ff0000"), Some(true))
        );
        assert_eq!(
            has(&f, "highlight", "keyword", "GG").unwrap()["match"]["caseSensitive"],
            true
        );
        assert!(has(&f, "highlight", "regex", "^!(?:giveaway|raffle)\\b").is_some());
        // #7f8888ff is alpha first: the terminal has that blue
        assert_eq!(
            has(&f, "highlight", "user", "examplefriend").unwrap()["color"],
            "#8888ff"
        );
        assert!(has(&f, "highlight", "badge", "vip").is_some());
        assert!(has(&f, "hide", "keyword", "examplespam").is_some());
        assert!(!f
            .rules
            .iter()
            .any(|r| r["match"]["value"] == "yourusername"));
        // a replace-with phrase and a highlight exception
        assert_eq!(f.skipped, 2);

        let off = read(&json!({"highlighting": {"highlights2": [{"id": "x", "type": "message", "pattern": "quiet", "enabled": false}]}}))
            .unwrap();
        assert_eq!(off.rules[0]["enabled"], false);
        let old = read(&json!({"highlighting": {"highlights": [{"pattern": "oldword", "showInMentions": true}], "users": [{"pattern": "oldfriend"}]}}))
            .unwrap();
        assert_eq!(
            has(&old, "highlight", "keyword", "oldword").unwrap()["notify"],
            true
        );
        assert!(has(&old, "highlight", "user", "oldfriend").is_some());
        let kinds = read(&json!({"highlighting": {"highlights2": [
            {"id": "automod", "type": "automod", "enabled": true},
            {"id": "f", "type": "filter", "pattern": "author.subbed && message.length > 5"},
        ]}}))
        .unwrap();
        assert_eq!((kinds.rules.len(), kinds.skipped), (0, 1));
    }

    #[test]
    fn seventv_finds_a_phrase_inside_a_word() {
        let f = read(&fx("7tv")).unwrap();
        assert!(has(&f, "highlight", "user", "examplefriend").is_some());
        assert!(has(&f, "highlight", "badge", "vip").is_some());
        let re = has(&f, "highlight", "regex", "^!(?:giveaway|raffle)\\b").unwrap();
        assert_eq!(re["match"]["caseSensitive"], false);
        assert!(verdict(&f, "x", "theexamplestreamerfan").1);
    }

    #[test]
    fn a_bad_regex_a_huge_value_and_junk_are_left_out_without_a_panic() {
        let one = |p: Value| read(&json!({"highlighting": {"highlights2": [p]}})).unwrap();
        let bad = one(json!({"id": "a", "type": "message", "pattern": "(?i)bad(", "regex": true}));
        assert_eq!((bad.rules.len(), bad.skipped), (0, 1));
        let big = one(json!({"id": "a", "type": "message", "pattern": "x".repeat(600)}));
        assert_eq!((big.rules.len(), big.skipped), (0, 1));
        read(&json!({"version": 2, "type": "full", "values": {"p:0:chat.filtering.highlight-basic-terms": [null, 4, {"v": null}, {"v": {"v": 7}}]}})).unwrap();
        read(&json!({"bttv_settings": {"highlightKeywords": {"a": null, "b": {"keyword": 3}}}}))
            .unwrap();
        read(&json!({"timestamp": 1, "settings": [{"key": "highlights.custom", "type": "object", "timestamp": 1, "value": [null, [1, null]]}]})).unwrap();
    }

    #[test]
    fn a_second_import_adds_nothing_and_the_cap_holds() {
        let f = read(&fx("ffz")).unwrap();
        let mut rules = Rules::default();
        let once = rules.merge(f.rules.clone(), |i| format!("a{i}"));
        assert_eq!(once.added, f.rules.len());
        let twice = rules.merge(f.rules.clone(), |i| format!("b{i}"));
        assert_eq!((twice.added, twice.duplicate), (0, f.rules.len()));

        let mut full = Rules::default();
        for i in 0..MAX_RULES - 2 {
            full.add(format!("m{i}"), "hide", None, &format!("w{i}"))
                .unwrap();
        }
        let m = full.merge(f.rules.clone(), |i| format!("c{i}"));
        assert_eq!(
            (m.added, m.no_room, full.len()),
            (2, f.rules.len() - 2, MAX_RULES)
        );
    }

    #[test]
    fn colours_land_on_the_nearest_ink() {
        assert_eq!(nearest(Some("#ee1111")), "#ff0000");
        assert_eq!(nearest(Some("#0f0")), "#00ff00");
        assert_eq!(nearest(Some("rgba(0, 250, 250, 0.5)")), "#00ffff");
        assert_eq!(nearest(Some("#ff00ff80")), "#ff00ff");
        assert_eq!(nearest(Some("")), "#ffff00");
        assert_eq!(nearest(None), "#ffff00");
    }
}
