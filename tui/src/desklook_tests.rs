//! what the terminal copies of the desktop app's look: the mark of each chat before the name of a message sent
//! to several chats, the plus mark among the badges before the name, and bold names (the sender's, and a name
//! inside the words). a chatter's first line wears no yellow edge: that is firstseen_tests.

use crate::layout::{layout_message, EmoteMode, Look, Marks, RowPlan};
use crate::paints::UserLook;
use crate::palette;
use heatsync_core::emote::EmoteSet;
use heatsync_core::plustenure::MONTH_SECS;
use heatsync_core::{Badge, BadgeKind, Message, Platform};
use ratatui::style::{Color, Modifier};

fn msg(text: &str) -> Message {
    Message {
        platform: Platform::Twitch,
        user: "bob".into(),
        text: text.into(),
        color: None,
        badges: Vec::new(),
        id: None,
        gone: None,
        reply_to: None,
        note: None,
        extra: Default::default(),
        emotes: None,
        tags: Vec::new(),
        heat: 0.0,
        uid: None,
    }
}

fn lay(m: &Message, look: &Look, w: u16) -> Vec<RowPlan> {
    layout_message(m, &EmoteSet::new(), EmoteMode::Text, w, look)
}

fn text(r: &RowPlan) -> String {
    r.line.spans.iter().map(|s| s.content.as_ref()).collect()
}

/// one message sent to twitch and kick at once: a row folded from two legs.
fn sent(mut m: Message) -> Message {
    m.extra.sent = Some(heatsync_core::sendfold::Sent {
        legs: vec![Platform::Twitch, Platform::Kick],
        ..Default::default()
    });
    m
}

fn member() -> UserLook {
    UserLook {
        plus: Some(i64::try_from(crate::clock::now_secs()).unwrap() - MONTH_SECS - 60),
        ..Default::default()
    }
}

#[test]
fn a_message_sent_to_two_chats_wears_the_mark_of_each_on_any_tab() {
    let m = sent(msg("hi"));
    for merged in [false, true] {
        let look = Look {
            tag_platform: merged,
            ..Look::default()
        };
        let rows = lay(&m, &look, 40);
        assert_eq!(text(&rows[0]), "[T][K] bob: hi", "merged={merged}");
        let spans = &rows[0].line.spans;
        assert_eq!(spans[0].content, "[T]");
        assert_eq!(spans[0].style, palette::platform(Platform::Twitch));
        assert_eq!(spans[1].content, "[K] ");
        assert_eq!(spans[1].style, palette::platform(Platform::Kick));
    }
}

#[test]
fn a_line_that_did_not_go_through_heatsync_keeps_the_platform_tag_in_a_merged_tab_only() {
    let m = msg("hi");
    let plain = Look::default();
    assert_eq!(text(&lay(&m, &plain, 40)[0]), "bob: hi");
    let merged = Look {
        tag_platform: true,
        ..Look::default()
    };
    let rows = lay(&m, &merged, 40);
    assert_eq!(text(&rows[0]), "[T] bob: hi");
    assert_eq!(
        rows[0].line.spans[0].style,
        palette::platform(Platform::Twitch)
    );
}

#[test]
fn the_marks_hide_with_the_platform_marks_off_and_never_mark_the_apps_own_words() {
    let off = Look {
        marks: Marks {
            platform: false,
            ..Marks::default()
        },
        ..Look::default()
    };
    assert_eq!(text(&lay(&sent(msg("hi")), &off, 40)[0]), "bob: hi");
    // the platform letter is what the switch hides
    let merged_off = Look {
        tag_platform: true,
        ..off
    };
    assert_eq!(text(&lay(&msg("hi"), &merged_off, 40)[0]), "bob: hi");
    let mut own = sent(msg("hi"));
    own.extra.local = true;
    assert_eq!(text(&lay(&own, &Look::default(), 40)[0]), "bob: hi");
}

#[test]
fn a_wrapped_row_of_a_tagged_line_hangs_under_the_words_after_the_marks() {
    let m = sent(msg("one two three four five six seven eight nine ten"));
    let rows = lay(&m, &Look::default(), 24);
    assert!(rows.len() > 1);
    assert!(text(&rows[1]).starts_with("    "), "{:?}", text(&rows[1]));
}

#[test]
fn the_plus_mark_stands_before_the_name_after_the_role_badges_not_after_the_name() {
    let user = member();
    let look = Look {
        user: Some(&user),
        ..Look::default()
    };
    // no badges: the mark is the first thing after the tag
    assert_eq!(text(&lay(&msg("hi"), &look, 40)[0]), "H bob: hi");
    assert_eq!(
        text(&lay(&sent(msg("hi")), &look, 40)[0]),
        "[T][K] H bob: hi"
    );
    // a role badge first, then the mark, then the name
    let mut m = msg("hi");
    m.badges = vec![Badge::new(BadgeKind::Moderator)];
    let t = text(&lay(&m, &look, 40)[0]);
    let (mark, name) = (t.find("H ").expect("mark"), t.find("bob").expect("name"));
    assert!(
        t.starts_with(&Badge::new(BadgeKind::Moderator).glyph().to_string()) && mark < name,
        "{t:?}"
    );
    assert!(t.ends_with("bob: hi"), "{t:?}");
}

#[test]
fn a_picked_heatsync_badge_stays_after_the_name_and_a_member_wears_the_mark_instead() {
    let picked = UserLook {
        badge: heatsync_core::hsbadge::by_id("ember"),
        ..Default::default()
    };
    let look = Look {
        user: Some(&picked),
        ..Look::default()
    };
    let t = text(&lay(&msg("hi"), &look, 40)[0]);
    assert!(t.starts_with("bob "), "after the name: {t:?}");
    let mut both = member();
    both.badge = picked.badge;
    let look = Look {
        user: Some(&both),
        ..Look::default()
    };
    assert_eq!(text(&lay(&msg("hi"), &look, 40)[0]), "H bob: hi");
}

#[test]
fn a_name_inside_the_words_is_bold_in_its_colour_and_the_senders_name_is_bold() {
    let tag = |_: Platform, name: &str, _: bool| (name == "amy").then_some(Color::Green);
    let look = Look {
        tagged: Some(&tag),
        ..Look::default()
    };
    let rows = lay(&msg("hi @amy ok"), &look, 40);
    let amy = rows[0]
        .line
        .spans
        .iter()
        .find(|s| s.content.contains("amy"))
        .unwrap_or_else(|| panic!("{:?}", rows[0].line.spans));
    assert_eq!(amy.style.fg, Some(Color::Green));
    assert!(amy.style.add_modifier.contains(Modifier::BOLD));
    let name = rows[0]
        .line
        .spans
        .iter()
        .find(|s| s.content == "bob")
        .expect("name");
    assert!(name.style.add_modifier.contains(Modifier::BOLD));
    let words = rows[0]
        .line
        .spans
        .iter()
        .find(|s| s.content.contains("hi"))
        .unwrap();
    assert!(
        !words.style.add_modifier.contains(Modifier::BOLD),
        "the words stay plain"
    );
}

#[test]
fn a_reply_leaves_out_the_leading_name_its_dim_row_already_says() {
    let mut m = msg("@deadlockb compare it with other ai decks");
    m.user = "ennortix".into();
    m.reply_to = Some("DeadlockB".into());
    m.extra.reply_text = "i had opus trying to help me build magic decks".into();
    let rows = lay(&m, &Look::default(), 80);
    assert_eq!(rows.len(), 2);
    assert!(
        text(&rows[0]).starts_with("↪ @DeadlockB:"),
        "{:?}",
        text(&rows[0])
    );
    assert_eq!(text(&rows[1]), "ennortix: compare it with other ai decks");
    // the message itself is untouched: copy, search and sending read all of it
    assert_eq!(m.text, "@deadlockb compare it with other ai decks");
}

#[test]
fn only_the_name_answered_goes_and_never_a_line_that_would_be_left_empty() {
    let say = |text: &str, to: Option<&str>| {
        let mut m = msg(text);
        m.reply_to = to.map(str::to_string);
        let rows = lay(&m, &Look::default(), 80);
        text_of(&rows)
    };
    fn text_of(rows: &[RowPlan]) -> String {
        rows.iter().map(text).collect::<Vec<_>>().join("|")
    }
    // another @name stays; so does one in the middle; and a longer name that only starts the same
    assert!(say("@amy hi", Some("bob")).ends_with("bob: @amy hi"));
    assert!(say("hey @bob", Some("bob")).ends_with("bob: hey @bob"));
    assert!(say("@bobby hi", Some("bob")).ends_with("bob: @bobby hi"));
    // two names: the first (the one answered) goes, the second stays
    assert!(say("@bob @amy hi", Some("bob")).ends_with("bob: @amy hi"));
    // not a reply: nothing is cut
    assert_eq!(say("@bob hi", None), "bob: @bob hi");
    // only the name: kept, the line is not left empty
    assert!(say("@bob", Some("bob")).ends_with("bob: @bob"));
}

/// the columns of each badge letter and the plus mark `H`, left to right, measured in cells (a letter is one
/// cell, so the gap between two is the columns between them)
fn badge_cols(row: &str, marks: &[char]) -> Vec<usize> {
    row.chars()
        .enumerate()
        .filter(|(_, c)| marks.contains(c))
        .map(|(i, _)| i)
        .collect()
}

#[test]
fn the_plus_mark_leaves_the_gap_the_role_badges_leave_each_other() {
    let user = member();
    let look = Look {
        user: Some(&user),
        ..Look::default()
    };
    let mut m = msg("hi");
    m.badges = vec![Badge::new(BadgeKind::Moderator), Badge::new(BadgeKind::Vip)];
    let t = text(&lay(&m, &look, 40)[0]);
    let letters = [
        Badge::new(BadgeKind::Moderator).glyph(),
        Badge::new(BadgeKind::Vip).glyph(),
        'H',
    ];
    let cols = badge_cols(&t, &letters);
    assert_eq!(cols.len(), 3, "{t:?}");
    let between: Vec<usize> = cols.windows(2).map(|w| w[1] - w[0] - 1).collect();
    assert_eq!(
        between[0], between[1],
        "gap between the two role badges {} cells, into the plus mark {}: {t:?}",
        between[0], between[1]
    );
}

#[test]
fn a_row_two_platforms_told_wears_a_mark_each_in_one_order_on_any_tab() {
    for first in [Platform::Kick, Platform::Twitch] {
        let mut m = msg("hi");
        let other = if first == Platform::Kick {
            Platform::Twitch
        } else {
            Platform::Kick
        };
        m.platform = first;
        m.extra.also = vec![other];
        for merged in [false, true] {
            let look = Look {
                tag_platform: merged,
                ..Look::default()
            };
            let rows = lay(&m, &look, 40);
            assert_eq!(
                text(&rows[0]),
                "[T][K] bob: hi",
                "{first:?} merged={merged}"
            );
            assert_eq!(
                rows[0].line.spans[0].style,
                palette::platform(Platform::Twitch)
            );
            assert_eq!(
                rows[0].line.spans[1].style,
                palette::platform(Platform::Kick)
            );
        }
    }
}

#[test]
fn a_went_live_row_wears_its_streamers_plus_mark_before_the_name_and_their_picked_badge_after_it() {
    let row = || {
        let mut m = msg("");
        m.note = Some(heatsync_core::Note {
            kind: heatsync_core::NoteKind::Live,
            what: "went live — Doom".into(),
        });
        m
    };
    // nothing known of them: the row is what it was
    assert_eq!(
        text(&lay(&row(), &Look::default(), 60)[0]).trim_start(),
        "bob ● went live — Doom"
    );
    let user = member();
    let look = Look {
        user: Some(&user),
        ..Look::default()
    };
    assert_eq!(
        text(&lay(&row(), &look, 60)[0]).trim_start(),
        "H bob ● went live — Doom"
    );
    let picked = UserLook {
        badge: heatsync_core::hsbadge::by_id("ember"),
        ..Default::default()
    };
    let look = Look {
        user: Some(&picked),
        ..Look::default()
    };
    assert_eq!(
        text(&lay(&row(), &look, 60)[0]).trim_start(),
        "bob ▲ ● went live — Doom"
    );
}
