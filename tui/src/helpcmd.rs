//! `/help`: the command table printed into the tab you are in, as local rows. nothing here is sent
//! to a platform. the table is `heatsync_core::cmds::TABLE`, the same one the `/` list and the
//! parser read.

use crate::app::App;
use heatsync_core::cmds::{self, Group, Spec};
use heatsync_core::i18n::{tr, trf};

/// the row of one command: usage, then what it does.
fn row(s: &Spec) -> String {
    format!("  {}  {}", s.usage(), tr(s.desc))
}

/// the rows `/help` prints: every group with its commands, or the one command asked for (its
/// usage, what it does, its other names). Err = the word is no command, as the line to show.
pub(crate) fn rows(arg: Option<&str>) -> Result<Vec<String>, String> {
    let Some(word) = arg.map(|a| a.trim().trim_start_matches('/')) else {
        let mut out = Vec::new();
        for g in Group::ALL {
            out.push(tr(g.key()).to_string());
            out.extend(cmds::TABLE.iter().filter(|s| s.group == g).map(row));
        }
        // the way to say a word that starts with a slash
        out.push(format!("  {}", tr("slash.help_literal")));
        return Ok(out);
    };
    let Some(s) = cmds::find(word) else {
        return Err(unknown(&format!("/{}", word.to_lowercase())));
    };
    let mut out = vec![s.usage(), format!("  {}", tr(s.desc))];
    if !s.aliases.is_empty() {
        let names: Vec<String> = s.aliases.iter().map(|a| format!("/{a}")).collect();
        out.push(format!(
            "  {}",
            trf("slash.help_also", &[("names", &names.join(" "))])
        ));
    }
    Ok(out)
}

/// the plain line for a `/word` that is no command.
pub(crate) fn unknown(cmd: &str) -> String {
    trf("slash.unknown", &[("cmd", cmd)])
}

/// print the rows into the focused tab; a word that is no command is the status line instead.
/// true = printed (the box can be emptied).
pub(crate) fn run(app: &mut App, arg: Option<&str>) -> bool {
    match rows(arg) {
        Ok(rows) => {
            if let Some(ch) = app.channels.get_mut(app.focus) {
                for r in rows {
                    ch.system(crate::feed::note_row(ch.platform, &r));
                }
            }
            true
        }
        Err(line) => {
            app.status = Some(line);
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn help_lists_every_command_under_its_group_and_nothing_twice() {
        let all = rows(None).unwrap();
        for s in cmds::TABLE {
            assert_eq!(
                all.iter().filter(|r| **r == row(s)).count(),
                1,
                "{} is not listed exactly once",
                s.name
            );
        }
        for g in Group::ALL {
            assert!(all.iter().any(|r| r == tr(g.key())), "{g:?} has no heading");
        }
        // a group's commands sit between its heading and the next one
        let at = |t: &str| all.iter().position(|r| r == t).unwrap();
        assert!(at(tr(Group::Channels.key())) < at(&row(cmds::find("join").unwrap())));
        assert!(at(&row(cmds::find("join").unwrap())) < at(tr(Group::Tabs.key())));
    }

    #[test]
    fn help_ends_with_the_way_to_say_a_word_that_starts_with_a_slash() {
        let all = rows(None).unwrap();
        assert_eq!(
            all.last().unwrap(),
            "  //word  sends /word as plain chat",
            "the last row is the // rule"
        );
    }

    #[test]
    fn help_one_command_gives_usage_what_it_does_and_other_names() {
        let r = rows(Some("/J")).unwrap();
        assert_eq!(r[0], "/join <channel>");
        assert_eq!(r[1], format!("  {}", tr("slash.d_join")));
        assert!(r[2].contains("/j"));
        // by an alias too, and with no other names there is no third row
        assert_eq!(rows(Some("leave")).unwrap()[0], "/part [channel]");
        assert_eq!(rows(Some("mentions")).unwrap().len(), 2);
    }

    #[test]
    fn help_of_a_word_that_is_no_command_says_so() {
        assert_eq!(
            rows(Some("xyz")).unwrap_err(),
            "/xyz is not a command — /help lists them, //word says /word"
        );
    }
}
