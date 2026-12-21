//! the filter rules, one list on the account (`chatFilterRules`, the text the site, the extension and the
//! desktop app all hold) and in the `filters` file. the account is read at start and when it says it moved:
//! its list replaces this one, as the desktop app does. a rule only this terminal made (`tui…` id) is never
//! lost for being new: at the first word of a run the ones the account has never held (`rulesacked`: made
//! logged out, or their write failed) go back after the account's and up with it, and the account saying
//! nothing sends them up. one the account held once and no longer holds was deleted elsewhere, and goes
//! here too. a change made here goes up at once; a failed write says why and leaves the rules as they are.

use crate::app::App;
use heatsync_core::i18n::{tr, trf};
use heatsync_core::rules::Rules;

/// the id prefix of a rule made by this terminal (`rulecmd::id`).
const MINE: &str = "tui";

fn blank(t: &str) -> bool {
    matches!(t.trim(), "" | "[]")
}

fn mine(app: &App) -> String {
    if app.rules.is_empty() {
        "[]".into()
    } else {
        app.rules.json()
    }
}

/// the account's list, newly read. what it already said is no news.
pub(crate) fn pulled(app: &mut App, text: String) {
    let first = app.special.acct.rules_seen.is_none();
    if app.special.acct.rules_seen.as_deref() == Some(text.as_str()) {
        return;
    }
    app.special.acct.rules_seen = Some(text.clone());
    let theirs = Rules::parse(&text);
    // every rule of ours the account sends is one it holds: a later absence is a delete made elsewhere
    if let Some(t) = &theirs {
        crate::rulesacked::add(&t.ids_with(MINE));
    }
    let ours = mine(app);
    // nothing on the account, rules here: the first word is not a delete for the rules it never held
    if first && blank(&text) && !blank(&ours) {
        let mut left = app.rules.clone();
        left.drop_ids(&crate::rulesacked::load());
        let gone = left.len() != app.rules.len();
        if gone {
            // it held them before and holds none now: the clear-all is real
            app.rules = left;
            changed(app);
        }
        if !app.rules.is_empty() {
            put(app, mine(app));
        }
        return;
    }
    let Some(mut theirs) = theirs else {
        return;
    };
    // the echo of what was sent from here, or the same list written another way
    if theirs.json() == app.rules.json() {
        return;
    }
    let up = first && theirs.keep_missing_of(&app.rules, MINE, &crate::rulesacked::load());
    app.rules = theirs;
    changed(app);
    if up {
        let now = mine(app);
        put(app, now);
    }
}

/// the rules are what they are now: the file, every tab and the status line follow.
fn changed(app: &mut App) {
    app.people.set_rules_text(if app.rules.is_empty() {
        String::new()
    } else {
        app.rules.json()
    });
    crate::people::changed(app);
    app.status = Some(trf(
        "rule.from_account",
        &[("n", &app.rules.len().to_string())],
    ));
}

/// a change made here goes to the account, if a login is here (without one the account hears of it at
/// the next start that has one: its first word then sends these up).
pub(crate) fn push(app: &App) {
    put(app, mine(app));
}

fn put(app: &App, text: String) {
    let Some(c) = crate::talk::client(app) else {
        return;
    };
    // the ids the account now holds, once it said ok (the path is read here: the call runs elsewhere)
    let acked = crate::rulesacked::path();
    let ids = Rules::parse(&text)
        .map(|r| r.ids_with(MINE))
        .unwrap_or_default();
    crate::talk::spawn(app, c, move |c| match c.put_rules(&text) {
        Ok(()) => {
            if let Some(p) = &acked {
                crate::rulesacked::add_at(p, &ids);
            }
            crate::social::Msg::Say(String::new())
        }
        // a dead login's words stay first, as every caller reads them (`talk::spawn` forgets the login)
        Err(e) if crate::hsauth::is_logged_out(&e) => crate::social::Msg::Say(e),
        Err(e) => crate::social::Msg::Say(format!("{} — {e}", tr("rule.not_synced"))),
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Feed;
    use crate::hsauth::testkit::{client, Fake};
    use serde_json::json;
    use std::sync::mpsc::channel;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    fn live(f: &Arc<Fake>) -> App {
        let mut a = crate::special::tests::app();
        a.feed = Feed::Live {
            rx: channel().1,
            start: Instant::now(),
            connected: true,
        };
        a.hs = Some(client(f));
        a
    }

    fn rules(list: &[(&str, &str)]) -> Rules {
        let mut r = Rules::default();
        for (id, w) in list {
            r.add((*id).into(), "hide", None, w).unwrap();
        }
        r
    }

    fn give(a: &mut App, list: &[(&str, &str)]) {
        a.rules = rules(list);
        a.people.set_rules_text(a.rules.json());
    }

    fn said(a: &mut App) -> String {
        // the call is done when it says so, not after a time: a slow disk is not a failed sync
        crate::talk::finish_calls();
        let m = a.special.social_rx.try_recv().expect("the call answered");
        a.special.social_tx.send(m).unwrap();
        crate::talk::drain(a);
        a.status.clone().unwrap_or_default()
    }

    fn sent(f: &Arc<Fake>) -> Vec<(String, String, Option<serde_json::Value>)> {
        f.seen
            .lock()
            .unwrap()
            .iter()
            .map(|s| (s.0.clone(), s.1.replace("https://h.test", ""), s.3.clone()))
            .collect()
    }

    #[test]
    fn an_account_with_no_rules_does_not_delete_the_ones_here_they_go_up() {
        let _d = crate::config::own_test_dir();
        let f = Fake::new(vec![Ok((200, json!({"ok": true})))]);
        let mut a = live(&f);
        give(&mut a, &[("tui1", "spoiler")]);
        pulled(&mut a, "[]".into());
        assert_eq!(a.rules.len(), 1, "kept");
        said(&mut a);
        let c = sent(&f);
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].0, "PUT");
        assert_eq!(c[0].1, "/api/cli/settings");
        assert_eq!(
            c[0].2,
            Some(json!({"patches": {"chatFilterRules": a.rules.json()}}))
        );
        // the same word again is no news
        pulled(&mut a, "[]".into());
        assert_eq!(sent(&f).len(), 1);
    }

    #[test]
    fn the_accounts_list_replaces_this_one_but_the_rules_only_the_terminal_made_are_kept_and_sent_up(
    ) {
        let _d = crate::config::own_test_dir();
        let f = Fake::new(vec![Ok((200, json!({"ok": true})))]);
        let mut a = live(&f);
        give(&mut a, &[("tui1", "mine"), ("d2", "desktops")]);
        let theirs = rules(&[("w1", "site")]).json();
        pulled(&mut a, theirs);
        let ids: Vec<String> = serde_json::from_str::<Vec<serde_json::Value>>(&a.rules.json())
            .unwrap()
            .iter()
            .map(|r| r["id"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(ids, ["w1", "tui1"]);
        assert!(a.people.rules_text().contains("tui1"), "kept in the file");
        said(&mut a);
        assert_eq!(sent(&f).len(), 1, "the merged list went up");
        // our write comes back as the account's word: no news
        let echo = a.rules.json();
        pulled(&mut a, echo);
        assert_eq!(a.rules.len(), 2);
        // later words are the account's: a rule taken away there is gone here
        let later = rules(&[("w1", "site")]).json();
        pulled(&mut a, later);
        assert_eq!(a.rules.len(), 1);
        assert_eq!(
            a.status.as_deref(),
            Some("filter rules updated from your account — 1 now")
        );
        assert_eq!(sent(&f).len(), 1, "nothing sent back");
    }

    #[test]
    fn what_is_not_a_rule_list_the_echo_of_ours_and_a_big_list_change_nothing() {
        let _d = crate::config::own_test_dir();
        let mut b = live(&Fake::new(vec![]));
        give(&mut b, &[("w1", "x")]);
        pulled(&mut b, "not json".into());
        assert_eq!(b.rules.len(), 1);
        // the same list in the account's own spelling is no change and says nothing
        let spaced = format!(" {} ", b.rules.json());
        pulled(&mut b, spaced);
        assert_eq!(b.status, None);
        assert_eq!(b.rules.len(), 1);
        // not a login at all: a change goes nowhere and nothing breaks
        let mut c = crate::special::tests::app();
        give(&mut c, &[("w1", "x")]);
        push(&c);
    }

    #[test]
    fn a_rule_made_here_goes_to_the_account_and_a_refusal_says_the_rules_are_only_here() {
        let _d = crate::config::own_test_dir();
        let f = Fake::new(vec![Ok((200, json!({"ok": true}))), Ok((429, json!({})))]);
        let mut a = live(&f);
        a.special.acct.rules_seen = Some("[]".into());
        crate::rulecmd::run(
            &mut a,
            heatsync_core::slash::RuleCmd::Add("hide".into(), None, "spoilers".into()),
        );
        assert_eq!(a.rules.len(), 1);
        said(&mut a);
        let c = sent(&f);
        assert_eq!(c[0].0, "PUT");
        let body = c[0].2.clone().unwrap();
        assert_eq!(body["patches"]["chatFilterRules"], json!(a.rules.json()));
        crate::rulecmd::run(
            &mut a,
            heatsync_core::slash::RuleCmd::Add("hide".into(), None, "more".into()),
        );
        let s = said(&mut a);
        assert!(
            s.starts_with("rules kept here, not on your account — "),
            "{s}"
        );
        assert_eq!(a.rules.len(), 2, "never undone here");
    }

    fn ids(a: &App) -> Vec<String> {
        a.rules.ids_with("")
    }

    #[test]
    fn a_rule_deleted_on_the_account_while_the_terminal_was_closed_stays_deleted_and_is_not_sent_up(
    ) {
        let _d = crate::config::own_test_dir();
        let f = Fake::new(vec![Ok((200, json!({"ok": true})))]);
        // made here, synced
        let mut a = live(&f);
        a.special.acct.rules_seen = Some("[]".into());
        crate::rulecmd::run(
            &mut a,
            heatsync_core::slash::RuleCmd::Add("hide".into(), None, "spoilers".into()),
        );
        said(&mut a);
        let id = ids(&a)[0].clone();
        assert!(crate::rulesacked::load().contains(&id), "acknowledged");
        // deleted on the account; next start, the account holds another list
        let g = Fake::new(vec![]);
        let mut b = live(&g);
        give(&mut b, &[(&id, "spoilers")]);
        pulled(&mut b, rules(&[("w1", "site")]).json());
        assert_eq!(ids(&b), ["w1"], "gone here too");
        assert!(sent(&g).is_empty(), "and not sent up");
        // ...and when the account's list is empty, the clear-all wins
        let h = Fake::new(vec![]);
        let mut c = live(&h);
        give(&mut c, &[(&id, "spoilers")]);
        pulled(&mut c, "[]".into());
        assert!(c.rules.is_empty());
        assert!(sent(&h).is_empty());
        assert_eq!(c.people.rules_text(), "");
    }

    #[test]
    fn a_rule_the_account_never_held_goes_up_made_logged_out_or_its_write_failed() {
        let _d = crate::config::own_test_dir();
        // made logged out: no login, nothing written to the set
        let mut a = crate::special::tests::app();
        a.special.acct.rules_seen = Some("[]".into());
        crate::rulecmd::run(
            &mut a,
            heatsync_core::slash::RuleCmd::Add("hide".into(), None, "late".into()),
        );
        let id = ids(&a)[0].clone();
        assert!(!crate::rulesacked::load().contains(&id));
        // a failed write acknowledges nothing either
        let f = Fake::new(vec![Ok((429, json!({})))]);
        let mut w = live(&f);
        w.special.acct.rules_seen = Some("[]".into());
        crate::rulecmd::run(
            &mut w,
            heatsync_core::slash::RuleCmd::Add("hide".into(), None, "failed".into()),
        );
        said(&mut w);
        let failed = ids(&w)[0].clone();
        assert!(!crate::rulesacked::load().contains(&failed));
        // next start with a login, the account has other rules: both are kept and sent up
        let g = Fake::new(vec![Ok((200, json!({"ok": true})))]);
        let mut b = live(&g);
        // (the two were made in one millisecond: their own ids can be the same)
        give(&mut b, &[("tuiL", "late"), ("tuiF", "failed")]);
        pulled(&mut b, rules(&[("w1", "site")]).json());
        assert_eq!(ids(&b), ["w1", "tuiL", "tuiF"]);
        said(&mut b);
        assert_eq!(sent(&g).len(), 1, "sent up");
        assert!(crate::rulesacked::load().contains("tuiL"), "held now");
        // and on an empty account they go up, too
        let h = Fake::new(vec![Ok((200, json!({"ok": true})))]);
        let mut c = live(&h);
        give(&mut c, &[("tui9never", "x")]);
        pulled(&mut c, "[]".into());
        assert_eq!(c.rules.len(), 1);
        said(&mut c);
        assert_eq!(sent(&h).len(), 1);
    }

    #[test]
    fn a_write_held_up_by_a_slow_disk_is_still_answered_and_the_ids_are_kept() {
        let _d = crate::config::own_test_dir();
        let f = Fake::new(vec![Ok((200, json!({"ok": true})))]);
        let mut a = live(&f);
        a.special.acct.rules_seen = Some("[]".into());
        // the disk stops answering the acknowledgement for longer than a test ever waited on a clock
        let stuck = crate::saver::stall::disk(&crate::rulesacked::path().unwrap());
        let letgo = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(2300));
            drop(stuck);
        });
        crate::rulecmd::run(
            &mut a,
            heatsync_core::slash::RuleCmd::Add("hide".into(), None, "spoilers".into()),
        );
        said(&mut a);
        letgo.join().unwrap();
        assert!(
            crate::rulesacked::load().contains(&ids(&a)[0]),
            "acknowledged"
        );
        assert_eq!(sent(&f).len(), 1);
    }

    #[test]
    fn a_missing_or_unreadable_set_loses_nothing() {
        let _d = crate::config::own_test_dir();
        let f = Fake::new(vec![Ok((200, json!({"ok": true})))]);
        let mut a = live(&f);
        give(&mut a, &[("tui1", "mine")]);
        std::fs::write(crate::rulesacked::path().unwrap(), b"\xff\xfe\0").unwrap();
        pulled(&mut a, rules(&[("w1", "site")]).json());
        assert_eq!(
            ids(&a),
            ["w1", "tui1"],
            "put back as before the set existed"
        );
        said(&mut a);
        assert_eq!(sent(&f).len(), 1);
    }

    #[test]
    fn a_mixed_empty_account_sends_up_the_rules_it_never_held_and_drops_the_ones_it_did() {
        let _d = crate::config::own_test_dir();
        crate::rulesacked::add(&["tui1".to_string()]);
        let f = Fake::new(vec![Ok((200, json!({"ok": true})))]);
        let mut a = live(&f);
        give(
            &mut a,
            &[("tui1", "old"), ("tui2", "new"), ("d3", "desktop")],
        );
        pulled(&mut a, "[]".into());
        assert_eq!(ids(&a), ["tui2", "d3"]);
        said(&mut a);
        let c = sent(&f);
        assert_eq!(c.len(), 1);
        assert_eq!(
            c[0].2,
            Some(json!({"patches": {"chatFilterRules": a.rules.json()}}))
        );
    }
}
