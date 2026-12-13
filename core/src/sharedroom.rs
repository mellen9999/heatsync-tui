//! the other channel of a shared chat, by name. twitch gives a shared row only the id of the
//! room it came from; the name is asked of the server once per room and kept. until it
//! answers the tag says only `[shared]`, same as the site.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

use crate::i18n::{tr, trf};

/// a shared session has two to six rooms; anything past this is not one
const MAX_ROOMS: usize = 64;

enum Slot {
    Asking,
    Named(String),
}

static ROOMS: LazyLock<Mutex<HashMap<String, Slot>>> = LazyLock::new(Mutex::default);

fn rooms() -> std::sync::MutexGuard<'static, HashMap<String, Slot>> {
    ROOMS.lock().unwrap_or_else(|e| e.into_inner())
}

/// a room id off the wire: digits only, or empty when it is anything else.
pub fn clean_id(raw: &str) -> String {
    if (1..=20).contains(&raw.len()) && raw.bytes().all(|b| b.is_ascii_digit()) {
        raw.to_string()
    } else {
        String::new()
    }
}

/// a twitch login the server named: lowercase letters, digits and `_`, or none.
fn clean_login(raw: &str) -> Option<String> {
    let l = raw.to_lowercase();
    (!l.is_empty() && l.len() <= 25 && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
        .then_some(l)
}

/// the tag a shared row wears: `[shared:otherchan]`, or `[shared]` until the name is known.
pub fn label(id: &str) -> String {
    match rooms().get(id) {
        Some(Slot::Named(login)) => trf("proto.shared_from", &[("login", login)]),
        _ => tr("proto.shared").to_string(),
    }
}

/// true once per room that has no name yet and is not being asked: the caller asks the
/// server and answers with [`named`] (or [`gave_up`] when it cannot).
pub fn want(id: &str) -> bool {
    want_in(&mut rooms(), id)
}

/// [`want`] over one table. a full table drops a room it has a name for (that room is asked about
/// again with its next row) so a long run keeps naming new rooms; one full of unanswered asks
/// waits for them to answer or give up.
fn want_in(r: &mut HashMap<String, Slot>, id: &str) -> bool {
    if r.contains_key(id) {
        return false;
    }
    if r.len() >= MAX_ROOMS {
        let Some(old) = r
            .iter()
            .find_map(|(k, s)| matches!(s, Slot::Named(_)).then(|| k.clone()))
        else {
            return false;
        };
        r.remove(&old);
    }
    r.insert(id.to_string(), Slot::Asking);
    true
}

/// the server's answer: the room's login.
pub fn named(id: &str, login: &str) {
    match clean_login(login) {
        Some(l) => {
            rooms().insert(id.to_string(), Slot::Named(l));
        }
        None => gave_up(id),
    }
}

/// no answer: forget the ask, so the next row from this room asks again.
pub fn gave_up(id: &str) {
    let mut r = rooms();
    if matches!(r.get(id), Some(Slot::Asking)) {
        r.remove(id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_is_digits_or_nothing() {
        assert_eq!(clean_id("123456"), "123456");
        assert_eq!(clean_id(""), "");
        assert_eq!(clean_id("12a"), "");
        assert_eq!(clean_id(&"9".repeat(21)), "");
    }

    #[test]
    fn a_full_table_makes_room_for_a_new_shared_room() {
        let mut r = HashMap::new();
        for i in 0..MAX_ROOMS {
            assert!(want_in(&mut r, &i.to_string()));
            r.insert(i.to_string(), Slot::Named(format!("room{i}")));
        }
        assert!(want_in(&mut r, "new"), "a named room makes way");
        assert_eq!(r.len(), MAX_ROOMS);
        assert!(matches!(r.get("new"), Some(Slot::Asking)));
        // all of them still waiting on the server: none to drop, so the new one waits
        let mut busy: HashMap<String, Slot> = (0..MAX_ROOMS)
            .map(|i| (i.to_string(), Slot::Asking))
            .collect();
        assert!(!want_in(&mut busy, "new"));
        assert_eq!(busy.len(), MAX_ROOMS);
    }

    #[test]
    fn the_tag_says_shared_until_the_room_has_a_name() {
        let id = "900000000000000001";
        assert_eq!(label(id), tr("proto.shared"));
        assert!(want(id), "the first row asks");
        assert!(!want(id), "the second waits for the answer");
        assert_eq!(label(id), tr("proto.shared"));
        named(id, "OtherChan");
        assert_eq!(
            label(id),
            trf("proto.shared_from", &[("login", "otherchan")])
        );
        assert!(!want(id), "a named room is never asked again");
    }

    #[test]
    fn a_failed_ask_is_asked_again_and_a_bad_name_is_refused() {
        let id = "900000000000000002";
        assert!(want(id));
        gave_up(id);
        assert!(want(id), "the next row asks again");
        named(id, "bad name!");
        assert_eq!(label(id), tr("proto.shared"));
        assert!(want(id));
    }
}
