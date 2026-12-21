//! copy name / copy link from the message cursor (desktop: app/clip.rs): `Y` copies the
//! sender's name, `L` the line's public log link (`heatsync.org/search/logs/…`, the room, the
//! line's id and its own utc day); on a feed post, the post's own page (`heatsync.org/thread/…`). a line with no archive page (an event, a youtube video
//! room, no id yet) says so and copies nothing. the clipboard is the one `y` uses: wl-copy,
//! xclip, else OSC 52.

use heatsync_core::i18n::tr;
use heatsync_core::ytname::{self, Kind};
use heatsync_core::{clip, Message, Platform};

use crate::app::App;

const PUBLIC: &str = "https://heatsync.org";

/// days since 1970-01-01 → (year, month, day), proleptic gregorian.
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// the line's own utc day, `2026-11-30`. it only picks the page; the id picks the line.
fn utc_day(ts: u64) -> String {
    let (y, m, d) = civil((ts / 86_400) as i64);
    format!("{y:04}-{m:02}-{d:02}")
}

/// one url path piece: only what needs no escaping stays as it is.
fn seg(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'0'..=b'9' | b'a'..=b'z' | b'A'..=b'Z' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            b => format!("%{b:02X}"),
        })
        .collect()
}

fn room_ok(r: &str) -> bool {
    (1..=100).contains(&r.len())
        && r.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
}

/// the public log link of a line said in `room`, if it has one: someone's own chat line with an
/// id and a real time, in a room the archive keys by name (twitch, kick, a youtube `@handle`).
pub(crate) fn link(m: &Message, room: &str) -> Option<String> {
    if m.note.is_some() || m.id.as_deref().is_none_or(str::is_empty) || m.extra.ts == 0 {
        return None;
    }
    let platform = match m.platform {
        Platform::Twitch => "twitch",
        Platform::Kick => "kick",
        // a video room is no archive page; a handle's is
        Platform::Youtube if ytname::kind(room) == Kind::Handle => "youtube",
        Platform::Youtube => return None,
    };
    let room = room.trim_start_matches(['#', '@']).to_ascii_lowercase();
    room_ok(&room).then(|| {
        format!(
            "{PUBLIC}/search/logs/{platform}/{room}/{}?m={}",
            utc_day(m.extra.ts),
            seg(m.id.as_deref().unwrap_or(""))
        )
    })
}

/// the person's chat stats page (`heatsync.org/chatter/<platform>/<name>`, the site's "chat wrapped"), when
/// the name is one the page keys by: a twitch or kick login, a youtube `@handle` (never a display name).
pub(crate) fn chatter_page(platform: Platform, user: &str) -> Option<String> {
    let user = user.trim();
    let (p, who) = match platform {
        Platform::Twitch => ("twitch", user.trim_start_matches('@').to_ascii_lowercase()),
        Platform::Kick => ("kick", user.trim_start_matches('@').to_ascii_lowercase()),
        Platform::Youtube if ytname::kind(user) == Kind::Handle => ("youtube", user.to_owned()),
        Platform::Youtube => return None,
    };
    let bare = who.trim_start_matches('@');
    let ok = (1..=40).contains(&bare.len())
        && bare
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b));
    ok.then(|| format!("{PUBLIC}/chatter/{p}/{}", seg(&who)))
}

/// a heatsync profile page (`heatsync.org/profile/<username>`), the site's search links to it.
pub(crate) fn profile_page(username: &str) -> String {
    format!("{PUBLIC}/profile/{}", seg(username.trim()))
}

/// copy `text` to the clipboard. inside tmux, tmux is asked whether it passes a copy on to the terminal
/// around it; a copy it keeps for itself is [`clip::TMUX_ONLY`], and [`said`] tells the person so.
pub(crate) fn clip(text: &str) -> Result<&'static str, String> {
    clip::copy_in(text, || {
        crate::tmuxenv::ask().is_some_and(|f| f.passes_a_copy_on())
    })
}

/// the words for a copy that worked: `done`, unless only tmux holds it, then what that means.
pub(crate) fn said(via: &str, done: String) -> String {
    if via == clip::TMUX_ONLY {
        tr("copy.tmux_only").to_string()
    } else {
        done
    }
}

/// copy `text` and say so (`done` is the words for it, or the clipboard's own error).
pub(crate) fn put(app: &mut App, text: &str, done: &str) {
    // the tests never touch the real clipboard
    let r = if cfg!(test) {
        Ok("test")
    } else {
        self::clip(text)
    };
    app.status = Some(match r {
        Ok(via) => said(via, done.to_string()),
        Err(e) => e,
    });
}

/// `Y`: the sender's name.
pub(crate) fn name(app: &mut App) {
    let Some(n) = crate::input::cursor_line(app).map(|m| m.user.clone()) else {
        return;
    };
    if !n.is_empty() {
        put(app, &n, tr("copy.name"));
    }
}

/// a feed post's own page (`/thread/<id>`, the site's and the extension's share link), if the row is a post
/// that can be linked: one with its id, not removed. None on anything else.
pub(crate) fn post_link(m: &Message) -> Option<String> {
    let post = m.tags.iter().any(|t| {
        matches!(
            t.kind,
            heatsync_core::TagKind::Op
                | heatsync_core::TagKind::ThreadOp
                | heatsync_core::TagKind::Reply
        )
    });
    let id = m.id.as_deref()?;
    let ok = (1..=12).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric());
    (post && ok && m.gone.is_none() && m.note.is_none()).then(|| {
        let id = id.to_ascii_lowercase();
        let id = id.trim_start_matches('0');
        format!("{PUBLIC}/thread/{}", if id.is_empty() { "0" } else { id })
    })
}

/// the line under the cursor's link: a post's own page, or a chat line's log link in the tab's room for
/// that line's platform.
pub(crate) fn line_link(app: &App) -> Option<String> {
    let ch = app.channels.get(app.focus)?;
    link_of(ch, crate::input::cursor_line(app)?)
}

/// a line's link in its tab: a post's own page, or a chat line's log link in its room.
pub(crate) fn link_of(ch: &heatsync_core::Channel, m: &Message) -> Option<String> {
    if let Some(url) = post_link(m) {
        return Some(url);
    }
    let room = if m.extra.channel.is_empty() {
        ch.subs().find(|(p, _)| *p == m.platform)?.1
    } else {
        &m.extra.channel
    };
    link(m, room)
}

/// `y` on the card: the card's name.
pub(crate) fn put_card_name(app: &mut App) {
    if let Some(n) = app.card.as_ref().map(|c| c.user.clone()) {
        put(app, &n, tr("copy.name"));
    }
}

/// `l` on the card: the link of the line it came from, or why there is none.
pub(crate) fn put_card_link(app: &mut App) {
    match app.card.as_ref().and_then(|c| c.link.clone()) {
        Some(url) => put(app, &url, tr("copy.link")),
        None => app.status = Some(tr("copy.no_link").into()),
    }
}

/// `L`: the line's link (a post's own page, a chat line's log link), or a word on why there is none.
pub(crate) fn link_key(app: &mut App) {
    if crate::input::cursor_line(app).is_none() {
        return;
    }
    match line_link(app) {
        Some(url) => put(app, &url, tr("copy.link")),
        None => app.status = Some(tr("copy.no_link").into()),
    }
}

#[cfg(test)]
mod tests;
