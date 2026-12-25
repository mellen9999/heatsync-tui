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

/// heatsync's own hosts: the app origin and its cdn. whole hosts only (`heatsync.org.evil.example` is nobody's).
fn ours_host(h: &str) -> bool {
    h == "heatsync.org" || h.ends_with(".heatsync.org")
}

/// the host of an `https://` address, lowercase, or `None` for anything that is no plain host (userinfo, a port,
/// stray delimiters: the classic ways to make one host read as another).
fn host_of(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://")?;
    let host = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
    let plain = !host.is_empty()
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-');
    plain.then(|| host.to_ascii_lowercase())
}

/// the provider of a copy heatsync keeps of another provider's emote: `/e/<provider>/<id>` on its own hosts (the
/// site's emote mirror). the picture is the provider's, only the disk is ours. `/e/hs/..` and any other path
/// on our hosts is none of these.
fn mirror_of(path: &str) -> Option<&'static str> {
    let (provider, id) = path.strip_prefix("/e/")?.split_once('/')?;
    if id.is_empty() {
        return None;
    }
    Some(match provider {
        "7tv" => "7tv",
        "bttv" => "bttv",
        "ffz" => "ffz",
        "twitch" => "twitch",
        "kick" => "kick",
        "yt" => "youtube",
        _ => return None,
    })
}

/// the provider a picture's address names: its own cdn's, heatsync's mirror of one's, or `heatsync` when the
/// picture is literally on heatsync's own servers (an upload). `None` for any other address: an emote nothing
/// names has no provider, and is never called heatsync by default.
pub fn of_url(url: &str) -> Option<&'static str> {
    if url.starts_with('/') && !url.starts_with("//") {
        return Some(mirror_of(url).unwrap_or("heatsync"));
    }
    let host = host_of(url)?;
    let by = |d: &str| host == d || host.ends_with(&format!(".{d}"));
    if ours_host(&host) {
        let path = &url["https://".len() + host.len()..];
        return Some(mirror_of(path).unwrap_or("heatsync"));
    }
    Some(if by("7tv.app") {
        "7tv"
    } else if by("betterttv.net") {
        "bttv"
    } else if by("frankerfacez.com") {
        "ffz"
    } else if by("jtvnw.net") {
        "twitch"
    } else if by("kick.com") {
        "kick"
    } else if by("ggpht.com") || by("googleusercontent.com") {
        "youtube"
    } else {
        return None;
    })
}

/// what an emote really is: its provider, or `None` when nothing says. the provider an emote carries is a claim,
/// honoured when it names a real provider (a set is built per provider, a ticket's refs are vouched for by the
/// server); the claims `heatsync`, `hs`, `inventory`, `upload`, an empty one and any other word are only
/// claims: the address decides, so a saved copy of a 7tv emote is 7tv's whoever sent it.
pub fn provider_of(e: &Emote) -> Option<&'static str> {
    match e.provider.to_ascii_lowercase().as_str() {
        "7tv" => Some("7tv"),
        "bttv" => Some("bttv"),
        "ffz" => Some("ffz"),
        "twitch" => Some("twitch"),
        "kick" => Some("kick"),
        "youtube" | "yt" => Some("youtube"),
        _ => of_url(&e.url),
    }
}

/// the words for an emote of `provider` (one of [`provider_of`]'s answers; anything else is no provider and
/// says nothing), from the global pool (`global`) or a room's own set, and `yours` when it is in your own
/// heatsync set: yours is a state of the emote, so it is said even when nothing says whose the picture is.
pub fn word(provider: &str, global: bool, yours: bool) -> String {
    let name = match provider {
        "7tv" | "bttv" | "ffz" | "kick" | "heatsync" | "youtube" | "twitch" => provider,
        _ => return if yours { "yours".into() } else { String::new() },
    };
    let base = match (name, global) {
        // heatsync's own set is one set: nothing global about it
        ("heatsync", _) => name.to_string(),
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
        word(provider_of(e).unwrap_or(""), global && !in_room, yours)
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
            // an inventory kind is a claim, not a provider: with no address to read it says nothing
            ("inventory", false, false, ""),
            ("upload", false, false, ""),
            ("odd", false, false, ""),
            ("", false, false, ""),
            ("odd", false, true, "yours"),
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

    /// a line's emote as a sender's app ships it: the ticket's answer, a history row, a dm
    fn ticketed(refs: serde_json::Value) -> Vec<Emote> {
        crate::proto::ticket_refs(&serde_json::json!({ "refs": refs })).expect("a ticket")
    }

    fn said(e: &Emote) -> String {
        EmoteSet::new().source_of(e, &[])
    }

    /// heatsync's own copy of another provider's emote, as the ticket's answer addresses it
    fn mirror(p: &str, id: &str) -> String {
        format!("https://heatsync.org/e/{p}/{id}")
    }

    #[test]
    fn a_person_and_a_bot_line_say_the_same_source_for_one_emote() {
        for (own_cdn, bot_mirror, word) in [
            (
                "https://cdn.7tv.app/emote/01ABC/1x.webp",
                mirror("7tv", "01ABC"),
                "7tv",
            ),
            (
                "https://cdn.betterttv.net/emote/5f1b/1x.webp",
                mirror("bttv", "5f1b"),
                "bttv",
            ),
            (
                "https://cdn.frankerfacez.com/emote/9/1",
                mirror("ffz", "9"),
                "ffz",
            ),
            (
                "https://static-cdn.jtvnw.net/emoticons/v2/25/default/dark/3.0",
                mirror("twitch", "25"),
                "twitch",
            ),
            (
                "https://files.kick.com/emotes/4/fullsize",
                mirror("kick", "4"),
                "kick",
            ),
        ] {
            // a person's line: the picture off its own cdn, filed under its provider
            let person = Emote {
                url: own_cdn.into(),
                ..emote("claude", word)
            };
            // a bot's: the same emote through a ticket, claimed as heatsync's saved copy, with no provider
            // at all, and under the table's own words for a saved copy
            let bots = ticketed(serde_json::json!({
                "a": {"p": "hs", "id": "x", "url": bot_mirror},
                "b": {"provider": "heatsync", "url": bot_mirror},
                "c": {"url": own_cdn},
                "d": {"provider": "inventory", "url": own_cdn},
                "e": {"provider": "upload", "url": bot_mirror},
            }));
            assert_eq!(bots.len(), 5, "{word}");
            let want = if word == "twitch" { "twitch sub" } else { word };
            assert_eq!(said(&person), want, "person {word}");
            for b in &bots {
                assert_eq!(said(b), want, "bot {} {word}", b.name);
            }
        }
    }

    #[test]
    fn heatsync_is_said_only_for_what_heatsync_hosts() {
        let bots = ticketed(serde_json::json!({
            "up": {"provider": "hs", "url": "https://cdn.heatsync.org/uploads/a.webp"},
            "up2": {"url": "https://heatsync.org/uploads/a.webp"},
            "hs": {"p": "hs", "id": "x", "url": "https://heatsync.org/e/hs/abc"},
            "mine": {"provider": "inventory", "url": "https://cdn.heatsync.org/uploads/b.webp"},
        }));
        assert_eq!(bots.len(), 4);
        for b in &bots {
            assert_eq!(said(b), "heatsync", "{}", b.name);
        }
    }

    #[test]
    fn an_emote_nothing_names_says_nothing_and_never_heatsync() {
        let bots = ticketed(serde_json::json!({
            "none": {"url": "https://example.com/x.png"},
            "claim": {"p": "hs", "id": "x", "url": "https://example.com/x.png"},
            "look": {"provider": "heatsync", "url": "https://cdn.heatsync.org.evil.example/uploads/a.webp"},
            "odd": {"provider": "odd", "url": "https://example.com/y.png"},
            "mir": {"provider": "heatsync", "url": "https://evil.example/e/7tv/01ABC"},
        }));
        assert_eq!(bots.len(), 5);
        for b in &bots {
            assert_eq!(said(b), "", "{}", b.name);
        }
        // yours is a state, not a provider
        let mine = bots[0].clone();
        assert_eq!(
            EmoteSet::new().source_of(&mine, std::slice::from_ref(&mine)),
            "yours"
        );
    }

    #[test]
    fn a_sent_dm_ref_claims_heatsync_only_for_a_picture_heatsync_hosts() {
        let mk = |name: &str, provider: &str, url: &str| Emote {
            url: url.into(),
            ..emote(name, provider)
        };
        let mine = [
            mk("Saved", "inventory", &mirror("7tv", "01ABC")),
            mk("Up", "inventory", "https://cdn.heatsync.org/uploads/a.webp"),
            mk("Odd", "inventory", "https://example.com/x.png"),
        ];
        let (_, refs) = EmoteSet::new().dm_ship("Saved Up Odd", &mine);
        assert_eq!(refs["Saved"]["provider"], "7tv");
        assert_eq!(refs["Up"]["provider"], "heatsync");
        assert!(refs.get("Odd").is_none(), "nothing names it: no claim");
    }
}
