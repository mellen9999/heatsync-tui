//! `/summary`: this tab's stream stats as rows in the tab (the extension's stream stats, the desktop's
//! /summary, the site's offline card): lines, chatters, pings, the busiest second, the top chatters and
//! emotes, counted from when this run first saw the tab's chat. the channel going live starts the count
//! over; going offline makes it the stream's recap. nothing leaves the machine.

use heatsync_core::emote::EmoteSet;
use heatsync_core::i18n::{tr, trf};
use heatsync_core::tally::{self, Tally, MAX_WORD, MAX_WORDS};
use heatsync_core::{Message, Platform, TabKind};

use crate::app::App;

/// one live line of a tab: who said it, whether it pinged you, and the words of it that are emotes here.
pub(crate) fn count(
    tally: &mut Option<Box<Tally>>,
    m: &Message,
    pinged: bool,
    set: &EmoteSet,
    now_ms: u64,
) {
    if m.note.is_some() || m.extra.local {
        return;
    }
    let refs = m.refs();
    let emotes = m
        .text
        .split(' ')
        .take(MAX_WORDS)
        .filter(|w| !w.is_empty() && w.len() <= MAX_WORD)
        .filter(|w| refs.get(w).is_some() || set.get(w).is_some());
    tally
        .get_or_insert_with(|| Box::new(Tally::new(now_ms)))
        .count(now_ms, &m.user, pinged, emotes);
}

/// the channel went live (a fresh count) or offline (the count is its recap), in every tab holding it.
pub(crate) fn stream(app: &mut App, platform: Platform, channel: &str, live: bool) {
    for ch in app
        .channels
        .iter_mut()
        .filter(|c| c.matches(platform, channel))
    {
        if live {
            ch.tally = None;
        } else if let Some(t) = &mut ch.tally {
            t.ended = true;
        }
    }
}

/// the summary's rows for a tab named `name`.
fn rows(name: &str, t: Option<&Tally>, now_ms: u64) -> Vec<String> {
    let ended = t.is_some_and(|t| t.ended);
    let title = trf(
        if ended {
            "summary.title_ended"
        } else {
            "summary.title"
        },
        &[("name", name)],
    );
    let Some(t) = t.filter(|t| t.msgs > 0) else {
        return vec![title, tr("summary.empty").into()];
    };
    let n = tally::group;
    let mut out = vec![
        title,
        trf(
            "summary.totals",
            &[
                ("msgs", &n(t.msgs)),
                ("chatters", &n(t.chatters() as u64)),
                ("mentions", &n(t.mentions)),
                ("peak", &t.peak.to_string()),
            ],
        ),
        trf(
            "summary.since",
            &[("span", &tally::span(now_ms.saturating_sub(t.since_ms)))],
        ),
    ];
    for (key, top) in [
        ("summary.top_chatters", t.top_chatters()),
        ("summary.top_emotes", t.top_emotes()),
    ] {
        if !top.is_empty() {
            let list: Vec<String> = top
                .iter()
                .map(|(k, v)| format!("{k} {}", n(*v as u64)))
                .collect();
            out.push(trf(key, &[("list", &list.join(" · "))]));
        }
    }
    out
}

/// `/summary`: the rows, in the tab they are about.
pub(crate) fn run(app: &mut App) {
    let now = crate::clock::now_ms().unsigned_abs();
    let Some(ch) = app
        .channels
        .get_mut(app.focus)
        .filter(|c| c.kind == TabKind::Channel)
    else {
        app.status = Some(tr("summary.needs_tab").into());
        return;
    };
    for r in rows(&ch.name, ch.tally.as_deref(), now) {
        ch.system(crate::feed::note_row(ch.platform, &r));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::special::tests::app;

    #[test]
    fn the_rows_read_the_count_and_an_empty_tab_says_so() {
        assert_eq!(
            rows("x_7", None, 0),
            vec!["x_7 stream summary".to_string(), tr("summary.empty").into()]
        );
        let mut t = Tally::new(0);
        t.count(1_000, "bob", true, ["KEKW"].into_iter());
        t.count(1_200, "bob", false, ["KEKW"].into_iter());
        t.count(2_000, "amy", false, std::iter::empty());
        t.ended = true;
        let r = rows("x_7", Some(&t), 840_000);
        assert_eq!(r[0], "x_7 stream ended");
        assert_eq!(r[1], "3 msgs · 2 chatters · 1 mentions · 2/s peak");
        assert_eq!(r[2], "counted over 14m");
        assert_eq!(r[3], "top chatters: bob 2 · amy 1");
        assert_eq!(r[4], "top emotes: KEKW 2");
    }

    #[test]
    fn going_live_starts_over_and_offline_makes_it_the_recap() {
        let mut a = app();
        let (p, name) = (a.channels[0].platform, a.channels[0].name.clone());
        a.channels[0].tally = Some(Box::new(Tally::new(0)));
        stream(&mut a, p, &name, false);
        assert!(a.channels[0].tally.as_ref().unwrap().ended);
        stream(&mut a, p, &name, true);
        assert!(a.channels[0].tally.is_none());
    }

    #[test]
    fn the_demo_counts_its_chat_and_the_summary_lands_in_the_tab() {
        let mut a = app();
        a.focus = 0;
        let mut sweep = crate::feed::Sweep::default();
        for _ in 0..40 {
            crate::feed::tick_advance(&mut a, &mut sweep);
        }
        let counted = a.channels[0].tally.as_ref().map_or(0, |t| t.msgs);
        assert!(counted > 0, "the demo's lines are counted");
        let before = a.channels[0].messages.len();
        run(&mut a);
        let ch = &a.channels[0];
        assert!(ch.messages.len() > before);
        let said: Vec<&str> = ch
            .messages
            .iter()
            .filter_map(|m| m.note.as_ref().map(|n| n.what.as_str()))
            .collect();
        assert!(
            said.iter().any(|w| w.ends_with("stream summary")),
            "{said:?}"
        );
    }
}
