//! `/trending`: the people with the most heat on heatsync, the page the site calls trending profiles and the extension's
//! discover tab lists, read from the server (no login needed) and listed in the tab you are in the way `/pinned` lists the
//! admins' posts: a head line and one note a person (place, name, heat, and where they are live). the demo asks nothing
//! of the network.

use heatsync_core::i18n::{tr, trf};
use heatsync_core::trending::Trend;

use crate::app::{App, Feed};
use crate::social::Msg;

/// `/trending`.
pub(crate) fn run(app: &mut App) {
    if matches!(app.feed, Feed::Mock(_)) {
        app.status = Some(tr("trending.demo").into());
        return;
    }
    let tx = app.special.social_tx.clone();
    std::thread::spawn(move || {
        let _ = tx.send(Msg::Trending(crate::http::trending()));
    });
}

/// the list arrived: a head line and one note a person, into the tab you are in. an empty list is as good as a failed one:
/// the server always has people to rank, so none means something was wrong.
pub(crate) fn show(app: &mut App, rows: Option<Vec<Trend>>) {
    let Some(rows) = rows.filter(|r| !r.is_empty()) else {
        app.status = Some(tr("trending.failed").into());
        return;
    };
    let mut lines = vec![trf("trending.head", &[("n", &rows.len().to_string())])];
    lines.extend(rows.iter().enumerate().map(|(i, t)| t.line(i + 1)));
    if let Some(ch) = app.channels.get_mut(app.focus) {
        for l in lines {
            ch.system(crate::feed::note_row(ch.platform, &l));
        }
    }
    app.status = None;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notes(a: &App) -> Vec<String> {
        a.channels[a.focus]
            .messages
            .iter()
            .filter_map(|m| m.note.as_ref().map(|n| n.what.clone()))
            .collect()
    }

    #[test]
    fn trending_lists_the_hottest_people_into_the_tab_and_says_a_failed_list() {
        let mut a = crate::special::tests::app();
        a.focus = 0;
        run(&mut a);
        assert_eq!(
            a.status.as_deref(),
            Some(tr("trending.demo")),
            "the demo asks nothing"
        );
        let v = serde_json::json!({"profiles": [
            {"displayName": "Amy", "stats": {"total_heat": 120}, "twitch_is_live": true},
            {"username": "bob", "stats": {"total_heat": 3}},
        ]});
        show(&mut a, Some(heatsync_core::trending::rows(&v)));
        let got = notes(&a);
        assert_eq!(
            got[got.len() - 3..],
            [
                trf("trending.head", &[("n", "2")]),
                " 1  Amy  120°  ●twitch".to_string(),
                " 2  bob  3".to_string(),
            ]
        );
        assert_eq!(a.status, None);
        show(&mut a, Some(Vec::new()));
        assert_eq!(a.status.as_deref(), Some(tr("trending.failed")));
        a.status = None;
        show(&mut a, None);
        assert_eq!(a.status.as_deref(), Some(tr("trending.failed")));
    }
}
