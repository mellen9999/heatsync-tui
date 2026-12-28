//! speaking from the virtual tabs: feed posts (`/op`, `/re`, the composer on
//! the feed tab), whispers and dms (`/w`, `/dm`, `r` on a whispers row), and
//! the history that loads when the whispers / mentions tabs open. every call
//! runs on its own thread over the heatsync login and answers through
//! [`Msg`], drained once per tick.

use heatsync_core::social::{self, Contact};
use heatsync_core::{Message, Platform, TabKind, TagKind};

use crate::anon::Anon;
use crate::app::{App, Feed};
use crate::hsauth::{self, Client};
use crate::mentions::Mention;
use crate::social::Msg;
use crate::special;
use heatsync_core::i18n::{tr, trf};

/// the login, when this run has one and is live (the demo never calls out).
pub(crate) fn client(app: &App) -> Option<Client> {
    matches!(app.feed, Feed::Live { .. })
        .then(|| app.hs.clone())
        .flatten()
}

/// a live run (not the demo): what a call with no login at all (the public doors) needs.
pub(crate) fn live(app: &App) -> bool {
    matches!(app.feed, Feed::Live { .. })
}

/// run `f` on its own thread; its answer lands in [`drain`]. a dead login
/// wipes the saved session, as any other call would.
pub(crate) fn spawn<F>(app: &App, c: Client, f: F)
where
    F: FnOnce(&Client) -> Msg + Send + 'static,
{
    let tx = app.special.social_tx.clone();
    let _call = std::thread::spawn(move || {
        let m = f(&c);
        if let Msg::Say(t) | Msg::Missing(t, _) | Msg::Thread { say: t, .. } = &m {
            if hsauth::is_logged_out(t) {
                c.forget();
            }
        }
        let _ = tx.send(m);
    });
    #[cfg(test)]
    CALLS.with(|l| l.borrow_mut().push(_call));
}

#[cfg(test)]
thread_local! {
    static CALLS: std::cell::RefCell<Vec<std::thread::JoinHandle<()>>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// test only: a call started outside `spawn` that `finish_calls` must wait for too.
#[cfg(test)]
pub(crate) fn keep_call(h: std::thread::JoinHandle<()>) {
    CALLS.with(|l| l.borrow_mut().push(h));
}

/// test only: wait for every call this test thread started to finish, however long its disk takes: a test that
/// reads the answer back needs the call done, not a clock. A call that panicked fails the test saying so.
#[cfg(test)]
pub(crate) fn finish_calls() {
    for h in CALLS.with(|l| std::mem::take(&mut *l.borrow_mut())) {
        h.join().expect("a call on its own thread panicked");
    }
}

/// whispers tab opened: load conversations and the newest messages of each.
pub(crate) fn load_history(app: &mut App) {
    // with no heatsync login twitch is read directly, from now on (`devwhispers`)
    if live(app) && !crate::devwhispers::account(app) {
        crate::devwhispers::opened(app);
        return;
    }
    let Some(c) = client(app) else { return };
    spawn(app, c, |c| match c.history() {
        Ok((contacts, rows, pages, inbox)) => Msg::History {
            contacts,
            rows,
            pages,
            inbox,
        },
        Err(e) => Msg::Say(e),
    });
}

/// going past the oldest line of the whispers tab asks for older ones: the next page of up to eight
/// conversations, the ones never read first (so every conversation is reachable), then the ones with more.
pub(crate) fn older(app: &mut App) {
    if app.special.older_busy {
        return;
    }
    let (Some(c), Some(pages)) = (client(app), app.special.pages.as_ref()) else {
        return;
    };
    let asks: Vec<_> = social::pages_to_ask(pages, 8)
        .into_iter()
        .map(|i| pages[i].clone())
        .collect();
    if asks.is_empty() {
        app.status = Some(tr("whispers.all").into());
        return;
    }
    ask_older(app, c, asks);
}

/// a conversation opened from the list whose lines were never loaded: its newest page is asked for.
pub(crate) fn older_of(app: &mut App, who: &Contact) {
    if app.special.older_busy {
        return;
    }
    let Some(c) = client(app) else { return };
    let page = app.special.pages.as_ref().and_then(|ps| {
        ps.iter()
            .find(|p| p.who.dm == who.dm && p.who.id == who.id && p.next == social::Next::Unloaded)
            .cloned()
    });
    if let Some(p) = page {
        ask_older(app, c, vec![p]);
    }
}

fn ask_older(app: &mut App, c: Client, asks: Vec<social::Page>) {
    app.special.older_busy = true;
    app.status = Some(tr("whispers.loading").into());
    spawn(app, c, move |c| {
        let (rows, pages, failed) = c.older(&asks);
        Msg::Older {
            rows,
            pages,
            failed,
        }
    });
}

/// mentions tab opened: what your rules caught while you were away.
pub(crate) fn load_hits(app: &mut App) {
    let Some(c) = client(app) else { return };
    spawn(app, c, |c| match c.mention_hits() {
        Ok(h) => Msg::Hits(h),
        Err(e) => Msg::Say(e),
    });
}

/// `/alert ...`: your word alerts, as the account has them, or one written to it.
pub(crate) fn alerts(app: &mut App, op: heatsync_core::slash::AlertCmd) {
    let Some(c) = client(app) else {
        app.status = Some(tr("input.talk_no_login").into());
        return;
    };
    app.status = Some(tr("input.status_working").into());
    spawn(app, c, move |c| match c.alert_run(&op) {
        Ok(say) | Err(say) => Msg::Say(say),
    });
}

/// `follows:changed`: refetch the follow list; new people become `/dm`-able.
pub(crate) fn refresh_follows(app: &mut App) {
    if !special::refetch_due(&mut app.special.follows_at) {
        return;
    }
    let Some(c) = client(app) else { return };
    spawn(app, c, |c| match c.follow_contacts() {
        Ok(f) => Msg::Follows(f),
        Err(_) => Msg::Say(String::new()),
    });
}

/// remember who a live whisper / dm came from, so `/w` and `r` can answer them.
pub(crate) fn learn(app: &mut App, c: Contact) {
    let known = app
        .special
        .contacts
        .iter_mut()
        .find(|k| k.dm == c.dm && k.id == c.id);
    match known {
        Some(k) => *k = c.clone(),
        None => app.special.contacts.push(c.clone()),
    }
    special::echo_learned(app, &c);
}

/// `/r <text>`: answer whoever whispered or dm'd last this run, by the same route they used. false = nobody
/// has yet (the status line says how to start one).
pub(crate) fn reply(app: &mut App, text: &str) -> bool {
    if app.special.group_last {
        app.status = Some(tr("special.group_reply").into());
        return false;
    }
    let Some(c) = app.special.last_from.clone() else {
        app.status = Some(tr("special.say_who").into());
        return false;
    };
    direct(app, c.dm, &c.login, text)
}

/// who `who` is: someone we have a thread with, or (whispers only) anyone
/// whose chat line we have seen — those carry their twitch id.
fn find(app: &App, dm: bool, who: &str) -> Option<Contact> {
    if let Some(c) = social::resolve(&app.special.contacts, dm, who) {
        return Some(c.clone());
    }
    if dm {
        return None;
    }
    let w = who.trim().trim_start_matches('@');
    app.channels
        .iter()
        .flat_map(|c| c.messages.iter().rev())
        .filter(|m| m.platform == Platform::Twitch && m.user.eq_ignore_ascii_case(w))
        .find_map(|m| {
            let id = m
                .uid
                .as_deref()
                .filter(|u| u.bytes().all(|b| b.is_ascii_digit()))?;
            Some(Contact {
                name: m.user.clone(),
                login: w.to_lowercase(),
                id: id.to_string(),
                dm: false,
            })
        })
}

/// the words just sent, and the chat they were typed in (the whispers tab shows the real row, so a send from
/// there has none).
pub(crate) fn told_in(app: &App, text: &str) -> crate::social::Told {
    crate::social::Told {
        from: app
            .channels
            .get(app.focus)
            .filter(|c| c.kind == TabKind::Channel)
            .map(|c| (c.platform, c.name.clone())),
        text: text.to_string(),
    }
}

/// `/w` and `/dm`. a name we don't know yet is looked up first (and
/// remembered); if that finds nobody, or the send fails, the text goes back in the composer.
/// true = the line was taken (the composer clears).
pub(crate) fn direct(app: &mut App, dm: bool, to: &str, text: &str) -> bool {
    if !dm && live(app) && !crate::devwhispers::account(app) {
        let known = find(app, false, to);
        let to = to.trim().trim_start_matches('@');
        let told = told_in(app, text);
        return crate::devwhispers::send(app, known, to, told);
    }
    let Some(c) = client(app) else {
        // a twitch login alone sends whispers (above): a dm is the heatsync login's
        app.status = Some(
            if crate::devwhispers::dms_need_heatsync(app) {
                tr("whispers.need_heatsync")
            } else {
                tr("input.talk_no_login")
            }
            .into(),
        );
        return false;
    };
    // a dm begun with `W` on a kick line asks about the kick name, never a contact or twitch login
    // that only shares its spelling
    let bare = to.trim().trim_start_matches('@');
    let on = if dm && app.special.dm_kick.as_deref() == Some(&*bare.to_lowercase()) {
        Platform::Kick
    } else {
        Platform::Twitch
    };
    let known = if on == Platform::Kick {
        None
    } else {
        find(app, dm, to)
    };
    let verb = if dm {
        tr("input.talk_verb_dm")
    } else {
        tr("input.talk_verb_whisper")
    };
    app.status = Some(match &known {
        Some(w) => format!("{verb} → {}", w.login),
        None => trf("input.talk_looking_up", &[("to", to)]),
    });
    let (to, text) = (
        to.trim().trim_start_matches('@').to_string(),
        text.to_string(),
    );
    let draft = format!("/{} {to} {text}", if dm { "dm" } else { "w" });
    let told = told_in(app, &text);
    // a dm ships the emotes its words are (no room: yours, then the globals); a twitch whisper is text
    let refs = if dm {
        app.globals.dm_refs(&text, &app.inventory)
    } else {
        Default::default()
    };
    let send_id = if dm {
        dm_send_id(app, &draft)
    } else {
        String::new()
    };
    spawn(app, c, move |c| {
        let who = match known {
            Some(w) => w,
            None => match c.lookup(&to, dm, on) {
                Ok(Some(w)) => w,
                Ok(None) => {
                    let key = if dm {
                        "input.talk_no_user_heatsync"
                    } else {
                        "input.talk_no_user_twitch"
                    };
                    return Msg::Missing(trf(key, &[("to", &to)]), draft);
                }
                Err(e) => return Msg::Missing(e, draft),
            },
        };
        let r = if who.dm {
            c.dm(&who, &text, refs, &send_id)
        } else {
            c.whisper(&who, &text)
        };
        match r {
            Ok(()) => Msg::Sent(who, told),
            Err(e) => Msg::Missing(e, draft),
        }
    });
    true
}

/// the id a dm goes out under: one per press of send, and the same again when the line that failed is
/// sent as it was (an answer lost after the server stored the dm would otherwise store it twice).
fn dm_send_id(app: &mut App, draft: &str) -> String {
    match &mut app.special.dm_send {
        Some(s) if s.failed && s.draft == draft => {
            s.failed = false;
            s.id.clone()
        }
        slot => {
            let id = crate::sendmark::mint();
            *slot = Some(special::DmSend {
                draft: draft.to_string(),
                id: id.clone(),
                failed: false,
            });
            id
        }
    }
}

/// the emotes a feed post's words are, as the site files them with a post (the shape a dm ships, no room:
/// yours, then the globals), so every app draws them. none with `share_emotes=off`: the post leaves exactly as
/// typed. a post with no login carries none of yours (the site drops an inventory emote from an anonymous post).
fn feed_refs(app: &App, text: &str, signed_in: bool) -> serde_json::Map<String, serde_json::Value> {
    if !app.share_emotes {
        return Default::default();
    }
    app.globals
        .dm_refs(text, if signed_in { &app.inventory } else { &[] })
}

/// a feed post: `reply` is the base36 id being answered. true = it went.
pub(crate) fn post(app: &mut App, text: &str, reply: Option<String>) -> bool {
    let Some(c) = client(app) else {
        return post_anon(app, text, reply);
    };
    app.status = Some(if reply.is_some() {
        tr("input.talk_replied").into()
    } else {
        tr("input.talk_posted").into()
    });
    let refs = feed_refs(app, text, true);
    let text = text.to_string();
    spawn(app, c, move |c| {
        match c.feed_post(&text, reply.as_deref(), refs) {
            Ok(()) => Msg::Say(String::new()),
            // the post did not go: the words come back
            Err(e) => Msg::Missing(e, text),
        }
    });
    true
}

/// `/quote <post> <words>`: a feed post with another post quoted under it. needs a login (a quote is the
/// account's own: the anonymous post door takes none). true = it went.
pub(crate) fn quote(app: &mut App, id: &str, text: &str) -> bool {
    let Some(c) = client(app) else {
        app.status = Some(tr("input.talk_no_login").into());
        return false;
    };
    app.status = Some(tr("input.talk_posted").into());
    let refs = feed_refs(app, text, true);
    let (id, text) = (id.to_string(), text.to_string());
    spawn(app, c, move |c| match c.feed_quote(&text, &id, refs) {
        Ok(true) => Msg::Say(String::new()),
        Ok(false) => Msg::Say(tr("feedact.quote_gone").into()),
        // the post did not go: the whole command comes back
        Err(e) => Msg::Missing(e, format!("/quote {id} {text}")),
    });
    true
}

/// a feed post with no login: the site takes it as Anonymous, paced per address, and the status line
/// says so, so nobody posts without a name by accident (a login that ended is a login that is gone).
fn post_anon(app: &mut App, text: &str, reply: Option<String>) -> bool {
    if !matches!(app.feed, Feed::Live { .. }) {
        app.status = Some(tr("input.talk_no_login").into());
        return false;
    }
    let anon = match Anon::new(app.special.public.clone()) {
        Ok(a) => a,
        Err(e) => {
            app.status = Some(e);
            return false;
        }
    };
    app.status = Some(tr("input.talk_posted_anon").into());
    let refs = feed_refs(app, text, false);
    let (text, tx) = (text.to_string(), app.special.social_tx.clone());
    std::thread::spawn(move || {
        let _ = tx.send(match anon.feed_post(&text, reply.as_deref(), refs) {
            Ok(Some((id, secret))) => Msg::PostTicket { id, secret },
            Ok(None) => Msg::Say(String::new()),
            Err(e) => Msg::Missing(e, text),
        });
    });
    true
}

/// the newest top-level post in the feed tab — what `/re` answers.
fn last_op(app: &App) -> Option<String> {
    let i = special::find(app, TabKind::Feed)?;
    app.channels[i]
        .messages
        .iter()
        .rev()
        .find(|m| {
            m.id.is_some()
                && m.tags
                    .iter()
                    .any(|t| matches!(t.kind, TagKind::Op | TagKind::ThreadOp))
        })
        .and_then(|m| m.id.clone())
}

/// `/re <text>`.
pub(crate) fn re(app: &mut App, text: &str) -> bool {
    match last_op(app) {
        Some(id) => post(app, text, Some(id)),
        None => {
            app.status = Some(tr("input.talk_no_post").into());
            false
        }
    }
}

/// `r` on a whispers / dm row: put `/w <them> ` (or `/dm`) in the composer.
/// None = this row can't be answered.
pub(crate) fn reply_prefill(m: &Message) -> Option<String> {
    let (dm, who) = partner(m)?;
    let verb = if dm { "/dm" } else { "/w" };
    (!who.contains(char::is_whitespace)).then(|| format!("{verb} {who} "))
}

/// the other side of a whispers / dm row (a dm or not, and their name): the sender of theirs, the one it
/// went to of yours. None = not a row of a conversation of two.
pub(crate) fn partner(m: &Message) -> Option<(bool, String)> {
    let tag = m
        .tags
        .iter()
        .find(|t| matches!(t.kind, TagKind::Whisper | TagKind::Dm))?;
    // my own line told back in a chat (`you ► name`): it says who it went to
    if !m.extra.whisper_to.is_empty() {
        return Some((tag.kind == TagKind::Dm, m.extra.whisper_to.clone()));
    }
    // my own line: the tag names who it went to — `[whisper ► bob]`. the arrow says so in every language
    // (the name on the row is "you" translated)
    let who = match tag.text.split_once('►') {
        Some((_, to)) => to.trim().trim_end_matches(']').trim().to_string(),
        None => m.user.clone(),
    };
    (!who.is_empty()).then_some((tag.kind == TagKind::Dm, who))
}

/// finished calls, once per tick.
pub(crate) fn drain(app: &mut App) {
    while let Ok(m) = app.special.social_rx.try_recv() {
        match m {
            Msg::Say(t) if t.is_empty() => {}
            Msg::Sent(c, told) => {
                if c.dm {
                    app.special.dm_send = None;
                }
                crate::inline::told(app, &c, &told);
                learn(app, c)
            }
            Msg::Whispered(who, told) => crate::devwhispers::sent(app, who, told),
            Msg::Followed { name, id, say } => {
                // on the account now: it has no business on the device list too
                crate::localfollow::forget(app, &id);
                let key = name.to_lowercase();
                app.special.followed.retain(|f| f.1 != id && f.0 != key);
                app.special.follow_ids.insert(id.clone());
                app.special.followed.push((key, id));
                app.status = Some(say);
            }
            Msg::Unfollowed { id, say } => {
                crate::localfollow::forget(app, &id);
                app.special.followed.retain(|f| f.1 != id);
                app.special.follow_ids.remove(&id);
                app.status = Some(say);
            }
            Msg::PostTicket { id, secret } => {
                crate::postticket::keep(app, &id, &secret);
                app.status = Some(tr("feedact.device_key").into());
            }
            Msg::PostGone { id, say } => {
                crate::postticket::forget(app, &id);
                app.status = Some(say);
            }
            Msg::LocalFollow { id, name, also } => {
                app.status = Some(crate::localfollow::follow(app, &id, &name, also.as_deref()));
            }
            Msg::NoteFrom {
                platform,
                login,
                pid,
                text,
            } => crate::notes::from_account(app, platform, &login, &pid, &text),
            Msg::NoteAcked {
                platform,
                login,
                text,
            } => crate::notes::acked(app, platform, &login, &text),
            Msg::Imported(found) => crate::settings::imported(app, found),
            Msg::BringAsk(id) => crate::listsync::ask(app, id),
            Msg::Brought(b) => crate::listsync::brought(app, *b),
            Msg::FollowsRead(got) => crate::feedimport::landed(app, got),
            Msg::ImportSay(t) => crate::feedimport::said(app, t),
            Msg::Asking(t) => app.status = Some(t),
            Msg::Allowed(r) => crate::devwhispers::allowed(app, r),
            Msg::LocalMoved(gone) => crate::localfollow::moved(app, gone),
            Msg::DeviceMoved { tags, saved } => crate::devlists::moved(app, tags, saved),
            Msg::SavedGone(ids) => crate::devlists::gone(app, ids),
            Msg::HiddenMoved(gone) => crate::eventhide::moved(app, gone),
            Msg::EventsHidden { channel, .. } => crate::eventhide::hidden(app, &channel),
            Msg::Missing(why, draft) => {
                if hsauth::is_logged_out(&why) {
                    app.hs = None;
                }
                app.status = Some(why);
                if let Some(s) = app.special.dm_send.as_mut().filter(|s| s.draft == draft) {
                    s.failed = true;
                }
                if app.line.is_empty() {
                    app.line.replace_range(0, 0, &draft);
                }
            }
            Msg::TabsPut(put, cur) => crate::accounttabs::put_done(app, put, cur),
            Msg::Saved(page) => crate::feedact::show_saved(app, page),
            Msg::Pinned(rows) => crate::feedact::show_pinned(app, rows),
            Msg::Trending(rows) => crate::trending::show(app, rows),
            Msg::Tags(tags) => crate::tagact::show(app, tags),
            Msg::Sets(sets) => crate::setact::show(app, sets),
            Msg::Starred { id, starred } => crate::setact::starred(app, id, starred),
            Msg::SetSaved {
                name,
                emotes,
                existed,
            } => crate::setact::saved(app, &name, emotes, existed),
            Msg::SetGone(id) => crate::setact::gone(app, id),
            Msg::Thread {
                person,
                thread,
                say,
            } => crate::devsync::thread_found(app, person, thread, say),
            Msg::Away(a) => crate::devsync::away_landed(app, a),
            Msg::Named(n) => crate::named::landed(app, n),
            Msg::EditOpen { id, text, left } => crate::ownact::edit_open(app, &id, &text, left),
            Msg::Say(t) => {
                if hsauth::is_logged_out(&t) {
                    app.hs = None;
                }
                app.status = Some(t);
            }
            Msg::History {
                contacts,
                rows,
                pages,
                inbox,
            } => {
                for c in contacts {
                    learn(app, c);
                }
                special::backfill_whispers(app, rows);
                app.special.pages = Some(pages);
                app.special.inbox = Some(inbox);
            }
            Msg::Older {
                rows,
                pages,
                failed,
            } => {
                app.special.older_busy = false;
                let loading = tr("whispers.loading");
                if app.status.as_deref() == Some(loading) {
                    app.status = None;
                }
                if let Some(e) = failed {
                    app.status = Some(e);
                    continue;
                }
                special::backfill_whispers(app, rows);
                let held = app.special.pages.get_or_insert_with(Vec::new);
                for p in pages {
                    match held
                        .iter_mut()
                        .find(|h| h.who.id == p.who.id && h.who.dm == p.who.dm)
                    {
                        Some(h) => *h = p,
                        None => held.push(p),
                    }
                }
                if social::pages_to_ask(held, 1).is_empty() {
                    app.status = Some(tr("whispers.all").into());
                }
            }
            Msg::FollowEvents(got) => crate::followevents::loaded(app, got),
            Msg::Follows(found) => {
                // the whole list as the account said it: who the chat tabs show posts of
                app.special.follow_ids = found.iter().map(|f| f.id.clone()).collect();
                for f in found {
                    if !app.special.contacts.iter().any(|c| c.dm && c.id == f.id) {
                        learn(app, f);
                    }
                }
            }
            Msg::Hits(hits) => {
                let rows = hits
                    .into_iter()
                    .map(|h| Mention {
                        platform: h.platform,
                        channel: h.channel,
                        user: h.user,
                        color: None,
                        text: h.text,
                        id: h.id,
                        at: h.at,
                        emotes: Vec::new(),
                    })
                    .collect();
                special::backfill_mentions(app, rows);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hsauth::testkit::{client as fake_client, Fake};
    use heatsync_core::proto::{self, Event};
    use heatsync_core::Tag;
    use serde_json::json;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    /// a live-mode app whose heatsync login answers from `f`.
    fn live(f: &Arc<Fake>) -> App {
        let mut a = special::tests::app();
        a.feed = Feed::Live {
            rx: std::sync::mpsc::channel().1,
            start: Instant::now(),
            connected: true,
        };
        a.hs = Some(fake_client(f));
        a
    }

    /// the one answer the spawned call sends back.
    fn answer(a: &App) -> Msg {
        a.special
            .social_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("the call answered")
    }

    fn chat_line(a: &mut App, user: &str, uid: &str) {
        let mut m = msg(user, Tag::new("", TagKind::Origin));
        m.tags.clear();
        m.uid = Some(uid.into());
        a.channels[0].deliver(m);
    }

    fn msg(user: &str, tag: Tag) -> Message {
        Message {
            platform: Platform::Twitch,
            user: user.into(),
            text: "x".into(),
            color: None,
            badges: Vec::new(),
            reply_to: None,
            id: None,
            gone: None,
            note: None,
            emotes: None,
            tags: vec![tag],
            extra: Default::default(),
            uid: None,
            heat: 0.0,
        }
    }

    #[test]
    fn r_on_a_row_fills_the_right_command() {
        let w = msg("Bob", Tag::new("[whisper]", TagKind::Whisper));
        assert_eq!(reply_prefill(&w).as_deref(), Some("/w Bob "));
        let d = msg("Cat", Tag::new("[DM]", TagKind::Dm));
        assert_eq!(reply_prefill(&d).as_deref(), Some("/dm Cat "));
        // my own line answers the person it went to
        let mine = msg("you", Tag::new("[whisper ► bob]", TagKind::Whisper));
        assert_eq!(reply_prefill(&mine).as_deref(), Some("/w bob "));
        let mine_dm = msg("you", Tag::new("[DM ► cat]", TagKind::Dm));
        assert_eq!(reply_prefill(&mine_dm).as_deref(), Some("/dm cat "));
        // in another language "you" is another word: still the person it went to, never "/w du"
        let mine_de = msg("du", Tag::new("[whisper ► bob]", TagKind::Whisper));
        assert_eq!(reply_prefill(&mine_de).as_deref(), Some("/w bob "));
        // not a whisper row at all
        assert_eq!(
            reply_prefill(&msg("x", Tag::new("[OP]", TagKind::Op))),
            None
        );
        // a name with a space can't be typed back as a command
        assert_eq!(
            reply_prefill(&msg("two words", Tag::new("[whisper]", TagKind::Whisper))),
            None
        );
    }

    #[test]
    fn r_answers_who_wrote_last_by_the_same_route_and_with_nobody_says_how_to_start() {
        let f = Fake::new(vec![Ok((200, json!({"ok": true})))]);
        let mut a = live(&f);
        assert!(!reply(&mut a, "hi"), "nobody has written yet");
        assert_eq!(a.status.as_deref(), Some(tr("special.say_who")));
        assert!(f.seen.lock().unwrap().is_empty(), "nothing was sent");
        let bob = Contact {
            name: "Bob".into(),
            login: "bob".into(),
            id: "42".into(),
            dm: false,
        };
        learn(&mut a, bob.clone()); // what the arriving whisper did
        a.special.last_from = Some(bob);
        assert!(reply(&mut a, "hi bob"));
        assert!(matches!(answer(&a), Msg::Sent(c, _) if c.id == "42"));
        let seen = f.seen.lock().unwrap();
        assert_eq!(seen[0].1, "https://h.test/api/cli/twitch/whisper");
        assert_eq!(
            seen[0].3,
            Some(json!({"to_user_id": "42", "message": "hi bob"}))
        );
    }

    #[test]
    fn a_dm_ships_the_emotes_its_words_are_and_a_whisper_ships_none() {
        use heatsync_core::emote::{Emote, EmoteSet};
        let f = Fake::new(vec![
            Ok((200, json!({"success": true}))),
            Ok((200, json!({"ok": true}))),
        ]);
        let mut a = live(&f);
        let emote = |n: &str, provider: &str| Emote {
            name: n.into(),
            // one of yours is a heatsync upload: it lives on heatsync's own host
            url: if provider == "hs" {
                format!("https://cdn.heatsync.org/uploads/{n}.webp")
            } else {
                format!("https://cdn.hs/{n}.webp")
            },
            provider: provider.into(),
            id: n.into(),
            animated: false,
            zero_width: false,
            global: false,
            kind: Default::default(),
            season: None,
            pop: 0,
            real: None,
        };
        a.globals = EmoteSet::from_global_list([emote("Pog", "7tv")]);
        a.inventory = vec![emote("Mine", "hs")];
        let cat = Contact {
            name: "Cat".into(),
            login: "cat".into(),
            id: "12".into(),
            dm: true,
        };
        let bob = Contact {
            name: "Bob".into(),
            login: "bob".into(),
            id: "42".into(),
            dm: false,
        };
        learn(&mut a, cat);
        learn(&mut a, bob);
        assert!(direct(&mut a, true, "cat", "hi Pog Mine"));
        assert!(matches!(answer(&a), Msg::Sent(c, _) if c.id == "12"));
        assert!(direct(&mut a, false, "bob", "hi Pog"));
        assert!(matches!(answer(&a), Msg::Sent(c, _) if c.id == "42"));
        let seen = f.seen.lock().unwrap();
        assert_eq!(seen[0].1, "https://h.test/api/cli/dm");
        let mut body = seen[0].3.clone().unwrap();
        assert!(body["sendId"].as_str().is_some_and(|i| !i.is_empty()));
        body.as_object_mut().unwrap().remove("sendId");
        assert_eq!(
            body,
            json!({"toUserId": "12", "content": "hi Pog Mine", "emoteRefs": {
                "Pog": {"url": "https://cdn.hs/Pog.webp", "provider": "7tv"},
                "Mine": {"url": "https://cdn.heatsync.org/uploads/Mine.webp", "provider": "heatsync"},
            }})
        );
        assert_eq!(
            seen[1].3,
            Some(json!({"to_user_id": "42", "message": "hi Pog"})),
            "a twitch whisper carries text only"
        );
    }

    #[test]
    fn a_whisper_arriving_is_who_r_answers() {
        let f = Fake::new(vec![]);
        let mut a = live(&f);
        special::open(&mut a, TabKind::Whispers);
        let heatsync_core::proto::Event::Special(s) = heatsync_core::proto::parse(
            r#"{"type":"whisper:new","from_display_name":"Bob","from_twitch_id":"42","from_twitch_login":"bob","content":"x"}"#,
        ) else {
            panic!("a whisper is a special line");
        };
        special::event(&mut a, crate::net::ChatEvent::Special(s));
        assert_eq!(
            a.special.last_from.as_ref().map(|c| c.login.as_str()),
            Some("bob")
        );
    }

    #[test]
    fn w_finds_the_id_from_a_chat_line_on_screen_and_sends_it() {
        let f = Fake::new(vec![Ok((200, json!({"ok": true})))]);
        let mut a = live(&f);
        chat_line(&mut a, "Bob", "42");
        assert!(direct(&mut a, false, "@bob", "hi"));
        assert!(matches!(answer(&a), Msg::Sent(c, _) if c.id == "42"));
        let seen = f.seen.lock().unwrap();
        assert_eq!(seen[0].1, "https://h.test/api/cli/twitch/whisper");
        assert_eq!(
            seen[0].3,
            Some(json!({"to_user_id": "42", "message": "hi"}))
        );
    }

    /// the chat rows of tab `i` that are a whisper or dm you sent, told back: (their name, kind, words).
    fn told_rows(a: &App, i: usize) -> Vec<(String, TagKind, String)> {
        a.channels[i]
            .messages
            .iter()
            .filter(|m| !m.extra.whisper_to.is_empty())
            .map(|m| (m.extra.whisper_to.clone(), m.tags[0].kind, m.text.clone()))
            .collect()
    }

    // a whisper sent from a chat tab is told back in that tab once the send went through: `you ► name`, in
    // that tab and no other, once even when the server's own echo of it comes after, and `r` on it answers them
    #[test]
    fn a_whisper_sent_from_a_chat_tab_is_told_back_there_once_it_went() {
        let f = Fake::new(vec![Ok((200, json!({"ok": true})))]);
        let mut a = live(&f);
        let whispers = whispers_tab(&mut a, &f);
        let chat = |a: &App, name: &str| a.channels.iter().position(|c| c.name == name).unwrap();
        let (kick_tab, twitch_tab) = (chat(&a, "ex_p5"), chat(&a, "x_7"));
        a.focus = kick_tab;
        learn(
            &mut a,
            Contact {
                name: "Bob".into(),
                login: "bob".into(),
                id: "42".into(),
                dm: false,
            },
        );
        assert!(direct(&mut a, false, "bob", "hi bob"));
        let m = answer(&a);
        assert!(
            told_rows(&a, kick_tab).is_empty(),
            "nothing is told before it went"
        );
        a.special.social_tx.send(m).unwrap();
        drain(&mut a);
        assert_eq!(
            told_rows(&a, kick_tab),
            [("Bob".into(), TagKind::Whisper, "hi bob".into())]
        );
        let row = a.channels[kick_tab].messages.back().unwrap();
        assert_eq!(row.user, tr("social.you"));
        assert_eq!(row.id, None, "no room action can reach it");
        assert_eq!(reply_prefill(row).as_deref(), Some("/w Bob "));
        assert!(
            told_rows(&a, twitch_tab).is_empty(),
            "the other chat has none"
        );
        assert!(
            told_rows(&a, whispers).is_empty(),
            "the whispers tab has the real row, not this one"
        );
        assert_eq!(a.channels[kick_tab].unread(), heatsync_core::Unread::None);
        // the server tells the same send to every socket: the whispers tab draws it, the chat gets no second
        special::event(
            &mut a,
            crate::net::ChatEvent::Echo(social::Echo {
                dm: false,
                to: "42".into(),
                id: "9".into(),
                at: 0,
                content: "hi bob".into(),
                emotes: Vec::new(),
            }),
        );
        assert_eq!(told_rows(&a, kick_tab).len(), 1, "once");
    }

    #[test]
    fn a_whisper_that_failed_or_was_sent_from_the_whispers_tab_is_told_nowhere() {
        let f = Fake::new(vec![
            Ok((500, json!({"error": "boom"}))),
            Ok((200, json!({"ok": true}))),
        ]);
        let mut a = live(&f);
        let tab = whispers_tab(&mut a, &f);
        let twitch_tab = a.channels.iter().position(|c| c.name == "x_7").unwrap();
        a.focus = twitch_tab;
        let bob = Contact {
            name: "Bob".into(),
            login: "bob".into(),
            id: "42".into(),
            dm: false,
        };
        learn(&mut a, bob.clone());
        assert!(direct(&mut a, false, "bob", "hi"));
        let m = answer(&a);
        assert!(matches!(m, Msg::Missing(..)));
        a.special.social_tx.send(m).unwrap();
        drain(&mut a);
        assert!(
            told_rows(&a, twitch_tab).is_empty(),
            "a failed send shows no echo"
        );
        // typed in the open conversation of the whispers tab
        a.focus = tab;
        a.search.with = Some(bob);
        assert!(special::send(&mut a, TabKind::Whispers, "from here", None));
        let m = answer(&a);
        a.special.social_tx.send(m).unwrap();
        drain(&mut a);
        for i in 0..a.channels.len() {
            assert!(told_rows(&a, i).is_empty(), "tab {i}");
        }
    }

    #[test]
    fn w_to_a_stranger_looks_them_up_and_remembers_them() {
        let f = Fake::new(vec![
            Ok((200, json!({"twitch_id": "77", "display_name": "Ghost"}))),
            Ok((200, json!({"ok": true}))),
            Ok((200, json!({"ok": true}))),
        ]);
        let mut a = live(&f);
        assert!(direct(&mut a, false, "ghost", "hi"));
        assert!(matches!(answer(&a), Msg::Sent(..)));
        drain(&mut a); // nothing left; Sent was taken by answer(), so learn by hand
        learn(&mut a, find_sent(&f));
        // the second whisper needs no lookup
        assert!(direct(&mut a, false, "ghost", "again"));
        answer(&a);
        let seen = f.seen.lock().unwrap();
        assert!(seen[0]
            .1
            .contains("/users/lookup?login=ghost&platform=twitch"));
        assert_eq!(
            seen[1].3,
            Some(json!({"to_user_id": "77", "message": "hi"}))
        );
        assert_eq!(seen[2].1, "https://h.test/api/cli/twitch/whisper");
    }

    /// the contact the first send went to, rebuilt from its request body.
    fn find_sent(f: &Arc<Fake>) -> Contact {
        let id = f.seen.lock().unwrap()[1].3.as_ref().unwrap()["to_user_id"]
            .as_str()
            .unwrap()
            .to_string();
        Contact {
            name: "Ghost".into(),
            login: "ghost".into(),
            id,
            dm: false,
        }
    }

    #[test]
    fn a_whisper_dm_or_group_line_is_recalled_but_never_saved() {
        let f = Fake::new(vec![Ok((404, json!({}))); 8]);
        let mut a = live(&f);
        a.special.last_from = Some(Contact {
            name: "amy".into(),
            login: "amy".into(),
            id: "5".into(),
            dm: false,
        });
        let sent = [
            "/w amy one",
            "/W amy two",
            "/r three",
            "/dm amy four",
            "/group amy,cat five",
        ];
        for line in sent {
            a.line.replace_range(0, a.line.text().chars().count(), line);
            crate::input::send_focused(&mut a);
        }
        special::open(&mut a, TabKind::Whispers);
        a.search.with = a.special.last_from.clone();
        a.line
            .replace_range(0, a.line.text().chars().count(), "plain six");
        crate::input::send_focused(&mut a);
        for line in sent.iter().chain(&["plain six"]) {
            assert!(a.line.history().iter().any(|l| l == line), "recall: {line}");
        }
        assert_eq!(a.line.saved_history(), Vec::<String>::new());
        // from a room, up-arrow never offers the plain words
        a.focus = a
            .channels
            .iter()
            .position(|c| !c.kind.is_special())
            .unwrap();
        a.mode = crate::app::InputMode::Insert;
        a.line.replace_range(0, a.line.text().chars().count(), "");
        for _ in 0..sent.len() + 1 {
            crate::input::handle_key(&mut a, crossterm::event::KeyCode::Up.into());
            assert_ne!(a.line.text(), "plain six");
        }
    }

    #[test]
    fn an_unknown_name_gives_the_draft_back() {
        let f = Fake::new(vec![Ok((404, json!({}))), Ok((404, json!({})))]);
        let mut a = live(&f);
        assert!(direct(&mut a, false, "ghost", "hi there"));
        let m = answer(&a);
        a.special.social_tx.send(m).unwrap();
        drain(&mut a);
        assert_eq!(a.status.as_deref(), Some("no twitch user ghost"));
        assert_eq!(a.line.text(), "/w ghost hi there");
        a.line.accept();
        assert!(direct(&mut a, true, "ghost", "yo"));
        let m = answer(&a);
        a.special.social_tx.send(m).unwrap();
        drain(&mut a);
        assert_eq!(a.status.as_deref(), Some("no heatsync user ghost"));
        assert_eq!(a.line.text(), "/dm ghost yo");
    }

    #[test]
    fn dm_goes_to_a_known_heatsync_user_and_a_refusal_reaches_the_status_bar() {
        let f = Fake::new(vec![Ok((403, json!({"needs_consent": true})))]);
        let mut a = live(&f);
        learn(
            &mut a,
            Contact {
                name: "Cat".into(),
                login: "cat".into(),
                id: "u_12".into(),
                dm: true,
            },
        );
        assert!(direct(&mut a, true, "cat", "yo"));
        let Msg::Missing(t, draft) = answer(&a) else {
            panic!("a refusal gives the words back")
        };
        assert!(t.contains("accept the terms"));
        assert_eq!(draft, "/dm cat yo");
        assert_eq!(
            f.seen.lock().unwrap()[0].3.as_ref().unwrap()["content"],
            "yo"
        );
    }

    /// the dm bodies a fake server saw, as (words, send id).
    fn dms_seen(f: &Arc<Fake>) -> Vec<(String, String)> {
        f.seen
            .lock()
            .unwrap()
            .iter()
            .map(|r| {
                let b = r.3.as_ref().unwrap();
                (
                    b["content"].to_string(),
                    b["sendId"].as_str().unwrap().to_string(),
                )
            })
            .collect()
    }

    fn cat() -> Contact {
        Contact {
            name: "Cat".into(),
            login: "cat".into(),
            id: "u_12".into(),
            dm: true,
        }
    }

    // a dm whose answer was lost may have been stored: sent again as it was, it goes under the same id and
    // the server stores it once; a new line, or the same words after one that went, is a new send
    #[test]
    fn a_dm_sent_again_after_a_failure_keeps_its_send_id() {
        let boom = || Ok((500, json!({"error": "boom"})));
        let f = Fake::new(vec![
            boom(),
            Ok((200, json!({}))),
            Ok((200, json!({}))),
            Ok((200, json!({}))),
        ]);
        let mut a = live(&f);
        learn(&mut a, cat());
        let round = |a: &mut App, text: &str| {
            assert!(direct(a, true, "cat", text));
            let m = answer(a);
            a.special.social_tx.send(m).unwrap();
            drain(a);
            a.line.reset();
        };
        round(&mut a, "yo");
        round(&mut a, "yo");
        round(&mut a, "yo");
        round(&mut a, "hey");
        let seen = dms_seen(&f);
        assert_eq!(seen.len(), 4);
        assert_eq!(
            seen[0].1, seen[1].1,
            "the failed line goes again under its id"
        );
        assert_ne!(
            seen[1].1, seen[2].1,
            "the same words after one that went are a new dm"
        );
        assert_ne!(seen[2].1, seen[3].1, "other words are a new dm");
        assert!(seen.iter().all(|s| !s.1.is_empty() && s.1.len() <= 64));
    }

    #[test]
    fn a_post_and_a_reply_use_the_documented_body() {
        let f = Fake::new(vec![Ok((200, json!({}))), Ok((200, json!({})))]);
        let mut a = live(&f);
        assert!(post(&mut a, "gm", None));
        answer(&a);
        assert!(post(&mut a, "same", Some("abc12".into())));
        answer(&a);
        let seen = f.seen.lock().unwrap();
        assert_eq!(seen[0].3, Some(json!({"content": "gm"})));
        assert_eq!(
            seen[1].3,
            Some(json!({"content": "same", "reply_to": "abc12"}))
        );
    }

    /// a post or a whisper that fails comes back into the box with what was typed, and the reason says why.
    #[test]
    fn a_post_or_a_whisper_that_fails_gives_the_words_back() {
        let boom = || Ok((500, json!({"error": "boom"})));
        let f = Fake::new(vec![boom(), boom()]);
        let mut a = live(&f);
        assert!(post(&mut a, "gm all", None), "taken: the box clears");
        let m = answer(&a);
        assert!(matches!(&m, Msg::Missing(_, d) if d == "gm all"));
        a.special.social_tx.send(m).unwrap();
        drain(&mut a);
        assert_eq!(a.line.text(), "gm all", "the words are back");
        assert!(a.status.is_some());

        a.line.reset();
        learn(
            &mut a,
            Contact {
                name: "Bob".into(),
                login: "bob".into(),
                id: "42".into(),
                dm: false,
            },
        );
        assert!(direct(&mut a, false, "bob", "hi there"));
        let m = answer(&a);
        assert!(matches!(&m, Msg::Missing(_, d) if d == "/w bob hi there"));
        a.special.social_tx.send(m).unwrap();
        drain(&mut a);
        assert_eq!(a.line.text(), "/w bob hi there");

        // what the person has typed since is never overwritten
        a.line.reset();
        a.line.replace_range(0, 0, "something else");
        a.special
            .social_tx
            .send(Msg::Missing("no".into(), "old words".into()))
            .unwrap();
        drain(&mut a);
        assert_eq!(a.line.text(), "something else");
    }

    #[test]
    fn nothing_is_sent_without_a_login() {
        let mut a = special::tests::app();
        assert!(!post(&mut a, "gm", None));
        assert!(!direct(&mut a, false, "bob", "hi"));
        assert!(a.status.as_deref().unwrap().contains("heatsync-tui login"));
    }

    #[test]
    fn follows_changed_teaches_new_dm_contacts_without_duplicating() {
        let f = Fake::new(vec![Ok((
            200,
            json!({"following": [{"id": "u9", "username": "streamer"}, {"id": "12", "username": "cat"}]}),
        ))]);
        let mut a = live(&f);
        learn(
            &mut a,
            social::Contact {
                name: "cat".into(),
                login: "cat".into(),
                id: "12".into(),
                dm: true,
            },
        );
        refresh_follows(&mut a);
        refresh_follows(&mut a); // inside the gap: one request
        let m = answer(&a);
        assert!(matches!(&m, Msg::Follows(c) if c.len() == 2));
        a.special.social_tx.send(m).unwrap();
        drain(&mut a);
        let ids: Vec<_> = a.special.contacts.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["12", "u9"]);
        assert_eq!(f.seen.lock().unwrap().len(), 1);
    }

    fn feed_row(id: &str, reply: bool) -> Event {
        proto::parse(
            &json!({"type": "new-message", "base36_id": id, "content": "x", "username": "u",
                    "is_op": !reply, "platform": "twitch"})
            .to_string(),
        )
    }

    #[test]
    fn re_answers_the_newest_top_level_post_not_a_reply() {
        let mut a = special::tests::app();
        let i = special::add(&mut a, TabKind::Feed);
        for (id, reply) in [("op1", false), ("op2", false), ("re1", true)] {
            let Event::Special(s) = feed_row(id, reply) else {
                panic!("row")
            };
            special::event(&mut a, crate::net::ChatEvent::Special(s));
        }
        assert_eq!(a.channels[i].messages.len(), 3);
        assert_eq!(last_op(&a).as_deref(), Some("op2"));
        // no feed tab → nothing to answer
        let mut b = special::tests::app();
        assert!(!re(&mut b, "x"));
        assert!(b.status.as_deref().unwrap().contains("open /feed"));
    }

    // a send of yours drawn from its echo, then read again in the history: one line, not two
    #[test]
    fn an_echoed_send_is_not_doubled_by_the_history_that_follows() {
        let bob = Contact {
            name: "Bob".into(),
            login: "bob".into(),
            id: "42".into(),
            dm: false,
        };
        let mut a = special::tests::app();
        let i = special::add(&mut a, TabKind::Whispers);
        learn(&mut a, bob.clone());
        let Event::Echo(e) = proto::parse(
            r#"{"type":"whisper:sent","id":9,"to_twitch_id":"42","content":"hello bob"}"#,
        ) else {
            panic!("echo")
        };
        special::event(&mut a, crate::net::ChatEvent::Echo(e));
        let thread = heatsync_core::social::whisper_thread(
            &json!({"messages": [{"id": 9, "from_twitch_id": "1", "to_twitch_id": "42", "content": "hello bob"}]}),
            &bob,
        );
        a.special
            .social_tx
            .send(Msg::History {
                contacts: vec![],
                rows: thread,
                pages: vec![],
                inbox: vec![],
            })
            .unwrap();
        drain(&mut a);
        assert_eq!(a.channels[i].messages.len(), 1);
        assert_eq!(a.channels[i].messages[0].text, "hello bob");
    }

    #[test]
    fn history_teaches_contacts_and_fills_the_whispers_tab_once() {
        let mut a = special::tests::app();
        let i = special::add(&mut a, TabKind::Whispers);
        let row = |at: i64, text: &str| heatsync_core::social::Row {
            at,
            line: {
                let Event::Special(s) = proto::parse(
                    &json!({"type": "whisper:new", "from_twitch_id": "42", "from_twitch_login": "bob",
                            "from_display_name": "Bob", "content": text})
                    .to_string(),
                ) else {
                    panic!("row")
                };
                s
            },
        };
        // a live whisper arrived before the history did
        let Event::Special(live_row) = proto::parse(
            r#"{"type":"whisper:new","from_twitch_id":"42","from_twitch_login":"bob","from_display_name":"Bob","content":"new"}"#,
        ) else {
            panic!("row")
        };
        special::event(&mut a, crate::net::ChatEvent::Special(live_row));
        a.special
            .social_tx
            .send(Msg::History {
                contacts: vec![],
                rows: vec![row(1, "old"), row(2, "new")],
                pages: vec![],
                inbox: vec![],
            })
            .unwrap();
        drain(&mut a);
        let texts: Vec<_> = a.channels[i]
            .messages
            .iter()
            .map(|m| m.text.as_str())
            .collect();
        assert_eq!(texts, ["old", "new"]); // history first, the live row not doubled
        assert_eq!(find(&a, false, "bob").unwrap().id, "42"); // learned from the live frame
    }

    #[test]
    fn server_hits_join_the_log_once_and_never_duplicate_a_local_mention() {
        let mut a = special::tests::app();
        let i = special::add(&mut a, TabKind::Mentions);
        let local = Mention {
            platform: Platform::Twitch,
            channel: "x_7".into(),
            user: "bob".into(),
            color: None,
            text: "hey me_own long message here".into(),
            id: None,
            at: 100,
            emotes: Vec::new(),
        };
        special::mention(&mut a, local, true);
        let hit = |user: &str, text: &str, id: &str| heatsync_core::social::Hit {
            id: Some(id.into()),
            platform: Platform::Twitch,
            channel: "x_7".into(),
            user: user.into(),
            text: text.into(),
            at: 0,
        };
        // newest first, as the server lists them; the first is the one we already have
        a.special
            .social_tx
            .send(Msg::Hits(vec![
                hit("amy", "me_own?", "m3"),
                hit("bob", "hey me_own long", "m1"),
            ]))
            .unwrap();
        drain(&mut a);
        assert_eq!(a.channels[i].messages.len(), 2);
        // amy's hit is older than the local line (at 0 < 100): it sits before it
        assert_eq!(a.channels[i].messages[0].user, "amy");
        // opening again brings the same hits: nothing doubles
        a.special
            .social_tx
            .send(Msg::Hits(vec![hit("amy", "me_own?", "m3")]))
            .unwrap();
        drain(&mut a);
        assert_eq!(a.channels[i].messages.len(), 2);
        assert_eq!(a.special.log.rows().count(), 2);
    }
    /// a live app with no login whose public calls answer from `f`.
    fn signed_out(f: &Arc<Fake>) -> App {
        let mut a = live(f);
        a.hs = None;
        a.special.public = f.clone();
        a
    }

    #[test]
    fn signed_out_a_post_goes_anonymously_with_no_token_and_says_so() {
        let f = Fake::new(vec![
            Ok((200, json!({"success": true}))),
            Ok((200, json!({}))),
        ]);
        let mut a = signed_out(&f);
        assert!(post(&mut a, "gm", None));
        assert_eq!(a.status.as_deref(), Some(tr("input.talk_posted_anon")));
        answer(&a);
        assert!(re_to(&mut a, "same", "abc12"));
        answer(&a);
        let seen = f.seen.lock().unwrap();
        assert_eq!(seen[0].1, "https://heatsync.org/api/messages");
        assert!(seen.iter().all(|s| s.2.is_none()), "never a bearer");
        assert_eq!(seen[0].3, Some(json!({"content": "gm"})));
        assert_eq!(
            seen[1].3,
            Some(json!({"content": "same", "reply_to": "abc12"}))
        );
    }

    fn re_to(a: &mut App, text: &str, id: &str) -> bool {
        post(a, text, Some(id.into()))
    }

    #[test]
    fn signed_out_the_sites_pace_says_how_long_to_wait() {
        let f = Fake::new(vec![Ok((
            429,
            json!({"error": "slow", "code": "anon_slow_down", "resetIn": 7}),
        ))]);
        let mut a = signed_out(&f);
        assert!(post(&mut a, "gm", None));
        let m = answer(&a);
        a.special.social_tx.send(m).unwrap();
        drain(&mut a);
        let said = a.status.clone().unwrap_or_default();
        assert!(said.contains("7s"), "{said}");
        assert!(a.hs.is_none(), "a pace is not a dead login");
    }

    #[test]
    fn signed_in_a_post_never_goes_the_anonymous_way() {
        let f = Fake::new(vec![Ok((200, json!({})))]);
        let mut a = live(&f);
        a.special.public = Fake::new(vec![]);
        assert!(post(&mut a, "gm", None));
        answer(&a);
        assert_eq!(a.status.as_deref(), Some(tr("input.talk_posted")));
        assert_eq!(
            f.seen.lock().unwrap()[0].1,
            "https://h.test/api/cli/messages"
        );
    }

    /// the whispers tab, opened without the history load (which would answer from the same canned replies).
    fn whispers_tab(a: &mut App, f: &Arc<Fake>) -> usize {
        a.hs = None;
        let i = special::add(a, TabKind::Whispers);
        a.hs = Some(fake_client(f));
        i
    }

    fn convo(id: &str, next: social::Next) -> social::Page {
        social::Page {
            who: Contact {
                name: id.into(),
                login: format!("p{id}"),
                id: id.into(),
                dm: false,
            },
            next,
        }
    }

    // going past the oldest whisper held asks for older ones: the conversation never read first, and the
    // answer lands in front of what is shown while the view stays put
    #[test]
    fn going_past_the_oldest_whisper_asks_for_older_ones_and_they_land_in_front() {
        use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        let f = Fake::new(vec![Ok((
            200,
            json!({"messages": [{"from_twitch_id": "9", "from_twitch_login": "p9", "content": "from long ago", "created_at": "2026-10-04T20:00:10.000Z"}]}),
        ))]);
        let mut a = live(&f);
        let i = whispers_tab(&mut a, &f);
        a.focus = i;
        a.mode = crate::app::InputMode::Normal;
        a.special.pages = Some(vec![
            convo("1", social::Next::Done),
            convo("9", social::Next::Unloaded),
        ]);
        crate::input::handle_key(&mut a, KeyEvent::new(KeyCode::Home, KeyModifiers::NONE));
        assert!(a.special.older_busy, "asked once");
        assert!(a.status.as_deref().unwrap().contains("older"));
        // asking again while it is out does not ask twice
        crate::input::handle_key(&mut a, KeyEvent::new(KeyCode::Home, KeyModifiers::NONE));
        let m = answer(&a);
        a.special.social_tx.send(m).unwrap();
        drain(&mut a);
        assert!(!a.special.older_busy);
        assert_eq!(
            f.seen.lock().unwrap().len(),
            1,
            "one call, for the unread one"
        );
        assert_eq!(a.channels[i].messages[0].text, "from long ago");
        let held = a.special.pages.as_ref().unwrap();
        assert!(held.iter().all(|p| p.next == social::Next::Done));
        assert!(
            a.status.as_deref().unwrap().contains("every"),
            "nothing is left: say so"
        );
        // nothing left to ask: going past the top says so and calls nobody
        crate::input::handle_key(&mut a, KeyEvent::new(KeyCode::Home, KeyModifiers::NONE));
        assert_eq!(f.seen.lock().unwrap().len(), 1);
    }

    #[test]
    fn another_tab_or_a_view_not_at_the_top_never_asks_for_older_whispers() {
        use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        let f = Fake::new(vec![]);
        let mut a = live(&f);
        a.special.pages = Some(vec![convo("9", social::Next::Unloaded)]);
        a.mode = crate::app::InputMode::Normal;
        // a chat tab
        a.focus = 0;
        crate::input::handle_key(&mut a, KeyEvent::new(KeyCode::Home, KeyModifiers::NONE));
        assert!(!a.special.older_busy);
        // a whispers tab with more held than the pane shows, parked at the newest
        let i = whispers_tab(&mut a, &f);
        a.focus = i;
        a.page_fit.set(5);
        for n in 0..40 {
            a.channels[i].deliver(msg("bob", Tag::new("", TagKind::Whisper)));
            let _ = n;
        }
        crate::input::handle_key(&mut a, KeyEvent::new(KeyCode::PageUp, KeyModifiers::NONE));
        assert!(
            !a.special.older_busy,
            "a page back is not the top of 40 lines"
        );
        crate::input::handle_key(&mut a, KeyEvent::new(KeyCode::Home, KeyModifiers::NONE));
        assert!(a.special.older_busy, "the oldest line held: ask");
    }

    // a feed post carries the emotes its words are, like a dm: yours, then the globals; `share_emotes=off`
    // sends the words alone, and a post with no login carries none of yours
    #[test]
    fn a_feed_post_ships_the_emotes_its_words_are_unless_sharing_is_off() {
        use heatsync_core::emote::{Emote, EmoteSet};
        let f = Fake::new(vec![Ok((200, json!({"success": true}))); 2]);
        let mut a = live(&f);
        let emote = |n: &str, provider: &str| Emote {
            name: n.into(),
            // one of yours is a heatsync upload: it lives on heatsync's own host
            url: if provider == "hs" {
                format!("https://cdn.heatsync.org/uploads/{n}.webp")
            } else {
                format!("https://cdn.hs/{n}.webp")
            },
            provider: provider.into(),
            id: n.into(),
            animated: false,
            zero_width: false,
            global: false,
            kind: Default::default(),
            season: None,
            pop: 0,
            real: None,
        };
        a.globals = EmoteSet::from_global_list([emote("Pog", "7tv")]);
        a.inventory = vec![emote("Mine", "hs")];
        assert!(post(&mut a, "gm Pog Mine", None));
        assert!(matches!(answer(&a), Msg::Say(_)));
        a.share_emotes = false;
        assert!(post(&mut a, "gm Pog Mine", None));
        assert!(matches!(answer(&a), Msg::Say(_)));
        let seen = f.seen.lock().unwrap();
        assert_eq!(seen[0].1, "https://h.test/api/cli/messages");
        assert_eq!(
            seen[0].3,
            Some(json!({"content": "gm Pog Mine", "emote_refs": {
                "Pog": {"url": "https://cdn.hs/Pog.webp", "provider": "7tv"},
                "Mine": {"url": "https://cdn.heatsync.org/uploads/Mine.webp", "provider": "heatsync"},
            }}))
        );
        assert_eq!(
            seen[1].3,
            Some(json!({"content": "gm Pog Mine"})),
            "share_emotes=off: the post leaves exactly as typed"
        );
        drop(seen);
        a.share_emotes = true;
        let anon = feed_refs(&a, "gm Pog Mine", false);
        assert!(anon.contains_key("Pog") && !anon.contains_key("Mine"));
    }
}
