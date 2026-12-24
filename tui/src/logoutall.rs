//! `heatsync-tui logout` with no word after it: out of everything on this machine. the heatsync account
//! (when there is one) and each platform login, one line per login ended. `logout twitch|kick` is the
//! one-platform form (`platlogin::logout`). "not logged in" is only for a machine with nothing at all.

use std::io::Write;

use heatsync_core::i18n::{tr, trf};
use heatsync_core::Platform;

use crate::grant::{self, FileStore, Store};
use crate::{cli, platlogin};

/// every platform with a login of its own on this machine (youtube has none).
const LOGINS: [Platform; 2] = [Platform::Twitch, Platform::Kick];

pub fn run() -> std::io::Result<()> {
    let account = cli::logout_account();
    let store = FileStore::standard();
    let stored = store.as_ref().map(|s| s as &dyn Store);
    let clean = end_all(
        &grant::Live,
        stored,
        account,
        &mut std::io::stdout(),
        &mut std::io::stderr(),
    );
    if !clean {
        std::process::exit(1);
    }
    Ok(())
}

/// the account's line. with a platform line below it the account is named too, in the platform line's
/// own format, so two bare "logged out" lines are never left to guess at.
fn account_line(revoked: bool, with_others: bool) -> String {
    match (revoked, with_others) {
        (true, true) => trf("cli.platform_logged_out", &[("platform", "heatsync")]),
        (true, false) => tr("cli.logged_out_ok").to_string(),
        // this one already says heatsync
        (false, _) => tr("cli.logged_out_local").to_string(),
    }
}

/// say how the account (already ended by the caller: `Some(true)` = at the server too) and every platform
/// login ended, one line each. false = a login could not be forgotten here (said on `err`); the others
/// were still ended.
fn end_all(
    net: &dyn grant::Net,
    store: Option<&dyn Store>,
    account: Option<bool>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> bool {
    let (mut lines, mut clean) = (Vec::new(), true);
    for p in LOGINS {
        let Some(store) = store else { break };
        match platlogin::end_login(net, store, p) {
            Ok(Some(line)) => lines.push(line),
            Ok(None) => {}
            Err(_) => {
                let _ = writeln!(err, "{}", tr("cli.delete_failed"));
                clean = false;
            }
        }
    }
    if let Some(revoked) = account {
        let _ = writeln!(out, "{}", account_line(revoked, !lines.is_empty()));
    }
    for line in &lines {
        let _ = writeln!(out, "{line}");
    }
    if account.is_none() && lines.is_empty() && clean {
        let _ = writeln!(out, "{}", tr("cli.not_logged_in"));
    }
    clean
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grant::Held;

    fn held(refresh: Option<&str>) -> Held {
        Held {
            user: "amy".into(),
            access: "A1".into(),
            refresh: refresh.map(str::to_string),
            expires: String::new(),
            base: String::new(),
        }
    }

    fn store(name: &str) -> (FileStore, std::path::PathBuf) {
        let d = std::env::temp_dir().join(format!("hs-logoutall-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        (FileStore(d.join("token")), d)
    }

    fn run_all(
        net: &grant::tests::FakeNet,
        st: &FileStore,
        account: Option<bool>,
    ) -> (bool, String, String) {
        let (mut out, mut err) = (vec![], vec![]);
        let clean = end_all(net, Some(st), account, &mut out, &mut err);
        (
            clean,
            String::from_utf8(out).unwrap(),
            String::from_utf8(err).unwrap(),
        )
    }

    #[test]
    fn only_twitch_logged_in_ends_twitch_and_says_so() {
        let (st, dir) = store("twitch");
        st.save(Platform::Twitch, &held(None)).unwrap();
        let net = grant::tests::FakeNet::default();
        let (clean, out, _) = run_all(&net, &st, None);
        assert!(clean);
        assert_eq!(
            out,
            format!(
                "{}\n",
                tr("cli.platform_logged_out").replace("{platform}", "twitch")
            )
        );
        assert!(!out.contains(tr("cli.not_logged_in")), "{out}");
        assert!(st.load(Platform::Twitch).is_none(), "forgotten here");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_login_this_machine_made_is_ended_at_the_platform_too() {
        let (st, dir) = store("revoke");
        st.save(Platform::Kick, &held(Some("R1"))).unwrap();
        let net = grant::tests::FakeNet::default();
        net.kick_revokes.lock().unwrap().push(true);
        let (_, out, _) = run_all(&net, &st, None);
        assert!(out.contains("kick"), "{out}");
        assert_eq!(
            *net.calls.lock().unwrap(),
            vec!["revoke_kick refresh_token R1"]
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn heatsync_and_twitch_both_end_one_line_each() {
        let (st, dir) = store("both");
        st.save(Platform::Twitch, &held(None)).unwrap();
        let net = grant::tests::FakeNet::default();
        let (clean, out, _) = run_all(&net, &st, Some(true));
        assert!(clean);
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines, ["logged out ✓ — heatsync", "logged out ✓ — twitch"]);
        assert!(st.load(Platform::Twitch).is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_account_alone_keeps_its_plain_line_and_a_local_only_one_already_names_heatsync() {
        let (st, dir) = store("acct");
        let net = grant::tests::FakeNet::default();
        let (_, out, _) = run_all(&net, &st, Some(true));
        assert_eq!(out, "logged out ✓\n");
        let (_, out, _) = run_all(&net, &st, Some(false));
        assert_eq!(out, format!("{}\n", tr("cli.logged_out_local")));
        st.save(Platform::Kick, &held(None)).unwrap();
        let (_, out, _) = run_all(&net, &st, Some(false));
        assert_eq!(out.lines().next().unwrap(), tr("cli.logged_out_local"));
        assert_eq!(out.lines().count(), 2, "{out}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn nothing_at_all_says_not_logged_in() {
        let (st, dir) = store("none");
        let net = grant::tests::FakeNet::default();
        let (clean, out, _) = run_all(&net, &st, None);
        assert!(clean);
        assert_eq!(out, format!("{}\n", tr("cli.not_logged_in")));
        assert!(net.calls.lock().unwrap().is_empty());
        // no token file place at all: the same
        let mut out = vec![];
        end_all(&net, None, None, &mut out, &mut vec![]);
        assert_eq!(
            String::from_utf8(out).unwrap(),
            format!("{}\n", tr("cli.not_logged_in"))
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn logout_with_a_platform_word_is_still_that_one_platform_only() {
        let (st, dir) = store("one");
        st.save(Platform::Twitch, &held(None)).unwrap();
        st.save(Platform::Kick, &held(None)).unwrap();
        let net = grant::tests::FakeNet::default();
        let line = platlogin::end_login(&net, &st, Platform::Twitch)
            .unwrap()
            .unwrap();
        assert!(line.contains("twitch"), "{line}");
        assert!(st.load(Platform::Twitch).is_none());
        assert!(st.load(Platform::Kick).is_some(), "kick stays");
        assert!(platlogin::end_login(&net, &st, Platform::Twitch)
            .unwrap()
            .is_none());
        let _ = std::fs::remove_dir_all(dir);
    }
}
