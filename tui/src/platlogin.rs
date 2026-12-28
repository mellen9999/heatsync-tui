//! `heatsync-tui login twitch|kick` and `logout twitch|kick` — a platform login with no heatsync account.
//! heatsync.org pairs the terminal with the person (a code, approved signed out on any device by signing
//! in with twitch or kick) and hands over the platform's own token once; it lives in
//! ~/.config/heatsync/token at 0600 and this machine posts straight to the platform with it (`grant.rs`).
//! the pairing loop is the same one the heatsync login runs (`wait`).

use std::io::{BufRead, IsTerminal, Write};
use std::time::Duration;

use heatsync_core::i18n::{tr, trf};
use heatsync_core::Platform;

use crate::grant::{self, FileStore, Store};
use crate::hsauth;

/// one look at a pairing: not yet, slow down, the answer, or it failed for good.
pub enum Step<T> {
    Pending,
    SlowDown,
    Done(T),
    Failed(String),
}

/// no code is waited on longer than this, whatever the server says it lives for (a person at a keyboard).
const LONGEST: u64 = 900;

/// ask every `interval` seconds until the person approves, the code runs out, or the server says no.
/// a slow-down answer widens the wait by two seconds (at most 30). the time each ask itself takes counts
/// against the code's life. `sleep` is the clock, so a test does not wait.
pub fn wait<T>(
    interval: u64,
    expires_in: u64,
    mut step: impl FnMut() -> Step<T>,
    mut sleep: impl FnMut(Duration),
) -> Result<T, String> {
    let (mut interval, mut waited) = (interval.max(1), 0u64);
    let expires_in = expires_in.min(LONGEST);
    loop {
        sleep(Duration::from_secs(interval));
        waited += interval;
        if waited > expires_in {
            return Err(tr("cli.code_expired").into());
        }
        let asked = std::time::Instant::now();
        let answer = step();
        waited += asked.elapsed().as_secs();
        match answer {
            Step::Pending => {}
            Step::SlowDown => interval = (interval + 2).min(30),
            Step::Done(v) => return Ok(v),
            Step::Failed(e) => return Err(e),
        }
    }
}

/// what follows `login` / `logout`: nothing (the heatsync account), `twitch` or `kick`. anything else is the
/// word the person typed, to be told back.
pub fn target(arg: Option<&str>) -> Result<Option<Platform>, String> {
    match arg.map(|a| a.trim().to_lowercase()).as_deref() {
        None => Ok(None),
        Some("twitch") => Ok(Some(Platform::Twitch)),
        Some("kick") => Ok(Some(Platform::Kick)),
        Some(other) => Err(other.chars().take(40).collect()),
    }
}

/// the permissions asked for beyond chat.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Ask {
    pub mod_too: bool,
    /// twitch only.
    pub whispers: bool,
}

/// the words after `login twitch|kick`: none, `mod` (also ban, timeout and delete), `whispers` (twitch), in any
/// order. anything else is the word typed, to be told back.
pub fn wants<'a>(p: Option<Platform>, words: impl Iterator<Item = &'a str>) -> Result<Ask, String> {
    let mut ask = Ask::default();
    for word in words {
        match word.trim().to_lowercase().as_str() {
            "mod" => ask.mod_too = true,
            "whispers" if p == Some(Platform::Twitch) => ask.whispers = true,
            other => return Err(other.chars().take(40).collect()),
        }
    }
    Ok(ask)
}

/// the page to open: a plain login is the page as it is (chat only, what it always asked); `?ask=` adds what
/// makes the page, and the platform's consent screen, name the further permissions too.
pub fn page_url(page: &str, ask: Ask) -> String {
    match (ask.mod_too, ask.whispers) {
        (false, false) => page.to_string(),
        (true, false) => format!("{page}?ask=mod"),
        (false, true) => format!("{page}?ask=whispers"),
        (true, true) => format!("{page}?ask=mod,whispers"),
    }
}

/// the sentence for a word `login` / `logout` does not know.
pub fn what(word: &str) -> String {
    trf("cli.login_what", &[("word", word)])
}

/// `login twitch|kick`: print the code, wait for the approval, keep the token. true = a person is at a
/// terminal, so the chat opens next with the login ready to send.
/// `ask`: further permissions (the page is asked for with `?ask=`, which makes the platform's consent screen
/// name them). a twitch login also asks to read who the person follows, so the live rows for those channels
/// need no second approval; kick has no such read.
pub fn login(p: Platform, ask: Ask) -> std::io::Result<bool> {
    login_with(p, p == Platform::Twitch, ask)
}

/// start the pairing for a login. `held` is what the twitch login already on this machine may do (None: none,
/// or it could not be checked): every permission it holds is asked for again, so the new login loses nothing.
/// `follows` and the held follows permission both ask for the follows read.
fn start(
    t: &dyn hsauth::Transport,
    base: &str,
    p: Platform,
    follows: bool,
    held: Option<&crate::devtools::Held>,
) -> Result<hsauth::Pair, String> {
    let follows = follows || held.is_some_and(|h| h.follows);
    match held {
        Some(h) if !h.tools.is_empty() => hsauth::pair_start_tools(t, base, follows, &h.tools),
        _ => hsauth::pair_start(t, base, Some(p), follows),
    }
}

/// the same login. `follows` (twitch only) is `import follows`: the page says the terminal also reads who the person
/// follows, and twitch is asked for that one permission more. a login that is not finished (a "no" at twitch, a code
/// that ran out, "not you") keeps nothing and leaves the login already held exactly as it was.
pub fn login_with(p: Platform, follows: bool, ask: Ask) -> std::io::Result<bool> {
    let fail = |e: String| -> ! {
        eprintln!("{e}");
        std::process::exit(1)
    };
    let base = hsauth::base_url().unwrap_or_else(|e| fail(e));
    let t = hsauth::UreqTransport;
    // what the twitch login held before (mod tools allowed one at a time) is asked for again, so it stays
    let held = match p {
        Platform::Twitch => FileStore::standard()
            .and_then(|s| s.load(p))
            .map(|h| grant::Source::standard(p, h))
            .and_then(|s| match s.validate(&s.creds().1) {
                grant::Check::Valid { scopes, .. } => Some(crate::devtools::held(&scopes, None)),
                _ => None,
            }),
        _ => None,
    };
    let ask = Ask {
        mod_too: ask.mod_too || held.as_ref().is_some_and(|h| h.mod_too),
        whispers: ask.whispers || held.as_ref().is_some_and(|h| h.whispers),
    };
    let follows = follows || held.as_ref().is_some_and(|h| h.follows);
    let pair = start(&t, &base, p, follows, held.as_ref()).unwrap_or_else(|e| fail(e));
    let plat = p.id();
    println!(
        "{}\n",
        trf("cli.login_platform_title", &[("platform", plat)])
    );
    let url = page_url(&pair.url, ask);
    println!("  {}", trf("cli.login_step1", &[("url", &url)]));
    println!(
        "  {}",
        trf("cli.login_platform_step2", &[("code", &pair.user_code)])
    );
    println!(
        "  {}\n",
        trf("cli.login_platform_step3", &[("platform", plat)])
    );
    // the address is heatsync's and the platform names heatsync as the app that asks: said up front,
    // or it reads as a heatsync login (it did, to the first person who ran it)
    println!(
        "{}\n",
        trf("cli.login_platform_note", &[("platform", plat)])
    );
    if ask.mod_too {
        println!("{}\n", tr("cli.login_mod_note"));
    }
    if ask.whispers {
        println!("{}\n", tr("cli.login_whispers_note"));
    }
    if follows && p == Platform::Twitch {
        println!("{}\n", tr("follows.ask"));
    }
    crate::cli::open_browser(&url);
    println!("{}", tr("cli.login_waiting"));
    let got = wait(
        pair.interval,
        pair.expires_in,
        || match grant::poll(&t, &base, &pair.device_code, p) {
            grant::Wait::Pending => Step::Pending,
            grant::Wait::SlowDown => Step::SlowDown,
            grant::Wait::Granted(g) => Step::Done(g),
            grant::Wait::Failed(e) => Step::Failed(e),
        },
        std::thread::sleep,
    )
    .unwrap_or_else(|e| fail(e));
    let Some(store) = FileStore::standard() else {
        fail(trf("cli.save_failed", &[("err", "no config dir")]))
    };
    // whoever types the code first gets their own login into this terminal: a person at the keyboard
    // is asked whose it is before anything is kept
    if std::io::stdin().is_terminal() {
        forget_typed_ahead(0);
    }
    let verdict = confirm(
        &grant::Live,
        std::io::stdin().is_terminal(),
        &mut std::io::stdin().lock(),
        &mut std::io::stdout(),
        p,
        &got.held,
    );
    if let Verdict::NotYou(line) = verdict {
        println!("{line}");
        std::process::exit(1);
    }
    if let Err(e) = store.save(p, &got.held) {
        fail(trf("cli.save_failed", &[("err", &e.to_string())]));
    }
    let name = if got.held.user.is_empty() {
        "?"
    } else {
        &got.held.user
    };
    println!(
        "{}",
        trf(
            "cli.platform_logged_in",
            &[("platform", plat), ("name", name)]
        )
    );
    Ok(crate::cli::at_a_terminal())
}

/// what the person said about the login that came back.
#[derive(Debug, PartialEq)]
pub enum Verdict {
    /// theirs (or nobody was asked): keep it.
    Keep,
    /// not theirs: it is already ended at the platform when it could be, nothing is kept, and this is what
    /// to tell them (including how to try again).
    NotYou(String),
}

/// keys pressed before the question is on screen are no answer to it. an enter hit while waiting would
/// read as "no" and end the login the person just made; a `y` typed early would keep a login whose name
/// they never saw. whatever the terminal already holds is dropped before asking. not a terminal: nothing
/// happens (the call fails and that is fine).
#[cfg(unix)]
fn forget_typed_ahead(fd: i32) {
    // SAFETY: tcflush only discards input the terminal has not handed over yet; on an fd that is not
    // a terminal it returns an error and changes nothing
    unsafe { libc::tcflush(fd, libc::TCIFLUSH) };
}

/// windows keeps what was typed ahead: its console has no such call in what this program links.
#[cfg(not(unix))]
fn forget_typed_ahead(_fd: i32) {}

/// at a keyboard (`ask`), print whose login came back and wait for a y. anything but y/yes, a closed
/// input, or an input that cannot be read is a no. a no ends that login at the platform (it is someone
/// else's, and this terminal must not be left holding it) and keeps nothing. with nobody at a keyboard
/// nothing is asked: the name is printed by the caller, as it always was.
fn confirm(
    net: &dyn grant::Net,
    ask: bool,
    input: &mut dyn BufRead,
    out: &mut dyn Write,
    p: Platform,
    held: &grant::Held,
) -> Verdict {
    if !ask {
        return Verdict::Keep;
    }
    let plat = p.id();
    let name: String = if held.user.is_empty() {
        "?".into()
    } else {
        held.user.chars().take(40).collect()
    };
    let _ = write!(
        out,
        "{} ",
        trf(
            "cli.platform_confirm",
            &[("platform", plat), ("name", &name)]
        )
    );
    let _ = out.flush();
    let mut line = String::new();
    let said = input.read_line(&mut line).is_ok()
        && matches!(line.trim().to_lowercase().as_str(), "y" | "yes");
    if said {
        return Verdict::Keep;
    }
    let ended = match p {
        Platform::Kick => grant::revoke_kick(net, held),
        _ => grant::revoke_twitch(net, held),
    };
    Verdict::NotYou(if ended {
        trf("cli.platform_not_you", &[("platform", plat)])
    } else {
        trf(
            "cli.platform_not_you_local",
            &[("platform", plat), ("where", where_to_end(p))],
        )
    })
}

/// `logout twitch|kick`: forget the token here, and end it at twitch when this machine made it.
pub fn logout(p: Platform) -> std::io::Result<()> {
    let plat = p.id();
    let Some(store) = FileStore::standard() else {
        println!(
            "{}",
            trf("cli.platform_not_logged_in", &[("platform", plat)])
        );
        return Ok(());
    };
    let Ok(line) = end_login(&grant::Live, &store, p) else {
        eprintln!("{}", tr("cli.delete_failed"));
        std::process::exit(1);
    };
    println!(
        "{}",
        line.unwrap_or_else(|| trf("cli.platform_not_logged_in", &[("platform", plat)]))
    );
    Ok(())
}

/// end the login held for `p` and forget it here: the line saying how it went, or None when none was held.
pub(crate) fn end_login(
    net: &dyn grant::Net,
    store: &dyn Store,
    p: Platform,
) -> std::io::Result<Option<String>> {
    let plat = p.id();
    let Some(held) = store.load(p) else {
        return Ok(None);
    };
    Ok(Some(if end_and_forget(net, store, p, &held)? {
        trf("cli.platform_logged_out", &[("platform", plat)])
    } else {
        trf(
            "cli.platform_logged_out_local",
            &[("platform", plat), ("where", where_to_end(p))],
        )
    }))
}

/// end the login at the platform, then forget it here whatever came of that: signing out never waits on an
/// answer. Ok(false) = forgotten here, not known to be ended there.
fn end_and_forget(
    net: &dyn grant::Net,
    store: &dyn Store,
    p: Platform,
    held: &grant::Held,
) -> std::io::Result<bool> {
    let ended = end_at_platform(net, p, held);
    store.forget(p)?;
    Ok(ended)
}

/// where a person ends a login by hand when the platform could not be reached.
fn where_to_end(p: Platform) -> &'static str {
    match p {
        Platform::Kick => "kick.com",
        _ => "twitch.tv/settings/connections",
    }
}

/// end the login at the platform. only a login this terminal made is ended there (a token a person pasted
/// may be in use elsewhere, so it is only forgotten here, which counts as done). false = the platform could
/// not be reached or would not take it: the login is still removed here and the person is told where to end
/// it by hand, never "logged out" as if it were over.
fn end_at_platform(net: &dyn grant::Net, p: Platform, held: &grant::Held) -> bool {
    if held.refresh.is_none() && held.expires.is_empty() {
        return true;
    }
    match p {
        Platform::Kick => grant::revoke_kick(net, held),
        _ => grant::revoke_twitch(net, held),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    use crate::hsauth::testkit::Fake;
    use serde_json::json;

    fn started(p: Platform, follows: bool, scopes: Option<&[&str]>) -> serde_json::Value {
        let f = Fake::new(vec![Ok((
            200,
            json!({"device_code":"d","user_code":"U","interval":3,"expires_in":600}),
        ))]);
        let scopes: Option<Vec<String>> = scopes.map(|s| s.iter().map(|x| x.to_string()).collect());
        let held = scopes.map(|s| crate::devtools::held(&s, None));
        start(f.as_ref(), "https://h.test", p, follows, held.as_ref()).unwrap();
        let body = f.seen.lock().unwrap()[0].3.clone().unwrap();
        body
    }

    #[test]
    fn a_fresh_twitch_login_asks_for_follows_and_kick_never_does() {
        // `login twitch` passes follows for twitch only; the pair start carries it
        assert_eq!(started(Platform::Twitch, true, None)["follows"], true);
        assert_eq!(started(Platform::Kick, false, None).get("follows"), None);
    }

    #[test]
    fn a_login_made_again_keeps_every_permission_it_held_and_adds_follows() {
        let body = started(
            Platform::Twitch,
            true,
            Some(&[
                "chat:read",
                "user:read:whispers",
                "channel:manage:polls",
                "moderator:manage:banned_users",
            ]),
        );
        assert_eq!(body["follows"], true);
        assert_eq!(body["tools"], json!(["polls"]));
        // follows already held stays asked for even when the caller did not say it
        let body = started(
            Platform::Twitch,
            false,
            Some(&["chat:read", "user:read:follows"]),
        );
        assert_eq!(body["follows"], true);
        // none held and none asked: nothing is added
        assert_eq!(
            started(Platform::Twitch, false, Some(&["chat:read"])).get("follows"),
            None
        );
    }

    #[test]
    fn starting_a_login_touches_no_login_already_held() {
        let dir = std::env::temp_dir().join(format!("hs-login-follows-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store = FileStore(dir.join("token"));
        let mine = held(Some("R1"), "2030-01-01T00:00:00.000Z");
        store.save(Platform::Twitch, &mine).unwrap();
        let before = std::fs::read(dir.join("token")).unwrap();
        started(Platform::Twitch, true, Some(&["chat:read"]));
        assert_eq!(std::fs::read(dir.join("token")).unwrap(), before);
        assert!(store.load(Platform::Twitch) == Some(mine));
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn held(refresh: Option<&str>, expires: &str) -> grant::Held {
        grant::Held {
            user: "amy".into(),
            access: "A1".into(),
            refresh: refresh.map(str::to_string),
            expires: expires.into(),
            base: String::new(),
        }
    }

    fn ask(net: &grant::tests::FakeNet, p: Platform, said: &str, out: &mut Vec<u8>) -> Verdict {
        confirm(
            net,
            true,
            &mut said.as_bytes(),
            out,
            p,
            &held(Some("R1"), ""),
        )
    }

    #[test]
    fn a_yes_keeps_the_login_and_the_question_names_who_and_where() {
        for yes in ["y\n", "Y\n", " yes \n"] {
            let net = grant::tests::FakeNet::default();
            let mut out = vec![];
            assert_eq!(ask(&net, Platform::Twitch, yes, &mut out), Verdict::Keep);
            let said = String::from_utf8(out).unwrap();
            assert!(
                said.contains("amy") && said.contains("twitch") && said.contains("[y/N]"),
                "{said}"
            );
            assert!(net.calls.lock().unwrap().is_empty(), "nothing is ended");
        }
    }

    #[test]
    fn anything_but_a_yes_ends_the_login_at_the_platform_and_keeps_nothing() {
        // enter alone, n, no, a closed input: all no
        for no in ["\n", "n\n", "no\n", "yy\n", ""] {
            let net = grant::tests::FakeNet::default();
            net.checks.lock().unwrap().push(grant::Check::Valid {
                login: "amy".into(),
                client_id: "CID".into(),
                user_id: String::new(),
                scopes: Vec::new(),
            });
            net.revokes.lock().unwrap().push(true);
            net.refreshes
                .lock()
                .unwrap()
                .push(grant::tests::fresh("A2"));
            let Verdict::NotYou(line) = ask(&net, Platform::Twitch, no, &mut vec![]) else {
                panic!("{no:?} is a no")
            };
            assert_eq!(
                *net.calls.lock().unwrap(),
                vec!["refresh twitch R1", "validate A2", "revoke CID A2"],
                "renewed, then the fresh token ended at twitch"
            );
            assert!(
                line.contains("heatsync-tui login twitch"),
                "how to try again: {line}"
            );
            assert!(!line.contains('✓'));
        }
        let net = grant::tests::FakeNet::default();
        net.kick_revokes.lock().unwrap().push(true);
        assert!(matches!(
            ask(&net, Platform::Kick, "n\n", &mut vec![]),
            Verdict::NotYou(_)
        ));
        assert_eq!(
            *net.calls.lock().unwrap(),
            vec!["revoke_kick refresh_token R1"]
        );
    }

    #[test]
    fn a_no_the_platform_did_not_take_says_where_to_end_it_by_hand() {
        let net = grant::tests::FakeNet::default();
        net.kick_revokes.lock().unwrap().push(false);
        let Verdict::NotYou(line) = ask(&net, Platform::Kick, "n\n", &mut vec![]) else {
            panic!("a no")
        };
        assert!(
            line.contains("kick.com") && line.contains("heatsync-tui login kick"),
            "{line}"
        );
        assert!(!line.contains('{'), "{line}");
    }

    // keys that reached the terminal before "is that you?" were once read as the answer, and the
    // login just made was ended
    #[cfg(unix)]
    #[test]
    fn what_was_typed_before_the_question_is_not_its_answer() {
        let (mut master, mut slave) = (0, 0);
        // SAFETY: plain libc calls on fds this test opens and closes itself
        unsafe {
            assert_eq!(
                libc::openpty(
                    &mut master,
                    &mut slave,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut()
                ),
                0
            );
            let early = b"\ny\n";
            assert_eq!(
                libc::write(master, early.as_ptr().cast(), early.len()),
                early.len() as isize
            );
            // the line discipline needs a moment to hand the bytes to the reading side
            let mut waiting = 0;
            for _ in 0..200 {
                libc::ioctl(slave, libc::FIONREAD, &mut waiting);
                if waiting > 0 {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            assert!(waiting > 0, "the typed-ahead keys never arrived");
            forget_typed_ahead(slave);
            let mut left = -1;
            libc::ioctl(slave, libc::FIONREAD, &mut left);
            libc::close(master);
            libc::close(slave);
            assert_eq!(left, 0, "keys typed before the question are still there");
        }
    }

    #[test]
    fn nobody_at_the_keyboard_is_not_asked_and_the_login_is_kept() {
        let net = grant::tests::FakeNet::default();
        let mut out = vec![];
        let v = confirm(
            &net,
            false,
            &mut "".as_bytes(),
            &mut out,
            Platform::Twitch,
            &held(Some("R1"), ""),
        );
        assert_eq!(v, Verdict::Keep);
        assert!(out.is_empty() && net.calls.lock().unwrap().is_empty());
    }

    #[test]
    fn logging_out_of_kick_ends_the_login_at_kick_and_says_so_only_when_kick_took_it() {
        let net = grant::tests::FakeNet::default();
        net.kick_revokes.lock().unwrap().push(true);
        assert!(end_at_platform(&net, Platform::Kick, &held(Some("R1"), "")));
        assert_eq!(
            *net.calls.lock().unwrap(),
            vec!["revoke_kick refresh_token R1"]
        );
        // kick could not be reached: not "logged out", the local-only line instead
        net.kick_revokes.lock().unwrap().push(false);
        assert!(!end_at_platform(
            &net,
            Platform::Kick,
            &held(Some("R1"), "")
        ));
        let line = trf(
            "cli.platform_logged_out_local",
            &[
                ("platform", "kick"),
                ("where", where_to_end(Platform::Kick)),
            ],
        );
        assert!(line.contains("kick") && line.contains("kick.com"), "{line}");
        assert!(!line.contains('✓') && !line.contains('{'), "{line}");
    }

    #[test]
    fn a_logout_heatsync_could_not_carry_out_still_forgets_the_login_here() {
        let dir = std::env::temp_dir().join(format!("hs-kick-out-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = FileStore(dir.join("token"));
        store.save(Platform::Kick, &held(Some("R1"), "")).unwrap();
        let net = grant::tests::FakeNet::default();
        net.kick_revokes.lock().unwrap().push(false);
        let held = store.load(Platform::Kick).unwrap();
        let ended = end_and_forget(&net, &store, Platform::Kick, &held).unwrap();
        assert!(!ended);
        assert!(store.load(Platform::Kick).is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_pasted_token_is_only_forgotten_here_and_nothing_is_asked_of_the_platform() {
        let net = grant::tests::FakeNet::default();
        assert!(end_at_platform(&net, Platform::Kick, &held(None, "")));
        assert!(end_at_platform(&net, Platform::Twitch, &held(None, "")));
        assert!(net.calls.lock().unwrap().is_empty());
    }

    #[test]
    fn the_word_after_login_picks_the_account_or_a_platform() {
        assert_eq!(target(None), Ok(None));
        assert_eq!(target(Some("twitch")), Ok(Some(Platform::Twitch)));
        assert_eq!(target(Some("Kick")), Ok(Some(Platform::Kick)));
        assert_eq!(target(Some(" TWITCH ")), Ok(Some(Platform::Twitch)));
        assert_eq!(target(Some("youtube")), Err("youtube".into()));
        assert_eq!(target(Some("")), Err(String::new()));
        let long = "x".repeat(200);
        assert_eq!(target(Some(&long)).unwrap_err().len(), 40);
        assert!(what("youtube").contains("youtube"), "the word is told back");
    }

    #[test]
    fn the_wait_ends_on_the_answer_and_sleeps_the_interval_first() {
        let slept = RefCell::new(vec![]);
        let n = Cell::new(0);
        let got = wait(
            3,
            600,
            || {
                n.set(n.get() + 1);
                if n.get() < 3 {
                    Step::Pending
                } else {
                    Step::Done("grant")
                }
            },
            |d| slept.borrow_mut().push(d.as_secs()),
        );
        assert_eq!(got, Ok("grant"));
        assert_eq!(*slept.borrow(), vec![3, 3, 3]);
    }

    #[test]
    fn a_slow_down_widens_the_wait_and_stops_at_thirty() {
        let slept = RefCell::new(vec![]);
        let n = Cell::new(0);
        let _ = wait(
            28,
            10_000,
            || {
                n.set(n.get() + 1);
                if n.get() < 3 {
                    Step::SlowDown
                } else {
                    Step::Done(())
                }
            },
            |d| slept.borrow_mut().push(d.as_secs()),
        );
        assert_eq!(*slept.borrow(), vec![28, 30, 30]);
    }

    #[test]
    fn a_code_that_runs_out_is_said_and_a_failure_ends_the_wait() {
        let r: Result<(), String> = wait(5, 12, || Step::Pending, |_| {});
        assert_eq!(r, Err(tr("cli.code_expired").to_string()));
        let r: Result<(), String> = wait(1, 600, || Step::Failed("no".into()), |_| {});
        assert_eq!(r, Err("no".into()));
        // a server that says 0 seconds is still polled politely
        let seen = RefCell::new(vec![]);
        let _ = wait(
            0,
            600,
            || Step::Done(()),
            |d| seen.borrow_mut().push(d.as_secs()),
        );
        assert_eq!(*seen.borrow(), vec![1]);
    }
    #[test]
    fn a_code_is_never_waited_on_past_the_longest_whatever_the_server_says() {
        let (mut slept, mut asks) = (0u64, 0u64);
        let r: Result<(), String> = wait(
            5,
            u64::MAX,
            || {
                asks += 1;
                Step::Pending
            },
            |d| slept += d.as_secs(),
        );
        assert!(r.is_err());
        assert!(slept <= LONGEST + 5, "waited {slept}s");
        assert_eq!(asks, LONGEST / 5);
    }

    #[test]
    fn the_time_an_ask_takes_counts_against_the_codes_life() {
        // a server that answers slowly: three asks of 1.1s each against a 5s life and a 1s interval
        let mut n = 0;
        let r: Result<(), String> = wait(
            1,
            5,
            || {
                n += 1;
                std::thread::sleep(Duration::from_millis(1100));
                Step::Pending
            },
            |_| {},
        );
        assert!(r.is_err());
        assert!(n <= 4, "asked {n} times, the sleeps alone would allow 5");
    }
}
