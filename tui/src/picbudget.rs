//! how many pictures the chat may hold at once. tmux keeps at most 20 sixel pictures, every pane
//! together (its MAX_IMAGE_COUNT), and forgets the oldest past that: its next repaint leaves them
//! as holes. so inside tmux the newest lines get the pictures, an older line shows its emotes as
//! words, and badges are letters (two a line would eat the 20 by themselves).

/// pictures the chat may hold inside tmux: under tmux's 20, with room for the composer preview
/// and a picture in another pane.
pub(crate) const TMUX: usize = 16;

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
}
