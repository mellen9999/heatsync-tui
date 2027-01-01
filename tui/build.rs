//! stamps the commit the binary was built from into `HS_BUILD_SHA` (short, 9 chars), so a test build can say
//! which commit it is. a build with no git around it (a crates.io tarball) stamps nothing, and says nothing.

use std::process::Command;

fn git(args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).output().ok()?;
    let text = String::from_utf8(out.stdout).ok()?;
    out.status.success().then(|| text.trim().to_string())
}

fn main() {
    println!("cargo:rerun-if-env-changed=HS_BUILD_SHA");
    // the branch's log moves on every commit and every checkout, in a worktree too
    if let Some(log) = git(&["rev-parse", "--git-path", "logs/HEAD"]) {
        println!("cargo:rerun-if-changed={log}");
    }
    let sha = std::env::var("HS_BUILD_SHA")
        .ok()
        .filter(|s| !s.is_empty())
        .or_else(|| git(&["rev-parse", "--short=9", "HEAD"]))
        .filter(|s| s.bytes().all(|b| b.is_ascii_hexdigit()));
    if let Some(sha) = sha {
        println!("cargo:rustc-env=HS_BUILD_SHA={sha}");
    }
}
