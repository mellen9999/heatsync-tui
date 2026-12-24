//! the panel's calls on the account (`/api/cli/mod/*`, scope modpanel).

use super::words::refusal;
use crate::hsauth::{Client, Outcome};
use crate::http::urlencode;
use heatsync_core::i18n::{tr, trf};
use heatsync_core::modpanel::{lists, modes::Modes, polls::Made, Cmd, Role};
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

    /// the channel's polls or predictions, newest first, as twitch lists them.
    fn listed(&self, path: &str, key: &str, chan: &str) -> Result<Vec<Value>, String> {
        let v = self.panel("GET", path, &format!("channel={}", urlencode(chan)), None)?;
        match v.get(key).and_then(Value::as_array) {
            Some(rows) => Ok(rows.clone()),
            None => Err(tr("hsauth.err_odd_answer").to_string()),
        }
    }

    /// end the running poll (its results stay up, as twitch's own end does).
    fn end_poll(&self, chan: &str) -> Result<String, String> {
        let rows = self.listed("/api/cli/mod/polls", "polls", chan)?;
        let poll = rows
            .iter()
            .find(|r| status(r) == "ACTIVE")
            .and_then(|r| Some((id_of(r)?, r)))
            .ok_or_else(|| tr("panel.no_poll").to_string())?;
        let body = json!({"channel": chan, "id": poll.0, "status": "TERMINATED"});
        self.panel("PATCH", "/api/cli/mod/polls", "", Some(body))?;
        let what = tr("panel.poll_ended");
        Ok(trf("panel.done_in", &[("what", what), ("chan", chan)]))
    }

    /// lock, pay out or call off the channel's prediction: the one twitch has open (or locked).
    /// `ask`: a payout only says which outcome it would pay and changes nothing.
    fn end_prediction(&self, chan: &str, cmd: &Cmd, ask: bool) -> Result<String, String> {
        let rows = self.listed("/api/cli/mod/predictions", "predictions", chan)?;
        let (wants, none): (&[&str], _) = match cmd {
            Cmd::Lock => (&["ACTIVE"], "panel.no_pred_open"),
            Cmd::Resolve(_) => (&["LOCKED"], "panel.no_pred_locked"),
            _ => (&["ACTIVE", "LOCKED"], "panel.no_pred"),
        };
        let (id, row) = rows
            .iter()
            .find(|r| wants.contains(&status(r)))
            .and_then(|r| Some((id_of(r)?, r)))
            .ok_or_else(|| tr(none).to_string())?;
        let title = tidy(row.get("title"));
        let mut body = json!({"channel": chan, "id": id});
        let (state, key, winner) = match cmd {
            Cmd::Lock => ("LOCKED", "panel.pred_locked", String::new()),
            Cmd::Cancel => ("CANCELED", "panel.pred_canceled", String::new()),
            Cmd::Resolve(n) => {
                let outcomes = row.get("outcomes").and_then(Value::as_array);
                let pick = outcomes.and_then(|o| o.get(n - 1)).ok_or_else(|| {
                    let have = outcomes.map_or(0, Vec::len);
                    trf("panel.resolve_range", &[("n", &have.to_string())])
                })?;
                body["winning_outcome_id"] = json!(id_of(pick).ok_or_else(odd)?);
                let winner = tidy(pick.get("title"));
                if ask {
                    return Ok(trf(
                        "panel.q_resolve",
                        &[("winner", &winner), ("chan", chan), ("n", &n.to_string())],
                    ));
                }
                ("RESOLVED", "panel.pred_resolved", winner)
            }
            _ => unreachable!("only the three that end a prediction come here"),
        };
        body["status"] = json!(state);
        self.panel("PATCH", "/api/cli/mod/predictions", "", Some(body))?;
        let what = trf(key, &[("title", &title), ("winner", &winner)]);
        Ok(trf("panel.done_in", &[("what", &what), ("chan", chan)]))
    }

    /// twitch's automod level in `chan`, set first when asked to.
    fn automod(&self, chan: &str, want: Option<u8>) -> Result<String, String> {
        let said = |n: Option<u8>| match n {
            Some(n) => trf(
                "panel.done_in",
                &[
                    (
                        "what",
                        &trf("panel.automod_level", &[("n", &n.to_string())]),
                    ),
                    ("chan", chan),
                ],
            ),
            None => trf("panel.automod_custom", &[("chan", chan)]),
        };
        if let Some(n) = want {
            let body = json!({"channel": chan, "overall_level": n});
            self.panel("PUT", "/api/cli/mod/automod-settings", "", Some(body))?;
            return Ok(said(Some(n)));
        }
        let q = format!("channel={}", urlencode(chan));
        let v = self.panel("GET", "/api/cli/mod/automod-settings", &q, None)?;
        Ok(said(lists::automod_level(&v)))
    }

    /// the channel's last few predictions in a line: the title and where it stands.
    fn predictions(&self, chan: &str) -> Result<String, String> {
        let rows = self.listed("/api/cli/mod/predictions", "predictions", chan)?;
        let list: Vec<String> = rows
            .iter()
            .take(LISTED)
            .map(|r| format!("{} ({})", tidy(r.get("title")), standing(status(r))))
            .collect();
        Ok(if list.is_empty() {
            trf("panel.preds_none", &[("chan", chan)])
        } else {
            trf(
                "panel.preds_list",
                &[("chan", chan), ("list", &list.join(" · "))],
            )
        })
    }

    /// which outcome `/resolveprediction <n>` would pay out in `chan`, said back as a question.
    /// nothing is changed.
    pub(crate) fn panel_resolve_ask(&self, chan: &str, n: usize) -> Outcome {
        match self.end_prediction(chan, &Cmd::Resolve(n), true) {
            Ok(text) => Outcome { ok: true, text },
            Err(text) => Outcome { ok: false, text },
        }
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
            Cmd::Raid(user) => {
                // no heatsync route: the name only picks this machine's own call
                let body = json!({"channel": chan, "to_user": user});
                said(self.panel("POST", "/twitch/raid", "", Some(body)).map(|_| {
                    let what = trf("panel.raided", &[("user", user)]);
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
            Cmd::Poll(m) => {
                let body = poll_body(m);
                said(post("/api/cli/mod/polls", body).map(|_| {
                    let what = trf("panel.poll_started", &[("title", &m.title)]);
                    trf("panel.done_in", &[("what", &what), ("chan", chan)])
                }))
            }
            Cmd::Prediction(m) => {
                let body = prediction_body(m);
                said(post("/api/cli/mod/predictions", body).map(|_| {
                    let what = trf("panel.pred_started", &[("title", &m.title)]);
                    trf("panel.done_in", &[("what", &what), ("chan", chan)])
                }))
            }
            Cmd::EndPoll => said(self.end_poll(chan)),
            Cmd::Lock | Cmd::Cancel | Cmd::Resolve(_) => {
                said(self.end_prediction(chan, cmd, false))
            }
            Cmd::Predictions => said(self.predictions(chan)),
            Cmd::Automod(want) => said(self.automod(chan, *want)),
            // a list screen is opened by the caller, never asked of the account here
            Cmd::Screen(_) | Cmd::Color(_) | Cmd::Clip => said(Err(odd())),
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

/// how many predictions `/predictions` names.
const LISTED: usize = 5;
/// the longest title this says back.
const SHOWN: usize = 60;

fn odd() -> String {
    tr("hsauth.err_odd_answer").to_string()
}

fn status(row: &Value) -> &str {
    row.get("status").and_then(Value::as_str).unwrap_or("")
}

/// an id twitch gave, before it goes back in a request: nothing odd in it.
fn id_of(row: &Value) -> Option<String> {
    let id = row.get("id").and_then(Value::as_str)?;
    let fine = !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    fine.then(|| id.to_string())
}

/// a title twitch gave, made safe to show: the app's sanitiser, cut to a line.
fn tidy(v: Option<&Value>) -> String {
    lists::tidy(v.and_then(Value::as_str).unwrap_or(""), SHOWN)
}

/// where a prediction stands, in the person's words; a state this does not know shows as twitch spells it.
fn standing(state: &str) -> String {
    match state {
        "ACTIVE" => tr("panel.st_active").to_string(),
        "LOCKED" => tr("panel.st_locked").to_string(),
        "RESOLVED" => tr("panel.st_resolved").to_string(),
        "CANCELED" => tr("panel.st_canceled").to_string(),
        other => lists::tidy(&other.to_lowercase(), 20),
    }
}

fn poll_body(m: &Made) -> Value {
    json!({"title": m.title, "choices": m.items, "duration": m.secs})
}

fn prediction_body(m: &Made) -> Value {
    json!({"title": m.title, "outcomes": m.items, "window": m.secs})
}
