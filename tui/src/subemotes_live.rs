//! the real doors of `subemotes`: twitch's own api with the terminal's twitch login, and the heatsync
//! account's route. the twitch token is sent to twitch alone, as the bearer of its own api call.

use std::sync::Mutex;

use heatsync_core::emote::Emote;
use serde_json::Value;

use crate::grant::{agent, Check, Source};
use crate::hsauth::Client;
use crate::subemotes::{Me, Said, Wire};

const HELIX: &str = "https://api.twitch.tv/helix/chat/emotes/user";
/// the permission twitch asks for before it says whose emotes a login may use
const SCOPE: &str = "user:read:emotes";
/// one page is a few hundred rows; this is far past any real answer
const MAX_BODY: u64 = 2 << 20;
/// the sets a login holds change with a sub bought or lapsed: read again after this long
const SETS_KEEP_SECS: u64 = 10 * 60;

pub(crate) struct Live {
    pub twitch: Option<std::sync::Arc<Source>>,
    pub hs: Option<Client>,
    /// the login's set emotes, and when they were read: every room's ask shares one read
    pub sets: Mutex<Option<(u64, Vec<Emote>)>>,
}

impl Wire for Live {
    fn room_id(&self, login: &str) -> Option<u64> {
        crate::http::twitch_user_id(login)
    }

    fn me(&self) -> Option<Said<Me>> {
        let src = self.twitch.as_ref()?;
        let (token, check) = src.look(crate::clock::now_secs() as i64)?;
        Some(match check {
            Check::Valid {
                client_id,
                user_id,
                scopes,
                ..
            } => {
                if client_id.is_empty() || user_id.is_empty() {
                    Said::Down
                } else if !scopes.iter().any(|s| s == SCOPE) {
                    Said::NoScope
                } else {
                    Said::Ok(Me {
                        token,
                        client_id,
                        user_id,
                    })
                }
            }
            // an ended login is the login watcher's to say; a check that could not be made is tried later
            Check::Invalid | Check::Down => Said::Down,
        })
    }

    fn helix(&self, me: &Me, room: u64, after: Option<&str>) -> Said<Value> {
        let mut req = agent()
            .get(HELIX)
            .query("user_id", &me.user_id)
            .query("broadcaster_id", room.to_string())
            .header("Authorization", &format!("Bearer {}", me.token))
            .header("Client-Id", &me.client_id);
        if let Some(a) = after {
            req = req.query("after", a);
        }
        let Ok(mut r) = req.call() else {
            return Said::Down;
        };
        match r.status().as_u16() {
            200 => r
                .body_mut()
                .with_config()
                .limit(MAX_BODY)
                .read_json()
                .map_or(Said::Down, Said::Ok),
            // twitch's word for a login made before the permission existed
            401 | 403 => Said::NoScope,
            _ => Said::Down,
        }
    }

    fn account(&self, room: u64) -> Option<Said<Value>> {
        let c = self.hs.as_ref()?;
        Some(crate::subemotes::account_said(c.call(
            "GET",
            &format!("/api/cli/emotes/subscriptions?room={room}"),
            None,
        )))
    }

    fn sets(&self) -> Option<Said<Vec<Emote>>> {
        let src = self.twitch.as_ref()?;
        let now = crate::clock::now_secs();
        if let Some((at, list)) = self.sets.lock().ok()?.as_ref() {
            if now.saturating_sub(*at) < SETS_KEEP_SECS {
                return Some(Said::Ok(list.clone()));
            }
        }
        let (token, check) = src.look(now as i64)?;
        let Check::Valid {
            login, client_id, ..
        } = check
        else {
            return Some(Said::Down);
        };
        if login.is_empty() || client_id.is_empty() {
            return Some(Said::Down);
        }
        let Some(tag) = crate::subemotes_sets::hello(&login, &token) else {
            return Some(Said::Down);
        };
        let ids = crate::subemotes_sets::ids(&tag);
        let Some(list) = crate::subemotes_sets::read(&token, &client_id, &ids) else {
            return Some(Said::Down);
        };
        if let Ok(mut kept) = self.sets.lock() {
            *kept = Some((now, list.clone()));
        }
        Some(Said::Ok(list))
    }
}
