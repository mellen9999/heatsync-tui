//! `heatsync-tui import follows`: your twitch follows, read at twitch itself with the terminal's own twitch
//! login (twitch's official api: Get Followed Channels), and the ones who have a heatsync account put on the
//! follow list kept on this machine (`localfollow`), where the chat reads it and an account takes it at login.
//! heatsync is asked only which of the names have an account, and keeps nothing.
//!
//! the first `login twitch` never asks for the follows read. this command asks first, in plain words, and only
//! then runs the login again with that one permission more (`platlogin::login_with`). a login that is not finished
//! leaves the one already held as it was.

use heatsync_core::followimport::{helix_page, may_read, on_heatsync, Person};
use heatsync_core::i18n::{tr, trf};
use heatsync_core::localfollows::{Added, Follows};
use heatsync_core::Platform;
use serde_json::Value;

use crate::grant::{agent, Check, FileStore, Source, Store};
use crate::hsauth::{self, Transport};
use crate::platlogin::{self, Ask};

const HELIX: &str = "https://api.twitch.tv/helix/channels/followed";
/// a page is 100 follows; this many pages is far more than a list of 200 can use
const PAGES: usize = 20;
/// names the public id lookup takes in one call
const BATCH: usize = 50;
const MAX_BODY: u64 = 2 << 20;

/// a login that can read follows: the token, twitch's number for its owner, and the app it was made for.
struct Me {
    token: String,
    user_id: String,
    client_id: String,
}

/// what the login held on disk is worth for this: its permissions, and Some when it can read follows.
struct Look {
    scopes: Vec<String>,
    me: Option<Me>,
}

/// None = nothing usable is held (none, ended, or twitch said nothing).
fn look(now: i64) -> Option<Look> {
    let held = FileStore::standard()?.load(Platform::Twitch)?;
    let (token, check) = Source::standard(Platform::Twitch, held).look(now)?;
    match check {
        Check::Valid {
            client_id,
            user_id,
            scopes,
            ..
        } if !client_id.is_empty() && !user_id.is_empty() => {
            let me = may_read(&scopes).then_some(Me {
                token,
                user_id,
                client_id,
            });
            Some(Look { scopes, me })
        }
        _ => None,
    }
}

/// what a new login has to ask for again, so it takes the held one's place without losing anything.
fn held_asks(scopes: &[String]) -> Ask {
    Ask {
        mod_too: crate::devwhispers::moderates(scopes),
        whispers: scopes
            .iter()
            .any(|s| s == "user:manage:whispers" || s == "user:read:whispers"),
    }
}

/// a login that can read follows: the held one, else one made now (asked for in plain words first).
fn ready(
    mut look: impl FnMut() -> Option<Look>,
    login: impl FnOnce(Ask) -> std::io::Result<()>,
) -> std::io::Result<Option<Me>> {
    let asks = match look() {
        Some(Look { me: Some(me), .. }) => return Ok(Some(me)),
        Some(Look { scopes, .. }) => held_asks(&scopes),
        None => Ask::default(),
    };
    println!("{}\n", tr("follows.ask"));
    login(asks)?;
    Ok(look().and_then(|l| l.me))
}

/// every page of the follows, newest first, as people (id, login). `page` answers one page (Err = twitch did not
/// answer). a first page that fails fails the read; a later one leaves what was read, and so does the page cap
/// (a list of 200 is all a device keeps).
fn read_all(mut page: impl FnMut(Option<&str>) -> Result<Value, ()>) -> Result<Vec<Person>, ()> {
    let (mut people, mut after): (Vec<Person>, Option<String>) = (Vec::new(), None);
    for n in 0..PAGES {
        let got = match page(after.as_deref()) {
            Ok(v) => v,
            Err(()) if n > 0 => return Ok(people),
            Err(()) => return Err(()),
        };
        let Some((rows, next)) = helix_page(&got) else {
            return if n == 0 { Err(()) } else { Ok(people) };
        };
        for r in rows {
            if !people.iter().any(|p| p.0 == r.0) {
                people.push(r);
            }
        }
        match next {
            None => break,
            Some(c) => after = Some(c),
        }
    }
    Ok(people)
}

fn helix(me: &Me, after: Option<&str>) -> Result<Value, ()> {
    let mut req = agent()
        .get(HELIX)
        .query("user_id", &me.user_id)
        .query("first", "100")
        .header("Authorization", &format!("Bearer {}", me.token))
        .header("Client-Id", &me.client_id);
    if let Some(a) = after {
        req = req.query("after", a);
    }
    let mut r = req.call().map_err(|_| ())?;
    if r.status().as_u16() != 200 {
        return Err(());
    }
    r.body_mut()
        .with_config()
        .limit(MAX_BODY)
        .read_json()
        .map_err(|_| ())
}

/// the follows who have a heatsync account, asked 50 names at a time. an ask that fails stops the walk: what was
/// found is kept.
fn among(t: &dyn Transport, base: &str, people: &[Person]) -> Vec<Person> {
    let mut out = Vec::new();
    for chunk in people.chunks(BATCH) {
        let names: Vec<&str> = chunk.iter().map(|p| p.1.as_str()).collect();
        let url = format!("{base}/api/users/ids?names={}", names.join(","));
        match t.call("GET", &url, None, None) {
            Ok((200, v)) => out.extend(on_heatsync(chunk, v.get("ids").unwrap_or(&Value::Null))),
            _ => break,
        }
    }
    out
}

/// put the people on the list: (added, the list was full).
fn keep(list: &mut Follows, found: &[Person]) -> (usize, bool) {
    let (mut added, mut full) = (0, false);
    for (id, login) in found {
        match list.add(id, login) {
            Added::New => added += 1,
            Added::Full => full = true,
            Added::Have | Added::Bad => {}
        }
    }
    (added, full)
}

/// the line that says how it went.
fn said(total: usize, added: usize) -> String {
    trf(
        "follows.done",
        &[("total", &total.to_string()), ("added", &added.to_string())],
    )
}

fn fail(words: String) -> ! {
    eprintln!("{words}");
    std::process::exit(1)
}

/// `heatsync-tui import follows`
pub fn run() -> std::io::Result<()> {
    let now = crate::clock::now_secs() as i64;
    let me = ready(
        || look(now),
        |asks| platlogin::login_with(Platform::Twitch, true, asks).map(|_| ()),
    )?;
    let Some(me) = me else {
        fail(tr("follows.failed").into())
    };
    let Ok(people) = read_all(|after| helix(&me, after)) else {
        fail(tr("follows.failed").into())
    };
    let base = hsauth::base_url().unwrap_or_else(|e| fail(e));
    let found = among(&hsauth::UreqTransport, &base, &people);
    let mut list = crate::localfollow::load();
    let (added, full) = keep(&mut list, &found);
    crate::localfollow::save_list(&list);
    println!("{}", said(people.len(), added));
    if full {
        println!("{}", tr("input.follow_full"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn page(ids: &[(&str, &str)], next: Option<&str>) -> Value {
        let data: Vec<Value> = ids
            .iter()
            .map(|(i, l)| json!({"broadcaster_id": i, "broadcaster_login": l}))
            .collect();
        match next {
            Some(c) => json!({"data": data, "pagination": {"cursor": c}}),
            None => json!({"data": data, "pagination": {}}),
        }
    }

    // the new login replaces the held one: what that one could do has to be asked for again
    #[test]
    fn the_login_made_for_follows_keeps_mod_and_whispers() {
        for (held, mod_too, whispers) in [
            (vec!["chat:read"], false, false),
            (vec!["moderator:manage:banned_users"], true, false),
            (vec!["user:manage:whispers"], false, true),
            (
                vec!["moderator:manage:chat_messages", "user:read:whispers"],
                true,
                true,
            ),
        ] {
            let mut asked = None;
            let me = ready(
                || {
                    Some(Look {
                        scopes: held.iter().map(|s| s.to_string()).collect(),
                        me: None,
                    })
                },
                |a| {
                    asked = Some(a);
                    Ok(())
                },
            )
            .unwrap();
            assert!(me.is_none());
            assert_eq!(asked, Some(Ask { mod_too, whispers }), "{held:?}");
        }
        // nothing held: a plain login, and one that can already read is not logged in again
        let mut asked = None;
        let note = |a| {
            asked = Some(a);
            Ok(())
        };
        ready(|| None, note).unwrap();
        assert_eq!(asked, Some(Ask::default()));
        let can = || {
            Some(Look {
                scopes: Vec::new(),
                me: Some(Me {
                    token: "T".into(),
                    user_id: "1".into(),
                    client_id: "C".into(),
                }),
            })
        };
        assert!(ready(can, |_| panic!("no new login")).unwrap().is_some());
    }

    #[test]
    fn every_page_is_read_in_order_and_a_repeat_is_kept_once() {
        let pages = [
            page(&[("1", "a"), ("2", "b")], Some("c1")),
            page(&[("2", "b"), ("3", "c")], None),
        ];
        let mut seen = Vec::new();
        let got = read_all(|after| {
            seen.push(after.map(str::to_string));
            Ok(pages[seen.len() - 1].clone())
        })
        .unwrap();
        assert_eq!(seen, [None, Some("c1".to_string())]);
        assert_eq!(got.len(), 3);
    }

    #[test]
    fn a_first_page_that_fails_fails_and_a_later_one_leaves_what_was_read() {
        assert!(read_all(|_| Err(())).is_err());
        assert!(read_all(|_| Ok(json!({"data": "x"}))).is_err());
        let mut n = 0;
        let got = read_all(|_| {
            n += 1;
            if n == 1 {
                Ok(page(&[("1", "a")], Some("c1")))
            } else {
                Err(())
            }
        })
        .unwrap();
        assert_eq!(got, [("1".to_string(), "a".to_string())]);
    }

    #[test]
    fn a_list_that_never_ends_stops_at_the_page_cap() {
        let mut n = 0;
        let got = read_all(|_| {
            n += 1;
            Ok(page(&[(&n.to_string(), &format!("u{n}"))], Some("more")))
        })
        .unwrap();
        assert_eq!(got.len(), PAGES);
    }

    #[test]
    fn the_heatsync_people_land_on_the_list_and_it_says_how_many() {
        let people = vec![
            ("11".to_string(), "alpha".to_string()),
            ("12".to_string(), "beta".to_string()),
        ];
        let ids = json!({"ids": {"alpha": {"uid": "11"}, "beta": {"uid": "99"}}});
        let f = crate::hsauth::testkit::Fake::new(vec![Ok((200, ids))]);
        let found = among(f.as_ref(), "https://h.test", &people);
        assert_eq!(found, [("11".to_string(), "alpha".to_string())]);
        assert_eq!(
            f.seen.lock().unwrap()[0].1,
            "https://h.test/api/users/ids?names=alpha,beta"
        );
        assert_eq!(
            f.seen.lock().unwrap()[0].2,
            None,
            "no login rides along: heatsync is only asked who has an account"
        );
        let mut list = Follows::default();
        assert_eq!(keep(&mut list, &found), (1, false));
        assert_eq!(keep(&mut list, &found), (0, false), "again adds nothing");
        assert_eq!(said(2, 1), "read 2 follows · 1 added to your list");
    }

    #[test]
    fn a_refused_lookup_keeps_what_it_found_and_a_full_list_says_so() {
        let people: Vec<Person> = (0..120).map(|i| (i.to_string(), format!("u{i}"))).collect();
        let f = crate::hsauth::testkit::Fake::new(vec![Ok((429, json!({}))), Ok((200, json!({})))]);
        assert!(among(f.as_ref(), "https://h.test", &people).is_empty());
        assert_eq!(f.seen.lock().unwrap().len(), 1, "a refusal stops the walk");
        let mut list = Follows::default();
        let many: Vec<Person> = (0..201).map(|i| (i.to_string(), format!("u{i}"))).collect();
        assert_eq!(keep(&mut list, &many), (200, true));
    }
}
