//! `/rule`: hide or light up lines that hold a word or phrase (the desktop's rules, the keyword kind).
//! the list lives in the `rules` line of `~/.config/heatsync/filters`; the rules themselves are core's.

use crate::app::App;
use heatsync_core::i18n::{tr, trf};
use heatsync_core::people::People;
use heatsync_core::rules::Rules;
use heatsync_core::slash::RuleCmd;

/// the rules a file holds. a line that is not a rule list reads as none (and is written back as it was
/// the next time something else changes, never silently rewritten here).
pub(crate) fn load(people: &People) -> Rules {
    Rules::parse(people.rules_text()).unwrap_or_default()
}

/// a rule id of our own: the time and the place in the list, like the desktop's.
fn id(app: &App) -> String {
    id_at(app.rules.len())
}

pub(crate) fn id_at(place: usize) -> String {
    format!("tui{:x}{place:x}", crate::clock::now_ms())
}

pub(crate) fn run(app: &mut App, cmd: RuleCmd) {
    let done = match cmd {
        RuleCmd::List => {
            let rows = app.rules.describe(
                tr("rule.state_off"),
                tr("rule.state_other"),
                tr("rule.state_pings"),
            );
            app.status = Some(if rows.is_empty() {
                tr("rule.none").into()
            } else {
                rows.join(" · ")
            });
            return;
        }
        RuleCmd::Add(action, ink, phrase) => {
            let id = id(app);
            match app.rules.add(id, &action, ink.as_deref(), &phrase) {
                Ok(()) => trf("rule.added", &[("n", &app.rules.len().to_string())]),
                Err(why) => {
                    app.status = Some(tr(why).into());
                    return;
                }
            }
        }
        RuleCmd::Del(k) => keep(app.rules.remove(&k), "rule.removed"),
        RuleCmd::Enable(k, on) => keep(
            app.rules.enable(&k, on),
            if on { "rule.on" } else { "rule.off" },
        ),
        RuleCmd::Notify(k, on) => match app.rules.set_notify(&k, on) {
            Ok(()) => tr(if on {
                "rule.pings_on"
            } else {
                "rule.pings_off"
            })
            .into(),
            Err(why) => {
                app.status = Some(tr(why).into());
                return;
            }
        },
        RuleCmd::Shift(k, up) => keep(
            app.rules.shift(&k, up),
            if up { "rule.up" } else { "rule.down" },
        ),
    };
    if done.is_empty() {
        app.status = Some(tr("rule.no_such").into());
        return;
    }
    save(app);
    app.status = Some(done);
}

/// the list into the filters file and out to the account.
pub(crate) fn save(app: &mut App) {
    app.people.set_rules_text(if app.rules.is_empty() {
        String::new()
    } else {
        app.rules.json()
    });
    crate::people::changed(app);
    crate::rulesync::push(app);
}

/// the words if the change happened, nothing if the rule is not there.
fn keep(did: bool, key: &str) -> String {
    if did {
        tr(key).into()
    } else {
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filters::tests::say;
    use heatsync_core::filter::{hidden, mark_ink, marked};
    use heatsync_core::slash::{parse, Cmd};

    fn rule(app: &mut App, line: &str) {
        let Cmd::Rule(c) = parse(line) else {
            panic!("not a rule: {line}")
        };
        run(app, c);
    }

    fn state(app: &App) -> Vec<(bool, Option<usize>)> {
        app.channels[0]
            .messages
            .iter()
            .map(|m| (hidden(m), mark_ink(m.extra.look)))
            .collect()
    }

    #[test]
    fn a_hide_rule_takes_the_lines_away_now_and_off_brings_them_back() {
        let mut a = crate::special::tests::app();
        say(&mut a, "amy", "big spoiler here");
        say(&mut a, "bob", "hello");
        rule(&mut a, "/rule add hide spoiler");
        assert_eq!(state(&a), [(true, None), (false, None)]);
        say(&mut a, "amy", "another Spoiler");
        assert!(hidden(&a.channels[0].messages[2]), "and the ones after");
        rule(&mut a, "/rule off 1");
        assert!(a.channels[0].messages.iter().all(|m| !hidden(m)));
    }

    #[test]
    fn a_highlight_lights_the_line_in_its_colour() {
        let mut a = crate::special::tests::app();
        say(&mut a, "amy", "gg wp");
        rule(&mut a, "/rule add highlight red gg");
        assert_eq!(state(&a), [(false, Some(0))]);
        rule(&mut a, "/rule add highlight green wp");
        rule(&mut a, "/rule up 2");
        say(&mut a, "amy", "gg wp");
        assert_eq!(
            state(&a)[1],
            (false, Some(1)),
            "the first rule in the list lights it"
        );
        rule(&mut a, "/rule del 1");
        rule(&mut a, "/rule del 1");
        assert!(a.channels[0].messages.iter().all(|m| !marked(m)));
    }

    // a word alert that pings, made in the terminal: the line lands in mentions the way a notifying rule
    // from the account does, and the rule goes back to the account with its switch
    #[test]
    fn a_highlight_made_to_notify_pings_and_off_stops_it() {
        use crate::layout::pings_me;
        let mut a = crate::special::tests::app();
        a.me = vec!["me_own".into()];
        rule(&mut a, "/rule add highlight gg");
        say(&mut a, "amy", "gg wp");
        assert!(
            !pings_me(&a.channels[0].messages[0], a.names()),
            "a light only"
        );
        rule(&mut a, "/rule notify 1 on");
        assert_eq!(a.status.as_deref(), Some(tr("rule.pings_on")));
        assert!(
            pings_me(&a.channels[0].messages[0], a.names()),
            "the line on screen pings at once"
        );
        say(&mut a, "amy", "gg again");
        assert!(pings_me(&a.channels[0].messages[1], a.names()));
        assert!(a.rules.json().contains(r#""notify":true"#));
        rule(&mut a, "/rule notify 1 off");
        assert_eq!(a.status.as_deref(), Some(tr("rule.pings_off")));
        assert!(!pings_me(&a.channels[0].messages[1], a.names()));
        // a hide cannot, and a number that is not there says so; neither changes the list
        rule(&mut a, "/rule add hide spoiler");
        rule(&mut a, "/rule notify 2 on");
        assert_eq!(a.status.as_deref(), Some(tr("rule.notify_hide")));
        rule(&mut a, "/rule notify 9 on");
        assert_eq!(a.status.as_deref(), Some(tr("rule.no_such")));
        assert!(!a.rules.json().contains("notify"));
    }

    #[test]
    fn a_hide_rule_never_hides_your_own_line_and_a_highlight_still_lights_it() {
        let mut a = crate::special::tests::app();
        a.me = vec!["me_own".into()];
        rule(&mut a, "/rule add highlight cyan secret");
        say(&mut a, "me_own", "a secret");
        assert_eq!(state(&a), [(false, Some(5))]);
        // like the desktop: a hide rule that matches your line keeps the highlight off it, and never hides it
        rule(&mut a, "/rule add hide secret");
        say(&mut a, "me_own", "a secret");
        say(&mut a, "amy", "a secret");
        assert_eq!(state(&a), [(false, None), (false, None), (true, None)]);
    }

    #[test]
    fn the_rules_are_kept_in_the_file_text_and_list_and_say_what_is_wrong() {
        let mut a = crate::special::tests::app();
        rule(&mut a, "/rule");
        assert_eq!(a.status.as_deref(), Some(tr("rule.none")));
        rule(&mut a, "/rule add highlight gg");
        rule(&mut a, "/rule add hide boo");
        assert!(a.people.render().contains("rules [{"));
        assert_eq!(load(&a.people).len(), 2);
        rule(&mut a, "/rule");
        assert!(a
            .status
            .as_deref()
            .is_some_and(|s| s.starts_with("1 highlight yellow gg · 2 hide boo")));
        rule(&mut a, "/rule del 9");
        assert_eq!(a.status.as_deref(), Some(tr("rule.no_such")));
        rule(&mut a, "/rule del 1");
        rule(&mut a, "/rule del 1");
        assert!(
            !a.people.render().contains("rules"),
            "an empty list leaves no line"
        );
    }
}
