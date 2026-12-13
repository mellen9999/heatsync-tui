//! a youtube stream says `connected` twice when the server learns the channel's name a moment after
//! the chat is joined (youtube's chat page leaves the owner out; the server asks youtube's oembed,
//! which can take seconds or never answer): first without the name, then with it and the title. the
//! second is the same news, better told: it relabels what is on screen (the tab, the line that said
//! `connected`) instead of printing a second line, as does a new title on the same video. a repeat
//! that tells nothing new prints nothing. any `connected` that names the channel labels the tab.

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
    /// the last `connected` with what it lacked, or a new title on the same video: relabel, no new
    /// line. `was` is the channel name the last one gave (empty: none); `owner` and `title` are
    /// what is known now, a field this one left out kept from the last.
    Named {
        was: String,
        owner: String,
        title: String,
    },
    /// the last `connected` again: nothing.
    Nothing,
}

/// what one `connected` said: the video, the channel name, the title.
type Heard = (String, String, String);

/// the last `connected` each youtube tab heard on this connection.
#[derive(Default)]
pub(crate) struct Connected {
    by: HashMap<String, Heard>,
}

impl Connected {
    /// a status for the tab `key` came in. any other status forgets the tab's `connected`, so the
    /// next one (a stream starting again) is news.
    pub(crate) fn judge(
        &mut self,
        key: &str,
        status: &str,
        video: &str,
        owner: &str,
        title: &str,
    ) -> Said {
        let k = key.to_ascii_lowercase();
        if status != "connected" {
            self.by.remove(&k);
            return Said::Line;
        }
        if !self.by.contains_key(&k) && self.by.len() >= MAX {
            return Said::Line;
        }
        let heard: Heard = (video.to_string(), owner.to_string(), title.to_string());
        let Some((v, o, t)) = self.by.get(&k).cloned() else {
            self.by.insert(k, heard);
            return Said::Line;
        };
        let differ = |was: &str, is: &str| !was.is_empty() && !is.is_empty() && was != is;
        // another video, another channel name, or another title where no video says it is the same
        // stream: another stream on the tab
        let blind = v.is_empty() && video.is_empty();
        if differ(&v, video) || differ(&o, owner) || (blind && differ(&t, title)) {
            self.by.insert(k, heard);
            return Said::Line;
        }
        // the same stream: what this one leaves out, the last one said
        let keep = |is: &str, was: &str| if is.is_empty() { was } else { is }.to_string();
        let now: Heard = (keep(video, &v), keep(owner, &o), keep(title, &t));
        if now == (v, o.clone(), t) {
            return Said::Nothing;
        }
        self.by.insert(k, now.clone());
        Said::Named {
            was: o,
            owner: now.1,
            title: now.2,
        }
    }

    /// a tab was left: its next `connected` is news.
    pub(crate) fn forget(&mut self, key: &str) {
        self.by.remove(&key.to_ascii_lowercase());
    }
}

/// a `connected` on its way to the screen.
#[derive(Debug)]
pub(crate) struct Named {
    pub key: String,
    /// the channel name the last `connected` gave, when this one retells it (see [`Said::Named`]);
    /// `None` = news, its line goes in.
    pub was: Option<String>,
    pub owner: String,
    pub title: String,
    /// its line, for news, or a tab whose last `connected` line is gone (scrolled out).
    pub line: Option<ChatLine>,
}

/// the youtube tab named by the key shows the channel's name, and its line that said `connected`
/// says it with the name and the title now (news goes in as a line). `now` is the feed's clock.
pub(crate) fn relabel(app: &mut App, named: Named, now: u64) {
    let Named {
        key,
        was,
        owner,
        title,
        line,
    } = named;
    let said = was.as_deref().map(yt_connected);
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
        let Some(said) = &said else {
            continue;
        };
        let was = c.messages.iter_mut().rev().take(LOOK_BACK).find(|m| {
            m.platform == Platform::Youtube
                && m.user.is_empty()
                && m.extra.channel.eq_ignore_ascii_case(&key)
                && m.note
                    .as_ref()
                    .is_some_and(|n| n.kind == NoteKind::Notice && &n.what == said)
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
        for l in line
            .map(|l| crate::feed::route(app, l, now))
            .unwrap_or_default()
        {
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
        let told = |was: &str, owner: &str, title: &str| Said::Named {
            was: was.into(),
            owner: owner.into(),
            title: title.into(),
        };
        let named = |was: &str| match was {
            "" => told("", "Peanut", "games"),
            _ => told(was, "Peanut", "games 2"),
        };
        assert_eq!(c.judge("vid", "connected", "vid", "", ""), Said::Line);
        assert_eq!(
            c.judge("VID", "connected", "vid", "Peanut", "games"),
            named("")
        );
        assert_eq!(
            c.judge("vid", "connected", "vid", "Peanut", "games"),
            Said::Nothing
        );
        // a new title on the same video is told in place
        assert_eq!(
            c.judge("vid", "connected", "vid", "Peanut", "games 2"),
            named("Peanut")
        );
        // one that leaves the title or the name out takes nothing away
        assert_eq!(
            c.judge("vid", "connected", "vid", "Peanut", ""),
            Said::Nothing
        );
        assert_eq!(c.judge("vid", "connected", "vid", "", ""), Said::Nothing);
        assert_eq!(
            c.judge("vid", "connected", "", "", "games 2"),
            Said::Nothing
        );
        // another channel name is another stream
        assert_eq!(c.judge("vid", "connected", "vid", "Other", "x"), Said::Line);
        assert_eq!(
            c.judge("vid", "connected", "vid", "Peanut", "games 2"),
            Said::Line
        );
        // as is the one after it went away
        assert_eq!(c.judge("vid", "ended", "vid", "", ""), Said::Line);
        assert_eq!(
            c.judge("vid", "connected", "vid", "Peanut", "other"),
            Said::Line
        );
        // a name with no title, then the title
        assert_eq!(c.judge("@h", "connected", "v1", "H", ""), Said::Line);
        assert_eq!(
            c.judge("@h", "connected", "v1", "H", "t"),
            told("H", "H", "t")
        );
        // another video on a handle is another stream, and so is another title where the video is not known
        assert_eq!(c.judge("@h", "connected", "v2", "H", "t"), Said::Line);
        assert_eq!(c.judge("@g", "connected", "", "G", "a"), Said::Line);
        assert_eq!(c.judge("@g", "connected", "", "G", "b"), Said::Line);
        // a tab left and joined again says it again
        c.forget("@H");
        assert_eq!(c.judge("@h", "connected", "v2", "H", "t"), Said::Line);
    }

    #[test]
    fn past_its_bound_every_connected_is_a_line() {
        let mut c = Connected::default();
        for i in 0..MAX {
            c.judge(&format!("v{i}"), "connected", "", "", "");
        }
        assert_eq!(c.judge("extra", "connected", "", "", ""), Said::Line);
        assert_eq!(c.judge("extra", "connected", "", "", ""), Said::Line);
    }
}
