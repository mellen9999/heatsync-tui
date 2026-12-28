//! mod actions with no heatsync account: ban, timeout, unban and delete a line, straight from this machine to
//! twitch's helix and kick's public api with the login `heatsync-tui login twitch|kick` made. nothing goes through
//! heatsync (no /api/cli/mod, no account); twitch and kick decide who may moderate, this only asks.
//!
//! a login made here holds the mod scopes already (`union.rs`). one made before holds chat only: its first mod action
//! finds them missing, before any mod call is made, and asks once for every permission the terminal uses
//! ([`act_asking`]); after the yes the action runs. "not a mod" is the platform's own answer, said as it is.

use std::sync::mpsc::Sender;
use std::sync::Arc;

use heatsync_core::i18n::{tr, trf};
use heatsync_core::Platform;
use serde_json::{json, Value};

use crate::clock;
use crate::grant::{self, Check, Fate, Source};
use crate::hsauth::{self, ModAction, Outcome};
use crate::http::urlencode;
use crate::union;

const HELIX: &str = "https://api.twitch.tv/helix";
const KICK: &str = "https://api.kick.com/public/v1";
const KICK_INTROSPECT: &str = "https://id.kick.com/oauth/token/introspect";
/// twitch's longest timeout (two weeks) and kick's (seven days, in minutes).
const TWITCH_MAX_SECS: u32 = 14 * 24 * 3600;
const KICK_MAX_MINUTES: u32 = 10_080;

/// the scope each action is refused without: twitch's own names.
fn needs(action: &ModAction) -> &'static str {
    match action {
        ModAction::Delete => "moderator:manage:chat_messages",
        _ => "moderator:manage:banned_users",
    }
}

// ---- the platform's side ----------------------------------------------------

/// what a platform answered: its status and, when it sent json, the body.
#[derive(Debug, Clone)]
pub struct Reply {
    pub status: u16,
    pub body: Value,
}

/// the outside world, so the actions can be tested against a fake platform with nothing real touched.
/// `client_id` rides along for helix (twitch wants it beside the token); kick takes only the token.
pub trait Api: Send + Sync {
    fn call(
        &self,
        method: &str,
        url: &str,
        token: &str,
        client_id: Option<&str>,
        body: Option<&Value>,
    ) -> Result<Reply, String>;
}

pub struct Live;

impl Api for Live {
    fn call(
        &self,
        method: &str,
        url: &str,
        token: &str,
        client_id: Option<&str>,
        body: Option<&Value>,
    ) -> Result<Reply, String> {
        let agent = grant::agent();
        let auth = format!("Bearer {token}");
        let sent = match (method, body) {
            ("PATCH" | "PUT", Some(b)) => {
                let mut r = if method == "PUT" {
                    agent.put(url)
                } else {
                    agent.patch(url)
                };
                r = r.header("Authorization", &auth);
                if let Some(c) = client_id {
                    r = r.header("Client-Id", c);
                }
                r.send_json(b)
            }
            ("POST", Some(b)) => {
                let mut r = agent.post(url).header("Authorization", &auth);
                if let Some(c) = client_id {
                    r = r.header("Client-Id", c);
                }
                r.send_json(b)
            }
            ("POST", None) => {
                let mut r = agent.post(url).header("Authorization", &auth);
                if let Some(c) = client_id {
                    r = r.header("Client-Id", c);
                }
                r.send_empty()
            }
            ("DELETE", Some(b)) => {
                let mut r = agent
                    .delete(url)
                    .force_send_body()
                    .header("Authorization", &auth);
                if let Some(c) = client_id {
                    r = r.header("Client-Id", c);
                }
                r.send_json(b)
            }
            ("DELETE", None) => {
                let mut r = agent.delete(url).header("Authorization", &auth);
                if let Some(c) = client_id {
                    r = r.header("Client-Id", c);
                }
                r.call()
            }
            _ => {
                let mut r = agent.get(url).header("Authorization", &auth);
                if let Some(c) = client_id {
                    r = r.header("Client-Id", c);
                }
                r.call()
            }
        };
        let mut r = sent.map_err(|e| e.to_string())?;
        let status = r.status().as_u16();
        let body: Value = r
            .body_mut()
            .with_config()
            .limit(64 * 1024)
            .read_json()
            .unwrap_or(Value::Null);
        Ok(Reply { status, body })
    }
}

// ---- what can go wrong, in the person's terms --------------------------------

#[derive(Debug, PartialEq)]
enum Fail {
    /// the login is over (the platform would not renew it): log in again.
    LoggedOut,
    /// the login lacks the mod scopes (and was not given them: it was asked once, or says so).
    NeedMod,
    /// the one ask for them failed in its own words (the page could not be made, the code ran out).
    Asked(String),
    /// the platform says this person does not moderate there.
    NotMod,
    /// a channel or person the platform has no record of.
    NoSuch(String),
    /// the platform refused in its own words.
    Said(String),
    Rate,
    /// nothing answered, or a 5xx.
    Down,
}

impl Fail {
    /// the rest of a /nuke would fail the same way.
    fn ends_a_run(&self) -> bool {
        matches!(
            self,
            Fail::LoggedOut | Fail::NeedMod | Fail::Asked(_) | Fail::NotMod
        )
    }
}

fn words(f: Fail, p: Platform, room: &str) -> String {
    let plat = p.id();
    match f {
        Fail::LoggedOut => grant::log_in_again(p),
        Fail::NeedMod => trf("devtools.off", &[("what", "mod tools"), ("platform", plat)]),
        Fail::Asked(w) => w,
        Fail::NotMod => trf("devmod.not_mod", &[("platform", plat), ("chan", room)]),
        Fail::NoSuch(n) => trf("devmod.no_such", &[("platform", plat), ("name", &n)]),
        Fail::Said(w) => trf("devmod.said", &[("platform", plat), ("words", &w)]),
        Fail::Rate => tr("hsauth.err_too_fast").into(),
        Fail::Down => trf("devmod.down", &[("platform", plat)]),
    }
}

/// the platform's own sentence, as one printable line: no control characters, no more than a line's worth.
fn said(v: &Value) -> String {
    let w = v.get("message").and_then(Value::as_str).unwrap_or("");
    heatsync_core::sanitize::clean(w)
        .chars()
        .take(160)
        .collect()
}

fn failed(status: u16, v: &Value) -> Fail {
    match status {
        429 => Fail::Rate,
        500..=599 => Fail::Down,
        _ => match said(v) {
            w if w.is_empty() => Fail::Said(format!("{status}")),
            w => Fail::Said(w),
        },
    }
}

// ---- the action --------------------------------------------------------------

/// [`act_asking`] where nothing can be said or asked (the tests).
#[cfg(test)]
pub fn act(
    api: &dyn Api,
    src: &Source,
    p: Platform,
    room: &str,
    target: &str,
    action: &ModAction,
) -> (Outcome, bool) {
    act_asking(api, src, p, room, target, action, &|_| {})
}

fn not_youtube() -> (Outcome, bool) {
    (
        Outcome {
            ok: false,
            text: tr("input.status_mod_twitch_only").into(),
        },
        false,
    )
}

/// one mod action on the login held for `p`. `room` is the channel's login / slug, `target` a login (a message id
/// for a delete). the second value says the rest of a run would fail alike (a login that ended, no mod scopes, not
/// a mod there): /nuke stops on it.
/// a login that lacks the mod scopes is asked once for every permission the terminal uses (`union.rs`, `say` tells the
/// person where to type the code), then the action runs. a login that holds them never asks; a "no", or a second
/// action after one, says how to allow them and asks nothing.
pub fn act_asking(
    api: &dyn Api,
    src: &Source,
    p: Platform,
    room: &str,
    target: &str,
    action: &ModAction,
    say: &dyn Fn(String),
) -> (Outcome, bool) {
    if p == Platform::Youtube {
        return not_youtube();
    }
    let mut r = run(api, src, p, room, target, action);
    if matches!(r, Err(Fail::NeedMod)) {
        let lacks = || match p {
            Platform::Twitch => {
                facts(src).is_ok_and(|f| !f.scopes.iter().any(|s| s == needs(action)))
            }
            _ => kick_holds_mod(api, &src.creds().1, action) != Some(true),
        };
        let asked = union::ask(
            src,
            &lacks,
            |url, code| {
                trf(
                    "devtools.ask",
                    &[
                        ("what", "mod tools"),
                        ("platform", p.id()),
                        ("url", url),
                        ("code", code),
                    ],
                )
            },
            say,
        );
        r = match asked {
            Ok(()) => run(api, src, p, room, target, action),
            Err(e) if e.is_empty() => Err(Fail::NeedMod),
            Err(e) => Err(Fail::Asked(e)),
        };
    }
    finish(r, p, room, target, action)
}

fn run(
    api: &dyn Api,
    src: &Source,
    p: Platform,
    room: &str,
    target: &str,
    action: &ModAction,
) -> Result<(), Fail> {
    match p {
        Platform::Twitch => twitch(api, src, room, target, action),
        Platform::Kick => kick(api, src, room, target, action),
        Platform::Youtube => Err(Fail::Said(String::new())),
    }
}

fn finish(
    r: Result<(), Fail>,
    p: Platform,
    room: &str,
    target: &str,
    action: &ModAction,
) -> (Outcome, bool) {
    match r {
        Ok(()) => (
            Outcome {
                ok: true,
                text: hsauth::mod_done(action, target, p, room),
            },
            false,
        ),
        Err(f) => {
            let stop = f.ends_a_run();
            (
                Outcome {
                    ok: false,
                    text: words(f, p, room),
                },
                stop,
            )
        }
    }
}

/// the token to use now: renewed first when it is near its end. none = the login is over.
fn token_now(src: &Source) -> Result<String, Fail> {
    if src.is_gone() || src.ensure(clock::now_secs() as i64) == Fate::Dropped {
        return Err(Fail::LoggedOut);
    }
    Ok(src.creds().1)
}

/// a call with the login's token, renewed once if the platform calls it dead. `ok_401` = a 401 that is not that
/// (twitch's "missing scope" is a 401 too).
fn call(
    api: &dyn Api,
    src: &Source,
    method: &str,
    url: &str,
    client_id: Option<&str>,
    body: Option<&Value>,
    ok_401: impl Fn(&Value) -> bool,
) -> Result<Reply, Fail> {
    let token = token_now(src)?;
    let first = api
        .call(method, url, &token, client_id, body)
        .map_err(|_| Fail::Down)?;
    if first.status != 401 || ok_401(&first.body) {
        return Ok(first);
    }
    match src.refused(&token) {
        Fate::Renewed => api
            .call(method, url, &src.creds().1, client_id, body)
            .map_err(|_| Fail::Down),
        Fate::Dropped => Err(Fail::LoggedOut),
        _ => Ok(first),
    }
}

// ---- twitch

struct Facts {
    client_id: String,
    user_id: String,
    scopes: Vec<String>,
}

/// twitch's own look at the token: the app it belongs to, who it is, and the permissions it holds.
fn facts(src: &Source) -> Result<Facts, Fail> {
    let token = token_now(src)?;
    match src.validate(&token) {
        Check::Valid {
            client_id,
            user_id,
            scopes,
            ..
        } => Ok(Facts {
            client_id,
            user_id,
            scopes,
        }),
        Check::Invalid => match src.refused(&token) {
            Fate::Renewed => match src.validate(&src.creds().1) {
                Check::Valid {
                    client_id,
                    user_id,
                    scopes,
                    ..
                } => Ok(Facts {
                    client_id,
                    user_id,
                    scopes,
                }),
                Check::Invalid => Err(Fail::LoggedOut),
                Check::Down => Err(Fail::Down),
            },
            Fate::Offline => Err(Fail::Down),
            _ => Err(Fail::LoggedOut),
        },
        Check::Down => Err(Fail::Down),
    }
}

fn missing_scope(v: &Value) -> bool {
    said(v).to_lowercase().contains("missing scope")
}

fn helix_id(api: &dyn Api, src: &Source, f: &Facts, login: &str) -> Result<Option<String>, Fail> {
    let url = format!("{HELIX}/users?login={}", urlencode(login));
    let r = call(
        api,
        src,
        "GET",
        &url,
        Some(&f.client_id),
        None,
        missing_scope,
    )?;
    if r.status != 200 {
        return Err(failed(r.status, &r.body));
    }
    Ok(r.body
        .pointer("/data/0/id")
        .and_then(Value::as_str)
        .map(str::to_string))
}

fn twitch(
    api: &dyn Api,
    src: &Source,
    room: &str,
    target: &str,
    action: &ModAction,
) -> Result<(), Fail> {
    let f = facts(src)?;
    // the first mod action with a chat-only login: nothing is asked of twitch, the person is told how to allow it
    if !f.scopes.iter().any(|s| s == needs(action)) {
        return Err(Fail::NeedMod);
    }
    let bid = helix_id(api, src, &f, room)?.ok_or_else(|| Fail::NoSuch(room.to_string()))?;
    let me = urlencode(&f.user_id);
    let base = format!("broadcaster_id={}&moderator_id={me}", urlencode(&bid));
    let cid = Some(f.client_id.as_str());
    let reply = match action {
        ModAction::Delete => {
            let url = format!(
                "{HELIX}/moderation/chat?{base}&message_id={}",
                urlencode(target)
            );
            call(api, src, "DELETE", &url, cid, None, missing_scope)?
        }
        _ => {
            let uid =
                helix_id(api, src, &f, target)?.ok_or_else(|| Fail::NoSuch(target.to_string()))?;
            match action {
                ModAction::Unban => {
                    let url = format!("{HELIX}/moderation/bans?{base}&user_id={}", urlencode(&uid));
                    call(api, src, "DELETE", &url, cid, None, missing_scope)?
                }
                _ => {
                    let mut data = json!({ "user_id": uid });
                    if let ModAction::Timeout(secs, _) = action {
                        data["duration"] = json!((*secs).clamp(1, TWITCH_MAX_SECS));
                    }
                    if let ModAction::Ban(Some(r)) | ModAction::Timeout(_, Some(r)) = action {
                        if !r.is_empty() {
                            data["reason"] = json!(r.chars().take(500).collect::<String>());
                        }
                    }
                    let url = format!("{HELIX}/moderation/bans?{base}");
                    call(
                        api,
                        src,
                        "POST",
                        &url,
                        cid,
                        Some(&json!({ "data": data })),
                        missing_scope,
                    )?
                }
            }
        }
    };
    match reply.status {
        200..=299 => Ok(()),
        401 if missing_scope(&reply.body) => Err(Fail::NeedMod),
        401 => Err(Fail::LoggedOut),
        403 => Err(Fail::NotMod),
        s => Err(failed(s, &reply.body)),
    }
}

// ---- kick

fn kick_id(api: &dyn Api, src: &Source, slug: &str) -> Result<Option<u64>, Fail> {
    let url = format!("{KICK}/channels?slug={}", urlencode(slug));
    let r = call(api, src, "GET", &url, None, None, |_| false)?;
    match r.status {
        200..=299 => {
            let d = r.body.get("data");
            let o = d.and_then(|d| if d.is_array() { d.get(0) } else { Some(d) });
            Ok(o.and_then(|o| o.get("broadcaster_user_id"))
                .and_then(Value::as_u64))
        }
        404 => Ok(None),
        s => Err(failed(s, &r.body)),
    }
}

/// does kick say this token holds the mod scopes? None = kick would not say.
fn kick_holds_mod(api: &dyn Api, token: &str, action: &ModAction) -> Option<bool> {
    let want = match action {
        ModAction::Delete => "moderation:chat_message:manage",
        _ => "moderation:ban",
    };
    let r = api.call("POST", KICK_INTROSPECT, token, None, None).ok()?;
    let d = r.body.get("data")?;
    if d.get("active").and_then(Value::as_bool) != Some(true) {
        return None;
    }
    let scope = d.get("scope").and_then(Value::as_str)?;
    Some(scope.split_whitespace().any(|s| s == want))
}

fn kick(
    api: &dyn Api,
    src: &Source,
    room: &str,
    target: &str,
    action: &ModAction,
) -> Result<(), Fail> {
    token_now(src)?;
    let slug = room.to_lowercase();
    let bid = kick_id(api, src, &slug)?.ok_or_else(|| Fail::NoSuch(room.to_string()))?;
    let none = |_: &Value| false;
    let reply = match action {
        ModAction::Delete => {
            let url = format!("{KICK}/chat/{}", urlencode(target));
            call(api, src, "DELETE", &url, None, None, none)?
        }
        _ => {
            // a kick person's id is their channel's broadcaster id; their slug swaps _ for -
            let who = target.to_lowercase().replace('_', "-");
            let uid = kick_id(api, src, &who)?.ok_or_else(|| Fail::NoSuch(target.to_string()))?;
            let mut body = json!({ "broadcaster_user_id": bid, "user_id": uid });
            match action {
                ModAction::Unban => call(
                    api,
                    src,
                    "DELETE",
                    &format!("{KICK}/moderation/bans"),
                    None,
                    Some(&body),
                    none,
                )?,
                _ => {
                    if let ModAction::Timeout(secs, _) = action {
                        let minutes = secs.div_ceil(60).max(1);
                        if minutes > KICK_MAX_MINUTES {
                            return Err(Fail::Said(tr("input.status_mod_kick_secs").into()));
                        }
                        body["duration"] = json!(minutes);
                    }
                    if let ModAction::Ban(Some(r)) | ModAction::Timeout(_, Some(r)) = action {
                        if !r.is_empty() {
                            body["reason"] = json!(r.chars().take(100).collect::<String>());
                        }
                    }
                    call(
                        api,
                        src,
                        "POST",
                        &format!("{KICK}/moderation/bans"),
                        None,
                        Some(&body),
                        none,
                    )?
                }
            }
        }
    };
    match reply.status {
        200..=299 => Ok(()),
        401 => Err(Fail::LoggedOut),
        // kick's 403 is "you may not": either the mod scopes were never allowed (the first mod action) or kick
        // says this person does not moderate there. its own scope list tells which; when it will not say, the
        // safe reading is the first one (asking again costs one sign-in, never a wrong "you are not a mod")
        403 => match kick_holds_mod(api, &src.creds().1, action) {
            Some(true) => Err(Fail::NotMod),
            _ => Err(Fail::NeedMod),
        },
        s => Err(failed(s, &reply.body)),
    }
}

// ---- the thread ---------------------------------------------------------------

/// run `f` off the UI thread and post its words back as a tab note. `f` is given a way to say something on the
/// way (the page to open and the code to type, when a permission is asked for), which lands as a note too. a note
/// with no heatsync login behind it: nothing here can say the saved heatsync login is dead.
pub fn spawn_note<F>(tx: Sender<hsauth::Note>, platform: Platform, channel: String, f: F)
where
    F: FnOnce(&dyn Fn(String)) -> Outcome + Send + 'static,
{
    std::thread::spawn(move || {
        let note = |text: String| hsauth::Note {
            platform,
            channel: channel.clone(),
            text,
            sent: false,
            is_send: false,
            used: Vec::new(),
            logged_out: false,
            undo: None,
            link: false,
        };
        let o = f(&|t| {
            let _ = tx.send(note(t));
        });
        let _ = tx.send(note(o.text));
    });
}

/// the login held for a platform, if this app has one.
pub fn source_for(app: &crate::app::App, p: Platform) -> Option<Arc<Source>> {
    match p {
        Platform::Twitch => app.twitch_src.clone(),
        Platform::Kick => app.kick_src.clone(),
        Platform::Youtube => None,
    }
}
