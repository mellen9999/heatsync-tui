//! what the chat hides. one verdict per line, decided here so every client says the same thing: the
//! desktop app's rules (its `model/filter.rs`): bots, `!commands` and repeats are three switches, all
//! off by default; your own lines are never hidden; a notice or an event is never filtered. the verdict
//! is kept on the line (`Extra::look`), so turning a switch off brings its lines back.

use crate::{Channel, Message};

/// the line is not shown.
pub const HIDDEN: u8 = 1;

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

    /// the verdict for one said line. `last` = the words of the line before it that was shown, for
    /// repeats (kept by the caller, per tab, and moved on here).
    pub fn judge(&self, m: &Message, me: &[String], last: &mut String) -> u8 {
        // notices, events, and what this app says about itself are never filtered
        if m.note.is_some() || m.extra.local || m.extra.send.is_some() || m.user.is_empty() {
            return 0;
        }
        let who = key(&m.user);
        if me.iter().any(|n| key(n) == who) {
            return 0;
        }
        if self.bots && BOTS.contains(&who.as_str()) {
            return HIDDEN;
        }
        if self.cmds && m.text.starts_with('!') {
            return HIDDEN;
        }
        if self.dupes && !m.text.is_empty() {
            if *last == m.text {
                return HIDDEN;
            }
            last.clone_from(&m.text);
        }
        0
    }

    /// every line of the tab judged again, in order (a switch moved, a list changed).
    pub fn rejudge(&self, ch: &mut Channel, me: &[String]) {
        let mut last = String::new();
        for m in ch.messages.iter_mut() {
            m.extra.look = self.judge(m, me, &mut last);
        }
        ch.last_text = last;
        ch.seq += 1;
    }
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

    fn all() -> Filters {
        Filters {
            bots: true,
            cmds: true,
            dupes: true,
        }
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
            assert_eq!(f.judge(&m, &[], &mut last), 0);
        }
    }

    #[test]
    fn bots_commands_and_repeats_are_three_switches() {
        let mut last = String::new();
        let bots = Filters {
            bots: true,
            ..Filters::default()
        };
        assert_eq!(bots.judge(&line("@NightBot", "hi"), &[], &mut last), HIDDEN);
        assert_eq!(bots.judge(&line("amy", "!hi"), &[], &mut last), 0);
        let cmds = Filters {
            cmds: true,
            ..Filters::default()
        };
        assert_eq!(cmds.judge(&line("amy", "!hi"), &[], &mut last), HIDDEN);
        assert_eq!(cmds.judge(&line("amy", "hi !"), &[], &mut last), 0);
        let dupes = Filters {
            dupes: true,
            ..Filters::default()
        };
        let mut last = String::new();
        assert_eq!(dupes.judge(&line("a", "gg"), &[], &mut last), 0);
        assert_eq!(dupes.judge(&line("b", "gg"), &[], &mut last), HIDDEN);
        assert_eq!(dupes.judge(&line("b", "gg2"), &[], &mut last), 0);
        assert_eq!(
            dupes.judge(&line("b", "gg"), &[], &mut last),
            0,
            "not the line right before"
        );
    }

    #[test]
    fn your_own_lines_and_events_are_never_hidden() {
        let f = all();
        let me = ["Me".to_string()];
        let mut last = "!x".to_string();
        assert_eq!(f.judge(&line("me", "!x"), &me, &mut last), 0);
        let mut ev = line("nightbot", "!x");
        ev.note = Some(crate::Note {
            kind: crate::NoteKind::Sub,
            what: "subscribed".into(),
        });
        assert_eq!(f.judge(&ev, &[], &mut last), 0);
        let mut local = line("nightbot", "!x");
        local.extra.local = true;
        assert_eq!(f.judge(&local, &[], &mut last), 0);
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
        f.rejudge(&mut ch, &[]);
        let hid = |ch: &Channel| ch.messages.iter().map(hidden).collect::<Vec<_>>();
        assert_eq!(hid(&ch), [true, true, false, true]);
        f.bots = false;
        f.rejudge(&mut ch, &[]);
        assert_eq!(hid(&ch), [false, true, false, true]);
        f.dupes = false;
        f.cmds = false;
        f.rejudge(&mut ch, &[]);
        assert_eq!(hid(&ch), [false, false, false, false]);
    }
}
