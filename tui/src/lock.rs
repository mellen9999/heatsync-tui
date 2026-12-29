//! being kept out of a room: a timeout or a ban, said in the message box with the time left, counted
//! down, and a send into a timed-out room refused with that line instead of going to twitch to bounce.
//! the rules and the words are core's (`heatsync_core::lock`); this is what feeds them (the relay's
//! CLEARCHAT aimed at one of your names, twitch's NOTICE on a refused line) and what shows them.

use crate::app::App;
use heatsync_core::i18n::trf;
use heatsync_core::lock::Lock;
use heatsync_core::proto::{Delete, Target};
use heatsync_core::Platform;

/// a removal came by: when it names one of your own names on its own platform (twitch names for a
/// twitch room, kick names for a kick one: a name shared across the two is not you), that room is
/// locked for the length it carried, or for good when it was a ban.
pub(crate) fn told(app: &mut App, d: &Delete) {
    let Target::User(who) = &d.target else {
        return;
    };
    let mine = match d.platform {
        Platform::Twitch => &app.me_twitch,
        Platform::Kick => &app.me_kick,
        Platform::Youtube => return,
    };
    if d.channel.is_empty() || !mine.iter().any(|n| n.eq_ignore_ascii_case(who)) {
        return;
    }
    let now = crate::clock::now_ms();
    // a timeout the relay replays ran from when it was given, not from now (a frame dated ahead of the
    // clock is taken as now); a frame with no time is news
    let from = match i64::try_from(d.at.saturating_mul(1000)) {
        Ok(ms) if ms > 0 => ms.min(now),
        _ => now,
    };
    let lock = d.secs.map_or_else(Lock::ban, |s| Lock::timeout(s, from));
    app.locks.put_at(d.platform, &d.channel, lock, now, from);
}

/// a sender's NOTICE said a line of yours was refused because you are timed out or banned in `room`.
pub(crate) fn noted(app: &mut App, platform: Platform, room: &str, lock: Lock) {
    app.locks.put(platform, room, lock, crate::clock::now_ms());
}

/// what the box says about the feeds the focused tab's line would go to: the lock on them, when every one
/// is locked (while one is open the line can still go).
fn here(app: &App) -> Option<Lock> {
    let ch = app
        .channels
        .get(app.focus)
        .filter(|c| !c.kind.is_special())?;
    let now = crate::clock::now_ms();
    let mut first = None;
    for (p, room) in crate::input::legs_here(app, ch, None) {
        first.get_or_insert(app.locks.get(p, room, now)?);
    }
    first
}

/// the box's words for a lock that is up, if any.
pub(crate) fn line(app: &App) -> Option<String> {
    here(app).map(|l| l.text(crate::clock::now_ms()))
}

/// how long after the question a second enter on the same line counts as a yes.
const ASK_WINDOW: std::time::Duration = std::time::Duration::from_secs(15);

/// a chat line (`text`) about to go to `legs`, every one of them timed out: the first enter says how
/// long is left and that enter again tries anyway, nothing is sent and the words stay. a mod can lift
/// a timeout early and nothing tells this app, so the clock is advice and twitch is the judge: the
/// same line sent again within the window goes, and twitch's own refusal puts the lock back if it is
/// still on. true = refused.
pub(crate) fn refuse(app: &mut App, legs: &[(Platform, String)], text: &str) -> bool {
    let now = crate::clock::now_ms();
    let held = app
        .locks
        .holding(legs.iter().map(|(p, n)| (*p, n.as_str())), now);
    let Some(l) = held else {
        app.lock_ask = None;
        return false;
    };
    let asked = app
        .lock_ask
        .take()
        .is_some_and(|(t, at)| t == text && at.elapsed() < ASK_WINDOW);
    if asked {
        return false;
    }
    app.lock_ask = Some((text.to_string(), std::time::Instant::now()));
    app.ask(trf("lock.ask", &[("lock", &l.text(now))]), |a| {
        a.lock_ask
            .as_ref()
            .is_some_and(|(_, at)| at.elapsed() < ASK_WINDOW)
    });
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{Feed, InputMode};
    use crate::hsauth::testkit::{client, Fake};
    use crate::special::tests::app;
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use heatsync_core::Channel;
    use std::sync::mpsc::channel;
    use std::time::Instant;

    fn press(a: &mut App, code: KeyCode) {
        crate::input::handle_key(a, KeyEvent::new(code, KeyModifiers::NONE));
    }

    /// a live app on a twitch room `room`, a login on a fake that answers nothing (a send would panic it).
    fn live_room(fake: &std::sync::Arc<Fake>) -> App {
        let mut a = app();
        let (_tx, rx) = channel();
        a.feed = Feed::Live {
            rx,
            start: Instant::now(),
            connected: true,
        };
        a.hs = Some(client(fake));
        a.channels.push(Channel::new("room", Platform::Twitch, 10));
        a.emotes.push(heatsync_core::emote::EmoteSet::new().into());
        a.focus = a.channels.len() - 1;
        a.mode = InputMode::Insert;
        a
    }

    fn screen(a: &App) -> String {
        let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 20)).unwrap();
        t.draw(|f| crate::draw::ui(f, a)).unwrap();
        let b = t.backend().buffer();
        (0..20)
            .map(|y| (0..100).map(|x| b[(x, y)].symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn the_box_says_the_time_left_and_a_send_is_refused_with_those_words() {
        // no reply queued: a send that got through would panic the fake
        let f = Fake::new(vec![]);
        let mut a = live_room(&f);
        let now = crate::clock::now_ms();
        a.locks.put(
            Platform::Twitch,
            "room",
            heatsync_core::lock::Lock::timeout(581, now),
            now,
        );
        assert!(
            screen(&a).contains("you are timed out · 9:4"),
            "{}",
            screen(&a)
        );
        for c in "hello".chars() {
            press(&mut a, KeyCode::Char(c));
        }
        press(&mut a, KeyCode::Enter);
        let said = a.status.clone().expect("a refusal");
        assert!(said.starts_with("you are timed out · 9:"), "{said}");
        assert_eq!(a.line.text(), "hello", "the words stay");
        assert!(f.seen.lock().unwrap().is_empty(), "nothing left");
        // the countdown moves with the clock
        let (l, later) = (here(&a).unwrap(), now + 100_000);
        assert_eq!(l.text(later), "you are timed out · 8:01 left");
    }

    #[test]
    fn a_second_enter_on_the_same_line_tries_anyway_and_another_line_asks_again() {
        // a mod may have lifted the timeout and nothing here is told: the clock only advises
        let f = Fake::new(vec![Ok((200, serde_json::json!({"success": true})))]);
        let mut a = live_room(&f);
        let now = crate::clock::now_ms();
        a.locks.put(
            Platform::Twitch,
            "room",
            heatsync_core::lock::Lock::timeout(600, now),
            now,
        );
        for c in "hello".chars() {
            press(&mut a, KeyCode::Char(c));
        }
        press(&mut a, KeyCode::Enter);
        let said = a.status.clone().unwrap();
        assert!(said.contains("enter again to try anyway"), "{said}");
        assert!(f.seen.lock().unwrap().is_empty());
        // a different line is a new question
        press(&mut a, KeyCode::Char('!'));
        press(&mut a, KeyCode::Enter);
        assert!(f.seen.lock().unwrap().is_empty());
        // the same line again goes to twitch, which is the judge
        press(&mut a, KeyCode::Enter);
        let t0 = std::time::Instant::now();
        while f.seen.lock().unwrap().is_empty() && t0.elapsed().as_secs() < 5 {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(f.seen.lock().unwrap().len(), 1, "the line went");
        assert!(a.lock_ask.is_none());
    }

    #[test]
    fn a_question_that_went_stale_asks_again() {
        let f = Fake::new(vec![]);
        let mut a = live_room(&f);
        let now = crate::clock::now_ms();
        a.locks.put(
            Platform::Twitch,
            "room",
            heatsync_core::lock::Lock::timeout(600, now),
            now,
        );
        let legs = [(Platform::Twitch, "room".to_string())];
        assert!(refuse(&mut a, &legs, "hi"));
        a.lock_ask = Some(("hi".into(), std::time::Instant::now() - ASK_WINDOW * 2));
        assert!(refuse(&mut a, &legs, "hi"), "too late: asked again");
        assert!(!refuse(&mut a, &legs, "hi"), "now it is a yes");
    }

    #[test]
    fn a_timeout_that_ended_opens_the_box_again() {
        let f = Fake::new(vec![]);
        let mut a = live_room(&f);
        let past = crate::clock::now_ms() - 10_000;
        a.locks.put(
            Platform::Twitch,
            "room",
            heatsync_core::lock::Lock::timeout(5, past),
            past,
        );
        assert!(line(&a).is_none());
        assert!(!refuse(&mut a, &[(Platform::Twitch, "room".into())], "hi"));
        assert!(!screen(&a).contains("timed out"));
    }

    #[test]
    fn a_ban_is_said_in_the_box_but_does_not_hold_a_send() {
        let f = Fake::new(vec![]);
        let mut a = live_room(&f);
        let now = crate::clock::now_ms();
        a.locks.put(
            Platform::Twitch,
            "room",
            heatsync_core::lock::Lock::ban(),
            now,
        );
        assert!(screen(&a).contains("you are banned from this channel"));
        assert!(
            !refuse(&mut a, &[(Platform::Twitch, "room".into())], "hi"),
            "twitch is the judge of a ban"
        );
    }

    #[test]
    fn a_tab_of_two_rooms_is_locked_only_when_every_room_it_sends_to_is() {
        let f = Fake::new(vec![]);
        let mut a = live_room(&f);
        let now = crate::clock::now_ms();
        let ch = a.focus;
        a.channels[ch].extra = vec![(Platform::Twitch, "other".into())];
        a.locks.put(
            Platform::Twitch,
            "room",
            heatsync_core::lock::Lock::timeout(60, now),
            now,
        );
        // the box sends to one channel until told otherwise: a line to the unlocked one goes
        let one = crate::input::legs_here(&a, &a.channels[ch], None);
        assert_eq!(one.len(), 1);
        assert_eq!(line(&a).is_some(), one[0].1 == "room");
    }

    #[test]
    fn a_refused_line_with_the_seconds_in_twitchs_words_starts_the_countdown() {
        let n = crate::twitch::classify_notice(
            "@msg-id=msg_timedout :tmi.twitch.tv NOTICE #room :You are timed out for 577 more seconds.",
        )
        .expect("a notice");
        let lock = n.lock.expect("a lock");
        let left = lock.until.unwrap() - crate::clock::now_ms();
        assert!((570_000..=577_000).contains(&left), "{left}");
        let ban = crate::twitch::classify_notice(
            "@msg-id=msg_banned :tmi.twitch.tv NOTICE #room :You are permanently banned from talking in room.",
        )
        .unwrap();
        assert_eq!(ban.lock, Some(heatsync_core::lock::Lock::ban()));
        // other refusals lock nothing
        let slow = crate::twitch::classify_notice(
            "@msg-id=msg_slowmode :tmi.twitch.tv NOTICE #room :wait 5 seconds",
        )
        .unwrap();
        assert_eq!(slow.lock, None);
        // through the app: the note reaches the locks of its room
        let f = Fake::new(vec![]);
        let mut a = live_room(&f);
        let (tx, rx) = channel();
        a.twitch_notes = Some(rx);
        tx.send(n).unwrap();
        crate::feed::drain_twitch(&mut a);
        assert!(a
            .locks
            .get(Platform::Twitch, "room", crate::clock::now_ms())
            .is_some());
    }
}
