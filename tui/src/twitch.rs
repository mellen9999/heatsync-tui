//! direct twitch chat sending — the chatterino model. we hold the user's own
//! twitch oauth (chat:edit) and PRIVMSG straight to twitch IRC over websocket,
//! independent of HeatSync's relay (which only ingests twitch read-only). one
//! persistent connection on a background thread; reconnects; PING/PONG keepalive.

use std::collections::{HashMap, HashSet};
use std::io::ErrorKind;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use heatsync_core::i18n::{tr, trf};
use heatsync_core::Platform;

use crate::clock;
use crate::dial::{self, tcp_of, Backoff, Socket};
use crate::grant::{self, Fate, Source};
use crate::ticket::{Stamper, Tag};
use tungstenite::Message as WsMsg;

const IRC_URL: &str = "wss://irc-ws.chat.twitch.tv:443";
const READ_TIMEOUT: Duration = Duration::from_millis(400);
/// a line that has said nothing for this long is dead; twitch pings every few minutes, so a ping of
/// our own goes out each third of it and its pong keeps the line alive.
const QUIET: Duration = Duration::from_secs(180);
const BACKOFF_MAX: Duration = Duration::from_secs(15);
/// how often a connection that gave up looks for a login taken from the file.
const SWAP_LOOK: Duration = Duration::from_secs(1);

/// (channel, text, reply-parent message id).
pub type Send = (String, String, Option<String>);

/// what the app hands the sender: a line to post, and the picks it carries for a ticket (`ticket.rs`).
pub type Ask = (String, String, Option<String>, Option<Tag>);

/// something the sender wants the user to see. `channel` is the tab it belongs
/// to (lowercase, no #); None = about the connection as a whole.
#[derive(Debug, PartialEq, Eq)]
pub struct Note {
    pub channel: Option<String>,
    pub text: String,
    /// automod is holding a line of yours for a mod (`msg_rejected`): it may still post.
    pub held: bool,
    /// the notice says you are timed out (with how long) or banned in this room.
    pub lock: Option<heatsync_core::lock::Lock>,
}

/// twitch NOTICE msg-id → plain words. the list mirrors the extension's
/// (multichat/auth-irc.js), so a rejected send reads the same in both.
pub fn notice_text(msg_id: &str) -> Option<&'static str> {
    Some(match msg_id {
        "msg_followersonly" => tr("input.notice_msg_followersonly"),
        "msg_followersonly_followed" => tr("input.notice_msg_followersonly_followed"),
        "msg_followersonly_zero" => tr("input.notice_msg_followersonly_zero"),
        "msg_subsonly" => tr("input.notice_msg_subsonly"),
        "msg_emoteonly" => tr("input.notice_msg_emoteonly"),
        "msg_slowmode" => tr("input.notice_msg_slowmode"),
        "msg_r9k" => tr("input.notice_msg_r9k"),
        "msg_duplicate" => tr("input.notice_msg_duplicate"),
        "msg_banned" => tr("input.notice_msg_banned"),
        "msg_timedout" => tr("input.notice_msg_timedout"),
        "msg_rejected" => tr("input.notice_msg_rejected"),
        "msg_rejected_mandatory" => tr("input.notice_msg_rejected_mandatory"),
        "msg_channel_suspended" => tr("input.notice_msg_channel_suspended"),
        "msg_channel_blocked" => tr("input.notice_msg_channel_blocked"),
        "msg_verified_email" => tr("input.notice_msg_verified_email"),
        "msg_requires_verified_phone_number" => {
            tr("input.notice_msg_requires_verified_phone_number")
        }
        "no_permission" => tr("input.notice_no_permission"),
        "unrecognized_cmd" => tr("input.notice_unrecognized_cmd"),
        "tos_ban" => tr("input.notice_tos_ban"),
        _ => return None,
    })
}

/// the `msg-id` tag of an irc line, if it carries tags.
fn msg_id(line: &str) -> Option<&str> {
    let tags = line.strip_prefix('@')?.split(' ').next()?;
    tags.split(';').find_map(|kv| kv.strip_prefix("msg-id="))
}

/// turn one irc line into a user-facing note, if it is a NOTICE worth showing:
/// a known send rejection (friendly text), or any other `msg_*` refusal with
/// twitch's own words. everything else (hosts, mode chatter) stays quiet.
pub fn classify_notice(line: &str) -> Option<Note> {
    let (_, after) = line.split_once(" NOTICE ")?;
    let (target, text) = after.split_once(" :").unwrap_or((after, ""));
    let channel = target.trim().strip_prefix('#').map(|c| c.to_lowercase());
    let said = text.trim_end();
    let id = msg_id(line);
    let text = match id.and_then(notice_text) {
        Some(t) => t.to_string(),
        None if id.is_some_and(|i| i.starts_with("msg_")) && !said.is_empty() => {
            trf("input.twitch_says", &[("text", said)])
        }
        None => return None,
    };
    // a room that takes only followers: the same line says where to follow (its page, a link)
    let text = match (&channel, id) {
        (Some(c), Some(i)) if i.starts_with("msg_followersonly") => {
            heatsync_core::followlink::with_follow(&text, heatsync_core::Platform::Twitch, c)
        }
        _ => text,
    };
    // the words twitch said, not ours: the seconds of a timeout are in them
    let lock = id.and_then(|i| heatsync_core::lock::from_notice(i, said, crate::clock::now_ms()));
    Some(Note {
        channel,
        text,
        held: id == Some("msg_rejected"),
        lock,
    })
}

/// a line twitch itself sent (`:tmi.twitch.tv <rest>`), tags dropped: never a
/// chatter's PRIVMSG, whose words would otherwise read as the server's.
fn from_server(line: &str) -> Option<&str> {
    let line = match line.strip_prefix('@') {
        Some(tagged) => tagged.split_once(' ')?.1,
        None => line,
    };
    line.strip_prefix(":tmi.twitch.tv ")
}

/// the login was refused — no point reconnecting with the same token. only
/// twitch's own NOTICE: a chatter typing these words must not end your sends.
fn is_auth_failure(line: &str) -> bool {
    from_server(line)
        .and_then(|r| r.strip_prefix("NOTICE "))
        .and_then(|r| r.split_once(" :"))
        .is_some_and(|(_, msg)| {
            msg.starts_with("Login authentication failed")
                || msg.starts_with("Improperly formatted auth")
                || msg.starts_with("Login unsuccessful")
        })
}

/// the 001 welcome: the server accepted us and will now keep our PRIVMSGs.
fn is_welcome(line: &str) -> bool {
    from_server(line).is_some_and(|r| r.starts_with("001 "))
}

/// holds sends until the connection is authenticated — a PRIVMSG that races
/// auth is silently eaten by twitch. survives reconnects (pending stays queued);
/// on a permanent auth failure `fail` hands back everything that never left.
#[derive(Default)]
pub struct Gate {
    authed: bool,
    pending: Vec<Send>,
    /// last wire text sent per channel, for the duplicate bypass.
    last_wire: HashMap<String, String>,
}

impl Gate {
    /// a send arrives: Some(it) if it can go now, None if it was queued.
    pub fn submit(&mut self, s: Send) -> Option<Send> {
        if self.authed {
            Some(s)
        } else {
            self.pending.push(s);
            None
        }
    }

    /// welcome landed: open the gate, release the queue in order.
    pub fn open(&mut self) -> Vec<Send> {
        self.authed = true;
        std::mem::take(&mut self.pending)
    }

    /// a new connection starts unauthenticated again.
    pub fn close(&mut self) {
        self.authed = false;
    }

    /// auth failed for good: everything queued is lost — return it to report.
    pub fn fail(&mut self) -> Vec<Send> {
        self.authed = false;
        std::mem::take(&mut self.pending)
    }
}

/// spawn the twitch sender. its notes — auth failures and twitch NOTICE rejections (followers-only, banned,
/// slow mode…) — go to `notes` instead of vanishing. the thread runs until the handle drops. `src` is the
/// login: renewed before it ends and once after twitch turns it down (`grant.rs`).
pub fn spawn(src: Arc<Source>, notes: Sender<Note>) -> Sender<Ask> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || run(src, rx, notes));
    tx
}

fn say(notes: &Sender<Note>, channel: Option<String>, text: &str) {
    let _ = notes.send(Note {
        channel,
        text: text.into(),
        held: false,
        lock: None,
    });
}

fn run(src: Arc<Source>, rx: Receiver<Ask>, notes: Sender<Note>) {
    let mut stamper = Stamper::new(src.made_here());
    let mut backoff = Backoff::new(BACKOFF_MAX);
    let mut gate = Gate::default();
    // twitch turned the token down once and a fresh one is being tried: a second refusal is final
    let mut renewed = false;
    'dial: loop {
        gate.close();
        let began = Instant::now();
        // a login taken from the file after this point ends the connection made with the one before it
        let at = src.epoch();
        // a token near its end is renewed before it is used; a login that cannot be renewed is over
        let ended = src.ensure(clock::now_secs() as i64) == Fate::Dropped;
        let (user, oauth) = src.creds();
        let end = if ended {
            End::AuthFailed
        } else {
            session(
                &user,
                &oauth,
                &rx,
                &notes,
                &mut gate,
                &mut stamper,
                (IRC_URL, QUIET, &|| src.epoch() != at),
            )
        };
        match end {
            End::Closed => return, // app dropped the sender
            // a new login was taken from the file: straight back in with it, nothing to wait out
            End::Swapped => {
                renewed = false;
                stamper = Stamper::new(src.made_here());
            }
            End::AuthFailed => {
                if !ended && !renewed {
                    renewed = true;
                    match src.refused(&oauth) {
                        Fate::Renewed => continue,
                        // heatsync could not be reached to renew it: nothing is decided, ask again shortly
                        Fate::Offline => {
                            renewed = false;
                            if !pause(&rx, &notes, backoff.wait(began.elapsed())) {
                                return;
                            }
                            continue;
                        }
                        _ => {}
                    }
                }
                // permanent — reconnecting with the same token just loops.
                // fail loud: the connection, then every send that never left.
                let words = if src.is_gone() {
                    grant::log_in_again(Platform::Twitch)
                } else {
                    tr("input.twitch_auth_failed").to_string()
                };
                say(&notes, None, &words);
                for (chan, _, _) in gate.fail() {
                    lost(&notes, &chan);
                }
                // anything typed from now on is refused the same way, until a login is taken from the file
                loop {
                    match rx.recv_timeout(SWAP_LOOK) {
                        Ok((chan, ..)) => lost(&notes, &chan),
                        Err(RecvTimeoutError::Timeout) if src.epoch() != at => {
                            renewed = false;
                            stamper = Stamper::new(src.made_here());
                            continue 'dial;
                        }
                        Err(RecvTimeoutError::Timeout) => {}
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                }
            }
            End::Dropped => {
                renewed = false;
                if !pause(&rx, &notes, backoff.wait(began.elapsed())) {
                    return;
                }
            }
        }
    }
}

enum End {
    Closed,
    Dropped,
    AuthFailed,
    /// the login changed under the connection (a login made in another terminal): dial again with the new one.
    Swapped,
}

fn session(
    user: &str,
    oauth: &str,
    rx: &Receiver<Ask>,
    notes: &Sender<Note>,
    gate: &mut Gate,
    stamper: &mut Stamper,
    (url, quiet, swapped): (&str, Duration, &dyn Fn() -> bool),
) -> End {
    let Ok(mut ws) = dial::dial(url, None, dial::DIAL) else {
        return End::Dropped;
    };
    if let Some(sock) = tcp_of(&mut ws) {
        let _ = sock.set_read_timeout(Some(READ_TIMEOUT));
    }
    // twitch's ws-irc endpoint wants ONE irc command per frame — a combined
    // frame gets the connection dropped before auth. CAP first: the tags cap is
    // what puts `msg-id` on NOTICEs, which is how a rejection gets named.
    for cmd in [
        "CAP REQ :twitch.tv/tags".to_string(),
        format!("PASS oauth:{oauth}"),
        format!("NICK {}", user.to_lowercase()),
    ] {
        if ws.send(WsMsg::Text(format!("{cmd}\r\n").into())).is_err() {
            return End::Dropped;
        }
    }

    // twitch silently drops PRIVMSG to a channel you haven't JOINed, so join each
    // channel once (per connection) the first time we post to it.
    let mut joined: HashSet<String> = HashSet::new();
    let (mut last_rx, mut last_probe) = (Instant::now(), Instant::now());
    let mut wake = dial::Wake::new();

    loop {
        // the machine slept: twitch let go of this line long ago, whatever its quiet timer says
        if wake.slept() {
            return End::Dropped;
        }
        if swapped() {
            return End::Swapped;
        }
        match ws.read() {
            Ok(WsMsg::Text(t)) => {
                last_rx = Instant::now();
                for line in t.as_str().lines() {
                    // twitch pings periodically; must reply or we get dropped.
                    if line.starts_with("PING") {
                        let _ = ws.send(WsMsg::Text("PONG :tmi.twitch.tv\r\n".into()));
                    } else if is_welcome(line) {
                        let queued = gate.open();
                        let wire = &mut gate.last_wire;
                        let go = |c: &str, t: &str, r: Option<&str>| {
                            post(&mut ws, &mut joined, wire, c, t, r)
                        };
                        if release(queued, notes, go).is_err() {
                            return End::Dropped;
                        }
                    } else if is_auth_failure(line) {
                        return End::AuthFailed;
                    } else if let Some(note) = classify_notice(line) {
                        let _ = notes.send(note);
                    }
                }
            }
            Ok(WsMsg::Ping(p)) => {
                last_rx = Instant::now();
                let _ = ws.send(WsMsg::Pong(p));
            }
            Ok(WsMsg::Close(_)) => return End::Dropped,
            Ok(_) => last_rx = Instant::now(),
            Err(tungstenite::Error::Io(e))
                if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(_) => return End::Dropped,
        }
        // a line that has gone quiet is asked once a third of the way, and let go at the limit
        if last_rx.elapsed() > quiet {
            return End::Dropped;
        }
        if last_rx.elapsed() > quiet / 3 && last_probe.elapsed() > quiet / 3 {
            last_probe = Instant::now();
            if ws.send(WsMsg::Text("PING :heatsync\r\n".into())).is_err() {
                return End::Dropped;
            }
        }

        // drain queued sends — the gate holds them until the welcome lands.
        loop {
            match rx.try_recv() {
                Ok((chan, text, reply, tag)) => {
                    // the ticket is asked for here, in line: sends keep their order, and the wait is capped
                    let text = stamper.stamp(Platform::Twitch, user, text, tag.as_ref());
                    if let Some(line) = gate.submit((chan, text, reply)) {
                        let wire = &mut gate.last_wire;
                        let go = |c: &str, t: &str, r: Option<&str>| {
                            post(&mut ws, &mut joined, wire, c, t, r)
                        };
                        if release(vec![line], notes, go).is_err() {
                            return End::Dropped;
                        }
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return End::Closed,
            }
        }
    }
}

/// the front of a /me line on the wire.
const ACTION_OPEN: &str = "\u{1}ACTION ";

/// one PRIVMSG line; a reply carries the parent's id as a client tag. IRC ends a command at CR or LF, so a
/// line break in what a person typed or pasted (or in a channel name or reply id) would start a second
/// command on this login's connection: every control character is taken out of the text first.
fn privmsg(chan: &str, text: &str, reply: Option<&str>) -> String {
    // a /me goes out in twitch's own wrapper (\x01ACTION words\x01): the one control character allowed, and
    // only as the line's first and last byte. taken out with the rest, twitch gets the plain word ACTION.
    let (open, close, body) = match text
        .strip_prefix(ACTION_OPEN)
        .and_then(|t| t.strip_suffix('\u{1}'))
    {
        Some(inner) => (ACTION_OPEN, "\u{1}", inner),
        None => ("", "", text),
    };
    let body: String = body.chars().filter(|c| !c.is_control()).collect();
    let text = format!("{open}{body}{close}");
    let chan: String = chan
        .chars()
        .filter(|c| !c.is_control() && !c.is_whitespace())
        .collect();
    match reply.filter(|id| {
        !id.is_empty() && !id.contains([' ', ';']) && !id.chars().any(char::is_control)
    }) {
        Some(id) => format!("@reply-parent-msg-id={id} PRIVMSG #{chan} :{text}\r\n"),
        None => format!("PRIVMSG #{chan} :{text}\r\n"),
    }
}

/// JOIN (once per connection) + PRIVMSG one message.
/// a line twitch will not hear: it says so on its channel.
fn lost(notes: &Sender<Note>, chan: &str) {
    say(
        notes,
        Some(chan.to_lowercase()),
        tr("input.twitch_not_sent"),
    );
}

/// wait `d` out, refusing every line asked meanwhile: with no connection there is nobody to post it, and a
/// line kept would go out whenever the line came back, long after the person was told it never arrived and
/// typed it again. false = the app let go of the sender.
fn pause(rx: &Receiver<Ask>, notes: &Sender<Note>, d: Duration) -> bool {
    let end = Instant::now() + d;
    loop {
        match rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
            Ok((chan, ..)) => say(
                notes,
                Some(chan.to_lowercase()),
                tr("input.twitch_not_sent_offline"),
            ),
            Err(RecvTimeoutError::Timeout) => return true,
            Err(RecvTimeoutError::Disconnected) => return false,
        }
    }
}

/// put each line on the wire in order. the first one that cannot be written, and every one behind it, never
/// left: each says so (a line dropped without a word reads as sent), and the connection is over (Err).
fn release(
    lines: Vec<Send>,
    notes: &Sender<Note>,
    mut go: impl FnMut(&str, &str, Option<&str>) -> Result<(), ()>,
) -> Result<(), ()> {
    let mut rest = lines.into_iter();
    while let Some((chan, text, reply)) = rest.next() {
        if go(&chan, &text, reply.as_deref()).is_err() {
            lost(notes, &chan);
            for (c, ..) in rest {
                lost(notes, &c);
            }
            return Err(());
        }
    }
    Ok(())
}

fn post(
    ws: &mut Socket,
    joined: &mut HashSet<String>,
    last_wire: &mut HashMap<String, String>,
    channel: &str,
    text: &str,
    reply: Option<&str>,
) -> Result<(), ()> {
    let chan: String = channel
        .to_lowercase()
        .chars()
        .filter(|c| !c.is_control() && !c.is_whitespace())
        .collect();
    if joined.insert(chan.clone())
        && ws
            .send(WsMsg::Text(format!("JOIN #{chan}\r\n").into()))
            .is_err()
    {
        return Err(());
    }
    let wire = heatsync_core::dupe::bypass(text, last_wire.get(&chan).map(String::as_str));
    ws.send(WsMsg::Text(privmsg(&chan, &wire, reply).into()))
        .map_err(|_| ())?;
    last_wire.insert(chan, wire);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_ext_msg_id_has_words() {
        for id in [
            "msg_followersonly",
            "msg_followersonly_followed",
            "msg_followersonly_zero",
            "msg_subsonly",
            "msg_emoteonly",
            "msg_slowmode",
            "msg_r9k",
            "msg_duplicate",
            "msg_banned",
            "msg_timedout",
            "msg_rejected",
            "msg_rejected_mandatory",
            "msg_channel_suspended",
            "msg_channel_blocked",
            "msg_verified_email",
            "msg_requires_verified_phone_number",
            "no_permission",
            "unrecognized_cmd",
            "tos_ban",
        ] {
            assert!(notice_text(id).is_some(), "{id}");
        }
        assert_eq!(
            notice_text("msg_slowmode"),
            Some("slow mode — please wait a moment")
        );
        assert_eq!(notice_text("host_on"), None);
    }

    // a room that takes only followers: the refusal says where to follow, a page in the line
    #[test]
    fn a_followers_only_notice_names_the_page_to_follow_on() {
        for id in [
            "msg_followersonly",
            "msg_followersonly_followed",
            "msg_followersonly_zero",
        ] {
            let l =
                format!("@msg-id={id} :tmi.twitch.tv NOTICE #Zq_7 :This room is followers-only.");
            let n = classify_notice(&l).unwrap();
            assert!(
                n.text
                    .ends_with(" · follow on twitch: https://www.twitch.tv/zq_7"),
                "{id}: {}",
                n.text
            );
        }
        let l = "@msg-id=msg_subsonly :tmi.twitch.tv NOTICE #zq_7 :subs only";
        assert!(!classify_notice(l).unwrap().text.contains("https://"));
    }

    #[test]
    fn notice_names_channel_and_reason() {
        let l = "@msg-id=msg_banned :tmi.twitch.tv NOTICE #Streamer :You are permanently banned from talking in streamer.";
        assert_eq!(
            classify_notice(l),
            Some(Note {
                channel: Some("streamer".into()),
                text: "you are banned from this channel".into(),
                held: false,
                lock: Some(heatsync_core::lock::Lock::ban()),
            })
        );
    }

    #[test]
    fn only_automod_holding_a_line_is_held_a_block_is_a_refusal() {
        let held = |id: &str| {
            classify_notice(&format!("@msg-id={id} :tmi.twitch.tv NOTICE #c :x")).map(|n| n.held)
        };
        assert_eq!(held("msg_rejected"), Some(true));
        assert_eq!(held("msg_rejected_mandatory"), Some(false));
        assert_eq!(held("msg_slowmode"), Some(false));
    }

    #[test]
    fn unknown_refusals_pass_twitchs_own_words_but_chatter_stays_quiet() {
        let l = "@msg-id=msg_something_new :tmi.twitch.tv NOTICE #c :Nope : really.";
        assert_eq!(classify_notice(l).unwrap().text, "twitch: Nope : really.");
        assert_eq!(
            classify_notice("@msg-id=host_on :tmi.twitch.tv NOTICE #c :Now hosting x."),
            None
        );
        assert_eq!(classify_notice(":tmi.twitch.tv 001 me :Welcome"), None);
        assert_eq!(
            classify_notice("@msg-id=msg_banned :tmi.twitch.tv NOTICE * :x")
                .unwrap()
                .channel,
            None
        );
    }

    #[test]
    fn auth_failure_and_welcome_detection() {
        assert!(is_auth_failure(
            ":tmi.twitch.tv NOTICE * :Login authentication failed"
        ));
        assert!(is_auth_failure(
            ":tmi.twitch.tv NOTICE * :Improperly formatted auth"
        ));
        assert!(is_welcome(":tmi.twitch.tv 001 me :Welcome, GLHF!"));
        assert!(!is_welcome("PING :tmi.twitch.tv"));
    }

    // the send socket joins channels, so other people's lines reach it too
    #[test]
    fn a_chatter_saying_the_words_is_neither_a_refusal_nor_a_welcome() {
        let said =
            |t: &str| format!("@badges=;color= :amy!amy@amy.tmi.twitch.tv PRIVMSG #f_one1 :{t}");
        assert!(!is_auth_failure(&said("Login authentication failed")));
        assert!(!is_auth_failure(&said("Improperly formatted auth lol")));
        assert!(!is_welcome(&said("room 001 is open")));
        assert!(is_auth_failure(
            "@msg-id=x :tmi.twitch.tv NOTICE * :Login unsuccessful"
        ));
    }

    fn s(c: &str, t: &str) -> Send {
        (c.into(), t.into(), None)
    }

    #[test]
    fn a_reply_carries_the_parent_id_tag_and_a_bad_id_is_dropped() {
        assert_eq!(
            privmsg("c", "hi", Some("abc-123")),
            "@reply-parent-msg-id=abc-123 PRIVMSG #c :hi\r\n"
        );
        assert_eq!(privmsg("c", "hi", None), "PRIVMSG #c :hi\r\n");
        for bad in ["", "a b", "a;b", "a\r\nJOIN #x"] {
            assert_eq!(
                privmsg("c", "hi", Some(bad)),
                "PRIVMSG #c :hi\r\n",
                "{bad:?}"
            );
        }
    }

    #[test]
    fn a_line_break_or_any_control_in_the_text_never_starts_a_second_command() {
        assert_eq!(
            privmsg("c", "hi\r\nPART #c\nQUIT\r", None),
            "PRIVMSG #c :hiPART #cQUIT\r\n"
        );
        let all_c0: String = (0u8..32)
            .map(char::from)
            .chain(['\x7f', '\u{85}'])
            .collect();
        let line = privmsg("c", &format!("a{all_c0}b"), None);
        assert_eq!(line, "PRIVMSG #c :ab\r\n");
        assert_eq!(line.matches("\r\n").count(), 1, "one command, ending once");
        // the text is otherwise as typed
        assert_eq!(privmsg("c", "hé 🔥 :)", None), "PRIVMSG #c :hé 🔥 :)\r\n");
        // a channel name or a reply id cannot carry one either
        assert_eq!(
            privmsg("c\r\nQUIT", "hi", Some("a\x07b")),
            "PRIVMSG #cQUIT :hi\r\n"
        );
    }

    #[test]
    fn a_me_line_keeps_its_action_wrapper_and_only_its_wrapper() {
        assert_eq!(
            privmsg("c", "\u{1}ACTION waves\u{1}", None),
            "PRIVMSG #c :\u{1}ACTION waves\u{1}\r\n"
        );
        // a line break inside a /me still cannot start a second command, nor can a second wrapper byte
        assert_eq!(
            privmsg("c", "\u{1}ACTION a\r\nQUIT\u{1}b\u{1}", None),
            "PRIVMSG #c :\u{1}ACTION aQUITb\u{1}\r\n"
        );
        // a wrapper that is not the whole line is just control characters
        assert_eq!(
            privmsg("c", "hi\u{1}ACTION x\u{1}", None),
            "PRIVMSG #c :hiACTION x\r\n"
        );
        assert_eq!(
            privmsg("c", "\u{1}ACTION x", None),
            "PRIVMSG #c :ACTION x\r\n"
        );
    }

    #[test]
    fn gate_queues_until_welcome_then_releases_in_order() {
        let mut g = Gate::default();
        assert_eq!(g.submit(s("a", "1")), None);
        assert_eq!(g.submit(s("a", "2")), None);
        assert_eq!(g.open(), vec![s("a", "1"), s("a", "2")]);
        assert_eq!(g.submit(s("a", "3")), Some(s("a", "3")));
    }

    #[test]
    fn a_queued_send_is_released_once_however_often_the_welcome_is_seen() {
        let mut g = Gate::default();
        assert_eq!(g.submit(s("a", "1")), None);
        assert_eq!(g.open(), vec![s("a", "1")]);
        assert_eq!(
            g.open(),
            vec![],
            "a repeated welcome has nothing left to flush"
        );
        g.close(); // reconnect
        assert_eq!(g.open(), vec![], "and neither does the next connection");
    }

    #[test]
    fn gate_keeps_queue_across_a_reconnect_and_fails_loud() {
        let mut g = Gate::default();
        g.open();
        g.close(); // connection dropped
        assert_eq!(g.submit(s("a", "1")), None, "unauthenticated again");
        assert_eq!(g.fail(), vec![s("a", "1")]);
        assert_eq!(g.fail(), vec![], "nothing left to report twice");
    }
    fn line(chan: &str) -> Send {
        (chan.to_string(), "hi".to_string(), None)
    }

    fn said(rx: &Receiver<Note>) -> Vec<(Option<String>, String)> {
        rx.try_iter().map(|n| (n.channel, n.text)).collect()
    }

    #[test]
    fn a_line_that_cannot_be_written_and_every_one_behind_it_say_not_sent() {
        let (tx, rx) = mpsc::channel();
        let mut wrote = Vec::new();
        let r = release(
            vec![line("One"), line("two"), line("three"), line("four")],
            &tx,
            |c, _, _| {
                if c == "two" {
                    return Err(());
                }
                wrote.push(c.to_string());
                Ok(())
            },
        );
        assert!(r.is_err(), "the connection is over");
        assert_eq!(wrote, ["One"], "nothing after the failure was tried");
        let not_sent = tr("input.twitch_not_sent").to_string();
        assert_eq!(
            said(&rx),
            ["two", "three", "four"].map(|c| (Some(c.to_string()), not_sent.clone()))
        );
    }

    #[test]
    fn a_batch_that_goes_out_whole_says_nothing() {
        let (tx, rx) = mpsc::channel();
        assert!(release(vec![line("a"), line("b")], &tx, |_, _, _| Ok(())).is_ok());
        assert!(said(&rx).is_empty());
    }

    /// run one session on its own thread against `url`; the sender keeps it open, its end comes back.
    fn session_on(url: String, quiet: Duration) -> (Receiver<End>, Sender<Ask>, Receiver<Note>) {
        let (ask_tx, ask) = mpsc::channel();
        let (notes, notes_rx) = mpsc::channel();
        let (end_tx, end) = mpsc::channel();
        thread::spawn(move || {
            let (mut gate, mut stamper) = (Gate::default(), Stamper::new(false));
            let e = session(
                "me",
                "tok",
                &ask,
                &notes,
                &mut gate,
                &mut stamper,
                (&url, quiet, &|| false),
            );
            let _ = end_tx.send(e);
        });
        (end, ask_tx, notes_rx)
    }

    #[test]
    fn a_login_taken_from_the_file_ends_the_connection_made_with_the_old_one() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("ws://{}/", l.local_addr().unwrap());
        thread::spawn(move || {
            let (s, _) = l.accept().unwrap();
            let mut ws = tungstenite::accept(s).unwrap();
            while ws.read().is_ok() {}
        });
        let flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (ask_tx, ask) = mpsc::channel();
        let (notes, _notes_rx) = mpsc::channel();
        let (end_tx, end) = mpsc::channel();
        let seen = flag.clone();
        thread::spawn(move || {
            let (mut gate, mut stamper) = (Gate::default(), Stamper::new(false));
            let swapped = || seen.load(std::sync::atomic::Ordering::SeqCst);
            let e = session(
                "me",
                "tok",
                &ask,
                &notes,
                &mut gate,
                &mut stamper,
                (&url, Duration::from_secs(30), &swapped),
            );
            let _ = end_tx.send(e);
        });
        assert!(
            end.recv_timeout(Duration::from_millis(1200)).is_err(),
            "open until told"
        );
        flag.store(true, std::sync::atomic::Ordering::SeqCst);
        assert!(matches!(
            end.recv_timeout(Duration::from_secs(2)),
            Ok(End::Swapped)
        ));
        drop(ask_tx);
    }

    #[test]
    fn a_line_that_says_nothing_is_let_go() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("ws://{}/", l.local_addr().unwrap());
        let held = thread::spawn(move || {
            let (s, _) = l.accept().unwrap();
            let ws = tungstenite::accept(s).unwrap();
            thread::sleep(Duration::from_secs(4));
            drop(ws);
        });
        let began = Instant::now();
        let (end, _keep, _notes) = session_on(url, Duration::from_millis(900));
        assert!(
            matches!(end.recv_timeout(Duration::from_secs(3)), Ok(End::Dropped)),
            "a dead line is let go"
        );
        assert!(began.elapsed() < Duration::from_secs(3));
        held.join().unwrap();
    }

    #[test]
    fn a_line_that_answers_the_ping_is_kept() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("ws://{}/", l.local_addr().unwrap());
        let pinged = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let seen = pinged.clone();
        thread::spawn(move || {
            let (s, _) = l.accept().unwrap();
            let mut ws = tungstenite::accept(s).unwrap();
            while let Ok(m) = ws.read() {
                if m.to_text().is_ok_and(|t| t.starts_with("PING")) {
                    seen.store(true, std::sync::atomic::Ordering::SeqCst);
                    let _ = ws.send(WsMsg::Text("PONG :heatsync\r\n".into()));
                }
            }
        });
        let (end, ask, _notes) = session_on(url, Duration::from_millis(900));
        assert!(
            end.recv_timeout(Duration::from_millis(2700)).is_err(),
            "three quiet limits on, a line that keeps answering is still open"
        );
        assert!(
            pinged.load(std::sync::atomic::Ordering::SeqCst),
            "it was asked"
        );
        drop(ask);
        assert!(matches!(
            end.recv_timeout(Duration::from_secs(3)),
            Ok(End::Closed)
        ));
    }
    // restart, reconnect, sleep, lost network: a line asked while there is no connection is refused where it
    // was typed, at once. kept, it would post when the line came back (30 minutes on), after the person was
    // told it did not arrive and typed it again.
    #[test]
    fn a_line_asked_while_twitch_is_out_of_reach_is_refused_not_kept_for_later() {
        let (ask, rx) = mpsc::channel::<Ask>();
        let (notes_tx, notes) = mpsc::channel();
        ask.send(("Streamer".into(), "are you there".into(), None, None))
            .unwrap();
        ask.send(("other".into(), "again".into(), None, None))
            .unwrap();
        assert!(pause(&rx, &notes_tx, Duration::from_millis(60)));
        let said: Vec<(Option<String>, String)> =
            notes.try_iter().map(|n| (n.channel, n.text)).collect();
        assert_eq!(
            said,
            vec![
                (
                    Some("streamer".into()),
                    tr("input.twitch_not_sent_offline").into()
                ),
                (
                    Some("other".into()),
                    tr("input.twitch_not_sent_offline").into()
                ),
            ],
            "each line is told, in the tab it was typed in"
        );
        assert!(
            rx.try_recv().is_err(),
            "nothing is left to post when the line comes back"
        );
    }

    #[test]
    fn the_wait_ends_when_the_app_lets_go_of_the_sender() {
        let (ask, rx) = mpsc::channel::<Ask>();
        let (notes_tx, _notes) = mpsc::channel();
        drop(ask);
        assert!(!pause(&rx, &notes_tx, Duration::from_secs(5)));
    }
}
