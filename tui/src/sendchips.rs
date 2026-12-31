//! the box's send row on a merged tab: one chip per source, `[T] [K] [Y2]`, the site's strip. a chip is lit
//! (reverse, bold: the box's own tag look) when the line goes there and dim when it does not; one this
//! account cannot send on is struck through. the keys that flip them are `input::send` (alt+shift+1..6).

use crate::boxpics::BoxPic;
use crate::palette;
use heatsync_core::{Channel, SendChip};
use ratatui::style::Modifier;
use ratatui::text::Span;

/// how one chip is drawn. `struck` = the line cannot go there: no way to send on its platform, or a youtube
/// channel that is not on air (the site's rule, utils/youtube-leg.js `ytLegOff`). a strike is an attribute, so
/// the chip keeps its width.
fn look(c: &SendChip, struck: bool) -> ratatui::style::Style {
    let base = if c.on { palette::TAG } else { palette::DIM_TAG };
    if struck {
        base.add_modifier(Modifier::CROSSED_OUT)
    } else {
        base
    }
}

/// the chip row: its spans, the logos in them to place, and where each chip stands.
pub(crate) struct Row {
    /// `[T]` `[K]` ..., a blank before each. a chip drawn as its logo is held cells (`boxpics::held`)
    pub(crate) spans: Vec<Span<'static>>,
    /// the logos that are built, in the order their held cells stand in `spans`
    pub(crate) pics: Vec<BoxPic>,
    /// each chip's place among the tab's chips and the columns it covers, from the row's first span
    pub(crate) at: Vec<(usize, std::ops::Range<u16>)>,
}

/// the pictures a frame must have to spare for the chips' logos inside tmux (a tab holds at most six chips), taken
/// from the frame's cap before anything else is: a cap with less keeps the letters, so the claim cannot miss
pub(crate) const ROOM: usize = 8;

/// twitch's and kick's chips are their logo where the terminal draws pictures (youtube's icon is drawn only where
/// it links to a video, and a chip is no link: its letter stays), but never where pictures are written at the
/// cursor (see the check inside). `Some((key, cells))` = this chip is a logo now.
fn logo_of(app: &crate::app::App, p: heatsync_core::Platform) -> Option<(String, u16)> {
    use crate::emote::{logo, render::mark_key};
    if !app.badges.on() || p == heatsync_core::Platform::Youtube {
        return None;
    }
    let crate::layout::EmoteMode::Term(store) = crate::draw::emote_mode(app) else {
        return None;
    };
    // a picture that ends on the screen's last row scrolls the whole screen on the terminals that write pictures
    // at the cursor (sixel, iterm2, tmux's own sixel), and the box's row IS the last row: keeping a blank row
    // under the box to dodge it pushed the bar up a line the moment `i` was pressed. the bar never moves, so
    // those terminals keep the letters; cell-drawn pictures (kitty, halfblocks) never move the cursor
    if store.leaves_cursor_below() {
        return None;
    }
    let (cw, ch) = store.cell_px();
    // inside tmux's own sixel the pictures are counted: a frame this short of them keeps the letters
    if store.picture_cap().is_some_and(|c| c < ROOM) || !logo::fits(ch) {
        return None;
    }
    let key = mark_key(logo::url(p));
    let w = store.cells(&key).unwrap_or_else(|| logo::cells(p, cw, ch));
    Some((key, w))
}

/// the row's chips: a blank and a chip for each. `from` = where the line being answered came from.
pub(crate) fn row(
    app: &crate::app::App,
    ch: &Channel,
    from: Option<(heatsync_core::Platform, &str)>,
) -> Row {
    use unicode_width::UnicodeWidthStr;
    let skip = crate::input::sits_out(app);
    let mut out = Row {
        spans: Vec::new(),
        pics: Vec::new(),
        at: Vec::new(),
    };
    let mut at = 0usize;
    for (i, c) in ch
        .send_chips(&skip, &|p, n| app.streams.is_live(p, n), from)
        .into_iter()
        .enumerate()
    {
        // read from the feed's last word (not live, ended), never from a key
        let off_air =
            c.platform == heatsync_core::Platform::Youtube && app.live_tabs.is_off_air(&c.name);
        let style = look(&c, c.unlinked || off_air);
        out.spans.push(Span::raw(" "));
        at += 1;
        let from = at;
        match logo_of(app, c.platform) {
            Some((key, w)) => {
                // the logo, then the channel's number when the tab reads several of the platform (`[T2]`)
                let ready = crate::draw::emote_mode(app).cells(&key).is_some();
                if ready {
                    out.spans.push(crate::boxpics::held(w, style));
                    out.pics.push(BoxPic {
                        lo: usize::MAX,
                        hi: usize::MAX,
                        key,
                        w,
                    });
                } else {
                    // until it lands: the letter in the first cell, the rest blank, so the chip never changes size
                    crate::draw::emote_mode(app).want(&key);
                    let letter = c.platform.letter().to_string();
                    out.spans.push(Span::styled(letter, style));
                    out.spans
                        .push(Span::styled(" ".repeat(usize::from(w) - 1), style));
                }
                let num: String = c.tag.chars().skip(1).collect();
                at += usize::from(w) + num.width();
                if !num.is_empty() {
                    out.spans.push(Span::styled(num, style));
                }
            }
            None => {
                let text = format!("[{}]", c.tag);
                at += text.width();
                out.spans.push(Span::styled(text, style));
            }
        }
        out.at.push((i, from as u16..at as u16));
    }
    out
}

/// where each chip stands on the box's first row, as cells from the row's left edge: its place among the
/// tab's chips and the columns it covers. `lead` = the cells before the first chip's blank (vi's mode tag).
pub(crate) fn cells(
    app: &crate::app::App,
    ch: &Channel,
    lead: usize,
) -> Vec<(usize, std::ops::Range<u16>)> {
    row(app, ch, None)
        .at
        .into_iter()
        .map(|(i, r)| (i, r.start + lead as u16..r.end + lead as u16))
        .collect()
}
