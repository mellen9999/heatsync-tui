//! your own slash commands: `/gg` → `good game {1}`. one rule for names, sizes and expansion, the site's
//! (`shared/user-commands.ts`) and the desktop's. pure text in, text out: this module only builds the line.
//! what the line then does is the ordinary send path's: an expansion that starts with `/` runs as that
//! command (`/cmd add b /ban {1}` makes `/b bob` run `/ban bob`, with its usual asks), once and no further,
//! because an expansion naming another of your commands is refused. every word in it is yours.
//!
//! placeholders: `{1}` `{2}` … the typed words, `{1+}` the rest from the nth word on, `{input}` everything
//! after the command, `{channel}` this tab's channel, `{user}` your own name. one pass over the template:
//! what a placeholder puts in is never read for placeholders again, and an unknown `{thing}` stays.

use std::collections::BTreeMap;

pub const MAX_CMDS: usize = 200;
pub const MAX_NAME: usize = 32;
/// a chat line's cap (twitch's): a longer result is refused, never cut.
pub const MAX_EXP: usize = 500;
/// the most bytes a commands file of these limits can hold: every command full, the expansion's 500
/// characters at up to 4 bytes each. a bigger file is not one of ours and is never written over.
pub const MAX_FILE: u64 = (MAX_CMDS * (MAX_NAME + 1 + MAX_EXP * 4 + 1)) as u64;

/// `/Gg` or `gg` → `gg`: 1-32 of a-z 0-9 _ - (typed case is folded).
pub fn name(s: &str) -> Option<String> {
    let n = s.strip_prefix('/').unwrap_or(s).to_ascii_lowercase();
    let ok = !n.is_empty()
        && n.len() <= MAX_NAME
        && n.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-');
    ok.then_some(n)
}

/// one line of text: control characters become spaces, trimmed.
fn clean(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .trim()
        .to_string()
}

/// `/gg good game {1}` → (gg, good game {1}), or the locale key that says why not.
pub fn entry(s: &str) -> Result<(String, String), &'static str> {
    let s = s.trim();
    let (n, rest) = s.split_once(char::is_whitespace).unwrap_or((s, ""));
    let Some(n) = name(n) else {
        return Err("usercmd.bad_name");
    };
    let exp = clean(rest);
    if exp.is_empty() {
        return Err("usercmd.empty");
    }
    if exp.chars().count() > MAX_EXP {
        return Err("usercmd.too_long");
    }
    Ok((n, exp))
}

/// the command a line starts with and what follows it: `/gg  hi there` → (gg, hi there).
pub fn split(line: &str) -> Option<(String, &str)> {
    let rest = line.trim_start().strip_prefix('/')?;
    let (w, tail) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
    Some((name(w)?, tail.trim()))
}

/// what a template can ask the line it expands for.
pub struct Ctx<'a> {
    pub channel: &'a str,
    pub user: Option<&'a str>,
}

/// why a template did not become a line (the locale key that says it).
#[derive(Debug, PartialEq)]
pub enum Fail {
    /// it wants a word, the channel or your name that is not there.
    Missing,
    /// the result is empty or longer than a chat line.
    Result,
}

/// the text of `template` for what was typed after the command.
pub fn expand(template: &str, input: &str, ctx: &Ctx) -> Result<String, Fail> {
    let words: Vec<(usize, &str)> = {
        let mut v = Vec::new();
        let mut start = None;
        for (i, c) in input.char_indices() {
            match (c.is_whitespace(), start) {
                (false, None) => start = Some(i),
                (true, Some(s)) => {
                    v.push((s, &input[s..i]));
                    start = None;
                }
                _ => {}
            }
        }
        if let Some(s) = start {
            v.push((s, &input[s..]));
        }
        v
    };
    let mut out = String::new();
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let Some(close) = after.find('}').filter(|c| *c <= 8) else {
            out.push('{');
            rest = after;
            continue;
        };
        let key = &after[..close];
        let plus = key.ends_with('+');
        let num = key.strip_suffix('+').unwrap_or(key);
        let n = (num.len() <= 3 && !num.is_empty() && num.bytes().all(|b| b.is_ascii_digit()))
            .then(|| num.parse::<usize>().unwrap_or(0))
            .filter(|n| *n >= 1);
        let value: Option<&str> = match key {
            "input" => Some(Some(input).filter(|i| !i.is_empty()).ok_or(Fail::Missing)?),
            "channel" => Some(
                Some(ctx.channel)
                    .filter(|c| !c.is_empty())
                    .ok_or(Fail::Missing)?,
            ),
            "user" => Some(ctx.user.filter(|u| !u.is_empty()).ok_or(Fail::Missing)?),
            _ => match n {
                Some(n) => {
                    let (at, w) = *words.get(n - 1).ok_or(Fail::Missing)?;
                    Some(if plus { &input[at..] } else { w })
                }
                None => None,
            },
        };
        match value {
            Some(v) => out.push_str(v),
            None => {
                out.push('{');
                out.push_str(key);
                out.push('}');
            }
        }
        rest = &after[close + 1..];
    }
    out.push_str(rest);
    let out = out.trim().to_string();
    if out.is_empty() || out.chars().count() > MAX_EXP {
        return Err(Fail::Result);
    }
    Ok(out)
}

/// the commands you made, kept one per line as `name expansion`.
#[derive(Default, Debug, Clone, PartialEq, Eq)]
pub struct Cmds {
    list: BTreeMap<String, String>,
    /// the file exists but could not be read as ours: nothing may be written over it.
    refused: bool,
}

impl Cmds {
    /// what stands in for a file that exists and was not taken.
    pub fn refused() -> Cmds {
        Cmds {
            refused: true,
            ..Cmds::default()
        }
    }

    pub fn is_refused(&self) -> bool {
        self.refused
    }

    /// put `from`'s entry for this name (or its absence) into this set, leaving the rest as this set
    /// has it. false = it would pass the cap.
    pub fn take_key(&mut self, from: &Cmds, name_typed: &str) -> bool {
        let Some(n) = name(name_typed) else {
            return false;
        };
        match from.list.get(&n) {
            Some(_) if !self.list.contains_key(&n) && self.list.len() >= MAX_CMDS => return false,
            Some(e) => {
                self.list.insert(n, e.clone());
            }
            None => {
                self.list.remove(&n);
            }
        }
        true
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        self.list.get(name).map(String::as_str)
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.list.keys().map(String::as_str)
    }

    pub fn len(&self) -> usize {
        self.list.len()
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// `gg good game {1}` → kept (a change to a name you have is fine at the cap); the name, or the
    /// locale key that says why not.
    pub fn add(&mut self, typed: &str) -> Result<String, &'static str> {
        let (n, exp) = entry(typed)?;
        if !self.list.contains_key(&n) && self.list.len() >= MAX_CMDS {
            return Err("usercmd.full");
        }
        self.list.insert(n.clone(), exp);
        Ok(n)
    }

    /// true = it was there.
    pub fn remove(&mut self, name_typed: &str) -> bool {
        name(name_typed).is_some_and(|n| self.list.remove(&n).is_some())
    }

    pub fn render(&self) -> String {
        self.list
            .iter()
            .map(|(n, e)| format!("{n} {e}\n"))
            .collect()
    }

    /// tolerant: a line that is not a command is skipped, and a name that repeats keeps its first line,
    /// as the desktop app reads the same file.
    pub fn parse(s: &str) -> Self {
        let mut c = Cmds::default();
        for line in s.lines() {
            if c.list.len() < MAX_CMDS {
                if let Ok((n, e)) = entry(line) {
                    c.list.entry(n).or_insert(e);
                }
            }
        }
        c
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> Ctx<'static> {
        Ctx {
            channel: "xqc",
            user: Some("me"),
        }
    }

    #[test]
    fn take_key_moves_one_command_and_the_biggest_file_is_under_the_cap() {
        let mut disk = Cmds::parse("a one\nb two\n");
        let mine = Cmds::parse("a changed\nc three\n");
        assert!(disk.take_key(&mine, "c"));
        assert!(disk.take_key(&mine, "b"), "gone on my side: gone");
        assert_eq!(disk.render(), "a one\nc three\n", "a was not asked for");
        assert!(Cmds::refused().is_refused() && !Cmds::default().is_refused());
        let line = format!("{} {}\n", "n".repeat(MAX_NAME), "😀".repeat(MAX_EXP));
        assert!((line.len() * MAX_CMDS) as u64 <= MAX_FILE);
    }

    #[test]
    fn a_name_is_lowercase_letters_digits_dash_and_underscore() {
        assert_eq!(name("/Gg"), Some("gg".into()));
        assert_eq!(name("a_b-1"), Some("a_b-1".into()));
        assert_eq!(name(""), None);
        assert_eq!(name("a b"), None);
        assert_eq!(name(&"a".repeat(33)), None);
        assert_eq!(name("é"), None);
    }

    #[test]
    fn an_entry_is_a_name_and_words_or_says_why_not() {
        assert_eq!(
            entry("/gg good  game {1}"),
            Ok(("gg".into(), "good  game {1}".into()))
        );
        assert_eq!(entry("gg"), Err("usercmd.empty"));
        assert_eq!(entry("g!g hi"), Err("usercmd.bad_name"));
        assert_eq!(
            entry(&format!("gg {}", "x".repeat(MAX_EXP + 1))),
            Err("usercmd.too_long")
        );
        assert_eq!(entry("gg a\u{1}b"), Ok(("gg".into(), "a b".into())));
    }

    #[test]
    fn the_placeholders_fill_from_what_was_typed() {
        let e = |t: &str, i: &str| expand(t, i, &ctx());
        assert_eq!(e("good game {1}", "bob jim"), Ok("good game bob".into()));
        assert_eq!(e("{2} then {1}", "a b"), Ok("b then a".into()));
        assert_eq!(e("say {1+}", "a  b c"), Ok("say a  b c".into()));
        assert_eq!(e("say {2+}", "a  b c"), Ok("say b c".into()));
        assert_eq!(e("{input}!", "hey you"), Ok("hey you!".into()));
        assert_eq!(e("hi {user} in {channel}", ""), Ok("hi me in xqc".into()));
    }

    #[test]
    fn a_missing_word_or_an_unusable_result_is_refused_and_an_unknown_name_stays() {
        let e = |t: &str, i: &str| expand(t, i, &ctx());
        assert_eq!(e("{1}", ""), Err(Fail::Missing));
        assert_eq!(e("{input}", ""), Err(Fail::Missing));
        assert_eq!(e("{3}", "a b"), Err(Fail::Missing));
        assert_eq!(
            expand(
                "{user}",
                "",
                &Ctx {
                    channel: "x",
                    user: None
                }
            ),
            Err(Fail::Missing)
        );
        assert_eq!(e("{thing} {0} {", "x"), Ok("{thing} {0} {".into()));
        assert_eq!(e("   ", "x"), Err(Fail::Result));
        assert_eq!(e("{1}", &"x".repeat(MAX_EXP + 1)), Err(Fail::Result));
    }

    #[test]
    fn what_a_placeholder_puts_in_is_never_expanded_again() {
        assert_eq!(expand("{1}", "{input}", &ctx()), Ok("{input}".into()));
        assert_eq!(expand("a{1}b", "é", &ctx()), Ok("aéb".into()));
    }

    #[test]
    fn a_name_that_repeats_in_the_file_keeps_its_first_line_as_the_desktop_does() {
        let c = Cmds::parse("gg a\nx one\n/GG b\ngg c\n");
        assert_eq!(c.get("gg"), Some("a"));
        assert_eq!(c.get("x"), Some("one"));
        assert_eq!(c.len(), 2);
    }

    #[test]
    fn the_list_keeps_changes_and_survives_a_save_and_garbage() {
        let mut c = Cmds::default();
        assert_eq!(c.add("gg good game {1}"), Ok("gg".into()));
        assert_eq!(c.add("/GG better {1}"), Ok("gg".into()));
        assert_eq!(c.get("gg"), Some("better {1}"));
        assert_eq!(c.add("x"), Err("usercmd.empty"));
        assert!(c.remove("/GG") && !c.remove("gg"));
        c.add("a one").unwrap();
        c.add("b two").unwrap();
        let back = Cmds::parse(&format!("{}\n\u{0}\nnope\n!bad x\n", c.render()));
        assert_eq!(back, c);
        for i in 0..MAX_CMDS {
            assert!(c.add(&format!("c{i} x")).is_ok() || c.len() >= MAX_CMDS);
        }
        assert_eq!(c.add("overflow x"), Err("usercmd.full"));
        assert!(
            c.add("a changed").is_ok(),
            "a name you have is fine at the cap"
        );
    }

    #[test]
    fn a_line_is_split_into_its_command_and_words() {
        assert_eq!(split("/Gg  hi there "), Some(("gg".into(), "hi there")));
        assert_eq!(split("/gg"), Some(("gg".into(), "")));
        assert_eq!(split("gg hi"), None);
        assert_eq!(split("/g!g hi"), None);
    }
}
