//! `/banreason`: the quick reasons a ban offers (the site's and the desktop's ban reasons). with any set,
//! a ban from a key always asks first and its line lists them by number: a digit bans with that reason
//! (`input/lineact.rs`). they are kept in the config file (`ban_reasons=`), on this machine.

use crate::app::App;
use crate::config::{reason_ok, MAX_REASONS};
use heatsync_core::i18n::{tr, trf};
use heatsync_core::slash::ReasonCmd;

pub(crate) fn run(app: &mut App, cmd: ReasonCmd) {
    let said = match cmd {
        ReasonCmd::List if app.ban_reasons.is_empty() => tr("banreason.none").into(),
        ReasonCmd::List => list(app),
        ReasonCmd::Add(r) => {
            let r = r.trim().to_string();
            if !reason_ok(&r) {
                tr("banreason.bad").into()
            } else if app.ban_reasons.contains(&r) {
                tr("banreason.have").into()
            } else if app.ban_reasons.len() >= MAX_REASONS {
                tr("banreason.full").into()
            } else {
                app.ban_reasons.push(r);
                crate::save_state(app);
                push(app);
                trf(
                    "banreason.added",
                    &[("n", &app.ban_reasons.len().to_string())],
                )
            }
        }
        ReasonCmd::Del(n) if n <= app.ban_reasons.len() => {
            app.ban_reasons.remove(n - 1);
            crate::save_state(app);
            push(app);
            tr("banreason.removed").into()
        }
        ReasonCmd::Del(_) => tr("banreason.no_such").into(),
    };
    app.status = Some(said);
}

/// the list on the account, as it holds it: one reason a line. what the account sends is taken in, newest word
/// wins, as the other apps do: its first word never clears the reasons made here (they go up instead), and a
/// word that is the list already held says nothing.
pub(crate) fn pulled(app: &mut App, text: String) {
    let first = app.special.acct.reasons_seen.is_none();
    if app.special.acct.reasons_seen.as_deref() == Some(text.as_str()) {
        return;
    }
    app.special.acct.reasons_seen = Some(text.clone());
    let theirs = crate::acctset::reasons_of(&text);
    if first && theirs.is_empty() && !app.ban_reasons.is_empty() {
        push(app);
        return;
    }
    if theirs != app.ban_reasons {
        app.ban_reasons = theirs;
        crate::save_state(app);
    }
}

/// a change made here goes to the account, if a heatsync login is here.
fn push(app: &App) {
    let Some(client) = crate::talk::client(app) else {
        return;
    };
    crate::acctwrite::send(
        app,
        client,
        crate::acctset::REASONS,
        serde_json::Value::from(app.ban_reasons.join("\n")),
    );
}

/// `1 spam · 2 harassment`: the numbers a ban's question answers to.
pub(crate) fn list(app: &App) -> String {
    app.ban_reasons
        .iter()
        .enumerate()
        .map(|(i, r)| format!("{} {r}", i + 1))
        .collect::<Vec<_>>()
        .join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::special::tests::app;

    #[test]
    fn reasons_are_added_once_listed_by_number_and_taken_out() {
        let mut a = app();
        run(&mut a, ReasonCmd::List);
        assert_eq!(a.status.as_deref(), Some(tr("banreason.none")));
        run(&mut a, ReasonCmd::Add("spam".into()));
        run(&mut a, ReasonCmd::Add(" hate speech ".into()));
        assert_eq!(a.status.as_deref(), Some("added ban reason 2"));
        run(&mut a, ReasonCmd::Add("spam".into()));
        assert_eq!(a.status.as_deref(), Some(tr("banreason.have")));
        run(&mut a, ReasonCmd::Add("a|b".into()));
        assert_eq!(a.status.as_deref(), Some(tr("banreason.bad")));
        run(&mut a, ReasonCmd::List);
        assert_eq!(a.status.as_deref(), Some("1 spam · 2 hate speech"));
        run(&mut a, ReasonCmd::Del(3));
        assert_eq!(a.status.as_deref(), Some(tr("banreason.no_such")));
        run(&mut a, ReasonCmd::Del(1));
        assert_eq!(a.ban_reasons, ["hate speech"]);
        for i in 0..20 {
            run(&mut a, ReasonCmd::Add(format!("r{i}")));
        }
        assert_eq!(a.ban_reasons.len(), MAX_REASONS);
        assert_eq!(a.status.as_deref(), Some(tr("banreason.full")));
    }

    #[test]
    fn the_file_keeps_nine_clean_reasons_in_order() {
        let cfg = crate::config::parse("ban_reasons=spam| spam |hate speech||a\u{7}b|x\n");
        assert_eq!(cfg.ban_reasons, ["spam", "hate speech", "x"]);
        let text = crate::config::render(&cfg);
        assert!(text.contains("ban_reasons=spam|hate speech|x\n"), "{text}");
        assert_eq!(crate::config::parse(&text).ban_reasons, cfg.ban_reasons);
        assert!(!crate::config::render(&crate::config::parse("")).contains("ban_reasons"));
    }

    fn live(f: &std::sync::Arc<crate::hsauth::testkit::Fake>) -> App {
        let mut a = app();
        a.feed = crate::app::Feed::Live {
            rx: std::sync::mpsc::channel().1,
            start: std::time::Instant::now(),
            connected: true,
        };
        a.hs = Some(crate::hsauth::testkit::client(f));
        a
    }

    fn calls(
        f: &std::sync::Arc<crate::hsauth::testkit::Fake>,
        n: usize,
    ) -> Vec<Option<serde_json::Value>> {
        let end = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while std::time::Instant::now() < end && f.seen.lock().unwrap().len() < n {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        f.seen.lock().unwrap().iter().map(|s| s.3.clone()).collect()
    }

    #[test]
    fn the_accounts_reasons_replace_these_and_its_first_empty_word_sends_these_up() {
        let _d = crate::config::own_test_dir();
        let f = crate::hsauth::testkit::Fake::new(vec![Ok((200, serde_json::json!({"ok": true})))]);
        let mut a = live(&f);
        a.ban_reasons = vec!["mine".into()];
        // the account's first word is an empty list: what was made here is not deleted, it goes up
        pulled(&mut a, String::new());
        assert_eq!(a.ban_reasons, ["mine"]);
        assert_eq!(
            calls(&f, 1),
            [Some(serde_json::json!({"patches": {"banReasons": "mine"}}))]
        );
        // a later word is the account's: the list there wins
        pulled(&mut a, "spam\nads \nspam".into());
        assert_eq!(a.ban_reasons, ["spam", "ads"]);
        // the same word again, or the echo of ours, changes nothing and sends nothing
        pulled(&mut a, "spam\nads \nspam".into());
        assert_eq!(f.seen.lock().unwrap().len(), 1);
        // emptied elsewhere: emptied here
        pulled(&mut a, String::new());
        assert!(a.ban_reasons.is_empty());
    }

    #[test]
    fn a_reason_added_or_taken_out_here_goes_to_the_account_whole() {
        let _d = crate::config::own_test_dir();
        let f = crate::hsauth::testkit::Fake::new(vec![
            Ok((200, serde_json::json!({"ok": true}))),
            Ok((200, serde_json::json!({"ok": true}))),
            Ok((200, serde_json::json!({"ok": true}))),
        ]);
        let mut a = live(&f);
        run(&mut a, ReasonCmd::Add("spam".into()));
        run(&mut a, ReasonCmd::Add("hate speech".into()));
        run(&mut a, ReasonCmd::Del(1));
        let c = calls(&f, 3);
        assert_eq!(
            c[0],
            Some(serde_json::json!({"patches": {"banReasons": "spam"}}))
        );
        assert_eq!(
            c[1],
            Some(serde_json::json!({"patches": {"banReasons": "spam\nhate speech"}}))
        );
        assert_eq!(
            c[2],
            Some(serde_json::json!({"patches": {"banReasons": "hate speech"}}))
        );
        // no login: nothing goes anywhere
        let mut b = app();
        run(&mut b, ReasonCmd::Add("spam".into()));
        assert_eq!(b.ban_reasons, ["spam"]);
    }
}
