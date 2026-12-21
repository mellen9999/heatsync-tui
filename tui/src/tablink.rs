//! `/share` and `/layout`: the open tabs as a heatsync.org/m/ link, and a link opened as tabs. a tab's own
//! channels are `t:` `k:` `y:`, its extra ones (a second channel of a platform) `t2:` `k2:` `y2:` after them
//! (`heatsync_core::layout`, `heatsync_core::tablegs`). youtube legs are left out both ways: here they are
//! live video ids, the link wants handles or channel ids.

use crate::app::App;
use crate::input::open_channel;
use heatsync_core::i18n::{tr, trf};
use heatsync_core::{layout, Channel, Platform};

/// one tab as a link's tab: the first channel of a platform is the tab's own, a later one rides as an extra.
pub(crate) fn tab_of(c: &Channel) -> layout::Tab {
    let mut t = layout::Tab::default();
    for (p, n) in c.subs() {
        let n = n.to_ascii_lowercase();
        match p {
            Platform::Twitch if t.twitch.is_none() => t.twitch = Some(n),
            Platform::Kick if t.kick.is_none() => t.kick = Some(n),
            Platform::Twitch | Platform::Kick => t.more.push((p, n)),
            Platform::Youtube => {}
        }
    }
    t
}

/// the open channels as a share link's layout ("" when nothing can be shared).
pub(crate) fn layout_of(app: &App) -> String {
    let tabs: Vec<layout::Tab> = app.channels.iter().map(tab_of).collect();
    layout::build(&tabs)
}

/// `/share`: copy the open channels as a heatsync.org/m/ link and show it.
pub(crate) fn share(app: &mut App) {
    let l = layout_of(app);
    if l.is_empty() {
        app.status = Some(tr("input.status_share_none").into());
        return;
    }
    let link = format!("https://heatsync.org/m/{l}");
    app.status = Some(match crate::copyto::clip(&link) {
        Ok(via) => crate::copyto::said(
            via,
            trf("input.status_copied", &[("via", via), ("link", &link)]),
        ),
        Err(e) => format!("{e} — {link}"),
    });
}

/// `/layout <link>`: open every channel in a share link. a tab with several
/// platforms becomes one merged tab; already-open ones just focus/merge.
pub(crate) fn open(app: &mut App, link: &str) {
    let tabs = layout::parse(link);
    if tabs.is_empty() {
        app.status = Some(tr("input.status_layout_empty").into());
        return;
    }
    let mut yt = 0;
    let mut opened = 0;
    for t in &tabs {
        let mut specs: Vec<String> = Vec::new();
        if let Some(n) = &t.twitch {
            specs.push(n.clone());
        }
        if let Some(n) = &t.kick {
            specs.push(format!("kick:{n}"));
        }
        // the extras follow the own channels, in the link's order
        for (p, n) in &t.more {
            match p {
                Platform::Twitch => specs.push(n.clone()),
                Platform::Kick => specs.push(format!("kick:{n}")),
                Platform::Youtube => yt += 1,
            }
        }
        if t.youtube.is_some() {
            yt += 1;
        }
        if !specs.is_empty() {
            open_channel(app, &specs.join("+"));
            opened += 1;
        }
    }
    app.status = Some(match (opened, yt) {
        (0, _) => tr("input.status_layout_yt_only").into(),
        (n, 0) => trf("input.status_layout_opened", &[("n", &n.to_string())]),
        (n, y) => trf(
            "input.status_layout_skipped",
            &[("n", &n.to_string()), ("y", &y.to_string())],
        ),
    });
}

#[cfg(test)]
mod tests;
