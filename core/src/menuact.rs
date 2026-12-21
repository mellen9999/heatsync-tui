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
    /// the mod rows: a login that can moderate, a chat room's line.
    pub moderate: bool,
    /// your own post: it can be edited (its first ten minutes).
    pub edit: bool,
    /// your own post or dm line: it can be taken back.
    pub delete: bool,
    /// the room has no pins (youtube): the mod rows go without one.
    pub pinless: bool,
}

/// the rows of a line's menu, as action ids, in the order they show: who said it and answering first,
/// then copying, then the person, the post, and a moderator's rows last (a login that is no mod there
/// meets them least). the same order as the desktop app's line menu, less what a terminal has no key
/// for. ids the colour map does not have (`emote_menu`, `react`, `tags`) draw in the plain colour.
pub fn line_rows(l: &Line) -> Vec<&'static str> {
    let mut rows = Vec::new();
    let mut put = |on: bool, id: &'static str| {
        if on {
            rows.push(id);
        }
    };
    put(l.person, "card");
    put(l.reply, "reply");
    put(l.person, "mention");
    put(l.thread, "thread");
    put(l.person, "copy_name");
    put(true, "copy_message");
    put(l.person, "copy_to_input");
    put(l.log_link, "copy_link");
    put(l.thread, "copy_thread");
    put(l.links, "open");
    put(l.emotes, "emote_menu");
    put(l.person, "mute");
    put(l.person, "block");
    put(l.person && !l.post, "report");
    put(l.person && l.whisper, "whisper");
    put(l.person && l.dm, "dm");
    put(l.person, "follow");
    put(l.paint == Some(false), "paint_hide");
    put(l.paint == Some(true), "paint_show");
    put(l.emotes, "block_emote");
    for id in [
        "upvote",
        "bookmark",
        "remove_bookmark",
        "react",
        "quote",
        "report",
        "tags",
    ] {
        // a chat line with a log link is quoted to the feed too (the site's quote to feed)
        put(l.post || (id == "quote" && l.person && l.log_link), id);
    }
    // what is yours to change, last before a moderator's rows, delete the very last of it
    put(l.edit, "edit");
    put(l.delete, "delete");
    for id in ["delete_message", "timeout", "ban", "pin"] {
        put(l.moderate && l.person && !(id == "pin" && l.pinless), id);
    }
    rows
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
                "card",
                "reply",
                "mention",
                "copy_name",
                "copy_message",
                "copy_to_input",
                "copy_link",
                "mute",
                "block",
                "report",
                "whisper",
                "dm",
                "follow",
                "quote"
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
            ..Line::default()
        };
        let rows = line_rows(&l);
        assert!(!rows.contains(&"whisper") && !rows.contains(&"reply") && !rows.contains(&"dm"));
        assert!(rows.contains(&"paint_show") && !rows.contains(&"paint_hide"));
        let at = |id| rows.iter().position(|r| *r == id).unwrap();
        assert!(at("open") < at("emote_menu") && at("emote_menu") < at("mute"));
        assert!(at("upvote") > at("block_emote") && at("tags") < at("delete_message"));
        assert_eq!(rows.last(), Some(&"pin"), "a moderator's rows come last");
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
            pinless: true,
            ..Line::default()
        };
        let rows = line_rows(&l);
        assert!(
            rows.ends_with(&["delete_message", "timeout", "ban"]),
            "{rows:?}"
        );
    }
}
