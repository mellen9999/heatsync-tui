//! your mutes on your heatsync account (`/api/cli/mutes`, the same list the desktop app and the site
//! keep): read once at startup and folded into the local list, and every `/mute` and `/unmute` made
//! here filed there while you are logged in. logged out, or offline, the local file is the whole truth.
//! your no-pings (`/api/cli/ping-ignores`) ride the same worker and the same rules, and an older
//! server without them is not an error. the account never takes anything away from the local list, and a change that cannot be filed is
//! said once and stays in the local list. the account's blocks are read at startup the same way, and a
//! `/block` or `/unblock` made here is filed there too (looked up by name on its platform: a youtube name or
//! a person heatsync cannot find stays blocked on this machine only, and says so). a mute, no-ping or block
//! made with no login is noted (`outbox`) and filed on the account at the next start that has one, ahead of
//! reading the account's lists.

use crate::app::App;
use crate::hsauth::{self, Client};
use heatsync_core::i18n::trf;
use heatsync_core::people;
use std::collections::HashSet;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::OnceLock;
use std::time::Duration;

/// what a sync thread tells the app.
pub(crate) enum Msg {
    /// the account's mutes, to fold in.
    Pulled(Vec<(String, Option<i64>)>),
    /// the account's blocked people, to fold in.
    PulledBlocks(Vec<String>),
    /// the account's no-pings people, to fold in.
    PulledNoPings(Vec<String>),
    /// the account's synced settings the terminal has an equal of, by config key.
    PulledSettings(Vec<(&'static str, crate::acctset::Pick)>),
    /// the account's settings read again while running: only what it moved is taken in.
    MovedSettings(Vec<(&'static str, crate::acctset::Pick)>),
    /// the filter rules the account holds, as text (`rulesync` takes them in).
    PulledRules(String),
    /// the quick ban reasons the account holds, as text (`banreason` takes them in).
    PulledReasons(String),
    /// the emotes the account pinned (its whole copy, every pull): taken in by `shelf::pulled`.
    PulledFavorites(Vec<heatsync_core::favorites::Fav>),
    /// the account answered and has never set a list: what this machine holds goes up.
    FavoritesUnset,
    /// this machine's list after a change was filed on the account: the account's own list taken in, the change made
    /// on it, and its copy written back.
    Favs(heatsync_core::favorites::Favorites),
    /// the channels whose event lines the account hides (its whole setting, every pull).
    PulledEventChannels(heatsync_core::followevents::Channels),
    /// the people whose name paint the account hides (its whole list, every pull).
    PulledPaints(Vec<String>),
    /// the account would not take a hidden paint: it is kept on this machine instead.
    PaintHereOnly(String),
    /// the account would not take a pin (`true`) or an unpin (`false`) of this emote (none: a use that moved its copy),
    /// and why.
    PinFailed(Option<(heatsync_core::emote::Emote, bool)>, String),
    /// words for the status line.
    Said(String),
    /// the saved login is dead.
    LoggedOut,
}

pub(crate) type Pipe = (Sender<Msg>, Receiver<Msg>);

pub(crate) fn pipe() -> Pipe {
    channel()
}

/// a change to file.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Op {
    Add(String, Option<i64>),
    Remove(String),
    /// no pings from this `platform:login`, and its undoing.
    PingOff(String),
    PingOn(String),
    /// a block of this `platform:login` filed on the account, and its lifting.
    Block(String),
    Unblock(String),
}

/// tries per change before it is said.
const TRIES: u32 = 3;

fn wait(n: u32) -> Duration {
    if cfg!(test) {
        Duration::ZERO
    } else {
        Duration::from_secs(u64::from(n) * 2)
    }
}

type Job = (Client, Op, Sender<Msg>);

/// one worker files the changes in the order they were made (an unmute racing the mute before it would
/// leave the account wrong, and the next start would mute them again).
fn queue() -> &'static Sender<Job> {
    static Q: OnceLock<Sender<Job>> = OnceLock::new();
    Q.get_or_init(|| {
        let (tx, rx) = channel::<Job>();
        std::thread::spawn(move || {
            while let Ok((client, op, out)) = rx.recv() {
                // one change that blows up must not stop the ones behind it
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    file(&client, &op, &out, &mut crate::outbox::note)
                }));
            }
        });
        tx
    })
}

fn file(client: &Client, op: &Op, out: &Sender<Msg>, keep: &mut dyn FnMut(Op)) {
    let mut tries = 0;
    loop {
        let r = match op {
            Op::Add(k, until) => client.set_mute(k, *until),
            Op::Remove(k) => client.del_mute(k),
            Op::PingOff(k) => client.set_noping(k),
            Op::PingOn(k) => client.del_noping(k),
            Op::Block(k) => client.set_block(k, true),
            Op::Unblock(k) => client.set_block(k, false),
        };
        match r {
            Ok(()) => return,
            Err((retry, why)) => {
                tries += 1;
                if !retry || tries >= TRIES {
                    // a change the account could not take now is not forgotten: the next logged-in start files it
                    // again. one it refused for good (not a hiccup, not a dead login) never will take it.
                    if retry || hsauth::is_logged_out(&why) {
                        keep(op.clone());
                    }
                    say_failed(client, op, &why, out);
                    return;
                }
                std::thread::sleep(wait(tries));
            }
        }
    }
}

/// the `platform:login` a change is about.
fn key_of(op: &Op) -> &str {
    let (Op::Add(k, _)
    | Op::Remove(k)
    | Op::PingOff(k)
    | Op::PingOn(k)
    | Op::Block(k)
    | Op::Unblock(k)) = op;
    k
}

fn say_failed(client: &Client, op: &Op, why: &str, out: &Sender<Msg>) {
    let k = key_of(op);
    if hsauth::is_logged_out(why) {
        client.forget();
        let _ = out.send(Msg::LoggedOut);
    }
    let _ = out.send(Msg::Said(trf(
        "people.sync_failed",
        &[("name", k), ("why", why)],
    )));
}

/// at startup, when logged in: read the account's mutes and blocks. offline or logged out, the saved
/// lists apply.
pub(crate) fn pull(app: &App) {
    if app.hs.is_some() {
        pull_owing(app, crate::outbox::take());
    }
}

/// what the account has not been told yet, as the sets of names a pulled list must not bring back: a
/// mute or no-ping lifted while there was no login is lifted for good, whatever the account still holds.
fn lifted(owed: &[Op]) -> Lifted {
    let mut l = Lifted::default();
    for op in owed {
        match op {
            Op::Remove(k) => l.mutes.insert(k.clone()),
            Op::PingOn(k) => l.pings.insert(k.clone()),
            Op::Unblock(k) => l.blocks.insert(k.clone()),
            _ => false,
        };
    }
    l
}

/// the names whose mute, no-ping or block was lifted with no login: a pulled list must not bring them back.
#[derive(Default)]
struct Lifted {
    mutes: HashSet<String>,
    pings: HashSet<String>,
    blocks: HashSet<String>,
}

/// `pull`, after filing `owed` (changes made with no login) in order through the same worker as every
/// later change, so nothing made since can be overtaken.
fn pull_owing(app: &App, owed: Vec<Op>) {
    pull_with(app, owed, false)
}

/// the same reads while running (the socket came back after a drop): nothing is owed, and the account's
/// settings take in only what it moved, so a toggle made here since stays.
pub(crate) fn repull(app: &App) {
    if app.hs.is_some() {
        pull_with(app, Vec::new(), true)
    }
}

/// the account's settings alone, read again (`site-settings:patch`): only what it moved is taken in.
pub(crate) fn pull_settings(app: &App) {
    let Some(client) = app.hs.clone() else { return };
    let out = app.sync.0.clone();
    std::thread::spawn(move || match client.settings() {
        Ok((set, favs, rules, paints, reasons, hidden)) => {
            if !set.is_empty() {
                let _ = out.send(Msg::MovedSettings(set));
            }
            let _ = out.send(favs.map_or(Msg::FavoritesUnset, Msg::PulledFavorites));
            // an account that holds none shows every line: the last list is not kept over it
            let _ = out.send(Msg::PulledEventChannels(hidden.unwrap_or_default()));
            if let Some(p) = paints {
                let _ = out.send(Msg::PulledPaints(p));
            }
            if let Some(r) = rules {
                let _ = out.send(Msg::PulledRules(r));
            }
            if let Some(r) = reasons {
                let _ = out.send(Msg::PulledReasons(r));
            }
        }
        Err(why) if hsauth::is_logged_out(&why) => {
            client.forget();
            let _ = out.send(Msg::LoggedOut);
        }
        _ => {}
    });
}

/// `pull_owing`, and `live`: read again while running, so the settings are the moved-only kind.
fn pull_with(app: &App, owed: Vec<Op>, live: bool) {
    let Some(client) = app.hs.clone() else { return };
    let out = app.sync.0.clone();
    let lift = lifted(&owed);
    let now = crate::clock::now_ms();
    for op in owed {
        // a mute that ran out while nobody was logged in has nothing left to say
        if matches!(op, Op::Add(_, Some(u)) if u <= now) {
            continue;
        }
        let _ = queue().send((client.clone(), op, out.clone()));
    }
    std::thread::spawn(move || {
        let fail = |why: String| {
            if hsauth::is_logged_out(&why) {
                client.forget();
                let _ = out.send(Msg::LoggedOut);
            }
            let _ = out.send(Msg::Said(trf("people.sync_pull_failed", &[("why", &why)])));
        };
        match client.mutes() {
            Ok(mut m) => {
                m.retain(|(k, _)| !lift.mutes.contains(k));
                let _ = out.send(Msg::Pulled(m));
            }
            Err(why) => return fail(why),
        }
        match client.blocks() {
            Ok(mut b) => {
                b.retain(|k| !lift.blocks.contains(k));
                let _ = out.send(Msg::PulledBlocks(b));
            }
            Err(why) => return fail(why),
        }
        // no-pings: quiet on anything but a dead login (an older server has none, and a hiccup is
        // not worth a line: the local list is the truth either way)
        match client.nopings() {
            Ok(mut n) => {
                n.retain(|k| !lift.pings.contains(k));
                let _ = out.send(Msg::PulledNoPings(n));
            }
            Err(why) if hsauth::is_logged_out(&why) => {
                client.forget();
                let _ = out.send(Msg::LoggedOut);
            }
            Err(_) => {}
        }
        // the account's settings: same rules, an older server has none and says nothing about it
        match client.settings() {
            Ok((set, favs, rules, paints, reasons, hidden)) => {
                if !set.is_empty() {
                    let _ = out.send(if live {
                        Msg::MovedSettings(set)
                    } else {
                        Msg::PulledSettings(set)
                    });
                }
                let _ = out.send(favs.map_or(Msg::FavoritesUnset, Msg::PulledFavorites));
                let _ = out.send(Msg::PulledEventChannels(hidden.unwrap_or_default()));
                if let Some(p) = paints {
                    let _ = out.send(Msg::PulledPaints(p));
                }
                if let Some(r) = rules {
                    let _ = out.send(Msg::PulledRules(r));
                }
                if let Some(r) = reasons {
                    let _ = out.send(Msg::PulledReasons(r));
                }
            }
            Err(why) if hsauth::is_logged_out(&why) => {
                client.forget();
                let _ = out.send(Msg::LoggedOut);
            }
            _ => {}
        }
    });
}

/// a mute or unmute made here goes to the account too, if it is logged in and the server takes the name.
pub(crate) fn push(app: &App, op: Op) {
    if !people::syncable(key_of(&op)) {
        return;
    }
    match app.hs.clone() {
        Some(client) => {
            let _ = queue().send((client, op, app.sync.0.clone()));
        }
        // no login: the account hears of it at the next start that has one
        None if matches!(app.feed, crate::app::Feed::Live { .. }) => crate::outbox::note(op),
        None => {}
    }
}

/// a mute another device made, lifted or cleared, pushed over the socket: applied to the local list
/// without filing it back. only a logged-in socket carries these, so a logged-out run never sees one.
pub(crate) fn pushed(app: &mut App, m: people::Push) {
    use people::Push;
    let now = crate::clock::now_ms();
    let moved = match m {
        Push::Added(k, until) => until.is_none_or(|u| u > now) && app.people.mute(&k, until),
        Push::Removed(k) => app.people.unmute(&k),
        Push::Cleared => app.people.clear_mutes(),
        Push::PingOff(k) => app.people.noping(&k),
        Push::PingOn(k) => app.people.ping(&k),
    };
    if moved {
        crate::people::changed(app);
    }
}

/// what the sync threads said, taken in by the main loop.
pub(crate) fn drain(app: &mut App) {
    while let Ok(m) = app.sync.1.try_recv() {
        match m {
            Msg::Pulled(m) => {
                if app.people.merge_mutes(m, crate::clock::now_ms()) > 0 {
                    crate::people::changed(app);
                }
            }
            Msg::PulledBlocks(b) => {
                if app.people.merge_blocks(b) > 0 {
                    crate::people::changed(app);
                }
            }
            Msg::PulledNoPings(n) => {
                if app.people.merge_nopings(n) > 0 {
                    crate::people::changed(app);
                }
            }
            Msg::PulledSettings(set) => crate::acctset::apply(app, set),
            Msg::MovedSettings(set) => {
                let set = crate::acctset::moved(&app.special.acct, set);
                crate::acctset::apply(app, set);
            }
            Msg::PulledFavorites(list) => crate::shelf::pulled(app, list),
            Msg::FavoritesUnset => crate::shelf::unset(app),
            Msg::Favs(favs) => crate::shelf::settled(app, favs),
            Msg::PulledEventChannels(c) => crate::eventhide::account_list(app, c),
            Msg::PulledPaints(list) => app.acct_paints = list.into_iter().collect(),
            Msg::PaintHereOnly(id) => {
                if app.hidden_paints.len() < crate::config::HIDDEN_PAINTS_MAX {
                    app.hidden_paints.insert(id);
                    crate::save_state(app);
                }
            }
            Msg::PulledRules(text) => crate::rulesync::pulled(app, text),
            Msg::PulledReasons(text) => crate::banreason::pulled(app, text),
            Msg::PinFailed(op, why) => crate::shelf::failed(app, op, &why),
            Msg::Said(s) => app.status = Some(s),
            Msg::LoggedOut => app.hs = None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hsauth::testkit::{client, Fake};
    use heatsync_core::slash::{parse, Cmd};
    use serde_json::json;
    use std::time::Instant;

    fn run(app: &mut App, line: &str) {
        let Cmd::People(c) = parse(line) else {
            panic!("{line}")
        };
        crate::people::run(app, c);
    }

    /// the main loop's drain, until `done`.
    fn until(app: &mut App, done: impl Fn(&App) -> bool) {
        let t = Instant::now();
        while !done(app) {
            drain(app);
            assert!(t.elapsed() < Duration::from_secs(5), "never settled");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn logged_in_a_mute_and_an_unmute_go_to_the_account_in_order() {
        let ok = || Ok((200, json!({"ok": true})));
        let f = Fake::new(vec![ok(), ok(), ok()]);
        let mut a = crate::special::tests::app();
        a.hs = Some(client(&f));
        run(&mut a, "/mute bob 10m");
        run(&mut a, "/unmute bob");
        let t = Instant::now();
        while f.seen.lock().unwrap().len() < 3 {
            assert!(t.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(2));
        }
        let seen = f.seen.lock().unwrap();
        assert_eq!(seen[0].0, "POST");
        assert_eq!(seen[0].1, "https://h.test/api/cli/mutes");
        let body = seen[0].3.clone().unwrap();
        assert_eq!(body["username"], "bob");
        assert_eq!(body["platform"], "twitch");
        assert!(body["expires_at"]
            .as_str()
            .is_some_and(|s| s.ends_with('Z')));
        assert_eq!(seen[1].0, "DELETE");
        assert_eq!(
            seen[1].1,
            "https://h.test/api/cli/mutes/bob?platform=twitch"
        );
        assert_eq!(
            seen[2].1, "https://h.test/api/cli/mutes/bob",
            "and the bare name the account may hold"
        );
        assert_eq!(seen[0].2.as_deref(), Some("hscli_SECRET"));
    }

    #[test]
    fn logged_out_nothing_is_sent_and_the_local_list_is_the_truth() {
        let mut a = crate::special::tests::app();
        run(&mut a, "/mute bob");
        assert!(a.people.muted("twitch:bob", crate::clock::now_ms()));
        assert!(a.status.as_deref().is_some_and(|s| s.contains("muted")));
    }

    #[test]
    fn a_name_the_server_would_refuse_stays_local() {
        let f = Fake::new(vec![]);
        let mut a = crate::special::tests::app();
        a.hs = Some(client(&f));
        run(&mut a, "/mute bob.x");
        std::thread::sleep(Duration::from_millis(50));
        assert!(f.seen.lock().unwrap().is_empty());
        assert!(a.people.muted("twitch:bob.x", crate::clock::now_ms()));
    }

    #[test]
    fn a_refused_or_unreachable_filing_is_said_and_the_local_mute_stays() {
        let f = Fake::new(vec![
            Err("offline".into()),
            Err("offline".into()),
            Err("offline".into()),
        ]);
        let mut a = crate::special::tests::app();
        a.hs = Some(client(&f));
        run(&mut a, "/mute bob");
        until(&mut a, |a| {
            a.status
                .as_deref()
                .is_some_and(|s| s.contains("heatsync account"))
        });
        assert_eq!(f.seen.lock().unwrap().len(), 3, "tried three times");
        assert!(
            a.people.muted("twitch:bob", crate::clock::now_ms()),
            "never lost"
        );
        // a refusal that will not change is not tried again
        let f = Fake::new(vec![Ok((400, json!({"error": "invalid"})))]);
        let mut a = crate::special::tests::app();
        a.hs = Some(client(&f));
        run(&mut a, "/mute amy");
        until(&mut a, |a| {
            a.status
                .as_deref()
                .is_some_and(|s| s.contains("heatsync account"))
        });
        assert_eq!(f.seen.lock().unwrap().len(), 1);
    }

    #[test]
    fn the_accounts_mutes_are_folded_in_at_startup_and_nothing_local_goes() {
        let f = Fake::new(vec![
            Ok((
                200,
                json!({"mutes": [{"username": "Bob", "platform": "kick", "expires_at": null}]}),
            )),
            Ok((200, json!({"blocked_users": []}))),
            Ok((200, json!({"ignores": []}))),
        ]);
        let mut a = crate::special::tests::app();
        a.hs = Some(client(&f));
        a.people.mute("twitch:mine", None);
        pull_owing(&a, Vec::new());
        until(&mut a, |a| a.people.muted("kick:bob", 0));
        assert!(a.people.muted("twitch:mine", 0));
    }

    #[test]
    fn the_accounts_blocks_are_folded_in_and_nothing_local_goes() {
        let f = Fake::new(vec![
            Ok((200, json!({"mutes": []}))),
            Ok((
                200,
                json!({"blocked_users": [{"id": "1", "username": "Troll", "platform": "kick"}]}),
            )),
            Ok((200, json!({"ignores": []}))),
        ]);
        let mut a = crate::special::tests::app();
        a.hs = Some(client(&f));
        a.people.block("twitch:mine");
        pull_owing(&a, Vec::new());
        until(&mut a, |a| a.people.blocked("kick:troll"));
        assert!(a.people.blocked("twitch:mine"));
        assert_eq!(f.seen.lock().unwrap()[1].1, "https://h.test/api/cli/blocks");
    }

    #[test]
    fn an_older_server_has_no_blocks_and_that_is_not_an_error_line() {
        for st in [404, 403] {
            let f = Fake::new(vec![
                Ok((200, json!({"mutes": []}))),
                Ok((st, json!({"error": "nope"}))),
                Ok((st, json!({"error": "nope"}))),
            ]);
            let mut a = crate::special::tests::app();
            a.hs = Some(client(&f));
            pull_owing(&a, Vec::new());
            let t = Instant::now();
            while f.seen.lock().unwrap().len() < 3 {
                assert!(t.elapsed() < Duration::from_secs(5));
                std::thread::sleep(Duration::from_millis(2));
            }
            std::thread::sleep(Duration::from_millis(50));
            drain(&mut a);
            assert!(a.status.is_none(), "{st}: {:?}", a.status);
            assert!(a.people.blocks().is_empty() && a.people.nopings().is_empty());
        }
    }

    fn wait_for(f: &std::sync::Arc<Fake>, n: usize) {
        let t = Instant::now();
        while f.seen.lock().unwrap().len() < n {
            assert!(t.elapsed() < Duration::from_secs(5), "never filed");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn logged_in_a_noping_and_its_undoing_go_to_the_account_in_order() {
        let ok = || {
            Ok((
                200,
                json!({"ok": true, "username": "bob", "platform": "twitch"}),
            ))
        };
        let f = Fake::new(vec![ok(), ok()]);
        let mut a = crate::special::tests::app();
        a.hs = Some(client(&f));
        run(&mut a, "/nopings bob");
        run(&mut a, "/nopings bob");
        run(&mut a, "/pings bob");
        wait_for(&f, 2);
        std::thread::sleep(Duration::from_millis(50));
        let seen = f.seen.lock().unwrap();
        assert_eq!(
            seen.len(),
            2,
            "a second /nopings of the same person files nothing"
        );
        assert_eq!(
            (seen[0].0.as_str(), seen[0].1.as_str()),
            ("POST", "https://h.test/api/cli/ping-ignores")
        );
        assert_eq!(
            seen[0].3.clone().unwrap(),
            json!({"username": "bob", "platform": "twitch"})
        );
        assert_eq!(seen[1].0, "DELETE");
        assert_eq!(
            seen[1].1,
            "https://h.test/api/cli/ping-ignores/bob?platform=twitch"
        );
        assert_eq!(seen[0].2.as_deref(), Some("hscli_SECRET"));
    }

    #[test]
    fn logged_out_a_noping_is_local_and_a_name_the_server_would_refuse_stays_local() {
        let mut a = crate::special::tests::app();
        run(&mut a, "/nopings bob");
        assert!(a.people.is_noping(heatsync_core::Platform::Twitch, "bob"));
        let f = Fake::new(vec![]);
        a.hs = Some(client(&f));
        run(&mut a, "/nopings bob.x");
        std::thread::sleep(Duration::from_millis(50));
        assert!(f.seen.lock().unwrap().is_empty());
        assert!(a.people.is_noping(heatsync_core::Platform::Twitch, "bob.x"));
    }

    #[test]
    fn a_full_account_list_is_said_and_the_local_noping_stays() {
        let f = Fake::new(vec![Ok((
            409,
            json!({"error": "your no-pings list is full", "error_code": "list_full"}),
        ))]);
        let mut a = crate::special::tests::app();
        a.hs = Some(client(&f));
        run(&mut a, "/nopings bob");
        until(&mut a, |a| {
            a.status
                .as_deref()
                .is_some_and(|s| s.contains("heatsync account"))
        });
        assert_eq!(f.seen.lock().unwrap().len(), 1, "a refusal is not retried");
        assert!(a.people.is_noping(heatsync_core::Platform::Twitch, "bob"));
    }

    #[test]
    fn the_accounts_nopings_are_folded_in_at_startup_and_nothing_local_goes() {
        let f = Fake::new(vec![
            Ok((200, json!({"mutes": []}))),
            Ok((200, json!({"blocked_users": []}))),
            Ok((
                200,
                json!({"ignores": [{"username": "Bob", "platform": "kick"}]}),
            )),
        ]);
        let mut a = crate::special::tests::app();
        a.hs = Some(client(&f));
        a.people.noping("twitch:mine");
        pull_owing(&a, Vec::new());
        until(&mut a, |a| {
            a.people.is_noping(heatsync_core::Platform::Kick, "bob")
        });
        assert!(a.people.is_noping(heatsync_core::Platform::Twitch, "mine"));
        assert_eq!(
            f.seen.lock().unwrap()[2].1,
            "https://h.test/api/cli/ping-ignores"
        );
    }

    #[test]
    fn a_noping_pushed_from_another_device_lands_and_is_not_filed_back() {
        use heatsync_core::people::Push;
        use heatsync_core::Platform;
        let f = Fake::new(vec![]);
        let mut a = crate::special::tests::app();
        a.hs = Some(client(&f));
        pushed(&mut a, Push::PingOff("kick:bob".into()));
        assert!(a.people.is_noping(Platform::Kick, "bob"));
        pushed(&mut a, Push::PingOn("kick:bob".into()));
        assert!(!a.people.is_noping(Platform::Kick, "bob"));
        std::thread::sleep(Duration::from_millis(50));
        assert!(f.seen.lock().unwrap().is_empty(), "nothing sent back");
    }

    #[test]
    fn a_mute_pushed_from_another_device_lands_without_a_restart_and_is_not_filed_back() {
        use heatsync_core::people::Push;
        let f = Fake::new(vec![]);
        let mut a = crate::special::tests::app();
        a.hs = Some(client(&f));
        pushed(&mut a, Push::Added("kick:bob".into(), None));
        assert!(a.people.muted("kick:bob", crate::clock::now_ms()));
        pushed(&mut a, Push::Added("old".into(), Some(1)));
        assert!(
            !a.people.muted("old", 0),
            "one that already ended is nothing"
        );
        pushed(&mut a, Push::Removed("kick:bob".into()));
        assert!(!a.people.muted("kick:bob", crate::clock::now_ms()));
        a.people.mute("x", None);
        a.people.block("keepme");
        pushed(&mut a, Push::Cleared);
        assert!(a.people.mutes().is_empty() && a.people.blocked("keepme"));
        std::thread::sleep(Duration::from_millis(50));
        assert!(f.seen.lock().unwrap().is_empty(), "nothing sent back");
    }

    #[test]
    fn a_failed_pull_is_said_and_changes_nothing() {
        let f = Fake::new(vec![Ok((500, json!({"error": "boom"})))]);
        let mut a = crate::special::tests::app();
        a.hs = Some(client(&f));
        pull_owing(&a, Vec::new());
        until(&mut a, |a| a.status.is_some());
        assert!(a.people.mutes().is_empty());
    }
    /// an account that answers by what is asked, not by the order: the filing worker and the pull
    /// thread call it at the same time.
    struct Account {
        seen: std::sync::Mutex<Vec<(String, String)>>,
    }

    impl hsauth::Transport for Account {
        fn call(
            &self,
            method: &str,
            url: &str,
            _: Option<&str>,
            _: Option<&serde_json::Value>,
        ) -> Result<(u16, serde_json::Value), String> {
            self.seen.lock().unwrap().push((
                method.into(),
                url.trim_start_matches("https://h.test").into(),
            ));
            Ok(match (method, url.trim_start_matches("https://h.test")) {
                ("GET", "/api/cli/mutes") => (
                    200,
                    json!({"mutes": [
                        {"username": "bob", "platform": "twitch", "expires_at": null},
                        {"username": "cy", "platform": "twitch", "expires_at": null}
                    ]}),
                ),
                ("GET", "/api/cli/blocks") => (200, json!({"blocked_users": []})),
                ("GET", "/api/cli/ping-ignores") => (
                    200,
                    json!({"ignores": [{"username": "dee", "platform": "twitch"}]}),
                ),
                _ => (200, json!({"ok": true})),
            })
        }
    }

    #[test]
    fn what_was_changed_with_no_login_is_filed_first_and_the_accounts_list_cannot_undo_it() {
        let acct = std::sync::Arc::new(Account {
            seen: Default::default(),
        });
        let mut a = crate::special::tests::app();
        a.hs = Some(hsauth::Client::new(
            &hsauth::Session::new(
                "hscli_SECRET".into(),
                "https://h.test".into(),
                String::new(),
            ),
            acct.clone(),
        ));
        let now = crate::clock::now_ms();
        let owed = vec![
            // lifted here, still held there
            Op::Remove("twitch:bob".into()),
            Op::PingOn("twitch:dee".into()),
            // made here
            Op::Add("twitch:amy".into(), None),
            Op::PingOff("kick:eve".into()),
            // ran out while there was no login: nothing to say
            Op::Add("twitch:old".into(), Some(now - 1000)),
        ];
        pull_owing(&a, owed);
        until(&mut a, |a| {
            a.people.muted("twitch:cy", crate::clock::now_ms())
        });
        // the account's other mute came in; the one lifted here did not come back
        assert!(!a.people.muted("twitch:bob", crate::clock::now_ms()));
        let t = Instant::now();
        while acct.seen.lock().unwrap().len() < 7 {
            assert!(t.elapsed() < Duration::from_secs(5), "{:?}", acct.seen);
            drain(&mut a);
            std::thread::sleep(Duration::from_millis(2));
        }
        drain(&mut a);
        assert!(!a.people.is_noping(heatsync_core::Platform::Twitch, "dee"));
        let seen = acct.seen.lock().unwrap();
        let filed: Vec<_> = seen.iter().filter(|s| s.0 != "GET").collect();
        assert_eq!(
            filed,
            vec![
                &(
                    "DELETE".to_string(),
                    "/api/cli/mutes/bob?platform=twitch".to_string()
                ),
                &(
                    "DELETE".to_string(),
                    "/api/cli/ping-ignores/dee?platform=twitch".to_string()
                ),
                &("POST".to_string(), "/api/cli/mutes".to_string()),
                &("POST".to_string(), "/api/cli/ping-ignores".to_string()),
            ],
            "in the order they were made, and the ended one never"
        );
    }
    /// one op filed through `file` against `replies`: what it kept for the next start, and what was said.
    fn filed(
        op: &Op,
        replies: Vec<Result<(u16, serde_json::Value), String>>,
    ) -> (Vec<Op>, Vec<Msg>) {
        let f = Fake::new(replies);
        let (tx, rx) = channel();
        let mut kept = Vec::new();
        file(&client(&f), op, &tx, &mut |o| kept.push(o));
        (kept, rx.try_iter().collect())
    }

    #[test]
    fn a_change_the_account_could_not_take_is_kept_for_the_next_start() {
        let op = Op::Remove("twitch:bob".into());
        let down = || Err("offline".to_string());
        // three tries, then it is said and kept, not dropped
        let (kept, said) = filed(&op, vec![down(), down(), down()]);
        assert_eq!(kept, std::slice::from_ref(&op));
        assert!(said.iter().any(|m| matches!(m, Msg::Said(_))));
        // one that went through is not kept
        let (kept, _) = filed(&op, vec![down(), Ok((200, json!({"ok": true})))]);
        assert!(kept.is_empty());
    }

    #[test]
    fn a_change_the_account_refused_for_good_is_not_kept_forever() {
        let op = Op::Add("twitch:bob".into(), None);
        let (kept, said) = filed(&op, vec![Ok((400, json!({"error": "bad name"})))]);
        assert!(
            kept.is_empty(),
            "it would only be refused again at every start"
        );
        assert!(said.iter().any(|m| matches!(m, Msg::Said(_))));
    }

    /// every call the fake saw, as (method, path after the host), once `n` have come.
    fn calls(f: &std::sync::Arc<Fake>, n: usize) -> Vec<(String, String)> {
        let t = Instant::now();
        while f.seen.lock().unwrap().len() < n {
            assert!(t.elapsed() < Duration::from_secs(5), "never called");
            std::thread::sleep(Duration::from_millis(2));
        }
        f.seen
            .lock()
            .unwrap()
            .iter()
            .map(|c| (c.0.clone(), c.1.replace("https://h.test", "")))
            .collect()
    }

    #[test]
    fn logged_in_a_block_and_its_lifting_go_to_the_account_by_the_persons_id() {
        let found = || Ok((200, json!({"heatsync_user_id": "u9"})));
        let ok = || Ok((200, json!({"success": true, "twitch_synced": false})));
        let f = Fake::new(vec![found(), ok(), found(), ok()]);
        let mut a = crate::special::tests::app();
        a.hs = Some(client(&f));
        run(&mut a, "/block bob");
        assert!(a.people.blocked("twitch:bob"), "blocked here at once");
        // a second /block takes it back, on the account too, in that order
        run(&mut a, "/block bob");
        let get = |p: &str| ("GET".to_string(), p.to_string());
        assert_eq!(
            calls(&f, 4),
            [
                get("/api/cli/users/lookup?login=bob&platform=twitch"),
                ("POST".into(), "/api/cli/blocks/u9".into()),
                get("/api/cli/users/lookup?login=bob&platform=twitch"),
                ("DELETE".into(), "/api/cli/blocks/u9".into()),
            ]
        );
    }

    #[test]
    fn a_kick_name_is_looked_up_on_kick_and_one_the_account_already_blocks_is_no_error() {
        let f = Fake::new(vec![
            Ok((200, json!({"heatsync_user_id": "u5"}))),
            Ok((400, json!({"error": "already blocked"}))),
        ]);
        let mut a = crate::special::tests::app();
        a.hs = Some(client(&f));
        crate::people::run_on(
            &mut a,
            heatsync_core::slash::People::Block("Troll".into(), "Troll".into()),
            Some(heatsync_core::Platform::Kick),
        );
        let said = a.status.clone();
        assert_eq!(
            calls(&f, 2)[0].1,
            "/api/cli/users/lookup?login=troll&platform=kick"
        );
        std::thread::sleep(Duration::from_millis(50));
        drain(&mut a);
        assert_eq!(a.status, said, "nothing more to say");
        let (kept, told) = filed(
            &Op::Block("kick:troll".into()),
            vec![
                Ok((200, json!({"heatsync_user_id": "u5"}))),
                Ok((400, json!({"error": "already blocked"}))),
            ],
        );
        assert!(kept.is_empty() && told.is_empty());
    }

    #[test]
    fn a_person_heatsync_cannot_find_stays_blocked_here_and_it_is_said_once() {
        let (kept, told) = filed(
            &Op::Block("twitch:nobody".into()),
            vec![Ok((404, json!({"error": "no twitch user named nobody"})))],
        );
        assert!(kept.is_empty(), "never tried again");
        let [Msg::Said(t)] = told.as_slice() else {
            panic!("one line")
        };
        assert!(t.contains(tr_block_unknown()), "{t}");
        // a youtube name has no lookup at all: nothing is asked
        let f = Fake::new(vec![]);
        let (tx, _rx) = channel();
        file(
            &client(&f),
            &Op::Block("youtube:someone".into()),
            &tx,
            &mut |_| {},
        );
        assert!(f.seen.lock().unwrap().is_empty());
        // no answer at all: tried again, and kept for the next start
        let down = || Err("offline".to_string());
        let (kept, _) = filed(
            &Op::Unblock("twitch:bob".into()),
            vec![down(), down(), down()],
        );
        assert_eq!(kept, [Op::Unblock("twitch:bob".into())]);
    }

    fn tr_block_unknown() -> &'static str {
        heatsync_core::i18n::tr("people.block_unknown")
    }
}
