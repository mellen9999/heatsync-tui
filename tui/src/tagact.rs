//! the feed's tags: `/tags` lists the ones you follow, `/tags follow <tag>` and `/tags unfollow <tag>`
//! take one on or off, and `#` in the message cursor on a feed post follows its tag (a post with several
//! asks which, with the command ready to finish). account permission; a login made before the newest
//! approve wording says to log in again and stays logged in (`explain`); an older server that has no such
//! route says nothing.

use heatsync_core::feedact as fa;
use heatsync_core::i18n::{tr, trf};
use heatsync_core::slash::TagCmd;
use serde_json::Value;

use crate::app::App;
use crate::hsauth::Client;
use crate::social::{fail, Msg};
use crate::talk;

impl Client {
    /// one tag call: the answer on a 200, or the words for why not. a 404 that is not the tag route's own
    /// "nobody has used it" is an older server: no words at all.
    fn tag_call(&self, method: &str, path: &str, tag: &str) -> Result<Value, String> {
        match self.call(method, path, None)? {
            (200, v) => Ok(v),
            (404, v) if fa::tag_unknown(&v) => Err(trf("tags.unknown", &[("tag", tag)])),
            (404, v) if !fa::tag_unknown(&v) => Err(String::new()),
            (st, v) => Err(fail(self.base(), st, &v, false)),
        }
    }
}

/// `/tags ...`
pub(crate) fn command(app: &mut App, c: TagCmd) {
    let Some(cl) = talk::client(app) else {
        // no login: the list lives on this machine (a live run only; the demo asks nothing and keeps nothing)
        if talk::live(app) {
            return crate::devlists::tags(app, c);
        }
        app.status = Some(tr("input.talk_no_login").into());
        return;
    };
    match c {
        TagCmd::List => talk::spawn(app, cl, |c| match c.tag_call("GET", fa::TAGS_PATH, "") {
            Ok(v) => Msg::Tags(fa::tags_listed(&v)),
            Err(e) => Msg::Say(e),
        }),
        TagCmd::Follow(t) => set(app, cl, t, true),
        TagCmd::Unfollow(t) => set(app, cl, t, false),
    }
}

fn set(app: &App, cl: Client, tag: String, on: bool) {
    talk::spawn(app, cl, move |c| {
        let method = if on { "POST" } else { "DELETE" };
        Msg::Say(match c.tag_call(method, &fa::tag_follow_path(&tag), &tag) {
            Ok(_) => trf(
                if on {
                    "tags.followed"
                } else {
                    "tags.unfollowed"
                },
                &[("tag", &tag)],
            ),
            Err(e) => e,
        })
    });
}

/// `#`: follow the tag of the feed post under the cursor; with several, name them and leave the
/// command in the box.
pub(crate) fn key(app: &mut App) {
    if crate::feedact::post(app).is_none() {
        return;
    }
    let tags = crate::input::cursor_line(app)
        .map(|m| fa::post_tags(&m.text))
        .unwrap_or_default();
    match tags.as_slice() {
        [] => app.status = Some(tr("tags.none_here").into()),
        [one] => command(app, TagCmd::Follow(one.clone())),
        many => {
            crate::input::prefill(app, "/tags follow ");
            let list: Vec<String> = many.iter().map(|t| format!("#{t}")).collect();
            app.status = Some(trf("tags.pick", &[("tags", &list.join(" "))]));
        }
    }
}

/// the followed tags arrived: one note each into the tab you are in, the most used last word being the count.
pub(crate) fn show(app: &mut App, tags: Vec<(String, u64)>) {
    if tags.is_empty() {
        app.status = Some(tr("tags.none").into());
        return;
    }
    let mut lines = vec![trf("tags.head", &[("n", &tags.len().to_string())])];
    lines.extend(tags.iter().map(|(t, n)| format!("#{t}  {n}")));
    if let Some(ch) = app.channels.get_mut(app.focus) {
        for l in lines {
            ch.system(crate::feed::note_row(ch.platform, &l));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feedact::tests::{on_a_post, press, said, seen};
    use crate::hsauth::testkit::Fake;
    use serde_json::json;

    fn ok(v: Value) -> Result<(u16, Value), String> {
        Ok((200, v))
    }

    fn notes(a: &App) -> Vec<String> {
        a.channels[0]
            .messages
            .iter()
            .filter_map(|m| m.note.as_ref().map(|n| n.what.clone()))
            .collect()
    }

    fn says(a: &mut App, text: &str) {
        a.channels[0].messages.back_mut().unwrap().text = text.into();
    }

    #[test]
    fn the_tags_you_follow_are_listed_and_none_says_how_to_follow_one() {
        let f = Fake::new(vec![
            ok(
                json!({"tags": [{"name": "linux", "post_count": 12}, {"name": "rust", "post_count": 3}]}),
            ),
            ok(json!({"tags": []})),
        ]);
        let mut a = on_a_post(&f, true);
        command(&mut a, TagCmd::List);
        said(&mut a);
        assert_eq!(
            notes(&a),
            [
                trf("tags.head", &[("n", "2")]),
                "#linux  12".into(),
                "#rust  3".into()
            ]
        );
        command(&mut a, TagCmd::List);
        assert_eq!(said(&mut a), tr("tags.none"));
        let s = seen(&f);
        assert_eq!(
            (s[0].0.as_str(), s[0].1.as_str()),
            ("GET", "/api/cli/tags/following")
        );
    }

    #[test]
    fn follow_and_unfollow_call_the_route_and_say_the_tag() {
        let f = Fake::new(vec![
            ok(json!({"success": true, "following": true})),
            ok(json!({"success": true, "following": false})),
        ]);
        let mut a = on_a_post(&f, true);
        command(&mut a, TagCmd::Follow("linux".into()));
        assert_eq!(said(&mut a), "following #linux");
        command(&mut a, TagCmd::Unfollow("linux".into()));
        assert_eq!(said(&mut a), "unfollowed #linux");
        let s = seen(&f);
        assert_eq!(
            (s[0].0.as_str(), s[0].1.as_str()),
            ("POST", "/api/cli/tags/linux/follow")
        );
        assert_eq!(
            (s[1].0.as_str(), s[1].1.as_str()),
            ("DELETE", "/api/cli/tags/linux/follow")
        );
    }

    #[test]
    fn a_tag_nobody_used_says_so_an_older_server_says_nothing_and_an_old_login_stays() {
        let f = Fake::new(vec![
            Ok((404, json!({"error": "Tag not found"}))),
            Ok((404, json!({"error": "NOT_FOUND"}))),
            Ok((404, json!({}))),
            Ok((
                403,
                json!({"error": "log in again", "error_code": "consent_outdated"}),
            )),
            Ok((
                403,
                json!({"error": "no", "error_code": "scope_missing", "scope": "account"}),
            )),
        ]);
        let mut a = on_a_post(&f, true);
        command(&mut a, TagCmd::Follow("nothing".into()));
        assert_eq!(said(&mut a), "nobody has used #nothing yet");
        a.status = None;
        command(&mut a, TagCmd::List);
        assert_eq!(said(&mut a), "", "an older server: silent");
        command(&mut a, TagCmd::Unfollow("linux".into()));
        assert_eq!(said(&mut a), "");
        command(&mut a, TagCmd::Follow("linux".into()));
        assert_eq!(said(&mut a), "log in again");
        assert!(a.hs.is_some(), "never a log out");
        command(&mut a, TagCmd::Follow("linux".into()));
        assert_eq!(said(&mut a), tr("input.social_no_read_scope"));
        a.hs = None;
        command(&mut a, TagCmd::List);
        assert_eq!(
            a.status.as_deref(),
            Some(tr("tags.none")),
            "signed out reads the device's own list, never a login"
        );
    }

    #[test]
    fn hash_on_a_feed_post_follows_its_one_tag_or_asks_which() {
        let f = Fake::new(vec![ok(json!({"success": true, "following": true}))]);
        let mut a = on_a_post(&f, true);
        says(&mut a, "good #Linux day");
        press(&mut a, '#');
        assert_eq!(said(&mut a), "following #linux");
        assert_eq!(seen(&f).len(), 1);
        // two tags: nothing sent, the command is in the box, both named
        says(&mut a, "#linux and #rust");
        press(&mut a, '#');
        assert_eq!(a.line.text(), "/tags follow ");
        assert_eq!(
            a.status.as_deref(),
            Some(trf("tags.pick", &[("tags", "#linux #rust")]).as_str())
        );
        assert_eq!(seen(&f).len(), 1);
        // none
        let mut b = on_a_post(&f, true);
        says(&mut b, "no tag here");
        press(&mut b, '#');
        assert_eq!(b.status.as_deref(), Some(tr("tags.none_here")));
        // a chat line is no feed post
        let mut c = on_a_post(&f, false);
        says(&mut c, "#linux");
        press(&mut c, '#');
        assert_eq!(c.status.as_deref(), Some(tr("feedact.only_feed")));
        assert_eq!(seen(&f).len(), 1);
    }
}
