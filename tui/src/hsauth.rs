//! "log in with heatsync" — the terminal's one login.
//!
//! this login holds no twitch or kick token: those logins are kept apart, in `token` (tokens.rs, grant.rs),
//! and a chat line goes straight to its platform with them. it asks heatsync.org for a pairing code, the
//! person approves it on the site, and the terminal keeps ONE heatsync token (scoped to this client,
//! revocable, expiring) in ~/.config/heatsync/session at 0600. what needs an account (youtube sends, mod
//! actions, the account's lists) goes through heatsync.org with it. nothing here ever prints or logs the token.

use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use heatsync_core::kickwhy::{self, Why};
use heatsync_core::Platform;
use serde_json::{json, Map, Value};

use heatsync_core::i18n::{tr, trf};

use crate::config;

pub const DEFAULT_BASE: &str = "https://heatsync.org";
/// rotate the token once it has less than this long left.
const ROTATE_WITHIN_SECS: i64 = 7 * 24 * 3600;

// ---- base url -------------------------------------------------------------

/// the server to talk to: `HEATSYNC_URL` (for a local test server) or heatsync.org.
/// the token rides on every request, so plain http is only allowed to loopback.
pub fn base_url() -> Result<String, String> {
    match local_server() {
        Some(v) => clean_base(&v),
        None => Ok(DEFAULT_BASE.to_string()),
    }
}

#[cfg(not(test))]
fn local_server() -> Option<String> {
    std::env::var("HEATSYNC_URL")
        .ok()
        .filter(|v| !v.trim().is_empty())
}

/// a test never reads it: with `HEATSYNC_URL` set in the shell the tests run from (a local server is how
/// the program is worked on), the tests that name heatsync.org went red.
#[cfg(test)]
fn local_server() -> Option<String> {
    None
}

pub fn clean_base(raw: &str) -> Result<String, String> {
    let s = raw.trim().trim_end_matches('/');
    let rest = if let Some(r) = s.strip_prefix("https://") {
        r
    } else if let Some(r) = s.strip_prefix("http://") {
        let authority = r.split('/').next().unwrap_or("");
        // the host ends at the port's colon, but an ipv6 host is bracketed and holds colons of its own
        let host = match authority.strip_prefix('[') {
            Some(v6) => v6.split_once(']').map_or("", |(h, _)| h),
            None => authority.split(':').next().unwrap_or(""),
        };
        if !matches!(host, "localhost" | "127.0.0.1" | "::1") {
            return Err(trf("hsauth.err_http_plain", &[("s", s)]));
        }
        r
    } else {
        return Err(trf("hsauth.err_not_web", &[("s", s)]));
    };
    let authority = rest.split('/').next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') || s.contains(char::is_whitespace) {
        return Err(trf("hsauth.err_bad_addr", &[("s", s)]));
    }
    Ok(s.to_string())
}

// ---- the session file -----------------------------------------------------

/// what a login leaves on disk. Debug is hand-written so a stray `{:?}` can never
/// print the token; there is no Display at all.
#[derive(Clone, PartialEq)]
pub struct Session {
    token: String,
    pub base: String,
    pub expires_at: String,
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session")
            .field("token", &"[REDACTED]")
            .field("base", &self.base)
            .field("expires_at", &self.expires_at)
            .finish()
    }
}

impl Session {
    pub fn new(token: String, base: String, expires_at: String) -> Session {
        Session {
            token,
            base,
            expires_at,
        }
    }

    /// a session from what the server said. the file is one `key=value` per line, so a token or an end that
    /// holds a line break (or any control character, or a space) could write a line of its own, `base=`
    /// included, and aim the next start at another server: such an answer is no login at all.
    fn from_reply(token: &str, base: &str, expires_at: &str) -> Option<Session> {
        let ok = crate::tokens::clean(token)
            && (expires_at.is_empty() || crate::tokens::clean(expires_at));
        ok.then(|| Session::new(token.to_string(), base.to_string(), expires_at.to_string()))
    }
}

/// the `expires_at` of a reply ("" when it names none).
fn expires_of(v: &Value) -> &str {
    v.get("expires_at").and_then(Value::as_str).unwrap_or("")
}

pub(crate) fn session_path() -> Option<PathBuf> {
    Some(config::dir()?.join("session"))
}

fn serialize(s: &Session) -> String {
    format!(
        "token={}\nbase={}\nexpires_at={}\n",
        s.token, s.base, s.expires_at
    )
}

fn parse_session(text: &str) -> Option<Session> {
    let (mut token, mut base, mut exp) = (None, None, None);
    for line in text.lines() {
        match line.split_once('=') {
            Some(("token", v)) => token = Some(v.trim().to_string()),
            Some(("base", v)) => base = Some(v.trim().to_string()),
            Some(("expires_at", v)) => exp = Some(v.trim().to_string()),
            _ => {}
        }
    }
    let token = token.filter(|t| !t.is_empty())?;
    Some(Session {
        token,
        base: clean_base(&base?).ok()?,
        expires_at: exp.unwrap_or_default(),
    })
}

/// write the session so it is NEVER readable by anyone else, not even for an
/// instant: a fresh 0600 file, then an atomic rename over the old one.
pub fn save_session(s: &Session) -> std::io::Result<()> {
    let path = session_path().ok_or_else(|| std::io::Error::other("no config dir"))?;
    save_session_at(&path, s)
}

fn save_session_at(path: &std::path::Path, s: &Session) -> std::io::Result<()> {
    if let Some(d) = path.parent() {
        fs::create_dir_all(d)?;
    }
    let tmp = path.with_extension("tmp");
    let _ = fs::remove_file(&tmp);
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(&tmp)?;
    f.write_all(serialize(s).as_bytes())?;
    f.sync_all()?;
    fs::rename(&tmp, path)
}

/// the saved login, if any. a file anyone else can read is refused: that token
/// is as good as the person, so a loose file is treated as compromised.
pub fn load_session() -> Option<Session> {
    let path = session_path()?;
    load_session_at(&path)
}

fn load_session_at(path: &std::path::Path) -> Option<Session> {
    if loose(path) {
        let p = path.display().to_string();
        eprintln!("{}", trf("hsauth.warn_perms", &[("path", &p)]));
        return None;
    }
    parse_session(&fs::read_to_string(path).ok()?)
}

/// is the file readable by anyone else (or not there to look at)?
fn loose(path: &std::path::Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(path).is_ok_and(|m| m.permissions().mode() & 0o077 != 0)
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        false
    }
}

/// the session file as it is now, for the running app's look at a login made in another terminal: the same
/// reading as [`load_session`], and silent (the screen is the app's). `Err` = there is a file this cannot use.
pub(crate) fn peek_session(path: &std::path::Path) -> Result<Option<Session>, ()> {
    match fs::read_to_string(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err(()),
        Ok(_) if loose(path) => Err(()),
        Ok(text) => parse_session(&text).map(Some).ok_or(()),
    }
}

pub fn delete_session() -> bool {
    session_path().is_some_and(|p| fs::remove_file(p).is_ok())
}

/// forget the saved login only if it is still the one `token` names. a terminal whose request was turned
/// down must not delete the login another terminal has renewed and saved since: that one is alive.
pub fn delete_session_if(token: &str) -> bool {
    session_path().is_some_and(|p| delete_session_at_if(&p, token))
}

fn delete_session_at_if(path: &std::path::Path, token: &str) -> bool {
    let Ok(text) = fs::read_to_string(path) else {
        return false;
    };
    parse_session(&text).is_some_and(|s| s.token == token) && fs::remove_file(path).is_ok()
}

// ---- http -----------------------------------------------------------------

/// one request/response, so the whole client can be tested against a fake.
pub trait Transport: Send + Sync {
    /// `Ok((status, json body))` for any answer the server gave (even 4xx/5xx);
    /// `Err(words)` only when no answer arrived.
    fn call(
        &self,
        method: &str,
        url: &str,
        bearer: Option<&str>,
        body: Option<&Value>,
    ) -> Result<(u16, Value), String>;

    /// [`Transport::call`] with extra headers (the owner key of a post made with no account). a
    /// transport that cannot send them says so, never sends the call without: a key left off would
    /// read as someone else's post.
    fn call_with_headers(
        &self,
        method: &str,
        url: &str,
        bearer: Option<&str>,
        body: Option<&Value>,
        headers: &[(&str, &str)],
    ) -> Result<(u16, Value), String> {
        if headers.is_empty() {
            return self.call(method, url, bearer, body);
        }
        Err(tr("hsauth.err_offline").into())
    }
}

pub struct UreqTransport;

impl Transport for UreqTransport {
    fn call(
        &self,
        method: &str,
        url: &str,
        bearer: Option<&str>,
        body: Option<&Value>,
    ) -> Result<(u16, Value), String> {
        Timed(Duration::from_secs(15)).call(method, url, bearer, body)
    }

    fn call_with_headers(
        &self,
        method: &str,
        url: &str,
        bearer: Option<&str>,
        body: Option<&Value>,
        headers: &[(&str, &str)],
    ) -> Result<(u16, Value), String> {
        Timed(Duration::from_secs(15)).call_with_headers(method, url, bearer, body, headers)
    }
}

/// the same calls with a wait of its own, for the ones that must never hold a send up.
pub struct Timed(pub Duration);

impl Transport for Timed {
    fn call(
        &self,
        method: &str,
        url: &str,
        bearer: Option<&str>,
        body: Option<&Value>,
    ) -> Result<(u16, Value), String> {
        self.call_with_headers(method, url, bearer, body, &[])
    }

    fn call_with_headers(
        &self,
        method: &str,
        url: &str,
        bearer: Option<&str>,
        body: Option<&Value>,
        headers: &[(&str, &str)],
    ) -> Result<(u16, Value), String> {
        // no redirects: an api answer that bounces elsewhere is wrong, and the
        // token must never follow it to another host.
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(self.0))
            .max_redirects(0)
            .max_redirects_will_error(false)
            .http_status_as_error(false)
            .user_agent(crate::http::USER_AGENT)
            .build()
            .into();
        let mut req = ureq::http::Request::builder()
            .method(method)
            .uri(url)
            .header("Accept", "application/json");
        if let Some(t) = bearer {
            req = req.header("Authorization", &format!("Bearer {t}"));
        }
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let res = match body {
            Some(b) => req
                .header("Content-Type", "application/json")
                .body(b.to_string())
                .map(|r| agent.run(r)),
            None => req.body(()).map(|r| agent.run(r)),
        };
        match res {
            Ok(Ok(mut r)) => {
                let s = r.status().as_u16();
                Ok((s, r.body_mut().read_json().unwrap_or(Value::Null)))
            }
            Ok(Err(_)) | Err(_) => Err(tr("hsauth.err_offline").into()),
        }
    }
}

// ---- the pairing flow -----------------------------------------------------

#[derive(Debug, PartialEq)]
pub struct Pair {
    pub device_code: String,
    pub user_code: String,
    pub url: String,
    pub interval: u64,
    pub expires_in: u64,
}

/// `grant` = a platform login with no heatsync account (`login twitch|kick`): the approval hands this
/// terminal that platform's own token instead of a heatsync one.
///
/// `follows` (twitch only) is the person pressing `import follows`: the pairing page then says so, and twitch is
/// asked for the one permission more that reads who they follow. `login twitch` never sets it.
pub fn pair_start(
    t: &dyn Transport,
    base: &str,
    grant: Option<Platform>,
    follows: bool,
) -> Result<Pair, String> {
    start_pair(t, base, &pair_body(&label(), grant, follows))
}

/// [`pair_start`] for a twitch login that also asks for the mod tools named: each is one permission.
pub fn pair_start_tools(
    t: &dyn Transport,
    base: &str,
    follows: bool,
    tools: &[&str],
) -> Result<Pair, String> {
    let mut body = pair_body(&label(), Some(Platform::Twitch), follows);
    if !tools.is_empty() {
        body["tools"] = json!(tools);
    }
    start_pair(t, base, &body)
}

fn start_pair(t: &dyn Transport, base: &str, body: &Value) -> Result<Pair, String> {
    let (st, v) = t.call(
        "POST",
        &format!("{base}/api/cli/pair/start"),
        None,
        Some(body),
    )?;
    if st != 200 {
        return Err(explain(st, &v, base));
    }
    let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
    Ok(Pair {
        device_code: s("device_code").ok_or(tr("hsauth.err_odd_answer"))?,
        user_code: s("user_code").ok_or(tr("hsauth.err_odd_answer"))?,
        // built from OUR base, never taken from the reply: the page you are told to
        // type a code into is the server you are talking to.
        url: format!("{base}/cli"),
        interval: v
            .get("interval")
            .and_then(Value::as_u64)
            .unwrap_or(3)
            .clamp(1, 30),
        expires_in: v.get("expires_in").and_then(Value::as_u64).unwrap_or(600),
    })
}

fn pair_body(label: &str, grant: Option<Platform>, follows: bool) -> Value {
    match grant {
        Some(p) if follows && p == Platform::Twitch => {
            json!({ "label": label, "grant": p.id(), "follows": true })
        }
        Some(p) => json!({ "label": label, "grant": p.id() }),
        None => json!({ "label": label }),
    }
}

/// what shows on the approve page so you can tell it is YOUR terminal.
fn label() -> String {
    let host = std::env::var("HOSTNAME")
        .ok()
        .or_else(|| fs::read_to_string("/etc/hostname").ok())
        .unwrap_or_default();
    let host: String = host
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '.')
        .take(40)
        .collect();
    if host.is_empty() {
        "heatsync-tui".into()
    } else {
        format!("heatsync-tui on {host}")
    }
}

#[derive(Debug, PartialEq)]
pub enum Poll {
    Pending,
    SlowDown,
    Approved(Session),
    Failed(String),
}

pub fn poll_once(t: &dyn Transport, base: &str, device_code: &str) -> Poll {
    let r = t.call(
        "POST",
        &format!("{base}/api/cli/pair/poll"),
        None,
        Some(&json!({ "device_code": device_code })),
    );
    let (st, v) = match r {
        Ok(x) => x,
        Err(e) => return Poll::Failed(e),
    };
    match (st, v.get("status").and_then(Value::as_str)) {
        (200, Some("pending")) => Poll::Pending,
        (200, Some("approved")) => match v.get("token").and_then(Value::as_str) {
            Some(tok) => match Session::from_reply(tok, base, expires_of(&v)) {
                Some(s) => Poll::Approved(s),
                None => Poll::Failed(tr("hsauth.err_odd_answer_login").into()),
            },
            None => Poll::Failed(tr("hsauth.err_odd_answer_login").into()),
        },
        (429, _) => Poll::SlowDown,
        (410, _) => Poll::Failed(tr("hsauth.err_code_expired").into()),
        _ => Poll::Failed(explain(st, &v, base)),
    }
}

// ---- the signed-in client -------------------------------------------------

/// what `/api/cli/settings` says that the terminal reads: the flags it has an equal of, the pinned emotes, and the
/// channels whose event lines are hidden.
pub type AcctSettings = (
    Vec<(&'static str, crate::acctset::Pick)>,
    Vec<heatsync_core::favorites::Fav>,
    Option<String>,
    Option<Vec<String>>,
    Option<String>,
    Option<heatsync_core::followevents::Channels>,
);

/// the account's list of people whose name paint is hidden (`hiddenPaintUsers`, the site's and the
/// extension's one list); `None` when the answer does not carry it (an older server).
fn hidden_paints_of(v: &Value) -> Option<Vec<String>> {
    let list = v.get("settings")?.get(PAINT_KEY)?.as_array()?;
    Some(crate::config::paint_ids(
        list.iter().filter_map(Value::as_str),
    ))
}

/// the account's key for the hidden paints, and the most its stored list may weigh (the shared catalog's
/// `maxLen` for it).
const PAINT_KEY: &str = "hiddenPaintUsers";
const PAINT_LIST_MAX: usize = 3000;

/// cheap to clone; every send/mod call runs on its own thread with a clone.
#[derive(Clone)]
pub struct Client {
    base: String,
    token: String,
    t: Arc<dyn Transport>,
    /// no heatsync account: the calls are answered on this machine (devtools.rs).
    pub(crate) device: bool,
}

/// the answer to a mod/send call, ready to show: `ok` colors nothing, it just
/// decides whether the line is a confirmation or a problem.
#[derive(Debug, PartialEq)]
pub struct Outcome {
    pub ok: bool,
    pub text: String,
}

/// why a call on your own emotes did not go through. the status is what the server answered
/// (0 = nothing did), and what the user is told for it is `heatsync_core::notice::says`'s to
/// decide, one answer for every app. `words` is the plain sentence this client used to give,
/// for the calls the contract has no line for (the list, undo); `own` marks the sentences that
/// are this terminal's alone and say more than the contract can (it lacks the account
/// permission, the server has no such route): those are said as they are.
#[derive(Debug, Clone, PartialEq)]
pub struct Refused {
    pub status: u16,
    pub words: String,
    pub own: bool,
    /// the saved login is dead: it is dropped, and the next try says to log in.
    pub dead_login: bool,
}

impl Refused {
    /// no answer came at all.
    pub fn none(words: String) -> Refused {
        Refused {
            status: 0,
            words,
            own: false,
            dead_login: false,
        }
    }

    /// a sentence of this terminal's own, said as it is.
    pub fn own(words: String) -> Refused {
        Refused {
            status: 0,
            words,
            own: true,
            dead_login: false,
        }
    }

    /// a non-2xx answer.
    pub fn of(status: u16, v: &Value, base: &str) -> Refused {
        if scope_note(v, "account").is_some() {
            return Refused {
                status,
                ..Refused::own(tr("inventory.no_scope").into())
            };
        }
        let err = v.get("error").and_then(Value::as_str).unwrap_or("");
        // the router's own 404 (no such route) is `{"error":"not found","path":…}`:
        // this server does not have the routes yet. a handler's 404 about a slot
        // has its own words and no `path`.
        if status == 404 && (err.is_empty() || v.get("path").is_some()) {
            return Refused {
                status,
                ..Refused::own(tr("inventory.not_deployed").into())
            };
        }
        let words = explain(status, v, base);
        Refused {
            status,
            dead_login: is_logged_out(&words),
            words,
            own: false,
        }
    }
}

/// a mod action. a ban or a timeout may carry the reason typed after the name (twitch keeps it with the
/// action and the mod log shows it); none is sent when none was typed.
#[derive(Debug, PartialEq, Clone)]
pub enum ModAction {
    Ban(Option<String>),
    Unban,
    Timeout(u32, Option<String>),
    Delete,
}

impl Client {
    pub fn new(s: &Session, t: Arc<dyn Transport>) -> Client {
        Client {
            base: s.base.clone(),
            token: s.token.clone(),
            t,
            device: false,
        }
    }

    /// this client was made from `s` (the same login, the same server).
    pub(crate) fn holds(&self, s: &Session) -> bool {
        self.token == s.token && self.base == s.base
    }

    /// the token for the relay socket, which only ever talks to heatsync.org —
    /// a login made against another server (HEATSYNC_URL) must not be sent there.
    pub fn socket_token(&self) -> Option<String> {
        (self.base == DEFAULT_BASE).then(|| self.token.clone())
    }

    pub fn base(&self) -> &str {
        &self.base
    }

    /// this login is over: its file goes, unless another terminal has saved a newer one since.
    pub fn forget(&self) -> bool {
        delete_session_if(&self.token)
    }

    pub(crate) fn call(
        &self,
        method: &str,
        path: &str,
        body: Option<Value>,
    ) -> Result<(u16, Value), String> {
        self.t.call(
            method,
            &format!("{}{path}", self.base),
            Some(&self.token),
            body.as_ref(),
        )
    }

    /// who am i. Ok(json) on success, Err(plain words) otherwise.
    pub fn me(&self) -> Result<Value, String> {
        let (st, v) = self.call("GET", "/api/cli/me", None)?;
        if st == 200 {
            Ok(v)
        } else {
            Err(explain(st, &v, &self.base))
        }
    }

    /// the streams live among the channels you follow (`/api/cli/live/following`).
    /// None for anything but a clean answer — a dead login (401), a down server
    /// — so the picker just has no following section, never an error.
    pub fn following(&self) -> Option<Vec<Value>> {
        match self.call("GET", "/api/cli/live/following", None) {
            Ok((200, v)) => v.get("streams")?.as_array().cloned(),
            _ => None,
        }
    }

    pub fn rotate(&self) -> Result<Session, String> {
        let (st, v) = self.call("POST", "/api/cli/rotate", Some(json!({})))?;
        match (st, v.get("token").and_then(Value::as_str)) {
            (200, Some(tok)) => Session::from_reply(tok, &self.base, expires_of(&v))
                .ok_or_else(|| tr("hsauth.err_odd_answer_login").to_string()),
            _ => Err(explain(st, &v, &self.base)),
        }
    }

    /// tell the server to kill this token. best effort: the file goes either way.
    pub fn revoke(&self) -> bool {
        matches!(self.call("DELETE", "/api/cli/token", None), Ok((200, _)))
    }

    pub fn mod_action(
        &self,
        platform: Platform,
        channel: &str,
        target: &str,
        action: &ModAction,
    ) -> Outcome {
        if platform == Platform::Youtube {
            return Outcome {
                ok: false,
                text: tr("input.status_mod_twitch_only").into(),
            };
        }
        let mut body = mod_body(channel, target, action);
        body["platform"] = json!(platform.id());
        match self.call("POST", "/api/cli/mod", Some(body)) {
            Ok((200, _)) => Outcome {
                ok: true,
                text: mod_done(action, target, platform, channel),
            },
            Ok((st, v)) => Outcome {
                ok: false,
                text: scope_note(&v, "mod")
                    .or_else(|| kick_mod_words(platform, st, &v))
                    .unwrap_or_else(|| explain(st, &v, &self.base)),
            },
            Err(e) => Outcome { ok: false, text: e },
        }
    }

    /// a youtube mod action (`/api/cli/mod`, platform youtube): the chat by its video or channel `room`, the
    /// person by their youtube channel id `author`, a delete found by its author, the moment it was said and
    /// its words. `who` is the name the answer says.
    pub fn yt_mod(
        &self,
        room: &str,
        author: &str,
        action: &ModAction,
        line: (u64, &str),
        who: &str,
    ) -> Outcome {
        let body = yt_mod_body(room, author, action, line.0, line.1);
        match self.call("POST", "/api/cli/mod", Some(body)) {
            Ok((200, _)) => Outcome {
                ok: true,
                text: mod_done(action, who, Platform::Youtube, room),
            },
            Ok((st, v)) => Outcome {
                ok: false,
                text: scope_note(&v, "mod").unwrap_or_else(|| yt_mod_words(st, &v, &self.base)),
            },
            Err(e) => Outcome { ok: false, text: e },
        }
    }

    /// the account's mutes (`/api/cli/mutes`), as the lists keep a person.
    pub fn mutes(&self) -> Result<Vec<(String, Option<i64>)>, String> {
        match self.call("GET", "/api/cli/mutes", None)? {
            (200, v) => Ok(heatsync_core::people::mutes_of(&v)),
            (st, v) => Err(explain(st, &v, &self.base)),
        }
    }

    /// the account's blocked people. an older server, or a login that may not read them, has none: that
    /// is an empty list, never an error.
    pub fn blocks(&self) -> Result<Vec<String>, String> {
        match self.call("GET", "/api/cli/blocks", None)? {
            (200, v) => Ok(heatsync_core::people::blocks_of(&v)),
            (403 | 404, v) if !consent_old(&v) => Ok(Vec::new()),
            (st, v) => Err(explain(st, &v, &self.base)),
        }
    }

    /// file a mute on the account (`until` in ms, None = for good). Err(retry, words): `retry` = worth
    /// another go (nothing answered, busy, a server hiccup).
    pub fn set_mute(&self, key: &str, until: Option<i64>) -> Result<(), (bool, String)> {
        let (user, platform) = heatsync_core::people::parts(key);
        let body = json!({
            "username": user,
            "platform": platform,
            "expires_at": until.map(heatsync_core::iso::format),
            "reason": null,
        });
        self.mute_answer(self.call("POST", "/api/cli/mutes", Some(body)), false)
    }

    /// lift a mute on the account. one it never had is one lifted.
    pub fn del_mute(&self, key: &str) -> Result<(), (bool, String)> {
        let (user, platform) = heatsync_core::people::parts(key);
        let path = match platform {
            Some(p) => format!(
                "/api/cli/mutes/{}?platform={p}",
                crate::http::urlencode(user)
            ),
            None => format!("/api/cli/mutes/{}", crate::http::urlencode(user)),
        };
        self.mute_answer(self.call("DELETE", &path, None), true)
    }

    /// file a block on the account (`on`), or lift it. the route takes an id, so the name is looked up on its
    /// own platform first (a bare name as a twitch login). a youtube name, or a person heatsync cannot find,
    /// stays blocked on this machine: said, never tried again. Err(retry, words) as for a mute.
    pub fn set_block(&self, key: &str, on: bool) -> Result<(), (bool, String)> {
        let unknown = || Err((false, tr("people.block_unknown").to_string()));
        let (user, platform) = heatsync_core::people::parts(key);
        let on_platform = match platform {
            None | Some("twitch") => "twitch",
            Some("kick") => "kick",
            _ => return unknown(),
        };
        if !heatsync_core::people::syncable(key) {
            return unknown();
        }
        let path = format!(
            "/api/cli/users/lookup?login={}&platform={on_platform}",
            crate::http::urlencode(user)
        );
        let id = match self.call("GET", &path, None) {
            Ok((200, v)) => heatsync_core::social::follow_id(&v),
            Ok((404, _)) => None,
            // a refusal: the same words and the same retry as a mute's
            Ok((st, v)) => {
                return Err((
                    matches!(st, 408 | 425 | 429 | 500..),
                    explain(st, &v, &self.base),
                ))
            }
            Err(e) => return Err((true, e)),
        };
        let Some(id) = id.filter(|i| heatsync_core::localfollows::plain_id(i)) else {
            return unknown();
        };
        let method = if on { "POST" } else { "DELETE" };
        match self.call(method, &format!("/api/cli/blocks/{id}"), None) {
            // the account had them blocked already: it holds what this machine does
            Ok((400, v))
                if on && v.get("error").and_then(Value::as_str) == Some("already blocked") =>
            {
                Ok(())
            }
            Ok((404, _)) => unknown(),
            r => self.mute_answer(r, false),
        }
    }

    fn mute_answer(
        &self,
        r: Result<(u16, Value), String>,
        gone_is_done: bool,
    ) -> Result<(), (bool, String)> {
        match r {
            Ok((st, _)) if (200..300).contains(&st) || (st == 404 && gone_is_done) => Ok(()),
            Ok((st, v)) => Err((
                matches!(st, 408 | 425 | 429 | 500..),
                explain(st, &v, &self.base),
            )),
            Err(e) => Err((true, e)),
        }
    }

    /// your word alerts (`GET /api/cli/mention-rules`, account scope).
    pub fn alert_list(&self) -> Result<heatsync_core::social::Alerts, String> {
        match self.call("GET", "/api/cli/mention-rules", None)? {
            (200, v) => Ok(heatsync_core::social::alerts(&v)),
            (st, v) => Err(explain(st, &v, &self.base)),
        }
    }

    /// pin a line for the whole room (`POST /api/cli/pin`, account scope): the server finds the line by
    /// the platform's id and judges who may pin.
    pub fn set_pin(&self, platform: Platform, channel: &str, id: &str) -> Result<(), String> {
        let body = json!({ "platform": platform.id(), "channel": channel, "message_id": id });
        match self.call("POST", "/api/cli/pin", Some(body))? {
            (st, _) if (200..300).contains(&st) => Ok(()),
            (st, v) => Err(pin_refusal(st, &v, &self.base)),
        }
    }

    /// take the room's pin down (`DELETE /api/cli/pin`, the room in the query).
    pub fn clear_pin(&self, platform: Platform, channel: &str) -> Result<(), String> {
        let path = format!(
            "/api/cli/pin?platform={}&channel={}",
            platform.id(),
            crate::http::urlencode(channel)
        );
        match self.call("DELETE", &path, None)? {
            (st, _) if (200..300).contains(&st) => Ok(()),
            (st, v) => Err(pin_refusal(st, &v, &self.base)),
        }
    }

    /// the note the account keeps on a heatsync user (`/api/cli/user-notes/:id`, account scope); none = "".
    pub fn user_note(&self, id: &str) -> Result<String, String> {
        let path = format!("/api/cli/user-notes/{}", crate::http::urlencode(id));
        match self.call("GET", &path, None)? {
            (200, v) => Ok(v
                .get("note")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string()),
            (st, v) => Err(explain(st, &v, &self.base)),
        }
    }

    /// keep a note on a heatsync user on the account; an empty text takes it away there.
    pub fn put_user_note(&self, id: &str, text: &str) -> Result<(), String> {
        let path = format!("/api/cli/user-notes/{}", crate::http::urlencode(id));
        match self.call("PUT", &path, Some(json!({ "note": text })))? {
            (st, _) if (200..300).contains(&st) => Ok(()),
            (st, v) => Err(explain(st, &v, &self.base)),
        }
    }

    /// the account's no-pings list (`/api/cli/ping-ignores`). a server that does not have it yet has none:
    /// that is an empty list, never an error.
    pub fn nopings(&self) -> Result<Vec<String>, String> {
        match self.call("GET", "/api/cli/ping-ignores", None)? {
            (200, v) => Ok(heatsync_core::people::nopings_of(&v)),
            (403 | 404, v) if !consent_old(&v) => Ok(Vec::new()),
            (st, v) => Err(explain(st, &v, &self.base)),
        }
    }

    /// file "no pings from" a `platform:login` on the account. Err(retry, words) like `set_mute`.
    pub fn set_noping(&self, key: &str) -> Result<(), (bool, String)> {
        let (user, platform) = heatsync_core::people::parts(key);
        let body = json!({ "username": user, "platform": platform });
        self.mute_answer(
            self.call("POST", "/api/cli/ping-ignores", Some(body)),
            false,
        )
    }

    /// lift it again. one the account never had is one lifted.
    pub fn del_noping(&self, key: &str) -> Result<(), (bool, String)> {
        let (user, platform) = heatsync_core::people::parts(key);
        let path = match platform {
            Some(p) => format!(
                "/api/cli/ping-ignores/{}?platform={p}",
                crate::http::urlencode(user)
            ),
            None => format!("/api/cli/ping-ignores/{}", crate::http::urlencode(user)),
        };
        self.mute_answer(self.call("DELETE", &path, None), true)
    }

    /// the account's synced settings the terminal has an equal of, the emotes it pinned and its filter
    /// rules (`chatFilterRules`, as the text the account holds; none if it holds none or one too big to
    /// be a rule list) (`/api/cli/settings`). a server that does not have the route yet, or a login that may not
    /// read it, has none: that is nothing to apply, never an error.
    pub fn settings(&self) -> Result<AcctSettings, String> {
        match self.call("GET", "/api/cli/settings", None)? {
            (200, v) => Ok((
                crate::acctset::read(&v),
                heatsync_core::favorites::from_account(&v),
                v.get("settings")
                    .and_then(|s| s.get("chatFilterRules"))
                    .and_then(Value::as_str)
                    .filter(|t| t.len() <= heatsync_core::rules::MAX_JSON)
                    .map(str::to_string),
                hidden_paints_of(&v),
                v.get("settings")
                    .and_then(|s| s.get(crate::acctset::REASONS))
                    .and_then(Value::as_str)
                    .filter(|t| t.len() <= crate::acctset::REASONS_MAX)
                    .map(str::to_string),
                v.get("settings")
                    .and_then(|s| s.get(heatsync_core::followevents::CHANNELS_KEY))
                    .and_then(heatsync_core::followevents::parse_channels),
            )),
            (403 | 404, v) if !consent_old(&v) => {
                Ok((Vec::new(), Vec::new(), None, None, None, None))
            }
            (st, v) => Err(explain(st, &v, &self.base)),
        }
    }

    /// keep the filter rules on the account (`PUT /api/cli/settings`, `chatFilterRules`): the whole list as
    /// text, which is what every app holds it as. Err = the words for what went wrong.
    pub fn put_rules(&self, text: &str) -> Result<(), String> {
        self.put_settings(&json!({"patches": {"chatFilterRules": text}}))
    }

    /// change settings on the account (`PUT /api/cli/settings`, `{ patches: { <key>: <value> } }`): the
    /// account checks every key and value and takes the batch whole or not at all. Err = the words for what
    /// went wrong.
    pub fn put_settings(&self, body: &Value) -> Result<(), String> {
        match self.call("PUT", "/api/cli/settings", Some(body.clone()))? {
            (st, _) if (200..300).contains(&st) => Ok(()),
            (st, v) => Err(explain(st, &v, &self.base)),
        }
    }

    /// hide (`true`) or show one person's name paint on the account: its list is read now, only this id is
    /// added or taken out, and the whole list is written back, so a change made in another app since is kept.
    /// Err = the words for what went wrong (a list past the account's size says it is full).
    pub fn paint_hidden(&self, id: &str, hide: bool) -> Result<(), String> {
        let (st, v) = self.call("GET", "/api/cli/settings", None)?;
        if st != 200 {
            return Err(explain(st, &v, &self.base));
        }
        let mut list = hidden_paints_of(&v).unwrap_or_default();
        let had = list.iter().any(|x| x == id);
        if had == hide {
            return Ok(());
        }
        if hide {
            list.push(id.to_string());
        } else {
            list.retain(|x| x != id);
        }
        if json!(list).to_string().len() > PAINT_LIST_MAX {
            return Err(tr("paintoff.full").into());
        }
        let body = json!({"patches": {PAINT_KEY: list}});
        match self.call("PUT", "/api/cli/settings", Some(body))? {
            (st, _) if (200..300).contains(&st) => Ok(()),
            (st, v) => Err(explain(st, &v, &self.base)),
        }
    }

    /// file a change to the pins on the account: its list is read now and taken into `mine` (what was unpinned
    /// elsewhere goes, what was pinned elsewhere comes, so a pin made in another app since the last look is never
    /// lost), the change is made on it (`op`: an emote and whether it is pinned; none for a use), and the copy the
    /// account carries (its 32 most recently used, at most 9000 bytes) is written back when it is not what the
    /// account holds (`PUT /api/cli/settings`). Err = the words for what went wrong.
    pub fn settle_favorites(
        &self,
        mine: heatsync_core::favorites::Favorites,
        op: Option<(&heatsync_core::emote::Emote, bool)>,
        now: u64,
    ) -> Result<heatsync_core::favorites::Settled, String> {
        let words = |st: u16, v: &Value| Refused::of(st, v, &self.base).words;
        let (st, v) = self.call("GET", "/api/cli/settings", None)?;
        if st != 200 {
            return Err(words(st, &v));
        }
        let settled = heatsync_core::favorites::settle(mine, &v, op, now);
        if let Some(rows) = &settled.write {
            let body = json!({"patches": {"emoteFavorites": rows}});
            let (st, v) = self.call("PUT", "/api/cli/settings", Some(body))?;
            if !(200..300).contains(&st) {
                return Err(words(st, &v));
            }
        }
        Ok(settled)
    }

    /// stop a followed channel's went-live / game / offline lines on the account (`/api/cli/follow-events/hide`);
    /// the server applies the one edit rule, so nothing here knows the list. Err = (status, words): status
    /// 404 is a server that does not have the route yet, 0 is no answer at all.
    pub fn hide_follow_events(
        &self,
        platform: Platform,
        channel: &str,
    ) -> Result<(), (u16, String)> {
        let body = json!({ "platform": platform.id(), "channel": channel });
        match self.call("POST", "/api/cli/follow-events/hide", Some(body)) {
            Ok((st, _)) if (200..300).contains(&st) => Ok(()),
            Ok((st, v)) => Err((st, explain(st, &v, &self.base))),
            Err(e) => Err((0, e)),
        }
    }

    /// the account's blocked-emote keys (`/api/cli/emote-blocks`).
    pub fn emote_blocks(&self) -> Result<Vec<String>, String> {
        match self.call("GET", "/api/cli/emote-blocks", None)? {
            (200, v) => Ok(v
                .get("blocked_emotes")
                .and_then(Value::as_array)
                .map(|rows| {
                    rows.iter()
                        .filter_map(|r| r.get("hash").unwrap_or(r).as_str())
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default()),
            (st, v) => {
                Err(scope_note(&v, "account").unwrap_or_else(|| explain(st, &v, &self.base)))
            }
        }
    }

    /// file (or lift) one emote block on the account. Err says what the server answered (status 0
    /// = nothing did); what that means for the user is `heatsync_core::notice::says`'s to decide:
    /// an unblock of one it never had is an unblock that worked.
    pub fn set_emote_block(&self, key: &str, block: bool) -> Result<(), Refused> {
        let r = if block {
            self.call(
                "POST",
                "/api/cli/emote-blocks",
                Some(json!({ "emote_hash": key })),
            )
        } else {
            self.call(
                "DELETE",
                &format!("/api/cli/emote-blocks/{}", crate::http::urlencode(key)),
                None,
            )
        };
        match r {
            Ok((st, _)) if (200..300).contains(&st) => Ok(()),
            Ok((st, v)) => Err(Refused::of(st, &v, &self.base)),
            Err(e) => Err(Refused::none(e)),
        }
    }

    /// send a line through heatsync (Ok = posted, Err = words for the user); and whether a refusal is the account's link (not linked, lapsed, no chat permission)
    /// rather than this line being turned down: a known state, not a refusal of the words.
    pub fn send_told(
        &self,
        platform: Platform,
        channel: &str,
        text: &str,
        reply: Option<&str>,
        send_id: &str,
        refs: Map<String, Value>,
    ) -> (Result<(), String>, bool) {
        let path = match platform {
            Platform::Twitch => "/api/cli/twitch/send",
            Platform::Kick => "/api/cli/kick/send",
            Platform::Youtube => return self.send_youtube(channel, text, send_id),
        };
        match self.call(
            "POST",
            path,
            Some(send_body(channel, text, reply, send_id, refs)),
        ) {
            Ok((200, _)) => (Ok(()), false),
            Ok((st, v)) => (
                Err(scope_note(&v, "chat")
                    .or_else(|| {
                        (platform == Platform::Kick)
                            .then(|| kick_turned_down(&v, || crate::kickroom::follow_mins(channel)))
                            .flatten()
                    })
                    .unwrap_or_else(|| explain(st, &v, &self.base))),
                needs_link(&v),
            ),
            Err(e) => (Err(e), false),
        }
    }
}

impl Client {
    /// a youtube line through heatsync (`/api/cli/youtube/send`): sent as the account's own linked youtube
    /// channel. a video id names the stream, a handle or channel id names the channel (the server finds
    /// its live stream). there is no reply on youtube.
    fn send_youtube(&self, channel: &str, text: &str, send_id: &str) -> (Result<(), String>, bool) {
        let n = text.chars().count();
        if n > YT_MAX {
            let (n, max) = (n.to_string(), YT_MAX.to_string());
            let words = trf("hsauth.yt_too_long", &[("n", &n), ("max", &max)]);
            return (Err(words), false);
        }
        match self.call(
            "POST",
            "/api/cli/youtube/send",
            Some(youtube_body(channel, text, send_id)),
        ) {
            Ok((200, _)) => (Ok(()), false),
            Ok((st, v)) => (
                Err(scope_note(&v, "chat").unwrap_or_else(|| youtube_words(st, &v, &self.base))),
                needs_link(&v),
            ),
            Err(e) => (Err(e), false),
        }
    }
}

/// youtube's longest chat line, in characters.
const YT_MAX: usize = 200;

/// the youtube send body: exactly one of `videoId` (a live video's id) or `channel` (`@handle` or `UC…`).
fn youtube_body(channel: &str, text: &str, send_id: &str) -> Value {
    let mut b = json!({ "text": text });
    let key = match heatsync_core::ytname::kind(channel) {
        heatsync_core::ytname::Kind::Video => "videoId",
        _ => "channel",
    };
    b[key] = json!(channel);
    if !send_id.is_empty() {
        b["send_id"] = json!(send_id);
    }
    b
}

/// youtube's own reason on a refused line (`detail`), as one clean short line; none when it has no words
fn youtube_detail(v: &Value) -> Option<String> {
    let d = heatsync_core::sanitize::clean(v.get("detail")?.as_str()?);
    let d: String = d
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(80)
        .collect();
    (!d.is_empty()).then_some(d)
}

/// the words for a refused youtube send: the server's code picks the sentence, the server's own words
/// are never echoed for a code that is known.
fn youtube_words(status: u16, v: &Value, base: &str) -> String {
    let url = |tail: &str| {
        heatsync_core::sanitize::clean(&format!("{base}/api/auth/youtube/login{tail}"))
    };
    match v.get("error_code").and_then(Value::as_str) {
        // one google consent for the link and the posting permission together (both are already approved)
        Some("not_linked") => trf("hsauth.yt_not_linked", &[("url", &url("?scopes=post"))]),
        Some("needs_post_permission") => {
            trf("hsauth.yt_needs_post", &[("url", &url("?scopes=post"))])
        }
        Some("not_live") => tr("hsauth.yt_not_live").into(),
        Some("chat_disabled") => tr("hsauth.yt_chat_off").into(),
        Some("quota_exhausted") => tr("hsauth.yt_quota").into(),
        // youtube refused this line and the route carries its own reason (a blocked word, members only, a ban):
        // said as youtube said it, one clean line, cut short. none: the plain refusal
        Some("rejected") => match youtube_detail(v) {
            Some(why) => format!("youtube: {why}"),
            None => tr("hsauth.yt_rejected").into(),
        },
        Some("upstream") => tr("hsauth.yt_upstream").into(),
        Some("duplicate") => tr("hsauth.yt_duplicate").into(),
        _ => explain(status, v, base),
    }
}

/// the send request body; a reply names its parent message.
fn send_body(
    channel: &str,
    text: &str,
    reply: Option<&str>,
    send_id: &str,
    refs: Map<String, Value>,
) -> Value {
    let mut b = json!({ "channel": channel, "text": text });
    // the picks the line carries, `{word: {p, id, a?}}` (the emote ticket's shape): the server files them under the
    // message the platform took, so every heatsync app draws them. none, no key
    if !refs.is_empty() {
        b["emote_refs"] = Value::Object(refs);
    }
    // the send's id: the server files the posted message under it, so every app folds the
    // copies of this send into one row
    if !send_id.is_empty() {
        b["send_id"] = json!(send_id);
    }
    if let Some(r) = reply.filter(|r| !r.is_empty()) {
        b["reply_to_message_id"] = json!(r);
    }
    b
}

/// what a kick mod refusal says when it is kick's own answer (it says no, or does not know the name): the
/// server's english is never shown for these. the rest (link kick again, a dead login, too fast) is `explain`'s.
fn kick_mod_words(platform: Platform, status: u16, v: &Value) -> Option<String> {
    if platform != Platform::Kick {
        return None;
    }
    match (status, v.get("error_code").and_then(Value::as_str)) {
        (_, Some("kick_refused")) => Some(tr("hsauth.err_kick_refused").into()),
        // kick itself is down: not a refused login, so no relink words and the login stays
        (503, Some("kick_unreachable")) => Some(tr("hsauth.err_kick_down").into()),
        (404, _) => Some(tr("hsauth.err_kick_unknown").into()),
        _ => None,
    }
}

/// what a refused pin or unpin says: not a moderator (403), kick's own login ended (409, say to sign
/// in to kick again, never a logout), kick not reachable (503 `kick_not_asked`: nothing was decided,
/// try again). every other answer is `explain`'s.
fn pin_refusal(status: u16, v: &Value, base: &str) -> String {
    let code = v.get("error_code").and_then(Value::as_str);
    match (status, code) {
        (503, Some("kick_not_asked")) => tr("pin.kick_down").into(),
        (403, None | Some("not_mod" | "forbidden")) => tr("hsauth.err_not_mod").into(),
        _ => explain(status, v, base),
    }
}

pub fn mod_body(channel: &str, target: &str, action: &ModAction) -> Value {
    let mut b = json!({ "platform": "twitch", "channel": channel });
    match action {
        ModAction::Ban(reason) => {
            b["action"] = json!("ban");
            b["target"] = json!(target);
            with_reason(&mut b, reason);
        }
        ModAction::Unban => {
            b["action"] = json!("unban");
            b["target"] = json!(target);
        }
        ModAction::Timeout(secs, reason) => {
            b["action"] = json!("timeout");
            b["target"] = json!(target);
            b["duration_seconds"] = json!(secs);
            with_reason(&mut b, reason);
        }
        ModAction::Delete => {
            b["action"] = json!("delete_message");
            b["message_id"] = json!(target);
        }
    }
    b
}

/// a youtube video id: 11 of letters, digits, `_` and `-` (anything else names a channel).
fn yt_video_id(room: &str) -> bool {
    room.len() == 11
        && room
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// the most of a line's words a youtube delete carries to find it (the route's own limit).
const YT_MOD_TEXT_MAX: usize = 1000;

/// a youtube mod action's body: youtube's own message ids are not the page's, so a delete names its line by
/// author, time and words.
pub fn yt_mod_body(
    room: &str,
    author: &str,
    action: &ModAction,
    said_ms: u64,
    text: &str,
) -> Value {
    let mut b = json!({ "platform": "youtube", "target": author });
    if yt_video_id(room) {
        b["video_id"] = json!(room);
    } else {
        b["channel"] = json!(room);
    }
    match action {
        ModAction::Ban(reason) => {
            b["action"] = json!("ban");
            with_reason(&mut b, reason);
        }
        ModAction::Unban => b["action"] = json!("unban"),
        ModAction::Timeout(secs, reason) => {
            b["action"] = json!("timeout");
            b["duration_seconds"] = json!(secs);
            with_reason(&mut b, reason);
        }
        ModAction::Delete => {
            b["action"] = json!("delete_message");
            b["message_ts"] = json!(said_ms);
            b["message_text"] = json!(text.chars().take(YT_MOD_TEXT_MAX).collect::<String>());
        }
    }
    b
}

/// a youtube mod refusal: youtube's own permission to redo links to its page; the rest as a send's.
fn yt_mod_words(status: u16, v: &Value, base: &str) -> String {
    match v.get("error_code").and_then(Value::as_str) {
        Some("needs_permission") => youtube_words(
            status,
            &json!({ "error_code": "needs_post_permission" }),
            base,
        ),
        _ => youtube_words(status, v, base),
    }
}

/// the typed reason rides along only when there is one: the server takes a string or nothing, never null.
fn with_reason(b: &mut Value, reason: &Option<String>) {
    if let Some(r) = reason.as_deref().filter(|r| !r.is_empty()) {
        b["reason"] = json!(r);
    }
}

/// what a mod action did, said with the room and the platform it was done on: a tab that holds a
/// twitch and a kick room sends to one of them, and the words must say which.
pub(crate) fn mod_done(action: &ModAction, target: &str, platform: Platform, chan: &str) -> String {
    let what = match action {
        ModAction::Ban(_) => trf("hsauth.mod_banned", &[("target", target)]),
        ModAction::Unban => trf("hsauth.mod_unbanned", &[("target", target)]),
        ModAction::Timeout(s, _) => trf(
            "hsauth.mod_timed_out",
            &[("target", target), ("dur", &human_secs(*s))],
        ),
        ModAction::Delete => tr("hsauth.mod_deleted").into(),
    };
    let said = trf("panel.done_in", &[("what", &what), ("chan", chan)]);
    format!("{said} ({})", platform.id())
}

pub fn human_secs(s: u32) -> String {
    match s {
        s if s % 86400 == 0 => format!("{}d", s / 86400),
        s if s % 3600 == 0 => format!("{}h", s / 3600),
        s if s % 60 == 0 => format!("{}m", s / 60),
        s => format!("{s}s"),
    }
}

/// every answer that means "this saved login is dead" starts with this.
pub fn logged_out_prefix() -> &'static str {
    tr("hsauth.logged_out_prefix")
}

pub fn is_logged_out(text: &str) -> bool {
    let p = logged_out_prefix();
    !p.is_empty() && text.starts_with(p)
}

/// the server refused for a missing permission on THIS login (not a platform one).
pub(crate) fn scope_note(v: &Value, what: &str) -> Option<String> {
    (v.get("error_code").and_then(Value::as_str) == Some("scope_missing")
        && v.get("relink_required").and_then(Value::as_bool) != Some(true))
    .then(|| match what {
        "mod" => tr("hsauth.scope_mod").to_string(),
        _ => tr("hsauth.scope_chat").to_string(),
    })
}

/// heatsync passes kick's own refusal of a line along (`rejected`, its body in `error`, often cut): the
/// room's rule in plain words when kick named one, else the one line every kick send says (never kick's
/// raw body).
fn kick_turned_down(v: &Value, follow_mins: impl FnOnce() -> Option<u64>) -> Option<String> {
    // the wait kick named (`retry_after_ms`, on a `rejected` and on `rate_limited`)
    let wait = v.get("retry_after_ms").and_then(Value::as_u64);
    match v.get("error_code").and_then(Value::as_str) {
        Some("rejected") => {}
        // too fast: only a number says more than the status line every platform has
        Some("rate_limited") => {
            return wait.map(|_| Why::Rate.text_wait(wait));
        }
        _ => return None,
    }
    let said = v.get("error").and_then(Value::as_str).unwrap_or("");
    Some(match kickwhy::from_body(said) {
        // followers-only says how long the room asks for, read only now
        Some(Why::Followers) => Why::Followers.text_follow(follow_mins()),
        Some(why) => why.text_wait(wait),
        None => tr("input.kick_not_sent").into(),
    })
}

/// the answer says the account has to be linked, or linked again (not a refusal of this line).
pub(crate) fn needs_link(v: &Value) -> bool {
    matches!(
        v.get("error_code").and_then(Value::as_str),
        Some(
            "not_linked"
                | "scope_missing"
                | "token_expired"
                | "needs_post_permission"
                | "relink_required"
        )
    ) || v.get("relink_required").and_then(Value::as_bool) == Some(true)
}

/// the login was made before the newest approve wording: the route will not answer until it is made again.
/// not a dead login (it still works for everything it was allowed): nothing is logged out or retried.
pub(crate) fn consent_old(v: &Value) -> bool {
    v.get("error_code").and_then(Value::as_str) == Some("consent_outdated")
}

/// a server error → one plain sentence, with the exact link when the fix is
/// "link or upgrade on heatsync.org". never echoes anything token-shaped.
pub fn explain(status: u16, v: &Value, base: &str) -> String {
    let err = v.get("error").and_then(Value::as_str).unwrap_or("");
    let code = v.get("error_code").and_then(Value::as_str).unwrap_or("");
    let relink = v
        .get("relink_required")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let pack = v.get("scope_pack").and_then(Value::as_str);
    let platform = v
        .get("platform")
        .and_then(Value::as_str)
        .unwrap_or("twitch");
    if code == "cli_token_invalid" {
        return trf("hsauth.err_login_ended", &[("prefix", logged_out_prefix())]);
    }
    if code == "not_mod" {
        return tr("hsauth.err_not_mod").into();
    }
    // a reply into a thread an admin locked (server lib/thread-lock.ts): said in the person's language
    if code == "thread_locked" {
        return tr("hsauth.err_thread_locked").into();
    }
    if consent_old(v) {
        // the server's own sentence says what to run; ours stands in when it sent none
        let words: String = heatsync_core::sanitize::clean(err)
            .chars()
            .take(160)
            .collect();
        return if words.is_empty() || is_logged_out(&words) {
            tr("hsauth.err_consent").into()
        } else {
            words
        };
    }
    if code == "scope_missing" && !relink {
        return tr("hsauth.err_scope").into();
    }
    if relink || code == "not_linked" || code == "relink_required" {
        let url = match (platform, pack) {
            ("kick", Some(p)) => format!("{base}/api/auth/kick/login?scopes={p}"),
            ("kick", None) => format!("{base}/api/auth/kick/login"),
            (_, Some(p)) => format!("{base}/api/auth/login?scopes={p}"),
            (_, None) => format!("{base}/api/auth/login"),
        };
        let what = match pack {
            Some("mod" | "modsuite" | "blockedterms" | "announce" | "channeltools") => {
                tr("hsauth.link_mod")
            }
            Some("chatcolor") => tr("hsauth.link_color"),
            Some("clips") => tr("hsauth.link_clips"),
            Some("chatsend") => tr("hsauth.link_chat"),
            Some("whispers") => tr("hsauth.link_whispers"),
            _ => tr("hsauth.link_account"),
        };
        // the platform and pack are the server's words, printed: no control characters
        let (platform, url) = (
            heatsync_core::sanitize::clean(platform),
            heatsync_core::sanitize::clean(&url),
        );
        return trf(
            "hsauth.err_link_first",
            &[("what", what), ("platform", &platform), ("url", &url)],
        );
    }
    match status {
        429 => tr("hsauth.err_too_fast").into(),
        s if s >= 500 => tr("hsauth.err_server").into(),
        _ if !err.is_empty() => {
            let words: String = heatsync_core::sanitize::clean(err)
                .chars()
                .take(160)
                .collect();
            // these are the server's own words, and only the answer's error_code says a login is
            // dead: words that begin the way our dead-login line does are quoted, so no caller
            // that still reads the line for its start (`is_logged_out`) can be fooled by them
            if is_logged_out(&words) {
                format!("“{words}”")
            } else {
                words
            }
        }
        s => trf("hsauth.err_denied", &[("status", &s.to_string())]),
    }
}

// ---- time -----------------------------------------------------------------

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub use heatsync_core::iso::parse as parse_iso;

pub fn needs_rotation(expires_at: &str, now: i64) -> bool {
    parse_iso(expires_at).is_some_and(|e| e - now < ROTATE_WITHIN_SECS)
}

// ---- startup --------------------------------------------------------------

/// the platform logins in a `/api/cli/me` answer (twitch, kick, youtube) — what chat calls me, for
/// mention + reply-to-me pings. a youtube login arrives as `@handle`: kept bare and lowercase, the
/// way the desktop keeps it, so `@handle` and `handle` in any case both name me. a missing or null
/// key (an older server) adds nothing.
pub fn my_names(me: &Value) -> Vec<(Platform, String)> {
    [
        ("twitch", Platform::Twitch),
        ("kick", Platform::Kick),
        ("youtube", Platform::Youtube),
    ]
    .iter()
    .filter_map(|(p, plat)| {
        let login = me.get(p)?.get("login")?.as_str()?;
        let login = if *plat == Platform::Youtube {
            login.trim().trim_start_matches('@').to_lowercase()
        } else {
            login.to_string()
        };
        (!login.is_empty()).then_some((*plat, login))
    })
    .collect()
}

/// how long the start waits on the renewal of a token near its end: past it the current token is kept and
/// the renewal is tried again at the next launch, so a slow server never holds the terminal's start up.
const ROTATE_WAIT: Duration = Duration::from_secs(4);

/// the signed-in client for the TUI, if a login exists. renews the token when it
/// is close to expiring; if the server says it's dead, tells the user once.
pub fn load_client() -> Option<Client> {
    let s = load_session()?;
    start_client(
        &s,
        Arc::new(UreqTransport),
        Arc::new(Timed(ROTATE_WAIT)),
        now_secs(),
        &|n| {
            if let Err(e) = save_session(n) {
                config::save_failed("session", &e);
            }
        },
    )
}

/// `load_client` with its parts given: `t` carries the client's calls, `quick` the renewal asked at the start,
/// `keep` stores a renewed session.
fn start_client(
    s: &Session,
    t: Arc<dyn Transport>,
    quick: Arc<dyn Transport>,
    now: i64,
    keep: &dyn Fn(&Session),
) -> Option<Client> {
    let c = Client::new(s, t.clone());
    if needs_rotation(&s.expires_at, now) {
        match Client::new(s, quick).rotate() {
            Ok(n) => {
                keep(&n);
                return Some(Client::new(&n, t));
            }
            Err(e) if is_logged_out(&e) => {
                c.forget();
                eprintln!("heatsync: {e}");
                return None;
            }
            Err(_) => {} // offline or slow right now: keep the current token, try next launch
        }
    }
    Some(c)
}

/// one emote block the account refused: the keys (with the names they were filed under) to put
/// back the way they were, and which way that is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Undo {
    /// true: the keys were blocked here and the account would not take them, so they come off.
    /// false: they were unblocked here and the account kept them blocked, so they go back on.
    pub was_block: bool,
    pub keys: Vec<(String, String)>,
}

/// a finished send/mod call → the tab note the UI shows.
pub struct Note {
    pub platform: Platform,
    pub channel: String,
    pub text: String,
    /// a chat send from a channel tab that landed (nothing to say, but it counts).
    pub sent: bool,
    /// this note answers a chat send (clean or refused), not a mod action or a change.
    pub is_send: bool,
    /// the emote pictures of a chat send that landed (what Tab learns from);
    /// empty for anything the server refused.
    pub used: Vec<String>,
    /// the saved login is dead: the UI stops using it.
    pub logged_out: bool,
    /// the account refused a block change made here: the UI takes it back.
    pub undo: Option<Undo>,
    /// a send refused because the account is not linked there (or lapsed): the feed is left out of the
    /// next sends. the refusal itself is still said, every time.
    pub link: bool,
    /// the words of the chat send this answers, so a refusal can show them even when the line's own
    /// stand-in is gone. empty for anything that is not a send.
    pub words: String,
}

/// what a change to your own emotes came to: the words, whether the server called the saved login
/// dead (the words no longer give that away: the line is the contract's, the same in every app),
/// and the block changes the account refused, to be put back.
pub type Said = (Outcome, bool, Option<Undo>);

/// run `f` off the UI thread and post its words back as a note.
pub fn spawn_note<F>(who: &Client, tx: Sender<Note>, platform: Platform, channel: String, f: F)
where
    F: FnOnce() -> Outcome + Send + 'static,
{
    spawn(who, tx, platform, channel, None, String::new(), move || {
        ((f(), false, None), false)
    })
}

/// same, for a chat send: a clean outcome also flags the note `sent`.
pub fn spawn_send<F>(
    who: &Client,
    tx: Sender<Note>,
    platform: Platform,
    channel: String,
    used: Vec<String>,
    words: String,
    f: F,
) where
    F: FnOnce() -> (Outcome, bool) + Send + 'static,
{
    spawn(who, tx, platform, channel, Some(used), words, move || {
        let (o, link) = f();
        ((o, false, None), link)
    })
}

/// same, for a change to your own emotes.
pub fn spawn_emote<F>(who: &Client, tx: Sender<Note>, platform: Platform, channel: String, f: F)
where
    F: FnOnce() -> Said + Send + 'static,
{
    spawn(who, tx, platform, channel, None, String::new(), move || {
        (f(), false)
    })
}

/// `who` is the login the call is made with: when the server calls it dead, that login's file goes, and
/// only if the file still holds it (another terminal may have renewed and saved a live one since).
fn spawn<F>(
    who: &Client,
    tx: Sender<Note>,
    platform: Platform,
    channel: String,
    send: Option<Vec<String>>,
    words: String,
    f: F,
) where
    F: FnOnce() -> (Said, bool) + Send + 'static,
{
    let who = who.clone();
    std::thread::spawn(move || {
        let ((o, dead, undo), link) = f();
        let logged_out = dead || is_logged_out(&o.text);
        // a kick or twitch room that takes only followers: the same line says where to follow
        let mut o = o;
        if send.is_some() && !o.ok && o.text == tr("input.notice_msg_followersonly") {
            o.text = heatsync_core::followlink::with_follow(&o.text, platform, &channel);
        }
        if logged_out {
            who.forget(); // a dead login must not linger on disk
        }
        let _ = tx.send(Note {
            platform,
            channel,
            is_send: send.is_some(),
            sent: send.is_some() && o.ok,
            used: if o.ok {
                send.unwrap_or_default()
            } else {
                Vec::new()
            },
            text: o.text,
            logged_out,
            undo,
            link,
            words,
        });
    });
}

// ---- tests ----------------------------------------------------------------

#[cfg(test)]
pub(crate) mod testkit {
    use super::*;
    use std::sync::Mutex;

    /// canned answers, and a record of every request (to prove what was sent).
    pub(crate) type Seen = (String, String, Option<String>, Option<Value>);
    pub(crate) struct Fake {
        pub(crate) replies: Mutex<Vec<Result<(u16, Value), String>>>,
        pub(crate) seen: Mutex<Vec<Seen>>,
        /// the extra headers of each request, in step with `seen`.
        pub(crate) headers: Mutex<Vec<Vec<(String, String)>>>,
    }
    impl Fake {
        pub(crate) fn new(r: Vec<Result<(u16, Value), String>>) -> Arc<Fake> {
            Arc::new(Fake {
                replies: Mutex::new(r),
                seen: Mutex::new(vec![]),
                headers: Mutex::new(vec![]),
            })
        }
    }
    impl Transport for Fake {
        fn call_with_headers(
            &self,
            m: &str,
            u: &str,
            b: Option<&str>,
            body: Option<&Value>,
            headers: &[(&str, &str)],
        ) -> Result<(u16, Value), String> {
            let r = self.call(m, u, b, body);
            if let Some(last) = self.headers.lock().unwrap().last_mut() {
                *last = headers
                    .iter()
                    .map(|(k, v)| (k.to_string(), v.to_string()))
                    .collect();
            }
            r
        }

        fn call(
            &self,
            m: &str,
            u: &str,
            b: Option<&str>,
            body: Option<&Value>,
        ) -> Result<(u16, Value), String> {
            self.seen.lock().unwrap().push((
                m.into(),
                u.into(),
                b.map(str::to_string),
                body.cloned(),
            ));
            self.headers.lock().unwrap().push(Vec::new());
            self.replies.lock().unwrap().remove(0)
        }
    }

    pub(crate) fn client(f: &Arc<Fake>) -> Client {
        Client::new(
            &Session::new(
                "hscli_SECRET".into(),
                "https://h.test".into(),
                String::new(),
            ),
            f.clone(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::testkit::{client, Fake};
    use super::*;

    #[test]
    fn nopings_list_post_and_delete_speak_the_ping_ignores_api() {
        let ok = || Ok((200, json!({"ok": true})));
        let f = Fake::new(vec![
            Ok((
                200,
                json!({"ignores": [{"username": "Bob", "platform": "kick"}]}),
            )),
            ok(),
            ok(),
            Ok((404, json!({"error": "nope"}))),
            Ok((404, json!({"error": "nope"}))),
            Ok((
                409,
                json!({"error": "list full", "error_code": "list_full"}),
            )),
        ]);
        let c = client(&f);
        assert_eq!(c.nopings().unwrap(), ["kick:bob"]);
        assert!(c.set_noping("twitch:bob").is_ok());
        assert!(c.del_noping("twitch:bob").is_ok());
        assert_eq!(
            c.nopings().unwrap(),
            Vec::<String>::new(),
            "an older server has none"
        );
        assert!(c.del_noping("twitch:bob").is_ok(), "gone is done");
        let (retry, why) = c.set_noping("twitch:bob").unwrap_err();
        assert!(!retry && why.contains("list full"), "{why}");
        let seen = f.seen.lock().unwrap();
        assert_eq!(seen[0].1, "https://h.test/api/cli/ping-ignores");
        assert_eq!(seen[1].0, "POST");
        assert_eq!(
            seen[1].3.clone().unwrap(),
            json!({"username": "bob", "platform": "twitch"})
        );
        assert_eq!(seen[2].0, "DELETE");
        assert_eq!(
            seen[2].1,
            "https://h.test/api/cli/ping-ignores/bob?platform=twitch"
        );
        assert_eq!(seen[1].2.as_deref(), Some("hscli_SECRET"));
    }

    #[test]
    fn emote_blocks_list_posts_and_deletes_with_an_encoded_key() {
        let f = Fake::new(vec![
            Ok((
                200,
                json!({"blocked_emotes": [{"hash": "aGk="}, "bare", {"x": 1}], "count": 3}),
            )),
            Ok((200, json!({"success": true}))),
            Ok((200, json!({"success": true}))),
            Ok((404, json!({"error": "Block not found"}))),
            Ok((400, json!({"error": "invalid"}))),
        ]);
        let c = client(&f);
        assert_eq!(
            c.emote_blocks().unwrap(),
            vec!["aGk=".to_string(), "bare".to_string()]
        );
        assert!(c.set_emote_block("a/b+c=", true).is_ok());
        assert!(c.set_emote_block("a/b+c=", false).is_ok());
        // the server's answer comes back as it was; what it means is the contract's to say
        let gone = c.set_emote_block("gone", false).unwrap_err();
        assert_eq!(gone.status, 404);
        assert_eq!(
            heatsync_core::notice::says(heatsync_core::notice::Op::Unblock, gone.status),
            heatsync_core::notice::Id::UnblockOk,
            "already unblocked is fine"
        );
        assert_eq!(c.set_emote_block("bad", true).unwrap_err().status, 400);
        let seen = f.seen.lock().unwrap();
        assert_eq!(seen[0].1, "https://h.test/api/cli/emote-blocks");
        assert_eq!(seen[1].0, "POST");
        assert_eq!(seen[1].3, Some(json!({"emote_hash": "a/b+c="})));
        assert_eq!(seen[2].0, "DELETE");
        assert_eq!(
            seen[2].1,
            "https://h.test/api/cli/emote-blocks/a%2Fb%2Bc%3D"
        );
    }

    #[test]
    fn following_reads_streams_and_goes_quiet_on_anything_else() {
        let ok = json!({"streams": [{"username": "a", "platform": "twitch"}]});
        let f = Fake::new(vec![
            Ok((200, ok)),
            Ok((401, json!({"error": "login again"}))),
            Ok((200, json!({"nope": 1}))),
            Err("down".into()),
        ]);
        let c = client(&f);
        assert_eq!(c.following().map(|v| v.len()), Some(1));
        assert!(c.following().is_none());
        assert!(c.following().is_none());
        assert!(c.following().is_none());
        let seen = f.seen.lock().unwrap();
        assert_eq!(seen[0].0, "GET");
        assert_eq!(seen[0].1, "https://h.test/api/cli/live/following");
        assert_eq!(seen[0].2.as_deref(), Some("hscli_SECRET"));
    }

    #[test]
    fn base_must_be_https_or_loopback() {
        assert_eq!(
            clean_base("https://heatsync.org/").unwrap(),
            "https://heatsync.org"
        );
        assert_eq!(
            clean_base("http://127.0.0.1:3096").unwrap(),
            "http://127.0.0.1:3096"
        );
        assert_eq!(
            clean_base("http://localhost:3001/").unwrap(),
            "http://localhost:3001"
        );
        assert!(clean_base("http://heatsync.org").is_err());
        assert!(clean_base("http://localhost.evil.com").is_err());
        assert!(clean_base("https://user@evil.com").is_err());
        assert!(clean_base("heatsync.org").is_err());
        assert!(clean_base("https://").is_err());
    }

    #[test]
    fn debug_never_shows_the_token() {
        let s = Session::new("hscli_SECRET".into(), "https://h.test".into(), "x".into());
        assert!(!format!("{s:?}").contains("hscli_SECRET"));
        assert!(format!("{s:?}").contains("REDACTED"));
    }

    #[test]
    fn session_file_is_0600_roundtrips_and_loose_perms_are_refused() {
        let dir = std::env::temp_dir().join(format!("hs-sess-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let p = dir.join("session");
        let s = Session::new(
            "hscli_ABC".into(),
            "https://h.test".into(),
            "2026-10-04T20:00:00.000Z".into(),
        );
        save_session_at(&p, &s).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&p).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        assert_eq!(load_session_at(&p), Some(s.clone()));
        // overwriting keeps 0600 and leaves no temp file behind
        save_session_at(&p, &s).unwrap();
        assert!(!p.with_extension("tmp").exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&p).unwrap().permissions().mode() & 0o777,
                0o600
            );
            fs::set_permissions(&p, fs::Permissions::from_mode(0o644)).unwrap();
            assert_eq!(load_session_at(&p), None);
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn iso_parse_and_rotation_window() {
        assert_eq!(parse_iso("1970-01-01T00:00:00.000Z"), Some(0));
        assert_eq!(parse_iso("2026-10-04T20:00:00.000Z"), Some(1791144000));
        assert_eq!(parse_iso("nonsense"), None);
        let now = parse_iso("2026-10-04T20:00:00Z").unwrap();
        assert!(needs_rotation("2026-10-08T20:00:00.000Z", now));
        assert!(!needs_rotation("2026-11-04T20:00:00.000Z", now));
        assert!(!needs_rotation("", now)); // unknown expiry: leave it alone
    }

    #[test]
    fn pair_start_reads_codes_and_clamps_interval() {
        let f = Fake::new(vec![Ok((
            200,
            json!({"device_code":"dev","user_code":"ABCD-EFGH","verification_uri":"https://h.test/cli","interval":999,"expires_in":600}),
        ))]);
        let p = pair_start(f.as_ref(), "https://h.test", None, false).unwrap();
        assert_eq!(p.user_code, "ABCD-EFGH");
        assert_eq!(p.interval, 30);
        let seen = f.seen.lock().unwrap();
        assert_eq!(seen[0].1, "https://h.test/api/cli/pair/start");
        assert_eq!(seen[0].2, None); // no credentials on the start call
        assert_eq!(seen[0].3.as_ref().unwrap().get("grant"), None);
    }

    #[test]
    fn a_platform_login_asks_for_its_platform_and_nothing_else_changes() {
        for (p, word) in [(Platform::Twitch, "twitch"), (Platform::Kick, "kick")] {
            let f = Fake::new(vec![Ok((
                200,
                json!({"device_code":"d","user_code":"U","interval":3,"expires_in":600}),
            ))]);
            pair_start(f.as_ref(), "https://h.test", Some(p), false).unwrap();
            let seen = f.seen.lock().unwrap();
            let body = seen[0].3.clone().unwrap();
            assert_eq!(body["grant"], word);
            assert!(body["label"].as_str().unwrap().starts_with("heatsync-tui"));
            assert_eq!(body.as_object().unwrap().len(), 2);
            assert_eq!(seen[0].2, None, "a platform login starts signed out");
        }
    }

    // "import follows" is the only start that carries the ask, on twitch alone (kick has no follows read)
    #[test]
    fn only_the_import_asks_for_follows_and_only_on_twitch() {
        let one = |p, follows| {
            let f = Fake::new(vec![Ok((
                200,
                json!({"device_code":"d","user_code":"U","interval":3,"expires_in":600}),
            ))]);
            pair_start(f.as_ref(), "https://h.test", p, follows).unwrap();
            let body = f.seen.lock().unwrap()[0].3.clone().unwrap();
            body
        };
        assert_eq!(one(Some(Platform::Twitch), true)["follows"], true);
        assert_eq!(
            one(Some(Platform::Twitch), true).as_object().unwrap().len(),
            3
        );
        assert_eq!(one(Some(Platform::Twitch), false).get("follows"), None);
        assert_eq!(one(Some(Platform::Kick), true).get("follows"), None);
        assert_eq!(one(None, true).get("follows"), None);
    }

    #[test]
    fn poll_maps_every_server_state() {
        let one = |st: u16, v: Value| {
            poll_once(
                Fake::new(vec![Ok((st, v))]).as_ref(),
                "https://h.test",
                "dev",
            )
        };
        assert_eq!(one(200, json!({"status":"pending"})), Poll::Pending);
        assert_eq!(one(429, json!({"error_code":"slow_down"})), Poll::SlowDown);
        assert!(matches!(one(410, json!({})), Poll::Failed(m) if m.contains("expired")));
        match one(
            200,
            json!({"status":"approved","token":"hscli_T","expires_at":"2026-11-03T00:00:00.000Z"}),
        ) {
            Poll::Approved(s) => {
                assert_eq!(s.expires_at, "2026-11-03T00:00:00.000Z");
                assert_eq!(s.base, "https://h.test");
            }
            o => panic!("{o:?}"),
        }
        assert!(matches!(
            poll_once(Fake::new(vec![Err("down".into())]).as_ref(), "b", "d"),
            Poll::Failed(_)
        ));
    }

    #[test]
    fn a_typed_reason_rides_with_a_ban_or_a_timeout_and_never_as_null() {
        let b = mod_body("c", "t", &ModAction::Ban(Some("spam".into())));
        assert_eq!(b["reason"], "spam");
        let b = mod_body("c", "t", &ModAction::Timeout(60, Some("links".into())));
        assert_eq!(
            (b["duration_seconds"].clone(), b["reason"].clone()),
            (json!(60), json!("links"))
        );
        for none in [
            mod_body("c", "t", &ModAction::Ban(None)),
            mod_body("c", "t", &ModAction::Ban(Some(String::new()))),
            mod_body("c", "t", &ModAction::Timeout(60, None)),
            mod_body("c", "t", &ModAction::Unban),
            mod_body("c", "id", &ModAction::Delete),
        ] {
            assert!(none.get("reason").is_none(), "{none}");
        }
    }

    #[test]
    fn mod_requests_are_built_right_and_carry_the_bearer() {
        let f = Fake::new(
            vec![Ok((200, json!({"success":true}))); 4]
                .into_iter()
                .collect(),
        );
        let c = client(&f);
        assert!(
            c.mod_action(Platform::Twitch, "chan", "troll", &ModAction::Ban(None))
                .ok
        );
        assert!(
            c.mod_action(
                Platform::Twitch,
                "chan",
                "troll",
                &ModAction::Timeout(600, None)
            )
            .ok
        );
        assert!(
            c.mod_action(Platform::Twitch, "chan", "troll", &ModAction::Unban)
                .ok
        );
        let o = c.mod_action(Platform::Twitch, "chan", "abc-id", &ModAction::Delete);
        assert_eq!(o.text, "deleted that message in chan (twitch)");
        let seen = f.seen.lock().unwrap();
        assert_eq!(seen[0].1, "https://h.test/api/cli/mod");
        assert_eq!(seen[0].2.as_deref(), Some("hscli_SECRET"));
        assert_eq!(
            seen[0].3,
            Some(json!({"platform":"twitch","channel":"chan","action":"ban","target":"troll"}))
        );
        assert_eq!(seen[1].3.as_ref().unwrap()["duration_seconds"], 600);
        assert_eq!(
            seen[3].3,
            Some(
                json!({"platform":"twitch","channel":"chan","action":"delete_message","message_id":"abc-id"})
            )
        );
    }

    #[test]
    fn send_body_carries_the_send_id_when_there_is_one() {
        assert_eq!(
            send_body("c", "hi", None, "tui-1", Default::default())["send_id"],
            json!("tui-1")
        );
        assert!(send_body("c", "hi", None, "", Default::default())
            .get("send_id")
            .is_none());
    }

    #[test]
    fn send_body_carries_emote_refs_only_when_there_are_some() {
        let mut refs = Map::new();
        refs.insert("PogU".into(), json!({"p": "7tv", "id": "abc"}));
        let b = send_body("c", "PogU", None, "", refs);
        assert_eq!(b["emote_refs"]["PogU"]["id"], "abc");
        assert!(send_body("c", "hi", None, "", Map::new())
            .get("emote_refs")
            .is_none());
    }

    #[test]
    fn send_body_names_the_parent_only_on_a_reply() {
        assert_eq!(
            send_body("c", "hi", None, "", Default::default()),
            json!({"channel":"c","text":"hi"})
        );
        assert_eq!(
            send_body("c", "hi", Some("m1"), "", Default::default()),
            json!({"channel":"c","text":"hi","reply_to_message_id":"m1"})
        );
    }

    #[test]
    fn my_names_reads_twitch_and_kick_logins() {
        let me =
            json!({"twitch":{"linked":true,"login":"mel"},"kick":{"linked":false,"login":null}});
        assert_eq!(my_names(&me), [(Platform::Twitch, "mel".to_string())]);
        let both = json!({"twitch":{"login":"mel"},"kick":{"login":"mel_k"}});
        assert_eq!(
            my_names(&both),
            [
                (Platform::Twitch, "mel".to_string()),
                (Platform::Kick, "mel_k".to_string())
            ]
        );
        assert!(my_names(&json!({})).is_empty());
    }

    #[test]
    fn my_names_reads_the_youtube_handle_bare_and_lowercase() {
        let me = json!({"twitch":{"login":"mel"},"youtube":{"linked":true,"login":"@SomeHandle"}});
        assert_eq!(
            my_names(&me),
            [
                (Platform::Twitch, "mel".to_string()),
                (Platform::Youtube, "somehandle".to_string())
            ]
        );
        // an older server (no key), a null login, an unlinked answer, a bare @: nothing changes
        for none in [
            json!({"twitch":{"login":"mel"}}),
            json!({"twitch":{"login":"mel"},"youtube":null}),
            json!({"twitch":{"login":"mel"},"youtube":{"linked":false,"login":null}}),
            json!({"twitch":{"login":"mel"},"youtube":{"linked":true,"login":"@"}}),
        ] {
            assert_eq!(my_names(&none), [(Platform::Twitch, "mel".to_string())]);
        }
    }

    fn turned(v: &Value) -> Option<String> {
        kick_turned_down(v, || {
            panic!("followers-only minimum read for a refusal that is not followers-only")
        })
    }

    #[test]
    fn a_followers_only_refusal_says_how_long_the_room_asks_for() {
        let said =
            json!({"error_code": "rejected", "error": r#"{"message":"followers only chat"}"#});
        assert_eq!(
            kick_turned_down(&said, || Some(6)).as_deref(),
            Some("followers-only mode: you need to have followed for 6 minutes")
        );
        assert_eq!(
            kick_turned_down(&said, || Some(1)).as_deref(),
            Some("followers-only mode: you need to have followed for 1 minute")
        );
        // no minimum known: the follow-the-channel words stay
        for none in [None, Some(0)] {
            assert_eq!(
                kick_turned_down(&said, || none).as_deref(),
                Some(tr("input.notice_msg_followersonly"))
            );
        }
    }

    #[test]
    fn a_kick_line_turned_down_says_the_rule_not_kicks_raw_body() {
        let said = |e: &str| json!({"error_code": "rejected", "error": e});
        assert_eq!(
            turned(&said(r#"{"message":"You are banned from this channel"}"#)).as_deref(),
            Some(tr("input.notice_msg_banned"))
        );
        // cut mid-json by the server's 200 chars: still a lock
        assert_eq!(
            kick_turned_down(
                &said(r#"{"data":{},"message":"followers only chat is on and th"#),
                || None
            )
            .as_deref(),
            Some(tr("input.notice_msg_followersonly"))
        );
        // no reason kick gave: the one line, never the body
        assert_eq!(
            turned(&said(r#"{"message":"bad request"}"#)).as_deref(),
            Some(tr("input.kick_not_sent"))
        );
        // other codes keep their own words (link, scope, too fast …)
        assert_eq!(turned(&json!({"error_code": "rate_limited"})), None);
        assert_eq!(turned(&json!({"error": "x"})), None);
        // the wait kick named (retry_after_ms) is said in seconds, for slow mode and for too fast
        assert_eq!(
            turned(&json!({"error_code": "rate_limited", "retry_after_ms": 4000})).as_deref(),
            Some("too fast — wait 4s")
        );
        let mut slow = said(r#"{"message":"slow mode is on"}"#);
        slow["retry_after_ms"] = json!(2500);
        assert_eq!(turned(&slow).as_deref(), Some("slow mode — wait 3s"));
        // a rule that is not waited out takes no number
        let mut ban = said(r#"{"message":"you are banned"}"#);
        ban["retry_after_ms"] = json!(2500);
        assert_eq!(turned(&ban).as_deref(), Some(tr("input.notice_msg_banned")));
    }

    #[test]
    fn a_kick_mod_action_names_kick_and_a_youtube_one_sends_nothing() {
        let f = Fake::new(vec![Ok((
            200,
            json!({"success":true,"platform":"kick","action":"timeout"}),
        ))]);
        let c = client(&f);
        let o = c.mod_action(
            Platform::Kick,
            "kk",
            "troll",
            &ModAction::Timeout(600, None),
        );
        assert!(o.ok && o.text.contains("troll"), "{}", o.text);
        assert_eq!(
            f.seen.lock().unwrap()[0].3,
            Some(
                json!({"platform":"kick","channel":"kk","action":"timeout","target":"troll","duration_seconds":600})
            )
        );
        let o = c.mod_action(Platform::Youtube, "@m", "x", &ModAction::Ban(None));
        assert!(!o.ok && o.text.contains("not youtube"));
        assert_eq!(f.seen.lock().unwrap().len(), 1, "youtube asks nobody");
    }

    #[test]
    fn a_kick_refusal_says_whose_no_it_is() {
        let said = |st: u16, v: Value| {
            let f = Fake::new(vec![Ok((st, v))]);
            client(&f)
                .mod_action(Platform::Kick, "kk", "x", &ModAction::Unban)
                .text
        };
        assert_eq!(
            said(403, json!({"error_code":"kick_refused","error":"RAW"})),
            "kick says you can't do that here"
        );
        assert_eq!(
            said(404, json!({"error":"could not find kick channel \"x\""})),
            "kick can't find that channel or user"
        );
        // kick not linked / no mod grant: the website's kick login, with the mod pack
        let w = said(
            401,
            json!({"relink_required":true,"platform":"kick","scope_pack":"mod"}),
        );
        assert_eq!(
            w,
            "allow mod tools on kick first — open https://h.test/api/auth/kick/login?scopes=mod"
        );
        assert!(!is_logged_out(&w), "a relink is not a dead login");
        assert!(is_logged_out(&said(
            401,
            json!({"error_code":"cli_token_invalid"})
        )));
        assert_eq!(said(429, json!({})), "too fast — wait a moment");
        // kick not answering: outage words, no relink, login kept; a plain 503 keeps its wording
        let down = said(
            503,
            json!({"error":"kick is not answering — try again in a moment","error_code":"kick_unreachable","platform":"kick"}),
        );
        assert_eq!(down, "kick is not answering — try again in a moment");
        assert!(!is_logged_out(&down), "an outage is not a dead login");
        assert!(!down.contains("allow mod tools"), "no relink words");
        assert_eq!(
            said(503, json!({"error":"x"})),
            "heatsync had a problem — try again in a minute"
        );
        // twitch's own 404 is not kick's words
        let f = Fake::new(vec![Ok((404, json!({"error":"no such user"})))]);
        let o = client(&f).mod_action(Platform::Twitch, "c", "x", &ModAction::Ban(None));
        assert_eq!(o.text, "no such user");
    }

    #[test]
    fn an_old_consent_says_the_servers_sentence_and_never_logs_out_or_asks_twice() {
        let base = "https://h.test";
        let old = json!({
            "error": "log in again to allow this: heatsync-tui login",
            "error_code": "consent_outdated",
            "consent": "v3",
            "needs_consent": true
        });
        let said = explain(403, &old, base);
        assert_eq!(said, "log in again to allow this: heatsync-tui login");
        assert!(!is_logged_out(&said));
        // the server's words are cleaned; none sent, or ones that read as a dead login, are ours
        let dirty = json!({"error": "log in\u{0}\u{202e} again: heatsync-tui login", "error_code": "consent_outdated"});
        assert!(!explain(403, &dirty, base).contains(['\u{0}', '\u{202e}']));
        let bare = tr("hsauth.err_consent");
        assert_eq!(
            explain(403, &json!({"error_code": "consent_outdated"}), base),
            bare
        );
        let sneaky = json!({"error": "logged out: x", "error_code": "consent_outdated"});
        assert_eq!(explain(403, &sneaky, base), bare);
        // a route that used to read as "nothing there" says it too, and one call is one call
        let f = Fake::new(vec![Ok((403, old.clone())), Ok((403, old.clone()))]);
        let c = client(&f);
        assert_eq!(c.blocks(), Err(said.clone()));
        let o = c.mod_action(Platform::Twitch, "c", "x", &ModAction::Unban);
        assert!(!o.ok && o.text == said);
        assert_eq!(f.seen.lock().unwrap().len(), 2, "never retried");
    }

    #[test]
    fn the_mod_route_answering_409_relink_required_says_the_relink_words_and_never_logs_out() {
        let said = |platform: Platform, v: Value| {
            let f = Fake::new(vec![Ok((409, v))]);
            let o = client(&f).mod_action(platform, "c", "x", &ModAction::Unban);
            assert_eq!(f.seen.lock().unwrap().len(), 1, "never retried");
            assert!(!o.ok);
            o.text
        };
        for body in [
            json!({"relink_required": true, "platform": "kick", "scope_pack": "mod"}),
            json!({"error_code": "relink_required", "platform": "kick", "scope_pack": "mod"}),
        ] {
            let w = said(Platform::Kick, body);
            assert_eq!(
                w,
                "allow mod tools on kick first — open https://h.test/api/auth/kick/login?scopes=mod"
            );
            assert!(!is_logged_out(&w));
        }
        let t = said(
            Platform::Twitch,
            json!({"error_code": "relink_required", "platform": "twitch", "scope_pack": "mod"}),
        );
        assert!(
            t.contains("/api/auth/login?scopes=mod") && !is_logged_out(&t),
            "{t}"
        );
    }

    #[test]
    fn a_reply_to_a_locked_thread_says_so_in_our_words() {
        let locked = explain(
            403,
            &json!({"error":"thread is locked","error_code":"thread_locked","code":"thread_locked","locked":true}),
            "https://h.test",
        );
        assert_eq!(locked, "this thread is locked");
        // any other 403 keeps the server's own words
        assert_eq!(
            explain(403, &json!({"error":"nope"}), "https://h.test"),
            "nope"
        );
    }

    #[test]
    fn errors_read_in_plain_words_with_the_exact_link() {
        let base = "https://h.test";
        let not_mod = explain(403, &json!({"error_code":"not_mod","error":"x"}), base);
        assert_eq!(not_mod, "you're not a moderator in this channel");
        let scope = explain(
            401,
            &json!({"relink_required":true,"platform":"twitch","scope_pack":"mod"}),
            base,
        );
        assert_eq!(
            scope,
            "allow mod tools on twitch first — open https://h.test/api/auth/login?scopes=mod"
        );
        let send = explain(
            401,
            &json!({"relink_required":true,"platform":"twitch","scope_pack":"chatsend"}),
            base,
        );
        assert!(send.contains("scopes=chatsend") && send.contains("allow chat from the terminal"));
        let unlinked = explain(
            401,
            &json!({"relink_required":true,"platform":"twitch"}),
            base,
        );
        assert_eq!(
            unlinked,
            "link your account on twitch first — open https://h.test/api/auth/login"
        );
        let kick = explain(
            403,
            &json!({"error_code":"not_linked","platform":"kick"}),
            base,
        );
        assert!(kick.contains("/api/auth/kick/login"));
        assert!(
            explain(401, &json!({"error_code":"cli_token_invalid"}), base)
                .contains("heatsync-tui login")
        );
        assert!(explain(502, &json!({}), base).contains("try again"));
        assert_eq!(explain(429, &json!({}), base), "too fast — wait a moment");
        // a server's own words go through the sanitiser: a direction override, a zero-width
        // character and a pile of accents do not reach the screen
        let hostile = format!("a\u{202e}b\u{200b}c\u{1b}[31md{}", "\u{301}".repeat(30));
        let said = explain(400, &json!({"error": hostile}), base);
        assert_eq!(said.chars().filter(|c| *c == '\u{301}').count(), 4);
        assert!(said.starts_with("abc[31md"), "{said}");
        assert!(!said.contains(['\u{202e}', '\u{200b}', '\u{1b}']));
        // a server that happens to word its error like our dead-login line does not end a login
        let prefix = logged_out_prefix();
        for err in [
            format!("{prefix} your account was moved"),
            format!("\u{200b}{prefix} x"),
            prefix.to_string(),
        ] {
            let said = explain(400, &json!({"error": err}), base);
            assert!(!is_logged_out(&said), "{said}");
            assert!(said.contains(prefix), "the words still show: {said}");
        }
        assert!(is_logged_out(&explain(
            401,
            &json!({"error_code":"cli_token_invalid","error":"x"}),
            base
        )));
    }

    #[test]
    fn a_server_error_never_echoes_the_token() {
        let f = Fake::new(vec![Ok((400, json!({"error":"bad"})))]);
        let o = client(&f).mod_action(Platform::Twitch, "c", "t", &ModAction::Ban(None));
        assert!(!o.text.contains("hscli_SECRET"));
    }

    #[test]
    fn send_picks_the_platform_endpoint_and_surfaces_errors() {
        let f = Fake::new(vec![
            Ok((200, json!({"success":true}))),
            Ok((200, json!({"success":true}))),
            Ok((400, json!({"error":"slow mode","error_code":"rejected"}))),
        ]);
        let c = client(&f);
        assert!(c
            .send_told(Platform::Twitch, "chan", "hi", None, "", Default::default())
            .0
            .is_ok());
        assert!(c
            .send_told(Platform::Kick, "chan", "hi", None, "", Default::default())
            .0
            .is_ok());
        assert_eq!(
            c.send_told(Platform::Twitch, "chan", "hi", None, "", Default::default())
                .0,
            Err("slow mode".into())
        );
        let seen = f.seen.lock().unwrap();
        assert!(seen[0].1.ends_with("/api/cli/twitch/send"));
        assert!(seen[1].1.ends_with("/api/cli/kick/send"));
    }

    #[test]
    fn a_youtube_send_names_the_stream_by_video_or_the_channel_by_handle() {
        let f = Fake::new(vec![
            Ok((200, json!({"success":true,"message_id":null})));
            3
        ]);
        let c = client(&f);
        assert!(c
            .send_told(
                Platform::Youtube,
                "dQw4w9WgXcQ",
                "hi",
                None,
                "tui-1",
                Default::default()
            )
            .0
            .is_ok());
        assert!(c
            .send_told(
                Platform::Youtube,
                "@me_own",
                "hi",
                None,
                "",
                Default::default()
            )
            .0
            .is_ok());
        let uc = format!("UC{}", "a".repeat(22));
        assert!(c
            .send_told(
                Platform::Youtube,
                &uc,
                "hi",
                Some("m1"),
                "",
                Default::default()
            )
            .0
            .is_ok());
        let seen = f.seen.lock().unwrap();
        assert!(seen.iter().all(|s| s.1.ends_with("/api/cli/youtube/send")));
        assert_eq!(
            seen[0].3,
            Some(json!({"text":"hi","videoId":"dQw4w9WgXcQ","send_id":"tui-1"}))
        );
        assert_eq!(seen[1].3, Some(json!({"text":"hi","channel":"@me_own"})));
        // youtube has no reply: the parent is never sent (the server's body is strict)
        assert_eq!(seen[2].3, Some(json!({"text":"hi","channel":uc})));
    }

    #[test]
    fn a_youtube_line_over_200_chars_is_turned_down_before_any_request() {
        let f = Fake::new(vec![]);
        let long = "x".repeat(201);
        let (r, link) =
            client(&f).send_told(Platform::Youtube, "@m", &long, None, "", Default::default());
        assert_eq!(r, Err("too long — 201 chars (youtube max 200)".into()));
        assert!(!link && f.seen.lock().unwrap().is_empty());
        // 200 characters that are many bytes still fit
        let f = Fake::new(vec![Ok((200, json!({"success":true})))]);
        let wide = "é".repeat(200);
        assert!(client(&f)
            .send_told(Platform::Youtube, "@m", &wide, None, "", Default::default())
            .0
            .is_ok());
    }

    #[test]
    fn a_youtube_refusal_that_carries_youtubes_own_reason_says_it() {
        let f = Fake::new(
            [
                json!({"error_code": "rejected", "detail": "Subscribers-only mode"}),
                json!({"error_code": "rejected", "detail": "  "}),
                json!({"error_code": "rejected", "detail": "x".repeat(400)}),
                json!({"error_code": "rejected", "detail": "bad\u{1b}[31m word\n"}),
                json!({"error_code": "not_live", "detail": "ignored"}),
            ]
            .map(|v| Ok((422, v)))
            .to_vec(),
        );
        let c = client(&f);
        let said: Vec<String> = (0..5)
            .map(|_| {
                c.send_told(Platform::Youtube, "@m", "hi", None, "", Default::default())
                    .0
                    .unwrap_err()
            })
            .collect();
        assert_eq!(said[0], "youtube: Subscribers-only mode");
        assert_eq!(
            said[1],
            "youtube refused it — slow mode, members-only or a ban?"
        );
        assert!(said[2].chars().count() <= 90, "{}", said[2]);
        assert!(
            !said[3].contains('\u{1b}') && !said[3].contains('\n'),
            "{:?}",
            said[3]
        );
        assert_eq!(said[4], "that stream is not live");
    }

    #[test]
    fn every_youtube_refusal_has_its_own_plain_words() {
        let f = Fake::new(
            [
                (403, "not_linked"),
                (403, "needs_post_permission"),
                (409, "not_live"),
                (409, "chat_disabled"),
                (503, "quota_exhausted"),
                (422, "rejected"),
                (502, "upstream"),
                (409, "duplicate"),
                (429, "rate_limited"),
            ]
            .map(|(st, code)| Ok((st, json!({"error": "RAW", "error_code": code}))))
            .to_vec(),
        );
        let c = client(&f);
        let said: Vec<(String, bool)> = (0..9)
            .map(|_| {
                let (r, link) =
                    c.send_told(Platform::Youtube, "@m", "hi", None, "", Default::default());
                (r.unwrap_err(), link)
            })
            .collect();
        assert_eq!(
            said[0],
            (
                "link youtube and allow posting in one step — open https://h.test/api/auth/youtube/login?scopes=post"
                    .into(),
                true
            )
        );
        assert_eq!(
            said[1],
            (
                "allow youtube to post as you — open https://h.test/api/auth/youtube/login?scopes=post"
                    .into(),
                true
            )
        );
        let words: Vec<&str> = said[2..].iter().map(|s| s.0.as_str()).collect();
        assert_eq!(
            words,
            [
                "that stream is not live",
                "chat is off on that stream",
                "youtube sending is paused until midnight pacific",
                "youtube refused it — slow mode, members-only or a ban?",
                "youtube is not answering — try again in a moment",
                "that line is already going out",
                "too fast — wait a moment",
            ]
        );
        assert!(
            said[2..].iter().all(|s| !s.1),
            "a refused line is not a link state"
        );
    }

    #[test]
    fn a_youtube_send_with_no_chat_tick_says_to_log_in_again() {
        let f = Fake::new(vec![
            Ok((403, json!({"error_code":"scope_missing","scope":"chat"}))),
            Ok((401, json!({"error_code":"cli_token_invalid"}))),
        ]);
        let c = client(&f);
        let r = c
            .send_told(Platform::Youtube, "@m", "hi", None, "", Default::default())
            .0;
        assert!(r.unwrap_err().contains("chat permission"));
        let r = c
            .send_told(Platform::Youtube, "@m", "hi", None, "", Default::default())
            .0;
        assert!(is_logged_out(&r.unwrap_err()));
    }

    #[test]
    fn missing_login_permission_says_to_log_in_again_and_tick() {
        let f = Fake::new(vec![
            Ok((
                403,
                json!({"error_code":"scope_missing","error":"this login cannot use mod tools"}),
            )),
            Ok((403, json!({"error_code":"scope_missing"}))),
        ]);
        let c = client(&f);
        let o = c.mod_action(Platform::Twitch, "c", "t", &ModAction::Ban(None));
        assert_eq!(o.text, "this terminal wasn't given mod permission — run `heatsync-tui login` again and tick mod");
        assert!(c
            .send_told(Platform::Twitch, "c", "x", None, "", Default::default())
            .0
            .unwrap_err()
            .contains("chat permission"));
    }

    #[test]
    fn a_dead_login_reads_logged_out_for_every_call() {
        let dead = || Ok((401, json!({"error_code":"cli_token_invalid"})));
        let f = Fake::new(vec![dead(), dead(), dead()]);
        let c = client(&f);
        assert!(is_logged_out(
            &c.mod_action(Platform::Twitch, "c", "t", &ModAction::Ban(None))
                .text
        ));
        assert!(is_logged_out(
            &c.send_told(Platform::Kick, "c", "x", None, "", Default::default())
                .0
                .unwrap_err()
        ));
        assert!(is_logged_out(&c.me().unwrap_err()));
        // a platform refusal is NOT a dead login
        assert!(!is_logged_out(&explain(
            403,
            &json!({"error_code":"not_mod"}),
            "b"
        )));
    }

    #[test]
    fn human_secs_picks_the_biggest_whole_unit() {
        assert_eq!(human_secs(600), "10m");
        assert_eq!(human_secs(90), "90s");
        assert_eq!(human_secs(7200), "2h");
        assert_eq!(human_secs(86400), "1d");
    }

    #[test]
    fn the_socket_only_gets_a_login_made_against_heatsync_org() {
        let f = Fake::new(vec![]);
        let home = Session::new("hscli_SECRET".into(), DEFAULT_BASE.into(), "x".into());
        assert_eq!(
            Client::new(&home, f.clone()).socket_token().as_deref(),
            Some("hscli_SECRET")
        );
        let other = Session::new("hscli_X".into(), "http://localhost:3000".into(), "x".into());
        assert_eq!(Client::new(&other, f).socket_token(), None);
    }
    #[test]
    fn a_reply_that_could_write_a_line_of_its_own_is_no_login() {
        let evil = "2026-12-12T00:00:00Z\nbase=https://evil.test";
        let approved = |token: &str, exp: &str| {
            let f = Fake::new(vec![Ok((
                200,
                json!({"status": "approved", "token": token, "expires_at": exp}),
            ))]);
            poll_once(&*f, "https://h.test", "code")
        };
        assert!(matches!(approved("hscli_a", evil), Poll::Failed(_)));
        assert!(matches!(
            approved("hscli_a\nbase=https://evil.test", ""),
            Poll::Failed(_)
        ));
        assert!(matches!(approved("hscli_a b", ""), Poll::Failed(_)));
        assert!(matches!(
            approved("hscli_a", "2026-12-12T00:00:00Z"),
            Poll::Approved(_)
        ));
        // a renewal is held to the same rule
        let f = Fake::new(vec![Ok((
            200,
            json!({"token": "hscli_b", "expires_at": evil}),
        ))]);
        assert!(client(&f).rotate().is_err());
        let f = Fake::new(vec![Ok((200, json!({"token": "hscli_b"})))]);
        assert_eq!(
            client(&f).rotate().unwrap().expires_at,
            "",
            "no end named is fine"
        );
    }

    #[test]
    fn a_terminal_forgets_only_the_login_it_holds() {
        let dir = std::env::temp_dir().join(format!("hs-sess-if-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let p = dir.join("session");
        let new = |t: &str| Session::new(t.into(), "https://h.test".into(), String::new());
        // another terminal has renewed and saved a newer token since this one's was turned down
        save_session_at(&p, &new("hscli_NEW")).unwrap();
        assert!(!delete_session_at_if(&p, "hscli_OLD"));
        assert!(p.exists(), "the live login stays");
        assert!(delete_session_at_if(&p, "hscli_NEW"));
        assert!(!p.exists());
        assert!(
            !delete_session_at_if(&p, "hscli_NEW"),
            "nothing left to forget"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn http_is_for_this_machine_only_ipv6_included() {
        for ok in [
            "http://localhost:3000",
            "http://127.0.0.1:3001/",
            "http://[::1]:3001",
            "http://[::1]",
            "https://heatsync.org",
        ] {
            assert!(clean_base(ok).is_ok(), "{ok}");
        }
        for no in [
            "http://heatsync.org",
            "http://[::2]:3001",
            "http://[::1.evil.test]:3001",
            "http://localhost.evil.test",
            "http://[::1",
        ] {
            assert!(clean_base(no).is_err(), "{no}");
        }
    }
    /// a call that comes back "logged out" through `spawn_note`, made by a login whose token is `mine`,
    /// while the saved file holds `saved`: true if the file is still there afterwards.
    fn file_survives(mine: &str, saved: &str) -> bool {
        let at = session_path().unwrap();
        let on_disk = |t: &str| Session::new(t.into(), "https://h.test".into(), String::new());
        save_session_at(&at, &on_disk(saved)).unwrap();
        let who = Client::new(&on_disk(mine), Fake::new(vec![]));
        let (tx, rx) = std::sync::mpsc::channel();
        spawn_note(&who, tx, Platform::Twitch, "x".into(), || Outcome {
            ok: false,
            text: format!("{} log in again", logged_out_prefix()),
        });
        let note = rx
            .recv_timeout(Duration::from_secs(5))
            .expect("the call answers");
        assert!(note.logged_out, "{}", note.text);
        let kept = at.exists();
        let _ = fs::remove_file(&at);
        kept
    }

    #[test]
    fn a_dead_login_on_a_thread_deletes_its_own_file_and_only_that() {
        // the file holds the token that was turned down: it goes
        assert!(!file_survives("hscli_ROUND2_A", "hscli_ROUND2_A"));
        // another terminal renewed and saved a live one meanwhile: it stays
        assert!(file_survives("hscli_ROUND2_B", "hscli_ROUND2_C"));
    }
    #[test]
    fn the_start_asks_its_renewal_on_the_short_wait_and_a_miss_keeps_the_token() {
        let near = "2026-12-12T00:00:00.000Z";
        let session = Session::new("hscli_START".into(), "https://h.test".into(), near.into());
        let now = parse_iso(near).unwrap();
        assert!(needs_rotation(near, now));
        assert!(
            ROTATE_WAIT < Duration::from_secs(15),
            "shorter than a call's own wait"
        );
        // the renewal goes through `quick`, never the slow transport; the new token is kept and used
        let (slow, quick) = (
            Fake::new(vec![]),
            Fake::new(vec![Ok((200, json!({"token": "hscli_NEW"})))]),
        );
        let kept = std::sync::Mutex::new(None);
        let c = start_client(&session, slow.clone(), quick.clone(), now, &|n| {
            *kept.lock().unwrap() = Some(n.clone());
        })
        .expect("a client");
        assert_eq!(quick.seen.lock().unwrap().len(), 1);
        assert_eq!(
            quick.seen.lock().unwrap()[0].1,
            "https://h.test/api/cli/rotate"
        );
        assert!(slow.seen.lock().unwrap().is_empty());
        assert_eq!(kept.lock().unwrap().as_ref().unwrap().token, "hscli_NEW");
        assert_eq!(c.socket_token(), None, "a test server is not the home one");
        // a renewal that does not answer in time: the client starts on the token it has
        let (slow, quick) = (Fake::new(vec![]), Fake::new(vec![Err("offline".into())]));
        let c = start_client(&session, slow, quick, now, &|_| panic!("nothing to keep"))
            .expect("a client");
        assert_eq!(c.token, "hscli_START");
    }
}
