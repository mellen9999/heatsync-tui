//! one login covers everything it can do. `login twitch` (and `login kick`) asks the platform for the union of every
//! permission this terminal ever uses, in one consent screen: chat, emotes, follows, whispers, ban and delete, and each
//! mod tool. nothing is asked one at a time, and the old `mod` and `whispers` words are only aliases of the same login.
//!
//! a login made before this holds fewer permissions and keeps working as it is. when a feature needs one it lacks, the
//! person is asked once, with the full union, and the new login replaces the old one (same person, or it is ended
//! again). after that nothing is asked: the permissions twitch reports for the token (its validate answer, kick's
//! introspect) say what is held, and a login that holds what the feature needs never asks.
//!
//! the heatsync server turns the flags this sends (`follows`, `tools`, `?ask=mod,whispers`) into the platform's scope
//! list; a client names tools and packs, never a scope, so it can ask for nothing outside that table.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use heatsync_core::Platform;

use crate::grant::{self, Net, Source};
use crate::hsauth::{self, Pair, Transport};
use crate::platlogin::{self, Step};

/// chat and the emote list: what every login made here has always asked.
pub(crate) const CHAT: [&str; 3] = ["chat:read", "chat:edit", "user:read:emotes"];
/// who the person follows (the import, and the live rows for those channels).
pub(crate) const FOLLOWS: &str = "user:read:follows";
/// ban, timeout, unban and delete a line, and the channels the person moderates.
pub(crate) const MOD: [&str; 3] = [
    "moderator:manage:banned_users",
    "moderator:manage:chat_messages",
    "user:read:moderated_channels",
];
/// whispers: read (eventsub) and send (helix). the older read-only grant is still honoured where it is held.
pub(crate) const WHISPERS: &str = "user:manage:whispers";
/// kick: the two moderation scopes on top of chat.
pub(crate) const KICK_CHAT: [&str; 3] = ["user:read", "channel:read", "chat:write"];
pub(crate) const KICK_MOD: [&str; 2] = ["moderation:ban", "moderation:chat_message:manage"];

/// every twitch permission the terminal uses, once each, in the order the server asks them.
pub(crate) fn twitch() -> Vec<&'static str> {
    let mut all: Vec<&'static str> = CHAT.to_vec();
    all.extend(MOD);
    all.push(WHISPERS);
    all.push(FOLLOWS);
    for t in crate::devtools::tool_scopes() {
        if !all.contains(&t) {
            all.push(t);
        }
    }
    all
}

pub(crate) fn kick() -> Vec<&'static str> {
    KICK_CHAT.iter().chain(&KICK_MOD).copied().collect()
}

/// the union for a platform (youtube has no login of its own here: it rides the heatsync account).
pub(crate) fn of(p: Platform) -> Vec<&'static str> {
    match p {
        Platform::Twitch => twitch(),
        Platform::Kick => kick(),
        Platform::Youtube => Vec::new(),
    }
}

/// what the union has that these granted permissions lack.
pub(crate) fn missing(p: Platform, granted: &[String]) -> Vec<&'static str> {
    of(p)
        .into_iter()
        .filter(|s| !granted.iter().any(|g| g == s))
        .collect()
}

/// the page the person types the code on: the platform's own flags, so the consent screen names all of it.
pub(crate) fn page_url(page: &str, p: Platform) -> String {
    match p {
        Platform::Twitch => format!("{page}?ask=mod,whispers"),
        Platform::Kick => format!("{page}?ask=mod"),
        Platform::Youtube => page.to_string(),
    }
}

/// start the pairing for the full login.
pub(crate) fn start(t: &dyn Transport, base: &str, p: Platform) -> Result<Pair, String> {
    match p {
        Platform::Twitch => hsauth::pair_start_tools(t, base, true, &crate::devtools::tool_ids()),
        _ => hsauth::pair_start(t, base, Some(p), false),
    }
}

/// one permission flow at a time: a second feature waits, then looks at what the login holds.
static ASKING: Mutex<()> = Mutex::new(());

pub(crate) fn one_at_a_time() -> MutexGuard<'static, ()> {
    ASKING.lock().unwrap_or_else(|e| e.into_inner())
}

/// a platform is asked once per run: whatever came of it (yes, no, a code that ran out) a feature that still
/// lacks the permission says how to allow it, and never opens the page again by itself.
static ASKED_TWITCH: AtomicBool = AtomicBool::new(false);
static ASKED_KICK: AtomicBool = AtomicBool::new(false);

fn asked(p: Platform) -> &'static AtomicBool {
    match p {
        Platform::Kick => &ASKED_KICK,
        _ => &ASKED_TWITCH,
    }
}

/// the outside world of an ask, so a test runs it with a fake platform and no clock.
pub(crate) struct Env<'a> {
    pub t: &'a dyn Transport,
    pub base: &'a str,
    pub net: &'a dyn Net,
    pub sleep: &'a mut dyn FnMut(Duration),
    pub open: &'a dyn Fn(&str),
}

/// ask for the full union, once, if `still_missing` says a feature still lacks a permission. Ok = the login is
/// asked about and replaced, or nothing was lacking; the caller looks again at what it holds. Err = it stays as it
/// was: empty when it was already asked this run, someone else's login (ended again) or a "no"; else the reason.
pub(crate) fn ask_with(
    env: &mut Env,
    guard: &AtomicBool,
    src: &Source,
    still_missing: &dyn Fn() -> bool,
    line: impl FnOnce(&str, &str) -> String,
    say: impl FnOnce(String),
) -> Result<(), String> {
    let p = src.platform();
    // another ask may have been given it while this one waited
    let _one = one_at_a_time();
    if !still_missing() {
        return Ok(());
    }
    if guard.load(Ordering::SeqCst) {
        return Err(String::new());
    }
    let pair = start(env.t, env.base, p)?;
    guard.store(true, Ordering::SeqCst);
    let url = page_url(&pair.url, p);
    say(line(&url, &pair.user_code));
    (env.open)(&url);
    let got = platlogin::wait(
        pair.interval,
        pair.expires_in,
        || match grant::poll(env.t, env.base, &pair.device_code, p) {
            grant::Wait::Pending => Step::Pending,
            grant::Wait::SlowDown => Step::SlowDown,
            grant::Wait::Granted(g) => Step::Done(g),
            grant::Wait::Failed(e) => Step::Failed(e),
        },
        &mut *env.sleep,
    )?;
    // whoever types the code first hands over their own login: only this person's is kept
    if got.held.user != src.user().to_lowercase() {
        match p {
            Platform::Kick => grant::revoke_kick(env.net, &got.held),
            _ => grant::revoke_twitch(env.net, &got.held),
        };
        return Err(String::new());
    }
    src.adopt(got.held).map_err(|e| e.to_string())
}

/// [`ask_with`] against the real heatsync.org, twitch and kick, and this run's one ask. a test never asks: it
/// answers "no" at once, so what a feature says to a login that lacks a permission is what is tested.
pub(crate) fn ask(
    src: &Source,
    still_missing: &dyn Fn() -> bool,
    line: impl FnOnce(&str, &str) -> String,
    say: impl FnOnce(String),
) -> Result<(), String> {
    if cfg!(test) {
        let _ = still_missing;
        return Err(String::new());
    }
    let base = hsauth::base_url()?;
    let mut env = Env {
        t: &hsauth::UreqTransport,
        base: &base,
        net: &grant::Live,
        sleep: &mut std::thread::sleep,
        open: &crate::cli::open_browser,
    };
    ask_with(
        &mut env,
        asked(src.platform()),
        src,
        still_missing,
        line,
        say,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grant::tests::FakeNet;
    use crate::hsauth::testkit::Fake;
    use serde_json::json;
    use std::sync::Arc;

    fn granted(s: &[&str]) -> Vec<String> {
        s.iter().map(|x| x.to_string()).collect()
    }

    // the server's own list for a device login that asked for everything (twitch-scopes.ts, TWITCH_DEVICE_ALL_SCOPES)
    #[test]
    fn the_twitch_union_is_every_permission_the_terminal_uses_once() {
        let all = twitch();
        assert_eq!(
            all.join(" "),
            "chat:read chat:edit user:read:emotes \
             moderator:manage:banned_users moderator:manage:chat_messages user:read:moderated_channels \
             user:manage:whispers user:read:follows \
             moderator:manage:chat_settings moderator:read:shield_mode moderator:manage:shield_mode \
             moderator:manage:announcements channel:manage:polls channel:manage:predictions \
             channel:manage:vips channel:manage:moderators moderator:read:blocked_terms \
             moderator:manage:blocked_terms moderator:manage:shoutouts channel:manage:raids"
        );
        let mut sorted = all.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), all.len(), "a scope twice");
        assert_eq!(
            kick().join(" "),
            "user:read channel:read chat:write moderation:ban moderation:chat_message:manage"
        );
        assert!(of(Platform::Youtube).is_empty());
    }

    #[test]
    fn what_is_missing_is_the_union_less_what_is_held() {
        assert_eq!(twitch().len(), 20);
        let full: Vec<String> = twitch().iter().map(|s| s.to_string()).collect();
        assert!(missing(Platform::Twitch, &full).is_empty());
        let old = granted(&["chat:read", "chat:edit", "user:read:emotes"]);
        assert_eq!(missing(Platform::Twitch, &old).len(), 17);
        // the older read-only whispers grant is not the send one
        let m = missing(Platform::Twitch, &granted(&["user:read:whispers"]));
        assert!(m.contains(&WHISPERS));
        assert_eq!(missing(Platform::Kick, &granted(&["user:read"])).len(), 4);
    }

    #[test]
    fn one_page_asks_for_all_of_it_on_each_platform() {
        let page = "https://h.test/cli";
        assert_eq!(
            page_url(page, Platform::Twitch),
            "https://h.test/cli?ask=mod,whispers"
        );
        assert_eq!(page_url(page, Platform::Kick), "https://h.test/cli?ask=mod");
    }

    #[test]
    fn the_start_names_follows_and_every_tool_on_twitch_and_nothing_extra_on_kick() {
        let f = Fake::new(vec![
            Ok((
                200,
                json!({"device_code":"d","user_code":"U","interval":3,"expires_in":600}),
            )),
            Ok((
                200,
                json!({"device_code":"d","user_code":"U","interval":3,"expires_in":600}),
            )),
        ]);
        start(f.as_ref(), "https://h.test", Platform::Twitch).unwrap();
        start(f.as_ref(), "https://h.test", Platform::Kick).unwrap();
        let seen = f.seen.lock().unwrap();
        let tw = seen[0].3.clone().unwrap();
        assert_eq!(tw["grant"], "twitch");
        assert_eq!(tw["follows"], true);
        assert_eq!(tw["tools"].as_array().unwrap().len(), 10);
        let kk = seen[1].3.clone().unwrap();
        assert_eq!(kk["grant"], "kick");
        assert_eq!(kk.get("tools"), None);
        assert_eq!(kk.get("follows"), None);
    }

    fn who(name: &str) -> serde_json::Value {
        json!({"status":"grant","grant":{
            "platform":"twitch","login":name,"access_token":"NEW","refresh_token":"NEW-R",
            "expires_in":3600,"user_id":"7"}})
    }

    fn twitch_src(net: &Arc<FakeNet>) -> Arc<Source> {
        Source::new(
            Platform::Twitch,
            grant::plain("amy", "OLD"),
            net.clone(),
            None,
        )
    }

    fn asking(
        f: &Arc<Fake>,
        net: &FakeNet,
        guard: &AtomicBool,
        src: &Source,
        missing: &dyn Fn() -> bool,
        said: &mut Vec<String>,
    ) -> Result<(), String> {
        let mut env = Env {
            t: f.as_ref(),
            base: "https://h.test",
            net,
            sleep: &mut |_| {},
            open: &|_| {},
        };
        ask_with(
            &mut env,
            guard,
            src,
            missing,
            |url, code| format!("{code} {url}"),
            |t| said.push(t),
        )
    }

    fn start_ok() -> Result<(u16, serde_json::Value), String> {
        Ok((
            200,
            json!({"device_code":"d","user_code":"WXYZ","interval":1,"expires_in":60}),
        ))
    }

    // an old token missing permissions: one ask carries the union, the yes replaces the login, and a second
    // feature that finds the same gap (or the same one again) is not asked
    #[test]
    fn an_old_login_is_asked_exactly_once_with_the_full_union() {
        let net = Arc::new(FakeNet::default());
        let src = twitch_src(&net);
        let f = Fake::new(vec![start_ok(), Ok((200, who("amy")))]);
        let guard = AtomicBool::new(false);
        let held = AtomicBool::new(false);
        let lacks = || !held.load(Ordering::SeqCst);
        let mut said = vec![];
        asking(&f, &net, &guard, &src, &lacks, &mut said).unwrap();
        assert_eq!(said, ["WXYZ https://h.test/cli?ask=mod,whispers"]);
        assert_eq!(src.creds(), ("amy".into(), "NEW".into()), "replaced");
        let starts = |f: &Fake| {
            f.seen
                .lock()
                .unwrap()
                .iter()
                .filter(|s| s.1.ends_with("/pair/start"))
                .count()
        };
        assert_eq!(starts(&f), 1);
        // the login now holds what was lacking: a later feature asks nothing
        held.store(true, Ordering::SeqCst);
        asking(&f, &net, &guard, &src, &lacks, &mut said).unwrap();
        assert_eq!(starts(&f), 1);
        assert_eq!(said.len(), 1);
    }

    #[test]
    fn a_no_is_not_asked_again_this_run() {
        let net = Arc::new(FakeNet::default());
        let src = twitch_src(&net);
        // the code runs out: nobody approved it
        let f = Fake::new(vec![start_ok(), Ok((410, json!({})))]);
        let guard = AtomicBool::new(false);
        let lacks = || true;
        let mut said = vec![];
        let first = asking(&f, &net, &guard, &src, &lacks, &mut said);
        assert!(first.is_err());
        assert_eq!(src.creds().1, "OLD", "the login it had is untouched");
        let again = asking(&f, &net, &guard, &src, &lacks, &mut said);
        assert_eq!(again, Err(String::new()));
        assert_eq!(said.len(), 1, "the page was shown once");
        let starts = f
            .seen
            .lock()
            .unwrap()
            .iter()
            .filter(|s| s.1.ends_with("/pair/start"))
            .count();
        assert_eq!(starts, 1);
    }

    #[test]
    fn a_login_that_holds_what_is_needed_is_never_asked() {
        let net = Arc::new(FakeNet::default());
        let src = twitch_src(&net);
        let f = Fake::new(vec![]);
        let guard = AtomicBool::new(false);
        let mut said = vec![];
        asking(&f, &net, &guard, &src, &|| false, &mut said).unwrap();
        assert!(f.seen.lock().unwrap().is_empty());
        assert!(!guard.load(Ordering::SeqCst));
    }

    #[test]
    fn someone_elses_login_is_ended_and_nothing_is_kept() {
        let net = Arc::new(FakeNet::default());
        net.revokes.lock().unwrap().push(true);
        net.refreshes
            .lock()
            .unwrap()
            .push(crate::grant::tests::fresh("A2"));
        net.checks.lock().unwrap().push(crate::grant::Check::Valid {
            login: "bob".into(),
            client_id: "CID".into(),
            user_id: "9".into(),
            scopes: Vec::new(),
        });
        let src = twitch_src(&net);
        let f = Fake::new(vec![start_ok(), Ok((200, who("bob")))]);
        let guard = AtomicBool::new(false);
        let mut said = vec![];
        let r = asking(&f, &net, &guard, &src, &|| true, &mut said);
        assert_eq!(r, Err(String::new()));
        assert_eq!(src.creds().1, "OLD");
        assert!(net
            .calls
            .lock()
            .unwrap()
            .iter()
            .any(|c| c.starts_with("revoke ")));
    }

    #[test]
    fn kick_asks_the_same_way_with_its_own_flags() {
        let net = Arc::new(FakeNet::default());
        let src = Source::new(
            Platform::Kick,
            grant::plain("amy", "OLDK"),
            net.clone(),
            None,
        );
        let kick_who = json!({"status":"grant","grant":{
            "platform":"kick","login":"amy","access_token":"NEWK","refresh_token":"NEWK-R",
            "expires_in":3600,"user_id":"7"}});
        let f = Fake::new(vec![start_ok(), Ok((200, kick_who))]);
        let guard = AtomicBool::new(false);
        let mut said = vec![];
        asking(&f, &net, &guard, &src, &|| true, &mut said).unwrap();
        assert_eq!(said, ["WXYZ https://h.test/cli?ask=mod"]);
        assert_eq!(src.creds().1, "NEWK");
        let body = f.seen.lock().unwrap()[0].3.clone().unwrap();
        assert_eq!(body["grant"], "kick");
    }
}
