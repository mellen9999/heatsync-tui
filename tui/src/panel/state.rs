//! the open panel list and its way back from the threads that fill it. a read or a change runs
//! off the screen's thread and lands through [`State::drain`], once per tick. an answer that
//! belongs to a list that has since been closed or opened again is dropped.

use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Instant;

use super::screen::{Op, Screen};
use crate::hsauth::Client;
use heatsync_core::modpanel::lists::{Listing, Row};
use heatsync_core::modpanel::Screen as Kind;
use heatsync_core::Platform;

enum Msg {
    Rows(u64, Result<Listing, String>),
    Said(u64, Result<String, String>),
}

/// a clip that was asked for: the room's tab it was asked from, and the link or why not.
pub(crate) struct Clipped {
    pub(crate) platform: Platform,
    pub(crate) chan: String,
    pub(crate) made: Result<String, String>,
}

pub(crate) struct State {
    pub(crate) open: Option<Screen>,
    pub(crate) clips: (Sender<Clipped>, Receiver<Clipped>),
    who: Option<Client>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    /// which opening the answers belong to.
    gen: u64,
    /// a payout that was asked about from the box: the room, the outcome's number, and when. the
    /// same line sent again soon after, in the same room, pays out.
    pub(crate) resolve_ask: Option<(String, usize, Instant)>,
}

impl Default for State {
    fn default() -> State {
        let (tx, rx) = channel();
        State {
            open: None,
            clips: channel(),
            who: None,
            tx,
            rx,
            gen: 0,
            resolve_ask: None,
        }
    }
}

impl State {
    /// show the list (loading) and read it off-thread.
    pub(crate) fn start(&mut self, kind: Kind, chan: String, client: Client) {
        self.gen += 1;
        self.open = Some(Screen::new(kind, chan));
        self.who = Some(client);
        self.read();
    }

    /// whose calls the open list makes.
    pub(crate) fn who(&self) -> Option<Client> {
        self.who.clone()
    }

    /// read the open list again. one already out is waited for: a held key would start thirty
    /// threads and thirty requests a second.
    pub(crate) fn refresh(&mut self) {
        if self.open.as_ref().is_some_and(Screen::loading) {
            return;
        }
        self.read();
    }

    fn read(&mut self) {
        let (Some(s), Some(c)) = (&mut self.open, self.who.clone()) else {
            return;
        };
        s.busy();
        let (tx, gen, kind, chan) = (self.tx.clone(), self.gen, s.kind, s.chan.clone());
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Rows(gen, c.panel_list(kind, &chan)));
        });
    }

    /// make one change, then read the list again. while a read or a change is out a second key
    /// waits for it (the header says loading): it would act on rows the answer is about to move.
    pub(crate) fn run(&mut self, op: Op) {
        let (Some(s), Some(c)) = (&mut self.open, self.who.clone()) else {
            return;
        };
        if s.loading() {
            return;
        }
        s.busy();
        let (tx, gen, kind, chan) = (self.tx.clone(), self.gen, s.kind, s.chan.clone());
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Said(gen, c.panel_op(&chan, &op)));
            let _ = tx.send(Msg::Rows(gen, c.panel_list(kind, &chan)));
        });
    }

    /// automod held a message in `room`: it joins the open held list for that room.
    pub(crate) fn held(&mut self, room: &str, row: Row) {
        if let Some(s) = self
            .open
            .as_mut()
            .filter(|s| s.kind == Kind::Held && s.chan == room)
        {
            s.hold(row);
        }
    }

    /// a held message in `room` was settled by someone: it leaves the open list.
    pub(crate) fn settled(&mut self, room: &str, id: &str) {
        if let Some(s) = self
            .open
            .as_mut()
            .filter(|s| s.kind == Kind::Held && s.chan == room)
        {
            s.settle(id);
        }
    }

    /// leave the list. a held-message list stops its watch (the server keeps one only while asked).
    pub(crate) fn close(&mut self) {
        let Some(s) = self.open.take() else { return };
        let Some(c) = self.who.clone() else { return };
        if let (Kind::Held, Some(room)) = (s.kind, s.room) {
            std::thread::spawn(move || c.panel_unwatch(&room));
        }
    }

    /// land what the threads found; true when the screen changed.
    pub(crate) fn drain(&mut self) -> bool {
        let mut changed = false;
        while let Ok(m) = self.rx.try_recv() {
            let (gen, s) = match (&m, &mut self.open) {
                (Msg::Rows(g, _) | Msg::Said(g, _), Some(s)) => (*g, s),
                _ => continue,
            };
            if gen != self.gen {
                continue;
            }
            changed = true;
            match m {
                Msg::Rows(_, got) => s.set(got),
                Msg::Said(_, Ok(text)) => s.said(true, text),
                Msg::Said(_, Err(text)) => s.said(false, text),
            }
        }
        changed
    }
}
