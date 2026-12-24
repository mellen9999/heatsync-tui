//! the account side of the virtual tabs: dms, whispers and mention-rule hits
//! as the `/api/cli/*` routes return them, and the request bodies for sending.
//! pure — no network; the tui does the calls and feeds the answers here.

use serde_json::{json, Value};

use crate::emote::Emote;
use crate::i18n::{tr, trf};
use crate::proto::{field, platform_or_twitch, special_chat, str_or_num, SpecialLine};
use crate::{Platform, TabKind, Tag, TagKind};

/// someone you can whisper or dm: `id` is the twitch id (whisper) or the
/// heatsync user id (dm) — what the send routes want instead of a name.
#[derive(Clone, Debug, PartialEq)]
pub struct Contact {
    pub name: String,
    /// lowercase match key (the twitch login, or the heatsync username).
    pub login: String,
    pub id: String,
    pub dm: bool,
}

/// a history row with the time it happened, so threads merge chronologically.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub at: i64,
    pub line: SpecialLine,
}

/// how far back one conversation has been read: not at all yet, as far as the cursor it was answered with
/// (the next page older starts there), or to its first message.
#[derive(Clone, Debug, PartialEq)]
pub enum Next {
    Unloaded,
    More(String),
    Done,
}

/// one conversation and how much of it is held (the whispers tab loads more of it when asked).
#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    pub who: Contact,
    pub next: Next,
}

/// the cursor a thread page was answered with, for asking the page older than it. only what a cursor is made
/// of (base64, short) goes back out: it goes into an address.
pub fn next_cursor(v: &Value) -> Option<String> {
    v.get("nextCursor")
        .and_then(Value::as_str)
        .filter(|c| {
            !c.is_empty()
                && c.len() <= 256
                && c.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='))
        })
        .map(str::to_string)
}

/// a cursor as an address carries it: base64's `+`, `/` and `=` written out.
pub fn cursor_param(c: &str) -> String {
    c.replace('+', "%2B")
        .replace('/', "%2F")
        .replace('=', "%3D")
}

/// the pages to ask for next, at most `n`: conversations not read at all first (newest first, as listed), then
/// the ones with older messages left. a finished conversation is never asked.
pub fn pages_to_ask(pages: &[Page], n: usize) -> Vec<usize> {
    let pick = |want: fn(&Next) -> bool| {
        pages
            .iter()
            .enumerate()
            .filter(move |(_, p)| want(&p.next))
            .map(|(i, _)| i)
    };
    pick(|n| matches!(n, Next::Unloaded))
        .chain(pick(|n| matches!(n, Next::More(_))))
        .take(n)
        .collect()
}

/// one server-side mention-rule hit.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    /// the platform message id, when the rule match knew it (dedupe key).
    pub id: Option<String>,
    pub platform: Platform,
    pub channel: String,
    pub user: String,
    pub text: String,
    pub at: i64,
}

/// `POST /api/cli/messages`: a feed post, or a reply when `reply_to` is set. `refs` are the emotes its words are
/// (`EmoteSet::dm_refs`, the shape the site files with a post): none, no key.
pub fn post_body(
    content: &str,
    reply_to: Option<&str>,
    refs: serde_json::Map<String, Value>,
) -> Value {
    let mut b = json!({ "content": content });
    if let Some(r) = reply_to.filter(|r| !r.is_empty()) {
        b["reply_to"] = json!(r);
    }
    if !refs.is_empty() {
        b["emote_refs"] = Value::Object(refs);
    }
    b
}

/// `POST /api/cli/messages` quoting another post: the same body as a post, with the quoted post's id.
pub fn quote_body(content: &str, quoted: &str, refs: serde_json::Map<String, Value>) -> Value {
    let mut b = post_body(content, None, refs);
    b["quoted_message_id"] = json!(quoted);
    b
}

/// did the answer to a quoting post keep the quote? the route posts the line without it when the quoted post
/// is gone or hidden, and says so with a null `quoted_message_id`.
pub fn quote_kept(v: &Value) -> bool {
    v.get("quoted_message_id").is_some_and(|q| !q.is_null())
}

/// a page of the posts you saved: `GET /api/cli/bookmarks`.
#[derive(Debug, Default, PartialEq)]
pub struct SavedPage {
    /// (the post's id, who wrote it, its words on one line), newest saved first.
    pub rows: Vec<(String, String, String)>,
    /// how many posts are saved in all.
    pub total: u64,
    /// the cursor of the next page, when there is one.
    pub next: Option<String>,
}

/// most characters of a saved post's words a row shows.
const SAVED_WORDS: usize = 100;

/// one post of a list route as a row: (its id, who wrote it, its words on one line). the first of `who`
/// that is set names the writer. `None` with no id (it could be neither opened nor quoted).
fn post_row(b: &Value, who: [&str; 2]) -> Option<(String, String, String)> {
    let one_line = |s: &str, max: usize| -> String {
        let flat: Vec<&str> = s.split_whitespace().collect();
        crate::sanitize::clean(&flat.join(" "))
            .chars()
            .take(max)
            .collect()
    };
    let id: String = b
        .get("base36_id")
        .and_then(Value::as_str)?
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(16)
        .collect();
    let s = |k: &str| b.get(k).and_then(Value::as_str).unwrap_or_default();
    let name = who
        .iter()
        .map(|k| s(k))
        .find(|w| !w.is_empty())
        .unwrap_or_default();
    (!id.is_empty()).then(|| (id, one_line(name, 40), one_line(s("content"), SAVED_WORDS)))
}

/// one post read from the public message route (`GET /api/messages/<id>`, no login) as a saved-list row: a
/// signed-out reader's saved list keeps ids only. `None` when the answer is not the post asked for.
pub fn message_row(v: &Value, id: &str) -> Option<(String, String, String)> {
    post_row(v, ["username", "display_name"]).filter(|r| r.0 == id)
}

/// `GET /api/messages/pinned`: the posts heatsync's admins pinned (the top of the feed), as rows the way
/// saved posts are. a list with no `messages` key is read as the list itself.
pub fn pinned_rows(v: &Value) -> Vec<(String, String, String)> {
    let list = if v.is_array() {
        Some(v)
    } else {
        v.get("messages")
    };
    list.and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|m| post_row(m, ["display_name", "username"]))
        .collect()
}

/// the route's answer as rows: every word of it is the server's, so control characters go and the
/// words fit one line. a row with no id is dropped (it could be neither opened nor quoted).
pub fn saved_page(v: &Value) -> SavedPage {
    let rows = v
        .get("bookmarks")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|b| post_row(b, ["author_username", "posted_username"]))
        .collect();
    let next = v
        .get("hasMore")
        .and_then(Value::as_bool)
        .filter(|m| *m)
        .and_then(|_| v.get("nextCursor").and_then(Value::as_str))
        .filter(|c| (1..=400).contains(&c.len()))
        .filter(|c| {
            c.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'=' | b'-' | b'_'))
        })
        .map(str::to_string);
    SavedPage {
        rows,
        total: v.get("total").and_then(Value::as_u64).unwrap_or(0),
        next,
    }
}

/// `POST /api/cli/dm`. `refs` are the emotes its words are (`EmoteSet::dm_refs`), kept by the server
/// beside the body and handed back to every app that reads the dm; none, no key. `send_id` is one id per
/// press of send, reused by a retry of that line: the server stores a dm once per id (none, no key).
pub fn dm_body(
    to_user_id: &str,
    content: &str,
    refs: serde_json::Map<String, Value>,
    send_id: &str,
) -> Value {
    let mut b = json!({ "toUserId": to_user_id, "content": content });
    if !send_id.is_empty() {
        b["sendId"] = json!(send_id);
    }
    if !refs.is_empty() {
        b["emoteRefs"] = Value::Object(refs);
    }
    b
}

/// `POST /api/cli/twitch/whisper` (the id must be digits).
pub fn whisper_body(to_user_id: &str, message: &str) -> Value {
    json!({ "to_user_id": to_user_id, "message": message })
}

/// ids go into a URL path: a twitch id is digits, a heatsync id letters,
/// digits, `_` and `-` — refuse anything else before it gets there
fn id_ok(id: &str, dm: bool) -> bool {
    !id.is_empty()
        && id.len() <= 50
        && id.bytes().all(|b| {
            b.is_ascii_digit() || (dm && (b.is_ascii_alphabetic() || b == b'_' || b == b'-'))
        })
}

pub(crate) fn contact(name: String, login: &str, id: String, dm: bool) -> Option<Contact> {
    let login = crate::sanitize::clean(login).to_lowercase();
    (id_ok(&id, dm) && !login.is_empty()).then_some(Contact {
        name: if name.is_empty() { login.clone() } else { name },
        login,
        id,
        dm,
    })
}

/// `GET /api/cli/whispers`: who you have whispered with, plus the last person
/// who whispered you (what `/r` would answer).
pub fn whisper_contacts(v: &Value) -> Vec<Contact> {
    let mut out: Vec<Contact> = v
        .get("conversations")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|c| {
            let login = field(c, "other_twitch_login");
            let name = field(c, "other_twitch_display");
            contact(name, &login, str_or_num(c, &["other_twitch_id"])?, false)
        })
        .collect();
    if let Some(l) = v.get("last_received") {
        let login = field(l, "login");
        if let Some(c) =
            str_or_num(l, &["twitch_id"]).and_then(|id| contact(String::new(), &login, id, false))
        {
            if !out.iter().any(|o| o.id == c.id) {
                out.push(c);
            }
        }
    }
    out
}

/// `GET /api/cli/dm`.
pub fn dm_contacts(v: &Value) -> Vec<Contact> {
    v.get("conversations")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|c| {
            let login = field(c, "username");
            let name = field(c, "display_name");
            contact(name, &login, str_or_num(c, &["other_user_id"])?, true)
        })
        .collect()
}

/// one conversation in the list of them (the site's dm inbox): who, its newest line cut short, when (unix
/// seconds) and how many of theirs you have not read.
#[derive(Clone, Debug, PartialEq)]
pub struct Convo {
    pub who: Contact,
    pub last: String,
    pub at: i64,
    pub unread: u64,
}

/// how much of a conversation's newest line the list shows (the site's inbox cut).
pub const PREVIEW_CHARS: usize = 60;

/// a line as the list shows it: on one line, cut short.
pub fn preview(text: &str) -> String {
    crate::sanitize::clean(text)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(PREVIEW_CHARS)
        .collect()
}

/// the conversations `GET /api/cli/whispers` (twitch) and `GET /api/cli/dm` (heatsync) list, newest first.
/// either answer may be missing (that side failed): the other still lists.
pub fn inbox(whispers: Option<&Value>, dms: Option<&Value>) -> Vec<Convo> {
    let rows = |v: Option<&Value>| {
        v.and_then(|v| v.get("conversations"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    };
    let one = |c: &Value, who: Option<Contact>| {
        Some(Convo {
            who: who?,
            last: preview(c.get("content").and_then(Value::as_str).unwrap_or("")),
            at: at(c),
            unread: c
                .get("unread_count")
                .and_then(|n| n.as_u64().or_else(|| n.as_str()?.parse().ok()))
                .unwrap_or(0),
        })
    };
    let mut out: Vec<Convo> = rows(whispers)
        .iter()
        .filter_map(|c| {
            let who = str_or_num(c, &["other_twitch_id"]).and_then(|id| {
                let login = field(c, "other_twitch_login");
                contact(field(c, "other_twitch_display"), &login, id, false)
            });
            one(c, who)
        })
        .chain(rows(dms).iter().filter_map(|c| {
            let who = str_or_num(c, &["other_user_id"])
                .and_then(|id| contact(field(c, "display_name"), &field(c, "username"), id, true));
            one(c, who)
        }))
        .collect();
    out.sort_by_key(|c| std::cmp::Reverse(c.at));
    out
}

/// a line in a conversation, live: it goes to the top of the list with its words, a new conversation joins
/// it, and `unread` counts one more of theirs you have not seen.
pub fn heard(list: &mut Vec<Convo>, who: &Contact, text: &str, at: i64, unread: bool) {
    let mut c = match list
        .iter()
        .position(|c| c.who.dm == who.dm && c.who.id == who.id)
    {
        Some(i) => list.remove(i),
        None => Convo {
            who: who.clone(),
            last: String::new(),
            at,
            unread: 0,
        },
    };
    c.last = preview(text);
    c.at = c.at.max(at);
    c.unread += u64::from(unread);
    list.insert(0, c);
}

/// `GET /api/cli/users/lookup` → the id `/w` (twitch) or `/dm` (heatsync) needs.
/// `None` when the person has no account on that side.
pub fn lookup_contact(v: &Value, login: &str, dm: bool) -> Option<Contact> {
    let id = str_or_num(v, &[if dm { "heatsync_user_id" } else { "twitch_id" }])?;
    contact(field(v, "display_name"), login, id, dm)
}

/// the id `/follow` needs from a lookup answer: the heatsync account when there is one, else the
/// twitch id (the site makes a placeholder account for it, so the follow is waiting when they join).
pub fn follow_id(v: &Value) -> Option<String> {
    str_or_num(v, &["heatsync_user_id"]).or_else(|| str_or_num(v, &["twitch_id"]))
}

/// who the site's public lookup (`GET /api/lookup/twitch/<login>`, no login needed) found: the id a
/// follow takes (a heatsync account's, else the twitch id of a person who has none yet) and the name to
/// call them. control characters are dropped from the name.
pub fn public_lookup(v: &Value) -> Option<(String, String)> {
    let id = str_or_num(v, &["userId"])?;
    let name = ["displayName", "twitchUsername", "username"]
        .iter()
        .map(|k| field(v, k))
        .map(|n| {
            n.chars()
                .filter(|c| !c.is_control())
                .take(40)
                .collect::<String>()
        })
        .find(|n| !n.is_empty())
        .unwrap_or_default();
    Some((id, name))
}

/// a wait in seconds as a person reads it: `45s`, `3m` (the site's `waitWords`).
pub fn wait_words(secs: f64) -> String {
    let s = if secs.is_finite() {
        secs.ceil().max(1.0)
    } else {
        1.0
    } as u64;
    if s < 90 {
        format!("{s}s")
    } else {
        format!("{}m", s.div_ceil(60))
    }
}

/// the 429 a post with no account gets when it comes too fast: how long to wait, in words. None for any
/// other answer.
pub fn anon_wait(v: &Value) -> Option<String> {
    (v.get("code").and_then(Value::as_str) == Some("anon_slow_down"))
        .then(|| wait_words(v.get("resetIn").and_then(Value::as_f64).unwrap_or(0.0)))
}

/// `GET /api/cli/following`: the people you follow on heatsync — the only
/// directory a terminal login can read, so it is how `/dm <user>` finds an id
/// for someone you have not messaged yet.
pub fn following_contacts(v: &Value) -> Vec<Contact> {
    v.get("following")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|c| {
            let login = field(c, "username");
            let name = field(c, "display_name");
            contact(name, &login, str_or_num(c, &["id"])?, true)
        })
        .collect()
}

fn at(m: &Value) -> i64 {
    m.get("created_at")
        .and_then(Value::as_str)
        .and_then(crate::iso::parse)
        .unwrap_or(0)
}

fn color(m: &Value) -> Option<String> {
    m.get("from_color")
        .and_then(Value::as_str)
        .and_then(crate::proto::hex_color)
        .map(str::to_string)
}

fn thread_row(m: &Value, other: &Contact, incoming: bool, name: String) -> Row {
    let emotes = if other.dm {
        crate::proto::dm_refs(m)
    } else {
        Vec::new()
    };
    // a dm row keeps the stored message's id, so a live frame that tells the same message finds it here
    let id = if other.dm {
        str_or_num(m, &["id"]).map(|i| crate::proto::dm_row_id(&i))
    } else {
        None
    };
    thread_line(
        other,
        incoming.then(|| (name, color(m))),
        field(m, "content"),
        at(m),
        id,
        emotes,
    )
}

/// one row of a conversation with `other`: theirs (`from` = who said it and their colour) or yours (None). a dm
/// keeps the sender's picks beside its words; a twitch whisper has none (the caller passes none).
fn thread_line(
    other: &Contact,
    from: Option<(String, Option<String>)>,
    content: String,
    at: i64,
    id: Option<String>,
    emotes: Vec<Emote>,
) -> Row {
    let (tag, user, color) = match (from, other.dm) {
        (Some((name, color)), false) => (tr("social.whisper_in").to_string(), name, color),
        (Some((name, color)), true) => (tr("social.dm_in").to_string(), name, color),
        (None, false) => (
            trf("social.whisper_out", &[("to", &other.login)]),
            tr("social.you").into(),
            None,
        ),
        (None, true) => (
            trf("social.dm_out", &[("to", &other.login)]),
            tr("social.you").into(),
            None,
        ),
    };
    let kind = if other.dm {
        TagKind::Dm
    } else {
        TagKind::Whisper
    };
    Row {
        at,
        line: SpecialLine {
            tab: TabKind::Whispers,
            line: special_chat(
                Platform::Twitch,
                String::new(),
                id,
                user,
                color,
                content,
                emotes,
            ),
            tags: vec![Tag::new(&tag, kind)],
            heat: 0.0,
            peer: None,
        },
    }
}

/// your own whisper or dm as the server echoes it to every socket of yours (`whisper:sent`, `dm:sent`): the
/// person is named by id alone, so the app finds them among the people it already knows.
#[derive(Clone, Debug, PartialEq)]
pub struct Echo {
    pub dm: bool,
    /// the twitch id (whisper) or heatsync id (dm) it went to.
    pub to: String,
    /// the stored row's id: one row is one line however many times it is told.
    pub id: String,
    pub at: i64,
    pub content: String,
    /// the picks a dm went with; none for a twitch whisper.
    pub emotes: Vec<Emote>,
}

/// read a `whisper:sent` / `dm:sent` frame. nothing without the row's id, the person's id, and words.
pub(crate) fn echo(v: &Value, dm: bool) -> Option<Echo> {
    let to = str_or_num(v, &[if dm { "to_user_id" } else { "to_twitch_id" }])?;
    let id = str_or_num(v, &["id"])?;
    let content = field(v, "content");
    (id_ok(&to, dm) && id_ok(&id, true) && !content.trim().is_empty()).then(|| Echo {
        dm,
        to,
        id,
        at: at(v),
        content,
        emotes: if dm {
            crate::proto::dm_refs(v)
        } else {
            Vec::new()
        },
    })
}

impl Echo {
    /// the line it is in a conversation with `other`: yours, tagged with who it went to, the row's id on it.
    pub fn row(&self, other: &Contact) -> Row {
        let id = if self.dm {
            crate::proto::dm_row_id(&self.id)
        } else {
            format!("w{}", self.id)
        };
        thread_line(
            other,
            None,
            self.content.clone(),
            self.at,
            Some(id),
            self.emotes.clone(),
        )
    }
}

/// `GET /api/cli/whispers/:id` → rows, oldest first (the server sends newest first).
pub fn whisper_thread(v: &Value, other: &Contact) -> Vec<Row> {
    let mut rows: Vec<Row> = v
        .get("messages")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|m| {
            let incoming = str_or_num(m, &["from_twitch_id"]).as_deref() == Some(other.id.as_str());
            let name = {
                let d = field(m, "from_twitch_display");
                if d.is_empty() {
                    field(m, "from_twitch_login")
                } else {
                    d
                }
            };
            thread_row(m, other, incoming, name)
        })
        .collect();
    rows.sort_by_key(|r| r.at);
    rows
}

/// `GET /api/cli/dm/:id` → rows, oldest first.
pub fn dm_thread(v: &Value, other: &Contact) -> Vec<Row> {
    let mut rows: Vec<Row> = v
        .get("messages")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|m| {
            let incoming = str_or_num(m, &["from_user_id"]).as_deref() == Some(other.id.as_str());
            thread_row(m, other, incoming, other.name.clone())
        })
        .collect();
    rows.sort_by_key(|r| r.at);
    rows
}

/// `GET /api/cli/mention-rules/hits` → hits as the server lists them (newest first).
pub fn hits(v: &Value) -> Vec<Hit> {
    v.get("hits")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|h| {
            let user = {
                let d = field(h, "display_name");
                if d.is_empty() {
                    field(h, "username")
                } else {
                    d
                }
            };
            let text = field(h, "snippet");
            if user.is_empty() && text.is_empty() {
                return None;
            }
            Some(Hit {
                id: str_or_num(h, &["message_id"]),
                platform: platform_or_twitch(
                    h.get("platform").and_then(Value::as_str).unwrap_or(""),
                ),
                channel: field(h, "channel"),
                user,
                text,
                at: at_of(h, "matched_at"),
            })
        })
        .collect()
}

/// one of your word alerts, as `GET /api/cli/mention-rules` lists it.
#[derive(Debug, PartialEq)]
pub struct Alert {
    /// the account's id for it (empty when the row carried none): what a pause, resume or removal names.
    pub id: String,
    pub pattern: String,
    pub on: bool,
    /// over the plan's limit: armed on the site's side only for the oldest ones.
    pub over: bool,
}

/// the alerts and the most the account may arm.
#[derive(Debug, PartialEq)]
pub struct Alerts {
    pub rules: Vec<Alert>,
    pub limit: Option<u64>,
}

/// `{"rules":[{"pattern","enabled","dormant"}], "limit": n}`. a row with no pattern is nothing.
pub fn alerts(v: &Value) -> Alerts {
    let rules = v
        .get("rules")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|r| {
            let pattern: String = crate::sanitize::clean(&field(r, "pattern"))
                .chars()
                .take(40)
                .collect();
            let flag = |k: &str| r.get(k).and_then(Value::as_bool);
            (!pattern.is_empty()).then(|| Alert {
                id: str_or_num(r, &["id"]).unwrap_or_default(),
                pattern,
                on: flag("enabled").unwrap_or(true),
                over: flag("dormant").unwrap_or(false),
            })
        })
        .collect();
    Alerts {
        rules,
        limit: v.get("limit").and_then(Value::as_u64),
    }
}

impl Alerts {
    /// the one line the status bar says: how many are armed and each one with what is wrong with it.
    pub fn say(&self) -> String {
        if self.rules.is_empty() {
            return tr("alert.none").into();
        }
        let armed = self.rules.iter().filter(|r| r.on && !r.over).count();
        let rows: Vec<String> = self
            .rules
            .iter()
            .enumerate()
            .map(|(i, r)| match (r.on, r.over) {
                (false, _) => format!("#{} {} ({})", i + 1, r.pattern, tr("alert.off")),
                (_, true) => format!("#{} {} ({})", i + 1, r.pattern, tr("alert.over")),
                _ => format!("#{} {}", i + 1, r.pattern),
            })
            .collect();
        trf(
            "alert.list",
            &[
                ("n", &armed.to_string()),
                ("limit", &self.limit.map_or("—".into(), |l| l.to_string())),
                ("rows", &rows.join(" · ")),
            ],
        )
    }
}

/// the longest pattern the account takes.
const ALERT_PATTERN_MAX: usize = 200;

/// `POST /api/cli/mention-rules` body for what was typed after `/alert add`: `/like this/` is a regex, words
/// with a space in them are a phrase (anywhere in a message), one word is a word (whole words only, the
/// site's own default). `case` = upper and lower case count. the locale key of why it is no rule, if it is none.
pub fn alert_rule(typed: &str, case: bool) -> Result<Value, &'static str> {
    let typed = crate::sanitize::clean(typed.trim());
    let typed = typed.trim();
    let (kind, pattern) = match typed.strip_prefix('/').and_then(|t| t.strip_suffix('/')) {
        Some(re) if !re.is_empty() => ("regex", re),
        _ if typed.contains(char::is_whitespace) => ("phrase", typed),
        _ => ("word", typed),
    };
    if pattern.is_empty() {
        return Err("alert.usage");
    }
    if pattern.chars().count() > ALERT_PATTERN_MAX {
        return Err("alert.too_long");
    }
    let mut body = json!({"rule_type": kind, "pattern": pattern});
    if case {
        body["case_sensitive"] = json!(true);
    }
    Ok(body)
}

/// the longest sample line the account's test takes.
const ALERT_TRY_MAX: usize = 1000;

/// `POST /api/cli/mention-rules/test` body: the rule as `alert_rule` writes it, and the line to try it on.
pub fn alert_try_body(typed: &str, case: bool, line: &str) -> Result<Value, &'static str> {
    let mut body = alert_rule(typed, case)?;
    let line: String = crate::sanitize::clean(line.trim())
        .chars()
        .take(ALERT_TRY_MAX)
        .collect();
    if line.trim().is_empty() {
        return Err("alert.try_usage");
    }
    body["message"] = json!(line);
    Ok(body)
}

/// the pattern of the rule an answer carries (`{"rule":{"pattern"}}`), for the words that say what was done.
pub fn alert_named(v: &Value) -> String {
    crate::sanitize::clean(&field(&v["rule"], "pattern"))
        .chars()
        .take(40)
        .collect()
}

fn at_of(v: &Value, k: &str) -> i64 {
    v.get(k)
        .and_then(Value::as_str)
        .and_then(crate::iso::parse)
        .unwrap_or(0)
}

/// the contact a typed name means: login or display name, `@` and case ignored.
pub fn resolve<'a>(contacts: &'a [Contact], dm: bool, who: &str) -> Option<&'a Contact> {
    let w = who.trim().trim_start_matches('@').to_lowercase();
    contacts
        .iter()
        .find(|c| c.dm == dm && (c.login == w || c.name.to_lowercase() == w))
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_pinned_posts_are_rows_named_by_their_shown_name() {
        let v = json!({"messages": [
            {"base36_id": "9z8y7x", "content": "welcome\n to  it", "display_name": "HeatSync", "username": "heatsync"},
            {"base36_id": "a1", "content": "x", "display_name": "", "username": "bob"},
            {"content": "no id"},
        ]});
        assert_eq!(
            pinned_rows(&v),
            [
                ("9z8y7x".into(), "HeatSync".into(), "welcome to it".into()),
                ("a1".into(), "bob".into(), "x".into())
            ]
        );
        assert_eq!(
            pinned_rows(&json!([{"base36_id": "b2", "content": "y"}])).len(),
            1
        );
        assert!(pinned_rows(&json!({"error": "x"})).is_empty());
    }

    #[test]
    fn a_saved_page_is_rows_on_one_line_and_a_cursor_only_when_there_is_more() {
        let v = json!({"bookmarks": [
            {"base36_id": "k3x9", "author_username": "amy", "content": "a\nb\u{1b}[31m  c"},
            {"base36_id": "z1", "author_username": null, "posted_username": "anon7", "content": "x"},
            {"content": "no id"},
        ], "total": 12, "hasMore": true, "nextCursor": "eyJ0cyI6MX0="});
        let p = saved_page(&v);
        assert_eq!(p.rows.len(), 2);
        assert_eq!(p.rows[0].0, "k3x9");
        assert_eq!(p.rows[0].1, "amy");
        assert!(
            !p.rows[0].2.contains('\u{1b}') && !p.rows[0].2.contains('\n'),
            "{:?}",
            p.rows[0].2
        );
        assert_eq!(p.rows[1].1, "anon7");
        assert_eq!((p.total, p.next.as_deref()), (12, Some("eyJ0cyI6MX0=")));
        let last = json!({"bookmarks": [], "total": 0, "hasMore": false, "nextCursor": "abc"});
        assert_eq!(saved_page(&last), SavedPage::default());
        let bad = json!({"bookmarks": [], "hasMore": true, "nextCursor": "a b&x=1"});
        assert_eq!(
            saved_page(&bad).next,
            None,
            "a cursor that is not base64 is not put in a path"
        );
        let long = "x".repeat(300);
        let v = json!({"bookmarks": [{"base36_id": "a", "content": long}]});
        assert_eq!(saved_page(&v).rows[0].2.chars().count(), 100);
    }

    #[test]
    fn a_quote_is_a_post_body_with_the_quoted_posts_id() {
        let b = quote_body("hm", "k3x9", Default::default());
        assert_eq!(b, json!({"content": "hm", "quoted_message_id": "k3x9"}));
        let mut refs = serde_json::Map::new();
        refs.insert("Pog".into(), json!({"url": "u", "provider": "7tv"}));
        assert!(quote_body("Pog", "k3x9", refs)["emote_refs"]["Pog"].is_object());
        assert!(quote_kept(&json!({"quoted_message_id": "k3x9"})));
        assert!(!quote_kept(&json!({"quoted_message_id": null})));
        assert!(!quote_kept(&json!({"success": true})));
    }

    #[test]
    fn the_alert_list_says_what_is_armed_and_what_is_off_or_over_the_limit() {
        let v = json!({"limit": 5, "rules": [
            {"pattern": "gg", "enabled": true, "dormant": false},
            {"pattern": "pog\u{1b}[31m", "enabled": false},
            {"pattern": "late", "enabled": true, "dormant": true},
            {"pattern": ""},
        ]});
        let a = alerts(&v);
        assert_eq!(a.rules.len(), 3);
        assert_eq!(
            a.say(),
            "alerts 1/5: #1 gg · #2 pog[31m (off) · #3 late (over the limit)"
        );
        assert_eq!(
            alerts(&json!({"rules": []})).say(),
            "you have no word alerts yet — /alert add <word> makes one"
        );
        assert_eq!(
            alerts(&json!({"rules": [{"pattern": "x"}]})).say(),
            "alerts 1/—: #1 x"
        );
    }

    #[test]
    fn a_listed_alert_keeps_the_id_the_account_names_it_by() {
        let a = alerts(
            &json!({"rules": [{"id": 12, "pattern": "gg"}, {"id": "a7", "pattern": "x"}, {"pattern": "y"}]}),
        );
        assert_eq!(
            a.rules.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
            ["12", "a7", ""]
        );
    }

    #[test]
    fn what_follows_alert_add_is_a_word_a_phrase_or_a_regex() {
        let r = |t, c| alert_rule(t, c).unwrap();
        assert_eq!(
            r("gg", false),
            json!({"rule_type": "word", "pattern": "gg"})
        );
        assert_eq!(
            r("  good game \u{7}", false),
            json!({"rule_type": "phrase", "pattern": "good game"})
        );
        assert_eq!(
            r("/^gg+$/", true),
            json!({"rule_type": "regex", "pattern": "^gg+$", "case_sensitive": true})
        );
        // a lone slash, or two with nothing between, is a word
        assert_eq!(r("/", false)["rule_type"], "word");
        assert_eq!(r("//", false)["pattern"], "//");
        assert_eq!(alert_rule("   ", false), Err("alert.usage"));
        assert_eq!(alert_rule(&"x".repeat(201), false), Err("alert.too_long"));
        assert!(alert_rule(&"x".repeat(200), false).is_ok());
    }

    #[test]
    fn an_answers_rule_is_named_by_its_cleaned_pattern() {
        assert_eq!(
            alert_named(&json!({"rule": {"pattern": "gg\u{1b}[0m"}})),
            "gg[0m"
        );
        assert_eq!(alert_named(&json!({})), "");
    }

    use super::*;

    #[test]
    fn a_public_lookup_gives_the_id_and_a_clean_name() {
        let v = json!({"userId": "123", "username": "amy", "displayName": "Amy\u{7}", "twitchUsername": "amy"});
        assert_eq!(public_lookup(&v), Some(("123".into(), "Amy".into())));
        let shadow = json!({"userId": 456, "username": "bob"});
        assert_eq!(public_lookup(&shadow), Some(("456".into(), "bob".into())));
        assert_eq!(public_lookup(&json!({"error": "User not found"})), None);
        assert_eq!(public_lookup(&json!({"userId": ""})), None);
    }

    #[test]
    fn waits_read_like_the_sites() {
        assert_eq!(wait_words(0.0), "1s");
        assert_eq!(wait_words(44.2), "45s");
        assert_eq!(wait_words(89.0), "89s");
        assert_eq!(wait_words(90.0), "2m");
        assert_eq!(wait_words(f64::NAN), "1s");
        assert_eq!(wait_words(-5.0), "1s");
    }

    #[test]
    fn only_the_anon_wall_is_a_wait() {
        assert_eq!(
            anon_wait(&json!({"error": "x", "code": "anon_slow_down", "resetIn": 9})),
            Some("9s".into())
        );
        assert_eq!(
            anon_wait(&json!({"error": "Rate limit", "resetIn": 9})),
            None
        );
        assert_eq!(anon_wait(&json!({})), None);
    }

    fn wc() -> Contact {
        Contact {
            name: "Bob".into(),
            login: "bob".into(),
            id: "42".into(),
            dm: false,
        }
    }

    #[test]
    fn the_inbox_lists_both_kinds_newest_first_with_unread_and_a_cut_line() {
        let w = json!({"conversations": [
            {"other_twitch_id": "42", "other_twitch_login": "Bob", "other_twitch_display": "Bob",
             "content": "older\n  whisper", "created_at": "2026-10-04T20:00:00.000Z", "unread_count": 2},
            {"other_twitch_id": "x/../1", "other_twitch_login": "evil", "content": "no", "created_at": "2026-10-04T21:00:00.000Z"}
        ]});
        let long = "y".repeat(80);
        let d = json!({"conversations": [
            {"other_user_id": "u7", "username": "cat", "display_name": "Cat", "content": long,
             "created_at": "2026-10-04T20:00:05.000Z", "unread_count": "0"}
        ]});
        let l = inbox(Some(&w), Some(&d));
        assert_eq!(
            l.len(),
            2,
            "an id that cannot go in an address is no conversation"
        );
        assert_eq!((l[0].who.login.as_str(), l[0].who.dm), ("cat", true));
        assert_eq!(l[0].last.chars().count(), PREVIEW_CHARS);
        assert_eq!(l[0].unread, 0);
        assert_eq!(
            (l[1].who.login.as_str(), l[1].last.as_str(), l[1].unread),
            ("bob", "older whisper", 2)
        );
        assert!(l[0].at > l[1].at);
        assert_eq!(
            inbox(None, Some(&d)).len(),
            1,
            "one side failing still lists"
        );
        assert!(inbox(None, None).is_empty());
    }

    #[test]
    fn a_live_line_moves_its_conversation_up_and_counts_unread() {
        let mut l = inbox(
            None,
            Some(&json!({"conversations": [
                {"other_user_id": "u1", "username": "a", "content": "hi", "created_at": "2026-10-04T20:00:05.000Z"},
                {"other_user_id": "u2", "username": "b", "content": "yo", "created_at": "2026-10-04T20:00:00.000Z"}
            ]})),
        );
        let b = l[1].who.clone();
        heard(&mut l, &b, "new  words", 2_000_000_000, true);
        assert_eq!(
            (l[0].who.login.as_str(), l[0].last.as_str(), l[0].unread),
            ("b", "new words", 1)
        );
        heard(&mut l, &b, "mine", 2_000_000_001, false);
        assert_eq!((l.len(), l[0].unread, l[0].last.as_str()), (2, 1, "mine"));
        heard(&mut l, &wc(), "first", 5, true);
        assert_eq!((l.len(), l[0].who.login.as_str()), (3, "bob"));
    }

    #[test]
    fn bodies_carry_exactly_the_documented_fields() {
        let none = serde_json::Map::new;
        assert_eq!(post_body("gm", None, none()), json!({"content": "gm"}));
        assert_eq!(
            post_body("gm", Some("abc12"), none()),
            json!({"content": "gm", "reply_to": "abc12"})
        );
        assert_eq!(post_body("gm", Some(""), none()), json!({"content": "gm"}));
        let refs =
            json!({"Pog": {"url": "https://cdn.7tv.app/emote/x/2x.webp", "provider": "7tv"}});
        assert_eq!(
            post_body("Pog", Some("abc12"), refs.as_object().unwrap().clone()),
            json!({"content": "Pog", "reply_to": "abc12", "emote_refs": refs}),
            "a post's emotes ride as emote_refs, the key the route takes"
        );
        assert_eq!(
            dm_body("7", "hi", serde_json::Map::new(), ""),
            json!({"toUserId": "7", "content": "hi"}),
            "a line with no emote sends no key at all"
        );
        let refs = json!({"Pog": {"url": "https://cdn.hs/p.webp", "provider": "7tv"}});
        assert_eq!(
            dm_body("7", "Pog", refs.as_object().unwrap().clone(), ""),
            json!({"toUserId": "7", "content": "Pog", "emoteRefs": refs})
        );
        assert_eq!(
            dm_body("7", "hi", serde_json::Map::new(), "tui-1-2-3"),
            json!({"toUserId": "7", "content": "hi", "sendId": "tui-1-2-3"}),
            "a send id rides when there is one"
        );
        assert_eq!(
            whisper_body("42", "hi"),
            json!({"to_user_id": "42", "message": "hi"})
        );
    }

    fn page(id: &str, next: Next) -> Page {
        Page {
            who: Contact {
                name: id.into(),
                login: id.into(),
                id: id.into(),
                dm: false,
            },
            next,
        }
    }

    #[test]
    fn the_next_page_is_asked_by_its_cursor_and_only_a_plain_cursor_is_taken() {
        let c = "eyJ0cyI6IjIwMjYtMTItMTciLCJpZCI6N30=";
        assert_eq!(next_cursor(&json!({"nextCursor": c})), Some(c.to_string()));
        assert_eq!(cursor_param("a+b/c=="), "a%2Bb%2Fc%3D%3D");
        for bad in [
            json!({}),
            json!({"nextCursor": null}),
            json!({"nextCursor": ""}),
            json!({"nextCursor": "a&limit=500"}),
            json!({"nextCursor": "a b"}),
            json!({"nextCursor": "x".repeat(300)}),
            json!({"nextCursor": 7}),
        ] {
            assert_eq!(next_cursor(&bad), None, "{bad}");
        }
    }

    #[test]
    fn older_asks_the_unread_conversations_first_then_the_ones_with_more_and_never_a_finished_one()
    {
        let pages = [
            page("a", Next::More("c1".into())),
            page("b", Next::Done),
            page("c", Next::Unloaded),
            page("d", Next::More("c2".into())),
            page("e", Next::Unloaded),
        ];
        assert_eq!(pages_to_ask(&pages, 8), [2, 4, 0, 3]);
        assert_eq!(pages_to_ask(&pages, 3), [2, 4, 0]);
        assert!(pages_to_ask(&[page("b", Next::Done)], 8).is_empty());
    }

    #[test]
    fn whisper_contacts_read_conversations_and_the_last_sender_once() {
        let v = json!({
            "conversations": [
                {"other_twitch_id": "42", "other_twitch_login": "Bob", "other_twitch_display": "Bob", "content": "x"},
                {"other_twitch_id": "x/../9", "other_twitch_login": "evil"},
                {"other_twitch_id": 77, "other_twitch_login": "amy"}
            ],
            "last_received": {"twitch_id": "42", "login": "bob"}
        });
        let c = whisper_contacts(&v);
        let ids: Vec<_> = c.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["42", "77"]); // non-digit id refused, last_received not doubled
        assert_eq!(c[1].login, "amy");
        let only_last = whisper_contacts(
            &json!({"conversations": [], "last_received": {"twitch_id": "5", "login": "Zed"}}),
        );
        assert_eq!(only_last[0].name, "zed");
    }

    #[test]
    fn dm_contacts_read_user_ids() {
        let v = json!({"conversations": [
            {"other_user_id": "12", "username": "cat", "display_name": "Cat"},
            {"username": "no-id"}
        ]});
        let c = dm_contacts(&v);
        assert_eq!(c.len(), 1);
        assert_eq!(
            (c[0].id.as_str(), c[0].name.as_str(), c[0].dm),
            ("12", "Cat", true)
        );
    }

    #[test]
    fn lookup_picks_the_id_for_the_side_asked() {
        let v = json!({"twitch_id": "42", "heatsync_user_id": "u_7", "display_name": "Bob"});
        let w = lookup_contact(&v, "Bob", false).unwrap();
        assert_eq!(
            (w.id.as_str(), w.name.as_str(), w.login.as_str()),
            ("42", "Bob", "bob")
        );
        assert_eq!(lookup_contact(&v, "bob", true).unwrap().id, "u_7");
        let only_twitch = json!({"twitch_id": 42});
        assert!(lookup_contact(&only_twitch, "bob", true).is_none());
        assert!(lookup_contact(&json!({"twitch_id": "a/b"}), "bob", false).is_none());
    }

    #[test]
    fn following_makes_dm_contacts_and_skips_kick_style_ids_it_cannot_route() {
        let v = json!({"following": [
            {"id": "u1", "username": "streamer", "display_name": "Streamer"},
            {"id": "bad/id", "username": "x"}
        ]});
        let c = following_contacts(&v);
        assert_eq!(c.len(), 1);
        assert_eq!((c[0].id.as_str(), c[0].dm), ("u1", true));
    }

    #[test]
    fn a_whisper_thread_reads_oldest_first_with_direction() {
        let v = json!({"messages": [
            {"from_twitch_id": "9", "from_twitch_login": "me", "to_twitch_login": "bob", "content": "second", "created_at": "2026-10-04T20:00:05.000Z"},
            {"from_twitch_id": "42", "from_twitch_login": "bob", "from_twitch_display": "Bob", "from_color": "#ff0000", "content": "first", "created_at": "2026-10-04T20:00:00.000Z"}
        ]});
        let r = whisper_thread(&v, &wc());
        assert_eq!(r[0].line.line.content, "first");
        assert_eq!(r[0].line.line.user, "Bob");
        assert_eq!(r[0].line.line.color.as_deref(), Some("#ff0000"));
        assert_eq!(r[0].line.tags[0].text, "[whisper]");
        assert_eq!(r[1].line.line.user, "you");
        assert_eq!(r[1].line.tags[0].text, "[whisper ► bob]");
        assert!(r[0].at < r[1].at);
    }

    #[test]
    fn a_dm_thread_marks_which_side_spoke() {
        let other = Contact {
            name: "Cat".into(),
            login: "cat".into(),
            id: "12".into(),
            dm: true,
        };
        let v = json!({"messages": [
            {"from_user_id": "5", "to_user_id": "12", "content": "yo", "created_at": "2026-10-04T20:00:02.000Z"},
            {"from_user_id": 12, "to_user_id": "5", "content": "hey", "created_at": "2026-10-04T20:00:01.000Z"}
        ]});
        let r = dm_thread(&v, &other);
        assert_eq!(r[0].line.line.user, "Cat");
        assert_eq!(r[0].line.tags[0].text, "[DM]");
        assert_eq!(r[1].line.tags[0].text, "[DM ► cat]");
    }

    #[test]
    fn a_dm_thread_row_draws_the_emotes_it_was_sent_with() {
        let other = Contact {
            name: "Cat".into(),
            login: "cat".into(),
            id: "12".into(),
            dm: true,
        };
        let v = json!({"messages": [
            {"from_user_id": "5", "to_user_id": "12", "content": "me Pog", "created_at": "2026-10-04T20:00:02.000Z",
             "emote_refs": {"Pog": {"url": "https://cdn.hs/p.webp", "provider": "7tv"}}},
            {"from_user_id": 12, "to_user_id": "5", "content": "plain", "created_at": "2026-10-04T20:00:01.000Z", "emote_refs": null}
        ]});
        let r = dm_thread(&v, &other);
        assert!(r[0].line.line.emotes.is_empty(), "no refs, no pictures");
        let own = &r[1].line.line.emotes;
        assert_eq!(own.len(), 1);
        assert_eq!(own[0].name, "Pog");
        assert_eq!(own[0].kind, crate::emote::RefKind::Pick);
        // a whisper thread reads none: twitch carries text only
        let w = whisper_thread(
            &json!({"messages": [{"from_twitch_id": "42", "content": "Pog", "created_at": "2026-10-04T20:00:00.000Z",
                "emote_refs": {"Pog": {"url": "https://cdn.hs/p.webp"}}}]}),
            &wc(),
        );
        assert!(w[0].line.line.emotes.is_empty());
    }

    #[test]
    fn hits_keep_the_message_id_and_skip_empty_rows() {
        let v = json!({"hits": [
            {"id": 1, "rule_id": 3, "platform": "kick", "channel": "xqc", "username": "u", "display_name": "U", "message_id": "m1", "snippet": "hey mellen", "matched_at": "2026-10-04T20:00:00.000Z"},
            {"id": 2, "platform": "twitch", "channel": "c"}
        ], "kept": 200});
        let h = hits(&v);
        assert_eq!(h.len(), 1);
        assert_eq!(
            (
                h[0].id.as_deref(),
                h[0].platform,
                h[0].user.as_str(),
                h[0].at
            ),
            (Some("m1"), Platform::Kick, "U", 1791144000)
        );
    }

    #[test]
    fn resolve_matches_login_or_display_and_the_right_kind() {
        let mut dm = wc();
        dm.dm = true;
        dm.id = "7".into();
        let all = vec![wc(), dm];
        assert_eq!(resolve(&all, false, "@BOB").unwrap().id, "42");
        assert_eq!(resolve(&all, true, "bob").unwrap().id, "7");
        assert!(resolve(&all, false, "nobody").is_none());
    }
}
