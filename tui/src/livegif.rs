//! a twitch gif-keyboard line's pictures, told to the room by `chat:gif` (the line's own `gifs` field is
//! read with the line, `heatsync_core::gif`). the frame comes down heatsync's socket and the line down the
//! platform's, and neither waits for the other: a frame is kept for a line not drawn yet (bounded, memory
//! only), and a line already drawn has its caption made the picture's word. by message id, never by text:
//! a stranger who types the same caption has no gif.

use std::collections::{HashMap, VecDeque};

use heatsync_core::gif::{self, Gif};
use heatsync_core::proto::ChatLine;
use heatsync_core::Platform;

use crate::app::App;
use crate::ticketread::with;

/// lines whose pictures came before the line did.
const HELD: usize = 200;

#[derive(Default)]
pub(crate) struct LiveGifs {
    by_line: HashMap<String, Vec<Gif>>,
    /// the order `by_line` was filled in, oldest first.
    order: VecDeque<String>,
}

fn key(room: &str, id: &str) -> String {
    format!("{}:{id}", room.to_ascii_lowercase())
}

impl LiveGifs {
    #[cfg(test)]
    pub(crate) fn lines(&self) -> usize {
        self.by_line.len()
    }

    fn note(&mut self, room: &str, id: &str, gifs: Vec<Gif>) {
        let k = key(room, id);
        if self.by_line.insert(k.clone(), gifs).is_some() {
            self.order.retain(|o| *o != k);
        }
        self.order.push_back(k);
        while self.order.len() > HELD {
            if let Some(old) = self.order.pop_front() {
                self.by_line.remove(&old);
            }
        }
    }

    /// a line about to be drawn: its caption is the picture's word if the room already told its pictures.
    pub(crate) fn born(&self, l: &mut ChatLine) {
        if self.by_line.is_empty() || l.platform != Platform::Twitch {
            return;
        }
        let Some(gifs) =
            l.id.as_deref()
                .and_then(|id| self.by_line.get(&key(&l.channel, id)))
        else {
            return;
        };
        let (text, pics) = gif::dress(&l.content, gifs);
        l.content = text;
        for e in pics {
            if l.emotes.iter().all(|o| o.name != e.name) {
                l.emotes.push(e);
            }
        }
    }
}

/// `chat:gif`: these are the pictures of line `id` of twitch room `room`. kept for the line if it is not
/// drawn yet, put on it if it is. only for a room a tab here holds.
pub(crate) fn told(app: &mut App, room: &str, id: &str, gifs: Vec<Gif>) {
    let mut held = false;
    for ch in app
        .channels
        .iter_mut()
        .filter(|c| c.matches(Platform::Twitch, room))
    {
        held = true;
        for m in ch
            .messages
            .iter_mut()
            .filter(|m| m.platform == Platform::Twitch && m.id.as_deref() == Some(id))
        {
            let (text, pics) = gif::dress(&m.text, &gifs);
            m.text = text;
            m.emotes = with(m.emotes.take(), &pics);
        }
    }
    if held {
        app.livegifs.note(room, id, gifs);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gif(text: &str) -> Gif {
        gif::one("https://media.giphy.com/media/a/giphy.gif", text).unwrap()
    }

    fn line(channel: &str, id: &str, text: &str) -> ChatLine {
        let raw = serde_json::json!({"type": "irc:message", "channel": channel,
            "message": {"username": "u", "id": id, "content": text}});
        match heatsync_core::proto::parse(&raw.to_string()) {
            heatsync_core::proto::Event::Chat(l) => l,
            e => panic!("a line, got {e:?}"),
        }
    }

    #[test]
    fn a_line_born_after_its_pictures_has_them_and_one_born_without_does_not() {
        let mut g = LiveGifs::default();
        g.note("H_strM_1", "m1", vec![gif("[Mood GIF]")]);
        let mut l = line("h_strm_1", "m1", "[Mood GIF]");
        g.born(&mut l);
        assert_eq!(l.content, "[Mood_GIF]", "the room's case is not the key");
        assert_eq!(l.emotes.len(), 1);
        let mut other_line = line("h_strm_1", "m2", "[Mood GIF]");
        g.born(&mut other_line);
        assert_eq!(other_line.content, "[Mood GIF]", "another line, same words");
        let mut other_room = line("x_7", "m1", "[Mood GIF]");
        g.born(&mut other_room);
        assert!(other_room.emotes.is_empty(), "another room");
    }

    #[test]
    fn the_lines_held_are_bounded_and_the_oldest_is_forgotten() {
        let mut g = LiveGifs::default();
        for i in 0..HELD + 5 {
            g.note("c", &format!("m{i}"), vec![gif("[a]")]);
        }
        assert_eq!(g.lines(), HELD);
        let mut old = line("c", "m0", "[a]");
        g.born(&mut old);
        assert!(old.emotes.is_empty());
        let mut new = line("c", &format!("m{}", HELD + 4), "[a]");
        g.born(&mut new);
        assert_eq!(new.emotes.len(), 1);
    }
}
