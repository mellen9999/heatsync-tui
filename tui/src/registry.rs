//! `/registry [name]`: the streamer's channels on the other platforms, from heatsync's public registry
//! (the site's search › registry): `xqc · twitch xqc · kick xqc`. no name asks about this tab's channel;
//! a name is read as `/join` reads it (`kick:name`, `yt:@handle`, a pasted address). the answer is the
//! status line. the demo never asks.

use heatsync_core::i18n::{tr, trf};
use heatsync_core::Platform;
use serde_json::Value;

use crate::app::{App, Feed};
use crate::social::Msg;

/// `/registry [name]`.
pub(crate) fn run(app: &mut App, name: Option<&str>) {
    let who = match name.map(str::trim).filter(|n| !n.is_empty()) {
        Some(n) => Some(crate::parse_sub(n)),
        None => app
            .channels
            .get(app.focus)
            .filter(|c| c.kind == heatsync_core::TabKind::Channel)
            .and_then(|c| c.subs().next().map(|(p, n)| (p, n.to_string()))),
    };
    let Some((platform, handle)) = who.filter(|(_, h)| !h.is_empty() && h.len() <= 100) else {
        app.status = Some(tr("slash.usage_registry").into());
        return;
    };
    if matches!(app.feed, Feed::Mock(_)) {
        app.status = Some(tr("registry.demo").into());
        return;
    }
    app.status = Some(trf("registry.asking", &[("name", &handle)]));
    let tx = app.special.social_tx.clone();
    std::thread::spawn(move || {
        let line = match crate::http::registry(word(platform), &handle) {
            Ok(Some(v)) => line(&v).unwrap_or_else(|| trf("registry.none", &[("name", &handle)])),
            Ok(None) => trf("registry.none", &[("name", &handle)]),
            Err(()) => tr("registry.failed").into(),
        };
        let _ = tx.send(Msg::Say(line));
    });
}

fn word(p: Platform) -> &'static str {
    match p {
        Platform::Twitch => "twitch",
        Platform::Kick => "kick",
        Platform::Youtube => "youtube",
    }
}

/// the registry's answer as one line: each platform it knows, with the name to open it by. `None` when
/// it names nothing.
fn line(v: &Value) -> Option<String> {
    let text = |k: &str| {
        v.get(k)
            .and_then(Value::as_str)
            .map(|t| heatsync_core::sanitize::clean(t.trim()))
            .filter(|t| !t.is_empty() && t.len() <= 100 && !t.contains(char::is_whitespace))
    };
    let yt = text("youtubeUsername")
        .map(|u| {
            if u.starts_with('@') {
                u
            } else {
                format!("@{u}")
            }
        })
        .or_else(|| text("youtubeChannelId"));
    let parts: Vec<String> = [
        text("twitch").map(|t| format!("twitch {t}")),
        text("kick").map(|k| format!("kick {k}")),
        yt.map(|y| format!("youtube {y}")),
    ]
    .into_iter()
    .flatten()
    .collect();
    (parts.len() > 1).then(|| parts.join(" · "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::special::tests::app;

    #[test]
    fn the_answer_names_each_platform_it_knows() {
        // the shape heatsync.org answered with on 12-18
        let v = serde_json::json!({"twitch": "xqc", "kick": "xqc", "youtubeUsername": null,
            "youtubeChannelId": null, "youtubeSource": null, "youtubeConfidence": 0});
        assert_eq!(line(&v).as_deref(), Some("twitch xqc · kick xqc"));
        let v = serde_json::json!({"twitch": "a", "kick": null, "youtubeUsername": "a_yt"});
        assert_eq!(line(&v).as_deref(), Some("twitch a · youtube @a_yt"));
        // one platform alone is no other channel; nothing to show breaks no line
        assert_eq!(line(&serde_json::json!({"twitch": "a"})), None);
        assert_eq!(
            line(&serde_json::json!({"twitch": "a", "kick": "b c\n"})),
            None
        );
    }

    #[test]
    fn the_demo_never_asks_and_no_channel_says_how() {
        let mut a = app();
        run(&mut a, Some("kick:xqc"));
        assert_eq!(a.status.as_deref(), Some(tr("registry.demo")));
        a.channels.clear();
        run(&mut a, None);
        assert_eq!(a.status.as_deref(), Some(tr("slash.usage_registry")));
    }
}
