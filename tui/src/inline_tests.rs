//! the feed's posts as rows in the chat tabs: from people you follow (the account's list signed in, this
//! machine's with no login), your own, each kind on its switch of the account's `inlineNotifs` map, in
//! every chat tab, once, and `r` on one answers that post on the feed.

use crate::app::{App, Feed, InputMode};
use crate::hsauth::testkit::{client, Fake};
use crate::input::handle_key;
use crate::net::ChatEvent;
use crate::special;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use heatsync_core::proto::{self, Event};
use heatsync_core::{Message, TabKind, TagKind};
use serde_json::json;
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

/// the app with its feed tab open and ann (`u7`) on this machine's follow list. tabs: 0 the feed, 1 and 2 chat.
fn app() -> App {
    let mut a = special::tests::app();
    special::add(&mut a, TabKind::Feed);
    a.special.local_follows.add("u7", "ann");
    a
}

fn post(a: &mut App, id: &str, by: &str, kind: &str) {
    let v = json!({"type": "new-message", "base36_id": id, "content": format!("post {id}"),
        "username": by, "user_id": by, "platform": "twitch",
        "is_op": kind == "op" || kind == "mop", "is_thread_op": kind == "mop"});
    let Event::Special(s) = proto::parse(&v.to_string()) else {
        panic!("a feed row")
    };
    special::event(a, ChatEvent::Special(s));
}

/// the rows of `tab` that repeat a feed post.
fn rows(a: &App, tab: usize) -> Vec<&Message> {
    a.channels[tab]
        .messages
        .iter()
        .filter(|m| !m.extra.post.is_empty())
        .collect()
}

fn chat_tabs(a: &App) -> Vec<usize> {
    (0..a.channels.len())
        .filter(|&i| a.channels[i].kind == TabKind::Channel)
        .collect()
}

#[test]
fn an_op_from_someone_you_follow_lands_in_every_chat_tab_and_in_the_feed_tab() {
    let mut a = app();
    let feed = special::find(&a, TabKind::Feed).unwrap();
    post(&mut a, "a1", "u7", "op");
    assert_eq!(
        a.channels[feed].messages.len(),
        1,
        "the feed tab has it as ever"
    );
    for tab in chat_tabs(&a) {
        let r = rows(&a, tab);
        assert_eq!(r.len(), 1, "tab {tab}");
        assert_eq!(r[0].extra.post, "a1");
        assert_eq!(r[0].id, None, "no room action can reach it");
        assert_eq!(r[0].tags[0].kind, TagKind::Op, "[OP] red");
        assert_eq!(r[0].tags.len(), 1, "no heat or edit mark in chat");
        assert_eq!(
            a.channels[tab].unread(),
            heatsync_core::Unread::None,
            "not news there"
        );
    }
}

#[test]
fn a_reply_lands_inline_with_its_cyan_tag_and_a_thread_starters_reply_with_the_magenta_one() {
    let mut a = app();
    post(&mut a, "r1", "u7", "re");
    post(&mut a, "m1", "u7", "mop");
    let tab = chat_tabs(&a)[0];
    let kinds: Vec<_> = rows(&a, tab).iter().map(|m| m.tags[0].kind).collect();
    assert_eq!(kinds, [TagKind::Reply, TagKind::ThreadOp]);
}

#[test]
fn a_kind_that_is_off_is_not_inline_but_the_feed_tab_still_has_it() {
    let mut a = app();
    let feed = special::find(&a, TabKind::Feed).unwrap();
    a.inline.op = false;
    post(&mut a, "a1", "u7", "op");
    post(&mut a, "r1", "u7", "re");
    let tab = chat_tabs(&a)[0];
    let ids: Vec<_> = rows(&a, tab).iter().map(|m| m.extra.post.clone()).collect();
    assert_eq!(ids, ["r1"], "only the reply: op is off");
    a.inline.re = false;
    a.inline.mop = false;
    post(&mut a, "m1", "u7", "mop");
    post(&mut a, "r2", "u7", "re");
    assert_eq!(rows(&a, tab).len(), 1, "mop and re off too");
    assert_eq!(
        a.channels[feed].messages.len(),
        4,
        "the feed tab shows all of them"
    );
}

#[test]
fn only_people_you_follow_and_you_are_inline_never_a_stranger() {
    let mut a = app();
    post(&mut a, "s1", "u9", "op");
    let tab = chat_tabs(&a)[0];
    assert!(
        rows(&a, tab).is_empty(),
        "a post from someone you do not follow"
    );
    let feed = special::find(&a, TabKind::Feed).unwrap();
    assert_eq!(
        a.channels[feed].messages.len(),
        1,
        "the feed tab still shows it"
    );
    // your own post is a receipt: it shows whatever the switches say
    a.special.my_id = Some("me1".into());
    a.inline.op = false;
    post(&mut a, "o1", "me1", "op");
    assert_eq!(rows(&a, tab).len(), 1);
    // the account's list is the one that counts signed in: this machine's no longer is
    let f = Fake::new(vec![]);
    a.feed = Feed::Live {
        rx: channel().1,
        start: Instant::now(),
        connected: true,
    };
    a.hs = Some(client(&f));
    a.inline.op = true;
    post(&mut a, "a1", "u7", "op");
    assert_eq!(rows(&a, tab).len(), 1, "u7 is on the machine's list only");
    a.special.follow_ids.insert("u7".into());
    post(&mut a, "a2", "u7", "op");
    assert_eq!(rows(&a, tab).len(), 2);
}

#[test]
fn a_view_that_is_not_the_live_feed_adds_no_rows() {
    let mut a = app();
    a.special.feed_view = crate::feedview::View::Hot;
    post(&mut a, "a1", "u7", "op");
    assert!(rows(&a, chat_tabs(&a)[0]).is_empty());
}

#[test]
fn the_same_post_twice_is_one_row_in_each_tab() {
    let mut a = app();
    post(&mut a, "a1", "u7", "op");
    post(&mut a, "a1", "u7", "op");
    for tab in chat_tabs(&a) {
        assert_eq!(rows(&a, tab).len(), 1, "tab {tab}");
    }
    // the feed tab's own copy gone from its ring: the chat tab still holds the row, no second one
    let feed = special::find(&a, TabKind::Feed).unwrap();
    a.channels[feed].messages.clear();
    post(&mut a, "a1", "u7", "op");
    assert_eq!(rows(&a, chat_tabs(&a)[0]).len(), 1);
}

#[test]
fn the_accounts_inline_map_moves_the_three_switches_and_an_old_dm_key_is_ignored() {
    use crate::acctset;
    let mut a = app();
    assert_eq!(
        a.inline,
        crate::inline::Inline {
            op: true,
            mop: true,
            re: true
        }
    );
    // the account's old `dm` option is not read: only what is still a switch moves
    let set = acctset::read(&json!({"settings": {"inlineNotifs":
        {"op": false, "mop": false, "re": true, "dm": true, "moment": false}}}));
    assert_eq!(
        set,
        [
            ("inline_op", 0),
            ("inline_mop", 0),
            ("inline_re", 1),
            ("event_spike", 0)
        ]
    );
    acctset::apply(&mut a, set);
    assert!(!a.inline.op && !a.inline.mop && a.inline.re);
    assert!(!a.events.get(heatsync_core::events::Switch::Spike));
    assert!(a.inline.get("inline_dm").is_none() && !a.inline.set("inline_dm", true));
    assert_eq!(acctset::synced_key("inline_dm"), None);
    // the switches that are off, and only those, are written
    let mut c = crate::config::parse("");
    c.inline.op = false;
    let text = crate::config::render(&c);
    assert!(text.contains("inline_op=off\n"), "{text}");
    assert!(!text.contains("inline_re") && !text.contains("inline_mop"));
    assert!(!text.contains("inline_dm"), "{text}");
}

// an old config still holding the dm switch (either name) loads clean: nothing read from it, nothing else lost,
// and a save leaves the line alone (an unknown key stays) without ever reading it back
#[test]
fn an_old_config_with_the_dm_key_loads_clean_and_saves_without_it_mattering() {
    for old in [
        "inline_dm=on\nzebra=on\n",
        "inline_dms=off\nzebra=on\n",
        "inline_dm=junk\nzebra=on\n",
    ] {
        let c = crate::config::parse(old);
        assert!(c.zebra, "{old:?}: the rest of the file is read");
        assert_eq!(c.inline, crate::inline::Inline::default(), "{old:?}");
        assert!(
            !c.pinned.iter().any(|p| p.starts_with("inline_dm")),
            "{old:?}: nothing pinned from a retired key"
        );
        let saved = crate::config::edit_in_place(old, &c);
        assert_eq!(saved, old, "an unchanged config is saved byte for byte");
        let mut c2 = c.clone();
        c2.inline.op = false;
        let saved = crate::config::edit_in_place(old, &c2);
        assert!(!crate::config::parse(&saved).inline.op, "{saved}");
        assert!(crate::config::parse(&saved).zebra, "{saved}");
    }
}

#[test]
fn r_on_an_inline_row_answers_that_post_on_the_feed() {
    let f = Fake::new(vec![Ok((200, json!({"ok": true})))]);
    let mut a = app();
    a.feed = Feed::Live {
        rx: channel().1,
        start: Instant::now(),
        connected: true,
    };
    a.hs = Some(client(&f));
    a.special.follow_ids.insert("u7".into());
    post(&mut a, "a1", "u7", "op");
    let tab = chat_tabs(&a)[0];
    a.focus = tab;
    a.mode = InputMode::Normal;
    let key = |a: &mut App, c: char| {
        handle_key(a, KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
    };
    key(&mut a, 'v');
    key(&mut a, 'r');
    assert_eq!(a.mode, InputMode::Insert, "a reply is being written");
    assert_eq!(a.reply.as_ref().map(|r| r.0.as_str()), Some("a1"));
    a.line.replace_range(0, 0, "agreed");
    handle_key(&mut a, KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    a.special
        .social_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("the post answered");
    let seen = f.seen.lock().unwrap();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].1, "https://h.test/api/cli/messages");
    assert_eq!(
        seen[0].3,
        Some(json!({"content": "agreed", "reply_to": "a1"}))
    );
    drop(seen);
    assert!(
        a.line.is_empty() && a.reply.is_none(),
        "the reply left with the line"
    );
    assert!(
        a.channels[tab]
            .messages
            .iter()
            .all(|m| m.extra.post == "a1"),
        "nothing went to the room"
    );
}

fn me() -> heatsync_core::social::Contact {
    heatsync_core::social::Contact {
        name: "Bob".into(),
        login: "bob".into(),
        id: "42".into(),
        dm: false,
    }
}

fn sent_in(a: &mut App, tab: usize, dm: bool) {
    let mut to = me();
    to.dm = dm;
    let ch = &a.channels[tab];
    let told = crate::social::Told {
        from: Some((ch.platform, ch.name.clone())),
        text: "hi bob".into(),
    };
    crate::inline::told(a, &to, &told);
}

#[test]
fn a_whisper_or_dm_you_sent_is_one_private_row_in_the_chat_you_sent_it_from() {
    let mut a = app();
    let tabs = chat_tabs(&a);
    sent_in(&mut a, tabs[1], false);
    sent_in(&mut a, tabs[1], true);
    assert!(
        a.channels[tabs[0]].messages.is_empty(),
        "the other chat has none"
    );
    let got: Vec<_> = a.channels[tabs[1]].messages.iter().collect();
    assert_eq!(got.len(), 2);
    for (m, kind) in got.iter().zip([TagKind::Whisper, TagKind::Dm]) {
        assert_eq!(m.extra.whisper_to, "Bob");
        assert_eq!(m.user, heatsync_core::i18n::tr("social.you"));
        assert_eq!((m.tags[0].kind, m.tags[0].text.as_str()), (kind, ""));
        assert_eq!(m.id, None);
        assert!(m.extra.local, "it wears no platform mark");
        assert!(crate::quiet::private(m), "streamer mode holds its words");
    }
    assert_eq!(a.channels[tabs[1]].unread(), heatsync_core::Unread::None);
    // a send with no chat to be told in (typed in the whispers tab) puts nothing anywhere
    crate::inline::told(&mut a, &me(), &crate::social::Told::default());
    assert_eq!(a.channels[tabs[1]].messages.len(), 2);
}
