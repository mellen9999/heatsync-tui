//! what the site's regex engine will run (`shared/user-regex.ts`). a person's pattern is read there by
//! one parser and run on a bounded machine, so it can never stall a tab; and a pattern that parser
//! refuses (a back-reference, a lookahead or lookbehind, a `\p{..}` class, an inline modifier, a repeat
//! over 64, a pattern over 200 characters, a machine over 256 states once its repeats are written out)
//! matches nothing until it is fixed. every app judges the same way, so a rule means the same thing on
//! each: this reads a pattern as that parser does and says whether it runs it. a pattern it runs is then
//! built by rust's regex, which answers the same lines.

/// characters (UTF-16 units, as the site counts them) in a pattern.
const PATTERN_MAX: usize = 200;
/// the largest repeat count, written with at most this many digits.
const COUNT_MAX: usize = 64;
const COUNT_DIGITS: usize = 3;
/// states one rule may compile to, its counted repeats written out; the accepting state is one.
const RULE_STATES: usize = 256;
/// a size saturates just above the cap, so a deep count never builds a big number first.
const SIZE_CAP: usize = RULE_STATES + 1;
const DEPTH_MAX: usize = 60;

/// does the engine run this pattern?
pub fn runs(pattern: &str) -> bool {
    let p: Vec<u16> = pattern.encode_utf16().collect();
    if p.is_empty() || p.len() > PATTERN_MAX {
        return false;
    }
    let mut r = Reader {
        p: &p,
        i: 0,
        names: Vec::new(),
    };
    matches!(r.pattern(), Ok(size) if size < RULE_STATES)
}

struct Refused;
type R<T> = Result<T, Refused>;

/// what a piece of the pattern is worth: the machine states it needs, and whether it is a bare edge
/// (`^ $ \b \B`, which cannot be repeated).
type Part = (usize, bool);

/// a repeat's count: the smallest, and the largest (none = open).
type Count = (usize, Option<usize>);

/// a `{n}` `{n,}` `{n,m}` as it sits in the pattern: where the digits are (from, to), and where it ends.
struct Form {
    lo: (usize, usize),
    hi: Option<(usize, usize)>,
    end: usize,
}

enum Esc {
    Char(u16),
    Set,
    Edge,
}

struct Reader<'a> {
    p: &'a [u16],
    i: usize,
    names: Vec<&'a [u16]>,
}

fn cap(n: usize) -> usize {
    n.min(SIZE_CAP)
}

fn digit(u: u16) -> bool {
    (0x30..=0x39).contains(&u)
}

/// the states a repeat of a part of size `s` writes out.
fn repeated(s: usize, (min, max): Count) -> usize {
    if s >= SIZE_CAP {
        return SIZE_CAP;
    }
    match max {
        Some(0) => 1,
        None if min == 0 => cap(s + 1),
        None => cap(min * s + 1),
        Some(m) => cap(min * s + (m - min) * (s + 1)),
    }
}

impl<'a> Reader<'a> {
    fn at(&self, k: usize) -> Option<u16> {
        self.p.get(k).copied()
    }

    fn is(&self, c: char) -> bool {
        self.at(self.i) == Some(c as u16)
    }

    fn pattern(&mut self) -> R<usize> {
        let (size, _) = self.alternation(0)?;
        // a ) that closes nothing
        if self.i < self.p.len() {
            return Err(Refused);
        }
        Ok(size)
    }

    fn alternation(&mut self, depth: usize) -> R<Part> {
        if depth > DEPTH_MAX {
            return Err(Refused);
        }
        let (mut total, edge) = self.sequence(depth)?;
        let mut alts = 1;
        while self.is('|') {
            self.i += 1;
            total = cap(total + self.sequence(depth)?.0);
            alts += 1;
        }
        if alts == 1 {
            Ok((total, edge))
        } else {
            Ok((cap(total + alts - 1), false))
        }
    }

    fn sequence(&mut self, depth: usize) -> R<Part> {
        let (mut total, mut terms, mut edge) = (0, 0, false);
        while self.i < self.p.len() && !self.is('|') && !self.is(')') {
            let (size, e) = self.term(depth)?;
            total = cap(total + size);
            terms += 1;
            edge = e;
        }
        match terms {
            0 => Ok((1, false)),
            1 => Ok((total, edge)),
            _ => Ok((total, false)),
        }
    }

    fn term(&mut self, depth: usize) -> R<Part> {
        let (size, edge) = self.atom(depth)?;
        let Some(count) = self.quantifier()? else {
            return Ok((size, edge));
        };
        if edge {
            return Err(Refused);
        }
        let out = repeated(size, count);
        // a lazy `?` only picks which match is found: read, ignored
        if self.is('?') {
            self.i += 1;
        }
        if self.is('*')
            || self.is('+')
            || self.is('?')
            || (self.is('{') && self.form(self.i).is_some())
        {
            return Err(Refused);
        }
        Ok((out, false))
    }

    /// the count form that starts at `at`; a brace that is not one is a plain character.
    fn form(&self, at: usize) -> Option<Form> {
        let mut k = at + 1;
        let lo = k;
        while self.at(k).is_some_and(digit) {
            k += 1;
        }
        if k == lo {
            return None;
        }
        let lo = (lo, k);
        let mut hi = None;
        if self.at(k) == Some(b',' as u16) {
            k += 1;
            let h = k;
            while self.at(k).is_some_and(digit) {
                k += 1;
            }
            hi = Some((h, k));
        }
        (self.at(k) == Some(b'}' as u16)).then_some(Form { lo, hi, end: k + 1 })
    }

    fn number(&self, from: usize, to: usize) -> usize {
        self.p[from..to]
            .iter()
            .fold(0, |n, u| n * 10 + usize::from(*u - 0x30))
    }

    /// the repeat that starts here, or none (a brace that is not a count is not one).
    fn quantifier(&mut self) -> R<Option<Count>> {
        let Some(c) = self.at(self.i) else {
            return Ok(None);
        };
        let one = |s: &mut Self, count: Count| {
            s.i += 1;
            Ok(Some(count))
        };
        match u8::try_from(c).ok().map(char::from) {
            Some('*') => one(self, (0, None)),
            Some('+') => one(self, (1, None)),
            Some('?') => one(self, (0, Some(1))),
            Some('{') => {
                let Some(Form { lo, hi, end }) = self.form(self.i) else {
                    return Ok(None);
                };
                self.i = end;
                if lo.1 - lo.0 > COUNT_DIGITS || hi.is_some_and(|(a, b)| b - a > COUNT_DIGITS) {
                    return Err(Refused);
                }
                let min = self.number(lo.0, lo.1);
                if min > COUNT_MAX {
                    return Err(Refused);
                }
                match hi {
                    None => Ok(Some((min, Some(min)))),
                    Some((a, b)) if a == b => Ok(Some((min, None))),
                    Some((a, b)) => {
                        let max = self.number(a, b);
                        // over the largest, or running backwards
                        if max > COUNT_MAX || max < min {
                            return Err(Refused);
                        }
                        Ok(Some((min, Some(max))))
                    }
                }
            }
            _ => Ok(None),
        }
    }

    fn atom(&mut self, depth: usize) -> R<Part> {
        let Some(c) = self.at(self.i) else {
            return Err(Refused);
        };
        match u8::try_from(c).ok().map(char::from) {
            Some('(') => self.group(depth),
            Some('[') => self.class().map(|()| (1, false)),
            Some('^' | '$') => {
                self.i += 1;
                Ok((1, true))
            }
            Some('\\') => Ok((1, matches!(self.escape(false)?, Esc::Edge))),
            // nothing in front of it to repeat
            Some('*' | '+' | '?') => Err(Refused),
            Some('{') if self.form(self.i).is_some() => Err(Refused),
            _ => {
                self.i += 1;
                Ok((1, false))
            }
        }
    }

    fn group(&mut self, depth: usize) -> R<Part> {
        self.i += 1;
        if self.is('?') {
            match self
                .at(self.i + 1)
                .map(|u| u8::try_from(u).ok().map(char::from))
            {
                Some(Some(':')) => self.i += 2,
                // a lookbehind is refused; a named group is read
                Some(Some('<')) => {
                    if matches!(self.at(self.i + 2), Some(0x3d | 0x21)) {
                        return Err(Refused);
                    }
                    self.i += 2;
                    self.name()?;
                }
                // a lookahead, and every other (? form
                _ => return Err(Refused),
            }
        } else if self.is('*') || self.is('+') {
            return Err(Refused);
        }
        let inner = self.alternation(depth + 1)?;
        if !self.is(')') {
            return Err(Refused);
        }
        self.i += 1;
        Ok(inner)
    }

    fn name(&mut self) -> R<()> {
        let from = self.i;
        while self.i < self.p.len() && !self.is('>') {
            self.i += 1;
        }
        if !self.is('>') {
            return Err(Refused);
        }
        let p: &'a [u16] = self.p;
        let name = &p[from..self.i];
        self.i += 1;
        let start = |u: u16| matches!(u8::try_from(u), Ok(b) if b.is_ascii_alphabetic() || b == b'_' || b == b'$');
        let rest = |u: u16| start(u) || digit(u);
        if !name.first().is_some_and(|u| start(*u)) || !name.iter().all(|u| rest(*u)) {
            return Err(Refused);
        }
        if self.names.contains(&name) {
            return Err(Refused);
        }
        self.names.push(name);
        Ok(())
    }

    /// after a backslash: one character, a set, or an edge. inside `[ ]` a `\b` is no edge and is refused.
    fn escape(&mut self, in_class: bool) -> R<Esc> {
        self.i += 1;
        let Some(e) = self.at(self.i) else {
            return Err(Refused);
        };
        self.i += 1;
        let c = u8::try_from(e).ok().map(char::from);
        match c {
            Some('d' | 'D' | 'w' | 'W' | 's' | 'S') => Ok(Esc::Set),
            Some('b' | 'B') if in_class => Err(Refused),
            Some('b' | 'B') => Ok(Esc::Edge),
            Some('t') => Ok(Esc::Char(0x09)),
            Some('n') => Ok(Esc::Char(0x0a)),
            Some('r') => Ok(Esc::Char(0x0d)),
            Some('f') => Ok(Esc::Char(0x0c)),
            Some('v') => Ok(Esc::Char(0x0b)),
            // an old octal escape
            Some('0') if self.at(self.i).is_some_and(digit) => Err(Refused),
            Some('0') => Ok(Esc::Char(0)),
            Some(h @ ('x' | 'u')) => {
                let n = if h == 'x' { 2 } else { 4 };
                let hex = self.p.get(self.i..self.i + n).ok_or(Refused)?;
                let mut v = 0u16;
                for u in hex {
                    let d = u8::try_from(*u)
                        .ok()
                        .and_then(|b| char::from(b).to_digit(16))
                        .ok_or(Refused)?;
                    v = v * 16 + d as u16;
                }
                self.i += n;
                Ok(Esc::Char(v))
            }
            // \p{..} \P{..}, a named back-reference, \c: none is read
            Some('p' | 'P' | 'k' | 'c') => Err(Refused),
            // a back-reference, and every other letter, digit or `_` the engine has no meaning for
            Some(c) if c.is_ascii_alphanumeric() || c == '_' => Err(Refused),
            _ if e > 0x7e => Err(Refused),
            // an escaped symbol is the symbol
            _ => Ok(Esc::Char(e)),
        }
    }

    fn class(&mut self) -> R<()> {
        self.i += 1;
        if self.is('^') {
            self.i += 1;
        }
        loop {
            if self.i >= self.p.len() {
                return Err(Refused);
            }
            if self.is(']') {
                break;
            }
            let a = self.class_item()?;
            // `a-b`: a dash that is neither last nor before the closing bracket
            if self.is('-') && self.i + 1 < self.p.len() && self.at(self.i + 1) != Some(b']' as u16)
            {
                self.i += 1;
                let b = self.class_item()?;
                if let (Esc::Char(a), Esc::Char(b)) = (a, b) {
                    if a > b {
                        return Err(Refused);
                    }
                }
            }
        }
        self.i += 1;
        Ok(())
    }

    fn class_item(&mut self) -> R<Esc> {
        if self.is('\\') {
            return self.escape(true);
        }
        let c = self.at(self.i).ok_or(Refused)?;
        self.i += 1;
        Ok(Esc::Char(c))
    }
}

#[cfg(test)]
mod tests {
    use super::runs;

    #[test]
    fn ordinary_patterns_run() {
        for p in [
            "needle",
            "^a+b$",
            r"buy \d+ followers",
            r"^\d{3,}$",
            "(ha)+",
            "^(ha)+$",
            "(?:a|b)c",
            "(?<word>a)b",
            "[a-z0-9_]+",
            r"[\d\s]+",
            r"\bfree\b.*\bgift\b",
            "a{2,5}",
            "a{64}",
            "a{0}",
            "x{",
            "a{,3}",
            "[^]]",
            r"\x41B\.\-\/",
            "a??",
            "😀+",
            "(a+)+$",
            "(a|a)+b",
            "(.*)*x",
        ] {
            assert!(runs(p), "{p}");
        }
    }

    #[test]
    fn what_the_engine_refuses_is_not_run() {
        for (p, why) in [
            ("", "nothing written"),
            ("(unclosed", "a ( never closed"),
            ("a)", "a ) that closes nothing"),
            ("[abc", "a [ never closed"),
            (r"(a)\1", "a back-reference"),
            (r"(?<n>a)\k<n>", "a named back-reference"),
            ("a(?=b)", "a lookahead"),
            ("a(?!b)", "a negative lookahead"),
            ("(?<=a)b", "a lookbehind"),
            ("(?<!a)b", "a negative lookbehind"),
            ("(?i)a", "an inline modifier"),
            (r"\p{L}", "a unicode class"),
            (r"\P{L}", "a negated unicode class"),
            (r"\cJ", "a control escape"),
            (r"\Z", "an escape with no meaning here"),
            (r"\", "a pattern ending in a backslash"),
            (r"\x4", "a short hex escape"),
            (r"\u00", "a short unicode escape"),
            (r"\01", "an old octal escape"),
            ("a{65}", "a repeat over 64"),
            ("a{1,65}", "a repeat range over 64"),
            ("a{1000}", "a count of four digits"),
            ("a{5,2}", "a repeat running backwards"),
            ("a**", "a repeat after a repeat"),
            ("a+*", "a repeat after a repeat"),
            ("a{2}{3}", "a count after a count"),
            ("*a", "a repeat with nothing before it"),
            ("{2}a", "a count with nothing before it"),
            ("^*", "an edge repeated"),
            (r"\b+", "a word edge repeated"),
            ("(^)+", "an edge in a group repeated"),
            ("[z-a]", "a range running backwards"),
            (r"[\b]", "an edge in a class"),
            ("(?<1a>x)", "a bad group name"),
            ("(?<a>x)(?<a>y)", "two groups with one name"),
            ("(+a)", "a group opening on a repeat"),
        ] {
            assert!(!runs(p), "{why}: {p}");
        }
    }

    #[test]
    fn size_and_depth_are_bounded() {
        assert!(runs(&"a".repeat(200)), "200 characters is the most");
        assert!(!runs(&"a".repeat(201)));
        // the emoji is two units, as the site counts it
        assert!(runs(&format!("{}{}", "a".repeat(198), "😀")));
        assert!(!runs(&format!("{}{}", "a".repeat(199), "😀")));
        // repeats are written out, and the accepting state is one more: 63 of a 4-state group fits, 64 does not
        assert!(runs("(abcd){63}"));
        assert!(!runs("(abcd){64}"));
        assert!(!runs("(abcd){64,}(efgh){2}"));
        assert!(!runs("((((a{64}){64}){64}){64})"));
        assert!(!runs("(abc|def|ghi){64}"));
        assert!(runs(&format!("{}x{}", "(".repeat(60), ")".repeat(60))));
        assert!(!runs(&format!("{}x{}", "(".repeat(62), ")".repeat(62))));
    }
}
