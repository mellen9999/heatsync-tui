//! the list screens' calls on the account (`/api/cli/mod/*`, scope modpanel): what to read for a
//! list, and the change a key makes.

use super::screen::Op;
use crate::hsauth::Client;
use crate::http::urlencode;
use heatsync_core::i18n::{tr, trf};
use heatsync_core::modpanel::lists::{self, Level, Listing, Tools};
use heatsync_core::modpanel::Screen as Kind;
use serde_json::json;

impl Client {
    /// the list for `kind` in `chan` as the server has it now.
    pub(crate) fn panel_list(&self, kind: Kind, chan: &str) -> Result<Listing, String> {
        let q = format!("channel={}", urlencode(chan));
        if kind == Kind::Held {
            return self.held_list(&q);
        }
        if kind == Kind::Tools {
            return Ok(self.tools_list(&q));
        }
        let (path, query, read): (_, _, fn(&_) -> Option<Listing>) = match kind {
            Kind::Blocked => ("/api/cli/mod/blocked-terms", q, lists::blocked),
            Kind::Unban => (
                "/api/cli/mod/unban-requests",
                format!("{q}&status=pending"),
                lists::unban,
            ),
            Kind::Chatters => ("/api/cli/mod/chatters", q, lists::chatters),
            Kind::Held | Kind::Tools => unreachable!("answered above"),
        };
        let v = self.panel("GET", path, &query, None)?;
        read(&v).ok_or_else(|| tr("hsauth.err_odd_answer").to_string())
    }

    /// shield mode and automod's level, each read on its own: one that cannot be read shows as
    /// unknown and says why, and the commands still list.
    fn tools_list(&self, q: &str) -> Listing {
        let mut note = None;
        let mut keep = |e: String| note = note.take().or(Some(e));
        // on this machine's own login, a look never opens a permission page
        let looking = match self.device {
            true => format!("{q}&quiet=1"),
            false => q.to_string(),
        };
        let shield = match self.panel("GET", "/api/cli/mod/shield", &looking, None) {
            Ok(v) => lists::shield_on(&v),
            Err(e) => {
                keep(e);
                None
            }
        };
        let level = match self.panel("GET", "/api/cli/mod/automod-settings", q, None) {
            Ok(v) => Some(match lists::automod_level(&v) {
                Some(n) => Level::Overall(n),
                None => Level::ByCategory,
            }),
            Err(e) => {
                keep(e);
                None
            }
        };
        Listing {
            tools: Some(Tools { shield, level }),
            note,
            ..Listing::default()
        }
    }

    /// what automod is holding now: the channel's number first (the watch is asked by it), then
    /// the watch itself, whose answer carries what is held at this moment.
    fn held_list(&self, q: &str) -> Result<Listing, String> {
        let v = self.panel("GET", "/api/cli/mod/automod-settings", q, None)?;
        let room = lists::room_id(&v).ok_or_else(|| tr("hsauth.err_odd_answer").to_string())?;
        let body = json!({"broadcaster_id": room});
        let v = self.panel("POST", "/api/cli/mod/automod-watch", "", Some(body))?;
        let mut l = lists::held(&v).ok_or_else(|| tr("hsauth.err_odd_answer").to_string())?;
        l.room = Some(room);
        Ok(l)
    }

    /// stop watching a room's held messages. nobody is told if it fails: the server lets a watch lapse.
    pub(crate) fn panel_unwatch(&self, room: &str) {
        let body = json!({"broadcaster_id": room});
        let _ = self.panel("DELETE", "/api/cli/mod/automod-watch", "", Some(body));
    }

    /// one change a key asked for; the words for how it went.
    pub(crate) fn panel_op(&self, chan: &str, op: &Op) -> Result<String, String> {
        let (method, path, body, said) = match op {
            Op::AddTerm(t) => (
                "POST",
                "/api/cli/mod/blocked-terms",
                json!({"channel": chan, "text": t}),
                "panel.did_add",
            ),
            Op::RemoveTerm(id) => (
                "DELETE",
                "/api/cli/mod/blocked-terms",
                json!({"channel": chan, "id": id}),
                "panel.did_remove",
            ),
            Op::Shield(on) => {
                let body = json!({"channel": chan, "is_active": on});
                self.panel("POST", "/api/cli/mod/shield", "", Some(body))?;
                return Ok(tr(if *on {
                    "panel.shield_on"
                } else {
                    "panel.shield_off"
                })
                .to_string());
            }
            Op::Level(n) => {
                let body = json!({"channel": chan, "overall_level": n});
                self.panel("PUT", "/api/cli/mod/automod-settings", "", Some(body))?;
                return Ok(trf("panel.automod_level", &[("n", &n.to_string())]));
            }
            Op::Cmd(line) => {
                let Some(Ok(cmd)) = heatsync_core::modpanel::parse(line) else {
                    return Err(tr("hsauth.err_odd_answer").to_string());
                };
                let done = self.panel_cmd(chan, &cmd);
                return if done.ok {
                    Ok(done.text)
                } else {
                    Err(done.text)
                };
            }
            Op::Held { id, allow } => (
                "POST",
                "/api/cli/mod/automod-action",
                json!({"msg_id": id, "action": if *allow { "allow" } else { "deny" }}),
                if *allow {
                    "panel.did_allow"
                } else {
                    "panel.did_deny"
                },
            ),
            Op::Resolve { id, approve, note } => {
                let mut body = json!({
                    "channel": chan,
                    "id": id,
                    "status": if *approve { "approved" } else { "denied" },
                });
                if !note.is_empty() {
                    body["resolution_text"] = json!(note);
                }
                (
                    "POST",
                    "/api/cli/mod/unban-requests/resolve",
                    body,
                    if *approve {
                        "panel.did_approve"
                    } else {
                        "panel.did_deny"
                    },
                )
            }
        };
        self.panel(method, path, "", Some(body))
            .map(|_| tr(said).to_string())
    }
}
