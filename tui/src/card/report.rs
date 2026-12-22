//! `r` on a card: report this person to heatsync's moderators, the way the site's card does. three
//! steps in the card itself: pick a reason (a number), an optional note (typed, enter), and one more
//! look before it goes (`y`). esc stops at any step. nothing is sent until that `y`, and what the
//! server answers is said in plain words. only a person with a heatsync account can be reported (the
//! report names their account). it needs no login of yours: signed out it goes to the site's no-account
//! door and lands in the moderators' queue (crate::feedact).

use super::{Card, Load};
use crate::app::App;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use heatsync_core::feedact::{post_id, REASONS};
use heatsync_core::i18n::{tr, trf};
use ratatui::text::Line;

/// the most characters of a note (the route's own limit).
const NOTE_MAX: usize = 500;

pub(crate) enum Report {
    /// waiting for a reason's number.
    Reason,
    /// the reason is picked; the note is being typed.
    Note(&'static str, String),
    /// everything is in; waiting for `y`.
    Sure(&'static str, String),
}

/// the heatsync account behind the open card, if it has one.
fn account(c: &Card) -> Option<String> {
    match &c.load {
        Load::Got(i) => i.profile_id.clone().filter(|id| post_id(id)),
        _ => None,
    }
}

/// `r`: begin a report of the person on the card.
pub(super) fn start(app: &mut App) {
    if !crate::talk::live(app) {
        app.status = Some(tr("input.talk_no_login").into());
        return;
    }
    let Some(c) = app.card.as_mut() else { return };
    if account(c).is_none() {
        app.status = Some(tr("card.report_none").into());
        return;
    }
    c.report = Some(Report::Reason);
    app.status = None;
}

/// the keys of a report in the making.
pub(super) fn key(app: &mut App, k: KeyEvent) {
    let Some(c) = app.card.as_mut() else { return };
    let Some(step) = c.report.take() else { return };
    if k.code == KeyCode::Esc {
        return;
    }
    match step {
        Report::Reason => {
            let n = match k.code {
                KeyCode::Char(d @ '1'..='9') => d as usize - '1' as usize,
                _ => usize::MAX,
            };
            c.report = Some(match REASONS.get(n) {
                Some(r) => Report::Note(r, String::new()),
                None => Report::Reason,
            });
        }
        Report::Note(reason, mut text) => {
            match k.code {
                KeyCode::Enter => {
                    c.report = Some(Report::Sure(reason, text));
                    return;
                }
                KeyCode::Backspace => {
                    text.pop();
                }
                KeyCode::Char(ch)
                    if !ch.is_control()
                        && !k.modifiers.contains(KeyModifiers::CONTROL)
                        && text.chars().count() < NOTE_MAX =>
                {
                    text.push(ch);
                }
                _ => {}
            }
            c.report = Some(Report::Note(reason, text));
        }
        Report::Sure(reason, text) => {
            if k.code == KeyCode::Char('y') {
                if let Some(id) = account(c) {
                    crate::feedact::report_user(app, id, reason, text);
                }
            }
        }
    }
}

/// what the report in the making asks, as lines at the top of the card.
pub(super) fn lines(c: &Card, w: usize) -> Vec<Line<'static>> {
    let who = c.user.as_str();
    let cut = |s: String| -> String { s.chars().take(w).collect() };
    let text = match &c.report {
        Some(Report::Reason) => {
            let list: Vec<String> = REASONS
                .iter()
                .enumerate()
                .map(|(i, r)| format!("{} {r}", i + 1))
                .collect();
            trf(
                "card.report_ask",
                &[("name", who), ("list", &list.join(" · "))],
            )
        }
        Some(Report::Note(reason, note)) => trf(
            "card.report_note",
            &[("name", who), ("reason", reason), ("note", note)],
        ),
        Some(Report::Sure(reason, note)) => {
            let note = if note.trim().is_empty() {
                String::new()
            } else {
                format!(" · “{}”", note.trim())
            };
            trf(
                "card.report_sure",
                &[("name", who), ("reason", reason), ("note", &note)],
            )
        }
        None => return Vec::new(),
    };
    vec![
        Line::styled(
            format!(" {}", cut(heatsync_core::sanitize::clean(&text))),
            crate::palette::TEXT.add_modifier(ratatui::style::Modifier::REVERSED),
        ),
        Line::raw(""),
    ]
}
