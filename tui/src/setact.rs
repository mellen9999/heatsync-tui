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
    /// one set call: the answer on a 200, or the words for why not. a 404 is an older server (the star route's
    /// own "not yours" is a 404 too, and says the same nothing: the list was just read from the same account).
    fn set_call(&self, method: &str, path: &str) -> Result<Value, String> {
        match self.call(method, path, None)? {
            (200, v) => Ok(v),
            (404, _) => Err(String::new()),
            (st, v) => Err(fail(self.base(), st, &v, false)),
        }
    }
}

/// `/sets`: ask for the list; it opens when it lands.
pub(crate) fn open(app: &mut App) {
    let Some(c) = talk::client(app) else {
        app.status = Some(tr("input.talk_no_login").into());
        return;
    };
    talk::spawn(app, c, |c| match c.set_call("GET", es::LIST_PATH) {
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
        Action::Star(id) => {
            let Some(c) = talk::client(app) else {
                app.status = Some(tr("input.talk_no_login").into());
                return;
            };
            talk::spawn(app, c, move |c| {
                match c.set_call("PUT", &es::star_path(id)) {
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
        assert_eq!(a.status.as_deref(), Some(tr("input.talk_no_login")));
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
