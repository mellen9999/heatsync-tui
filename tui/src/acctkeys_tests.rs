//! the account keys the terminal read late: a ban asks first (`confirmBan`), a link shows its title
//! (`linkPreviewsEnabled`), an emote plays (`animateEmotes`), a card names pronouns (`hs_show_pronouns`), a 7tv
//! paint colours a name (`sevenTvPaints`), the emote list holds only what works here (`pickerRoomOnly`). each
//! is read from the account's answer, acts on the running app, and the file's own word stands against it.

use super::*;
use serde_json::json;

fn app() -> App {
    crate::special::tests::app()
}

fn cfg(text: &str) -> Config {
    crate::config::parse(text)
}

#[test]
fn each_key_comes_out_of_the_accounts_answer_as_the_terminals_switch() {
    let v = json!({"settings": {
        "confirmBan": false, "linkPreviewsEnabled": true, "animateEmotes": "never", "animatePaints": "never",
        "hs_show_pronouns": false, "sevenTvPaints": false, "pickerRoomOnly": true,
    }});
    let mut got = read(&v);
    got.sort();
    assert_eq!(
        got,
        vec![
            ("animate_emotes", 0),
            ("animate_paints", 0),
            ("confirm_ban", 0),
            ("link_previews", 1),
            ("picker_here", 1),
            ("pronouns", 0),
            ("seventv_paints", 0),
        ]
    );
    // hover plays (the terminal has no pointer to wait for); an unknown word or a wrong type says nothing
    assert_eq!(
        read(&json!({"settings": {"animateEmotes": "hover"}})),
        vec![("animate_emotes", 1)]
    );
    // a paint's motion has no hover word here: it says nothing
    assert!(read(&json!({"settings": {"animatePaints": "hover"}})).is_empty());
    assert_eq!(
        read(&json!({"settings": {"animatePaints": "always"}})),
        vec![("animate_paints", 1)]
    );
    assert_eq!(
        read(&json!({"settings": {"animateEmotes": "always"}})),
        vec![("animate_emotes", 1)]
    );
    assert!(read(
        &json!({"settings": {"animateEmotes": "sometimes", "confirmBan": "no", "sevenTvPaints": 0}})
    )
    .is_empty());
    for site in [
        "confirmBan",
        "linkPreviewsEnabled",
        "animateEmotes",
        "hs_show_pronouns",
        "sevenTvPaints",
        "pickerRoomOnly",
    ] {
        assert!(reads_site_key(site), "{site}");
    }
}

#[test]
fn the_accounts_word_moves_what_the_terminal_does() {
    let mut a = app();
    assert!(a.confirm_ban && !a.previews.on && a.show.pronouns && a.show.seventv && !a.show.here);
    apply(
        &mut a,
        vec![
            ("confirm_ban", 0),
            ("link_previews", 1),
            ("animate_emotes", 0),
            ("animate_paints", 0),
            ("pronouns", 0),
            ("seventv_paints", 0),
            ("picker_here", 1),
        ],
    );
    assert!(!a.confirm_ban, "a ban no longer asks first");
    assert!(a.previews.on, "a link shows its title");
    assert!(
        crate::emote::switch::still(),
        "emotes hold their first frame"
    );
    assert!(!a.show.pronouns && !a.show.seventv && a.show.here);
    assert!(crate::paintclock::off(), "paints hold their rest frame");
    apply(&mut a, vec![("animate_emotes", 1), ("animate_paints", 1)]);
    assert!(!crate::emote::switch::still());
    assert!(!crate::paintclock::off());
}

#[test]
fn a_word_in_the_file_stands_against_the_account_for_each() {
    let mut a = app();
    a.special.acct.pinned =
        cfg("confirm_ban=on\nlink_previews=off\npronouns=on\nseventv_paints=on\npicker_here=off\n")
            .pinned;
    assert_eq!(a.special.acct.pinned.len(), 5);
    apply(
        &mut a,
        vec![
            ("confirm_ban", 0),
            ("link_previews", 1),
            ("pronouns", 0),
            ("seventv_paints", 0),
            ("picker_here", 1),
        ],
    );
    assert!(a.confirm_ban && !a.previews.on && a.show.pronouns && a.show.seventv && !a.show.here);
}

#[test]
fn the_defaults_stay_and_a_local_choice_is_written_in_full() {
    // link previews start on (as the account's do) and a ban asks first, whatever the account's default is
    assert_eq!(
        (default_of("link_previews"), default_of("confirm_ban")),
        (1, 1)
    );
    let mut a = app();
    apply(&mut a, vec![("link_previews", 1), ("confirm_ban", 0)]);
    // the account's word is not written; turned back here, against the account, it is
    let mut c = cfg("");
    c.link_previews = true;
    c.confirm_ban = false;
    for_disk(&a.special.acct, &mut c);
    assert!(c.pinned.is_empty() && !crate::config::render(&c).contains("link_previews"));
    let mut c = cfg("");
    c.link_previews = false;
    c.confirm_ban = true;
    for_disk(&a.special.acct, &mut c);
    let text = crate::config::render(&c);
    assert!(
        text.contains("link_previews=off\n") && text.contains("confirm_ban=on\n"),
        "{text}"
    );
    // the new keys round-trip the file
    let c = cfg("pronouns=off\nseventv_paints=off\npicker_here=on\n");
    let text = crate::config::render(&c);
    assert!(
        text.contains("pronouns=off\n")
            && text.contains("seventv_paints=off\n")
            && text.contains("picker_here=on\n")
    );
    assert!(!crate::config::render(&cfg("")).contains("pronouns"));
}

#[test]
fn the_ban_reasons_text_is_a_list_one_a_line_kept_to_what_the_terminal_keeps() {
    assert_eq!(reasons_of("spam\n ads \r\nraid"), ["spam", "ads", "raid"]);
    assert_eq!(
        reasons_of("a\na\n\nb|c\nd"),
        ["a", "d"],
        "a repeat, a blank line and a | are left out"
    );
    assert!(reasons_of("").is_empty());
    let nine: String = (0..12).map(|i| format!("r{i}\n")).collect();
    assert_eq!(reasons_of(&nine).len(), 9);
}

#[test]
fn the_accounts_sub_flair_and_third_party_badge_switches_move_the_badge_pictures() {
    let v = json!({"settings": {"subFlair": false, "thirdPartyBadges": false}});
    let mut got = read(&v);
    got.sort();
    assert_eq!(got, vec![("sub_flair", 0), ("third_party_badges", 0)]);
    for site in ["subFlair", "thirdPartyBadges"] {
        assert!(reads_site_key(site), "{site}");
    }
    let mut a = app();
    assert!(a.badges.extra.flair_on() && a.badges.extra.third_on());
    apply(&mut a, got);
    assert!(!a.badges.extra.flair_on() && !a.badges.extra.third_on());
    apply(&mut a, vec![("sub_flair", 1), ("third_party_badges", 1)]);
    assert!(a.badges.extra.flair_on() && a.badges.extra.third_on());
    // a local word in the file stands against the account, as for the other switches
    let c = cfg("sub_flair=off\nthird_party_badges=off\n");
    assert!(!c.sub_flair && !c.third_party_badges);
    let text = crate::config::render(&c);
    assert!(text.contains("sub_flair=off\n") && text.contains("third_party_badges=off\n"));
    let on = crate::config::render(&cfg(""));
    assert!(!on.contains("sub_flair") && !on.contains("third_party_badges"));
}
