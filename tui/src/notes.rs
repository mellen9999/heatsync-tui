//! `/note <user> [text]` and `/delnote <user>`: a private note on a person, kept in
//! `~/.config/heatsync/notes` (the desktop's file and format) and shown on their card. signed in, a person
//! with a heatsync account is synced through the account's user notes: when their card opens the
//! account's note wins, a note only kept here goes up once, and a save or a delete writes through. the
//! text is never logged. the rules (what a name is, the cap, the file) are core's.

use crate::app::{App, Feed};
use crate::card::Load;
use crate::social::Msg;
use crate::talk;
use heatsync_core::i18n::{tr, trf};
use heatsync_core::notes::{self, Notes};
use heatsync_core::slash::NoteCmd;
use heatsync_core::Platform;
use std::path::PathBuf;

/// a file bigger than this is not ours; it reads as empty.
const MAX_FILE: u64 = 1024 * 1024;

fn path() -> Option<PathBuf> {
    Some(crate::config::dir()?.join("notes"))
}

pub(crate) fn load() -> Notes {
    let Some(p) = path() else {
        return Notes::default();
    };
    if !std::fs::metadata(&p).is_ok_and(|m| m.is_file() && m.len() <= MAX_FILE) {
        return Notes::default();
    }
    std::fs::read(&p).map_or_else(
        |_| Notes::default(),
        |b| Notes::parse(&String::from_utf8_lossy(&b)),
    )
}

/// kept only live: the demo writes nothing.
fn save(app: &App) {
    if !matches!(app.feed, Feed::Live { .. }) {
        return;
    }
    if let Some(p) = path() {
        let _ = crate::usagestore::write_atomic(&p, &app.notes.render());
    }
}

/// what a bare name means here: the tab's own platform.
fn bare(app: &App) -> Platform {
    app.channels
        .get(app.focus)
        .filter(|c| !c.kind.is_special())
        .map_or(Platform::Twitch, |c| c.platform)
}

/// the heatsync id the open card named for this person, once it has answered.
fn card_pid(app: &App, p: Platform, login: &str) -> Option<String> {
    let c = app
        .card
        .as_ref()
        .filter(|c| c.platform == p && c.user.eq_ignore_ascii_case(login))?;
    match &c.load {
        Load::Got(i) => i.profile_id.clone(),
        _ => None,
    }
}

/// the card of this person, when it is up, shows what is kept now.
fn show(app: &mut App, p: Platform, login: &str) {
    let text = Some(app.notes.text(p, login).to_string()).filter(|t| !t.is_empty());
    if let Some(c) = app
        .card
        .as_mut()
        .filter(|c| c.platform == p && c.user.eq_ignore_ascii_case(login))
    {
        c.note = text;
    }
}

fn tag(p: Platform, login: &str) -> String {
    match p {
        Platform::Twitch => login.to_string(),
        p => format!("{}:{login}", p.id()),
    }
}

pub(crate) fn run(app: &mut App, cmd: NoteCmd) {
    let (who, text, del) = match cmd {
        NoteCmd::Set(w, t) => (w, t, false),
        NoteCmd::Del(w) => (w, String::new(), true),
    };
    let Some((p, login)) = notes::who(&who, bare(app)) else {
        app.status = Some(
            tr(if del {
                "slash.usage_delnote"
            } else {
                "slash.usage_note"
            })
            .into(),
        );
        return;
    };
    let tag = tag(p, &login);
    let clean = notes::clean(&text);
    if clean.is_empty() {
        let had = app.notes.delete(p, &login);
        // the account keeps its copy until told
        if let Some(id) = had
            .as_ref()
            .and_then(|n| n.pid.clone())
            .or_else(|| card_pid(app, p, &login))
        {
            put(app, p, &login, &id, "");
        }
        save(app);
        show(app, p, &login);
        app.status = Some(trf(
            if had.is_some() {
                "note.removed"
            } else {
                "note.none"
            },
            &[("tag", &tag)],
        ));
        return;
    }
    let pid = card_pid(app, p, &login);
    if !app.notes.set(p, &login, &clean, pid) {
        app.status = Some(tr("note.full").into());
        return;
    }
    if let Some(id) = app.notes.get(p, &login).and_then(|n| n.pid.clone()) {
        put(app, p, &login, &id, &clean);
    }
    save(app);
    show(app, p, &login);
    app.status = Some(trf("note.saved", &[("tag", &tag)]));
}

/// write the note through to the account (an empty text deletes it there).
fn put(app: &App, p: Platform, login: &str, id: &str, text: &str) {
    let Some(c) = talk::client(app) else { return };
    let (login, id, text) = (login.to_string(), id.to_string(), text.to_string());
    talk::spawn(app, c, move |c| match c.put_user_note(&id, &text) {
        Ok(()) if !text.is_empty() => Msg::NoteAcked {
            platform: p,
            login,
            text,
        },
        Ok(()) => Msg::Say(String::new()),
        Err(e) => Msg::Say(e),
    });
}

/// a card answered with the person's heatsync id: ask the account for its note.
pub(crate) fn card_answered(app: &App, p: Platform, login: &str) {
    let Some(id) = card_pid(app, p, login) else {
        return;
    };
    let Some(c) = talk::client(app) else { return };
    let login = login.to_string();
    talk::spawn(app, c, move |c| match c.user_note(&id) {
        Ok(text) => Msg::NoteFrom {
            platform: p,
            login,
            pid: id,
            text,
        },
        // a failed read changes nothing and says nothing: the card still shows the local note
        Err(_) => Msg::Say(String::new()),
    });
}

/// the account's answer: its note wins; with none, a note only kept here goes up once.
pub(crate) fn from_account(app: &mut App, p: Platform, login: &str, pid: &str, text: &str) {
    let server = notes::clean(text);
    if !server.is_empty() {
        let same = app
            .notes
            .get(p, login)
            .is_some_and(|n| n.text == server && n.synced);
        if !same {
            app.notes.adopt(p, login, &server, pid);
            save(app);
        }
    } else if let Some(n) = app.notes.get(p, login).filter(|n| !n.synced).cloned() {
        app.notes.set(p, login, &n.text, Some(pid.to_string()));
        put(app, p, login, pid, &n.text);
    }
    show(app, p, login);
}

/// an upload landed.
pub(crate) fn acked(app: &mut App, p: Platform, login: &str, text: &str) {
    if app.notes.acked(p, login, text) {
        save(app);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::card::{self, Got, Info};
    use crate::hsauth::testkit::{client, Fake};
    use serde_json::json;
    use std::sync::mpsc::channel;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    fn live(f: &Arc<Fake>) -> App {
        let mut a = crate::special::tests::app();
        a.feed = Feed::Live {
            rx: channel().1,
            start: Instant::now(),
            connected: true,
        };
        a.hs = Some(client(f));
        a
    }

    fn said(a: &mut App) -> String {
        let m = a
            .special
            .social_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("the call answered");
        a.special.social_tx.send(m).unwrap();
        talk::drain(a);
        a.status.clone().unwrap_or_default()
    }

    fn set(a: &mut App, who: &str, text: &str) {
        run(a, NoteCmd::Set(who.into(), text.into()));
    }

    /// the card of `name` open on the focused tab, answered with this heatsync id.
    fn card_with(a: &mut App, name: &str, id: Option<&str>) {
        let (tx, rx) = channel();
        tx.send(Got::Info(Some(Info {
            registered: id.is_some(),
            profile_id: id.map(str::to_string),
            rows: Vec::new(),
        })))
        .unwrap();
        card::open_named_with(a, Platform::Twitch, name, move |_, _, _, _| rx);
        card::pump(a);
    }

    fn calls(f: &Arc<Fake>) -> Vec<(String, String, Option<serde_json::Value>)> {
        f.seen
            .lock()
            .unwrap()
            .iter()
            .map(|s| (s.0.clone(), s.1.replace("https://h.test", ""), s.3.clone()))
            .collect()
    }

    #[test]
    fn a_note_is_kept_said_shown_on_the_card_and_taken_away_again() {
        let dir = crate::config::own_test_dir();
        let f = Fake::new(vec![]);
        let mut a = live(&f);
        card_with(&mut a, "Bob", None);
        set(&mut a, "bob", "likes   cats");
        assert_eq!(a.status.as_deref(), Some("note kept on bob"));
        assert_eq!(a.notes.text(Platform::Twitch, "BOB"), "likes cats");
        let text = |a: &App| {
            card::lines(a.card.as_ref().unwrap(), 60)
                .iter()
                .map(|l| l.to_string())
                .collect::<Vec<_>>()
                .join("\n")
        };
        assert!(
            text(&a).contains("note") && text(&a).contains("likes cats"),
            "{}",
            text(&a)
        );
        // kept on disk in the desktop's format, and read back
        let file = std::fs::read_to_string(dir.join("notes")).unwrap();
        assert_eq!(file, "twitch:bob\t0\t\tlikes cats\n");
        assert_eq!(load().text(Platform::Twitch, "bob"), "likes cats");
        run(&mut a, NoteCmd::Del("bob".into()));
        assert_eq!(a.status.as_deref(), Some("note on bob removed"));
        assert!(!text(&a).contains("likes cats"));
        run(&mut a, NoteCmd::Del("bob".into()));
        assert_eq!(a.status.as_deref(), Some("no note on bob"));
        assert_eq!(std::fs::read_to_string(dir.join("notes")).unwrap(), "");
        assert!(
            f.seen.lock().unwrap().is_empty(),
            "no account, nothing sent"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_bare_name_is_met_on_the_tabs_platform_and_a_prefix_names_another() {
        let mut a = crate::special::tests::app();
        a.focus = 1;
        set(&mut a, "Al", "kick al");
        set(&mut a, "twitch:al", "twitch al");
        assert_eq!(a.notes.text(Platform::Kick, "al"), "kick al");
        assert_eq!(a.notes.text(Platform::Twitch, "al"), "twitch al");
        assert_eq!(a.status.as_deref(), Some("note kept on al"));
        set(&mut a, "nope:al", "x");
        assert_eq!(a.status.as_deref(), Some("usage: /note <user> [text]"));
        run(&mut a, NoteCmd::Del("nope:al".into()));
        assert_eq!(a.status.as_deref(), Some("usage: /delnote <user>"));
    }

    #[test]
    fn a_person_with_an_account_has_the_note_written_through_and_an_empty_one_takes_it_away() {
        let dir = crate::config::own_test_dir();
        let f = Fake::new(vec![
            Ok((200, json!({"note": ""}))),
            Ok((200, json!({"ok": true}))),
            Ok((200, json!({"ok": true}))),
        ]);
        let mut a = live(&f);
        card_with(&mut a, "bob", Some("u42"));
        // the card's own ask for the account's note comes first, and says nothing
        said(&mut a);
        set(&mut a, "bob", "owes me one");
        said(&mut a);
        run(&mut a, NoteCmd::Del("bob".into()));
        assert_eq!(a.status.as_deref(), Some("note on bob removed"));
        std::thread::sleep(Duration::from_millis(300));
        let _ = std::fs::remove_dir_all(dir);
        let c = calls(&f);
        assert!(
            c.contains(&(
                "PUT".into(),
                "/api/cli/user-notes/u42".into(),
                Some(json!({"note": "owes me one"}))
            )),
            "{c:?}"
        );
        assert!(
            c.contains(&(
                "PUT".into(),
                "/api/cli/user-notes/u42".into(),
                Some(json!({"note": ""}))
            )),
            "{c:?}"
        );
        assert!(a.notes.is_empty());
    }

    #[test]
    fn the_accounts_note_wins_and_one_only_kept_here_goes_up_once() {
        let f = Fake::new(vec![Ok((200, json!({"ok": true})))]);
        let mut a = live(&f);
        let t = Platform::Twitch;
        a.notes.set(t, "bob", "mine", None);
        from_account(&mut a, t, "bob", "u1", "theirs from the account");
        assert_eq!(a.notes.text(t, "bob"), "theirs from the account");
        assert!(a.notes.get(t, "bob").unwrap().synced);
        // the account has none: the local-only one goes up, once, and is synced when it lands
        a.notes.set(t, "al", "only here", None);
        from_account(&mut a, t, "al", "u2", "");
        said(&mut a);
        assert!(a.notes.get(t, "al").unwrap().synced);
        assert_eq!(
            calls(&f),
            [(
                "PUT".into(),
                "/api/cli/user-notes/u2".into(),
                Some(json!({"note": "only here"}))
            )]
        );
        // synced already: asking again sends nothing more
        from_account(&mut a, t, "al", "u2", "");
        assert_eq!(calls(&f).len(), 1);
    }

    #[test]
    fn an_opened_card_asks_the_account_for_its_note_only_for_a_real_account() {
        let f = Fake::new(vec![Ok((
            200,
            json!({"note": "from the site", "updated_at": null}),
        ))]);
        let mut a = live(&f);
        card_with(&mut a, "bob", Some("u7"));
        said(&mut a);
        assert_eq!(calls(&f)[0].1, "/api/cli/user-notes/u7");
        assert_eq!(a.notes.text(Platform::Twitch, "bob"), "from the site");
        assert_eq!(
            a.card.as_ref().unwrap().note.as_deref(),
            Some("from the site")
        );
        // a name with no account: nothing asked
        card_with(&mut a, "ghost", None);
        assert_eq!(calls(&f).len(), 1);
    }
}
