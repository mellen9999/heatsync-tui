//! the list screens' calls on the account (`/api/cli/mod/*`, scope modpanel): what to read for a
//! list, and the change a key makes.

use super::screen::Op;
use crate::hsauth::Client;
use crate::http::urlencode;
use heatsync_core::i18n::tr;
use heatsync_core::modpanel::lists::{self, Listing};
use heatsync_core::modpanel::Screen as Kind;
use serde_json::json;

impl Client {
    /// the list for `kind` in `chan` as the server has it now.
    pub(crate) fn panel_list(&self, kind: Kind, chan: &str) -> Result<Listing, String> {
        let q = format!("channel={}", urlencode(chan));
        let (path, query, read): (_, _, fn(&_) -> Option<Listing>) = match kind {
            Kind::Blocked => ("/api/cli/mod/blocked-terms", q, lists::blocked),
            Kind::Unban => (
                "/api/cli/mod/unban-requests",
                format!("{q}&status=pending"),
                lists::unban,
            ),
            Kind::Chatters => ("/api/cli/mod/chatters", q, lists::chatters),
        };
        let v = self.panel("GET", path, &query, None)?;
        read(&v).ok_or_else(|| tr("hsauth.err_odd_answer").to_string())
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
