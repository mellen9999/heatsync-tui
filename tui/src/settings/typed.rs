//! `/set <setting> [value]`: a setting by its config name, from the composer. the same rows, words and
//! save as the `s` screen; with no value it says what the setting is now and what it takes.

use super::rows::{self, Kind, Row};
use crate::app::App;
use heatsync_core::i18n::{tr, trf};

/// what a row takes, as said back: its words, or "auto or a language code".
fn takes(row: &Row) -> String {
    match row.kind {
        Kind::Lang => tr("slash.set_lang").into(),
        k => rows::words(k).join(" · "),
    }
}

/// the row's word for a typed value: `true`/`1` read as `on` the way the config file does, and a
/// language code in any case (`pt_br` is `pt_BR`).
fn word_of(row: &Row, value: &str) -> Option<&'static str> {
    match row.kind {
        Kind::Bool => Some(if crate::config::flag(value)? {
            "on"
        } else {
            "off"
        }),
        k => rows::words(k)
            .into_iter()
            .find(|w| w.eq_ignore_ascii_case(value))
            // `/set emote_search on` and `community_mutes on` keep working: on, with the child as it was
            .or_else(|| {
                (matches!(row.key, "emote_search" | "community_mutes"))
                    .then(|| crate::config::flag(value))
                    .flatten()
                    .map(|on| if on { "on" } else { "off" })
            }),
    }
}

/// `/set <retired name> [value]`: a name a merge or a cut took off the screen, still typed by habit or in a
/// script. it sets the stored key it always set (the same save, the same account write).
fn set_retired(app: &mut App, key: &str, kind: Kind, value: &str) {
    let words = rows::words(kind).join(" · ");
    let value = value.trim().to_lowercase();
    if value.is_empty() {
        let now = rows::retired_current(app, key);
        app.status = Some(trf(
            "slash.set_is",
            &[("key", key), ("value", &now), ("words", &words)],
        ));
        return;
    }
    let word = match kind {
        Kind::Bool => crate::config::flag(&value).map(|on| if on { "on" } else { "off" }),
        k => rows::words(k).into_iter().find(|w| *w == value),
    };
    let Some(word) = word else {
        app.status = Some(trf("slash.set_takes", &[("key", key), ("words", &words)]));
        return;
    };
    rows::retired_apply(app, key, word);
    crate::acctwrite::push(app, key, word);
    app.status = Some(trf(
        "input.status_switch",
        &[
            ("what", key),
            (
                "state",
                match word {
                    "on" => tr("input.state_on"),
                    "off" => tr("input.state_off"),
                    w => w,
                },
            ),
        ],
    ));
    crate::save_state(app);
}

pub(crate) fn set(app: &mut App, key: &str, value: &str) {
    let key = key.trim().replace('-', "_");
    // the time row is shown as `timestamps` now: its words (`12h`, `24h+seconds`...) set it, while `on` and `off`
    // still reach the stored key of that name, as they always did. `clock` is its old name
    let typed = value.trim().to_lowercase();
    let key = match key.as_str() {
        "timestamps" if typed.is_empty() || rows::CLOCK.contains(&typed.as_str()) => {
            "clock".to_string()
        }
        k => k.to_string(),
    };
    if !rows::ROWS.iter().any(|r| r.key == key) {
        if let Some(kind) = rows::retired(&key) {
            set_retired(app, &key, kind, value);
            return;
        }
    }
    let Some(row) = rows::ROWS.iter().find(|r| r.key == key) else {
        app.status = Some(trf("slash.set_unknown", &[("key", &key)]));
        return;
    };
    let value = value.trim().to_lowercase();
    if value.is_empty() {
        let now = rows::current(app, row.key);
        app.status = Some(trf(
            "slash.set_is",
            &[
                ("key", rows::shown_name(row.key)),
                ("value", &now),
                ("words", &takes(row)),
            ],
        ));
        return;
    }
    let Some(next) = word_of(row, &value) else {
        app.status = Some(trf(
            "slash.set_takes",
            &[("key", rows::shown_name(row.key)), ("words", &takes(row))],
        ));
        return;
    };
    // this tab's mute is about the tab in front: the key's own path flips it and says it
    if row.key == "quiet_tabs" {
        if (next == "on") != (rows::current(app, row.key) == "on") {
            crate::quiet::toggle_tab(app);
        } else {
            app.status = Some(trf(
                "slash.set_is",
                &[
                    ("key", rows::shown_name(row.key)),
                    ("value", next),
                    ("words", &takes(row)),
                ],
            ));
        }
        return;
    }
    // the age question is answered on the settings screen: open it on this one row
    if next == "on" && crate::config::content_bit(row.key).is_some() && !crate::adult::confirmed() {
        super::open(app);
        app.settings.filter = row.key.into();
    }
    super::put(app, row, next);
}
