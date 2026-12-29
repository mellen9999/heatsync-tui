//! a switch changed here reaches the account (`PUT /api/cli/settings`, `{ patches: { <key>: <value> } }`), for
//! the keys the account carries and a terminal login may change (`acctset::MAP`, the stream-event and inline
//! maps). a login is needed: without one the change stays on this machine and nothing is said. the writes go
//! out one at a time in the order they were made, so a quick on-off-on lands as on. a write the account does
//! not take says so in plain words and the value stays what it was set to here (it is this machine's call,
//! as the settings screen's `(local)` mark says).

use crate::acctset::{self, Pick};
use crate::app::App;
use crate::hsauth::Client;
use crate::mutesync::Msg;
use heatsync_core::i18n::tr;
use serde_json::{json, Value};
use std::sync::mpsc::{channel, Sender};
use std::sync::OnceLock;

/// the account's key and value for `key` set to `pick`, or none when the account does not carry the key or a
/// terminal may not change it there. a switch inside one of the account's maps (the stream events, the inline
/// rows) is sent as a map of just that switch: the account lays it over the one it holds.
pub(crate) fn patch(key: &str, pick: Pick) -> Option<(&'static str, Value)> {
    let on = pick > 0;
    if let Some(sw) = heatsync_core::events::Switch::of_key(key) {
        return match sw.inline_option() {
            Some(o) => Some((acctset::INLINE, json!({ o: on }))),
            None => sw.option().map(|o| (acctset::EVENTS, json!({ o: on }))),
        };
    }
    if let Some((_, o)) = crate::inline::KEYS.iter().find(|(k, _)| *k == key) {
        // the account's map has no `dm`: that switch is this machine's own
        if *o == "dm" {
            return None;
        }
        return Some((acctset::INLINE, json!({ *o: on })));
    }
    Some((
        acctset::writable_site_key(key)?,
        acctset::account_value(key, pick),
    ))
}

/// `key` was set to the word `word` on the settings screen: send it up when the account carries it and a
/// heatsync login is here.
pub(crate) fn push(app: &App, key: &str, word: &str) {
    let Some(client) = crate::talk::client(app) else {
        return;
    };
    let Some((site, value)) = acctset::pick_of(key, word).and_then(|p| patch(key, p)) else {
        return;
    };
    send(app, client, site, value);
}

/// one key of the account set to `value`.
pub(crate) fn send(app: &App, client: Client, site: &str, value: Value) {
    send_said(app, client, site, value, "settings.not_synced");
}

/// [`send`], with the words (a locale key) that open the line said when the account does not take it: for a
/// value that has no copy on this machine to fall back to, where "kept on this device" would be untrue.
pub(crate) fn send_said(
    app: &App,
    client: Client,
    site: &str,
    value: Value,
    refused: &'static str,
) {
    let body = json!({ "patches": { site: value } });
    let _ = queue().send((client, body, app.sync.0.clone(), refused));
}

/// one write to the account, filed by the one worker in the order it was made.
type Job = (Client, Value, Sender<Msg>, &'static str);

fn queue() -> &'static Sender<Job> {
    static Q: OnceLock<Sender<Job>> = OnceLock::new();
    Q.get_or_init(|| {
        let (tx, rx) = channel::<Job>();
        std::thread::spawn(move || {
            while let Ok((client, body, out, refused)) = rx.recv() {
                // one write that blows up must not stop the ones behind it
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    file(&client, &body, &out, refused)
                }));
            }
        });
        tx
    })
}

/// file one write, and say so when the account did not take it. the value set here stays: it is this
/// machine's call, and the settings screen marks it `(local)`.
fn file(client: &Client, body: &Value, out: &Sender<Msg>, refused: &str) {
    let Err(why) = client.put_settings(body) else {
        return;
    };
    // a dead login's words stand alone, as every caller reads them
    if crate::hsauth::is_logged_out(&why) {
        client.forget();
        let _ = out.send(Msg::LoggedOut);
        let _ = out.send(Msg::Said(why));
        return;
    }
    let _ = out.send(Msg::Said(format!("{} — {why}", tr(refused))));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Feed;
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

    /// wait until the worker has made `calls` calls (and, when `says`, told the app something), then take in
    /// what it said.
    fn settle(a: &mut App, f: &Arc<Fake>, calls: usize, says: bool) {
        let end = Instant::now() + Duration::from_secs(3);
        while Instant::now() < end {
            crate::mutesync::drain(a);
            if f.seen.lock().unwrap().len() >= calls && (!says || a.status.is_some()) {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        std::thread::sleep(Duration::from_millis(30));
        crate::mutesync::drain(a);
    }

    fn sent(f: &Arc<Fake>) -> Vec<(String, String, Option<Value>)> {
        f.seen
            .lock()
            .unwrap()
            .iter()
            .map(|s| (s.0.clone(), s.1.replace("https://h.test", ""), s.3.clone()))
            .collect()
    }

    #[test]
    fn the_patch_is_the_accounts_key_and_value_for_each_kind_of_switch() {
        assert_eq!(patch("zebra", 1), Some(("alternatingLines", json!(true))));
        assert_eq!(patch("zebra", 0), Some(("alternatingLines", json!(false))));
        assert_eq!(
            patch("timestamps", 1),
            Some(("chatTimestamps", json!(true)))
        );
        assert_eq!(
            patch("timestamp_format", 1),
            Some(("timestampFormat", json!("12h")))
        );
        assert_eq!(patch("tab_counter", 2), Some(("tabCounter", json!("heat"))));
        assert_eq!(
            patch("colon_list", 2),
            Some(("colonListOrder", json!("emojiOnly")))
        );
        assert_eq!(patch("badges", 1), Some(("textBadges", json!(true))));
        assert_eq!(
            patch("event_raid", 0),
            Some(("hermesEvents", json!({"raid": false})))
        );
        assert_eq!(
            patch("inline_re", 1),
            Some(("inlineNotifs", json!({"re": true})))
        );
        assert_eq!(patch("inline_dm", 1), None);
        assert_eq!(
            patch("animate_emotes", 0),
            Some(("animateEmotes", json!("never")))
        );
        assert_eq!(
            patch("animate_emotes", 1),
            Some(("animateEmotes", json!("always")))
        );
        assert_eq!(
            patch("animate_paints", 0),
            Some(("animatePaints", json!("never")))
        );
        assert_eq!(
            patch("animate_paints", 1),
            Some(("animatePaints", json!("always")))
        );
        assert_eq!(
            patch("picker_here", 1),
            Some(("pickerRoomOnly", json!(true)))
        );
        // the tab bar's side is the extension's own layout: the account refuses it from a terminal
        assert_eq!(patch("tab_pos", 1), None);
        // the spike row is the inline map's `moment`; a setting the account has no key for is none
        assert_eq!(
            patch("event_spike", 0),
            Some(("inlineNotifs", json!({ "moment": false })))
        );
        assert_eq!(patch("timestamp_seconds", 1), None);
    }

    #[test]
    fn a_switch_set_with_a_login_goes_to_the_account_in_the_order_it_was_made() {
        let f = Fake::new(vec![
            Ok((200, json!({"ok": true}))),
            Ok((200, json!({"ok": true}))),
        ]);
        let mut a = live(&f);
        push(&a, "zebra", "on");
        push(&a, "zebra", "off");
        settle(&mut a, &f, 2, false);
        let c = sent(&f);
        assert_eq!(c.len(), 2);
        assert_eq!(
            (c[0].0.as_str(), c[0].1.as_str()),
            ("PUT", "/api/cli/settings")
        );
        assert_eq!(c[0].2, Some(json!({"patches": {"alternatingLines": true}})));
        assert_eq!(
            c[1].2,
            Some(json!({"patches": {"alternatingLines": false}}))
        );
        assert_eq!(a.status, None, "a write that worked says nothing");
    }

    #[test]
    fn signed_out_it_stays_local_and_says_nothing() {
        let a = crate::special::tests::app();
        assert!(a.hs.is_none());
        push(&a, "zebra", "on");
        assert!(a.hs.is_none());
        assert_eq!(a.status, None);
        // a demo never calls out even with a login
        let f = Fake::new(vec![]);
        let mut d = crate::special::tests::app();
        d.hs = Some(client(&f));
        push(&d, "zebra", "on");
        assert!(sent(&f).is_empty());
    }

    #[test]
    fn a_key_the_account_does_not_take_sends_nothing() {
        let f = Fake::new(vec![]);
        let a = live(&f);
        push(&a, "tab_pos", "left");
        push(&a, "timestamp_seconds", "on");
        push(&a, "zebra", "maybe");
        assert!(sent(&f).is_empty());
    }

    #[test]
    fn a_refused_write_says_so_in_plain_words_and_the_value_here_stays() {
        let f = Fake::new(vec![Ok((
            429,
            json!({"error": "slow down", "error_code": "rate_limited"}),
        ))]);
        let mut a = live(&f);
        a.zebra = true;
        push(&a, "zebra", "on");
        settle(&mut a, &f, 1, true);
        let said = a.status.clone().unwrap_or_default();
        assert!(said.contains("your account"), "{said}");
        assert!(a.zebra, "the local value stays");
        // no answer at all is the same
        let f = Fake::new(vec![Err("no connection".into())]);
        let mut b = live(&f);
        push(&b, "hide_bots", "on");
        settle(&mut b, &f, 1, true);
        assert!(b
            .status
            .clone()
            .unwrap_or_default()
            .contains("your account"));
    }
}
