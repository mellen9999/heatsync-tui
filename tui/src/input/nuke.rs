//! `/nuke <term> [seconds]`: delete every recent line in this tab that says a term (a raid's spam,
//! a copy-paste wave). it counts the lines and asks; enter again deletes them, one after another.

use super::modrun::row_room;
use crate::app::{App, Feed};
use crate::hsauth::{self, ModAction, Outcome};
use heatsync_core::i18n::{tr, trf};
use heatsync_core::{Channel, Platform};
use std::collections::HashSet;
use std::time::Duration;

/// the most lines one nuke deletes: the oldest are taken, a wave's first lines go first.
pub(super) const MAX: usize = 100;
/// the first deletes go at once, the rest one a second: twitch's mod rate, as the desktop app paces them.
const BURST: usize = 20;
const PACE: Duration = Duration::from_millis(1050);

/// one line to delete: the room it was said in and its id.
pub(super) type Target = (Platform, String, String);

/// the lines of the tab, said in the last `secs`, that still stand and say `term`: oldest first, each once.
/// `true` when youtube lines said it too (they stay: deleting on youtube spends one shared daily quota).
pub(super) fn targets(ch: &Channel, term: &str, secs: u32, now_s: u64) -> (Vec<Target>, bool) {
    let since = now_s.saturating_sub(u64::from(secs));
    let (mut seen, mut out, mut yt) = (HashSet::new(), Vec::new(), false);
    for m in &ch.messages {
        let Some(id) = m.id.as_deref() else { continue };
        if m.gone.is_some()
            || m.note.is_some()
            || m.extra.local
            || m.extra.act.is_some()
            || m.extra.ts == 0
            || m.extra.ts < since
            || !m.text.to_lowercase().contains(term)
            || !seen.insert(id)
        {
            continue;
        }
        if m.platform == Platform::Youtube {
            yt = true;
            continue;
        }
        if let Some((p, room)) = row_room(ch, m) {
            out.push((p, room, id.to_string()));
        }
    }
    (out, yt)
}

/// the typed `/nuke`: the first enter counts and asks, the same line again deletes.
pub(super) fn run(app: &mut App, text: &str, term: String, secs: u32) {
    if matches!(app.feed, Feed::Mock(_)) {
        app.status = Some(tr("input.status_demo_mod").into());
        return;
    }
    let Some(client) = app.hs.clone() else {
        app.status = Some(tr("input.status_mod_login").into());
        return;
    };
    let Some(ch) = app.channels.get(app.focus) else {
        return;
    };
    let now_s = crate::clock::now_secs();
    let (mut all, yt) = targets(ch, &term, secs, now_s);
    let secs_s = secs.to_string();
    if all.is_empty() {
        let none = trf("input.nuke_none", &[("term", &term), ("secs", &secs_s)]);
        app.status = Some(if yt {
            format!("{none} · {}", tr("input.nuke_yt"))
        } else {
            none
        });
        return;
    }
    let total = all.len();
    all.truncate(MAX);
    // the answer is the same line in the same tab: a click to another tab is no answer
    let asked = (app.focus, text.trim().to_string());
    if app.nuke_ask.as_ref() != Some(&asked) {
        let n = if total > MAX {
            format!("{MAX}/{total}")
        } else {
            total.to_string()
        };
        let key = if total == 1 {
            "input.nuke_ask_one"
        } else {
            "input.nuke_ask"
        };
        let ask = trf(key, &[("n", &n), ("term", &term), ("chan", &all[0].1)]);
        app.status = Some(if yt {
            format!("{ask} · {}", tr("input.nuke_yt"))
        } else {
            ask
        });
        app.nuke_ask = Some(asked); // the draft stays: enter again is the answer
        return;
    }
    app.nuke_ask = None;
    app.line.accept();
    let (platform, room) = (all[0].0, all[0].1.clone());
    app.status = Some(trf(
        "input.status_working_in",
        &[("chan", &room), ("platform", platform.id())],
    ));
    hsauth::spawn_note(
        &client.clone(),
        app.hs_tx.clone(),
        platform,
        room,
        move || go(&client, &all, &term),
    );
}

/// every delete, paced; a login that is out ends it (the rest would only fail alike).
fn go(client: &hsauth::Client, all: &[Target], term: &str) -> Outcome {
    let (total, mut ok, mut err) = (all.len(), 0usize, None);
    for (i, (p, room, id)) in all.iter().enumerate() {
        if i >= BURST {
            std::thread::sleep(PACE);
        }
        let o = client.mod_action(*p, room, id, &ModAction::Delete);
        if o.ok {
            ok += 1;
        } else if hsauth::is_logged_out(&o.text) {
            return o;
        } else {
            err.get_or_insert(o.text);
        }
    }
    let n = ok.to_string();
    let done = trf(
        "input.nuke_done",
        &[("n", &n), ("total", &total.to_string()), ("term", term)],
    );
    Outcome {
        ok: err.is_none(),
        text: match err {
            Some(e) => format!("{done} · {}", trf("input.nuke_failed", &[("err", &e)])),
            None => done,
        },
    }
}
