//! `R` on the settings screen: every row back to what a fresh install has, after a yes. the tabs, the
//! login, the language and what you wrote (rules, notes, blocks) are not rows here and stay; so does the
//! one row that is about the tab in front (`quiet_tabs`).

use super::rows::{self, Row, ROWS};
use crate::app::App;
use crate::config::{parse, render};
use heatsync_core::i18n::{tr, trf};

/// the rows a reset leaves alone.
pub(super) const KEEP: [&str; 2] = ["quiet_tabs", "lang"];

/// the word a fresh install has for `row`: the one word whose file line writes the same file as no line
/// at all. None when no word or more than one does (a row the config file does not keep).
pub(super) fn default_word(row: &Row) -> Option<&'static str> {
    // a key the file names is pinned (written in full from then on): the comparison is of values only
    let text = |line: &str| {
        let mut c = parse(line);
        c.pinned.clear();
        render(&c)
    };
    let base = text("");
    let mut same = rows::words(row.kind)
        .into_iter()
        .filter(|w| text(&format!("{}={w}\n", row.key)) == base);
    let first = same.next()?;
    same.next().is_none().then_some(first)
}

/// `R`: ask first.
pub(super) fn ask(app: &mut App) {
    app.settings.reset_ask = true;
    app.status = Some(tr("settings.reset_ask").into());
}

/// the answer: a `y` puts every row back and saves, anything else leaves them.
pub(super) fn answer(app: &mut App, yes: bool) {
    if !yes {
        app.status = Some(tr("settings.reset_no").into());
        return;
    }
    let mut n = 0;
    for row in ROWS.iter().filter(|r| !KEEP.contains(&r.key)) {
        let Some(d) = default_word(row) else { continue };
        if rows::current(app, row.key) != d {
            rows::apply(app, row.key, d);
            n += 1;
        }
    }
    app.settings.bad.retain(|(k, _)| KEEP.contains(k));
    if n > 0 {
        crate::save_state(app);
    }
    app.status = Some(trf("settings.reset_done", &[("n", &n.to_string())]));
}
