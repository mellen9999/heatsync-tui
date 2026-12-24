//! mod actions with only a platform login: what is asked of the platform, with what, and what is said back.
//! a fake platform answers; nothing real is touched, and nothing here may reach heatsync.

use std::sync::{Arc, Mutex};

use heatsync_core::Platform;
use serde_json::{json, Value};

use crate::devmod::{act, Api, Reply};
use crate::grant::tests::FakeNet;
use crate::grant::{self, Check, Source};
use crate::hsauth::ModAction;
use crate::platlogin;

type Seen = (String, String, String, Option<String>, Option<Value>);

/// scripted platform: answers in order, and keeps every request (method, url, token, client id, body).
struct Platformfake {
    replies: Mutex<Vec<Reply>>,
    seen: Mutex<Vec<Seen>>,
}

impl Platformfake {
    fn new(r: Vec<(u16, Value)>) -> Platformfake {
        Platformfake {
            replies: Mutex::new(
                r.into_iter()
                    .map(|(status, body)| Reply { status, body })
                    .collect(),
            ),
            seen: Mutex::new(vec![]),
        }
    }
    fn urls(&self) -> Vec<String> {
        self.seen
            .lock()
            .unwrap()
            .iter()
            .map(|s| format!("{} {}", s.0, s.1))
            .collect()
    }
}

impl Api for Platformfake {
    fn call(
        &self,
        method: &str,
        url: &str,
        token: &str,
        client_id: Option<&str>,
        body: Option<&Value>,
    ) -> Result<Reply, String> {
        self.seen.lock().unwrap().push((
            method.into(),
            url.into(),
            token.into(),
            client_id.map(str::to_string),
            body.cloned(),
        ));
        let mut q = self.replies.lock().unwrap();
        if q.is_empty() {
            return Err("no answer scripted".into());
        }
        Ok(q.remove(0))
    }
}

fn twitch_src(scopes: &[&str]) -> (Arc<Source>, Arc<FakeNet>) {
    let net = Arc::new(FakeNet::default());
    net.checks.lock().unwrap().push(Check::Valid {
        login: "amy".into(),
        client_id: "CID".into(),
        user_id: "77".into(),
        scopes: scopes.iter().map(|s| s.to_string()).collect(),
    });
    let src = Source::new(
        Platform::Twitch,
        grant::plain("amy", "DEVICE-TOKEN"),
        net.clone(),
        None,
    );
    (src, net)
}

fn kick_src() -> Arc<Source> {
    Source::new(
        Platform::Kick,
        grant::plain("amy", "KICK-TOKEN"),
        Arc::new(FakeNet::default()),
        None,
    )
}

const BANS: &str = "moderator:manage:banned_users";
const DELETES: &str = "moderator:manage:chat_messages";

fn user(id: &str) -> (u16, Value) {
    (200, json!({ "data": [{ "id": id }] }))
}

#[test]
fn a_first_login_still_asks_for_chat_only() {
    // no word after the platform = the page as it always was; `mod` is the one thing that adds the ask
    use platlogin::{page_url, wants, Ask};
    let ask = |p, words: &[&str]| wants(Some(p), words.iter().copied());
    let page = "https://h.test/cli";
    let t = heatsync_core::Platform::Twitch;
    assert_eq!(ask(t, &[]), Ok(Ask::default()));
    assert_eq!(page_url(page, Ask::default()), page);
    let asks = |words: &[&str]| page_url(page, ask(t, words).unwrap());
    assert_eq!(asks(&["mod"]), "https://h.test/cli?ask=mod");
    assert_eq!(asks(&["whispers"]), "https://h.test/cli?ask=whispers");
    for both in [["mod", "whispers"], ["whispers", "MOD"]] {
        assert_eq!(asks(&both), "https://h.test/cli?ask=mod,whispers");
    }
    assert_eq!(ask(t, &["admin"]), Err("admin".into()));
    // kick has no whispers
    let k = heatsync_core::Platform::Kick;
    assert_eq!(ask(k, &["whispers"]), Err("whispers".into()));
    assert!(ask(k, &["mod"]).is_ok());
}

#[test]
fn the_first_mod_action_with_a_chat_only_login_asks_for_the_mod_scopes_and_touches_nothing() {
    let (src, _) = twitch_src(&["chat:read", "chat:edit", "user:write:chat"]);
    let api = Platformfake::new(vec![]);
    let (o, stop) = act(
        &api,
        &src,
        Platform::Twitch,
        "room",
        "troll",
        &ModAction::Ban(None),
    );
    assert!(!o.ok);
    assert!(stop, "a nuke would fail the same way on every line");
    assert!(
        o.text.contains("heatsync-tui login twitch mod"),
        "{}",
        o.text
    );
    assert!(
        api.urls().is_empty(),
        "no platform call before the permission is there"
    );
}

#[test]
fn a_delete_needs_the_delete_scope_not_the_ban_one() {
    let (src, _) = twitch_src(&[BANS]);
    let api = Platformfake::new(vec![]);
    let (o, _) = act(
        &api,
        &src,
        Platform::Twitch,
        "room",
        "msg-1",
        &ModAction::Delete,
    );
    assert!(o.text.contains("login twitch mod"), "{}", o.text);
    assert!(api.urls().is_empty());
}

#[test]
fn a_ban_reaches_helix_with_the_device_token_and_nothing_reaches_heatsync() {
    let (src, net) = twitch_src(&[BANS, DELETES]);
    let api = Platformfake::new(vec![user("100"), user("200"), (200, json!({ "data": [] }))]);
    let (o, stop) = act(
        &api,
        &src,
        Platform::Twitch,
        "room",
        "troll",
        &ModAction::Timeout(600, Some("spam".into())),
    );
    assert!(o.ok, "{}", o.text);
    assert!(!stop);
    let seen = api.seen.lock().unwrap();
    assert_eq!(seen.len(), 3);
    assert_eq!(seen[0].1, "https://api.twitch.tv/helix/users?login=room");
    assert_eq!(seen[1].1, "https://api.twitch.tv/helix/users?login=troll");
    let (m, url, token, cid, body) = &seen[2];
    assert_eq!(m, "POST");
    assert_eq!(
        url,
        "https://api.twitch.tv/helix/moderation/bans?broadcaster_id=100&moderator_id=77"
    );
    assert_eq!(body.as_ref().unwrap()["data"]["user_id"], "200");
    assert_eq!(body.as_ref().unwrap()["data"]["duration"], 600);
    assert_eq!(body.as_ref().unwrap()["data"]["reason"], "spam");
    for s in seen.iter() {
        assert_eq!(
            s.2, "DEVICE-TOKEN",
            "the device login's own token, every call"
        );
        assert_eq!(
            s.3.as_deref(),
            Some("CID"),
            "twitch wants the app id beside the token"
        );
        assert!(s.1.starts_with("https://api.twitch.tv/"), "{}", s.1);
        assert!(
            !s.1.contains("heatsync"),
            "no heatsync account call: {}",
            s.1
        );
    }
    assert_eq!(token, "DEVICE-TOKEN");
    assert!(cid.is_some());
    // the only other call is twitch's own look at the token
    let calls = net.calls.lock().unwrap();
    assert!(
        calls.iter().all(|c| c.starts_with("validate ")),
        "{calls:?}"
    );
}

#[test]
fn a_delete_and_an_unban_use_the_right_helix_calls() {
    let (src, _) = twitch_src(&[BANS, DELETES]);
    let api = Platformfake::new(vec![user("100"), (204, Value::Null)]);
    let (o, _) = act(
        &api,
        &src,
        Platform::Twitch,
        "room",
        "m-1",
        &ModAction::Delete,
    );
    assert!(o.ok, "{}", o.text);
    assert_eq!(
        api.urls()[1],
        "DELETE https://api.twitch.tv/helix/moderation/chat?broadcaster_id=100&moderator_id=77&message_id=m-1"
    );

    let (src, _) = twitch_src(&[BANS]);
    let api = Platformfake::new(vec![user("100"), user("200"), (204, Value::Null)]);
    let (o, _) = act(
        &api,
        &src,
        Platform::Twitch,
        "room",
        "troll",
        &ModAction::Unban,
    );
    assert!(o.ok, "{}", o.text);
    assert_eq!(
        api.urls()[2],
        "DELETE https://api.twitch.tv/helix/moderation/bans?broadcaster_id=100&moderator_id=77&user_id=200"
    );
}

#[test]
fn not_a_mod_is_a_plain_refusal_in_the_platforms_own_terms() {
    let (src, _) = twitch_src(&[BANS]);
    let api = Platformfake::new(vec![
        user("100"),
        user("200"),
        (
            403,
            json!({ "message": "The user in the moderator_id parameter must be one of the broadcaster's moderators" }),
        ),
    ]);
    let (o, stop) = act(
        &api,
        &src,
        Platform::Twitch,
        "room",
        "troll",
        &ModAction::Ban(None),
    );
    assert!(!o.ok);
    assert!(stop, "the rest of a nuke would be refused too");
    assert_eq!(o.text, "twitch says you are not a mod in room");
}

#[test]
fn a_missing_scope_answer_from_twitch_asks_again_rather_than_calling_it_a_dead_login() {
    let (src, _) = twitch_src(&[BANS]);
    let api = Platformfake::new(vec![
        user("100"),
        user("200"),
        (
            401,
            json!({ "message": "Missing scope: moderator:manage:banned_users" }),
        ),
    ]);
    let (o, _) = act(
        &api,
        &src,
        Platform::Twitch,
        "room",
        "troll",
        &ModAction::Ban(None),
    );
    assert!(o.text.contains("login twitch mod"), "{}", o.text);
}

#[test]
fn a_person_the_platform_does_not_know_is_said_so() {
    let (src, _) = twitch_src(&[BANS]);
    let api = Platformfake::new(vec![user("100"), (200, json!({ "data": [] }))]);
    let (o, stop) = act(
        &api,
        &src,
        Platform::Twitch,
        "room",
        "nobody",
        &ModAction::Ban(None),
    );
    assert_eq!(o.text, "twitch does not know nobody");
    assert!(!stop);
}

#[test]
fn kick_ban_goes_to_the_public_api_with_the_device_token() {
    let src = kick_src();
    let api = Platformfake::new(vec![
        (200, json!({ "data": [{ "broadcaster_user_id": 11 }] })),
        (200, json!({ "data": [{ "broadcaster_user_id": 22 }] })),
        (200, json!({})),
    ]);
    let (o, _) = act(
        &api,
        &src,
        Platform::Kick,
        "Room",
        "some_troll",
        &ModAction::Timeout(300, None),
    );
    assert!(o.ok, "{}", o.text);
    let seen = api.seen.lock().unwrap();
    assert_eq!(
        seen[0].1,
        "https://api.kick.com/public/v1/channels?slug=room"
    );
    assert_eq!(
        seen[1].1,
        "https://api.kick.com/public/v1/channels?slug=some-troll"
    );
    assert_eq!(seen[2].0, "POST");
    assert_eq!(seen[2].1, "https://api.kick.com/public/v1/moderation/bans");
    assert_eq!(
        seen[2].4,
        Some(json!({ "broadcaster_user_id": 11, "user_id": 22, "duration": 5 }))
    );
    for s in seen.iter() {
        assert_eq!(s.2, "KICK-TOKEN");
        assert!(s.1.starts_with("https://api.kick.com/"), "{}", s.1);
    }
}

#[test]
fn kick_refusal_is_told_apart_by_kicks_own_scope_list() {
    let refused = || {
        vec![
            (200, json!({ "data": [{ "broadcaster_user_id": 11 }] })),
            (200, json!({ "data": [{ "broadcaster_user_id": 22 }] })),
            (403, json!({ "message": "forbidden" })),
        ]
    };
    // the permission was never allowed: ask for it
    let mut r = refused();
    r.push((
        200,
        json!({ "data": { "active": true, "scope": "chat:write user:read" } }),
    ));
    let (o, stop) = act(
        &Platformfake::new(r),
        &kick_src(),
        Platform::Kick,
        "room",
        "troll",
        &ModAction::Ban(None),
    );
    assert!(o.text.contains("login kick mod"), "{}", o.text);
    assert!(stop);
    // it was, and kick still says no: not a mod there
    let mut r = refused();
    r.push((
        200,
        json!({ "data": { "active": true, "scope": "chat:write moderation:ban" } }),
    ));
    let (o, stop) = act(
        &Platformfake::new(r),
        &kick_src(),
        Platform::Kick,
        "room",
        "troll",
        &ModAction::Ban(None),
    );
    assert_eq!(o.text, "kick says you are not a mod in room");
    assert!(stop);
}

#[test]
fn a_login_the_platform_ended_says_to_log_in_again() {
    let (src, net) = twitch_src(&[BANS]);
    net.checks.lock().unwrap().clear();
    net.checks.lock().unwrap().push(Check::Invalid);
    let api = Platformfake::new(vec![]);
    let (o, stop) = act(
        &api,
        &src,
        Platform::Twitch,
        "room",
        "troll",
        &ModAction::Ban(None),
    );
    assert!(stop);
    assert!(o.text.contains("heatsync-tui login twitch"), "{}", o.text);
    assert!(api.urls().is_empty());
}
