//! what 7tv says about personal emote sets, read as hostile input: the
//! EventAPI's `entitlement.create|delete` (which twitch accounts own a set)
//! and the set itself (`GET /v3/emote-sets/<id>`). ids are checked, lists
//! capped, names must be one clean token, and every picture url is built
//! here on the 7tv cdn, never copied from the payload.
//!
//! a personal emote rides on the line as a pick (the vendored law vectors:
//! "the sender's 7tv personal set rides as picks"), so it beats the room's
//! emote of the same name and only the line's own shipped pick beats it.

use crate::emote::{msg_ref, Emote, RefKind};
use crate::personal::Ev;
use serde_json::Value;

/// emotes kept per set: a personal set holds a handful, an event set a few more.
pub const MAX_SET_EMOTES: usize = 100;
/// connections read per entitled user, and twitch ids taken from them.
const MAX_CONNECTIONS: usize = 16;
/// owners one entitlement can name.
pub const MAX_OWNERS: usize = 4;

/// a 7tv id: one short alphanumeric token, safe to put in a url.
pub fn valid_id(id: &str) -> bool {
    (1..=40).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric())
}

fn twitch_id(v: &Value) -> Option<u64> {
    let id = match v {
        Value::String(s)
            if (1..=20).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit()) =>
        {
            s.parse().ok()
        }
        Value::Number(n) => n.as_u64(),
        _ => None,
    };
    id.filter(|&n| n > 0)
}

/// an `entitlement.create` / `.delete` dispatch body -> who got a personal set
/// or lost it (None = not that). only an EMOTE_SET entitlement counts, and
/// only the owner's TWITCH connections: a set is never tied to a chatter by
/// anything but their twitch id.
pub fn event(kind: &str, body: &Value) -> Option<Ev> {
    let grant = match kind {
        "entitlement.create" => true,
        "entitlement.delete" => false,
        _ => return None,
    };
    let o = body.get("object")?;
    if o.get("kind")?.as_str()? != "EMOTE_SET" {
        return None;
    }
    let set = o.get("ref_id")?.as_str().filter(|s| valid_id(s))?;
    let conns = o.get("user")?.get("connections")?.as_array()?;
    let users: Vec<u64> = conns
        .iter()
        .take(MAX_CONNECTIONS)
        .filter(|c| c.get("platform").and_then(Value::as_str) == Some("TWITCH"))
        .filter_map(|c| twitch_id(c.get("id")?))
        .take(MAX_OWNERS)
        .collect();
    if users.is_empty() {
        return None;
    }
    let set = set.into();
    Some(if grant {
        Ev::Grant { users, set }
    } else {
        Ev::Revoke { users, set }
    })
}

/// one emote row of a set. 7tv's zero-width is flag bit 1 on the emote or bit
/// 256 on its data.
pub(crate) fn emote_of(v: &Value) -> Option<Emote> {
    let id = v.get("id")?.as_str().filter(|i| valid_id(i))?;
    let name = v.get("name")?.as_str()?;
    // 7tv's own flag: a hidden pick, its word plain text (heatsync's flags are asked next, in the reader)
    if crate::cw::stv_flagged(v) {
        return Emote::gone(name);
    }
    let flag = |o: Option<&Value>| o.and_then(|f| f.as_u64()).unwrap_or(0);
    let data = v.get("data");
    let zero = flag(v.get("flags")) & 1 != 0 || flag(data.and_then(|d| d.get("flags"))) & 256 != 0;
    let url = format!("https://cdn.7tv.app/emote/{id}/1x.webp");
    let mut e = msg_ref(name, &url, "7tv", zero)?;
    e.id = id.to_string();
    e.animated = data
        .and_then(|d| d.get("animated"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    e.kind = RefKind::Pick;
    Some(e)
}

/// a whole set as `GET /v3/emote-sets/<set>` answers: the first emote of a
/// name wins, at most [`MAX_SET_EMOTES`]. a body that names another set is not
/// the answer to the ask.
pub fn set_emotes(v: &Value, set: &str) -> Option<Vec<Emote>> {
    if v.get("id")?.as_str()? != set {
        return None;
    }
    let mut out: Vec<Emote> = Vec::new();
    let rows = v.get("emotes").and_then(Value::as_array);
    for e in rows.into_iter().flatten().take(MAX_SET_EMOTES) {
        if let Some(e) = emote_of(e) {
            if !out.iter().any(|o| o.name == e.name) {
                out.push(e);
            }
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn grant(kind: &str, set: &str, conns: Value) -> Value {
        json!({"id": "0", "kind": 5, "object": {"id": "0", "kind": kind, "ref_id": set,
            "user": {"id": "U1", "username": "x", "connections": conns}}})
    }

    fn twitch(id: &str) -> Value {
        json!({"id": id, "platform": "TWITCH", "username": "x"})
    }

    fn row(id: &str, name: &str) -> Value {
        json!({"id": id, "name": name, "flags": 0, "data": {"flags": 0, "animated": true,
            "host": {"url": "//cdn.example/x", "files": []}}})
    }

    #[test]
    fn an_emote_set_entitlement_names_the_twitch_accounts_that_own_the_set() {
        let b = grant(
            "EMOTE_SET",
            "01SET",
            json!([{"id": "9", "platform": "DISCORD"}, twitch("555"), twitch("777")]),
        );
        let Some(Ev::Grant { users, set }) = event("entitlement.create", &b) else {
            panic!("not a grant")
        };
        assert_eq!((&*set, users), ("01SET", vec![555, 777]));
        assert!(matches!(
            event("entitlement.delete", &b),
            Some(Ev::Revoke { .. })
        ));
    }

    #[test]
    fn hostile_entitlements_are_dropped() {
        let ok = |b: Value| event("entitlement.create", &b).is_some();
        assert!(ok(grant("EMOTE_SET", "S", json!([twitch("5")]))));
        for kind in ["PAINT", "BADGE", "emote_set", "", "SOMETHING_NEW"] {
            assert!(!ok(grant(kind, "S", json!([twitch("5")]))), "{kind}");
        }
        for set in ["", "../x", "a b", "a/b", &"A".repeat(41)] {
            assert!(!ok(grant("EMOTE_SET", set, json!([twitch("5")]))), "{set}");
        }
        for conns in [
            json!([]),
            json!([{"id": "5", "platform": "KICK"}]),
            json!([twitch("")]),
            json!([twitch("0")]),
            json!([twitch("-5")]),
            json!([twitch("5x")]),
            json!([twitch("123456789012345678901")]),
            json!([{"id": ["5"], "platform": "TWITCH"}]),
            json!("TWITCH"),
            json!(null),
        ] {
            assert!(!ok(grant("EMOTE_SET", "S", conns.clone())), "{conns}");
        }
        for b in [json!(null), json!({}), json!({"object": 5}), json!([1])] {
            assert!(!ok(b));
        }
        let b = grant("EMOTE_SET", "S", json!([twitch("5")]));
        assert!(event("entitlement.update", &b).is_none());
        assert!(event("user.update", &json!({})).is_none());
    }

    #[test]
    fn owners_and_connections_are_bounded() {
        let many: Vec<Value> = (1..100).map(|i| twitch(&i.to_string())).collect();
        let b = grant("EMOTE_SET", "S", json!(many));
        let Some(Ev::Grant { users, .. }) = event("entitlement.create", &b) else {
            panic!("not a grant")
        };
        assert_eq!(users.len(), MAX_OWNERS);
        let mut late: Vec<Value> = (0..MAX_CONNECTIONS)
            .map(|_| json!({"id": "1", "platform": "KICK"}))
            .collect();
        late.push(twitch("5"));
        assert!(event("entitlement.create", &grant("EMOTE_SET", "S", json!(late))).is_none());
    }

    #[test]
    fn a_set_is_read_as_pick_emotes_on_our_own_urls() {
        let body =
            json!({"id": "S1", "emotes": [row("A1", "Kek"), row("B2", "Pog"), row("C3", "Kek")]});
        let got = set_emotes(&body, "S1").unwrap();
        let names: Vec<&str> = got.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["Kek", "Pog"], "first of a name wins");
        let kek = &got[0];
        assert_eq!(kek.url, "https://cdn.7tv.app/emote/A1/1x.webp");
        assert_eq!((kek.provider.as_str(), kek.id.as_str()), ("7tv", "A1"));
        assert!(kek.animated && !kek.zero_width);
        assert_eq!(kek.kind, RefKind::Pick);
    }

    #[test]
    fn a_hostile_set_leaves_nothing_wrong_behind() {
        // another set's body is not the answer
        assert!(set_emotes(&json!({"id": "OTHER", "emotes": [row("A1", "Kek")]}), "S1").is_none());
        assert!(set_emotes(&json!([1, 2]), "S1").is_none());
        // bad ids and names are skipped, the rest kept
        let rows = json!([
            row("../x", "Bad"),
            row("A1", "two words"),
            row("A2", ""),
            row("A3", "Ok")
        ]);
        let got = set_emotes(&json!({"id": "S1", "emotes": rows}), "S1").unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].name, "Ok");
        // 7tv's own sexual flag keeps an emote out of the set
        let mut lewd = row("A2", "Lewd");
        lewd["data"]["flags"] = json!(1 << 16);
        let got = set_emotes(
            &json!({"id": "S1", "emotes": [lewd, row("A3", "Fine")]}),
            "S1",
        )
        .unwrap();
        assert_eq!(
            got.iter()
                .map(|e| (e.name.as_str(), e.kind == crate::emote::RefKind::Gone))
                .collect::<Vec<_>>(),
            [("Lewd", true), ("Fine", false)],
            "a hidden pick keeps the word plain text"
        );
        // a url in the payload is never used
        let mut r = row("A1", "Kek");
        r["data"]["host"]["url"] = json!("//evil.example/x");
        let got = set_emotes(&json!({"id": "S1", "emotes": [r]}), "S1").unwrap();
        assert!(got[0].url.starts_with("https://cdn.7tv.app/emote/A1/"));
        // no emotes at all is an empty set, not a failure
        assert_eq!(set_emotes(&json!({"id": "S1"}), "S1").unwrap().len(), 0);
        // bounded
        let many: Vec<Value> = (0..300)
            .map(|i| row(&format!("I{i}"), &format!("E{i}")))
            .collect();
        let got = set_emotes(&json!({"id": "S1", "emotes": many}), "S1").unwrap();
        assert_eq!(got.len(), MAX_SET_EMOTES);
    }

    #[test]
    fn zero_width_reads_from_either_flag() {
        let mut a = row("A1", "Wide");
        a["flags"] = json!(1);
        let mut b = row("B2", "Data");
        b["data"]["flags"] = json!(256);
        let got = set_emotes(
            &json!({"id": "S1", "emotes": [a, b, row("C3", "Plain")]}),
            "S1",
        )
        .unwrap();
        let z: Vec<bool> = got.iter().map(|e| e.zero_width).collect();
        assert_eq!(z, [true, true, false]);
    }
}
