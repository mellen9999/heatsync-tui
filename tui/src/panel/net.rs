//! the panel's calls on the account (`/api/cli/mod/*`, scope modpanel).

use super::words::refusal;
use crate::hsauth::{Client, Outcome};
use crate::http::urlencode;
use heatsync_core::i18n::{tr, trf};
use heatsync_core::modpanel::{modes::Modes, Cmd, Role};
use serde_json::{json, Value};

impl Client {
    /// one panel call: the answer's body, or the words for why not. `query` is the channel (and
    /// whatever else a read takes), already a `k=v&k=v` string.
    pub(crate) fn panel(
        &self,
        method: &str,
        path: &str,
        query: &str,
        body: Option<Value>,
    ) -> Result<Value, String> {
        let url = if query.is_empty() {
            path.to_string()
        } else {
            format!("{path}?{query}")
        };
        match self.call(method, &url, body)? {
            (st, v) if (200..300).contains(&st) => Ok(v),
            (st, v) => Err(refusal(st, &v, self.base())),
        }
    }

    /// shield mode on or off in `chan`; no wish flips what it is now (asked first). the state it is in after.
    fn shield(&self, chan: &str, want: Option<bool>) -> Result<bool, String> {
        let on = match want {
            Some(on) => on,
            None => {
                let v = self.panel(
                    "GET",
                    "/api/cli/mod/shield",
                    &format!("channel={}", urlencode(chan)),
                    None,
                )?;
                // an answer that does not say is not read as "off": flipping blind could switch it off
                let was = v.get("is_active").and_then(Value::as_bool);
                !was.ok_or_else(|| tr("hsauth.err_odd_answer").to_string())?
            }
        };
        let body = json!({"channel": chan, "is_active": on});
        let v = self.panel("POST", "/api/cli/mod/shield", "", Some(body))?;
        Ok(v.get("is_active").and_then(Value::as_bool).unwrap_or(on))
    }

    /// run one parsed panel command in `chan` (a twitch login) and say how it went.
    pub(crate) fn panel_cmd(&self, chan: &str, cmd: &Cmd) -> Outcome {
        let q = format!("channel={}", urlencode(chan));
        let said = |r: Result<String, String>| match r {
            Ok(text) => Outcome { ok: true, text },
            Err(text) => Outcome { ok: false, text },
        };
        let post = |path: &str, mut body: Value| {
            body["channel"] = json!(chan);
            self.panel("POST", path, "", Some(body))
        };
        match cmd {
            Cmd::Shield(want) => said(self.shield(chan, *want).map(|on| {
                let what = tr(if on {
                    "panel.shield_on"
                } else {
                    "panel.shield_off"
                });
                trf("panel.done_in", &[("what", what), ("chan", chan)])
            })),
            Cmd::Warn { user, reason } => {
                let body = json!({"user": user, "reason": reason});
                said(post("/api/cli/mod/warn", body).map(|_| {
                    let what = trf("panel.warned", &[("user", user)]);
                    trf("panel.done_in", &[("what", &what), ("chan", chan)])
                }))
            }
            Cmd::Announce { color, text } => {
                let body = json!({"message": text, "color": color});
                said(post("/api/cli/mod/announce", body).map(|_| {
                    trf(
                        "panel.done_in",
                        &[("what", tr("panel.announced")), ("chan", chan)],
                    )
                }))
            }
            Cmd::Shoutout(user) => {
                let body = json!({"to_user": user});
                said(post("/api/cli/mod/shoutout", body).map(|_| {
                    let what = trf("panel.shouted", &[("user", user)]);
                    trf("panel.done_in", &[("what", &what), ("chan", chan)])
                }))
            }
            Cmd::Role { role, user, add } => {
                let path = match role {
                    Role::Vip => "/api/cli/mod/vip",
                    Role::Mod => "/api/cli/mod/moderator",
                };
                let body = json!({"channel": chan, "user": user});
                let r = self.panel(if *add { "POST" } else { "DELETE" }, path, "", Some(body));
                let key = match (role, add) {
                    (Role::Vip, true) => "panel.vip_on",
                    (Role::Vip, false) => "panel.vip_off",
                    (Role::Mod, true) => "panel.mod_on",
                    (Role::Mod, false) => "panel.mod_off",
                };
                said(r.map(|_| trf(key, &[("user", user), ("chan", chan)])))
            }
            Cmd::Mode(set) => {
                let body = json!({"platform": "twitch", "channel": chan, "settings": set.body()});
                said(
                    self.panel("POST", "/api/cli/mod/chat-settings", "", Some(body))
                        .map(|_| trf("panel.done_in", &[("what", &set.done()), ("chan", chan)])),
                )
            }
            Cmd::Modes => said(
                self.panel("GET", "/api/cli/mod/chat-settings", &q, None)
                    .map(|v| match Modes::read(&v).map(|m| m.words()) {
                        Some(w) if !w.is_empty() => trf(
                            "panel.modes_on",
                            &[("chan", chan), ("modes", &w.join(" · "))],
                        ),
                        Some(_) => trf("panel.modes_none", &[("chan", chan)]),
                        None => tr("hsauth.err_odd_answer").to_string(),
                    }),
            ),
        }
    }
}
