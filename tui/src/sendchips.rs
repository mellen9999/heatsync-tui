//! the box's send row on a merged tab: one chip per source, `[T] [K] [Y2]`, the site's strip. a chip is lit
//! (reverse, bold: the box's own tag look) when the line goes there and dim when it does not; one this
//! account cannot send on is struck through. the keys that flip them are `input::send` (alt+shift+1..6).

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

/// the row's spans: `[T]` `[K]` ..., one blank between. `from` = where the line being answered came from.
pub(crate) fn spans(
    app: &crate::app::App,
    ch: &Channel,
    from: Option<(heatsync_core::Platform, &str)>,
) -> Vec<Span<'static>> {
    let skip = crate::input::sits_out(app);
    let mut out = Vec::new();
    for c in ch.send_chips(&skip, &|p, n| app.streams.is_live(p, n), from) {
        // read from what the feeds last said (a poll), never from a key
        let off_air = c.platform == heatsync_core::Platform::Youtube
            && !app.live_tabs.is_on(c.platform, &c.name);
        out.push(Span::raw(" "));
        out.push(Span::styled(
            format!("[{}]", c.tag),
            look(&c, c.unlinked || off_air),
        ));
    }
    out
}
