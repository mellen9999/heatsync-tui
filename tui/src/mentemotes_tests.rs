//! a line that pings you draws its emotes in the mentions tab exactly as its room's own tab does: the
//! room's 7tv set, a global, the line's own twitch emote and an emoji, as pictures and as the text they
//! fall back to.

use crate::app::{App, Feed};
use crate::emote::render::EmoteStore;
use crate::layout::{layout_message, EmoteMode, Look, RowPlan};
use heatsync_core::emote::{Emote, EmoteSet};
use heatsync_core::{proto, Message, Platform, TabKind};
use std::sync::mpsc::channel;
use std::time::Instant;

fn em(name: &str, provider: &str) -> Emote {
    Emote {
        name: name.into(),
        url: format!("https://cdn.test/{provider}/{name}.webp"),
        provider: provider.into(),
        id: format!("{provider}-{name}"),
        animated: false,
        zero_width: false,
        global: false,
        kind: Default::default(),
        season: None,
        pop: 0,
        real: None,
    }
}

/// a live app: the room `x_7` holds a 7tv emote, the globals one more, and `me` is `me`.
fn app() -> App {
    let mut a = crate::special::tests::app();
    a.feed = Feed::Live {
        rx: channel().1,
        start: Instant::now(),
        connected: true,
    };
    a.me = vec!["me".into()];
    a.me_twitch = vec!["me".into()];
    a.globals = EmoteSet::from_list([em("GlobalPog", "7tv-global")]);
    a.refresh.seed(
        crate::refresh::key(Platform::Twitch, "x_7"),
        &EmoteSet::from_list([em("RoomPog", "7tv")]),
        Instant::now(),
    );
    for i in 0..a.channels.len() {
        a.emotes[i] = crate::emotesync::tab_set(&a.channels[i], &a.refresh, &a.globals);
    }
    a
}

const LINE: &str = r##"{"type":"irc:message","channel":"x_7","message":{"username":"fan","content":"hey me RoomPog GlobalPog Kappa 😀 end","emotes":"25:25-29"}}"##;

fn land(a: &mut App) {
    let proto::Event::Chat(l) = proto::parse(LINE) else {
        panic!("not a chat line")
    };
    crate::feed::deliver(a, l, 1);
}

fn last(a: &App, kind: TabKind) -> (usize, &Message) {
    let i = crate::special::find(a, kind).unwrap_or(0);
    (i, a.channels[i].messages.back().expect("a line"))
}

/// one laid-out row: its text, its spans' styles, and each picture's column, width and key.
type Drawn = Vec<(String, Vec<(String, String)>, Vec<(u16, u16, String)>)>;

/// what a tab draws for a line.
fn drawn(a: &App, i: usize, m: &Message, store: &EmoteStore) -> Drawn {
    let set = crate::inline::row_set(&a.emotes[i], &a.globals, m);
    let rows: Vec<RowPlan> = layout_message(m, set, EmoteMode::Term(store), 80, &Look::default());
    rows.iter()
        .map(|r| {
            (
                r.line
                    .spans
                    .iter()
                    .map(|s| s.content.as_ref())
                    .collect::<String>(),
                r.line
                    .spans
                    .iter()
                    .skip(1)
                    .map(|s| (s.content.to_string(), format!("{:?}", s.style)))
                    .collect(),
                r.places
                    .iter()
                    .map(|p| (p.col, p.w, p.key.clone()))
                    .collect(),
            )
        })
        .collect()
}

/// every picture the line's words stand on is loaded, so a layout can place it.
fn ready(a: &App, i: usize, m: &Message) -> EmoteStore {
    let mut store = EmoteStore::test_store(8, 16);
    let set = crate::inline::row_set(&a.emotes[i], &a.globals, m);
    crate::layout::each_stack(&m.text, set, m.refs(), false, |k| {
        store.test_ready_sixel(k, &[60])
    });
    store.begin_frame();
    store
}

#[test]
fn a_ping_draws_its_emotes_in_the_mentions_tab_as_its_room_does() {
    let mut a = app();
    crate::special::add(&mut a, TabKind::Mentions);
    land(&mut a);

    let (room_i, room_m) = last(&a, TabKind::Channel);
    let (men_i, men_m) = last(&a, TabKind::Mentions);
    assert_eq!(room_m.text, men_m.text, "the same line");
    assert_eq!(men_m.extra.channel, "x_7", "the row knows its room");

    // the words resolve to the same pictures in both tabs
    let words = |i: usize, m: &Message| {
        let set = crate::inline::row_set(&a.emotes[i], &a.globals, m);
        let mut keys = Vec::new();
        crate::layout::each_stack(&m.text, set, m.refs(), false, |k| keys.push(k.to_string()));
        keys
    };
    let room_keys = words(room_i, room_m);
    assert!(
        room_keys.len() >= 3,
        "room, global and twitch emotes all resolve in the room: {room_keys:?}"
    );
    assert_eq!(
        room_keys,
        words(men_i, men_m),
        "same pictures in the mentions tab"
    );

    // as pictures: the same spans and the same placements
    let rs = ready(&a, room_i, room_m);
    let ms = ready(&a, men_i, men_m);
    let (room_rows, men_rows) = (drawn(&a, room_i, room_m, &rs), drawn(&a, men_i, men_m, &ms));
    assert!(
        room_rows.iter().any(|r| !r.2.is_empty()),
        "the room places pictures"
    );
    let strip = |rows: &Drawn| {
        rows.iter()
            .map(|r| r.2.iter().map(|p| (p.1, p.2.clone())).collect::<Vec<_>>())
            .collect::<Vec<_>>()
    };
    assert_eq!(strip(&room_rows), strip(&men_rows), "same placements");

    // as the text they fall back to (nothing loaded): the same words
    let bare = |i: usize, m: &Message| {
        let set = crate::inline::row_set(&a.emotes[i], &a.globals, m);
        layout_message(m, set, EmoteMode::Text, 80, &Look::default())
            .iter()
            .flat_map(|r| r.line.spans.iter().map(|s| s.content.to_string()))
            .skip_while(|w| w != ": ")
            .collect::<Vec<_>>()
    };
    assert_eq!(
        bare(room_i, room_m),
        bare(men_i, men_m),
        "same text fallbacks"
    );
}

use ratatui::backend::TestBackend;
use ratatui::buffer::Cell;
use ratatui::Terminal;

/// the cell of the ':' after the name `fan` on the first screen row that holds the name, tab `i` focused.
fn colon_cell(a: &mut App, i: usize) -> Cell {
    a.focus = i;
    let mut t = Terminal::new(TestBackend::new(60, 8)).unwrap();
    t.draw(|f| {
        let mode = crate::draw::emote_mode(a);
        crate::draw::draw_active(f, f.area(), a, mode)
    })
    .unwrap();
    let buf = t.backend().buffer();
    for y in 0..buf.area.height {
        let row: String = (0..buf.area.width).map(|x| buf[(x, y)].symbol()).collect();
        if let Some(at) = row.find("fan:") {
            let x = row[..at].chars().count() as u16 + 3;
            return buf[(x, y)].clone();
        }
    }
    panic!("no `fan:` on screen");
}

#[test]
fn the_colon_after_a_name_in_the_mentions_tab_is_the_same_cell_as_in_the_room() {
    // text, sixel, and sixel kept by tmux (foot outside it): the colon is plain text in all three
    for tier in 0..3 {
        let mut a = app();
        let men = crate::special::add(&mut a, TabKind::Mentions);
        land(&mut a);
        if tier > 0 {
            let (i, m) = last(&a, TabKind::Channel);
            let mut store = ready(&a, i, m);
            store = if tier == 1 {
                store.test_flattening()
            } else {
                store.test_in_tmux()
            };
            a.store = Some(store);
        }
        let room = colon_cell(&mut a, 0);
        let mentions = colon_cell(&mut a, men);
        assert_eq!(
            (room.symbol(), mentions.symbol()),
            (":", ":"),
            "tier {tier}"
        );
        assert_eq!(
            (mentions.fg, mentions.bg, mentions.modifier),
            (room.fg, room.bg, room.modifier),
            "tier {tier}: the mentions colon draws like the room's"
        );
        assert_ne!(
            mentions.bg,
            ratatui::style::Color::Blue,
            "tier {tier}: never a blue block"
        );
    }
}
