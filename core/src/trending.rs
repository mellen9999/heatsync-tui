//! `GET /api/profiles/trending`: the people with the most heat on heatsync, hottest first, no login needed. the answer is
//! the site's own (its profiles page and the extension's discover tab read the same one); here it is a short list of
//! one line each. every word of it is a stranger's, so control characters go and a name is cut to fit.

use serde_json::Value;

/// how many of the answer's people are listed (it holds fifty; a note per person in one tab, so the top of it).
pub const SHOWN: usize = 20;
/// the longest name drawn, in characters.
const NAME_MAX: usize = 40;

/// one person on the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trend {
    pub name: String,
    pub heat: u64,
    /// the platforms they are live on right now.
    pub live: Vec<&'static str>,
}

impl Trend {
    /// `" 1  name  12°  ●twitch ●kick"`: the place, who, how hot (nothing when cold, a degree once it is ten or more, as the
    /// site draws it) and where they are live.
    pub fn line(&self, place: usize) -> String {
        let mut out = format!("{place:>2}  {}", self.name);
        match self.heat {
            0 => {}
            1..=9 => out.push_str(&format!("  {}", self.heat)),
            _ => out.push_str(&format!("  {}°", self.heat)),
        }
        for p in &self.live {
            out.push_str(&format!("  ●{p}"));
        }
        out
    }
}

/// the people of the answer, in the order the server ranked them, at most [`SHOWN`]. a person with no name is left out.
pub fn rows(v: &Value) -> Vec<Trend> {
    v.get("profiles")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|p| {
            let name = ["displayName", "username"].into_iter().find_map(|k| {
                let n: String = crate::sanitize::clean(p.get(k)?.as_str()?)
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .chars()
                    .take(NAME_MAX)
                    .collect();
                (!n.is_empty()).then_some(n)
            })?;
            let heat = p
                .pointer("/stats/total_heat")
                .and_then(|h| h.as_u64().or_else(|| h.as_f64().map(|f| f.max(0.0) as u64)))
                .unwrap_or(0);
            let live = [("twitch_is_live", "twitch"), ("kick_is_live", "kick")]
                .into_iter()
                .filter(|(k, _)| p.get(k).and_then(Value::as_bool) == Some(true))
                .map(|(_, w)| w)
                .collect();
            Some(Trend { name, heat, live })
        })
        .take(SHOWN)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_list_is_the_servers_order_with_each_persons_heat_and_where_they_are_live() {
        let v = json!({"profiles": [
            {"displayName": "Amy", "username": "amy", "stats": {"total_heat": 1200},
             "twitch_is_live": true, "kick_is_live": true},
            {"displayName": null, "username": "bob", "stats": {"total_heat": 7}, "kick_is_live": true},
            {"displayName": "Cat", "stats": {"total_heat": 0}, "twitch_is_live": false},
            {"stats": {"total_heat": 5}},
            {"displayName": "Dan", "stats": {}},
        ]});
        let r = rows(&v);
        assert_eq!(
            r.iter()
                .enumerate()
                .map(|(i, t)| t.line(i + 1))
                .collect::<Vec<_>>(),
            [
                " 1  Amy  1200°  ●twitch  ●kick",
                " 2  bob  7  ●kick",
                " 3  Cat",
                " 4  Dan",
            ]
        );
    }

    #[test]
    fn a_name_is_a_strangers_word_cleaned_and_cut_and_the_list_is_capped() {
        let v = json!({"profiles": [
            {"displayName": " a\u{1b}[31m  b\nc ", "stats": {"total_heat": 3}},
            {"displayName": "x".repeat(200), "stats": {"total_heat": 3}},
        ]});
        let r = rows(&v);
        assert_eq!(r[0].name, "a[31m bc");
        assert_eq!(r[1].name.chars().count(), NAME_MAX);
        let many: Vec<Value> = (0..SHOWN + 15)
            .map(|i| json!({"username": format!("u{i}"), "stats": {"total_heat": 1}}))
            .collect();
        let r = rows(&json!({ "profiles": many }));
        assert_eq!((r.len(), r[0].name.as_str()), (SHOWN, "u0"));
        // an error answer, or no list, is no list
        assert!(rows(&json!({"error": "x"})).is_empty());
        assert!(rows(&json!({"profiles": "no"})).is_empty());
    }

    // the heat total is a bigint the server may send as a number with a fraction or as digits: never a crash
    #[test]
    fn a_heat_that_is_not_a_whole_number_is_still_a_number_and_a_bad_one_is_cold() {
        let v = json!({"profiles": [
            {"username": "a", "stats": {"total_heat": 12.9}},
            {"username": "b", "stats": {"total_heat": -4}},
            {"username": "c", "stats": {"total_heat": "9"}},
        ]});
        let heat: Vec<u64> = rows(&v).iter().map(|t| t.heat).collect();
        assert_eq!(heat, [12, 0, 0]);
    }
}
