//! your saved emote sets (`GET /api/cli/emotes/sets`) and the star on each (`PUT .../:id/star`, which
//! flips it): the routes and what they answer, in one place so the app and its tests agree.

use serde_json::Value;

/// the list route.
pub const LIST_PATH: &str = "/api/cli/emotes/sets";

/// the star route for one set.
pub fn star_path(id: u64) -> String {
    format!("{LIST_PATH}/{id}/star")
}

/// one saved set, as the list shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Set {
    pub id: u64,
    pub name: String,
    pub starred: bool,
    pub emotes: u64,
}

/// the sets the list route answered, in its order (starred first, then newest). a row with no id is
/// skipped; a name is a person's text, so control characters go and it is cut at 60.
pub fn parse(v: &Value) -> Vec<Set> {
    v.get("sets")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|s| {
                    let name: String = s
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .chars()
                        .filter(|c| !c.is_control())
                        .take(60)
                        .collect();
                    Some(Set {
                        id: s.get("id")?.as_u64()?,
                        name,
                        starred: s.get("starred").and_then(Value::as_bool) == Some(true),
                        emotes: s.get("emote_count").and_then(Value::as_u64).unwrap_or(0),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// the star's new state, as the star route answers it.
pub fn starred(v: &Value) -> Option<bool> {
    v.get("starred").and_then(Value::as_bool)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_list_reads_id_name_star_and_count() {
        let v = json!({"sets": [
            {"id": 7, "name": "keep\u{7}ers", "starred": true, "emote_count": 12, "source_type": "snapshot"},
            {"id": 3, "name": "x", "starred": false, "emote_count": null},
            {"name": "no id"}]});
        assert_eq!(
            parse(&v),
            [
                Set {
                    id: 7,
                    name: "keepers".into(),
                    starred: true,
                    emotes: 12
                },
                Set {
                    id: 3,
                    name: "x".into(),
                    starred: false,
                    emotes: 0
                },
            ]
        );
        assert!(parse(&json!({})).is_empty());
        assert_eq!(star_path(7), "/api/cli/emotes/sets/7/star");
        assert_eq!(
            starred(&json!({"success": true, "starred": false})),
            Some(false)
        );
        assert_eq!(starred(&json!({})), None);
    }
}
