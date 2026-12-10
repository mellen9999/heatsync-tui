//! content-warning gate: a flagged emote never draws as a picture and is never offered.
//!
//! the site, the extension and the desktop app hide a flagged emote unless the viewer opted that
//! category in (`viewer_show_*`). this terminal has no settings path to read an opt-in from, so
//! every category is hidden: a flagged emote is dropped where it enters (an api row, a message
//! ref, a personal set), so nothing downstream (the picture fetch, tab, the picker) ever holds
//! it, and its word stays plain text.
//!
//! fail closed: a row says it is flagged in any spelling the server or 7tv uses, with any
//! non-empty value. an emote the flag lookup cannot label (the lookup failed, answered something
//! odd, or the id cannot be asked about) is treated as flagged. the server's own channel and
//! global routes answer nothing at all when they cannot read the flags, so a row that arrives
//! has been labelled.

use serde::{de::Error as _, Deserialize, Deserializer};
use serde_json::Value;

use crate::emote::Emote;

/// 7tv's own sexual flag (`EmoteFlags.CONTENT_SEXUAL`) on an emote's `data.flags`.
const STV_SEXUAL: u64 = 1 << 16;

/// every field a wire row can carry its flag in: the server's `cw_cats` / `nsfw`, a stub's `cw`,
/// and the raw inventory columns.
const FLAG_KEYS: [&str; 6] = [
    "cw",
    "cw_cats",
    "cwCats",
    "nsfw",
    "nsfw_flagged",
    "mod_flagged_categories",
];

/// does this wire row carry any content flag? any value but an absent, null, false, zero or empty one
/// counts, whatever its type: a shape this code does not know is a flag, not a clean row.
pub fn flagged(row: &Value) -> bool {
    FLAG_KEYS.iter().any(|k| match row.get(k) {
        None | Some(Value::Null) | Some(Value::Bool(false)) => false,
        Some(Value::Array(a)) => !a.is_empty(),
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Number(n)) => n.as_f64() != Some(0.0),
        Some(_) => true,
    })
}

/// 7tv's own verdict on an emote of a personal set: its `data.flags` sexual bit. (bit 16 of the
/// set ENTRY's flags is "override twitch global", not a content flag.)
pub fn stv_flagged(emote: &Value) -> bool {
    emote
        .get("data")
        .and_then(|d| d.get("flags"))
        .and_then(Value::as_u64)
        .is_some_and(|f| f & STV_SEXUAL != 0)
}

/// `deserialize_with` for an api list of emotes: flagged rows are dropped before they become an
/// [`Emote`]; a row that is not an emote at all still fails the whole answer.
pub fn emotes<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Emote>, D::Error> {
    Vec::<Value>::deserialize(d)?
        .into_iter()
        .filter(|r| !flagged(r))
        .map(|r| serde_json::from_value(r).map_err(D::Error::custom))
        .collect()
}

/// an id `/api/emote-flags` can be asked about (its own rule: 8-32 letters and digits).
pub fn askable(id: &str) -> bool {
    (8..=32).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// the ids of `emotes` to ask `/api/emote-flags?p=7tv` about, at most one request's worth.
pub fn ask_ids(emotes: &[Emote]) -> Vec<&str> {
    emotes
        .iter()
        .map(|e| e.id.as_str())
        .filter(|i| askable(i))
        .take(100)
        .collect()
}

/// the emotes a `/api/emote-flags` answer leaves clean. an emote it flags or lists as gone, one it
/// was never asked about (an id it cannot take, past the 100), and the whole list when the answer
/// is not the `{flags, gone}` shape: all out. `None` = no usable answer, so the caller holds nothing.
pub fn clear(emotes: Vec<Emote>, answer: &Value) -> Option<Vec<Emote>> {
    let flags = answer.get("flags")?.as_object()?;
    let gone = answer.get("gone")?.as_array()?;
    let asked = ask_ids(&emotes).len();
    let mut seen = 0;
    Some(
        emotes
            .into_iter()
            .filter(|e| {
                if !askable(&e.id) || seen >= asked {
                    return false;
                }
                seen += 1;
                !flags.contains_key(&e.id) && !gone.iter().any(|g| g.as_str() == Some(&e.id))
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emote::{segments, EmoteSet, EmoteSetResponse, Segment};
    use serde_json::json;

    const BAD: &str = "01BADBADBAD";
    const OK: &str = "01CLEANCLEAN";

    fn row(name: &str, id: &str, extra: Value) -> Value {
        let mut r = json!({"name": name, "url": format!("https://cdn.7tv.app/emote/{id}/1x.webp"),
            "provider": "7tv", "id": id});
        if let (Some(r), Some(x)) = (r.as_object_mut(), extra.as_object()) {
            r.extend(x.clone());
        }
        r
    }

    fn answer(rows: Vec<Value>) -> EmoteSetResponse {
        serde_json::from_value(json!({ "emotes": rows })).unwrap()
    }

    fn drawn(set: &EmoteSet, word: &str) -> bool {
        segments(word, set)
            .iter()
            .any(|s| matches!(s, Segment::Stack(_)))
    }

    #[test]
    fn a_flagged_emote_never_draws_and_is_never_offered() {
        for (n, extra) in [
            ("Cats", json!({"cw_cats": ["sexual"]})),
            ("Nsfw", json!({"nsfw": true})),
            ("Camel", json!({"cwCats": ["gore"]})),
            ("Raw", json!({"nsfw_flagged": true})),
            ("Mod", json!({"mod_flagged_categories": ["drugs"]})),
            ("Stub", json!({"cw": "hate"})),
            ("Odd", json!({"cw_cats": "sexual"})),
            ("Weird", json!({"nsfw": {"x": 1}})),
            ("Never", json!({"cw_cats": ["csam"]})),
        ] {
            let set = EmoteSet::from_list(answer(vec![row(n, BAD, extra)]).emotes);
            assert!(set.get(n).is_none(), "{n} held");
            assert!(!drawn(&set, n), "{n} drawn");
            assert!(set.offer(&n[..2]).first.is_empty(), "{n} offered");
            assert!(set.offer(&n[..2]).rest.is_empty(), "{n} offered");
            let global =
                EmoteSet::from_global_list(answer(vec![row(n, BAD, json!({"nsfw": true}))]).emotes);
            assert!(global.get(n).is_none(), "{n} held as a global");
        }
    }

    #[test]
    fn a_flagged_word_stays_text_beside_a_clean_one_that_draws() {
        let set = EmoteSet::from_list(
            answer(vec![
                row("Lewd", BAD, json!({"cw_cats": ["sexual"]})),
                row("Kekw", OK, json!({})),
                row(
                    "Quiet",
                    "01QUIETQUIET",
                    json!({"cw_cats": [], "nsfw": false}),
                ),
            ])
            .emotes,
        );
        let segs = segments("Lewd Kekw Quiet", &set);
        let stacks = segs
            .iter()
            .filter(|s| matches!(s, Segment::Stack(_)))
            .count();
        assert_eq!(stacks, 2, "Kekw and Quiet draw: {segs:?}");
        assert!(segs
            .iter()
            .any(|s| matches!(s, Segment::Text(t) if t.contains("Lewd"))));
        assert!(set.get("Kekw").is_some() && set.get("Quiet").is_some());
        assert_eq!(set.offer("ke").first.len() + set.offer("ke").rest.len(), 1);
    }

    #[test]
    fn a_row_that_is_not_an_emote_still_fails_the_whole_answer() {
        assert!(
            serde_json::from_value::<EmoteSetResponse>(json!({"emotes": [{"url": 5}]})).is_err()
        );
    }

    #[test]
    fn the_owners_and_your_own_rows_are_gated_too() {
        let owner = crate::emote::owner_list(
            &json!({"emotes": [
                {"name": "Mine", "url": "/uploads/e/a.webp", "hash": "a"},
                {"name": "Spicy", "url": "/uploads/e/b.webp", "hash": "b", "cw_cats": ["sexual"]},
                {"name": "Spicy2", "url": "/uploads/e/c.webp", "hash": "c", "nsfw": true}]}),
            "https://x.invalid",
        );
        assert_eq!(
            owner.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
            ["Mine"]
        );
    }

    fn stv(id: &str, flags: u64) -> Value {
        json!({"id": id, "name": "n", "data": {"flags": flags}})
    }

    #[test]
    fn sevens_own_sexual_flag_reads_off_the_emote_and_not_the_entrys_bit() {
        assert!(stv_flagged(&stv("a", STV_SEXUAL)));
        assert!(stv_flagged(&stv("a", STV_SEXUAL | 256)));
        assert!(!stv_flagged(&stv("a", 256)));
        assert!(!stv_flagged(
            &json!({"id": "a", "flags": STV_SEXUAL, "data": {"flags": 0}})
        ));
    }

    fn mine(id: &str) -> Emote {
        crate::emote::msg_ref(
            &format!("n{id}"),
            &format!("https://cdn.7tv.app/emote/{id}/1x.webp"),
            "7tv",
            false,
        )
        .map(|mut e| {
            e.id = id.into();
            e
        })
        .unwrap()
    }

    fn names(v: &[Emote]) -> Vec<&str> {
        v.iter().map(|e| e.name.as_str()).collect()
    }

    #[test]
    fn a_personal_set_keeps_what_heatsync_leaves_clean_and_only_that() {
        let set = vec![
            mine("01FLAGGEDXX"),
            mine("01GONEGONEX"),
            mine("01CLEANCLEAN"),
        ];
        let said = json!({"flags": {"01FLAGGEDXX": {"cw_cats": ["sexual"], "nsfw": true}}, "gone": ["01GONEGONEX"]});
        assert_eq!(names(&clear(set, &said).unwrap()), ["n01CLEANCLEAN"]);
    }

    #[test]
    fn an_unknown_flag_status_fails_closed() {
        let set = || vec![mine("01CLEANCLEAN")];
        // no answer shape it can read: nothing is kept (and the caller holds nothing, asking again later)
        for bad in [
            json!(null),
            json!({}),
            json!([]),
            json!({"flags": {}}),
            json!({"gone": []}),
            json!({"flags": [], "gone": []}),
            json!({"flags": {}, "gone": {}}),
            json!({"error": "flags_unavailable"}),
        ] {
            assert!(clear(set(), &bad).is_none(), "{bad}");
        }
        let said = json!({"flags": {}, "gone": []});
        assert_eq!(
            clear(set(), &said).unwrap().len(),
            1,
            "a real all-clear keeps it"
        );
        // an id the lookup cannot take is never drawn as clean
        let mut odd = mine("01CLEANCLEAN");
        odd.id = "x".into();
        let mut empty = mine("01CLEANCLEAN");
        empty.id.clear();
        assert!(clear(vec![odd, empty], &said).unwrap().is_empty());
        // and so is one past the 100 a request can carry
        let many: Vec<Emote> = (0..101)
            .map(|i| mine(&format!("01ABCDEFGH{i:03}")))
            .collect();
        assert_eq!(ask_ids(&many).len(), 100);
        assert_eq!(clear(many, &said).unwrap().len(), 100);
    }
}
