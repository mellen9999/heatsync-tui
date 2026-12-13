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
/// char. nobody sees them; this app never shows the marks, and puts one on a send made with no heatsync login (`with_ticket`).
const SEL_BASE: u32 = 0xE0100;
const SEL_RADIX: u32 = 240;

fn selector(c: char) -> Option<u32> {
    let n = c as u32;
    (SEL_BASE..SEL_BASE + SEL_RADIX)
        .contains(&n)
        .then(|| n - SEL_BASE)
}

/// how many tickets there are (shared/emote-ticket.ts TICKET_SPACE).
pub const TICKET_SPACE: u32 = SEL_RADIX * SEL_RADIX * SEL_RADIX;

/// the three chars (with their space) for ticket `n`; `None` past the space.
pub fn encode_ticket(n: u32) -> Option<String> {
    if n >= TICKET_SPACE {
        return None;
    }
    let radix = SEL_RADIX;
    let sel = |d: u32| char::from_u32(SEL_BASE + d).unwrap_or(TAG);
    Some(format!(
        " {}{}{}",
        sel(n / radix / radix),
        sel(n / radix % radix),
        sel(n % radix)
    ))
}

/// the number a ticket id names (base 36, lower case, one to five digits), or `None` when it is no ticket.
pub fn parse_ticket_id(id: &str) -> Option<u32> {
    if id.is_empty()
        || id.len() > 5
        || !id
            .bytes()
            .all(|b| b.is_ascii_digit() || b.is_ascii_lowercase())
    {
        return None;
    }
    let n = u32::from_str_radix(id, 36).ok()?;
    (n < TICKET_SPACE).then_some(n)
}

/// a ticket's id as the url names it (base 36, lower case): the other way of [`parse_ticket_id`].
/// `None` past the space.
pub fn ticket_id(n: u32) -> Option<String> {
    if n >= TICKET_SPACE {
        return None;
    }
    let mut digits = Vec::new();
    let mut rest = n;
    loop {
        digits.push(char::from_digit(rest % 36, 36)?);
        rest /= 36;
        if rest == 0 {
            break;
        }
    }
    Some(digits.iter().rev().collect())
}

/// `wire` with ticket `n` where it belongs: before a bypass char, inside a /me wrapper. a number past the
/// space leaves the line as it was.
pub fn with_ticket(wire: &str, n: u32) -> String {
    let Some(t) = encode_ticket(n) else {
        return wire.to_string();
    };
    let action = wire.starts_with('\u{1}') && wire.ends_with('\u{1}');
    let mut s = if action {
        &wire[..wire.len() - 1]
    } else {
        wire
    };
    let mut dup = "";
    if s.ends_with(SUFFIX) {
        dup = SUFFIX;
    } else if s.ends_with(TAG) {
        dup = "\u{E0000}";
    }
    s = &s[..s.len() - dup.len()];
    format!("{s}{t}{dup}{}", if action { "\u{1}" } else { "" })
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
    fn a_ticket_id_reads_back_as_its_number() {
        for n in [0, 1, 35, 36, 12345, TICKET_SPACE - 1] {
            assert_eq!(parse_ticket_id(&ticket_id(n).unwrap()), Some(n), "{n}");
        }
        assert_eq!(ticket_id(12345).as_deref(), Some("9ix"));
        assert_eq!(ticket_id(TICKET_SPACE), None);
    }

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
