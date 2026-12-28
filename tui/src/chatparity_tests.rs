//! the same chat in every heatsync client: one recorded stream (`core/tests/chat-parity.vectors.json`, a byte copy of
//! the extension's) is fed to the terminal as the server sends it, and what the terminal drew is read back as rows:
//! mark, name, colour, badges, flags, fill, words with each picture as its id. those rows are the extension's, which is
//! the spec, and where this client differs on purpose the file's `settled` says why. a red test names the first row
//! that drifted.
//!   HS_PARITY_DUMP=/tmp/rows.json cargo test -p heatsync-tui chatparity   writes the rows this client drew

use crate::app::{App, Feed};
use crate::net::forward;
use heatsync_core::emote::{segments_with, Emote, EmoteSet, Segment};
use heatsync_core::{proto, BadgeKind, Channel, NoteKind, Platform};
use serde_json::{json, Map, Value};
use std::sync::mpsc::channel;
use std::time::Instant;

const FIXTURE: &str = include_str!("../../core/tests/chat-parity.vectors.json");

/// the id a picture's address carries, the same rule in every client
pub(crate) fn emote_id(url: &str) -> String {
    let after = |marker: &str| {
        url.split_once(marker).map(|(_, rest)| {
            rest.split(['/', '.', '?'])
                .next()
                .unwrap_or_default()
                .to_string()
        })
    };
    ["/emoticons/v2/", "/emotes/", "/emote/"]
        .iter()
        .find_map(|m| after(m))
        .unwrap_or_else(|| url.to_string())
}

fn fixture() -> Value {
    serde_json::from_str(FIXTURE).expect("chat-parity.vectors.json")
}

fn room_emotes(fx: &Value) -> EmoteSet {
    let cdn = |p: &str, id: &str| match p {
        "7tv" => format!("https://cdn.7tv.app/emote/{id}/2x.webp"),
        "bttv" => format!("https://cdn.betterttv.net/emote/{id}/2x.webp"),
        _ => format!("https://cdn.frankerfacez.com/emote/{id}/2"),
    };
    let list = fx["emotes"].as_array().unwrap().iter().map(|e| {
        serde_json::from_value::<Emote>(serde_json::json!({
            "name": e["name"],
            "url": cdn(e["provider"].as_str().unwrap(), e["id"].as_str().unwrap()),
            "provider": e["provider"],
            "id": e["id"],
            "zeroWidth": e["zw"].as_bool().unwrap_or(false),
        }))
        .unwrap()
    });
    EmoteSet::from_list(list)
}

/// the chat under test: the whispers tab opens ahead of it
const ROOM: usize = 1;

fn merged_app(fx: &Value) -> (App, std::sync::mpsc::Sender<crate::net::ChatEvent>) {
    let mut a = crate::special::tests::app();
    let (tx, rx) = channel();
    a.feed = Feed::Live {
        rx,
        start: Instant::now(),
        connected: true,
    };
    let room = &fx["room"];
    let mut tab = Channel::new(room["twitch"].as_str().unwrap(), Platform::Twitch, 200);
    tab.extra = vec![
        (Platform::Kick, room["kick"].as_str().unwrap().into()),
        (Platform::Youtube, room["youtube"].as_str().unwrap().into()),
    ];
    a.channels = vec![tab];
    // a whisper lands in the chat on screen once the whispers tab is open
    crate::special::open(&mut a, heatsync_core::TabKind::Whispers);
    a.emotes = vec![EmoteSet::new().into(), room_emotes(fx).into()];
    a.focus = ROOM;
    a.me = vec![room["me"].as_str().unwrap().into()];
    (a, tx)
}

fn badge_name(b: &heatsync_core::Badge) -> String {
    if !b.set.is_empty() {
        return b.set.to_string();
    }
    match b.kind {
        BadgeKind::Broadcaster => "broadcaster",
        BadgeKind::Moderator => "moderator",
        BadgeKind::Vip => "vip",
        BadgeKind::Subscriber => "subscriber",
        BadgeKind::Founder => "founder",
        BadgeKind::Staff => "staff",
        BadgeKind::GlobalMod => "global_mod",
        BadgeKind::Verified => "verified",
        BadgeKind::Og => "og",
        BadgeKind::Member => "member",
        BadgeKind::Premium => "premium",
        BadgeKind::Turbo => "turbo",
        BadgeKind::Bits => "bits",
        BadgeKind::Gifter => "gifter",
        BadgeKind::Predictions => "predictions",
        BadgeKind::Hype => "hype",
        BadgeKind::Artist => "artist",
        BadgeKind::Other(_) => "other",
    }
    .into()
}

/// what a note is, in the words every client's rows share
fn note_name(k: &NoteKind) -> &'static str {
    match k {
        NoteKind::Sub => "sub",
        NoteKind::Gift => "gift",
        NoteKind::Cheer => "cheer",
        NoteKind::Raid => "raid",
        NoteKind::Redeem => "redeem",
        NoteKind::Live => "live",
        NoteKind::Offline => "offline",
        NoteKind::Category => "switch",
        NoteKind::Announce(_) => "announce",
        NoteKind::Streak => "streak",
        NoteKind::Milestone => "milestone",
        NoteKind::Charity => "charity",
        NoteKind::ModAnniv => "modanniv",
        NoteKind::Ritual => "ritual",
        NoteKind::Mod => "mod",
        NoteKind::Mode => "mode",
        _ => "notice",
    }
}

fn words(a: &App, m: &heatsync_core::Message) -> String {
    let segs = segments_with(&m.text, &a.emotes[ROOM], m.refs());
    let mut out: Vec<String> = Vec::new();
    for s in segs {
        match s {
            Segment::Text(t) => out.extend(t.split_whitespace().map(str::to_string)),
            Segment::Stack(st) => out.push(format!(
                "{{{}}}",
                st.layers
                    .iter()
                    .map(|l| emote_id(&l.url))
                    .collect::<Vec<_>>()
                    .join("+")
            )),
        }
    }
    out.join(" ")
}

fn row_of(a: &App, m: &heatsync_core::Message) -> Value {
    let mut r = Map::new();
    r.insert(
        "mark".into(),
        match m.platform {
            Platform::Twitch => "T",
            Platform::Kick => "K",
            Platform::Youtube => "Y",
        }
        .into(),
    );
    let pinged = crate::layout::pings_me(m, a.names());
    let fill = crate::fill::of(m, pinged).map(|f| format!("{f:?}").to_lowercase());
    let mut flags: Vec<String> = Vec::new();
    let said = !words(a, m).is_empty();
    let mut redeemed = false;
    match &m.note {
        // a redeem is a said line with a flag (the extension's way); a label that only names a said line
        // (announced, redeemed) is not a headline
        Some(n) if matches!(n.kind, NoteKind::Redeem) && said => {
            r.insert("kind".into(), "chat".into());
            redeemed = true;
        }
        // a cheer on a said twitch line is a chat line with its art and a flag (the site's way); kick's kicks and a
        // youtube super chat carry no bits and stay notices
        Some(n) if matches!(n.kind, NoteKind::Cheer) && said && m.extra.bits > 0 => {
            r.insert("kind".into(), "chat".into());
        }
        Some(n) => {
            let what = note_name(&n.kind);
            let event = matches!(what, "live" | "offline" | "switch");
            r.insert("kind".into(), if event { "event" } else { "notice" }.into());
            r.insert("what".into(), what.into());
            if !matches!(n.kind, NoteKind::Announce(_)) {
                // a notice reads as a sentence that opens with who did it
                let head = if event || m.user.is_empty() {
                    n.what.clone()
                } else {
                    format!("{} {}", m.user, n.what)
                };
                r.insert("headline".into(), head.into());
            }
        }
        None => {
            r.insert(
                "kind".into(),
                if m.extra.action { "action" } else { "chat" }.into(),
            );
        }
    }
    if m.extra.first {
        flags.push("first".into());
    }
    if m.extra.highlight {
        flags.push("highlight".into());
    }
    if redeemed {
        flags.push("redeem".into());
    }
    if m.extra.bits > 0 {
        flags.push(format!("bits:{}", m.extra.bits));
    }
    // a notice with no words of its own names its actor in the sentence, not as a sender
    let sender = m.note.is_none() || said;
    if sender && !m.user.is_empty() {
        r.insert("name".into(), m.user.clone().into());
        // a stream line names the streamer in the stream's own words; its name has no colour of its own to compare
        let streamed = m
            .note
            .as_ref()
            .is_some_and(|n| matches!(note_name(&n.kind), "live" | "offline" | "switch"));
        let own = heatsync_core::namecolor::resolve(m.platform, m.color.as_deref(), None, &m.user)
            .unwrap_or(0xff_ff_ff);
        let ink = if crate::palette::readable() {
            heatsync_core::namecolor::readable(own)
        } else {
            own
        };
        if !streamed {
            r.insert("color".into(), format!("#{ink:06x}").into());
        }
    }
    let badges: Vec<String> = m.badges.iter().map(badge_name).collect();
    if !badges.is_empty() {
        r.insert("badges".into(), json!(badges));
    }
    if !flags.is_empty() {
        r.insert("flags".into(), json!(flags));
    }
    // the label line over a first message; a highlight and a redeem have none in the terminal (settled)
    if m.extra.first {
        r.insert(
            "label".into(),
            format!("◇ {}", heatsync_core::i18n::tr("layout.first_message")).into(),
        );
    }
    if let Some(f) = fill {
        r.insert("fill".into(), f.into());
    }
    let body = words(a, m);
    if !body.is_empty() {
        r.insert("body".into(), body.into());
    }
    // the names in the words that draw as a tag: an @ always, a bare name once that person has spoken here
    let named: Vec<String> = heatsync_core::namebook::names(&m.text)
        .iter()
        .filter(|f| {
            let n = &m.text[f.name.clone()];
            f.at || a.channels[ROOM].names.find(m.platform, n, f.at).is_some()
        })
        .map(|f| m.text[f.name.clone()].to_lowercase())
        .collect();
    if !named.is_empty() {
        r.insert("named".into(), json!(named));
    }
    if let Some(to) = &m.reply_to {
        r.insert("reply".into(), to.clone().into());
    }
    if let Some(g) = &m.gone {
        r.insert(
            "gone".into(),
            if g == "deleted" { "deleted" } else { "struck" }.into(),
        );
    }
    Value::Object(r)
}

/// every frame of the stream, in order, through the same door the socket uses
fn drawn() -> (App, Value) {
    let fx = fixture();
    let (mut a, tx) = merged_app(&fx);
    for f in fx["frames"].as_array().unwrap() {
        assert!(forward(proto::parse(&f["frame"].to_string()), &tx));
        crate::feed::drain_feed(&mut a);
    }
    (a, fx)
}

/// the whispers tab's lines: who, in what colour, saying what
fn is_whisper(m: &heatsync_core::Message) -> bool {
    m.tags.iter().any(|t| {
        matches!(
            t.kind,
            heatsync_core::TagKind::Whisper | heatsync_core::TagKind::Dm
        )
    })
}

fn whispers_of(a: &App) -> Vec<Value> {
    a.channels[ROOM]
        .messages
        .iter()
        .filter(|m| is_whisper(m))
        .map(|m| {
            let own =
                heatsync_core::namecolor::resolve(m.platform, m.color.as_deref(), None, &m.user)
                    .unwrap_or(0xff_ff_ff);
            let ink = heatsync_core::namecolor::readable(own);
            json!({"name": m.user, "color": format!("#{ink:06x}"), "body": words(a, m)})
        })
        .collect()
}

/// the golden rows with this app's settled differences applied: `set` changes a row's keys (null takes one away),
/// `drop` is a row this app does not draw, `insert` is a row only this app draws, standing before golden row `at`
fn expected(fx: &Value, who: &str) -> Vec<Value> {
    let golden = fx["rows"].as_array().cloned().unwrap_or_default();
    let ops: Vec<&Value> = fx["settled"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|o| o["app"] == who)
        .collect();
    let mut out = Vec::new();
    for (i, row) in golden.into_iter().enumerate() {
        for o in ops.iter().filter(|o| o["op"] == "insert" && o["at"] == i) {
            out.push(o["row"].clone());
        }
        match ops.iter().find(|o| o["at"] == i && o["op"] != "insert") {
            Some(o) if o["op"] == "drop" => {}
            Some(o) => {
                let mut r = row;
                for (k, v) in o["row"].as_object().into_iter().flatten() {
                    if v.is_null() {
                        r.as_object_mut().unwrap().remove(k);
                    } else {
                        r[k] = v.clone();
                    }
                }
                out.push(r);
            }
            None => out.push(row),
        }
    }
    let end = out.len();
    for o in ops
        .iter()
        .filter(|o| o["op"] == "insert" && o["at"].as_u64().is_some_and(|a| a as usize >= end))
    {
        out.push(o["row"].clone());
    }
    out
}

#[test]
fn the_stream_reads_the_same_in_the_terminal() {
    let (a, fx) = drawn();
    let got: Vec<Value> = a.channels[ROOM]
        .messages
        .iter()
        .filter(|m| !is_whisper(m))
        .map(|m| row_of(&a, m))
        .collect();
    let whispers = whispers_of(&a);
    if let Ok(path) = std::env::var("HS_PARITY_DUMP") {
        let both = json!({"rows": got, "whispers": whispers});
        std::fs::write(path, serde_json::to_string_pretty(&both).unwrap()).unwrap();
    }
    let want = expected(&fx, "tui");
    assert_eq!(
        got, want,
        "the terminal's rows against the golden, with its settled differences"
    );
    let want = fx["whispers"].as_array().cloned().unwrap_or_default();
    assert_eq!(whispers, want, "the terminal's whispers against the golden");
}
