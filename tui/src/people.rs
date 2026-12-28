//! the people you silence, in the app: `/mute /unmute /block /unblock /hide /unhide /mutes /blocks`
//! and `/nopings /pings` (their lines show, they just never ping you),
//! kept in `~/.config/heatsync/filters` (the desktop's file and line format). the rules are core's
//! (`heatsync_core::people`); this is the file, the commands and the clock that ends a timed mute.

use crate::app::App;
use heatsync_core::i18n::{tr, trf};
use heatsync_core::people::{self, People, DEFAULT_MUTE_MS};
use heatsync_core::slash::{Len, People as Cmd};
use heatsync_core::Platform;
use std::path::PathBuf;

/// a file bigger than this is not ours; it reads as empty.
const MAX_FILE: u64 = 512 * 1024;

fn path() -> Option<PathBuf> {
    Some(crate::config::dir()?.join("filters"))
}

pub(crate) fn load() -> People {
    let Some(p) = path() else {
        return People::default();
    };
    if !std::fs::metadata(&p).is_ok_and(|m| m.is_file() && m.len() <= MAX_FILE) {
        return People::default();
    }
    std::fs::read(&p).map_or_else(
        |_| People::default(),
        |b| People::parse(&String::from_utf8_lossy(&b)),
    )
}

fn save(app: &App) {
    if !matches!(app.feed, crate::app::Feed::Live { .. }) {
        return;
    }
    if let Some(p) = path() {
        let _ = crate::usagestore::write_atomic(&p, &app.people.render());
    }
}

/// a change landed: keep it, then judge every tab again.
pub(crate) fn changed(app: &mut App) {
    save(app);
    crate::filters::refilter(app);
}

/// the platform a typed name is met on: the tab's own. a tab with none (mentions, feed) keeps a bare
/// name, which meets that person everywhere.
fn scope(app: &App, who: &str, on: Option<Platform>) -> String {
    let p = on.or_else(|| {
        app.channels
            .get(app.focus)
            .filter(|c| !c.kind.is_special())
            .map(|c| c.platform)
    });
    people::ukey(p, who)
}

/// the length said short: `10m`, `2h`, `3d`.
fn span_text(secs: i64) -> String {
    match secs.max(0) {
        s if s >= 86400 => format!("{}d", (s + 86399) / 86400),
        s if s >= 3600 => format!("{}h", (s + 3599) / 3600),
        s => format!("{}m", ((s + 59) / 60).max(1)),
    }
}

pub(crate) fn run(app: &mut App, cmd: Cmd) {
    run_on(app, cmd, None)
}

/// the same, for a person met on a known platform (a key on a line, a card): their name is kept as that
/// platform's, whatever tab it is pressed in (a merged tab can hold lines of several).
pub(crate) fn run_on(app: &mut App, cmd: Cmd, on: Option<Platform>) {
    let now = crate::clock::now_ms();
    app.status = Some(match cmd {
        Cmd::Mute(who, len) => {
            let k = scope(app, &who, on);
            let until = match len {
                Len::Default => Some(now + DEFAULT_MUTE_MS),
                Len::For(s) => Some(now + s as i64 * 1000),
                Len::Forever => None,
            };
            if !app.people.mute(&k, until) {
                return app.status = Some(tr("people.full").into());
            }
            changed(app);
            crate::mutesync::push(app, crate::mutesync::Op::Add(k.clone(), until));
            match until {
                None => said("people.muted", &k),
                Some(u) => trf(
                    "people.muted_for",
                    &[("name", &k), ("span", &span_text((u - now) / 1000))],
                ),
            }
        }
        Cmd::Unmute(who) => {
            let k = scope(app, &who, on);
            let was = app.people.unmute(&k);
            if was {
                changed(app);
                crate::mutesync::push(app, crate::mutesync::Op::Remove(k.clone()));
                // the account may hold the bare name too: lifting a platform's mute lifts it
                let bare = people::split(&k).1;
                if bare != k {
                    crate::mutesync::push(app, crate::mutesync::Op::Remove(bare.to_owned()));
                }
            }
            said(
                if was {
                    "people.unmuted"
                } else {
                    "people.not_muted"
                },
                &k,
            )
        }
        Cmd::Block(who, typed) => {
            let k = scope(app, &who, on);
            // a second /block takes it back, like the desktop
            if app.people.blocked(&k) {
                app.people.unblock(&k);
                changed(app);
                crate::mutesync::push(app, crate::mutesync::Op::Unblock(k.clone()));
                said("people.unblocked", &k)
            } else if app.people.block(&k) {
                changed(app);
                crate::mutesync::push(app, crate::mutesync::Op::Block(k.clone()));
                let mut said = said("people.blocked", &k);
                if looks_like_emote(app, &who, &typed) {
                    said.push(' ');
                    said.push_str(&trf("people.emote_hint", &[("name", &typed)]));
                }
                said
            } else {
                tr("people.full").into()
            }
        }
        Cmd::Unblock(who) => {
            let k = scope(app, &who, on);
            let was = app.people.unblock(&k);
            if was {
                changed(app);
                crate::mutesync::push(app, crate::mutesync::Op::Unblock(k.clone()));
            }
            said(
                if was {
                    "people.unblocked"
                } else {
                    "people.not_blocked"
                },
                &k,
            )
        }
        Cmd::Hide(who, hide) => {
            let k = people::key(&who);
            let Some(ch) = app.channels.get_mut(app.focus) else {
                return;
            };
            let did = if hide {
                ch.hidden_users.insert(k.clone())
            } else {
                ch.hidden_users.remove(&k)
            };
            if did {
                crate::filters::refilter(app);
            }
            trf(
                match (did, hide) {
                    (true, true) => "people.hid",
                    (true, false) => "people.unhid",
                    (false, true) => "people.already_hidden",
                    (false, false) => "people.not_hidden",
                },
                &[("name", &k)],
            )
        }
        Cmd::NoPing(who) => {
            // a name with no platform (typed in the mentions or feed tab) cannot be one login on one platform
            let k = scope(app, &who, on);
            if people::split(&k).0.is_none() {
                return app.status = Some(tr("people.usage_noping").into());
            }
            let held = app.people.is_noping_key(&k);
            if !held && !app.people.noping(&k) {
                return app.status = Some(tr("people.full").into());
            }
            if !held {
                changed(app);
                crate::mutesync::push(app, crate::mutesync::Op::PingOff(k.clone()));
            }
            said("people.nopinged", &k)
        }
        Cmd::Ping(who) => {
            let k = scope(app, &who, on);
            let was = app.people.ping(&k);
            if was {
                changed(app);
                crate::mutesync::push(app, crate::mutesync::Op::PingOn(k.clone()));
            }
            said(
                if was {
                    "people.pinged_again"
                } else {
                    "people.not_nopinged"
                },
                &k,
            )
        }
        Cmd::NoPings => list(
            &app.people.nopings(),
            "people.none_noping",
            "people.list_noping",
        ),
        Cmd::Mutes => list(
            &app.people.mutes(),
            "people.none_muted",
            "people.list_muted",
        ),
        Cmd::Blocks => list(
            &app.people.blocks(),
            "people.none_blocked",
            "people.list_blocked",
        ),
    });
}

/// `<typed>` is an emote loaded in this tab and nobody of that name has spoken here: the person may
/// have meant the emote, so say how to block that.
fn looks_like_emote(app: &App, who: &str, typed: &str) -> bool {
    let Some(ch) = app.channels.get(app.focus) else {
        return false;
    };
    let heard = ch.names.find(ch.platform, who, false).is_some();
    !heard
        && app
            .emotes
            .get(app.focus)
            .is_some_and(|e| e.get(typed).is_some())
}

fn said(key: &str, name: &str) -> String {
    trf(key, &[("name", name)])
}

fn list(names: &[String], none: &str, some: &str) -> String {
    if names.is_empty() {
        tr(none).into()
    } else {
        trf(some, &[("names", &names.join(", "))])
    }
}

/// a timed mute that ran out stops muting: dropped, saved, every tab judged again. cheap enough for
/// every tick (a handful of names).
pub(crate) fn tick(app: &mut App) {
    if app.people.prune(crate::clock::now_ms()) {
        changed(app);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filters::tests::say;
    use heatsync_core::filter::{hidden, muted};
    use heatsync_core::slash::{parse, Cmd as Slash};
    use heatsync_core::{Platform, Unread};

    fn type_cmd(app: &mut App, line: &str) {
        let Slash::People(c) = parse(line) else {
            panic!("not a people command: {line}")
        };
        run(app, c);
    }

    fn looks(app: &App) -> Vec<(bool, bool)> {
        app.channels[0]
            .messages
            .iter()
            .map(|m| (hidden(m), muted(m)))
            .collect()
    }

    #[test]
    fn a_block_hides_their_lines_now_and_a_second_block_takes_it_back() {
        let mut a = crate::special::tests::app();
        say(&mut a, "troll", "hi");
        say(&mut a, "amy", "yo");
        type_cmd(&mut a, "/block Troll");
        assert_eq!(looks(&a), [(true, false), (false, false)]);
        assert!(
            a.people.blocked("twitch:troll"),
            "kept on the tab's platform"
        );
        say(&mut a, "troll", "again");
        assert_eq!(looks(&a)[2], (true, false), "and the ones after it");
        type_cmd(&mut a, "/block troll");
        assert!(looks(&a).iter().all(|l| *l == (false, false)));
    }

    #[test]
    fn a_mute_strips_the_words_for_a_while_then_lets_go() {
        let mut a = crate::special::tests::app();
        say(&mut a, "amy", "yo");
        type_cmd(&mut a, "/mute amy 10m");
        assert_eq!(looks(&a), [(false, true)]);
        assert!(a.status.as_deref().is_some_and(|s| s.contains("10m")));
        a.people
            .mute("twitch:amy", Some(crate::clock::now_ms() - 1));
        tick(&mut a);
        assert_eq!(looks(&a), [(false, false)], "the mute ran out");
        type_cmd(&mut a, "/mute amy");
        type_cmd(&mut a, "/unmute amy");
        assert_eq!(looks(&a), [(false, false)]);
    }

    #[test]
    fn hide_is_this_tab_only_and_unhide_brings_them_back() {
        let mut a = crate::special::tests::app();
        say(&mut a, "troll", "hi");
        type_cmd(&mut a, "/hide troll");
        assert_eq!(looks(&a), [(true, false)]);
        assert!(a.people.blocks().is_empty(), "not a block");
        type_cmd(&mut a, "/unhide troll");
        assert_eq!(looks(&a), [(false, false)]);
    }

    #[test]
    fn a_blocked_person_never_pings_but_a_hidden_one_still_does() {
        let mut a = crate::special::tests::app();
        a.me = vec!["me_own".into()];
        type_cmd(&mut a, "/block troll");
        say(&mut a, "troll", "hey @me_own");
        assert_eq!(a.channels[0].unread(), Unread::None);
        type_cmd(&mut a, "/hide pal");
        say(&mut a, "pal", "hey @me_own");
        assert_eq!(a.channels[0].unread(), Unread::Ping);
    }

    #[test]
    fn the_name_of_a_hidden_person_is_plain_text_in_someone_elses_line() {
        let mut a = crate::special::tests::app();
        say(&mut a, "troll", "hi");
        assert!(a.channels[0]
            .names
            .find(Platform::Twitch, "troll", false)
            .is_some());
        type_cmd(&mut a, "/block troll");
        assert!(a.channels[0]
            .names
            .find(Platform::Twitch, "troll", false)
            .is_none());
        say(&mut a, "troll", "still here");
        assert!(a.channels[0]
            .names
            .find(Platform::Twitch, "troll", false)
            .is_none());
    }

    #[test]
    fn you_cannot_silence_yourself_and_the_lists_say_who() {
        let mut a = crate::special::tests::app();
        a.me = vec!["me_own".into()];
        type_cmd(&mut a, "/block me_own");
        say(&mut a, "me_own", "hi");
        assert_eq!(looks(&a), [(false, false)]);
        type_cmd(&mut a, "/mute bob");
        type_cmd(&mut a, "/mutes");
        assert!(a
            .status
            .as_deref()
            .is_some_and(|s| s.contains("twitch:bob")));
        type_cmd(&mut a, "/blocks");
        assert!(a
            .status
            .as_deref()
            .is_some_and(|s| s.contains("twitch:me_own")));
    }

    #[test]
    fn blocking_a_name_that_is_an_emote_here_says_how_to_block_the_emote() {
        let mut a = crate::special::tests::app();
        let kappa = heatsync_core::emote::Emote {
            name: "Kappa".into(),
            url: String::new(),
            provider: "7tv".into(),
            id: "1".into(),
            animated: false,
            zero_width: false,
            global: false,
            kind: Default::default(),
            season: None,
            pop: 0,
            real: None,
        };
        a.emotes[0] = heatsync_core::emote::EmoteSet::from_list([kappa]).into();
        type_cmd(&mut a, "/block Kappa");
        let said = a.status.clone().unwrap_or_default();
        assert!(
            said.contains("/blockemote Kappa") && said.contains("blocked"),
            "{said}"
        );
        // somebody of that name has spoken here: it is a person
        type_cmd(&mut a, "/block kappa");
        say(&mut a, "Kappa", "hi");
        type_cmd(&mut a, "/block kappa");
        assert!(!a.status.clone().unwrap_or_default().contains("/blockemote"));
        // not an emote at all: no hint
        type_cmd(&mut a, "/block troll");
        assert!(!a.status.clone().unwrap_or_default().contains("/blockemote"));
    }

    fn pings(a: &App, i: usize) -> bool {
        crate::layout::pings_me(&a.channels[0].messages[i], a.names())
    }

    #[test]
    fn a_noping_person_still_shows_but_never_pings_by_any_road() {
        let mut a = crate::special::tests::app();
        a.me = vec!["me_own".into()];
        a.alerts.bell = crate::alert::Bell::Always;
        type_cmd(&mut a, "/nopings Amy");
        assert!(a
            .status
            .as_deref()
            .is_some_and(|s| s.contains("twitch:amy")));
        // a mention, and a reply to me
        say(&mut a, "amy", "hey @me_own");
        let raw = r#"{"type":"irc:message","channel":"x_7","message":{"username":"amy","displayName":"amy","content":"yes","replyTo":{"username":"me_own"}}}"#;
        let heatsync_core::proto::Event::Chat(l) = heatsync_core::proto::parse(raw) else {
            panic!("not a chat line")
        };
        assert!(l.reply_to.is_some(), "the fixture is a reply");
        crate::feed::deliver(&mut a, l, 2);
        let m = &a.channels[0].messages;
        assert_eq!(m.len(), 2, "both lines still show");
        assert!(m.iter().all(|m| !hidden(m) && !muted(m)));
        assert_eq!(a.channels[0].unread(), Unread::Chat, "no ping mark");
        assert!(
            !pings(&a, 0) && !pings(&a, 1),
            "no highlight, bar or stripe change"
        );
        assert!(a.alerts.take().is_empty(), "no bell");
        assert_eq!(a.special.log.rows().count(), 0, "never a mentions row");
        // the same words from someone else still ping, and ring
        say(&mut a, "bob", "hey @me_own");
        assert_eq!(a.channels[0].unread(), Unread::Ping);
        assert!(pings(&a, 2));
        assert!(!a.alerts.take().is_empty());
        assert_eq!(a.special.log.rows().count(), 1);
    }

    #[test]
    fn a_noping_reaches_the_lines_already_on_screen_and_pings_undoes_it() {
        let mut a = crate::special::tests::app();
        a.me = vec!["me_own".into()];
        say(&mut a, "amy", "hey @me_own");
        assert!(pings(&a, 0));
        type_cmd(&mut a, "/nopings amy");
        assert!(!pings(&a, 0));
        type_cmd(&mut a, "/pings amy");
        assert!(pings(&a, 0));
        assert!(a.status.as_deref().is_some_and(|s| s.contains("can ping")));
        type_cmd(&mut a, "/pings amy");
        assert!(a.status.as_deref().is_some_and(|s| s.contains("isn't on")));
    }

    #[test]
    fn a_noping_does_not_light_a_highlight_rule() {
        let mut a = crate::special::tests::app();
        a.rules.add("1".into(), "highlight", None, "gg").unwrap();
        type_cmd(&mut a, "/nopings amy");
        say(&mut a, "amy", "gg");
        say(&mut a, "bob", "gg");
        let m = &a.channels[0].messages;
        assert!(!heatsync_core::filter::marked(&m[0]));
        assert!(heatsync_core::filter::marked(&m[1]));
    }

    #[test]
    fn a_noping_is_for_the_tabs_platform_unless_one_is_typed() {
        let mut a = crate::special::tests::app();
        type_cmd(&mut a, "/nopings amy");
        type_cmd(&mut a, "/nopings yt:Bob");
        a.focus = 1;
        type_cmd(&mut a, "/nopings cat");
        assert_eq!(
            a.people.nopings(),
            ["kick:cat", "twitch:amy", "youtube:bob"]
        );
        type_cmd(&mut a, "/nopings");
        let s = a.status.clone().unwrap_or_default();
        assert!(s.contains("kick:cat") && s.contains("twitch:amy"), "{s}");
        type_cmd(&mut a, "/pings twitch:amy");
        assert!(!a.people.is_noping(Platform::Twitch, "amy"));
        // in a tab with no platform of its own a bare name has nowhere to live
        let mut ch = heatsync_core::Channel::special(heatsync_core::TabKind::Mentions, 10);
        ch.platform = Platform::Twitch;
        a.channels.push(ch);
        a.focus = a.channels.len() - 1;
        type_cmd(&mut a, "/nopings dan");
        assert!(a.status.as_deref().is_some_and(|s| s.contains("usage")));
        assert!(!a.people.is_noping(Platform::Twitch, "dan"));
        type_cmd(&mut a, "/nopings kick:dan");
        assert!(a.people.is_noping(Platform::Kick, "dan"));
    }

    #[test]
    fn the_nopings_list_says_when_it_is_empty() {
        let mut a = crate::special::tests::app();
        type_cmd(&mut a, "/nopings");
        assert!(a.status.as_deref().is_some_and(|s| s.contains("nobody")));
    }

    #[test]
    fn the_short_length_rounds_up() {
        assert_eq!(span_text(600), "10m");
        assert_eq!(span_text(7200), "2h");
        assert_eq!(span_text(86400), "1d");
        assert_eq!(span_text(5), "1m");
    }
}
