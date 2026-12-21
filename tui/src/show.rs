//! three switches of what the screen shows, each the account's own (`hs_show_pronouns`, `sevenTvPaints`,
//! `pickerRoomOnly`) and kept in the config file like the rest: a card names a chatter's pronouns, a 7tv paint
//! colours a name, and the emote list (`/emotes`) holds only what works in this room.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Show {
    /// a card names the chatter's pronouns (`pronouns=off` leaves them out and never asks; on by default).
    pub(crate) pronouns: bool,
    /// a 7tv name paint colours a name (`seventv_paints=off`: the name stays plain; a heatsync paint still
    /// shows; on by default).
    pub(crate) seventv: bool,
    /// the emote list leaves out what nothing here holds (`picker_here=on`; off by default, the site's chip).
    pub(crate) here: bool,
}

impl Default for Show {
    fn default() -> Show {
        Show {
            pronouns: true,
            seventv: true,
            here: false,
        }
    }
}
