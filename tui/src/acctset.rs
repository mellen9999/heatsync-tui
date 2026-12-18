//! the account's synced settings (`GET /api/cli/settings`, read-only for a terminal login), read once at
//! start. only the ones the terminal has an equal of are taken (`MAP`); the rest of the blob is none of
//! its business. the config file stays the terminal's own word: a key written there (or toggled here
//! since the account answered) is this machine's call and the account never moves it. a key the file
//! does not mention follows the account, and the account's value is never written into the file.

use crate::app::App;
use crate::config::Config;
use serde_json::Value;
use std::collections::HashMap;

/// (the terminal's config key, the site's settings key).
pub(crate) const MAP: &[(&str, &str)] = &[
    ("timestamps", "chatTimestamps"),
    ("timestamp_format", "timestampFormat"),
    ("big_emote_lines", "bigEmoteLinesOptIn"),
    ("zebra", "alternatingLines"),
    ("hide_bots", "hideBots"),
    ("hide_cmds", "hideCommands"),
    ("hide_dupes", "hideDuplicates"),
    ("personal_emotes", "personalEmotes"),
    ("tab_opens_list", "tabOpensEmoteList"),
    ("holiday_emotes_first", "holidayEmotesFirst"),
    ("flame", "flame"),
    ("first_glow", "firstChatterGlow"),
    ("platform_tags", "platformBadges"),
];

/// what the terminal is when the file says nothing (the key's default).
pub(crate) fn default_of(key: &str) -> bool {
    matches!(
        key,
        "personal_emotes" | "flame" | "first_glow" | "platform_tags"
    )
}

/// the keys a `{ settings: {...} }` answer sets, as on/off per config key. a missing key, or one of
/// the wrong type, says nothing. `timestamp_format` is on for `12h`.
pub(crate) fn read(v: &Value) -> Vec<(&'static str, bool)> {
    let Some(s) = v.get("settings").and_then(Value::as_object) else {
        return Vec::new();
    };
    MAP.iter()
        .filter_map(|(key, site)| {
            let on = match (*key, s.get(*site)?) {
                ("timestamp_format", Value::String(f)) => match f.as_str() {
                    "12h" => true,
                    "24h" => false,
                    _ => return None,
                },
                (_, Value::Bool(b)) => *b,
                _ => return None,
            };
            Some((*key, on))
        })
        .collect()
}

#[derive(Default)]
pub(crate) struct State {
    /// config keys the file names: this machine's call, the account never moves them.
    pub(crate) pinned: Vec<String>,
    /// what the account set this run, by config key.
    applied: HashMap<&'static str, bool>,
}

/// where a setting stands against the account, for the settings screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mark {
    /// not a setting the account carries, or the account has said nothing about it.
    None,
    /// its value is the account's.
    Synced,
    /// this machine's own call: the account never moves it.
    Local,
}

impl State {
    /// `key` is on or off now (`timestamp_format`: on is 12h). `paired`: a heatsync login is here, so a
    /// word the file pins is a real choice against the account's.
    pub(crate) fn mark(&self, key: &str, on: bool, paired: bool) -> Mark {
        if !MAP.iter().any(|m| m.0 == key) {
            return Mark::None;
        }
        let from_file = self.pinned.iter().any(|p| p == key);
        match self.applied.get(key) {
            Some(&acct) if !from_file && on == acct => Mark::Synced,
            Some(_) => Mark::Local,
            None if from_file && paired => Mark::Local,
            None => Mark::None,
        }
    }
}

fn swap(slot: &mut bool, on: bool) -> bool {
    let moved = *slot != on;
    *slot = on;
    moved
}

/// take the account's answer in. keys the file pins are left alone.
pub(crate) fn apply(app: &mut App, set: Vec<(&'static str, bool)>) {
    let mut rejudge = false;
    for (key, on) in set {
        if app.special.acct.pinned.iter().any(|p| p == key) {
            continue;
        }
        match key {
            "timestamps" => {
                swap(&mut app.stamps, on);
            }
            "timestamp_format" => {
                swap(&mut app.twelve, on);
            }
            "big_emote_lines" => {
                swap(&mut app.big_lines, on);
            }
            "zebra" => {
                swap(&mut app.zebra, on);
            }
            "hide_bots" => rejudge |= swap(&mut app.filters.bots, on),
            "hide_cmds" => rejudge |= swap(&mut app.filters.cmds, on),
            "hide_dupes" => rejudge |= swap(&mut app.filters.dupes, on),
            "personal_emotes" => {
                if app.personal.on() != on {
                    app.personal.set_on(on);
                }
            }
            "tab_opens_list" => {
                swap(&mut app.tab_list, on);
            }
            "holiday_emotes_first" => {
                swap(&mut app.holiday_first, on);
            }
            "flame" => {
                swap(&mut app.marks.flame, on);
            }
            "first_glow" => {
                swap(&mut app.marks.first, on);
            }
            "platform_tags" => {
                swap(&mut app.marks.platform, on);
            }
            _ => continue,
        }
        app.special.acct.applied.insert(key, on);
    }
    if rejudge {
        crate::filters::refilter(app);
    }
}

/// of what the account says now, the keys it has moved since it last spoke of them (or never spoke of): a key
/// toggled on this machine since keeps its toggle until the account changes its own word.
pub(crate) fn moved(st: &State, set: Vec<(&'static str, bool)>) -> Vec<(&'static str, bool)> {
    set.into_iter()
        .filter(|(k, on)| st.applied.get(k) != Some(on))
        .collect()
}

/// what goes to disk: a key the account set and nobody here touched is not written (it keeps following
/// the account); one toggled here since is this machine's call and is written out in full, off or on;
/// one the file already pinned stays pinned.
pub(crate) fn for_disk(st: &State, cfg: &mut Config) {
    for (key, _) in MAP {
        let Some(cur) = cfg.flag(key) else { continue };
        let from_file = st.pinned.iter().any(|p| p == key);
        match st.applied.get(key) {
            Some(&acct) if !from_file => {
                if cur == acct {
                    cfg.set_flag(key, default_of(key));
                } else {
                    cfg.pin(key);
                }
            }
            _ if from_file => cfg.pin(key),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_the_keys_the_terminal_has_come_out_and_wrong_types_say_nothing() {
        let v = json!({"settings": {
            "alternatingLines": true, "chatTimestamps": "yes", "timestampFormat": "12h",
            "hideBots": false, "streamerMode": true, "flame": false, "personalEmotes": false,
            "firstChatterGlow": true, "platformBadges": "no", "heatBars": false,
        }, "updated_at": null});
        assert_eq!(
            read(&v),
            vec![
                ("timestamp_format", true),
                ("zebra", true),
                ("hide_bots", false),
                ("personal_emotes", false),
                ("flame", false),
                ("first_glow", true),
            ]
        );
        assert!(read(&json!({"error": "x"})).is_empty());
        assert!(read(&json!({"settings": {"timestampFormat": "weird"}})).is_empty());
    }

    fn app() -> App {
        let mut a = crate::special::tests::app();
        a.zebra = false;
        a.twelve = false;
        a.filters = Default::default();
        a
    }

    #[test]
    fn the_account_moves_what_the_file_leaves_and_never_what_it_pins() {
        let mut a = app();
        a.special.acct.pinned = vec!["zebra".into()];
        apply(
            &mut a,
            vec![
                ("zebra", true),
                ("timestamp_format", true),
                ("hide_bots", true),
                ("personal_emotes", false),
            ],
        );
        assert!(!a.zebra, "the file's own word stands");
        assert!(a.twelve && a.filters.bots && !a.personal.on());
    }

    #[test]
    fn the_account_moves_the_marks_a_row_wears_and_the_file_can_pin_them() {
        let mut a = app();
        assert_eq!(a.marks, crate::layout::Marks::default());
        apply(
            &mut a,
            vec![
                ("flame", false),
                ("first_glow", false),
                ("platform_tags", false),
            ],
        );
        assert!(!a.marks.flame && !a.marks.first && !a.marks.platform);
        // back on the account's word: the file never held it, so nothing is written
        let mut c = cfg("");
        c.flame = false;
        c.first_glow = true;
        c.platform_tags = false;
        for_disk(&a.special.acct, &mut c);
        assert_eq!(
            c.pinned,
            ["first_glow"],
            "turned back on here, against the account"
        );
        assert!(crate::config::render(&c).contains("first_glow=on\n"));
        // their default is on, so a pinned on is written out as on
        let mut c = cfg("flame=on\n");
        let st = State {
            pinned: c.pinned.clone(),
            ..Default::default()
        };
        for_disk(&st, &mut c);
        assert!(crate::config::render(&c).contains("flame=on\n"));
        assert!(default_of("flame") && default_of("first_glow") && default_of("platform_tags"));
    }

    #[test]
    fn a_reread_takes_in_what_the_account_moved_and_leaves_a_local_toggle_alone() {
        let mut a = app();
        apply(&mut a, vec![("zebra", true), ("hide_bots", false)]);
        // toggled here since: the account's word has not changed, so the toggle stands
        a.zebra = false;
        let said = vec![("zebra", true), ("hide_bots", true), ("timestamps", true)];
        let took = moved(&a.special.acct, said);
        assert_eq!(took, vec![("hide_bots", true), ("timestamps", true)]);
        apply(&mut a, took);
        assert!(!a.zebra && a.filters.bots && a.stamps);
        // the account changes its own word on that key: the new word wins
        assert_eq!(
            moved(&a.special.acct, vec![("zebra", false)]),
            vec![("zebra", false)]
        );
    }

    fn cfg(text: &str) -> Config {
        crate::config::parse(text)
    }

    #[test]
    fn the_accounts_value_never_reaches_the_file_but_a_local_toggle_does() {
        let mut a = app();
        apply(&mut a, vec![("zebra", true), ("hide_bots", true)]);
        let mut c = cfg("");
        c.zebra = true;
        c.hide_bots = true;
        for_disk(&a.special.acct, &mut c);
        assert!(!c.zebra && !c.hide_bots && c.pinned.is_empty());
        // zebra turned off here, against the account: written out as off, so it stays off
        let mut c = cfg("");
        c.hide_bots = true;
        for_disk(&a.special.acct, &mut c);
        assert_eq!(c.pinned, ["zebra"]);
        // back to what the account says: follows it again
        let mut c = cfg("");
        c.zebra = true;
        c.hide_bots = true;
        for_disk(&a.special.acct, &mut c);
        assert!(c.pinned.is_empty());
    }

    #[test]
    fn a_pinned_key_survives_a_save_and_a_reload_as_an_explicit_off() {
        let mut c = cfg("zebra=off\nhide_bots=on\n");
        assert_eq!(c.pinned, ["zebra", "hide_bots"]);
        let st = State {
            pinned: c.pinned.clone(),
            ..Default::default()
        };
        for_disk(&st, &mut c);
        let text = crate::config::render(&c);
        assert!(text.contains("zebra=off\n"), "{text}");
        assert!(text.contains("hide_bots=on\n"), "{text}");
        let mut back = cfg(&text).pinned;
        back.sort();
        assert_eq!(back, ["hide_bots", "zebra"]);
        // a file with no word on a key pins nothing
        assert!(cfg("tab_pos=top\n").pinned.is_empty());
        // personal_emotes' default is on, so its explicit word is on
        let mut c = cfg("personal_emotes=on\n");
        let st = State {
            pinned: c.pinned.clone(),
            ..Default::default()
        };
        for_disk(&st, &mut c);
        assert!(crate::config::render(&c).contains("personal_emotes=on\n"));
    }
}
