//! the colour of a message action's word. one map for every heatsync app: the site's
//! shared/menu-actions.vectors.json, vendored byte for byte (core/tests/menu-actions.vectors.json,
//! scripts/sync-emote-vectors.sh). the site, the extension and the desktop app colour their message
//! menu with it; here it colours the message cursor's row of keys, the terminal's twin of that menu.
//! core/tests/menu_actions_vectors.rs fails when this port and the file differ.

/// what an action is for. each kind has one colour, in every app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Reply,
    Mention,
    Copy,
    Open,
    Mod,
    Danger,
    Plain,
}

impl Kind {
    pub const ALL: [Kind; 7] = [
        Kind::Reply,
        Kind::Mention,
        Kind::Copy,
        Kind::Open,
        Kind::Mod,
        Kind::Danger,
        Kind::Plain,
    ];

    /// its name in the map.
    pub fn name(self) -> &'static str {
        match self {
            Kind::Reply => "reply",
            Kind::Mention => "mention",
            Kind::Copy => "copy",
            Kind::Open => "open",
            Kind::Mod => "mod",
            Kind::Danger => "danger",
            Kind::Plain => "plain",
        }
    }

    /// the theme slot it is drawn in: a terminal draws the ansi colour of the same name
    /// (fg = white, dim = the read gray).
    pub fn slot(self) -> &'static str {
        match self {
            Kind::Reply => "blue",
            Kind::Mention => "magenta",
            Kind::Copy => "green",
            Kind::Open => "cyan",
            Kind::Mod => "yellow",
            Kind::Danger => "red",
            Kind::Plain => "fg",
        }
    }
}

/// the kind of an action id (the map's `actions`); `None` for an id the map does not have.
pub fn kind(id: &str) -> Option<Kind> {
    Some(match id {
        "reply" | "quote" => Kind::Reply,
        "mention" | "whisper" | "dm" => Kind::Mention,
        "copy_name" | "copy_message" | "copy_link" | "copy_thread" | "copy_to_input"
        | "copy_emoji" | "copy_shortcode" | "share" | "repost" => Kind::Copy,
        "profile" | "card" | "logs" | "thread" | "filter" | "viewer_card" | "open" => Kind::Open,
        "timeout" | "purge" | "unban" | "warn" | "shoutout" | "pin" | "unpin" | "blocked_terms"
        | "chat_modes" | "shield" | "mod_tools" | "vip" | "unvip" | "mod" | "unmod"
        | "held_allow" | "held_deny" => Kind::Mod,
        "delete" | "delete_message" | "ban" | "block" | "report" | "remove_post" => Kind::Danger,
        "follow" | "unfollow" | "unblock" | "mute" | "unmute" | "hide" | "unhide"
        | "hide_in_tab" | "unhide_in_tab" | "no_pings" | "allow_pings" | "paint_hide"
        | "paint_show" | "hide_events" | "upvote" | "remove_upvote" | "bookmark"
        | "remove_bookmark" | "remove_from_set" | "add_to_set" | "edit" | "note"
        | "block_emote" | "clip" | "cancel" => Kind::Plain,
        _ => return None,
    })
}

/// what the line under the message cursor allows, for its menu: each field turns on the rows it names.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Line {
    /// someone said it (not an event row): the card, the person's rows.
    pub person: bool,
    /// it can be answered (a chat line with an id, or a dm row).
    pub reply: bool,
    /// it has a thread around it.
    pub thread: bool,
    /// it has a log link to copy.
    pub log_link: bool,
    /// it carries a link to open.
    pub links: bool,
    /// it carries an emote.
    pub emotes: bool,
    /// the person can be whispered from here.
    pub whisper: bool,
    /// the person can be sent a heatsync dm from here.
    pub dm: bool,
    /// the sender wears a paint: `Some(true)` when it is hidden on this machine.
    pub paint: Option<bool>,
    /// it is a feed post.
    pub post: bool,
    /// the mod rows: a login that can moderate this room (not known to be refused there), someone else's line.
    pub moderate: bool,
    /// your own post: it can be edited (its first ten minutes).
    pub edit: bool,
    /// your own post or dm line: it can be taken back.
    pub delete: bool,
    /// the line is yours (your own chat line or post): nobody to mention, mute, block, whisper, follow or moderate.
    pub own: bool,
    /// a heatsync login is held: what an account does (a vote, a reaction) shows.
    pub login: bool,
    /// the line has a platform id: what a delete or a pin names.
    pub id: bool,
    /// the person is the room's own streamer: twitch refuses a delete of their line, and both platforms a
    /// timeout or ban of them.
    pub no_delete: bool,
    pub no_hit: bool,
    /// the line can be pinned for the room: a heatsync login, a room with pins (not youtube), and not known
    /// to be refused there.
    pub pin: bool,
}

/// the rows of a line's menu, as action ids, in the order they show: the one order every heatsync app keeps (the
/// site's docs/MENUS.md: the room, talk, copies, the person, card and logs), less what a terminal has no key for,
/// and a post's own rows after. ids the colour map does not have (`emote_menu`, `react`, `tags`) draw in the
/// plain colour.
pub fn line_rows(l: &Line) -> Vec<&'static str> {
    let mut rows = Vec::new();
    let mut put = |on: bool, id: &'static str| {
        if on {
            rows.push(id);
        }
    };
    // someone else's line: their rows. your own keeps the card and the copies
    let other = l.person && !l.own;
    put(l.person, "card");
    put(l.reply, "reply");
    put(other, "mention");
    put(l.thread, "thread");
    put(l.person, "copy_name");
    put(true, "copy_message");
    put(l.person, "copy_to_input");
    put(l.log_link, "copy_link");
    put(l.thread, "copy_thread");
    put(l.links, "open");
    put(l.emotes, "emote_menu");
    put(other, "mute");
    put(other, "block");
    put(other && !l.post, "report");
    put(other && l.whisper, "whisper");
    put(other && l.dm, "dm");
    put(other, "follow");
    put(l.paint == Some(false), "paint_hide");
    put(l.paint == Some(true), "paint_show");
    put(l.emotes, "block_emote");
    // a post: a vote and a reaction need a heatsync login (never your own post's vote), a save does not, and
    // a report is for someone else's
    put(l.post && !l.own && l.login, "upvote");
    put(l.post, "bookmark");
    put(l.post, "remove_bookmark");
    put(l.post && l.login, "react");
    // a chat line with a log link is quoted to the feed too (the site's quote to feed)
    put(l.post || (l.person && l.log_link), "quote");
    put(l.post && !l.own, "report");
    put(l.post, "tags");
    // what is yours to change, last before a moderator's rows, delete the very last of it
    put(l.edit, "edit");
    put(l.delete, "delete");
    let hit = l.moderate && other;
    put(hit && l.id && !l.no_delete, "delete_message");
    put(hit && !l.no_hit, "timeout");
    put(hit && !l.no_hit, "ban");
    put(l.person && l.id && l.pin, "pin");
    // laid out in the one order every heatsync app keeps (the site's docs/MENUS.md); a stable sort, so what
    // the list has no place for (a terminal's open / emote rows, a post's own rows) follows in build order.
    // a chat line's report is the list's report / gift sub; a post's report is a feed row
    rows.sort_by_key(|id| place(id, l.post));
    rows
}

/// the shared order, groups top to bottom: the room (mod rows, pin), talk, copies, the person, card / logs / filter
const ORDER: [&str; 5] = [
    "held_allow held_deny delete_message timeout purge ban unban warn shoutout blocked_terms chat_modes shield mod_tools vip unvip mod unmod pin unpin",
    "reply mention whisper dm",
    "copy_name copy_message copy_link copy_thread copy_to_input quote",
    "follow unfollow block unblock mute unmute no_pings allow_pings hide_in_tab unhide_in_tab paint_hide paint_show",
    "card profile logs filter viewer_card note",
];

fn place(id: &str, post: bool) -> usize {
    let id = if id == "report" && !post {
        "viewer_card"
    } else {
        id
    };
    ORDER
        .iter()
        .enumerate()
        .find_map(|(g, row)| row.split(' ').position(|x| x == id).map(|i| g * 100 + i))
        .unwrap_or(900)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plain_chat_line_offers_its_person_and_copying_and_no_post_or_mod_rows() {
        let l = Line {
            person: true,
            reply: true,
            log_link: true,
            whisper: true,
            dm: true,
            ..Line::default()
        };
        assert_eq!(
            line_rows(&l),
            [
                "reply",
                "mention",
                "whisper",
                "dm",
                "copy_name",
                "copy_message",
                "copy_link",
                "copy_to_input",
                "quote",
                "follow",
                "block",
                "mute",
                "card",
                "report"
            ]
        );
    }

    #[test]
    fn an_event_row_is_only_copied_and_the_mod_rows_need_a_person() {
        let l = Line {
            moderate: true,
            ..Line::default()
        };
        assert_eq!(line_rows(&l), ["copy_message"]);
    }

    #[test]
    fn a_post_a_paint_emotes_and_a_mod_login_add_their_rows_in_place() {
        let l = Line {
            person: true,
            emotes: true,
            links: true,
            paint: Some(true),
            post: true,
            moderate: true,
            login: true,
            id: true,
            pin: true,
            ..Line::default()
        };
        let rows = line_rows(&l);
        assert!(!rows.contains(&"whisper") && !rows.contains(&"reply") && !rows.contains(&"dm"));
        assert!(rows.contains(&"paint_show") && !rows.contains(&"paint_hide"));
        let at = |id| rows.iter().position(|r| *r == id).unwrap();
        assert!(at("open") < at("emote_menu") && at("upvote") > at("block_emote"));
        assert!(
            at("mute") < at("open") && at("tags") > at("card"),
            "a post's own rows follow the list's"
        );
        assert_eq!(rows[0], "delete_message", "a moderator's rows lead");
        assert!(at("pin") < at("card"));
        assert!(!rows.contains(&"edit") && !rows.contains(&"delete"));
        // every row has a colour of its own or is one of the three plain ones
        for id in rows {
            assert!(
                kind(id).is_some() || ["emote_menu", "react", "tags"].contains(&id),
                "{id}"
            );
        }
    }

    #[test]
    fn your_own_post_ends_with_edit_then_delete_and_your_dm_line_with_delete() {
        let post = Line {
            person: true,
            post: true,
            edit: true,
            delete: true,
            own: true,
            login: true,
            ..Line::default()
        };
        let rows = line_rows(&post);
        assert_eq!(rows[rows.len() - 2..], ["edit", "delete"]);
        let dm = Line {
            person: true,
            reply: true,
            delete: true,
            ..Line::default()
        };
        assert_eq!(line_rows(&dm).last(), Some(&"delete"));
        assert!(!line_rows(&dm).contains(&"edit"));
        assert_eq!(kind("edit"), Some(Kind::Plain));
        assert_eq!(kind("delete"), Some(Kind::Danger));
    }

    #[test]
    fn a_room_with_no_pins_has_the_other_mod_rows() {
        let l = Line {
            person: true,
            moderate: true,
            id: true,
            pin: false,
            ..Line::default()
        };
        let rows = line_rows(&l);
        assert!(
            rows.starts_with(&["delete_message", "timeout", "ban"]),
            "{rows:?}"
        );
    }

    /// every context against what each row needs, written here apart from the code: a row shown where it
    /// cannot work fails, and so does one hidden where it works.
    #[test]
    fn each_row_follows_who_can_use_it_in_every_context() {
        for bits in 0..64u32 {
            let b = |i: u32| bits & (1 << i) != 0;
            let (own, moderate, login, post, no_delete, no_hit) =
                (b(0), b(1), b(2), b(3), b(4), b(5));
            let l = Line {
                person: true,
                reply: true,
                whisper: true,
                dm: true,
                post,
                own,
                moderate,
                login,
                id: true,
                pin: true,
                no_delete,
                no_hit,
                ..Line::default()
            };
            let rows = line_rows(&l);
            let say = format!("{l:?}");
            let has = |id: &str| rows.contains(&id);
            // someone else's line only
            for id in [
                "mention", "mute", "block", "whisper", "dm", "follow", "report",
            ] {
                assert_eq!(has(id), !own, "{id} {say}");
            }
            // yours or theirs
            for id in [
                "card",
                "reply",
                "copy_name",
                "copy_message",
                "copy_to_input",
            ] {
                assert!(has(id), "{id} {say}");
            }
            // a post's rows: the vote and the reaction are an account's, a save is not
            assert_eq!(has("upvote"), post && !own && login, "upvote {say}");
            assert_eq!(has("react"), post && login, "react {say}");
            for id in ["bookmark", "remove_bookmark", "tags", "quote"] {
                assert_eq!(has(id), post, "{id} {say}");
            }
            // moderation: a room you moderate, someone else's line, never the streamer's own
            let hit = moderate && !own;
            assert_eq!(has("delete_message"), hit && !no_delete, "delete {say}");
            for id in ["timeout", "ban"] {
                assert_eq!(has(id), hit && !no_hit, "{id} {say}");
            }
            assert!(
                has("pin"),
                "a pin is for any line of a room with pins {say}"
            );
        }
    }

    /// the site's docs/MENUS.md written out again, apart from the code: the one order of a line menu
    #[test]
    fn the_rows_keep_the_shared_order() {
        let list: Vec<Vec<&str>> = [
            "held_allow held_deny delete_message timeout purge ban unban warn shoutout blocked_terms chat_modes shield mod_tools vip unvip mod unmod pin unpin",
            "reply mention whisper dm",
            "copy_name copy_message copy_link copy_thread copy_to_input quote",
            "follow unfollow block unblock mute unmute no_pings allow_pings hide_in_tab unhide_in_tab paint_hide paint_show",
            "card profile logs filter viewer_card note",
        ]
        .iter()
        .map(|g| g.split(' ').collect())
        .collect();
        let slot = |id: &str| {
            let id = if id == "report" { "viewer_card" } else { id };
            list.iter()
                .enumerate()
                .find_map(|(g, row)| row.iter().position(|x| *x == id).map(|i| (g, i)))
        };
        for bits in 0..256u32 {
            let b = |i: u32| bits & (1 << i) != 0;
            let l = Line {
                person: true,
                reply: b(0),
                whisper: b(1),
                dm: b(2),
                log_link: b(3),
                thread: b(4),
                moderate: b(5),
                paint: if b(6) { Some(b(7)) } else { None },
                login: true,
                id: true,
                pin: true,
                ..Line::default()
            };
            let rows = line_rows(&l);
            let placed: Vec<_> = rows.iter().filter_map(|id| slot(id)).collect();
            let mut sorted = placed.clone();
            sorted.sort();
            assert_eq!(placed, sorted, "{rows:?}");
        }
    }
}
