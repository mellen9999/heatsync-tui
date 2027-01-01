//! your own heatsync emotes from the keyboard: `/emote add|rm|mv|undo|import` and the
//! rows behind `/emotes`. every call goes through the heatsync login to the
//! `/api/cli/emotes` routes (scope `account`), which run the same code as the
//! site, so slot limits, one-emote-per-name and the cdn allowlist are the
//! server's to enforce. nothing is cached: `rm` and `mv` read your list fresh,
//! so a stale name can never remove the wrong slot.

use crate::app::{App, Feed};
use crate::hsauth::{self, Client, Outcome, Refused};
use heatsync_core::emote::Emote;
use heatsync_core::i18n::{tr, trf};
use heatsync_core::notice::{self, Id, Op};
use heatsync_core::slash::EmoteOp;
use serde_json::{json, Value};

/// the server's inventory is 5000 slots; a longer list is hostile.
const MAX_ROWS: usize = 5000;
/// the table's own slot bound.
const MAX_SLOT: u64 = 50_000;
/// the longest name the server keeps.
const MAX_NAME: usize = 100;

/// one row of your inventory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Slot {
    pub slot: u32,
    pub name: String,
    pub source: String,
}

/// `GET /api/cli/emotes` → rows by slot. a row with no slot or no name is
/// dropped, names lose control bytes, and the list is capped.
pub fn parse_slots(v: &Value) -> Vec<Slot> {
    let rows = v.get("emotes").and_then(Value::as_array);
    let mut out: Vec<Slot> = rows
        .into_iter()
        .flatten()
        .take(MAX_ROWS)
        .filter_map(|r| {
            let slot = r.get("slot_number")?.as_u64().filter(|s| *s <= MAX_SLOT)? as u32;
            let s = |k: &str| r.get(k).and_then(Value::as_str);
            let name: String = s("custom_name")
                .or_else(|| s("name"))?
                .chars()
                .filter(|c| !c.is_control())
                .take(MAX_NAME)
                .collect();
            if name.trim().is_empty() {
                return None;
            }
            let source: String = s("source")
                .unwrap_or_default()
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
                .take(32)
                .collect();
            Some(Slot { slot, name, source })
        })
        .collect();
    out.sort_by_key(|s| s.slot);
    out.dedup_by_key(|s| s.slot);
    out
}

/// `GET /api/cli/emotes` → the emotes as pictures, for Tab. a row with no usable
/// name or no https / root-relative url is dropped, and so is a content-flagged one (core::cw); the list is capped.
pub fn parse_own(v: &Value, base: &str) -> Vec<Emote> {
    v.get("emotes")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .take(MAX_ROWS)
        .filter_map(|r| own_row(r, base))
        .collect()
}

/// one row of your list as a picture, or `None` for a row that cannot be one.
pub(crate) fn own_row(r: &Value, base: &str) -> Option<Emote> {
    if heatsync_core::cw::flagged(r) {
        return None;
    }
    let s = |k: &str| r.get(k).and_then(Value::as_str).filter(|x| !x.is_empty());
    let name: String = s("custom_name")
        .or_else(|| s("name"))?
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_NAME)
        .collect();
    if !valid_name(&name) {
        return None;
    }
    let url = s("url")?;
    let url = if url.starts_with('/') && !url.starts_with("//") {
        format!("{base}{url}")
    } else if url.starts_with("https://") {
        url.to_string()
    } else {
        return None;
    };
    Some(Emote {
        name,
        url,
        provider: s("source").unwrap_or("hs").chars().take(32).collect(),
        id: s("hash").unwrap_or_default().chars().take(200).collect(),
        animated: false,
        zero_width: r
            .get("zero_width")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        global: false,
        kind: Default::default(),
        season: None,
        pop: 0,
        real: None,
    })
}

/// the slot that holds exactly this name.
pub fn slot_of(rows: &[Slot], name: &str) -> Option<u32> {
    rows.iter().find(|s| s.name == name).map(|s| s.slot)
}

/// a name that can be an emote word: one token, a sane length.
pub fn valid_name(n: &str) -> bool {
    !n.is_empty()
        && n.chars().count() <= MAX_NAME
        && !n.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// the add request body for an emote as the focused tab draws it.
pub fn add_body(e: &Emote) -> Value {
    let mut b = json!({
        "emoteUrl": e.url,
        "emoteName": e.name,
        "customName": e.name,
        "source": if e.provider.is_empty() { "unknown" } else { e.provider.as_str() },
        "zeroWidth": e.zero_width,
    });
    if !e.id.is_empty() && e.id.len() <= 200 {
        b["sourceId"] = json!(e.id);
    }
    b
}

impl Client {
    /// a 2xx answer, or why not: what the server answered and the words for it.
    pub(crate) fn emote_call(
        &self,
        method: &str,
        path: &str,
        body: Option<Value>,
    ) -> Result<Value, Refused> {
        match self.call(method, path, body) {
            Err(e) => Err(Refused::none(e)),
            Ok((st, v)) if (200..300).contains(&st) => Ok(v),
            Ok((st, v)) => Err(Refused::of(st, &v, self.base())),
        }
    }

    fn slots(&self) -> Result<Vec<Slot>, Refused> {
        self.emote_call("GET", "/api/cli/emotes", None)
            .map(|v| parse_slots(&v))
    }

    /// your inventory as pictures (Tab's "yours" tier).
    pub fn my_emotes(&self) -> Result<Vec<Emote>, String> {
        self.my_emotes_ver().map(|(list, _)| list)
    }

    /// the same, with the answer's `ver` (the account's set counter, read just before the rows); `None` when
    /// the server sends none.
    pub fn my_emotes_ver(&self) -> Result<(Vec<Emote>, Option<u64>), String> {
        self.emote_call("GET", "/api/cli/emotes", None)
            .map(|v| {
                (
                    parse_own(&v, self.base()),
                    v.get("ver").and_then(Value::as_u64),
                )
            })
            .map_err(|r| r.words)
    }

    /// add the emote as it is drawn: what the server did with it.
    pub(crate) fn emote_add(&self, e: &Emote) -> Result<Added, Refused> {
        let v = self.emote_call("POST", "/api/cli/emotes", Some(add_body(e)))?;
        Ok(added_from(&v, &e.name))
    }

    pub(crate) fn emote_rename(&self, slot: u32, new: &str) -> Result<String, Refused> {
        let v = self.emote_call(
            "PUT",
            &format!("/api/cli/emotes/{slot}/rename"),
            Some(json!({ "newName": new })),
        )?;
        Ok(echoed(&v, new))
    }

    fn emote_remove(&self, slot: u32) -> Result<(), Refused> {
        self.emote_call("DELETE", &format!("/api/cli/emotes/{slot}"), None)
            .map(drop)
    }

    /// take a streamer's third-party emotes into your inventory: what the server did.
    fn emote_import(
        &self,
        channel: &str,
        platform: Option<&str>,
        providers: &[String],
    ) -> Result<Imported, Refused> {
        let mut body = json!({ "channel": channel });
        if let Some(p) = platform {
            body["platform"] = json!(p);
        }
        if !providers.is_empty() {
            body["providers"] = json!(providers);
        }
        let v = self.emote_call("POST", "/api/cli/emotes/import-channel", Some(body))?;
        let n = |k: &str| v.get(k).and_then(Value::as_u64).unwrap_or(0);
        Ok(Imported {
            imported: n("imported"),
            skipped: n("skipped"),
            can_undo: v.get("canUndo").and_then(Value::as_bool) == Some(true),
        })
    }

    /// undo the last change; what the server says it did, when it says.
    pub fn emote_undo(&self) -> Result<Option<String>, String> {
        let v = self
            .emote_call("POST", "/api/cli/emotes/undo", None)
            .map_err(|r| r.words)?;
        Ok(v.get("action")
            .and_then(Value::as_str)
            .map(|a| a.chars().filter(|c| !c.is_control()).take(80).collect()))
    }
}

/// what an import did, as the server counted it.
#[derive(Debug, PartialEq, Eq)]
pub struct Imported {
    pub imported: u64,
    pub skipped: u64,
    pub can_undo: bool,
}

/// the words for an import that worked: how many came in, how many you had, and the way back.
fn imported_words(channel: &str, i: &Imported) -> String {
    let said = trf(
        "inventory.imported",
        &[
            ("n", &i.imported.to_string()),
            ("channel", channel),
            ("skipped", &i.skipped.to_string()),
        ],
    );
    if i.imported > 0 && i.can_undo {
        format!("{said} · {}", tr("inventory.import_undo"))
    } else {
        said
    }
}

/// an import that did not: a provider being down is said as that (nothing came in, ask again).
fn import_refused(r: &Refused) -> Outcome {
    if r.own {
        return failed(r.words.clone());
    }
    failed(match r.status {
        503 => tr("inventory.import_down").into(),
        401 => notice::line(Id::ManageLogin, ""),
        _ => r.words.clone(),
    })
}

/// what an add did: the name it landed under, the emote a full list gave
/// up to make room, or that it was already there. `slot` is the server's own number for the row: kept
/// for the rename that follows an add, never shown.
#[derive(Debug, PartialEq, Eq)]
pub struct Added {
    pub name: String,
    pub slot: Option<u64>,
    pub replaced: Option<String>,
    pub already: bool,
}

fn added_from(v: &Value, fallback: &str) -> Added {
    let clean = |s: &str| -> String {
        s.chars()
            .filter(|c| !c.is_control())
            .take(MAX_NAME)
            .collect()
    };
    Added {
        name: echoed(v, fallback),
        slot: v
            .get("slot")
            .and_then(Value::as_u64)
            .filter(|s| *s <= MAX_SLOT),
        replaced: v
            .get("evicted")
            .and_then(|e| e.get("name"))
            .and_then(Value::as_str)
            .map(clean)
            .filter(|n| !n.is_empty()),
        already: v.get("alreadyExists").and_then(Value::as_bool) == Some(true),
    }
}

/// an undo that reverted many emotes at once ("removed 300 imported emotes"):
/// this client has no redo for those.
fn bulk(what: &str) -> bool {
    what.split_whitespace()
        .nth(1)
        .and_then(|n| n.parse::<u32>().ok())
        .is_some_and(|n| n > 1)
}

/// the name the server kept (it cleans names), else the one we sent.
fn echoed(v: &Value, fallback: &str) -> String {
    v.get("name")
        .and_then(Value::as_str)
        .filter(|n| valid_name(n))
        .unwrap_or(fallback)
        .to_string()
}

fn done(text: String) -> Outcome {
    Outcome { ok: true, text }
}

fn failed(text: String) -> Outcome {
    Outcome { ok: false, text }
}

/// an answer that is not a 2xx, said the way every app says it (core `notice`): by its status.
/// a remove of a slot that was already empty is a remove that worked. the sentences that are this
/// terminal's alone (no account permission, a server without the routes) are said as they are.
fn told(op: Op, name: &str, r: &Refused) -> Outcome {
    if r.own {
        return failed(r.words.clone());
    }
    let id = notice::says(op, r.status);
    let text = notice::line(id, name);
    Outcome {
        ok: matches!(id, Id::RemoveOk),
        text,
    }
}

/// run one change against the account and say what happened. blocking: callers
/// keep it off the UI thread. `add` is the emote the name draws as (None = the
/// tab draws nothing by that name).
#[cfg(test)]
pub fn run_op(c: &Client, op: &EmoteOp, add: Option<&Emote>) -> Outcome {
    run(c, op, add).0
}

/// `run_op`, and whether the server called the saved login dead (nothing in the words says: they
/// are the contract's, the same in every app).
pub fn run(c: &Client, op: &EmoteOp, add: Option<&Emote>) -> hsauth::Said {
    let dead = |r: &Refused| r.dead_login;
    let (o, dead) = match op {
        EmoteOp::Add(name) => match add {
            None => (
                failed(trf("inventory.add_no_emote", &[("name", name)])),
                false,
            ),
            Some(e) => match c.emote_add(e) {
                Ok(a) if a.already => (
                    done(trf("inventory.already_yours", &[("name", &a.name)])),
                    false,
                ),
                Ok(Added {
                    name,
                    replaced: Some(old),
                    ..
                }) => (
                    done(trf(
                        "inventory.added_replaced",
                        &[("added", &notice::line(Id::AddOk, &name)), ("old", &old)],
                    )),
                    false,
                ),
                Ok(a) => (done(notice::line(Id::AddOk, &a.name)), false),
                Err(r) => (told(Op::Add, name, &r), dead(&r)),
            },
        },
        EmoteOp::Rm(name) => {
            let go = || -> Result<(), Refused> {
                let rows = c.slots()?;
                let slot = slot_of(&rows, name)
                    .ok_or_else(|| Refused::own(trf("inventory.not_yours", &[("name", name)])))?;
                c.emote_remove(slot)
            };
            match go() {
                Ok(()) => (done(notice::line(Id::RemoveOk, name)), false),
                Err(r) => (told(Op::Remove, name, &r), dead(&r)),
            }
        }
        EmoteOp::Mv(old, new) => {
            if !valid_name(new) {
                return (
                    failed(trf("inventory.bad_name", &[("name", new)])),
                    false,
                    None,
                );
            }
            let go = || -> Result<String, Refused> {
                let rows = c.slots()?;
                let slot = slot_of(&rows, old)
                    .ok_or_else(|| Refused::own(trf("inventory.not_yours", &[("name", old)])))?;
                c.emote_rename(slot, new)
            };
            match go() {
                Ok(n) => (done(notice::line(Id::RenameOk, &n)), false),
                Err(r) => (told(Op::Rename, new, &r), dead(&r)),
            }
        }
        EmoteOp::Import {
            channel,
            platform,
            providers,
        } => match c.emote_import(channel, platform.as_deref(), providers) {
            Ok(i) => (done(imported_words(channel, &i)), false),
            Err(r) => (import_refused(&r), dead(&r)),
        },
        EmoteOp::Undo => match c.emote_undo() {
            Ok(Some(what)) if bulk(&what) => (
                done(trf("inventory.undone_bulk", &[("what", &what)])),
                false,
            ),
            Ok(Some(what)) => (done(trf("inventory.undone", &[("what", &what)])), false),
            Ok(None) => (done(tr("inventory.undone_plain").into()), false),
            Err(w) => (
                failed(trf("inventory.undo_failed", &[("why", &w)])),
                hsauth::is_logged_out(&w),
            ),
        },
    };
    (o, dead, None)
}

/// the login, when this run has one and is live (the demo never calls out).
pub(crate) fn client(app: &App) -> Option<Client> {
    matches!(app.feed, Feed::Live { .. })
        .then(|| app.hs.clone())
        .flatten()
}

/// the lines whose emotes `/emote add` looks through (the screen's backlog).
const RECENT: usize = 60;

/// the emote `name` draws as, by the law's own reading: a pick a recent line
/// carries (newest first) beats the tab's set; the set beats a sender's guess;
/// a sender's own emote is what's left. a taken-down pick draws nothing and is
/// never added.
pub fn drawn_as<'a>(
    set: &'a heatsync_core::emote::EmoteSet,
    recent: impl Iterator<Item = &'a heatsync_core::emote::EmoteSet>,
    name: &str,
) -> Option<Emote> {
    use heatsync_core::emote::RefKind;
    let mut sender = None;
    for e in recent.filter_map(|r| r.get(name)) {
        if e.kind == RefKind::Gone || e.url.is_empty() {
            continue;
        }
        if e.kind == RefKind::Pick {
            return Some(e.clone());
        }
        sender.get_or_insert(e);
    }
    set.get(name).or(sender).cloned()
}

/// `/emote …`: checks, then the call on its own thread; the words land as the
/// tab's note, like a mod action's.
pub(crate) fn emote_cmd(app: &mut App, op: EmoteOp) {
    emote_cmd_drawn(app, op, None);
}

/// `emote_cmd`, with the emote an add is for already in hand (the emote menu: the one on the line under
/// the cursor). without it, the name is read as this tab draws it. with a heatsync login the change goes to
/// the account; with none (or for an emote only this machine's list holds) it is made on this machine's
/// list, which needs no login at all.
pub(crate) fn emote_cmd_drawn(app: &mut App, op: EmoteOp, given: Option<Emote>) {
    let Some(ch) = app.channels.get(app.focus) else {
        return;
    };
    // the emote a name draws as in this tab: its set, else one a recent line
    // brought along (a sender's own emote is never in the set)
    let drawn = given.or_else(|| match (&op, app.emotes.get(app.focus)) {
        (EmoteOp::Add(n), Some(set)) => drawn_as(
            set,
            ch.messages.iter().rev().take(RECENT).map(|m| m.refs()),
            n,
        ),
        _ => None,
    });
    let (platform, name) = (ch.platform, ch.name.clone());
    let account = client(app);
    // a word the account holds is the account's to change; one only this machine's list holds is this machine's
    let theirs = |app: &App, w: &str| app.inv_account.iter().any(|e| e.name == w);
    let here = match &op {
        EmoteOp::Add(_) => account.is_none(),
        EmoteOp::Rm(w) | EmoteOp::Mv(w, _) => !theirs(app, w) && crate::liststore::has_word(app, w),
        EmoteOp::Undo => account.is_none() && matches!(app.feed, Feed::Live { .. }),
        EmoteOp::Import { .. } => false,
    };
    if here || (account.is_none() && matches!(op, EmoteOp::Rm(_) | EmoteOp::Mv(..))) {
        app.status = Some(device_op(app, &op, drawn.as_ref()));
        return;
    }
    let Some(c) = account else {
        app.status = Some(match &op {
            EmoteOp::Import {
                channel,
                platform,
                providers,
            } => device_import(app, channel, platform.as_deref(), providers),
            _ => tr("input.talk_no_login").into(),
        });
        return;
    };
    hsauth::spawn_emote(&c.clone(), app.hs_tx.clone(), platform, name, move || {
        run(&c, &op, drawn.as_ref())
    });
}

/// a change to this machine's list, and the words for it.
fn device_op(app: &mut App, op: &EmoteOp, drawn: Option<&Emote>) -> String {
    match op {
        EmoteOp::Add(name) => match drawn {
            None => trf("inventory.add_no_emote", &[("name", name)]),
            Some(e) => crate::liststore::save(app, e, false),
        },
        EmoteOp::Rm(w) => crate::liststore::remove(app, w),
        EmoteOp::Mv(old, new) => crate::liststore::rename(app, old, new),
        EmoteOp::Undo => crate::devhistory::step(app, false),
        EmoteOp::Import { .. } => tr("input.talk_no_login").into(),
    }
}

/// `/emote import <channel>` with no login: the third-party emotes of a room this run has loaded (one open
/// in a tab), saved on this machine's list. a room that is not loaded has nothing here to save.
fn device_import(
    app: &mut App,
    channel: &str,
    platform: Option<&str>,
    providers: &[String],
) -> String {
    let plat = platform
        .and_then(heatsync_core::Platform::from_id)
        .unwrap_or(heatsync_core::Platform::Twitch);
    let set = app.refresh.room_set(&crate::refresh::key(plat, channel));
    let room: Vec<Emote> = set
        .room_emotes()
        .into_iter()
        .filter(|e| matches!(e.provider.as_str(), "7tv" | "bttv" | "ffz"))
        .filter(|e| providers.is_empty() || providers.contains(&e.provider))
        .collect();
    if room.is_empty() {
        return trf("list.import_closed", &[("channel", channel)]);
    }
    let (new, have, left) = crate::liststore::save_many(app, &room);
    trf(
        "list.imported",
        &[
            ("n", &new.to_string()),
            ("channel", channel),
            ("have", &have.to_string()),
            ("left", &left.to_string()),
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hsauth::testkit::{client, Fake};

    fn emote(name: &str) -> Emote {
        Emote {
            name: name.into(),
            url: "https://cdn.7tv.app/emote/01ABC/2x.webp".into(),
            provider: "7tv".into(),
            id: "01ABC".into(),
            animated: false,
            zero_width: false,
            global: false,
            kind: Default::default(),
            season: None,
            pop: 0,
            real: None,
        }
    }

    fn list(rows: &[(u32, &str)]) -> Value {
        json!({"emotes": rows.iter().map(|(s, n)| json!({"slot_number": s, "custom_name": n, "source": "7tv"})).collect::<Vec<_>>()})
    }

    fn seen(f: &Fake) -> Vec<(String, String, Option<Value>)> {
        f.seen
            .lock()
            .unwrap()
            .iter()
            .map(|(m, u, _, b)| (m.clone(), u.replace("https://h.test", ""), b.clone()))
            .collect()
    }

    #[test]
    fn rows_are_read_bounded_and_clean() {
        let v = json!({"emotes": [
            {"slot_number": 9, "custom_name": "b\u{1b}ad", "source": "7tv"},
            {"slot_number": 2, "name": "plain", "source": "bt tv!"},
            {"slot_number": 2, "custom_name": "dupe"},
            {"slot_number": 999999, "custom_name": "huge"},
            {"custom_name": "noslot"},
            {"slot_number": 3},
            {"slot_number": 4, "custom_name": "   "},
            7, null
        ]});
        let rows = parse_slots(&v);
        assert_eq!(
            rows,
            vec![
                Slot {
                    slot: 2,
                    name: "plain".into(),
                    source: "bttv".into()
                },
                Slot {
                    slot: 9,
                    name: "bad".into(),
                    source: "7tv".into()
                },
            ]
        );
        let many = json!({"emotes": (0..MAX_ROWS + 50).map(|i| json!({"slot_number": i, "custom_name": format!("n{i}")})).collect::<Vec<_>>()});
        assert_eq!(parse_slots(&many).len(), MAX_ROWS);
        assert!(parse_slots(&json!({"emotes": "x"})).is_empty());
    }

    #[test]
    fn the_add_body_is_the_sites_add() {
        let b = add_body(&emote("catJAM"));
        assert_eq!(b["emoteUrl"], "https://cdn.7tv.app/emote/01ABC/2x.webp");
        assert_eq!(
            (b["emoteName"].clone(), b["customName"].clone()),
            (json!("catJAM"), json!("catJAM"))
        );
        assert_eq!(
            (b["source"].clone(), b["sourceId"].clone()),
            (json!("7tv"), json!("01ABC"))
        );
        let mut e = emote("x");
        e.provider.clear();
        e.id.clear();
        let b = add_body(&e);
        assert_eq!(b["source"], "unknown");
        assert!(b.get("sourceId").is_none());
    }

    #[test]
    fn add_says_what_it_added_and_posts_the_emote() {
        let f = Fake::new(vec![Ok((
            200,
            json!({"success": true, "slot": 4, "name": "catJAM"}),
        ))]);
        let o = run_op(
            &client(&f),
            &EmoteOp::Add("catJAM".into()),
            Some(&emote("catJAM")),
        );
        assert_eq!(
            o,
            Outcome {
                ok: true,
                text: "saved catJAM".into()
            }
        );
        let s = seen(&f);
        assert_eq!(
            (s[0].0.as_str(), s[0].1.as_str()),
            ("POST", "/api/cli/emotes")
        );
        assert_eq!(s[0].2.as_ref().unwrap()["emoteName"], "catJAM");
    }

    fn add_answer(body: Value) -> Outcome {
        let f = Fake::new(vec![Ok((200, body))]);
        run_op(
            &client(&f),
            &EmoteOp::Add("catJAM".into()),
            Some(&emote("catJAM")),
        )
    }

    #[test]
    fn a_full_inventory_says_which_emote_made_room() {
        let o = add_answer(
            json!({"success": true, "slot": 4, "name": "catJAM", "evicted": {"slot": 9, "name": "old\u{1b}one"}}),
        );
        assert!(o.ok);
        assert_eq!(
            o.text,
            "saved catJAM (replaced oldone — your list was full)"
        );
        // no eviction: the plain line
        let o = add_answer(json!({"success": true, "slot": 4, "name": "catJAM", "evicted": null}));
        assert_eq!(o.text, "saved catJAM");
    }

    #[test]
    fn an_add_answered_without_a_slot_still_says_it_was_added() {
        let o = add_answer(json!({"success": true, "name": "catJAM"}));
        assert!(o.ok);
        assert_eq!(o.text, "saved catJAM");
        // a slot nobody could have stored is no slot
        let o = add_answer(json!({"success": true, "name": "catJAM", "slot": 999999}));
        assert_eq!(o.text, "saved catJAM");
    }

    #[test]
    fn an_emote_you_already_had_is_not_reported_as_added() {
        let o = add_answer(
            json!({"success": true, "slot": 4, "name": "catJAM", "alreadyExists": true}),
        );
        assert!(o.ok);
        assert_eq!(o.text, "catJAM was already yours");
    }

    #[test]
    fn a_server_without_the_routes_says_so_not_404() {
        for call in [
            EmoteOp::Add("catJAM".into()),
            EmoteOp::Rm("catJAM".into()),
            EmoteOp::Mv("catJAM".into(), "x".into()),
            EmoteOp::Undo,
        ] {
            // the server's real body for a missing route (server.ts onError)
            let f = Fake::new(vec![Ok((
                404,
                json!({"error": "not found", "path": "/api/cli/emotes"}),
            ))]);
            let o = run_op(&client(&f), &call, Some(&emote("catJAM")));
            assert!(
                !o.ok && o.text.contains("can't manage emotes yet"),
                "{}",
                o.text
            );
            assert!(!o.text.contains("404"), "{}", o.text);
        }
        // a handler's "not found" about a slot is not a missing route
        let f = Fake::new(vec![Ok((404, json!({"error": "Emote not found in slot"})))]);
        let o = run_op(&client(&f), &EmoteOp::Undo, None);
        assert!(!o.text.contains("can't manage"), "{}", o.text);
        // a handler's own 404 keeps its words
        let f = Fake::new(vec![Ok((404, json!({"error": "no emote in that slot"})))]);
        let o = run_op(&client(&f), &EmoteOp::Undo, None);
        assert!(o.text.contains("no emote in that slot"), "{}", o.text);
    }

    #[test]
    fn undo_does_not_promise_a_redo_it_cannot_give() {
        let f = Fake::new(vec![Ok((
            200,
            json!({"success": true, "action": "removed 300 imported emotes"}),
        ))]);
        let o = run_op(&client(&f), &EmoteOp::Undo, None);
        assert_eq!(
            o.text,
            "undid: removed 300 imported emotes (redo on heatsync.org — this terminal has no redo)"
        );
        let f = Fake::new(vec![Ok((
            200,
            json!({"success": true, "action": "removed Pog"}),
        ))]);
        assert_eq!(
            run_op(&client(&f), &EmoteOp::Undo, None).text,
            "undid: removed Pog"
        );
    }

    #[test]
    fn your_inventory_reads_as_pictures_and_drops_junk_rows() {
        let v = json!({"emotes":[
            {"slot_number":1,"custom_name":"catJAM","hash":"4be0","url":"https://cdn.7tv.app/emote/x/1x.webp","source":"7tv","zero_width":true},
            {"slot_number":2,"name":"Mine","url":"/uploads/e/mine.webp"},
            {"slot_number":3,"name":"NoUrl"},
            {"slot_number":4,"name":"Http","url":"http://insecure/x.webp"},
            {"slot_number":5,"name":"two words","url":"https://cdn/x.webp"},
            {"slot_number":6,"name":"Proto","url":"//evil/x.webp"}
        ]});
        let got = parse_own(&v, "https://h.test");
        assert_eq!(got.len(), 2);
        assert_eq!(
            (
                got[0].name.as_str(),
                got[0].provider.as_str(),
                got[0].id.as_str(),
                got[0].zero_width
            ),
            ("catJAM", "7tv", "4be0", true)
        );
        assert_eq!(
            (got[1].url.as_str(), got[1].provider.as_str()),
            ("https://h.test/uploads/e/mine.webp", "hs")
        );
        assert!(parse_own(&json!({}), "x").is_empty());
        // your own flagged emote is not drawn or offered either: no opt-in is read here
        let v = json!({"emotes": [
            {"custom_name": "Raw", "url": "https://c/1.webp", "nsfw_flagged": true},
            {"custom_name": "Cats", "url": "https://c/2.webp", "mod_flagged_categories": ["gore"]},
            {"custom_name": "Wire", "url": "https://c/3.webp", "cw_cats": ["sexual"]},
            {"custom_name": "Fine", "url": "https://c/4.webp", "nsfw_flagged": false, "mod_flagged_categories": []}]});
        let got = parse_own(&v, "https://h.test");
        assert_eq!(
            got.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
            ["Fine"]
        );
        assert!(parse_own(&json!({"emotes": 5}), "x").is_empty());
    }

    #[test]
    fn a_senders_own_emote_in_a_recent_line_can_be_added() {
        use heatsync_core::emote::EmoteSet;
        let room = EmoteSet::from_list([emote("Kappa")]);
        let line = EmoteSet::from_list([emote("TheirOwn")]);
        let older = EmoteSet::from_list([Emote {
            url: "https://cdn.7tv.app/emote/OLD/2x.webp".into(),
            ..emote("TheirOwn")
        }]);
        // the set misses, the newest line that has it answers
        let got = drawn_as(&room, [&line, &older].into_iter(), "TheirOwn").unwrap();
        assert_eq!(got.url, line.get("TheirOwn").unwrap().url);
        // the set wins when it has the name
        assert_eq!(
            drawn_as(&room, [&line].into_iter(), "Kappa").unwrap().name,
            "Kappa"
        );
        assert!(drawn_as(&room, [&line].into_iter(), "Nope").is_none());
    }

    #[test]
    fn add_takes_what_a_visible_line_draws_by_the_laws_order() {
        use heatsync_core::emote::{EmoteSet, RefKind};
        let url = |u: &str| Emote {
            url: u.into(),
            ..emote("Pog")
        };
        let room = EmoteSet::from_list([url("https://room/pog")]);
        let with = |e: Emote| EmoteSet::from_list([e]);
        let pick = with(Emote {
            kind: RefKind::Pick,
            ..url("https://pick/pog")
        });
        let guess = with(url("https://sender/pog")); // a relay guess: below the room
        let gone = with(Emote::gone("Pog").unwrap());
        // a line's pick beats the room, even when a newer line only guessed
        let got =
            |lines: &[&EmoteSet]| drawn_as(&room, lines.iter().copied(), "Pog").map(|e| e.url);
        assert_eq!(got(&[&guess, &pick]).as_deref(), Some("https://pick/pog"));
        // a sender's guess loses to the room
        assert_eq!(got(&[&guess]).as_deref(), Some("https://room/pog"));
        // a taken-down pick is never added: not an empty url, not the pick
        assert_eq!(got(&[&gone]).as_deref(), Some("https://room/pog"));
        let bare = EmoteSet::new();
        assert!(drawn_as(&bare, [&gone].into_iter(), "Pog").is_none());
    }

    #[test]
    fn add_of_a_word_the_tab_does_not_draw_never_calls_out() {
        let f = Fake::new(vec![]);
        let o = run_op(&client(&f), &EmoteOp::Add("nope".into()), None);
        assert!(
            !o.ok && o.text.contains("nope") && o.text.contains("isn't an emote"),
            "{}",
            o.text
        );
        assert!(seen(&f).is_empty());
    }

    #[test]
    fn every_add_refusal_is_the_contracts_line_for_its_status() {
        for (st, body, want) in [
            (
                409,
                json!({"error": "emote name already in inventory", "slot": 3}),
                "already have an emote named catJAM",
            ),
            (
                403,
                json!({"error": "slot_limit_reached", "max": 5000}),
                "your list is full. remove some first",
            ),
            (
                503,
                json!({"error": "Moderation service unavailable, try again"}),
                "moderation busy, try again",
            ),
            (
                400,
                json!({"error": "global emotes cannot be added to personal inventory"}),
                "couldn't add catJAM",
            ),
            (
                400,
                json!({"error": "emote URL must be from a known CDN"}),
                "couldn't add catJAM",
            ),
            (429, json!({"error": "too many"}), "couldn't add catJAM"),
            (
                500,
                json!({"error": "boom with internals"}),
                "couldn't add catJAM",
            ),
        ] {
            let f = Fake::new(vec![Ok((st, body))]);
            let o = run_op(
                &client(&f),
                &EmoteOp::Add("catJAM".into()),
                Some(&emote("catJAM")),
            );
            assert!(!o.ok, "{st}");
            assert_eq!(o.text, want, "{st}");
        }
    }

    #[test]
    fn a_missing_permission_and_a_dead_login_keep_their_own_words() {
        // this terminal lacks the account box: the fix is a command, not a retry
        let f = Fake::new(vec![Ok((
            403,
            json!({"error": "x", "error_code": "scope_missing"}),
        ))]);
        let o = run_op(
            &client(&f),
            &EmoteOp::Add("catJAM".into()),
            Some(&emote("catJAM")),
        );
        assert!(!o.ok && o.text.contains("tick account"), "{}", o.text);
        // a dead login says what every app says, and the caller is told to drop it
        let f = Fake::new(vec![Ok((
            401,
            json!({"error": "x", "error_code": "cli_token_invalid"}),
        ))]);
        let (o, dead, _) = run(
            &client(&f),
            &EmoteOp::Add("catJAM".into()),
            Some(&emote("catJAM")),
        );
        assert!(!o.ok && dead);
        assert_eq!(o.text, "log in to add emotes");
        // any other 401 reads the same, but is not a reason to drop the login
        let f = Fake::new(vec![Ok((401, json!({"error": "no"})))]);
        let (o, dead, _) = run(
            &client(&f),
            &EmoteOp::Add("catJAM".into()),
            Some(&emote("catJAM")),
        );
        assert_eq!((o.text.as_str(), dead), ("log in to add emotes", false));
        // the other ops that need the login say the other login line
        let f = Fake::new(vec![Ok((
            401,
            json!({"error": "x", "error_code": "cli_token_invalid"}),
        ))]);
        let (o, dead, _) = run(&client(&f), &EmoteOp::Rm("a".into()), None);
        assert_eq!(
            (o.text.as_str(), dead),
            ("sign in to keep your emotes everywhere", true)
        );
    }

    #[test]
    fn offline_is_said_not_swallowed() {
        let f = Fake::new(vec![Err("can't reach heatsync".into())]);
        let o = run_op(&client(&f), &EmoteOp::Add("a".into()), Some(&emote("a")));
        assert!(!o.ok);
        assert_eq!(o.text, "couldn't add a");
    }

    #[test]
    fn rm_finds_the_slot_by_exact_name_then_deletes_it() {
        let f = Fake::new(vec![
            Ok((200, list(&[(3, "Kappa"), (7, "kappa")]))),
            Ok((200, json!({"success": true, "slot": 7}))),
        ]);
        let o = run_op(&client(&f), &EmoteOp::Rm("kappa".into()), None);
        assert_eq!(o.text, "removed kappa");
        let s = seen(&f);
        assert_eq!(
            (s[0].0.as_str(), s[0].1.as_str()),
            ("GET", "/api/cli/emotes")
        );
        assert_eq!(
            (s[1].0.as_str(), s[1].1.as_str()),
            ("DELETE", "/api/cli/emotes/7")
        );
    }

    #[test]
    fn rm_of_something_you_do_not_have_deletes_nothing() {
        let f = Fake::new(vec![Ok((200, list(&[(3, "Kappa")])))]);
        let o = run_op(&client(&f), &EmoteOp::Rm("Pog".into()), None);
        assert!(
            !o.ok && o.text.contains("you don't have an emote called Pog"),
            "{}",
            o.text
        );
        assert_eq!(seen(&f).len(), 1);
    }

    #[test]
    fn rm_of_a_slot_already_empty_is_a_remove_that_worked() {
        let f = Fake::new(vec![
            Ok((200, list(&[(3, "a")]))),
            Ok((404, json!({"error": "Emote not found in slot"}))),
        ]);
        let o = run_op(&client(&f), &EmoteOp::Rm("a".into()), None);
        assert!(o.ok, "{}", o.text);
        assert_eq!(o.text, "removed a");
    }

    #[test]
    fn rm_reports_a_failed_delete_and_a_failed_list() {
        let f = Fake::new(vec![
            Ok((200, list(&[(3, "a")]))),
            Ok((500, json!({"error": "Failed to remove emote"}))),
        ]);
        let o = run_op(&client(&f), &EmoteOp::Rm("a".into()), None);
        assert!(!o.ok);
        assert_eq!(o.text, "remove failed: a");
        let f = Fake::new(vec![Ok((500, json!({})))]);
        let o = run_op(&client(&f), &EmoteOp::Rm("a".into()), None);
        assert!(!o.ok);
        assert_eq!(o.text, "remove failed: a");
        let f = Fake::new(vec![Err("can't reach heatsync".into())]);
        let o = run_op(&client(&f), &EmoteOp::Rm("a".into()), None);
        assert_eq!(o.text, "remove failed: a");
    }

    #[test]
    fn mv_renames_the_slot_and_shows_the_name_the_server_kept() {
        let f = Fake::new(vec![
            Ok((200, list(&[(5, "old")]))),
            Ok((200, json!({"success": true, "slot": 5, "name": "New"}))),
        ]);
        let o = run_op(&client(&f), &EmoteOp::Mv("old".into(), "new".into()), None);
        assert_eq!(o.text, "renamed to New");
        let s = seen(&f);
        assert_eq!(
            (s[1].0.as_str(), s[1].1.as_str()),
            ("PUT", "/api/cli/emotes/5/rename")
        );
        assert_eq!(s[1].2, Some(json!({"newName": "new"})));
    }

    #[test]
    fn mv_refuses_a_bad_new_name_and_a_taken_one_in_words() {
        let f = Fake::new(vec![]);
        let o = run_op(
            &client(&f),
            &EmoteOp::Mv("a".into(), "two words".into()),
            None,
        );
        assert!(!o.ok && o.text.contains("one word"), "{}", o.text);
        assert!(seen(&f).is_empty());
        let f = Fake::new(vec![
            Ok((200, list(&[(5, "a")]))),
            Ok((409, json!({"error": "Name already used in another slot"}))),
        ]);
        let o = run_op(&client(&f), &EmoteOp::Mv("a".into(), "b".into()), None);
        assert!(!o.ok);
        assert_eq!(
            o.text, "already have an emote named b",
            "a name you hold is the add's own clash"
        );
        let f = Fake::new(vec![
            Ok((200, list(&[(5, "a")]))),
            Ok((500, json!({"error": "boom"}))),
        ]);
        let o = run_op(&client(&f), &EmoteOp::Mv("a".into(), "b".into()), None);
        assert!(!o.ok);
        assert_eq!(o.text, "rename failed — try again");
        let f = Fake::new(vec![Err("can't reach heatsync".into())]);
        let o = run_op(&client(&f), &EmoteOp::Mv("a".into(), "b".into()), None);
        assert_eq!(o.text, "rename failed — try again");
        let f = Fake::new(vec![Ok((200, list(&[])))]);
        let o = run_op(&client(&f), &EmoteOp::Mv("a".into(), "b".into()), None);
        assert!(
            o.text.contains("you don't have an emote called a"),
            "{}",
            o.text
        );
    }

    fn import_op(channel: &str, platform: Option<&str>, providers: &[&str]) -> EmoteOp {
        EmoteOp::Import {
            channel: channel.into(),
            platform: platform.map(Into::into),
            providers: providers.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn an_import_sends_the_channel_and_says_what_came_in_and_the_way_back() {
        let f = Fake::new(vec![Ok((
            200,
            json!({"success": true, "channel": "x_7", "imported": 41, "skipped": 3,
                   "providers": {"7tv": 30, "bttv": 8, "ffz": 3}, "canUndo": true, "emotes": []}),
        ))]);
        let o = run_op(
            &client(&f),
            &import_op("x_7", Some("kick"), &["7tv", "ffz"]),
            None,
        );
        assert!(o.ok, "{}", o.text);
        assert_eq!(
            o.text,
            "imported 41 from x_7 · 3 already yours · /emote undo takes it back"
        );
        let s = seen(&f);
        assert_eq!(s[0].0, "POST");
        assert_eq!(s[0].1, "/api/cli/emotes/import-channel");
        assert_eq!(
            s[0].2,
            Some(json!({"channel": "x_7", "platform": "kick", "providers": ["7tv", "ffz"]}))
        );
    }

    #[test]
    fn an_import_with_nothing_said_asks_for_everything_and_leaves_the_platform_to_the_server() {
        let f = Fake::new(vec![Ok((
            200,
            json!({"success": true, "imported": 0, "skipped": 12, "canUndo": false}),
        ))]);
        let o = run_op(&client(&f), &import_op("x_7", None, &[]), None);
        assert_eq!(seen(&f)[0].2, Some(json!({"channel": "x_7"})));
        // nothing came in: no way back is offered for it
        assert!(o.ok && !o.text.contains("undo"), "{}", o.text);
        assert!(o.text.starts_with("imported 0 from x_7"), "{}", o.text);
    }

    #[test]
    fn a_provider_being_down_says_nothing_came_in() {
        let f = Fake::new(vec![Ok((503, json!({"error": "7tv is down"})))]);
        let o = run_op(&client(&f), &import_op("x_7", None, &[]), None);
        assert!(!o.ok);
        assert_eq!(
            o.text,
            "a provider was down — nothing imported, try again in a minute"
        );
    }

    #[test]
    fn an_import_that_is_refused_says_why_in_the_servers_words() {
        // slots full / youtube: the server's own sentence
        let f = Fake::new(vec![Ok((
            400,
            json!({"error": "your emote slots are full"}),
        ))]);
        let o = run_op(&client(&f), &import_op("x_7", None, &[]), None);
        assert!(!o.ok && o.text.contains("slots are full"), "{}", o.text);
        // the account box is missing: the fix is a login
        let f = Fake::new(vec![Ok((
            403,
            json!({"error": "x", "error_code": "scope_missing"}),
        ))]);
        let o = run_op(&client(&f), &import_op("x_7", None, &[]), None);
        assert!(!o.ok && o.text.contains("tick account"), "{}", o.text);
        // too fast
        let f = Fake::new(vec![Ok((429, json!({"error": "slow down"})))]);
        let o = run_op(&client(&f), &import_op("x_7", None, &[]), None);
        assert_eq!(o.text, "too fast — wait a moment");
        // a dead login is dropped
        let f = Fake::new(vec![Ok((
            401,
            json!({"error": "x", "error_code": "cli_token_invalid"}),
        ))]);
        let (o, dead, _) = run(&client(&f), &import_op("x_7", None, &[]), None);
        assert!(!o.ok && dead);
        // a server without the route says so
        let f = Fake::new(vec![Ok((404, json!({"error": "not found", "path": "/x"})))]);
        let o = run_op(&client(&f), &import_op("x_7", None, &[]), None);
        assert_eq!(o.text, "this heatsync server can't manage emotes yet");
    }

    #[test]
    fn undo_says_what_it_undid_or_why_not() {
        let f = Fake::new(vec![Ok((
            200,
            json!({"success": true, "action": "removed \"catJAM\"", "canUndo": false}),
        ))]);
        let o = run_op(&client(&f), &EmoteOp::Undo, None);
        assert_eq!(o.text, "undid: removed \"catJAM\"");
        assert_eq!(seen(&f)[0].0, "POST");
        let f = Fake::new(vec![Ok((200, json!({"success": true})))]);
        assert_eq!(
            run_op(&client(&f), &EmoteOp::Undo, None).text,
            "undid your last emote change"
        );
        let f = Fake::new(vec![Ok((400, json!({"error": "nothing to undo"})))]);
        let o = run_op(&client(&f), &EmoteOp::Undo, None);
        assert!(!o.ok && o.text.contains("nothing to undo"), "{}", o.text);
    }

    #[test]
    fn the_token_never_reaches_a_message() {
        let f = Fake::new(vec![Ok((
            401,
            json!({"error": "hscli_SECRET bad", "error_code": "cli_token_invalid"}),
        ))]);
        let o = run_op(&client(&f), &EmoteOp::Undo, None);
        assert!(!o.text.contains("SECRET"), "{}", o.text);
    }
}
