//! how many pictures a frame may hold at once. tmux keeps at most 20 sixel pictures, every pane
//! together (its MAX_IMAGE_COUNT), and forgets the oldest past that: its next repaint leaves them
//! as holes. so inside tmux the draft being typed takes its pictures first, the newest lines get
//! the rest. a line that cannot have every picture keeps its emotes and wears its badges as letters
//! (they hold the same slot, nothing moves); one that cannot have even those shows its emotes as words,
//! and so does every older line.

/// pictures one frame may hold inside tmux, the composer preview and the `:` list first, then the
/// chat: under tmux's 20, with room for a picture in another pane.
pub(crate) const TMUX: usize = 16;

/// how a line is dressed: every picture it has, its emotes with its badges as letters, or all as words.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Pics {
    Full,
    Letters,
    Words,
}

/// what is left of a pane's pictures as its lines are laid out, newest first. `None` = no cap.
pub(crate) struct Budget(Option<usize>);

impl Budget {
    pub(crate) fn new(cap: Option<usize>) -> Self {
        Budget(cap)
    }

    /// may the next line be laid out with pictures at all.
    pub(crate) fn open(&self) -> bool {
        self.0 != Some(0)
    }

    /// would `n` pictures fit? nothing is taken and nothing closes.
    pub(crate) fn fits(&self, n: usize) -> bool {
        self.0.is_none_or(|left| n <= left)
    }

    /// a line laid out with `n` pictures: true when they fit (and are counted). false = the line
    /// goes as words, and so does every older one: what has pictures never depends on what is above.
    pub(crate) fn take(&mut self, n: usize) -> bool {
        let Some(left) = self.0.as_mut() else {
            return true;
        };
        if n > *left {
            *left = 0;
            return false;
        }
        *left -= n;
        true
    }

    /// pictures that are not a chat line (the composer preview, the `:` list): taken when they
    /// fit, else nothing is taken and the chat keeps the room.
    pub(crate) fn claim(&mut self, n: usize) -> bool {
        match self.0.as_mut() {
            Some(left) if n > *left => false,
            Some(left) => {
                *left -= n;
                true
            }
            None => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Budget;

    #[test]
    fn no_cap_takes_everything() {
        let mut b = Budget::new(None);
        assert!(b.open() && b.take(1000) && b.take(1000) && b.open());
    }

    #[test]
    fn the_newest_lines_take_the_pictures_and_the_first_miss_closes_it() {
        let mut b = Budget::new(Some(5));
        assert!(b.take(2), "newest line");
        assert!(b.take(0), "a line with no pictures costs nothing");
        assert!(b.take(3), "fills it exactly");
        assert!(!b.open());
        let mut b = Budget::new(Some(5));
        assert!(b.take(4));
        assert!(!b.take(2), "does not fit: words");
        assert!(
            !b.open(),
            "an older line with one picture does not slip in after a miss"
        );
    }

    #[test]
    fn fits_asks_without_taking_or_closing() {
        let mut b = Budget::new(Some(5));
        assert!(b.fits(5) && !b.fits(6));
        assert!(b.open() && b.take(5), "still all there");
        assert!(Budget::new(None).fits(1000));
    }

    #[test]
    fn a_claim_that_does_not_fit_leaves_the_room_to_the_chat() {
        let mut b = Budget::new(Some(5));
        assert!(!b.claim(6), "the preview does not fit");
        assert!(b.open() && b.claim(3), "and took nothing");
        assert!(b.take(2) && !b.open(), "the chat gets what is left");
        assert!(Budget::new(None).claim(1000));
    }
}
