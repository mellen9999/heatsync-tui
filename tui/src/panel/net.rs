//! the panel's calls on the account (`/api/cli/mod/*`, scope modpanel).

use super::words::refusal;
use crate::hsauth::{Client, Outcome};
use crate::http::urlencode;
use heatsync_core::i18n::{tr, trf};
use heatsync_core::modpanel::{modes::Modes, Cmd};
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

    /// run one parsed panel command in `chan` (a twitch login) and say how it went.
    pub(crate) fn panel_cmd(&self, chan: &str, cmd: &Cmd) -> Outcome {
        let q = format!("channel={}", urlencode(chan));
        let said = |r: Result<String, String>| match r {
            Ok(text) => Outcome { ok: true, text },
            Err(text) => Outcome { ok: false, text },
        };
        match cmd {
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
