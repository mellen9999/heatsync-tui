//! the settings screen's table: every option a person can set, in the order the screen lists them, how
//! each one reads from the running app and how a change reaches it. a row's key is its word in the config
//! file and after `/set`; the name the screen shows is its `label`, the same words in the same sections as
//! the desktop app and the extension.

use crate::app::App;
use heatsync_core::i18n::LOCALES;

#[derive(Clone, Copy)]
pub(super) enum Kind {
    /// `on` / `off`.
    Bool,
    /// one of these words, in this order.
    Words(&'static [&'static str]),
    /// `auto` or a shipped language code.
    Lang,
}

pub(super) struct Row {
    /// the config key: what `/set` takes and the file holds.
    pub key: &'static str,
    /// locale key: the row's name on the screen, the same words as the desktop app and the extension.
    pub label: &'static str,
    /// the index into [`SECTIONS`].
    pub section: usize,
    pub kind: Kind,
    /// locale key: what it does, one line.
    pub desc: &'static str,
    /// locale key: a second line of detail (applies next start...), if the row needs one.
    pub note: Option<&'static str>,
}

/// locale keys of the section headers: the page, then the section, as the desktop app groups them.
pub(super) const SECTIONS: [(&str, &str); 20] = [
    ("settings.cat_display", "settings.sec_theme"),
    ("settings.cat_display", "settings.sec_chat_messages"),
    ("settings.cat_display", "settings.sec_cosmetics"),
    ("settings.cat_display", "settings.sec_layout"),
    ("settings.cat_chat", "settings.sec_input"),
    ("settings.cat_chat", "settings.sec_messages"),
    ("settings.cat_notifications", "settings.sec_mentioned"),
    ("settings.cat_notifications", "settings.sec_away"),
    ("settings.cat_notifications", "settings.sec_streamer"),
    ("settings.cat_notifications", "settings.sec_events"),
    ("settings.cat_notifications", "settings.sec_inline"),
    ("settings.cat_notifications", "settings.sec_alerts"),
    ("settings.cat_mod", "settings.sec_mod_toolbar"),
    ("settings.cat_filters", "settings.sec_messages"),
    ("settings.cat_filters", "settings.sec_people"),
    ("settings.cat_filters", "settings.sec_content"),
    ("settings.cat_system", "settings.sec_updates"),
    ("settings.cat_system", "settings.sec_privacy"),
    ("settings.cat_system", "settings.sec_tabs"),
    ("settings.cat_system", "settings.sec_language"),
];

const fn row(
    key: &'static str,
    label: &'static str,
    section: usize,
    kind: Kind,
    desc: &'static str,
    note: Option<&'static str>,
) -> Row {
    Row {
        key,
        label,
        section,
        kind,
        desc,
        note,
    }
}

const NEXT: Option<&str> = Some("settings.n_next");

/// the name the screen and the toasts show for a row: its key, bar the one row whose key is not what it is
/// called. the time row's key stays `clock` inside (the stored keys are `timestamps`, `timestamp_format`
/// and `timestamp_seconds`, so a row keyed `timestamps` would read as the bool), and `/set clock` stays.
pub(super) fn shown_name(key: &str) -> &str {
    match key {
        "clock" => "timestamps",
        k => k,
    }
}

/// the words of the `clock` row: no stamp, or the 24h or 12h one, with or without seconds.
pub(super) const CLOCK: [&str; 5] = ["off", "24h", "24h+seconds", "12h", "12h+seconds"];

/// the words of the `community_mutes` row: off, or on with how many people must have muted a name.
/// the numbers are `config::CROWD_WORDS`, the words the threshold's own file line takes.
pub(super) const CROWD: [&str; 6] = ["off", "10", "25", "50", "100", "250"];

/// the five youtube paid-event switches the one `event_yt` row sets (one handler reads them, core's youtube.rs).
const YT: [&str; 5] = [
    "event_yt_superchat",
    "event_yt_supersticker",
    "event_yt_membership",
    "event_yt_milestone",
    "event_yt_gifts",
];

/// every setting, grouped. the order inside a group is the order on screen.
pub(super) const ROWS: &[Row] = &[
    row(
        "console_palette",
        "settings.l_console_palette",
        0,
        Kind::Bool,
        "settings.d_console_palette",
        None,
    ),
    row(
        "first_glow",
        "settings.l_first_glow",
        1,
        Kind::Bool,
        "settings.d_first_glow",
        None,
    ),
    row(
        "clock",
        "settings.l_clock",
        1,
        Kind::Words(&CLOCK),
        "settings.d_clock",
        None,
    ),
    row(
        "zebra",
        "settings.l_zebra",
        1,
        Kind::Bool,
        "settings.d_zebra",
        None,
    ),
    row(
        "readable",
        "settings.l_readable",
        1,
        Kind::Bool,
        "settings.d_readable",
        None,
    ),
    row(
        "platform_tags",
        "settings.l_platform_tags",
        1,
        Kind::Bool,
        "settings.d_platform_tags",
        None,
    ),
    row(
        "big_emote_lines",
        "settings.l_big_emote_lines",
        1,
        Kind::Bool,
        "settings.d_big_emote_lines",
        None,
    ),
    row(
        "emoji_size",
        "settings.l_emoji_size",
        1,
        Kind::Words(&["2x", "1x"]),
        "settings.d_emoji_size",
        None,
    ),
    row(
        "badges",
        "settings.l_badges",
        1,
        Kind::Words(&["pictures", "letters"]),
        "settings.d_badges",
        None,
    ),
    row(
        "emotes",
        "settings.l_emotes",
        1,
        Kind::Words(&["pictures", "names"]),
        "settings.d_emotes",
        NEXT,
    ),
    row(
        "seventv_paints",
        "settings.l_seventv_paints",
        2,
        Kind::Bool,
        "settings.d_seventv_paints",
        None,
    ),
    row(
        "heatsync_emotes",
        "settings.l_heatsync_emotes",
        2,
        Kind::Bool,
        "settings.d_heatsync_emotes",
        None,
    ),
    row(
        "personal_emotes",
        "settings.l_personal_emotes",
        2,
        Kind::Bool,
        "settings.d_personal_emotes",
        None,
    ),
    row(
        "third_party_badges",
        "settings.l_third_party_badges",
        2,
        Kind::Bool,
        "settings.d_third_party_badges",
        None,
    ),
    row(
        "sub_flair",
        "settings.l_sub_flair",
        2,
        Kind::Bool,
        "settings.d_sub_flair",
        None,
    ),
    row(
        "heat_bars",
        "settings.l_heat_bars",
        2,
        Kind::Bool,
        "settings.d_heat_bars",
        Some("settings.n_heat_bars"),
    ),
    row(
        "animate_emotes",
        "settings.l_animate_emotes",
        2,
        Kind::Bool,
        "settings.d_animate_emotes",
        None,
    ),
    row(
        "animate_paints",
        "settings.l_animate_paints",
        2,
        Kind::Bool,
        "settings.d_animate_paints",
        None,
    ),
    row(
        "pronouns",
        "settings.l_pronouns",
        2,
        Kind::Bool,
        "settings.d_pronouns",
        None,
    ),
    row(
        "tab_pos",
        "settings.l_tab_pos",
        3,
        Kind::Words(&["top", "right", "bottom", "left"]),
        "settings.d_tab_pos",
        None,
    ),
    row(
        "tab_counter",
        "settings.l_tab_counter",
        3,
        Kind::Words(&["off", "unread", "heat"]),
        "settings.d_tab_counter",
        None,
    ),
    row(
        "live_sort",
        "settings.l_live_sort",
        3,
        Kind::Words(&crate::config::LIVE_SORTS),
        "settings.d_live_sort",
        None,
    ),
    row(
        "suggest_heatsync_emotes",
        "settings.l_suggest_heatsync_emotes",
        4,
        Kind::Bool,
        "settings.d_suggest_heatsync_emotes",
        None,
    ),
    row(
        "case_insensitive_emotes",
        "settings.l_case_insensitive_emotes",
        4,
        Kind::Bool,
        "settings.d_case_insensitive_emotes",
        None,
    ),
    row(
        "holiday_emotes_first",
        "settings.l_holiday_emotes_first",
        4,
        Kind::Bool,
        "settings.d_holiday_emotes_first",
        Some("settings.n_holiday_emotes_first"),
    ),
    row(
        "colon_list",
        "settings.l_colon_list",
        4,
        Kind::Words(&["emotes", "emoji", "emoji_only"]),
        "settings.d_colon_list",
        None,
    ),
    row(
        "tab_opens_list",
        "settings.l_tab_opens_list",
        4,
        Kind::Bool,
        "settings.d_tab_opens_list",
        None,
    ),
    row(
        "emote_search",
        "settings.l_emote_search",
        4,
        Kind::Words(&["off", "tab", "typing"]),
        "settings.d_emote_search",
        Some("settings.n_emote_search"),
    ),
    row(
        "share_emotes",
        "settings.l_share_emotes",
        4,
        Kind::Bool,
        "settings.d_share_emotes",
        Some("settings.n_share_emotes"),
    ),
    row(
        "link_previews",
        "settings.l_link_previews",
        5,
        Kind::Bool,
        "settings.d_link_previews",
        Some("settings.n_link_previews"),
    ),
    row(
        "dim_timeouts",
        "settings.l_dim_timeouts",
        5,
        Kind::Bool,
        "settings.d_dim_timeouts",
        None,
    ),
    row(
        "collapse_timeouts",
        "settings.l_collapse_timeouts",
        5,
        Kind::Bool,
        "settings.d_collapse_timeouts",
        None,
    ),
    row(
        "mouse",
        "settings.l_mouse",
        5,
        Kind::Bool,
        "settings.d_mouse",
        None,
    ),
    row(
        "mention_notify",
        "settings.l_mention_notify",
        6,
        Kind::Bool,
        "settings.d_mention_notify",
        None,
    ),
    row(
        "mention_bell",
        "settings.l_mention_bell",
        6,
        Kind::Words(&["off", "away", "always"]),
        "settings.d_mention_bell",
        None,
    ),
    row(
        "quiet_tabs",
        "settings.l_quiet_tabs",
        6,
        Kind::Bool,
        "settings.d_quiet_tabs",
        None,
    ),
    row(
        "mention_title",
        "settings.l_mention_title",
        7,
        Kind::Bool,
        "settings.d_mention_title",
        None,
    ),
    row(
        "streamer",
        "settings.l_streamer",
        8,
        Kind::Bool,
        "settings.d_streamer",
        None,
    ),
    row(
        "event_online",
        "settings.l_event_online",
        9,
        Kind::Bool,
        "settings.d_event_online",
        None,
    ),
    row(
        "event_offline",
        "settings.l_event_offline",
        9,
        Kind::Bool,
        "settings.d_event_offline",
        None,
    ),
    row(
        "event_game",
        "settings.l_event_game",
        9,
        Kind::Bool,
        "settings.d_event_game",
        None,
    ),
    row(
        "event_raid",
        "settings.l_event_raid",
        9,
        Kind::Bool,
        "settings.d_event_raid",
        None,
    ),
    row(
        "event_sub",
        "settings.l_event_sub",
        9,
        Kind::Bool,
        "settings.d_event_sub",
        None,
    ),
    row(
        "event_redeem",
        "settings.l_event_redeem",
        9,
        Kind::Bool,
        "settings.d_event_redeem",
        None,
    ),
    row(
        "event_pred",
        "settings.l_event_pred",
        9,
        Kind::Bool,
        "settings.d_event_pred",
        None,
    ),
    row(
        "event_hype",
        "settings.l_event_hype",
        9,
        Kind::Bool,
        "settings.d_event_hype",
        None,
    ),
    row(
        "event_poll",
        "settings.l_event_poll",
        9,
        Kind::Bool,
        "settings.d_event_poll",
        None,
    ),
    row(
        "event_yt",
        "settings.l_event_yt",
        9,
        Kind::Bool,
        "settings.d_event_yt",
        None,
    ),
    row(
        "tab_event_light",
        "settings.l_tab_event_light",
        9,
        Kind::Bool,
        "settings.d_tab_event_light",
        None,
    ),
    row(
        "event_spike",
        "settings.l_event_spike",
        10,
        Kind::Bool,
        "settings.d_event_spike",
        None,
    ),
    row(
        "inline_op",
        "settings.l_inline_op",
        10,
        Kind::Bool,
        "settings.d_inline_op",
        None,
    ),
    row(
        "inline_mop",
        "settings.l_inline_mop",
        10,
        Kind::Bool,
        "settings.d_inline_mop",
        None,
    ),
    row(
        "inline_re",
        "settings.l_inline_re",
        10,
        Kind::Bool,
        "settings.d_inline_re",
        None,
    ),
    row(
        "live_alert",
        "settings.l_live_alert",
        11,
        Kind::Bool,
        "settings.d_live_alert",
        None,
    ),
    row(
        "confirm_ban",
        "settings.l_confirm_ban",
        12,
        Kind::Bool,
        "settings.d_confirm_ban",
        None,
    ),
    row(
        "hide_bots",
        "settings.l_hide_bots",
        13,
        Kind::Bool,
        "settings.d_hide_bots",
        None,
    ),
    row(
        "hide_anon_posts",
        "settings.l_hide_anon_posts",
        13,
        Kind::Bool,
        "settings.d_hide_anon_posts",
        None,
    ),
    row(
        "hide_cmds",
        "settings.l_hide_cmds",
        13,
        Kind::Bool,
        "settings.d_hide_cmds",
        None,
    ),
    row(
        "hide_dupes",
        "settings.l_hide_dupes",
        13,
        Kind::Bool,
        "settings.d_hide_dupes",
        None,
    ),
    row(
        "community_mutes",
        "settings.l_community_mutes",
        14,
        Kind::Words(&CROWD),
        "settings.d_community_mutes",
        Some("settings.n_community_mutes"),
    ),
    row(
        "show_nsfw",
        "settings.l_show_nsfw",
        15,
        Kind::Bool,
        "settings.d_show_nsfw",
        Some("settings.n_content"),
    ),
    row(
        "show_violence",
        "settings.l_show_violence",
        15,
        Kind::Bool,
        "settings.d_show_violence",
        Some("settings.n_content"),
    ),
    row(
        "show_drugs",
        "settings.l_show_drugs",
        15,
        Kind::Bool,
        "settings.d_show_drugs",
        Some("settings.n_content"),
    ),
    row(
        "show_hate",
        "settings.l_show_hate",
        15,
        Kind::Bool,
        "settings.d_show_hate",
        Some("settings.n_content"),
    ),
    row(
        "update_check",
        "settings.l_update_check",
        16,
        Kind::Bool,
        "settings.d_update_check",
        Some("settings.n_update"),
    ),
    row(
        "chat_logs",
        "settings.l_chat_logs",
        17,
        Kind::Bool,
        "settings.d_chat_logs",
        None,
    ),
    row(
        "account_tabs",
        "settings.l_account_tabs",
        18,
        Kind::Bool,
        "settings.d_account_tabs",
        Some("settings.n_account_tabs"),
    ),
    row(
        "lang",
        "settings.l_lang",
        19,
        Kind::Lang,
        "settings.d_lang",
        None,
    ),
];

/// the words a row can hold, in cycling order.
pub(super) fn words(kind: Kind) -> Vec<&'static str> {
    match kind {
        Kind::Bool => vec!["off", "on"],
        Kind::Words(w) => w.to_vec(),
        Kind::Lang => std::iter::once("auto").chain(LOCALES).collect(),
    }
}

/// the stored config keys behind a row, each with the kind of word its own file line takes. most rows are
/// their own one key; a merged row sets several (they keep their names in the file and on the wire).
pub(super) fn parts(row: &Row) -> Vec<(&'static str, Kind)> {
    match row.key {
        "event_yt" => YT.iter().map(|k| (*k, Kind::Bool)).collect(),
        "community_mutes" => vec![
            ("community_mutes", Kind::Bool),
            (
                "community_mute_threshold",
                Kind::Words(&crate::config::CROWD_WORDS),
            ),
        ],
        "emote_search" => vec![
            ("emote_search", Kind::Bool),
            ("search_while_typing", Kind::Bool),
        ],
        "clock" => vec![
            ("timestamps", Kind::Bool),
            ("timestamp_format", Kind::Words(&["24h", "12h"])),
            ("timestamp_seconds", Kind::Bool),
        ],
        _ => vec![(row.key, row.kind)],
    }
}

/// the stored keys one word of the row `key` writes, each with its own word. the saved file, the account
/// and a reset all go by these, never by the row's name.
pub(super) fn writes<'a>(key: &'a str, word: &'a str) -> Vec<(&'a str, &'a str)> {
    match key {
        "event_yt" => YT.iter().map(|k| (*k, word)).collect(),
        // off keeps the format and the seconds you chose, so turning it on again (or `t`) brings them back
        "clock" => match word {
            "24h" => vec![
                ("timestamps", "on"),
                ("timestamp_format", "24h"),
                ("timestamp_seconds", "off"),
            ],
            "24h+seconds" => vec![
                ("timestamps", "on"),
                ("timestamp_format", "24h"),
                ("timestamp_seconds", "on"),
            ],
            "12h" => vec![
                ("timestamps", "on"),
                ("timestamp_format", "12h"),
                ("timestamp_seconds", "off"),
            ],
            "12h+seconds" => vec![
                ("timestamps", "on"),
                ("timestamp_format", "12h"),
                ("timestamp_seconds", "on"),
            ],
            w => vec![("timestamps", w)],
        },
        // a number is on, at that many people; the threshold is kept when it is off
        "community_mutes" if word.parse::<u32>().is_ok() => {
            vec![
                ("community_mutes", "on"),
                ("community_mute_threshold", word),
            ]
        }
        // each word is the parent on with the child's own say; off leaves the child as it was
        "emote_search" => match word {
            "tab" => vec![("emote_search", "on"), ("search_while_typing", "off")],
            "typing" => vec![("emote_search", "on"), ("search_while_typing", "on")],
            w => vec![("emote_search", w)],
        },
        _ => vec![(key, word)],
    }
}

/// a name a merge or a cut retired: `/set` still takes it, straight onto the stored key it was. its kind.
pub(super) fn retired(key: &str) -> Option<Kind> {
    match key {
        "timestamps" | "timestamp_seconds" | "search_while_typing" => Some(Kind::Bool),
        k if YT.contains(&k) => Some(Kind::Bool),
        "timestamp_format" => Some(Kind::Words(&["24h", "12h"])),
        "community_mute_threshold" => Some(Kind::Words(&crate::config::CROWD_WORDS)),
        "color" => Some(Kind::Words(&["auto", "never", "always"])),
        _ => None,
    }
}

/// a retired name's value in the running app, as its config word.
pub(super) fn retired_current(app: &App, key: &str) -> String {
    match key {
        "color" => crate::colour::setting().as_str().into(),
        k => stored_current(app, k),
    }
}

/// put a retired name's word into the running app. the caller saves.
pub(super) fn retired_apply(app: &mut App, key: &str, word: &str) {
    match key {
        "color" => {
            if let Some(w) = crate::colour::When::parse(word) {
                crate::colour::set_setting(w);
            }
        }
        k => stored_apply(app, k, word),
    }
}

/// the stored key a row's account mark and sync badge are read from, with its word now.
pub(super) fn lead(app: &App, row: &Row) -> (&'static str, String) {
    let key = parts(row)[0].0;
    (key, stored_current(app, key))
}

/// does the config file's value `v` mean something for a line of this kind? the same words the file reader takes.
pub(super) fn accepts(kind: Kind, v: &str) -> bool {
    let v = v.trim();
    match kind {
        Kind::Bool => crate::config::flag(v).is_some(),
        Kind::Words(w) => w.contains(&v),
        Kind::Lang => v == "auto" || LOCALES.contains(&v),
    }
}

/// the rows with a line in `text` that holds a value this version does not take, with that value (a merged
/// row looks at each of its keys). such a key keeps the default for the run.
pub(super) fn bad_in(text: &str) -> Vec<(&'static str, String)> {
    ROWS.iter()
        .filter_map(|r| {
            parts(r).into_iter().find_map(|(key, kind)| {
                let v = text
                    .lines()
                    .filter_map(|l| l.split_once('='))
                    .rfind(|(k, _)| k.trim() == key)?
                    .1
                    .trim();
                (!accepts(kind, v)).then(|| (r.key, v.to_string()))
            })
        })
        .collect()
}

fn onoff(on: bool) -> String {
    if on { "on" } else { "off" }.into()
}

/// the row's value in the running app, as its word.
pub(super) fn current(app: &App, key: &str) -> String {
    match key {
        // one word when all five agree; "mixed" when a config file set some apart
        "event_yt" => {
            let on = YT.iter().filter(|k| stored_current(app, k) == "on").count();
            let word = match on {
                0 => "off",
                n if n == YT.len() => "on",
                _ => "mixed",
            };
            word.into()
        }
        // off, or the number of people it takes: the threshold only counts while the switch is on
        "community_mutes" => {
            if app.crowd.on {
                app.crowd.threshold.to_string()
            } else {
                "off".into()
            }
        }
        // off, or tab, or tab and the word you pause on
        "emote_search" => {
            let word = match (app.found.on, app.found.typing) {
                (false, _) => "off",
                (true, false) => "tab",
                (true, true) => "typing",
            };
            word.into()
        }
        "clock" => {
            let word = match (app.stamps, app.twelve, app.stamp_seconds) {
                (false, ..) => "off",
                (_, false, false) => "24h",
                (_, false, true) => "24h+seconds",
                (_, true, false) => "12h",
                (_, true, true) => "12h+seconds",
            };
            word.into()
        }
        _ => stored_current(app, key),
    }
}

/// a stored key's value in the running app, as its config word.
pub(super) fn stored_current(app: &App, key: &str) -> String {
    match key {
        "timestamps" => onoff(app.stamps),
        "timestamp_format" => if app.twelve { "12h" } else { "24h" }.into(),
        "timestamp_seconds" => onoff(app.stamp_seconds),
        "big_emote_lines" => onoff(app.big_lines),
        "zebra" => onoff(app.zebra),
        "readable" => onoff(crate::palette::readable()),
        "console_palette" => onoff(crate::conpal::wanted()),
        "badges" => if app.badges.on() {
            "pictures"
        } else {
            "letters"
        }
        .into(),
        "emotes" => if crate::emote::switch::names_only() {
            "names"
        } else {
            "pictures"
        }
        .into(),
        "animate_emotes" => onoff(!crate::emote::switch::still()),
        "animate_paints" => onoff(!crate::paintclock::off()),
        "personal_emotes" => onoff(app.personal.on()),
        "holiday_emotes_first" => onoff(app.holiday_first),
        "case_insensitive_emotes" => onoff(heatsync_core::emote::fold_on()),
        "heatsync_emotes" => onoff(heatsync_core::emote::inventory_on()),
        "suggest_heatsync_emotes" => onoff(app.suggest_mine),
        k if crate::config::content_bit(k).is_some() => onoff(
            crate::config::content_bit(k).is_some_and(|b| heatsync_core::cw::shown() & b != 0),
        ),
        "collapse_timeouts" => onoff(app.collapse_timeouts),
        "tab_event_light" => onoff(app.event_light),
        k if app.inline.get(k).is_some() => onoff(app.inline.get(k) == Some(true)),
        "dim_timeouts" => onoff(app.marks.dim),
        "first_glow" => onoff(app.marks.first),
        "platform_tags" => onoff(app.marks.platform),
        "heat_bars" => onoff(app.marks.badge),
        "share_emotes" => onoff(app.share_emotes),
        "emote_search" => onoff(app.found.on),
        "search_while_typing" => onoff(app.found.typing),
        "confirm_ban" => onoff(app.confirm_ban),
        "link_previews" => onoff(app.previews.on),
        "pronouns" => onoff(app.show.pronouns),
        "seventv_paints" => onoff(app.show.seventv),
        "sub_flair" => onoff(app.badges.extra.flair_on()),
        "third_party_badges" => onoff(app.badges.extra.third_on()),
        "hide_bots" => onoff(app.filters.bots),
        "hide_anon_posts" => onoff(app.filters.anon),
        "community_mutes" => onoff(app.crowd.on),
        "community_mute_threshold" => app.crowd.threshold.to_string(),
        "live_sort" => crate::config::LIVE_SORTS[app.live_heat as usize].into(),
        "chat_logs" => onoff(app.chatlog.on()),
        "hide_cmds" => onoff(app.filters.cmds),
        "hide_dupes" => onoff(app.filters.dupes),
        "tab_pos" => app.tab_pos.as_str().into(),
        "tab_counter" => app.tab_counter.as_str().into(),
        "colon_list" => app.colon_order.word().into(),
        "emoji_size" => if app.emoji_small { "1x" } else { "2x" }.into(),
        "tab_opens_list" => onoff(app.tab_list),
        "quiet_tabs" => onoff(
            app.channels
                .get(app.focus)
                .and_then(crate::quiet::key_of)
                .is_some_and(|k| app.alerts.quiet.contains(&k)),
        ),
        "mention_bell" => app.alerts.bell.as_str().into(),
        "mention_title" => onoff(app.alerts.title),
        "mention_notify" => onoff(app.alerts.notify),
        "account_tabs" => onoff(app.special.tabs.on),
        "live_alert" => onoff(app.alerts.live),
        "streamer" => onoff(app.alerts.streamer),
        "mouse" => onoff(app.mouse_pref),
        "lang" => crate::lang::setting(),
        "update_check" => onoff(app.update.on),
        _ => event_switch(key).map_or_else(String::new, |sw| onoff(app.events.get(sw))),
    }
}

/// the word `step` places after `cur` (or before, when negative). `wrap`: past the last word is the
/// first (the enter key); else it stops at the ends (h and l). a word the row does not know (a bad file
/// value) starts from the first word going forward and the last going back.
pub(super) fn step(kind: Kind, cur: &str, step: isize, wrap: bool) -> &'static str {
    let w = words(kind);
    let n = w.len() as isize;
    let at = w.iter().position(|x| *x == cur).map(|i| i as isize);
    let to = match at {
        Some(i) if wrap => (i + step).rem_euclid(n),
        Some(i) => (i + step).clamp(0, n - 1),
        None if step < 0 => n - 1,
        None => 0,
    };
    w[to as usize]
}

/// the stream-event switch a row named `event_<word>` holds.
fn event_switch(key: &str) -> Option<heatsync_core::events::Switch> {
    key.strip_prefix("event_")
        .and_then(heatsync_core::events::Switch::parse)
}

/// put `word` into the running app, on every stored key it writes. the caller saves.
pub(super) fn apply(app: &mut App, key: &str, word: &str) {
    for (k, w) in writes(key, word) {
        stored_apply(app, k, w);
    }
}

/// put `word` into the running app on one stored key.
fn stored_apply(app: &mut App, key: &str, word: &str) {
    let on = word == "on";
    match key {
        "timestamps" => app.stamps = on,
        "timestamp_format" => app.twelve = word == "12h",
        "timestamp_seconds" => app.stamp_seconds = on,
        "big_emote_lines" => app.big_lines = on,
        "zebra" => app.zebra = on,
        "readable" => crate::palette::set_readable(on),
        "console_palette" => crate::conpal::set(on),
        "badges" => app.badges.set_on(word == "pictures"),
        "emotes" => crate::emote::switch::set_names(word == "names"),
        "animate_emotes" => crate::emote::switch::set_still(!on),
        "animate_paints" => crate::paintclock::set_off(!on),
        "personal_emotes" => app.personal.set_on(on),
        "holiday_emotes_first" => app.holiday_first = on,
        "case_insensitive_emotes" => heatsync_core::emote::set_fold(on),
        "heatsync_emotes" => heatsync_core::emote::set_inventory(on),
        "suggest_heatsync_emotes" => app.suggest_mine = on,
        k if crate::config::content_bit(k).is_some() => {
            let bit = crate::config::content_bit(k).unwrap_or(0);
            let shown = heatsync_core::cw::shown();
            // the one gate: an on without this device's 18+ yes is held back (adult.rs)
            crate::adult::show(if on { shown | bit } else { shown & !bit });
            // the rooms already open hold their flagged emotes as words: read them again
            crate::emotesync::manual(app);
        }
        "collapse_timeouts" => app.collapse_timeouts = on,
        "tab_event_light" => app.event_light = on,
        k if app.inline.set(k, on) => {}
        "dim_timeouts" => app.marks.dim = on,
        "first_glow" => app.marks.first = on,
        "platform_tags" => app.marks.platform = on,
        "heat_bars" => app.marks.badge = on,
        "share_emotes" => app.share_emotes = on,
        "emote_search" => app.found.on = on,
        "search_while_typing" => app.found.typing = on,
        "confirm_ban" => app.confirm_ban = on,
        "community_mutes" => crate::crowd::set(app, on),
        "community_mute_threshold" => {
            crate::crowd::set_threshold(app, word.parse().unwrap_or(app.crowd.threshold))
        }
        "link_previews" => app.previews.on = on,
        "pronouns" => app.show.pronouns = on,
        "seventv_paints" => app.show.seventv = on,
        "sub_flair" => app.badges.extra.set_flair(on),
        "third_party_badges" => app.badges.extra.set_third(on),
        "chat_logs" => app.chatlog.set(on),
        "live_sort" => {
            app.live_heat = word == "heat";
            // the list kept from the other order is not this order
            app.pick_cache.stale();
        }
        "hide_bots" | "hide_cmds" | "hide_dupes" | "hide_anon_posts" => {
            match key {
                "hide_bots" => app.filters.bots = on,
                "hide_anon_posts" => app.filters.anon = on,
                "hide_cmds" => app.filters.cmds = on,
                _ => app.filters.dupes = on,
            }
            crate::filters::refilter(app);
        }
        "tab_pos" => {
            if let Some(p) = crate::config::TabPos::parse(word) {
                app.tab_pos = p;
            }
        }
        "tab_counter" => {
            if let Some(c) = crate::tablabel::Counter::parse(word) {
                app.tab_counter = c;
            }
        }
        "colon_list" => {
            if let Some(o) = heatsync_core::complete::ColonOrder::parse(word) {
                app.colon_order = o;
            }
        }
        "emoji_size" => app.emoji_small = word == "1x",
        "tab_opens_list" => app.tab_list = on,
        "mention_bell" => {
            if let Some(b) = crate::alert::Bell::parse(word) {
                app.alerts.bell = b;
            }
        }
        "mention_title" => app.alerts.set_title_on(on),
        "mention_notify" => app.alerts.notify = on,
        "account_tabs" => app.special.tabs.on = on,
        "live_alert" => app.alerts.live = on,
        "streamer" => app.alerts.streamer = on,
        "mouse" => {
            app.mouse_pref = on;
            crate::mouse::follow(app, &crate::mouse::term_name());
        }
        "lang" => crate::lang::apply(word),
        "update_check" => app.update.on = on,
        _ => {
            if let Some(sw) = event_switch(key) {
                app.events.set(sw, on);
            }
        }
    }
}
