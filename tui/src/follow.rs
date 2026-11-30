//! follow and unfollow a person on heatsync: `/follow <name>`, `/unfollow <name>`, and `f` on a
//! line in the message cursor. heatsync only: nothing is mirrored to twitch or kick. the call goes
//! over the heatsync login like every other account call (see talk.rs) and its answer comes back
//! as a line for the status bar.

use heatsync_core::i18n::{tr, trf};
use heatsync_core::{Message, Platform};

use crate::app::App;
use crate::social::{Followed, Msg};
use crate::talk;

/// who a follow is for, as far as the screen already knows.
struct Who {
    name: String,
    /// the id the site knows them by, from a chat line they sent.
    id: Option<String>,
    /// kick ids are checked against the name they were seen under.
    kick: Option<String>,
}

fn of_line(m: &Message) -> Who {
    Who {
        name: m.user.clone(),
        id: m.uid.clone().filter(|u| !u.is_empty()),
        kick: (m.platform == Platform::Kick).then(|| m.user.to_lowercase()),
    }
}

/// the newest chat line anyone by this name sent that carries an id (twitch first: it is the
/// platform the site's name lookup answers for).
fn seen(app: &App, name: &str) -> Option<Who> {
    let lines = || {
        app.channels
            .iter()
            .flat_map(|c| c.messages.iter().rev())
            .filter(|m| m.user.eq_ignore_ascii_case(name) && m.uid.is_some() && m.note.is_none())
    };
    lines()
        .find(|m| m.platform == Platform::Twitch)
        .or_else(|| lines().next())
        .map(of_line)
}

/// `/follow <name>` and `/unfollow <name>`.
pub(crate) fn by_name(app: &mut App, name: &str, on: bool) {
    let name = name.trim().trim_start_matches('@').to_string();
    let who = seen(app, &name).unwrap_or(Who {
        name,
        id: None,
        kick: None,
    });
    run(app, who, on);
}

/// `f` on a line: follow whoever sent it.
pub(crate) fn line(app: &mut App, m: &Message) {
    let who = of_line(m);
    if who.id.is_none() || m.note.is_some() || m.user.is_empty() {
        app.status = Some(tr("input.follow_noid").into());
        return;
    }
    run(app, who, true);
}

fn run(app: &mut App, who: Who, on: bool) {
    let Some(c) = talk::client(app) else {
        app.status = Some(tr("input.talk_no_login").into());
        return;
    };
    talk::spawn(app, c, move |c| {
        let id = match who.id {
            Some(id) => id,
            None => match c.follow_id(who.name.trim_start_matches('@')) {
                Ok(Some(id)) => id,
                Ok(None) => return Msg::Say(nobody(&who.name)),
                Err(e) => return Msg::Say(e),
            },
        };
        Msg::Say(match c.set_follow(&id, who.kick.as_deref(), on) {
            Ok(Followed::On) => trf("input.follow_done", &[("name", &who.name)]),
            Ok(Followed::Already) => trf("input.follow_already", &[("name", &who.name)]),
            Ok(Followed::Off) => trf("input.follow_gone", &[("name", &who.name)]),
            Ok(Followed::Nobody) => nobody(&who.name),
            Err(e) => e,
        })
    });
}

fn nobody(name: &str) -> String {
    trf("input.talk_no_user_heatsync", &[("to", name)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Feed;
    use crate::hsauth::testkit::{client, Fake};
    use heatsync_core::{Tag, TagKind};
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

    fn chat(a: &mut App, platform: Platform, user: &str, uid: Option<&str>) -> Message {
        let m = Message {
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
            tags: Vec::<Tag>::new(),
            extra: Default::default(),
            uid: uid.map(str::to_string),
            heat: 0.0,
        };
        let _ = TagKind::Origin;
        a.channels[0].deliver(m.clone());
        m
    }

    fn seen_calls(f: &Arc<Fake>) -> Vec<(String, String)> {
        f.seen
            .lock()
            .unwrap()
            .iter()
            .map(|s| (s.0.clone(), s.1.clone()))
            .collect()
    }

    #[test]
    fn a_name_is_looked_up_then_followed_and_the_answer_is_said() {
        let f = Fake::new(vec![
            Ok((
                200,
                json!({"heatsync_user_id": "u_9", "display_name": "Bob"}),
            )),
            Ok((200, json!({"success": true}))),
        ]);
        let mut a = live(&f);
        by_name(&mut a, "@bob", true);
        assert_eq!(said(&mut a), "following bob");
        assert_eq!(
            seen_calls(&f),
            [
                (
                    "GET".into(),
                    "https://h.test/api/cli/users/lookup?login=bob&platform=twitch".into()
                ),
                ("POST".into(), "https://h.test/api/cli/follow/u_9".into()),
            ]
        );
        assert_eq!(f.seen.lock().unwrap()[1].2.as_deref(), Some("hscli_SECRET"));
    }

    #[test]
    fn a_person_with_no_account_is_followed_by_their_twitch_id() {
        let f = Fake::new(vec![
            Ok((200, json!({"twitch_id": "4242"}))),
            Ok((200, json!({}))),
        ]);
        let mut a = live(&f);
        by_name(&mut a, "bob", true);
        assert_eq!(said(&mut a), "following bob");
        assert_eq!(seen_calls(&f)[1].1, "https://h.test/api/cli/follow/4242");
    }

    #[test]
    fn a_line_already_seen_needs_no_lookup_and_unfollow_is_a_delete() {
        let f = Fake::new(vec![Ok((200, json!({}))), Ok((200, json!({})))]);
        let mut a = live(&f);
        chat(&mut a, Platform::Twitch, "Bob", Some("77"));
        by_name(&mut a, "bob", false);
        assert_eq!(said(&mut a), "unfollowed Bob");
        let m = chat(&mut a, Platform::Twitch, "Bob", Some("77"));
        line(&mut a, &m);
        assert_eq!(said(&mut a), "following Bob");
        assert_eq!(
            seen_calls(&f),
            [
                ("DELETE".into(), "https://h.test/api/cli/follow/77".into()),
                ("POST".into(), "https://h.test/api/cli/follow/77".into()),
            ]
        );
    }

    #[test]
    fn a_kick_line_carries_the_name_the_site_checks_the_id_against() {
        let f = Fake::new(vec![Ok((200, json!({})))]);
        let mut a = live(&f);
        let m = chat(&mut a, Platform::Kick, "KickGuy", Some("kick_5"));
        line(&mut a, &m);
        said(&mut a);
        assert_eq!(
            seen_calls(&f)[0].1,
            "https://h.test/api/cli/follow/kick_5?kickUsername=kickguy"
        );
    }

    #[test]
    fn already_following_nobody_and_the_servers_no_are_said_plainly() {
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
            chat(&mut a, Platform::Twitch, name, Some("1"));
            by_name(&mut a, name, true);
            let got = said(&mut a);
            assert!(got.contains(want), "{name}: {got:?}");
            assert!(!got.contains('\x1b'));
        }
        // a dead login is the logged-out line, and the app drops it
        chat(&mut a, Platform::Twitch, "e", Some("1"));
        by_name(&mut a, "e", true);
        assert!(hsauth_logged_out(&said(&mut a)));
        assert!(a.hs.is_none());
    }

    fn hsauth_logged_out(t: &str) -> bool {
        crate::hsauth::is_logged_out(t)
    }

    #[test]
    fn no_login_and_no_id_and_no_such_person_are_said_without_a_call() {
        let f = Fake::new(vec![Ok((404, json!({})))]);
        let mut a = live(&f);
        a.hs = None;
        by_name(&mut a, "bob", true);
        assert_eq!(a.status.as_deref(), Some(tr("input.talk_no_login")));
        a.hs = Some(client(&f));
        // a line with no id (a system line, a platform that sends none)
        let m = chat(&mut a, Platform::Twitch, "Bob", None);
        line(&mut a, &m);
        assert_eq!(a.status.as_deref(), Some(tr("input.follow_noid")));
        // a name the site does not know
        by_name(&mut a, "ghost", true);
        assert_eq!(said(&mut a), "no heatsync user ghost");
        // an odd name never reaches a url
        by_name(&mut a, "a/../b", true);
        assert_eq!(said(&mut a), "no heatsync user a/../b");
        assert_eq!(seen_calls(&f).len(), 1);
    }
}
