//! the moderator panel's typed commands and what their answers say. everything here is pure: the
//! terminal parses a line into a [`Cmd`], sends it through the account's mod routes and words the answer.

pub mod modes;
pub mod tools;

use crate::cmds::{self, Route};
use crate::i18n::trf;

/// one panel command, parsed.
#[derive(Debug, PartialEq)]
pub enum Cmd {
    /// change one chat mode.
    Mode(modes::Set),
    /// say which chat modes are on.
    Modes,
    /// shield mode on or off; `None` flips it.
    Shield(Option<bool>),
    /// a twitch warning the person must accept before chatting again.
    Warn { user: String, reason: String },
    /// an announcement in chat, in one of twitch's colours.
    Announce { color: &'static str, text: String },
    /// a shoutout to another channel (it must be live).
    Shoutout(String),
    /// give or take a role in the broadcaster's own channel.
    Role { role: Role, user: String, add: bool },
}

/// the two roles a broadcaster hands out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Vip,
    Mod,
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
        "shield" => tools::shield(arg)
            .map(Cmd::Shield)
            .ok_or(())
            .or_else(|_| usage()),
        "warn" => tools::warn(arg)
            .map(|(user, reason)| Cmd::Warn { user, reason })
            .ok_or(())
            .or_else(|_| usage()),
        "shoutout" => tools::one_login(arg)
            .map(Cmd::Shoutout)
            .ok_or(())
            .or_else(|_| usage()),
        "vip" | "unvip" | "mod" | "unmod" => tools::one_login(arg)
            .map(|user| Cmd::Role {
                role: if spec.name.ends_with("vip") {
                    Role::Vip
                } else {
                    Role::Mod
                },
                user,
                add: !spec.name.starts_with("un"),
            })
            .ok_or(())
            .or_else(|_| usage()),
        "announce" => match tools::announce(arg) {
            Ok((color, text)) => Ok(Cmd::Announce { color, text }),
            Err(Some(long)) => Err(long.to_string()),
            Err(None) => usage(),
        },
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
    fn shield_warn_announce_and_shoutout_parse() {
        assert_eq!(ok("/shield"), Cmd::Shield(None));
        assert_eq!(ok("/shield off"), Cmd::Shield(Some(false)));
        assert_eq!(
            ok("/warn @Bob be nice"),
            Cmd::Warn {
                user: "bob".into(),
                reason: "be nice".into()
            }
        );
        assert_eq!(ok("/so Forsen"), Cmd::Shoutout("forsen".into()));
        assert_eq!(ok("/shoutout forsen"), Cmd::Shoutout("forsen".into()));
        assert_eq!(
            ok("/announce orange raid at 8"),
            Cmd::Announce {
                color: "orange",
                text: "raid at 8".into()
            }
        );
        for (line, usage) in [
            ("/shield maybe", "usage: /shield [on|off]"),
            ("/warn bob", "usage: /warn <user> <reason>"),
            ("/shoutout a b", "usage: /shoutout <user>"),
            (
                "/announce",
                "usage: /announce [primary|blue|green|orange|purple] <text>",
            ),
        ] {
            assert_eq!(parse(line), Some(Err(usage.to_string())), "{line}");
        }
        assert!(parse(&format!("/announce {}", "x".repeat(501)))
            .unwrap()
            .is_err());
    }

    #[test]
    fn the_four_role_commands_name_who_and_which_way() {
        let role = |role, user: &str, add| Cmd::Role {
            role,
            user: user.into(),
            add,
        };
        assert_eq!(ok("/vip @Bob"), role(Role::Vip, "bob", true));
        assert_eq!(ok("/unvip bob"), role(Role::Vip, "bob", false));
        assert_eq!(ok("/MOD bob"), role(Role::Mod, "bob", true));
        assert_eq!(ok("/unmod bob"), role(Role::Mod, "bob", false));
        for (line, usage) in [
            ("/vip", "usage: /vip <user>"),
            ("/unmod a b", "usage: /unmod <user>"),
            ("/mod b.o.b", "usage: /mod <user>"),
        ] {
            assert_eq!(parse(line), Some(Err(usage.to_string())), "{line}");
        }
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
