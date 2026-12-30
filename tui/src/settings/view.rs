//! the settings screen's picture: a title line, the rows under their section headers, and the selected
//! row's fine print at the bottom. the selected row is reversed; a name is plain, its value bold.

use super::rows::{self, Row, SECTIONS};
use crate::acctset::Mark;
use crate::app::App;
use crate::palette;
use heatsync_core::i18n::{tr, trf};
use ratatui::text::{Line, Span};
use unicode_width::UnicodeWidthStr;

/// lines of fine print kept at the bottom.
const NOTE_LINES: usize = 2;

fn pad(s: &str, w: usize) -> String {
    let fill = w.saturating_sub(s.width());
    format!("{s}{}", " ".repeat(fill))
}

/// what the value reads as: on and off in the person's language, every other word as the file spells it.
fn shown(word: &str) -> &str {
    match word {
        "on" => tr("input.state_on"),
        "off" => tr("input.state_off"),
        w => w,
    }
}

fn mark_of(app: &App, row: &Row) -> Mark {
    // a merged row is marked by its first stored key
    let (key, word) = rows::lead(app, row);
    let Some(pick) = crate::acctset::pick_of(key, &word) else {
        return Mark::None;
    };
    app.special.acct.mark(key, pick, app.hs.is_some())
}

/// the selected row's fine print: a bad value in the file, where the value comes from, how a change lands.
fn notes(app: &App, row: &Row) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some((_, v)) = app.settings.bad.iter().find(|(k, _)| *k == row.key) {
        parts.push(trf("settings.bad", &[("v", v)]));
    }
    match mark_of(app, row) {
        Mark::Synced => parts.push(tr("settings.synced_note").into()),
        Mark::Local => parts.push(tr("settings.local_note").into()),
        Mark::None => {}
    }
    if let Some(n) = row.note {
        parts.push(tr(n).into());
    }
    parts.join(" · ")
}

/// the whole screen, `w` x `h`.
pub(crate) fn lines(app: &App, w: u16, h: u16) -> Vec<Line<'static>> {
    let (w, h) = (w as usize, h as usize);
    let st = &app.settings;
    let mut head = vec![Span::styled(
        format!(" {} ", tr("settings.title")),
        palette::TAG,
    )];
    if st.typing || !st.filter.is_empty() {
        head.push(Span::styled(" /", palette::TEXT));
        head.push(Span::styled(st.filter.clone(), palette::TEXT));
        if st.typing {
            head.push(Span::styled("\u{2588}", palette::TEXT));
        }
    }
    let mut out = vec![Line::from(head)];

    let vis = super::visible(&st.filter);
    let reset = super::reset_rows(&st.filter);
    let cursor = st.cursor.min((vis.len() + reset).saturating_sub(1));
    let reset_name = tr("draw.h_reset");
    // the longest name, but never more than half the screen: a long translation is cut, not the value after it
    let name_w = rows::ROWS
        .iter()
        .map(|r| tr(r.label).width())
        .chain([reset_name.width()])
        .max()
        .unwrap_or(0)
        .min((w / 2).max(12));
    // wide enough for the longest word any row holds (`12h+seconds`), so the descriptions line up
    let value_w = rows::ROWS
        .iter()
        .flat_map(|r| rows::words(r.kind))
        .map(|w| shown(w).width())
        .max()
        .unwrap_or(0);
    let mark_w = [tr("settings.synced"), tr("settings.local")]
        .iter()
        .map(|s| s.width())
        .max()
        .unwrap_or(0);
    let desc_at = 1 + name_w + 1 + value_w + 1 + mark_w + 1;

    // every body line, with the one the cursor is on
    let mut body: Vec<Line<'static>> = Vec::new();
    let mut cursor_at = 0;
    let mut cursor_head = false;
    let mut section = usize::MAX;
    // reset first, above every section: enter (or `R`) asks before it changes anything
    if reset == 1 {
        let line = format!(" {} R", pad(reset_name, name_w));
        body.push(Line::from(if cursor == 0 {
            Span::styled(pad(&line, w), palette::SEL)
        } else {
            Span::styled(line, palette::TEXT)
        }));
    }
    for (i, r) in (reset..).zip(vis.iter()) {
        let first = r.section != section;
        if first {
            section = r.section;
            let (page, name) = SECTIONS[section];
            body.push(Line::from(Span::styled(
                format!(" {} \u{b7} {}", tr(page), tr(name)),
                palette::HEAD,
            )));
        }
        if i == cursor {
            cursor_at = body.len();
            cursor_head = first;
        }
        let word = rows::current(app, r.key);
        let mark = match mark_of(app, r) {
            Mark::Synced => tr("settings.synced"),
            Mark::Local => tr("settings.local"),
            Mark::None if st.bad.iter().any(|(k, _)| *k == r.key) => "!",
            Mark::None => "",
        };
        let name = pad(&crate::picker::clip(tr(r.label), name_w), name_w);
        let value = pad(shown(&word), value_w);
        let desc = crate::picker::clip(tr(r.desc), w.saturating_sub(desc_at));
        if i == cursor {
            let line = format!(" {name} {value} {} {desc}", pad(mark, mark_w));
            body.push(Line::from(Span::styled(pad(&line, w), palette::SEL)));
        } else {
            let mark_style = if mark == "!" {
                palette::WARN
            } else {
                palette::DIM
            };
            body.push(Line::from(vec![
                Span::styled(format!(" {name} "), palette::TEXT),
                Span::styled(format!("{value} "), palette::HEAD),
                Span::styled(format!("{} ", pad(mark, mark_w)), mark_style),
                Span::styled(desc, palette::DIM),
            ]));
        }
    }
    if vis.is_empty() && reset == 0 {
        body.push(Line::from(Span::styled(
            format!(" {}", tr("inventory.list_no_match")),
            palette::DIM,
        )));
    }

    // the window: as few lines scroll as the cursor needs, and a section's header stays with its first row
    let fine = if h > NOTE_LINES + 2 { NOTE_LINES } else { 0 };
    let room = h.saturating_sub(out.len() + fine);
    let mut top = st.top.get().min(body.len().saturating_sub(room));
    let want = cursor_at - usize::from(cursor_head);
    if want < top {
        top = want;
    } else if cursor_at >= top + room {
        top = cursor_at + 1 - room.max(1);
    }
    st.top.set(top);
    out.extend(body.into_iter().skip(top).take(room));

    if fine > 0 {
        while out.len() < h - fine {
            out.push(Line::raw(""));
        }
        let row = cursor.checked_sub(reset).and_then(|i| vis.get(i));
        let text = row.map(|r| notes(app, r)).unwrap_or_default();
        let mut shown = crate::keyhelp::wrap(&text, w.saturating_sub(2).max(8));
        shown.truncate(fine);
        for piece in shown {
            out.push(Line::from(Span::styled(format!(" {piece}"), palette::DIM)));
        }
    }
    out.truncate(h);
    out
}
