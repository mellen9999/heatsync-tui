//! follows kept on this machine for someone who is not logged in: the site's `heatsync_local_follows`
//! and the extension's list, the same shape (`{id, username}`, 200 of them, one id grammar). when the
//! person logs in each one is moved to the account, one at a time (`verdict`). pure: the file and the
//! calls are the tui's.

/// how many follows a device list holds (the site's and the extension's cap).
pub const CAP: usize = 200;

/// an id the follow route takes: twitch digits, `kick_<digits>`, a heatsync user id.
pub fn plain_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 50
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// one person followed here.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub id: String,
    /// what they were called when followed: shown, and the name a kick id is checked against.
    pub name: String,
}

/// what an add came to.
#[derive(Debug, PartialEq)]
pub enum Added {
    New,
    Have,
    Full,
    /// not an id the route takes.
    Bad,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Follows {
    list: Vec<Entry>,
}

/// a name as one clean line: no control characters (a tab or newline would split the file), 100 long.
fn clean_name(n: &str) -> String {
    n.chars()
        .filter(|c| !c.is_control())
        .take(100)
        .collect::<String>()
        .trim()
        .to_string()
}

impl Follows {
    pub fn len(&self) -> usize {
        self.list.len()
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    pub fn list(&self) -> &[Entry] {
        &self.list
    }

    pub fn has(&self, id: &str) -> bool {
        self.list.iter().any(|e| e.id == id)
    }

    /// the entry followed under this name, any case.
    pub fn named(&self, name: &str) -> Option<&Entry> {
        let n = name.trim().trim_start_matches('@');
        self.list
            .iter()
            .find(|e| !e.name.is_empty() && e.name.eq_ignore_ascii_case(n))
    }

    pub fn add(&mut self, id: &str, name: &str) -> Added {
        if !plain_id(id) {
            return Added::Bad;
        }
        if self.has(id) {
            return Added::Have;
        }
        if self.list.len() >= CAP {
            return Added::Full;
        }
        self.list.push(Entry {
            id: id.to_string(),
            name: clean_name(name),
        });
        Added::New
    }

    /// true when it was there.
    pub fn remove(&mut self, id: &str) -> bool {
        let n = self.list.len();
        self.list.retain(|e| e.id != id);
        self.list.len() != n
    }

    /// the file: one `id<TAB>name` per line. whatever is not well formed is dropped, repeats keep the
    /// first, and no more than the cap is read.
    pub fn parse(text: &str) -> Follows {
        let mut f = Follows::default();
        for line in text.lines() {
            let (id, name) = line.split_once('\t').unwrap_or((line, ""));
            f.add(id.trim(), name);
        }
        f
    }

    pub fn render(&self) -> String {
        self.list
            .iter()
            .map(|e| format!("{}\t{}\n", e.id, e.name))
            .collect()
    }
}

/// what one follow's answer means for the move to the account (the extension's `lfMerge`).
#[derive(Debug, PartialEq)]
pub enum Verdict {
    /// done, already so, or can never work (400, 404): off the list.
    Leave,
    /// not now (a hiccup, offline): kept for next time.
    Keep,
    /// too fast, or not really logged in: end the run, keep this one.
    Stop,
}

/// `status` 0 = nothing answered.
pub fn verdict(status: u16) -> Verdict {
    match status {
        200 | 409 | 400 | 404 => Verdict::Leave,
        429 | 401 => Verdict::Stop,
        _ => Verdict::Keep,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_add_says_what_it_did() {
        let mut f = Follows::default();
        assert_eq!(f.add("123", "Amy"), Added::New);
        assert_eq!(f.add("123", "Amy again"), Added::Have);
        assert_eq!(f.add("kick_9", "bob"), Added::New);
        assert_eq!(f.add("a/b", "x"), Added::Bad);
        assert_eq!(f.add("", "x"), Added::Bad);
        assert_eq!(f.add(&"1".repeat(51), "x"), Added::Bad);
        assert_eq!(f.len(), 2);
    }

    #[test]
    fn the_list_stops_at_the_cap() {
        let mut f = Follows::default();
        for i in 0..CAP {
            assert_eq!(f.add(&i.to_string(), ""), Added::New);
        }
        assert_eq!(f.add("999", "late"), Added::Full);
        assert!(f.remove("5"));
        assert_eq!(f.add("999", "late"), Added::New);
    }

    #[test]
    fn a_name_finds_its_entry_in_any_case() {
        let mut f = Follows::default();
        f.add("1", "Amy");
        f.add("2", "");
        assert_eq!(f.named("@AMY").map(|e| e.id.as_str()), Some("1"));
        assert_eq!(f.named("amy ").map(|e| e.id.as_str()), Some("1"));
        assert!(
            f.named("").is_none(),
            "a nameless entry is never matched by an empty name"
        );
        assert!(f.named("bob").is_none());
    }

    #[test]
    fn the_file_round_trips_and_drops_what_is_not_ours() {
        let mut f = Follows::default();
        f.add("123", "Amy");
        f.add("kick_7", "bob");
        assert_eq!(Follows::parse(&f.render()), f);
        let g = Follows::parse("123\tAmy\n\nnot an id\tx\n123\tdup\n../../x\ty\nkick_7\tbob\n");
        assert_eq!(g, f);
    }

    #[test]
    fn a_name_cannot_split_the_file() {
        let mut f = Follows::default();
        f.add("1", "a\tb\nc\u{7}d");
        assert_eq!(f.list()[0].name, "abcd");
        assert_eq!(Follows::parse(&f.render()), f);
    }

    #[test]
    fn a_file_longer_than_the_cap_reads_the_cap() {
        let text: String = (0..CAP + 50).map(|i| format!("{i}\tn{i}\n")).collect();
        assert_eq!(Follows::parse(&text).len(), CAP);
    }

    #[test]
    fn the_answers_of_the_move_match_the_extensions() {
        for s in [200, 409, 400, 404] {
            assert_eq!(verdict(s), Verdict::Leave, "{s}");
        }
        for s in [429, 401] {
            assert_eq!(verdict(s), Verdict::Stop, "{s}");
        }
        for s in [0, 500, 502, 503, 403, 408] {
            assert_eq!(verdict(s), Verdict::Keep, "{s}");
        }
    }
}
