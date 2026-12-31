//! the winget manifests packaging/winget.sh writes are byte for byte the three files winget accepted (a copy lives in
//! tests/fixtures/winget): MinimumOSVersion 10.0.10240.0 and a PrivacyUrl, the two things a moderator asked for. the
//! script's offline `render` step is used, so nothing is downloaded. and `pr` never closes a pull request. they sit
//! above the crate like the packaging itself: only read in the workspace
use std::fs;
use std::path::Path;
use std::process::Command;

const TAG: &str = "v0.20.28";
const DAY: &str = "2026-12-30";
const SHA: &str = "4483B2A6A24773CFC2ADF46529DD20C5F39FF4FB0271D089DDD5BCC10D7FABF5";
const FILES: [&str; 3] = [
    "HeatSync.TUI.yaml",
    "HeatSync.TUI.installer.yaml",
    "HeatSync.TUI.locale.en-US.yaml",
];

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

#[test]
fn rendered_manifests_match_the_ones_winget_accepted() {
    let out = std::env::temp_dir().join(format!("hst-winget-{}", std::process::id()));
    let run = Command::new("sh")
        .current_dir(root().join(".."))
        .args(["packaging/winget.sh", "render", TAG, DAY, SHA])
        .arg(&out)
        .output()
        .unwrap();
    assert!(
        run.status.success(),
        "render failed: {}",
        String::from_utf8_lossy(&run.stderr)
    );
    let mut bad = vec![];
    for f in FILES {
        let want = fs::read(root().join("tests/fixtures/winget").join(f))
            .unwrap_or_else(|e| panic!("fixture {f}: {e}"));
        let got = fs::read(out.join(f)).unwrap_or_else(|e| panic!("rendered {f}: {e}"));
        if want != got {
            // which side has carriage returns: a windows checkout that turned the fixture into crlf shows here
            let cr = |b: &[u8]| b.contains(&b'\r');
            bad.push(format!(
                "{f} (fixture has cr: {}, rendered has cr: {})",
                cr(&want),
                cr(&got)
            ));
        }
    }
    let mut names: Vec<_> = fs::read_dir(&out)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().into_string().unwrap())
        .collect();
    names.sort();
    let _ = fs::remove_dir_all(&out);
    assert!(
        bad.is_empty(),
        "differs from tests/fixtures/winget: {bad:?}"
    );
    let mut want: Vec<_> = FILES.iter().map(|f| f.to_string()).collect();
    want.sort();
    assert_eq!(names, want, "exactly the three manifests");
}

#[test]
fn the_script_never_closes_a_pull_request() {
    let script = fs::read_to_string(root().join("../packaging/winget.sh")).unwrap();
    for line in script.lines().filter(|l| !l.trim_start().starts_with('#')) {
        assert!(
            !line.contains("pr close") && !line.contains("--state closed"),
            "closes a pull request: {line}"
        );
    }
}
