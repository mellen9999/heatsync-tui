//! the live-channel picker behind `o`: who's live now, filter by typing, enter
//! to join. state, filtering, keys and row layout live here (pure, tested); the
//! fetch runs on a thread and main.rs just wires the pieces into the app.

use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use heatsync_core::{edit, sanitize, Platform};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use unicode_width::UnicodeWidthChar;

use crate::{hsauth, http, palette};
use heatsync_core::i18n::{tr, trf};

/// a fetched list is reused for this long when `o` is pressed again.
pub const CACHE_FOR: Duration = Duration::from_secs(30);
/// how many of the busiest streams the top section carries.
const TOP_LIMIT: u32 = 100;
/// the server's batch live check takes at most this many names per platform per call: more are asked
/// in more calls, never cut.
const STATUS_MAX: usize = 20;
/// names per platform asked about at all (five calls): a tab list longer than this is not a list.
const MINE_MAX: usize = 100;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Section {
    Following,
    Mine,
    Top,
}

impl Section {
    fn label(self) -> &'static str {
        match self {
            Section::Following => tr("picker.following"),
            Section::Mine => tr("picker.your_channels"),
            Section::Top => tr("picker.top_live"),
        }
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Entry {
    pub section: Section,
    pub platform: Platform,
    /// twitch/kick login, or the youtube video id (what chat subscribes by).
    pub name: String,
    pub display: String,
    pub viewers: Option<u64>,
    pub info: String,
    /// youtube: the other names this channel answers to (its channel id, its `@handle`), so a tab
    /// already open under one of them is the tab this row opens. empty for twitch and kick.
    pub also: Vec<String>,
}

impl Entry {
    /// the tab spec that joins it: `name`, `kick:name`, `yt:id`.
    pub fn spec(&self) -> String {
        spec_of(self.platform, &self.name)
    }
}

pub fn spec_of(p: Platform, name: &str) -> String {
    match p {
        Platform::Twitch => name.to_string(),
        Platform::Kick => format!("kick:{name}"),
        Platform::Youtube => format!("yt:{name}"),
    }
}

/// one fetch: your live channels first, then the busiest. the following section
/// is absent until the server offers follows to a cli token.
/// what a picker lists: the live list (`o`), the live categories, or what is live in one of them
/// (its slug; `/category`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Ask {
    #[default]
    Live,
    Categories,
    In(String),
    /// heatsync profiles whose name has these words (`/people`)
    People(String),
    /// heatsync's gif library: the words searched (none: the busiest) (`/gif`)
    Gifs(String),
}

#[derive(Clone, Debug, Default)]
pub struct Fetched {
    /// the question this answers: a picker takes only the answer to its own.
    pub ask: Ask,
    pub entries: Vec<Entry>,
    /// `Ask::Categories`: the categories, the most watched first.
    pub cats: Vec<http::Category>,
    /// `Ask::In`: the category's name as the server spells it.
    pub title: Option<String>,
    /// set when the main list failed, or some of your channels could not be checked (left out, never
    /// called offline) — shown as one line, literal entry still works.
    pub error: Option<String>,
}

impl Fetched {
    /// the channels the "your channels" section lists (live when it was fetched).
    pub fn mine(&self) -> Vec<(Platform, String)> {
        self.entries
            .iter()
            .filter(|e| e.section == Section::Mine)
            .map(|e| (e.platform, e.name.clone()))
            .collect()
    }
}

fn plat(s: &str) -> Option<Platform> {
    match s {
        "twitch" => Some(Platform::Twitch),
        "kick" => Some(Platform::Kick),
        "youtube" => Some(Platform::Youtube),
        _ => None,
    }
}

pub(crate) fn entry_of(s: &http::LiveStream) -> Option<Entry> {
    let platform = plat(&s.platform)?;
    let login = s
        .platform_usernames
        .get(&s.platform)
        .unwrap_or(&s.username)
        .to_lowercase();
    let name = match platform {
        // a youtube row joins its video; one with none joins its channel, which the server
        // resolves to the stream live on it now
        Platform::Youtube => s
            .video_id
            .clone()
            .filter(|v| heatsync_core::ytname::video_id(v))
            .or_else(|| {
                s.channel_id
                    .clone()
                    .filter(|c| heatsync_core::ytname::channel_id(c))
            })?,
        // the name is what joins: only a real login of that platform is offered
        _ if !heatsync_core::tablegs::value_ok(platform, &login) => return None,
        _ => login,
    };
    // youtube's api hands its titles and names html-escaped (`&amp;`); they read as written
    let title = match platform {
        Platform::Youtube => unescape(&s.title),
        _ => s.title.clone(),
    };
    let info = match (s.category.is_empty(), title.is_empty()) {
        (false, false) => format!("{} · {}", s.category, title),
        (false, true) => s.category.clone(),
        _ => title,
    };
    // the shown words come from the platforms: one line, no control or bidi characters
    let one_line = |t: &str| sanitize::clean(&t.split_whitespace().collect::<Vec<_>>().join(" "));
    let shown = match platform {
        // a youtube row's username is its lowercased channel id; the channel's own name reads
        Platform::Youtube if !s.display_name.trim().is_empty() => unescape(&s.display_name),
        _ if s.username.is_empty() => s.platform.clone(),
        _ => s.username.clone(),
    };
    let also = match platform {
        Platform::Youtube => also_of(s, &name),
        _ => Vec::new(),
    };
    Some(Entry {
        section: Section::Top,
        platform,
        name,
        display: one_line(&shown),
        viewers: Some(s.viewer_count),
        info: one_line(&info),
        also,
    })
}

/// a youtube row's other tab names: its channel id (when the row joins by video) and its `@handle`.
/// only a name a tab can hold; a "handle" shaped like a channel id is no handle.
fn also_of(s: &http::LiveStream, name: &str) -> Vec<String> {
    use heatsync_core::ytname;
    let id = s
        .channel_id
        .iter()
        .filter(|c| ytname::channel_id(c) && c.as_str() != name);
    let handle = s.handle.as_deref().map(str::trim).and_then(|h| {
        let h = h.strip_prefix('@').unwrap_or(h);
        let at = format!("@{h}");
        (!ytname::channel_id(h) && ytname::name(&at).as_deref() == Some(at.as_str())).then_some(at)
    });
    id.cloned().chain(handle).collect()
}

/// html's character references as text, in one pass (`&amp;lt;` is `&lt;`, never `<`); one that
/// names no character stays as it was.
fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let named = rest.find(';').filter(|&end| end <= 10).and_then(|end| {
            let c = match &rest[1..end] {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                n => n
                    .strip_prefix("#x")
                    .or_else(|| n.strip_prefix("#X"))
                    .map(|h| u32::from_str_radix(h, 16))
                    .or_else(|| n.strip_prefix('#').map(str::parse))
                    .and_then(Result::ok)
                    .and_then(char::from_u32),
            }?;
            Some((c, end))
        });
        match named {
            Some((c, end)) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// blocking — run it on a thread. `mine` is every twitch/kick source in the
/// open tabs; the ones live now become the "your channels" section. `before` is
/// the names that section held last time: one the server could not check keeps its
/// place (neither live nor offline is known). `hs` is the heatsync login, when
/// there is one, for the "following" section. `heat` orders the top section hottest first.
pub fn fetch(
    mine: &[(Platform, String)],
    before: &[(Platform, String)],
    hs: Option<&hsauth::Client>,
    heat: bool,
) -> Fetched {
    let top = http::live_top(TOP_LIMIT, heat);
    let pick = |p: Platform, from: &[(Platform, String)], cap: usize| -> Vec<String> {
        let mut v: Vec<String> = Vec::new();
        for (q, n) in from {
            let n = n.to_lowercase();
            if *q == p && !v.contains(&n) && v.len() < cap {
                v.push(n);
            }
        }
        v
    };
    let (tw, kk) = (
        pick(Platform::Twitch, mine, MINE_MAX),
        pick(Platform::Kick, mine, MINE_MAX),
    );
    let was = (
        pick(Platform::Twitch, before, usize::MAX),
        pick(Platform::Kick, before, usize::MAX),
    );
    let (live, unchecked) = live_batched(&tw, &kk, &was, http::live_status);
    let following = hs.and_then(|c| c.following()).map(|v| {
        v.into_iter()
            .filter_map(|s| serde_json::from_value(s).ok())
            .collect()
    });
    let mut got = assemble(top, live, following);
    if unchecked && got.error.is_none() {
        got.error = Some(tr("picker.unchecked").into());
    }
    got
}

/// the live names, twitch then kick.
pub(crate) type Live = (Vec<String>, Vec<String>);

/// the live check in batches of [`STATUS_MAX`] names per platform, the answers put together. only a name that
/// was asked about is believed, in either list. a name the server could not check (`unknown`, or a whole
/// batch that got no answer) is left unknown: it stays in the list if `before` had it live, else it is simply
/// not listed, and the second value says some were not checked. never "offline". no answer at all and
/// nothing kept is `None`; nothing to ask is an empty answer.
pub(crate) fn live_batched(
    tw: &[String],
    kk: &[String],
    before: &Live,
    ask: impl Fn(&[String], &[String]) -> Option<http::LiveStatus>,
) -> (Option<Live>, bool) {
    let calls = tw.len().max(kk.len()).div_ceil(STATUS_MAX);
    let part = |v: &[String], i: usize| {
        v.get(i * STATUS_MAX..)
            .map_or(Vec::new(), |r| r[..r.len().min(STATUS_MAX)].to_vec())
    };
    // of what the server named, only what was asked about
    let asked = |named: &[String], from: &[String], into: &mut Vec<String>| {
        for n in named {
            let n = n.to_lowercase();
            if from.contains(&n) && !into.contains(&n) {
                into.push(n);
            }
        }
    };
    let (mut live, mut unknown, mut missed): (Live, Live, usize) = Default::default();
    for i in 0..calls {
        let (ts, ks) = (part(tw, i), part(kk, i));
        match ask(&ts, &ks) {
            Some(st) => {
                asked(&st.live, &ts, &mut live.0);
                asked(&st.kick_live, &ks, &mut live.1);
                asked(&st.unknown, &ts, &mut unknown.0);
                asked(&st.kick_unknown, &ks, &mut unknown.1);
            }
            None => {
                missed += 1;
                unknown.0.extend(ts);
                unknown.1.extend(ks);
            }
        }
    }
    let unchecked = !unknown.0.is_empty() || !unknown.1.is_empty();
    let kept = |was: &[String], unk: &[String], into: &mut Vec<String>| {
        for n in unk {
            if was.contains(n) && !into.contains(n) {
                into.push(n.clone());
            }
        }
    };
    kept(&before.0, &unknown.0, &mut live.0);
    kept(&before.1, &unknown.1, &mut live.1);
    if calls > 0 && missed == calls && live.0.is_empty() && live.1.is_empty() {
        return (None, true);
    }
    (Some(live), unchecked)
}

/// `--mock` is offline: the list is a fixed one, never the real live list.
pub fn demo() -> Fetched {
    let ls = |user: &str,
              platform: &str,
              viewers: u64,
              category: &str,
              title: &str|
     -> http::LiveStream {
        serde_json::from_value(serde_json::json!({
            "username": user, "platform": platform, "viewerCount": viewers,
            "category": category, "title": title,
        }))
        .expect("a canned stream")
    };
    let top = vec![
        ls(
            "mockstreamer",
            "twitch",
            12400,
            "just chatting",
            "a demo stream, nothing here is live",
        ),
        ls("x_7", "twitch", 9100, "games", "the demo list is fixed"),
        ls("mockkicker", "kick", 3300, "irl", "offline demo"),
    ];
    // two people you follow, live, so `*` has something to open in the demo too
    let following = vec![
        ls("mockfriend", "twitch", 800, "art", "a demo follow"),
        ls("mockpal", "kick", 200, "music", "another demo follow"),
    ];
    assemble(
        Some(top),
        Some((vec!["x_7".into()], Vec::new())),
        Some(following),
    )
}

/// the three answers → one ordered list: following, your channels, top live.
/// a stream shows once, in the first section that has it. no top answer is an
/// error line (the list is useless without it); the other two just go missing.
pub fn assemble(
    top: Option<Vec<http::LiveStream>>,
    live: Option<(Vec<String>, Vec<String>)>,
    following: Option<Vec<http::LiveStream>>,
) -> Fetched {
    let mut out = Fetched::default();
    let Some(top) = top else {
        out.error = Some(tr("picker.load_failed").into());
        return out;
    };
    let pool: Vec<Entry> = top.iter().filter_map(entry_of).collect();
    let add = |out: &mut Fetched, e: Entry| {
        if !out
            .entries
            .iter()
            .any(|m| m.platform == e.platform && m.name == e.name)
        {
            out.entries.push(e);
        }
    };
    for e in following.iter().flatten().filter_map(entry_of) {
        add(
            &mut out,
            Entry {
                section: Section::Following,
                ..e
            },
        );
    }
    if let Some((tw_live, kk_live)) = live {
        let rows = tw_live
            .iter()
            .map(|n| (Platform::Twitch, n))
            .chain(kk_live.iter().map(|n| (Platform::Kick, n)));
        for (platform, n) in rows {
            let n = n.to_lowercase();
            let found = pool.iter().find(|e| e.platform == platform && e.name == n);
            add(
                &mut out,
                match found {
                    Some(e) => Entry {
                        section: Section::Mine,
                        ..e.clone()
                    },
                    None => Entry {
                        section: Section::Mine,
                        platform,
                        display: n.clone(),
                        name: n,
                        viewers: None,
                        info: tr("picker.live").into(),
                        also: Vec::new(),
                    },
                },
            );
        }
    }
    for e in pool {
        add(&mut out, e);
    }
    out
}

/// case-insensitive subsequence: every char of `q` appears in `hay`, in order.
pub fn fuzzy(q: &str, hay: &str) -> bool {
    let mut h = hay.chars().flat_map(char::to_lowercase);
    q.chars()
        .flat_map(char::to_lowercase)
        .all(|c| h.any(|x| x == c))
}

/// does the text look like something `o` can join literally: a name,
/// `kick:name`, `yt:id`, a youtube url, or a `+` merge of those.
pub fn looks_like_spec(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "_-:./=?&%+".contains(c))
}

/// a twitch, kick or youtube channel or stream address.
pub(crate) fn is_address(t: &str) -> bool {
    heatsync_core::chanurl::channel(t).is_some()
        || ((t.contains("youtube.com") || t.contains("youtu.be"))
            && heatsync_core::ytname::name(t).is_some())
}

pub enum Action {
    None,
    Close,
    /// join as a new tab (or focus it): the spec, and the other names the same channel may already be
    /// open under.
    Join(String, Vec<String>),
    /// add as a merged sub of the current tab.
    Merge(String),
    /// open every live follow not open yet (`*`): the following rows, whatever the filter shows.
    OpenFollows(Vec<Entry>),
    /// list what is live in this category (its slug).
    Category(String),
    /// open this heatsync profile's page (its username).
    Profile(String),
    /// put this gif's link in the message box (its address).
    Gif(String),
}

pub struct Picker {
    /// what is typed, as text: always `line`'s text (read it, never set it: `paste` and the keys edit it).
    pub filter: String,
    /// the filter's editor: the message box's own vi line, so every editing key works the same here.
    /// it starts in normal mode; `i`, `a`, `I`, `A` or `/` start typing.
    line: edit::Line,
    pub cursor: usize,
    pub fetched: Option<Fetched>,
    /// a refresh is in flight (the list shown may be a stale copy, or empty).
    pub loading: bool,
    pub ask: Ask,
}

fn core_key(code: heatsync_core::key::KeyCode) -> heatsync_core::key::KeyEvent {
    heatsync_core::key::KeyEvent::bare(code)
}

impl Picker {
    pub fn new(fetched: Option<Fetched>, loading: bool) -> Picker {
        let mut line = edit::Line::default();
        // the editor opens in insert; the picker opens in normal
        line.key(core_key(heatsync_core::key::KeyCode::Esc));
        Picker {
            filter: String::new(),
            line,
            cursor: 0,
            fetched,
            loading,
            ask: Ask::Live,
        }
    }

    /// an empty picker waiting for the answer to `ask`.
    pub fn asking(ask: Ask) -> Picker {
        Picker {
            ask,
            ..Picker::new(None, true)
        }
    }

    /// the categories passing the filter (`Ask::Categories`), in the server's order.
    pub fn cats(&self) -> Vec<&http::Category> {
        let q = self.filter.trim().to_lowercase();
        self.fetched
            .iter()
            .flat_map(|f| &f.cats)
            .filter(|c| q.is_empty() || c.name.to_lowercase().contains(&q) || fuzzy(&q, &c.slug))
            .collect()
    }

    fn count(&self) -> usize {
        match self.ask {
            Ask::Categories => self.cats().len(),
            _ => self.visible().len(),
        }
    }

    pub fn set(&mut self, f: Fetched) {
        self.fetched = Some(f);
        self.loading = false;
        self.clamp();
    }

    /// entries passing the filter, in section order (following, mine, top).
    pub fn visible(&self) -> Vec<&Entry> {
        let Some(f) = &self.fetched else {
            return Vec::new();
        };
        let q = self.filter.trim();
        let hit = |e: &&Entry| {
            q.is_empty()
                || fuzzy(q, &e.name)
                || fuzzy(q, &e.display)
                || e.info.to_lowercase().contains(&q.to_lowercase())
        };
        let all = &f.entries;
        [Section::Following, Section::Mine, Section::Top]
            .into_iter()
            .flat_map(|s| all.iter().filter(move |e| e.section == s))
            .filter(hit)
            .collect()
    }

    /// the live follows of the list, in the server's order.
    pub fn follows(&self) -> Vec<Entry> {
        self.fetched
            .iter()
            .flat_map(|f| &f.entries)
            .filter(|e| e.section == Section::Following)
            .cloned()
            .collect()
    }

    fn clamp(&mut self) {
        self.cursor = self.cursor.min(self.count().saturating_sub(1));
    }

    fn selected(&self) -> Option<String> {
        self.visible().get(self.cursor).map(|e| e.spec())
    }

    /// what enter joins: a pasted channel address, else the highlighted row, else the typed text if
    /// it can be a channel spec. an address names its channel even when a stream title holds it too.
    fn target(&self) -> Option<(String, Vec<String>)> {
        let t = self.filter.trim();
        if is_address(t) {
            return Some((t.to_string(), Vec::new()));
        }
        match self.visible().get(self.cursor) {
            Some(e) => Some((e.spec(), e.also.clone())),
            None => looks_like_spec(t).then(|| (t.to_string(), Vec::new())),
        }
    }

    fn step(&mut self, delta: isize) -> Action {
        let n = self.count();
        if n > 0 {
            self.cursor = self.cursor.saturating_add_signed(delta).min(n - 1);
        }
        Action::None
    }

    /// typing: keys edit the filter. the other mode (normal) moves the list and edits with vi's keys.
    pub fn typing(&self) -> bool {
        self.line.mode() == edit::Mode::Insert
    }

    /// a half-typed vi command (`d`, `3`, `f`…), for the header to echo.
    pub fn pending(&self) -> String {
        self.line.pending()
    }

    /// where the filter's cursor is, as a char index.
    pub fn at(&self) -> usize {
        self.line.cursor()
    }

    /// bring `filter` in line with the editor; a changed filter puts the list cursor back on top.
    fn sync(&mut self) {
        let t = self.line.text();
        if t != self.filter {
            self.filter = t;
            self.cursor = 0;
            self.clamp();
        }
    }

    /// hand a key to the filter's editor. the editor's own enter and esc never get here.
    fn edit(&mut self, k: KeyEvent) -> Action {
        if let Some(ck) = crate::key::to_core(k) {
            self.line.key(ck);
            self.sync();
        }
        Action::None
    }

    /// emptied, and back in normal mode.
    fn clear(&mut self) {
        self.line.reset();
        self.line.key(core_key(heatsync_core::key::KeyCode::Esc));
        self.sync();
    }

    /// a paste lands at the end of the filter, as typed text.
    pub fn paste(&mut self, s: &str) {
        if !self.typing() {
            self.edit(KeyEvent::new(KeyCode::Char('A'), KeyModifiers::SHIFT));
        }
        let at = self.line.cursor();
        self.line.replace_range(at, at, s);
        self.sync();
    }

    /// one key. `half` is how far ctrl-d and ctrl-u move: half the list's height.
    pub fn key(&mut self, k: KeyEvent, half: usize) -> Action {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let alt = k.modifiers.contains(KeyModifiers::ALT);
        // what both modes do the same: open, merge, move with the arrows
        match k.code {
            // a category row opens what is live in it; typed words name one by its slug
            KeyCode::Enter if self.ask == Ask::Categories => {
                let slug = match self.cats().get(self.cursor) {
                    Some(c) => c.slug.clone(),
                    None => crate::livecat::slug(&self.filter),
                };
                return if slug.is_empty() {
                    Action::None
                } else {
                    Action::Category(slug)
                };
            }
            // a profile row opens its page: nothing on the people list joins or merges
            KeyCode::Enter if matches!(self.ask, Ask::People(_)) => {
                return self
                    .visible()
                    .get(self.cursor)
                    .map_or(Action::None, |e| Action::Profile(e.name.clone()));
            }
            // a gif row puts its link in the box: nothing on the gif list joins or merges
            KeyCode::Enter if matches!(self.ask, Ask::Gifs(_)) => {
                return self
                    .visible()
                    .get(self.cursor)
                    .and_then(|e| e.also.first())
                    .map_or(Action::None, |u| Action::Gif(u.clone()));
            }
            KeyCode::Enter
                if k.modifiers
                    .intersects(KeyModifiers::SHIFT | KeyModifiers::ALT) =>
            {
                return self
                    .target()
                    .map_or(Action::None, |(s, _)| Action::Merge(s));
            }
            KeyCode::Enter => {
                return self
                    .target()
                    .map_or(Action::None, |(s, a)| Action::Join(s, a));
            }
            KeyCode::Down | KeyCode::Tab => return self.step(1),
            KeyCode::Up | KeyCode::BackTab => return self.step(-1),
            KeyCode::Char('n' | 'j') if ctrl => return self.step(1),
            KeyCode::Char('p' | 'k') if ctrl => return self.step(-1),
            _ => {}
        }
        // typing: the editor has every other key (letters, backspace, ctrl-w, left, right, esc to normal)
        // and `+` and `*` are letters
        if self.typing() {
            return self.edit(k);
        }
        // a half-typed vi command (`d`, `3`, `f`, `r`…) takes the next key whatever it is: `fj` finds a j
        if !self.line.pending().is_empty() {
            return self.edit(k);
        }
        let plain = !ctrl && !alt;
        match k.code {
            // esc clears a filter, and closes once there is none
            KeyCode::Esc if self.filter.is_empty() => Action::Close,
            KeyCode::Esc => {
                self.clear();
                Action::None
            }
            KeyCode::Char('j') if plain => self.step(1),
            KeyCode::Char('k') if plain => self.step(-1),
            KeyCode::Char('g') if plain => {
                self.cursor = 0;
                Action::None
            }
            KeyCode::Char('G') if plain => {
                self.cursor = self.count().saturating_sub(1);
                Action::None
            }
            KeyCode::Char('d') if ctrl => self.step(half as isize),
            KeyCode::Char('u') if ctrl => self.step(-(half as isize)),
            // `/` types at the end of the filter, like `A`
            KeyCode::Char('/') if plain => {
                self.edit(KeyEvent::new(KeyCode::Char('A'), KeyModifiers::SHIFT))
            }
            // `+` merges a stream and `*` opens follows: neither is on the category list, `*` not in a category
            KeyCode::Char('+') if plain => {
                if self.ask != Ask::Live && !matches!(self.ask, Ask::In(_)) {
                    Action::None
                } else {
                    self.selected().map_or(Action::None, Action::Merge)
                }
            }
            KeyCode::Char('*') if plain => {
                if self.ask == Ask::Live {
                    Action::OpenFollows(self.follows())
                } else {
                    Action::None
                }
            }
            _ => self.edit(k),
        }
    }
}

/// 12345 → `12.3k`, 1_250_000 → `1.3m`.
pub fn compact(n: u64) -> String {
    match n {
        0..=999 => n.to_string(),
        1_000..=9_999 => format!("{:.1}k", n as f64 / 1e3),
        10_000..=999_999 => format!("{}k", n / 1000),
        _ => format!("{:.1}m", n as f64 / 1e6),
    }
}

/// `s` in at most `w` columns: whole when it fits, else cut with `…` in the last column. the cut
/// counts each character on its own (an emoji sequence as its parts), so it never runs past `w`.
pub(crate) fn clip(s: &str, w: usize) -> String {
    let width = |c: char| UnicodeWidthChar::width(c).unwrap_or(0);
    if unicode_width::UnicodeWidthStr::width(s) <= w {
        return s.to_string();
    }
    if w == 0 {
        return String::new();
    }
    let mut out = String::new();
    let mut used = 0;
    for c in s.chars() {
        if used + width(c) > w - 1 {
            break;
        }
        out.push(c);
        used += width(c);
    }
    out.push('…');
    out
}

pub(crate) fn tag(p: Platform) -> &'static str {
    match p {
        Platform::Twitch => "[T]",
        Platform::Kick => "[K]",
        Platform::Youtube => "[Y]",
    }
}

fn row(e: &Entry, w: usize, selected: bool) -> Line<'static> {
    const NAME_W: usize = 22;
    let name = clip(&e.display, NAME_W);
    let pad = NAME_W.saturating_sub(unicode_width::UnicodeWidthStr::width(name.as_str()));
    let viewers = e.viewers.map_or("-".to_string(), compact);
    let head = format!(
        " {} {}{} {:>6}  ",
        tag(e.platform),
        name,
        " ".repeat(pad),
        viewers
    );
    let info_w = w.saturating_sub(unicode_width::UnicodeWidthStr::width(head.as_str()));
    let info = clip(&e.info, info_w);
    if selected {
        // reversed, no platform color: a colored fill behind text is mud.
        let line = format!("{head}{info}");
        let pad = w.saturating_sub(unicode_width::UnicodeWidthStr::width(line.as_str()));
        return Line::from(Span::styled(
            format!("{line}{}", " ".repeat(pad)),
            palette::SEL,
        ));
    }
    Line::from(vec![
        Span::raw(" "),
        Span::styled(tag(e.platform), palette::platform(e.platform)),
        Span::styled(
            format!(" {}{} {:>6}  ", name, " ".repeat(pad), viewers),
            palette::TEXT,
        ),
        Span::styled(info, palette::DIM),
    ])
}

impl Picker {
    /// the prompt line + as many list rows as fit in `h`, scrolled to keep the
    /// cursor on screen. section headers are bold; the cursor row is reversed.
    pub fn lines(&self, w: u16, h: u16) -> Vec<Line<'static>> {
        let w = w as usize;
        // the tag names the mode, as the message box does: the filter is edited the same way
        let tag = if self.typing() {
            format!(" {} ", tr("picker.mode_pick"))
        } else {
            format!(" {} {} ", tr("picker.mode_pick"), tr("draw.normal"))
        };
        let mut head = vec![
            Span::styled(tag, palette::TAG),
            Span::styled(" ❯ ", palette::TEXT),
        ];
        // the cursor is a reversed cell on the character it stands on, or past the end: the box's own
        let chars: Vec<char> = self.filter.chars().collect();
        let at = self.at().min(chars.len());
        let text = |r: std::ops::Range<usize>| {
            Span::styled(chars[r].iter().collect::<String>(), palette::TEXT)
        };
        head.push(text(0..at));
        if at < chars.len() {
            head.push(Span::styled(chars[at].to_string(), palette::SEL));
            head.push(text(at + 1..chars.len()));
        } else {
            head.push(Span::styled(" ", palette::SEL));
        }
        if !self.pending().is_empty() {
            head.push(Span::styled(format!("  {}", self.pending()), palette::HEAD));
        }
        if self.loading {
            head.push(Span::styled(
                format!("   {}", tr("picker.loading")),
                palette::DIM,
            ));
        }
        let mut out = vec![Line::from(head)];
        if let Some(err) = self.fetched.as_ref().and_then(|f| f.error.as_ref()) {
            out.push(Line::from(Span::styled(format!(" {err}"), palette::WARN)));
        }

        let vis = self.visible();
        let mut body: Vec<Line<'static>> = Vec::new();
        let mut cursor_at = 0;
        let mut last: Option<Section> = None;
        let bold = Style::new().add_modifier(Modifier::BOLD);
        if self.ask == Ask::Categories {
            let cats = self.cats();
            if !cats.is_empty() {
                body.push(Line::from(Span::styled(
                    format!(" {}", tr("livecat.heading")),
                    bold,
                )));
            }
            for (i, c) in cats.iter().enumerate() {
                if i == self.cursor {
                    cursor_at = body.len();
                }
                body.push(crate::livecat::row(c, w, i == self.cursor));
            }
            if cats.is_empty() && self.fetched.is_some() {
                body.push(Line::from(Span::styled(
                    format!(" {}", tr("livecat.no_match")),
                    palette::DIM,
                )));
            }
        }
        for (i, e) in vis.iter().enumerate() {
            if last != Some(e.section) {
                let label = match (
                    &self.ask,
                    self.fetched.as_ref().and_then(|f| f.title.as_deref()),
                ) {
                    (Ask::In(_), Some(t)) => trf("livecat.live_in", &[("name", t)]),
                    (Ask::People(q), _) => trf("profiles.heading", &[("q", q)]),
                    (Ask::Gifs(q), _) if q.is_empty() => tr("gifs.top").to_string(),
                    (Ask::Gifs(q), _) => trf("gifs.heading", &[("q", q)]),
                    _ => e.section.label().to_string(),
                };
                body.push(Line::from(Span::styled(format!(" {label}"), bold)));
                last = Some(e.section);
            }
            if i == self.cursor {
                cursor_at = body.len();
            }
            body.push(if matches!(self.ask, Ask::Gifs(_)) {
                crate::gifpick::row(e, w, i == self.cursor)
            } else {
                row(e, w, i == self.cursor)
            });
        }
        let none_live = self
            .fetched
            .as_ref()
            .is_some_and(|f| f.entries.is_empty() && f.error.is_none());
        if matches!(self.ask, Ask::In(_)) && none_live {
            body.push(Line::from(Span::styled(
                format!(" {}", tr("livecat.nothing_live")),
                palette::DIM,
            )));
        } else if matches!(self.ask, Ask::Gifs(_)) && none_live {
            body.push(Line::from(Span::styled(
                format!(" {}", tr("gifs.none")),
                palette::DIM,
            )));
        } else if matches!(self.ask, Ask::People(_)) && none_live {
            body.push(Line::from(Span::styled(
                format!(" {}", tr("profiles.none")),
                palette::DIM,
            )));
        } else if vis.is_empty() && self.fetched.is_some() && self.ask != Ask::Categories {
            let t = self.filter.trim();
            let msg = if looks_like_spec(t) {
                format!(" {}", trf("picker.no_match_join", &[("spec", t)]))
            } else {
                format!(" {}", tr("picker.no_match"))
            };
            body.push(Line::from(Span::styled(msg, palette::DIM)));
        }
        let room = (h as usize).saturating_sub(out.len());
        let start = if cursor_at < room {
            0
        } else {
            cursor_at + 1 - room
        };
        // keep the section header glued to the first row after a scroll.
        out.extend(body.into_iter().skip(start).take(room));
        out
    }
}

/// a cached fetch and when it landed.
pub struct Cache(pub Option<(Instant, Fetched)>);

impl Cache {
    pub fn fresh(&self) -> Option<&Fetched> {
        self.0
            .as_ref()
            .filter(|(t, _)| t.elapsed() < CACHE_FOR)
            .map(|(_, f)| f)
    }
    /// a followed channel went live / offline: keep the rows for display but
    /// make the next open refetch.
    pub fn stale(&mut self) {
        if let (Some((t, _)), Some(old)) = (
            self.0.as_mut(),
            Instant::now().checked_sub(CACHE_FOR + Duration::from_secs(1)),
        ) {
            *t = old;
        }
    }
    pub fn any(&self) -> Option<&Fetched> {
        self.0.as_ref().map(|(_, f)| f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(section: Section, platform: Platform, name: &str, v: u64, info: &str) -> Entry {
        Entry {
            section,
            platform,
            name: name.into(),
            display: name.into(),
            viewers: Some(v),
            info: info.into(),
            also: Vec::new(),
        }
    }

    fn picker() -> Picker {
        let entries = vec![
            e(
                Section::Mine,
                Platform::Twitch,
                "x_7",
                20_000,
                "just chatting",
            ),
            e(
                Section::Top,
                Platform::Kick,
                "absi",
                124_809,
                "kings league",
            ),
            e(Section::Top, Platform::Twitch, "k_cstrm1", 90_000, "irl"),
            e(Section::Top, Platform::Youtube, "VID123", 5_000, "lofi"),
        ];
        Picker::new(
            Some(Fetched {
                entries,
                error: None,
                ..Default::default()
            }),
            false,
        )
    }

    fn k(c: KeyCode) -> KeyEvent {
        KeyEvent::new(c, KeyModifiers::NONE)
    }

    /// `i`, then the letters.
    fn type_str(p: &mut Picker, s: &str) {
        p.key(k(KeyCode::Char('i')), 4);
        for c in s.chars() {
            p.key(k(KeyCode::Char(c)), 4);
        }
    }

    #[test]
    fn fuzzy_is_a_case_insensitive_subsequence() {
        assert!(fuzzy("kc", "K_cStrm1"));
        assert!(fuzzy("", "x"));
        assert!(!fuzzy("ck", "k_cstrm1"));
        assert!(!fuzzy("zz", "x_7"));
    }

    #[test]
    fn mine_comes_before_top_whatever_the_input_order() {
        let mut f = picker().fetched.unwrap();
        f.entries.reverse();
        let p = Picker::new(Some(f), false);
        let secs: Vec<_> = p.visible().iter().map(|e| e.section).collect();
        assert_eq!(secs[0], Section::Mine);
        assert!(secs[1..].iter().all(|s| *s == Section::Top));
    }

    fn ls(user: &str, platform: &str, v: u64) -> http::LiveStream {
        serde_json::from_value(serde_json::json!({
            "username": user, "platform": platform, "viewerCount": v, "category": "c", "title": "t",
        }))
        .unwrap()
    }

    fn names(prefix: &str, n: usize) -> Vec<String> {
        (0..n).map(|i| format!("{prefix}{i}")).collect()
    }

    fn status(live: &[&str], kick: &[&str], unk: &[&str], kunk: &[&str]) -> http::LiveStatus {
        let v = |a: &[&str]| a.iter().map(|s| s.to_string()).collect();
        http::LiveStatus {
            live: v(live),
            kick_live: v(kick),
            unknown: v(unk),
            kick_unknown: v(kunk),
            ..Default::default()
        }
    }

    const NONE: &Live = &(Vec::new(), Vec::new());

    #[test]
    fn more_than_twenty_names_are_asked_in_batches_not_cut() {
        let kk = names("k", 45);
        let calls = std::cell::RefCell::new(Vec::new());
        let (live, missed) = live_batched(&names("t", 3), &kk, NONE, |t, k| {
            calls.borrow_mut().push((t.len(), k.len()));
            let ends4: Vec<&str> = k
                .iter()
                .filter(|n| n.ends_with('4'))
                .map(|s| s.as_str())
                .collect();
            Some(status(&[], &ends4, &[], &[]))
        });
        assert_eq!(*calls.borrow(), [(3, 20), (0, 20), (0, 5)]);
        assert!(!missed);
        // k4, k14, k24, k34, k44: every batch's answer is kept
        assert_eq!(live.unwrap().1.len(), 5);
    }

    #[test]
    fn a_batch_with_no_answer_is_unchecked_not_offline() {
        let kk = names("k", 25);
        let (live, missed) = live_batched(&[], &kk, NONE, |_, k| {
            (k[0] != "k0").then(|| status(&[], &[&k[0]], &[], &[]))
        });
        assert_eq!(live.unwrap().1, ["k20"], "the answered batch stays");
        assert!(missed);
        let (none, missed) = live_batched(&[], &kk, NONE, |_, _| None);
        assert!(none.is_none() && missed);
        assert_eq!(
            live_batched(&[], &[], NONE, |_, _| None),
            (Some((Vec::new(), Vec::new())), false)
        );
    }

    #[test]
    fn a_name_the_server_could_not_check_keeps_its_place_and_is_never_offline() {
        let (tw, kk) = (names("t", 2), names("k", 3));
        // k1 was live last time, k2 was not; the server could check neither, nor t1
        let before: Live = (Vec::new(), vec!["k1".into()]);
        let (live, unchecked) = live_batched(&tw, &kk, &before, |_, _| {
            Some(status(&["t0"], &["k0"], &["t1"], &["k1", "k2"]))
        });
        let live = live.unwrap();
        assert_eq!(
            live.0,
            ["t0"],
            "t1 was not live before: not listed, not offline"
        );
        assert_eq!(live.1, ["k0", "k1"], "k1 keeps its place, k2 was not there");
        assert!(unchecked, "and the line says some were not checked");
        // the same answer with the fields absent (an older server) is today's: k1 is offline
        let (live, unchecked) = live_batched(&tw, &kk, &before, |_, _| {
            Some(status(&["t0"], &["k0"], &[], &[]))
        });
        assert_eq!(live.unwrap().1, ["k0"]);
        assert!(!unchecked);
    }

    #[test]
    fn a_name_that_was_not_asked_about_is_ignored_in_every_list() {
        let (live, unchecked) = live_batched(&names("t", 1), &names("k", 1), NONE, |_, _| {
            Some(status(
                &["evil", "T0"],
                &["evil2", "k0"],
                &["evil3"],
                &["evil4"],
            ))
        });
        let live = live.unwrap();
        assert_eq!(
            (live.0, live.1),
            (vec!["t0".to_string()], vec!["k0".to_string()])
        );
        assert!(
            !unchecked,
            "an unknown name nobody asked about says nothing"
        );
        // a kept name must also have been asked now
        let before: Live = (Vec::new(), vec!["gone".into()]);
        let (live, _) = live_batched(&[], &names("k", 1), &before, |_, _| {
            Some(status(&[], &[], &[], &["gone"]))
        });
        assert!(live.unwrap().1.is_empty());
    }

    #[test]
    fn a_batch_with_no_answer_keeps_what_was_live_before() {
        let before: Live = (Vec::new(), vec!["k1".into()]);
        let (live, unchecked) = live_batched(&[], &names("k", 3), &before, |_, _| None);
        assert_eq!(live.unwrap().1, ["k1"]);
        assert!(unchecked);
    }

    #[test]
    fn the_answer_parses_with_or_without_the_unknown_lists() {
        let old: http::LiveStatus =
            serde_json::from_str(r#"{"live":["a"],"kickLive":[]}"#).unwrap();
        assert!(old.unknown.is_empty() && old.kick_unknown.is_empty());
        let new: http::LiveStatus = serde_json::from_str(
            r#"{"live":[],"kickLive":[],"unknown":["a"],"kickUnknown":["b"]}"#,
        )
        .unwrap();
        assert_eq!(
            (new.unknown, new.kick_unknown),
            (vec!["a".into()], vec!["b".into()])
        );
    }

    #[test]
    fn a_youtube_row_joins_its_video_else_its_channel_else_is_left_out() {
        let yt = |extra: serde_json::Value| {
            let mut v =
                serde_json::json!({"username": "u", "platform": "youtube", "viewerCount": 1});
            v.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            entry_of(&serde_json::from_value(v).unwrap()).map(|e| e.name)
        };
        let uc = "UCexample000000000000004";
        assert_eq!(
            yt(serde_json::json!({"videoId": "EnqVvJ6PExE", "channelId": uc})).as_deref(),
            Some("EnqVvJ6PExE")
        );
        assert_eq!(
            yt(serde_json::json!({"videoId": "", "channelId": uc})).as_deref(),
            Some(uc)
        );
        assert_eq!(
            yt(serde_json::json!({"videoId": "", "channelId": "nope"})),
            None
        );
        assert_eq!(yt(serde_json::json!({})), None);
        // a video id that is not one is not joined as one (it would read as a @handle)
        assert_eq!(
            yt(serde_json::json!({"videoId": "p_7", "channelId": uc})).as_deref(),
            Some(uc)
        );
    }

    fn yt_row(extra: serde_json::Value) -> http::LiveStream {
        let mut v = serde_json::json!({"username": "u", "platform": "youtube", "viewerCount": 1});
        v.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn a_youtube_row_carries_the_other_names_its_channel_answers_to() {
        let uc = "UCexample000000000000004";
        let also = |extra: serde_json::Value| entry_of(&yt_row(extra)).unwrap().also;
        let vid = "EnqVvJ6PExE";
        // named by its video: the channel id and the handle (with its `@`, case as sent)
        assert_eq!(
            also(serde_json::json!({"videoId": vid, "channelId": uc, "handle": "Streamer"})),
            [uc, "@Streamer"]
        );
        // named by its channel id: only the handle is another name
        assert_eq!(
            also(serde_json::json!({"videoId": "", "channelId": uc, "handle": "streamer"})),
            ["@streamer"]
        );
        // no handle (an older server, or youtube gave none): the channel id alone
        assert_eq!(
            also(serde_json::json!({"videoId": vid, "channelId": uc})),
            [uc]
        );
        assert!(also(serde_json::json!({"videoId": vid})).is_empty());
        // a handle that is a channel id, or is no handle at all, is no name
        for bad in [uc, "a b", "x/y", "", "@", "@@x"] {
            assert_eq!(
                also(serde_json::json!({"videoId": vid, "channelId": uc, "handle": bad})),
                [uc],
                "{bad:?}"
            );
        }
        // twitch and kick rows carry nothing
        for platform in ["twitch", "kick"] {
            assert!(entry_of(&ls("x_7", platform, 1)).unwrap().also.is_empty());
        }
    }

    #[test]
    fn a_live_row_parses_with_or_without_a_handle() {
        let yt = yt_row(serde_json::json!({"channelId": "UCexample000000000000004"}));
        assert_eq!(yt.handle, None);
        let yt = yt_row(serde_json::json!({"handle": "streamer"}));
        assert_eq!(yt.handle.as_deref(), Some("streamer"));
    }

    #[test]
    fn enter_on_a_youtube_row_hands_over_its_other_names() {
        let uc = "UCexample000000000000004";
        let row = yt_row(
            serde_json::json!({"videoId": "EnqVvJ6PExE", "channelId": uc, "handle": "streamer"}),
        );
        let f = Fetched {
            entries: vec![entry_of(&row).unwrap()],
            error: None,
            ..Default::default()
        };
        let mut p = Picker::new(Some(f), false);
        match p.key(k(KeyCode::Enter), 4) {
            Action::Join(s, also) => {
                assert_eq!(s, "yt:EnqVvJ6PExE");
                assert_eq!(also, [uc, "@streamer"]);
            }
            _ => panic!("expected join"),
        }
    }

    #[test]
    fn a_youtube_row_shows_the_channel_name_and_no_row_shows_control_or_bidi_characters() {
        let e = |v: serde_json::Value| entry_of(&serde_json::from_value(v).unwrap()).unwrap();
        let uc = "UCexample000000000000004";
        let yt = e(
            serde_json::json!({"username": uc.to_lowercase(), "displayName": "BIGTV24X7",
            "platform": "youtube", "channelId": uc}),
        );
        assert_eq!((yt.display.as_str(), yt.name.as_str()), ("BIGTV24X7", uc));
        let bare = e(
            serde_json::json!({"username": "u", "displayName": " ", "platform": "youtube",
            "channelId": uc}),
        );
        assert_eq!(bare.display, "u", "no name given: the username stays");
        let tw = e(
            serde_json::json!({"username": "x_7", "displayName": "x_7", "platform": "twitch",
            "category": "just\nchatting", "title": "hi\u{1b}]0;owned\u{7}\u{202e}there"}),
        );
        assert_eq!(
            tw.display, "x_7",
            "twitch and kick show the login you would type"
        );
        assert_eq!(tw.info, "just chatting · hi]0;ownedthere");
    }

    #[test]
    fn assemble_orders_following_then_mine_then_top_and_shows_each_once() {
        let top = vec![
            ls("big", "twitch", 9),
            ls("x_7", "twitch", 5),
            ls("fol", "kick", 4),
        ];
        let f = assemble(
            Some(top),
            Some((vec!["x_7".into(), "quiet".into()], vec![])),
            Some(vec![ls("fol", "kick", 4)]),
        );
        let got: Vec<(Section, &str)> = f
            .entries
            .iter()
            .map(|e| (e.section, e.name.as_str()))
            .collect();
        assert_eq!(
            got,
            vec![
                (Section::Following, "fol"),
                (Section::Mine, "x_7"),
                (Section::Mine, "quiet"),
                (Section::Top, "big"),
            ]
        );
        assert_eq!(f.entries[1].viewers, Some(5));
        assert_eq!(f.entries[2].viewers, None);
        assert!(f.error.is_none());
    }

    #[test]
    fn no_login_means_no_following_section_and_no_top_means_an_error_line() {
        let f = assemble(Some(vec![ls("big", "twitch", 9)]), None, None);
        assert!(f.entries.iter().all(|e| e.section == Section::Top));
        let f = assemble(None, None, Some(vec![ls("fol", "kick", 4)]));
        assert!(f.entries.is_empty() && f.error.is_some());
    }

    #[test]
    fn following_rows_lead_the_visible_list() {
        let f = assemble(
            Some(vec![ls("big", "twitch", 9)]),
            None,
            Some(vec![ls("fol", "kick", 4)]),
        );
        let p = Picker::new(Some(f), false);
        assert_eq!(p.visible()[0].name, "fol");
        let text: String = p.lines(60, 10)[1]
            .spans
            .iter()
            .map(|s| s.content.as_ref())
            .collect();
        assert!(text.contains("following"));
    }

    #[test]
    fn filter_narrows_and_resets_the_cursor() {
        let mut p = picker();
        p.key(k(KeyCode::Down), 4);
        type_str(&mut p, "kc");
        let names: Vec<_> = p.visible().iter().map(|e| e.name.clone()).collect();
        assert_eq!(names, vec!["k_cstrm1"]);
        assert_eq!(p.cursor, 0);
    }

    #[test]
    fn enter_joins_the_selected_row_with_its_platform_prefix() {
        let mut p = picker();
        p.key(k(KeyCode::Down), 4);
        match p.key(k(KeyCode::Enter), 4) {
            Action::Join(s, _) => assert_eq!(s, "kick:absi"),
            _ => panic!("expected join"),
        }
        let mut p = picker();
        type_str(&mut p, "vid");
        match p.key(k(KeyCode::Enter), 4) {
            Action::Join(s, _) => assert_eq!(s, "yt:VID123"),
            _ => panic!("expected join"),
        }
    }

    #[test]
    fn a_youtube_title_reads_as_written_not_html_escaped() {
        assert_eq!(
            unescape("live score &amp; commentary"),
            "live score & commentary"
        );
        assert_eq!(
            unescape("it&#39;s &quot;on&quot; &lt;3 &#x1F525;"),
            "it's \"on\" <3 🔥"
        );
        assert_eq!(unescape("&amp;lt; once"), "&lt; once");
        for kept in [
            "a & b",
            "&",
            "&;",
            "&nbspx;",
            "&#xZZ;",
            "&#1114112;",
            "&amp",
            "&verylongname;",
        ] {
            assert_eq!(unescape(kept), kept);
        }
        let row = |platform: &str| {
            let v = serde_json::json!({"platform": platform, "username": "somechannel",
                "videoId": "dQw4w9WgXcQ", "title": "q&amp;a &#27;[31m", "viewerCount": 5});
            entry_of(&serde_json::from_value(v).unwrap()).unwrap().info
        };
        // decoded, and what the decoding made is cleaned like any other word
        assert_eq!(row("youtube"), "q&a [31m");
        assert_eq!(row("twitch"), "q&amp;a &#27;[31m");
    }

    #[test]
    fn clip_never_passes_its_width_and_marks_every_cut() {
        let w = |s: &str| unicode_width::UnicodeWidthStr::width(s);
        assert_eq!(clip("abc", 3), "abc");
        assert_eq!(clip("abcd", 3), "ab…");
        assert_eq!(clip("abcd", 0), "");
        assert_eq!(clip("abcd", 1), "…");
        // a wide character that would straddle the last column
        assert_eq!(clip("ab日本", 4), "ab…");
        assert_eq!(clip("a日本", 4), "a日…");
        // a mark on the last letter that fits stays on it
        assert_eq!(clip("ae\u{301}xyz", 3), "ae\u{301}…");
        for s in [
            "日本語のテキスト",
            "e\u{301}e\u{301}e\u{301}e\u{301}",
            "👍🏽👍🏽👍🏽",
            "abcdef",
        ] {
            for n in 0..12 {
                let c = clip(s, n);
                assert!(w(&c) <= n, "{s:?} at {n}: {c:?}");
                assert_eq!(c == s, w(s) <= n, "{s:?} at {n}: {c:?}");
            }
        }
    }

    #[test]
    fn a_pasted_address_joins_its_channel_even_when_a_title_holds_it() {
        let mut f = demo();
        f.entries[0].info = "follow me at https://www.twitch.tv/x_7".into();
        let mut p = Picker::new(Some(f), false);
        p.paste("https://www.twitch.tv/x_7");
        assert_eq!(p.visible().len(), 1, "the title matches");
        match p.key(k(KeyCode::Enter), 4) {
            Action::Join(s, _) => assert_eq!(s, "https://www.twitch.tv/x_7"),
            _ => panic!("expected the address joined"),
        }
    }

    #[test]
    fn unmatched_spec_text_joins_literally() {
        let mut p = picker();
        type_str(&mut p, "kick:someone_new");
        assert!(p.visible().is_empty());
        match p.key(k(KeyCode::Enter), 4) {
            Action::Join(s, _) => assert_eq!(s, "kick:someone_new"),
            _ => panic!("expected literal join"),
        }
        let mut p = picker();
        type_str(&mut p, "a b!");
        assert!(matches!(p.key(k(KeyCode::Enter), 4), Action::None));
    }

    #[test]
    fn spec_shapes() {
        for ok in [
            "x_7",
            "kick:x_7",
            "yt:abc-_1",
            "https://youtu.be/abc?t=3",
            "a+kick:a",
        ] {
            assert!(looks_like_spec(ok), "{ok}");
        }
        for bad in ["", "two words", "bad!", "ünï"] {
            assert!(!looks_like_spec(bad), "{bad}");
        }
    }

    #[test]
    fn arrows_and_ctrl_np_clamp_at_the_ends() {
        let mut p = picker();
        p.key(k(KeyCode::Up), 4);
        assert_eq!(p.cursor, 0);
        for _ in 0..10 {
            p.key(KeyEvent::new(KeyCode::Char('n'), KeyModifiers::CONTROL), 4);
        }
        assert_eq!(p.cursor, 3);
        p.key(KeyEvent::new(KeyCode::Char('p'), KeyModifiers::CONTROL), 4);
        assert_eq!(p.cursor, 2);
    }

    fn ch(p: &mut Picker, c: char) -> Action {
        p.key(k(KeyCode::Char(c)), 4)
    }

    fn names_of(p: &Picker) -> Vec<String> {
        p.visible().iter().map(|e| e.name.clone()).collect()
    }

    #[test]
    fn normal_j_and_k_move_and_g_big_g_jump() {
        let mut p = picker();
        ch(&mut p, 'j');
        assert_eq!(p.cursor, 1);
        ch(&mut p, 'j');
        assert_eq!(p.cursor, 2);
        ch(&mut p, 'k');
        assert_eq!(p.cursor, 1);
        ch(&mut p, 'G');
        assert_eq!(p.cursor, 3);
        ch(&mut p, 'j');
        assert_eq!(p.cursor, 3, "stops at the bottom");
        ch(&mut p, 'g');
        assert_eq!(p.cursor, 0);
        p.key(k(KeyCode::Down), 4);
        assert_eq!(p.cursor, 1, "arrows move too");
        p.key(k(KeyCode::Up), 4);
        assert_eq!(p.cursor, 0);
    }

    #[test]
    fn a_letter_in_normal_mode_never_types() {
        let mut p = picker();
        for c in ['q', 'z', 'm', 'n', 'v', 'o', 'Z', 'H', 'Q', 'U'] {
            assert!(matches!(ch(&mut p, c), Action::None));
        }
        assert!(p.filter.is_empty());
        assert_eq!(p.visible().len(), 4);
        assert!(!p.typing());
    }

    #[test]
    fn i_a_and_slash_start_typing_then_letters_filter() {
        for start in ['i', 'a', '/'] {
            let mut p = picker();
            ch(&mut p, start);
            assert!(p.filter.is_empty(), "{start} itself types nothing");
            // j and k are letters now, and `+` and `*` too
            for c in ['k', 'c'] {
                ch(&mut p, c);
            }
            assert_eq!(p.filter, "kc", "{start}");
            assert_eq!(names_of(&p), vec!["k_cstrm1"]);
            assert_eq!(p.cursor, 0);
        }
    }

    #[test]
    fn insert_keeps_moving_with_arrows_and_ctrl_np_and_enter_opens_the_row() {
        let mut p = picker();
        ch(&mut p, 'i');
        ch(&mut p, 'k');
        assert_eq!(names_of(&p), vec!["absi", "k_cstrm1"]);
        p.key(k(KeyCode::Down), 4);
        assert_eq!(p.cursor, 1);
        p.key(KeyEvent::new(KeyCode::Char('p'), KeyModifiers::CONTROL), 4);
        assert_eq!(p.cursor, 0);
        p.key(KeyEvent::new(KeyCode::Char('n'), KeyModifiers::CONTROL), 4);
        match p.key(k(KeyCode::Enter), 4) {
            Action::Join(s, _) => assert!(s.ends_with("k_cstrm1"), "{s}"),
            _ => panic!("expected the highlighted row joined"),
        }
        assert_eq!(p.filter, "k", "the letter typed, not moved on");
    }

    #[test]
    fn esc_in_insert_keeps_the_filter_then_esc_clears_then_esc_closes() {
        let mut p = picker();
        ch(&mut p, 'i');
        ch(&mut p, 'k');
        assert!(
            matches!(p.key(k(KeyCode::Esc), 4), Action::None),
            "back to normal"
        );
        assert_eq!(p.filter, "k", "the filter is kept");
        // normal now: a letter does not type, j moves
        ch(&mut p, 'z');
        assert_eq!(p.filter, "k");
        ch(&mut p, 'j');
        assert_eq!(p.cursor, 1);
        assert!(
            matches!(p.key(k(KeyCode::Esc), 4), Action::None),
            "first clears"
        );
        assert!(p.filter.is_empty());
        assert_eq!(p.cursor, 0);
        assert!(
            matches!(p.key(k(KeyCode::Esc), 4), Action::Close),
            "second closes"
        );
    }

    #[test]
    fn esc_closes_at_once_when_there_is_no_filter() {
        let mut p = picker();
        assert!(matches!(p.key(k(KeyCode::Esc), 4), Action::Close));
        let mut p = picker();
        ch(&mut p, 'i');
        assert!(matches!(p.key(k(KeyCode::Esc), 4), Action::None));
        assert!(matches!(p.key(k(KeyCode::Esc), 4), Action::Close));
    }

    #[test]
    fn plus_merges_and_star_opens_follows_in_normal_but_type_in_insert() {
        let mut p = picker();
        match ch(&mut p, '+') {
            Action::Merge(s) => assert_eq!(s, "x_7"),
            _ => panic!("expected merge"),
        }
        assert!(matches!(ch(&mut p, '*'), Action::OpenFollows(_)));
        // a filter kept from insert does not turn them into text
        ch(&mut p, 'i');
        ch(&mut p, 'x');
        p.key(k(KeyCode::Esc), 4);
        assert!(matches!(ch(&mut p, '+'), Action::Merge(_)));
        assert!(matches!(ch(&mut p, '*'), Action::OpenFollows(_)));
        assert_eq!(p.filter, "x");
        // in insert they are text: a literal merge spec
        ch(&mut p, 'a');
        ch(&mut p, '+');
        assert_eq!(p.filter, "x+");
    }

    #[test]
    fn enter_with_a_name_not_in_the_list_joins_it_from_either_mode() {
        let mut p = picker();
        ch(&mut p, 'i');
        for c in "newperson".chars() {
            ch(&mut p, c);
        }
        assert!(p.visible().is_empty());
        match p.key(k(KeyCode::Enter), 4) {
            Action::Join(s, _) => assert_eq!(s, "newperson"),
            _ => panic!("expected a join"),
        }
        let mut p = picker();
        ch(&mut p, 'i');
        for c in "newperson".chars() {
            ch(&mut p, c);
        }
        p.key(k(KeyCode::Esc), 4);
        match p.key(k(KeyCode::Enter), 4) {
            Action::Join(s, _) => assert_eq!(s, "newperson"),
            _ => panic!("expected a join from normal mode too"),
        }
    }

    #[test]
    fn a_pasted_name_is_typed_text() {
        let mut p = picker();
        p.paste("newperson");
        assert_eq!(p.filter, "newperson");
        ch(&mut p, 'x');
        assert_eq!(p.filter, "newpersonx", "paste leaves it typing");
        // pasted from normal mode it still lands at the end
        p.key(k(KeyCode::Esc), 4);
        ch(&mut p, '0');
        p.paste("!");
        assert_eq!(p.filter, "newpersonx!");
    }

    /// a filter of `s` typed, then esc: normal mode, the cursor on the last character.
    fn filtered(s: &str) -> Picker {
        let mut p = picker();
        type_str(&mut p, s);
        p.key(k(KeyCode::Esc), 4);
        p
    }

    fn keys(p: &mut Picker, s: &str) {
        for c in s.chars() {
            ch(p, c);
        }
    }

    #[test]
    fn dw_x_and_cw_edit_the_filter_like_the_box() {
        // dw: the word under the cursor goes
        let mut p = filtered("foo cen");
        keys(&mut p, "0dw");
        assert_eq!(p.filter, "cen");
        // x: one character
        keys(&mut p, "x");
        assert_eq!(p.filter, "en");
        // cw: the word goes and typing starts
        let mut p = filtered("foo cen");
        keys(&mut p, "0cw");
        assert!(p.typing());
        keys(&mut p, "x");
        assert_eq!(p.filter, "xcen");
        assert!(p.cursor == 0, "an edited filter puts the list back on top");
    }

    #[test]
    fn the_vi_keys_of_the_box_work_on_the_filter() {
        let mut p = filtered("abc def");
        keys(&mut p, "0");
        assert_eq!(p.at(), 0);
        keys(&mut p, "$");
        assert_eq!(p.at(), 6, "on the last character");
        keys(&mut p, "b");
        assert_eq!(p.at(), 4);
        keys(&mut p, "D");
        assert_eq!(p.filter, "abc ");
        keys(&mut p, "0rX");
        assert_eq!(p.filter, "Xbc ");
        keys(&mut p, "~");
        assert_eq!(p.filter, "xbc ");
        keys(&mut p, "u");
        assert_eq!(p.filter, "Xbc ");
        // A and I start typing at the ends, 2x takes a count
        keys(&mut p, "A");
        keys(&mut p, "z");
        assert_eq!(p.filter, "Xbc z");
        p.key(k(KeyCode::Esc), 4);
        keys(&mut p, "02x");
        assert_eq!(p.filter, "c z");
        keys(&mut p, "Iq");
        assert_eq!(p.filter, "qc z");
        p.key(k(KeyCode::Esc), 4);
        keys(&mut p, "$X");
        assert_eq!(p.filter, "qcz");
    }

    #[test]
    fn j_and_k_still_move_the_list_and_do_not_walk_history() {
        let mut p = filtered("x");
        // the filter has an x: x_7 is the only row, so use the empty one
        let mut q = picker();
        ch(&mut q, 'j');
        ch(&mut q, 'j');
        assert_eq!(q.cursor, 2);
        ch(&mut q, 'k');
        assert_eq!(q.cursor, 1);
        assert!(q.filter.is_empty());
        // with a filter kept, they still move and leave it be
        keys(&mut p, "j");
        assert_eq!(p.filter, "x");
    }

    #[test]
    fn a_half_typed_vi_command_takes_the_next_key_even_j_or_k() {
        let mut p = filtered("abc");
        // r then j puts a j in the filter; fj would find one
        keys(&mut p, "0rj");
        assert_eq!(p.filter, "jbc");
        assert_eq!(p.cursor, 0);
        keys(&mut p, "d");
        assert_eq!(p.pending(), "d");
        keys(&mut p, "k");
        assert_eq!(p.cursor, 0);
        // esc cancels the half command before it clears the filter
        let mut p = filtered("abc");
        keys(&mut p, "d");
        assert_eq!(p.pending(), "d");
        assert!(matches!(p.key(k(KeyCode::Esc), 4), Action::None));
        assert_eq!(p.filter, "abc", "the first esc only cancels the command");
        assert!(p.pending().is_empty());
        assert!(matches!(p.key(k(KeyCode::Esc), 4), Action::None));
        assert!(p.filter.is_empty());
        assert!(matches!(p.key(k(KeyCode::Esc), 4), Action::Close));
    }

    #[test]
    fn insert_has_the_boxs_keys_left_right_backspace_ctrl_w_ctrl_u() {
        let ctrl = |c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL);
        let mut p = picker();
        type_str(&mut p, "ab cd");
        p.key(ctrl('w'), 4);
        assert_eq!(p.filter, "ab ");
        p.key(k(KeyCode::Backspace), 4);
        assert_eq!(p.filter, "ab");
        p.key(k(KeyCode::Left), 4);
        ch(&mut p, 'X');
        assert_eq!(p.filter, "aXb");
        p.key(k(KeyCode::Right), 4);
        ch(&mut p, 'Y');
        assert_eq!(p.filter, "aXbY");
        p.key(ctrl('u'), 4);
        assert!(p.filter.is_empty());
        assert!(p.typing());
    }

    #[test]
    fn slash_types_at_the_end_of_the_filter() {
        let mut p = filtered("ab");
        keys(&mut p, "0/");
        assert!(p.typing());
        ch(&mut p, 'c');
        assert_eq!(p.filter, "abc");
    }

    #[test]
    fn ctrl_d_and_ctrl_u_move_half_a_page() {
        let mut p = picker();
        p.key(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::CONTROL), 2);
        assert_eq!(p.cursor, 2);
        p.key(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::CONTROL), 2);
        assert_eq!(p.cursor, 3, "stops at the bottom");
        p.key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL), 2);
        assert_eq!(p.cursor, 1);
    }

    #[test]
    fn the_header_shows_the_mode_the_cursor_and_the_pending_command() {
        let text = |p: &Picker| -> String {
            p.lines(60, 3)[0]
                .spans
                .iter()
                .map(|s| s.content.as_ref())
                .collect()
        };
        let mut p = picker();
        assert!(text(&p).contains(tr("draw.normal")));
        type_str(&mut p, "ab");
        assert!(!text(&p).contains(tr("draw.normal")));
        p.key(k(KeyCode::Esc), 4);
        assert!(text(&p).contains(tr("draw.normal")));
        keys(&mut p, "d");
        assert!(text(&p).trim_end().ends_with('d'));
        // the cursor cell is reversed, on the character it stands on
        let spans = &p.lines(60, 3)[0].spans;
        assert!(spans
            .iter()
            .any(|s| s.style == palette::SEL && s.content == "b"));
    }

    #[test]
    fn viewers_read_compact() {
        assert_eq!(compact(999), "999");
        assert_eq!(compact(12_345), "12k");
        assert_eq!(compact(1_234), "1.2k");
        assert_eq!(compact(1_260_000), "1.3m");
    }

    #[test]
    fn rows_fit_the_width_and_headers_lead_each_section() {
        let p = picker();
        let lines = p.lines(60, 20);
        let text: Vec<String> = lines
            .iter()
            .map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect())
            .collect();
        assert!(text[1].contains("your channels"));
        assert!(text.iter().any(|t| t.contains("top live")));
        assert!(text
            .iter()
            .all(|t| unicode_width::UnicodeWidthStr::width(t.as_str()) <= 60));
        assert!(text[2].contains("[T]") && text[2].contains("x_7") && text[2].contains("20k"));
    }

    #[test]
    fn the_list_scrolls_with_the_cursor() {
        let mut p = picker();
        for _ in 0..3 {
            p.key(k(KeyCode::Down), 4);
        }
        let lines = p.lines(60, 4);
        assert!(lines.len() <= 4);
        let last: String = lines
            .last()
            .unwrap()
            .spans
            .iter()
            .map(|s| s.content.as_ref())
            .collect();
        assert!(last.contains("VID123"));
    }

    #[test]
    fn the_cache_expires() {
        let c = Cache(Some((Instant::now(), Fetched::default())));
        assert!(c.fresh().is_some());
        let old = Instant::now() - CACHE_FOR - Duration::from_secs(1);
        let c = Cache(Some((old, Fetched::default())));
        assert!(c.fresh().is_none() && c.any().is_some());
    }
}
