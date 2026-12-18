//! `/poll` and `/prediction` typed as `title | a | b [| secs]`. parsing only.

use crate::i18n::trf;

pub const POLL_TITLE: usize = 60;
pub const PRED_TITLE: usize = 45;
pub const CHOICE: usize = 25;
pub const POLL_CHOICES: usize = 5;
pub const PRED_OUTCOMES: usize = 10;
pub const POLL_MIN: u32 = 15;
pub const PRED_MIN: u32 = 30;
pub const MAX_SECS: u32 = 1800;
pub const DEFAULT_SECS: u32 = 120;

/// what a poll or a prediction is made of, once the line is read.
#[derive(Debug, PartialEq)]
pub struct Made {
    pub title: String,
    pub items: Vec<String>,
    pub secs: u32,
}

/// `a | b | c | 60s` into the title, the items and the time. a last number is the time only after a
/// title and two items, so a numeric last choice stays a choice.
fn pieces(arg: &str) -> (String, Vec<String>, Option<u32>) {
    let mut segs: Vec<String> = arg
        .split('|')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    let mut secs = None;
    if segs.len() >= 4 {
        let last = segs[segs.len() - 1].trim_end_matches(['s', 'S']);
        if !last.is_empty() && last.len() <= 6 {
            if let Ok(n) = last.parse::<u32>() {
                secs = Some(n);
                segs.pop();
            }
        }
    }
    let title = if segs.is_empty() {
        String::new()
    } else {
        segs.remove(0)
    };
    (title, segs, secs)
}

/// the poll (`poll`) or the prediction behind `arg`. `Err(None)` = say how it is typed,
/// `Err(Some(words))` = a title or a choice is too long.
pub fn make(poll: bool, arg: &str) -> Result<Made, Option<String>> {
    let (title, items, secs) = pieces(arg);
    let (max_title, max_items, min) = if poll {
        (POLL_TITLE, POLL_CHOICES, POLL_MIN)
    } else {
        (PRED_TITLE, PRED_OUTCOMES, PRED_MIN)
    };
    if title.is_empty()
        || items.len() < 2
        || items.len() > max_items
        || arg.chars().any(char::is_control)
    {
        return Err(None);
    }
    let long = |key, n: usize| Err(Some(trf(key, &[("max", &n.to_string())])));
    if title.chars().count() > max_title {
        return long("panel.title_long", max_title);
    }
    if items.iter().any(|i| i.chars().count() > CHOICE) {
        return long("panel.choice_long", CHOICE);
    }
    Ok(Made {
        title,
        items,
        secs: secs.unwrap_or(DEFAULT_SECS).clamp(min, MAX_SECS),
    })
}

/// `/resolveprediction <n>`: the winner's place in the outcomes, from 1.
pub fn winner(arg: &str) -> Option<usize> {
    arg.parse::<usize>()
        .ok()
        .filter(|n| (1..=PRED_OUTCOMES).contains(n))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn made(poll: bool, arg: &str) -> Made {
        make(poll, arg).unwrap()
    }

    #[test]
    fn a_poll_is_a_title_two_to_five_choices_and_an_optional_time() {
        assert_eq!(
            made(true, "best | a | b"),
            Made {
                title: "best".into(),
                items: vec!["a".into(), "b".into()],
                secs: 120
            }
        );
        assert_eq!(made(true, "best | a | b | c | 60s").secs, 60);
        assert_eq!(made(true, "t | a | b | 5").secs, 15, "twitch's floor");
        assert_eq!(
            made(true, "t | a | b | 99999").secs,
            1800,
            "twitch's ceiling"
        );
        // a number last after only two items is a choice, not the time
        assert_eq!(made(true, "t | a | 2").items, ["a", "2"]);
        assert_eq!(made(false, "t | a | b | 10").secs, 30);
        assert_eq!(made(false, "t | a | b").secs, 120);
    }

    #[test]
    fn the_wrong_shapes_say_how_to_type_it_or_what_is_too_long() {
        for bad in ["", "t", "t | a", "| a | b", "t | a | b | c | d | e | f"] {
            assert_eq!(make(true, bad), Err(None), "{bad:?}");
        }
        assert!(make(false, "t | a | b | c | d | e | f").is_ok());
        assert_eq!(make(true, "t | a\u{7} | b"), Err(None));
        let t60 = "x".repeat(60);
        assert!(make(true, &format!("{t60} | a | b")).is_ok());
        assert!(make(false, &format!("{t60} | a | b"))
            .unwrap_err()
            .unwrap()
            .contains("45"));
        let c26 = "y".repeat(26);
        assert!(make(true, &format!("t | {c26} | b"))
            .unwrap_err()
            .unwrap()
            .contains("25"));
    }

    #[test]
    fn the_winner_is_a_place_from_one_to_ten() {
        assert_eq!(winner("2"), Some(2));
        assert_eq!(winner("10"), Some(10));
        for bad in ["", "0", "11", "-1", "two", "1 2"] {
            assert_eq!(winner(bad), None, "{bad:?}");
        }
    }
}
