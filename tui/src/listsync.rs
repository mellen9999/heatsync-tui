//! signing in with emotes kept on this machine. the two lists meet by the picture, never lose one, and
//! never leave the machine before the person says so: a signed-out list is private and an account's is
//! public on the profile, so bringing one into the other is one plain question, asked once per account,
//! and "keep on this device" is a real answer. nothing is posted before "y".
//!
//! what is posted is what the account's own routes already take: an add under the picture's REAL name (the
//! server files an add's name as the picture's own row, which vouches for it to every anonymous sender: an
//! alias there would be a name that vouches for itself) and then the rename to the alias. each entry the
//! account is then seen to hold leaves the machine; one that failed stays, and the next start tries again.
//! the union itself is core's (`list::plan_union`): the account's word stays, a picture is never dropped.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use heatsync_core::i18n::{tr, trf};
use heatsync_core::list::{self, fold, ListEntry, ListState, Note, Prov, UnionOpts};
use serde_json::Value;

use crate::app::{App, InputMode};
use crate::hsauth::Client;
use crate::social::Msg;

const ASKED: &str = "emotes-asked";

fn asked_path() -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    Some(crate::config::dir()?.join(ASKED))
}

/// "keep on this device" was the answer for this account.
fn asked_for(id: &str) -> bool {
    asked_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .is_some_and(|t| t.lines().any(|l| l == id))
}

fn mark_asked(id: &str) {
    let Some(p) = asked_path() else { return };
    let mut text = std::fs::read_to_string(&p).unwrap_or_default();
    if text.lines().any(|l| l == id) {
        return;
    }
    // a few accounts at most: the newest ones stay
    let mut ids: Vec<&str> = text.lines().rev().take(15).collect();
    ids.reverse();
    text = ids.join("\n");
    text.push_str(&format!("\n{id}\n"));
    if let Err(e) = crate::usagestore::write_atomic(&p, text.trim_start()) {
        crate::config::save_failed(ASKED, &e);
    }
}

/// the account's id in a `/api/cli/me` answer, as a file-safe word.
fn account_id(me: &Value) -> Option<String> {
    let id = me.pointer("/user/id")?;
    let s = id.as_str().map_or_else(|| id.to_string(), str::to_string);
    let ok = !s.is_empty()
        && s.len() <= 64
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    ok.then_some(s)
}

/// what the account holds, as list entries: the row's own name, and the alias when it gave the row another.
pub(crate) fn account_entries(rows: &Value, base: &str) -> Vec<ListEntry> {
    rows.get("emotes")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|r| {
            let e = crate::inventory::own_row(r, base)?;
            let key = list::entry_of_emote(&e)?;
            let own = r
                .get("name")
                .and_then(Value::as_str)
                .filter(|n| list::is_word(n))
                .unwrap_or(&key.n);
            let alias = (e.name != own).then_some(e.name.as_str());
            ListEntry::make(key.p, &key.id, own, alias, key.z).map(|(e, _)| e)
        })
        .collect()
}

/// at start, signed in with a list on this machine: ask once, unless this account already answered.
pub(crate) fn start(app: &App) {
    if app.device.is_empty() {
        return;
    }
    let Some(c) = crate::talk::client(app) else {
        return;
    };
    crate::talk::spawn(app, c, |c| {
        match c.me().ok().as_ref().and_then(account_id) {
            Some(id) if !asked_for(&id) => Msg::BringAsk(id),
            _ => Msg::Say(String::new()),
        }
    });
}

/// the question, on the status line, until it is answered or the line moves on.
pub(crate) fn ask(app: &mut App, id: String) {
    if app.device.is_empty() {
        return;
    }
    let line = trf(
        "list.bring_ask",
        &[("n", &app.device.entries().len().to_string())],
    );
    app.ask(line.clone(), |a| a.device.ask.is_some());
    app.device.ask = Some((id, line));
}

/// a key while the question stands (normal mode, the line still showing): y brings them, n keeps them here.
/// anything else is no answer: it is asked again at the next start. true = the key was the answer.
pub(crate) fn answer(app: &mut App, k: &KeyEvent) -> bool {
    let Some((id, line)) = app.device.ask.clone() else {
        return false;
    };
    if app.mode != InputMode::Normal || app.status.as_deref() != Some(line.as_str()) {
        app.device.ask = None;
        return false;
    }
    let plain = !k
        .modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
    match k.code {
        KeyCode::Char('y') if plain => {
            app.device.ask = None;
            bring(app, Some(id));
            true
        }
        KeyCode::Char('n') if plain => {
            app.device.ask = None;
            mark_asked(&id);
            app.status = Some(tr("list.kept").into());
            true
        }
        _ => {
            app.device.ask = None;
            false
        }
    }
}

/// which of the entries a sign-in can add as they are, which need the add-then-rename pair, and which stay on
/// the machine. an aliased entry is added under its REAL name, so a real name the account already holds (or a
/// plain entry is about to) cannot go: the add would be refused or would swap the account's own emote out. it
/// stays here, counted, and nothing is lost. heatsync's own pictures stay: a copy of one is the account's own
/// upload to the server. `held` is the words the account holds.
pub(crate) fn split_post(
    post: &[ListEntry],
    held: &[String],
    seen: &HashMap<String, String>,
) -> (Vec<ListEntry>, Vec<ListEntry>) {
    let url = |e: &ListEntry| list::address(e, seen.get(&e.id).map(String::as_str));
    let mut taken: HashSet<String> = held.iter().map(|w| fold(w)).collect();
    for e in post {
        if e.p != Prov::Hs && url(e).is_some() && e.a.is_none() {
            taken.insert(fold(&e.n));
        }
    }
    let (mut batch, mut aliased) = (Vec::new(), Vec::new());
    for e in post {
        if e.p == Prov::Hs || url(e).is_none() {
            continue;
        }
        if e.a.is_none() {
            batch.push(e.clone());
        } else if !taken.contains(&fold(&e.n)) {
            taken.insert(fold(&e.n));
            aliased.push(e.clone());
        }
    }
    (batch, aliased)
}

/// what a bring did, as the thread saw it.
pub(crate) struct Brought {
    /// the pictures the account holds now (read back after the posts): they leave this machine
    pub(crate) held: Vec<String>,
    /// the account's list could be read at the end, so `held` is the truth
    pub(crate) read: bool,
    pub(crate) notes: Vec<Note>,
    pub(crate) failed: bool,
    /// the account this answers for: a clean bring is remembered, so it is not asked again
    pub(crate) id: Option<String>,
}

fn bring_now(
    c: &Client,
    device: &[ListEntry],
    seen: &HashMap<String, String>,
    id: Option<String>,
) -> Brought {
    let down = |id| Brought {
        held: Vec::new(),
        read: false,
        notes: Vec::new(),
        failed: true,
        id,
    };
    let Ok(rows) = c.emote_call("GET", "/api/cli/emotes", None) else {
        return down(id);
    };
    let mine = account_entries(&rows, c.base());
    let held_words: Vec<String> = mine.iter().map(|e| e.word().to_string()).collect();
    let plan = list::plan_union(
        &ListState {
            entries: mine,
            favs: Vec::new(),
        },
        &ListState {
            entries: device.to_vec(),
            favs: Vec::new(),
        },
        &UnionOpts::default(),
    );
    let (batch, aliased) = split_post(&plan.post, &held_words, seen);
    let mut failed = false;
    'posts: for e in batch.iter().chain(&aliased) {
        let Some(url) = list::address(e, seen.get(&e.id).map(String::as_str)) else {
            continue;
        };
        // under the REAL name: an alias is never a name an add files
        let plain = ListEntry {
            a: None,
            ..e.clone()
        };
        let add = match c.emote_add(&list::emote_of(&plain, url)) {
            Ok(a) => a,
            Err(_) => {
                failed = true;
                break 'posts;
            }
        };
        if let (Some(alias), Some(slot)) = (&e.a, add.slot.and_then(|s| u32::try_from(s).ok())) {
            if c.emote_rename(slot, alias).is_err() {
                failed = true;
                break 'posts;
            }
        }
    }
    // what the account holds now is the answer: an entry it holds leaves the machine, whatever the posts said
    let now = c.emote_call("GET", "/api/cli/emotes", None);
    let (held, read) = match &now {
        Ok(v) => (
            account_entries(v, c.base())
                .iter()
                .map(ListEntry::key)
                .collect(),
            true,
        ),
        Err(_) => (Vec::new(), false),
    };
    Brought {
        held,
        read,
        notes: plan.notes,
        failed: failed || !read,
        id,
    }
}

/// bring this machine's list into the account, on its own thread. `id` is the account the question was
/// asked for (a clean answer is remembered); `/emotes bring` has none and asks nothing.
pub(crate) fn bring(app: &mut App, id: Option<String>) {
    let Some(c) = crate::talk::client(app) else {
        app.status = Some(tr("input.talk_no_login").into());
        return;
    };
    if app.device.is_empty() {
        app.status = Some(tr("list.bring_none").into());
        return;
    }
    let device = app.device.entries().to_vec();
    let seen = app.device.met_all();
    app.status = Some(tr("list.bringing").into());
    crate::talk::spawn(app, c, move |c| {
        Msg::Brought(Box::new(bring_now(c, &device, &seen, id)))
    });
}

/// the bring finished: what the account holds leaves this machine, and the person is told what happened.
pub(crate) fn brought(app: &mut App, b: Brought) {
    let before = app.device.entries().len();
    let held: HashSet<&String> = b.held.iter().collect();
    let rest: Vec<ListEntry> = app
        .device
        .entries()
        .iter()
        .filter(|e| !(b.read && held.contains(&e.key())))
        .cloned()
        .collect();
    let n = before - rest.len();
    let left = rest.len();
    if n > 0 && !crate::liststore::leave(app, rest) {
        app.status = Some(tr("list.bring_failed").into());
        return;
    }
    if !b.failed {
        if let Some(id) = &b.id {
            mark_asked(id);
        }
    }
    crate::emotesync::inventory_changed(app);
    if b.failed && n == 0 {
        app.status = Some(tr("list.bring_failed").into());
        return;
    }
    let mut lines = vec![trf("list.brought", &[("n", &n.to_string())])];
    for note in &b.notes {
        lines.push(match note {
            Note::AliasDropped { kept, dropped, .. } => trf(
                "list.alias_dropped",
                &[("kept", kept), ("dropped", dropped)],
            ),
            Note::Renamed { wanted, got, .. } => {
                trf("list.renamed", &[("wanted", wanted), ("got", got)])
            }
        });
    }
    if left > 0 {
        lines.push(trf("list.left", &[("n", &left.to_string())]));
    }
    if b.failed {
        lines.push(tr("list.bring_again").into());
    }
    app.status = Some(lines.join(" · "));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hsauth::testkit::{client, Fake};
    use serde_json::json;

    const A: &str = "60a1b2c3d4e5f60718293a4b";
    const B: &str = "5f1a2b3c4d5e6f708192a3b4";

    fn entry(p: Prov, id: &str, n: &str, a: Option<&str>) -> ListEntry {
        ListEntry::make(p, id, n, a, false).unwrap().0
    }

    fn row(name: &str, custom: &str, id: &str) -> Value {
        json!({"slot_number": 1, "name": name, "custom_name": custom, "source": "7tv",
               "url": format!("https://cdn.7tv.app/emote/{id}/1x.webp"), "hash": "h".repeat(64)})
    }

    #[test]
    fn the_accounts_rows_are_entries_with_the_row_name_and_its_alias() {
        let v = json!({"emotes": [row("KEKW", "kek", A), row("Pog", "Pog", B), {"name": "bad"}]});
        let got = account_entries(&v, "https://h.test");
        assert_eq!(got.len(), 2);
        assert_eq!(
            (got[0].n.as_str(), got[0].a.as_deref()),
            ("KEKW", Some("kek"))
        );
        assert_eq!((got[1].n.as_str(), got[1].a.as_deref()), ("Pog", None));
    }

    #[test]
    fn a_plain_entry_is_added_and_an_aliased_one_is_added_as_its_real_name_then_renamed() {
        let device = vec![
            entry(Prov::Stv, A, "KEKW", Some("kek")),
            entry(Prov::Bttv, B, "Pog", None),
        ];
        let none = HashMap::new();
        let (batch, aliased) = split_post(&device, &[], &none);
        assert_eq!(batch.len(), 1);
        assert_eq!(aliased.len(), 1);
        // a real name the account holds under another picture keeps an aliased entry here
        let (_, aliased) = split_post(&device, &["kekw".to_string()], &none);
        assert!(aliased.is_empty());
        // heatsync's own pictures stay on the machine
        let hs = vec![entry(Prov::Hs, &"ab".repeat(32), "mine", None)];
        assert_eq!(split_post(&hs, &[], &none), (vec![], vec![]));
    }

    #[test]
    fn nothing_is_posted_before_the_answer_and_a_yes_posts_the_real_name_then_the_rename() {
        let f = Fake::new(vec![
            Ok((200, json!({"emotes": []}))),
            Ok((200, json!({"slot": 7, "name": "KEKW"}))),
            Ok((200, json!({"name": "kek"}))),
            Ok((200, json!({"emotes": [row("KEKW", "kek", A)]}))),
        ]);
        let c = client(&f);
        let device = vec![entry(Prov::Stv, A, "KEKW", Some("kek"))];
        let b = bring_now(&c, &device, &HashMap::new(), Some("u1".into()));
        assert!(!b.failed && b.read);
        assert_eq!(b.held, vec![format!("7tv:{A}")]);
        let seen = f.seen.lock().unwrap();
        let sent: Vec<(&str, &str)> = seen.iter().map(|s| (s.0.as_str(), s.1.as_str())).collect();
        assert_eq!(sent[0].0, "GET");
        assert_eq!(sent[1].0, "POST");
        // the add files the picture under its own name: the alias never rides an add
        let add = seen[1].3.as_ref().unwrap();
        assert_eq!(add["emoteName"], "KEKW");
        assert_eq!(add["customName"], "KEKW");
        assert!(sent[2].1.ends_with("/emotes/7/rename"), "{sent:?}");
        assert_eq!(seen[2].3.as_ref().unwrap()["newName"], "kek");
    }

    #[test]
    fn a_failed_add_stops_and_leaves_everything_on_the_machine() {
        let f = Fake::new(vec![
            Ok((200, json!({"emotes": []}))),
            Ok((429, json!({}))),
            Ok((200, json!({"emotes": []}))),
        ]);
        let device = vec![
            entry(Prov::Stv, A, "KEKW", None),
            entry(Prov::Bttv, B, "Pog", None),
        ];
        let b = bring_now(&client(&f), &device, &HashMap::new(), None);
        assert!(b.failed);
        assert!(b.held.is_empty());
        let mut a = crate::special::tests::app();
        crate::liststore::replace(&mut a, device.clone());
        brought(&mut a, b);
        assert_eq!(a.device.entries().len(), 2, "nothing was lost");
        assert_eq!(a.status.as_deref(), Some(tr("list.bring_failed")));
    }

    #[test]
    fn what_the_account_holds_leaves_the_machine_and_the_rest_says_so() {
        let mut a = crate::special::tests::app();
        crate::liststore::replace(
            &mut a,
            vec![
                entry(Prov::Stv, A, "KEKW", None),
                entry(Prov::Bttv, B, "Pog", None),
            ],
        );
        brought(
            &mut a,
            Brought {
                held: vec![format!("7tv:{A}")],
                read: true,
                notes: vec![Note::AliasDropped {
                    key: "k".into(),
                    kept: "kek".into(),
                    dropped: "k".into(),
                }],
                failed: false,
                id: None,
            },
        );
        assert_eq!(a.device.entries().len(), 1);
        let said = a.status.clone().unwrap();
        assert!(
            said.contains("brought 1") && said.contains("kept your account's name kek"),
            "{said}"
        );
        assert!(said.contains("1 stay on this device"), "{said}");
    }

    #[test]
    fn the_question_is_answered_by_y_or_n_in_normal_mode_while_its_line_shows() {
        let key = |c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE);
        let mut a = crate::special::tests::app();
        crate::liststore::replace(&mut a, vec![entry(Prov::Stv, A, "KEKW", None)]);
        ask(&mut a, "u1".into());
        let line = a.status.clone().unwrap();
        assert!(
            line.contains("1 emotes") || line.contains("saved 1"),
            "{line}"
        );
        // another key is no answer, and the question lapses
        assert!(!answer(&mut a, &key('x')));
        assert!(a.device.ask.is_none());
        // n keeps them here and nothing leaves
        ask(&mut a, "u1".into());
        assert!(answer(&mut a, &key('n')));
        assert_eq!(a.status.as_deref(), Some(tr("list.kept")));
        assert_eq!(a.device.entries().len(), 1);
        // a line that moved on is no question any more
        ask(&mut a, "u1".into());
        a.status = Some("something else".into());
        assert!(!answer(&mut a, &key('y')));
    }
}
