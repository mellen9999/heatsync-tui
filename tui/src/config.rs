//! the settings kept between runs: `~/.config/heatsync/config` (KEY=value lines — the open tabs, the tab
//! bar, the switches, blocked emotes), its sibling history file, and the one folder they live in. hand-parsed,
//! no toml dep. a save edits the file in place (a person's comments, order and unknown keys stay); a file that cannot be read as text is left exactly as it is, never read as empty and never
//! saved over.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use heatsync_core::Platform;

/// where the channel tab bar lives. left/right are vertical (tabs stacked).
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TabPos {
    Top,
    Bottom,
    Left,
    Right,
}

impl TabPos {
    pub fn is_vertical(self) -> bool {
        matches!(self, TabPos::Left | TabPos::Right)
    }

    /// cycle order for the toggle key: top → right → bottom → left → top.
    pub fn next(self) -> TabPos {
        match self {
            TabPos::Top => TabPos::Right,
            TabPos::Right => TabPos::Bottom,
            TabPos::Bottom => TabPos::Left,
            TabPos::Left => TabPos::Top,
        }
    }

    pub(crate) fn as_str(self) -> &'static str {
        match self {
            TabPos::Top => "top",
            TabPos::Bottom => "bottom",
            TabPos::Left => "left",
            TabPos::Right => "right",
        }
    }

    pub(crate) fn parse(s: &str) -> Option<TabPos> {
        match s.trim() {
            "top" => Some(TabPos::Top),
            "bottom" => Some(TabPos::Bottom),
            "left" => Some(TabPos::Left),
            "right" => Some(TabPos::Right),
            _ => None,
        }
    }
}

#[derive(Clone)]
pub struct Config {
    pub tab_pos: TabPos,
    /// dim `HH:MM` before each chat line (`timestamps=on`).
    pub timestamps: bool,
    /// the stamp reads `2:05pm` (`timestamp_format=12h`; `24h` is the default, so only 12h is written).
    pub twelve: bool,
    /// the stamp counts seconds too, `14:05:09` (`timestamp_seconds=on`; off by default, so only the on is written).
    pub stamp_seconds: bool,
    /// a chat line of only emotes draws them twice as big (`big_emote_lines=on`
    /// turns it on; off by default since 0.5.1, so only the on is written).
    pub big_lines: bool,
    /// a badge draws as its picture where the terminal can (`badges=pictures`, the default);
    /// `badges=letters` keeps the one-letter badges (only letters is written).
    pub badge_pics: bool,
    /// every emote stays a word on the line, whatever the terminal can draw (`emotes=names`; pictures is
    /// the default, so only names is written).
    pub emotes_names: bool,
    /// animated emotes play (`animate_emotes=off` holds each on its first frame; on by default, so only
    /// the off is written).
    pub animate_emotes: bool,
    /// a click on a link or a name acts on it where the terminal reports clicks (`mouse=on` opts in; off by
    /// default, because asking for clicks stops a plain drag selecting text, so only the on is written).
    pub mouse: bool,
    /// a downloaded copy asks heatsync.org once a day for the newest version (`update_check=off` stops
    /// it; on is the default, so only the off is written). copies a package manager installed never ask.
    pub update_check: bool,
    /// a line sent with a twitch or kick login made here carries an emote ticket: its picks (or, once a day,
    /// a hello) are filed with heatsync.org first, so other heatsync apps draw them and the name wears the
    /// mark (`share_emotes=off` stops it: nothing is asked, the line leaves exactly as typed; on is the
    /// default, so only the off is written).
    pub share_emotes: bool,
    /// tab asks heatsync's emote search for a word that is not an emote here, so every emote can be
    /// picked from any room: the one word tab was pressed on goes to heatsync.org, with no login and
    /// no name (`emote_search=off` stops it: tab offers the room's emotes, yours and the
    /// globals; on is the default, so only the off is written).
    pub emote_search: bool,
    /// the word you pause on while typing (a quarter second, the caret on it) is asked of heatsync's emote
    /// search at once, so tab is instant: the same word, to the same place, with no login and no name, and
    /// never a word you keep typing (`search_while_typing=off` asks only on tab; on is the default, so only
    /// the off is written).
    pub search_while_typing: bool,
    /// a ban from a key on a line or a card asks once first (`confirm_ban=off` bans at once; on is the
    /// default, so only the off is written).
    pub confirm_ban: bool,
    /// a card names the chatter's pronouns (`pronouns=off`; the account's `hs_show_pronouns`; on by default,
    /// so only the off is written).
    pub pronouns: bool,
    /// name paints move (`animate_paints=off` holds each at its rest; the account's `animatePaints`; on by
    /// default, so only the off is written). the emotes held still hold them too, as in the desktop app.
    pub animate_paints: bool,
    /// a 7tv name paint colours a name (`seventv_paints=off`; the account's `sevenTvPaints`; on by default, so
    /// only the off is written).
    pub seventv_paints: bool,
    /// the sub badge a chatter picked on heatsync draws before their name (`sub_flair=off`; the account's
    /// `subFlair`; on by default, so only the off is written).
    pub sub_flair: bool,
    /// chatterino's and frankerfacez's badges draw on a chatter (`third_party_badges=off`; the account's `thirdPartyBadges`; on by
    /// default, so only the off is written).
    pub third_party_badges: bool,
    /// the emote list holds only what works in this room (`picker_here=on`, its `h` key; the account's
    /// `pickerRoomOnly`; off by default, so only the on is written).
    pub picker_here: bool,
    /// the quick reasons a ban offers (`ban_reasons=spam|harassment`, at most nine; `/banreason`): with any
    /// set, a ban always asks first and a digit picks one.
    pub ban_reasons: Vec<String>,
    /// lines of people muted by many in a channel are hidden there (`community_mutes=on`, the site's
    /// `useCommunityMutes`; off by default), "many" being `community_mute_threshold` people (25).
    pub community_mutes: bool,
    pub community_mute_threshold: u32,
    /// the live list (`o`, `heatsync-tui top`) puts the hottest first (`live_sort=heat`, the site's
    /// `liveGridSort`) instead of the most watched (`viewers`, the default, so only heat is written).
    pub live_heat: bool,
    /// every live line of every open channel is saved on this machine, `logs/<platform>/<channel>/<day>.log`
    /// in the settings folder (`chat_logs=on`; off by default, so only the on is written).
    pub chat_logs: bool,
    /// every other message sits on a gray stripe (`zebra=on` turns it on; off by
    /// default, like twitch, 7tv and ffz, so only the on is written).
    pub zebra: bool,
    /// a dark name colour is lifted until it reads on the app's dark background (`readable=off` turns it off;
    /// on by default, like the desktop app, so only the off is written).
    pub readable: bool,
    /// on the linux console the app sets the console's sixteen colours to heatsync's own, and gives them back
    /// when it ends (`console_palette=off` keeps the console's; on by default, so only the off is written).
    pub console_palette: bool,
    /// whether the app draws in colour (`color=never|always`; `auto` follows `NO_COLOR`, so only the others are written).
    pub color: crate::colour::When,
    /// the number after a tab name (`tab_counter=unread|heat`; off by default, so only the others are written).
    pub tab_counter: crate::tablabel::Counter,
    /// what leads the `:` list (`colon_list=emotes|emoji_only`; emoji first is the default, so only the others are written).
    pub colon_order: heatsync_core::complete::ColonOrder,
    /// a line's emoji on the linux console stay one row tall (`emoji_size=1x`; the emotes' height, `2x`, is the default, so only `1x` is written).
    pub emoji_small: bool,
    /// hide known chat bots / `!commands` / repeated lines (`hide_bots=on`, ...; off by default, like
    /// the desktop app, so only the on is written).
    pub hide_bots: bool,
    /// anonymous feed posts hidden (`hide_anon_posts=on`, the site's `hideAnonymousPosts`; off by default).
    pub hide_anon_posts: bool,
    pub hide_cmds: bool,
    pub hide_dupes: bool,
    /// 7tv personal emotes on their owners' lines (`personal_emotes=off` turns
    /// them off; on by default, so only the off is written).
    pub personal_emotes: bool,
    /// tab opens the emote list (`tab_opens_list=on`; off by default, so only the on is written).
    pub tab_list: bool,
    /// the tabs saved on the heatsync account open here when they arrive (`account_tabs=on`; off by default, so only the on is written).
    pub account_tabs: bool,
    /// the dim `first message` tag on a chatter's first line (`first_glow=off`; on by default).
    pub first_glow: bool,
    /// the platform bar of a merged tab's lines (`platform_tags=off`; on by default).
    pub platform_tags: bool,
    /// a link's title (and a youtube link's still) under its line, asked of heatsync.org's resolver
    /// (`link_previews=off`; on by default like the desktop app and the extension, so only the off is written).
    pub link_previews: bool,
    /// the heat badge before a twitch name (`heat_bars=off`; on by default).
    pub heat_bars: bool,
    /// pictures that came through heatsync draw: senders' own and picked emotes, a room owner's uploads
    /// (`heatsync_emotes=off`, the site's `renderInventoryEmotes`; on by default, so only the off is written).
    pub heatsync_emotes: bool,
    /// your own heatsync emotes are offered as you type and at tab (`suggest_heatsync_emotes=off`, the site's
    /// `suggestInventoryEmotes`; on by default, so only the off is written).
    pub suggest_heatsync_emotes: bool,
    /// a typed word matches an emote that differs only in case (`case_insensitive_emotes=on`, the site's
    /// `caseInsensitiveEmotes`; off by default, so only the on is written).
    pub case_insensitive_emotes: bool,
    /// the content categories whose flagged emotes draw (`show_nsfw`, `show_violence`, `show_drugs`,
    /// `show_hate` = on; all off by default, so only an on is written): a mask of `heatsync_core::cw`'s bits.
    pub show_content: u8,
    /// a run of timeouts and bans folds into one row (`collapse_timeouts=off` keeps every one; on by
    /// default, like the desktop app, so only the off is written).
    pub collapse_timeouts: bool,
    /// a removed line goes grey and stays readable (`dim_timeouts=off` strikes it through as well; on by
    /// default, like the site and the desktop app, so only the off is written).
    pub dim_timeouts: bool,
    /// halloween and christmas emotes lead the list in october and december (`holiday_emotes_first=on`; off by default, so only the on is written).
    pub holiday_first: bool,
    /// when a ping rings the terminal bell (`mention_bell=away|always`; off by default, like twitch, 7tv and ffz, so only the others are written).
    pub mention_bell: crate::alert::Bell,
    /// a ping flashes the window title while the window is away (`mention_title=off`; on by default).
    pub mention_title: bool,
    /// a stream event (raid, went live, a sub…) lights its tab when the tab is not on screen
    /// (`tab_event_light=off`, the site's `streamEventTabHighlight`; on by default).
    pub tab_event_light: bool,
    /// the inline rows in the chat tabs (`inline_op`, `inline_mop`, `inline_re`: the account's `inlineNotifs`
    /// map; on by default, so only what differs is written). a dm or whisper is always a row: an old
    /// `inline_dm=` or `inline_dms=` line is not read and stays in the file as an unknown key.
    pub inline: crate::inline::Inline,
    /// a ping asks the terminal for a desktop notification (`mention_notify=on`; off by default).
    pub mention_notify: bool,
    /// a channel going live rings, flashes and notifies like a ping (`live_alert=off`; on by default).
    pub live_alert: bool,
    /// which stream events draw a row (`event_<word>`, the words of `heatsync_core::events::TABLE`; the
    /// shared `hermesEvents` defaults, so only a word that differs is written).
    pub events: heatsync_core::events::Switches,
    /// streamer mode (`streamer=on`; off by default, this machine only).
    pub streamer: bool,
    /// chatters whose name paint is hidden on this machine (`hidden_paints=id,id`: the ids paints are asked
    /// by; saved state, set from the message cursor).
    pub hidden_paints: Vec<String>,
    /// tabs whose pings are muted (`quiet_tabs=twitch:a,kick:b`; a merged tab is every source joined with `+`).
    pub quiet_tabs: Vec<String>,
    /// chats taken out of a tab on purpose (`legs_off=kick:amy>twitch,...`: a channel the tab still holds, `>`, the
    /// platform taken out), so no heal puts one back after a restart; `linkedlegs` keeps them.
    pub legs_off: Vec<String>,
    /// open tabs, in order — restored on next launch (unless CLI args
    /// override). each tab is one or more `+`-merged (platform, channel) subs.
    pub channels: Vec<Vec<(Platform, String)>>,
    /// open virtual tabs (mentions / feed / whispers), in pin order.
    pub special: Vec<heatsync_core::TabKind>,
    /// the feed tab was opened for this install once (`feed_seeded=on`): from then on only the person's
    /// own `x` on it, or `/feed`, changes whether it is open.
    pub feed_seeded: bool,
    /// the mentions tab was opened for this install once (`mentions_seeded=on`), the same way.
    pub mentions_seeded: bool,
    /// the whispers tab was opened for this install once (`whispers_seeded=on`), the same way.
    pub whispers_seeded: bool,
    /// blocked emotes: (key, name the block was filed under).
    pub blocks: Vec<(String, String)>,
    /// ui language: `auto` (os locale) or one of the shipped codes.
    pub lang: String,
    /// the keys of `acctset::MAP` this file names: its own word, which the account's settings never move.
    pub pinned: Vec<String>,
}

/// the config keys of the content switches, and the category each one shows.
pub(crate) const CONTENT: [(&str, u8); 4] = [
    ("show_nsfw", heatsync_core::cw::SEXUAL),
    ("show_violence", heatsync_core::cw::VIOLENCE),
    ("show_drugs", heatsync_core::cw::DRUGS),
    ("show_hate", heatsync_core::cw::HATE),
];

/// a `show_*` line: a word that is not on or off changes nothing.
fn set_content(cfg: &mut Config, key: &str, v: &str) {
    if let (Some(on), Some(bit)) = (flag(v), content_bit(key)) {
        cfg.show_content = if on {
            cfg.show_content | bit
        } else {
            cfg.show_content & !bit
        };
    }
}

pub(crate) fn content_bit(key: &str) -> Option<u8> {
    CONTENT.iter().find(|c| c.0 == key).map(|c| c.1)
}

impl Config {
    /// the feed is a tab on every install, like the site's navbar: opened once, on the first run that
    /// has no `feed_seeded` mark (a fresh install, or a config from before the feed was a default).
    /// the mark is saved with the tabs, so an `x` on it stays an `x`.
    pub fn seed_feed(&mut self) {
        if self.feed_seeded {
            return;
        }
        self.feed_seeded = true;
        if !self.special.contains(&heatsync_core::TabKind::Feed) {
            self.special.push(heatsync_core::TabKind::Feed);
            self.special.sort();
        }
    }

    /// the mentions tab is open from the first run, as it is in the extension and the desktop app (it
    /// worked here all along, behind `/mentions`): opened once on the first run that has no
    /// `mentions_seeded` mark, then only the person's own `x` or `/mentions` changes it.
    pub fn seed_mentions(&mut self) {
        if self.mentions_seeded {
            return;
        }
        self.mentions_seeded = true;
        if !self.special.contains(&heatsync_core::TabKind::Mentions) {
            self.special.push(heatsync_core::TabKind::Mentions);
            self.special.sort();
        }
    }

    /// the whispers tab is open from the first run, as it is in the desktop app and the extension (it worked
    /// here all along, behind `/whispers`): opened once on the first run that has no `whispers_seeded` mark,
    /// then only the person's own `x` or `/whispers` changes it. it sits between the feed and mentions.
    pub fn seed_whispers(&mut self) {
        if self.whispers_seeded {
            return;
        }
        self.whispers_seeded = true;
        if !self.special.contains(&heatsync_core::TabKind::Whispers) {
            self.special.push(heatsync_core::TabKind::Whispers);
            self.special.sort();
        }
    }

    /// the value of a key of `acctset::MAP`, as the pick the account would hold.
    pub(crate) fn val(&self, key: &str) -> Option<crate::acctset::Pick> {
        use crate::tablabel::Counter;
        use heatsync_core::complete::ColonOrder;
        let on = |b: bool| Some(crate::acctset::Pick::from(b));
        match key {
            "timestamps" => on(self.timestamps),
            "timestamp_format" => on(self.twelve),
            "badges" => on(!self.badge_pics),
            "tab_counter" => Some(match self.tab_counter {
                Counter::Off => 0,
                Counter::Unread => 1,
                Counter::Heat => 2,
            }),
            "big_emote_lines" => on(self.big_lines),
            "zebra" => on(self.zebra),
            "hide_bots" => on(self.hide_bots),
            "hide_anon_posts" => on(self.hide_anon_posts),
            "hide_cmds" => on(self.hide_cmds),
            "hide_dupes" => on(self.hide_dupes),
            "personal_emotes" => on(self.personal_emotes),
            "heatsync_emotes" => on(self.heatsync_emotes),
            "suggest_heatsync_emotes" => on(self.suggest_heatsync_emotes),
            "tab_opens_list" => on(self.tab_list),
            "holiday_emotes_first" => on(self.holiday_first),
            "first_glow" => on(self.first_glow),
            "platform_tags" => on(self.platform_tags),
            "heat_bars" => on(self.heat_bars),
            "mention_title" => on(self.mention_title),
            "tab_event_light" => on(self.tab_event_light),
            "confirm_ban" => on(self.confirm_ban),
            "link_previews" => on(self.link_previews),
            "animate_emotes" => on(self.animate_emotes),
            "animate_paints" => on(self.animate_paints),
            "pronouns" => on(self.pronouns),
            "seventv_paints" => on(self.seventv_paints),
            "sub_flair" => on(self.sub_flair),
            "third_party_badges" => on(self.third_party_badges),
            "picker_here" => on(self.picker_here),
            k if crate::inline::Inline::default().get(k).is_some() => on(self.inline.get(k)?),
            "colon_list" => Some(match self.colon_order {
                ColonOrder::Emotes => 0,
                ColonOrder::Emoji => 1,
                ColonOrder::EmojiOnly => 2,
            }),
            "tab_pos" => Some(match self.tab_pos {
                TabPos::Top => 0,
                TabPos::Right => 1,
                TabPos::Bottom => 2,
                TabPos::Left => 3,
            }),
            k => heatsync_core::events::Switch::of_key(k).and_then(|sw| on(self.events.get(sw))),
        }
    }

    pub(crate) fn set_val(&mut self, key: &str, pick: crate::acctset::Pick) {
        use crate::tablabel::Counter;
        use heatsync_core::complete::ColonOrder;
        let on = pick > 0;
        match key {
            "badges" => self.badge_pics = !on,
            "tab_counter" => {
                self.tab_counter = match pick {
                    1 => Counter::Unread,
                    2 => Counter::Heat,
                    _ => Counter::Off,
                }
            }
            "timestamps" => self.timestamps = on,
            "timestamp_format" => self.twelve = on,
            "big_emote_lines" => self.big_lines = on,
            "zebra" => self.zebra = on,
            "hide_bots" => self.hide_bots = on,
            "hide_anon_posts" => self.hide_anon_posts = on,
            "hide_cmds" => self.hide_cmds = on,
            "hide_dupes" => self.hide_dupes = on,
            "personal_emotes" => self.personal_emotes = on,
            "heatsync_emotes" => self.heatsync_emotes = on,
            "suggest_heatsync_emotes" => self.suggest_heatsync_emotes = on,
            "tab_opens_list" => self.tab_list = on,
            "holiday_emotes_first" => self.holiday_first = on,
            "first_glow" => self.first_glow = on,
            "platform_tags" => self.platform_tags = on,
            "heat_bars" => self.heat_bars = on,
            "mention_title" => self.mention_title = on,
            "tab_event_light" => self.tab_event_light = on,
            "confirm_ban" => self.confirm_ban = on,
            "link_previews" => self.link_previews = on,
            "animate_emotes" => self.animate_emotes = on,
            "animate_paints" => self.animate_paints = on,
            "pronouns" => self.pronouns = on,
            "seventv_paints" => self.seventv_paints = on,
            "sub_flair" => self.sub_flair = on,
            "third_party_badges" => self.third_party_badges = on,
            "picker_here" => self.picker_here = on,
            k if self.inline.set(k, on) => {}
            "colon_list" => {
                self.colon_order = match pick {
                    1 => ColonOrder::Emoji,
                    2 => ColonOrder::EmojiOnly,
                    _ => ColonOrder::Emotes,
                }
            }
            "tab_pos" => {
                self.tab_pos = match pick {
                    1 => TabPos::Right,
                    2 => TabPos::Bottom,
                    3 => TabPos::Left,
                    _ => TabPos::Top,
                }
            }
            k => {
                if let Some(sw) = heatsync_core::events::Switch::of_key(k) {
                    self.events.set(sw, on)
                }
            }
        }
    }

    /// this machine's call on `key`: written out in full from now on.
    pub(crate) fn pin(&mut self, key: &str) {
        if !self.pinned.iter().any(|p| p == key) {
            self.pinned.push(key.into());
        }
    }

    /// the chat filters this config turns on.
    pub fn filters(&self) -> heatsync_core::filter::Filters {
        heatsync_core::filter::Filters {
            anon: self.hide_anon_posts,
            bots: self.hide_bots,
            cmds: self.hide_cmds,
            dupes: self.hide_dupes,
        }
    }
}

/// most chatters whose paint is hidden.
pub(crate) const HIDDEN_PAINTS_MAX: usize = 200;

/// the ids named in `hidden_paints`: what paints are asked by (a twitch id, `kick_<n>`, `yt_UC…`), nothing
/// a path or a line could carry; each once, no more than [`HIDDEN_PAINTS_MAX`].
fn parse_paint_ids(v: &str) -> Vec<String> {
    paint_ids(v.split(','))
}

/// the paint ids of a list (the config's, or the account's `hiddenPaintUsers`): each safe, once, at most
/// [`HIDDEN_PAINTS_MAX`].
pub(crate) fn paint_ids<'a>(ids: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for id in ids.map(str::trim) {
        let ok = (1..=40).contains(&id.len())
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
        if ok && !out.iter().any(|o| o == id) && out.len() < HIDDEN_PAINTS_MAX {
            out.push(id.to_string());
        }
    }
    out
}

/// how many people must have muted a name in a channel for community mutes to hide it there: the words
/// the settings row cycles, and the site's default.
pub(crate) const CROWD_WORDS: [&str; 5] = ["10", "25", "50", "100", "250"];
pub(crate) const DEFAULT_CROWD: u32 = 25;

/// the live list's orders, as the settings row cycles them: the most watched first, or the hottest.
pub(crate) const LIVE_SORTS: [&str; 2] = ["viewers", "heat"];

/// the most ban reasons kept (a digit picks one), and the longest one.
pub(crate) const MAX_REASONS: usize = 9;
pub(crate) const MAX_REASON: usize = 100;

/// a ban reason as kept: one line of plain words, no `|` (it parts them in the file).
pub(crate) fn reason_ok(r: &str) -> bool {
    let r = r.trim();
    !r.is_empty()
        && r.chars().count() <= MAX_REASON
        && !r.chars().any(|c| c.is_control() || c == '|')
}

/// the reasons named in `ban_reasons`: each once, in order, at most nine.
fn parse_reasons(v: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for r in v.split('|').map(str::trim).filter(|r| reason_ok(r)) {
        if !out.iter().any(|o| o == r) && out.len() < MAX_REASONS {
            out.push(r.to_string());
        }
    }
    out
}

/// the tabs named in `quiet_tabs`: each tab is its `platform:channel` sources joined by `+`, nothing a
/// path or a line could carry.
fn parse_quiet(v: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for k in v.split(',').map(|k| k.trim().to_lowercase()) {
        let ok = !k.is_empty()
            && k.len() <= 400
            && k.split('+').all(|s| {
                s.split_once(':').is_some_and(|(p, n)| {
                    matches!(p, "twitch" | "kick" | "youtube")
                        && !n.is_empty()
                        && !n.chars().any(|c| c.is_control() || c.is_whitespace())
                })
            });
        if ok && !out.contains(&k) && out.len() < 200 {
            out.push(k);
        }
    }
    out
}

/// the chats named in `legs_off`: `platform:channel>platform`, nothing a path or a line could carry.
fn parse_legs_off(v: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for k in v.split(',').map(|k| k.trim().to_lowercase()) {
        let ok = k.len() <= 200
            && k.split_once('>').is_some_and(|(leg, taken)| {
                matches!(taken, "twitch" | "kick" | "youtube")
                    && leg.split_once(':').is_some_and(|(p, n)| {
                        matches!(p, "twitch" | "kick" | "youtube")
                            && !n.is_empty()
                            && !n
                                .chars()
                                .any(|c| c.is_control() || c.is_whitespace() || c == '>')
                    })
            });
        if ok && !out.contains(&k) && out.len() < 200 {
            out.push(k);
        }
    }
    out
}

/// serialize a channel as `twitch:name` / `kick:name` / `yt:videoid`.
fn chan_str(p: Platform, name: &str) -> String {
    let pfx = match p {
        Platform::Twitch => "twitch",
        Platform::Kick => "kick",
        Platform::Youtube => "yt",
    };
    format!("{pfx}:{name}")
}

/// comma-separated tabs; within a tab, '+' or whitespace both separate subs —
/// heals configs saved from a space-typed join prompt. a hand-edited file is not trusted: a name that is
/// not a channel's shape (empty, spaces, a comma) is dropped, a tab holds what `tablegs` allows (six
/// channels, two of them youtube), and no more tabs are taken than a device holds open.
fn parse_channels(v: &str) -> Vec<Vec<(Platform, String)>> {
    parse_channels_counted(v).0
}

/// [`parse_channels`], and whether it left out channels that were fine but did not fit (a seventh channel
/// in a tab, a fifty-first tab): those are lost on the next save, so the person is told.
fn parse_channels_counted(v: &str) -> (Vec<Vec<(Platform, String)>>, bool) {
    use heatsync_core::tablegs::{room_for, value_ok};
    let mut cut = false;
    let tabs: Vec<Vec<(Platform, String)>> = v
        .split(',')
        .map(|tab| {
            let mut held: Vec<Platform> = Vec::new();
            let mut legs = Vec::new();
            for (p, n) in tab
                .split(|c: char| c == '+' || c.is_whitespace())
                .filter_map(parse_chan)
            {
                if !value_ok(p, &n) {
                    continue;
                }
                if room_for(&held, p) {
                    held.push(p);
                    legs.push((p, n));
                } else {
                    cut = true;
                }
            }
            legs
        })
        .filter(|t: &Vec<_>| !t.is_empty())
        .collect();
    let max = heatsync_core::tablegs::MAX_OPEN_TABS;
    cut |= tabs.len() > max;
    (tabs.into_iter().take(max).collect(), cut)
}

/// the settings text has a `channels=` line with more in it than fits.
fn channels_cut(text: &str) -> bool {
    text.lines()
        .filter_map(|l| l.split_once('='))
        .any(|(k, v)| k.trim() == "channels" && parse_channels_counted(v).1)
}

/// comma-separated virtual tab names, pin order, no repeats; unknown names drop.
fn parse_special(v: &str) -> Vec<heatsync_core::TabKind> {
    let mut out: Vec<heatsync_core::TabKind> = Vec::new();
    for k in v.split(',').filter_map(heatsync_core::TabKind::parse) {
        if !out.contains(&k) {
            out.push(k);
        }
    }
    out.sort();
    out
}

/// `block=<key> <name>` — the name is optional (a block learned from the account).
fn parse_block(v: &str) -> Option<(String, String)> {
    let v = v.trim();
    let (k, n) = v.split_once(char::is_whitespace).unwrap_or((v, ""));
    (!k.is_empty()).then(|| (k.to_string(), n.trim().to_string()))
}

/// one `block=` line each. a key with a space or a control character in it could not be read back (or
/// would start a line of its own), so it is not written; a name's line breaks are just spaces.
fn block_lines(blocks: &[(String, String)]) -> String {
    blocks
        .iter()
        .filter(|(k, _)| !k.is_empty() && !k.chars().any(|c| c.is_whitespace() || c.is_control()))
        .map(|(k, n)| {
            let n: String = n
                .chars()
                .map(|c| if c.is_control() { ' ' } else { c })
                .collect();
            format!("block={k} {}\n", n.trim())
        })
        .collect()
}

/// rewrite only the `block=` lines of the config, leaving the rest as it is.
/// for changes that land off the main thread (the account pull).
pub fn save_blocks(blocks: &[(String, String)]) {
    if let Some(p) = path() {
        save_blocks_at(&p, blocks);
    }
}

fn save_blocks_at(p: &Path, blocks: &[(String, String)]) {
    let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    let text = match read_text(p) {
        Read::Text(t) => t,
        Read::Missing => String::new(),
        Read::Kept => return keep_note("config"),
    };
    let mut out: String = text
        .lines()
        .filter(|l| !l.starts_with("block="))
        .map(|l| format!("{l}\n"))
        .collect();
    out.push_str(&block_lines(blocks));
    write_file(p, "config", &out);
}

/// one writer at a time: the pull thread's `save_blocks` and the screen's `save` both rewrite the one file.
static WRITING: Mutex<()> = Mutex::new(());

/// the biggest settings or history file read: a real one is a few KB; anything past this is not ours.
const MAX_READ: u64 = 1 << 20;

/// a settings file as found on disk.
pub(crate) enum Read {
    Missing,
    Text(String),
    /// there, but not text this program can read (not utf-8, too big, a folder, no access): it is left
    /// exactly as it is, never read as empty and never written over.
    Kept,
}

pub(crate) fn read_text(p: &Path) -> Read {
    match fs::metadata(p) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Read::Missing,
        Ok(m) if m.is_file() && m.len() <= MAX_READ => match fs::read(p) {
            Ok(b) => String::from_utf8(b).map_or(Read::Kept, Read::Text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Read::Missing,
            Err(_) => Read::Kept,
        },
        _ => Read::Kept,
    }
}

/// the settings folder and any folder above it that is missing; a folder made here is the owner's alone.
pub(crate) fn make_dir(d: &Path) -> std::io::Result<()> {
    let mut b = fs::DirBuilder::new();
    b.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        b.mode(0o700);
    }
    b.create(d)
}

/// what the screen should tell the person the next time it looks (a file left alone, a save that failed).
static NOTE: Mutex<Option<String>> = Mutex::new(None);

fn note(text: String) {
    *NOTE.lock().unwrap_or_else(|e| e.into_inner()) = Some(text);
}

/// said once, when a file was found unreadable at startup and again when something tries to save over it.
pub(crate) fn keep_note(file: &str) {
    note(heatsync_core::i18n::trf("config.kept", &[("file", file)]));
}

/// the one line waiting for the status bar, if any.
pub fn take_note() -> Option<String> {
    NOTE.lock().unwrap_or_else(|e| e.into_inner()).take()
}

/// write `text` to `p` through a temp file in the same folder, then rename it in: a crash or a full disk
/// never leaves half a file. a failure is told to the person, not swallowed.
fn write_file(p: &Path, file: &str, text: &str) {
    if let Err(e) = crate::usagestore::write_atomic_keeping_mode(p, text) {
        save_failed(file, &e);
    }
}

pub(crate) fn save_failed(file: &str, e: &std::io::Error) {
    note(heatsync_core::i18n::trf(
        "config.save_failed",
        &[("file", file), ("why", &e.to_string())],
    ));
}

/// `event_<word>=on|off`: one stream-event switch; a word that is not on or off leaves it as it was.
fn set_event(cfg: &mut Config, sw: heatsync_core::events::Switch, v: &str) {
    if let Some(on) = flag(v) {
        cfg.events.set(sw, on);
    }
}

/// `on` / `off` (or `true` / `false`, `1` / `0`); anything else is no answer.
pub(crate) fn flag(v: &str) -> Option<bool> {
    match v.trim() {
        "on" | "true" | "1" => Some(true),
        "off" | "false" | "0" => Some(false),
        _ => None,
    }
}

/// parse one `twitch:name` / `kick:name` / `yt:id` / `name` token (bare = twitch).
fn parse_chan(s: &str) -> Option<(Platform, String)> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    if let Some(r) = s.strip_prefix("kick:") {
        Some((Platform::Kick, r.trim().to_string()))
    } else if let Some(r) = s.strip_prefix("yt:").or_else(|| s.strip_prefix("youtube:")) {
        let r = r.trim();
        Some((
            Platform::Youtube,
            heatsync_core::ytname::name(r).unwrap_or_else(|| r.to_string()),
        ))
    } else if let Some(r) = s.strip_prefix("twitch:") {
        Some((Platform::Twitch, r.trim().to_string()))
    } else {
        Some((Platform::Twitch, s.to_string()))
    }
}

/// the platform logins this machine sends with, when the person has no heatsync login: the ones
/// `heatsync-tui login twitch|kick` leaves in ~/.config/heatsync/token (`tokens.rs`), or tokens they pasted
/// there or set in TWITCH_USER / TWITCH_OAUTH / KICK_TOKEN (the environment wins).
pub struct Auth {
    pub twitch_user: Option<String>,
    pub twitch_oauth: Option<String>,
    /// how the twitch token is renewed, and when it ends (ISO). only set when the token came from the
    /// file: a token set in the environment is the person's own and is never renewed or dropped.
    pub twitch_refresh: Option<String>,
    pub twitch_expires: Option<String>,
    /// the server that issued the login (and so the only one its refresh token may go to).
    pub twitch_base: Option<String>,
    pub kick_user: Option<String>,
    pub kick_token: Option<String>,
    pub kick_refresh: Option<String>,
    pub kick_expires: Option<String>,
    pub kick_base: Option<String>,
    /// admin session JWT for `heatsync status` (the site operator's own account only).
    pub admin_token: Option<String>,
}

/// the one folder everything this program keeps lives in (settings, the heatsync session, platform logins,
/// usage, filters): `$XDG_CONFIG_HOME/heatsync`, else `~/.config/heatsync`, and on windows, where HOME is
/// not set by powershell or cmd, `%APPDATA%\heatsync`.
///
/// two places never use it: the demo (`--mock`) pins a throwaway folder ([`pin_dir`]) so nothing it does
/// reaches the real files, and the test build always answers with a throwaway folder of its own.
pub fn dir() -> Option<PathBuf> {
    PINNED.get().cloned().or_else(unpinned_dir)
}

#[cfg(test)]
fn unpinned_dir() -> Option<PathBuf> {
    Some(own_dir().unwrap_or_else(test_dir))
}

#[cfg(test)]
thread_local! {
    static OWN_DIR: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
fn own_dir() -> Option<PathBuf> {
    OWN_DIR.with(|d| d.borrow().clone())
}

/// a folder only the calling test thread sees as the settings folder: a test that reads the file back
/// after a save cannot race the other tests' saves in the shared one. made and empty; remove it when done.
#[cfg(test)]
pub(crate) fn own_test_dir() -> PathBuf {
    use std::sync::atomic::{AtomicU32, Ordering};
    static N: AtomicU32 = AtomicU32::new(0);
    let p = std::env::temp_dir().join(format!(
        "hs-test-cfg-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&p);
    make_dir(&p).expect("a test settings folder");
    OWN_DIR.with(|d| *d.borrow_mut() = Some(p.clone()));
    p
}

#[cfg(not(test))]
fn unpinned_dir() -> Option<PathBuf> {
    real_dir()
}

static PINNED: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// from here on [`dir`] is `p` (first call wins): the demo points every read and write at a folder that is
/// removed when it ends.
pub fn pin_dir(p: PathBuf) {
    let _ = PINNED.set(p);
}

/// the test build's own folder, one per test process, never under the real home.
#[cfg(test)]
pub(crate) fn test_dir() -> PathBuf {
    std::env::temp_dir().join(format!("hs-test-cfg-{}", std::process::id()))
}

#[cfg(not(test))]
fn real_dir() -> Option<PathBuf> {
    let var = |k: &str| std::env::var_os(k);
    dir_in(
        var("XDG_CONFIG_HOME"),
        var("HOME"),
        var("APPDATA"),
        cfg!(windows),
    )
}

fn dir_in(
    xdg: Option<std::ffi::OsString>,
    home: Option<std::ffi::OsString>,
    appdata: Option<std::ffi::OsString>,
    windows: bool,
) -> Option<PathBuf> {
    // an empty value is no value (a relative folder named "heatsync" in wherever it was run is never wanted)
    let set = |v: Option<std::ffi::OsString>| v.filter(|v| !v.is_empty()).map(PathBuf::from);
    let base = set(xdg)
        .or_else(|| set(home).map(|h| h.join(".config")))
        .or_else(|| set(appdata).filter(|_| windows))?;
    Some(base.join("heatsync"))
}

fn path() -> Option<PathBuf> {
    Some(dir()?.join("config"))
}

fn env(k: &str) -> Option<String> {
    std::env::var(k).ok().filter(|s| !s.is_empty())
}

/// load the platform creds: env wins, then the token file. oauth `oauth:`/`#` prefixes
/// are stripped so the user can paste whatever a generator gives them.
pub fn load_auth() -> Auth {
    let file = crate::tokens::path()
        .and_then(|p| crate::tokens::read_at(&p))
        .unwrap_or_default();
    auth_of(&file, auth_env())
}

/// what the environment says of the logins (`[twitch_user, twitch_oauth, kick_token, admin]`): it wins over the file.
pub(crate) fn auth_env() -> [Option<String>; 4] {
    [
        env("TWITCH_USER"),
        env("TWITCH_OAUTH"),
        env("KICK_TOKEN"),
        env("HEATSYNC_ADMIN_TOKEN"),
    ]
}

/// the creds the file and the environment (`[twitch_user, twitch_oauth, kick_token, admin]`) make.
pub(crate) fn auth_of(
    file: &std::collections::HashMap<String, String>,
    env: [Option<String>; 4],
) -> Auth {
    let f = |k: &str| file.get(k).cloned();
    let [e_user, e_oauth, e_kick, e_admin] = env;
    // a refresh token belongs to the token it was issued with: it rides along only when that token is the file's
    let (twitch_oauth, tw_file) = match e_oauth {
        Some(o) => (Some(o), false),
        None => (f("twitch_oauth"), true),
    };
    let (kick_token, kick_file) = match e_kick {
        Some(k) => (Some(k), false),
        None => (f("kick_token"), true),
    };
    Auth {
        twitch_user: e_user.or_else(|| f("twitch_user")),
        twitch_oauth: twitch_oauth.map(|o| {
            o.trim_start_matches("oauth:")
                .trim_start_matches('#')
                .to_string()
        }),
        twitch_refresh: f("twitch_refresh").filter(|_| tw_file),
        twitch_expires: f("twitch_expires").filter(|_| tw_file),
        twitch_base: f("twitch_base").filter(|_| tw_file),
        kick_user: f("kick_user").filter(|_| kick_file),
        kick_token,
        kick_refresh: f("kick_refresh").filter(|_| kick_file),
        kick_expires: f("kick_expires").filter(|_| kick_file),
        kick_base: f("kick_base").filter(|_| kick_file),
        admin_token: e_admin.or_else(|| f("admin_token")),
    }
}

/// the value of an `emotes=` line this version does not understand (a typo like `name`): `diag` says so,
/// because the picture setting then stays on and nothing else would tell.
pub fn unknown_emotes_value(text: &str) -> Option<String> {
    text.lines()
        .filter_map(|l| l.split_once('='))
        .filter(|(k, _)| k.trim() == "emotes")
        .map(|(_, v)| v.trim())
        .find(|v| !matches!(*v, "names" | "pictures"))
        .map(String::from)
}

/// [`unknown_emotes_value`] for the config file as it is now.
pub fn unknown_emotes_value_now() -> Option<String> {
    match read_text(&path()?) {
        Read::Text(t) => unknown_emotes_value(&t),
        _ => None,
    }
}

/// the config file's text as it is now, for a screen that tells what the file says; none when it is
/// missing or not readable text.
pub(crate) fn text_now() -> Option<String> {
    match read_text(&path()?) {
        Read::Text(t) => Some(t),
        _ => None,
    }
}

pub fn load() -> Config {
    let Some(p) = path() else {
        return parse("");
    };
    match read_text(&p) {
        Read::Text(t) => {
            if channels_cut(&t) {
                note(heatsync_core::i18n::tr("config.channels_cut").to_string());
            }
            parse(&t)
        }
        Read::Missing => parse(""),
        // defaults for this run; a save checks the file again and never writes over it
        Read::Kept => {
            keep_note("config");
            parse("")
        }
    }
}

/// the config file's text as settings; anything unclear keeps its default.
pub(crate) fn parse(text: &str) -> Config {
    let mut cfg = Config {
        tab_pos: TabPos::Top,
        timestamps: false,
        twelve: false,
        big_lines: false,
        badge_pics: true,
        emotes_names: false,
        animate_emotes: true,
        animate_paints: true,
        zebra: false,
        mouse: false,
        update_check: true,
        share_emotes: true,
        emote_search: true,
        search_while_typing: true,
        confirm_ban: true,
        pronouns: true,
        seventv_paints: true,
        sub_flair: true,
        third_party_badges: true,
        picker_here: false,
        ban_reasons: Vec::new(),
        community_mutes: false,
        community_mute_threshold: DEFAULT_CROWD,
        live_heat: false,
        chat_logs: false,
        readable: true,
        console_palette: true,
        color: Default::default(),
        tab_counter: Default::default(),
        colon_order: Default::default(),
        emoji_small: false,
        hide_bots: false,
        hide_anon_posts: false,
        hide_cmds: false,
        hide_dupes: false,
        personal_emotes: true,
        heatsync_emotes: true,
        suggest_heatsync_emotes: true,
        tab_list: false,
        holiday_first: false,
        account_tabs: false,
        case_insensitive_emotes: false,
        show_content: 0,
        collapse_timeouts: true,
        dim_timeouts: true,
        stamp_seconds: false,
        first_glow: true,
        platform_tags: true,
        heat_bars: true,
        link_previews: true,
        mention_bell: crate::alert::Bell::Off,
        mention_title: true,
        tab_event_light: true,
        inline: Default::default(),
        mention_notify: false,
        live_alert: true,
        events: Default::default(),
        streamer: false,
        hidden_paints: Vec::new(),
        quiet_tabs: Vec::new(),
        legs_off: Vec::new(),
        channels: Vec::new(),
        special: Vec::new(),
        feed_seeded: false,
        mentions_seeded: false,
        whispers_seeded: false,
        blocks: Vec::new(),
        lang: "auto".into(),
        pinned: Vec::new(),
    };
    for line in text.lines() {
        if let Some((k, v)) = line.split_once('=') {
            if let Some(key) = crate::acctset::synced_key(k.trim()) {
                if crate::acctset::pick_of(key, v).is_some() && !cfg.pinned.iter().any(|p| p == key)
                {
                    cfg.pinned.push(key.into());
                }
            }
            match k.trim() {
                "tab_pos" => {
                    if let Some(tp) = TabPos::parse(v) {
                        cfg.tab_pos = tp;
                    }
                }
                "timestamps" => cfg.timestamps = matches!(v.trim(), "on" | "true" | "1"),
                "timestamp_format" => match v.trim() {
                    "12h" => cfg.twelve = true,
                    "24h" => cfg.twelve = false,
                    _ => {}
                },
                "timestamp_seconds" => cfg.stamp_seconds = flag(v).unwrap_or(cfg.stamp_seconds),
                "big_emote_lines" => cfg.big_lines = flag(v).unwrap_or(cfg.big_lines),
                "badges" => {
                    cfg.badge_pics = match v.trim() {
                        "pictures" => true,
                        "letters" => false,
                        _ => cfg.badge_pics,
                    }
                }
                "emotes" => {
                    cfg.emotes_names = match v.trim() {
                        "names" => true,
                        "pictures" => false,
                        _ => cfg.emotes_names,
                    }
                }
                "animate_emotes" => cfg.animate_emotes = flag(v).unwrap_or(cfg.animate_emotes),
                "animate_paints" => cfg.animate_paints = flag(v).unwrap_or(cfg.animate_paints),
                "zebra" => cfg.zebra = flag(v).unwrap_or(cfg.zebra),
                "mouse" => cfg.mouse = flag(v).unwrap_or(cfg.mouse),
                "update_check" => cfg.update_check = flag(v).unwrap_or(cfg.update_check),
                "share_emotes" => cfg.share_emotes = flag(v).unwrap_or(cfg.share_emotes),
                "emote_search" => cfg.emote_search = flag(v).unwrap_or(cfg.emote_search),
                "search_while_typing" => {
                    cfg.search_while_typing = flag(v).unwrap_or(cfg.search_while_typing)
                }
                "confirm_ban" => cfg.confirm_ban = flag(v).unwrap_or(cfg.confirm_ban),
                "pronouns" => cfg.pronouns = flag(v).unwrap_or(cfg.pronouns),
                "seventv_paints" => cfg.seventv_paints = flag(v).unwrap_or(cfg.seventv_paints),
                "sub_flair" => cfg.sub_flair = flag(v).unwrap_or(cfg.sub_flair),
                "third_party_badges" => {
                    cfg.third_party_badges = flag(v).unwrap_or(cfg.third_party_badges)
                }
                "picker_here" => cfg.picker_here = flag(v).unwrap_or(cfg.picker_here),
                "ban_reasons" => cfg.ban_reasons = parse_reasons(v),
                "community_mutes" => cfg.community_mutes = flag(v).unwrap_or(cfg.community_mutes),
                "community_mute_threshold" => {
                    if let Some(n) = CROWD_WORDS.iter().find(|w| **w == v.trim()) {
                        cfg.community_mute_threshold = n.parse().unwrap_or(DEFAULT_CROWD);
                    }
                }
                "chat_logs" => cfg.chat_logs = flag(v).unwrap_or(cfg.chat_logs),
                "live_sort" => match v.trim() {
                    "heat" => cfg.live_heat = true,
                    "viewers" => cfg.live_heat = false,
                    _ => {}
                },
                "tab_counter" => {
                    cfg.tab_counter = crate::tablabel::Counter::parse(v).unwrap_or(cfg.tab_counter)
                }
                "colon_list" => {
                    cfg.colon_order =
                        heatsync_core::complete::ColonOrder::parse(v).unwrap_or(cfg.colon_order)
                }
                "emoji_size" => match v {
                    "1x" => cfg.emoji_small = true,
                    "2x" => cfg.emoji_small = false,
                    _ => {}
                },
                "readable" => cfg.readable = flag(v).unwrap_or(cfg.readable),
                "console_palette" => cfg.console_palette = flag(v).unwrap_or(cfg.console_palette),
                "color" => cfg.color = crate::colour::When::parse(v).unwrap_or(cfg.color),
                "hide_bots" => cfg.hide_bots = flag(v).unwrap_or(cfg.hide_bots),
                "hide_anon_posts" => cfg.hide_anon_posts = flag(v).unwrap_or(cfg.hide_anon_posts),
                "hide_cmds" => cfg.hide_cmds = flag(v).unwrap_or(cfg.hide_cmds),
                "hide_dupes" => cfg.hide_dupes = flag(v).unwrap_or(cfg.hide_dupes),
                "personal_emotes" => cfg.personal_emotes = flag(v).unwrap_or(cfg.personal_emotes),
                "heatsync_emotes" => cfg.heatsync_emotes = flag(v).unwrap_or(cfg.heatsync_emotes),
                "suggest_heatsync_emotes" => {
                    cfg.suggest_heatsync_emotes = flag(v).unwrap_or(cfg.suggest_heatsync_emotes)
                }
                "tab_opens_list" => cfg.tab_list = flag(v).unwrap_or(cfg.tab_list),
                "holiday_emotes_first" => cfg.holiday_first = flag(v).unwrap_or(cfg.holiday_first),
                "account_tabs" => cfg.account_tabs = flag(v).unwrap_or(cfg.account_tabs),
                "show_nsfw" => set_content(&mut cfg, "show_nsfw", v),
                "show_violence" => set_content(&mut cfg, "show_violence", v),
                "show_drugs" => set_content(&mut cfg, "show_drugs", v),
                "show_hate" => set_content(&mut cfg, "show_hate", v),
                "case_insensitive_emotes" => {
                    cfg.case_insensitive_emotes = flag(v).unwrap_or(cfg.case_insensitive_emotes)
                }
                "collapse_timeouts" => {
                    cfg.collapse_timeouts = flag(v).unwrap_or(cfg.collapse_timeouts)
                }
                "dim_timeouts" => cfg.dim_timeouts = flag(v).unwrap_or(cfg.dim_timeouts),
                "first_glow" => cfg.first_glow = flag(v).unwrap_or(cfg.first_glow),
                "platform_tags" => cfg.platform_tags = flag(v).unwrap_or(cfg.platform_tags),
                "heat_bars" => cfg.heat_bars = flag(v).unwrap_or(cfg.heat_bars),
                "link_previews" => cfg.link_previews = flag(v).unwrap_or(cfg.link_previews),
                "mention_bell" => {
                    cfg.mention_bell = crate::alert::Bell::parse(v).unwrap_or(cfg.mention_bell)
                }
                "mention_title" => cfg.mention_title = flag(v).unwrap_or(cfg.mention_title),
                "tab_event_light" => cfg.tab_event_light = flag(v).unwrap_or(cfg.tab_event_light),
                "inline_op" => cfg.inline.op = flag(v).unwrap_or(cfg.inline.op),
                "inline_mop" => cfg.inline.mop = flag(v).unwrap_or(cfg.inline.mop),
                "inline_re" => cfg.inline.re = flag(v).unwrap_or(cfg.inline.re),
                "mention_notify" => cfg.mention_notify = flag(v).unwrap_or(cfg.mention_notify),
                "live_alert" => cfg.live_alert = flag(v).unwrap_or(cfg.live_alert),
                "streamer" => cfg.streamer = flag(v).unwrap_or(cfg.streamer),
                "quiet_tabs" => cfg.quiet_tabs = parse_quiet(v),
                "legs_off" => cfg.legs_off = parse_legs_off(v),
                "hidden_paints" => cfg.hidden_paints = parse_paint_ids(v),
                "channels" => cfg.channels = parse_channels(v),
                "special" => cfg.special = parse_special(v),
                "feed_seeded" => cfg.feed_seeded = flag(v).unwrap_or(cfg.feed_seeded),
                "mentions_seeded" => cfg.mentions_seeded = flag(v).unwrap_or(cfg.mentions_seeded),
                "whispers_seeded" => cfg.whispers_seeded = flag(v).unwrap_or(cfg.whispers_seeded),
                "block" => cfg.blocks.extend(parse_block(v)),
                "lang" => cfg.lang = v.trim().to_string(),
                k => {
                    if let Some(sw) = heatsync_core::events::Switch::of_key(k) {
                        set_event(&mut cfg, sw, v)
                    }
                }
            }
        }
    }
    cfg
}

/// read `lang=` and point the ui at it. runs first thing in main, before any
/// text is printed.
pub fn init_lang() {
    let mut setting = "auto".to_string();
    if let Some(Read::Text(text)) = path().map(|p| read_text(&p)) {
        for l in text.lines() {
            if let Some(("lang", v)) = l.split_once('=').map(|(k, v)| (k.trim(), v)) {
                setting = v.trim().to_string();
            }
        }
    }
    crate::lang::apply(&setting);
}

pub fn lang_setting() -> String {
    crate::lang::setting()
}

/// sent-line history, one per line, oldest first.
fn history_path() -> Option<PathBuf> {
    Some(dir()?.join("history"))
}

/// a history saved by an earlier version can hold whisper words, and nothing in the file tells them from room
/// lines: it is emptied, once. the mark beside it says that was done.
pub fn empty_old_history() {
    if let Some(p) = history_path() {
        empty_history_once_at(&p);
    }
}

fn empty_history_once_at(p: &Path) {
    let mark = p.with_extension("emptied");
    if mark.exists() {
        return;
    }
    let found = match read_text(p) {
        // not readable text: somebody's, left as it is
        Read::Kept => return keep_note("history"),
        Read::Text(t) => !t.is_empty(),
        _ => false,
    };
    // the mark goes down first: a disk that cannot take it must not cost the history on every start
    if let Err(e) = crate::usagestore::write_atomic_keeping_mode(&mark, "") {
        return save_failed("history", &e);
    }
    if found {
        if let Err(e) = crate::usagestore::write_atomic_keeping_mode(p, "") {
            let _ = std::fs::remove_file(&mark);
            save_failed("history", &e);
        }
    }
}

/// whispers and dms are private: they never reach the disk.
fn private_line(l: &str) -> bool {
    let w = l.split_whitespace().next().unwrap_or("");
    matches!(w, "/w" | "/dm" | "/whisper" | "/msg")
}

pub fn load_history() -> Vec<String> {
    let text = match history_path().map(|p| read_text(&p)) {
        Some(Read::Text(t)) => t,
        Some(Read::Kept) => {
            keep_note("history");
            String::new()
        }
        _ => String::new(),
    };
    text.lines()
        .filter(|l| !l.trim().is_empty() && !private_line(l))
        .map(String::from)
        .collect()
}

/// newest `HISTORY_CAP` only, owner-only file. written by the saver thread, so a slow disk never holds a
/// key; a newer save replaces one still waiting.
pub fn save_history_later(lines: &[String]) {
    if let Some(p) = history_path() {
        let lines = lines.to_vec();
        crate::saver::global().submit(
            format!("history:{}", p.display()),
            Box::new(move || save_history_at(&p, &lines)),
        );
    }
}

fn save_history_at(p: &Path, lines: &[String]) {
    // a history file that is not readable text is somebody's: left as it is
    if matches!(read_text(p), Read::Kept) {
        return keep_note("history");
    }
    let keep: Vec<&str> = lines
        .iter()
        .filter(|l| !private_line(l))
        .map(String::as_str)
        .collect();
    let from = keep.len().saturating_sub(heatsync_core::edit::HISTORY_CAP);
    let mut out = keep[from..].join("\n");
    out.push('\n');
    write_file(p, "history", &out);
}

/// persist the settings (creates the folder). a file that could not be read is left alone; a failed write
/// is told.
pub fn save(cfg: &Config) {
    if let Some(p) = path() {
        save_at(&p, cfg);
    }
}

/// [`save`] without the wait: the file is written by the saver thread (see `saver.rs`), so a slow disk
/// never holds the screen. the folder is read here, on the caller's side, and a newer save replaces one
/// still waiting.
pub fn save_later(cfg: &Config) {
    if let Some(p) = path() {
        let cfg = cfg.clone();
        crate::saver::global().submit(
            format!("config:{}", p.display()),
            Box::new(move || save_at(&p, &cfg)),
        );
    }
}

fn save_at(p: &Path, cfg: &Config) {
    let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    if matches!(read_text(p), Read::Kept) {
        return keep_note("config");
    }
    let text = match read_text(p) {
        Read::Text(old) => edit_in_place(&old, cfg),
        _ => render(cfg),
    };
    write_file(p, "config", &text);
}

/// the setting lines `render` writes, in its order (the `block=` lines are handled apart).
fn pairs_of(cfg: &Config) -> Vec<(String, String)> {
    render(cfg)
        .lines()
        .filter_map(|l| l.split_once('='))
        .filter(|(k, _)| *k != "block")
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

/// the file as the person left it, with only the settings that changed edited: a changed key has its
/// line (the last one — it is the one that counts) made `key=value`, a key back at its default has its
/// lines taken out, a key that was not there is added at the end, and every other byte stays: comments,
/// blank lines, order, keys this version does not know, the line endings. the blocked emotes are
/// rewritten as a set (at the end) only when they changed. if the result would not read back as exactly
/// these settings (a key written twice in a way the reader does not take the last of), the whole file is
/// written fresh instead: what is saved is always what was meant.
pub(crate) fn edit_in_place(old: &str, cfg: &Config) -> String {
    let before = parse(old);
    let (was, now) = (pairs_of(&before), pairs_of(cfg));
    let eol = if old.contains("\r\n") { "\r\n" } else { "\n" };
    let mut lines: Vec<String> = old.split_inclusive('\n').map(String::from).collect();
    let key_of = |l: &str| l.split_once('=').map(|(k, _)| k.trim().to_string());
    let value_of = |pairs: &[(String, String)], k: &str| {
        pairs
            .iter()
            .rev()
            .find(|(pk, _)| pk == k)
            .map(|(_, v)| v.clone())
    };
    let mut seen = std::collections::HashSet::new();
    let mut keys: Vec<&str> = was.iter().chain(&now).map(|(k, _)| k.as_str()).collect();
    keys.retain(|k| seen.insert(*k));
    for k in keys {
        let (a, b) = (value_of(&was, k), value_of(&now, k));
        if a == b {
            continue;
        }
        let at: Vec<usize> = (0..lines.len())
            .filter(|&i| key_of(&lines[i]).as_deref() == Some(k))
            .collect();
        match b {
            Some(v) => match at.last() {
                Some(&i) => {
                    let end = lines[i].len() - lines[i].trim_end_matches(['\r', '\n']).len();
                    let tail = lines[i][lines[i].len() - end..].to_string();
                    lines[i] = format!("{k}={v}{tail}");
                }
                None => push_line(&mut lines, format!("{k}={v}"), eol),
            },
            None => {
                for &i in at.iter().rev() {
                    lines.remove(i);
                }
            }
        }
    }
    if before.blocks != cfg.blocks {
        lines.retain(|l| key_of(l).as_deref() != Some("block"));
        for l in block_lines(&cfg.blocks).lines() {
            push_line(&mut lines, l.to_string(), eol);
        }
    }
    let out: String = lines.concat();
    let back = parse(&out);
    if pairs_of(&back) == now && back.blocks == cfg.blocks {
        out
    } else {
        render(cfg)
    }
}

/// `line` after the last one, which gets its line ending first if it had none.
fn push_line(lines: &mut Vec<String>, line: String, eol: &str) {
    if let Some(last) = lines.last_mut() {
        if !last.ends_with('\n') {
            last.push_str(eol);
        }
    }
    lines.push(format!("{line}{eol}"));
}

/// the config file's text. only what differs from the default is written, except the keys the file pins
/// (`pinned`): those are written in full, so an off stays an off the account can not turn on.
pub(crate) fn render(cfg: &Config) -> String {
    let mut out = String::new();
    if cfg.tab_pos != TabPos::Top {
        out.push_str(&format!("tab_pos={}\n", cfg.tab_pos.as_str()));
    }
    if !cfg.lang.is_empty() && cfg.lang != "auto" {
        out.push_str(&format!("lang={}\n", cfg.lang));
    }
    if cfg.timestamps {
        out.push_str("timestamps=on\n");
    }
    if cfg.twelve {
        out.push_str("timestamp_format=12h\n");
    }
    if !cfg.link_previews {
        out.push_str("link_previews=off\n");
    }
    if cfg.stamp_seconds {
        out.push_str("timestamp_seconds=on\n");
    }
    if cfg.big_lines {
        out.push_str("big_emote_lines=on\n");
    }
    if !cfg.badge_pics {
        out.push_str("badges=letters\n");
    }
    if cfg.emotes_names {
        out.push_str("emotes=names\n");
    }
    if !cfg.animate_emotes {
        out.push_str("animate_emotes=off\n");
    }
    if !cfg.animate_paints {
        out.push_str("animate_paints=off\n");
    }
    if cfg.zebra {
        out.push_str("zebra=on\n");
    }
    if cfg.mouse {
        out.push_str("mouse=on\n");
    }
    if !cfg.update_check {
        out.push_str("update_check=off\n");
    }
    if !cfg.readable {
        out.push_str("readable=off\n");
    }
    if !cfg.console_palette {
        out.push_str("console_palette=off\n");
    }
    if cfg.color != crate::colour::When::Auto {
        out.push_str(&format!("color={}\n", cfg.color.as_str()));
    }
    if cfg.tab_counter != crate::tablabel::Counter::Off {
        out.push_str(&format!("tab_counter={}\n", cfg.tab_counter.as_str()));
    }
    if cfg.colon_order != Default::default() {
        out.push_str(&format!("colon_list={}\n", cfg.colon_order.word()));
    }
    if cfg.emoji_small {
        out.push_str("emoji_size=1x\n");
    }
    for (on, key) in [
        (cfg.hide_bots, "hide_bots"),
        (cfg.hide_anon_posts, "hide_anon_posts"),
        (cfg.hide_cmds, "hide_cmds"),
        (cfg.hide_dupes, "hide_dupes"),
    ] {
        if on {
            out.push_str(&format!("{key}=on\n"));
        }
    }
    if cfg.tab_list {
        out.push_str("tab_opens_list=on\n");
    }
    if cfg.holiday_first {
        out.push_str("holiday_emotes_first=on\n");
    }
    if cfg.account_tabs {
        out.push_str("account_tabs=on\n");
    }
    if cfg.mention_bell != crate::alert::Bell::Off {
        out.push_str(&format!("mention_bell={}\n", cfg.mention_bell.as_str()));
    }
    if !cfg.mention_title {
        out.push_str("mention_title=off\n");
    }
    if !cfg.tab_event_light {
        out.push_str("tab_event_light=off\n");
    }
    let base = crate::inline::Inline::default();
    for (key, _) in crate::inline::KEYS {
        if cfg.inline.get(key) != base.get(key) {
            let word = if cfg.inline.get(key) == Some(true) {
                "on"
            } else {
                "off"
            };
            out.push_str(&format!("{key}={word}\n"));
        }
    }
    if cfg.mention_notify {
        out.push_str("mention_notify=on\n");
    }
    if !cfg.live_alert {
        out.push_str("live_alert=off\n");
    }
    let dflt = heatsync_core::events::Switches::default();
    for sw in heatsync_core::events::ALL {
        if cfg.events.get(sw) != dflt.get(sw) {
            let word = if cfg.events.get(sw) { "on" } else { "off" };
            out.push_str(&format!("event_{}={word}\n", sw.name()));
        }
    }
    if cfg.streamer {
        out.push_str("streamer=on\n");
    }
    if !cfg.hidden_paints.is_empty() {
        out.push_str(&format!("hidden_paints={}\n", cfg.hidden_paints.join(",")));
    }
    if !cfg.quiet_tabs.is_empty() {
        out.push_str(&format!("quiet_tabs={}\n", cfg.quiet_tabs.join(",")));
    }
    if !cfg.legs_off.is_empty() {
        out.push_str(&format!("legs_off={}\n", cfg.legs_off.join(",")));
    }
    for (on, key) in [
        (cfg.first_glow, "first_glow"),
        (cfg.platform_tags, "platform_tags"),
        (cfg.heat_bars, "heat_bars"),
        (cfg.heatsync_emotes, "heatsync_emotes"),
        (cfg.suggest_heatsync_emotes, "suggest_heatsync_emotes"),
    ] {
        if !on {
            out.push_str(&format!("{key}=off\n"));
        }
    }
    if !cfg.personal_emotes {
        out.push_str("personal_emotes=off\n");
    }
    for (key, bit) in CONTENT {
        if cfg.show_content & bit != 0 {
            out.push_str(&format!("{key}=on\n"));
        }
    }
    if cfg.case_insensitive_emotes {
        out.push_str("case_insensitive_emotes=on\n");
    }
    if !cfg.collapse_timeouts {
        out.push_str("collapse_timeouts=off\n");
    }
    if !cfg.dim_timeouts {
        out.push_str("dim_timeouts=off\n");
    }
    if !cfg.share_emotes {
        out.push_str("share_emotes=off\n");
    }
    if !cfg.emote_search {
        out.push_str("emote_search=off\n");
    }
    if !cfg.search_while_typing {
        out.push_str("search_while_typing=off\n");
    }
    if !cfg.confirm_ban {
        out.push_str("confirm_ban=off\n");
    }
    if !cfg.pronouns {
        out.push_str("pronouns=off\n");
    }
    if !cfg.seventv_paints {
        out.push_str("seventv_paints=off\n");
    }
    if !cfg.sub_flair {
        out.push_str("sub_flair=off\n");
    }
    if !cfg.third_party_badges {
        out.push_str("third_party_badges=off\n");
    }
    if cfg.picker_here {
        out.push_str("picker_here=on\n");
    }
    if cfg.community_mutes {
        out.push_str("community_mutes=on\n");
    }
    if cfg.community_mute_threshold != DEFAULT_CROWD {
        out.push_str(&format!(
            "community_mute_threshold={}\n",
            cfg.community_mute_threshold
        ));
    }
    if cfg.live_heat {
        out.push_str("live_sort=heat\n");
    }
    if cfg.chat_logs {
        out.push_str("chat_logs=on\n");
    }
    if !cfg.ban_reasons.is_empty() {
        out.push_str(&format!("ban_reasons={}\n", cfg.ban_reasons.join("|")));
    }
    if !cfg.channels.is_empty() {
        let joined = cfg
            .channels
            .iter()
            .map(|tab| {
                tab.iter()
                    .map(|(p, n)| chan_str(*p, n))
                    .collect::<Vec<_>>()
                    .join("+")
            })
            .collect::<Vec<_>>()
            .join(",");
        out.push_str(&format!("channels={joined}\n"));
    }
    if !cfg.special.is_empty() {
        let names: Vec<&str> = cfg.special.iter().map(|k| k.name()).collect();
        out.push_str(&format!("special={}\n", names.join(",")));
    }
    if cfg.feed_seeded {
        out.push_str("feed_seeded=on\n");
    }
    if cfg.mentions_seeded {
        out.push_str("mentions_seeded=on\n");
    }
    if cfg.whispers_seeded {
        out.push_str("whispers_seeded=on\n");
    }
    out.push_str(&block_lines(&cfg.blocks));
    for key in &cfg.pinned {
        if cfg.val(key) == Some(crate::acctset::default_of(key)) {
            let word = crate::acctset::word_of(key, crate::acctset::default_of(key));
            out.push_str(&format!("{key}={word}\n"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `n` one-channel tabs as a `channels=` value.
    fn tabs(n: usize) -> String {
        (0..n)
            .map(|i| format!("c{i}"))
            .collect::<Vec<_>>()
            .join(",")
    }

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("hs-config-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    /// not utf-8: a stray byte from an editor, a copy that went wrong
    const BAD: &[u8] = b"tab_pos=left\ntimestamps=on\n\xff\xfe\n";

    #[test]
    fn an_old_history_is_emptied_once_and_a_fresh_install_gets_no_history_file() {
        let d = scratch("history-once");
        let h = d.join("history");
        fs::write(&h, "old line\n").unwrap();
        empty_history_once_at(&h);
        assert_eq!(fs::read_to_string(&h).unwrap(), "");
        fs::write(&h, "new line\n").unwrap();
        empty_history_once_at(&h);
        assert_eq!(fs::read_to_string(&h).unwrap(), "new line\n");

        // the history is still on: a room line is saved as ever, a whisper still is not
        let mut line = heatsync_core::edit::Line::default();
        for (text, whisper) in [("room line", false), ("psst", true)] {
            line.replace_range(0, line.text().chars().count(), text);
            if whisper {
                line.accept_whisper();
            } else {
                line.accept();
            }
        }
        save_history_at(&h, &line.saved_history());
        assert_eq!(fs::read_to_string(&h).unwrap(), "room line\n");

        let d = scratch("history-fresh");
        let h = d.join("history");
        empty_history_once_at(&h);
        assert!(!h.exists(), "no history file is made");
        fs::write(&h, "first line\n").unwrap();
        empty_history_once_at(&h);
        assert_eq!(fs::read_to_string(&h).unwrap(), "first line\n");
    }

    #[test]
    fn a_settings_file_that_is_not_text_is_never_read_as_empty_or_saved_over() {
        let d = scratch("kept");
        let p = d.join("config");
        fs::write(&p, BAD).unwrap();
        assert!(matches!(read_text(&p), Read::Kept));
        let mut cfg = parse("");
        cfg.timestamps = true;
        save_at(&p, &cfg);
        save_blocks_at(&p, &[("k".into(), "n".into())]);
        assert_eq!(fs::read(&p).unwrap(), BAD, "left exactly as it was");
        assert_eq!(
            fs::read_dir(&d).unwrap().count(),
            1,
            "no temp file left behind"
        );
        let h = d.join("history");
        fs::write(&h, BAD).unwrap();
        save_history_at(&h, &["hello".into()]);
        assert_eq!(fs::read(&h).unwrap(), BAD);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn a_file_far_bigger_than_any_real_one_is_kept_too() {
        let d = scratch("big");
        let p = d.join("config");
        fs::write(&p, vec![b'a'; MAX_READ as usize + 1]).unwrap();
        assert!(matches!(read_text(&p), Read::Kept));
        assert!(matches!(read_text(&d.join("nope")), Read::Missing));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn a_save_goes_through_a_temp_file_and_keeps_the_mode_it_found() {
        let d = scratch("atomic");
        let p = d.join("config");
        fs::write(&p, "tab_pos=left\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&p, fs::Permissions::from_mode(0o640)).unwrap();
        }
        let mut cfg = parse("");
        cfg.timestamps = true;
        save_at(&p, &cfg);
        assert!(fs::read_to_string(&p).unwrap().contains("timestamps=on"));
        assert_eq!(fs::read_dir(&d).unwrap().count(), 1, "no temp file left");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&p).unwrap().permissions().mode() & 0o777,
                0o640
            );
            let fresh = d.join("sub/config");
            save_at(&fresh, &cfg);
            let m = |q: &Path| fs::metadata(q).unwrap().permissions().mode() & 0o777;
            assert_eq!(m(&fresh), 0o600, "a new file is the owner's alone");
            assert_eq!(m(&d.join("sub")), 0o700, "so is a new folder");
        }
        let _ = fs::remove_dir_all(&d);
    }

    fn file(lines: &[(&str, &str)]) -> std::collections::HashMap<String, String> {
        lines
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn a_login_made_here_reads_back_with_how_to_renew_it() {
        let a = auth_of(
            &file(&[
                ("twitch_user", "amy"),
                ("twitch_oauth", "oauth:TOK"),
                ("twitch_refresh", "R"),
                ("twitch_expires", "2026-12-11T20:00:00.000Z"),
                ("kick_user", "bob"),
                ("kick_token", "K"),
                ("kick_refresh", "KR"),
                ("kick_expires", "2026-12-11T21:00:00.000Z"),
            ]),
            [None, None, None, None],
        );
        assert_eq!(a.twitch_user.as_deref(), Some("amy"));
        assert_eq!(
            a.twitch_oauth.as_deref(),
            Some("TOK"),
            "the prefix comes off"
        );
        assert_eq!(a.twitch_refresh.as_deref(), Some("R"));
        assert_eq!(
            a.twitch_expires.as_deref(),
            Some("2026-12-11T20:00:00.000Z")
        );
        assert_eq!(a.kick_user.as_deref(), Some("bob"));
        assert_eq!(a.kick_token.as_deref(), Some("K"));
        assert_eq!(a.kick_refresh.as_deref(), Some("KR"));
        assert_eq!(a.kick_expires.as_deref(), Some("2026-12-11T21:00:00.000Z"));
    }

    #[test]
    fn the_config_folder_is_found_with_no_home_on_windows_and_never_made_up() {
        let os = |s: &str| Some(std::ffi::OsString::from(s));
        let appdata = os("C:\\Users\\amy\\AppData\\Roaming");
        // powershell and cmd set no HOME: %APPDATA% carries it
        assert_eq!(
            dir_in(None, None, appdata.clone(), true),
            Some(PathBuf::from("C:\\Users\\amy\\AppData\\Roaming").join("heatsync"))
        );
        // anywhere HOME works it still wins (a git-bash shell keeps what 0.15 wrote there)
        assert_eq!(
            dir_in(None, os("/home/amy"), appdata.clone(), true),
            Some(PathBuf::from("/home/amy/.config/heatsync"))
        );
        assert_eq!(
            dir_in(os("/x"), os("/home/amy"), appdata.clone(), true),
            Some(PathBuf::from("/x/heatsync")),
            "XDG_CONFIG_HOME first"
        );
        // not windows: APPDATA means nothing, and no home is no folder (never a made-up one)
        assert_eq!(dir_in(None, None, appdata.clone(), false), None);
        assert_eq!(dir_in(None, None, None, true), None);
        // an empty value is not a value
        assert_eq!(dir_in(os(""), os(""), os(""), true), None);
        assert_eq!(
            dir_in(os(""), None, appdata, true),
            Some(PathBuf::from("C:\\Users\\amy\\AppData\\Roaming").join("heatsync"))
        );
    }

    #[test]
    fn the_server_that_issued_a_login_rides_with_it_and_only_with_the_files_token() {
        let file: std::collections::HashMap<String, String> = [
            ("twitch_oauth", "T"),
            ("twitch_base", "https://a.example"),
            ("kick_token", "K"),
            ("kick_base", "https://b.example"),
        ]
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
        let a = auth_of(&file, [None, None, None, None]);
        assert_eq!(a.twitch_base.as_deref(), Some("https://a.example"));
        assert_eq!(a.kick_base.as_deref(), Some("https://b.example"));
        let e = auth_of(&file, [None, Some("ENV".into()), Some("ENVK".into()), None]);
        assert_eq!((e.twitch_base, e.kick_base), (None, None));
    }

    #[test]
    fn a_token_from_the_environment_wins_and_is_never_renewed() {
        let f = file(&[
            ("twitch_user", "amy"),
            ("twitch_oauth", "FILE"),
            ("twitch_refresh", "R"),
            ("twitch_expires", "2026-12-11T20:00:00.000Z"),
            ("kick_token", "KFILE"),
            ("kick_refresh", "KR"),
            ("admin_token", "ADM"),
        ]);
        let a = auth_of(
            &f,
            [
                Some("envamy".into()),
                Some("#ENV".into()),
                Some("KENV".into()),
                Some("ENVADM".into()),
            ],
        );
        assert_eq!(a.twitch_user.as_deref(), Some("envamy"));
        assert_eq!(a.twitch_oauth.as_deref(), Some("ENV"));
        assert_eq!(a.kick_token.as_deref(), Some("KENV"));
        assert_eq!(a.admin_token.as_deref(), Some("ENVADM"));
        assert_eq!(
            (&a.twitch_refresh, &a.twitch_expires, &a.kick_refresh),
            (&None, &None, &None),
            "a refresh token belongs to the token it was issued with"
        );
    }

    #[test]
    fn a_hand_pasted_token_has_nothing_to_renew() {
        let a = auth_of(
            &file(&[("twitch_user", "amy"), ("twitch_oauth", "PASTED")]),
            [None, None, None, None],
        );
        assert_eq!(a.twitch_oauth.as_deref(), Some("PASTED"));
        assert!(a.twitch_refresh.is_none() && a.kick_token.is_none());
    }

    #[test]
    fn emoji_are_the_emotes_height_by_default_and_only_the_small_size_is_written() {
        assert!(!parse("").emoji_small);
        assert!(!parse("emoji_size=2x\n").emoji_small);
        assert!(parse("emoji_size=1x\n").emoji_small);
        assert!(!parse("emoji_size=huge\n").emoji_small);
        assert!(!render(&parse("")).contains("emoji_size"));
        let c = parse("emoji_size=1x\n");
        assert!(render(&c).contains("emoji_size=1x\n"));
        assert!(parse(&render(&c)).emoji_small);
    }

    #[test]
    fn the_tab_number_is_off_by_default_and_reads_the_sites_three_values() {
        use crate::tablabel::Counter;
        assert_eq!(parse("").tab_counter, Counter::Off);
        assert_eq!(parse("tab_counter=unread\n").tab_counter, Counter::Unread);
        assert_eq!(parse("tab_counter=heat\n").tab_counter, Counter::Heat);
        assert_eq!(parse("tab_counter=loud\n").tab_counter, Counter::Off);
        use heatsync_core::complete::ColonOrder;
        assert_eq!(parse("").colon_order, ColonOrder::Emoji);
        assert_eq!(parse("colon_list=emoji\n").colon_order, ColonOrder::Emoji);
        assert_eq!(
            parse("colon_list=emoji_only\n").colon_order,
            ColonOrder::EmojiOnly
        );
        assert_eq!(parse("colon_list=all\n").colon_order, ColonOrder::Emoji);
        // a chosen "emotes first" is written and kept
        let chosen = parse("colon_list=emotes\n");
        assert_eq!(chosen.colon_order, ColonOrder::Emotes);
        assert!(render(&chosen).contains("colon_list=emotes\n"));
        // only the non-default is written, and it reads back
        assert!(!render(&parse("")).contains("colon_list"));
        let c = parse("colon_list=emoji_only\n");
        assert!(render(&c).contains("colon_list=emoji_only\n"));
        assert_eq!(parse(&render(&c)).colon_order, ColonOrder::EmojiOnly);
    }

    #[test]
    fn the_stripe_is_off_unless_the_config_says_on() {
        assert!(
            !parse("").zebra,
            "chat reads like twitch, 7tv and ffz out of the box"
        );
        assert!(
            parse("zebra=on\n").zebra,
            "a stripe someone turned on is theirs to keep"
        );
        assert!(
            !parse("zebra=off\n").zebra,
            "an old config that turned it off still reads off"
        );
        assert!(
            !parse("zebra=maybe\n").zebra,
            "no word at all leaves the default"
        );
    }

    #[test]
    fn the_hide_switches_default_off_and_round_trip() {
        let f = parse("").filters();
        assert!(
            !f.bots && !f.cmds && !f.dupes,
            "off by default, like the desktop"
        );
        let f = parse("hide_bots=on\nhide_dupes=on\nhide_cmds=maybe\n").filters();
        assert!(f.bots && f.dupes && !f.cmds);
    }

    #[test]
    fn animate_emotes_is_on_by_default_and_only_the_off_is_written() {
        assert!(parse("").animate_emotes);
        assert!(!render(&parse("")).contains("animate_emotes"));
        let c = parse("animate_emotes=off\n");
        assert!(!c.animate_emotes);
        assert!(render(&c).contains("animate_emotes=off\n"));
        assert!(parse("animate_emotes=maybe\n").animate_emotes);
    }

    #[test]
    fn animate_paints_is_on_by_default_and_only_the_off_is_written() {
        assert!(parse("").animate_paints);
        assert!(!render(&parse("")).contains("animate_paints"));
        let c = parse("animate_paints=off\n");
        assert!(!c.animate_paints);
        assert!(render(&c).contains("animate_paints=off\n"));
        assert!(parse("animate_paints=maybe\n").animate_paints);
    }

    #[test]
    fn emotes_names_is_off_by_default_and_survives_a_save() {
        assert!(!parse("").emotes_names, "pictures where the terminal can");
        assert!(parse("emotes=names\n").emotes_names);
        assert!(!parse("emotes=names\nemotes=pictures\n").emotes_names);
        assert!(
            parse("emotes=maybe\n").emotes_names == parse("").emotes_names,
            "unknown keeps the default"
        );
        assert!(
            !render(&parse("")).contains("emotes="),
            "default is not written"
        );
        let saved = render(&parse("emotes=names\n"));
        assert!(saved.contains("emotes=names\n"));
        assert!(parse(&saved).emotes_names, "a save keeps the switch");
    }

    #[test]
    fn a_misspelt_emotes_value_is_found_for_diag() {
        assert_eq!(unknown_emotes_value("emotes=name\n"), Some("name".into()));
        assert_eq!(
            unknown_emotes_value("zebra=on\nemotes= off \n"),
            Some("off".into())
        );
        assert_eq!(unknown_emotes_value("emotes=names\n"), None);
        assert_eq!(unknown_emotes_value("emotes=pictures\n"), None);
        assert_eq!(unknown_emotes_value("zebra=on\n"), None);
        assert_eq!(unknown_emotes_value(""), None);
    }

    #[test]
    fn the_mouse_is_off_unless_the_config_says_on() {
        assert!(
            !parse("").mouse,
            "an upgrade never changes how selecting works"
        );
        assert!(parse("mouse=on\n").mouse);
        assert!(!parse("mouse=off\n").mouse);
        assert!(!parse("mouse=maybe\n").mouse, "unknown keeps the default");
        assert!(
            parse("").update_check,
            "a downloaded copy asks unless told not to"
        );
        assert!(!parse("update_check=off\n").update_check);
    }

    #[test]
    fn a_send_shares_its_emotes_unless_the_config_says_off_and_only_the_off_is_written() {
        assert!(
            parse("").share_emotes,
            "on by default, like every other app"
        );
        assert!(!parse("share_emotes=off\n").share_emotes);
        assert!(parse("share_emotes=on\n").share_emotes);
        assert!(
            parse("share_emotes=maybe\n").share_emotes,
            "unknown keeps the default"
        );
        assert!(!render(&parse("")).contains("share_emotes"));
        assert!(render(&parse("share_emotes=off\n")).contains("share_emotes=off\n"));
        // a save in place adds the line, and takes it out again when it is back on
        let off = edit_in_place("# mine\nzebra=on\n", &parse("zebra=on\nshare_emotes=off\n"));
        assert_eq!(off, "# mine\nzebra=on\nshare_emotes=off\n");
        assert_eq!(
            edit_in_place(&off, &parse("zebra=on\n")),
            "# mine\nzebra=on\n"
        );
    }

    #[test]
    fn a_ban_from_a_key_asks_unless_the_config_says_off_and_only_the_off_is_written() {
        assert!(parse("").confirm_ban, "asks by default");
        assert!(!parse("confirm_ban=off\n").confirm_ban);
        assert!(parse("confirm_ban=maybe\n").confirm_ban);
        assert!(!render(&parse("")).contains("confirm_ban"));
        assert!(render(&parse("confirm_ban=off\n")).contains("confirm_ban=off\n"));
    }

    #[test]
    fn tab_searches_every_emote_unless_the_config_says_off_and_only_the_off_is_written() {
        assert!(
            parse("").emote_search,
            "on by default, like every other app"
        );
        assert!(!parse("emote_search=off\n").emote_search);
        assert!(parse("emote_search=on\n").emote_search);
        assert!(parse("").search_while_typing, "on by default");
        assert!(!parse("search_while_typing=off\n").search_while_typing);
        assert!(render(&parse("search_while_typing=off\n")).contains("search_while_typing=off\n"));
        assert!(!render(&parse("")).contains("search_while_typing"));
        assert!(
            parse("emote_search=maybe\n").emote_search,
            "unknown keeps the default"
        );
        assert!(!render(&parse("")).contains("emote_search"));
        assert!(render(&parse("emote_search=off\n")).contains("emote_search=off\n"));
        let off = edit_in_place("# mine\nzebra=on\n", &parse("zebra=on\nemote_search=off\n"));
        assert_eq!(off, "# mine\nzebra=on\nemote_search=off\n");
        assert_eq!(
            edit_in_place(&off, &parse("zebra=on\n")),
            "# mine\nzebra=on\n"
        );
    }

    /// the console's own colours are heatsync's by default; this device can turn that off (the site has no such setting).
    #[test]
    fn console_palette_is_on_by_default_and_only_the_off_is_written() {
        assert!(parse("").console_palette);
        assert!(!parse("console_palette=off\n").console_palette);
        assert!(parse("console_palette=maybe\n").console_palette);
        assert!(render(&parse("console_palette=off\n")).contains("console_palette=off\n"));
        assert!(!render(&parse("")).contains("console_palette"));
        assert!(!parse(&render(&parse("console_palette=off\n"))).console_palette);
        assert!(crate::acctset::synced_key("console_palette").is_none());
    }

    #[test]
    fn the_timestamp_format_defaults_24h_and_reads_the_sites_two_values() {
        assert!(
            !render(&parse("console_palette=off\n")).is_empty()
                && render(&parse("console_palette=off\n")).contains("console_palette=off"),
            "off is written"
        );
        assert!(!render(&parse("")).contains("console_palette"), "on is not");
        assert!(parse("").readable, "on by default, like the desktop");
        assert!(!parse("readable=off\n").readable);
        use crate::colour::When;
        assert_eq!(parse("").color, When::Auto);
        assert_eq!(parse("color=never\n").color, When::Never);
        assert_eq!(parse("color=always\n").color, When::Always);
        assert_eq!(
            parse("color=never\ncolor=sideways\n").color,
            When::Never,
            "a bad word changes nothing"
        );
        // only what is not the default is written, and it reads back
        assert!(!render(&parse("")).contains("color="));
        assert!(render(&parse("color=never\n")).contains("color=never\n"));
        assert_eq!(parse(&render(&parse("color=always\n"))).color, When::Always);
        assert!(parse("readable=maybe\n").readable);
        assert!(!parse("").twelve);
        assert!(parse("timestamp_format=12h\n").twelve);
        assert!(!parse("timestamp_format=24h\n").twelve);
        assert!(
            !parse("timestamp_format=seconds\n").twelve,
            "unknown keeps the default"
        );
    }

    #[test]
    fn a_file_saved_before_the_time_row_was_renamed_still_shows_its_times() {
        // the row is `timestamps` on screen now (it read `clock`): the file never held either row's name, only
        // these keys, and they are the same, so times that were on stay on
        let old = parse("timestamps=on\ntimestamp_format=12h\ntimestamp_seconds=on\n");
        assert!(old.timestamps && old.twelve && old.stamp_seconds);
        assert!(parse("timestamps=on\n").timestamps);
        let written = render(&old);
        assert!(written.contains("timestamps=on\n"), "{written}");
        assert!(!written.contains("clock"), "no line is named for the row");
        assert!(parse(&written).timestamps);
    }

    #[test]
    fn hidden_paints_reads_plain_ids_once_each_and_round_trips() {
        assert!(parse("").hidden_paints.is_empty());
        assert!(!render(&parse("")).contains("hidden_paints"));
        let c = parse("hidden_paints=123, kick_9 ,yt_UCabc-d,123,bad id,a/b,,\n");
        assert_eq!(c.hidden_paints, ["123", "kick_9", "yt_UCabc-d"]);
        assert_eq!(parse(&render(&c)).hidden_paints, c.hidden_paints);
        let many = (0..HIDDEN_PAINTS_MAX + 20)
            .map(|i| i.to_string())
            .collect::<Vec<_>>()
            .join(",");
        assert_eq!(
            parse(&format!("hidden_paints={many}\n"))
                .hidden_paints
                .len(),
            HIDDEN_PAINTS_MAX
        );
    }

    #[test]
    fn link_previews_default_on_and_only_off_is_written() {
        assert!(parse("").link_previews);
        assert!(!render(&parse("")).contains("link_previews"));
        // a file from before, where on was written: still on, and no longer written
        assert!(parse("link_previews=on\n").link_previews);
        let c = parse("link_previews=off\n");
        assert!(!c.link_previews);
        assert!(render(&c).contains("link_previews=off\n"));
        assert!(parse("link_previews=maybe\n").link_previews);
    }

    #[test]
    fn heat_bars_default_on_and_only_off_is_written() {
        assert!(parse("").heat_bars);
        assert!(!render(&parse("")).contains("heat_bars"));
        let c = parse("heat_bars=off\n");
        assert!(!c.heat_bars);
        assert!(render(&c).contains("heat_bars=off\n"));
        assert!(parse("heat_bars=maybe\n").heat_bars);
    }

    #[test]
    fn timestamp_seconds_defaults_off_and_is_written_only_when_on() {
        assert!(!parse("").stamp_seconds);
        assert!(!render(&parse("")).contains("timestamp_seconds"));
        let c = parse("timestamp_seconds=on\n");
        assert!(c.stamp_seconds);
        assert!(render(&c).contains("timestamp_seconds=on\n"));
        assert!(!parse("timestamp_seconds=maybe\n").stamp_seconds);
    }

    #[test]
    fn a_removed_line_is_dim_by_default_and_only_the_off_is_written() {
        let d = parse("");
        assert!(d.dim_timeouts);
        assert!(!render(&d).contains("dim_timeouts"));
        let c = parse("dim_timeouts=off\n");
        assert!(!c.dim_timeouts);
        assert!(render(&c).contains("dim_timeouts=off\n"));
        assert!(parse("dim_timeouts=maybe\n").dim_timeouts);
    }

    #[test]
    fn the_case_reading_defaults_off_and_the_timeout_fold_on_and_only_a_change_is_written() {
        let d = parse("");
        assert!(!d.case_insensitive_emotes && d.collapse_timeouts);
        let text = render(&d);
        assert!(!text.contains("case_insensitive_emotes") && !text.contains("collapse_timeouts"));
        let c = parse("case_insensitive_emotes=on\ncollapse_timeouts=off\n");
        assert!(c.case_insensitive_emotes && !c.collapse_timeouts);
        let text = render(&c);
        assert!(text.contains("case_insensitive_emotes=on\n"), "{text}");
        assert!(text.contains("collapse_timeouts=off\n"), "{text}");
        let u = parse("case_insensitive_emotes=maybe\ncollapse_timeouts=maybe\n");
        assert!(
            !u.case_insensitive_emotes && u.collapse_timeouts,
            "unknown keeps the default"
        );
    }

    #[test]
    fn the_content_switches_default_off_and_only_an_on_is_written() {
        use heatsync_core::cw::{DRUGS, HATE, SEXUAL, VIOLENCE};
        let d = parse("");
        assert_eq!(d.show_content, 0);
        assert!(!render(&d).contains("show_"));
        let c = parse("show_nsfw=on\nshow_drugs=on\nshow_hate=off\nshow_violence=maybe\n");
        assert_eq!(c.show_content, SEXUAL | DRUGS);
        let text = render(&c);
        assert!(
            text.contains("show_nsfw=on\n") && text.contains("show_drugs=on\n"),
            "{text}"
        );
        assert!(
            !text.contains("show_hate") && !text.contains("show_violence"),
            "{text}"
        );
        assert_eq!(
            parse("show_violence=on\nshow_hate=on\n").show_content,
            VIOLENCE | HATE
        );
        // a later off takes it back
        assert_eq!(parse("show_nsfw=on\nshow_nsfw=off\n").show_content, 0);
    }

    #[test]
    fn holiday_emotes_first_reads_and_defaults_off() {
        assert!(!parse("tab_pos=top\n").holiday_first);
        assert!(parse("holiday_emotes_first=on\n").holiday_first);
        assert!(!parse("holiday_emotes_first=off\n").holiday_first);
        assert!(!parse("holiday_emotes_first=maybe\n").holiday_first);
    }

    #[test]
    fn tab_opens_list_reads_and_defaults_off() {
        assert!(!parse("tab_pos=top\n").tab_list);
        assert!(parse("tab_opens_list=on\n").tab_list);
        assert!(!parse("tab_opens_list=off\n").tab_list);
    }

    #[test]
    fn live_sort_is_viewers_unless_the_config_says_heat_and_only_heat_is_written() {
        assert!(!parse("").live_heat);
        assert!(parse("live_sort=heat\n").live_heat);
        assert!(!parse("live_sort=heat\nlive_sort=viewers\n").live_heat);
        assert!(!parse("live_sort=hot\n").live_heat);
        assert!(render(&parse("live_sort=heat\n")).contains("live_sort=heat\n"));
        assert!(!render(&parse("live_sort=viewers\n")).contains("live_sort"));
    }

    #[test]
    fn account_tabs_is_off_unless_the_config_says_on_and_only_the_on_is_written() {
        assert!(!parse("").account_tabs);
        assert!(parse("account_tabs=on\n").account_tabs);
        assert!(!parse("account_tabs=maybe\n").account_tabs);
        assert!(!render(&parse("")).contains("account_tabs"));
        assert!(render(&parse("account_tabs=on\n")).contains("account_tabs=on\n"));
    }

    #[test]
    fn the_ping_settings_default_read_and_ignore_nonsense() {
        use crate::alert::Bell;
        let d = parse("");
        assert_eq!(
            (d.mention_bell, d.mention_title, d.mention_notify),
            (Bell::Off, true, false),
            "no bell until someone turns it on, like twitch, 7tv and ffz"
        );
        let c = parse("mention_bell=always\nmention_title=off\nmention_notify=on\n");
        assert_eq!(
            (c.mention_bell, c.mention_title, c.mention_notify),
            (Bell::Always, false, true)
        );
        assert_eq!(parse("mention_bell=off\n").mention_bell, Bell::Off);
        assert_eq!(parse("mention_bell=away\n").mention_bell, Bell::Away);
        let junk = parse("mention_bell=loud\nmention_title=maybe\nmention_notify=sure\n");
        assert_eq!(
            (junk.mention_bell, junk.mention_title, junk.mention_notify),
            (Bell::Off, true, false)
        );
    }

    #[test]
    fn the_go_live_alert_is_on_unless_the_config_says_off_and_only_the_off_is_written() {
        assert!(
            parse("").live_alert,
            "on by default, like the site's online rows"
        );
        assert!(!parse("live_alert=off\n").live_alert);
        assert!(
            parse("live_alert=maybe\n").live_alert,
            "unknown keeps the default"
        );
        assert!(!render(&parse("")).contains("live_alert"));
        assert!(render(&parse("live_alert=off\n")).contains("live_alert=off\n"));
    }

    #[test]
    fn the_event_switches_default_to_the_shared_ones_and_only_a_word_that_differs_is_written() {
        use heatsync_core::events::Switch;
        let d = parse("");
        assert_eq!(d.events, Default::default());
        assert!(d.events.get(Switch::Online) && d.events.get(Switch::Redeem));
        assert!(!d.events.get(Switch::Offline) && d.events.get(Switch::Hype));
        assert!(!render(&d).contains("event_"), "defaults write nothing");
        let c = parse(
            "event_offline=on\nevent_raid=off\nevent_redeem=maybe\nevent_hype=off\nevent_yt_gifts=off\n",
        );
        assert!(c.events.get(Switch::Offline) && !c.events.get(Switch::Raid));
        assert!(!c.events.get(Switch::Hype) && !c.events.get(Switch::YtGifts));
        assert!(c.events.get(Switch::Redeem), "a bad word keeps the default");
        let out = render(&c);
        assert!(out.contains("event_offline=on\n") && out.contains("event_raid=off\n"));
        assert!(out.contains("event_hype=off\n") && out.contains("event_yt_gifts=off\n"));
        assert!(!out.contains("event_redeem") && !out.contains("event_online"));
        assert_eq!(parse(&out).events, c.events, "it reads back as written");
        let edited = edit_in_place("# mine\nzebra=on\n", &parse("zebra=on\nevent_raid=off\n"));
        assert_eq!(edited, "# mine\nzebra=on\nevent_raid=off\n");
    }

    #[test]
    fn the_marks_are_on_unless_the_config_says_off_and_only_the_off_is_written() {
        let d = parse("");
        assert!(d.first_glow && d.platform_tags, "on, like every other app");
        assert!(!render(&d).contains("first_glow"));
        let c = parse("first_glow=off\nplatform_tags=off\n");
        assert!(!c.first_glow && !c.platform_tags);
        let out = render(&c);
        for k in ["first_glow=off\n", "platform_tags=off\n"] {
            assert!(out.contains(k), "{k}");
        }
        assert!(
            parse("first_glow=maybe\n").first_glow,
            "unknown keeps the default"
        );
        assert_eq!(
            edit_in_place("# mine\n", &parse("first_glow=off\n")),
            "# mine\nfirst_glow=off\n"
        );
    }

    #[test]
    fn block_lines_round_trip_with_and_without_a_name() {
        let blocks = vec![
            ("aHR0cHM6Ly94".to_string(), "Kappa".to_string()),
            ("c3luY2Vk".to_string(), String::new()),
        ];
        let text = block_lines(&blocks);
        let back: Vec<_> = text
            .lines()
            .filter_map(|l| parse_block(l.strip_prefix("block=")?))
            .collect();
        assert_eq!(back, blocks);
        assert_eq!(parse_block("  "), None);
    }

    #[test]
    fn a_flag_reads_on_and_off_and_nothing_else() {
        assert_eq!(flag("on"), Some(true));
        assert_eq!(flag(" off "), Some(false));
        assert_eq!((flag("1"), flag("0")), (Some(true), Some(false)));
        // anything else is no answer: callers keep their own default
        for v in ["", "yes", "maybe"] {
            assert_eq!(flag(v), None, "{v:?}");
        }
    }

    #[test]
    fn heatsync_emotes_draw_and_are_offered_unless_the_file_says_off() {
        let d = parse("");
        assert!(
            d.heatsync_emotes && d.suggest_heatsync_emotes,
            "both on, like the site"
        );
        assert!(!render(&d).contains("heatsync_emotes"));
        let c = parse("heatsync_emotes=off\nsuggest_heatsync_emotes=off\n");
        assert!(!c.heatsync_emotes && !c.suggest_heatsync_emotes);
        let text = render(&c);
        assert!(
            text.contains("heatsync_emotes=off\n")
                && text.contains("suggest_heatsync_emotes=off\n")
        );
    }

    #[test]
    fn personal_emotes_are_on_unless_the_file_says_off() {
        assert!(parse("").personal_emotes, "on by default, like the desktop");
        assert!(!parse("personal_emotes=off\n").personal_emotes);
        assert!(parse("personal_emotes=on\n").personal_emotes);
        assert!(
            parse("personal_emotes=maybe\n").personal_emotes,
            "unclear keeps the default"
        );
        assert!(!parse("tab_pos=top\npersonal_emotes= off \nlang=de\n").personal_emotes);
    }

    #[test]
    fn whispers_and_dms_never_reach_history_on_disk() {
        assert!(private_line("/w bob hi"));
        assert!(private_line("/dm bob hi"));
        assert!(!private_line("/me waves"));
        assert!(!private_line("hello /w"));
    }

    #[test]
    fn a_fresh_install_gets_the_feed_tab_once() {
        use heatsync_core::TabKind::*;
        let mut c = parse("");
        assert!(c.special.is_empty() && !c.feed_seeded);
        c.seed_feed();
        assert_eq!(c.special, vec![Feed]);
        assert!(c.feed_seeded);
    }

    #[test]
    fn an_old_config_gets_the_feed_added_beside_its_tabs_and_keeps_them() {
        use heatsync_core::TabKind::*;
        let mut c = parse("special=whispers,mentions\nchannels=x_7\n");
        c.seed_feed();
        assert_eq!(c.special, vec![Feed, Whispers, Mentions]);
        assert_eq!(c.channels.len(), 1);
    }

    #[test]
    fn a_feed_closed_after_the_first_time_stays_closed() {
        let mut c = parse("feed_seeded=on\nchannels=x_7\n");
        c.seed_feed();
        assert!(
            c.special.is_empty(),
            "the mark says it was already given once"
        );
        // and the mark survives the file: saved, read back, still closed
        let mut back = parse(&render(&c));
        assert!(back.feed_seeded);
        back.seed_feed();
        assert!(back.special.is_empty());
    }

    #[test]
    fn a_fresh_install_gets_the_mentions_tab_once_beside_the_feed() {
        use heatsync_core::TabKind::*;
        let mut c = parse("");
        c.seed_feed();
        c.seed_mentions();
        assert_eq!(c.special, vec![Feed, Mentions]);
        assert!(c.mentions_seeded);
    }

    #[test]
    fn an_old_config_gets_mentions_added_beside_its_tabs_and_keeps_them() {
        use heatsync_core::TabKind::*;
        let mut c = parse("special=whispers\nfeed_seeded=on\nchannels=x_7\n");
        c.seed_mentions();
        assert_eq!(c.special, vec![Whispers, Mentions]);
        assert_eq!(c.channels.len(), 1);
    }

    #[test]
    fn a_mentions_tab_closed_after_the_first_time_stays_closed() {
        let mut c = parse("mentions_seeded=on\nchannels=x_7\n");
        c.seed_mentions();
        assert!(
            c.special.is_empty(),
            "the mark says it was already given once"
        );
        let mut back = parse(&render(&c));
        assert!(back.mentions_seeded);
        back.seed_mentions();
        assert!(back.special.is_empty());
    }

    #[test]
    fn a_fresh_install_gets_the_whispers_tab_once_between_the_feed_and_mentions() {
        use heatsync_core::TabKind::*;
        let mut c = parse("");
        c.seed_feed();
        c.seed_mentions();
        c.seed_whispers();
        assert_eq!(c.special, vec![Feed, Whispers, Mentions]);
        assert!(c.whispers_seeded);
    }

    #[test]
    fn an_old_config_gets_whispers_added_beside_its_tabs_and_keeps_them() {
        use heatsync_core::TabKind::*;
        let mut c =
            parse("special=feed,mentions\nfeed_seeded=on\nmentions_seeded=on\nchannels=x_7\n");
        c.seed_whispers();
        assert_eq!(c.special, vec![Feed, Whispers, Mentions]);
        assert_eq!(c.channels.len(), 1);
    }

    #[test]
    fn a_whispers_tab_closed_after_the_first_time_stays_closed() {
        let mut c = parse("whispers_seeded=on\nchannels=x_7\n");
        c.seed_whispers();
        assert!(
            c.special.is_empty(),
            "the mark says it was already given once"
        );
        let mut back = parse(&render(&c));
        assert!(back.whispers_seeded);
        back.seed_whispers();
        assert!(back.special.is_empty());
    }

    #[test]
    fn seeding_the_feed_twice_changes_nothing() {
        let mut c = parse("");
        c.seed_feed();
        let once = render(&c);
        c.seed_feed();
        assert_eq!(render(&c), once);
        assert!(once.contains("special=feed\n") && once.contains("feed_seeded=on\n"));
    }

    #[test]
    fn special_tabs_parse_sorted_deduped_and_drop_unknowns() {
        use heatsync_core::TabKind::*;
        assert_eq!(
            parse_special("feed, mentions,feed,bogus,"),
            vec![Feed, Mentions]
        );
        assert_eq!(parse_special("whispers,mentions"), vec![Whispers, Mentions]);
        assert_eq!(parse_special("whispers,feed"), vec![Feed, Whispers]);
        assert!(parse_special("").is_empty());
        assert!(parse_special("channel").is_empty());
    }

    #[test]
    fn space_typed_spec_heals_into_merge() {
        let got =
            parse_channels("kick:x_7+twitch:x_7,twitch:nl_demo1 kick:nl_demo1 yt:4tDC0sKhTnA");
        assert_eq!(
            got,
            vec![
                vec![
                    (Platform::Kick, "x_7".to_string()),
                    (Platform::Twitch, "x_7".to_string()),
                ],
                vec![
                    (Platform::Twitch, "nl_demo1".to_string()),
                    (Platform::Kick, "nl_demo1".to_string()),
                    (Platform::Youtube, "4tDC0sKhTnA".to_string()),
                ],
            ]
        );
    }

    #[test]
    fn channels_that_do_not_fit_are_counted_so_the_person_is_told() {
        assert!(!channels_cut("channels=a,b,c\n"));
        assert!(
            !channels_cut("channels=kick:,x$y\n"),
            "bad names are not 'too many'"
        );
        assert!(
            channels_cut("channels=a+b+c+d+e+f+g\n"),
            "a seventh channel in a tab"
        );
        assert!(
            !channels_cut(&format!("tab_pos=top\nchannels={}\n", tabs(50))),
            "fifty tabs all fit"
        );
        assert!(
            channels_cut(&format!("tab_pos=top\nchannels={}\n", tabs(51))),
            "a fifty-first tab"
        );
    }

    #[test]
    fn fifty_tabs_in_the_settings_all_reopen_and_a_fifty_first_is_cut_and_told() {
        let max = heatsync_core::tablegs::MAX_OPEN_TABS;
        let text = format!("channels={}\n", tabs(50));
        assert!(!channels_cut(&text));
        let got = parse(&text).channels;
        assert_eq!(got.len(), 50);
        assert_eq!(got[49], vec![(Platform::Twitch, "c49".to_string())]);
        let text = format!("channels={}\n", tabs(51));
        assert!(channels_cut(&text), "the person is told");
        let got = parse(&text).channels;
        assert_eq!(got.len(), max);
        assert_eq!(got[max - 1], vec![(Platform::Twitch, "c49".to_string())]);
        assert!(heatsync_core::i18n::tr("config.channels_cut").contains("50"));
    }

    #[test]
    fn a_block_that_could_not_be_read_back_is_not_written() {
        let out = block_lines(&[
            ("a b".into(), "x".into()),
            ("ok\nblock=evil".into(), "x".into()),
            ("good".into(), "two\nlines".into()),
            ("noname".into(), String::new()),
        ]);
        assert_eq!(out, "block=good two lines\nblock=noname \n");
    }

    const HAND: &str = "# my settings — keep out\nmention_notify=on   \nfuture_key=a=b # from a newer version\n\ntab_pos=left\n  \nstreamer=on\n#mouse=on\nblock=aaa One\n";

    fn changed(f: impl FnOnce(&mut Config)) -> String {
        let mut c = parse(HAND);
        f(&mut c);
        edit_in_place(HAND, &c)
    }

    #[test]
    fn a_setting_changes_one_line_and_everything_the_person_wrote_stays() {
        // a key that was not there is added at the end
        assert_eq!(changed(|c| c.mouse = true), format!("{HAND}mouse=on\n"));
        // a key at a new value changes in place, keeping its position
        assert_eq!(
            changed(|c| c.tab_pos = TabPos::Right),
            HAND.replace("tab_pos=left", "tab_pos=right")
        );
        // a key back at its default leaves: its line only
        assert_eq!(
            changed(|c| c.streamer = false),
            HAND.replace("streamer=on\n", "")
        );
        // nothing changed: the same bytes (a comment, odd spacing, an unknown key, a #mouse line)
        assert_eq!(changed(|_| {}), HAND);
    }

    #[test]
    fn a_value_with_an_equals_or_a_hash_round_trips() {
        let out = changed(|c| c.lang = "x=y#z w".into());
        assert!(out.ends_with("lang=x=y#z w\n"), "{out:?}");
        assert!(out.starts_with("# my settings"));
        assert_eq!(parse(&out).lang, "x=y#z w");
        let back = edit_in_place(&out, &parse(HAND));
        assert!(!back.contains("lang="), "back at auto: the line goes");
    }

    #[test]
    fn a_crlf_file_stays_crlf_and_a_missing_last_newline_is_mended_only_to_add() {
        let crlf = "# c\r\ntab_pos=left\r\nzebra=on\r\n";
        let mut c = parse(crlf);
        c.tab_pos = TabPos::Bottom;
        c.mouse = true;
        let out = edit_in_place(crlf, &c);
        assert_eq!(out, "# c\r\ntab_pos=bottom\r\nzebra=on\r\nmouse=on\r\n");
        let bare = "tab_pos=left\nzebra=on";
        let mut c = parse(bare);
        assert_eq!(
            edit_in_place(bare, &c),
            bare,
            "unchanged: not even a newline added"
        );
        c.mouse = true;
        assert_eq!(
            edit_in_place(bare, &c),
            "tab_pos=left\nzebra=on\nmouse=on\n"
        );
    }

    #[test]
    fn a_key_written_twice_is_edited_where_it_counts() {
        // the later valid one wins; a later invalid one does not count
        let two = "streamer=off\nstreamer=on\nstreamer=maybe\n";
        let mut c = parse(two);
        assert!(c.streamer);
        c.streamer = false;
        let out = edit_in_place(two, &c);
        assert!(!parse(&out).streamer);
        assert!(!out.contains("streamer=on"), "{out:?}");
        // and what is written always reads back as what was meant
        c.streamer = true;
        assert!(parse(&edit_in_place(&out, &c)).streamer);
        // a key the account pins stays written when it goes back to its default
        let pinned = "timestamps=on\n";
        let mut c = parse(pinned);
        c.timestamps = false;
        assert_eq!(edit_in_place(pinned, &c), "timestamps=off\n");
    }

    #[test]
    fn blocked_emotes_are_left_alone_until_they_change() {
        let c = parse(HAND);
        assert_eq!(edit_in_place(HAND, &c), HAND);
        let mut c = parse(HAND);
        c.blocks.push(("bbb".into(), "Two".into()));
        let out = edit_in_place(HAND, &c);
        assert!(out.starts_with("# my settings"));
        assert!(out.ends_with("block=aaa One\nblock=bbb Two\n"), "{out:?}");
        assert_eq!(parse(&out).blocks, c.blocks);
    }

    #[test]
    fn saving_edits_the_file_on_disk_in_place() {
        let d = scratch("inplace");
        let p = d.join("config");
        fs::write(&p, HAND).unwrap();
        let mut c = parse(HAND);
        c.big_lines = true;
        save_at(&p, &c);
        assert_eq!(
            fs::read_to_string(&p).unwrap(),
            format!("{HAND}big_emote_lines=on\n")
        );
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn a_hand_edited_channel_list_is_checked_and_capped() {
        // an empty name, a name no platform has, and a name with a stray bracket are dropped
        assert!(parse_channels("kick:,twitch:,x$y").is_empty());
        let one = |t: &str| (Platform::Twitch, t.to_string());
        assert_eq!(
            parse_channels("a,b$c,d"),
            vec![vec![one("a")], vec![one("d")]]
        );
        // a tab holds six channels, two of them youtube; the first typed stay
        let tab = "a+b+c+d+e+f+g+h";
        assert_eq!(parse_channels(tab)[0].len(), 6);
        let yt = "yt:@aa+yt:@bb+yt:@cc+kick:k";
        let got = &parse_channels(yt)[0];
        assert_eq!(
            got.iter().filter(|(p, _)| *p == Platform::Youtube).count(),
            2
        );
        assert_eq!(got.len(), 3, "the third youtube is out, kick is in");
        // no more tabs than a device holds open
        assert_eq!(parse_channels(&tabs(50)).len(), 50);
        assert_eq!(
            parse_channels(&tabs(51)).len(),
            heatsync_core::tablegs::MAX_OPEN_TABS
        );
    }

    #[test]
    fn a_saved_youtube_handle_stays_a_handle_and_a_bare_one_gets_its_at() {
        let got = parse_channels("yt:@me_own,twitch:x_7+yt:me_own2 yt:4tDC0sKhTnA");
        let yt = |n: &str| (Platform::Youtube, n.to_string());
        assert_eq!(got[0], vec![yt("@me_own")]);
        assert_eq!(got[1][1], yt("@me_own2"));
        assert_eq!(got[1][2], yt("4tDC0sKhTnA"));
    }

    #[test]
    fn a_saved_bare_youtube_name_of_video_id_length_is_the_channel() {
        // `nl_demo1+yt:examplename`: 11 characters, a handle, not a video
        let got = parse_channels("twitch:nl_demo1+yt:examplename");
        assert_eq!(
            got[0],
            vec![
                (Platform::Twitch, "nl_demo1".to_string()),
                (Platform::Youtube, "@examplename".to_string())
            ]
        );
    }

    #[test]
    fn legs_off_is_read_checked_and_written_back() {
        assert!(parse("").legs_off.is_empty());
        assert!(!render(&parse("")).contains("legs_off"));
        let c = parse("legs_off=Kick:Amy>twitch, nope:x>kick,twitch:a>nope,twitch:a b>kick,kick:amy>twitch,twitch:z>youtube\n");
        assert_eq!(c.legs_off, ["kick:amy>twitch", "twitch:z>youtube"]);
        assert!(render(&c).contains("legs_off=kick:amy>twitch,twitch:z>youtube\n"));
    }

    #[test]
    fn streamer_mode_and_quiet_tabs_are_read_and_a_bad_name_is_dropped() {
        let c = parse("");
        assert!(!c.streamer && c.quiet_tabs.is_empty(), "off by default");
        let c = parse(
            "streamer=on\nquiet_tabs=Twitch:Amy, kick:b+twitch:c ,nope:x,twitch:,twitch:a b,twitch:amy,\n",
        );
        assert!(c.streamer);
        assert_eq!(c.quiet_tabs, ["twitch:amy", "kick:b+twitch:c"]);
        assert!(
            !parse("streamer=maybe\n").streamer,
            "unknown keeps the default"
        );
    }
}
