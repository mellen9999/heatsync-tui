//! what this app says when you change your own emotes: add, remove, rename, block, unblock.
//!
//! the words are the site's contract, held as data in `core/tests/emote-notice.vectors.json`
//! (vendored byte for byte; `core/tests/emote_notice_vectors.rs` runs every line and every
//! answer of it against this file). every app says the same thing in its own notice, in its
//! own language: this one on the status line and as a note in the tab.
//!
//! an answer from the server is told as one line by its http status alone (`says`); 0 means no
//! answer came at all. the contract also has a swap (an emote of the same name swapped for
//! another): this client has none, so it carries none of those lines.
//!
//! pure: no io, no state. the words come out of the locale files.

use crate::i18n::trf;

/// what was asked of the account.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Add,
    Remove,
    Rename,
    Block,
    Unblock,
}

impl Op {
    /// the contract's name for it; None for one this client does not have (`swap`).
    pub fn parse(s: &str) -> Option<Op> {
        Some(match s {
            "add" => Op::Add,
            "remove" => Op::Remove,
            "rename" => Op::Rename,
            "block" => Op::Block,
            "unblock" => Op::Unblock,
            _ => return None,
        })
    }
}

/// one line of the contract.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Id {
    AddOk,
    AddLogin,
    AddDupe,
    AddFull,
    AddBusy,
    AddFailed,
    RemoveOk,
    RemoveFailed,
    ManageLogin,
    RenameOk,
    RenameFailed,
    BlockOk,
    BlockFailed,
    UnblockOk,
    UnblockFailed,
}

impl Id {
    pub const ALL: [Id; 15] = [
        Id::AddOk,
        Id::AddLogin,
        Id::AddDupe,
        Id::AddFull,
        Id::AddBusy,
        Id::AddFailed,
        Id::RemoveOk,
        Id::RemoveFailed,
        Id::ManageLogin,
        Id::RenameOk,
        Id::RenameFailed,
        Id::BlockOk,
        Id::BlockFailed,
        Id::UnblockOk,
        Id::UnblockFailed,
    ];

    /// the contract's id.
    pub fn name(self) -> &'static str {
        match self {
            Id::AddOk => "add.ok",
            Id::AddLogin => "add.login",
            Id::AddDupe => "add.dupe",
            Id::AddFull => "add.full",
            Id::AddBusy => "add.busy",
            Id::AddFailed => "add.failed",
            Id::RemoveOk => "remove.ok",
            Id::RemoveFailed => "remove.failed",
            Id::ManageLogin => "manage.login",
            Id::RenameOk => "rename.ok",
            Id::RenameFailed => "rename.failed",
            Id::BlockOk => "block.ok",
            Id::BlockFailed => "block.failed",
            Id::UnblockOk => "unblock.ok",
            Id::UnblockFailed => "unblock.failed",
        }
    }

    pub fn parse(s: &str) -> Option<Id> {
        Id::ALL.into_iter().find(|i| i.name() == s)
    }

    /// the locale key of its words.
    fn key(self) -> &'static str {
        match self {
            Id::AddOk => "emote.add_ok",
            Id::AddLogin => "emote.add_login",
            Id::AddDupe => "emote.add_dupe",
            Id::AddFull => "emote.add_full",
            Id::AddBusy => "emote.add_busy",
            Id::AddFailed => "emote.add_failed",
            Id::RemoveOk => "emote.remove_ok",
            Id::RemoveFailed => "emote.remove_failed",
            Id::ManageLogin => "emote.manage_login",
            Id::RenameOk => "emote.rename_ok",
            Id::RenameFailed => "emote.rename_failed",
            Id::BlockOk => "emote.block_ok",
            Id::BlockFailed => "emote.block_failed",
            Id::UnblockOk => "emote.unblock_ok",
            Id::UnblockFailed => "emote.unblock_failed",
        }
    }
}

/// the line an answer is told as. `status` is the http status, 0 when nothing answered; an
/// answer the contract does not list is the op's failed line.
pub fn says(op: Op, status: u16) -> Id {
    let ok = (200..300).contains(&status);
    match op {
        Op::Add => match status {
            _ if ok => Id::AddOk,
            401 => Id::AddLogin,
            403 => Id::AddFull,
            409 => Id::AddDupe,
            503 => Id::AddBusy,
            _ => Id::AddFailed,
        },
        // a slot that is already empty is a remove that worked
        Op::Remove => match status {
            _ if ok => Id::RemoveOk,
            404 => Id::RemoveOk,
            401 => Id::ManageLogin,
            _ => Id::RemoveFailed,
        },
        // a name you already hold is the add's own clash
        Op::Rename => match status {
            _ if ok => Id::RenameOk,
            401 => Id::ManageLogin,
            409 => Id::AddDupe,
            _ => Id::RenameFailed,
        },
        Op::Block => {
            if ok {
                Id::BlockOk
            } else {
                Id::BlockFailed
            }
        }
        // nothing to lift is an unblock that worked
        Op::Unblock => {
            if ok || status == 404 {
                Id::UnblockOk
            } else {
                Id::UnblockFailed
            }
        }
    }
}

/// the words of a line, for the emote's `name` and, for a finished add, the `slot` the server
/// filed it in. an add that came back with no slot says the plain "added" instead of a slot
/// that was never given.
pub fn line(id: Id, name: &str, slot: Option<u64>) -> String {
    match (id, slot) {
        (Id::AddOk, None) => trf("inventory.added", &[("name", name)]),
        (Id::AddOk, Some(s)) => trf(id.key(), &[("name", name), ("slot", &s.to_string())]),
        _ => trf(id.key(), &[("name", name)]),
    }
}

/// the words of the line an answer is told as.
pub fn say(op: Op, status: u16, name: &str, slot: Option<u64>) -> String {
    line(says(op, status), name, slot)
}
