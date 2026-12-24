//! after a heatsync follow, the same person's page on the other platform: the twitch and kick names
//! the site's own answer already carried (it leaves out a link the person keeps private). nothing is
//! looked up, followed or kept: the page's address is offered and that is all.

use serde_json::Value;

use crate::Platform;

/// the names the site's answer linked to a person, as it sent them.
#[derive(Debug, Default, PartialEq)]
pub struct Linked {
    pub twitch: Option<String>,
    pub kick: Option<String>,
}

impl Linked {
    /// the two names out of an answer's object, under the keys that answer uses.
    pub fn of(o: &Value, twitch: &str, kick: &str) -> Self {
        let get = |k: &str| o.get(k).and_then(Value::as_str).map(str::to_owned);
        Linked {
            twitch: get(twitch),
            kick: get(kick),
        }
    }

    /// the page to offer next to a follow that came from `from`: the other of twitch and kick, when
    /// a name is linked and passes that platform's own rule. the address is built here, never taken
    /// from the answer.
    pub fn offer(&self, from: Platform) -> Option<(Platform, String)> {
        [
            (Platform::Twitch, &self.twitch),
            (Platform::Kick, &self.kick),
        ]
        .into_iter()
        .filter(|(p, _)| *p != from)
        .find_map(|(p, name)| {
            let url = crate::chanurl::stream(p, &name.as_deref()?.to_ascii_lowercase())?;
            Some((p, url))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn linked(twitch: Option<&str>, kick: Option<&str>) -> Linked {
        Linked {
            twitch: twitch.map(Into::into),
            kick: kick.map(Into::into),
        }
    }

    #[test]
    fn the_other_platforms_page_is_offered_from_the_names_the_answer_carried() {
        let l = Linked::of(
            &json!({"twitch_username": "Bob_TV", "kick_username": "bob-k"}),
            "twitch_username",
            "kick_username",
        );
        assert_eq!(
            l.offer(Platform::Twitch),
            Some((Platform::Kick, "https://kick.com/bob-k".into()))
        );
        assert_eq!(
            l.offer(Platform::Kick),
            Some((Platform::Twitch, "https://www.twitch.tv/bob_tv".into()))
        );
    }

    #[test]
    fn nothing_is_offered_without_a_linked_name_or_for_the_platform_it_came_from() {
        let o = json!({"twitch_username": "bob", "kick_username": null});
        let l = Linked::of(&o, "twitch_username", "kick_username");
        assert_eq!(l.offer(Platform::Twitch), None, "only twitch is linked");
        assert_eq!(
            l.offer(Platform::Youtube).map(|o| o.0),
            Some(Platform::Twitch)
        );
        assert_eq!(Linked::default().offer(Platform::Twitch), None);
        assert_eq!(
            Linked::of(&json!({}), "twitch_username", "kick_username"),
            Linked::default()
        );
    }

    #[test]
    fn a_weird_name_makes_no_address_and_cannot_break_one() {
        for bad in [
            "",
            "a/b",
            "a b",
            "a?x=1",
            "..",
            "a#b",
            "bob\x1b[31m",
            "é",
            &"a".repeat(80),
        ] {
            assert_eq!(
                linked(None, Some(bad)).offer(Platform::Twitch),
                None,
                "{bad:?}"
            );
            assert_eq!(
                linked(Some(bad), None).offer(Platform::Kick),
                None,
                "{bad:?}"
            );
        }
    }
}
