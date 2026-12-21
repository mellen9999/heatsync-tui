//! what this terminal tells the account about what it did, so the person's other devices follow:
//! a dm thread read here is read there (the badge clears), a dm being typed shows as typing to the other
//! side, `U` marks every whisper and dm thread read, opening a feed post's replies counts one click on it, and what came in
//! while the app was closed (replies to your posts, posts that named you) is said at a logged-in start and
//! marked read once the feed tab is in front. all of
//! it goes over the heatsync login on its own thread and never makes the screen wait.
//!
//! these are quiet calls, never asked for by name: an older server's 404, a busy server and a dead
//! network say nothing. only a login that has to be made again speaks, once a run, in the words every
//! other refusal uses, and it never signs the person out for it (a dead login still does, as anywhere).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use heatsync_core::devsync as d;
use heatsync_core::i18n::{tr, trf};
use heatsync_core::{slash, social, TabKind};
use serde_json::Value;

use crate::app::{App, InputMode};
use crate::hsauth::{consent_old, Client};
use crate::social::{fail, Msg};
use crate::talk;

/// threads told as read are kept this many at most, people's threads likewise.
const KEEP: usize = 64;
/// a person with no thread yet is asked about again after this long.
const NO_THREAD_MS: u64 = 60_000;

#[derive(Default)]
pub(crate) struct State {
    typing: d::Typing,
    clicks: d::Clicks,
    /// threads a dm landed in since they were last told read: sent once the whispers tab is in front.
    unread: Vec<String>,
    /// a person's id → the thread of two they are in with you, as frames and the thread list told it.
    threads: HashMap<String, String>,
    /// people the thread list had no thread for, and when it was asked.
    none: HashMap<String, u64>,
    /// the refusal sentence went out this run (shared with the threads that send it).
    said: Arc<AtomicBool>,
    /// somebody typing in one of your dm threads: their name (None = not a contact) and when it was told.
    heard: Option<(Option<String>, u64)>,
    /// what came in while the app was closed, said and not yet in front of the person: marked read on the
    /// account once the feed tab is.
    away: Option<d::Away>,
}

/// how long a "typing…" frame is believed: the site's clear time (the sender repeats it while typing).
const TYPING_SHOWN_MS: u64 = 3_000;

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

/// a dm landed in a thread (not yours): it is told read once the whispers tab is in front. a thread of
/// two also teaches whose thread it is, so typing to them needs no lookup.
pub(crate) fn dm_landed(app: &mut App, person: Option<&str>, thread: Option<String>) {
    let Some(t) = thread else { return };
    let s = &mut app.special.sync;
    if let Some(p) = person {
        if s.threads.len() >= KEEP {
            s.threads.clear();
        }
        s.threads.insert(p.to_string(), t.clone());
    }
    if !s.unread.contains(&t) {
        if s.unread.len() >= KEEP {
            s.unread.remove(0);
        }
        s.unread.push(t);
    }
}

/// every loop: tell the account what the screen now shows, and what is being typed. true = the "typing…"
/// note ran out and the screen needs drawing again.
pub(crate) fn tick(app: &mut App) -> bool {
    read_due(app);
    away_seen(app);
    let now = now_ms();
    typing_due(app, now);
    let s = &mut app.special.sync;
    let gone = s
        .heard
        .as_ref()
        .is_some_and(|(_, at)| now.saturating_sub(*at) >= TYPING_SHOWN_MS);
    if gone {
        s.heard = None;
    }
    gone
}

/// somebody else is typing in one of your dm threads (their name, when they are a contact).
pub(crate) fn heard_typing(app: &mut App, name: Option<String>) {
    app.special.sync.heard = Some((name, now_ms()));
}

/// the passive word for the footer: who is typing, while the whispers tab is in front.
pub(crate) fn typing_note(app: &App) -> Option<String> {
    let (name, _) = app.special.sync.heard.as_ref()?;
    app.channels
        .get(app.focus)
        .filter(|c| c.kind == TabKind::Whispers)?;
    Some(match name {
        Some(n) => trf("dm.typing", &[("name", n)]),
        None => tr("dm.typing_some").to_string(),
    })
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

/// who the draft is a dm for: a `/dm name words` line whose name is someone you can dm.
fn typing_target(app: &App) -> Option<String> {
    let text = app.line.text();
    if !text.starts_with("/dm ") {
        return None;
    }
    let slash::Cmd::Dm(to, _) = slash::parse(&text) else {
        return None;
    };
    social::resolve(&app.special.contacts, true, &to).map(|c| c.id.clone())
}

/// a stand-in for the draft's text: it moved when the text did.
fn mark(text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

fn typing_due(app: &mut App, now: u64) {
    let target = (app.mode == InputMode::Insert)
        .then(|| typing_target(app))
        .flatten();
    let m = target.as_ref().map_or(0, |_| mark(&app.line.text()));
    let s = &mut app.special.sync;
    s.typing.see(target.as_deref(), m, now);
    if let Some(who) = s.typing.fire(now) {
        tell_typing(app, who, now);
    }
}

/// tell the thread you share with `who` that you are typing: its id from a frame, else the thread list
/// (asked at most once a minute per person: before the first dm there is no thread, and nothing to tell).
fn tell_typing(app: &mut App, who: String, now: u64) {
    let Some(c) = talk::client(app) else { return };
    let s = &mut app.special.sync;
    let said = s.said.clone();
    if let Some(t) = s.threads.get(&who).cloned() {
        talk::spawn(app, c, move |c| {
            let r = c.quiet("POST", &d::typing_path(&t), None, true);
            Msg::Say(once(&said, r.err().flatten()))
        });
        return;
    }
    if s.none
        .get(&who)
        .is_some_and(|at| now.saturating_sub(*at) < NO_THREAD_MS)
    {
        return;
    }
    if s.none.len() >= KEEP {
        s.none.clear();
    }
    s.none.insert(who.clone(), now);
    talk::spawn(app, c, move |c| {
        let list = match c.quiet("GET", d::THREADS_PATH, None, false) {
            Ok(v) => v,
            Err(w) => return Msg::Say(once(&said, w)),
        };
        let Some(t) = d::thread_with(&list, &who) else {
            return Msg::Say(String::new());
        };
        let r = c.quiet("POST", &d::typing_path(&t), None, true);
        Msg::Thread {
            person: who,
            thread: t,
            say: once(&said, r.err().flatten()),
        }
    });
}

/// the thread of two you share with `person` (their heatsync id), when this run has learned it.
pub(crate) fn thread_of(app: &App, person: &str) -> Option<String> {
    app.special.sync.threads.get(person).cloned()
}

/// the thread list named a thread for a person.
pub(crate) fn thread_found(app: &mut App, person: String, thread: String, say: String) {
    let s = &mut app.special.sync;
    s.none.remove(&person);
    if s.threads.len() >= KEEP {
        s.threads.clear();
    }
    s.threads.insert(person, thread);
    if !say.is_empty() {
        if crate::hsauth::is_logged_out(&say) {
            app.hs = None;
        }
        app.status = Some(say);
    }
}

/// `U` on the whispers tab: every whisper and every dm thread is read, here and on the person's other devices.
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
    let at = crate::clock::now_secs();
    talk::spawn(app, c, move |c| Msg::Say(read_all(c, at)));
}

/// the twitch whispers (one route marks every one), then each dm thread the list says has unread lines
/// (the site's one mark-all-dms route takes no cli login, so each thread is read the way opening it reads it).
/// the words: what was marked, "nothing unread" when nothing was, and none at all from a server that has neither route.
fn read_all(c: &Client, at: u64) -> String {
    let mut said: Vec<String> = Vec::new();
    let mut answered = false;
    match c.call("POST", d::WHISPERS_READ_PATH, None) {
        Ok((200, v)) => {
            answered = true;
            match d::marked(&v) {
                0 => {}
                n => said.push(trf("devsync.marked", &[("n", &n.to_string())])),
            }
        }
        // an older server has no such route: nothing to say about it
        Ok((404, _)) => {}
        Ok((st, v)) => return fail(c.base(), st, &v, false),
        Err(e) => return e,
    }
    match c.call("GET", d::THREADS_PATH, None) {
        Ok((200, v)) => {
            answered = true;
            let unread = d::unread_threads(&v);
            for t in &unread {
                match c.call("PUT", &d::read_path(t), Some(d::read_body(at))) {
                    Ok((200, _)) => {}
                    Ok((st, v)) => return fail(c.base(), st, &v, false),
                    Err(e) => return e,
                }
            }
            if !unread.is_empty() {
                said.push(trf(
                    "devsync.marked_dms",
                    &[("n", &unread.len().to_string())],
                ));
            }
        }
        Ok((404, _)) => {}
        Ok((st, v)) => return fail(c.base(), st, &v, false),
        Err(e) => return e,
    }
    match (said.is_empty(), answered) {
        (false, _) => said.join(" · "),
        (true, true) => tr("devsync.none").into(),
        (true, false) => String::new(),
    }
}

/// a logged-in start: what came in while the app was closed is asked for once. an older server, a busy one
/// or no network says nothing; a login to make again says so once.
pub(crate) fn away(app: &App) {
    let Some(c) = talk::client(app) else { return };
    let said = app.special.sync.said.clone();
    talk::spawn(app, c, move |c| {
        match c.quiet("GET", d::NOTIFS_PATH, None, false) {
            Ok(v) => Msg::Away(d::Away::of(&v)),
            Err(w) => Msg::Say(once(&said, w)),
        }
    });
}

/// the counts came: said once in the status line, and the feed tab, when open behind, lights up.
pub(crate) fn away_landed(app: &mut App, a: d::Away) {
    if !a.any() {
        return;
    }
    app.special.sync.away = Some(a);
    app.status = Some(trf(
        "devsync.away",
        &[
            ("replies", &a.replies_text()),
            ("mentions", &a.mentions_text()),
        ],
    ));
    if let Some(i) = crate::special::find(app, TabKind::Feed) {
        if app.focus != i {
            app.channels[i].ping();
        }
    }
}

/// what came in while away is in front of the person once the feed tab is: each kind it counted is read,
/// on the account, so the site's badge and the other apps clear too.
fn away_seen(app: &mut App) {
    if app.special.sync.away.is_none()
        || app
            .channels
            .get(app.focus)
            .is_none_or(|c| c.kind != TabKind::Feed)
    {
        return;
    }
    let Some(a) = app.special.sync.away.take() else {
        return;
    };
    let Some(c) = talk::client(app) else { return };
    let said = app.special.sync.said.clone();
    talk::spawn(app, c, move |c| {
        for kind in a.kinds() {
            let r = c.quiet(
                "POST",
                d::NOTIFS_READ_PATH,
                Some(d::notifs_read_body(kind)),
                false,
            );
            if let Err(w) = r {
                return Msg::Say(once(&said, w));
            }
        }
        Msg::Say(String::new())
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
