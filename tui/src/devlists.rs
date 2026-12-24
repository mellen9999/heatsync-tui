//! the feed tags you follow and the feed posts you save, with no heatsync login: kept on this machine in
//! `~/.config/heatsync/tags` and `~/.config/heatsync/saved` (json, the shape the site, the extension and the
//! desktop app keep: `[{id}]` and `[{id, at}]`, 200 each). `/tags`, `/tags follow`, `#`, `s`, `S` and `/saved`
//! work with the list here when there is no login, and at the next login each entry is moved to the account,
//! one at a time; one leaves the machine only after the account took it. the lists are core's
//! (`heatsync_core::devicelists`); this is the files, the words and the move.

use std::path::{Path, PathBuf};

use heatsync_core::devicelists::{Saved, Set, Tags};
use heatsync_core::feedact as fa;
use heatsync_core::i18n::{tr, trf};
use heatsync_core::localfollows::{verdict, Verdict};
use heatsync_core::slash::TagCmd;
use heatsync_core::social::SavedPage;

use crate::anon::{Anon, Read};
use crate::app::{App, Feed};
use crate::hsauth::Client;
use crate::social::Msg;
use crate::talk;

/// a file bigger than this is not ours; it reads as empty (200 entries is under 10k).
const MAX_FILE: u64 = 256 * 1024;
/// how many saved posts one `/saved` page reads back, and how many are read at once.
const PAGE: usize = 20;
const PARALLEL: usize = 5;

/// tests never reach the real files: they give a path of their own to the `_at` functions.
fn path(name: &str) -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    Some(crate::config::dir()?.join(name))
}

fn read_at(p: &Path) -> String {
    if !std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.len() <= MAX_FILE) {
        return String::new();
    }
    std::fs::read(p).map_or_else(
        |_| String::new(),
        |b| String::from_utf8_lossy(&b).into_owned(),
    )
}

pub(crate) fn load_tags() -> Tags {
    path("tags").map_or_else(Tags::default, |p| Tags::parse(&read_at(&p)))
}

pub(crate) fn load_saved() -> Saved {
    path("saved").map_or_else(Saved::default, |p| Saved::parse(&read_at(&p)))
}

/// `text` kept at `p`; an empty list (`text` of `""`) removes the file, so a person who kept nothing leaves
/// nothing behind. a write that fails is told to the person (the entry is then only on this run's list).
fn keep_at(p: &Path, name: &str, text: Option<String>) {
    match text {
        None => {
            let _ = std::fs::remove_file(p);
        }
        Some(t) => {
            if let Err(e) = crate::usagestore::write_atomic(p, &t) {
                crate::config::save_failed(name, &e);
            }
        }
    }
}

/// only a live run writes (the demo and the tests never touch the real files).
fn live(app: &App) -> bool {
    matches!(app.feed, Feed::Live { .. })
}

fn save_tags(app: &App) {
    if let (true, Some(p)) = (live(app), path("tags")) {
        let t = &app.special.local_tags;
        keep_at(&p, "tags", (!t.is_empty()).then(|| t.render()));
    }
}

fn save_saved(app: &App) {
    if let (true, Some(p)) = (live(app), path("saved")) {
        let s = &app.special.local_saved;
        keep_at(&p, "saved", (!s.is_empty()).then(|| s.render()));
    }
}

/// `/tags`, `/tags follow <t>`, `/tags unfollow <t>` and `#` with no login: the list on this machine.
pub(crate) fn tags(app: &mut App, c: TagCmd) {
    let (tag, on) = match c {
        TagCmd::List => return list_tags(app),
        TagCmd::Follow(t) => (t, true),
        TagCmd::Unfollow(t) => (t, false),
    };
    app.status = Some(match app.special.local_tags.set(&tag, on) {
        Set::Done => {
            save_tags(app);
            trf(
                if on {
                    "tags.followed"
                } else {
                    "tags.unfollowed"
                },
                &[("tag", &tag)],
            )
        }
        Set::Full => tr("tags.full").into(),
        Set::Bad => tr("input.follow_noid").into(),
    });
}

fn list_tags(app: &mut App) {
    let tags = app.special.local_tags.newest();
    if tags.is_empty() {
        app.status = Some(tr("tags.none").into());
        return;
    }
    let mut lines = vec![trf("tags.head", &[("n", &tags.len().to_string())])];
    lines.extend(tags.iter().map(|t| format!("#{t}")));
    if let Some(ch) = app.channels.get_mut(app.focus) {
        for l in lines {
            ch.system(crate::feed::note_row(ch.platform, &l));
        }
    }
}

/// `s` / `S` with no login: the post is kept on this machine, or let go.
pub(crate) fn save(app: &mut App, id: &str, on: bool) {
    let now = crate::clock::now_ms();
    app.status = Some(match app.special.local_saved.set(id, on, now) {
        Set::Done => {
            save_saved(app);
            tr(if on {
                "feedact.saved"
            } else {
                "feedact.unsaved"
            })
            .into()
        }
        Set::Full => tr("feedact.saved_full").into(),
        Set::Bad => tr("feedact.only_feed").into(),
    });
}

/// `/saved [more]` with no login: a page of the posts kept here, newest first, each read back by its id from the
/// public message route. the cursor is how many of the list are behind it (`l20`).
pub(crate) fn saved(app: &mut App, more: bool) {
    let from = if more {
        match app
            .special
            .saved_next
            .as_deref()
            .and_then(|c| c.strip_prefix('l')?.parse::<usize>().ok())
        {
            Some(n) => n,
            None => {
                app.status = Some(tr("feedact.saved_end").into());
                return;
            }
        }
    } else {
        0
    };
    let all = app.special.local_saved.newest();
    let ids: Vec<String> = all.iter().skip(from).take(PAGE).cloned().collect();
    if ids.is_empty() {
        app.status = Some(
            tr(if more {
                "feedact.saved_end"
            } else {
                "feedact.saved_none"
            })
            .into(),
        );
        return;
    }
    if !talk::live(app) {
        app.status = Some(tr("input.talk_no_login").into());
        return;
    }
    let anon = match Anon::new(app.special.public.clone()) {
        Ok(a) => a,
        Err(e) => {
            app.status = Some(e);
            return;
        }
    };
    let tx = app.special.social_tx.clone();
    let total = all.len();
    let _call = std::thread::spawn(move || {
        let (rows, gone, failed) = read_page(&anon, &ids);
        if !gone.is_empty() {
            let _ = tx.send(Msg::SavedGone(gone.clone()));
        }
        // the ones the site no longer has leave the list, so the next page starts that many earlier
        let behind = from + ids.len() - gone.len();
        let next =
            (behind + gone.len() < total && failed < ids.len()).then(|| format!("l{behind}"));
        let _ = tx.send(if rows.is_empty() && failed > 0 {
            Msg::Say(tr("feedact.saved_failed").into())
        } else {
            Msg::Saved(SavedPage {
                rows,
                total: (total - gone.len()) as u64,
                next,
            })
        });
    });
    #[cfg(test)]
    talk::keep_call(_call);
}

/// the rows of one page, in the page's order; the ids the site says are gone; how many reads got no answer.
fn read_page(anon: &Anon, ids: &[String]) -> (Vec<(String, String, String)>, Vec<String>, usize) {
    let (mut rows, mut gone, mut failed) = (Vec::new(), Vec::new(), 0);
    for chunk in ids.chunks(PARALLEL) {
        let got: Vec<Read> = std::thread::scope(|s| {
            let jobs: Vec<_> = chunk
                .iter()
                .map(|id| s.spawn(move || anon.message(id)))
                .collect();
            jobs.into_iter()
                .map(|j| j.join().unwrap_or(Read::Failed))
                .collect()
        });
        for (id, g) in chunk.iter().zip(got) {
            match g {
                Read::Post(v) => match heatsync_core::social::message_row(&v, id) {
                    Some(r) => rows.push(r),
                    None => failed += 1,
                },
                Read::Gone => gone.push(id.clone()),
                Read::Failed => failed += 1,
            }
        }
    }
    (rows, gone, failed)
}

/// posts the site says are gone leave the list.
pub(crate) fn gone(app: &mut App, ids: Vec<String>) {
    if app.hs.is_some() {
        return;
    }
    let n = ids
        .iter()
        .filter(|i| app.special.local_saved.remove(i))
        .count();
    if n > 0 {
        save_saved(app);
    }
}

/// the move to the account, when the terminal starts logged in: each tag and each saved post is asked for, one
/// at a time, on its own thread, oldest first so the account's list ends up in the same order. what the
/// account took (or never could) comes back as `Msg::DeviceMoved`.
pub(crate) fn merge(app: &App) {
    let (tags, saved) = (
        app.special.local_tags.oldest(),
        app.special.local_saved.oldest(),
    );
    if tags.is_empty() && saved.is_empty() {
        return;
    }
    if let Some(c) = talk::client(app) {
        talk::spawn(app, c, move |c| move_all(c, tags, saved));
    }
}

fn move_all(c: &Client, tags: Vec<String>, saved: Vec<String>) -> Msg {
    let (mut moved_tags, mut moved_saved) = (Vec::new(), Vec::new());
    'run: {
        for t in tags {
            match settle(
                c.call("POST", &fa::tag_follow_path(&t), None)
                    .map_or(0, |r| r.0),
            ) {
                Some(true) => moved_tags.push(t),
                Some(false) => {}
                None => break 'run,
            }
        }
        for id in saved {
            match settle(
                c.call("POST", &fa::bookmark_path(&id), None)
                    .map_or(0, |r| r.0),
            ) {
                Some(true) => moved_saved.push(id),
                Some(false) => {}
                None => break 'run,
            }
        }
    }
    Msg::DeviceMoved {
        tags: moved_tags,
        saved: moved_saved,
    }
}

/// what one answer means: Some(true) = it left the machine, Some(false) = kept for next time, None = the run
/// ends (too fast, no answer, not really logged in, or a login without the account permission).
fn settle(status: u16) -> Option<bool> {
    match (verdict(status), status) {
        (_, 0 | 403) => None,
        (Verdict::Leave, _) => Some(true),
        (Verdict::Keep, _) => Some(false),
        (Verdict::Stop, _) => None,
    }
}

/// the move answered: those are off the lists, and the person is told how many.
pub(crate) fn moved(app: &mut App, tags: Vec<String>, saved: Vec<String>) {
    let n = tags
        .iter()
        .filter(|t| app.special.local_tags.remove(t))
        .count()
        + saved
            .iter()
            .filter(|i| app.special.local_saved.remove(i))
            .count();
    if n > 0 {
        save_tags(app);
        save_saved(app);
        // a cursor of this machine's list means nothing to the account's
        app.special.saved_next = None;
        app.status = Some(trf("input.kept_moved", &[("n", &n.to_string())]));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feedact::tests::{on_a_post, press};
    use crate::hsauth::testkit::Fake;
    use crate::hsauth::Transport;
    use serde_json::{json, Value};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    /// a public site that answers by the post asked for (the reads run side by side, so an answer cannot
    /// depend on their order); what was asked is kept.
    struct Site {
        posts: Vec<(&'static str, &'static str)>,
        asked: Mutex<Vec<String>>,
    }

    impl Transport for Site {
        fn call(
            &self,
            _m: &str,
            url: &str,
            bearer: Option<&str>,
            _b: Option<&Value>,
        ) -> Result<(u16, Value), String> {
            assert!(bearer.is_none(), "a public read carries no login");
            self.asked.lock().unwrap().push(url.to_string());
            let id = url.rsplit('/').next().unwrap_or_default();
            Ok(match self.posts.iter().find(|p| p.0 == id) {
                Some((id, text)) => (
                    200,
                    json!({"base36_id": id, "username": "amy", "content": text}),
                ),
                None if id == "boom" => (503, json!({})),
                None => (404, json!({"error": "not found"})),
            })
        }
    }

    /// signed out, on a live run, with a post under the cursor.
    fn out(f: &Arc<Fake>) -> App {
        let mut a = on_a_post(f, true);
        a.hs = None;
        a
    }

    fn notes(a: &App) -> Vec<String> {
        a.channels[0]
            .messages
            .iter()
            .filter_map(|m| m.note.as_ref().map(|n| n.what.clone()))
            .collect()
    }

    #[test]
    fn signed_out_a_tag_follow_is_kept_here_sends_nothing_and_a_repeat_is_quiet() {
        let f = Fake::new(vec![]);
        let mut a = out(&f);
        a.special.public = f.clone();
        tags(&mut a, TagCmd::Follow("linux".into()));
        assert_eq!(
            a.status.as_deref(),
            Some(trf("tags.followed", &[("tag", "linux")]).as_str())
        );
        tags(&mut a, TagCmd::Follow("rust".into()));
        tags(&mut a, TagCmd::Follow("rust".into()));
        assert_eq!(a.special.local_tags.newest(), ["rust", "linux"]);
        tags(&mut a, TagCmd::List);
        let n = notes(&a);
        assert_eq!(
            n[n.len() - 3..],
            [
                trf("tags.head", &[("n", "2")]),
                "#rust".into(),
                "#linux".into()
            ]
        );
        tags(&mut a, TagCmd::Unfollow("linux".into()));
        assert_eq!(
            a.status.as_deref(),
            Some(trf("tags.unfollowed", &[("tag", "linux")]).as_str())
        );
        assert_eq!(a.special.local_tags.newest(), ["rust"]);
        assert!(f.seen.lock().unwrap().is_empty(), "no request signed out");
    }

    #[test]
    fn the_commands_and_the_hash_key_reach_the_device_list_when_there_is_no_login() {
        let f = Fake::new(vec![]);
        let mut a = out(&f);
        crate::tagact::command(&mut a, TagCmd::Follow("linux".into()));
        assert!(a.special.local_tags.has("linux"));
        a.channels[0].messages.back_mut().unwrap().text = "good #Rust day".into();
        press(&mut a, '#');
        assert!(a.special.local_tags.has("rust"), "{:?}", a.status);
        // the demo asks nothing and keeps nothing
        let mut demo = crate::special::tests::app();
        crate::tagact::command(&mut demo, TagCmd::Follow("linux".into()));
        assert_eq!(demo.status.as_deref(), Some(tr("input.talk_no_login")));
        assert!(demo.special.local_tags.is_empty());
        assert!(f.seen.lock().unwrap().is_empty());
    }

    #[test]
    fn a_full_device_says_so_and_keeps_what_it_has() {
        let f = Fake::new(vec![]);
        let mut a = out(&f);
        for i in 0..heatsync_core::devicelists::CAP {
            tags(&mut a, TagCmd::Follow(format!("tag{i}")));
        }
        tags(&mut a, TagCmd::Follow("extra".into()));
        assert_eq!(a.status.as_deref(), Some(tr("tags.full")));
        assert!(!a.special.local_tags.has("extra"));
        for i in 0..heatsync_core::devicelists::CAP {
            save(&mut a, &format!("p{i}"), true);
        }
        save(&mut a, "extra", true);
        assert_eq!(a.status.as_deref(), Some(tr("feedact.saved_full")));
        assert!(!a.special.local_saved.has("extra"));
    }

    #[test]
    fn s_and_capital_s_keep_and_let_go_of_the_post_on_this_machine() {
        let f = Fake::new(vec![]);
        let mut a = out(&f);
        press(&mut a, 's');
        assert_eq!(a.status.as_deref(), Some(tr("feedact.saved")));
        assert_eq!(a.special.local_saved.oldest(), ["k3x9"]);
        press(&mut a, 'S');
        assert_eq!(a.status.as_deref(), Some(tr("feedact.unsaved")));
        assert!(a.special.local_saved.is_empty());
        assert!(f.seen.lock().unwrap().is_empty(), "no request signed out");
        // a chat line is no feed post: nothing kept
        let mut chat = on_a_post(&f, false);
        chat.hs = None;
        press(&mut chat, 's');
        assert!(chat.special.local_saved.is_empty());
    }

    fn drained(a: &mut App) {
        crate::talk::finish_calls();
        crate::talk::drain(a);
    }

    #[test]
    fn saved_reads_the_posts_back_by_id_drops_the_gone_and_pages_on() {
        let f = Fake::new(vec![]);
        let mut a = out(&f);
        let posts = vec![("a1", "first"), ("b2", "second"), ("c3", "third")];
        let site = Arc::new(Site {
            posts,
            asked: Mutex::new(vec![]),
        });
        a.special.public = site.clone();
        for id in ["old", "a1", "b2", "c3"] {
            save(&mut a, id, true);
        }
        saved(&mut a, false);
        drained(&mut a);
        let n = notes(&a);
        assert_eq!(
            n[0],
            trf("feedact.saved_head", &[("n", "3"), ("total", "3")])
        );
        assert_eq!(
            n[1..],
            ["c3  amy: third", "b2  amy: second", "a1  amy: first"],
            "newest first"
        );
        assert!(
            !a.special.local_saved.has("old"),
            "a post the site no longer has leaves the list"
        );
        assert!(site
            .asked
            .lock()
            .unwrap()
            .iter()
            .all(|u| u.contains("/api/messages/")));
        assert_eq!(a.special.saved_next, None, "that was all of it");
        saved(&mut a, true);
        assert_eq!(a.status.as_deref(), Some(tr("feedact.saved_end")));
    }

    #[test]
    fn a_long_list_comes_a_page_at_a_time_and_an_unanswered_read_keeps_the_post() {
        let f = Fake::new(vec![]);
        let mut a = out(&f);
        let site = Arc::new(Site {
            posts: vec![],
            asked: Mutex::new(vec![]),
        });
        a.special.public = site.clone();
        for i in 0..PAGE + 3 {
            save(&mut a, &format!("p{i}"), true);
        }
        saved(&mut a, false);
        drained(&mut a);
        // the site said 404 for the first page: those twenty left the list, three are still behind them
        assert_eq!(a.special.local_saved.oldest().len(), 3);
        assert_eq!(
            a.special.saved_next.as_deref(),
            Some("l0"),
            "the next page starts where the gone ones were"
        );
        saved(&mut a, true);
        drained(&mut a);
        assert!(a.special.local_saved.is_empty());
        // a read with no answer leaves the post and says the list could not load
        a.special.local_saved.set("boom", true, 1);
        saved(&mut a, false);
        drained(&mut a);
        assert!(a.special.local_saved.has("boom"));
        assert_eq!(a.status.as_deref(), Some(tr("feedact.saved_failed")));
    }

    fn signed_in(f: &Arc<Fake>, tags: &[&str], saved: &[&str]) -> App {
        let mut a = on_a_post(f, true);
        for t in tags {
            a.special.local_tags.set(t, true);
        }
        for s in saved {
            a.special.local_saved.set(s, true, 1);
        }
        a
    }

    fn moved_answer(a: &mut App) {
        let m = a
            .special
            .social_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("the move answered");
        a.special.social_tx.send(m).unwrap();
        crate::talk::drain(a);
    }

    #[test]
    fn a_login_moves_each_one_oldest_first_and_only_what_the_account_took_leaves() {
        let f = Fake::new(vec![
            Ok((200, json!({}))),
            Ok((409, json!({}))),
            Ok((404, json!({}))),
            Ok((200, json!({}))),
            Ok((503, json!({}))),
            Ok((200, json!({}))),
        ]);
        let mut a = signed_in(&f, &["linux", "rust", "gone"], &["a1", "b2", "c3"]);
        merge(&a);
        moved_answer(&mut a);
        assert!(
            a.special.local_tags.is_empty(),
            "taken, already there and never-to-be all leave"
        );
        assert_eq!(
            a.special.local_saved.oldest(),
            ["b2"],
            "a hiccup stays for the next login"
        );
        assert_eq!(
            a.status.as_deref(),
            Some(trf("input.kept_moved", &[("n", "5")]).as_str())
        );
        let s = f.seen.lock().unwrap();
        let asked: Vec<(&str, &str)> = s
            .iter()
            .map(|s| (s.0.as_str(), s.1.trim_start_matches("https://h.test")))
            .collect();
        assert_eq!(
            asked,
            [
                ("POST", "/api/cli/tags/linux/follow"),
                ("POST", "/api/cli/tags/rust/follow"),
                ("POST", "/api/cli/tags/gone/follow"),
                ("POST", "/api/cli/bookmarks/a1"),
                ("POST", "/api/cli/bookmarks/b2"),
                ("POST", "/api/cli/bookmarks/c3"),
            ]
        );
        assert!(s.iter().all(|s| s.2.as_deref() == Some("hscli_SECRET")));
    }

    #[test]
    fn too_fast_no_answer_or_no_permission_ends_the_move_and_keeps_the_rest() {
        for st in [429, 401, 403] {
            let f = Fake::new(vec![Ok((200, json!({}))), Ok((st, json!({})))]);
            let mut a = signed_in(&f, &["linux", "rust", "irl"], &["a1"]);
            merge(&a);
            moved_answer(&mut a);
            assert_eq!(a.special.local_tags.oldest(), ["rust", "irl"], "{st}");
            assert_eq!(a.special.local_saved.oldest(), ["a1"], "{st}");
            assert_eq!(f.seen.lock().unwrap().len(), 2, "no third call after {st}");
        }
        // a second login picks the rest up with nothing doubled
        let f = Fake::new(vec![Ok((409, json!({}))), Ok((200, json!({})))]);
        let mut a = signed_in(&f, &["rust"], &["a1"]);
        merge(&a);
        moved_answer(&mut a);
        assert!(a.special.local_tags.is_empty() && a.special.local_saved.is_empty());
        merge(&a);
        assert_eq!(
            f.seen.lock().unwrap().len(),
            2,
            "an empty list asks nothing"
        );
    }

    #[test]
    fn nothing_to_move_makes_no_call_and_says_nothing() {
        let f = Fake::new(vec![]);
        let a = signed_in(&f, &[], &[]);
        merge(&a);
        assert!(f.seen.lock().unwrap().is_empty() && a.status.is_none());
    }

    #[test]
    fn the_files_read_back_as_written_and_junk_or_a_huge_file_is_an_empty_list() {
        let d = std::env::temp_dir().join(format!("hs-dl-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let (tp, sp) = (d.join("tags"), d.join("saved"));
        let (mut t, mut s) = (Tags::default(), Saved::default());
        t.set("linux", true);
        s.set("a1", true, 42);
        keep_at(&tp, "tags", Some(t.render()));
        keep_at(&sp, "saved", Some(s.render()));
        assert_eq!(Tags::parse(&read_at(&tp)), t);
        assert_eq!(Saved::parse(&read_at(&sp)), s);
        keep_at(&tp, "tags", None);
        assert!(!tp.exists(), "an empty list leaves no file");
        std::fs::write(&sp, "x".repeat(300_000)).unwrap();
        assert!(Saved::parse(&read_at(&sp)).is_empty());
        assert!(Tags::parse(&read_at(&d.join("missing"))).is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }
}
