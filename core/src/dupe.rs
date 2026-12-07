//! twitch refuses a message identical to your previous one in the same channel
//! (msg_duplicate). chatterino's bypass: append an invisible tag char, so the
//! wire text differs. it toggles — a third identical send goes out plain.

/// the invisible char twitch accepts as "different text".
const TAG: char = '\u{E0000}';
const SUFFIX: &str = " \u{E0000}";

/// the text to put on the wire, given the last wire text sent to this channel.
pub fn bypass(text: &str, last_wire: Option<&str>) -> String {
    if last_wire == Some(text) {
        format!("{text}{SUFFIX}")
    } else {
        text.to_string()
    }
}

/// the emote ticket (shared/emote-ticket.ts): a signed-out sender's picks, filed with heatsync, ride their
/// line as a space and three variation selectors from U+E0100..U+E01EF at its very end, before the bypass
/// char. nobody sees them; this app does not look the pictures up, it only never shows the marks.
const SEL_BASE: u32 = 0xE0100;
const SEL_RADIX: u32 = 240;

fn selector(c: char) -> Option<u32> {
    let n = c as u32;
    (SEL_BASE..SEL_BASE + SEL_RADIX)
        .contains(&n)
        .then(|| n - SEL_BASE)
}

/// the ticket at the very end of `s` (a space and three selectors): where it starts, and its number.
fn ticket_tail(s: &str) -> Option<(usize, u32)> {
    let mut it = s.char_indices().rev();
    let (_, c) = it.next()?;
    let (_, b) = it.next()?;
    let (_, a) = it.next()?;
    let (at, space) = it.next()?;
    if space != ' ' {
        return None;
    }
    Some((
        at,
        (selector(a)? * SEL_RADIX + selector(b)?) * SEL_RADIX + selector(c)?,
    ))
}

/// the line as its sender typed it and the ticket it carried: our bypass suffix
/// (" \u{E0000}" or a bare trailing \u{E0000}) goes, then the ticket. for a body with no /me wrapper.
pub fn strip_marks(text: &str) -> (&str, Option<u32>) {
    let t = match text.strip_suffix(TAG) {
        Some(t) => t.strip_suffix(' ').unwrap_or(t),
        None => text,
    };
    match ticket_tail(t) {
        Some((at, n)) => (&t[..at], Some(n)),
        None => (t, None),
    }
}

/// drop what a sender's app adds on the wire (the bypass suffix and a ticket) so echoes
/// compare and display as the user typed them. every ingest of a line calls this.
pub fn strip(text: &str) -> &str {
    strip_marks(text).0
}

/// the same off a wire line with its /me wrapper (\x01ACTION ...\x01): the wrapper stays.
pub fn strip_wire(wire: &str) -> (std::borrow::Cow<'_, str>, Option<u32>) {
    if wire.len() > 1 && wire.starts_with('\u{1}') && wire.ends_with('\u{1}') {
        let inner = &wire[..wire.len() - 1];
        let (t, n) = strip_marks(inner);
        if t.len() == inner.len() {
            return (std::borrow::Cow::Borrowed(wire), n);
        }
        return (std::borrow::Cow::Owned(format!("{t}\u{1}")), n);
    }
    let (t, n) = strip_marks(wire);
    (std::borrow::Cow::Borrowed(t), n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_and_different_sends_go_plain() {
        assert_eq!(bypass("hi", None), "hi");
        assert_eq!(bypass("hi", Some("yo")), "hi");
    }

    #[test]
    fn repeat_gets_suffix_and_toggles_back() {
        let a = bypass("hi", Some("hi"));
        assert_eq!(a, "hi \u{E0000}");
        // next identical send: last wire was the suffixed one, so plain
        assert_eq!(bypass("hi", Some(&a)), "hi");
    }

    #[test]
    fn strip_handles_spaced_and_bare_suffix() {
        assert_eq!(strip("hi \u{E0000}"), "hi");
        assert_eq!(strip("hi\u{E0000}"), "hi");
        assert_eq!(strip("hi"), "hi");
        assert_eq!(strip("hi "), "hi ");
        assert_eq!(strip("\u{E0000}"), "");
    }

    #[test]
    fn a_ticket_comes_off_with_or_without_the_bypass_and_never_shows() {
        let t = " \u{E0100}\u{E0133}\u{E0169}";
        assert_eq!(strip_marks(&format!("okayga{t}")), ("okayga", Some(12345)));
        assert_eq!(
            strip_marks(&format!("okayga{t} \u{E0000}")),
            ("okayga", Some(12345))
        );
        assert_eq!(
            strip_marks(&format!("okayga{t}\u{E0000}")),
            ("okayga", Some(12345))
        );
        assert_eq!(strip(&format!("okayga{t}")), "okayga");
        // two or four selectors, or no space, are not a ticket
        assert_eq!(
            strip_marks("hi \u{E0100}\u{E0101}"),
            ("hi \u{E0100}\u{E0101}", None)
        );
        assert_eq!(strip_marks("hi\u{E0100}\u{E0101}\u{E0102}").1, None);
        // a variation selector on its own character is left alone
        assert_eq!(
            strip_marks("love it \u{2764}\u{FE0F}"),
            ("love it \u{2764}\u{FE0F}", None)
        );
    }
}
