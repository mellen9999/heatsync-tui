//! your emotes: the list that lives on a device, and the three things done to it that every app does the
//! same way. the site's `shared/emote-list.ts` is the reference and `core/tests/emote-list.vectors.json` its
//! contract, run by `core/tests/emote_list_vectors.rs`:
//!
//!   CLEAN   what a record may hold                         [`clean_entry`] / [`clean_list`]
//!   UNION   a list meets another (sign-in, a pasted code)  [`plan_union`]
//!   CODE    the list as one line of plain text             [`encode_code`] / [`decode_code`], [`crc32`]
//!
//! one record per saved picture: provider, id (the provider's own, or heatsync's hash), the picture's own
//! name, your private alias (only when it differs) and zero-width. no address (it is built from provider and
//! id, so a hostile list can never point an app at another host), no clock, no user id. the word you type for
//! an entry is the alias, else the name. pure: no io, no clock, no network.
//!
//! the port rules (the site's code is javascript): a word's case fold is Unicode lowercase; a name is at most
//! 50 UTF-16 code units; whitespace is the set javascript's `\s` holds; the checksum is the zlib one over the
//! body's utf-8 bytes; keys sort as plain ASCII.

use crate::emote::{Emote, RefKind};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

pub const LIST_MAX: usize = 5000;
pub const FAV_MAX: usize = 32;
/// the longest a name or alias may be: the ticket gate drops a longer one.
pub const NAME_MAX: usize = 50;
pub const CODE_MAX: usize = 200_000;
pub const CODE_PREFIX: &str = "hsl1";

/// where a saved picture comes from. platform emotes (twitch, kick) are never saved: nothing a ref can carry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Prov {
    Stv,
    Bttv,
    Ffz,
    Hs,
}

impl Prov {
    pub fn as_str(self) -> &'static str {
        match self {
            Prov::Stv => "7tv",
            Prov::Bttv => "bttv",
            Prov::Ffz => "ffz",
            Prov::Hs => "hs",
        }
    }
    pub fn parse(s: &str) -> Option<Prov> {
        match s {
            "7tv" => Some(Prov::Stv),
            "bttv" => Some(Prov::Bttv),
            "ffz" => Some(Prov::Ffz),
            "hs" => Some(Prov::Hs),
            _ => None,
        }
    }
    fn letter(self) -> &'static str {
        match self {
            Prov::Stv => "7",
            Prov::Bttv => "b",
            Prov::Ffz => "f",
            Prov::Hs => "h",
        }
    }
    fn of_letter(s: &str) -> Option<Prov> {
        match s {
            "7" => Some(Prov::Stv),
            "b" => Some(Prov::Bttv),
            "f" => Some(Prov::Ffz),
            "h" => Some(Prov::Hs),
            _ => None,
        }
    }
}

/// one saved picture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListEntry {
    pub p: Prov,
    pub id: String,
    /// the picture's own name
    pub n: String,
    /// your alias; only present when it differs from `n`
    pub a: Option<String>,
    /// a zero-width (overlay) emote
    pub z: bool,
}

impl ListEntry {
    /// the picture: `provider:id`
    pub fn key(&self) -> String {
        format!("{}:{}", self.p.as_str(), self.id)
    }
    /// the word you type for it
    pub fn word(&self) -> &str {
        self.a.as_deref().unwrap_or(&self.n)
    }
    /// this picture under another word of yours (its own name when that is the word)
    fn named(&self, word: &str) -> ListEntry {
        ListEntry {
            p: self.p,
            id: self.id.clone(),
            n: self.n.clone(),
            a: (word != self.n).then(|| word.to_string()),
            z: self.z,
        }
    }
}

/// the whole list: the saved pictures, then the favorites as picture keys (`provider:id`) in pinned order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ListState {
    pub entries: Vec<ListEntry>,
    pub favs: Vec<String>,
}

// ── words and ids ────────────────────────────────────────────────────────────

/// javascript's `\s`: what a name may not hold, and what a pasted code loses.
pub(crate) fn js_space(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\u{b}' | '\u{c}' | '\r' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200a}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202f}'
                | '\u{205f}'
                | '\u{3000}'
                | '\u{feff}'
    )
}

pub(crate) fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

/// a word you can type as one token: not empty, no whitespace or control character, at most [`NAME_MAX`].
pub fn is_word(s: &str) -> bool {
    let n = utf16_len(s);
    n > 0
        && n <= NAME_MAX
        && !s
            .chars()
            .any(|c| js_space(c) || c <= '\u{1f}' || c == '\u{7f}')
}

/// a word's case-insensitive spelling: one entry a name, whatever the case.
pub fn fold(s: &str) -> String {
    s.to_lowercase()
}

fn id_ok(p: Prov, id: &str) -> bool {
    let b = id.as_bytes();
    let hex = |s: &[u8]| s.iter().all(u8::is_ascii_hexdigit);
    match p {
        Prov::Stv => {
            (b.len() == 26
                && b.iter().all(|c| {
                    c.is_ascii_digit() || (c.is_ascii_alphabetic() && !b"ILOUilou".contains(c))
                }))
                || (b.len() == 24 && hex(b))
        }
        Prov::Bttv => b.len() == 24 && hex(b),
        Prov::Ffz => (1..=9).contains(&b.len()) && b.iter().all(u8::is_ascii_digit),
        Prov::Hs => (8..=64).contains(&b.len()) && hex(b),
    }
}

/// one spelling per id: hex ids lowercase, a 7tv ULID uppercase, so one picture is one key.
fn norm_id(p: Prov, id: &str) -> String {
    match p {
        Prov::Ffz => id.to_string(),
        Prov::Stv if id.len() == 26 => id.to_ascii_uppercase(),
        _ => id.to_ascii_lowercase(),
    }
}

// ── CLEAN ────────────────────────────────────────────────────────────────────

impl ListEntry {
    /// a record, or `None` when it is not a saved picture. an alias that is no word is dropped and the picture
    /// kept (a picture is never lost for a spare name): the flag says so. an alias equal to the name is none.
    pub fn make(p: Prov, id: &str, n: &str, a: Option<&str>, z: bool) -> Option<(ListEntry, bool)> {
        if !id_ok(p, id) || !is_word(n) {
            return None;
        }
        let mut entry = ListEntry {
            p,
            id: norm_id(p, id),
            n: n.to_string(),
            a: None,
            z,
        };
        let mut dropped = false;
        match a {
            None | Some("") => {}
            Some(a) if is_word(a) => {
                if a != n {
                    entry.a = Some(a.to_string());
                }
            }
            Some(_) => dropped = true,
        }
        Some((entry, dropped))
    }
}

/// one record from json (a list read from disk, an account's rows, a vector case): `None` when it is not a
/// saved picture.
pub fn clean_entry(raw: &Value) -> Option<(ListEntry, bool)> {
    let r = raw.as_object()?;
    let p = Prov::parse(r.get("p")?.as_str()?)?;
    let id = r.get("id")?.as_str()?;
    let n = r.get("n")?.as_str()?;
    let z = r.get("z") == Some(&Value::Bool(true));
    match r.get("a") {
        None | Some(Value::Null) => ListEntry::make(p, id, n, None, z),
        Some(Value::String(a)) => ListEntry::make(p, id, n, Some(a), z),
        // an alias that is not even text is a spare name that does not read
        Some(_) => ListEntry::make(p, id, n, None, z).map(|(e, _)| (e, true)),
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Dropped {
    /// not a saved picture
    pub invalid: usize,
    /// a second record of a picture the list already holds (the first stays)
    pub duplicate: usize,
    /// an alias that was no word: the picture stays without it
    pub aliases: usize,
    /// past the guard: the list is full
    pub over: usize,
}

/// records in order, one a picture, the guard stopping the list at `max`: what is past it is counted, never
/// evicting what was chosen.
fn settle(
    items: impl Iterator<Item = Option<(ListEntry, bool)>>,
    max: usize,
) -> (Vec<ListEntry>, Dropped) {
    let mut dropped = Dropped::default();
    let mut entries: Vec<ListEntry> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for item in items {
        let Some((entry, alias_dropped)) = item else {
            dropped.invalid += 1;
            continue;
        };
        let k = entry.key();
        if seen.contains(&k) {
            dropped.duplicate += 1;
            continue;
        }
        if entries.len() >= max {
            dropped.over += 1;
            continue;
        }
        seen.insert(k);
        if alias_dropped {
            dropped.aliases += 1;
        }
        entries.push(entry);
    }
    (entries, dropped)
}

/// a list as stored (json), cleaned. anything that is not an array is empty.
pub fn clean_list(raw: &Value, max: usize) -> (Vec<ListEntry>, Dropped) {
    match raw.as_array() {
        Some(items) => settle(items.iter().map(clean_entry), max),
        None => (Vec::new(), Dropped::default()),
    }
}

/// a list of records already read: each picture once, the guard at `max`.
pub fn clean_entries(entries: &[ListEntry], max: usize) -> (Vec<ListEntry>, Dropped) {
    settle(entries.iter().map(|e| Some((e.clone(), false))), max)
}

/// favorites as picture keys: refable pictures only, each once, in order, at most `max`.
pub fn clean_favs(raw: &[String], max: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for k in raw {
        let Some((head, id)) = k.split_once(':') else {
            continue;
        };
        let Some(p) = Prov::parse(head) else { continue };
        if !id_ok(p, id) {
            continue;
        }
        let key = format!("{}:{}", p.as_str(), norm_id(p, id));
        if seen.insert(key.clone()) {
            out.push(key);
        }
    }
    out.truncate(max);
    out
}

/// favorites from json: strings only.
pub fn clean_favs_value(raw: &Value, max: usize) -> Vec<String> {
    let all: Vec<String> = raw
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    clean_favs(&all, max)
}

// ── UNION ────────────────────────────────────────────────────────────────────

/// why the list's words differ from what a side said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Note {
    /// the same picture on both sides, called two things: the held list's word stays, this alias is spare
    AliasDropped {
        key: String,
        kept: String,
        dropped: String,
    },
    /// another picture already holds the word: this entry took the first free `word2`, `word3`... as its alias
    Renamed {
        key: String,
        wanted: String,
        got: String,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub found: usize,
    pub have: usize,
    pub add: usize,
    pub renamed: usize,
    pub alias_dropped: usize,
    pub left: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    /// the list after the union: the held list as it was, then what was new, in the other list's order
    pub entries: Vec<ListEntry>,
    /// what is new to the held list, with the alias it ends up under: what a sign-in posts
    pub post: Vec<ListEntry>,
    /// what did not fit under the guard: it stays where it came from
    pub left: Vec<ListEntry>,
    pub favs: Vec<String>,
    /// favorites that did not fit (the count, or the byte budget): they stay where they came from
    pub favs_left: Vec<String>,
    pub notes: Vec<Note>,
    pub counts: Counts,
}

pub struct UnionOpts<'a> {
    /// the guard on the list; default [`LIST_MAX`]
    pub max: usize,
    /// favorites kept; default [`FAV_MAX`]
    pub max_favs: usize,
    /// the favorites' byte budget, with `size` saying what one costs; none = no byte rule
    pub max_bytes: Option<usize>,
    pub size: Option<&'a dyn Fn(&str) -> usize>,
}

impl Default for UnionOpts<'_> {
    fn default() -> Self {
        UnionOpts {
            max: LIST_MAX,
            max_favs: FAV_MAX,
            max_bytes: None,
            size: None,
        }
    }
}

/// `word2`, `word3`... the first not taken, cut so it still fits [`NAME_MAX`].
pub fn free_word(taken: &HashSet<String>, word: &str) -> String {
    let chars: Vec<char> = word.chars().collect();
    for i in 2usize.. {
        let suffix = i.to_string();
        let mut base = chars.clone();
        while base.iter().collect::<String>().encode_utf16().count() + suffix.len() > NAME_MAX {
            base.pop();
        }
        let cand = format!("{}{suffix}", base.iter().collect::<String>());
        if !taken.contains(&fold(&cand)) {
            return cand;
        }
    }
    unreachable!("a word is free somewhere")
}

/// the held list meets another (the account's meets this device's at sign-in; a pasted code is another
/// device). in order:
///   1. the same picture on both sides is one entry
///   2. its name is the held list's: the other list's spare alias is dropped and listed
///   3. a different picture with the same word (any case): the held list keeps the word and the new entry takes
///      the first free `word2`, `word3`... as its alias, keeping its own name
///   4. a picture on one side only is kept: a union, never a replace
///   5. favorites: the held list's order first, then the other's new ones, up to the count and byte budget
///   6. usage and recents are not in a list and never merge
///   7. idempotent: the union of the answer with the same other list answers the same entries and posts nothing
pub fn plan_union(held: &ListState, other: &ListState, opts: &UnionOpts) -> Plan {
    let side = opts.max.max(LIST_MAX);
    let a = clean_entries(&held.entries, side).0;
    let d = clean_entries(&other.entries, side).0;
    let mut by_key: HashMap<String, ListEntry> = HashMap::new();
    let mut taken: HashSet<String> = HashSet::new();
    for e in &a {
        by_key.insert(e.key(), e.clone());
        taken.insert(fold(e.word()));
    }
    let mut entries = a;
    let mut post = Vec::new();
    let mut left = Vec::new();
    let mut notes = Vec::new();
    let (mut have, mut renamed, mut alias_dropped) = (0, 0, 0);
    for e in &d {
        let k = e.key();
        if let Some(mine) = by_key.get(&k) {
            have += 1;
            if mine.word() != e.word() {
                alias_dropped += 1;
                notes.push(Note::AliasDropped {
                    key: k,
                    kept: mine.word().to_string(),
                    dropped: e.word().to_string(),
                });
            }
            continue;
        }
        if entries.len() >= opts.max {
            left.push(e.clone());
            continue;
        }
        let mut out = e.clone();
        if taken.contains(&fold(e.word())) {
            let got = free_word(&taken, e.word());
            out = e.named(&got);
            // a name the picture already carries is no alias; the word is what it is
            renamed += 1;
            notes.push(Note::Renamed {
                key: k.clone(),
                wanted: e.word().to_string(),
                got,
            });
        }
        taken.insert(fold(out.word()));
        by_key.insert(k, out.clone());
        entries.push(out.clone());
        post.push(out);
    }
    let mut favs: Vec<String> = Vec::new();
    let mut favs_left: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut bytes = 0usize;
    let all = clean_favs(&held.favs, usize::MAX)
        .into_iter()
        .chain(clean_favs(&other.favs, usize::MAX));
    for k in all {
        if !seen.insert(k.clone()) {
            continue;
        }
        let cost = opts.size.map_or(0, |f| f(&k));
        if favs.len() < opts.max_favs && opts.max_bytes.is_none_or(|m| bytes + cost <= m) {
            bytes += cost;
            favs.push(k);
        } else {
            favs_left.push(k);
        }
    }
    let counts = Counts {
        found: d.len(),
        have,
        add: post.len(),
        renamed,
        alias_dropped,
        left: left.len(),
    };
    Plan {
        entries,
        post,
        left,
        favs,
        favs_left,
        notes,
        counts,
    }
}

// ── CODE ─────────────────────────────────────────────────────────────────────

/// CRC-32 (IEEE 802.3, the zlib one) of a string's utf-8 bytes, as 8 lowercase hex digits.
pub fn crc32(text: &str) -> String {
    static TABLE: std::sync::OnceLock<[u32; 256]> = std::sync::OnceLock::new();
    let table = TABLE.get_or_init(|| {
        let mut t = [0u32; 256];
        for (n, slot) in t.iter_mut().enumerate() {
            let mut c = n as u32;
            for _ in 0..8 {
                c = if c & 1 == 1 {
                    0xedb8_8320 ^ (c >> 1)
                } else {
                    c >> 1
                };
            }
            *slot = c;
        }
        t
    });
    let mut crc = 0xffff_ffffu32;
    for b in text.bytes() {
        crc = table[((crc ^ u32::from(b)) & 0xff) as usize] ^ (crc >> 8);
    }
    format!("{:08x}", crc ^ 0xffff_ffff)
}

/// percent-encode every utf-8 byte except [A-Za-z0-9_-], so ":" ";" "|" "=" "%" and a space can never break the code.
fn esc(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b == b'_' || b == b'-' {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// the text back, or `None` when it is not percent-encoded utf-8. a leading byte order mark is dropped, as
/// the site's decoder drops it.
fn unesc(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut bytes: Vec<u8> = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = b.get(i + 1..i + 3)?;
            if !hex.iter().all(u8::is_ascii_hexdigit) {
                return None;
            }
            bytes.push(u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok()?);
            i += 3;
        } else {
            bytes.push(b[i]);
            i += 1;
        }
    }
    let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes);
    String::from_utf8(bytes.to_vec()).ok()
}

/// the list as one line of text: `hsl1.<crc>.<body>`, body `s=<entries>|f=<keys>`. entries sorted by key in
/// code point order (one list is one code), favorites in pinned order. names and aliases are percent-encoded;
/// trailing empty fields are dropped (`7:id:KEKW:kek:z`, `7:id:KEKW::z`, `b:id:Pog`). the input is cleaned first.
pub fn encode_code(state: &ListState) -> String {
    let entries = clean_entries(&state.entries, usize::MAX).0;
    let favs = clean_favs(&state.favs, FAV_MAX);
    let mut rows: Vec<(String, String)> = entries
        .iter()
        .map(|e| {
            let mut fields = vec![
                e.p.letter().to_string(),
                e.id.clone(),
                esc(&e.n),
                e.a.as_deref().map_or_else(String::new, esc),
                if e.z { "z".into() } else { String::new() },
            ];
            while fields.last().is_some_and(String::is_empty) {
                fields.pop();
            }
            (format!("{}:{}", e.p.letter(), e.id), fields.join(":"))
        })
        .collect();
    rows.sort_by(|x, y| x.0.cmp(&y.0));
    let keys: Vec<String> = favs
        .iter()
        .map(|k| {
            let (p, id) = k.split_once(':').unwrap_or_default();
            format!("{}:{id}", Prov::parse(p).map_or("", Prov::letter))
        })
        .collect();
    let rows: Vec<&str> = rows.iter().map(|r| r.1.as_str()).collect();
    let body = format!("s={}|f={}", rows.join(";"), keys.join(";"));
    format!("{CODE_PREFIX}.{}.{body}", crc32(&body))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodeError {
    NotCode,
    Cut,
    Newer,
    Big,
}

impl CodeError {
    /// the word the vectors name it by.
    pub fn name(self) -> &'static str {
        match self {
            CodeError::NotCode => "not_code",
            CodeError::Cut => "cut",
            CodeError::Newer => "newer",
            CodeError::Big => "big",
        }
    }
    /// the site's english sentence for it; the app words it in its own language (`list.code_*`).
    pub fn english(self) -> &'static str {
        match self {
            CodeError::NotCode => "that is not a heatsync code",
            CodeError::Cut => "that code is cut off. copy it again",
            CodeError::Newer => "this code is from a newer heatsync. update the app",
            CodeError::Big => "that code holds too much to bring in",
        }
    }
}

pub struct DecodeOpts {
    pub max_chars: usize,
    pub max_entries: usize,
    pub max_favs: usize,
}

impl Default for DecodeOpts {
    fn default() -> Self {
        DecodeOpts {
            max_chars: CODE_MAX,
            max_entries: LIST_MAX,
            max_favs: FAV_MAX,
        }
    }
}

impl DecodeOpts {
    /// our own stored text is never refused for its size: a full list is longer than a code another device would take.
    pub fn own() -> DecodeOpts {
        DecodeOpts {
            max_chars: usize::MAX,
            ..DecodeOpts::default()
        }
    }
}

/// names javascript's plain object lookup finds on every object: the site reads a provider letter through one
/// and fails such a record as "not a code" (not as "newer").
const OBJECT_NAMES: [&str; 12] = [
    "constructor",
    "hasOwnProperty",
    "isPrototypeOf",
    "propertyIsEnumerable",
    "toLocaleString",
    "toString",
    "valueOf",
    "__proto__",
    "__defineGetter__",
    "__defineSetter__",
    "__lookupGetter__",
    "__lookupSetter__",
];

fn letter_or(head: &str) -> Result<Prov, CodeError> {
    match Prov::of_letter(head) {
        Some(p) => Ok(p),
        None if OBJECT_NAMES.contains(&head) => Err(CodeError::NotCode),
        None => Err(CodeError::Newer),
    }
}

/// a pasted code, read. whitespace and line breaks go first (chat apps wrap), then the checksum must match: a
/// mangled paste is caught, never guessed. an unknown prefix, section, provider letter or flag fails, it never
/// skips. a code over `max_chars` characters, 5,000 entries or 32 favorites is refused. nothing here asks a network.
pub fn decode_code(text: &str, opts: &DecodeOpts) -> Result<ListState, CodeError> {
    use CodeError::*;
    if utf16_len(text) > opts.max_chars.saturating_mul(2) {
        return Err(Big);
    }
    let t: String = text.chars().filter(|c| !js_space(*c)).collect();
    if utf16_len(&t) > opts.max_chars {
        return Err(Big);
    }
    let rest = t.strip_prefix("hsl").ok_or(NotCode)?;
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 || rest.as_bytes().get(digits) != Some(&b'.') {
        return Err(NotCode);
    }
    if &rest[..digits] != "1" {
        let newer = rest[..digits].parse::<f64>().is_ok_and(|v| v > 1.0);
        return Err(if newer { Newer } else { NotCode });
    }
    // hsl1.<8 hex>.<body>
    let after = &rest[digits + 1..];
    let (sum, body) = match after.split_at_checked(8) {
        Some((sum, tail))
            if sum.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
                && tail.starts_with('.') =>
        {
            (sum, &tail[1..])
        }
        _ => return Err(Cut),
    };
    if crc32(body) != sum {
        return Err(Cut);
    }
    let charset = |b: u8| b.is_ascii_alphanumeric() || b"_-%:;|=".contains(&b);
    if !body.bytes().all(charset) {
        return Err(NotCode);
    }

    let mut rows: Option<Vec<&str>> = None;
    let mut keys: Option<Vec<&str>> = None;
    for section in body.split('|') {
        if section.find('=') != Some(1) {
            return Err(NotCode);
        }
        let list: Vec<&str> = if section[2..].is_empty() {
            Vec::new()
        } else {
            section[2..].split(';').collect()
        };
        match section.as_bytes()[0] {
            b's' if rows.is_none() => rows = Some(list),
            b'f' if keys.is_none() => keys = Some(list),
            b's' | b'f' => return Err(NotCode),
            _ => return Err(Newer),
        }
    }
    let (rows, keys) = (rows.unwrap_or_default(), keys.unwrap_or_default());
    if rows.len() > opts.max_entries || keys.len() > opts.max_favs {
        return Err(Big);
    }

    let mut entries: Vec<ListEntry> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for row in rows {
        let f: Vec<&str> = row.split(':').collect();
        if f.len() < 3 || f.len() > 5 {
            return Err(NotCode);
        }
        let p = letter_or(f[0])?;
        let flag = f.get(4).copied().unwrap_or("");
        if !flag.is_empty() && flag != "z" {
            return Err(Newer);
        }
        let n = unesc(f[2]).ok_or(NotCode)?;
        let a = match f.get(3).copied().unwrap_or("") {
            "" => None,
            s => Some(unesc(s).ok_or(NotCode)?),
        };
        // a code the encoder made holds only clean records: one that does not was made by something else
        let (entry, alias_dropped) =
            ListEntry::make(p, f[1], &n, a.as_deref(), flag == "z").ok_or(NotCode)?;
        if alias_dropped || !seen.insert(entry.key()) {
            return Err(NotCode);
        }
        entries.push(entry);
    }
    let mut favs: Vec<String> = Vec::new();
    for k in keys {
        let f: Vec<&str> = k.split(':').collect();
        if f.len() != 2 {
            return Err(NotCode);
        }
        let p = letter_or(f[0])?;
        if !id_ok(p, f[1]) {
            return Err(NotCode);
        }
        let key = format!("{}:{}", p.as_str(), norm_id(p, f[1]));
        if favs.contains(&key) {
            return Err(NotCode);
        }
        favs.push(key);
    }
    Ok(ListState { entries, favs })
}

// ── what a person does to the list ───────────────────────────────────────────

fn words(entries: &[ListEntry], except: Option<&str>) -> HashSet<String> {
    entries
        .iter()
        .filter(|e| except.is_none_or(|k| e.key() != k))
        .map(|e| fold(e.word()))
        .collect()
}

/// what saving a picture did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Saved {
    /// it is on the list now, under this word
    Saved(ListEntry),
    /// the picture was already there
    Have(ListEntry),
    /// the list holds [`LIST_MAX`]: nothing was evicted, nothing was added
    Full,
}

/// save a picture. a word another saved picture holds is not taken from it: the new one comes in as `name2`
/// (never a loss, the rule a sign-in union holds). `take_word` is a pick you sent (the latest explicit choice):
/// it takes the word and the picture that held it keeps its place under `name2`.
pub fn save(entries: &mut Vec<ListEntry>, entry: ListEntry, take_word: bool) -> Saved {
    let key = entry.key();
    if let Some(have) = entries.iter().find(|e| e.key() == key) {
        return Saved::Have(have.clone());
    }
    if entries.len() >= LIST_MAX {
        return Saved::Full;
    }
    let taken = words(entries, None);
    let mut out = entry.clone();
    if taken.contains(&fold(&entry.n)) {
        if take_word {
            let at = entries
                .iter()
                .position(|x| fold(x.word()) == fold(&entry.n))
                .expect("the word is held by an entry");
            let spare = free_word(&taken, entries[at].word());
            entries[at] = entries[at].named(&spare);
        } else {
            out = entry.named(&free_word(&taken, &entry.n));
        }
    }
    entries.push(out.clone());
    Saved::Saved(out)
}

/// what a rename did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Renamed {
    Ok,
    Same,
    Taken,
    Bad,
    Missing,
}

/// javascript's `trim`: the whitespace its `\s` holds.
fn js_trim(s: &str) -> &str {
    s.trim_matches(js_space)
}

/// give a saved picture a name of your own (or clear it by naming it what the picture is called).
pub fn rename(entries: &mut [ListEntry], key: &str, word: &str) -> Renamed {
    let Some(at) = entries.iter().position(|e| e.key() == key) else {
        return Renamed::Missing;
    };
    let w = js_trim(word);
    if !is_word(w) {
        return Renamed::Bad;
    }
    if w == entries[at].word() {
        return Renamed::Same;
    }
    if words(entries, Some(key)).contains(&fold(w)) {
        return Renamed::Taken;
    }
    entries[at] = entries[at].named(w);
    Renamed::Ok
}

/// take a picture off the list. true = it was there.
pub fn remove(entries: &mut Vec<ListEntry>, key: &str) -> bool {
    let before = entries.len();
    entries.retain(|e| e.key() != key);
    entries.len() != before
}

// ── the picture an entry names ───────────────────────────────────────────────

/// the app's emote for an entry, drawn from `url`. `name` is the word you type; `real` is the picture's own
/// name when you gave it another (law v9: the line ships the real name, the alias is for your hands only).
pub fn emote_of(e: &ListEntry, url: String) -> Emote {
    Emote {
        name: e.word().to_string(),
        url,
        provider: e.p.as_str().to_string(),
        id: e.id.clone(),
        animated: false,
        zero_width: e.z,
        global: false,
        kind: RefKind::default(),
        season: None,
        pop: 0,
        real: e.a.as_ref().map(|_| e.n.clone()),
    }
}

/// the address an entry draws from: the provider's own cdn at the rung this app uses, or for a heatsync copy
/// the one address this run has met it at (`seen`; none yet = it draws once its picture is met).
pub fn address(e: &ListEntry, seen: Option<&str>) -> Option<String> {
    crate::catalog::address(e.p.as_str(), &e.id, seen.unwrap_or(""))
}

/// the list's record for an emote the app holds, or `None` when it is nothing a ref can carry: a platform's own
/// emote, an emoji, anything with no id. the picture comes from the address first, then the id the emote
/// carries; a heatsync copy or upload is its 64-hex hash.
pub fn entry_of_emote(e: &Emote) -> Option<ListEntry> {
    let name = e.real.as_deref().unwrap_or(&e.name);
    if !is_word(name) {
        return None;
    }
    let (p, id) = picture_of(e)?;
    ListEntry::make(p, &id, name, None, e.zero_width).map(|(entry, _)| entry)
}

fn picture_of(e: &Emote) -> Option<(Prov, String)> {
    const NATIVE: [&str; 12] = [
        "twitch",
        "kick",
        "youtube",
        "emoji",
        "subscription",
        "subscriptions",
        "follower",
        "bitstier",
        "limitedtime",
        "hypetrain",
        "prime",
        "rewards",
    ];
    if NATIVE.contains(&e.provider.as_str()) {
        return None;
    }
    let pic = crate::emote::picture_of(&e.url);
    if let Some((head, id)) = pic.split_once(':') {
        if let Some(p @ (Prov::Stv | Prov::Bttv | Prov::Ffz)) = Prov::parse(head) {
            return Some((p, id.to_string()));
        }
    }
    if let Some(p @ (Prov::Stv | Prov::Bttv | Prov::Ffz)) = Prov::parse(&e.provider) {
        return (!e.id.is_empty()).then(|| (p, e.id.clone()));
    }
    let mine = matches!(
        e.provider.as_str(),
        "" | "inventory" | "heatsync" | "hs" | "upload"
    );
    let hash = e.id.len() == 64 && e.id.bytes().all(|b| b.is_ascii_hexdigit());
    (mine && hash).then(|| (Prov::Hs, e.id.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(p: Prov, id: &str, n: &str, a: Option<&str>) -> ListEntry {
        ListEntry::make(p, id, n, a, false)
            .expect("a clean entry")
            .0
    }

    const K1: &str = "60a1b2c3d4e5f60718293a4b";
    const K2: &str = "5f1a2b3c4d5e6f708192a3b4";

    #[test]
    fn crc_is_the_zlib_one() {
        assert_eq!(crc32(""), "00000000");
        assert_eq!(crc32("123456789"), "cbf43926");
    }

    #[test]
    fn a_word_is_one_token_of_at_most_fifty_utf16_units() {
        assert!(is_word("KEKW"));
        assert!(!is_word(""));
        assert!(!is_word("a b"));
        assert!(!is_word("a\u{feff}b"));
        // u+0085 is no space to the site's `\s`, so it is no space here
        assert!(is_word("a\u{85}b"));
        assert!(is_word(&"x".repeat(50)));
        assert!(!is_word(&"x".repeat(51)));
        // an emoji is two units: 25 of them fit, 26 do not
        assert!(is_word(&"😀".repeat(25)));
        assert!(!is_word(&"😀".repeat(26)));
    }

    #[test]
    fn a_word_taken_in_any_case_comes_in_as_the_first_free_number() {
        let mut list = vec![e(Prov::Stv, K1, "KEKW", None)];
        let got = save(&mut list, e(Prov::Bttv, K2, "kekw", None), false);
        match got {
            Saved::Saved(s) => assert_eq!((s.n.as_str(), s.word()), ("kekw", "kekw2")),
            other => panic!("{other:?}"),
        }
        assert_eq!(list.len(), 2);
    }

    #[test]
    fn a_sent_pick_takes_the_word_and_the_old_picture_keeps_its_place() {
        let mut list = vec![e(Prov::Stv, K1, "KEKW", None)];
        save(&mut list, e(Prov::Bttv, K2, "kekw", None), true);
        assert_eq!(list[0].word(), "KEKW2");
        assert_eq!(list[1].word(), "kekw");
    }

    #[test]
    fn saving_what_is_held_says_so_and_a_full_list_keeps_everything() {
        let mut list = vec![e(Prov::Stv, K1, "KEKW", None)];
        assert!(matches!(
            save(&mut list, e(Prov::Stv, K1, "other", None), false),
            Saved::Have(_)
        ));
        let mut full: Vec<ListEntry> = (0..LIST_MAX)
            .map(|i| e(Prov::Ffz, &(i + 1).to_string(), &format!("w{i}"), None))
            .collect();
        assert_eq!(
            save(&mut full, e(Prov::Stv, K1, "new", None), false),
            Saved::Full
        );
        assert_eq!(full.len(), LIST_MAX);
    }

    #[test]
    fn a_rename_is_the_union_rules_for_words() {
        let mut list = vec![
            e(Prov::Stv, K1, "KEKW", None),
            e(Prov::Bttv, K2, "Pog", None),
        ];
        let k = list[0].key();
        assert_eq!(rename(&mut list, &k, "kek"), Renamed::Ok);
        assert_eq!(list[0].a.as_deref(), Some("kek"));
        assert_eq!(rename(&mut list, &k, "kek"), Renamed::Same);
        assert_eq!(rename(&mut list, &k, " POG "), Renamed::Taken);
        assert_eq!(rename(&mut list, &k, "a b"), Renamed::Bad);
        assert_eq!(rename(&mut list, "ffz:1", "x"), Renamed::Missing);
        // naming it what the picture is called clears the alias
        assert_eq!(rename(&mut list, &k, "KEKW"), Renamed::Ok);
        assert_eq!(list[0].a, None);
    }

    #[test]
    fn an_emote_the_app_holds_is_an_entry_only_when_a_ref_can_carry_it() {
        let mut em = emote_of(
            &e(Prov::Stv, K1, "KEKW", Some("kek")),
            format!("https://cdn.7tv.app/emote/{K1}/1x.webp"),
        );
        assert_eq!(em.real.as_deref(), Some("KEKW"));
        let back = entry_of_emote(&em).expect("a 7tv picture");
        assert_eq!((back.n.as_str(), back.a.as_deref()), ("KEKW", None));
        em.provider = "twitch".into();
        em.url = "https://static-cdn.jtvnw.net/emoticons/v2/25/default/dark/1.0".into();
        assert_eq!(entry_of_emote(&em), None);
    }
}
