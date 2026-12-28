//! `W` and `@` on a line (and on its card): a heatsync dm to whoever said it, on twitch or kick, and their
//! name put in the box.

use super::handle_key;
use crate::app::{App, Feed, InputMode};
use crate::hsauth::testkit::{client, Fake};
use crate::social::Msg;
use crate::special::tests::app;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use heatsync_core::i18n::tr;
use heatsync_core::{Channel, Platform};
use serde_json::json;
use std::sync::mpsc::channel;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn press(a: &mut App, c: char) {
    let mods = if c.is_uppercase() {
        KeyModifiers::SHIFT
    } else {
        KeyModifiers::NONE
    };
    handle_key(a, KeyEvent::new(KeyCode::Char(c), mods));
}

fn enter(a: &mut App) {
    handle_key(a, KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
}

/// one line by `who` on `p` in the focused tab, the cursor on it. `fake` = live with a heatsync login.
fn on_line(p: Platform, who: &str, fake: Option<&Arc<Fake>>) -> App {
    let mut a = app();
    if let Some(f) = fake {
        a.feed = Feed::Live {
            rx: channel().1,
            start: Instant::now(),
            connected: true,
        };
        a.hs = Some(client(f));
    }
    a.channels.push(Channel::new("room", p, 10));
    a.emotes.push(heatsync_core::emote::EmoteSet::new().into());
    a.focus = a.channels.len() - 1;
    let mut m = crate::sendmark::stand_in(p, "room", who, "hi there", 1);
    m.extra.send = None;
    m.extra.mine = false; // received, not a line of yours
    m.id = Some("m1".into());
    a.channels[a.focus].record(m, 1);
    press(&mut a, 'v');
    assert_eq!(a.mode, InputMode::Cursor);
    a
}

fn answer(a: &App) -> Msg {
    a.special
        .social_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("the call answered")
}

#[test]
fn at_puts_their_name_on_the_end_of_the_box_and_opens_it() {
    let mut a = on_line(Platform::Kick, "kickguy", None);
    press(&mut a, '@');
    assert_eq!(a.mode, InputMode::Insert);
    assert_eq!(a.line.text(), "@kickguy ");
    // a draft in progress stays, with a space before the name
    let mut a = on_line(Platform::Twitch, "bob", None);
    a.line.replace_range(0, 0, "look");
    press(&mut a, '@');
    assert_eq!(a.line.text(), "look @bob ");
    // and from the card, the same key
    let mut a = on_line(Platform::Youtube, "Ann", None);
    press(&mut a, 'c');
    assert_eq!(a.mode, InputMode::Card);
    press(&mut a, '@');
    assert!(a.card.is_none(), "the card gives way to the box");
    assert_eq!((a.mode, a.line.text()), (InputMode::Insert, "@Ann ".into()));
}

#[test]
fn w_shift_with_no_login_says_so_and_a_youtube_name_has_no_lookup_yet() {
    let mut a = on_line(Platform::Twitch, "bob", None);
    press(&mut a, 'W');
    assert_eq!(a.mode, InputMode::Cursor);
    assert_eq!(a.status.as_deref(), Some(tr("input.talk_no_login")));
    assert!(a.line.text().is_empty());

    let f = Fake::new(vec![]);
    let mut a = on_line(Platform::Youtube, "Ann", Some(&f));
    press(&mut a, 'W');
    assert_eq!(a.status.as_deref(), Some(tr("input.status_dm_youtube")));
    assert!(a.line.text().is_empty());
    assert!(f.seen.lock().unwrap().is_empty(), "nothing asked");
}

#[test]
fn w_shift_on_a_kick_line_dms_the_heatsync_account_of_that_kick_name() {
    let f = Fake::new(vec![
        Ok((
            200,
            json!({"heatsync_user_id": "u_9", "display_name": "KickGuy"}),
        )),
        Ok((200, json!({"ok": true}))),
    ]);
    let mut a = on_line(Platform::Kick, "KickGuy", Some(&f));
    press(&mut a, 'W');
    assert_eq!(a.mode, InputMode::Insert);
    assert_eq!(a.line.text(), "/dm KickGuy ");
    for c in "yo".chars() {
        press(&mut a, c);
    }
    enter(&mut a);
    assert!(matches!(answer(&a), Msg::Sent(c, _) if c.id == "u_9" && c.dm));
    let seen = f.seen.lock().unwrap();
    assert_eq!(
        seen[0].1, "https://h.test/api/cli/users/lookup?login=KickGuy&platform=kick",
        "a kick handle is asked about as a kick name, not a twitch login"
    );
    assert_eq!(seen[1].1, "https://h.test/api/cli/dm");
    assert_eq!(seen[1].3.as_ref().unwrap()["toUserId"], "u_9");
}

#[test]
fn w_shift_on_a_twitch_line_looks_up_the_twitch_name_and_the_card_has_it_too() {
    let f = Fake::new(vec![
        Ok((200, json!({"heatsync_user_id": "u_4", "twitch_id": "4"}))),
        Ok((200, json!({"ok": true}))),
    ]);
    let mut a = on_line(Platform::Twitch, "bob", Some(&f));
    press(&mut a, 'c');
    press(&mut a, 'W');
    assert_eq!(a.line.text(), "/dm bob ");
    for c in "hi".chars() {
        press(&mut a, c);
    }
    enter(&mut a);
    assert!(matches!(answer(&a), Msg::Sent(c, _) if c.id == "u_4"));
    assert_eq!(
        f.seen.lock().unwrap()[0].1,
        "https://h.test/api/cli/users/lookup?login=bob&platform=twitch"
    );
}

#[test]
fn the_line_menu_offers_mention_and_a_dm_where_one_can_go() {
    let ids = |a: &App| {
        a.tab_pick
            .as_ref()
            .filter(|p| p.is_menu())
            .map(|p| p.menu_ids())
            .unwrap_or_default()
    };
    let f = Fake::new(vec![]);
    let mut a = on_line(Platform::Kick, "kickguy", Some(&f));
    enter(&mut a);
    let rows = ids(&a);
    assert!(
        rows.contains(&"mention") && rows.contains(&"dm"),
        "{rows:?}"
    );
    assert!(!rows.contains(&"whisper"), "whispers are twitch's");
    // the dm row is W: picked by its key it opens the box
    press(&mut a, 'W');
    assert_eq!(a.line.text(), "/dm kickguy ");

    let mut a = on_line(Platform::Youtube, "Ann", Some(&f));
    enter(&mut a);
    let rows = ids(&a);
    assert!(
        rows.contains(&"mention") && !rows.contains(&"dm"),
        "{rows:?}"
    );

    let mut a = on_line(Platform::Twitch, "bob", None);
    enter(&mut a);
    assert!(!ids(&a).contains(&"dm"), "no login, no dm row");
}
