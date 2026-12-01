//! the chat filters in the app: a switch flips, every tab is judged again, the cursor skips hidden lines.
//! the rules themselves live in core (`heatsync_core::filter`), one law for every client.

use crate::app::App;
use heatsync_core::filter::{self, Switch};
use heatsync_core::i18n::{tr, trf};
use heatsync_core::scroll;

/// flip a switch, bring every tab's lines in line with it, say what it is now.
pub(crate) fn toggle(app: &mut App, sw: Switch) {
    let on = app.filters.toggle(sw);
    refilter(app);
    let name = tr(sw.word());
    let key = if on {
        "input.status_hide_on"
    } else {
        "input.status_hide_off"
    };
    app.status = Some(trf(key, &[("what", name)]));
}

/// every tab judged again (a switch moved).
pub(crate) fn refilter(app: &mut App) {
    let f = app.filters;
    let ctx = filter::Ctx {
        me: &app.me,
        people: &app.people,
        rules: &app.rules,
        now: crate::clock::now_ms(),
    };
    for ch in app.channels.iter_mut() {
        f.rejudge(ch, &ctx);
    }
}

/// the message cursor one step (or `d` steps) on, never resting on a hidden line. a walk that finds
/// only hidden lines that way stays where it was.
pub(crate) fn step_cursor(app: &mut App, d: i64) {
    let Some(ch) = app.channels.get(app.focus) else {
        return;
    };
    let (seq, len, from) = (ch.seq, ch.messages.len(), app.cursor);
    let shown = |abs: u64| {
        scroll::index_of(seq, len, abs)
            .and_then(|i| ch.messages.get(i))
            .is_some_and(|m| !filter::hidden(m))
    };
    let mut at = scroll::step(seq, len, from, d);
    let dir = if d < 0 { -1 } else { 1 };
    while !shown(at) {
        let next = scroll::step(seq, len, at, dir);
        if next == at {
            at = from;
            break;
        }
        at = next;
    }
    app.cursor = at;
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use heatsync_core::proto::Event;
    use heatsync_core::Unread;

    pub(crate) fn say(app: &mut App, user: &str, text: &str) {
        let raw = format!(
            r#"{{"type":"irc:message","channel":"xqc","message":{{"username":"{user}","displayName":"{user}","content":"{text}"}}}}"#
        );
        let Event::Chat(l) = heatsync_core::proto::parse(&raw) else {
            panic!("not a chat line")
        };
        crate::feed::deliver(app, l, 1);
    }

    fn shown(app: &App) -> Vec<String> {
        app.channels[0]
            .messages
            .iter()
            .filter(|m| !filter::hidden(m))
            .map(|m| m.text.clone())
            .collect()
    }

    #[test]
    fn nothing_is_hidden_until_a_switch_is_on() {
        let mut a = crate::special::tests::app();
        say(&mut a, "nightbot", "hi");
        say(&mut a, "bob", "!so x");
        say(&mut a, "bob", "!so x");
        assert_eq!(shown(&a).len(), 3);
    }

    #[test]
    fn a_hidden_line_is_not_unread() {
        let mut a = crate::special::tests::app();
        a.filters.cmds = true;
        say(&mut a, "bob", "!x");
        assert_eq!(a.channels[0].unread(), Unread::None);
        say(&mut a, "bob", "hi");
        assert_eq!(a.channels[0].unread(), Unread::Chat);
    }

    #[test]
    fn the_stripe_keeps_alternating_over_the_shown_lines() {
        let mut a = crate::special::tests::app();
        a.filters.cmds = true;
        say(&mut a, "bob", "one");
        say(&mut a, "bob", "!x");
        say(&mut a, "bob", "two");
        let m = &a.channels[0].messages;
        assert_ne!(m[0].extra.stripe, m[2].extra.stripe);
    }

    #[test]
    fn a_hidden_line_aimed_at_me_still_pings() {
        let mut a = crate::special::tests::app();
        a.me = vec!["mellen".into()];
        a.filters.cmds = true;
        say(&mut a, "bob", "!so @mellen");
        assert!(filter::hidden(&a.channels[0].messages[0]));
        assert_eq!(a.channels[0].unread(), Unread::Ping);
    }

    #[test]
    fn my_own_line_is_never_hidden() {
        let mut a = crate::special::tests::app();
        a.me = vec!["mellen".into()];
        a.filters.cmds = true;
        a.filters.dupes = true;
        say(&mut a, "mellen", "!so x");
        say(&mut a, "mellen", "!so x");
        assert_eq!(shown(&a).len(), 2);
    }

    #[test]
    fn a_switch_judges_the_lines_already_there_both_ways() {
        let mut a = crate::special::tests::app();
        say(&mut a, "nightbot", "hi");
        say(&mut a, "bob", "yo");
        toggle(&mut a, Switch::Bots);
        assert_eq!(shown(&a), vec!["yo"]);
        toggle(&mut a, Switch::Bots);
        assert_eq!(shown(&a), vec!["hi", "yo"]);
    }

    #[test]
    fn the_cursor_steps_over_hidden_lines() {
        let mut a = crate::special::tests::app();
        a.filters.cmds = true;
        say(&mut a, "bob", "a");
        say(&mut a, "bob", "!b");
        say(&mut a, "bob", "!c");
        say(&mut a, "bob", "d");
        let ch = &a.channels[0];
        a.cursor = heatsync_core::scroll::abs_of(ch.seq, ch.messages.len(), 3);
        step_cursor(&mut a, -1);
        let ch = &a.channels[0];
        let i = heatsync_core::scroll::index_of(ch.seq, ch.messages.len(), a.cursor);
        assert_eq!(i, Some(0));
        step_cursor(&mut a, -1);
        let ch = &a.channels[0];
        assert_eq!(
            heatsync_core::scroll::index_of(ch.seq, ch.messages.len(), a.cursor),
            Some(0)
        );
    }
}
