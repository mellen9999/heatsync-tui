//! sixel placement queue. ratatui-image would put a whole sixel escape into one
//! buffer cell; ratatui's diff then sees a cell thousands of columns wide and
//! re-emits every cell after it on EVERY draw — under tmux each re-sent sixel
//! repaints the image, a visible flicker even when nothing changed. so draw
//! reserves the cells with NBSP (plain text, diffs normally) and queues the
//! image here; after the text flushes, only placements that actually changed are
//! written.

use ratatui::layout::Rect;
use ratatui::style::Color;
use std::collections::HashMap;

/// an image to put at `rect`: which emote, and which animation frame of it.
pub struct Queued {
    pub rect: Rect,
    pub key: String,
    pub idx: usize,
    plated: bool,
    /// the colour of the cells under the picture: a sixel's transparent pixels show it
    pub bg: Color,
    /// same emote, same rect, only the animation frame advanced: the cells
    /// under it are untouched, so the frame can be painted in place.
    pub in_place: bool,
    /// tmux's own copy of this picture is another frame of it, and tmux is about to draw that copy
    /// over the one on screen: this frame is written again once tmux has (see `take_emits`).
    pub after: bool,
}

#[derive(Default)]
pub struct Blitter {
    area: Rect,
    queue: Vec<Queued>,
    /// what the terminal shows at each rect right now (emote key + frame).
    last: HashMap<Rect, (String, usize, bool, Color)>,
    /// the cells this frame writes, as (row, column), in order (see `written`).
    written: Vec<(u16, u16)>,
    /// tmux keeps the pictures, and whether a frame can go around it (see `tmux_keeps`).
    keeps: Option<bool>,
    /// where tmux keeps them: the frame of each picture its own copy holds. a frame that went around
    /// tmux is on the terminal and not in that copy.
    kept: HashMap<Rect, usize>,
    /// this frame scrolled or wrote cells: tmux draws every copy it keeps again when the frame ends.
    redraws: bool,
    /// a picture on the screen's last row goes around tmux (the box's, see `EmoteStore::box_around`): tmux
    /// holds no copy of it, so a row it repaints is no concern of the picture's, only its own cells are
    own_last: bool,
}

impl Blitter {
    /// `plated`: the cursor's plate is under the cells (see `plate`). the plate changes the
    /// cells' colours, so ratatui rewrites them and the terminal erases the pixels over them:
    /// a picture whose plate came or went is not what is on screen, even with the same key.
    #[cfg(test)]
    pub fn push(&mut self, rect: Rect, key: &str, idx: usize, plated: bool) {
        self.push_on(rect, key, idx, plated, Color::Reset);
    }

    /// `push` (the test helper), with the colour of the cells the picture sits on. a cell colour that changed
    /// under the same picture is a picture that must be written again: its transparent pixels show it.
    pub fn push_on(&mut self, rect: Rect, key: &str, idx: usize, plated: bool, bg: Color) {
        self.queue.push(Queued {
            rect,
            key: key.to_owned(),
            idx,
            plated,
            bg,
            in_place: false,
            after: false,
        });
    }

    /// the pictures that reach the last row go around tmux (see `own_last`): only a write on their own cells
    /// makes them be written again.
    pub fn own_last_row(&mut self, own: bool) {
        self.own_last = own;
    }

    /// is a picture shown that reaches the last row?
    pub fn has_last_row(&self) -> bool {
        let end = self.area.bottom();
        self.last.keys().any(|r| r.bottom() >= end)
    }

    /// tmux keeps the pictures itself (it draws sixel, see detect.rs) for the frame about to be taken.
    /// `around`: a frame that only replaces the one before it can go around tmux to the terminal (the
    /// pane's place on it is known); when it cannot, it goes to tmux and becomes the copy tmux keeps.
    pub fn tmux_keeps(&mut self, around: bool) {
        self.keeps = Some(around);
    }

    /// the terminal is about to scroll rows `top..top+h` up by `k`: move what we
    /// know is on screen with it. a terminal does NOT drop a sixel that scrolls
    /// past the region's top (foot carries it up into the rows above), and does
    /// not leave one outside the region alone either, so every image in the rows
    /// that leave, and every image outside the region, is returned: the caller must overwrite those
    /// cells with text BEFORE the scroll. `None` (nothing changed) when an image
    /// straddles the region's own edge — the caller then doesn't scroll.
    pub fn shift_up(&mut self, top: u16, h: u16, k: u16) -> Option<Vec<Rect>> {
        let (end, cut) = (top + h, top + k);
        let mut leaving = Vec::new();
        let mut next = HashMap::with_capacity(self.last.len());
        let mut kept = HashMap::with_capacity(self.kept.len());
        for (r, id) in &self.last {
            let (y0, y1) = (r.y, r.y + r.height);
            if y1 <= top || y0 >= end {
                // outside the region (the composer's preview strip, a bar): a terminal's partial
                // scroll drags such a sixel along or cuts it in two (foot leaves a half behind
                // and carries the other half up the chat on every scroll). it goes the same way
                // as one that scrolls out: wiped before the scroll, forgotten, so a frame that
                // still wants it writes it again afterwards, in the same synchronized update
                leaving.push(*r);
            } else if y0 < top || y1 > end {
                return None; // straddles an edge of the region
            } else if y0 >= cut {
                let up = Rect { y: y0 - k, ..*r };
                if let Some(&idx) = self.kept.get(r) {
                    kept.insert(up, idx);
                }
                next.insert(up, id.clone());
            } else {
                leaving.push(*r); // scrolls past the top: erased first, never "gone"
            }
        }
        self.last = next;
        self.kept = kept;
        self.redraws = true;
        leaving.sort_by_key(|r| (r.y, r.x)); // the map's order is not stable
        Some(leaving)
    }

    /// the cells this frame writes, as (column, row), where tmux keeps the pictures: tmux ends a
    /// synchronized frame by repainting every row the frame touched from its own grid, so the
    /// outer terminal loses the pixels on that row while tmux, still holding the picture, never
    /// draws it again. a picture on such a row is written again, around tmux. one whose own
    /// cells were written is gone from tmux too (text over a picture deletes it): it goes to tmux
    /// again, never around it, or tmux's next repaint of the pane leaves a hole.
    pub fn written(&mut self, cells: &[(u16, u16)]) {
        self.written = cells.iter().map(|&(x, y)| (y, x)).collect();
        self.written.sort_unstable();
        self.written.dedup();
        self.redraws |= !self.written.is_empty();
    }

    /// the screen was cleared under us (a suspend and a resume): nothing is on it, whatever was written before.
    pub fn forget_shown(&mut self) {
        self.last.clear();
        self.kept.clear();
    }

    /// a picture was not written after all: the next frame writes it.
    pub fn forget(&mut self, rect: Rect) {
        self.last.remove(&rect);
        self.kept.remove(&rect);
    }

    /// the pictures that reach the screen's last row are not on it any more (the window was drawn again by tmux).
    pub fn forget_last_row(&mut self) {
        let end = self.area.bottom();
        self.last.retain(|r, _| r.bottom() < end);
        self.kept.retain(|r, _| r.bottom() < end);
    }

    /// what the terminal shows now: each picture's rect, emote, plate and cell colour.
    pub fn shown(&self) -> Vec<(Rect, String, bool, Color)> {
        self.last
            .iter()
            .map(|(r, (key, _, plated, bg))| (*r, key.clone(), *plated, *bg))
            .collect()
    }

    /// the placements that must be written this frame. a rect whose emote and
    /// frame match what is already on screen is skipped: its NBSP cells did not
    /// change, so ratatui left the pixels alone. anything not queued this frame
    /// is forgotten — ratatui wrote text over its cells and the terminal erased
    /// it. a size change forgets everything (ratatui repaints the whole screen).
    ///
    /// where tmux keeps the pictures (`tmux_keeps`) it draws every copy it keeps again at the end of a
    /// frame that scrolled or wrote cells. its copy of a moving picture is the frame it was first
    /// given, and the frames since went around it: so that old frame showed again, over the animation,
    /// until the next one came due — on every line of chat. in such a frame a moving picture whose
    /// copy is behind is written once more, around tmux, after tmux has drawn (`after`, and
    /// render.rs for how "after" is made sure of). with no way around tmux the frame goes to tmux
    /// and becomes its copy.
    pub fn take_emits(&mut self, area: Rect) -> Vec<Queued> {
        if area != self.area {
            self.area = area;
            self.last.clear();
            self.kept.clear();
        }
        let keeps = self.keeps.take();
        let redraws = std::mem::take(&mut self.redraws);
        let written = std::mem::take(&mut self.written);
        // the first cell written at or after (row y, column x)
        let from = |y: u16, x: u16| written.get(written.partition_point(|&c| c < (y, x)));
        let row_hit = |r: &Rect| from(r.y, 0).is_some_and(|&(y, _)| y < r.y + r.height);
        let cell_hit = |r: &Rect| {
            (r.y..r.y + r.height)
                .any(|y| from(y, r.x).is_some_and(|&(cy, cx)| cy == y && cx < r.x + r.width))
        };
        let mut next = HashMap::with_capacity(self.queue.len());
        let mut kept = HashMap::with_capacity(self.kept.len());
        let mut emits = Vec::new();
        for q in std::mem::take(&mut self.queue) {
            let ident = (q.key, q.idx, q.plated, q.bg);
            let prev = self.last.get(&q.rect);
            // a picture tmux holds no copy of answers only to writes on its own cells
            let own = self.own_last && q.rect.bottom() >= area.bottom();
            let hit = if own {
                cell_hit(&q.rect)
            } else {
                row_hit(&q.rect)
            };
            let same = prev == Some(&ident) && !hit;
            let in_place =
                prev.is_some_and(|p| p.0 == ident.0 && p.2 == ident.2) && !cell_hit(&q.rect);
            // the same picture, and the copy tmux is about to draw is another frame of it
            let behind = keeps.is_some()
                && !own
                && redraws
                && in_place
                && self.kept.get(&q.rect).is_some_and(|&k| k != ident.1);
            let around = in_place && keeps == Some(true);
            match self.kept.get(&q.rect) {
                _ if keeps.is_some() && !own && (behind || !same) && !around => {
                    kept.insert(q.rect, ident.1);
                }
                Some(&k) if prev.is_some_and(|p| p.0 == ident.0) => {
                    kept.insert(q.rect, k);
                }
                _ => {}
            }
            next.insert(q.rect, ident.clone());
            if behind || !same {
                emits.push(Queued {
                    rect: q.rect,
                    key: ident.0,
                    idx: ident.1,
                    plated: ident.2,
                    bg: ident.3,
                    in_place,
                    after: behind && around,
                });
            }
        }
        self.last = next;
        self.kept = kept;
        emits
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: Rect = Rect::new(0, 0, 80, 24);

    fn r(x: u16, y: u16) -> Rect {
        Rect::new(x, y, 2, 2)
    }

    fn frame(b: &mut Blitter, area: Rect, ps: &[(Rect, &str, usize)]) -> usize {
        for (rect, key, idx) in ps {
            b.push(*rect, key, *idx, false);
        }
        b.take_emits(area).len()
    }

    fn in_place(b: &mut Blitter, ps: &[(Rect, &str, usize)]) -> Vec<bool> {
        for (rect, key, idx) in ps {
            b.push(*rect, key, *idx, false);
        }
        b.take_emits(A).iter().map(|q| q.in_place).collect()
    }

    #[test]
    fn a_cleared_screen_has_every_picture_written_again() {
        let mut b = Blitter::default();
        assert_eq!(frame(&mut b, A, &[(r(1, 1), "k", 0)]), 1, "first time");
        assert_eq!(frame(&mut b, A, &[(r(1, 1), "k", 0)]), 0, "already shown");
        b.forget_shown();
        assert_eq!(
            frame(&mut b, A, &[(r(1, 1), "k", 0)]),
            1,
            "the suspend wiped it, so it is drawn again"
        );
    }

    #[test]
    fn a_picture_whose_cells_changed_colour_is_written_again() {
        let mut b = Blitter::default();
        let (red, blue) = (Color::Rgb(95, 0, 0), Color::Blue);
        let mut frame = |bg| {
            b.push_on(r(1, 1), "k", 0, false, bg);
            b.take_emits(A).len()
        };
        assert_eq!(frame(red), 1, "first time");
        assert_eq!(frame(red), 0, "nothing changed");
        assert_eq!(
            frame(blue),
            1,
            "its transparent pixels show another colour now"
        );
    }

    #[test]
    fn only_a_frame_advance_is_in_place() {
        let mut b = Blitter::default();
        assert_eq!(in_place(&mut b, &[(r(1, 1), "k", 0)]), [false]); // first
        assert_eq!(in_place(&mut b, &[(r(1, 1), "k", 1)]), [true]); // frame++
        assert_eq!(in_place(&mut b, &[(r(1, 2), "k", 1)]), [false]); // moved
        assert_eq!(in_place(&mut b, &[(r(1, 2), "j", 1)]), [false]); // other emote
        assert_eq!(in_place(&mut b, &[]), Vec::<bool>::new());
        assert_eq!(in_place(&mut b, &[(r(1, 2), "j", 2)]), [false]); // overwritten
    }

    #[test]
    fn scroll_moves_known_placements() {
        let mut b = Blitter::default();
        frame(
            &mut b,
            A,
            &[(r(1, 2), "k", 0), (r(1, 5), "j", 0), (r(1, 20), "f", 0)],
        );
        // region rows 2..12 scrolled up 3: k scrolls off, j lands on row 2, f is outside and is
        // wiped too (written again below)
        assert_eq!(
            b.shift_up(2, 10, 3),
            Some(vec![r(1, 2), r(1, 20)]),
            "k leaves: erased before the scroll"
        );
        assert_eq!(
            frame(
                &mut b,
                A,
                &[(r(1, 2), "j", 0), (r(1, 20), "f", 0), (r(1, 9), "n", 0)]
            ),
            2, // the new image at the bottom, and f again
        );
        // half scrolled off: forgotten, so it is re-sent if it is still wanted
        let mut b = Blitter::default();
        frame(&mut b, A, &[(r(1, 3), "k", 0)]);
        assert_eq!(b.shift_up(2, 10, 2), Some(vec![r(1, 3)])); // rows 3..5 cross the cut at row 4
        assert_eq!(frame(&mut b, A, &[(r(1, 1), "k", 0)]), 1);
        // an image across the region's own edge forbids scrolling
        let mut b = Blitter::default();
        frame(&mut b, A, &[(r(1, 1), "k", 0)]);
        assert_eq!(b.shift_up(2, 10, 2), None);
        // a one-row badge: on the cut row it stays, above it it leaves, at the region's bottom it moves
        let mut b = Blitter::default();
        let badge = |y| Rect::new(0, y, 2, 1);
        frame(
            &mut b,
            A,
            &[(badge(2), "b", 0), (badge(3), "b", 0), (badge(11), "b", 0)],
        );
        assert_eq!(b.shift_up(2, 10, 2), Some(vec![badge(2), badge(3)]));
        assert_eq!(
            frame(&mut b, A, &[(badge(9), "b", 0)]),
            0,
            "the one at 11 moved to 9"
        );
    }

    /// the composer's preview strip sits under the chat body: typing an emote shows it there, and
    /// every scroll of the chat above must leave no copy of it behind or take half of it along.
    #[test]
    fn a_picture_below_the_scrolled_region_is_wiped_and_written_again_never_left() {
        let strip = Rect::new(3, 20, 2, 2);
        let mut b = Blitter::default();
        frame(&mut b, A, &[(r(1, 5), "chat", 0), (strip, "heart", 0)]);
        // the chat scrolls by one: the strip is not in it, and still not left to the terminal
        let wipe = b.shift_up(2, 18, 1).expect("the scroll goes ahead");
        assert!(wipe.contains(&strip), "wiped before the scroll: {wipe:?}");
        assert_eq!(
            frame(&mut b, A, &[(r(1, 4), "chat", 0), (strip, "heart", 0)]),
            1,
            "written once more, nothing else"
        );
        // the emote is deleted from the draft: nothing of it is remembered as on screen
        let wipe = b.shift_up(2, 18, 1).expect("the scroll goes ahead");
        assert!(wipe.contains(&strip));
        assert_eq!(frame(&mut b, A, &[(r(1, 3), "chat", 0)]), 0);
        assert_eq!(
            b.shift_up(2, 18, 1),
            Some(vec![]),
            "the strip is gone from the table, the chat row moved up: no placement is left outside the live rows"
        );
    }

    #[test]
    fn a_picture_on_a_row_the_terminal_redrew_is_written_again_in_place() {
        let mut b = Blitter::default();
        let ps = [(r(1, 4), "k", 0), (r(9, 8), "p", 0)];
        assert_eq!(frame(&mut b, A, &ps), 2);
        b.written(&[(30, 5), (0, 12), (31, 5)]);
        assert_eq!(
            in_place(&mut b, &ps),
            vec![true],
            "only the one on row 5, and in place"
        );
        b.written(&[(0, 3), (0, 6), (0, 10)]);
        assert_eq!(
            frame(&mut b, A, &ps),
            0,
            "rows beside the pictures wipe nothing"
        );
        assert_eq!(
            frame(&mut b, A, &ps),
            0,
            "a redraw counts for its own frame only"
        );
        b.written(&[(70, 9)]);
        assert_eq!(frame(&mut b, A, &ps), 1, "the bottom row of a picture");
    }

    #[test]
    fn a_picture_around_tmux_on_the_last_row_answers_only_to_writes_on_its_own_cells() {
        let mut b = Blitter::default();
        b.own_last_row(true);
        let bar = Rect::new(12, 22, 4, 2); // the window's last two rows
        let frame = |b: &mut Blitter, cells: &[(u16, u16)]| {
            b.push(bar, "k", 0, false);
            b.tmux_keeps(true);
            b.written(cells);
            b.take_emits(A).len()
        };
        assert_eq!(frame(&mut b, &[]), 1, "first time");
        assert!(b.has_last_row());
        // a key typed after it: the bar's row is written beside the picture, and tmux repaints the row
        assert_eq!(
            frame(&mut b, &[(20, 23), (21, 23)]),
            0,
            "unmoved, untouched"
        );
        assert_eq!(frame(&mut b, &[(30, 22)]), 0);
        // a write on its own cells wipes it
        assert_eq!(frame(&mut b, &[(13, 23)]), 1, "written again");
        // the rows above it are another matter: a picture there answers to its row (tmux keeps its copy)
        let mut b = Blitter::default();
        b.own_last_row(true);
        let chat = Rect::new(0, 5, 2, 2);
        b.push(chat, "c", 0, false);
        b.tmux_keeps(true);
        assert_eq!(b.take_emits(A).len(), 1);
        b.push(chat, "c", 0, false);
        b.tmux_keeps(true);
        b.written(&[(30, 5)]);
        assert_eq!(b.take_emits(A).len(), 1, "its row was repainted");
    }

    #[test]
    fn a_picture_whose_own_cells_were_written_goes_to_tmux_again_not_around_it() {
        let mut b = Blitter::default();
        let k = [(r(4, 4), "k", 0)];
        assert_eq!(frame(&mut b, A, &k), 1);
        for (cell, inside) in [
            ((5, 5), true),
            ((4, 4), true),
            ((3, 4), false),
            ((6, 4), false),
            ((5, 6), false),
        ] {
            b.written(&[(0, 4), cell, (0, 5)]);
            assert_eq!(in_place(&mut b, &k), vec![!inside], "{cell:?}");
        }
    }

    /// tmux keeps the pictures (`tmux_keeps`): what each frame writes, as (in place, after tmux drew).
    fn kept(b: &mut Blitter, around: bool, ps: &[(Rect, &str, usize)]) -> Vec<(bool, bool)> {
        for (rect, key, idx) in ps {
            b.push(*rect, key, *idx, false);
        }
        b.tmux_keeps(around);
        b.take_emits(A)
            .iter()
            .map(|q| (q.in_place, q.after))
            .collect()
    }

    #[test]
    fn a_moving_picture_is_written_again_after_tmux_drew_the_older_frame_it_keeps() {
        let mut b = Blitter::default();
        // first seen: it goes to tmux, whose copy is frame 0
        assert_eq!(kept(&mut b, true, &[(r(1, 5), "k", 0)]), [(false, false)]);
        // the frame moves on and nothing else happens: around tmux, which draws nothing
        assert_eq!(kept(&mut b, true, &[(r(1, 5), "k", 1)]), [(true, false)]);
        // a line of chat scrolls it up a row: tmux draws frame 0 over frame 1
        b.shift_up(0, 10, 1).unwrap();
        assert_eq!(kept(&mut b, true, &[(r(1, 4), "k", 1)]), [(true, true)]);
        // text written with no scroll does the same, wherever it was written
        b.written(&[(30, 9)]);
        assert_eq!(kept(&mut b, true, &[(r(1, 4), "k", 1)]), [(true, true)]);
        // the scroll and the next frame together: once, after tmux
        b.shift_up(0, 10, 1).unwrap();
        assert_eq!(kept(&mut b, true, &[(r(1, 3), "k", 2)]), [(true, true)]);
        // back on the frame tmux keeps: what it draws is right, the frame goes out as it always did
        b.shift_up(0, 10, 1).unwrap();
        assert_eq!(kept(&mut b, true, &[(r(1, 2), "k", 0)]), [(true, false)]);
        // and with nothing changed on that frame, nothing is written
        b.shift_up(0, 10, 1).unwrap();
        assert_eq!(kept(&mut b, true, &[(r(1, 1), "k", 0)]), []);
    }

    #[test]
    fn a_still_picture_tmux_keeps_is_never_written_again_for_a_scroll() {
        let mut b = Blitter::default();
        assert_eq!(kept(&mut b, true, &[(r(1, 5), "k", 0)]), [(false, false)]);
        b.shift_up(0, 10, 1).unwrap();
        assert_eq!(kept(&mut b, true, &[(r(1, 4), "k", 0)]), []);
    }

    #[test]
    fn with_no_way_around_tmux_the_frame_goes_to_tmux_and_is_the_copy_it_keeps() {
        let mut b = Blitter::default();
        assert_eq!(kept(&mut b, true, &[(r(1, 5), "k", 0)]), [(false, false)]);
        assert_eq!(kept(&mut b, true, &[(r(1, 5), "k", 1)]), [(true, false)]);
        // the pane's place is not known (just resized, or hidden): never "after", that is around tmux
        b.shift_up(0, 10, 1).unwrap();
        assert_eq!(kept(&mut b, false, &[(r(1, 4), "k", 1)]), [(true, false)]);
        // tmux was given frame 1 there: the next scroll on that frame needs nothing
        b.shift_up(0, 10, 1).unwrap();
        assert_eq!(kept(&mut b, true, &[(r(1, 3), "k", 1)]), []);
    }

    #[test]
    fn a_terminal_that_keeps_its_own_pictures_never_gets_one_twice() {
        let mut b = Blitter::default();
        assert_eq!(in_place(&mut b, &[(r(1, 5), "k", 0)]), [false]);
        assert_eq!(in_place(&mut b, &[(r(1, 5), "k", 1)]), [true]);
        b.shift_up(0, 10, 1).unwrap();
        b.push(r(1, 4), "k", 1, false);
        assert!(b.take_emits(A).is_empty(), "it scrolled with the text");
    }

    #[test]
    fn unchanged_skips() {
        let mut b = Blitter::default();
        assert_eq!(frame(&mut b, A, &[(r(1, 1), "k", 0)]), 1);
        assert_eq!(frame(&mut b, A, &[(r(1, 1), "k", 0)]), 0);
    }

    #[test]
    fn moved_emits() {
        let mut b = Blitter::default();
        frame(&mut b, A, &[(r(1, 1), "k", 0)]);
        assert_eq!(frame(&mut b, A, &[(r(1, 2), "k", 0)]), 1);
    }

    #[test]
    fn frame_advance_emits() {
        let mut b = Blitter::default();
        frame(&mut b, A, &[(r(1, 1), "k", 0)]);
        assert_eq!(frame(&mut b, A, &[(r(1, 1), "k", 1)]), 1);
    }

    #[test]
    fn other_emote_emits() {
        let mut b = Blitter::default();
        frame(&mut b, A, &[(r(1, 1), "k", 0)]);
        assert_eq!(frame(&mut b, A, &[(r(1, 1), "j", 0)]), 1);
    }

    #[test]
    fn overwritten_rect_emits_when_it_returns() {
        let mut b = Blitter::default();
        frame(&mut b, A, &[(r(1, 1), "k", 0)]);
        // a frame without it: text went over the cells
        assert_eq!(frame(&mut b, A, &[]), 0);
        assert_eq!(frame(&mut b, A, &[(r(1, 1), "k", 0)]), 1);
    }

    #[test]
    fn resize_reemits() {
        let mut b = Blitter::default();
        frame(&mut b, A, &[(r(1, 1), "k", 0)]);
        assert_eq!(
            frame(&mut b, Rect::new(0, 0, 90, 24), &[(r(1, 1), "k", 0)]),
            1
        );
    }

    #[test]
    fn a_plate_coming_or_going_under_a_picture_emits_it_again() {
        let mut b = Blitter::default();
        let on = |b: &mut Blitter, plated| {
            b.push(r(1, 1), "k", 0, plated);
            b.take_emits(A)
        };
        assert_eq!(on(&mut b, false).len(), 1);
        assert_eq!(on(&mut b, false).len(), 0);
        // the cursor lands on the row: its cells are rewritten, so the pixels went with them
        let e = on(&mut b, true);
        assert_eq!(e.len(), 1);
        assert!(
            !e[0].in_place,
            "the cells under it changed: not a frame advance"
        );
        assert_eq!(on(&mut b, true).len(), 0);
        // …and leaves
        assert_eq!(on(&mut b, false).len(), 1);
    }
}
