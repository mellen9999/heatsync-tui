//! where an emote comes from, in the words every app says: the label that sits beside the box while an
//! emote is the word under the cursor, and the one a list row may carry. the table is data in one place so
//! the site, the extension and the desktop app can say the same. lowercase, the site's own wording
//! (`EMOTE_SOURCE_LABELS` in its helpers.js) made plain: `7tv`, `bttv`, `ffz`, `twitch`, `kick`, `heatsync`.
//!
//! the source is read off the emote itself: its provider, whether it came from the pooled global set or the
//! room's own, and whether it is in your own heatsync set. a twitch emote that is not global is the room's
//! (subscriber, bits, follower: a sub's).

use super::*;
use crate::law;

/// the word for an emoji (it is no [`Emote`]: a unicode character, no provider)
pub const EMOJI: &str = "emoji";

/// the words for an emote of `provider`, from the global pool (`global`) or a room's own set, and `yours` when
/// it is in your own heatsync set.
pub fn word(provider: &str, global: bool, yours: bool) -> String {
    let name = match provider {
        "7tv" | "bttv" | "ffz" | "kick" | "heatsync" | "youtube" | "twitch" => provider,
        // the site's inventory kinds all mean "heatsync": yours, saved
        "inventory" => "heatsync",
        // a provider this table has not been taught: its own name, never a wrong one
        other => other,
    };
    let base = match (provider, global) {
        // heatsync's own set is one set: nothing global about it
        ("heatsync" | "inventory", _) => name.to_string(),
        // a twitch emote of the room is a sub's (subscriber, bits, follower); the pool is twitch global
        ("twitch", false) => "twitch sub".to_string(),
        (_, true) => format!("{name} global"),
        (_, false) => name.to_string(),
    };
    match (yours, name) {
        (true, "heatsync") => "yours".to_string(),
        (true, _) => format!("{base} · yours"),
        (false, _) => base,
    }
}

impl EmoteSet {
    /// the words for where `e` comes from in this room: the pool or the room's own set (read off what is held
    /// here, and the emote's own stamp), and yours when it is in `mine`.
    pub fn source_of(&self, e: &Emote, mine: &[Emote]) -> String {
        let k = law::key_of(e);
        let yours = mine.iter().any(|m| law::key_of(m) == k);
        let global = e.global || self.globals.values().any(|g| law::key_of(g) == k);
        // the room's own copy of a name outranks the pool's: it is the room's if the room holds it
        let in_room = self.room.names.values().any(|r| law::key_of(r) == k);
        word(&e.provider, global && !in_room, yours)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn emote(name: &str, provider: &str) -> Emote {
        Emote {
            name: name.into(),
            url: format!("https://cdn/{provider}/{name}"),
            provider: provider.into(),
            id: format!("{provider}-{name}"),
            animated: false,
            zero_width: false,
            global: false,
            kind: Default::default(),
            season: None,
            pop: 0,
            real: None,
        }
    }

    #[test]
    fn every_source_has_its_words() {
        for (provider, global, yours, said) in [
            ("heatsync", false, false, "heatsync"),
            ("heatsync", true, false, "heatsync"),
            ("7tv", false, false, "7tv"),
            ("7tv", true, false, "7tv global"),
            ("bttv", false, false, "bttv"),
            ("bttv", true, false, "bttv global"),
            ("ffz", false, false, "ffz"),
            ("ffz", true, false, "ffz global"),
            ("twitch", false, false, "twitch sub"),
            ("twitch", true, false, "twitch global"),
            ("kick", false, false, "kick"),
            ("kick", true, false, "kick global"),
            ("youtube", false, false, "youtube"),
            ("heatsync", false, true, "yours"),
            ("7tv", false, true, "7tv · yours"),
            ("twitch", false, true, "twitch sub · yours"),
            ("inventory", false, false, "heatsync"),
            ("odd", false, false, "odd"),
        ] {
            assert_eq!(
                word(provider, global, yours),
                said,
                "{provider} {global} {yours}"
            );
        }
        assert_eq!(EMOJI, "emoji");
    }

    #[test]
    fn a_set_reads_the_pool_the_room_and_yours_off_what_it_holds() {
        let kappa = emote("Kappa", "twitch");
        let pepe = emote("Pepe", "7tv");
        let sub = emote("SubHype", "twitch");
        let mine = emote("Mine", "heatsync");
        let mut set = EmoteSet::from_list([sub.clone(), pepe.clone()]);
        set.merge(EmoteSet::from_global_list([kappa.clone()]));
        assert_eq!(set.source_of(&kappa, &[]), "twitch global");
        assert_eq!(set.source_of(&sub, &[]), "twitch sub");
        assert_eq!(set.source_of(&pepe, &[]), "7tv");
        assert_eq!(set.source_of(&mine, std::slice::from_ref(&mine)), "yours");
        // an emote stamped global (the pooled list) is global even when read alone
        let stamped = Emote {
            global: true,
            ..emote("Wide", "7tv")
        };
        assert_eq!(EmoteSet::new().source_of(&stamped, &[]), "7tv global");
    }
}
