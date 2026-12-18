//! the settings backup file, the one the extension and the site write and read (their settings › export /
//! import): `{ kind: "heatsync-settings", version: 1, settings: { site key: value }, sync: { ui_settings:
//! { extension key: value } } }`. `/exportsettings` writes it into the config folder; `/importsettings
//! [file]` reads one (the extension's shape or the site's) and sets the rows the terminal has an equal of
//! (`acctset::MAP`), saved the way the settings screen saves. what a file may carry here is that short
//! list of on/off rows and the stamp format, never a login, a token, a path or anything you wrote.
//! the extension's shape is all or nothing (one value that does not fit refuses the file); the site's
//! skips a value that does not fit and counts it, as the site does.
//! a file chatterino, ffz, bttv or 7tv wrote is read for its highlights and hidden words and people, which
//! join the filter rules (core's `rules::foreign`).

use super::rows;
use crate::app::{App, Feed};
use crate::social::Msg;
use crate::usagestore::Read;
use heatsync_core::i18n::{tr, trf};
use heatsync_core::slash::Backup;
use serde_json::{json, Map, Value};
use std::path::PathBuf;

const FILE: &str = "heatsync-settings.json";
const KIND: &str = "heatsync-settings";
const VERSION: u64 = 1;
/// the extension's own cap on a file it will read.
const MAX_BYTES: u64 = 2 * 1024 * 1024;

/// (config key, site key, extension key): the three names one setting has.
const NAMES: &[(&str, &str, &str)] = &[
    ("timestamps", "chatTimestamps", "timestamps"),
    ("timestamp_format", "timestampFormat", "timestampFormat"),
    (
        "big_emote_lines",
        "bigEmoteLinesOptIn",
        "bigEmoteLinesOptIn",
    ),
    ("zebra", "alternatingLines", "zebra"),
    ("hide_bots", "hideBots", "hideBots"),
    ("hide_cmds", "hideCommands", "hideCommands"),
    ("hide_dupes", "hideDuplicates", "hideDuplicates"),
    ("personal_emotes", "personalEmotes", "personalEmotes"),
    (
        "heatsync_emotes",
        "renderInventoryEmotes",
        "renderInventoryEmotes",
    ),
    (
        "suggest_heatsync_emotes",
        "suggestInventoryEmotes",
        "suggestInventoryEmotes",
    ),
    ("tab_opens_list", "tabOpensEmoteList", "tabOpensEmoteList"),
    (
        "holiday_emotes_first",
        "holidayEmotesFirst",
        "holidayEmotesFirst",
    ),
];

/// why a file was not taken; nothing has changed in any of them. the words are locale keys.
#[derive(Debug, PartialEq, Eq)]
enum Refused {
    NotBackup,
    Version(String),
    NoRows,
    Value(&'static str),
}

/// what a file says, ready to apply: (config key, word) pairs, and what was left out.
#[derive(Debug, PartialEq, Eq)]
struct Plan {
    set: Vec<(&'static str, &'static str)>,
    /// entries this app has no row for.
    left: usize,
    /// site-shape entries whose value does not fit (skipped).
    invalid: usize,
}

/// a file's value as the row's word, or none when it does not fit.
fn word(config: &str, v: &Value) -> Option<&'static str> {
    match (config, v) {
        ("timestamp_format", Value::String(s)) => match s.as_str() {
            "12h" => Some("12h"),
            "24h" => Some("24h"),
            _ => None,
        },
        ("timestamp_format", _) => None,
        (_, Value::Bool(true)) => Some("on"),
        (_, Value::Bool(false)) => Some("off"),
        _ => None,
    }
}

fn read(text: &str) -> Result<Plan, Refused> {
    let v: Value = serde_json::from_str(text).map_err(|_| Refused::NotBackup)?;
    if v.get("kind").and_then(Value::as_str) != Some(KIND) {
        return Err(Refused::NotBackup);
    }
    match v.get("version").and_then(Value::as_u64) {
        Some(VERSION) => {}
        other => {
            let shown = other.map_or_else(|| "?".to_string(), |n| n.to_string());
            return Err(Refused::Version(shown));
        }
    }
    let ui = v.pointer("/sync/ui_settings").and_then(Value::as_object);
    let site = v.get("settings").and_then(Value::as_object);
    let mut plan = Plan {
        set: Vec::new(),
        left: 0,
        invalid: 0,
    };
    // the table's order, not the file's: the same file always reads the same way
    match (site, ui) {
        // the site's shape: a value that does not fit is skipped and counted
        (Some(s), _) => {
            for n in NAMES {
                match s.get(n.1).map(|val| word(n.0, val)) {
                    None => {}
                    Some(Some(w)) => plan.set.push((n.0, w)),
                    Some(None) => plan.invalid += 1,
                }
            }
            plan.left = s
                .keys()
                .filter(|k| !NAMES.iter().any(|n| n.1 == k.as_str()))
                .count();
        }
        // the extension's: one value that does not fit refuses the file
        (None, Some(u)) => {
            for n in NAMES {
                match u.get(n.2).map(|val| word(n.0, val)) {
                    None => {}
                    Some(Some(w)) => plan.set.push((n.0, w)),
                    Some(None) => return Err(Refused::Value(n.2)),
                }
            }
            plan.left = u
                .keys()
                .filter(|k| !NAMES.iter().any(|n| n.2 == k.as_str()))
                .count();
        }
        (None, None) => return Err(Refused::NoRows),
    }
    if plan.set.is_empty() && plan.invalid == 0 {
        return Err(Refused::NoRows);
    }
    Ok(plan)
}

/// the file's text for these settings: both shapes in one, so the site and the extension read it too.
fn export(app: &App, at: &str) -> String {
    let mut site = Map::new();
    let mut ui = Map::new();
    for (config, site_key, ext_key) in NAMES {
        let cur = rows::current(app, config);
        let val = if *config == "timestamp_format" {
            json!(cur)
        } else {
            json!(cur == "on")
        };
        site.insert((*site_key).into(), val.clone());
        ui.insert((*ext_key).into(), val);
    }
    let file = json!({
        "kind": KIND,
        "version": VERSION,
        "surface": "terminal",
        "exportedAt": at,
        "settings": site,
        "sync": { "ui_settings": ui },
    });
    serde_json::to_string_pretty(&file).unwrap_or_default() + "\n"
}

/// where a typed file name is: `~/` is home, a bare name or none is the config folder's own file.
fn locate(arg: Option<&str>) -> Option<PathBuf> {
    match arg.map(str::trim).filter(|a| !a.is_empty()) {
        None => Some(crate::config::dir()?.join(FILE)),
        Some(a) => match a.strip_prefix("~/") {
            Some(rest) => Some(PathBuf::from(std::env::var_os("HOME")?).join(rest)),
            None => Some(PathBuf::from(a)),
        },
    }
}

pub(crate) fn run(app: &mut App, op: Backup) {
    match op {
        Backup::Export => app.status = Some(export_file(app)),
        Backup::Import(arg) => import_file(app, arg.as_deref()),
    }
}

fn export_file(app: &App) -> String {
    if !matches!(app.feed, Feed::Live { .. }) {
        return tr("backup.demo").into();
    }
    let Some(p) = locate(None) else {
        return tr("backup.failed").into();
    };
    let at = heatsync_core::iso::format(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as i64),
    );
    match crate::usagestore::write_atomic_keeping_mode(&p, &export(app, &at)) {
        Ok(()) => tr("backup.exported").into(),
        Err(_) => tr("backup.failed").into(),
    }
}

/// a file named by the user is read on its own thread (a pipe, a stalled mount or a huge file would hold
/// the screen), with the size cap on the read itself; [`imported`] takes what it found.
fn import_file(app: &mut App, arg: Option<&str>) {
    let Some(p) = locate(arg) else {
        app.status = Some(tr("backup.no_file").into());
        return;
    };
    let tx = app.special.social_tx.clone();
    std::thread::spawn(move || {
        let _ = tx.send(Msg::Imported(slurp(&p)));
    });
}

/// the file's text, or the locale key of why it was not taken.
fn slurp(p: &std::path::Path) -> Result<String, &'static str> {
    if !std::fs::metadata(p).is_ok_and(|m| m.is_file()) {
        return Err("backup.no_file");
    }
    match crate::usagestore::read_capped(p, MAX_BYTES) {
        Read::Text(t) => Ok(t),
        Read::Missing => Err("backup.no_file"),
        Read::Refused => Err("backup.too_big"),
    }
}

/// what the reading thread found: the words for a file not taken, or its text to apply.
pub(crate) fn imported(app: &mut App, found: Result<String, &'static str>) {
    app.status = Some(match found {
        Ok(text) => apply(app, &text),
        Err(key) => tr(key).into(),
    });
}

fn apply(app: &mut App, text: &str) -> String {
    let plan = match read(text) {
        Ok(p) => p,
        Err(Refused::NotBackup) => return foreign(app, text),
        Err(Refused::Version(v)) => return trf("backup.bad_version", &[("v", &v)]),
        Err(Refused::NoRows) => return tr("backup.no_rows").into(),
        Err(Refused::Value(k)) => return trf("backup.bad_value", &[("key", k)]),
    };
    let mut changed = 0;
    for (key, w) in &plan.set {
        if rows::current(app, key) != *w {
            rows::apply(app, key, w);
            app.settings.bad.retain(|(k, _)| k != key);
            changed += 1;
        }
    }
    if changed > 0 {
        crate::save_state(app);
    }
    let key = if matches!(app.feed, Feed::Live { .. }) {
        "backup.imported"
    } else {
        "backup.imported_demo"
    };
    trf(
        key,
        &[
            ("n", &plan.set.len().to_string()),
            ("c", &changed.to_string()),
            ("u", &(plan.left + plan.invalid).to_string()),
        ],
    )
}

/// a file another chat tool wrote (chatterino, ffz, bttv, 7tv): its highlights and hidden words and people
/// join the rules, as the site's import takes them.
fn foreign(app: &mut App, text: &str) -> String {
    let v = serde_json::from_str::<Value>(text).unwrap_or_default();
    let Some(found) = heatsync_core::rules::foreign::read(&v) else {
        return tr("backup.not_backup").into();
    };
    let m = app.rules.merge(found.rules, crate::rulecmd::id_at);
    if m.added > 0 {
        crate::rulecmd::save(app);
    }
    trf(
        "rule.imported",
        &[
            ("tool", found.tool),
            ("n", &m.added.to_string()),
            ("same", &m.duplicate.to_string()),
            ("u", &(found.skipped + m.no_room).to_string()),
        ],
    )
}

#[cfg(test)]
mod tests;
