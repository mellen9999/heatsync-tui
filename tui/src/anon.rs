//! what heatsync takes from someone who is not logged in: the public name lookup (`/follow <name>`
//! with no account), the anonymous feed post (`/op`, `/re`, the feed tab's composer) and a report of a
//! post or a person (every reason; queue only for the moderators, never a hide). no token is
//! ever attached: the site files a post from a bearer it cannot verify as a refusal, and anonymous means
//! no identity at all. the site paces these per address and answers 429 with how long to wait.

use crate::hsauth::{base_url, explain, Transport};
use heatsync_core::crossfollow::Linked;
use heatsync_core::feedact as fa;
use heatsync_core::i18n::{tr, trf};
use heatsync_core::{posttickets as pt, social};
use serde_json::Value;
use std::sync::Arc;

/// what one public read of a post came to.
pub(crate) enum Read {
    Post(Value),
    /// the site says there is no such post: it leaves a device list.
    Gone,
    /// no answer, or one that cannot be used: it stays.
    Failed,
}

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

    /// who a twitch login is: the id a follow takes, the name to show and the accounts the site linked
    /// to them. Ok(None) = nobody by that name.
    pub(crate) fn lookup(&self, login: &str) -> Result<Option<(String, String, Linked)>, String> {
        if !plain_login(login) {
            return Ok(None);
        }
        match self.call("GET", &format!("/api/lookup/twitch/{login}"), None)? {
            (200, v) => Ok(social::public_lookup(&v)
                .map(|(id, name)| (id, name, Linked::of(&v, "twitchUsername", "kickUsername")))),
            (404, _) => Ok(None),
            (st, v) => Err(self.words(st, &v)),
        }
    }

    /// who a kick channel is on heatsync, for a follow kept on this machine: `GET /api/profile/<name>?platform=kick`
    /// (public, the read a card makes). Ok(Some) = the `kick_<digits>` id the live read takes for a kick name;
    /// Ok(None) = no profile, or one under an id that is not a kick channel's. Err = no answer, or slow down.
    pub(crate) fn kick_id(&self, slug: &str) -> Result<Option<String>, String> {
        if !heatsync_core::livedots::askable(heatsync_core::Platform::Kick, slug) {
            return Ok(None);
        }
        match self.call("GET", &format!("/api/profile/{slug}?platform=kick"), None)? {
            (200, v) => Ok(heatsync_core::kickfollows::kick_id(&v["profile"]["id"])),
            (404, _) => Ok(None),
            (st, v) => Err(self.words(st, &v)),
        }
    }

    /// one post by its id from the public message route (the saved list of a reader with no account keeps ids).
    pub(crate) fn message(&self, id: &str) -> Read {
        if !heatsync_core::posttickets::plain_id(id) {
            return Read::Gone;
        }
        match self.call("GET", &format!("/api/messages/{id}"), None) {
            Ok((200, v)) => Read::Post(v),
            Ok((404, _)) => Read::Gone,
            _ => Read::Failed,
        }
    }

    /// a feed post with no account; a reply names the post it answers. Ok(Some) = the post's id and the key
    /// the site handed back for it: whoever holds it can edit or delete the post (see [`Anon::edit_post`]).
    pub(crate) fn feed_post(
        &self,
        text: &str,
        reply_to: Option<&str>,
        refs: serde_json::Map<String, Value>,
    ) -> Result<Option<(String, String)>, String> {
        let body = social::post_body(text, reply_to, refs);
        match self.call("POST", "/api/messages", Some(&body))? {
            (200, v) => Ok(pt::from_answer(&v)),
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

    /// one call on a post of this machine's, with its key. Err = the status (0 = nothing answered) and the
    /// words; a refusal for a key the site does not know says only this machine could have done it.
    fn owned(
        &self,
        method: &str,
        id: &str,
        secret: &str,
        body: Option<&Value>,
    ) -> Result<Value, (u16, String)> {
        if !pt::plain_id(id) || !pt::plain_secret(secret) {
            return Err((400, tr("feedact.post_gone").into()));
        }
        let url = format!("{}{}", self.base, pt::path(id));
        match self
            .t
            .call_with_headers(method, &url, None, body, &[(pt::HEADER, secret)])
            .map_err(|e| (0, e))?
        {
            (200, v) => Ok(v),
            (st, v) => Err((
                st,
                match fa::own_refusal(st, &v) {
                    Some(key) => tr(key).into(),
                    None if st == 403 => tr("feedact.device_key").into(),
                    None => self.words(st, &v),
                },
            )),
        }
    }

    /// the post says this now (its first ten minutes).
    pub(crate) fn edit_post(
        &self,
        id: &str,
        secret: &str,
        text: &str,
    ) -> Result<(), (u16, String)> {
        self.owned("PATCH", id, secret, Some(&fa::edit_body(text)))
            .map(|_| ())
    }

    /// the post is taken down for everyone.
    pub(crate) fn delete_post(&self, id: &str, secret: &str) -> Result<(), (u16, String)> {
        self.owned("DELETE", id, secret, None).map(|_| ())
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

    fn key() -> String {
        "K".repeat(43)
    }

    #[test]
    fn a_post_hands_back_its_key_and_an_account_post_has_none() {
        let f = Fake::new(vec![
            Ok((
                200,
                json!({"success": true, "message": {"base36_id": "k3x9"}, "owner_ticket": key()}),
            )),
            Ok((
                200,
                json!({"success": true, "message": {"base36_id": "k3x9"}}),
            )),
        ]);
        let a = anon(&f);
        assert_eq!(
            a.feed_post("gm", None, Default::default()).unwrap(),
            Some(("k3x9".into(), key()))
        );
        assert_eq!(a.feed_post("gm", None, Default::default()).unwrap(), None);
    }

    #[test]
    fn an_edit_and_a_delete_carry_the_key_and_never_a_bearer() {
        let f = Fake::new(vec![Ok((200, json!({}))), Ok((200, json!({})))]);
        let a = anon(&f);
        a.edit_post("k3x9", &key(), "new words").unwrap();
        a.delete_post("k3x9", &key()).unwrap();
        let seen = f.seen.lock().unwrap();
        assert_eq!(seen[0].0, "PATCH");
        assert_eq!(seen[0].1, "https://h.test/api/anon-posts/k3x9");
        assert_eq!(seen[0].3, Some(json!({"content": "new words"})));
        assert_eq!(seen[1].0, "DELETE");
        assert!(seen.iter().all(|s| s.2.is_none()));
        let h = f.headers.lock().unwrap();
        assert_eq!(h[0], [("X-Owner-Ticket".to_string(), key())]);
        assert_eq!(h[1], [("X-Owner-Ticket".to_string(), key())]);
    }

    #[test]
    fn a_wrong_key_says_only_this_machine_can_and_a_late_edit_says_late() {
        let f = Fake::new(vec![
            Ok((
                403,
                json!({"error": "that post is not yours to edit from this device"}),
            )),
            Ok((
                403,
                json!({"error": "edit window expired", "window_ms": 600_000}),
            )),
            Ok((410, json!({"error": "message already deleted"}))),
        ]);
        let a = anon(&f);
        assert_eq!(
            a.edit_post("k3x9", &key(), "x").unwrap_err(),
            (403, tr("feedact.device_key").to_string())
        );
        assert_eq!(
            a.edit_post("k3x9", &key(), "x").unwrap_err(),
            (403, tr("feedact.edit_late").to_string())
        );
        assert_eq!(a.delete_post("k3x9", &key()).unwrap_err().0, 410);
    }

    #[test]
    fn a_key_or_id_the_site_would_not_take_never_leaves() {
        let f = Fake::new(vec![]);
        let a = anon(&f);
        assert!(a.delete_post("k3x9", "short").is_err());
        assert!(a.delete_post("../x", &key()).is_err());
        assert!(f.seen.lock().unwrap().is_empty());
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
        assert_eq!(
            a.lookup("amy").unwrap(),
            Some(("123".into(), "Amy".into(), Linked::default()))
        );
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
