//! `/status`: the twitch channel of this tab in one line — live (for how long, how many watch) or
//! offline, the title, game and language it has set, and the chat modes on now. the stream part is
//! twitch's public gql (the one the go-live check asks, nothing new leaves the machine); the modes are
//! what the room itself last said.

use crate::app::{App, Feed};
use crate::hsauth::Note;
use crate::http::{self, StreamStatus};
use heatsync_core::i18n::{tr, trf};
use heatsync_core::Platform;

/// `2h 5m`, `14m`.
fn uptime(secs: u64) -> String {
    let (h, m) = (secs / 3600, secs % 3600 / 60);
    if h > 0 {
        format!("{h}h {m}m")
    } else {
        format!("{m}m")
    }
}

/// `12,345`.
fn grouped(n: u64) -> String {
    let d = n.to_string();
    let mut out = String::new();
    for (i, c) in d.chars().enumerate() {
        if i > 0 && (d.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// the one line: `#chan · live · 2h 5m · 1,234 viewers · "title" · game · en · slow mode 30s`.
pub(super) fn line(chan: &str, s: Option<&StreamStatus>, modes: &str, now: u64) -> String {
    let mut parts = vec![format!("#{chan}")];
    match s {
        None => parts.push(tr("slash.status_none").into()),
        Some(s) => {
            parts.push(match s.live {
                Some((at, n)) => trf(
                    "slash.status_live",
                    &[
                        ("span", &uptime(now.saturating_sub(at))),
                        ("viewers", &grouped(n)),
                    ],
                ),
                None => tr("slash.status_offline").into(),
            });
            if !s.title.is_empty() {
                parts.push(format!("\"{}\"", s.title));
            }
            parts.extend(
                [&s.game, &s.lang]
                    .into_iter()
                    .filter(|w| !w.is_empty())
                    .cloned(),
            );
        }
    }
    parts.push(modes.into());
    parts.join(" · ")
}

pub(super) fn run(app: &mut App) {
    let Some(ch) = app.channels.get(app.focus) else {
        return;
    };
    let Some(chan) = ch
        .subs()
        .find(|(p, _)| *p == Platform::Twitch)
        .map(|(_, n)| n.to_string())
    else {
        app.status = Some(tr("slash.status_needs_tab").into());
        return;
    };
    let modes = match app.rooms.on_now(&chan) {
        None => trf("slash.status_joining", &[("chan", &chan)]),
        Some(on) if on.is_empty() => tr("slash.status_modes_none").into(),
        Some(on) => on.join(" · "),
    };
    // the offline demo asks nothing of the network: it says what the room has said
    if matches!(app.feed, Feed::Mock(_)) {
        app.status = Some(line(&chan, None, &modes, 0));
        return;
    }
    app.status = Some(tr("slash.status_loading").into());
    let tx = app.hs_tx.clone();
    std::thread::spawn(move || {
        let s = http::twitch_status(&chan);
        let text = line(&chan, s.as_ref(), &modes, crate::clock::now_secs());
        // the answer lands like a mod action's: a row in the room's tab and the status line
        let _ = tx.send(Note {
            platform: Platform::Twitch,
            channel: chan,
            text,
            sent: false,
            is_send: false,
            used: Vec::new(),
            logged_out: false,
            undo: None,
            link: false,
            words: String::new(),
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::handle_key;
    use crate::special::tests::app;
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use heatsync_core::proto::RoomState;

    #[test]
    fn the_line_says_live_for_how_long_to_how_many_then_what_and_the_modes() {
        let s = StreamStatus {
            live: Some((1_000, 12_345)),
            title: "day one".into(),
            game: "Doom".into(),
            lang: "en".into(),
        };
        let live = trf(
            "slash.status_live",
            &[("span", "2h 5m"), ("viewers", "12,345")],
        );
        assert_eq!(
            line("x_7", Some(&s), "slow mode 30s", 1_000 + 2 * 3600 + 5 * 60),
            format!("#x_7 · {live} · \"day one\" · Doom · en · slow mode 30s")
        );
        let off = StreamStatus {
            live: None,
            title: String::new(),
            game: String::new(),
            lang: String::new(),
        };
        let none = tr("slash.status_modes_none");
        assert_eq!(
            line("x_7", Some(&off), none, 0),
            format!("#x_7 · {} · {none}", tr("slash.status_offline"))
        );
        assert_eq!(
            line("x_7", None, none, 0),
            format!("#x_7 · {} · {none}", tr("slash.status_none"))
        );
        assert_eq!(
            (grouped(7), grouped(1000), grouped(1_234_567)),
            ("7".into(), "1,000".into(), "1,234,567".into())
        );
        assert_eq!(uptime(59), "0m");
    }

    fn send(a: &mut App, text: &str) {
        a.mode = crate::app::InputMode::Insert;
        a.line.replace_range(0, a.line.text().chars().count(), text);
        handle_key(a, KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    }

    #[test]
    fn the_demo_says_the_modes_the_room_said_and_a_kick_tab_needs_twitch() {
        let mut a = app();
        a.focus = 0;
        send(&mut a, "/status");
        let joining = trf("slash.status_joining", &[("chan", "x_7")]);
        assert_eq!(a.status, Some(line("x_7", None, &joining, 0)));
        a.rooms.update(
            "x_7",
            RoomState {
                slow: Some(30),
                followers: Some(-1),
                emote_only: Some(true),
                subs_only: Some(false),
            },
        );
        send(&mut a, "/status");
        assert_eq!(
            a.status,
            Some(line("x_7", None, "slow mode 30s · emote-only on", 0))
        );
        a.focus = 1;
        send(&mut a, "/status");
        assert_eq!(a.status.as_deref(), Some(tr("slash.status_needs_tab")));
    }
}
