//! a vi line editor for the composer. insert and normal sub-modes, motions,
//! operators, registers and history — the same muscle memory as everywhere else,
//! rather than a handful of emacs control chords.
//!
//! text is held as `Vec<char>` and the cursor is a CHAR index. chat is full of
//! emoji and CJK, and byte offsets would put motions and deletes half-way
//! through a glyph; at composer length the extra allocation is irrelevant.
//!
//! no rendering and no app state here — the tui's input/mod.rs asks what a key did and draws
//! the result, which is what lets every motion below be tested directly.

use crate::key::{KeyCode, KeyEvent, KeyModifiers};
use std::ops::Range;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mode {
    Insert,
    Normal,
}

/// what the caller should do after a key.
#[derive(PartialEq, Debug)]
pub enum Act {
    Continue,
    /// enter — send what's in the line.
    Send,
    /// escape from normal mode — put the composer away, keeping the draft.
    Leave,
}

/// what a half-typed multi-key command is still waiting for.
#[derive(Clone, Copy, PartialEq)]
enum Await {
    /// f F t T — jump to a character
    Find { back: bool, till: bool },
    /// r — replace the character under the cursor
    Replace,
}

/// the other case of a letter; anything that has none, or that grows to several letters (ß), stays.
fn flip(c: char) -> char {
    let mut other = if c.is_lowercase() {
        c.to_uppercase().collect::<Vec<_>>()
    } else if c.is_uppercase() {
        c.to_lowercase().collect::<Vec<_>>()
    } else {
        return c;
    };
    if other.len() == 1 {
        other.remove(0)
    } else {
        c
    }
}

/// character classes, vi's rules: word characters, punctuation, blanks. `w` and
/// `b` stop at every class change; `W` and `B` only at blanks.
fn class(c: char) -> u8 {
    if c.is_whitespace() {
        0
    } else if c.is_alphanumeric() || c == '_' {
        1
    } else {
        2
    }
}

/// keys kept of one change for `.`: a change longer than this (a paste's worth of typing) is not repeated.
const REC_CAP: usize = 512;

/// sent lines kept (in memory and on disk).
pub const HISTORY_CAP: usize = 200;

pub struct Line {
    text: Vec<char>,
    cursor: usize,
    mode: Mode,
    /// pending operator: d, c or y.
    op: Option<char>,
    count: usize,
    awaiting: Option<Await>,
    /// unnamed register, for p / P.
    reg: Vec<char>,
    /// last f/F/t/T, for ; and ,
    last_find: Option<(char, bool, bool)>,
    undo: Vec<(Vec<char>, usize)>,
    /// what `u` took back, for ctrl-r. any new change empties it.
    redo: Vec<(Vec<char>, usize)>,
    /// the keys of the change in progress (a normal-mode command, or an insert from its first key to esc).
    rec: Vec<KeyEvent>,
    /// the text when `rec` began, to tell whether the keys changed anything.
    rec_before: Vec<char>,
    /// `rec` began in insert mode: the box opens there, so its keys replay as `i` and then the keys.
    rec_insert: bool,
    /// a completion or a paste edited the text under `rec`: those keys no longer make the change, so they
    /// are not kept as the one `.` repeats.
    rec_tainted: bool,
    /// the last change, as the keys that make it: what `.` plays again.
    last_change: Vec<KeyEvent>,
    /// `.` is playing `last_change`: those keys are not recorded again.
    replaying: bool,
    history: Vec<String>,
    /// accepted lines that went to a person: recalled while the app runs, never saved.
    private: Vec<String>,
    /// those of them typed as plain words: sent again from a room they would be public, so only the
    /// whispers tab recalls them.
    whisper_only: Vec<String>,
    whispering: bool,
    /// bumps whenever a line lands in history, so the face knows when to persist.
    hist_rev: u32,
    /// where we are walking history; None means "on the live draft".
    hist: Option<usize>,
    /// the draft we set aside when history walking started.
    stash: Vec<char>,
    /// the stretches of the draft the box draws as one picture (an emote with its overlays), as char
    /// ranges: each is ONE position to every motion and edit. only good for the text in `units_of`.
    units: Vec<Range<usize>>,
    /// the text `units` were read from: when the text is anything else the units are not used, so a
    /// change that moved the words can never leave a motion standing on a stale range.
    units_of: Vec<char>,
}

impl Default for Line {
    fn default() -> Self {
        Line {
            text: Vec::new(),
            cursor: 0,
            mode: Mode::Insert,
            op: None,
            count: 0,
            awaiting: None,
            reg: Vec::new(),
            last_find: None,
            undo: Vec::new(),
            redo: Vec::new(),
            rec: Vec::new(),
            rec_before: Vec::new(),
            rec_insert: false,
            rec_tainted: false,
            last_change: Vec::new(),
            replaying: false,
            history: Vec::new(),
            private: Vec::new(),
            whisper_only: Vec::new(),
            whispering: false,
            hist_rev: 0,
            hist: None,
            stash: Vec::new(),
            units: Vec::new(),
            units_of: Vec::new(),
        }
    }
}

impl Line {
    pub fn text(&self) -> String {
        self.text.iter().collect()
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// cursor position as a char index, for drawing the block.
    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// the pending command, echoed in the footer the way vi shows one.
    pub fn pending(&self) -> String {
        let mut s = String::new();
        if self.count > 0 {
            s.push_str(&self.count.to_string());
        }
        if let Some(op) = self.op {
            s.push(op);
        }
        match self.awaiting {
            Some(Await::Find { back, till }) => s.push(match (back, till) {
                (false, false) => 'f',
                (true, false) => 'F',
                (false, true) => 't',
                (true, true) => 'T',
            }),
            Some(Await::Replace) => s.push('r'),
            None => {}
        }
        s
    }

    /// accept the line: record it in history and start a fresh one in insert
    /// mode, the way hitting enter in any chat client does.
    pub fn accept(&mut self) -> String {
        let out: String = self.text.iter().collect();
        // said in the open now: nothing left to hide
        self.private.retain(|l| *l != out);
        self.whisper_only.retain(|l| *l != out);
        if !out.trim().is_empty() && self.history.last().map(String::as_str) != Some(out.as_str()) {
            self.history.push(out.clone());
            if self.history.len() > HISTORY_CAP {
                self.history.remove(0);
            }
            self.hist_rev = self.hist_rev.wrapping_add(1);
        }
        self.reset();
        out
    }

    /// sent lines, oldest first — what the face persists.
    /// [`accept`](Self::accept) for a whisper or dm command: up-arrow brings it back,
    /// [`saved_history`](Self::saved_history) leaves it out.
    pub fn accept_private(&mut self) -> String {
        let out = self.accept();
        if !out.trim().is_empty() {
            self.private.push(out.clone());
        }
        out
    }

    /// [`accept_private`](Self::accept_private) for plain words sent as a whisper: recalled in the whispers
    /// tab alone (see [`set_whispering`](Self::set_whispering)).
    pub fn accept_whisper(&mut self) -> String {
        let out = self.accept_private();
        if !out.trim().is_empty() {
            self.whisper_only.push(out.clone());
        }
        out
    }

    /// whether the box is the whispers tab's.
    pub fn set_whispering(&mut self, on: bool) {
        self.whispering = on;
    }

    /// the history that may be written to disk: everything but the private lines.
    pub fn saved_history(&self) -> Vec<String> {
        self.history
            .iter()
            .filter(|l| !self.private.contains(l))
            .cloned()
            .collect()
    }

    pub fn history(&self) -> &[String] {
        &self.history
    }

    /// changes every time `accept` records a line.
    pub fn history_rev(&self) -> u32 {
        self.hist_rev
    }

    /// forget every sent line (`/clearsent`): up and down bring nothing back, and the face persists the
    /// empty list.
    pub fn clear_history(&mut self) {
        self.history.clear();
        self.hist = None;
        self.hist_rev = self.hist_rev.wrapping_add(1);
    }

    /// seed history from disk: blanks and repeats dropped, only the newest
    /// `HISTORY_CAP` kept.
    pub fn set_history(&mut self, lines: impl IntoIterator<Item = String>) {
        self.history.clear();
        for l in lines {
            if !l.trim().is_empty() && self.history.last() != Some(&l) {
                self.history.push(l);
            }
        }
        let extra = self.history.len().saturating_sub(HISTORY_CAP);
        self.history.drain(..extra);
        self.hist = None;
    }

    /// throw the draft away and return to insert mode.
    pub fn reset(&mut self) {
        self.text.clear();
        self.cursor = 0;
        self.mode = Mode::Insert;
        self.op = None;
        self.count = 0;
        self.awaiting = None;
        self.hist = None;
        self.stash.clear();
        self.undo.clear();
        self.redo.clear();
        self.rec.clear();
    }

    /// entering the composer always starts in insert mode — you came here to
    /// type, and the draft you left behind is still there.
    pub fn focus(&mut self) {
        self.mode = Mode::Insert;
        self.op = None;
        self.count = 0;
        self.awaiting = None;
        self.rec.clear();
    }

    /// replace `lo..hi` (char indices) with `s`, leaving the cursor after the
    /// inserted text. undoable. this is the completion hook: tab swaps the word
    /// under the cursor for a candidate without the editor knowing why.
    pub fn replace_range(&mut self, lo: usize, hi: usize, s: &str) {
        let hi = hi.min(self.text.len());
        let lo = lo.min(hi);
        self.rec_tainted |= !self.rec.is_empty();
        self.snapshot();
        let chars: Vec<char> = s.chars().collect();
        let n = chars.len();
        self.text.splice(lo..hi, chars);
        self.cursor = lo + n;
        self.clamp();
    }

    /// the stretches of the draft the box draws as one picture, as char ranges: each is one position (a
    /// motion steps over it whole, an edit takes it whole, the cursor never rests inside it in normal
    /// mode). the face gives them before each key, read off what it draws; an empty list is plain text.
    pub fn set_units(&mut self, units: impl IntoIterator<Item = Range<usize>>) {
        let len = self.text.len();
        let mut units: Vec<Range<usize>> = units
            .into_iter()
            .filter(|u| u.start < u.end && u.end <= len)
            .collect();
        units.sort_by_key(|u| u.start);
        // overlapping ranges are one reader's mistake: keep the first, never two claims on a char
        let mut end = 0;
        units.retain(|u| {
            let ok = u.start >= end;
            if ok {
                end = u.end;
            }
            ok
        });
        self.units = units;
        self.units_of = self.text.clone();
        self.clamp();
    }

    /// the units that still stand on this text.
    fn live(&self) -> &[Range<usize>] {
        if self.units_of == self.text {
            &self.units
        } else {
            &[]
        }
    }

    /// the unit holding char `i`.
    fn unit_at(&self, i: usize) -> Option<Range<usize>> {
        self.live()
            .iter()
            .find(|u| u.start <= i && i < u.end)
            .cloned()
    }

    /// `n` positions forward from `i`: a unit is one, so a step from inside one leaves by its end.
    fn fwd(&self, mut i: usize, n: usize) -> usize {
        for _ in 0..n {
            if i >= self.text.len() {
                break;
            }
            i = self.unit_at(i).map_or(i + 1, |u| u.end);
        }
        i.min(self.text.len())
    }

    /// `n` positions back from `i`: landing in a unit is landing on its first char.
    fn back(&self, mut i: usize, n: usize) -> usize {
        for _ in 0..n {
            if i == 0 {
                break;
            }
            i = self.unit_at(i).map_or(i, |u| u.start).saturating_sub(1);
            if let Some(u) = self.unit_at(i) {
                i = u.start;
            }
        }
        i
    }

    /// `lo..hi` with an end that is inside a unit moved out to the unit's edge: an edit never takes half.
    fn whole(&self, lo: usize, hi: usize) -> (usize, usize) {
        let units = self.live();
        let lo = units
            .iter()
            .find(|u| u.start < lo && lo < u.end)
            .map_or(lo, |u| u.start);
        let hi = units
            .iter()
            .find(|u| u.start < hi && hi < u.end)
            .map_or(hi, |u| u.end);
        (lo, hi)
    }

    /// normal mode rests on a unit's first char, never inside it.
    fn snap(&mut self) {
        if let Some(u) = self.unit_at(self.cursor) {
            self.cursor = u.start;
        }
    }

    fn snapshot(&mut self) {
        self.redo.clear();
        self.undo.push((self.text.clone(), self.cursor));
        if self.undo.len() > 100 {
            self.undo.remove(0);
        }
    }

    /// in normal mode the cursor sits ON a character, so it stops one short of
    /// the end; in insert mode it may sit past the last one.
    fn clamp(&mut self) {
        let max = match self.mode {
            Mode::Insert => self.text.len(),
            Mode::Normal => self.text.len().saturating_sub(1),
        };
        self.cursor = self.cursor.min(max);
        if self.mode == Mode::Normal {
            self.snap();
        }
    }

    fn take_count(&mut self) -> usize {
        let n = self.count.max(1);
        self.count = 0;
        n
    }

    pub fn key(&mut self, k: KeyEvent) -> Act {
        if self.replaying {
            return self.dispatch(k);
        }
        // a picture that finished loading since the last key may hold the cursor: it moves to its edge
        if self.mode == Mode::Normal {
            self.snap();
        }
        let plain = !k.modifiers.contains(KeyModifiers::CONTROL)
            && !k.modifiers.contains(KeyModifiers::ALT);
        // `.` plays the last change again; after f F t T r it is just the character asked for
        if self.mode == Mode::Normal
            && plain
            && k.code == KeyCode::Char('.')
            && self.op.is_none()
            && self.awaiting.is_none()
        {
            return self.repeat();
        }
        if self.rec.is_empty() {
            self.rec_before = self.text.clone();
            self.rec_insert = self.mode == Mode::Insert;
            self.rec_tainted = false;
        }
        if self.rec.len() < REC_CAP {
            self.rec.push(k);
        } else {
            self.rec_tainted = true;
        }
        let act = self.dispatch(k);
        // the command is whole once normal mode has nothing pending: that is where a change ends
        if self.mode == Mode::Normal
            && self.op.is_none()
            && self.count == 0
            && self.awaiting.is_none()
            && act == Act::Continue
        {
            let keys = std::mem::take(&mut self.rec);
            // undo, redo and the walk through sent lines change the text but are not changes to repeat
            let mut named = keys.iter().filter(|k| {
                !matches!(k.code, KeyCode::Char('0'..='9')) || k.modifiers != KeyModifiers::NONE
            });
            let walked = !self.rec_insert
                && match (named.next(), named.next()) {
                    (Some(k), None) => matches!(
                        k.code,
                        KeyCode::Up | KeyCode::Down | KeyCode::Char('u' | 'j' | 'k' | 'r')
                    ),
                    _ => false,
                };
            if !self.rec_tainted && !walked && self.text != self.rec_before {
                self.last_change = if self.rec_insert {
                    let i = KeyEvent::new(KeyCode::Char('i'), KeyModifiers::NONE);
                    std::iter::once(i).chain(keys).collect()
                } else {
                    keys
                };
            }
        }
        act
    }

    fn dispatch(&mut self, k: KeyEvent) -> Act {
        match self.mode {
            Mode::Insert => self.insert_key(k),
            Mode::Normal => self.normal_key(k),
        }
    }

    /// `.`: the last change again, as one undo step. a count in front of it (`3.`) stands in for the count
    /// the change was made with.
    fn repeat(&mut self) -> Act {
        let n = self.count;
        self.count = 0;
        self.rec.clear();
        if self.last_change.is_empty() {
            return Act::Continue;
        }
        let digit = |k: &KeyEvent| {
            matches!(k.code, KeyCode::Char('0'..='9')) && k.modifiers == KeyModifiers::NONE
        };
        let mut keys = self.last_change.clone();
        if n > 0 {
            let from = keys.iter().position(|k| !digit(k)).unwrap_or(keys.len());
            let said: Vec<KeyEvent> = n
                .to_string()
                .chars()
                .map(|c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE))
                .collect();
            keys.splice(..from, said);
        }
        let steps = self.undo.len();
        self.replaying = true;
        for k in keys {
            if self.dispatch(k) != Act::Continue {
                break;
            }
        }
        self.replaying = false;
        // whatever the keys left half-done is not carried into the next command
        self.op = None;
        self.count = 0;
        self.awaiting = None;
        // the whole replay undoes in one `u`
        if self.undo.len() > steps + 1 {
            let first = self.undo[steps].clone();
            self.undo.truncate(steps);
            self.undo.push(first);
        }
        Act::Continue
    }

    fn insert_key(&mut self, k: KeyEvent) -> Act {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let alt = k.modifiers.contains(KeyModifiers::ALT);
        match k.code {
            KeyCode::Esc => {
                self.mode = Mode::Normal;
                // vi steps left when leaving insert
                self.cursor = self.cursor.saturating_sub(1);
                self.clamp();
            }
            KeyCode::Enter => return Act::Send,
            KeyCode::Backspace => self.backspace(),
            KeyCode::Delete => {
                // right before a picture: the whole emote goes
                if let Some(u) = self.live().iter().find(|u| u.start == self.cursor).cloned() {
                    self.remove_unit(&u);
                } else if self.cursor < self.text.len() {
                    self.snapshot();
                    self.text.remove(self.cursor);
                }
            }
            // a picture is one step: the caret crosses it from either edge
            KeyCode::Left => {
                self.cursor = match self.live().iter().find(|u| u.end == self.cursor) {
                    Some(u) => u.start,
                    None => self.cursor.saturating_sub(1),
                }
            }
            KeyCode::Right => {
                self.cursor = match self.live().iter().find(|u| u.start == self.cursor) {
                    Some(u) => u.end,
                    None => (self.cursor + 1).min(self.text.len()),
                }
            }
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => self.cursor = self.text.len(),
            // the lines you sent, without leaving insert (vi's k and j do it from normal mode)
            KeyCode::Up => self.history_step(-1),
            KeyCode::Down => self.history_step(1),
            // ctrl and alt together is how windows reports AltGr, which types a character (@ { [ \ on
            // many layouts): that pair is typing, never a line key
            KeyCode::Char(c) if ctrl && !alt => self.line_key(c),
            KeyCode::Char(c) => {
                self.snapshot();
                self.text.insert(self.cursor, c);
                self.cursor += 1;
            }
            _ => {}
        }
        Act::Continue
    }

    /// backspace: the char before the caret, or the whole emote when the caret is right after one.
    fn backspace(&mut self) {
        if let Some(u) = self.live().iter().find(|u| u.end == self.cursor).cloned() {
            self.remove_unit(&u);
        } else if self.cursor > 0 {
            self.snapshot();
            self.cursor -= 1;
            self.text.remove(self.cursor);
        }
    }

    /// take a unit out of the draft, and only it (the space beside it stays: the next key takes that, as
    /// in plain vi), as one undo step.
    fn remove_unit(&mut self, u: &Range<usize>) {
        self.snapshot();
        self.text.drain(u.clone());
        self.cursor = u.start;
    }

    /// the line keys a shell has, which are vi's own in insert mode: ctrl-w takes the word before the
    /// cursor (to the space, as a shell does), ctrl-u everything before it, ctrl-k everything after it,
    /// ctrl-h one character, ctrl-a and ctrl-e go to the line's ends. every cut is one undo step. any
    /// other ctrl letter does nothing here.
    fn line_key(&mut self, c: char) {
        let at = self.cursor.min(self.text.len());
        let cut = match c {
            'w' => self.word_back(1, true)..at,
            'u' => 0..at,
            'k' => at..self.text.len(),
            'h' => {
                self.backspace();
                return;
            }
            'a' => {
                self.cursor = 0;
                return;
            }
            'e' => {
                self.cursor = self.text.len();
                return;
            }
            _ => return,
        };
        // a cut that reaches into a picture takes all of it
        let (lo, hi) = self.whole(cut.start, cut.end);
        if lo >= hi {
            return;
        }
        self.snapshot();
        self.cursor = lo;
        self.text.drain(lo..hi);
    }

    fn normal_key(&mut self, k: KeyEvent) -> Act {
        let KeyCode::Char(c) = k.code else {
            return self.normal_special(k);
        };
        if k.modifiers.contains(KeyModifiers::CONTROL) {
            // ctrl-r puts back what `u` took
            if c == 'r' && self.op.is_none() && self.awaiting.is_none() {
                self.count = 0;
                if let Some((t, cur)) = self.redo.pop() {
                    self.undo.push((self.text.clone(), self.cursor));
                    self.text = t;
                    self.cursor = cur;
                    self.clamp();
                }
            }
            return Act::Continue;
        }

        // a pending f/F/t/T or r consumes the very next character, whatever it is
        if let Some(a) = self.awaiting.take() {
            match a {
                Await::Find { back, till } => {
                    self.last_find = Some((c, back, till));
                    let n = self.take_count();
                    if let Some(t) = self.find_target(c, back, till, n) {
                        self.apply_motion(t, !back);
                    } else {
                        self.op = None;
                    }
                }
                Await::Replace => {
                    if let Some(u) = self.unit_at(self.cursor) {
                        // a picture is one position: the one char takes its whole place
                        self.snapshot();
                        self.text.splice(u.clone(), [c]);
                        self.cursor = u.start;
                    } else if self.cursor < self.text.len() {
                        self.snapshot();
                        self.text[self.cursor] = c;
                    }
                }
            }
            return Act::Continue;
        }

        // counts
        if c.is_ascii_digit() && !(c == '0' && self.count == 0) {
            self.count = (self.count.saturating_mul(10))
                .saturating_add(c.to_digit(10).unwrap_or(0) as usize)
                .min(100_000);
            return Act::Continue;
        }

        // an operator repeated is the linewise form: dd, cc, yy
        if let Some(op) = self.op {
            if c == op {
                self.op = None;
                self.count = 0;
                return self.whole_line(op);
            }
        }

        match c {
            // ---- motions ------------------------------------------------
            'h' => {
                let n = self.take_count();
                self.apply_motion(self.back(self.cursor, n), false)
            }
            'l' | ' ' => {
                let n = self.take_count();
                self.apply_motion(self.fwd(self.cursor, n), false)
            }
            '0' => self.apply_motion(0, false),
            '^' => {
                let t = self.first_non_blank();
                self.apply_motion(t, false)
            }
            '$' => self.apply_motion(self.text.len(), false),
            'w' | 'W' => {
                let n = self.take_count();
                let t = self.word_fwd(n, c == 'W');
                self.apply_motion(t, false)
            }
            'b' | 'B' => {
                let n = self.take_count();
                let t = self.word_back(n, c == 'B');
                self.apply_motion(t, false)
            }
            'e' | 'E' => {
                let n = self.take_count();
                let t = self.word_end(n, c == 'E');
                self.apply_motion(t, true)
            }
            'f' | 'F' | 't' | 'T' => {
                self.awaiting = Some(Await::Find {
                    back: c == 'F' || c == 'T',
                    till: c == 't' || c == 'T',
                });
            }
            ';' | ',' => {
                if let Some((ch, back, till)) = self.last_find {
                    let back = if c == ',' { !back } else { back };
                    let n = self.take_count();
                    if let Some(t) = self.find_target(ch, back, till, n) {
                        self.apply_motion(t, !back);
                    }
                }
            }
            // ---- operators ----------------------------------------------
            'd' | 'c' | 'y' => self.op = Some(c),
            'D' => return self.op_to_end('d'),
            'C' => return self.op_to_end('c'),
            'Y' => return self.whole_line('y'),
            // ---- edits ----------------------------------------------------
            'x' => {
                let n = self.take_count();
                let end = self.fwd(self.cursor, n);
                self.cut(self.cursor, end, false);
            }
            'X' => {
                let n = self.take_count();
                let start = self.back(self.cursor, n);
                self.cut(start, self.cursor, false);
            }
            'r' => self.awaiting = Some(Await::Replace),
            'i' => self.mode = Mode::Insert,
            'a' => {
                self.cursor = self.fwd(self.cursor, 1);
                self.mode = Mode::Insert;
            }
            'I' => {
                self.cursor = self.first_non_blank();
                self.mode = Mode::Insert;
            }
            'A' => {
                self.cursor = self.text.len();
                self.mode = Mode::Insert;
            }
            'p' | 'P' => {
                if !self.reg.is_empty() {
                    self.snapshot();
                    let at = if c == 'p' {
                        self.fwd(self.cursor, 1)
                    } else {
                        self.cursor
                    };
                    let reg = self.reg.clone();
                    let n = reg.len();
                    self.text.splice(at..at, reg);
                    self.cursor = at + n - 1;
                    self.clamp();
                }
            }
            // flip the case of the next n characters and step past them
            '~' => {
                if self.op.take().is_some() {
                    self.count = 0;
                    return Act::Continue;
                }
                let n = self.take_count();
                let end = self.fwd(self.cursor, n);
                if self.cursor < end {
                    self.snapshot();
                    // an emote's letters are its name: flipped, it would be another word
                    let from = self.cursor;
                    // (read before the first flip: a changed text takes the units' standing away)
                    let flip_at: Vec<usize> =
                        (from..end).filter(|&i| self.unit_at(i).is_none()).collect();
                    for i in flip_at {
                        self.text[i] = flip(self.text[i]);
                    }
                    self.cursor = end;
                    self.clamp();
                }
            }
            // s = cl, S = cc: cut under the cursor (the line) and type instead
            's' => {
                if self.op.take().is_some() {
                    self.count = 0;
                    return Act::Continue;
                }
                let n = self.take_count();
                let end = self.fwd(self.cursor, n);
                self.cut(self.cursor, end, true);
            }
            'S' => {
                self.count = 0;
                if self.op.take().is_some() {
                    return Act::Continue;
                }
                return self.whole_line('c');
            }
            'u' => {
                if let Some((t, cur)) = self.undo.pop() {
                    self.redo.push((self.text.clone(), self.cursor));
                    self.text = t;
                    self.cursor = cur;
                    self.clamp();
                }
            }
            // ---- history --------------------------------------------------
            'k' => self.history_step(-1),
            'j' => self.history_step(1),
            _ => {}
        }
        Act::Continue
    }

    fn normal_special(&mut self, k: KeyEvent) -> Act {
        match k.code {
            KeyCode::Enter => Act::Send,
            KeyCode::Esc => {
                if self.op.is_some() || self.count > 0 || self.awaiting.is_some() {
                    // first escape cancels a half-typed command, as in vi
                    self.op = None;
                    self.count = 0;
                    self.awaiting = None;
                    Act::Continue
                } else {
                    Act::Leave
                }
            }
            KeyCode::Left => {
                self.cursor = self.back(self.cursor, 1);
                self.clamp();
                Act::Continue
            }
            KeyCode::Right => {
                self.cursor = self.fwd(self.cursor, 1);
                self.clamp();
                Act::Continue
            }
            KeyCode::Up => {
                self.history_step(-1);
                Act::Continue
            }
            KeyCode::Down => {
                self.history_step(1);
                Act::Continue
            }
            KeyCode::Home => {
                self.cursor = 0;
                Act::Continue
            }
            KeyCode::End => {
                self.cursor = self.text.len();
                self.clamp();
                Act::Continue
            }
            KeyCode::Backspace => {
                self.cursor = self.back(self.cursor, 1);
                self.clamp();
                Act::Continue
            }
            _ => Act::Continue,
        }
    }

    /// move, or apply the pending operator across the span just travelled.
    /// `inclusive` motions (e, f, t) cover the character they land on.
    fn apply_motion(&mut self, target: usize, inclusive: bool) {
        let target = target.min(self.text.len());
        match self.op.take() {
            None => {
                self.cursor = target;
                self.clamp();
            }
            Some(op) => {
                let (lo, hi) = if target >= self.cursor {
                    (
                        self.cursor,
                        if inclusive {
                            (target + 1).min(self.text.len())
                        } else {
                            target
                        },
                    )
                } else {
                    (target, self.cursor)
                };
                match op {
                    'y' => {
                        let (lo, hi) = self.whole(lo, hi);
                        self.reg = self.text[lo..hi].to_vec();
                    }
                    'd' => self.cut(lo, hi, false),
                    'c' => self.cut(lo, hi, true),
                    _ => {}
                }
            }
        }
    }

    fn op_to_end(&mut self, op: char) -> Act {
        self.op = Some(op);
        self.apply_motion(self.text.len(), false);
        Act::Continue
    }

    fn whole_line(&mut self, op: char) -> Act {
        match op {
            'y' => self.reg = self.text.clone(),
            'd' => self.cut(0, self.text.len(), false),
            'c' => self.cut(0, self.text.len(), true),
            _ => {}
        }
        Act::Continue
    }

    /// remove `lo..hi` into the register. `into_insert` is the `c` behaviour.
    /// a range that reaches into a picture takes all of it.
    fn cut(&mut self, lo: usize, hi: usize, into_insert: bool) {
        let hi = hi.min(self.text.len());
        let (lo, hi) = self.whole(lo.min(hi), hi);
        if lo < hi {
            self.snapshot();
            self.reg = self.text[lo..hi].to_vec();
            self.text.drain(lo..hi);
        }
        self.cursor = lo;
        if into_insert {
            self.mode = Mode::Insert;
        }
        self.clamp();
    }

    fn first_non_blank(&self) -> usize {
        self.text
            .iter()
            .position(|c| !c.is_whitespace())
            .unwrap_or(0)
    }

    fn find_target(&self, ch: char, back: bool, till: bool, n: usize) -> Option<usize> {
        let mut at = self.cursor;
        for _ in 0..n {
            at = if back {
                self.text[..at.min(self.text.len())]
                    .iter()
                    .rposition(|&c| c == ch)?
            } else {
                let from = at + 1;
                from + self.text.get(from..)?.iter().position(|&c| c == ch)?
            };
        }
        Some(match (back, till) {
            (false, true) => at.saturating_sub(1),
            (true, true) => at + 1,
            _ => at,
        })
    }

    fn word_fwd(&self, n: usize, big: bool) -> usize {
        let mut i = self.cursor;
        let len = self.text.len();
        for _ in 0..n {
            if i >= len {
                break;
            }
            // a picture is one word: past it whole, then over the blanks
            if let Some(u) = self.unit_at(i) {
                i = u.end;
            }
            let start = if big {
                1.min(class(self.text[i]))
            } else {
                class(self.text[i])
            };
            // step off the current run…
            while i < len && cls(self.text[i], big) == start && start != 0 {
                i += 1;
            }
            // …then over any blanks
            while i < len && self.text[i].is_whitespace() {
                i += 1;
            }
        }
        i
    }

    fn word_back(&self, n: usize, big: bool) -> usize {
        let mut i = self.cursor;
        for _ in 0..n {
            if i == 0 {
                break;
            }
            i = self.unit_at(i).map_or(i, |u| u.start);
            if i == 0 {
                break;
            }
            i -= 1;
            while i > 0 && self.text[i].is_whitespace() {
                i -= 1;
            }
            // landing in a picture is landing on it
            if let Some(u) = self.unit_at(i) {
                i = u.start;
                continue;
            }
            let c = cls(self.text[i], big);
            while i > 0 && cls(self.text[i - 1], big) == c && c != 0 {
                i -= 1;
            }
        }
        i
    }

    fn word_end(&self, n: usize, big: bool) -> usize {
        let mut i = self.cursor;
        let len = self.text.len();
        for _ in 0..n {
            // from a picture the walk starts at its end
            if let Some(u) = self.unit_at(i) {
                i = u.end - 1;
            }
            if i + 1 >= len {
                break;
            }
            i += 1;
            while i < len && self.text[i].is_whitespace() {
                i += 1;
            }
            if i >= len {
                break;
            }
            let c = cls(self.text[i], big);
            while i + 1 < len && cls(self.text[i + 1], big) == c {
                i += 1;
            }
            // a picture is one word: its end is the word's end
            if let Some(u) = self.unit_at(i) {
                i = u.end - 1;
            }
        }
        i.min(len.saturating_sub(1))
    }

    /// walk sent history. -1 is older (vi's `k`), 1 is newer.
    fn history_step(&mut self, dir: i32) {
        if self.history.is_empty() {
            return;
        }
        let shown = |i: &usize| self.whispering || !self.whisper_only.contains(&self.history[*i]);
        let next = match (self.hist, dir) {
            (None, -1) => match (0..self.history.len()).rev().find(shown) {
                Some(i) => {
                    self.stash = self.text.clone();
                    Some(i)
                }
                None => return,
            },
            (Some(i), -1) => Some((0..i).rev().find(shown).unwrap_or(i)),
            (Some(i), 1) => (i + 1..self.history.len()).find(shown),
            _ => return,
        };
        self.text = match next {
            Some(i) => self.history[i].chars().collect(),
            None => std::mem::take(&mut self.stash),
        };
        self.hist = next;
        self.cursor = self.text.len();
        self.clamp();
    }
}

/// class, collapsing word and punctuation for the WORD motions.
fn cls(c: char, big: bool) -> u8 {
    let k = class(c);
    if big && k == 2 {
        1
    } else {
        k
    }
}

#[cfg(test)]
mod units_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn key(c: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)
    }
    fn special(k: KeyCode) -> KeyEvent {
        KeyEvent::new(k, KeyModifiers::NONE)
    }

    /// drive a sequence; `<esc>` and `<cr>` are spelled out.
    fn run(l: &mut Line, keys: &str) -> Act {
        let mut act = Act::Continue;
        let mut it = keys.chars().peekable();
        while let Some(c) = it.next() {
            if c == '<' {
                let tag: String = it.by_ref().take_while(|&c| c != '>').collect();
                act = l.key(special(match tag.as_str() {
                    "esc" => KeyCode::Esc,
                    "cr" => KeyCode::Enter,
                    "bs" => KeyCode::Backspace,
                    "up" => KeyCode::Up,
                    "down" => KeyCode::Down,
                    other => panic!("unknown key <{other}>"),
                }));
            } else {
                act = l.key(key(c));
            }
        }
        act
    }

    fn line(s: &str) -> Line {
        let mut l = Line::default();
        run(&mut l, s);
        l
    }

    #[test]
    fn typing_inserts_and_starts_in_insert_mode() {
        let l = line("hello");
        assert_eq!(l.text(), "hello");
        assert_eq!(l.mode(), Mode::Insert);
        assert_eq!(l.cursor(), 5);
    }

    #[test]
    fn escape_enters_normal_mode_and_steps_left() {
        let l = line("hello<esc>");
        assert_eq!(l.mode(), Mode::Normal);
        assert_eq!(
            l.cursor(),
            4,
            "vi puts the cursor on the last char, not past it"
        );
    }

    #[test]
    fn escape_from_normal_leaves_the_composer_keeping_the_draft() {
        let mut l = line("wip<esc>");
        assert_eq!(l.key(special(KeyCode::Esc)), Act::Leave);
        assert_eq!(l.text(), "wip", "the draft survives");
    }

    #[test]
    fn escape_first_cancels_a_half_typed_command() {
        let mut l = line("hello world<esc>0");
        run(&mut l, "2d");
        assert_eq!(
            l.key(special(KeyCode::Esc)),
            Act::Continue,
            "cancels the pending d"
        );
        assert_eq!(l.text(), "hello world");
        assert_eq!(
            l.key(special(KeyCode::Esc)),
            Act::Leave,
            "second one leaves"
        );
    }

    #[test]
    fn enter_sends_from_either_mode() {
        let mut l = line("hi");
        assert_eq!(l.key(special(KeyCode::Enter)), Act::Send);
        let mut l = line("hi<esc>");
        assert_eq!(l.key(special(KeyCode::Enter)), Act::Send);
    }

    // ---- motions ---------------------------------------------------------

    #[test]
    fn hl_and_line_ends() {
        let mut l = line("hello world<esc>");
        run(&mut l, "0");
        assert_eq!(l.cursor(), 0);
        run(&mut l, "$");
        assert_eq!(l.cursor(), 10);
        run(&mut l, "5h");
        assert_eq!(l.cursor(), 5);
        run(&mut l, "2l");
        assert_eq!(l.cursor(), 7);
    }

    #[test]
    fn caret_goes_to_the_first_non_blank() {
        let mut l = line("   hi<esc>");
        run(&mut l, "^");
        assert_eq!(l.cursor(), 3);
    }

    #[test]
    fn word_motions_stop_at_class_changes() {
        let mut l = line("foo.bar baz<esc>0");
        run(&mut l, "w");
        assert_eq!(l.cursor(), 3, "w stops at the punctuation");
        run(&mut l, "w");
        assert_eq!(l.cursor(), 4);
        run(&mut l, "w");
        assert_eq!(l.cursor(), 8);
    }

    #[test]
    fn big_word_motions_only_stop_at_blanks() {
        let mut l = line("foo.bar baz<esc>0");
        run(&mut l, "W");
        assert_eq!(l.cursor(), 8, "W treats foo.bar as one WORD");
        run(&mut l, "B");
        assert_eq!(l.cursor(), 0);
    }

    #[test]
    fn e_lands_on_the_last_char_of_a_word() {
        let mut l = line("hello world<esc>0");
        run(&mut l, "e");
        assert_eq!(l.cursor(), 4);
        run(&mut l, "e");
        assert_eq!(l.cursor(), 10);
    }

    #[test]
    fn find_and_till_with_repeat() {
        let mut l = line("a,b,c<esc>0");
        run(&mut l, "f,");
        assert_eq!(l.cursor(), 1);
        run(&mut l, ";");
        assert_eq!(l.cursor(), 3);
        run(&mut l, "0t,");
        assert_eq!(l.cursor(), 0, "t stops before the target");
        run(&mut l, "$F,");
        assert_eq!(l.cursor(), 3);
    }

    // ---- operators -------------------------------------------------------

    #[test]
    fn dw_deletes_a_word() {
        let mut l = line("hello world<esc>0");
        run(&mut l, "dw");
        assert_eq!(l.text(), "world");
    }

    #[test]
    fn counts_apply_to_operators() {
        let mut l = line("one two three four<esc>0");
        run(&mut l, "3dw");
        assert_eq!(l.text(), "four");
    }

    #[test]
    fn dd_and_cc_take_the_whole_line() {
        let mut l = line("throw this away<esc>");
        run(&mut l, "dd");
        assert_eq!(l.text(), "");
        let mut l = line("replace me<esc>");
        run(&mut l, "cc");
        assert_eq!(l.text(), "");
        assert_eq!(l.mode(), Mode::Insert, "c leaves you typing");
    }

    #[test]
    fn shift_d_and_c_run_to_end_of_line() {
        let mut l = line("keep this drop that<esc>0");
        run(&mut l, "wwD");
        assert_eq!(l.text(), "keep this ");
        let mut l = line("keep drop<esc>0");
        run(&mut l, "wC");
        assert_eq!(l.text(), "keep ");
        assert_eq!(l.mode(), Mode::Insert);
    }

    #[test]
    fn ci_style_change_then_type() {
        let mut l = line("hello world<esc>0");
        run(&mut l, "cwbye ");
        assert_eq!(l.text(), "bye world");
    }

    #[test]
    fn df_deletes_through_the_target() {
        let mut l = line("a,b,c<esc>0");
        run(&mut l, "df,");
        assert_eq!(l.text(), "b,c", "f is inclusive");
    }

    #[test]
    fn backwards_operator_deletes_the_span_behind() {
        let mut l = line("hello world<esc>$");
        run(&mut l, "db");
        assert_eq!(l.text(), "hello d");
    }

    // ---- edits -----------------------------------------------------------

    #[test]
    fn x_deletes_forward_and_yanks_to_the_register() {
        let mut l = line("abcdef<esc>0");
        run(&mut l, "3x");
        assert_eq!(l.text(), "def");
        run(&mut l, "$p");
        assert_eq!(l.text(), "defabc", "p pastes after the cursor");
    }

    #[test]
    fn shift_p_pastes_before() {
        let mut l = line("abcdef<esc>0");
        run(&mut l, "3x0P");
        assert_eq!(l.text(), "abcdef");
    }

    #[test]
    fn r_replaces_one_char() {
        let mut l = line("cat<esc>0");
        run(&mut l, "rb");
        assert_eq!(l.text(), "bat");
    }

    fn ctrl(c: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)
    }

    #[test]
    fn the_shells_line_keys_work_while_typing() {
        // ctrl-w takes the word before the cursor, to the space, and the space before it stays
        let mut l = line("hello p!KEKW");
        l.key(ctrl('w'));
        assert_eq!(l.text(), "hello ");
        l.key(ctrl('w'));
        assert_eq!(l.text(), "");
        l.key(ctrl('w'));
        assert_eq!(l.text(), "", "nothing left to take");
        // ctrl-u takes what is before the cursor, ctrl-k what is after it
        let mut l = line("one two three");
        l.key(special(KeyCode::Left));
        l.key(special(KeyCode::Left));
        l.key(ctrl('k'));
        assert_eq!(l.text(), "one two thr");
        l.key(ctrl('a'));
        assert_eq!(l.cursor(), 0);
        l.key(ctrl('e'));
        assert_eq!(l.cursor(), 11);
        l.key(ctrl('h'));
        assert_eq!(l.text(), "one two th");
        l.key(ctrl('u'));
        assert_eq!((l.text().as_str(), l.cursor()), ("", 0));
        // each cut is one undo step, and the line is still in insert mode
        run(&mut l, "<esc>u");
        assert_eq!(l.text(), "one two th");
        run(&mut l, "u");
        assert_eq!(l.text(), "one two thr");
        // a ctrl letter that is no line key types nothing
        let mut l = line("ab");
        l.key(ctrl('x'));
        l.key(ctrl('j'));
        assert_eq!(l.text(), "ab");
    }

    #[test]
    fn altgr_types_its_character_while_typing() {
        // windows reports AltGr as ctrl and alt together: the character it made is typed
        let mut l = line("a");
        let both = KeyModifiers {
            ctrl: true,
            alt: true,
            shift: false,
        };
        l.key(KeyEvent::new(KeyCode::Char('@'), both));
        l.key(KeyEvent::new(KeyCode::Char('w'), both));
        assert_eq!(l.text(), "a@w", "never read as ctrl-w");
        // alt alone types the character, as before
        l.key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::ALT));
        assert_eq!(l.text(), "a@wx");
    }

    #[test]
    fn up_and_down_walk_the_sent_lines_while_typing() {
        let mut l = Line::default();
        run(&mut l, "first<cr>");
        l.accept();
        run(&mut l, "second<cr>");
        l.accept();
        run(&mut l, "half<up>");
        assert_eq!(l.text(), "second");
        assert_eq!(
            l.cursor(),
            6,
            "the cursor sits past the end, ready to type on"
        );
        run(&mut l, "<up>");
        assert_eq!(l.text(), "first");
        run(&mut l, "<up>");
        assert_eq!(l.text(), "first", "the oldest stays");
        run(&mut l, "<down><down>");
        assert_eq!(l.text(), "half", "the line being typed comes back");
        run(&mut l, "!");
        assert_eq!(l.text(), "half!");
    }

    #[test]
    fn insert_entry_points_land_in_the_right_place() {
        let mut l = line("bc<esc>0");
        run(&mut l, "ia");
        assert_eq!(l.text(), "abc");
        let mut l = line("ab<esc>");
        run(&mut l, "Ac");
        assert_eq!(l.text(), "abc");
        let mut l = line("ac<esc>0");
        run(&mut l, "ab");
        assert_eq!(l.text(), "abc", "a appends after the cursor");
        let mut l = line("  bc<esc>");
        run(&mut l, "Ia");
        assert_eq!(l.text(), "  abc", "I goes to the first non-blank");
    }

    #[test]
    fn u_undoes_the_last_change() {
        let mut l = line("hello world<esc>0");
        run(&mut l, "dw");
        assert_eq!(l.text(), "world");
        run(&mut l, "u");
        assert_eq!(l.text(), "hello world");
    }

    #[test]
    fn yank_then_paste_leaves_the_text_intact() {
        let mut l = line("word<esc>0");
        run(&mut l, "yw$p");
        assert_eq!(l.text(), "wordword");
    }

    // ---- utf-8 -----------------------------------------------------------

    /// chat is full of CJK and emoji; a byte-indexed editor would slice glyphs.
    #[test]
    fn motions_and_deletes_are_char_safe() {
        let mut l = line("キツネス pog<esc>0");
        run(&mut l, "x");
        assert_eq!(l.text(), "ツネス pog");
        run(&mut l, "dw");
        assert_eq!(l.text(), "pog");
    }

    #[test]
    fn emoji_are_single_positions() {
        let mut l = line("a🔥b<esc>0");
        run(&mut l, "l");
        assert_eq!(l.cursor(), 1);
        run(&mut l, "x");
        assert_eq!(l.text(), "ab");
    }

    // ---- history ---------------------------------------------------------
    #[test]
    fn plain_whisper_words_are_recalled_only_while_whispering() {
        let mut l = Line::default();
        for (text, private) in [("room", false), ("secret", true)] {
            l.replace_range(0, l.text().chars().count(), text);
            if private {
                l.accept_whisper();
            } else {
                l.accept();
            }
        }
        l.history_step(-1);
        assert_eq!(l.text(), "room");
        l.history_step(1);
        assert_eq!(l.text(), "");
        l.set_whispering(true);
        l.history_step(-1);
        assert_eq!(l.text(), "secret");
        assert_eq!(l.saved_history(), ["room"]);
    }

    #[test]
    fn accept_records_history_and_clears_the_line() {
        let mut l = line("first");
        assert_eq!(l.accept(), "first");
        assert_eq!(l.text(), "");
        assert_eq!(l.mode(), Mode::Insert, "ready to type the next one");
    }

    #[test]
    fn k_and_j_walk_sent_history() {
        let mut l = Line::default();
        run(&mut l, "one");
        l.accept();
        run(&mut l, "two");
        l.accept();
        run(&mut l, "draft<esc>");
        run(&mut l, "k");
        assert_eq!(l.text(), "two");
        run(&mut l, "k");
        assert_eq!(l.text(), "one");
        run(&mut l, "j");
        assert_eq!(l.text(), "two");
        run(&mut l, "j");
        assert_eq!(l.text(), "draft", "coming back restores the draft");
    }

    #[test]
    fn history_ignores_blanks_and_immediate_repeats() {
        let mut l = Line::default();
        run(&mut l, "   ");
        l.accept();
        run(&mut l, "same");
        l.accept();
        run(&mut l, "same");
        l.accept();
        run(&mut l, "<esc>k");
        assert_eq!(l.text(), "same");
        run(&mut l, "k");
        assert_eq!(l.text(), "same", "only one entry, nothing older");
    }

    #[test]
    fn history_is_bounded_seedable_and_reports_changes() {
        let mut l = Line::default();
        let r0 = l.history_rev();
        run(&mut l, "a");
        l.accept();
        assert_ne!(l.history_rev(), r0);
        let r1 = l.history_rev();
        l.accept(); // blank: nothing recorded
        assert_eq!(l.history_rev(), r1);
        l.set_history((0..HISTORY_CAP + 50).map(|i| format!("m{i}")));
        assert_eq!(l.history().len(), HISTORY_CAP);
        assert_eq!(l.history()[0], "m50", "oldest dropped");
        run(&mut l, "new");
        l.accept();
        assert_eq!(l.history().len(), HISTORY_CAP);
        assert_eq!(l.history().last().unwrap(), "new");
        run(&mut l, "<esc>k");
        assert_eq!(l.text(), "new", "seeded history walks like live history");
        l.set_history(["x".into(), "".into(), "x".into(), "y".into()]);
        assert_eq!(l.history(), ["x", "y"]);
    }

    #[test]
    fn clear_history_forgets_every_sent_line_and_reports_the_change() {
        let mut l = Line::default();
        l.set_history(["a".to_string(), "b".to_string()]);
        let r = l.history_rev();
        l.clear_history();
        assert!(l.history().is_empty());
        assert_ne!(l.history_rev(), r, "the face saves the empty list");
        run(&mut l, "<esc>k");
        assert_eq!(l.text(), "", "up brings nothing back");
    }

    // ---- guards ----------------------------------------------------------

    #[test]
    fn every_motion_survives_an_empty_line() {
        let mut l = Line::default();
        l.key(special(KeyCode::Esc));
        for keys in [
            "h", "l", "w", "b", "e", "$", "0", "^", "x", "X", "dw", "dd", "p", "u", "D",
        ] {
            run(&mut l, keys);
            assert_eq!(l.text(), "");
            assert_eq!(l.cursor(), 0, "{keys} moved the cursor off an empty line");
        }
    }

    #[test]
    fn counts_cannot_run_off_the_end() {
        let mut l = line("ab<esc>0");
        run(&mut l, "999l");
        assert_eq!(l.cursor(), 1, "normal mode stops on the last char");
        run(&mut l, "999x");
        assert_eq!(l.text(), "a");
    }
    #[test]
    fn dot_plays_the_last_change_again() {
        let mut l = line("abcdef<esc>0");
        run(&mut l, "x");
        assert_eq!(l.text(), "bcdef");
        run(&mut l, ".");
        assert_eq!(l.text(), "cdef");
        // a count in front stands in for the one the change had
        run(&mut l, "2.");
        assert_eq!(l.text(), "ef");
        // and what was changed with a count keeps it
        let mut l = line("abcdefgh<esc>0");
        run(&mut l, "2x.");
        assert_eq!(l.text(), "efgh");
        // an operator and its motion
        let mut l = line("a b c d e<esc>0");
        run(&mut l, "dw.");
        assert_eq!(l.text(), "c d e");
        run(&mut l, "3.");
        assert_eq!(l.text(), "");
    }

    #[test]
    fn dot_replays_a_change_that_typed_text() {
        let mut l = line("foo bar<esc>0");
        run(&mut l, "cexy<esc>w.");
        assert_eq!(l.text(), "xy xy");
        // the text typed from the box's first key is a change too: it goes in again at the cursor
        let mut l = line("ab<esc>");
        run(&mut l, ".");
        assert_eq!(l.text(), "aabb");
        // after an `a` or an `o`-style entry the same keys again
        let mut l = line("x<esc>0");
        run(&mut l, "aq<esc>.");
        assert_eq!(l.text(), "xqq");
    }

    #[test]
    fn dot_leaves_out_what_is_not_a_change() {
        let mut l = line("abc<esc>0x");
        // motions, undo, a walk through sent lines and the dot itself are not the change `.` plays
        run(&mut l, "l");
        run(&mut l, "u");
        assert_eq!(l.text(), "abc");
        run(&mut l, ".");
        assert_eq!(l.text(), "bc");
        run(&mut l, "..");
        assert_eq!(l.text(), "");
        // `.` after f is the character asked for, not a repeat
        let mut l = line("a.b<esc>0x");
        run(&mut l, "f.");
        assert_eq!(l.cursor(), 0);
        assert_eq!(l.text(), ".b");
        // nothing changed yet: nothing to play
        let mut l = Line::default();
        l.set_history(["old".to_string()]);
        run(&mut l, "<esc>.");
        assert_eq!(l.text(), "");
    }

    #[test]
    fn dot_is_one_undo_step_and_never_plays_a_completion_it_cannot_see() {
        let mut l = line("x<esc>0");
        run(&mut l, "iab<esc>.");
        assert_eq!(l.text(), "aabbx");
        run(&mut l, "u");
        assert_eq!(l.text(), "abx");
        // a tab completion swapped the typed word: those keys no longer make the text, so they are not kept
        let mut l = Line::default();
        run(&mut l, "ab");
        l.replace_range(0, 2, "zzz");
        run(&mut l, "<esc>");
        run(&mut l, ".");
        assert_eq!(l.text(), "zzz");
    }

    #[test]
    fn ctrl_r_puts_back_what_u_took() {
        let mut l = line("abc<esc>0x");
        run(&mut l, "u");
        assert_eq!(l.text(), "abc");
        l.key(ctrl('r'));
        assert_eq!(l.text(), "bc");
        l.key(ctrl('r'));
        assert_eq!(l.text(), "bc", "nothing more to put back");
        run(&mut l, "u");
        assert_eq!(l.text(), "abc");
        // a new change ends the way forward
        run(&mut l, "x");
        l.key(ctrl('r'));
        assert_eq!(l.text(), "bc");
        run(&mut l, "u");
        assert_eq!(l.text(), "abc");
    }

    #[test]
    fn tilde_flips_the_case_of_n_characters_and_steps_past_them() {
        let mut l = line("hello<esc>0");
        run(&mut l, "~");
        assert_eq!((l.text().as_str(), l.cursor()), ("Hello", 1));
        run(&mut l, "3~");
        assert_eq!((l.text().as_str(), l.cursor()), ("HELLo", 4));
        // at the end it stays on the last character, and flips it
        run(&mut l, "~");
        assert_eq!((l.text().as_str(), l.cursor()), ("HELLO", 4));
        run(&mut l, "u");
        assert_eq!(l.text(), "HELLo");
        // digits, blanks and a letter that grows when cased are left as they are
        let mut l = line("1 ß<esc>0");
        run(&mut l, "3~");
        assert_eq!(l.text(), "1 ß");
        // a count past the end flips what is there
        let mut l = line("ab<esc>0");
        run(&mut l, "9~");
        assert_eq!(l.text(), "AB");
        // `.` repeats it
        let mut l = line("abcd<esc>0");
        run(&mut l, "~.");
        assert_eq!(l.text(), "ABcd");
    }

    #[test]
    fn s_and_big_s_cut_and_type_instead() {
        let mut l = line("hello<esc>0");
        run(&mut l, "sJ<esc>");
        assert_eq!(l.text(), "Jello");
        run(&mut l, "0");
        run(&mut l, "2sXY<esc>");
        assert_eq!(l.text(), "XYllo");
        // the cut goes to the register, as in vi
        run(&mut l, "0P");
        assert_eq!(l.text(), "JeXYllo");
        let mut l = line("hello world<esc>");
        run(&mut l, "Shi<esc>");
        assert_eq!(l.text(), "hi");
        assert_eq!(l.mode(), Mode::Normal);
        // on an empty line `s` just opens insert
        let mut l = Line::default();
        run(&mut l, "<esc>s");
        assert_eq!(l.mode(), Mode::Insert);
        // a pending operator is dropped, not combined
        let mut l = line("abc<esc>0");
        run(&mut l, "ds");
        assert_eq!(l.text(), "abc");
    }
}
