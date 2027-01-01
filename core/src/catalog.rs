//! heatsync's emote search, read with no trust: what tab asks when a word is not an emote here
//! (`GET /api/emote-search?q=<word>&p=7tv,bttv,ffz`: public, no login, one page). the word leaves the machine
//! when tab is pressed on it, or when typing rests on it for a quarter second (`search_while_typing` turns that
//! off; a word you keep typing is not sent), and only a word that could be an emote's name ([`query`]).
//!
//! every row is checked before it can be offered ([`parse`]): a name that is a legal emote name and holds
//! what was typed, an id in its provider's own shape, the picture's address made here from that id on the
//! provider's own cdn (the answer's address is never fetched as given), and its content flags said and clean
//! (`core::cw`: this terminal shows no flagged picture, and a row that does not say is not offered). one
//! copy per name goes on, the most carried, then by the law's provider order.
//!
//! a hit is only ever a candidate: stepped onto with tab it is the draft's pick for its name ([`Picks`]),
//! and the line that leaves with it carries it, so every heatsync app draws the picture that was picked.

use serde_json::Value;

use crate::emote::{self, Emote};

/// the longest word the server takes.
pub const MAX_QUERY: usize = 50;
/// the shortest word worth asking about, and the shortest emote name.
pub const MIN_NAME: usize = 2;
const MAX_NAME: usize = 64;
/// rows read from one provider's list.
const ROWS: usize = 300;
/// hits one answer may add to a walk (the server's own page is 300).
pub const MAX_HITS: usize = 300;
/// the providers asked, in the law's order for two of one name that are carried the same: ffz, 7tv, bttv,
/// then heatsync's own uploads (`hs`). the same four every surface of the site asks.
pub const PROVIDERS: [&str; 4] = ["ffz", "7tv", "bttv", "hs"];
/// the request's `p`.
pub const ASK: &str = "7tv,bttv,ffz,hs";
/// picks one draft holds.
const PICKS_MAX: usize = 64;
/// picks one sent line names (what the server files for a line).
pub const SENT_MAX: usize = 25;

/// what to ask the search for a tabbed `word`, lowercased; `None` = nothing is asked. a word of two to
/// fifty of `a-z 0-9 _ - : .` (the server's own rule), not a `@name`, and not a modifier word (`w!`,
/// `ffzWide`: those change the emote beside them and are no emote's name). a leading `:` is the emote
/// list's mark, not part of the name.
pub fn query(word: &str) -> Option<String> {
    let word = word.strip_prefix(':').unwrap_or(word);
    let q = word.to_ascii_lowercase();
    let ok = (MIN_NAME..=MAX_QUERY).contains(&q.len())
        && q.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_-:.".contains(&b))
        && emote::modifier(word).is_none();
    ok.then_some(q)
}

/// the ext's `NAME_RE`, for what a third party hands us as an emote name.
pub(crate) fn clean_name(n: &str) -> bool {
    (MIN_NAME..=MAX_NAME).contains(&n.len())
        && n.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_:-()".contains(&b))
}

/// the picture's address for a provider's id, or `None` when the id is not in that provider's shape
/// (the server's own `ID_RE`). `given` is the answer's address: read only for which of ffz's own files
/// it names (its still or its moving copy, and the size), and only when it is that emote's on ffz's cdn.
pub(crate) fn address(provider: &str, id: &str, given: &str) -> Option<String> {
    let all = |ok: fn(&u8) -> bool| id.bytes().all(|b| ok(&b));
    let hex = |b: &u8| b.is_ascii_hexdigit();
    match provider {
        "7tv" => {
            let crockford = |b: &u8| {
                b.is_ascii_digit() || (b.is_ascii_alphabetic() && !b"ILOUilou".contains(b))
            };
            ((id.len() == 26 && all(crockford)) || (id.len() == 24 && all(hex)))
                .then(|| format!("https://cdn.7tv.app/emote/{id}/1x.webp"))
        }
        "bttv" => {
            (id.len() == 24 && all(hex)).then(|| format!("https://cdn.betterttv.net/emote/{id}/1x"))
        }
        "ffz" => {
            if !(1..=9).contains(&id.len()) || !all(u8::is_ascii_digit) {
                return None;
            }
            let base = format!("https://cdn.frankerfacez.com/emote/{id}/");
            let given = given
                .strip_prefix("//")
                .map_or_else(|| given.to_string(), |rest| format!("https://{rest}"));
            let file = given.strip_prefix(&base).filter(|f| {
                matches!(
                    *f,
                    "1" | "2" | "4" | "animated/1" | "animated/2" | "animated/4"
                )
            });
            Some(format!("{base}{}", file.unwrap_or("1")))
        }
        // one of heatsync's own uploads: its id is its hash, and its picture is the answer's address,
        // read only when it is an upload on heatsync's own origin or its cdn (never any other host)
        "hs" => {
            let name = given
                .strip_prefix("https://cdn.heatsync.org/uploads/")
                .or_else(|| given.strip_prefix("https://heatsync.org/uploads/"))?;
            let file = !name.is_empty()
                && name.len() <= 128
                && name != "."
                && !name.contains("..")
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b));
            ((8..=64).contains(&id.len()) && all(hex) && file).then(|| given.to_string())
        }
        _ => None,
    }
}

/// the page an emote has on its provider's own site (heatsync's own upload: heatsync.org's page), or `None`
/// for one with no such page (a platform's own) or an id that is not in the provider's shape (the same check
/// as [`address`]).
pub fn page(provider: &str, id: &str) -> Option<String> {
    // one of heatsync's own uploads: its page on heatsync.org, by its 64-hex hash (the site's emote menu
    // offers it for that shape only; anything else was never kept and lands on the 404)
    if matches!(provider, "hs" | "heatsync" | "upload" | "inventory") {
        let hash = id.len() == 64 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        return hash.then(|| format!("https://heatsync.org/search/emotes/{id}"));
    }
    address(provider, id, "")?;
    Some(match provider {
        "7tv" => format!("https://7tv.app/emotes/{id}"),
        "bttv" => format!("https://betterttv.com/emotes/{id}"),
        "ffz" => format!("https://www.frankerfacez.com/emoticon/{id}"),
        _ => return None,
    })
}

/// how many channels carry a row (`pop`): a whole number, 0 when the row does not say or says nonsense.
fn pop(row: &Value) -> u64 {
    row.get("pop")
        .and_then(Value::as_f64)
        .filter(|p| p.is_finite() && *p >= 1.0)
        .map_or(0, |p| p.min(1e12) as u64)
}

/// one row of `results.<provider>` as an emote, or `None` for a row that fails any check.
fn hit(row: &Value, provider: &str, q: &str) -> Option<Emote> {
    // a row that does not say what it is flagged as is from before the route said so: never a picture
    if !row.get("cw_cats").is_some_and(Value::is_array) || crate::cw::flagged(row) {
        return None;
    }
    let name = row.get("name")?.as_str().filter(|n| clean_name(n))?;
    if !name.to_ascii_lowercase().contains(q) {
        return None;
    }
    let id = row.get("id")?.as_str()?;
    let given = row.get("url").and_then(Value::as_str).unwrap_or_default();
    let url = address(provider, id, given)?;
    let zero_width = row.get("zeroWidth").and_then(Value::as_bool) == Some(true);
    let mut e = emote::msg_ref(name, &url, provider, zero_width)?;
    e.id = id.to_string();
    e.animated = row.get("animated").and_then(Value::as_bool) == Some(true);
    e.pop = pop(row);
    Some(e)
}

/// the emotes an answer offers for `q` (the word as asked: [`query`]). one per name: the most carried,
/// and between two carried the same the earlier of [`PROVIDERS`], then the earlier row. the order is the
/// answer's own; `EmoteSet::found` puts them in the law's.
pub fn parse(answer: &Value, q: &str) -> Vec<Emote> {
    let mut out: Vec<Emote> = Vec::new();
    for p in PROVIDERS {
        let rows = answer
            .get("results")
            .and_then(|r| r.get(p))
            .and_then(Value::as_array);
        for e in rows
            .into_iter()
            .flatten()
            .take(ROWS)
            .filter_map(|r| hit(r, p, q))
        {
            match out.iter_mut().find(|o| o.name == e.name) {
                Some(o) if e.pop > o.pop => *o = e,
                Some(_) => {}
                None => out.push(e),
            }
        }
    }
    if out.len() > MAX_HITS {
        // the most carried stay; a stable sort keeps the answer's order among the rest
        out.sort_by_key(|e| std::cmp::Reverse(e.pop));
        out.truncate(MAX_HITS);
    }
    out
}

/// whether an answer for `q` is the WHOLE answer: nothing cut off (not `partial`, fewer rows than the route
/// caps one list at) and every row holding the word. a longer word's answer is then exactly this one cut to
/// the rows that hold it, so it need not be asked. a row without a name, or a tag hit that does not hold
/// the word, makes it not whole: the longer word may keep one the shorter lost.
pub fn whole(answer: &Value, q: &str) -> bool {
    if answer.get("partial").and_then(Value::as_bool) == Some(true) {
        return false;
    }
    let mut rows = 0;
    for p in PROVIDERS {
        let Some(list) = answer
            .get("results")
            .and_then(|r| r.get(p))
            .and_then(Value::as_array)
        else {
            continue;
        };
        rows += list.len();
        let holds = |r: &Value| {
            r.get("name")
                .and_then(Value::as_str)
                .is_some_and(|n| n.to_ascii_lowercase().contains(q))
        };
        if !list.iter().all(holds) {
            return false;
        }
    }
    rows < ROWS
}

/// the pictures picked on purpose in the line being written, by name: one meaning per name in a draft.
/// a pick belongs to its draft: it is parked with it, it leaves with the line, and it is over when its
/// word has left the box (typing the name again is a hand-typed word).
#[derive(Clone, Debug, Default, PartialEq)]
/// the second list holds, for a pick that is the season's own picture of its name, the plain copy it stood beside
/// in the offer (a search answer): what a send saves in its place. none = nothing is saved for it.
pub struct Picks(Vec<Emote>, Vec<Emote>);

impl Picks {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn get(&self, name: &str) -> Option<&Emote> {
        self.0.iter().find(|e| e.name == name)
    }

    /// `e`'s name means this picture now. what it meant before comes back, so a tab step that was only
    /// passed can leave the name as it found it ([`Self::restore`]).
    pub fn put(&mut self, e: Emote) -> Option<Emote> {
        let e = e.into_pick();
        let was = self.take(&e.name);
        self.1.retain(|p| p.name != e.name);
        self.0.push(e);
        if self.0.len() > PICKS_MAX {
            self.0.remove(0);
        }
        was
    }

    /// the plain copy the season pick of `name` stood beside (call right after the pick is put); `None` clears it.
    pub fn set_plain(&mut self, name: &str, plain: Option<Emote>) {
        self.1.retain(|p| p.name != name);
        if let Some(p) =
            plain.filter(|p| p.name == name && p.season.is_none() && self.get(name).is_some())
        {
            self.1.push(p);
        }
    }

    /// the plain copy the season pick of `name` stood beside.
    pub fn plain(&self, name: &str) -> Option<&Emote> {
        self.1.iter().find(|p| p.name == name)
    }

    /// `name` means what it did before a step: `was`, or a hand-typed word again.
    pub fn restore(&mut self, name: &str, was: Option<Emote>) {
        self.take(name);
        self.1.retain(|p| p.name != name);
        self.0.extend(was);
    }

    fn take(&mut self, name: &str) -> Option<Emote> {
        let i = self.0.iter().position(|e| e.name == name)?;
        Some(self.0.remove(i))
    }

    /// the pick a typed word means: its name, or (a name ending in 0 is the overlay of the name without it)
    /// the name before the 0.
    fn of_word(&self, w: &str) -> Option<&Emote> {
        self.get(w).or_else(|| {
            w.strip_suffix('0')
                .filter(|b| !b.is_empty())
                .and_then(|b| self.get(b))
        })
    }

    /// a pick of a season's own picture is a pick only while that season is in force (`live`): a box left open
    /// over new year's midnight sends the plain word. the draft's other picks, and every saved emote, stand.
    pub fn expire_seasons(&mut self, live: Option<crate::seasons::Season>) {
        if self
            .0
            .iter()
            .all(|e| e.season.is_none() || e.season == live)
        {
            return;
        }
        self.0.retain(|e| e.season.is_none() || e.season == live);
        let kept: Vec<String> = self.0.iter().map(|e| e.name.clone()).collect();
        self.1.retain(|p| kept.contains(&p.name));
    }

    /// a pick whose word is no longer in the box is over (its `name0` spelling is the same word).
    pub fn prune(&mut self, text: &str) {
        if !self.0.is_empty() {
            let kept: Vec<String> = text
                .split_whitespace()
                .filter_map(|w| self.of_word(w).map(|e| e.name.clone()))
                .collect();
            self.0.retain(|e| kept.contains(&e.name));
            self.1.retain(|p| kept.contains(&p.name));
        }
    }

    /// the picks a line names, in the line's order, each once.
    pub fn sent(&self, text: &str) -> Vec<Emote> {
        let mut out: Vec<Emote> = Vec::new();
        if self.0.is_empty() {
            return out;
        }
        for w in text.split_whitespace() {
            if out.len() >= SENT_MAX {
                break;
            }
            if let Some(e) = self
                .of_word(w)
                .filter(|e| !out.iter().any(|o| o.name == e.name))
            {
                out.push(e.clone());
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn an_emote_has_a_page_on_its_providers_site_only_with_an_id_in_that_shape() {
        assert_eq!(
            page("7tv", "01F6MQ33FG000FFJ97ZB8MWDBY").as_deref(),
            Some("https://7tv.app/emotes/01F6MQ33FG000FFJ97ZB8MWDBY")
        );
        assert_eq!(
            page("bttv", "54fa8f1401e468494b85b537").as_deref(),
            Some("https://betterttv.com/emotes/54fa8f1401e468494b85b537")
        );
        assert_eq!(
            page("ffz", "28138").as_deref(),
            Some("https://www.frankerfacez.com/emoticon/28138")
        );
        let hash = "0123456789abcdef".repeat(4);
        assert_eq!(
            page("heatsync", &hash).as_deref(),
            Some(format!("https://heatsync.org/search/emotes/{hash}").as_str())
        );
        assert!(page("hs", &hash.to_uppercase()).is_none());
        for (p, id) in [
            ("twitch", "25"),
            ("hs", "abc"),
            ("7tv", "../x"),
            ("7tv", "short"),
            ("ffz", "12x"),
            ("bttv", ""),
        ] {
            assert!(page(p, id).is_none(), "{p} {id}");
        }
    }

    use super::*;
    use crate::emote::{EmoteSet, RefKind};
    use serde_json::json;

    const STV: &str = "01F6X47D7G0000374S98XE8MFQ";
    const STV2: &str = "01HNSX5KV00006MJ9E5DCB2GRT";
    const BTTV: &str = "59f27b3f4ebd8047f54dee29";

    fn row(name: &str, id: &str, extra: Value) -> Value {
        let mut r = json!({"name": name, "id": id, "url": "https://evil.test/x.webp", "cw_cats": [], "nsfw": false});
        for (k, v) in extra.as_object().into_iter().flatten() {
            r[k] = v.clone();
        }
        r
    }

    fn answer(stv: Vec<Value>, ffz: Vec<Value>, bttv: Vec<Value>) -> Value {
        json!({"results": {"7tv": stv, "ffz": ffz, "bttv": bttv}, "merged": []})
    }

    #[test]
    fn a_word_is_asked_only_when_it_could_be_an_emotes_name() {
        assert_eq!(query("4Shrug").as_deref(), Some("4shrug"));
        assert_eq!(
            query(":nyan").as_deref(),
            Some("nyan"),
            "the list's colon is not the name"
        );
        assert_eq!(query("peepo-Sad_2.0").as_deref(), Some("peepo-sad_2.0"));
        for no in [
            "k",
            "",
            "@me_own",
            "héllo",
            "two words",
            "a/b",
            "https://x.y",
            "w!",
            "ffzWide",
            "c!#fff",
        ] {
            assert_eq!(query(no), None, "{no:?}");
        }
        assert_eq!(query(&"a".repeat(50)).map(|q| q.len()), Some(50));
        assert_eq!(query(&"a".repeat(51)), None);
    }

    #[test]
    fn a_hit_is_its_name_its_id_and_an_address_made_here() {
        let a = answer(
            vec![row(
                "4Shrug",
                STV,
                json!({"pop": 574, "animated": true, "zeroWidth": true}),
            )],
            vec![row(
                "4ShrugFF",
                "226912",
                json!({"url": "https://cdn.frankerfacez.com/emote/226912/2"}),
            )],
            vec![row("4ShrugB", BTTV, json!({"pop": 3.9}))],
        );
        let got = parse(&a, "4shrug");
        let by = |n: &str| got.iter().find(|e| e.name == n).unwrap();
        let s = by("4Shrug");
        assert_eq!(
            s.url,
            format!("https://cdn.7tv.app/emote/{STV}/1x.webp"),
            "never the answer's address"
        );
        assert_eq!(
            (s.provider.as_str(), s.id.as_str(), s.pop),
            ("7tv", STV, 574)
        );
        assert!(s.animated && s.zero_width);
        assert_eq!(
            by("4ShrugFF").url,
            "https://cdn.frankerfacez.com/emote/226912/2",
            "ffz's own file of that id"
        );
        assert_eq!(
            by("4ShrugB").url,
            format!("https://cdn.betterttv.net/emote/{BTTV}/1x")
        );
        assert_eq!(by("4ShrugB").pop, 3);
        assert_eq!(got.len(), 3);
    }

    #[test]
    fn heatsyncs_own_uploads_are_asked_for_with_the_other_three_and_kept_by_hash_and_upload_address(
    ) {
        assert_eq!(ASK, "7tv,bttv,ffz,hs");
        const H: &str = "0123456789abcdef0123456789abcdef";
        let hs = |name: &str, id: &str, url: &str| row(name, id, json!({"url": url}));
        let a = json!({"results": {"hs": [
            hs("Mine", H, "https://cdn.heatsync.org/uploads/0123abcd.webp"),
            hs("Own", H, "https://heatsync.org/uploads/0123abcd.webp"),
            hs("Evil", H, "https://evil.test/uploads/0123abcd.webp"),
            hs("Near", H, "https://cdn.heatsync.org.evil.test/uploads/a.webp"),
            hs("Dots", H, "https://cdn.heatsync.org/uploads/../x.webp"),
            hs("Path", H, "https://cdn.heatsync.org/uploads/a/b.webp"),
            hs("Rel", H, "/uploads/0123abcd.webp"),
            hs("Short", "abc", "https://cdn.heatsync.org/uploads/a.webp"),
            hs("NotHex", "zzzzzzzzzz", "https://cdn.heatsync.org/uploads/a.webp"),
            hs("Naked", H, ""),
        ], "7tv": [], "ffz": [], "bttv": []}, "merged": []});
        let got = parse(&a, "");
        let names: Vec<&str> = got.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["Mine", "Own"]);
        let m = &got[0];
        assert_eq!(
            (m.provider.as_str(), m.id.as_str(), m.url.as_str()),
            ("hs", H, "https://cdn.heatsync.org/uploads/0123abcd.webp")
        );
        // an upload's page is heatsync's, by a whole hash only; it is told apart from an addon's id
        assert!(page("hs", H).is_none());
        assert_eq!(crate::law::Pic::hash(m), Some(H));
        // one name on a third party and in heatsync's uploads: the more carried wins, a tie goes to the third party
        let b = json!({"results": {
            "7tv": [row("Pog", STV, json!({"pop": 5}))],
            "hs": [row("Pog", H, json!({"url": "https://cdn.heatsync.org/uploads/p.webp", "pop": 5}))],
        }, "merged": []});
        assert_eq!(parse(&b, "pog")[0].provider, "7tv");
    }

    #[test]
    fn an_ffz_address_that_is_not_that_emotes_own_file_is_made_again() {
        let at = |url: &str| {
            let a = answer(vec![], vec![row("Pog", "12", json!({"url": url}))], vec![]);
            parse(&a, "pog")[0].url.clone()
        };
        assert_eq!(
            at("//cdn.frankerfacez.com/emote/12/animated/1"),
            "https://cdn.frankerfacez.com/emote/12/animated/1"
        );
        for bad in [
            "https://cdn.frankerfacez.com/emote/13/1",
            "https://cdn.frankerfacez.com/emote/12/../../x",
            "https://cdn.frankerfacez.com.evil.test/emote/12/1",
            "http://cdn.frankerfacez.com/emote/12/1",
            "",
        ] {
            assert_eq!(at(bad), "https://cdn.frankerfacez.com/emote/12/1", "{bad}");
        }
    }

    #[test]
    fn a_row_that_fails_any_check_is_never_offered() {
        let good = || row("Pog", STV, json!({}));
        let mut unsaid = good();
        unsaid.as_object_mut().unwrap().remove("cw_cats");
        let bad = vec![
            unsaid,
            row("Pog", STV, json!({"cw_cats": ["sexual"]})),
            row("Pog", STV, json!({"nsfw": true})),
            row("Pog", STV, json!({"cw_cats": "sexual"})),
            row("Pog", "../../etc", json!({})),
            row("Pog", "0123456789abcdef0123456I", json!({})),
            row("Po g", STV, json!({})),
            row("P", STV, json!({})),
            row("Pog\u{202e}", STV, json!({})),
            row(&"P".repeat(65), STV, json!({})),
            row("Shruge", STV, json!({})),
            json!({"name": 7, "id": STV, "cw_cats": []}),
            json!({"name": "Pog", "id": 7, "cw_cats": []}),
            json!("Pog"),
            json!(null),
        ];
        for r in bad {
            let a = answer(vec![r.clone()], vec![], vec![]);
            assert!(parse(&a, "pog").is_empty(), "{r}");
        }
        // an id in another provider's shape is not that provider's emote
        assert!(parse(
            &answer(vec![], vec![row("Pog", STV, json!({}))], vec![]),
            "pog"
        )
        .is_empty());
        assert!(parse(
            &answer(vec![], vec![], vec![row("Pog", "12", json!({}))]),
            "pog"
        )
        .is_empty());
        assert_eq!(parse(&answer(vec![good()], vec![], vec![]), "pog").len(), 1);
        // an answer that is not the route's shape offers nothing
        for odd in [
            json!(null),
            json!([]),
            json!({"results": []}),
            json!({"results": {"7tv": "x"}}),
        ] {
            assert!(parse(&odd, "pog").is_empty(), "{odd}");
        }
    }

    #[test]
    fn one_copy_per_name_the_most_carried_then_the_laws_provider_order() {
        let a = answer(
            vec![
                row("Pog", STV, json!({"pop": 9})),
                row("KEKW", STV2, json!({"pop": 5})),
            ],
            vec![
                row("Pog", "12", json!({"pop": 4})),
                row("KEKW", "13", json!({"pop": 5})),
            ],
            vec![
                row("KEKW", BTTV, json!({"pop": 5})),
                row("pog", BTTV, json!({})),
            ],
        );
        let got = parse(&a, "");
        let p = |n: &str| got.iter().find(|e| e.name == n).unwrap().provider.clone();
        assert_eq!(p("Pog"), "7tv", "the most carried copy");
        assert_eq!(
            p("KEKW"),
            "ffz",
            "carried the same: ffz, then 7tv, then bttv"
        );
        assert_eq!(p("pog"), "bttv", "another spelling is another name");
        assert_eq!(got.len(), 3);
    }

    #[test]
    fn only_a_whole_answer_can_stand_in_for_a_longer_word() {
        let many: Vec<Value> = (0..ROWS)
            .map(|i| row(&format!("bbq{i}"), &i.to_string(), json!({})))
            .collect();
        let a = |rows: Vec<Value>, extra: Value| {
            let mut v = answer(rows, vec![], vec![]);
            v.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            v
        };
        assert!(whole(
            &a(vec![row("bbqSauce", "1", json!({}))], json!({})),
            "bbq"
        ));
        assert!(
            !whole(
                &a(
                    vec![
                        row("bbqSauce", "1", json!({})),
                        row("Comfy", "2", json!({}))
                    ],
                    json!({})
                ),
                "bbq"
            ),
            "a tag hit"
        );
        assert!(
            !whole(
                &a(
                    vec![row("bbqSauce", "1", json!({}))],
                    json!({"partial": true})
                ),
                "bbq"
            ),
            "partial"
        );
        assert!(!whole(&a(many, json!({})), "bbq"), "at the cap");
    }

    #[test]
    fn an_answer_is_bounded() {
        let ids = |i: usize| format!("{i:024x}");
        let rows: Vec<Value> = (0..400)
            .map(|i| row(&format!("Pog{i}"), &ids(i), json!({"pop": i})))
            .collect();
        let b: Vec<Value> = (0..400)
            .map(|i| row(&format!("PogB{i}"), &ids(i), json!({})))
            .collect();
        let got = parse(&answer(rows, vec![], b), "pog");
        assert_eq!(got.len(), MAX_HITS);
        // 300 rows are read of each list; of those 600 the most carried stay
        assert!(got.iter().any(|e| e.name == "Pog299") && !got.iter().any(|e| e.name == "Pog300"));
        assert_eq!(got.iter().filter(|e| e.pop > 0).count(), 299);
        assert_eq!(
            got.iter().filter(|e| e.name.starts_with("PogB")).count(),
            0,
            "the least carried go first"
        );
    }

    fn pick(name: &str, id: &str) -> Emote {
        let mut e = emote::msg_ref(
            name,
            &format!("https://cdn.7tv.app/emote/{id}/1x.webp"),
            "7tv",
            false,
        )
        .unwrap();
        e.id = id.into();
        e
    }

    #[test]
    fn a_pick_is_its_names_meaning_until_its_word_leaves_the_box() {
        let mut p = Picks::default();
        assert!(p.put(pick("4Shrug", "a")).is_none());
        assert_eq!(p.get("4Shrug").unwrap().kind, RefKind::Pick);
        // another picture of the name takes it, and gives back what it replaced
        let was = p.put(pick("4Shrug", "b"));
        assert_eq!(was.as_ref().map(|e| e.id.as_str()), Some("a"));
        assert_eq!(p.get("4Shrug").unwrap().id, "b");
        // a step only passed leaves the name as it found it
        p.restore("4Shrug", was);
        assert_eq!(p.get("4Shrug").unwrap().id, "a");
        p.restore("4Shrug", None);
        assert!(p.is_empty());

        p.put(pick("4Shrug", "a"));
        p.put(pick("Pog", "c"));
        p.prune("hi 4Shrug there");
        assert!(p.get("Pog").is_none() && p.get("4Shrug").is_some());
        p.prune("hi 4Shrugs");
        assert!(p.is_empty(), "the word is the whole word");
    }

    #[test]
    fn a_pick_spelled_name0_is_the_same_pick_in_the_line_and_in_the_prune() {
        let mut p = Picks::default();
        p.put(pick("Name", "a"));
        let names = |p: &Picks, t: &str| p.sent(t).into_iter().map(|e| e.name).collect::<Vec<_>>();
        // the overlay spelling carries the pick, once however it is typed
        assert_eq!(names(&p, "hi Name0"), ["Name"]);
        assert_eq!(names(&p, "Name Name0"), ["Name"]);
        // a bare 0 and a word that only starts with the name are no spelling of it
        assert!(names(&p, "0 Names0 Name00").is_empty());
        p.prune("hi Name0");
        assert!(p.get("Name").is_some(), "its word is still in the box");
        p.prune("hi");
        assert!(p.is_empty());
    }

    #[test]
    fn a_sent_line_names_its_picks_once_each_in_its_order_and_no_more_than_the_server_files() {
        let mut p = Picks::default();
        for (n, id) in [("B", "1"), ("A", "2"), ("C", "3")] {
            p.put(pick(&format!("{n}{n}"), id));
        }
        let names = |t: &str| p.sent(t).into_iter().map(|e| e.name).collect::<Vec<_>>();
        assert_eq!(names("AA hi BB AA aa"), ["AA", "BB"]);
        assert!(names("just words").is_empty());
        let mut many = Picks::default();
        let text: Vec<String> = (0..40).map(|i| format!("e{i:02}")).collect();
        for n in &text {
            many.put(pick(n, "x"));
        }
        assert_eq!(many.sent(&text.join(" ")).len(), SENT_MAX);
        // a draft never holds more than its bound: the oldest go
        let mut full = Picks::default();
        for i in 0..PICKS_MAX + 5 {
            full.put(pick(&format!("p{i:03}"), "x"));
        }
        assert!(full.get("p000").is_none() && full.get("p068").is_some());
    }

    #[test]
    fn the_search_adds_only_names_nothing_here_holds_in_the_laws_order() {
        let room = |n: &str| pick(n, &format!("room{n}"));
        let set = EmoteSet::from_list([room("PogU"), room("Shrug")]);
        let found = parse(
            &answer(
                vec![
                    row("4Shruging", STV2, json!({"pop": 3})),
                    row("4Shrug", STV, json!({"pop": 574})),
                    row("Shrug", "01F7KNMVKG00088HE25GYNSYE8", json!({"pop": 9000})),
                    row("s4Shrug", "01F7KNMVKG00088HE25GYNSYE9", json!({})),
                ],
                vec![],
                vec![],
            ),
            "shrug",
        );
        assert_eq!(found.len(), 4);
        // typed `4shrug`: the room's Shrug does not match, and the search's own Shrug is no name match either
        assert_eq!(
            set.found("4shrug", &[], None, &found),
            ["4Shrug", "4Shruging", "s4Shrug"]
        );
        // typed `shrug`: the name the room holds is never offered again from the search
        let got = set.found("shrug", &[], None, &found);
        assert!(!got.contains(&"Shrug".to_string()), "{got:?}");
        assert_eq!(got.len(), 3);
        // one you own is held here too
        let mine = [pick("4Shrug", "mine")];
        assert!(!set
            .found("4shrug", &mine, None, &found)
            .contains(&"4Shrug".to_string()));
        assert!(set.found("4shrug", &[], None, &[]).is_empty());
    }
}
