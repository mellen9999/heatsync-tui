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
