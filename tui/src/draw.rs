use crate::app::{App, Feed, InputMode, Slot};
use crate::backends;
use crate::config::TabPos;
use crate::emote::render::{is_badge_key, PicKind, EMOTE_H};
use crate::layout::{fit, layout_message, EmoteMode, Look, Place, RowPlan};
use crate::palette;
use crate::picbudget::{Budget, Pics, Stills};
use crate::slots::slot_of;
use heatsync_core::edit;
use heatsync_core::emote::EmoteSet;
use heatsync_core::heat::Tier;
use heatsync_core::i18n::{tr, trf};
use heatsync_core::scroll;
use heatsync_core::TabKind;
use heatsync_core::{Channel, Platform};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;
use ratatui_image::Image;
use unicode_width::UnicodeWidthStr;

/// width of the tab column when the bar is vertical (left/right).
const TAB_COL_W: u16 = 16;

pub(crate) fn emote_mode(app: &App) -> EmoteMode<'_> {
    // a tmux session outlives any one client: reattached over mosh or from termux, the graphics escapes
    // probed at startup would just vanish and every emote would be a blank hole. the client tmux shows now
    // decides (see backends.rs): a terminal emulator gets the store, a tty gets the framebuffer, and any
    // other draws emote names, with the images coming straight back when one that can draw is attached.
    match (backends::pick(&app.store, &app.fb), &app.store, &app.fb) {
        (backends::Pick::Term, Some(s), _) => EmoteMode::Term(s),
        (backends::Pick::Fb, _, Some(f)) => EmoteMode::Fb(f),
        _ => EmoteMode::Text,
    }
}

/// a drawn frame as this terminal takes it: colour off, or the console's colours, or the depth it has.
pub(crate) fn settle_frame(buf: &mut ratatui::buffer::Buffer, mode: EmoteMode) {
    // colour off (NO_COLOR, `--color never`): every colour out before anything lowers it
    crate::colour::settle(buf);
    // the console's colours are ours, never left to the kernel's fold
    if crate::zebra::console(mode) {
        crate::conglyph::console_frame(buf);
    } else {
        crate::depth::settle(buf, crate::layout::truecolor());
    }
}

/// the frame's pictures, counted only inside tmux, which keeps them itself (see picbudget.rs).
pub(crate) fn budget(mode: EmoteMode) -> Budget {
    Budget::new(match mode {
        EmoteMode::Term(s) => s.picture_cap(),
        _ => None,
    })
}

/// [`budget`] for a frame of this app: inside tmux the send chips' logos are taken first, so what the box and the chat
/// count is what is left (the one place both the draw and the box's own keys read it from).
pub(crate) fn frame_budget(app: &App, mode: EmoteMode) -> Budget {
    let mut b = budget(mode);
    if b.left().is_some() {
        // the chips are never logos on a cap too short to hold them (`sendchips::ROOM`), so this cannot miss
        b.claim(chip_logos(app, mode));
    }
    b
}

/// does a box holding `pics` pictures stand one row taller on this terminal (see `ui`)? only where a picture on the
/// last row scrolls the screen (`scrolls_on_last_row`); needs a chat row left.
pub(crate) fn lifts(mode: EmoteMode, pics: usize, screen_h: u16) -> bool {
    pics > 0 && matches!(mode, EmoteMode::Term(s) if s.lifts_box()) && screen_h > EMOTE_H + 1
}

/// how many of the box's send chips are drawn as logos this frame (none unless a draft is being typed on a
/// terminal that draws pictures).
pub(crate) fn chip_logos(app: &App, mode: EmoteMode) -> usize {
    if app.mode != InputMode::Insert || !matches!(mode, EmoteMode::Term(_)) {
        return 0;
    }
    crate::composer::lead(app, app.channels.get(app.focus))
        .1
        .len()
}

/// a line's rows with every picture when the budget has room for them all; else with its emotes and its
/// badges as letters when it has room for those; else as words. `lay` lays the line out at a size of
/// pictures, with its video's still (the second argument) or without; `video` = the line links one.
/// the still comes last: only a line that has all its emotes and badges can have it, and only from the
/// pictures the frame has to spare (`stills`), or the one slot a full frame gives the newest (see `ui`).
fn pictured(
    budget: &mut Budget,
    stills: &mut Stills,
    video: bool,
    lay: impl Fn(Pics, bool) -> Vec<RowPlan>,
) -> Vec<RowPlan> {
    let count = |rows: &[RowPlan]| rows.iter().map(|r| r.places.len()).sum::<usize>();
    let tall = |r: &[RowPlan]| r.iter().map(|r| usize::from(r.h)).sum::<usize>();
    // the video's still, under the line however it was dressed: the rows it would take say whether it can be
    // drawn at all (a picture tier, a pane wide enough, one that did not fail): no rows, nothing to give. a
    // line the pictures ran out for (an older one, a history line on load) says its emotes as words and still
    // has its still, from the picture the frame kept for the newest video (see `ui`)
    let with_still = |stills: &mut Stills, pics: Pics, rows: Vec<RowPlan>| {
        if video {
            let with = lay(pics, true);
            if tall(&with) > tall(&rows) && stills.grant() {
                return with;
            }
        }
        rows
    };
    if !budget.open() {
        return with_still(stills, Pics::Words, lay(Pics::Words, false));
    }
    // the badges as pictures too, where the pictures are not short (or this line is among the newest few)
    let top = if budget.badges_as_pictures() {
        Pics::Full
    } else {
        Pics::Letters
    };
    let rows = lay(top, false);
    let n = count(&rows);
    if budget.fits(n) {
        budget.take(n);
        if n > 0 {
            budget.lined();
        }
        return with_still(stills, top, rows);
    }
    let held = if top == Pics::Letters {
        rows
    } else {
        lay(Pics::Letters, false)
    };
    if budget.take(count(&held)) {
        budget.lined();
        with_still(stills, Pics::Letters, held)
    } else {
        with_still(stills, Pics::Words, lay(Pics::Words, false))
    }
}

pub(crate) fn ui(f: &mut Frame, app: &App) {
    app.chat_body.set(Rect::default());
    app.hits.borrow_mut().clear();
    let mode = emote_mode(app);
    // inside tmux one cap counts every picture on screen: what is being typed takes its pictures
    // first (the preview, then the `:` list), the chat the rest
    let mut budget = frame_budget(app, mode);
    // wysiwyg box: while composing, an emote of the draft is its picture where its word stands, and the
    // box grows to hold it. one row (and zero cost) when the draft holds none: the box always sits on
    // the window's last rows, in every mode, with nothing empty under it.
    let pics = crate::boxpics::pictures(app, mode, &mut budget);
    // the box's picture stands at its word's place, inside the bar, and the bar is the window's last row:
    // foot, xterm, contour, wezterm, iterm2 and mlterm leave the cursor on a picture's last row, so nothing
    // scrolls (emote/lastrow.rs). where one does (tmux drawing sixel itself, a terminal nobody checked) the
    // box stands one row taller: the picture is in the rows above, its text row stays the window's last row
    let lifted = lifts(mode, pics.len(), f.area().height);
    let box_h = if pics.is_empty() && !crate::boxemoji::tall(app, mode) {
        crate::composer::height(app, f.area().width, f.area().height)
    } else {
        EMOTE_H + u16::from(lifted)
    };
    let list_h = app.tab_pick.as_ref().map_or(0, |p| p.height());
    let [main, list, footer] = Layout::vertical([
        Constraint::Min(0),
        Constraint::Length(list_h),
        Constraint::Length(box_h),
    ])
    .areas(f.area());
    if let Some(p) = &app.tab_pick {
        let marker = app.line_set().marker(&app.inventory);
        draw_pick(
            f,
            list,
            p,
            app.line_set(),
            mode,
            &mut budget,
            &Said {
                mark: &marker,
                source: &|e| Some(app.line_set().source_of(e, &app.inventory)),
            },
        );
    }
    if let (InputMode::Pick, Some(p)) = (app.mode, &app.picker) {
        f.render_widget(Paragraph::new(p.lines(main.width, main.height)), main);
        draw_footer(f, footer, app, app.channels.len(), &pics);
        return;
    }

    if let InputMode::Keys(at) = app.mode {
        let at = at.min(crate::keyhelp::max_scroll(main.width, main.height));
        f.render_widget(
            Paragraph::new(crate::keyhelp::lines(main.width, at, main.height)),
            main,
        );
        draw_footer(f, footer, app, app.channels.len(), &pics);
        return;
    }

    if app.mode == InputMode::Tour {
        f.render_widget(
            Paragraph::new(crate::tour::lines(app, main.width, main.height)),
            main,
        );
        draw_footer(f, footer, app, app.channels.len(), &pics);
        return;
    }

    if app.mode == InputMode::Settings {
        f.render_widget(
            Paragraph::new(crate::settings::lines(app, main.width, main.height)),
            main,
        );
        draw_footer(f, footer, app, app.channels.len(), &pics);
        return;
    }

    if app.mode == InputMode::FollowEvents {
        f.render_widget(
            Paragraph::new(crate::followevents::lines(app, main.width, main.height)),
            main,
        );
        draw_footer(f, footer, app, app.channels.len(), &pics);
        return;
    }

    if let (InputMode::Card, Some(c)) = (app.mode, &app.card) {
        let lines = match &c.log {
            Some(l) => l.lines(main.width, main.height),
            None => {
                let look = crate::card::name_look(app, c);
                crate::card::lines(c, main.width, look.as_deref())
            }
        };
        f.render_widget(Paragraph::new(lines), main);
        draw_footer(f, footer, app, app.channels.len(), &pics);
        return;
    }

    if let (InputMode::Emotes, Some(l)) = (app.mode, &app.emote_list.open) {
        f.render_widget(Paragraph::new(l.lines(main.width, main.height)), main);
        draw_footer(f, footer, app, app.channels.len(), &pics);
        return;
    }

    if let (InputMode::Sets, Some(l)) = (app.mode, &app.special.sets) {
        f.render_widget(Paragraph::new(l.lines(main.width, main.height)), main);
        draw_footer(f, footer, app, app.channels.len(), &pics);
        return;
    }

    if let (InputMode::Archive, Some(l)) = (app.mode, &app.archive) {
        f.render_widget(Paragraph::new(l.lines(main.width, main.height)), main);
        draw_footer(f, footer, app, app.channels.len(), &pics);
        return;
    }

    if app.mode == InputMode::Convos {
        let rows = crate::convos::lines(app, main.width, main.height);
        f.render_widget(Paragraph::new(rows), main);
        draw_footer(f, footer, app, app.channels.len(), &pics);
        return;
    }

    if let (InputMode::Panel, Some(l)) = (app.mode, &app.panel.open) {
        f.render_widget(Paragraph::new(l.lines(main.width, main.height)), main);
        draw_footer(f, footer, app, app.channels.len(), &pics);
        return;
    }

    if matches!(
        app.mode,
        InputMode::Manage | InputMode::SlotPick | InputMode::SlotEdit(_)
    ) {
        draw_manage(f, main, app);
        draw_footer(f, footer, app, app.channels.len(), &pics);
        return;
    }

    if app.channels.is_empty() {
        f.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(format!("  {} ", tr("draw.no_channels_press")), palette::DIM),
                Span::styled("o", palette::HEAD),
                Span::styled(format!(" {}", tr("draw.to_join_one")), palette::DIM),
            ])),
            main,
        );
        draw_footer(f, footer, app, 0, &pics);
        return;
    }

    // carve the tab bar out of `main` according to the configured position.
    let (tabs, chat) = match app.tab_pos {
        TabPos::Top => {
            let a = Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).split(main);
            (a[0], a[1])
        }
        TabPos::Bottom => {
            let a = Layout::vertical([Constraint::Min(0), Constraint::Length(1)]).split(main);
            (a[1], a[0])
        }
        TabPos::Left => {
            let a =
                Layout::horizontal([Constraint::Length(TAB_COL_W), Constraint::Min(0)]).split(main);
            (a[0], a[1])
        }
        TabPos::Right => {
            let a =
                Layout::horizontal([Constraint::Min(0), Constraint::Length(TAB_COL_W)]).split(main);
            (a[1], a[0])
        }
    };

    draw_tabs(f, tabs, app);
    draw_active_with(f, chat, app, mode, budget);
    draw_footer(f, footer, app, app.channels.len(), &pics);
}

/// what a list row says of its emote beside the name: who sees it (a letter) and where it comes from.
struct Said<'a> {
    mark: &'a dyn Fn(&heatsync_core::emote::Emote) -> Option<char>,
    source: &'a dyn Fn(&heatsync_core::emote::Emote) -> Option<String>,
}

/// the list above the box. the `:` emote list wears each emote's picture (one row tall, like a badge) in
/// a slot kept blank until it is ready; any other list, a text-only terminal, or a list the picture
/// budget has no room for, is just its rows.
fn draw_pick(
    f: &mut Frame,
    area: Rect,
    p: &crate::tablist::Pick,
    set: &EmoteSet,
    mode: EmoteMode,
    budget: &mut Budget,
    said: &Said,
) {
    let pic = mode
        .badge_cells()
        .filter(|_| !p.pic_names().is_empty() && budget.claim(p.window().1));
    // who sees the emote of each row when it is sent here: the letter after its name
    let names = p.emote_names();
    let mark = |i: usize| {
        let name = names.get(i)?;
        let e = p.alt_at(i).or_else(|| set.get(name))?;
        (said.mark)(e)
    };
    // where the emote of each row comes from, in core's words
    let source = |i: usize| {
        let name = names.get(i)?;
        let e = p.alt_at(i).or_else(|| set.get(name))?;
        (said.source)(e)
    };
    f.render_widget(
        Paragraph::new(p.lines_with(area.width, pic.unwrap_or(0), &mark, &source)),
        area,
    );
    let Some(w) = pic else {
        return;
    };
    let (first, rows) = p.window();
    for (n, name) in p.pic_names().iter().skip(first).take(rows).enumerate() {
        let Some(e) = p.alt_at(first + n).or_else(|| set.get(name)) else {
            continue;
        };
        let key = crate::emote::render::badge_key(&e.url);
        if mode.cells(&key) != Some(w) {
            continue;
        }
        let row = Rect {
            y: area.y + n as u16,
            height: 1,
            ..area
        };
        draw_planned(
            f,
            mode,
            row,
            row.y,
            Line::default(),
            &[Place { col: 1, w, key }],
            1,
        );
    }
}

/// the channel tab bar — horizontal row (top/bottom) or vertical list (left/right).
pub(crate) fn draw_tabs(f: &mut Frame, area: Rect, app: &App) {
    let tab_style = |i: usize, ch: &Channel| {
        if i == app.focus {
            palette::TAG
        } else {
            palette::tab(ch.kind, ch.unread())
        }
    };

    if app.tab_pos.is_vertical() {
        let top = crate::tabwin::first(app.channels.len(), app.focus, area.height as usize);
        for (i, ch) in app.channels.iter().enumerate().skip(top) {
            let row_y = (i - top) as u16;
            if row_y >= area.height {
                break;
            }
            let style = tab_style(i, ch);
            let spans = if ch.kind.is_special() {
                vec![Span::styled(
                    fit(format!(" {} ", ch.label()), area.width),
                    style,
                )]
            } else {
                crate::tablabel::spans(
                    &crate::tablabel::Label {
                        name: ch.label(),
                        count: &app
                            .tab_counter
                            .text(i == app.focus, ch.unread_count(), ch.heat),
                        live: app.live_tabs.has(ch),
                    },
                    Some(area.width),
                    style,
                )
            };
            let row = Rect {
                x: area.x,
                y: area.y + row_y,
                width: area.width,
                height: 1,
            };
            f.render_widget(Paragraph::new(Line::from(spans)), row);
        }
    } else {
        let mut tabs: Vec<Vec<Span>> = Vec::new();
        for (i, ch) in app.channels.iter().enumerate() {
            let style = tab_style(i, ch);
            let mut spans = Vec::new();
            if ch.kind.is_special() {
                spans.push(Span::styled(format!(" {} ", ch.label()), style));
            } else {
                spans.extend(crate::tablabel::spans(
                    &crate::tablabel::Label {
                        name: ch.label(),
                        count: &app
                            .tab_counter
                            .text(i == app.focus, ch.unread_count(), ch.heat),
                        live: app.live_tabs.has(ch),
                    },
                    None,
                    style,
                ));
            }
            // the desktop app ends every tab with a white line
            spans.push(Span::styled("\u{2502}", palette::TAB_SEP));
            tabs.push(spans);
        }
        // a bar longer than the row shows whole tabs around the focused one, `‹` / `›` at a cut end
        let widths: Vec<usize> = tabs
            .iter()
            .map(|t| t.iter().map(|s| s.content.width()).sum())
            .collect();
        let (from, to) = crate::tabwin::window(&widths, app.focus, area.width as usize);
        // the speed of the chat in front, at the right end: only when every tab is on the row and
        // there is room left over (a cut bar means the row is full)
        let speed = (from == 0 && to == widths.len())
            .then(|| {
                let lines = app.channels[app.focus]
                    .rate
                    .per_minute(crate::clock::now_ms().unsigned_abs());
                crate::tablabel::rate(lines, widths.iter().sum(), area.width as usize)
            })
            .flatten();
        let mut spans = Vec::new();
        if from > 0 {
            spans.push(Span::styled("\u{2039}", palette::DIM));
        }
        spans.extend(tabs.drain(from..to).flatten());
        if to < widths.len() {
            spans.push(Span::styled("\u{203a}", palette::DIM));
        }
        f.render_widget(Paragraph::new(Line::from(spans)), area);
        if let Some((span, w)) = speed {
            let at = Rect {
                x: area.x + area.width - w,
                width: w,
                ..area
            };
            f.render_widget(Paragraph::new(Line::from(span)), at);
        }
    }
}

/// [`draw_active_with`] with the whole picture budget: the chat alone, as the tests draw it.
#[cfg(test)]
pub(crate) fn draw_active(f: &mut Frame, area: Rect, app: &App, mode: EmoteMode) {
    draw_active_with(f, area, app, mode, budget(mode));
}

/// the active channel: its pin and prediction rows when there are any, then its chat. messages with a ready emote
/// occupy EMOTE_H rows (text on the bottom row, emote painted across the block),
/// so emotes render big without colliding with neighbouring lines. bottom-anchored.
/// `budget`: the pictures the frame has left for it.
fn draw_active_with(f: &mut Frame, area: Rect, app: &App, mode: EmoteMode, budget: Budget) {
    let ch = &app.channels[app.focus];
    let pin = ch.visible_pin();
    let pred = crate::prednet::login_of(ch)
        .filter(|_| app.events.get(heatsync_core::events::Switch::Pred))
        .and_then(|l| app.preds.shown(&l, crate::clock::now_secs() as i64));
    let [pinrow, predrow, body] = Layout::vertical([
        Constraint::Length(u16::from(pin.is_some())),
        Constraint::Length(u16::from(pred.is_some())),
        Constraint::Min(0),
    ])
    .areas(area);
    if let Some(p) = pin {
        let line = fit(format!("◉ {}: {}", p.user, p.text), pinrow.width);
        f.render_widget(
            Paragraph::new(Line::from(Span::styled(line, palette::DIM_TAG))),
            pinrow,
        );
    }
    if let Some((r, id)) = pred {
        f.render_widget(
            Paragraph::new(crate::predrow::line(&r, predrow.width)),
            predrow,
        );
        // the × is a click target: this prediction's id, on the row's last two cells
        if app.mouse && predrow.width > crate::predrow::CLOSE_W {
            app.hits.borrow_mut().push(crate::mouse::Hit {
                y: predrow.y,
                x0: predrow.right() - crate::predrow::CLOSE_W,
                x1: predrow.right(),
                what: crate::mouse::What::ClosePred(id.to_string()),
            });
        }
    }
    if body.height == 0 || body.width == 0 {
        return;
    }
    // a video on the console takes the top of the chat; the chat keeps the rest
    let body = carve_video(f, body, mode);

    let cap = body.height as usize;
    // plan visible messages newest-first, honouring per-message height (wrapped
    // rows + emote rows). the view ends at the live tail, the message cursor or
    // the scrollback position. layout stops the moment the pane is full: nothing
    // outside the viewport is ever laid out or drawn.
    // live: the newest line sits at the bottom. with the message cursor up, the
    // cursor's line does — only the lines from there up are ever laid out.
    app.view_h.set(body.height);
    app.chat_body.set(body);
    let cursor_on = app.mode == InputMode::Cursor;
    // a visual range in the cursor: every line of it wears the cursor's plate, and its newest line sits
    // at the bottom (the cursor may be at its top) while the whole range fits; a taller one follows the cursor
    let range = crate::input::range_bounds(app).filter(|_| cursor_on);
    let end = if let Some((_, hi)) = range.filter(|(lo, hi)| hi - lo < cap) {
        hi + 1
    } else if cursor_on {
        scroll::index_of(ch.seq, ch.messages.len(), app.cursor).map_or(0, |i| i + 1)
    } else if let Some(at) = ch.view {
        // scrolled back: the line parked on stays at the bottom while new ones land below it
        scroll::index_of(ch.seq, ch.messages.len(), at).map_or(0, |i| i + 1)
    } else {
        ch.messages.len()
    };
    // the number of a row's channel among its platform's in this tab: `[T2]` (a lone channel wears none)
    let leg_no = |p: Platform, room: &str| ch.leg_no(p, room);
    // the tab's youtube channel and the video it is on now: where a youtube logo with no video of its own links
    let yt_chan = ch
        .subs()
        .find(|(p, _)| *p == Platform::Youtube)
        .map_or("", |(_, n)| n);
    let yt_video = app
        .refresh
        .yt_video
        .get(&yt_chan.to_ascii_lowercase())
        .map_or("", String::as_str);
    let yt_tab = (yt_chan, yt_video);
    // a tagged name wears the colour that chatter's own row does (same lookup, same rule); a
    // stranger's tag takes the steady colour made from the name, and the real one once they speak
    let tagged = |p: Platform, name: &str, at: bool| {
        let Some(h) = crate::paintoff::heard(app, ch, p, name, at) else {
            return at.then(|| {
                // twitch's own colour for a tag nobody here has spoken as: asked for after this draw, read when it lands
                let chat = (p == Platform::Twitch).then(|| {
                    app.special.follow.note(name);
                    app.special.follow.login_color(name)
                });
                let look = app.paints.look_for(None, name, false);
                crate::layout::name_color(p, name, chat.flatten(), look.as_deref())
            });
        };
        let look = app
            .paints
            .look_for(h.uid.as_deref(), &h.user, h.color.is_some());
        Some(crate::layout::name_color(
            p,
            &h.user,
            h.color.as_deref(),
            look.as_deref(),
        ))
    };
    // a tagged name whose chatter has a paint shown here wears it (hidden paints and the 7tv switch cut it, as on their own row)
    let tag_paint = |p: Platform, name: &str, at: bool, whole: &str| {
        crate::paintoff::shown_paint(app, ch, p, name, at)
            .map(|pa| crate::paintruns::runs(pa, whole, crate::layout::truecolor()))
    };
    let find = app.search.on.as_ref();
    let thread = crate::thread::ids(app);
    // the lines this view shows at all: not hidden, a match while searching, in the chain in a thread
    let shown = |m: &heatsync_core::Message| {
        !heatsync_core::filter::hidden(m)
            && find.is_none_or(|f| f.test(m))
            && thread
                .as_ref()
                .is_none_or(|t| m.id.as_deref().is_some_and(|i| t.contains(i)))
    };
    // one message as its rows; `cursor` = the message cursor sits on it, `pics` = which of its pictures
    // it may have (inside tmux the pictures are counted, see picbudget.rs)
    let rows_of =
        |m: &heatsync_core::Message, cursor: bool, pics: Pics, still: bool| -> Vec<RowPlan> {
            // a muted sender's line keeps its name and time; the words and pictures go
            let stripped;
            let m = if heatsync_core::filter::muted(m) {
                stripped = heatsync_core::Message {
                    text: String::new(),
                    emotes: None,
                    reply_to: None,
                    ..m.clone()
                };
                &stripped
            } else {
                m
            };
            // streamer mode: a whisper or dm keeps who and when, the words are held back
            let held;
            let m = if app.alerts.streamer && crate::quiet::private(m) {
                held = crate::quiet::held(m);
                &held
            } else {
                m
            };
            // a stream row names the streamer: colour + paint resolved here, every
            // frame, so a source that lands later restyles it.
            // a line that came with no sender id (a backfilled one) is the same person as their line that did:
            // the tab's name book knows the id, so the paint, plus mark and badges follow the name
            let uid = crate::feed::sender_uid(ch, m);
            let user = if crate::streamrow::is_row(m) {
                Some(std::borrow::Cow::Owned(crate::streamrow::look(
                    m,
                    &app.paints,
                    &app.special.follow,
                    &app.seen,
                )))
            } else {
                app.paints.look_for(uid, &m.user, m.color.is_some())
            };
            let preview = app
                .previews
                .active(app.alerts.streamer)
                .then(|| app.previews.row_for(&m.text))
                .flatten();
            // a chatter whose paint is hidden here draws with a plain name (their picked colour stays)
            let hide = crate::paintoff::is_hidden(app, uid);
            let user = crate::paintoff::unpainted(user, hide, !app.show.seventv);
            // a plus member the line answers wears their `H` after the name on the reply row
            let reply_plus = m.reply_to.as_deref().and_then(|r| {
                let uid = crate::paintoff::heard(app, ch, m.platform, r, true)?
                    .uid
                    .as_deref()?;
                app.paints.cached(uid)?.plus_months()
            });
            let mut rows = layout_message(
                m,
                crate::titleemotes::row_set(app, app.focus, m),
                if pics == Pics::Words {
                    EmoteMode::Text
                } else {
                    mode
                },
                body.width,
                &Look {
                    marks: app.marks,
                    me: app.names(),
                    tag_platform: ch.merged(),
                    leg: Some(&leg_no),
                    yt_tab,
                    stamps: app.stamps || ch.kind == TabKind::ModLog,
                    twelve: app.twelve,
                    seconds: app.stamp_seconds,
                    preview: preview.as_deref(),
                    still,
                    still_mode: still.then_some(mode),
                    heat: if app.marks.badge && m.platform == heatsync_core::Platform::Twitch {
                        app.heat.score(&m.user)
                    } else {
                        0
                    },
                    user: user.as_deref(),
                    big_rows: if app.big_lines { body.height } else { 0 },
                    zebra: app.zebra,
                    under: Default::default(),
                    badges: app.badges.on().then_some(crate::badgepics::BadgeView {
                        pics: &app.badges,
                        ch,
                        held: pics == Pics::Letters,
                    }),
                    tagged: Some(&tagged),
                    tag_paint: Some(&tag_paint),
                    emoji_small: app.emoji_small,
                    reply_plus,
                },
            );
            if let Some(f) = find {
                for r in rows.iter_mut() {
                    r.line.spans = f.light(std::mem::take(&mut r.line.spans));
                }
            }
            if cursor {
                crate::plate::lay(&mut rows);
            }
            rows
        };
    // who a line is from, for the clicks; a muted line's words are gone, so are its links
    let who_of = |m: &heatsync_core::Message| {
        owner(app, m).map(|(p, u, t)| {
            let text = if heatsync_core::filter::muted(m) {
                String::new()
            } else {
                t
            };
            (p, u, text, crate::emote::logo::link_of(m, yt_tab))
        })
    };
    // where reading stopped: one red rule under the last line read, when a newer line is on screen.
    // by the line's own place in the tab, so a hidden line on either side never moves it.
    let read_at = (find.is_none() && thread.is_none())
        .then_some(ch.read)
        .flatten()
        .and_then(|a| scroll::index_of(ch.seq, ch.messages.len(), a));
    // does the line link a video whose still it may show (`link_previews` is on, and not in streamer mode)
    let stills_on = app.previews.active(app.alerts.streamer) && mode.cell_px().is_some();
    let video = |m: &heatsync_core::Message| stills_on && crate::still::may_link_youtube(&m.text);
    // the chat laid out newest-first into the pane, from the pictures `budget` has: one look at the frame
    let lay_frame = |mut budget: Budget, stills: &mut Stills| {
        let mut plan: Vec<Vec<RowPlan>> = Vec::new();
        // who each planned message is from, for the clicks (only kept while the mouse is on)
        let mut whos: Vec<Option<Who>> = Vec::new();
        let mut partial = false;
        let mut used = 0usize;
        let mut rule_open = read_at.is_some();
        // the newest line planned so far and the one planned last, by their place in the tab
        let mut newest: Option<usize> = None;
        let mut last: Option<usize> = None;
        let mut full = false;
        for (i, m) in ch
            .messages
            .range(..end)
            .enumerate()
            .rev()
            .filter(|(_, m)| shown(m))
        {
            // the first line at or before the mark: the rule goes under it when the line planned before
            // it is newer than the mark
            if rule_open && read_at.is_some_and(|r| i <= r && last.is_some_and(|n| n > r)) {
                rule_open = false;
                if used >= cap {
                    full = true;
                    break;
                }
                plan.push(vec![crate::pager::read_rule(body.width)]);
                whos.push(None);
                used += 1;
            }
            newest.get_or_insert(i);
            last = Some(i);
            let picked = range.is_some_and(|(lo, hi)| (lo..=hi).contains(&i));
            let rows = pictured(&mut budget, stills, video(m), |pics, still| {
                rows_of(m, cursor_on && (plan.is_empty() || picked), pics, still)
            });
            let h: usize = rows.iter().map(|r| r.h as usize).sum();
            if used + h > cap {
                // the message that crosses the top edge keeps its tail: the whole rows that fit, never a cut
                // picture row. it is not a whole message, so a page step never counts it, and it has no name
                // or links to click (its head is not on screen).
                let rows = tail(rows, cap - used);
                if !rows.is_empty() {
                    used += rows.iter().map(|r| r.h as usize).sum::<usize>();
                    whos.push(None);
                    plan.push(rows);
                    partial = true;
                }
                full = true;
                break;
            }
            used += h;
            whos.push(who_of(m));
            plan.push(rows);
        }
        plan.reverse();
        whos.reverse();
        // the cursor, a search hit or a thread near the oldest line: the lines above did not fill the
        // pane, so the ones under it show too. a pane is never left half empty while lines exist.
        if !full {
            for (i, m) in ch
                .messages
                .range(end..)
                .enumerate()
                .map(|(k, m)| (end + k, m))
                .filter(|(_, m)| shown(m))
            {
                let rows = pictured(&mut budget, stills, video(m), |pics, still| {
                    rows_of(m, false, pics, still)
                });
                let h: usize = rows.iter().map(|r| r.h as usize).sum();
                // the mark is on the line above this one (the cursor's own, or one under it): the rule goes between
                let rule =
                    rule_open && read_at.is_some_and(|r| i > r && newest.is_some_and(|n| n <= r));
                if used + h + usize::from(rule) > cap {
                    break;
                }
                if rule {
                    rule_open = false;
                    plan.push(vec![crate::pager::read_rule(body.width)]);
                    whos.push(None);
                    used += 1;
                }
                used += h;
                newest = Some(i);
                whos.push(who_of(m));
                plan.push(rows);
            }
        }
        (plan, whos, used, partial, budget)
    };
    // a video's still comes after every emote and badge: where the frame's pictures are counted (tmux's
    // own sixel) the chat is laid out once with no stills to see what it leaves, and again with that for
    // them (a full frame gives up one picture for the newest still). every other tier has no cap: one
    // look, every still that can be drawn.
    let capped = budget.left().is_some();
    let mut stills = if stills_on && !capped {
        Stills::unlimited()
    } else {
        Stills::none()
    };
    let mut laid = lay_frame(budget.clone(), &mut stills);
    // the pictures ran out: emotes first (see `Budget::emotes_first`), the whole frame again
    let budget = if capped && laid.4.left() == Some(0) {
        let tight = budget.emotes_first();
        stills = Stills::none();
        laid = lay_frame(tight.clone(), &mut stills);
        tight
    } else {
        budget
    };
    if stills_on && capped && stills.turned_away() > 0 {
        laid = match laid.4.left().filter(|&n| n > 0) {
            Some(spare) => lay_frame(budget, &mut Stills::of(Some(spare))),
            // a busy chat holds every picture the cap allows: the newest still takes ONE of them, from the
            // oldest lines on the screen (they wear letters or words a line sooner). left to what a full
            // frame has spare, a link in a lively room never had its still.
            None => {
                let mut room = budget;
                if room.claim(1) {
                    lay_frame(room, &mut Stills::of(Some(1)))
                } else {
                    laid
                }
            }
        };
    }
    let (plan, whos, used, partial, _) = laid;
    // whole messages only: a page step must never skip the hidden head of the partial one
    app.page_fit.set((plan.len() - usize::from(partial)).max(1));

    let mut y = body.y + (cap - used) as u16; // bottom-anchor
    for (rows, who) in plan.into_iter().zip(whos) {
        if app.mouse || app.hints {
            let at: Vec<(u16, &Line)> = rows
                .iter()
                .scan(y, |y, r| {
                    let text_row = *y + r.h - 1;
                    *y += r.h;
                    Some((text_row, &r.line))
                })
                .collect();
            if let Some((p, u, text, watch)) = who.as_ref() {
                let named = (!u.is_empty()).then_some((*p, u.as_str()));
                let mut hits = app.hits.borrow_mut();
                hits.extend(crate::mouse::marks(&at, named, text));
                // youtube's logo is a link to the line's video: a click on its cells opens it
                if let Some(url) = watch {
                    let spots: Vec<(u16, &[Place])> = at
                        .iter()
                        .zip(&rows)
                        .map(|((y, _), r)| (*y, r.places.as_slice()))
                        .collect();
                    hits.extend(crate::mouse::logo_hit(&spots, url));
                }
            }
        }
        for row in rows {
            draw_planned(f, mode, body, y, row.line, &row.places, row.h);
            y += row.h;
        }
    }
    if app.hints {
        crate::hints::draw(f.buffer_mut(), body, &app.hits.borrow());
    }
    // a follows view with nobody in it, or a whispers tab with no login, says so on the first line
    if let Some(say) = crate::feedview::empty(app).or_else(|| crate::convos::signed_out(app)) {
        let top = Rect::new(body.x, body.y, body.width, 1);
        f.render_widget(Paragraph::new(fit(say.to_string(), top.width)), top);
    }
}

/// the last rows of a message that fit in `room` cells: whole planned rows only, so a picture row is
/// never cut. empty when not even the last row fits.
fn tail(rows: Vec<RowPlan>, room: usize) -> Vec<RowPlan> {
    let mut acc = 0usize;
    let mut keep = 0usize;
    for r in rows.iter().rev() {
        if acc + r.h as usize > room {
            break;
        }
        acc += r.h as usize;
        keep += 1;
    }
    let from = rows.len() - keep;
    rows.into_iter().skip(from).collect()
}

/// who a line is from, for the clicks: its platform, name, words, and the video its youtube logo opens
type Who = (Platform, String, String, Option<String>);

/// who a line is from and what it says, kept for the clicks on its name and links (none while the mouse is off).
fn owner(app: &App, m: &heatsync_core::Message) -> Option<(Platform, String, String)> {
    (app.mouse || app.hints).then(|| (m.platform, m.user.clone(), m.text.clone()))
}

/// `chars[range]` as spans: `base` up to char `over`, red from there on.
pub(crate) fn runs(
    chars: &[char],
    range: std::ops::Range<usize>,
    over: usize,
    base: Style,
) -> Vec<Span<'static>> {
    let cut = over.clamp(range.start, range.end);
    [(range.start..cut, base), (cut..range.end, palette::OVER)]
        .into_iter()
        .filter(|(r, _)| !r.is_empty())
        .map(|(r, st)| Span::styled(chars[r].iter().collect::<String>(), st))
        .collect()
}

/// draw one planned row: the text line on the bottom row of its block, then the
/// reserved emote cells (image inline, or NBSP + framebuffer queue). shared by
/// the chat body and the composer preview.
pub(crate) fn draw_planned(
    f: &mut Frame,
    mode: EmoteMode,
    area: Rect,
    y: u16,
    line: Line,
    places: &[Place],
    h: u16,
) {
    draw_planned_at(f, mode, area, y, line, places, h, y + h - 1);
}

/// [`draw_planned`] with the text row somewhere other than the block's bottom row: the pictures stand across
/// rows `y..y + h` and the line on `text_y` (the box lifts its pictures one row off the screen's last row).
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_planned_at(
    f: &mut Frame,
    mode: EmoteMode,
    area: Rect,
    y: u16,
    line: Line,
    places: &[Place],
    h: u16,
    text_y: u16,
) {
    let plated = line.style == crate::plate::PLATE;
    // a row's own background (stripe, fill, the cursor's plate) runs the pane's full width, over every
    // row of the block
    if line.style.bg.is_some() {
        f.buffer_mut().set_style(
            Rect {
                x: area.x,
                y,
                width: area.width,
                height: h,
            },
            line.style,
        );
    }
    f.render_widget(
        Paragraph::new(line),
        Rect {
            x: area.x,
            y: text_y,
            width: area.width,
            height: 1,
        },
    );
    for p in places {
        let x = area.x + p.col;
        // a badge (one row) and an emoji (its own rows) sit on the text row, whatever the row's height
        let on_text = crate::emote::emojikey::parse(&p.key)
            .map(|(_, rows)| rows)
            .or(is_badge_key(&p.key).then_some(1));
        let (y, h) = match on_text {
            Some(rows) => (text_y + 1 - rows.min(h), rows.min(h)),
            None => (y, h),
        };
        match mode {
            EmoteMode::Term(store) => {
                if let Some(proto) = store.frame(&p.key) {
                    let rect = Rect {
                        x,
                        y,
                        width: p.w,
                        height: h,
                    };
                    match store.pic_kind(&p.key) {
                        PicKind::Blit => {
                            // NBSP cells diff like text; the sixel itself is queued
                            // and written once, after the text (see emote/blit.rs).
                            fill_nbsp(f, rect);
                            // the colour the cell will have once the frame is settled (a 256-colour terminal never sees 24-bit)
                            let bg = crate::depth::lowered(
                                f.buffer_mut()[(rect.x, rect.y)].bg,
                                crate::layout::truecolor(),
                            );
                            store.queue_blit(rect, &p.key, plated, bg);
                        }
                        // one-column placeholder cells: they diff like text too, so the
                        // cells around a picture are never skipped (emote/kittycells.rs)
                        PicKind::Cells => {
                            store.paint_cells(&p.key, f.buffer_mut(), rect);
                        }
                        PicKind::Widget => f.render_widget(Image::new(proto), rect),
                    }
                }
            }
            EmoteMode::Fb(fb) => {
                // fill the reserved cells with NBSP — renders blank like a
                // space, but DIFFERS from the space that scrolls in behind
                // a departing emote. ratatui's diff then re-emits exactly
                // those cells and the console itself erases the stale
                // pixels. plain spaces diff as "unchanged", the console
                // never repaints them, and old emote pixels smear across
                // the screen during fast scroll. the painter marks the
                // cells it will paint as skipped once the frame is
                // finished (see emote/fbcells.rs).
                fill_nbsp(
                    f,
                    Rect {
                        x,
                        y,
                        width: p.w,
                        height: h,
                    },
                );
                fb.push(x, y, p.w, h, &p.key);
            }
            EmoteMode::Text => {}
        }
    }
}

/// the rows a console video takes off the top of `body`: its cells are reserved like an emote's and
/// the painter fills them. the rest is the chat's.
fn carve_video(f: &mut Frame, body: Rect, mode: EmoteMode) -> Rect {
    let EmoteMode::Fb(fb) = mode else {
        return body;
    };
    let Some((w, h)) = fb.video_rect(body.width, body.height) else {
        return body;
    };
    let top = Rect {
        height: h,
        width: w,
        ..body
    };
    fill_nbsp(f, top);
    fb.push(top.x, top.y, w, h, crate::emote::fb::VIDEO_KEY);
    Rect {
        y: body.y + h,
        height: body.height - h,
        ..body
    }
}

/// fill `rect` with NBSP: blank like a space, but different from the space that
/// scrolls in behind a departing emote, so ratatui's diff rewrites exactly those
/// cells and the terminal erases the stale pixels.
fn fill_nbsp(f: &mut Frame, rect: Rect) {
    let pad = "\u{a0}".repeat(rect.width as usize);
    let lines: Vec<Line> = (0..rect.height).map(|_| Line::raw(pad.clone())).collect();
    f.render_widget(Paragraph::new(lines), rect);
}

/// rover-style channel manager: a single-pane list, cursor row highlighted, the
/// active channel marked. reorder/leave/open from here.
fn draw_manage(f: &mut Frame, area: Rect, app: &App) {
    let [head, list] = Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(area);
    f.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(format!(" {} ", tr("draw.channels")), palette::TAG),
            Span::styled(
                format!(
                    "  {}",
                    trf("draw.n_open", &[("n", &app.channels.len().to_string())])
                ),
                palette::DIM,
            ),
        ])),
        head,
    );

    if app.channels.is_empty() {
        f.render_widget(
            Paragraph::new(Line::from(Span::styled(
                format!("  {}", tr("draw.manage_empty")),
                palette::DIM,
            ))),
            list,
        );
        return;
    }

    let names: Vec<String> = app
        .channels
        .iter()
        .map(|c| match c.kind.is_special() {
            true => c.label().to_string(),
            false => crate::tablabel::shown(c.label()),
        })
        .collect();
    let name_w = names.iter().map(|n| n.width()).max().unwrap_or(0).min(24);
    let top = crate::tabwin::first(app.channels.len(), app.manage_cursor, list.height as usize);
    for (i, ch) in app.channels.iter().enumerate().skip(top) {
        let row_y = (i - top) as u16;
        if row_y >= list.height {
            break;
        }
        let sel = i == app.manage_cursor;
        let style = if sel {
            palette::TAG
        } else {
            palette::heat(Tier::of(ch.heat))
        };
        let cursor = if sel { "❯" } else { " " };
        let active = if i == app.focus { "●" } else { " " };
        let name = &names[i];
        let label = format!(
            " {cursor} {active} {name}{}   {:>6.0}   {}",
            " ".repeat(name_w.saturating_sub(name.width())),
            ch.heat,
            trf(
                "draw.n_msg",
                &[(
                    "n",
                    &ch.messages
                        .iter()
                        .filter(|m| !heatsync_core::filter::hidden(m))
                        .count()
                        .to_string()
                )]
            ),
        );
        let row = Rect {
            x: list.x,
            y: list.y + row_y,
            width: list.width,
            height: 1,
        };
        f.render_widget(
            Paragraph::new(Line::from(Span::styled(fit(label, list.width), style))),
            row,
        );
    }
}

/// "3 found", "1 found" or "no match"; the mod log says which kind of thing there was none of.
fn found_text(n: usize, searching: bool, modlog: bool) -> String {
    match (searching, n) {
        (false, _) => String::new(),
        (true, 0) if modlog => tr("modlog.no_match").into(),
        (true, 0) => tr("find.none").into(),
        (true, 1) => tr("find.one").into(),
        (true, n) => trf("find.found", &[("n", &n.to_string())]),
    }
}

/// one `key label` footer hint: brand-colored key, dim label. every hint bar
/// shows exactly ONE key per action — aliases stay out of the footer.
fn hint(k: &'static str, d: &'static str) -> [Span<'static>; 2] {
    [
        Span::styled(k, palette::HEAD),
        Span::styled(format!(" {}  ", tr(d)), palette::DIM),
    ]
}

/// the message cursor's actions, in the order the footer shows them: key, label, and the action's id in
/// the map every heatsync app colours its message menu with (heatsync_core::menuact).
pub(crate) const CURSOR_ACTS: [(&str, &str, &str); 8] = [
    ("r", "draw.h_reply", "reply"),
    ("t", "draw.h_thread", "thread"),
    ("c", "draw.h_card", "card"),
    ("y", "draw.h_yank", "copy_message"),
    ("d", "draw.h_delete", "delete_message"),
    ("b", "draw.h_block_emote", "block_emote"),
    ("m", "draw.h_mute", "mute"),
    ("w", "draw.h_whisper", "whisper"),
];

/// the user card's actions (the card a message's `c` opens), the same way.
pub(crate) const CARD_ACTS: [(&str, &str, &str); 13] = [
    ("y", "draw.h_copy_name", "copy_name"),
    ("l", "draw.h_copy_link", "copy_link"),
    ("h", "draw.h_log", "logs"),
    ("s", "draw.h_stats", "open"),
    ("C", "draw.h_clip", "clip"),
    ("r", "draw.h_report", "report"),
    ("m", "draw.h_mute", "mute"),
    ("B", "draw.h_block", "block"),
    ("w", "draw.h_whisper", "whisper"),
    ("W", "draw.h_dm", "dm"),
    ("@", "draw.h_mention", "mention"),
    ("T", "draw.h_timeout", "timeout"),
    ("X", "draw.h_ban", "ban"),
];

/// the emote menu's actions that are the same thing as one in the map (`e` in the message cursor), the same way.
pub(crate) const EMOTE_ACTS: [(&str, &str, &str); 4] = [
    ("y", "draw.h_copy_name", "copy_name"),
    ("o", "draw.h_page", "open"),
    ("r", "draw.h_rename", "edit"),
    ("b", "draw.h_block_emote", "block_emote"),
];

/// a hint for an action on the message under the cursor: its word is bold in the action's colour, so
/// reply, copy and delete are found the same way as in the other apps' menus. the word is always there;
/// the colour is never the only sign.
fn act_hint(k: &'static str, d: &'static str, id: &str) -> [Span<'static>; 2] {
    let style = heatsync_core::menuact::kind(id).map_or(palette::DIM, palette::act);
    [
        Span::styled(k, palette::HEAD),
        Span::styled(format!(" {}  ", tr(d)), style),
    ]
}

/// a live feed with nothing to send with: no heatsync login and no platform login on this machine
/// either, so sends and mod tools won't work. a person who can send needs no reminder, and the demo
/// feed never needs one.
fn logged_out_live(app: &App) -> bool {
    app.hs.is_none()
        && app.twitch_tx.is_none()
        && app.kick_tx.is_none()
        && matches!(app.feed, Feed::Live { .. })
}

/// a footer line that does not fit loses whole hints, last first — never a hint cut mid-word. `?` is
/// the last hint to go (it is the door to every other key), and what is not a hint (a status line, a
/// name being typed) is never dropped. a hint is a key then its dim label ending in two spaces (`hint`).
fn put(f: &mut Frame, area: Rect, spans: Vec<Span<'static>>) {
    f.render_widget(
        Paragraph::new(Line::from(trim_hints(spans, area.width))),
        area,
    );
}

/// does the row fit once every hint but `?` is gone? what is left (tag, note, `?`, state) is its essentials.
fn essentials_fit(spans: &[Span], width: u16) -> bool {
    let all: usize = spans.iter().map(|s| s.content.width()).sum();
    let droppable: usize = (1..spans.len())
        .filter(|&i| is_hint(spans, i) && spans[i - 1].content != "?")
        .map(|i| spans[i - 1].content.width() + spans[i].content.width())
        .sum();
    all - droppable <= width as usize
}

/// a footer too narrow for its essentials once every other hint is gone (see `trim_hints`) gives up,
/// in this order: the note's aside, the state's words, the rest of the note
/// part by part, the note. `?` stays to the last. a note's parts end at " · " and " — ", so a command
/// in it is never cut in two. `note` is the passive line (a newer version, not logged in), `state` the words after the
/// state, the last span.
fn fit_footer(
    mut spans: Vec<Span<'static>>,
    note: Option<usize>,
    state: usize,
    width: u16,
) -> Vec<Span<'static>> {
    let fits = |spans: &[Span]| essentials_fit(spans, width);
    if fits(&spans) {
        return spans;
    }
    let text = note
        .map(|i| spans[i].content.to_string())
        .unwrap_or_default();
    let mut cuts: Vec<usize> = text
        .match_indices(" · ")
        .chain(text.match_indices(" — "))
        .map(|(i, _)| i)
        .collect();
    cuts.sort_unstable_by(|a, b| b.cmp(a));
    let mut cuts = cuts.into_iter();
    let cut = |spans: &mut Vec<Span<'static>>, at: usize| {
        if let Some(i) = note {
            spans[i] = Span::styled(text[..at].to_string(), spans[i].style);
        }
    };
    if let Some(at) = cuts.next() {
        cut(&mut spans, at);
        if fits(&spans) {
            return spans;
        }
    }
    spans.remove(state);
    for at in cuts {
        if fits(&spans) {
            return spans;
        }
        cut(&mut spans, at);
    }
    if !fits(&spans) {
        if let Some(i) = note {
            spans.remove(i);
        }
    }
    spans
}

/// is span `i` a hint's label (the key is the span before it)?
fn is_hint(spans: &[Span], i: usize) -> bool {
    // a hint's label is dim, or (an action on a message) bold in the action's colour
    let label = spans[i].style == palette::DIM
        || heatsync_core::menuact::Kind::ALL
            .iter()
            .any(|k| spans[i].style == palette::act(*k));
    label && spans[i].content.ends_with("  ") && spans[i - 1].style == palette::HEAD
}

fn trim_hints(mut spans: Vec<Span<'static>>, width: u16) -> Vec<Span<'static>> {
    let wide = |v: &[Span]| v.iter().map(|s| s.content.width()).sum::<usize>();
    while wide(&spans) > width as usize {
        let labels: Vec<usize> = (1..spans.len()).filter(|&i| is_hint(&spans, i)).collect();
        let pick = labels
            .iter()
            .rev()
            .find(|&&i| spans[i - 1].content != "?")
            .or(labels.last());
        let Some(&i) = pick else { break };
        spans.drain(i - 1..=i);
    }
    spans
}

/// cells of what comes before the cursor kept in view when the composer text follows it.
const LEFT_OF_CURSOR: usize = 4;

/// cells a reply or hint after the draft is always given (its gap and first words): a draft that would
/// leave less moves over for them.
const TAIL_FIRST_WORDS: usize = 24;

/// the composer line scrolled so the cursor cell stays on screen. a draft that runs past the edge shows
/// its end; with the cursor moved back into it the end stays put until the cursor would leave the left
/// side, then the text follows it, a few cells of what comes before kept in view. cells come off the
/// front of the typed text only (spans from `from`); the cursor span is at `at`.
fn keep_cursor(
    spans: Vec<Span<'static>>,
    from: usize,
    at: usize,
    width: u16,
) -> Vec<Span<'static>> {
    let wide = |v: &[Span]| v.iter().map(|s| s.content.width()).sum::<usize>();
    let total = wide(&spans);
    if total <= width as usize || spans.is_empty() {
        return spans;
    }
    // cells of the draft in front of the cursor: the most that may come off
    let before = wide(&spans[from.min(at)..at.min(spans.len())]);
    let mut cut = (total - width as usize).min(before.saturating_sub(LEFT_OF_CURSOR));
    if cut == 0 {
        return spans;
    }
    let mut out = Vec::with_capacity(spans.len());
    for (i, sp) in spans.into_iter().enumerate() {
        if i < from || i >= at || cut == 0 {
            out.push(sp);
            continue;
        }
        let w = sp.content.width();
        if w <= cut {
            cut -= w;
            continue;
        }
        let mut kept = String::new();
        let mut skipped = 0usize;
        for c in sp.content.chars() {
            let cw = unicode_width::UnicodeWidthChar::width(c).unwrap_or(0);
            if skipped < cut {
                skipped += cw;
                if skipped > cut {
                    kept.push(' ');
                }
            } else {
                kept.push(c);
            }
        }
        cut = 0;
        out.push(Span::styled(kept, sp.style));
    }
    out
}

pub(crate) fn draw_footer(
    f: &mut Frame,
    area: Rect,
    app: &App,
    n: usize,
    pics: &[crate::boxpics::BoxPic],
) {
    let tag = palette::TAG;
    // Manage mode → rover-style key hints.
    if app.mode == InputMode::Manage {
        let mut spans = vec![
            Span::styled(format!(" {} ", tr("draw.mode_manage")), tag),
            Span::raw("  "),
        ];
        for pair in [
            hint("jk", "draw.h_move"),
            hint("enter", "draw.h_open"),
            hint("a", "draw.h_add"),
            hint("e", "draw.h_edit"),
            hint("x", "draw.h_remove"),
            hint("JK", "draw.h_reorder"),
            hint("esc", "draw.h_back"),
        ] {
            spans.extend(pair);
        }
        if let Some(msg) = &app.status {
            spans.push(Span::styled(format!(" {msg}"), palette::WARN));
        }
        put(f, area, spans);
        return;
    }
    // SlotPick → the cursor row's channels, numbered; t/k/y add one on a platform it has none on, + adds another.
    if app.mode == InputMode::SlotPick {
        let mut spans = vec![
            Span::styled(format!(" {} ", tr("draw.mode_edit")), tag),
            Span::raw("  "),
        ];
        if let Some(ch) = app.channels.get(app.manage_cursor) {
            for (n, (p, name)) in ch.subs().enumerate() {
                spans.push(Span::styled((n + 1).to_string(), palette::HEAD));
                spans.push(Span::styled(
                    format!(" {}:{name}  ", ch.leg_name(p, name)),
                    palette::DIM,
                ));
            }
            for (key, p) in [
                ("t", Platform::Twitch),
                ("k", Platform::Kick),
                ("y", Platform::Youtube),
            ] {
                if slot_of(ch, p).is_none() {
                    spans.push(Span::styled(key, palette::HEAD));
                    spans.push(Span::styled(format!(" {}:—  ", p.id()), palette::DIM));
                }
            }
            spans.extend(hint("+", "draw.h_add"));
        }
        spans.extend(hint("esc", "draw.h_back"));
        put(f, area, spans);
        return;
    }
    // SlotEdit → type the slot's new name, join-prompt style.
    if let InputMode::SlotEdit(slot) = app.mode {
        let on = app.channels.get(app.manage_cursor);
        let title = match slot {
            Slot::New => tr("draw.add_slot").to_string(),
            Slot::Of(p) => trf("draw.edit_slot", &[("tag", p.id())]),
            Slot::At(at) => {
                let leg = on.and_then(|c| c.source(at).map(|(p, n)| c.leg_name(p, &n)));
                trf("draw.edit_slot", &[("tag", leg.as_deref().unwrap_or(""))])
            }
        };
        let mut spans = vec![
            Span::styled(format!(" {title} "), tag),
            Span::styled(" ❯ ", palette::TEXT),
            Span::styled(app.input.clone(), palette::TEXT),
            Span::styled("\u{2588}", palette::TEXT),
            Span::raw("   "),
        ];
        if slot == Slot::New {
            spans.extend(hint("enter", "draw.h_add"));
            spans.extend(hint("esc", "draw.h_back"));
        } else {
            spans.push(Span::styled(tr("draw.slot_edit_hint"), palette::DIM));
        }
        put(f, area, spans);
        return;
    }
    if app.mode == InputMode::Tour {
        let spans = vec![
            Span::styled(format!(" {} ", tr("tour.title")), tag),
            Span::raw("  "),
            Span::styled(crate::tour::hint(app), palette::DIM),
        ];
        put(f, area, spans);
        return;
    }
    if matches!(app.mode, InputMode::Keys(_)) {
        let mut spans = vec![
            Span::styled(format!(" {} ", tr("keys.title")), tag),
            Span::raw("  "),
        ];
        for pair in [hint("jk", "draw.h_move"), hint("esc", "draw.h_close")] {
            spans.extend(pair);
        }
        put(f, area, spans);
        return;
    }
    if app.mode == InputMode::Card {
        let mut spans = vec![
            Span::styled(format!(" {} ", tr("card.title")), tag),
            Span::raw("  "),
        ];
        // reading a person's log, the card's own keys give way to moving through it
        if app.card.as_ref().is_some_and(|c| c.log.is_some()) {
            spans.extend(hint("jk", "draw.h_move"));
        } else {
            for (k, d, id) in CARD_ACTS {
                spans.extend(act_hint(k, d, id));
            }
        }
        spans.extend(hint("esc", "draw.h_close"));
        if let Some(msg) = &app.status {
            spans.push(Span::styled(format!("  {msg}"), palette::WARN));
        }
        put(f, area, spans);
        return;
    }
    if app.mode == InputMode::Settings {
        let mut spans = vec![
            Span::styled(format!(" {} ", tr("settings.title")), tag),
            Span::raw("  "),
        ];
        for pair in [
            hint("jk", "draw.h_move"),
            hint("enter", "draw.h_change"),
            hint("/", "draw.h_filter"),
            hint("R", "draw.h_reset"),
            hint("f", "draw.h_followevents"),
            hint("esc", "draw.h_close"),
        ] {
            spans.extend(pair);
        }
        if let Some(msg) = &app.status {
            spans.push(Span::styled(format!("  {msg}"), palette::WARN));
        }
        put(f, area, spans);
        return;
    }
    if app.mode == InputMode::FollowEvents {
        let mut spans = vec![
            Span::styled(format!(" {} ", tr("followev.title")), tag),
            Span::raw("  "),
        ];
        for (k, d) in crate::followevents::hints(app) {
            spans.extend(hint(k, d));
        }
        if let Some(msg) = &app.status {
            spans.push(Span::styled(format!("  {msg}"), palette::WARN));
        }
        put(f, area, spans);
        return;
    }
    if let (InputMode::Panel, Some(l)) = (app.mode, &app.panel.open) {
        let mut spans = vec![Span::raw(" ")];
        for (k, d) in l.hints() {
            spans.extend(hint(k, d));
        }
        if let Some(msg) = &app.status {
            spans.push(Span::styled(format!("  {msg}"), palette::WARN));
        }
        put(f, area, spans);
        return;
    }
    if app.mode == InputMode::Emotes {
        let mut spans = vec![
            Span::styled(format!(" {} ", tr("draw.mode_emotes")), tag),
            Span::raw("  "),
        ];
        for pair in [
            hint("jk", "draw.h_move"),
            hint("enter", "draw.h_put"),
            hint("f", "draw.h_favorite"),
            hint("/", "draw.h_filter"),
            hint("esc", "draw.h_close"),
        ] {
            spans.extend(pair);
        }
        if let Some(msg) = &app.status {
            spans.push(Span::styled(format!("  {msg}"), palette::WARN));
        }
        put(f, area, spans);
        return;
    }
    if app.mode == InputMode::Sets {
        let mut spans = vec![
            Span::styled(format!(" {} ", tr("draw.mode_sets")), tag),
            Span::raw("  "),
        ];
        for pair in [
            hint("jk", "draw.h_move"),
            hint("*", "draw.h_star"),
            hint("esc", "draw.h_close"),
        ] {
            spans.extend(pair);
        }
        if let Some(msg) = &app.status {
            spans.push(Span::styled(format!("  {msg}"), palette::WARN));
        }
        put(f, area, spans);
        return;
    }
    if app.mode == InputMode::Archive {
        let mut spans = vec![
            Span::styled(format!(" {} ", tr("draw.mode_archive")), tag),
            Span::raw("  "),
        ];
        let scope = app.archive.as_ref().and_then(|l| l.scope());
        let mut hints = vec![
            hint("/", "draw.h_filter"),
            hint("jk", "draw.h_move"),
            hint("enter", "draw.h_open"),
        ];
        match scope {
            Some(false) => hints.push(hint("tab", "archive.h_room")),
            Some(true) => hints.push(hint("tab", "archive.h_all")),
            None => {}
        }
        hints.push(hint("esc", "draw.h_close"));
        for pair in hints {
            spans.extend(pair);
        }
        put(f, area, spans);
        return;
    }
    if app.mode == InputMode::Convos {
        let mut spans = vec![
            Span::styled(format!(" {} ", tr("draw.mode_convos")), tag),
            Span::raw("  "),
        ];
        for pair in [
            hint("jk", "draw.h_move"),
            hint("enter", "draw.h_open"),
            hint("esc", "draw.h_close"),
        ] {
            spans.extend(pair);
        }
        put(f, area, spans);
        return;
    }
    if app.mode == InputMode::Pick {
        let mut spans = vec![
            Span::styled(format!(" {} ", tr("draw.mode_pick")), tag),
            Span::raw("  "),
        ];
        // the category list opens a category: nothing there joins or merges
        let cats = app.picker.as_ref().is_some_and(|p| {
            matches!(
                p.ask,
                crate::picker::Ask::Categories
                    | crate::picker::Ask::People(_)
                    | crate::picker::Ask::Gifs(_)
            )
        });
        let gifs = app
            .picker
            .as_ref()
            .is_some_and(|p| matches!(p.ask, crate::picker::Ask::Gifs(_)));
        let open = if gifs { "draw.h_put" } else { "draw.h_open" };
        // typing: the keys are letters, and esc steps back to the list. else the list's own keys
        if app.picker.as_ref().is_some_and(|p| p.typing()) {
            spans.extend(hint("type", "draw.h_filter"));
            spans.extend(hint("enter", open));
            spans.extend(hint("esc", "draw.h_done"));
        } else {
            spans.extend(hint("jk", "draw.h_move"));
            spans.extend(hint("i", "draw.h_type"));
            spans.extend(hint("enter", open));
            if !cats {
                spans.extend(hint("+", "draw.h_merge"));
            }
            // the live follows the list holds open with one key
            if app.picker.as_ref().is_some_and(|p| !p.follows().is_empty()) {
                spans.extend(hint("*", "draw.h_follows"));
            }
            spans.extend(hint("esc", "draw.h_close"));
        }
        put(f, area, spans);
        return;
    }
    // Insert mode → the message composer for the focused channel.
    // with no tab open the box still takes a command (`/join`): it is drawn with the app's name for a target
    if app.mode == InputMode::Insert {
        // a screen too short for the picture block shows the words
        let pics = if area.height >= EMOTE_H { pics } else { &[] };
        let here = app.channels.get(app.focus);
        if crate::composer::text_box(app, pics.is_empty(), emote_mode(app)) {
            crate::composer::draw(f, area, app);
            return;
        }
        // the picture box (or the console's emoji row): one row of the draft, as the text box draws it
        let readonly = crate::composer::readonly(app, here);
        let (mut spans, chip_pics) = crate::composer::lead(app, here);
        // the text row is the box's last row; a lifted box (see `ui`) has its pictures in the rows above it,
        // any other has them on it
        let lifted = !pics.is_empty()
            && area.height > EMOTE_H
            && matches!(emote_mode(app), EmoteMode::Term(s) if s.lifts_box());
        let text_row = Rect {
            y: area.bottom().saturating_sub(1).max(area.y),
            height: 1,
            ..area
        };
        crate::composer::chip_hits(app, here, text_row);
        let body_from = spans.len();
        let mut cursor_at = None;
        let mut tail: Option<(String, Style)> = None;
        // the warning stands in for an empty line only — whatever is typed
        // (a /join, a /w) always stays visible.
        if readonly && app.line.text().is_empty() {
            spans.push(Span::styled(tr("draw.readonly"), palette::WARN));
        } else {
            // draw the line with a block cursor sitting ON a character in normal
            // mode and between characters in insert — the same shape vi has, so
            // the mode is readable without looking at the tag.
            let chars: Vec<char> = app.line.text().chars().collect();
            let at = app.line.cursor();
            let body = palette::TEXT;
            let block = palette::SEL;
            // past the platform's limit the words go red (site: composer char counter)
            let legs: Vec<Platform> = here
                .map(|ch| crate::input::legs_here(app, ch, None))
                .unwrap_or_default()
                .iter()
                .map(|l| l.0)
                .collect();
            let over =
                heatsync_core::sendto::over_at(&app.line.text(), &legs).unwrap_or(chars.len());
            let draw = |r: std::ops::Range<usize>| runs(&chars, r, over, body);
            // normal mode on an emote: the picture is the cursor (framed), or, with no picture drawn, its words
            let on_pic = (app.line.mode() == edit::Mode::Normal)
                .then(|| pics.iter().find(|p| p.lo <= at && at < p.hi))
                .flatten();
            let on_words = (app.line.mode() == edit::Mode::Normal && on_pic.is_none())
                .then(|| crate::boxpics::emote_words(app, at))
                .flatten();
            if let Some(p) = on_pic {
                spans.extend(crate::boxpics::split(0..p.lo, pics, draw));
                cursor_at = Some(spans.len());
                spans.push(crate::boxpics::lit_cells(p));
                spans.extend(crate::boxpics::split(p.hi..chars.len(), pics, draw));
            } else if let Some(r) = on_words {
                spans.extend(crate::boxpics::split(0..r.start, pics, draw));
                cursor_at = Some(spans.len());
                spans.push(Span::styled(
                    chars[r.clone()].iter().collect::<String>(),
                    block,
                ));
                spans.extend(crate::boxpics::split(r.end..chars.len(), pics, draw));
            } else {
                spans.extend(crate::boxpics::split(0..at.min(chars.len()), pics, draw));
                cursor_at = Some(spans.len());
                if at < chars.len() {
                    spans.push(Span::styled(chars[at].to_string(), block));
                    spans.extend(crate::boxpics::split(at + 1..chars.len(), pics, draw));
                } else {
                    spans.push(Span::styled(" ", block));
                }
            }
            if !app.line.pending().is_empty() {
                spans.push(Span::styled(
                    format!("  {}", app.line.pending()),
                    palette::HEAD,
                ));
            }
            // a command's reply (usage, "not open: x") has to be visible from
            // the composer — that is where the command was typed.
            tail = crate::composer::tail(app, here).map(|t| {
                let gap = if t.hint { " " } else { "   " };
                (format!("{gap}{}", t.text), t.style)
            });
        }
        // the draft keeps its place: a reply or a hint that appears takes the room the draft leaves, and
        // only when that is less than its first words does the draft move over for it
        let reserve = tail
            .as_ref()
            .map_or(0, |(t, _)| t.width().min(TAIL_FIRST_WORDS));
        let mut spans = match cursor_at {
            Some(c) => keep_cursor(
                spans,
                body_from,
                c,
                area.width.saturating_sub(reserve as u16),
            ),
            None => spans,
        };
        if let Some((t, style)) = tail {
            let room =
                (area.width as usize).saturating_sub(spans.iter().map(|s| s.content.width()).sum());
            spans.push(Span::styled(crate::picker::clip(&t, room), style));
        }
        // where the emote under the cursor comes from, a plate in its source's colour at the box's right end: the
        // text wins, the label goes first when there is no room for both
        if let Some(word) = crate::boxpics::source_label(app) {
            let plate = crate::boxpics::source_plate(&word);
            let used: usize = spans.iter().map(|s| s.content.width()).sum();
            let room = (area.width as usize).saturating_sub(used);
            if room > plate.content.width() + 1 {
                spans.push(Span::raw(" ".repeat(room - plate.content.width())));
                spans.push(plate);
            }
        }
        if let Some(c) = crate::composer::counter(app, here) {
            let used: usize = spans.iter().map(|s| s.content.width()).sum();
            let room = (area.width as usize).saturating_sub(used);
            if room > c.content.width() + 1 {
                spans.push(Span::raw(" ".repeat(room - c.content.width())));
                spans.push(c);
            }
        }
        // the draft's pictures where their words stand; on the console an emoji is its picture too
        let mode = emote_mode(app);
        // the chips' logos come first in the row, so first among its pictures
        let all: Vec<_> = chip_pics.iter().chain(pics).cloned().collect();
        let (spans, mut places, lit) = crate::boxpics::place(spans, &all, area.width);
        let spans = if let EmoteMode::Fb(fb) = mode {
            let (spans, emoji) = crate::boxemoji::lay(
                spans,
                fb,
                palette::SEL,
                area.width,
                crate::boxemoji::rows(app),
            );
            places.extend(emoji);
            spans
        } else {
            spans
        };
        if area.height == 0
            || (places.is_empty() && area.height == 1 && !matches!(mode, EmoteMode::Fb(_)))
        {
            f.render_widget(Paragraph::new(Line::from(spans)), area);
        } else {
            let block = if lifted { EMOTE_H } else { area.height };
            draw_planned_at(
                f,
                mode,
                area,
                area.y,
                Line::from(spans),
                &places,
                block,
                text_row.y,
            );
        }
        if lifted {
            crate::boxpics::words_under(f.buffer_mut(), text_row, &places, pics, &app.line.text());
        }
        // the emote the vi cursor is on wears a frame
        if let Some(lit) = lit {
            crate::boxpics::frame(f.buffer_mut(), area, lit);
        }
        return;
    }

    // connected shows no state at all (a green mark there read as "this stream is live"): only a feed
    // that is not the real one, or not there yet, says so, in words and in the palette's colour
    let (state_color, state) = match &app.feed {
        Feed::Mock(_) => (palette::DIM, tr("draw.state_mock")),
        Feed::Live {
            connected: true, ..
        } => (palette::DIM, ""),
        Feed::Live {
            connected: false, ..
        } => (palette::WARN, tr("draw.state_connecting")),
    };
    let mut spans = vec![Span::styled(" heatsync ", palette::TAG)];
    // message cursor: how much arrived while parked, and the keys that work here.
    if app.mode == InputMode::Cursor && app.thread.is_some() {
        spans.push(Span::styled(
            format!(" {}", tr("chain.footer")),
            palette::DIM_TAG,
        ));
        if let Some(msg) = &app.status {
            spans.push(Span::styled(format!("  {msg}"), palette::WARN));
        }
        put(f, area, spans);
        return;
    }
    // the emote menu of the line under the cursor: whose emote, and what each key does
    if let (InputMode::Cursor, Some(menu)) = (app.mode, &app.emote_menu) {
        spans.extend(crate::emotemenu::footer(app, menu));
        spans.extend(hint("hl", "draw.h_move"));
        // only what works on this emote: rename and remove are for one of yours, save is for one that is not
        let mine = crate::emotemenu::mine(app);
        for (k, d, id) in EMOTE_ACTS {
            if k == "r" && !mine {
                continue;
            }
            spans.extend(act_hint(k, d, id));
        }
        // save to your emotes and take it out again wear the map's ids for them
        for pair in [
            if mine {
                act_hint("x", "draw.h_remove", "remove_from_set")
            } else {
                act_hint("a", "draw.h_save", "add_to_set")
            },
            if crate::emotemenu::fav_words(app) == "draw.h_unfavorite" {
                act_hint("f", "draw.h_unfavorite", "unpin")
            } else {
                act_hint("f", "draw.h_favorite", "pin")
            },
            hint("esc", "draw.h_close"),
        ] {
            spans.extend(pair);
        }
        if let Some(msg) = &app.status {
            spans.push(Span::styled(format!("  {msg}"), palette::WARN));
        }
        put(f, area, spans);
        return;
    }
    if app.mode == InputMode::Cursor {
        if let Some(ch) = app.channels.get(app.focus) {
            let newer = scroll::newer(ch.seq, ch.messages.len(), app.cursor);
            if newer > 0 {
                spans.push(Span::styled(
                    format!(" {}  ", trf("draw.n_new", &[("n", &newer.to_string())])),
                    palette::DIM_TAG,
                ));
            }
        }
        // the line's menu is up: how to move in it, pick and leave
        if app.tab_pick.as_ref().is_some_and(|p| p.is_menu()) {
            for pair in [
                hint("jk", "draw.h_move"),
                hint("enter", "draw.h_pick"),
                hint("esc", "draw.h_close"),
            ] {
                spans.extend(pair);
            }
            put(f, area, spans);
            return;
        }
        // a folded run of timeouts is under the cursor: enter opens it; any other line: its menu
        if crate::runrow::on_run(app) {
            spans.extend(act_hint("enter", "draw.h_open", "open"));
        } else {
            spans.extend(hint("enter", "draw.h_menu"));
        }
        spans.extend(hint("jk", "draw.h_move"));
        for (k, d, id) in CURSOR_ACTS {
            spans.extend(act_hint(k, d, id));
        }
        // the emote menu has no id in the colour map: a plain hint
        spans.extend(hint("e", "draw.h_emote"));
        spans.extend(hint("G", "draw.h_live"));
        if let Some(msg) = &app.status {
            spans.push(Span::styled(format!("  {msg}"), palette::WARN));
        }
        put(f, area, spans);
        return;
    }
    // a thread left open past the cursor: that, and the way out
    if app.thread.is_some() && app.mode != InputMode::Search {
        spans.push(Span::styled(
            format!(" {}  ", tr("draw.h_thread")),
            palette::DIM_TAG,
        ));
        spans.extend(hint("esc", "draw.h_clear"));
        put(f, area, spans);
        return;
    }
    // typing a search: the query with its block cursor, and how many lines match
    if app.mode == InputMode::Search {
        spans.push(Span::raw(" /"));
        spans.push(Span::raw(app.search.query.clone()));
        spans.push(Span::styled(
            " ",
            Style::new().add_modifier(Modifier::REVERSED),
        ));
        spans.push(Span::styled(
            format!(
                "  {}",
                found_text(
                    crate::searchkeys::found(app),
                    app.search.on.is_some(),
                    crate::searchkeys::on_modlog(app)
                )
            ),
            palette::DIM_TAG,
        ));
        if crate::searchkeys::on_modlog(app) {
            spans.push(Span::raw("  "));
            if let Some(a) = app.search.action {
                spans.push(Span::styled(format!("[{}]  ", a.word()), palette::HEAD));
            }
            spans.extend(hint("tab", "draw.h_action"));
        }
        put(f, area, spans);
        return;
    }
    // a search kept: what it is, where n has got to, and its keys
    if app.search.on.is_some() {
        let note = if app.search.note.is_empty() {
            found_text(
                crate::searchkeys::found(app),
                true,
                crate::searchkeys::on_modlog(app),
            )
        } else {
            app.search.note.clone()
        };
        spans.push(Span::raw(format!(" /{}  ", app.search.query)));
        if let Some(a) = app.search.action {
            spans.push(Span::styled(format!("[{}]  ", a.word()), palette::HEAD));
        }
        spans.push(Span::styled(format!("{note}  "), palette::DIM_TAG));
        spans.extend(hint("n N", "draw.h_match"));
        spans.extend(hint("esc", "draw.h_clear"));
        put(f, area, spans);
        return;
    }
    // scrolled back: how many lines are waiting below, and the way down
    if let Some(ch) = app.channels.get(app.focus).filter(|c| c.view.is_some()) {
        let below = ch
            .view
            .map_or(0, |a| scroll::newer(ch.seq, ch.messages.len(), a));
        if below > 0 {
            spans.push(Span::styled(
                format!(" {}  ", trf("draw.n_new", &[("n", &below.to_string())])),
                palette::DIM_TAG,
            ));
        }
        spans.extend(hint("pgup pgdn", "draw.h_scroll"));
        spans.extend(hint("G", "draw.h_live"));
    }
    // a message (search miss, send error) takes the front of the line the way
    // vi's command line does — appended after the key hints it was simply
    // truncated away on anything narrower than ~110 columns.
    if let Some(msg) = &app.status {
        spans.push(Span::styled(format!("  {msg}"), palette::WARN));
    }
    // the passive word under a message: a newer version first (it is news), else how to log in
    let note = app
        .status
        .is_none()
        .then(|| match app.update.newer() {
            Some(v) => Some(trf("draw.update_out", &[("version", v)])),
            None => crate::devsync::typing_note(app)
                .or_else(|| logged_out_live(app).then(|| tr("draw.not_logged_in").to_owned())),
        })
        .flatten()
        .map(|t| {
            spans.push(Span::styled(format!("  {t}"), palette::DIM));
            spans.len() - 1
        });
    // essentials only, one key per action — the full set fits a phone-width
    // terminal.
    spans.push(Span::raw("  "));
    // a read line with new lines under it: its key
    if app
        .channels
        .get(app.focus)
        .is_some_and(|c| c.read.is_some_and(|a| a + 1 < c.seq && c.view.is_none()))
    {
        spans.extend(hint("r", "draw.h_read"));
    }
    spans.extend(hint("jk", "draw.h_chan"));
    spans.extend(hint("i", "draw.h_say"));
    // `v` is the door to everything a line can do (reply, whisper, card, copy): named where it is a
    // command and there is a line to stand on.
    if app.mode == InputMode::Normal
        && app
            .channels
            .get(app.focus)
            .is_some_and(|c| !c.messages.is_empty())
    {
        spans.extend(hint("v", "draw.h_lines"));
    }
    // `p` plays the tab's stream: named only while the tab is live, so the row says it when it can work
    if app.mode == InputMode::Normal
        && app
            .channels
            .get(app.focus)
            .is_some_and(|c| app.live_tabs.has(c))
    {
        spans.extend(hint("p", "draw.h_watch"));
    }
    spans.extend(hint("o", "draw.h_pick"));
    spans.extend(hint("m", "draw.h_manage"));
    // right before `?`, so a row too narrow for everything loses `q quit` first, then this, then the
    // rest. only where the key is a command: a composer with no tab open (Insert) types an s.
    if app.mode == InputMode::Normal {
        spans.extend(hint("s", "draw.h_settings"));
    }
    // every other key is one press away, named on the ? screen (keyhelp.rs)
    spans.extend(hint("?", "draw.h_keys"));
    spans.extend(hint("q", "draw.h_quit"));
    if app.paused {
        spans.push(Span::styled(
            format!("{}  ", tr("draw.paused")),
            palette::WARN_BOLD,
        ));
    }
    let n = n.to_string();
    let words = if state.is_empty() {
        trf("draw.footer_count", &[("n", &n)])
    } else {
        trf("draw.footer_state", &[("state", state), ("n", &n)])
    };
    spans.push(Span::styled(words, state_color));
    let at = spans.len() - 1;
    // a row too wide for the area gives up the channel count before any key hint: the state's word
    // stays, and once short it stays short for this draw. when even the essentials do not fit
    // (`fit_footer`'s case) the count is no help and the old order of cuts stands.
    if spans.iter().map(|s| s.content.width()).sum::<usize>() > area.width as usize
        && essentials_fit(&spans, area.width)
    {
        spans[at] = Span::styled(state, state_color);
    }
    let whole = spans.len();
    let mut spans = fit_footer(spans, note, at, area.width);
    // a note cut short there can leave room for the essentials and still not for every hint: the count
    // goes before a hint does here too (`whole`: nothing was taken out, so the state is still at `at`)
    if spans.len() == whole
        && spans.iter().map(|s| s.content.width()).sum::<usize>() > area.width as usize
    {
        spans[at] = Span::styled(state, state_color);
    }
    put(f, area, spans);
}

#[cfg(test)]
mod fb_reserve_tests {
    use ratatui::buffer::Buffer;
    use ratatui::layout::Rect;

    /// the framebuffer tier's stale-pixel defense: reserved emote cells hold
    /// NBSP, so when an emote departs and ordinary spaces scroll in, ratatui's
    /// diff re-emits those cells and the console erases the old pixels. if the
    /// reservation were plain spaces the diff would be empty and pixels would
    /// smear during fast scroll — this pins both halves of that contract.
    #[test]
    fn nbsp_reservation_diffs_against_space() {
        let area = Rect::new(0, 0, 4, 1);
        let reserved = Buffer::with_lines(["\u{a0}\u{a0}\u{a0} "]);
        let scrolled = Buffer::filled(area, ratatui::buffer::Cell::EMPTY);
        // emote leaves → every reserved cell re-emits (console erases pixels)
        assert_eq!(reserved.diff(&scrolled).len(), 3);
        // plain spaces would be invisible to the diff (the smear bug)
        assert!(scrolled.diff(&scrolled).is_empty());
    }
}

#[cfg(test)]
mod big_draw_tests {
    use super::*;
    use crate::emote::render::{big_key, BIG_H};
    use heatsync_core::emote::Emote;
    use heatsync_core::{Message, Platform};
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;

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

    /// the line through the real layout and the real draw path, onto a 40x12
    /// screen: the cells it reserved for images (NBSP) and the sixel bytes the
    /// terminal would be sent after the text.
    fn draw(text: &str, big_rows: u16) -> (Vec<(u16, u16)>, String) {
        let kappa = Emote {
            name: "Kappa".into(),
            url: "u/Kappa".into(),
            provider: "7tv".into(),
            id: "Kappa".into(),
            animated: true,
            zero_width: false,
            global: false,
            kind: Default::default(),
            season: None,
            pop: 0,
            real: None,
        };
        let set = EmoteSet::from_list([kappa]);
        let mut store = crate::emote::render::EmoteStore::test_store(8, 16);
        store.test_ready_sixel("u/Kappa", &[60, 80]);
        store.test_ready_sixel(&big_key("u/Kappa"), &[60, 80]);
        store.begin_frame();
        let mode = EmoteMode::Term(&store);
        let look = Look {
            big_rows,
            ..Look::default()
        };
        let rows = layout_message(&msg(text), &set, mode, 40, &look);
        let mut t = Terminal::new(TestBackend::new(40, 12)).unwrap();
        t.draw(|f| {
            let area = f.area();
            let mut y = 0;
            for row in rows {
                draw_planned(f, mode, area, y, row.line, &row.places, row.h);
                y += row.h;
            }
        })
        .unwrap();
        let buf = t.backend().buffer();
        let cells = (0..12)
            .flat_map(|y| (0..40).map(move |x| (x, y)))
            .filter(|&(x, y)| buf[(x, y)].symbol() == "\u{a0}")
            .collect();
        let mut sent = Vec::new();
        store.blit(Rect::new(0, 0, 40, 12), &mut sent).unwrap();
        (cells, String::from_utf8_lossy(&sent).into_owned())
    }

    fn block(x: std::ops::Range<u16>, y: std::ops::Range<u16>) -> Vec<(u16, u16)> {
        y.flat_map(|y| x.clone().map(move |x| (x, y))).collect()
    }

    #[test]
    fn a_big_line_takes_a_four_row_block_where_a_normal_one_takes_two() {
        // after the 3 cells of `u: `; sorted by column then row to compare as blocks
        let norm = |mut v: Vec<(u16, u16)>| {
            v.sort();
            v
        };
        let (cells, sent) = draw("Kappa", 20);
        assert_eq!(norm(cells), norm(block(3..11, 0..BIG_H)));
        assert!(
            sent.contains("\x1b[1;4H"),
            "the sixel is placed at its block's corner"
        );

        let (cells, sent) = draw("Kappa", 0);
        assert_eq!(norm(cells), norm(block(3..7, 0..2)));
        assert!(sent.contains("\x1b[1;4H"));

        // a word beside it: normal, and the line's text rides the block's bottom row
        let (cells, _) = draw("Kappa hi", 20);
        assert_eq!(norm(cells), norm(block(3..7, 0..2)));
    }

    #[test]
    fn the_colon_list_draws_a_ready_picture_in_a_slot_kept_blank_for_the_rest() {
        let em = |n: &str| Emote {
            name: n.into(),
            url: format!("u/{n}"),
            provider: "7tv".into(),
            id: n.into(),
            animated: false,
            zero_width: false,
            global: false,
            kind: Default::default(),
            season: None,
            pop: 0,
            real: None,
        };
        let set = EmoteSet::from_list([em("PogU"), em("PogO")]);
        let mut store = crate::emote::render::EmoteStore::test_store(8, 16);
        store.test_ready_sixel(&crate::emote::render::badge_key("u/PogU"), &[60]);
        store.begin_frame();
        let mode = EmoteMode::Term(&store);
        let p = crate::tablist::Pick::open_colon(":po", 3, 0, Default::default(), |_, _| {
            heatsync_core::complete::Ranked {
                first: vec!["PogU".into(), "PogO".into()],
                rest: Vec::new(),
                glyphs: Vec::new(),
                alts: Vec::new(),
            }
        })
        .unwrap();
        let mut t = Terminal::new(TestBackend::new(30, 4)).unwrap();
        t.draw(|f| {
            draw_pick(
                f,
                Rect::new(0, 0, 30, 2),
                &p,
                &set,
                mode,
                &mut budget(mode),
                &Said {
                    mark: &|_| None,
                    source: &|_| None,
                },
            )
        })
        .unwrap();
        let buf = t.backend().buffer();
        let row = |y: u16| (0..30).map(|x| buf[(x, y)].symbol()).collect::<String>();
        let w = mode.badge_cells().unwrap() as usize;
        assert!(
            row(0).trim_end().ends_with("PogU") && row(1).trim_end().ends_with("PogO"),
            "{:?}",
            (row(0), row(1))
        );
        let at = |y: u16, n: &str| row(y).find(n).map(|b| row(y)[..b].chars().count());
        assert_eq!(
            at(0, "PogU"),
            Some(1 + w),
            "both rows keep the slot, so the names line up"
        );
        assert_eq!(at(0, "PogU"), at(1, "PogO"));
        assert!(
            (1..=w as u16).all(|x| buf[(x, 0)].symbol() == "\u{a0}"),
            "the ready picture holds its cells"
        );
        assert!(
            (1..=w as u16).all(|x| buf[(x, 1)].symbol() == " "),
            "no picture yet: blank, not a hole"
        );
    }

    #[test]
    fn a_find_of_the_search_in_the_colon_list_draws_its_own_picture_though_the_room_has_none_of_it()
    {
        let find = |n: &str| Emote {
            name: n.into(),
            url: format!("u/{n}"),
            provider: "7tv".into(),
            id: n.into(),
            animated: false,
            zero_width: false,
            global: false,
            kind: Default::default(),
            season: None,
            pop: 0,
            real: None,
        };
        // the room holds neither: only the pick's own pictures can draw them
        let set = EmoteSet::from_list([]);
        let mut store = crate::emote::render::EmoteStore::test_store(8, 16);
        store.test_ready_sixel(&crate::emote::render::badge_key("u/Desert"), &[60]);
        store.begin_frame();
        let mode = EmoteMode::Term(&store);
        let p = crate::tablist::Pick::open_colon_finds(
            ":des",
            0,
            (0, 4),
            vec![find("Desert"), find("DesertBus")],
        )
        .unwrap();
        let mut t = Terminal::new(TestBackend::new(30, 4)).unwrap();
        t.draw(|f| {
            draw_pick(
                f,
                Rect::new(0, 0, 30, 2),
                &p,
                &set,
                mode,
                &mut budget(mode),
                &Said {
                    mark: &|_| None,
                    source: &|_| None,
                },
            )
        })
        .unwrap();
        let buf = t.backend().buffer();
        let row = |y: u16| (0..30).map(|x| buf[(x, y)].symbol()).collect::<String>();
        let w = mode.badge_cells().unwrap();
        assert!(
            row(0).trim_end().ends_with("Desert") && row(1).trim_end().ends_with("DesertBus"),
            "{:?}",
            (row(0), row(1))
        );
        assert!(
            (1..=w).all(|x| buf[(x, 0)].symbol() == "\u{a0}"),
            "the ready picture of a find holds its cells"
        );
        assert!(
            (1..=w).all(|x| buf[(x, 1)].symbol() == " "),
            "the one not ready yet is a blank slot"
        );
    }

    #[test]
    fn a_badge_picture_is_one_row_on_the_text_row_of_a_tall_line() {
        use crate::badgepics::{BadgePics, BadgeView, Map};
        let url = "https://static-cdn.jtvnw.net/badges/v1/mod/2";
        let mut pics = BadgePics::new(true);
        pics.seed(
            Platform::Twitch,
            "room",
            Map::twitch(&serde_json::json!({"badges": {"moderator/1": url}})),
        );
        let ch = heatsync_core::Channel::new("room", Platform::Twitch, 10);
        let kappa = Emote {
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
        };
        let set = EmoteSet::from_list([kappa]);
        let mut store = crate::emote::render::EmoteStore::test_store(8, 16);
        store.test_ready_sixel("u/Kappa", &[60]);
        store.test_ready_sixel(&crate::emote::render::badge_key(url), &[60]);
        store.begin_frame();
        let mode = EmoteMode::Term(&store);
        let look = Look {
            badges: Some(BadgeView {
                pics: &pics,
                ch: &ch,
                held: false,
            }),
            ..Look::default()
        };
        let mut m = msg("Kappa hi");
        m.badges = vec![heatsync_core::Badge::from_name("moderator", 1).unwrap()];
        let rows = layout_message(&m, &set, mode, 40, &look);
        assert_eq!(
            rows[0].h, EMOTE_H,
            "the emote makes the row 2 tall, the badge adds nothing"
        );
        let mut t = Terminal::new(TestBackend::new(40, 12)).unwrap();
        t.draw(|f| {
            let area = f.area();
            draw_planned(
                f,
                mode,
                area,
                0,
                rows[0].line.clone(),
                &rows[0].places,
                rows[0].h,
            );
        })
        .unwrap();
        let buf = t.backend().buffer();
        let held = |x, y| buf[(x, y)].symbol() == "\u{a0}";
        assert!(
            held(0, 1) && held(1, 1),
            "the badge holds its two cells on the text row"
        );
        assert!(!held(0, 0) && !held(1, 0), "and nothing above it");
        let mut sent = Vec::new();
        store.blit(Rect::new(0, 0, 40, 12), &mut sent).unwrap();
        assert!(String::from_utf8_lossy(&sent).contains("\x1b[2;1H"));
    }
}

#[cfg(test)]
mod over_limit_tests {
    use super::*;
    use ratatui::backend::TestBackend;
    use ratatui::style::Color;
    use ratatui::Terminal;

    /// the footer drawn for a typed line: the columns of every red cell.
    fn red_cells(a: &App, w: u16) -> Vec<u16> {
        let mut t = Terminal::new(TestBackend::new(w, 1)).unwrap();
        t.draw(|f| draw_footer(f, f.area(), a, a.channels.len(), &[]))
            .unwrap();
        let buf = t.backend().buffer();
        // the counter at the right end is red too: only the words are counted here
        (0..w)
            .filter(|&x| {
                let c = &buf[(x, 0)];
                c.fg == Color::Red
                    && !c
                        .symbol()
                        .chars()
                        .all(|ch| ch.is_ascii_digit() || ch == '/')
            })
            .collect()
    }

    fn typing(text: &str, focus: usize) -> App {
        let mut a = crate::special::tests::app();
        a.mode = InputMode::Insert;
        a.focus = focus;
        a.line.replace_range(0, 0, text);
        a
    }

    #[test]
    fn twitch_text_past_500_turns_red_and_the_rest_does_not() {
        let a = typing(&"a".repeat(502), 0);
        let reds = red_cells(&a, 560);
        assert_eq!(reds.len(), 2, "{reds:?}");
        assert!(red_cells(&typing(&"a".repeat(500), 0), 560).is_empty());
    }

    #[test]
    fn the_tightest_feed_of_a_tab_sets_the_limit() {
        let mut a = typing(&"a".repeat(202), 0);
        a.channels[0].extra.push((Platform::Youtube, "vid1".into()));
        // an untouched tab sends to its first channel only: youtube's 200 is not in the way yet
        assert!(red_cells(&a, 260).is_empty());
        assert!(a.channels[0].toggle_send("youtube", true, &[], &|_, _| false));
        assert_eq!(red_cells(&a, 260).len(), 2);
        // kick's 2048 bytes: eighty-two families are over, eighty-one are not (500 graphemes, 2025 bytes)
        let kick = |n: usize| {
            let mut k = typing(&"👨‍👩‍👧‍👦".repeat(n), 0);
            k.channels[0] = Channel::new("x_7", Platform::Kick, 10);
            k
        };
        assert!(!red_cells(&kick(82), 700).is_empty());
        assert!(red_cells(&kick(81), 700).is_empty());
    }
}

#[cfg(test)]
#[path = "raterow_tests.rs"]
mod raterow_tests;

#[cfg(test)]
#[path = "drawtop_tests.rs"]
mod drawtop_tests;

#[cfg(test)]
#[path = "drawbudget_tests.rs"]
mod drawbudget_tests;

#[cfg(test)]
#[path = "sizes_tests.rs"]
mod sizes_tests;

#[cfg(test)]
#[path = "hostile_tests.rs"]
mod hostile_tests;

#[cfg(test)]
#[path = "drawfoot_tests.rs"]
mod drawfoot_tests;

#[cfg(test)]
#[path = "drawfill_tests.rs"]
mod drawfill_tests;

#[cfg(test)]
#[path = "drawmention_tests.rs"]
mod drawmention_tests;

#[cfg(test)]
mod scroll_tests {
    use super::*;
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;

    fn many(n: usize) -> App {
        let mut a = crate::special::tests::app();
        a.channels = (0..n)
            .map(|i| Channel::new(&format!("room{i:02}"), Platform::Twitch, 50))
            .collect();
        a
    }

    fn rows(t: &Terminal<TestBackend>) -> Vec<String> {
        let b = t.backend().buffer();
        (0..b.area.height)
            .map(|y| (0..b.area.width).map(|x| b[(x, y)].symbol()).collect())
            .collect()
    }

    #[test]
    fn the_manage_cursor_row_is_always_on_screen() {
        let mut a = many(30);
        a.manage_cursor = 25;
        let mut t = Terminal::new(TestBackend::new(60, 12)).unwrap();
        t.draw(|f| draw_manage(f, f.area(), &a)).unwrap();
        let r = rows(&t);
        assert!(
            r.iter().any(|l| l.contains('❯') && l.contains("room25")),
            "{r:#?}"
        );
    }

    // a tab draws its channel's name lowercase wherever the name got its capitals: a saved name (a restart reads
    // it back as it was kept), a youtube channel's own name, a merged tab's first channel. the kept name is not rewritten
    #[test]
    fn a_tab_name_draws_lowercase_in_the_bar_the_column_and_the_manage_list() {
        let mut yt = Channel::new("vid1", Platform::Youtube, 50);
        yt.owner = "Dr Disrespect".into();
        let merged = Channel::new("XQc", Platform::Twitch, 50);
        let mut a = crate::special::tests::app();
        a.channels = vec![
            Channel::new("DrDisrespect", Platform::Twitch, 50),
            yt,
            merged,
        ];
        for pos in [TabPos::Top, TabPos::Left] {
            a.tab_pos = pos;
            let mut t = Terminal::new(TestBackend::new(60, 6)).unwrap();
            t.draw(|f| draw_tabs(f, f.area(), &a)).unwrap();
            let all = rows(&t).join("\n");
            for want in ["drdisrespect", "dr disrespect", "xqc"] {
                assert!(all.contains(want), "{want}: {all}");
            }
            assert!(
                !all.contains("DrDisrespect")
                    && !all.contains("Dr Disrespect")
                    && !all.contains("XQc"),
                "{all}"
            );
        }
        let mut t = Terminal::new(TestBackend::new(60, 8)).unwrap();
        t.draw(|f| draw_manage(f, f.area(), &a)).unwrap();
        let all = rows(&t).join("\n");
        assert!(
            all.contains("drdisrespect")
                && all.contains("dr disrespect")
                && !all.contains("DrDisrespect"),
            "{all}"
        );
        assert_eq!(
            a.channels[0].name, "DrDisrespect",
            "the kept name is as it was"
        );
        assert_eq!(a.channels[1].label(), "Dr Disrespect");
    }

    #[test]
    fn the_focused_vertical_tab_is_always_on_screen() {
        let mut a = many(30);
        a.tab_pos = TabPos::Left;
        a.focus = 25;
        let mut t = Terminal::new(TestBackend::new(20, 8)).unwrap();
        t.draw(|f| draw_tabs(f, f.area(), &a)).unwrap();
        let r = rows(&t);
        assert!(r.iter().any(|l| l.contains("room25")), "{r:#?}");
    }
}

#[cfg(test)]
mod hint_tests {
    use super::*;

    fn live() -> App {
        let mut a = crate::special::tests::app();
        a.hs = None;
        a.feed = Feed::Live {
            rx: std::sync::mpsc::channel().1,
            start: std::time::Instant::now(),
            connected: true,
        };
        a
    }

    #[test]
    fn the_log_in_hint_is_for_a_person_who_cannot_send_yet_and_says_no_account_is_needed() {
        let mut a = live();
        assert!(logged_out_live(&a));
        assert!(tr("draw.not_logged_in").contains("heatsync-tui login twitch|kick"));
        let (tx, _rx) = std::sync::mpsc::channel();
        a.twitch_tx = Some(tx);
        assert!(!logged_out_live(&a), "a twitch login here can send");
        a.twitch_tx = None;
        let (tx, _rx) = std::sync::mpsc::channel();
        a.kick_tx = Some(tx);
        assert!(!logged_out_live(&a), "so can a kick login");
    }
}

#[cfg(test)]
#[path = "hostile_text_tests.rs"]
mod hostile_text_tests;
