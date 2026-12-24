//! what a config file and the people file set on a freshly built app. one place, used by the real
//! run and `--mock` alike, so a setting can never be read on one path only.

use crate::app::App;
use crate::config::Config;
use crate::{alert, badgepics, colour, palette, rulecmd};
use heatsync_core::people::People;

pub(crate) fn from_config(app: &mut App, cfg: &Config, people: People) {
    app.special.acct.pinned = cfg.pinned.clone();
    app.tab_list = cfg.tab_list;
    app.holiday_first = cfg.holiday_first;
    app.marks = crate::layout::Marks {
        flame: cfg.flame,
        first: cfg.first_glow,
        platform: cfg.platform_tags,
        bar: cfg.heat_bars,
        dim: cfg.dim_timeouts,
    };
    app.share_emotes = cfg.share_emotes;
    app.found.on = cfg.emote_search;
    app.found.typing = cfg.search_while_typing;
    app.confirm_ban = cfg.confirm_ban;
    app.show = crate::show::Show {
        pronouns: cfg.pronouns,
        seventv: cfg.seventv_paints,
        here: cfg.picker_here,
    };
    app.ban_reasons = cfg.ban_reasons.clone();
    app.crowd.on = cfg.community_mutes;
    app.crowd.threshold = cfg.community_mute_threshold;
    app.live_heat = cfg.live_heat;
    app.chatlog.set(cfg.chat_logs);
    app.collapse_timeouts = cfg.collapse_timeouts;
    app.event_light = cfg.tab_event_light;
    app.inline = cfg.inline;
    heatsync_core::emote::set_fold(cfg.case_insensitive_emotes);
    heatsync_core::emote::set_inventory(cfg.heatsync_emotes);
    app.suggest_mine = cfg.suggest_heatsync_emotes;
    // a content switch the file names is shown only when this device has the 18+ yes (adult.rs)
    let held = crate::adult::show(cfg.show_content);
    if held != 0 {
        app.status = Some(crate::adult::held_line(held));
    }
    app.twelve = cfg.twelve;
    app.stamp_seconds = cfg.stamp_seconds;
    app.previews.on = cfg.link_previews;
    app.hidden_paints = cfg.hidden_paints.iter().cloned().collect();
    app.badges = badgepics::BadgePics::new(cfg.badge_pics);
    app.zebra = cfg.zebra;
    app.tab_counter = cfg.tab_counter;
    app.colon_order = cfg.colon_order;
    palette::set_readable(cfg.readable);
    crate::conpal::set_wanted(cfg.console_palette);
    colour::set_setting(cfg.color);
    app.alerts =
        alert::Alerts::from_config(cfg.mention_bell, cfg.mention_title, cfg.mention_notify);
    app.alerts.live = cfg.live_alert;
    app.special.tabs.on = cfg.account_tabs;
    app.events = cfg.events;
    app.alerts.streamer = cfg.streamer;
    app.alerts.quiet = cfg.quiet_tabs.iter().cloned().collect();
    app.filters = cfg.filters();
    app.people = people;
    app.rules = rulecmd::load(&app.people);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// the one switch this device keeps for the console's palette reaches the console module.
    #[test]
    fn console_palette_reaches_the_console() {
        let mut a = crate::special::tests::app();
        let _s = crate::conpal::SERIAL
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        from_config(
            &mut a,
            &crate::config::parse("console_palette=off\n"),
            Default::default(),
        );
        assert!(!crate::conpal::wanted());
        from_config(&mut a, &crate::config::parse(""), Default::default());
        assert!(crate::conpal::wanted(), "on again from the default");
    }

    /// the live path builds its app with defaults, then this sets what the files say: every setting of the
    /// quiet-the-noise wave must show on the app (a key read only under `--mock` once shipped dead).
    #[test]
    fn every_setting_and_the_people_file_reach_the_app() {
        // from_config sets the process-wide switches (case folding, inventory, palette) and the assert below
        // reads one back: a parallel default-config test must not reset it in between
        let _s = crate::conpal::SERIAL
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let cfg = crate::config::parse(
            "hide_bots=on\nhide_cmds=on\nhide_dupes=on\nzebra=on\ntab_opens_list=on\ntimestamp_format=12h\ntab_counter=heat\nmention_bell=always\nmention_title=off\nmention_notify=on\nlive_alert=off\nflame=off\nfirst_glow=off\nplatform_tags=off\nheat_bars=off\nstreamer=on\nquiet_tabs=twitch:xqc\nshare_emotes=off\nemote_search=off\nlink_previews=on\ntimestamp_seconds=on\ncase_insensitive_emotes=on\ncollapse_timeouts=off\ndim_timeouts=off\nconfirm_ban=off\naccount_tabs=on\n",
        );
        let people = People::parse(
            "block twitch:troll\nmute kick:pest -\nrules [{\"id\":\"a\",\"enabled\":true,\"scope\":\"all\",\"action\":\"hide\",\"match\":{\"type\":\"keyword\",\"value\":\"spoiler\"}}]\n",
        );
        let mut a = crate::special::tests::app();
        // what the live builder leaves
        a.filters = Default::default();
        a.people = Default::default();
        a.zebra = false;
        a.tab_counter = Default::default();
        a.colon_order = Default::default();
        a.alerts = Default::default();
        // the one global: knock it down, and the config's `readable` (on by default) must put it back
        palette::set_readable(false);
        from_config(&mut a, &cfg, people);
        assert!(palette::readable(), "readable reached the palette");
        assert_eq!(a.tab_counter, crate::tablabel::Counter::Heat);
        assert_eq!(a.alerts.bell, crate::alert::Bell::Always);
        assert!(a.alerts.streamer, "streamer mode reached the app");
        assert!(a.special.tabs.on, "account_tabs reached the app");
        assert!(
            a.alerts.quiet.contains("twitch:xqc"),
            "the muted tab reached the app"
        );
        assert!(
            !a.alerts.title && a.alerts.notify,
            "the alert switches reached the app"
        );
        assert!(!a.alerts.live, "the go-live switch reached the app");
        assert_eq!(
            a.marks,
            crate::layout::Marks {
                flame: false,
                first: false,
                platform: false,
                bar: false,
                dim: false,
            },
            "the three marks reached the app"
        );
        assert!(a.filters.bots && a.filters.cmds && a.filters.dupes);
        assert!(a.zebra && a.tab_list && a.twelve);
        assert!(!a.share_emotes, "the send switch reached the app");
        assert!(!a.confirm_ban, "the ban switch reached the app");
        assert!(!a.found.on, "the emote search switch reached the app");
        assert!(a.stamp_seconds, "the seconds switch reached the app");
        assert!(a.previews.on, "the link preview switch reached the app");
        assert!(
            !a.collapse_timeouts,
            "the timeout fold switch reached the app"
        );
        assert!(
            heatsync_core::emote::fold_on(),
            "the case reading reached the law"
        );
        heatsync_core::emote::set_fold(false);
        assert!(a.people.blocked("twitch:troll"));
        assert!(a.people.muted("kick:pest", 0));
        assert!(!a.rules.is_empty(), "the word rule reached the app");
    }
}
