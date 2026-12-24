//! `R` on the settings screen: every row back to what a fresh install has, after a yes. the tabs, the
//! login, the language and what you wrote (rules, notes, blocks) are not rows here and stay; so does the
//! one row that is about the tab in front (`quiet_tabs`).

use super::rows::{self, Kind, ROWS};
use crate::app::App;
use crate::config::{parse, render};
use heatsync_core::i18n::{tr, trf};

/// the rows a reset leaves alone.
pub(super) const KEEP: [&str; 2] = ["quiet_tabs", "lang"];

/// the word a fresh install has for the stored key `key`: the one word whose file line writes the same file
/// as no line at all. None when no word or more than one does (a key the config file does not keep).
pub(super) fn default_word(key: &str, kind: Kind) -> Option<&'static str> {
    // a key the file names is pinned (written in full from then on): the comparison is of values only
    let text = |line: &str| {
        let mut c = parse(line);
        c.pinned.clear();
        render(&c)
    };
    let base = text("");
    let mut same = rows::words(kind)
        .into_iter()
        .filter(|w| text(&format!("{key}={w}\n")) == base);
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
        // a merged row goes back key by key: each stored key has its own default
        let mut moved = false;
        for (key, kind) in rows::parts(row) {
            let Some(d) = default_word(key, kind) else {
                continue;
            };
            if rows::stored_current(app, key) != d {
                rows::apply(app, key, d);
                moved = true;
            }
        }
        n += usize::from(moved);
    }
    app.settings.bad.retain(|(k, _)| KEEP.contains(k));
    if n > 0 {
        crate::save_state(app);
    }
    app.status = Some(trf("settings.reset_done", &[("n", &n.to_string())]));
}
