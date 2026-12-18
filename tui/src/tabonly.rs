//! `/only [twitch|kick|youtube]`: a merged tab shows one platform's lines (the site's per-tab platform
//! filter); `/only` alone shows every leg again. it holds until the app ends. your own lines stay.

use crate::app::App;
use heatsync_core::i18n::{tr, trf};
use heatsync_core::Platform;

pub(crate) fn run(app: &mut App, which: Option<&str>) {
    let want = match which {
        None => None,
        Some(w) => match Platform::from_id(if w == "yt" { "youtube" } else { w }) {
            Some(p) => Some(p),
            None => {
                app.status = Some(tr("slash.usage_only").into());
                return;
            }
        },
    };
    let Some(ch) = app
        .channels
        .get_mut(app.focus)
        .filter(|c| !c.kind.is_special())
    else {
        app.status = Some(tr("tabonly.not_merged").into());
        return;
    };
    let legs: Vec<Platform> = ch.subs().map(|(p, _)| p).collect();
    let merged = legs.iter().any(|p| Some(*p) != legs.first().copied());
    if !merged {
        app.status = Some(tr("tabonly.not_merged").into());
        return;
    }
    if let Some(p) = want.filter(|p| !legs.contains(p)) {
        app.status = Some(trf("tabonly.no_leg", &[("platform", p.id())]));
        return;
    }
    ch.only = want;
    crate::filters::refilter(app);
    app.status = Some(match want {
        Some(p) => trf("tabonly.on", &[("platform", p.id())]),
        None => tr("tabonly.off").into(),
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use heatsync_core::filter::hidden;

    #[test]
    fn a_merged_tab_shows_one_platform_and_then_all_again() {
        let mut a = crate::special::tests::app();
        let i = a
            .channels
            .iter()
            .position(|c| !c.kind.is_special())
            .expect("a channel tab");
        a.focus = i;
        run(&mut a, Some("kick"));
        assert_eq!(a.status.as_deref(), Some(tr("tabonly.not_merged")));
        if a.channels[i].platform != Platform::Kick {
            a.channels[i].extra.push((Platform::Kick, "x".into()));
        } else {
            a.channels[i].extra.push((Platform::Twitch, "x".into()));
        }
        let kinds: Vec<Platform> = a.channels[i].subs().map(|(p, _)| p).collect();
        let keep = kinds[1];
        for p in [Platform::Twitch, Platform::Kick, Platform::Youtube] {
            let mut m = crate::sendmark::stand_in(p, "x", "amy", "hi", 1);
            m.extra.send = None;
            a.channels[i].record(m, 1);
        }
        run(&mut a, Some(keep.id()));
        assert_eq!(a.channels[i].only, Some(keep));
        let shown: Vec<Platform> = a.channels[i]
            .messages
            .iter()
            .filter(|m| !hidden(m) && m.user == "amy")
            .map(|m| m.platform)
            .collect();
        assert_eq!(shown, [keep]);
        run(&mut a, None);
        assert_eq!(a.status.as_deref(), Some(tr("tabonly.off")));
        assert!(a.channels[i]
            .messages
            .iter()
            .filter(|m| m.user == "amy")
            .all(|m| !hidden(m)));
        run(&mut a, Some("myspace"));
        assert_eq!(a.status.as_deref(), Some(tr("slash.usage_only")));
    }
}
