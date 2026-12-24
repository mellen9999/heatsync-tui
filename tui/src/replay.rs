//! `/vod <id|link> [time]`: a twitch vod's chat as a tab of its own, paced by a clock of ours. the tab is
//! marked `▶ replay`, wears the vod time, draws the room's emotes as its live tab does and sends nothing.
//! space pauses, `,` `.` seek 5s, `<` `>` a minute, `[` `]` change the speed, `t` types a time, `w` watches,
//! `x` closes. the parse and the clock are core `replay`.

use std::sync::mpsc::{channel, Receiver, Sender};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use heatsync_core::i18n::tr;
use heatsync_core::replay::{self, Bucket, Gap, Replay, Vod};
use heatsync_core::{Channel, Platform, TabKind};

use crate::app::{App, Feed, InputMode};

const CAP: usize = 500;

pub(crate) enum Msg {
    Vod {
        id: String,
        at: i64,
        res: Result<Vod, u16>,
    },
    Bucket {
        id: String,
        bucket: i64,
        got: Option<Bucket>,
    },
}

/// the answers on their way back from the fetch threads.
pub(crate) struct Io {
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
}

impl Default for Io {
    fn default() -> Self {
        let (tx, rx) = channel();
        Io { tx, rx }
    }
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// the tab of this vod, loaded or still loading (its name is the id until the vod answers).
fn find(channels: &[Channel], id: &str) -> Option<usize> {
    channels.iter().position(|c| {
        c.kind == TabKind::Replay && c.replay.as_ref().map_or(c.name == id, |r| r.vod.id == id)
    })
}

/// `/vod`. in a replay tab a bare time jumps there.
pub(crate) fn command(app: &mut App, arg: &str) {
    let mut words = arg.split_whitespace();
    let (first, second) = (words.next().unwrap_or(""), words.next());
    let here = app.channels.get(app.focus).and_then(|c| c.replay.as_ref());
    if let (Some(_), None, Some(at)) = (here, second, replay::offset(first)) {
        // a long run of digits is a vod's id, not a time
        if first.len() < 7 {
            return change(app, |r, now| r.seek_to(at * 1000, now));
        }
    }
    let time = second.map(replay::offset);
    let named = replay::vod_ref(first).filter(|_| time != Some(None) && words.next().is_none());
    let Some((id, linked)) = named else {
        app.status = Some(tr("replay.usage").into());
        return;
    };
    let at = time.flatten().or(linked);
    if let Some(i) = find(&app.channels, &id) {
        app.focus = i;
        if let Some(at) = at {
            change(app, |r, now| r.seek_to(at * 1000, now));
        }
        return;
    }
    if matches!(app.feed, Feed::Mock(_)) {
        app.status = Some(tr("replay.demo").into());
        return;
    }
    let mut ch = Channel::new(&id, Platform::Twitch, CAP);
    ch.kind = TabKind::Replay;
    ch.owner = format!("▶ {} {id}", tr("replay.label"));
    app.channels.push(ch);
    app.emotes.push(app.globals.clone().into());
    app.focus = app.channels.len() - 1;
    app.status = Some(tr("replay.loading").into());
    let tx = app.vods.tx.clone();
    let at = at.unwrap_or(0);
    std::thread::spawn(move || {
        let res = crate::http::vod(&id);
        let _ = tx.send(Msg::Vod { id, at, res });
    });
}

fn close(app: &mut App, i: usize) {
    app.channels.remove(i);
    app.emotes.remove(i);
    app.focus = app.focus.min(app.channels.len().saturating_sub(1));
}

pub(crate) fn landed(app: &mut App, msg: Msg) {
    match msg {
        Msg::Vod { id, at, res } => {
            // the tab was closed while the vod was asked for
            let Some(i) = find(&app.channels, &id) else {
                return;
            };
            let why = match res {
                Ok(v) if v.broadcast => {
                    let channel = v.channel.clone();
                    let ch = &mut app.channels[i];
                    ch.name = channel.clone();
                    ch.replay = Some(Box::new(Replay::new(v, at, now())));
                    app.status = None;
                    crate::feed::spawn_emote_fetch(&app.emote_tx, Platform::Twitch, channel);
                    return;
                }
                Ok(_) => "replay.only_stream",
                Err(404) => "replay.gone",
                Err(_) => "replay.failed",
            };
            close(app, i);
            app.status = Some(tr(why).into());
        }
        Msg::Bucket { id, bucket, got } => {
            let r = find(&app.channels, &id).and_then(|i| app.channels[i].replay.as_mut());
            if let Some(r) = r {
                r.landed(bucket, got, now());
            }
        }
    }
}

/// one beat of every replay tab: ask for what is missing, draw what the clock crossed. true = redraw.
pub(crate) fn pump(app: &mut App) -> bool {
    let mut dirty = false;
    while let Ok(msg) = app.vods.rx.try_recv() {
        landed(app, msg);
        dirty = true;
    }
    let now = now();
    for i in 0..app.channels.len() {
        let ch = &mut app.channels[i];
        let Some(r) = ch.replay.as_mut() else {
            continue;
        };
        let step = r.tick(now);
        for bucket in step.ask {
            let tx = app.vods.tx.clone();
            let (id, room, start) = (r.vod.id.clone(), r.vod.channel.clone(), r.vod.start);
            std::thread::spawn(move || {
                let got = crate::http::replay_bucket(&room, bucket, start);
                let _ = tx.send(Msg::Bucket { id, bucket, got });
            });
        }
        let gap = r.gap(now);
        let paused = if r.playing() {
            String::new()
        } else {
            format!(" {}", tr("replay.paused"))
        };
        let speed = if r.rate() == 1.0 {
            String::new()
        } else {
            format!(" {}x", r.rate())
        };
        let label = format!(
            "▶ {} {} {}{speed}{paused}",
            tr("replay.label"),
            ch.name,
            replay::clock_text(r.pos(now))
        );
        let turned = gap != r.said;
        r.said = gap;
        if step.reset {
            ch.messages.clear();
            ch.view = None;
        }
        dirty |= step.reset || !step.lines.is_empty() || ch.owner != label;
        ch.owner = label;
        for m in step.lines {
            ch.deliver(m);
        }
        if i == app.focus {
            ch.mark_seen();
            if turned {
                app.status = gap.map(|g| {
                    tr(match g {
                        Gap::Loading => "replay.loading",
                        Gap::Unread => "replay.unread",
                        Gap::NotSaved => "replay.none",
                    })
                    .into()
                });
                dirty = true;
            }
        }
    }
    dirty
}

fn change(app: &mut App, f: impl FnOnce(&mut Replay, i64)) {
    let focus = app.focus;
    if let Some(r) = app.channels.get_mut(focus).and_then(|c| c.replay.as_mut()) {
        f(r, now());
    }
    pump(app);
}

/// a replay tab's own keys, ahead of the chat's. false = not one of them.
pub(crate) fn key(app: &mut App, k: KeyEvent) -> bool {
    let chord = KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER;
    let replaying = app
        .channels
        .get(app.focus)
        .is_some_and(|c| c.kind == TabKind::Replay);
    if !replaying || k.modifiers.intersects(chord) {
        return false;
    }
    match k.code {
        KeyCode::Char(' ') => change(app, Replay::toggle),
        KeyCode::Char(',') => change(app, |r, now| r.seek_by(-5_000, now)),
        KeyCode::Char('.') => change(app, |r, now| r.seek_by(5_000, now)),
        KeyCode::Char('<') => change(app, |r, now| r.seek_by(-60_000, now)),
        KeyCode::Char('>') => change(app, |r, now| r.seek_by(60_000, now)),
        KeyCode::Char('[') => change(app, |r, now| r.speed_by(-1, now)),
        KeyCode::Char(']') => change(app, |r, now| r.speed_by(1, now)),
        KeyCode::Char('t') => {
            if app.line.text().is_empty() {
                app.line.replace_range(0, 0, "/vod ");
            }
            app.mode = InputMode::Insert;
            app.line.focus();
            app.status = None;
        }
        KeyCode::Char('w') => {
            let id = app.channels[app.focus]
                .replay
                .as_ref()
                .map(|r| r.vod.id.clone());
            if let Some(id) = id {
                crate::input::open_link(app, &format!("https://www.twitch.tv/videos/{id}"));
            }
        }
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests;
