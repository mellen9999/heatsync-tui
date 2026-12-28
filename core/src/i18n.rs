//! i18n — one small lookup over `locales/<lc>.txt` (`key=value` lines, embedded
//! with `include_str!` so `cargo package` ships them). the english file is the
//! source of truth: any key a locale lacks falls back to it, and a key english
//! lacks renders as "" — a raw key never reaches the screen.
//!
//! value escapes: `\n` newline, `\\` backslash. placeholders are `{name}`.
//! no i/o here: the face reads LANG & co (or the windows locale) and hands the
//! strings to [`detect`] / [`set`].

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

/// the 34 shipped locales — same set as the browser extension.
pub const LOCALES: [&str; 34] = [
    "ar", "bg", "cs", "da", "de", "el", "en", "es", "fi", "fr", "he", "hi", "hu", "id", "it", "ja",
    "ko", "ms", "nl", "no", "pl", "pt_BR", "pt_PT", "ro", "ru", "sk", "sv", "th", "tl", "tr", "uk",
    "vi", "zh_CN", "zh_TW",
];

const EN: usize = 6;

const FILES: [&str; 34] = [
    include_str!("../locales/ar.txt"),
    include_str!("../locales/bg.txt"),
    include_str!("../locales/cs.txt"),
    include_str!("../locales/da.txt"),
    include_str!("../locales/de.txt"),
    include_str!("../locales/el.txt"),
    include_str!("../locales/en.txt"),
    include_str!("../locales/es.txt"),
    include_str!("../locales/fi.txt"),
    include_str!("../locales/fr.txt"),
    include_str!("../locales/he.txt"),
    include_str!("../locales/hi.txt"),
    include_str!("../locales/hu.txt"),
    include_str!("../locales/id.txt"),
    include_str!("../locales/it.txt"),
    include_str!("../locales/ja.txt"),
    include_str!("../locales/ko.txt"),
    include_str!("../locales/ms.txt"),
    include_str!("../locales/nl.txt"),
    include_str!("../locales/no.txt"),
    include_str!("../locales/pl.txt"),
    include_str!("../locales/pt_BR.txt"),
    include_str!("../locales/pt_PT.txt"),
    include_str!("../locales/ro.txt"),
    include_str!("../locales/ru.txt"),
    include_str!("../locales/sk.txt"),
    include_str!("../locales/sv.txt"),
    include_str!("../locales/th.txt"),
    include_str!("../locales/tl.txt"),
    include_str!("../locales/tr.txt"),
    include_str!("../locales/uk.txt"),
    include_str!("../locales/vi.txt"),
    include_str!("../locales/zh_CN.txt"),
    include_str!("../locales/zh_TW.txt"),
];

type Map = HashMap<&'static str, Cow<'static, str>>;

/// what the program was run as, when that is not `heatsync-tui` (the AUR package also installs it as `hs`).
static PROG: OnceLock<String> = OnceLock::new();
const PROG_DEFAULT: &str = "heatsync-tui";

static CATS: [OnceLock<Map>; 34] = [const { OnceLock::new() }; 34];
static CUR: AtomicUsize = AtomicUsize::new(EN);

/// the name to print in a login command: the file stem of how the program was started, as one clean word
/// (letters, digits, `.` `_` `-`), else `heatsync-tui`. `arg0` is `argv[0]`.
pub fn program_name(arg0: &str) -> String {
    let stem = std::path::Path::new(arg0)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    let clean = !stem.is_empty()
        && stem.len() <= 40
        && stem
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    if clean { stem } else { PROG_DEFAULT }.to_string()
}

/// call once at start, before any text is looked up: every `heatsync-tui login`/`update` the catalogs print then
/// reads with the name the program was run as. later calls change nothing.
pub fn set_program(arg0: &str) {
    let _ = PROG.set(program_name(arg0));
}

/// the commands a catalog tells people to type: `heatsync-tui login` in a value → `<prog> login`.
const TYPED: [&str; 5] = ["login", "update", "log", "search", "top"];
/// every word the program answers to after its name (`heatsync-tui <word>`), for the test below
#[cfg(test)]
const COMMANDS: [&str; 13] = [
    "log",
    "search",
    "hot",
    "top",
    "login",
    "logout",
    "lang",
    "status",
    "update",
    "probe",
    "diag",
    "render-test",
    "help",
];

fn rename(v: Cow<'static, str>, prog: &str) -> Cow<'static, str> {
    let typed = |c: &str| format!("heatsync-tui {c}");
    if prog == PROG_DEFAULT || !TYPED.iter().any(|c| v.contains(&typed(c))) {
        return v;
    }
    let mut s = v.into_owned();
    for c in TYPED {
        s = s.replace(&typed(c), &format!("{prog} {c}"));
    }
    Cow::Owned(s)
}

fn parse(src: &'static str) -> Map {
    let prog = PROG.get().map(String::as_str).unwrap_or(PROG_DEFAULT);
    let mut m = Map::new();
    for line in src.lines() {
        if line.starts_with('#') {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let v = if v.contains('\\') {
            Cow::Owned(v.replace("\\n", "\n").replace("\\\\", "\\"))
        } else {
            Cow::Borrowed(v)
        };
        m.insert(k.trim(), rename(v, prog));
    }
    m
}

fn cat(i: usize) -> &'static Map {
    CATS[i].get_or_init(|| parse(FILES[i]))
}

/// every key + raw value of a locale (tests in both crates; not public api).
#[doc(hidden)]
pub fn entries(code: &str) -> Vec<(&'static str, &'static str)> {
    let Some(i) = LOCALES.iter().position(|l| *l == code) else {
        return Vec::new();
    };
    cat(i).iter().map(|(k, v)| (*k, v.as_ref())).collect()
}

/// the active locale code.
pub fn current() -> &'static str {
    LOCALES[CUR.load(Ordering::Relaxed)]
}

/// the languages a person has read and signed off — the same rule as the website and the browser extension
/// (`REVIEWED_LOCALES` in the site's `shared/locale.ts`). the automatic pick only follows the computer's language
/// into one of these; every other language shows english until it lands here. english alone today.
pub const REVIEWED: [&str; 1] = ["en"];

/// the locale a setting picks: an explicit code/locale string always wins, "auto"/""
/// follows `detected` (the os locale) only into a reviewed language, else english.
/// unknown → english.
pub fn pick(setting: &str, detected: &str) -> &'static str {
    pick_with(setting, detected, &REVIEWED)
}

fn pick_with(setting: &str, detected: &str, reviewed: &[&str]) -> &'static str {
    let setting = setting.trim();
    if setting.is_empty() || setting.eq_ignore_ascii_case("auto") {
        let lc = resolve(detected);
        return if reviewed.contains(&lc) { lc } else { "en" };
    }
    resolve(setting)
}

/// make `pick(setting, detected)` the active locale.
pub fn set(setting: &str, detected: &str) {
    let lc = pick(setting, detected);
    let i = LOCALES.iter().position(|l| *l == lc).unwrap_or(EN);
    CUR.store(i, Ordering::Relaxed);
}

/// the translated string for `key` in the active locale, english if missing,
/// "" if english lacks it too.
pub fn tr(key: &str) -> &'static str {
    let cur = CUR.load(Ordering::Relaxed);
    if let Some(v) = cat(cur).get(key) {
        return v;
    }
    cat(EN).get(key).map(|v| v.as_ref()).unwrap_or("")
}

/// `tr` with `{name}` placeholders filled from `args`.
pub fn trf(key: &str, args: &[(&str, &str)]) -> String {
    fill(tr(key), args)
}

fn fill(s: &str, args: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(s.len() + 16);
    let mut rest = s;
    while let Some(a) = rest.find('{') {
        out.push_str(&rest[..a]);
        let after = &rest[a + 1..];
        match after.find('}') {
            Some(b) => {
                match args.iter().find(|(k, _)| *k == &after[..b]) {
                    Some((_, v)) => out.push_str(v),
                    None => out.push_str(&rest[a..a + b + 2]),
                }
                rest = &after[b + 1..];
            }
            None => {
                out.push_str(&rest[a..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

/// the placeholder names in `s`, in order.
#[cfg(test)]
fn placeholders(s: &str) -> Vec<&str> {
    let mut v = Vec::new();
    let mut rest = s;
    while let Some(a) = rest.find('{') {
        let after = &rest[a + 1..];
        let Some(b) = after.find('}') else { break };
        v.push(&after[..b]);
        rest = &after[b + 1..];
    }
    v
}

/// os locale string (`pt_BR.UTF-8`, `zh-Hant-TW`, `nb_NO`, `fil`) → nearest
/// shipped code, "en" when nothing fits.
pub fn resolve(raw: &str) -> &'static str {
    let base = raw.split(['.', '@']).next().unwrap_or("");
    let norm = base.replace('-', "_").to_ascii_lowercase();
    let mut parts = norm.split('_');
    let lang = parts.next().unwrap_or("");
    let rest: Vec<&str> = parts.collect();
    let has = |t: &str| rest.contains(&t);
    let code = match lang {
        "" | "c" | "posix" => return "en",
        "nb" | "nn" | "no" => "no",
        "fil" | "tl" => "tl",
        "iw" => "he",
        "in" => "id",
        "pt" => {
            if has("pt") {
                "pt_PT"
            } else {
                "pt_BR"
            }
        }
        "zh" => {
            if has("hant") || has("tw") || has("hk") || has("mo") {
                "zh_TW"
            } else {
                "zh_CN"
            }
        }
        l => l,
    };
    LOCALES
        .iter()
        .find(|l| l.eq_ignore_ascii_case(code))
        .copied()
        .unwrap_or("en")
}

/// first non-empty value of LC_ALL, LC_MESSAGES, LANG (via `get`), posix
/// precedence — `C`/`POSIX` there means english. "" when none is set.
pub fn detect(get: impl Fn(&str) -> Option<String>) -> String {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .filter_map(|k| get(k))
        .find(|v| !v.trim().is_empty())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_login_command_reads_with_the_name_the_program_was_run_as() {
        assert_eq!(program_name("/usr/bin/hs"), "hs");
        assert_eq!(program_name("heatsync-tui"), "heatsync-tui");
        assert_eq!(program_name(r"C:\bin\heatsync-tui.exe"), "heatsync-tui");
        assert_eq!(program_name("./target/debug/heatsync-tui"), "heatsync-tui");
        // anything that is not one clean word falls back
        assert_eq!(program_name(""), "heatsync-tui");
        assert_eq!(program_name("a b"), "heatsync-tui");
        assert_eq!(program_name("`x`"), "heatsync-tui");
        assert_eq!(program_name("{platform}"), "heatsync-tui");
        assert_eq!(program_name(&"a".repeat(41)), "heatsync-tui");
        let v = Cow::Borrowed("run `heatsync-tui login` again; heatsync-tui — a chat");
        assert_eq!(
            rename(v.clone(), "hs"),
            "run `hs login` again; heatsync-tui — a chat",
            "only the login command is renamed"
        );
        assert_eq!(rename(v.clone(), "heatsync-tui"), v);
        assert_eq!(
            rename(Cow::Borrowed("0.20.0 is out · heatsync-tui update"), "hs"),
            "0.20.0 is out · hs update"
        );
    }

    use super::*;
    use std::collections::BTreeSet;

    fn en() -> Vec<(&'static str, &'static str)> {
        entries("en")
    }

    #[test]
    fn every_locale_has_every_key() {
        let keys: BTreeSet<&str> = en().into_iter().map(|(k, _)| k).collect();
        assert!(keys.len() > 200);
        for lc in LOCALES {
            let got: BTreeSet<&str> = entries(lc).into_iter().map(|(k, _)| k).collect();
            let missing: Vec<_> = keys.difference(&got).collect();
            let extra: Vec<_> = got.difference(&keys).collect();
            assert!(missing.is_empty(), "{lc} missing {missing:?}");
            assert!(extra.is_empty(), "{lc} extra {extra:?}");
        }
    }

    /// a line that tells someone what to type names the program they have: three usage lines said
    /// `heatsync log …` in every language, a command that is not on anyone's machine
    #[test]
    fn a_command_to_type_names_the_real_program() {
        for lc in LOCALES {
            for (k, v) in entries(lc) {
                for c in COMMANDS {
                    let bare = format!("heatsync {c}");
                    // `heatsync log` inside `heatsync login` is that longer word's business
                    let typed = v.match_indices(&bare).any(|(i, _)| {
                        !v[i + bare.len()..]
                            .chars()
                            .next()
                            .is_some_and(char::is_alphanumeric)
                    });
                    assert!(
                        !typed,
                        "{lc} {k}: `{bare}` reads as a command and is not one: write heatsync-tui {c}"
                    );
                }
            }
        }
        // and the usage lines follow a renamed binary, as the login line does
        assert_eq!(
            rename(Cow::Borrowed("usage: heatsync-tui log <channel>"), "hs"),
            "usage: hs log <channel>"
        );
        assert_eq!(
            rename(
                Cow::Borrowed("run: heatsync-tui logout, then heatsync-tui login"),
                "hs"
            ),
            "run: hs logout, then hs login"
        );
    }

    /// a key written twice gives one of its two meanings to both places that ask
    /// for it: `keys.title` was the help header AND the W row's text.
    #[test]
    fn no_locale_defines_a_key_twice() {
        // read the files as written: the parsed map has already kept only one
        for (lc, src) in LOCALES.iter().zip(FILES) {
            let mut seen = BTreeSet::new();
            let twice: Vec<&str> = src
                .lines()
                .filter(|l| !l.starts_with('#'))
                .filter_map(|l| l.split_once('='))
                .map(|(k, _)| k.trim())
                .filter(|k| !seen.insert(*k))
                .collect();
            assert!(twice.is_empty(), "{lc} defines twice: {twice:?}");
        }
    }

    /// the empty message box, the same words as the desktop app, the extension and the site (their tests pin the
    /// same lines): a line here that wanders from them is a box that reads differently in each app
    #[test]
    fn the_empty_box_says_the_words_every_app_says() {
        let en: HashMap<&str, &str> = en().into_iter().collect();
        for (k, words) in [
            ("draw.hint_channel", "type to chat"),
            (
                "draw.hint_feed",
                "post to heatsync... \u{b7} /feed hot new \u{b7} r replies",
            ),
            (
                "draw.hint_whispers",
                "/w user msg \u{b7} /dm user msg \u{b7} r on a row replies",
            ),
            (
                "convos.hint_with",
                "type to {name} \u{b7} esc shows every conversation",
            ),
            ("lock.banned", "you are banned from this channel"),
            ("lock.timed_out", "you are timed out \u{b7} {left} left"),
        ] {
            assert_eq!(en[k], words, "{k}");
        }
    }

    #[test]
    fn placeholder_sets_match_english() {
        let base: HashMap<&str, &str> = en().into_iter().collect();
        for lc in LOCALES {
            for (k, v) in entries(lc) {
                let mut a = placeholders(base[k]);
                let mut b = placeholders(v);
                a.sort_unstable();
                b.sort_unstable();
                assert_eq!(a, b, "{lc} {k}: {v}");
                assert!(!v.trim().is_empty(), "{lc} {k} empty");
            }
        }
    }

    #[test]
    fn translations_are_not_raw_keys_or_wrapped() {
        for lc in LOCALES {
            for (k, v) in entries(lc) {
                assert_ne!(v, k, "{lc} {k} renders raw");
                assert_eq!(v, v.trim_matches([' ', '\t']), "{lc} {k} has edge spaces");
            }
        }
    }

    /// the emote inventory shipped with its english copied into every language file, so a
    /// japanese or arabic reader got english for the whole feature. a line that is letter for
    /// letter the english one in all twelve languages that do not share the english alphabet
    /// is a line nobody translated. only a platform feature's own name may stay (KEPT), and a
    /// line with no word of three letters outside {placeholders}, <slots>, [tags] and `commands`
    /// ("[DM]", "{what}: {state}") has nothing to translate.
    #[test]
    fn a_line_is_never_english_in_every_far_script_language() {
        const FAR: [&str; 12] = [
            "ar", "he", "hi", "ja", "ko", "th", "zh_CN", "zh_TW", "ru", "uk", "bg", "el",
        ];
        const KEPT: [&str; 5] = [
            "proto.superchat",
            "proto.superchat_amount",
            "proto.supersticker",
            "proto.supersticker_amount",
            "draw.mode_emotes",
        ];
        fn has_a_word(en: &str) -> bool {
            let (mut depth, mut tick, mut run) = (0, false, 0);
            for c in en.chars() {
                match c {
                    '{' | '<' | '[' => depth += 1,
                    '}' | '>' | ']' => depth = (depth - 1).max(0),
                    '`' => tick = !tick,
                    _ if depth > 0 || tick => {}
                    _ => {
                        run = if c.is_ascii_alphabetic() { run + 1 } else { 0 };
                        if run >= 3 {
                            return true;
                        }
                    }
                }
            }
            false
        }
        let base: HashMap<&str, &str> = en().into_iter().collect();
        let far: Vec<HashMap<&str, &str>> = FAR
            .iter()
            .map(|lc| entries(lc).into_iter().collect())
            .collect();
        let mut untranslated: Vec<&str> = base
            .iter()
            .filter(|(k, en)| has_a_word(en) && !KEPT.contains(*k))
            .filter(|(k, en)| far.iter().all(|m| m.get(*k) == Some(*en)))
            .map(|(k, _)| *k)
            .collect();
        untranslated.sort_unstable();
        assert!(
            untranslated.is_empty(),
            "english in every far-script language: {untranslated:?}"
        );
    }

    /// the text of every string literal in rust source: escapes, char literals (`'"'`), raw strings
    /// and comments are read as rust reads them, so a quote inside one never shifts the rest.
    fn literals(src: &str) -> Vec<&str> {
        let b = src.as_bytes();
        let (mut out, mut i) = (Vec::new(), 0);
        while i < b.len() {
            match b[i] {
                b'/' if b.get(i + 1) == Some(&b'/') => {
                    i = src[i..].find('\n').map_or(b.len(), |n| i + n);
                }
                b'/' if b.get(i + 1) == Some(&b'*') => {
                    i = src[i + 2..].find("*/").map_or(b.len(), |n| i + n + 4);
                }
                // a char literal; a lone `'` is a lifetime
                b'\'' if b.get(i + 1) == Some(&b'\\') => {
                    i = src[i + 2..].find('\'').map_or(b.len(), |n| i + n + 3);
                }
                b'\'' => {
                    let mut cs = src[i + 1..].char_indices().skip(1);
                    i += match cs.next() {
                        Some((n, '\'')) => n + 2,
                        _ => 1,
                    };
                }
                b'r' if matches!(b.get(i + 1), Some(b'"' | b'#'))
                    && (i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_')) =>
                {
                    let hashes = b[i + 1..].iter().take_while(|&&c| c == b'#').count();
                    let open = i + 1 + hashes;
                    if b.get(open) != Some(&b'"') {
                        i += 1;
                        continue;
                    }
                    let close = format!("\"{}", "#".repeat(hashes));
                    let end = src[open + 1..]
                        .find(&close)
                        .map_or(b.len(), |n| open + 1 + n);
                    out.push(&src[open + 1..end]);
                    i = end + close.len();
                }
                b'"' => {
                    let mut j = i + 1;
                    while j < b.len() && b[j] != b'"' {
                        j += if b[j] == b'\\' { 2 } else { 1 };
                    }
                    out.push(&src[i + 1..j.min(b.len())]);
                    i = j + 1;
                }
                _ => i += 1,
            }
        }
        out
    }

    #[test]
    fn literals_reads_strings_as_rust_does() {
        let src = r##"a("x.y"); b('"'); c("q \"d.e\" r"); // "not.this"
            let s = r#"raw "k.l""#; fn f<'a>(_: &'a str) {} g('\''); i('…'); h("m.n"); /* "no.pe" */"##;
        assert_eq!(
            literals(src),
            vec!["x.y", "q \\\"d.e\\\" r", "raw \"k.l\"", "m.n"]
        );
    }

    #[test]
    fn every_key_used_in_source_exists() {
        // scan both crates' sources for tr("…") / trf("…") literals
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        // a workspace check: the published crate is built alone, with no tui/ beside it
        if !root.join("tui/src").is_dir() {
            return;
        }
        let known: BTreeSet<&str> = en().into_iter().map(|(k, _)| k).collect();
        let areas: BTreeSet<&str> = known.iter().filter_map(|k| k.split('.').next()).collect();
        let mut used = BTreeSet::new();
        // every .rs under both trees, subfolders included (input/, emote/, …)
        let mut dirs = vec![root.join("core/src"), root.join("tui/src")];
        while let Some(dir) = dirs.pop() {
            for f in std::fs::read_dir(dir).unwrap().flatten() {
                let p = f.path();
                if p.is_dir() {
                    dirs.push(p);
                    continue;
                }
                if p.extension().is_none_or(|e| e != "rs") || p.ends_with("i18n.rs") {
                    continue;
                }
                let src = std::fs::read_to_string(&p).unwrap();
                // every quoted `area.name` literal whose area is a catalog area —
                // catches keys passed bare to helpers (`hint("jk", "draw.h_move")`)
                for part in literals(&src) {
                    let Some((area, name)) = part.split_once('.') else {
                        continue;
                    };
                    if areas.contains(area)
                        && !name.is_empty()
                        && name
                            .chars()
                            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
                    {
                        used.insert(part.to_string());
                    }
                }
            }
        }
        assert!(used.len() > 100, "scan found {}", used.len());
        for k in &used {
            assert!(known.contains(k.as_str()), "key {k} not in en.txt");
        }
        // and nothing in the catalog is dead
        let unused: Vec<_> = known.iter().filter(|k| !used.contains(**k)).collect();
        assert!(unused.is_empty(), "dead keys: {unused:?}");
    }

    #[test]
    fn unknown_key_is_empty_not_the_key() {
        assert_eq!(tr("no.such.key"), "");
        assert_eq!(trf("no.such.key", &[]), "");
    }

    #[test]
    fn locale_mapping() {
        for (raw, want) in [
            ("pt_BR.UTF-8", "pt_BR"),
            ("pt", "pt_BR"),
            ("pt_PT", "pt_PT"),
            ("pt-PT", "pt_PT"),
            ("zh_TW.UTF-8", "zh_TW"),
            ("zh_Hant", "zh_TW"),
            ("zh-Hant-HK", "zh_TW"),
            ("zh_CN", "zh_CN"),
            ("zh-Hans-CN", "zh_CN"),
            ("zh", "zh_CN"),
            ("nb_NO.UTF-8", "no"),
            ("nn", "no"),
            ("fil_PH", "tl"),
            ("iw", "he"),
            ("de_DE@euro", "de"),
            ("ja-JP", "ja"),
            ("C", "en"),
            ("POSIX", "en"),
            ("", "en"),
            ("xx_YY", "en"),
        ] {
            assert_eq!(resolve(raw), want, "{raw}");
        }
    }

    #[test]
    fn detect_follows_posix_precedence() {
        let env = |pairs: &'static [(&str, &str)]| {
            move |k: &str| {
                pairs
                    .iter()
                    .find(|(n, _)| *n == k)
                    .map(|(_, v)| v.to_string())
            }
        };
        assert_eq!(detect(env(&[("LANG", "de_DE.UTF-8")])), "de_DE.UTF-8");
        assert_eq!(
            detect(env(&[("LC_ALL", "fr_FR"), ("LANG", "de_DE")])),
            "fr_FR"
        );
        assert_eq!(
            detect(env(&[("LC_MESSAGES", "ja_JP"), ("LANG", "de_DE")])),
            "ja_JP"
        );
        assert_eq!(detect(env(&[("LC_ALL", ""), ("LANG", "es_ES")])), "es_ES");
        assert_eq!(
            resolve(&detect(env(&[("LC_ALL", "C"), ("LANG", "de")]))),
            "en"
        );
        assert_eq!(detect(env(&[])), "");
    }

    #[test]
    fn a_picked_language_always_wins() {
        assert_eq!(pick("de", "ja_JP"), "de");
        assert_eq!(pick("de", ""), "de");
        assert_eq!(pick("pt_PT", "pt_BR"), "pt_PT");
        assert_eq!(
            pick("ja_JP.UTF-8", "en_US"),
            "ja",
            "a picked value still maps like an os tag"
        );
        assert_eq!(pick("klingon", "ja"), "en");
    }

    #[test]
    fn the_computers_language_is_followed_only_into_a_reviewed_one() {
        for auto in ["auto", "AUTO", "", "  "] {
            assert_eq!(
                pick(auto, "ja_JP.UTF-8"),
                "en",
                "{auto:?}: unreviewed → english"
            );
            assert_eq!(pick(auto, "zh_TW"), "en");
            assert_eq!(pick(auto, "de_DE"), "en");
            assert_eq!(pick(auto, "en_GB.UTF-8"), "en");
            assert_eq!(pick(auto, ""), "en");
        }
        assert_eq!(REVIEWED, ["en"], "english alone, like the site");
        assert!(REVIEWED.iter().all(|l| LOCALES.contains(l)));
    }

    #[test]
    fn a_language_added_to_the_reviewed_list_is_followed_again() {
        let list = ["en", "de", "zh_TW"];
        assert_eq!(pick_with("auto", "de_DE.UTF-8", &list), "de");
        assert_eq!(pick_with("", "zh-Hant-HK", &list), "zh_TW");
        assert_eq!(pick_with("auto", "ja_JP", &list), "en", "still unreviewed");
        assert_eq!(
            pick_with("ja", "de_DE", &list),
            "ja",
            "picked, unreviewed: honoured"
        );
    }

    #[test]
    fn fill_substitutes_and_keeps_unknown() {
        assert_eq!(fill("a {x} b {y}", &[("x", "1")]), "a 1 b {y}");
        assert_eq!(fill("{x}{x}", &[("x", "é")]), "éé");
        assert_eq!(fill("open { brace", &[]), "open { brace");
    }
}
