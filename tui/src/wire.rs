//! what a config file and the people file set on a freshly built app. one place, used by the real
//! run and `--mock` alike, so a setting can never be read on one path only.

use crate::app::App;
use crate::config::Config;
use crate::{badgepics, rulecmd};
use heatsync_core::people::People;

pub(crate) fn from_config(app: &mut App, cfg: &Config, people: People) {
    app.tab_list = cfg.tab_list;
    app.twelve = cfg.twelve;
    app.badges = badgepics::BadgePics::new(cfg.badge_pics);
    app.zebra = cfg.zebra;
    app.filters = cfg.filters();
    app.people = people;
    app.rules = rulecmd::load(&app.people);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// the live path builds its app with defaults, then this sets what the files say: every setting of the
    /// quiet-the-noise wave must show on the app (a key read only under `--mock` once shipped dead).
    #[test]
    fn every_setting_and_the_people_file_reach_the_app() {
        let cfg = crate::config::parse(
            "hide_bots=on\nhide_cmds=on\nhide_dupes=on\nzebra=off\ntab_opens_list=on\ntimestamp_format=12h\n",
        );
        let people = People::parse(
            "block twitch:troll\nmute kick:pest -\nrules [{\"id\":\"a\",\"enabled\":true,\"scope\":\"all\",\"action\":\"hide\",\"match\":{\"type\":\"keyword\",\"value\":\"spoiler\"}}]\n",
        );
        let mut a = crate::special::tests::app();
        // what the live builder leaves
        a.filters = Default::default();
        a.people = Default::default();
        a.zebra = true;
        from_config(&mut a, &cfg, people);
        assert!(a.filters.bots && a.filters.cmds && a.filters.dupes);
        assert!(!a.zebra && a.tab_list && a.twelve);
        assert!(a.people.blocked("twitch:troll"));
        assert!(a.people.muted("kick:pest", 0));
        assert!(!a.rules.is_empty(), "the word rule reached the app");
    }
}
