//! what the chat hides. one verdict per line, decided here so every client says the same thing: the
//! desktop app's rules (its `model/filter.rs`): bots, `!commands` and repeats are three switches, all
//! off by default; your own lines are never hidden; a notice or an event is never filtered. the verdict
//! is kept on the line (`Extra::look`), so turning a switch off brings its lines back.

use crate::people::People;
use crate::rules::{Rules, Verdict};
use crate::{Channel, Message};
use std::collections::HashSet;

/// the line is not shown.
pub const HIDDEN: u8 = 1;
/// the sender is muted: the line stays (name, time), its words and pictures go.
pub const MUTED: u8 = 2;
/// a highlight rule matched the line.
pub const MARKED: u8 = 4;
/// a highlight's colour rides in the next three bits: 1 + its place in `rules::INKS` (0 = the plain highlight).
const INK_SHIFT: u32 = 3;
const INK_MASK: u8 = 7 << INK_SHIFT;
/// the sender never pings you (blocked, or on your no-pings list): the line shows, but no mention
/// highlight, rule highlight, bell, notification or mentions row comes of it. the one gate for all of them.
pub const PINGLESS: u8 = 64;
/// a highlight rule that asks to notify, or carries a sound, matched the line: it pings like a mention
/// (the mentions row, the bell, the notification), unless the sender is on the no-pings list.
pub const NOTIFY: u8 = 128;

/// the desktop's (and the extension's) list of well-known chat bots.
const BOTS: [&str; 12] = [
    "nightbot",
    "streamelements",
    "moobot",
    "fossabot",
    "streamlabs",
    "wizebot",
    "botrix",
    "sery_bot",
    "soundalerts",
    "pokemoncommunitygame",
    "kofistreambot",
    "blerp",
];

/// a name as the lists keep it: lowercase, no `@`.
pub fn key(name: &str) -> String {
    name.trim().trim_start_matches('@').to_lowercase()
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Filters {
    /// anonymous feed posts (the site's `hideAnonymousPosts`).
    pub anon: bool,
    pub bots: bool,
    pub cmds: bool,
    pub dupes: bool,
}

/// the three switches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Switch {
    Bots,
    Cmds,
    Dupes,
}

impl Switch {
    /// the locale key of the word for what it hides.
    pub fn word(self) -> &'static str {
        match self {
            Switch::Bots => "filter.bots",
            Switch::Cmds => "filter.cmds",
            Switch::Dupes => "filter.dupes",
        }
    }
}

impl Filters {
    /// flip a switch; true = it hides now.
    pub fn toggle(&mut self, s: Switch) -> bool {
        let b = match s {
            Switch::Bots => &mut self.bots,
            Switch::Cmds => &mut self.cmds,
            Switch::Dupes => &mut self.dupes,
        };
        *b = !*b;
        *b
    }

    pub fn is_on(&self, s: Switch) -> bool {
        match s {
            Switch::Bots => self.bots,
            Switch::Cmds => self.cmds,
            Switch::Dupes => self.dupes,
        }
    }

    /// the bots and `!commands` switches: is this line one of those?
    fn quiet(&self, m: &Message, who: &str) -> bool {
        (self.bots && BOTS.contains(&who)) || (self.cmds && m.text.starts_with('!'))
    }

    /// the repeats switch: this line says what the one before it that was shown said. `last` moves on.
    fn repeat(&self, m: &Message, last: &mut String) -> bool {
        if !self.dupes || m.text.is_empty() {
            return false;
        }
        if *last == m.text {
            return true;
        }
        last.clone_from(&m.text);
        false
    }

    /// the whole verdict for one line, in the desktop's order: a blocked person or one hidden in this tab, the
    /// bots and `!commands` switches, a hide rule, repeats, a muted sender, then a highlight rule. your own
    /// lines are never hidden or muted (a highlight still lights them); notices are never touched.
    pub fn look(
        &self,
        m: &Message,
        ctx: &Ctx,
        chan: &str,
        tab_hidden: &HashSet<String>,
        crowd: &HashSet<String>,
        last: &mut String,
    ) -> u8 {
        if m.note.is_some() || m.extra.local || m.extra.send.is_some() {
            return 0;
        }
        if self.anon && m.extra.anon {
            return HIDDEN;
        }
        if m.user.is_empty() {
            return 0;
        }
        let who = key(&m.user);
        let me = ctx.me.iter().any(|n| key(n) == who);
        let ruled = if ctx.rules.is_empty() {
            Default::default()
        } else {
            ctx.rules.judge(m, chan)
        };
        let pingless = if !me && ctx.people.quiet_pings(m.platform, &who) {
            PINGLESS
        } else {
            0
        };
        if !me
            && (ctx.people.is_blocked(m.platform, &who)
                || tab_hidden.contains(&who)
                || in_crowd(crowd, m, &who)
                || self.quiet(m, &who)
                || ruled.verdict == Verdict::Hide
                || self.repeat(m, last))
        {
            return HIDDEN | pingless;
        }
        let mut v = pingless;
        if !me && ctx.people.is_muted(m.platform, &who, ctx.now) {
            v |= MUTED;
        }
        if ruled.verdict == Verdict::Mark && pingless == 0 {
            v |= MARKED | ruled.ink.map_or(0, |i| (i as u8 + 1) << INK_SHIFT);
            // a terminal has one sound, the bell: a rule that has one wants to be heard, like one that notifies
            if ruled.notify || ruled.sound.is_some() || ruled.custom {
                v |= NOTIFY;
            }
        }
        v
    }

    /// every line of the tab judged again, in order (a switch moved, a list changed).
    pub fn rejudge(&self, ch: &mut Channel, ctx: &Ctx) {
        let mut last = String::new();
        let chan = ch.rule_id();
        let only = ch.only;
        for m in ch.messages.iter_mut() {
            m.extra.look = self.look(m, ctx, &chan, &ch.hidden_users, &ch.crowd, &mut last);
            if other_leg(only, m) {
                m.extra.look |= HIDDEN;
            }
        }
        ch.last_text = last;
        // who the tab has heard is who is shown: a hidden person's name goes back to plain text
        ch.names = Default::default();
        for m in ch.messages.iter().filter(|m| !hidden(m)) {
            ch.names.note(m);
        }
    }
}

/// the tab shows one platform only (`Channel::only`) and this line is another's. your own and the app's
/// own lines stay.
pub fn other_leg(only: Option<crate::Platform>, m: &Message) -> bool {
    only.is_some_and(|p| p != m.platform) && !m.extra.local && m.extra.send.is_none()
}

/// is `who` on the tab's community mute list, by the line's platform or with none named.
fn in_crowd(crowd: &HashSet<String>, m: &Message, who: &str) -> bool {
    !crowd.is_empty()
        && (crowd.contains(who) || crowd.contains(&format!("{}:{who}", m.platform.id())))
}

/// who you are and who you silenced, for one judging.
pub struct Ctx<'a> {
    /// your own names: never filtered.
    pub me: &'a [String],
    pub people: &'a People,
    pub rules: &'a Rules,
    /// now, in ms (a timed mute ends).
    pub now: i64,
}

/// the colour of a highlighted line: an index into `rules::INKS`, None = the plain highlight.
pub fn mark_ink(look: u8) -> Option<usize> {
    if look & MARKED == 0 {
        return None;
    }
    usize::from((look & INK_MASK) >> INK_SHIFT).checked_sub(1)
}

/// may this line ping you at all? false for a sender you blocked or put on the no-pings list.
pub fn may_ping(m: &Message) -> bool {
    m.extra.look & PINGLESS == 0
}

/// did a highlight rule ask that this line ping you (notify, or a sound)?
pub fn notifies(m: &Message) -> bool {
    m.extra.look & NOTIFY != 0
}

/// is this line highlighted by a rule?
pub fn marked(m: &Message) -> bool {
    m.extra.look & MARKED != 0
}

/// is this line's sender muted (words stripped)?
pub fn muted(m: &Message) -> bool {
    m.extra.look & MUTED != 0
}

/// is this line hidden?
pub fn hidden(m: &Message) -> bool {
    m.extra.look & HIDDEN != 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Platform;

    fn line(user: &str, text: &str) -> Message {
        let mut m = Message {
            platform: Platform::Twitch,
            user: user.into(),
            text: text.into(),
            color: None,
            badges: Vec::new(),
            id: None,
            gone: None,
            reply_to: None,
            note: None,
            extra: Default::default(),
            emotes: None,
            tags: Vec::new(),
            heat: 0.0,
            uid: None,
        };
        m.extra.ts = 1;
        m
    }

    /// the three switches alone for one line: no lists, no rules, no tab hides.
    fn judge(f: &Filters, m: &Message, me: &[String], last: &mut String) -> u8 {
        let ctx = Ctx {
            me,
            people: &People::default(),
            rules: Rules::none(),
            now: 0,
        };
        f.look(m, &ctx, "", &HashSet::new(), &HashSet::new(), last)
    }

    fn all() -> Filters {
        Filters {
            anon: true,
            bots: true,
            cmds: true,
            dupes: true,
        }
    }

    #[test]
    fn an_anonymous_post_is_hidden_only_with_its_switch_even_with_no_name() {
        let mut post = line("", "hi from nobody");
        post.extra.anon = true;
        let mut last = String::new();
        assert_eq!(judge(&Filters::default(), &post, &[], &mut last), 0);
        let anon = Filters {
            anon: true,
            ..Filters::default()
        };
        assert_eq!(judge(&anon, &post, &[], &mut last), HIDDEN);
        assert_eq!(
            judge(&anon, &line("amy", "hi"), &[], &mut last),
            0,
            "a named line stays"
        );
    }

    #[test]
    fn nothing_is_hidden_by_default() {
        let f = Filters::default();
        let mut last = String::new();
        for m in [
            line("Nightbot", "hi"),
            line("a", "!so x"),
            line("a", "!so x"),
        ] {
            assert_eq!(judge(&f, &m, &[], &mut last), 0);
        }
    }

    #[test]
    fn bots_commands_and_repeats_are_three_switches() {
        let mut last = String::new();
        let bots = Filters {
            bots: true,
            ..Filters::default()
        };
        assert_eq!(
            judge(&bots, &line("@NightBot", "hi"), &[], &mut last),
            HIDDEN
        );
        assert_eq!(judge(&bots, &line("amy", "!hi"), &[], &mut last), 0);
        let cmds = Filters {
            cmds: true,
            ..Filters::default()
        };
        assert_eq!(judge(&cmds, &line("amy", "!hi"), &[], &mut last), HIDDEN);
        assert_eq!(judge(&cmds, &line("amy", "hi !"), &[], &mut last), 0);
        let dupes = Filters {
            dupes: true,
            ..Filters::default()
        };
        let mut last = String::new();
        assert_eq!(judge(&dupes, &line("a", "gg"), &[], &mut last), 0);
        assert_eq!(judge(&dupes, &line("b", "gg"), &[], &mut last), HIDDEN);
        assert_eq!(judge(&dupes, &line("b", "gg2"), &[], &mut last), 0);
        assert_eq!(
            judge(&dupes, &line("b", "gg"), &[], &mut last),
            0,
            "not the line right before"
        );
    }

    #[test]
    fn your_own_lines_and_events_are_never_hidden() {
        let f = all();
        let me = ["Me".to_string()];
        let mut last = "!x".to_string();
        assert_eq!(judge(&f, &line("me", "!x"), &me, &mut last), 0);
        let mut ev = line("nightbot", "!x");
        ev.note = Some(crate::Note {
            kind: crate::NoteKind::Sub,
            what: "subscribed".into(),
        });
        assert_eq!(judge(&f, &ev, &[], &mut last), 0);
        let mut local = line("nightbot", "!x");
        local.extra.local = true;
        assert_eq!(judge(&f, &local, &[], &mut last), 0);
    }

    #[test]
    fn a_switch_turned_off_brings_its_lines_back() {
        let mut ch = Channel::new("x", Platform::Twitch, 50);
        for (u, t) in [
            ("nightbot", "hi"),
            ("amy", "!so"),
            ("amy", "yo"),
            ("bob", "yo"),
        ] {
            ch.system(line(u, t));
        }
        let mut f = all();
        f.rejudge(
            &mut ch,
            &Ctx {
                me: &[],
                people: &People::default(),
                rules: Rules::none(),
                now: 0,
            },
        );
        let hid = |ch: &Channel| ch.messages.iter().map(hidden).collect::<Vec<_>>();
        assert_eq!(hid(&ch), [true, true, false, true]);
        f.bots = false;
        f.rejudge(
            &mut ch,
            &Ctx {
                me: &[],
                people: &People::default(),
                rules: Rules::none(),
                now: 0,
            },
        );
        assert_eq!(hid(&ch), [false, true, false, true]);
        f.dupes = false;
        f.cmds = false;
        f.rejudge(
            &mut ch,
            &Ctx {
                me: &[],
                people: &People::default(),
                rules: Rules::none(),
                now: 0,
            },
        );
        assert_eq!(hid(&ch), [false, false, false, false]);
    }

    fn ctx<'a>(me: &'a [String], people: &'a People, now: i64) -> Ctx<'a> {
        Ctx {
            me,
            people,
            rules: Rules::none(),
            now,
        }
    }

    #[test]
    fn a_name_on_the_community_list_hides_by_its_platform_or_with_none_named() {
        let f = Filters::default();
        let p = People::default();
        let crowd: HashSet<String> = ["kick:bob", "amy"].iter().map(|s| s.to_string()).collect();
        let judge = |who: &str, platform: crate::Platform| {
            let mut m = line(who, "hi");
            m.platform = platform;
            f.look(
                &m,
                &ctx(&[], &p, 0),
                "",
                &HashSet::new(),
                &crowd,
                &mut String::new(),
            )
        };
        assert_eq!(judge("Amy", crate::Platform::Twitch), HIDDEN);
        assert_eq!(judge("bob", crate::Platform::Kick), HIDDEN);
        assert_eq!(
            judge("bob", crate::Platform::Twitch),
            0,
            "another platform's bob"
        );
        assert_eq!(judge("cat", crate::Platform::Kick), 0);
    }

    fn look(f: &Filters, m: &Message, people: &People, now: i64, tab: &[&str]) -> u8 {
        let hide: HashSet<String> = tab.iter().map(|s| s.to_string()).collect();
        f.look(
            m,
            &ctx(&[], people, now),
            "",
            &hide,
            &HashSet::new(),
            &mut String::new(),
        )
    }

    #[test]
    fn a_blocked_person_is_gone_and_a_muted_one_loses_the_words() {
        let f = Filters::default();
        let mut p = People::default();
        p.block("twitch:troll");
        p.mute("twitch:amy", Some(100));
        assert_eq!(
            look(&f, &line("Troll", "hi"), &p, 0, &[]),
            HIDDEN | PINGLESS
        );
        assert_eq!(look(&f, &line("amy", "hi"), &p, 50, &[]), MUTED);
        assert_eq!(
            look(&f, &line("amy", "hi"), &p, 100, &[]),
            0,
            "a mute that ran out"
        );
        assert_eq!(look(&f, &line("bob", "hi"), &p, 0, &[]), 0);
    }

    #[test]
    fn a_noping_person_shows_whole_and_never_pings_or_lights_a_rule() {
        let f = Filters::default();
        let mut p = People::default();
        p.noping("twitch:amy");
        let mut rules = Rules::default();
        rules.add("1".into(), "highlight", None, "gg").unwrap();
        let ctx = Ctx {
            me: &[],
            people: &p,
            rules: &rules,
            now: 0,
        };
        let judge = |u: &str, t: &str| {
            f.look(
                &line(u, t),
                &ctx,
                "",
                &HashSet::new(),
                &HashSet::new(),
                &mut String::new(),
            )
        };
        assert_eq!(judge("amy", "gg"), PINGLESS, "shown, not lit, not muted");
        assert_eq!(
            judge("bob", "gg") & MARKED,
            MARKED,
            "everyone else still lights"
        );
        assert_eq!(judge("amy", "hi"), PINGLESS);
        let mut shown = line("amy", "hi");
        shown.extra.look = PINGLESS;
        assert!(!may_ping(&shown) && may_ping(&line("amy", "hi")));
        // on one platform only
        let mut kick = line("amy", "hi");
        kick.platform = Platform::Kick;
        assert_eq!(
            f.look(
                &kick,
                &ctx,
                "",
                &HashSet::new(),
                &HashSet::new(),
                &mut String::new()
            ),
            0
        );
        // never on yourself
        let me = ["Amy".to_string()];
        let own = Ctx { me: &me, ..ctx };
        assert_eq!(
            f.look(
                &line("amy", "hi"),
                &own,
                "",
                &HashSet::new(),
                &HashSet::new(),
                &mut String::new()
            ),
            0
        );
    }

    #[test]
    fn a_highlight_that_notifies_pings_unless_the_sender_is_on_no_pings() {
        let f = Filters::default();
        let mut people = People::default();
        let mut rules = Rules::default();
        rules.add("n".into(), "highlight", None, "gg").unwrap();
        let mut raw: serde_json::Value = serde_json::from_str(&rules.json()).unwrap();
        raw[0]["notify"] = serde_json::json!(true);
        let rules = Rules::parse(&raw.to_string()).unwrap();
        let me: Vec<String> = Vec::new();
        let look = |p: &People, who: &str| {
            let ctx = Ctx {
                me: &me,
                people: p,
                rules: &rules,
                now: 0,
            };
            f.look(
                &line(who, "gg wp"),
                &ctx,
                "",
                &HashSet::new(),
                &HashSet::new(),
                &mut String::new(),
            )
        };
        let v = look(&people, "amy");
        assert!(v & MARKED != 0 && v & NOTIFY != 0);
        assert!(people.noping("twitch:amy"));
        let v = look(&people, "amy");
        assert_eq!(v & (MARKED | NOTIFY), 0, "a no-pings person lights nothing");
    }

    #[test]
    fn hiding_in_one_tab_is_that_tabs_own() {
        let f = Filters::default();
        let p = People::default();
        assert_eq!(look(&f, &line("Troll", "hi"), &p, 0, &["troll"]), HIDDEN);
        assert_eq!(look(&f, &line("Troll", "hi"), &p, 0, &[]), 0);
    }

    #[test]
    fn you_are_never_silenced_by_your_own_lists() {
        let f = Filters::default();
        let mut p = People::default();
        p.block("me");
        p.mute("me", None);
        let me = ["Me".to_string()];
        let none = HashSet::new();
        let v = f.look(
            &line("me", "hi"),
            &ctx(&me, &p, 0),
            "",
            &none,
            &none,
            &mut String::new(),
        );
        assert_eq!(v, 0);
    }

    #[test]
    fn a_list_change_judges_the_lines_already_there_both_ways() {
        let mut ch = Channel::new("x", Platform::Twitch, 50);
        for u in ["troll", "amy"] {
            ch.system(line(u, "yo"));
        }
        let f = Filters::default();
        let mut p = People::default();
        p.block("troll");
        p.mute("amy", None);
        f.rejudge(&mut ch, &ctx(&[], &p, 0));
        assert_eq!(
            ch.messages.iter().map(|m| m.extra.look).collect::<Vec<_>>(),
            [HIDDEN | PINGLESS, MUTED]
        );
        f.rejudge(&mut ch, &ctx(&[], &People::default(), 0));
        assert!(ch.messages.iter().all(|m| m.extra.look == 0));
    }
}
