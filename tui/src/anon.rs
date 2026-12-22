//! what heatsync takes from someone who is not logged in: the public name lookup (`/follow <name>`
//! with no account), the anonymous feed post (`/op`, `/re`, the feed tab's composer) and a report of a
//! post or a person (every reason; queue only for the moderators, never a hide). no token is
//! ever attached: the site files a post from a bearer it cannot verify as a refusal, and anonymous means
//! no identity at all. the site paces these per address and answers 429 with how long to wait.

use crate::hsauth::{base_url, explain, Transport};
use heatsync_core::i18n::trf;
use heatsync_core::social;
use serde_json::Value;
use std::sync::Arc;

pub(crate) struct Anon {
    base: String,
    t: Arc<dyn Transport>,
}

/// a twitch login, the one shape that goes into a lookup path.
fn plain_login(s: &str) -> bool {
    !s.is_empty() && s.len() <= 25 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

impl Anon {
    /// the server this run talks to (`HEATSYNC_URL` or heatsync.org). Err = words.
    pub(crate) fn new(t: Arc<dyn Transport>) -> Result<Anon, String> {
        Ok(Anon {
            base: base_url()?,
            t,
        })
    }

    fn call(&self, method: &str, path: &str, body: Option<&Value>) -> Result<(u16, Value), String> {
        self.t
            .call(method, &format!("{}{path}", self.base), None, body)
    }

    /// who a twitch login is: the id a follow takes and the name to show. Ok(None) = nobody by that
    /// name.
    pub(crate) fn lookup(&self, login: &str) -> Result<Option<(String, String)>, String> {
        if !plain_login(login) {
            return Ok(None);
        }
        match self.call("GET", &format!("/api/lookup/twitch/{login}"), None)? {
            (200, v) => Ok(social::public_lookup(&v)),
            (404, _) => Ok(None),
            (st, v) => Err(self.words(st, &v)),
        }
    }

    /// a feed post with no account; a reply names the post it answers.
    pub(crate) fn feed_post(
        &self,
        text: &str,
        reply_to: Option<&str>,
        refs: serde_json::Map<String, Value>,
    ) -> Result<(), String> {
        let body = social::post_body(text, reply_to, refs);
        match self.call("POST", "/api/messages", Some(&body))? {
            (200, _) => Ok(()),
            (st, v) => Err(self.words(st, &v)),
        }
    }

    /// a report with no account: the site's no-account door, the body the account door takes. Ok = the
    /// answer (it says when the same report was already filed).
    pub(crate) fn report(&self, body: &Value) -> Result<Value, String> {
        match self.call("POST", "/api/report/anon", Some(body))? {
            (200, v) => Ok(v),
            (st, v) => Err(self.words(st, &v)),
        }
    }

    fn words(&self, st: u16, v: &Value) -> String {
        match (st, social::anon_wait(v)) {
            (429, Some(wait)) => trf("input.anon_slow", &[("wait", &wait)]),
            _ => explain(st, v, &self.base),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hsauth::testkit::Fake;
    use serde_json::json;

    fn anon(f: &Arc<Fake>) -> Anon {
        Anon {
            base: "https://h.test".into(),
            t: f.clone(),
        }
    }

    #[test]
    fn a_post_carries_no_token_and_the_documented_body() {
        let f = Fake::new(vec![
            Ok((200, json!({"success": true}))),
            Ok((200, json!({}))),
        ]);
        let a = anon(&f);
        a.feed_post("gm", None, Default::default()).unwrap();
        a.feed_post("agreed", Some("abc12"), Default::default())
            .unwrap();
        let seen = f.seen.lock().unwrap();
        assert_eq!(seen[0].0, "POST");
        assert_eq!(seen[0].1, "https://h.test/api/messages");
        assert_eq!(seen[0].2, None, "no bearer, ever");
        assert_eq!(seen[0].3, Some(json!({"content": "gm"})));
        assert_eq!(
            seen[1].3,
            Some(json!({"content": "agreed", "reply_to": "abc12"}))
        );
    }

    #[test]
    fn the_anonymous_wall_says_how_long_in_the_readers_language() {
        let f = Fake::new(vec![Ok((
            429,
            json!({"error": "slow", "code": "anon_slow_down", "resetIn": 44.2}),
        ))]);
        let e = anon(&f)
            .feed_post("gm", None, Default::default())
            .unwrap_err();
        assert!(e.contains("45s"), "{e}");
    }

    #[test]
    fn another_refusal_is_explained_not_swallowed() {
        let f = Fake::new(vec![Ok((
            429,
            json!({"error": "Rate limit", "resetIn": 3}),
        ))]);
        let e = anon(&f)
            .feed_post("gm", None, Default::default())
            .unwrap_err();
        assert!(!e.is_empty() && !e.contains("3s"), "{e}");
    }

    #[test]
    fn a_report_carries_no_token_and_the_body_the_account_door_takes() {
        let f = Fake::new(vec![Ok((200, json!({"success": true})))]);
        let body = heatsync_core::feedact::report_body("k3x9", "doxxing", "his address");
        anon(&f).report(&body).unwrap();
        let seen = f.seen.lock().unwrap();
        assert_eq!(seen[0].0, "POST");
        assert_eq!(seen[0].1, "https://h.test/api/report/anon");
        assert_eq!(seen[0].2, None, "no bearer, ever");
        assert_eq!(seen[0].3, Some(body));
    }

    #[test]
    fn a_lookup_needs_no_token_and_a_plain_login() {
        let f = Fake::new(vec![
            Ok((
                200,
                json!({"userId": "123", "displayName": "Amy", "username": "amy"}),
            )),
            Ok((404, json!({"error": "User not found"}))),
        ]);
        let a = anon(&f);
        assert_eq!(a.lookup("amy").unwrap(), Some(("123".into(), "Amy".into())));
        assert_eq!(a.lookup("ghost").unwrap(), None);
        // a name that is not a login never reaches a path
        for bad in ["", "a/b", "a b", "amy?x=1", "../x", &"a".repeat(26)] {
            assert_eq!(a.lookup(bad).unwrap(), None, "{bad}");
        }
        let seen = f.seen.lock().unwrap();
        assert_eq!(seen.len(), 2);
        assert_eq!(seen[0].1, "https://h.test/api/lookup/twitch/amy");
        assert_eq!(seen[0].2, None);
    }
}
