//! the feed tab's views, the site's /feed sub-row: `/feed hot` (the most heat in a day), `/feed new` (every
//! post as it comes, the default), `/feed following` (the people you follow: your account's list, or this
//! machine's with no login), `/feed mine` (your own posts, the site's profile page; with no login, the posts this
//! machine holds the key to, which it can still edit and delete), `/feed #tag` and
//! `/feed search <words>` (the posts that say them, the site's search › posts) and `/feed @name` (the posts
//! that @ that person, their profile's public mentions). a view other than new is a list read once: the live posts of
//! the whole feed would not belong in it, so they wait until `/feed new`.

use crate::app::{App, Feed};
use heatsync_core::i18n::{tr, trf};
use heatsync_core::TabKind;

/// posts one view reads.
const ROWS: usize = 30;
/// authors one following read names: the server's own cap (server/lib/authors-param.ts MAX_AUTHORS).
const MAX_AUTHORS: usize = 200;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum View {
    #[default]
    New,
    Hot,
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

/// what the status line calls a view.
fn name(v: &View) -> String {
    match v {
        View::New => "new".into(),
        View::Hot => "hot".into(),
        View::Following => "following".into(),
        View::Mine => "mine".into(),
        View::Tag(t) => format!("#{t}"),
        View::Search(q) => format!("search {q}"),
        View::Mentioned(n) => format!("@{n}"),
    }
}

/// do the live posts of the whole feed belong in the tab now.
pub(crate) fn live(app: &App) -> bool {
    app.special.feed_view == View::New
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
    // with no login a following read names this machine's follows; with one, the account's (read first)
    let local: Vec<String> = app
        .special
        .local_follows
        .list()
        .iter()
        .map(|e| e.id.clone())
        .collect();
    let account = crate::talk::client(app);
    if v == View::Following && account.is_none() && local.is_empty() {
        app.status = Some(tr("feedview.no_follows").into());
        return;
    }
    // with no login mine is this machine's: the posts whose key it holds (their edit and delete work here)
    let mine_here: Vec<String> = app
        .special
        .post_tickets
        .ids()
        .into_iter()
        .take(ROWS)
        .collect();
    if v == View::Mine && account.is_none() && mine_here.is_empty() {
        app.status = Some(tr("feedview.mine_none").into());
        return;
    }
    app.channels[i].clear_local();
    app.special.feed_view = v.clone();
    app.status = Some(trf("feedview.showing", &[("view", &name(&v))]));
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
        if rows.is_some() || v.says_empty() {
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
        run(&mut a, "mine");
        assert_eq!(a.status.as_deref(), Some(tr("feedview.mine_none")));
        assert!(live(&a), "the view did not change: nothing was asked");
    }

    #[test]
    fn the_demo_opens_the_tab_and_asks_nothing() {
        let mut a = crate::special::tests::app();
        run(&mut a, "hot");
        assert_eq!(a.channels[a.focus].kind, TabKind::Feed);
        assert_eq!(a.status.as_deref(), Some(tr("feedview.demo")));
        assert!(live(&a), "the demo keeps the live feed");
        run(&mut a, "nope");
        assert_eq!(a.status.as_deref(), Some(tr("slash.usage_feed")));
    }
}
