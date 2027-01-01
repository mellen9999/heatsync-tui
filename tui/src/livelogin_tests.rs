use super::*;
use crate::grant::{FileStore, Store};
use heatsync_core::Platform;

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("hs-live-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn tracker(d: &Path) -> Tracker {
    Tracker::new(d.join("token"), d.join("session"), Default::default())
}

/// two looks: the first sees the file move, the second finds it still, and takes it.
fn looks(t: &mut Tracker) -> Vec<Change> {
    let mut all = t.look();
    all.extend(t.look());
    all
}

fn amy(access: &str) -> Held {
    Held {
        user: "amy".into(),
        access: access.into(),
        refresh: Some(format!("{access}-r")),
        expires: "2030-01-01T00:00:00.000Z".into(),
        base: String::new(),
    }
}

/// a login the way `login twitch` keeps it.
fn log_in(d: &Path, p: Platform, h: &Held) {
    FileStore(d.join("token")).save(p, h).unwrap();
}

const END: &str = "2030-01-01T00:00:00.000Z";

fn session(token: &str) -> Session {
    Session::new(token.into(), hsauth::DEFAULT_BASE.into(), END.into())
}

/// the session file's text for `token`.
fn text(token: &str) -> String {
    format!(
        "token={token}\nbase={}\nexpires_at={END}\n",
        hsauth::DEFAULT_BASE
    )
}

fn put_session(d: &Path, text: &str, mode: u32) {
    let p = d.join("session");
    std::fs::write(&p, text).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(mode)).unwrap();
    }
    let _ = mode;
}

#[test]
fn a_new_login_is_taken_after_the_file_holds_still() {
    let d = dir("new");
    let mut t = tracker(&d);
    assert!(looks(&mut t).is_empty(), "no file, no change");
    log_in(&d, Platform::Twitch, &amy("A1"));
    assert!(t.look().is_empty(), "a file that just moved is waited on");
    assert_eq!(t.look(), vec![Change::Twitch(amy("A1"))]);
    assert!(looks(&mut t).is_empty(), "taken once");
    // the other platform is its own
    let kick = Held {
        user: String::new(),
        ..amy("K1")
    };
    log_in(&d, Platform::Kick, &kick);
    assert_eq!(looks(&mut t), vec![Change::Kick(kick)]);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_file_that_is_the_same_reloads_nothing() {
    let d = dir("same");
    log_in(&d, Platform::Twitch, &amy("A1"));
    let mut t = tracker(&d);
    assert!(
        looks(&mut t).is_empty(),
        "what the app started with is not news"
    );
    // written again with the same words (a new file, a new time): still the login in hand
    log_in(&d, Platform::Twitch, &amy("A1"));
    std::thread::sleep(Duration::from_millis(20));
    log_in(&d, Platform::Twitch, &amy("A1"));
    assert!(looks(&mut t).is_empty());
    assert!(looks(&mut t).is_empty());
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_file_still_being_written_is_not_taken_until_it_stops() {
    let d = dir("moving");
    let mut t = tracker(&d);
    let p = d.join("token");
    std::fs::write(&p, "twitch_user=amy\ntwitch_oauth=A").unwrap();
    assert!(t.look().is_empty());
    // it grew between looks: this look sees it move again
    std::fs::write(&p, "twitch_user=amy\ntwitch_oauth=A1\n").unwrap();
    assert!(t.look().is_empty(), "moved again, so not yet");
    assert_eq!(
        t.look(),
        vec![Change::Twitch(Held {
            refresh: None,
            expires: String::new(),
            ..amy("A1")
        })]
    );
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_corrupt_or_cut_file_changes_nothing_and_the_login_stays() {
    let d = dir("corrupt");
    log_in(&d, Platform::Twitch, &amy("A1"));
    let mut t = tracker(&d);
    let p = d.join("token");
    // a token that is two words, a name with no token, nothing at all, only a comment
    for (text, said) in [
        ("twitch_user=amy\ntwitch_oauth=A2 and more\n", true),
        ("twitch_user=amy\n", false),
        ("", false),
        ("# nothing here\n", false),
        ("twitch_user=amy\ntwitch_oauth=A\u{1}\n", true),
    ] {
        std::fs::write(&p, text).unwrap();
        let got = looks(&mut t);
        assert_eq!(
            got,
            if said {
                vec![Change::Unreadable("token")]
            } else {
                vec![]
            },
            "{text:?}"
        );
    }
    // and the real login is still the one in hand: the same file again is no news
    log_in(&d, Platform::Twitch, &amy("A1"));
    assert!(looks(&mut t).is_empty());
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_file_that_is_gone_signs_nobody_out() {
    let d = dir("gone");
    log_in(&d, Platform::Twitch, &amy("A1"));
    put_session(&d, &text("T1"), 0o600);
    let mut t = tracker(&d);
    std::fs::remove_file(d.join("token")).unwrap();
    std::fs::remove_file(d.join("session")).unwrap();
    assert!(looks(&mut t).is_empty());
    // a logout in the other terminal (the key is cut out of the file) is not this app's to follow
    log_in(&d, Platform::Twitch, &amy("A1"));
    assert!(
        looks(&mut t).is_empty(),
        "the same login coming back is no news"
    );
    crate::tokens::update_at(
        &d.join("token"),
        &[("twitch_user", None), ("twitch_oauth", None)],
    )
    .unwrap();
    assert!(looks(&mut t).is_empty());
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn the_environment_still_wins_over_the_file() {
    let d = dir("env");
    let env = [None, Some("ENVTOK".to_string()), None, None];
    let mut t = Tracker::new(d.join("token"), d.join("session"), env);
    log_in(&d, Platform::Twitch, &amy("A1"));
    // the environment's token is what runs: the file's other token is not put over it
    assert_eq!(
        looks(&mut t),
        vec![Change::Twitch(Held {
            user: "amy".into(),
            access: "ENVTOK".into(),
            refresh: None,
            expires: String::new(),
            base: String::new(),
        })]
    );
    assert!(looks(&mut t).is_empty());
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_new_heatsync_login_is_taken_and_a_bad_one_is_said_once() {
    let d = dir("session");
    put_session(&d, &text("T1"), 0o600);
    let mut t = tracker(&d);
    assert!(looks(&mut t).is_empty());
    put_session(&d, &text("T2"), 0o600);
    assert_eq!(looks(&mut t), vec![Change::Heatsync(session("T2"))]);
    assert!(looks(&mut t).is_empty());
    // no token, or a file anyone can read: not used, said once, and the login stays
    put_session(&d, "base=nowhere\n", 0o600);
    assert_eq!(looks(&mut t), vec![Change::Unreadable("session")]);
    assert!(looks(&mut t).is_empty(), "once");
    #[cfg(unix)]
    {
        put_session(&d, &text("T3"), 0o644);
        assert_eq!(looks(&mut t), vec![Change::Unreadable("session")]);
    }
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_login_written_by_the_login_command_is_seen_through_its_rename() {
    // `login` keeps the file through a temp file and a rename (tokens.rs): the inode moves, and a file
    // whose size and second came out the same is still seen
    let d = dir("rename");
    log_in(&d, Platform::Twitch, &amy("A1"));
    let mut t = tracker(&d);
    log_in(&d, Platform::Twitch, &amy("A2"));
    assert_eq!(looks(&mut t), vec![Change::Twitch(amy("A2"))]);
    let _ = std::fs::remove_dir_all(&d);
}

fn stamp(p: &Path, at: SystemTime) {
    let f = std::fs::OpenOptions::new().write(true).open(p).unwrap();
    f.set_modified(at).unwrap();
}

#[test]
fn a_rewrite_of_the_same_size_in_the_same_clock_tick_is_still_seen() {
    // a coarse clock (windows stamps files to the system tick, fat to two seconds) gives two writes one time,
    // and a rename there keeps no inode to tell them by: size and time come out the same
    let d = dir("tick");
    put_session(&d, &text("T1"), 0o600);
    let at = SystemTime::now();
    stamp(&d.join("session"), at);
    let mut t = tracker(&d);
    put_session(&d, &text("T2"), 0o600);
    stamp(&d.join("session"), at);
    assert_eq!(looks(&mut t), vec![Change::Heatsync(session("T2"))]);
    assert!(looks(&mut t).is_empty());
    // the same for the token file
    log_in(&d, Platform::Twitch, &amy("A1"));
    let at = SystemTime::now();
    stamp(&d.join("token"), at);
    let mut t = tracker(&d);
    log_in(&d, Platform::Twitch, &amy("A2"));
    stamp(&d.join("token"), at);
    assert_eq!(looks(&mut t), vec![Change::Twitch(amy("A2"))]);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_file_is_read_again_only_while_it_is_fresh() {
    let d = dir("fresh");
    put_session(&d, &text("T1"), 0o600);
    let mut fresh = Eye::new(d.join("session"));
    assert!(
        fresh.settled() && fresh.settled(),
        "a moment old: looked at again"
    );
    stamp(
        &d.join("session"),
        SystemTime::now() - Duration::from_secs(3600),
    );
    assert!(!fresh.settled(), "a moved print waits a look");
    assert!(
        fresh.settled(),
        "the look that sees it aged is the last read"
    );
    assert!(
        !fresh.settled() && !fresh.settled(),
        "an old file is only stat'ed"
    );
    let _ = std::fs::remove_dir_all(&d);
}
