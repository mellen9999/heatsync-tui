//! per-emote blocks from the keyboard: `/blockemote <emote>`, `/unblockemote <emote>`,
//! `/blockedemotes`, and `b` in the message cursor. hides the EXACT emote (keyed by
//! its identity, see core's blockid module), never the name. kept in the config; when
//! logged in the account is told too, so the extension and chatterino agree.

use crate::app::App;
use crate::hsauth::{self, Outcome};
use crate::{config, save_state};
use heatsync_core::block;
use heatsync_core::emote::{emotes_in, Emote, EmoteSet};
use heatsync_core::i18n::{tr, trf};
use heatsync_core::notice::{self, Id, Op};
use unicode_width::UnicodeWidthStr;

/// the emote this name means in the focused tab (its channel set + globals).
fn resolve(app: &App, name: &str) -> Option<Emote> {
    app.emotes.get(app.focus)?.get(name).cloned()
}

/// what the account made of a block change, as the words and the changes to take back. every
/// key is told in turn; the first the account refuses stops it, and that key and the ones
/// after it are what goes back (the ones before it did take). an unblock of one the account
/// never had is an unblock that worked. blocking: callers keep it off the UI thread.
fn settle(
    client: &hsauth::Client,
    keys: Vec<(String, String)>,
    on: bool,
    name: &str,
) -> hsauth::Said {
    let op = if on { Op::Block } else { Op::Unblock };
    for (i, (key, _)) in keys.iter().enumerate() {
        let Err(r) = client.set_emote_block(key, on) else {
            continue;
        };
        let id = notice::says(op, r.status);
        if matches!(id, Id::UnblockOk) {
            continue;
        }
        let text = if r.own {
            r.words
        } else {
            notice::line(id, name)
        };
        let undo = hsauth::Undo {
            was_block: on,
            keys: keys[i..].to_vec(),
        };
        return (Outcome { ok: false, text }, r.dead_login, Some(undo));
    }
    let id = if on { Id::BlockOk } else { Id::UnblockOk };
    (
        Outcome {
            ok: true,
            text: notice::line(id, name),
        },
        false,
        None,
    )
}

/// a block change made here and filed with the account. logged in, the account answers on its own
/// thread and what it says (the same line every app says) comes back as the tab's note, taking
/// the change back when it refused: nothing is said until it has answered. logged out there is
/// no account to ask: it is done, and said so at once. the line to show now, if any.
fn file(app: &mut App, keys: Vec<(String, String)>, on: bool, name: &str) -> Option<String> {
    if let (Some(client), Some(ch)) = (app.hs.clone(), app.channels.get(app.focus)) {
        let name = name.to_string();
        hsauth::spawn_emote(
            &client.clone(),
            app.hs_tx.clone(),
            ch.platform,
            ch.name.clone(),
            move || settle(&client, keys, on, &name),
        );
        return None;
    }
    let id = if on { Id::BlockOk } else { Id::UnblockOk };
    let text = notice::line(id, name);
    if let Some(ch) = app.channels.get_mut(app.focus) {
        ch.system(crate::feed::note_row(ch.platform, &text));
    }
    Some(text)
}

/// the account refused a block change: put it back the way it was.
pub(crate) fn undo(app: &App, u: hsauth::Undo) {
    for (key, name) in &u.keys {
        if u.was_block {
            block::unblock_key(key);
        } else {
            block::restore(key, name);
        }
    }
    save_state(app);
}

/// block this exact emote; the words to show now.
fn block_one(app: &mut App, e: &Emote) -> Option<String> {
    let Some(key) = block::key(e) else {
        return Some(trf("input.blocks_too_long", &[("name", &e.name)]));
    };
    if !block::block(e) {
        return Some(trf("input.blocks_already", &[("name", &e.name)]));
    }
    save_state(app);
    file(app, vec![(key, e.name.clone())], true, &e.name)
}

/// block this emote (the emote menu's `b`); the words to show now.
pub(crate) fn block_emote(app: &mut App, e: &Emote) -> Option<String> {
    block_one(app, e)
}

/// `/blockemote <emote>`
pub(crate) fn block_cmd(app: &mut App, name: &str) {
    app.status = match resolve(app, name) {
        Some(e) => block_one(app, &e),
        None => Some(trf("input.blocks_no_emote", &[("name", name)])),
    };
}

/// `/unblockemote <emote>` — by the name it was blocked under, else by what the name
/// means in this tab now.
pub(crate) fn unblock_cmd(app: &mut App, name: &str) {
    let mut keys = block::keys_named(name);
    if keys.is_empty() {
        keys.extend(
            resolve(app, name)
                .map(|e| block::held(&e))
                .unwrap_or_default(),
        );
    }
    if keys.is_empty() {
        app.status = Some(trf("input.blocks_not_blocked", &[("name", name)]));
        return;
    }
    // each key with the name it was filed under, to put back if the account says no
    let filed: Vec<(String, String)> = keys
        .into_iter()
        .filter_map(|k| block::unblock_key(&k).map(|n| (k, n)))
        .collect();
    save_state(app);
    app.status = file(app, filed, false, name);
}

/// `/blockedemotes`
pub(crate) fn list_cmd(app: &mut App) {
    app.status = Some(summary(&block::list()));
}

pub(crate) fn summary(list: &[(String, String)]) -> String {
    if list.is_empty() {
        return tr("input.blocks_none").into();
    }
    let names: Vec<String> = list
        .iter()
        .map(|(k, n)| {
            if n.is_empty() {
                format!("({})", block::describe(k))
            } else {
                n.clone()
            }
        })
        .collect();
    let mut out = trf("input.blocks_list_head", &[("n", &list.len().to_string())]);
    out.push(' ');
    for (i, n) in names.iter().enumerate() {
        if out.width() + n.width() > 70 {
            out.push_str(&format!("… +{}", names.len() - i));
            return out;
        }
        if i > 0 {
            out.push_str(", ");
        }
        out.push_str(n);
    }
    out
}

/// `b` on a message in cursor mode: block the first emote on it that isn't
/// blocked yet (press again for the next one).
pub(crate) fn cursor_block(app: &mut App, text: &str, refs: &EmoteSet) {
    let Some(set) = app.emotes.get(app.focus) else {
        return;
    };
    let pick = emotes_in(text, set, refs)
        .into_iter()
        .find(|e| !block::is_blocked(e));
    app.status = match pick {
        Some(e) => block_one(app, &e),
        None => Some(tr("input.blocks_none_left").into()),
    };
}

/// at startup, when logged in: fold the account's blocks into the local set and
/// keep them. offline or logged out, the saved set still applies.
pub(crate) fn pull(app: &App) {
    let Some(client) = app.hs.clone() else { return };
    std::thread::spawn(move || {
        if let Ok(keys) = client.emote_blocks() {
            if block::merge_keys(keys) > 0 {
                config::save_blocks(&block::list());
            }
        }
    });
}

/// `emote:blocked` from another device: the account's list is read again and folded in, once per gap.
pub(crate) fn pushed(app: &mut App) {
    if crate::special::refetch_due(&mut app.special.blocks_at) {
        pull(app);
    }
}

/// `emote:unblocked` from another device: that block is dropped here too, and kept so.
pub(crate) fn unblocked(key: &str) {
    if block::drop_key(key) {
        config::save_blocks(&block::list());
    }
}

/// `emote:blocks-cleared` from another device: the blocks only the account held go; the ones made on
/// this device stay.
pub(crate) fn cleared() {
    if block::drop_account_only() > 0 {
        config::save_blocks(&block::list());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hsauth::testkit::{client, Fake};
    use heatsync_core::emote::EmoteSet;
    use serde_json::{json, Value};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    // the block store is process-wide and tests run side by side: every test blocks an emote
    // (and a name) nobody else does.
    fn emote(name: &str, tag: &str) -> Emote {
        Emote {
            name: name.into(),
            url: format!("https://cdn.7tv.app/emote/{tag}/2x.webp"),
            provider: "7tv".into(),
            id: tag.into(),
            animated: false,
            zero_width: false,
            global: false,
            kind: Default::default(),
            season: None,
            pop: 0,
            real: None,
        }
    }

    /// an app (no network, no config on disk) whose first tab knows `e`, logged in through `f`
    /// or, with none, logged out.
    fn app_with(e: &Emote, f: Option<&Arc<Fake>>) -> App {
        let mut app = crate::special::tests::app();
        app.emotes[0] = EmoteSet::from_list([e.clone()]).into();
        app.hs = f.map(client);
        app
    }

    /// let the account's answer come back and be shown, as the main loop does: a row in the tab.
    fn answered(app: &mut App) -> String {
        let t = Instant::now();
        while notes(app).is_empty() {
            crate::feed::drain_hs(app);
            assert!(
                t.elapsed() < Duration::from_secs(5),
                "the account never answered"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(
            app.status, None,
            "the row is the word: nothing by the box too"
        );
        notes(app).pop().unwrap()
    }

    /// the words the tab's own scrollback carries (the note rows), oldest first.
    fn notes(app: &App) -> Vec<String> {
        app.channels[0]
            .messages
            .iter()
            .filter_map(|m| m.note.as_ref().map(|n| n.what.clone()))
            .collect()
    }

    fn held(e: &Emote) -> bool {
        block::is_blocked(e)
    }

    #[test]
    fn summary_names_them_and_truncates() {
        assert!(summary(&[]).starts_with("nothing blocked"));
        let two = vec![("k1".into(), "Kappa".into()), ("k2".into(), String::new())];
        let s = summary(&two);
        assert!(s.starts_with("blocked 2: Kappa, ("), "{s}");
        let many: Vec<_> = (0..40)
            .map(|i| (format!("k{i}"), format!("Emote{i}")))
            .collect();
        let s = summary(&many);
        assert!(s.chars().count() < 90 && s.contains("… +"), "{s}");
    }

    #[test]
    fn a_block_says_nothing_until_the_account_answers_then_says_blocked() {
        let e = emote("BlkOkA", "blkoka000001");
        let f = Fake::new(vec![Ok((200, json!({"success": true})))]);
        let mut app = app_with(&e, Some(&f));
        block_cmd(&mut app, "BlkOkA");
        assert!(held(&e), "blocked here at once");
        assert_eq!(app.status, None, "no word before the account has answered");
        assert_eq!(answered(&mut app), "blocked BlkOkA");
        assert!(held(&e));
        assert_eq!(
            notes(&app),
            vec!["blocked BlkOkA".to_string()],
            "the tab says it too"
        );
    }

    #[test]
    fn a_block_the_account_refuses_is_taken_back_and_says_so() {
        let e = emote("BlkNoB", "blknob000002");
        let f = Fake::new(vec![Ok((500, json!({"error": "boom"})))]);
        let mut app = app_with(&e, Some(&f));
        block_cmd(&mut app, "BlkNoB");
        assert!(held(&e));
        assert_eq!(answered(&mut app), "couldn't block BlkNoB — try again");
        assert!(!held(&e), "the refused block comes off again");
        assert_eq!(
            notes(&app),
            vec!["couldn't block BlkNoB — try again".to_string()]
        );
    }

    #[test]
    fn a_block_nothing_answered_is_taken_back_too() {
        let e = emote("BlkNoC", "blknoc000003");
        let f = Fake::new(vec![Err("offline".into())]);
        let mut app = app_with(&e, Some(&f));
        block_cmd(&mut app, "BlkNoC");
        assert_eq!(answered(&mut app), "couldn't block BlkNoC — try again");
        assert!(!held(&e));
    }

    #[test]
    fn an_unblock_the_account_never_had_is_an_unblock_that_worked() {
        let e = emote("UnbGone", "unbgone00004");
        assert!(block::block(&e));
        let f = Fake::new(vec![Ok((404, json!({"error": "Block not found"})))]);
        let mut app = app_with(&e, Some(&f));
        unblock_cmd(&mut app, "UnbGone");
        assert!(!held(&e));
        assert_eq!(app.status, None);
        assert_eq!(answered(&mut app), "unblocked UnbGone");
        assert!(!held(&e));
    }

    #[test]
    fn an_unblock_the_account_refuses_goes_back_on_under_its_own_name() {
        let e = emote("UnbKept", "unbkept00005");
        assert!(block::block(&e));
        let f = Fake::new(vec![Ok((500, json!({"error": "boom"})))]);
        let mut app = app_with(&e, Some(&f));
        unblock_cmd(&mut app, "UnbKept");
        assert!(!held(&e), "off here at once");
        assert_eq!(answered(&mut app), "couldn't unblock UnbKept — try again");
        assert!(held(&e), "back on: the account still has it blocked");
        let key = block::key(&e).unwrap();
        assert!(
            block::list().contains(&(key, "UnbKept".to_string())),
            "back under the name it was filed under"
        );
    }

    #[test]
    fn logged_out_a_block_is_done_and_said_at_once() {
        let e = emote("OutBlk", "outblk000006");
        let mut app = app_with(&e, None);
        block_cmd(&mut app, "OutBlk");
        assert!(held(&e));
        assert_eq!(app.status.as_deref(), Some("blocked OutBlk"));
        unblock_cmd(&mut app, "OutBlk");
        assert!(!held(&e));
        assert_eq!(app.status.as_deref(), Some("unblocked OutBlk"));
        assert_eq!(
            notes(&app),
            vec!["blocked OutBlk".to_string(), "unblocked OutBlk".to_string()],
            "the tab says what the status line says"
        );
    }

    #[test]
    fn b_on_a_message_says_the_same_words() {
        let e = emote("CurBlk", "curblk000007");
        let f = Fake::new(vec![Ok((200, json!({"success": true})))]);
        let mut app = app_with(&e, Some(&f));
        cursor_block(&mut app, "hi CurBlk", EmoteSet::none());
        assert!(held(&e));
        assert_eq!(app.status, None);
        assert_eq!(answered(&mut app), "blocked CurBlk");
    }

    #[test]
    fn one_unblock_is_one_line_however_many_keys_it_held() {
        // the same name filed under two keys: both told, one word back
        assert!(block::restore("twinkeyaaaa08", "TwinOne"));
        assert!(block::restore("twinkeybbbb08", "TwinOne"));
        let f = Fake::new(vec![Ok((200, json!({}))), Ok((200, json!({})))]);
        let e = emote("Unrelated", "unrelated0008");
        let mut app = app_with(&e, Some(&f));
        unblock_cmd(&mut app, "TwinOne");
        assert_eq!(answered(&mut app), "unblocked TwinOne");
        std::thread::sleep(Duration::from_millis(20));
        crate::feed::drain_hs(&mut app);
        assert_eq!(notes(&app), vec!["unblocked TwinOne".to_string()]);
        assert_eq!(
            f.seen.lock().unwrap().len(),
            2,
            "each key told to the account"
        );
    }

    #[test]
    fn a_refusal_part_way_puts_back_only_what_did_not_take() {
        let keys = vec![
            ("mid_ok_key_a".to_string(), "MidName".to_string()),
            ("mid_no_key_b".to_string(), "MidName".to_string()),
            ("mid_no_key_c".to_string(), "MidName".to_string()),
        ];
        let f = Fake::new(vec![Ok((200, json!({}))), Ok((500, json!({"error": "x"})))]);
        let (o, dead, undo) = settle(&client(&f), keys, false, "MidName");
        assert!(!o.ok);
        assert_eq!(o.text, "couldn't unblock MidName — try again");
        assert!(!dead);
        let u = undo.expect("something to put back");
        assert!(!u.was_block);
        let put: Vec<&str> = u.keys.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(put, ["mid_no_key_b", "mid_no_key_c"]);
        assert_eq!(
            f.seen.lock().unwrap().len(),
            2,
            "stops at the first refusal"
        );
    }

    #[test]
    fn a_refusal_names_a_dead_login_and_a_missing_permission_in_words_of_its_own() {
        let k = || vec![("dead_key_aaaa".to_string(), "Dead".to_string())];
        let f = Fake::new(vec![Ok((401, json!({"error_code": "cli_token_invalid"})))]);
        let (o, dead, undo) = settle(&client(&f), k(), true, "Dead");
        assert_eq!(
            o.text, "couldn't block Dead — try again",
            "401 on a block is block.failed"
        );
        assert!(
            dead,
            "and the saved login is called dead, whatever the words say"
        );
        assert!(undo.is_some_and(|u| u.was_block));

        let scope: Value = json!({"error_code": "scope_missing"});
        let f = Fake::new(vec![Ok((403, scope))]);
        let (o, dead, undo) = settle(&client(&f), k(), true, "Dead");
        assert_eq!(
            o.text,
            tr("inventory.no_scope"),
            "what to do about it, not a bare failure"
        );
        assert!(!dead && undo.is_some());
    }

    #[test]
    fn an_answer_that_took_every_key_has_nothing_to_put_back() {
        let k = vec![("fine_key_aaaa".to_string(), "Fine".to_string())];
        let f = Fake::new(vec![Ok((200, json!({})))]);
        let (o, dead, undo) = settle(&client(&f), k, true, "Fine");
        assert!(o.ok && !dead && undo.is_none());
        assert_eq!(o.text, "blocked Fine");
    }

    // an emote blocked on another device is folded into the local list, read once per gap; what was blocked
    // here stays, and no login reads nothing
    #[test]
    fn an_emote_blocked_elsewhere_joins_the_local_list_once_per_gap() {
        let key = "live-block-key-aaaa-zq91";
        let f = Fake::new(vec![
            Ok((200, json!({"blocked_emotes": [{"hash": key}]}))),
            Ok((200, json!({"blocked_emotes": []}))),
        ]);
        let mut a = crate::special::tests::app();
        a.hs = Some(client(&f));
        assert!(!block::list().iter().any(|(k, _)| k == key));
        pushed(&mut a);
        let t = Instant::now();
        while !block::list().iter().any(|(k, _)| k == key) {
            assert!(
                t.elapsed() < Duration::from_secs(5),
                "the account's block never came in"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
        // a burst inside the gap is one read, not many
        for _ in 0..5 {
            pushed(&mut a);
        }
        std::thread::sleep(Duration::from_millis(60));
        assert_eq!(f.seen.lock().unwrap().len(), 1);
        // no login: nothing asked
        a.hs = None;
        a.special.blocks_at = None;
        pushed(&mut a);
        std::thread::sleep(Duration::from_millis(30));
        assert_eq!(f.seen.lock().unwrap().len(), 1);
        block::unblock_key(key);
    }
}
