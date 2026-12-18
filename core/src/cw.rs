//! content-warning gate: a flagged emote never draws as a picture and is never offered, unless the
//! viewer opted its category in.
//!
//! the site, the extension and the desktop app hide a flagged emote unless the viewer opted that
//! category in (`viewer_show_*`: nsfw, violence, drugs, hate; all off by default). this terminal keeps the
//! same four switches in its config (`show_nsfw` … ), process-wide like the case reading ([`set_shown`]).
//! a flagged emote enters as a hidden placeholder ([`hidden`]): its name, provider and id (so the law
//! ranks it where it would have ranked) and NO address, so there is no picture to fetch and nothing for
//! tab or the picker to offer. it still owns its word: under the emote law a typed word in a room means
//! the ROOM's emote, so a flagged room emote leaves the word plain text and never lets a same-named
//! global draw in its place (the site and the extension draw a box there; text is this terminal's box).
//!
//! fail closed: a row says it is flagged in any spelling the server or 7tv uses, with any non-empty
//! value, and a category no switch covers (weapons, csam, self harm, scam, spam, and any name this code
//! does not know) is never shown, whatever the switches say. an emote the flag lookup cannot label (the
//! lookup failed, answered something odd, or the id cannot be asked about) is treated as flagged. the
//! server's own channel and global routes answer nothing at all when they cannot read the flags, so a row
//! that arrives has been labelled.

use serde::{de::Error as _, Deserialize, Deserializer};
use serde_json::Value;

use crate::emote::Emote;
use std::sync::atomic::{AtomicU8, Ordering};

/// the categories a viewer can opt in to (bit set = shown).
pub const SEXUAL: u8 = 1;
pub const VIOLENCE: u8 = 1 << 1;
pub const DRUGS: u8 = 1 << 2;
pub const HATE: u8 = 1 << 3;
/// everything no switch covers: never shown.
const ALWAYS: u8 = 1 << 7;
/// the four switches together.
pub const OPT_IN: u8 = SEXUAL | VIOLENCE | DRUGS | HATE;

/// the categories the viewer shows. one value for the whole process, set at start and by the settings
/// screen; every parse of an api row reads it.
#[cfg(not(any(test, feature = "test-switches")))]
static SHOWN: AtomicU8 = AtomicU8::new(0);
// each test runs on its own thread: its own switches, so parallel tests never see each other's. the
// app crate's tests turn this on too (feature test-switches, its dev-dependency only): its age-step
// tests switch categories on while other tests read rows, and one shared value let them race
#[cfg(any(test, feature = "test-switches"))]
thread_local!(static SHOWN: AtomicU8 = const { AtomicU8::new(0) });

/// the categories (a mask of [`OPT_IN`]) that are shown from now on.
pub fn set_shown(mask: u8) {
    #[cfg(not(any(test, feature = "test-switches")))]
    SHOWN.store(mask & OPT_IN, Ordering::Relaxed);
    #[cfg(any(test, feature = "test-switches"))]
    SHOWN.with(|s| s.store(mask & OPT_IN, Ordering::Relaxed));
}

pub fn shown() -> u8 {
    #[cfg(not(any(test, feature = "test-switches")))]
    return SHOWN.load(Ordering::Relaxed);
    #[cfg(any(test, feature = "test-switches"))]
    SHOWN.with(|s| s.load(Ordering::Relaxed))
}

/// one category's name, in any spelling the server, 7tv or the scanner uses, as its bit.
fn cat_bit(name: &str) -> u8 {
    match name {
        "nsfw" | "sexual" => SEXUAL,
        "violence" | "gore" => VIOLENCE,
        "drugs" | "drug" => DRUGS,
        "hate" => HATE,
        _ => ALWAYS,
    }
}

/// what one flag field says, as category bits (0 = nothing flagged). a value this code cannot read is
/// [`ALWAYS`]: a shape it does not know is a flag, not a clean row.
fn bits(v: &Value, boolean: bool) -> u8 {
    match v {
        Value::Null | Value::Bool(false) => 0,
        Value::Bool(true) if boolean => SEXUAL,
        Value::String(s) if s.is_empty() => 0,
        Value::String(s) if !boolean => cat_bit(s),
        Value::Array(a) if !boolean => a
            .iter()
            .fold(0, |m, x| m | x.as_str().map_or(ALWAYS, cat_bit)),
        Value::Number(n) if n.as_f64() == Some(0.0) => 0,
        _ => ALWAYS,
    }
}

/// every category a wire row is flagged for, as bits.
fn mask_of(row: &Value) -> u8 {
    FLAG_KEYS.iter().fold(0, |m, k| match row.get(k) {
        None => m,
        // `nsfw` and `nsfw_flagged` are yes / no; the others name categories
        Some(v) => m | bits(v, matches!(*k, "nsfw" | "nsfw_flagged")),
    })
}

/// is a row with these categories held back from this viewer?
fn held(mask: u8, shown: u8) -> bool {
    mask != 0 && (mask & ALWAYS != 0 || mask & !shown != 0)
}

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

/// is this wire row held back from the viewer: flagged for any category they have not opted in to (or
/// for one nobody can)? any value but an absent, null, false, zero or empty one counts as a flag, whatever
/// its type.
pub fn flagged(row: &Value) -> bool {
    held(mask_of(row), shown())
}

/// 7tv's own verdict on an emote of a personal set: its `data.flags` sexual bit. (bit 16 of the
/// set ENTRY's flags is "override twitch global", not a content flag.)
pub fn stv_flagged(emote: &Value) -> bool {
    emote
        .get("data")
        .and_then(|d| d.get("flags"))
        .and_then(Value::as_u64)
        .is_some_and(|f| f & STV_SEXUAL != 0 && held(SEXUAL, shown()))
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
                // a listed id is flagged: held unless its categories are all ones the viewer opted in to
                // (one listed with none, or in a shape this code cannot read, is held)
                let ok = match flags.get(&e.id) {
                    None => true,
                    Some(f) => {
                        let m = mask_of(f);
                        f.is_object() && m != 0 && !held(m, shown())
                    }
                };
                let clean = asked_of && ok && !gone.iter().any(|g| g.as_str() == Some(&e.id));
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

    #[test]
    fn an_opted_in_category_shows_and_nothing_else_does() {
        let row = |extra: Value| row("Lewd", BAD, extra);
        let held_for = |extra: Value| flagged(&row(extra));
        // nothing opted in: every flag holds, as before
        for extra in [
            json!({"cw_cats": ["sexual"]}),
            json!({"nsfw": true}),
            json!({"cw_cats": ["gore"]}),
            json!({"cw": "drugs"}),
            json!({"cwCats": ["hate"]}),
        ] {
            assert!(held_for(extra.clone()), "{extra}");
        }
        set_shown(SEXUAL);
        assert!(!held_for(json!({"cw_cats": ["sexual"]})));
        assert!(!held_for(json!({"nsfw": true})));
        assert!(!held_for(
            json!({"nsfw": true, "cw_cats": ["nsfw", "sexual"]})
        ));
        assert!(
            !held_for(json!({"cw_cats": "sexual"})),
            "a lone name reads too"
        );
        assert!(
            held_for(json!({"cw_cats": ["sexual", "hate"]})),
            "one held category holds it"
        );
        assert!(held_for(json!({"cw_cats": ["gore"]})));
        set_shown(OPT_IN);
        assert!(!held_for(
            json!({"cw_cats": ["gore", "drug", "hate", "sexual"]})
        ));
        // what no switch covers never shows, nor does what cannot be read
        for extra in [
            json!({"cw_cats": ["csam"]}),
            json!({"cw_cats": ["weapon"]}),
            json!({"cw_cats": ["self_harm"]}),
            json!({"cw_cats": ["mystery"]}),
            json!({"cw_cats": [7]}),
            json!({"cw_cats": {"a": 1}}),
            json!({"nsfw": {"x": 1}}),
            json!({"nsfw": "yes"}),
            json!({"cw": true}),
            json!({"nsfw_flagged": 1}),
            json!({"nsfw": true, "cw_cats": ["sexual", "csam"]}),
        ] {
            assert!(held_for(extra.clone()), "{extra}");
        }
        assert!(!held_for(json!({})) && !held_for(json!({"cw_cats": [], "nsfw": false})));
        // junk bits cannot be switched on
        set_shown(0xff);
        assert_eq!(shown(), OPT_IN);
        assert!(held_for(json!({"cw_cats": ["csam"]})));
    }

    #[test]
    fn an_opted_in_emote_draws_and_is_offered_again() {
        let flagged_row = row("Lewd", BAD, json!({"cw_cats": ["sexual"]}));
        let build = || EmoteSet::from_list(answer(vec![flagged_row.clone()]).emotes);
        assert!(build().get("Lewd").is_none());
        set_shown(SEXUAL);
        let set = build();
        assert!(set.get("Lewd").is_some());
        assert!(drawn(&set, "Lewd"));
        assert!(!set.offer("Le").first.is_empty() || !set.offer("Le").rest.is_empty());
        set_shown(VIOLENCE);
        assert!(
            build().get("Lewd").is_none(),
            "another category's switch is not this one's"
        );
    }

    #[test]
    fn the_flag_lookups_answer_is_read_by_category_too() {
        let e = |id: &str| {
            let mut e = Emote::gone("X").unwrap();
            e.id = id.into();
            e.name = id.into();
            e
        };
        let (a, b, c, d) = (
            "01AAAAAAAAAA",
            "01BBBBBBBBBB",
            "01CCCCCCCCCC",
            "01DDDDDDDDDD",
        );
        let answer = json!({
            "flags": {
                a: {"nsfw": true, "cw_cats": ["sexual"]},
                b: {"cw_cats": ["gore"]},
                c: {},
                d: "odd",
            },
            "gone": [],
        });
        let ids = |shown_mask: u8| {
            set_shown(shown_mask);
            let mut fine = Vec::new();
            for id in [a, b, c, d] {
                let mut em = e(id);
                em.url = format!("https://cdn.7tv.app/emote/{id}/1x.webp");
                let out = clear(vec![em], &answer).unwrap();
                if out[0].url.starts_with("https://") {
                    fine.push(id);
                }
            }
            fine
        };
        assert!(ids(0).is_empty());
        assert_eq!(ids(SEXUAL), [a]);
        assert_eq!(
            ids(OPT_IN),
            [a, b],
            "listed with nothing, or in a shape unknown, stays held"
        );
    }

    #[test]
    fn sevens_own_sexual_flag_is_the_sexual_switch() {
        let v = json!({"data": {"flags": STV_SEXUAL}});
        assert!(stv_flagged(&v));
        set_shown(VIOLENCE | DRUGS | HATE);
        assert!(stv_flagged(&v));
        set_shown(SEXUAL);
        assert!(!stv_flagged(&v));
        assert!(!stv_flagged(&json!({"data": {"flags": 0}})));
    }
}
