//! hint letters (`f`): every link and every name on screen gets a letter drawn over it, and typing that
//! letter opens it — the link in the browser, the name's card — the way a click does where the terminal
//! takes clicks. esc, or any key that is no letter on screen, ends it. the targets are the click map the
//! chat draw keeps (mouse.rs), so a letter and a click always mean the same thing.

use crate::app::App;
use crate::mouse::{Hit, What};
use crossterm::event::KeyCode;
use heatsync_core::i18n::tr;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

/// the letters, easiest first: the home row, then the rows above and below.
const LETTERS: &[u8] = b"asdfghjklqwertyuiopzxcvbnm";

/// each target on screen once (a link that wraps is one target), the newest line's first, left to right,
/// with its letter and the cell it is drawn on. past 26 targets the oldest go without one.
pub(crate) fn labels(hits: &[Hit]) -> Vec<(char, u16, u16, &What)> {
    // the × of the prediction row has its own key (X), and the send chips have theirs (alt+shift+1..6): a letter
    // over either would only be one more to learn
    let mut order: Vec<&Hit> = hits
        .iter()
        .filter(|h| !matches!(h.what, What::ClosePred(_) | What::Chip(_)))
        .collect();
    order.sort_by_key(|h| (std::cmp::Reverse(h.y), h.x0));
    let mut out: Vec<(char, u16, u16, &What)> = Vec::new();
    for h in order {
        if out.iter().any(|(_, _, _, w)| *w == &h.what) {
            continue;
        }
        let Some(&c) = LETTERS.get(out.len()) else {
            break;
        };
        out.push((c as char, h.x0, h.y, &h.what));
    }
    out
}

/// normal-mode `f`: the letters come up on the chat on screen.
pub(crate) fn start(app: &mut App) {
    app.hints = true;
    app.ask(tr("hints.prompt").into(), |a| a.hints);
}

/// a key while the letters are up: a letter on screen opens what it marks; anything else ends it.
pub(crate) fn key(app: &mut App, code: KeyCode) {
    app.hints = false;
    app.status = None;
    let KeyCode::Char(c) = code else { return };
    let picked = labels(&app.hits.borrow())
        .into_iter()
        .find(|(l, ..)| *l == c)
        .map(|(_, _, _, w)| match w {
            What::Link(u) => What::Link(u.clone()),
            What::Name(p, n) => What::Name(*p, n.clone()),
            What::ClosePred(id) => What::ClosePred(id.clone()),
            What::Chip(i) => What::Chip(*i),
        });
    match picked {
        Some(What::Link(url)) => crate::input::open_link(app, &url),
        Some(What::Name(p, user)) => crate::card::open_named_on(app, p, &user),
        Some(What::ClosePred(_) | What::Chip(_)) | None => {}
    }
}

/// draw the letters over the chat body `area` (reversed and bold, the way a tag is), each on the first cell
/// of what it marks.
pub(crate) fn draw(buf: &mut Buffer, area: Rect, hits: &[Hit]) {
    for (c, x, y, _) in labels(hits) {
        let at = (area.x.saturating_add(x), y);
        if at.0 < area.right() && (area.y..area.bottom()).contains(&y) {
            buf[at].set_char(c).set_style(crate::palette::TAG);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::app::{App, InputMode};
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use heatsync_core::Platform;
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;

    fn press(a: &mut App, c: KeyCode) {
        crate::input::handle_key(a, KeyEvent::new(c, KeyModifiers::NONE));
    }

    /// draw the app once (the click map is filled while drawing), the screen's rows as text.
    fn draw(a: &App) -> Vec<String> {
        let mut t = Terminal::new(TestBackend::new(50, 8)).unwrap();
        t.draw(|f| crate::draw::ui(f, a)).unwrap();
        let b = t.backend().buffer().clone();
        (0..8)
            .map(|y| (0..50).map(|x| b[(x, y)].symbol()).collect())
            .collect()
    }

    fn one_line() -> App {
        let mut a = crate::special::tests::app();
        let mut m =
            crate::sendmark::stand_in(Platform::Twitch, "x_7", "bob", "see https://a.com/x ok", 1);
        m.extra.send = None;
        a.channels[0].record(m, 1);
        a.focus = 0;
        a
    }

    #[test]
    fn f_letters_the_name_and_the_link_and_a_letter_opens_the_link() {
        let mut a = one_line();
        let before = draw(&a);
        assert!(
            before
                .iter()
                .any(|r| r.contains("bob: see https://a.com/x ok")),
            "{before:?}"
        );
        press(&mut a, KeyCode::Char('f'));
        assert!(a.hints);
        let up = draw(&a);
        // the name gets the first letter, the link the next, each over its own first cell
        assert!(
            up.iter().any(|r| r.contains("aob: see sttps://a.com/x ok")),
            "{up:?}"
        );
        press(&mut a, KeyCode::Char('s'));
        assert_eq!(crate::openurl::opened(), ["https://a.com/x"]);
        assert!(!a.hints, "a pick ends the letters");
        assert!(draw(&a).iter().any(|r| r.contains("bob: see https")));
    }

    #[test]
    fn a_name_letter_opens_the_card_and_esc_or_a_stray_key_ends_the_letters() {
        let mut a = one_line();
        press(&mut a, KeyCode::Char('f'));
        draw(&a);
        press(&mut a, KeyCode::Char('a'));
        assert_eq!(a.mode, InputMode::Card);
        let mut a = one_line();
        press(&mut a, KeyCode::Char('f'));
        draw(&a);
        press(&mut a, KeyCode::Esc);
        assert!(!a.hints && a.status.is_none());
        press(&mut a, KeyCode::Char('f'));
        draw(&a);
        press(&mut a, KeyCode::Char('z'));
        assert!(!a.hints, "no target has z: the letters go, nothing opens");
        assert_eq!(a.mode, InputMode::Normal);
        assert!(crate::openurl::opened().is_empty());
    }
}
