//! a tab's kick leg nobody typed: the site's one rule (`shared/kick-leg.vectors.json`, run by
//! `core/tests/kick_leg_vectors.rs`). a twitch tab used to grow a kick leg of the same name whenever
//! a kick channel of that name existed, and kick lets anyone hold a name: a streamer's tab ended up
//! sending into an empty room. a leg is GUESSED when it carries the twitch name and was not typed;
//! a guessed leg stays only if that kick channel is a streamer (`/api/live/info`'s `streamer`: live,
//! has streamed, or verified). a typed leg, or one with its own name (a linked account), is never judged.

/// a tab entry as far as this rule reads it.
#[derive(Clone, Copy, Debug)]
pub struct Entry<'a> {
    pub twitch: &'a str,
    pub kick: &'a str,
    /// the kick leg was typed by a person.
    pub explicit: bool,
}

/// the kick leg is there, is the twitch name, and nobody asked for it.
pub fn guessed(e: &Entry) -> bool {
    !e.kick.is_empty() && !e.explicit && e.kick.to_lowercase() == e.twitch.to_lowercase()
}

/// does the leg stay? `streamer` is the channel's answer (`None`: kick did not say). `adopt` = the leg is
/// only proposed: taken on a yes alone, never on a maybe. otherwise it is already saved: dropped on a
/// conclusive no alone, never on a maybe. anything that is not a guessed leg is kept.
pub fn keep(e: &Entry, streamer: Option<bool>, adopt: bool) -> bool {
    if adopt {
        return streamer == Some(true);
    }
    !guessed(e) || streamer != Some(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e<'a>(twitch: &'a str, kick: &'a str, explicit: bool) -> Entry<'a> {
        Entry {
            twitch,
            kick,
            explicit,
        }
    }

    #[test]
    fn only_a_leg_that_copies_the_twitch_name_untyped_is_a_guess() {
        assert!(guessed(&e("x_7", "x_7", false)));
        assert!(guessed(&e("X_7", "x_7", false)));
        assert!(!guessed(&e("x_7", "x_7", true)));
        assert!(!guessed(&e("x_7", "x_7cow", false)));
        assert!(!guessed(&e("x_7", "", false)));
        assert!(!guessed(&e("", "x_7", false)));
    }

    #[test]
    fn a_conclusive_no_drops_a_guess_and_a_maybe_keeps_it() {
        let g = e("a", "a", false);
        assert!(!keep(&g, Some(false), false));
        assert!(keep(&g, Some(true), false));
        assert!(keep(&g, None, false));
        assert!(keep(&e("a", "a", true), Some(false), false), "typed");
    }

    #[test]
    fn a_proposed_leg_is_taken_on_a_yes_alone() {
        let g = e("a", "", false);
        assert!(keep(&g, Some(true), true));
        assert!(!keep(&g, Some(false), true));
        assert!(!keep(&g, None, true));
    }
}
