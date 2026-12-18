//! a twitch room's chat modes: slow, followers-only, subscribers-only, emote-only, unique chat. what is
//! typed (`/slow 30`, `/followers 10m`, `/emoteonly off`) becomes one [`Set`]; the account's mod route
//! takes it in helix's names. pure: no network, no terminal.

use serde_json::{json, Value};

use crate::i18n::{tr, trf};

/// helix's bounds: slow 3 to 120 seconds, followers-only up to 90 days (in minutes).
pub const SLOW_MIN: u32 = 3;
pub const SLOW_MAX: u32 = 120;
pub const SLOW_DEFAULT: u32 = 30;
pub const FOLLOW_MAX: u32 = 129_600;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Emote,
    Followers,
    Subs,
    Slow,
    Unique,
}

impl Mode {
    fn label(self) -> &'static str {
        tr(match self {
            Mode::Emote => "panel.mode_emote",
            Mode::Followers => "panel.mode_followers",
            Mode::Subs => "panel.mode_subs",
            Mode::Slow => "panel.mode_slow",
            Mode::Unique => "panel.mode_unique",
        })
    }
}

/// one change: a mode on (with its number: seconds for slow, minutes for followers, 0 for the plain
/// switches) or off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Set {
    pub mode: Mode,
    pub on: Option<u32>,
}

impl Set {
    /// clamped to what twitch takes.
    pub fn new(mode: Mode, on: Option<u32>) -> Set {
        let on = match mode {
            Mode::Slow => on.filter(|n| *n > 0).map(|n| n.clamp(SLOW_MIN, SLOW_MAX)),
            Mode::Followers => on.map(|n| n.min(FOLLOW_MAX)),
            _ => on.map(|_| 0),
        };
        Set { mode, on }
    }

    /// the `settings` of the route's body, in helix's names (a wait rides only with its mode on).
    pub fn body(self) -> Value {
        match (self.mode, self.on) {
            (Mode::Emote, on) => json!({ "emote_mode": on.is_some() }),
            (Mode::Subs, on) => json!({ "subscriber_mode": on.is_some() }),
            (Mode::Unique, on) => json!({ "unique_chat_mode": on.is_some() }),
            (Mode::Slow, Some(n)) => json!({ "slow_mode": true, "slow_mode_wait_time": n }),
            (Mode::Slow, None) => json!({ "slow_mode": false }),
            (Mode::Followers, Some(n)) => {
                json!({ "follower_mode": true, "follower_mode_duration": n })
            }
            (Mode::Followers, None) => json!({ "follower_mode": false }),
        }
    }

    /// what was done, in words: "slow mode on (30s)", "followers-only on (10m)", "emote-only off".
    pub fn done(self) -> String {
        let mode = self.mode.label();
        match (self.mode, self.on) {
            (_, None) => trf("panel.mode_off", &[("mode", mode)]),
            (Mode::Slow, Some(n)) => trf(
                "panel.mode_on_secs",
                &[("mode", mode), ("n", &n.to_string())],
            ),
            (Mode::Followers, Some(0)) => trf("panel.mode_on_any", &[("mode", mode)]),
            (Mode::Followers, Some(n)) => trf(
                "panel.mode_on_span",
                &[("mode", mode), ("span", &minutes(n))],
            ),
            (_, Some(_)) => trf("panel.mode_on", &[("mode", mode)]),
        }
    }
}

/// 90 → "1h 30m", 1440 → "1d", 0 → "0m".
pub fn minutes(n: u32) -> String {
    let (d, h, m) = (n / 1440, n % 1440 / 60, n % 60);
    let parts: Vec<String> = [(d, "d"), (h, "h"), (m, "m")]
        .into_iter()
        .filter(|(v, _)| *v > 0)
        .map(|(v, u)| format!("{v}{u}"))
        .collect();
    if parts.is_empty() {
        "0m".into()
    } else {
        parts.join(" ")
    }
}

/// a typed length: seconds for slow (bare = seconds; s, m, h), minutes for followers-only (bare =
/// minutes; m, h, d, w; seconds round up to a minute). `None` = not a length.
fn length(arg: &str, slow: bool) -> Option<u32> {
    let a = arg.trim();
    let digits = a.bytes().take_while(u8::is_ascii_digit).count();
    let n: u64 = a.get(..digits)?.parse().ok()?;
    let unit = a[digits..].trim();
    let each: u64 = match (slow, unit) {
        (true, "" | "s") => 1,
        (true, "m") => 60,
        (true, "h") => 3600,
        (false, "" | "m") => 1,
        (false, "h") => 60,
        (false, "d") => 1440,
        (false, "w") => 10_080,
        (false, "s") => return Some(n.div_ceil(60).min(u64::from(FOLLOW_MAX)) as u32),
        _ => return None,
    };
    let cap = if slow { 86_400 } else { u64::from(FOLLOW_MAX) };
    Some(n.saturating_mul(each).min(cap) as u32)
}

/// the change a mode command asks for: `name` is the command's own name (`slow`, `followers`,
/// `emoteonly`, `subscribers`, `unique`), `off` is set when the typed verb already says off
/// (`slowoff`). `None` = the argument is not one this command takes.
pub fn change(name: &str, off_verb: bool, arg: &str) -> Option<Set> {
    let mode = match name {
        "slow" => Mode::Slow,
        "followers" => Mode::Followers,
        "emoteonly" => Mode::Emote,
        "subscribers" => Mode::Subs,
        "unique" => Mode::Unique,
        _ => return None,
    };
    let arg = arg.trim().to_lowercase();
    if off_verb || arg == "off" {
        return Some(Set::new(mode, None));
    }
    let on = match mode {
        _ if arg.is_empty() || arg == "on" => {
            Some(if mode == Mode::Slow { SLOW_DEFAULT } else { 0 })
        }
        Mode::Slow => length(&arg, true),
        Mode::Followers => length(&arg, false),
        _ => None,
    }?;
    // a slow of zero seconds is slow mode off
    Some(match (mode, on) {
        (Mode::Slow, 0) => Set::new(mode, None),
        _ => Set::new(mode, Some(on)),
    })
}

/// the modes a room has now, from the route's chat settings answer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modes {
    pub slow: Option<u32>,
    pub followers: Option<u32>,
    pub subs: bool,
    pub emote: bool,
    pub unique: bool,
}

impl Modes {
    /// `None` when the answer is not chat settings at all (no field of them is there).
    pub fn read(v: &Value) -> Option<Modes> {
        let flag = |k: &str| v.get(k).and_then(Value::as_bool);
        let secs = |k: &str| {
            v.get(k)
                .and_then(Value::as_u64)
                .map(|n| n.min(u64::from(u32::MAX)) as u32)
        };
        flag("slow_mode")?;
        Some(Modes {
            slow: flag("slow_mode")
                .unwrap_or(false)
                .then(|| secs("slow_mode_wait_time").unwrap_or(0)),
            followers: flag("follower_mode")
                .unwrap_or(false)
                .then(|| secs("follower_mode_duration").unwrap_or(0).min(FOLLOW_MAX)),
            subs: flag("subscriber_mode").unwrap_or(false),
            emote: flag("emote_mode").unwrap_or(false),
            unique: flag("unique_chat_mode").unwrap_or(false),
        })
    }

    /// the ones that are on, one phrase each, in a fixed order.
    pub fn words(&self) -> Vec<String> {
        let on = |m: Mode, n: u32| Set::new(m, Some(n)).done();
        let mut out = Vec::new();
        if let Some(n) = self.slow {
            out.push(on(Mode::Slow, n.max(SLOW_MIN)));
        }
        if let Some(n) = self.followers {
            out.push(on(Mode::Followers, n));
        }
        for (flag, mode) in [
            (self.subs, Mode::Subs),
            (self.emote, Mode::Emote),
            (self.unique, Mode::Unique),
        ] {
            if flag {
                out.push(on(mode, 0));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(name: &str, arg: &str) -> Set {
        change(name, false, arg).expect(arg)
    }

    #[test]
    fn a_typed_length_is_read_in_the_unit_each_mode_counts_in() {
        assert_eq!(
            ok("slow", ""),
            Set {
                mode: Mode::Slow,
                on: Some(30)
            }
        );
        assert_eq!(
            ok("slow", "2m"),
            Set {
                mode: Mode::Slow,
                on: Some(120)
            }
        );
        assert_eq!(
            ok("slow", "1"),
            Set {
                mode: Mode::Slow,
                on: Some(3)
            }
        );
        assert_eq!(
            ok("slow", "9999"),
            Set {
                mode: Mode::Slow,
                on: Some(120)
            }
        );
        assert_eq!(
            ok("slow", "off"),
            Set {
                mode: Mode::Slow,
                on: None
            }
        );
        assert_eq!(
            ok("slow", "0"),
            Set {
                mode: Mode::Slow,
                on: None
            }
        );
        assert_eq!(
            ok("followers", ""),
            Set {
                mode: Mode::Followers,
                on: Some(0)
            }
        );
        assert_eq!(
            ok("followers", "10m"),
            Set {
                mode: Mode::Followers,
                on: Some(10)
            }
        );
        assert_eq!(
            ok("followers", "1d"),
            Set {
                mode: Mode::Followers,
                on: Some(1440)
            }
        );
        assert_eq!(
            ok("followers", "2w"),
            Set {
                mode: Mode::Followers,
                on: Some(20_160)
            }
        );
        assert_eq!(
            ok("followers", "90s"),
            Set {
                mode: Mode::Followers,
                on: Some(2)
            }
        );
        assert_eq!(
            ok("followers", "99w"),
            Set {
                mode: Mode::Followers,
                on: Some(FOLLOW_MAX)
            }
        );
        assert_eq!(
            ok("emoteonly", ""),
            Set {
                mode: Mode::Emote,
                on: Some(0)
            }
        );
        assert_eq!(
            ok("unique", "off"),
            Set {
                mode: Mode::Unique,
                on: None
            }
        );
        assert_eq!(
            change("subscribers", true, "ignored"),
            Some(Set::new(Mode::Subs, None))
        );
    }

    #[test]
    fn a_word_that_is_no_length_is_no_change() {
        for (n, a) in [
            ("slow", "soon"),
            ("slow", "1d"),
            ("slow", "-5"),
            ("followers", "1x"),
            ("followers", "-1"),
            ("emoteonly", "5"),
            ("subscribers", "30"),
            ("nope", ""),
        ] {
            assert_eq!(change(n, false, a), None, "{n} {a}");
        }
    }

    #[test]
    fn the_body_is_helix_names_with_a_wait_only_when_the_mode_is_on() {
        assert_eq!(
            Set::new(Mode::Slow, Some(30)).body(),
            json!({"slow_mode": true, "slow_mode_wait_time": 30})
        );
        assert_eq!(
            Set::new(Mode::Slow, None).body(),
            json!({"slow_mode": false})
        );
        assert_eq!(
            Set::new(Mode::Followers, Some(0)).body(),
            json!({"follower_mode": true, "follower_mode_duration": 0})
        );
        assert_eq!(
            Set::new(Mode::Followers, None).body(),
            json!({"follower_mode": false})
        );
        assert_eq!(
            Set::new(Mode::Emote, Some(7)).body(),
            json!({"emote_mode": true})
        );
        assert_eq!(
            Set::new(Mode::Subs, None).body(),
            json!({"subscriber_mode": false})
        );
        assert_eq!(
            Set::new(Mode::Unique, Some(0)).body(),
            json!({"unique_chat_mode": true})
        );
    }

    #[test]
    fn what_was_done_reads_in_plain_words() {
        assert_eq!(Set::new(Mode::Slow, Some(30)).done(), "slow mode on (30s)");
        assert_eq!(
            Set::new(Mode::Followers, Some(90)).done(),
            "followers-only on (1h 30m)"
        );
        assert_eq!(
            Set::new(Mode::Followers, Some(0)).done(),
            "followers-only on (any follower)"
        );
        assert_eq!(Set::new(Mode::Emote, None).done(), "emote-only off");
        assert_eq!(Set::new(Mode::Unique, Some(0)).done(), "unique chat on");
        assert_eq!(minutes(0), "0m");
        assert_eq!(minutes(1440 + 61), "1d 1h 1m");
    }

    #[test]
    fn the_rooms_modes_are_read_from_helixs_answer() {
        let all = json!({"slow_mode": true, "slow_mode_wait_time": 10, "follower_mode": true,
            "follower_mode_duration": 60, "subscriber_mode": true, "emote_mode": true,
            "unique_chat_mode": true});
        let m = Modes::read(&all).unwrap();
        assert_eq!(
            m,
            Modes {
                slow: Some(10),
                followers: Some(60),
                subs: true,
                emote: true,
                unique: true
            }
        );
        assert_eq!(
            m.words(),
            [
                "slow mode on (10s)",
                "followers-only on (1h)",
                "subs-only on",
                "emote-only on",
                "unique chat on"
            ]
        );
        let none = json!({"slow_mode": false, "slow_mode_wait_time": null, "follower_mode": false,
            "follower_mode_duration": null, "subscriber_mode": false, "emote_mode": false,
            "unique_chat_mode": false});
        assert!(Modes::read(&none).unwrap().words().is_empty());
        // an answer that is not chat settings is not read as "nothing on"
        assert_eq!(Modes::read(&json!({"error": "x"})), None);
        assert_eq!(Modes::read(&Value::Null), None);
    }
}
