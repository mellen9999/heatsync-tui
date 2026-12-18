//! search in chat: `/` in normal mode. the tab shows only the lines that match while it is up,
//! hits in reverse video; enter keeps it (n / N walk the matches), esc clears it and puts the
//! view back where it was. the desktop's rule (app/find.rs, model/find.rs), minus its regex
//! form: a `/pattern/` is read as plain text here.
//!   @name    one person's lines (their name starts with it)
//!   anything else   a substring over the name and the words
//! plain forms ignore case; the term is cut at 128 characters.

use heatsync_core::modlog::{self, Kind};
use heatsync_core::Message;
use ratatui::style::Modifier;
use ratatui::text::Span;
use std::ops::Range;

const MAX_TERM: usize = 128;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Find {
    /// lowercased.
    term: String,
    /// `@name`: people, not words.
    user: bool,
    /// the mod log tab's action, when one is picked: only rows of that kind pass.
    action: Option<Kind>,
}

impl Find {
    /// `None` = nothing to look for (empty, or a bare `@`).
    pub(crate) fn compile(q: &str) -> Option<Find> {
        let q = q.trim();
        let (user, t) = match q.strip_prefix('@') {
            Some(rest) => (true, rest.trim()),
            None => (false, q),
        };
        let term: String = t.chars().take(MAX_TERM).collect::<String>().to_lowercase();
        (!term.is_empty()).then_some(Find {
            term,
            user,
            action: None,
        })
    }

    pub(crate) fn test(&self, m: &Message) -> bool {
        // a mod log row: the action exactly, the word in who it was done to or in the room
        if let Some(kind) = m.extra.act {
            if self.user {
                return self.action.is_none_or(|a| a == kind)
                    && m.user.to_lowercase().starts_with(&self.term);
            }
            let room = crate::modtab::room_of(m);
            return modlog::keep(kind, &m.user, &room, self.action, &self.term);
        }
        let user = m.user.to_lowercase();
        if self.user {
            return user.starts_with(&self.term);
        }
        user.contains(&self.term) || m.text.to_lowercase().contains(&self.term)
    }

    /// where the term sits in `s` (byte ranges into `s`), for reverse video. `@name` lights the name.
    fn spans(&self, s: &str) -> Vec<Range<usize>> {
        if self.term.is_empty() {
            return Vec::new();
        }
        // a fold that changes the byte length cannot be mapped back: light nothing
        let low = s.to_lowercase();
        if low.len() != s.len() {
            return Vec::new();
        }
        low.match_indices(&self.term)
            .map(|(i, m)| i..i + m.len())
            .filter(|r| s.is_char_boundary(r.start) && s.is_char_boundary(r.end))
            .collect()
    }

    /// light the hits in a row's spans: each span is cut around them, the hit reversed.
    pub(crate) fn light(&self, spans: Vec<Span<'static>>) -> Vec<Span<'static>> {
        let mut out = Vec::with_capacity(spans.len());
        for sp in spans {
            let hits = self.spans(&sp.content);
            if hits.is_empty() {
                out.push(sp);
                continue;
            }
            let mut at = 0;
            for h in hits {
                if h.start > at {
                    out.push(Span::styled(sp.content[at..h.start].to_string(), sp.style));
                }
                out.push(Span::styled(
                    sp.content[h.clone()].to_string(),
                    sp.style.add_modifier(Modifier::REVERSED),
                ));
                at = h.end;
            }
            if at < sp.content.len() {
                out.push(Span::styled(sp.content[at..].to_string(), sp.style));
            }
        }
        out
    }
}

/// the search as the app holds it.
#[derive(Default)]
pub(crate) struct Search {
    /// what is typed (while typing) or was kept.
    pub(crate) query: String,
    /// the compiled query, while a search is up (typing or kept).
    pub(crate) on: Option<Find>,
    /// where the view was when `/` opened it, to put back on esc.
    pub(crate) from: Option<u64>,
    /// "3/10" after an `n`, or "no match".
    pub(crate) note: String,
    /// the mod log tab's action (ban, timeout, delete), none = all.
    pub(crate) action: Option<Kind>,
}

impl Search {
    pub(crate) fn set(&mut self, q: &str) {
        self.query = q.to_string();
        self.rebuild();
    }

    /// the next action: all, ban, timeout, delete, all.
    pub(crate) fn cycle_action(&mut self) {
        self.action = modlog::cycle(self.action);
        self.rebuild();
    }

    /// the compiled search from the word and the action: an action alone is a search too.
    fn rebuild(&mut self) {
        let action = self.action;
        self.on = Find::compile(&self.query)
            .or_else(|| {
                action.map(|_| Find {
                    term: String::new(),
                    user: false,
                    action: None,
                })
            })
            .map(|f| Find { action, ..f });
    }

    pub(crate) fn clear(&mut self) {
        *self = Search::default();
    }
}

#[cfg(test)]
mod tests;
