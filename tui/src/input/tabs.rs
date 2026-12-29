//! opening, adding, moving and closing channel tabs.

use crate::app::{App, Feed};
use crate::feed::{spawn_emote_fetch, spawn_history, spawn_pin};
use crate::net::Sub;
use crate::{net, special};
use crate::{parse_sub, save_state};
use heatsync_core::i18n::trf;
use heatsync_core::{Channel, Platform};

/// open (or focus, if already open) a tab by `name` / `kick:name` /
/// `yt:id`, or a `+`-joined merge of several. an explicit add: it persists.
pub(crate) fn open_channel(app: &mut App, tok: &str) {
    let (subs, mut full) = crate::parse_tab_capped(tok);
    let Some((platform, name)) = subs.first().cloned() else {
        return;
    };
    // a tab already carrying the primary sub upgrades in place: any sources it
    // doesn't have yet merge into it — `kick:a` open, then `kick:a+yt:x`
    // typed, and the existing tab becomes the merge instead of a dead focus.
    if let Some(i) = app.channels.iter().position(|c| c.matches(platform, &name)) {
        let mut held: Vec<Platform> = app.channels[i].subs().map(|(p, _)| p).collect();
        let mut fresh: Vec<Sub> = Vec::new();
        for (p, n) in subs
            .into_iter()
            .filter(|(p, n)| !app.channels[i].matches(*p, n))
        {
            if heatsync_core::tablegs::room_for(&held, p) {
                held.push(p);
                fresh.push((p, n));
            } else if full.is_none() {
                full = Some(crate::tab_full(&held, p));
            }
        }
        for (p, n) in &fresh {
            start_sub(app, *p, n);
        }
        app.channels[i].extra.extend(fresh);
        app.focus = i;
        if full.is_some() {
            app.status = full;
        }
        save_state(app);
        return;
    }
    add_tab(app, &subs);
    if full.is_some() {
        app.status = full;
    }
    save_state(app);
}

/// join `subs` as a new tab at the end and focus it. the one place a tab is born.
pub(crate) fn add_tab(app: &mut App, subs: &[Sub]) {
    let Some((platform, name)) = subs.first() else {
        return;
    };
    // a restart reopens this many and no more: a tab past it would be lost on the next start
    let open = app
        .channels
        .iter()
        .filter(|c| c.kind == heatsync_core::TabKind::Channel)
        .count();
    if open >= heatsync_core::tablegs::MAX_OPEN_TABS {
        app.status = Some(trf(
            "input.status_tabs_full",
            &[("n", &heatsync_core::tablegs::MAX_OPEN_TABS.to_string())],
        ));
        return;
    }
    let mut ch = Channel::new(name, *platform, crate::SCROLLBACK);
    ch.extra = subs[1..].to_vec();
    for (p, n) in ch.subs() {
        start_sub(app, p, n);
    }
    app.channels.push(ch);
    // seeded with globals now; channel sets merge in async (spawn_emote_fetch).
    app.emotes.push(app.globals.clone().into());
    app.focus = app.channels.len() - 1;
}

/// subscribe one source over the live WS and start its emote + history fetches
/// (shared by open, merge-upgrade, and slot edits).
pub(crate) fn start_sub(app: &App, p: Platform, n: &str) {
    if let Some(out) = &app.out {
        let _ = out.send(net::Outbound::Join {
            platform: p,
            channel: n.to_string(),
        });
    }
    if matches!(app.feed, Feed::Mock(_)) {
        return;
    }
    if p != Platform::Youtube {
        spawn_emote_fetch(&app.emote_tx, p, n.to_string());
        spawn_pin(&app.pin_tx, p, n.to_string());
    }
    if crate::feed::has_history(p, n) {
        spawn_history(&app.hist_tx, p, n.to_string());
    }
}

/// leave the channel under the Manage cursor.
pub(super) fn manage_delete(app: &mut App) {
    if app.channels.is_empty() {
        return;
    }
    let i = app.manage_cursor.min(app.channels.len() - 1);
    part_subs(&app.out, &app.channels[i]);
    special::on_close(app, i);
    app.channels.remove(i);
    app.emotes.remove(i);
    let last = app.channels.len().saturating_sub(1);
    app.manage_cursor = i.min(last);
    app.focus = app.focus.min(last);
    save_state(app);
}

/// reorder the channel under the cursor by `delta` (-1 up, +1 down), keeping the
/// active channel and cursor pointed at the same items.
pub(super) fn manage_move(app: &mut App, delta: isize) {
    let n = app.channels.len();
    if n < 2 {
        return;
    }
    let i = app.manage_cursor.min(n - 1);
    let j = i as isize + delta;
    if j < 0 || j >= n as isize {
        return;
    }
    let j = j as usize;
    // virtual tabs stay pinned left, in order — nothing crosses or moves them.
    if app.channels[i].kind.is_special() || app.channels[j].kind.is_special() {
        return;
    }
    app.channels.swap(i, j);
    app.emotes.swap(i, j);
    if app.focus == i {
        app.focus = j;
    } else if app.focus == j {
        app.focus = i;
    }
    app.manage_cursor = j;
    save_state(app);
}

/// leave a channel by name, or the focused one when `which` is None.
pub(super) fn part_channel(app: &mut App, which: Option<&str>) {
    if let Some(tok) = which {
        let (platform, name) = parse_sub(tok);
        match app
            .channels
            .iter()
            .position(|c| c.platform == platform && c.name.eq_ignore_ascii_case(&name))
        {
            Some(i) => app.focus = i,
            None => {
                app.status = Some(trf("input.status_not_open", &[("name", &name)]));
                return;
            }
        }
    }
    close_channel(app);
}

/// unsubscribe every source a tab merges.
pub(crate) fn part_subs(out: &Option<net::Tx>, ch: &Channel) {
    // a replay joined nothing: leaving would take the live tab's room with it
    if ch.kind == heatsync_core::TabKind::Replay {
        return;
    }
    if let Some(out) = out {
        for (p, n) in ch.subs() {
            let _ = out.send(net::Outbound::Part {
                platform: p,
                channel: n.to_string(),
            });
        }
    }
}

pub(super) fn close_channel(app: &mut App) {
    if app.channels.is_empty() {
        return;
    }
    part_subs(&app.out, &app.channels[app.focus]);
    special::on_close(app, app.focus);
    app.channels.remove(app.focus);
    app.emotes.remove(app.focus);
    app.focus = app.focus.min(app.channels.len().saturating_sub(1));
    save_state(app);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tab_past_fifty_is_not_opened_and_the_person_is_told() {
        let mut a = crate::special::tests::app();
        a.channels.clear();
        a.emotes.clear();
        for i in 0..heatsync_core::tablegs::MAX_OPEN_TABS {
            add_tab(&mut a, &[(Platform::Kick, format!("room{i:02}"))]);
        }
        assert_eq!(a.channels.len(), 50);
        assert!(a.status.is_none());
        add_tab(&mut a, &[(Platform::Kick, "one_more".into())]);
        assert_eq!(
            a.channels.len(),
            50,
            "a fifty-first would be lost on restart"
        );
        assert_eq!(a.emotes.len(), 50);
        assert!(a.status.as_deref().is_some_and(|s| s.contains("50")));
    }
}
