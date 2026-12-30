//! `/kickfollows name1 name2 …`: the line the extension's "copy my kick follows" puts on the clipboard. kick has
//! no public follow list, so a person with no login learns their kick follows from this one line. read on enter
//! only. every name is checked and nothing else in the line is kept. pure: the lookups and the list are the
//! tui's.

/// names one line may carry; the rest is dropped.
pub const NAMES_MAX: usize = 2000;

/// the kick names of what follows the command: a kick slug each (1 to 25 of a-z 0-9 `_` `-`, any case typed),
/// lowercased, each once, in the order given, at most [`NAMES_MAX`].
pub fn names(tail: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for w in tail.split_whitespace() {
        let w = w.to_ascii_lowercase();
        if crate::livedots::askable(crate::Platform::Kick, &w) && seen.insert(w.clone()) {
            out.push(w);
            if out.len() >= NAMES_MAX {
                break;
            }
        }
    }
    out
}

/// the id a kick follow is kept under: `kick_<digits>` and nothing else (the live read takes no other id for a
/// kick name). a number as a string, or as a number.
pub fn kick_id(v: &serde_json::Value) -> Option<String> {
    let id = match v {
        serde_json::Value::String(s) => s.clone(),
        _ => return None,
    };
    let digits = id.strip_prefix("kick_")?;
    (!digits.is_empty() && digits.len() <= 20 && digits.bytes().all(|b| b.is_ascii_digit()))
        .then_some(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn every_name_is_checked_lowercased_and_kept_once() {
        let got = names("Asmongold sukasblood a-b_c asmongold bad/name ../x x\u{0} 💥 ok");
        assert_eq!(got, ["asmongold", "sukasblood", "a-b_c", "ok"]);
        assert!(names("").is_empty());
        assert!(names(" \n\t ").is_empty());
        assert!(names(&"x".repeat(26)).is_empty());
        assert_eq!(names(&"y".repeat(25)).len(), 1);
    }

    #[test]
    fn a_huge_line_is_cut_at_the_count() {
        let line = (0..NAMES_MAX + 500)
            .map(|i| format!("n{i}"))
            .collect::<Vec<_>>()
            .join(" ");
        let got = names(&line);
        assert_eq!(got.len(), NAMES_MAX);
        assert_eq!(got[0], "n0");
    }

    #[test]
    fn only_a_kick_id_is_kept_for_a_kick_follow() {
        assert_eq!(kick_id(&json!("kick_123")), Some("kick_123".into()));
        for v in [
            json!("123"),
            json!("kick_"),
            json!("kick_1a"),
            json!("kick_../x"),
            json!("kick_123456789012345678901"),
            json!(123),
            json!(null),
            json!(["kick_1"]),
        ] {
            assert_eq!(kick_id(&v), None, "{v}");
        }
    }
}
