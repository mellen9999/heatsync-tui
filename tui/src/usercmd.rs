//! your own slash commands: `/cmd add gg good game {1}` makes `/gg bob` say `good game bob`. kept in
//! `~/.config/heatsync/commands` (the desktop's file and format, one `name expansion` a line), expanded
//! when you press enter, and sent as the ordinary line it becomes. a built-in's name always wins, and a
//! command of yours can never run another of yours. the rules are core's (`heatsync_core::usercmd`).

use crate::app::{App, Feed};
use crate::usagestore::{read_capped, Read};
use heatsync_core::i18n::{tr, trf};
use heatsync_core::slash::UserCmd;
use heatsync_core::usercmd::{self, Cmds, Ctx, Fail};
use std::path::PathBuf;

fn path() -> Option<PathBuf> {
    Some(crate::config::dir()?.join("commands"))
}

fn read(p: &std::path::Path) -> Cmds {
    match read_capped(p, usercmd::MAX_FILE) {
        Read::Missing => Cmds::default(),
        Read::Text(t) => Cmds::parse(&t),
        Read::Refused => Cmds::refused(),
    }
}

/// the commands on disk; a file that is there and was not taken (too big for the app's own limits,
/// unreadable) comes back refused, and is never written over.
pub(crate) fn load() -> Cmds {
    path().map_or_else(Cmds::default, |p| read(&p))
}

/// write the change to the command `name` (and only that) into the file as it is right now: the
/// desktop app shares this file, so what it added since the start stays. kept only live: the demo
/// writes nothing. false = nothing was written and the status says why.
fn save(app: &mut App, name: &str) -> bool {
    if !matches!(app.feed, Feed::Live { .. }) {
        return true;
    }
    let Some(file) = path() else { return true };
    let mut disk = if app.usercmds.is_refused() {
        Cmds::refused()
    } else {
        read(&file)
    };
    if disk.is_refused() {
        app.usercmds = Cmds::refused();
        app.status = Some(tr("usercmd.file_refused").into());
        return false;
    }
    if !disk.take_key(&app.usercmds, name) {
        app.status = Some(tr("usercmd.full").into());
        return false;
    }
    let _ = crate::usagestore::write_atomic(&file, &disk.render());
    app.usercmds = disk;
    true
}

/// a name a built-in answers to: the table's, so a command of yours can never shadow one.
fn builtin(name: &str) -> bool {
    heatsync_core::cmds::find(name).is_some()
}

pub(crate) fn run(app: &mut App, op: UserCmd) {
    app.status = Some(match op {
        UserCmd::List => {
            if app.usercmds.is_empty() {
                tr("usercmd.none").into()
            } else {
                let names: Vec<String> = app.usercmds.names().map(|n| format!("/{n}")).collect();
                trf("usercmd.list", &[("names", &names.join(" · "))])
            }
        }
        UserCmd::Add(typed) => match app.usercmds.add(&typed) {
            Ok(name) => {
                if !save(app, &name) {
                    return; // the status says why nothing was written
                }
                trf(
                    if builtin(&name) {
                        "usercmd.shadowed"
                    } else {
                        "usercmd.added"
                    },
                    &[("name", &name)],
                )
            }
            Err(why) => tr(why).into(),
        },
        UserCmd::Del(typed) => {
            let name = usercmd::name(&typed).unwrap_or_default();
            if app.usercmds.remove(&typed) && !save(app, &name) {
                return;
            }
            trf("usercmd.removed", &[("name", &name)])
        }
    });
}

/// the line you typed, when it is one of your commands: what it becomes, or why it cannot. none = not
/// one of yours (or a built-in's name).
pub(crate) fn expand_line(app: &App, line: &str) -> Option<Result<String, String>> {
    let (name, input) = usercmd::split(line)?;
    let template = app.usercmds.get(&name)?;
    if builtin(&name) {
        return None;
    }
    let ch = app.channels.get(app.focus);
    let channel = ch.map_or("", |c| c.name.as_str());
    // your name where the line would go: kick's on a kick tab, else twitch's
    let mine = match ch.map(|c| c.platform) {
        Some(heatsync_core::Platform::Kick) => &app.me_kick,
        _ => &app.me,
    };
    let me = mine.first().map(String::as_str);
    let ctx = Ctx { channel, user: me };
    let text = match usercmd::expand(template, input, &ctx) {
        Ok(t) => t,
        Err(Fail::Missing) => return Some(Err(trf("usercmd.missing", &[("name", &name)]))),
        Err(Fail::Result) => return Some(Err(trf("usercmd.result", &[("name", &name)]))),
    };
    // a command of yours can't run another of yours: that is the whole loop guard
    if let Some((again, _)) = usercmd::split(&text) {
        if app.usercmds.get(&again).is_some() && !builtin(&again) {
            return Some(Err(trf(
                "usercmd.loop",
                &[("name", &name), ("again", &again)],
            )));
        }
    }
    Some(Ok(text))
}
