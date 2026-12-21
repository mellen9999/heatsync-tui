//! the accounts one streamer holds on the three platforms, as the site's profile route answers
//! them (`/api/profile/<name>?platform=…`, the one the site and the desktop app read too). a tab
//! that merges them is `T+K+Y`.
//!
//! only what the route names is taken: a platform it names nothing for stays empty, never guessed
//! from the same name (a stranger can hold that name on kick or youtube). each name must be a
//! shape a tab can hold (`tablegs`), so a hostile or broken answer opens nothing.

use crate::{tablegs, ytname, Platform};
use serde_json::Value;

/// one streamer's accounts. a platform the profile does not name is `None`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Accounts {
    pub twitch: Option<String>,
    pub kick: Option<String>,
    /// a tab name: an `@handle` (the profile keeps a bare name), else a `UC` channel id.
    pub youtube: Option<String>,
}

fn name(v: &Value, key: &str, p: Platform) -> Option<String> {
    let n = v.get(key)?.as_str()?.trim().to_ascii_lowercase();
    tablegs::value_ok(p, &n).then_some(n)
}

impl Accounts {
    /// the accounts of a profile answer (`{"profile": {…}}`, or the profile itself).
    pub fn from_profile(v: &Value) -> Accounts {
        let p = v.get("profile").unwrap_or(v);
        // youtube: the handle first, else the channel id, as the site does
        let youtube = ["youtube_username", "youtube_channel_id"]
            .iter()
            .filter_map(|k| p.get(k)?.as_str())
            .map(ytname::account_name)
            .find_map(|n| ytname::name(&n).filter(|n| n.starts_with('@') || ytname::channel_id(n)));
        Accounts {
            twitch: name(p, "twitch_username", Platform::Twitch),
            kick: name(p, "kick_username", Platform::Kick),
            youtube,
        }
    }

    /// the legs, twitch then kick then youtube.
    pub fn legs(&self) -> Vec<(Platform, String)> {
        [
            (Platform::Twitch, &self.twitch),
            (Platform::Kick, &self.kick),
            (Platform::Youtube, &self.youtube),
        ]
        .into_iter()
        .filter_map(|(p, n)| n.clone().map(|n| (p, n)))
        .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_profile_names_its_three_accounts() {
        let a = Accounts::from_profile(&json!({"profile": {
            "twitch_username": "ZackRawrr", "kick_username": "asmongold",
            "youtube_username": "Asmongold", "youtube_channel_id": null
        }}));
        assert_eq!(
            a.legs(),
            [
                (Platform::Twitch, "zackrawrr".to_string()),
                (Platform::Kick, "asmongold".to_string()),
                (Platform::Youtube, "@Asmongold".to_string()),
            ]
        );
    }

    #[test]
    fn a_bare_youtube_name_is_a_handle_even_at_video_id_length() {
        let a = Accounts::from_profile(
            &json!({"twitch_username": "x", "youtube_username": "kripparrian"}),
        );
        assert_eq!(a.youtube.as_deref(), Some("@kripparrian"));
    }

    #[test]
    fn no_handle_falls_back_to_the_channel_id() {
        let id = "UCeBMccz-PDZf6OB4aV6a3eA";
        let a = Accounts::from_profile(
            &json!({"profile": {"youtube_username": null, "youtube_channel_id": id}}),
        );
        assert_eq!(a.youtube.as_deref(), Some(id));
    }

    #[test]
    fn a_platform_the_profile_leaves_out_stays_out_and_junk_opens_nothing() {
        let a = Accounts::from_profile(&json!({"profile": {
            "twitch_username": "xqc", "kick_username": "bad name!", "youtube_username": "a b"
        }}));
        assert_eq!(a.legs(), [(Platform::Twitch, "xqc".to_string())]);
        assert!(Accounts::from_profile(&json!({"error": "nope"}))
            .legs()
            .is_empty());
        assert!(Accounts::from_profile(&json!(null)).legs().is_empty());
    }
}
