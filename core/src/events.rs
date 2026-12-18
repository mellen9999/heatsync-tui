//! which stream events draw a row: the site's switches for them (`onlineEvents`, `offlineEvents`,
//! `gameSwitchEvents`, `raidEvents`, `subGiftEvents`, `redeemEvents`, `inlineNotifMoment`), with the
//! site's defaults. a parsed line says which switch holds it (`Extra::event`); a line no switch holds
//! (chat, a twitch usernotice, a mod action) always shows, as it does on the site.

/// the switch a stream event answers to.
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
    /// kick's subscriptions, gifts and kicks.
    Sub,
    /// someone's channel point redeem.
    Redeem,
    /// chat is going off (a heat spike).
    Spike,
}

pub const ALL: [Switch; 7] = [
    Switch::Online,
    Switch::Offline,
    Switch::Game,
    Switch::Raid,
    Switch::Sub,
    Switch::Redeem,
    Switch::Spike,
];

impl Switch {
    /// the word after `event_` in the config file.
    pub fn name(self) -> &'static str {
        match self {
            Switch::Online => "online",
            Switch::Offline => "offline",
            Switch::Game => "game",
            Switch::Raid => "raid",
            Switch::Sub => "sub",
            Switch::Redeem => "redeem",
            Switch::Spike => "spike",
        }
    }

    pub fn parse(name: &str) -> Option<Switch> {
        ALL.into_iter().find(|s| s.name() == name)
    }

    /// what the site ships: everything on but offline and redeems ("too spammy").
    pub fn default_on(self) -> bool {
        !matches!(self, Switch::Offline | Switch::Redeem)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Switches {
    on: [bool; 7],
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

    #[test]
    fn the_defaults_are_the_sites_and_a_line_no_switch_holds_always_shows() {
        let d = Switches::default();
        for s in ALL {
            assert_eq!(
                d.get(s),
                !matches!(s, Switch::Offline | Switch::Redeem),
                "{}",
                s.name()
            );
        }
        assert!(d.shows(None));
        assert!(d.shows(Some(Switch::Online)));
        assert!(!d.shows(Some(Switch::Offline)));
    }

    #[test]
    fn a_switch_moves_alone_and_its_name_round_trips() {
        let mut s = Switches::default();
        s.set(Switch::Raid, false);
        s.set(Switch::Redeem, true);
        assert!(!s.shows(Some(Switch::Raid)) && s.shows(Some(Switch::Redeem)));
        assert!(s.shows(Some(Switch::Online)) && !s.shows(Some(Switch::Offline)));
        for w in ALL {
            assert_eq!(Switch::parse(w.name()), Some(w));
        }
        assert_eq!(Switch::parse("hype"), None);
    }
}
