//! learns the name of the other channel of a shared chat, once per room, off the draw path.

use heatsync_core::sharedroom;

/// a line from a shared chat: ask the server who the room is, if nobody has yet.
pub fn learn(id: &str) {
    if id.is_empty() || !sharedroom::want(id) {
        return;
    }
    let id = id.to_string();
    std::thread::spawn(move || match crate::http::twitch_login_of(&id) {
        Some(login) => sharedroom::named(&id, &login),
        None => sharedroom::gave_up(&id),
    });
}
