//! `heatsync-tui import follows` and the feed tab's `I` (`feedimport`): your twitch follows, read at twitch itself with the terminal's own twitch
//! login (twitch's official api: Get Followed Channels), and the ones who have a heatsync account put on the
//! follow list kept on this machine (`localfollow`), where the chat reads it and an account takes it at login.
//! heatsync is asked only which of the names have an account, and keeps nothing.
//!
//! the first `login twitch` never asks for the follows read. this command asks first, in plain words, and only
//! then runs the login again with that one permission more (`platlogin::login_with`). a login that is not finished
//! leaves the one already held as it was. the read itself (`gather`) is the same for both: the command asks at the
//! terminal, the app asks in the browser while it runs.

use heatsync_core::followimport::{helix_page, may_read, on_heatsync, Person};
use heatsync_core::i18n::{tr, trf};
use heatsync_core::localfollows::{Added, Follows};
use heatsync_core::Platform;
use serde_json::Value;

use crate::devtools::{self, Me};
use crate::grant::{agent, FileStore, Source, Store};
use crate::hsauth::{self, Transport};
use crate::platlogin;

const HELIX: &str = "https://api.twitch.tv/helix/channels/followed";
/// a page is 100 follows; this many pages is far more than a list of 200 can use
const PAGES: usize = 20;
/// names the public id lookup takes in one call
const BATCH: usize = 50;
const MAX_BODY: u64 = 2 << 20;

/// the login held on disk, as twitch vouches for it when it may read follows: None = none held, ended, or it
/// was never given the follows read.
fn held_me() -> Option<Me> {
    let held = FileStore::standard()?.load(Platform::Twitch)?;
    let me = devtools::me(&Source::standard(Platform::Twitch, held)).ok()?;
    (may_read(&me.scopes) && !me.client_id.is_empty() && !me.user_id.is_empty()).then_some(me)
}

/// what a read found: how many follows twitch named, and the ones who have a heatsync account.
#[derive(Debug, PartialEq)]
pub(crate) struct Read {
    pub total: usize,
    pub found: Vec<Person>,
}

/// the whole read. `first` = a login that may read follows already (None = it has to be asked for: `ask` makes
/// one, and says why when it cannot); then every page of follows, then which of them have an account. `say` is told
/// what is happening in plain words. a failure is the words for it, and changes nothing.
pub(crate) fn gather(
    first: Option<Me>,
    ask: impl FnOnce() -> Result<Me, String>,
    page: impl FnMut(&Me, Option<&str>) -> Result<Value, ()>,
    t: &dyn Transport,
    base: &str,
    say: &mut dyn FnMut(String),
) -> Result<Read, String> {
    let me = match first {
        Some(me) => me,
        None => ask()?,
    };
    say(tr("feedimport.reading").into());
    let mut page = page;
    let people =
        read_all(|after| page(&me, after)).map_err(|()| tr("follows.failed").to_string())?;
    let found = among(t, base, &people);
    Ok(Read {
        total: people.len(),
        found,
    })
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

pub(crate) fn helix(me: &Me, after: Option<&str>) -> Result<Value, ()> {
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
pub(crate) fn keep(list: &mut Follows, found: &[Person]) -> (usize, bool) {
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
pub(crate) fn said(total: usize, added: usize) -> String {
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
    let ask = || {
        // never asked (or no login at all, or one twitch turned down): say so in plain words, then ask once
        println!("{}\n", tr("follows.ask"));
        platlogin::login_with(Platform::Twitch, true, Default::default())
            .map_err(|e| e.to_string())?;
        held_me().ok_or_else(|| tr("follows.failed").to_string())
    };
    let base = hsauth::base_url().unwrap_or_else(|e| fail(e));
    let got = gather(
        held_me(),
        ask,
        helix,
        &hsauth::UreqTransport,
        &base,
        &mut |_| {},
    );
    let read = got.unwrap_or_else(|e| fail(e));
    let mut list = crate::localfollow::load();
    let (added, full) = keep(&mut list, &read.found);
    crate::localfollow::save_list(&list);
    println!("{}", said(read.total, added));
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

    fn me(scopes: &[&str]) -> Me {
        Me {
            token: "T".into(),
            client_id: "C".into(),
            user_id: "7".into(),
            scopes: scopes.iter().map(|s| s.to_string()).collect(),
        }
    }

    const FOLLOWS: &str = "user:read:follows";

    #[test]
    fn a_login_that_may_read_follows_is_never_asked_again() {
        let ids = json!({"ids": {"a": {"uid": "1"}}});
        let f = crate::hsauth::testkit::Fake::new(vec![Ok((200, ids))]);
        let mut said = Vec::new();
        let got = gather(
            Some(me(&[FOLLOWS])),
            || panic!("the ask was made though the login may read follows"),
            |_, _| Ok(page(&[("1", "a"), ("2", "b")], None)),
            f.as_ref(),
            "https://h.test",
            &mut |t| said.push(t),
        )
        .unwrap();
        assert_eq!(
            got,
            Read {
                total: 2,
                found: vec![("1".to_string(), "a".to_string())]
            }
        );
        assert_eq!(said, [tr("feedimport.reading")]);
    }

    #[test]
    fn a_login_without_the_permission_asks_once_and_reads_with_what_it_got() {
        let f = crate::hsauth::testkit::Fake::new(vec![Ok((200, json!({})))]);
        let mut asked = 0;
        let mut token = String::new();
        let got = gather(
            None,
            || {
                asked += 1;
                Ok(me(&[FOLLOWS]))
            },
            |m, _| {
                token = m.token.clone();
                Ok(page(&[("1", "a")], None))
            },
            f.as_ref(),
            "https://h.test",
            &mut |_| {},
        )
        .unwrap();
        assert_eq!((asked, token.as_str(), got.total), (1, "T", 1));
    }

    #[test]
    fn a_refused_ask_reads_nothing_and_says_why() {
        let f = crate::hsauth::testkit::Fake::new(vec![]);
        let got = gather(
            None,
            || Err("not given".into()),
            |_, _| panic!("a read was made with no permission"),
            f.as_ref(),
            "https://h.test",
            &mut |_| {},
        );
        assert_eq!(got, Err("not given".to_string()));
        assert!(
            f.seen.lock().unwrap().is_empty(),
            "heatsync was never asked"
        );
        // twitch not answering the first page is a failed read too
        let g = gather(
            Some(me(&[FOLLOWS])),
            || unreachable!(),
            |_, _| Err(()),
            f.as_ref(),
            "https://h.test",
            &mut |_| {},
        );
        assert_eq!(g, Err(tr("follows.failed").to_string()));
    }
}
