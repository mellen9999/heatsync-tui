//! tab completion for the composer — emote names and usernames, twitch-style.
//!
//! pure text machinery: the face hands in the line, the cursor, a ranker for
//! emotes and the recent chatters; this returns what span to replace with
//! what. cycling state lives here so repeated tabs walk the match list; ANY
//! other edit drops the state (the face clears it), which is what makes the
//! walk feel like one gesture.
//!
//! `@word` completes usernames only (the `@` is kept): who spoke lately, then everyone else the tab has
//! seen. a bare word offers, in this order: the exact emote name, the room's emotes, the people who spoke
//! lately, every other emote (the emote law's order inside each: see `law::offer`), then the older names
//! the tab has seen, so anyone in the history is a few more tabs away. an emote needs two typed
//! characters — one letter would offer half the set.

/// the fewest typed characters that offer emotes.
pub const MIN_EMOTE: usize = 2;

/// the emote names tab offers for a word, split around the people: `first` is
/// the exact name and the room's own emotes, `rest` is everything else.
#[derive(Debug, Default, PartialEq)]
pub struct Ranked {
    pub first: Vec<String>,
    pub rest: Vec<String>,
    /// an emoji is offered as its glyph and named by its shortcode: `(glyph, shortcode)` for each one in
    /// `first` and `rest`, so a list can say `💀 skull` and the box gets the 💀
    pub glyphs: Vec<(String, String)>,
    /// the season's own picture of a name stands in the offer as a second row of that name, right before the
    /// plain one: which rows of `first` and `rest` are those, and the picture each is
    pub alts: Vec<Alt>,
}

/// one row of a [`Ranked`] list that is the season's picture of its name.
#[derive(Debug, PartialEq, Clone)]
pub struct Alt {
    /// in `first` (else `rest`)
    pub first: bool,
    /// the row's place in that list
    pub at: usize,
    pub emote: crate::emote::Emote,
}

/// which list asks: what the law puts in the offer follows it. emoji are named only after a colon, and
/// the `:` list alone lifts an emoji named exactly what was typed (Tab and the picker never do).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Ask {
    /// a bare word under Tab
    #[default]
    Word,
    /// the `:` list that follows the box, and Tab on a `:word`, in the order the account keeps (`colonListOrder`)
    ColonList(ColonOrder),
}

/// what leads the `:` list: the account's `colonListOrder` (`emotes`, `emoji`, `emojiOnly`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ColonOrder {
    /// the law's own order: emotes lead, an emoji comes after (tab keeps this one)
    Emotes,
    /// every emoji leads, then the emotes (the default)
    #[default]
    Emoji,
    /// the emoji alone
    EmojiOnly,
}

impl ColonOrder {
    /// the config word and the account's word
    pub fn word(self) -> &'static str {
        match self {
            ColonOrder::Emotes => "emotes",
            ColonOrder::Emoji => "emoji",
            ColonOrder::EmojiOnly => "emoji_only",
        }
    }

    /// the config word, or the account's `emojiOnly`; anything else is None
    pub fn parse(s: &str) -> Option<ColonOrder> {
        match s.trim() {
            "emotes" => Some(ColonOrder::Emotes),
            "emoji" => Some(ColonOrder::Emoji),
            "emoji_only" | "emojiOnly" => Some(ColonOrder::EmojiOnly),
            _ => None,
        }
    }
}

impl Ask {
    /// emoji join the offer
    pub fn emoji(self) -> bool {
        self != Ask::Word
    }

    /// an emoji named exactly what was typed stands with the exact name
    pub fn exact_emoji(self) -> bool {
        matches!(self, Ask::ColonList(_))
    }

    /// the order the list leads with (only the `:` list has one)
    pub fn order(self) -> ColonOrder {
        match self {
            Ask::ColonList(o) => o,
            _ => ColonOrder::Emotes,
        }
    }
}

use std::collections::HashSet;

/// a completion in progress: the matches for the word that was under the
/// cursor, and which one currently occupies the line.
#[derive(Debug)]
pub struct Completion {
    /// char index where the completed span begins.
    start: usize,
    /// chars the span currently occupies (the original word, then whichever
    /// candidate was last inserted).
    len: usize,
    items: Vec<String>,
    /// `(glyph, shortcode)` of the items that are emoji
    glyphs: Vec<(String, String)>,
    /// the season's picture an item is, by place in `items` (shorter than `items`: the rest are none)
    alts: Vec<Option<crate::emote::Emote>>,
    /// index of the item currently in the line; None until the first advance.
    idx: Option<usize>,
}

impl Completion {
    /// find the word ending at `cursor` and gather its matches. None when the
    /// cursor doesn't end a word or nothing matches — the tab then does nothing.
    pub fn build<'a>(
        text: &str,
        cursor: usize,
        order: ColonOrder,
        emotes: impl FnOnce(&str, Ask) -> Ranked,
        users: impl Iterator<Item = &'a str>,
    ) -> Option<Completion> {
        Self::build_with(text, cursor, order, emotes, users, std::iter::empty())
    }

    /// `build`, and `older`: the names seen in the tab that did not speak lately. they follow the emotes
    /// after a bare word, and the lately-spoken names after `@`.
    pub fn build_with<'a>(
        text: &str,
        cursor: usize,
        order: ColonOrder,
        emotes: impl FnOnce(&str, Ask) -> Ranked,
        users: impl Iterator<Item = &'a str>,
        older: impl Iterator<Item = &'a str>,
    ) -> Option<Completion> {
        // None: nothing typed to complete
        let (start, word) = word_at(text, cursor)?;
        let cursor = start + word.chars().count();
        let (prefix, at) = match word.strip_prefix('@') {
            Some(rest) => (rest, true),
            None => (word.as_str(), false),
        };
        if prefix.is_empty() {
            return None;
        }

        // byte-safe: get() refuses a slice that would split a multibyte char
        // (an emote named "🅰x" must not panic the completer).
        let matches = |c: &str| {
            c.get(..prefix.len())
                .is_some_and(|h| h.eq_ignore_ascii_case(prefix))
        };
        let mut items: Vec<String> = Vec::new();
        let mut alts: Vec<Option<crate::emote::Emote>> = Vec::new();
        // the season's picture of a name and the plain one are two rows of one word
        let mut seen: HashSet<(String, bool)> = HashSet::new();
        let mut push = |s: String, alt: Option<crate::emote::Emote>| {
            if seen.insert((s.clone(), alt.is_some())) {
                items.push(s);
                alts.push(alt);
            }
        };
        // a `:word` is asked as the `:` list asks, colon left out: the pick replaces both
        let (name, ask) = match prefix.strip_prefix(':') {
            Some(n) if n.chars().all(|c| c.is_alphanumeric() || c == '_') => {
                (n, Ask::ColonList(order))
            }
            _ => (prefix, Ask::Word),
        };
        let ranked = if !at && name.chars().count() >= MIN_EMOTE {
            emotes(name, ask)
        } else {
            Ranked::default()
        };
        let glyphs = ranked.glyphs;
        let alt_of = |first: bool, at: usize| {
            ranked
                .alts
                .iter()
                .find(|a| a.first == first && a.at == at)
                .map(|a| a.emote.clone())
        };
        for (i, e) in ranked.first.iter().enumerate() {
            push(e.clone(), alt_of(true, i));
        }
        let sorted = |names: &mut dyn Iterator<Item = &'a str>| {
            let mut hits: Vec<&str> = names.filter(|u| matches(u)).collect();
            hits.sort_unstable_by_key(|a| twin_key(a, prefix));
            hits
        };
        let name = |u: &str| if at { format!("@{u}") } else { u.to_string() };
        let (mut users, mut older) = (users, older);
        let (lately, older) = (sorted(&mut users), sorted(&mut older));
        for u in lately {
            push(name(u), None);
        }
        // after `@` everyone follows at once; after a bare word the other emotes come first
        if at {
            for u in &older {
                push(name(u), None);
            }
        }
        for (i, e) in ranked.rest.iter().enumerate() {
            push(e.clone(), alt_of(false, i));
        }
        if !at {
            for u in older {
                push(name(u), None);
            }
        }

        (!items.is_empty()).then_some(Completion {
            start,
            len: cursor - start,
            items,
            glyphs,
            alts,
            idx: None,
        })
    }

    /// step to the next (+1) or previous (-1) match. returns the span to
    /// replace — `(lo, hi)` in char indices — and the replacement text; the
    /// internal span tracks the replacement so the next advance swaps it out.
    pub fn advance(&mut self, dir: i32) -> (usize, usize, &str) {
        let n = self.items.len();
        let next = match (self.idx, dir >= 0) {
            (None, true) => 0,
            (None, false) => n - 1,
            (Some(i), true) => (i + 1) % n,
            (Some(i), false) => (i + n - 1) % n,
        };
        self.choose(next)
    }

    /// put match `i` in the line (the list's pick): same span rule as `advance`.
    pub fn choose(&mut self, i: usize) -> (usize, usize, &str) {
        let i = i.min(self.items.len() - 1);
        self.idx = Some(i);
        let (lo, hi) = (self.start, self.start + self.len);
        self.len = self.items[i].chars().count();
        (lo, hi, &self.items[i])
    }

    /// every match, in the order tab walks them.
    /// where the walk's word stands in the line: its first char and its length in chars (the candidate now
    /// in the line, once one has been put there).
    pub fn span(&self) -> (usize, usize) {
        (self.start, self.len)
    }

    pub fn items(&self) -> &[String] {
        &self.items
    }

    /// the place in `items` of the match now in the line; `None` before the first step.
    pub fn at(&self) -> Option<usize> {
        self.idx
    }

    /// names that came after the walk began (heatsync's emote search answers a moment after the tab) join
    /// its end: what was walked never moves under the fingers, and a name already offered is not offered twice.
    pub fn append(&mut self, names: impl IntoIterator<Item = String>) {
        for n in names {
            if !n.is_empty() && !self.items.contains(&n) {
                self.items.push(n);
            }
        }
    }
}

/// the word that ends at `cursor`: the char index it starts at, and the word. None when the cursor is at
/// the line's start or right after a space.
pub fn word_at(text: &str, cursor: usize) -> Option<(usize, String)> {
    let chars: Vec<char> = text.chars().collect();
    let cursor = cursor.min(chars.len());
    let start = chars[..cursor]
        .iter()
        .rposition(|c| c.is_whitespace())
        .map_or(0, |i| i + 1);
    (start < cursor).then(|| (start, chars[start..cursor].iter().collect()))
}

/// the most names the `:` list offers (the site's and the desktop's cap).
pub const COLON_MAX: usize = 30;

/// the `:word` the cursor ends: `:` then at least [`MIN_EMOTE`] letters, digits or `_`, the colon needn't
/// start a word (like the site's list). returns the char index of the colon and the word after it.
pub fn colon_word(text: &str, cursor: usize) -> Option<(usize, String)> {
    let chars: Vec<char> = text.chars().collect();
    let cursor = cursor.min(chars.len());
    let run = chars[..cursor]
        .iter()
        .rev()
        .take_while(|c| c.is_alphanumeric() || **c == '_')
        .count();
    let mark = cursor.checked_sub(run + 1)?;
    (chars[mark] == ':' && run >= MIN_EMOTE)
        .then(|| (mark, chars[mark + 1..cursor].iter().collect()))
}

impl Completion {
    /// the `:` list's pick: `items` replace the `len` chars from `start` (the colon and its word).
    pub fn over(start: usize, len: usize, items: Vec<String>) -> Option<Completion> {
        (!items.is_empty()).then_some(Completion {
            start,
            len,
            items,
            glyphs: Vec::new(),
            alts: Vec::new(),
            idx: None,
        })
    }

    /// a find of heatsync's emote search joins the end with its own picture, as that name's row: what was listed
    /// never moves. false = a row of that name is there already (the room's own picture of it stays).
    pub fn append_find(&mut self, e: crate::emote::Emote) -> bool {
        if e.name.is_empty() || self.items.contains(&e.name) {
            return false;
        }
        self.alts.resize(self.items.len(), None);
        self.items.push(e.name.clone());
        self.alts.push(Some(e));
        true
    }

    /// the shortcodes of the emoji among the items.
    pub fn with_glyphs(mut self, glyphs: Vec<(String, String)>) -> Completion {
        self.glyphs = glyphs;
        self
    }

    /// a season's picture that came after the walk began joins its end, as its name's second row. false =
    /// the walk already holds it, or has no row of that name for it to follow.
    pub fn append_alt(&mut self, e: crate::emote::Emote) -> bool {
        let held = |this: &Completion, i: usize| this.items[i] == e.name;
        let has_plain = (0..self.items.len()).any(|i| held(self, i) && self.alt_at(i).is_none());
        let has_alt = (0..self.items.len()).any(|i| held(self, i) && self.alt_at(i).is_some());
        if !has_plain || has_alt {
            return false;
        }
        self.alts.resize(self.items.len(), None);
        self.items.push(e.name.clone());
        self.alts.push(Some(e));
        true
    }

    /// the season's pictures of the items that are one (`alts[i]` is item `i`'s).
    pub fn with_alts(mut self, alts: Vec<Option<crate::emote::Emote>>) -> Completion {
        self.alts = alts;
        self
    }

    /// the season's picture item `i` is, when it is one.
    pub fn alt_at(&self, i: usize) -> Option<&crate::emote::Emote> {
        self.alts.get(i).and_then(Option::as_ref)
    }

    /// the season's picture of the item in the line now, when it is one.
    pub fn picked_alt(&self) -> Option<&crate::emote::Emote> {
        self.idx.and_then(|i| self.alt_at(i))
    }

    /// the shortcode an emoji item is named by (`💀` → `skull`); none for anything else.
    pub fn code_of(&self, item: &str) -> Option<&str> {
        self.glyphs
            .iter()
            .find(|(g, _)| g == item)
            .map(|(_, c)| c.as_str())
    }
}

/// usernames: by lowercase name; case twins both stay, the one spelled like
/// the typed word leads, then plain byte order (HashMap order never leaks).
fn twin_key(name: &str, typed: &str) -> (String, bool, String) {
    let exact = name.get(..typed.len()).is_some_and(|h| h == typed);
    (name.to_ascii_lowercase(), !exact, name.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emote::{Emote, EmoteSet};

    fn em(name: &str, provider: &str) -> Emote {
        Emote {
            name: name.into(),
            url: format!("https://cdn/{provider}/{name}.webp"),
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

    /// a room of 7tv emotes and nothing else.
    fn room(names: &[&str]) -> EmoteSet {
        EmoteSet::from_list(names.iter().map(|n| em(n, "7tv")))
    }

    fn run(set: &EmoteSet, users: &[&str], text: &str, cursor: usize) -> Option<Completion> {
        Completion::build(
            text,
            cursor,
            Default::default(),
            |t, _| set.offer(t),
            users.iter().copied(),
        )
    }

    fn build(text: &str, cursor: usize) -> Option<Completion> {
        let set = room(&["KEKW", "Kappa", "kekHeim", "GAMBA"]);
        run(&set, &["kekuser", "Gamba_Andy", "me_own"], text, cursor)
    }

    /// every match in the order tab walks them.
    fn walk(set: &EmoteSet, typed: &str) -> Vec<String> {
        let mut c = run(set, &[], typed, typed.len()).unwrap();
        let n = c.items.len();
        (0..n).map(|_| c.advance(1).2.to_string()).collect()
    }

    #[test]
    fn tab_on_a_colon_word_walks_the_emotes_and_the_emoji_and_puts_the_glyph_over_the_colon() {
        let set = room(&["skullWave"]);
        let mut c = Completion::build(
            "hi :skull",
            9,
            ColonOrder::Emotes,
            |t, ask| set.offer_ask(t, None, &[], None, ask, None),
            std::iter::empty(),
        )
        .unwrap();
        let (lo, hi, s) = c.advance(1);
        assert_eq!(
            (lo, hi, s),
            (3, 9, "\u{1F480}"),
            "the exact emoji leads, as in the `:` list, and the colon goes with the word"
        );
        let (lo, hi, s) = c.advance(1);
        assert_eq!((lo, hi, s), (3, 4, "skullWave"));
        assert_eq!(c.code_of("\u{1F480}"), Some("skull"));
        assert_eq!(c.code_of("skullWave"), None);
        // a bare word names no emoji
        let bare = Completion::build(
            "skull",
            5,
            ColonOrder::Emotes,
            |t, ask| set.offer_ask(t, None, &[], None, ask, None),
            std::iter::empty(),
        )
        .unwrap();
        assert_eq!(bare.items(), ["skullWave"]);
    }

    #[test]
    fn a_season_picture_joins_a_walk_late_as_its_names_second_row_once() {
        let set = room(&["KEKW", "kekHeim"]);
        let mut c = run(&set, &[], "kek", 3).unwrap();
        let n = c.items().len();
        let mut santa = em("KEKW", "7tv");
        santa.id = "santa".into();
        assert!(c.append_alt(santa.clone()));
        assert!(!c.append_alt(santa.clone()), "once");
        assert!(
            !c.append_alt(em("nothere", "7tv")),
            "a name the walk does not hold gets none"
        );
        assert_eq!(c.items().len(), n + 1);
        assert!(c.alt_at(n).is_some_and(|e| e.id == "santa") && c.alt_at(0).is_none());
        // walking: the plain row has no alt, the alt row says so
        let order: Vec<(String, bool)> = (0..=n)
            .map(|_| {
                let s = c.advance(1).2.to_string();
                (s, c.picked_alt().is_some())
            })
            .collect();
        assert_eq!(order.last(), Some(&("KEKW".to_string(), true)));
        assert_eq!(order.iter().filter(|o| o.1).count(), 1);
    }

    #[test]
    fn the_colon_word_needs_two_letters_and_may_sit_inside_a_word() {
        let at = |s: &str| colon_word(s, s.chars().count());
        assert_eq!(at("hi :ke"), Some((3, "ke".into())));
        assert_eq!(at(":KEKW"), Some((0, "KEKW".into())));
        assert_eq!(
            at("12:30"),
            Some((2, "30".into())),
            "like the site: the colon needn't start a word"
        );
        assert_eq!(at("hi :k"), None);
        assert_eq!(at("hi :"), None);
        assert_eq!(at("https://x"), None);
        assert_eq!(at("hi :ke "), None, "a space ends it");
        assert_eq!(
            colon_word("a :keb tail", 5),
            Some((2, "ke".into())),
            "only what is before the cursor"
        );
        assert_eq!(
            colon_word("é :ké", 5),
            Some((2, "ké".into())),
            "chars, not bytes"
        );
    }

    #[test]
    fn the_colon_pick_replaces_the_colon_and_its_word() {
        let mut c = Completion::over(3, 3, vec!["KEKW".into(), "kekHeim".into()]).unwrap();
        assert_eq!(c.choose(1), (3, 6, "kekHeim"));
        assert!(Completion::over(0, 0, vec![]).is_none());
    }

    #[test]
    fn completes_emotes_case_insensitively_then_users() {
        let mut c = build("hi kek", 6).unwrap();
        // the shorter name leads inside a tier
        assert_eq!(c.advance(1), (3, 6, "KEKW"));
        assert_eq!(c.advance(1).2, "kekHeim");
        assert_eq!(c.advance(1).2, "kekuser");
        assert_eq!(c.advance(1).2, "KEKW", "wraps");
    }

    #[test]
    fn advance_replaces_the_previous_completion_not_the_word() {
        let mut c = build("kek", 3).unwrap();
        let (lo, hi, s) = c.advance(1);
        assert_eq!((lo, hi, s), (0, 3, "KEKW"));
        // the line now holds "KEKW" — the next advance must span those 4 chars
        let (lo, hi, s) = c.advance(1);
        assert_eq!((lo, hi), (0, 4));
        assert_eq!(s, "kekHeim");
    }

    #[test]
    fn backwards_starts_at_the_end_of_the_list() {
        let mut c = build("kek", 3).unwrap();
        assert_eq!(c.advance(-1).2, "kekuser");
        assert_eq!(c.advance(-1).2, "kekHeim");
    }

    #[test]
    fn at_prefix_completes_users_only_and_keeps_the_at() {
        let mut c = build("yo @ga", 6).unwrap();
        assert_eq!(c.advance(1), (3, 6, "@Gamba_Andy"));
        assert!(
            build("yo @kekw", 8).is_none(),
            "no user matches — emotes excluded"
        );
    }

    #[test]
    fn nothing_to_complete_yields_none() {
        assert!(build("", 0).is_none());
        assert!(build("word ", 5).is_none(), "cursor after a space");
        assert!(build("zzz", 3).is_none(), "no matches");
        assert!(build("@", 1).is_none(), "bare @");
    }

    #[test]
    fn word_boundaries_are_char_safe() {
        // multibyte text before the word must not break the span indices
        let mut c = build("キツネ kek", 7).unwrap();
        assert_eq!(c.advance(1), (4, 7, "KEKW"));
    }

    #[test]
    fn the_exact_name_leads_and_its_spelling_leads_its_twin() {
        let set = room(&["sadge", "Sadge", "SADGE", "SadgeBusiness"]);
        assert_eq!(
            walk(&set, "Sadge"),
            ["Sadge", "SADGE", "sadge", "SadgeBusiness"]
        );
        assert_eq!(
            walk(&set, "sadge"),
            ["sadge", "SADGE", "Sadge", "SadgeBusiness"]
        );
        // input order never matters
        let rev = room(&["SadgeBusiness", "SADGE", "Sadge", "sadge"]);
        assert_eq!(
            walk(&rev, "sadge"),
            ["sadge", "SADGE", "Sadge", "SadgeBusiness"]
        );
    }

    #[test]
    fn word_start_and_inside_matches_come_after_the_prefix_ones() {
        let set = room(&["scatter", "xcat0", "SadCat", "catJAM"]);
        // starts-with, then a word that starts there, then inside another word
        assert_eq!(walk(&set, "cat"), ["catJAM", "SadCat", "xcat0", "scatter"]);
    }

    #[test]
    fn the_room_comes_before_the_globals() {
        let mut globals = EmoteSet::from_global_list([em("Pog", "7tv"), em("Pogu", "7tv")]);
        globals.merge(EmoteSet::from_list([em("Poggers", "ffz")]));
        // typed "po": every one starts with it; the room's goes first even
        // though it is the longest
        assert_eq!(walk(&globals, "po"), ["Poggers", "Pog", "Pogu"]);
    }

    #[test]
    fn the_exact_name_then_the_room_then_people_then_the_rest() {
        // a global that starts with it, a global that is it, a room emote that
        // holds it inside a word, a room emote that starts with it
        let mut set = EmoteSet::from_list([em("xpogx", "7tv"), em("Pogchamp", "7tv")]);
        let mut globals = EmoteSet::from_global_list([em("Pogu", "7tv"), em("pog", "7tv")]);
        globals.merge(std::mem::take(&mut set));
        let mut c = run(&globals, &["pogman"], "pog", 3).unwrap();
        let order: Vec<String> = (0..5).map(|_| c.advance(1).2.to_string()).collect();
        assert_eq!(order, ["pog", "Pogchamp", "xpogx", "pogman", "Pogu"]);
    }

    #[test]
    fn at_means_people_only_and_a_name_is_never_offered_twice() {
        let set = room(&["me_own"]);
        let mut c = run(&set, &["me_own", "Me_own"], "me", 2).unwrap();
        let all: Vec<String> = (0..3).map(|_| c.advance(1).2.to_string()).collect();
        assert_eq!(
            all,
            ["me_own", "Me_own", "me_own"],
            "wraps after two distinct"
        );
        let mut c = run(&set, &["me_own"], "@me", 3).unwrap();
        assert_eq!(c.advance(1).2, "@me_own");
        assert_eq!(c.advance(1).2, "@me_own", "one item, wraps");
    }

    #[test]
    fn one_letter_offers_no_emotes_but_still_offers_people() {
        let set = room(&["KEKW", "Kappa"]);
        assert!(run(&set, &[], "k", 1).is_none());
        let mut c = run(&set, &["kevin"], "k", 1).unwrap();
        assert_eq!(c.advance(1).2, "kevin");
    }

    #[test]
    fn the_walk_does_not_depend_on_the_order_the_set_was_built_in() {
        let names = ["catJAM", "SadCat", "catKISS", "scatter", "Cat", "xcat0"];
        let mut rev = names;
        rev.reverse();
        assert_eq!(walk(&room(&names), "cat"), walk(&room(&rev), "cat"));
    }

    #[test]
    fn a_find_joins_the_end_with_its_own_picture_and_a_name_already_listed_keeps_its_row() {
        let mut c = Completion::over(0, 4, vec!["PogU".into()]).unwrap();
        assert!(c.append_find(em("PogChamp", "7tv")));
        assert!(!c.append_find(em("PogU", "7tv")), "a name already listed");
        assert!(!c.append_find(em("PogChamp", "ffz")), "a name twice");
        assert_eq!(c.items(), ["PogU", "PogChamp"]);
        assert!(c.alt_at(0).is_none(), "what was listed draws as it did");
        assert_eq!(c.alt_at(1).map(|e| e.provider.as_str()), Some("7tv"));
    }
}
