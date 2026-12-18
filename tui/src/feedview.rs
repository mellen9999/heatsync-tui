//! the feed tab's views, the site's /feed sub-row: `/feed hot` (the most heat in a day), `/feed new` (every
//! post as it comes, the default), `/feed following` (the people you follow: your account's list, or this
//! machine's with no login), `/feed mine` (your own posts, the site's profile page) and `/feed #tag`. a view other than new is a list read once: the live posts of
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
}

/// a tag the route takes: a letter, then letters, digits and `_`, 2-30 long (the route's own check).
fn tag_ok(t: &str) -> bool {
    (2..=30).contains(&t.len())
        && t.starts_with(|c: char| c.is_ascii_alphabetic())
        && t.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

pub(crate) fn parse(word: &str) -> Option<View> {
    let w = word.trim().to_ascii_lowercase();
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
        View::Mine => {
            let me = authors
                .first()
                .filter(|i| heatsync_core::localfollows::plain_id(i))?;
            format!("sort=time&user_id={me}&limit={ROWS}")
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
    if v == View::Mine && account.is_none() {
        app.status = Some(tr("input.talk_no_login").into());
        return;
    }
    app.channels[i].clear_local();
    app.special.feed_view = v.clone();
    app.status = Some(trf("feedview.showing", &[("view", &name(&v))]));
    let tx = app.special.feed_tx();
    std::thread::spawn(move || {
        let authors = match (&v, account) {
            (View::Mine, Some(c)) => c.me().ok().and_then(|m| my_id(&m)).into_iter().collect(),
            (View::Following, Some(c)) => c
                .follow_contacts()
                .map(|l| l.into_iter().map(|c| c.id).collect())
                .unwrap_or_default(),
            _ => local,
        };
        let rows = query(&v, &authors)
            .map(|q| crate::http::feed_query(&q))
            .unwrap_or_default();
        if !rows.is_empty() {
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
        assert_eq!(parse("#Linux"), Some(View::Tag("linux".into())));
        for bad in ["linux", "#1abc", "#a", "#a b", "#x&sort=heat", ""] {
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
            my_id(&serde_json::json!({"user": {"id": 7}})).as_deref(),
            Some("7")
        );
        assert_eq!(my_id(&serde_json::json!({"user": null})), None);
        let many: Vec<String> = (0..300).map(|n| n.to_string()).collect();
        let q = query(&View::Following, &many).unwrap();
        assert_eq!(q.matches(',').count(), MAX_AUTHORS - 1);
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
