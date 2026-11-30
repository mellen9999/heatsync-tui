//! who a name in a line's text is. `@name` is a tag of someone this tab has heard; a bare name only
//! when that someone has spoken here and the word is not an everyday one. the rule and the stop list
//! are the desktop app's (its `chatters.rs`), so a tagged name wears the same colour on every client.
//! bounded: a tab remembers the newest names it heard, no scan of the buffer per frame.

use crate::{Message, Platform};
use std::collections::HashMap;
use std::ops::Range;

/// names kept per tab before a quarter of them are shed (they return with their next line).
const CAP: usize = 2000;
const NAME_MIN: usize = 3;
const NAME_MAX: usize = 25;

/// everyday words that are never a bare mention, even when someone with that name speaks. `@word`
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
    STOP.split_ascii_whitespace().any(|w| w == lower)
}

/// ends a name; a word has no spaces by the time it gets here.
fn edge(b: u8) -> bool {
    matches!(
        b,
        b'.' | b',' | b'!' | b'?' | b';' | b':' | b'(' | b')' | b'[' | b']' | b'"' | b'\''
    )
}

/// one name inside a space-free word: all of it (with its `@`), whether it had one, and the name alone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub full: Range<usize>,
    pub at: bool,
    pub name: Range<usize>,
}

/// the names in one word. punctuation around a name is not part of it (`(amy)`, `amy,`, `hey,@amy`);
/// a run with any other character in it (`am-y`, `a@b`) is no name.
pub fn names(word: &str) -> Vec<Found> {
    let b = word.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if edge(b[i]) {
            i += 1;
            continue;
        }
        let start = i;
        while i < b.len() && !edge(b[i]) {
            i += 1;
        }
        let at = b[start] == b'@';
        let name = start + usize::from(at)..i;
        if (NAME_MIN..=NAME_MAX).contains(&name.len())
            && b[name.clone()]
                .iter()
                .all(|c| c.is_ascii_alphanumeric() || *c == b'_')
        {
            out.push(Found {
                full: start..i,
                at,
                name,
            });
        }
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
}

#[derive(Clone, Debug, Default)]
pub struct NameBook {
    by: HashMap<(Platform, Box<str>), Heard>,
}

impl NameBook {
    /// a line landed: its sender is known here. events, notes and this app's own rows say nobody.
    pub fn note(&mut self, m: &Message) {
        let n = m.user.len();
        if m.note.is_some()
            || m.extra.local
            || m.extra.send.is_some()
            || !m.extra.send_legs.is_empty()
            || !(NAME_MIN..=NAME_MAX).contains(&n)
            || !m
                .user
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'_')
        {
            return;
        }
        let key = (m.platform, m.user.to_ascii_lowercase().into_boxed_str());
        if self.by.len() >= CAP && !self.by.contains_key(&key) {
            let mut n = 0usize;
            self.by.retain(|_, _| {
                n += 1;
                !n.is_multiple_of(4)
            });
        }
        let heard = Heard {
            user: m.user.clone(),
            color: m.color.clone(),
            uid: m.uid.clone(),
        };
        self.by.insert(key, heard);
    }

    /// who `name` means in a line of `platform`: a tag of anyone heard, a bare name only when it is
    /// not an everyday word. unheard = plain text.
    pub fn find(&self, platform: Platform, name: &str, at: bool) -> Option<&Heard> {
        let lower = name.to_ascii_lowercase();
        if !at && stop(&lower) {
            return None;
        }
        self.by.get(&(platform, lower.into_boxed_str()))
    }

    pub fn len(&self) -> usize {
        self.by.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by.is_empty()
    }
}
