//! every chat line, name and address is hostile: text built from multi-byte, joined, folded and
//! control characters, and twitch emote tags whose spans point anywhere, is read or refused by every
//! core text reader, never a panic.

use heatsync_core::{
    blockid, chain, chanurl, complete, dupe, emote, iso, law, layout, links, mention, namebook,
    namecolor, people, proto, sanitize, slash, tablegs, ytname,
};

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n.max(1) as u64) as usize
    }
}

const PIECES: [&str; 44] = [
    "a",
    "Kappa",
    "xqc",
    "é",
    "𝕏",
    "👍🏽",
    "👨‍👩‍👧",
    "\u{200d}",
    "\u{301}",
    "\u{e0001}",
    "\u{feff}",
    "\u{202e}",
    "\u{1b}[31m",
    "\u{0}",
    "\r",
    ":",
    "::",
    " ",
    "\t",
    "\n",
    "\u{3000}",
    "\u{a0}",
    "İ",
    "ß",
    "ﬃ",
    "Σ",
    "\u{10ffff}",
    "@",
    "#",
    "/",
    "-",
    ",",
    "0",
    "9",
    "18446744073709551616",
    "https://",
    "twitch.tv/",
    "kick.com/",
    "youtube.com/@",
    "UC",
    ".",
    "?",
    "\u{e0000}",
    "\u{1d}",
];

fn text(r: &mut Rng) -> String {
    let n = r.below(24);
    let mut s = String::new();
    for _ in 0..n {
        s.push_str(PIECES[r.below(PIECES.len())]);
    }
    if r.below(50) == 0 {
        s = s.repeat(200);
    }
    s
}

/// a twitch `emotes` tag: `id:start-end,start-end/id:..`, with spans near, past and across the
/// line, and garbage where a number belongs.
fn tag(r: &mut Rng, len: usize) -> String {
    let mut s = String::new();
    for i in 0..r.below(4) {
        if i > 0 {
            s.push('/');
        }
        s.push_str(["25", "emotesv2_x", "", ":"][r.below(4)]);
        s.push(':');
        for j in 0..1 + r.below(3) {
            if j > 0 {
                s.push(',');
            }
            let num = |r: &mut Rng| match r.below(5) {
                0 => "-1".to_string(),
                1 => "99999999999999999999".to_string(),
                2 => text(r),
                _ => r.below(len + 4).to_string(),
            };
            let (a, b) = (num(r), num(r));
            s.push_str(&format!("{a}-{b}"));
        }
    }
    s
}

#[test]
fn a_hostile_text_is_read_or_refused_never_a_panic() {
    let rounds: usize = std::env::var("TEXT_FUZZ_ROUNDS")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(20000);
    let mut r = Rng(0x2545_f491_4f6c_dd1d);
    for _ in 0..rounds {
        let (a, b) = (text(&mut r), text(&mut r));
        let t = tag(&mut r, a.chars().count());
        let cursor = r.below(a.len() + 4);
        let caught = std::panic::catch_unwind(|| {
            let _ = emote::twitch_native(&t, &a);
            let _ = emote::kick_native(&a);
            let _ = emote::picture_of(&a);
            let _ = emote::modifier(&a);
            let _ = emote::split_key(&a);
            let _ = emote::twitch_ref(&a, &b);
            let _ = links::find(&a);
            let _ = namebook::names(&a);
            let _ = dupe::strip_wire(&a);
            let _ = dupe::strip_marks(&a);
            let _ = dupe::parse_ticket_id(&a);
            let _ = sanitize::clean(&a);
            let _ = chanurl::channel(&a);
            let _ = mention::whole_word(&a, &b);
            let _ = iso::parse(&a);
            let _ = proto::hex_color(&a);
            let _ = namecolor::parse_hex(&a);
            let _ = people::login(&a);
            let _ = people::parts(&a);
            let _ = people::split(&a);
            let _ = people::span(&a);
            let _ = ytname::name(&a);
            let _ = ytname::kind(&a);
            let _ = ytname::video_id(&a);
            let _ = ytname::channel_id(&a);
            let _ = blockid::all_forms(&a);
            let _ = complete::colon_word(&a, cursor);
            let _ = slash::parse(&a);
            let _ = layout::parse(&a);
            let _ = law::match_bucket(&a, &b);
            let _ = law::cmp_cp(&a, &b);
            let _ = tablegs::yt_key(&a);
            let _ = chain::clean_id(&a);
        });
        assert!(
            caught.is_ok(),
            "this text panics a reader: {a:?} / {b:?} / tag {t:?} / cursor {cursor}"
        );
    }
}
