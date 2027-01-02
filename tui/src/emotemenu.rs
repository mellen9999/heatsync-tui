//! `e` in the message cursor: a menu for the emotes on the line under it. h and l (or tab) pick one of them;
//! y copies its name, o opens its page on its provider's site, a saves it to your emotes, r renames it
//! (yours), x removes it (yours), b blocks it, esc closes. add, rename and remove are the `/emote` commands,
//! so the account's own rules (slot limits, one emote a name) answer them. nothing here calls out by itself:
//! the page opens in your browser, the rest is a heatsync login's own calls.

use crossterm::event::{KeyCode, KeyEvent};
use heatsync_core::emote::{emotes_in, Emote};
use heatsync_core::i18n::{tr, trf};
use heatsync_core::law::key_of;
use heatsync_core::mark::same_picture;
use heatsync_core::slash::EmoteOp;
use ratatui::text::Span;

use crate::app::{App, InputMode};
use crate::palette;
use crate::shelf::Pinned;

/// the emotes of the line the menu was opened on, and the one it points at.
pub(crate) struct Menu {
    emotes: Vec<Emote>,
    at: usize,
}

impl Menu {
    /// a menu on these emotes, for the footer's tests.
    #[cfg(test)]
    pub(crate) fn stand_in(emotes: Vec<Emote>) -> Menu {
        Menu { emotes, at: 0 }
    }

    fn current(&self) -> &Emote {
        &self.emotes[self.at]
    }

    /// `name 1/2` for the footer: the emote and, when the line has several, which of them.
    pub(crate) fn head(&self) -> String {
        let n = self.emotes.len();
        if n > 1 {
            format!("{} {}/{n}", self.current().name, self.at + 1)
        } else {
            self.current().name.clone()
        }
    }

    /// where it comes from, in the words the box's label uses (`EmoteSet::source_of`); empty when nothing says.
    pub(crate) fn source(&self, app: &App) -> String {
        app.set_here().source_of(self.current(), &app.inventory)
    }
}

/// `e`: open the menu on the line under the cursor. a line with no emote says so.
pub(crate) fn open(app: &mut App) {
    let Some(m) = crate::input::cursor_line(app) else {
        return;
    };
    let Some(set) = app.emotes.get(app.focus) else {
        return;
    };
    let emotes: Vec<Emote> = emotes_in(&m.text, set, m.refs())
        .into_iter()
        // a cheer's picture is twitch's art for a bits word, not an emote anyone owns or blocks
        .filter(|e| e.provider != "cheer")
        .collect();
    if emotes.is_empty() {
        app.status = Some(tr("emote.menu_none").into());
        return;
    }
    app.status = None;
    app.emote_menu = Some(Menu { emotes, at: 0 });
}

/// in your emotes: this word and this picture. the room draws yours at its own size and format, and the
/// account files a saved row under where it was saved from (`extension`, with the server's hash as its id),
/// so the picture the address names is what says it is the same one.
fn yours(app: &App, e: &Emote) -> bool {
    app.inventory.iter().any(|h| {
        (h.name == e.name && (h.url == e.url || same_picture(h, e))) || key_of(h) == key_of(e)
    })
}

/// is the emote the menu points at one of yours: the footer offers rename and remove for one, save for one that is not.
pub(crate) fn mine(app: &App) -> bool {
    app.emote_menu
        .as_ref()
        .is_some_and(|m| yours(app, m.current()))
}

/// a key while the menu is up. it takes every key.
pub(crate) fn key(app: &mut App, k: KeyEvent) {
    let Some(menu) = app.emote_menu.as_mut() else {
        return;
    };
    let n = menu.emotes.len();
    match k.code {
        KeyCode::Char('l') | KeyCode::Right | KeyCode::Tab => menu.at = (menu.at + 1) % n,
        KeyCode::Char('h') | KeyCode::Left | KeyCode::BackTab => menu.at = (menu.at + n - 1) % n,
        KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('e') => app.emote_menu = None,
        KeyCode::Char(c @ ('y' | 'o' | 'a' | 'r' | 'x' | 'b' | 'f')) => {
            let e = menu.current().clone();
            app.emote_menu = None;
            act(app, c, e);
        }
        _ => {}
    }
}

fn act(app: &mut App, what: char, e: Emote) {
    match what {
        'y' => crate::copyto::put(app, &e.name, tr("copy.name")),
        'o' => match heatsync_core::catalog::page(&e.provider, &e.id) {
            Some(url) => crate::input::open_link(app, &url),
            None => app.status = Some(tr("emote.page_none").into()),
        },
        'a' => crate::inventory::emote_cmd_drawn(app, EmoteOp::Add(e.name.clone()), Some(e)),
        'r' | 'x' if !yours(app, &e) => {
            app.status = Some(trf("inventory.not_yours", &[("name", &e.name)]));
        }
        'r' => {
            // the new name is typed in the box: `/emote mv <old> ` and the cursor at its end
            app.mode = InputMode::Insert;
            app.line.reset();
            app.line
                .replace_range(0, 0, &format!("/emote mv {} ", e.name));
            app.line.focus();
            app.status = None;
        }
        'x' => crate::inventory::emote_cmd(app, EmoteOp::Rm(e.name)),
        // the same favorites the emote list keeps: one store, this machine's, the account's behind it
        'f' => {
            let words = match crate::shelf::toggle(app, &e) {
                Pinned::Added => "emotes.pinned",
                Pinned::Removed => "emotes.unpinned",
            };
            app.status = Some(trf(words, &[("name", &e.name)]));
        }
        _ => app.status = crate::blocks::block_emote(app, &e),
    }
}

/// what `f` would do to the emote the menu points at: the footer's word for it.
pub(crate) fn fav_words(app: &App) -> &'static str {
    match app.emote_menu.as_ref() {
        Some(m) if crate::shelf::pinned(app, m.current()) => "draw.h_unfavorite",
        _ => "draw.h_favorite",
    }
}

/// the footer while the menu is up: which emote, its source as a plate in the source's colour, and what each key
/// does. the words are the line's own (`source_of`).
pub(crate) fn footer(app: &App, menu: &Menu) -> Vec<Span<'static>> {
    let mut spans = vec![Span::styled(format!(" {} ", menu.head()), palette::TAG)];
    let word = menu.source(app);
    if !word.is_empty() {
        spans.push(Span::raw(" "));
        spans.push(crate::boxpics::source_plate(&word));
    }
    spans.push(Span::raw("  "));
    spans
}
