//! the key to each feed post made with no account, kept on this machine: the site hands one back with the
//! post (`owner_ticket`, 43 characters), keeps only its hash, and takes the post's edit or delete from
//! whoever shows it (`X-Owner-Ticket` on `/api/anon-posts/<id>`). the same shape the site and the
//! extension keep in their own storage. lose the file and the power to edit or delete is gone: the site
//! cannot give it back. pure: the file and the calls are the tui's.

use serde_json::Value;

/// how many keys a device list holds (the site's and the extension's cap); the oldest go first.
pub const CAP: usize = 300;

/// how long a post may be edited, in seconds (the site's window; the server says the last word).
pub const EDIT_WINDOW: u64 = 600;

/// the header the owner routes read the key from.
pub const HEADER: &str = "X-Owner-Ticket";

/// a post id as the route's path takes it: letters and digits, 1 to 16 (base36).
pub fn plain_id(id: &str) -> bool {
    (1..=16).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// a key as the site mints it: 43 of base64url.
pub fn plain_secret(s: &str) -> bool {
    s.len() == 43
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// the owner route for one post.
pub fn path(id: &str) -> String {
    format!("/api/anon-posts/{id}")
}

/// the post id and key off a successful `POST /api/messages` answer; none when it handed no key (a post
/// made while logged in has none) or the shapes are wrong.
pub fn from_answer(v: &Value) -> Option<(String, String)> {
    let id = v.pointer("/message/base36_id")?.as_str()?;
    let secret = v.get("owner_ticket")?.as_str()?;
    (plain_id(id) && plain_secret(secret)).then(|| (id.to_string(), secret.to_string()))
}

/// one post's key and the second it was made (the edit window counts from there).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ticket {
    pub id: String,
    pub secret: String,
    pub at: u64,
}

impl Ticket {
    /// seconds of the edit window left at `now`, none when it is over.
    pub fn left(&self, now: u64) -> Option<u64> {
        let end = self.at.saturating_add(EDIT_WINDOW);
        (now < end).then(|| end - now)
    }
}

/// the keys, oldest first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tickets {
    list: Vec<Ticket>,
}

impl Tickets {
    pub fn len(&self) -> usize {
        self.list.len()
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    pub fn get(&self, id: &str) -> Option<&Ticket> {
        self.list.iter().find(|t| t.id == id)
    }

    /// the post ids, newest first.
    pub fn ids(&self) -> Vec<String> {
        self.list.iter().rev().map(|t| t.id.clone()).collect()
    }

    /// keep a key; a repeat of the id replaces the old one, the oldest fall off past the cap. false =
    /// not shapes the route takes.
    pub fn keep(&mut self, id: &str, secret: &str, at: u64) -> bool {
        if !plain_id(id) || !plain_secret(secret) {
            return false;
        }
        self.list.retain(|t| t.id != id);
        self.list.push(Ticket {
            id: id.to_string(),
            secret: secret.to_string(),
            at,
        });
        if self.list.len() > CAP {
            self.list.remove(0);
        }
        true
    }

    /// true when it was there.
    pub fn drop_id(&mut self, id: &str) -> bool {
        let n = self.list.len();
        self.list.retain(|t| t.id != id);
        self.list.len() != n
    }

    /// the file: one `id<TAB>key<TAB>seconds` per line. whatever is not well formed is dropped and no
    /// more than the cap is read (the newest).
    pub fn parse(text: &str) -> Tickets {
        let mut t = Tickets::default();
        for line in text.lines() {
            let mut f = line.split('\t');
            let (Some(id), Some(secret)) = (f.next(), f.next()) else {
                continue;
            };
            let at = f.next().and_then(|a| a.trim().parse().ok()).unwrap_or(0);
            t.keep(id.trim(), secret.trim(), at);
        }
        t
    }

    pub fn render(&self) -> String {
        self.list
            .iter()
            .map(|t| format!("{}\t{}\t{}\n", t.id, t.secret, t.at))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn key(n: u8) -> String {
        format!("{:A<43}", n)
    }

    #[test]
    fn a_key_is_43_of_base64url_and_an_id_is_base36() {
        assert!(plain_secret(&key(1)));
        assert!(!plain_secret(&"a".repeat(42)));
        assert!(!plain_secret(&format!("{}/", "a".repeat(42))));
        assert!(plain_id("k3x9"));
        for bad in ["", "a/b", "a b", "../x", &"a".repeat(17)] {
            assert!(!plain_id(bad), "{bad}");
        }
    }

    #[test]
    fn an_answer_gives_its_key_only_when_it_came_with_one() {
        let ok = json!({"success": true, "message": {"base36_id": "k3x9"}, "owner_ticket": key(2)});
        assert_eq!(from_answer(&ok), Some(("k3x9".into(), key(2))));
        assert_eq!(
            from_answer(&json!({"success": true, "message": {"base36_id": "k3x9"}})),
            None
        );
        assert_eq!(
            from_answer(&json!({"message": {"base36_id": "../x"}, "owner_ticket": key(2)})),
            None
        );
        assert_eq!(
            from_answer(&json!({"message": {"base36_id": "k3x9"}, "owner_ticket": "short"})),
            None
        );
    }

    #[test]
    fn the_window_counts_from_the_second_the_post_was_made() {
        let t = Ticket {
            id: "a".into(),
            secret: key(1),
            at: 1000,
        };
        assert_eq!(t.left(1000), Some(600));
        assert_eq!(t.left(1590), Some(10));
        assert_eq!(t.left(1600), None);
        assert_eq!(t.left(u64::MAX), None);
    }

    #[test]
    fn a_repeat_replaces_and_the_oldest_fall_off_past_the_cap() {
        let mut t = Tickets::default();
        assert!(t.keep("a", &key(1), 1));
        assert!(t.keep("a", &key(2), 2));
        assert_eq!(t.len(), 1);
        assert_eq!(t.get("a").unwrap().secret, key(2));
        assert!(!t.keep("a/b", &key(1), 1));
        assert!(!t.keep("b", "short", 1));
        for n in 0..CAP {
            assert!(t.keep(&format!("p{n}"), &key(3), 3));
        }
        assert_eq!(t.len(), CAP);
        assert!(t.get("a").is_none(), "the oldest went first");
        assert_eq!(t.ids()[0], format!("p{}", CAP - 1), "newest first");
    }

    #[test]
    fn a_key_can_be_dropped_once() {
        let mut t = Tickets::default();
        t.keep("a", &key(1), 1);
        assert!(t.drop_id("a"));
        assert!(!t.drop_id("a"));
        assert!(t.is_empty());
    }

    #[test]
    fn the_file_round_trips_and_drops_what_is_not_ours() {
        let mut t = Tickets::default();
        t.keep("a1", &key(1), 100);
        t.keep("b2", &key(2), 200);
        assert_eq!(Tickets::parse(&t.render()), t);
        let g = Tickets::parse(&format!(
            "a1\t{}\t100\n\nnot an id\t{}\t5\n../x\t{}\t5\nb2\tshort\t5\nb2\t{}\t200\n",
            key(1),
            key(1),
            key(1),
            key(2)
        ));
        assert_eq!(g, t);
        // a time that is not a number reads as 0: the window is over, the key still works for a delete
        let h = Tickets::parse(&format!("a1\t{}\tx\n", key(1)));
        assert_eq!(h.get("a1").unwrap().at, 0);
    }
}
