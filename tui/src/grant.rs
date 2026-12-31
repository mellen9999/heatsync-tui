//! a platform login that lives on this machine only (`heatsync-tui login twitch|kick`): no heatsync
//! account. heatsync.org hands the terminal the platform's own token once, at the end of the pairing, and
//! forgets it; from then on this machine posts straight to twitch / kick and heatsync only ever sees the
//! renewal (`/api/cli/platform/refresh`). this file is the whole life of that token: how it is read off the
//! pairing, kept (`tokens.rs`), checked against twitch every hour (twitch's rule for apps), renewed shortly
//! before it ends and once after the platform turns it down, and dropped, in plain words, when it can no
//! longer be renewed. nothing here ever prints or logs a token.

use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use heatsync_core::i18n::{tr, trf};
use heatsync_core::Platform;
use serde_json::{json, Value};

use crate::hsauth::{self, Transport};
use crate::tokens;

/// renew this long before the token ends.
pub const REFRESH_AHEAD_SECS: i64 = 600;
/// twitch wants an app to validate its token every hour.
pub const VALIDATE_EVERY: Duration = Duration::from_secs(3600);
/// never look more often than this, however close the end is.
const MIN_WAIT: Duration = Duration::from_secs(60);

const TWITCH_VALIDATE: &str = "https://id.twitch.tv/oauth2/validate";
const TWITCH_REVOKE: &str = "https://id.twitch.tv/oauth2/revoke";

// ---- what is held ---------------------------------------------------------

/// one platform login: who it is, the token, how to renew it, when it ends (ISO, or empty when unknown),
/// and the server that issued it (empty = heatsync.org: a login saved before this was kept has none).
/// Debug is hand-written so a stray `{:?}` can never print a token.
#[derive(Clone, PartialEq)]
pub struct Held {
    pub user: String,
    pub access: String,
    pub refresh: Option<String>,
    pub expires: String,
    pub base: String,
}

impl Held {
    /// the one server the refresh token may go to.
    pub fn origin(&self) -> &str {
        if self.base.is_empty() {
            hsauth::DEFAULT_BASE
        } else {
            &self.base
        }
    }
}

impl std::fmt::Debug for Held {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Held")
            .field("user", &self.user)
            .field("access", &"[REDACTED]")
            .field("refresh", &self.refresh.as_ref().map(|_| "[REDACTED]"))
            .field("expires", &self.expires)
            .field("base", &self.base)
            .finish()
    }
}

/// the file keys of one platform's login: (user, token, refresh, expires, base).
fn keys(p: Platform) -> [&'static str; 5] {
    match p {
        Platform::Kick => [
            "kick_user",
            "kick_token",
            "kick_refresh",
            "kick_expires",
            "kick_base",
        ],
        _ => [
            "twitch_user",
            "twitch_oauth",
            "twitch_refresh",
            "twitch_expires",
            "twitch_base",
        ],
    }
}

/// a login made by hand or by the environment: nothing to renew, nothing to drop.
pub fn plain(user: &str, access: &str) -> Held {
    Held {
        user: user.to_string(),
        access: access.to_string(),
        refresh: None,
        expires: String::new(),
        base: String::new(),
    }
}

/// the login the config makes for twitch: a name and a token. one with a refresh token was made by `login`
/// and is kept up to date; one without was pasted and is used as it is.
pub fn twitch_held(a: &crate::config::Auth) -> Option<Held> {
    let (user, token) = (a.twitch_user.clone()?, a.twitch_oauth.clone()?);
    Some(held_for(
        &user,
        &token,
        a.twitch_refresh.clone(),
        a.twitch_expires.clone(),
        a.twitch_base.clone(),
    ))
}

/// the same for kick (kick's name is only known to a login made here).
pub fn kick_held(a: &crate::config::Auth) -> Option<Held> {
    let token = a.kick_token.clone()?;
    let user = a.kick_user.clone().unwrap_or_default();
    Some(held_for(
        &user,
        &token,
        a.kick_refresh.clone(),
        a.kick_expires.clone(),
        a.kick_base.clone(),
    ))
}

/// [`twitch_held`], kept and renewed on disk.
pub fn twitch_of(a: &crate::config::Auth) -> Option<Arc<Source>> {
    Some(Source::standard(Platform::Twitch, twitch_held(a)?))
}

/// [`kick_held`], kept and renewed on disk.
pub fn kick_of(a: &crate::config::Auth) -> Option<Arc<Source>> {
    Some(Source::standard(Platform::Kick, kick_held(a)?))
}

fn held_for(
    user: &str,
    access: &str,
    refresh: Option<String>,
    expires: Option<String>,
    base: Option<String>,
) -> Held {
    Held {
        refresh,
        expires: expires.unwrap_or_default(),
        base: base.unwrap_or_default(),
        ..plain(user, access)
    }
}

/// the login the token file holds for `p`, when it holds one.
pub fn held_of(p: Platform, file: &std::collections::HashMap<String, String>) -> Option<Held> {
    let [u, a, r, e, b] = keys(p);
    Some(Held {
        user: file.get(u).cloned().unwrap_or_default(),
        access: file.get(a)?.clone(),
        refresh: file.get(r).cloned(),
        expires: file.get(e).cloned().unwrap_or_default(),
        base: file.get(b).cloned().unwrap_or_default(),
    })
}

/// where a login is kept. a trait so the logic runs against a folder of its own in tests.
pub trait Store: Send + Sync {
    fn save(&self, p: Platform, h: &Held) -> io::Result<()>;
    fn forget(&self, p: Platform) -> io::Result<()>;
    fn load(&self, p: Platform) -> Option<Held>;
    /// keep `h` over the login whose token was `old`, only if that is still what is stored.
    fn replace(&self, p: Platform, old: &str, h: &Held) -> io::Result<Kept>;
    /// forget the login whose token was `old`, only if that is still what is stored.
    fn forget_if(&self, p: Platform, old: &str) -> io::Result<Kept>;
}

/// what a change to a stored login that only holds while it is still the one this copy last saw came to.
#[derive(Debug, PartialEq)]
pub enum Kept {
    /// done.
    Done,
    /// the login is no longer stored (logged out in another terminal): nothing was written.
    LoggedOut,
    /// another terminal stored a different login: nothing was written, and this is it.
    Other(Held),
}

/// the token file (`tokens.rs`).
pub struct FileStore(pub PathBuf);

impl FileStore {
    /// the file in the config folder, when there is one.
    pub fn standard() -> Option<FileStore> {
        tokens::path().map(FileStore)
    }
}

impl Store for FileStore {
    fn save(&self, p: Platform, h: &Held) -> io::Result<()> {
        tokens::update_at(&self.0, &fields(p, h))
    }

    fn forget(&self, p: Platform) -> io::Result<()> {
        tokens::update_at(&self.0, &gone(p))
    }

    fn load(&self, p: Platform) -> Option<Held> {
        held_of(p, &tokens::read_at(&self.0)?)
    }

    fn replace(&self, p: Platform, old: &str, h: &Held) -> io::Result<Kept> {
        let swap = tokens::swap_at(&self.0, keys(p)[1], old, &fields(p, h))?;
        Ok(kept(p, swap))
    }

    fn forget_if(&self, p: Platform, old: &str) -> io::Result<Kept> {
        let swap = tokens::swap_at(&self.0, keys(p)[1], old, &gone(p))?;
        Ok(kept(p, swap))
    }
}

/// the file lines of a login: an empty field is a line left out.
fn fields(p: Platform, h: &Held) -> [(&'static str, Option<&str>); 5] {
    let [u, a, r, e, b] = keys(p);
    fn some(s: &str) -> Option<&str> {
        (!s.is_empty()).then_some(s)
    }
    [
        (u, some(&h.user)),
        (a, Some(&h.access)),
        (r, h.refresh.as_deref()),
        (e, some(&h.expires)),
        (b, some(&h.base)),
    ]
}

/// the same lines, all removed.
fn gone(p: Platform) -> [(&'static str, Option<&'static str>); 5] {
    keys(p).map(|k| (k, None))
}

fn kept(p: Platform, swap: tokens::Swap) -> Kept {
    match swap {
        tokens::Swap::Done => Kept::Done,
        tokens::Swap::Gone => Kept::LoggedOut,
        tokens::Swap::Other(file) => held_of(p, &file).map_or(Kept::LoggedOut, Kept::Other),
    }
}

// ---- the pairing's answer -------------------------------------------------

/// a login the pairing delivered.
#[derive(Debug, PartialEq)]
pub struct Granted {
    pub platform: Platform,
    pub held: Held,
    pub user_id: String,
}

#[derive(Debug, PartialEq)]
pub enum Wait {
    Pending,
    SlowDown,
    Granted(Granted),
    Failed(String),
}

/// `/api/cli/pair/poll` for a platform login: pending, slow down, expired, or the grant (delivered once).
pub fn poll(t: &dyn Transport, base: &str, device_code: &str, want: Platform) -> Wait {
    match t.call(
        "POST",
        &format!("{base}/api/cli/pair/poll"),
        None,
        Some(&json!({ "device_code": device_code })),
    ) {
        Ok((st, v)) => parse_poll(want, st, &v, base, now()),
        Err(e) => Wait::Failed(e),
    }
}

pub fn parse_poll(want: Platform, st: u16, v: &Value, base: &str, now: i64) -> Wait {
    let code = v.get("error_code").and_then(Value::as_str);
    match (st, v.get("status").and_then(Value::as_str), code) {
        (200, Some("pending"), _) => Wait::Pending,
        (429, _, _) | (_, _, Some("slow_down")) => Wait::SlowDown,
        (410, _, _) | (_, _, Some("expired")) => Wait::Failed(tr("hsauth.err_code_expired").into()),
        (200, Some("grant"), _) => match granted(want, v.get("grant"), base, now) {
            Some(g) => Wait::Granted(g),
            None => Wait::Failed(tr("hsauth.err_odd_answer_login").into()),
        },
        _ => Wait::Failed(hsauth::explain(st, v, base)),
    }
}

/// the grant's own fields (and `base`, the server that handed it over), or `None` for anything that is not exactly the login that was asked for.
fn granted(want: Platform, g: Option<&Value>, base: &str, now: i64) -> Option<Granted> {
    let g = g?;
    let s = |k: &str| g.get(k).and_then(Value::as_str).map(str::trim);
    if s("platform")? != want.id() {
        return None;
    }
    let word = |v: Option<&str>| v.filter(|v| tokens::clean(v)).map(str::to_string);
    let expires = end_of(g, now);
    Some(Granted {
        platform: want,
        held: Held {
            user: word(s("login")).unwrap_or_default().to_lowercase(),
            access: word(s("access_token"))?,
            refresh: word(s("refresh_token")),
            expires,
            base: base.to_string(),
        },
        user_id: word(s("user_id")).unwrap_or_default(),
    })
}

// ---- the calls ------------------------------------------------------------

#[derive(Debug, PartialEq)]
pub enum Refreshed {
    Fresh {
        access: String,
        refresh: Option<String>,
        expires: String,
    },
    /// the platform will not renew it: the login is over.
    Refused,
    /// no answer, or not one that says so: nothing is decided.
    Down,
}

/// the time now, as the answers are stamped with it.
fn now() -> i64 {
    crate::clock::now_secs() as i64
}

/// when a token an answer carried ends (ISO, or empty when it did not say). `expires_in` (seconds from the
/// answer) is counted from `now`, the moment the answer arrived, so a clock that is wrong cannot make a fresh
/// token look ended; without it the server's own `expires_at` stands.
fn end_of(v: &Value, now: i64) -> String {
    const TEN_YEARS: i64 = 315_360_000;
    let left = v
        .get("expires_in")
        .and_then(Value::as_i64)
        .filter(|n| (1..=TEN_YEARS).contains(n));
    if let Some(n) = left {
        return heatsync_core::iso::format((now + n) * 1000);
    }
    v.get("expires_at")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|e| hsauth::parse_iso(e).is_some())
        .unwrap_or("")
        .to_string()
}

pub fn parse_refresh(st: u16, v: &Value, now: i64) -> Refreshed {
    let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::trim);
    match st {
        200 | 201 => match s("access_token").filter(|a| tokens::clean(a)) {
            Some(access) => Refreshed::Fresh {
                access: access.to_string(),
                refresh: s("refresh_token")
                    .filter(|r| tokens::clean(r))
                    .map(str::to_string),
                expires: end_of(v, now),
            },
            None => Refreshed::Down,
        },
        // only the platform's own refusal ends a login; any other 401 is not that
        401 if s("error_code") == Some("refresh_refused") => Refreshed::Refused,
        _ => Refreshed::Down,
    }
}

#[derive(Debug, PartialEq)]
pub enum Check {
    Valid {
        login: String,
        client_id: String,
        /// twitch's number for the token's owner, and the permissions the token holds
        user_id: String,
        scopes: Vec<String>,
    },
    Invalid,
    Down,
}

/// the outside world, so the life of a login can be tested without any of it.
pub trait Net: Send + Sync {
    /// renew against `base`, the server that issued the login: never the one the environment names now.
    fn refresh(&self, p: Platform, base: &str, refresh_token: &str) -> Refreshed;
    fn validate(&self, token: &str) -> Check;
    fn revoke(&self, client_id: &str, token: &str) -> bool;
    /// end a kick login through `base` (`hint` says which token `token` is: `access_token` or
    /// `refresh_token`; either one ends both). true = kick took it.
    fn revoke_kick(&self, base: &str, token: &str, hint: &str) -> bool;
}

/// the real calls: the renewal and kick's revoke go to heatsync.org, the check and the revoke to twitch.
pub struct Live;

pub(crate) fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(10)))
        .max_redirects(0)
        .max_redirects_will_error(false)
        .http_status_as_error(false)
        .user_agent(crate::http::USER_AGENT)
        .build()
        .into()
}

/// `POST /api/cli/platform/refresh` for `p`: no heatsync login rides along, only the refresh token.
fn ask_refresh(t: &dyn Transport, base: &str, p: Platform, refresh_token: &str) -> Refreshed {
    match t.call(
        "POST",
        &format!("{base}/api/cli/platform/refresh"),
        None,
        Some(&json!({ "platform": p.id(), "refresh_token": refresh_token })),
    ) {
        Ok((st, v)) => parse_refresh(st, &v, now()),
        Err(_) => Refreshed::Down,
    }
}

impl Net for Live {
    fn refresh(&self, p: Platform, base: &str, refresh_token: &str) -> Refreshed {
        // the address came off disk: held to the same rule as one typed in (https, or http to this machine)
        match hsauth::clean_base(base) {
            Ok(base) => ask_refresh(&hsauth::UreqTransport, &base, p, refresh_token),
            Err(_) => Refreshed::Down,
        }
    }

    fn validate(&self, token: &str) -> Check {
        let Ok(mut r) = agent()
            .get(TWITCH_VALIDATE)
            .header("Authorization", &format!("OAuth {token}"))
            .call()
        else {
            return Check::Down;
        };
        match r.status().as_u16() {
            200 => {
                let v: Value = r.body_mut().read_json().unwrap_or(Value::Null);
                let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
                Check::Valid {
                    login: s("login"),
                    client_id: s("client_id"),
                    user_id: s("user_id"),
                    scopes: v
                        .get("scopes")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .take(64)
                        .map(str::to_string)
                        .collect(),
                }
            }
            401 => Check::Invalid,
            _ => Check::Down,
        }
    }

    fn revoke(&self, client_id: &str, token: &str) -> bool {
        agent()
            .post(TWITCH_REVOKE)
            .send_form([("client_id", client_id), ("token", token)])
            .is_ok_and(|r| r.status().as_u16() == 200)
    }

    fn revoke_kick(&self, base: &str, token: &str, hint: &str) -> bool {
        hsauth::clean_base(base)
            .is_ok_and(|base| ask_revoke_kick(&hsauth::UreqTransport, &base, token, hint))
    }
}

/// `POST /api/cli/platform/revoke`: kick only takes a revoke that carries the app's secret, which heatsync holds
/// and this program does not. one try. anything but a clear yes is a no.
fn ask_revoke_kick(t: &dyn Transport, base: &str, token: &str, hint: &str) -> bool {
    let body = json!({ "platform": "kick", "token": token, "token_type_hint": hint });
    let url = format!("{base}/api/cli/platform/revoke");
    matches!(
        t.call("POST", &url, None, Some(&body)),
        Ok((200, v)) if v.get("revoked").and_then(Value::as_bool) == Some(true)
    )
}

/// end a kick login: by its refresh token when it has one, else by the access token. either ends both.
pub fn revoke_kick(net: &dyn Net, h: &Held) -> bool {
    let (token, hint) = match h.refresh.as_deref() {
        Some(r) => (r, "refresh_token"),
        None => (h.access.as_str(), "access_token"),
    };
    net.revoke_kick(h.origin(), token, hint)
}

/// end a twitch login at twitch. twitch's own page for revoking says only "an access token", and says
/// nothing of the refresh token that mints more, so the login is ended through a token that is alive:
/// a login this terminal made is renewed first (heatsync does the renewing), and the fresh access token is
/// the one revoked. the old one may have run out hours ago, and twitch cannot be asked to revoke what it no
/// longer knows. the app's client id is not kept anywhere: twitch's own answer to the check names it.
/// false = twitch (or heatsync, for the renewal) could not be reached, so the person is told where to end
/// it by hand. a login twitch already refuses to renew is over.
pub fn revoke_twitch(net: &dyn Net, h: &Held) -> bool {
    let (token, renewed) = match h.refresh.as_deref() {
        None => (h.access.clone(), true),
        Some(rt) => match net.refresh(Platform::Twitch, h.origin(), rt) {
            Refreshed::Fresh { access, .. } => (access, true),
            Refreshed::Refused => return true,
            // not renewed: the token in hand is ended if it still can be, but the login is not known to be over
            Refreshed::Down => (h.access.clone(), false),
        },
    };
    let ended = match net.validate(&token) {
        Check::Valid { client_id, .. } if !client_id.is_empty() => net.revoke(&client_id, &token),
        _ => false,
    };
    ended && renewed
}

// ---- the life of one login ------------------------------------------------

/// pure: is it time to renew? an end we do not know is never "due" (a refusal still renews).
pub fn due(expires: &str, now: i64) -> bool {
    hsauth::parse_iso(expires).is_some_and(|e| e - now <= REFRESH_AHEAD_SECS)
}

/// pure: how long the watcher sleeps — an hour, or less when the token ends sooner.
pub fn wait_for(expires: &str, now: i64) -> Duration {
    match hsauth::parse_iso(expires) {
        Some(e) => {
            let until = u64::try_from(e - now - REFRESH_AHEAD_SECS).unwrap_or(0);
            Duration::from_secs(until).clamp(MIN_WAIT, VALIDATE_EVERY)
        }
        None => VALIDATE_EVERY,
    }
}

/// what a look at the login came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fate {
    /// nothing to do.
    Fine,
    /// a new token is in hand (and kept).
    Renewed,
    /// the platform will not renew it: forgotten here, the person logs in again.
    Dropped,
    /// could not reach anyone: nothing is decided, try again later.
    Offline,
    /// a token with no refresh (pasted by hand, or from the environment): nothing can be done for it.
    Unmanaged,
}

/// one platform login, shared by the thread that sends with it and the one that watches it.
pub struct Source {
    platform: Platform,
    held: Mutex<Held>,
    /// one renewal at a time. the request is made holding this and NOT `held`, so reading the login
    /// (every send does) never waits on the network; whoever takes its turn looks again first, since the
    /// one before may have done the renewing.
    renewing: Mutex<()>,
    net: Arc<dyn Net>,
    store: Option<Box<dyn Store>>,
    gone: AtomicBool,
    /// counts the logins taken from the file (`take`): a thread holding a connection made with the old one
    /// looks at it and lets go.
    epoch: AtomicU64,
    /// when this copy last asked for a renewal because the clock said it was due: never twice within `MIN_WAIT`.
    last_try: Mutex<Option<std::time::Instant>>,
    /// where a thing worth saying goes (the sender's status line); set once at start.
    say: Mutex<Option<Sender<crate::twitch::Note>>>,
}

impl Source {
    pub fn new(
        platform: Platform,
        held: Held,
        net: Arc<dyn Net>,
        store: Option<Box<dyn Store>>,
    ) -> Arc<Source> {
        Arc::new(Source {
            platform,
            held: Mutex::new(held),
            renewing: Mutex::new(()),
            net,
            store,
            gone: AtomicBool::new(false),
            epoch: AtomicU64::new(0),
            last_try: Mutex::new(None),
            say: Mutex::new(None),
        })
    }

    /// a login on disk, renewed over the real network.
    pub fn standard(platform: Platform, held: Held) -> Arc<Source> {
        Source::new(
            platform,
            held,
            Arc::new(Live),
            FileStore::standard().map(|s| Box::new(s) as Box<dyn Store>),
        )
    }

    /// where this login's own news goes: a renewed token that could not be kept.
    pub fn speak_to(&self, say: Sender<crate::twitch::Note>) {
        *self.say.lock().unwrap_or_else(|e| e.into_inner()) = Some(say);
    }

    fn tell(&self, text: String) {
        let say = self.say.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(tx) = say.as_ref() {
            let _ = tx.send(crate::twitch::Note {
                channel: None,
                text,
                held: false,
                lock: None,
            });
        }
    }

    /// keep the renewed login over the one with token `old`. a renewal spends the old refresh token, so a
    /// write that fails is tried once more, and a second failure is said out loud: the next start would have
    /// nothing that works. the file is only written while it still holds `old`: a logout or another login
    /// made in another terminal meanwhile is respected, never written over.
    fn keep(&self, old: &str, h: &Held) -> Kept {
        let Some(s) = &self.store else {
            return Kept::Done;
        };
        let mut done = s.replace(self.platform, old, h);
        if done.is_err() {
            done = s.replace(self.platform, old, h);
        }
        match done {
            Ok(k) => k,
            Err(e) => {
                self.tell(trf(
                    "grant.not_saved",
                    &[("platform", self.platform.id()), ("reason", &e.to_string())],
                ));
                Kept::Done
            }
        }
    }

    /// the login is over here: nothing to send with, nothing to renew.
    fn drop_login(&self, h: &mut Held) -> Fate {
        h.refresh = None;
        self.gone.store(true, Ordering::SeqCst);
        Fate::Dropped
    }

    fn held(&self) -> std::sync::MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// the whole login as it is held right now.
    pub fn current(&self) -> Held {
        self.held().clone()
    }

    /// (name, token) to sign in with right now.
    pub fn creds(&self) -> (String, String) {
        let h = self.held();
        (h.user.clone(), h.access.clone())
    }

    pub fn user(&self) -> String {
        self.held().user.clone()
    }

    /// this login came from a pairing and can be renewed (it has a refresh token).
    pub fn managed(&self) -> bool {
        self.held().refresh.is_some()
    }

    /// the login came from `login` here (it has a renewal or a known end), not a pasted token or env var.
    /// a platform that sent no refresh token still counts: it just cannot be renewed, only logged in again.
    pub fn made_here(&self) -> bool {
        let h = self.held();
        h.refresh.is_some() || !h.expires.is_empty()
    }

    /// the login was dropped: there is nothing left to send with.
    pub fn is_gone(&self) -> bool {
        self.gone.load(Ordering::SeqCst)
    }

    pub fn platform(&self) -> Platform {
        self.platform
    }

    /// the token as twitch's own check reads it right now (renewed first when it is due): the token
    /// and who it is. None when the login is over here.
    #[cfg_attr(test, allow(dead_code))]
    pub fn look(&self, now: i64) -> Option<(String, Check)> {
        if self.ensure(now) == Fate::Dropped {
            return None;
        }
        let (_, token) = self.creds();
        let check = self.net.validate(&token);
        Some((token, check))
    }

    /// twitch's own look at `token` (who it is, the app it belongs to, the permissions it holds).
    pub fn validate(&self, token: &str) -> Check {
        self.net.validate(token)
    }

    /// renew when it is time (or the end is near). call before using the token.
    pub fn ensure(&self, now: i64) -> Fate {
        let looks = |h: &Held| {
            if h.refresh.is_none() {
                Some(Fate::Unmanaged)
            } else if !due(&h.expires, now) {
                Some(Fate::Fine)
            } else {
                None
            }
        };
        if let Some(f) = looks(&self.held()) {
            return f;
        }
        // a clock that runs ahead of the platform's makes every token look due: ask at most once a minute
        {
            let mut last = self.last_try.lock().unwrap_or_else(|e| e.into_inner());
            if last.is_some_and(|t| t.elapsed() < MIN_WAIT) {
                return Fate::Fine;
            }
            *last = Some(std::time::Instant::now());
        }
        let _turn = self.renewing.lock().unwrap_or_else(|e| e.into_inner());
        // the one before us may have renewed while we waited
        let now_held = self.held().clone();
        match looks(&now_held) {
            Some(f) => f,
            None => self.renew_held(now_held),
        }
    }

    /// the platform turned `used` down. renews once; a token that is no longer `used` was already renewed
    /// (by the watcher, or by another copy of the terminal), so there is nothing more to ask.
    pub fn refused(&self, used: &str) -> Fate {
        let looks = |h: &Held| {
            if h.refresh.is_none() {
                Some(Fate::Unmanaged)
            } else if h.access != used {
                Some(Fate::Renewed)
            } else {
                None
            }
        };
        if let Some(f) = looks(&self.held()) {
            return f;
        }
        let _turn = self.renewing.lock().unwrap_or_else(|e| e.into_inner());
        let now_held = self.held().clone();
        match looks(&now_held) {
            Some(f) => f,
            None => self.renew_held(now_held),
        }
    }

    /// renew the login `h` was read from, with no lock on the login held across the requests (only the
    /// renewal's own turn is), and put what came of it back. only a renewal changes the login, and the
    /// caller holds the turn, so what is written back is what this renewal made of it.
    /// a new login for the same person (one more permission): kept on disk, and used from the next call on.
    pub fn adopt(&self, h: Held) -> io::Result<()> {
        if let Some(s) = &self.store {
            s.save(self.platform, &h)?;
        }
        *self.held() = h;
        self.gone.store(false, Ordering::SeqCst);
        Ok(())
    }

    /// where this login's own news goes, for a thread started later on its behalf.
    pub fn voice(&self) -> Option<Sender<crate::twitch::Note>> {
        self.say.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// how many logins were taken from the file: a connection made at another count is out of date.
    pub fn epoch(&self) -> u64 {
        self.epoch.load(Ordering::SeqCst)
    }

    /// a login made in another terminal (the file already says so, so nothing is written): used from the
    /// next call on, and a connection made with the old one is told to start over. `renewed` = the same
    /// person's token renewed there: used from the next call on, no connection has to start over.
    pub fn take(&self, h: Held, renewed: bool) {
        *self.held() = h;
        self.gone.store(false, Ordering::SeqCst);
        if !renewed {
            self.epoch.fetch_add(1, Ordering::SeqCst);
        }
    }

    fn renew_held(&self, mut h: Held) -> Fate {
        let was = h.access.clone();
        let fate = self.renew(&mut h);
        let mut now = self.held();
        if now.access == was {
            *now = h;
        } else {
            // a login was taken from the file while the platform was asked: it stays, and stays signed in
            self.gone.store(false, Ordering::SeqCst);
        }
        fate
    }

    /// twitch's hourly check (and a renewal when the end is near). kick has no such check: its token is
    /// found out by a send, and `refused` takes it from there.
    pub fn check(&self, now: i64) -> Fate {
        match self.ensure(now) {
            Fate::Dropped => return Fate::Dropped,
            Fate::Unmanaged => return Fate::Unmanaged,
            _ => {}
        }
        let (_, token) = self.creds();
        match self.net.validate(&token) {
            Check::Valid { .. } => Fate::Fine,
            Check::Invalid => self.refused(&token),
            Check::Down => Fate::Offline,
        }
    }

    fn renew(&self, h: &mut Held) -> Fate {
        let Some(rt) = h.refresh.clone() else {
            return Fate::Unmanaged;
        };
        match self.net.refresh(self.platform, h.origin(), &rt) {
            Refreshed::Fresh {
                access,
                refresh,
                expires,
            } => {
                let mut next = h.clone();
                next.access = access;
                // a renewal that names no new refresh token keeps the one that worked
                if refresh.is_some() {
                    next.refresh = refresh;
                }
                next.expires = expires;
                match self.keep(&h.access, &next) {
                    Kept::Done => {
                        *h = next;
                        Fate::Renewed
                    }
                    // logged out in another terminal while this one renewed: stay logged out
                    Kept::LoggedOut => self.drop_login(h),
                    // another terminal logged in again (or renewed first): use what it stored
                    Kept::Other(other) => {
                        *h = other;
                        Fate::Renewed
                    }
                }
            }
            Refreshed::Refused => {
                // a refresh token is spent by using it: another copy of the terminal may have won the race
                let ended = match &self.store {
                    Some(s) => s.forget_if(self.platform, &h.access),
                    None => Ok(Kept::Done),
                };
                match ended {
                    Ok(Kept::Other(other)) => {
                        *h = other;
                        Fate::Renewed
                    }
                    _ => self.drop_login(h),
                }
            }
            Refreshed::Down => Fate::Offline,
        }
    }
}

/// the sentence for a login that ended.
pub fn log_in_again(p: Platform) -> String {
    trf("grant.log_in_again", &[("platform", p.id())])
}

/// twitch's hourly look at the login on its own thread: start now, then every hour (sooner when the token
/// ends sooner). a login that ends says so on `say` and the thread stops.
pub fn watch_twitch(src: Arc<Source>, say: Sender<crate::twitch::Note>) {
    if !src.managed() {
        return;
    }
    let at = src.epoch();
    std::thread::spawn(move || loop {
        // a login taken from the file has its own watcher
        if src.epoch() != at {
            return;
        }
        let now = crate::clock::now_secs() as i64;
        if src.check(now) == Fate::Dropped {
            let _ = say.send(crate::twitch::Note {
                channel: None,
                text: log_in_again(src.platform()),
                held: false,
                lock: None,
            });
            return;
        }
        let exp = src.held().expires.clone();
        std::thread::sleep(wait_for(&exp, crate::clock::now_secs() as i64));
    });
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::config;
    use std::sync::Mutex;

    /// scripted answers; every call is recorded (what was asked, never a secret in the name).
    #[derive(Default)]
    pub(crate) struct FakeNet {
        pub refreshes: Mutex<Vec<Refreshed>>,
        pub checks: Mutex<Vec<Check>>,
        pub revokes: Mutex<Vec<bool>>,
        pub kick_revokes: Mutex<Vec<bool>>,
        pub bases: Mutex<Vec<String>>,
        pub calls: Mutex<Vec<String>>,
    }

    impl Net for FakeNet {
        fn refresh(&self, p: Platform, base: &str, rt: &str) -> Refreshed {
            self.bases.lock().unwrap().push(base.to_string());
            self.calls
                .lock()
                .unwrap()
                .push(format!("refresh {} {rt}", p.id()));
            self.refreshes.lock().unwrap().remove(0)
        }
        fn validate(&self, token: &str) -> Check {
            self.calls.lock().unwrap().push(format!("validate {token}"));
            self.checks.lock().unwrap().remove(0)
        }
        fn revoke(&self, client_id: &str, token: &str) -> bool {
            self.calls
                .lock()
                .unwrap()
                .push(format!("revoke {client_id} {token}"));
            self.revokes.lock().unwrap().remove(0)
        }
        fn revoke_kick(&self, _: &str, token: &str, hint: &str) -> bool {
            self.calls
                .lock()
                .unwrap()
                .push(format!("revoke_kick {hint} {token}"));
            self.kick_revokes.lock().unwrap().remove(0)
        }
    }

    pub(crate) fn fresh(access: &str) -> Refreshed {
        Refreshed::Fresh {
            access: access.into(),
            refresh: Some(format!("{access}-r")),
            expires: "2026-12-12T00:00:00.000Z".into(),
        }
    }

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("hs-grant-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d.join("token")
    }

    const END: &str = "2026-12-11T20:00:00.000Z";

    fn end() -> i64 {
        hsauth::parse_iso(END).unwrap()
    }

    fn held(expires: &str) -> Held {
        Held {
            user: "amy".into(),
            access: "A1".into(),
            refresh: Some("R1".into()),
            expires: expires.into(),
            base: String::new(),
        }
    }

    fn src(p: &std::path::Path, h: Held, net: &Arc<FakeNet>) -> Arc<Source> {
        let store = FileStore(p.to_path_buf());
        store.save(Platform::Twitch, &h).unwrap();
        Source::new(Platform::Twitch, h, net.clone(), Some(Box::new(store)))
    }

    /// a platform whose answer to a renewal arrives after another terminal's login was taken.
    struct Late(Mutex<Option<Arc<Source>>>);

    impl Net for Late {
        fn refresh(&self, _: Platform, _: &str, _: &str) -> Refreshed {
            let src = self.0.lock().unwrap().take().unwrap();
            src.take(plain("bob", "B1"), false);
            Refreshed::Down
        }
        fn validate(&self, _: &str) -> Check {
            Check::Down
        }
        fn revoke(&self, _: &str, _: &str) -> bool {
            false
        }
        fn revoke_kick(&self, _: &str, _: &str, _: &str) -> bool {
            false
        }
    }

    #[test]
    fn a_login_taken_from_the_file_while_a_renewal_is_out_is_not_written_over() {
        let net = Arc::new(Late(Mutex::new(None)));
        let s = Source::new(Platform::Twitch, held(END), net.clone(), None);
        *net.0.lock().unwrap() = Some(s.clone());
        assert_eq!(s.ensure(end()), Fate::Offline);
        assert_eq!(s.creds(), ("bob".to_string(), "B1".to_string()));
        assert_eq!(s.epoch(), 1);
    }

    #[test]
    fn taking_a_login_brings_back_one_that_ended_and_a_renewal_does_not_start_a_connection_over() {
        let net = Arc::new(FakeNet::default());
        net.refreshes.lock().unwrap().push(Refreshed::Refused);
        let s = Source::new(Platform::Twitch, held(END), net, None);
        assert_eq!(s.ensure(end()), Fate::Dropped);
        assert!(s.is_gone());
        s.take(plain("amy", "A9"), false);
        assert!(!s.is_gone());
        assert_eq!((s.creds().1, s.epoch()), ("A9".to_string(), 1));
        s.take(plain("amy", "A10"), true);
        assert_eq!((s.creds().1, s.epoch()), ("A10".to_string(), 1));
    }

    #[test]
    fn renewing_is_due_ten_minutes_before_the_end_and_never_for_an_unknown_end() {
        let e = end();
        assert!(!due(END, e - 601));
        assert!(due(END, e - 600));
        assert!(due(END, e - 5));
        assert!(due(END, e + 3600), "an ended token is overdue");
        assert!(!due("", e), "no end known: a refusal will say");
        assert!(!due("soon", e));
    }

    #[test]
    fn the_watcher_looks_hourly_and_sooner_only_when_the_end_is_sooner() {
        let e = end();
        assert_eq!(wait_for(END, e - 86_400), VALIDATE_EVERY);
        assert_eq!(wait_for(END, e - 600 - 1800), Duration::from_secs(1800));
        assert_eq!(wait_for(END, e - 10), MIN_WAIT, "never a tight loop");
        assert_eq!(wait_for(END, e + 99), MIN_WAIT);
        assert_eq!(wait_for("", e), VALIDATE_EVERY);
    }

    #[test]
    fn a_grant_is_read_off_the_pairing_poll() {
        let v = json!({"status":"grant","grant":{
            "platform":"twitch","access_token":"AT","refresh_token":"RT",
            "expires_at":"2026-12-11T20:00:00.000Z","login":"AmyTV","user_id":"123"}});
        let Wait::Granted(g) = parse_poll(Platform::Twitch, 200, &v, "https://h.test", 0) else {
            panic!("a grant")
        };
        assert_eq!(g.platform, Platform::Twitch);
        assert_eq!(g.user_id, "123");
        assert_eq!(
            g.held.user, "amytv",
            "the login is lower case, as chat names are"
        );
        assert_eq!(g.held.access, "AT");
        assert_eq!(g.held.refresh.as_deref(), Some("RT"));
        assert_eq!(g.held.expires, END);
        assert_eq!(g.held.base, "https://h.test", "the server that issued it");
        assert!(!format!("{g:?}").contains("AT\""), "a token never prints");
        assert!(!format!("{g:?}").contains("RT\""));
    }

    #[test]
    fn every_other_poll_answer_means_what_it_says() {
        let b = "https://h.test";
        let w = |st, v: Value| parse_poll(Platform::Twitch, st, &v, b, 0);
        assert_eq!(w(200, json!({"status":"pending"})), Wait::Pending);
        assert_eq!(w(429, json!({"error_code":"slow_down"})), Wait::SlowDown);
        assert_eq!(
            w(410, json!({"error_code":"expired"})),
            Wait::Failed(tr("hsauth.err_code_expired").into())
        );
        // the grant is for the platform that was asked for, and a plain heatsync login is not it
        let kick = json!({"status":"grant","grant":{"platform":"kick","access_token":"AT"}});
        assert!(matches!(w(200, kick), Wait::Failed(_)));
        let plain = json!({"status":"approved","token":"hscli_x"});
        assert!(matches!(w(200, plain), Wait::Failed(_)));
        for bad in [
            json!({"status":"grant"}),
            json!({"status":"grant","grant":{"platform":"twitch"}}),
            json!({"status":"grant","grant":{"platform":"twitch","access_token":"a b"}}),
            json!({"status":"grant","grant":{"platform":"twitch","access_token":"x\ny"}}),
        ] {
            assert!(matches!(w(200, bad), Wait::Failed(_)));
        }
        assert!(matches!(w(500, json!({})), Wait::Failed(_)));
    }

    #[test]
    fn a_grant_with_no_refresh_or_end_is_still_a_login() {
        let v =
            json!({"status":"grant","grant":{"platform":"kick","access_token":"AT","login":"bob"}});
        let Wait::Granted(g) = parse_poll(Platform::Kick, 200, &v, "https://h.test", 0) else {
            panic!("a grant")
        };
        assert_eq!((g.held.refresh, g.held.expires.as_str()), (None, ""));
    }

    #[test]
    fn the_poll_asks_with_the_device_code_and_nothing_else() {
        let f = hsauth::testkit::Fake::new(vec![Ok((200, json!({"status":"pending"})))]);
        assert_eq!(
            poll(&*f, "https://h.test", "DEV", Platform::Kick),
            Wait::Pending
        );
        let seen = f.seen.lock().unwrap();
        assert_eq!(seen[0].1, "https://h.test/api/cli/pair/poll");
        assert_eq!(seen[0].2, None, "no heatsync login rides along");
        assert_eq!(seen[0].3, Some(json!({"device_code":"DEV"})));
    }

    #[test]
    fn a_renewal_answer_is_fresh_refused_or_nothing_decided() {
        let ok = json!({"access_token":"N","refresh_token":"NR","expires_at":END});
        assert_eq!(
            parse_refresh(200, &ok, 0),
            Refreshed::Fresh {
                access: "N".into(),
                refresh: Some("NR".into()),
                expires: END.into()
            }
        );
        assert_eq!(
            parse_refresh(401, &json!({"error_code":"refresh_refused"}), 0),
            Refreshed::Refused
        );
        for (st, v) in [
            (401, json!({})),
            (401, json!({"error_code":"something_else"})),
            (500, json!({})),
            (429, json!({})),
            (200, json!({})),
            (200, json!({"access_token":"a b"})),
        ] {
            assert_eq!(parse_refresh(st, &v, 0), Refreshed::Down, "{st} {v}");
        }
    }

    #[test]
    fn the_request_for_a_renewal_names_the_platform_and_the_refresh_token_only() {
        let f = hsauth::testkit::Fake::new(vec![
            Ok((200, json!({"access_token":"N","refresh_token":"NR"}))),
            Ok((401, json!({"error_code":"refresh_refused"}))),
            Err("offline".into()),
        ]);
        let go = || ask_refresh(&*f, "https://h.test", Platform::Kick, "RT");
        assert!(matches!(go(), Refreshed::Fresh { .. }));
        assert_eq!(go(), Refreshed::Refused);
        assert_eq!(go(), Refreshed::Down);
        let seen = f.seen.lock().unwrap();
        assert_eq!(seen[0].0, "POST");
        assert_eq!(seen[0].1, "https://h.test/api/cli/platform/refresh");
        assert_eq!(
            seen[0].2, None,
            "no bearer: the refresh token is the credential"
        );
        assert_eq!(
            seen[0].3,
            Some(json!({"platform":"kick","refresh_token":"RT"}))
        );
    }

    #[test]
    fn a_login_near_its_end_is_renewed_before_it_is_used_and_kept() {
        let p = dir("ensure");
        let net = Arc::new(FakeNet::default());
        net.refreshes.lock().unwrap().push(fresh("A2"));
        let s = src(&p, held(END), &net);
        assert_eq!(s.ensure(end() - 100), Fate::Renewed);
        assert_eq!(s.creds(), ("amy".into(), "A2".into()));
        assert_eq!(*net.calls.lock().unwrap(), vec!["refresh twitch R1"]);
        let f = FileStore(p.clone()).load(Platform::Twitch).unwrap();
        assert_eq!(
            (f.access.as_str(), f.refresh.as_deref()),
            ("A2", Some("A2-r"))
        );
        assert_eq!(f.expires, "2026-12-12T00:00:00.000Z");
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }

    /// a store whose first `fails` writes fail, then writes land in `FileStore`.
    struct Flaky {
        fails: Mutex<u32>,
        inner: FileStore,
    }

    impl Store for Flaky {
        fn save(&self, p: Platform, h: &Held) -> io::Result<()> {
            let mut n = self.fails.lock().unwrap();
            if *n > 0 {
                *n -= 1;
                return Err(io::Error::from(io::ErrorKind::PermissionDenied));
            }
            self.inner.save(p, h)
        }
        fn replace(&self, p: Platform, old: &str, h: &Held) -> io::Result<Kept> {
            let mut n = self.fails.lock().unwrap();
            if *n > 0 {
                *n -= 1;
                return Err(io::Error::from(io::ErrorKind::PermissionDenied));
            }
            self.inner.replace(p, old, h)
        }
        fn forget_if(&self, p: Platform, old: &str) -> io::Result<Kept> {
            self.inner.forget_if(p, old)
        }
        fn load(&self, p: Platform) -> Option<Held> {
            self.inner.load(p)
        }
        fn forget(&self, p: Platform) -> io::Result<()> {
            self.inner.forget(p)
        }
    }

    fn flaky(
        name: &str,
        fails: u32,
    ) -> (
        PathBuf,
        Arc<Source>,
        std::sync::mpsc::Receiver<crate::twitch::Note>,
    ) {
        let p = dir(name);
        let net = Arc::new(FakeNet::default());
        net.refreshes.lock().unwrap().push(Refreshed::Fresh {
            access: "A2".into(),
            refresh: Some("R2".into()),
            expires: "2026-12-12T00:00:00.000Z".into(),
        });
        FileStore(p.clone())
            .save(Platform::Twitch, &held(END))
            .unwrap();
        let store = Flaky {
            fails: Mutex::new(fails),
            inner: FileStore(p.clone()),
        };
        let s = Source::new(Platform::Twitch, held(END), net, Some(Box::new(store)));
        let (tx, rx) = std::sync::mpsc::channel();
        s.speak_to(tx);
        (p, s, rx)
    }

    #[test]
    fn a_save_that_fails_once_is_tried_again_and_nothing_is_said() {
        let (p, s, rx) = flaky("save-once", 1);
        assert_eq!(s.ensure(end() - 100), Fate::Renewed);
        assert!(rx.try_recv().is_err(), "the second write landed");
        let f = FileStore(p.clone()).load(Platform::Twitch).unwrap();
        assert_eq!(f.refresh.as_deref(), Some("R2"));
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }

    #[test]
    fn a_save_that_fails_twice_says_so_once_in_plain_words() {
        let (p, s, rx) = flaky("save-twice", 2);
        assert_eq!(s.ensure(end() - 100), Fate::Renewed);
        let n = rx.try_recv().expect("a line about the lost save");
        assert_eq!(n.channel, None);
        assert!(!n.held);
        assert!(n.text.contains("twitch"), "{}", n.text);
        assert!(
            n.text.contains("Permission denied") || n.text.contains("permission denied"),
            "{}",
            n.text
        );
        assert!(rx.try_recv().is_err(), "one line, not a stream");
        // this run still works with the renewed token
        assert_eq!(s.creds().1, "A2");
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }

    #[test]
    fn a_login_with_time_left_is_not_asked_about() {
        let p = dir("early");
        let net = Arc::new(FakeNet::default());
        let s = src(&p, held(END), &net);
        assert_eq!(s.ensure(end() - 7200), Fate::Fine);
        assert!(net.calls.lock().unwrap().is_empty());
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }

    #[test]
    fn a_pasted_token_is_left_alone_whatever_happens() {
        let net = Arc::new(FakeNet::default());
        let s = Source::new(Platform::Twitch, plain("amy", "PASTED"), net.clone(), None);
        assert!(!s.managed());
        assert_eq!(s.ensure(i64::MAX / 2), Fate::Unmanaged);
        assert_eq!(s.refused("PASTED"), Fate::Unmanaged);
        assert_eq!(s.check(0), Fate::Unmanaged);
        assert!(
            net.calls.lock().unwrap().is_empty(),
            "no call is made for it"
        );
        assert!(!s.is_gone());
    }

    #[test]
    fn a_refusal_renews_once_and_a_second_look_at_the_old_token_asks_nothing() {
        let p = dir("refused");
        let net = Arc::new(FakeNet::default());
        net.refreshes.lock().unwrap().push(fresh("A2"));
        let s = src(&p, held(""), &net);
        assert_eq!(s.refused("A1"), Fate::Renewed);
        // the connection that was refused with A1 and the watcher both ask: only one renewal happens
        assert_eq!(s.refused("A1"), Fate::Renewed);
        assert_eq!(net.calls.lock().unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }

    #[test]
    fn a_platform_that_refuses_the_renewal_ends_the_login_and_the_file_forgets_it() {
        let p = dir("drop");
        std::fs::write(&p, "admin_token=ADM\n").unwrap();
        let net = Arc::new(FakeNet::default());
        net.refreshes.lock().unwrap().push(Refreshed::Refused);
        let s = src(&p, held(""), &net);
        assert_eq!(s.refused("A1"), Fate::Dropped);
        assert!(s.is_gone() && !s.managed());
        let text = std::fs::read_to_string(&p).unwrap();
        assert_eq!(
            text, "admin_token=ADM\n",
            "only this login goes, the rest stays"
        );
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }

    #[test]
    fn another_copy_that_renewed_first_is_taken_up_instead_of_dropping_the_login() {
        let p = dir("race");
        let net = Arc::new(FakeNet::default());
        net.refreshes.lock().unwrap().push(Refreshed::Refused);
        let s = src(&p, held(""), &net);
        // the other terminal won: the file now holds a newer pair
        FileStore(p.clone())
            .save(
                Platform::Twitch,
                &Held {
                    access: "A9".into(),
                    refresh: Some("R9".into()),
                    ..held("")
                },
            )
            .unwrap();
        assert_eq!(s.refused("A1"), Fate::Renewed);
        assert_eq!(s.creds().1, "A9");
        assert!(!s.is_gone());
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }

    #[test]
    fn a_renewal_never_brings_back_a_login_that_was_logged_out_meanwhile() {
        let p = dir("m1-out");
        std::fs::write(&p, "admin_token=ADM\n").unwrap();
        let net = Arc::new(FakeNet::default());
        net.refreshes.lock().unwrap().push(fresh("A2"));
        // this terminal still holds the login; another one logged out (the keys are gone from the file)
        let s = Source::new(
            Platform::Twitch,
            held(END),
            net,
            Some(Box::new(FileStore(p.clone()))),
        );
        let (tx, rx) = std::sync::mpsc::channel();
        s.speak_to(tx);
        assert_eq!(s.ensure(end() - 100), Fate::Dropped);
        assert!(s.is_gone() && !s.managed(), "the login here is dropped");
        assert_eq!(
            std::fs::read_to_string(&p).unwrap(),
            "admin_token=ADM\n",
            "the file is not written over the logout"
        );
        assert!(
            rx.try_recv().is_err(),
            "the sender says it, once, on Dropped"
        );
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }

    #[test]
    fn a_renewal_never_writes_over_another_login_made_meanwhile_and_adopts_it() {
        let p = dir("m1-other");
        let net = Arc::new(FakeNet::default());
        net.refreshes.lock().unwrap().push(fresh("A2"));
        let s = src(&p, held(END), &net);
        // another terminal switched account
        let theirs = Held {
            user: "bob".into(),
            access: "B1".into(),
            refresh: Some("BR1".into()),
            expires: END.into(),
            base: String::new(),
        };
        FileStore(p.clone())
            .save(Platform::Twitch, &theirs)
            .unwrap();
        assert_eq!(s.ensure(end() - 100), Fate::Renewed);
        assert_eq!(s.creds(), ("bob".into(), "B1".into()), "this one adopts it");
        assert_eq!(FileStore(p.clone()).load(Platform::Twitch), Some(theirs));
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }

    #[test]
    fn a_refusal_over_a_logout_or_a_switch_forgets_nothing_it_does_not_own() {
        let p = dir("m1-refused");
        let net = Arc::new(FakeNet::default());
        net.refreshes.lock().unwrap().push(Refreshed::Refused);
        let s = src(&p, held(""), &net);
        let theirs = Held {
            user: "bob".into(),
            access: "B1".into(),
            refresh: None,
            expires: String::new(),
            base: String::new(),
        };
        FileStore(p.clone())
            .save(Platform::Twitch, &theirs)
            .unwrap();
        assert_eq!(
            s.refused("A1"),
            Fate::Renewed,
            "a pasted token is theirs now"
        );
        assert_eq!(s.creds().1, "B1");
        assert_eq!(
            FileStore(p.clone()).load(Platform::Twitch),
            Some(theirs.clone())
        );
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }

    #[test]
    fn no_answer_decides_nothing_and_keeps_the_login() {
        let p = dir("offline");
        let net = Arc::new(FakeNet::default());
        net.refreshes.lock().unwrap().push(Refreshed::Down);
        let s = src(&p, held(""), &net);
        assert_eq!(s.refused("A1"), Fate::Offline);
        assert!(!s.is_gone() && s.managed());
        assert!(FileStore(p.clone()).load(Platform::Twitch).is_some());
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }

    #[test]
    fn the_hourly_check_renews_a_token_twitch_no_longer_knows() {
        let p = dir("check");
        let net = Arc::new(FakeNet::default());
        net.checks.lock().unwrap().push(Check::Invalid);
        net.refreshes.lock().unwrap().push(fresh("A2"));
        let s = src(&p, held(END), &net);
        assert_eq!(s.check(end() - 86_400), Fate::Renewed);
        assert_eq!(
            *net.calls.lock().unwrap(),
            vec!["validate A1", "refresh twitch R1"]
        );
        // a valid token, and a check that could not be made, change nothing
        net.checks.lock().unwrap().push(Check::Valid {
            login: "amy".into(),
            client_id: "C".into(),
            user_id: String::new(),
            scopes: Vec::new(),
        });
        assert_eq!(s.check(end() - 86_400), Fate::Fine);
        net.checks.lock().unwrap().push(Check::Down);
        assert_eq!(s.check(end() - 86_400), Fate::Offline);
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }

    #[test]
    fn the_hourly_check_that_ends_the_login_says_dropped() {
        let p = dir("checkdrop");
        let net = Arc::new(FakeNet::default());
        net.checks.lock().unwrap().push(Check::Invalid);
        net.refreshes.lock().unwrap().push(Refreshed::Refused);
        let s = src(&p, held(END), &net);
        assert_eq!(s.check(end() - 86_400), Fate::Dropped);
        assert_eq!(
            log_in_again(Platform::Twitch),
            "your twitch login ended — log in again: heatsync-tui login twitch"
        );
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }

    #[test]
    fn a_login_is_revoked_at_twitch_by_the_client_id_twitch_names() {
        let net = FakeNet::default();
        net.checks.lock().unwrap().push(Check::Valid {
            login: "amy".into(),
            client_id: "CID".into(),
            user_id: String::new(),
            scopes: Vec::new(),
        });
        net.revokes.lock().unwrap().push(true);
        let pasted = Held {
            refresh: None,
            ..held(END)
        };
        assert!(revoke_twitch(&net, &pasted));
        assert_eq!(
            *net.calls.lock().unwrap(),
            vec!["validate A1", "revoke CID A1"]
        );
        // a token twitch no longer knows has nothing to revoke
        net.checks.lock().unwrap().push(Check::Invalid);
        assert!(!revoke_twitch(&net, &pasted));
        net.checks.lock().unwrap().push(Check::Down);
        assert!(!revoke_twitch(&net, &pasted));
        assert_eq!(
            net.calls.lock().unwrap().len(),
            4,
            "no revoke without a client id"
        );
    }

    fn cid() -> Check {
        Check::Valid {
            login: "amy".into(),
            client_id: "CID".into(),
            user_id: String::new(),
            scopes: Vec::new(),
        }
    }

    #[test]
    fn a_login_made_here_is_renewed_and_the_fresh_token_is_the_one_ended() {
        // the access token in hand ran out hours ago: twitch would call it invalid and nothing would be ended
        let net = FakeNet::default();
        net.refreshes.lock().unwrap().push(fresh("A2"));
        net.checks.lock().unwrap().push(cid());
        net.revokes.lock().unwrap().push(true);
        assert!(revoke_twitch(&net, &held(END)));
        assert_eq!(
            *net.calls.lock().unwrap(),
            vec!["refresh twitch R1", "validate A2", "revoke CID A2"]
        );
    }

    #[test]
    fn a_login_twitch_will_not_renew_is_already_over() {
        let net = FakeNet::default();
        net.refreshes.lock().unwrap().push(Refreshed::Refused);
        assert!(revoke_twitch(&net, &held(END)));
        assert_eq!(*net.calls.lock().unwrap(), vec!["refresh twitch R1"]);
    }

    #[test]
    fn a_login_that_could_not_be_renewed_is_not_called_ended() {
        // heatsync did not answer: the old token is ended if it still can be, but the person is told where to finish
        let net = FakeNet::default();
        net.refreshes.lock().unwrap().push(Refreshed::Down);
        net.checks.lock().unwrap().push(cid());
        net.revokes.lock().unwrap().push(true);
        assert!(!revoke_twitch(&net, &held(END)));
        assert_eq!(
            *net.calls.lock().unwrap(),
            vec!["refresh twitch R1", "validate A1", "revoke CID A1"]
        );
        // renewed, but twitch did not take the revoke
        let net = FakeNet::default();
        net.refreshes.lock().unwrap().push(fresh("A2"));
        net.checks.lock().unwrap().push(cid());
        net.revokes.lock().unwrap().push(false);
        assert!(!revoke_twitch(&net, &held(END)));
    }

    #[test]
    fn a_token_ends_expires_in_seconds_after_the_answer_arrived_whatever_the_clock_says() {
        // this machine's clock is two hours ahead of the platform's: expires_at looks ended already
        let now = end() + 7200;
        let both = json!({"access_token":"N","expires_at":END,"expires_in":3600});
        let Refreshed::Fresh { expires, .. } = parse_refresh(200, &both, now) else {
            panic!("fresh")
        };
        assert!(!due(&expires, now), "an hour from when it came: {expires}");
        assert!(
            due(&expires, now + 3600 - 599),
            "and due ten minutes before that"
        );
        assert_eq!(hsauth::parse_iso(&expires), Some(now + 3600));
        // no expires_in (an older server): the server's own end stands
        let old = json!({"access_token":"N","expires_at":END});
        let Refreshed::Fresh { expires, .. } = parse_refresh(200, &old, now) else {
            panic!("fresh")
        };
        assert_eq!(expires, END);
        // a nonsense expires_in is no expires_in
        for bad in [json!(0), json!(-5), json!("3600"), json!(1e12), json!(null)] {
            let v = json!({"access_token":"N","expires_at":END,"expires_in":bad});
            let Refreshed::Fresh { expires, .. } = parse_refresh(200, &v, now) else {
                panic!("fresh")
            };
            assert_eq!(expires, END, "{bad}");
        }
        // the grant is counted the same way
        let g = json!({"status":"grant","grant":{"platform":"twitch","access_token":"AT",
            "expires_at":END,"expires_in":14400}});
        let Wait::Granted(g) = parse_poll(Platform::Twitch, 200, &g, "https://h.test", now) else {
            panic!("a grant")
        };
        assert_eq!(hsauth::parse_iso(&g.held.expires), Some(now + 14400));
    }

    #[test]
    fn a_clock_that_runs_ahead_renews_once_a_minute_not_on_every_send() {
        let p = dir("l6-gate");
        let net = Arc::new(FakeNet::default());
        // the platform keeps answering with an end this machine's clock thinks is past
        for n in 2..6 {
            net.refreshes.lock().unwrap().push(fresh(&format!("A{n}")));
        }
        let s = src(&p, held(END), &net);
        let ahead = end() + 7200;
        assert_eq!(s.ensure(ahead), Fate::Renewed);
        for _ in 0..20 {
            assert_eq!(s.ensure(ahead), Fate::Fine, "not again inside the minute");
        }
        assert_eq!(net.calls.lock().unwrap().len(), 1);
        // a platform that turned the token down is still renewed at once
        assert_eq!(s.refused("A2"), Fate::Renewed);
        assert_eq!(net.calls.lock().unwrap().len(), 2);
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }

    #[test]
    fn a_renewal_goes_to_the_server_that_issued_the_login_whatever_the_environment_says() {
        let p = dir("l1");
        let net = Arc::new(FakeNet::default());
        net.refreshes.lock().unwrap().push(fresh("A2"));
        net.refreshes.lock().unwrap().push(fresh("A3"));
        let dev = Held {
            base: "http://localhost:3000".into(),
            ..held(END)
        };
        let s = src(&p, dev, &net);
        assert_eq!(s.ensure(end() - 100), Fate::Renewed);
        // a login saved before the address was kept has none: heatsync.org
        let old = src(&dir("l1-old"), held(END), &net);
        assert_eq!(old.ensure(end() - 100), Fate::Renewed);
        assert_eq!(
            *net.bases.lock().unwrap(),
            vec!["http://localhost:3000", "https://heatsync.org"]
        );
        // and the address stays with the login across a renewal
        let f = FileStore(p.clone()).load(Platform::Twitch).unwrap();
        assert_eq!(f.base, "http://localhost:3000");
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }

    #[test]
    fn an_address_that_is_not_one_a_person_could_type_never_gets_a_refresh_token() {
        for bad in [
            "http://evil.example",
            "ftp://x",
            "https://u@evil.example",
            "",
        ] {
            assert_eq!(
                Live.refresh(Platform::Twitch, bad, "RT"),
                Refreshed::Down,
                "{bad:?}"
            );
        }
    }

    #[test]
    fn the_address_is_kept_in_the_file_and_a_file_without_one_means_heatsync_org() {
        let p = dir("l1-file");
        let st = FileStore(p.clone());
        let h = Held {
            base: "https://staging.example".into(),
            ..held(END)
        };
        st.save(Platform::Kick, &h).unwrap();
        let text = std::fs::read_to_string(&p).unwrap();
        assert!(
            text.contains("kick_base=https://staging.example\n"),
            "{text}"
        );
        assert_eq!(st.load(Platform::Kick), Some(h));
        std::fs::write(&p, "twitch_user=amy\ntwitch_oauth=A1\ntwitch_refresh=R1\n").unwrap();
        let old = st.load(Platform::Twitch).unwrap();
        assert_eq!(old.base, "");
        assert_eq!(old.origin(), "https://heatsync.org");
        // a login with no address writes no line for it
        st.save(Platform::Twitch, &held(END)).unwrap();
        assert!(!std::fs::read_to_string(&p).unwrap().contains("twitch_base"));
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }

    #[test]
    fn a_kick_login_is_ended_by_its_refresh_token_or_the_only_token_it_has() {
        let net = FakeNet::default();
        net.kick_revokes.lock().unwrap().extend([true, false, true]);
        assert!(revoke_kick(&net, &held(END)));
        assert!(!revoke_kick(&net, &held(END)));
        assert!(revoke_kick(&net, &plain("amy", "A1")));
        assert_eq!(
            *net.calls.lock().unwrap(),
            vec![
                "revoke_kick refresh_token R1",
                "revoke_kick refresh_token R1",
                "revoke_kick access_token A1"
            ]
        );
    }

    // kick's own revoke wants the app's secret, so the ask goes to heatsync and never to id.kick.com
    #[test]
    fn the_kick_revoke_is_asked_of_heatsync_once_and_only_a_clear_yes_counts() {
        let f = hsauth::testkit::Fake::new(vec![
            Ok((200, json!({"revoked": true}))),
            Ok((200, json!({}))),
            Ok((404, json!({}))),
            Ok((429, json!({}))),
            Ok((502, json!({"error_code": "upstream"}))),
            Err("timed out".into()),
        ]);
        let go = || ask_revoke_kick(&*f, "https://h.test", "RT", "refresh_token");
        assert!(go());
        for _ in 0..5 {
            assert!(!go());
        }
        let seen = f.seen.lock().unwrap();
        assert_eq!(seen.len(), 6, "no second try");
        for ask in seen.iter() {
            assert_eq!(ask.0, "POST");
            assert_eq!(ask.1, "https://h.test/api/cli/platform/revoke");
            assert_eq!(ask.2, None, "no heatsync login rides along");
            assert_eq!(
                ask.3,
                Some(json!({"platform":"kick","token":"RT","token_type_hint":"refresh_token"}))
            );
        }
        // the path is spelled through ../src so the i18n key scan doesn't read `grant.rs` as a key
        assert!(!include_str!("../src/grant.rs").contains(concat!("id.kick", ".com/oauth")));
    }

    #[test]
    fn the_file_store_round_trips_and_forgets_one_platform_only() {
        let p = dir("store");
        let st = FileStore(p.clone());
        let tw = held(END);
        let kick = Held {
            user: "bob".into(),
            access: "K1".into(),
            refresh: None,
            expires: String::new(),
            base: String::new(),
        };
        st.save(Platform::Twitch, &tw).unwrap();
        st.save(Platform::Kick, &kick).unwrap();
        assert_eq!(st.load(Platform::Twitch), Some(tw));
        assert_eq!(st.load(Platform::Kick), Some(kick));
        st.forget(Platform::Twitch).unwrap();
        assert_eq!(st.load(Platform::Twitch), None);
        assert!(st.load(Platform::Kick).is_some(), "the other login stays");
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }

    #[test]
    fn a_login_made_here_is_kept_up_and_a_pasted_token_is_used_as_it_is() {
        let a = config::auth_of(
            &[
                ("twitch_user", "amy"),
                ("twitch_oauth", "T"),
                ("twitch_refresh", "R"),
                ("twitch_expires", END),
                ("kick_token", "K"),
            ]
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
            [None, None, None, None],
        );
        let tw = twitch_of(&a).unwrap();
        assert!(tw.managed());
        assert_eq!(tw.creds(), ("amy".into(), "T".into()));
        let kick = kick_of(&a).unwrap();
        assert!(!kick.managed(), "no refresh token, nothing to keep up");
        assert!(!kick.made_here(), "a pasted token is not a login made here");
        assert!(tw.made_here());
        assert_eq!(kick.creds(), (String::new(), "K".into()));
        // twitch needs both a name and a token
        let none = config::auth_of(&Default::default(), [None, Some("T".into()), None, None]);
        assert!(twitch_of(&none).is_none() && kick_of(&none).is_none());
    }

    #[test]
    fn a_token_never_shows_in_debug() {
        let h = format!("{:?}", held(END));
        assert!(!h.contains("A1") && !h.contains("R1"), "{h}");
        assert!(h.contains("REDACTED") && h.contains("amy"));
    }
    /// a net whose renewal waits for the test to let it finish: what the login does while one is out.
    struct SlowNet {
        in_flight: Mutex<std::sync::mpsc::Sender<()>>,
        release: Mutex<std::sync::mpsc::Receiver<()>>,
        asked: Mutex<u32>,
    }

    impl Net for SlowNet {
        fn refresh(&self, _: Platform, _: &str, _: &str) -> Refreshed {
            *self.asked.lock().unwrap() += 1;
            let _ = self.in_flight.lock().unwrap().send(());
            let _ = self
                .release
                .lock()
                .unwrap()
                .recv_timeout(Duration::from_secs(5));
            fresh("A2")
        }
        fn validate(&self, _: &str) -> Check {
            Check::Down
        }
        fn revoke(&self, _: &str, _: &str) -> bool {
            false
        }
        fn revoke_kick(&self, _: &str, _: &str, _: &str) -> bool {
            false
        }
    }

    #[test]
    fn reading_the_login_never_waits_on_a_renewal_and_a_renewal_is_asked_once() {
        let (in_tx, in_rx) = std::sync::mpsc::channel();
        let (go_tx, go_rx) = std::sync::mpsc::channel();
        let net = Arc::new(SlowNet {
            in_flight: Mutex::new(in_tx),
            release: Mutex::new(go_rx),
            asked: Mutex::new(0),
        });
        let s = Source::new(Platform::Twitch, held(END), net.clone(), None);
        let late = end() + 1;
        let (a, b) = (s.clone(), s.clone());
        let first = std::thread::spawn(move || a.ensure(late));
        in_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("the renewal is out");
        // a second thread is refused with the same token while the renewal is still out
        let second = std::thread::spawn(move || b.refused("A1"));
        // the login reads at once, from any thread, while the request is out
        let (read_tx, read_rx) = std::sync::mpsc::channel();
        let r = s.clone();
        std::thread::spawn(move || {
            let _ = read_tx.send((r.creds(), r.user(), r.managed(), r.made_here()));
        });
        let read = read_rx.recv_timeout(Duration::from_millis(500));
        let _ = go_tx.send(());
        let read = read.expect("the login is readable while a renewal is out");
        assert_eq!(
            read.0,
            ("amy".to_string(), "A1".to_string()),
            "the old token until the new one lands"
        );
        assert!(read.2 && read.3);
        assert_eq!(first.join().unwrap(), Fate::Renewed);
        assert_eq!(
            second.join().unwrap(),
            Fate::Renewed,
            "it found the renewal done"
        );
        assert_eq!(*net.asked.lock().unwrap(), 1, "one renewal for two askers");
        assert_eq!(s.creds().1, "A2");
    }
}
