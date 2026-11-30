//! the one table of every slash command the box knows. the parser, the `/` list above the box and
//! `/help` all read it, so a command cannot exist in one and be missing from another: the parser
//! only resolves a verb through [`find`], and anything not here is not a command.

/// who runs the command once it is typed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Route {
    /// this app, locally or through heatsync.
    Ours,
    /// a mod action: the composer turns it into a real action through heatsync.
    Mod,
    /// goes to the platform as the line the person typed.
    Say,
}

/// how `/help` groups the commands, in the order it prints them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Group {
    Channels,
    Tabs,
    Talk,
    Emotes,
    Mod,
    Help,
}

impl Group {
    pub const ALL: [Group; 6] = [
        Group::Channels,
        Group::Tabs,
        Group::Talk,
        Group::Emotes,
        Group::Mod,
        Group::Help,
    ];

    /// the locale key of the heading.
    pub fn key(self) -> &'static str {
        match self {
            Group::Channels => "slash.g_channels",
            Group::Tabs => "slash.g_tabs",
            Group::Talk => "slash.g_talk",
            Group::Emotes => "slash.g_emotes",
            Group::Mod => "slash.g_mod",
            Group::Help => "slash.g_help",
        }
    }
}

pub struct Spec {
    /// the name without its slash.
    pub name: &'static str,
    pub aliases: &'static [&'static str],
    /// what follows the name: `<needed>` `[optional]`, empty for none.
    pub args: &'static str,
    /// the locale key of the one-line description.
    pub desc: &'static str,
    pub group: Group,
    pub route: Route,
}

impl Spec {
    /// `/name args`, as typed.
    pub fn usage(&self) -> String {
        if self.args.is_empty() {
            format!("/{}", self.name)
        } else {
            format!("/{} {}", self.name, self.args)
        }
    }

    fn is(&self, verb: &str) -> bool {
        self.name == verb || self.aliases.contains(&verb)
    }
}

const fn c(
    name: &'static str,
    aliases: &'static [&'static str],
    args: &'static str,
    desc: &'static str,
    group: Group,
    route: Route,
) -> Spec {
    Spec {
        name,
        aliases,
        args,
        desc,
        group,
        route,
    }
}

use Group::{Channels, Emotes, Help, Mod, Tabs, Talk};
use Route::{Ours, Say};

pub const TABLE: &[Spec] = &[
    c("join", &["j"], "<channel>", "slash.d_join", Channels, Ours),
    c("open", &[], "<channel>", "slash.d_open", Channels, Ours),
    c("keep", &[], "", "slash.d_keep", Channels, Ours),
    c(
        "part",
        &["leave", "close"],
        "[channel]",
        "slash.d_part",
        Channels,
        Ours,
    ),
    c("quit", &["q", "exit"], "", "slash.d_quit", Channels, Ours),
    c(
        "sharelayout",
        &["sl", "share"],
        "",
        "slash.d_sharelayout",
        Channels,
        Ours,
    ),
    c("layout", &[], "<link>", "slash.d_layout", Channels, Ours),
    c("mentions", &[], "", "slash.d_mentions", Tabs, Ours),
    c("feed", &[], "", "slash.d_feed", Tabs, Ours),
    c("whispers", &[], "", "slash.d_whispers", Tabs, Ours),
    c(
        "w",
        &["whisper"],
        "<user> <message>",
        "slash.d_w",
        Talk,
        Ours,
    ),
    c("dm", &[], "<user> <message>", "slash.d_dm", Talk, Ours),
    c("op", &[], "<text>", "slash.d_op", Talk, Ours),
    c("re", &[], "<text>", "slash.d_re", Talk, Ours),
    c("me", &[], "<text>", "slash.d_me", Talk, Say),
    c(
        "emote",
        &[],
        "add|rm|mv|undo …",
        "slash.d_emote",
        Emotes,
        Ours,
    ),
    c("emotes", &[], "[refresh]", "slash.d_emotes", Emotes, Ours),
    c(
        "block",
        &["blockemote"],
        "<emote>",
        "slash.d_block",
        Emotes,
        Ours,
    ),
    c(
        "unblock",
        &["unblockemote"],
        "<emote>",
        "slash.d_unblock",
        Emotes,
        Ours,
    ),
    c("blocked", &["blocks"], "", "slash.d_blocked", Emotes, Ours),
    c("ban", &[], "<user>", "slash.d_ban", Mod, Route::Mod),
    c(
        "unban",
        &["untimeout"],
        "<user>",
        "slash.d_unban",
        Mod,
        Route::Mod,
    ),
    c(
        "timeout",
        &[],
        "<user> [10m|1h] [reason]",
        "slash.d_timeout",
        Mod,
        Route::Mod,
    ),
    c(
        "delete",
        &[],
        "<user|message-id>",
        "slash.d_delete",
        Mod,
        Route::Mod,
    ),
    c("help", &[], "[command]", "slash.d_help", Help, Ours),
];

/// the command a typed verb (no slash) names, by name or alias, any case.
pub fn find(verb: &str) -> Option<&'static Spec> {
    let v = verb.to_lowercase();
    TABLE.iter().find(|s| s.is(&v))
}

/// the commands the typed word (no slash) narrows to: a name that starts with it, then an alias that
/// starts with it, then a name or alias that contains it. the empty word lists them all, in table order.
pub fn matching(word: &str) -> Vec<&'static Spec> {
    let w = word.to_lowercase();
    let names = |s: &Spec| std::iter::once(s.name).chain(s.aliases.iter().copied());
    let mut out: Vec<&Spec> = TABLE.iter().filter(|s| s.name.starts_with(&w)).collect();
    for pass in 0..2 {
        for s in TABLE {
            if out.iter().any(|o| std::ptr::eq(*o, s)) {
                continue;
            }
            let hit = names(s).any(|n| {
                if pass == 0 {
                    n.starts_with(&w)
                } else {
                    n.contains(&w)
                }
            });
            if hit {
                out.push(s);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::tr;

    #[test]
    fn no_name_or_alias_is_used_twice() {
        let mut seen = std::collections::HashSet::new();
        for s in TABLE {
            for n in std::iter::once(&s.name).chain(s.aliases) {
                assert!(seen.insert(*n), "/{n} is in the table twice");
            }
        }
    }

    #[test]
    fn every_command_has_its_words_in_the_english_file() {
        for s in TABLE {
            assert!(!tr(s.desc).is_empty(), "{} has no description", s.name);
        }
        for g in Group::ALL {
            assert!(!tr(g.key()).is_empty(), "{:?} has no heading", g);
        }
        for s in TABLE {
            assert!(Group::ALL.contains(&s.group));
        }
    }

    #[test]
    fn find_takes_names_and_aliases_in_any_case() {
        assert_eq!(find("J").map(|s| s.name), Some("join"));
        assert_eq!(find("Leave").map(|s| s.name), Some("part"));
        assert!(find("vip").is_none());
    }

    #[test]
    fn matching_puts_prefixes_first_then_contains() {
        let names = |w: &str| matching(w).iter().map(|s| s.name).collect::<Vec<_>>();
        assert_eq!(names("ti"), ["timeout", "mentions", "unban"]);
        assert_eq!(names("un"), ["unblock", "unban"]);
        assert_eq!(names("bl"), ["block", "blocked", "unblock"]);
        assert_eq!(names("exit"), ["quit"]);
        assert_eq!(names("")[0], "join");
        assert!(names("zzz").is_empty());
    }
}
