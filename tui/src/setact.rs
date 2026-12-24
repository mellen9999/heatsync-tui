//! `/sets`: your saved emote sets over the chat, and `*` on one flips its star. account permission; a
//! login made before the newest approve wording says to log in again and stays logged in (`explain`); an
//! older server that has no such route says nothing. the list opens when its answer lands, so a slow
//! answer never leaves a half-open screen.

use crossterm::event::KeyEvent;
use heatsync_core::emotesets as es;
use heatsync_core::i18n::{tr, trf};
use serde_json::Value;

use crate::app::{App, InputMode};
use crate::hsauth::Client;
use crate::setlist::{Action, SetList};
use crate::social::{fail, Msg};
use crate::talk;

impl Client {
    /// one set call: the answer on a 200, or the words for why not. a 404 on a read or a star is an older server
    /// (the star route's own "not yours" is a 404 too, and says the same nothing: the list was just read from the
    /// same account); on a delete it is a set that is not there, which is what was asked for; on a save it is words.
    fn set_call(&self, method: &str, path: &str, body: Option<Value>) -> Result<Value, String> {
        match self.call(method, path, body)? {
            (200, v) => Ok(v),
            // a delete that finds nothing has the end it was asked for: the set is not there
            (404, _) if method == "DELETE" => Ok(serde_json::json!({ "success": true })),
            // a save is never silent: a server with no such route says so in words
            (404, _) if method == "POST" => Err(fail(self.base(), 404, &Value::Null, false)),
            (404, _) => Err(String::new()),
            (st, v) => Err(fail(self.base(), st, &v, false)),
        }
    }
}

/// `/sets`: ask for the list; it opens when it lands.
pub(crate) fn open(app: &mut App) {
    let Some(c) = talk::client(app) else {
        // no login: the sets kept on this machine (a live run only; the demo keeps nothing)
        if talk::live(app) {
            return crate::devhistory::open(app);
        }
        app.status = Some(tr("input.talk_no_login").into());
        return;
    };
    talk::spawn(app, c, |c| match c.set_call("GET", es::LIST_PATH, None) {
        Ok(v) => Msg::Sets(es::parse(&v)),
        Err(e) => Msg::Say(e),
    });
}

/// the list arrived: show it.
pub(crate) fn show(app: &mut App, sets: Vec<es::Set>) {
    app.status = None;
    app.special.sets = Some(SetList::new(sets));
    app.mode = InputMode::Sets;
}

pub(crate) fn key(app: &mut App, k: KeyEvent) {
    let half = (app.view_h.get() as usize / 2).max(1);
    let Some(l) = &mut app.special.sets else {
        app.mode = InputMode::Normal;
        return;
    };
    match l.key(k, half) {
        Action::None => {}
        Action::Close => {
            app.special.sets = None;
            app.mode = InputMode::Normal;
        }
        Action::AskDelete(id) => {
            let name = l.name_of(id).unwrap_or_default().to_string();
            app.status = Some(trf("sets.ask_delete", &[("name", &name)]));
        }
        Action::Delete(id) => {
            let name = l.name_of(id).unwrap_or_default().to_string();
            let Some(c) = talk::client(app) else {
                if talk::live(app) {
                    let said = crate::devhistory::forget(app, &name);
                    let rows = crate::devhistory::sets(app);
                    if rows.is_empty() {
                        app.special.sets = None;
                        app.mode = InputMode::Normal;
                    } else {
                        app.special.sets = Some(SetList::new(rows));
                    }
                    app.status = Some(said);
                    return;
                }
                app.status = Some(tr("input.talk_no_login").into());
                return;
            };
            app.status = None;
            talk::spawn(app, c, move |c| {
                match c.set_call("DELETE", &es::delete_path(id), None) {
                    Ok(_) => Msg::SetGone(id),
                    Err(e) => Msg::Say(e),
                }
            });
        }
        Action::Star(id) => {
            let Some(c) = talk::client(app) else {
                if talk::live(app) {
                    app.status = Some(tr("hist.set_star").into());
                    return;
                }
                app.status = Some(tr("input.talk_no_login").into());
                return;
            };
            talk::spawn(app, c, move |c| {
                match c.set_call("PUT", &es::star_path(id), None) {
                    Ok(v) => match es::starred(&v) {
                        Some(starred) => Msg::Starred { id, starred },
                        None => Msg::Say(tr("hsauth.err_odd_answer").into()),
                    },
                    Err(e) => Msg::Say(e),
                }
            });
        }
    }
}

/// `/sets save <name>`: keep your current emotes as a set; the answer says how many, or that the name was
/// already saved.
pub(crate) fn save(app: &mut App, name: String) {
    let Some(c) = talk::client(app) else {
        if talk::live(app) {
            app.status = Some(crate::devhistory::save(app, &name));
            return;
        }
        app.status = Some(tr("input.talk_no_login").into());
        return;
    };
    talk::spawn(app, c, move |c| {
        match c.set_call("POST", es::SAVE_PATH, Some(es::save_body(&name))) {
            Ok(v) => match es::saved(&v) {
                Some((emotes, existed)) => Msg::SetSaved {
                    name,
                    emotes,
                    existed,
                },
                None => Msg::Say(tr("hsauth.err_odd_answer").into()),
            },
            Err(e) => Msg::Say(e),
        }
    });
}

/// a set was saved (or was already).
pub(crate) fn saved(app: &mut App, name: &str, emotes: u64, existed: bool) {
    app.status = Some(if existed {
        trf("sets.saved_again", &[("name", name)])
    } else {
        trf("sets.saved", &[("name", name), ("n", &emotes.to_string())])
    });
}

/// the server deleted a set: its row goes from the open list.
pub(crate) fn gone(app: &mut App, id: u64) {
    let Some(l) = &mut app.special.sets else {
        return;
    };
    let name = l.name_of(id).unwrap_or_default().to_string();
    l.remove(id);
    app.status = Some(trf("sets.deleted", &[("name", &name)]));
}

/// the server said what the star is now.
pub(crate) fn starred(app: &mut App, id: u64, on: bool) {
    let Some(l) = &mut app.special.sets else {
        return;
    };
    let name = l.name_of(id).unwrap_or_default().to_string();
    l.flip(id, on);
    app.status = Some(trf(
        if on { "sets.starred" } else { "sets.unstarred" },
        &[("name", &name)],
    ));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feedact::tests::{on_a_post, said, seen};
    use crate::hsauth::testkit::Fake;
    use crossterm::event::{KeyCode, KeyModifiers};
    use serde_json::json;

    fn ok(v: Value) -> Result<(u16, Value), String> {
        Ok((200, v))
    }

    fn press(a: &mut App, c: char) {
        key(a, KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
    }

    fn list() -> Result<(u16, Value), String> {
        ok(json!({"sets": [
            {"id": 7, "name": "keepers", "starred": true, "emote_count": 12},
            {"id": 3, "name": "old", "starred": false, "emote_count": 2}]}))
    }

    #[test]
    fn the_list_opens_when_it_lands_and_star_flips_the_set_under_the_cursor() {
        let f = Fake::new(vec![
            list(),
            ok(json!({"success": true, "starred": false})),
            ok(json!({"success": true, "starred": true})),
        ]);
        let mut a = on_a_post(&f, false);
        open(&mut a);
        assert_ne!(a.mode, InputMode::Sets, "not before the answer");
        said(&mut a);
        assert_eq!(a.mode, InputMode::Sets);
        // unstar the first: it goes after the starred ones (none left), the cursor goes with it
        press(&mut a, '*');
        assert_eq!(said(&mut a), "unstarred keepers");
        // star "old" (second now? the order is [keepers(unstarred), old]): move down and star it
        press(&mut a, 'j');
        press(&mut a, '*');
        assert_eq!(said(&mut a), "starred old");
        let s = seen(&f);
        assert_eq!(
            (s[0].0.as_str(), s[0].1.as_str()),
            ("GET", "/api/cli/emotes/sets")
        );
        assert_eq!(
            (s[1].0.as_str(), s[1].1.as_str()),
            ("PUT", "/api/cli/emotes/sets/7/star")
        );
        assert_eq!(
            (s[2].0.as_str(), s[2].1.as_str()),
            ("PUT", "/api/cli/emotes/sets/3/star")
        );
        press(&mut a, 'q');
        assert_eq!(a.mode, InputMode::Normal);
        assert!(a.special.sets.is_none());
    }

    #[test]
    fn an_old_login_is_told_a_scope_is_named_an_older_server_is_silent_and_no_login_says_so() {
        let f = Fake::new(vec![
            Ok((
                403,
                json!({"error": "log in again", "error_code": "consent_outdated"}),
            )),
            Ok((
                403,
                json!({"error": "no", "error_code": "scope_missing", "scope": "account"}),
            )),
            Ok((404, json!({"error": "NOT_FOUND"}))),
        ]);
        let mut a = on_a_post(&f, false);
        open(&mut a);
        assert_eq!(said(&mut a), "log in again");
        assert!(a.hs.is_some(), "never a log out");
        assert_ne!(a.mode, InputMode::Sets);
        open(&mut a);
        assert_eq!(said(&mut a), tr("input.social_no_read_scope"));
        a.status = None;
        open(&mut a);
        assert_eq!(said(&mut a), "", "an older server: silent");
        assert_ne!(a.mode, InputMode::Sets);
        a.hs = None;
        open(&mut a);
        assert_eq!(
            a.status.as_deref(),
            Some(tr("hist.sets_none")),
            "no login: the sets kept on this machine, never a login"
        );
    }

    #[test]
    fn d_asks_and_a_second_d_deletes_the_set_and_the_row_goes() {
        let f = Fake::new(vec![list(), ok(json!({"success": true}))]);
        let mut a = on_a_post(&f, false);
        open(&mut a);
        said(&mut a);
        press(&mut a, 'd');
        assert_eq!(
            a.status.as_deref(),
            Some(trf("sets.ask_delete", &[("name", "keepers")]).as_str())
        );
        assert_eq!(seen(&f).len(), 1, "the first d only asks");
        press(&mut a, 'd');
        assert_eq!(said(&mut a), trf("sets.deleted", &[("name", "keepers")]));
        let s = seen(&f);
        assert_eq!(
            (s[1].0.as_str(), s[1].1.as_str()),
            ("DELETE", "/api/cli/emotes/sets/7")
        );
        assert_eq!(
            a.mode,
            InputMode::Sets,
            "the list stays open on what is left"
        );
        let rows = a.special.sets.as_ref().unwrap().lines(40, 10);
        assert_eq!(rows.len(), 2, "the header and the one set left");
    }

    #[test]
    fn a_key_between_the_two_ds_keeps_the_set() {
        let f = Fake::new(vec![list()]);
        let mut a = on_a_post(&f, false);
        open(&mut a);
        said(&mut a);
        press(&mut a, 'd');
        press(&mut a, 'j');
        press(&mut a, 'd');
        assert_eq!(seen(&f).len(), 1, "nothing was sent");
        assert_eq!(
            a.status.as_deref(),
            Some(trf("sets.ask_delete", &[("name", "old")]).as_str()),
            "the second d asked about the set now under the cursor"
        );
    }

    #[test]
    fn a_set_the_server_does_not_have_is_gone_all_the_same_and_a_refusal_is_in_words() {
        let f = Fake::new(vec![
            list(),
            Ok((404, json!({"error": "Set not found"}))),
            Ok((
                403,
                json!({"error": "no", "error_code": "scope_missing", "scope": "account"}),
            )),
        ]);
        let mut a = on_a_post(&f, false);
        open(&mut a);
        said(&mut a);
        press(&mut a, 'd');
        press(&mut a, 'd');
        assert_eq!(said(&mut a), trf("sets.deleted", &[("name", "keepers")]));
        press(&mut a, 'd');
        press(&mut a, 'd');
        assert_eq!(said(&mut a), tr("input.social_no_read_scope"));
        assert_eq!(
            a.special.sets.as_ref().unwrap().lines(40, 10).len(),
            2,
            "a refusal keeps the set"
        );
    }

    #[test]
    fn save_keeps_your_emotes_under_the_name_and_says_how_many_or_that_it_was_there() {
        let f = Fake::new(vec![
            ok(json!({"success": true, "id": 9, "emoteCount": 12})),
            ok(json!({"success": true, "id": 9, "alreadyExists": true})),
            Ok((404, json!({"error": "NOT_FOUND"}))),
            Ok((
                403,
                json!({"error": "no", "error_code": "scope_missing", "scope": "account"}),
            )),
        ]);
        let mut a = on_a_post(&f, false);
        save(&mut a, "my pogs".into());
        assert_eq!(
            said(&mut a),
            trf("sets.saved", &[("name", "my pogs"), ("n", "12")])
        );
        save(&mut a, "my pogs".into());
        assert_eq!(
            said(&mut a),
            trf("sets.saved_again", &[("name", "my pogs")])
        );
        save(&mut a, "x".into());
        assert!(!said(&mut a).is_empty(), "an older server is never silent");
        save(&mut a, "x".into());
        assert_eq!(said(&mut a), tr("input.social_no_read_scope"));
        let s = seen(&f);
        assert_eq!(
            (s[0].0.as_str(), s[0].1.as_str(), s[0].2.clone()),
            (
                "POST",
                "/api/cli/emotes/sets",
                Some(json!({"name": "my pogs", "sourceType": "snapshot"}))
            )
        );
        a.hs = None;
        save(&mut a, "x".into());
        assert_eq!(
            a.status.as_deref(),
            Some(tr("hist.set_bad")),
            "no login: kept on this machine, and an empty list is no set"
        );
    }

    #[test]
    fn a_save_at_the_cap_shows_the_servers_words() {
        let words = "you have 200 saved sets — delete one to save another";
        let f = Fake::new(vec![Ok((
            409,
            json!({"error": words, "error_code": "saved_sets_full"}),
        ))]);
        let mut a = on_a_post(&f, false);
        save(&mut a, "one more".into());
        assert_eq!(said(&mut a), words);
    }

    #[test]
    fn an_empty_list_opens_and_says_so() {
        let f = Fake::new(vec![ok(json!({"sets": []}))]);
        let mut a = on_a_post(&f, false);
        open(&mut a);
        said(&mut a);
        assert_eq!(a.mode, InputMode::Sets);
        press(&mut a, '*');
        assert_eq!(seen(&f).len(), 1, "nothing to star, nothing sent");
    }
}
