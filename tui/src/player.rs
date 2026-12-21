//! a video link plays in mpv when mpv is installed, as in the desktop app: a youtube video, a twitch clip
//! or vod, a video file. a page (youtube, twitch) needs yt-dlp too; a file only mpv. anything else, or
//! no mpv, goes to the browser. if mpv gives up (a vod gone, a page it can't read) the browser gets the
//! link after all, and the status line says so. mpv gets only https, one argument after `--`, never a
//! shell, and none of the person's mpv config or scripts. `/watch` plays a tab's live page the same way.
//! where it plays (a window, a tmux pane, the whole screen) and with what is `playplan`'s.

#[cfg(not(test))]
use crate::playplan;
use std::sync::mpsc::Sender;
#[cfg(not(test))]
use std::sync::Mutex;
#[cfg(not(test))]
use std::time::{Duration, Instant};

#[cfg(not(test))]
use heatsync_core::i18n::tr;

const FILES: [&str; 4] = [".mp4", ".webm", ".mov", ".mkv"];

/// the lowercase host (no `www.` / `m.`) and the path (no query, no fragment) of a parsed link.
fn parts(u: &url::Url) -> Option<(String, &str)> {
    let host = u.host_str()?.to_ascii_lowercase();
    let host = host
        .strip_prefix("www.")
        .or_else(|| host.strip_prefix("m."))
        .unwrap_or(&host)
        .to_string();
    Some((host, u.path()))
}

/// a youtube watch / youtu.be / shorts / live / embed link to one video (11 characters); a channel has none.
fn yt_video(u: &url::Url) -> bool {
    let Some((host, path)) = parts(u) else {
        return false;
    };
    let id = match host.as_str() {
        "youtu.be" => path.strip_prefix('/').map(str::to_string),
        "youtube.com" | "music.youtube.com" if path == "/watch" => u
            .query_pairs()
            .find(|(k, _)| k == "v")
            .map(|(_, v)| v.into_owned()),
        "youtube.com" | "music.youtube.com" => ["/shorts/", "/live/", "/embed/"]
            .iter()
            .find_map(|p| path.strip_prefix(p))
            .map(|t| t.split('/').next().unwrap_or("").to_string()),
        _ => None,
    };
    id.is_some_and(|i| i.len() == 11 && heatsync_core::ytname::video_id(&i))
}

/// a video file served as itself: plays without yt-dlp.
fn file(u: &url::Url) -> bool {
    let path = u.path().to_ascii_lowercase();
    FILES.iter().any(|e| path.ends_with(e))
}

/// what plays as a video rather than opens as a page: a youtube video, a twitch clip or vod, a video file.
pub(crate) fn playable(url: &str) -> bool {
    let Ok(u) = url::Url::parse(url) else {
        return false;
    };
    let Some((host, path)) = parts(&u) else {
        return false;
    };
    let segs: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    yt_video(&u)
        || file(&u)
        || (host == "clips.twitch.tv" && segs.len() == 1)
        || (host == "twitch.tv" && matches!(segs[..], ["videos", _] | [_, "clip", _]))
}

/// does this link go to mpv: an https video link, mpv installed, and yt-dlp too unless it is a file.
/// plain http stays in the browser: nothing unencrypted is fed to a player.
pub(crate) fn plays(url: &str, mpv: bool, ytdl: bool) -> bool {
    let https = url::Url::parse(url).is_ok_and(|u| u.scheme() == "https");
    https && mpv && playable(url) && (ytdl || url::Url::parse(url).is_ok_and(|u| file(&u)))
}

/// tests never find a player: every link goes the browser's way.
#[cfg(test)]
pub(crate) fn try_play(_url: &str, _said: &Sender<String>) -> bool {
    false
}

/// what a try at watching did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(test, allow(dead_code))]
pub(crate) enum Went {
    /// mpv has a window of its own.
    Window,
    /// mpv is in a new tmux pane.
    Pane,
    /// mpv has the whole screen: the app steps aside for it (`run_screen_job`, from the main loop).
    Screen,
    /// no player here (mpv or yt-dlp missing): nothing started.
    No,
}

/// tests never find a player either.
#[cfg(test)]
pub(crate) fn watch(_url: &str, _said: &Sender<String>) -> Went {
    Went::No
}

/// a link just played is not started again while its mpv runs or for a few seconds after: mpv and
/// yt-dlp take a moment, and every impatient key would start another player.
#[cfg(not(test))]
const SETTLE: Duration = Duration::from_secs(3);
#[cfg(not(test))]
static STARTED: Mutex<Vec<(String, Instant)>> = Mutex::new(Vec::new());
/// mpv's arguments, waiting for the main loop to give it the whole screen.
#[cfg(not(test))]
static SCREEN: Mutex<Option<Vec<String>>> = Mutex::new(None);

/// play `url` (already checked by [`crate::openurl::target`]) in mpv when it goes there. `false` is "not
/// a player's link here": the caller opens the browser. `said` gets the line to show if mpv gives up.
#[cfg(not(test))]
pub(crate) fn try_play(url: &str, said: &Sender<String>) -> bool {
    if !plays(url, which("mpv"), which("yt-dlp") || which("youtube-dl")) {
        return false;
    }
    start(url, false, said) != Went::No
}

/// play a channel's live page (made by the app, never typed). mpv and yt-dlp both have to be here: a
/// live page is a page, not a file.
#[cfg(not(test))]
pub(crate) fn watch(url: &str, said: &Sender<String>) -> Went {
    let https = url::Url::parse(url).is_ok_and(|u| u.scheme() == "https");
    if !https || !which("mpv") || !(which("yt-dlp") || which("youtube-dl")) {
        return Went::No;
    }
    start(url, true, said)
}

/// where we are, as the plan wants to know it.
#[cfg(not(test))]
fn here() -> (playplan::Place, playplan::Look) {
    let tmux = std::env::var_os("TMUX").is_some_and(|v| !v.is_empty())
        && std::env::var_os("TMUX_PANE").is_some_and(|v| !v.is_empty());
    let place = playplan::place(crate::openurl::session_ok(), tmux);
    (
        place,
        playplan::look(place, crate::zebra::started_on_the_console()),
    )
}

#[cfg(not(test))]
fn start(url: &str, live: bool, said: &Sender<String>) -> Went {
    use std::process::{Command, Stdio};
    let (place, look) = here();
    let went = match place {
        playplan::Place::Window => Went::Window,
        playplan::Place::Pane => Went::Pane,
        playplan::Place::Screen => Went::Screen,
    };
    if let Ok(mut s) = STARTED.lock() {
        s.retain(|(_, at)| at.elapsed() < SETTLE);
        if s.iter().any(|(u, _)| u == url) {
            return went;
        }
        s.push((url.to_string(), Instant::now()));
    }
    let args = playplan::mpv_args(look, url, live);
    match place {
        playplan::Place::Pane => {
            let (cols, rows) = crossterm::terminal::size().unwrap_or((80, 24));
            let cmd = playplan::pane_cmd(args.clone(), tr("input.watch_failed"));
            if crate::emote::tmuxpass::split(cols, rows, &cmd) {
                return Went::Pane;
            }
            // tmux gave no pane (no room, no answer): the video has the screen instead
            queue_screen(args);
            Went::Screen
        }
        playplan::Place::Screen => {
            queue_screen(args);
            Went::Screen
        }
        playplan::Place::Window => {
            let mut cmd = Command::new("mpv");
            cmd.args(&args)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            // its own process group: mpv is never the terminal's foreground program
            #[cfg(unix)]
            std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
            let Ok(mut child) = cmd.spawn() else {
                return Went::No;
            };
            let (url, said) = (url.to_string(), said.clone());
            std::thread::spawn(move || {
                // 1: mpv failed, 2: it couldn't play the link. a quit or a closed window is 0
                let failed = child.wait().is_ok_and(|s| matches!(s.code(), Some(1 | 2)));
                if let Ok(mut s) = STARTED.lock() {
                    s.retain(|(u, _)| *u != url);
                }
                if failed {
                    let line = match crate::openurl::open(&url, &said) {
                        Ok(()) => tr("input.status_play_fallback").to_string(),
                        Err(e) => e,
                    };
                    let _ = said.send(line);
                }
            });
            Went::Window
        }
    }
}

#[cfg(not(test))]
fn queue_screen(args: Vec<String>) {
    if let Ok(mut s) = SCREEN.lock() {
        *s = Some(args);
    }
}

#[cfg(test)]
pub(crate) fn run_screen_job(_mouse: bool, _said: &Sender<String>) -> bool {
    false
}

/// the main loop's turn for a video that has the whole screen: the chat steps aside, mpv runs on the
/// terminal until it ends, the chat comes back (the caller redraws everything). `false` = none waiting.
/// what went wrong is said in the status line, the one place left once the chat is back.
#[cfg(not(test))]
pub(crate) fn run_screen_job(mouse: bool, said: &Sender<String>) -> bool {
    let Some(args) = SCREEN.lock().ok().and_then(|mut s| s.take()) else {
        return false;
    };
    let mut cmd = std::process::Command::new("mpv");
    cmd.args(&args);
    let ok = crate::suspend::run_foreground(mouse, cmd)
        .is_some_and(|s| !matches!(s.code(), Some(1..=3)));
    if !ok {
        let _ = said.send(tr("input.watch_failed").to_string());
    }
    true
}

/// a program of that name on PATH, looked up each time: installing mpv works without a restart.
#[cfg(not(test))]
fn which(bin: &str) -> bool {
    let Some(path) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path).any(|d| {
        let p = d.join(bin);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            p.metadata()
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        }
        #[cfg(not(unix))]
        {
            p.with_extension("exe").is_file()
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn videos_clips_vods_and_files_play_pages_do_not() {
        for u in [
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
            "https://youtu.be/dQw4w9WgXcQ?t=5",
            "https://m.youtube.com/shorts/dQw4w9WgXcQ",
            "https://clips.twitch.tv/SomeClipSlug",
            "https://www.twitch.tv/videos/123456",
            "https://twitch.tv/xqc/clip/SomeClipSlug",
            "https://cdn.example/a.MP4?x=1",
        ] {
            assert!(playable(u), "{u}");
        }
        for u in [
            "https://www.twitch.tv/xqc",
            "https://www.youtube.com/@someone",
            "https://www.youtube.com/watch?v=short",
            "https://example.com/watch?v=dQw4w9WgXcQ",
            "https://example.com/a.mp4.html",
        ] {
            assert!(!playable(u), "{u}");
        }
    }

    #[test]
    fn mpv_takes_only_https_and_a_page_needs_yt_dlp_too() {
        let yt = "https://youtu.be/dQw4w9WgXcQ";
        assert!(plays(yt, true, true));
        assert!(!plays(yt, true, false), "a page needs yt-dlp");
        assert!(!plays(yt, false, true), "no mpv, the browser");
        assert!(
            !plays("http://youtu.be/dQw4w9WgXcQ", true, true),
            "plain http stays in the browser"
        );
        assert!(
            plays("https://cdn.example/a.webm", true, false),
            "a file needs only mpv"
        );
        assert!(!plays("https://example.com/", true, true));
    }
}
