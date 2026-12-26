//! your sub and follower emotes in a twitch room's offer: from twitch's own answer to the terminal's twitch
//! login, or from the heatsync account's. no test here calls out: the doors are a fake and the thread's wire
//! is a pair of queues.

use super::*;
use crate::hsauth::testkit::{client, Fake};
use heatsync_core::emote::EmoteSet;
use serde_json::json;
use std::sync::Mutex;
use std::time::Instant;

/// a canned world: each door's answers, and what was asked of it.
#[derive(Default)]
struct World {
    room: Option<u64>,
    me: Option<Said<Me>>,
    /// the pages twitch answers with, in order
    pages: Mutex<Vec<Said<Value>>>,
    account: Option<Said<Value>>,
    sets: Option<Said<Vec<Emote>>>,
    asked: Mutex<Vec<String>>,
}

impl World {
    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

impl Wire for World {
    fn room_id(&self, _: &str) -> Option<u64> {
        self.room
    }
    fn me(&self) -> Option<Said<Me>> {
        self.me.clone()
    }
    fn helix(&self, _: &Me, room: u64, after: Option<&str>) -> Said<Value> {
        self.asked
            .lock()
            .unwrap()
            .push(format!("helix {room} {}", after.unwrap_or("-")));
        let mut p = self.pages.lock().unwrap();
        if p.is_empty() {
            Said::Down
        } else {
            p.remove(0)
        }
    }
    fn account(&self, room: u64) -> Option<Said<Value>> {
        self.account.clone().inspect(|_| {
            self.asked.lock().unwrap().push(format!("account {room}"));
        })
    }
    fn sets(&self) -> Option<Said<Vec<Emote>>> {
        self.sets.clone().inspect(|_| {
            self.asked.lock().unwrap().push("sets".into());
        })
    }
}

fn me() -> Said<Me> {
    Said::Ok(Me {
        token: "tok".into(),
        client_id: "cid".into(),
        user_id: "7".into(),
    })
}

fn names(f: &Fetched) -> Vec<&str> {
    f.list
        .as_ref()
        .map(|l| l.iter().map(|e| e.name.as_str()).collect())
        .unwrap_or_default()
}

fn page(rows: &[(&str, &str)], next: Option<&str>) -> Said<Value> {
    let data: Vec<Value> = rows
        .iter()
        .map(|(id, n)| json!({"id": id, "name": n}))
        .collect();
    let p = next.map_or(json!({}), |c| json!({"cursor": c}));
    Said::Ok(json!({"data": data, "pagination": p}))
}

fn account_rows() -> Said<Value> {
    Said::Ok(json!({"subscriptionEmotes": [
        {"custom_name": "xstL", "url": "https://static-cdn.jtvnw.net/emoticons/v2/77/default/dark/2.0",
         "source": "twitch", "source_id": "77"}
    ]}))
}

#[test]
fn a_twitch_login_asks_twitch_page_by_page_for_the_room_and_never_the_account() {
    let w = World {
        room: Some(55),
        me: Some(me()),
        pages: Mutex::new(vec![
            page(&[("1", "catJAM"), ("2", "Kappa")], Some("c2")),
            page(&[("3", "xstL")], None),
        ]),
        account: Some(account_rows()),
        ..World::default()
    };
    let f = fetch(&w, "x_7", true);
    assert_eq!(names(&f), ["catJAM", "Kappa", "xstL"]);
    assert_eq!(w.asked(), ["helix 55 -", "helix 55 c2"]);
    assert!(f.hint.is_none() && !f.down && !f.twitch_closed);
}

#[test]
fn the_account_gives_the_sub_emotes_when_there_is_no_twitch_login() {
    let w = World {
        room: Some(55),
        account: Some(account_rows()),
        ..World::default()
    };
    let f = fetch(&w, "x_7", true);
    assert_eq!(names(&f), ["xstL"]);
    assert_eq!(w.asked(), ["account 55"]);
}

#[test]
fn a_login_made_before_the_permission_offers_nothing_and_is_told_to_log_in_again() {
    // twitch's own check says the permission is not held: twitch is not asked for emotes at all
    let w = World {
        room: Some(55),
        me: Some(Said::NoScope),
        ..World::default()
    };
    let f = fetch(&w, "x_7", true);
    assert!(f.list.is_none() && !f.down);
    assert_eq!((f.hint, f.twitch_closed), (Some(Hint::Twitch), true));
    assert!(w.asked().is_empty());
    // twitch refusing the call itself says the same
    let w = World {
        room: Some(55),
        me: Some(me()),
        pages: Mutex::new(vec![Said::NoScope]),
        ..World::default()
    };
    let f = fetch(&w, "x_7", true);
    assert!(f.list.is_none());
    assert_eq!((f.hint, f.twitch_closed), (Some(Hint::Twitch), true));
}

#[test]
fn an_account_that_has_the_emotes_makes_a_missing_twitch_permission_not_worth_saying() {
    let w = World {
        room: Some(55),
        me: Some(Said::NoScope),
        account: Some(account_rows()),
        ..World::default()
    };
    let f = fetch(&w, "x_7", true);
    assert_eq!(names(&f), ["xstL"]);
    assert!(f.hint.is_none());
    // twitch closed for the run: it is not asked, the account is
    let w = World {
        room: Some(55),
        me: Some(me()),
        account: Some(account_rows()),
        ..World::default()
    };
    let f = fetch(&w, "x_7", false);
    assert_eq!(w.asked(), ["account 55"]);
    assert_eq!(names(&f), ["xstL"]);
}

/// nl_demo1's sub emote, as twitch's sets answer names it
fn bird() -> Vec<Emote> {
    from_helix(&json!({"data": [{"id": "29174", "name": "strmrBird"}]})).0
}

#[test]
fn a_chat_only_twitch_login_gets_its_subs_from_the_sets_twitch_names_it() {
    // the no-account door's login holds chat alone: twitch's per-user answer refuses it, the sets do not
    let w = World {
        room: Some(55),
        me: Some(Said::NoScope),
        sets: Some(Said::Ok(bird())),
        ..World::default()
    };
    let f = fetch(&w, "nl_demo1", true);
    assert_eq!(names(&f), ["strmrBird"]);
    assert_eq!((f.hint, f.twitch_closed, f.down), (None, true, false));
    // the next room, twitch's own answer closed: the sets again, never a nag to log in again
    let f = fetch(&w, "nl_demo1", false);
    assert_eq!(names(&f), ["strmrBird"]);
    assert_eq!(f.hint, None);
    // twitch refusing the call itself is the same
    let w = World {
        room: Some(55),
        me: Some(me()),
        pages: Mutex::new(vec![Said::NoScope]),
        sets: Some(Said::Ok(bird())),
        ..World::default()
    };
    assert_eq!(names(&fetch(&w, "nl_demo1", true)), ["strmrBird"]);
}

#[test]
fn the_sets_join_the_accounts_answer_and_a_login_with_the_permission_never_asks_them() {
    let w = World {
        room: Some(55),
        me: Some(Said::NoScope),
        sets: Some(Said::Ok(bird())),
        account: Some(account_rows()),
        ..World::default()
    };
    assert_eq!(names(&fetch(&w, "x_7", true)), ["strmrBird", "xstL"]);
    let w = World {
        room: Some(55),
        me: Some(me()),
        pages: Mutex::new(vec![page(&[("1", "catJAM")], None)]),
        sets: Some(Said::Ok(bird())),
        ..World::default()
    };
    assert_eq!(names(&fetch(&w, "x_7", true)), ["catJAM"]);
    assert_eq!(w.asked(), ["helix 55 -"]);
    // sets with no answer: the room is asked again later, unless the account answered
    let w = World {
        room: Some(55),
        me: Some(Said::NoScope),
        sets: Some(Said::Down),
        ..World::default()
    };
    let f = fetch(&w, "x_7", true);
    assert!(f.down && f.list.is_none());
    let w = World {
        room: Some(55),
        me: Some(Said::NoScope),
        sets: Some(Said::Down),
        account: Some(account_rows()),
        ..World::default()
    };
    let f = fetch(&w, "x_7", true);
    assert_eq!(names(&f), ["xstL"]);
    assert!(!f.down);
}

#[test]
fn the_accounts_missing_permission_and_unlinked_twitch_each_have_their_words() {
    let w = World {
        room: Some(55),
        account: Some(Said::NoScope),
        ..World::default()
    };
    assert_eq!(fetch(&w, "x_7", true).hint, Some(Hint::Account));
    let w = World {
        room: Some(55),
        account: Some(Said::Relink),
        ..World::default()
    };
    assert_eq!(fetch(&w, "x_7", true).hint, Some(Hint::Relink));
    // an empty list is nothing to add, and nothing to say
    let w = World {
        room: Some(55),
        account: Some(Said::Ok(json!({"subscriptionEmotes": []}))),
        ..World::default()
    };
    let f = fetch(&w, "x_7", true);
    assert_eq!((f.list, f.hint, f.down), (Some(Vec::new()), None, false));
}

#[test]
fn no_login_asks_nothing_and_an_unknown_room_or_a_dead_door_is_tried_again_later() {
    let w = World {
        room: Some(55),
        ..World::default()
    };
    assert_eq!(fetch(&w, "x_7", true), Fetched::default());
    assert!(w.asked().is_empty());
    let none = World::default();
    assert!(fetch(&none, "x_7", true).down);
    let w = World {
        room: Some(55),
        me: Some(me()),
        pages: Mutex::new(vec![page(&[("1", "A")], Some("c2")), Said::Down]),
        ..World::default()
    };
    let f = fetch(&w, "x_7", true);
    assert!(f.down && f.list.is_none(), "a half answer is no answer");
}

#[test]
fn the_accounts_answers_are_read_by_status() {
    let ok = account_said(Ok((200, json!({"subscriptionEmotes": []}))));
    assert!(matches!(ok, Said::Ok(_)));
    assert_eq!(
        account_said(Ok((403, json!({"error_code": "scope_missing"})))),
        Said::NoScope
    );
    assert_eq!(
        account_said(Ok((409, json!({"relink_required": true})))),
        Said::Relink
    );
    for down in [
        Ok((401, json!({"error_code": "cli_token_invalid"}))),
        Ok((404, json!({"error": "not found"}))),
        Ok((503, json!({}))),
        Err("no answer".to_string()),
    ] {
        assert_eq!(account_said(down), Said::Down);
    }
}

// ---- the app --------------------------------------------------------------

fn live() -> App {
    let mut a = crate::special::tests::app();
    a.feed = Feed::Live {
        rx: std::sync::mpsc::channel().1,
        start: Instant::now(),
        connected: true,
    };
    a
}

fn with_account(a: &mut App) {
    a.hs = Some(client(&Fake::new(vec![])));
}

fn fetched(rows: &[(&str, &str)]) -> Fetched {
    let (list, _) = from_helix(
        &json!({"data": rows.iter().map(|(i, n)| json!({"id": i, "name": n})).collect::<Vec<_>>()}),
    );
    Fetched {
        list: Some(list),
        ..Fetched::default()
    }
}

fn offers(a: &App, typed: &str) -> Vec<String> {
    let r = a.emotes[0].offer(typed);
    r.first.into_iter().chain(r.rest).collect()
}

#[test]
fn an_open_twitch_room_asks_once_and_its_sub_emote_joins_the_offer() {
    let mut a = live();
    with_account(&mut a);
    pump(&mut a);
    pump(&mut a);
    // the twitch room only (the kick tab is not twitch's), once
    assert_eq!(a.found.subs.asked(), [("x_7".to_string(), false)]);
    assert!(offers(&a, "catj").is_empty());

    a.found
        .subs
        .answer("x_7", fetched(&[("emotesv2_1", "catJAM")]));
    pump(&mut a);
    assert_eq!(offers(&a, "catj"), ["catJAM"]);
    // the kick tab never gets a twitch emote
    let k = a.emotes[1].offer("catj");
    assert!(k.first.is_empty() && k.rest.is_empty());
    pump(&mut a);
    assert!(
        a.found.subs.asked().is_empty(),
        "a known room is not asked again"
    );
}

#[test]
fn strmrbird_tabs_to_your_sub_emote_before_the_rooms_longer_strmrbirdge() {
    let mut a = live();
    with_account(&mut a);
    let bridge = heatsync_core::emote::msg_ref(
        "strmrBirdge",
        "https://cdn.7tv.app/emote/01/2x.webp",
        "7tv",
        false,
    )
    .unwrap();
    a.emotes[0] = EmoteSet::from_list([bridge]).into();
    assert_eq!(offers(&a, "strmrbird"), ["strmrBirdge"]);
    pump(&mut a);
    a.found.subs.answer(
        "x_7",
        Fetched {
            list: Some(bird()),
            ..Fetched::default()
        },
    );
    pump(&mut a);
    assert_eq!(offers(&a, "strmrbird"), ["strmrBird", "strmrBirdge"]);
}

#[test]
fn a_rebuilt_set_takes_the_emotes_back() {
    let mut a = live();
    with_account(&mut a);
    pump(&mut a);
    a.found.subs.answer("x_7", fetched(&[("1", "catJAM")]));
    pump(&mut a);
    a.emotes[0] = EmoteSet::new().into();
    assert!(offers(&a, "catj").is_empty());
    pump(&mut a);
    assert_eq!(offers(&a, "catj"), ["catJAM"]);
}

#[test]
fn nothing_is_asked_with_no_login_or_in_the_demo() {
    let mut a = live();
    pump(&mut a);
    assert!(
        a.found.subs.asked().is_empty(),
        "no twitch login, no account"
    );
    let mut d = crate::special::tests::app();
    with_account(&mut d);
    pump(&mut d);
    assert!(d.found.subs.asked().is_empty(), "the demo never calls out");
}

#[test]
fn a_twitch_login_asks_twitch_and_a_closed_one_is_not_asked_again() {
    let src = Source::new(
        Platform::Twitch,
        crate::grant::plain("amy", "tok"),
        Arc::new(crate::grant::Live),
        None,
    );
    let mut s = State::with_twitch(Some(src));
    assert!(s.want("x_7", 1));
    s.send("x_7", None);
    assert_eq!(s.asked(), [("x_7".to_string(), true)]);
    // twitch says the login lacks the permission: later rooms ask the account alone
    s.got(
        "x_7",
        Fetched {
            hint: Some(Hint::Twitch),
            twitch_closed: true,
            ..Fetched::default()
        },
        1,
    );
    assert!(s.want("ex_p5", 1));
    s.send("ex_p5", None);
    assert_eq!(s.asked(), [("ex_p5".to_string(), false)]);
    // and a room with nothing to offer is settled, not asked in a loop
    assert!(!s.want("x_7", 99_999));
}

#[test]
fn the_missing_permission_is_said_once_in_the_status_line_and_never_again() {
    let mut a = live();
    with_account(&mut a);
    pump(&mut a);
    let none = |hint| Fetched {
        hint: Some(hint),
        twitch_closed: true,
        ..Fetched::default()
    };
    a.found.subs.answer("x_7", none(Hint::Twitch));
    pump(&mut a);
    assert_eq!(
        a.status.as_deref(),
        Some("log in to twitch again to get your sub emotes: heatsync-tui login twitch")
    );
    a.status = None;
    a.channels[0] = heatsync_core::Channel::new("ex_p52", Platform::Twitch, 50);
    pump(&mut a);
    a.found.subs.answer("ex_p52", none(Hint::Twitch));
    pump(&mut a);
    assert!(a.status.is_none(), "once per run");
    assert!(offers(&a, "catj").is_empty(), "nothing extra is offered");
}

#[test]
fn a_failed_ask_is_tried_again_after_a_minute_and_then_longer() {
    let mut s = State::default();
    assert!(s.want("x_7", 100));
    s.got(
        "x_7",
        Fetched {
            down: true,
            ..Fetched::default()
        },
        100,
    );
    assert!(!s.want("x_7", 159), "not within the minute");
    assert!(s.want("x_7", 160));
    s.got(
        "x_7",
        Fetched {
            down: true,
            ..Fetched::default()
        },
        160,
    );
    assert!(
        !s.want("x_7", 279) && s.want("x_7", 280),
        "two minutes the second time"
    );
}

#[test]
fn a_merged_tab_gets_its_rooms_emotes_joined_and_the_same_allocation_back() {
    let mut s = State::default();
    s.keep(
        "a",
        from_helix(&json!({"data": [{"id": "1", "name": "Aem"}]})).0,
    );
    s.keep(
        "b",
        from_helix(&json!({"data": [{"id": "2", "name": "Bem"}]})).0,
    );
    let rooms = ["a".to_string(), "b".to_string()];
    let one = s.list_for(&rooms).expect("both");
    assert_eq!(one.len(), 2);
    assert!(Arc::ptr_eq(&one, &s.list_for(&rooms).expect("again")));
    s.keep(
        "b",
        from_helix(&json!({"data": [{"id": "3", "name": "Cem"}]})).0,
    );
    let two = s.list_for(&rooms).expect("changed");
    assert!(!Arc::ptr_eq(&one, &two));
}

#[test]
fn the_twitch_login_is_read_by_twitchs_own_check_with_the_client_id_it_names() {
    use crate::grant::{tests::FakeNet, Check};
    let net = Arc::new(FakeNet::default());
    net.checks.lock().unwrap().push(Check::Valid {
        login: "amy".into(),
        client_id: "the-client".into(),
        user_id: "42".into(),
        scopes: vec!["user:read:emotes".into()],
    });
    let src = Source::new(
        Platform::Twitch,
        crate::grant::plain("amy", "tok"),
        net,
        None,
    );
    let (token, check) = src.look(1).expect("a login");
    assert_eq!(token, "tok");
    assert!(matches!(
        check,
        Check::Valid { ref client_id, ref user_id, ref scopes, .. }
            if client_id == "the-client" && user_id == "42" && scopes == &["user:read:emotes"]
    ));
}

#[test]
fn a_debug_print_of_the_login_never_carries_the_token() {
    let me = Me {
        token: "oauth-secret-value".into(),
        client_id: "cid".into(),
        user_id: "42".into(),
    };
    for shown in [format!("{me:?}"), format!("{:?}", Said::Ok(me.clone()))] {
        assert!(!shown.contains("oauth-secret-value"), "{shown}");
        assert!(shown.contains("[REDACTED]") && shown.contains("cid") && shown.contains("42"));
    }
}
