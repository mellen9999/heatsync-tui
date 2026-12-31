//! headless subcommands — the archive corpus as pipeable unix commands.
//! `heatsync log <channel> <date>` · `search <query>` · `hot`. plain stdout, so grep
//! and fzf work on them: the archive, from a shell.

use std::io::{BufRead, IsTerminal, Write};
use std::time::{Duration, Instant};

use heatsync_core::i18n::{tr, trf};
use heatsync_core::sanitize::clean;
use heatsync_core::Platform;

use crate::config;
use crate::grant::{self, Net};
use crate::hsauth;
use crate::http;
use crate::net::{self, ChatEvent};
use crate::platlogin;
use crate::rulesacked;

/// a channel token read as the chat reads it (`name`, `kick:name`, `#name`, a pasted address):
/// (platform, name). a bare name is twitch's.
fn split_channel(tok: &str) -> (Platform, String) {
    crate::parse_sub(tok)
}

/// `heatsync log <channel> [YYYY-MM-DD]`: a day's first lines, or with no date the newest ones.
pub fn log(args: &[String]) -> std::io::Result<()> {
    let (channel, date) = match args {
        [c] => (c.as_str(), None),
        [c, d, ..] => (c.as_str(), Some(d.as_str())),
        _ => {
            eprintln!("{}", tr("cli.usage_log"));
            std::process::exit(2);
        }
    };
    let (plat, name) = split_channel(channel);
    let name = name.as_str();
    // both go into the address as typed, so only their real shapes go: a channel's name, a plain date
    if !heatsync_core::tablegs::value_ok(plat, name) || date.is_some_and(|d| !is_date(d)) {
        eprintln!("{}", tr("cli.usage_log"));
        std::process::exit(2);
    }
    let Some(date) = date else {
        // the room's newest lines, oldest first; they can span days, so each carries its date. a bare
        // name is read on twitch, then on kick when twitch has none, as the dated form takes either
        let bare = !channel.contains(':') && heatsync_core::chanurl::channel(channel).is_none();
        let ask = |p: Platform| {
            http::newest(name, p, 100).map(|page| {
                let rows: Vec<http::ArchiveMsg> = page
                    .results
                    .into_iter()
                    .filter(|m| m.platform.eq_ignore_ascii_case(p.id()))
                    .collect();
                rows
            })
        };
        let got = match ask(plat) {
            Some(rows) if rows.is_empty() && bare => ask(Platform::Kick),
            got => got,
        };
        match got {
            Some(rows) if !rows.is_empty() => {
                for m in rows.iter().rev() {
                    row(&dated_row(m));
                }
            }
            Some(_) => eprintln!(
                "{}",
                trf("cli.no_matches", &[("query", &format!("{name:?}"))])
            ),
            None => {
                eprintln!("{}", tr("cli.request_failed"));
                std::process::exit(1);
            }
        }
        return Ok(());
    };
    let from = format!("{date}T00:00:00Z");
    let to = format!("{date}T23:59:59Z");
    // `kick:name` asks for kick's lines of that name; a bare name takes whatever the archive has
    let only = channel.contains(':').then_some(plat);
    let mine = |m: &&http::ArchiveMsg| only.is_none_or(|p| m.platform.eq_ignore_ascii_case(p.id()));
    match http::channel_log(name, &from, &to, 100) {
        Some(page) if page.results.iter().any(|m| mine(&m)) => {
            for m in page.results.iter().filter(mine) {
                row(&log_row(m));
            }
        }
        Some(_) => eprintln!("{}", trf("cli.no_logs", &[("name", name), ("date", date)])),
        None => {
            eprintln!("{}", tr("cli.request_failed"));
            std::process::exit(1);
        }
    }
    Ok(())
}

/// one printed row. a reader that went away (`| head`, or powershell's `select -first`, where there
/// is no sigpipe) ends the command quietly instead of a panic about the pipe; any other failure (a
/// full disk) says so and fails, so a script never takes a cut list for a whole one.
fn row(line: &str) {
    use std::io::Write;
    match writeln!(std::io::stdout(), "{line}") {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => std::process::exit(0),
        Err(e) => {
            eprintln!("heatsync-tui: {e}");
            std::process::exit(1);
        }
    }
}

// a printed row goes straight to the terminal and every word in it is the archive's: one clean
// pass over the whole row, so no escape sequence a chatter typed reaches the terminal

fn log_row(m: &http::ArchiveMsg) -> String {
    let who = m.display_name.as_deref().unwrap_or(&m.username);
    clean(&format!(
        "{}  {}: {}",
        short_ts(&m.timestamp),
        who,
        heatsync_core::dupe::strip(&m.message)
    ))
}

/// the newest lines of a room can span days, so each carries its date as well as the time.
fn dated_row(m: &http::ArchiveMsg) -> String {
    let who = m.display_name.as_deref().unwrap_or(&m.username);
    clean(&format!(
        "{}  {}: {}",
        stamp(&m.timestamp),
        who,
        heatsync_core::dupe::strip(&m.message)
    ))
}

/// `2026-12-13 10:20:30` from the archive's instant; the date is left out when it is not one.
fn stamp(ts: &str) -> String {
    let day = ts.get(..10).filter(|d| is_date(d));
    format!(
        "{}{}",
        day.map(|d| format!("{d} ")).unwrap_or_default(),
        short_ts(ts)
    )
}

/// a search spans days, so its rows carry the date as well as the time.
fn search_row(m: &http::ArchiveMsg) -> String {
    let who = m.display_name.as_deref().unwrap_or(&m.username);
    clean(&format!(
        "{}  [{}/{}] {}: {}",
        stamp(&m.timestamp),
        m.platform,
        m.channel,
        who,
        heatsync_core::dupe::strip(&m.message)
    ))
}

fn hot_row(m: &http::HotMsg) -> String {
    let who = m.display_name.as_deref().unwrap_or(&m.username);
    let subj = m.subject.as_deref().unwrap_or("");
    clean(&format!(
        "{:>6.0}  (peak {:>6.0})  {}: {} {}",
        m.heat, m.max_heat, who, m.content, subj
    ))
}

/// `2026-12-12`: four digits, two, two.
fn is_date(d: &str) -> bool {
    let b = d.as_bytes();
    b.len() == 10
        && b.iter().enumerate().all(|(i, c)| {
            if i == 4 || i == 7 {
                *c == b'-'
            } else {
                c.is_ascii_digit()
            }
        })
}

/// `heatsync search <query> [channel]`
pub fn search(args: &[String]) -> std::io::Result<()> {
    let q = match args.first() {
        Some(q) => q.as_str(),
        None => {
            eprintln!("{}", tr("cli.usage_search"));
            std::process::exit(2);
        }
    };
    let channel = args.get(1).map(|s| split_channel(s).1);
    let query = format!("{q:?}");
    // each page takes the archive a few seconds: on a terminal the oldest day looked at so far
    // stands on one line that the next row or the answer replaces
    let tty = std::io::stderr().is_terminal();
    let waiting = std::cell::Cell::new(false);
    let clear = || {
        if waiting.replace(false) {
            eprint!("\r\x1b[K");
        }
    };
    let walked = walk_search(
        |limit, cursor| http::search(q, channel.as_deref(), limit, cursor),
        |m| {
            clear();
            row(&search_row(m));
        },
        |since| {
            if tty {
                eprint!("\r\x1b[K{since} …");
                waiting.set(true);
            }
        },
    );
    clear();
    match walked {
        Walked::Found { short: None } => {}
        Walked::Found { short: Some(date) } => {
            eprintln!("{}", trf("cli.search_stopped", &[("date", &date)]))
        }
        Walked::Nothing { since: Some(date) } => eprintln!(
            "{}",
            trf(
                "cli.no_matches_since",
                &[("query", &query), ("date", &date)]
            )
        ),
        Walked::Nothing { since: None } => {
            eprintln!("{}", trf("cli.no_matches", &[("query", &query)]))
        }
        Walked::Failed => {
            eprintln!("{}", tr("cli.request_failed"));
            std::process::exit(1);
        }
    }
    Ok(())
}

/// the most rows a search prints.
const SEARCH_ROWS: u32 = 50;
/// the most pages one search asks for: the archive allows 30 searches at once, then one every 2s
const SEARCH_PAGES: usize = 12;
/// a cursor past this is not one the archive hands out
const CURSOR_MAX: usize = 200;

#[derive(Debug, PartialEq)]
enum Walked {
    /// rows printed; `short` = the oldest day looked at, when the walk stopped with older days left
    /// and room for more rows
    Found {
        short: Option<String>,
    },
    /// nothing; `since` = the oldest day looked at, when the walk stopped with older days left
    Nothing {
        since: Option<String>,
    },
    Failed,
}

/// the archive answers a search a stretch of days at a time, newest first, with a cursor for the
/// rest. one page can hold nothing while older days hold the word, so the walk follows the cursor
/// until the rows fill, the archive runs out, or the page budget is spent. rows are handed to
/// `each` as they come, so a slow walk prints as it goes.
fn walk_search(
    mut ask: impl FnMut(u32, Option<&str>) -> Option<http::ArchivePage>,
    mut each: impl FnMut(&http::ArchiveMsg),
    mut looked: impl FnMut(&str),
) -> Walked {
    let mut cursor: Option<String> = None;
    let mut shown = 0u32;
    let mut since = None;
    // the archive has no more, or the rows are full: nothing older is owed
    let mut whole = false;
    for page_no in 0..SEARCH_PAGES {
        let Some(page) = ask(SEARCH_ROWS - shown, cursor.as_deref()) else {
            if page_no == 0 {
                return Walked::Failed;
            }
            break;
        };
        for m in page.results.iter().take((SEARCH_ROWS - shown) as usize) {
            each(m);
            shown += 1;
        }
        let from = page.coverage.and_then(|c| c.scanned_from);
        if let Some(d) = from
            .as_deref()
            .and_then(|f| f.get(..10))
            .filter(|d| is_date(d))
        {
            looked(d);
            since = Some(d.to_string());
        }
        match page.next_cursor {
            None => {
                whole = true;
                break;
            }
            Some(_) if shown >= SEARCH_ROWS => {
                whole = true;
                break;
            }
            Some(next) if next.len() <= CURSOR_MAX && cursor.as_deref() != Some(next.as_str()) => {
                cursor = Some(next)
            }
            Some(_) => break,
        }
    }
    let since = if whole { None } else { since };
    if shown > 0 {
        Walked::Found { short: since }
    } else {
        Walked::Nothing { since }
    }
}

/// `heatsync top [n]` — the busiest live channels on twitch, kick and youtube, each with the name
/// that opens it: `heatsync-tui <name>`.
pub fn top(args: &[String]) -> std::io::Result<()> {
    let n: u32 = match args.first().map(|s| s.parse::<u32>()) {
        None => 25,
        Some(Ok(n)) if n > 0 => n.min(100),
        Some(_) => {
            eprintln!("{}", tr("cli.usage_top"));
            std::process::exit(2);
        }
    };
    let Some(streams) = http::live_top(n, config::load().live_heat) else {
        eprintln!("{}", tr("cli.request_failed"));
        std::process::exit(1);
    };
    let rows: Vec<crate::picker::Entry> =
        streams.iter().filter_map(crate::picker::entry_of).collect();
    let width = std::io::stdout()
        .is_terminal()
        .then(|| crossterm::terminal::size().ok())
        .flatten()
        .map(|(w, _)| w as usize);
    let name_w = rows
        .iter()
        .map(|e| e.spec().chars().count())
        .max()
        .unwrap_or(0)
        .min(TOP_NAME_MAX);
    for e in &rows {
        row(&top_row(e, name_w, width));
    }
    Ok(())
}

/// names line up to this width; a longer one is printed whole (cut, it would not open the channel)
const TOP_NAME_MAX: usize = 30;

/// `[T] x_7   31k  just chatting · title`: the platform, the name that opens it, viewers, what is on.
/// a youtube row opens by id, so the channel's own name leads its words. cut to `width` on a terminal.
fn top_row(e: &crate::picker::Entry, name_w: usize, width: Option<usize>) -> String {
    let spec = clean(&e.spec());
    let pad = name_w.saturating_sub(spec.chars().count());
    let viewers = e.viewers.map_or("-".to_string(), crate::picker::compact);
    let info = match e.platform {
        Platform::Youtube if e.display != e.name => format!("{} · {}", e.display, e.info),
        _ => e.info.clone(),
    };
    let row = clean(&format!(
        "{} {spec}{} {viewers:>6}  {info}",
        crate::picker::tag(e.platform),
        " ".repeat(pad)
    ));
    match width {
        Some(w) => crate::picker::clip(&row, w),
        None => row,
    }
}

/// `heatsync hot [hours]` — hottest posts, with real heat scores.
pub fn hot(args: &[String]) -> std::io::Result<()> {
    // Default 720h bounds the server-side scan only — the heat floor (12h
    // decay) decides what's hot, so a narrow default would just hide live heat.
    let hours: u32 = args.first().and_then(|s| s.parse().ok()).unwrap_or(720);
    match http::hot(25, hours) {
        Some(page) if !page.hot().is_empty() => {
            for m in page.hot() {
                row(&hot_row(m));
            }
        }
        Some(_) => eprintln!(
            "{}",
            trf("cli.nothing_hot", &[("hours", &hours.to_string())])
        ),
        None => {
            eprintln!("{}", tr("cli.request_failed"));
            std::process::exit(1);
        }
    }
    Ok(())
}

/// `heatsync-tui login` — log in with heatsync. prints a code, opens the
/// approve page, waits for the click, keeps one revocable token at 0600.
pub fn login() -> std::io::Result<bool> {
    let fail = |e: String| -> ! {
        eprintln!("{e}");
        std::process::exit(1)
    };
    let base = hsauth::base_url().unwrap_or_else(|e| fail(e));
    let t = hsauth::UreqTransport;
    let pair = hsauth::pair_start(&t, &base, None, false).unwrap_or_else(|e| fail(e));
    println!("{}\n", tr("cli.login_title"));
    println!("  {}", trf("cli.login_step1", &[("url", &pair.url)]));
    println!("  {}", tr("cli.login_step2"));
    println!(
        "  {}\n",
        trf("cli.login_step3", &[("code", &pair.user_code)])
    );
    open_browser(&pair.url);
    println!("{}", tr("cli.login_waiting"));

    let session = platlogin::wait(
        pair.interval,
        pair.expires_in,
        || match hsauth::poll_once(&t, &base, &pair.device_code) {
            hsauth::Poll::Pending => platlogin::Step::Pending,
            hsauth::Poll::SlowDown => platlogin::Step::SlowDown,
            hsauth::Poll::Approved(s) => platlogin::Step::Done(s),
            hsauth::Poll::Failed(e) => platlogin::Step::Failed(e),
        },
        std::thread::sleep,
    )
    .unwrap_or_else(|e| fail(e));
    if let Err(e) = hsauth::save_session(&session) {
        fail(trf("cli.save_failed", &[("err", &e.to_string())]));
    }
    let client = hsauth::Client::new(&session, std::sync::Arc::new(hsauth::UreqTransport));
    let tty = at_a_terminal();
    let stdin = std::io::stdin();
    Ok(finish_login(
        &client,
        &base,
        tty,
        &mut stdin.lock(),
        &mut open_browser,
    ))
}

/// what to show after a saved login. true = the caller should open the chat ui
/// (interactive terminals only; scripts get the printout and a clean exit).
fn finish_login(
    client: &hsauth::Client,
    base: &str,
    tty: bool,
    input: &mut dyn BufRead,
    open: &mut dyn FnMut(&str),
) -> bool {
    let me = client.me();
    if !tty {
        println!("{}\n", tr("cli.logged_in_ok"));
    }
    match &me {
        Ok(me) => {
            if !tty {
                print_me(me, base, false);
            }
            offer_scopes(&missing_scopes(me, base), tty, input, open);
            if tty {
                println!(
                    "{}",
                    trf("cli.logged_in_as", &[("name", &account_name(me))])
                );
            }
        }
        Err(e) => {
            println!("{e}");
            if tty {
                println!("{}", tr("cli.logged_in_opening"));
            }
        }
    }
    tty
}

fn account_name(me: &serde_json::Value) -> String {
    let s = |v: &serde_json::Value| v.as_str().map(clean);
    s(&me["user"]["display_name"])
        .or_else(|| s(&me["user"]["username"]))
        .unwrap_or_else(|| "?".into())
}

/// the twitch permission packs this terminal still needs: (what, link).
fn missing_scopes(me: &serde_json::Value, base: &str) -> Vec<(&'static str, String)> {
    let tw = &me["twitch"];
    let mut v = vec![];
    if tw["linked"].as_bool() != Some(true) {
        return v;
    }
    if tw["can_send"].as_bool() == Some(false) {
        v.push(("chat", format!("{base}/api/auth/login?scopes=chatsend")));
    }
    if tw["can_mod"].as_bool() == Some(false) {
        v.push(("mod", format!("{base}/api/auth/login?scopes=mod")));
    }
    v
}

/// say what twitch still needs, and (on a terminal) offer to open it. default no.
/// the server takes one permission pack per link, so two needs are two links.
fn offer_scopes(
    need: &[(&str, String)],
    tty: bool,
    input: &mut dyn BufRead,
    open: &mut dyn FnMut(&str),
) {
    if need.is_empty() {
        return;
    }
    let what: Vec<&str> = need.iter().map(|n| n.0).collect();
    println!("{}", trf("cli.scopes_need", &[("what", &what.join(" + "))]));
    for (_, url) in need {
        println!("  {url}");
    }
    if !tty {
        return;
    }
    print!(
        "{} ",
        tr(if need.len() > 1 {
            "cli.open_them_prompt"
        } else {
            "cli.open_it_prompt"
        })
    );
    let _ = std::io::stdout().flush();
    let mut ans = String::new();
    if input.read_line(&mut ans).is_ok() && matches!(ans.trim(), "y" | "Y" | "yes") {
        for (_, url) in need {
            open(url);
        }
    }
}

/// a person is at both ends (not a pipe or a script): the chat may open, a question may be asked.
pub(crate) fn at_a_terminal() -> bool {
    std::io::stdin().is_terminal() && std::io::stdout().is_terminal()
}

/// best effort, and never in the way: the url is already printed. one opener for the whole program
/// (openurl.rs): nothing starts without a graphical session, and what starts never gets the terminal.
pub(crate) fn open_browser(url: &str) {
    crate::openurl::open_quietly(url);
}

/// who is logged in and what each platform lets them do. never the token.
/// what this login was not given, as the lines that say so (locale keys). a login from before
/// the mod panel has `mod` and lacks `modpanel`: ban, timeout and delete work, the panel does not.
fn scope_gaps(scopes: &[String]) -> Vec<&'static str> {
    let has = |s: &str| scopes.iter().any(|x| x == s);
    let mut gaps = Vec::new();
    if !has("mod") {
        gaps.push("cli.no_mod_tools");
    } else if !has("modpanel") {
        gaps.push("cli.no_mod_panel");
    }
    if !has("account") {
        gaps.push("cli.no_account_tools");
    }
    gaps
}

fn print_me(me: &serde_json::Value, base: &str, link_hints: bool) {
    // the server's words reach the terminal: no control characters in them
    let s = |v: &serde_json::Value| v.as_str().map(clean);
    println!("  {}   {}", tr("cli.lbl_account"), account_name(me));
    let scopes: Vec<String> = me["scopes"]
        .as_array()
        .map(|a| a.iter().filter_map(s).collect())
        .unwrap_or_default();
    println!(
        "  {}",
        trf("cli.login_can", &[("scopes", &scopes.join(", "))])
    );
    for note in scope_gaps(&scopes) {
        println!("            {}", tr(note));
    }
    if let Some(e) = s(&me["expires_at"]) {
        println!("  {}", trf("cli.renews", &[("date", &e)]));
    }
    let tw = &me["twitch"];
    if tw["linked"].as_bool() == Some(true) {
        println!("  twitch    {}", s(&tw["login"]).unwrap_or_default());
        if link_hints && tw["can_mod"].as_bool() == Some(false) {
            println!(
                "            {}",
                trf(
                    "cli.to_mod",
                    &[("url", &format!("{base}/api/auth/login?scopes=mod"))]
                )
            );
        }
        if link_hints && tw["can_send"].as_bool() == Some(false) {
            println!(
                "            {}",
                trf(
                    "cli.to_chat",
                    &[("url", &format!("{base}/api/auth/login?scopes=chatsend"))]
                )
            );
        }
    } else {
        println!(
            "  twitch    {}",
            trf(
                "cli.twitch_unlinked",
                &[("url", &format!("{base}/api/auth/login"))]
            )
        );
    }
    print_kick(me, base);
}

fn print_kick(me: &serde_json::Value, base: &str) {
    let k = &me["kick"];
    if k["linked"].as_bool() == Some(true) {
        println!(
            "  kick      {}",
            clean(k["login"].as_str().unwrap_or_default())
        );
    } else {
        println!(
            "  kick      {}",
            trf(
                "cli.kick_unlinked",
                &[("url", &format!("{base}/api/auth/kick/login"))]
            )
        );
    }
}

/// the heatsync account half of `logout`: kill the login on the server, then delete the file. None when no account is logged in here. Some(true) = ended at the server too, Some(false) =
/// forgotten here only.
pub fn logout_account() -> Option<bool> {
    let s = hsauth::load_session()?;
    let client = hsauth::Client::new(&s, std::sync::Arc::new(hsauth::UreqTransport));
    let revoked = client.revoke();
    let removed = hsauth::delete_session();
    // the next login may be another account's: nothing is known to be on it yet
    rulesacked::clear();
    crate::liststore::forget_use();
    // the account's pins leave with the login; the ones pinned only on this machine stay
    let mut favs = crate::shelf::device_favorites();
    if favs.owes_login() {
        favs.forget_account();
        crate::shelf::keep_device_favorites(&favs);
    }
    match (revoked, removed) {
        (revoked, true) => Some(revoked),
        (_, false) => {
            eprintln!("{}", tr("cli.delete_failed"));
            std::process::exit(1);
        }
    }
}

/// one line per platform login: who is logged in and the command that ends it, never the token. with
/// no heatsync login (`all`) every door is named, the closed ones with the command that opens them: a
/// person checking "am i logged out of heatsync, and in on twitch only?" reads it off three lines.
fn platform_lines(auth: &config::Auth, all: bool, twitch_can: Option<String>) -> Vec<String> {
    // the three names padded to one width, so the states line up
    let door = |name: &str| format!("{name:<8}");
    let out = |name: &str, cmd: &str| {
        format!(
            "{}   {}  \u{b7}  heatsync-tui {cmd}",
            door(name),
            tr("cli.not_logged_in")
        )
    };
    let line = |plat: &str, name: &Option<String>, token: &Option<String>| match token {
        Some(_) => Some(format!(
            "{}  \u{b7}  heatsync-tui logout {plat}",
            trf(
                "cli.status_platform",
                &[
                    ("platform", door(plat).as_str()),
                    (
                        "name",
                        name.as_deref().filter(|n| !n.is_empty()).unwrap_or("?"),
                    ),
                ],
            )
        )),
        None => all.then(|| out(plat, &format!("login {plat}"))),
    };
    all.then(|| out("heatsync", "login"))
        .into_iter()
        .chain(line("twitch", &auth.twitch_user, &auth.twitch_oauth))
        .chain(twitch_can.map(|c| format!("          {c}")))
        .chain(line("kick", &auth.kick_user, &auth.kick_token))
        .collect()
}

/// what the twitch login on this machine may do, as twitch itself says it (follows and whispers among them).
/// a login twitch will not vouch for right now, or an answer that did not come, adds no line.
fn twitch_can(check: grant::Check) -> Option<String> {
    match check {
        grant::Check::Valid { scopes, .. } if !scopes.is_empty() => {
            let held: Vec<String> = scopes.iter().map(|s| clean(s)).collect();
            let can = trf("cli.login_can", &[("scopes", &held.join(", "))]);
            // a login made before the one-login ask lacks some: said once here, and asked once when a feature needs one
            let lacking = crate::union::missing(Platform::Twitch, &scopes).len();
            Some(if lacking == 0 {
                can
            } else {
                let more = trf("cli.login_asks_once", &[("n", &lacking.to_string())]);
                format!("{can}\n          {more}")
            })
        }
        _ => None,
    }
}

const ADMIN_EXPIRED: &str =
    "admin glance: admin token expired (~/.config/heatsync/token) — skip or refresh it";

/// `heatsync-tui status` — who is logged in and what they can do. if an admin
/// token is configured it also prints the operator's admin glance (mod queue, reports,
/// NCMEC backlog, capacity); no vanity concurrent-user count on purpose.
pub fn status() -> std::io::Result<()> {
    let base = hsauth::base_url().unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(1);
    });
    let auth = config::load_auth();
    let session = hsauth::load_session();
    let twitch_can = auth
        .twitch_oauth
        .as_deref()
        .and_then(|t| twitch_can(grant::Live.validate(t)));
    let platforms = platform_lines(&auth, session.is_none(), twitch_can);
    match session {
        None => {}
        Some(s) => {
            let client = hsauth::Client::new(&s, std::sync::Arc::new(hsauth::UreqTransport));
            println!("{}", trf("cli.logged_in_to", &[("base", &s.base)]));
            match client.me() {
                Ok(me) => print_me(&me, &base, true),
                Err(e) => {
                    if hsauth::is_logged_out(&e) {
                        client.forget();
                    }
                    println!("  {e}");
                    std::process::exit(1);
                }
            }
        }
    }
    for l in &platforms {
        println!("  {l}");
    }
    let Some(token) = auth.admin_token else {
        return Ok(());
    };
    println!();
    let health = http::admin_health(&token);
    if health.is_none() && http::admin_token_rejected(http::BASE, &token) {
        println!("{ADMIN_EXPIRED}");
        return Ok(());
    }
    let mut ok = true;
    let mod_queue = http::admin_mod_queue_total(&token);
    let reports = http::admin_pending_reports(&token);
    let ncmec = http::admin_ncmec_backlog(&token);

    println!("heatsync — prod status");
    match &health {
        Some(h) => {
            println!(
                "  postgres: {}   redis: {}",
                h.postgres_status, h.redis_status
            );
            println!(
                "  cpu {:>5.1}%   ram {:>5.1}%   disk {:>5.1}%   errors/min {:.1}",
                h.cpu_usage, h.ram_usage, h.disk_usage, h.error_rate
            );
            println!(
                "  ws conns: {}   msgs/min: {:.0}",
                h.ws_connections, h.messages_per_minute
            );
        }
        None => {
            println!("  health: unreachable (auth expired? check ~/.config/heatsync/token)");
            ok = false;
        }
    }
    match mod_queue {
        Some(n) => println!("  mod queue:    {n:>4}  pending"),
        None => {
            println!("  mod queue:    ?     (request failed)");
            ok = false;
        }
    }
    match reports {
        Some(n) => println!("  reports:      {n:>4}  pending"),
        None => {
            println!("  reports:      ?     (request failed)");
            ok = false;
        }
    }
    match ncmec {
        Some(n) if n > 0 => println!("  ncmec:        {n:>4}  STUCK — needs a look"),
        Some(_) => println!("  ncmec:           0  clear"),
        None => {
            println!("  ncmec:        ?     (request failed)");
            ok = false;
        }
    }
    if !ok {
        std::process::exit(1);
    }
    Ok(())
}

/// `heatsync probe [channels…]` — connect to the live relay, print raw lines
/// for 8s, report the count. an end-to-end WS smoke test (and a debug tap).
pub fn probe(args: &[String]) -> std::io::Result<()> {
    let subs = if args.is_empty() {
        vec![(Platform::Twitch, "xqc".to_string())]
    } else {
        if let Some(bad) = args.iter().find_map(|a| crate::bad_part(a)) {
            eprintln!("{}", trf("open.bad", &[("name", bad)]));
            std::process::exit(2);
        }
        args.iter().map(|a| split_channel(a)).collect()
    };
    eprintln!("probing {} channel(s) for 8s…", subs.len());
    let (rx, _out) = net::spawn(subs, None, false);
    let deadline = Instant::now() + Duration::from_secs(8);
    let mut n = 0u32;
    while let Some(rem) = deadline.checked_duration_since(Instant::now()) {
        match rx.recv_timeout(rem) {
            Ok(ChatEvent::Line(l) | ChatEvent::Replay(l)) => {
                println!(
                    "[{}/{}] {}: {}",
                    l.platform.id(),
                    l.channel,
                    l.user,
                    l.content
                );
                n += 1;
            }
            Ok(ChatEvent::Connected) => eprintln!("· connected"),
            Ok(ChatEvent::Disconnected) => eprintln!("· disconnected"),
            Ok(_) => {}
            Err(_) => break,
        }
    }
    eprintln!("{n} lines in 8s");
    Ok(())
}

/// trim an ISO timestamp to `HH:MM:SS` for terminal density.
fn short_ts(ts: &str) -> &str {
    ts.split('T')
        .nth(1)
        .map(|t| t.get(..8).unwrap_or(t))
        .unwrap_or(ts)
}

/// where `render-test` leaves its files: a new folder of its own in the temp dir. it must not exist yet, so
/// a link planted at a guessable name is never written through (and there is no /tmp on windows).
fn render_dir() -> std::io::Result<std::path::PathBuf> {
    let d = std::env::temp_dir().join(format!("hs-render-test-{}", std::process::id()));
    #[cfg(unix)]
    let b = {
        use std::os::unix::fs::DirBuilderExt;
        let mut b = std::fs::DirBuilder::new();
        b.mode(0o700);
        b
    };
    #[cfg(not(unix))]
    let b = std::fs::DirBuilder::new();
    b.create(&d)?;
    Ok(d)
}

/// `heatsync render-test <base-url> [overlay-url…]` — VERIFICATION harness (not a
/// user command). composites a stack via the real pipeline and dumps the result:
/// the composited RGBA frame(s) as PNG, and the actual sixel bytes the terminal
/// would receive. decode those (sixel2png) to prove rendering end-to-end without
/// needing to eyeball a live terminal. run with `env -u TMUX` for raw (unwrapped)
/// sixel.
pub fn render_test(args: &[String]) -> std::io::Result<()> {
    use ratatui_image::picker::ProtocolType;

    if args.is_empty() {
        eprintln!("usage: heatsync-tui render-test <base-url> [overlay-url …]");
        return Ok(());
    }
    let key = args.join("\n");
    let Some(frames) = crate::emote::render::composite_frames(&key, 32) else {
        eprintln!("render-test: composite failed (fetch/decode)");
        return Ok(());
    };
    let (w, h) = (frames[0].0.width(), frames[0].0.height());
    eprintln!(
        "render-test: {} layer(s) → {} composited frame(s), {w}x{h}px",
        args.len(),
        frames.len()
    );
    if frames.len() > 1 {
        let total: u32 = frames.iter().map(|f| f.1.max(20)).sum();
        let fps = frames.len() as f64 * 1000.0 / total.max(1) as f64;
        eprintln!(
            "  authored: {:.0}ms loop at {fps:.1}fps (a 100ms redraw cadence would \
             show {:.0} of these {} frames)",
            total,
            (total as f64 / 100.0).floor(),
            frames.len()
        );
    }
    let idxs = if frames.len() > 1 {
        vec![0usize, frames.len() / 2]
    } else {
        vec![0usize]
    };
    let out = render_dir()?;
    for i in &idxs {
        let p = out.join(format!("emote_composite_{i}.png"));
        if frames[*i].0.save(&p).is_ok() {
            eprintln!("  composite frame {i} → {}", p.display());
        }
    }
    // run the REAL sizing + palette + encode path for an 8x16 cell terminal and
    // report the two things that were broken: the cell footprint, and how much
    // the sixel payload churns between consecutive frames. that churn IS the
    // flashing — a shared palette should leave only real motion changing.
    let (cw, ch) = (8u16, 16u16);
    // from_fontsize is deprecated but the only stdin-free constructor with a known cell size
    #[allow(deprecated)]
    let mut picker = ratatui_image::picker::Picker::from_fontsize((cw, ch));
    picker.set_protocol_type(ProtocolType::Sixel);
    let block_h = crate::emote::render::EMOTE_H as u32 * ch as u32;
    let w_cells = crate::emote::render::width_cells(w as f32 / h as f32, cw, ch);
    eprintln!(
        "  footprint on an {cw}x{ch} cell: {w_cells}x{} cells = {}x{block_h}px (source {w}x{h})",
        crate::emote::render::EMOTE_H,
        w_cells as u32 * cw as u32,
    );

    let take = frames.len().min(24);
    let mut canvases: Vec<image::RgbaImage> = frames[..take]
        .iter()
        .map(|(f, _)| crate::emote::render::fit_center(f, w_cells as u32 * cw as u32, block_h))
        .collect();
    for c in &mut canvases {
        crate::emote::render::flatten_onto_black(c);
    }
    let raw = encode_all(&picker, &canvases, w_cells);
    crate::emote::render::stabilize_palette(&mut canvases);
    let stable = encode_all(&picker, &canvases, w_cells);

    if let Some(first) = stable.first() {
        let six = out.join("emote_sixel.six");
        std::fs::write(&six, first)?;
        let wrapped = first.contains("tmux;");
        eprintln!(
            "  sixel bytes → {} ({} bytes){}",
            six.display(),
            first.len(),
            if wrapped {
                " [tmux-wrapped — rerun with `env -u TMUX`]"
            } else {
                ""
            }
        );
    }
    if take > 1 {
        let px = (w_cells as u32 * cw as u32, block_h);
        eprintln!("  pixels changing between consecutive frames (lower = less shimmer):");
        eprintln!(
            "    per-frame palette (before): {:.1}%",
            pixel_churn(&raw, px) * 100.0
        );
        eprintln!(
            "    shared palette   (after):  {:.1}%",
            pixel_churn(&stable, px) * 100.0
        );
        eprintln!(
            "    source frames actually differ by: {:.1}% (the real motion)",
            source_churn(&canvases_src(
                &frames[..take],
                w_cells as u32 * cw as u32,
                block_h
            )) * 100.0
        );
    }
    Ok(())
}

fn canvases_src(frames: &[(image::RgbaImage, u32)], tw: u32, th: u32) -> Vec<image::RgbaImage> {
    frames
        .iter()
        .map(|(f, _)| {
            let mut c = crate::emote::render::fit_center(f, tw, th);
            crate::emote::render::flatten_onto_black(&mut c);
            c
        })
        .collect()
}

/// mean fraction of pixels differing between consecutive source frames — the
/// floor. anything a decoded sixel churns ABOVE this is encoder shimmer.
fn source_churn(frames: &[image::RgbaImage]) -> f64 {
    if frames.len() < 2 {
        return 0.0;
    }
    let mut total = 0.0;
    for w in frames.windows(2) {
        let n = w[0].pixels().len().max(1);
        let diff = w[0]
            .pixels()
            .zip(w[1].pixels())
            .filter(|(a, b)| a != b)
            .count();
        total += diff as f64 / n as f64;
    }
    total / (frames.len() - 1) as f64
}

/// decode each sixel back to pixels and report the mean fraction that changes
/// between consecutive frames. this is what the eye sees flicker.
fn pixel_churn(frames: &[String], (w, h): (u32, u32)) -> f64 {
    let decoded: Vec<Vec<u32>> = frames.iter().map(|s| sixel_decode(s, w, h)).collect();
    if decoded.len() < 2 {
        return 0.0;
    }
    let mut total = 0.0;
    for pair in decoded.windows(2) {
        let n = (w * h) as usize;
        let diff = pair[0].iter().zip(&pair[1]).filter(|(a, b)| a != b).count();
        total += diff as f64 / n.max(1) as f64;
    }
    total / (decoded.len() - 1) as f64
}

/// minimal sixel reader — enough of the grammar to rebuild the pixel grid an
/// emote encodes to (palette defs, color select, 6-pixel data bytes, RLE, `$`
/// carriage return, `-` newline). verification-only.
fn sixel_decode(data: &str, w: u32, h: u32) -> Vec<u32> {
    let mut out = vec![0u32; (w * h) as usize];
    let mut palette = std::collections::HashMap::new();
    let b: Vec<char> = data.chars().collect();
    let mut i = 0usize;
    // skip to the start of sixel data (after the `q` of the DCS header)
    while i < b.len() && b[i] != 'q' {
        i += 1;
    }
    i += 1;
    let (mut x, mut band, mut color) = (0u32, 0u32, 0u32);
    let num = |b: &[char], i: &mut usize| -> u32 {
        let mut n = 0u32;
        while *i < b.len() && b[*i].is_ascii_digit() {
            n = n
                .saturating_mul(10)
                .saturating_add(b[*i] as u32 - '0' as u32);
            *i += 1;
        }
        n
    };
    while i < b.len() {
        match b[i] {
            '#' => {
                i += 1;
                let idx = num(&b, &mut i);
                if i < b.len() && b[i] == ';' {
                    i += 1;
                    let _mode = num(&b, &mut i);
                    let mut c = [0u32; 3];
                    for slot in c.iter_mut() {
                        if i < b.len() && b[i] == ';' {
                            i += 1;
                        }
                        *slot = num(&b, &mut i);
                    }
                    palette.insert(idx, (c[0] << 16) | (c[1] << 8) | c[2] | 1 << 24);
                }
                color = idx;
            }
            '!' => {
                i += 1;
                let n = num(&b, &mut i);
                if i < b.len() {
                    let ch = b[i];
                    i += 1;
                    for _ in 0..n {
                        put(
                            &mut out,
                            w,
                            h,
                            x,
                            band,
                            ch,
                            *palette.get(&color).unwrap_or(&0),
                        );
                        x += 1;
                    }
                }
            }
            '$' => {
                x = 0;
                i += 1;
            }
            '-' => {
                x = 0;
                band += 1;
                i += 1;
            }
            '"' => {
                i += 1;
                while i < b.len() && (b[i].is_ascii_digit() || b[i] == ';') {
                    i += 1;
                }
            }
            c if ('?'..='~').contains(&c) => {
                put(
                    &mut out,
                    w,
                    h,
                    x,
                    band,
                    c,
                    *palette.get(&color).unwrap_or(&0),
                );
                x += 1;
                i += 1;
            }
            _ => i += 1,
        }
    }
    out
}

fn put(out: &mut [u32], w: u32, h: u32, x: u32, band: u32, ch: char, rgb: u32) {
    if x >= w {
        return;
    }
    let bits = (ch as u32).wrapping_sub('?' as u32);
    for bit in 0..6u32 {
        if bits & (1 << bit) != 0 {
            let y = band * 6 + bit;
            if y < h {
                out[(y * w + x) as usize] = rgb;
            }
        }
    }
}

fn encode_all(
    picker: &ratatui_image::picker::Picker,
    canvases: &[image::RgbaImage],
    w_cells: u16,
) -> Vec<String> {
    let size = ratatui::layout::Rect::new(0, 0, w_cells, crate::emote::render::EMOTE_H);
    canvases
        .iter()
        .filter_map(|c| {
            match picker.new_protocol(
                image::DynamicImage::ImageRgba8(c.clone()),
                size,
                ratatui_image::Resize::Fit(None),
            ) {
                Ok(ratatui_image::protocol::Protocol::Sixel(s)) => Some(s.data),
                _ => None,
            }
        })
        .collect()
}

/// `heatsync diag` — console/graphics diagnostic. no network, no TUI. prints
/// every input the emote-tier decision depends on, says which tier it would
/// pick and WHY the others were rejected, then (on a usable console) paints a
/// test rectangle straight to /dev/fb0 so scanout can be confirmed by eye.
pub fn diag(_args: &[String]) -> std::io::Result<()> {
    crate::emote::switch::set_names(crate::config::load().emotes_names);
    let env = |k: &str| std::env::var(k).unwrap_or_else(|_| "<unset>".into());
    println!(
        "TERM={}  TMUX={}  WAYLAND_DISPLAY={}  DISPLAY={}",
        env("TERM"),
        if std::env::var_os("TMUX").is_some() {
            "set"
        } else {
            "<unset>"
        },
        env("WAYLAND_DISPLAY"),
        env("DISPLAY")
    );

    let (cols, rows) = match crossterm::terminal::size() {
        Ok((c, r)) => {
            println!("crossterm size = {c}x{r} cells");
            (c, r)
        }
        Err(e) => {
            println!("crossterm size = ERR {e}");
            (0, 0)
        }
    };

    // glyph coverage: the kernel console font is 256/512 glyphs, so any of these
    // that show as blank/garbage explain missing UI chrome.
    println!("glyphs (blank = font can't map it): '\u{276f}' '\u{2588}' '\u{25cf}' '\u{25cb}' '\u{2500}' '\u{2502}' '\u{250c}'");

    println!("--- tier decision ---");
    let mut reasons: Vec<String> = Vec::new();
    if crate::emote::switch::names_only() {
        reasons.push("emotes=names in the config file".into());
    }
    if std::env::var_os("TMUX").is_some() {
        let client = std::process::Command::new("tmux")
            .args(["display", "-p", "#{client_termname}"])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default();
        println!("tmux client_termname = {client:?}");
        if client != "linux" {
            reasons.push(format!("tmux client is {client:?}, not a kernel console"));
        }
    } else {
        if std::env::var("TERM").ok().as_deref() != Some("linux") {
            reasons.push("TERM != linux and not in tmux".into());
        }
        if std::env::var_os("WAYLAND_DISPLAY").is_some() {
            reasons.push("WAYLAND_DISPLAY set (fb0 is not the scanned-out surface)".into());
        }
        if std::env::var_os("DISPLAY").is_some() {
            reasons.push("DISPLAY set (fb0 is not the scanned-out surface)".into());
        }
    }
    if cols == 0 || rows == 0 {
        reasons.push("terminal size reported 0 — fb tier needs a real cell grid".into());
    }

    #[cfg(target_os = "linux")]
    {
        match crate::emote::fbdev::Framebuffer::new("/dev/fb0") {
            Err(e) => reasons.push(format!("/dev/fb0 open failed: {e:?}")),
            Ok(fb) => {
                let v = fb.var_screen_info.clone();
                let f = fb.fix_screen_info.clone();
                println!(
                    "fb0: {}x{} bpp={} line_length={} smem_len={} xoff={} yoff={}",
                    v.xres,
                    v.yres,
                    v.bits_per_pixel,
                    f.line_length,
                    f.smem_len,
                    v.xoffset,
                    v.yoffset
                );
                println!(
                    "fb0 bitfields: r=({},{}) g=({},{}) b=({},{})",
                    v.red.offset,
                    v.red.length,
                    v.green.offset,
                    v.green.length,
                    v.blue.offset,
                    v.blue.length
                );
                println!("fb0 size = {} bytes", fb.size());
                if cols > 0 && rows > 0 {
                    println!(
                        "cell = {}x{} px",
                        (v.xres / cols as u32).max(1),
                        (v.yres / rows as u32).max(1)
                    );
                }
                if reasons.is_empty() {
                    paint_test(
                        fb,
                        v.xres,
                        v.yres,
                        f.line_length,
                        (v.bits_per_pixel / 8).max(1),
                    );
                }
            }
        }
    }

    #[cfg(target_os = "linux")]
    println!("{}", emoji_font_line());
    if reasons.is_empty() {
        println!("=> framebuffer tier ACTIVE");
    } else {
        println!("=> framebuffer tier REJECTED:");
        for r in &reasons {
            println!("   - {r}");
        }
        println!("   (falls back to the terminal-graphics tier, else text)");
    }
    println!("--- terminal pictures ---");
    for line in crate::emote::render::tier_report() {
        println!("{line}");
    }
    Ok(())
}

/// whether a colour emoji font was found for the console's emoji pictures, and
/// which; with none, the plain fix. said here only, never in the chat view. the
/// file's name only: diag output gets pasted into bug reports, and a path can hold
/// a home folder.
#[cfg(target_os = "linux")]
fn emoji_font_line() -> String {
    use crate::emote::emojifind::{search, Found};
    const FIX: &str = "install a colour emoji font, e.g. noto-fonts-emoji";
    let name = |p: &std::path::Path| {
        p.file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
    };
    match search() {
        Found::Font(f) => format!("colour emoji font: {}", name(f.path())),
        Found::Colr(p) => format!(
            "colour emoji font: none usable, {} draws in colour layers the console cannot copy, emoji show as `::` ({FIX})",
            name(&p)
        ),
        Found::None => format!("colour emoji font: none, emoji show as `::` ({FIX})"),
    }
}

/// paint an orange 200x100 block at (100,100) straight to the framebuffer and
/// hold it, so "did anything reach the screen" is answered by looking.
#[cfg(target_os = "linux")]
fn paint_test(fb: crate::emote::fbdev::Framebuffer, xres: u32, yres: u32, line_len: u32, bpp: u32) {
    use crate::emote::fbdev::Dev;
    let (w, h) = (
        200u32.min(xres.saturating_sub(100)),
        100u32.min(yres.saturating_sub(100)),
    );
    // heatsync orange #ff8700, written little-endian for xrgb8888.
    let px: Vec<u8> = [0x00u8, 0x87, 0xff, 0x00]
        .iter()
        .copied()
        .cycle()
        .take(bpp as usize)
        .collect();
    let row: Vec<u8> = px
        .iter()
        .copied()
        .cycle()
        .take((w * bpp) as usize)
        .collect();
    for y in 100..(100 + h) {
        let off = y as u64 * line_len as u64 + 100 * bpp as u64;
        if fb.write_at(&row, off).is_err() {
            break;
        }
    }
    println!("painted an ORANGE block at px(100,100) size 200x100 — holding 5s");
    std::thread::sleep(std::time::Duration::from_secs(5));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(rows: usize, next: Option<&str>, from: Option<&str>) -> http::ArchivePage {
        let row = serde_json::json!({"platform": "twitch", "channel": "c", "username": "u",
            "message": "m", "timestamp": "2026-12-12T10:20:30Z"});
        serde_json::from_value(serde_json::json!({
            "results": vec![row; rows], "next_cursor": next,
            "coverage": {"scannedFrom": from},
        }))
        .unwrap()
    }

    /// pages answered in order; the cursors and limits asked with, and the rows printed
    fn walk(pages: Vec<Option<http::ArchivePage>>) -> (Walked, Vec<(u32, Option<String>)>, usize) {
        let mut pages = pages.into_iter();
        let mut asked = Vec::new();
        let mut printed = 0;
        let w = walk_search(
            |limit, cursor| {
                asked.push((limit, cursor.map(str::to_string)));
                pages.next().flatten()
            },
            |_| printed += 1,
            |_| {},
        );
        (w, asked, printed)
    }

    #[test]
    fn a_search_reads_on_past_empty_days_until_it_finds_the_word() {
        let (w, asked, printed) = walk(vec![
            Some(page(0, Some("2026-12-12|0"), Some("2026-12-13"))),
            Some(page(0, Some("2026-12-11|0"), None)),
            Some(page(2, Some("2026-12-05|0"), Some("2026-12-06"))),
            Some(page(1, None, Some("2026-12-01"))),
        ]);
        assert_eq!(w, Walked::Found { short: None });
        assert_eq!(printed, 3);
        assert_eq!(
            asked,
            vec![
                (50, None),
                (50, Some("2026-12-12|0".into())),
                (50, Some("2026-12-11|0".into())),
                (48, Some("2026-12-05|0".into())),
            ]
        );
    }

    #[test]
    fn a_search_stops_when_full_when_the_archive_ends_or_when_its_pages_are_spent() {
        // full: the rest is not asked for
        let (w, asked, printed) = walk(vec![
            Some(page(60, Some("x"), None)),
            Some(page(5, None, None)),
        ]);
        assert_eq!(
            (w, asked.len(), printed),
            (Walked::Found { short: None }, 1, 50)
        );
        // the archive ran out: a plain "no matches"
        let (w, ..) = walk(vec![
            Some(page(0, Some("a"), Some("2026-12-10"))),
            Some(page(0, None, None)),
        ]);
        assert_eq!(w, Walked::Nothing { since: None });
        // the budget ran out: "no matches since" the oldest day looked at
        let many = (0..20)
            .map(|i| {
                Some(page(
                    0,
                    Some(&format!("c{i}")),
                    Some(&format!("2026-11-{:02}", 28 - i)),
                ))
            })
            .collect();
        let (w, asked, _) = walk(many);
        assert_eq!(asked.len(), SEARCH_PAGES);
        assert_eq!(
            w,
            Walked::Nothing {
                since: Some("2026-11-17".into())
            }
        );
        // a cursor handed back unchanged is not asked for twice
        let (_, asked, _) = walk(vec![
            Some(page(0, Some("same"), None)),
            Some(page(0, Some("same"), None)),
        ]);
        assert_eq!(asked.len(), 2);
        // rows found but the budget ran out with room for more: it says how far back it looked
        let some = (0..20)
            .map(|i| {
                Some(page(
                    1,
                    Some(&format!("c{i}")),
                    Some(&format!("2026-11-{:02}", 28 - i)),
                ))
            })
            .collect();
        let (w, _, printed) = walk(some);
        assert_eq!(
            (w, printed),
            (
                Walked::Found {
                    short: Some("2026-11-17".into())
                },
                SEARCH_PAGES
            )
        );
    }

    #[test]
    fn a_search_that_cannot_reach_the_archive_says_so_and_a_later_failure_keeps_what_it_found() {
        assert_eq!(walk(vec![None]).0, Walked::Failed);
        assert_eq!(
            walk(vec![Some(page(1, Some("a"), Some("2026-12-13"))), None]).0,
            Walked::Found {
                short: Some("2026-12-13".into())
            }
        );
        assert_eq!(
            walk(vec![Some(page(0, Some("a"), Some("2026-12-13"))), None]).0,
            Walked::Nothing {
                since: Some("2026-12-13".into())
            }
        );
        // a date that is not one is not printed
        assert_eq!(
            walk(vec![
                Some(page(0, Some("a"), Some("\u{1b}[2J-12-13"))),
                None
            ])
            .0,
            Walked::Nothing { since: None }
        );
    }

    #[test]
    fn a_top_row_names_what_opens_the_channel_and_a_youtube_row_its_channel_too() {
        let e = |v: serde_json::Value| {
            crate::picker::entry_of(&serde_json::from_value(v).unwrap()).unwrap()
        };
        let kick = e(
            serde_json::json!({"username": "n_07", "platform": "kick", "viewerCount": 53_000,
            "category": "IRL", "title": "hi\u{1b}[2J there"}),
        );
        assert_eq!(
            top_row(&kick, 12, None),
            "[K] kick:n_07       53k  IRL · hi[2J there"
        );
        let uc = "UCexample000000000000004";
        let yt = e(
            serde_json::json!({"username": uc.to_lowercase(), "displayName": "BIGTV",
            "platform": "youtube", "channelId": uc, "viewerCount": 9, "title": "news"}),
        );
        assert_eq!(
            top_row(&yt, 0, None),
            format!("[Y] yt:{uc}      9  BIGTV · news")
        );
        // on a terminal the row is cut to its width
        assert_eq!(top_row(&kick, 12, Some(20)).chars().count(), 20);
    }

    #[test]
    fn a_printed_row_carries_no_escape_sequence_a_chatter_typed() {
        let evil = "hi\u{1b}]52;c;cm0gLXJm\u{7}\u{1b}[2J\u{9b}31m\u{202e}there\nnext";
        let row: serde_json::Value = serde_json::json!({
            "platform": "twitch", "channel": "x_7\u{1b}[31m", "username": "a\u{1b}[5mb",
            "message": evil, "timestamp": "2026-12-12T10:20:30Z",
        });
        let m: http::ArchiveMsg = serde_json::from_value(row).unwrap();
        let hot: http::HotMsg = serde_json::from_value(serde_json::json!({
            "content": evil, "username": "a", "display_name": "b\u{7}", "subject": "\u{1b}c",
            "heat": 1.0, "max_heat": 2.0,
        }))
        .unwrap();
        for out in [log_row(&m), dated_row(&m), search_row(&m), hot_row(&hot)] {
            assert!(
                !out.chars().any(|c| c.is_control() || c == '\u{202e}'),
                "{out:?}"
            );
            assert!(out.contains("hi]52;c;cm0gLXJm[2J31mtherenext"), "{out:?}");
        }
        assert_eq!(
            log_row(&m),
            "10:20:30  a[5mb: hi]52;c;cm0gLXJm[2J31mtherenext"
        );
        assert_eq!(
            dated_row(&m),
            "2026-12-12 10:20:30  a[5mb: hi]52;c;cm0gLXJm[2J31mtherenext"
        );
        // the suffix a sender's app adds to repeat a line is not part of what they said
        let again: http::ArchiveMsg = serde_json::from_value(serde_json::json!({
            "username": "u", "message": "same again \u{e0000}", "timestamp": "2026-12-12T10:20:30Z",
        }))
        .unwrap();
        assert_eq!(log_row(&again), "10:20:30  u: same again");
    }

    #[test]
    fn a_server_timestamp_never_panics_the_clock_cut() {
        assert_eq!(short_ts("2026-12-12T10:20:30.123Z"), "10:20:30");
        assert_eq!(short_ts("2026-12-12T10:20"), "10:20");
        // a cut that would land inside a character is not taken
        assert_eq!(short_ts("2026-12-12T1234567é"), "1234567é");
        assert_eq!(short_ts("no clock here"), "no clock here");
    }

    #[test]
    fn the_log_date_is_a_plain_date_and_nothing_that_could_reach_the_address() {
        assert!(is_date("2026-12-12"));
        for bad in [
            "",
            "2026-12-1",
            "2026/12/12",
            "2026-12-12&limit=9",
            "x026-12-12",
            "２０２６-12-12",
        ] {
            assert!(!is_date(bad), "{bad:?}");
        }
    }

    #[test]
    fn render_test_gets_a_folder_of_its_own_and_never_reuses_one() {
        let d = render_dir().expect("a new folder");
        assert!(d.starts_with(std::env::temp_dir()) && d.is_dir());
        assert!(render_dir().is_err(), "a name already taken is refused");
        let _ = std::fs::remove_dir(&d);
    }
    use serde_json::{json, Value};
    use std::io::Read;
    use std::sync::{Arc, Mutex};

    struct Fake(Mutex<Vec<Result<(u16, Value), String>>>);
    impl hsauth::Transport for Fake {
        fn call(
            &self,
            _: &str,
            _: &str,
            _: Option<&str>,
            _: Option<&Value>,
        ) -> Result<(u16, Value), String> {
            self.0.lock().unwrap().remove(0)
        }
    }

    fn client(me: Value) -> hsauth::Client {
        let s = hsauth::Session::new("hscli_X".into(), "https://h.test".into(), String::new());
        hsauth::Client::new(&s, Arc::new(Fake(Mutex::new(vec![Ok((200, me))]))))
    }

    fn me(can_send: bool, can_mod: bool) -> Value {
        json!({"user": {"display_name": "Me_own"}, "scopes": ["chat"],
               "twitch": {"linked": true, "login": "m", "can_send": can_send, "can_mod": can_mod},
               "kick": {"linked": false}})
    }

    fn run(me_v: Value, tty: bool, answer: &str) -> (bool, Vec<String>) {
        let mut opened = vec![];
        let go = finish_login(
            &client(me_v),
            "https://h.test",
            tty,
            &mut answer.as_bytes(),
            &mut |u| opened.push(u.to_string()),
        );
        (go, opened)
    }

    #[test]
    fn status_says_what_a_login_lacks_and_an_old_mod_login_lacks_the_panel() {
        let v = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            scope_gaps(&v(&["chat"])),
            ["cli.no_mod_tools", "cli.no_account_tools"]
        );
        assert_eq!(
            scope_gaps(&v(&["chat", "mod", "account"])),
            ["cli.no_mod_panel"]
        );
        assert!(scope_gaps(&v(&["chat", "mod", "modpanel", "account"])).is_empty());
    }

    #[test]
    fn status_names_each_platform_login_and_never_a_token() {
        let auth = config::auth_of(
            &[
                ("twitch_user", "amy"),
                ("twitch_oauth", "SECRET1"),
                ("kick_token", "SECRET2"),
            ]
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
            [None, None, None, None],
        );
        let lines = platform_lines(&auth, false, None);
        assert_eq!(lines.len(), 2);
        assert!(lines[0].contains("twitch") && lines[0].contains("amy"));
        assert!(
            lines[1].contains("kick") && lines[1].contains('?'),
            "no name kept: a question mark"
        );
        assert!(!lines.join("").contains("SECRET"));
        // each says how to end it
        assert!(lines[0].ends_with("heatsync-tui logout twitch"));
        assert!(lines[1].ends_with("heatsync-tui logout kick"));
        assert!(platform_lines(
            &config::auth_of(&Default::default(), [None, None, None, None]),
            false,
            None
        )
        .is_empty());
    }

    /// "am i logged out of heatsync and in on twitch only?" is read off `status`: with no heatsync login
    /// every door has its line, the closed ones with the command that opens them.
    #[test]
    fn status_lists_what_the_twitch_login_may_do_follows_and_whispers_included() {
        let valid = |s: &[&str]| grant::Check::Valid {
            login: "amy".into(),
            client_id: "C".into(),
            user_id: "1".into(),
            scopes: s.iter().map(|x| x.to_string()).collect(),
        };
        let can = twitch_can(valid(&[
            "chat:read",
            "user:read:follows",
            "user:read:whispers",
        ]))
        .expect("a line");
        assert!(
            can.contains("user:read:follows") && can.contains("user:read:whispers"),
            "{can}"
        );
        // an older login says how many permissions it will ask for once, and how to do it now
        assert!(
            can.contains("18 permissions") && can.contains("heatsync-tui login twitch"),
            "{can}"
        );
        let all: Vec<&str> = crate::union::twitch();
        assert!(!twitch_can(valid(&all))
            .unwrap()
            .contains("permissions not allowed"));
        // not vouched for, or no answer: no line, and the rest of status is untouched
        assert_eq!(twitch_can(grant::Check::Invalid), None);
        assert_eq!(twitch_can(grant::Check::Down), None);
        assert_eq!(twitch_can(valid(&[])), None);
        // the line sits under the twitch row, before kick, and holds no token
        let auth = config::auth_of(
            &[
                ("twitch_user", "amy"),
                ("twitch_oauth", "SECRET1"),
                ("kick_token", "SECRET2"),
            ]
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
            [None, None, None, None],
        );
        let lines = platform_lines(&auth, false, Some(can));
        assert_eq!(lines.len(), 3);
        assert!(
            lines[0].contains("twitch")
                && lines[1].contains("user:read:follows")
                && lines[2].contains("kick")
        );
        assert!(!lines.join("").contains("SECRET"));
    }

    #[test]
    fn status_with_no_heatsync_login_names_all_three_doors_and_the_command_for_each() {
        let auth = config::auth_of(
            &[("twitch_user", "amy"), ("twitch_oauth", "SECRET1")]
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            [None, None, None, None],
        );
        let out = tr("cli.not_logged_in");
        assert_eq!(
            platform_lines(&auth, true, None),
            [
                format!("heatsync   {out}  \u{b7}  heatsync-tui login"),
                format!(
                    "{}  \u{b7}  heatsync-tui logout twitch",
                    trf(
                        "cli.status_platform",
                        &[("platform", "twitch  "), ("name", "amy")]
                    )
                ),
                format!("kick       {out}  \u{b7}  heatsync-tui login kick"),
            ]
        );
        // nothing at all: three closed doors, three commands
        let none = platform_lines(
            &config::auth_of(&Default::default(), [None, None, None, None]),
            true,
            None,
        );
        assert_eq!(none.len(), 3);
        assert!(none.iter().all(|l| l.contains(out)));
        assert!(none[1].ends_with("heatsync-tui login twitch"));
    }

    #[test]
    fn tty_goes_to_chat_scripts_exit() {
        assert!(run(me(true, true), true, "").0);
        assert!(!run(me(true, true), false, "").0);
    }

    #[test]
    fn scope_prompt_defaults_to_no_and_opens_both_on_yes() {
        let (_, o) = run(me(false, false), true, "\n");
        assert!(o.is_empty());
        let (_, o) = run(me(false, false), true, "y\n");
        assert_eq!(
            o,
            [
                "https://h.test/api/auth/login?scopes=chatsend",
                "https://h.test/api/auth/login?scopes=mod"
            ]
        );
    }

    #[test]
    fn no_prompt_without_a_tty_and_nothing_when_complete() {
        // a script never blocks on stdin, even if "y" is sitting there
        assert!(run(me(false, false), false, "y\n").1.is_empty());
        assert!(missing_scopes(&me(true, true), "b").is_empty());
        assert_eq!(missing_scopes(&me(true, false), "b").len(), 1);
    }

    /// one canned reply per connection, then gone.
    fn serve(status: &'static str) -> String {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        std::thread::spawn(move || {
            if let Ok((mut c, _)) = l.accept() {
                let mut b = [0u8; 1024];
                let _ = c.read(&mut b);
                let _ = write!(
                    c,
                    "HTTP/1.1 {status}\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{{}}"
                );
            }
        });
        format!("http://{addr}")
    }

    #[test]
    fn only_a_clear_no_means_the_admin_token_expired() {
        assert!(http::admin_token_rejected(&serve("401 Unauthorized"), "t"));
        assert!(!http::admin_token_rejected(&serve("500 Oops"), "t"));
        assert!(!http::admin_token_rejected(&serve("200 OK"), "t"));
        assert!(!http::admin_token_rejected("http://127.0.0.1:1", "t"));
    }
}
