//! where a video plays, and what mpv is told for that place. pure: nothing here starts anything.
//!
//! four places, measured on the same clips (the numbers are in the commit that added this):
//! - a desktop (any terminal, tmux or not): a window of its own, as before. real video, the gpu draws it.
//! - tmux with no desktop (the linux console, ssh): a pane split off the chat, the picture drawn as text
//!   (half blocks, 256 colours): the chat stays on screen, tmux repaints the pane.
//! - no desktop and no tmux, on the console itself: the whole screen. the app steps aside, mpv draws on
//!   the display directly, and the chat comes back when it ends.
//! - no desktop and no tmux, anywhere else (ssh): the whole screen too, drawn as text.

/// where the video goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Place {
    /// a window of its own.
    Window,
    /// a pane beside or under the chat, inside tmux.
    Pane,
    /// the whole screen; the chat steps aside until it ends.
    Screen,
}

/// how the picture is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Look {
    /// a window.
    Window,
    /// text: two dots to a cell, in the colours the terminal has.
    Blocks,
    /// straight to the display (linux console only), text if that cannot be opened.
    Display,
}

/// a desktop wins (a real window beats any text picture); with none, tmux gives the chat a second pane to
/// share; with neither the video has the whole screen.
pub(crate) fn place(display: bool, tmux: bool) -> Place {
    if display {
        Place::Window
    } else if tmux {
        Place::Pane
    } else {
        Place::Screen
    }
}

/// the look for a place. only the console has a display to draw on without a desktop.
pub(crate) fn look(place: Place, console: bool) -> Look {
    match place {
        Place::Window => Look::Window,
        Place::Screen if console => Look::Display,
        Place::Pane | Place::Screen => Look::Blocks,
    }
}

/// mpv's arguments: no config, no scripts, then the look's own, then the link after `--` so it is never
/// read as an option. `live` = a channel's stream (never a vod or a file): its quality is capped by the
/// look, because a text picture holds at most ~100 dots high and decoding more only heats the box.
pub(crate) fn mpv_args(look: Look, url: &str, live: bool) -> Vec<String> {
    let mut a: Vec<&str> = vec!["--no-config", "--load-scripts=no"];
    match look {
        Look::Window => {
            a.extend(["--force-window=immediate", "--no-terminal"]);
            if live {
                a.push("--ytdl-format=best[height<=720]/best");
            }
        }
        Look::Blocks => a.extend(BLOCKS),
        Look::Display => a.extend(DISPLAY),
    }
    a.extend(["--", url]);
    a.into_iter().map(String::from).collect()
}

/// text pictures, as measured in a tmux pane on the console (one clip, 80x24 and 160x48 panes): half
/// blocks in 256 colours cost a quarter less than 24-bit and tmux maps either to the console's 8 anyway;
/// 15 frames a second halves what tmux spends repainting (the biggest cost: at 160 columns it is three
/// quarters of the total); mpv's fast scaler, no loop filter and one decoder thread trim the rest; a
/// hardware decoder only added 40 MB. the stream is capped at 240p: a 720p60 source cost mpv eight times
/// the cpu and twice the memory of 360p for dots a text screen cannot show.
const BLOCKS: [&str; 8] = [
    "--really-quiet",
    "--vo=tct",
    "--vo-tct-256=yes",
    "--profile=sw-fast",
    "--vd-lavc-skiploopfilter=all",
    "--vd-lavc-threads=1",
    "--vf=fps=15",
    "--ytdl-format=best[height<=240]/worst",
];
/// the console's display (not measured: it would take the screen the tests run on): mpv's gpu output on
/// the display, its software display output next, text last. 480p is the stream: the software output
/// scales it to the screen at 12% of a core for 360p and 31% for 720p60 in a stand-in measurement.
const DISPLAY: [&str; 7] = [
    "--really-quiet",
    "--vo=gpu,drm,tct",
    "--gpu-context=drm",
    "--hwdec=auto-safe",
    "--vo-tct-256=yes",
    "--profile=sw-fast",
    "--ytdl-format=best[height<=480]/best",
];

/// the pane's command: mpv through a shell that says why when mpv could not play (exit 1, 2 or 3), for
/// a few seconds before the pane closes. the shell's script is fixed; the words and mpv and its
/// arguments are its own arguments, never part of the script.
pub(crate) fn pane_cmd(mpv: Vec<String>, failed: &str) -> Vec<String> {
    let mut c: Vec<String> = [
        "sh",
        "-c",
        r#"m=$1; shift; "$@"; case $? in 1|2|3) printf '%s\n' "$m"; sleep 8;; esac"#,
        "sh",
        failed,
        "mpv",
    ]
    .map(String::from)
    .to_vec();
    c.extend(mpv);
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    const URL: &str = "https://www.twitch.tv/xqc";

    fn has(a: &[String], w: &str) -> bool {
        a.iter().any(|x| x == w)
    }

    fn value<'a>(a: &'a [String], key: &str) -> Option<&'a str> {
        a.iter().find_map(|x| x.strip_prefix(key))
    }

    #[test]
    fn a_desktop_gets_a_window_tmux_without_one_gets_a_pane_and_a_bare_tty_the_screen() {
        // every one of the four places
        assert_eq!(place(true, false), Place::Window, "a terminal on a desktop");
        assert_eq!(place(true, true), Place::Window, "tmux on a desktop");
        assert_eq!(
            place(false, true),
            Place::Pane,
            "tmux on the console or ssh"
        );
        assert_eq!(place(false, false), Place::Screen, "a bare tty");
    }

    #[test]
    fn only_the_console_draws_on_the_display() {
        assert_eq!(look(Place::Window, false), Look::Window);
        assert_eq!(look(Place::Window, true), Look::Window);
        assert_eq!(look(Place::Pane, true), Look::Blocks, "tmux on the console");
        assert_eq!(look(Place::Pane, false), Look::Blocks);
        assert_eq!(look(Place::Screen, true), Look::Display, "a bare console");
        assert_eq!(look(Place::Screen, false), Look::Blocks, "a bare ssh login");
    }

    #[test]
    fn every_look_runs_no_config_no_scripts_and_ends_with_the_link_after_two_dashes() {
        for l in [Look::Window, Look::Blocks, Look::Display] {
            for live in [false, true] {
                let a = mpv_args(l, "--script=evil.lua", live);
                assert!(
                    has(&a, "--no-config") && has(&a, "--load-scripts=no"),
                    "{l:?}"
                );
                let n = a.len();
                assert_eq!(a[n - 2], "--", "{l:?}");
                assert_eq!(
                    a[n - 1],
                    "--script=evil.lua",
                    "{l:?}: the link is never an option"
                );
                assert_eq!(a.iter().filter(|x| *x == "--").count(), 1);
            }
        }
    }

    #[test]
    fn a_window_keeps_its_arguments_and_caps_only_a_live_stream() {
        let link = mpv_args(Look::Window, URL, false);
        assert!(has(&link, "--force-window=immediate") && has(&link, "--no-terminal"));
        assert_eq!(
            value(&link, "--ytdl-format="),
            None,
            "a vod plays at what mpv picks"
        );
        let live = mpv_args(Look::Window, URL, true);
        assert_eq!(
            value(&live, "--ytdl-format="),
            Some("best[height<=720]/best")
        );
        assert!(
            has(&live, "--no-terminal"),
            "a window has nothing to say to the terminal"
        );
    }

    #[test]
    fn a_text_picture_is_half_blocks_in_256_colours_and_a_small_stream() {
        for live in [false, true] {
            let a = mpv_args(Look::Blocks, URL, live);
            assert_eq!(value(&a, "--vo="), Some("tct"));
            assert!(
                has(&a, "--vo-tct-256=yes"),
                "256 colours: tmux and the console map them either way"
            );
            assert!(
                !has(&a, "--vo-tct-algo=plain"),
                "half blocks: twice the dots"
            );
            assert!(has(&a, "--really-quiet"), "no status line over the picture");
            assert!(!has(&a, "--no-terminal"), "q must reach mpv");
            // a text picture holds ~100 dots high: nothing above 240p is worth decoding
            assert_eq!(value(&a, "--ytdl-format="), Some("best[height<=240]/worst"));
        }
    }

    #[test]
    fn the_console_draws_on_the_display_and_falls_back_to_text() {
        let a = mpv_args(Look::Display, URL, true);
        let vo = value(&a, "--vo=").expect("a vo");
        let order: Vec<&str> = vo.split(',').collect();
        assert_eq!(
            order.last(),
            Some(&"tct"),
            "text when the display cannot be opened: {vo}"
        );
        assert!(order.len() > 1);
        assert!(has(&a, "--really-quiet"));
        assert!(!has(&a, "--no-terminal"), "q must reach mpv");
    }

    #[test]
    fn a_pane_runs_mpv_through_a_fixed_script_and_hands_it_words_and_arguments_as_arguments() {
        let c = pane_cmd(
            mpv_args(Look::Blocks, "https://x.test/a b;c", true),
            "it failed",
        );
        assert_eq!(c[..2], ["sh", "-c"]);
        // the script is the same whatever the words and the link are
        assert!(
            !c[2].contains("failed") && !c[2].contains("x.test"),
            "{}",
            c[2]
        );
        assert_eq!(c[3..6], ["sh", "it failed", "mpv"]);
        assert_eq!(c.last().map(String::as_str), Some("https://x.test/a b;c"));
        // exit 1, 2 and 3 say why; a quit (0) closes the pane at once
        assert!(c[2].contains("1|2|3") && c[2].contains("sleep"));
    }
}
