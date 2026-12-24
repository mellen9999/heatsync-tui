//! what a heatsync feed post answers to from the message cursor: `+` upvotes it (again takes the vote
//! back), `s` saves it and `S` unsaves, `R` and `!` start `/react` and `/report` with the post's id in
//! the box. only a feed post has these: a chat line says so and nothing is sent. every one goes over the
//! heatsync login on its own thread, and its answer is one line for the status bar. a missing permission
//! says how to get it (never logs out); only a dead login does.

use heatsync_core::feedact as fa;
use heatsync_core::i18n::{tr, trf};
use heatsync_core::TabKind;
use serde_json::Value;

use crate::anon::Anon;
use crate::app::App;
use crate::hsauth::Client;
use crate::social::{fail, Msg};
use crate::talk;

impl Client {
    /// one call; a 200 answer, or the words for why not. `chat` = the route needs the chat permission,
    /// otherwise the account one (the saved list is the person's own).
    fn act(
        &self,
        method: &str,
        path: &str,
        body: Option<Value>,
        chat: bool,
    ) -> Result<Value, String> {
        match self.call(method, path, body)? {
            (200, v) => Ok(v),
            (st, v) => Err(fail(self.base(), st, &v, chat)),
        }
    }
}

/// the feed post under the cursor, by the id the routes take (none on a chat line, an event or no line).
pub(crate) fn post_here(app: &App) -> Option<String> {
    let on_feed = app
        .channels
        .get(app.focus)
        .is_some_and(|c| c.kind == TabKind::Feed);
    crate::input::cursor_line(app)
        .filter(|m| m.note.is_none())
        .and_then(|m| m.id.clone())
        .filter(|id| on_feed && fa::post_id(id))
}

/// the feed post under the cursor; a chat line (or none) says so.
pub(crate) fn post(app: &mut App) -> Option<String> {
    let id = post_here(app);
    if id.is_none() {
        app.status = Some(tr("feedact.only_feed").into());
    }
    id
}

/// run `f` on the login's own thread; no login says how to get one.
fn run<F>(app: &mut App, f: F)
where
    F: FnOnce(&Client) -> String + Send + 'static,
{
    match talk::client(app) {
        Some(c) => talk::spawn(app, c, move |c| Msg::Say(f(c))),
        None => app.status = Some(tr("input.talk_no_login").into()),
    }
}

/// `+`: upvote the post (the route toggles: a second press takes the vote back).
pub(crate) fn vote(app: &mut App) {
    let Some(id) = post(app) else { return };
    run(app, move |c| {
        match c.act("POST", &fa::vote_path(&id), Some(fa::vote_body()), true) {
            Ok(v) => tr(if fa::voted(&v) {
                "feedact.voted"
            } else {
                "feedact.unvoted"
            })
            .into(),
            Err(e) => e,
        }
    });
}

/// `s` / `S`: save the post to your saved list, or take it off.
pub(crate) fn save(app: &mut App, on: bool) {
    let Some(id) = post(app) else { return };
    // no login: the post is kept on this machine until an account can take it (a live run only)
    if talk::client(app).is_none() && talk::live(app) {
        return crate::devlists::save(app, &id, on);
    }
    run(app, move |c| {
        let method = if on { "POST" } else { "DELETE" };
        match c.act(method, &fa::bookmark_path(&id), None, false) {
            Ok(v) => tr(if fa::saved(&v) {
                "feedact.saved"
            } else {
                "feedact.unsaved"
            })
            .into(),
            Err(e) => e,
        }
    });
}

/// `!` / `R` / `Q`: the command with the post's id in the box, and what is left to type said in the status.
pub(crate) fn start(app: &mut App, cmd: &str) {
    let Some(id) = post(app) else { return };
    // a quote names its post by letters and digits alone: the one a feed row carries always does
    if cmd == "quote" && !fa::quote_id(&id) {
        app.status = Some(tr("feedact.only_feed").into());
        return;
    }
    crate::input::prefill(app, &format!("/{cmd} {id} "));
    app.status = Some(
        tr(match cmd {
            "quote" => "slash.usage_quote",
            "report" => "slash.usage_report",
            _ => "slash.usage_react",
        })
        .into(),
    );
}

/// `Q`: a feed post starts a quote of it; a chat line starts a feed post that quotes its log link, the
/// site's quote to feed (the post's link card is the quoted line).
pub(crate) fn quote_key(app: &mut App) {
    let on_feed = app
        .channels
        .get(app.focus)
        .is_some_and(|c| c.kind == TabKind::Feed);
    let said =
        crate::input::cursor_line(app).is_some_and(|m| m.note.is_none() && !m.user.is_empty());
    if on_feed || !said {
        return start(app, "quote");
    }
    match crate::copyto::line_link(app) {
        Some(link) => {
            crate::input::prefill(app, &format!("/op {link} "));
            app.status = Some(tr("slash.usage_op").into());
        }
        None => app.status = Some(tr("copy.no_link").into()),
    }
}

/// `/saved [more]`: your saved posts, printed into the tab you are in, newest first, a page at a time.
pub(crate) fn saved(app: &mut App, more: bool) {
    let cursor = if more {
        match app.special.saved_next.clone() {
            Some(c) => Some(c),
            None => {
                app.status = Some(tr("feedact.saved_end").into());
                return;
            }
        }
    } else {
        None
    };
    let Some(c) = talk::client(app) else {
        if talk::live(app) {
            return crate::devlists::saved(app, more);
        }
        app.status = Some(tr("input.talk_no_login").into());
        return;
    };
    talk::spawn(app, c, move |c| match c.saved(cursor.as_deref()) {
        Ok(page) => Msg::Saved(page),
        Err(e) => Msg::Say(e),
    });
}

/// a page of saved posts arrived: its rows go into the tab you are in, one note each, and the next page is kept.
pub(crate) fn show_saved(app: &mut App, page: heatsync_core::social::SavedPage) {
    app.special.saved_next = page.next.clone();
    if page.rows.is_empty() {
        app.status = Some(tr("feedact.saved_none").into());
        return;
    }
    let mut lines = vec![trf(
        "feedact.saved_head",
        &[
            ("n", &page.rows.len().to_string()),
            ("total", &page.total.to_string()),
        ],
    )];
    lines.extend(page.rows.iter().map(|(id, who, text)| {
        if who.is_empty() {
            format!("{id}  {text}")
        } else {
            format!("{id}  {who}: {text}")
        }
    }));
    if page.next.is_some() {
        lines.push(tr("feedact.saved_more").into());
    }
    if let Some(ch) = app.channels.get_mut(app.focus) {
        for l in lines {
            ch.system(crate::feed::note_row(ch.platform, &l));
        }
    }
}

/// `/pinned`: the posts heatsync's admins pinned, read from the server (no login needed) and listed in
/// the tab you are in the way `/saved` lists yours. the demo asks nothing of the network.
pub(crate) fn pinned(app: &mut App) {
    if matches!(app.feed, crate::app::Feed::Mock(_)) {
        app.status = Some(tr("feedact.pinned_demo").into());
        return;
    }
    let tx = app.special.social_tx.clone();
    std::thread::spawn(move || {
        let _ = tx.send(Msg::Pinned(crate::http::pinned_posts()));
    });
}

/// the pinned posts arrived: a head line and one row each, into the tab you are in.
pub(crate) fn show_pinned(app: &mut App, rows: Option<Vec<(String, String, String)>>) {
    let rows = match rows {
        None => {
            app.status = Some(tr("feedact.pinned_failed").into());
            return;
        }
        Some(r) if r.is_empty() => {
            app.status = Some(tr("feedact.pinned_none").into());
            return;
        }
        Some(r) => r,
    };
    let mut lines = vec![trf(
        "feedact.pinned_head",
        &[("n", &rows.len().to_string())],
    )];
    lines.extend(rows.iter().map(|(id, who, text)| match who.is_empty() {
        true => format!("{id}  {text}"),
        false => format!("{id}  {who}: {text}"),
    }));
    if let Some(ch) = app.channels.get_mut(app.focus) {
        for l in lines {
            ch.system(crate::feed::note_row(ch.platform, &l));
        }
    }
    app.status = None;
}

/// one report. over the login when there is one; with none, through the site's no-account door (every
/// reason: they go to the moderators' queue, never toward a hide). a refusal is said in plain words.
fn file(app: &mut App, body: Value) {
    let said = |r: Result<Value, String>| -> String {
        match r {
            Ok(v) if fa::already_reported(&v) => tr("feedact.reported_again").into(),
            Ok(_) => tr("feedact.reported").into(),
            Err(e) => e,
        }
    };
    if let Some(c) = talk::client(app) {
        return talk::spawn(app, c, move |c| {
            Msg::Say(said(c.act("POST", fa::REPORT_PATH, Some(body), true)))
        });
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
    std::thread::spawn(move || {
        let _ = tx.send(Msg::Say(said(anon.report(&body))));
    });
}

/// `/report <post> <reason> [details]`.
pub(crate) fn report(app: &mut App, id: String, reason: &'static str, details: String) {
    file(app, fa::report_body(&id, reason, &details));
}

/// `r` on a card: report the person (their heatsync id) for one of the route's reasons.
pub(crate) fn report_user(app: &mut App, id: String, reason: &'static str, details: String) {
    file(app, fa::report_user_body(&id, reason, &details));
}

/// `/react <post> <emote>`: react with one of your own emotes; the route says it was already there
/// and the reaction is taken back, the way the site's own button works.
pub(crate) fn react(app: &mut App, id: String, emote: String) {
    run(app, move |c| {
        let rows = match c.emote_call("GET", "/api/cli/emotes", None) {
            Ok(v) => v,
            Err(r) => return r.words,
        };
        let Some(eid) = fa::inventory_emote_id(&rows, &emote) else {
            return trf("feedact.no_emote", &[("emote", &emote)]);
        };
        let said = |key: &str| trf(key, &[("emote", &emote)]);
        match c.act(
            "POST",
            &fa::react_path(&id),
            Some(fa::react_body(eid)),
            true,
        ) {
            Ok(v) if fa::reaction_added(&v) => said("feedact.reacted"),
            Ok(_) => match c.act("DELETE", &fa::unreact_path(&id, eid), None, true) {
                Ok(_) => said("feedact.unreacted"),
                Err(e) => e,
            },
            Err(e) => e,
        }
    });
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::app::{Feed, InputMode};
    use crate::hsauth::testkit::{client, Fake};
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use heatsync_core::{scroll, Message, Platform};
    use serde_json::json;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    /// one row under the cursor, on a feed tab (`feed`) or a chat tab, with `hs` as its login.
    pub(crate) fn on_a_post(f: &Arc<Fake>, feed: bool) -> App {
        let mut a = crate::special::tests::app();
        a.feed = Feed::Live {
            rx: std::sync::mpsc::channel().1,
            start: Instant::now(),
            connected: true,
        };
        a.hs = Some(client(f));
        if feed {
            a.channels[0].kind = TabKind::Feed;
        }
        a.channels[0].record(
            Message {
                platform: Platform::Twitch,
                user: "amy".into(),
                text: "a post".into(),
                color: None,
                badges: Vec::new(),
                id: Some("k3x9".into()),
                gone: None,
                reply_to: None,
                note: None,
                extra: Default::default(),
                emotes: None,
                tags: Vec::new(),
                heat: 0.0,
                uid: None,
            },
            0,
        );
        a.focus = 0;
        a.mode = InputMode::Cursor;
        a.cursor = scroll::abs_of(a.channels[0].seq, 1, 0);
        a
    }

    pub(crate) fn press(a: &mut App, c: char) {
        let mods = if c.is_uppercase() || c == '+' || c == '!' {
            KeyModifiers::SHIFT
        } else {
            KeyModifiers::NONE
        };
        crate::input::handle_key(a, KeyEvent::new(KeyCode::Char(c), mods));
    }

    /// the call's answer through the app's own drain, and what the status bar says.
    pub(crate) fn said(a: &mut App) -> String {
        let m = a
            .special
            .social_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("the call answered");
        a.special.social_tx.send(m).unwrap();
        talk::drain(a);
        a.status.clone().unwrap_or_default()
    }

    pub(crate) fn seen(f: &Arc<Fake>) -> Vec<(String, String, Option<Value>)> {
        f.seen
            .lock()
            .unwrap()
            .iter()
            .map(|s| (s.0.clone(), s.1.replace("https://h.test", ""), s.3.clone()))
            .collect()
    }

    fn ok(v: Value) -> Result<(u16, Value), String> {
        Ok((200, v))
    }

    #[test]
    fn plus_upvotes_the_post_and_again_takes_the_vote_back() {
        let f = Fake::new(vec![
            ok(json!({"success": true, "action": "added", "upvotes": 4})),
            ok(json!({"success": true, "action": "removed", "upvotes": 3})),
        ]);
        let mut a = on_a_post(&f, true);
        press(&mut a, '+');
        assert_eq!(said(&mut a), tr("feedact.voted"));
        press(&mut a, '+');
        assert_eq!(said(&mut a), tr("feedact.unvoted"));
        let s = seen(&f);
        assert_eq!(s.len(), 2);
        for c in &s {
            assert_eq!(c.0, "POST");
            assert_eq!(c.1, "/api/cli/messages/k3x9/vote");
            assert_eq!(c.2, Some(json!({"vote_type": 1})));
        }
    }

    #[test]
    fn s_saves_and_capital_s_unsaves_under_the_account_permission() {
        let f = Fake::new(vec![
            ok(json!({"success": true, "bookmarked": true, "total_bookmarks": 1})),
            ok(json!({"success": true, "bookmarked": false, "total_bookmarks": 0})),
        ]);
        let mut a = on_a_post(&f, true);
        press(&mut a, 's');
        assert_eq!(said(&mut a), tr("feedact.saved"));
        press(&mut a, 'S');
        assert_eq!(said(&mut a), tr("feedact.unsaved"));
        let s = seen(&f);
        assert_eq!(
            (s[0].0.as_str(), s[0].1.as_str(), s[0].2.as_ref()),
            ("POST", "/api/cli/bookmarks/k3x9", None)
        );
        assert_eq!(
            (s[1].0.as_str(), s[1].1.as_str(), s[1].2.as_ref()),
            ("DELETE", "/api/cli/bookmarks/k3x9", None)
        );
    }

    #[test]
    fn a_report_sends_the_reason_and_details_and_says_when_it_was_already_filed() {
        let f = Fake::new(vec![
            ok(json!({"success": true})),
            ok(json!({"success": true, "message": "Already reported"})),
        ]);
        let mut a = on_a_post(&f, true);
        report(&mut a, "k3x9".into(), "harassment", "keeps at it".into());
        assert_eq!(said(&mut a), tr("feedact.reported"));
        report(&mut a, "k3x9".into(), "spam", String::new());
        assert_eq!(said(&mut a), tr("feedact.reported_again"));
        let s = seen(&f);
        assert_eq!(s[0].1, "/api/cli/report");
        assert_eq!(
            s[0].2,
            Some(json!({"content_id": "k3x9", "content_type": "message",
                "reason": "harassment", "details": "keeps at it"}))
        );
        assert_eq!(s[1].2.as_ref().unwrap().get("details"), None);
    }

    #[test]
    fn signed_out_every_reason_goes_to_the_no_account_door_with_no_token() {
        let reasons = fa::REASONS;
        let f = Fake::new(
            reasons
                .iter()
                .map(|_| ok(json!({"success": true})))
                .collect(),
        );
        let mut a = on_a_post(&f, true);
        a.hs = None;
        a.special.public = f.clone();
        for r in reasons {
            report(&mut a, "k3x9".into(), r, String::new());
            assert_eq!(said(&mut a), tr("feedact.reported"), "{r}");
        }
        let seen = f.seen.lock().unwrap();
        assert_eq!(seen.len(), reasons.len());
        for (s, r) in seen.iter().zip(reasons) {
            assert_eq!(s.1, "https://heatsync.org/api/report/anon");
            assert_eq!(s.2, None, "no bearer, ever");
            assert_eq!(s.3.as_ref().unwrap()["reason"], r);
            assert_eq!(s.3.as_ref().unwrap()["content_id"], "k3x9");
        }
    }

    #[test]
    fn signed_out_a_repeat_and_a_refusal_are_said_in_plain_words() {
        let f = Fake::new(vec![
            ok(json!({"success": true, "message": "Already reported"})),
            Ok((429, json!({"error": "too many reports"}))),
        ]);
        let mut a = on_a_post(&f, true);
        a.hs = None;
        a.special.public = f.clone();
        report(&mut a, "k3x9".into(), "spam", String::new());
        assert_eq!(said(&mut a), tr("feedact.reported_again"));
        report(&mut a, "k3x9".into(), "spam", String::new());
        let e = said(&mut a);
        assert!(!e.is_empty() && e != tr("feedact.reported"), "{e}");
    }

    #[test]
    fn a_reaction_names_the_emote_by_its_id_and_a_second_one_takes_it_back() {
        let mine = || ok(json!({"emotes": [{"custom_name": "Pog", "emote_id": 12}]}));
        let f = Fake::new(vec![
            mine(),
            ok(json!({"success": true, "added": true, "message_id": "k3x9", "emote_id": 12})),
            mine(),
            ok(json!({"success": true, "added": false, "message_id": "k3x9", "emote_id": 12})),
            ok(json!({"success": true, "message_id": "k3x9", "emote_id": 12})),
        ]);
        let mut a = on_a_post(&f, true);
        react(&mut a, "k3x9".into(), "Pog".into());
        assert_eq!(said(&mut a), trf("feedact.reacted", &[("emote", "Pog")]));
        react(&mut a, "k3x9".into(), "Pog".into());
        assert_eq!(said(&mut a), trf("feedact.unreacted", &[("emote", "Pog")]));
        let s = seen(&f);
        assert_eq!(s[1].2, Some(json!({"emote_id": 12})));
        assert_eq!(s[1].1, "/api/cli/messages/k3x9/react");
        assert_eq!(
            (s[4].0.as_str(), s[4].1.as_str()),
            ("DELETE", "/api/cli/messages/k3x9/react/12")
        );
    }

    #[test]
    fn an_emote_you_do_not_have_reacts_with_nothing() {
        // one list answer a try: the second try asks again, and both are waited for. the old shape
        // counted the asks while the second one was still on its thread (red on linux, 1 in ~4 runs)
        let list = || ok(json!({"emotes": [{"custom_name": "Pog"}]}));
        let f = Fake::new(vec![list(), list()]);
        let mut a = on_a_post(&f, true);
        react(&mut a, "k3x9".into(), "Pog".into());
        assert_eq!(said(&mut a), trf("feedact.no_emote", &[("emote", "Pog")]));
        react(&mut a, "k3x9".into(), "Gone".into());
        assert_eq!(said(&mut a), trf("feedact.no_emote", &[("emote", "Gone")]));
        let s = seen(&f);
        assert_eq!(s.len(), 2, "the list, once a try, and nothing else");
        assert!(s.iter().all(|r| r.0 == "GET" && r.1 == "/api/cli/emotes"));
    }

    #[test]
    fn a_chat_line_is_not_a_feed_post_and_nothing_is_sent() {
        let f = Fake::new(vec![]);
        let mut a = on_a_post(&f, false);
        for c in ['+', 's', 'S', 'R'] {
            a.status = None;
            press(&mut a, c);
            assert_eq!(a.status.as_deref(), Some(tr("feedact.only_feed")), "{c}");
        }
        // Q quotes a chat line to the feed by its log link: this one has no time, so no link, and says so
        press(&mut a, 'Q');
        assert_eq!(a.status.as_deref(), Some(tr("copy.no_link")));
        assert!(seen(&f).is_empty());
    }

    #[test]
    fn no_login_says_how_to_get_one() {
        let f = Fake::new(vec![]);
        let mut a = on_a_post(&f, true);
        a.hs = None;
        press(&mut a, '+');
        assert_eq!(a.status.as_deref(), Some(tr("input.talk_no_login")));
    }

    #[test]
    fn bang_and_capital_r_start_the_command_with_the_posts_id() {
        let f = Fake::new(vec![]);
        let mut a = on_a_post(&f, true);
        press(&mut a, '!');
        assert_eq!(a.line.text(), "/report k3x9 ");
        assert_eq!(a.mode, InputMode::Insert);
        assert_eq!(a.status.as_deref(), Some(tr("slash.usage_report")));
        let mut a = on_a_post(&f, true);
        press(&mut a, 'R');
        assert_eq!(a.line.text(), "/react k3x9 ");
        assert_eq!(a.status.as_deref(), Some(tr("slash.usage_react")));
    }

    #[test]
    fn a_refusal_says_what_to_do_and_only_a_dead_login_ends_it() {
        let case = |status: u16, body: Value| {
            let f = Fake::new(vec![Ok((status, body))]);
            let mut a = on_a_post(&f, true);
            press(&mut a, '+');
            let said = said(&mut a);
            assert!(a.hs.is_some(), "a refusal never ends the login");
            said
        };
        let s = case(
            403,
            json!({"error": "no", "error_code": "scope_missing", "scope": "chat"}),
        );
        assert_eq!(s, tr("input.social_no_chat_scope"));
        let s = case(
            409,
            json!({"error": "x", "error_code": "relink_required", "relink_required": true,
                "platform": "twitch"}),
        );
        assert!(s.contains("/api/auth/login"), "{s}");
        let s = case(429, json!({"error": "slow down"}));
        assert_eq!(s, tr("hsauth.err_too_fast"));
        let s = case(403, json!({"error": "you can't vote on your own post"}));
        assert_eq!(s, "you can't vote on your own post");
        let s = case(404, json!({"error": "Post not found"}));
        assert_eq!(s, "Post not found");
    }

    #[test]
    fn saving_without_the_account_permission_names_that_one() {
        let f = Fake::new(vec![Ok((
            403,
            json!({"error": "no", "error_code": "scope_missing", "scope": "account"}),
        ))]);
        let mut a = on_a_post(&f, true);
        press(&mut a, 's');
        assert_eq!(said(&mut a), tr("input.social_no_read_scope"));
    }

    #[test]
    fn a_quote_posts_the_words_with_the_quoted_post_and_says_when_it_was_dropped() {
        let f = Fake::new(vec![
            ok(json!({"success": true, "base36_id": "n1", "quoted_message_id": "k3x9"})),
            ok(json!({"success": true, "base36_id": "n2", "quoted_message_id": null})),
        ]);
        let mut a = on_a_post(&f, true);
        assert!(talk::quote(&mut a, "k3x9", "well said"));
        assert_eq!(a.status.as_deref(), Some(tr("input.talk_posted")));
        a.status = None;
        assert_eq!(said(&mut a), "", "a kept quote says nothing more");
        assert!(talk::quote(&mut a, "gone1", "hm"));
        assert_eq!(said(&mut a), tr("feedact.quote_gone"));
        let s = seen(&f);
        assert_eq!(s[0].1, "/api/cli/messages");
        assert_eq!(
            s[0].2,
            Some(json!({"content": "well said", "quoted_message_id": "k3x9"}))
        );
    }

    #[test]
    fn a_quote_that_fails_brings_the_whole_command_back_and_an_old_login_is_told_not_ended() {
        let f = Fake::new(vec![Ok((
            403,
            json!({"error": "this login was approved before quotes — log in again", "error_code": "consent_outdated"}),
        ))]);
        let mut a = on_a_post(&f, true);
        assert!(talk::quote(&mut a, "k3x9", "well said"));
        let said = said(&mut a);
        assert_eq!(said, "this login was approved before quotes — log in again");
        assert_eq!(a.line.text(), "/quote k3x9 well said");
        assert!(a.hs.is_some(), "never a log out");
    }

    #[test]
    fn a_quote_with_no_login_says_how_to_get_one_and_sends_nothing() {
        let f = Fake::new(vec![]);
        let mut a = on_a_post(&f, true);
        a.hs = None;
        assert!(!talk::quote(&mut a, "k3x9", "hi"));
        assert_eq!(a.status.as_deref(), Some(tr("input.talk_no_login")));
        assert!(seen(&f).is_empty());
    }

    #[test]
    fn capital_q_starts_a_quote_with_the_posts_id() {
        let f = Fake::new(vec![]);
        let mut a = on_a_post(&f, true);
        press(&mut a, 'Q');
        assert_eq!(a.line.text(), "/quote k3x9 ");
        assert_eq!(a.status.as_deref(), Some(tr("slash.usage_quote")));
    }

    fn notes(a: &App) -> Vec<String> {
        a.channels[0]
            .messages
            .iter()
            .filter_map(|m| m.note.as_ref().map(|n| n.what.clone()))
            .collect()
    }

    fn page(rows: &[(&str, &str)], total: u64, next: Option<&str>) -> Result<(u16, Value), String> {
        let b: Vec<Value> = rows
            .iter()
            .map(|(id, w)| json!({"base36_id": id, "author_username": "amy", "content": w}))
            .collect();
        ok(json!({"bookmarks": b, "total": total, "hasMore": next.is_some(), "nextCursor": next}))
    }

    #[test]
    fn saved_prints_your_saved_posts_into_the_tab_and_more_asks_for_the_next_page() {
        let f = Fake::new(vec![
            page(&[("k3x9", "first"), ("m2", "second")], 3, Some("ab+/=")),
            page(&[("q7", "third")], 3, None),
        ]);
        let mut a = on_a_post(&f, true);
        saved(&mut a, false);
        said(&mut a);
        let n = notes(&a);
        assert_eq!(
            n[0],
            trf("feedact.saved_head", &[("n", "2"), ("total", "3")])
        );
        assert_eq!(n[1], "k3x9  amy: first");
        assert_eq!(n[2], "m2  amy: second");
        assert_eq!(n[3], tr("feedact.saved_more"));
        saved(&mut a, true);
        said(&mut a);
        let n = notes(&a);
        assert_eq!(
            n[4],
            trf("feedact.saved_head", &[("n", "1"), ("total", "3")])
        );
        assert_eq!(n.len(), 6, "no 'more' row on the last page: {n:?}");
        let s = seen(&f);
        assert_eq!(s[0].0, "GET");
        assert_eq!(s[0].1, "/api/cli/bookmarks?limit=20");
        assert_eq!(s[1].1, "/api/cli/bookmarks?limit=20&cursor=ab%2B%2F%3D");
        // the last page was the end: more has nothing to ask
        saved(&mut a, true);
        assert_eq!(a.status.as_deref(), Some(tr("feedact.saved_end")));
        assert_eq!(seen(&f).len(), 2);
    }

    #[test]
    fn saved_with_nothing_saved_says_so_and_without_the_account_permission_names_it() {
        let f = Fake::new(vec![
            page(&[], 0, None),
            Ok((
                403,
                json!({"error": "no", "error_code": "scope_missing", "scope": "account"}),
            )),
        ]);
        let mut a = on_a_post(&f, true);
        saved(&mut a, false);
        assert_eq!(said(&mut a), tr("feedact.saved_none"));
        assert!(notes(&a).is_empty());
        saved(&mut a, false);
        assert_eq!(said(&mut a), tr("input.social_no_read_scope"));
        a.hs = None;
        saved(&mut a, false);
        assert_eq!(
            a.status.as_deref(),
            Some(tr("feedact.saved_none")),
            "signed out reads the device's own list, never a login"
        );
    }

    #[test]
    fn pinned_lists_the_admins_posts_into_the_tab_and_says_an_empty_or_failed_list() {
        let mut a = crate::special::tests::app();
        a.focus = 0;
        pinned(&mut a);
        assert_eq!(
            a.status.as_deref(),
            Some(tr("feedact.pinned_demo")),
            "the demo asks nothing"
        );
        show_pinned(
            &mut a,
            Some(vec![
                ("9z8y".into(), "heatsync".into(), "welcome".into()),
                ("a1".into(), String::new(), "rules".into()),
            ]),
        );
        let got = notes(&a);
        assert_eq!(
            got[got.len() - 3..],
            [
                trf("feedact.pinned_head", &[("n", "2")]),
                "9z8y  heatsync: welcome".to_string(),
                "a1  rules".to_string(),
            ]
        );
        show_pinned(&mut a, Some(Vec::new()));
        assert_eq!(a.status.as_deref(), Some(tr("feedact.pinned_none")));
        show_pinned(&mut a, None);
        assert_eq!(a.status.as_deref(), Some(tr("feedact.pinned_failed")));
    }
}
