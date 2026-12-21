//! twitch's gif keyboard. a line from it says only a caption (`[Mood Lol GIF by Giphy]`); the picture's
//! address rides beside it, as the `gifs` tag of the irc line (`start-end|id|url`, which heatsync's server
//! reads and hands on as `gifs: [{text, url}]`) or later as the room's `chat:gif` frame. the site draws the
//! picture where the caption was. so does the terminal, as the picture of one word: the caption becomes a
//! single word naming a picture (`[Mood_Lol_GIF_by_Giphy]`) and the line's own refs say which picture, so
//! a terminal that draws pictures draws it like any emote and one that does not shows the caption's words.
//! the rule for what may be fetched is the site's (`shared/gif-links.ts`, `chatGif`): https, a giphy or
//! tenor media host, a picture file, no login in the address, the query dropped, at most four to a line.

use crate::emote::{self, Emote, RefKind};
use serde_json::Value;

/// a line holds one caption per gif and nobody reads nine.
pub const MAX: usize = 4;
/// the longest caption: a whole twitch line.
const TEXT_MAX: usize = 500;
/// the longest address kept (the emote door's own limit).
const URL_MAX: usize = 512;
const HOSTS: [&str; 10] = [
    "media.giphy.com",
    "media0.giphy.com",
    "media1.giphy.com",
    "media2.giphy.com",
    "media3.giphy.com",
    "media4.giphy.com",
    "i.giphy.com",
    "media.tenor.com",
    "media1.tenor.com",
    "c.tenor.com",
];
const FILES: [&str; 6] = [".gif", ".webp", ".png", ".jpg", ".jpeg", ".avif"];

/// one gif of a line: the caption as twitch sent it, and the picture that stands where it was.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gif {
    pub text: String,
    pub url: String,
}

/// one gif, or `None`: an address that is not https on a gif host and a picture file (a page on a trusted
/// host is not one), has a login in it, or is too long; a caption that is empty or over a line. the query
/// string is tracking and goes; the host and file stay as the sender saw them.
pub fn one(url: &str, text: &str) -> Option<Gif> {
    if text.is_empty() || text.chars().count() > TEXT_MAX || url.len() > URL_MAX {
        return None;
    }
    if url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    let rest = url.strip_prefix("https://")?;
    let cut = rest.find(['?', '#']).unwrap_or(rest.len());
    let plain = &rest[..cut];
    let (host, path) = plain.split_once('/')?;
    if !HOSTS.contains(&host.to_ascii_lowercase().as_str()) {
        return None;
    }
    let file = path.rsplit('/').next().unwrap_or("").to_ascii_lowercase();
    if !FILES.iter().any(|e| file.ends_with(e)) {
        return None;
    }
    Some(Gif {
        text: text.to_string(),
        url: format!("https://{host}/{path}"),
    })
}

/// the gifs of a record's `gifs` field (`[{text, url}]`): each through [`one`], one per caption, four at
/// most. anything of another shape is none.
pub fn list(v: Option<&Value>) -> Vec<Gif> {
    let mut out: Vec<Gif> = Vec::new();
    for item in v.and_then(Value::as_array).into_iter().flatten() {
        if out.len() >= MAX {
            break;
        }
        let field = |k: &str| item.get(k).and_then(Value::as_str);
        if let Some(g) = field("url")
            .zip(field("text"))
            .and_then(|(u, t)| one(u, &crate::sanitize::clean(t)))
        {
            if out.iter().all(|o| o.text != g.text) {
                out.push(g);
            }
        }
    }
    out
}

/// the one word a caption becomes: its own words joined by `_`, so the line still says what it said.
fn word(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join("_")
}

/// `text` with every gif's caption it holds made one word, and the refs saying what picture each word is.
/// a caption the text does not hold (the relay altered it) changes nothing and gets no ref: never a guess.
pub fn dress(text: &str, gifs: &[Gif]) -> (String, Vec<Emote>) {
    let mut out = text.to_string();
    let mut refs: Vec<Emote> = Vec::new();
    for g in gifs {
        let name = word(&g.text);
        if name.is_empty() || !out.contains(&g.text) || refs.iter().any(|r| r.name == name) {
            continue;
        }
        let Some(mut e) = emote::msg_ref(&name, &g.url, "giphy", false) else {
            continue;
        };
        e.kind = RefKind::Pick;
        e.animated = true;
        out = out.replace(&g.text, &name);
        refs.push(e);
    }
    (out, refs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const URL: &str =
        "https://media4.giphy.com/media/laZIDKBrsr3kc1Po9o/giphy.gif?cid=abc&rid=giphy.gif";

    #[test]
    fn a_giphy_address_loses_its_query_and_nothing_else() {
        let g = one(URL, "[Angry Music Video GIF by Korn]").unwrap();
        assert_eq!(
            g.url,
            "https://media4.giphy.com/media/laZIDKBrsr3kc1Po9o/giphy.gif"
        );
        assert_eq!(g.text, "[Angry Music Video GIF by Korn]");
        assert!(one("https://c.tenor.com/abc/tenor.gif", "x").is_some());
    }

    #[test]
    fn what_may_not_be_fetched_is_none() {
        for bad in [
            "http://media.giphy.com/media/a/giphy.gif",
            "https://evil.example/media/a/giphy.gif",
            "https://media.giphy.com.evil.example/a/giphy.gif",
            "https://user:pw@media.giphy.com/a/giphy.gif",
            "https://media.giphy.com/gifs/some-page-abc123",
            "https://media.giphy.com/a/giphy.gif extra",
            "https://media.giphy.com",
            "javascript:alert(1)",
        ] {
            assert!(one(bad, "caption").is_none(), "{bad}");
        }
        assert!(one(URL, "").is_none());
        assert!(one(URL, &"x".repeat(501)).is_none());
    }

    #[test]
    fn a_list_keeps_four_one_per_caption_and_drops_bad_entries() {
        let v = json!([
            {"text": "[a]", "url": URL},
            {"text": "[a]", "url": URL},
            {"text": "[b]", "url": "https://evil.example/x.gif"},
            {"text": "[c]", "url": URL},
            {"text": "[d]", "url": URL},
            {"text": "[e]", "url": URL},
            {"text": "[f]", "url": URL},
            "nope",
        ]);
        let got: Vec<String> = list(Some(&v)).into_iter().map(|g| g.text).collect();
        assert_eq!(got, ["[a]", "[c]", "[d]", "[e]"]);
        assert!(list(Some(&json!("x"))).is_empty());
        assert!(list(None).is_empty());
    }

    #[test]
    fn a_caption_becomes_one_word_that_names_its_picture() {
        let g = one(URL, "[Mood Lol GIF by Giphy]").unwrap();
        let (text, refs) = dress("[Mood Lol GIF by Giphy]", std::slice::from_ref(&g));
        assert_eq!(text, "[Mood_Lol_GIF_by_Giphy]");
        assert_eq!(refs.len(), 1);
        assert_eq!(refs[0].name, "[Mood_Lol_GIF_by_Giphy]");
        assert_eq!(refs[0].url, g.url);
        assert_eq!(refs[0].kind, RefKind::Pick);
    }

    #[test]
    fn words_beside_the_caption_stay_and_a_caption_not_in_the_line_is_left_alone() {
        let g = one(URL, "[Mood Lol GIF by Giphy]").unwrap();
        let (text, refs) = dress(
            "@bob lol [Mood Lol GIF by Giphy] yes",
            std::slice::from_ref(&g),
        );
        assert_eq!(text, "@bob lol [Mood_Lol_GIF_by_Giphy] yes");
        assert_eq!(refs.len(), 1);
        let (same, none) = dress("lol it was altered", &[g]);
        assert_eq!(same, "lol it was altered");
        assert!(none.is_empty());
    }

    #[test]
    fn the_dressed_word_is_drawn_as_a_picture_and_bracketed_text_around_it_stays_text() {
        use crate::emote::{ref_set, segments_with, EmoteSet, Segment};
        let g = one(URL, "[Mood Lol GIF by Giphy]").unwrap();
        let (text, refs) = dress("hey [Mood Lol GIF by Giphy] bye", &[g]);
        let segs = segments_with(&text, EmoteSet::none(), &ref_set(&refs));
        let pics = segs
            .iter()
            .filter(|s| matches!(s, Segment::Stack(_)))
            .count();
        assert_eq!(pics, 1, "{segs:?}");
    }
}
