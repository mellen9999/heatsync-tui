//! heatsync tui — live multichat. `heatsync [channels…]` opens them
//! (no args: the saved tabs, none on a first run); `--mock` runs the offline synthetic feed; `log`,
//! `search`, `hot` are headless corpus subcommands.
//! keys: j/k and h/l (or arrows, tab/shift-tab) change channel, space pauses,
//! i composes, o joins, m manages, v walks the messages with a cursor, q quits;
//! `?` lists them all. chat follows live until a key scrolls it back.

/// the lines a tab keeps, as the desktop app keeps: a merged tab's twitch, kick and youtube catch-up after a
/// network drop fits whole (a 90s gap in a busy room is ~340 lines).
pub(crate) const SCROLLBACK: usize = 1000;
mod accounttabs;
mod acctset;
mod acctwrite;
mod adult;
mod alert;
mod anon;
mod app;
mod archive;
mod badgepics;
mod banreason;
mod card;
mod copyto;
mod statusrow;
mod subemotes;
#[cfg_attr(test, allow(dead_code))]
mod subemotes_live;
#[cfg_attr(test, allow(dead_code))]
mod subemotes_sets;
mod update;
mod usagestore;
mod usercmd;
mod userlog;
mod ytlive;
mod ytnamed;

#[cfg(test)]
mod attach_tests;
mod backends;
mod blocks;
#[cfg(test)]
mod boxanim_tests;
mod boxemoji;
#[cfg(all(test, target_os = "linux"))]
mod boxemoji_tests;
mod boxpics;
#[cfg(test)]
mod boxsource_tests;
#[cfg(test)]
mod boxstack_tests;
#[cfg(test)]
mod boxvi_tests;
mod chatlog;
#[cfg(test)]
mod chatparity_tests;
mod cheers;
#[cfg(test)]
mod chipclick_tests;
mod cli;
mod clock;
mod colour;
#[cfg(test)]
mod compactprefix_tests;
mod composer;
#[cfg(test)]
mod composer_tests;
mod conemoji;
mod config;
mod conglyph;
mod conpaint;
mod conpal;
mod convos;
mod crowd;
mod cursorbar;
mod depth;
#[cfg(test)]
mod desklook_tests;
mod devfollows;
mod devhistory;
mod devlists;
mod devlive;
mod devmod;
#[cfg(test)]
mod devmod_tests;
mod devsync;
mod devtools;
mod devwhispers;
mod dial;
mod drafts;
mod draw;
mod drawlog;
#[cfg(test)]
mod emojipic_tests;
mod emote;
mod emotelist;
mod emotemenu;
mod emotesync;
mod emotewarm;
mod eventhide;
#[cfg(all(test, target_os = "linux"))]
mod fbemoji_tests;
#[cfg(all(test, target_os = "linux"))]
mod fbvideo_tests;
mod feed;
mod feedact;
mod feedimport;
mod feedview;
mod fill;
#[cfg(test)]
mod filltests;
mod filters;
mod find;
#[cfg(test)]
mod firstmsg_tests;
#[cfg(test)]
mod firstseen_tests;
mod follow;
mod followevents;
mod followlog;
mod followtrace;
mod found;
mod gifpick;
mod grant;
mod groupdm;
mod heap;
mod held;
mod helpcmd;
mod hints;
mod histflags;
mod hsauth;
#[cfg(all(test, target_os = "linux"))]
mod hsmarkfb_tests;
#[cfg(test)]
mod hstag_tests;
mod http;
mod hyperlink;
mod imgcache;
mod inline;
#[cfg(test)]
mod inline_tests;
mod input;
mod intr;
mod inventory;
mod key;
mod keyhelp;
mod kick;
#[cfg(test)]
mod kick_cross_tests;
mod kickfollows;
mod kickroom;
mod lang;
#[cfg(test)]
mod latency_tests;
mod layout;
mod linkedlegs;
mod linkstyle;
mod listcode;
mod liststore;
mod listsync;
mod livecat;
mod livegif;
mod livelogin;
mod livepick;
mod liveswap;
mod livetabs;
#[cfg(test)]
mod loadtime_tests;
mod localfollow;
mod localhide;
mod localwatch;
mod lock;
mod logoutall;
#[cfg(test)]
mod marklogo_tests;
#[cfg(test)]
mod mentemotes_tests;
mod mentions;
mod mockart;
mod mockimg;
mod modcmd;
mod modtab;
mod modwatch;
mod mouse;
mod mutesync;
mod named;
mod net;
mod notes;
mod notices;
mod openchan;
mod openurl;
mod outbox;
mod ownact;
#[cfg(test)]
mod ownline_tests;
mod pager;
mod paintclock;
#[cfg(test)]
mod paintfilm_tests;
#[cfg(test)]
mod paintmotion_tests;
mod paintoff;
mod paintruns;
mod paints;
#[cfg(test)]
mod paintsurfaces_tests;
mod paintswatch;
mod palette;
mod panel;
mod people;
mod personal;
mod picbudget;
mod picker;
mod pin;
mod plate;
mod platlogin;
mod player;
mod plusmark;
#[cfg(test)]
mod postmarks_tests;
mod postticket;
mod prednet;
mod predrow;
#[cfg(test)]
mod predtests;
mod preview;
mod profiles;
mod quiet;
#[cfg(test)]
mod readme_claims;
#[cfg(test)]
mod reconnect_tests;
mod refresh;
mod registry;
mod replay;
mod rulecmd;
mod rulesacked;
mod rulesync;
mod runrow;
mod saver;
mod sched;
mod scroll;
mod searchkeys;
#[cfg(test)]
mod season_save_tests;
mod seasonask;
mod sendchips;
mod sendfan;
#[cfg(test)]
mod sendflash_tests;
mod sendmark;
#[cfg(test)]
mod sendmatrix_tests;
mod setact;
mod setlist;
mod settings;
mod sharedname;
#[cfg(test)]
mod sharedtests;
mod shelf;
mod show;
mod slots;
#[cfg(test)]
mod soak_tests;
mod social;
mod special;
mod still;
mod streamrow;
mod stv;
mod sublink;
mod summary;
mod suspend;
mod tablabel;
mod tablink;
mod tablist;
#[cfg(test)]
mod tabnames_tests;
mod tabonly;
#[cfg(test)]
mod tabtime_tests;
mod tabwarm;
#[cfg(test)]
mod tabwarm_tests;
mod tabwin;
mod tagact;
#[cfg(test)]
mod tagtests;
mod talk;
mod thread;
mod ticket;
mod ticketread;
mod titleemotes;
mod tmuxenv;
mod tokens;
mod tour;
mod trending;
mod twitch;
#[cfg(all(test, target_os = "linux"))]
mod underpx_tests;
mod union;
mod userheat;
mod wheel;
#[cfg(test)]
mod wheel_tests;
mod wire;
mod ytid;
mod zebra;

use std::io::Write as _;
use std::io::{self, IsTerminal};
use std::time::{Duration, Instant};

use app::{App, Feed, InputMode};
use config::TabPos;
use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use draw::{emote_mode, ui};
use emote::fb::FbEmotes;
use emote::render::EmoteStore;
use feed::{
    drain_emotes, drain_feed, drain_history, drain_hs, drain_pins, drain_twitch, spawn_emote_fetch,
    spawn_global_emotes, spawn_history, spawn_pin, tick_advance,
};
use heatsync_core::edit;
use heatsync_core::emote::EmoteSet;
use heatsync_core::i18n::{tr, trf};
use heatsync_core::room::RoomModes;
use heatsync_core::streamev::StreamEvents;
use heatsync_core::TabKind;
use heatsync_core::{mock, Channel, Platform};
use input::{drain_picker, handle_key, Flow};
use net::Sub;
use ratatui::Terminal;

/// `--color <when>` / `--color=<when>` comes off the arguments (it is not a channel) and decides the colour
/// for this run, over the setting and over `NO_COLOR`. a word that is none of the three ends the run.
fn take_color_flag(args: &mut Vec<String>) {
    let mut i = 0;
    while i < args.len() {
        let a = args[i].clone();
        let value = if a == "--color" {
            args.remove(i);
            if i < args.len() {
                Some(args.remove(i))
            } else {
                Some(String::new())
            }
        } else if let Some(v) = a.strip_prefix("--color=") {
            args.remove(i);
            Some(v.to_string())
        } else {
            i += 1;
            None
        };
        if let Some(v) = value {
            match colour::When::parse(&v) {
                Some(w) => colour::set_flag(w),
                None => {
                    eprintln!("{}", trf("color.bad", &[("value", &v)]));
                    std::process::exit(2);
                }
            }
        }
    }
}

fn main() -> io::Result<()> {
    // first, while this is still the only thread
    colour::read_env();
    heap::tame();
    // before any text is looked up: a login command prints under the name the program was run as
    heatsync_core::i18n::set_program(&std::env::args().next().unwrap_or_default());
    config::init_lang();
    intr::install();
    http::ring_default();
    update::sweep();
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    take_color_flag(&mut args);
    let first = args.first().map(String::as_str);
    let prints = [
        "log",
        "search",
        "hot",
        "top",
        "probe",
        "diag",
        "render-test",
        "status",
        "lang",
        "update",
        "--version",
        "-V",
        "--help",
        "-h",
        "help",
    ];
    if first.is_some_and(|a| prints.contains(&a)) {
        intr::quiet_pipe();
        intr::quiet_write_errors();
    }
    // `<command> --help` is the usage, never the command run with "--help" for its argument: `update --help`
    // went and looked for a new version (and would have replaced the program with it), `search --help`
    // searched the archive for the word
    if first.is_some_and(|a| prints.contains(&a) || matches!(a, "login" | "logout" | "import"))
        && args[1..].iter().any(|a| a == "-h" || a == "--help")
    {
        print!("{}", tr("input.main_usage"));
        return Ok(());
    }
    match first {
        Some("log") => return cli::log(&args[1..]),
        Some("search") => return cli::search(&args[1..]),
        Some("hot") => return cli::hot(&args[1..]),
        Some("top") => return cli::top(&args[1..]),
        Some("probe") => return cli::probe(&args[1..]),
        Some("diag") => return cli::diag(&args[1..]),
        Some("render-test") => return cli::render_test(&args[1..]),
        Some("status") => return cli::status(),
        Some("lang") => return lang::run(&args[1..]),
        // a channel can be called "emotes": only the two verbs are the command
        Some("emotes") if matches!(args.get(1).map(String::as_str), Some("export" | "import")) => {
            intr::quiet_pipe();
            intr::quiet_write_errors();
            return listcode::run(&args[1..]);
        }
        Some("update") => return update::run(),
        Some("login") => {
            let which = match platlogin::target(args.get(1).map(String::as_str)) {
                Ok(w) => w,
                Err(word) => {
                    eprintln!("{}", platlogin::what(&word));
                    std::process::exit(2);
                }
            };
            let words = args.iter().skip(2).map(String::as_str);
            // `mod` and `whispers` are old words for the same login, which asks for all of it
            if let Err(word) = platlogin::wants(which, words) {
                eprintln!("{}", platlogin::what(&word));
                std::process::exit(2);
            }
            intr::login_phase();
            // an interactive login drops you into the chat, same as plain `hs`
            let opened = match which {
                Some(p) => platlogin::login(p)?,
                None => cli::login()?,
            };
            intr::plain_phase();
            if !opened {
                return Ok(());
            }
            return chat(&[]);
        }
        // `import follows`: your twitch follows onto this machine's follow list, asked for in plain words first
        Some("import") => {
            if args.get(1).map(String::as_str) != Some("follows") {
                let word: String = args
                    .get(1)
                    .map_or("", String::as_str)
                    .chars()
                    .take(40)
                    .collect();
                eprintln!(
                    "{}",
                    heatsync_core::i18n::trf("follows.what", &[("word", &word)])
                );
                std::process::exit(2);
            }
            intr::login_phase();
            let done = devfollows::run();
            intr::plain_phase();
            return done;
        }
        Some("logout") => {
            return match platlogin::target(args.get(1).map(String::as_str)) {
                Ok(Some(p)) => platlogin::logout(p),
                Ok(None) => logoutall::run(),
                Err(word) => {
                    eprintln!("{}", platlogin::what(&word));
                    std::process::exit(2);
                }
            }
        }
        // The two flags every installed binary is asked first. Without them
        // `heatsync-tui --version` fell through to the TUI, tried to connect to
        // three channels, and then panicked out of ratatui because there was no
        // terminal — which is what a fresh `cargo install` looks like when you
        // check what you just installed.
        Some("--version") | Some("-V") => {
            // a person at a terminal sees `beta` after it, reversed; a pipe (the release check, a bug
            // report script) gets the bare line it always did
            // and the commit it was built from, when git was there to say
            let beta = if std::io::IsTerminal::is_terminal(&std::io::stdout()) {
                format!(
                    " \x1b[7m beta \x1b[0m {}",
                    option_env!("HS_BUILD_SHA").unwrap_or("")
                )
                .trim_end()
                .to_string()
            } else {
                String::new()
            };
            println!(
                "{} {}{beta}",
                env!("CARGO_PKG_NAME"),
                env!("CARGO_PKG_VERSION")
            );
            return Ok(());
        }
        Some("--licenses") => {
            notices::print();
            return Ok(());
        }
        Some("--help") | Some("-h") | Some("help") => {
            print!("{}", tr("input.main_usage"));
            return Ok(());
        }
        _ => {}
    }
    chat(&args)
}

/// the chat ui, for plain `hs` and for the end of an interactive `hs login`.
fn chat(args: &[String]) -> io::Result<()> {
    // in tmux, which terminal is attached is asked for as long as the app runs (tmuxenv): everything
    // that is the console's alone follows it
    tmuxenv::watch();
    // the last thing on every way out (an error included): the tmux pane gets its setting back once the
    // terminal is whole. declared first, so it is dropped last. safe to run twice.
    struct TmuxBack;
    impl Drop for TmuxBack {
        fn drop(&mut self) {
            emote::tmuxpass::restore();
        }
    }
    let _tmux_back = TmuxBack;
    // an option nobody defined is said and nothing opens: a typo (`--verison`) used to be dropped and the
    // saved rooms opened as if nothing was wrong. the two every program answers work beside a channel too
    if let Some(bad) = args.iter().find(|a| a.starts_with('-') && *a != "--mock") {
        match bad.as_str() {
            "-h" | "--help" => print!("{}", tr("input.main_usage")),
            "-V" | "--version" => {
                println!("{} {}", env!("CARGO_PKG_NAME"), env!("CARGO_PKG_VERSION"))
            }
            "--licenses" => notices::print(),
            _ => {
                // the line names the typo, the usage under it shows what there is to type instead
                eprintln!(
                    "{}\n\n{}",
                    trf("open.bad", &[("name", bad)]),
                    tr("input.main_usage")
                );
                std::process::exit(2);
            }
        }
        return Ok(());
    }
    // Starting the TUI needs a terminal. Say so plainly instead of panicking
    // out of ratatui's init with `Os { code: 6 }`, which is what a pipe, a cron
    // job or a CI step would otherwise get.
    // `TERM=dumb` (an editor's shell buffer, a build log) is a tty that cannot place a cursor: the chat
    // would arrive as a flood of escape codes, so it gets the same plain answer as a pipe
    let dumb = std::env::var("TERM").is_ok_and(|t| t == "dumb");
    if dumb || !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        eprintln!(
            "{}",
            trf("input.main_no_tty", &[("usage", tr("input.main_usage"))])
        );
        std::process::exit(1);
    }

    let mock_mode = args.iter().any(|a| a == "--mock");
    // `--mock scene` adds the test tabs (every kind of row the terminal draws) after the demo's
    let mock_scene = mock_mode && args.iter().any(|a| a == "scene");
    let chan_args: Vec<&String> = args.iter().filter(|a| !a.starts_with('-')).collect();
    // a name that can be no channel (a typo like `x_7!`, another site's address) is said and nothing
    // opens, before the screen is taken; the demo's own words (`scene`) are not channels
    if let Some(bad) = chan_args
        .iter()
        .find_map(|a| bad_part(a))
        .filter(|_| !mock_mode)
    {
        eprintln!("{}", trf("open.bad", &[("name", bad)]));
        std::process::exit(2);
    }
    let mut cfg = config::load();
    // the feed and mentions are tabs from the first run, as in the site's navbar and the desktop app; the demo keeps its own set
    if !mock_mode {
        cfg.seed_feed();
        cfg.seed_mentions();
        cfg.seed_whispers();
    }
    // the demo reads the saved settings above and then lives in a throwaway folder: nothing it does
    // (history, mutes, logins) can reach the real files
    let mock_dir = mock_mode.then(|| {
        let d = std::env::temp_dir().join(format!("hs-mock-{}", std::process::id()));
        config::pin_dir(d.clone());
        d
    });
    emote::switch::set_names(cfg.emotes_names);
    emote::switch::set_still(!cfg.animate_emotes);
    paintclock::set_off(!cfg.animate_paints);
    heatsync_core::block::load(cfg.blocks.clone());
    let mut app = if mock_mode {
        let (hs_tx, hs_rx) = std::sync::mpsc::channel::<hsauth::Note>();
        let (emote_tx, emote_rx) = std::sync::mpsc::channel();
        let (hist_tx, hist_rx) = std::sync::mpsc::channel();
        let (pick_tx, pick_rx) = std::sync::mpsc::channel();
        let mock_channels = {
            let mut c = mock::channels();
            if mock_scene {
                mock::showcase(&mut c);
                mock::scene(&mut c);
            }
            c
        };
        let mock_set = if mock_scene {
            mock::scene_emotes()
        } else {
            mock::emotes()
        };
        App {
            emotes: (0..mock_channels.len())
                .map(|_| EmoteSet::from_list(mock_set.clone()).into())
                .collect(),
            channels: mock_channels,
            globals: EmoteSet::new(),
            focus: 0,
            paused: false,
            yt_pace: Default::default(),
            feed: Feed::Mock(mock::Driver::new()),
            store: None,
            fb: None,
            mode: InputMode::Normal,
            input: String::new(),
            line: edit::Line::default(),
            drafts: Default::default(),
            status: None,
            said: Default::default(),
            out: None,
            twitch_tx: None,
            twitch_src: None,
            kick_src: None,
            twitch_notes: None,
            kick_tx: None,
            kick_notes: None,
            logins: None,
            hs: None,
            hs_tx,
            hs_notes: hs_rx,
            tab_pos: cfg.tab_pos,
            manage_cursor: 0,
            completion: None,
            tab_list: false,
            live_heat: false,
            chatlog: Default::default(),
            holiday_first: false,
            marks: Default::default(),
            collapse_timeouts: true,
            event_light: true,
            inline: Default::default(),
            stamp_seconds: false,
            share_emotes: true,
            confirm_ban: cfg.confirm_ban,
            show: crate::show::Show {
                pronouns: cfg.pronouns,
                seventv: cfg.seventv_paints,
                here: cfg.picker_here,
            },
            ban_reasons: cfg.ban_reasons.clone(),
            crowd: Default::default(),
            modwatch: Default::default(),
            locks: Default::default(),
            ban_ask: None,
            nuke_ask: None,
            pin_ask: None,
            note_typed: Default::default(),
            lock_ask: None,
            found: crate::found::Found::new(cfg.emote_search),
            emote_warm: crate::emotewarm::EmoteWarm::default(),
            picks: Default::default(),
            month: crate::clock::month_now,
            alerts: Default::default(),
            tab_pick: None,
            me: vec![mock::VIEWER.to_string()],
            me_twitch: Vec::new(),
            me_kick: Vec::new(),
            me_yt: Vec::new(),
            names_rx: std::sync::mpsc::channel().1,
            names_tx: std::sync::mpsc::channel().0,
            usage: Default::default(),
            inventory: Vec::new(),
            inv_account: Vec::new(),
            device: Default::default(),
            suggest_mine: true,
            inv_rx: std::sync::mpsc::channel().1,
            inv_tx: std::sync::mpsc::channel().0,
            inv_due: std::time::Instant::now(),
            inv_busy: false,
            usage_tx: std::sync::mpsc::channel().0,
            stamps: cfg.timestamps,
            twelve: cfg.twelve,
            big_lines: cfg.big_lines,
            badges: {
                let mut b = badgepics::BadgePics::new(cfg.badge_pics);
                b.extra.set_flair(cfg.sub_flair);
                b.extra.set_third(cfg.third_party_badges);
                b
            },
            zebra: cfg.zebra,
            tab_counter: Default::default(),
            colon_order: cfg.colon_order,
            emoji_small: cfg.emoji_small,
            filters: Default::default(),
            people: Default::default(),
            notes: Default::default(),
            usercmds: Default::default(),
            rules: Default::default(),
            sync: mutesync::pipe(),
            personal: personal::Hub::new(cfg.personal_emotes),
            tickets: Default::default(),
            title_sets: Default::default(),
            livepicks: Default::default(),
            livegifs: Default::default(),
            fev: Default::default(),
            emote_tx,
            emote_rx,
            hist_tx,
            hist_rx,
            picker: None,
            emote_list: emotelist::State::new(),
            shelf: shelf::State::default(),
            emote_menu: None,
            panel: Default::default(),
            refresh: refresh::State::new(),
            pick_cache: picker::Cache(None),
            streams: StreamEvents::new(),
            joins: Default::default(),
            events: Default::default(),
            seen: Default::default(),
            rooms: RoomModes::new(),
            pick_tx,
            pick_rx,
            pick_inflight: false,
            paints: paints::Paints::new(),
            heat: userheat::UserHeat::new(),
            hidden_paints: Default::default(),
            acct_paints: Default::default(),
            previews: preview::Previews::new(false),
            pin_tx: std::sync::mpsc::channel().0,
            pin_rx: std::sync::mpsc::channel().1,
            linked: Default::default(),
            preds: prednet::Preds::seeded(mock::predictions(clock::now_secs() as i64)),
            live_tabs: livetabs::LiveTabs::seeded(&mock::live()),
            open_tx: std::sync::mpsc::channel().0,
            open_rx: std::sync::mpsc::channel().1,
            update: Default::default(),
            cursor: 0,
            count: 0,
            range: None,
            reply: None,
            view_h: std::cell::Cell::new(0),
            chat_body: Default::default(),
            hits: Default::default(),
            hints: false,
            mouse: false,
            mouse_pref: cfg.mouse,
            page_fit: Default::default(),
            settings: Default::default(),
            tour: Default::default(),
            search: Default::default(),
            thread: None,
            card: None,
            archive: None,
            special: special::State::new(false, false),
            vods: Default::default(),
            solo: None,
            unlinked: Default::default(),
        }
    } else {
        let feed_open = cfg.special.contains(&TabKind::Feed);
        build_live(
            &chan_args,
            cfg.tab_pos,
            cfg.timestamps,
            cfg.big_lines,
            cfg.personal_emotes,
            cfg.channels.clone(),
            feed_open,
        )
    };
    // virtual tabs pin left of whatever the channel args / config opened.
    wire::from_config(
        &mut app,
        &cfg,
        if mock_scene {
            heatsync_core::people::People::parse(&mock::people_text())
        } else if mock_mode {
            Default::default()
        } else {
            people::load()
        },
    );
    if !mock_mode {
        app.notes = notes::load();
        app.usercmds = usercmd::load();
        // a fresh install is walked through the keys once (`/tour` brings it back)
        tour::first_run(&mut app);
    }
    if mock_scene {
        filters::refilter(&mut app);
    }
    // the demo opens its own tabs and no others: a saved config must not add a feed or a log to it
    if !mock_mode {
        // the feed tab opens on follows, which reads this machine's list: load it first
        app.special.local_follows = localfollow::load();
        app.special.local_watch = localwatch::load();
        app.special.local_tags = devlists::load_tags();
        app.special.local_saved = devlists::load_saved();
        special::restore(&mut app, &cfg.special);
    } else if mock_scene {
        modtab::seed_mock(&mut app);
    }
    if !mock_mode {
        app.special.post_tickets = postticket::load();
        app.special.local_hidden = localhide::load();
        blocks::pull(&app);
        mutesync::pull(&app);
        devsync::away(&app);
        named::peek(&app);
        localfollow::merge(&app);
        devlists::merge(&app);
        // your emotes kept on this machine are yours at once, signed in or not; a signed-in start asks once
        // whether to bring them into the account
        liststore::rebuild(&mut app);
        if let Some(note) = app.device.note.take() {
            app.status = Some(note);
        }
        listsync::start(&app);
        eventhide::merge(&app);
        config::empty_old_history();
        app.line.set_history(config::load_history());
        app.update = update::Note::start(cfg.update_check);
    }

    // the demo draws pictures where the terminal can (its own synthetic ones, see `mockimg`)
    if mock_mode {
        app.store = EmoteStore::new();
        if app.store.is_none() {
            let (cols, rows) = crossterm::terminal::size().unwrap_or((80, 24));
            app.fb = FbEmotes::open(cols, rows);
        }
    }
    // must probe the terminal for graphics BEFORE raw mode / alt screen.
    let had_fb = app.fb.is_some();
    // a kill from here on only asks the loop to end, so the terminal is always given back: set
    // before the screen is taken, or a signal in between leaves the shell raw and on the alt screen.
    intr::tui_phase();
    // init() for raw mode, the alternate screen and the panic hook; the terminal
    // itself runs on the held backend (see held.rs).
    drop(ratatui::init());
    intr::tui_panic_hook();
    alert::enable_focus();
    // the linux console gets heatsync's own sixteen colours, and gives them back on every way out (the
    // panic hook, a signal and a suspend have theirs; this guard is the normal return)
    let palette = conpal::start();
    let _palette = conpal::guard();
    // tmux that will not pass focus on makes the away bell, title flash and notifications do nothing:
    // said once, with the line that fixes it (the answer is the one asked when the app started)
    if app.status.is_none() {
        let wants_away =
            app.alerts.bell == alert::Bell::Away || app.alerts.title || app.alerts.notify;
        let hint = tmuxenv::started()
            .and_then(|f| f.hint(wants_away, app.alerts.notify, app.store.is_some()));
        app.status = hint.map(|k| heatsync_core::i18n::tr(k).to_string());
    }
    // the picture in the input bar sits above it where tmux will not pass pictures on: said once
    if app.status.is_none()
        && app
            .store
            .as_ref()
            .is_some_and(emote::render::EmoteStore::wants_passthrough)
    {
        app.status = Some(heatsync_core::i18n::tr("tmux.pass_hint").to_string());
    }
    // tmux holds the console's colours back: said once, with the line that lets them out
    if app.status.is_none() && palette == conpal::Start::Blocked {
        app.status = Some(heatsync_core::i18n::tr("tmux.palette_hint").to_string());
    }
    let term = mouse::term_name();
    app.mouse = mouse::wanted(app.mouse_pref, &term, app.fb.is_some());
    let hyperlinks = hyperlink::available(&term, app.fb.is_some());
    if app.mouse {
        let _ = io::Write::write_all(&mut io::stdout(), mouse::ON.as_bytes());
        let _ = io::Write::flush(&mut io::stdout());
    }
    cursorbar::on();
    // mlterm leaves the cursor one row under a picture unless told not to, which scrolls the screen for a
    // picture on the last row: told once here, given back in `restore_terminal` (exit, suspend, panic)
    emote::lastrow::want(
        app.store
            .as_ref()
            .is_some_and(emote::render::EmoteStore::wants_8452),
    );
    emote::lastrow::on();
    emote::decode::install_hook();
    let sync_gate = sched::SyncGate::default();
    let mut terminal = match Terminal::new(held::HeldBackend::new(sync_gate.out(io::stdout()))) {
        Ok(t) => t,
        Err(e) => {
            alert::restore_terminal();
            let _ = ratatui::try_restore();
            intr::plain_phase();
            return Err(e);
        }
    };
    let res = run(&mut terminal, app, &sync_gate, hyperlinks);
    alert::restore_terminal();
    let _ = ratatui::try_restore();
    intr::plain_phase();
    // the settings and history still on their way to the disk (the screen never waits for them)
    saver::flush();
    if let Some(n) = config::take_note() {
        // never `eprintln!`: with the terminal gone stderr fails, and a panic here is an abort
        let _ = io::Write::write_fmt(&mut io::stderr(), format_args!("{n}\n"));
    }
    if let Some(d) = mock_dir {
        let _ = std::fs::remove_dir_all(d);
    }
    if had_fb || backends::fb_opened_late() {
        // the bare console has no alternate screen to pop back to, so the dead
        // TUI text AND our framebuffer emote pixels would linger behind the
        // shell prompt. a real clear repaints every cell (wiping both).
        use std::io::Write;
        print!("\x1b[2J\x1b[H");
        let _ = io::stdout().flush();
    }
    // the guard above asks tmux last: the terminal is whole again before tmux is asked anything
    res
}

/// parse channel args (`name`, `twitch:name`, `kick:name`, `yt:id`, and
/// `a+kick:a+yt:x` merged tabs), fetch emote sets, and start the live feed.
/// prints a one-line loading note before raw mode.
fn build_live(
    chan_args: &[&String],
    tab_pos: TabPos,
    stamps: bool,
    big_lines: bool,
    personal: bool,
    saved: Vec<Vec<Sub>>,
    feed_open: bool,
) -> App {
    // precedence: explicit CLI args → persisted tabs → empty (a clean "press o to
    // join" state; no hardcoded demo channels). first run starts blank; whatever
    // you open persists, so the next launch restores it.
    let tabs: Vec<Vec<Sub>> = if !chan_args.is_empty() {
        chan_args.iter().map(|a| parse_tab(a)).collect()
    } else {
        saved
    };
    let tabs: Vec<Vec<Sub>> = tabs.into_iter().filter(|t| !t.is_empty()).collect();

    eprintln!("{}", tr("input.main_connecting"));
    // pick the emote tier now, while we're still a normal terminal:
    //   1. a graphics-capable emulator (sixel/kitty) → EmoteStore
    //   2. else a bare Linux console with /dev/fb0 → framebuffer tier
    //   3. else text-only
    let store = EmoteStore::new();
    let fb = if store.is_none() {
        let (cols, rows) = crossterm::terminal::size().unwrap_or((80, 24));
        FbEmotes::open(cols, rows)
    } else {
        None
    };
    let tier = match (&store, &fb) {
        (Some(s), _) => s.tier_label(),
        (None, Some(_)) => tr("input.main_tier_fb"),
        _ => tr("input.main_tier_text"),
    };
    eprintln!("{}", trf("input.main_emotes_tier", &[("tier", tier)]));
    if store.is_none() && fb.is_none() {
        eprintln!("  {}", tr("input.main_emote_hint"));
    }
    // channels open immediately with empty emote sets; each set is fetched on a
    // background thread and merged in via emote_rx once it lands (no UI stall).
    let (emote_tx, emote_rx) = std::sync::mpsc::channel();
    let (hist_tx, hist_rx) = std::sync::mpsc::channel();
    let (pin_tx, pin_rx) = std::sync::mpsc::channel();
    let (open_tx, open_rx) = std::sync::mpsc::channel();
    let mut channels = Vec::new();
    let mut emotes = Vec::new();
    for tab in &tabs {
        let (platform, name) = &tab[0];
        let mut ch = Channel::new(name, *platform, SCROLLBACK);
        ch.extra = tab[1..].to_vec();
        channels.push(ch);
        emotes.push(EmoteSet::new().into());
        for (p, n) in tab {
            // youtube has no emote api and no pins: those would be dead calls
            if *p != Platform::Youtube {
                spawn_emote_fetch(&emote_tx, *p, n.clone());
                spawn_pin(&pin_tx, *p, n.clone());
            }
            if feed::has_history(*p, n) {
                spawn_history(&hist_tx, *p, n.clone());
            }
        }
    }

    // the heatsync login signs the socket in (whispers, dms, mention hits ride
    // it); HEATSYNC_TOKEN, when set, wins.
    // looked at first: a login made while the rest starts is still seen
    let logins = livelogin::watch();
    let hs = hsauth::load_client();
    let env_token = std::env::var("HEATSYNC_TOKEN")
        .ok()
        .filter(|t| !t.is_empty());
    let ws_cli = env_token.is_none() && hs.as_ref().and_then(|c| c.socket_token()).is_some();
    let web_token = env_token.is_some();
    let token = env_token.or_else(|| hs.as_ref().and_then(|c| c.socket_token()));
    let subs: Vec<Sub> = tabs.into_iter().flatten().collect();
    let (rx, out) = net::spawn(subs, token, feed_open);
    // direct-to-platform sending if the user supplied their own platform tokens.
    let auth = config::load_auth();
    let me: Vec<String> = auth.twitch_user.iter().cloned().collect();
    let me_twitch = me.clone();
    // a login made with `login twitch|kick` carries its renewal; each sender says what went wrong on its own channel
    let (twitch_note_tx, twitch_notes) = std::sync::mpsc::channel();
    let (kick_note_tx, kick_notes) = std::sync::mpsc::channel();
    let twitch_src = grant::twitch_of(&auth);
    let twitch_login = twitch_src.clone();
    let mod_twitch = twitch_src.clone();
    let twitch_tx = twitch_src.map(|src| {
        src.speak_to(twitch_note_tx.clone());
        grant::watch_twitch(src.clone(), twitch_note_tx.clone());
        twitch::spawn(src, twitch_note_tx)
    });
    let kick_src = grant::kick_of(&auth);
    let mod_kick = kick_src.clone();
    // kick's own name, for a login made here: so your lines and the pings that name you read as yours
    let me_kick: Vec<String> = kick_src
        .iter()
        .map(|s| s.user())
        .filter(|u| !u.is_empty())
        .collect();
    let kick_tx = kick_src.map(|src| {
        src.speak_to(kick_note_tx.clone());
        kick::spawn(src, kick_note_tx)
    });
    let me: Vec<String> = me.into_iter().chain(me_kick.iter().cloned()).collect();
    let (twitch_notes, kick_notes) = (
        twitch_tx.is_some().then_some(twitch_notes),
        kick_tx.is_some().then_some(kick_notes),
    );
    spawn_global_emotes(&emote_tx);
    let (hs_tx, hs_rx) = std::sync::mpsc::channel::<hsauth::Note>();
    let (pick_tx, pick_rx) = std::sync::mpsc::channel();
    // my kick login isn't in the local auth — ask the heatsync login once, off-thread.
    let (names_tx, names_rx) = std::sync::mpsc::channel();
    let (inv_tx, inv_rx) = std::sync::mpsc::channel();
    if let Some(c) = hs.clone() {
        let tx = names_tx.clone();
        std::thread::spawn(move || {
            if let Ok(v) = c.me() {
                let _ = tx.send(hsauth::my_names(&v));
            }
        });
    }
    App {
        channels,
        emotes,
        globals: EmoteSet::new(),
        focus: 0,
        paused: false,
        yt_pace: Default::default(),
        feed: Feed::Live {
            rx,
            start: Instant::now(),
            connected: false,
        },
        store,
        fb,
        mode: InputMode::Normal,
        input: String::new(),
        line: edit::Line::default(),
        drafts: Default::default(),
        status: None,
        said: Default::default(),
        out: Some(out),
        twitch_tx,
        twitch_src: mod_twitch,
        kick_src: mod_kick,
        twitch_notes,
        kick_tx,
        kick_notes,
        hs,
        logins,
        hs_tx,
        hs_notes: hs_rx,
        tab_pos,
        manage_cursor: 0,
        completion: None,
        tab_list: false,
        live_heat: false,
        chatlog: Default::default(),
        holiday_first: false,
        marks: Default::default(),
        collapse_timeouts: true,
        event_light: true,
        inline: Default::default(),
        stamp_seconds: false,
        share_emotes: true,
        confirm_ban: true,
        show: Default::default(),
        ban_reasons: Vec::new(),
        crowd: Default::default(),
        modwatch: Default::default(),
        locks: Default::default(),
        ban_ask: None,
        nuke_ask: None,
        pin_ask: None,
        note_typed: Default::default(),
        lock_ask: None,
        found: crate::found::Found::new(true).with_twitch(twitch_login),
        emote_warm: crate::emotewarm::EmoteWarm::default(),
        picks: Default::default(),
        month: crate::clock::month_now,
        alerts: Default::default(),
        tab_pick: None,
        me,
        me_twitch,
        me_kick,
        me_yt: Vec::new(),
        names_rx,
        names_tx,
        usage: usagestore::load(),
        inventory: Vec::new(),
        inv_account: Vec::new(),
        device: liststore::Device::load(),
        suggest_mine: true,
        inv_rx,
        inv_tx,
        inv_due: std::time::Instant::now(),
        inv_busy: false,
        usage_tx: usagestore::spawn_writer(),
        stamps,
        twelve: false,
        big_lines,
        badges: badgepics::BadgePics::new(true),
        zebra: false,
        tab_counter: Default::default(),
        colon_order: Default::default(),
        emoji_small: false,
        filters: Default::default(),
        people: Default::default(),
        notes: Default::default(),
        usercmds: Default::default(),
        rules: Default::default(),
        sync: mutesync::pipe(),
        personal: personal::Hub::new(personal),
        tickets: Default::default(),
        title_sets: Default::default(),
        livepicks: Default::default(),
        livegifs: Default::default(),
        fev: Default::default(),
        emote_tx,
        emote_rx,
        hist_tx,
        hist_rx,
        picker: None,
        emote_list: emotelist::State::new(),
        shelf: shelf::State::load(),
        emote_menu: None,
        panel: Default::default(),
        refresh: refresh::State::new(),
        pick_cache: picker::Cache(None),
        streams: StreamEvents::new(),
        joins: Default::default(),
        events: Default::default(),
        seen: Default::default(),
        rooms: RoomModes::new(),
        pick_tx,
        pick_rx,
        pick_inflight: false,
        paints: paints::Paints::new(),
        heat: userheat::UserHeat::new(),
        hidden_paints: Default::default(),
        acct_paints: Default::default(),
        previews: preview::Previews::new(false),
        pin_tx,
        pin_rx,
        linked: linkedlegs::Linked::live(),
        preds: Default::default(),
        live_tabs: Default::default(),
        open_tx,
        open_rx,
        update: Default::default(),
        cursor: 0,
        count: 0,
        range: None,
        reply: None,
        view_h: std::cell::Cell::new(0),
        chat_body: Default::default(),
        hits: Default::default(),
        hints: false,
        mouse: false,
        mouse_pref: false,
        page_fit: Default::default(),
        settings: Default::default(),
        tour: Default::default(),
        search: Default::default(),
        thread: None,
        card: None,
        archive: None,
        special: special::State::new(ws_cli, web_token),
        vods: Default::default(),
        solo: None,
        unlinked: Default::default(),
    }
}

/// persist the current tab set + bar position (live mode only — mock is ephemeral).
pub(crate) fn save_state(app: &App) {
    if !matches!(app.feed, Feed::Live { .. }) {
        return;
    }
    config::save_later(&persisted(app));
}

/// what goes to disk: every real tab, and which virtual tabs are open (by kind, never their rows).
pub(crate) fn persisted(app: &App) -> config::Config {
    let channels = app
        .channels
        .iter()
        .filter(|c| !c.kind.is_special())
        .map(|c| c.subs().map(|(p, n)| (p, n.to_string())).collect())
        .collect();
    let special = app
        .channels
        .iter()
        .map(|c| c.kind)
        // a replay is a look at the past, not a tab to bring back
        .filter(|k| k.is_special() && *k != heatsync_core::TabKind::Replay)
        .collect();
    let mut cfg = config::Config {
        tab_pos: app.tab_pos,
        timestamps: app.stamps,
        twelve: app.twelve,
        stamp_seconds: app.stamp_seconds,
        big_lines: app.big_lines,
        badge_pics: app.badges.on(),
        emotes_names: emote::switch::names_only(),
        animate_emotes: !emote::switch::still(),
        animate_paints: !paintclock::off(),
        zebra: app.zebra,
        mouse: app.mouse_pref,
        update_check: app.update.on,
        share_emotes: app.share_emotes,
        emote_search: app.found.on,
        search_while_typing: app.found.typing,
        confirm_ban: app.confirm_ban,
        pronouns: app.show.pronouns,
        seventv_paints: app.show.seventv,
        sub_flair: app.badges.extra.flair_on(),
        third_party_badges: app.badges.extra.third_on(),
        picker_here: app.show.here,
        ban_reasons: app.ban_reasons.clone(),
        community_mutes: app.crowd.on,
        community_mute_threshold: app.crowd.threshold,
        live_heat: app.live_heat,
        chat_logs: app.chatlog.on(),
        tab_counter: app.tab_counter,
        colon_order: app.colon_order,
        emoji_small: app.emoji_small,
        readable: palette::readable(),
        console_palette: conpal::wanted(),
        color: colour::setting(),
        hide_bots: app.filters.bots,
        hide_anon_posts: app.filters.anon,
        hide_cmds: app.filters.cmds,
        hide_dupes: app.filters.dupes,
        tab_list: app.tab_list,
        holiday_first: app.holiday_first,
        case_insensitive_emotes: heatsync_core::emote::fold_on(),
        heatsync_emotes: heatsync_core::emote::inventory_on(),
        suggest_heatsync_emotes: app.suggest_mine,
        show_content: heatsync_core::cw::shown(),
        collapse_timeouts: app.collapse_timeouts,
        tab_event_light: app.event_light,
        inline: app.inline,
        dim_timeouts: app.marks.dim,
        first_glow: app.marks.first,
        platform_tags: app.marks.platform,
        heat_bars: app.marks.badge,
        link_previews: app.previews.on,
        hidden_paints: app.hidden_paints.iter().cloned().collect(),
        mention_bell: app.alerts.bell,
        mention_title: app.alerts.title,
        mention_notify: app.alerts.notify,
        live_alert: app.alerts.live,
        account_tabs: app.special.tabs.on,
        events: app.events,
        streamer: app.alerts.streamer,
        quiet_tabs: {
            let mut q: Vec<String> = app.alerts.quiet.iter().cloned().collect();
            q.sort();
            q
        },
        legs_off: linkedlegs::kept(app),
        personal_emotes: app.personal.on(),
        channels,
        special,
        // the feed was opened once for this install (config::seed_feed): an `x` on it stays closed
        feed_seeded: true,
        mentions_seeded: true,
        whispers_seeded: true,
        blocks: heatsync_core::block::list(),
        lang: config::lang_setting(),
        pinned: Vec::new(),
    };
    acctset::for_disk(&app.special.acct, &mut cfg);
    cfg
}

/// one tab spec: `+`-joined subs merge into a single interleaved tab
/// (`nl_demo1+kick:nl_demo1+yt:VIDEOID`). whitespace separates too — channel
/// names never contain spaces, so `a kick:a` typed in the join prompt means
/// the same merge.
pub(crate) fn parse_tab(tok: &str) -> Vec<Sub> {
    parse_tab_capped(tok).0
}

/// `parse_tab`, and the words for the first source left out for the cap a tab holds (`tablegs`: six
/// channels, two of them youtube). the first ones typed stay.
pub(crate) fn parse_tab_capped(tok: &str) -> (Vec<Sub>, Option<String>) {
    let mut subs: Vec<Sub> = Vec::new();
    for part in spec_parts(tok) {
        let s = parse_sub(part);
        if !s.1.is_empty()
            && !subs
                .iter()
                .any(|(p, n)| *p == s.0 && n.eq_ignore_ascii_case(&s.1))
        {
            subs.push(s);
        }
    }
    let mut held: Vec<Platform> = Vec::new();
    let mut refused = None;
    subs.retain(|(p, _)| {
        let fits = heatsync_core::tablegs::room_for(&held, *p);
        if fits {
            held.push(*p);
        } else if refused.is_none() {
            refused = Some(tab_full(&held, *p));
        }
        fits
    });
    (subs, refused)
}

/// the words for a source a full tab turned away: the tab holds six channels, two of them youtube.
pub(crate) fn tab_full(held: &[Platform], refused: Platform) -> String {
    use heatsync_core::tablegs::{MAX_LEGS, MAX_YOUTUBE_LEGS};
    if held.len() < MAX_LEGS && refused == Platform::Youtube {
        trf(
            "input.status_tab_yt_full",
            &[("n", &MAX_YOUTUBE_LEGS.to_string())],
        )
    } else {
        trf("input.status_tab_full", &[("n", &MAX_LEGS.to_string())])
    }
}

/// the first `+`-joined part of a tab spec that names no channel, as typed. `None` = every part does.
pub(crate) fn bad_part(tok: &str) -> Option<&str> {
    spec_parts(tok).find(|s| {
        let (p, n) = parse_sub(s);
        n.is_empty() || !heatsync_core::tablegs::value_ok(p, &n)
    })
}

/// the channels of a tab spec, split on `+` and spaces; a pasted address stays whole, so a `+` in
/// its query (`twitch.tv/x_7?x=a+b`) is no second channel.
fn spec_parts(tok: &str) -> impl Iterator<Item = &str> {
    tok.split_whitespace().flat_map(|w| {
        let whole = heatsync_core::chanurl::channel(w).is_some()
            || ((w.contains("youtube.com") || w.contains("youtu.be"))
                && heatsync_core::ytname::name(w).is_some());
        let parts: Vec<&str> = if whole {
            vec![w]
        } else {
            w.split('+').collect()
        };
        parts.into_iter().filter(|s| !s.is_empty())
    })
}

pub(crate) fn parse_sub(tok: &str) -> Sub {
    if let Some(rest) = tok.strip_prefix("kick:") {
        (Platform::Kick, rest.to_string())
    } else if let Some(rest) = tok
        .strip_prefix("yt:")
        .or_else(|| tok.strip_prefix("youtube:"))
    {
        (Platform::Youtube, yt_name(rest))
    } else if let Some(pasted) = heatsync_core::chanurl::channel(tok) {
        pasted
    } else if tok.contains("youtube.com") || tok.contains("youtu.be") {
        (Platform::Youtube, yt_name(tok))
    } else if let Some(rest) = tok.strip_prefix("twitch:") {
        (Platform::Twitch, irc_name(rest))
    } else {
        (Platform::Twitch, irc_name(tok))
    }
}

/// a twitch name as irc writes it, `#x_7`, is the channel `x_7`.
fn irc_name(tok: &str) -> String {
    tok.strip_prefix('#').unwrap_or(tok).to_string()
}

/// the youtube tab name for whatever was typed or pasted: a live video id, an `@handle`
/// (a handle url, or a bare handle, gets its `@`) or a `UC` channel id; empty = not one.
/// see `heatsync_core::ytname` for the rules.
pub(crate) fn yt_name(tok: &str) -> String {
    heatsync_core::ytname::name(tok).unwrap_or_default()
}

fn run(
    terminal: &mut Terminal<held::HeldBackend>,
    mut app: App,
    sync_gate: &sched::SyncGate,
    // the terminal writes the follow pages as links (hyperlink.rs)
    hyperlinks: bool,
) -> io::Result<()> {
    // the frame's writer: the first byte a frame writes opens its synchronized output (see sched.rs)
    let mut out = sync_gate.out(io::stdout());
    // data cadence: pull chat + decay heat every `tick`. draw cadence: while an
    // animated emote is on screen, wake at its next frame flip (`sched::wait_for`,
    // at most ~60fps) — ratatui diffs the buffer, so only the changed emote cells
    // cost anything. text-only / static views stay lazy (redraw only on the tick,
    // new chat or a keypress).
    let tick = Duration::from_millis(200);
    let mut sweep = feed::Sweep::default();
    let mut last = Instant::now();
    // see the frame loop below: synchronized output is a win everywhere EXCEPT
    // inside tmux with passthrough emotes, where it costs us every emote on screen.
    let tmux = std::env::var_os("TMUX").is_some();
    // the client that was last given pictures it needed (see backends.rs), and the client move last looked at
    let mut backends_tried: Option<u32> = None;
    let mut seen_move = tmuxenv::epoch();
    // smoothed cost of one draw. animations run at their authored rate, but never
    // faster than the terminal can actually paint — if a draw starts costing real
    // time (a slow pty, a screenful of sixels), the cadence stretches to match
    // instead of queueing writes the terminal renders as tearing. self-tuning, so
    // no protocol gets a hardcoded fps penalty.
    let mut draw_cost = Duration::ZERO;
    let mut scroller = scroll::Scroller::default();
    let mut dlog = drawlog::DrawLog::from_env();
    let mut gate = sched::ChatGate::default();
    let mut notch = wheel::Notch::default();
    // true when something visible may have changed since the last draw: a key,
    // the data tick, or a batch of chat. the 50ms look-for-chat wakes in between
    // draw nothing, so they cost no bytes on the wire.
    let mut woke = true;
    loop {
        // the way frames are closed follows the picture backend that draws for the client now (a client
        // can move between a terminal and the console while the app runs)
        let (console_tier, store_sync) = match emote_mode(&app) {
            layout::EmoteMode::Fb(_) => (true, None),
            layout::EmoteMode::Term(s) => (false, Some(s.sync_ok())),
            layout::EmoteMode::Text => (false, None),
        };
        let base_sync = sched::sync_wanted(tmux, store_sync, console_tier);
        drain_emotes(&mut app);
        drain_history(&mut app);
        drain_pins(&mut app);
        linkedlegs::drain(&mut app);
        input::drain_open_fails(&mut app);
        drain_twitch(&mut app);
        drain_hs(&mut app);
        liveswap::drain(&mut app);
        mutesync::drain(&mut app);
        drain_picker(&mut app);
        // a settings file left alone, or a save that failed: said, not swallowed
        if let Some(n) = config::take_note() {
            app.status = Some(n);
            woke = true;
        }
        if panel::drain(&mut app) {
            woke = true;
        }
        // the focused tab is on screen — whatever it holds is now seen.
        if let Some(ch) = app.channels.get_mut(app.focus) {
            ch.mark_seen();
        }
        // what that tells the account: a dm thread read here, a dm being typed
        woke |= devsync::tick(&mut app);
        // new chat lines and finished emote loads land on EVERY wake — at the
        // animation cadence that's within one frame of arrival, never parked
        // until the next data tick. the tick below keeps only the slow work
        // (heat decay, the mock driver, the focused-channel prefetch sweep).
        // throttled by the gate (see sched.rs): a burst is applied as one batch
        // per gap, wider while typing, so keys repaint only the input line.
        let now = Instant::now();
        let mut dirty = woke;
        let mut fed = false;
        if !app.paused && gate.due(now) && drain_feed(&mut app) {
            gate.mark(now);
            dirty = true;
            fed = true;
        }
        // a prediction row that is switched off is not asked for either
        let asking = app
            .channels
            .get(app.focus)
            .filter(|_| app.events.get(heatsync_core::events::Switch::Pred));
        dirty |= app.preds.tick(asking, now, clock::now_secs() as i64);
        dirty |= app.live_tabs.tick(&app.channels, now);
        dirty |= input::drop_stale_list(&mut app);
        dirty |= replay::pump(&mut app);
        // console tier: ask whether the console is showing us before anything is
        // drawn or painted. coming back (or a moved pane) starts from a clean screen.
        if let Some(fb) = &app.fb {
            let t = fb.tick();
            if t.clear {
                terminal.clear()?;
            }
            dirty |= t.redraw;
        }
        // a console video whose stream is over (or never opened) is gone: the rows are the chat's again
        if app.fb.as_ref().is_some_and(|fb| fb.video_ended()) {
            app.status = Some(tr("input.watch_failed").into());
            dirty = true;
        }
        // what the app said since the last wake goes into the tab on screen, not by the box
        dirty |= statusrow::settle(&mut app);
        let (loaded, changed) = tabwarm::wake(&mut app);
        dirty |= tabwarm::redraw(changed, loaded);
        // motion (an emote's flip, a name paint's step) waits while a key is being typed: a key's echo never
        // queues behind a frame of it
        paintclock::follow_tier(emote_mode(&app).keeps_pictures());
        let moving_ok = sched::moving_ok(gate.typing(Instant::now()));
        let emote_flip = if moving_ok {
            emote_mode(&app).next_flip_in()
        } else {
            None
        };
        let paint_due = moving_ok && paintclock::due();
        // a frame of motion alone, with a key, paste or click waiting: not drawn, the input is read first
        let motion = !dirty
            && (emote_flip.is_some() || paint_due)
            && sched::animation_frame(true, event::poll(Duration::ZERO)?);
        // an animation frame came due and nothing else changed: only the frames that advanced are
        // written (see EmoteStore::animate), no layout and no text. anything new draws in full
        // the emote standing in the bar goes around tmux, which repaints every row a synchronized frame wrote when
        // it ends: a frame that only echoes a key is not synchronized then, so the bar's row is written as cells
        // and the picture on it is left alone. a frame that redraws chat stays whole (no half frames)
        let echo_only = !fed && !loaded && !changed && !motion;
        let standing = matches!(emote_mode(&app), layout::EmoteMode::Term(s) if s.box_standing());
        let sync = base_sync && !(standing && echo_only);
        if let layout::EmoteMode::Term(s) = emote_mode(&app) {
            s.frame_synced(sync);
        }
        let alone = motion
            && !loaded
            && !paint_due
            && matches!(emote_mode(&app), layout::EmoteMode::Term(s)
                if s.animates_alone() && s.next_flip_in().is_some());
        if alone {
            if let Some(store) = &app.store {
                let drew_at = Instant::now();
                if sync {
                    sync_gate.open();
                }
                let back = terminal.backend().cursor_restore();
                store.hold_clock(false);
                sched::close_frame(sync_gate, &mut out, sync, tmux, |out| {
                    let drawn = store.animate(out);
                    out.write_all(&back)?;
                    drawn
                })?;
                // a slow pty stretches the cadence for these frames too (see the full draw below)
                draw_cost = (draw_cost * 3 + drew_at.elapsed()) / 4;
            }
        } else if dirty || motion {
            // snapshot the animation clock + reset the per-draw blit budget, so every
            // emote in this frame is sampled at the same instant.
            if let Some(store) = &app.store {
                store.hold_clock(!moving_ok);
                store.begin_frame();
            }
            let drew_at = Instant::now();
            // synchronized output (DECSET 2026): the terminal holds presentation
            // until the frame is complete, so a frame's blits land at once instead
            // of streaming in as visible tearing. foot/kitty/wezterm honour it.
            //
            // NOT inside tmux unless tmux draws the sixel itself. tmux implements
            // it, and its implementation repaints the WHOLE pane when the frame
            // ends. our emotes reach the terminal as passthrough, which tmux cannot
            // see, so that repaint paints tmux's own blank cells straight over
            // every image we just drew. wrapping frames in it inside tmux means no
            // emote ever survives the frame it was drawn in.
            if sync {
                sync_gate.open();
            }
            // every painted name in the frame is drawn at one instant (see paintclock.rs)
            paintclock::begin_frame(!dirty);
            let drew = terminal.draw(|f| {
                ui(f, &app);
                draw::settle_frame(f.buffer_mut(), emote_mode(&app));
                // console tier: keep the emotes whose cells survived the whole
                // frame and mark them, so the text below never writes over them.
                if let Some(fb) = &app.fb {
                    fb.seal(f.buffer_mut());
                }
            });
            paintclock::end_frame();
            // the diff is held, not yet written. chat that is just last frame's
            // chat moved up is scrolled for real, so the terminal moves its own
            // pixels and only the new rows are written (see scroll.rs).
            let (plan, area) = match &drew {
                Ok(done) => (
                    scroller.observe(done.buffer, scroll_body(&app, done.area)),
                    Some(done.area),
                ),
                Err(_) => (None, None),
            };
            // the follow pages on this frame, written as links where the terminal knows them
            let links = (hyperlinks && !zebra::console_now()).then(|| match &drew {
                Ok(done) => hyperlink::scan(done.buffer),
                Err(_) => Vec::new(),
            });
            let drew = drew.map(|_| ());
            if let Some(links) = links {
                terminal.backend_mut().set_links(links);
            }
            // images in the rows the scroll pushes out are overwritten first: a
            // terminal carries a sixel past the region's top, it does not drop it.
            let mut leaving = Vec::new();
            let plan = plan.filter(|(s, _)| {
                match app
                    .store
                    .as_ref()
                    .and_then(|st| st.shift_blits(s.top, s.h, s.k))
                {
                    Some(l) => {
                        leaving = l;
                        true
                    }
                    None => false,
                }
            });
            // console tier: pixels first, then the text — the text layer never
            // touches a cell an emote owns, so nothing blanks between the two.
            if let Some(fb) = &app.fb {
                fb.paint();
            }
            // kitty uploads go first: the cells that name a picture are about to arrive
            if let Some(store) = &app.store {
                for up in store.take_uploads() {
                    terminal.backend_mut().write_raw(up.as_bytes())?;
                }
            }
            let wrote = match plan {
                Some((s, cells)) => terminal
                    .backend_mut()
                    .scroll_then_paint(s, &cells, &leaving),
                None => {
                    if let Some(store) = &app.store {
                        store.cells_written(&terminal.backend().held_cells());
                    }
                    terminal.backend_mut().release()
                }
            };
            // sixels go out after the text: only the placements that changed (see
            // emote/blit.rs). inside the sync window, or just after it inside tmux.
            let back = terminal.backend().cursor_restore();
            let blit = sched::close_frame(sync_gate, &mut out, sync, tmux, |out| {
                let drawn = match (area, &app.store) {
                    (Some(area), Some(store)) => store.blit(area, out),
                    _ => Ok(()),
                };
                // the pictures leave the cursor where they ended: the box's bar goes back to its place
                out.write_all(&back)?;
                drawn
            });
            drew?;
            wrote?;
            blit?;
            dlog.draw();
            // exponential moving average — one slow frame shouldn't throttle us, a
            // sustained slow terminal should.
            draw_cost = (draw_cost * 3 + drew_at.elapsed()) / 4;
            // console tier: after a shown frame, watch the pixels closely for a
            // moment and repair any a late redraw took.
            if let Some(fb) = &app.fb {
                fb.finish();
            }
        }

        // sleep until whichever comes first: the data tick, or the exact instant
        // the soonest emote flips to its next frame. that's what makes animations
        // play at their authored fps instead of a fixed cadence — and it means a
        // text-only or all-static view never wakes up early at all.
        let tick_left = tick.saturating_sub(last.elapsed());
        // the soonest the emotes or the paints want a frame: a moving paint is asked for 8 times a second
        // while one is on screen, never otherwise
        let ok_now = sched::moving_ok(gate.typing(Instant::now()));
        let flip = [
            ok_now.then(|| emote_mode(&app).next_flip_in()).flatten(),
            paintclock::next_in(),
        ]
        .into_iter()
        .flatten()
        .min();
        let wait = sched::wait_for(flip, draw_cost, tick_left);
        // wake often enough to pick up chat, but only to look: no draw unless
        // something arrived (see `dirty`).
        woke = false;
        // what pings asked of the terminal (bell, title, notification), written between draws
        let alerts = app.alerts.take();
        if !alerts.is_empty() {
            terminal.backend_mut().write_raw(&alerts)?;
            alert::wrote(&alerts);
        }
        if intr::requested() {
            return Ok(());
        }
        // the console's colours after a resume, once the screen is back
        conpal::tick();
        // tmux attached again from another terminal: the colours go where the console is, and the next
        // pass (the redraw asked for) writes every cell and picture for the terminal that is there now
        conpal::follow();
        // the client moved: the pictures its screen needs are asked for at once, and the backend it needs is
        // built if the app started without it (started in foot, attached on a tty, or the other way round)
        let moved = tmuxenv::epoch();
        if moved != seen_move {
            seen_move = moved;
            sweep = feed::Sweep::default();
        }
        if backends::follow(&mut app, &mut backends_tried) {
            intr::ask_redraw();
        }
        // ctrl-z, or a stop sent from outside: the shell gets its terminal for as long as we are stopped
        let stopped = intr::stop_asked();
        if stopped {
            suspend::now(app.mouse);
        }
        // and ctrl-l: nothing on the screen is trusted, every cell and picture is written again
        if intr::redraw_asked() || stopped {
            terminal.clear()?;
            terminal.backend_mut().forget_cursor();
            if let Some(store) = &app.store {
                store.forget_shown();
            }
            scroller = scroll::Scroller::default();
            woke = true;
            continue;
        }
        if event::poll(wait.min(tabwarm::poll_wait(&app)))? {
            woke = true;
            match event::read()? {
                Event::Key(k) => {
                    paintclock::note_key();
                    let now = Instant::now();
                    gate.note_key(now);
                    dlog.key();
                    // a wheel notch comes as a burst of arrows: the tab keys take its first one only
                    let tabs = app.mode == InputMode::Normal && app.tab_pick.is_none();
                    let rest = notch.rest_of_burst(&k, tabs, now);
                    if !rest
                        && matches!(k.kind, KeyEventKind::Press | KeyEventKind::Repeat)
                        && handle_key(&mut app, k) == Flow::Quit
                    {
                        return Ok(());
                    }
                }
                Event::Paste(text) => {
                    paintclock::note_key();
                    gate.note_key(Instant::now());
                    input::paste(&mut app, &text);
                }
                Event::Mouse(m) => {
                    use crossterm::event::MouseEventKind as Kind;
                    // the wheel, with the mouse on: one tab a notch, as the arrows of a wheel do without it
                    if let (Kind::ScrollUp | Kind::ScrollDown, true) =
                        (m.kind, m.modifiers.is_empty())
                    {
                        let up = m.kind == Kind::ScrollUp;
                        let tabs = app.mode == InputMode::Normal && app.tab_pick.is_none();
                        if tabs && !notch.rest_of_wheel(up, true, Instant::now()) {
                            let code = if up { KeyCode::Up } else { KeyCode::Down };
                            handle_key(
                                &mut app,
                                crossterm::event::KeyEvent::new(code, KeyModifiers::NONE),
                            );
                        }
                    }
                    if let crossterm::event::MouseEventKind::Down(
                        crossterm::event::MouseButton::Left,
                    ) = m.kind
                    {
                        mouse::click_with(&mut app, m.column, m.row, m.modifiers);
                    }
                }
                Event::FocusGained => {
                    app.alerts.focus(true);
                    if let Some(store) = &app.store {
                        store.box_lost();
                    }
                    tmuxenv::nudge();
                    conpal::refresh();
                    if let Some(fb) = &app.fb {
                        fb.ask();
                    }
                }
                Event::FocusLost => {
                    app.alerts.focus(false);
                    if let Some(fb) = &app.fb {
                        fb.ask();
                    }
                }
                _ => {}
            }
        }

        if last.elapsed() >= tick {
            emotesync::pump(&mut app);
            personal::pump(&mut app);
            ticketread::pump(&mut app);
            titleemotes::pump(&mut app);
            seasonask::pump(&mut app);
            cheers::pump(&mut app);
            crowd::pump(&mut app);
            modwatch::pump(&mut app);
            subemotes::pump(&mut app);
            people::tick(&mut app);
            if !app.paused {
                tick_advance(&mut app, &mut sweep);
            }
            last = Instant::now();
            woke = true;
        }
    }
}

/// the chat body when it may be scrolled for real: sixel emotes that the
/// terminal (or tmux itself) keeps in its own grid, a chat spanning the full
/// width (a scroll region is whole rows, so side tab bars opt out).
fn scroll_body(app: &App, area: ratatui::layout::Rect) -> Option<ratatui::layout::Rect> {
    let body = app.chat_body.get();
    let ok = matches!(emote_mode(app), layout::EmoteMode::Term(s) if s.scroll_ok());
    (ok && body.width == area.width && body.height > 0).then_some(body)
}

#[cfg(test)]
mod spec_tests {
    use super::*;
    use heatsync_core::Platform;

    #[test]
    fn plus_and_whitespace_both_merge() {
        let want = vec![
            (Platform::Twitch, "nl_demo1".to_string()),
            (Platform::Kick, "nl_demo1".to_string()),
            (Platform::Youtube, "4tDC0sKhTnA".to_string()),
        ];
        assert_eq!(parse_tab("nl_demo1+kick:nl_demo1+yt:4tDC0sKhTnA"), want);
        assert_eq!(
            parse_tab("twitch:nl_demo1 kick:nl_demo1 yt:4tDC0sKhTnA"),
            want
        );
        assert_eq!(
            parse_tab("  nl_demo1  +  kick:nl_demo1 "),
            want[..2].to_vec()
        );
    }

    #[test]
    fn help_shows_the_one_tab_form_and_it_is_one_tab_of_two() {
        let help = heatsync_core::i18n::tr("input.main_usage");
        assert!(help.contains("a+kick:a"));
        assert_eq!(
            parse_tab("a+kick:a"),
            vec![
                (Platform::Twitch, "a".to_string()),
                (Platform::Kick, "a".to_string())
            ]
        );
    }

    #[test]
    fn a_tab_holds_six_channels_two_of_them_youtube_and_says_so() {
        let (subs, said) = parse_tab_capped("a+b+c+d+e+f");
        assert_eq!((subs.len(), said), (6, None));
        let (subs, said) = parse_tab_capped("a+b+c+d+e+f+g");
        assert_eq!(subs.len(), 6);
        assert!(said.is_some_and(|w| w.contains('6')), "the cap is named");
        let (subs, said) = parse_tab_capped("a+yt:@x+yt:@y+yt:@z+kick:k");
        let platforms: Vec<_> = subs.iter().map(|s| s.0).collect();
        assert_eq!(
            platforms,
            [
                Platform::Twitch,
                Platform::Youtube,
                Platform::Youtube,
                Platform::Kick
            ]
        );
        assert!(said.is_some_and(|w| w.contains('2')), "two youtube at most");
        // the same channel twice is one
        assert_eq!(parse_tab("a+A+a").len(), 1);
    }

    #[test]
    fn a_part_that_names_no_channel_is_found_and_an_irc_name_is_one() {
        assert_eq!(bad_part("x_7+kick:t_demo-room+yt:@p_7"), None);
        assert_eq!(bad_part("x_7+https://www.twitch.tv/f_one1"), None);
        assert_eq!(bad_part("#x_7"), None);
        assert_eq!(parse_sub("#x_7"), (Platform::Twitch, "x_7".to_string()));
        assert_eq!(bad_part("x_7+x_7!"), Some("x_7!"));
        // a `+` in an address's query is no second channel; between addresses it still joins them
        assert_eq!(
            parse_tab("https://www.twitch.tv/x_7?x=a+b"),
            vec![(Platform::Twitch, "x_7".to_string())]
        );
        assert_eq!(bad_part("https://www.twitch.tv/x_7?x=a+b!"), None);
        assert_eq!(
            parse_tab("https://twitch.tv/x_7+kick:x_7"),
            vec![
                (Platform::Twitch, "x_7".to_string()),
                (Platform::Kick, "x_7".to_string())
            ]
        );
        // a twitch address that only mentions youtube is the twitch channel
        assert_eq!(
            parse_sub("https://www.twitch.tv/x_7?ref=youtube.com"),
            (Platform::Twitch, "x_7".to_string())
        );
        assert_eq!(
            bad_part("https://example.com/x_7"),
            Some("https://example.com/x_7")
        );
        assert_eq!(bad_part("kick:"), Some("kick:"));
        assert_eq!(bad_part("x_7 yt:!!"), Some("yt:!!"));
    }

    #[test]
    fn a_pasted_twitch_or_kick_address_opens_its_channel_and_merges() {
        assert_eq!(
            parse_sub("https://www.twitch.tv/x_7"),
            (Platform::Twitch, "x_7".to_string())
        );
        assert_eq!(
            parse_tab("https://www.twitch.tv/x_7+https://kick.com/x_7"),
            vec![
                (Platform::Twitch, "x_7".to_string()),
                (Platform::Kick, "x_7".to_string())
            ]
        );
    }

    #[test]
    fn a_youtube_handle_is_a_tab_name_in_args_urls_and_merged_tabs() {
        let yt = |n: &str| (Platform::Youtube, n.to_string());
        assert_eq!(parse_sub("yt:@me_own"), yt("@me_own"));
        assert_eq!(parse_sub("yt:me_own"), yt("@me_own"));
        assert_eq!(parse_sub("youtube:@Me_own"), yt("@Me_own"));
        assert_eq!(
            parse_sub("https://www.youtube.com/@me_own/live"),
            yt("@me_own")
        );
        assert_eq!(
            parse_sub("yt:4tDC0sKhTnA"),
            yt("4tDC0sKhTnA"),
            "an 11-character word stays a video id"
        );
        assert_eq!(parse_sub("yt:@4tDC0sKhTnA"), yt("@4tDC0sKhTnA"));
        assert_eq!(
            parse_sub("yt:examplename"),
            yt("@examplename"),
            "a plain lowercase 11-character word is a handle"
        );
        assert_eq!(
            parse_tab("nl_demo1+yt:@nl_demo1"),
            vec![(Platform::Twitch, "nl_demo1".to_string()), yt("@nl_demo1")]
        );
    }
}
