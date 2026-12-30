//! slash commands typed in the composer, the way every chat client does it.
//!
//! every command lives in `cmds::TABLE`; a verb is resolved through it and nowhere else. `/me` and
//! the mod commands (`/ban /unban /timeout /delete`) come back as `Send` for the composer to route.
//! a `/word` that is in no table row is `Unknown` and is never sent: twitch and kick post it as
//! plain chat text, so `/vip bob` would land in the room as a line. `//x` sends a literal `/x`.

/// one change to your own heatsync emotes: `/emote add|rm|mv|undo|import`.
#[derive(Debug, PartialEq)]
pub enum EmoteOp {
    /// add the emote this name draws as in the focused tab.
    Add(String),
    /// remove your emote of that name.
    Rm(String),
    /// rename one of yours: (old, new).
    Mv(String, String),
    /// undo your last emote change, server side.
    Undo,
    /// put a streamer's third-party emotes into your own: the channel, the platform when
    /// it was said (twitch is the server's default), and the providers to take (none = all).
    Import {
        channel: String,
        platform: Option<String>,
        providers: Vec<String>,
    },
}

/// what a line typed into the composer turns out to be.
#[derive(Debug, PartialEq)]
pub enum Cmd {
    Join(String),
    /// `/open <channel>` — add a channel as a tab (the same as `/join`).
    Open(String),
    /// `/hidebots` `/hidecmds` `/hidedupes` — flip a filter.
    Filter(crate::filter::Switch),
    /// `/holiday` — holiday emotes first, on or off.
    Holiday,
    /// `/quiet` — this tab's pings: no bell, title flash or notification (the row and the mentions list stay).
    Quiet,
    /// `/streamer` — hold back whisper and dm words and what a ping says, on or off.
    Streamer,
    /// leave a named channel, or the focused one when `None`.
    Part(Option<String>),
    Quit,
    /// `/tour` — the first-run tour again.
    Tour,
    /// `/lclear` (`/lc`) — empty the tab on screen, for you only.
    Lclear,
    /// `/clearsent` — forget the lines up and down bring back.
    ClearSent,
    /// `/set <setting> [value]` — a setting by its config name (lowercase); no value says what it is.
    Set(String, String),
    /// `/pinned` — the posts heatsync's admins pinned, listed in this tab.
    Pinned,
    /// `/trending` — the people with the most heat on heatsync, listed in this tab.
    Trending,
    /// `/vod <id|link> [time]` — a twitch vod's chat in a tab of its own.
    Vod(String),
    /// `/status` — this tab's twitch channel: live or not, title, game, and the chat modes on.
    Status,
    /// `/watch` — play this tab's live stream in mpv: a window, a tmux pane, or the whole screen.
    Watch,
    /// open (or focus) a virtual tab: `/mentions`, `/feed`, `/whispers`, `/modlog`.
    Tab(crate::TabKind),
    /// `/feed <view>`: the feed tab showing one view (hot, new, following, #tag).
    FeedView(String),
    /// `/subscribe [platform]`: the tab's streamer's subscribe page, in the browser.
    Subscribe(Option<String>),
    /// `/only [platform]`: a merged tab shows one platform's lines; no platform shows them all again.
    Only(Option<String>),
    /// `/category [name]`: the categories live now, or what is live in one.
    Category(Option<String>),
    /// `/people <words>`: heatsync profiles whose name has the words.
    FindPeople(String),
    /// `/gif [words]`: heatsync's gif library, the busiest or the ones the words find.
    FindGif(String),
    /// `/registry [name]`: the streamer's channels on the other platforms.
    Registry(Option<String>),
    /// `/summary`: this tab's stream stats.
    Summary,
    /// `/feedback`: heatsync's feedback board, in the browser.
    Feedback,
    /// `/erase`: the page that removes your messages from the public archive, in the browser.
    Erase,
    /// `/account`: your account settings (export your data, delete the account), in the browser.
    Account,
    /// `/w <user> <text>` — a twitch whisper through heatsync.
    Whisper(String, String),
    /// `/dm <user> <text>` — a heatsync direct message.
    Dm(String, String),
    /// `/r <text>` — answer whoever whispered or dm'd you last.
    Reply(String),
    /// `/user <name>` — open that person's card.
    User(String),
    /// `/follow <user>` — follow a person on heatsync.
    Follow(String),
    /// `/unfollow <user>` — stop.
    Unfollow(String),
    /// `/kickfollows <names>` — the kick channels the extension copied, added to your follows. the names are
    /// already checked (see `kickfollows::names`); none good = empty.
    KickFollows(Vec<String>),
    /// `/report <post> <reason> [details]` — report a feed post.
    Report {
        id: String,
        reason: &'static str,
        details: String,
    },
    /// `/saved [more]` — the posts you saved, newest first (`more` = the next page).
    Saved(bool),
    /// `/sets` — your saved emote sets, with the star on each.
    Sets,
    /// `/sets save <name>` — keep your current emotes as a set of that name (1 to 100 characters).
    SetSave(String),
    /// the trail of the list on this device (undo is `/emote undo`).
    Trail(Trail),
    /// `/tags [follow|unfollow <tag>]` — the tags you follow, or follow / unfollow one.
    Tags(TagCmd),
    /// `/quote <post> <words>` — post to the feed with another post quoted under it.
    Quote(String, String),
    /// `/edit <post> <words>` — your own post says this instead (its first ten minutes).
    Edit(String, String),
    /// `/group <name,name,…|#thread> <words>` — start a group dm with those people, or send to one you are in.
    Group(GroupTo, String),
    /// `/react <post> <emote>` — react to a feed post with one of your emotes (again takes it back).
    React(String, String),
    /// `/op <text>` — post to the heatsync feed.
    Op(String),
    /// `/re <text>` — reply to the last OP you posted.
    Re(String),
    /// `/blockemote <emote>` — hide that exact emote everywhere.
    BlockEmote(String),
    /// `/unblockemote <emote>` — bring it back.
    UnblockEmote(String),
    /// `/blockedemotes` — list the emotes hidden.
    BlockedEmotes,
    /// `/mute /unmute /block /unblock /hide /unhide /mutes /blocks /nopings /pings` — the people you silence.
    People(People),
    /// `/emote add|rm|mv|undo|import` — manage your own heatsync emotes.
    Emote(EmoteOp),
    /// `/emotes` — list your own heatsync emotes.
    Emotes,
    /// `/emotes refresh` — re-read this tab's channel emotes now.
    EmotesRefresh,
    /// `/emotes code` — copy your list as a code (plain text, nothing is sent anywhere).
    EmotesCode,
    /// `/emotes load <code>` — add the pictures of a pasted code to your list.
    EmotesLoad(String),
    /// `/emotes bring` — bring the emotes kept on this device into your account.
    EmotesBring,
    /// `/sharelayout` (`/sl`, `/share`) — copy the open channels as a heatsync.org/m/ link.
    Share,
    /// `/layout <link>` — open the channels in a share link.
    Layout(String),
    /// `/mytabs`: read the tabs saved on the heatsync account now.
    MyTabs,
    /// `/help` lists every command; `/help <command>` explains one.
    Help(Option<String>),
    /// a `/word` that is no command (`/xyz`, lowercased): refused here, never sent.
    Unknown(String),
    /// send these bytes to the platform as an ordinary message.
    Send(String),
    /// a client command we recognise but that was typed without its argument.
    Usage(&'static str),
    /// `/rule ...` — the word rules.
    Rule(RuleCmd),
    /// `/banreason ...` — the quick reasons a ban offers.
    BanReason(ReasonCmd),
    /// `/cmd` — your own slash commands.
    UserCmd(UserCmd),
    /// `/alert` — your word alerts.
    Alert(AlertCmd),
    /// `/importsettings [file]` and `/exportsettings` — the settings backup file.
    Backup(Backup),
    /// `/pin` says how to pin a line; `/unpin` takes the room's pin down.
    Pin(bool),
    /// `/note <user> [text]` and `/delnote <user>` — a private note on a person.
    Note(NoteCmd),
    /// the same, with the command named in it.
    UsageFor(String),
}

/// how long a `/mute` lasts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Len {
    /// a day, like the desktop.
    Default,
    /// this many seconds.
    For(u64),
    Forever,
}

/// where `/group` sends: a group you are in (its thread id), or a new one with these heatsync names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GroupTo {
    Thread(String),
    New(Vec<String>),
}

/// the most people a new group names (the route's own limit; you are the one more).
pub const GROUP_MAX: usize = 49;

/// `/group`'s first word: `#<thread>` or names split by commas (an `@` before one is dropped, the same
/// name twice is once).
fn group_to(word: &str) -> Option<GroupTo> {
    if let Some(t) = word.strip_prefix('#') {
        return (!t.is_empty() && t.len() <= 20 && t.bytes().all(|b| b.is_ascii_digit()))
            .then(|| GroupTo::Thread(t.into()));
    }
    let mut names: Vec<String> = Vec::new();
    for n in word.split(',') {
        let n = n.trim().trim_start_matches('@');
        if n.is_empty() {
            continue;
        }
        if n.chars().count() > 64 || n.chars().any(|c| c.is_control() || c.is_whitespace()) {
            return None;
        }
        if !names.iter().any(|m| m.eq_ignore_ascii_case(n)) {
            names.push(n.into());
        }
    }
    (1..=GROUP_MAX)
        .contains(&names.len())
        .then_some(GroupTo::New(names))
}

/// what the list kept on this device does beside the account's own commands: `/emote redo|removed|restore <word>`
/// and `/sets use|rm <name>`. all of it works with no login.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trail {
    Redo,
    Removed,
    Restore(String),
    SetUse(String),
    SetRm(String),
}

/// `/tags`: the feed tags you follow, or follow / unfollow one (a lowercase name, no `#`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TagCmd {
    List,
    Follow(String),
    Unfollow(String),
}

/// the word rules, as the desktop's `/rule` has them (the keyword kind of it).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RuleCmd {
    List,
    /// action (`hide` | `highlight`), the colour word if one was given, the phrase.
    Add(String, Option<String>, String),
    Del(String),
    Enable(String, bool),
    Shift(String, bool),
    /// a highlight also lands in the mentions tab, or stops doing so.
    Notify(String, bool),
}

/// the quick ban reasons: list them, add one (the rest of the line), take one out by its number.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReasonCmd {
    List,
    Add(String),
    Del(usize),
}

fn ban_reason(arg: Option<&str>) -> Cmd {
    let usage = || Cmd::Usage(crate::i18n::tr("slash.usage_banreason"));
    let a = arg.unwrap_or_default().trim();
    let (verb, rest) = a.split_once(char::is_whitespace).unwrap_or((a, ""));
    let rest = rest.trim();
    match verb.to_lowercase().as_str() {
        "" | "list" if rest.is_empty() => Cmd::BanReason(ReasonCmd::List),
        "add" if !rest.is_empty() => Cmd::BanReason(ReasonCmd::Add(rest.into())),
        "del" | "rm" | "remove" => rest
            .parse()
            .ok()
            .filter(|n| *n > 0)
            .map_or_else(usage, |n| Cmd::BanReason(ReasonCmd::Del(n))),
        _ => usage(),
    }
}

/// the settings backup: read a file in (none = the one in the config folder), or write one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Backup {
    Import(Option<String>),
    Export,
}

/// your word alerts: `/alert`, `/alert add [-c] <word, words or /regex/>`, `/alert pause|resume|del <n>`, where n
/// is the number the list gives each one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AlertCmd {
    List,
    /// the pattern as typed, and whether upper and lower case count.
    Add {
        pattern: String,
        case: bool,
    },
    /// would this alert catch this line? asked of the account, nothing is saved.
    Try {
        pattern: String,
        case: bool,
        line: String,
    },
    Pause(usize),
    Resume(usize),
    Del(usize),
}

/// your own slash commands: `/cmd`, `/cmd add gg good game {1}`, `/cmd del gg`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UserCmd {
    List,
    /// the name and its words, as typed.
    Add(String),
    Del(String),
}

/// a private note on a person: the name as typed (`bob`, `kick:bob`), then the text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoteCmd {
    /// no text takes the note away.
    Set(String, String),
    Del(String),
}

/// `/rule` and what follows it.
/// `/alert` and what follows it.
fn alert(arg: Option<&str>) -> Cmd {
    let usage = || Cmd::Usage(crate::i18n::tr("alert.usage"));
    let (verb, tail) = arg
        .map(|a| a.split_once(char::is_whitespace).unwrap_or((a, "")))
        .unwrap_or(("", ""));
    let tail = tail.trim();
    let n = || tail.parse::<usize>().ok().filter(|n| *n > 0);
    match (verb.to_lowercase().as_str(), tail.is_empty()) {
        ("" | "list", true) => Cmd::Alert(AlertCmd::List),
        ("add", false) => {
            // `-c` first: upper and lower case count
            let (case, pattern) = match tail.split_once(char::is_whitespace) {
                Some(("-c", rest)) => (true, rest.trim()),
                None if tail == "-c" => (true, ""),
                _ => (false, tail),
            };
            if pattern.is_empty() {
                usage()
            } else {
                Cmd::Alert(AlertCmd::Add {
                    pattern: pattern.into(),
                    case,
                })
            }
        }
        ("try", true) => Cmd::Usage(crate::i18n::tr("alert.try_usage")),
        ("try", false) => {
            let (case, rest) = match tail.split_once(char::is_whitespace) {
                Some(("-c", rest)) => (true, rest.trim()),
                _ => (false, tail),
            };
            // the alert, then ` | `, then a line to try it on
            match rest.split_once(" | ") {
                Some((pattern, line)) if !pattern.trim().is_empty() && !line.trim().is_empty() => {
                    Cmd::Alert(AlertCmd::Try {
                        pattern: pattern.trim().into(),
                        case,
                        line: line.trim().into(),
                    })
                }
                _ => Cmd::Usage(crate::i18n::tr("alert.try_usage")),
            }
        }
        ("pause" | "off", false) => n().map_or_else(usage, |n| Cmd::Alert(AlertCmd::Pause(n))),
        ("resume" | "on", false) => n().map_or_else(usage, |n| Cmd::Alert(AlertCmd::Resume(n))),
        ("del" | "rm" | "remove", false) => {
            n().map_or_else(usage, |n| Cmd::Alert(AlertCmd::Del(n)))
        }
        _ => usage(),
    }
}

fn rule(arg: Option<&str>) -> Cmd {
    use crate::rules::INKS;
    let usage = || Cmd::Usage(crate::i18n::tr("rule.usage"));
    let (verb, tail) = arg
        .map(|a| a.split_once(char::is_whitespace).unwrap_or((a, "")))
        .unwrap_or(("", ""));
    let tail = tail.trim();
    let one = || (!tail.is_empty() && !tail.contains(char::is_whitespace)).then(|| tail.to_owned());
    let key = |f: &dyn Fn(String) -> RuleCmd| one().map_or_else(usage, |k| Cmd::Rule(f(k)));
    match verb.to_lowercase().as_str() {
        "" | "list" if tail.is_empty() => Cmd::Rule(RuleCmd::List),
        "add" => {
            let (action, rest) = tail.split_once(char::is_whitespace).unwrap_or((tail, ""));
            let action = action.to_lowercase();
            if !matches!(action.as_str(), "hide" | "highlight") {
                return usage();
            }
            let mut rest = rest.trim();
            // the desktop names a kind first; only the word kind is here
            let (w, after) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
            match w.to_lowercase().as_str() {
                "keyword" if !after.trim().is_empty() => rest = after.trim(),
                "regex" | "user" | "badge" | "msgtype" | "expr" if !after.trim().is_empty() => {
                    return Cmd::Usage(crate::i18n::tr("rule.only_words"))
                }
                _ => {}
            }
            // a highlight may open with its colour, when a phrase follows it
            let (w, after) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
            let ink = INKS
                .iter()
                .find(|c| c.0 == w.to_lowercase())
                .filter(|_| action == "highlight" && !after.trim().is_empty());
            match ink {
                Some(c) => Cmd::Rule(RuleCmd::Add(action, Some(c.0.into()), after.trim().into())),
                None if rest.is_empty() => usage(),
                None => Cmd::Rule(RuleCmd::Add(action, None, rest.into())),
            }
        }
        "del" | "rm" | "remove" => key(&RuleCmd::Del),
        "on" => key(&|k| RuleCmd::Enable(k, true)),
        "off" => key(&|k| RuleCmd::Enable(k, false)),
        "notify" => match tail.split_whitespace().collect::<Vec<_>>()[..] {
            [k, "on"] => Cmd::Rule(RuleCmd::Notify(k.to_owned(), true)),
            [k, "off"] => Cmd::Rule(RuleCmd::Notify(k.to_owned(), false)),
            _ => usage(),
        },
        "up" => key(&|k| RuleCmd::Shift(k, true)),
        "down" => key(&|k| RuleCmd::Shift(k, false)),
        _ => usage(),
    }
}

/// the commands about people, as the desktop app has them (`filtercmd`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum People {
    Mute(String, Len),
    Unmute(String),
    /// toggles. the name as typed too (an emote name keeps its case).
    Block(String, String),
    Unblock(String),
    /// this tab only, until restart: hide (true) or bring back (false).
    Hide(String, bool),
    Mutes,
    Blocks,
    /// `/nopings <user>`: their lines never ping you. the name is a `platform:login` key when one was
    /// typed, else bare (the tab's platform is put on it).
    NoPing(String),
    /// `/pings <user>`: they may ping you again.
    Ping(String),
    /// `/nopings` alone: who is on the list.
    NoPings,
}

/// the people commands. a bad or missing name answers with the usage line.
fn people(verb: &str, arg: Option<&str>) -> Cmd {
    use crate::people::{login, span, MAX_SPAN};
    let (first, tail) = arg
        .map(|a| a.split_once(char::is_whitespace).unwrap_or((a, "")))
        .unwrap_or(("", ""));
    let usage = |cmd: &str| Cmd::UsageFor(crate::i18n::trf("people.usage_user", &[("cmd", cmd)]));
    let who = login(first);
    Cmd::People(match verb {
        "mutes" => People::Mutes,
        "blocks" => People::Blocks,
        "nopings" | "pings" => {
            if first.is_empty() && verb == "nopings" {
                return Cmd::People(People::NoPings);
            }
            // `twitch:bob` names the platform; a bare name takes the tab's
            let typed = first.to_lowercase();
            let (p, n) = crate::people::split(&typed);
            let Some(k) = login(n).map(|n| crate::people::ukey(p, &n)) else {
                return if verb == "pings" {
                    usage(verb)
                } else {
                    Cmd::Usage(crate::i18n::tr("people.usage_noping"))
                };
            };
            return Cmd::People(if verb == "pings" {
                People::Ping(k)
            } else {
                People::NoPing(k)
            });
        }
        "mute" => match (who, tail.trim()) {
            (None, _) => return Cmd::Usage(crate::i18n::tr("people.usage_mute")),
            (Some(u), "") => People::Mute(u, Len::Default),
            (Some(u), "perm" | "forever") => People::Mute(u, Len::Forever),
            (Some(u), l) => match span(l).filter(|&s| s > 0 && s <= MAX_SPAN) {
                Some(s) => People::Mute(u, Len::For(s)),
                None => return Cmd::Usage(crate::i18n::tr("people.usage_mute")),
            },
        },
        v => match who {
            None => return usage(v),
            Some(u) => match v {
                "unmute" => People::Unmute(u),
                "block" => People::Block(u, first.trim_start_matches('@').to_owned()),
                "unblock" => People::Unblock(u),
                "hide" => People::Hide(u, true),
                _ => People::Hide(u, false),
            },
        },
    })
}

/// the faces `/shrug`, `/tableflip` and `/unflip` add to what you say (the site's and the extension's).
fn face(name: &str) -> Option<&'static str> {
    match name {
        "shrug" => Some(r"¯\_(ツ)_/¯"),
        "tableflip" => Some("(╯°□°)╯︵ ┻━┻"),
        "unflip" => Some("┬─┬ノ( ゜-゜ノ)"),
        _ => None,
    }
}

/// `/me <words>` → the words. a `/me` with nothing after it is not an action, it stays as typed.
pub fn me_body(text: &str) -> Option<&str> {
    let t = text.trim_start();
    t.get(..3).filter(|p| p.eq_ignore_ascii_case("/me"))?;
    let body = t[3..].strip_prefix(char::is_whitespace)?.trim();
    (!body.is_empty()).then_some(body)
}

/// parse one composer line. anything that isn't ours comes back as `Send`, so
/// platform commands are never swallowed.
/// a line that goes to a person, not a room: `/w` (and `/whisper`), `/dm` and `/r`. no room's emotes are read
/// for it: what the sent whisper draws is yours and the globals, so tab offers that. a `//w` is a line of text.
pub fn is_person_line(input: &str) -> bool {
    let Some(body) = input.trim_start().strip_prefix('/') else {
        return false;
    };
    let verb = body
        .split(char::is_whitespace)
        .next()
        .unwrap_or_default()
        .to_lowercase();
    verb.starts_with(|c: char| c.is_ascii_alphabetic())
        && crate::cmds::find(&verb).is_some_and(|c| matches!(c.name, "w" | "dm" | "r"))
}

pub fn parse(input: &str) -> Cmd {
    let line = input.trim();
    // `//x` escapes: sends a literal `/x`, the only way to start a message with
    // a slash. same convention chatterino uses.
    if let Some(rest) = line.strip_prefix("//") {
        return Cmd::Send(format!("/{rest}"));
    }
    let Some(body) = line.strip_prefix('/') else {
        return Cmd::Send(line.to_string());
    };
    let mut it = body.splitn(2, char::is_whitespace);
    let verb = it.next().unwrap_or_default().to_lowercase();
    let arg = it.next().map(str::trim).filter(|s| !s.is_empty());
    // a command word starts with a letter (the site's rule): `/`, `/ x`, `/:)`, `/3`, `/ツ` are text
    if !verb.starts_with(|c: char| c.is_ascii_alphabetic()) {
        return Cmd::Send(line.to_string());
    }
    let Some(spec) = crate::cmds::find(&verb) else {
        return Cmd::Unknown(format!("/{verb}"));
    };
    // `/shrug hi` → `hi ¯\_(ツ)_/¯`: a chat line with the face on it. words that start with a slash keep the
    // face in front, so they are never read as a command
    if let Some(f) = face(spec.name) {
        return Cmd::Send(match arg {
            Some(a) if a.starts_with('/') => format!("{f} {a}"),
            Some(a) => format!("{a} {f}"),
            None => f.to_string(),
        });
    }
    if spec.route != crate::cmds::Route::Ours {
        return Cmd::Send(line.to_string());
    }
    match spec.name {
        "join" => match arg {
            Some(a) => Cmd::Join(a.to_string()),
            None => Cmd::Usage(crate::i18n::tr("slash.usage_join")),
        },
        "open" => match arg {
            Some(a) => Cmd::Open(a.to_string()),
            None => Cmd::Usage(crate::i18n::tr("slash.usage_open")),
        },
        "hidebots" => Cmd::Filter(crate::filter::Switch::Bots),
        "hidecmds" => Cmd::Filter(crate::filter::Switch::Cmds),
        "hidedupes" => Cmd::Filter(crate::filter::Switch::Dupes),
        "holiday" => Cmd::Holiday,
        "quiet" => Cmd::Quiet,
        "streamer" => Cmd::Streamer,
        "part" => Cmd::Part(arg.map(str::to_string)),
        "quit" => Cmd::Quit,
        "tour" => Cmd::Tour,
        "lclear" => Cmd::Lclear,
        "clearsent" => Cmd::ClearSent,
        "status" => Cmd::Status,
        "watch" => Cmd::Watch,
        "pinned" => Cmd::Pinned,
        "trending" => Cmd::Trending,
        "vod" => Cmd::Vod(arg.unwrap_or_default().to_string()),
        "set" => match arg {
            Some(a) => {
                let (k, v) = a.split_once(char::is_whitespace).unwrap_or((a, ""));
                Cmd::Set(k.to_lowercase(), v.trim().to_string())
            }
            None => Cmd::Usage(crate::i18n::tr("slash.usage_set")),
        },
        "feed" if arg.is_some() => Cmd::FeedView(arg.unwrap_or_default().to_string()),
        "subscribe" => Cmd::Subscribe(arg.map(|a| a.trim().to_lowercase())),
        "only" => Cmd::Only(arg.map(|a| a.trim().to_lowercase())),
        "category" | "categories" => Cmd::Category(arg.map(|a| a.trim().to_string())),
        "people" => Cmd::FindPeople(arg.unwrap_or("").trim().to_string()),
        "gif" | "gifs" => Cmd::FindGif(arg.unwrap_or("").trim().to_string()),
        "registry" => Cmd::Registry(arg.map(|a| a.trim().to_string())),
        "summary" | "stats" => Cmd::Summary,
        "feedback" => Cmd::Feedback,
        "erase" => Cmd::Erase,
        "account" => Cmd::Account,
        "mentions" | "feed" | "whispers" | "modlog" => match crate::TabKind::parse(spec.name) {
            Some(k) => Cmd::Tab(k),
            None => Cmd::Send(line.to_string()),
        },
        "w" | "dm" => {
            let mut p = arg.unwrap_or_default().splitn(2, char::is_whitespace);
            let to = p.next().unwrap_or_default();
            let text = p.next().map(str::trim).unwrap_or_default();
            match (spec.name == "dm", to.is_empty() || text.is_empty()) {
                (true, true) => Cmd::Usage(crate::i18n::tr("slash.usage_dm")),
                (false, true) => Cmd::Usage(crate::i18n::tr("slash.usage_w")),
                (true, _) => Cmd::Dm(to.into(), text.into()),
                _ => Cmd::Whisper(to.into(), text.into()),
            }
        }
        "r" => match arg {
            Some(a) => Cmd::Reply(a.to_string()),
            None => Cmd::Usage(crate::i18n::tr("slash.usage_r")),
        },
        "user" => match arg.map(|a| a.trim_start_matches('@')) {
            Some(a) if !a.is_empty() && !a.contains(char::is_whitespace) => {
                Cmd::User(a.to_string())
            }
            _ => Cmd::Usage(crate::i18n::tr("slash.usage_user")),
        },
        "follow" | "unfollow" => {
            let who = arg.unwrap_or_default().trim_start_matches('@');
            match (
                spec.name == "follow",
                who.is_empty() || who.contains(char::is_whitespace),
            ) {
                (true, true) => Cmd::Usage(crate::i18n::tr("slash.usage_follow")),
                (false, true) => Cmd::Usage(crate::i18n::tr("slash.usage_unfollow")),
                (true, _) => Cmd::Follow(who.into()),
                _ => Cmd::Unfollow(who.into()),
            }
        }
        "kickfollows" => Cmd::KickFollows(crate::kickfollows::names(arg.unwrap_or_default())),
        "report" => {
            let mut w = arg.unwrap_or_default().splitn(3, char::is_whitespace);
            let id = w.next().unwrap_or_default();
            let reason = w.next().and_then(crate::feedact::reason);
            match reason {
                Some(reason) if crate::feedact::post_id(id) => Cmd::Report {
                    id: id.into(),
                    reason,
                    details: w.next().unwrap_or_default().trim().into(),
                },
                _ => Cmd::Usage(crate::i18n::tr("slash.usage_report")),
            }
        }
        "saved" => match arg {
            None => Cmd::Saved(false),
            Some(a) if a.eq_ignore_ascii_case("more") => Cmd::Saved(true),
            Some(_) => Cmd::Usage(crate::i18n::tr("slash.usage_saved")),
        },
        "sets" => match arg {
            None => Cmd::Sets,
            Some(a) => {
                let (verb, name) = a.split_once(char::is_whitespace).unwrap_or((a, ""));
                let name: String = name.split_whitespace().collect::<Vec<_>>().join(" ");
                match crate::emotesets::set_name(&name) {
                    Some(n) if verb.eq_ignore_ascii_case("save") => Cmd::SetSave(n),
                    Some(n) if verb.eq_ignore_ascii_case("use") => Cmd::Trail(Trail::SetUse(n)),
                    Some(n) if verb.eq_ignore_ascii_case("rm") => Cmd::Trail(Trail::SetRm(n)),
                    _ => Cmd::Usage(crate::i18n::tr("slash.usage_sets")),
                }
            }
        },
        "tags" => {
            let mut w = arg.unwrap_or_default().split_whitespace();
            let (verb, tag) = (w.next(), w.next());
            let tag = tag.and_then(crate::feedact::tag_name);
            match (verb.map(str::to_ascii_lowercase).as_deref(), tag, w.next()) {
                (None, _, _) => Cmd::Tags(TagCmd::List),
                (Some("follow"), Some(t), None) => Cmd::Tags(TagCmd::Follow(t)),
                (Some("unfollow"), Some(t), None) => Cmd::Tags(TagCmd::Unfollow(t)),
                _ => Cmd::Usage(crate::i18n::tr("slash.usage_tags")),
            }
        }
        "quote" => {
            let (id, words) = arg
                .and_then(|a| a.split_once(char::is_whitespace))
                .map(|(i, w)| (i, w.trim()))
                .unwrap_or_default();
            if crate::feedact::quote_id(id) && !words.is_empty() {
                Cmd::Quote(id.into(), words.into())
            } else {
                Cmd::Usage(crate::i18n::tr("slash.usage_quote"))
            }
        }
        "group" => {
            let (to, words) = arg
                .and_then(|a| a.split_once(char::is_whitespace))
                .map(|(t, w)| (t, w.trim()))
                .unwrap_or_default();
            match group_to(to) {
                Some(to) if !words.is_empty() => Cmd::Group(to, words.into()),
                _ => Cmd::Usage(crate::i18n::tr("slash.usage_group")),
            }
        }
        "edit" => {
            let (id, words) = arg
                .and_then(|a| a.split_once(char::is_whitespace))
                .map(|(i, w)| (i, w.trim()))
                .unwrap_or_default();
            if crate::feedact::post_id(id) && !words.is_empty() {
                Cmd::Edit(id.into(), words.into())
            } else {
                Cmd::Usage(crate::i18n::tr("slash.usage_edit"))
            }
        }
        "react" => {
            let mut w = arg.unwrap_or_default().split_whitespace();
            match (w.next(), w.next(), w.next()) {
                (Some(id), Some(emote), None) if crate::feedact::post_id(id) => {
                    Cmd::React(id.into(), emote.into())
                }
                _ => Cmd::Usage(crate::i18n::tr("slash.usage_react")),
            }
        }
        "blockemote" => match arg {
            Some(a) => Cmd::BlockEmote(a.to_string()),
            None => Cmd::Usage(crate::i18n::tr("slash.usage_block")),
        },
        "unblockemote" => match arg {
            Some(a) => Cmd::UnblockEmote(a.to_string()),
            None => Cmd::Usage(crate::i18n::tr("slash.usage_unblock")),
        },
        "blockedemotes" => Cmd::BlockedEmotes,
        "rule" => rule(arg),
        "banreason" | "banreasons" => ban_reason(arg),
        "cmd" => {
            let (verb, tail) = arg
                .map(|a| a.split_once(char::is_whitespace).unwrap_or((a, "")))
                .unwrap_or(("", ""));
            let tail = tail.trim();
            match (verb.to_lowercase().as_str(), tail.is_empty()) {
                ("" | "list", true) => Cmd::UserCmd(UserCmd::List),
                ("add", false) => Cmd::UserCmd(UserCmd::Add(tail.into())),
                ("del" | "rm" | "remove", false) => Cmd::UserCmd(UserCmd::Del(tail.into())),
                _ => Cmd::Usage(crate::i18n::tr("usercmd.usage")),
            }
        }
        "alert" => alert(arg),
        "importsettings" => Cmd::Backup(Backup::Import(arg.map(str::to_string))),
        "exportsettings" => Cmd::Backup(Backup::Export),
        "pin" | "unpin" => Cmd::Pin(spec.name == "unpin"),
        "note" | "delnote" => {
            let (first, tail) = arg
                .map(|a| a.split_once(char::is_whitespace).unwrap_or((a, "")))
                .unwrap_or(("", ""));
            match (spec.name == "note", first.is_empty()) {
                (true, true) => Cmd::Usage(crate::i18n::tr("slash.usage_note")),
                (false, true) => Cmd::Usage(crate::i18n::tr("slash.usage_delnote")),
                (true, _) => Cmd::Note(NoteCmd::Set(first.into(), tail.trim().into())),
                _ => Cmd::Note(NoteCmd::Del(first.into())),
            }
        }
        "mute" | "unmute" | "block" | "unblock" | "hide" | "unhide" | "mutes" | "blocks"
        | "nopings" | "pings" => people(spec.name, arg),
        "emote" => emote_op(arg),
        "emotes" => emotes_op(arg),
        "sharelayout" => Cmd::Share,
        "mytabs" => Cmd::MyTabs,
        "layout" => match arg {
            Some(a) => Cmd::Layout(a.to_string()),
            None => Cmd::Usage(crate::i18n::tr("slash.usage_layout")),
        },
        "op" => match arg {
            Some(a) => Cmd::Op(a.to_string()),
            None => Cmd::Usage(crate::i18n::tr("slash.usage_op")),
        },
        "re" => match arg {
            Some(a) => Cmd::Re(a.to_string()),
            None => Cmd::Usage(crate::i18n::tr("slash.usage_re")),
        },
        "help" => Cmd::Help(arg.map(str::to_string)),
        // a table row with no arm here is a bug the parity test names.
        _ => Cmd::Unknown(format!("/{verb}")),
    }
}

/// the rest of `/emotes …`: the list itself, or one of its few verbs. a code is read as typed (its case is
/// part of it), whatever the verb's case.
fn emotes_op(arg: Option<&str>) -> Cmd {
    let usage = || Cmd::Usage(crate::i18n::tr("slash.usage_emotes"));
    let words: Vec<&str> = arg.unwrap_or_default().split_whitespace().collect();
    match (
        words.first().map(|v| v.to_lowercase()).as_deref(),
        words.len(),
    ) {
        (None, _) => Cmd::Emotes,
        (Some("refresh"), 1) => Cmd::EmotesRefresh,
        (Some("code"), 1) => Cmd::EmotesCode,
        (Some("bring"), 1) => Cmd::EmotesBring,
        // a code is one token once its line breaks are gone; a wrapped paste arrives as several words
        (Some("load"), n) if n > 1 => Cmd::EmotesLoad(words[1..].concat()),
        _ => usage(),
    }
}

/// the rest of `/emote …`: a sub-verb and exactly the words it takes. emote names
/// are single words, so extra words mean a typo, never a longer name.
fn emote_op(arg: Option<&str>) -> Cmd {
    let usage = || Cmd::Usage(crate::i18n::tr("slash.usage_emote"));
    let words: Vec<&str> = arg.unwrap_or_default().split_whitespace().collect();
    let verb = words.first().map(|v| v.to_lowercase());
    match (verb.as_deref(), &words[words.len().min(1)..]) {
        (Some("add"), [n]) => Cmd::Emote(EmoteOp::Add((*n).into())),
        (Some("rm" | "remove"), [n]) => Cmd::Emote(EmoteOp::Rm((*n).into())),
        (Some("mv" | "rename"), [a, b]) => Cmd::Emote(EmoteOp::Mv((*a).into(), (*b).into())),
        (Some("undo"), []) => Cmd::Emote(EmoteOp::Undo),
        (Some("redo"), []) => Cmd::Trail(Trail::Redo),
        (Some("removed"), []) => Cmd::Trail(Trail::Removed),
        (Some("restore"), [w]) => Cmd::Trail(Trail::Restore((*w).into())),
        (Some("import"), [first, rest @ ..]) => import(first, rest).map_or_else(usage, Cmd::Emote),
        _ => usage(),
    }
}

const PROVIDERS: [&str; 3] = ["7tv", "bttv", "ffz"];

/// `/emote import <channel> [kick] [7tv|bttv|ffz …]`: the channel (a `kick:` prefix names the
/// platform too), then any of the platform word and the provider words, each once.
fn import(first: &str, rest: &[&str]) -> Option<EmoteOp> {
    let (mut platform, name) = match first.split_once(':') {
        Some((p @ ("twitch" | "kick"), n)) => (Some(p.to_string()), n),
        Some(_) => return None,
        None => (None, first),
    };
    let channel = name.trim_start_matches('#').to_lowercase();
    let ok = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    if channel.is_empty() || channel.len() > 50 || !channel.chars().all(ok) {
        return None;
    }
    let mut providers: Vec<String> = Vec::new();
    for w in rest.iter().map(|w| w.to_lowercase()) {
        if w == "twitch" || w == "kick" {
            if platform.replace(w).is_some() {
                return None;
            }
        } else if PROVIDERS.contains(&w.as_str()) && !providers.contains(&w) {
            providers.push(w);
        } else {
            return None;
        }
    }
    Some(EmoteOp::Import {
        channel,
        platform,
        providers,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn join_takes_a_channel() {
        assert_eq!(parse("/join hot"), Cmd::Join("hot".into()));
        assert_eq!(parse("/j x_7"), Cmd::Join("x_7".into()));
        assert_eq!(
            parse("/join kick:t_demo_room_1"),
            Cmd::Join("kick:t_demo_room_1".into())
        );
        assert_eq!(parse("  /join   hot  "), Cmd::Join("hot".into()));
    }

    #[test]
    fn r_answers_the_last_whisper_and_user_opens_a_card() {
        assert_eq!(parse("/r hi there"), Cmd::Reply("hi there".into()));
        assert!(matches!(parse("/r"), Cmd::Usage(_)));
        assert_eq!(parse("/user @Bob"), Cmd::User("Bob".into()));
        assert_eq!(parse("/u bob"), Cmd::User("bob".into()));
        assert!(matches!(parse("/user"), Cmd::Usage(_)));
        assert!(matches!(parse("/user two words"), Cmd::Usage(_)));
    }

    #[test]
    fn report_and_react_name_a_feed_post_first() {
        assert_eq!(
            parse("/report k3x spam"),
            Cmd::Report {
                id: "k3x".into(),
                reason: "spam",
                details: String::new()
            }
        );
        assert_eq!(
            parse("/report k3x Harassment he keeps  doing it"),
            Cmd::Report {
                id: "k3x".into(),
                reason: "harassment",
                details: "he keeps  doing it".into()
            }
        );
        assert_eq!(parse("/saved"), Cmd::Saved(false));
        assert_eq!(parse("/saved More"), Cmd::Saved(true));
        assert_eq!(parse("/sets"), Cmd::Sets);
        assert_eq!(
            parse("/sets use  my  mix"),
            Cmd::Trail(Trail::SetUse("my mix".into()))
        );
        assert_eq!(
            parse("/sets rm mix"),
            Cmd::Trail(Trail::SetRm("mix".into()))
        );
        assert!(matches!(parse("/sets use"), Cmd::Usage(_)));
        assert_eq!(parse("/emote redo"), Cmd::Trail(Trail::Redo));
        assert_eq!(parse("/emote removed"), Cmd::Trail(Trail::Removed));
        assert_eq!(
            parse("/emote restore kek"),
            Cmd::Trail(Trail::Restore("kek".into()))
        );
        assert!(matches!(parse("/emote restore"), Cmd::Usage(_)));
        assert!(matches!(parse("/emote redo now"), Cmd::Usage(_)));
        assert!(matches!(parse("/sets 7"), Cmd::Usage(_)));
        assert_eq!(
            parse("/sets save  my  pogs "),
            Cmd::SetSave("my pogs".into())
        );
        assert_eq!(parse("/sets SAVE x"), Cmd::SetSave("x".into()));
        for bad in ["/sets save", "/sets save ", "/sets keep x"] {
            assert!(matches!(parse(bad), Cmd::Usage(_)), "{bad}");
        }
        assert!(matches!(
            parse(&format!("/sets save {}", "x".repeat(101))),
            Cmd::Usage(_)
        ));
        assert_eq!(parse("/tags"), Cmd::Tags(TagCmd::List));
        assert_eq!(
            parse("/tags follow #Linux"),
            Cmd::Tags(TagCmd::Follow("linux".into()))
        );
        assert_eq!(
            parse("/tags UNFOLLOW rust_lang"),
            Cmd::Tags(TagCmd::Unfollow("rust_lang".into()))
        );
        for bad in [
            "/tags follow",
            "/tags follow a",
            "/tags nope x",
            "/tags follow x y",
        ] {
            assert!(matches!(parse(bad), Cmd::Usage(_)), "{bad}");
        }
        assert!(matches!(parse("/saved all"), Cmd::Usage(_)));
        assert_eq!(
            parse("/quote k3x well said"),
            Cmd::Quote("k3x".into(), "well said".into())
        );
        for bad in [
            "/quote",
            "/quote k3x",
            "/quote k3x ",
            "/quote a_b hi",
            "/quote a/b hi",
        ] {
            assert!(matches!(parse(bad), Cmd::Usage(_)), "{bad}");
        }
        assert_eq!(
            parse("/group amy,@Bob,amy hi all"),
            Cmd::Group(
                GroupTo::New(vec!["amy".into(), "Bob".into()]),
                "hi all".into()
            )
        );
        assert_eq!(
            parse("/group #42 back again"),
            Cmd::Group(GroupTo::Thread("42".into()), "back again".into())
        );
        let many = vec!["p"; GROUP_MAX + 1]
            .iter()
            .enumerate()
            .map(|(i, p)| format!("{p}{i}"))
            .collect::<Vec<_>>()
            .join(",");
        for bad in [
            "/group".to_string(),
            "/group amy".into(),
            "/group amy,bob ".into(),
            "/group , hi".into(),
            "/group #4x hi".into(),
            "/group # hi".into(),
            format!("/group {many} hi"),
        ] {
            assert!(matches!(parse(&bad), Cmd::Usage(_)), "{bad}");
        }
        assert_eq!(
            parse("/edit k3x  fixed the typo "),
            Cmd::Edit("k3x".into(), "fixed the typo".into())
        );
        for bad in ["/edit", "/edit k3x", "/edit k3x  ", "/edit a/b hi"] {
            assert!(matches!(parse(bad), Cmd::Usage(_)), "{bad}");
        }
        assert_eq!(
            parse("/react k3x Pog"),
            Cmd::React("k3x".into(), "Pog".into())
        );
        for bad in [
            "/report",
            "/report k3x",
            "/report k3x rude",
            "/report a/b spam",
            "/react",
            "/react k3x",
            "/react k3x a b",
            "/react a/b Pog",
        ] {
            assert!(matches!(parse(bad), Cmd::Usage(_)), "{bad}");
        }
    }

    #[test]
    fn note_and_delnote_take_a_name_and_the_rest_is_the_text() {
        use super::NoteCmd::{Del, Set};
        assert_eq!(
            parse("/note bob  likes cats "),
            Cmd::Note(Set("bob".into(), "likes cats".into()))
        );
        assert_eq!(
            parse("/note kick:bob"),
            Cmd::Note(Set("kick:bob".into(), String::new()))
        );
        assert_eq!(parse("/delnote Bob x"), Cmd::Note(Del("Bob".into())));
        assert!(matches!(parse("/note"), Cmd::Usage(_)));
        assert!(matches!(parse("/delnote"), Cmd::Usage(_)));
    }

    #[test]
    fn a_face_is_added_after_what_you_say_and_a_slash_never_reaches_the_front() {
        assert_eq!(parse("/shrug"), Cmd::Send(r"¯\_(ツ)_/¯".into()));
        assert_eq!(
            parse("/Shrug  hi there "),
            Cmd::Send(r"hi there ¯\_(ツ)_/¯".into())
        );
        assert_eq!(
            parse("/tableflip rage"),
            Cmd::Send("rage (╯°□°)╯︵ ┻━┻".into())
        );
        assert_eq!(parse("/unflip"), Cmd::Send("┬─┬ノ( ゜-゜ノ)".into()));
        // never a command by the back door
        assert_eq!(
            parse("/shrug /ban bob"),
            Cmd::Send(r"¯\_(ツ)_/¯ /ban bob".into())
        );
    }

    #[test]
    fn me_takes_the_words_after_it_and_only_when_there_are_some() {
        assert_eq!(me_body("/me waves"), Some("waves"));
        assert_eq!(me_body("  /ME  waves  hi "), Some("waves  hi"));
        assert_eq!(me_body("/me"), None);
        assert_eq!(me_body("/me   "), None);
        assert_eq!(me_body("/menu x"), None);
        assert_eq!(me_body("hello /me x"), None);
    }

    #[test]
    fn the_settings_backup_commands_take_an_optional_file() {
        assert_eq!(parse("/importsettings"), Cmd::Backup(Backup::Import(None)));
        assert_eq!(
            parse("/importsettings ~/dl/s.json"),
            Cmd::Backup(Backup::Import(Some("~/dl/s.json".into())))
        );
        assert_eq!(parse("/exportsettings"), Cmd::Backup(Backup::Export));
    }

    #[test]
    fn cmd_lists_adds_and_removes() {
        use super::UserCmd::{Add, Del, List};
        assert_eq!(parse("/cmd"), Cmd::UserCmd(List));
        assert_eq!(parse("/commands list"), Cmd::UserCmd(List));
        assert_eq!(
            parse("/cmd add gg good game {1}"),
            Cmd::UserCmd(Add("gg good game {1}".into()))
        );
        assert_eq!(parse("/cmd rm /gg"), Cmd::UserCmd(Del("/gg".into())));
        for bad in ["/cmd add", "/cmd del", "/cmd list x", "/cmd nope"] {
            assert!(matches!(parse(bad), Cmd::Usage(_)), "{bad}");
        }
    }

    #[test]
    fn alert_lists_adds_pauses_resumes_and_removes_by_number() {
        let a = |c| Cmd::Alert(c);
        assert_eq!(parse("/alert"), a(AlertCmd::List));
        assert_eq!(parse("/alerts list"), a(AlertCmd::List));
        assert_eq!(
            parse("/alert add gg wp"),
            a(AlertCmd::Add {
                pattern: "gg wp".into(),
                case: false
            })
        );
        assert_eq!(
            parse("/alert add -c  Me_own "),
            a(AlertCmd::Add {
                pattern: "Me_own".into(),
                case: true
            })
        );
        assert_eq!(
            parse("/alert try gg wp | that was gg wp, well played"),
            a(AlertCmd::Try {
                pattern: "gg wp".into(),
                case: false,
                line: "that was gg wp, well played".into()
            })
        );
        assert_eq!(
            parse("/alert try -c /^gg/ | gg | wp"),
            a(AlertCmd::Try {
                pattern: "/^gg/".into(),
                case: true,
                line: "gg | wp".into()
            })
        );
        for bad in [
            "/alert try",
            "/alert try gg",
            "/alert try gg |",
            "/alert try | hello",
            "/alert try -c | hello",
            "/alert try gg|hello",
        ] {
            assert_eq!(
                parse(bad),
                Cmd::Usage(crate::i18n::tr("alert.try_usage")),
                "{bad}"
            );
        }
        assert_eq!(parse("/alert pause 2"), a(AlertCmd::Pause(2)));
        assert_eq!(parse("/alert RESUME 10"), a(AlertCmd::Resume(10)));
        assert_eq!(parse("/alert del 1"), a(AlertCmd::Del(1)));
        for bad in [
            "/alert add",
            "/alert add -c",
            "/alert pause",
            "/alert pause 0",
            "/alert pause x",
            "/alert del -1",
            "/alert list now",
            "/alert nope",
        ] {
            assert!(matches!(parse(bad), Cmd::Usage(_)), "{bad}");
        }
    }

    #[test]
    fn pin_explains_and_unpin_takes_the_pin_down() {
        assert_eq!(parse("/pin"), Cmd::Pin(false));
        assert_eq!(parse("/unpin"), Cmd::Pin(true));
    }

    #[test]
    fn follow_and_unfollow_take_one_name() {
        assert_eq!(parse("/follow bob"), Cmd::Follow("bob".into()));
        assert_eq!(parse("/follow  @Bob "), Cmd::Follow("Bob".into()));
        assert_eq!(parse("/unfollow bob"), Cmd::Unfollow("bob".into()));
        for bad in [
            "/follow",
            "/follow @",
            "/follow a b",
            "/unfollow",
            "/unfollow a b",
        ] {
            assert!(
                matches!(parse(bad), Cmd::Usage(_) | Cmd::UsageFor(_)),
                "{bad}"
            );
        }
    }

    // the extension's copied line: a command of ours, never a chat line, whatever it holds
    #[test]
    fn kickfollows_is_ours_and_never_a_chat_line() {
        assert_eq!(
            parse("/kickfollows Asmongold sukasblood bad/name asmongold"),
            Cmd::KickFollows(vec!["asmongold".into(), "sukasblood".into()])
        );
        assert_eq!(parse("/kickfollows"), Cmd::KickFollows(vec![]));
        assert_eq!(parse("/kickfollows ../x"), Cmd::KickFollows(vec![]));
        assert_eq!(parse("/KickFollows a"), Cmd::KickFollows(vec!["a".into()]));
        // only the double slash makes it chat, on purpose
        assert_eq!(parse("//kickfollows a"), Cmd::Send("/kickfollows a".into()));
        // a near word is no command: refused, never sent
        assert_eq!(parse("/kickfollow a"), Cmd::Unknown("/kickfollow".into()));
        let long = format!("/kickfollows {}", "ab ".repeat(900));
        assert!(matches!(parse(&long), Cmd::KickFollows(n) if n.len() == 1));
    }

    #[test]
    fn emote_block_commands_are_ours() {
        assert_eq!(parse("/blockemote Kappa"), Cmd::BlockEmote("Kappa".into()));
        assert_eq!(
            parse("/unblockemote  Kappa "),
            Cmd::UnblockEmote("Kappa".into())
        );
        assert_eq!(parse("/blockedemotes"), Cmd::BlockedEmotes);
        assert!(matches!(parse("/blockemote"), Cmd::Usage(_)));
        assert!(matches!(parse("/unblockemote"), Cmd::Usage(_)));
    }

    #[test]
    fn banreason_lists_adds_a_whole_phrase_and_takes_one_out_by_number() {
        let r = |l: &str| match parse(l) {
            Cmd::BanReason(r) => r,
            c => panic!("{l}: {c:?}"),
        };
        assert_eq!(r("/banreason"), ReasonCmd::List);
        assert_eq!(r("/banreasons list"), ReasonCmd::List);
        assert_eq!(
            r("/banreason add  spam bot "),
            ReasonCmd::Add("spam bot".into())
        );
        assert_eq!(r("/banreason del 2"), ReasonCmd::Del(2));
        for bad in [
            "/banreason add",
            "/banreason del 0",
            "/banreason del x",
            "/banreason zap",
        ] {
            assert!(matches!(parse(bad), Cmd::Usage(_)), "{bad}");
        }
    }

    #[test]
    fn the_rule_command_reads_like_the_desktops_for_words() {
        let r = |l: &str| match parse(l) {
            Cmd::Rule(r) => r,
            c => panic!("{l}: {c:?}"),
        };
        let add =
            |a: &str, c: Option<&str>, p: &str| RuleCmd::Add(a.into(), c.map(Into::into), p.into());
        assert_eq!(r("/rule"), RuleCmd::List);
        assert_eq!(r("/rule list"), RuleCmd::List);
        assert_eq!(
            r("/rule add hide big spoiler"),
            add("hide", None, "big spoiler")
        );
        assert_eq!(
            r("/rule ADD Hide keyword spoilers"),
            add("hide", None, "spoilers")
        );
        assert_eq!(
            r("/rule add highlight gg wp"),
            add("highlight", None, "gg wp")
        );
        assert_eq!(
            r("/rule add highlight red gg wp"),
            add("highlight", Some("red"), "gg wp")
        );
        assert_eq!(
            r("/rule add highlight red"),
            add("highlight", None, "red"),
            "a colour alone is the word"
        );
        assert_eq!(
            r("/rule add hide red flag"),
            add("hide", None, "red flag"),
            "a hide has no colour"
        );
        assert_eq!(r("/rule del 2"), RuleCmd::Del("2".into()));
        assert_eq!(r("/rule off 1"), RuleCmd::Enable("1".into(), false));
        assert_eq!(r("/rule on abc"), RuleCmd::Enable("abc".into(), true));
        assert_eq!(r("/rule up 3"), RuleCmd::Shift("3".into(), true));
        assert_eq!(r("/rule down 3"), RuleCmd::Shift("3".into(), false));
        assert_eq!(r("/rule notify 2 on"), RuleCmd::Notify("2".into(), true));
        assert_eq!(
            r("/rule NOTIFY abc off"),
            RuleCmd::Notify("abc".into(), false)
        );
        for bad in [
            "/rule add",
            "/rule add hide",
            "/rule add shout x",
            "/rule add hide regex x+",
            "/rule del",
            "/rule del 1 2",
            "/rule frob",
            "/rule notify",
            "/rule notify 1",
            "/rule notify 1 maybe",
            "/rule notify 1 on off",
            "/rule list x",
        ] {
            assert!(matches!(parse(bad), Cmd::Usage(_)), "{bad}");
        }
    }

    #[test]
    fn the_people_commands_read_like_the_desktops() {
        let p = |l: &str| match parse(l) {
            Cmd::People(p) => p,
            c => panic!("{l}: {c:?}"),
        };
        assert_eq!(p("/mute @Bob"), People::Mute("bob".into(), Len::Default));
        assert_eq!(
            p("/mute bob 2h"),
            People::Mute("bob".into(), Len::For(7200))
        );
        assert_eq!(
            p("/mute bob perm"),
            People::Mute("bob".into(), Len::Forever)
        );
        assert_eq!(p("/unmute bob"), People::Unmute("bob".into()));
        assert_eq!(
            p("/block Troll"),
            People::Block("troll".into(), "Troll".into())
        );
        assert_eq!(p("/unblock troll"), People::Unblock("troll".into()));
        assert_eq!(p("/hide troll"), People::Hide("troll".into(), true));
        assert_eq!(p("/unhide troll"), People::Hide("troll".into(), false));
        assert_eq!(p("/mutes"), People::Mutes);
        assert_eq!(p("/blocks"), People::Blocks);
        assert_eq!(p("/nopings @Bob"), People::NoPing("bob".into()));
        assert_eq!(p("/pings bob"), People::Ping("bob".into()));
        assert_eq!(p("/nopings"), People::NoPings);
        assert_eq!(p("/nopings Kick:Bob"), People::NoPing("kick:bob".into()));
        assert_eq!(p("/pings yt:bob"), People::Ping("youtube:bob".into()));
        for bad in [
            "/pings",
            "/nopings nope:bob",
            "/pings twitch:",
            "/nopings b!d",
        ] {
            assert!(
                matches!(parse(bad), Cmd::Usage(_) | Cmd::UsageFor(_)),
                "{bad}"
            );
        }
        for bad in [
            "/mute",
            "/mute bob sometime",
            "/mute bob 9999d",
            "/block",
            "/hide b!",
        ] {
            assert!(
                matches!(parse(bad), Cmd::Usage(_) | Cmd::UsageFor(_)),
                "{bad}"
            );
        }
        // the emote commands moved to their own words, and /block <emote> is a person now
        assert!(matches!(
            parse("/block Kappa"),
            Cmd::People(People::Block(..))
        ));
    }

    #[test]
    fn import_takes_a_channel_a_platform_and_providers() {
        let imp = |c: &str, p: Option<&str>, v: &[&str]| {
            Cmd::Emote(EmoteOp::Import {
                channel: c.into(),
                platform: p.map(Into::into),
                providers: v.iter().map(|s| s.to_string()).collect(),
            })
        };
        assert_eq!(parse("/emote import x_7"), imp("x_7", None, &[]));
        assert_eq!(parse("/emote import #X_7"), imp("x_7", None, &[]));
        assert_eq!(
            parse("/emote import x_7 7tv ffz"),
            imp("x_7", None, &["7tv", "ffz"])
        );
        assert_eq!(
            parse("/emote import t_demo_room_1 kick bttv"),
            imp("t_demo_room_1", Some("kick"), &["bttv"])
        );
        assert_eq!(
            parse("/emote import kick:t_demo_room_1"),
            imp("t_demo_room_1", Some("kick"), &[])
        );
        for bad in [
            "/emote import",
            "/emote import xq!c",
            "/emote import x_7 nope",
            "/emote import x_7 7tv 7tv",
            "/emote import x_7 kick twitch",
            "/emote import youtube:x_7",
        ] {
            assert!(matches!(parse(bad), Cmd::Usage(_)), "{bad}");
        }
    }

    #[test]
    fn emote_inventory_commands_are_ours() {
        assert_eq!(
            parse("/emote add Kappa"),
            Cmd::Emote(EmoteOp::Add("Kappa".into()))
        );
        assert_eq!(
            parse("/emote  add   Kappa "),
            Cmd::Emote(EmoteOp::Add("Kappa".into()))
        );
        assert_eq!(
            parse("/emote rm Kappa"),
            Cmd::Emote(EmoteOp::Rm("Kappa".into()))
        );
        assert_eq!(
            parse("/emote remove Kappa"),
            Cmd::Emote(EmoteOp::Rm("Kappa".into()))
        );
        assert_eq!(
            parse("/emote mv Kappa Kappa2"),
            Cmd::Emote(EmoteOp::Mv("Kappa".into(), "Kappa2".into()))
        );
        assert_eq!(parse("/emote undo"), Cmd::Emote(EmoteOp::Undo));
        assert_eq!(parse("/EMOTE Undo"), Cmd::Emote(EmoteOp::Undo));
        assert_eq!(parse("/emotes"), Cmd::Emotes);
        assert_eq!(parse("/emotes refresh"), Cmd::EmotesRefresh);
        assert_eq!(parse("/Emotes  REFRESH "), Cmd::EmotesRefresh);
        assert_eq!(parse("/emotes code"), Cmd::EmotesCode);
        assert_eq!(parse("/emotes BRING"), Cmd::EmotesBring);
        // a code keeps its case, and a paste a chat app wrapped is one code again
        assert_eq!(
            parse("/emotes LOAD hsl1.ab12CD34.s=7:x  :KEKW"),
            Cmd::EmotesLoad("hsl1.ab12CD34.s=7:x:KEKW".into())
        );
        assert!(matches!(parse("/emotes load"), Cmd::Usage(_)));
        assert!(matches!(parse("/emotes code now"), Cmd::Usage(_)));
        assert!(matches!(parse("/emotes now"), Cmd::Usage(_)));
        // each one is explained when typed short or with extras
        for bad in [
            "/emote",
            "/emote add",
            "/emote rm",
            "/emote mv",
            "/emote mv a",
            "/emote mv a b c",
            "/emote add a b",
            "/emote rm a b",
            "/emote undo now",
            "/emote fly",
        ] {
            assert!(
                matches!(parse(bad), Cmd::Usage(_) | Cmd::UsageFor(_)),
                "{bad}"
            );
        }
    }

    #[test]
    fn open_is_ours_and_keep_is_gone() {
        assert_eq!(parse("/open x_7"), Cmd::Open("x_7".into()));
        assert_eq!(parse("/open kick:abc"), Cmd::Open("kick:abc".into()));
        assert!(matches!(parse("/open"), Cmd::Usage(_)));
        assert!(matches!(parse("/keep"), Cmd::Unknown(_)));
    }

    #[test]
    fn join_without_an_argument_explains_itself() {
        assert!(matches!(parse("/join"), Cmd::Usage(_)));
        assert!(matches!(parse("/join   "), Cmd::Usage(_)));
    }

    #[test]
    fn part_and_quit_have_the_usual_aliases() {
        assert_eq!(parse("/part"), Cmd::Part(None));
        assert_eq!(parse("/leave"), Cmd::Part(None));
        assert_eq!(parse("/part x_7"), Cmd::Part(Some("x_7".into())));
        assert_eq!(parse("/quit"), Cmd::Quit);
        assert_eq!(parse("/tour"), Cmd::Tour);
        assert_eq!(parse("/q"), Cmd::Quit);
    }

    #[test]
    fn virtual_tabs_open_by_name() {
        use crate::TabKind;
        assert_eq!(parse("/mentions"), Cmd::Tab(TabKind::Mentions));
        assert_eq!(parse("/feed"), Cmd::Tab(TabKind::Feed));
        assert_eq!(parse("/feed hot"), Cmd::FeedView("hot".into()));
        assert_eq!(parse("/subscribe"), Cmd::Subscribe(None));
        assert_eq!(parse("/only KICK"), Cmd::Only(Some("kick".into())));
        assert_eq!(parse("/only"), Cmd::Only(None));
        assert_eq!(parse("/categories"), Cmd::Category(None));
        assert_eq!(parse("/people  ann b "), Cmd::FindPeople("ann b".into()));
        assert_eq!(parse("/people"), Cmd::FindPeople(String::new()));
        assert_eq!(parse("/gif  cat  jam "), Cmd::FindGif("cat  jam".into()));
        assert_eq!(parse("/gifs"), Cmd::FindGif(String::new()));
        assert_eq!(
            parse("/registry kick:x_7"),
            Cmd::Registry(Some("kick:x_7".into()))
        );
        assert_eq!(parse("/registry"), Cmd::Registry(None));
        assert_eq!(parse("/stats"), Cmd::Summary);
        assert_eq!(parse("/feedback"), Cmd::Feedback);
        assert_eq!(parse("/erase"), Cmd::Erase);
        assert_eq!(parse("/account"), Cmd::Account);
        assert_eq!(
            parse("/category Just Chatting "),
            Cmd::Category(Some("Just Chatting".into()))
        );
        assert_eq!(
            parse("/subscribe Kick"),
            Cmd::Subscribe(Some("kick".into()))
        );
        assert_eq!(parse("/Whispers"), Cmd::Tab(TabKind::Whispers));
        assert_eq!(parse("/modlog"), Cmd::Tab(TabKind::ModLog));
    }

    #[test]
    fn share_and_layout_are_ours() {
        assert_eq!(parse("/share"), Cmd::Share);
        assert_eq!(parse("/sharelayout"), Cmd::Share);
        assert_eq!(parse("/sl"), Cmd::Share);
        assert_eq!(
            parse("/layout https://heatsync.org/m/t:a"),
            Cmd::Layout("https://heatsync.org/m/t:a".into())
        );
        assert!(matches!(parse("/layout"), Cmd::Usage(_)));
    }

    #[test]
    fn a_line_to_a_person_is_w_dm_and_r_and_nothing_else() {
        for yes in [
            "/w bob hi",
            "/W bob hi",
            "/whisper bob hi",
            "/dm bob hi",
            "/r hi",
            "  /r hi",
            "/w",
            "/w bob ",
        ] {
            assert!(is_person_line(yes), "{yes}");
        }
        for no in [
            "hi",
            "",
            "/",
            "/me hi",
            "/shrug",
            "//w bob hi",
            "/r/commandline",
            "w bob",
            "/ w bob",
            "/follow bob",
        ] {
            assert!(!is_person_line(no), "{no}");
        }
    }

    #[test]
    fn whispers_dms_and_feed_posts_are_ours() {
        assert_eq!(
            parse("/w bob hi there"),
            Cmd::Whisper("bob".into(), "hi there".into())
        );
        assert_eq!(
            parse("/whisper bob  hi"),
            Cmd::Whisper("bob".into(), "hi".into())
        );
        assert_eq!(parse("/dm cat yo"), Cmd::Dm("cat".into(), "yo".into()));
        assert_eq!(parse("/op gm all"), Cmd::Op("gm all".into()));
        assert_eq!(parse("/re agreed"), Cmd::Re("agreed".into()));
        for bare in ["/w", "/w bob", "/dm", "/dm cat", "/op", "/re"] {
            assert!(matches!(parse(bare), Cmd::Usage(_)), "{bare}");
        }
        // `//w` still sends a literal /w
        assert_eq!(parse("//w bob hi"), Cmd::Send("/w bob hi".into()));
    }

    #[test]
    fn verbs_are_case_insensitive() {
        assert_eq!(parse("/JOIN hot"), Cmd::Join("hot".into()));
        assert_eq!(parse("/Quit"), Cmd::Quit);
    }

    /// `/me` and the mod commands reach the composer's own routing untouched.
    #[test]
    fn me_and_the_mod_commands_come_back_as_send() {
        for line in [
            "/ban someguy",
            "/timeout someguy 600 spam",
            "/me waves",
            "/unban someguy",
            "/delete someguy",
        ] {
            assert_eq!(parse(line), Cmd::Send(line.into()), "{line}");
        }
    }

    /// a word that is no command is never handed on as chat text.
    #[test]
    fn a_word_that_is_no_command_is_refused_not_sent() {
        for line in ["/unraid", "/clear", "/xyz", "/Xyz hi"] {
            let want = format!("/{}", line[1..].split(' ').next().unwrap().to_lowercase());
            assert_eq!(parse(line), Cmd::Unknown(want), "{line}");
        }
    }

    /// every row of the table parses as itself (by name and every alias), and none is `Unknown`
    /// or sent when it is ours: a command in the table with no arm, or an arm with no row, fails here.
    #[test]
    fn every_table_row_is_dispatched_and_nothing_else_is() {
        use crate::cmds::{Route, TABLE};
        for s in TABLE {
            for n in std::iter::once(&s.name).chain(s.aliases) {
                for line in [
                    format!("/{n}"),
                    format!("/{n} a b c"),
                    format!("/{}", n.to_uppercase()),
                ] {
                    match (s.route, parse(&line)) {
                        (_, Cmd::Unknown(u)) => {
                            panic!("{line} is in the table but dispatched as unknown {u}")
                        }
                        (Route::Ours, Cmd::Send(t)) => panic!("{line} is ours but was sent: {t}"),
                        (Route::Mod | Route::Panel | Route::Say, c) => {
                            assert!(matches!(c, Cmd::Send(_)), "{line}: {c:?}")
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    #[test]
    fn only_a_slash_and_a_letter_is_a_command_word() {
        for line in ["/", "/ text", "/:)", "/3", "/ツ", "/_x", "/?"] {
            assert_eq!(parse(line), Cmd::Send(line.into()), "{line}");
        }
        // `/r/foo` is the word `r/foo`: no command, refused like the site's orphan slash
        assert_eq!(parse("/r/foo"), Cmd::Unknown("/r/foo".into()));
    }

    #[test]
    fn lclear_and_lc_empty_the_tab_on_screen() {
        assert_eq!(parse("/lclear"), Cmd::Lclear);
        assert_eq!(parse("/LC"), Cmd::Lclear);
    }

    #[test]
    fn clearsent_is_its_own_command() {
        assert_eq!(parse("/clearsent"), Cmd::ClearSent);
        assert_eq!(
            parse("/set Zebra  on "),
            Cmd::Set("zebra".into(), "on".into())
        );
        assert_eq!(parse("/set zebra"), Cmd::Set("zebra".into(), String::new()));
        assert_eq!(
            parse("/set"),
            Cmd::Usage(crate::i18n::tr("slash.usage_set"))
        );
        assert_eq!(parse("/STATUS"), Cmd::Status);
        assert_eq!(parse("/watch"), Cmd::Watch);
        assert_eq!(parse("/pinned"), Cmd::Pinned);
        assert_eq!(parse("/trending"), Cmd::Trending);
        assert_eq!(parse("/TRENDING  "), Cmd::Trending);
    }

    #[test]
    fn help_takes_a_command_or_nothing() {
        assert_eq!(parse("/help"), Cmd::Help(None));
        assert_eq!(parse("/help  join "), Cmd::Help(Some("join".into())));
    }

    #[test]
    fn ordinary_messages_are_untouched() {
        assert_eq!(parse("hello chat"), Cmd::Send("hello chat".into()));
        assert_eq!(parse("PagMan"), Cmd::Send("PagMan".into()));
        // a bare slash isn't a command
        assert_eq!(parse("/"), Cmd::Send("/".into()));
    }

    #[test]
    fn double_slash_sends_a_literal_slash() {
        assert_eq!(parse("//join hot"), Cmd::Send("/join hot".into()));
        assert_eq!(parse("//ban"), Cmd::Send("/ban".into()));
    }
}
