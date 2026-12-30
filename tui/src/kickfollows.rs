//! `/kickfollows name1 name2 …`: the line the extension's "copy my kick follows" puts on the clipboard, pasted into
//! the composer and entered. kick has no public follow list, so this line is how a machine learns them. each
//! name is added to the follow list kept on this machine (`localfollow`, the one `/follow` and `f` add to with
//! no login), or followed on the account when logged in. nothing is removed or replaced. the line is a command
//! of ours (`slash::Cmd::KickFollows`) and is never sent to a room, and it stays out of the saved history.
//! heatsync is asked only for who a channel is (the public profile read, no login) and, logged in, the follow
//! itself, the same call `/follow` makes. the names are checked in core (`kickfollows::names`).

use crate::anon::Anon;
use crate::app::App;
use crate::hsauth::Client;
use crate::localfollow;
use crate::social::{Followed, Msg};
use crate::talk;
use heatsync_core::i18n::{tr, trf};
use heatsync_core::localfollows::{Added, Follows, CAP};
use heatsync_core::localwatch::{Added as WAdded, Watch};
use heatsync_core::Platform;
use std::time::Duration;

/// names asked of heatsync in one line: twice what the list holds, so a line of names heatsync does not know
/// cannot keep the lookups running for minutes. the rest is counted as not added.
const ASK_MAX: usize = 2 * CAP;
/// a breath between asks (the profile read allows ten a second).
const PACE: Duration = Duration::from_millis(120);
/// a slow-down (or no answer) is waited out once; the second one ends the run, keeping what it found.
const BACKOFF: Duration = Duration::from_secs(4);

/// what a run found.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Got {
    /// no login: (id, name) pairs to keep on this machine.
    pub(crate) found: Vec<(String, String)>,
    /// logged in: (id, name) pairs now followed on the account.
    pub(crate) followed: Vec<(String, String)>,
    /// names that were followed already.
    pub(crate) had: usize,
    /// names heatsync has no kick account for: kept on this machine by name, for their live lines.
    pub(crate) watch: Vec<String>,
    /// names that could not be added: a failed ask, no room.
    pub(crate) missed: usize,
}

/// what a line asks of heatsync, given the list: names already kept as kick follows are counted, not asked.
#[derive(Debug, PartialEq)]
struct Plan {
    had: usize,
    fresh: Vec<String>,
    /// names past the ask cap.
    over: usize,
    room: usize,
}

fn plan(list: &Follows, watch: &Watch, names: Vec<String>, signed: bool) -> Plan {
    let kept = |n: &str| {
        list.list()
            .iter()
            .any(|e| e.id.starts_with("kick_") && e.name.eq_ignore_ascii_case(n))
    };
    // a name already kept by name is counted too, signed in or out: that list is this machine's alone
    let (had, mut fresh): (Vec<_>, Vec<_>) = names
        .into_iter()
        .partition(|n| (!signed && kept(n)) || watch.has(Platform::Kick, n));
    let over = fresh.len().saturating_sub(ASK_MAX);
    fresh.truncate(ASK_MAX);
    Plan {
        had: had.len(),
        fresh,
        over,
        room: CAP.saturating_sub(list.len()),
    }
}

/// enter on `/kickfollows …`.
pub(crate) fn run(app: &mut App, names: Vec<String>) {
    if names.is_empty() {
        app.status = Some(tr("kickfollows.none").into());
        return;
    }
    if !talk::live(app) {
        app.status = Some(tr("input.talk_no_login").into());
        return;
    }
    let client = talk::client(app);
    let p = plan(
        &app.special.local_follows,
        &app.special.local_watch,
        names,
        client.is_some(),
    );
    if p.fresh.is_empty() || (client.is_none() && p.room == 0) {
        let missed = p.fresh.len() + p.over;
        let full = client.is_none() && p.room == 0 && missed > 0;
        app.status = Some(told(
            &Got {
                had: p.had,
                missed,
                ..Got::default()
            },
            0,
            0,
            full,
        ));
        return;
    }
    app.status = Some(trf(
        "kickfollows.looking",
        &[("n", &p.fresh.len().to_string())],
    ));
    let anon = match Anon::new(app.special.public.clone()) {
        Ok(a) => a,
        Err(e) => {
            app.status = Some(e);
            return;
        }
    };
    let tx = app.special.social_tx.clone();
    std::thread::spawn(move || {
        let got = gather(&p, &anon, client.as_ref(), std::thread::sleep);
        let _ = tx.send(Msg::KickFollows(Box::new(got)));
    });
}

/// one run: every fresh name is looked up (and, logged in, followed), one at a time, paced.
fn gather(p: &Plan, anon: &Anon, client: Option<&Client>, pause: impl Fn(Duration)) -> Got {
    let mut got = Got {
        had: p.had,
        ..Got::default()
    };
    for (i, name) in p.fresh.iter().enumerate() {
        if client.is_none() && got.found.len() >= p.room {
            got.missed += p.fresh.len() - i;
            break;
        }
        if i > 0 {
            pause(PACE);
        }
        let mut again = false;
        let looked = loop {
            match anon.kick_id(name) {
                Ok(r) => break Some(r),
                Err(_) if !again => {
                    again = true;
                    pause(BACKOFF);
                }
                Err(_) => break None,
            }
        };
        // asked twice with no answer: the run ends, what was found is kept
        let Some(looked) = looked else {
            got.missed += p.fresh.len() - i;
            break;
        };
        // nobody on heatsync for this channel: it is kept by name, for its live lines
        let Some(id) = looked else {
            got.watch.push(name.clone());
            continue;
        };
        match client {
            None => got.found.push((id, name.clone())),
            Some(c) => match c.set_follow(&id, Some(name), true) {
                Ok(Followed::On(login, _)) => got
                    .followed
                    .push((id, login.unwrap_or_else(|| name.clone()))),
                Ok(Followed::Already) => got.had += 1,
                _ => got.missed += 1,
            },
        }
    }
    got.missed += p.over;
    got
}

/// the one line a run ends with.
fn told(got: &Got, added: usize, watched: usize, full: bool) -> String {
    let mut say = trf(
        if got.missed > 0 {
            "kickfollows.done_missed"
        } else {
            "kickfollows.done"
        },
        &[
            ("n", &added.to_string()),
            ("m", &got.had.to_string()),
            ("k", &got.missed.to_string()),
        ],
    );
    if watched > 0 {
        say = format!(
            "{say} · {}",
            trf("kickfollows.watched", &[("w", &watched.to_string())])
        );
    }
    if full {
        format!("{say} · {}", tr("input.follow_full"))
    } else {
        say
    }
}

/// the answer came: what was found goes on the list (added after what is there, nothing removed), and the
/// person is told how many.
pub(crate) fn landed(app: &mut App, mut got: Box<Got>) {
    let mut added = got.followed.len();
    let mut full = false;
    for (id, name) in &got.found {
        match app.special.local_follows.add(id, name) {
            Added::New => added += 1,
            Added::Have => got.had += 1,
            Added::Full => {
                full = true;
                got.missed += 1;
            }
            Added::Bad => got.missed += 1,
        }
    }
    if !got.found.is_empty() {
        localfollow::save(app);
    }
    let mut watched = 0;
    for name in &got.watch {
        match app.special.local_watch.add(Platform::Kick, name) {
            WAdded::New => watched += 1,
            WAdded::Have => got.had += 1,
            WAdded::Full | WAdded::Bad => got.missed += 1,
        }
    }
    if watched > 0 {
        crate::localwatch::save(app);
    }
    for (id, name) in &got.followed {
        crate::follow::on_account(app, name, id);
    }
    app.status = Some(told(&got, added, watched, full));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{Feed, InputMode};
    use crate::hsauth::testkit::{client, Fake};
    use serde_json::json;
    use std::cell::RefCell;
    use std::sync::mpsc::channel;
    use std::sync::Arc;

    fn profile(id: &str) -> Result<(u16, serde_json::Value), String> {
        Ok((200, json!({"profile": {"id": id}})))
    }

    fn anon(f: &Arc<Fake>) -> Anon {
        Anon::new(f.clone()).unwrap()
    }

    fn plan_of(names: &[&str], room: usize) -> Plan {
        Plan {
            had: 0,
            fresh: names.iter().map(|s| s.to_string()).collect(),
            over: 0,
            room,
        }
    }

    fn live() -> App {
        let mut a = crate::special::tests::app();
        a.feed = Feed::Live {
            rx: channel().1,
            start: std::time::Instant::now(),
            connected: true,
        };
        a
    }

    #[test]
    fn what_is_kept_as_a_kick_follow_is_counted_not_asked_and_a_twitch_namesake_is_not_it() {
        let mut list = Follows::default();
        list.add("u42", "bob");
        list.add("kick_7", "Kim");
        list.add("55", "asmongold");
        let names: Vec<String> = ["kim", "asmongold", "sukasblood"]
            .map(String::from)
            .to_vec();
        let p = plan(&list, &Watch::default(), names.clone(), false);
        assert_eq!(p.had, 1);
        assert_eq!(p.fresh, ["asmongold", "sukasblood"]);
        assert_eq!(p.room, CAP - 3);
        // logged in the account answers "already following": nothing is dropped here
        assert_eq!(plan(&list, &Watch::default(), names, true).fresh.len(), 3);
        let many: Vec<String> = (0..ASK_MAX + 7).map(|i| format!("n{i}")).collect();
        let p = plan(&Follows::default(), &Watch::default(), many, false);
        assert_eq!((p.fresh.len(), p.over), (ASK_MAX, 7));
    }

    #[test]
    fn each_name_is_one_public_profile_read_and_only_a_kick_id_is_kept() {
        let f = Fake::new(vec![
            profile("kick_1"),
            Ok((404, json!({}))),
            profile("55"),
            profile("kick_4"),
        ]);
        let got = gather(
            &plan_of(&["a", "b", "c", "d"], CAP),
            &anon(&f),
            None,
            |_| {},
        );
        assert_eq!(
            got.found,
            [("kick_1".into(), "a".into()), ("kick_4".into(), "d".into())]
        );
        // no heatsync account for b, and c is a twitch namesake: both are kept by name, none is missed
        assert_eq!((got.missed, got.had, got.followed.len()), (0, 0, 0));
        assert_eq!(got.watch, ["b", "c"]);
        let seen = f.seen.lock().unwrap();
        assert_eq!(seen.len(), 4);
        for (i, n) in ["a", "b", "c", "d"].iter().enumerate() {
            assert_eq!(seen[i].0, "GET");
            assert!(
                seen[i]
                    .1
                    .ends_with(&format!("/api/profile/{n}?platform=kick")),
                "{}",
                seen[i].1
            );
            assert_eq!(seen[i].2, None, "no login is sent");
        }
    }

    #[test]
    fn a_slow_down_is_waited_out_once_then_the_run_ends_and_keeps_what_it_found() {
        let f = Fake::new(vec![
            profile("kick_1"),
            Ok((429, json!({}))),
            Ok((429, json!({}))),
        ]);
        let waits = RefCell::new(Vec::new());
        let got = gather(&plan_of(&["a", "b", "c", "d"], CAP), &anon(&f), None, |d| {
            waits.borrow_mut().push(d)
        });
        assert_eq!(got.found, [("kick_1".into(), "a".into())]);
        assert_eq!(got.missed, 3, "b, c and d are told as not added");
        assert_eq!(f.seen.lock().unwrap().len(), 3, "no fourth ask");
        assert!(waits.borrow().contains(&BACKOFF));
        // and one that clears on the second try is just a good answer
        let f = Fake::new(vec![Ok((429, json!({}))), profile("kick_9")]);
        let got = gather(&plan_of(&["z"], CAP), &anon(&f), None, |_| {});
        assert_eq!(got.found, [("kick_9".into(), "z".into())]);
    }

    #[test]
    fn it_stops_asking_when_the_list_has_no_room_left() {
        let f = Fake::new(vec![profile("kick_1"), profile("kick_2")]);
        let got = gather(&plan_of(&["a", "b", "c"], 1), &anon(&f), None, |_| {});
        assert_eq!(got.found.len(), 1);
        assert_eq!(got.missed, 2);
        assert_eq!(f.seen.lock().unwrap().len(), 1);
    }

    #[test]
    fn found_names_join_the_list_after_what_is_there_and_nothing_goes_away() {
        let mut a = live();
        a.special.local_follows.add("u42", "bob");
        a.special.local_follows.add("kick_7", "kim");
        landed(
            &mut a,
            Box::new(Got {
                found: vec![
                    ("kick_1".into(), "asmongold".into()),
                    ("kick_7".into(), "kim".into()),
                    ("kick_2".into(), "sukasblood".into()),
                ],
                had: 1,
                ..Got::default()
            }),
        );
        let ids: Vec<&str> = a
            .special
            .local_follows
            .list()
            .iter()
            .map(|e| e.id.as_str())
            .collect();
        assert_eq!(ids, ["u42", "kick_7", "kick_1", "kick_2"]);
        assert_eq!(
            a.status.as_deref(),
            Some("added 2 kick follows (2 already there)")
        );
    }

    #[test]
    fn a_full_list_says_what_did_not_fit_and_keeps_every_follow() {
        let mut a = live();
        for i in 0..CAP - 1 {
            a.special.local_follows.add(&format!("u{i}"), "x");
        }
        landed(
            &mut a,
            Box::new(Got {
                found: vec![("kick_1".into(), "a".into()), ("kick_2".into(), "b".into())],
                missed: 1,
                ..Got::default()
            }),
        );
        assert_eq!(a.special.local_follows.len(), CAP);
        let said = a.status.clone().unwrap();
        assert!(
            said.starts_with("added 1 kick follows (0 already there, 2 not added)")
                && said.contains(tr("input.follow_full")),
            "{said}"
        );
    }

    #[test]
    fn a_name_heatsync_has_no_account_for_is_kept_by_name_and_counted_as_watched() {
        let mut a = live();
        a.special.local_watch.add(Platform::Kick, "old");
        landed(
            &mut a,
            Box::new(Got {
                found: vec![("kick_1".into(), "a".into())],
                watch: vec!["ghost".into(), "Old".into(), "other".into()],
                ..Got::default()
            }),
        );
        assert!(a.special.local_watch.has(Platform::Kick, "ghost"));
        assert!(a.special.local_watch.has(Platform::Kick, "other"));
        assert_eq!(a.special.local_follows.len(), 1);
        assert_eq!(
            a.status.as_deref(),
            Some("added 1 kick follows (1 already there) · 2 more kept by name for live lines")
        );
    }

    #[test]
    fn a_name_already_kept_by_name_is_counted_not_asked_signed_in_or_out() {
        let mut watch = Watch::default();
        watch.add(Platform::Kick, "ghost");
        let names: Vec<String> = ["Ghost", "fresh"].map(String::from).to_vec();
        for signed in [false, true] {
            let p = plan(&Follows::default(), &watch, names.clone(), signed);
            assert_eq!(
                (p.had, p.fresh.as_slice()),
                (1, ["fresh".to_string()].as_slice())
            );
        }
    }

    // the whole road: enter on the pasted line asks heatsync only for who each channel is, the answer lands on the
    // list, and the line never reaches a room's sender
    #[test]
    fn enter_on_the_line_is_a_command_never_chat_and_the_follows_land_on_the_list() {
        let f = Fake::new(vec![profile("kick_1"), profile("kick_2")]);
        let mut a = live();
        a.special.public = f.clone();
        let (ttx, trx) = channel();
        a.twitch_tx = Some(ttx);
        let (ktx, krx) = channel();
        a.kick_tx = Some(ktx);
        a.focus = 0;
        a.mode = InputMode::Insert;
        let line = "/kickfollows Asmongold sukasblood ../x";
        a.line.replace_range(0, 0, line);
        crate::input::send_focused(&mut a);
        assert_eq!(a.line.text(), "", "taken out of the box");
        assert!(trx.try_recv().is_err(), "nothing went to twitch");
        assert!(krx.try_recv().is_err(), "nothing went to kick");
        assert_eq!(a.status.as_deref(), Some("adding 2 kick follows…"));
        let m = a
            .special
            .social_rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("the lookups answered");
        a.special.social_tx.send(m).unwrap();
        talk::drain(&mut a);
        let ids: Vec<(&str, &str)> = a
            .special
            .local_follows
            .list()
            .iter()
            .map(|e| (e.id.as_str(), e.name.as_str()))
            .collect();
        assert_eq!(ids, [("kick_1", "asmongold"), ("kick_2", "sukasblood")]);
        assert_eq!(
            a.status.as_deref(),
            Some("added 2 kick follows (0 already there)")
        );
        // up-arrow brings it back in this run; the saved history never holds the names
        assert!(a
            .line
            .saved_history()
            .iter()
            .all(|l| !l.contains("kickfollows")));
    }

    #[test]
    fn a_line_with_no_good_name_says_so_and_asks_nobody() {
        let f = Fake::new(vec![]);
        let mut a = live();
        a.special.public = f.clone();
        a.mode = InputMode::Insert;
        a.line.replace_range(0, 0, "/kickfollows ../x bad/name");
        crate::input::send_focused(&mut a);
        assert_eq!(
            a.status.as_deref(),
            Some("no kick names found · paste the line the extension copied")
        );
        assert!(f.seen.lock().unwrap().is_empty());
    }

    #[test]
    fn logged_in_each_name_is_followed_on_the_account_like_a_hand_follow() {
        let hs = Fake::new(vec![
            Ok((200, json!({"target": {}, "username": "asmongold"}))),
            Ok((409, json!({}))),
            Ok((404, json!({}))),
        ]);
        let f = Fake::new(vec![
            profile("kick_1"),
            profile("kick_2"),
            profile("kick_3"),
        ]);
        let c = client(&hs);
        let got = gather(&plan_of(&["a", "b", "c"], CAP), &anon(&f), Some(&c), |_| {});
        assert_eq!(got.followed.len(), 1);
        assert_eq!((got.had, got.missed), (1, 1));
        let seen = hs.seen.lock().unwrap();
        assert_eq!(seen[0].0, "POST");
        assert!(
            seen[0].1.ends_with("/api/cli/follow/kick_1?kickUsername=a"),
            "{}",
            seen[0].1
        );
        assert_eq!(seen[0].2.as_deref(), Some("hscli_SECRET"));
        // the public reads carried no login
        assert!(f.seen.lock().unwrap().iter().all(|s| s.2.is_none()));
    }
}
