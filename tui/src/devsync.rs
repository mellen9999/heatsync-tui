//! what this terminal tells the account about what it did, so the person's other devices follow:
//! a dm thread read here is read there (the badge clears), a dm being typed shows as typing to the other
//! side, `U` marks every whisper read, and opening a feed post's replies counts one click on it. all of
//! it goes over the heatsync login on its own thread and never makes the screen wait.
//!
//! these are quiet calls, never asked for by name: an older server's 404, a busy server and a dead
//! network say nothing. only a login that has to be made again speaks, once a run, in the words every
//! other refusal uses, and it never signs the person out for it (a dead login still does, as anywhere).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use heatsync_core::devsync as d;
use heatsync_core::i18n::{tr, trf};
use heatsync_core::TabKind;
use serde_json::Value;

use crate::app::App;
use crate::hsauth::{consent_old, Client};
use crate::social::{fail, Msg};
use crate::talk;

/// threads waiting to be told read are kept this many at most.
const KEEP: usize = 64;

#[derive(Default)]
pub(crate) struct State {
    clicks: d::Clicks,
    /// threads a dm landed in since they were last told read: sent once the whispers tab is in front.
    unread: Vec<String>,
    /// the refusal sentence went out this run (shared with the threads that send it).
    said: Arc<AtomicBool>,
}

/// the sentence for a refused quiet call, the first time only: later ones are an empty line, which the
/// status bar ignores.
fn once(said: &AtomicBool, words: Option<String>) -> String {
    match words {
        Some(w) if !said.swap(true, Ordering::Relaxed) => w,
        _ => String::new(),
    }
}

/// an answer the person has to act on (log in again), as opposed to one that is only not-now.
fn worth_saying(st: u16, v: &Value) -> bool {
    let code = v.get("error_code").and_then(Value::as_str);
    (st == 401 && code == Some("cli_token_invalid"))
        || (st == 403
            && (consent_old(v)
                || matches!(
                    code,
                    Some("scope_missing" | "relink_required" | "not_linked")
                )
                || v.get("relink_required").and_then(Value::as_bool) == Some(true)
                || v.get("needs_consent").and_then(Value::as_bool) == Some(true)))
}

impl Client {
    /// one call nobody asked for by name: the body on a 200; `Err(Some(words))` when the login has to be
    /// renewed or allowed again; `Err(None)` for anything else (404 from an older server, 429, 5xx, no
    /// network). `chat` = the route needs the chat permission, else the account one.
    fn quiet(
        &self,
        method: &str,
        path: &str,
        body: Option<Value>,
        chat: bool,
    ) -> Result<Value, Option<String>> {
        match self.call(method, path, body) {
            Ok((200, v)) => Ok(v),
            Ok((st, v)) if worth_saying(st, &v) => Err(Some(fail(self.base(), st, &v, chat))),
            _ => Err(None),
        }
    }
}

fn now_ms() -> u64 {
    crate::clock::now_ms().max(0) as u64
}

/// a dm landed in a thread (not yours): it is told read once the whispers tab is in front.
pub(crate) fn dm_landed(app: &mut App, thread: Option<String>) {
    let Some(t) = thread else { return };
    let s = &mut app.special.sync;
    if !s.unread.contains(&t) {
        if s.unread.len() >= KEEP {
            s.unread.remove(0);
        }
        s.unread.push(t);
    }
}

/// every loop: tell the account what the screen now shows.
pub(crate) fn tick(app: &mut App) {
    read_due(app);
}

/// the threads a dm landed in are on screen when the whispers tab is: read up to now.
fn read_due(app: &mut App) {
    if app.special.sync.unread.is_empty()
        || app
            .channels
            .get(app.focus)
            .is_none_or(|c| c.kind != TabKind::Whispers)
    {
        return;
    }
    let threads = std::mem::take(&mut app.special.sync.unread);
    let Some(c) = talk::client(app) else { return };
    let (at, said) = (crate::clock::now_secs(), app.special.sync.said.clone());
    talk::spawn(app, c, move |c| {
        for t in &threads {
            if let Err(w) = c.quiet("PUT", &d::read_path(t), Some(d::read_body(at)), false) {
                return Msg::Say(once(&said, w));
            }
        }
        Msg::Say(String::new())
    });
}

/// `U` on the whispers tab: every whisper is read, here and on the person's other devices.
pub(crate) fn whispers_read(app: &mut App) {
    if app
        .channels
        .get(app.focus)
        .is_none_or(|c| c.kind != TabKind::Whispers)
    {
        app.status = Some(tr("devsync.only_whispers").into());
        return;
    }
    let Some(c) = talk::client(app) else {
        app.status = Some(tr("input.talk_no_login").into());
        return;
    };
    talk::spawn(app, c, |c| {
        Msg::Say(match c.call("POST", d::WHISPERS_READ_PATH, None) {
            Ok((200, v)) => match d::marked(&v) {
                0 => tr("devsync.none").into(),
                n => trf("devsync.marked", &[("n", &n.to_string())]),
            },
            // an older server has no such route: nothing to say about it
            Ok((404, _)) => String::new(),
            Ok((st, v)) => fail(c.base(), st, &v, false),
            Err(e) => e,
        })
    });
}

/// a feed post's replies were opened: one click on it, at most one a minute (the server's own window),
/// never on a post the server says is yours (it refuses, and that is silent).
pub(crate) fn opened(app: &mut App, post: &str) {
    if !d::plain_id(post) || !app.special.sync.clicks.take(post, now_ms()) {
        return;
    }
    let Some(c) = talk::client(app) else { return };
    let (post, said) = (post.to_string(), app.special.sync.said.clone());
    talk::spawn(app, c, move |c| {
        let r = c.quiet("POST", &d::heat_path(&post), None, true);
        Msg::Say(once(&said, r.err().flatten()))
    });
}

#[cfg(test)]
mod tests;
