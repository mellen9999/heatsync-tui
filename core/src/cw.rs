//! content-warning gate: a flagged emote never draws as a picture and is never offered.
//!
//! the site, the extension and the desktop app hide a flagged emote unless the viewer opted that
//! category in (`viewer_show_*`). this terminal has no settings path to read an opt-in from, so
//! every category is hidden. a flagged emote enters as a hidden placeholder ([`hidden`]): its name,
//! provider and id (so the law ranks it where it would have ranked) and NO address, so there is no
//! picture to fetch and nothing for tab or the picker to offer. it still owns its word: under the
//! emote law a typed word in a room means the ROOM's emote, so a flagged room emote leaves the word
//! plain text and never lets a same-named global draw in its place (the site and the extension draw
//! a box there; text is this terminal's box).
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

/// the placeholder for a flagged api row: it keeps the row's name, provider and id and nothing to
/// draw. `None` when the row has no usable name (then there is no word to hold).
pub fn hidden(row: &Value) -> Option<Emote> {
    let s = |k: &str| row.get(k).and_then(Value::as_str).unwrap_or_default();
    let mut e = Emote::gone(s("name"))?;
    e.provider = crate::sanitize::clean(s("provider"));
    e.id = s("id").chars().take(200).collect();
    Some(e)
}

/// `deserialize_with` for an api list of emotes: a flagged row becomes its [`hidden`] placeholder
/// before it can become an [`Emote`] with an address; a row that is not an emote at all still
/// fails the whole answer.
pub fn emotes<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Emote>, D::Error> {
    let mut out = Vec::new();
    for r in Vec::<Value>::deserialize(d)? {
        if flagged(&r) {
            out.extend(hidden(&r));
        } else {
            out.push(serde_json::from_value(r).map_err(D::Error::custom)?);
        }
    }
    Ok(out)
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

/// the emotes a `/api/emote-flags` answer leaves clean. one it flags or lists as gone, or was never
/// asked about (an id it cannot take, past the 100), becomes a hidden pick: its word is plain text.
/// a list the answer does not cover in the `{flags, gone}` shape is `None`: the caller holds nothing.
pub fn clear(emotes: Vec<Emote>, answer: &Value) -> Option<Vec<Emote>> {
    let flags = answer.get("flags")?.as_object()?;
    let gone = answer.get("gone")?.as_array()?;
    let asked = ask_ids(&emotes).len();
    let mut seen = 0;
    Some(
        emotes
            .into_iter()
            .filter_map(|e| {
                let asked_of = askable(&e.id) && seen < asked;
                seen += usize::from(asked_of);
                let clean = asked_of
                    && !flags.contains_key(&e.id)
                    && !gone.iter().any(|g| g.as_str() == Some(&e.id));
                if clean {
                    Some(e)
                } else {
                    Emote::gone(&e.name)
                }
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emote::{segments, EmoteSet, EmoteSetResponse, RefKind, Segment};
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
        let shown: Vec<_> = owner.iter().filter(|e| e.kind != RefKind::Gone).collect();
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0].name, "Mine");
        assert_eq!(owner.len(), 3, "the other two hold their words, hidden");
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

    fn names<'a>(v: &[&'a Emote]) -> Vec<&'a str> {
        v.iter().map(|e| e.name.as_str()).collect()
    }

    fn visible(v: Vec<Emote>) -> usize {
        v.iter().filter(|e| e.kind != RefKind::Gone).count()
    }

    #[test]
    fn a_personal_set_keeps_what_heatsync_leaves_clean_and_only_that() {
        let set = vec![
            mine("01FLAGGEDXX"),
            mine("01GONEGONEX"),
            mine("01CLEANCLEAN"),
        ];
        let said = json!({"flags": {"01FLAGGEDXX": {"cw_cats": ["sexual"], "nsfw": true}}, "gone": ["01GONEGONEX"]});
        let got = clear(set, &said).unwrap();
        let shown: Vec<&Emote> = got.iter().filter(|e| e.kind != RefKind::Gone).collect();
        assert_eq!(names(&shown), ["n01CLEANCLEAN"]);
        assert_eq!(
            got.len(),
            3,
            "the flagged and the gone keep their words as hidden picks"
        );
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
            visible(clear(set(), &said).unwrap()),
            1,
            "a real all-clear keeps it"
        );
        // an id the lookup cannot take is never drawn as clean
        let mut odd = mine("01CLEANCLEAN");
        odd.id = "x".into();
        let mut empty = mine("01CLEANCLEAN");
        empty.id.clear();
        assert_eq!(visible(clear(vec![odd, empty], &said).unwrap()), 0);
        // and so is one past the 100 a request can carry
        let many: Vec<Emote> = (0..101)
            .map(|i| mine(&format!("01ABCDEFGH{i:03}")))
            .collect();
        assert_eq!(ask_ids(&many).len(), 100);
        assert_eq!(visible(clear(many, &said).unwrap()), 100);
    }

    #[test]
    fn a_flagged_room_emote_holds_its_word_and_no_global_takes_it() {
        let global = EmoteSet::from_global_list(
            answer(vec![
                row("Foo", "01GLOBALGLOB", json!({})),
                row("Bar", "01BARBARBAR", json!({})),
            ])
            .emotes,
        );
        let mut set = EmoteSet::from_list(
            answer(vec![
                row("Foo", BAD, json!({"cw_cats": ["sexual"]})),
                row("Fob", OK, json!({})),
            ])
            .emotes,
        );
        set.merge(global);
        assert!(set.get("Foo").is_none(), "not the room's, not the global's");
        assert!(!drawn(&set, "Foo"), "plain text");
        assert!(drawn(&set, "Bar") && drawn(&set, "Fob"), "the rest draws");
        let r = set.offer("fo");
        let offered: Vec<_> = r.first.into_iter().chain(r.rest).collect();
        assert_eq!(offered, ["Fob"], "tab offers neither copy of Foo");
        assert!(set.room_get("Foo").is_none());
        // the same through the owner tier
        let owner = crate::emote::owner_list(
            &json!({"emotes": [{"name": "Foo", "url": "/u/a.webp", "hash": "a", "nsfw": true}]}),
            "https://x.invalid",
        );
        let set = EmoteSet::from_parts(owner, answer(vec![row("Foo", OK, json!({}))]).emotes);
        assert!(
            set.get("Foo").is_none(),
            "an owner's flagged emote holds the word too"
        );
        // a clean emote that outranks the flagged one in the room still wins the word
        let mut ffz = row("Foo", OK, json!({}));
        ffz["provider"] = json!("ffz");
        let both = EmoteSet::from_list(
            answer(vec![row("Foo", BAD, json!({"cw_cats": ["gore"]})), ffz]).emotes,
        );
        assert!(
            drawn(&both, "Foo"),
            "the law ranks it as it would have ranked unflagged"
        );
    }
}
