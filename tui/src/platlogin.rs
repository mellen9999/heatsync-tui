//! `heatsync-tui login twitch|kick` and `logout twitch|kick` — a platform login with no heatsync account.
//! heatsync.org pairs the terminal with the person (a code, approved signed out on any device by signing
//! in with twitch or kick) and hands over the platform's own token once; it lives in
//! ~/.config/heatsync/token at 0600 and this machine posts straight to the platform with it (`grant.rs`).
//! the pairing loop is the same one the heatsync login runs (`wait`).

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

/// ask every `interval` seconds until the person approves, the code runs out, or the server says no.
/// a slow-down answer widens the wait by two seconds (at most 30). `sleep` is the clock, so a test
/// does not wait.
pub fn wait<T>(
    interval: u64,
    expires_in: u64,
    mut step: impl FnMut() -> Step<T>,
    mut sleep: impl FnMut(Duration),
) -> Result<T, String> {
    let (mut interval, mut waited) = (interval.max(1), 0u64);
    loop {
        sleep(Duration::from_secs(interval));
        waited += interval;
        if waited > expires_in {
            return Err(tr("cli.code_expired").into());
        }
        match step() {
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

/// the sentence for a word `login` / `logout` does not know.
pub fn what(word: &str) -> String {
    trf("cli.login_what", &[("word", word)])
}

/// `login twitch|kick`: print the code, wait for the approval, keep the token. true = a person is at a
/// terminal, so the chat opens next with the login ready to send.
pub fn login(p: Platform) -> std::io::Result<bool> {
    let fail = |e: String| -> ! {
        eprintln!("{e}");
        std::process::exit(1)
    };
    let base = hsauth::base_url().unwrap_or_else(|e| fail(e));
    let t = hsauth::UreqTransport;
    let pair = hsauth::pair_start(&t, &base, Some(p)).unwrap_or_else(|e| fail(e));
    let plat = p.id();
    println!(
        "{}\n",
        trf("cli.login_platform_title", &[("platform", plat)])
    );
    println!("  {}", trf("cli.login_step1", &[("url", &pair.url)]));
    println!(
        "  {}",
        trf("cli.login_platform_step2", &[("platform", plat)])
    );
    println!(
        "  {}\n",
        trf("cli.login_step3", &[("code", &pair.user_code)])
    );
    crate::cli::open_browser(&pair.url);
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
    let Some(held) = store.load(p) else {
        println!(
            "{}",
            trf("cli.platform_not_logged_in", &[("platform", plat)])
        );
        return Ok(());
    };
    let ended = end_at_platform(&grant::Live, p, &held);
    if store.forget(p).is_err() {
        eprintln!("{}", tr("cli.delete_failed"));
        std::process::exit(1);
    }
    if ended {
        println!("{}", trf("cli.platform_logged_out", &[("platform", plat)]));
    } else {
        println!(
            "{}",
            trf(
                "cli.platform_logged_out_local",
                &[("platform", plat), ("where", where_to_end(p))]
            )
        );
    }
    Ok(())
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
        _ => grant::revoke_twitch(net, &held.access),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    fn held(refresh: Option<&str>, expires: &str) -> grant::Held {
        grant::Held {
            user: "amy".into(),
            access: "A1".into(),
            refresh: refresh.map(str::to_string),
            expires: expires.into(),
            base: String::new(),
        }
    }

    #[test]
    fn logging_out_of_kick_ends_the_login_at_kick_and_says_so_only_when_kick_took_it() {
        let net = grant::tests::FakeNet::default();
        net.kick_revokes.lock().unwrap().extend([true, true]);
        assert!(end_at_platform(&net, Platform::Kick, &held(Some("R1"), "")));
        assert_eq!(
            *net.calls.lock().unwrap(),
            vec![
                "revoke_kick refresh_token R1",
                "revoke_kick access_token A1"
            ]
        );
        // kick could not be reached: not "logged out", the local-only line instead
        net.kick_revokes.lock().unwrap().extend([false, false]);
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
}
