//! the account calls behind the virtual tabs — feed posts, dms, whispers and
//! mention hits — over the heatsync login (`/api/cli/*`). everything here is
//! blocking and runs on its own thread; the answers come back as [`Msg`].

use heatsync_core::crossfollow::Linked;
use heatsync_core::i18n::{tr, trf};
use heatsync_core::slash::AlertCmd;
use heatsync_core::social::{self, Contact, Hit, Next, Page, Row};
use heatsync_core::Platform;
use serde_json::{json, Value};

use crate::hsauth::{explain, Client};

/// conversations whose recent messages load when a tab opens, and how many
/// messages each contributes.
const CONVOS: usize = 8;
const PER_CONVO: usize = 15;

/// what a history load brings: who, their newest messages, how far back each conversation is read, and the
/// list of conversations.
pub(crate) type History = (Vec<Contact>, Vec<Row>, Vec<Page>, Vec<social::Convo>);

/// where a conversation stands after a page of it: the cursor for the next older page, or read to its start.
fn after(v: &Value) -> Next {
    social::next_cursor(v).map_or(Next::Done, Next::More)
}

/// a whisper or dm that went out: the words, and the chat tab (platform and name) they were typed in, if one.
/// the whispers tab shows its own row of it, so a send made there has no chat to be told in.
#[derive(Clone, Debug, Default)]
pub(crate) struct Told {
    pub(crate) from: Option<(Platform, String)>,
    pub(crate) text: String,
}

/// what a finished call tells the UI.
pub(crate) enum Msg {
    /// whisper + dm history, merged oldest-first, who it taught us to address, and how far back each
    /// conversation is read.
    History {
        contacts: Vec<Contact>,
        rows: Vec<Row>,
        pages: Vec<Page>,
        /// every conversation, newest first: what `w` on the whispers tab lists.
        inbox: Vec<social::Convo>,
    },
    /// older whispers and dms, asked for by going past the oldest line of the whispers tab: the rows, and where
    /// each conversation asked stands now (`failed`: none of them answered, and why).
    Older {
        rows: Vec<Row>,
        pages: Vec<Page>,
        failed: Option<String>,
    },
    Hits(Vec<Hit>),
    /// the follow-events checklist's read of the account (followevents.rs).
    FollowEvents(Result<crate::followevents::Loaded, String>),
    /// the follow list, refetched after `follows:changed`.
    Follows(Vec<Contact>),
    /// a whisper / dm went out to them — remembered so the next one skips any lookup, and told back in the
    /// chat it was sent from.
    Sent(Contact, Told),
    /// a whisper twitch took with no heatsync login: who, and the words (told back in its chat like any other).
    Whispered(Contact, Told),
    /// the name matched nobody: why, and the command to put back in the composer.
    Missing(String, String),
    /// a follow went through (or was already so): remember who, so `/unfollow` undoes exactly this
    /// person, and say it.
    Followed {
        name: String,
        id: String,
        say: String,
    },
    /// an unfollow went through: forget them.
    Unfollowed {
        id: String,
        say: String,
    },
    /// a person looked up with no login, to follow on this machine.
    LocalFollow {
        id: String,
        name: String,
        /// the other platform's page, offered after the follow (see `follow::also`).
        also: Option<String>,
    },
    /// `/kickfollows` finished (`kickfollows`): who was found or followed, and how many were there or missed.
    KickFollows(Box<crate::kickfollows::Got>),
    /// a typed name heatsync has no account for, followed on this machine by name for its live lines.
    LocalWatch {
        platform: Platform,
        login: String,
    },
    /// a post made with no login: the site's key to it goes on this machine's list, and the person is told
    /// that only this machine holds it.
    PostTicket {
        id: String,
        secret: String,
    },
    /// a post of this machine's is gone (deleted, or the site says so): its key is dropped, then `say`.
    PostGone {
        id: String,
        say: String,
    },
    /// signed in with emotes kept on this machine, and this account has not been asked: ask once.
    BringAsk(String),
    /// what bringing this machine's emotes into the account did.
    Brought(Box<crate::listsync::Brought>),
    /// the twitch follows read from inside the app (`feedimport`): what it found, or why not.
    FollowsRead(Result<crate::devfollows::Read, String>),
    /// these local follows are on the account now (or never could be): off the device list.
    LocalMoved(Vec<String>),
    /// these device tags and saved posts are on the account now (or never could be): off the machine's lists.
    DeviceMoved {
        tags: Vec<String>,
        saved: Vec<String>,
    },
    /// signed out: these saved posts are gone from the site, so they leave the machine's list.
    SavedGone(Vec<String>),
    /// these locally hidden channels are hidden on the account now (or never could be): off the device list.
    HiddenMoved(Vec<(Platform, String)>),
    /// the server hid this followed channel's event lines.
    EventsHidden {
        platform: Platform,
        channel: String,
    },
    /// the account's note on a person with a heatsync account (empty = it has none).
    NoteFrom {
        platform: Platform,
        login: String,
        pid: String,
        text: String,
    },
    /// the account holds this note now.
    NoteAcked {
        platform: Platform,
        login: String,
        text: String,
    },
    /// a settings file the reading thread is done with: its text, or the locale key of why it was not taken.
    Imported(Result<String, &'static str>),
    /// the answer to writing the tab list: what the server said, and the tabs open here when it was sent.
    TabsPut(
        Result<heatsync_core::tabwrite::Put, String>,
        Vec<heatsync_core::tabwrite::Tab>,
    ),
    /// a page of your saved posts; `more` = it is the next page, not the first.
    Saved(social::SavedPage),
    /// the posts heatsync's admins pinned (`/pinned`): the rows, or `None` when the ask failed.
    Pinned(Option<Vec<(String, String, String)>>),
    /// the people with the most heat (`/trending`): the list, or `None` when the ask failed.
    Trending(Option<Vec<heatsync_core::trending::Trend>>),
    /// your saved emote sets, from the list route: open the list.
    Sets(Vec<heatsync_core::emotesets::Set>),
    /// your current emotes were kept as a set (`existed` = that name was already saved, nothing new).
    SetSaved {
        name: String,
        emotes: u64,
        existed: bool,
    },
    /// the server deleted this set.
    SetGone(u64),
    /// the star on one set is what the server said now.
    Starred {
        id: u64,
        starred: bool,
    },
    /// the tags you follow, name and post count.
    Tags(Vec<(String, u64)>),
    /// how many lines said your name since the list was last looked at (`named.rs`).
    Named(u32),
    /// what came in while the app was closed, as the server counts it.
    Away(heatsync_core::devsync::Away),
    /// your post may still be edited for `left` seconds: it goes in the box.
    EditOpen {
        id: String,
        text: String,
        left: u64,
    },
    /// the thread list named the thread of two you share with `person`; `say` is the words of a refusal of
    /// the call made with it (empty = none).
    Thread {
        person: String,
        thread: String,
        say: String,
    },
    /// a line for the status bar (a send's outcome, or why a load failed).
    Say(String),
    /// what the twitch follows read is doing (`feedimport`): a line for the status bar that a second press of `I` shows again.
    ImportSay(String),
}

/// what a follow or unfollow came to.
#[derive(Debug, PartialEq)]
pub(crate) enum Followed {
    /// followed; the login the server says it followed (when it says one) and the other accounts it
    /// linked to them.
    On(Option<String>, Linked),
    Already,
    Off,
    /// the server knows nobody by that id.
    Nobody,
}

/// the login the server reports for the account it just followed: what is on screen as who was
/// really followed, never what was typed. control characters are dropped.
fn followed_login(v: &Value) -> Option<String> {
    let t = v.get("target")?;
    ["twitch_username", "kick_username", "youtube_username"]
        .iter()
        .filter_map(|k| t.get(k).and_then(Value::as_str))
        .map(|n| {
            n.chars()
                .filter(|c| !c.is_control())
                .take(40)
                .collect::<String>()
        })
        .find(|n| !n.is_empty())
}

/// an id the follow route takes: its own shape, checked before it goes into a path.
pub(crate) use heatsync_core::localfollows::plain_id;

/// the follow route's path. a kick id also names the person (the site cannot look a kick id up).
fn follow_path(id: &str, kick_name: Option<&str>, on: bool) -> String {
    let mut path = format!("/api/cli/follow/{id}");
    if let Some(n) = kick_name.filter(|n| on && plain_id(n)) {
        path.push_str(&format!("?kickUsername={n}"));
    }
    path
}

/// an answer that is not 200 → plain words. `chat` = a send (needs the chat
/// permission), otherwise a read (needs account).
pub(crate) fn fail(base: &str, st: u16, v: &Value, chat: bool) -> String {
    if v.get("needs_consent").and_then(Value::as_bool) == Some(true)
        && !crate::hsauth::consent_old(v)
    {
        return trf("input.social_consent", &[("base", base)]);
    }
    let relink = v.get("relink_required").and_then(Value::as_bool) == Some(true);
    if st == 403 && !relink && v.get("error_code").and_then(Value::as_str) == Some("scope_missing")
    {
        return if chat {
            tr("input.social_no_chat_scope").into()
        } else {
            tr("input.social_no_read_scope").into()
        };
    }
    explain(st, v, base)
}

impl Client {
    fn read(&self, path: &str) -> Result<Value, String> {
        match self.call("GET", path, None)? {
            (200, v) => Ok(v),
            (st, v) => Err(fail(self.base(), st, &v, false)),
        }
    }

    /// the people you follow, as dm-addressable contacts.
    pub(crate) fn follow_contacts(&self) -> Result<Vec<Contact>, String> {
        self.read("/api/cli/following")
            .map(|v| social::following_contacts(&v))
    }

    /// the follow-events checklist: who the account follows and its two lists (`/api/cli/following`,
    /// `/api/cli/settings`). a list the account does not hold, or holds in a shape the site would not take, is
    /// the default: every channel shows, every game.
    pub(crate) fn follow_event_state(&self) -> Result<crate::followevents::Loaded, String> {
        use heatsync_core::followevents as fe;
        let follows = fe::follows_of(&self.read("/api/cli/following")?);
        let v = self.read("/api/cli/settings")?;
        let s = v.get("settings");
        Ok(crate::followevents::Loaded {
            follows,
            channels: s
                .and_then(|s| s.get(fe::CHANNELS_KEY))
                .and_then(fe::parse_channels)
                .unwrap_or_default(),
            games: s
                .and_then(|s| s.get(fe::GAMES_KEY))
                .and_then(fe::parse_games)
                .unwrap_or_default(),
        })
    }

    fn write(&self, path: &str, body: Value) -> Result<Value, String> {
        match self.call("POST", path, Some(body))? {
            (200, v) => Ok(v),
            (st, v) => Err(fail(self.base(), st, &v, true)),
        }
    }

    /// post to the heatsync feed; a reply names the post it answers.
    pub(crate) fn feed_post(
        &self,
        text: &str,
        reply_to: Option<&str>,
        refs: serde_json::Map<String, Value>,
    ) -> Result<(), String> {
        self.write("/api/cli/messages", social::post_body(text, reply_to, refs))
            .map(|_| ())
    }

    /// post to the heatsync feed with another post quoted. true = the quote is on it; false = the quoted
    /// post is gone or hidden and the words went out alone.
    pub(crate) fn feed_quote(
        &self,
        text: &str,
        quoted: &str,
        refs: serde_json::Map<String, Value>,
    ) -> Result<bool, String> {
        self.write("/api/cli/messages", social::quote_body(text, quoted, refs))
            .map(|v| social::quote_kept(&v))
    }

    /// write the tab list (account permission). a stale revision comes back as a conflict carrying the list
    /// the server holds, not as an error.
    pub(crate) fn put_tabs(
        &self,
        list: &[heatsync_core::tabwrite::Raw],
        rev: Option<f64>,
    ) -> Result<heatsync_core::tabwrite::Put, String> {
        use heatsync_core::tabwrite as tw;
        match self.call("PUT", "/api/cli/multichat", Some(tw::body(list, rev)))? {
            (200, v) => Ok(tw::saved(&v)),
            (409, v) => tw::conflict(&v).ok_or_else(|| fail(self.base(), 409, &v, false)),
            (st, v) => Err(fail(self.base(), st, &v, false)),
        }
    }

    /// `/alert ...`: what the person asked of their word alerts, and the line to say: what was done and the
    /// list as the account holds it now (so the numbers a next command names are the ones shown).
    pub(crate) fn alert_run(&self, op: &AlertCmd) -> Result<String, String> {
        let base = "/api/cli/mention-rules";
        let done = match op {
            AlertCmd::List => None,
            AlertCmd::Add { pattern, case } => {
                let body = social::alert_rule(pattern, *case).map_err(|k| tr(k).to_string())?;
                let v = self.alert_call("POST", base, Some(body))?;
                let what = social::alert_named(&v);
                Some(match v.get("backfilling").and_then(Value::as_bool) {
                    Some(true) => {
                        let days = v.get("backfill_days").and_then(Value::as_u64).unwrap_or(0);
                        trf(
                            "alert.armed_back",
                            &[("what", &what), ("days", &days.to_string())],
                        )
                    }
                    _ => trf("alert.armed", &[("what", &what)]),
                })
            }
            AlertCmd::Try {
                pattern,
                case,
                line,
            } => {
                let body =
                    social::alert_try_body(pattern, *case, line).map_err(|k| tr(k).to_string())?;
                let what = body["pattern"].as_str().unwrap_or_default().to_string();
                let v = self.alert_call("POST", &format!("{base}/test"), Some(body))?;
                let key = match v.get("matched").and_then(Value::as_bool) {
                    Some(true) => "alert.try_yes",
                    _ => "alert.try_no",
                };
                // nothing was saved: no list to say after it
                return Ok(trf(key, &[("what", &what)]));
            }
            AlertCmd::Pause(n) | AlertCmd::Resume(n) | AlertCmd::Del(n) => {
                let rules = self.alert_list()?.rules;
                let Some(r) = n
                    .checked_sub(1)
                    .and_then(|i| rules.get(i))
                    .filter(|r| !r.id.is_empty())
                else {
                    return Err(trf("alert.no_such", &[("n", &n.to_string())]));
                };
                let path = format!("{base}/{}", crate::http::urlencode(&r.id));
                let (key, now_on) = match op {
                    AlertCmd::Del(_) => {
                        self.alert_call("DELETE", &path, None)?;
                        ("alert.removed", None)
                    }
                    AlertCmd::Pause(_) => ("alert.paused", Some(false)),
                    _ => ("alert.resumed", Some(true)),
                };
                if let Some(on) = now_on {
                    self.alert_call("PUT", &path, Some(json!({ "enabled": on })))?;
                }
                Some(trf(key, &[("what", &r.pattern)]))
            }
        };
        // the list as it is now; a write that went through is not undone by a list that did not come
        let list = self.alert_list().map(|a| a.say());
        match (done, list) {
            (Some(d), Ok(l)) => Ok(format!("{d} — {l}")),
            (Some(d), Err(_)) => Ok(d),
            (None, l) => l,
        }
    }

    fn alert_call(&self, method: &str, path: &str, body: Option<Value>) -> Result<Value, String> {
        match self.call(method, path, body)? {
            (200, v) => Ok(v),
            (st, v) => Err(explain(st, &v, self.base())),
        }
    }

    /// a page of the posts you saved (account permission): the first, or the one after `cursor`.
    pub(crate) fn saved(&self, cursor: Option<&str>) -> Result<social::SavedPage, String> {
        let mut path = "/api/cli/bookmarks?limit=20".to_string();
        if let Some(c) = cursor {
            path.push_str(&format!("&cursor={}", crate::http::urlencode(c)));
        }
        self.read(&path).map(|v| social::saved_page(&v))
    }

    pub(crate) fn whisper(&self, to: &Contact, text: &str) -> Result<(), String> {
        self.write(
            "/api/cli/twitch/whisper",
            social::whisper_body(&to.id, text),
        )
        .map(|_| ())
    }

    pub(crate) fn dm(
        &self,
        to: &Contact,
        text: &str,
        refs: serde_json::Map<String, serde_json::Value>,
        send_id: &str,
    ) -> Result<(), String> {
        self.write("/api/cli/dm", social::dm_body(&to.id, text, refs, send_id))
            .map(|_| ())
    }

    /// whisper and dm conversations, plus the newest messages of the busiest few.
    /// a half answer (whispers but no dms) still counts; only both failing is an error.
    pub(crate) fn history(&self) -> Result<History, String> {
        let w = self.read("/api/cli/whispers").map(|v| {
            let c = social::whisper_contacts(&v);
            let (rows, pages) = self.threads(&c, "whispers", social::whisper_thread);
            (c, rows, pages, v)
        });
        let d = self.read("/api/cli/dm").map(|v| {
            let c = social::dm_contacts(&v);
            let (rows, pages) = self.threads(&c, "dm", social::dm_thread);
            (c, rows, pages, v)
        });
        let inbox = social::inbox(w.as_ref().ok().map(|t| &t.3), d.as_ref().ok().map(|t| &t.3));
        let (mut contacts, mut rows, mut pages) = (Vec::new(), Vec::new(), Vec::new());
        let (mut err, mut any_ok) = (None, false);
        // follows teach `/dm` ids for people you haven't messaged yet.
        let follows = self
            .read("/api/cli/following")
            .map(|v| social::following_contacts(&v))
            .unwrap_or_default();
        for r in [w, d] {
            match r {
                Ok((c, r, p, _)) => {
                    any_ok = true;
                    contacts.extend(c);
                    rows.extend(r);
                    pages.extend(p);
                }
                Err(e) => err = Some(e),
            }
        }
        if let (false, Some(e)) = (any_ok, err) {
            return Err(e);
        }
        for f in follows {
            if !contacts.iter().any(|c| c.dm && c.id == f.id) {
                contacts.push(f);
            }
        }
        rows.sort_by_key(|r| r.at);
        Ok((contacts, rows, pages, inbox))
    }

    /// the newest messages of the first few conversations, and how far back each conversation is read: the
    /// rest wait to be asked for (`older`).
    fn threads(
        &self,
        who: &[Contact],
        route: &str,
        parse: fn(&Value, &Contact) -> Vec<Row>,
    ) -> (Vec<Row>, Vec<Page>) {
        let (mut rows, mut pages) = (Vec::new(), Vec::new());
        for (i, c) in who.iter().enumerate() {
            let mut next = Next::Unloaded;
            if i < CONVOS {
                if let Ok(v) = self.read(&format!("/api/cli/{route}/{}?limit={PER_CONVO}", c.id)) {
                    rows.extend(parse(&v, c));
                    next = after(&v);
                }
            }
            pages.push(Page {
                who: c.clone(),
                next,
            });
        }
        (rows, pages)
    }

    /// the next page of each of these conversations (the server's cursor says where the last one stopped), and
    /// where each conversation stands now. a conversation that would not answer stands as it did; the error is
    /// told only when none answered.
    pub(crate) fn older(&self, asks: &[Page]) -> (Vec<Row>, Vec<Page>, Option<String>) {
        let (mut rows, mut now, mut err, mut any) = (Vec::new(), Vec::new(), None, false);
        for p in asks {
            let route = if p.who.dm { "dm" } else { "whispers" };
            let mut path = format!("/api/cli/{route}/{}?limit={PER_CONVO}", p.who.id);
            if let Next::More(c) = &p.next {
                path.push_str(&format!("&cursor={}", social::cursor_param(c)));
            }
            match self.read(&path) {
                Ok(v) => {
                    any = true;
                    rows.extend(if p.who.dm {
                        social::dm_thread(&v, &p.who)
                    } else {
                        social::whisper_thread(&v, &p.who)
                    });
                    now.push(Page {
                        who: p.who.clone(),
                        next: after(&v),
                    });
                }
                Err(e) => {
                    err = Some(e);
                    now.push(p.clone());
                }
            }
        }
        (rows, now, err.filter(|_| !any))
    }

    /// the answer to a lookup of a name on `on` (twitch or kick). `Ok(None)` = unknown, or not a name
    /// worth asking about (the login goes into a URL, so only plain names do).
    fn lookup_value(&self, login: &str, on: Platform) -> Result<Option<Value>, String> {
        let plain = !login.is_empty()
            && login.len() <= 25
            && login
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_');
        if !plain {
            return Ok(None);
        }
        match self.call(
            "GET",
            &format!("/api/cli/users/lookup?login={login}&platform={}", on.id()),
            None,
        )? {
            (200, v) => Ok(Some(v)),
            (404, _) => Ok(None),
            (st, v) => Err(fail(self.base(), st, &v, false)),
        }
    }

    /// who `login` (a name on `on`: twitch, or kick for a dm) is on twitch / heatsync.
    pub(crate) fn lookup(
        &self,
        login: &str,
        dm: bool,
        on: Platform,
    ) -> Result<Option<Contact>, String> {
        Ok(self
            .lookup_value(login, on)?
            .and_then(|v| social::lookup_contact(&v, login, dm)))
    }

    /// the id `/follow` needs for a name nobody has shown us a chat line from.
    pub(crate) fn follow_id(&self, login: &str) -> Result<Option<String>, String> {
        Ok(self
            .lookup_value(login, Platform::Twitch)?
            .and_then(|v| social::follow_id(&v)))
    }

    /// follow (or stop following) the person with this id, on heatsync only: nothing is mirrored to
    /// twitch or kick. a kick id needs the name the site checks it against. the route keeps one rate
    /// bucket for both directions.
    pub(crate) fn set_follow(
        &self,
        id: &str,
        kick_name: Option<&str>,
        on: bool,
    ) -> Result<Followed, String> {
        if !plain_id(id) {
            return Ok(Followed::Nobody);
        }
        let path = follow_path(id, kick_name, on);
        let (st, v) = self.call(if on { "POST" } else { "DELETE" }, &path, None)?;
        match (st, on) {
            (200, true) => Ok(Followed::On(
                followed_login(&v),
                v.get("target").map_or_else(Linked::default, |t| {
                    Linked::of(t, "twitch_username", "kick_username")
                }),
            )),
            (200, false) => Ok(Followed::Off),
            // the site's own "already following" answer
            (409, true) => Ok(Followed::Already),
            (404, _) => Ok(Followed::Nobody),
            _ => Err(explain(st, &v, self.base())),
        }
    }

    /// follow this person for the move of a device list: only the answer's status matters (0 = nothing
    /// answered), see `localfollows::verdict`.
    pub(crate) fn follow_status(&self, id: &str, kick_name: Option<&str>) -> u16 {
        if !plain_id(id) {
            return 400;
        }
        self.call("POST", &follow_path(id, kick_name, true), None)
            .map_or(0, |r| r.0)
    }

    /// what your mention rules caught (the server keeps hits while you're away).
    pub(crate) fn mention_hits(&self) -> Result<Vec<Hit>, String> {
        self.read("/api/cli/mention-rules/hits?limit=100")
            .map(|v| social::hits(&v))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hsauth::testkit::{client, Fake};
    use serde_json::json;

    fn c(id: &str, login: &str, dm: bool) -> Contact {
        Contact {
            name: login.into(),
            login: login.into(),
            id: id.into(),
            dm,
        }
    }

    #[test]
    fn a_feed_post_sends_the_documented_body_with_the_bearer() {
        let f = Fake::new(vec![
            Ok((200, json!({"success": true}))),
            Ok((200, json!({}))),
        ]);
        let cl = client(&f);
        cl.feed_post("gm", None, Default::default()).unwrap();
        cl.feed_post("agreed", Some("abc12"), Default::default())
            .unwrap();
        let seen = f.seen.lock().unwrap();
        assert_eq!(seen[0].0, "POST");
        assert_eq!(seen[0].1, "https://h.test/api/cli/messages");
        assert_eq!(seen[0].2.as_deref(), Some("hscli_SECRET"));
        assert_eq!(seen[0].3, Some(json!({"content": "gm"})));
        assert_eq!(
            seen[1].3,
            Some(json!({"content": "agreed", "reply_to": "abc12"}))
        );
    }

    #[test]
    fn sends_hit_the_right_routes() {
        let f = Fake::new(vec![
            Ok((200, json!({"ok": true}))),
            Ok((200, json!({"success": true}))),
        ]);
        let cl = client(&f);
        cl.whisper(&c("42", "bob", false), "hi").unwrap();
        cl.dm(&c("u_7", "cat", true), "yo", Default::default(), "")
            .unwrap();
        let seen = f.seen.lock().unwrap();
        assert_eq!(seen[0].1, "https://h.test/api/cli/twitch/whisper");
        assert_eq!(
            seen[0].3,
            Some(json!({"to_user_id": "42", "message": "hi"}))
        );
        assert_eq!(seen[1].1, "https://h.test/api/cli/dm");
        assert_eq!(seen[1].3, Some(json!({"toUserId": "u_7", "content": "yo"})));
    }

    #[test]
    fn a_dm_carries_the_refs_its_words_are() {
        let f = Fake::new(vec![Ok((200, json!({"success": true})))]);
        let refs = json!({"Pog": {"url": "https://cdn.hs/p.webp", "provider": "7tv"}});
        client(&f)
            .dm(
                &c("u_7", "cat", true),
                "Pog",
                refs.as_object().unwrap().clone(),
                "",
            )
            .unwrap();
        let seen = f.seen.lock().unwrap();
        assert_eq!(
            seen[0].3,
            Some(json!({"toUserId": "u_7", "content": "Pog", "emoteRefs": refs}))
        );
    }

    #[test]
    fn lookup_asks_by_login_and_reads_404_as_nobody() {
        let f = Fake::new(vec![
            Ok((200, json!({"twitch_id": "42", "display_name": "Bob"}))),
            Ok((404, json!({"error": "unknown"}))),
            Ok((200, json!({"twitch_id": "42"}))),
            Ok((200, json!({"heatsync_user_id": "u_9"}))),
        ]);
        let cl = client(&f);
        let tw = Platform::Twitch;
        assert_eq!(cl.lookup("Bob", false, tw).unwrap().unwrap().id, "42");
        assert!(cl.lookup("ghost", false, tw).unwrap().is_none());
        // a heatsync dm needs the heatsync id: a twitch-only answer is nobody
        assert!(cl.lookup("bob", true, tw).unwrap().is_none());
        // a kick name is asked about as a kick name: a kick handle is not a twitch login
        assert_eq!(
            cl.lookup("kickguy", true, Platform::Kick)
                .unwrap()
                .unwrap()
                .id,
            "u_9"
        );
        // never put a weird name in a URL
        assert!(cl.lookup("a/../b", false, tw).unwrap().is_none());
        assert!(cl.lookup("", false, tw).unwrap().is_none());
        let seen = f.seen.lock().unwrap();
        assert_eq!(seen.len(), 4);
        assert_eq!(
            seen[0].1,
            "https://h.test/api/cli/users/lookup?login=Bob&platform=twitch"
        );
        assert_eq!(
            seen[3].1,
            "https://h.test/api/cli/users/lookup?login=kickguy&platform=kick"
        );
    }

    #[test]
    fn refusals_read_in_plain_words() {
        let f = Fake::new(vec![
            Ok((403, json!({"needs_consent": true}))),
            Ok((403, json!({"error_code": "scope_missing"}))),
            Ok((
                401,
                json!({"relink_required": true, "scope_pack": "whispers"}),
            )),
            Ok((403, json!({"error_code": "scope_missing"}))),
            Ok((401, json!({"error_code": "cli_token_invalid"}))),
        ]);
        let cl = client(&f);
        assert!(cl
            .feed_post("x", None, Default::default())
            .unwrap_err()
            .contains("accept the terms"));
        assert!(cl.mention_hits().unwrap_err().contains("tick account"));
        let w = cl.whisper(&c("1", "a", false), "x").unwrap_err();
        assert!(
            w.contains("allow whispers") && w.contains("scopes=whispers"),
            "{w}"
        );
        assert!(cl
            .dm(&c("1", "a", true), "x", Default::default(), "")
            .unwrap_err()
            .contains("chat permission"));
        assert!(crate::hsauth::is_logged_out(
            &cl.mention_hits().unwrap_err()
        ));
    }

    #[test]
    fn history_loads_threads_for_each_conversation_and_merges_by_time() {
        let f = Fake::new(vec![
            Ok((
                200,
                json!({"conversations": [{"other_twitch_id": "42", "other_twitch_login": "bob"}]}),
            )),
            Ok((
                200,
                json!({"messages": [{"from_twitch_id": "42", "from_twitch_login": "bob", "content": "w", "created_at": "2026-10-04T20:00:10.000Z"}]}),
            )),
            Ok((
                200,
                json!({"conversations": [{"other_user_id": "12", "username": "cat"}]}),
            )),
            Ok((
                200,
                json!({"messages": [{"id": "51", "from_user_id": "12", "content": "d", "created_at": "2026-10-04T20:00:05.000Z"}]}),
            )),
            Ok((
                200,
                json!({"following": [{"id": "u9", "username": "streamer"}, {"id": "12", "username": "cat"}]}),
            )),
        ]);
        let (contacts, rows, pages, inbox) = client(&f).history().unwrap();
        // 42 (whisper), 12 (dm), u9 (follow) — 12 is not doubled by the follow list
        assert_eq!(contacts.len(), 3);
        let texts: Vec<_> = rows.iter().map(|r| r.line.line.content.as_str()).collect();
        assert_eq!(texts, ["d", "w"]);
        // a dm row keeps the stored message's id, so a live frame telling it again is the same line
        let ids: Vec<_> = rows.iter().map(|r| r.line.line.id.as_deref()).collect();
        assert_eq!(ids, [Some("d51"), None]);
        // both threads were short pages: read to their start
        assert!(pages.iter().all(|p| p.next == Next::Done), "{pages:?}");
        let seen = f.seen.lock().unwrap();
        assert_eq!(seen[1].1, "https://h.test/api/cli/whispers/42?limit=15");
        assert_eq!(seen[3].1, "https://h.test/api/cli/dm/12?limit=15");
        // the list of conversations comes from the same two answers, nothing more is asked for it
        let who: Vec<_> = inbox.iter().map(|c| c.who.login.as_str()).collect();
        assert_eq!(who, ["bob", "cat"]);
        assert_eq!(seen.len(), 5);
    }

    // ten whisper conversations: the newest eight load, each remembering where its page stopped; the last two
    // wait unread, and asking for older reads them first, then goes back by the cursor
    #[test]
    fn the_rest_of_the_conversations_wait_and_older_reads_them_then_pages_back_by_cursor() {
        let convos: Vec<_> = (1..=10)
            .map(|i| json!({"other_twitch_id": i.to_string(), "other_twitch_login": format!("p{i}")}))
            .collect();
        let msg = |t: &str| json!({"messages": [{"from_twitch_id": "1", "from_twitch_login": "p1", "content": t, "created_at": "2026-10-04T20:00:10.000Z"}]});
        let mut replies = vec![Ok((200, json!({"conversations": convos})))];
        // the first conversation's page was full: the server hands back a cursor
        replies.push(Ok((
            200,
            json!({"messages": msg("a")["messages"], "nextCursor": "ab+/=="}),
        )));
        replies.extend((2..=8).map(|_| Ok((200, msg("b")))));
        replies.push(Ok((200, json!({"conversations": []}))));
        replies.push(Ok((200, json!({"following": []}))));
        let f = Fake::new(replies);
        let (_, rows, pages, _) = client(&f).history().unwrap();
        assert_eq!(rows.len(), 8);
        assert_eq!(pages.len(), 10);
        assert_eq!(pages[0].next, Next::More("ab+/==".into()));
        assert!(pages[1..8].iter().all(|p| p.next == Next::Done));
        assert!(pages[8..].iter().all(|p| p.next == Next::Unloaded));
        let ask: Vec<Page> = social::pages_to_ask(&pages, 8)
            .into_iter()
            .map(|i| pages[i].clone())
            .collect();
        assert_eq!(ask.len(), 3, "the two unread, then the one with more");
        let g = Fake::new(vec![
            Ok((200, msg("c"))),
            Ok((200, msg("d"))),
            Ok((200, msg("e"))),
        ]);
        let (older, now, err) = client(&g).older(&ask);
        assert_eq!((older.len(), err), (3, None));
        assert!(now.iter().all(|p| p.next == Next::Done));
        let seen = g.seen.lock().unwrap();
        assert_eq!(seen[0].1, "https://h.test/api/cli/whispers/9?limit=15");
        assert_eq!(seen[1].1, "https://h.test/api/cli/whispers/10?limit=15");
        assert_eq!(
            seen[2].1, "https://h.test/api/cli/whispers/1?limit=15&cursor=ab%2B%2F%3D%3D",
            "the cursor goes out written for an address"
        );
    }

    #[test]
    fn older_keeps_a_conversation_that_would_not_answer_as_it_was_and_tells_only_when_none_did() {
        let ask = vec![
            Page {
                who: c("1", "a", false),
                next: Next::Unloaded,
            },
            Page {
                who: c("2", "b", true),
                next: Next::More("x==".into()),
            },
        ];
        let f = Fake::new(vec![Err("down".into()), Ok((200, json!({"messages": []})))]);
        let (_, now, err) = client(&f).older(&ask);
        assert_eq!(now[0], ask[0], "unchanged, to be asked again");
        assert_eq!(now[1].next, Next::Done);
        assert_eq!(err, None);
        let g = Fake::new(vec![Err("down".into()), Err("down".into())]);
        let (_, now, err) = client(&g).older(&ask);
        assert_eq!(now, ask);
        assert!(err.is_some());
        assert_eq!(
            f.seen.lock().unwrap()[1].1,
            "https://h.test/api/cli/dm/2?limit=15&cursor=x%3D%3D"
        );
    }

    #[test]
    fn history_survives_one_half_failing_but_not_both() {
        let f = Fake::new(vec![
            Ok((200, json!({"conversations": []}))),
            Ok((403, json!({"error_code": "scope_missing"}))),
            Ok((403, json!({"error_code": "scope_missing"}))),
        ]);
        assert!(client(&f).history().is_ok());
        let g = Fake::new(vec![
            Ok((403, json!({"error_code": "scope_missing"}))),
            Ok((403, json!({"error_code": "scope_missing"}))),
            Ok((403, json!({"error_code": "scope_missing"}))),
        ]);
        assert!(client(&g).history().is_err());
    }

    fn rules() -> Value {
        json!({"limit": 5, "rules": [
            {"id": 11, "pattern": "gg", "enabled": true},
            {"id": 12, "pattern": "pog", "enabled": false}]})
    }

    fn alerts(f: &std::sync::Arc<Fake>, op: AlertCmd) -> Result<String, String> {
        client(f).alert_run(&op)
    }

    #[test]
    fn alert_add_writes_one_rule_and_says_the_list_as_it_is_now() {
        let f = Fake::new(vec![
            Ok((
                200,
                json!({"rule": {"id": 13, "pattern": "good game"}, "backfilling": true, "backfill_days": 30}),
            )),
            Ok((200, rules())),
        ]);
        let say = alerts(
            &f,
            AlertCmd::Add {
                pattern: "good game".into(),
                case: false,
            },
        )
        .unwrap();
        assert_eq!(
            say,
            "armed: good game · looking back 30 days — alerts 1/5: #1 gg · #2 pog (off)"
        );
        let seen = f.seen.lock().unwrap();
        assert_eq!(
            (seen[0].0.as_str(), seen[0].1.as_str()),
            ("POST", "https://h.test/api/cli/mention-rules")
        );
        assert_eq!(
            seen[0].3,
            Some(json!({"rule_type": "phrase", "pattern": "good game"}))
        );
        assert_eq!(seen[1].1, "https://h.test/api/cli/mention-rules");
        assert_eq!(seen[0].2.as_deref(), Some("hscli_SECRET"));
    }

    #[test]
    fn alert_try_asks_the_accounts_test_and_says_yes_or_no_and_saves_nothing() {
        let f = Fake::new(vec![
            Ok((200, json!({"matched": true}))),
            Ok((200, json!({"matched": false}))),
            Ok((400, json!({"error": "invalid regex: nested repeats"}))),
        ]);
        let op = |p: &str, case, line: &str| AlertCmd::Try {
            pattern: p.into(),
            case,
            line: line.into(),
        };
        assert_eq!(
            alerts(&f, op("gg wp", false, "that was gg wp")).unwrap(),
            "gg wp would catch that line"
        );
        assert_eq!(
            alerts(&f, op("Me_own", true, "me_own is here")).unwrap(),
            "Me_own would not catch that line"
        );
        assert!(alerts(&f, op("/(a+)+$/", false, "aaa"))
            .unwrap_err()
            .contains("invalid regex"));
        let seen = f.seen.lock().unwrap();
        assert_eq!(seen.len(), 3, "no list asked for, nothing written");
        assert_eq!(
            (seen[0].0.as_str(), seen[0].1.as_str()),
            ("POST", "https://h.test/api/cli/mention-rules/test")
        );
        assert_eq!(
            seen[0].3,
            Some(json!({"rule_type": "phrase", "pattern": "gg wp", "message": "that was gg wp"}))
        );
        assert_eq!(seen[1].3.as_ref().unwrap()["case_sensitive"], true);
        assert_eq!(seen[2].3.as_ref().unwrap()["rule_type"], "regex");
    }

    #[test]
    fn alert_try_with_a_line_too_long_or_a_pattern_too_long_never_goes() {
        let f = Fake::new(vec![]);
        let long = "x".repeat(201);
        let op = AlertCmd::Try {
            pattern: long,
            case: false,
            line: "hi".into(),
        };
        assert_eq!(alerts(&f, op).unwrap_err(), tr("alert.too_long"));
        assert!(f.seen.lock().unwrap().is_empty());
    }

    #[test]
    fn alert_add_sends_a_regex_and_case_only_when_asked_and_a_too_long_one_never_goes() {
        let f = Fake::new(vec![
            Ok((200, json!({"rule": {"pattern": "^gg"}}))),
            Ok((200, rules())),
        ]);
        alerts(
            &f,
            AlertCmd::Add {
                pattern: "/^gg/".into(),
                case: true,
            },
        )
        .unwrap();
        assert_eq!(
            f.seen.lock().unwrap()[0].3,
            Some(json!({"rule_type": "regex", "pattern": "^gg", "case_sensitive": true}))
        );
        let g = Fake::new(vec![]);
        let e = alerts(
            &g,
            AlertCmd::Add {
                pattern: "x".repeat(201),
                case: false,
            },
        )
        .unwrap_err();
        assert!(e.contains("200"), "{e}");
        assert!(g.seen.lock().unwrap().is_empty());
    }

    #[test]
    fn alert_pause_resume_and_del_name_the_rule_by_the_number_the_list_shows() {
        let f = Fake::new(vec![
            Ok((200, rules())),
            Ok((200, json!({"rule": {"id": 12}}))),
            Ok((200, rules())),
            Ok((200, rules())),
            Ok((200, json!({"rule": {"id": 12}}))),
            Ok((200, rules())),
            Ok((200, rules())),
            Ok((200, json!({"success": true}))),
            Ok((200, json!({"limit": 5, "rules": []}))),
        ]);
        let say = alerts(&f, AlertCmd::Pause(2)).unwrap();
        assert!(say.starts_with("paused: pog — alerts "), "{say}");
        alerts(&f, AlertCmd::Resume(2)).unwrap();
        let say = alerts(&f, AlertCmd::Del(1)).unwrap();
        assert_eq!(
            say,
            "removed: gg — you have no word alerts yet — /alert add <word> makes one"
        );
        let s = f.seen.lock().unwrap();
        assert_eq!(
            (s[1].0.as_str(), s[1].1.as_str()),
            ("PUT", "https://h.test/api/cli/mention-rules/12")
        );
        assert_eq!(s[1].3, Some(json!({"enabled": false})));
        assert_eq!(s[4].3, Some(json!({"enabled": true})));
        assert_eq!(
            (s[7].0.as_str(), s[7].1.as_str()),
            ("DELETE", "https://h.test/api/cli/mention-rules/11")
        );
    }

    #[test]
    fn a_number_that_is_not_on_the_list_writes_nothing() {
        for n in [0, 3] {
            let f = Fake::new(vec![Ok((200, rules()))]);
            let e = alerts(&f, AlertCmd::Del(n)).unwrap_err();
            assert_eq!(e, format!("no alert #{n} — /alert shows the numbers"));
            assert_eq!(f.seen.lock().unwrap().len(), 1, "only the list was read");
        }
    }

    #[test]
    fn the_servers_own_words_for_a_refusal_are_shown_and_never_log_you_out() {
        let add = |reply| {
            alerts(
                &Fake::new(vec![Ok(reply)]),
                AlertCmd::Add {
                    pattern: "/(/".into(),
                    case: false,
                },
            )
            .unwrap_err()
        };
        assert_eq!(
            add((400, json!({"error": "invalid regex: unclosed group"}))),
            "invalid regex: unclosed group"
        );
        let full = add((
            403,
            json!({"error": "free accounts run 5 alerts; plus runs 50", "error_code": "plus_required", "limit": 5, "plus_limit": 50}),
        ));
        assert_eq!(full, "free accounts run 5 alerts; plus runs 50");
        let old = add((
            403,
            json!({"error": "this login needs the newest permission — run heatsync-tui login", "error_code": "consent_outdated"}),
        ));
        assert!(old.contains("newest permission"), "{old}");
        assert!(!heatsync_core::sanitize::clean(&old).is_empty());
        assert!(!crate::hsauth::is_logged_out(&old), "{old}");
        // a rule that is gone by the time it is written: the server says so
        let gone = alerts(
            &Fake::new(vec![
                Ok((200, rules())),
                Ok((404, json!({"error": "rule not found"}))),
            ]),
            AlertCmd::Pause(1),
        )
        .unwrap_err();
        assert_eq!(gone, "rule not found");
    }

    #[test]
    fn a_write_that_went_through_is_said_even_if_the_list_after_it_does_not_come() {
        let f = Fake::new(vec![
            Ok((200, json!({"rule": {"pattern": "gg"}}))),
            Err("down".into()),
        ]);
        let say = alerts(
            &f,
            AlertCmd::Add {
                pattern: "gg".into(),
                case: false,
            },
        )
        .unwrap();
        assert_eq!(say, "armed: gg");
    }

    #[test]
    fn plain_alert_is_the_list() {
        let f = Fake::new(vec![Ok((200, rules()))]);
        assert_eq!(
            alerts(&f, AlertCmd::List).unwrap(),
            "alerts 1/5: #1 gg · #2 pog (off)"
        );
        assert_eq!(f.seen.lock().unwrap().len(), 1);
    }
}
