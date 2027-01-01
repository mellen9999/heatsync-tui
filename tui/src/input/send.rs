//! sending a line: which platform leg, through which login, and what comes back.

use super::lists::open_emotes;
use super::modrun::{last_id_of, mod_room, run_mod};
use super::tabs::part_channel;
use super::Flow;
use crate::app::{App, Feed};
use crate::save_state;
use crate::{hsauth, modcmd, net, special, talk};
use crossterm::event::{KeyCode, KeyModifiers};
use heatsync_core::i18n::{tr, trf};
use heatsync_core::slash;
use heatsync_core::{Message, Platform};

/// enter in the composer. a leading `/` is a command — ours are handled here,
/// everything else (mod actions, /me) goes to the platform verbatim.
pub(crate) fn send_focused(app: &mut App) -> Flow {
    // one of your own commands becomes its words first; refused on the way, what you typed stays
    let typed = app.line.text();
    let made = match crate::usercmd::expand_line(app, &typed) {
        None => None,
        Some(Err(why)) => {
            app.status = Some(why);
            return Flow::Continue;
        }
        Some(Ok(text)) => {
            app.line.replace_range(0, typed.chars().count(), &text);
            Some(text)
        }
    };
    let flow = send_expanded(app);
    if let Some(text) = made.filter(|t| app.line.text() == *t) {
        let n = text.chars().count();
        app.line.replace_range(0, n, &typed);
    }
    flow
}

fn send_expanded(app: &mut App) -> Flow {
    let reply = app.reply.as_ref().map(|(id, _)| id.clone());
    // only a line that goes out as chat takes the reply target with it; a command that sends
    // nothing (`/help`, `/join`) leaves it where it was
    let chat = matches!(slash::parse(&app.line.text()), slash::Cmd::Send(_));
    let flow = send_line(app, reply);
    // the line went (the composer emptied) — the reply went with it.
    if chat && app.line.is_empty() {
        app.reply = None;
    }
    flow
}

fn send_line(app: &mut App, reply: Option<String>) -> Flow {
    // the season may have ended since the pick was made: the send reads the clock, not the last tick
    let live = app.season();
    app.picks.expire_seasons(live);
    let text = match slash::parse(&app.line.text()) {
        slash::Cmd::Join(ch) => {
            app.line.accept();
            crate::openchan::join(app, &ch);
            return Flow::Continue;
        }
        slash::Cmd::Open(ch) => {
            app.line.accept();
            crate::openchan::open(app, &ch);
            return Flow::Continue;
        }
        slash::Cmd::Part(which) => {
            app.line.accept();
            part_channel(app, which.as_deref());
            return Flow::Continue;
        }
        slash::Cmd::Tab(kind) => {
            app.line.accept();
            special::open(app, kind);
            return Flow::Continue;
        }
        slash::Cmd::Whisper(to, t) => {
            if talk::direct(app, false, &to, &t) {
                app.line.accept_private();
            }
            return Flow::Continue;
        }
        slash::Cmd::Reply(t) => {
            if talk::reply(app, &t) {
                app.line.accept_private();
            }
            return Flow::Continue;
        }
        slash::Cmd::User(who) => {
            app.line.accept();
            crate::card::open_named(app, &who);
            return Flow::Continue;
        }
        slash::Cmd::Dm(to, t) => {
            if talk::direct(app, true, &to, &t) {
                app.line.accept_private();
            }
            return Flow::Continue;
        }
        slash::Cmd::Follow(who) => {
            app.line.accept();
            crate::follow::by_name(app, &who, true);
            return Flow::Continue;
        }
        slash::Cmd::KickFollows(names) => {
            // the names stay out of the saved history
            app.line.accept_private();
            crate::kickfollows::run(app, names);
            return Flow::Continue;
        }
        slash::Cmd::Unfollow(who) => {
            app.line.accept();
            crate::follow::by_name(app, &who, false);
            return Flow::Continue;
        }
        slash::Cmd::Report {
            id,
            reason,
            details,
        } => {
            app.line.accept();
            crate::feedact::report(app, id, reason, details);
            return Flow::Continue;
        }
        slash::Cmd::Sets => {
            app.line.accept();
            crate::setact::open(app);
            return Flow::Continue;
        }
        slash::Cmd::SetSave(name) => {
            app.line.accept();
            crate::setact::save(app, name);
            return Flow::Continue;
        }
        slash::Cmd::Trail(t) => {
            app.line.accept();
            crate::devhistory::trail(app, t);
            return Flow::Continue;
        }
        slash::Cmd::Tags(c) => {
            app.line.accept();
            crate::tagact::command(app, c);
            return Flow::Continue;
        }
        slash::Cmd::Saved(more) => {
            app.line.accept();
            crate::feedact::saved(app, more);
            return Flow::Continue;
        }
        slash::Cmd::Quote(id, text) => {
            if talk::quote(app, &id, &text) {
                app.line.accept();
            }
            return Flow::Continue;
        }
        slash::Cmd::Group(to, text) => {
            if crate::groupdm::send(app, to, text) {
                app.line.accept_private();
            }
            return Flow::Continue;
        }
        slash::Cmd::Edit(id, text) => {
            if crate::ownact::edit(app, id, text) {
                app.line.accept();
            }
            return Flow::Continue;
        }
        slash::Cmd::React(id, emote) => {
            app.line.accept();
            crate::feedact::react(app, id, emote);
            return Flow::Continue;
        }
        slash::Cmd::Op(t) => {
            if talk::post(app, &t, None) {
                app.line.accept();
            }
            return Flow::Continue;
        }
        slash::Cmd::Re(t) => {
            if talk::re(app, &t) {
                app.line.accept();
            }
            return Flow::Continue;
        }
        slash::Cmd::BlockEmote(n) => {
            app.line.accept();
            crate::blocks::block_cmd(app, &n);
            return Flow::Continue;
        }
        slash::Cmd::UnblockEmote(n) => {
            app.line.accept();
            crate::blocks::unblock_cmd(app, &n);
            return Flow::Continue;
        }
        slash::Cmd::Holiday => {
            app.line.accept();
            app.holiday_first = !app.holiday_first;
            app.status = Some(
                tr(if app.holiday_first {
                    "input.status_holiday_on"
                } else {
                    "input.status_holiday_off"
                })
                .into(),
            );
            save_state(app);
            return Flow::Continue;
        }
        slash::Cmd::Quiet => {
            app.line.accept();
            crate::quiet::toggle_tab(app);
            return Flow::Continue;
        }
        slash::Cmd::Streamer => {
            app.line.accept();
            crate::quiet::toggle_streamer(app);
            return Flow::Continue;
        }
        slash::Cmd::Filter(sw) => {
            app.line.accept();
            crate::filters::toggle(app, sw);
            save_state(app);
            return Flow::Continue;
        }
        slash::Cmd::People(c) => {
            app.line.accept();
            crate::people::run(app, c);
            return Flow::Continue;
        }
        slash::Cmd::BlockedEmotes => {
            app.line.accept();
            crate::blocks::list_cmd(app);
            return Flow::Continue;
        }
        slash::Cmd::Emote(op) => {
            app.line.accept();
            crate::inventory::emote_cmd(app, op);
            return Flow::Continue;
        }
        slash::Cmd::Emotes => {
            app.line.accept();
            open_emotes(app);
            return Flow::Continue;
        }
        slash::Cmd::EmotesCode => {
            app.line.accept();
            crate::listcode::copy(app);
            return Flow::Continue;
        }
        slash::Cmd::EmotesLoad(code) => {
            app.line.accept();
            crate::listcode::load(app, &code);
            return Flow::Continue;
        }
        slash::Cmd::EmotesBring => {
            app.line.accept();
            crate::listsync::bring(app, None);
            return Flow::Continue;
        }
        slash::Cmd::EmotesRefresh => {
            app.line.accept();
            crate::emotesync::manual(app);
            return Flow::Continue;
        }
        slash::Cmd::Share => {
            app.line.accept();
            crate::tablink::share(app);
            return Flow::Continue;
        }
        slash::Cmd::Layout(l) => {
            app.line.accept();
            crate::tablink::open(app, &l);
            return Flow::Continue;
        }
        slash::Cmd::MyTabs => {
            app.line.accept();
            crate::accounttabs::pull(app);
            return Flow::Continue;
        }
        slash::Cmd::Help(word) => {
            if crate::helpcmd::run(app, word.as_deref()) {
                app.line.accept();
            }
            return Flow::Continue;
        }
        slash::Cmd::Unknown(word) => {
            // a `/word` that is no command would post as chat text: say so, keep the draft, send nothing
            app.status = Some(crate::helpcmd::unknown(&word));
            return Flow::Continue;
        }
        slash::Cmd::Quit => return Flow::Quit,
        slash::Cmd::Tour => {
            app.line.accept();
            crate::tour::open(app);
            return Flow::Continue;
        }
        slash::Cmd::Only(which) => {
            app.line.accept();
            crate::tabonly::run(app, which.as_deref());
            return Flow::Continue;
        }
        // the board takes reports and votes on the site: the terminal opens it (POST /api/feedback takes
        // only the site's and the extension's reports)
        slash::Cmd::Feedback => {
            app.line.accept();
            crate::input::open_link(app, "https://heatsync.org/feedback");
            return Flow::Continue;
        }
        // the account's three doors live on the site, signed in there: the terminal opens them
        slash::Cmd::Erase => {
            app.line.accept();
            crate::input::open_link(app, "https://heatsync.org/erase");
            return Flow::Continue;
        }
        slash::Cmd::Account => {
            app.line.accept();
            crate::input::open_link(app, "https://heatsync.org/settings");
            return Flow::Continue;
        }
        slash::Cmd::Summary => {
            app.line.accept();
            crate::summary::run(app);
            return Flow::Continue;
        }
        slash::Cmd::Registry(name) => {
            app.line.accept();
            crate::registry::run(app, name.as_deref());
            return Flow::Continue;
        }
        slash::Cmd::FindPeople(words) => {
            app.line.accept();
            crate::profiles::run(app, &words);
            return Flow::Continue;
        }
        slash::Cmd::FindGif(words) => {
            app.line.accept();
            crate::gifpick::run(app, &words);
            return Flow::Continue;
        }
        slash::Cmd::Category(name) => {
            app.line.accept();
            crate::livecat::run(app, name.as_deref());
            return Flow::Continue;
        }
        slash::Cmd::Subscribe(which) => {
            app.line.accept();
            crate::sublink::run(app, which.as_deref());
            return Flow::Continue;
        }
        slash::Cmd::FeedView(view) => {
            app.line.accept();
            crate::feedview::run(app, &view);
            return Flow::Continue;
        }
        slash::Cmd::Pinned => {
            app.line.accept();
            crate::feedact::pinned(app);
            return Flow::Continue;
        }
        slash::Cmd::Vod(arg) => {
            app.line.accept();
            crate::replay::command(app, &arg);
            return Flow::Continue;
        }
        slash::Cmd::Trending => {
            app.line.accept();
            crate::trending::run(app);
            return Flow::Continue;
        }
        slash::Cmd::Status => {
            app.line.accept();
            super::status::run(app);
            return Flow::Continue;
        }
        slash::Cmd::Watch => {
            app.line.accept();
            super::watch::run(app);
            return Flow::Continue;
        }
        slash::Cmd::Set(key, value) => {
            app.line.accept();
            crate::settings::set(app, &key, &value);
            return Flow::Continue;
        }
        slash::Cmd::ClearSent => {
            app.line.accept();
            app.line.clear_history();
            app.status = Some(tr("slash.clearsent_done").into());
            return Flow::Continue;
        }
        slash::Cmd::Lclear => {
            app.line.accept();
            let cleared = app
                .channels
                .get_mut(app.focus)
                .filter(|c| c.kind == heatsync_core::TabKind::Channel)
                .is_some_and(|c| c.clear_local());
            app.status = Some(
                tr(if cleared {
                    "slash.lclear_done"
                } else {
                    "slash.lclear_none"
                })
                .into(),
            );
            return Flow::Continue;
        }
        slash::Cmd::Usage(u) => {
            // keep the draft so the channel can just be appended
            app.status = Some(u.into());
            return Flow::Continue;
        }
        slash::Cmd::BanReason(c) => {
            app.line.accept();
            crate::banreason::run(app, c);
            return Flow::Continue;
        }
        slash::Cmd::Rule(c) => {
            app.line.accept();
            crate::rulecmd::run(app, c);
            return Flow::Continue;
        }
        slash::Cmd::Alert(op) => {
            app.line.accept();
            crate::talk::alerts(app, op);
            return Flow::Continue;
        }
        slash::Cmd::Backup(op) => {
            app.line.accept();
            crate::settings::backup(app, op);
            return Flow::Continue;
        }
        slash::Cmd::Pin(clear) => {
            // a virtual tab (mentions, feed, whispers, modlog) is no room: its name is a word, and a
            // pin acts on a room by name
            if app
                .channels
                .get(app.focus)
                .is_some_and(|c| c.kind.is_special())
            {
                app.status = Some(tr("pin.room_tab").into());
                return Flow::Continue;
            }
            app.line.accept();
            if clear {
                crate::pin::clear(app);
            } else {
                crate::pin::how(app);
            }
            return Flow::Continue;
        }
        slash::Cmd::Note(c) => {
            app.line.accept();
            crate::notes::run(app, c);
            return Flow::Continue;
        }
        slash::Cmd::UserCmd(op) => {
            app.line.accept();
            crate::usercmd::run(app, op);
            return Flow::Continue;
        }
        slash::Cmd::UsageFor(u) => {
            app.status = Some(u);
            return Flow::Continue;
        }
        slash::Cmd::Send(t) => t,
    };
    if text.is_empty() || app.channels.is_empty() {
        return Flow::Continue;
    }
    // a reply started on a feed post's row in this chat answers the post on the feed, not the room
    if let Some(id) = reply
        .clone()
        .filter(|id| crate::inline::is_post_row(app, id))
    {
        if talk::post(app, &text, Some(id)) {
            app.line.accept();
        }
        return Flow::Continue;
    }
    // a virtual tab has no channel to send to.
    let kind = app.channels[app.focus].kind;
    if kind.is_special() {
        if special::send(app, kind, &text, reply) {
            // the whispers tab takes plain words for the open conversation
            if kind == heatsync_core::TabKind::Whispers {
                app.line.accept_whisper();
            } else {
                app.line.accept();
            }
        }
        return Flow::Continue;
    }
    // /ban /unban /timeout /delete: twitch no longer runs these as chat text,
    // so they go through heatsync as real mod actions. /nuke counts and asks first.
    let room = mod_room(app, None).ok();
    match modcmd::parse(&text, |u| last_id_of(app, u, room.as_ref())) {
        Some(modcmd::Parsed::Nuke(term, secs)) => {
            super::nuke::run(app, &text, term, secs);
            return Flow::Continue;
        }
        Some(p) => {
            run_mod(app, p);
            return Flow::Continue;
        }
        None => {}
    }
    // the moderator panel: chat modes and the rest, through the account's mod routes
    if let Some(p) = heatsync_core::modpanel::parse(&text) {
        crate::panel::run(app, p);
        return Flow::Continue;
    }
    // offline feed: echo the line locally — the composer (completion, preview,
    // history) works end-to-end with no network and nothing leaves the machine.
    if matches!(app.feed, Feed::Mock(_)) {
        let ch = &mut app.channels[app.focus];
        let now = ch.last_ms;
        ch.record(
            Message {
                platform: ch.platform,
                user: heatsync_core::mock::VIEWER.into(),
                text,
                color: Some("#ff8700".into()),
                badges: Vec::new(),
                id: None,
                gone: None,
                reply_to: None,
                note: None,
                extra: Default::default(),
                emotes: None,
                tags: Vec::new(),
                heat: 0.0,
                uid: None,
            },
            now,
        );
        app.line.accept();
        return Flow::Continue;
    }
    // a reply goes to the channel of the line it answers (and, with one channel per platform, to the legs
    // chosen too): where that line came from picks the legs, and only that leg carries the reply
    let answered = reply
        .as_deref()
        .and_then(|id| answered_from(&app.channels[app.focus], id));
    let legs: Vec<(Platform, String)> = legs_here(
        app,
        &app.channels[app.focus],
        answered.as_ref().map(|(p, c)| (*p, c.as_str())),
    )
    .into_iter()
    .map(|(p, n)| (p, n.to_string()))
    .collect();
    let reply_on = answered;
    // timed out in every room it would go to: the box says so, the words stay, nothing is sent
    let typed = app.line.text();
    if crate::lock::refuse(app, &legs, &typed) {
        return Flow::Continue;
    }
    let used = used_keys(app, &text);
    let mut went = 0;
    // one send, one id and one second: every feed it goes to carries both. stamped per feed, a send
    // that crossed a second between two feeds drew two rows `fold` would not join
    let sid = crate::sendmark::mint();
    let at = crate::clock::now_secs();
    // the leg that threads the reply: the answered line's own channel (its platform when the line names no room)
    let threads = |i: usize, platform: Platform, name: &str| match &reply_on {
        Some((p, c)) => *p == platform && (c.is_empty() || c.eq_ignore_ascii_case(name)),
        None => i == 0,
    };
    // the answered leg could not be sent on and another carries the line: the reply cannot thread there
    // (its id belongs to its own platform), so the line says whom it answers instead
    let named = match (&reply, &reply_on) {
        (Some(_), Some(_)) if !legs.iter().enumerate().any(|(i, (p, n))| threads(i, *p, n)) => app
            .reply
            .as_ref()
            .map(|(_, user)| format!("@{} ", user.trim_start_matches('@'))),
        _ => None,
    };
    let text = match &named {
        Some(at) => format!("{at}{text}"),
        None => text,
    };
    let typed = text.clone();
    // a saved emote under a private alias of yours goes out as its picture's own name (law v9)
    let text = shipped(app, &typed).sent;
    let answered_name = app.reply.as_ref().map(|(_, user)| user.clone());
    // what the line answers, for the context line its row wears from the first frame: who, and what they said
    let context = app.reply.as_ref().map(|(id, user)| {
        let said = app
            .channels
            .get(app.focus)
            .and_then(|ch| {
                ch.messages
                    .iter()
                    .rev()
                    .find(|m| m.id.as_deref() == Some(id.as_str()))
            })
            .map(|m| m.text.clone())
            .unwrap_or_default();
        (user.clone(), said)
    });
    let mut solo_typed = typed.clone();
    for (i, (platform, name)) in legs.iter().enumerate() {
        let leg_reply = reply.clone().filter(|_| threads(i, *platform, name));
        // youtube cannot thread: its copy of an answer opens with the name it answers, and its stand-in row
        // says the same, so the echo that comes back finds it
        let (leg_text, leg_typed) = match (platform, &leg_reply, &answered_name) {
            (Platform::Youtube, Some(_), Some(who)) => (
                heatsync_core::sendto::yt_reply_text(&text, who),
                heatsync_core::sendto::yt_reply_text(&typed, who),
            ),
            _ => (text.clone(), typed.clone()),
        };
        solo_typed.clone_from(&leg_typed);
        // the pictures count once, however many feeds the line went to
        let used = if went == 0 { used.clone() } else { Vec::new() };
        // youtube cannot thread: its echo carries no context line, so its row wears none
        let threaded = leg_reply.is_some() && *platform != Platform::Youtube;
        if send_leg(
            app,
            *platform,
            name,
            &leg_text,
            leg_reply,
            (&leg_typed, &sid, at),
            used,
        ) {
            went += 1;
            // a leg that threads the answer shows what it answers, as its echo will
            if let (true, Some((who, said))) = (threaded, &context) {
                if let Some(m) = app
                    .channels
                    .get_mut(app.focus)
                    .and_then(|ch| ch.messages.back_mut())
                {
                    m.reply_to = Some(who.clone());
                    m.extra.reply_text.clone_from(said);
                }
            }
        }
    }
    if went > 1 {
        let me = app.me.clone();
        if let Some(ch) = app.channels.get_mut(app.focus) {
            crate::sendfan::fold(ch, went, &me);
        }
    }
    if went > 0 {
        // the line left with its picks: with a heatsync login the ones not yours yet join your emotes
        let picks = std::mem::take(&mut app.picks);
        let picked = crate::found::saves(app, &picks, &typed);
        crate::found::keep_picks(app, &picked);
        crate::found::end_walk(app);
        app.line.accept();
        // what a refusal hands back is the words as that one feed was sent them
        app.solo = (legs.len() == 1).then(|| (legs[0].0, legs[0].1.clone(), solo_typed));
    }
    Flow::Continue
}

/// alt-enter: send again, to the feeds that refused it, the newest line a feed turned down. a feed with no
/// linked account is not tried; the others of a merged send are never posted twice.
pub(super) fn resend_refused(app: &mut App) {
    let Some(ch) = app.channels.get_mut(app.focus) else {
        return;
    };
    let legs = crate::sendmark::redo(ch, &app.unlinked, crate::clock::now_secs());
    if legs.is_empty() {
        app.status = Some(tr("input.status_resend_none").into());
        return;
    }
    let words = legs[0].text.trim().to_string();
    // the refused words may have been handed back to the box: they are going out again, so the box lets go
    if app.line.text().trim() == words {
        let n = app.line.text().chars().count();
        app.line.replace_range(0, n, "");
        app.solo = None;
    }
    let focus = app.focus;
    for row in legs {
        // a leg that could not be handed over keeps its ✗ row, so the line is never silently lost
        let went = send_leg(
            app,
            row.platform,
            &row.extra.channel,
            &row.text,
            None,
            (
                &row.text,
                &crate::sendmark::mint(),
                crate::clock::now_secs(),
            ),
            Vec::new(),
        );
        let fan = !row.extra.send_legs.is_empty();
        if let Some(ch) = app.channels.get_mut(focus) {
            match (went, fan) {
                // the leg is still in its row: the stand-in this send added is not a second one
                (true, true) => crate::sendmark::absorb(ch, &row),
                (false, true) => crate::sendmark::restore(ch, &row),
                (false, false) => ch.system(row),
                (true, false) => {}
            }
        }
    }
}

/// where the line with message id `id` came from: its platform and room (empty when the line names none).
pub(crate) fn answered_from(ch: &heatsync_core::Channel, id: &str) -> Option<(Platform, String)> {
    ch.messages
        .iter()
        .rev()
        .find(|m| m.id.as_deref() == Some(id))
        .map(|m| (m.platform, m.extra.channel.clone()))
}

/// can a line to `p` leave this machine at all? the same ladder `send_leg` climbs: the heatsync login, then
/// the platform's own sign-in made here (twitch, kick), then the HEATSYNC_TOKEN relay (kick, youtube; twitch has
/// no relay path). youtube sends only through an account.
pub(crate) fn can_send(app: &App, p: Platform) -> bool {
    let relay = app.out.is_some() && app.special.web_token;
    app.hs.is_some()
        || match p {
            Platform::Twitch => app.twitch_tx.is_some(),
            Platform::Kick => app.kick_tx.is_some() || relay,
            Platform::Youtube => relay,
        }
}

/// the feeds a send sits out: the ones a send found unlinked, and (once something here can send at all) the
/// ones with no way to send, so an untouched tab's one default is a feed that can carry the line. a tab with a
/// kick sign-in only sends to kick, not to a twitch that has nothing behind it. none can send: nothing sits out
/// beyond what a send found, and the line goes to say how to log in.
pub(crate) fn sits_out(app: &App) -> Vec<Platform> {
    let all = [Platform::Twitch, Platform::Kick, Platform::Youtube];
    let mut skip: Vec<Platform> = app.unlinked.iter().copied().collect();
    if all.into_iter().any(|p| can_send(app, p)) {
        let none: Vec<Platform> = all
            .into_iter()
            .filter(|p| !can_send(app, *p) && !skip.contains(p))
            .collect();
        skip.extend(none);
    }
    skip
}

/// the sources a line typed in `ch` goes to (`heatsync_core::sendto`): the tab's choice or its one default
/// channel, a source with no way to send (or one a send found unlinked) sitting out while another carries the
/// line (none can: it still goes, and says the one log-in line). `reply` = where the line being answered came from.
pub(crate) fn legs_here<'a>(
    app: &App,
    ch: &'a heatsync_core::Channel,
    reply: Option<(Platform, &str)>,
) -> Vec<(Platform, &'a str)> {
    ch.send_legs(&sits_out(app), &|p, n| app.streams.is_live(p, n), reply)
}

/// the chip an alt+shift+digit names: 1..6 are the first six chips of a merged tab, as on the site and the
/// desktop app. a terminal reports the shifted digit as the symbol on a us layout (`!` is shift-1) and as the
/// digit itself when it speaks the kitty keyboard protocol, so both are read.
fn chip_at(c: char) -> Option<usize> {
    "!@#$%^".find(c).or_else(|| match c {
        '1'..='6' => Some(c as usize - '1' as usize),
        _ => None,
    })
}

/// ctrl-n steps a merged tab's send to the next source; alt+shift+1..6 flip that chip in or out of the
/// send, and alt-t / alt-k / alt-y the first source of that platform; never the last one out. true = the
/// key was ours (a tab with one source passes it on).
pub(super) fn send_to_key(app: &mut App, k: &crossterm::event::KeyEvent) -> bool {
    let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
    let alt = k.modifiers.contains(KeyModifiers::ALT);
    let skip = sits_out(app);
    let streams = &app.streams;
    let live = |p: Platform, n: &str| streams.is_live(p, n);
    let Some(ch) = app.channels.get_mut(app.focus).filter(|c| c.merged()) else {
        return false;
    };
    // the chip to flip: by its place (alt+shift+digit) or by its platform's first source (alt+t/k/y)
    let at = match k.code {
        KeyCode::Char('n') if ctrl => {
            ch.step_send(&skip, &live);
            return true;
        }
        KeyCode::Char(c) if alt && !ctrl && chip_at(c).is_some() => chip_at(c),
        KeyCode::Char(c @ ('t' | 'k' | 'y')) if alt && !ctrl => {
            let p = match c {
                't' => Platform::Twitch,
                'k' => Platform::Kick,
                _ => Platform::Youtube,
            };
            let Some(at) = ch.legs().iter().position(|l| l.platform == p) else {
                return false;
            };
            Some(at)
        }
        _ => return false,
    };
    let Some(at) = at else { return false };
    flip_at(app, at);
    true
}

/// why chip `at` of the focused merged tab is struck, in plain words (words that already exist): a youtube
/// channel off the air says so, a platform with no login says how to log in. None = the chip is plain.
fn struck_why(app: &App, at: usize) -> Option<&'static str> {
    let skip = sits_out(app);
    let live = |p: Platform, n: &str| app.streams.is_live(p, n);
    let ch = app.channels.get(app.focus).filter(|c| c.merged())?;
    let c = ch.send_chips(&skip, &live, None).into_iter().nth(at)?;
    if c.unlinked {
        return Some(match c.platform {
            Platform::Twitch => tr("input.status_no_login_twitch"),
            Platform::Kick => tr("input.status_no_login_kick"),
            Platform::Youtube => tr("input.talk_no_login"),
        });
    }
    (c.platform == Platform::Youtube && app.live_tabs.is_off_air(&c.name))
        .then(|| tr("proto.yt_not_live"))
}

/// flip chip `at` of the focused merged tab in or out of the send (never the last one out; a reply held to
/// the line it answers says so when the flip changes nothing there). no such chip: nothing moves.
fn flip_at(app: &mut App, at: usize) {
    let skip = sits_out(app);
    let streams = &app.streams;
    let live = |p: Platform, n: &str| streams.is_live(p, n);
    let reply = app
        .reply
        .as_ref()
        .and_then(|(id, _)| answered_from(app.channels.get(app.focus)?, id));
    let Some(ch) = app.channels.get_mut(app.focus).filter(|c| c.merged()) else {
        return;
    };
    let held = |ch: &heatsync_core::Channel,
                live: &dyn Fn(Platform, &str) -> bool|
     -> Vec<(Platform, String)> {
        ch.send_legs(&skip, live, reply.as_ref().map(|(p, c)| (*p, c.as_str())))
            .into_iter()
            .map(|(p, n)| (p, n.to_string()))
            .collect()
    };
    let before = held(ch, &live);
    let named = ch
        .send_chips(&skip, &live, None)
        .get(at)
        .map(|c| ch.leg_name(c.platform, &c.name));
    match ch.flip_chip(at, &skip, &live) {
        // no such chip on this tab: the key is spent, nothing moves
        None => {}
        Some(false) => {
            let name = named.unwrap_or_default();
            app.status = Some(trf("input.status_send_last", &[("platform", &name)]));
        }
        // a reply is held to the line it answers: a flip that changes nothing there says why
        Some(true) => {
            let after = app
                .channels
                .get(app.focus)
                .map(|ch| held(ch, &|p, n| app.streams.is_live(p, n)));
            if reply.is_some() && after.as_ref() == Some(&before) {
                app.status = Some(tr("input.status_send_reply").into());
            }
        }
    }
    // a struck chip still flips as it always did, and says why the line cannot go there
    if let Some(why) = struck_why(app, at) {
        app.status = Some(why.into());
    }
}

/// a mouse click on chip `at` of the focused merged tab. `add` (ctrl or shift held): that source in or out of
/// the send beside the rest, as alt+shift+1..6 do. plain: the line goes to that source alone. a struck chip
/// (no way to send on its platform, or a youtube channel not on air) is switched as it always was, held keys
/// or not.
pub(crate) fn press_chip(app: &mut App, at: usize, add: bool) {
    let skip = sits_out(app);
    let streams = &app.streams;
    let live = |p: Platform, n: &str| streams.is_live(p, n);
    let Some(ch) = app.channels.get_mut(app.focus).filter(|c| c.merged()) else {
        return;
    };
    let struck = ch.send_chips(&skip, &live, None).get(at).is_none_or(|c| {
        c.unlinked || (c.platform == Platform::Youtube && app.live_tabs.is_off_air(&c.name))
    });
    if add || struck {
        flip_at(app, at);
    } else {
        ch.only_chip(at, &skip, &live);
    }
}

/// the feed refused a line that never went out: when the words are the last solo send, the box is
/// empty and you are still on that tab, they come back. newer text, or another tab, is left alone.
pub(crate) fn give_back(app: &mut App, platform: Platform, chan: &str, words: &str) {
    let Some((p, c, typed)) = app.solo.take_if(|(p, c, t)| {
        *p == platform && c.eq_ignore_ascii_case(chan) && t.trim() == words.trim()
    }) else {
        return;
    };
    let here = app
        .channels
        .get(app.focus)
        .is_some_and(|ch| ch.matches(p, &c));
    if here && app.line.is_empty() {
        app.line.replace_range(0, 0, &typed);
    }
}

/// one feed's copy of a line goes out. true = it left (the box can clear); a missing login or a dead
/// sender keeps the words in the box and says so.
fn send_leg(
    app: &mut App,
    platform: Platform,
    name: &str,
    text: &str,
    reply: Option<String>,
    row: (&str, &str, u64),
    used: Vec<String>,
) -> bool {
    // the words as typed (the stand-in shows them), the send's id and the second it was sent
    let (typed, sid, at) = row;
    let name = name.to_string();
    // `/me words`: twitch's own IRC carries it as an action (the wire form twitch echoes back); every other
    // door (heatsync's twitch send, kick, youtube) has no action to carry, so the words go bare — never the
    // literal `/me` in the room
    let text = match heatsync_core::slash::me_body(text) {
        Some(body) if platform == Platform::Twitch && app.hs.is_none() => {
            format!("\u{1}ACTION {body}\u{1}")
        }
        Some(body) => body.to_string(),
        None => text.to_string(),
    };
    let text = text.as_str();
    // kick draws its emotes only from its own token format, on every send path
    let text = if platform == Platform::Kick {
        kick_text(app, &name, text)
    } else {
        text.to_string()
    };
    match platform {
        Platform::Twitch => {
            if let Some(client) = app.hs.clone() {
                let refs = ticket_tag(app, typed).map(|t| t.refs).unwrap_or_default();
                send_via_heatsync(
                    app,
                    client,
                    platform,
                    name.clone(),
                    text,
                    (reply, sid.to_string(), refs),
                    used,
                );
                stand_in(app, platform, &name, (typed, sid, at));
                true
            } else {
                match &app.twitch_tx {
                    Some(tx) => {
                        // a dead sender (auth failed for good) must not look like a send.
                        let tag = ticket_tag(app, typed);
                        if tx.send((name.clone(), text, reply, tag)).is_ok() {
                            stand_in(app, platform, &name, (typed, sid, at));
                            record_use(app, &used);
                            true
                        } else {
                            app.status = Some(tr("input.status_twitch_stopped").into());
                            false
                        }
                    }
                    None => {
                        app.status = Some(tr("input.status_no_login_twitch").into());
                        false
                    }
                }
            }
        }
        // heatsync login first; then a kick token the user supplied; then the ext relay.
        Platform::Kick => {
            if let Some(client) = app.hs.clone() {
                let refs = ticket_tag(app, typed).map(|t| t.refs).unwrap_or_default();
                send_via_heatsync(
                    app,
                    client,
                    platform,
                    name.clone(),
                    text,
                    (reply, sid.to_string(), refs),
                    used,
                );
                stand_in(app, platform, &name, (typed, sid, at));
                true
            } else if let Some(ktx) = &app.kick_tx {
                let tag = ticket_tag(app, typed);
                let _ = ktx.send((name.clone(), text, reply, tag));
                stand_in(app, platform, &name, (typed, sid, at));
                record_use(app, &used);
                true
            } else if let Some(out) = app.out.as_ref().filter(|_| app.special.web_token) {
                // the relay takes a kick line only on a socket signed in with HEATSYNC_TOKEN: any other
                // socket (the anonymous one, a terminal login's) drops it unseen, so it must not look sent
                if !relay_up(app) {
                    return refuse_offline(app);
                }
                let _ = out.send(net::Outbound::Chat {
                    platform: Platform::Kick,
                    channel: name.clone(),
                    text,
                    send_id: sid.into(),
                });
                stand_in(app, platform, &name, (typed, sid, at));
                record_use(app, &used);
                true
            } else {
                app.status = Some(tr("input.status_no_login_kick").into());
                false
            }
        }
        // heatsync login first (the account's own linked youtube channel); else the ext relay.
        Platform::Youtube => {
            if let Some(client) = app.hs.clone() {
                send_via_heatsync(
                    app,
                    client,
                    platform,
                    name.clone(),
                    text,
                    (reply, sid.to_string(), Default::default()),
                    used,
                );
                stand_in(app, platform, &name, (typed, sid, at));
                true
            } else if let Some(out) = app.out.as_ref().filter(|_| app.special.web_token) {
                if !relay_up(app) {
                    return refuse_offline(app);
                }
                let _ = out.send(net::Outbound::Chat {
                    platform: Platform::Youtube,
                    channel: name.clone(),
                    text,
                    send_id: sid.into(),
                });
                stand_in(app, platform, &name, (typed, sid, at));
                record_use(app, &used);
                true
            } else {
                // youtube sends ride a heatsync login or a token; the anonymous socket answers a send with a refusal nobody shows
                app.status = Some(tr("input.talk_no_login").into());
                false
            }
        }
    }
}

/// is the relay socket up? a line for the relay is written to its socket's queue and read only once a socket
/// is open, so one typed while it is down would sit there and go out whenever the line came back, long after
/// the person was told it did not arrive and typed it again.
fn relay_up(app: &App) -> bool {
    !matches!(
        app.feed,
        Feed::Live {
            connected: false,
            ..
        }
    )
}

/// a send the relay cannot take now: said plainly, nothing queued, the words stay in the box.
fn refuse_offline(app: &mut App) -> bool {
    app.status = Some(tr("hsauth.err_offline").into());
    false
}

/// a line just went out: put its stand-in row in the focused tab, marked pending.
/// what a line sent with a login made here files for its emote ticket: the picks it names (none = a hello).
/// `None` with `share_emotes=off`: the sender asks heatsync.org nothing and the line leaves exactly as typed.
fn ticket_tag(app: &App, typed: &str) -> Option<crate::ticket::Tag> {
    app.share_emotes.then(|| {
        crate::ticket::picks(
            app.set_here(),
            &app.picks.sent(typed),
            &app.inventory,
            typed,
        )
    })
}

/// what the line typed here ships, by the law: its text (a private alias is its picture's own name) and the
/// pictures its words are.
fn shipped(app: &App, typed: &str) -> heatsync_core::emote::Line {
    app.set_here()
        .ship(typed, &app.inventory, &app.picks.sent(typed))
}

/// the id a name on `platform` was heard with in any open tab (the tab on screen first): yours, for your own name.
/// none = no tab has heard you yet, and the row stays plain until its echo lands.
fn own_id(app: &App, platform: Platform, who: &str) -> Option<String> {
    let heard = |c: &heatsync_core::Channel| c.names.find(platform, who, false)?.uid.clone();
    app.channels
        .get(app.focus)
        .and_then(heard)
        .or_else(|| app.channels.iter().find_map(heard))
}

/// the row standing for a line just sent.
fn stand_in(app: &mut App, platform: Platform, name: &str, (typed, sid, at): (&str, &str, u64)) {
    let who = if platform == Platform::Kick {
        app.me_kick.first()
    } else {
        app.me.first()
    }
    .cloned()
    .unwrap_or_else(|| "you".into());
    // your own row shows what went out: the text the law shipped, and the pictures its words are
    let line = shipped(app, typed);
    let mut row = crate::sendmark::stand_in(platform, name, &who, &line.sent, at);
    // your id, from any tab that has heard you: the row wears your paint at once, not when its echo lands
    row.uid = own_id(app, platform, &who);
    if let Some(id) = row.uid.clone() {
        app.paints.want(&id);
    }
    // a `/me` line has no colon after the name, from the moment it is sent
    row.extra.action = heatsync_core::slash::me_body(typed).is_some();
    if let Some(sent) = row.extra.sent.as_mut() {
        sent.id = sid.into();
    }
    // the emotes picked in the line draw on it at once, and stay on the row when its echo lands
    let mut picked = app.picks.sent(typed);
    for (word, e) in &line.refs {
        if !picked.iter().any(|p| p.name == *word) {
            let mut e = e.clone();
            e.name = word.clone();
            picked.push(e);
        }
    }
    // and the sub emotes twitch lets you use there, which are sent as typed (twitch draws them) and so
    // are no pick: the room's public list does not hold them
    if platform == Platform::Twitch {
        if let Some(set) = app.emotes.get(app.focus) {
            for e in set.for_line(platform, name).native_refs(typed) {
                if !picked.iter().any(|p| p.name == e.name) {
                    picked.push(e);
                }
            }
        }
    }
    if !picked.is_empty() {
        row.emotes = Some(std::sync::Arc::new(
            heatsync_core::emote::EmoteSet::none().with_picks(&picked),
        ));
    }
    if let Some(ch) = app.channels.get_mut(app.focus) {
        ch.system(row);
    }
}

/// the emote pictures a line is about to send, each once however many times
/// the word is typed.
fn used_keys(app: &App, text: &str) -> Vec<String> {
    let mut keys: Vec<String> = Vec::new();
    // a word picked on purpose is that picture; any other word is what the tab's set says
    for e in text
        .split_whitespace()
        .filter_map(|w| app.picks.get(w).or_else(|| app.set_here().get(w)))
    {
        let k = heatsync_core::law::key_of(e);
        if !keys.contains(&k) {
            keys.push(k);
        }
    }
    // and the pictures of yours the line's words are, however you named them
    for (_, e) in shipped(app, text).refs {
        let k = heatsync_core::law::key_of(&e);
        if !keys.contains(&k) {
            keys.push(k);
        }
    }
    keys
}

/// a send went out: its pictures count as used, once each, and are handed to
/// the saver thread. never called for a refusal or a line still in the composer.
pub(crate) fn record_use(app: &mut App, keys: &[String]) {
    if keys.is_empty() {
        return;
    }
    let now = crate::clock::now_secs();
    for k in keys {
        app.usage.note(k, now);
    }
    let _ = app
        .usage_tx
        .send(keys.iter().map(|k| (k.clone(), now)).collect());
    crate::shelf::sent(app, keys);
}

/// what kick receives for a line typed in the room `name`: a word is written
/// as kick's own token only when this account has itself used that emote in
/// that room (its own echo carried it). a kick emote merely seen from others
/// draws but goes out as the plain word, so a line is never lost to an emote
/// the account may not be allowed.
pub(crate) fn kick_text(app: &App, name: &str, text: &str) -> String {
    app.refresh
        .room_set(&crate::refresh::key(Platform::Kick, name))
        .kick_wire(text)
}

/// post `text` through heatsync on its own thread; only a failure speaks.
fn send_via_heatsync(
    app: &App,
    client: hsauth::Client,
    platform: Platform,
    name: String,
    text: String,
    (reply, sid, refs): (
        Option<String>,
        String,
        serde_json::Map<String, serde_json::Value>,
    ),
    used: Vec<String>,
) {
    let chan = name.clone();
    let words = text.clone();
    hsauth::spawn_send(
        &client.clone(),
        app.hs_tx.clone(),
        platform,
        name,
        used,
        words,
        move || match client.send_told(platform, &chan, &text, reply.as_deref(), &sid, refs) {
            (Ok(()), _) => (
                hsauth::Outcome {
                    ok: true,
                    text: String::new(),
                },
                false,
            ),
            (Err(e), link) => (hsauth::Outcome { ok: false, text: e }, link),
        },
    );
}
