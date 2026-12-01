//! a twitch channel's prediction, read only: the open one, else the locked one, else one that
//! ended in the last 5 minutes. twitch's public web gql answers it with no login. every field is
//! bounded and a junk answer reads as nothing. the words and the one-line shape are the desktop
//! app's banner. polls have no public query, so there are none here.

use serde_json::Value;

use crate::i18n::tr;
use crate::{iso, sanitize};

const MAX_OUTCOMES: usize = 10;
const MAX_TITLE: usize = 140;
const MAX_NAME: usize = 60;
const MAX_ID: usize = 64;
/// an ended prediction stays up this long (seconds)
const SHOW_ENDED: i64 = 300;
/// twitch's window when it omits one, and the longest we believe (seconds)
const WINDOW_DEFAULT: u64 = 120;
const WINDOW_MAX: u64 = 1800;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Active,
    Locked,
    Resolved,
    Canceled,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub title: String,
    pub points: u64,
    pub won: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pred {
    pub id: String,
    pub title: String,
    pub state: State,
    /// unix seconds: when it opened, and when it ended (0 = unknown)
    pub opened: i64,
    pub ended: i64,
    /// seconds bets are taken
    pub window: u32,
    pub outcomes: Vec<Outcome>,
}

/// the gql body that asks for a channel's predictions.
pub fn query(login: &str) -> Value {
    const F: &str = "id title status createdAt endedAt predictionWindowSeconds winningOutcome{id} \
                     outcomes{id title totalPoints}";
    serde_json::json!({
        "query": format!(
            "query($login:String!){{user(login:$login){{channel{{activePredictionEvents{{{F}}} \
             lockedPredictionEvents{{{F}}} resolvedPredictionEvents(first:1){{edges{{node{{{F}}}}}}}}}}}}}"
        ),
        "variables": { "login": login },
    })
}

/// bounded plain text: control and direction-bending characters out, cut to `max` characters.
fn text(v: Option<&Value>, max: usize) -> String {
    let s = sanitize::clean(v.and_then(Value::as_str).unwrap_or(""));
    s.chars().take(max).collect::<String>().trim().to_string()
}

fn outcome(o: &Value, winner: Option<&str>) -> Option<Outcome> {
    let title = text(o.get("title"), MAX_NAME);
    if title.is_empty() {
        return None;
    }
    let id = o
        .get("id")
        .and_then(Value::as_str)
        .filter(|i| i.len() <= MAX_ID);
    Some(Outcome {
        title,
        points: o.get("totalPoints").and_then(Value::as_u64).unwrap_or(0),
        won: id.is_some() && id == winner,
    })
}

/// one event; `None` = not one we can show (unknown state, no id or time, fewer than two outcomes).
fn event(e: &Value) -> Option<Pred> {
    let id = e
        .get("id")
        .and_then(Value::as_str)
        .filter(|i| !i.is_empty() && i.len() <= MAX_ID)?;
    let state = match e.get("status").and_then(Value::as_str)? {
        "ACTIVE" => State::Active,
        "LOCKED" => State::Locked,
        "RESOLVED" => State::Resolved,
        "CANCELED" => State::Canceled,
        _ => return None,
    };
    let opened = e
        .get("createdAt")
        .and_then(Value::as_str)
        .and_then(iso::parse)?;
    let winner = e.pointer("/winningOutcome/id").and_then(Value::as_str);
    let outcomes: Vec<Outcome> = e
        .get("outcomes")?
        .as_array()?
        .iter()
        .take(MAX_OUTCOMES)
        .filter_map(|o| outcome(o, winner))
        .collect();
    if outcomes.len() < 2 {
        return None;
    }
    let title = text(e.get("title"), MAX_TITLE);
    if title.is_empty() {
        return None;
    }
    Some(Pred {
        id: id.to_string(),
        title,
        state,
        opened,
        ended: e
            .get("endedAt")
            .and_then(Value::as_str)
            .and_then(iso::parse)
            .unwrap_or(0),
        window: e
            .get("predictionWindowSeconds")
            .and_then(Value::as_u64)
            .unwrap_or(WINDOW_DEFAULT)
            .clamp(1, WINDOW_MAX) as u32,
        outcomes,
    })
}

/// the answer: `None` = junk (ask again later), `Some(None)` = nothing to show, `Some(Some(p))`
/// = this one. open beats locked beats one that ended lately.
pub fn parse(v: &Value, now: i64) -> Option<Option<Pred>> {
    if v.get("errors").is_some_and(|e| !e.is_null()) {
        return None;
    }
    let u = v.pointer("/data/user")?;
    if u.is_null() {
        return Some(None);
    }
    let ch = u.get("channel").filter(|c| c.is_object())?;
    let list = |k: &str| -> Vec<Pred> {
        ch.get(k)
            .and_then(Value::as_array)
            .map_or_else(Vec::new, |a| {
                a.iter().take(MAX_OUTCOMES).filter_map(event).collect()
            })
    };
    let active = list("activePredictionEvents");
    Some(
        active
            .iter()
            .find(|p| p.state == State::Active)
            .or(active.first())
            .cloned()
            .or_else(|| list("lockedPredictionEvents").into_iter().next())
            .or_else(|| {
                let n = ch.pointer("/resolvedPredictionEvents/edges/0/node")?;
                event(n).filter(|p| p.fresh(now))
            }),
    )
}

impl Pred {
    /// bets are open or locked: the one the 15s look is for
    pub fn live(&self) -> bool {
        matches!(self.state, State::Active | State::Locked)
    }

    /// still worth showing: live, or ended less than 5 minutes ago
    pub fn fresh(&self, now: i64) -> bool {
        self.live()
            || now
                - if self.ended > 0 {
                    self.ended
                } else {
                    self.opened
                }
                < SHOW_ENDED
    }

    /// when bets close (unix seconds)
    pub fn closes(&self) -> i64 {
        self.opened.saturating_add(i64::from(self.window))
    }

    fn points(&self) -> u64 {
        self.outcomes
            .iter()
            .fold(0u64, |a, o| a.saturating_add(o.points))
    }

    /// outcome `i`'s share of the points, in percent
    fn pct(&self, i: usize) -> u64 {
        let (t, p) = (
            u128::from(self.points()),
            u128::from(self.outcomes.get(i).map_or(0, |o| o.points)),
        );
        (p * 100 + t / 2).checked_div(t).unwrap_or(0) as u64
    }
}

/// `1:23`, `45s`, or `closing` once the time is up.
fn left(secs: i64) -> String {
    match secs {
        ..=0 => tr("pred.closing").into(),
        1..=59 => format!("{secs}s"),
        _ => format!("{}:{:02}", secs / 60, secs % 60),
    }
}

/// the one row under the heat bar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// `prediction`, dim
    pub label: String,
    /// `title · a 45% vs b 55%`, or who won
    pub body: String,
    /// the clock, `locked`, `ended` or `refunded`, at the right
    pub tail: String,
    /// the tail is a running clock (plain), not a state word (a warning)
    pub clock: bool,
}

pub fn row(p: &Pred, now: i64) -> Option<Row> {
    if !p.fresh(now) {
        return None;
    }
    let shares = || {
        let vs = format!(" {} ", tr("pred.vs"));
        let parts: Vec<String> = p
            .outcomes
            .iter()
            .enumerate()
            .map(|(i, o)| format!("{} {}%", o.title, p.pct(i)))
            .collect();
        format!("{} · {}", p.title, parts.join(&vs))
    };
    let (body, tail, clock) = match p.state {
        State::Active => {
            let secs = p.closes() - now;
            (shares(), left(secs), secs > 0)
        }
        State::Locked => (shares(), tr("pred.locked").to_string(), false),
        State::Resolved => {
            let body = match p.outcomes.iter().find(|o| o.won) {
                Some(w) => format!(
                    "{} · {}",
                    p.title,
                    tr("pred.winner").replace("{title}", &w.title)
                ),
                None => shares(),
            };
            (body, tr("pred.ended").to_string(), false)
        }
        State::Canceled => (p.title.clone(), tr("pred.refunded").to_string(), false),
    };
    Some(Row {
        label: tr("pred.label").to_string(),
        body,
        tail,
        clock,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const T0: i64 = 1_800_000_000;

    fn at(secs: i64) -> String {
        iso::format(secs * 1000)
    }

    fn ev(id: &str, status: &str, made: i64, win: Option<&str>) -> Value {
        json!({
            "id": id, "title": "will he win?", "status": status,
            "createdAt": at(made), "endedAt": null, "predictionWindowSeconds": 120,
            "winningOutcome": win.map(|w| json!({"id": w})),
            "outcomes": [
                {"id": "a", "title": "yes", "totalPoints": 300},
                {"id": "b", "title": "no", "totalPoints": 700},
            ],
        })
    }

    fn answer(active: Vec<Value>, locked: Vec<Value>, resolved: Option<Value>) -> Value {
        let edges: Vec<Value> = resolved.into_iter().map(|n| json!({"node": n})).collect();
        json!({"data": {"user": {"channel": {
            "activePredictionEvents": active,
            "lockedPredictionEvents": locked,
            "resolvedPredictionEvents": {"edges": edges},
        }}}})
    }

    #[test]
    fn an_open_one_reads_title_shares_and_the_clock() {
        let p = parse(
            &answer(vec![ev("1", "ACTIVE", T0, None)], vec![], None),
            T0 + 30,
        )
        .unwrap()
        .unwrap();
        let r = row(&p, T0 + 30).unwrap();
        assert_eq!(r.body, "will he win? · yes 30% vs no 70%");
        assert_eq!(r.tail, "1:30");
        assert!(r.clock);
        assert_eq!(row(&p, T0 + 75).unwrap().tail, "45s");
    }

    #[test]
    fn when_the_time_is_up_it_says_closing_not_a_negative_clock() {
        let p = parse(&answer(vec![ev("1", "ACTIVE", T0, None)], vec![], None), T0)
            .unwrap()
            .unwrap();
        let r = row(&p, T0 + 500).unwrap();
        assert_eq!(r.tail, tr("pred.closing"));
        assert!(!r.clock);
    }

    #[test]
    fn open_beats_locked_beats_one_that_just_ended() {
        let ended = ev("3", "RESOLVED", T0, Some("a"));
        let a = answer(
            vec![ev("1", "ACTIVE", T0, None)],
            vec![ev("2", "LOCKED", T0, None)],
            Some(ended.clone()),
        );
        assert_eq!(parse(&a, T0).unwrap().unwrap().id, "1");
        let a = answer(
            vec![],
            vec![ev("2", "LOCKED", T0, None)],
            Some(ended.clone()),
        );
        assert_eq!(parse(&a, T0).unwrap().unwrap().id, "2");
        assert_eq!(
            row(&parse(&a, T0).unwrap().unwrap(), T0).unwrap().tail,
            tr("pred.locked")
        );
        let a = answer(vec![], vec![], Some(ended));
        assert_eq!(parse(&a, T0).unwrap().unwrap().id, "3");
    }

    #[test]
    fn a_closed_one_says_who_won_for_five_minutes_then_goes() {
        let mut e = ev("3", "RESOLVED", T0, Some("b"));
        e["endedAt"] = json!(at(T0 + 100));
        let a = answer(vec![], vec![], Some(e));
        let p = parse(&a, T0 + 100 + 299).unwrap().unwrap();
        let r = row(&p, T0 + 100 + 299).unwrap();
        assert_eq!(
            r.body,
            format!(
                "will he win? · {}",
                tr("pred.winner").replace("{title}", "no")
            )
        );
        assert_eq!(r.tail, tr("pred.ended"));
        assert_eq!(
            parse(&a, T0 + 100 + 300).unwrap(),
            None,
            "five minutes is the end of it"
        );
        assert_eq!(row(&p, T0 + 100 + 300), None);
    }

    #[test]
    fn a_canceled_one_says_refunded() {
        let p = parse(
            &answer(vec![], vec![], Some(ev("4", "CANCELED", T0, None))),
            T0,
        )
        .unwrap()
        .unwrap();
        let r = row(&p, T0).unwrap();
        assert_eq!(r.body, "will he win?");
        assert_eq!(r.tail, tr("pred.refunded"));
    }

    #[test]
    fn junk_is_nothing_and_asks_again_later() {
        assert_eq!(parse(&json!({"errors": [{"message": "x"}]}), T0), None);
        assert_eq!(parse(&json!({"data": {}}), T0), None);
        assert_eq!(parse(&json!({"data": {"user": {"channel": 7}}}), T0), None);
        // a channel twitch does not know: nothing to show, not an error
        assert_eq!(parse(&json!({"data": {"user": null}}), T0), Some(None));
    }

    #[test]
    fn an_event_twitch_half_sent_is_not_shown() {
        let mut one = ev("1", "ACTIVE", T0, None);
        one["outcomes"] = json!([{"id": "a", "title": "yes", "totalPoints": 1}]);
        let mut odd = ev("2", "ACTIVE", T0, None);
        odd["status"] = json!("SOMETHING_NEW");
        let mut blank = ev("3", "ACTIVE", T0, None);
        blank["title"] = json!("   ");
        assert_eq!(
            parse(&answer(vec![one, odd, blank], vec![], None), T0),
            Some(None)
        );
    }

    #[test]
    fn hostile_text_is_stripped_and_long_text_cut() {
        let mut e = ev("1", "ACTIVE", T0, None);
        e["title"] = json!(format!("\u{1b}[2Jhi\u{202e}there{}", "x".repeat(500)));
        let p = parse(&answer(vec![e], vec![], None), T0).unwrap().unwrap();
        assert!(p.title.starts_with("[2Jhithere"), "{}", p.title);
        assert!(!p.title.contains('\u{1b}') && !p.title.contains('\u{202e}'));
        assert_eq!(p.title.chars().count(), MAX_TITLE);
    }

    #[test]
    fn no_points_yet_reads_zero_percent_not_a_crash() {
        let mut e = ev("1", "ACTIVE", T0, None);
        e["outcomes"] = json!([
            {"id": "a", "title": "yes", "totalPoints": 0},
            {"id": "b", "title": "no", "totalPoints": 0},
        ]);
        let p = parse(&answer(vec![e], vec![], None), T0).unwrap().unwrap();
        assert_eq!(row(&p, T0).unwrap().body, "will he win? · yes 0% vs no 0%");
    }

    #[test]
    fn the_query_takes_the_login_as_a_variable_never_in_the_text() {
        let q = query("a\"b){evil");
        assert!(!q["query"].as_str().unwrap().contains("evil"));
        assert_eq!(q["variables"]["login"], "a\"b){evil");
    }
}
