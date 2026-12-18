//! your own slash commands: `/cmd add gg good game {1}` makes `/gg bob` say `good game bob`. kept in
//! `~/.config/heatsync/commands` (the desktop's file and format, one `name expansion` a line), expanded
//! when you press enter, and sent as the ordinary line it becomes. a built-in's name always wins, and a
//! command of yours can never run another of yours. the rules are core's (`heatsync_core::usercmd`).

use crate::app::{App, Feed};
use heatsync_core::i18n::{tr, trf};
use heatsync_core::slash::UserCmd;
use heatsync_core::usercmd::{self, Cmds, Ctx, Fail};
use std::path::PathBuf;

/// a file bigger than this is not ours (200 full lines and some room); it reads as empty.
const MAX_FILE: u64 =
    (usercmd::MAX_CMDS * (usercmd::MAX_NAME + usercmd::MAX_EXP + 4) + 1024) as u64;

fn path() -> Option<PathBuf> {
    Some(crate::config::dir()?.join("commands"))
}

pub(crate) fn load() -> Cmds {
    let Some(p) = path() else {
        return Cmds::default();
    };
    if !std::fs::metadata(&p).is_ok_and(|m| m.is_file() && m.len() <= MAX_FILE) {
        return Cmds::default();
    }
    std::fs::read(&p).map_or_else(
        |_| Cmds::default(),
        |b| Cmds::parse(&String::from_utf8_lossy(&b)),
    )
}

/// kept only live: the demo writes nothing.
fn save(app: &App) {
    if !matches!(app.feed, Feed::Live { .. }) {
        return;
    }
    if let Some(p) = path() {
        let _ = crate::usagestore::write_atomic(&p, &app.usercmds.render());
    }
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
                save(app);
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
            if app.usercmds.remove(&typed) {
                save(app);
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
