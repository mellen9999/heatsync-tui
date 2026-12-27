//! the channels of one tab, edited from the manager (`m`, then `e`): retype one, take one out, or add another.
//! a tab holds up to six (`tablegs`), two of them youtube. a slot is named by its platform key (`t` `k` `y`: the
//! first channel of that platform, or a new one if the tab has none), by its number in the tab (`1`..`6`), or
//! it is `+`, one more channel typed like the join prompt (`name`, `kick:name`, `yt:name`).

use crossterm::event::{KeyCode, KeyEvent};
use heatsync_core::i18n::{tr, trf};
use heatsync_core::{Channel, Platform};

use crate::app::{App, InputMode, Slot};
use crate::{input, net, parse_sub, save_state, yt_name};

/// the first source of platform `p` feeding `ch` — what the t/k/y slot shows.
pub(crate) fn slot_of(ch: &Channel, p: Platform) -> Option<String> {
    ch.subs().find(|(q, _)| *q == p).map(|(_, n)| n.to_string())
}

/// the tab under the Manage cursor.
fn cursor(app: &App) -> Option<usize> {
    (!app.channels.is_empty()).then(|| app.manage_cursor.min(app.channels.len() - 1))
}

pub(crate) fn pick_key(app: &mut App, k: KeyEvent) {
    match k.code {
        KeyCode::Esc | KeyCode::Char('q') => app.mode = InputMode::Manage,
        KeyCode::Char('t') => open(app, Slot::Of(Platform::Twitch)),
        KeyCode::Char('k') => open(app, Slot::Of(Platform::Kick)),
        KeyCode::Char('y') => open(app, Slot::Of(Platform::Youtube)),
        KeyCode::Char('+') => open(app, Slot::New),
        KeyCode::Char(c @ '1'..='6') => open(app, Slot::At(c as usize - '1' as usize)),
        _ => {}
    }
}

pub(crate) fn edit_key(app: &mut App, k: KeyEvent, slot: Slot) {
    match k.code {
        KeyCode::Esc => {
            app.mode = InputMode::SlotPick;
            app.input.clear();
        }
        KeyCode::Enter => apply(app, slot),
        KeyCode::Backspace => {
            app.input.pop();
        }
        KeyCode::Char(c) => app.input.push(c),
        _ => {}
    }
}

/// begin editing one slot of the tab under the Manage cursor, prefilled with its
/// current name so a tweak doesn't mean retyping.
fn open(app: &mut App, slot: Slot) {
    let Some(i) = cursor(app) else {
        app.mode = InputMode::Manage;
        return;
    };
    let ch = &app.channels[i];
    app.input = match slot {
        Slot::Of(p) => slot_of(ch, p).unwrap_or_default(),
        Slot::At(at) => match ch.source(at) {
            Some((_, n)) => n,
            // a number the tab has no channel for: nothing to edit
            None => return,
        },
        Slot::New => {
            // a full tab takes no more, whatever is typed
            if !ch.room_for(Platform::Twitch) {
                let held: Vec<Platform> = ch.subs().map(|(p, _)| p).collect();
                app.status = Some(crate::tab_full(&held, Platform::Twitch));
                return;
            }
            String::new()
        }
    };
    app.mode = InputMode::SlotEdit(slot);
}

fn part(app: &App, platform: Platform, channel: String) {
    if let Some(out) = &app.out {
        let _ = out.send(net::Outbound::Part { platform, channel });
    }
}

/// what typed or pasted text names in a slot of platform `p`: a name, `#name`, `kick:name`, or that
/// platform's channel address. `None` = no channel of `p` (another platform's address, `x_7!`).
fn slot_name(p: Platform, raw: &str) -> Option<String> {
    if p == Platform::Youtube {
        return Some(yt_name(raw)).filter(|n| !n.is_empty());
    }
    let n = match heatsync_core::chanurl::channel(raw) {
        Some((q, n)) => (q == p).then_some(n)?,
        None => {
            let n = raw
                .strip_prefix(p.id())
                .and_then(|r| r.strip_prefix(':'))
                .unwrap_or(raw);
            n.strip_prefix('#').unwrap_or(n).to_string()
        }
    };
    heatsync_core::tablegs::value_ok(p, &n).then_some(n)
}

/// apply a slot edit: empty input takes the channel out, a new name swaps the
/// subscription in place, a name on an empty slot (or `+`) adds it. the last
/// remaining channel can't be taken out — that's what x (leave) is for.
fn apply(app: &mut App, slot: Slot) {
    let raw = app.input.trim().to_string();
    app.input.clear();
    app.mode = InputMode::Manage;
    let Some(i) = cursor(app) else { return };
    // what the slot is: its platform, where it sits in the tab (None = a new one) and what it holds now
    let (p, at, old) = match slot {
        Slot::Of(p) => match app.channels[i].subs().position(|(q, _)| q == p) {
            Some(at) => (p, Some(at), slot_of(&app.channels[i], p)),
            None => (p, None, None),
        },
        Slot::At(at) => match app.channels[i].source(at) {
            Some((p, n)) => (p, Some(at), Some(n)),
            None => return,
        },
        Slot::New => (parse_sub(&raw).0, None, None),
    };
    // a pasted youtube url still means its video id or handle, same as the join prompt; `+` takes the
    // join prompt's whole grammar (`kick:name`, `yt:name`)
    let new = match slot {
        Slot::New => parse_sub(&raw).1,
        _ if raw.is_empty() => String::new(),
        _ => match slot_name(p, &raw) {
            Some(n) => n,
            None => {
                app.status = Some(trf("open.bad", &[("name", &raw)]));
                return;
            }
        },
    };
    if new.is_empty() {
        let Some(at) = at else {
            if slot == Slot::New && !raw.is_empty() {
                app.status = Some(trf("open.bad", &[("name", &raw)]));
            }
            return;
        };
        match app.channels[i].remove_source(at) {
            Some((rp, rn)) => {
                part(app, rp, rn);
                let left: Vec<_> = app.channels[i]
                    .subs()
                    .map(|(p, n)| (p, n.to_string()))
                    .collect();
                crate::linkedlegs::removed(app, rp, &left);
                save_state(app);
            }
            None => app.status = Some(tr("input.status_last_source").to_string()),
        }
        return;
    }
    if old.as_deref().is_some_and(|o| o.eq_ignore_ascii_case(&new)) {
        return; // unchanged
    }
    // duplicate guards: same source twice in one tab, or open in another tab
    // (inbound lines route to the first matching tab — a dupe would shadow it).
    let src = format!("{}:{new}", p.id());
    if app.channels[i].matches(p, &new) {
        app.status = Some(trf("input.status_dup_here", &[("src", &src)]));
        return;
    }
    let elsewhere = app
        .channels
        .iter()
        .enumerate()
        .any(|(j, c)| j != i && c.matches(p, &new));
    if elsewhere {
        app.status = Some(trf("input.status_dup_other", &[("src", &src)]));
        return;
    }
    match (at, old) {
        (Some(at), Some(old)) => {
            part(app, p, old);
            app.channels[i].rename_source(at, &new);
        }
        _ => {
            // a channel the tab does not have yet: it must fit (`tablegs`)
            if !app.channels[i].room_for(p) {
                let held: Vec<Platform> = app.channels[i].subs().map(|(q, _)| q).collect();
                app.status = Some(crate::tab_full(&held, p));
                return;
            }
            app.channels[i].extra.push((p, new.clone()));
        }
    }
    input::start_sub(app, p, &new);
    // named here: it is no longer a chat taken out
    let held: Vec<_> = app.channels[i]
        .subs()
        .map(|(q, n)| (q, n.to_string()))
        .collect();
    crate::linkedlegs::added(app, p, &held);
    save_state(app);
}

/// the t/k/y slot of the tab under the cursor emptied, as typing nothing in the editor does.
#[cfg(test)]
pub(crate) fn apply_for_test(app: &mut App, p: Platform) {
    apply(app, Slot::Of(p));
}

#[cfg(test)]
mod tests;
