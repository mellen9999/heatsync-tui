//! your list as a code, and a code as your list: `/emotes code`, `/emotes load <code>` and
//! `heatsync-tui emotes export|import`. a code is plain text (`heatsync_core::list` holds the format): no
//! account, no server, one paste on another machine. it names pictures and the words you gave them, and the
//! keys of the ones you pinned; it carries no usage, no recents, nothing about who you are. anyone who holds
//! a code sees the list. nothing here asks a network (an import never looks a picture up: the send gate is
//! the authority, every send, and a flagged picture is just text).

use std::io::{Read as _, Write as _};

use crate::app::App;
use heatsync_core::emote::Emote;
use heatsync_core::favorites::Favorites;
use heatsync_core::i18n::{tr, trf};
use heatsync_core::law::key_of;
use heatsync_core::list::{self, CodeError, ListEntry, ListState, Plan, UnionOpts, LIST_MAX};

/// the sentence for a code that did not read: the site's words, in this terminal's language.
pub(crate) fn why(e: CodeError) -> &'static str {
    tr(match e {
        CodeError::NotCode => "list.code_not",
        CodeError::Cut => "list.code_cut",
        CodeError::Newer => "list.code_newer",
        CodeError::Big => "list.code_big",
    })
}

/// everything the person holds here: the account's emotes (when signed in) and this machine's, one entry a
/// picture, the account's words first.
fn whole(app: &App) -> Vec<ListEntry> {
    let account: Vec<ListEntry> = app
        .inv_account
        .iter()
        .filter_map(list::entry_of_emote)
        .collect();
    union_of(&account, app.device.entries()).entries
}

fn union_of(held: &[ListEntry], other: &[ListEntry]) -> Plan {
    let state = |entries: &[ListEntry]| ListState {
        entries: entries.to_vec(),
        favs: Vec::new(),
    };
    list::plan_union(&state(held), &state(other), &UnionOpts::default())
}

/// the keys of the pictures you pinned, in your order (a platform's own emote is no picture a list can name).
fn pins(favorites: &[Emote]) -> Vec<String> {
    favorites
        .iter()
        .filter_map(list::entry_of_emote)
        .map(|e| e.key())
        .collect()
}

/// the code for the whole list and the pinned pictures, and how many pictures it names.
pub(crate) fn code(app: &App) -> (String, usize) {
    let entries = whole(app);
    let n = entries.len();
    let favs = pins(&crate::shelf::account_favorites(app));
    (list::encode_code(&ListState { entries, favs }), n)
}

/// `/emotes code`: the code on the clipboard.
pub(crate) fn copy(app: &mut App) {
    let (text, n) = code(app);
    if n == 0 {
        app.status = Some(tr("list.empty").into());
        return;
    }
    crate::copyto::put(app, &text, &trf("list.copied", &[("n", &n.to_string())]));
}

/// what a code would do to a list, and the list that results: the held list keeps its words, the code's
/// pictures it did not hold join the device list (a pasted code is another device's list: bringing it into
/// the account is a second, separate step), numbered where a word is taken.
fn merge(
    held: &[ListEntry],
    device: &[ListEntry],
    held_pins: &[String],
    code: &ListState,
) -> (Plan, Vec<ListEntry>) {
    let plan = list::plan_union(
        &ListState {
            entries: held.to_vec(),
            favs: held_pins.to_vec(),
        },
        code,
        &UnionOpts::default(),
    );
    let mut next = device.to_vec();
    next.extend(plan.post.iter().cloned());
    (plan, list::clean_entries(&next, LIST_MAX).0)
}

fn took(plan: &Plan) -> String {
    trf(
        "list.took",
        &[
            ("n", &plan.counts.add.to_string()),
            ("have", &plan.counts.have.to_string()),
            ("renamed", &plan.counts.renamed.to_string()),
        ],
    )
}

/// `/emotes load <code>`: read it, add its new pictures to this machine's list, pin what it pinned.
pub(crate) fn load(app: &mut App, text: &str) {
    let l = match list::decode_code(text, &Default::default()) {
        Ok(l) => l,
        Err(e) => {
            app.status = Some(why(e).into());
            return;
        }
    };
    let (plan, next) = merge(
        &whole(app),
        app.device.entries(),
        &pins(&crate::shelf::account_favorites(app)),
        &l,
    );
    if !plan.post.is_empty() && !crate::liststore::replace(app, next) {
        app.status = Some(tr("list.code_failed").into());
        return;
    }
    // a pin needs a picture to show: only those the merged list can draw can be pinned
    let (mut pinned, mut skipped) = (0, 0);
    for k in &l.favs {
        let drawn = plan
            .entries
            .iter()
            .find(|e| e.key() == *k)
            .and_then(|e| app.device.emote_of(e).or_else(|| account_emote(app, e)));
        match drawn {
            Some(e)
                if crate::shelf::favorites(app)
                    .iter()
                    .any(|f| key_of(f) == key_of(&e)) => {}
            Some(e) => {
                if crate::shelf::toggle(app, &e) == crate::shelf::Pinned::Added {
                    pinned += 1;
                }
            }
            None => skipped += 1,
        }
    }
    let mut said = took(&plan);
    if pinned > 0 {
        said = format!(
            "{said} · {}",
            trf("list.pinned", &[("n", &pinned.to_string())])
        );
    }
    if skipped > 0 {
        said = format!(
            "{said} · {}",
            trf("list.pins_skipped", &[("n", &skipped.to_string())])
        );
    }
    if plan.counts.left > 0 {
        said = format!("{said} · {}", tr("emote.add_full"));
    }
    app.status = Some(said);
}

/// the account's emote for a picture, when the account holds it.
fn account_emote(app: &App, e: &ListEntry) -> Option<Emote> {
    app.inv_account
        .iter()
        .find(|a| list::entry_of_emote(a).is_some_and(|x| x.key() == e.key()))
        .cloned()
}

// ── the command line: `heatsync-tui emotes export|import` ────────────────────

/// the list as a code: this machine's, and the account's when a login is saved here and answers.
fn export_text() -> Option<String> {
    let device = crate::liststore::Device::load();
    let mut account: Vec<ListEntry> = Vec::new();
    if let Some(c) = crate::hsauth::load_client() {
        if let Ok(rows) = c.emote_call("GET", "/api/cli/emotes", None) {
            account = crate::listsync::account_entries(&rows, c.base());
        }
    }
    let entries = union_of(&account, device.entries()).entries;
    if entries.is_empty() {
        return None;
    }
    let favs = pins(&crate::shelf::State::load().favs.account_emotes(false));
    Some(list::encode_code(&ListState { entries, favs }))
}

/// the code from the command line: the word after `import`, else all of stdin (a long code does not fit a
/// command line, and a paste may be wrapped in lines).
fn code_in(arg: Option<&str>) -> std::io::Result<String> {
    if let Some(a) = arg {
        return Ok(a.to_string());
    }
    let mut text = String::new();
    std::io::stdin()
        .lock()
        .take(list::CODE_MAX as u64 * 4)
        .read_to_string(&mut text)?;
    Ok(text)
}

/// `heatsync-tui emotes export` prints the code; `heatsync-tui emotes import [code]` adds a code's pictures to
/// this machine's list (and pins what it pinned here). plain words, exit 2 for a word it does not know.
pub fn run(args: &[String]) -> std::io::Result<()> {
    match args.first().map(String::as_str) {
        Some("export") if args.len() == 1 => {
            match export_text() {
                Some(code) => println!("{code}"),
                None => eprintln!("{}", tr("list.empty")),
            }
            Ok(())
        }
        Some("import") if args.len() <= 2 => import(args.get(1).map(String::as_str)),
        _ => {
            eprintln!("{}", tr("list.cli_usage"));
            std::process::exit(2);
        }
    }
}

fn import(arg: Option<&str>) -> std::io::Result<()> {
    let text = code_in(arg)?;
    let l = match list::decode_code(&text, &Default::default()) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("{}", why(e));
            std::process::exit(1);
        }
    };
    let mut device = crate::liststore::Device::load();
    let mut favs = crate::shelf::device_favorites();
    let held_pins = pins(&favs.account_emotes(false));
    let (plan, next) = merge(device.entries(), device.entries(), &held_pins, &l);
    if !plan.post.is_empty() {
        device.set(next);
        if let Some(p) = crate::liststore::file() {
            device
                .write_at(&p)
                .inspect_err(|e| eprintln!("{}: {e}", tr("list.code_failed")))?;
        }
    }
    pin_all(&mut favs, &device, &plan, &l);
    let mut out = std::io::stdout().lock();
    writeln!(out, "{}", took(&plan))?;
    Ok(())
}

/// pin what the code pinned, on this machine: only pictures the list holds and can draw.
fn pin_all(favs: &mut Favorites, device: &crate::liststore::Device, plan: &Plan, l: &ListState) {
    let mut any = false;
    for k in &l.favs {
        let Some(e) = plan
            .entries
            .iter()
            .find(|e| e.key() == *k)
            .and_then(|e| device.emote_of(e))
        else {
            continue;
        };
        if !favs.has(&key_of(&e), false) {
            any |= favs.toggle(&e, crate::shelf::now_ms(), false)
                == heatsync_core::favorites::Toggled::Added;
        }
    }
    if any {
        crate::shelf::keep_device_favorites(favs);
    }
}
