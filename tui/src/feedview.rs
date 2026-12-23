//! the feed tab's views, the site's /feed sub-row: `/feed hot` (the most heat in a day), `/feed new` (every
//! post as it comes), `/feed following` (the people you follow: your account's list, or this machine's with
//! no login; the view the tab opens on the first time, then the last of follows, hot and new picked on its row), `/feed mine` (your own posts, the site's profile page; with no login, the posts this
//! machine holds the key to, which it can still edit and delete), `/feed #tag` and
//! `/feed search <words>` (the posts that say them, the site's search › posts) and `/feed @name` (the posts
//! that @ that person, their profile's public mentions). a view takes live posts only when they belong in it: new
//! takes every one, following the ones by people you follow, the rest are lists read once.

use crate::app::{App, Feed};
use heatsync_core::i18n::{tr, trf};
use heatsync_core::TabKind;

/// posts one view reads.
const ROWS: usize = 30;
/// authors one following read names: the server's own cap (server/lib/authors-param.ts MAX_AUTHORS).
const MAX_AUTHORS: usize = 200;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum View {
    New,
    Hot,
    #[default]
    Following,
    /// your own posts: needs the login (its account id is asked first)
    Mine,
    Tag(String),
    /// the posts that say these words, best match last (nearest the box)
    Search(String),
    /// the posts that @ this heatsync name (their profile's mentions): the account id is asked first
    Mentioned(String),
}

impl View {
    /// a view that says so when it found nothing or could not ask (a list read on purpose, not a feed).
    pub(crate) fn says_empty(&self) -> bool {
        matches!(self, View::Search(_) | View::Mentioned(_))
    }
}

/// the longest search a view sends.
const SEARCH_MAX: usize = 100;

/// a tag the route takes: a letter, then letters, digits and `_`, 2-30 long (the route's own check).
fn tag_ok(t: &str) -> bool {
    (2..=30).contains(&t.len())
        && t.starts_with(|c: char| c.is_ascii_alphabetic())
        && t.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

pub(crate) fn parse(word: &str) -> Option<View> {
    let w = word.trim().to_ascii_lowercase();
    if let Some(q) = w.strip_prefix("search") {
        let q = q.split_whitespace().collect::<Vec<_>>().join(" ");
        return (!q.is_empty() && q.chars().count() <= SEARCH_MAX && w.starts_with("search "))
            .then_some(View::Search(q));
    }
    if let Some(name) = w.strip_prefix('@') {
        let ok = (1..=40).contains(&name.len())
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b));
        return ok.then(|| View::Mentioned(name.to_string()));
    }
    Some(match w.as_str() {
        "new" => View::New,
        "hot" => View::Hot,
        "following" | "follows" => View::Following,
        "mine" | "me" => View::Mine,
        t => View::Tag(t.strip_prefix('#').filter(|t| tag_ok(t))?.to_string()),
    })
}

/// the read for a view (`authors` = the heatsync ids a following read names, or for `mine` your own).
/// None = nothing to ask.
fn query(v: &View, authors: &[String]) -> Option<String> {
    Some(match v {
        View::New => format!("sort=time&limit={ROWS}"),
        View::Hot => format!("sort=heat&time_range=24h&limit={ROWS}"),
        View::Tag(t) => format!("sort=time&tag={t}&limit={ROWS}"),
        // a search asks its own route (http::post_search), never /api/messages
        View::Search(_) => return None,
        View::Mine => {
            let me = authors
                .first()
                .filter(|i| heatsync_core::localfollows::plain_id(i))?;
            format!("sort=time&user_id={me}&limit={ROWS}")
        }
        View::Mentioned(_) => {
            let id = authors
                .first()
                .filter(|i| heatsync_core::localfollows::plain_id(i))?;
            format!("sort=time&filter_type=mentioned&user_id={id}&limit={ROWS}")
        }
        View::Following => {
            let ids: Vec<&str> = authors
                .iter()
                .map(String::as_str)
                .filter(|i| heatsync_core::localfollows::plain_id(i))
                .take(MAX_AUTHORS)
                .collect();
            if ids.is_empty() {
                return None;
            }
            format!("sort=time&authors={}&limit={ROWS}", ids.join(","))
        }
    })
}

/// your account id off `/api/cli/me` (`user.id`, text or a number).
fn my_id(me: &serde_json::Value) -> Option<String> {
    match &me["user"]["id"] {
        serde_json::Value::String(s) => Some(s.clone()),
        serde_json::Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

/// what the status line and the row call a view.
pub(crate) fn name(v: &View) -> String {
    match v {
        View::New => "new".into(),
        View::Hot => "hot".into(),
        View::Following => "follows".into(),
        View::Mine => "mine".into(),
        View::Tag(t) => format!("#{t}"),
        View::Search(q) => format!("search {q}"),
        View::Mentioned(n) => format!("@{n}"),
    }
}

/// the three views of the row at the top of the tab, in the order they are drawn and keyed (1 2 3).
pub(crate) const ROW: [View; 3] = [View::Following, View::Hot, View::New];

/// the word the config keeps for the view last picked on the row; only the row's three have one.
pub(crate) fn home_word(v: &View) -> Option<&'static str> {
    match v {
        View::Following => Some("follows"),
        View::Hot => Some("hot"),
        View::New => Some("new"),
        _ => None,
    }
}

/// the view a config word names, when it is one of the row's three.
pub(crate) fn parse_home(word: &str) -> Option<View> {
    parse(word).filter(|v| ROW.contains(v))
}

/// the view a feed tab opens on: the last one picked on the row on this machine, follows the first time. the
/// demo has no account to follow from, so it shows everything.
pub(crate) fn home(app: &App) -> View {
    if matches!(app.feed, Feed::Mock(_)) {
        return View::New;
    }
    app.special.feed_pick.clone().unwrap_or_default()
}

/// is the author (the post's `user_id`, else its name) one of the people you follow: the account's list when signed
/// in, this machine's with no login. a post with an id is judged by the id alone; one with none, by name.
fn author_followed(app: &App, id: &str, name: &str) -> bool {
    if !id.is_empty() {
        return crate::inline::followed(app, id);
    }
    let name = name.trim();
    if name.is_empty() {
        return false;
    }
    if crate::talk::client(app).is_some() {
        app.special.contacts.iter().any(|c| {
            !c.dm && app.special.follow_ids.contains(&c.id) && c.name.eq_ignore_ascii_case(name)
        })
    } else {
        app.special.local_follows.named(name).is_some()
    }
}

/// does a live post of the whole feed belong in the tab as it is now: every one in new, only a followed
/// author's in follows, none in the views read once.
pub(crate) fn takes(app: &App, line: &heatsync_core::proto::ChatLine) -> bool {
    match app.special.feed_view {
        View::New => true,
        View::Following => author_followed(app, &line.extra.author, &line.user),
        _ => false,
    }
}

/// `/feed <view>`: the feed tab, focused, showing that view.
pub(crate) fn run(app: &mut App, word: &str) {
    let Some(v) = parse(word) else {
        app.status = Some(tr("slash.usage_feed").into());
        return;
    };
    let i = crate::special::add(app, TabKind::Feed);
    app.focus = i;
    if matches!(app.feed, Feed::Mock(_)) {
        app.status = Some(tr("feedview.demo").into());
        return;
    }
    let account = crate::talk::client(app);
    if v == View::Following && account.is_none() && app.special.local_follows.is_empty() {
        app.status = Some(tr("feedview.no_follows").into());
        return;
    }
    // with no login mine is this machine's: the posts whose key it holds
    if v == View::Mine && account.is_none() && app.special.post_tickets.ids().is_empty() {
        app.status = Some(tr("feedview.mine_none").into());
        return;
    }
    show(app, i, v.clone());
    load(app, v);
}

/// `1` `2` `3` in the chat: the row's follows, hot and new, on the feed tab only. true = the key was the row's.
pub(crate) fn key(app: &mut App, c: char) -> bool {
    let on_feed = app
        .channels
        .get(app.focus)
        .is_some_and(|ch| ch.kind == TabKind::Feed);
    let Some(v) = c
        .to_digit(10)
        .and_then(|d| ROW.get((d as usize).wrapping_sub(1)))
        .filter(|_| on_feed)
    else {
        return false;
    };
    pick(app, v.clone());
    true
}

/// a name on the row picked (its key or a click): the tab shows that view, and the next tab opens on it too.
/// the same view again changes nothing.
pub(crate) fn pick(app: &mut App, v: View) {
    if let Some(v) = choose(app, v) {
        load(app, v);
    }
}

/// the state half of [`pick`]: the view is remembered and the tab emptied for it. the view to read, or none
/// when nothing changed (not on the feed tab, the demo, a view the row has not, the one already shown).
fn choose(app: &mut App, v: View) -> Option<View> {
    let i = crate::special::find(app, TabKind::Feed).filter(|i| *i == app.focus)?;
    if matches!(app.feed, Feed::Mock(_)) {
        app.status = Some(tr("feedview.demo").into());
        return None;
    }
    if home_word(&v).is_none() || app.special.feed_view == v {
        return None;
    }
    app.special.feed_pick = Some(v.clone());
    crate::save_state(app);
    show(app, i, v.clone());
    Some(v)
}

/// the tab at `i` empties and shows `v`, whose read is still to come.
fn show(app: &mut App, i: usize, v: View) {
    app.channels[i].clear_local();
    app.status = Some(trf("feedview.showing", &[("view", &name(&v))]));
    app.special.feed_view = v;
    app.special.feed_settled = false;
}

/// read what `v` shows on its own thread; it lands in the tab through the backlog path
/// (`special::drain_backlog`), which drops it if the view has moved on.
pub(crate) fn load(app: &App, v: View) {
    // the tests never ask the site
    if cfg!(test) {
        return;
    }
    // with no login a following read names this machine's follows; with one, the account's (read first)
    let local: Vec<String> = app
        .special
        .local_follows
        .list()
        .iter()
        .map(|e| e.id.clone())
        .collect();
    let account = crate::talk::client(app);
    // with no login mine is this machine's: the posts whose key it holds (their edit and delete work here)
    let mine_here: Vec<String> = app
        .special
        .post_tickets
        .ids()
        .into_iter()
        .take(ROWS)
        .collect();
    let tx = app.special.feed_tx();
    let signed_in = account.is_some();
    std::thread::spawn(move || {
        let authors = match (&v, account) {
            (View::Mine, Some(c)) => c.me().ok().and_then(|m| my_id(&m)).into_iter().collect(),
            (View::Mentioned(n), _) => crate::http::profile_id(n).into_iter().collect(),
            (View::Following, Some(c)) => c
                .follow_contacts()
                .map(|l| l.into_iter().map(|c| c.id).collect())
                .unwrap_or_default(),
            _ => local,
        };
        let rows = match &v {
            View::Search(q) => crate::http::post_search(q, ROWS),
            View::Mine if !signed_in => {
                Some(crate::http::feed_posts(&mine_here)).filter(|r| !r.is_empty())
            }
            _ => query(&v, &authors)
                .map(|q| crate::http::feed_query(&q))
                .filter(|r| !r.is_empty()),
        };
        // follows always answers, an empty list too: the tab says nobody you follow has posted
        if v == View::Following {
            let _ = tx.send((v, Some(rows.unwrap_or_default())));
        } else if rows.is_some() || v.says_empty() {
            let _ = tx.send((v, rows));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_view_is_one_of_four_words_and_a_tag_is_the_routes_shape() {
        assert_eq!(parse("Hot"), Some(View::Hot));
        assert_eq!(parse("new"), Some(View::New));
        assert_eq!(parse("following"), Some(View::Following));
        assert_eq!(parse("follows"), Some(View::Following));
        assert_eq!(parse("mine"), Some(View::Mine));
        assert_eq!(parse("@XQC"), Some(View::Mentioned("xqc".into())));
        assert_eq!(parse("@a/b"), None);
        assert_eq!(parse("#Linux"), Some(View::Tag("linux".into())));
        assert_eq!(
            parse("search  Cats   AND dogs "),
            Some(View::Search("cats and dogs".into()))
        );
        let long = format!("search {}", "a".repeat(SEARCH_MAX + 1));
        for bad in [
            "linux",
            "#1abc",
            "#a",
            "#a b",
            "#x&sort=heat",
            "",
            "search",
            "searchx",
            &long,
        ] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn each_view_asks_what_the_sites_does() {
        assert_eq!(
            query(&View::Hot, &[]).unwrap(),
            "sort=heat&time_range=24h&limit=30"
        );
        assert_eq!(
            query(&View::Tag("linux".into()), &[]).unwrap(),
            "sort=time&tag=linux&limit=30"
        );
        let ids = vec!["123".to_string(), "kick_9".into(), "../x".into()];
        assert_eq!(
            query(&View::Following, &ids).unwrap(),
            "sort=time&authors=123,kick_9&limit=30",
            "an id the route would refuse is never sent"
        );
        assert_eq!(
            query(&View::Following, &[]),
            None,
            "following nobody asks nothing"
        );
        assert_eq!(
            query(&View::Mine, &["u42".to_string()]).unwrap(),
            "sort=time&user_id=u42&limit=30"
        );
        assert_eq!(query(&View::Mine, &[]), None, "no id, no read");
        assert_eq!(
            query(&View::Mentioned("xqc".into()), &["71".to_string()]).unwrap(),
            "sort=time&filter_type=mentioned&user_id=71&limit=30"
        );
        assert_eq!(
            query(&View::Mentioned("x".into()), &[]),
            None,
            "nobody by that name, no read"
        );
        assert_eq!(
            query(&View::Search("x".into()), &[]),
            None,
            "a search is not a feed read"
        );
        assert_eq!(
            my_id(&serde_json::json!({"user": {"id": 7}})).as_deref(),
            Some("7")
        );
        assert_eq!(my_id(&serde_json::json!({"user": null})), None);
        let many: Vec<String> = (0..300).map(|n| n.to_string()).collect();
        let q = query(&View::Following, &many).unwrap();
        assert_eq!(q.matches(',').count(), MAX_AUTHORS - 1);
    }

    #[test]
    fn a_search_answer_reads_as_feed_rows_best_match_last() {
        // the shape heatsync.org answered with on 12-18 (names made up)
        let v = serde_json::json!({"results": [
            {"base36_id": "a1", "user_id": "u1", "username": "ann", "display_name": "ann",
             "content": "best match", "heat": 4, "reply_to": null, "platform": "twitch",
             "user_color": "#ff0000", "emote_refs": null, "created_at": "2026-12-18T00:00:00Z"},
            {"base36_id": "b2", "user_id": "u2", "username": "bo", "display_name": "bo",
             "content": "a reply", "heat": 1, "reply_to": "a1", "platform": "kick"},
        ]});
        let rows = crate::http::search_rows(&v).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1].line.content, "best match");
        assert_eq!(rows[1].tags[0].text, "[OP]");
        assert_eq!(rows[0].tags[0].text, "[RE]");
        assert!(crate::http::search_rows(&serde_json::json!({"error": "Search failed"})).is_none());
    }

    #[test]
    fn a_search_says_when_it_found_nothing_or_could_not_ask() {
        let mut a = crate::special::tests::app();
        crate::special::add(&mut a, TabKind::Feed);
        let v = View::Search("cats".into());
        a.special.feed_view = v.clone();
        let tx = a.special.feed_tx();
        tx.send((v.clone(), Some(Vec::new()))).unwrap();
        crate::special::drain_backlog(&mut a);
        assert_eq!(a.status.as_deref(), Some(tr("feedview.search_none")));
        tx.send((v, None)).unwrap();
        crate::special::drain_backlog(&mut a);
        assert_eq!(a.status.as_deref(), Some(tr("feedview.search_failed")));
        let m = View::Mentioned("xqc".into());
        a.special.feed_view = m.clone();
        tx.send((m.clone(), None)).unwrap();
        crate::special::drain_backlog(&mut a);
        assert_eq!(a.status.as_deref(), Some(tr("feedview.no_profile")));
        tx.send((m, Some(Vec::new()))).unwrap();
        crate::special::drain_backlog(&mut a);
        assert_eq!(a.status.as_deref(), Some(tr("feedview.mentioned_none")));
        // another view's empty answer says nothing
        a.status = None;
        a.special.feed_view = View::Hot;
        tx.send((View::Hot, None)).unwrap();
        crate::special::drain_backlog(&mut a);
        assert_eq!(a.status, None);
    }

    #[test]
    fn mine_with_no_login_and_no_post_of_this_machine_says_so_and_asks_nothing() {
        let mut a = crate::special::tests::app();
        a.feed = Feed::Live {
            rx: std::sync::mpsc::channel().1,
            start: std::time::Instant::now(),
            connected: true,
        };
        a.hs = None;
        let before = a.special.feed_view.clone();
        run(&mut a, "mine");
        assert_eq!(a.status.as_deref(), Some(tr("feedview.mine_none")));
        assert_eq!(
            a.special.feed_view, before,
            "the view did not change: nothing was asked"
        );
    }

    #[test]
    fn the_demo_opens_the_tab_and_asks_nothing() {
        let mut a = crate::special::tests::app();
        run(&mut a, "hot");
        assert_eq!(a.channels[a.focus].kind, TabKind::Feed);
        assert_eq!(a.status.as_deref(), Some(tr("feedview.demo")));
        assert_eq!(
            a.special.feed_view,
            View::New,
            "the demo keeps the live feed"
        );
        run(&mut a, "nope");
        assert_eq!(a.status.as_deref(), Some(tr("slash.usage_feed")));
    }

    /// an app on a live feed with its feed tab open and `view` showing; the follows are ann (`u7`) on this
    /// machine's list. the tab is opened in the demo, so nothing asks the site.
    fn live_app(view: View) -> App {
        let mut a = crate::special::tests::app();
        crate::special::add(&mut a, TabKind::Feed);
        a.feed = Feed::Live {
            rx: std::sync::mpsc::channel().1,
            start: std::time::Instant::now(),
            connected: true,
        };
        a.special.local_follows.add("u7", "ann");
        a.special.feed_view = view;
        a
    }

    /// a live post as the socket's `new-message` frame says it; `by` is the author's id (none = no `user_id`).
    fn arrive(a: &mut App, id: &str, name: &str, by: Option<&str>) {
        let mut v = serde_json::json!({"type": "new-message", "base36_id": id,
            "content": format!("post {id}"), "username": name, "platform": "twitch", "is_op": true});
        if let Some(by) = by {
            v["user_id"] = by.into();
        }
        let heatsync_core::proto::Event::Special(s) = heatsync_core::proto::parse(&v.to_string())
        else {
            panic!("a feed row")
        };
        crate::special::event(a, crate::net::ChatEvent::Special(s));
    }

    fn rows(a: &App) -> usize {
        let i = crate::special::find(a, TabKind::Feed).unwrap();
        a.channels[i].messages.len()
    }

    #[test]
    fn the_feed_opens_on_follows_the_first_time_and_on_the_last_pick_after() {
        assert_eq!(View::default(), View::Following);
        let a = live_app(View::New);
        assert_eq!(a.special.feed_pick, None, "nothing picked yet");
        assert_eq!(home(&a), View::Following, "the first time: follows");
        // the demo shows everything, it has no account to follow from
        assert_eq!(home(&crate::special::tests::app()), View::New);
        for (word, v) in [
            ("follows", View::Following),
            ("hot", View::Hot),
            ("new", View::New),
        ] {
            let mut a = live_app(View::Following);
            a.special.feed_pick = parse_home(word);
            assert_eq!(home(&a), v, "{word}");
            // the pick goes to the config and comes back from it
            let text = crate::config::render(&crate::persisted(&a));
            assert!(text.contains(&format!("feed_view={word}\n")), "{text}");
            let back = crate::config::parse(&text);
            assert_eq!(back.feed_view, Some(v));
        }
        // a first run writes no word, and a tag or a made-up word is never a home
        assert!(
            !crate::config::render(&crate::persisted(&live_app(View::Hot))).contains("feed_view")
        );
        for bad in ["#linux", "mine", "search x", "", "sideways"] {
            assert_eq!(parse_home(bad), None, "{bad}");
        }
        assert_eq!(crate::config::parse("feed_view=sideways\n").feed_view, None);
    }

    #[test]
    fn a_pick_on_the_row_is_kept_and_a_feed_command_view_is_not() {
        let mut a = live_app(View::Following);
        a.focus = crate::special::find(&a, TabKind::Feed).unwrap();
        assert!(key(&mut a, '2'));
        assert_eq!(a.special.feed_view, View::Hot);
        assert_eq!(
            a.special.feed_pick,
            Some(View::Hot),
            "kept for the next tab"
        );
        assert!(key(&mut a, '3'));
        assert_eq!(a.special.feed_pick, Some(View::New));
        assert!(key(&mut a, '1'));
        assert_eq!(
            (a.special.feed_view.clone(), a.special.feed_pick.clone()),
            (View::Following, Some(View::Following))
        );
        // the same view again, a key the row has not, another tab: nothing moves
        a.status = None;
        assert!(key(&mut a, '1') && a.status.is_none());
        assert!(!key(&mut a, '4') && !key(&mut a, '0'));
        a.focus = 1;
        assert_eq!(a.channels[1].kind, TabKind::Channel);
        assert!(!key(&mut a, '2'), "a chat tab's own keys");
        assert_eq!(a.special.feed_view, View::Following);
        // `/feed #tag` shows its view and leaves the remembered one alone
        a.special.feed_pick = Some(View::Hot);
        run(&mut a, "#linux");
        assert_eq!(a.special.feed_view, View::Tag("linux".into()));
        assert_eq!(a.special.feed_pick, Some(View::Hot));
        run(&mut a, "new");
        assert_eq!(a.special.feed_pick, Some(View::Hot));
    }

    #[test]
    fn follows_takes_a_live_post_only_from_somebody_you_follow() {
        let mut a = live_app(View::Following);
        arrive(&mut a, "a1", "stranger", Some("u9"));
        assert_eq!(rows(&a), 0, "a stranger's post stays out of follows");
        arrive(&mut a, "a2", "ann", Some("u7"));
        assert_eq!(rows(&a), 1, "ann is on this machine's list, by id");
        // by name when the post carries no id, any case
        arrive(&mut a, "a3", "ANN", None);
        assert_eq!(rows(&a), 2);
        arrive(&mut a, "a4", "bob", None);
        assert_eq!(rows(&a), 2);
        // an id decides alone: ann's name on somebody else's id is not ann
        arrive(&mut a, "a5", "ann", Some("u9"));
        assert_eq!(rows(&a), 2);
    }

    #[test]
    fn signed_in_follows_judges_by_the_accounts_list_not_this_machines() {
        let mut a = live_app(View::Following);
        let f = crate::hsauth::testkit::Fake::new(vec![]);
        a.hs = Some(crate::hsauth::testkit::client(&f));
        arrive(&mut a, "a1", "ann", Some("u7"));
        assert_eq!(rows(&a), 0, "u7 is on the machine's list only");
        a.special.follow_ids.insert("u5".into());
        a.special.contacts.push(heatsync_core::social::Contact {
            name: "Cy".into(),
            login: "cy".into(),
            id: "u5".into(),
            dm: false,
        });
        arrive(&mut a, "a2", "cy", Some("u5"));
        assert_eq!(rows(&a), 1, "followed by id");
        arrive(&mut a, "a3", "cy", None);
        assert_eq!(rows(&a), 2, "followed by name, no id on the post");
        arrive(&mut a, "a4", "dee", None);
        assert_eq!(rows(&a), 2);
    }

    #[test]
    fn new_takes_every_live_post_and_hot_and_the_read_once_views_take_none() {
        for (view, want) in [
            (View::New, 2),
            (View::Hot, 0),
            (View::Tag("linux".into()), 0),
            (View::Mine, 0),
            (View::Following, 1),
        ] {
            let mut a = live_app(view.clone());
            arrive(&mut a, "a1", "ann", Some("u7"));
            arrive(&mut a, "a2", "stranger", Some("u9"));
            assert_eq!(rows(&a), want, "{view:?}");
        }
    }

    #[test]
    fn follows_with_nobody_to_show_says_so_and_names_the_way_to_hot() {
        let mut a = live_app(View::Following);
        a.focus = crate::special::find(&a, TabKind::Feed).unwrap();
        assert_eq!(crate::feedrow::empty(&a), None, "its read is still out");
        a.special.feed_settled = true;
        let say = crate::feedrow::empty(&a).expect("the line");
        assert_eq!(say, tr("feedview.follows_none"));
        assert!(say.contains("hot") && say.contains('2'), "{say}");
        // a followed post joining takes the line away
        arrive(&mut a, "a1", "ann", Some("u7"));
        assert_eq!(crate::feedrow::empty(&a), None);
        // never in the other views
        for v in [View::Hot, View::New] {
            let mut b = live_app(v);
            b.special.feed_settled = true;
            assert_eq!(crate::feedrow::empty(&b), None);
        }
    }

    #[test]
    fn an_empty_follows_read_that_comes_back_settles_the_tab() {
        let mut a = live_app(View::Following);
        let tx = a.special.feed_tx();
        // a read for a view that has been left says nothing about this one
        tx.send((View::Hot, Some(Vec::new()))).unwrap();
        crate::special::drain_backlog(&mut a);
        assert!(!a.special.feed_settled);
        tx.send((View::Following, Some(Vec::new()))).unwrap();
        crate::special::drain_backlog(&mut a);
        assert!(a.special.feed_settled);
    }
}
