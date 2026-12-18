//! hide (or show again) one chatter's name paint from the message cursor, `v p`. the paint is the colour
//! effect heatsync and 7tv give a name; some people find a few of them too loud. the choice is this
//! machine's (`hidden_paints` in the config): a plain name stays, and so does a colour the person picked.

use heatsync_core::i18n::{tr, trf};

use crate::app::App;
use crate::config::HIDDEN_PAINTS_MAX;

/// a chatter's look as it draws: without its paint when this machine hid it. what else the look holds
/// (the picked colour, the badge, the flame) stays.
pub(crate) fn unpainted<'a>(
    look: Option<std::borrow::Cow<'a, crate::paints::UserLook>>,
    uid: Option<&str>,
    hidden: &std::collections::BTreeSet<String>,
) -> Option<std::borrow::Cow<'a, crate::paints::UserLook>> {
    match look {
        Some(l) if l.paint.is_some() && uid.is_some_and(|u| hidden.contains(u)) => {
            Some(std::borrow::Cow::Owned(crate::paints::UserLook {
                paint: None,
                ..l.into_owned()
            }))
        }
        other => other,
    }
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
    if app.hidden_paints.remove(&id) {
        app.status = Some(trf("paintoff.shown", &[("name", &name)]));
    } else if app.hidden_paints.len() < HIDDEN_PAINTS_MAX {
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
        let mut m = crate::sendmark::stand_in(Platform::Twitch, "xqc", "bob", "hello", 1);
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
            unpainted(Some(std::borrow::Cow::Borrowed(&look)), uid, &hidden)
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
        assert!(unpainted(None, Some("123"), &hidden).is_none());
    }
}
