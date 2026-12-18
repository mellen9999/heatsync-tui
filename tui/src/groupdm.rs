//! `/group`: start a group dm and say its first line, or say a line in a group you are in. a new group
//! names its people by their heatsync names (`/group amy,bob hi all`), one you are in by its thread
//! (`/group #42 hi`, what `r` on a group's line fills in). the line itself comes back as the server's own
//! frame into the whispers tab, the way a 1:1 dm does; a refusal gives the words back to the box.

use heatsync_core::devsync as d;
use heatsync_core::i18n::{tr, trf};
use heatsync_core::slash::GroupTo;
use serde_json::Value;

use crate::app::App;
use crate::hsauth::Client;
use crate::social::{fail, Msg};
use crate::talk;

impl Client {
    /// one group call: a 200 answer, or the words for why not.
    fn group(&self, path: &str, body: Value) -> Result<Value, String> {
        match self.call("POST", path, Some(body))? {
            (200 | 201, v) => Ok(v),
            (st, v) => Err(match d::group_refusal(st, &v) {
                Some(key) => tr(key).into(),
                None => fail(self.base(), st, &v, true),
            }),
        }
    }
}

/// `/group <to> <words>`. true = it went (the box may clear).
pub(crate) fn send(app: &mut App, to: GroupTo, text: String) -> bool {
    let Some(c) = talk::client(app) else {
        app.status = Some(tr("input.talk_no_login").into());
        return false;
    };
    let draft = match &to {
        GroupTo::Thread(t) => format!("/group #{t} {text}"),
        GroupTo::New(names) => format!("/group {} {text}", names.join(",")),
    };
    let refs = app.globals.dm_refs(&text, &app.inventory);
    let send_id = crate::sendmark::mint();
    app.status = Some(tr("group.sending").into());
    talk::spawn(app, c, move |c| {
        let (thread, made) = match to {
            GroupTo::Thread(t) => (t, None),
            GroupTo::New(names) => {
                let v = match c.group(d::THREADS_PATH, d::group_body(&names)) {
                    Ok(v) => v,
                    Err(e) => return Msg::Missing(e, draft),
                };
                match d::created_thread(&v) {
                    Some((t, n)) => (t, Some(n)),
                    None => return Msg::Missing(tr("hsauth.err_server").into(), draft),
                }
            }
        };
        let body = d::thread_send_body(&text, refs, &send_id);
        match c.group(&d::thread_messages_path(&thread), body) {
            Ok(_) => Msg::Say(match made {
                Some(n) => trf(
                    "group.started",
                    &[("n", &n.to_string()), ("thread", &thread)],
                ),
                None => tr("group.sent").into(),
            }),
            // the group is made: a second try goes to it, not to a new one
            Err(e) if made.is_some() => Msg::Missing(e, format!("/group #{thread} {text}")),
            Err(e) => Msg::Missing(e, draft),
        }
    });
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feedact::tests::{on_a_post, seen};
    use crate::hsauth::testkit::Fake;
    use serde_json::json;
    use std::time::Duration;

    fn answer(a: &mut App) -> Msg {
        a.special
            .social_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("the call answered")
    }

    #[test]
    fn a_new_group_is_made_by_names_then_its_first_line_goes_to_it() {
        let f = Fake::new(vec![
            Ok((
                200,
                json!({"thread": {"id": 9, "is_group": true, "members": [{}, {}, {}]}, "existing": false}),
            )),
            Ok((200, json!({"message": {"id": 52}}))),
        ]);
        let mut a = on_a_post(&f, false);
        let to = GroupTo::New(vec!["amy".into(), "bob".into()]);
        assert!(send(&mut a, to, "hi all".into()));
        let Msg::Say(t) = answer(&mut a) else {
            panic!("said")
        };
        assert_eq!(t, trf("group.started", &[("n", "3"), ("thread", "9")]));
        let s = seen(&f);
        assert_eq!(
            (s[0].1.as_str(), s[0].2.clone()),
            (
                "/api/cli/dm/threads",
                Some(json!({"members": ["amy", "bob"], "isGroup": true}))
            )
        );
        assert_eq!(s[1].1, "/api/cli/dm/threads/9/messages");
        assert_eq!(s[1].2.as_ref().unwrap()["content"], "hi all");
        assert!(s[1].2.as_ref().unwrap()["sendId"].is_string());
    }

    #[test]
    fn a_refused_group_gives_the_words_back_and_a_known_one_is_sent_to() {
        let f = Fake::new(vec![
            Ok((403, json!({"error": "mutual follow required"}))),
            Ok((200, json!({"message": {"id": 53}}))),
        ]);
        let mut a = on_a_post(&f, false);
        assert!(send(&mut a, GroupTo::New(vec!["amy".into()]), "hi".into()));
        let Msg::Missing(t, draft) = answer(&mut a) else {
            panic!("refused")
        };
        assert_eq!(t, tr("group.mutual"));
        assert_eq!(draft, "/group amy hi");
        assert!(send(&mut a, GroupTo::Thread("9".into()), "back".into()));
        let Msg::Say(t) = answer(&mut a) else {
            panic!("said")
        };
        assert_eq!(t, tr("group.sent"));
        assert_eq!(seen(&f)[1].1, "/api/cli/dm/threads/9/messages");
    }

    #[test]
    fn no_login_sends_nothing() {
        let f = Fake::new(vec![]);
        let mut a = on_a_post(&f, false);
        a.hs = None;
        assert!(!send(&mut a, GroupTo::Thread("9".into()), "hi".into()));
        assert_eq!(a.status.as_deref(), Some(tr("input.talk_no_login")));
        assert!(seen(&f).is_empty());
    }
}
