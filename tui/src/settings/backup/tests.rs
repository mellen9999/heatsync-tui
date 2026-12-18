use super::*;
use crate::special::tests::app;
use std::sync::mpsc::channel;
use std::time::Instant;

fn site(settings: Value) -> String {
    json!({"kind": KIND, "version": 1, "surface": "site", "settings": settings}).to_string()
}

fn ext(ui: Value) -> String {
    json!({"kind": KIND, "version": 1, "sync": {"ui_settings": ui}}).to_string()
}

#[test]
fn the_sites_file_is_read_by_site_names_and_a_value_that_does_not_fit_is_skipped_and_counted() {
    let p = read(&site(json!({
        "chatTimestamps": false,
        "timestampFormat": "12h",
        "alternatingLines": "yes",
        "muteWords": ["x"],
    })))
    .unwrap();
    assert_eq!(p.set, [("timestamps", "off"), ("timestamp_format", "12h")]);
    assert_eq!((p.left, p.invalid), (1, 1));
}

#[test]
fn the_extensions_file_is_read_by_its_names_and_one_bad_value_refuses_the_whole_file() {
    let p = read(&ext(
        json!({"zebra": true, "hideBots": false, "hermesEvents": {}}),
    ))
    .unwrap();
    assert_eq!(p.set, [("zebra", "on"), ("hide_bots", "off")]);
    assert_eq!(p.left, 1);
    assert_eq!(
        read(&ext(json!({"zebra": true, "timestampFormat": "seconds"}))),
        Err(Refused::Value("timestampFormat"))
    );
}

#[test]
fn what_is_not_a_settings_file_is_refused_in_its_own_words() {
    assert_eq!(read("not json"), Err(Refused::NotBackup));
    assert_eq!(
        read("{\"kind\":\"other\",\"version\":1}"),
        Err(Refused::NotBackup)
    );
    assert_eq!(
        read("{\"kind\":\"heatsync-settings\",\"version\":2}"),
        Err(Refused::Version("2".into()))
    );
    assert_eq!(
        read("{\"kind\":\"heatsync-settings\",\"version\":1}"),
        Err(Refused::NoRows)
    );
    assert_eq!(
        read(&site(json!({"somethingElse": 1}))),
        Err(Refused::NoRows)
    );
}

/// type `/importsettings`, then take what the reading thread found, as the screen's next tick does.
fn import(a: &mut App, arg: Option<String>) {
    run(a, Backup::Import(arg));
    if let Ok(crate::social::Msg::Imported(found)) = a
        .special
        .social_rx
        .recv_timeout(std::time::Duration::from_secs(5))
    {
        imported(a, found);
    }
}

fn live(a: &mut App) {
    let (_tx, rx) = channel();
    a.feed = Feed::Live {
        rx,
        start: Instant::now(),
        connected: true,
    };
}

#[test]
fn importing_a_file_sets_the_rows_says_the_counts_and_leaves_the_rest() {
    let dir = crate::config::own_test_dir();
    let f = dir.join("in.json");
    std::fs::write(
        &f,
        site(json!({"chatTimestamps": false, "alternatingLines": true, "hideBots": true, "x": 1})),
    )
    .unwrap();
    let mut a = app();
    live(&mut a);
    let before = (a.stamps, a.zebra, a.filters.bots);
    import(&mut a, Some(f.to_string_lossy().into()));
    assert!(!a.stamps);
    assert!(a.zebra);
    assert!(a.filters.bots);
    let changed = [before.0, !before.1, !before.2]
        .iter()
        .filter(|c| **c)
        .count();
    assert_eq!(
        a.status.as_deref(),
        Some(format!("took 3 settings, {changed} changed, 1 left out").as_str())
    );
    // a refused file changes nothing and says why
    std::fs::write(&f, ext(json!({"hideBots": false, "zebra": 3}))).unwrap();
    import(&mut a, Some(f.to_string_lossy().into()));
    assert_eq!(
        a.status.as_deref(),
        Some("zebra has a value this app does not take — nothing imported")
    );
    assert!(a.filters.bots, "nothing of a refused file is taken");
    // no file, a folder, a file that is not one of ours
    import(&mut a, Some(dir.to_string_lossy().into()));
    assert_eq!(a.status.as_deref(), Some(tr("backup.no_file")));
    std::fs::write(&f, "{}").unwrap();
    import(&mut a, Some(f.to_string_lossy().into()));
    assert_eq!(a.status.as_deref(), Some(tr("backup.not_backup")));
}

#[test]
fn a_chatterino_file_brings_its_rules_once() {
    let dir = crate::config::own_test_dir();
    let f = dir.join("chatterino-settings");
    let chatterino = json!({"highlighting": {"highlights2": [
        {"id": "a", "type": "message", "pattern": "examplestreamer", "backgroundColor": "#7fff0000"},
        {"id": "yourusername", "type": "yourusername", "enabled": true},
    ]}, "ignore": {"phrases": [
        {"pattern": "examplespam", "isBlock": true},
        {"pattern": "x", "isBlock": false, "replaceWith": "*"},
    ]}});
    std::fs::write(&f, chatterino.to_string()).unwrap();
    let mut a = app();
    let had = a.rules.len();
    import(&mut a, Some(f.to_string_lossy().into()));
    assert_eq!(
        a.status.as_deref(),
        Some("chatterino: 2 rules added, 0 already there, 1 left out")
    );
    assert_eq!(a.rules.len(), had + 2);
    assert!(a.people.rules_text().contains("examplespam"), "saved");
    import(&mut a, Some(f.to_string_lossy().into()));
    assert_eq!(
        a.status.as_deref(),
        Some("chatterino: 0 rules added, 2 already there, 1 left out")
    );
    assert_eq!(a.rules.len(), had + 2);
}

#[test]
fn the_default_file_is_the_one_in_the_config_folder_and_a_big_one_is_not_read() {
    let dir = crate::config::own_test_dir();
    let mut a = app();
    import(&mut a, None);
    assert_eq!(a.status.as_deref(), Some(tr("backup.no_file")));
    std::fs::write(dir.join(FILE), site(json!({"hideCommands": true}))).unwrap();
    import(&mut a, None);
    assert!(a.filters.cmds);
    let big = std::fs::File::create(dir.join(FILE)).unwrap();
    big.set_len(MAX_BYTES + 1).unwrap();
    import(&mut a, None);
    assert_eq!(a.status.as_deref(), Some(tr("backup.too_big")));
}

#[test]
fn an_export_is_read_back_by_both_shapes_and_changes_nothing_and_the_demo_writes_none() {
    let dir = crate::config::own_test_dir();
    let mut a = app();
    run(&mut a, Backup::Export);
    assert_eq!(a.status.as_deref(), Some(tr("backup.demo")));
    assert!(!dir.join(FILE).exists());
    live(&mut a);
    run(&mut a, Backup::Export);
    assert_eq!(a.status.as_deref(), Some(tr("backup.exported")));
    let text = std::fs::read_to_string(dir.join(FILE)).unwrap();
    let v: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(v["kind"], KIND);
    assert_eq!(v["settings"].as_object().unwrap().len(), NAMES.len());
    assert_eq!(
        v["sync"]["ui_settings"].as_object().unwrap().len(),
        NAMES.len()
    );
    // read as the site's (it prefers `settings`) and as the extension's (only `sync`)
    let from_site = read(&text).unwrap();
    let mut only_ext = v.clone();
    only_ext.as_object_mut().unwrap().remove("settings");
    let from_ext = read(&only_ext.to_string()).unwrap();
    assert_eq!(from_site, from_ext);
    import(&mut a, None);
    assert_eq!(
        a.status.as_deref(),
        Some("took 12 settings, 0 changed, 0 left out")
    );
}

#[test]
fn an_import_reads_off_the_screens_thread_and_the_demo_says_nothing_was_saved() {
    let dir = crate::config::own_test_dir();
    let f = dir.join("in.json");
    std::fs::write(&f, site(json!({"hideCommands": true}))).unwrap();
    let mut a = app();
    run(&mut a, Backup::Import(Some(f.to_string_lossy().into())));
    // the call has returned and nothing of the file is taken yet: the read is someone else's
    assert_eq!(a.status, None);
    assert!(!a.filters.cmds);
    if let Ok(crate::social::Msg::Imported(found)) = a
        .special
        .social_rx
        .recv_timeout(std::time::Duration::from_secs(5))
    {
        imported(&mut a, found);
    }
    assert!(a.filters.cmds, "applied for this run");
    assert_eq!(
        a.status.as_deref(),
        Some("took 1 settings, 1 changed, 0 left out — nothing saved in the demo")
    );
    live(&mut a);
    import(&mut a, Some(f.to_string_lossy().into()));
    assert_eq!(
        a.status.as_deref(),
        Some("took 1 settings, 0 changed, 0 left out")
    );
}

#[test]
fn a_pipe_is_never_opened_and_one_byte_over_the_cap_is_refused() {
    let dir = crate::config::own_test_dir();
    let fifo = dir.join("pipe.json");
    assert!(std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .unwrap()
        .success());
    assert_eq!(slurp(&fifo), Err("backup.no_file"));
    let big = dir.join("big.json");
    std::fs::File::create(&big)
        .unwrap()
        .set_len(MAX_BYTES + 1)
        .unwrap();
    assert_eq!(slurp(&big), Err("backup.too_big"));
    std::fs::write(&big, site(json!({"hideBots": true}))).unwrap();
    assert!(slurp(&big).is_ok());
}
