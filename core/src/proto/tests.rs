use super::line::*;
use super::notes::*;
use super::out::*;
use super::social::*;
use super::stream::*;
use super::*;
use crate::emote;
use crate::i18n::tr;
use crate::BadgeKind;
use crate::{NoteKind, Platform, TabKind, Tag, TagKind};
use serde_json::{json, Value};

#[test]
fn a_user_color_is_hex_digits_three_or_six() {
    for ok in ["#fff", "#FF00aa", "#123456"] {
        assert_eq!(hex_color(ok), Some(ok));
    }
    for bad in [
        "#zzzzzz", "#ééé", "#ffff", "#fffff", "ff00aa", "#", "", "#ff 00aa",
    ] {
        assert_eq!(hex_color(bad), None, "{bad}");
    }
    let v = json!({"color": "#zzzzzz"});
    assert_eq!(color_of(&v), None);
    assert_eq!(
        color_of(&json!({"color": "#1a2b3c"})).as_deref(),
        Some("#1a2b3c")
    );
}

#[test]
fn the_servers_word_about_a_send_parses() {
    assert_eq!(
        parse(
            r#"{"type":"chat:origin","origin":"heatsync","platform":"kick","channel":"c","messageId":"m1","sendId":"s-1"}"#
        ),
        Event::Origin {
            platform: Platform::Kick,
            id: "m1".into(),
            sid: "s-1".into(),
            legs: 0,
            chats: 0
        }
    );
    assert_eq!(
        parse(
            r#"{"type":"chat:origin_broadcast","text":"hi","channel":"c","sendId":"s-1","ts":5}"#
        ),
        Event::Announce {
            sid: "s-1".into(),
            text: "hi".into(),
            at_ms: 5
        }
    );
    // a frame missing its id, or naming a platform we do not read, says nothing
    for raw in [
        r#"{"type":"chat:origin","platform":"kick","messageId":"m1"}"#,
        r#"{"type":"chat:origin","platform":"tiktok","messageId":"m1","sendId":"s"}"#,
        r#"{"type":"chat:origin","platform":"kick","messageId":"m1","sendId":"bad id!"}"#,
        r#"{"type":"chat:origin_broadcast","text":"hi"}"#,
    ] {
        assert_eq!(parse(raw), Event::Ignore, "{raw}");
    }
}

#[test]
fn the_origins_answer_keeps_heatsync_rows_that_name_a_send() {
    let v: Value = serde_json::from_str(
        r#"{"origins":[{"message_id":"a","origin":"heatsync","send_id":"s"},
        {"message_id":"b","origin":"other","send_id":"s"},
        {"message_id":"c","origin":"heatsync"},{"origin":"heatsync","send_id":"s"}]}"#,
    )
    .unwrap();
    assert_eq!(origins_from(&v), [("a".to_string(), "s".to_string(), 0, 0)]);
    assert!(origins_from(&Value::Null).is_empty());
}

// kick writes a quoted line's emotes as `[emote:id:name]` too: the quote reads them as names, as the line does
#[test]
fn a_kick_reply_quotes_its_emotes_by_name() {
    let quote = |kind: &str, wrap: &str| {
        let raw = wrap.replace(
            "{}",
            r#""channel":"c","username":"u","content":"hi","replyTo":{"username":"t","content":"gg[emote:4148074:HYPERCLAP]","messageId":"m1"}"#,
        );
        match parse(&format!(r#"{{"type":"{kind}",{raw}}}"#)) {
            Event::Chat(l) => l.extra.reply_text,
            e => panic!("{e:?}"),
        }
    };
    assert_eq!(quote("kick-chat-message", r#""data":{{}}"#), "gg HYPERCLAP");
    // a twitch chatter typing the token is quoted as typed
    assert_eq!(
        quote("irc:message", r#""message":{{}}"#),
        "gg[emote:4148074:HYPERCLAP]"
    );
}

// a signed-out sender's emote ticket (dupe.rs) never reaches a line, on any platform, in the quote of a reply either
#[test]
fn a_ticket_comes_off_every_platforms_line_and_the_reply_quote() {
    use serde_json::json;
    let tk = " \u{E0100}\u{E0133}\u{E0169}";
    let twitch = json!({"type": "irc:message", "channel": "c", "message": {"username": "u", "displayName": "U",
        "content": format!("okayga{tk}"),
        "replyTo": {"username": "Tar", "content": format!("hey{tk}"), "messageId": "m1"}}});
    let kick = json!({"type": "kick-chat-message", "data": {"channel": "c", "username": "u",
        "content": format!("gg{tk} \u{E0000}")}});
    let yt = json!({"type": "youtube:chat", "videoId": "v",
        "messages": [{"id": "y1", "user": "u", "text": format!("gg{tk}")}]});
    let line = |v: &serde_json::Value| match parse(&v.to_string()) {
        Event::Chat(l) => l,
        Event::Batch(es) => match es.into_iter().next() {
            Some(Event::Chat(l)) => l,
            e => panic!("{e:?}"),
        },
        e => panic!("{e:?}"),
    };
    let l = line(&twitch);
    assert_eq!(
        (l.content.as_str(), l.extra.reply_text.as_str()),
        ("okayga", "hey")
    );
    // the number stays on the line: its picks are asked for by it
    let tk_n = crate::dupe::strip_marks(&format!("x{tk}")).1;
    assert!(tk_n.is_some());
    assert_eq!(l.extra.ticket, tk_n);
    assert_eq!(line(&kick).extra.ticket, tk_n);
    assert_eq!(line(&yt).extra.ticket, tk_n);
    assert_eq!(
        line(&kick).content,
        "gg",
        "the ticket and the bypass char: both gone"
    );
    assert_eq!(line(&yt).content, "gg");
    for v in [&twitch, &kick, &yt] {
        let l = line(v);
        assert!(
            !l.content
                .chars()
                .any(|c| ('\u{E0000}'..='\u{E01EF}').contains(&c)),
            "nothing invisible reaches the screen: {:?}",
            l.content
        );
    }
}

#[test]
fn a_youtube_line_carries_its_send_tag_and_time() {
    let raw = r#"{"type":"youtube:chat","videoId":"v","messages":[{"id":"y1","user":"u","text":"x","timestamp":1700000000123,"_sendId":"s-9"}]}"#;
    let Event::Batch(es) = parse(raw) else {
        panic!("batch")
    };
    let Event::Chat(l) = &es[0] else {
        panic!("chat")
    };
    assert_eq!(
        (l.extra.sid.as_str(), l.extra.said_ms),
        ("s-9", 1_700_000_000_123)
    );
}

// youtube's logo on a line links to the video the line was said in: kept only with a video id's shape
#[test]
fn a_youtube_line_keeps_its_video_only_with_a_real_id() {
    let video_of = |id: &str| {
        let raw = format!(
            r#"{{"type":"youtube:chat","videoId":"v","messages":[{{"id":"y1","user":"u","text":"x","videoId":"{id}"}}]}}"#
        );
        let Event::Batch(es) = parse(&raw) else {
            panic!("batch")
        };
        let Event::Chat(l) = &es[0] else {
            panic!("chat")
        };
        l.extra.video.clone()
    };
    assert_eq!(video_of("dQw4w9WgXcQ"), "dQw4w9WgXcQ");
    for bad in ["v", "dQw4w9WgXc?", "dQw4w9WgXcQ&x=1", ""] {
        assert_eq!(video_of(bad), "", "{bad:?}");
    }
}

// the relay names the video once, on the frame; its lines carry none of their own. a live line and a backlog line take
// the frame's (a frame video of no shape gives none)
#[test]
fn a_youtube_frame_gives_its_video_to_the_lines_that_name_none() {
    let frame = |video: &str, replay: bool| {
        let raw = format!(
            r#"{{"type":"youtube:chat","videoId":"{video}","channelId":"@chan","replay":{replay},"messages":[{{"id":"y1","user":"u","text":"x","timestamp":5}}]}}"#
        );
        let line = match parse(&raw) {
            Event::Batch(es) => match es.into_iter().next() {
                Some(Event::Chat(l)) => l,
                _ => panic!("chat"),
            },
            Event::Backfill(ls) => ls.into_iter().next().expect("a line"),
            _ => panic!("no frame"),
        };
        (line.extra.video, line.channel)
    };
    assert_eq!(
        frame("dQw4w9WgXcQ", false),
        ("dQw4w9WgXcQ".into(), "@chan".into())
    );
    assert_eq!(frame("dQw4w9WgXcQ", true).0, "dQw4w9WgXcQ");
    assert_eq!(frame("nope", false).0, "");
}

#[test]
fn an_archive_rows_twitch_emotes_are_made_again_from_their_ids() {
    let v = json!({"twitch": {
        "kdemoxHit": "https://static-cdn.jtvnw.net/emoticons/v2/emotesv2_68f5/default/dark/2.0",
        "xstL": "https://static-cdn.jtvnw.net/emoticons/v2/1035663/default/dark/2.0",
        "Evil": "https://evil.example/emoticons/v2/1/default/dark/2.0",
        "Sneaky": "https://static-cdn.jtvnw.net/emoticons/v2/1?x=/default/dark/2.0",
        "two words": "https://static-cdn.jtvnw.net/emoticons/v2/2/default/dark/2.0"}});
    let refs = archive_refs(Some(&v));
    let names: Vec<&str> = refs.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["kdemoxHit", "xstL"]);
    assert_eq!(
        refs[1].url,
        "https://static-cdn.jtvnw.net/emoticons/v2/1035663/default/dark/2.0"
    );
    assert_eq!(refs[0].kind, emote::RefKind::Pick);
    // kick's record (its tokens are in the words) and nothing at all read as none
    assert!(archive_refs(Some(&json!({"emotes": [{"emote_id": "1"}]}))).is_empty());
    assert!(archive_refs(None).is_empty());
}

#[test]
fn a_tickets_answer_reads_as_picks_and_a_withdrawn_one_as_text() {
    let body: Value = serde_json::from_str(
        r#"{"refs":{
        "Pog":{"p":"7tv","id":"01A","url":"https://cdn.heatsync.org/e/7tv/01A.webp","a":true},
        "notL":{"p":"7tv","id":"01B","url":"https://cdn.heatsync.org/e/7tv/01B.webp","z":true},
        "Old":{"p":"bttv","id":"9","gone":true},
        "Bad":{"p":"7tv","id":"1","url":"http://plain.example/x.webp"},
        "two words":{"p":"7tv","id":"2","url":"https://cdn.heatsync.org/e/2.webp"}}}"#,
    )
    .unwrap();
    let refs = ticket_refs(&body).unwrap();
    let by = |n: &str| refs.iter().find(|e| e.name == n);
    let pog = by("Pog").unwrap();
    assert_eq!(
        (pog.provider.as_str(), pog.kind),
        ("7tv", emote::RefKind::Pick)
    );
    assert!(!pog.zero_width);
    assert!(by("notL").unwrap().zero_width);
    assert_eq!(by("Old").unwrap().kind, emote::RefKind::Gone);
    assert!(by("Bad").is_none() && by("two words").is_none());
    // a hello holds none; a body that is not a ticket's is no answer at all
    assert_eq!(
        ticket_refs(&serde_json::json!({"refs": {}})),
        Some(Vec::new())
    );
    assert!(ticket_refs(&serde_json::json!({"error": "not_found"})).is_none());
    assert!(ticket_refs(&serde_json::json!({"refs": [1, 2]})).is_none());
}

#[test]
fn a_youtube_line_carries_its_emoji_pictures_and_its_heatsync_emotes() {
    let raw = r#"{"type":"youtube:chat","videoId":"v","messages":[{"id":"y1","user":"u",
        "text":"Durka:face-blue-covering-eyes: KEKW",
        "emotes":[{"type":"emoji","url":"https://yt3.ggpht.com/e=w48","alt":":face-blue-covering-eyes:"}],
        "hsEmotes":{"KEKW":{"url":"https://cdn.7tv.app/emote/k/1x.webp","provider":"7tv"}}}]}"#;
    let Event::Batch(es) = parse(raw) else {
        panic!("batch")
    };
    let Event::Chat(l) = &es[0] else {
        panic!("chat")
    };
    assert_eq!(l.content, "Durka :face-blue-covering-eyes: KEKW");
    let names: Vec<&str> = l.emotes.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, [":face-blue-covering-eyes:", "KEKW"]);
}

#[test]
fn a_youtube_member_line_carries_the_address_of_its_member_art() {
    let raw = r#"{"type":"youtube:chat","videoId":"v","messages":[
        {"id":"y1","user":"@a","text":"hi","badges":[{"name":"member","version":"1",
          "url":"https://yt3.ggpht.com/m=s32-c-k","title":"Member (6 months)"}]},
        {"id":"y2","user":"@b","text":"hi","badges":[{"name":"moderator","version":"1"}]}]}"#;
    let Event::Batch(es) = parse(raw) else {
        panic!("batch")
    };
    let art = |i: usize| match &es[i] {
        Event::Chat(l) => l.extra.badge_art.as_deref().map(str::to_string),
        _ => panic!("chat"),
    };
    assert_eq!(art(0).as_deref(), Some("https://yt3.ggpht.com/m=s32-c-k"));
    assert_eq!(art(1), None);
}

#[test]
fn parses_twitch_message() {
    let raw = r##"{"type":"irc:message","channel":"x_7","message":{
        "username":"chat_user","displayName":"ChatUser","content":"hello GAMBA",
        "color":"#ff8700","id":"abc"}}"##;
    let ev = parse(raw);
    assert_eq!(
        ev,
        Event::Chat(ChatLine {
            platform: Platform::Twitch,
            channel: "x_7".into(),
            id: Some("abc".into()),
            user: "ChatUser".into(),
            color: Some("#ff8700".into()),
            badges: vec![],
            reply_to: None,
            note: None,
            extra: Default::default(),
            stream: None,
            content: "hello GAMBA".into(),
            uid: None,
            emotes: vec![],
        })
    );
}

fn chat(raw: &str) -> ChatLine {
    match parse(raw) {
        Event::Chat(l) => l,
        e => panic!("expected chat, got {e:?}"),
    }
}

fn pairs(l: &ChatLine) -> Vec<(&str, &str, &str, bool)> {
    l.emotes
        .iter()
        .map(|e| {
            (
                e.name.as_str(),
                e.url.as_str(),
                e.provider.as_str(),
                e.zero_width,
            )
        })
        .collect()
}

#[test]
fn twitch_emotes_tag_becomes_refs() {
    let l = chat(
        r##"{"type":"irc:message","channel":"c","message":{
        "username":"u","content":"Kappa hi LUL","emotes":"25:0-4/425618:9-11"}}"##,
    );
    assert_eq!(l.content, "Kappa hi LUL");
    assert_eq!(
        pairs(&l),
        vec![
            (
                "Kappa",
                "https://static-cdn.jtvnw.net/emoticons/v2/25/default/dark/2.0",
                "twitch",
                false
            ),
            (
                "LUL",
                "https://static-cdn.jtvnw.net/emoticons/v2/425618/default/dark/2.0",
                "twitch",
                false
            ),
        ]
    );
}

#[test]
fn twitch_emote_positions_are_code_points() {
    // two astral emoji precede the emote: utf-16 / byte offsets would miss it
    let l = chat(
        "{\"type\":\"irc:message\",\"channel\":\"c\",\"message\":{\"username\":\"u\",\
         \"content\":\"\u{1f600}\u{1f600} Kappa\",\"emotes\":\"25:3-7\"}}",
    );
    assert_eq!(l.emotes.len(), 1);
    assert_eq!(l.emotes[0].name, "Kappa");
}

#[test]
fn twitch_pre_resolved_map_is_accepted() {
    let l = chat(
        r##"{"type":"irc:message","channel":"c","message":{"username":"u","content":"hi Sub",
        "twitchEmotes":{"Sub":"https://static-cdn.jtvnw.net/emoticons/v2/9/default/dark/2.0","Bad":"http://x/y"}}}"##,
    );
    assert_eq!(l.emotes.len(), 1);
    assert_eq!(l.emotes[0].name, "Sub");
    assert_eq!(
        l.emotes[0].kind,
        emote::RefKind::Pick,
        "a platform's own mark owns its word"
    );
}

#[test]
fn shipped_picks_and_the_relays_inventory_match_are_two_kinds() {
    let l = chat(
        r##"{"type":"irc:message","channel":"c","message":{"username":"u","content":"Pog Kappa Old",
        "emote_refs":{"Pog":{"url":"https://cdn.hs/p.webp","provider":"7tv"},"Old":{"cw":true}},
        "hsEmotes":{"Kappa":{"url":"https://cdn.hs/k.webp"},"Pog":{"url":"https://cdn.hs/other.webp"},"Cw":{"cw":true}}}}"##,
    );
    let kind = |n: &str| l.emotes.iter().find(|e| e.name == n).map(|e| e.kind);
    assert_eq!(
        kind("Pog"),
        Some(emote::RefKind::Pick),
        "the shipped pick wins its name"
    );
    assert_eq!(kind("Kappa"), Some(emote::RefKind::Sender));
    assert_eq!(
        kind("Old"),
        Some(emote::RefKind::Gone),
        "a take-down stays a ref"
    );
    assert_eq!(kind("Cw"), None, "a stub from the relay carries nothing");
    assert_eq!(
        l.emotes.iter().find(|e| e.name == "Pog").unwrap().url,
        "https://cdn.hs/p.webp"
    );
}

#[test]
fn a_flagged_ref_is_never_a_picture_even_with_a_url() {
    let l = chat(
        r##"{"type":"irc:message","channel":"c","message":{"username":"u","content":"A B C D Ok",
        "emote_refs":{"A":{"url":"https://cdn.hs/a.webp","cw_cats":["sexual"]},
                      "B":{"url":"https://cdn.hs/b.webp","nsfw":true}},
        "hsEmotes":{"C":{"url":"https://cdn.hs/c.webp","cw_cats":["gore"]},
                    "D":{"url":"https://cdn.hs/d.webp","cw":"hate"},
                    "Ok":{"url":"https://cdn.hs/o.webp","cw_cats":[]}}}}"##,
    );
    let kind = |n: &str| l.emotes.iter().find(|e| e.name == n).map(|e| e.kind);
    assert_eq!(
        kind("A"),
        Some(emote::RefKind::Gone),
        "a flagged pick is a taken-down one"
    );
    assert_eq!(kind("B"), Some(emote::RefKind::Gone));
    assert_eq!(kind("C"), None);
    assert_eq!(kind("D"), None);
    assert_eq!(
        kind("Ok"),
        Some(emote::RefKind::Sender),
        "an unflagged ref draws as before"
    );
    assert!(l
        .emotes
        .iter()
        .all(|e| !e.url.is_empty() || e.kind == emote::RefKind::Gone));
}

#[test]
fn the_senders_inventory_refs_are_not_tokens() {
    let l = chat(
        r##"{"type":"irc:message","channel":"c","message":{"username":"u","content":"Pog",
        "hsEmotes":{"Pog":{"url":"https://cdn.hs/p.webp","provider":"7tv"}}}}"##,
    );
    assert_eq!(l.emotes.len(), 1);
    assert_eq!(l.emotes[0].kind, emote::RefKind::Sender);
}

#[test]
fn native_token_outranks_hs_emotes_of_the_same_name() {
    let l = chat(
        r##"{"type":"irc:message","channel":"c","message":{
        "username":"u","content":"Kappa nope",
        "emotes":"25:0-4",
        "hsEmotes":{
          "Kappa":{"url":"https://cdn.hs/k.webp","provider":"heatsync"},
          "notL":{"url":"https://cdn.7tv.app/n.webp","provider":"7tv","zeroWidth":true},
          "Hidden":{"cw":"sexual"},
          "Evil":{"url":"javascript:alert(1)"},
          "two words":{"url":"https://cdn.hs/x.webp"}}}}"##,
    );
    // the irc-tag Kappa wins (inventory Kappa dedupes behind it); stubs/bad dropped
    assert_eq!(
        pairs(&l),
        vec![
            (
                "Kappa",
                "https://static-cdn.jtvnw.net/emoticons/v2/25/default/dark/2.0",
                "twitch",
                false
            ),
            ("notL", "https://cdn.7tv.app/n.webp", "7tv", true),
        ]
    );
}

#[test]
fn kick_emote_tokens_are_rewritten_and_ref_d() {
    let l = chat(
        r##"{"type":"kick-chat-message","data":{"channel":"c","username":"u",
        "content":"hi [emote:37226:KEKW][emote:1:Clap] go"}}"##,
    );
    assert_eq!(l.content, "hi KEKW Clap go");
    assert_eq!(
        pairs(&l),
        vec![
            (
                "KEKW",
                "https://files.kick.com/emotes/37226/fullsize",
                "kick",
                false
            ),
            (
                "Clap",
                "https://files.kick.com/emotes/1/fullsize",
                "kick",
                false
            ),
        ]
    );
}

#[test]
fn kick_tokens_are_kick_only_and_hs_emotes_work_there_too() {
    // a twitch user typing the token stays literal
    let l = chat(
        r##"{"type":"irc:message","channel":"c","message":{"username":"u","content":"[emote:1:X]"}}"##,
    );
    assert_eq!(l.content, "[emote:1:X]");
    assert!(l.emotes.is_empty());
    let l = chat(
        r##"{"type":"kick-chat-message","data":{"channel":"c","username":"u","content":"hi Pog",
        "hsEmotes":{"Pog":{"url":"https://cdn.hs/p.webp","provider":"7tv"}}}}"##,
    );
    assert_eq!(l.emotes.len(), 1);
}

#[test]
fn ref_count_is_capped() {
    let map: Vec<String> = (0..200)
        .map(|i| format!(r#""E{i}":{{"url":"https://cdn.hs/{i}.webp"}}"#))
        .collect();
    let raw = format!(
        r#"{{"type":"irc:message","channel":"c","message":{{"username":"u","content":"x","hsEmotes":{{{}}}}}}}"#,
        map.join(",")
    );
    assert_eq!(chat(&raw).emotes.len(), MAX_REFS);
}

fn special(raw: &str) -> SpecialLine {
    match parse(raw) {
        Event::Special(s) => s,
        e => panic!("expected special, got {e:?}"),
    }
}

#[test]
fn mention_rule_match_becomes_a_mentions_line() {
    let s = special(
        r##"{"type":"mention:rule-match","ruleId":7,"pattern":"me_own","channel":"x_7",
        "platform":"kick","username":"bob","snippet":"hey me_own look","url":"https://heatsync.org/x"}"##,
    );
    assert_eq!(s.tab, TabKind::Mentions);
    assert_eq!(s.line.platform, Platform::Kick);
    assert_eq!(s.line.user, "bob");
    assert_eq!(s.line.content, "hey me_own look");
    assert_eq!(
        s.tags,
        vec![Tag::platform(), Tag::new("[x_7]", TagKind::Origin)]
    );
    assert!(matches!(
        parse(r#"{"type":"mention:rule-match"}"#),
        Event::Ignore
    ));
}

#[test]
fn whisper_and_dm_land_in_the_whispers_tab_with_their_labels() {
    let w = special(
        r##"{"type":"whisper:new","from_twitch_login":"bob","from_display_name":"Bob",
        "from_color":"#ff0000","to_twitch_login":"me","content":"psst","created_at":"x"}"##,
    );
    assert_eq!((w.tab, w.line.user.as_str()), (TabKind::Whispers, "Bob"));
    assert_eq!(w.line.color.as_deref(), Some("#ff0000"));
    assert_eq!(w.tags, vec![Tag::new("[whisper]", TagKind::Whisper)]);
    let d = special(
        r##"{"type":"dm:new","from_display_name":"Al","from_color":"nope","content":"yo","from_user_id":3}"##,
    );
    assert_eq!(d.tags, vec![Tag::new("[DM]", TagKind::Dm)]);
    assert_eq!(d.line.color, None); // malformed color dropped
                                    // login stands in when there's no display name
    let l = special(r#"{"type":"whisper:new","from_twitch_login":"bob","content":"x"}"#);
    assert_eq!(l.line.user, "bob");
}

#[test]
fn feed_row_marks_an_edited_post() {
    let row = |extra: &str| {
        let raw = format!(r#"{{"base36_id":"a1","content":"hi","username":"u",{extra}"heat":1}}"#);
        feed_row(&serde_json::from_str::<Value>(&raw).unwrap()).unwrap()
    };
    let kinds = |s: &SpecialLine| s.tags.iter().map(|t| t.kind).collect::<Vec<_>>();
    assert!(kinds(&row(r#""edited_at":"2026-11-28T00:00:00Z","#)).contains(&TagKind::Edited));
    assert!(!kinds(&row(r#""edited_at":null,"#)).contains(&TagKind::Edited));
    assert!(!kinds(&row("")).contains(&TagKind::Edited));
}

#[test]
fn feed_row_parses_roles_heat_and_refs() {
    let s = special(
        r##"{"type":"new-message","base36_id":"00004a","content":"hi Pog","username":"u",
        "display_name":"U","user_color":"#FF4500","platform":"twitch","heat":42.5,
        "is_op":true,"is_thread_op":true,"reply_to":null,
        "emote_refs":{"Pog":{"url":"https://cdn.hs/p.webp","provider":"7tv"}}}"##,
    );
    assert_eq!(s.tab, TabKind::Feed);
    assert_eq!(s.line.id.as_deref(), Some("00004a"));
    assert_eq!(s.line.user, "U");
    assert_eq!(s.line.color.as_deref(), Some("#FF4500"));
    assert_eq!(s.heat, 42.5);
    assert_eq!(s.tags[0], Tag::new("[OP]", TagKind::ThreadOp));
    assert_eq!(s.tags[1].kind, TagKind::Heat);
    assert_eq!(s.line.emotes.len(), 1);
    // no author on the frame: not anyone's own post
    assert_eq!(s.line.extra.author, "");
    let mine = special(
        r#"{"type":"new-message","base36_id":"1","content":"c","username":"u","user_id":"u_9"}"#,
    );
    assert_eq!(mine.line.extra.author, "u_9");
    for (flags, want) in [
        (r#""is_op":true"#, TagKind::Op),
        (r#""is_op":false"#, TagKind::Reply),
        (r#""x":1"#, TagKind::Reply),
    ] {
        let raw = format!(
            r#"{{"type":"new-message","base36_id":"1","content":"c","username":"u",{flags}}}"#
        );
        assert_eq!(special(&raw).tags[0].kind, want, "{flags}");
    }
    // no id → nothing to update later → dropped
    assert!(matches!(
        parse(r#"{"type":"new-message","content":"c","username":"u"}"#),
        Event::Ignore
    ));
}

#[test]
fn feed_edits_carry_id_text_and_refs() {
    let raw = r##"{"type":"message-edited","message_id":"00004a","content":"fixed Pog",
        "emote_refs":{"Pog":{"url":"https://cdn.hs/p.webp"}}}"##;
    match parse(raw) {
        Event::FeedEdit { id, text, emotes } => {
            assert_eq!((id.as_str(), text.as_str()), ("00004a", "fixed Pog"));
            assert_eq!(emotes.len(), 1);
        }
        e => panic!("expected edit, got {e:?}"),
    }
    // the whole row, wrapped in data, keyed by base36_id; control bytes cleaned
    let raw = "{\"type\":\"message-updated\",\"data\":{\"base36_id\":\"b\",\"id\":9,\
        \"content\":\"a\\u001b[31mb\"}}";
    match parse(raw) {
        Event::FeedEdit { id, text, .. } => {
            assert_eq!(id, "b");
            assert!(!text.contains('\u{1b}'));
        }
        e => panic!("expected edit, got {e:?}"),
    }
    // malformed: no id, no text, id too long → ignored
    for raw in [
        r#"{"type":"message-edited","content":"x"}"#,
        r#"{"type":"message-edited","message_id":"a"}"#,
        r#"{"type":"message-edited","message_id":"a","content":5}"#,
        r#"{"type":"message-updated","data":7}"#,
    ] {
        assert_eq!(parse(raw), Event::Ignore, "{raw}");
    }
    let long = format!(
        r#"{{"type":"message-edited","message_id":"{}","content":"x"}}"#,
        "a".repeat(129)
    );
    assert_eq!(parse(&long), Event::Ignore);
    // oversized text is cut, not refused
    let big = format!(
        r#"{{"type":"message-edited","message_id":"a","content":"{}"}}"#,
        "y".repeat(50_000)
    );
    match parse(&big) {
        Event::FeedEdit { text, .. } => assert_eq!(text.chars().count(), MAX_EDIT_TEXT),
        e => panic!("expected edit, got {e:?}"),
    }
}

#[test]
fn a_streamers_emote_change_names_the_account_and_a_nameless_one_is_ignored() {
    let keys: Vec<String> = (0..40).map(|i| format!("kick:k{i}")).collect();
    let f = json!({"type": "emote:added", "username": "X_7", "senderKeys": keys});
    match parse(&f.to_string()) {
        Event::EmoteChanged { keys, username } => {
            assert_eq!(
                (keys.len(), keys[0].as_str(), username.as_str()),
                (30, "kick:k0", "x_7")
            );
        }
        e => panic!("{e:?}"),
    }
    assert_eq!(
        parse(r#"{"type":"emote:removed","username":"a","senderKeys":[1,"twitch:7"]}"#),
        Event::EmoteChanged {
            keys: vec!["twitch:7".into()],
            username: "a".into()
        }
    );
    assert_eq!(
        parse(r#"{"type":"emote:added","senderKeys":["twitch:7"]}"#),
        Event::Ignore
    );
}

#[test]
fn an_updated_row_carries_its_text_and_its_heat_in_order() {
    let raw = r#"{"type":"message-updated","data":{"base36_id":"b","content":"x","heat":12.5}}"#;
    match parse(raw) {
        Event::Batch(es) => match es.as_slice() {
            [Event::FeedEdit { id, text, .. }, Event::FeedHeat { id: h, heat }] => {
                assert_eq!(
                    (id.as_str(), text.as_str(), h.as_str(), *heat),
                    ("b", "x", "b", 12.5)
                );
            }
            e => panic!("{e:?}"),
        },
        e => panic!("{e:?}"),
    }
    // heat only
    assert_eq!(
        parse(r#"{"type":"message-updated","message_id":"b","heat":3}"#),
        Event::FeedHeat {
            id: "b".into(),
            heat: 3.0
        }
    );
    // text only: the edit it always was; a message-edited never reads heat
    assert!(matches!(
        parse(r#"{"type":"message-updated","base36_id":"b","content":"x"}"#),
        Event::FeedEdit { .. }
    ));
    assert!(matches!(
        parse(r#"{"type":"message-edited","message_id":"b","content":"x","heat":4}"#),
        Event::FeedEdit { .. }
    ));
}

#[test]
fn a_room_emote_change_names_its_room_and_a_junk_one_is_ignored() {
    assert_eq!(
        parse(
            r#"{"type":"channel-emotes:changed","platform":"twitch","channel":"XQC","provider":"bttv"}"#
        ),
        Event::RoomEmotes {
            platform: Platform::Twitch,
            channel: "XQC".into()
        }
    );
    assert_eq!(
        parse(
            r#"{"type":"channel-emotes:changed","platform":"youtube","channel":"UCabc-d_e","provider":"7tv"}"#
        ),
        Event::RoomEmotes {
            platform: Platform::Youtube,
            channel: "UCabc-d_e".into()
        }
    );
    for bad in [
        r#"{"type":"channel-emotes:changed","platform":"mixer","channel":"x"}"#,
        r#"{"type":"channel-emotes:changed","platform":"twitch"}"#,
        r#"{"type":"channel-emotes:changed","platform":"twitch","channel":""}"#,
        r#"{"type":"channel-emotes:changed","platform":"twitch","channel":"a b"}"#,
        r#"{"type":"channel-emotes:changed","platform":"twitch","channel":"../x"}"#,
    ] {
        assert_eq!(parse(bad), Event::Ignore, "{bad}");
    }
    let long = format!(
        r#"{{"type":"channel-emotes:changed","platform":"kick","channel":"{}"}}"#,
        "a".repeat(65)
    );
    assert_eq!(parse(&long), Event::Ignore);
}

#[test]
fn a_mute_push_is_read_and_a_junk_one_is_ignored() {
    assert_eq!(
        parse(r#"{"type":"mute:added","username":"Bob","platform":"kick"}"#),
        Event::Mute(crate::people::Push::Added("kick:bob".into(), None))
    );
    assert_eq!(
        parse(r#"{"type":"mute:cleared"}"#),
        Event::Mute(crate::people::Push::Cleared)
    );
    assert_eq!(
        parse(r#"{"type":"mute:added","username":7}"#),
        Event::Ignore
    );
    assert_eq!(
        parse(r#"{"type":"pingignore:added","username":"Bob","platform":"twitch"}"#),
        Event::Mute(crate::people::Push::PingOff("twitch:bob".into()))
    );
    assert_eq!(
        parse(r#"{"type":"pingignore:removed","username":"bob","platform":"twitch"}"#),
        Event::Mute(crate::people::Push::PingOn("twitch:bob".into()))
    );
    assert_eq!(
        parse(r#"{"type":"pingignore:added","username":"bob"}"#),
        Event::Ignore
    );
}

#[test]
fn account_and_follow_pushes_are_bare_signals() {
    assert_eq!(parse(r#"{"type":"account:changed"}"#), Event::Account);
    assert_eq!(
        parse(r#"{"type":"follows:changed","junk":[1,2,3]}"#),
        Event::Follows
    );
}

#[test]
fn a_block_a_ping_rule_or_a_name_change_from_another_device_is_a_bare_account_signal() {
    for f in [
        r#"{"type":"user:blocked","blocked_user_id":"7","timestamp":1}"#,
        r#"{"type":"user:unblocked","blocked_user_id":"7","timestamp":1}"#,
        r#"{"type":"mention-rules:changed"}"#,
        r#"{"type":"own-name:changed"}"#,
        r#"{"type":"you:changed","what":"display"}"#,
    ] {
        assert_eq!(parse(f), Event::AccountSync, "{f}");
    }
}

// the site tells an upload's address as `/uploads/..` or as an absolute `https://cdn.heatsync.org/uploads/..`: the
// frame is read the same either way (the app asks for the set again and takes the address from that, never from the frame)
#[test]
fn an_added_emote_frame_reads_the_same_with_a_relative_or_an_absolute_address() {
    for url in [
        "/uploads/abc.webp",
        "https://heatsync.org/uploads/abc.webp",
        "https://cdn.heatsync.org/uploads/abc.webp",
    ] {
        let own = format!(
            r#"{{"type":"emote:added","slot":3,"name":"Pog","emoteId":"01A","url":"{url}","hash":"ab","_seq":4,"_ch":"emotes/7"}}"#
        );
        assert_eq!(parse(&own), Event::Inventory, "{url}");
        let theirs = format!(
            r#"{{"type":"emote:added","username":"x_7","emoteName":"Pog","emoteData":{{"url":"{url}","hash":"ab"}},"senderKeys":["twitch:7"],"ver":2}}"#
        );
        assert!(
            matches!(parse(&theirs), Event::EmoteChanged { .. }),
            "{url}"
        );
    }
}

#[test]
fn your_own_emote_changes_are_told_from_a_streamers_by_having_no_account_name() {
    for f in [
        r#"{"type":"emote:added","slot":3,"name":"Pog","hash":"ab"}"#,
        r#"{"type":"emotes:refresh"}"#,
    ] {
        assert_eq!(parse(f), Event::Inventory, "{f}");
    }
    // a removal names what left: the hash when it says one, else the name (today's frame has no hash)
    let gone = |h: Option<&str>, n: Option<&str>| Event::InventoryRemoved {
        hash: h.map(String::from),
        name: n.map(String::from),
    };
    assert_eq!(
        parse(r#"{"type":"emote:removed","slot":3,"name":"Pog"}"#),
        gone(None, Some("Pog"))
    );
    assert_eq!(
        parse(r#"{"type":"emote:removed","slot":3,"name":"Pog","hash":"ab","ver":9}"#),
        gone(Some("ab"), Some("Pog"))
    );
    assert_eq!(
        parse(r#"{"type":"emote:removed","emoteId":"01ABC","hardDeleted":true,"ver":4}"#),
        gone(None, None)
    );
    // a streamer's change carries their name: the room refresh, not ours
    assert!(matches!(
        parse(r#"{"type":"emote:added","username":"x_7","slot":3,"senderKeys":["twitch:7"]}"#),
        Event::EmoteChanged { .. }
    ));
    // nothing that says whose it is, or what: nothing
    assert_eq!(parse(r#"{"type":"emote:added"}"#), Event::Ignore);
    assert_eq!(parse(r#"{"type":"emote:added","data":{}}"#), Event::Ignore);
}

#[test]
fn a_site_settings_patch_names_its_keys_and_nothing_else() {
    assert_eq!(
        parse(
            r#"{"type":"site-settings:patch","ts":1,"patches":{"hideBots":true,"alternatingLines":false}}"#
        ),
        Event::SettingsPatch(vec!["alternatingLines".into(), "hideBots".into()])
    );
    let many: serde_json::Map<String, Value> =
        (0..80).map(|i| (format!("k{i}"), json!(1))).collect();
    match parse(&json!({"type": "site-settings:patch", "patches": many}).to_string()) {
        Event::SettingsPatch(k) => assert_eq!(k.len(), 32),
        e => panic!("{e:?}"),
    }
    let long = "x".repeat(65);
    assert_eq!(
        parse(&json!({"type": "site-settings:patch", "patches": {long: 1}}).to_string()),
        Event::Ignore,
        "a key past 64 is no key"
    );
    for bad in [
        r#"{"type":"site-settings:patch"}"#,
        r#"{"type":"site-settings:patch","patches":[1]}"#,
        r#"{"type":"site-settings:patch","patches":{}}"#,
    ] {
        assert_eq!(parse(bad), Event::Ignore, "{bad}");
    }
}

#[test]
fn a_blocked_emote_elsewhere_and_a_warning_are_read_and_a_junk_warning_is_not() {
    assert_eq!(
        parse(r#"{"type":"emote:blocked","hash":"ab"}"#),
        Event::EmoteBlocked
    );
    assert_eq!(
        parse(r#"{"type":"user-warned","reason":"  be\nnice\u0007  ","ts":1}"#),
        Event::Warned("be nice".into())
    );
    match parse(&json!({"type": "user-warned", "reason": "y".repeat(900)}).to_string()) {
        Event::Warned(r) => assert_eq!(r.chars().count(), 300),
        e => panic!("{e:?}"),
    }
    for bad in [
        r#"{"type":"user-warned"}"#,
        r#"{"type":"user-warned","reason":"  "}"#,
        r#"{"type":"user-warned","reason":5}"#,
    ] {
        assert_eq!(parse(bad), Event::Ignore, "{bad}");
    }
}

#[test]
fn feed_heat_and_hidden_name_the_row() {
    assert_eq!(
        parse(r#"{"type":"heat:updated","messageId":"00004a","newHeat":9.5}"#),
        Event::FeedHeat {
            id: "00004a".into(),
            heat: 9.5
        }
    );
    assert_eq!(
        parse(r#"{"type":"heat:updated","messageId":77,"newHeat":1}"#),
        Event::FeedHeat {
            id: "77".into(),
            heat: 1.0
        }
    );
    assert_eq!(
        parse(r#"{"type":"message:hidden","id":"00004a"}"#),
        Event::FeedHidden {
            id: "00004a".into()
        }
    );
    assert_eq!(
        parse(r#"{"type":"message-deleted","message_id":"00004a"}"#),
        Event::FeedDeleted {
            id: "00004a".into()
        }
    );
    assert!(matches!(
        parse(r#"{"type":"message-deleted"}"#),
        Event::Ignore
    ));
    assert!(matches!(parse(r#"{"type":"heat:updated"}"#), Event::Ignore));
}

#[test]
fn special_text_is_sanitized() {
    let s = special(
        "{\"type\":\"mention:rule-match\",\"channel\":\"c\",\"username\":\"u\",\
         \"snippet\":\"hi\\u001b]0;x\\u0007\"}",
    );
    assert_eq!(s.line.content, "hi]0;x");
}

#[test]
fn twitch_badge_string_parses_and_dedupes() {
    let raw = r##"{"type":"irc:message","channel":"c","message":{
        "username":"u","content":"hi",
        "badges":"broadcaster/1,subscriber/12,sub-gifter/5,broadcaster/1"}}"##;
    match parse(raw) {
        Event::Chat(l) => {
            assert_eq!(
                l.badges.iter().map(|b| b.kind).collect::<Vec<_>>(),
                [
                    BadgeKind::Broadcaster,
                    BadgeKind::Subscriber,
                    BadgeKind::Gifter
                ]
            );
            assert_eq!(l.badges[1].ver, 12);
        }
        _ => panic!("expected chat"),
    }
}

#[test]
fn kick_badge_array_parses() {
    let raw = r##"{"type":"kick-chat-message","data":{
        "channel":"c","username":"u","content":"hi",
        "badges":[{"name":"moderator","version":"1"},{"name":"og","version":"1"},
                  {"name":"mystery","version":"1"}]}}"##;
    match parse(raw) {
        Event::Chat(l) => assert_eq!(
            l.badges.iter().map(|b| b.kind).collect::<Vec<_>>(),
            [BadgeKind::Moderator, BadgeKind::Og, BadgeKind::Other('m')]
        ),
        _ => panic!("expected chat"),
    }
}

#[test]
fn a_verified_kick_chatter_carries_the_tick_once() {
    let kinds = |extra: &str, badges: &str| {
        let raw = format!(
            r##"{{"type":"kick-chat-message","data":{{"channel":"c","username":"u","content":"hi",
            "badges":{badges}{extra}}}}}"##
        );
        match parse(&raw) {
            Event::Chat(l) => l.badges.iter().map(|b| b.kind).collect::<Vec<_>>(),
            _ => panic!("expected chat"),
        }
    };
    let mo = r#"[{"name":"moderator","version":"1"}]"#;
    assert_eq!(
        kinds(r#","isVerified":true"#, mo),
        [BadgeKind::Moderator, BadgeKind::Verified]
    );
    assert_eq!(kinds(r#","isVerified":true"#, "[]"), [BadgeKind::Verified]);
    assert_eq!(kinds(r#","isVerified":false"#, mo), [BadgeKind::Moderator]);
    assert_eq!(kinds("", mo), [BadgeKind::Moderator]);
    // never twice
    let both = r#"[{"name":"verified","version":"1"}]"#;
    assert_eq!(kinds(r#","isVerified":true"#, both), [BadgeKind::Verified]);
}

#[test]
fn reply_to_username_is_extracted_and_sanitized() {
    let raw = "{\"type\":\"irc:message\",\"channel\":\"c\",\"message\":{
        \"username\":\"u\",\"content\":\"hi\",
        \"replyTo\":{\"username\":\"tar\\u001bget\",\"content\":\"orig\"}}}";
    match parse(raw) {
        Event::Chat(l) => assert_eq!(l.reply_to.as_deref(), Some("target")),
        _ => panic!("expected chat"),
    }
}

#[test]
fn a_shared_chat_copy_carries_its_source_room_on_chat_and_on_notices() {
    let chat = r#"{"type":"irc:message","channel":"c","message":{"username":"u",
        "content":"hi","sharedFrom":{"roomId":"12345"}}}"#;
    let note = r#"{"type":"irc:message","channel":"c","message":{"type":"usernotice",
        "subType":"resub","username":"u","systemMessage":"u subscribed",
        "sharedFrom":{"roomId":"12345"}}}"#;
    for raw in [chat, note] {
        match parse(raw) {
            Event::Chat(l) => assert_eq!(l.extra.shared, "12345", "{raw}"),
            _ => panic!("expected chat"),
        }
    }
}

#[test]
fn a_source_room_that_is_not_an_id_is_dropped() {
    for bad in ["\"abc\"", "\"12 34\"", "99", "\"\""] {
        let raw = format!(
            r#"{{"type":"irc:message","channel":"c","message":{{"username":"u",
            "content":"hi","sharedFrom":{{"roomId":{bad}}}}}}}"#
        );
        match parse(&raw) {
            Event::Chat(l) => assert_eq!(l.extra.shared, "", "{bad}"),
            _ => panic!("expected chat"),
        }
    }
}

#[test]
fn parses_kick_message_and_sanitizes() {
    // control chars arrive JSON-escaped (backslash-u) — valid JSON, then
    // stripped by sanitize: \u001b => ESC, \u0007 => BEL.
    let raw = "{\"type\":\"kick-chat-message\",\"data\":{\
        \"channel\":\"t_demo_room_1\",\"username\":\"u\",\"displayName\":\"U\",\
        \"content\":\"hi\\u001b]0;evil\\u0007\",\"color\":\"#53fc18\"}}";
    let ev = parse(raw);
    match ev {
        Event::Chat(l) => {
            assert_eq!(l.platform, Platform::Kick);
            assert_eq!(l.content, "hi]0;evil"); // ESC + BEL stripped
            assert!(!l.content.contains('\u{1b}'));
        }
        _ => panic!("expected chat"),
    }
}

#[test]
fn backfill_yields_all_lines() {
    let raw = r#"{"type":"kick-chat-backfill","channel":"c","replay":true,"messages":[
        {"channel":"c","username":"a","content":"one"},
        {"channel":"c","username":"b","content":"two"}]}"#;
    match parse(raw) {
        Event::Backfill(v) => assert_eq!(v.len(), 2),
        _ => panic!("expected backfill"),
    }
}

#[test]
fn junk_is_ignored_not_fatal() {
    assert_eq!(parse("not json"), Event::Ignore);
    assert_eq!(parse(r#"{"type":"whatever"}"#), Event::Ignore);
    assert_eq!(parse(r#"{"type":"pong"}"#), Event::Pong);
}

#[test]
fn a_full_socket_is_told_by_the_two_error_frames_that_say_so_and_no_other() {
    for said in ["max channels reached", "max subscriptions reached"] {
        let frame = format!(r#"{{"type":"error","message":"{said}"}}"#);
        assert_eq!(parse(&frame), Event::RoomsFull, "{said}");
    }
    assert_eq!(
        parse(r#"{"type":"error","message":"Invalid platform"}"#),
        Event::Ignore,
        "no other error is a full socket"
    );
}

#[test]
fn pin_frames_set_and_clear() {
    let set = r#"{"type":"pin:set","platform":"twitch","channel":"c","pin":{
        "id":"p1","message_id":"m","username":"bob","display_name":"Bob",
        "content":"read the rules","ts":1,"pinned_at":2}}"#;
    match parse(set) {
        Event::Pin(Platform::Twitch, c, Some(p)) => {
            assert_eq!(c, "c");
            assert_eq!((p.id.as_str(), p.user.as_str()), ("p1", "Bob"));
            assert_eq!(p.text, "read the rules");
        }
        e => panic!("{e:?}"),
    }
    assert_eq!(
        parse(r#"{"type":"pin:clear","platform":"kick","channel":"c"}"#),
        Event::Pin(Platform::Kick, "c".into(), None)
    );
    for bad in [
        r#"{"type":"pin:set","platform":"mars","channel":"c","pin":{"content":"x"}}"#,
        r#"{"type":"pin:set","platform":"twitch","channel":"c","pin":{"content":""}}"#,
        r#"{"type":"pin:set","platform":"twitch","channel":"c"}"#,
        r#"{"type":"pin:clear","platform":"twitch"}"#,
    ] {
        assert_eq!(parse(bad), Event::Ignore, "{bad}");
    }
    let anon = serde_json::json!({"id":"i","username":"bob","content":"hey\u{1b}[2J"});
    assert_eq!(pin_from(&anon, Platform::Twitch).unwrap().text, "hey[2J");
    let emote =
        serde_json::json!({"id":"i","username":"bob","content":"gg [emote:4148074:HYPERCLAP]"});
    assert_eq!(
        pin_from(&emote, Platform::Kick).unwrap().text,
        "gg HYPERCLAP"
    );
    assert_eq!(
        pin_from(&emote, Platform::Twitch).unwrap().text,
        "gg [emote:4148074:HYPERCLAP]"
    );
}

#[test]
fn badges_table_keeps_version_and_falls_back_to_first_letter() {
    let got = badges_from(Some(&json!(
        "subscriber/12,sub-gifter/5,partner/1,hype-train/1,enchantedbigboi/1,moderator/1,subscriber/6,/1"
    )));
    let seen: Vec<(char, u16)> = got.iter().map(|b| (b.glyph(), b.ver)).collect();
    assert_eq!(
        seen,
        [('S', 12), ('✦', 5), ('✓', 1), ('H', 1), ('E', 1), ('M', 1)],
        "dupe subscriber dropped, nameless dropped"
    );
    let kick = badges_from(Some(&json!([
        {"name":"og","version":"1"},
        {"name":"sub_gifter","version":3},
        {"name":"mystery"}
    ])));
    let seen: Vec<(char, u16)> = kick.iter().map(|b| (b.glyph(), b.ver)).collect();
    assert_eq!(seen, [('O', 1), ('✦', 3), ('M', 0)]);
    assert!(badges_from(Some(&json!(7))).is_empty());
}

#[test]
fn feed_frames_are_correct() {
    assert_eq!(feed_join(), r#"{"feed":"new","type":"feed:join"}"#);
    assert_eq!(feed_leave(), r#"{"feed":"new","type":"feed:leave"}"#);
}

#[test]
fn join_frames_are_correct() {
    assert_eq!(
        join(Platform::Twitch, "x_7"),
        [
            r#"{"channel":"x_7","platform":"twitch","type":"channel:join"}"#,
            r#"{"channel":"x_7","type":"irc:join"}"#,
        ]
    );
    assert_eq!(
        part(Platform::Twitch, "x_7"),
        [
            r#"{"channel":"x_7","platform":"twitch","type":"channel:leave"}"#,
            r#"{"channel":"x_7","type":"irc:part"}"#,
        ]
    );
    assert_eq!(join(Platform::Kick, "x").len(), 1);
    assert!(join(Platform::Kick, "x")[0].contains("channel:join"));
    let yt = join(Platform::Youtube, "dQw4w9WgXcQ");
    assert_eq!(yt.len(), 1);
    assert!(yt[0].contains("youtube:subscribe"));
    assert!(yt[0].contains("watch?v=dQw4w9WgXcQ"));
    assert!(
        yt[0].contains(r#""channelId":"dQw4w9WgXcQ""#),
        "the server only sends a youtube pin to a subscriber that named its key"
    );
    assert!(part(Platform::Youtube, "dQw4w9WgXcQ")[0].contains(r#""videoId":"dQw4w9WgXcQ""#));
}

#[test]
fn a_youtube_frame_is_live_unless_the_server_marks_it_a_replay() {
    let live = r#"{"type":"youtube:chat","videoId":"v","messages":[{"id":"a","user":"u","text":"hey @me"},{"id":"b","user":"w","text":"yo"}]}"#;
    match parse(live) {
        Event::Batch(es) => {
            assert_eq!(es.len(), 2);
            assert!(es.iter().all(|e| matches!(e, Event::Chat(_))));
        }
        e => panic!("expected live lines, got {e:?}"),
    }
    let replay = live.replace(r#""videoId":"v","#, r#""videoId":"v","replay":true,"#);
    assert!(matches!(parse(&replay), Event::Backfill(l) if l.len() == 2));
    let not_true = live.replace(r#""videoId":"v","#, r#""videoId":"v","replay":"yes","#);
    assert!(
        matches!(parse(&not_true), Event::Batch(_)),
        "only a real true is a replay"
    );
}

#[test]
fn youtube_batch_parses_chat_superchat_and_membership() {
    let raw = r##"{"type":"youtube:chat","videoId":"vid123abc","replay":true,"messages":[
        {"user":"alice","text":"hi chat","color":"#ff0000"},
        {"type":"superchat","user":"bob","text":"take my money","amount":"$5.00"},
        {"type":"membership","user":"carl","text":"","systemMsg":"carl: Member for 2 months"},
        {"user":"","text":""}]}"##;
    match parse(raw) {
        Event::Backfill(lines) => {
            assert_eq!(lines.len(), 3, "empty line dropped");
            assert_eq!(lines[0].platform, Platform::Youtube);
            assert_eq!(lines[0].channel, "vid123abc");
            assert_eq!(lines[0].user, "alice");
            assert_eq!(
                lines[0].color, None,
                "the site gives a youtube name no colour of its own"
            );
            assert!(lines[0].note.is_none());
            let sc = lines[1].note.as_ref().expect("superchat note");
            assert_eq!(sc.kind, NoteKind::Cheer);
            assert_eq!(sc.what, "superchat $5.00");
            assert_eq!(lines[1].content, "take my money");
            let mem = lines[2].note.as_ref().expect("membership note");
            assert_eq!(mem.kind, NoteKind::Sub);
            assert_eq!(mem.what, "Member for 2 months");
            assert_eq!(lines[2].user, "carl");
        }
        _ => panic!("expected backfill"),
    }
}

#[test]
fn usernotice_resub_strips_actor_from_headline_and_keeps_message() {
    let raw = r##"{"type":"irc:message","channel":"x_7","message":{
        "type":"usernotice","subType":"resub","username":"realck3","displayName":"RealCK3",
        "content":"what the heck",
        "systemMessage":"RealCK3 subscribed at Tier 1. They've subscribed for 44 months!",
        "color":"#3AEEFF"}}"##;
    match parse(raw) {
        Event::Chat(l) => {
            assert_eq!(l.user, "RealCK3");
            let n = l.note.expect("note");
            assert_eq!(n.kind, NoteKind::Sub);
            assert_eq!(
                n.what,
                "subscribed at Tier 1. They've subscribed for 44 months!"
            );
            assert_eq!(l.content, "what the heck");
            assert_eq!(l.color.as_deref(), Some("#3AEEFF"));
        }
        _ => panic!("expected chat"),
    }
}

#[test]
fn a_usernotice_carries_its_own_id_so_the_relays_second_copy_can_be_told() {
    let frame = |id: &str| {
        format!(
            r##"{{"type":"irc:message","channel":"c","message":{{"type":"usernotice",
            "subType":"sub","username":"a","displayName":"A","systemMessage":"A subscribed.",
            "id":"{id}"}}}}"##
        )
    };
    let id = |raw: &str| match parse(raw) {
        Event::Chat(l) => l.id,
        e => panic!("{e:?}"),
    };
    assert_eq!(id(&frame("n-1")).as_deref(), Some("n-1"));
    assert_eq!(id(&frame("")), None, "an empty id is no id");
}

#[test]
fn usernotice_raid_headline_is_self_contained_so_actor_drops() {
    let raw = r##"{"type":"irc:message","channel":"c","message":{
        "type":"usernotice","subType":"raid","username":"someraider",
        "displayName":"SomeRaider","content":"",
        "systemMessage":"15 raiders from SomeRaider have joined!"}}"##;
    match parse(raw) {
        Event::Chat(l) => {
            assert_eq!(l.user, "");
            let n = l.note.expect("note");
            assert_eq!(n.kind, NoteKind::Raid);
            assert_eq!(n.what, "15 raiders from SomeRaider have joined!");
        }
        _ => panic!("expected chat"),
    }
}

#[test]
fn usernotice_kinds_and_announcement_tints() {
    use crate::Tint;
    for (sub, color, want) in [
        ("announcement", "PURPLE", NoteKind::Announce(Tint::Magenta)),
        ("announcement", "ORANGE", NoteKind::Announce(Tint::Yellow)),
        ("announcement", "BLUE", NoteKind::Announce(Tint::Blue)),
        ("announcement", "GREEN", NoteKind::Announce(Tint::Green)),
        ("announcement", "PRIMARY", NoteKind::Announce(Tint::Plain)),
        ("announcement", "", NoteKind::Announce(Tint::Plain)),
        ("watchstreak", "", NoteKind::Streak),
        ("viewermilestone", "", NoteKind::Milestone),
        ("charitydonation", "", NoteKind::Charity),
        ("modiversary", "", NoteKind::ModAnniv),
        ("mod-anniversary", "", NoteKind::ModAnniv),
        ("mod_anniversary", "", NoteKind::ModAnniv),
        ("ritual", "", NoteKind::Ritual),
        ("new_chatter", "", NoteKind::Ritual),
        // every subtype the site names (client/chat/notice-kind.js) is the kind it is there
        ("extendsub", "", NoteKind::Sub),
        ("primepaidupgrade", "", NoteKind::Sub),
        ("anonsubgift", "", NoteKind::Gift),
        ("anongiftpaidupgrade", "", NoteKind::Gift),
        ("rewardgift", "", NoteKind::Gift),
        ("bitsbadgetier", "", NoteKind::Cheer),
        ("somethingnew", "", NoteKind::Notice),
    ] {
        let raw = format!(
            r#"{{"type":"irc:message","channel":"c","message":{{"type":"usernotice",
            "subType":"{sub}","announceColor":"{color}","username":"u","displayName":"U",
            "systemMessage":"U did a thing"}}}}"#
        );
        match parse(&raw) {
            Event::Chat(l) => assert_eq!(l.note.unwrap().kind, want, "{sub} {color}"),
            e => panic!("{sub}: {e:?}"),
        }
    }
}

#[test]
fn reply_action_first_and_highlight_ride_along() {
    let raw = r#"{"type":"irc:message","channel":"c","message":{
        "username":"u","displayName":"U","content":"yeah","isAction":true,
        "isFirstMsg":true,"isHighlighted":true,
        "replyTo":{"username":"Tar","content":"is it \u001b[31mreal","messageId":"m1"}}}"#;
    match parse(raw) {
        Event::Chat(l) => {
            assert_eq!(l.reply_to.as_deref(), Some("Tar"));
            assert_eq!(l.extra.reply_text, "is it [31mreal");
            assert!(l.extra.action && l.extra.first && l.extra.highlight);
            assert!(l.note.is_none(), "highlight is a style, not a note");
        }
        e => panic!("{e:?}"),
    }
    // kick shape: replyTo without content still yields the user.
    let kick = r#"{"type":"kick-chat-message","data":{"channel":"c","username":"u",
        "content":"hi","replyTo":{"messageId":"m","username":"bob","content":"orig"}}}"#;
    match parse(kick) {
        Event::Chat(l) => {
            assert_eq!(l.reply_to.as_deref(), Some("bob"));
            assert_eq!(l.extra.reply_text, "orig");
            assert!(!l.extra.action);
        }
        e => panic!("{e:?}"),
    }
}

#[test]
fn usernotice_announcement_keeps_author_and_text() {
    let raw = r##"{"type":"irc:message","channel":"c","message":{
        "type":"usernotice","subType":"announcement","username":"modguy",
        "displayName":"ModGuy","content":"drops are live","systemMessage":""}}"##;
    match parse(raw) {
        Event::Chat(l) => {
            assert_eq!(l.user, "ModGuy");
            let n = l.note.expect("note");
            assert_eq!(n.kind, NoteKind::Announce(crate::Tint::Plain));
            assert_eq!(n.what, "announced");
            assert_eq!(l.content, "drops are live");
        }
        _ => panic!("expected chat"),
    }
}

fn del(raw: &str) -> (Option<ChatLine>, Delete) {
    match parse(raw) {
        Event::Delete { line, del } => (line, del),
        e => panic!("expected delete, got {e:?}"),
    }
}

#[test]
fn clearchat_maps_to_timeout_ban_and_clear() {
    let (l, d) = del(r#"{"type":"irc:message","channel":"c","message":{
        "type":"clearchat","targetUsername":"troll","banDuration":600}}"#);
    let l = l.unwrap();
    assert_eq!(l.user, "troll");
    assert_eq!(l.note.unwrap().what, "timed out for 10m");
    assert_eq!(d.target, Target::User("troll".into()));
    assert_eq!(d.label, "timed out 10m");
    assert_eq!(d.channel, "c");

    let (l, d) = del(r#"{"type":"irc:message","channel":"c","message":{
        "type":"clearchat","targetUsername":"troll"}}"#);
    assert_eq!(l.unwrap().note.unwrap().what, "banned");
    assert_eq!(d.label, "banned");

    let (l, d) = del(r#"{"type":"irc:message","channel":"c","message":{"type":"clearchat"}}"#);
    let l = l.unwrap();
    assert_eq!(l.user, "");
    let n = l.note.unwrap();
    assert_eq!(n.kind, NoteKind::Mod);
    assert_eq!(n.what, "chat cleared");
    assert_eq!(d.target, Target::All);
}

#[test]
fn clearmsg_targets_one_message_by_id() {
    let (l, d) = del(r#"{"type":"irc:message","channel":"c","message":{
        "type":"clearmsg","targetMsgId":"abc-123","login":"troll"}}"#);
    assert!(l.is_none(), "a single delete adds no mod-log line");
    assert_eq!(d.target, Target::Msg("abc-123".into()));
    assert_eq!(d.platform, Platform::Twitch);
    assert_eq!(d.label, "deleted");
}

#[test]
fn kick_removals_read_like_twitchs() {
    let (l, d) = del(
        r#"{"type":"kick-moderation","platform":"kick","channel":"x_7",
        "action":"timeout","username":"Troll","durationSec":600,"timestamp":1}"#,
    );
    let l = l.unwrap();
    assert_eq!((l.platform, l.user.as_str()), (Platform::Kick, "Troll"));
    assert_eq!(l.note.unwrap().what, "timed out for 10m");
    // the moderator, when kick names one, is in the row and not in the struck tag
    let (by, bd) = del(
        r#"{"type":"kick-moderation","channel":"x_7","action":"timeout","username":"Troll",
        "durationSec":600,"moderator":"Modguy"}"#,
    );
    let by = by.unwrap();
    assert_eq!(
        by.note.as_ref().unwrap().what,
        "timed out for 10m by Modguy"
    );
    assert_eq!(bd.label, "timed out 10m");
    let run = by.extra.run.as_deref().unwrap();
    assert_eq!(run.lines(), ["Troll timed out for 10m by Modguy".into()]);
    let (ban, _) = del(
        r#"{"type":"kick-moderation","channel":"x_7","action":"ban","username":"troll",
        "moderator":"Modguy"}"#,
    );
    assert_eq!(ban.unwrap().note.unwrap().what, "banned by Modguy");
    assert_eq!((d.platform, d.channel.as_str()), (Platform::Kick, "x_7"));
    assert_eq!(d.target, Target::User("Troll".into()));

    let (_, d) = del(
        r#"{"type":"kick-moderation","channel":"x_7","action":"ban","username":"troll","durationSec":0}"#,
    );
    assert_eq!(d.label, "banned");

    let (l, d) =
        del(r#"{"type":"kick-moderation","channel":"x_7","action":"delete","messageId":"k-1"}"#);
    assert!(l.is_none(), "a single delete adds no mod-log line");
    assert_eq!(
        (d.platform, d.target),
        (Platform::Kick, Target::Msg("k-1".into()))
    );

    // a kick removal names someone or a line: never the whole chat
    for raw in [
        r#"{"type":"kick-moderation","channel":"x_7","action":"ban"}"#,
        r#"{"type":"kick-moderation","channel":"x_7","action":"delete"}"#,
        r#"{"type":"kick-moderation","channel":"x_7","action":"unban"}"#,
    ] {
        assert!(matches!(parse(raw), Event::Ignore), "{raw}");
    }
}

#[test]
fn a_removal_older_than_two_minutes_is_a_replay_and_one_with_no_time_is_not() {
    let row = |extra: &str| {
        let raw = format!(
            r#"{{"type":"kick-moderation","channel":"x_7","action":"timeout","username":"Troll","durationSec":600{extra}}}"#
        );
        del(&raw).0.unwrap()
    };
    // the frame's own time rides on the row (ms or seconds on the wire)
    assert_eq!(row(r#","timestamp":1700000000123"#).extra.ts, 1_700_000_000);
    assert_eq!(row(r#","timestamp":1700000000"#).extra.ts, 1_700_000_000);
    assert_eq!(row("").extra.ts, 0);
    let at = 1_700_000_000;
    let r = row(r#","timestamp":1700000000000"#);
    assert!(!stale_removal(&r, at));
    assert!(
        !stale_removal(&r, at + STALE_SECS),
        "two minutes on the dot is still news"
    );
    assert!(stale_removal(&r, at + STALE_SECS + 1));
    // no time: never stale
    assert!(!stale_removal(&row(""), at + 100_000));
    // a clock behind the frame's does not underflow
    assert!(!stale_removal(&r, at - 5));
    // twitch's clearchat carries its time the same way
    let (tw, _) = del(
        r#"{"type":"irc:message","channel":"c","message":{"type":"clearchat","targetUsername":"troll","banDuration":60,"timestamp":1700000000000}}"#,
    );
    assert_eq!(tw.unwrap().extra.ts, 1_700_000_000);
}

#[test]
fn youtube_delete_batches_message_ids() {
    match parse(r#"{"type":"youtube:delete","videoId":"v1","messageIds":["a","b"]}"#) {
        Event::Batch(es) => {
            assert_eq!(es.len(), 2);
            match &es[1] {
                Event::Delete { del, .. } => {
                    assert_eq!(del.target, Target::Msg("b".into()));
                    assert_eq!(del.channel, "v1");
                    assert_eq!(del.platform, Platform::Youtube);
                }
                e => panic!("{e:?}"),
            }
        }
        e => panic!("{e:?}"),
    }
}

// a youtube ban frame names the person by channel id (`authorChannelIds`), not a line: every line that author said in
// that room is struck, a bystander's and another room's are not
#[test]
fn a_youtube_ban_strikes_every_line_of_the_banned_author_in_that_room() {
    let lines = |video: &str| -> Vec<ChatLine> {
        let raw = format!(
            r#"{{"type":"youtube:chat","videoId":"{video}","channelId":"c-{video}","messages":[
            {{"id":"m1","user":"troll","text":"one","authorChannelId":"UCtrolltrolltrolltrolltr"}},
            {{"id":"m2","user":"fan","text":"two","authorChannelId":"UCfanfanfanfanfanfanfanf"}},
            {{"id":"m3","user":"troll","text":"three","authorChannelId":"UCtrolltrolltrolltrolltr"}}]}}"#
        );
        let Event::Batch(es) = parse(&raw) else {
            panic!("a batch")
        };
        es.into_iter()
            .map(|e| match e {
                Event::Chat(l) => l,
                e => panic!("{e:?}"),
            })
            .collect()
    };
    let held = |l: ChatLine| crate::Message {
        platform: Platform::Youtube,
        user: l.user,
        text: l.content,
        color: None,
        badges: Vec::new(),
        id: l.id,
        gone: None,
        reply_to: None,
        note: None,
        extra: crate::Extra {
            channel: l.channel,
            ..Default::default()
        },
        emotes: None,
        tags: Vec::new(),
        heat: 0.0,
        uid: l.uid,
    };
    let mut room = crate::Channel::new("c-v1", Platform::Youtube, 16);
    for l in lines("v1") {
        room.record(held(l), 1);
    }
    let mut other = crate::Channel::new("c-v2", Platform::Youtube, 16);
    for l in lines("v2") {
        other.record(held(l), 1);
    }
    let Event::Batch(es) = parse(
        r#"{"type":"youtube:delete","videoId":"v1","messageIds":[],"authorChannelIds":["UCtrolltrolltrolltrolltr"],"channelId":"c-v1"}"#,
    ) else {
        panic!("a batch")
    };
    assert_eq!(es.len(), 1);
    let Event::Delete { del, .. } = &es[0] else {
        panic!("a delete")
    };
    assert_eq!(
        del.target,
        Target::Author("yt_UCtrolltrolltrolltrolltr".into())
    );
    assert_eq!(
        (del.label.as_str(), del.channel.as_str()),
        ("banned", "c-v1")
    );
    assert_eq!(room.apply(del), 2);
    let gone = |c: &crate::Channel| {
        c.messages
            .iter()
            .map(|m| m.gone.is_some())
            .collect::<Vec<_>>()
    };
    assert_eq!(gone(&room), [true, false, true]);
    assert_eq!(
        gone(&other),
        [false, false, false],
        "another room keeps its lines"
    );
    // a hostile list is bounded and a junk id is no target
    let many: Vec<String> = (0..80).map(|i| format!("\"UC{i:022}\"")).collect();
    let big = format!(
        r#"{{"type":"youtube:delete","videoId":"v1","authorChannelIds":[{},"bad id"]}}"#,
        many.join(",")
    );
    let Event::Batch(es) = parse(&big) else {
        panic!("a batch")
    };
    assert_eq!(es.len(), 50);
}

#[test]
fn kick_and_youtube_lines_carry_their_ids() {
    let raw = r##"{"type":"kick-chat-message","data":{
        "id":"k-1","channel":"c","username":"u","content":"hi"}}"##;
    match parse(raw) {
        Event::Chat(l) => assert_eq!(l.id.as_deref(), Some("k-1")),
        e => panic!("{e:?}"),
    }
    let raw = r##"{"type":"youtube:chat","videoId":"v","replay":true,"messages":[{"id":"y-9","user":"a","text":"x"}]}"##;
    match parse(raw) {
        Event::Backfill(l) => assert_eq!(l[0].id.as_deref(), Some("y-9")),
        e => panic!("{e:?}"),
    }
}

#[test]
fn roomstate_is_state_not_a_line_and_clearmsg_needs_a_target() {
    let rs = r#"{"type":"irc:message","channel":"c","message":{
        "type":"roomstate","emoteOnly":false,"slow":0}}"#;
    assert!(matches!(parse(rs), Event::Room(..)));
    let cm = r#"{"type":"irc:message","channel":"c","message":{
        "type":"clearmsg","targetMsgId":""}}"#;
    assert_eq!(parse(cm), Event::Ignore, "no target id, nothing to strike");
}

#[test]
fn privmsg_bits_become_a_cheer_note() {
    let raw = r##"{"type":"irc:message","channel":"c","message":{
        "type":"privmsg","username":"u","content":"Cheer100 gg","bits":100}}"##;
    match parse(raw) {
        Event::Chat(l) => {
            let n = l.note.expect("note");
            assert_eq!(n.kind, NoteKind::Cheer);
            assert_eq!(n.what, "cheered 100 bits");
            assert_eq!(l.content, "Cheer100 gg");
        }
        _ => panic!("expected chat"),
    }
}

#[test]
fn a_go_live_keeps_the_streams_title_and_a_switch_never_does() {
    // the room's frame and the followed channel's frame, both carrying a title
    for ty in ["stream", "follow:stream"] {
        let on = format!(
            r#"{{"type":"{ty}:online","platform":"twitch","channel":"c_7","game":"Doom","title":"rip and tear"}}"#
        );
        match parse(&on) {
            Event::Chat(l) => assert_eq!(l.content, "rip and tear", "{ty}"),
            _ => panic!("{ty}"),
        }
        let sw = format!(
            r#"{{"type":"{ty}:update","platform":"twitch","channel":"c_7","game":"Quake","title":"new title","prevGame":"Doom","prevTitle":"old title"}}"#
        );
        match parse(&sw) {
            Event::Chat(l) => {
                assert_eq!(l.note.unwrap().what, "switched — Quake", "{ty}");
                assert_eq!(l.content, "", "{ty}");
            }
            _ => panic!("{ty}"),
        }
    }
}

#[test]
fn stream_frames_route_by_platform_and_channel() {
    let online = r##"{"type":"stream:online","platform":"kick","channel":"x_7",
        "game":"Just Chatting","title":"BIG DAY"}"##;
    match parse(online) {
        Event::Chat(l) => {
            assert_eq!(l.platform, Platform::Kick);
            assert_eq!(l.channel, "x_7");
            let n = l.note.unwrap();
            assert_eq!(n.kind, NoteKind::Live);
            assert_eq!(n.what, "went live — Just Chatting");
            assert_eq!(l.content, "BIG DAY");
        }
        _ => panic!(),
    }
    let update = r##"{"type":"stream:update","platform":"twitch","channel":"c",
        "isLive":true,"game":"Elden Ring","title":"t","prevGame":"Just Chatting","prevTitle":"t"}"##;
    match parse(update) {
        Event::Chat(l) => {
            let n = l.note.unwrap();
            assert_eq!(n.kind, NoteKind::Category);
            assert_eq!(n.what, "switched — Elden Ring");
            assert_eq!(l.content, "", "unchanged title not repeated");
        }
        _ => panic!(),
    }
    let redeem = r##"{"type":"stream:redeem","platform":"twitch","channel":"c",
        "user":"viewer","title":"Hydrate","cost":500}"##;
    match parse(redeem) {
        Event::Chat(l) => {
            assert_eq!(l.user, "viewer");
            assert_eq!(l.note.unwrap().what, "redeemed Hydrate (500)");
        }
        _ => panic!(),
    }
    match parse(r#"{"type":"stream:offline","platform":"twitch","channel":"c"}"#) {
        Event::Chat(l) => {
            let n = l.note.unwrap();
            assert_eq!(n.kind, NoteKind::Offline);
            assert_eq!(n.what, "went offline");
        }
        _ => panic!(),
    }
}

// kick sends what the viewer typed with a redeem only inside the redeem frame: it follows the cost like the
// site's redeemLine (`<user> redeemed <title> (<cost>): <input>`), the words only when they typed some
#[test]
fn a_redeem_carries_what_the_viewer_typed() {
    let what = |frame: &str| match parse(frame) {
        Event::Chat(l) => l.note.unwrap().what,
        _ => panic!("expected a row for {frame}"),
    };
    let redeem = |extra: &str| {
        format!(
            r#"{{"type":"stream:redeem","platform":"kick","channel":"c","user":"viewer","title":"Hydrate"{extra}}}"#
        )
    };
    assert_eq!(
        what(&redeem(r#","cost":500,"input":"  drink up now ""#)),
        "redeemed Hydrate (500): drink up now"
    );
    assert_eq!(
        what(&redeem(r#","input":"hi""#)),
        "redeemed Hydrate: hi",
        "no cost known: the words still follow the title"
    );
    for input in [r#""""#, r#""   ""#, "null", "7"] {
        assert_eq!(
            what(&redeem(&format!(r#","cost":5,"input":{input}"#))),
            "redeemed Hydrate (5)",
            "input {input} is nothing typed"
        );
    }
    assert_eq!(what(&redeem(r#","cost":5"#)), "redeemed Hydrate (5)");
    let long = "é".repeat(900);
    let got = what(&redeem(&format!(r#","input":"{long}""#)));
    assert_eq!(
        got.chars().count(),
        "redeemed Hydrate: ".chars().count() + 500
    );
    let ctl = what(&redeem(r#","input":"a\u001b[31mb""#));
    assert!(
        !ctl.contains('\u{1b}'),
        "controls never reach the row: {ctl:?}"
    );
}

#[test]
fn title_only_update_and_same_game_make_no_line() {
    let t = r#"{"type":"stream:update","platform":"twitch","channel":"c",
        "game":"A","prevGame":"A","title":"new","prevTitle":"old"}"#;
    assert_eq!(parse(t), Event::Ignore);
    let e = r#"{"type":"stream:update","platform":"twitch","channel":"c",
        "game":"","prevGame":"A","title":"new","prevTitle":"old"}"#;
    assert_eq!(parse(e), Event::Ignore);
}

#[test]
fn online_without_game_and_first_game_update() {
    let on = r#"{"type":"stream:online","platform":"twitch","channel":"c","game":""}"#;
    match parse(on) {
        Event::Chat(l) => assert_eq!(l.note.unwrap().what, "went live"),
        _ => panic!(),
    }
    let up = r#"{"type":"stream:update","platform":"twitch","channel":"c",
        "game":"X","prevGame":""}"#;
    match parse(up) {
        Event::Chat(l) => {
            assert_eq!(l.note.unwrap().what, "switched — X");
            let s = l.stream.unwrap();
            assert_eq!(
                (s.kind, s.game.as_str(), s.prev_game.as_str()),
                (StreamKind::Update, "X", "")
            );
            assert!(!s.follow);
        }
        _ => panic!(),
    }
}

#[test]
fn follow_events_carry_flag_and_color() {
    let raw = r##"{"type":"follow:stream:online","platform":"twitch","channel":"c_7",
        "game":"Chess","title":"t","color":"#ff0000"}"##;
    match parse(raw) {
        Event::Chat(l) => {
            assert_eq!(l.color.as_deref(), Some("#ff0000"));
            assert_eq!(l.note.unwrap().what, "went live — Chess");
            let s = l.stream.unwrap();
            assert!(s.follow);
            assert_eq!(s.kind, StreamKind::Online);
        }
        _ => panic!(),
    }
    match parse(r#"{"type":"follow:stream:offline","platform":"kick","channel":"c_7"}"#) {
        Event::Chat(l) => {
            assert_eq!(l.platform, Platform::Kick);
            assert!(l.stream.unwrap().follow);
        }
        _ => panic!(),
    }
    match parse(
        r#"{"type":"follow:stream:update","platform":"twitch","channel":"c","game":"B","prevGame":"A"}"#,
    ) {
        Event::Chat(l) => assert_eq!(l.note.unwrap().what, "switched — B"),
        _ => panic!(),
    }
}

#[test]
fn follow_history_becomes_ordered_follow_lines() {
    let raw = r##"{"type":"follow:history","events":[
      {"type":"follow:stream:offline","platform":"kick","channel":"b","time":2000000},
      {"type":"follow:stream:online","platform":"twitch","channel":"a","game":"Doom","title":"t","color":"#ff0000","time":1000000},
      {"type":"follow:stream:update","platform":"twitch","channel":"a","game":"Quake","prevGame":"Doom","time":1500000},
      {"type":"follow:stream:update","platform":"twitch","channel":"a","game":"Quake","prevGame":"Quake","time":1600000},
      {"type":"stream:raid","platform":"twitch","channel":"a","time":1700000},
      {"type":"follow:stream:online","platform":"twitch","channel":"a","time":0},
      {"type":"follow:stream:online","platform":"nope","channel":"a","time":5},
      {"type":"follow:stream:online","channel":"a","time":5},
      7]}"##;
    match parse(raw) {
        Event::FollowHistory(h) => {
            let got: Vec<_> = h
                .iter()
                .map(|(l, at)| {
                    let n = l.note.as_ref().unwrap();
                    (
                        l.channel.as_str(),
                        n.what.as_str(),
                        *at,
                        l.stream.as_ref().unwrap().follow,
                    )
                })
                .collect();
            assert_eq!(
                got,
                vec![
                    ("a", "went live — Doom", 1_000_000, true),
                    ("a", "switched — Quake", 1_500_000, true),
                    ("b", "went offline", 2_000_000, true),
                ]
            );
            assert_eq!(h[0].0.color.as_deref(), Some("#ff0000"));
            assert_eq!(h[0].0.content, "t");
        }
        e => panic!("{e:?}"),
    }
}

#[test]
fn stream_rows_name_the_streamer_with_colour_and_a_safe_id() {
    let line = |raw: &str| match parse(raw) {
        Event::Chat(l) => l,
        e => panic!("{e:?}"),
    };
    let l = line(
        r##"{"type":"stream:online","platform":"twitch","channel":"C_7","game":"Doom","color":"#ff00aa","userId":"12345"}"##,
    );
    assert_eq!(
        (l.user.as_str(), l.color.as_deref()),
        ("c_7", Some("#ff00aa"))
    );
    assert_eq!(l.uid.as_deref(), Some("12345"));
    let l =
        line(r#"{"type":"follow:stream:offline","platform":"kick","channel":"b","userId":"77"}"#);
    assert_eq!(l.uid.as_deref(), Some("kick_77"));
    let l = line(
        r#"{"type":"stream:update","platform":"youtube","channel":"y","game":"B","prevGame":"A","userId":"UCabc_-1"}"#,
    );
    assert_eq!(l.uid.as_deref(), Some("yt_UCabc_-1"));
    // hostile ids are dropped, the row still lands
    let long = "9".repeat(65);
    for bad in [
        "../x".to_string(),
        "a,b".to_string(),
        "1 2".to_string(),
        String::new(),
        long,
    ] {
        let l = line(&format!(
            r#"{{"type":"stream:offline","platform":"twitch","channel":"c","userId":"{bad}"}}"#
        ));
        assert_eq!(l.uid, None, "{bad:?}");
        assert_eq!(l.note.unwrap().what, "went offline");
    }
    let l = line(r#"{"type":"stream:offline","platform":"twitch","channel":"c","userId":5}"#);
    assert_eq!(l.uid, None, "the id is a string");
    // other stream rows carry neither
    let l = line(
        r##"{"type":"stream:raid","platform":"twitch","channel":"c","target":"t","userId":"1","color":"#ff0000"}"##,
    );
    assert_eq!((l.uid, l.color, l.user.as_str()), (None, None, ""));
}

#[test]
fn follow_colors_keep_only_valid_hex_lowercased() {
    let raw =
        r##"{"type":"follow:colors","colors":{"C_7":"#ff00aa","bad":"red","short":"#fff","n":5}}"##;
    assert_eq!(
        parse(raw),
        Event::FollowColors(vec![("c_7".into(), "#ff00aa".into())])
    );
}

#[test]
fn follow_history_and_colors_garbage_is_ignored() {
    for raw in [
        r#"{"type":"follow:history"}"#,
        r#"{"type":"follow:history","events":"x"}"#,
        r#"{"type":"follow:history","events":[]}"#,
        r#"{"type":"follow:history","events":[{"type":"follow:stream:online"}]}"#,
        r#"{"type":"follow:colors"}"#,
        r#"{"type":"follow:colors","colors":[1,2]}"#,
        r#"{"type":"follow:colors","colors":{}}"#,
    ] {
        assert_eq!(parse(raw), Event::Ignore, "{raw}");
    }
}

#[test]
fn follow_snapshot_lists_live_channels() {
    let raw = r#"{"type":"follow:live:snapshot","streams":[
        {"username":"C_7","platform":"twitch","viewerCount":5},
        {"username":"x_7","platform":"KICK"},
        {"username":"","platform":"twitch"},
        {"username":"y","platform":"mars"}]}"#;
    assert_eq!(
        parse(raw),
        Event::FollowLive(vec![
            (Platform::Twitch, "c_7".into()),
            (Platform::Kick, "x_7".into())
        ])
    );
}

#[test]
fn hype_train_frames_are_hype_not_spike() {
    for t in ["stream:hype-start", "stream:hype-end"] {
        let raw = format!(r##"{{"type":"{t}","platform":"twitch","channel":"c"}}"##);
        match parse(&raw) {
            Event::Chat(l) => assert_eq!(l.note.unwrap().kind, NoteKind::Hype),
            _ => panic!(),
        }
    }
}

fn chat_line(raw: &str) -> Option<ChatLine> {
    match parse(raw) {
        Event::Chat(l) => Some(l),
        _ => None,
    }
}

#[test]
fn a_hype_standing_says_level_and_percent_and_a_shoutout_names_who() {
    let say = |raw: &str| {
        chat_line(raw)
            .and_then(|l| l.note)
            .map(|n| (n.what, Some(n.kind)))
    };
    assert_eq!(
        say(
            r##"{"type":"stream:hype-progress","platform":"twitch","channel":"c","level":3,"percent":62}"##
        ),
        Some(("hype train — level 3 · 62%".into(), Some(NoteKind::Hype)))
    );
    assert_eq!(
        say(r##"{"type":"stream:hype-progress","platform":"twitch","channel":"c","percent":0}"##)
            .unwrap()
            .0,
        "hype train — level 1 · 0%"
    );
    for bad in [
        r##"{"type":"stream:hype-progress","platform":"twitch","channel":"c","level":2}"##,
        r##"{"type":"stream:hype-progress","platform":"twitch","channel":"c","level":2,"percent":101}"##,
        r##"{"type":"stream:hype-progress","platform":"twitch","channel":"c","level":2,"percent":"5"}"##,
        r##"{"type":"stream:hype-progress","platform":"twitch","level":2,"percent":5}"##,
        r##"{"type":"stream:shoutout","platform":"twitch","channel":"c","dir":"sideways","user":"x"}"##,
        r##"{"type":"stream:shoutout","platform":"twitch","channel":"c","dir":"out","user":" "}"##,
        r##"{"type":"stream:shoutout","platform":"twitch","channel":"c","user":"x"}"##,
    ] {
        assert!(chat_line(bad).is_none(), "{bad}");
    }
    assert_eq!(
        say(
            r##"{"type":"stream:shoutout","platform":"twitch","channel":"c","dir":"out","user":"Beta"}"##
        ),
        Some(("shoutout to Beta".into(), Some(NoteKind::Shout)))
    );
    assert_eq!(
        say(r##"{"type":"stream:shoutout","platform":"twitch","channel":"c","dir":"in","user":"Gamma"}"##).unwrap().0,
        "Gamma shouted us out"
    );
}

#[test]
fn a_hype_trains_standing_re_words_its_one_line_and_the_end_closes_it() {
    let frame = |t: &str, extra: &str| {
        format!(r##"{{"type":"{t}","platform":"twitch","channel":"c","level":2{extra}}}"##)
    };
    // the room's line as the app files it: the frame's own facts and the room it came from
    let line = |raw: String| {
        let l = chat_line(&raw).unwrap();
        crate::Message {
            platform: l.platform,
            user: l.user,
            text: l.content,
            color: None,
            badges: Vec::new(),
            reply_to: None,
            id: None,
            gone: None,
            note: l.note,
            extra: crate::Extra {
                channel: l.channel,
                train: l.extra.train,
                ..Default::default()
            },
            emotes: None,
            tags: Vec::new(),
            heat: 0.0,
            uid: None,
        }
    };
    // a note's words ride the note, not the line's text
    let what = |m: &crate::Message| m.note.as_ref().map(|n| n.what.clone()).unwrap_or_default();
    let mut room = crate::Channel::new("c", Platform::Twitch, 16);
    room.record(line(frame("stream:hype-start", "")), 1);
    let seq = room.seq;
    for p in [10, 40, 85] {
        room.record(
            line(frame("stream:hype-progress", &format!(r#","percent":{p}"#))),
            2,
        );
    }
    assert_eq!(
        (room.messages.len(), room.seq),
        (1, seq),
        "the standing adds no row and moves nothing"
    );
    assert_eq!(what(&room.messages[0]), "hype train — level 2 · 85%");
    room.record(line(frame("stream:hype-end", "")), 3);
    assert_eq!(room.messages.len(), 2, "the end is a row of its own");
    room.record(line(frame("stream:hype-progress", r#","percent":5"#)), 4);
    assert_eq!(
        room.messages.len(),
        3,
        "a standing after the end is a new train's line"
    );
    room.record(line(frame("stream:hype-progress", r#","percent":9"#)), 5);
    assert_eq!(room.messages.len(), 3);
    assert_eq!(what(&room.messages[2]), "hype train — level 2 · 9%");
    // a room that never saw the start gets the standing as its line, which the next one re-words
    let mut late = crate::Channel::new("c", Platform::Twitch, 16);
    late.record(line(frame("stream:hype-progress", r#","percent":50"#)), 1);
    late.record(line(frame("stream:hype-progress", r#","percent":60"#)), 2);
    assert_eq!(
        (late.messages.len(), what(&late.messages[0]).as_str()),
        (1, "hype train — level 2 · 60%")
    );
    // another room's train is not this one's
    let mut other = line(frame("stream:hype-progress", r#","percent":70"#));
    other.extra.channel = "d".into();
    late.record(other, 3);
    assert_eq!(late.messages.len(), 2);
}

#[test]
fn a_reply_carries_its_parent_and_thread_ids_and_hostile_ids_are_dropped() {
    let raw = r##"{"type":"irc:message","channel":"c","message":{"type":"privmsg",
        "username":"bob","content":"hi","replyTo":{"username":"Tar","content":"x",
        "messageId":"p-1","threadId":"r-0"}}}"##;
    match parse(raw) {
        Event::Chat(l) => assert_eq!(
            (l.extra.parent.as_str(), l.extra.root.as_str()),
            ("p-1", "r-0")
        ),
        _ => panic!(),
    }
    let bad = r##"{"type":"irc:message","channel":"c","message":{"type":"privmsg",
        "username":"bob","content":"hi","replyTo":{"username":"Tar",
        "messageId":"p\n1","threadId":""}}}"##;
    match parse(bad) {
        Event::Chat(l) => {
            assert_eq!((l.extra.parent.as_str(), l.extra.root.as_str()), ("", ""))
        }
        _ => panic!(),
    }
}

#[test]
fn a_spike_counts_round_halves_up_as_the_extension_does() {
    let spike = r##"{"type":"moment:spike","platform":"twitch","channel":"c",
        "rate":127.5,"baseline":18.5}"##;
    match parse(spike) {
        Event::Chat(l) => assert_eq!(
            l.note.unwrap().what,
            "c chat is exploding — 128 msgs/30s (usually ~19)"
        ),
        _ => panic!(),
    }
}

#[test]
fn spike_and_raid_frames_read_terse() {
    let spike = r##"{"type":"moment:spike","platform":"twitch","channel":"c",
        "rate":34,"baseline":4.2,"title":"x"}"##;
    match parse(spike) {
        Event::Chat(l) => {
            let n = l.note.unwrap();
            assert_eq!(n.kind, NoteKind::Spike);
            assert_eq!(
                n.what, "c chat is exploding — 34 msgs/30s (usually ~4)",
                "the extension's words, the channel in them"
            );
            assert_eq!(l.content, "", "no id, no page");
        }
        _ => panic!(),
    }
    // a kept moment has an id: still no link on the row
    let kept = r##"{"type":"moment:spike","id":812,"platform":"twitch","channel":"c","rate":34}"##;
    match parse(kept) {
        Event::Chat(l) => {
            assert_eq!(l.content, "");
            // no baseline: the extension never says "usually ~0"
            assert!(l.note.unwrap().what.ends_with("(usually ~1)"));
        }
        _ => panic!(),
    }
    let raid = r##"{"type":"stream:raid","platform":"twitch","channel":"c",
        "target":"friend","viewers":500}"##;
    match parse(raid) {
        Event::Chat(l) => {
            assert_eq!(l.note.unwrap().what, "raided friend with 500 viewers");
        }
        _ => panic!(),
    }
}

#[test]
fn twitch_eventsub_subs_are_dropped_as_usernotice_dupes() {
    assert_eq!(
        parse(r#"{"type":"stream:sub","platform":"twitch","channel":"c","user":"u"}"#),
        Event::Ignore
    );
    assert_eq!(
        parse(
            r#"{"type":"stream:sub-gift","platform":"twitch","channel":"c","user":"u","count":5}"#
        ),
        Event::Ignore
    );
}

#[test]
fn kick_sub_events_use_system_text_with_fallbacks() {
    // live-captured shape: message is kick's own system sentence.
    let renewal = r##"{"type":"kick-sub-event","channel":"x_7","eventType":"renewal",
        "username":"slowlux","months":39,"message":"slowlux resubscribed for 39 months!"}"##;
    match parse(renewal) {
        Event::Chat(l) => {
            assert_eq!(l.platform, Platform::Kick);
            assert_eq!(l.user, "slowlux");
            let n = l.note.unwrap();
            assert_eq!(n.kind, NoteKind::Sub);
            assert_eq!(n.what, "resubscribed for 39 months!");
        }
        _ => panic!(),
    }
    let gift = r##"{"type":"kick-sub-event","channel":"c","eventType":"gift",
        "username":"rich","gifter":"rich","giftees":["a","b","c"],"message":""}"##;
    match parse(gift) {
        Event::Chat(l) => {
            let n = l.note.unwrap();
            assert_eq!(n.kind, NoteKind::Gift);
            assert_eq!(n.what, "gifted 3 subs");
        }
        _ => panic!(),
    }
    // the server's gift sentence names who got them (first five, then how many more): shown as it says
    let named = r##"{"type":"kick-sub-event","channel":"c","eventType":"gift","username":"rich",
        "gifter":"rich","giftees":["a","b","c","d","e","f","g"],
        "message":"rich gifted 7 subs to a, b, c, d, e and 2 more!"}"##;
    match parse(named) {
        Event::Chat(l) => {
            assert_eq!(l.user, "rich");
            assert_eq!(
                l.note.unwrap().what,
                "gifted 7 subs to a, b, c, d, e and 2 more!"
            );
        }
        _ => panic!(),
    }
    let kicks = r##"{"type":"kick-kicks-event","channel":"c","username":"fan",
        "amount":100,"giftName":"Kicks","message":"take it"}"##;
    match parse(kicks) {
        Event::Chat(l) => {
            let n = l.note.unwrap();
            assert_eq!(n.kind, NoteKind::Cheer);
            assert_eq!(n.what, "gifted 100 kicks (Kicks)!");
            assert_eq!(l.content, "take it");
        }
        _ => panic!(),
    }
}

#[test]
fn youtube_status_maps_to_connected_and_ended() {
    let conn = r##"{"type":"youtube:status","videoId":"vid123abc","status":"connected",
        "channelName":"N_streamer_1","title":"the best stream"}"##;
    match parse(conn) {
        Event::YtStatus {
            line: Some(l),
            video,
            status,
            key,
            owner,
            title,
        } => {
            assert_eq!(
                (video.as_str(), status.as_str(), key.as_str()),
                ("vid123abc", "connected", "vid123abc")
            );
            assert_eq!(
                (owner.as_str(), title.as_str()),
                ("N_streamer_1", "the best stream")
            );
            assert_eq!(l.platform, Platform::Youtube);
            assert_eq!(l.channel, "vid123abc");
            let n = l.note.unwrap();
            assert_eq!(n.kind, NoteKind::Notice);
            assert_eq!(n.what, "connected — N_streamer_1");
            assert_eq!(l.content, "the best stream");
        }
        _ => panic!(),
    }
    let ended = r#"{"type":"youtube:status","videoId":"vid123abc","status":"ended"}"#;
    match parse(ended) {
        Event::YtStatus { line: Some(l), .. } => {
            let n = l.note.unwrap();
            assert_eq!(n.kind, NoteKind::Offline);
            assert_eq!(n.what, "stream ended");
        }
        _ => panic!(),
    }
}

#[test]
fn a_handles_frames_come_back_under_its_key_not_its_video() {
    // the tab is a handle (any case); the server names back what it was subscribed with
    let chat = r#"{"type":"youtube:chat","videoId":"vid123abc","channelId":"@me_own","messages":[{"id":"a","user":"u","text":"hi"}]}"#;
    match parse(chat) {
        Event::Batch(es) => match &es[0] {
            Event::Chat(l) => assert_eq!(l.channel, "@me_own"),
            e => panic!("{e:?}"),
        },
        e => panic!("{e:?}"),
    }
    let replay = chat.replace(r#""channelId""#, r#""replay":true,"channelId""#);
    assert!(matches!(parse(&replay), Event::Backfill(l) if l[0].channel == "@me_own"));
    let del = r#"{"type":"youtube:delete","videoId":"vid123abc","channelId":"@me_own","messageIds":["a"]}"#;
    match parse(del) {
        Event::Batch(es) => {
            assert!(matches!(&es[0], Event::Delete { del, .. } if del.channel == "@me_own"))
        }
        e => panic!("{e:?}"),
    }
    let st = r#"{"type":"youtube:status","videoId":"vid123abc","channelId":"@me_own","status":"connected"}"#;
    assert!(
        matches!(parse(st), Event::YtStatus { key, video, .. } if key == "@me_own" && video == "vid123abc")
    );
}

#[test]
fn a_handle_that_is_not_live_says_so_in_its_own_tab() {
    let off = r#"{"type":"youtube:status","videoId":"","channelId":"@me_own","status":"not-live","error":"not live"}"#;
    match parse(off) {
        Event::YtStatus {
            key,
            video,
            status,
            line: Some(l),
            ..
        } => {
            assert_eq!(
                (key.as_str(), video.as_str(), status.as_str()),
                ("@me_own", "", "not-live")
            );
            assert_eq!(l.channel, "@me_own");
            let n = l.note.unwrap();
            assert_eq!(
                n.what,
                format!("{} (@me_own)", tr("proto.yt_not_live")),
                "the words, then the handle"
            );
            assert_eq!(
                n.kind,
                NoteKind::Quiet,
                "a feed's own word, not a stream event"
            );
        }
        e => panic!("{e:?}"),
    }
    let wait = r#"{"type":"youtube:status","videoId":"vid123abc","channelId":"@me_own","status":"upcoming"}"#;
    match parse(wait) {
        Event::YtStatus {
            video,
            status,
            line: Some(l),
            ..
        } => {
            assert_eq!((video.as_str(), status.as_str()), ("vid123abc", "upcoming"));
            assert_eq!(l.note.unwrap().what, tr("proto.yt_upcoming"));
        }
        e => panic!("{e:?}"),
    }
    let full = r#"{"type":"youtube:status","videoId":"","channelId":"@me_own","status":"no-slot"}"#;
    assert!(
        matches!(parse(full), Event::YtStatus { line: None, .. }),
        "no line, but the retry hears of it"
    );
    assert_eq!(
        parse(r#"{"type":"youtube:status","status":"connected"}"#),
        Event::Ignore
    );
}

#[test]
fn a_handle_subscribes_by_its_live_page_and_leaves_by_the_video_it_resolved_to() {
    let h = join(Platform::Youtube, "@Me_own");
    assert_eq!(h.len(), 1);
    assert!(
        h[0].contains(r#""url":"https://www.youtube.com/@Me_own/live""#),
        "{}",
        h[0]
    );
    assert!(h[0].contains(r#""channelId":"@me_own""#), "{}", h[0]);
    let uc = join(Platform::Youtube, "UCabcdefghijklmnopqrstuv");
    assert!(
        uc[0].contains("/channel/UCabcdefghijklmnopqrstuv/live"),
        "{}",
        uc[0]
    );
    assert_eq!(
        part_video("vid123abc"),
        r#"{"type":"youtube:unsubscribe","videoId":"vid123abc"}"#
    );
}

#[test]
fn headline_split_respects_word_boundaries() {
    let mut user = "a".to_string();
    assert_eq!(
        split_headline(&mut user, "announcement time"),
        "announcement time"
    );
    assert_eq!(user, "", "non-prefixed headline drops the actor");
    let mut user = "Ann".to_string();
    assert_eq!(split_headline(&mut user, "Ann subscribed!"), "subscribed!");
    assert_eq!(user, "Ann");
}

#[test]
fn timeout_durations_format_terse() {
    assert_eq!(fmt_secs(45), "45s");
    assert_eq!(fmt_secs(600), "10m");
    assert_eq!(fmt_secs(7200), "2h");
    assert_eq!(fmt_secs(86_400), "1d");
    assert_eq!(fmt_secs(90), "90s");
}

#[test]
fn the_send_frames_carry_the_send_id_only_when_there_is_one() {
    for f in [
        send_kick("c", "hi", 1, "tui-1"),
        send_youtube("v", "hi", 1, "tui-1"),
    ] {
        assert!(f.contains(r#""sendId":"tui-1""#), "{f}");
    }
    assert!(!send_kick("c", "hi", 1, "").contains("sendId"));
}

#[test]
fn send_youtube_frame_shape() {
    let f = send_youtube("vid123abc", "hi", 7, "");
    assert!(f.contains(r#""type":"chat:send_youtube""#));
    assert!(f.contains(r#""videoId":"vid123abc""#));
    assert!(f.contains(r#""reqId":"7""#));
}
#[test]
fn sender_ids_land_in_paint_space() {
    let tw = r#"{"type":"irc:message","channel":"c","message":{
        "username":"u","content":"x","userId":"12345"}}"#;
    let Event::Chat(l) = parse(tw) else { panic!() };
    assert_eq!(l.uid.as_deref(), Some("12345"));
    // kick ids overlap twitch's range — they never go bare
    let kick = r#"{"type":"kick-chat-message","data":{"channel":"c","username":"u",
        "content":"x","senderId":99}}"#;
    let Event::Chat(l) = parse(kick) else {
        panic!()
    };
    assert_eq!(l.uid.as_deref(), Some("kick_99"));
    let yt = r#"{"type":"youtube:chat","videoId":"v","replay":true,"messages":[
        {"user":"u","text":"x","authorChannelId":"UCabc-1"}]}"#;
    let Event::Backfill(ls) = parse(yt) else {
        panic!()
    };
    assert_eq!(ls[0].uid.as_deref(), Some("yt_UCabc-1"));
    let bad = r#"{"type":"irc:message","channel":"c","message":{
        "username":"u","content":"x","userId":"1,2"}}"#;
    let Event::Chat(l) = parse(bad) else { panic!() };
    assert_eq!(l.uid, None);
}

#[test]
fn color_and_cosmetic_pushes_parse() {
    let c = r##"{"type":"profile:color","userId":"7","usernames":["a"],"color":"#aabbcc"}"##;
    assert_eq!(
        parse(c),
        Event::Color {
            id: Some("7".into()),
            names: vec!["a".into()],
            color: "#aabbcc".into()
        }
    );
    let bad = r#"{"type":"profile:color","userId":"7","color":"red"}"#;
    assert_eq!(parse(bad), Event::Ignore);
    let names =
        r##"{"type":"profile:color","usernames":["MixedCase","kicker"],"color":"#010203"}"##;
    assert_eq!(
        parse(names),
        Event::Color {
            id: None,
            names: vec!["mixedcase".into(), "kicker".into()],
            color: "#010203".into()
        }
    );
    let empty = r##"{"type":"profile:color","usernames":[],"color":"#010203"}"##;
    assert_eq!(parse(empty), Event::Ignore);
    let ch = r#"{"type":"cosmetic:changed","ids":["7","kick_9","bad id"]}"#;
    assert_eq!(
        parse(ch),
        Event::Cosmetic(vec!["7".into(), "kick_9".into()])
    );
}

#[test]
fn a_live_dm_draws_the_emotes_that_came_with_it() {
    let d = special(
        r##"{"type":"dm:new","from_user_id":12,"from_display_name":"Cat","content":"hi Pog Old",
        "emote_refs":{"Pog":{"url":"https://cdn.hs/p.webp","provider":"7tv"},"Old":{"cw":true}}}"##,
    );
    let kind = |n: &str| d.line.emotes.iter().find(|e| e.name == n).map(|e| e.kind);
    assert_eq!(
        kind("Pog"),
        Some(emote::RefKind::Pick),
        "the sender's pick owns its word"
    );
    assert_eq!(
        kind("Old"),
        Some(emote::RefKind::Gone),
        "a take-down stays plain text"
    );
    // a twitch whisper has no refs on the wire, and a stray map on one is not read: twitch carries text only
    let w = special(
        r##"{"type":"whisper:new","from_twitch_login":"bob","content":"hi Pog",
        "emote_refs":{"Pog":{"url":"https://cdn.hs/p.webp"}}}"##,
    );
    assert!(w.line.emotes.is_empty());
}

#[test]
fn live_whispers_and_dms_remember_who_to_answer() {
    let w = special(
        r#"{"type":"whisper:new","from_twitch_id":"42","from_twitch_login":"Bob","from_display_name":"Bob","content":"hi"}"#,
    );
    let p = w.peer.unwrap();
    assert_eq!(
        (p.id.as_str(), p.login.as_str(), p.dm),
        ("42", "bob", false)
    );
    let d =
        special(r#"{"type":"dm:new","from_user_id":12,"from_display_name":"Cat","content":"yo"}"#);
    let p = d.peer.unwrap();
    assert_eq!((p.id.as_str(), p.name.as_str(), p.dm), ("12", "Cat", true));
    // no id in the frame: still shown, just not answerable by name
    let n = special(r#"{"type":"whisper:new","from_display_name":"Bob","content":"hi"}"#);
    assert!(n.peer.is_none());
}

fn dm_message(raw: &str) -> (String, SpecialLine) {
    match parse(raw) {
        Event::DmMessage { from, line, .. } => (from, line),
        e => panic!("expected a dm message, got {e:?}"),
    }
}

// the site's dm page sends through the thread route, which tells `dm:message` and never `dm:new`: a message
// in a thread is a dm row from its sender, under the id of the stored message
#[test]
fn a_dm_told_as_a_thread_message_is_a_row_from_its_sender() {
    let (from, d) = dm_message(
        r##"{"type":"dm:message","threadId":"4","message":{"id":"51","thread_id":"4","sender_id":"u_12",
        "content":"hi Pog","sender_username":"cat","sender_display_name":"Cat","sender_color":"#ff0000",
        "emote_refs":{"Pog":{"url":"https://cdn.hs/p.webp","provider":"7tv"}}}}"##,
    );
    assert_eq!(from, "u_12");
    assert_eq!(
        (d.tab, d.line.user.as_str(), d.line.content.as_str()),
        (TabKind::Whispers, "Cat", "hi Pog")
    );
    assert_eq!(d.line.id.as_deref(), Some("d51"));
    assert_eq!(d.line.color.as_deref(), Some("#ff0000"));
    assert_eq!(d.tags[0].kind, TagKind::Dm);
    assert_eq!(d.line.emotes.len(), 1);
    let p = d.peer.unwrap();
    assert_eq!(
        (p.id.as_str(), p.login.as_str(), p.name.as_str(), p.dm),
        ("u_12", "cat", "Cat", true)
    );
    // the older route tells the same message as `dm:new` too: both rows carry one id
    let n = special(
        r#"{"type":"dm:new","id":"51","from_user_id":"u_12","from_display_name":"Cat","content":"hi Pog"}"#,
    );
    assert_eq!(n.line.id, d.line.id);
}

#[test]
fn a_thread_message_with_no_sender_row_or_words_is_nothing() {
    for raw in [
        r#"{"type":"dm:message","threadId":"4"}"#,
        r#"{"type":"dm:message","message":{"sender_id":"u_1","content":"x","sender_username":"a"}}"#,
        r#"{"type":"dm:message","message":{"id":"1","content":"x","sender_username":"a"}}"#,
        r#"{"type":"dm:message","message":{"id":"1","sender_id":"u_1","sender_username":"a"}}"#,
        r#"{"type":"dm:message","message":{"id":"1","sender_id":"u_1","content":"  ","sender_username":"a"}}"#,
        r#"{"type":"dm:message","message":{"id":"1","sender_id":"u_1","content":"x"}}"#,
    ] {
        assert_eq!(parse(raw), Event::Ignore, "{raw}");
    }
}

#[test]
fn a_deleted_dm_names_the_row_it_was() {
    assert_eq!(
        parse(r#"{"type":"dm:message-deleted","threadId":"4","messageId":"51"}"#),
        Event::DmGone("d51".into())
    );
    assert_eq!(
        parse(r#"{"type":"dm:message-deleted","threadId":"4"}"#),
        Event::Ignore
    );
}

#[test]
fn the_sign_in_answer_names_who_this_socket_is() {
    assert_eq!(
        parse(r#"{"type":"authenticated","userId":"u_9"}"#),
        Event::Batch(vec![Event::Auth(true), Event::Me("u_9".into())])
    );
    assert_eq!(parse(r#"{"type":"authenticated"}"#), Event::Auth(true));
}

fn echo(raw: &str) -> crate::social::Echo {
    match parse(raw) {
        Event::Echo(e) => e,
        e => panic!("expected an echo, got {e:?}"),
    }
}

// your own whisper or dm, said on the site or another device (or here: the server echoes it to every socket of
// yours), names the person by id alone; a dm keeps the picks it was sent with, a twitch whisper none
#[test]
fn a_send_of_yours_is_an_echo_naming_the_person_by_id() {
    let w = echo(
        r##"{"type":"whisper:sent","id":91,"from_twitch_id":"1","to_twitch_id":"42","content":"hey\u0007 you",
        "created_at":"2026-12-13T10:00:00.000Z","emote_refs":{"Pog":{"url":"https://cdn.hs/p.webp"}}}"##,
    );
    assert_eq!((w.dm, w.to.as_str(), w.id.as_str()), (false, "42", "91"));
    assert_eq!(w.content, "hey you");
    assert_eq!(w.at, crate::iso::parse("2026-12-13T10:00:00.000Z").unwrap());
    assert!(w.emotes.is_empty(), "twitch carries text only");
    let d = echo(
        r##"{"type":"dm:sent","id":"9","from_user_id":"5","to_user_id":"7","content":"hi Pog",
        "emote_refs":{"Pog":{"url":"https://cdn.hs/p.webp","provider":"7tv"}}}"##,
    );
    assert_eq!((d.dm, d.to.as_str(), d.id.as_str()), (true, "7", "9"));
    assert_eq!(d.emotes.len(), 1);
    // nothing without an id of the row, an id of the person, or words
    for raw in [
        r#"{"type":"whisper:sent","to_twitch_id":"42","content":"x"}"#,
        r#"{"type":"whisper:sent","id":3,"content":"x"}"#,
        r#"{"type":"whisper:sent","id":3,"to_twitch_id":"4 2","content":"x"}"#,
        r#"{"type":"whisper:sent","id":3,"to_twitch_id":"42","content":"  "}"#,
        r#"{"type":"dm:sent","id":3,"content":"x"}"#,
        r#"{"type":"dm:sent","to_user_id":"7","content":"x"}"#,
        r#"{"type":"dm:sent","id":3,"to_user_id":"7"}"#,
    ] {
        assert_eq!(parse(raw), Event::Ignore, "{raw}");
    }
}

#[test]
fn a_backlog_is_the_rooms_lines_as_replays_and_nothing_else() {
    let ev = parse(
        r##"{"type":"irc:backlog","channel":"x_7","messages":[
        {"type":"privmsg","id":"a","username":"amy","content":"hi","timestamp":1700000050000},
        {"type":"usernotice","id":"b","subType":"resub","username":"bob","displayName":"Bob","systemMessage":"Bob subscribed at Tier 1.","timestamp":1700000051000},
        {"type":"clearmsg","id":"c","targetMsgId":"a"},
        {"type":"roomstate","slow":5},
        {"type":"privmsg","id":"d","username":"cy","content":"yo","timestamp":1700000052000}]}"##,
    );
    let Event::Backfill(lines) = ev else {
        panic!("a backlog is a backfill")
    };
    let said: Vec<_> = lines
        .iter()
        .map(|l| (l.id.as_deref(), l.channel.as_str()))
        .collect();
    assert_eq!(
        said,
        [(Some("a"), "x_7"), (Some("b"), "x_7"), (Some("d"), "x_7")]
    );
    assert_eq!(
        lines[0].extra.said_ms, 1_700_000_050_000,
        "it keeps when it was said"
    );
    // an answer with no messages, or none that are lines, is an empty backfill
    assert_eq!(
        parse(r#"{"type":"irc:backlog","channel":"x_7"}"#),
        Event::Backfill(vec![])
    );
    // the ask is one frame per room
    assert_eq!(
        serde_json::from_str::<Value>(&resume("x_7", 5)).unwrap(),
        json!({"type":"irc:resume","channel":"x_7","since":5})
    );
}

const XMAS: &str = "01FNXTBTSR0001BCZZ99DVHQN2";

fn refs_of(raw: &str) -> Vec<emote::Emote> {
    match parse(raw) {
        Event::Refs { emotes, .. } => emotes,
        e => panic!("expected refs, got {e:?}"),
    }
}

// the picks a heatsync send was filed with, told to the room by the message id of the line: a third-party
// picture is made here from its provider and id, never fetched from what the frame says
#[test]
fn chat_refs_are_the_lines_picks_with_pictures_made_from_their_ids() {
    let raw = format!(
        r##"{{"type":"chat:refs","platform":"twitch","channel":"NL_Demo1","messageId":"m-1","refs":{{
        "YEPPERS":{{"p":"7tv","id":"{XMAS}","z":true,"a":true,"url":"https://evil.example/x.png"}}}}}}"##
    );
    let Event::Refs {
        platform,
        channel,
        id,
        emotes,
    } = parse(&raw)
    else {
        panic!("refs")
    };
    assert_eq!(
        (platform, channel.as_str(), id.as_str()),
        (Platform::Twitch, "nl_demo1", "m-1")
    );
    let e = &emotes[0];
    assert_eq!(e.url, format!("https://cdn.7tv.app/emote/{XMAS}/1x.webp"));
    assert_eq!(
        (e.kind, e.zero_width, e.animated, e.id.as_str()),
        (emote::RefKind::Pick, true, true, XMAS)
    );
}

#[test]
fn a_taken_down_or_flagged_pick_is_a_plain_word_and_a_bad_one_is_nothing() {
    let e = refs_of(
        r##"{"type":"chat:refs","platform":"kick","channel":"k","messageId":"1","refs":{
        "Gone":{"p":"hs","id":"9","gone":true},
        "Spicy":{"p":"7tv","id":"01FNXTBTSR0001BCZZ99DVHQN2","cw_cats":["nsfw"]},
        "BadId":{"p":"7tv","id":"../../x"},
        "Odd":{"p":"tiktok","id":"1"},
        "bad name":{"p":"7tv","id":"01FNXTBTSR0001BCZZ99DVHQN2"},
        "Mine":{"p":"hs","id":"h1","url":"https://heatsync.org/uploads/a.webp"},
        "Theirs":{"p":"hs","id":"h2","url":"https://evil.example/uploads/a.webp"}}}"##,
    );
    let kinds: Vec<_> = e.iter().map(|e| (e.name.as_str(), e.kind)).collect();
    assert!(kinds.contains(&("Gone", emote::RefKind::Gone)));
    assert!(kinds.contains(&("Spicy", emote::RefKind::Gone)));
    assert!(kinds.contains(&("Mine", emote::RefKind::Pick)));
    assert_eq!(
        e.len(),
        3,
        "the bad id, provider, name and host are dropped: {kinds:?}"
    );
    for raw in [
        r#"{"type":"chat:refs","platform":"mixer","channel":"c","messageId":"1","refs":{"A1":{"p":"7tv","id":"x"}}}"#,
        r#"{"type":"chat:refs","platform":"twitch","channel":"","messageId":"1","refs":{}}"#,
        r#"{"type":"chat:refs","platform":"twitch","channel":"c","refs":{}}"#,
        r#"{"type":"chat:refs","platform":"twitch","channel":"c","messageId":"1","refs":{}}"#,
        r#"{"type":"chat:refs","platform":"twitch","channel":"c","messageId":"1","refs":"x"}"#,
    ] {
        assert_eq!(parse(raw), Event::Ignore, "{raw}");
    }
}

#[test]
fn a_senders_broadcast_word_is_their_pick_if_its_picture_is_clean_and_on_an_emote_host() {
    let ok = format!(
        r##"{{"type":"emote:broadcast","username":"Bob","emoteName":"KEKW","emoteData":{{
        "url":"https://cdn.7tv.app/emote/{XMAS}/2x.webp","provider":"7tv","animated":true,"nsfw":false}}}}"##
    );
    let Event::SenderPick { login, pick } = parse(&ok) else {
        panic!("a pick")
    };
    assert_eq!((login.as_str(), pick.name.as_str()), ("bob", "KEKW"));
    assert_eq!(pick.kind, emote::RefKind::Pick);
    assert!(pick.animated);
    for bad in [
        r#"{"type":"emote:broadcast","username":"bob","emoteName":"KEKW","emoteData":{"url":"https://cdn.7tv.app/emote/a/1x.webp","nsfw":true}}"#,
        r#"{"type":"emote:broadcast","username":"bob","emoteName":"KEKW","emoteData":{"url":"https://cdn.7tv.app/emote/a/1x.webp","cw_cats":["gore"]}}"#,
        r#"{"type":"emote:broadcast","username":"bob","emoteName":"KEKW","emoteData":{"url":"https://evil.example/a.png"}}"#,
        r#"{"type":"emote:broadcast","username":"bob","emoteName":"KEKW","emoteData":{"url":"https://cdn.7tv.app.evil.example/a.png"}}"#,
        r#"{"type":"emote:broadcast","username":"bob","emoteName":"KEKW","emoteData":{"url":"https://user@cdn.7tv.app/a.png"}}"#,
        r#"{"type":"emote:broadcast","username":"bob","emoteName":"a b","emoteData":{"url":"https://cdn.7tv.app/emote/a/1x.webp"}}"#,
        r#"{"type":"emote:broadcast","username":"","emoteName":"KEKW","emoteData":{"url":"https://cdn.7tv.app/emote/a/1x.webp"}}"#,
        r#"{"type":"emote:broadcast","username":"bob","emoteName":"KEKW"}"#,
    ] {
        assert_eq!(parse(bad), Event::Ignore, "{bad}");
    }
}

// an emote unblocked on another device, or the account's blocks cleared, tell this one
#[test]
fn an_unblock_or_a_clear_on_another_device_is_read() {
    assert_eq!(
        parse(r#"{"type":"emote:unblocked","hash":"01FNXTBTSR0001BCZZ99DVHQN2"}"#),
        Event::EmoteUnblocked("01FNXTBTSR0001BCZZ99DVHQN2".into())
    );
    assert_eq!(
        parse(r#"{"type":"emote:blocks-cleared"}"#),
        Event::EmoteBlocksCleared
    );
    for bad in [
        r#"{"type":"emote:unblocked"}"#,
        r#"{"type":"emote:unblocked","hash":""}"#,
        r#"{"type":"emote:unblocked","hash":"a\nb"}"#,
        r#"{"type":"emote:unblocked","hash":7}"#,
    ] {
        assert_eq!(parse(bad), Event::Ignore, "{bad}");
    }
}

// the account keeps a youtube handle bare (the extension and the site write it that way): it reads as a
// handle even at the length of a video id, and a channel id or a url is left alone
#[test]
fn a_bare_youtube_value_in_the_accounts_list_is_a_handle() {
    let uc = "UCabcdefghijklmnopqrstuv";
    let e = parse(&format!(
        r#"{{"type":"multichat:config","channels":[
        {{"id":"a","twitch":"nl_demo1","youtube":"examplename"}},
        {{"id":"b","youtube":"me_own"}},
        {{"id":"c","youtube":"{uc}"}},
        {{"id":"d","youtube":"https://www.youtube.com/@x/live"}}]}}"#
    ));
    let Event::Tabs { tabs, .. } = e else {
        panic!("{e:?}")
    };
    let yt = |i: usize| {
        tabs[i]
            .iter()
            .find(|(p, _)| *p == Platform::Youtube)
            .unwrap()
            .1
            .clone()
    };
    assert_eq!(yt(0), "@examplename");
    assert_eq!(yt(1), "@me_own");
    assert_eq!(yt(2), uc);
    assert_eq!(yt(3), "https://www.youtube.com/@x/live");
}

// the account's saved tab list: each entry is its channels in order, through the one tab rule
#[test]
fn the_accounts_tab_list_is_read_as_channels_through_the_tab_rule() {
    let e = parse(
        r#"{"type":"multichat:config","rev":7,"channels":[
        {"id":"x_7","twitch":"X_7","kick":"x_7"},
        {"id":"yt-1","youtube":"@SomeName","more":[{"twitch":"P_strm_1"},{"kick":"t_demo_room_1"},{"twitch":"x_7"}]},
        {"id":"x","twitch":"has space"},
        {"id":"","twitch":"nope"},
        {"id":"n","twitch":7},
        {"id":"empty"},
        "junk"]}"#,
    );
    let Event::Tabs { tabs, rev, .. } = e else {
        panic!("{e:?}")
    };
    assert_eq!(rev, Some(7.0));
    assert_eq!(
        tabs,
        vec![
            vec![
                (Platform::Twitch, "x_7".to_string()),
                (Platform::Kick, "x_7".to_string())
            ],
            vec![
                (Platform::Youtube, "@SomeName".to_string()),
                (Platform::Twitch, "p_strm_1".to_string()),
                (Platform::Kick, "t_demo_room_1".to_string()),
                (Platform::Twitch, "x_7".to_string()),
            ],
        ],
        "a bad name, a missing id, a leg that is not text and an empty entry are left out"
    );
    assert_eq!(parse(r#"{"type":"multichat:none"}"#), Event::TabsNone);
    // not a list: dropped whole
    for bad in [
        r#"{"type":"multichat:config","channels":"x_7"}"#,
        r#"{"type":"multichat:config"}"#,
    ] {
        assert_eq!(parse(bad), Event::Ignore, "{bad}");
    }
}

#[test]
fn the_tab_list_is_bounded_and_a_pull_frame_asks_for_an_answer_only_when_told() {
    let many: Vec<String> = (0..80)
        .map(|i| format!(r#"{{"id":"c{i}","twitch":"chan{i}"}}"#))
        .collect();
    let e = parse(&format!(
        r#"{{"type":"multichat:config","channels":[{}]}}"#,
        many.join(",")
    ));
    let Event::Tabs { tabs, rev, .. } = e else {
        panic!("{e:?}")
    };
    assert_eq!((tabs.len(), rev), (50, None), "the server's own cap");
    let big = "a".repeat(3000);
    let e = parse(&format!(
        r#"{{"type":"multichat:config","channels":[{{"id":"b","twitch":"x","note":"{big}"}}]}}"#
    ));
    assert_eq!(
        e,
        Event::Tabs {
            tabs: vec![],
            raw: vec![],
            rev: None
        },
        "an entry past 2 kB is dropped"
    );
    assert_eq!(tab_pull(true), r#"{"answer":true,"type":"multichat:pull"}"#);
    assert_eq!(
        tab_pull(false),
        r#"{"answer":false,"type":"multichat:pull"}"#
    );
}

#[test]
fn every_stream_frame_names_the_switch_that_holds_it_and_chat_names_none() {
    use crate::events::Switch;
    let held = |raw: &str| match parse(raw) {
        Event::Chat(l) => l.extra.event,
        e => panic!("{e:?}"),
    };
    for (raw, sw) in [
        (
            r#"{"type":"stream:online","platform":"twitch","channel":"c","game":"g"}"#,
            Some(Switch::Online),
        ),
        (
            r#"{"type":"follow:stream:online","platform":"kick","channel":"c"}"#,
            Some(Switch::Online),
        ),
        (
            r#"{"type":"stream:offline","platform":"twitch","channel":"c"}"#,
            Some(Switch::Offline),
        ),
        (
            r#"{"type":"stream:update","platform":"twitch","channel":"c","game":"b","prevGame":"a"}"#,
            Some(Switch::Game),
        ),
        (
            r#"{"type":"stream:raid","platform":"twitch","channel":"c","target":"t"}"#,
            Some(Switch::Raid),
        ),
        (
            r#"{"type":"stream:redeem","platform":"twitch","channel":"c","user":"u","title":"t"}"#,
            Some(Switch::Redeem),
        ),
        (
            r#"{"type":"moment:spike","platform":"twitch","channel":"c","rate":9}"#,
            Some(Switch::Spike),
        ),
        (
            r#"{"type":"kick-sub-event","channel":"c","username":"u","eventType":"new","message":"u subscribed"}"#,
            Some(Switch::Sub),
        ),
        (
            r#"{"type":"kick-kicks-event","channel":"c","username":"u","amount":5}"#,
            Some(Switch::Sub),
        ),
        (
            r#"{"type":"stream:hype-start","platform":"twitch","channel":"c","level":1}"#,
            Some(Switch::Hype),
        ),
        (
            r#"{"type":"stream:hype-end","platform":"twitch","channel":"c","level":2}"#,
            Some(Switch::Hype),
        ),
        (
            r#"{"type":"stream:hype-progress","platform":"twitch","channel":"c","level":2,"percent":40}"#,
            Some(Switch::Hype),
        ),
        (
            r#"{"type":"stream:shoutout","platform":"twitch","channel":"c","dir":"out","user":"Beta","viewers":9}"#,
            Some(Switch::Raid),
        ),
        // no switch holds a chat line
        (
            r#"{"type":"kick-chat-message","data":{"channel":"c","username":"u","content":"hi","id":"1"}}"#,
            None,
        ),
    ] {
        assert_eq!(held(raw), sw, "{raw}");
    }
}

#[test]
fn each_youtube_event_names_its_switch_and_a_plain_line_or_a_redeemed_gift_names_none() {
    use crate::events::Switch;
    let raw = r##"{"type":"youtube:chat","videoId":"v","messages":[
        {"user":"a","text":"hi"},
        {"type":"superchat","user":"b","text":"x","amount":"$5.00"},
        {"type":"supersticker","user":"c","text":"","amount":"$2.00"},
        {"type":"membership","user":"d","text":"","systemMsg":"Welcome to Channel!"},
        {"type":"membership","user":"e","text":"","systemMsg":"Member for 6 months"},
        {"type":"membership","user":"f","text":"","systemMsg":"f: 2 years"},
        {"type":"membership","user":"g","text":""},
        {"type":"giftpurchase","user":"h","text":"","systemMsg":"h gifted 5 memberships"},
        {"type":"giftredemption","user":"i","text":"","systemMsg":"i was gifted a membership"},
        {"type":"gift","user":"j","text":"","systemMsg":"j sent Treat"},
        {"type":"poll","user":"","text":"","systemMsg":"poll: tacos or pizza? — tacos / pizza"},
        {"type":"mode","user":"","text":"","systemMsg":"Slow mode is on"}]}"##;
    let Event::Batch(lines) = parse(raw) else {
        panic!("a batch");
    };
    let held: Vec<_> = lines
        .iter()
        .map(|e| match e {
            Event::Chat(l) => l.extra.event,
            e => panic!("{e:?}"),
        })
        .collect();
    assert_eq!(
        held,
        [
            None,
            Some(Switch::YtSuperchat),
            Some(Switch::YtSupersticker),
            Some(Switch::YtMembership),
            Some(Switch::YtMilestone),
            Some(Switch::YtMilestone),
            Some(Switch::YtMembership),
            Some(Switch::YtGifts),
            None,
            Some(Switch::YtGifts),
            Some(Switch::Poll),
            None,
        ]
    );
}

#[test]
fn a_twitch_poll_and_prediction_are_notes_in_the_streamers_room_each_with_its_switch() {
    use crate::events::Switch;
    let one = |raw: &str| match parse(raw) {
        Event::Chat(l) => l,
        e => panic!("{e:?}"),
    };
    let poll = one(
        r##"{"type":"stream:poll","platform":"twitch","channel":"Alpha","phase":"begin","id":"p1","message":"poll: best pizza? — pepperoni / cheese"}"##,
    );
    assert_eq!(
        (poll.platform, poll.channel.as_str()),
        (Platform::Twitch, "Alpha")
    );
    let n = poll.note.expect("a note");
    assert_eq!(
        (n.kind, n.what.as_str()),
        (NoteKind::Notice, "poll: best pizza? — pepperoni / cheese")
    );
    assert_eq!(poll.extra.event, Some(Switch::Poll));
    let pred = one(
        r##"{"type":"stream:prediction","platform":"twitch","channel":"alpha","phase":"end","id":"r1","message":"prediction result: win? — no won"}"##,
    );
    assert_eq!(
        pred.note.expect("a note").what,
        "prediction result: win? — no won"
    );
    assert_eq!(pred.extra.event, Some(Switch::Pred));
}

#[test]
fn a_poll_frame_with_no_words_no_room_or_no_platform_draws_nothing() {
    for raw in [
        r##"{"type":"stream:poll","platform":"twitch","channel":"alpha","message":""}"##,
        r##"{"type":"stream:poll","platform":"twitch","channel":"alpha"}"##,
        r##"{"type":"stream:poll","platform":"twitch","channel":"","message":"poll: x"}"##,
        r##"{"type":"stream:prediction","channel":"alpha","message":"prediction: x"}"##,
        r##"{"type":"stream:prediction","platform":"myspace","channel":"alpha","message":"prediction: x"}"##,
    ] {
        assert!(matches!(parse(raw), Event::Ignore), "{raw}");
    }
}

#[test]
fn a_youtube_poll_and_a_room_mode_change_are_notes_with_their_own_words() {
    let raw = r##"{"type":"youtube:chat","videoId":"v","messages":[
        {"id":"poll-1","type":"poll","user":"","text":"","systemMsg":"poll: tacos or pizza? — tacos / pizza"},
        {"id":"m","type":"mode","user":"","text":"","systemMsg":"Slow mode is on — Viewers can post every 30 seconds"},
        {"id":"x","type":"mode","user":"","text":""}]}"##;
    let Event::Batch(es) = parse(raw) else {
        panic!("a batch")
    };
    let rows: Vec<(String, NoteKind, String)> = es
        .into_iter()
        .map(|e| match e {
            Event::Chat(l) => {
                let n = l.note.expect("a note");
                (l.user, n.kind, n.what)
            }
            e => panic!("{e:?}"),
        })
        .collect();
    assert_eq!(
        rows,
        [
            (
                String::new(),
                NoteKind::Notice,
                "poll: tacos or pizza? — tacos / pizza".into()
            ),
            (
                String::new(),
                NoteKind::Mode,
                "Slow mode is on — Viewers can post every 30 seconds".into()
            ),
        ],
        "a mode change with no words draws no row"
    );
}

#[test]
fn a_youtube_jewel_gift_and_a_giving_donation_are_gift_notes_even_with_no_name() {
    let raw = r##"{"type":"youtube:chat","videoId":"v","messages":[
        {"id":"a","type":"gift","user":"zed","text":"","systemMsg":"zed sent Treat"},
        {"id":"b","type":"gift","user":"amy","text":"","systemMsg":"amy donated $5.00 to Chain of Hope Kc"},
        {"id":"c","type":"gift","user":"","text":"","systemMsg":"Anonymous donated $50.00 to Chain of Hope Kc"},
        {"id":"d","type":"gift","user":"nobody","text":""}]}"##;
    let Event::Batch(es) = parse(raw) else {
        panic!("a batch")
    };
    let rows: Vec<(String, NoteKind, String)> = es
        .into_iter()
        .map(|e| match e {
            Event::Chat(l) => {
                let n = l.note.expect("a note");
                (l.user, n.kind, n.what)
            }
            e => panic!("{e:?}"),
        })
        .collect();
    assert_eq!(
        rows,
        [
            ("zed".into(), NoteKind::Gift, "sent Treat".into()),
            (
                "amy".into(),
                NoteKind::Gift,
                "donated $5.00 to Chain of Hope Kc".into()
            ),
            (
                String::new(),
                NoteKind::Gift,
                "Anonymous donated $50.00 to Chain of Hope Kc".into()
            ),
        ],
        "a gift with no words draws no row"
    );
}

#[test]
fn a_youtube_lines_role_badges_reach_the_row_and_an_unbadged_line_has_none() {
    use crate::BadgeKind as K;
    let raw = r#"{"type":"youtube:chat","videoId":"v","messages":[
        {"id":"a","user":"boss","text":"hi","badges":[{"name":"broadcaster","version":"1"},{"name":"verified","version":"1"}]},
        {"id":"b","user":"mod","text":"hi","badges":[{"name":"moderator","version":"1"},{"name":"member","version":"1","url":"https://yt3.example/x","title":"member (6 months)"}]},
        {"id":"c","user":"new","type":"membership","text":"","systemMsg":"new became a member","badges":[{"name":"member","version":"1"}]},
        {"id":"d","user":"plain","text":"hi"}]}"#;
    let Event::Batch(es) = parse(raw) else {
        panic!("a batch")
    };
    let kinds: Vec<Vec<K>> = es
        .into_iter()
        .map(|e| match e {
            Event::Chat(l) => l.badges.iter().map(|b| b.kind).collect(),
            e => panic!("{e:?}"),
        })
        .collect();
    assert_eq!(
        kinds,
        vec![
            vec![K::Broadcaster, K::Verified],
            vec![K::Moderator, K::Member],
            vec![K::Member],
            vec![],
        ]
    );
}

#[test]
fn a_held_message_and_its_settling_are_read_and_junk_is_not() {
    use crate::modpanel::lists::Row;
    assert_eq!(
        parse(
            r#"{"type":"automod:hold","broadcasterLogin":"Room","msgId":"m1","senderLogin":"bob",
            "text":"hi","category":"swearing","level":2}"#
        ),
        Event::Held {
            room: "room".into(),
            row: Row {
                id: "m1".into(),
                text: "bob: hi".into(),
                meta: "swearing 2".into()
            }
        }
    );
    assert_eq!(
        parse(
            r#"{"type":"automod:update","broadcasterLogin":"Room","msgId":"m1","status":"approved"}"#
        ),
        Event::HeldSettled {
            room: "room".into(),
            id: "m1".into()
        }
    );
    for bad in [
        r#"{"type":"automod:hold","msgId":"../x"}"#,
        r#"{"type":"automod:hold"}"#,
        r#"{"type":"automod:update"}"#,
        r#"{"type":"automod:update","msgId":"a b"}"#,
    ] {
        assert_eq!(parse(bad), Event::Ignore, "{bad}");
    }
}

// the frame says what thread a message is in: a thread of two names the other member, a group says so and may
// carry its name, and a frame that says neither (an older server) is `Unknown`
#[test]
fn a_thread_message_says_whether_it_is_a_group_and_whom_it_is_between() {
    let place = |m: &str| match parse(&format!(
        r#"{{"type":"dm:message","threadId":"4","message":{{"id":"51","sender_id":"u_12","content":"hi","sender_username":"cat",{m}}}}}"#
    )) {
        Event::DmMessage { place, line, .. } => (place, line),
        e => panic!("{e:?}"),
    };
    let (p, _) = place(r#""is_group":false,"to_user_id":"u_9","thread_name":null"#);
    assert_eq!(
        p,
        DmPlace::Direct {
            to: Some("u_9".into()),
            thread: Some("4".into())
        },
        "the frame's thread id is carried"
    );
    let (p, _) = place(r#""is_group":false"#);
    assert_eq!(
        p,
        DmPlace::Direct {
            to: None,
            thread: Some("4".into())
        }
    );
    let (p, line) = place(r#""is_group":true,"to_user_id":null,"thread_name":"the crew""#);
    assert_eq!(
        p,
        DmPlace::Group {
            name: Some("the crew".into()),
            thread: Some("4".into())
        }
    );
    assert_eq!(line.tags[0].kind, TagKind::Group);
    assert!(
        line.tags[0].text.contains("the crew"),
        "{}",
        line.tags[0].text
    );
    assert!(
        line.peer.is_none(),
        "a group is no one person to answer or learn"
    );
    let (p, line) = place(r#""is_group":true,"thread_name":null"#);
    assert_eq!(
        p,
        DmPlace::Group {
            name: None,
            thread: Some("4".into())
        }
    );
    assert_eq!(line.tags[0].kind, TagKind::Group);
    let (p, line) = place(r#""x":1"#);
    assert_eq!(p, DmPlace::Unknown);
    assert_eq!(line.tags[0].kind, TagKind::Dm, "no field: as it was");
}

// a kick frame carries the relay's own count of the room's lines; a frame without one has none
#[test]
fn a_kick_line_carries_the_relays_count_when_the_frame_has_one() {
    let with = r#"{"type":"kick-chat-message","_seq":41,"_ch":"kick/c","data":{"channel":"c","username":"u","content":"hi","id":"1"}}"#;
    let without = r#"{"type":"kick-chat-message","data":{"channel":"c","username":"u","content":"hi","id":"1"}}"#;
    let ring = |raw: &str| match parse(raw) {
        Event::Chat(l) => l.extra.ring,
        other => panic!("not a line: {other:?}"),
    };
    assert_eq!(ring(with), 41);
    assert_eq!(ring(without), 0);
}

#[test]
fn a_kick_notice_carries_the_id_and_time_its_live_frame_does() {
    let live = r##"{"type":"kick-sub-event","channel":"x_7","id":"kn-1","timestamp":1700000050000,
        "eventType":"new","username":"amy","message":"amy subscribed!"}"##;
    let Event::Chat(l) = parse(live) else {
        panic!("a chat line")
    };
    assert_eq!(l.id.as_deref(), Some("kn-1"));
    assert_eq!(
        (l.extra.ts, l.extra.said_ms),
        (1_700_000_050, 1_700_000_050_000)
    );
    let kicks = r##"{"type":"kick-kicks-event","channel":"x_7","id":"kn-2","timestamp":1700000060000,
        "username":"cy","amount":5}"##;
    let Event::Chat(k) = parse(kicks) else {
        panic!("a chat line")
    };
    assert_eq!(k.id.as_deref(), Some("kn-2"));
}

#[test]
fn a_kick_rooms_notices_frame_is_a_backfill_of_the_lines_its_live_frames_draw() {
    let raw = r##"{"type":"kick-notices-backfill","channel":"x_7","notices":[
        {"type":"kick-sub-event","channel":"x_7","id":"kn-1","timestamp":1700000050000,"eventType":"renewal","months":3,"username":"bo","message":"bo resubscribed for 3 months!"},
        {"type":"kick-kicks-event","channel":"other","id":"kn-2","timestamp":1700000060000,"username":"cy","amount":100,"message":"take\u0007 it"},
        {"type":"kick-ban","channel":"x_7","id":"kn-3"},
        "junk",
        {"type":"kick-sub-event","channel":"x_7","id":"kn-4","timestamp":1700000070000,"eventType":"gift","username":"di","message":""}]}"##;
    let Event::Backfill(ls) = parse(raw) else {
        panic!("a backfill")
    };
    assert_eq!(
        ls.iter().map(|l| l.id.clone().unwrap()).collect::<Vec<_>>(),
        ["kn-1", "kn-2", "kn-4"],
        "a type it does not read and a non-object are skipped, the order is the relay's"
    );
    assert_eq!(
        ls[0].note.as_ref().unwrap().what,
        "resubscribed for 3 months!"
    );
    assert_eq!(ls[0].extra.ts, 1_700_000_050);
    assert_eq!(
        ls[1].channel, "x_7",
        "the frame's room, not a notice's own claim"
    );
    assert_eq!(ls[1].content, "take it", "a stranger's text is cleaned");
    assert_eq!(ls[2].note.as_ref().unwrap().what, "gifted a sub");
    // no notices, or none that read: an empty backfill, never a failure
    assert_eq!(
        parse(r#"{"type":"kick-notices-backfill","channel":"x_7"}"#),
        Event::Backfill(vec![])
    );
}

#[test]
fn a_kick_rooms_notices_frame_is_capped() {
    let one = r#"{"type":"kick-kicks-event","channel":"c","username":"u","amount":1}"#;
    let raw = format!(
        r#"{{"type":"kick-notices-backfill","channel":"c","notices":[{}]}}"#,
        vec![one; 150].join(",")
    );
    let Event::Backfill(ls) = parse(&raw) else {
        panic!("a backfill")
    };
    assert_eq!(ls.len(), 100);
}

#[test]
fn a_feed_post_that_quotes_another_carries_its_author_and_first_line() {
    let row = |q: &str| {
        let raw = format!(r#"{{"base36_id":"p1","content":"agreed","username":"bo"{q}}}"#);
        feed_row(&serde_json::from_str(&raw).unwrap())
            .unwrap()
            .line
            .extra
            .quote
    };
    assert_eq!(
        row(
            r#","quoted_message":{"base36_id":"k3","username":"amy","content":"\n  first line here\nsecond"}"#
        ),
        Some(("amy".into(), "first line here".into())),
        "the first line with something on it"
    );
    // the display name stands in for a missing username; control bytes never get through; the line is cut
    let long = "x".repeat(300);
    let q = row(&format!(
        r#","quoted_message":{{"display_name":"Amy\u001b[31m","content":"{long}"}}"#
    ))
    .unwrap();
    assert_eq!(q.0, "Amy[31m");
    assert_eq!(q.1.chars().count(), 120);
    // an anonymous post has no name: the line reads without one
    assert_eq!(
        row(r#","quoted_message":{"user_id":null,"content":"hm"}"#),
        Some((String::new(), "hm".into()))
    );
    // gone, hidden or blocked: the server leaves the object off, or sends null — and one with nothing to
    // read is no quote
    assert_eq!(row(""), None);
    assert_eq!(row(r#","quoted_message":null"#), None);
    assert_eq!(row(r#","quoted_message":"nope""#), None);
    assert_eq!(row(r#","quoted_message":{"content":"  \n "}"#), None);
}

#[test]
fn a_thread_id_a_path_cannot_carry_is_no_thread() {
    for id in [r#""threadId":"../x""#, r#""threadId":"a b""#, r#""x":1"#] {
        let Event::DmMessage { place, .. } = parse(&format!(
            r#"{{"type":"dm:message",{id},"message":{{"id":"51","sender_id":"u_12","content":"hi","sender_username":"cat","is_group":false}}}}"#
        )) else {
            panic!("a dm")
        };
        assert_eq!(
            place,
            DmPlace::Direct {
                to: None,
                thread: None
            },
            "{id}"
        );
    }
}

#[test]
fn a_typing_frame_names_who_is_typing() {
    assert_eq!(
        parse(r#"{"type":"dm:typing","threadId":"4","userId":"u_12"}"#),
        Event::DmTyping("u_12".into())
    );
    // a numeric id is read as the site writes it
    assert_eq!(
        parse(r#"{"type":"dm:typing","threadId":"4","userId":12}"#),
        Event::DmTyping("12".into())
    );
    // no one named, or a name that is no id: nothing to show
    for raw in [
        r#"{"type":"dm:typing","threadId":"4"}"#,
        r#"{"type":"dm:typing","threadId":"4","userId":"a b"}"#,
        r#"{"type":"dm:typing","threadId":"4","userId":""}"#,
    ] {
        assert_eq!(parse(raw), Event::Ignore, "{raw}");
    }
}

#[test]
fn a_post_with_no_account_or_the_sites_anonymous_name_is_anonymous() {
    let post = |extra: &str| {
        let v: serde_json::Value = serde_json::from_str(&format!(
            r#"{{"base36_id":"abc123","content":"hi","username":"amy"{extra}}}"#
        ))
        .unwrap();
        crate::proto::feed_row(&v).unwrap().line.extra.anon
    };
    assert!(post(""), "no user id");
    assert!(post(r#","user_id":null"#));
    assert!(post(r#","user_id":"u1","display_name":"Anonymous""#));
    assert!(!post(r#","user_id":"u1","display_name":"Amy""#));
}

// twitch's gif keyboard: the line says a caption, the gifs say the picture. the caption becomes one word
// that names the picture, the way the site puts the picture where the caption was
const GIF_URL: &str = "https://media4.giphy.com/media/laZIDKBrsr3kc1Po9o/giphy.gif?cid=abc";

#[test]
fn a_twitch_line_with_gifs_draws_its_caption_as_one_picture_word() {
    let raw = format!(
        r##"{{"type":"irc:message","channel":"h_strm_1","message":{{"username":"u","displayName":"U","id":"g1",
        "content":"[Angry Music Video GIF by Korn]",
        "gifs":[{{"text":"[Angry Music Video GIF by Korn]","url":"{GIF_URL}"}}]}}}}"##
    );
    let Event::Chat(l) = parse(&raw) else {
        panic!("a line")
    };
    assert_eq!(l.content, "[Angry_Music_Video_GIF_by_Korn]");
    let e = &l.emotes[0];
    assert_eq!(e.name, "[Angry_Music_Video_GIF_by_Korn]");
    assert_eq!(
        e.url,
        "https://media4.giphy.com/media/laZIDKBrsr3kc1Po9o/giphy.gif"
    );
}

#[test]
fn a_gif_off_the_gif_hosts_or_one_the_line_does_not_name_changes_nothing() {
    for gifs in [
        r#"[{"text":"[Mood GIF]","url":"https://evil.example/a.gif"}]"#,
        r#"[{"text":"[not here]","url":"https://media.giphy.com/media/a/giphy.gif"}]"#,
    ] {
        let raw = format!(
            r##"{{"type":"irc:message","channel":"c","message":{{"username":"u","content":"[Mood GIF]","gifs":{gifs}}}}}"##
        );
        let Event::Chat(l) = parse(&raw) else {
            panic!("a line")
        };
        assert_eq!(l.content, "[Mood GIF]");
        assert!(l.emotes.is_empty());
    }
}

#[test]
fn chat_gif_names_the_pictures_of_a_line_by_its_id() {
    let raw = format!(
        r##"{{"type":"chat:gif","platform":"twitch","channel":"#H_strM_1","messageId":"g1",
        "gifs":[{{"text":"[Mood GIF]","url":"{GIF_URL}"}},{{"text":"[x]","url":"http://evil.example/a.gif"}}]}}"##
    );
    let Event::Gifs { channel, id, gifs } = parse(&raw) else {
        panic!("gifs")
    };
    assert_eq!((channel.as_str(), id.as_str()), ("h_strm_1", "g1"));
    assert_eq!(gifs.len(), 1, "the one off the gif hosts is dropped");
    for bad in [
        r#"{"type":"chat:gif","platform":"kick","channel":"c","messageId":"1","gifs":[{"text":"a","url":"https://media.giphy.com/a/b.gif"}]}"#,
        r#"{"type":"chat:gif","platform":"twitch","channel":"","messageId":"1","gifs":[{"text":"a","url":"https://media.giphy.com/a/b.gif"}]}"#,
        r#"{"type":"chat:gif","platform":"twitch","channel":"c","gifs":[{"text":"a","url":"https://media.giphy.com/a/b.gif"}]}"#,
        r#"{"type":"chat:gif","platform":"twitch","channel":"c","messageId":"1","gifs":[]}"#,
        r#"{"type":"chat:gif","platform":"twitch","channel":"c","messageId":"1","gifs":"x"}"#,
    ] {
        assert!(matches!(parse(bad), Event::Ignore), "{bad}");
    }
}

#[test]
fn kick_names_the_mod_on_the_removal_it_reports_and_twitchs_chat_never_does() {
    let (_, d) = del(
        r#"{"type":"kick-moderation","channel":"x_7","action":"ban","username":"troll","moderator":"Modguy"}"#,
    );
    assert_eq!(d.by, "Modguy");
    let (_, d) = del(
        r#"{"type":"kick-moderation","channel":"x_7","action":"delete","messageId":"k-1","moderator":"Modguy"}"#,
    );
    assert_eq!(d.by, "Modguy");
    let (_, d) =
        del(r#"{"type":"kick-moderation","channel":"x_7","action":"ban","username":"troll"}"#);
    assert_eq!(d.by, "");
    let (_, d) = del(
        r#"{"type":"irc:message","channel":"x_7","message":{"type":"clearchat","targetUsername":"troll"}}"#,
    );
    assert_eq!(d.by, "");
}

#[test]
fn a_mod_log_frame_names_the_mod_behind_a_twitch_action() {
    use crate::modlog::Kind;
    let named = |raw: &str| match parse(raw) {
        Event::ModBy(n) => n,
        e => panic!("{e:?}"),
    };
    let n = named(
        r#"{"type":"modlog:action","broadcasterId":"1","broadcasterLogin":"Alpha","action":"timeout","target":"Troll","msgId":"","actor":"ModMan","at":1500000}"#,
    );
    assert_eq!(
        (
            n.channel.as_str(),
            n.kind,
            n.target.as_str(),
            n.by.as_str(),
            n.at
        ),
        ("alpha", Kind::Timeout, "troll", "modman", 1500)
    );
    let n = named(
        r#"{"type":"modlog:action","broadcasterLogin":"a","action":"unban","target":"b","actor":"c","at":2000}"#,
    );
    assert_eq!((n.kind, n.label.as_str()), (Kind::Unban, "unbanned"));
    let n = named(
        r#"{"type":"modlog:action","broadcasterLogin":"a","action":"untimeout","target":"b","actor":"c"}"#,
    );
    assert_eq!((n.kind, n.label.as_str()), (Kind::Unban, "timeout lifted"));
    // a deleted line may name no author; any other action must name its person
    let n = named(
        r#"{"type":"modlog:action","broadcasterLogin":"a","action":"delete","actor":"c","msgId":"m1"}"#,
    );
    assert_eq!((n.kind, n.target.as_str()), (Kind::Delete, ""));
    for raw in [
        r#"{"type":"modlog:action","broadcasterLogin":"a","action":"ban","actor":"c"}"#,
        r#"{"type":"modlog:action","broadcasterLogin":"a","action":"ban","target":"b"}"#,
        r#"{"type":"modlog:action","broadcasterLogin":"a","action":"kill","target":"b","actor":"c"}"#,
        r#"{"type":"modlog:action","broadcasterLogin":"a b","action":"ban","target":"b","actor":"c"}"#,
        r#"{"type":"modlog:action","broadcasterLogin":"a","action":"ban","target":"b\n","actor":"c"}"#,
        r#"{"type":"modlog:action","broadcasterLogin":"a","action":"ban","target":"b","actor":"../c"}"#,
        r#"{"type":"modlog:action","broadcasterLogin":7,"action":"ban","target":"b","actor":"c"}"#,
        r#"{"type":"modlog:action","broadcasterLogin":"a","action":"ban","target":"b","actor":"cccccccccccccccccccccccccc"}"#,
    ] {
        assert!(matches!(parse(raw), Event::Ignore), "{raw}");
    }
}

#[test]
fn a_kick_poll_the_server_reads_off_the_room_is_a_poll_note_in_that_room() {
    use crate::events::Switch;
    let Event::Chat(l) = parse(
        r##"{"type":"stream:poll","platform":"kick","channel":"scene","phase":"begin","id":"k1","message":"poll: best pizza? — pepperoni / cheese"}"##,
    ) else {
        panic!("a note")
    };
    assert_eq!((l.platform, l.channel.as_str()), (Platform::Kick, "scene"));
    assert_eq!(
        l.note.expect("a note").what,
        "poll: best pizza? — pepperoni / cheese"
    );
    assert_eq!(l.extra.event, Some(Switch::Poll));
}

#[test]
fn a_kick_unban_names_the_person_and_lifts_their_strike() {
    let (l, d) = del(
        r#"{"type":"kick-moderation","platform":"kick","channel":"x_7","action":"unban",
        "username":"Troll","moderator":"Modguy","timestamp":1}"#,
    );
    let l = l.unwrap();
    assert_eq!((l.platform, l.user.as_str()), (Platform::Kick, "Troll"));
    assert_eq!(l.note.unwrap().what, "unbanned by Modguy");
    assert_eq!(
        (d.platform, d.channel.as_str(), d.target),
        (Platform::Kick, "x_7", Target::Unban("Troll".into()))
    );
    assert_eq!(d.label, "unbanned");
    let (bare, _) =
        del(r#"{"type":"kick-moderation","channel":"x_7","action":"unban","username":"troll"}"#);
    assert_eq!(
        bare.unwrap().note.unwrap().what,
        "unbanned",
        "no moderator, no by"
    );
}

#[test]
fn a_kick_raid_in_is_a_raid_row_held_by_the_raid_switch() {
    let raid = r#"{"type":"stream:raid-in","platform":"kick","channel":"alpha","from":"Big_Raider","viewers":346}"#;
    let l = match parse(raid) {
        Event::Chat(l) => l,
        e => panic!("expected a row, got {e:?}"),
    };
    assert_eq!((l.platform, l.channel.as_str()), (Platform::Kick, "alpha"));
    let n = l.note.as_ref().unwrap();
    assert_eq!(
        (n.kind, n.what.as_str()),
        (NoteKind::Raid, "Big_Raider raided in with 346 viewers")
    );
    assert_eq!(l.extra.event, Some(crate::events::Switch::Raid));
    for junk in [
        r#"{"type":"stream:raid-in","platform":"kick","channel":"alpha"}"#,
        r#"{"type":"stream:raid-in","platform":"kick","channel":"alpha","from":""}"#,
        r#"{"type":"stream:raid-in","platform":"twitch","channel":"alpha","from":"x","viewers":1}"#,
        r#"{"type":"stream:raid-in","platform":"kick","from":"x","viewers":1}"#,
    ] {
        assert!(matches!(parse(junk), Event::Ignore), "{junk}");
    }
}

#[test]
fn a_kick_room_mode_frame_is_one_note_per_mode_that_moved() {
    let said = |raw: &str| match parse(raw) {
        Event::Batch(es) => es
            .into_iter()
            .map(|e| match e {
                Event::Chat(l) => {
                    assert_eq!(
                        (l.platform, l.note.as_ref().unwrap().kind),
                        (Platform::Kick, NoteKind::Mode)
                    );
                    l.note.unwrap().what
                }
                e => panic!("expected a row, got {e:?}"),
            })
            .collect::<Vec<_>>(),
        Event::Ignore => Vec::new(),
        e => panic!("unexpected {e:?}"),
    };
    assert_eq!(
        said(
            r#"{"type":"stream:room-mode","platform":"kick","channel":"x_7","slow":30,"followers":10,"emote":true,"subs":false}"#
        ),
        [
            "slow mode 30s",
            "followers-only 10m",
            "emote-only on",
            "sub-only off"
        ]
    );
    assert_eq!(
        said(
            r#"{"type":"stream:room-mode","platform":"kick","channel":"x_7","slow":0,"followers":-1}"#
        ),
        ["slow mode off", "followers-only off"]
    );
    assert_eq!(
        said(r#"{"type":"stream:room-mode","platform":"kick","channel":"x_7","followers":0}"#),
        ["followers-only on"]
    );
    // nothing named, the wrong type, not kick, no room: nothing
    for junk in [
        r#"{"type":"stream:room-mode","platform":"kick","channel":"x_7"}"#,
        r#"{"type":"stream:room-mode","platform":"kick","channel":"x_7","slow":"3","emote":1,"subs":null}"#,
        r#"{"type":"stream:room-mode","platform":"twitch","channel":"x_7","slow":3}"#,
        r#"{"type":"stream:room-mode","platform":"kick","slow":3}"#,
    ] {
        assert!(said(junk).is_empty(), "{junk}");
    }
    // a long wait is bounded
    assert_eq!(
        said(r#"{"type":"stream:room-mode","platform":"kick","channel":"x_7","slow":9000000000}"#)
            .len(),
        1
    );
}

// a pick told ahead of its line has no message id: the sender's login and the hash of the exact words name it
#[test]
fn a_pick_told_ahead_names_its_line_by_sender_and_text_hash() {
    // the site's vectors (shared/pending-refs-key.ts)
    assert_eq!(super::pending_text_key("KEKW gm"), "7.1f225w9");
    assert_eq!(super::pending_text_key(""), "0.ztntfp");
    let raw = format!(
        r#"{{"type":"chat:refs","platform":"twitch","channel":"NL_Demo1","user":"Amy","th":"7.1f225w9","refs":{{"YEPPERS":{{"p":"7tv","id":"{XMAS}"}}}}}}"#
    );
    let Event::PendingRefs {
        platform,
        channel,
        user,
        th,
        emotes,
    } = parse(&raw)
    else {
        panic!("pending refs")
    };
    assert_eq!(
        (platform, channel.as_str(), user.as_str(), th.as_str()),
        (Platform::Twitch, "nl_demo1", "amy", "7.1f225w9")
    );
    assert_eq!(
        emotes[0].url,
        format!("https://cdn.7tv.app/emote/{XMAS}/1x.webp")
    );
    // a kick room is told the same way
    let kick = raw.replace("twitch", "kick");
    assert!(matches!(
        parse(&kick),
        Event::PendingRefs {
            platform: Platform::Kick,
            ..
        }
    ));
    // no sender, no hash, a bad hash, no picks: nothing
    for bad in [
        raw.replace(r#""user":"Amy","#, ""),
        raw.replace(r#""th":"7.1f225w9","#, ""),
        raw.replace("7.1f225w9", "x y"),
        raw.replace("7.1f225w9", "9999.zzzzzzzzz"),
        raw.replace(
            r#""YEPPERS":{"p":"7tv","id":"01FNXTBTSR0001BCZZ99DVHQN2"}"#,
            "",
        ),
    ] {
        assert_eq!(parse(&bad), Event::Ignore, "{bad}");
    }
    // a reply carries "@parent " before the words: the typed body is the second key
    assert_eq!(
        super::pending_keys_of("@ex_p5 KEKW gm"),
        vec![
            super::pending_text_key("@ex_p5 KEKW gm"),
            "7.1f225w9".to_string()
        ]
    );
    assert_eq!(super::pending_keys_of("KEKW gm").len(), 1);
}

#[test]
fn the_servers_legs_count_is_read_bounded_and_missing_means_not_said() {
    let frame = |extra: &str| {
        parse(&format!(
            r#"{{"type":"chat:origin","origin":"heatsync","platform":"kick","channel":"c","messageId":"m1","sendId":"s-1"{extra}}}"#
        ))
    };
    let legs = |e: Event| match e {
        Event::Origin { legs, .. } => legs,
        other => panic!("{other:?}"),
    };
    assert_eq!(legs(frame(r#","legs":2"#)), 2);
    assert_eq!(legs(frame(r#","legs":1"#)), 1);
    assert_eq!(legs(frame("")), 0);
    assert_eq!(legs(frame(r#","legs":"two""#)), 0);
    assert_eq!(legs(frame(r#","legs":-3"#)), 0);
    assert_eq!(legs(frame(r#","legs":99999999999"#)), 64);
    let v: Value = serde_json::from_str(
        r#"{"origins":[{"message_id":"a","origin":"heatsync","send_id":"s","legs":3},
        {"message_id":"b","origin":"heatsync","send_id":"s"}]}"#,
    )
    .unwrap();
    assert_eq!(
        origins_from(&v),
        [
            ("a".into(), "s".into(), 3, 0),
            ("b".into(), "s".into(), 0, 0)
        ]
    );
}

#[test]
fn the_platforms_a_send_names_are_read_and_nothing_else() {
    let frame = |extra: &str| {
        parse(&format!(
            r#"{{"type":"chat:origin","origin":"heatsync","platform":"kick","channel":"c","messageId":"m1","sendId":"s-1"{extra}}}"#
        ))
    };
    let chats = |e: Event| match e {
        Event::Origin { chats, .. } => chats,
        other => panic!("{other:?}"),
    };
    use crate::sendfold::chats_in;
    assert_eq!(
        chats_in(chats(frame(r#","legs":2,"chats":["twitch","kick"]"#))),
        [Platform::Twitch, Platform::Kick]
    );
    assert_eq!(
        chats_in(chats(frame(r#","chats":["youtube","twitch","twitch"]"#))),
        [Platform::Twitch, Platform::Youtube]
    );
    assert_eq!(chats(frame("")), 0, "an older server names none");
    assert_eq!(chats(frame(r#","chats":"twitch""#)), 0, "not a list");
    assert_eq!(
        chats(frame(r#","chats":["tiktok",3,null,"heatsync"]"#)),
        0,
        "unknown names draw nothing"
    );
    let v: Value = serde_json::from_str(
        r#"{"origins":[{"message_id":"a","origin":"heatsync","send_id":"s","legs":2,"chats":["kick","youtube"]}]}"#,
    )
    .unwrap();
    assert_eq!(origins_from(&v), [("a".into(), "s".into(), 2, 6)]);
}

#[test]
fn a_youtube_send_answer_names_its_send_and_a_login_need_says_what_to_do() {
    let ask = |t: &str| {
        parse(&format!(
            r#"{{"type":"{t}","ok":false,"error":"auth_required","reqId":"7"}}"#
        ))
    };
    // youtube: the words, never the code, and the send it answers (the server echoes reqId as the text it got)
    assert_eq!(
        ask("chat:send_youtube_result"),
        Event::SendResult {
            ok: false,
            error: Some(tr("input.talk_no_login").to_string()),
            req: Some("7".into()),
        }
    );
    // kick's answers keep their own error as sent; and an answer with no id (an older server) names none
    assert_eq!(
        ask("chat:send_kick_result"),
        Event::SendResult {
            ok: false,
            error: Some("auth_required".into()),
            req: Some("7".into()),
        }
    );
    assert_eq!(
        parse(r#"{"type":"chat:send_youtube_result","ok":false,"error":"slow mode"}"#),
        Event::SendResult {
            ok: false,
            error: Some("slow mode".into()),
            req: None,
        }
    );
}

#[test]
fn a_youtube_name_never_wears_the_frames_colour() {
    // the site draws youtube rows with no colour of their own (a super chat's `color` is its card's), so the
    // name takes its steady hue; the frame's value must not reach the line
    let raw = r##"{"type":"youtube:chat","videoId":"vid1","channelId":"@me","messages":[
        {"id":"a","user":"zed","text":"hi","type":"superchat","amount":"$5.00","color":"#1E90FF"}]}"##;
    match parse(raw) {
        Event::Batch(es) => match &es[0] {
            Event::Chat(l) => assert_eq!(l.color, None),
            e => panic!("{e:?}"),
        },
        e => panic!("{e:?}"),
    }
}

#[test]
fn emotes_ver_is_the_accounts_set_counter_or_unknown() {
    assert_eq!(
        parse(r#"{"type":"emotes:ver","ver":7}"#),
        Event::EmoteVer(Some(7))
    );
    assert_eq!(
        parse(r#"{"type":"emotes:ver","ver":0}"#),
        Event::EmoteVer(Some(0))
    );
    assert_eq!(parse(r#"{"type":"emotes:ver"}"#), Event::EmoteVer(None));
    assert_eq!(
        parse(r#"{"type":"emotes:ver","ver":"x"}"#),
        Event::EmoteVer(None)
    );
}
