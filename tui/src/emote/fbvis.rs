//! is the console showing our pixels right now? painted pixels are only right
//! while the foreground VT is the one our output goes to and, under tmux, a
//! kernel-console client is showing OUR window with our pane on top and not in
//! copy mode. everything else (a tab switch, a zoom, ctrl-alt-f2) and a paint
//! lands on whatever IS on screen. the answer comes from asking, never from
//! focus events — those only say "ask again now". a query that fails is "no".

use super::tmuxpass::tmux_bounded;

/// where the console grid we're drawing into lives: the bare kernel console,
/// or a tmux pane on top of one.
pub enum Host {
    Console,
    Tmux {
        pane: String,
    },
    /// the tests' pretend console: always showing us, at the top-left.
    #[cfg(test)]
    Shown,
}

/// one answer: is our pane's pixels on screen, where its top-left is, and which
/// console client shows it (so a redraw can be asked of exactly that client).
#[derive(Debug, PartialEq)]
pub struct Reading {
    pub visible: bool,
    /// not visible because the pane is in a tmux mode (copy mode).
    pub in_mode: bool,
    pub origin: (u16, u16),
    pub tty: Option<String>,
}

#[derive(Debug, PartialEq)]
pub struct Here {
    pub window: String,
    pub pane_active: bool,
    pub zoomed: bool,
    pub in_mode: bool,
    pub origin: (u16, u16),
}

#[derive(Debug, PartialEq)]
pub struct Client {
    pub tty: String,
    pub term: String,
    pub window: String,
}

const FMT_HERE: &str =
    "#{window_id} #{pane_active} #{window_zoomed_flag} #{pane_in_mode} #{pane_left} #{pane_top}";
const FMT_CLIENT: &str = "#{client_tty} #{client_termname} #{window_id}";

impl Host {
    pub fn detect() -> Option<Host> {
        let term = std::env::var("TERM").unwrap_or_default();
        if std::env::var_os("TMUX").is_some() {
            // only when the ATTACHED CLIENT is a kernel console. a tmux
            // session also reachable from foot/ssh answers something else,
            // and blitting then would paint over whatever VT is up.
            return match tmux(&["display", "-p", "#{client_termname}"])?.trim() {
                "linux" => Some(Host::Tmux {
                    pane: std::env::var("TMUX_PANE").unwrap_or_default(),
                }),
                _ => None,
            };
        }
        // bare console: no multiplexer, and no compositor holding the scanout.
        if term == "linux"
            && std::env::var_os("WAYLAND_DISPLAY").is_none()
            && std::env::var_os("DISPLAY").is_none()
        {
            return Some(Host::Console);
        }
        None
    }

    /// the whole console's cell grid (not the pane's).
    pub fn grid(&self) -> Option<(u16, u16)> {
        match self {
            Host::Console => crossterm::terminal::size().ok(),
            Host::Tmux { .. } => {
                let out = tmux(&["display", "-p", "#{client_width} #{client_height}"])?;
                let mut it = out.split_whitespace();
                Some((it.next()?.parse().ok()?, it.next()?.parse().ok()?))
            }
            #[cfg(test)]
            Host::Shown => None,
        }
    }

    /// ask now: one tmux invocation (~2ms) answers the pane's place AND who is
    /// looking at it. None = the question failed, which callers treat as hidden.
    pub fn read(&self) -> Option<Reading> {
        let vt = active_vt();
        match self {
            Host::Console => Some(Reading {
                visible: console_visible(own_tty().as_deref(), vt.as_deref()),
                in_mode: false,
                origin: (0, 0),
                tty: None,
            }),
            Host::Tmux { pane } => {
                let out = tmux(&[
                    "display",
                    "-p",
                    "-t",
                    pane,
                    FMT_HERE,
                    ";",
                    "list-clients",
                    "-F",
                    FMT_CLIENT,
                ])?;
                let (here, clients) = parse(&out)?;
                Some(judge(&here, &clients, vt.as_deref()))
            }
            #[cfg(test)]
            Host::Shown => Some(Reading {
                visible: true,
                in_mode: false,
                origin: (0, 0),
                tty: None,
            }),
        }
    }

    /// make tmux rewrite that client's whole screen, wiping pixels painted in
    /// the moments before we noticed the window had gone.
    pub fn refresh(&self, tty: Option<&str>) {
        if let (Host::Tmux { .. }, Some(tty)) = (self, tty) {
            let _ = tmux(&["refresh-client", "-t", tty]);
        }
    }
}

/// ask tmux's copy mode to rebuild what it shows from the pane as it is now (it
/// shows a snapshot taken at entry). best effort: a tmux too old for it, or a
/// pane that left the mode already, is just a quiet no.
impl Host {
    pub fn resync_mode(&self) {
        if let Host::Tmux { pane } = self {
            resync_on(&[], pane);
        }
    }
}

/// both names in one call, new first: tmux 3.8 calls it `refresh-now`, older
/// ones `refresh-from-pane`, and a copy-mode command a tmux does not know is
/// silently ignored — so sending both covers every tmux from 3.2 up.
fn resync_on(base: &[&str], pane: &str) {
    let _ = tmux_bounded(
        base,
        &[
            "send-keys",
            "-t",
            pane,
            "-X",
            "refresh-now",
            ";",
            "send-keys",
            "-t",
            pane,
            "-X",
            "refresh-from-pane",
        ],
    );
}

fn tmux(args: &[&str]) -> Option<String> {
    tmux_bounded(&[], args)
}

/// the first line is our pane, every later line is one attached client.
pub fn parse(out: &str) -> Option<(Here, Vec<Client>)> {
    let mut lines = out.lines();
    let here = parse_here(lines.next()?)?;
    Some((here, lines.filter_map(parse_client).collect()))
}

pub fn parse_here(line: &str) -> Option<Here> {
    let mut it = line.split_whitespace();
    let window = it.next()?.to_string();
    let flag = |s: &str| match s {
        "1" => Some(true),
        "0" => Some(false),
        _ => None,
    };
    let pane_active = flag(it.next()?)?;
    let zoomed = flag(it.next()?)?;
    let in_mode = flag(it.next()?)?;
    let origin = (it.next()?.parse().ok()?, it.next()?.parse().ok()?);
    it.next().is_none().then_some(Here {
        window,
        pane_active,
        zoomed,
        in_mode,
        origin,
    })
}

/// a client with no terminal name (still attaching) has fewer fields and is skipped.
pub fn parse_client(line: &str) -> Option<Client> {
    let mut it = line.split_whitespace();
    let c = Client {
        tty: it.next()?.to_string(),
        term: it.next()?.to_string(),
        window: it.next()?.to_string(),
    };
    it.next().is_none().then_some(c)
}

/// "/dev/tty1" and "tty1" are the same console.
fn short(tty: &str) -> &str {
    tty.strip_prefix("/dev/").unwrap_or(tty)
}

/// the pixels are ours to paint only if a kernel-console client that is on the
/// foreground VT shows our window, and our pane is the one on top in it.
pub fn judge(here: &Here, clients: &[Client], vt: Option<&str>) -> Reading {
    // a zoomed window shows only its active pane; copy mode is tmux's own screen
    let covered = (here.zoomed && !here.pane_active) || here.in_mode;
    let shown = clients.iter().find(|c| {
        c.term == "linux"
            && c.window == here.window
            && vt.is_some_and(|vt| vt.trim() == short(&c.tty))
    });
    Reading {
        visible: !covered && shown.is_some(),
        in_mode: here.in_mode,
        origin: here.origin,
        tty: shown.map(|c| c.tty.clone()),
    }
}

/// bare console: our tty is the foreground VT.
pub fn console_visible(own: Option<&str>, vt: Option<&str>) -> bool {
    matches!((own, vt), (Some(o), Some(v)) if short(o) == v.trim())
}

/// the VT the kernel is showing, e.g. `tty1`.
fn active_vt() -> Option<String> {
    std::fs::read_to_string("/sys/class/tty/tty0/active")
        .ok()
        .map(|s| s.trim().to_string())
}

fn own_tty() -> Option<String> {
    [1, 0, 2].into_iter().find_map(|fd| {
        // SAFETY: ttyname returns null or a pointer to a static nul-terminated buffer
        let p = unsafe { libc::ttyname(fd) };
        if p.is_null() {
            return None;
        }
        // SAFETY: non-null and nul-terminated per the call above
        let s = unsafe { std::ffi::CStr::from_ptr(p) };
        s.to_str().ok().map(str::to_string)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn here() -> Here {
        parse_here("@3 1 0 0 12 4").unwrap()
    }

    fn lin(tty: &str, window: &str) -> Client {
        Client {
            tty: tty.into(),
            term: "linux".into(),
            window: window.into(),
        }
    }

    #[test]
    fn our_window_on_the_foreground_console_is_visible() {
        let r = judge(&here(), &[lin("/dev/tty1", "@3")], Some("tty1"));
        assert!(r.visible);
        assert_eq!(r.origin, (12, 4));
        assert_eq!(r.tty.as_deref(), Some("/dev/tty1"));
    }

    #[test]
    fn another_window_on_screen_is_hidden() {
        let r = judge(&here(), &[lin("/dev/tty1", "@7")], Some("tty1"));
        assert!(!r.visible);
    }

    #[test]
    fn a_zoomed_sibling_hides_us_but_a_zoomed_us_does_not() {
        let mut h = here();
        h.zoomed = true;
        h.pane_active = false;
        let c = [lin("/dev/tty1", "@3")];
        assert!(!judge(&h, &c, Some("tty1")).visible);
        h.pane_active = true;
        assert!(judge(&h, &c, Some("tty1")).visible);
    }

    #[test]
    fn copy_mode_hides_us_and_says_why() {
        let mut h = here();
        h.in_mode = true;
        let r = judge(&h, &[lin("/dev/tty1", "@3")], Some("tty1"));
        assert!(!r.visible && r.in_mode);
        // a tab switch is hidden but not for the mode
        let r = judge(&here(), &[lin("/dev/tty1", "@7")], Some("tty1"));
        assert!(!r.visible && !r.in_mode);
    }

    #[test]
    fn another_console_in_front_hides_us() {
        let r = judge(&here(), &[lin("/dev/tty1", "@3")], Some("tty2\n"));
        assert!(!r.visible);
        assert!(!judge(&here(), &[lin("/dev/tty1", "@3")], None).visible);
    }

    #[test]
    fn a_window_shown_only_to_a_non_console_client_is_hidden() {
        let foot = Client {
            tty: "/dev/pts/4".into(),
            term: "foot".into(),
            window: "@3".into(),
        };
        assert!(!judge(&here(), &[foot], Some("tty1")).visible);
    }

    #[test]
    fn any_one_console_client_showing_us_is_enough() {
        let c = [lin("/dev/tty2", "@9"), lin("/dev/tty1", "@3")];
        let r = judge(&here(), &c, Some("tty1"));
        assert!(r.visible);
        assert_eq!(r.tty.as_deref(), Some("/dev/tty1"));
    }

    #[test]
    fn a_whole_answer_splits_into_our_pane_and_each_client() {
        let (h, c) = parse("@3 1 0 0 12 4\n/dev/tty1 linux @3\n/dev/pts/2 foot @8\n").unwrap();
        assert_eq!(h, here());
        assert_eq!(c.len(), 2);
        assert_eq!(c[1].term, "foot");
    }

    #[test]
    fn a_failed_or_garbled_answer_is_nothing() {
        assert!(parse("").is_none());
        assert!(parse("@3 1 0 0 12\n").is_none());
        assert!(parse("@3 yes 0 0 12 4\n").is_none());
        assert!(parse("@3 1 0 0 12 4 9\n").is_none());
        // a client still attaching has no termname: skipped, not misread
        let (_, c) = parse("@3 1 0 0 0 0\n/dev/tty1 @3\n").unwrap();
        assert!(c.is_empty());
    }

    #[test]
    fn the_bare_console_is_visible_only_on_its_own_vt() {
        assert!(console_visible(Some("/dev/tty1"), Some("tty1\n")));
        assert!(!console_visible(Some("/dev/tty1"), Some("tty2")));
        assert!(!console_visible(None, Some("tty1")));
        assert!(!console_visible(Some("/dev/tty1"), None));
    }

    use super::super::tmuxpass::tmux_bounded_wait;

    /// a fresh server on a loaded machine can take far longer than the app waits on a running one.
    const TEST_WAIT: std::time::Duration = std::time::Duration::from_secs(10);

    /// kills the private tmux server however the test ends.
    struct Server(String);
    impl Server {
        fn run(&self, args: &[&str]) -> Option<String> {
            tmux_bounded_wait(&["-L", &self.0, "-f", "/dev/null"], args, TEST_WAIT)
        }
    }
    impl Drop for Server {
        fn drop(&mut self) {
            let _ = tmux_bounded_wait(&["-L", &self.0], &["kill-server"], TEST_WAIT);
        }
    }

    // a real tmux, private socket: copy mode shows a snapshot from entry, and the
    // resync makes it show what the pane holds now. quiet pass without tmux.
    #[test]
    fn the_resync_makes_copy_mode_show_the_pane_as_it_is_now() {
        if tmux(&["-V"]).is_none() {
            return;
        }
        let name = format!(
            "fbvis-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.subsec_nanos())
        );
        let srv = Server(name.clone());
        srv.run(&["new-session", "-d", "-x", "60", "-y", "6", "cat"])
            .expect("a private tmux server starts");
        let ids = srv
            .run(&["list-panes", "-a", "-F", "#{pane_id} #{pane_tty}"])
            .expect("the pane is listed");
        let (pane, tty) = ids.trim().split_once(' ').expect("id and tty");
        let shows = |text: &str, mode: bool| {
            let mut a = vec!["capture-pane", "-p", "-t", pane];
            if mode {
                a.push("-M");
            }
            srv.run(&a).is_some_and(|s| s.contains(text))
        };
        let wait = |ok: &dyn Fn() -> bool| {
            for _ in 0..400 {
                if ok() {
                    return true;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            false
        };
        std::fs::write(tty, "AAAA").unwrap();
        assert!(wait(&|| shows("AAAA", false)), "AAAA reached the pane");
        srv.run(&["copy-mode", "-t", pane]).unwrap();
        std::fs::write(tty, "\rBBBB").unwrap();
        assert!(wait(&|| shows("BBBB", false)), "BBBB reached the pane");
        assert!(shows("AAAA", true), "copy mode shows the entry snapshot");
        let base = ["-L", name.as_str(), "-f", "/dev/null"];
        assert!(
            wait(&|| {
                resync_on(&base, pane);
                shows("BBBB", true)
            }),
            "copy mode shows the pane as it is now after the resync"
        );
    }
}
