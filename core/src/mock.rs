//! deterministic mock feed — a feed to draw and demo with, no network.
//! no rand crate, no real clock: a seeded xorshift + a synthetic ms clock
//! advanced each tick. heat emerges from the same decaying-counter model the
//! live feed uses, so the mock and the real thing behave identically.

pub use crate::mockchat::VIEWER;
use crate::mockchat::{self, plain, Rng, ROOMS};
use crate::{Channel, Message, Platform};

/// the demo channel set: three rooms already talking. the first is one tab of the same room on
/// twitch, kick and youtube; the second a twitch room; the third a kick room.
pub fn channels() -> Vec<Channel> {
    let mut c = mockchat::channels();
    mockchat::backlog(&mut c);
    c
}

/// one line of every kind that wears a fill, in the quietest (last) channel, so a
/// `--mock` screen shows each notification once (the console colour audit reads it).
pub fn showcase(channels: &mut [Channel]) {
    use crate::{NoteKind as K, Tint};
    let Some(ch) = channels.last_mut() else {
        return;
    };
    let notes: [(K, &str); 20] = [
        (K::Live, "went live — Just Chatting"),
        (K::Offline, "went offline"),
        (K::Category, "switched to Elden Ring"),
        (K::Hype, "hype train level 2"),
        (K::Raid, "12 raiders from a_streamer have joined!"),
        (K::Ritual, "is new here"),
        (
            K::Sub,
            "subscribed at Tier 1. They've subscribed for 14 months!",
        ),
        (K::Gift, "is gifting 5 Tier 1 Subs!"),
        (K::Cheer, "cheered 100 bits"),
        (K::Streak, "watched 5 streams in a row"),
        (K::Milestone, "100 viewers"),
        (K::Charity, "donated to a charity"),
        (K::ModAnniv, "is a mod for a year"),
        (K::Redeem, "redeemed Hydrate (500)"),
        (K::Announce(Tint::Plain), "listen up"),
        (K::Announce(Tint::Blue), "listen up"),
        (K::Announce(Tint::Green), "listen up"),
        (K::Announce(Tint::Yellow), "listen up"),
        (K::Announce(Tint::Magenta), "listen up"),
        (K::Mod, "was timed out"),
    ];
    let line = |user: &str, text: &str| Message {
        platform: ch.platform,
        user: user.to_string(),
        text: text.to_string(),
        color: None,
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
    };
    let mut all: Vec<Message> = notes
        .iter()
        .map(|(kind, what)| {
            let mut m = line("someone", "and a typed line @someone https://example.org");
            m.note = Some(crate::Note {
                kind: *kind,
                what: what.to_string(),
            });
            m
        })
        .collect();
    let mut first = line("newbie", "hello chat");
    first.extra.first = true;
    let mut hl = line("highlighter", "a highlighted line");
    hl.extra.highlight = true;
    let mut gone = line("removed", "a line a mod removed");
    gone.gone = Some("deleted".to_string());
    all.extend([first, hl, gone, line("pinger", "hey mel look at this")]);
    for m in all {
        ch.record(m, 1);
    }
}

/// drives the demo channels with a synthetic clock — no real time, no rand crate.
pub struct Driver {
    rng: Rng,
    clock_ms: u64,
}

impl Default for Driver {
    fn default() -> Driver {
        Driver::new()
    }
}

impl Driver {
    pub fn new() -> Driver {
        Driver {
            rng: Rng(0x9E3779B97F4A7C15),
            clock_ms: mockchat::CLOCK_START,
        }
    }

    /// one 350ms tick: advance the clock, cool every channel, then say a few lines in each room,
    /// scaled by how busy it is (now and then a small burst), and once in a while an event.
    pub fn tick(&mut self, channels: &mut [Channel]) {
        self.clock_ms += 350;
        let now = self.clock_ms;
        // the virtual tabs (whispers, the mod log) hold what the app puts in them, never chat: the
        // rooms are counted over the real channels alone, and the test scene's extra tabs stay quiet
        for (i, ch) in channels
            .iter_mut()
            .filter(|c| !c.kind.is_special())
            .enumerate()
        {
            ch.cool(now);
            let Some(room) = ROOMS.get(i) else { continue };
            let burst = if self.rng.unit() < 0.03 { 3.0 } else { 1.0 };
            let mut budget = room.activity * burst;
            if self.rng.unit() < 0.006 {
                let p = ch.platform;
                let m = mockchat::event(&mut self.rng, p, false);
                ch.record(m, now);
            }
            while budget > 0.0 {
                if self.rng.unit() < budget.min(1.0) {
                    let m = if self.rng.unit() < 0.03 {
                        mockchat::to_viewer(&mut self.rng, ch)
                    } else {
                        mockchat::line(&mut self.rng, room, None, ch)
                    };
                    ch.record(m, now);
                }
                budget -= 1.0;
            }
        }
    }
}

fn emote(name: &str, url: &str, animated: bool, provider: &str) -> crate::emote::Emote {
    crate::emote::Emote {
        name: name.to_string(),
        url: url.to_string(),
        provider: provider.to_string(),
        id: String::new(),
        animated,
        zero_width: false,
        global: false,
        kind: Default::default(),
        season: None,
        pop: 0,
        real: None,
    }
}

/// the pictures a `--mock` run draws: ten small ones the app makes itself (`hsSmile`, `hsFire`, …),
/// three of them moving. the urls are `mock:` and never leave the machine (the image loader answers
/// them itself).
pub fn emotes() -> Vec<crate::emote::Emote> {
    mockchat::EMOTES
        .iter()
        .map(|(name, animated)| emote(name, &format!("mock:{name}"), *animated, "heatsync"))
        .collect()
}

/// the test scene's set: the demo's, and palette squares, a 3:1 wide one, one with two frames and a 3:1
/// zero-width overlay (`MockBand`, a frame with the middle left clear) to stack on a narrow base.
pub fn scene_emotes() -> Vec<crate::emote::Emote> {
    let mut all = emotes();
    all.extend(
        [
            ("MockSquare", "mock:sq:1", false),
            ("MockWide", "mock:wide", false),
            ("MockSpin", "mock:spin", true),
            ("MockBlue", "mock:sq:3", false),
        ]
        .into_iter()
        .map(|(name, url, animated)| emote(name, url, animated, "mock")),
    );
    all.push(crate::emote::Emote {
        zero_width: true,
        ..emote("MockBand", "mock:band", false, "mock")
    });
    all
}

/// the people and word rules a `--mock` run starts with, in the desktop's `filters` format: one muted
/// person, a word rule of every colour and one that hides.
pub fn people_text() -> String {
    let colours = [
        ("#ff0000", "ruleRed"),
        ("#00ff00", "ruleGreen"),
        ("#ffff00", "ruleYellow"),
        ("#8888ff", "ruleBlue"),
        ("#ff00ff", "ruleMagenta"),
        ("#00ffff", "ruleCyan"),
        ("#ffffff", "ruleWhite"),
    ];
    let mut rules: Vec<String> = colours
        .iter()
        .enumerate()
        .map(|(i, (hex, word))| {
            format!(
                r#"{{"id":"m{i}","enabled":true,"scope":"all","action":"highlight","color":"{hex}","match":{{"type":"keyword","value":"{word}"}}}}"#
            )
        })
        .collect();
    rules.push(
        r#"{"id":"h","enabled":true,"scope":"all","action":"hide","match":{"type":"keyword","value":"hideme"}}"#
            .to_string(),
    );
    format!("mute twitch:mutedguy -\nrules [{}]\n", rules.join(","))
}

/// the demo's live channels: the first room is live (its twitch and kick legs), the others are not.
pub fn live() -> Vec<(Platform, String)> {
    let room = &ROOMS[0];
    room.legs
        .iter()
        .filter(|(p, _)| *p != Platform::Youtube)
        .map(|(p, _)| (*p, room.name.to_string()))
        .collect()
}

/// the demo's predictions by twitch channel, each opened just now (`now` is unix seconds): one
/// taking bets, one locked, one that just closed with a winner, one refunded.
pub fn predictions(now: i64) -> Vec<(String, crate::pred::Pred)> {
    use crate::pred::{Outcome, Pred, State};
    let mk = |state, won: Option<usize>, ended: i64| Pred {
        id: "mock".into(),
        title: "will the next round be clean?".into(),
        state,
        opened: now,
        ended,
        window: 1800,
        outcomes: [("yes", 6200), ("no", 3800)]
            .iter()
            .enumerate()
            .map(|(i, (t, p))| Outcome {
                title: (*t).into(),
                points: *p,
                won: won == Some(i),
            })
            .collect(),
    };
    vec![
        ("nightshift".into(), mk(State::Active, None, 0)),
        ("emberfall".into(), mk(State::Locked, None, 0)),
        ("mossgrove".into(), mk(State::Resolved, Some(0), now)),
        ("scene".into(), mk(State::Canceled, None, now)),
    ]
}

/// the mod log tab's demo rows, oldest first: every kind an action takes, in a twitch and a kick room.
pub fn modlog(now: i64) -> Vec<crate::modlog::Act> {
    let act = |ago: i64, platform, channel: &str, who: &str, label: String| crate::modlog::Act {
        at: now - ago,
        platform,
        channel: channel.into(),
        who: who.into(),
        kind: if label == crate::i18n::tr("proto.deleted") {
            crate::modlog::Kind::Delete
        } else if label == crate::i18n::tr("proto.banned") {
            crate::modlog::Kind::Ban
        } else if label == crate::i18n::tr("proto.chat_cleared") {
            crate::modlog::Kind::Clear
        } else {
            crate::modlog::Kind::Timeout
        },
        label,
        by: String::new(),
    };
    let (tw, kk) = (Platform::Twitch, Platform::Kick);
    vec![
        act(
            900,
            tw,
            "pixelpond",
            "troll3",
            crate::i18n::tr("proto.banned").into(),
        ),
        act(
            600,
            kk,
            "scene",
            "kicker",
            crate::i18n::trf("proto.timed_out", &[("dur", "10m")]),
        ),
        act(
            420,
            tw,
            "pixelpond",
            "troll1",
            crate::i18n::trf("proto.timed_out", &[("dur", "1m")]),
        ),
        act(
            300,
            tw,
            "pixelpond",
            "spammer",
            crate::i18n::tr("proto.deleted").into(),
        ),
        act(
            120,
            kk,
            "scene",
            "kicker",
            crate::i18n::tr("proto.banned").into(),
        ),
        act(
            30,
            tw,
            "pixelpond",
            "",
            crate::i18n::tr("proto.chat_cleared").into(),
        ),
    ]
}

/// three more tabs for `--mock scene`, the test fixture a stranger never sees: `scene` (a twitch + kick
/// merged tab holding every kind of row the terminal can draw: pictures, a thread, a folded run of
/// timeouts, a muted line, a highlighted line, a line of every word-rule colour), a room with wide
/// names and lines, and a youtube channel that is not live.
pub fn scene(channels: &mut Vec<Channel>) {
    use crate::{Note, NoteKind as K};
    let mut sc = Channel::new("scene", Platform::Twitch, 200);
    sc.extra.push((Platform::Kick, "scene".to_string()));
    let tw = |u: &str, t: &str| plain(Platform::Twitch, u, t);
    let kk = |u: &str, t: &str| plain(Platform::Kick, u, t);
    let mut root = tw("asker", "does anyone know the song");
    root.id = Some("t1".into());
    let mut mid = tw("helper", "it is the one from the intro");
    mid.id = Some("t2".into());
    mid.reply_to = Some("asker".into());
    mid.extra.reply_text = "does anyone know the song".into();
    mid.extra.parent = "t1".into();
    mid.extra.root = "t1".into();
    let mut last = kk("asker", "thank you");
    last.id = Some("t3".into());
    last.reply_to = Some("helper".into());
    last.extra.reply_text = "it is the one from the intro".into();
    last.extra.parent = "t2".into();
    last.extra.root = "t1".into();
    let mut hl = tw("highlighter", "a highlighted line");
    hl.extra.highlight = true;
    // two copies out of a shared chat: one whose room the server has named, one still asking
    let mut shared = tw("guest", "a line from the other channel of a shared chat");
    shared.extra.shared = "900000000000000010".into();
    crate::sharedroom::named("900000000000000010", "otherchan");
    let mut asking = tw("guest", "and one from a room still being asked");
    asking.extra.shared = "900000000000000011".into();
    // a line of yours automod is holding for a mod (stamped now: an hour on, it would read denied)
    let mut held = tw("you", "this line is held by automod");
    held.extra.send = Some(crate::SendMark::Held);
    held.extra.ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let mut out = vec![
        tw("emoter", "MockSquare"),
        tw(
            "emoter",
            "a square then a wide MockSquare MockWide and a MockSpin",
        ),
        kk("emoter", "MockSpin"),
        root,
        mid,
        last,
        hl,
        tw("mutedguy", "this line is muted so the words are gone"),
        tw("ruler", "ruleRed"),
        tw("ruler", "ruleGreen"),
        tw("ruler", "ruleYellow"),
        tw("ruler", "ruleBlue"),
        tw("ruler", "ruleMagenta"),
        tw("ruler", "ruleCyan"),
        tw("ruler", "ruleWhite"),
        tw("ruler", "hideme this line is hidden by a word rule"),
        kk("kicker", "a line from the kick side of the tab"),
        shared,
        asking,
        held,
    ];
    for (who, secs) in [
        ("troll1", Some(600)),
        ("troll2", Some(60)),
        ("troll3", None),
    ] {
        let label = match secs {
            Some(s) => format!("timed out for {s}s"),
            None => "banned".to_string(),
        };
        let mut m = tw(who, "");
        m.note = Some(Note {
            kind: K::Mod,
            what: label.clone(),
        });
        m.extra.run = Some(Box::new(crate::runs::Run::new(
            who,
            &format!("{who} {label}"),
            secs.is_none(),
        )));
        out.push(m);
    }
    out.push(tw("emoter", "after the run MockBlue"));
    for m in out {
        if m.extra.run.is_some() {
            sc.system(m); // a timeout folds into the one above it
        } else {
            sc.record(m, 1);
        }
    }
    channels.push(sc);

    // a room with a wide name and wide lines: cjk, emoji (zwj, skin tone, flag), combining marks, rtl
    let mut wide = Channel::new("配信者のへや", Platform::Twitch, 200);
    for (who, text) in [
        ("日本語ユーザー", "こんにちは世界 これは全角の行です"),
        ("emoji", "👨‍👩‍👧‍👦 👍🏽 🇯🇵 🏳️‍🌈 done"),
        ("marks", "e\u{301} cafe\u{301} ñ a\u{308}"),
        ("rtl", "مرحبا بالعالم שלום"),
    ] {
        wide.record(plain(Platform::Twitch, who, text), 1);
    }
    channels.push(wide);

    // overlay emotes: on an emote, on an emoji, an emoji alone, and a name with the 0 convention
    let mut over = Channel::new("overlays", Platform::Twitch, 200);
    for (who, text) in [
        ("emote", "MockSquare MockBand"),
        (
            "emoji",
            "deliver us to the promised land MockSquare \u{1F3DC}\u{FE0F} MockBand MockBand0",
        ),
        ("alone", "a lone \u{1F3DC}\u{FE0F} in a line"),
    ] {
        over.record(plain(Platform::Twitch, who, text), 1);
    }
    channels.push(over);

    let mut yt = Channel::new("@quietlofi", Platform::Youtube, 200);
    let mut off = plain(Platform::Youtube, "", "");
    off.note = Some(Note {
        kind: K::Quiet,
        what: format!("{} (@quietlofi)", crate::i18n::tr("proto.yt_not_live")),
    });
    yt.record(off, 1);
    channels.push(yt);
}
