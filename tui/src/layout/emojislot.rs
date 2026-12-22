//! an emoji on the bare console's picture tier. the console's own font has no
//! emoji (each one is the font's stand-in block), so there an emoji is a
//! picture from the system's colour emoji font, in the two cells its text takes,
//! on the text row: a line is as tall as it was. on a big line it grows by the
//! emote's own scale. its cells are held blank while it is built and the
//! picture swaps in place; an emoji with no picture shows the console's stand-in
//! (conemoji.rs) in the same cells, so a line never moves either way.

use super::{cols, Place, RowPlan, Rows};
use crate::emote::emojikey;
use crate::emote::fb::{FbEmotes, Slot};
use heatsync_core::emoji::{pieces, Piece};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use unicode_width::UnicodeWidthChar;

impl Rows {
    /// a word with emoji in it: its text as text, each emoji a picture slot. it
    /// wraps as one word, and one wider than a row breaks between its pieces.
    pub(super) fn emoji_word(&mut self, word: &str, style: Style, fb: &FbEmotes) {
        if self.full {
            return;
        }
        let rows = emojikey::rows(self.big, self.small_emoji);
        let ew = emojikey::width(rows);
        let ww = pieces(word).fold(0u16, |n, p| {
            n.saturating_add(match p {
                Piece::Emoji(_) => ew,
                Piece::Text(t) => cols(t),
            })
        });
        let lead = u16::from(!self.at_row_start());
        if self.col.saturating_add(lead).saturating_add(ww) > self.maxw && !self.at_row_start() {
            self.newline();
            if self.full {
                return;
            }
        }
        if !self.at_row_start() {
            self.spans.push(Span::raw(" "));
            self.col += 1;
        }
        for p in pieces(word) {
            if self.full {
                return;
            }
            match p {
                Piece::Emoji(e) => self.emoji(e, rows, ew, style, fb),
                Piece::Text(t) => self.text_piece(t, style),
            }
        }
    }

    /// a reply's context row on the picture tier: its dim runs as text, each emoji a picture slot, all on
    /// one row cut to the pane. never big, and always on black: the row stays off the stripe and off every
    /// fill, so its pictures are the black copies whatever the message under it wears.
    pub(super) fn reply_row(spans: Vec<Span<'static>>, maxw: u16, fb: &FbEmotes) -> RowPlan {
        let mut b = Rows::new(maxw);
        let ew = emojikey::width(1);
        'row: for sp in &spans {
            for p in pieces(&sp.content) {
                match p {
                    Piece::Emoji(e) => {
                        if b.col.saturating_add(ew) > b.maxw {
                            break 'row;
                        }
                        b.emoji(e, 1, ew, sp.style, fb);
                    }
                    Piece::Text(t) => {
                        let avail = b.maxw.saturating_sub(b.col);
                        let mut used = 0u16;
                        let chunk: String =
                            t.chars()
                                .take_while(|c| {
                                    used = used.saturating_add(
                                        UnicodeWidthChar::width(*c).unwrap_or(0) as u16,
                                    );
                                    used <= avail
                                })
                                .collect();
                        let cut = chunk.len() < t.len();
                        b.col += cols(&chunk);
                        if !chunk.is_empty() {
                            b.spans.push(Span::styled(chunk, sp.style));
                        }
                        if cut {
                            break 'row;
                        }
                    }
                }
            }
        }
        RowPlan {
            line: Line::from(b.spans),
            places: b.places,
            h: 1,
        }
    }

    /// one emoji's slot, on this row or the next.
    fn emoji(&mut self, e: &str, rows: u16, ew: u16, style: Style, fb: &FbEmotes) {
        if self.col.saturating_add(ew) > self.maxw && !self.at_row_start() {
            self.newline();
            if self.full {
                return;
            }
        }
        if self.col.saturating_add(ew) > self.maxw {
            // no row holds it: a big line goes normal, a normal one drops it as a
            // glyph wider than the row
            self.big_miss |= self.big;
            return;
        }
        let key = crate::zebra::picture_key(emojikey::key(e, rows), self.under);
        self.pic_h = self.pic_h.max(rows);
        let pad = |n: u16| Span::raw(" ".repeat(usize::from(n)));
        match fb.emoji(&key) {
            Slot::Ready => {
                self.places.push(Place {
                    col: self.col,
                    w: ew,
                    key,
                });
                self.spans.push(pad(ew));
            }
            Slot::Loading => self.spans.push(pad(ew)),
            Slot::Missing => {
                let s = crate::conemoji::STAND_IN;
                self.spans
                    .push(Span::styled(s, crate::conemoji::style(style)));
                self.spans.push(pad(ew.saturating_sub(cols(s))));
            }
        }
        self.col += ew;
    }

    /// a mark of the row's own prefix (the heatsync flame, a picked heatsync badge) on the console's
    /// picture tier: the two cells an emoji takes, a picture once it is built. until then, and for
    /// good where nothing can draw it (no emoji font), `stand` holds the first cell and the second is
    /// blank: the same width as the picture, so a line never moves either way.
    pub(super) fn mark_slot(&mut self, cluster: &str, stand: Span<'static>, fb: &FbEmotes) {
        let w = emojikey::W;
        let key = crate::zebra::picture_key(emojikey::key(cluster, 1), self.under);
        if fb.emoji(&key) == Slot::Ready {
            self.places.push(Place {
                col: self.col,
                w,
                key,
            });
            self.prefix(Span::raw(" ".repeat(usize::from(w))), w);
        } else {
            self.prefix(stand, 1);
            self.prefix(Span::raw(" ".repeat(usize::from(w - 1))), w - 1);
        }
    }

    /// the text between emoji: what fits on this row, the rest on the next.
    fn text_piece(&mut self, t: &str, style: Style) {
        let mut rest = t;
        while !rest.is_empty() && !self.full {
            let avail = self.maxw.saturating_sub(self.col);
            let mut used = 0u16;
            let chunk: String = rest
                .chars()
                .take_while(|c| {
                    used = used.saturating_add(UnicodeWidthChar::width(*c).unwrap_or(0) as u16);
                    used <= avail
                })
                .collect();
            if chunk.is_empty() {
                if self.at_row_start() {
                    return; // a glyph wider than a whole row: dropped, as `word` does
                }
                self.newline();
                continue;
            }
            rest = &rest[chunk.len()..];
            self.col += cols(&chunk);
            self.spans.push(Span::styled(chunk, style));
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::super::*;
    use crate::emote::emojikey;
    use crate::emote::fb::Slot;
    use crate::emote::fbdev::MemDev;
    use crate::emote::fbpack::{test_format, Format};
    use crate::emote::render::EMOTE_H;
    use heatsync_core::emote::Emote;
    use image::{Rgba, RgbaImage};
    use std::sync::Arc;

    /// a 40x4-cell console of 8x16 cells, in memory.
    pub(crate) fn console() -> (FbEmotes, Format) {
        let fmt = Format {
            xres: 320,
            yres: 64,
            line_len: 320 * 4,
            ..test_format(4)
        };
        let dev = Arc::new(MemDev::new(fmt.line_len * fmt.yres));
        (FbEmotes::test(dev, fmt.clone(), 8, 16), fmt)
    }

    fn red() -> RgbaImage {
        RgbaImage::from_pixel(34, 32, Rgba([255, 0, 0, 255]))
    }

    fn msg(text: &str) -> Message {
        Message {
            platform: Platform::Twitch,
            user: "u".into(),
            text: text.into(),
            color: None,
            badges: Vec::new(),
            id: None,
            gone: None,
            reply_to: None,
            note: None,
            extra: Default::default(),
            emotes: None,
            tags: Vec::new(),
            heat: 0.0,
            uid: None,
        }
    }

    fn kappa() -> EmoteSet {
        EmoteSet::from_list([Emote {
            name: "Kappa".into(),
            url: "u/Kappa".into(),
            provider: "7tv".into(),
            id: "Kappa".into(),
            animated: false,
            zero_width: false,
            global: false,
            kind: Default::default(),
            season: None,
            pop: 0,
            real: None,
        }])
    }

    fn text(r: &RowPlan) -> String {
        r.line.spans.iter().map(|s| s.content.as_ref()).collect()
    }

    const BIG: Look<'static> = Look {
        marks: crate::layout::Marks {
            flame: true,
            first: true,
            platform: true,
            bar: true,
            dim: true,
        },
        leg: None,
        me: &[],
        tag_platform: false,
        stamps: false,
        twelve: false,
        seconds: false,
        heat: 0,
        preview: None,
        user: None,
        big_rows: 40,
        badges: None,
        zebra: false,
        under: crate::zebra::Under::Black,
        tagged: None,
        emoji_small: false,
    };

    #[test]
    fn on_the_console_an_emoji_holds_its_four_cells_and_becomes_a_picture() {
        let (fb, fmt) = console();
        let mode = EmoteMode::Fb(&fb);
        let m = msg("hi 🌇 you");
        // asked for and still being built: its four cells are held blank
        let loading = layout_message(&m, EmoteSet::none(), mode, 40, &Look::default());
        assert_eq!(text(&loading[0]), "u: hi      you");
        assert!(loading[0].places.is_empty());
        // built: a picture in exactly those cells, two rows tall
        let key = emojikey::key("🌇", 2);
        fb.test_ready_emoji(&fmt, &key, red());
        let ready = layout_message(&m, EmoteSet::none(), mode, 40, &Look::default());
        assert_eq!(
            text(&ready[0]),
            text(&loading[0]),
            "nothing moves when it lands"
        );
        assert_eq!(ready[0].h, 2);
        let p = &ready[0].places[0];
        assert_eq!((p.col, p.w, p.key.as_str()), (6, 4, key.as_str()));
        // glued to a word: still a picture, the word's letters around it
        let glued = layout_message(&msg("lol🌇!"), EmoteSet::none(), mode, 40, &Look::default());
        assert_eq!(text(&glued[0]), "u: lol    !");
        assert_eq!(glued[0].places[0].col, 6);
    }

    fn reply(text: &str) -> Message {
        let mut m = msg("yes");
        m.reply_to = Some("tar".into());
        m.extra.reply_text = text.into();
        m
    }

    #[test]
    fn a_replys_context_row_draws_its_emoji_as_pictures_on_black_and_stays_one_dim_row() {
        let (fb, fmt) = console();
        let mode = EmoteMode::Fb(&fb);
        let m = reply("so 🌆 nice");
        let key = emojikey::key("🌆", 1);
        let on_stripe = Look {
            under: crate::zebra::Under::Stripe,
            ..Look::default()
        };
        // asked for and still being built: its four cells are held blank, never the `::`
        let loading = layout_message(&m, EmoteSet::none(), mode, 40, &on_stripe);
        assert_eq!(text(&loading[0]), "↪@tar: so    nice");
        assert!(loading[0].places.is_empty());
        // built: a picture in exactly those cells, the black one (the row is never on a stripe)
        fb.test_ready_emoji(&fmt, &key, red());
        let ready = layout_message(&m, EmoteSet::none(), mode, 40, &on_stripe);
        assert_eq!(
            text(&ready[0]),
            text(&loading[0]),
            "nothing moves when it lands"
        );
        assert!(!text(&ready[0]).contains("::"));
        assert_eq!(ready.len(), 2);
        assert_eq!(ready[0].h, 1);
        let p = &ready[0].places[0];
        assert_eq!((p.col, p.w, p.key.as_str()), (10, 2, key.as_str()));
        // the words around it stay dim
        assert!(ready[0]
            .line
            .spans
            .iter()
            .filter(|s| !s.content.trim().is_empty())
            .all(|s| s.style == crate::palette::DIM_TAG));
        // cut to the pane: one row, the picture never past its edge
        for w in 8..24 {
            let rows = layout_message(&m, EmoteSet::none(), mode, w, &Look::default());
            assert_eq!(rows.len(), 2, "{w}");
            assert!(rows[0].line.width() <= usize::from(w), "{w}");
            assert!(rows[0].places.iter().all(|p| p.col + p.w <= w), "{w}");
        }
    }

    #[test]
    fn a_replys_emoji_with_no_picture_keeps_the_stand_in_and_every_other_tier_keeps_it_as_text() {
        let (mut fb, _) = console();
        let key = emojikey::key("🇯🇯", 1);
        assert_eq!(fb.test_settle(&key), Slot::Missing);
        let rows = layout_message(
            &reply("a 🇯🇯 b"),
            EmoteSet::none(),
            EmoteMode::Fb(&fb),
            40,
            &Look::default(),
        );
        assert_eq!(text(&rows[0]), "↪@tar: a :: b");
        let store = EmoteStore::test_store(8, 16);
        for mode in [EmoteMode::Term(&store), EmoteMode::Text] {
            let rows = layout_message(&reply("a 🌆"), EmoteSet::none(), mode, 40, &Look::default());
            assert_eq!(text(&rows[0]), "↪@tar: a 🌆");
            assert!(rows[0].places.is_empty());
        }
    }

    #[test]
    fn an_emoji_in_a_line_is_the_emotes_height_by_default_and_a_big_line_gets_four_rows() {
        let (fb, _) = console();
        let mode = EmoteMode::Fb(&fb);
        let rows = layout_message(
            &msg("hi 🌇 you"),
            EmoteSet::none(),
            mode,
            40,
            &Look::default(),
        );
        assert_eq!(rows[0].h, crate::emote::render::EMOTE_H, "two rows tall");
        let at = rows[0]
            .line
            .spans
            .iter()
            .map(|s| s.content.as_ref())
            .collect::<String>();
        assert_eq!(
            at, "u: hi      you",
            "four cells held, the line does not move"
        );
        let big = layout_message(&msg("🌇"), EmoteSet::none(), mode, 40, &BIG);
        assert_eq!(big[0].h, crate::emote::render::BIG_H, "four rows tall");
    }

    #[test]
    fn every_other_tier_keeps_the_emoji_as_text() {
        let store = EmoteStore::test_store(8, 16);
        for mode in [EmoteMode::Term(&store), EmoteMode::Text] {
            let rows = layout_message(&msg("hi 🌇"), EmoteSet::none(), mode, 40, &Look::default());
            assert_eq!(text(&rows[0]), "u: hi 🌇");
            assert!(rows[0].places.is_empty());
        }
    }

    #[test]
    fn an_emoji_with_no_picture_is_the_stand_in_in_the_same_cells() {
        let (mut fb, _) = console();
        // no font joins this, on any machine (no such flag)
        let key = emojikey::key("🇯🇯", 2);
        assert_eq!(fb.test_settle(&key), Slot::Missing);
        let rows = layout_message(
            &msg("a 🇯🇯 b"),
            EmoteSet::none(),
            EmoteMode::Fb(&fb),
            40,
            &Look::default(),
        );
        assert_eq!(text(&rows[0]), "u: a ::   b");
        assert!(rows[0].places.is_empty());
    }

    #[test]
    fn a_big_line_draws_its_emoji_at_the_emote_scale_on_the_text_rows() {
        let (fb, fmt) = console();
        let mode = EmoteMode::Fb(&fb);
        let big = emojikey::key("🌇", 4);
        fb.test_ready_emoji(&fmt, &big, red());
        // emoji alone: four rows (the big emote's), eight cells each
        let alone = layout_message(&msg("🌇🌇"), EmoteSet::none(), mode, 80, &BIG);
        assert_eq!(alone[0].h, BIG_H);
        let w: Vec<(u16, u16)> = alone[0].places.iter().map(|p| (p.col, p.w)).collect();
        assert_eq!(w, [(3, 8), (11, 8)]);
        assert!(alone[0].places.iter().all(|p| p.key == big));
        // beside a big emote the row is the emote's height and the emoji keeps its own
        let with = layout_message(&msg("Kappa 🌇"), &kappa(), mode, 40, &BIG);
        assert_eq!(with[0].h, BIG_H);
        assert!(with[0].places.iter().any(|p| p.key == big && p.w == 8));
        // a word makes the line normal: the emotes' height, four cells
        let normal = layout_message(&msg("🌇 hi"), EmoteSet::none(), mode, 40, &BIG);
        assert_eq!(normal[0].h, EMOTE_H);
        // the 1x setting takes it back to a row of text and the old big size
        let small = Look {
            emoji_small: true,
            ..BIG
        };
        let normal = layout_message(&msg("🌇 hi"), EmoteSet::none(), mode, 40, &small);
        assert_eq!(normal[0].h, 1);
        let big = layout_message(&msg("🌇"), EmoteSet::none(), mode, 40, &small);
        assert_eq!(big[0].h, BIG_SCALE);
    }

    #[test]
    fn a_run_of_emoji_wider_than_the_row_wraps_between_them() {
        let (fb, fmt) = console();
        let key = emojikey::key("😂", 2);
        fb.test_ready_emoji(&fmt, &key, red());
        let rows = layout_message(
            &msg(&"😂".repeat(30)),
            EmoteSet::none(),
            EmoteMode::Fb(&fb),
            20,
            &Look::default(),
        );
        assert!(rows.len() > 1);
        assert!(rows.iter().all(|r| r.line.width() <= 20));
        let placed: usize = rows.iter().map(|r| r.places.len()).sum();
        assert!(placed >= 20, "{placed}");
        assert!(rows
            .iter()
            .all(|r| r.places.iter().all(|p| p.col + p.w <= 20)));
    }

    /// the flame's three cells on a one-row line: its picture, or the `H` in the same cells.
    fn flame_row(fb: &FbEmotes, user: &UserLook, stripe: bool) -> (String, Vec<Place>) {
        let look = Look {
            user: Some(user),
            zebra: stripe,
            ..Look::default()
        };
        let mut m = msg("hi");
        m.extra.stripe = stripe;
        let rows = layout_message(&m, EmoteSet::none(), EmoteMode::Fb(fb), 40, &look);
        let r = &rows[0];
        (
            text(r),
            r.places
                .iter()
                .map(|p| Place {
                    col: p.col,
                    w: p.w,
                    key: p.key.clone(),
                })
                .collect(),
        )
    }

    fn known() -> UserLook {
        UserLook {
            known: true,
            ..Default::default()
        }
    }

    #[test]
    fn on_the_console_a_heatsync_users_flame_is_a_picture_and_never_an_h() {
        let (fb, fmt) = console();
        let flame = emojikey::key("\u{1f525}", 1);
        // asked for, still being built: the `H` holds the cells (and the picture is requested)
        let before = fb.test_cached();
        let (loading, places) = flame_row(&fb, &known(), false);
        assert_eq!(loading, "H  u: hi");
        assert!(places.is_empty());
        assert_eq!(
            fb.test_cached(),
            before + 1,
            "the flame picture was asked for"
        );
        // built: a picture in the two cells, no `H` anywhere, nothing moved
        fb.test_ready_emoji(&fmt, &flame, red());
        let (ready, places) = flame_row(&fb, &known(), false);
        assert_eq!(ready, "   u: hi");
        assert!(!ready.contains('H'));
        assert_eq!(ready.len(), loading.len(), "the line does not move");
        assert_eq!(places.len(), 1);
        assert_eq!((places[0].col, places[0].w), (0, 2));
        assert_eq!(places[0].key, flame);
        // on a stripe it is its own copy, flattened onto the stripe
        let striped = crate::zebra::picture_key(flame.clone(), crate::zebra::Under::Stripe);
        fb.test_ready_emoji(&fmt, &striped, red());
        let (_, on_stripe) = flame_row(&fb, &known(), true);
        assert_eq!(on_stripe[0].key, striped);
    }

    #[test]
    fn with_no_emoji_font_the_flame_stays_the_h() {
        let (fb, _) = console();
        fb.test_missing_emoji(&emojikey::key("\u{1f525}", 1));
        let (row, places) = flame_row(&fb, &known(), false);
        assert_eq!(row, "H  u: hi");
        assert!(places.is_empty());
    }

    #[test]
    fn a_picked_badge_is_a_picture_that_replaces_the_flame() {
        let (fb, fmt) = console();
        let flame = emojikey::key("\u{1f525}", 1);
        let star = emojikey::key(&emojikey::mark("plus_12m"), 1);
        fb.test_ready_emoji(&fmt, &flame, red());
        fb.test_ready_emoji(&fmt, &star, red());
        let picked = UserLook {
            known: true,
            badge: heatsync_core::hsbadge::by_id("plus_12m"),
            ..Default::default()
        };
        let (row, places) = flame_row(&fb, &picked, false);
        // the badge's picture trails the name; the flame is gone, the `H` and the `★` too
        assert_eq!(places.len(), 1, "one heatsync mark per name");
        assert_eq!(places[0].key, star);
        assert_eq!((places[0].col, places[0].w), (2, 2), "{row:?}");
        assert!(
            !row.contains('H') && !row.contains('★') && !row.contains('*'),
            "{row:?}"
        );
        assert!(row.starts_with("u"), "{row:?}");
    }

    #[test]
    fn a_picked_badge_waiting_on_its_picture_keeps_its_width_as_the_plain_glyph() {
        let (fb, fmt) = console();
        let picked = UserLook {
            badge: heatsync_core::hsbadge::by_id("ember"),
            ..Default::default()
        };
        let (waiting, none) = flame_row(&fb, &picked, false);
        assert!(none.is_empty());
        // the glyph (the console turns it into ascii at the frame) holds the first cell
        assert_eq!(waiting, "u \u{25b2} : hi");
        fb.test_ready_emoji(&fmt, &emojikey::key(&emojikey::mark("ember"), 1), red());
        let (ready, places) = flame_row(&fb, &picked, false);
        assert_eq!(
            ready.chars().count(),
            waiting.chars().count(),
            "nothing moves"
        );
        assert_eq!(places.len(), 1);
    }

    #[test]
    fn no_other_tier_asks_for_a_picture_of_the_flame_or_a_badge() {
        let store = EmoteStore::test_store(8, 16);
        let picked = UserLook {
            badge: heatsync_core::hsbadge::by_id("ember"),
            ..Default::default()
        };
        for mode in [EmoteMode::Term(&store), EmoteMode::Text] {
            for user in [known(), picked.clone()] {
                let look = Look {
                    user: Some(&user),
                    ..Look::default()
                };
                let rows = layout_message(&msg("hi"), EmoteSet::none(), mode, 40, &look);
                assert!(rows[0].places.is_empty());
            }
        }
    }
}
