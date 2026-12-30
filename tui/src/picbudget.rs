//! how many pictures a frame may hold at once. tmux keeps at most 20 sixel pictures, every pane
//! together (its MAX_IMAGE_COUNT), and forgets the oldest past that: its next repaint leaves them
//! as holes. so inside tmux the draft being typed takes its pictures first, the newest lines get
//! the rest. a line's badges are ONE picture (the whole run side by side), its emotes one each. a line that cannot have every picture keeps its emotes and wears its badges as letters
//! (one cell each, no blank kept for a picture that is not coming); one that cannot have even those shows its emotes as words,
//! and so does every older line.
//!
//! a video's still (still.rs) is one picture too, and the last in line: the frame is laid out once without
//! stills; what that leaves over is all the stills may have ([`Stills`]), the newest line's first. a frame
//! with nothing left over (a lively room) gives the newest still one picture, taken from the oldest lines on the
//! screen, which wear letters or words a line sooner. a line that is not given one shows just its link, no rows,
//! nothing moves.

/// pictures one frame may hold inside tmux 3.8 (and any tmux that has no way to say otherwise), the composer
/// preview and the `:` list first, then the chat: under tmux's 20, with room for a picture in another pane.
/// tmux 3.8a's image.c: `#define MAX_IMAGE_COUNT 20`, ONE count for the whole tmux server (every pane, every
/// session), and `image_store` frees the oldest picture of all of them when the count reaches it. a line's
/// badge run counts as ONE picture however many badges it holds (see `badgepics::lay`), which is what
/// stretches this cap over many lines.
pub(crate) const TMUX: usize = 16;

/// tmux 3.8's limit, what a tmux that does not name its own is taken to have.
const LIMIT_38: u32 = 20;
/// the most one frame ever holds, whatever the limit: a screenful, never a flood of sixel to the pty.
const MOST: usize = 256;

/// the per-frame cap for a tmux whose server option `image-total-count-limit` is `limit` (`None`: not said,
/// a tmux before the option, so 3.8's 20). tmux after 3.8a (master, "3.9") dropped the constant for this
/// server option, default 1000, still ONE count for every pane: a frame takes a margin of it so other panes
/// keep theirs. up to 20 that is the limit less 4 (16 for 20, as it always was); past it a quarter of the
/// limit, at least 16 and at most [`MOST`] (1000 is 250).
pub(crate) fn cap_for(limit: Option<u32>) -> usize {
    match limit.unwrap_or(LIMIT_38) {
        n if n <= LIMIT_38 => (n as usize).saturating_sub(4).max(1),
        n => (n as usize / 4).clamp(TMUX, MOST),
    }
}

/// what `tmux show-options -sv image-total-count-limit` printed: a whole number of 1 or more, else `None`.
pub(crate) fn parse_limit(answer: &str) -> Option<u32> {
    answer.trim().parse().ok().filter(|&n| n >= 1)
}

/// ask the running tmux for its limit, once, at startup. a tmux that does not know the option (3.8 and
/// older) fails the call, a hung one costs its deadline: either way the 3.8 limit.
pub(crate) fn ask_cap() -> usize {
    let said = crate::emote::tmuxpass::tmux_bounded(
        &[],
        &["show-options", "-sv", "image-total-count-limit"],
    );
    cap_for(said.as_deref().and_then(parse_limit))
}

/// how a line is dressed: every picture it has, its emotes with its badges as letters, or all as words.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Pics {
    Full,
    Letters,
    Words,
}

/// the lines, newest first, that wear their badges as pictures when the pictures are short (see
/// [`Budget::emotes_first`]): the rest keep their badge letters.
pub(crate) const BADGE_LINES: usize = 4;

/// what is left of a pane's pictures as its lines are laid out, newest first. `None` = no cap.
#[derive(Clone)]
pub(crate) struct Budget(Option<usize>, Rule);

/// who may have a badge picture, and how many lines have taken pictures so far.
#[derive(Clone, Copy, Default)]
struct Rule {
    /// pictures are short: badges are pictures on the newest [`BADGE_LINES`] lines with pictures only.
    emotes_first: bool,
    lines: usize,
}

impl Budget {
    pub(crate) fn new(cap: Option<usize>) -> Self {
        Budget(cap, Rule::default())
    }

    /// the one rule for a frame whose pictures ran out (inside tmux, whose sixel count is short): an emote is
    /// the first thing a picture is spent on, the newest line first, and a badge only on the newest
    /// [`BADGE_LINES`] lines that have pictures, the older ones keep their badges as letters. a badge picture
    /// costs a line one more than its emotes: this is twice the lines with their emote pictures, where each
    /// of them used to cost the badge as well.
    pub(crate) fn emotes_first(mut self) -> Self {
        self.1.emotes_first = true;
        self
    }

    /// may the line about to be laid wear its badges as pictures?
    pub(crate) fn badges_as_pictures(&self) -> bool {
        !self.1.emotes_first || self.1.lines < BADGE_LINES
    }

    /// a line took pictures (counted toward [`BADGE_LINES`]).
    pub(crate) fn lined(&mut self) {
        self.1.lines += 1;
    }

    /// may the next line be laid out with pictures at all.
    pub(crate) fn open(&self) -> bool {
        self.0 != Some(0)
    }

    /// the pictures left, `None` = no cap.
    pub(crate) fn left(&self) -> Option<usize> {
        self.0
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

/// the pictures a frame has for video stills, apart from the chat's own: what the frame has left over.
/// a still is granted while there is one to give, newest line first; one turned away is counted, so the
/// caller knows whether a second, wider look at the frame is worth its time.
pub(crate) struct Stills {
    room: Budget,
    turned: usize,
}

impl Stills {
    /// any number of stills (no cap on the frame's pictures).
    pub(crate) fn unlimited() -> Self {
        Stills::of(None)
    }

    /// none yet: the first look at a capped frame, which only counts the stills it turns away.
    pub(crate) fn none() -> Self {
        Stills::of(Some(0))
    }

    /// `left` pictures (`None` = no cap).
    pub(crate) fn of(left: Option<usize>) -> Self {
        Stills {
            room: Budget::new(left),
            turned: 0,
        }
    }

    /// one more still for the frame: true when there was room (and it is taken).
    pub(crate) fn grant(&mut self) -> bool {
        let given = self.room.claim(1);
        if !given {
            self.turned += 1;
        }
        given
    }

    /// stills that were wanted and not given.
    pub(crate) fn turned_away(&self) -> usize {
        self.turned
    }
}

#[cfg(test)]
mod tests {
    use super::{cap_for, parse_limit, Budget, Stills, BADGE_LINES, MOST, TMUX};

    #[test]
    fn the_cap_follows_the_tmux_limit_with_a_margin() {
        assert_eq!(cap_for(None), TMUX, "no option: tmux 3.8, 20");
        assert_eq!(cap_for(Some(20)), 16, "3.8 itself: sixteen of its twenty");
        assert_eq!(cap_for(Some(10)), 6);
        assert_eq!(cap_for(Some(1)), 1, "never nothing");
        assert_eq!(cap_for(Some(21)), 16, "never under what 3.8 gets");
        assert_eq!(
            cap_for(Some(1000)),
            250,
            "the default after 3.8a: a quarter, the rest for other panes"
        );
        assert_eq!(cap_for(Some(1_000_000)), MOST, "one frame never floods");
        assert_eq!(cap_for(Some(u32::MAX)), MOST);
        // never past the limit it was given, and it grows with it
        for n in 1..2000u32 {
            assert!(cap_for(Some(n)) <= n.max(1) as usize);
            assert!(cap_for(Some(n + 1)) >= cap_for(Some(n)), "{n}");
        }
    }

    #[test]
    fn tmuxs_answer_is_one_whole_number_or_nothing() {
        assert_eq!(parse_limit("1000\n"), Some(1000));
        assert_eq!(parse_limit(" 20 "), Some(20));
        for bad in [
            "",
            "0",
            "-5",
            "many",
            "unknown option: image-total-count-limit",
            "1.5",
        ] {
            assert_eq!(parse_limit(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn emotes_first_gives_badge_pictures_to_the_newest_lines_only() {
        let mut b = Budget::new(Some(16));
        assert!(b.badges_as_pictures(), "as it was: every line");
        for _ in 0..10 {
            b.lined();
        }
        assert!(b.badges_as_pictures(), "no rule, no limit");
        let mut b = Budget::new(Some(16)).emotes_first();
        for i in 0..BADGE_LINES {
            assert!(b.badges_as_pictures(), "line {i}");
            b.lined();
        }
        assert!(!b.badges_as_pictures(), "the fifth line keeps its letters");
        assert!(b.take(1) && !b.badges_as_pictures());
    }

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

    #[test]
    fn a_still_gets_only_what_the_chat_left_and_the_newest_asks_first() {
        let mut chat = Budget::new(Some(16));
        assert!(chat.take(11), "the chat's emotes and badges");
        let mut s = Stills::of(chat.left());
        assert_eq!(chat.left(), Some(5));
        assert!((0..5).all(|_| s.grant()), "five to spare, five stills");
        assert!(
            !s.grant() && !s.grant(),
            "the sixth and seventh are turned away"
        );
        assert_eq!(s.turned_away(), 2);
    }

    #[test]
    fn a_full_chat_leaves_no_still_and_an_uncapped_frame_all_of_them() {
        let mut chat = Budget::new(Some(16));
        assert!(chat.take(16));
        let mut s = Stills::of(chat.left());
        assert!(
            !s.grant(),
            "not one picture of an emote or a badge is given up for a still"
        );
        assert_eq!(s.turned_away(), 1);
        let mut none = Stills::none();
        assert!(
            !none.grant() && none.turned_away() == 1,
            "the first look only counts"
        );
        let mut all = Stills::unlimited();
        assert!((0..1000).all(|_| all.grant()) && all.turned_away() == 0);
    }
}
