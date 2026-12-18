//! what a refused panel call says. the server's english is never shown for an answer the terminal
//! knows: a missing tick on the login, a role only the broadcaster may give, a name twitch does not
//! know. the rest (a dead login, a permission to allow on the website, going too fast) is `explain`'s.

use crate::hsauth::explain;
use heatsync_core::i18n::tr;
use serde_json::Value;

pub(crate) fn refusal(status: u16, v: &Value, base: &str) -> String {
    let code = v.get("error_code").and_then(Value::as_str);
    let err = v.get("error").and_then(Value::as_str).unwrap_or("");
    let relink = v.get("relink_required").and_then(Value::as_bool) == Some(true);
    if relink
        || matches!(
            code,
            Some("cli_token_invalid" | "consent_outdated" | "relink_required")
        )
    {
        return explain(status, v, base);
    }
    if code == Some("scope_missing") {
        return match v.get("scope").and_then(Value::as_str) {
            Some("chat") => tr("hsauth.scope_chat"),
            _ => tr("panel.scope"),
        }
        .into();
    }
    match status {
        403 if err.contains("broadcaster") => tr("panel.broadcaster_only").into(),
        403 => tr("hsauth.err_not_mod").into(),
        404 if err == "gone" => tr("panel.held_gone").into(),
        404 => tr("panel.unknown").into(),
        _ => explain(status, v, base),
    }
}
