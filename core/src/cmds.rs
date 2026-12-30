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
    /// a moderator panel command: it runs through the account's mod routes in the focused room.
    Panel,
    /// goes out as a chat line: the line the person typed, or (`/shrug` and kin) with its face on it.
    Say,
}

/// how `/help` groups the commands, in the order it prints them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Group {
    Channels,
    Tabs,
    Talk,
    Emotes,
    Filters,
    People,
    Mod,
    Help,
}

impl Group {
    pub const ALL: [Group; 8] = [
        Group::Channels,
        Group::Tabs,
        Group::Talk,
        Group::Emotes,
        Group::Filters,
        Group::People,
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
            Group::Filters => "slash.g_filters",
            Group::People => "people.g_people",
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

use Group::{Channels, Emotes, Filters, Help, Mod, People, Tabs, Talk};
use Route::{Ours, Say};

pub const TABLE: &[Spec] = &[
    c("join", &["j"], "<channel>", "slash.d_join", Channels, Ours),
    c("open", &[], "<channel>", "slash.d_open", Channels, Ours),
    c("hidebots", &[], "", "slash.d_hidebots", Filters, Ours),
    c("hidecmds", &[], "", "slash.d_hidecmds", Filters, Ours),
    c("hidedupes", &[], "", "slash.d_hidedupes", Filters, Ours),
    c("holiday", &[], "", "slash.d_holiday", Emotes, Ours),
    c("quiet", &[], "", "slash.d_quiet", Filters, Ours),
    c("streamer", &[], "", "slash.d_streamer", Filters, Ours),
    c(
        "part",
        &["leave", "close"],
        "[channel]",
        "slash.d_part",
        Channels,
        Ours,
    ),
    c("quit", &["q", "exit"], "", "slash.d_quit", Channels, Ours),
    c("tour", &[], "", "slash.d_tour", Channels, Ours),
    c(
        "sharelayout",
        &["sl", "share"],
        "",
        "slash.d_sharelayout",
        Channels,
        Ours,
    ),
    c("layout", &[], "<link>", "slash.d_layout", Channels, Ours),
    c("mytabs", &[], "", "slash.d_mytabs", Channels, Ours),
    c("mentions", &[], "", "slash.d_mentions", Tabs, Ours),
    c(
        "only",
        &[],
        "[twitch|kick|youtube]",
        "slash.d_only",
        Tabs,
        Ours,
    ),
    c("people", &[], "<name>", "slash.d_people", People, Ours),
    c("gif", &["gifs"], "[words]", "slash.d_gif", Emotes, Ours),
    c("registry", &[], "[name]", "slash.d_registry", People, Ours),
    c("summary", &["stats"], "", "slash.d_summary", Tabs, Ours),
    c(
        "category",
        &["categories"],
        "[name]",
        "slash.d_category",
        Tabs,
        Ours,
    ),
    c(
        "subscribe",
        &[],
        "[twitch|kick|youtube]",
        "slash.d_subscribe",
        Tabs,
        Ours,
    ),
    c(
        "feed",
        &[],
        "[hot|new|following|mine|#tag|search <words>|@name|import]",
        "slash.d_feed",
        Tabs,
        Ours,
    ),
    c("whispers", &[], "", "slash.d_whispers", Tabs, Ours),
    c("modlog", &[], "", "slash.d_modlog", Tabs, Ours),
    c("lclear", &["lc"], "", "slash.d_lclear", Tabs, Ours),
    c(
        "w",
        &["whisper"],
        "<user> <message>",
        "slash.d_w",
        Talk,
        Ours,
    ),
    c("dm", &[], "<user> <message>", "slash.d_dm", Talk, Ours),
    c(
        "group",
        &[],
        "<name,name,…|#thread> <message>",
        "slash.d_group",
        Talk,
        Ours,
    ),
    c("r", &[], "<message>", "slash.d_r", Talk, Ours),
    c("clearsent", &[], "", "slash.d_clearsent", Talk, Ours),
    c("user", &["u"], "<name>", "slash.d_user", People, Ours),
    c("note", &[], "<user> [text]", "slash.d_note", People, Ours),
    c("delnote", &[], "<user>", "slash.d_delnote", People, Ours),
    c(
        "cmd",
        &["commands"],
        "add|del <name> …",
        "slash.d_cmd",
        Talk,
        Ours,
    ),
    c("shrug", &[], "[text]", "slash.d_shrug", Talk, Say),
    c("tableflip", &[], "[text]", "slash.d_tableflip", Talk, Say),
    c("unflip", &[], "[text]", "slash.d_unflip", Talk, Say),
    c(
        "alert",
        &["alerts"],
        "[add [-c] <word, words or /re/> | pause|resume|del <n>]",
        "slash.d_alert",
        Filters,
        Ours,
    ),
    c("pin", &[], "", "slash.d_pin", Mod, Ours),
    c("unpin", &[], "", "slash.d_unpin", Mod, Ours),
    c("follow", &[], "<user>", "slash.d_follow", Talk, Ours),
    c("unfollow", &[], "<user>", "slash.d_unfollow", Talk, Ours),
    c(
        "kickfollows",
        &[],
        "<names>",
        "slash.d_kickfollows",
        Talk,
        Ours,
    ),
    c("op", &[], "<text>", "slash.d_op", Talk, Ours),
    c("re", &[], "<text>", "slash.d_re", Talk, Ours),
    c("quote", &[], "<post> <words>", "slash.d_quote", Talk, Ours),
    c("edit", &[], "<post> <words>", "slash.d_edit", Talk, Ours),
    c("saved", &[], "[more]", "slash.d_saved", Talk, Ours),
    c("pinned", &[], "", "slash.d_pinned", Talk, Ours),
    c("trending", &[], "", "slash.d_trending", People, Ours),
    c("sets", &[], "", "slash.d_sets", Talk, Ours),
    c("vod", &[], "<id|link> [time]", "slash.d_vod", People, Ours),
    c(
        "tags",
        &[],
        "[follow|unfollow <tag>]",
        "slash.d_tags",
        Talk,
        Ours,
    ),
    c("react", &[], "<post> <emote>", "slash.d_react", Talk, Ours),
    c(
        "report",
        &[],
        "<post> <reason> [details]",
        "slash.d_report",
        Talk,
        Ours,
    ),
    c("me", &[], "<text>", "slash.d_me", Talk, Say),
    c(
        "emote",
        &[],
        "add|rm|mv|undo|import …",
        "slash.d_emote",
        Emotes,
        Ours,
    ),
    c(
        "emotes",
        &[],
        "[refresh|code|load <code>|bring]",
        "slash.d_emotes",
        Emotes,
        Ours,
    ),
    c(
        "rule",
        &[],
        "add hide|highlight [color] <word>",
        "rule.d_rule",
        Filters,
        Ours,
    ),
    c("blockemote", &[], "<emote>", "slash.d_block", Emotes, Ours),
    c(
        "unblockemote",
        &[],
        "<emote>",
        "slash.d_unblock",
        Emotes,
        Ours,
    ),
    c("blockedemotes", &[], "", "slash.d_blocked", Emotes, Ours),
    c(
        "mute",
        &[],
        "<user> [10m|2h|3d|perm]",
        "people.d_mute",
        People,
        Ours,
    ),
    c("unmute", &[], "<user>", "people.d_unmute", People, Ours),
    c("block", &[], "<user>", "people.d_block", People, Ours),
    c("unblock", &[], "<user>", "people.d_unblock", People, Ours),
    c("hide", &[], "<user>", "people.d_hide", People, Ours),
    c("unhide", &[], "<user>", "people.d_unhide", People, Ours),
    c("mutes", &[], "", "people.d_mutes", People, Ours),
    c("nopings", &[], "[user]", "people.d_nopings", People, Ours),
    c("pings", &[], "<user>", "people.d_pings", People, Ours),
    c("blocks", &[], "", "people.d_blocks", People, Ours),
    c("ban", &[], "<user>", "slash.d_ban", Mod, Route::Mod),
    c(
        "banreason",
        &["banreasons"],
        "[add <reason>|del <n>]",
        "slash.d_banreason",
        Mod,
        Ours,
    ),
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
    c(
        "nuke",
        &[],
        "<term> [seconds]",
        "slash.d_nuke",
        Mod,
        Route::Mod,
    ),
    c(
        "slow",
        &["slowmode", "slowoff"],
        "[seconds|off]",
        "panel.d_slow",
        Mod,
        Route::Panel,
    ),
    c(
        "followers",
        &["followersonly", "followersoff"],
        "[10m|1h|1d|off]",
        "panel.d_followers",
        Mod,
        Route::Panel,
    ),
    c(
        "emoteonly",
        &["emoteonlyoff"],
        "[off]",
        "panel.d_emoteonly",
        Mod,
        Route::Panel,
    ),
    c(
        "subscribers",
        &["subs", "subonly", "subscribersoff"],
        "[off]",
        "panel.d_subscribers",
        Mod,
        Route::Panel,
    ),
    c(
        "unique",
        &["uniquechat", "r9k", "uniquechatoff"],
        "[off]",
        "panel.d_unique",
        Mod,
        Route::Panel,
    ),
    c("modes", &[], "", "panel.d_modes", Mod, Route::Panel),
    c(
        "shield",
        &[],
        "[on|off]",
        "panel.d_shield",
        Mod,
        Route::Panel,
    ),
    c(
        "warn",
        &[],
        "<user> <reason>",
        "panel.d_warn",
        Mod,
        Route::Panel,
    ),
    c(
        "announce",
        &[],
        "[primary|blue|green|orange|purple] <text>",
        "panel.d_announce",
        Mod,
        Route::Panel,
    ),
    c("vip", &[], "<user>", "panel.d_vip", Mod, Route::Panel),
    c("unvip", &[], "<user>", "panel.d_unvip", Mod, Route::Panel),
    c("mod", &[], "<user>", "panel.d_mod", Mod, Route::Panel),
    c("unmod", &[], "<user>", "panel.d_unmod", Mod, Route::Panel),
    c(
        "poll",
        &[],
        "<title> | <choice> | <choice> [| seconds]",
        "panel.d_poll",
        Mod,
        Route::Panel,
    ),
    c("endpoll", &[], "", "panel.d_endpoll", Mod, Route::Panel),
    c(
        "prediction",
        &["pred", "predict"],
        "<title> | <outcome> | <outcome> [| seconds]",
        "panel.d_prediction",
        Mod,
        Route::Panel,
    ),
    c(
        "lockprediction",
        &["lockpred"],
        "",
        "panel.d_lockprediction",
        Mod,
        Route::Panel,
    ),
    c(
        "resolveprediction",
        &["resolvepred"],
        "<n>",
        "panel.d_resolveprediction",
        Mod,
        Route::Panel,
    ),
    c(
        "cancelprediction",
        &["cancelpred"],
        "",
        "panel.d_cancelprediction",
        Mod,
        Route::Panel,
    ),
    c(
        "predictions",
        &[],
        "",
        "panel.d_predictions",
        Mod,
        Route::Panel,
    ),
    c(
        "blocked",
        &["blockedterms"],
        "",
        "panel.d_blocked",
        Mod,
        Route::Panel,
    ),
    c(
        "unbanrequests",
        &["unbans"],
        "",
        "panel.d_unbanrequests",
        Mod,
        Route::Panel,
    ),
    c("chatters", &[], "", "panel.d_chatters", Mod, Route::Panel),
    c(
        "held",
        &["automodqueue"],
        "",
        "panel.d_held",
        Mod,
        Route::Panel,
    ),
    c(
        "modtools",
        &["tools"],
        "",
        "panel.d_modtools",
        Mod,
        Route::Panel,
    ),
    c(
        "color",
        &["colour"],
        "<name|#hex>",
        "panel.d_color",
        Talk,
        Route::Panel,
    ),
    c("clip", &[], "", "panel.d_clip", Talk, Route::Panel),
    c(
        "automod",
        &[],
        "[0-4]",
        "panel.d_automod",
        Mod,
        Route::Panel,
    ),
    c("raid", &[], "<channel>", "panel.d_raid", Mod, Route::Panel),
    c(
        "shoutout",
        &["so"],
        "<user>",
        "panel.d_shoutout",
        Mod,
        Route::Panel,
    ),
    c(
        "importsettings",
        &[],
        "[file]",
        "slash.d_importsettings",
        Help,
        Ours,
    ),
    c(
        "exportsettings",
        &[],
        "",
        "slash.d_exportsettings",
        Help,
        Ours,
    ),
    c("help", &[], "[command]", "slash.d_help", Help, Ours),
    c("feedback", &[], "", "slash.d_feedback", Help, Ours),
    c("erase", &[], "", "slash.d_erase", Help, Ours),
    c("account", &[], "", "slash.d_account", Help, Ours),
    c("status", &[], "", "slash.d_status", Channels, Ours),
    c("watch", &[], "", "slash.d_watch", Channels, Ours),
    c("set", &[], "<setting> [value]", "slash.d_set", Help, Ours),
];

/// the command a typed verb (no slash) names, by name or alias, any case.
pub fn find(verb: &str) -> Option<&'static Spec> {
    let v = verb.to_lowercase();
    TABLE.iter().find(|s| s.is(&v))
}

/// the commands the typed word (no slash) narrows to, best first: the exact name, the exact alias,
/// names that start with it, aliases that start with it, then names or aliases that contain it;
/// alphabetical inside each step. the empty word lists them all, in table order.
pub fn matching(word: &str) -> Vec<&'static Spec> {
    let w = word.to_lowercase();
    if w.is_empty() {
        return TABLE.iter().collect();
    }
    let rank = |s: &Spec| -> Option<u8> {
        if s.name == w {
            Some(0)
        } else if s.aliases.contains(&w.as_str()) {
            Some(1)
        } else if s.name.starts_with(&w) {
            Some(2)
        } else if s.aliases.iter().any(|a| a.starts_with(&w)) {
            Some(3)
        } else if s.name.contains(&w) || s.aliases.iter().any(|a| a.contains(&w)) {
            Some(4)
        } else {
            None
        }
    };
    let mut out: Vec<(u8, &Spec)> = TABLE
        .iter()
        .filter_map(|s| rank(s).map(|r| (r, s)))
        .collect();
    out.sort_by_key(|(r, s)| (*r, s.name));
    out.into_iter().map(|(_, s)| s).collect()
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
        assert!(find("unraid").is_none());
    }

    #[test]
    fn matching_puts_prefixes_first_then_contains() {
        let names = |w: &str| matching(w).iter().map(|s| s.name).collect::<Vec<_>>();
        assert_eq!(
            names("ti"),
            [
                "timeout",
                "cancelprediction",
                "exportsettings",
                "importsettings",
                "lockprediction",
                "mentions",
                "prediction",
                "predictions",
                "resolveprediction",
                "unban"
            ]
        );
        assert_eq!(names("tim"), ["timeout", "unban"]);
        assert_eq!(
            names("un"),
            [
                "unban",
                "unbanrequests",
                "unblock",
                "unblockemote",
                "unflip",
                "unfollow",
                "unhide",
                "unique",
                "unmod",
                "unmute",
                "unpin",
                "unvip",
                "account",
                "announce"
            ]
        );
        assert_eq!(
            names("bl"),
            [
                "block",
                "blocked",
                "blockedemotes",
                "blockemote",
                "blocks",
                "tableflip",
                "unblock",
                "unblockemote"
            ]
        );
        assert_eq!(names("exit"), ["quit"]);
        // the exact name leads, then what it starts
        assert_eq!(names("me")[0], "me");
        assert_eq!(names("op")[0], "op");
        assert_eq!(names("w")[0], "w");
        assert_eq!(names("j")[0], "join", "an exact alias leads");
        assert_eq!(
            names("whisper")[0],
            "w",
            "an exact alias beats a longer name"
        );
        assert_eq!(names("")[0], "join");
        assert!(names("zzz").is_empty());
    }
}
