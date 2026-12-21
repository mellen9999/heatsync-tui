//! a video link plays in mpv when mpv is installed, as in the desktop app: a youtube video, a twitch clip
//! or vod, a video file. a page (youtube, twitch) needs yt-dlp too; a file only mpv. anything else, or
//! no mpv, goes to the browser. if mpv gives up (a vod gone, a page it can't read) the browser gets the
//! link after all, and the status line says so. mpv gets only https, one argument after `--`, never a
//! shell, and none of the person's mpv config or scripts. `/watch` plays a tab's live page the same
//! way on a desktop; on the linux console it plays inside the chat's screen instead (see emote/fbvideo.rs).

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

/// what mpv is started with: no config, no scripts, a window at once, nothing on this terminal, and the
/// link after `--` so it is never read as an option.
pub(crate) fn mpv_args(url: &str) -> [&str; 6] {
    [
        "--no-config",
        "--load-scripts=no",
        "--force-window=immediate",
        "--no-terminal",
        "--",
        url,
    ]
}

/// tests never find a player: every link goes the browser's way.
#[cfg(test)]
pub(crate) fn try_play(_url: &str, _said: &Sender<String>) -> bool {
    false
}

/// a link just played is not started again while its mpv runs or for a few seconds after: mpv and
/// yt-dlp take a moment, and every impatient key would start another player.
#[cfg(not(test))]
const SETTLE: Duration = Duration::from_secs(3);
#[cfg(not(test))]
static STARTED: Mutex<Vec<(String, Instant)>> = Mutex::new(Vec::new());

/// play `url` (already checked by [`crate::openurl::target`]) in mpv when it goes there. `false` is "not
/// a player's link here": the caller opens the browser. `said` gets the line to show if mpv gives up.
#[cfg(not(test))]
pub(crate) fn try_play(url: &str, said: &Sender<String>) -> bool {
    if !crate::openurl::session_ok()
        || !plays(url, which("mpv"), which("yt-dlp") || which("youtube-dl"))
    {
        return false;
    }
    window(url, said)
}

/// what `/watch` can do here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Went {
    /// mpv has a window of its own.
    Window,
    /// no desktop: a video needs one, and nothing is started.
    NoDesktop,
    /// mpv or yt-dlp is missing, or the page is not https.
    NoPlayer,
}

/// where `/watch` plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Place {
    /// in the chat's own screen, drawn to the console's framebuffer like an emote.
    Console,
    /// an mpv window on the desktop.
    Window,
    /// a text screen with neither: nothing plays.
    Nowhere,
}

/// the console wins over a desktop the environment names: a console that draws pictures is the screen in
/// front of the person (a tmux server's `DISPLAY` is the one it was started under, not this one).
pub(crate) fn place(console: bool, desktop: bool) -> Place {
    if console {
        Place::Console
    } else if desktop {
        Place::Window
    } else {
        Place::Nowhere
    }
}

/// is yt-dlp here, for a live page to be read (tests have none).
#[cfg(not(test))]
pub(crate) fn ytdl_here() -> bool {
    which("yt-dlp") || which("youtube-dl")
}

#[cfg(test)]
pub(crate) fn ytdl_here() -> bool {
    false
}

/// the answer for a live page: a desktop first (no mpv is looked for without one), then the players.
pub(crate) fn watch_gate(desktop: bool, https: bool, mpv: bool, ytdl: bool) -> Went {
    if !desktop {
        Went::NoDesktop
    } else if !https || !mpv || !ytdl {
        Went::NoPlayer
    } else {
        Went::Window
    }
}

/// tests have no desktop and no player: nothing is ever started.
#[cfg(test)]
pub(crate) fn watch(_url: &str, _said: &Sender<String>) -> Went {
    watch_gate(false, true, true, true)
}

/// play a channel's live page (made by the app, never typed) in an mpv window. a live page is a page,
/// so yt-dlp has to be here too.
#[cfg(not(test))]
pub(crate) fn watch(url: &str, said: &Sender<String>) -> Went {
    if !crate::openurl::session_ok() {
        return Went::NoDesktop;
    }
    let https = url::Url::parse(url).is_ok_and(|u| u.scheme() == "https");
    let ytdl = which("yt-dlp") || which("youtube-dl");
    let went = watch_gate(true, https, which("mpv"), ytdl);
    if went == Went::Window && !window(url, said) {
        return Went::NoPlayer;
    }
    went
}

/// start mpv in a window on `url`. `false` = it could not be started.
#[cfg(not(test))]
fn window(url: &str, said: &Sender<String>) -> bool {
    use std::process::{Command, Stdio};
    if let Ok(mut s) = STARTED.lock() {
        s.retain(|(_, at)| at.elapsed() < SETTLE);
        if s.iter().any(|(u, _)| u == url) {
            return true;
        }
        s.push((url.to_string(), Instant::now()));
    }
    let mut cmd = Command::new("mpv");
    cmd.args(mpv_args(url))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // its own process group: mpv is never the terminal's foreground program
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    let Ok(mut child) = cmd.spawn() else {
        return false;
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

    #[test]
    fn the_link_is_never_an_option_and_no_config_runs() {
        let a = mpv_args("--script=evil.lua");
        assert_eq!(a[4], "--");
        assert_eq!(a[5], "--script=evil.lua");
        assert!(a.contains(&"--no-config") && a.contains(&"--load-scripts=no"));
    }

    #[test]
    fn a_video_needs_a_desktop_and_without_one_nothing_is_started() {
        // no desktop: refused whatever else is installed
        for (https, mpv, ytdl) in [
            (true, true, true),
            (true, false, false),
            (false, true, true),
        ] {
            assert_eq!(watch_gate(false, https, mpv, ytdl), Went::NoDesktop);
        }
        assert_eq!(watch_gate(true, true, true, true), Went::Window);
        assert_eq!(
            watch_gate(true, true, false, true),
            Went::NoPlayer,
            "no mpv"
        );
        assert_eq!(
            watch_gate(true, true, true, false),
            Went::NoPlayer,
            "no yt-dlp"
        );
        assert_eq!(
            watch_gate(true, false, true, true),
            Went::NoPlayer,
            "plain http"
        );
    }
}
