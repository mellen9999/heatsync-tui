//! live follows → tabs, all at once (the site's "add live follows"): which of the live follows to open.
//! pure: the picker's following rows in, the ones to open out. busiest first, one a channel already open
//! as a tab is skipped, and the tabs stop at the site's own cap.

use crate::Platform;
use serde_json::Value;

/// the most channel tabs an import fills up to: the site's (its chat buffers connect ten rooms).
pub const TAB_CAP: usize = 10;

/// what to open of `rows` (platform, name, viewers): `open` says whether a channel is already a tab,
/// `tabs` is how many channel tabs are open. the answer is how many live follows are not open yet, and
/// the indexes into `rows` of the ones that fit, busiest first.
pub fn plan(
    rows: &[(Platform, &str, u64)],
    open: impl Fn(Platform, &str) -> bool,
    tabs: usize,
) -> (usize, Vec<usize>) {
    let mut fresh: Vec<usize> = Vec::new();
    for (i, (p, name, _)) in rows.iter().enumerate() {
        let dup = fresh
            .iter()
            .any(|&j| rows[j].0 == *p && rows[j].1.eq_ignore_ascii_case(name));
        if !name.is_empty() && !dup && !open(*p, name) {
            fresh.push(i);
        }
    }
    // a stable sort: rows with the same count keep the server's order
    fresh.sort_by(|&a, &b| rows[b].2.cmp(&rows[a].2));
    let total = fresh.len();
    fresh.truncate(TAB_CAP.saturating_sub(tabs));
    (total, fresh)
}

/// the one permission "import my follows" asks twitch for, on top of what a chat login holds.
pub const FOLLOWS_SCOPE: &str = "user:read:follows";

/// may a login with these scopes read who it follows?
pub fn may_read(scopes: &[String]) -> bool {
    scopes.iter().any(|s| s == FOLLOWS_SCOPE)
}

pub(crate) fn twitch_login(s: &str) -> bool {
    (1..=25).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

pub(crate) fn digits(s: &str) -> bool {
    (1..=20).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit())
}

/// a person twitch names: (twitch id, lowercase login)
pub type Person = (String, String);

/// one page of twitch's Get Followed Channels: the people (twitch id, lowercase login) it names and the
/// cursor of the next page. every row is hostile: a row that is not a real id and login is dropped, and a
/// cursor that is not twitch's own shape is no cursor (it goes back into a url). None = no list in the body.
pub fn helix_page(v: &Value) -> Option<(Vec<Person>, Option<String>)> {
    let rows = v.get("data")?.as_array()?;
    let people = rows
        .iter()
        .filter_map(|r| {
            let id = r.get("broadcaster_id")?.as_str()?;
            let login = r.get("broadcaster_login")?.as_str()?.to_ascii_lowercase();
            (digits(id) && twitch_login(&login)).then(|| (id.to_string(), login))
        })
        .collect();
    let cursor = cursor_of(v);
    Some((people, cursor))
}

/// the cursor of the next page, when it is twitch's own shape (it goes back into a url).
pub(crate) fn cursor_of(v: &Value) -> Option<String> {
    v.get("pagination")
        .and_then(|p| p.get("cursor"))
        .and_then(Value::as_str)
        .filter(|c| {
            !c.is_empty()
                && c.len() <= 512
                && c.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_=.".contains(&b))
        })
        .map(str::to_string)
}

/// which of `people` have a heatsync account: the public id answer (`ids`, login -> {uid, paintUid}) must name
/// the SAME twitch id (a heatsync handle that equals somebody else's twitch login is another person), and a
/// paint id means a kick or youtube account that only shares the name. nobody gets an account made by this.
pub fn on_heatsync(people: &[Person], ids: &Value) -> Vec<Person> {
    people
        .iter()
        .filter(|(id, login)| {
            ids.get(login.as_str()).is_some_and(|h| {
                h.get("uid").and_then(Value::as_str) == Some(id.as_str())
                    && h.get("paintUid").is_none()
            })
        })
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn helix_rows_are_checked_and_a_follow_is_a_heatsync_person_only_by_the_same_twitch_id() {
        let page = json!({
            "data": [
                {"broadcaster_id": "11", "broadcaster_login": "Alpha"},
                {"broadcaster_id": "12", "broadcaster_login": "beta"},
                {"broadcaster_id": "x1", "broadcaster_login": "bad"},
                {"broadcaster_id": "13", "broadcaster_login": "not a login"},
                {"broadcaster_login": "noid"}
            ],
            "pagination": {"cursor": "eyJiIjp9"}
        });
        let (people, next) = helix_page(&page).unwrap();
        assert_eq!(
            people,
            [("11".into(), "alpha".into()), ("12".into(), "beta".into())]
        );
        assert_eq!(next.as_deref(), Some("eyJiIjp9"));
        assert!(helix_page(&json!({"data": "x"})).is_none());
        for bad in ["a&b=1", "a b", ""] {
            let (_, c) = helix_page(&json!({"data": [], "pagination": {"cursor": bad}})).unwrap();
            assert_eq!(c, None, "{bad:?}");
        }
        let ids = json!({"alpha": {"uid": "11"}, "beta": {"uid": "99"}});
        assert_eq!(
            on_heatsync(&people, &ids),
            [("11".to_string(), "alpha".to_string())]
        );
        let paint = json!({"alpha": {"uid": "11", "paintUid": "kick_1"}});
        assert!(on_heatsync(&people, &paint).is_empty());
    }

    #[test]
    fn only_a_login_holding_the_follows_permission_may_read() {
        assert!(may_read(&["chat:read".into(), "user:read:follows".into()]));
        assert!(!may_read(&["chat:read".into(), "user:read:emotes".into()]));
    }

    #[test]
    fn the_busiest_open_first_an_open_one_or_a_repeat_is_skipped_and_the_cap_holds() {
        let rows = [
            (Platform::Twitch, "small", 10),
            (Platform::Twitch, "Big", 900),
            (Platform::Twitch, "open", 5000),
            (Platform::Kick, "big", 50),
            (Platform::Twitch, "big", 900),
        ];
        let open = |p: Platform, n: &str| p == Platform::Twitch && n == "open";
        let (total, take) = plan(&rows, open, 0);
        assert_eq!(total, 3, "the open one and the repeat are not counted");
        assert_eq!(
            take,
            [1, 3, 0],
            "busiest first; kick's big is its own channel"
        );
        let (total, take) = plan(&rows, open, TAB_CAP - 2);
        assert_eq!((total, take), (3, vec![1, 3]), "only two tabs left");
        assert_eq!(plan(&rows, open, TAB_CAP + 3).1, Vec::<usize>::new());
        assert_eq!(plan(&[], open, 0), (0, vec![]));
    }
}
