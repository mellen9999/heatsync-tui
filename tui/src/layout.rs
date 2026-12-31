use crate::emote::fb::FbEmotes;
use crate::emote::render::{big_key, EmoteStore, BIG_H, EMOTE_H, MAX_W};
use crate::paints::UserLook;
use crate::palette;
use heatsync_core::emote::{segments_with, EmoteSet, Segment};
use heatsync_core::i18n::tr;
use heatsync_core::markup::{Mark, Style as MarkStyle};
use heatsync_core::only::{self, BIG_SCALE};
use heatsync_core::paint::Paint;
use heatsync_core::{Badge, Message, Platform, SendMark, Tag, TagKind};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use std::time::Duration;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

mod emojipic;
mod emojislot;
pub(crate) mod marklogo;

/// which emote backend a channel column should draw with this frame.
#[derive(Clone, Copy)]
pub(crate) enum EmoteMode<'a> {
    Term(&'a EmoteStore),
    Fb(&'a FbEmotes),
    Text,
}

impl EmoteMode<'_> {
    /// this emote's width in cells once it's loaded, else None. width is
    /// per-emote (derived from its real aspect and the terminal's cell aspect),
    /// so a square emote reads square and a wide one isn't crushed. `None`
    /// doubles as "not ready" — the layout falls back to the emote's name.
    pub(crate) fn cells(&self, url: &str) -> Option<u16> {
        match self {
            EmoteMode::Term(s) => s.cells(url),
            EmoteMode::Fb(f) => f.cells(url),
            EmoteMode::Text => None,
        }
    }

    /// are a line's badges built as one picture per run? only where tmux keeps the sixel itself: its
    /// pictures are counted (see picbudget.rs), and one picture for a run of badges spends the least.
    pub(crate) fn joins_badges(&self) -> bool {
        matches!(self, EmoteMode::Term(s) if s.picture_cap().is_some())
    }

    /// does a cell written on a row with a picture wipe the picture (tmux keeping the sixel itself)? a name that
    /// changes colour there redraws every emote and badge beside it, so the paints hold still (paintclock.rs).
    pub(crate) fn keeps_pictures(&self) -> bool {
        matches!(self, EmoteMode::Term(s) if s.keeps_pictures())
    }

    /// did this picture fail to load (it stays what it was: a letter, or its own pictures)?
    pub(crate) fn failed(&self, key: &str) -> bool {
        match self {
            EmoteMode::Term(s) => s.failed(key),
            EmoteMode::Fb(f) => f.failed(key),
            EmoteMode::Text => false,
        }
    }

    /// one cell in pixels where pictures can be drawn (a video's still is laid out by it); `None` in text
    /// mode.
    pub(crate) fn cell_px(&self) -> Option<(u16, u16)> {
        match self {
            EmoteMode::Term(s) => Some(s.cell_px()),
            EmoteMode::Fb(f) => Some(f.cell_px()),
            EmoteMode::Text => None,
        }
    }

    /// a layout needs this video still and no one asked for it: asked for now (the console) or at the next
    /// pump (a terminal). the load itself is always on a loader thread.
    pub(crate) fn want_still(&self, key: &str) {
        match self {
            EmoteMode::Term(s) => s.want(key),
            EmoteMode::Fb(f) => f.request(key),
            EmoteMode::Text => {}
        }
    }

    /// a layout needs this picture and no one asked for it: it is asked for at the next pump.
    pub(crate) fn want(&self, key: &str) {
        if let EmoteMode::Term(s) = self {
            s.want(key);
        }
    }

    /// the footprint a not-yet-loaded emote is laid out at. `None` in text mode,
    /// where emote names are just words on the line.
    pub(crate) fn square_cells(&self) -> Option<u16> {
        match self {
            EmoteMode::Term(s) => Some(s.square_cells()),
            EmoteMode::Fb(f) => Some(f.square_cells()),
            EmoteMode::Text => None,
        }
    }

    /// do pictures here need their own copy to sit on a stripe (the console)?
    pub(crate) fn needs_bg(&self) -> bool {
        match self {
            // a sixel picture lets the cell's colour show through itself (emote/render.rs `cut_out`)
            EmoteMode::Term(_) => false,
            EmoteMode::Fb(_) => true,
            EmoteMode::Text => false,
        }
    }

    /// [`Self::square_cells`] for a big emote. `None` in text mode, where there
    /// is nothing to enlarge.
    pub(crate) fn big_square_cells(&self) -> Option<u16> {
        match self {
            EmoteMode::Term(s) => Some(s.big_square_cells()),
            EmoteMode::Fb(f) => Some(f.big_square_cells()),
            EmoteMode::Text => None,
        }
    }

    /// the width every badge slot is while pictures can show; `None` in text mode.
    pub(crate) fn badge_cells(&self) -> Option<u16> {
        match self {
            EmoteMode::Term(s) => Some(s.badge_cells()),
            EmoteMode::Fb(f) => Some(f.badge_cells()),
            EmoteMode::Text => None,
        }
    }

    /// how long until any loaded emote flips to its next frame.
    pub(crate) fn next_flip_in(&self) -> Option<Duration> {
        match self {
            EmoteMode::Term(s) => s.next_flip_in(),
            EmoteMode::Fb(f) => f.next_flip_in(),
            EmoteMode::Text => None,
        }
    }
}

/// walk a message's emote STACKS in order, yielding each stack's cache key.
/// core's [`heatsync_core::emote::segments`] owns the grammar — zero-width overlays, `w!`-style BTTV
/// prefixes, `z!` forcing, FFZ effect words. shared by layout and prefetch.
/// with `big` (the setting is on), a line that draws its pictures big yields
/// each stack's big key too.
pub(crate) fn each_stack(
    text: &str,
    set: &EmoteSet,
    refs: &EmoteSet,
    big: bool,
    mut f: impl FnMut(&str),
) {
    let segs = segments_with(text, set, refs);
    let big = big && only::verdict_of(&segs).big;
    for seg in &segs {
        if let Segment::Stack(s) = seg {
            let key = s.key();
            f(&key);
            if big {
                f(&big_key(&key));
            }
        }
    }
}

/// truncate a label to fit `w` display columns (one spare cell, as before).
pub(crate) fn fit(s: String, w: u16) -> String {
    let w = w as usize;
    if UnicodeWidthStr::width(s.as_str()) <= w {
        s
    } else {
        // cut by display columns, not chars: a wide (cjk) char is 2 cells.
        let mut out = String::new();
        let mut used = 0usize;
        for c in s.chars() {
            let cw = UnicodeWidthChar::width(c).unwrap_or(0);
            if used + cw > w.saturating_sub(1) {
                break;
            }
            out.push(c);
            used += cw;
        }
        out
    }
}

/// clip or pad `s` to EXACTLY `w` display columns. the emote placeholder has to
/// occupy the same footprint the image will, or the line shifts when it loads.
fn fit_exact(s: &str, w: u16) -> String {
    let w = w as usize;
    let mut out = String::with_capacity(w);
    let mut used = 0usize;
    for c in s.chars() {
        let cw = UnicodeWidthChar::width(c).unwrap_or(0);
        if used + cw > w {
            break;
        }
        out.push(c);
        used += cw;
    }
    out.extend(std::iter::repeat_n(' ', w - used));
    out
}

/// a reserved emote slot: column offset within the channel body + its stack key.
pub(crate) struct Place {
    pub(crate) col: u16,
    /// this emote's own width in cells — square emotes and wide emotes get
    /// different footprints instead of one fixed block.
    pub(crate) w: u16,
    pub(crate) key: String,
}

/// my names, platform by platform: a name pings only on lines of its own platform (your twitch name on twitch
/// lines, your kick name on kick lines, your youtube handle on youtube lines), so a stranger on the other
/// platform who shares it is nobody. a terminal that knows none by platform (a name list set whole) takes the whole
/// list for every platform.
#[derive(Clone, Copy, Default)]
pub(crate) struct Names<'a> {
    twitch: &'a [String],
    kick: &'a [String],
    youtube: &'a [String],
}

impl<'a> Names<'a> {
    /// nobody's names.
    #[cfg(test)]
    pub(crate) const NONE: Names<'static> = Names {
        twitch: &[],
        kick: &[],
        youtube: &[],
    };

    /// one list for every platform (a name list known only whole).
    #[cfg(test)]
    pub(crate) fn all(all: &'a [String]) -> Names<'a> {
        Names::of(all, &[], &[], &[])
    }

    pub(crate) fn of(
        all: &'a [String],
        twitch: &'a [String],
        kick: &'a [String],
        youtube: &'a [String],
    ) -> Names<'a> {
        if twitch.is_empty() && kick.is_empty() && youtube.is_empty() {
            return Names {
                twitch: all,
                kick: all,
                youtube: all,
            };
        }
        Names {
            twitch,
            kick,
            youtube,
        }
    }

    /// the names that count on `p`.
    pub(crate) fn on(&self, p: heatsync_core::Platform) -> &'a [String] {
        match p {
            heatsync_core::Platform::Twitch => self.twitch,
            heatsync_core::Platform::Kick => self.kick,
            heatsync_core::Platform::Youtube => self.youtube,
        }
    }
}

/// does `text` address any of my names (twitch, kick + youtube logins): the site's whole-word rule
/// (`heatsync_core::mention`), so "@Alice," and "(alice)" ping and "alices" does not.
pub(crate) fn mentions_any(text: &str, me: &[String]) -> bool {
    heatsync_core::mention::names_any(text, me)
}

/// is `reply_to` (the display name a line answers) one of my names?
pub(crate) fn replies_to_me(reply_to: Option<&str>, me: &[String]) -> bool {
    // a youtube reply names `@handle`: the `@` is not part of the name on either side
    reply_to.is_some_and(|r| {
        let r = heatsync_core::filter::key(r);
        !r.is_empty() && me.iter().any(|n| heatsync_core::filter::key(n) == r)
    })
}

/// the one gate every ping goes through (the highlight, the bar, the unread mark, the bell and
/// notification, the mentions row): does this line ping me? it must name me, answer me, or match a
/// highlight rule that notifies, and its sender must be allowed to ping at all (not blocked, not on the
/// no-pings list). the sender's say is the look the filters put on the line, so a list change reaches
/// the lines already on screen.
pub(crate) fn pings_me(m: &heatsync_core::Message, names: Names) -> bool {
    let me = names.on(m.platform);
    heatsync_core::filter::may_ping(m)
        && (mentions_any(&m.text, me)
            || replies_to_me(m.reply_to.as_deref(), me)
            || heatsync_core::filter::notifies(m))
}

/// the marks a row wears on its own, each with a switch of its own on every heatsync app: the dim `first message` tag, the platform bar of a merged tab, the heat badge before a
/// twitch name. all on by default.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Marks {
    pub(crate) first: bool,
    pub(crate) platform: bool,
    pub(crate) badge: bool,
    /// a removed line goes grey and stays readable (`dim_timeouts`, the site's `dimTimeouts`); off, it is
    /// struck through as well.
    pub(crate) dim: bool,
}

impl Default for Marks {
    fn default() -> Marks {
        Marks {
            first: true,
            platform: true,
            badge: true,
            dim: true,
        }
    }
}

/// how a message is laid out beyond its own fields.
#[derive(Clone, Copy, Default)]
pub(crate) struct Look<'a> {
    /// which of the row's own marks are on.
    pub(crate) marks: Marks,
    /// my names — a line that mentions or answers one of its own platform gets the ping bar.
    pub(crate) me: Names<'a>,
    /// merged tab: a bar in the platform's hue marks each line's origin.
    pub(crate) tag_platform: bool,
    /// dim `HH:MM` before each line.
    pub(crate) stamps: bool,
    /// the stamp reads `2:05pm`, not `14:05` (`H`).
    pub(crate) twelve: bool,
    /// the stamp counts seconds too: `14:05:09` (`timestamp_seconds`).
    pub(crate) seconds: bool,
    /// the dim row under the line that names its first link (`↳ title — host`), once heatsync's resolver
    /// answered (`link_previews`).
    pub(crate) preview: Option<&'a str>,
    /// a youtube link of the line draws the video's still under it (`link_previews`, and the frame's
    /// pictures have room for one: see `picbudget`).
    pub(crate) still: bool,
    /// the pictures the still is drawn by when the line's own emotes are words (a line the frame's pictures
    /// could not dress still has its video's still, from the one picture kept for it): the line's own mode
    /// when `None`.
    pub(crate) still_mode: Option<EmoteMode<'a>>,
    /// the sender's heatsync heat, once asked for (0 = none held, or not a twitch row): it draws the heat badge.
    pub(crate) heat: u64,
    /// the sender's heatsync name paint / picked color, once resolved.
    pub(crate) user: Option<&'a UserLook>,
    /// the pane's height, when big emote-only lines are on (0 = off): a big line
    /// has to fit in it, or it draws at the normal size.
    pub(crate) big_rows: u16,
    /// `zebra=on`: every other message is on a stripe.
    pub(crate) zebra: bool,
    /// set by the layout itself for the message in hand: what its pictures sit on.
    pub(crate) under: crate::zebra::Under,
    /// the tab's badge pictures; `None` = badges stay letters (the setting is off).
    pub(crate) badges: Option<crate::badgepics::BadgeView<'a>>,
    /// the colour a tagged name wears: this tab's chatter of that name, or None = plain.
    pub(crate) tagged: Option<Tagger<'a>>,
    /// the paint a tagged name wears instead of its one colour: that chatter's paint when they have one
    /// shown here (None = the name keeps its colour). asked with the same arguments as `tagged`.
    pub(crate) tag_paint: Option<TagPaint<'a>>,
    /// a row's channel (platform, room) → its number among that platform's in the tab, when the tab holds
    /// two or more: the `[T2]` mark. None = no numbers (a lone channel of a platform wears none).
    pub(crate) leg: Option<LegNo<'a>>,
    /// the tab's youtube channel and the video it is on now (`""` = none): where a youtube logo links when the
    /// line names neither (`emote::logo::link_of`).
    pub(crate) yt_tab: (&'a str, &'a str),
    /// `emoji_size=1x`: a line's emoji on the console stay one row tall, not the emotes' height.
    pub(crate) emoji_small: bool,
    /// the whole months the person this line answers has been a heatsync plus member (None = not one, or not
    /// heard here): their `H` stands after the name on the reply row, as the other apps draw it.
    pub(crate) reply_plus: Option<u32>,
}

/// (platform of the line, the room it was said in) → the channel's number among that platform's in the tab.
pub(crate) type LegNo<'a> = &'a dyn Fn(Platform, &str) -> Option<usize>;

/// (platform of the line, the name, whether it had an `@`) → that chatter's name colour.
pub(crate) type Tagger<'a> = &'a dyn Fn(Platform, &str, bool) -> Option<Color>;

/// (platform of the line, the name, whether it had an `@`, the whole tagged text) → the runs of colour that
/// chatter's paint cuts that text into, the way their own row's name is (see `paintruns`; the cut is cached,
/// so this hands back a shared pointer, never a copy). None = no paint shown for them.
pub(crate) type TagPaint<'a> =
    &'a dyn Fn(Platform, &str, bool, &str) -> Option<std::rc::Rc<[crate::paintruns::Run]>>;

/// the colour a chatter's name is drawn in, one rule for the row's name and every tag of them:
/// the picked heatsync colour (not on twitch), else the line's own, else a steady colour made from
/// the name (core `namecolor`, the site's rule), lifted to read on the zebra stripe unless the
/// `readable` setting is off. the lift comes before any down-mapping to 256 colours.
pub(crate) fn name_color(
    platform: Platform,
    user: &str,
    chat: Option<&str>,
    picked: Option<&UserLook>,
) -> Color {
    let rgb = heatsync_core::namecolor::resolve(
        platform,
        chat,
        picked.and_then(|l| l.color.as_deref()),
        user,
    )
    .unwrap_or(0xff_ff_ff);
    rgb_color(if palette::readable() {
        heatsync_core::namecolor::readable(rgb)
    } else {
        rgb
    })
}

/// the heat badge's slot: its emoji (two cells wide, counted the way the terminal draws it) and a space.
/// the linux console's font has no emoji, so there it is a star a level (`userheat::badge`), bold.
fn badge_slot(b: &mut Rows, emoji: &'static str, console_mark: &'static str, console: bool) {
    if console {
        let w = console_mark.len() as u16;
        b.prefix(
            Span::styled(console_mark, Style::new().add_modifier(Modifier::BOLD)),
            w,
        );
    } else {
        b.prefix(Span::raw(emoji), cols(emoji));
    }
    b.prefix(Span::raw(" "), 1);
}

/// a line of yours still waiting on a feed: its own mark, or any leg of a fan-out, is pending.
fn sending(m: &Message) -> bool {
    m.extra.send == Some(SendMark::Pending)
        || m.extra
            .send_legs
            .iter()
            .any(|l| l.mark == Some(SendMark::Pending))
}

/// one-cell role badge: black glyph on the role's color. same black-on-color
/// scheme as the active tab — square, dense, no brackets.
pub(crate) fn badge_span(b: Badge) -> Span<'static> {
    Span::styled(b.glyph().to_string(), palette::badge(b))
}

/// continuation rows hang under the message body by this many columns.
const WRAP_INDENT: u16 = 2;
/// visual rows one message may occupy — bounds an emote/text wall so a single
/// line can never eat the whole pane. twitch/kick cap text at 500 chars, which
/// wraps well inside this on any sane width.
const MAX_MSG_ROWS: usize = 8;

/// a text's width in columns, held at what a row can count (a pasted wall of text is wider than u16).
fn cols(s: &str) -> u16 {
    u16::try_from(UnicodeWidthStr::width(s)).unwrap_or(u16::MAX)
}

/// one visual row of a laid-out message: its text line, its reserved emote
/// slots, and its height (EMOTE_H, or BIG_H on a big line, when it holds an image; else 1).
pub(crate) struct RowPlan {
    pub(crate) line: Line<'static>,
    pub(crate) places: Vec<Place>,
    pub(crate) h: u16,
}

/// the wrapping layouter: words and emote stacks flow left to right and wrap
/// onto indented continuation rows. shared by chat rows and the composer
/// preview.
pub(crate) struct Rows {
    pub(crate) maxw: u16,
    indent: u16, // hanging indent of continuation rows
    pub(crate) rows: Vec<RowPlan>,
    pub(crate) spans: Vec<Span<'static>>,
    pub(crate) places: Vec<Place>,
    pub(crate) col: u16,
    pub(crate) row_start: u16, // col where content on this row begins (prefix or indent)
    pub(crate) has_stack: bool,
    /// how tall a row holding an image is: EMOTE_H, or BIG_H on a big emote-only line.
    stack_h: u16,
    /// rows the current row's emoji pictures need (the console tier, see emojislot.rs).
    pic_h: u16,
    /// this line draws its emotes big.
    big: bool,
    /// a line's emoji are one row tall, not the emotes' height (`emoji_size=1x`).
    small_emoji: bool,
    /// a big emote found no room even on a row of its own: the line has to be
    /// laid out normal instead.
    big_miss: bool,
    pub(crate) full: bool, // hit MAX_MSG_ROWS — stop consuming
    /// the row wears a fill: names sit on a black cutout.
    pub(crate) cut: bool,
    /// a whisper or dm copy in the chat on screen: cyan words, a link white and underlined (never blue or cyan).
    pub(crate) white_links: bool,
    /// its pictures are the copies flattened onto this.
    pub(crate) under: crate::zebra::Under,
}

impl Rows {
    pub(crate) fn new(maxw: u16) -> Rows {
        Rows {
            maxw: maxw.max(WRAP_INDENT + 1),
            indent: WRAP_INDENT,
            rows: Vec::new(),
            spans: Vec::new(),
            places: Vec::new(),
            col: 0,
            row_start: 0,
            has_stack: false,
            stack_h: EMOTE_H,
            pic_h: 1,
            big: false,
            small_emoji: false,
            big_miss: false,
            full: false,
            cut: false,
            white_links: false,
            under: crate::zebra::Under::Black,
        }
    }

    /// append a prefix span that never wraps (badges, username).
    pub(crate) fn prefix(&mut self, span: Span<'static>, w: u16) {
        self.spans.push(span);
        self.col += w;
        self.row_start = self.col.min(self.maxw);
    }

    /// a cutout never sits in a row's first column (it would touch the terminal's own
    /// black and read as a notch in the bar): one cell of fill goes in first.
    fn fill_gap(&mut self) {
        if self.col == 0 {
            self.prefix(Span::raw(" "), 1);
        }
    }

    fn at_row_start(&self) -> bool {
        self.col == self.row_start
    }

    /// the current row's height: an emote's, or its emoji pictures', else one text row.
    fn row_h(&self) -> u16 {
        let h = if self.has_stack { self.stack_h } else { 1 };
        h.max(self.pic_h)
    }

    /// close the current visual row and open an indented continuation.
    pub(crate) fn newline(&mut self) {
        let h = self.row_h();
        self.rows.push(RowPlan {
            line: Line::from(std::mem::take(&mut self.spans)),
            places: std::mem::take(&mut self.places),
            h,
        });
        self.has_stack = false;
        self.pic_h = 1;
        self.col = self.indent;
        self.row_start = self.indent;
        self.spans.push(Span::raw(" ".repeat(self.indent as usize)));
        if self.rows.len() >= MAX_MSG_ROWS {
            self.full = true;
        }
    }

    /// one word of styled text, wrapping first when it doesn't fit and
    /// hard-splitting anything wider than a whole row (urls).
    pub(crate) fn word(&mut self, w: &str, style: Style) {
        if self.full {
            return;
        }
        let ww = cols(w);
        let lead = u16::from(!self.at_row_start());
        if self.col.saturating_add(lead).saturating_add(ww) > self.maxw && !self.at_row_start() {
            self.newline();
            if self.full {
                return;
            }
        }
        if self.col.saturating_add(ww) <= self.maxw {
            // the gap before an underlined word is not underlined
            let split = !self.at_row_start() && style.add_modifier.contains(Modifier::UNDERLINED);
            let s = if self.at_row_start() || split {
                w.to_string()
            } else {
                format!(" {w}")
            };
            if split {
                self.spans.push(Span::styled(
                    " ",
                    style.remove_modifier(Modifier::UNDERLINED),
                ));
                self.col += 1;
            }
            self.col += UnicodeWidthStr::width(s.as_str()) as u16;
            self.spans.push(Span::styled(s, style));
            return;
        }
        // wider than a full row: hard-split into row-width chunks.
        let mut rest = w;
        while !rest.is_empty() && !self.full {
            let avail = self.maxw - self.col;
            let chunk: String = {
                let mut used = 0u16;
                rest.chars()
                    .take_while(|c| {
                        used += UnicodeWidthChar::width(*c).unwrap_or(0) as u16;
                        used <= avail
                    })
                    .collect()
            };
            if chunk.is_empty() {
                break; // a glyph wider than the remaining row — drop it
            }
            rest = &rest[chunk.len()..];
            self.col += UnicodeWidthStr::width(chunk.as_str()) as u16;
            self.spans.push(Span::styled(chunk, style));
            if !rest.is_empty() {
                self.newline();
            }
        }
    }

    /// one word made of differently styled pieces (a line's tagged name): it wraps and splits
    /// exactly as the same word in one style would, only the pieces keep their own look.
    fn word_parts(&mut self, parts: &[(&str, Style)]) {
        let whole: String = parts.iter().map(|p| p.0).collect();
        if self.full {
            return;
        }
        let ww = cols(&whole);
        let lead = u16::from(!self.at_row_start());
        if self.col.saturating_add(lead).saturating_add(ww) > self.maxw && !self.at_row_start() {
            self.newline();
            if self.full {
                return;
            }
        }
        if self.col.saturating_add(ww) > self.maxw {
            // wider than a row: the plain splitter, in the word's own style
            return self.word(&whole, parts[0].1);
        }
        if self.cut && parts[0].1.bg == Some(Color::Black) {
            self.fill_gap();
        }
        for (i, (t, style)) in parts.iter().enumerate() {
            let s = if i == 0 && !self.at_row_start() {
                format!(" {t}")
            } else {
                t.to_string()
            };
            self.col += UnicodeWidthStr::width(s.as_str()) as u16;
            self.spans.push(Span::styled(s, *style));
        }
    }

    /// a stack with no picture to show, as words: its base and then the overlay words typed after it, so a
    /// line with no pictures reads as it was said.
    fn name_words(&mut self, s: &heatsync_core::emote::Stack) {
        self.word(&s.base, palette::TEXT);
        for w in &s.overlays {
            self.word(w, palette::TEXT);
        }
    }

    /// one emote stack: reserve its cells (image or placeholder), wrapping
    /// when it doesn't fit; one too wide for any row falls back to its name.
    fn stack(&mut self, s: heatsync_core::emote::Stack, mode: EmoteMode) -> bool {
        if self.full {
            return false;
        }
        // a big line draws every emote from its own, larger image
        let key = if self.big { big_key(&s.key()) } else { s.key() };
        let key = crate::zebra::picture_key(key, self.under);
        // a loaded emote knows its width; a loading one is laid out at the
        // provisional square footprint (doubled for w!/ffzW) so nothing
        // reflows when the image lands.
        let (square, cap) = if self.big {
            (mode.big_square_cells(), MAX_W * BIG_SCALE)
        } else {
            (mode.square_cells(), MAX_W)
        };
        let sized = match mode.cells(&key) {
            Some(w) => Some((w, true)),
            None => square.map(|w| (if s.wide() { (w * 2).min(cap) } else { w }, false)),
        };
        let Some((w, ready)) = sized else {
            // text tier — the name is just a word on the line, and the overlay words typed after it.
            self.name_words(&s);
            return false;
        };
        // one space before it, as before a word: an emote never sits against the text it follows
        let lead = u16::from(!self.at_row_start());
        if self.col + lead + w > self.maxw && !self.at_row_start() {
            self.newline();
            if self.full {
                return false;
            }
        }
        let lead = u16::from(!self.at_row_start());
        if self.col + lead + w > self.maxw {
            self.big_miss |= self.big;
            self.name_words(&s);
            return false;
        }
        if lead == 1 {
            self.spans.push(Span::raw(" "));
            self.col += 1;
        }
        self.has_stack = true;
        if ready {
            self.places.push(Place {
                col: self.col,
                w,
                key,
            });
            self.spans.push(Span::raw(" ".repeat(w as usize)));
        } else {
            // loading: hold the exact footprint and show what fits of the
            // name, so the image swaps in place instead of shoving the line.
            self.spans
                .push(Span::styled(fit_exact(&s.base, w), palette::TEXT));
        }
        self.col += w;
        true
    }

    /// close out the layout.
    pub(crate) fn finish(mut self) -> Vec<RowPlan> {
        if self.full {
            // truncated: drop the empty continuation, mark the last real row.
            if let Some(last) = self.rows.last_mut() {
                // a row that is already full gives up its last glyphs: the mark must not land past
                // the edge, where the terminal would clip it away
                while last.line.width() + 1 > usize::from(self.maxw) {
                    let Some(sp) = last.line.spans.last_mut() else {
                        break;
                    };
                    let mut text = std::mem::take(&mut sp.content).into_owned();
                    if text.pop().is_some() {
                        sp.content = text.into();
                    } else {
                        last.line.spans.pop();
                    }
                }
                last.line.spans.push(Span::styled("…", palette::DIM));
            }
        } else if !self.spans.is_empty() || self.rows.is_empty() {
            let h = self.row_h();
            self.rows.push(RowPlan {
                line: Line::from(std::mem::take(&mut self.spans)),
                places: std::mem::take(&mut self.places),
                h,
            });
        }
        self.rows
    }
}

/// flow `text`'s segments (words + emote stacks) into the layouter.
#[cfg(test)]
pub(crate) fn layout_text(
    b: &mut Rows,
    text: &str,
    set: &EmoteSet,
    refs: &EmoteSet,
    mode: EmoteMode,
) {
    // message text is plain white — heat lives in the bar and tab numbers,
    // never in the reading surface.
    layout_text_in(
        b,
        text,
        set,
        refs,
        mode,
        TextLook {
            hue: palette::TEXT,
            big: false,
            tags: None,
            marks: &[],
        },
    );
}

/// how a run of chat text is drawn: its hue, whether a pictures-only line goes big, and (on a
/// plain chat line) the colours of tagged names.
struct TextLook<'a> {
    hue: Style,
    big: bool,
    tags: Option<(Platform, Tagger<'a>, Option<TagPaint<'a>>)>,
    /// a feed post's bold and underlined runs, in bytes of the text (see heatsync_core::markup).
    marks: &'a [Mark],
}

/// how a run of a post's marks draws on a vt320: in bold, or underlined.
fn mark_style(hue: Style, s: MarkStyle) -> Style {
    hue.add_modifier(match s {
        MarkStyle::Bold => Modifier::BOLD,
        MarkStyle::Under => Modifier::UNDERLINED,
    })
}

/// `w`, the bytes `at..` of the text, cut where a mark starts or ends: each piece in `hue` with the marks
/// over it. empty = no mark touches it.
fn marked_parts<'w>(w: &'w str, at: usize, hue: Style, marks: &[Mark]) -> Vec<(&'w str, Style)> {
    let end = at + w.len();
    let over = |m: &&Mark| (m.range.start as usize) < end && (m.range.end as usize) > at;
    if !marks.iter().any(|m| over(&m)) {
        return Vec::new();
    }
    let mut cuts: Vec<usize> = vec![0, w.len()];
    for m in marks.iter().filter(over) {
        for c in [m.range.start as usize, m.range.end as usize] {
            if c > at && c < end && w.is_char_boundary(c - at) {
                cuts.push(c - at);
            }
        }
    }
    cuts.sort_unstable();
    cuts.dedup();
    cuts.windows(2)
        .map(|c| {
            let (a, z) = (at + c[0], at + c[1]);
            let style = marks
                .iter()
                .filter(|m| (m.range.start as usize) <= a && (m.range.end as usize) >= z)
                .fold(hue, |st, m| mark_style(st, m.style));
            (&w[c[0]..c[1]], style)
        })
        .collect()
}

/// `layout_text` in a given style (`/me` and highlighted lines). `big`: this is
/// a plain chat line, so one that is only pictures (see [`only`]) draws its
/// emotes big. the verdict reads the segments this call lays out anyway.
fn layout_text_in(
    b: &mut Rows,
    text: &str,
    set: &EmoteSet,
    refs: &EmoteSet,
    mode: EmoteMode,
    look: TextLook,
) {
    let TextLook {
        hue: text_hue,
        big,
        tags,
        marks,
    } = look;
    // where the next word sits in `text`: the segments keep the text's order, so each word is found from
    // the end of the one before (a post's marks are byte runs of the text)
    let mut at = 0;
    let segs = segments_with(text, set, refs);
    if big && only::verdict_of(&segs).big {
        b.big = true;
        b.stack_h = BIG_H;
    }
    for seg in segs {
        if b.full {
            break;
        }
        match seg {
            Segment::Text(t) => {
                for w in t.split(' ') {
                    if !marks.is_empty() && !w.is_empty() {
                        let here = text[at..].find(w).map_or(at, |i| at + i);
                        at = here + w.len();
                        // a link keeps its own look under a mark
                        let hue = if crate::linkstyle::is_link(w) {
                            crate::linkstyle::style(
                                text_hue,
                                b.cut || b.white_links,
                                crate::zebra::console(mode),
                            )
                        } else {
                            text_hue
                        };
                        let parts = marked_parts(w, here, hue, marks);
                        if !parts.is_empty() {
                            b.word_parts(&parts);
                            continue;
                        }
                    }
                    if crate::linkstyle::is_link(w) {
                        let st = crate::linkstyle::style(
                            text_hue,
                            b.cut || b.white_links,
                            crate::zebra::console(mode),
                        );
                        b.word(w, st);
                        continue;
                    }
                    // the console draws emoji as pictures from the system's emoji font
                    if let EmoteMode::Fb(fb) = mode {
                        if heatsync_core::emoji::any(w) {
                            b.emoji_word(w, text_hue, fb);
                            continue;
                        }
                    }
                    // a terminal that draws pictures draws an emoji as one, as tall as an emote
                    if matches!(mode, EmoteMode::Term(_))
                        && !b.small_emoji
                        && !w.is_ascii()
                        && heatsync_core::emoji::any(w)
                    {
                        b.emoji_word_pic(w, text_hue, mode);
                        continue;
                    }
                    // a #tag is plain magenta, as the site draws it: no underline, no fill, no bold
                    if w.contains('#') {
                        let found = heatsync_core::hashtag::find(w);
                        if !found.is_empty() {
                            tagged_hashtags(b, w, &found, text_hue, tags);
                            continue;
                        }
                    }
                    match tags {
                        Some((p, tag, paint)) => tagged_word(b, w, text_hue, p, tag, paint),
                        None => b.word(w, text_hue),
                    }
                }
            }
            Segment::Stack(s) => {
                if !marks.is_empty() {
                    at = text[at..]
                        .find(&s.base)
                        .map_or(at, |i| at + i + s.base.len());
                }
                // a cheer's amount follows its picture, in its tier's colour
                let amount = s
                    .layers
                    .first()
                    .and_then(|l| heatsync_core::cheer::amount_of(&s.base, &l.url));
                if b.stack(s, mode) {
                    if let Some(n) = amount {
                        b.word(&n.to_string(), palette::cheer_amount(n));
                    }
                }
            }
        }
    }
}

/// a word with `#tags` in it: each tag plain magenta over the line's own look (no underline, no bold, a black
/// cutout only on a filled row), and what lies between the tags drawn as the word would be without them.
fn tagged_hashtags(
    b: &mut Rows,
    w: &str,
    found: &[std::ops::Range<usize>],
    hue: Style,
    names: Option<(Platform, Tagger, Option<TagPaint>)>,
) {
    let cut = b.cut;
    let mut tag_style = Style::new().fg(Color::Magenta);
    // on a filled row the tag sits on the black cutout, as a name does, so magenta reads on the olive
    if cut {
        tag_style = crate::fill::cutout(tag_style);
    }
    let mut parts: Vec<(&str, Style)> = Vec::new();
    let mut at = 0;
    for r in found {
        plain_run(&mut parts, &w[at..r.start], hue, names, cut);
        parts.push((&w[r.clone()], tag_style));
        at = r.end;
    }
    plain_run(&mut parts, &w[at..], hue, names, cut);
    b.word_parts(&parts);
}

/// the stretch of a word between its tags: as the word reads without them (a chatter's name in it still
/// wears their colour).
fn plain_run<'a>(
    parts: &mut Vec<(&'a str, Style)>,
    piece: &'a str,
    hue: Style,
    names: Option<(Platform, Tagger, Option<TagPaint>)>,
    cut: bool,
) {
    if piece.is_empty() {
        return;
    }
    let named = match names {
        Some((p, tag, paint)) => tagged_parts(piece, hue, p, tag, paint, cut),
        None => Vec::new(),
    };
    if named.is_empty() {
        parts.push((piece, hue));
    } else {
        parts.extend(named);
    }
}

/// a word of chat text: a name in it that this tab has heard wears that chatter's colour, the
/// rest of the word and every other word stay as they were.
fn tagged_word(
    b: &mut Rows,
    w: &str,
    hue: Style,
    p: Platform,
    tag: Tagger,
    paint: Option<TagPaint>,
) {
    let parts = tagged_parts(w, hue, p, tag, paint, b.cut);
    if parts.is_empty() {
        return b.word(w, hue);
    }
    let parts: Vec<(&str, Style)> = parts.iter().map(|(t, s)| (*t, *s)).collect();
    b.word_parts(&parts);
}

/// `text` cut into runs: a name this tab can colour wears its colour, the rest keeps `hue`.
/// empty = nothing in it to colour.
fn tagged_parts<'a>(
    text: &'a str,
    hue: Style,
    p: Platform,
    tag: Tagger,
    paint: Option<TagPaint>,
    cut: bool,
) -> Vec<(&'a str, Style)> {
    let mut at = 0;
    let mut parts = Vec::new();
    for f in heatsync_core::namebook::names(text) {
        let Some(c) = tag(p, &text[f.name.clone()], f.at) else {
            continue;
        };
        // bold, as the desktop app draws a name inside the words
        let mut style = hue.fg(c).add_modifier(Modifier::BOLD);
        if cut {
            style = crate::fill::cutout(style);
        }
        if f.full.start > at {
            parts.push((&text[at..f.full.start], hue));
        }
        // a chatter with a paint shown here wears it across the name, as their own row does; the cut is
        // cached per name (`paintruns`), so this is a lookup, not work
        let whole = &text[f.full.clone()];
        let painted = paint
            .filter(|_| paint_drawn())
            .and_then(|pt| pt(p, &text[f.name.clone()], f.at, whole));
        match painted {
            Some(runs) => {
                let mut from = 0;
                for run in runs.iter() {
                    parts.push((&whole[from..run.end], run.dress(style)));
                    from = run.end;
                }
            }
            None => parts.push((whole, style)),
        }
        at = f.full.end;
    }
    if !parts.is_empty() && at < text.len() {
        parts.push((&text[at..], hue));
    }
    parts
}

/// does a paint draw on this screen? a 24-bit terminal takes its exact colours, a 256-colour one its nearest
/// indexes; the 8-colour console has too few for a gradient, so a name there keeps its plain colour.
pub(crate) fn paint_drawn() -> bool {
    !crate::zebra::console_now()
}

/// the bold username as spans (each with its width): a paint colors it per character (the cut is cached
/// per name, see `paintruns`); on the console the plain name color stands. one rule for a chat row's name
/// and the person card's.
pub(crate) fn name_parts(
    user: &str,
    color: Color,
    paint: Option<&Paint>,
    cutout: bool,
) -> Vec<(Span<'static>, u16)> {
    let mut bold = Style::default().add_modifier(Modifier::BOLD);
    if cutout {
        bold = crate::fill::cutout(bold);
    }
    let Some(p) = paint.filter(|_| paint_drawn()) else {
        let uw = UnicodeWidthStr::width(user) as u16;
        return vec![(Span::styled(user.to_string(), bold.fg(color)), uw)];
    };
    let mut from = 0;
    let mut parts = Vec::new();
    for run in crate::paintruns::runs_over(p, user, truecolor(), color).iter() {
        parts.push((
            Span::styled(user[from..run.end].to_string(), run.dress(bold)),
            run.width,
        ));
        from = run.end;
    }
    parts
}

/// the bold username prefix of a row.
fn name(b: &mut Rows, user: &str, color: Color, paint: Option<&Paint>) {
    if b.cut {
        b.fill_gap();
    }
    for (span, w) in name_parts(user, color, paint, b.cut) {
        b.prefix(span, w);
    }
}

/// `text` without a leading `@to` and the one space after it, when it names who the line answers
/// (case-insensitive). a line that is only the name keeps it, and any other `@name` stays.
fn unreply<'a>(text: &'a str, to: &str) -> &'a str {
    let Some(rest) = text.strip_prefix('@') else {
        return text;
    };
    let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
    if end == 0 || !rest[..end].eq_ignore_ascii_case(to) {
        return text;
    }
    let tail = rest[end..].trim_start_matches(' ');
    if tail.is_empty() {
        text
    } else {
        tail
    }
}

/// the chats a row that is one send to two or more is known to be in: its own, the feeds that answered it, the
/// copies folded into it, the legs this app fanned it to and the platforms the server names (`chats`), in the one
/// fixed order [T][K][Y]. a send the server only counts, whose legs were not seen, is known in the one chat the row
/// was seen in: never a guess
fn known_legs(m: &Message) -> Vec<Platform> {
    let mut on = vec![m.platform];
    if let Some(s) = m.extra.sent.as_ref() {
        on.extend(s.legs.iter().copied());
        on.extend(s.copies.iter().map(|(p, _)| *p));
        on.extend(heatsync_core::sendfold::chats_in(s.named));
    }
    on.extend(m.extra.send_legs.iter().map(|l| l.platform));
    [Platform::Twitch, Platform::Kick, Platform::Youtube]
        .into_iter()
        .filter(|p| on.contains(p))
        .collect()
}

/// the platform marks a row wears before its name, each with its leg number (`""` = none): one for the chat it is
/// in (merged tab, numbered when the tab holds two rooms of it), one per chat for a send to several chats the row
/// knows by name (a fan-out of yours, a row folded from its legs: on any tab), one per platform that told a go-live.
/// no `[H]` any more: a send names each chat it is in, a bare count draws the one chat the row was seen in, and a line
/// this app says about itself wears none.
/// signed in or not, and sent through heatsync or not, never changes them.
fn platform_marks(look: &Look, m: &Message) -> Vec<(Platform, String)> {
    if m.extra.local || heatsync_only(m) {
        return Vec::new();
    }
    if heatsync_core::sendfold::multi(m) {
        if !look.marks.platform {
            return Vec::new();
        }
        let on = known_legs(m);
        return on.into_iter().map(|p| (p, String::new())).collect();
    }
    if !m.extra.also.is_empty() {
        return heatsync_core::joinrow::marks(m.platform, &m.extra.also)
            .into_iter()
            .map(|p| (p, String::new()))
            .collect();
    }
    if !wears_mark(look, m) {
        return Vec::new();
    }
    let n = look
        .leg
        .and_then(|f| f(m.platform, &m.extra.channel))
        .map(|n| n.to_string())
        .unwrap_or_default();
    vec![(m.platform, n)]
}

/// the marks as letters, where no picture draws them: `[T][K] `, one blank after the last
fn origin_tag(look: &Look, m: &Message) -> Vec<(String, Style)> {
    let marks = platform_marks(look, m);
    let last = marks.len().saturating_sub(1);
    marks
        .into_iter()
        .enumerate()
        .map(|(i, (p, n))| {
            (
                format!("[{}{n}]{}", p.letter(), if i == last { " " } else { "" }),
                palette::platform(p),
            )
        })
        .collect()
}

/// the badge they picked on heatsync, right after the name (a plus member wears the plus mark before it instead)
fn picked_badge(b: &mut Rows, look: &Look, plus: bool, mode: EmoteMode) {
    if let Some(hb) = look.user.and_then(|l| l.badge).filter(|_| !plus) {
        b.prefix(Span::raw(" "), 1);
        let glyph = Span::styled(hb.glyph.to_string(), palette::hs_badge(hb));
        match mode {
            // the console's picture tier draws it (the font has no such shapes), two cells wide
            EmoteMode::Fb(fb) => b.mark_slot(&crate::emote::emojikey::mark(hb.id), glyph, fb),
            _ => b.prefix(glyph, 1),
        }
    }
}

/// whether this row wears the `[T]`/`[K]`/`[Y]` mark of the platform it happened on: only in a
/// merged tab, and never for a line this app says about itself (a confirmation, a refusal) —
/// that did not happen on a platform. the one place that decides.
fn wears_mark(look: &Look, m: &Message) -> bool {
    look.tag_platform && look.marks.platform && !m.extra.local && !heatsync_only(m)
}

/// a dm or a group dm line lives on heatsync alone: no platform said it, so it wears no platform mark in any list
/// (a copy of one told in a merged chat tab, the dm view). a twitch whisper did happen on twitch and keeps its mark.
fn heatsync_only(m: &Message) -> bool {
    m.tags
        .iter()
        .any(|t| matches!(t.kind, TagKind::Dm | TagKind::Group))
}

/// a whisper or dm line, in the whispers tab or copied into a chat
fn is_whisper(m: &Message) -> bool {
    m.tags
        .iter()
        .any(|t| matches!(t.kind, TagKind::Whisper | TagKind::Dm | TagKind::Group))
}

/// which way a whisper or dm row went.
enum Way<'a> {
    /// came to you
    In,
    /// you sent it, to this name
    Out(&'a str),
}

/// the way a whisper or dm row went, None for any other row (a group's line keeps its group tag, which
/// names the group). a copy told in a chat (inline.rs) carries no tag text: it says it with the arrow alone.
/// in the whispers tab a line you sent already reads `[whisper ► bob]`, so only one that came to you needs it.
fn whisper_way(m: &Message) -> Option<Way<'_>> {
    let tag = m
        .tags
        .iter()
        .find(|t| matches!(t.kind, TagKind::Whisper | TagKind::Dm))?;
    if !m.extra.whisper_to.is_empty() {
        return Some(Way::Out(&m.extra.whisper_to));
    }
    (m.extra.local || !tag.text.contains('\u{25BA}')).then_some(Way::In)
}

/// a line's leading label → its text and look. the ladder / hues are the
/// ANSI-0-7 palette: heat numbers wear their tier, `[OP]` of a thread is
/// magenta, whispers and DMs cyan, mention origins dim.
fn tag_look(t: &Tag, m: &Message) -> (String, Style) {
    match t.kind {
        // an event row (followed-channel go-live) wears its channel's colour.
        TagKind::Origin => match (&m.note, m.color.as_deref().and_then(parse_hex)) {
            (Some(_), Some(c)) => (t.text.clone(), Style::default().fg(c)),
            _ => (t.text.clone(), palette::DIM),
        },
        TagKind::Platform => (
            format!("[{}]", m.platform.letter()),
            palette::platform(m.platform),
        ),
        // the feed's three tags in the site's colours (messages.css post-type-*): a post red, a reply
        // cyan, the thread's starter magenta
        TagKind::Op => (t.text.clone(), Style::default().fg(Color::Red)),
        TagKind::ThreadOp => (t.text.clone(), Style::default().fg(Color::Magenta)),
        TagKind::Reply => (t.text.clone(), Style::default().fg(Color::Cyan)),
        TagKind::Heat => (
            format!("{:.0}", m.heat),
            palette::heat(heatsync_core::heat::Tier::of(m.heat)),
        ),
        TagKind::Edited => (t.text.clone(), palette::TEXT),
        // bold: its arrow (`[whisper ► bob]`) is the big solid pointer
        TagKind::Whisper | TagKind::Dm | TagKind::Group => (
            t.text.clone(),
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
    }
}

/// lay a message out as wrapped visual rows: badges + user prefix on the
/// first, indented continuations after, emote cells reserved wherever their
/// stack lands.
pub(crate) fn layout_message(
    m: &Message,
    set: &EmoteSet,
    mode: EmoteMode,
    maxw: u16,
    look: &Look,
) -> Vec<RowPlan> {
    let pinged = pings_me(m, look.me);
    let fill = crate::fill::of(m, pinged, look.marks.first);
    let under = crate::zebra::under_with(m, fill, look.zebra);
    let striped = under == crate::zebra::Under::Stripe;
    let look = &Look { under, ..*look };
    let (mut rows, retry) = layout_rows(m, set, mode, maxw, look, fill.is_some());
    if retry {
        let normal = Look {
            big_rows: 0,
            ..*look
        };
        rows = layout_rows(m, set, mode, maxw, &normal, fill.is_some()).0;
    }
    if let Some(f) = fill {
        // the reply's context row wears the fill too, its text white, as on the extension and the desktop app;
        // its `↪ @name: ` lead is what sets it apart from the line itself
        crate::fill::paint(&mut rows, f, crate::zebra::console(mode));
    } else if striped {
        crate::zebra::apply(&mut rows, crate::zebra::style(mode), m.reply_to.is_some());
    }
    rows
}

/// the rows of one message, and whether they must be laid out again at the
/// normal size: a big line whose emotes found no room, or that is taller than
/// the pane.
fn layout_rows(
    m: &Message,
    set: &EmoteSet,
    mode: EmoteMode,
    maxw: u16,
    look: &Look,
    cut: bool,
) -> (Vec<RowPlan>, bool) {
    // the chat color wins; a heatsync-picked one fills in for a user with none.
    // a stream row's name wears what its chain found (the frame's, the follow map's, twitch's own as looked up, chat's):
    // `look.user.color` holds it, resolved at draw time, so a source that lands later restyles the row
    let native = m.color.as_deref().or_else(|| {
        crate::streamrow::is_row(m)
            .then(|| look.user.and_then(|l| l.color.as_deref()))
            .flatten()
    });
    let user_color = name_color(m.platform, &m.user, native, look.user);
    let paint = look.user.and_then(|l| l.paint.as_ref());
    let mut b = Rows::new(maxw);
    b.cut = cut;
    b.white_links = is_whisper(m);
    b.small_emoji = look.emoji_small;
    b.under = if mode.needs_bg() {
        look.under
    } else {
        Default::default()
    };
    for t in &m.tags {
        let (text, style) = tag_look(t, m);
        // a whisper or dm copy in a chat says it with an arrow after the name, not a tag before it
        if text.is_empty() {
            continue;
        }
        let w = UnicodeWidthStr::width(text.as_str()) as u16;
        b.prefix(Span::styled(text, style), w);
        b.prefix(Span::raw(" "), 1);
    }
    // dim `HH:MM` (or `2:05pm`) first when timestamps are on.
    let mut hang = 0;
    if look.stamps && m.extra.ts > 0 {
        let (h, mi) = crate::clock::hhmm(m.extra.ts);
        let text = if look.seconds {
            let s = crate::clock::sec_of(m.extra.ts);
            format!("{} ", crate::clock::label_s(h, mi, s, look.twelve))
        } else {
            format!("{} ", crate::clock::label(h, mi, look.twelve))
        };
        hang = text.len() as u16;
        b.prefix(Span::styled(text, palette::STAMP), hang);
    }
    // the mark before the name (`origin_tag`): wrapped rows hang under the text after it.
    let marks = platform_marks(look, m);
    let link = crate::emote::logo::link_of(m, look.yt_tab);
    // inside tmux's own sixel the logo and the line's badges are one picture: the cells wait, `badgepics::lay` fills them
    let fold = marklogo::folds(look, &mode, m, &marks, link.as_deref());
    if let Some(p) = fold {
        hang += marklogo::width(&mode, p);
    } else if marklogo::wanted(look, &mode, &marks, link.as_deref()) {
        hang += marklogo::lay(&mut b, &mode, &marks, link.as_deref());
    } else {
        for (tag, style) in origin_tag(look, m) {
            let w = tag.len() as u16;
            b.prefix(Span::styled(tag, style), w);
            hang += w;
        }
    }
    // a copy from the other channel of a shared chat says where it is from (first row only).
    if !m.extra.shared.is_empty() {
        let text = format!("{} ", heatsync_core::sharedroom::label(&m.extra.shared));
        let w = UnicodeWidthStr::width(text.as_str()) as u16;
        b.prefix(Span::styled(text, palette::TEXT), w);
    }
    if hang > 0 {
        b.indent = hang.min(b.maxw - 1);
    }
    // went live / switched / went offline: `name ● went live — game · title` — the name like chat's (bold,
    // colour, paint), the words in the event's hue (green go-live, cyan switch, white offline), the dim `·`
    // and the stream's title after a go-live as plain text
    if let Some(n) = m.note.as_ref().filter(|_| crate::streamrow::is_row(m)) {
        let (words, hue) = crate::streamrow::parts(n);
        // the streamer's badges before the name and the badge they picked after it, as a chat line wears them
        let extra = crate::badgepics::lay(&mut b, m, look, mode, None);
        let plus = look.user.and_then(|l| l.plus_months());
        if let Some(months) = plus {
            crate::plusmark::lay(&mut b, months, look, mode);
        }
        if extra || plus.is_some() {
            b.prefix(Span::raw(" "), 1);
        }
        name(&mut b, &m.user, user_color, paint);
        picked_badge(&mut b, look, plus.is_some(), mode);
        b.prefix(Span::raw(" "), 1);
        for w in words.split(' ').filter(|w| !w.is_empty()) {
            b.word(w, hue);
        }
        // only a go-live carries the stream's title: a switch is the streamer and the game
        if n.kind == heatsync_core::NoteKind::Live && !m.text.is_empty() {
            b.word("·", palette::DIM);
            layout_text_in(
                &mut b,
                &m.text,
                set,
                m.refs(),
                mode,
                TextLook {
                    hue: palette::TEXT,
                    big: false,
                    tags: look.tagged.map(|t| (m.platform, t, look.tag_paint)),
                    marks: &[],
                },
            );
        }
        return (b.finish(), false);
    }
    // an event line: glyph + actor + headline in the event's hue, then any
    // attached chat text (resub message, kicks message) laid out like chat.
    if let Some(run) = m.extra.run.as_deref().filter(|r| r.many()) {
        crate::runrow::lay(&mut b, run);
        return (b.finish(), false);
    }
    if let Some(n) = &m.note {
        let (glyph, hue) = palette::note(n.kind);
        // an empty glyph = no mark: the olive fill already says what the row is
        if n.kind == heatsync_core::NoteKind::Spike {
            // a volcano like the other apps, drawn as any emoji is; the console without a picture tier keeps its plain mark
            match mode {
                EmoteMode::Fb(fb) => b.emoji_word("🌋", hue, fb),
                _ if crate::zebra::console_now() => {
                    b.prefix(Span::styled(glyph, hue), 1);
                    b.prefix(Span::raw(" "), 1);
                }
                _ => {
                    b.prefix(Span::styled("🌋", hue), 2);
                    b.prefix(Span::raw(" "), 1);
                }
            }
        } else if !glyph.is_empty() {
            b.prefix(Span::styled(glyph, hue), 1);
            b.prefix(Span::raw(" "), 1);
        }
        if !m.user.is_empty() {
            name(&mut b, &m.user, user_color, paint);
            b.prefix(Span::raw(" "), 1);
        }
        for w in n.what.split(' ') {
            b.word(w, hue);
        }
        if !m.text.is_empty() {
            b.word("·", palette::DIM);
            layout_text_in(
                &mut b,
                &m.text,
                set,
                m.refs(),
                mode,
                TextLook {
                    hue: palette::TEXT,
                    big: false,
                    tags: look.tagged.map(|t| (m.platform, t, look.tag_paint)),
                    marks: &[],
                },
            );
        }
        return (b.finish(), false);
    }
    // role badges, capped — a badge wall must not eat the line.
    let extra = crate::badgepics::lay(&mut b, m, look, mode, fold);
    // the heatsync plus mark of an active member sits among the badges before the name, after the role
    // badges (the desktop app's order), one heatsync mark per name: a member's replaces any badge they picked
    let plus = look.user.and_then(|l| l.plus_months());
    let lead = !m.badges.is_empty() || extra;
    if let Some(months) = plus {
        crate::plusmark::lay(&mut b, months, look, mode);
    }
    // the heat badge of someone hot, right against the badges, one run with them: the one gap is
    // before the name
    let heat = look
        .marks
        .badge
        .then(|| crate::userheat::badge(look.heat))
        .flatten();
    if let Some((emoji, console_mark)) = heat {
        badge_slot(&mut b, emoji, console_mark, crate::zebra::console(mode));
    } else if lead || plus.is_some() {
        b.prefix(Span::raw(" "), 1);
    }
    name(&mut b, &m.user, user_color, paint);
    picked_badge(&mut b, look, plus.is_some(), mode);
    // a whisper or dm says which way it went with an arrow after the name, in a chat and in the whispers tab
    // alike: `name ► you:` came to you, `you ► name:` you sent it (U+25BA, one solid cell in every monospace
    // font; the thin → is too small to read at a glance)
    let bold = |c| Style::default().fg(c).add_modifier(Modifier::BOLD);
    match whisper_way(m) {
        Some(Way::In) => {
            let text = format!(" ► {}", heatsync_core::i18n::tr("social.you"));
            let w = UnicodeWidthStr::width(text.as_str()) as u16;
            b.prefix(Span::styled(text, bold(Color::Cyan)), w);
        }
        // the arrow white, the way the site draws one you sent; the name it went to stays cyan
        Some(Way::Out(to)) => {
            b.prefix(Span::styled(" ► ", bold(Color::White)), 3);
            let w = UnicodeWidthStr::width(to) as u16;
            b.prefix(Span::styled(to.to_string(), bold(Color::Cyan)), w);
        }
        None => {}
    }
    // a line that pings you keeps a plain white ": " like the desktop app: its red fill says it is for you
    // (a blue `▌` there read as a purple rectangle where the colon goes).
    // a /me line has no colon: `name words` reads as one sentence ("mellen goes to the store")
    if m.extra.action {
        b.prefix(Span::styled(" ", palette::TEXT), 1);
    } else {
        b.prefix(Span::styled(": ", palette::TEXT), 2);
    }
    // /me: the user's color, italic. a highlighted line is marked by its teal fill alone (fill.rs):
    // reversed on top of the fill it read teal on a white band, not white on teal like every other fill.
    let mut hue = palette::TEXT;
    // a whisper or dm's words are cyan wherever it shows: the whispers tab, or copied into a chat (inline.rs)
    if is_whisper(m) {
        hue = Style::default().fg(Color::Cyan);
    }
    if m.extra.action {
        hue = Style::default()
            .fg(user_color)
            .add_modifier(Modifier::ITALIC);
    }
    // a line you just sent reads dim until every feed it went to has answered (the site's rule);
    // a held, refused or unconfirmed leg has answered, in its own words after the line
    if sending(m) {
        hue = hue.patch(palette::DIM_TAG);
    }
    // a plain chat line only: not an event or notice, nothing the row wears a
    // fill for, not a removed line; and only where there is a picture to enlarge
    let big = look.big_rows > 0 && !cut && m.gone.is_none() && mode.big_square_cells().is_some();
    // a feed post draws its **bold** and *underlined* words with the marks gone (the site's and the
    // desktop's rule); a chat line's words are drawn as typed
    let post = m
        .tags
        .iter()
        .any(|t| matches!(t.kind, TagKind::Op | TagKind::ThreadOp | TagKind::Reply));
    let marked = post
        .then(|| heatsync_core::markup::parse(&m.text))
        .flatten();
    let (text, marks) = match &marked {
        Some((t, k)) => (t.as_str(), k.as_slice()),
        None => (m.text.as_str(), &[][..]),
    };
    // a reply's dim row above already names who it answers, so the `@name` the platform put in front of
    // the words is left off the screen (the extension's rule); copy, search and sending read the full text
    let text = match (&m.reply_to, marks.is_empty()) {
        (Some(to), true) => unreply(text, to),
        _ => text,
    };
    // the stand-in for a line you just sent as `/me words` still holds what you typed (a refusal puts it back in
    // the box); it reads as its words alone, the way its echo will
    let text = match (
        m.extra.action && m.extra.send.is_some(),
        heatsync_core::slash::me_body(text),
    ) {
        (true, Some(words)) => words,
        _ => text,
    };
    layout_text_in(
        &mut b,
        text,
        set,
        m.refs(),
        mode,
        TextLook {
            hue,
            big,
            tags: look.tagged.map(|t| (m.platform, t, look.tag_paint)),
            marks,
        },
    );
    match &m.extra.send {
        Some(mark @ (SendMark::Pending | SendMark::Unconfirmed)) => {
            let (glyph, hue) = if *mark == SendMark::Pending {
                ("…", palette::DIM_TAG)
            } else {
                ("?", palette::WARN)
            };
            b.word(glyph, hue);
            for w in m.extra.send_note.split(' ').filter(|w| !w.is_empty()) {
                b.word(w, hue);
            }
        }
        Some(SendMark::Held) => {
            b.word("…", palette::WARN);
            let said = if m.extra.send_note.is_empty() {
                tr("input.notice_msg_rejected")
            } else {
                m.extra.send_note.as_str()
            };
            for w in said.split(' ').filter(|w| !w.is_empty()) {
                b.word(w, palette::WARN);
            }
        }
        Some(SendMark::Refused(why)) => {
            for (i, w) in why.split(' ').filter(|w| !w.is_empty()).enumerate() {
                b.word(if i == 0 { "✗" } else { w }, palette::SEND_REFUSED);
                if i == 0 {
                    b.word(w, palette::SEND_REFUSED);
                }
            }
        }
        None => {}
    }
    let (was_big, missed) = (b.big, b.big_miss);
    // a video's still sits under the line's text, as far in as its continuation rows
    let (still_at, still_w) = (b.indent.min(b.maxw), b.maxw);
    let mut rows = match &m.gone {
        Some(g) => {
            b.word(&format!("[{g}]"), palette::GONE_TAG);
            let mut rows = b.finish();
            strike(&mut rows, !look.marks.dim);
            rows
        }
        None => b.finish(),
    };
    // a first message says so on a label line of its own above the words, bold white on its purple fill, as the
    // extension and the desktop app draw it (the reply's context row, when there is one, sits above this)
    if m.extra.first && look.marks.first && m.gone.is_none() {
        let label = fit(format!(" ◇ {}", tr("layout.first_message")), maxw);
        let style = Style::default()
            .fg(Color::White)
            .add_modifier(Modifier::BOLD);
        rows.insert(
            0,
            RowPlan {
                line: Line::from(Span::styled(label, style)),
                places: Vec::new(),
                h: 1,
            },
        );
    }
    // a reply shows what it answers on a dim row above, cut to the pane.
    if let Some(r) = &m.reply_to {
        // the arrow stands in a cell of its own: a terminal font that draws `↪` wider than its cell drew it over the `@`
        let head = format!("↪ @{r}");
        let tail = if m.extra.reply_text.is_empty() {
            String::new()
        } else {
            format!(": {}", m.extra.reply_text)
        };
        // a plus member's `H` stands after the name (a pane too narrow to hold it draws the row without)
        let with_h = look
            .reply_plus
            .map(|months| (months, format!("{head} H")))
            .and_then(|(months, lead)| {
                fit(format!("{lead}{tail}"), maxw)
                    .strip_prefix(&lead)
                    .map(|rest| (months, rest.to_string()))
            });
        // on a fill the words are white, and the name keeps its colour and paint on a black cutout (the red for-you
        // row and an event), as the other apps draw it
        let spans = match with_h {
            Some((months, rest)) => {
                let mut v = reply_spans(head, m.platform, look, cut);
                v.push(Span::styled(" ", palette::DIM_TAG));
                v.push(crate::plusmark::text(months));
                v.extend(reply_spans(rest, m.platform, look, cut));
                v
            }
            None => reply_spans(fit(format!("{head}{tail}"), maxw), m.platform, look, cut),
        };
        // the console draws an emoji of it as a picture, as the line's own body does
        let plan = match mode {
            EmoteMode::Fb(fb) if spans.iter().any(|s| heatsync_core::emoji::any(&s.content)) => {
                Rows::reply_row(
                    spans,
                    maxw,
                    fb,
                    if cut { look.under } else { Default::default() },
                )
            }
            _ => RowPlan {
                line: Line::from(spans),
                places: Vec::new(),
                h: 1,
            },
        };
        rows.insert(0, plan);
    }
    // a feed post's quoted post: who wrote it and its first line, on a dim row under the post (a deleted
    // post shows none; a quote the server left off, being gone or hidden, was never here)
    if let (Some((who, text)), None) = (&m.extra.quote, &m.gone) {
        let name = if who.is_empty() {
            String::new()
        } else {
            format!("@{who}")
        };
        let ctx = match (name.is_empty(), text.is_empty()) {
            (_, true) => format!("│ {name}"),
            (true, false) => format!("│ {text}"),
            (false, false) => format!("│ {name}: {text}"),
        };
        rows.push(RowPlan {
            line: Line::from(Span::styled(fit(ctx, maxw), palette::DIM_TAG)),
            places: Vec::new(),
            h: 1,
        });
    }
    // the title of the line's first link, on a dim row under it (a deleted line shows none)
    if let (Some(text), None) = (look.preview, &m.gone) {
        rows.push(RowPlan {
            line: Line::from(Span::styled(
                fit(format!(" {text}"), maxw),
                palette::DIM_TAG,
            )),
            places: Vec::new(),
            h: 1,
        });
    }
    // the still of the video the line links, last of all: rows only when it can be drawn (see still.rs)
    if let (true, None) = (look.still, &m.gone) {
        let by = look.still_mode.unwrap_or(mode);
        rows.extend(crate::still::row(&m.text, by, still_w, still_at));
    }
    // a big line the pane cannot hold (too narrow for an emote, too short for
    // the rows) draws at the normal size instead
    let tall: usize = rows.iter().map(|r| r.h as usize).sum();
    let retry = was_big && (missed || tall > look.big_rows as usize);
    (rows, retry)
}

/// the dim reply line; a name in it wears its colour and paint like any other tag (on a cutout when the row has a fill).
fn reply_spans(ctx: String, p: Platform, look: &Look, cut: bool) -> Vec<Span<'static>> {
    let parts = look
        .tagged
        .map(|t| tagged_parts(&ctx, palette::DIM_TAG, p, t, look.tag_paint, cut))
        .unwrap_or_default();
    if parts.is_empty() {
        return vec![Span::styled(ctx, palette::DIM_TAG)];
    }
    parts
        .into_iter()
        .map(|(t, s)| Span::styled(t.to_string(), s))
        .collect()
}

/// a removed line: grey, so a mod can still read what was said (the site's look); `cross` = crossed out
/// too, everything but its own `[tag]`.
fn strike(rows: &mut [RowPlan], cross: bool) {
    let look = if cross {
        palette::GONE
    } else {
        palette::GONE_TAG
    };
    for r in rows {
        for sp in &mut r.line.spans {
            if sp.style != palette::GONE_TAG {
                sp.style = look;
            }
        }
    }
}

/// does this terminal take 24-bit color? `COLORTERM` says, else what the terminal is called, else what tmux
/// found out about the terminal it is attached to (see [`rgb_known`]). never on the linux console: it has 8
/// colours whatever the variable says (tmux sets `COLORTERM=truecolor` in every pane, even one attached from
/// a console), and its colours are settled by `conpaint` instead. whether the screen is the console is the
/// terminal attached now, so this follows a session moved from one to the other.
pub(crate) fn truecolor() -> bool {
    colorterm_rgb() && !crate::zebra::console_now()
}

/// the terminal's own answer, kept until the tmux client moves (another terminal attaches): a draw asks this
/// for every painted name, so it is two atomic reads, never a fork.
#[cfg(not(test))]
fn colorterm_rgb() -> bool {
    use std::sync::atomic::{AtomicU64, Ordering};
    // (client epoch + 1) << 1 | answer; 0 = not asked yet
    static KEPT: AtomicU64 = AtomicU64::new(0);
    let epoch = u64::from(crate::tmuxenv::epoch()) + 1;
    let kept = KEPT.load(Ordering::Relaxed);
    if kept != 0 && kept >> 1 == epoch {
        return kept & 1 == 1;
    }
    let features = crate::tmuxenv::live().map(|f| f.features);
    let on = rgb_wanted(std::env::var("COLORTERM").ok().as_deref(), false)
        || rgb_known(std::env::var("TERM").ok().as_deref(), features.as_deref());
    KEPT.store(epoch << 1 | u64::from(on), Ordering::Relaxed);
    on
}

// a test's `COLORTERM`: unset (what CI has) unless the test says otherwise, on its own thread.
#[cfg(test)]
thread_local! {
    static COLORTERM: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
fn colorterm_rgb() -> bool {
    COLORTERM.with(|c| c.get())
}

#[cfg(test)]
pub(crate) fn pretend_colorterm(on: bool) {
    COLORTERM.with(|c| c.set(on));
}

/// a terminal that takes 24-bit colour without saying so in `COLORTERM`, which ssh and a tmux server started
/// elsewhere both lose. tmux lists `RGB` among a client's features when the terminal it is attached to takes
/// it (from `COLORTERM`, a `Tc` override, or `terminal-features`), so that answer is trusted; outside tmux a
/// `TERM` that only 24-bit terminals use, or that says so, is.
fn rgb_known(term: Option<&str>, tmux_features: Option<&str>) -> bool {
    if tmux_features.is_some_and(|f| f.split(',').any(|x| x.trim().eq_ignore_ascii_case("rgb"))) {
        return true;
    }
    term.is_some_and(|t| {
        let t = t.to_ascii_lowercase();
        t.contains("direct")
            || t.contains("truecolor")
            || t.contains("24bit")
            || [
                "foot",
                "xterm-kitty",
                "xterm-ghostty",
                "alacritty",
                "wezterm",
            ]
            .iter()
            .any(|n| t.starts_with(n))
    })
}

/// 24-bit colour is sent when `COLORTERM` says the terminal takes it and the screen is not the console.
fn rgb_wanted(colorterm: Option<&str>, console: bool) -> bool {
    !console && colorterm.is_some_and(|v| v.contains("truecolor") || v.contains("24bit"))
}

/// a 24-bit colour as this terminal takes it: exact on truecolor, else the nearest of 256.
pub(crate) fn rgb_color(rgb: u32) -> Color {
    let (r, g, b) = ((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8);
    if truecolor() {
        Color::Rgb(r, g, b)
    } else {
        Color::Indexed(nearest_256(r, g, b))
    }
}

/// `#rrggbb` → terminal color. truecolor terminals get the exact rgb; anything
/// else (linux vt, old xterms, DEC hardware) gets the nearest xterm-256 index —
/// emitting 24-bit escapes at a terminal that can't parse them turns user
/// colors into garbage instead of an approximation.
fn parse_hex(hex: &str) -> Option<Color> {
    let h = hex.strip_prefix('#')?;
    if h.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&h[0..2], 16).ok()?;
    let g = u8::from_str_radix(&h[2..4], 16).ok()?;
    let b = u8::from_str_radix(&h[4..6], 16).ok()?;
    Some(if truecolor() {
        Color::Rgb(r, g, b)
    } else {
        Color::Indexed(nearest_256(r, g, b))
    })
}

/// nearest xterm-256 index for an rgb triple: best of the 6×6×6 color cube
/// (16–231) and the gray ramp (232–255).
pub(crate) fn nearest_256(r: u8, g: u8, b: u8) -> u8 {
    // cube levels are 0,95,135,175,215,255
    let q = |v: u8| -> u8 {
        if v < 48 {
            0
        } else if v < 115 {
            1
        } else {
            ((v as u16 - 35) / 40) as u8
        }
    };
    let lv = |i: u8| -> u8 {
        if i == 0 {
            0
        } else {
            55 + 40 * i
        }
    };
    let (qr, qg, qb) = (q(r), q(g), q(b));
    let cube = (16 + 36 * qr as u16 + 6 * qg as u16 + qb as u16) as u8;
    let (cr, cg, cb) = (lv(qr), lv(qg), lv(qb));
    // gray ramp levels are 8,18,…,238
    let avg = ((r as u16 + g as u16 + b as u16) / 3) as i16;
    let gi = (((avg - 3) / 10).clamp(0, 23)) as u8;
    let gv = 8 + 10 * gi;
    let d2 = |x: (u8, u8, u8), y: (u8, u8, u8)| -> i32 {
        let d = |a: u8, b: u8| (a as i32 - b as i32).pow(2);
        d(x.0, y.0) + d(x.1, y.1) + d(x.2, y.2)
    };
    if d2((r, g, b), (gv, gv, gv)) < d2((r, g, b), (cr, cg, cb)) {
        232 + gi
    } else {
        cube
    }
}

#[cfg(test)]
mod placeholder_tests {
    use super::fit_exact;
    use unicode_width::UnicodeWidthStr;

    /// the loading placeholder MUST occupy exactly the cells the image will, or
    /// the line shifts under the reader the moment the emote arrives.
    #[test]
    fn placeholder_matches_the_reserved_footprint_exactly() {
        for (name, w) in [("pokiDance", 4u16), ("Cat", 4), ("x", 2), ("", 3)] {
            let out = fit_exact(name, w);
            assert_eq!(
                UnicodeWidthStr::width(out.as_str()),
                w as usize,
                "{name:?} at width {w} → {out:?}"
            );
        }
    }

    #[test]
    fn placeholder_never_splits_a_wide_glyph() {
        // a 2-column glyph must not be half-emitted into a 1-column slot.
        let out = fit_exact("\u{1f525}ok", 1);
        assert_eq!(UnicodeWidthStr::width(out.as_str()), 1);
        assert_eq!(out, " "); // dropped the wide char, padded instead
    }

    #[test]
    fn placeholder_keeps_what_fits() {
        assert_eq!(fit_exact("pokiDance", 4), "poki");
        assert_eq!(fit_exact("Cat", 5), "Cat  ");
    }
}

#[cfg(test)]
mod wrap_tests {
    use super::*;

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

    #[test]
    fn an_offline_row_draws_no_mark_and_its_words_start_the_row() {
        use heatsync_core::{Note, NoteKind};
        let set = EmoteSet::new();
        let mut m = msg("");
        m.user.clear();
        m.platform = heatsync_core::Platform::Youtube;
        m.note = Some(Note {
            kind: NoteKind::Offline,
            what: "youtube: not live right now".into(),
        });
        let rows = layout_message(&m, &set, EmoteMode::Text, 40, &Look::default());
        assert_eq!(flat(&rows), vec!["youtube: not live right now".to_string()]);
        assert!(
            !rows[0]
                .line
                .spans
                .iter()
                .any(|s| s.content.contains(['○', 'o']) && s.content.trim().chars().count() == 1),
            "{:?}",
            rows[0].line.spans
        );
        // the console swaps glyphs on the finished frame: the row still starts with its words
        let mut buf = ratatui::buffer::Buffer::empty(ratatui::layout::Rect::new(0, 0, 40, 1));
        buf.set_line(0, 0, &rows[0].line, 40);
        crate::conglyph::settle(&mut buf);
        let drawn: String = buf.content.iter().map(|c| c.symbol()).collect();
        assert!(drawn.starts_with("youtube:"), "{drawn:?}");
        // the other notes keep theirs
        m.note = Some(Note {
            kind: NoteKind::Live,
            what: "live".into(),
        });
        assert!(flat(&layout_message(
            &m,
            &set,
            EmoteMode::Text,
            40,
            &Look::default()
        ))[0]
            .starts_with("● "));
    }

    #[test]
    fn a_cutout_never_sits_in_the_first_column() {
        use heatsync_core::{Note, NoteKind};
        let set = EmoteSet::new();
        let mut m = msg("went offline");
        m.user = "bob".into();
        m.note = Some(Note {
            kind: NoteKind::Offline,
            what: "x".into(),
        });
        let rows = layout_message(&m, &set, EmoteMode::Text, 40, &Look::default());
        let first = &rows[0].line.spans[0];
        assert_ne!(first.style.bg, Some(Color::Black));
        assert!(first.content.starts_with(' '));
        let name = rows[0]
            .line
            .spans
            .iter()
            .find(|s| s.content == "bob")
            .unwrap();
        assert_eq!(name.style.bg, Some(Color::Black));
        // a badge in front: nothing moves
        m.note = None;
        m.extra.first = true;
        m.badges = vec![heatsync_core::Badge {
            kind: heatsync_core::BadgeKind::Moderator,
            ver: 0,
            set: "",
            wire_ver: "",
            count: 0,
        }];
        let rows = layout_message(&m, &set, EmoteMode::Text, 40, &Look::default());
        // (a first message's label line is the row above the line itself)
        assert!(
            !flat(&rows).last().unwrap().starts_with(' '),
            "{:?}",
            flat(&rows)
        );
    }

    /// the blank cells between a row's platform mark and its first badge are one thing on every row: a went-live
    /// or switched-to notice (olive fill, the name on a black cutout) leaves the same cells there as a plain chat
    /// line and a filled one, whether the mark is the letters `[T]` or the logo picture
    #[test]
    fn a_notice_row_leaves_the_chat_row_gap_between_its_mark_and_its_first_badge() {
        use crate::emote::{logo, render::mark_key};
        use heatsync_core::{Badge, BadgeKind, Note, NoteKind};
        let set = EmoteSet::new();
        let pics = crate::badgepics::BadgePics::new(true);
        let ch = heatsync_core::Channel::new("x_7", Platform::Twitch, 10);
        let look = Look {
            tag_platform: true,
            badges: Some(crate::badgepics::BadgeView {
                pics: &pics,
                ch: &ch,
                held: false,
            }),
            ..Look::default()
        };
        let mut store = crate::emote::render::EmoteStore::test_store(8, 16);
        store.test_ready(
            &mark_key(logo::url(Platform::Twitch)),
            logo::cells(Platform::Twitch, 8, 16),
            &[100],
        );
        let badge = || Badge {
            kind: BadgeKind::Moderator,
            ver: 0,
            set: "",
            wire_ver: "",
            count: 0,
        };
        // the cells before the first badge, after the mark: what is blank between them
        let blank = |m: &Message, mode: EmoteMode| {
            let rows = layout_message(m, &set, mode, 60, &look);
            // the row with the name (a first message's label is the row above it)
            let named = rows
                .iter()
                .position(|r| r.line.spans.iter().any(|s| s.content == "bob"))
                .expect("the name is drawn");
            let text: String = rows[named]
                .line
                .spans
                .iter()
                .map(|s| s.content.as_ref())
                .collect();
            let (at, mark_w) = match &mode {
                EmoteMode::Term(_) => (0, rows[named].places[0].w as usize),
                _ => (text.find(']').expect("the platform mark is drawn") + 1, 0),
            };
            let rest = &text[at + mark_w..];
            let gap = rest.len() - rest.trim_start_matches(' ').len();
            assert!(
                !rest.trim_start().starts_with("bob"),
                "a badge sits between the mark and the name: {text:?}"
            );
            gap
        };
        let mut plain = msg("hi");
        plain.user = "bob".into();
        plain.badges = vec![badge()];
        let mut filled = plain.clone();
        filled.extra.first = true;
        let mut live = plain.clone();
        live.text = "rated blitz".into();
        live.note = Some(Note {
            kind: NoteKind::Live,
            what: "went live — Chess".into(),
        });
        let mut switched = plain.clone();
        switched.note = Some(Note {
            kind: NoteKind::Category,
            what: "switched to Chess".into(),
        });
        for pictured in [false, true] {
            let mode = || {
                if pictured {
                    EmoteMode::Term(&store)
                } else {
                    EmoteMode::Text
                }
            };
            let want = blank(&plain, mode());
            for (name, m) in [
                ("filled chat row", &filled),
                ("went live", &live),
                ("switched to", &switched),
            ] {
                assert_eq!(
                    blank(m, mode()),
                    want,
                    "{name}: cells after the platform mark (logo picture: {pictured})"
                );
            }
        }
    }

    #[test]
    fn a_link_word_is_blue_and_underlined_and_the_rest_is_not() {
        let set = EmoteSet::new();
        let rows = layout_message(
            &msg("see https://example.com/a ok"),
            &set,
            EmoteMode::Text,
            60,
            &Look::default(),
        );
        let sp = &rows[0].line.spans;
        let link = sp
            .iter()
            .find(|s| s.content.contains("example.com"))
            .unwrap();
        assert!(link.style.add_modifier.contains(Modifier::UNDERLINED));
        assert_ne!(link.style.fg, Some(Color::White));
        let gap = sp
            .iter()
            .position(|s| s.content.contains("example.com"))
            .unwrap()
            - 1;
        assert_eq!(sp[gap].content, " ");
        assert!(!sp[gap].style.add_modifier.contains(Modifier::UNDERLINED));
        let ok = sp.iter().find(|s| s.content.contains("ok")).unwrap();
        assert!(!ok.style.add_modifier.contains(Modifier::UNDERLINED));
    }

    // the same words and cases as the site's rule (core/src/hashtag.rs)
    #[test]
    fn a_hashtag_is_plain_magenta_no_underline_no_fill_no_bold() {
        let set = EmoteSet::new();
        let rows = layout_message(
            &msg("so #Rust_2 (#ab) done#tag ok"),
            &set,
            EmoteMode::Text,
            60,
            &Look::default(),
        );
        let sp = &rows[0].line.spans;
        let of = |t: &str| sp.iter().find(|s| s.content.trim() == t).unwrap().style;
        for t in ["#Rust_2", "#ab", "#tag"] {
            let st = of(t);
            assert_eq!(st.fg, Some(Color::Magenta), "{t}");
            assert_eq!(st.bg, None, "{t}");
            assert!(!st.add_modifier.contains(Modifier::UNDERLINED), "{t}");
            assert!(!st.add_modifier.contains(Modifier::BOLD), "{t}");
        }
        // what lies around a tag in its word keeps the line's own look
        assert_ne!(of("done").fg, Some(Color::Magenta));
        assert_ne!(of("ok").fg, Some(Color::Magenta));
        // too short, or a digit first: no tag
        let rows = layout_message(
            &msg("#a #1abc"),
            &set,
            EmoteMode::Text,
            60,
            &Look::default(),
        );
        assert!(rows[0]
            .line
            .spans
            .iter()
            .all(|s| s.style.fg != Some(Color::Magenta)));
    }

    #[test]
    fn a_hashtag_in_a_link_stays_the_link() {
        let set = EmoteSet::new();
        let rows = layout_message(
            &msg("see https://example.com/a#frag ok"),
            &set,
            EmoteMode::Text,
            60,
            &Look::default(),
        );
        let sp = &rows[0].line.spans;
        let link = sp
            .iter()
            .find(|s| s.content.contains("example.com"))
            .unwrap();
        assert!(link.content.contains("#frag"));
        assert!(link.style.add_modifier.contains(Modifier::UNDERLINED));
        assert_ne!(link.style.fg, Some(Color::Magenta));
    }

    #[test]
    fn a_whisper_copy_has_cyan_words_and_a_white_underlined_link() {
        use heatsync_core::{Tag, TagKind};
        let set = EmoteSet::new();
        let mut m = msg("psst see https://example.com/a ok");
        m.extra.local = true;
        m.tags.push(Tag {
            text: String::new(),
            kind: TagKind::Whisper,
        });
        let rows = layout_message(&m, &set, EmoteMode::Text, 60, &Look::default());
        let sp = &rows[0].line.spans;
        let link = sp
            .iter()
            .find(|s| s.content.contains("example.com"))
            .unwrap();
        assert_eq!(link.style.fg, Some(Color::White));
        assert!(link.style.add_modifier.contains(Modifier::UNDERLINED));
        let word = sp.iter().find(|s| s.content.contains("psst")).unwrap();
        assert_eq!(word.style.fg, Some(Color::Cyan));
    }

    // whisper and dm words are always cyan — in the whispers tab too (`[whisper ► bob] you: words`),
    // yours and theirs, a link in them white and underlined
    #[test]
    fn a_whisper_in_the_whispers_tab_has_cyan_words_and_a_white_underlined_link() {
        use heatsync_core::{Tag, TagKind};
        let set = EmoteSet::new();
        for kind in [TagKind::Whisper, TagKind::Dm, TagKind::Group] {
            let mut m = msg("psst see https://example.com/a ok");
            m.tags.push(Tag {
                text: "[whisper \u{25BA} bob]".into(),
                kind,
            });
            let rows = layout_message(&m, &set, EmoteMode::Text, 80, &Look::default());
            let sp = &rows[0].line.spans;
            let word = sp.iter().find(|s| s.content.contains("psst")).unwrap();
            assert_eq!(word.style.fg, Some(Color::Cyan), "{kind:?}");
            let link = sp
                .iter()
                .find(|s| s.content.contains("example.com"))
                .unwrap();
            assert_eq!(link.style.fg, Some(Color::White), "{kind:?}");
            assert!(link.style.add_modifier.contains(Modifier::UNDERLINED));
        }
        // a plain chat line keeps its plain words
        let plain = layout_message(&msg("psst"), &set, EmoteMode::Text, 80, &Look::default());
        let word = plain[0]
            .line
            .spans
            .iter()
            .find(|s| s.content.contains("psst"))
            .unwrap();
        assert_ne!(word.style.fg, Some(Color::Cyan));
    }

    #[test]
    fn a_whisper_copy_reads_name_arrow_you_with_a_bold_cyan_arrow_and_no_tag() {
        use heatsync_core::{Tag, TagKind};
        let set = EmoteSet::new();
        let mut m = msg("psst");
        m.user = "Bob".into();
        m.extra.local = true;
        m.tags.push(Tag {
            text: String::new(),
            kind: TagKind::Whisper,
        });
        let rows = layout_message(&m, &set, EmoteMode::Text, 60, &Look::default());
        let line: String = rows[0]
            .line
            .spans
            .iter()
            .map(|s| s.content.as_ref())
            .collect();
        assert!(
            line.trim_start().starts_with("Bob \u{25BA} you"),
            "{line:?}"
        );
        assert!(
            line.contains(": psst") || line.contains(":psst"),
            "{line:?}"
        );
        let arrow = rows[0]
            .line
            .spans
            .iter()
            .find(|s| s.content.contains('\u{25BA}'))
            .unwrap();
        assert_eq!(arrow.style.fg, Some(Color::Cyan));
        assert!(arrow.style.add_modifier.contains(Modifier::BOLD));
    }

    fn flat_text(rows: &[RowPlan]) -> String {
        rows[0]
            .line
            .spans
            .iter()
            .map(|s| s.content.as_ref())
            .collect()
    }

    #[test]
    fn a_whisper_you_sent_reads_you_arrow_name_with_a_white_arrow_and_cyan_words() {
        use heatsync_core::{Tag, TagKind};
        let set = EmoteSet::new();
        for kind in [TagKind::Whisper, TagKind::Dm] {
            let mut m = msg("psst see https://example.com/a ok");
            m.user = "you".into();
            m.extra.local = true;
            m.extra.whisper_to = "Bob".into();
            m.tags.push(Tag {
                text: String::new(),
                kind,
            });
            let rows = layout_message(&m, &set, EmoteMode::Text, 60, &Look::default());
            let line = flat_text(&rows);
            assert!(
                line.trim_start().starts_with("you \u{25BA} Bob"),
                "{line:?}"
            );
            assert!(!line.contains("you \u{25BA} you"), "{line:?}");
            let sp = &rows[0].line.spans;
            let arrow = sp.iter().find(|s| s.content.contains('\u{25BA}')).unwrap();
            assert_eq!(arrow.style.fg, Some(Color::White), "{kind:?}");
            assert!(arrow.style.add_modifier.contains(Modifier::BOLD));
            let to = sp.iter().find(|s| s.content == "Bob").unwrap();
            assert_eq!(to.style.fg, Some(Color::Cyan));
            let word = sp.iter().find(|s| s.content.contains("psst")).unwrap();
            assert_eq!(word.style.fg, Some(Color::Cyan));
            let link = sp
                .iter()
                .find(|s| s.content.contains("example.com"))
                .unwrap();
            assert_eq!(link.style.fg, Some(Color::White));
            assert!(link.style.add_modifier.contains(Modifier::UNDERLINED));
        }
    }

    // the whispers tab reads the way both ways: one that came to you `[whisper] Bob \u{25BA} you:`, one you sent
    // `[whisper \u{25BA} bob] you:` (its tag names who it went to), a group's line keeps its group tag alone
    #[test]
    fn the_whispers_tab_reads_the_direction_both_ways() {
        use heatsync_core::{Tag, TagKind};
        let set = EmoteSet::new();
        let line = |user: &str, tag: &str, kind| {
            let mut m = msg("hi");
            m.user = user.into();
            m.tags.push(Tag::new(tag, kind));
            let rows = layout_message(&m, &set, EmoteMode::Text, 80, &Look::default());
            (flat_text(&rows), rows)
        };
        let (came, rows) = line("Bob", "[whisper]", TagKind::Whisper);
        assert_eq!(came.trim_start(), "[whisper] Bob \u{25BA} you: hi");
        let arrow = rows[0]
            .line
            .spans
            .iter()
            .find(|s| s.content.contains('\u{25BA}'))
            .unwrap();
        assert_eq!(arrow.style.fg, Some(Color::Cyan));
        assert!(arrow.style.add_modifier.contains(Modifier::BOLD));
        assert_eq!(
            line("Cat", "[DM]", TagKind::Dm).0.trim_start(),
            "[DM] Cat \u{25BA} you: hi"
        );
        let (sent, _) = line("you", "[whisper \u{25BA} bob]", TagKind::Whisper);
        assert_eq!(sent.trim_start(), "[whisper \u{25BA} bob] you: hi");
        let (group, _) = line("Dan", "[group pals]", TagKind::Group);
        assert_eq!(group.trim_start(), "[group pals] Dan: hi");
    }

    #[test]
    fn tags_lead_the_row_in_order() {
        use heatsync_core::{Tag, TagKind};
        let set = EmoteSet::new();
        let mut m = msg("hello");
        m.heat = 120.0;
        m.tags = vec![
            Tag::platform(),
            Tag::new("[x_7]", TagKind::Origin),
            Tag::new("[OP]", TagKind::ThreadOp),
            Tag::new("", TagKind::Heat),
        ];
        let rows = layout_message(&m, &set, EmoteMode::Text, 60, &Look::default());
        assert_eq!(flat(&rows)[0], "[T] [x_7] [OP] 120 u: hello");
        // the thread [OP] is magenta, the heat number wears its tier
        let sp = &rows[0].line.spans;
        let of = |t: &str| sp.iter().find(|s| s.content == t).unwrap().style;
        assert_eq!(of("[OP]").fg, Some(Color::Magenta));
        assert_eq!(of("120").fg, Some(Color::Yellow));
        assert_eq!(of("[x_7]"), palette::DIM);
    }

    #[test]
    fn the_feed_tags_wear_the_sites_colours() {
        use heatsync_core::{Tag, TagKind};
        let set = EmoteSet::new();
        for (text, kind, hue) in [
            ("[OP]", TagKind::Op, Color::Red),
            ("[RE]", TagKind::Reply, Color::Cyan),
            ("[OP]", TagKind::ThreadOp, Color::Magenta),
        ] {
            let mut m = msg("hello");
            m.tags = vec![Tag::new(text, kind)];
            let rows = layout_message(&m, &set, EmoteMode::Text, 60, &Look::default());
            let tag = rows[0]
                .line
                .spans
                .iter()
                .find(|s| s.content == text)
                .unwrap();
            assert_eq!(tag.style.fg, Some(hue), "{text} {kind:?}");
        }
    }

    fn flat(rows: &[RowPlan]) -> Vec<String> {
        rows.iter()
            .map(|r| {
                r.line
                    .spans
                    .iter()
                    .map(|s| s.content.as_ref())
                    .collect::<String>()
            })
            .collect()
    }

    #[test]
    fn a_removed_line_is_grey_and_readable_by_default_with_its_own_tag() {
        let set = EmoteSet::new();
        let mut m = msg("buy followers");
        m.gone = Some("timed out 10m".into());
        let rows = layout_message(&m, &set, EmoteMode::Text, 80, &Look::default());
        let spans: Vec<&Span> = rows.iter().flat_map(|r| r.line.spans.iter()).collect();
        assert_eq!(spans.last().unwrap().content.trim(), "[timed out 10m]");
        for sp in &spans {
            assert_eq!(sp.style, palette::GONE_TAG, "{:?}", sp.content);
            assert!(!sp.style.add_modifier.contains(Modifier::CROSSED_OUT));
        }
    }

    #[test]
    fn a_removed_line_is_struck_gray_with_its_own_tag_when_dim_is_off() {
        let set = EmoteSet::new();
        let mut m = msg("buy followers");
        m.gone = Some("timed out 10m".into());
        let struck = Look {
            marks: Marks {
                dim: false,
                ..Marks::default()
            },
            ..Look::default()
        };
        let rows = layout_message(&m, &set, EmoteMode::Text, 80, &struck);
        let spans: Vec<&Span> = rows.iter().flat_map(|r| r.line.spans.iter()).collect();
        let tag = spans.last().unwrap();
        assert_eq!(tag.content.trim(), "[timed out 10m]");
        assert_eq!(tag.style, palette::GONE_TAG);
        assert!(spans.len() > 1);
        for sp in &spans[..spans.len() - 1] {
            assert_eq!(sp.style, palette::GONE, "{:?}", sp.content);
        }
        // an untouched line keeps its colors
        let ok = layout_message(&msg("hi"), &set, EmoteMode::Text, 80, &Look::default());
        assert!(ok[0].line.spans.iter().all(|s| s.style != palette::GONE));
    }

    #[test]
    fn a_reply_gets_a_dim_context_row_cut_to_the_pane() {
        let set = EmoteSet::default();
        let mut m = msg("yes");
        m.reply_to = Some("tar".into());
        m.extra.reply_text = "a very long original message that cannot fit".into();
        let rows = layout_message(&m, &set, EmoteMode::Text, 20, &Look::default());
        let t = flat(&rows);
        assert_eq!(t.len(), 2);
        assert!(t[0].starts_with("↪ @tar: a very"));
        assert!(UnicodeWidthStr::width(t[0].as_str()) <= 20);
        assert_eq!(t[1], "u: yes");
        m.extra.reply_text.clear();
        assert_eq!(
            flat(&layout_message(
                &m,
                &set,
                EmoteMode::Text,
                20,
                &Look::default()
            ))[0],
            "↪ @tar"
        );
    }

    #[test]
    fn a_post_that_quotes_another_shows_the_quoted_author_and_first_line_on_a_dim_row_under_it() {
        let set = EmoteSet::default();
        let mut m = msg("agreed");
        m.extra.quote = Some((
            "amy".into(),
            "a very long first line of the quoted post".into(),
        ));
        let rows = layout_message(&m, &set, EmoteMode::Text, 24, &Look::default());
        let t = flat(&rows);
        assert_eq!(t.len(), 2);
        assert_eq!(t[0], "u: agreed");
        assert!(t[1].starts_with("│ @amy: a very"), "{t:?}");
        assert!(UnicodeWidthStr::width(t[1].as_str()) <= 24);
        assert!(rows[1]
            .line
            .spans
            .iter()
            .all(|s| s.style == palette::DIM_TAG));
        // an anonymous author and a quote with no words
        m.extra.quote = Some((String::new(), "hm".into()));
        assert_eq!(
            flat(&layout_message(
                &m,
                &set,
                EmoteMode::Text,
                40,
                &Look::default()
            ))[1],
            "│ hm"
        );
        m.extra.quote = Some(("amy".into(), String::new()));
        assert_eq!(
            flat(&layout_message(
                &m,
                &set,
                EmoteMode::Text,
                40,
                &Look::default()
            ))[1],
            "│ @amy"
        );
        // a quoted post that is gone or hidden came with no quote: a post alone, as before
        m.extra.quote = None;
        assert_eq!(
            flat(&layout_message(
                &m,
                &set,
                EmoteMode::Text,
                40,
                &Look::default()
            )),
            ["u: agreed"]
        );
        // a deleted post shows no quote under its struck-out words
        m.extra.quote = Some(("amy".into(), "x".into()));
        m.gone = Some("deleted".into());
        assert_eq!(
            flat(&layout_message(
                &m,
                &set,
                EmoteMode::Text,
                40,
                &Look::default()
            ))
            .len(),
            1
        );
    }

    #[test]
    fn first_message_tag_action_italic_highlight_not_reversed_and_ping_on_reply() {
        let set = EmoteSet::default();
        let mut m = msg("hello");
        m.extra.first = true;
        m.extra.action = true;
        m.extra.highlight = true;
        let rows = layout_message(&m, &set, EmoteMode::Text, 60, &Look::default());
        assert_eq!(
            flat(&rows),
            [" ◇ first message in this channel", " u hello"]
        );
        let body = &rows[1].line.spans[3];
        assert!(body.style.add_modifier.contains(Modifier::ITALIC));
        // the fill marks a highlighted line; its words are never reversed on top of it
        assert!(rows[1]
            .line
            .spans
            .iter()
            .all(|s| !s.style.add_modifier.contains(Modifier::REVERSED)));
        // a reply to one of my names pings even without an @.
        let me = vec!["Tar".to_string()];
        let mut r = msg("no");
        r.reply_to = Some("tar".into());
        let look = Look {
            me: Names::all(&me),
            ..Look::default()
        };
        let rows = layout_message(&r, &set, EmoteMode::Text, 60, &look);
        assert!(flat(&rows)[1].starts_with(" u: "));
    }

    #[test]
    fn stamps_prefix_only_when_on_and_known() {
        let set = EmoteSet::default();
        let mut m = msg("hi");
        m.extra.ts = 1_700_000_000;
        let on = Look {
            stamps: true,
            ..Look::default()
        };
        let t = flat(&layout_message(&m, &set, EmoteMode::Text, 40, &on));
        assert!(
            t[0].len() > "u: hi".len() && t[0].ends_with(" u: hi"),
            "{t:?}"
        );
        m.extra.ts = 0;
        assert_eq!(
            flat(&layout_message(&m, &set, EmoteMode::Text, 40, &on)),
            ["u: hi"]
        );
        m.extra.ts = 5;
        assert_eq!(
            flat(&layout_message(
                &m,
                &set,
                EmoteMode::Text,
                40,
                &Look::default()
            )),
            ["u: hi"]
        );
    }

    #[test]
    fn a_12h_stamp_has_one_width_and_wrapped_rows_hang_under_the_text() {
        let set = EmoteSet::default();
        let look = Look {
            stamps: true,
            twelve: true,
            ..Look::default()
        };
        let at = |h: u64| 1_700_000_000 - 1_700_000_000 % 86_400 + h * 3600;
        let mut widths = std::collections::BTreeSet::new();
        for h in [1, 9, 12, 13, 23] {
            let mut m = msg("hi");
            m.extra.ts = at(h);
            let t = flat(&layout_message(&m, &set, EmoteMode::Text, 40, &look));
            assert!(t[0].ends_with("m u: hi"), "{t:?}");
            widths.insert(t[0].len());
        }
        assert_eq!(widths.len(), 1, "no hour shifts the text: {widths:?}");
        let mut m = msg("one two three four five six");
        m.extra.ts = at(13);
        let rows = flat(&layout_message(&m, &set, EmoteMode::Text, 20, &look));
        assert!(rows.len() > 1);
        assert!(rows[1].starts_with("        "), "hangs 8 cols: {rows:?}");
    }

    #[test]
    fn a_stamp_with_seconds_is_three_numbers_one_width_and_the_text_hangs_under_it() {
        let set = EmoteSet::default();
        let at = |h: u64, s: u64| 1_700_000_000 - 1_700_000_000 % 86_400 + h * 3600 + s;
        for (twelve, width) in [(false, 8usize), (true, 10)] {
            let look = Look {
                stamps: true,
                twelve,
                seconds: true,
                ..Look::default()
            };
            let mut widths = std::collections::BTreeSet::new();
            for (h, s) in [(1, 5), (9, 59), (13, 0), (23, 42)] {
                let mut m = msg("hi");
                m.extra.ts = at(h, s);
                let t = flat(&layout_message(&m, &set, EmoteMode::Text, 40, &look));
                let stamp = t[0].split(" u: hi").next().unwrap();
                assert_eq!(stamp.matches(':').count(), 2, "{t:?}");
                assert_eq!(stamp.chars().count(), width, "{t:?}");
                widths.insert(t[0].len());
            }
            assert_eq!(widths.len(), 1, "no second shifts the text: {widths:?}");
            let mut m = msg("one two three four five six seven");
            m.extra.ts = at(13, 7);
            let rows = flat(&layout_message(&m, &set, EmoteMode::Text, 24, &look));
            assert!(rows.len() > 1);
            let hang = " ".repeat(width + 1);
            assert!(
                rows[1].starts_with(&hang),
                "hangs {} cols: {rows:?}",
                width + 1
            );
        }
        // off: the old two-number stamp
        let look = Look {
            stamps: true,
            ..Look::default()
        };
        let mut m = msg("hi");
        m.extra.ts = at(13, 7);
        let t = flat(&layout_message(&m, &set, EmoteMode::Text, 40, &look));
        assert_eq!(t[0].split(" u: hi").next().unwrap().matches(':').count(), 1);
    }

    #[test]
    fn long_messages_wrap_onto_indented_rows() {
        let set = EmoteSet::new();
        let rows = layout_message(
            &msg("one two three four five"),
            &set,
            EmoteMode::Text,
            12,
            &Look::default(),
        );
        let got = flat(&rows);
        assert!(got.len() > 1, "wrapped: {got:?}");
        assert_eq!(got[0], "u: one two");
        assert!(
            got[1].starts_with("  three"),
            "indented continuation: {got:?}"
        );
        // nothing exceeds the width
        for r in &got {
            assert!(UnicodeWidthStr::width(r.as_str()) <= 12, "{r:?}");
        }
    }

    #[test]
    fn a_word_wider_than_the_row_hard_splits() {
        let set = EmoteSet::new();
        let rows = layout_message(
            &msg("https://example.com/really/long/url"),
            &set,
            EmoteMode::Text,
            14,
            &Look::default(),
        );
        let got = flat(&rows);
        assert!(got.len() >= 3, "{got:?}");
        for r in &got {
            assert!(UnicodeWidthStr::width(r.as_str()) <= 14, "{r:?}");
        }
        assert_eq!(
            got.join("").replace(' ', ""),
            "u:https://example.com/really/long/url".replace(' ', "")
        );
    }

    #[test]
    fn a_wall_is_capped_with_an_ellipsis() {
        let set = EmoteSet::new();
        let text = "word ".repeat(200);
        let rows = layout_message(&msg(&text), &set, EmoteMode::Text, 20, &Look::default());
        assert_eq!(rows.len(), MAX_MSG_ROWS);
        assert!(flat(&rows).last().unwrap().ends_with('…'));
    }

    #[test]
    fn a_line_the_app_says_about_itself_wears_no_platform_mark_in_a_merged_tab() {
        use heatsync_core::{Note, NoteKind};
        let set = EmoteSet::new();
        let merged = Look {
            tag_platform: true,
            ..Look::default()
        };
        for platform in [Platform::Twitch, Platform::Kick, Platform::Youtube] {
            // short, and long enough to wrap: no mark, and nothing hangs under one
            for text in [
                "blocked MeN",
                "couldn't unblock MeN — try again and again and again until it takes",
            ] {
                let mut m = msg("");
                m.platform = platform;
                m.user = String::new();
                m.note = Some(Note {
                    kind: NoteKind::Notice,
                    what: text.into(),
                });
                m.extra.local = true;
                let rows = layout_message(&m, &set, EmoteMode::Text, 24, &merged);
                let plain = layout_message(&m, &set, EmoteMode::Text, 24, &Look::default());
                assert_eq!(
                    flat(&rows),
                    flat(&plain),
                    "{platform:?}: same as an unmerged tab"
                );
                assert!(
                    !flat(&rows)
                        .iter()
                        .any(|r| r.contains("[T]") || r.contains("[K]") || r.contains("[Y]")),
                    "{platform:?}: {:?}",
                    flat(&rows)
                );
            }
        }
    }

    // the desktop app draws a youtube leg's "not live right now" as a dim system line: gray words, no fill,
    // the platform's mark in a merged tab
    #[test]
    fn a_youtube_not_live_row_is_gray_with_no_fill_and_wears_its_mark() {
        use heatsync_core::{Note, NoteKind};
        let set = EmoteSet::new();
        let merged = Look {
            tag_platform: true,
            ..Look::default()
        };
        let mut m = msg("");
        m.platform = Platform::Youtube;
        m.user = String::new();
        m.note = Some(Note {
            kind: NoteKind::Quiet,
            what: heatsync_core::i18n::tr("proto.yt_not_live").to_string(),
        });
        let rows = layout_message(&m, &set, EmoteMode::Text, 60, &merged);
        assert_eq!(flat(&rows), vec!["[Y] youtube: not live right now"]);
        let words: Vec<_> = rows[0]
            .line
            .spans
            .iter()
            .filter(|s| !s.content.trim().is_empty() && !s.content.contains("[Y]"))
            .collect();
        assert!(!words.is_empty());
        assert!(
            words
                .iter()
                .all(|s| s.style.fg == Some(palette::READ) && s.style.bg.is_none()),
            "{words:?}"
        );
        assert_eq!(palette::READ, ratatui::style::Color::Rgb(128, 128, 128));
        assert_eq!(crate::fill::of(&m, false, false), None, "no fill");
    }

    // a shoutout and a hype train's standing are rows of the room: their words, on one line when they fit, the
    // platform's mark in a merged tab, and no name before them
    #[test]
    fn a_shoutout_and_a_hype_standing_are_plain_event_rows() {
        use heatsync_core::{Note, NoteKind};
        let set = EmoteSet::new();
        let merged = Look {
            tag_platform: true,
            ..Look::default()
        };
        for (kind, what) in [
            (NoteKind::Shout, "shoutout to Beta"),
            (NoteKind::Shout, "Gamma shouted us out"),
            (NoteKind::Hype, "hype train — level 3 · 62%"),
        ] {
            let mut m = msg("");
            m.user = String::new();
            m.note = Some(Note {
                kind,
                what: what.into(),
            });
            let rows = flat(&layout_message(
                &m,
                &set,
                EmoteMode::Text,
                60,
                &Look::default(),
            ));
            assert_eq!(rows.len(), 1, "{what}: {rows:?}");
            assert!(rows[0].contains(what), "{what}: {rows:?}");
            let tagged = flat(&layout_message(&m, &set, EmoteMode::Text, 60, &merged));
            assert!(tagged[0].starts_with("[T] "), "{what}: {tagged:?}");
            // narrow: it wraps, and every word is still there
            let narrow = flat(&layout_message(
                &m,
                &set,
                EmoteMode::Text,
                18,
                &Look::default(),
            ))
            .join(" ");
            for w in what.split(' ') {
                assert!(narrow.contains(w), "{what}: {narrow}");
            }
        }
    }

    #[test]
    fn chat_and_real_events_in_the_same_merged_tab_still_wear_their_mark() {
        use heatsync_core::{Note, NoteKind};
        let set = EmoteSet::new();
        let merged = Look {
            tag_platform: true,
            ..Look::default()
        };
        let mut chat = msg("hello");
        chat.platform = Platform::Kick;
        assert!(
            flat(&layout_message(&chat, &set, EmoteMode::Text, 40, &merged))[0].starts_with("[K] ")
        );
        // a platform's own notice (an announcement, a sub) is the platform talking
        let mut event = msg("");
        event.user = String::new();
        event.note = Some(Note {
            kind: NoteKind::Notice,
            what: "announcement".into(),
        });
        assert!(
            flat(&layout_message(&event, &set, EmoteMode::Text, 40, &merged))[0]
                .starts_with("[T] ")
        );
    }

    #[test]
    fn merged_tabs_tag_the_platform_and_hang_under_it() {
        let set = EmoteSet::new();
        let mut m = msg(&"word ".repeat(30));
        m.platform = Platform::Kick;
        let rows = layout_message(
            &m,
            &set,
            EmoteMode::Text,
            20,
            &Look {
                tag_platform: true,
                ..Look::default()
            },
        );
        let f = flat(&rows);
        assert!(f[0].starts_with("[K] u"));
        assert!(f[1].starts_with("    ") && !f[1].starts_with("     "));
        let one = layout_message(&m, &set, EmoteMode::Text, 20, &Look::default());
        assert!(flat(&one)[0].starts_with("u"));
    }

    #[test]
    fn a_tab_with_two_channels_of_a_platform_numbers_their_marks() {
        let set = EmoteSet::new();
        // the tab holds two twitch channels and one kick: only twitch rows wear a number
        let n = |p: Platform, room: &str| {
            (p == Platform::Twitch).then(|| if room == "poke" { 2 } else { 1 })
        };
        let look = Look {
            tag_platform: true,
            leg: Some(&n),
            ..Look::default()
        };
        let mut m = msg(&"word ".repeat(30));
        m.platform = Platform::Twitch;
        m.extra.channel = "poke".into();
        let f = flat(&layout_message(&m, &set, EmoteMode::Text, 20, &look));
        assert!(f[0].starts_with("[T2] u"), "{}", f[0]);
        assert!(
            f[1].starts_with("     ") && !f[1].starts_with("      "),
            "wrapped rows hang under the longer mark: {:?}",
            f[1]
        );
        m.extra.channel = "x_7".into();
        assert!(
            flat(&layout_message(&m, &set, EmoteMode::Text, 20, &look))[0].starts_with("[T1] u")
        );
        // a line that names no room is the platform's first channel
        m.extra.channel.clear();
        assert!(
            flat(&layout_message(&m, &set, EmoteMode::Text, 20, &look))[0].starts_with("[T1] u")
        );
        m.platform = Platform::Kick;
        assert!(
            flat(&layout_message(&m, &set, EmoteMode::Text, 20, &look))[0].starts_with("[K] u")
        );
    }

    fn first_span(m: &Message, user: Option<&UserLook>) -> Vec<Span<'static>> {
        let set = EmoteSet::new();
        let look = Look {
            user,
            ..Look::default()
        };
        let rows = layout_message(m, &set, EmoteMode::Text, 80, &look);
        rows[0].line.spans.clone()
    }

    #[test]
    fn a_profile_color_fills_in_only_when_chat_sent_none() {
        let look = UserLook {
            paint: None,
            color: Some("#ff0000".into()),
            ..Default::default()
        };
        let mut m = msg("hi");
        assert_ne!(first_span(&m, Some(&look))[0].style.fg, Some(Color::White));
        m.color = Some("#00ff00".into());
        assert_eq!(
            first_span(&m, Some(&look))[0].style.fg,
            first_span(&m, None)[0].style.fg
        );
    }

    #[test]
    fn a_filled_row_paints_every_row_and_cuts_the_name_out() {
        let set = EmoteSet::new();
        let mut m = msg("welcome to chat, a long first message that wraps onto a second row");
        m.user = "bob".into();
        m.extra.first = true;
        let rows = layout_message(&m, &set, EmoteMode::Text, 24, &Look::default());
        assert!(rows.len() > 1);
        for r in &rows {
            assert_eq!(r.line.style.bg, Some(palette::FILL_PURPLE));
        }
        let name = &rows[1]
            .line
            .spans
            .iter()
            .find(|s| s.content == "bob")
            .unwrap();
        assert_eq!(name.style.bg, Some(Color::Black), "name on a black cutout");
        // body text is white, the gray first-message tag lifts to white too
        for r in &rows {
            assert!(r
                .line
                .spans
                .iter()
                .all(|s| s.style.fg != Some(palette::READ)));
        }
        // plain chat: no fill, no cutout
        let plain = layout_message(&msg("hi"), &set, EmoteMode::Text, 40, &Look::default());
        assert_eq!(plain[0].line.style.bg, None);
        assert!(plain[0].line.spans.iter().all(|s| s.style.bg.is_none()));
    }

    #[test]
    fn a_line_aimed_at_you_is_dim_red() {
        let set = EmoteSet::new();
        let me = vec!["me_own".to_string()];
        let look = Look {
            me: Names::all(&me),
            ..Look::default()
        };
        let rows = layout_message(&msg("hey @me_own"), &set, EmoteMode::Text, 40, &look);
        assert_eq!(rows[0].line.style.bg, Some(palette::FILL_RED));
    }

    /// the reply-context line above a reply is white on the red fill when the reply is aimed at you, as on the
    /// extension and the desktop app; above a reply to someone else it stays the dim gray on black.
    #[test]
    fn a_reply_aimed_at_you_draws_its_context_row_white_on_the_red_fill() {
        let set = EmoteSet::new();
        let me = vec!["me_own".to_string()];
        let look = Look {
            me: Names::all(&me),
            ..Look::default()
        };
        let mut m = msg("yes");
        m.reply_to = Some("me_own".into());
        m.extra.reply_text = "you there?".into();
        let rows = layout_message(&m, &set, EmoteMode::Text, 40, &look);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].line.style.bg, Some(palette::FILL_RED));
        assert_eq!(rows[1].line.style.bg, Some(palette::FILL_RED));
        // what sets it apart from a new chat line: the site's arrow and who it answers, then what they said
        assert_eq!(flat(&rows)[0], "↪ @me_own: you there?");
        assert!(
            rows[0]
                .line
                .spans
                .iter()
                .all(|s| s.style.fg == Some(Color::White)),
            "its text is white: {:?}",
            rows[0].line.spans
        );
        // a reply to someone else, from a line that pings no one: dim gray on black
        let mut other = msg("yes");
        other.reply_to = Some("bob".into());
        other.extra.reply_text = "you there?".into();
        let rows = layout_message(&other, &set, EmoteMode::Text, 40, &look);
        assert_eq!(rows[0].line.style.bg, None);
        assert!(
            rows[0]
                .line
                .spans
                .iter()
                .all(|s| s.style.fg == Some(palette::READ)),
            "{:?}",
            rows[0].line.spans
        );
        assert_eq!(rows[1].line.style.bg, None);
    }

    #[test]
    fn a_picked_badge_trails_the_name_and_unpicked_shows_nothing() {
        let mut m = msg("hi");
        m.user = "bob".into();
        let flat = |u: Option<&UserLook>| -> String {
            first_span(&m, u)
                .iter()
                .map(|s| s.content.as_ref())
                .collect()
        };
        let badged = UserLook {
            badge: heatsync_core::hsbadge::by_id("ember"),
            ..Default::default()
        };
        assert!(
            flat(Some(&badged)).starts_with("bob ▲: "),
            "{}",
            flat(Some(&badged))
        );
        assert!(flat(None).starts_with("bob: "));
        assert!(flat(Some(&UserLook::default())).starts_with("bob: "));
    }

    fn flat_row(m: &Message, user: Option<&UserLook>, me: &[String]) -> String {
        let set = EmoteSet::new();
        let look = Look {
            user,
            me: Names::all(me),
            ..Look::default()
        };
        let rows = layout_message(m, &set, EmoteMode::Text, 80, &look);
        rows[0]
            .line
            .spans
            .iter()
            .map(|s| s.content.as_ref())
            .collect()
    }

    #[test]
    fn each_mark_goes_when_its_own_switch_is_off_and_nothing_else_moves() {
        let mut m = msg("hi");
        m.user = "bob".into();
        m.extra.first = true;
        let row = |marks: Marks, merged: bool| {
            let look = Look {
                marks,
                tag_platform: merged,
                ..Look::default()
            };
            let rows = layout_message(&m, &EmoteSet::new(), EmoteMode::Text, 80, &look);
            // the label line of a first message sits above the line itself
            let line = &rows.last().unwrap().line;
            let text: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
            let label = rows.len() > 1;
            (text, label as usize + line.spans.len())
        };
        let on = Marks::default();
        let (_, with) = row(on, true);
        let (_, without) = row(Marks { first: false, ..on }, true);
        assert_eq!(with, without + 1, "the label line is the first mark's");
        // the platform bar is the `[T]` tag of a merged tab: off, the row is a single-platform tab's
        let (with_bar, _) = row(on, true);
        let (no_bar, _) = row(
            Marks {
                platform: false,
                ..on
            },
            true,
        );
        let (single, _) = row(on, false);
        assert!(with_bar.contains("[T]"), "{with_bar}");
        assert!(!no_bar.contains("[T]"), "{no_bar}");
        assert_eq!(no_bar, single, "off is a single-platform tab's row");
    }

    #[test]
    fn a_links_title_is_a_dim_row_under_its_line_cut_to_the_pane_and_not_under_a_deleted_one() {
        let mut m = msg("see https://example.org/a");
        let rows = |m: &Message, w: u16, preview: Option<&str>| {
            let look = Look {
                preview,
                ..Look::default()
            };
            flat(&layout_message(
                m,
                &EmoteSet::new(),
                EmoteMode::Text,
                w,
                &look,
            ))
        };
        assert_eq!(rows(&m, 80, None).len(), 1);
        let r = rows(&m, 80, Some("↳ a page — example.org"));
        assert_eq!(r.len(), 2, "{r:?}");
        assert_eq!(r[1], " ↳ a page — example.org");
        // narrow: the row is cut to the pane (one cell spare, like a reply row), never wraps
        let narrow = rows(&m, 12, None).len();
        let r = rows(&m, 12, Some("↳ a very long title — example.org"));
        assert_eq!(r.len(), narrow + 1, "{r:?}");
        assert_eq!(r.last().unwrap(), " ↳ a very l");
        // a deleted line shows no preview
        m.gone = Some("deleted".into());
        assert!(rows(&m, 80, Some("↳ a page — example.org"))
            .iter()
            .all(|l| !l.contains("a page")));
    }

    #[test]
    fn a_heat_badge_shows_when_hot_and_is_none_when_cold_or_off() {
        let mut m = msg("hi");
        m.user = "bob".into();
        let first = |heat: u64, marks: Marks, mode: EmoteMode| {
            let look = Look {
                marks,
                heat,
                ..Look::default()
            };
            let rows = layout_message(&m, &EmoteSet::new(), mode, 80, &look);
            let line = &rows[0].line;
            let text: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
            (text, line.width())
        };
        let on = Marks::default();
        let text = EmoteMode::Text;
        let (cold, cold_w) = first(9, on, text);
        assert!(cold.starts_with("bob"), "{cold}");
        // one emoji for the highest level, then a space, then the name
        for (heat, emoji) in [
            (10, "\u{26a1}"),
            (100, "\u{1f321}\u{fe0f}"),
            (500, "\u{1f336}\u{fe0f}"),
            (2000, "\u{1f30b}"),
        ] {
            let (t, w) = first(heat, on, text);
            assert!(t.starts_with(&format!("{emoji} bob")), "{heat}: {t}");
            // the row is as wide as the terminal counts the emoji, so the name never drifts
            assert_eq!(w, cold_w + UnicodeWidthStr::width(emoji) + 1, "{heat}");
        }
        // switched off: none, whatever the heat
        let (t, _) = first(5000, Marks { badge: false, ..on }, text);
        assert!(t.starts_with("bob") && !t.contains('\u{1f30b}'), "{t}");
        // no glyph the old bar used is drawn any more
        let (t, _) = first(5000, on, text);
        assert!(
            !t.contains(['\u{258e}', '\u{258d}', '\u{258c}', '\u{258a}']),
            "{t}"
        );
    }

    #[test]
    fn a_youtube_line_wears_its_role_badges_as_letters() {
        let mut m = msg("hi");
        m.user = "bob".into();
        m.platform = heatsync_core::Platform::Youtube;
        m.badges = heatsync_core::proto::badges_from(Some(&serde_json::json!(
            [{"name":"moderator","version":"1"},{"name":"member","version":"1"},{"name":"verified","version":"1"}]
        )));
        assert_eq!(flat_row(&m, None, &[]), "Mm\u{2713} bob: hi");
    }

    #[test]
    fn a_line_you_just_sent_wears_its_mark_until_the_echo_replaces_it() {
        use heatsync_core::SendMark;
        let mut m = msg("hello");
        m.user = "bob".into();
        let row = |m: &Message| flat_row(m, None, &[]);
        assert_eq!(row(&m), "bob: hello", "an ordinary line wears nothing");
        m.extra.send = Some(SendMark::Pending);
        assert_eq!(row(&m), "bob: hello …");
        m.extra.send = Some(SendMark::Unconfirmed);
        assert_eq!(row(&m), "bob: hello ?");
        m.extra.send = Some(SendMark::Refused("slow mode: wait 30s".into()));
        assert_eq!(row(&m), "bob: hello ✗ slow mode: wait 30s");
        // automod holding it: the line says so, in the warning hue, and is not a ✗
        m.extra.send = Some(SendMark::Held);
        assert_eq!(
            row(&m),
            format!("bob: hello … {}", tr("input.notice_msg_rejected"))
        );
    }

    #[test]
    fn a_line_you_sent_reads_dim_only_while_a_feed_has_not_answered() {
        use heatsync_core::{SendLeg, SendMark};
        let mut m = msg("hello");
        m.user = "bob".into();
        let hue_of_hello = |m: &Message| {
            first_span(m, None)
                .iter()
                .find(|s| s.content.as_ref() == "hello")
                .map(|s| s.style.fg)
                .expect("the words are drawn")
        };
        assert_eq!(hue_of_hello(&m), palette::TEXT.fg, "an ordinary line");
        m.extra.send = Some(SendMark::Pending);
        assert_eq!(hue_of_hello(&m), palette::DIM_TAG.fg, "waiting");
        for done in [
            SendMark::Unconfirmed,
            SendMark::Held,
            SendMark::Refused("no".into()),
        ] {
            m.extra.send = Some(done);
            assert_eq!(hue_of_hello(&m), palette::TEXT.fg, "answered");
        }
        // a fan-out reads dim until the last feed has answered
        m.extra.send = None;
        let leg = |mark| SendLeg {
            platform: Platform::Twitch,
            channel: "a".into(),
            user: "bob".into(),
            mark,
        };
        m.extra.send_legs = vec![leg(None), leg(Some(SendMark::Pending))];
        assert_eq!(hue_of_hello(&m), palette::DIM_TAG.fg);
        m.extra.send_legs = vec![leg(None), leg(Some(SendMark::Refused("no".into())))];
        assert_eq!(hue_of_hello(&m), palette::TEXT.fg);
    }

    /// the name of `m` as drawn with `paint`: each character's colour, in order (the runs spread out).
    fn name_inks(paint: Paint, user: &str) -> Vec<Option<Color>> {
        let look = UserLook {
            paint: Some(paint),
            ..Default::default()
        };
        let mut m = msg("hi");
        m.user = user.into();
        let mut inks = Vec::new();
        for sp in first_span(&m, Some(&look)) {
            if inks.len() == user.chars().count() {
                break;
            }
            inks.extend(sp.content.chars().map(|_| sp.style.fg));
        }
        inks.truncate(user.chars().count());
        inks
    }

    fn rgb(c: Option<Color>) -> [u8; 3] {
        match c {
            Some(Color::Rgb(r, g, b)) => [r, g, b],
            other => panic!("not 24-bit: {other:?}"),
        }
    }

    fn hs(base: serde_json::Value) -> Paint {
        Paint::from_heatsync(&serde_json::json!({ "base": base })).unwrap()
    }

    fn stv(p: serde_json::Value) -> Paint {
        Paint::from_7tv(&p).unwrap()
    }

    const BW: [u32; 2] = [0x000000ff, 0xffffffff];

    fn stv_stops(c: [u32; 2]) -> serde_json::Value {
        serde_json::json!([{"at": 0.0, "color": c[0] as i32}, {"at": 1.0, "color": c[1] as i32}])
    }

    #[test]
    fn a_linear_paint_runs_across_the_name_in_24_bit_colour() {
        pretend_colorterm(true);
        let inks = name_inks(
            hs(serde_json::json!({"type": "linear", "angle": 90,
                "stops": [{"color": "#000000", "pos": 0}, {"color": "#ffffff", "pos": 100}]})),
            "abcdef",
        );
        let v: Vec<u8> = inks.iter().map(|c| rgb(*c)[0]).collect();
        assert_eq!(v.len(), 6);
        assert!(v.windows(2).all(|w| w[0] < w[1]), "{v:?}");
        pretend_colorterm(false);
    }

    #[test]
    fn a_7tv_radial_paint_is_mirrored_about_the_middle() {
        pretend_colorterm(true);
        let inks = name_inks(
            stv(
                serde_json::json!({"function": "RADIAL_GRADIENT", "shape": "circle", "stops": stv_stops(BW)}),
            ),
            "abcdefgh",
        );
        let v: Vec<u8> = inks.iter().map(|c| rgb(*c)[0]).collect();
        assert!(v[0] > v[3] && v[7] > v[4] && v[0] == v[7], "{v:?}");
        pretend_colorterm(false);
    }

    #[test]
    fn a_7tv_repeating_paint_draws_its_stripes() {
        pretend_colorterm(true);
        let red = 0xff0000ffu32;
        let blue = 0x0000ffffu32;
        let inks = name_inks(
            stv(
                serde_json::json!({"function": "LINEAR_GRADIENT", "angle": 90, "repeat": true,
                "stops": [{"at": 0.0, "color": red as i32}, {"at": 0.5, "color": red as i32},
                          {"at": 0.5, "color": blue as i32}, {"at": 1.0, "color": blue as i32}]}),
            ),
            "abcdefgh",
        );
        let v: Vec<[u8; 3]> = inks.iter().map(|c| rgb(*c)).collect();
        assert_eq!(v[0], [255, 0, 0]);
        assert_eq!(v[7], [0, 0, 255]);
        pretend_colorterm(false);
    }

    #[test]
    fn a_picture_paint_draws_the_gradient_made_from_its_picture() {
        pretend_colorterm(true);
        // what `paintswatch` reads from the picture, put in the look when it lands
        let inks = name_inks(
            Paint::from_strip(&[[255, 0, 0], [0, 255, 0], [0, 0, 255]]).unwrap(),
            "abcdefgh",
        );
        assert!(rgb(inks[0])[0] > 200 && rgb(inks[7])[2] > 200);
        pretend_colorterm(false);
    }

    #[test]
    fn a_solid_paint_is_one_run() {
        pretend_colorterm(true);
        let look = UserLook {
            paint: Some(stv(
                serde_json::json!({"function": "SOLID", "color": 0x336699ffu32 as i32}),
            )),
            ..Default::default()
        };
        let mut m = msg("hi");
        m.user = "abcdef".into();
        let spans = first_span(&m, Some(&look));
        assert_eq!(spans[0].content, "abcdef");
        assert_eq!(spans[0].style.fg, Some(Color::Rgb(0x33, 0x66, 0x99)));
        pretend_colorterm(false);
    }

    #[test]
    fn a_256_terminal_draws_the_gradient_in_indexed_colours_not_the_plain_name() {
        pretend_colorterm(false);
        let inks = name_inks(
            hs(serde_json::json!({"type": "linear", "angle": 90,
                "stops": [{"color": "#ff0000", "pos": 0}, {"color": "#0000ff", "pos": 100}]})),
            "abcdef",
        );
        assert!(
            inks.iter().all(|c| matches!(c, Some(Color::Indexed(_)))),
            "{inks:?}"
        );
        assert!(inks.first() != inks.last(), "{inks:?}");
    }

    #[test]
    fn the_console_keeps_the_plain_name_colour() {
        let _tty = crate::tmuxenv::pretend_client("linux", "/dev/tty1");
        let look = UserLook {
            paint: Some(hs(serde_json::json!({"type": "linear", "angle": 90,
                "stops": [{"color": "#ff0000", "pos": 0}, {"color": "#0000ff", "pos": 100}]}))),
            color: Some("#00ff00".into()),
            ..Default::default()
        };
        let mut m = msg("hi");
        m.user = "abcdef".into();
        let spans = first_span(&m, Some(&look));
        assert_eq!(spans[0].content, "abcdef");
        assert_eq!(
            spans[0].style.fg,
            first_span(&m, None).first().and_then(|_| {
                let plain = UserLook {
                    color: Some("#00ff00".into()),
                    ..Default::default()
                };
                first_span(&m, Some(&plain))[0].style.fg
            })
        );
    }

    #[test]
    fn a_painted_name_is_cut_once_however_often_it_is_drawn() {
        pretend_colorterm(true);
        let paint = hs(serde_json::json!({"type": "linear", "angle": 90,
            "stops": [{"color": "#112233", "pos": 0}, {"color": "#ccddee", "pos": 100}]}));
        let before = crate::paintruns::made();
        for _ in 0..200 {
            name_inks(paint.clone(), "steadyname");
        }
        assert_eq!(crate::paintruns::made() - before, 1);
        pretend_colorterm(false);
    }

    /// `cargo test --release -p heatsync-tui --bin heatsync-tui bench_painted_names -- --ignored --nocapture`:
    /// what a busy screen (60 lines, every name painted) costs to lay out, against the same screen plain.
    #[test]
    #[ignore]
    fn bench_painted_names() {
        pretend_colorterm(true);
        let set = EmoteSet::new();
        let paints: Vec<Paint> = (0..24u32)
            .map(|i| {
                hs(serde_json::json!({"type": "linear", "angle": 90,
                    "stops": [{"color": format!("#{:06x}", 0x101010 + i * 0x090503), "pos": 0},
                              {"color": format!("#{:06x}", 0xf0e0d0 - i * 0x070809), "pos": 100}]}))
            })
            .collect();
        let msgs: Vec<Message> = (0..60)
            .map(|i| {
                let mut m = msg("ok that was actually insane, did you see the clutch");
                m.user = format!("chatter_name{i:02}");
                m
            })
            .collect();
        let painted: Vec<UserLook> = (0..60)
            .map(|i| UserLook {
                paint: Some(paints[i % 24].clone()),
                ..Default::default()
            })
            .collect();
        let plain: Vec<UserLook> = (0..60).map(|_| UserLook::default()).collect();
        let run = |looks: &[UserLook]| {
            let frames = 1000;
            let t = std::time::Instant::now();
            for _ in 0..frames {
                for (i, m) in msgs.iter().enumerate() {
                    let look = Look {
                        user: Some(&looks[i]),
                        ..Look::default()
                    };
                    std::hint::black_box(layout_message(m, &set, EmoteMode::Text, 100, &look));
                }
            }
            t.elapsed().as_secs_f64() * 1000.0 / f64::from(frames)
        };
        let _ = run(&painted);
        let with = run(&painted);
        let without = run(&plain);
        // the same screen, each line also naming two chatters in its words: no tagging, tagged in one
        // colour (what drew before paints reached the words), tagged and painted
        let said: Vec<Message> = (0..60)
            .map(|i| {
                let mut m = msg("gg @chatter_name03 and chatter_name07 that was clean");
                m.user = format!("chatter_name{i:02}");
                m
            })
            .collect();
        let color = |_: Platform, _: &str, _: bool| Some(Color::Red);
        let paint_of = |_: Platform, n: &str, _: bool, whole: &str| {
            Some(crate::paintruns::runs(
                &paints[n.len() % 24],
                whole,
                truecolor(),
            ))
        };
        let words = |tagged: bool, painted: bool| {
            let frames = 1000;
            let t = std::time::Instant::now();
            for _ in 0..frames {
                for (i, m) in said.iter().enumerate() {
                    let look = Look {
                        user: Some(&plain[i]),
                        tagged: tagged.then_some(&color as Tagger),
                        tag_paint: (tagged && painted).then_some(&paint_of as TagPaint),
                        ..Look::default()
                    };
                    std::hint::black_box(layout_message(m, &set, EmoteMode::Text, 100, &look));
                }
            }
            t.elapsed().as_secs_f64() * 1000.0 / f64::from(frames)
        };
        let _ = words(true, true);
        let (w_plain, w_colour, w_paint) =
            (words(false, false), words(true, false), words(true, true));
        eprintln!("BENCH 60 lines naming two chatters: untagged {w_plain:.3} ms; tagged one colour {w_colour:.3} ms; tagged and painted {w_paint:.3} ms; paint cost {:.3} ms", w_paint - w_colour);
        eprintln!("BENCH 60 painted lines per frame: {with:.3} ms; the same lines plain: {without:.3} ms; paint cost {:.3} ms", with - without);
        pretend_colorterm(false);
    }

    #[test]
    fn stream_rows_read_name_words_and_title_in_their_hues() {
        use heatsync_core::{Note, NoteKind};
        let set = EmoteSet::new();
        // a go-live is a green dot and words, a switch the same in cyan, the title after a go-live; an offline is white
        for (kind, what, title, text, hue) in [
            (
                NoteKind::Live,
                "went live — Doom",
                "rip and tear",
                "c_7 ● went live — Doom · rip and tear",
                Color::Green,
            ),
            (
                NoteKind::Live,
                "went live",
                "",
                "c_7 ● went live",
                Color::Green,
            ),
            (
                NoteKind::Category,
                "switched to Doom",
                "",
                "c_7 ● switched to Doom",
                Color::Cyan,
            ),
            // a switch row that somehow holds a title still draws none
            (
                NoteKind::Category,
                "switched to Doom",
                "rip and tear",
                "c_7 ● switched to Doom",
                Color::Cyan,
            ),
            (
                NoteKind::Offline,
                "went offline",
                "",
                "c_7 ◆ went offline",
                Color::White,
            ),
        ] {
            let mut m = msg("");
            m.user = "c_7".into();
            m.color = Some("#00ff00".into());
            m.text = title.into();
            m.note = Some(Note {
                kind,
                what: what.into(),
            });
            let look = Look {
                tag_platform: true,
                ..Look::default()
            };
            let rows = layout_message(&m, &set, EmoteMode::Text, 80, &look);
            assert_eq!(flat(&rows), vec![format!("[T] {text}")]);
            let spans = &rows[0].line.spans;
            let fg = |t: &str| {
                spans
                    .iter()
                    .find(|s| s.content.trim() == t)
                    .map(|s| s.style)
            };
            let name = fg("c_7").unwrap();
            // the exact rgb on truecolor, its nearest 256 index elsewhere (CI has no COLORTERM)
            assert_eq!(name.fg, parse_hex("#00ff00"));
            assert!(name.add_modifier.contains(Modifier::BOLD));
            // the glyph, the verb and the game all wear the hue, none italic or bold
            let words = text.strip_prefix("c_7 ").unwrap();
            let words = words.split(" · ").next().unwrap();
            for w in words.split(' ') {
                let st = fg(w).unwrap_or_else(|| panic!("{w}"));
                assert_eq!(st.fg, Some(hue), "{w}");
                assert!(!st.add_modifier.contains(Modifier::ITALIC), "{w}");
            }
            if !title.is_empty() && kind == NoteKind::Live {
                assert_eq!(fg("·").unwrap().fg, palette::DIM.fg);
                assert_eq!(fg("rip").unwrap().fg, palette::TEXT.fg);
                assert_eq!(fg("tear").unwrap().fg, palette::TEXT.fg);
            }
        }
    }

    #[test]
    fn a_tag_in_a_go_live_title_is_magenta_on_a_black_cutout_because_the_row_is_filled() {
        use heatsync_core::{Note, NoteKind};
        let mut m = msg("");
        m.user = "c_7".into();
        m.text = "ranked #BUNGULATE tonight".into();
        m.note = Some(Note {
            kind: NoteKind::Live,
            what: "went live — Doom".into(),
        });
        let rows = layout_message(&m, &EmoteSet::new(), EmoteMode::Text, 80, &Look::default());
        let sp = &rows[0].line.spans;
        let of = |t: &str| sp.iter().find(|s| s.content.trim() == t).unwrap().style;
        let tag = of("#BUNGULATE");
        assert_eq!(tag.fg, Some(Color::Magenta));
        assert_eq!(tag.bg, Some(Color::Black), "{tag:?}");
        assert!(!tag.add_modifier.contains(Modifier::UNDERLINED));
        assert_ne!(of("ranked").fg, Some(Color::Magenta));
    }

    // the metr.org shape cut on the phone site: a link ending in a #fragment whose first word is followed by a dash
    // (or a `/#/` route, or a dot) is one whole link; a real #tag beside it is still magenta
    const FRAGMENT_LINKS: [&str; 3] = [
        "https://metr.org/blog/2026-12-01-some-post/#executive-summary",
        "https://app.example.org/#/room/ab-cd.ef",
        "https://example.org/a#sec-two.three",
    ];

    fn whole_link_and_tags(rows: &[RowPlan], url: &str) {
        let sp: Vec<&Span> = rows.iter().flat_map(|r| r.line.spans.iter()).collect();
        let link: String = sp
            .iter()
            .filter(|s| s.style.add_modifier.contains(Modifier::UNDERLINED))
            .map(|s| s.content.as_ref())
            .collect();
        assert_eq!(link, url);
        let magenta: Vec<&str> = sp
            .iter()
            .filter(|s| s.style.fg == Some(Color::Magenta))
            .map(|s| s.content.trim())
            .collect();
        assert_eq!(magenta, ["#real"], "{url}");
    }

    #[test]
    fn a_link_with_a_fragment_is_one_whole_link_in_a_line_a_title_and_a_whisper() {
        use heatsync_core::{Note, NoteKind, Tag, TagKind};
        let set = EmoteSet::new();
        for url in FRAGMENT_LINKS {
            let rows = layout_message(
                &msg(&format!("read {url} and #real ok")),
                &set,
                EmoteMode::Text,
                200,
                &Look::default(),
            );
            whole_link_and_tags(&rows, url);
            // a go-live title
            let mut m = msg("");
            m.user = "c_7".into();
            m.text = format!("new post {url} #real");
            m.note = Some(Note {
                kind: NoteKind::Live,
                what: "went live — Doom".into(),
            });
            whole_link_and_tags(
                &layout_message(&m, &set, EmoteMode::Text, 200, &Look::default()),
                url,
            );
            // a whisper
            let mut m = msg(&format!("psst {url} #real"));
            m.tags.push(Tag {
                text: "[whisper \u{25BA} bob]".into(),
                kind: TagKind::Whisper,
            });
            whole_link_and_tags(
                &layout_message(&m, &set, EmoteMode::Text, 200, &Look::default()),
                url,
            );
        }
    }

    #[test]
    fn a_tag_ends_at_the_sites_word_edge_and_a_host_shaped_tail_is_no_link() {
        let set = EmoteSet::new();
        let rows = layout_message(
            &msg("#executive-summary #rust.dev"),
            &set,
            EmoteMode::Text,
            200,
            &Look::default(),
        );
        let sp = &rows[0].line.spans;
        let magenta: Vec<&str> = sp
            .iter()
            .filter(|s| s.style.fg == Some(Color::Magenta))
            .map(|s| s.content.trim())
            .collect();
        assert_eq!(magenta, ["#executive", "#rust"]);
        assert!(sp
            .iter()
            .all(|s| !s.style.add_modifier.contains(Modifier::UNDERLINED)));
    }

    #[test]
    fn a_chat_is_exploding_row_leads_with_a_plain_yellow_volcano_and_a_console_keeps_its_plain_mark(
    ) {
        use heatsync_core::{Note, NoteKind};
        let mut m = msg("");
        m.user = String::new();
        m.note = Some(Note {
            kind: NoteKind::Spike,
            what: "c_7 chat is exploding — 128 msgs/30s (usually ~19)".into(),
        });
        let look = || Look::default();
        let rows = layout_message(&m, &EmoteSet::new(), EmoteMode::Text, 80, &look());
        let t = flat(&rows).remove(0);
        assert_eq!(t, "🌋 c_7 chat is exploding — 128 msgs/30s (usually ~19)");
        for s in rows[0]
            .line
            .spans
            .iter()
            .filter(|s| !s.content.trim().is_empty())
        {
            assert_eq!(s.style.fg, Some(Color::Yellow), "{:?}", s.content);
            assert!(
                !s.style.add_modifier.contains(Modifier::BOLD),
                "{:?}",
                s.content
            );
            assert_eq!(s.style.bg, None);
        }
        let _tty = crate::tmuxenv::pretend_client("linux", "/dev/tty1");
        let rows = layout_message(&m, &EmoteSet::new(), EmoteMode::Text, 80, &look());
        assert!(
            flat(&rows)[0].starts_with("▲ c_7 chat"),
            "{:?}",
            flat(&rows)
        );
    }

    #[test]
    fn a_nameless_or_raid_note_keeps_the_old_shape() {
        use heatsync_core::{Note, NoteKind};
        let set = EmoteSet::new();
        let mut m = msg("");
        m.user.clear();
        m.note = Some(Note {
            kind: NoteKind::Live,
            what: "went live — Doom".into(),
        });
        let rows = layout_message(&m, &set, EmoteMode::Text, 80, &Look::default());
        assert_eq!(flat(&rows), vec!["● went live — Doom"]);
        m.user = "c_7".into();
        m.note = Some(Note {
            kind: NoteKind::Raid,
            what: "raided x".into(),
        });
        let rows = layout_message(&m, &set, EmoteMode::Text, 80, &Look::default());
        assert_eq!(flat(&rows), vec!["⚑ c_7 raided x"]);
    }

    #[test]
    fn short_messages_stay_on_one_row() {
        let set = EmoteSet::new();
        let rows = layout_message(&msg("hi"), &set, EmoteMode::Text, 40, &Look::default());
        assert_eq!(flat(&rows), vec!["u: hi"]);
        assert_eq!(rows[0].h, 1);
    }
}

#[cfg(test)]
mod stack_tests {
    use super::*;
    use heatsync_core::emote::Emote;

    fn em(name: &str, zw: bool) -> Emote {
        Emote {
            name: name.into(),
            url: format!("u/{name}"),
            provider: "7tv".into(),
            id: name.into(),
            animated: false,
            zero_width: zw,
            global: false,
            kind: Default::default(),
            season: None,
            pop: 0,
            real: None,
        }
    }

    #[test]
    fn overlay_groups_onto_base() {
        let set = EmoteSet::from_list([em("GAMBA", false), em("notL", true)]);
        let mut keys = Vec::new();
        each_stack("GAMBA notL", &set, EmoteSet::none(), false, |k| {
            keys.push(k.to_string())
        });
        assert_eq!(keys, vec!["u/GAMBA\nu/notL"]); // one stack, base + overlay
    }

    #[test]
    fn text_breaks_stack() {
        let set = EmoteSet::from_list([em("GAMBA", false), em("KEKW", false)]);
        let mut keys = Vec::new();
        each_stack("GAMBA lol KEKW", &set, EmoteSet::none(), false, |k| {
            keys.push(k.to_string())
        });
        assert_eq!(keys, vec!["u/GAMBA", "u/KEKW"]); // separate, text between
    }

    #[test]
    fn multiple_overlays_stack() {
        let set = EmoteSet::from_list([em("A", false), em("h1", true), em("h2", true)]);
        let mut keys = Vec::new();
        each_stack("A h1 h2", &set, EmoteSet::none(), false, |k| {
            keys.push(k.to_string())
        });
        assert_eq!(keys, vec!["u/A\nu/h1\nu/h2"]);
    }

    #[test]
    fn translated_wide_text_fits_by_display_width() {
        use heatsync_core::i18n;
        // a real translated string from each wide/combining script
        for lc in ["ja", "zh_CN", "ko", "th", "hi"] {
            let text = i18n::entries(lc)
                .into_iter()
                .find(|(k, _)| *k == "draw.manage_empty")
                .map(|(_, v)| v.to_string())
                .unwrap_or_else(|| "チャンネルがありません".into());
            for w in [4u16, 9, 15, 30] {
                let cut = fit(text.clone(), w);
                assert!(
                    UnicodeWidthStr::width(cut.as_str()) <= w as usize,
                    "{lc} {w}"
                );
                let exact = fit_exact(&text, w);
                assert_eq!(
                    UnicodeWidthStr::width(exact.as_str()),
                    w as usize,
                    "{lc} {w}"
                );
            }
        }
        assert_eq!(
            UnicodeWidthStr::width(fit("日本語日本語".to_string(), 7).as_str()),
            6
        );
    }
}

#[cfg(test)]
mod big_tests {
    use super::*;
    use crate::emote::render::{big_key, BIG_H};
    use heatsync_core::emote::Emote;
    use heatsync_core::{Note, NoteKind};

    fn em(name: &str, zw: bool) -> Emote {
        Emote {
            name: name.into(),
            url: format!("u/{name}"),
            provider: "7tv".into(),
            id: name.into(),
            animated: false,
            zero_width: zw,
            global: false,
            kind: Default::default(),
            season: None,
            pop: 0,
            real: None,
        }
    }

    fn set() -> EmoteSet {
        let names = ["Kappa", "Keepo", "PogU", "KEKW", "LUL", "OMEGALUL"];
        let zw = ["RainTime"];
        EmoteSet::from_list(
            names
                .iter()
                .map(|n| em(n, false))
                .chain(zw.iter().map(|n| em(n, true))),
        )
    }

    /// 8x16-pixel cells: a normal square emote is 4x2 cells, a big one 8x4.
    fn store() -> EmoteStore {
        let mut s = EmoteStore::test_store(8, 16);
        for n in ["Kappa", "Keepo", "PogU", "KEKW", "LUL", "OMEGALUL"] {
            let k = format!("u/{n}");
            s.test_ready(&big_key(&k), 8, &[100, 100]);
            s.test_ready(&k, 4, &[100, 100]);
        }
        s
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

    const ON: Look<'static> = Look {
        marks: Marks {
            first: true,
            platform: true,
            badge: true,
            dim: true,
        },
        leg: None,
        yt_tab: ("", ""),
        me: Names::NONE,
        tag_platform: false,
        stamps: false,
        twelve: false,
        seconds: false,
        heat: 0,
        preview: None,
        still: false,
        still_mode: None,
        user: None,
        big_rows: 40,
        badges: None,
        zebra: false,
        under: crate::zebra::Under::Black,
        tagged: None,
        tag_paint: None,
        emoji_small: false,
        reply_plus: None,
    };

    fn plan(m: &Message, s: &EmoteStore, maxw: u16, look: &Look) -> Vec<RowPlan> {
        layout_message(m, &set(), EmoteMode::Term(s), maxw, look)
    }

    /// (row heights, place widths, whether each place is the big variant).
    fn shape(rows: &[RowPlan]) -> (Vec<u16>, Vec<u16>, Vec<bool>) {
        let places = rows.iter().flat_map(|r| &r.places);
        (
            rows.iter().map(|r| r.h).collect(),
            places.clone().map(|p| p.w).collect(),
            places.map(|p| p.key.ends_with("big")).collect(),
        )
    }

    #[test]
    fn an_emote_keeps_the_space_before_it_as_a_word_does() {
        let s = store();
        let rows = plan(&msg("test 4 Kappa Keepo EZ"), &s, 40, &ON);
        let text: String = rows[0]
            .line
            .spans
            .iter()
            .map(|s| s.content.as_ref())
            .collect();
        let cols: Vec<u16> = rows[0].places.iter().map(|p| p.col).collect();
        // "u: test 4" ends at column 9: one space, Kappa's 4 cells, one space, Keepo's 4
        assert_eq!(cols, [10, 15], "{text:?}");
        assert!(text.ends_with(" EZ"), "{text:?}");
        assert_eq!(text.chars().nth(9), Some(' '));
        // the emote that starts the text needs no space of its own: the name's ": " is the gap
        let first = plan(&msg("Kappa hi"), &s, 40, &ON);
        assert_eq!(first[0].places[0].col, 3);
    }

    #[test]
    fn an_emote_only_line_draws_four_rows_tall_and_reserves_its_cells() {
        let s = store();
        let rows = plan(&msg("Kappa"), &s, 40, &ON);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].h, BIG_H);
        assert_eq!(BIG_H, 4);
        let p = &rows[0].places[0];
        assert_eq!(
            (p.col, p.w, p.key.as_str()),
            (3, 8, big_key("u/Kappa").as_str())
        );
        // the cells the image takes are held by spaces: nothing shifts when it decodes
        let text: String = rows[0]
            .line
            .spans
            .iter()
            .map(|s| s.content.as_ref())
            .collect();
        assert_eq!(text, format!("u: {}", " ".repeat(8)));
    }

    #[test]
    fn off_is_todays_rendering() {
        let s = store();
        for text in [
            "Kappa",
            "Kappa Keepo",
            "w! Kappa RainTime",
            "Kappa lol",
            "hi",
        ] {
            let off = plan(&msg(text), &s, 40, &Look::default());
            for r in &off {
                assert!(r.h == 1 || r.h == EMOTE_H, "{text}: {}", r.h);
                assert!(r.places.iter().all(|p| !p.key.ends_with("big")));
                assert!(r.places.iter().all(|p| p.w == 4));
            }
        }
        let off = plan(&msg("Kappa"), &s, 40, &Look::default());
        assert_eq!(shape(&off), (vec![EMOTE_H], vec![4], vec![false]));
    }

    #[test]
    fn five_pictures_are_big_and_six_are_a_wall() {
        let s = store();
        let five = plan(&msg("Kappa Keepo PogU KEKW LUL"), &s, 80, &ON);
        assert_eq!(shape(&five), (vec![BIG_H], vec![8; 5], vec![true; 5]));
        let six = plan(&msg("Kappa Keepo PogU KEKW LUL OMEGALUL"), &s, 80, &ON);
        assert_eq!(shape(&six), (vec![EMOTE_H], vec![4; 6], vec![false; 6]));
    }

    #[test]
    fn a_word_anywhere_keeps_the_line_normal() {
        let s = store();
        for text in [
            "lol Kappa",
            "Kappa lol",
            "Kappa lol Keepo",
            "Kappa! Keepo",
            "@u Kappa",
        ] {
            let (h, w, big) = shape(&plan(&msg(text), &s, 80, &ON));
            assert_eq!(h, vec![EMOTE_H], "{text}");
            assert!(
                w.iter().all(|w| *w == 4) && big.iter().all(|b| !b),
                "{text}"
            );
        }
    }

    #[test]
    fn a_modifier_and_an_overlay_do_not_count() {
        let s = store();
        let mut s2 = store();
        // the stack with its overlay is one picture with its own cached image
        s2.test_ready(&big_key("u/Kappa\nu/RainTime"), 8, &[100]);
        s2.test_ready("u/Kappa\nu/RainTime", 4, &[100]);
        let m = msg("Kappa RainTime w! Keepo");
        let rows = plan(&m, &s2, 80, &ON);
        assert_eq!(shape(&rows).0, vec![BIG_H]);
        assert!(rows[0].places[0].key.starts_with("u/Kappa\nu/RainTime"));
        // no picture for a lone modifier: it is a word, so the line is normal
        assert_eq!(shape(&plan(&msg("w!"), &s, 80, &ON)).0, vec![1]);
    }

    #[test]
    fn emoji_count_as_pictures_and_draw_as_pictures() {
        let mut s = store();
        let emoji = heatsync_core::emoji::layer_url("😂");
        s.test_ready(&big_key(&emoji), 8, &[100]);
        s.test_ready(&emoji, 4, &[100]);
        // an emote and an emoji: two pictures, so both go big
        let rows = plan(&msg("Kappa 😂"), &s, 40, &ON);
        assert_eq!(shape(&rows), (vec![BIG_H], vec![8, 8], vec![true, true]));
        // three emote and four emoji are a wall
        let wall = plan(&msg("Kappa Keepo PogU 😂😂😂😂"), &s, 80, &ON);
        assert_eq!(shape(&wall).0, vec![EMOTE_H]);
        // emoji alone are a big line too
        let alone = plan(&msg("😂😂"), &s, 40, &ON);
        assert_eq!(shape(&alone), (vec![BIG_H], vec![8, 8], vec![true, true]));
    }

    #[test]
    fn a_reply_body_and_a_me_line_draw_big_and_the_context_row_does_not() {
        let s = store();
        let mut r = msg("Kappa");
        r.reply_to = Some("tar".into());
        r.extra.reply_text = "an earlier line".into();
        let rows = plan(&r, &s, 40, &ON);
        assert_eq!(rows.iter().map(|r| r.h).collect::<Vec<_>>(), vec![1, BIG_H]);
        let mut me = msg("Kappa");
        me.extra.action = true;
        assert_eq!(shape(&plan(&me, &s, 40, &ON)).0, vec![BIG_H]);
    }

    #[test]
    fn notices_fills_and_removed_lines_stay_normal() {
        let s = store();
        let mut note = msg("Kappa");
        note.note = Some(Note {
            kind: NoteKind::Notice,
            what: "x".into(),
        });
        let mut sub = msg("Kappa");
        sub.note = Some(Note {
            kind: NoteKind::Sub,
            what: "subbed".into(),
        });
        let mut first = msg("Kappa");
        first.extra.first = true;
        let mut hi = msg("Kappa");
        hi.extra.highlight = true;
        let mut gone = msg("Kappa");
        gone.gone = Some("timed out".into());
        let mut ping = msg("Kappa");
        ping.reply_to = Some("me".into());
        let me = vec!["me".to_string()];
        let pinged = Look {
            me: Names::all(&me),
            ..ON
        };
        for (name, m, look) in [
            ("notice", &note, &ON),
            ("sub", &sub, &ON),
            ("first", &first, &ON),
            ("highlight", &hi, &ON),
            ("removed", &gone, &ON),
            ("aimed at me", &ping, &pinged),
        ] {
            let (h, w, big) = shape(&plan(m, &s, 40, look));
            assert!(h.iter().all(|h| *h != BIG_H), "{name}: {h:?}");
            assert!(
                w.iter().all(|w| *w == 4) && big.iter().all(|b| !b),
                "{name}"
            );
        }
        // the same line, plain, is big
        assert_eq!(shape(&plan(&msg("Kappa"), &s, 40, &ON)).0, vec![BIG_H]);
    }

    #[test]
    fn a_word_wider_than_a_u16_still_splits_into_rows_that_fit() {
        // 65541 columns: as a u16 that is 5, which used to "fit" a 20 column row whole
        let wall = "a".repeat(65_541);
        let mut b = Rows::new(20);
        b.word(&wall, Style::default());
        for r in b.finish() {
            let w: usize = r.line.spans.iter().map(|s| s.width()).sum();
            assert!(w <= 20, "a row of {w} columns");
        }
    }

    #[test]
    fn the_composer_preview_never_draws_big() {
        let s = store();
        let mut b = Rows::new(40);
        layout_text(
            &mut b,
            "Kappa",
            &set(),
            EmoteSet::none(),
            EmoteMode::Term(&s),
        );
        let rows = b.finish();
        assert_eq!(shape(&rows), (vec![EMOTE_H], vec![4], vec![false]));
    }

    #[test]
    fn a_big_emote_still_loading_holds_its_big_footprint() {
        // nothing decoded yet: the layout holds the big square block, name shown in it
        let s = EmoteStore::test_store(8, 16);
        let rows = plan(&msg("Kappa"), &s, 40, &ON);
        assert_eq!(rows[0].h, BIG_H);
        assert!(
            rows[0].places.is_empty(),
            "no image yet, only the held cells"
        );
        let text: String = rows[0]
            .line
            .spans
            .iter()
            .map(|s| s.content.as_ref())
            .collect();
        assert_eq!(UnicodeWidthStr::width(text.as_str()), 3 + 8);
        assert!(text.starts_with("u: Kappa"), "{text:?}");
        // and it is the width the decoded square emote takes, so nothing moves when it lands
        let ready = plan(&msg("Kappa"), &store(), 40, &ON);
        assert_eq!(rows[0].line.width(), ready[0].line.width());
    }

    #[test]
    fn too_narrow_or_too_short_falls_back_to_the_normal_size() {
        let s = store();
        // a big emote (8 cells) cannot stand in a 7 wide pane: the whole line goes normal
        let narrow = plan(&msg("Kappa"), &s, 7, &ON);
        assert_eq!(shape(&narrow), (vec![EMOTE_H], vec![4], vec![false]));
        // a pane only 3 rows tall cannot hold a 4 row emote
        let short = plan(&msg("Kappa"), &s, 40, &Look { big_rows: 3, ..ON });
        assert_eq!(shape(&short).0, vec![EMOTE_H]);
        let fits = plan(&msg("Kappa"), &s, 40, &Look { big_rows: 4, ..ON });
        assert_eq!(shape(&fits).0, vec![BIG_H]);
    }

    #[test]
    fn a_wall_of_big_lines_is_still_capped_by_the_per_message_row_cap() {
        let s = store();
        // five 8-cell emotes in a 20 wide pane wrap onto rows; never more than the cap
        let rows = plan(&msg("Kappa Keepo PogU KEKW LUL"), &s, 20, &ON);
        assert!(rows.len() <= MAX_MSG_ROWS, "{}", rows.len());
        assert!(rows.iter().all(|r| r.line.width() <= 20));
    }

    #[test]
    fn the_text_tier_has_nothing_to_enlarge() {
        let big = layout_message(&msg("Kappa"), &set(), EmoteMode::Text, 40, &ON);
        let off = layout_message(&msg("Kappa"), &set(), EmoteMode::Text, 40, &Look::default());
        assert_eq!(big.len(), 1);
        assert_eq!(big[0].h, 1);
        assert_eq!(big[0].line, off[0].line);
    }

    #[test]
    fn prefetch_asks_for_the_big_image_only_for_a_line_that_draws_big() {
        let keys = |text: &str, big: bool| {
            let mut v = Vec::new();
            each_stack(text, &set(), EmoteSet::none(), big, |k| {
                v.push(k.to_string())
            });
            v
        };
        assert_eq!(keys("Kappa", false), vec!["u/Kappa"]);
        assert_eq!(
            keys("Kappa", true),
            vec!["u/Kappa".to_string(), big_key("u/Kappa")]
        );
        assert_eq!(keys("lol Kappa", true), vec!["u/Kappa"]);
        assert_eq!(keys("Kappa Keepo PogU KEKW LUL OMEGALUL", true).len(), 6);
    }
    #[test]
    fn the_console_takes_no_24_bit_colour_whatever_colorterm_says() {
        // tmux puts COLORTERM=truecolor in every pane, one attached from a console too
        assert!(!rgb_wanted(Some("truecolor"), true));
        assert!(!rgb_wanted(Some("24bit"), true));
        assert!(rgb_wanted(Some("truecolor"), false));
        assert!(rgb_wanted(Some("24bit"), false));
        assert!(!rgb_wanted(Some("256"), false));
        assert!(!rgb_wanted(None, false));
    }

    #[test]
    fn a_terminal_that_lost_colorterm_is_still_known_by_tmux_or_by_its_name() {
        // tmux lists RGB for a client that takes it, whatever the pane's COLORTERM says (a server started
        // from a console, ssh dropping the variable)
        assert!(rgb_known(
            Some("tmux-256color"),
            Some("bpaste,focus,rgb,title")
        ));
        assert!(rgb_known(Some("tmux-256color"), Some("RGB")));
        assert!(!rgb_known(
            Some("tmux-256color"),
            Some("bpaste,focus,title")
        ));
        assert!(!rgb_known(Some("tmux-256color"), None));
        // outside tmux (ssh from foot sends TERM but not COLORTERM)
        for t in [
            "foot",
            "foot-direct",
            "xterm-kitty",
            "alacritty",
            "xterm-direct",
            "wezterm",
        ] {
            assert!(rgb_known(Some(t), None), "{t}");
        }
        for t in [
            "linux",
            "xterm",
            "xterm-256color",
            "screen-256color",
            "tmux-256color",
            "vt100",
        ] {
            assert!(!rgb_known(Some(t), None), "{t}");
        }
        assert!(!rgb_known(None, None));
    }
}

#[cfg(test)]
mod reply_tests {
    use super::*;

    #[test]
    fn a_reply_to_a_youtube_handle_is_a_reply_to_you_with_or_without_the_at() {
        let me = ["somehandle".to_string()];
        for r in ["@SomeHandle", "somehandle", "SOMEHANDLE"] {
            assert!(replies_to_me(Some(r), &me), "{r}");
        }
        for r in ["@", "", "@bob", "somehandlex"] {
            assert!(!replies_to_me(Some(r), &me), "{r}");
        }
        assert!(!replies_to_me(None, &me));
        assert!(!replies_to_me(Some("@"), &["@".to_string()]));
    }
}
