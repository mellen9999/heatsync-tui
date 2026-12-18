//! the moderator panel's typed commands and what their answers say. everything here is pure: the
//! terminal parses a line into a [`Cmd`], sends it through the account's mod routes and words the answer.

pub mod modes;

use crate::cmds::{self, Route};
use crate::i18n::trf;

/// one panel command, parsed.
#[derive(Debug, PartialEq)]
pub enum Cmd {
    /// change one chat mode.
    Mode(modes::Set),
    /// say which chat modes are on.
    Modes,
}

/// a typed line that is a panel command: `Some(Ok)` when it parses, `Some(Err(usage))` when its
/// argument is wrong (the words say how it is typed), `None` for anything else.
pub fn parse(line: &str) -> Option<Result<Cmd, String>> {
    let body = line.trim().strip_prefix('/')?;
    if body.starts_with('/') {
        return None; // `//x` is an escaped literal
    }
    let (verb, arg) = body.split_once(char::is_whitespace).unwrap_or((body, ""));
    let spec = cmds::find(verb).filter(|s| s.route == Route::Panel)?;
    let usage = || Err(trf("panel.usage", &[("usage", &spec.usage())]));
    let arg = arg.trim();
    Some(match spec.name {
        "slow" | "followers" | "emoteonly" | "subscribers" | "unique" => {
            let off_verb = verb.to_lowercase().ends_with("off");
            match modes::change(spec.name, off_verb, arg) {
                Some(set) => Ok(Cmd::Mode(set)),
                None => usage(),
            }
        }
        "modes" if arg.is_empty() => Ok(Cmd::Modes),
        _ => usage(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use modes::{Mode, Set};

    fn ok(line: &str) -> Cmd {
        parse(line).expect(line).expect(line)
    }

    #[test]
    fn the_mode_commands_and_their_short_names_parse() {
        assert_eq!(ok("/slow 45"), Cmd::Mode(Set::new(Mode::Slow, Some(45))));
        assert_eq!(ok("/SLOW off"), Cmd::Mode(Set::new(Mode::Slow, None)));
        assert_eq!(ok("/slowoff"), Cmd::Mode(Set::new(Mode::Slow, None)));
        assert_eq!(
            ok("/followers 1h"),
            Cmd::Mode(Set::new(Mode::Followers, Some(60)))
        );
        assert_eq!(ok("/subs"), Cmd::Mode(Set::new(Mode::Subs, Some(0))));
        assert_eq!(ok("/r9k off"), Cmd::Mode(Set::new(Mode::Unique, None)));
        assert_eq!(ok("/emoteonlyoff"), Cmd::Mode(Set::new(Mode::Emote, None)));
        assert_eq!(ok("/modes"), Cmd::Modes);
    }

    #[test]
    fn a_wrong_argument_says_how_the_command_is_typed() {
        assert_eq!(
            parse("/slow soon"),
            Some(Err("usage: /slow [seconds|off]".to_string()))
        );
        assert_eq!(parse("/modes now"), Some(Err("usage: /modes".to_string())));
    }

    #[test]
    fn nothing_else_is_a_panel_command() {
        for l in ["hello", "//slow 5", "/ban x", "/join x", "/", "/slowpoke"] {
            assert_eq!(parse(l), None, "{l}");
        }
    }
}
