//! what the offline demo (`--mock`) talks about: three invented rooms, a pool of invented handles
//! and everyday friendly lines, a few of them with the demo's own emotes (see `mock::emotes`). no
//! real streamer, channel or person is named anywhere in here.

use crate::{Badge, BadgeKind, Channel, Extra, Message, Note, NoteKind, Platform};

/// who the viewer is in the demo: the name `@` mentions use, and the name a typed line wears.
pub const VIEWER: &str = "guest";

/// the demo emotes: name, whether it moves.
pub(crate) const EMOTES: [(&str, bool); 10] = [
    ("hsSmile", false),
    ("hsLol", false),
    ("hsHeart", false),
    ("hsFire", true),
    ("hsWave", true),
    ("hsYes", false),
    ("hsCat", false),
    ("hsGG", false),
    ("hsCry", false),
    ("hsParty", true),
];

pub(crate) struct Rng(pub u64);
impl Rng {
    pub(crate) fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    pub(crate) fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }
    pub(crate) fn pick<'a, T>(&mut self, xs: &'a [T]) -> &'a T {
        &xs[self.below(xs.len() as u64) as usize]
    }
    pub(crate) fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// one demo room: where it is, how busy, what is said there besides the common lines.
pub(crate) struct Room {
    pub name: &'static str,
    /// the sources of the tab and how often each speaks; the first leads the tab
    pub legs: &'static [(Platform, u32)],
    /// chat lines per 350ms tick
    pub activity: f64,
    pub own: &'static [&'static str],
}

pub(crate) const ROOMS: [Room; 3] = [
    Room {
        name: "pixelpond",
        legs: &[
            (Platform::Twitch, 6),
            (Platform::Kick, 3),
            (Platform::Youtube, 2),
        ],
        activity: 0.7,
        own: &[
            "the ducks are back hsLol",
            "that lily pad is perfect",
            "new brush pack when?",
            "ok the sky colours hsFire",
            "how many layers is this one",
            "tiny frog is so cute hsCat",
            "can you do the sunset one again",
            "i love how the water ripples",
            "painted pond gang hsWave",
            "that shade of green though",
            "zoom in on the reeds please",
            "the dragonfly is my favourite",
            "this would make a great wallpaper",
            "first time seeing a pond get this much love hsHeart",
            "the reflections are unreal",
            "okay but the moss texture hsFire",
            "tiny fish in the corner hsSmile",
            "that cloud shape is so good",
            "can you show the palette?",
            "pond at golden hour is my favourite",
        ],
    },
    Room {
        name: "nightshift",
        legs: &[(Platform::Twitch, 1)],
        activity: 0.35,
        own: &[
            "3am gang checking in hsWave",
            "the lo-fi is so good tonight",
            "tests are green hsParty",
            "bug or feature? feature hsLol",
            "ship it hsFire",
            "coffee number four hsCry",
            "that refactor was so clean",
            "this playlist should never end",
            "rubber duck says it's fine",
            "who else is still up",
            "the commit message hsLol",
            "i'm just here for the vibes",
            "night owls unite",
            "that one-liner is beautiful",
            "the terminal theme is so clean",
            "merge conflict speedrun hsLol",
            "deploy day vibes hsParty",
            "rest day for the linter hsYes",
            "this keyboard sound is so satisfying",
            "tabs or spaces? spaces hsSmile",
        ],
    },
    Room {
        name: "kettle",
        legs: &[(Platform::Kick, 1)],
        activity: 0.25,
        own: &[
            "that tea looks amazing",
            "how long does it steep?",
            "the steam is so pretty hsHeart",
            "kettle sounds are the best sounds",
            "cozy rainy day stream hsCat",
            "what blend is that",
            "adding honey changes everything",
            "ok i'm making a cup too",
            "morning tea club hsWave",
            "the mug is so cute",
            "proper teapot hsYes",
            "this is my wind-down stream",
            "a pinch of salt in the cookie dough hsYes",
            "jasmine is the best one hsHeart",
            "that mug is going straight on my wishlist",
            "oh the crackle of the tea leaves",
            "lemon slice gang hsSmile",
            "is that a new teapot?",
        ],
    },
];

const COMMON: &[&str] = &[
    "hello from the couch hsWave",
    "that was so smooth hsYes",
    "hsLol i cannot",
    "gg hsGG",
    "the music is perfect tonight",
    "first time here, love the vibe hsHeart",
    "brb getting a snack",
    "wait go back, what was that",
    "snack break gang hsParty",
    "this is my favourite part",
    "hsSmile",
    "lol same",
    "you can do it hsYes",
    "ok i'm only here for the cat hsCat",
    "this is so wholesome hsCry",
    "morning everyone hsWave",
    "good luck on the next one",
    "nice save!",
    "how long have you been doing this?",
    "chat is so friendly today",
    "hsFire",
    "i learned something new today",
    "okay that was actually amazing",
    "the audio sounds great",
    "just got here, what did i miss?",
    "hsHeart",
    "can't stop smiling hsSmile",
    "happy friday everyone",
    "this stream is a hug hsHeart",
    "ok i need to try that",
    "love the little details",
    "that was really satisfying",
    "everyone here is so kind hsSmile",
    "taking notes for later",
    "lurking and loving it hsCat",
    "that made my day hsParty",
];

const REPLIES: &[&str] = &[
    "same hsLol",
    "ha yes",
    "agreed",
    "ok that's fair",
    "exactly hsYes",
    "right?? hsHeart",
    "wait really?",
    "thank you hsHeart",
    "hsLol stop",
    "i was thinking the same thing",
];

/// lines said to the viewer by name
const TO_VIEWER: &[&str] = &[
    "welcome in @guest hsWave",
    "@guest glad you made it hsHeart",
    "hey @guest, grab a seat hsSmile",
    "@guest try typing hsFire in the box",
];

const HANDLES: &[&str] = &[
    "mossbyte",
    "lanternfox",
    "tofu_tuesday",
    "quietcomet",
    "nimbus_kid",
    "pebblepunk",
    "oatmilk_ghost",
    "sleepy_sprout",
    "cobaltmoth",
    "wafflework",
    "tin_whistle",
    "marzipanmoon",
    "glimmerjay",
    "dustybun",
    "orbitnap",
    "pixelpeach",
    "softlaunch",
    "bramble_b",
    "kiwi_static",
    "muffinwatt",
    "plumdrop",
    "inkwellowl",
    "cinder_cat",
    "honeybadgerish",
    "velvetmoss",
    "tiny_lantern",
    "juniper_jam",
    "paperboat",
    "fernlight",
    "mellowbyte",
];

pub(crate) fn plain(platform: Platform, user: &str, text: &str) -> Message {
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
        extra: Extra::default(),
        emotes: None,
        tags: Vec::new(),
        heat: 0.0,
        uid: None,
    }
}

/// the platform of the next line: the room's sources, by their weights.
fn leg(rng: &mut Rng, room: &Room) -> Platform {
    let total: u64 = room.legs.iter().map(|l| u64::from(l.1)).sum();
    let mut at = rng.below(total);
    for (p, w) in room.legs {
        if at < u64::from(*w) {
            return *p;
        }
        at -= u64::from(*w);
    }
    room.legs[0].0
}

/// the demo's tabs. a room with more than one source is one merged tab.
pub(crate) fn channels() -> Vec<Channel> {
    ROOMS
        .iter()
        .map(|r| {
            let mut c = Channel::new(r.name, r.legs[0].0, 200);
            for (p, _) in &r.legs[1..] {
                let name = if *p == Platform::Youtube {
                    format!("@{}", r.name)
                } else {
                    r.name.to_string()
                };
                c.extra.push((*p, name));
            }
            c
        })
        .collect()
}

/// how far apart the lines of the opening backlog sit on the demo clock (ms), and how many there are.
const GAP_MS: u64 = 900;
pub(crate) const BACKLOG: u64 = 24;

/// where the demo clock stands once the backlog is in.
pub(crate) const CLOCK_START: u64 = 1 + GAP_MS * BACKLOG;

/// the room already talking when the demo opens, so the first screen is full and every source of a
/// merged tab has spoken. fixed: the same lines every run.
pub(crate) fn backlog(rooms: &mut [Channel]) {
    let mut rng = Rng(0xD1B54A32D192ED03);
    for (i, ch) in rooms.iter_mut().enumerate() {
        for k in 0..BACKLOG {
            let now = 1 + k * GAP_MS;
            let m = match k {
                // one of every source first, in a merged tab
                0..=2 if i == 0 => {
                    let p = ROOMS[0].legs[k as usize].0;
                    line(&mut rng, &ROOMS[i], Some(p), ch)
                }
                19 => event(&mut rng, ch.platform, i == 0),
                21 => to_viewer(&mut rng, ch),
                _ => line(&mut rng, &ROOMS[i], None, ch),
            };
            ch.record(m, now);
        }
    }
}

fn badges(rng: &mut Rng) -> Vec<Badge> {
    match rng.unit() {
        r if r < 0.04 => vec![Badge::new(BadgeKind::Moderator)],
        r if r < 0.07 => vec![Badge::new(BadgeKind::Vip)],
        r if r < 0.18 => vec![Badge::new(BadgeKind::Subscriber)],
        _ => Vec::new(),
    }
}

/// someone says something: mostly a line of the room's, sometimes a common one, now and then an
/// answer to the line above or a `/me`.
pub(crate) fn line(rng: &mut Rng, room: &Room, on: Option<Platform>, ch: &Channel) -> Message {
    let p = on.unwrap_or_else(|| leg(rng, room));
    let user = rng.pick(HANDLES);
    let mut m = plain(p, user, "");
    m.badges = badges(rng);
    let roll = rng.unit();
    let above = ch.messages.iter().rev().find(|a| {
        a.note.is_none()
            && a.extra.reply_text.is_empty()
            && a.user != *user
            && !a.text.is_empty()
            && !EMOTES.iter().any(|(e, _)| a.text.contains(e))
    });
    match above {
        Some(a) if roll < 0.1 => {
            m.text = rng.pick(REPLIES).to_string();
            m.reply_to = Some(a.user.clone());
            m.extra.reply_text = a.text.clone();
        }
        _ => {
            // never a line that is already on the screen
            for _ in 0..12 {
                m.text = if rng.unit() < 0.6 {
                    rng.pick(room.own)
                } else {
                    rng.pick(COMMON)
                }
                .to_string();
                if !ch.messages.iter().rev().take(30).any(|a| a.text == m.text) {
                    break;
                }
            }
            m.extra.action = (0.1..0.12).contains(&roll);
            m.extra.first = (0.12..0.14).contains(&roll);
        }
    }
    m
}

pub(crate) fn to_viewer(rng: &mut Rng, ch: &Channel) -> Message {
    let user = rng.pick(&HANDLES[..8]);
    let mut m = plain(
        ch.platform,
        user,
        TO_VIEWER[rng.below(TO_VIEWER.len() as u64) as usize],
    );
    m.badges = vec![Badge::new(BadgeKind::Moderator)];
    m
}

/// a sub, a raid or a redeemed reward.
pub(crate) fn event(rng: &mut Rng, p: Platform, sub: bool) -> Message {
    let user = rng.pick(HANDLES).to_string();
    let (kind, what, text, user) = match if sub { 0 } else { rng.below(3) } {
        0 => (
            NoteKind::Sub,
            "subscribed for 3 months!",
            "still here hsHeart",
            user,
        ),
        1 => (
            NoteKind::Raid,
            "9 raiders from emberfall have joined!",
            "",
            String::new(),
        ),
        _ => (NoteKind::Redeem, "redeemed Hydrate (500)", "", user),
    };
    let mut m = plain(p, &user, text);
    m.note = Some(Note {
        kind,
        what: what.to_string(),
    });
    m
}
