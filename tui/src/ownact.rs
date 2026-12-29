//! what is yours to change from the message cursor: `E` on your own feed post puts it in the box as
//! `/edit <post> <words>` and says how long the ten minutes have left; `d` on your own post or your own
//! dm line asks, and a second `d` takes it back (a dm line for everyone in its thread). any other key
//! keeps it. the routes are the site's own; the server checks
//! the post is yours and its time, and a refusal is said in plain words.

use heatsync_core::devsync as d;
use heatsync_core::feedact::{self as fa, CanEdit};
use heatsync_core::i18n::{tr, trf};
use heatsync_core::posttickets::Ticket;
use heatsync_core::{Message, TabKind, TagKind};
use serde_json::Value;

use crate::anon::Anon;
use crate::app::App;
use crate::hsauth::Client;
use crate::social::{fail, Msg};
use crate::talk;

impl Client {
    /// one call on your own post: a 200 answer, or the words for why not.
    fn own(
        &self,
        method: &str,
        path: &str,
        body: Option<Value>,
        chat: bool,
    ) -> Result<Value, String> {
        match self.call(method, path, body)? {
            (200, v) => Ok(v),
            (st, v) => Err(match fa::own_refusal(st, &v) {
                Some(key) => tr(key).into(),
                None => fail(self.base(), st, &v, chat),
            }),
        }
    }
}

/// the key this machine holds for a post made with no login, if it holds one.
fn ticket_of(app: &App, id: &str) -> Option<Ticket> {
    app.special.post_tickets.get(id).cloned()
}

/// a post's own ways of reaching the site: the owner routes take a key and no login. None = the words
/// are on the status line.
fn owner_door(app: &mut App) -> Option<Anon> {
    match Anon::new(app.special.public.clone()) {
        Ok(a) => Some(a),
        Err(e) => {
            app.status = Some(e);
            None
        }
    }
}

/// what a post of this machine's answered, as the message the tab learns from: `ok` when it went, and a
/// post the site says is gone drops its key.
fn owner_answer(id: String, r: Result<(), (u16, String)>, ok: Msg) -> Msg {
    match r {
        Ok(()) => ok,
        Err((404 | 410, say)) => Msg::PostGone { id, say },
        Err((_, say)) => Msg::Say(say),
    }
}

/// the feed post under the cursor and its words, when it can be yours: a post this socket's login wrote,
/// a post whose key this machine holds, or one whose author this run does not know yet (the server says).
/// anything else says why.
fn own_post(app: &mut App) -> Option<(String, String)> {
    let on_feed = app
        .channels
        .get(app.focus)
        .is_some_and(|c| c.kind == TabKind::Feed);
    let me = app.special.my_id.clone();
    let line = crate::input::cursor_line(app)
        .filter(|m| m.note.is_none() && m.gone.is_none())
        .and_then(|m| Some((m.id.clone()?, m.text.clone(), m.extra.author.clone())))
        .filter(|(id, ..)| on_feed && fa::post_id(id));
    let Some((id, text, author)) = line else {
        app.status = Some(tr("feedact.only_feed").into());
        return None;
    };
    if ticket_of(app, &id).is_some() {
        return Some((id, text));
    }
    if me.is_some_and(|me| me != author) {
        app.status = Some(tr("feedact.not_yours").into());
        return None;
    }
    Some((id, text))
}

/// is the line under the cursor your own post, as far as this run knows (the menu's edit and delete rows).
pub(crate) fn is_mine(app: &App, m: &Message) -> bool {
    m.gone.is_none()
        && (m
            .id
            .as_deref()
            .is_some_and(|id| ticket_of(app, id).is_some())
            || (!m.extra.author.is_empty()
                && app.special.my_id.as_deref() == Some(m.extra.author.as_str())))
}

/// `E`: ask how long the post has left; the answer puts it in the box (see [`edit_open`]).
pub(crate) fn edit_key(app: &mut App) {
    let Some((id, text)) = own_post(app) else {
        return;
    };
    // a post made with no login: its ten minutes count from the second it was made, here
    if let Some(t) = ticket_of(app, &id) {
        match t.left(crate::clock::now_secs()) {
            Some(left) => edit_open(app, &id, &text, left),
            None => app.status = Some(tr("feedact.edit_late").into()),
        }
        return;
    }
    let Some(c) = talk::client(app) else {
        app.status = Some(tr("input.talk_no_login").into());
        return;
    };
    talk::spawn(app, c, move |c| {
        match c.own("GET", &fa::can_edit_path(&id), None, true) {
            Ok(v) => match fa::can_edit(&v) {
                CanEdit::Left(left) => Msg::EditOpen { id, text, left },
                CanEdit::NotYours => Msg::Say(tr("feedact.not_yours").into()),
                CanEdit::Over => Msg::Say(tr("feedact.edit_late").into()),
            },
            Err(e) => Msg::Say(e),
        }
    });
}

/// the post may still be edited: its words go in the box behind `/edit <post>`, the time left in the status.
pub(crate) fn edit_open(app: &mut App, id: &str, text: &str, left: u64) {
    let words: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    crate::input::prefill(app, &format!("/edit {id} {}", words.trim()));
    app.status = Some(trf("feedact.edit_left", &[("left", &fa::left(left))]));
}

/// `/edit <post> <words>`: the post says this now. true = it went (the box may clear).
pub(crate) fn edit(app: &mut App, id: String, text: String) -> bool {
    if text.chars().count() > fa::POST_MAX {
        app.status = Some(trf(
            "feedact.edit_long",
            &[("max", &fa::POST_MAX.to_string())],
        ));
        return false;
    }
    if let Some(t) = ticket_of(app, &id) {
        let Some(door) = owner_door(app) else {
            return false;
        };
        let tx = app.special.social_tx.clone();
        std::thread::spawn(move || {
            let r = door.edit_post(&t.id, &t.secret, &text);
            let _ = tx.send(owner_answer(t.id, r, Msg::Say(tr("feedact.edited").into())));
        });
        return true;
    }
    let Some(c) = talk::client(app) else {
        app.status = Some(tr("input.talk_no_login").into());
        return false;
    };
    talk::spawn(app, c, move |c| {
        Msg::Say(
            match c.own(
                "PATCH",
                &fa::own_path(&id),
                Some(fa::edit_body(&text)),
                true,
            ) {
                Ok(_) => tr("feedact.edited").into(),
                Err(e) => e,
            },
        )
    });
    true
}

/// where one of your dm lines lives: its group's thread, or the person your thread of two is with.
#[derive(Clone, Debug, PartialEq)]
enum Place {
    Thread(String),
    Person(String),
}

/// the dm id of a whispers row that is yours, and where it lives; `None` when it is not your dm line.
fn own_dm(app: &App, m: &Message) -> Option<(String, Option<Place>)> {
    let msg = m.id.as_deref().and_then(d::dm_message_id)?.to_string();
    if m.note.is_some() || m.gone.is_some() || m.user != tr("social.you") {
        return None;
    }
    if m.tags.iter().any(|t| t.kind == TagKind::Group) {
        let t = &m.extra.dm_thread;
        return Some((msg, d::plain_id(t).then(|| Place::Thread(t.clone()))));
    }
    let person = crate::talk::partner(m)
        .filter(|(dm, _)| *dm)
        .and_then(|(_, who)| heatsync_core::social::resolve(&app.special.contacts, true, &who))
        .map(|c| Place::Person(c.id.clone()));
    Some((msg, person))
}

/// is the line your own dm line (the menu's delete row).
pub(crate) fn is_my_dm(app: &App, m: &Message) -> bool {
    own_dm(app, m).is_some_and(|(_, p)| p.is_some())
}

/// `d` in the whispers tab: on a dm line, the first press asks and a second deletes it for both sides
/// (a group's, for everyone in it). true = the key was ours (a dm line, yours or not).
fn dm_delete_key(app: &mut App) -> bool {
    let Some(m) = crate::input::cursor_line(app).cloned() else {
        return false;
    };
    let Some(row) = m.id.clone().filter(|i| d::dm_message_id(i).is_some()) else {
        return false;
    };
    let Some((msg, place)) = own_dm(app, &m) else {
        app.status = Some(tr("feedact.dm_not_yours").into());
        return true;
    };
    let Some(place) = place else {
        app.status = Some(tr("feedact.dm_no_thread").into());
        return true;
    };
    if app.special.delete_ask.as_deref() != Some(row.as_str()) {
        app.special.delete_ask = Some(row);
        app.ask(tr("feedact.delete_ask").into(), |a| {
            a.special.delete_ask.is_some()
        });
        return true;
    }
    app.special.delete_ask = None;
    let Some(c) = talk::client(app) else {
        app.status = Some(tr("input.talk_no_login").into());
        return true;
    };
    let known = match &place {
        Place::Thread(t) => Some(t.clone()),
        Place::Person(p) => crate::devsync::thread_of(app, p),
    };
    talk::spawn(app, c, move |c| {
        // a thread of two this run has not seen a frame from: the thread list names it
        let (thread, learned) = match known {
            Some(t) => (t, None),
            None => {
                let Place::Person(p) = place else {
                    unreachable!("a group's line names its thread")
                };
                let list = match c.call("GET", d::THREADS_PATH, None) {
                    Ok((200, v)) => v,
                    Ok((st, v)) => return Msg::Say(fail(c.base(), st, &v, false)),
                    Err(e) => return Msg::Say(e),
                };
                match d::thread_with(&list, &p).filter(|t| d::plain_id(t)) {
                    Some(t) => (t.clone(), Some(p)),
                    None => return Msg::Say(tr("feedact.dm_no_thread").into()),
                }
            }
        };
        let path = d::thread_message_path(&thread, &msg);
        let say = match c.call("DELETE", &path, None) {
            Ok((200, _)) => tr("feedact.dm_deleted").into(),
            Ok((st, v)) => match d::dm_refusal(st, &v) {
                Some(key) => tr(key).into(),
                None => fail(c.base(), st, &v, false),
            },
            Err(e) => e,
        };
        match learned {
            Some(person) => Msg::Thread {
                person,
                thread,
                say,
            },
            None => Msg::Say(say),
        }
    });
    true
}

/// `d` on a feed post or a dm line: the first press asks, a second on the same one deletes it. true = the
/// key was ours (the feed, or a dm line in the whispers tab).
pub(crate) fn delete_key(app: &mut App) -> bool {
    match app.channels.get(app.focus).map(|c| c.kind) {
        Some(TabKind::Feed) => {}
        Some(TabKind::Whispers) => return dm_delete_key(app),
        _ => return false,
    }
    let Some((id, _)) = own_post(app) else {
        return true;
    };
    if app.special.delete_ask.as_deref() != Some(id.as_str()) {
        app.special.delete_ask = Some(id);
        app.ask(tr("feedact.delete_ask").into(), |a| {
            a.special.delete_ask.is_some()
        });
        return true;
    }
    app.special.delete_ask = None;
    if let Some(t) = ticket_of(app, &id) {
        let Some(door) = owner_door(app) else {
            return true;
        };
        let tx = app.special.social_tx.clone();
        std::thread::spawn(move || {
            let r = door.delete_post(&t.id, &t.secret);
            let ok = Msg::PostGone {
                id: t.id.clone(),
                say: tr("feedact.deleted").into(),
            };
            let _ = tx.send(owner_answer(t.id, r, ok));
        });
        return true;
    }
    let Some(c) = talk::client(app) else {
        app.status = Some(tr("input.talk_no_login").into());
        return true;
    };
    talk::spawn(app, c, move |c| {
        Msg::Say(match c.own("DELETE", &fa::own_path(&id), None, false) {
            Ok(_) => tr("feedact.deleted").into(),
            Err(e) => e,
        })
    });
    true
}

/// a delete was asked for and the next key is not its answer: it is off, and the line says so.
pub(crate) fn withdraw(app: &mut App) {
    if app.special.delete_ask.take().is_some() {
        app.status = Some(tr("feedact.delete_not").into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feedact::tests::{on_a_post, press, said, seen};
    use crate::hsauth::testkit::Fake;
    use serde_json::json;
    use std::sync::Arc;

    /// the cursor on a feed post that this run's login wrote.
    fn on_mine(f: &Arc<Fake>) -> App {
        let mut a = on_a_post(f, true);
        a.special.my_id = Some("u_me".into());
        a.channels[0].messages[0].extra.author = "u_me".into();
        a
    }

    #[test]
    fn capital_e_asks_the_time_left_and_puts_the_post_in_the_box() {
        let f = Fake::new(vec![Ok((
            200,
            json!({"can_edit": true, "time_remaining_ms": 412_000, "time_remaining_seconds": 412, "edit_count": 0}),
        ))]);
        let mut a = on_mine(&f);
        press(&mut a, 'E');
        assert_eq!(said(&mut a), trf("feedact.edit_left", &[("left", "6:52")]));
        assert_eq!(a.line.text(), "/edit k3x9 a post");
        assert_eq!(
            seen(&f)[0],
            ("GET".into(), "/api/cli/messages/k3x9/can-edit".into(), None)
        );
    }

    #[test]
    fn an_edit_past_its_ten_minutes_says_so_and_fills_nothing() {
        let f = Fake::new(vec![Ok((
            200,
            json!({"can_edit": false, "reason": "window_expired", "window_ms": 600_000}),
        ))]);
        let mut a = on_mine(&f);
        press(&mut a, 'E');
        assert_eq!(said(&mut a), tr("feedact.edit_late"));
        assert_eq!(a.line.text(), "");
    }

    #[test]
    fn slash_edit_sends_the_new_words_and_a_late_one_is_said_plainly() {
        let f = Fake::new(vec![
            Ok((200, json!({"success": true}))),
            Ok((
                403,
                json!({"error": "edit window expired", "window_ms": 600_000}),
            )),
        ]);
        let mut a = on_mine(&f);
        assert!(edit(&mut a, "k3x9".into(), "fixed it".into()));
        assert_eq!(said(&mut a), tr("feedact.edited"));
        assert!(edit(&mut a, "k3x9".into(), "again".into()));
        assert_eq!(said(&mut a), tr("feedact.edit_late"));
        let s = seen(&f);
        assert_eq!(
            s[0],
            (
                "PATCH".into(),
                "/api/cli/messages/k3x9".into(),
                Some(json!({"content": "fixed it"}))
            )
        );
        // too long never leaves the machine
        assert!(!edit(&mut a, "k3x9".into(), "x".repeat(fa::POST_MAX + 1)));
        assert_eq!(seen(&f).len(), 2);
    }

    #[test]
    fn d_asks_first_a_second_d_deletes_and_any_other_key_keeps_it() {
        let f = Fake::new(vec![Ok((
            200,
            json!({"success": true, "message_id": "k3x9"}),
        ))]);
        let mut a = on_mine(&f);
        press(&mut a, 'd');
        assert_eq!(a.status.as_deref(), Some(tr("feedact.delete_ask")));
        press(&mut a, 'j');
        assert_eq!(a.status.as_deref(), Some(tr("feedact.delete_not")));
        assert!(seen(&f).is_empty(), "nothing is sent on the ask");
        press(&mut a, 'd');
        press(&mut a, 'd');
        assert_eq!(said(&mut a), tr("feedact.deleted"));
        assert_eq!(
            seen(&f),
            [("DELETE".into(), "/api/cli/messages/k3x9".into(), None)]
        );
    }

    #[test]
    fn someone_elses_post_is_not_yours_and_nothing_is_sent() {
        let f = Fake::new(vec![]);
        let mut a = on_mine(&f);
        a.channels[0].messages[0].extra.author = "u_amy".into();
        press(&mut a, 'E');
        assert_eq!(a.status.as_deref(), Some(tr("feedact.not_yours")));
        press(&mut a, 'd');
        assert_eq!(a.status.as_deref(), Some(tr("feedact.not_yours")));
        assert!(a.special.delete_ask.is_none());
        assert!(seen(&f).is_empty());
    }

    #[test]
    fn the_line_menu_ends_with_edit_and_delete_on_your_own_post_only() {
        let f = Fake::new(vec![]);
        let mut a = on_mine(&f);
        crate::input::handle_key(
            &mut a,
            crossterm::event::KeyEvent::new(
                crossterm::event::KeyCode::Enter,
                crossterm::event::KeyModifiers::NONE,
            ),
        );
        let rows = a.tab_pick.as_ref().expect("the menu").menu_ids();
        assert_eq!(rows[rows.len() - 2..], ["edit", "delete"]);
        a.tab_pick = None;
        a.channels[0].messages[0].extra.author = "u_amy".into();
        crate::input::handle_key(
            &mut a,
            crossterm::event::KeyEvent::new(
                crossterm::event::KeyCode::Enter,
                crossterm::event::KeyModifiers::NONE,
            ),
        );
        let rows = a.tab_pick.as_ref().expect("the menu").menu_ids();
        assert!(!rows.contains(&"edit") && !rows.contains(&"delete"));
    }

    fn key(n: u8) -> String {
        format!("{:A<43}", n)
    }

    /// the cursor on a post this machine made with no login (its key is on the list, made `ago` seconds back).
    fn on_a_device_post(f: &Arc<Fake>, ago: u64) -> App {
        let mut a = on_a_post(f, true);
        a.hs = None;
        a.special.public = f.clone();
        let at = crate::clock::now_secs().saturating_sub(ago);
        assert!(a.special.post_tickets.keep("k3x9", &key(1), at));
        a
    }

    fn headers(f: &Arc<Fake>) -> Vec<Vec<(String, String)>> {
        f.headers.lock().unwrap().clone()
    }

    #[test]
    fn a_post_made_with_no_login_keeps_its_key_and_says_only_this_machine_has_it() {
        let f = Fake::new(vec![Ok((
            200,
            json!({"success": true, "message": {"base36_id": "zz9"}, "owner_ticket": key(7)}),
        ))]);
        let mut a = on_a_post(&f, true);
        a.hs = None;
        a.special.public = f.clone();
        assert!(talk::post(&mut a, "gm", None));
        assert_eq!(said(&mut a), tr("feedact.device_key"));
        assert_eq!(a.special.post_tickets.get("zz9").unwrap().secret, key(7));
        // a post that came back with no key (an account's) keeps nothing
        let f = Fake::new(vec![Ok((200, json!({"success": true})))]);
        let mut a = on_a_post(&f, true);
        a.hs = None;
        a.special.public = f.clone();
        assert!(talk::post(&mut a, "gm", None));
        said(&mut a);
        assert!(a.special.post_tickets.is_empty());
    }

    #[test]
    fn capital_e_on_a_post_of_this_machine_fills_the_box_and_asks_nothing() {
        let f = Fake::new(vec![]);
        let mut a = on_a_device_post(&f, 60);
        press(&mut a, 'E');
        let said = a.status.clone().unwrap_or_default();
        assert!(said.contains("8:5") || said.contains("9:0"), "{said}");
        assert_eq!(a.line.text(), "/edit k3x9 a post");
        assert!(seen(&f).is_empty());
        // ten minutes on, the site would refuse: it is said here and nothing fills
        let mut a = on_a_device_post(&f, 700);
        press(&mut a, 'E');
        assert_eq!(a.status.as_deref(), Some(tr("feedact.edit_late")));
        assert_eq!(a.line.text(), "");
    }

    #[test]
    fn slash_edit_of_this_machines_post_sends_the_key_and_no_login() {
        let f = Fake::new(vec![
            Ok((200, json!({"success": true}))),
            Ok((
                403,
                json!({"error": "that post is not yours to edit from this device"}),
            )),
        ]);
        let mut a = on_a_device_post(&f, 60);
        assert!(edit(&mut a, "k3x9".into(), "fixed".into()));
        assert_eq!(said(&mut a), tr("feedact.edited"));
        assert!(edit(&mut a, "k3x9".into(), "again".into()));
        assert_eq!(said(&mut a), tr("feedact.device_key"));
        let s = f.seen.lock().unwrap();
        assert_eq!(
            (s[0].0.as_str(), s[0].1.as_str(), &s[0].2, &s[0].3),
            (
                "PATCH",
                "https://heatsync.org/api/anon-posts/k3x9",
                &None,
                &Some(json!({"content": "fixed"}))
            )
        );
        drop(s);
        let h = headers(&f);
        assert_eq!(h[0], [("X-Owner-Ticket".to_string(), key(1))]);
        assert!(
            a.special.post_tickets.get("k3x9").is_some(),
            "a refusal keeps the key"
        );
    }

    #[test]
    fn d_twice_deletes_this_machines_post_and_the_key_goes_with_it() {
        let f = Fake::new(vec![Ok((200, json!({"success": true})))]);
        let mut a = on_a_device_post(&f, 60);
        press(&mut a, 'd');
        assert_eq!(a.status.as_deref(), Some(tr("feedact.delete_ask")));
        assert!(seen(&f).is_empty());
        press(&mut a, 'd');
        assert_eq!(said(&mut a), tr("feedact.deleted"));
        assert_eq!(
            f.seen.lock().unwrap()[0].1,
            "https://heatsync.org/api/anon-posts/k3x9"
        );
        assert_eq!(headers(&f)[0][0].1, key(1));
        assert!(a.special.post_tickets.is_empty());
    }

    #[test]
    fn a_post_the_site_says_is_gone_drops_its_key() {
        let f = Fake::new(vec![Ok((410, json!({"error": "message already deleted"})))]);
        let mut a = on_a_device_post(&f, 60);
        press(&mut a, 'd');
        press(&mut a, 'd');
        assert_eq!(said(&mut a), tr("feedact.post_gone"));
        assert!(a.special.post_tickets.is_empty());
    }

    #[test]
    fn a_post_with_no_key_here_is_not_yours_signed_out_and_nothing_is_sent() {
        let f = Fake::new(vec![]);
        let mut a = on_a_device_post(&f, 60);
        a.special.post_tickets.drop_id("k3x9");
        a.special.post_tickets.keep("other1", &key(2), 1);
        press(&mut a, 'd');
        press(&mut a, 'd');
        press(&mut a, 'E');
        assert!(seen(&f).is_empty());
        assert!(!is_mine(&a, &a.channels[0].messages[0].clone()));
    }

    #[test]
    fn the_line_menu_offers_edit_and_delete_on_this_machines_post_signed_out() {
        let f = Fake::new(vec![]);
        let mut a = on_a_device_post(&f, 60);
        crate::input::handle_key(
            &mut a,
            crossterm::event::KeyEvent::new(
                crossterm::event::KeyCode::Enter,
                crossterm::event::KeyModifiers::NONE,
            ),
        );
        let rows = a.tab_pick.as_ref().expect("the menu").menu_ids();
        assert_eq!(rows[rows.len() - 2..], ["edit", "delete"]);
    }

    /// the cursor on one of your dm lines in the whispers tab: to bob (`group` = in group thread 9).
    fn on_my_dm(f: &Arc<Fake>, group: bool) -> App {
        let mut a = on_a_post(f, false);
        a.channels[0].kind = TabKind::Whispers;
        let m = &mut a.channels[0].messages[0];
        m.user = tr("social.you").into();
        m.id = Some("d52".into());
        m.tags = if group {
            m.extra.dm_thread = "9".into();
            vec![heatsync_core::Tag::new("[group]", TagKind::Group)]
        } else {
            vec![heatsync_core::Tag::new(
                &trf("social.dm_out", &[("to", "bob")]),
                TagKind::Dm,
            )]
        };
        a.special.contacts.push(heatsync_core::social::Contact {
            name: "bob".into(),
            login: "bob".into(),
            id: "u_bob".into(),
            dm: true,
        });
        a
    }

    #[test]
    fn your_dm_line_asks_then_goes_from_the_thread_the_list_names() {
        let f = Fake::new(vec![
            Ok((
                200,
                json!({"threads": [{"id": 4, "is_group": false, "members": [{"user_id": "u_me"}, {"user_id": "u_bob"}]}]}),
            )),
            Ok((200, json!({"ok": true}))),
        ]);
        let mut a = on_my_dm(&f, false);
        press(&mut a, 'd');
        assert_eq!(a.status.as_deref(), Some(tr("feedact.delete_ask")));
        assert!(seen(&f).is_empty());
        press(&mut a, 'd');
        assert_eq!(said(&mut a), tr("feedact.dm_deleted"));
        let s = seen(&f);
        assert_eq!(
            (s[0].0.as_str(), s[0].1.as_str()),
            ("GET", "/api/cli/dm/threads")
        );
        assert_eq!(
            (s[1].0.as_str(), s[1].1.as_str()),
            ("DELETE", "/api/cli/dm/threads/4/messages/52")
        );
        // the thread is learned: the next one asks no list
        assert_eq!(crate::devsync::thread_of(&a, "u_bob").as_deref(), Some("4"));
    }

    #[test]
    fn a_group_line_goes_by_its_own_thread_and_a_refusal_is_said() {
        let f = Fake::new(vec![Ok((403, json!({"error": "forbidden"})))]);
        let mut a = on_my_dm(&f, true);
        press(&mut a, 'd');
        press(&mut a, 'd');
        assert_eq!(said(&mut a), tr("feedact.dm_not_yours"));
        assert_eq!(
            seen(&f),
            [(
                "DELETE".into(),
                "/api/cli/dm/threads/9/messages/52".into(),
                None
            )]
        );
    }

    #[test]
    fn someone_elses_dm_line_is_not_yours_and_nothing_is_sent() {
        let f = Fake::new(vec![]);
        let mut a = on_my_dm(&f, false);
        a.channels[0].messages[0].user = "bob".into();
        press(&mut a, 'd');
        assert_eq!(a.status.as_deref(), Some(tr("feedact.dm_not_yours")));
        assert!(a.special.delete_ask.is_none());
        assert!(seen(&f).is_empty());
    }
}
