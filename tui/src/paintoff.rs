//! hide (or show again) one chatter's name paint from the message cursor, `v p`. the paint is the colour
//! effect heatsync and 7tv give a name; some people find a few of them too loud. the choice is this
//! a plain name stays, and so does a colour the person picked. with a heatsync login the choice is the
//! account's (`hiddenPaintUsers`, the site's and the extension's one list); without one it is this machine's
//! (`hidden_paints` in the config). a paint in either list is hidden, and showing it again takes it out of both.

use heatsync_core::i18n::{tr, trf};

use crate::app::App;
use crate::config::HIDDEN_PAINTS_MAX;

/// a chatter's look as it draws: without its paint when this machine hid it, or when it is a 7tv paint and
/// 7tv paints are off (which also takes the 7tv badge). what else the look holds (the picked colour, the badge) stays.
pub(crate) fn unpainted<'a>(
    look: Option<std::borrow::Cow<'a, crate::paints::UserLook>>,
    hide: bool,
    no_stv: bool,
) -> Option<std::borrow::Cow<'a, crate::paints::UserLook>> {
    match look {
        Some(l)
            if (l.paint.is_some() && (hide || (no_stv && l.stv)))
                || (no_stv && l.stv_badge.is_some()) =>
        {
            let cut = l.paint.is_some() && (hide || (no_stv && l.stv));
            let mut own = l.into_owned();
            if cut {
                own.paint = None;
                own.stv = false;
            }
            if no_stv {
                own.stv_badge = None;
            }
            Some(std::borrow::Cow::Owned(own))
        }
        other => other,
    }
}

/// who a name in a line's words is: whoever of that name this tab has heard. a tag (`@name`, a reply's parent) a
/// tab never heard is the person another open tab did hear, with the colour and paint the other apps already draw
/// for them (a bare name stays this room's alone, as the site has it).
pub(crate) fn heard<'a>(
    app: &'a App,
    ch: &'a heatsync_core::Channel,
    p: heatsync_core::Platform,
    name: &str,
    at: bool,
) -> Option<&'a heatsync_core::namebook::Heard> {
    ch.names.find(p, name, at).or_else(|| {
        at.then(|| {
            app.channels
                .iter()
                .filter(|c| !std::ptr::eq(*c, ch))
                .find_map(|c| c.names.find(p, name, true))
        })
        .flatten()
    })
}

/// the paint a name inside a line's words wears: the paint of the chatter this tab heard by that name,
/// unless it is hidden here or is 7tv's with 7tv paints off (the rule `unpainted` applies to their own row).
/// borrowed from the cache; a name the tab has not heard, or a chatter with no paint (yet), has none.
pub(crate) fn shown_paint<'a>(
    app: &'a App,
    ch: &heatsync_core::Channel,
    p: heatsync_core::Platform,
    name: &str,
    at: bool,
) -> Option<&'a heatsync_core::paint::Paint> {
    let uid = heard(app, ch, p, name, at)?.uid.as_deref()?;
    let look = app.paints.cached(uid)?;
    if is_hidden(app, Some(uid)) || (!app.show.seventv && look.stv) {
        return None;
    }
    look.paint.as_ref()
}

/// is the paint of the chatter with this id hidden, here or on the account.
pub(crate) fn is_hidden(app: &App, uid: Option<&str>) -> bool {
    uid.is_some_and(|u| app.hidden_paints.contains(u) || app.acct_paints.contains(u))
}

/// tell the account a paint was hidden or shown again. a refusal is said; a hide the account would not
/// take (an older server, a full list) is kept on this machine instead, so it is never lost.
fn push(app: &App, id: String, hide: bool) {
    let Some(client) = app.hs.clone() else { return };
    let out = app.sync.0.clone();
    std::thread::spawn(move || {
        if let Err(why) = client.paint_hidden(&id, hide) {
            if crate::hsauth::is_logged_out(&why) {
                client.forget();
                let _ = out.send(crate::mutesync::Msg::LoggedOut);
            }
            if hide {
                let _ = out.send(crate::mutesync::Msg::PaintHereOnly(id));
            }
            let _ = out.send(crate::mutesync::Msg::Said(why));
        }
    });
}

/// toggle the paint of the chatter whose line the cursor is on.
pub(crate) fn toggle(app: &mut App) {
    let Some((id, name)) = crate::input::cursor_line(app)
        .filter(|m| m.note.is_none())
        .and_then(|m| Some((m.uid.clone()?, m.user.clone())))
    else {
        app.status = Some(tr("paintoff.none").into());
        return;
    };
    if is_hidden(app, Some(&id)) {
        app.hidden_paints.remove(&id);
        if app.acct_paints.remove(&id) {
            push(app, id, false);
        }
        app.status = Some(trf("paintoff.shown", &[("name", &name)]));
    } else if app.hs.is_some() && app.acct_paints.len() < HIDDEN_PAINTS_MAX {
        // a login: the account's list, so every app of the account hides it
        app.acct_paints.insert(id.clone());
        push(app, id, true);
        app.status = Some(trf("paintoff.hidden", &[("name", &name)]));
    } else if app.hs.is_none() && app.hidden_paints.len() < HIDDEN_PAINTS_MAX {
        app.hidden_paints.insert(id);
        app.status = Some(trf("paintoff.hidden", &[("name", &name)]));
    } else {
        // a full list says so rather than quietly forgetting the oldest
        app.status = Some(tr("paintoff.full").into());
    }
    crate::save_state(app);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::handle_key;
    use crate::paints::UserLook;
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use heatsync_core::Platform;

    fn key(a: &mut App, c: char) {
        handle_key(a, KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
    }

    fn app_with_a_chatter() -> App {
        let mut a = crate::special::tests::app();
        let mut m = crate::sendmark::stand_in(Platform::Twitch, "x_7", "bob", "hello", 1);
        m.extra.send = None;
        m.uid = Some("123".into());
        a.channels[0].record(m, 1);
        a.mode = crate::app::InputMode::Normal;
        a
    }

    #[test]
    fn p_in_the_message_cursor_hides_a_chatters_paint_and_again_shows_it() {
        let mut a = app_with_a_chatter();
        key(&mut a, 'v');
        key(&mut a, 'p');
        assert!(a.hidden_paints.contains("123"));
        assert!(a.status.as_deref().unwrap().contains("bob"));
        key(&mut a, 'p');
        assert!(a.hidden_paints.is_empty());
    }

    #[test]
    fn a_line_with_no_chatter_says_so_and_a_full_list_says_so() {
        let mut a = app_with_a_chatter();
        a.channels[0].messages[0].uid = None;
        key(&mut a, 'v');
        key(&mut a, 'p');
        assert!(a.hidden_paints.is_empty());
        assert_eq!(a.status.as_deref(), Some(tr("paintoff.none")));
        a.channels[0].messages[0].uid = Some("123".into());
        for i in 0..HIDDEN_PAINTS_MAX {
            a.hidden_paints.insert(format!("x{i}"));
        }
        key(&mut a, 'p');
        assert!(!a.hidden_paints.contains("123"));
        assert_eq!(a.status.as_deref(), Some(tr("paintoff.full")));
    }

    #[test]
    fn a_hidden_paint_leaves_a_plain_name_and_the_picked_colour_stays() {
        use heatsync_core::paint::Paint;
        let paint = Paint::from_heatsync(&serde_json::json!({"base": {"type": "linear",
            "angle": 90, "stops": [{"color": "#000000", "pos": 0}, {"color": "#ffffff", "pos": 100}]}}));
        assert!(paint.is_some());
        let look = UserLook {
            paint,
            color: Some("#00ff00".into()),
            ..Default::default()
        };
        let hidden: std::collections::BTreeSet<String> = ["123".to_string()].into();
        let drawn = |uid: Option<&str>| {
            let hide = uid.is_some_and(|u| hidden.contains(u));
            unpainted(Some(std::borrow::Cow::Borrowed(&look)), hide, false)
                .unwrap()
                .into_owned()
        };
        // a hidden chatter: no paint, the colour they picked stays
        let plain = drawn(Some("123"));
        assert!(plain.paint.is_none() && plain.color.as_deref() == Some("#00ff00"));
        // anyone else keeps theirs, and a line with no id never loses it
        assert!(drawn(Some("456")).paint.is_some());
        assert!(drawn(None).paint.is_some());
        // no look at all stays none
        assert!(unpainted(None, true, false).is_none());
    }

    /// the colours of the cells of the row naming `bob`, left to right over his name.
    fn name_colours(a: &App) -> Vec<ratatui::style::Color> {
        let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(60, 12)).unwrap();
        t.draw(|f| crate::draw::ui(f, a)).unwrap();
        let b = t.backend().buffer();
        for y in 0..12 {
            let row: String = (0..60).map(|x| b[(x, y)].symbol()).collect();
            if let Some(at) = row.find("bob") {
                return (at..at + 3).map(|x| b[(x as u16, y)].fg).collect();
            }
        }
        panic!("the name is on screen");
    }

    #[test]
    fn the_seventv_switch_turns_a_name_paint_off_on_screen_and_a_heatsync_paint_stays() {
        use heatsync_core::paint::Paint;
        let paint = Paint::from_7tv(
            &serde_json::json!({"function": "LINEAR_GRADIENT", "angle": 90, "repeat": false,
            "stops": [{"at": 0.0, "color": 0xff0000ffu32 as i32}, {"at": 1.0, "color": 0x0000ffffu32 as i32}]}),
        );
        assert!(paint.is_some());
        let look = |stv: bool| UserLook {
            paint: paint.clone(),
            stv,
            ..Default::default()
        };
        // a paint colours a name only where 24-bit colour is sent (the same gate the layout holds)
        if !crate::layout::truecolor() {
            return;
        }
        let mut a = app_with_a_chatter();
        a.paints.insert_for_test("123", look(true));
        let painted = name_colours(&a);
        a.show.seventv = false;
        let plain = name_colours(&a);
        assert_ne!(painted, plain, "the paint's colours are gone");
        assert!(
            plain.windows(2).all(|w| w[0] == w[1]),
            "a plain name is one colour: {plain:?}"
        );
        // a heatsync paint is not 7tv's: the switch leaves it
        let mut b = app_with_a_chatter();
        b.paints.insert_for_test("123", look(false));
        b.show.seventv = false;
        assert_eq!(name_colours(&b), painted);
    }

    #[test]
    fn seventv_paints_off_plain_names_only_the_7tv_ones() {
        use heatsync_core::paint::Paint;
        let paint = Paint::from_7tv(
            &serde_json::json!({"function": "SOLID", "color": 0xff0000ffu32 as i32}),
        );
        assert!(paint.is_some());
        let theirs = UserLook {
            paint: paint.clone(),
            stv: true,
            color: Some("#00ff00".into()),
            ..Default::default()
        };
        let ours = UserLook {
            stv: false,
            ..theirs.clone()
        };
        let drawn = |l: &UserLook, no_stv: bool| {
            unpainted(Some(std::borrow::Cow::Borrowed(l)), false, no_stv)
                .unwrap()
                .into_owned()
        };
        assert!(
            drawn(&theirs, false).paint.is_some(),
            "on: 7tv's paint shows"
        );
        let plain = drawn(&theirs, true);
        assert!(plain.paint.is_none() && plain.color.as_deref() == Some("#00ff00"));
        assert!(
            drawn(&ours, true).paint.is_some(),
            "a heatsync paint still shows"
        );
    }

    #[test]
    fn with_a_login_the_paint_is_hidden_on_the_account_list_and_shown_from_either() {
        use crate::hsauth::testkit::{client, Fake};
        use serde_json::json;
        let f = Fake::new(vec![
            Ok((
                200,
                json!({"settings": {"hiddenPaintUsers": ["9", "bad id/x"]}}),
            )),
            Ok((200, json!({"ok": true}))),
        ]);
        let mut a = app_with_a_chatter();
        a.hs = Some(client(&f));
        key(&mut a, 'v');
        key(&mut a, 'p');
        assert!(
            a.acct_paints.contains("123") && a.hidden_paints.is_empty(),
            "the account's list, not this machine's"
        );
        assert!(is_hidden(&a, Some("123")));
        let start = std::time::Instant::now();
        while f.seen.lock().unwrap().len() < 2
            && start.elapsed() < std::time::Duration::from_secs(5)
        {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let seen = f.seen.lock().unwrap();
        assert_eq!(seen[1].0, "PUT");
        assert_eq!(
            seen[1].3.as_ref().unwrap()["patches"]["hiddenPaintUsers"],
            json!(["9", "123"]),
            "read, one id added, the rest kept (an unsafe id is never sent back)"
        );
        drop(seen);
        // a paint hidden on this machine only (made with no login) shows again from the same key
        let mut b = app_with_a_chatter();
        b.hidden_paints.insert("123".into());
        key(&mut b, 'v');
        key(&mut b, 'p');
        assert!(!is_hidden(&b, Some("123")));
    }

    #[test]
    fn a_hide_the_account_will_not_take_is_kept_on_this_machine() {
        use crate::hsauth::testkit::{client, Fake};
        let f = Fake::new(vec![Ok((404, serde_json::json!({"error": "not found"})))]);
        let mut a = app_with_a_chatter();
        a.hs = Some(client(&f));
        key(&mut a, 'v');
        key(&mut a, 'p');
        let start = std::time::Instant::now();
        while !a.hidden_paints.contains("123")
            && start.elapsed() < std::time::Duration::from_secs(5)
        {
            std::thread::sleep(std::time::Duration::from_millis(10));
            crate::mutesync::drain(&mut a);
        }
        assert!(a.hidden_paints.contains("123"), "kept here, not lost");
        assert!(is_hidden(&a, Some("123")));
    }
}
