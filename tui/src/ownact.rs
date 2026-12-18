//! what is yours to change from the message cursor: `E` on your own feed post puts it in the box as
//! `/edit <post> <words>` and says how long the ten minutes have left; `d` on your own post asks, and a
//! second `d` takes it back. any other key keeps it. the routes are the site's own; the server checks
//! the post is yours and its time, and a refusal is said in plain words.

use heatsync_core::feedact::{self as fa, CanEdit};
use heatsync_core::i18n::{tr, trf};
use heatsync_core::TabKind;
use serde_json::Value;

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

/// the feed post under the cursor and its words, when it can be yours: a post this socket's login wrote,
/// or one whose author this run does not know yet (the server says). anything else says why.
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
    if me.is_some_and(|me| me != author) {
        app.status = Some(tr("feedact.not_yours").into());
        return None;
    }
    Some((id, text))
}

/// is the line under the cursor your own post, as far as this run knows (the menu's edit and delete rows).
pub(crate) fn is_mine(app: &App, m: &heatsync_core::Message) -> bool {
    !m.extra.author.is_empty()
        && m.gone.is_none()
        && app.special.my_id.as_deref() == Some(m.extra.author.as_str())
}

/// `E`: ask how long the post has left; the answer puts it in the box (see [`edit_open`]).
pub(crate) fn edit_key(app: &mut App) {
    let Some((id, text)) = own_post(app) else {
        return;
    };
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

/// `d` on a feed post: the first press asks, a second on the same post deletes it. true = the key was ours
/// (the tab is the feed).
pub(crate) fn delete_key(app: &mut App) -> bool {
    if app
        .channels
        .get(app.focus)
        .is_none_or(|c| c.kind != TabKind::Feed)
    {
        return false;
    }
    let Some((id, _)) = own_post(app) else {
        return true;
    };
    if app.special.delete_ask.as_deref() != Some(id.as_str()) {
        app.special.delete_ask = Some(id);
        app.status = Some(tr("feedact.delete_ask").into());
        return true;
    }
    app.special.delete_ask = None;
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
}
