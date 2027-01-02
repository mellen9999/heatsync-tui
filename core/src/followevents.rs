//! which followed channels show their event lines (went live, switched game, went offline), and for which
//! games a "switched" line shows: the editing half of the site's `shared/follow-event-filters.ts`. the
//! account holds two settings and heatsync's server applies them before a line is sent, so no app filters
//! anything itself; this only edits them, by the rules the site's list and row menu use, so "shown" and
//! "hidden" mean one thing everywhere.
//!
//!   `followEventChannels` = `{ mode, list }`   mode `all`: every follow shows except the listed channels (a new
//!                                              follow shows); `only`: just the listed ones show (a new follow stays
//!                                              hidden). the list is always the minority
//!   `followEventGames` = `[names]`             empty = every game; else a "switched — X" line shows only for these
//!
//! a channel's key: a twitch login stays bare, any other platform is `platform/login`, always lowercase.

use crate::sanitize;
use serde_json::{json, Value};

pub const CHANNELS_KEY: &str = "followEventChannels";
pub const GAMES_KEY: &str = "followEventGames";
pub const MAX_CHANNELS: usize = 3000;
pub const MAX_GAMES: usize = 200;
pub const MAX_GAME_LEN: usize = 100;
const MAX_KEY_LEN: usize = 48;

/// the stored channels setting. the default is the site's: every follow shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Channels {
    /// mode `only`: the list is what shows. false = mode `all`: the list is what is hidden.
    pub only: bool,
    pub list: Vec<String>,
}

fn bare_twitch(k: &str) -> bool {
    (1..=25).contains(&k.len())
        && k.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

fn other(k: &str) -> bool {
    let Some((p, name)) = k.split_once('/') else {
        return false;
    };
    (p == "kick" || p == "youtube")
        && (1..=40).contains(&name.chars().count())
        && !name.contains(char::is_whitespace)
        && !name.contains('/')
}

/// one list entry as stored: trimmed, lowercase, and a real key; else none.
pub fn clean_key(raw: &str) -> Option<String> {
    let k = raw.trim().to_lowercase();
    (k.len() <= MAX_KEY_LEN && (bare_twitch(&k) || other(&k))).then_some(k)
}

/// a channel as the list holds it: a twitch login bare, any other platform `platform/login`, lowercase; none when it
/// could not be a channel.
pub fn key(platform: crate::Platform, channel: &str) -> Option<String> {
    let login = channel.trim().trim_start_matches('@');
    match platform {
        crate::Platform::Twitch => clean_key(login),
        p => clean_key(&format!("{}/{login}", p.id())),
    }
}

/// the stored value, or none when it is not a well-formed one (wrong shape, a bad entry, too many).
pub fn parse_channels(v: &Value) -> Option<Channels> {
    let o = v.as_object()?;
    if o.keys().any(|k| k != "mode" && k != "list") {
        return None;
    }
    let only = match o.get("mode")?.as_str()? {
        "all" => false,
        "only" => true,
        _ => return None,
    };
    let raw = o.get("list")?.as_array()?;
    if raw.len() > MAX_CHANNELS {
        return None;
    }
    let mut list: Vec<String> = Vec::with_capacity(raw.len());
    for r in raw {
        let k = clean_key(r.as_str()?)?;
        if !list.contains(&k) {
            list.push(k);
        }
    }
    Some(Channels { only, list })
}

impl Channels {
    /// what the account is sent.
    pub fn value(&self) -> Value {
        json!({ "mode": if self.only { "only" } else { "all" }, "list": self.list })
    }

    /// do `key`'s event lines show.
    pub fn shown(&self, key: &str) -> bool {
        self.only == self.list.iter().any(|k| k == key)
    }

    /// `keys` made shown or hidden. `everything`: `keys` is every channel there is (nothing typed to narrow
    /// them), so the answer is the plain mode with an empty list, "show all" / "hide all", which also drops
    /// names the follow list does not hold. else only those keys move, in whichever list the mode keeps.
    /// none = the change would overfill the list.
    pub fn set(&self, keys: &[&str], shown: bool, everything: bool) -> Option<Channels> {
        if everything {
            return Some(Channels {
                only: !shown,
                list: Vec::new(),
            });
        }
        let mut list = self.list.clone();
        // `all` keeps the hidden, `only` keeps the shown: a key joins the list when its wanted answer differs
        // from the mode's
        let joins = if self.only { shown } else { !shown };
        for k in keys {
            let at = list.iter().position(|l| l == k);
            match (joins, at) {
                (true, None) => list.push((*k).to_owned()),
                (false, Some(i)) => {
                    list.remove(i);
                }
                _ => {}
            }
        }
        (list.len() <= MAX_CHANNELS).then_some(Channels {
            only: self.only,
            list,
        })
    }
}

/// a game as compared: spaces folded, lowercase.
pub fn game_key(raw: &str) -> String {
    raw.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// one game name as stored (typed case kept): cleaned, spaces folded; none when empty or too long.
pub fn clean_game(raw: &str) -> Option<String> {
    let name = sanitize::clean(raw)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    (!name.is_empty() && name.chars().count() <= MAX_GAME_LEN).then_some(name)
}

/// the stored games, or none when not a well-formed list.
pub fn parse_games(v: &Value) -> Option<Vec<String>> {
    let a = v.as_array()?;
    if a.len() > MAX_GAMES {
        return None;
    }
    let mut out: Vec<String> = Vec::with_capacity(a.len());
    for r in a {
        let n = clean_game(r.as_str()?)?;
        if !out.iter().any(|g| game_key(g) == game_key(&n)) {
            out.push(n);
        }
    }
    Some(out)
}

/// the list with one name added: none when it is not a name or the list is full; a name already there is a no-op.
pub fn with_game(games: &[String], raw: &str) -> Option<Vec<String>> {
    let name = clean_game(raw)?;
    if games.iter().any(|g| game_key(g) == game_key(&name)) {
        return Some(games.to_vec());
    }
    if games.len() >= MAX_GAMES {
        return None;
    }
    let mut v = games.to_vec();
    v.push(name);
    Some(v)
}

pub fn without_game(games: &[String], raw: &str) -> Vec<String> {
    let k = game_key(raw);
    games.iter().filter(|g| game_key(g) != k).cloned().collect()
}

/// one row of the checklist: the key the list stores and the name the row shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub key: String,
    pub label: String,
}

/// the channels the account follows, off `GET /api/cli/following` (`twitch_username`, `kick_username`): a
/// twitch login is its own key, a kick one `kick/<login>`. a follow with neither is not a channel.
pub fn follows_of(v: &Value) -> Vec<Row> {
    let mut out: Vec<Row> = Vec::new();
    for f in v
        .get("following")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .take(5000)
    {
        let name = f
            .get("display_name")
            .and_then(Value::as_str)
            .map(sanitize::clean)
            .filter(|n| !n.is_empty());
        for (field, prefix) in [("twitch_username", ""), ("kick_username", "kick/")] {
            let Some(login) = f.get(field).and_then(Value::as_str) else {
                continue;
            };
            let Some(key) = clean_key(&format!("{prefix}{}", login.trim().trim_start_matches('@')))
            else {
                continue;
            };
            // a display name only for a name that is the login in other letters (a twitch name can be wholly
            // another string): the label is what the row is searched by
            let label = name
                .clone()
                .filter(|n| prefix.is_empty() && n.to_lowercase() == key)
                .unwrap_or_else(|| key.clone());
            if !out.iter().any(|r| r.key == key) {
                out.push(Row { key, label });
            }
        }
    }
    out
}

/// every follow, plus any listed channel the follow list does not hold (a kick channel hidden from a row
/// menu, a login you unfollowed), so nothing hidden is ever out of reach. sorted by name.
pub fn rows(follows: &[Row], listed: &[String]) -> Vec<Row> {
    let mut out: Vec<Row> = follows.to_vec();
    for k in listed {
        if !out.iter().any(|r| r.key == *k) {
            out.push(Row {
                key: k.clone(),
                label: k.clone(),
            });
        }
    }
    out.sort_by_key(|r| r.label.to_lowercase());
    out
}

/// the rows a search keeps: the label or the key holds every typed word.
pub fn filter(rows: &[Row], query: &str) -> Vec<Row> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    rows.iter()
        .filter(|r| {
            words
                .iter()
                .all(|w| r.label.to_lowercase().contains(w) || r.key.contains(w))
        })
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ch(only: bool, list: &[&str]) -> Channels {
        Channels {
            only,
            list: list.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn the_default_shows_every_follow_and_a_hidden_one_is_listed_in_all_mode() {
        let d = Channels::default();
        assert_eq!(d.value(), json!({"mode": "all", "list": []}));
        assert!(d.shown("x_7"));
        let h = d.set(&["x_7"], false, false).unwrap();
        assert_eq!(h.value(), json!({"mode": "all", "list": ["x_7"]}));
        assert!(!h.shown("x_7") && h.shown("f_one1"));
        assert_eq!(
            h.set(&["x_7"], true, false).unwrap(),
            d,
            "shown again leaves the list"
        );
    }

    #[test]
    fn only_mode_lists_what_shows_and_a_new_follow_stays_hidden() {
        let o = ch(true, &[]);
        assert!(!o.shown("x_7"));
        let s = o.set(&["x_7"], true, false).unwrap();
        assert_eq!(s.value(), json!({"mode": "only", "list": ["x_7"]}));
        assert!(s.shown("x_7") && !s.shown("new"));
    }

    #[test]
    fn show_all_and_hide_all_are_the_plain_modes_with_an_empty_list() {
        let some = ch(false, &["a", "b"]);
        assert_eq!(some.set(&[], true, true).unwrap(), ch(false, &[]));
        assert_eq!(some.set(&[], false, true).unwrap(), ch(true, &[]));
        // narrowed by a search, only those move
        assert_eq!(
            some.set(&["c"], false, false).unwrap(),
            ch(false, &["a", "b", "c"])
        );
    }

    #[test]
    fn a_change_that_overfills_the_list_is_refused() {
        let full = Channels {
            only: false,
            list: (0..MAX_CHANNELS).map(|i| format!("c{i}")).collect(),
        };
        assert!(full.set(&["extra"], false, false).is_none());
        assert!(full.set(&["c1"], false, false).is_some(), "already there");
    }

    #[test]
    fn the_stored_value_is_read_as_the_site_reads_it() {
        assert_eq!(
            parse_channels(&json!({"mode": "only", "list": [" X_7 ", "kick/T_demo_r_1", "x_7"]})),
            Some(ch(true, &["x_7", "kick/t_demo_r_1"]))
        );
        for bad in [
            json!(null),
            json!({"mode": "some", "list": []}),
            json!({"mode": "all"}),
            json!({"mode": "all", "list": ["has space"]}),
            json!({"mode": "all", "list": [], "x": 1}),
            json!({"mode": "all", "list": ["twitch/x_7"]}),
        ] {
            assert!(parse_channels(&bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn games_are_added_once_by_case_and_taken_out_by_the_same_rule() {
        let g = with_game(&[], "  Just   Chatting ").unwrap();
        assert_eq!(g, ["Just Chatting"]);
        assert_eq!(
            with_game(&g, "just chatting").unwrap(),
            g,
            "a repeat is a no-op"
        );
        assert!(with_game(&g, "   ").is_none());
        assert!(with_game(&g, &"x".repeat(101)).is_none());
        assert_eq!(without_game(&g, "JUST CHATTING"), Vec::<String>::new());
        assert_eq!(
            parse_games(&json!(["A", "a", "B"])),
            Some(vec!["A".into(), "B".into()])
        );
        assert!(parse_games(&json!("x")).is_none());
    }

    #[test]
    fn the_follow_list_gives_a_row_per_channel_and_listed_strangers_stay_in_reach() {
        let v = json!({"following": [
            {"id": "1", "username": "x", "display_name": "X_7", "twitch_username": "x_7", "kick_username": "x_7"},
            {"id": "2", "username": "y", "display_name": "Amy", "twitch_username": null, "kick_username": null},
            {"id": "3", "username": "z", "display_name": "Bob", "twitch_username": "bob_"}
        ]});
        let f = follows_of(&v);
        let keys: Vec<&str> = f.iter().map(|r| r.key.as_str()).collect();
        assert_eq!(keys, ["x_7", "kick/x_7", "bob_"]);
        let all = rows(&f, &["kick/zed".into(), "x_7".into()]);
        let order: Vec<&str> = all.iter().map(|r| r.key.as_str()).collect();
        assert_eq!(order, ["bob_", "kick/x_7", "kick/zed", "x_7"]);
        assert_eq!(filter(&all, "ZE").len(), 1);
        assert_eq!(filter(&all, "").len(), 4);
        assert!(filter(&all, "q nomatch").is_empty());
    }
}
