//! `o` (the picker) and `/open <channel>`: look at a stream by adding it as a tab, the way the explicit
//! add does (it is focused and saved; `x` closes it). a tab that already covers the channel is just
//! selected. a token with a part that names nothing is refused whole, never half-opened.

use crate::app::App;
use crate::{bad_part, input, linkedlegs, parse_tab};
use heatsync_core::i18n::trf;
use heatsync_core::Platform;

pub(crate) fn open(app: &mut App, tok: &str) {
    open_with(app, tok, &[]);
}

/// `/join <channel>`: the same open, with no check of the token's parts (`open_channel` reads it as typed).
pub(crate) fn join(app: &mut App, tok: &str) {
    let anchor = linkedlegs::anchor_of(tok, &[]);
    open_asking(app, tok, anchor);
}

/// open `tok`, and (one channel named) fill the tab with the streamer's other accounts when heatsync answers.
/// `also` is a youtube row's other names (its `@handle` names the streamer).
fn open_with(app: &mut App, tok: &str, also: &[String]) {
    // every `+`-joined feed of the token (the config's `channels=` is read by config::parse_channels, which also checks it)
    let subs = parse_tab(tok);
    if subs.is_empty() || bad_part(tok).is_some() {
        app.status = Some(trf("open.bad", &[("name", tok.trim())]));
        return;
    }
    let anchor = linkedlegs::anchor_of(tok, also);
    open_asking(app, tok, anchor);
}

fn open_asking(app: &mut App, tok: &str, anchor: Option<linkedlegs::Anchor>) {
    let existed = anchor.as_ref().is_some_and(|a| linkedlegs::held(app, a));
    input::open_channel(app, tok);
    if let Some(a) = anchor {
        linkedlegs::ask(app, a, !existed);
    }
}

/// `*` in the `o` list: every live follow not open yet becomes a tab, busiest first, up to the site's cap
/// of ten channel tabs (`core::followimport`). the first one opened is in front, and the line says how
/// many opened and how many did not fit.
pub(crate) fn open_follows(app: &mut App, rows: &[crate::picker::Entry]) {
    let held = |e: &crate::picker::Entry| {
        app.channels.iter().any(|c| {
            c.matches(e.platform, &e.name)
                || (e.platform == Platform::Youtube
                    && e.also.iter().any(|n| c.matches(Platform::Youtube, n)))
        })
    };
    let open: Vec<bool> = rows.iter().map(held).collect();
    let list: Vec<(Platform, &str, u64)> = rows
        .iter()
        .map(|e| (e.platform, e.name.as_str(), e.viewers.unwrap_or(0)))
        .collect();
    let tabs = app
        .channels
        .iter()
        .filter(|c| c.kind == heatsync_core::TabKind::Channel)
        .count();
    let (total, take) = heatsync_core::followimport::plan(
        &list,
        |p, n| {
            rows.iter()
                .zip(&open)
                .any(|(e, o)| *o && e.platform == p && e.name.eq_ignore_ascii_case(n))
        },
        tabs,
    );
    let key = match (rows.is_empty(), total, take.len()) {
        (true, ..) => "picker.follows_none",
        (_, 0, _) => "picker.follows_all_open",
        (_, _, 0) => "picker.follows_full",
        _ => "",
    };
    if !key.is_empty() {
        app.status = Some(heatsync_core::i18n::tr(key).into());
        return;
    }
    for &i in &take {
        open_row(app, &rows[i].spec(), &rows[i].also);
    }
    let first = &rows[take[0]];
    if let Some(i) = app
        .channels
        .iter()
        .position(|c| c.matches(first.platform, &first.name))
    {
        app.focus = i;
    }
    let (n, left) = (take.len().to_string(), (total - take.len()).to_string());
    app.status = Some(if take.len() < total {
        trf("picker.follows_some", &[("n", &n), ("left", &left)])
    } else {
        trf("picker.follows_opened", &[("n", &n)])
    });
}

/// a picker row: its spec opens it, unless a tab already holds the channel under one of `also` (its
/// other youtube names): that tab is selected.
pub(crate) fn open_row(app: &mut App, spec: &str, also: &[String]) {
    let held = app
        .channels
        .iter()
        .position(|c| also.iter().any(|n| c.matches(Platform::Youtube, n)));
    match held {
        Some(i) => {
            app.focus = i;
            crate::save_state(app);
        }
        None => open_with(app, spec, also),
    }
}

#[cfg(test)]
mod tests;
