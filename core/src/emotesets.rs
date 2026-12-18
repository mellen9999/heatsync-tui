//! your saved emote sets (`GET /api/cli/emotes/sets`) and the star on each (`PUT .../:id/star`, which
//! flips it): the routes and what they answer, in one place so the app and its tests agree.

use serde_json::Value;

/// the list route.
pub const LIST_PATH: &str = "/api/cli/emotes/sets";

/// the star route for one set.
pub fn star_path(id: u64) -> String {
    format!("{LIST_PATH}/{id}/star")
}

/// the save route (a POST of `{name, sourceType}`) is the list's path.
pub const SAVE_PATH: &str = LIST_PATH;

/// the delete route for one set.
pub fn delete_path(id: u64) -> String {
    format!("{LIST_PATH}/{id}")
}

/// the longest name the server keeps (its own rule: 1 to 100 characters).
pub const NAME_MAX: usize = 100;

/// a set's name as typed: control characters go, the rest is cut nowhere (too long is no name, never a
/// shortened one), `None` for an empty one.
pub fn set_name(typed: &str) -> Option<String> {
    let n: String = typed.chars().filter(|c| !c.is_control()).collect();
    let n = n.trim();
    (!n.is_empty() && n.chars().count() <= NAME_MAX).then(|| n.to_string())
}

/// the body that saves a snapshot of your current emotes under `name`.
pub fn save_body(name: &str) -> Value {
    serde_json::json!({ "name": name, "sourceType": "snapshot" })
}

/// what a save answered: `(emotes kept, false)` for a new set, `(0, true)` when that name was already saved
/// (the server keeps one row per name and source, and says so). `None` for an answer that says neither.
pub fn saved(v: &Value) -> Option<(u64, bool)> {
    if v.get("success").and_then(Value::as_bool) != Some(true) {
        return None;
    }
    if v.get("alreadyExists").and_then(Value::as_bool) == Some(true) {
        return Some((0, true));
    }
    Some((v.get("emoteCount").and_then(Value::as_u64)?, false))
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
        assert_eq!(delete_path(7), "/api/cli/emotes/sets/7");
        assert_eq!(
            save_body("my pogs"),
            json!({"name": "my pogs", "sourceType": "snapshot"})
        );
        assert_eq!(set_name("  a\u{7}b  ").as_deref(), Some("ab"));
        assert_eq!(set_name("   "), None);
        assert_eq!(set_name(&"x".repeat(100)).map(|n| n.len()), Some(100));
        assert_eq!(set_name(&"x".repeat(101)), None);
        assert_eq!(
            saved(&json!({"success": true, "id": 9, "emoteCount": 12})),
            Some((12, false))
        );
        assert_eq!(
            saved(&json!({"success": true, "id": 9, "alreadyExists": true})),
            Some((0, true))
        );
        assert_eq!(saved(&json!({"success": true})), None);
        assert_eq!(saved(&json!({"error": "x"})), None);
        assert_eq!(
            starred(&json!({"success": true, "starred": false})),
            Some(false)
        );
        assert_eq!(starred(&json!({})), None);
    }
}
