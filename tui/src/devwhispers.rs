//! twitch whispers with no heatsync account: read over twitch's eventsub websocket and sent through helix, both
//! with the login kept on this machine (`login twitch`, which asks for whispers with everything else). a login made
//! before that lacks the permission: opening the whispers tab (or a `/w`) asks once for all of them, and never
//! again. one path at a time: a heatsync login that
//! carries whispers ([`account`]) keeps them, and this reader stops. twitch keeps no history, and nothing here
//! is written to disk. nothing here ever prints or logs a token.

use std::io::ErrorKind;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use heatsync_core::i18n::{tr, trf};
use heatsync_core::proto::eventsub::{self, Frame};
use heatsync_core::proto::SpecialLine;
use heatsync_core::social::{Contact, Echo};
use heatsync_core::{Platform, TabKind};
use serde_json::{json, Value};
use tungstenite::protocol::WebSocketConfig;
use tungstenite::Message as WsMsg;

use crate::app::{App, Feed};
use crate::dial::{self, tcp_of, Backoff, Socket};
use crate::grant::{self, agent, Check, Fate, Source};
use crate::net::ChatEvent;
use crate::social::{Msg, Told};
use crate::special;

const READ: &str = "user:read:whispers";
const MANAGE: &str = crate::union::WHISPERS;
/// how often a waiting reader looks up to see whether it was stopped.
const TICK: Duration = Duration::from_millis(200);
const WELCOME: Duration = Duration::from_secs(10);
const BACKOFF_MAX: Duration = Duration::from_secs(60);
const MAX_BODY: u64 = 64 << 10;

/// where twitch is. the tests point it at this machine.
#[derive(Clone)]
pub(crate) struct Ends {
    helix: String,
    ws: String,
    /// added to twitch's keepalive before a silent line is called dead.
    slack: Duration,
}

impl Default for Ends {
    fn default() -> Ends {
        Ends {
            helix: "https://api.twitch.tv/helix".into(),
            ws: "wss://eventsub.wss.twitch.tv/ws".into(),
            slack: Duration::from_secs(3),
        }
    }
}

/// why the reader gave up for good.
#[derive(Debug, PartialEq)]
enum Why {
    NeedScope,
    Revoked,
    LoggedOut,
}

#[derive(Debug, PartialEq)]
enum Event {
    Listening,
    Retrying,
    /// its row id is twitch's whisper id, so a redelivery is one row.
    Whisper(Box<SpecialLine>),
    Ended(Why),
}

struct Reader {
    rx: Receiver<Event>,
    stop: Arc<AtomicBool>,
}

impl Drop for Reader {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

#[derive(Default)]
pub(crate) struct State {
    reader: Option<Reader>,
    /// why there is no reader and none will be started this run.
    ended: Option<String>,
    /// the reader stopped because the login lacks the whispers permission: opening the tab asks for it (once).
    need_scope: bool,
    /// the one ask is open in the browser, waiting for its yes.
    asking: bool,
    told_history: bool,
    /// the heatsync socket is signed in, so whispers come over it.
    pub(crate) socket: bool,
    /// the heatsync login was turned down for whispers (no account permission).
    pub(crate) refused: bool,
    sent: u64,
    ends: Ends,
}

/// a heatsync login carries whispers here.
pub(crate) fn account(app: &App) -> bool {
    let d = &app.special.direct;
    d.socket || (app.hs.is_some() && !d.refused)
}

/// a live run holding a twitch login on this machine: whispers can go through it, with the permission or the ask
/// for it. the demo and a signed-out run have none.
pub(crate) fn device(app: &App) -> bool {
    matches!(app.feed, Feed::Live { .. }) && app.twitch_src.as_ref().is_some_and(|s| !s.is_gone())
}

/// the one line an empty whispers tab says, whoever is logged in. each names the command that moves the tab on:
/// no login = both ways in, a twitch login = its missing permission or the dms' own login, a heatsync login = none.
pub(crate) fn empty_line(app: &App) -> Option<&str> {
    if account(app) {
        return None;
    }
    if !device(app) {
        return app.hs.is_none().then(|| tr("whispers.signed_out"));
    }
    let d = &app.special.direct;
    match &d.ended {
        Some(why) => Some(why),
        None => d.told_history.then(|| tr("whispers.twitch_only")),
    }
}

/// what `w` and `/dm` say with a twitch login and no heatsync one: dms and the list of them live on the account.
pub(crate) fn dms_need_heatsync(app: &App) -> bool {
    !account(app) && device(app)
}

fn words(why: Why) -> String {
    match why {
        Why::NeedScope => tr("whispers.need_scope").into(),
        Why::Revoked => format!("{} · {}", tr("whispers.revoked"), tr("whispers.need_scope")),
        Why::LoggedOut => grant::log_in_again(Platform::Twitch),
    }
}

/// does the login hold a permission that reads whispers (`user:manage:whispers`, or the older read-only one)?
fn can_read(scopes: &[String]) -> bool {
    scopes.iter().any(|s| s == READ || s == MANAGE)
}

/// twitch's own word on whether the login still lacks the whispers permission (false when it could not say).
fn lacks(src: &Source) -> bool {
    match src.look(crate::clock::now_secs() as i64) {
        Some((_, Check::Valid { scopes, .. })) => !can_read(&scopes),
        _ => false,
    }
}

/// the one line for a login that was asked and said no (or let the code run out).
fn off() -> String {
    trf(
        "devtools.off",
        &[("what", "whispers"), ("platform", "twitch")],
    )
}

/// the ask for every permission the login lacks, worded for whispers: the page and the code go out through `say`.
fn ask_for(
    src: &Source,
    still_lacks: &dyn Fn() -> bool,
    say: impl FnOnce(String),
) -> Result<(), String> {
    crate::union::ask(
        src,
        still_lacks,
        |url, code| {
            trf(
                "devtools.ask",
                &[
                    ("what", "whispers"),
                    ("platform", "twitch"),
                    ("url", url),
                    ("code", code),
                ],
            )
        },
        say,
    )
}

/// the whispers tab was opened with no heatsync login to fill it: say what stands in the way, if anything.
pub(crate) fn opened(app: &mut App) {
    let Some(src) = app.twitch_src.clone().filter(|s| !s.is_gone()) else {
        app.status = Some(tr("whispers.need_twitch").into());
        return;
    };
    let d = &mut app.special.direct;
    if d.need_scope && !d.asking {
        // the login lacks the permission and this is the person using the feature: ask once, for all of them
        d.asking = true;
        let tx = app.special.social_tx.clone();
        std::thread::spawn(move || {
            let said = tx.clone();
            let r = ask_for(&src, &|| lacks(&src), |t| {
                let _ = said.send(Msg::Asking(t));
            });
            let _ = tx.send(Msg::Allowed(r));
        });
    }
    if let Some(why) = &app.special.direct.ended {
        app.status = Some(why.clone());
    }
}

/// the ask opened by [`opened`] is over: a yes starts the reader on the next tick, a no says how to allow it.
pub(crate) fn allowed(app: &mut App, answer: Result<(), String>) {
    let d = &mut app.special.direct;
    d.asking = false;
    match answer {
        Ok(()) => {
            d.need_scope = false;
            d.ended = None;
            app.status = None;
        }
        Err(e) => {
            d.need_scope = false;
            let said = if e.is_empty() { off() } else { e };
            d.ended = Some(said.clone());
            app.status = Some(said);
        }
    }
}

/// once per tick: start or stop the reader, and take in what it heard.
pub(crate) fn tick(app: &mut App) {
    let wanted = matches!(app.feed, Feed::Live { .. })
        && !account(app)
        && special::find(app, TabKind::Whispers).is_some();
    if !wanted {
        // what it had queued goes with it: the other path tells those
        app.special.direct.reader = None;
        return;
    }
    if app.special.direct.reader.is_none() && app.special.direct.ended.is_none() {
        if let Some(src) = app.twitch_src.clone().filter(|s| !s.is_gone()) {
            app.special.direct.reader = Some(spawn(src, app.special.direct.ends.clone()));
        }
    }
    loop {
        let Some(Ok(ev)) = app.special.direct.reader.as_ref().map(|r| r.rx.try_recv()) else {
            return;
        };
        match ev {
            Event::Listening => {
                if !std::mem::replace(&mut app.special.direct.told_history, true) {
                    app.status = Some(tr("whispers.from_now").into());
                }
            }
            Event::Retrying => app.status = Some(tr("whispers.retrying").into()),
            Event::Whisper(line) => special::event(app, ChatEvent::Special(*line)),
            Event::Ended(why) => {
                app.special.direct.need_scope = why == Why::NeedScope;
                let said = words(why);
                app.status = Some(said.clone());
                app.special.direct.ended = Some(said);
                app.special.direct.reader = None;
            }
        }
    }
}

fn spawn(src: Arc<Source>, ends: Ends) -> Reader {
    let (tx, rx) = channel();
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    std::thread::spawn(move || run(&src, &ends, &tx, &flag));
    Reader { rx, stop }
}

fn stopped(stop: &AtomicBool) -> bool {
    stop.load(Ordering::SeqCst)
}

fn run(src: &Source, ends: &Ends, tx: &Sender<Event>, stop: &AtomicBool) {
    let mut backoff = Backoff::new(BACKOFF_MAX);
    while !stopped(stop) {
        let began = Instant::now();
        if let Some(why) = session(src, ends, tx, stop) {
            let _ = tx.send(Event::Ended(why));
            return;
        }
        let until = Instant::now() + backoff.wait(began.elapsed());
        while Instant::now() < until && !stopped(stop) {
            std::thread::sleep(TICK);
        }
    }
}

/// a socket that has been welcomed: it, the session to subscribe on, and the keepalive.
fn open(url: &str, stop: &AtomicBool) -> Option<(Socket, String, Duration)> {
    let cfg = WebSocketConfig::default()
        .max_message_size(Some(eventsub::FRAME_MAX))
        .max_frame_size(Some(eventsub::FRAME_MAX));
    let mut ws = dial::dial(url, Some(cfg), dial::DIAL).ok()?;
    tcp_of(&mut ws)?.set_read_timeout(Some(TICK)).ok()?;
    let began = Instant::now();
    while began.elapsed() < WELCOME && !stopped(stop) {
        if let Some(Frame::Welcome { session, keepalive }) = next(&mut ws).ok()? {
            return Some((ws, session, Duration::from_secs(keepalive)));
        }
    }
    None
}

/// Ok(None) = nothing within a tick; Err = the line is gone.
fn next(ws: &mut Socket) -> Result<Option<Frame>, ()> {
    match ws.read() {
        Ok(WsMsg::Text(t)) => Ok(Some(eventsub::frame(t.as_str()))),
        Ok(WsMsg::Close(_)) => Err(()),
        Ok(_) => {
            let _ = ws.flush();
            Ok(Some(Frame::Other))
        }
        Err(tungstenite::Error::Io(e))
            if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) =>
        {
            Ok(None)
        }
        Err(_) => Err(()),
    }
}

/// a reconnect address is followed to the server we dialled or to twitch's eventsub hosts, nowhere else.
fn ours(url: &str, ends: &Ends) -> bool {
    let (Ok(new), Ok(base)) = (url::Url::parse(url), url::Url::parse(&ends.ws)) else {
        return false;
    };
    let dialled = new.host_str() == base.host_str()
        && new.port_or_known_default() == base.port_or_known_default();
    let twitch = new.port_or_known_default() == Some(443)
        && new
            .host_str()
            .is_some_and(|h| h.ends_with(".wss.twitch.tv"));
    new.scheme() == base.scheme() && (dialled || twitch)
}

/// one connection, start to finish. Some = stop for good; None = try again.
fn session(src: &Source, ends: &Ends, tx: &Sender<Event>, stop: &AtomicBool) -> Option<Why> {
    let Some((token, check)) = src.look(crate::clock::now_secs() as i64) else {
        return Some(Why::LoggedOut);
    };
    let (client_id, user_id, scopes) = match check {
        Check::Valid {
            client_id,
            user_id,
            scopes,
            ..
        } => (client_id, user_id, scopes),
        Check::Invalid => {
            return match src.refused(&token) {
                Fate::Dropped | Fate::Unmanaged => Some(Why::LoggedOut),
                _ => None,
            }
        }
        Check::Down => return None,
    };
    if !can_read(&scopes) {
        return Some(Why::NeedScope);
    }
    let (mut ws, id, mut keepalive) = open(&ends.ws, stop)?;
    let status = agent()
        .post(format!("{}/eventsub/subscriptions", ends.helix))
        .header("Authorization", &format!("Bearer {token}"))
        .header("Client-Id", &client_id)
        .send_json(eventsub::subscription(&user_id, &id))
        .map(|r| r.status().as_u16());
    match status {
        Ok(202) => {}
        Ok(403) => return Some(Why::Revoked),
        _ => {
            let _ = tx.send(Event::Retrying);
            return None;
        }
    }
    let _ = tx.send(Event::Listening);
    let mut heard = Instant::now();
    let tell = |f: Frame| {
        if let Frame::Whisper(line) = f {
            let _ = tx.send(Event::Whisper(line));
        }
    };
    while !stopped(stop) {
        match next(&mut ws).ok()? {
            None if heard.elapsed() > keepalive + ends.slack => return None,
            None => {}
            Some(Frame::Revoked) => return Some(Why::Revoked),
            Some(Frame::Reconnect(url)) => {
                if !ours(&url, ends) {
                    return None;
                }
                // the old line stays until the new one is welcomed, then gives up what it still holds
                let (new, _, k) = open(&url, stop)?;
                while let Ok(Some(f)) = next(&mut ws) {
                    tell(f);
                }
                let _ = ws.close(None);
                (ws, keepalive, heard) = (new, k, Instant::now());
            }
            Some(f) => {
                heard = Instant::now();
                tell(f);
            }
        }
    }
    let _ = ws.close(None);
    None
}

/// `/w` with no heatsync login to carry it. true = the line was taken (the composer clears).
pub(crate) fn send(app: &mut App, known: Option<Contact>, to: &str, told: Told) -> bool {
    let Some(src) = app.twitch_src.clone().filter(|s| !s.is_gone()) else {
        app.status = Some(tr("whispers.need_twitch").into());
        return false;
    };
    app.status = Some(match &known {
        Some(w) => format!("{} → {}", tr("input.talk_verb_whisper"), w.login),
        None => trf("input.talk_looking_up", &[("to", to)]),
    });
    let (ends, tx) = (
        app.special.direct.ends.clone(),
        app.special.social_tx.clone(),
    );
    let to = to.to_string();
    std::thread::spawn(move || {
        let say = |t: String| {
            let _ = tx.send(Msg::Asking(t));
        };
        let _ = tx.send(match deliver(&src, &ends, known, &to, &told.text, &say) {
            Ok(who) => Msg::Whispered(who, told),
            Err(why) => Msg::Missing(why, format!("/w {to} {}", told.text)),
        });
    });
    true
}

/// a whisper twitch took: remember who, show it as your own line, and tell it back in the chat it was typed in.
pub(crate) fn sent(app: &mut App, who: Contact, told: Told) {
    app.special.direct.sent += 1;
    let echo = Echo {
        dm: false,
        to: who.id.clone(),
        id: format!("sent{}", app.special.direct.sent),
        at: (crate::clock::now_secs() * 1000) as i64,
        content: told.text.clone(),
        emotes: Vec::new(),
    };
    crate::inline::told(app, &who, &told);
    crate::talk::learn(app, who);
    special::event(app, ChatEvent::Echo(echo));
}

fn deliver(
    src: &Source,
    ends: &Ends,
    known: Option<Contact>,
    to: &str,
    text: &str,
    say: &dyn Fn(String),
) -> Result<Contact, String> {
    let down = || tr("whispers.err_down").to_string();
    let nobody = || trf("input.talk_no_user_twitch", &[("to", to)]);
    for first in [true, false] {
        let Some((token, check)) = src.look(crate::clock::now_secs() as i64) else {
            break;
        };
        let (client_id, user_id, scopes) = match check {
            Check::Valid {
                client_id,
                user_id,
                scopes,
                ..
            } => (client_id, user_id, scopes),
            Check::Invalid if first && src.refused(&token) == Fate::Renewed => continue,
            Check::Invalid => break,
            Check::Down => return Err(down()),
        };
        if !scopes.iter().any(|s| s == MANAGE) {
            // sending needs more than reading: asked once for every permission, then the same line goes out
            if first {
                let lacks_manage = || {
                    matches!(src.look(crate::clock::now_secs() as i64),
                        Some((_, Check::Valid { scopes, .. })) if !scopes.iter().any(|s| s == MANAGE))
                };
                match ask_for(src, &lacks_manage, say) {
                    Ok(()) => continue,
                    Err(e) if e.is_empty() => return Err(off()),
                    Err(e) => return Err(e),
                }
            }
            return Err(off());
        }
        let bearer = format!("Bearer {token}");
        let who = match &known {
            Some(w) => w.clone(),
            None => {
                let mut r = agent()
                    .get(format!("{}/users", ends.helix))
                    .query("login", to.to_lowercase())
                    .header("Authorization", &bearer)
                    .header("Client-Id", &client_id)
                    .call()
                    .map_err(|_| down())?;
                match r.status().as_u16() {
                    200 => {}
                    400 | 404 => return Err(nobody()),
                    429 => return Err(tr("whispers.err_rate").into()),
                    _ => return Err(down()),
                }
                let v: Value = r
                    .body_mut()
                    .with_config()
                    .limit(MAX_BODY)
                    .read_json()
                    .map_err(|_| down())?;
                let (id, login) = eventsub::user_of(&v).ok_or_else(nobody)?;
                Contact {
                    name: login.clone(),
                    login,
                    id,
                    dm: false,
                }
            }
        };
        let status = agent()
            .post(format!("{}/whispers", ends.helix))
            .query("from_user_id", &user_id)
            .query("to_user_id", &who.id)
            .header("Authorization", &bearer)
            .header("Client-Id", &client_id)
            .send_json(json!({ "message": text }))
            .map_err(|_| down())?
            .status()
            .as_u16();
        return Err(match status {
            204 => return Ok(who),
            400 => tr("whispers.err_refused").into(),
            // a token that ran out is renewed once; a live one turned down is the phone number
            401 if first
                && src.validate(&token) == Check::Invalid
                && src.refused(&token) == Fate::Renewed =>
            {
                continue
            }
            401 => tr("whispers.err_phone").into(),
            403 => tr("whispers.err_closed").into(),
            404 => nobody(),
            429 => tr("whispers.err_rate").into(),
            _ => down(),
        });
    }
    Err(grant::log_in_again(Platform::Twitch))
}

#[cfg(test)]
#[path = "devwhispers_tests.rs"]
mod tests;
