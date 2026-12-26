//! every chat line is hostile: lines whose names, words, colors, badges, replies and emote tags are
//! built from multi-byte, joined, folded and control characters land in their tabs, are taken down,
//! and the whole screen draws them at many sizes without a panic and without one cell holding a
//! character `sanitize::clean` would have removed.

use heatsync_core::proto::{self, Event};
use heatsync_core::sanitize::clean;
use ratatui::backend::TestBackend;
use ratatui::Terminal;
use serde_json::json;

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n.max(1) as u64) as usize
    }
}

const PIECES: [&str; 40] = [
    "a",
    "Kappa",
    "x_7",
    "me_own",
    "é",
    "𝕏",
    "👍🏽",
    "👨‍👩‍👧",
    "\u{200d}",
    "\u{301}",
    "\u{e0001}",
    "\u{feff}",
    "\u{202e}",
    "\u{2066}",
    "\u{1b}[31m",
    "\u{1b}]52;c;aGk=\u{7}",
    "\u{9b}2J",
    "\u{85}",
    "\u{0}",
    "\r\n",
    "\t",
    "\u{2028}",
    ":",
    " ",
    "\u{3000}",
    "İ",
    "ß",
    "Σ",
    "\u{10ffff}",
    "@",
    "#",
    "/",
    "-",
    ",",
    "9",
    "https://x.y/a",
    "#ff0000",
    "subscriber/12",
    "日本語",
    "\u{1d}",
];

fn text(r: &mut Rng) -> String {
    let mut s: String = (0..r.below(16))
        .map(|_| PIECES[r.below(PIECES.len())])
        .collect();
    if r.below(40) == 0 {
        s = s.repeat(60);
    }
    s
}

/// a twitch `emotes` tag whose spans fall inside, across and past the line.
fn tag(r: &mut Rng, len: usize) -> String {
    (0..r.below(3))
        .map(|_| {
            let (a, b) = (r.below(len + 3), r.below(len + 3));
            format!("{}:{a}-{b}", ["25", "emotesv2_x", "?"][r.below(3)])
        })
        .collect::<Vec<_>>()
        .join("/")
}

fn frame(r: &mut Rng, i: usize) -> String {
    let (who, words) = (text(r), text(r));
    let f = match r.below(6) {
        0 | 1 => json!({"type": "irc:message", "channel": "x_7", "message": {
            "username": who, "displayName": text(r), "content": words, "id": format!("t{i}"),
            "color": text(r), "badges": text(r), "emotes": tag(r, words.chars().count()),
            "replyTo": {"username": text(r), "content": text(r), "messageId": format!("t{}", r.below(i + 1))}}}),
        2 => json!({"type": "kick-chat-message", "data": {
            "channel": "ex_p5", "username": who, "content": words, "id": format!("k{i}"),
            "color": text(r)}}),
        3 => json!({"type": "irc:message", "channel": "x_7", "message": {
            "type": "usernotice", "subType": (["resub", "subgift", "raid", "announcement"][r.below(4)]),
            "username": who, "systemMessage": words, "content": text(r), "id": format!("n{i}")}}),
        4 => json!({"type": (["stream:raid", "stream:update", "stream:redeem"][r.below(3)]),
            "platform": "twitch", "channel": "x_7", "from": who, "title": words,
            "user": text(r), "reward": text(r), "category": text(r)}),
        _ => json!({"type": "irc:message", "channel": "x_7", "message": {
            "type": "clearmsg", "targetMsgId": format!("t{}", r.below(i + 1)), "login": who}}),
    };
    f.to_string()
}

#[test]
fn hostile_lines_land_and_draw_clean_at_every_size() {
    let rounds: usize = std::env::var("HOSTILE_ROUNDS")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(400);
    let mut r = Rng(0x5851_f42d_4c95_7f2d);
    let mut a = crate::special::tests::app();
    let mut landed = 0;
    for i in 0..rounds {
        let now = i as u64;
        match proto::parse(&frame(&mut r, i)) {
            Event::Chat(l) => {
                landed += 1;
                for l in crate::feed::route(&mut a, l, now) {
                    crate::feed::deliver(&mut a, l, now);
                }
            }
            Event::Delete { line, del } => {
                if let Some(l) = line {
                    crate::feed::deliver(&mut a, l, now);
                }
                a.channels
                    .iter_mut()
                    .filter(|c| c.matches(del.platform, &del.channel))
                    .for_each(|c| {
                        c.apply(&del);
                    });
            }
            _ => {}
        }
        if i % 8 != 0 {
            continue;
        }
        a.focus = r.below(a.channels.len());
        for (w, h) in [(1, 1), (9, 3), (24, 8), (80, 24), (200, 50)] {
            let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
            t.draw(|f| crate::draw::ui(f, &a)).unwrap();
            for cell in t.backend().buffer().content() {
                let s = cell.symbol();
                assert_eq!(clean(s), s, "a cell holds what clean removes, at {w}x{h}");
            }
        }
    }
    assert!(landed > rounds / 2, "most frames are lines: {landed}");
}

/// emoji a stranger can send, at their worst: on the bare console each one is a picture lookup,
/// so none may panic, hang, or grow what the console tier holds without bound.
#[cfg(target_os = "linux")]
#[test]
fn hostile_emoji_draw_on_the_console_tier_without_a_panic_a_hang_or_a_flood() {
    use crate::emote::fb::FbEmotes;
    use crate::emote::fbdev::MemDev;
    use crate::emote::fbpack::{test_format, Format};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    let wall: String = (0..500)
        .map(|i| char::from_u32(0x1F300 + i).unwrap())
        .collect();
    let chain = ["\u{1F468}"; 40].join("\u{200D}");
    let lines = [
        wall.clone(),
        wall.chars().map(|c| format!("{c} ")).collect(),
        chain.clone(),
        format!("{chain} {chain}x{chain}"),
        "\u{200D}\u{200D} \u{FE0F}\u{FE0F} a\u{200D}b \u{FE0F}x".into(),
        "\u{1FAFF}\u{1FAFE} \u{10FFFF} \u{E0020}\u{E007F}".into(),
        "🇯🇵🇺 🇯 🇯🇵🇯🇵🇯".into(),
        "1\u{FE0F} #\u{20E3} *\u{FE0F}\u{20E3}\u{20E3}".into(),
        "👍🏽🏽🏽 🏽 🌇\u{1F3FB}".into(),
        "🌇".repeat(2000),
    ];
    let fmt = Format {
        xres: 1600,
        yres: 800,
        line_len: 1600 * 4,
        ..test_format(4)
    };
    let dev = Arc::new(MemDev::new(fmt.line_len * fmt.yres));
    let mut a = crate::special::tests::app();
    a.fb = Some(FbEmotes::test(dev, fmt, 8, 16));
    let started = Instant::now();
    for (i, text) in lines.iter().enumerate() {
        let f = json!({"type": "irc:message", "channel": "x_7", "message": {
            "username": "x", "displayName": "x", "content": text, "id": format!("e{i}")}});
        if let Event::Chat(l) = proto::parse(&f.to_string()) {
            for l in crate::feed::route(&mut a, l, i as u64) {
                crate::feed::deliver(&mut a, l, i as u64);
            }
        }
    }
    for round in 0..40 {
        if let Some(fb) = a.fb.as_mut() {
            fb.pump();
            fb.tick();
        }
        let (w, h) = [(9, 3), (40, 12), (200, 50)][round % 3];
        let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
        t.draw(|f| {
            crate::draw::ui(f, &a);
            crate::conemoji::stand_in(f.buffer_mut());
            if let Some(fb) = &a.fb {
                fb.seal(f.buffer_mut());
            }
        })
        .unwrap();
        for cell in t.backend().buffer().content() {
            let s = cell.symbol();
            assert_eq!(clean(s), s);
            assert!(
                heatsync_core::emoji::cluster(s).is_none(),
                "an emoji reached the console as text: {s:?}"
            );
        }
        if let Some(fb) = &a.fb {
            fb.paint();
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        started.elapsed() < Duration::from_secs(20),
        "{:?}",
        started.elapsed()
    );
    // what is held is what the screens showed, never one entry per character typed
    let held = a.fb.as_ref().map_or(0, |f| f.test_cached());
    assert!((1..2000).contains(&held), "{held}");
}
