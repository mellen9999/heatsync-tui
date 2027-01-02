//! the account's synced settings (`GET /api/cli/settings`; a switch changed on the `s` screen goes back up by
//! `acctwrite`), read at start and when the account says one moved. only the ones the terminal has an equal of are taken (`MAP`); the rest of the blob is none of
//! its business. the config file stays the terminal's own word: a key written there (or toggled here
//! since the account answered) is this machine's call and the account never moves it. a key the file
//! does not mention follows the account, and the account's value is never written into the file.

use crate::app::App;
use crate::config::Config;
use serde_json::Value;
use std::collections::HashMap;

/// (the terminal's config key, the site's settings key).
pub(crate) const MAP: &[(&str, &str)] = &[
    ("timestamps", "chatTimestamps"),
    ("timestamp_format", "timestampFormat"),
    ("badges", "textBadges"),
    ("tab_counter", "tabCounter"),
    ("colon_list", "colonListOrder"),
    ("big_emote_lines", "bigEmoteLinesOptIn"),
    ("zebra", "alternatingLines"),
    ("hide_bots", "hideBots"),
    ("hide_cmds", "hideCommands"),
    ("hide_dupes", "hideDuplicates"),
    ("personal_emotes", "personalEmotes"),
    ("heatsync_emotes", "renderInventoryEmotes"),
    ("suggest_heatsync_emotes", "suggestInventoryEmotes"),
    ("tab_opens_list", "tabOpensEmoteList"),
    ("holiday_emotes_first", "holidayEmotesFirst"),
    ("first_glow", "firstChatterGlow"),
    ("platform_tags", "platformBadges"),
    ("heat_bars", "heatBars"),
    ("mention_title", "mentionTitleFlash"),
    ("tab_event_light", "streamEventTabHighlight"),
    ("tab_pos", "tabPosition"),
    // what the terminal does with the account's other switches: a ban asks first, a link shows its title,
    // an emote plays, a card names pronouns, a 7tv paint colours a name, the emote list shows only what works here
    ("confirm_ban", "confirmBan"),
    ("link_previews", "linkPreviewsEnabled"),
    ("animate_emotes", "animateEmotes"),
    ("animate_paints", "animatePaints"),
    ("pronouns", "hs_show_pronouns"),
    ("seventv_paints", "sevenTvPaints"),
    ("sub_flair", "subFlair"),
    ("third_party_badges", "thirdPartyBadges"),
    ("picker_here", "pickerRoomOnly"),
];

/// the account's list of quick ban reasons (`banReasons`, one reason a line): `banreasons` reads and writes it.
pub(crate) const REASONS: &str = "banReasons";
/// the longest the account takes that text (`maxLen` of `modBanReasons` in the shared vectors).
pub(crate) const REASONS_MAX: usize = 4096;

/// the account's list of quick ban reasons, as the terminal keeps them: one a line, a line the terminal
/// would not keep (empty, too long, a `|`) and a repeat are left out, at most nine.
pub(crate) fn reasons_of(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for r in text
        .lines()
        .map(str::trim)
        .filter(|r| crate::config::reason_ok(r))
    {
        if out.len() < crate::config::MAX_REASONS && !out.iter().any(|o| o == r) {
            out.push(r.to_string());
        }
    }
    out
}

/// the keys of [`MAP`] a terminal reads and may not change: the account refuses them from a terminal login
/// (the extension's own layout, `cli-settings.ts`).
const READ_ONLY: &[&str] = &["tab_pos"];

/// the account's key for `key` when a terminal may change it there.
pub(crate) fn writable_site_key(key: &str) -> Option<&'static str> {
    if READ_ONLY.contains(&key) {
        return None;
    }
    MAP.iter().find(|m| m.0 == key).map(|m| m.1)
}

/// the value the account holds `key` as, for a pick: a bool, or the word of a key with words. `badges` is the
/// account's `textBadges` bool (on is letters), `colon_list` spells its third word `emojiOnly`, and
/// `animate_emotes` is the account's always / hover / never (the terminal has no hover: on is always),
/// `animate_paints` its always / never.
pub(crate) fn account_value(key: &str, pick: Pick) -> Value {
    let on = pick > 0;
    match key {
        "badges" => Value::Bool(on),
        "animate_emotes" | "animate_paints" => Value::from(if on { "always" } else { "never" }),
        k if words_of(k).is_some() => {
            Value::from(word_of(k, pick).replace("emoji_only", "emojiOnly"))
        }
        _ => Value::Bool(on),
    }
}

/// the account's own name for the stream-event switches: one map of the contract's option names to on or
/// off (`hermesEvents`), read into the `event_<word>` keys of `heatsync_core::events::TABLE`.
pub(crate) const EVENTS: &str = "hermesEvents";

/// the account's map of inline rows (`inlineNotifs`): the terminal reads its `op`, `mop` and `re`
/// options into `inline_op`, `inline_mop` and `inline_re`, and its `moment` into `event_spike`. its old `dm` is ignored.
pub(crate) const INLINE: &str = "inlineNotifs";

/// the account's name for the filter rules (the site's, the extension's and the desktop app's one list,
/// kept as text): `rulesync` is what reads and writes it.
pub(crate) const RULES: &str = "chatFilterRules";

/// the config key `k` if the account carries it: a key of [`MAP`] or a stream-event switch the account has
/// an option for (`spike` is the inline map's `moment`).
pub(crate) fn synced_key(k: &str) -> Option<&'static str> {
    MAP.iter()
        .find(|m| m.0 == k)
        .map(|m| m.0)
        .or_else(|| {
            heatsync_core::events::Switch::of_key(k)
                .filter(|sw| sw.option().or(sw.inline_option()).is_some())
                .map(|sw| sw.key())
        })
        .or_else(|| {
            crate::inline::KEYS
                .iter()
                .find(|(key, _)| *key == k)
                .map(|(key, _)| *key)
        })
}

/// does a `site-settings:patch` naming `site_key` change something the terminal reads?
pub(crate) fn reads_site_key(site_key: &str) -> bool {
    site_key == EVENTS
        || site_key == RULES
        || site_key == REASONS
        || site_key == heatsync_core::followevents::CHANNELS_KEY
        || site_key == heatsync_core::favorites::KEY
        || site_key == INLINE
        || MAP.iter().any(|m| m.1 == site_key)
}

/// a setting's value as the account and the file hold it: bool keys 0 off, 1 on; a key with words, the
/// place of its word in [`WORDS`] (`timestamp_format` 0 is 24h, 1 is 12h; `badges` 0 is pictures, 1 is
/// letters, the site's `textBadges`).
pub(crate) type Pick = u8;

/// the keys that are not on or off, and their words in order (the first is what the key starts as).
const WORDS: &[(&str, &[&str])] = &[
    ("timestamp_format", &["24h", "12h"]),
    ("badges", &["pictures", "letters"]),
    ("tab_counter", &["off", "unread", "heat"]),
    ("colon_list", &["emotes", "emoji", "emoji_only"]),
    ("tab_pos", &["top", "right", "bottom", "left"]),
];

fn words_of(key: &str) -> Option<&'static [&'static str]> {
    WORDS.iter().find(|w| w.0 == key).map(|w| w.1)
}

/// the pick a word means for `key` (on / off words for a bool key); `None` = not a word it takes.
pub(crate) fn pick_of(key: &str, word: &str) -> Option<Pick> {
    match words_of(key) {
        Some(w) => w.iter().position(|x| *x == word.trim()).map(|i| i as Pick),
        None => crate::config::flag(word).map(Pick::from),
    }
}

/// the word a pick is written as in the file.
pub(crate) fn word_of(key: &str, pick: Pick) -> &'static str {
    match words_of(key) {
        Some(w) => w.get(usize::from(pick)).copied().unwrap_or(w[0]),
        None if pick > 0 => "on",
        None => "off",
    }
}

/// what the terminal is when the file says nothing (the key's default).
pub(crate) fn default_of(key: &str) -> Pick {
    if let Some(sw) = heatsync_core::events::Switch::of_key(key) {
        return Pick::from(sw.default_on());
    }
    Pick::from(matches!(
        key,
        // the second of its three words: emoji first
        "colon_list"
            | "personal_emotes"
            | "heatsync_emotes"
            | "suggest_heatsync_emotes"
            | "first_glow"
            | "platform_tags"
            | "heat_bars"
            | "link_previews"
            | "mention_title"
            | "tab_event_light"
            | "confirm_ban"
            | "animate_emotes"
            | "animate_paints"
            | "pronouns"
            | "seventv_paints"
            | "sub_flair"
            | "third_party_badges"
            | "inline_op"
            | "inline_mop"
            | "inline_re"
    ))
}

/// the keys a `{ settings: {...} }` answer sets, as a pick per config key. a missing key, or one of
/// the wrong type or an unknown word, says nothing. `timestampFormat` and `tabCounter` come as words,
/// `textBadges` as a bool (on is letters). `tabPosition` comes as a word too: the extension's own, read-only here.
pub(crate) fn read(v: &Value) -> Vec<(&'static str, Pick)> {
    let Some(s) = v.get("settings").and_then(Value::as_object) else {
        return Vec::new();
    };
    let events = s.get(EVENTS).and_then(Value::as_object);
    MAP.iter()
        .filter_map(|(key, site)| {
            let pick = match (*key, s.get(*site)?) {
                ("badges", Value::Bool(b)) => Pick::from(*b),
                // the account's three words for an emote's motion: the terminal plays or holds still, so
                // hover (which it has no pointer for) plays
                ("animate_emotes", Value::String(w)) => match w.as_str() {
                    "always" | "hover" => 1,
                    "never" => 0,
                    _ => return None,
                },
                // a paint's motion has two words only: `hover` there means freezing the name on a hover,
                // which a terminal has no pointer for
                ("animate_paints", Value::String(w)) => match w.as_str() {
                    "always" => 1,
                    "never" => 0,
                    _ => return None,
                },
                // the account spells the third word `emojiOnly`, the file `emoji_only`
                ("colon_list", Value::String(w)) => {
                    pick_of("colon_list", &w.replace("emojiOnly", "emoji_only"))?
                }
                (k, Value::String(w)) if words_of(k).is_some() => pick_of(k, w)?,
                (k, Value::Bool(b)) if words_of(k).is_none() => Pick::from(*b),
                _ => return None,
            };
            Some((*key, pick))
        })
        // the stream-event map: any subset, each option a bool; one that is missing or not a bool says
        // nothing (the contract's default stands)
        .chain(events.into_iter().flat_map(|m| {
            heatsync_core::events::ALL
                .into_iter()
                .filter_map(|sw| match m.get(sw.option()?)? {
                    Value::Bool(b) => Some((sw.key(), Pick::from(*b))),
                    _ => None,
                })
        }))
        // the inline-rows map: its op, mop, re and dm options are the terminal's (one that is missing or not
        // a bool says nothing: the contract's default stands)
        .chain(crate::inline::KEYS.into_iter().filter_map(|(key, option)| {
            match s.get(INLINE)?.get(option)? {
                Value::Bool(b) => Some((key, Pick::from(*b))),
                _ => None,
            }
        }))
        // the same map's `moment` is the heat-spike row's switch
        .chain(heatsync_core::events::ALL.into_iter().filter_map(|sw| {
            match s.get(INLINE)?.get(sw.inline_option()?)? {
                Value::Bool(b) => Some((sw.key(), Pick::from(*b))),
                _ => None,
            }
        }))
        .collect()
}

#[derive(Default)]
pub(crate) struct State {
    /// config keys the file names: this machine's call, the account never moves them.
    pub(crate) pinned: Vec<String>,
    /// what the account set this run, by config key.
    applied: HashMap<&'static str, Pick>,
    /// the filter rules text the account held when it last said (none yet: its first word is still to come).
    pub(crate) rules_seen: Option<String>,
    /// the ban reasons text the account held when it last said (none yet: its first word is still to come).
    pub(crate) reasons_seen: Option<String>,
}

/// where a setting stands against the account, for the settings screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mark {
    /// not a setting the account carries, or the account has said nothing about it.
    None,
    /// its value is the account's.
    Synced,
    /// this machine's own call: the account never moves it.
    Local,
}

impl State {
    /// `key` holds `pick` now. `paired`: a heatsync login is here, so a word the file pins is a real
    /// choice against the account's.
    pub(crate) fn mark(&self, key: &str, pick: Pick, paired: bool) -> Mark {
        if synced_key(key).is_none() {
            return Mark::None;
        }
        let from_file = self.pinned.iter().any(|p| p == key);
        match self.applied.get(key) {
            Some(&acct) if !from_file && pick == acct => Mark::Synced,
            Some(_) => Mark::Local,
            None if from_file && paired => Mark::Local,
            None => Mark::None,
        }
    }
}

fn swap(slot: &mut bool, on: bool) -> bool {
    let moved = *slot != on;
    *slot = on;
    moved
}

/// take the account's answer in. keys the file pins are left alone.
pub(crate) fn apply(app: &mut App, set: Vec<(&'static str, Pick)>) {
    let mut rejudge = false;
    for (key, pick) in set {
        let on = pick > 0;
        if app.special.acct.pinned.iter().any(|p| p == key) {
            continue;
        }
        match key {
            "timestamps" => {
                swap(&mut app.stamps, on);
            }
            "timestamp_format" => {
                swap(&mut app.twelve, on);
            }
            "big_emote_lines" => {
                swap(&mut app.big_lines, on);
            }
            "zebra" => {
                swap(&mut app.zebra, on);
            }
            "hide_bots" => rejudge |= swap(&mut app.filters.bots, on),
            "hide_cmds" => rejudge |= swap(&mut app.filters.cmds, on),
            "hide_dupes" => rejudge |= swap(&mut app.filters.dupes, on),
            "personal_emotes" => {
                if app.personal.on() != on {
                    app.personal.set_on(on);
                }
            }
            "heatsync_emotes" => heatsync_core::emote::set_inventory(on),
            "suggest_heatsync_emotes" => app.suggest_mine = on,
            "tab_opens_list" => {
                swap(&mut app.tab_list, on);
            }
            "holiday_emotes_first" => {
                swap(&mut app.holiday_first, on);
            }
            "badges" => {
                // pictures is 0: the badge switch is on for pictures
                app.badges.set_on(!on);
            }
            "tab_counter" => {
                if let Some(c) = crate::tablabel::Counter::parse(word_of(key, pick)) {
                    app.tab_counter = c;
                }
            }
            "first_glow" => {
                swap(&mut app.marks.first, on);
            }
            "platform_tags" => {
                swap(&mut app.marks.platform, on);
            }
            "heat_bars" => {
                swap(&mut app.marks.badge, on);
            }
            "colon_list" => {
                if let Some(o) = heatsync_core::complete::ColonOrder::parse(word_of(key, pick)) {
                    app.colon_order = o;
                }
            }
            "tab_pos" => {
                if let Some(p) = crate::config::TabPos::parse(word_of(key, pick)) {
                    app.tab_pos = p;
                }
            }
            "mention_title" => {
                if app.alerts.title != on {
                    app.alerts.set_title_on(on);
                }
            }
            "tab_event_light" => {
                swap(&mut app.event_light, on);
            }
            "confirm_ban" => app.confirm_ban = on,
            "link_previews" => app.previews.on = on,
            "animate_emotes" => crate::emote::switch::set_still(!on),
            "animate_paints" => crate::paintclock::set_off(!on),
            "pronouns" => app.show.pronouns = on,
            "seventv_paints" => app.show.seventv = on,
            "sub_flair" => app.badges.extra.set_flair(on),
            "third_party_badges" => app.badges.extra.set_third(on),
            "picker_here" => app.show.here = on,
            k if crate::inline::KEYS.iter().any(|(key, _)| *key == k) => {
                app.inline.set(k, on);
            }
            k => match heatsync_core::events::Switch::of_key(k) {
                Some(sw) if sw.option().or(sw.inline_option()).is_some() => app.events.set(sw, on),
                _ => continue,
            },
        }
        app.special.acct.applied.insert(key, pick);
    }
    if rejudge {
        crate::filters::refilter(app);
    }
}

/// of what the account says now, the keys it has moved since it last spoke of them (or never spoke of): a key
/// toggled on this machine since keeps its toggle until the account changes its own word.
pub(crate) fn moved(st: &State, set: Vec<(&'static str, Pick)>) -> Vec<(&'static str, Pick)> {
    set.into_iter()
        .filter(|(k, pick)| st.applied.get(k) != Some(pick))
        .collect()
}

/// what goes to disk: a key the account set and nobody here touched is not written (it keeps following
/// the account); one toggled here since is this machine's call and is written out in full, off or on;
/// one the file already pinned stays pinned.
pub(crate) fn for_disk(st: &State, cfg: &mut Config) {
    let events = heatsync_core::events::ALL
        .into_iter()
        .filter(|sw| sw.option().or(sw.inline_option()).is_some())
        .map(|sw| sw.key());
    for key in MAP
        .iter()
        .map(|m| m.0)
        .chain(events)
        .chain(crate::inline::KEYS.map(|(key, _)| key))
    {
        let Some(cur) = cfg.val(key) else { continue };
        let from_file = st.pinned.iter().any(|p| p == key);
        match st.applied.get(key) {
            Some(&acct) if !from_file => {
                if cur == acct {
                    cfg.set_val(key, default_of(key));
                } else {
                    cfg.pin(key);
                }
            }
            _ if from_file => cfg.pin(key),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_the_keys_the_terminal_has_come_out_and_wrong_types_say_nothing() {
        let v = json!({"settings": {
            "alternatingLines": true, "chatTimestamps": "yes", "timestampFormat": "12h",
            "hideBots": false, "streamerMode": true, "flame": false, "personalEmotes": false,
            "firstChatterGlow": true, "platformBadges": "no", "heatBars": false,
        }, "updated_at": null});
        assert_eq!(
            read(&v),
            vec![
                ("timestamp_format", 1),
                ("zebra", 1),
                ("hide_bots", 0),
                ("personal_emotes", 0),
                ("first_glow", 1),
                ("heat_bars", 0),
            ]
        );
        assert!(read(&json!({"error": "x"})).is_empty());
        assert!(read(&json!({"settings": {"timestampFormat": "weird"}})).is_empty());
    }

    #[test]
    fn a_word_key_comes_as_its_words_place_and_text_badges_as_a_bool() {
        let v = json!({"settings": {"tabCounter": "heat", "textBadges": true}});
        assert_eq!(read(&v), vec![("badges", 1), ("tab_counter", 2)]);
        let v = json!({"settings": {"tabCounter": "off", "textBadges": false}});
        assert_eq!(read(&v), vec![("badges", 0), ("tab_counter", 0)]);
        // a word the terminal does not know, or a bool where a word is, says nothing
        assert!(read(&json!({"settings": {"tabCounter": "most", "textBadges": "yes"}})).is_empty());
        assert!(read(&json!({"settings": {"tabCounter": true}})).is_empty());
        assert_eq!(pick_of("tab_counter", "unread"), Some(1));
        assert_eq!(word_of("tab_counter", 2), "heat");
        // the `:` list's order: the account's `emojiOnly` is the file's `emoji_only`
        for (site, pick) in [("emotes", 0), ("emoji", 1), ("emojiOnly", 2)] {
            let v = json!({"settings": {"colonListOrder": site}});
            assert_eq!(read(&v), vec![("colon_list", pick)], "{site}");
        }
        assert!(read(&json!({"settings": {"colonListOrder": "all"}})).is_empty());
        assert_eq!(word_of("colon_list", 2), "emoji_only");
        assert_eq!(word_of("badges", 1), "letters");
        assert_eq!(pick_of("zebra", "on"), Some(1));
        assert_eq!(pick_of("timestamp_format", "on"), None);
    }

    #[test]
    fn the_account_moves_the_badges_and_the_tab_number_and_the_file_can_pin_them() {
        let mut a = app();
        assert!(a.badges.on());
        apply(&mut a, vec![("badges", 1), ("tab_counter", 2)]);
        assert!(!a.badges.on());
        assert_eq!(a.tab_counter, crate::tablabel::Counter::Heat);
        apply(&mut a, vec![("colon_list", 2)]);
        assert_eq!(
            a.colon_order,
            heatsync_core::complete::ColonOrder::EmojiOnly
        );
        // what the account holds is not written to the file
        let mut c = cfg("");
        c.badge_pics = false;
        c.tab_counter = crate::tablabel::Counter::Heat;
        for_disk(&a.special.acct, &mut c);
        let text = crate::config::render(&c);
        assert!(
            !text.contains("badges=") && !text.contains("tab_counter="),
            "{text}"
        );
        // a word in the file stands against the account, and a pinned default is written out
        let mut a = app();
        a.special.acct.pinned = vec!["tab_counter".into(), "badges".into()];
        apply(&mut a, vec![("badges", 1), ("tab_counter", 2)]);
        assert!(a.badges.on(), "the file's own word stands");
        assert_eq!(a.tab_counter, crate::tablabel::Counter::Off);
        let mut c = cfg("tab_counter=off\nbadges=pictures\n");
        assert_eq!(c.pinned, ["tab_counter", "badges"]);
        let st = State {
            pinned: c.pinned.clone(),
            ..Default::default()
        };
        for_disk(&st, &mut c);
        let text = crate::config::render(&c);
        assert!(
            text.contains("tab_counter=off\n") && text.contains("badges=pictures\n"),
            "{text}"
        );
        assert!(cfg("tab_counter=most\nbadges=big\n").pinned.is_empty());
    }

    #[test]
    fn the_events_map_is_read_into_the_event_keys_any_subset_and_wrong_types_say_nothing() {
        use heatsync_core::events::Switch;
        let v = json!({"settings": {"hermesEvents": {
            "offline": true, "hype": true, "gameSwitch": false, "ytGiftMemberships": false,
            "raid": "yes", "unknownOption": true
        }}});
        assert_eq!(
            read(&v),
            vec![
                ("event_offline", 1),
                ("event_game", 0),
                ("event_hype", 1),
                ("event_yt_gifts", 0),
            ]
        );
        // not a map, or an empty one, says nothing: the contract's defaults stand
        assert!(read(&json!({"settings": {"hermesEvents": true}})).is_empty());
        assert!(read(&json!({"settings": {"hermesEvents": {}}})).is_empty());
        assert_eq!(synced_key("event_game"), Some("event_game"));
        assert_eq!(
            synced_key("event_spike"),
            Some("event_spike"),
            "spike is the inline map's moment"
        );
        assert!(reads_site_key("hermesEvents") && reads_site_key("heatBars"));
        assert!(!reads_site_key("unknownThing"));
        assert_eq!(default_of("event_hype"), 1);
        assert_eq!(default_of("event_redeem"), 1);
        assert!(Switch::of_key("event_spike").is_some());
    }

    #[test]
    fn the_account_moves_the_event_switches_unless_the_file_pins_one_and_spike_never_moves() {
        use heatsync_core::events::Switch;
        let mut a = app();
        a.special.acct.pinned = vec!["event_raid".into()];
        apply(
            &mut a,
            vec![
                ("event_offline", 1),
                ("event_raid", 0),
                ("event_yt_superchat", 0),
                ("event_spike", 0),
            ],
        );
        assert!(!a.events.get(Switch::Spike), "the account's moment is off");
        assert!(a.events.get(Switch::Offline), "the account turned it on");
        assert!(a.events.get(Switch::Raid), "the file's own word stands");
        assert!(!a.events.get(Switch::YtSuperchat));
        // what the account holds is not written to the file; a toggle made here since is
        let mut c = cfg("");
        c.events = a.events;
        for_disk(&a.special.acct, &mut c);
        let text = crate::config::render(&c);
        assert!(!text.contains("event_offline") && !text.contains("event_yt_superchat"));
        a.events.set(Switch::Offline, false);
        let mut c = cfg("");
        c.events = a.events;
        for_disk(&a.special.acct, &mut c);
        assert!(crate::config::render(&c).contains("event_offline=off\n"));
        // a word in the file is pinned and written in full, even at the default
        let c = cfg("event_hype=off\n");
        assert_eq!(c.pinned, ["event_hype"]);
        assert!(crate::config::render(&c).contains("event_hype=off\n"));
    }

    fn app() -> App {
        let mut a = crate::special::tests::app();
        a.zebra = false;
        a.twelve = false;
        a.filters = Default::default();
        a
    }

    #[test]
    fn the_account_moves_what_the_file_leaves_and_never_what_it_pins() {
        let mut a = app();
        a.special.acct.pinned = vec!["zebra".into()];
        apply(
            &mut a,
            vec![
                ("zebra", 1),
                ("timestamp_format", 1),
                ("hide_bots", 1),
                ("personal_emotes", 0),
            ],
        );
        assert!(!a.zebra, "the file's own word stands");
        assert!(a.twelve && a.filters.bots && !a.personal.on());
    }

    #[test]
    fn the_account_turns_off_your_own_emotes_in_the_offers() {
        let mut a = app();
        a.inventory = vec![heatsync_core::emote::Emote {
            name: "Mine".into(),
            url: "https://cdn.heatsync.org/Mine.webp".into(),
            provider: "heatsync".into(),
            id: "a".repeat(64),
            animated: false,
            zero_width: false,
            global: false,
            kind: Default::default(),
            season: None,
            pop: 0,
            real: None,
        }];
        assert_eq!(a.offered().len(), 1, "on by default");
        apply(&mut a, vec![("suggest_heatsync_emotes", 0)]);
        assert!(
            a.offered().is_empty(),
            "off: tab and the typing list leave them out"
        );
        assert_eq!(a.inventory.len(), 1, "the list itself is kept");
    }

    #[test]
    fn the_account_moves_the_marks_a_row_wears_and_the_file_can_pin_them() {
        let mut a = app();
        assert_eq!(a.marks, crate::layout::Marks::default());
        apply(
            &mut a,
            vec![("first_glow", 0), ("platform_tags", 0), ("heat_bars", 0)],
        );
        assert!(!a.marks.first && !a.marks.platform && !a.marks.badge);
        // back on the account's word: the file never held it, so nothing is written
        let mut c = cfg("");
        c.first_glow = true;
        c.platform_tags = false;
        c.heat_bars = false;
        for_disk(&a.special.acct, &mut c);
        assert_eq!(
            c.pinned,
            ["first_glow"],
            "turned back on here, against the account"
        );
        assert!(crate::config::render(&c).contains("first_glow=on\n"));
        // their default is on, so a pinned on is written out as on
        let mut c = cfg("first_glow=on\n");
        let st = State {
            pinned: c.pinned.clone(),
            ..Default::default()
        };
        for_disk(&st, &mut c);
        assert!(crate::config::render(&c).contains("first_glow=on\n"));
        assert!(default_of("first_glow") == 1 && default_of("platform_tags") == 1);
    }

    #[test]
    fn the_accounts_inline_options_reach_the_app_and_moment_is_the_spike_row() {
        let set = read(
            &json!({"settings": {"inlineNotifs": {"re": false, "dm": true, "moment": false}}}),
        );
        assert_eq!(set, vec![("inline_re", 0), ("event_spike", 0)]);
        assert!(read(&json!({"settings": {"inlineNotifs": {"moment": 1}}})).is_empty());
        assert!(read(&json!({"settings": {"inlineNotifs": {"dm": "yes"}}})).is_empty());
        assert!(reads_site_key("inlineNotifs"));
        assert_eq!(synced_key("inline_dm"), None, "the dm switch is retired");
        assert_eq!(synced_key("inline_re"), Some("inline_re"));
        assert_eq!(
            synced_key("inline_dms"),
            None,
            "the old name is read by the file only"
        );
        let mut a = app();
        assert!(a.inline.re, "on until the account says otherwise");
        assert!(
            a.events.get(heatsync_core::events::Switch::Spike),
            "on until the account says otherwise"
        );
        apply(&mut a, set);
        assert!(!a.inline.re);
        assert!(
            !a.events.get(heatsync_core::events::Switch::Spike),
            "the account's moment moved the spike row"
        );
        assert_eq!(default_of("event_spike"), 1);
        assert_eq!(default_of("inline_op"), 1);
    }

    #[test]
    fn the_accounts_tab_light_switch_reaches_the_app() {
        let set = read(&json!({"settings": {"streamEventTabHighlight": false}}));
        assert_eq!(set, vec![("tab_event_light", 0)]);
        assert!(reads_site_key("streamEventTabHighlight"));
        let mut a = app();
        assert!(a.event_light, "on until the account says otherwise");
        apply(&mut a, set);
        assert!(!a.event_light);
        assert_eq!(default_of("tab_event_light"), 1);
    }

    #[test]
    fn the_accounts_title_flash_switch_moves_the_flash_and_the_file_can_pin_it() {
        assert_eq!(
            read(&json!({"settings": {"mentionTitleFlash": false}})),
            vec![("mention_title", 0)]
        );
        assert!(reads_site_key("mentionTitleFlash"));
        let mut a = app();
        assert!(a.alerts.title, "on until the account says otherwise");
        apply(&mut a, vec![("mention_title", 0)]);
        assert!(!a.alerts.title);
        // the account's word never reaches the file; a toggle made here since does
        let mut c = cfg("");
        c.mention_title = false;
        for_disk(&a.special.acct, &mut c);
        assert!(c.pinned.is_empty() && !crate::config::render(&c).contains("mention_title"));
        a.alerts.set_title_on(true);
        let mut c = cfg("");
        c.mention_title = true;
        for_disk(&a.special.acct, &mut c);
        assert!(crate::config::render(&c).contains("mention_title=on\n"));
        // the file's own word stands against the account
        let mut b = app();
        b.special.acct.pinned = cfg("mention_title=off\n").pinned;
        assert_eq!(b.special.acct.pinned, ["mention_title"]);
        apply(&mut b, vec![("mention_title", 1)]);
        assert!(
            b.alerts.title,
            "the app starts on; the pinned off is the file's, set at start"
        );
        assert_eq!(default_of("mention_title"), 1);
    }

    #[test]
    fn the_accounts_tab_position_moves_the_tab_bar_and_a_toggle_here_or_a_word_in_the_file_stands()
    {
        assert_eq!(
            read(&json!({"settings": {"tabPosition": "left"}})),
            vec![("tab_pos", 3)]
        );
        assert!(read(&json!({"settings": {"tabPosition": "middle"}})).is_empty());
        let mut a = app();
        assert_eq!(a.tab_pos.as_str(), "top");
        apply(&mut a, vec![("tab_pos", 2)]);
        assert_eq!(a.tab_pos.as_str(), "bottom");
        // the account's word is never written; the default is not written either
        let mut c = cfg("");
        c.tab_pos = crate::config::TabPos::Bottom;
        for_disk(&a.special.acct, &mut c);
        assert!(!crate::config::render(&c).contains("tab_pos"));
        assert!(!crate::config::render(&cfg("")).contains("tab_pos"));
        // moved here since: this machine's call, written
        let mut c = cfg("");
        c.tab_pos = crate::config::TabPos::Left;
        for_disk(&a.special.acct, &mut c);
        assert!(crate::config::render(&c).contains("tab_pos=left\n"));
        // a file that names it keeps it, top included, and the account never moves it
        let mut c = cfg("tab_pos=top\n");
        assert_eq!(c.pinned, ["tab_pos"]);
        let mut b = app();
        b.special.acct.pinned = c.pinned.clone();
        apply(&mut b, vec![("tab_pos", 3)]);
        assert_eq!(b.tab_pos.as_str(), "top");
        for_disk(&b.special.acct, &mut c);
        assert!(crate::config::render(&c).contains("tab_pos=top\n"));
    }

    #[test]
    fn a_reread_takes_in_what_the_account_moved_and_leaves_a_local_toggle_alone() {
        let mut a = app();
        apply(&mut a, vec![("zebra", 1), ("hide_bots", 0)]);
        // toggled here since: the account's word has not changed, so the toggle stands
        a.zebra = false;
        let said = vec![("zebra", 1), ("hide_bots", 1), ("timestamps", 1)];
        let took = moved(&a.special.acct, said);
        assert_eq!(took, vec![("hide_bots", 1), ("timestamps", 1)]);
        apply(&mut a, took);
        assert!(!a.zebra && a.filters.bots && a.stamps);
        // the account changes its own word on that key: the new word wins
        assert_eq!(
            moved(&a.special.acct, vec![("zebra", 0)]),
            vec![("zebra", 0)]
        );
    }

    fn cfg(text: &str) -> Config {
        crate::config::parse(text)
    }

    #[test]
    fn the_accounts_value_never_reaches_the_file_but_a_local_toggle_does() {
        let mut a = app();
        apply(&mut a, vec![("zebra", 1), ("hide_bots", 1)]);
        let mut c = cfg("");
        c.zebra = true;
        c.hide_bots = true;
        for_disk(&a.special.acct, &mut c);
        assert!(!c.zebra && !c.hide_bots && c.pinned.is_empty());
        // zebra turned off here, against the account: written out as off, so it stays off
        let mut c = cfg("");
        c.hide_bots = true;
        for_disk(&a.special.acct, &mut c);
        assert_eq!(c.pinned, ["zebra"]);
        // back to what the account says: follows it again
        let mut c = cfg("");
        c.zebra = true;
        c.hide_bots = true;
        for_disk(&a.special.acct, &mut c);
        assert!(c.pinned.is_empty());
    }

    #[test]
    fn a_pinned_key_survives_a_save_and_a_reload_as_an_explicit_off() {
        let mut c = cfg("zebra=off\nhide_bots=on\n");
        assert_eq!(c.pinned, ["zebra", "hide_bots"]);
        let st = State {
            pinned: c.pinned.clone(),
            ..Default::default()
        };
        for_disk(&st, &mut c);
        let text = crate::config::render(&c);
        assert!(text.contains("zebra=off\n"), "{text}");
        assert!(text.contains("hide_bots=on\n"), "{text}");
        let mut back = cfg(&text).pinned;
        back.sort();
        assert_eq!(back, ["hide_bots", "zebra"]);
        // a file with no word on a key pins nothing
        assert!(cfg("lang=de\n").pinned.is_empty());
        // personal_emotes' default is on, so its explicit word is on
        let mut c = cfg("personal_emotes=on\n");
        let st = State {
            pinned: c.pinned.clone(),
            ..Default::default()
        };
        for_disk(&st, &mut c);
        assert!(crate::config::render(&c).contains("personal_emotes=on\n"));
    }
}

#[cfg(test)]
#[path = "acctsync_tests.rs"]
mod acctsync_tests;

#[cfg(test)]
#[path = "acctkeys_tests.rs"]
mod acctkeys_tests;
