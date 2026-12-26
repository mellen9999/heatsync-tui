//! which stream events draw a row: the shared `hermesEvents` setting every heatsync app reads (a map of
//! these options to on or off; the contract is `shared/settings-sync.vectors.json` of the site), with its
//! defaults: the offline row off, everything else on (hype trains too). a parsed line says which switch holds it
//! (`Extra::event`); a line no switch holds (chat, a twitch usernotice, a mod action) always shows.
//! `spike` is the account's `inlineNotifs.moment` (the extension's hot-chat callout), not a `hermesEvents` option.

/// the switch an event answers to, in the contract's order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Switch {
    /// went live.
    Online,
    /// went offline.
    Offline,
    /// switched to another game or category.
    Game,
    /// a raid (`stream:raid`).
    Raid,
    /// a hype train starts or ends.
    Hype,
    /// kick's subscriptions, gifts and kicks.
    Sub,
    /// someone's channel point redeem.
    Redeem,
    /// the prediction row under the heat bar, and a connected twitch streamer's prediction notes (`stream:prediction`).
    Pred,
    /// a poll: youtube's, and a connected twitch streamer's (`stream:poll`).
    Poll,
    /// a youtube super chat.
    YtSuperchat,
    /// a youtube super sticker.
    YtSupersticker,
    /// a youtube member joining.
    YtMembership,
    /// a youtube member's month milestone.
    YtMilestone,
    /// a youtube gift of memberships.
    YtGifts,
    /// chat is going off (a heat spike).
    Spike,
}

pub const COUNT: usize = 15;

/// one switch: its config word (after `event_`), the config key, the `hermesEvents` option it is on the
/// account (`None`: spike, which is `inlineNotifs.moment`, see [`Switch::inline_option`]), and the label's locale key. the one table the config file, the
/// settings screen and the account read all go through.
pub struct Entry {
    pub switch: Switch,
    pub word: &'static str,
    pub key: &'static str,
    pub option: Option<&'static str>,
    pub label: &'static str,
    pub default_on: bool,
}

const fn e(
    switch: Switch,
    word: &'static str,
    key: &'static str,
    option: Option<&'static str>,
    label: &'static str,
    default_on: bool,
) -> Entry {
    Entry {
        switch,
        word,
        key,
        option,
        label,
        default_on,
    }
}

/// in `Switch` order (so `TABLE[s as usize]` is `s`), the contract's order with `spike` last.
pub const TABLE: [Entry; COUNT] = [
    e(
        Switch::Online,
        "online",
        "event_online",
        Some("online"),
        "settings.d_event_online",
        true,
    ),
    e(
        Switch::Offline,
        "offline",
        "event_offline",
        Some("offline"),
        "settings.d_event_offline",
        false,
    ),
    e(
        Switch::Game,
        "game",
        "event_game",
        Some("gameSwitch"),
        "settings.d_event_game",
        true,
    ),
    e(
        Switch::Raid,
        "raid",
        "event_raid",
        Some("raid"),
        "settings.d_event_raid",
        true,
    ),
    e(
        Switch::Hype,
        "hype",
        "event_hype",
        Some("hype"),
        "settings.d_event_hype",
        true,
    ),
    e(
        Switch::Sub,
        "sub",
        "event_sub",
        Some("sub"),
        "settings.d_event_sub",
        true,
    ),
    e(
        Switch::Redeem,
        "redeem",
        "event_redeem",
        Some("redeem"),
        "settings.d_event_redeem",
        true,
    ),
    e(
        Switch::Pred,
        "pred",
        "event_pred",
        Some("pred"),
        "settings.d_event_pred",
        true,
    ),
    e(
        Switch::Poll,
        "poll",
        "event_poll",
        Some("poll"),
        "settings.d_event_poll",
        true,
    ),
    e(
        Switch::YtSuperchat,
        "yt_superchat",
        "event_yt_superchat",
        Some("ytSuperchat"),
        "settings.d_event_yt_superchat",
        true,
    ),
    e(
        Switch::YtSupersticker,
        "yt_supersticker",
        "event_yt_supersticker",
        Some("ytSupersticker"),
        "settings.d_event_yt_supersticker",
        true,
    ),
    e(
        Switch::YtMembership,
        "yt_membership",
        "event_yt_membership",
        Some("ytMembership"),
        "settings.d_event_yt_membership",
        true,
    ),
    e(
        Switch::YtMilestone,
        "yt_milestone",
        "event_yt_milestone",
        Some("ytMilestone"),
        "settings.d_event_yt_milestone",
        true,
    ),
    e(
        Switch::YtGifts,
        "yt_gifts",
        "event_yt_gifts",
        Some("ytGiftMemberships"),
        "settings.d_event_yt_gifts",
        true,
    ),
    e(
        Switch::Spike,
        "spike",
        "event_spike",
        None,
        "settings.d_event_spike",
        true,
    ),
];

pub const ALL: [Switch; COUNT] = [
    Switch::Online,
    Switch::Offline,
    Switch::Game,
    Switch::Raid,
    Switch::Hype,
    Switch::Sub,
    Switch::Redeem,
    Switch::Pred,
    Switch::Poll,
    Switch::YtSuperchat,
    Switch::YtSupersticker,
    Switch::YtMembership,
    Switch::YtMilestone,
    Switch::YtGifts,
    Switch::Spike,
];

impl Switch {
    fn entry(self) -> &'static Entry {
        &TABLE[self as usize]
    }

    /// the word after `event_` in the config file.
    pub fn name(self) -> &'static str {
        self.entry().word
    }

    /// the config key (`event_<word>`).
    pub fn key(self) -> &'static str {
        self.entry().key
    }

    /// the name this switch has in the account's `hermesEvents` map; `None` for spike (see [`Switch::inline_option`]).
    pub fn option(self) -> Option<&'static str> {
        self.entry().option
    }

    /// the name this switch has in the account's `inlineNotifs` map: only the heat spike, the extension's
    /// hot-chat callout `moment`. every other switch lives in `hermesEvents` ([`Switch::option`]).
    pub fn inline_option(self) -> Option<&'static str> {
        (self == Switch::Spike).then_some("moment")
    }

    /// the locale key of the settings label.
    pub fn label(self) -> &'static str {
        self.entry().label
    }

    pub fn parse(name: &str) -> Option<Switch> {
        TABLE.iter().find(|e| e.word == name).map(|e| e.switch)
    }

    /// the switch of a config key (`event_<word>`).
    pub fn of_key(key: &str) -> Option<Switch> {
        TABLE.iter().find(|e| e.key == key).map(|e| e.switch)
    }

    /// what the contract ships: everything on but offline.
    pub fn default_on(self) -> bool {
        self.entry().default_on
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Switches {
    on: [bool; COUNT],
}

impl Default for Switches {
    fn default() -> Self {
        Switches {
            on: ALL.map(Switch::default_on),
        }
    }
}

impl Switches {
    pub fn get(&self, s: Switch) -> bool {
        self.on[s as usize]
    }

    pub fn set(&mut self, s: Switch, on: bool) {
        self.on[s as usize] = on;
    }

    /// does a line held by `s` (none: held by no switch) draw?
    pub fn shows(&self, s: Option<Switch>) -> bool {
        s.is_none_or(|s| self.get(s))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// the contract's `hermesEvents` options and defaults, pinned here by hand (the file is the site's
    /// `shared/settings-sync.vectors.json`, `synced.hermesEvents`): a change there is a change here.
    const CONTRACT: [(&str, bool); 14] = [
        ("online", true),
        ("offline", false),
        ("gameSwitch", true),
        ("raid", true),
        ("hype", true),
        ("sub", true),
        ("redeem", true),
        ("pred", true),
        ("poll", true),
        ("ytSuperchat", true),
        ("ytSupersticker", true),
        ("ytMembership", true),
        ("ytMilestone", true),
        ("ytGiftMemberships", true),
    ];

    #[test]
    fn the_table_is_the_contracts_options_in_its_order_with_its_defaults_and_spike_last() {
        for (i, e) in TABLE.iter().enumerate() {
            assert_eq!(e.switch as usize, i, "{} sits at its own place", e.word);
            assert_eq!(ALL[i], e.switch);
            assert_eq!(e.key, format!("event_{}", e.word));
            assert_eq!(e.label, format!("settings.d_event_{}", e.word));
        }
        let table: Vec<(&str, bool)> = TABLE
            .iter()
            .filter_map(|e| Some((e.option?, e.default_on)))
            .collect();
        assert_eq!(table, CONTRACT);
        assert_eq!(
            TABLE[COUNT - 1].option,
            None,
            "spike is not a hermesEvents option"
        );
        assert_eq!(Switch::Spike.inline_option(), Some("moment"));
        assert!(ALL
            .iter()
            .filter(|s| **s != Switch::Spike)
            .all(|s| s.inline_option().is_none()));
        assert!(TABLE[COUNT - 1].default_on);
    }

    #[test]
    fn offline_is_off_by_default_and_a_line_no_switch_holds_always_shows() {
        let d = Switches::default();
        for s in ALL {
            assert_eq!(d.get(s), !matches!(s, Switch::Offline), "{}", s.name());
        }
        assert!(d.shows(None));
        assert!(d.shows(Some(Switch::Online)));
        assert!(d.shows(Some(Switch::Redeem)));
        assert!(!d.shows(Some(Switch::Offline)) && d.shows(Some(Switch::Hype)));
    }

    #[test]
    fn a_switch_moves_alone_and_its_name_and_key_round_trip() {
        let mut s = Switches::default();
        s.set(Switch::Raid, false);
        s.set(Switch::Hype, true);
        assert!(!s.shows(Some(Switch::Raid)) && s.shows(Some(Switch::Hype)));
        assert!(s.shows(Some(Switch::Online)) && !s.shows(Some(Switch::Offline)));
        for w in ALL {
            assert_eq!(Switch::parse(w.name()), Some(w));
            assert_eq!(Switch::of_key(w.key()), Some(w));
        }
        assert_eq!(Switch::parse("hermes"), None);
        assert_eq!(Switch::of_key("event_game"), Some(Switch::Game));
    }
}
