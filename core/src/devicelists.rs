//! two small lists kept on this machine for someone with no heatsync account: the feed tags they follow and
//! the feed posts they saved. the site keeps the same two (`heatsync_local_tags`, `heatsync_local_bookmarks`)
//! and so do the extension and the desktop app: json, `[{id}]` for tags and `[{id, at}]` for posts, oldest
//! first, 200 at most, ids only (a saved post is read back by its id from the public message route). a login
//! moves each one to the account, and one leaves only after the account took it. pure: the file and the calls
//! are the tui's.

use serde_json::{json, Value};

use crate::feedact::tag_name;

/// how many a device list holds (the site's cap, for both).
pub const CAP: usize = 200;

/// what a press did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Set {
    /// kept as asked (adding a held one and removing an absent one included).
    Done,
    Full,
    /// not an id the routes take.
    Bad,
}

/// a post id as the site keeps one: letters and digits, 1 to 16.
fn post_ok(s: &str) -> bool {
    (1..=16).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// the rows of a file, or none when it is not a json list.
fn rows(text: &str) -> Vec<Value> {
    match serde_json::from_str::<Value>(text) {
        Ok(Value::Array(a)) => a,
        _ => Vec::new(),
    }
}

/// the followed tags, oldest follow first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tags(Vec<String>);

impl Tags {
    /// whatever the file held: only well-formed, unique tags survive, in order, no more than the cap.
    pub fn parse(text: &str) -> Tags {
        let mut t = Tags::default();
        for r in rows(text) {
            if let Some(tag) = r.get("id").and_then(Value::as_str).and_then(tag_name) {
                t.set(&tag, true);
            }
        }
        t
    }

    pub fn render(&self) -> String {
        Value::Array(self.0.iter().map(|t| json!({ "id": t })).collect()).to_string()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn has(&self, tag: &str) -> bool {
        self.0.iter().any(|t| t == tag)
    }

    /// newest follow first, the order the account's list reads in.
    pub fn newest(&self) -> Vec<String> {
        self.0.iter().rev().cloned().collect()
    }

    /// oldest first: the order a login moves them, so the account ends up in the same order.
    pub fn oldest(&self) -> Vec<String> {
        self.0.clone()
    }

    /// follow (`on`) or unfollow a tag; `tag` is the name `tag_name` made.
    pub fn set(&mut self, tag: &str, on: bool) -> Set {
        if tag_name(tag).as_deref() != Some(tag) {
            return Set::Bad;
        }
        if !on {
            self.remove(tag);
            return Set::Done;
        }
        if self.has(tag) {
            return Set::Done;
        }
        if self.0.len() >= CAP {
            return Set::Full;
        }
        self.0.push(tag.to_string());
        Set::Done
    }

    /// true when it was there.
    pub fn remove(&mut self, tag: &str) -> bool {
        let n = self.0.len();
        self.0.retain(|t| t != tag);
        self.0.len() != n
    }
}

/// the saved posts, oldest save first, each with when it was saved (unix ms, 0 = not known).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Saved(Vec<(String, i64)>);

impl Saved {
    pub fn parse(text: &str) -> Saved {
        let mut s = Saved::default();
        for r in rows(text) {
            let at = r.get("at").and_then(Value::as_i64).filter(|a| *a > 0);
            if let Some(id) = r.get("id").and_then(Value::as_str) {
                s.set(id, true, at.unwrap_or(0));
            }
        }
        s
    }

    pub fn render(&self) -> String {
        Value::Array(
            self.0
                .iter()
                .map(|(id, at)| json!({ "id": id, "at": at }))
                .collect(),
        )
        .to_string()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn has(&self, id: &str) -> bool {
        self.0.iter().any(|(i, _)| i == id)
    }

    /// newest save first, the order the list is read in.
    pub fn newest(&self) -> Vec<String> {
        self.0.iter().rev().map(|(i, _)| i.clone()).collect()
    }

    /// oldest first: the order a login moves them.
    pub fn oldest(&self) -> Vec<String> {
        self.0.iter().map(|(i, _)| i.clone()).collect()
    }

    pub fn set(&mut self, id: &str, on: bool, now: i64) -> Set {
        if !post_ok(id) {
            return Set::Bad;
        }
        if !on {
            self.remove(id);
            return Set::Done;
        }
        if self.has(id) {
            return Set::Done;
        }
        if self.0.len() >= CAP {
            return Set::Full;
        }
        self.0.push((id.to_string(), now));
        Set::Done
    }

    pub fn remove(&mut self, id: &str) -> bool {
        let n = self.0.len();
        self.0.retain(|(i, _)| i != id);
        self.0.len() != n
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_in_the_file_are_the_sites_shape_or_gone() {
        let t = Tags::parse(
            r#"[{"id":"gaming"},{"id":"bad tag"},{"id":"Gaming"},{"id":"irl"},7,null,{"id":"../x"},{"id":"2fast"}]"#,
        );
        assert_eq!(t.oldest(), ["gaming", "irl"]);
        assert!(Tags::parse("{").is_empty() && Tags::parse("").is_empty());
        assert_eq!(Tags::parse(&t.render()), t);
    }

    #[test]
    fn a_tag_press_is_idempotent_newest_first_and_the_cap_refuses_out_loud() {
        let mut t = Tags::default();
        assert_eq!(t.set("gaming", true), Set::Done);
        assert_eq!(t.set("gaming", true), Set::Done);
        assert_eq!(t.set("irl", true), Set::Done);
        assert_eq!(t.newest(), ["irl", "gaming"]);
        assert_eq!(t.set("../x", true), Set::Bad);
        assert_eq!(t.set("Gaming", true), Set::Bad, "the name arrives made");
        assert_eq!(t.set("nope", false), Set::Done);
        assert_eq!(t.set("gaming", false), Set::Done);
        assert!(!t.has("gaming"));
        for i in 0..CAP - 1 {
            assert_eq!(t.set(&format!("tag{i}"), true), Set::Done);
        }
        assert_eq!(t.set("one", true), Set::Full);
        assert_eq!(t.set("tag0", true), Set::Done, "a held one is not full");
        assert_eq!(Tags::parse(&t.render()).oldest().len(), CAP);
    }

    #[test]
    fn saved_posts_keep_order_and_time_and_drop_junk() {
        let s = Saved::parse(
            r#"[{"id":"a1","at":5},{"id":"bad id"},{"id":"a1"},{"id":"b2","at":-3},7,null,{"id":"../x"}]"#,
        );
        assert_eq!(s.oldest(), ["a1", "b2"]);
        assert_eq!(s.newest(), ["b2", "a1"]);
        assert_eq!(Saved::parse(&s.render()), s);
        assert!(Saved::parse("{").is_empty());
    }

    #[test]
    fn a_save_press_is_idempotent_and_the_cap_refuses_out_loud() {
        let mut s = Saved::default();
        assert_eq!(s.set("a1", true, 10), Set::Done);
        assert_eq!(s.set("a1", true, 99), Set::Done);
        assert_eq!(s.render(), r#"[{"at":10,"id":"a1"}]"#);
        assert_eq!(s.set("../x", true, 1), Set::Bad);
        assert_eq!(s.set("zz", false, 1), Set::Done);
        for i in 0..CAP - 1 {
            assert_eq!(s.set(&format!("p{i}"), true, 1), Set::Done);
        }
        assert_eq!(s.set("one", true, 1), Set::Full);
        assert_eq!(s.set("p0", true, 1), Set::Done);
        assert_eq!(s.len(), CAP);
        assert_eq!(s.set("a1", false, 1), Set::Done);
        assert!(!s.has("a1"));
    }
}
