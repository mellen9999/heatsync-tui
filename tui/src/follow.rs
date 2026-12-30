//! follow and unfollow a person on heatsync: `/follow <twitch login>`, `/unfollow <name>`, and `f` on
//! a line in the message cursor. heatsync only: nothing is mirrored to twitch or kick. the call goes
//! over the heatsync login like every other account call (see talk.rs) and its answer comes back
//! as a line for the status bar.
//!
//! the one rule: never follow someone other than who is on screen. a line is followed by its own
//! platform id (twitch's numbers, `kick_<id>`) and by nothing else: no id, or a platform the site
//! cannot tie to an account (youtube), sends nothing. a typed name is looked up one way, as a twitch
//! login, and the status line names the account the server says it followed. a new follow also says the
//! same person's page on the other platform (twitch or kick) when the answer linked one: an address to
//! open, nothing followed there, nothing looked up for it.

use heatsync_core::crossfollow::Linked;
use heatsync_core::i18n::{tr, trf};
use heatsync_core::{Message, Platform};

use crate::anon::Anon;
use crate::app::{App, Feed};
use crate::localfollow;
use crate::social::{Followed, Msg};
use crate::talk;

/// who a follow is for.
struct Who {
    /// what the status line calls them until the server says better.
    name: String,
    /// the id from the line they sent; None = look the typed name up.
    id: Option<String>,
    /// kick ids are checked against the name they were seen under.
    kick: Option<String>,
    /// the platform the follow comes from: its own page is not offered back.
    from: Platform,
}

/// the words that offer the other platform's page, when the site's answer linked an account there.
fn also(l: &Linked, from: Platform) -> Option<String> {
    let (p, url) = l.offer(from)?;
    Some(trf("input.follow_also", &[("site", p.id()), ("url", &url)]))
}

/// a follow's words with the offer after them, when there is one.
pub(crate) fn with_also(said: String, also: Option<&str>) -> String {
    match also {
        Some(a) => format!("{said} · {a}"),
        None => said,
    }
}

/// the id a line's own platform gives its sender: twitch digits, or `kick_<digits>`. anything else
/// (youtube, no id, an id of another platform's shape) is not a person the site can be asked about.
fn own_id(m: &Message) -> Option<String> {
    let id = m.uid.as_deref()?;
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let ok = match m.platform {
        Platform::Twitch => digits(id),
        Platform::Kick => id.strip_prefix("kick_").is_some_and(digits),
        Platform::Youtube => false,
    };
    ok.then(|| id.to_string())
}

/// `/follow <name>` and `/unfollow <name>`. an unfollow takes back exactly who this run followed
/// under that name; any other name is looked up like a follow's.
pub(crate) fn by_name(app: &mut App, name: &str, on: bool) {
    let name = name.trim().trim_start_matches('@').to_string();
    let id = (!on)
        .then(|| {
            let key = name.to_lowercase();
            app.special
                .followed
                .iter()
                .find(|f| f.0 == key)
                .map(|f| f.1.clone())
        })
        .flatten();
    run(
        app,
        Who {
            name,
            id,
            kick: None,
            from: Platform::Twitch,
        },
        on,
    );
}

/// `f` on a line: follow whoever sent it, by the id that line carries.
pub(crate) fn line(app: &mut App, m: &Message) {
    let Some(id) = own_id(m).filter(|_| m.note.is_none() && !m.user.is_empty()) else {
        app.status = Some(tr("input.follow_noid").into());
        return;
    };
    let kick = (m.platform == Platform::Kick).then(|| m.user.to_lowercase());
    run(
        app,
        Who {
            name: m.user.clone(),
            id: Some(id),
            kick,
            from: m.platform,
        },
        true,
    );
}

/// a follow the account took: it has no business on the device list too, and the live feed knows it now.
pub(crate) fn on_account(app: &mut App, name: &str, id: &str) {
    localfollow::forget(app, id);
    let key = name.to_lowercase();
    app.special.followed.retain(|f| f.1 != id && f.0 != key);
    app.special.follow_ids.insert(id.to_string());
    app.special.followed.push((key, id.to_string()));
}

fn run(app: &mut App, who: Who, on: bool) {
    let Some(c) = talk::client(app) else {
        return signed_out(app, who, on);
    };
    // one request per person at a time: a held key or a second try while one is out does nothing
    let busy = app.special.follow_busy.clone();
    let key = format!(
        "{on}:{}",
        who.id.clone().unwrap_or_else(|| who.name.to_lowercase())
    );
    if !busy.lock().is_ok_and(|mut b| b.insert(key.clone())) {
        return;
    }
    talk::spawn(app, c, move |c| {
        let said = answer(c, who, on);
        if let Ok(mut b) = busy.lock() {
            b.remove(&key);
        }
        said
    });
}

/// no login: the follow is kept on this machine and moves to the account at the next logged-in start.
/// a line carries its own id; a typed name is looked up on the site's public lookup. an unfollow takes
/// back what is on this machine's list, by the id of the line or the name it was followed under.
fn signed_out(app: &mut App, who: Who, on: bool) {
    if !matches!(app.feed, Feed::Live { .. }) {
        app.status = Some(tr("input.talk_no_login").into());
        return;
    }
    let said = |key: &str, name: &str| trf(key, &[("name", name)]);
    if !on {
        let id = who
            .id
            .clone()
            .or_else(|| localfollow::named(app, &who.name).map(|e| e.id));
        let name = who.name.trim_start_matches('@').to_lowercase();
        app.status = Some(match id {
            Some(id) if localfollow::forget(app, &id) => said("input.follow_gone", &who.name),
            _ if crate::localwatch::forget(app, who.from, &name) => {
                said("input.follow_gone", &who.name)
            }
            _ => tr("input.follow_noid").into(),
        });
        return;
    }
    if let Some(id) = who.id {
        app.status = Some(localfollow::follow(app, &id, &who.name, None));
        return;
    }
    let anon = match Anon::new(app.special.public.clone()) {
        Ok(a) => a,
        Err(e) => {
            app.status = Some(e);
            return;
        }
    };
    let busy = app.special.follow_busy.clone();
    let key = format!("local:{}", who.name.to_lowercase());
    if !busy.lock().is_ok_and(|mut b| b.insert(key.clone())) {
        return;
    }
    let tx = app.special.social_tx.clone();
    std::thread::spawn(move || {
        let m = match anon.lookup(&who.name) {
            Ok(Some((id, name, linked))) => Msg::LocalFollow {
                id,
                name: if name.is_empty() { who.name } else { name },
                also: also(&linked, who.from),
            },
            // heatsync has no account for them: the channel is still followed here, for its live lines
            Ok(None) if matches!(who.from, Platform::Twitch | Platform::Kick) => Msg::LocalWatch {
                platform: who.from,
                login: who.name,
            },
            Ok(None) => Msg::Say(nobody(&who.name)),
            Err(e) => Msg::Say(e),
        };
        if let Ok(mut b) = busy.lock() {
            b.remove(&key);
        }
        let _ = tx.send(m);
    });
}

fn answer(c: &crate::hsauth::Client, who: Who, on: bool) -> Msg {
    let id = match who.id {
        Some(id) => id,
        None => match c.follow_id(&who.name) {
            Ok(Some(id)) => id,
            Ok(None) => return Msg::Say(nobody(&who.name)),
            Err(e) => return Msg::Say(e),
        },
    };
    let said = |key: &str, name: &str| trf(key, &[("name", name)]);
    match c.set_follow(&id, who.kick.as_deref(), on) {
        Ok(Followed::On(login, linked)) => {
            let name = login.unwrap_or(who.name);
            Msg::Followed {
                say: with_also(
                    said("input.follow_done", &name),
                    also(&linked, who.from).as_deref(),
                ),
                name,
                id,
            }
        }
        Ok(Followed::Already) => Msg::Followed {
            say: said("input.follow_already", &who.name),
            name: who.name,
            id,
        },
        Ok(Followed::Off) => Msg::Unfollowed {
            say: said("input.follow_gone", &who.name),
            id,
        },
        Ok(Followed::Nobody) => Msg::Say(nobody(&who.name)),
        Err(e) => Msg::Say(e),
    }
}

fn nobody(name: &str) -> String {
    trf("input.talk_no_user_heatsync", &[("to", name)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Feed;
    use crate::hsauth::testkit::{client, Fake};
    use serde_json::json;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    fn live(f: &Arc<Fake>) -> App {
        let mut a = crate::special::tests::app();
        a.feed = Feed::Live {
            rx: std::sync::mpsc::channel().1,
            start: Instant::now(),
            connected: true,
        };
        a.hs = Some(client(f));
        a
    }

    /// the call's answer, put through the same drain the app uses, and what the status bar says.
    fn said(a: &mut App) -> String {
        let m = a
            .special
            .social_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("the call answered");
        a.special.social_tx.send(m).unwrap();
        talk::drain(a);
        a.status.clone().unwrap_or_default()
    }

    fn chat(platform: Platform, user: &str, uid: Option<&str>) -> Message {
        Message {
            platform,
            user: user.into(),
            text: "x".into(),
            color: None,
            badges: Vec::new(),
            reply_to: None,
            id: None,
            gone: None,
            note: None,
            emotes: None,
            tags: Vec::new(),
            extra: Default::default(),
            uid: uid.map(str::to_string),
            heat: 0.0,
        }
    }

    fn calls(f: &Arc<Fake>) -> Vec<(String, String)> {
        f.seen
            .lock()
            .unwrap()
            .iter()
            .map(|s| (s.0.clone(), s.1.clone()))
            .collect()
    }

    fn call(m: &str, path: &str) -> (String, String) {
        (m.into(), format!("https://h.test{path}"))
    }

    #[test]
    fn a_name_is_looked_up_as_a_twitch_login_and_the_status_names_who_the_server_followed() {
        // the server's own account is on screen, so a wrong hit shows
        let f = Fake::new(vec![
            Ok((
                200,
                json!({"heatsync_user_id": "u_9", "display_name": "Bob"}),
            )),
            Ok((
                200,
                json!({"success": true, "target": {"twitch_username": "robert\x1b"}}),
            )),
        ]);
        let mut a = live(&f);
        by_name(&mut a, "@bob", true);
        assert_eq!(said(&mut a), "following robert · undo: /unfollow robert");
        assert_eq!(
            calls(&f),
            [
                call("GET", "/api/cli/users/lookup?login=bob&platform=twitch"),
                call("POST", "/api/cli/follow/u_9"),
            ]
        );
        assert_eq!(f.seen.lock().unwrap()[1].2.as_deref(), Some("hscli_SECRET"));
    }

    #[test]
    fn a_person_with_no_account_is_followed_by_their_twitch_id_and_typed_name_stands_in() {
        let f = Fake::new(vec![
            Ok((200, json!({"twitch_id": "4242"}))),
            Ok((200, json!({}))),
        ]);
        let mut a = live(&f);
        by_name(&mut a, "bob", true);
        assert_eq!(said(&mut a), "following bob · undo: /unfollow bob");
        assert_eq!(calls(&f)[1].1, "https://h.test/api/cli/follow/4242");
    }

    #[test]
    fn unfollow_takes_back_exactly_who_was_followed_without_looking_the_name_up_again() {
        let f = Fake::new(vec![
            Ok((200, json!({}))),
            Ok((200, json!({}))),
            Ok((200, json!({"twitch_id": "5"}))),
            Ok((200, json!({}))),
        ]);
        let mut a = live(&f);
        // followed from a kick line: only the line's own id is used
        line(&mut a, &chat(Platform::Kick, "KickGuy", Some("kick_5")));
        assert_eq!(said(&mut a), "following KickGuy · undo: /unfollow KickGuy");
        by_name(&mut a, "kickguy", false);
        assert_eq!(said(&mut a), "unfollowed kickguy");
        assert_eq!(
            calls(&f),
            [
                call("POST", "/api/cli/follow/kick_5?kickUsername=kickguy"),
                call("DELETE", "/api/cli/follow/kick_5"),
            ]
        );
        // forgotten now: the same name is looked up like any other
        by_name(&mut a, "kickguy", false);
        said(&mut a);
        assert_eq!(
            calls(&f)[2].1,
            "https://h.test/api/cli/users/lookup?login=kickguy&platform=twitch"
        );
    }

    #[test]
    fn a_line_is_followed_by_its_own_id_and_never_looked_up() {
        let f = Fake::new(vec![Ok((200, json!({})))]);
        let mut a = live(&f);
        line(&mut a, &chat(Platform::Twitch, "Bob", Some("77")));
        assert_eq!(said(&mut a), "following Bob · undo: /unfollow Bob");
        assert_eq!(calls(&f), [call("POST", "/api/cli/follow/77")]);
    }

    #[test]
    fn a_line_that_cannot_be_tied_to_an_account_sends_nothing() {
        let f = Fake::new(vec![]);
        let mut a = live(&f);
        for m in [
            chat(Platform::Youtube, "Yt", Some("yt_UCabc")),
            chat(Platform::Youtube, "Yt", None),
            chat(Platform::Twitch, "NoId", None),
            chat(Platform::Twitch, "Odd", Some("kick_5")),
            chat(Platform::Kick, "Odd", Some("77")),
            chat(Platform::Twitch, "Odd", Some("77/../x")),
            chat(Platform::Twitch, "", Some("77")),
        ] {
            a.status = None;
            line(&mut a, &m);
            assert_eq!(a.status.as_deref(), Some(tr("input.follow_noid")), "{m:?}");
        }
        assert!(calls(&f).is_empty());
    }

    #[test]
    fn a_follow_in_flight_blocks_a_second_one_for_the_same_person_until_it_answers() {
        let f = Fake::new(vec![Ok((200, json!({}))), Ok((200, json!({})))]);
        let mut a = live(&f);
        let m = chat(Platform::Twitch, "Bob", Some("88"));
        a.special
            .follow_busy
            .lock()
            .unwrap()
            .insert("true:88".into());
        line(&mut a, &m);
        line(&mut a, &m);
        assert!(calls(&f).is_empty(), "the first is still out");
        a.special.follow_busy.lock().unwrap().clear();
        line(&mut a, &m);
        said(&mut a);
        assert_eq!(calls(&f).len(), 1);
        // it answered: the person is free to be followed (or unfollowed) again
        assert!(a.special.follow_busy.lock().unwrap().is_empty());
        line(&mut a, &m);
        said(&mut a);
        assert_eq!(calls(&f).len(), 2);
    }

    #[test]
    fn already_nobody_and_the_servers_no_are_said_plainly() {
        let f = Fake::new(vec![
            Ok((409, json!({"error": "already following"}))),
            Ok((404, json!({"error": "user not found"}))),
            Ok((400, json!({"error": "cannot follow yourself\x1b[31m"}))),
            Ok((429, json!({}))),
            Ok((401, json!({"error_code": "cli_token_invalid"}))),
        ]);
        let mut a = live(&f);
        for (name, want) in [
            ("a", "already following a"),
            ("b", "no heatsync user b"),
            ("c", "cannot follow yourself[31m"),
            ("d", "too fast"),
        ] {
            line(&mut a, &chat(Platform::Twitch, name, Some("1")));
            let got = said(&mut a);
            assert!(got.contains(want), "{name}: {got:?}");
            assert!(!got.contains('\x1b'));
        }
        // a dead login is the logged-out line, and the app drops it
        line(&mut a, &chat(Platform::Twitch, "e", Some("1")));
        assert!(crate::hsauth::is_logged_out(&said(&mut a)));
        assert!(a.hs.is_none());
    }

    #[test]
    fn no_login_and_no_such_person_are_said_and_an_odd_name_never_reaches_a_url() {
        let f = Fake::new(vec![Ok((404, json!({})))]);
        let mut a = live(&f);
        a.hs = Some(client(&f));
        by_name(&mut a, "ghost", true);
        assert_eq!(said(&mut a), "no heatsync user ghost");
        by_name(&mut a, "a/../b", true);
        assert_eq!(said(&mut a), "no heatsync user a/../b");
        assert_eq!(calls(&f).len(), 1);
    }
    /// the app with no login whose public calls answer from `f`.
    fn signed_out(f: &Arc<Fake>) -> App {
        let mut a = live(f);
        a.hs = None;
        a.special.public = f.clone();
        a
    }

    /// the one answer the lookup thread sends, through the same drain the app uses.
    fn looked_up(a: &mut App) -> String {
        said(a)
    }

    #[test]
    fn the_demo_has_nobody_to_follow_with() {
        let f = Fake::new(vec![]);
        let mut a = crate::special::tests::app();
        a.special.public = f.clone();
        by_name(&mut a, "bob", true);
        assert_eq!(a.status.as_deref(), Some(tr("input.talk_no_login")));
        assert!(f.seen.lock().unwrap().is_empty());
    }

    #[test]
    fn signed_out_a_line_is_followed_on_this_machine_by_its_own_id() {
        let f = Fake::new(vec![]);
        let mut a = signed_out(&f);
        line(&mut a, &chat(Platform::Twitch, "Amy", Some("123")));
        assert_eq!(
            a.status.as_deref(),
            Some(trf("input.follow_local", &[("name", "Amy")]).as_str())
        );
        assert!(a.special.local_follows.has("123"));
        line(&mut a, &chat(Platform::Kick, "Bob", Some("kick_77")));
        assert!(a.special.local_follows.has("kick_77"));
        // the same person twice says so, and a youtube line has no id to follow
        line(&mut a, &chat(Platform::Twitch, "Amy", Some("123")));
        assert_eq!(
            a.status.as_deref(),
            Some(trf("input.follow_already", &[("name", "Amy")]).as_str())
        );
        line(&mut a, &chat(Platform::Youtube, "Yan", Some("UCx")));
        assert_eq!(a.status.as_deref(), Some(tr("input.follow_noid")));
        assert_eq!(a.special.local_follows.len(), 2);
        assert!(f.seen.lock().unwrap().is_empty(), "no call, no token");
    }

    #[test]
    fn signed_out_a_typed_name_is_looked_up_publicly_with_no_token() {
        let f = Fake::new(vec![
            Ok((
                200,
                json!({"userId": "555", "displayName": "Cat", "username": "cat"}),
            )),
            Ok((404, json!({"error": "User not found"}))),
        ]);
        let mut a = signed_out(&f);
        by_name(&mut a, "@cat", true);
        assert_eq!(
            looked_up(&mut a),
            trf("input.follow_local", &[("name", "Cat")])
        );
        assert!(a.special.local_follows.has("555"));
        by_name(&mut a, "ghost", true);
        assert_eq!(
            looked_up(&mut a),
            trf("input.follow_watch", &[("name", "ghost")])
        );
        assert!(a.special.local_watch.has(Platform::Twitch, "ghost"));
        let seen = f.seen.lock().unwrap();
        assert_eq!(seen[0].1, "https://heatsync.org/api/lookup/twitch/cat");
        assert!(seen.iter().all(|s| s.2.is_none()), "never a bearer");
    }

    #[test]
    fn signed_out_an_unfollow_takes_back_what_this_machine_holds() {
        let f = Fake::new(vec![]);
        let mut a = signed_out(&f);
        a.special.local_follows.add("123", "Amy");
        by_name(&mut a, "AMY", false);
        assert_eq!(
            a.status.as_deref(),
            Some(trf("input.follow_gone", &[("name", "AMY")]).as_str())
        );
        assert!(a.special.local_follows.is_empty());
        by_name(&mut a, "amy", false);
        assert_eq!(a.status.as_deref(), Some(tr("input.follow_noid")));
        // a line's own id works too
        a.special.local_follows.add("9", "Zed");
        line(&mut a, &chat(Platform::Twitch, "Zed", Some("9")));
        assert_eq!(
            a.special.local_follows.len(),
            1,
            "f follows, never unfollows"
        );
    }

    #[test]
    fn a_follow_on_the_account_takes_the_device_entry_with_it() {
        let f = Fake::new(vec![Ok((
            200,
            json!({"success": true, "target": {"twitch_username": "amy"}}),
        ))]);
        let mut a = live(&f);
        a.special.local_follows.add("123", "Amy");
        line(&mut a, &chat(Platform::Twitch, "Amy", Some("123")));
        said(&mut a);
        assert!(a.special.local_follows.is_empty());
    }

    #[test]
    fn a_new_follow_offers_the_other_platforms_page_from_the_names_the_answer_carried() {
        let target = json!({"success": true, "target": {"twitch_username": "Bob_TV", "kick_username": "bob-k"}});
        let f = Fake::new(vec![Ok((200, target.clone())), Ok((200, target))]);
        let mut a = live(&f);
        // from twitch: kick's page, the exact address
        line(&mut a, &chat(Platform::Twitch, "Bob", Some("77")));
        assert_eq!(
            said(&mut a),
            "following Bob_TV · undo: /unfollow Bob_TV · also on kick: https://kick.com/bob-k"
        );
        // from kick: twitch's page, never kick's own
        line(&mut a, &chat(Platform::Kick, "bob-k", Some("kick_9")));
        assert_eq!(
            said(&mut a),
            "following Bob_TV · undo: /unfollow Bob_TV · also on twitch: https://www.twitch.tv/bob_tv"
        );
    }

    #[test]
    fn nothing_is_offered_on_an_unfollow_an_already_a_miss_or_a_name_that_is_no_page() {
        let f = Fake::new(vec![
            Ok((
                200,
                json!({"success": true, "target": {"twitch_username": "bob"}}),
            )),
            Ok((409, json!({"error": "already following"}))),
            Ok((
                200,
                json!({"success": true, "target": {"twitch_username": "bob", "kick_username": null}}),
            )),
            Ok((
                200,
                json!({"success": true, "target": {"twitch_username": "bob", "kick_username": "a/../b?x=1"}}),
            )),
        ]);
        let mut a = live(&f);
        let from_twitch = chat(Platform::Twitch, "bob", Some("77"));
        for _ in 0..2 {
            line(&mut a, &from_twitch);
            let say = said(&mut a);
            assert!(!say.contains("also on"), "{say}");
        }
        by_name(&mut a, "bob", false);
        let say = said(&mut a);
        assert!(!say.contains("also on"), "{say}");
        line(&mut a, &from_twitch);
        let say = said(&mut a);
        assert!(!say.contains("also on"), "{say}");
    }

    #[test]
    fn signed_out_a_typed_name_offers_the_page_from_the_public_lookup_and_a_line_offers_nothing() {
        let f = Fake::new(vec![Ok((
            200,
            json!({"userId": "555", "displayName": "Cat", "kickUsername": "cat-k"}),
        ))]);
        let mut a = signed_out(&f);
        by_name(&mut a, "cat", true);
        assert_eq!(
            looked_up(&mut a),
            format!(
                "{} · also on kick: https://kick.com/cat-k",
                trf("input.follow_local", &[("name", "Cat")])
            )
        );
        // a line carries no profile: nothing is looked up for it
        line(&mut a, &chat(Platform::Kick, "Bob", Some("kick_77")));
        assert_eq!(
            a.status.as_deref(),
            Some(trf("input.follow_local", &[("name", "Bob")]).as_str())
        );
        assert_eq!(f.seen.lock().unwrap().len(), 1, "no extra call");
    }
}
