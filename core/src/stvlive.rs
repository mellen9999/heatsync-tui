//! a room's 7tv set changing live: 7tv's event api `emote_set.update` says what was added, taken out or
//! renamed, and who did it. read as hostile input (ids checked, lists capped, every picture address built
//! here on the 7tv cdn, never copied), applied to the room's own 7tv rows, and said in the room as one
//! line per change (the site's seventv-events.js rows).

use serde_json::Value;

use crate::emote::{Emote, RefKind};
use crate::entitle::valid_id;

/// changes read from one event, whatever it lists.
pub const MAX_ITEMS: usize = 200;
/// 7tv rows a room's set may hold after an add: far past any real set (7tv's own cap is 1000).
pub const MAX_ROOM: usize = 2000;
/// an editor's name as the line shows it, at most this long.
const MAX_WHO: usize = 40;

/// one edit of a 7tv set.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Delta {
    /// emotes put in: checked, their address ours, never one 7tv itself hides
    pub add: Vec<Emote>,
    /// 7tv ids taken out
    pub remove: Vec<String>,
    /// (7tv id, new name, zero-width when the event says)
    pub rename: Vec<(String, String, Option<bool>)>,
    /// the editor (display name, else login); empty when the event does not say
    pub actor: String,
}

impl Delta {
    pub fn is_empty(&self) -> bool {
        self.add.is_empty() && self.remove.is_empty() && self.rename.is_empty()
    }

    /// the 7tv ids it puts in.
    pub fn added_ids(&self) -> Vec<String> {
        self.add.iter().map(|e| e.id.clone()).collect()
    }
}

/// what a room says of one edit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    Added(String),
    Removed(String),
    Renamed(String, String),
}

fn items<'a>(body: &'a Value, k: &str) -> impl Iterator<Item = &'a Value> {
    body.get(k)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .take(MAX_ITEMS)
        .filter(|i| i.get("key").and_then(Value::as_str) == Some("emotes"))
}

fn zero_width(v: &Value) -> Option<bool> {
    let f = v.get("flags").and_then(Value::as_u64);
    let d = v.pointer("/data/flags").and_then(Value::as_u64);
    (f.is_some() || d.is_some()).then(|| f.unwrap_or(0) & 1 != 0 || d.unwrap_or(0) & 256 != 0)
}

/// one name as a line shows it: printable, one line, bounded.
fn clean(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control())
        .take(MAX_WHO)
        .collect::<String>()
        .trim()
        .to_string()
}

/// an `emote_set.update` body: the set's id and what changed. None for a body that names no set.
pub fn parse(body: &Value) -> Option<(String, Delta)> {
    let set = body.get("id")?.as_str().filter(|i| valid_id(i))?;
    let who = |k: &str| {
        let n = clean(body.get("actor")?.get(k)?.as_str()?);
        (!n.is_empty()).then_some(n)
    };
    let mut d = Delta {
        actor: who("display_name")
            .or_else(|| who("username"))
            .unwrap_or_default(),
        ..Delta::default()
    };
    for i in items(body, "pushed") {
        // 7tv's own flag hides the picture: it is not put in at all
        if let Some(mut e) = i
            .get("value")
            .and_then(crate::entitle::emote_of)
            .filter(|e| e.kind != RefKind::Gone)
        {
            e.kind = RefKind::default();
            d.add.push(e);
        }
    }
    for i in items(body, "pulled") {
        if let Some(id) = i
            .pointer("/old_value/id")
            .and_then(Value::as_str)
            .filter(|i| valid_id(i))
        {
            d.remove.push(id.to_string());
        }
    }
    for i in items(body, "updated") {
        let Some(v) = i.get("value") else { continue };
        let id = v.get("id").and_then(Value::as_str).filter(|i| valid_id(i));
        let name = v.get("name").and_then(Value::as_str);
        if let (Some(id), Some(name)) = (id, name) {
            if crate::emote::msg_ref(name, "https://cdn.7tv.app/", "7tv", false).is_some() {
                d.rename
                    .push((id.to_string(), name.to_string(), zero_width(v)));
            }
        }
    }
    Some((set.to_string(), d))
}

fn is_7tv(e: &Emote, id: &str) -> bool {
    e.provider == "7tv" && e.id == id
}

/// the words a room says for `d`, read from its rows before the edit: a rename has its old name, and the
/// same event heard twice says nothing the second time. an id the room never held says nothing.
pub fn changes(rows: &[Emote], d: &Delta) -> Vec<Change> {
    let name_of = |id: &str| rows.iter().find(|e| is_7tv(e, id)).map(|e| e.name.clone());
    let mut out = Vec::new();
    for id in &d.remove {
        if let Some(n) = name_of(id) {
            out.push(Change::Removed(n));
        }
    }
    for (id, name, _) in &d.rename {
        if let Some(n) = name_of(id).filter(|n| n != name) {
            out.push(Change::Renamed(n, name.clone()));
        }
    }
    // a held add (heatsync flags it) is a word kept, never announced
    for e in d.add.iter().filter(|e| e.kind != RefKind::Gone) {
        match name_of(&e.id) {
            Some(n) if n == e.name => {}
            Some(n) => out.push(Change::Renamed(n, e.name.clone())),
            None => out.push(Change::Added(e.name.clone())),
        }
    }
    out
}

/// make the edit on a room's channel rows (its 7tv rows only). true when anything changed.
pub fn apply(rows: &mut Vec<Emote>, d: &Delta) -> bool {
    let before = rows.clone();
    rows.retain(|e| !d.remove.iter().any(|id| is_7tv(e, id)));
    for (id, name, zw) in &d.rename {
        if let Some(e) = rows.iter_mut().find(|e| is_7tv(e, id)) {
            e.name.clone_from(name);
            e.zero_width = zw.unwrap_or(e.zero_width);
        }
    }
    for e in &d.add {
        if e.kind == RefKind::Gone {
            if !rows
                .iter()
                .any(|r| r.kind == RefKind::Gone && r.name == e.name)
            {
                rows.push(e.clone());
            }
            continue;
        }
        // a re-push of an emote the room holds under another name is a rename
        if let Some(have) = rows.iter_mut().find(|r| is_7tv(r, &e.id)) {
            have.name.clone_from(&e.name);
            continue;
        }
        if rows.iter().filter(|r| r.provider == "7tv").count() < MAX_ROOM {
            rows.push(e.clone());
        }
    }
    *rows != before
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const A: &str = "01GB2SBS7G000F3B1XXY6Q5DYF";
    const B: &str = "01GB2SBS7G000F3B1XXY6Q5DYG";

    fn row(id: &str, name: &str) -> Emote {
        let mut e = crate::emote::msg_ref(
            name,
            &format!("https://cdn.7tv.app/emote/{id}/1x.webp"),
            "7tv",
            false,
        )
        .unwrap();
        e.id = id.into();
        e.kind = RefKind::default();
        e
    }

    fn pushed(id: &str, name: &str, flags: u64) -> Value {
        json!({"key": "emotes", "value": {"id": id, "name": name, "flags": 0,
            "data": {"flags": flags, "animated": false, "host": {"url": "//evil.example/x"}}}})
    }

    #[test]
    fn an_update_reads_adds_takes_and_renames_and_builds_its_own_addresses() {
        let body = json!({"id": "SET1", "actor": {"display_name": "Mod\u{7}One", "username": "modone"},
            "pushed": [pushed(A, "Pog", 0), pushed(B, "Hidden", 1 << 16), {"key": "name", "value": "x"}],
            "pulled": [{"key": "emotes", "old_value": {"id": "OLD1", "name": "Gone"}}, {"key": "emotes", "old_value": {"id": "../x"}}],
            "updated": [{"key": "emotes", "value": {"id": "R1", "name": "NewName"}, "old_value": {"id": "R1", "name": "OldName"}}]});
        let (set, d) = parse(&body).unwrap();
        assert_eq!(set, "SET1");
        assert_eq!(d.actor, "ModOne", "control bytes dropped");
        assert_eq!(d.add.len(), 1, "7tv's own hidden flag is never put in");
        assert_eq!(
            d.add[0].url,
            format!("https://cdn.7tv.app/emote/{A}/1x.webp")
        );
        assert_eq!(d.add[0].kind, RefKind::default());
        assert_eq!(d.remove, ["OLD1"], "a bad id is dropped");
        assert_eq!(d.rename, [("R1".to_string(), "NewName".to_string(), None)]);
        assert!(parse(&json!({"id": "../../x"})).is_none());
        assert!(parse(&json!({"pushed": []})).is_none());
        let (_, nobody) = parse(&json!({"id": "S"})).unwrap();
        assert!(nobody.is_empty() && nobody.actor.is_empty());
    }

    #[test]
    fn an_edit_says_each_change_once_and_twice_heard_says_nothing() {
        let mut rows = vec![row("R1", "OldName"), row("OLD1", "Gone"), row(B, "Other")];
        let d = Delta {
            add: vec![row(A, "Pog"), row(B, "Renamed")],
            remove: vec!["OLD1".into(), "NEVER".into()],
            rename: vec![("R1".into(), "NewName".into(), Some(true))],
            actor: String::new(),
        };
        assert_eq!(
            changes(&rows, &d),
            [
                Change::Removed("Gone".into()),
                Change::Renamed("OldName".into(), "NewName".into()),
                Change::Added("Pog".into()),
                Change::Renamed("Other".into(), "Renamed".into()),
            ]
        );
        assert!(apply(&mut rows, &d));
        let names: Vec<&str> = rows.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["NewName", "Renamed", "Pog"]);
        assert!(rows[0].zero_width);
        assert!(changes(&rows, &d).is_empty(), "the room already holds it");
        assert!(!apply(&mut rows, &d), "heard twice changes nothing");
        // one heatsync flags: its word is held, said by no line, and held once
        let held = Delta {
            add: vec![Emote::gone("Bad").unwrap()],
            ..Delta::default()
        };
        assert!(changes(&rows, &held).is_empty());
        assert!(apply(&mut rows, &held));
        assert!(!apply(&mut rows, &held));
    }

    #[test]
    fn only_the_rooms_7tv_rows_are_touched() {
        let mut bttv = row("OLD1", "Gone");
        bttv.provider = "bttv".into();
        let mut rows = vec![bttv];
        let d = Delta {
            remove: vec!["OLD1".into()],
            ..Delta::default()
        };
        assert!(changes(&rows, &d).is_empty());
        assert!(!apply(&mut rows, &d));
        assert_eq!(rows.len(), 1);
    }
}
