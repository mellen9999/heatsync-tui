//! who a name in a line's text is. `@name` is a tag; a bare name counts only when that someone has
//! spoken here. the boundary rule is the site's (see `names`), so a tagged name is found the same way
//! on every client.
//! bounded: a tab remembers the newest names it heard, no scan of the buffer per frame.

use crate::{Message, Platform};
use std::collections::{HashMap, HashSet};
use std::ops::Range;

/// names kept per tab before a quarter of them are shed (they return with their next line).
const CAP: usize = 2000;
/// the site's bare-name floor (names under 3 are never matched without an `@`).
const BARE_MIN: usize = 3;
const NAME_MAX: usize = 25;

/// everyday words that are never a bare mention, even when someone with that name speaks (the desktop
/// app's list; the site has none, so a chatter called `what` colours every "what" there). `@word`
/// is unaffected.
const STOP: &str = "the and you are for not but all any can has had her him his how its new now old see two way who did \
let put say she too use man own why yes yet off got run set try war win act add age air bad big end few \
that was with they this have from one were when what where whats which who whom while your yours yourself said there \
their theirs them these those some such here huh hmm oof will other about out many then would make like into more \
could than been being both people may down get come made over only just know take well very want because give most \
also back after work first even need much right think thing things does don isn wasn didn doesn couldn wouldn \
shouldn won ain dont cant wont thats hes shes youre theyre youve ive lets gonna wanna gotta kinda sorta before between \
during through under until against having each \
lol lmao lmfao omg wtf wth ngl tbh imo imho fyi idk ikr brb gtg yeah yea yep yup nah nope sure same true real fake \
bruh bro dude guys chat mods mod stream streamer game good nice best worst cool damn holy actually literally basically \
honestly seriously bot bots based cringe insane crazy sick wild huge small pog poggers kek lul ggs wow hey hello \
thanks thank please sorry congrats welcome night morning today tomorrow yesterday time year years day days week hour \
min sec guy girl kid dog cat food life love hate live dead lose lost play played playing watch watching look looks \
looking seen saw tell told talk ask asked keep stop start help wait coming going went gone still again never always \
ever maybe probably definitely absolutely";

fn stop(lower: &str) -> bool {
    static WORDS: std::sync::OnceLock<HashSet<&'static str>> = std::sync::OnceLock::new();
    WORDS
        .get_or_init(|| STOP.split_ascii_whitespace().collect())
        .contains(lower)
}

/// a character the site's `\w` takes: ascii letters, digits, underscore.
fn word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// one name inside a piece of text: all of it (with its `@`), whether it had one, and the name alone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub full: Range<usize>,
    pub at: bool,
    pub name: Range<usize>,
}

/// the names in `text`, the way the site marks them (`client/views/live-chat.js`,
/// `@([\w_]{1,25})\b|\b(known)\b`): `@` and a run of 1 to 25 word characters that ends at a word
/// edge is a tag, wherever the `@` sits; a whole run of 3 or more word characters is a candidate
/// bare name (the caller says whether anyone of that name has spoken). a run past 25 is no tag.
/// punctuation, `.` `,` `?` `-` and the rest, ends a name. no stop list: the site has none.
pub fn names(text: &str) -> Vec<Found> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let run = |from: usize| from + b[from..].iter().take_while(|c| word(**c)).count();
        if b[i] == b'@' {
            let end = run(i + 1);
            if (1..=NAME_MAX).contains(&(end - i - 1)) {
                out.push(Found {
                    full: i..end,
                    at: true,
                    name: i + 1..end,
                });
                i = end;
                continue;
            }
        } else if word(b[i]) && (i == 0 || !word(b[i - 1])) {
            let end = run(i);
            if end - i >= BARE_MIN {
                out.push(Found {
                    full: i..end,
                    at: false,
                    name: i..end,
                });
            }
            i = end;
            continue;
        }
        i += 1;
    }
    out
}

/// what a name's owner was last heard with: the line's own colour, and the id their paints hang off.
#[derive(Clone, Debug, PartialEq)]
pub struct Heard {
    /// the name as their lines write it.
    pub user: String,
    pub color: Option<String>,
    pub uid: Option<String>,
    /// when they were last heard (a count of lines noted in their platform), so a full book forgets the oldest.
    pub at: u64,
}

#[derive(Clone, Debug, Default)]
pub struct NameBook {
    by: HashMap<Platform, Book>,
}

/// one platform's names. found by lookup alone: a tag is looked up on every frame it is on screen.
#[derive(Clone, Debug, Default)]
struct Book {
    /// the lowercased name → how it was last heard
    heard: HashMap<Box<str>, Heard>,
    /// the lowercased name without its underscores → the one name it fits, none when two do
    loose: HashMap<Box<str>, Option<Box<str>>>,
    /// lines noted so far: the stamp the next name heard takes
    tick: u64,
}

impl Book {
    fn fit(&mut self, key: &str) {
        let k = loose(key);
        match self.loose.get_mut(k.as_str()) {
            None => {
                self.loose.insert(k.into_boxed_str(), Some(key.into()));
            }
            Some(one) => {
                if one.as_deref() != Some(key) {
                    *one = None;
                }
            }
        }
    }
}

/// a name with its underscores taken out: the site's loose match for a tag.
fn loose(name: &str) -> String {
    name.replace('_', "")
}

impl NameBook {
    /// a line landed: its sender is known here. events, notes and this app's own rows say nobody, bar a
    /// cheer or a redeem that carries the sender's own words: they spoke.
    pub fn note(&mut self, m: &Message) {
        let n = m.user.len();
        let spoke = m.note.as_ref().is_some_and(|e| {
            matches!(e.kind, crate::NoteKind::Cheer | crate::NoteKind::Redeem)
                && !m.text.trim().is_empty()
        });
        if (m.note.is_some() && !spoke)
            || m.extra.local
            || m.extra.send.is_some()
            || !m.extra.send_legs.is_empty()
            || !(1..=NAME_MAX).contains(&n)
            || !m
                .user
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'_')
        {
            return;
        }
        let key = m.user.to_ascii_lowercase();
        let known = self
            .by
            .get(&m.platform)
            .is_some_and(|b| b.heard.contains_key(key.as_str()));
        if self.len() >= CAP && !known {
            self.shed();
        }
        // a line that carries no id (a backfilled one) does not make a name forget the id an earlier line gave
        let uid = m.uid.clone().or_else(|| {
            self.by
                .get(&m.platform)
                .and_then(|b| b.heard.get(key.as_str()))
                .and_then(|h| h.uid.clone())
        });
        let book = self.by.entry(m.platform).or_default();
        book.tick += 1;
        let heard = Heard {
            user: m.user.clone(),
            color: m.color.clone(),
            uid,
            at: book.tick,
        };
        if !known {
            book.fit(&key);
        }
        book.heard.insert(key.into_boxed_str(), heard);
    }

    /// the quarter of the names heard longest ago go (they return with their next line); the loose index is made
    /// again from what is left. never an arbitrary quarter: a name whose lines are still on screen stays a person.
    fn shed(&mut self) {
        for book in self.by.values_mut() {
            let mut at: Vec<u64> = book.heard.values().map(|h| h.at).collect();
            let n = at.len() / 4;
            if n > 0 {
                let (_, &mut cut, _) = at.select_nth_unstable(n);
                book.heard.retain(|_, h| h.at >= cut);
            }
            book.loose.clear();
            let keys: Vec<Box<str>> = book.heard.keys().cloned().collect();
            for k in &keys {
                book.fit(k);
            }
        }
    }

    /// who `name` means in a line of `platform`: whoever of that name has spoken here; a bare name is never an everyday
    /// word; a tag (`at`) also finds the one chatter it differs from only by underscores (`@sleepy` for `sleepy__`), as
    /// the site does, and none when two chatters would both fit. unheard = None.
    pub fn find(&self, platform: Platform, name: &str, at: bool) -> Option<&Heard> {
        if name.len() > NAME_MAX {
            return None; // no name that long is ever kept
        }
        let lower = name.to_ascii_lowercase();
        if !at && stop(&lower) {
            return None;
        }
        let book = self.by.get(&platform)?;
        if let Some(h) = book.heard.get(lower.as_str()) {
            return Some(h);
        }
        if !at {
            return None;
        }
        let one = book.loose.get(loose(&lower).as_str())?.as_deref()?;
        book.heard.get(one)
    }

    pub fn len(&self) -> usize {
        self.by.values().map(|b| b.heard.len()).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(platform: Platform, user: &str) -> Message {
        Message {
            platform,
            user: user.into(),
            text: "hi".into(),
            color: None,
            badges: Vec::new(),
            id: None,
            gone: None,
            reply_to: None,
            note: None,
            extra: Default::default(),
            emotes: None,
            tags: Vec::new(),
            heat: 0.0,
            uid: None,
        }
    }

    #[test]
    fn a_cheer_or_a_redeem_with_words_makes_its_sender_heard_one_without_does_not() {
        use crate::{Note, NoteKind};
        let mut b = NameBook::default();
        let mut cheer = said(Platform::Twitch, "Bitty");
        cheer.color = Some("#ff0000".into());
        cheer.note = Some(Note {
            kind: NoteKind::Cheer,
            what: "cheered 100 bits".into(),
        });
        b.note(&cheer);
        assert_eq!(
            b.find(Platform::Twitch, "bitty", false)
                .map(|h| h.user.as_str()),
            Some("Bitty")
        );
        let mut quiet = said(Platform::Twitch, "Silent");
        quiet.text = "  ".into();
        quiet.note = Some(Note {
            kind: NoteKind::Redeem,
            what: "redeemed hydrate".into(),
        });
        b.note(&quiet);
        assert!(b.find(Platform::Twitch, "silent", false).is_none());
        let mut sub = said(Platform::Twitch, "Subby");
        sub.note = Some(Note {
            kind: NoteKind::Raid,
            what: "raiding".into(),
        });
        b.note(&sub);
        assert!(b.find(Platform::Twitch, "subby", false).is_none());
    }

    #[test]
    fn a_line_with_no_id_does_not_make_a_name_forget_the_id_an_earlier_line_gave() {
        let mut b = NameBook::default();
        let mut with = said(Platform::Twitch, "amy");
        with.uid = Some("77".into());
        b.note(&with);
        b.note(&said(Platform::Twitch, "amy"));
        let id = |b: &NameBook| {
            b.find(Platform::Twitch, "amy", false)
                .and_then(|h| h.uid.clone())
        };
        assert_eq!(id(&b).as_deref(), Some("77"));
        // a name never heard with an id stays without one
        b.note(&said(Platform::Twitch, "bob"));
        assert_eq!(
            b.find(Platform::Twitch, "bob", false)
                .and_then(|h| h.uid.clone()),
            None
        );
    }

    #[test]
    fn a_tag_finds_the_one_name_it_fits_without_underscores_and_none_when_two_fit() {
        let mut b = NameBook::default();
        for u in ["sleepy___", "ab_c", "a_bc"] {
            b.note(&said(Platform::Twitch, u));
        }
        let user = |n: &str| b.find(Platform::Twitch, n, true).map(|h| h.user.clone());
        assert_eq!(user("sleepy").as_deref(), Some("sleepy___"));
        assert_eq!(user("SLEEPY_").as_deref(), Some("sleepy___"));
        assert_eq!(user("abc"), None, "two fit");
        assert_eq!(
            user("ab_c").as_deref(),
            Some("ab_c"),
            "the exact one always"
        );
        assert_eq!(
            b.find(Platform::Twitch, "sleepy", false),
            None,
            "a bare name is exact"
        );
        assert_eq!(b.find(Platform::Kick, "sleepy", true), None);
    }

    #[test]
    fn the_same_chatter_again_never_makes_their_tag_ambiguous() {
        let mut b = NameBook::default();
        b.note(&said(Platform::Twitch, "sleepy__"));
        b.note(&said(Platform::Twitch, "Sleepy__"));
        assert!(b.find(Platform::Twitch, "sleepy", true).is_some());
    }

    #[test]
    fn a_full_book_forgets_the_longest_silent_never_a_recent_speaker() {
        let mut b = NameBook::default();
        b.note(&said(Platform::Twitch, "wollip"));
        for i in 0..CAP - 1 {
            b.note(&said(Platform::Twitch, &format!("user{i}")));
        }
        b.note(&said(Platform::Twitch, "wollip")); // speaks again: the newest
        for i in 0..CAP / 2 {
            b.note(&said(Platform::Twitch, &format!("later{i}")));
        }
        assert!(b.len() <= CAP);
        assert!(b.find(Platform::Twitch, "wollip", false).is_some());
        assert!(b.find(Platform::Twitch, "user0", false).is_none());
        assert!(b
            .find(Platform::Twitch, &format!("later{}", CAP / 2 - 1), false)
            .is_some());
    }

    #[test]
    fn shedding_keeps_the_loose_match_true_to_the_names_left() {
        let mut b = NameBook::default();
        for i in 0..CAP + 10 {
            b.note(&said(Platform::Twitch, &format!("u_{i}")));
        }
        assert!(b.len() <= CAP);
        let kept: Vec<String> = (0..CAP + 10)
            .map(|i| format!("u_{i}"))
            .filter(|n| b.find(Platform::Twitch, n, false).is_some())
            .collect();
        assert!(kept.len() < CAP + 10);
        for n in &kept {
            let bare = n.replace('_', "");
            assert_eq!(
                b.find(Platform::Twitch, &bare, true)
                    .map(|h| h.user.as_str()),
                Some(n.as_str())
            );
        }
        let gone = (0..CAP + 10)
            .map(|i| format!("u{i}"))
            .find(|n| {
                b.find(Platform::Twitch, &n.replacen('u', "u_", 1), false)
                    .is_none()
            })
            .unwrap();
        assert_eq!(
            b.find(Platform::Twitch, &gone, true),
            None,
            "a shed name fits nothing"
        );
    }

    #[test]
    fn every_everyday_word_is_a_stop_word_and_names_are_not() {
        assert!(STOP.split_ascii_whitespace().all(stop));
        assert!(!stop("x_7") && !stop(""));
    }
}
