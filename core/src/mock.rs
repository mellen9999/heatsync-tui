//! deterministic mock feed — proves the aesthetic before the relay WS exists.
//! no rand crate, no real clock: a seeded xorshift + a synthetic ms clock
//! advanced each tick. heat emerges from the same decaying-counter model the
//! live feed uses, so the mock and the real thing behave identically.

use crate::{Channel, Message, Platform};

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }
    fn pick<'a, T>(&mut self, xs: &'a [T]) -> &'a T {
        &xs[self.below(xs.len() as u64) as usize]
    }
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
}

const USERS: &[&str] = &[
    "forsen",
    "nymn",
    "pajlada",
    "supibot",
    "mel",
    "kkona",
    "wide",
    "peeposit",
    "gigachad",
    "monkas",
    "widepeepo",
    "hasanabi",
    "vedal",
    "neuro",
    "anon",
];

const WORDS: &[&str] = &[
    "GAMBA",
    "OMEGALUL",
    "Sadge",
    "PepeLaugh",
    "gigachad moment",
    "actual clip",
    "no way",
    "chat is this real",
    "COPIUM",
    "based",
    "ratio",
    "Nerd",
    "KEKW",
    "this is peak",
    "mods asleep",
    "PogU",
    "sptvJAM",
    "Aware",
    // modifier / overlay grammar, for any demo set that carries these names
    "Kappa RainTime w!",
    "KEKW ffzW ffzRainbow",
    "w!h!ffzX KEKW",
    "GAMBA notL ffzSpin",
    "c!#0f0 PogU ffzBounce",
    // the mock's own pictures (see `emotes`), so chat shows emote rows too
    "MockSquare",
    "MockWide",
    "MockSpin",
];

/// per-channel baseline messages/tick — spreads channels across the ramp.
struct Seed {
    name: &'static str,
    platform: Platform,
    activity: f64,
}

const SEEDS: &[Seed] = &[
    Seed {
        name: "xqc",
        platform: Platform::Twitch,
        activity: 7.0,
    },
    Seed {
        name: "forsen",
        platform: Platform::Twitch,
        activity: 2.5,
    },
    Seed {
        name: "hasanabi",
        platform: Platform::Twitch,
        activity: 1.0,
    },
    Seed {
        name: "trainwreckstv",
        platform: Platform::Kick,
        activity: 11.0,
    },
    Seed {
        name: "adin",
        platform: Platform::Kick,
        activity: 0.4,
    },
];

/// the demo channel set — same shape the live feed produces.
pub fn channels() -> Vec<Channel> {
    SEEDS
        .iter()
        .map(|s| Channel::new(s.name, s.platform, 200))
        .collect()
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
    activity: Vec<f64>,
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
            clock_ms: 1,
            activity: SEEDS.iter().map(|s| s.activity).collect(),
        }
    }

    /// one 350ms tick: advance the clock, cool every channel, then emit a
    /// poisson-ish burst per channel scaled by its activity (rare 6× spikes).
    pub fn tick(&mut self, channels: &mut [Channel]) {
        self.clock_ms += 350;
        let now = self.clock_ms;
        // the virtual tabs (whispers, the mod log) hold what the app puts in them, never chat: the
        // seeds are counted over the real channels alone
        for (i, ch) in channels
            .iter_mut()
            .filter(|c| !c.kind.is_special())
            .enumerate()
        {
            ch.cool(now);
            let spike = self.rng.unit() < 0.03;
            let mult = if spike { 6.0 } else { 1.0 };
            let mut budget = self.activity.get(i).copied().unwrap_or(0.0) * mult;
            // rare inline events so the offline feed exercises note rendering.
            if i < SEEDS.len() && self.rng.unit() < 0.008 {
                let user = self.rng.pick(USERS).to_string();
                let (kind, what, text) = match (self.rng.unit() * 8.0) as u32 {
                    0 => (
                        crate::NoteKind::Sub,
                        "subscribed at Tier 1. They've subscribed for 14 months!",
                        "still here Pog",
                    ),
                    1 => (crate::NoteKind::Gift, "is gifting 5 Tier 1 Subs!", ""),
                    2 => (crate::NoteKind::Raid, "12 raiders have joined!", ""),
                    3 => (crate::NoteKind::Redeem, "redeemed Hydrate (500)", ""),
                    4 => (crate::NoteKind::Live, "went live — Just Chatting", ""),
                    5 => (crate::NoteKind::Category, "switched to Elden Ring", ""),
                    6 => (crate::NoteKind::Offline, "went offline", ""),
                    _ => (crate::NoteKind::Cheer, "cheered 100 bits", "gg"),
                };
                ch.record(
                    Message {
                        platform: ch.platform,
                        user: match kind {
                            crate::NoteKind::Raid => String::new(),
                            // stream rows name the streamer, like the live feed's
                            crate::NoteKind::Live
                            | crate::NoteKind::Category
                            | crate::NoteKind::Offline => ch.name.to_lowercase(),
                            _ => user,
                        },
                        text: text.to_string(),
                        color: None,
                        badges: Vec::new(),
                        id: None,
                        gone: None,
                        reply_to: None,
                        note: Some(crate::Note {
                            kind,
                            what: what.to_string(),
                        }),
                        extra: Default::default(),
                        emotes: None,
                        tags: Vec::new(),
                        heat: 0.0,
                        uid: None,
                    },
                    now,
                );
                if matches!(
                    kind,
                    crate::NoteKind::Live | crate::NoteKind::Category | crate::NoteKind::Offline
                ) {
                    ch.flag_event();
                }
            }
            while budget > 0.0 {
                if self.rng.unit() < budget.min(1.0) {
                    let user = self.rng.pick(USERS).to_string();
                    let text = self.rng.pick(WORDS).to_string();
                    // sprinkle role badges so the offline feed exercises the
                    // same chrome the live one does.
                    let badges = match self.rng.unit() {
                        r if r < 0.03 => vec![crate::Badge::new(crate::BadgeKind::Moderator)],
                        r if r < 0.05 => vec![crate::Badge::new(crate::BadgeKind::Vip)],
                        r if r < 0.12 => vec![crate::Badge::new(crate::BadgeKind::Subscriber)],
                        _ => Vec::new(),
                    };
                    // a few replies, /me lines and first messages so the demo
                    // shows the richer chrome too.
                    let roll = self.rng.unit();
                    let reply_to = (roll < 0.04).then(|| self.rng.pick(USERS).to_string());
                    let extra = crate::Extra {
                        reply_text: reply_to
                            .as_ref()
                            .map(|_| "wait is that actually true".to_string())
                            .unwrap_or_default(),
                        action: (0.04..0.06).contains(&roll),
                        first: (0.06..0.07).contains(&roll),
                        ..Default::default()
                    };
                    ch.record(
                        Message {
                            platform: ch.platform,
                            user,
                            text,
                            color: None,
                            badges,
                            id: None,
                            gone: None,
                            reply_to,
                            note: None,
                            extra,
                            emotes: None,
                            tags: Vec::new(),
                            heat: 0.0,
                            uid: None,
                        },
                        now,
                    );
                }
                budget -= 1.0;
            }
        }
    }
}

fn plain(platform: Platform, user: &str, text: &str) -> Message {
    Message {
        platform,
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
    }
}

/// the pictures a `--mock` run draws: palette squares, one 3:1 wide, one with two frames. the urls
/// are `mock:` and never leave the machine (the image loader answers them itself).
pub fn emotes() -> Vec<crate::emote::Emote> {
    [
        ("MockSquare", "mock:sq:1", false),
        ("MockWide", "mock:wide", false),
        ("MockSpin", "mock:spin", true),
        ("MockBlue", "mock:sq:3", false),
    ]
    .into_iter()
    .map(|(name, url, animated)| crate::emote::Emote {
        name: name.to_string(),
        url: url.to_string(),
        provider: "mock".to_string(),
        id: String::new(),
        animated,
        zero_width: false,
        global: false,
        kind: Default::default(),
        season: None,
    })
    .collect()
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

/// two more tabs after the demo set: `scene` (a twitch + kick merged tab holding every kind of row the
/// terminal can draw: pictures, a thread, a folded run of timeouts, a muted line, a highlighted line,
/// a line of every word-rule colour) and a youtube channel that is not live.
/// the demo's predictions by twitch channel, each opened just now (`now` is unix seconds): one
/// taking bets, one locked, one that just closed with a winner, one refunded.
pub fn predictions(now: i64) -> Vec<(String, crate::pred::Pred)> {
    use crate::pred::{Outcome, Pred, State};
    let mk = |state, won: Option<usize>, ended: i64| Pred {
        id: "mock".into(),
        title: "will he clutch the next round?".into(),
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
        ("xqc".into(), mk(State::Active, None, 0)),
        ("forsen".into(), mk(State::Locked, None, 0)),
        ("hasanabi".into(), mk(State::Resolved, Some(0), now)),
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
        label,
    };
    let (tw, kk) = (Platform::Twitch, Platform::Kick);
    vec![
        act(
            900,
            tw,
            "xqc",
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
            "xqc",
            "troll1",
            crate::i18n::trf("proto.timed_out", &[("dur", "1m")]),
        ),
        act(
            300,
            tw,
            "xqc",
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
            "xqc",
            "",
            crate::i18n::tr("proto.chat_cleared").into(),
        ),
    ]
}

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

    let mut yt = Channel::new("@lofigirl", Platform::Youtube, 200);
    let mut off = plain(Platform::Youtube, "", "");
    off.note = Some(Note {
        kind: K::Offline,
        what: crate::i18n::tr("proto.yt_not_live").to_string(),
    });
    yt.record(off, 1);
    channels.push(yt);
}
