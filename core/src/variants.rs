//! holiday emotes first, the fetched half: the season's own picture of an emote name (the santa-hat
//! KEKW that is also called KEKW), asked of heatsync's `GET /api/emotes/season-variants?season=&names=`
//! and kept for the run. asked only while the setting is on and a season is in force, on a tab press,
//! with the season and the names the offer lists: nothing of yours, no login. nothing waits for it: an
//! answer that lands late joins the open list the way a search answer does, and the law reads what is
//! kept here through its `variants` ctx field.
//!
//! every answer is hostile: a row is read only when it is a 7tv picture of that exact name, its address
//! is made here from its id (never fetched as given), and the caller clears its id against heatsync's
//! content flags before anything is kept.

use std::collections::{HashMap, HashSet};

use serde_json::Value;

use crate::emote::{self, Emote};
use crate::seasons::Season;

/// the route's own bound on names per ask.
pub const BATCH: usize = 100;
/// what an emote name may hold (the route's own alphabet), at most this long.
const MAX_NAME: usize = 50;
/// a name asked and not answered waits this long before it is asked again.
const COOL_SECS: u64 = 60;
/// names kept in all: a long run over many rooms never grows without end.
const KEEP: usize = 4000;

/// can this name leave the machine: the route's own alphabet.
pub fn valid_name(n: &str) -> bool {
    (1..=MAX_NAME).contains(&n.len())
        && n.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b':' | b'.'))
}

/// the url of an ask: the season and the names, nothing else.
pub fn path(season: Season, names: &[String]) -> String {
    format!(
        "/api/emotes/season-variants?season={}&names={}",
        season.name(),
        names.join(",")
    )
}

/// what has been learned this run: a name with a picture, or a name known to have none.
#[derive(Default)]
pub struct Variants {
    known: HashMap<(Season, String), Option<Emote>>,
    cooling: HashMap<(Season, String), u64>,
    learned: HashSet<Season>,
}

impl Variants {
    /// something was learned for this season: the law is handed no `variants` before that, so nothing changes.
    pub fn any(&self, season: Season) -> bool {
        self.learned.contains(&season)
    }

    /// the season's picture of `name`, when one is kept.
    pub fn get(&self, season: Season, name: &str) -> Option<&Emote> {
        self.known
            .get(&(season, name.to_string()))
            .and_then(Option::as_ref)
    }

    /// the names nothing is known about yet (and not asked a minute ago), in asks of at most [`BATCH`].
    pub fn due<'a>(
        &mut self,
        season: Season,
        names: impl IntoIterator<Item = &'a str>,
        now: u64,
    ) -> Vec<Vec<String>> {
        let mut seen = HashSet::new();
        let mut todo: Vec<String> = Vec::new();
        for n in names {
            let k = (season, n.to_string());
            if !valid_name(n)
                || self.known.contains_key(&k)
                || self.cooling.get(&k).is_some_and(|&t| t > now)
                || !seen.insert(n)
            {
                continue;
            }
            self.cooling.insert(k, now + COOL_SECS);
            todo.push(n.to_string());
        }
        // a lost ask is forgotten with its minute
        self.cooling.retain(|_, t| *t > now);
        todo.chunks(BATCH).map(<[_]>::to_vec).collect()
    }

    /// an answer: true when it taught something (a name with a picture), so the caller offers again.
    pub fn learn(&mut self, season: Season, found: Vec<(String, Option<Emote>)>) -> bool {
        let mut new = false;
        for (name, v) in found {
            if !valid_name(&name) {
                continue;
            }
            new |= v.is_some();
            self.cooling.remove(&(season, name.clone()));
            if self.known.len() >= KEEP && !self.known.contains_key(&(season, name.clone())) {
                // full: what is kept stays, the rest is asked again when it is wanted
                continue;
            }
            self.known.insert((season, name), v);
        }
        if new {
            self.learned.insert(season);
        }
        new
    }

    /// every name kept with a picture for the season.
    pub fn names(&self, season: Season) -> impl Iterator<Item = &str> {
        self.known
            .iter()
            .filter(move |((s, _), v)| *s == season && v.is_some())
            .map(|((_, n), _)| n.as_str())
    }
}

/// the route's answer for the names asked: a name it does not mention in a `partial` answer is left out (asked
/// again later); in a whole answer it has none (the site answers `{ "variants": {} }` while no time zone is in
/// the season); one it answers with null, or with anything that is not a 7tv picture of that exact name, has none.
/// the emote is the season's own: tagged for it, its address made from its id.
pub fn parse(v: &Value, season: Season, asked: &[String]) -> Vec<(String, Option<Emote>)> {
    let Some(map) = v.get("variants").and_then(Value::as_object) else {
        return Vec::new();
    };
    let partial = v.get("partial").and_then(Value::as_bool) == Some(true);
    asked
        .iter()
        .filter_map(|n| match map.get(n) {
            Some(row) => Some((n.clone(), row_of(row, season, n))),
            None => (!partial).then(|| (n.clone(), None)),
        })
        .collect()
}

fn row_of(row: &Value, season: Season, name: &str) -> Option<Emote> {
    if crate::cw::flagged(row)
        || row.get("name")?.as_str()? != name
        || row.get("provider")?.as_str()? != "7tv"
    {
        return None;
    }
    let id = row.get("id")?.as_str()?;
    let url = crate::catalog::address("7tv", id, "")?;
    let zero_width = row.get("zeroWidth").and_then(Value::as_bool) == Some(true);
    let mut e = emote::msg_ref(name, &url, "7tv", zero_width)?;
    e.id = id.to_string();
    e.animated = row.get("animated").and_then(Value::as_bool) == Some(true);
    e.season = Some(season);
    Some(e)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const X: Season = Season::Christmas;
    const ID: &str = "01H0000000000000000000ABCD";

    fn asked(n: &[&str]) -> Vec<String> {
        n.iter().map(|&s| s.to_string()).collect()
    }

    #[test]
    fn a_good_row_is_kept_and_everything_else_is_a_name_with_none() {
        let v = json!({ "partial": true, "variants": {
            "KEKW": { "name": "KEKW", "url": "https://evil.example/x.webp", "provider": "7tv", "id": ID, "animated": true, "zeroWidth": true },
            "Pog": null,
            "Wrong": { "name": "Other", "provider": "7tv", "id": ID },
            "Odd": { "name": "Odd", "provider": "bttv", "id": ID },
            "BadId": { "name": "BadId", "provider": "7tv", "id": "../x" },
            "Flagged": { "name": "Flagged", "provider": "7tv", "id": ID, "nsfw": true },
        }});
        let got = parse(
            &v,
            X,
            &asked(&["KEKW", "Pog", "Wrong", "Odd", "BadId", "Flagged", "Left"]),
        );
        assert_eq!(
            got.len(),
            6,
            "a name the route did not mention is left out, to be asked again"
        );
        let e = got[0].1.as_ref().unwrap();
        assert_eq!(
            e.url,
            format!("https://cdn.7tv.app/emote/{ID}/1x.webp"),
            "made here, never the answer's"
        );
        assert_eq!((e.provider.as_str(), e.id.as_str()), ("7tv", ID));
        assert!(e.zero_width && e.animated && e.season == Some(X));
        assert!(got[1..].iter().all(|(_, v)| v.is_none()));
        assert!(parse(&json!({ "variants": 3 }), X, &asked(&["KEKW"])).is_empty());
        assert!(parse(&Value::Null, X, &asked(&["KEKW"])).is_empty());
    }

    #[test]
    fn an_empty_whole_answer_is_plain_for_every_name_and_never_asked_again() {
        let mut s = Variants::default();
        let got = parse(&json!({ "variants": {} }), X, &asked(&["KEKW", "Pog"]));
        assert_eq!(got.len(), 2);
        assert!(got.iter().all(|(_, v)| v.is_none()));
        assert!(!s.learn(X, got), "nothing to offer, no error");
        assert!(
            s.due(X, ["KEKW", "Pog"], 10_000_000).is_empty(),
            "known as none: no retry"
        );
        let part = parse(
            &json!({ "variants": {}, "partial": true }),
            X,
            &asked(&["KEKW"]),
        );
        assert!(
            part.is_empty(),
            "a partial answer leaves the name to be asked again"
        );
    }

    #[test]
    fn names_are_asked_once_in_hundreds_and_never_with_a_bad_character() {
        let mut s = Variants::default();
        let names: Vec<String> = (0..250).map(|i| format!("n{i}")).collect();
        let all: Vec<&str> = names
            .iter()
            .map(String::as_str)
            .chain(["bad name", "n1", "a,b"])
            .collect();
        let b = s.due(X, all.iter().copied(), 0);
        assert_eq!(b.iter().map(Vec::len).collect::<Vec<_>>(), [100, 100, 50]);
        assert!(
            s.due(X, ["n1", "n2"], 10).is_empty(),
            "a minute's wait before the same name is asked again"
        );
        assert_eq!(s.due(X, ["n1"], 61).len(), 1);
    }

    #[test]
    fn a_learned_name_is_never_asked_again_and_a_none_still_counts_as_known() {
        let mut s = Variants::default();
        let e = parse(
            &json!({"variants": {"KEKW": {"name": "KEKW", "provider": "7tv", "id": ID}}}),
            X,
            &asked(&["KEKW"]),
        );
        assert!(!s.any(X));
        assert!(
            !s.learn(X, vec![("Pog".into(), None)]),
            "none teaches nothing to offer"
        );
        assert!(!s.any(X));
        assert!(s.learn(X, e));
        assert!(s.any(X) && !s.any(Season::Halloween));
        assert!(s.get(X, "KEKW").is_some() && s.get(X, "Pog").is_none());
        assert!(s.due(X, ["KEKW", "Pog"], 10_000_000).is_empty());
        assert_eq!(s.names(X).collect::<Vec<_>>(), ["KEKW"]);
    }

    #[test]
    fn the_ask_names_the_season_and_the_names_and_nothing_else() {
        assert_eq!(
            path(Season::Christmas, &asked(&["KEKW", "Pog"])),
            "/api/emotes/season-variants?season=christmas&names=KEKW,Pog"
        );
    }
}
