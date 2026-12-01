//! a draft per tab: what you typed in a tab (and the line you were replying to) is still there when you
//! come back to it. leaving a tab parks the box under that tab's name; arriving brings its own back, or a
//! clear box. sending empties the box, so nothing is parked for it. a tab that closed takes its draft with it.

use crate::app::App;
use crate::pager::TabId;
use std::collections::HashMap;

/// parked drafts are no more than this many (the tabs a person has open are far fewer).
const MAX: usize = 64;

/// text and reply target of one parked draft.
type Draft = (String, Option<(String, String)>);

#[derive(Default)]
pub(crate) struct Drafts(HashMap<TabId, Draft>);

impl Drafts {
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.0.len()
    }

    #[cfg(test)]
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// the box has just moved from tab `from` to the focused one: park its draft, bring the other's.
pub(crate) fn swap(app: &mut App, from: TabId) {
    let to = crate::pager::tab_id(app);
    let text = app.line.text();
    let reply = app.reply.take();
    if text.is_empty() && reply.is_none() {
        app.drafts.0.remove(&from);
    } else if app.drafts.0.len() < MAX || app.drafts.0.contains_key(&from) {
        app.drafts.0.insert(from, (text, reply));
    }
    // a tab that is gone has no draft to come back to
    let open: Vec<TabId> = (0..app.channels.len())
        .map(|i| {
            let c = &app.channels[i];
            Some((c.kind, c.name.clone(), c.platform))
        })
        .collect();
    app.drafts.0.retain(|k, _| open.contains(k));
    app.line.reset();
    if let Some((text, reply)) = app.drafts.0.remove(&to) {
        app.line.replace_range(0, 0, &text);
        app.reply = reply;
    }
    app.tab_pick = None;
}

#[cfg(test)]
mod tests;
