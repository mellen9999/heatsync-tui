//! `s`: every option in one list, grouped, with what each does. the rows are the config file's own keys
//! (`rows.rs`), so the screen and the file speak one name for a thing. a change applies to the running app
//! at once and is saved the way every other setting is (`save_state`: the file is edited in place, its
//! comments and unknown keys stay, the write is whole or not at all). the single keys that flip some of
//! these (`t` `H` `B` `L` `A` `W` `D` `S` `Q` ...) keep working and reach the same places.
//!
//! j/k move, enter or space cycles a row, h/l step it, g/G go to the ends, `/` filters by name, `R` puts
//! every row back to its default (after a yes), `f` opens which followed channels show their event lines
//! (followevents.rs), esc or q close.

mod backup;
mod reset;
mod rows;
#[cfg(test)]
mod tests;
mod typed;
#[cfg(test)]
mod typed_tests;
mod view;

use crate::app::{App, InputMode};
use crate::save_state;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use heatsync_core::i18n::{tr, trf};
use rows::Row;

#[derive(Default)]
pub(crate) struct State {
    cursor: usize,
    filter: String,
    /// typing after `/`: keys edit the filter instead of moving.
    typing: bool,
    /// keys whose value in the file this version does not take, with that value: they hold the default.
    bad: Vec<(&'static str, String)>,
    /// the first body line on screen; kept so the list scrolls only as far as the cursor needs.
    top: std::cell::Cell<usize>,
    /// the adult switch waiting on "are you 18 or older?": the next key answers it.
    age_ask: Option<&'static str>,
    /// `R` asked "reset every setting?": the next key answers it.
    reset_ask: bool,
}

/// the rows whose name holds `filter` (case-insensitive), in screen order. a row answers to the words the
/// screen shows, to its config key and to the word `/set` takes.
fn visible(filter: &str) -> Vec<&'static Row> {
    let q = filter.trim().to_lowercase();
    rows::ROWS
        .iter()
        .filter(|r| {
            q.is_empty()
                || r.key.contains(&q)
                || rows::shown_name(r.key).contains(&q)
                || tr(r.label).to_lowercase().contains(&q)
        })
        .collect()
}

/// the reset item's own row, above the first section: 1 while the filter leaves it on screen, else 0. the
/// cursor counts it, so the rows' own places start after it.
fn reset_rows(filter: &str) -> usize {
    let q = filter.trim().to_lowercase();
    usize::from("reset".contains(&q) || tr("draw.h_reset").to_lowercase().contains(&q))
}

/// the settings row under the cursor. none on the reset item.
fn picked(st: &State) -> Option<&'static Row> {
    let at = st.cursor.checked_sub(reset_rows(&st.filter))?;
    visible(&st.filter).get(at).copied()
}

/// `s`: open the screen at the top. the file is read again for values it holds that cannot be read.
pub(crate) fn open(app: &mut App) {
    app.settings = State {
        bad: crate::config::text_now()
            .map(|t| rows::bad_in(&t))
            .unwrap_or_default(),
        ..State::default()
    };
    app.mode = InputMode::Settings;
    app.status = None;
}

pub(crate) fn key(app: &mut App, k: KeyEvent) {
    let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
    let alt = k.modifiers.contains(KeyModifiers::ALT);
    if let Some(key) = app.settings.age_ask.take() {
        answer_age(app, key, k.code == KeyCode::Char('y') && !ctrl && !alt);
        return;
    }
    if std::mem::take(&mut app.settings.reset_ask) {
        reset::answer(app, k.code == KeyCode::Char('y') && !ctrl && !alt);
        return;
    }
    if app.settings.typing {
        let st = &mut app.settings;
        match k.code {
            KeyCode::Esc => {
                st.typing = false;
                st.filter.clear();
            }
            KeyCode::Enter => st.typing = false,
            KeyCode::Backspace => {
                st.filter.pop();
            }
            KeyCode::Char('u') if ctrl => st.filter.clear(),
            KeyCode::Char(c) if !ctrl && !alt => st.filter.push(c),
            _ => {}
        }
        st.cursor = 0;
        return;
    }
    if ctrl || alt {
        return;
    }
    let top = reset_rows(&app.settings.filter);
    let last = (visible(&app.settings.filter).len() + top).saturating_sub(1);
    let st = &mut app.settings;
    match k.code {
        KeyCode::Esc if !st.filter.is_empty() => {
            st.filter.clear();
            st.cursor = 0;
        }
        KeyCode::Esc | KeyCode::Char('q') => app.mode = InputMode::Normal,
        KeyCode::Char('j') | KeyCode::Down => st.cursor = (st.cursor + 1).min(last),
        KeyCode::Char('k') | KeyCode::Up => st.cursor = st.cursor.saturating_sub(1),
        KeyCode::Char('g') | KeyCode::Home => st.cursor = 0,
        KeyCode::Char('G') | KeyCode::End => st.cursor = last,
        KeyCode::Char('/') => st.typing = true,
        KeyCode::Enter | KeyCode::Char(' ') if st.cursor < top => reset::ask(app),
        KeyCode::Enter | KeyCode::Char(' ') => change(app, 1, true),
        KeyCode::Char('l') | KeyCode::Right => change(app, 1, false),
        KeyCode::Char('h') | KeyCode::Left => change(app, -1, false),
        KeyCode::Char('R') => reset::ask(app),
        KeyCode::Char('f') => crate::followevents::open(app),
        _ => {}
    }
}

/// move the row under the cursor one word (`wrap`: past the end is the start), say so, save.
fn change(app: &mut App, dir: isize, wrap: bool) {
    let Some(row) = picked(&app.settings) else {
        return;
    };
    let cur = rows::current(app, row.key);
    // this tab's mute is the one row that is about the tab in front, not the whole app: the key's own
    // path flips it and says it
    if row.key == "quiet_tabs" {
        if wrap || (dir > 0) != (cur == "on") {
            crate::quiet::toggle_tab(app);
        }
        return;
    }
    let next = rows::step(row.kind, &cur, dir, wrap);
    if next == cur {
        return;
    }
    put(app, row, next);
}

/// set the row to `next`, say so and save. an adult category asks its question first.
fn put(app: &mut App, row: &'static Row, next: &'static str) {
    // an adult category goes on only after "are you 18 or older?" has a yes on this device
    if next == "on" && crate::config::content_bit(row.key).is_some() && !crate::adult::confirmed() {
        app.settings.age_ask = Some(row.key);
        app.status = Some(crate::adult::ask_line());
        return;
    }
    rows::apply(app, row.key, next);
    for (k, w) in rows::writes(row.key, next) {
        crate::acctwrite::push(app, k, w);
    }
    app.settings.bad.retain(|(k, _)| *k != row.key);
    let state = match next {
        "on" => tr("input.state_on"),
        "off" => tr("input.state_off"),
        w => w,
    };
    app.status = Some(trf(
        "input.status_switch",
        &[("what", tr(row.label)), ("state", state)],
    ));
    if row.key == "mention_notify" && next == "on" && app.alerts.tmux_hint_due() {
        app.status = Some(tr("input.status_notify_tmux").into());
    }
    save_state(app);
}

/// is the switch row `key` on. the tour reads the real rows.
pub(crate) fn is_on(app: &App, key: &str) -> bool {
    rows::current(app, key) == "on"
}

/// the locale key of what the row `key` does, one line.
pub(crate) fn tip(key: &str) -> Option<&'static str> {
    rows::ROWS.iter().find(|r| r.key == key).map(|r| r.desc)
}

/// turn the switch row `key` the other way, by the settings screen's own path, and save. never an adult
/// category: those ask their question first (adult.rs).
pub(crate) fn flip(app: &mut App, key: &str) {
    if crate::config::content_bit(key).is_some() {
        return;
    }
    let next = if is_on(app, key) { "off" } else { "on" };
    rows::apply(app, key, next);
    for (k, w) in rows::writes(key, next) {
        crate::acctwrite::push(app, k, w);
    }
    save_state(app);
}

/// the answer to the age question: a yes is kept on the device and the switch goes on; anything else
/// leaves it off and says why.
fn answer_age(app: &mut App, key: &'static str, yes: bool) {
    if !yes {
        app.status = Some(tr("adult.no").into());
        return;
    }
    if let Err(e) = crate::adult::confirm() {
        app.status = Some(trf("adult.save_failed", &[("why", &e.to_string())]));
        return;
    }
    rows::apply(app, key, "on");
    app.settings.bad.retain(|(k, _)| *k != key);
    app.status = Some(trf("adult.yes", &[("what", key)]));
    save_state(app);
}

pub(crate) use backup::{imported, run as backup};
pub(crate) use typed::set;
pub(crate) use view::lines;
