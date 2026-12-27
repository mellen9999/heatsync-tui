//! the mod panel with no heatsync account: chat modes, shield mode, announcements, polls, predictions, vips,
//! mods, blocked terms and shoutouts, straight from this machine to twitch's helix with the login
//! `heatsync-tui login twitch` made. it answers the panel's own routes, so the panel does not care who did the work.
//!
//! each tool's permission is asked for the first time it is used: a code and the page to type it on, and the thing
//! asked for runs when twitch says yes. the new login keeps what the old one held, and has to be the same person.

use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

use heatsync_core::i18n::{tr, trf};
use heatsync_core::Platform;
use serde_json::{json, Value};

use crate::devmod::{self, Api};
use crate::grant::{self, Check, Source};
use crate::hsauth::{self, Client, Note, Session, Transport, UreqTransport};
use crate::http::urlencode;
use crate::{clock, platlogin};

const HELIX: &str = "https://api.twitch.tv/helix";
const MOD_SCOPE: &str = "moderator:manage:banned_users";
const FOLLOWS_SCOPE: &str = "user:read:follows";
/// what twitch's whispers need (`user:read:whispers` is the older read-only grant, still honoured).
pub(crate) const WHISPERS_SCOPE: &str = "user:manage:whispers";
const WHISPERS_READ: &str = "user:read:whispers";
const PATH: &str = "/api/cli/mod/";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tool {
    ChatSettings,
    Shield,
    Announce,
    Polls,
    Predictions,
    Vips,
    Mods,
    BlockedTerms,
    Shoutouts,
    Raids,
}

impl Tool {
    const ALL: [Tool; 10] = [
        Tool::ChatSettings,
        Tool::Shield,
        Tool::Announce,
        Tool::Polls,
        Tool::Predictions,
        Tool::Vips,
        Tool::Mods,
        Tool::BlockedTerms,
        Tool::Shoutouts,
        Tool::Raids,
    ];

    /// the name the sign-in asks by (the server's list).
    fn id(self) -> &'static str {
        match self {
            Tool::ChatSettings => "chat_settings",
            Tool::Shield => "shield",
            Tool::Announce => "announce",
            Tool::Polls => "polls",
            Tool::Predictions => "predictions",
            Tool::Vips => "vips",
            Tool::Mods => "mods",
            Tool::BlockedTerms => "blocked_terms",
            Tool::Shoutouts => "shoutouts",
            Tool::Raids => "raids",
        }
    }

    /// the command words it is called by, the same in every language.
    fn words(self) -> &'static str {
        match self {
            Tool::ChatSettings => "chat modes",
            Tool::Shield => "shield mode",
            Tool::Announce => "announce",
            Tool::Polls => "polls",
            Tool::Predictions => "predictions",
            Tool::Vips => "vip",
            Tool::Mods => "mod",
            Tool::BlockedTerms => "blocked terms",
            Tool::Shoutouts => "shoutout",
            Tool::Raids => "raid",
        }
    }

    fn scopes(self) -> &'static [&'static str] {
        match self {
            Tool::ChatSettings => &["moderator:manage:chat_settings"],
            Tool::Shield => &["moderator:read:shield_mode", "moderator:manage:shield_mode"],
            Tool::Announce => &["moderator:manage:announcements"],
            Tool::Polls => &["channel:manage:polls"],
            Tool::Predictions => &["channel:manage:predictions"],
            Tool::Vips => &["channel:manage:vips"],
            Tool::Mods => &["channel:manage:moderators"],
            Tool::BlockedTerms => &[
                "moderator:read:blocked_terms",
                "moderator:manage:blocked_terms",
            ],
            Tool::Shoutouts => &["moderator:manage:shoutouts"],
            Tool::Raids => &["channel:manage:raids"],
        }
    }

    /// a read needs less: nothing for the chat modes, only the read half of shield and blocked terms.
    fn needs(self, read: bool) -> &'static [&'static str] {
        match self {
            Tool::ChatSettings if read => &[],
            Tool::Shield | Tool::BlockedTerms if read => &self.scopes()[..1],
            _ => self.scopes(),
        }
    }

    fn of(route: &str) -> Option<Tool> {
        Some(match route {
            "chat-settings" => Tool::ChatSettings,
            "shield" => Tool::Shield,
            "announce" => Tool::Announce,
            "polls" => Tool::Polls,
            "predictions" => Tool::Predictions,
            "vip" => Tool::Vips,
            "moderator" => Tool::Mods,
            "blocked-terms" => Tool::BlockedTerms,
            "shoutout" => Tool::Shoutouts,
            "raid" => Tool::Raids,
            _ => return None,
        })
    }
}

/// what the next sign-in has to ask for again so nothing already allowed is lost.
pub(crate) struct Held {
    pub tools: Vec<&'static str>,
    pub follows: bool,
    pub mod_too: bool,
    pub whispers: bool,
}

pub(crate) fn held(scopes: &[String], add: Option<Tool>) -> Held {
    let has = |s: &str| scopes.iter().any(|x| x == s);
    Held {
        tools: Tool::ALL
            .into_iter()
            .filter(|t| add == Some(*t) || t.scopes().iter().all(|s| has(s)))
            .map(Tool::id)
            .collect(),
        follows: has(FOLLOWS_SCOPE),
        mod_too: has(MOD_SCOPE),
        whispers: has(WHISPERS_SCOPE) || has(WHISPERS_READ),
    }
}

/// one permission flow at a time: a second tool waits, then looks at what the login holds.
static ASKING: Mutex<()> = Mutex::new(());

/// a login as twitch itself vouches for it: the token, the app it was made for, its owner and what it may do.
pub(crate) struct Me {
    pub(crate) token: String,
    pub(crate) client_id: String,
    pub(crate) user_id: String,
    pub(crate) scopes: Vec<String>,
}

pub(crate) fn me(src: &Source) -> Result<Me, String> {
    let lapsed = || grant::log_in_again(Platform::Twitch);
    let down = || trf("devmod.down", &[("platform", "twitch")]);
    for _ in 0..2 {
        let (token, check) = src.look(clock::now_secs() as i64).ok_or_else(lapsed)?;
        match check {
            Check::Valid {
                client_id,
                user_id,
                scopes,
                ..
            } => {
                return Ok(Me {
                    token,
                    client_id,
                    user_id,
                    scopes,
                })
            }
            Check::Down => return Err(down()),
            Check::Invalid => {
                src.refused(&token);
            }
        }
    }
    Err(lapsed())
}

struct Device {
    src: Arc<Source>,
    notes: Sender<Note>,
    chan: String,
}

impl Device {
    fn say(&self, text: String) {
        let _ = self.notes.send(Note {
            platform: Platform::Twitch,
            channel: self.chan.clone(),
            text,
            sent: false,
            is_send: false,
            used: Vec::new(),
            logged_out: false,
            undo: None,
            link: false,
        });
    }

    /// this login with the tool's permission: as it is, or asked for now.
    fn allowed(&self, tool: Tool, read: bool) -> Result<Me, String> {
        let has = |m: &Me| {
            tool.needs(read)
                .iter()
                .all(|n| m.scopes.iter().any(|s| s == n))
        };
        let now = me(&self.src)?;
        if has(&now) {
            return Ok(now);
        }
        let _one = one_at_a_time();
        let now = me(&self.src)?;
        if has(&now) {
            return Ok(now);
        }
        let off = || trf("devtools.off", &[("what", tool.words())]);
        self.ask(tool, &now.scopes).map_err(|_| off())?;
        let after = me(&self.src)?;
        if has(&after) {
            Ok(after)
        } else {
            Err(off())
        }
    }

    fn ask(&self, tool: Tool, scopes: &[String]) -> Result<(), String> {
        ask_more(
            &self.src,
            &held(scopes, Some(tool)),
            |url, code| {
                trf(
                    "devtools.ask",
                    &[("what", tool.words()), ("url", url), ("code", code)],
                )
            },
            |text| self.say(text),
        )
    }
}

/// the one permission flow at a time (see [`ASKING`]): whoever asks holds it, then looks again at what the login
/// holds, since the one before may have been given what this one wants.
pub(crate) fn one_at_a_time() -> std::sync::MutexGuard<'static, ()> {
    ASKING.lock().unwrap_or_else(|e| e.into_inner())
}

/// ask twitch for the login `src` holds plus what `want` names: a pairing, the page to open and the code to type on
/// it (`line` words them, `say` tells the person), then wait for the yes. the new login has to be the same person's:
/// it is kept only then. an empty error = it was somebody else's and is ended again.
pub(crate) fn ask_more(
    src: &Source,
    want: &Held,
    line: impl FnOnce(&str, &str) -> String,
    say: impl FnOnce(String),
) -> Result<(), String> {
    let base = hsauth::base_url()?;
    let t = UreqTransport;
    let pair = hsauth::pair_start_tools(&t, &base, want.follows, &want.tools)?;
    let url = platlogin::page_url(
        &pair.url,
        platlogin::Ask {
            mod_too: want.mod_too,
            whispers: want.whispers,
        },
    );
    say(line(&url, &pair.user_code));
    crate::cli::open_browser(&url);
    let got = platlogin::wait(
        pair.interval,
        pair.expires_in,
        || match grant::poll(&t, &base, &pair.device_code, Platform::Twitch) {
            grant::Wait::Pending => platlogin::Step::Pending,
            grant::Wait::SlowDown => platlogin::Step::SlowDown,
            grant::Wait::Granted(g) => platlogin::Step::Done(g),
            grant::Wait::Failed(e) => platlogin::Step::Failed(e),
        },
        std::thread::sleep,
    )?;
    // whoever types the code first hands over their own login: only this person's is kept
    if got.held.user != src.user().to_lowercase() {
        grant::revoke_twitch(&grant::Live, &got.held);
        return Err(String::new());
    }
    src.adopt(got.held).map_err(|e| e.to_string())
}

impl Transport for Device {
    fn call(
        &self,
        method: &str,
        url: &str,
        _bearer: Option<&str>,
        body: Option<&Value>,
    ) -> Result<(u16, Value), String> {
        let (route, query) = split(url).ok_or_else(|| tr("input.status_mod_login").to_string())?;
        // the tools screen only looks: it never opens a permission page by itself
        let quiet = param(query, &Value::Null, "quiet") == "1";
        let tool = Tool::of(route).ok_or_else(|| tr("input.status_mod_login").to_string())?;
        let read = method == "GET";
        let who = if quiet {
            let m = me(&self.src)?;
            if !tool
                .needs(read)
                .iter()
                .all(|n| m.scopes.iter().any(|s| s == n))
            {
                return Err(trf("devtools.off", &[("what", tool.words())]));
            }
            m
        } else {
            self.allowed(tool, read)?
        };
        let x = Helix {
            api: &devmod::Live,
            me: who,
        };
        let none = Value::Null;
        x.act(tool, method, query, body.unwrap_or(&none))
            .map(|v| (200, v))
    }
}

/// a panel url's route and query.
fn split(url: &str) -> Option<(&str, &str)> {
    if url.ends_with("/twitch/raid") {
        return Some(("raid", ""));
    }
    let at = url.find(PATH)? + PATH.len();
    let rest = &url[at..];
    Some(rest.split_once('?').unwrap_or((rest, "")))
}

fn decode(s: &str) -> String {
    let mut out = Vec::with_capacity(s.len());
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let hex = (b[i] == b'%')
            .then(|| s.get(i + 1..i + 3))
            .flatten()
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match hex {
            Some(c) => {
                out.push(c);
                i += 3;
            }
            None => {
                out.push(b[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn param(query: &str, body: &Value, key: &str) -> String {
    if let Some(v) = body.get(key).and_then(Value::as_str) {
        return v.to_owned();
    }
    query
        .split('&')
        .find_map(|kv| kv.strip_prefix(key)?.strip_prefix('='))
        .map(decode)
        .unwrap_or_default()
}

fn text(body: &Value, key: &str, max: usize) -> Result<String, String> {
    let s = body.get(key).and_then(Value::as_str).unwrap_or("").trim();
    if s.is_empty() || s.chars().count() > max {
        return Err(tr("hsauth.err_odd_answer").into());
    }
    Ok(s.to_owned())
}

fn id_of(v: String) -> Result<String, String> {
    let fine =
        !v.is_empty() && v.len() <= 64 && v.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    fine.then_some(v)
        .ok_or_else(|| tr("hsauth.err_odd_answer").into())
}

struct Helix<'a> {
    api: &'a dyn Api,
    me: Me,
}

impl Helix<'_> {
    fn call(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Value, String> {
        let r = self
            .api
            .call(
                method,
                &format!("{HELIX}{path}"),
                &self.me.token,
                Some(&self.me.client_id),
                body,
            )
            .map_err(|_| trf("devmod.down", &[("platform", "twitch")]))?;
        match r.status {
            200..=299 => Ok(r.body),
            429 => Err(tr("hsauth.err_too_fast").into()),
            403 => Err(tr("hsauth.err_not_mod").into()),
            s => {
                let w = r.body.get("message").and_then(Value::as_str).unwrap_or("");
                let w: String = heatsync_core::sanitize::clean(w)
                    .chars()
                    .take(160)
                    .collect();
                let words = if w.is_empty() { s.to_string() } else { w };
                Err(trf(
                    "devmod.said",
                    &[("platform", "twitch"), ("words", &words)],
                ))
            }
        }
    }

    fn id(&self, login: &str) -> Result<String, String> {
        let login = login.to_ascii_lowercase();
        let v = self.call("GET", &format!("/users?login={}", urlencode(&login)), None)?;
        v.pointer("/data/0/id")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| tr("panel.unknown").into())
    }

    fn act(&self, tool: Tool, method: &str, query: &str, body: &Value) -> Result<Value, String> {
        let chan = param(query, body, "channel");
        if chan.is_empty() {
            return Err(tr("hsauth.err_odd_answer").into());
        }
        let bid = self.id(&chan)?;
        let who = format!(
            "broadcaster_id={}&moderator_id={}",
            urlencode(&bid),
            urlencode(&self.me.user_id)
        );
        let done = json!({ "success": true });
        let first = |v: Value| v.pointer("/data/0").cloned().unwrap_or(Value::Null);
        match tool {
            Tool::ChatSettings => {
                let url = format!("/chat/settings?{who}");
                if method == "GET" {
                    return self.call("GET", &url, None).map(first);
                }
                self.call("PATCH", &url, Some(&body["settings"]))?;
                Ok(done)
            }
            Tool::Shield => {
                let url = format!("/moderation/shield_mode?{who}");
                let v = if method == "GET" {
                    self.call("GET", &url, None)?
                } else {
                    let on = body["is_active"].as_bool().unwrap_or(false);
                    self.call("PUT", &url, Some(&json!({ "is_active": on })))?
                };
                Ok(json!({ "success": true, "is_active": first(v)["is_active"] }))
            }
            Tool::Announce => {
                let color = body["color"].as_str().unwrap_or("primary");
                let sent = json!({ "message": text(body, "message", 500)?, "color": color });
                self.call("POST", &format!("/chat/announcements?{who}"), Some(&sent))?;
                Ok(done)
            }
            Tool::Shoutouts => {
                let to = self.id(&param(query, body, "to_user"))?;
                let url = format!(
                    "/chat/shoutouts?from_broadcaster_id={}&to_broadcaster_id={}&moderator_id={}",
                    urlencode(&bid),
                    urlencode(&to),
                    urlencode(&self.me.user_id)
                );
                self.call("POST", &url, None)?;
                Ok(done)
            }
            Tool::Raids => {
                let to = self.id(&param(query, body, "to_user"))?;
                let url = format!(
                    "/raids?from_broadcaster_id={}&to_broadcaster_id={}",
                    urlencode(&bid),
                    urlencode(&to)
                );
                self.call("POST", &url, None)?;
                Ok(done)
            }
            Tool::Vips | Tool::Mods => {
                let user = self.id(&param(query, body, "user"))?;
                let at = if tool == Tool::Vips {
                    "/channels/vips"
                } else {
                    "/moderation/moderators"
                };
                let url = format!(
                    "{at}?broadcaster_id={}&user_id={}",
                    urlencode(&bid),
                    urlencode(&user)
                );
                self.call(method, &url, None)?;
                Ok(done)
            }
            Tool::Polls | Tool::Predictions => self.board(tool, method, &bid, body),
            Tool::BlockedTerms => self.terms(method, &who, query, body),
        }
    }

    /// polls and predictions: list, start, end.
    fn board(&self, tool: Tool, method: &str, bid: &str, body: &Value) -> Result<Value, String> {
        let poll = tool == Tool::Polls;
        let (at, list) = if poll {
            ("/polls", "polls")
        } else {
            ("/predictions", "predictions")
        };
        if method == "GET" {
            let url = format!("{at}?broadcaster_id={}&first=20", urlencode(bid));
            let v = self.call("GET", &url, None)?;
            return Ok(json!({ list: v["data"] }));
        }
        let sent = if method == "POST" {
            let (key, max) = if poll {
                ("choices", 5)
            } else {
                ("outcomes", 10)
            };
            let items: Vec<Value> = body[key]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .filter(|s| !s.is_empty() && s.chars().count() <= 25)
                .map(|s| json!({ "title": s }))
                .collect();
            if items.len() < 2 || items.len() > max {
                return Err(tr("hsauth.err_odd_answer").into());
            }
            let title = text(body, "title", if poll { 60 } else { 45 })?;
            let secs = |k: &str, min: u64| body[k].as_u64().unwrap_or(120).clamp(min, 1800);
            if poll {
                json!({ "broadcaster_id": bid, "title": title, "choices": items,
                    "duration": secs("duration", 15) })
            } else {
                json!({ "broadcaster_id": bid, "title": title, "outcomes": items,
                    "prediction_window": secs("window", 30) })
            }
        } else {
            let status = text(body, "status", 16)?;
            let id = id_of(param("", body, "id"))?;
            let mut sent = json!({ "broadcaster_id": bid, "id": id, "status": status });
            if status == "RESOLVED" {
                sent["winning_outcome_id"] = json!(id_of(param("", body, "winning_outcome_id"))?);
            }
            sent
        };
        self.call(method, at, Some(&sent))?;
        Ok(json!({ "success": true }))
    }

    fn terms(&self, method: &str, who: &str, query: &str, body: &Value) -> Result<Value, String> {
        let base = format!("/moderation/blocked_terms?{who}");
        match method {
            "GET" => {
                let (mut all, mut after) = (Vec::new(), String::new());
                for _ in 0..100 {
                    let page = if after.is_empty() {
                        String::new()
                    } else {
                        format!("&after={}", urlencode(&after))
                    };
                    let v = self.call("GET", &format!("{base}&first=100{page}"), None)?;
                    all.extend(v["data"].as_array().cloned().unwrap_or_default());
                    after = v["pagination"]["cursor"].as_str().unwrap_or("").to_owned();
                    if after.is_empty() {
                        break;
                    }
                }
                let at = |v: &Value| v["created_at"].as_str().unwrap_or("").to_owned();
                all.sort_by_key(|v| std::cmp::Reverse(at(v)));
                Ok(json!({ "terms": all, "truncated": !after.is_empty() }))
            }
            "POST" => {
                let sent = json!({ "text": text(body, "text", 500)? });
                let v = self.call("POST", &base, Some(&sent))?;
                Ok(json!({ "term": v["data"][0] }))
            }
            _ => {
                let id = id_of(param(query, body, "id"))?;
                let url = format!("{base}&id={}", urlencode(&id));
                self.call("DELETE", &url, None)?;
                Ok(json!({ "success": true }))
            }
        }
    }
}

/// the panel's client on this machine's own twitch login.
pub(crate) fn client(src: Arc<Source>, notes: Sender<Note>, chan: &str) -> Client {
    let none = Session::new(
        String::new(),
        hsauth::DEFAULT_BASE.to_string(),
        String::new(),
    );
    let mut client = Client::new(
        &none,
        Arc::new(Device {
            src,
            notes,
            chan: chan.to_owned(),
        }),
    );
    client.device = true;
    client
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_sign_in_keeps_what_the_old_one_held_and_adds_one() {
        let scopes: Vec<String> = [
            MOD_SCOPE,
            "channel:manage:polls",
            "moderator:read:shield_mode",
        ]
        .map(String::from)
        .to_vec();
        let h = held(&scopes, Some(Tool::Announce));
        assert_eq!(h.tools, ["announce", "polls"]);
        assert!(h.mod_too && !h.follows);
    }

    #[test]
    fn a_read_asks_for_less() {
        assert!(Tool::ChatSettings.needs(true).is_empty());
        assert_eq!(Tool::Shield.needs(true), ["moderator:read:shield_mode"]);
        assert_eq!(Tool::BlockedTerms.needs(false).len(), 2);
        assert_eq!(Tool::of("warn"), None);
    }

    #[test]
    fn a_panel_url_is_read_back() {
        let (route, q) = split("https://h.test/api/cli/mod/shield?channel=a%20b&quiet=1").unwrap();
        assert_eq!(route, "shield");
        assert_eq!(param(q, &Value::Null, "channel"), "a b");
        assert_eq!(param(q, &Value::Null, "quiet"), "1");
        assert!(split("https://h.test/api/me").is_none());
    }
}
