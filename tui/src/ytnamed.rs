//! a youtube stream says `connected` twice when the server learns the channel's name a moment after
//! the chat is joined (youtube's chat page leaves the owner out; the server asks youtube's oembed,
//! which can take seconds or never answer): first without the name, then with it and the title. the
//! second is the same news, better told: it relabels what is on screen (the tab, the line that said
//! `connected`) instead of printing a second line. a repeat that tells nothing new prints nothing.

use std::collections::HashMap;

use heatsync_core::proto::{yt_connected, ChatLine};
use heatsync_core::ytname::{kind, Kind};
use heatsync_core::{NoteKind, Platform};

use crate::app::App;

/// youtube tabs remembered at most (a tab past it says every `connected` as a line).
const MAX: usize = 64;
/// how far back in a tab the line to relabel is looked for: it is a moment old.
const LOOK_BACK: usize = 500;

/// what a status that came in should do on screen.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Said {
    /// show its line.
    Line,
    /// the last `connected` with what it lacked: relabel, no new line. `was` is the channel name
    /// the last one gave (empty: none).
    Named { was: String },
    /// the last `connected` again: nothing.
    Nothing,
}

/// the last `connected` (channel name, title) each youtube tab heard on this connection.
#[derive(Default)]
pub(crate) struct Connected {
    by: HashMap<String, (String, String)>,
}

impl Connected {
    /// a status for the tab `key` came in. any other status forgets the tab's `connected`, so the
    /// next one (a stream starting again) is news.
    pub(crate) fn judge(&mut self, key: &str, status: &str, owner: &str, title: &str) -> Said {
        let k = key.to_ascii_lowercase();
        if status != "connected" {
            self.by.remove(&k);
            return Said::Line;
        }
        if !self.by.contains_key(&k) && self.by.len() >= MAX {
            return Said::Line;
        }
        let now = (owner.to_string(), title.to_string());
        match self.by.insert(k, now.clone()) {
            None => Said::Line,
            Some(was) if was == now => Said::Nothing,
            // what it said before still holds, this one only adds to it
            Some((o, t)) if (o.is_empty() || o == now.0) && (t.is_empty() || t == now.1) => {
                Said::Named { was: o }
            }
            // another name or title: another stream on the tab
            Some(_) => Said::Line,
        }
    }

    /// a tab was left: its next `connected` is news.
    pub(crate) fn forget(&mut self, key: &str) {
        self.by.remove(&key.to_ascii_lowercase());
    }
}

/// a `connected` that adds the channel's name or the title to the last one (see [`Said::Named`]).
#[derive(Debug)]
pub(crate) struct Named {
    pub key: String,
    /// the channel name the last `connected` gave.
    pub was: String,
    pub owner: String,
    pub title: String,
    /// its line, for a tab whose last `connected` line is gone (scrolled out).
    pub line: Option<ChatLine>,
}

/// the youtube tab named by the key shows the channel's name, and its line that said `connected`
/// says it with the name and the title now. `now` is the feed's clock, for a line that goes in new.
pub(crate) fn relabel(app: &mut App, named: Named, now: u64) {
    let Named {
        key,
        was,
        owner,
        title,
        line,
    } = named;
    let said = yt_connected(&was);
    let mut told = false;
    for c in app
        .channels
        .iter_mut()
        .filter(|c| c.matches(Platform::Youtube, &key))
    {
        let named_by_key = c.platform == Platform::Youtube && c.name.eq_ignore_ascii_case(&key);
        if named_by_key && kind(&c.name) != Kind::Handle && !owner.is_empty() {
            c.owner.clone_from(&owner);
        }
        let was = c.messages.iter_mut().rev().take(LOOK_BACK).find(|m| {
            m.platform == Platform::Youtube
                && m.user.is_empty()
                && m.extra.channel.eq_ignore_ascii_case(&key)
                && m.note
                    .as_ref()
                    .is_some_and(|n| n.kind == NoteKind::Notice && n.what == said)
        });
        if let Some(m) = was {
            if let Some(n) = m.note.as_mut() {
                n.what = yt_connected(&owner);
            }
            m.text.clone_from(&title);
            told = true;
        }
    }
    if !told {
        if let Some(l) = line {
            crate::feed::deliver(app, l, now);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_connected_that_adds_the_name_relabels_and_a_repeat_says_nothing() {
        let mut c = Connected::default();
        assert_eq!(c.judge("vid", "connected", "", ""), Said::Line);
        assert_eq!(
            c.judge("VID", "connected", "Peanut", "games"),
            Said::Named { was: String::new() }
        );
        assert_eq!(
            c.judge("vid", "connected", "Peanut", "games"),
            Said::Nothing
        );
        // another stream on the tab is news
        assert_eq!(c.judge("vid", "connected", "Peanut", "other"), Said::Line);
        // as is the one after it went away
        assert_eq!(c.judge("vid", "ended", "", ""), Said::Line);
        assert_eq!(c.judge("vid", "connected", "Peanut", "other"), Said::Line);
        // a name with no title, then the title
        assert_eq!(c.judge("@h", "connected", "H", ""), Said::Line);
        assert_eq!(
            c.judge("@h", "connected", "H", "t"),
            Said::Named { was: "H".into() }
        );
        // a tab left and joined again says it again
        c.forget("@H");
        assert_eq!(c.judge("@h", "connected", "H", "t"), Said::Line);
    }

    #[test]
    fn past_its_bound_every_connected_is_a_line() {
        let mut c = Connected::default();
        for i in 0..MAX {
            c.judge(&format!("v{i}"), "connected", "", "");
        }
        assert_eq!(c.judge("extra", "connected", "", ""), Said::Line);
        assert_eq!(c.judge("extra", "connected", "", ""), Said::Line);
    }
}
