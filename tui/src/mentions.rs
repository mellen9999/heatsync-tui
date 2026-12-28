//! the mention log: every line that pinged you, kept across restarts at
//! ~/.config/heatsync/mentions (jsonl, mode 0600 — it holds other people's
//! chat). capped at the newest [`CAP`]; the file is appended per mention and
//! rewritten whole every [`CAP`] appends so it can't grow without bound.

use std::collections::VecDeque;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use heatsync_core::emote::{self, Emote, RefKind};
use heatsync_core::{sanitize, Platform};
use serde_json::{json, Value};

use crate::config;

pub const CAP: usize = 500;

#[derive(Clone, Debug, PartialEq)]
pub struct Mention {
    pub platform: Platform,
    pub channel: String,
    pub user: String,
    pub color: Option<String>,
    pub text: String,
    /// the platform message id when known — dedupe only, never persisted.
    pub id: Option<String>,
    /// unix seconds it happened; 0 = a line saved before times were kept.
    pub at: i64,
    /// the line's own emote refs (twitch's tag, kick's tokens, a sender's picks), so the row draws its
    /// pictures as the room it came from does. kept with the line.
    pub emotes: Vec<Emote>,
}

pub struct Log {
    rows: VecDeque<Mention>,
    path: Option<PathBuf>,
    /// appends since the file was last rewritten whole.
    dirty: usize,
    /// the file is there but not readable text: rows stay in memory only and the file is left exactly as it is.
    kept: bool,
}

fn plat_str(p: Platform) -> &'static str {
    match p {
        Platform::Twitch => "twitch",
        Platform::Kick => "kick",
        Platform::Youtube => "yt",
    }
}

fn plat_of(s: &str) -> Platform {
    match s {
        "kick" => Platform::Kick,
        "yt" | "youtube" => Platform::Youtube,
        _ => Platform::Twitch,
    }
}

fn to_line(m: &Mention) -> String {
    let mut v = json!({
        "p": plat_str(m.platform),
        "c": m.channel,
        "u": m.user,
        "k": m.color,
        "t": m.text,
    });
    if m.at > 0 {
        v["a"] = json!(m.at);
    }
    if !m.emotes.is_empty() {
        v["e"] = m.emotes.iter().map(ref_json).collect();
    }
    v.to_string()
}

/// one emote ref as `[name, url, provider, id, flags, kind]` (flags: 1 animated, 2 zero-width).
fn ref_json(e: &Emote) -> Value {
    let kind = match e.kind {
        RefKind::Sender => 0,
        RefKind::Pick => 1,
        RefKind::Gone => 2,
        RefKind::Personal => 3,
    };
    let flags = u8::from(e.animated) | u8::from(e.zero_width) << 1;
    json!([e.name, e.url, e.provider, e.id, flags, kind])
}

/// a ref read back. the file is ours but still untrusted: a ref goes through the same gate a relay's
/// does, and a bad one is dropped, never guessed.
fn ref_of(v: &Value) -> Option<Emote> {
    let a = v.as_array()?;
    let s = |i: usize| a.get(i).and_then(Value::as_str);
    let n = |i: usize| a.get(i).and_then(Value::as_u64).unwrap_or(0);
    let name = s(0)?;
    if n(5) == 2 {
        return Emote::gone(name);
    }
    let mut e = emote::msg_ref(name, s(1)?, s(2).unwrap_or(""), n(4) & 2 != 0)?;
    e.id = sanitize::clean(s(3).unwrap_or(""));
    e.animated = n(4) & 1 != 0;
    e.kind = match n(5) {
        1 => RefKind::Pick,
        3 => RefKind::Personal,
        _ => RefKind::Sender,
    };
    Some(e)
}

/// one jsonl row back into a mention. the file is ours but still untrusted
/// input (hand-edited, truncated by a crash): bad rows are skipped and text is
/// re-sanitized.
fn from_line(line: &str) -> Option<Mention> {
    let v: Value = serde_json::from_str(line).ok()?;
    let s = |k: &str| v.get(k).and_then(Value::as_str).map(sanitize::clean);
    let text = s("t").filter(|t| !t.is_empty())?;
    Some(Mention {
        platform: plat_of(v.get("p").and_then(Value::as_str).unwrap_or("")),
        channel: s("c").unwrap_or_default(),
        user: s("u").unwrap_or_default(),
        color: s("k").filter(|c| c.starts_with('#')),
        text,
        id: None,
        at: v
            .get("a")
            .and_then(Value::as_i64)
            .filter(|a| *a > 0)
            .unwrap_or(0),
        emotes: v
            .get("e")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(ref_of).take(64).collect())
            .unwrap_or_default(),
    })
}

#[cfg(unix)]
fn private(opts: &mut fs::OpenOptions) -> &mut fs::OpenOptions {
    use std::os::unix::fs::OpenOptionsExt;
    opts.mode(0o600)
}

#[cfg(not(unix))]
fn private(opts: &mut fs::OpenOptions) -> &mut fs::OpenOptions {
    opts
}

impl Log {
    /// read the newest [`CAP`] rows from `path` (None = in-memory only).
    pub fn open(path: Option<PathBuf>) -> Log {
        let (text, kept) = match path.as_deref().map(config::read_text) {
            Some(config::Read::Text(t)) => (t, false),
            Some(config::Read::Kept) => (String::new(), true),
            _ => (String::new(), false),
        };
        if kept {
            config::keep_note("mentions");
        }
        let mut rows: VecDeque<Mention> = text.lines().filter_map(from_line).collect();
        while rows.len() > CAP {
            rows.pop_front();
        }
        Log {
            rows,
            path,
            dirty: 0,
            kept,
        }
    }

    pub fn load() -> Log {
        Log::open(config::dir().map(|d| d.join("mentions")))
    }

    pub fn rows(&self) -> impl Iterator<Item = &Mention> {
        self.rows.iter()
    }

    /// record one mention: memory, then disk (best effort — a full disk must
    /// not cost the live line).
    pub fn push(&mut self, m: Mention) {
        let line = to_line(&m);
        self.rows.push_back(m);
        let over = self.rows.len() > CAP;
        if over {
            self.rows.pop_front();
        }
        self.dirty += 1;
        let Some(p) = self.path.clone().filter(|_| !self.kept) else {
            return;
        };
        if let Some(dir) = p.parent() {
            let _ = fs::create_dir_all(dir);
        }
        if self.dirty >= CAP {
            self.rewrite(&p);
        } else if let Ok(mut f) = private(fs::OpenOptions::new().create(true).append(true)).open(&p)
        {
            let _ = writeln!(f, "{line}");
        }
    }

    /// fold in mentions the log missed (the server's hits): every row ends up
    /// in time order — lines with no time keep their place at the front — and
    /// the file is rewritten whole.
    pub fn merge(&mut self, more: Vec<Mention>) {
        if more.is_empty() {
            return;
        }
        let mut all: Vec<Mention> = self.rows.drain(..).chain(more).collect();
        all.sort_by_key(|m| m.at); // stable: equal times keep arrival order
        let skip = all.len().saturating_sub(CAP);
        self.rows = all.into_iter().skip(skip).collect();
        if let Some(p) = self.path.clone().filter(|_| !self.kept) {
            self.rewrite(&p);
        }
    }

    /// atomically replace the file with just the retained rows.
    fn rewrite(&mut self, p: &Path) {
        let body: String = self.rows.iter().map(|m| to_line(m) + "\n").collect();
        match crate::usagestore::write_atomic(p, &body) {
            Ok(()) => self.dirty = 0,
            Err(e) => config::save_failed("mentions", &e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(i: usize) -> Mention {
        Mention {
            platform: Platform::Kick,
            channel: "x_7".into(),
            user: format!("u{i}"),
            color: Some("#ff0000".into()),
            text: format!("hey {i}"),
            id: None,
            at: 1_000 + i as i64,
            emotes: Vec::new(),
        }
    }

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("hs-mentions-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        d.join("mentions")
    }

    #[test]
    fn a_log_that_is_not_text_is_left_as_it_is_and_still_serves_this_run() {
        let p = scratch("kept");
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        let bad: &[u8] = b"{\"t\":\"old\"}\n\xff\xfe\n";
        fs::write(&p, bad).unwrap();
        let mut log = Log::open(Some(p.clone()));
        assert_eq!(log.rows().count(), 0, "not read as a log");
        log.push(m(1));
        log.merge(vec![m(2)]);
        assert_eq!(log.rows().count(), 2, "this run still shows its own");
        assert_eq!(fs::read(&p).unwrap(), bad, "the file is untouched");
        assert_eq!(fs::read_dir(p.parent().unwrap()).unwrap().count(), 1);
        let _ = fs::remove_dir_all(p.parent().unwrap());
    }

    #[test]
    fn a_rewrite_leaves_no_temp_file_and_two_logs_do_not_share_one() {
        let p = scratch("rewrite");
        let mut a = Log::open(Some(p.clone()));
        let mut b = Log::open(Some(p.clone()));
        for i in 0..CAP {
            a.push(m(i));
            b.push(m(i));
        }
        let names: Vec<_> = fs::read_dir(p.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, vec![std::ffi::OsString::from("mentions")]);
        let _ = fs::remove_dir_all(p.parent().unwrap());
    }

    #[test]
    fn survives_a_restart() {
        let p = scratch("restart");
        let mut log = Log::open(Some(p.clone()));
        log.push(m(1));
        log.push(m(2));
        let back = Log::open(Some(p.clone()));
        assert_eq!(back.rows().cloned().collect::<Vec<_>>(), vec![m(1), m(2)]);
        let _ = fs::remove_dir_all(p.parent().unwrap());
    }

    #[test]
    fn a_rows_emote_refs_survive_a_restart_and_a_bad_one_is_dropped() {
        let p = scratch("refs");
        let mut log = Log::open(Some(p.clone()));
        let mut kappa = emote::msg_ref("Kappa", "https://cdn.test/k.png", "twitch", false).unwrap();
        kappa.kind = RefKind::Pick;
        kappa.id = "25".into();
        let mut one = m(1);
        one.emotes = vec![kappa, Emote::gone("Old").unwrap()];
        log.push(one.clone());
        // a hand-edited ref with a non-https url is dropped, the rest of the row stays
        let mut f = fs::OpenOptions::new().append(true).open(&p).unwrap();
        writeln!(f, "{{\"p\":\"kick\",\"c\":\"c\",\"u\":\"u\",\"t\":\"hi\",\"e\":[[\"Bad\",\"http://x/y.png\",\"\",\"\",0,0]]}}").unwrap();
        let back = Log::open(Some(p.clone()));
        let rows: Vec<_> = back.rows().collect();
        assert_eq!(rows[0], &one);
        assert_eq!((rows[1].text.as_str(), rows[1].emotes.len()), ("hi", 0));
        let _ = fs::remove_dir_all(p.parent().unwrap());
    }

    #[test]
    fn keeps_only_the_newest_500_on_disk_and_in_memory() {
        let p = scratch("cap");
        let mut log = Log::open(Some(p.clone()));
        for i in 0..CAP + 120 {
            log.push(m(i));
        }
        assert_eq!(log.rows().count(), CAP);
        assert_eq!(log.rows().next().unwrap().user, "u120");
        let back = Log::open(Some(p.clone()));
        assert_eq!(back.rows().count(), CAP);
        assert_eq!(back.rows().last().unwrap().user, format!("u{}", CAP + 119));
        // the rewrite bounded the file (≤ CAP + the appends since)
        let lines = fs::read_to_string(&p).unwrap().lines().count();
        assert!(lines <= CAP + CAP, "{lines}");
        let _ = fs::remove_dir_all(p.parent().unwrap());
    }

    #[cfg(unix)]
    #[test]
    fn file_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let p = scratch("mode");
        let mut log = Log::open(Some(p.clone()));
        log.push(m(1));
        let mode = fs::metadata(&p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let _ = fs::remove_dir_all(p.parent().unwrap());
    }

    #[test]
    fn corrupt_and_hostile_rows_are_skipped_or_cleaned() {
        let p = scratch("bad");
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(
            &p,
            format!(
                "not json\n{}\n{{\"t\":\"\"}}\n{{\"p\":\"kick\",\"c\":\"c\",\"u\":\"u\",\"t\":\"hi\\u001b[2J\"}}\n",
                to_line(&m(1))
            ),
        )
        .unwrap();
        let log = Log::open(Some(p.clone()));
        let rows: Vec<_> = log.rows().collect();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1].text, "hi[2J"); // ESC stripped
        let _ = fs::remove_dir_all(p.parent().unwrap());
    }

    #[test]
    fn in_memory_log_never_touches_disk() {
        let mut log = Log::open(None);
        log.push(m(1));
        assert_eq!(log.rows().count(), 1);
    }

    #[test]
    fn times_persist_and_old_lines_without_one_still_read() {
        let p = scratch("times");
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(
            &p,
            "{\"p\":\"kick\",\"c\":\"c\",\"u\":\"u\",\"t\":\"old\"}\n",
        )
        .unwrap();
        let mut log = Log::open(Some(p.clone()));
        assert_eq!(log.rows().next().unwrap().at, 0);
        log.push(m(5));
        let back = Log::open(Some(p.clone()));
        let at: Vec<_> = back.rows().map(|r| r.at).collect();
        assert_eq!(at, vec![0, 1_005]);
        let _ = fs::remove_dir_all(p.parent().unwrap());
    }

    #[test]
    fn merge_interleaves_by_time_and_keeps_the_cap() {
        let p = scratch("merge");
        let mut log = Log::open(Some(p.clone()));
        log.push(m(1));
        log.push(m(5));
        log.merge(vec![m(3), m(0)]);
        let at: Vec<_> = log.rows().map(|r| r.at).collect();
        assert_eq!(at, vec![1_000, 1_001, 1_003, 1_005]);
        assert_eq!(Log::open(Some(p.clone())).rows().count(), 4);
        let many: Vec<_> = (0..CAP + 10).map(m).collect();
        log.merge(many);
        assert_eq!(log.rows().count(), CAP);
        assert_eq!(log.rows().last().unwrap().at, 1_000 + CAP as i64 + 9);
        let _ = fs::remove_dir_all(p.parent().unwrap());
    }
}
