//! the feed tab's `I` (and `/feed import`): bring your twitch follows in from inside the app. the tab with nobody in
//! it names this key, so a person who only has a twitch login gets to a working follows feed without leaving the app
//! or knowing the command (`heatsync-tui import follows` is the same read, `devfollows`).
//!
//! a login made here already holds the follows permission. one made before lacks it: this key then asks once, in the
//! browser (a code and the page to type it on), for every permission the terminal uses, never one at a time. the read runs on
//! its own thread; the status line says what it is doing, and when it is back the list is kept on this machine
//! (`localfollow`), the follows view reads again and the tab fills, with no restart.

use std::sync::Arc;

use heatsync_core::followimport::may_read;
use heatsync_core::i18n::{tr, trf};
use heatsync_core::TabKind;

use crate::app::{App, Feed};
use crate::devfollows::{self, Read};
use crate::devtools::{self, Me};
use crate::grant::Source;
use crate::hsauth::{self, UreqTransport};
use crate::social::Msg;
use crate::union;

/// `I` on the feed tab. on any other tab the key does nothing.
pub(crate) fn key(app: &mut App) {
    if app
        .channels
        .get(app.focus)
        .is_some_and(|c| c.kind == TabKind::Feed)
    {
        start(app);
    }
}

/// begin the read, or say why it cannot begin. one read at a time.
pub(crate) fn start(app: &mut App) {
    if matches!(app.feed, Feed::Mock(_)) {
        app.status = Some(tr("feedview.demo").into());
        return;
    }
    // a heatsync login follows through the account: this machine's list is not what its feed reads
    if app.hs.is_some() {
        app.status = Some(tr("feedimport.account").into());
        return;
    }
    // never logged in to twitch on this machine (a login that ended still has its source, and says so on the read)
    let Some(src) = app.twitch_src.clone() else {
        app.status = Some(tr("input.status_no_login_twitch").into());
        return;
    };
    if app.special.import_busy {
        // a second press says again what the read is waiting on (the page and the code), not just "working"
        app.status = Some(
            app.special
                .import_said
                .clone()
                .unwrap_or_else(|| tr("input.status_working").into()),
        );
        return;
    }
    app.special.import_busy = true;
    app.special.import_said = None;
    app.status = Some(tr("feedimport.start").into());
    spawn(src, app.special.social_tx.clone());
}

/// the read, on its own thread: its answer comes back as `Msg::FollowsRead`, and what it is doing as `Msg::ImportSay`.
fn spawn(src: Arc<Source>, tx: std::sync::mpsc::Sender<Msg>) {
    // the tests never ask twitch or the site
    if cfg!(test) {
        return;
    }
    std::thread::spawn(move || {
        let got = read(&src, &|t| {
            let _ = tx.send(Msg::ImportSay(t));
        });
        let _ = tx.send(Msg::FollowsRead(got));
    });
}

/// this login's follows: as it is when it may read them, else after twitch is asked.
fn read(src: &Source, say: &dyn Fn(String)) -> Result<Read, String> {
    let base = hsauth::base_url()?;
    let may = |m: Me| may_read(&m.scopes).then_some(m);
    let off = || tr("feedimport.off").to_string();
    let ask = || {
        // the one ask for every permission this login lacks: another feature may have been given it already
        union::ask(
            src,
            &|| devtools::me(src).ok().and_then(may).is_none(),
            |url, code| trf("feedimport.ask", &[("url", url), ("code", code)]),
            say,
        )
        .map_err(|e| if e.is_empty() { off() } else { e })?;
        devtools::me(src).ok().and_then(may).ok_or_else(off)
    };
    devfollows::gather(
        may_of(src)?,
        ask,
        devfollows::helix,
        &UreqTransport,
        &base,
        &mut |t| say(t),
    )
}

/// the login as it is now, when it may read follows (Err = it ended or twitch could not be asked).
fn may_of(src: &Source) -> Result<Option<Me>, String> {
    let me = devtools::me(src)?;
    Ok(may_read(&me.scopes).then_some(me))
}

/// what the read says it is doing (the page to open and the code to type, then the reading): shown now, and kept so
/// a second press can show it again.
pub(crate) fn said(app: &mut App, text: String) {
    if text.is_empty() {
        return;
    }
    app.special.import_said = Some(text.clone());
    app.status = Some(text);
}

/// the read is back: keep the list, say how it went, and read the follows view again so the tab fills.
pub(crate) fn landed(app: &mut App, got: Result<Read, String>) {
    app.special.import_busy = false;
    app.special.import_said = None;
    let read = match got {
        Ok(r) => r,
        Err(why) => {
            app.status = Some(why);
            return;
        }
    };
    let (added, full) = devfollows::keep(&mut app.special.local_follows, &read.found);
    if added > 0 {
        crate::localfollow::save(app);
    }
    // nobody on the list after all of it: the empty tab stops asking for the import (see `feedview::empty`)
    app.special.import_none = app.special.local_follows.is_empty();
    let mut say = if app.special.import_none {
        trf("feedimport.none", &[("total", &read.total.to_string())])
    } else {
        devfollows::said(read.total, added)
    };
    if full {
        say = format!("{say} · {}", tr("input.follow_full"));
    }
    app.status = Some(say);
    if added > 0 {
        crate::feedview::reload(app);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feedview::{empty, tests::live_app, View};
    use crate::grant::tests::FakeNet;
    use crate::grant::{self, Check};
    use heatsync_core::Platform;

    fn read_of(total: usize, ids: &[(&str, &str)]) -> Read {
        Read {
            total,
            found: ids
                .iter()
                .map(|(i, l)| (i.to_string(), l.to_string()))
                .collect(),
        }
    }

    /// a signed-out app on its follows view, read back and settled, with nobody on this machine's list.
    fn nobody() -> App {
        let mut a = live_app(View::Following);
        a.special.local_follows = Default::default();
        a.focus = crate::special::find(&a, TabKind::Feed).unwrap();
        a.special.feed_settled = true;
        a
    }

    fn with_twitch(a: &mut App) {
        let net = Arc::new(FakeNet::default());
        net.checks.lock().unwrap().push(Check::Valid {
            login: "amy".into(),
            client_id: "CID".into(),
            user_id: "77".into(),
            scopes: vec![],
        });
        a.twitch_src = Some(Source::new(
            Platform::Twitch,
            grant::plain("amy", "TOKEN"),
            net,
            None,
        ));
    }

    fn press_i(a: &mut App) {
        crate::feedact::tests::press(a, 'I');
    }

    #[test]
    fn the_empty_signed_out_tab_leads_with_the_live_list_not_the_import_that_refuses() {
        let a = nobody();
        let say = empty(&a).expect("the line");
        assert_eq!(say, tr("feedview.no_follows_out"));
        assert!(say.starts_with("press o for who's live"), "{say}");
        assert!(!say.contains("heatsync-tui"), "{say}");
        // pressing I signed out is what the line no longer sends people to
        let mut b = nobody();
        press_i(&mut b);
        assert_eq!(
            b.status.as_deref(),
            Some(tr("input.status_no_login_twitch"))
        );
    }

    #[test]
    fn with_a_twitch_login_the_empty_tab_names_the_import_key() {
        let mut a = nobody();
        with_twitch(&mut a);
        let say = empty(&a).expect("the line");
        assert_eq!(say, tr("feedview.no_follows"));
        assert!(say.starts_with("press I"), "{say}");
    }

    #[test]
    fn the_key_starts_one_read_and_a_second_press_waits() {
        let mut a = nobody();
        with_twitch(&mut a);
        press_i(&mut a);
        assert!(a.special.import_busy);
        assert_eq!(a.status.as_deref(), Some(tr("feedimport.start")));
        press_i(&mut a);
        assert_eq!(a.status.as_deref(), Some(tr("input.status_working")));
    }

    /// the twitch read's own line, as it comes back from its thread: the page to open and the code to type on it
    fn ask_line() -> String {
        trf(
            "feedimport.ask",
            &[
                (
                    "url",
                    "https://heatsync.example/link/twitch?pair=ab12cd34ef56",
                ),
                ("code", "WXYZ-1234"),
            ],
        )
    }

    /// the footer row of an app, `w` columns wide.
    fn footer(a: &App, w: u16) -> String {
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;
        let mut t = Terminal::new(TestBackend::new(w, 1)).unwrap();
        t.draw(|f| crate::draw::draw_footer(f, f.area(), a, 6, &[]))
            .unwrap();
        let b = t.backend().buffer();
        (0..w).map(|x| b[(x, 0)].symbol()).collect()
    }

    #[test]
    fn the_login_code_is_whole_in_a_narrow_window() {
        let mut a = nobody();
        with_twitch(&mut a);
        press_i(&mut a);
        // what the read's thread says, through the same door it uses
        a.special
            .social_tx
            .send(Msg::ImportSay(ask_line()))
            .unwrap();
        crate::talk::drain(&mut a);
        for w in [40u16, 32] {
            let row = footer(&a, w);
            assert!(row.contains("WXYZ-1234"), "{w} columns: {row:?}");
        }
    }

    #[test]
    fn a_second_press_while_waiting_shows_the_code_again() {
        let mut a = nobody();
        with_twitch(&mut a);
        press_i(&mut a);
        a.special
            .social_tx
            .send(Msg::ImportSay(ask_line()))
            .unwrap();
        crate::talk::drain(&mut a);
        // something else took the status line
        a.status = Some("sent".into());
        press_i(&mut a);
        assert_eq!(a.status.as_deref(), Some(ask_line().as_str()));
        assert!(a.status.as_deref().unwrap().contains("WXYZ-1234"));
        // and once the read is over it is forgotten: the next read starts from its own first words
        landed(&mut a, Err("no".into()));
        assert!(a.special.import_said.is_none());
        press_i(&mut a);
        assert_eq!(a.status.as_deref(), Some(tr("feedimport.start")));
    }

    #[test]
    fn the_key_says_why_when_it_cannot_start() {
        // no twitch login at all
        let mut a = nobody();
        press_i(&mut a);
        assert!(!a.special.import_busy);
        assert_eq!(
            a.status.as_deref(),
            Some(tr("input.status_no_login_twitch"))
        );
        assert!(
            !a.status.as_deref().unwrap().contains("ended"),
            "a login never made did not end"
        );
        // a heatsync login follows through the account
        let mut b = nobody();
        with_twitch(&mut b);
        let f = crate::hsauth::testkit::Fake::new(vec![]);
        b.hs = Some(crate::hsauth::testkit::client(&f));
        press_i(&mut b);
        assert!(!b.special.import_busy);
        assert_eq!(b.status.as_deref(), Some(tr("feedimport.account")));
        // the demo has no twitch to ask
        let mut c = crate::special::tests::app();
        crate::special::add(&mut c, TabKind::Feed);
        c.focus = crate::special::find(&c, TabKind::Feed).unwrap();
        press_i(&mut c);
        assert_eq!(c.status.as_deref(), Some(tr("feedview.demo")));
    }

    #[test]
    fn on_another_tab_the_key_does_nothing() {
        let mut a = nobody();
        with_twitch(&mut a);
        a.focus = a
            .channels
            .iter()
            .position(|c| c.kind != TabKind::Feed)
            .unwrap();
        a.status = None;
        press_i(&mut a);
        assert!(!a.special.import_busy);
        assert_eq!(a.status, None);
    }

    #[test]
    fn the_feed_command_starts_it_too() {
        let mut a = nobody();
        with_twitch(&mut a);
        crate::feedview::run(&mut a, "import");
        assert!(a.special.import_busy);
        assert_eq!(a.status.as_deref(), Some(tr("feedimport.start")));
    }

    #[test]
    fn a_read_that_found_people_keeps_them_and_reads_the_view_again() {
        let mut a = nobody();
        a.special.import_busy = true;
        landed(&mut a, Ok(read_of(12, &[("u9", "bo"), ("u4", "cy")])));
        assert!(!a.special.import_busy);
        assert!(a.special.local_follows.has("u9") && a.special.local_follows.has("u4"));
        assert_eq!(
            a.status.as_deref(),
            Some("read 12 follows · 2 added to your list")
        );
        assert!(
            !a.special.feed_settled,
            "the follows view reads again: the tab fills with no restart"
        );
        // no longer the nobody line: with people on the list it is about their posts
        a.special.feed_settled = true;
        assert_eq!(empty(&a), Some(tr("feedview.follows_none")));
    }

    #[test]
    fn a_read_that_found_nobody_on_heatsync_says_so_and_stops_asking_for_the_import() {
        let mut a = nobody();
        landed(&mut a, Ok(read_of(12, &[])));
        assert_eq!(
            a.status.as_deref(),
            Some("read 12 follows · none are on heatsync yet · /feed hot to see what's hot")
        );
        assert!(a.special.local_follows.is_empty());
        assert!(
            a.special.feed_settled,
            "nothing changed: nothing to read again"
        );
        let say = empty(&a).expect("the line");
        assert_eq!(say, tr("feedview.import_none"));
        assert!(
            say.contains("/feed hot") && !say.contains("press I"),
            "{say}"
        );
        // the follows feed itself stays follows only: nothing from hot is put in it
        assert_eq!(a.special.feed_view, View::Following);
    }

    #[test]
    fn a_list_that_already_has_people_keeps_the_usual_line() {
        let mut a = live_app(View::Following);
        a.focus = crate::special::find(&a, TabKind::Feed).unwrap();
        a.special.feed_settled = true;
        landed(&mut a, Ok(read_of(5, &[])));
        assert!(!a.special.import_none);
        assert_eq!(empty(&a), Some(tr("feedview.follows_none")));
        assert_eq!(a.special.local_follows.len(), 1);
    }

    #[test]
    fn a_read_that_failed_changes_nothing_and_says_why() {
        let mut a = nobody();
        a.special.import_busy = true;
        landed(&mut a, Err(tr("feedimport.off").to_string()));
        assert!(!a.special.import_busy);
        assert_eq!(a.status.as_deref(), Some(tr("feedimport.off")));
        assert!(a.special.local_follows.is_empty());
        assert_eq!(empty(&a), Some(tr("feedview.no_follows_out")));
    }

    #[test]
    fn a_full_list_says_so() {
        let mut a = nobody();
        for i in 0..200 {
            a.special
                .local_follows
                .add(&i.to_string(), &format!("u{i}"));
        }
        landed(&mut a, Ok(read_of(250, &[("999", "extra")])));
        let say = a.status.clone().unwrap();
        assert!(say.ends_with(tr("input.follow_full")), "{say}");
    }

    #[test]
    fn the_message_the_thread_sends_reaches_the_app() {
        let mut a = nobody();
        a.special.import_busy = true;
        a.special
            .social_tx
            .send(Msg::FollowsRead(Ok(read_of(3, &[("u9", "bo")]))))
            .unwrap();
        crate::talk::drain(&mut a);
        assert!(a.special.local_follows.has("u9"));
        assert!(!a.special.import_busy);
    }
}
