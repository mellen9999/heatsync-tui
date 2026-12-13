//! `o` (the picker) and `/open <channel>`: look at a stream by adding it as a tab, the way the explicit
//! add does (it is focused and saved; `x` closes it). a tab that already covers the channel is just
//! selected. a token with a part that names nothing is refused whole, never half-opened.

use crate::app::App;
use crate::{input, parse_sub, parse_tab};
use heatsync_core::i18n::trf;

pub(crate) fn open(app: &mut App, tok: &str) {
    // every `+`-joined feed of the token (the config's `channels=` is read by config::parse_channels, which also checks it)
    let subs = parse_tab(tok);
    let unnamed = tok
        .split(|c: char| c == '+' || c.is_whitespace())
        .filter(|s| !s.trim().is_empty())
        .any(|s| parse_sub(s.trim()).1.is_empty());
    if subs.is_empty() || unnamed {
        app.status = Some(trf("open.bad", &[("name", tok.trim())]));
        return;
    }
    input::open_channel(app, tok);
}

#[cfg(test)]
mod tests;
