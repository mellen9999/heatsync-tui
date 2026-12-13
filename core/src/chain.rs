//! reply threads (the desktop's model/chain.rs, the extension's walkThreadMembers): the lines
//! of one reply chain, found in a tab's own buffer. a line knows the one it answers (`parent`)
//! and the first line of its chain (`root`) from twitch's reply tags or the kick relay's
//! `replyTo`; a chain is every line of the buffer that is the root, names it, or answers a
//! member. the ids are hostile: bounded and free of control bytes on the way in.

use crate::Message;
use std::collections::{HashSet, VecDeque};

/// a message id never runs this long (twitch uses 36 chars, kick 36, youtube 60 or so).
pub const ID_MAX: usize = 128;
/// hops up a chain looked for its root when a line names only its parent.
const HOPS: usize = 64;

/// an id off the wire: whole, short, printable. else none.
pub fn clean_id(s: &str) -> Option<String> {
    (!s.is_empty() && s.len() <= ID_MAX && !s.chars().any(char::is_control)).then(|| s.to_string())
}

fn id(m: &Message) -> &str {
    m.id.as_deref().unwrap_or("")
}

/// the first line of the chain `m` is in: the root it names, else its parent's root (followed
/// up the buffer), else the parent itself when that has scrolled away, else itself.
fn root_of<'a>(m: &'a Message, buf: &'a VecDeque<Message>) -> &'a str {
    let mut cur = m;
    for _ in 0..HOPS {
        if !cur.extra.root.is_empty() {
            return &cur.extra.root;
        }
        let p = cur.extra.parent.as_str();
        if p.is_empty() {
            return id(cur);
        }
        match buf.iter().find(|b| id(b) == p) {
            Some(up) => cur = up,
            None => return p,
        }
    }
    id(cur)
}

/// a line that can join a chain: said by a person, with an id.
fn joins(m: &Message, root: &str, ids: &HashSet<String>) -> bool {
    let (p, r) = (m.extra.parent.as_str(), m.extra.root.as_str());
    m.note.is_none()
        && !id(m).is_empty()
        && (id(m) == root || r == root || (!p.is_empty() && (p == root || ids.contains(p))))
}

/// what `open` found on a line.
#[derive(Debug, PartialEq, Eq)]
pub enum Found {
    /// the line has no id, or is not in the buffer.
    Cant,
    /// it is on its own: nothing answers it and it answers nothing held.
    Alone,
    /// the root of its chain, 2+ lines long.
    Root(String),
}

/// the chain of the line with id `pick` among `buf` (oldest first).
pub fn open(buf: &VecDeque<Message>, pick: &str) -> Found {
    let Some(m) = (!pick.is_empty())
        .then(|| buf.iter().find(|m| id(m) == pick))
        .flatten()
    else {
        return Found::Cant;
    };
    let root = root_of(m, buf).to_string();
    if members(buf, &root).len() < 2 {
        return Found::Alone;
    }
    Found::Root(root)
}

/// the ids of every line in the chain `root`, found in one pass over the buffer.
pub fn members(buf: &VecDeque<Message>, root: &str) -> HashSet<String> {
    let mut ids: HashSet<String> = HashSet::new();
    for m in buf {
        if joins(m, root, &ids) {
            ids.insert(id(m).to_string());
        }
    }
    ids
}

#[cfg(test)]
mod tests;
