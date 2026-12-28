# contributing

heatsync-tui is live multichat in the terminal: twitch, kick and youtube, real emotes, vim keys. this repo is a cargo workspace: `core` (protocol, heat, emotes, editing, vi keys) and `tui` (the terminal app). the desktop client is [heatsync-chat](https://github.com/mellen9999/heatsync-chat).

## build and test

needs a current stable rust.

```sh
cargo build --release
cargo test --workspace
cargo fmt
cargo clippy --workspace -- -D warnings
```

`git config core.hooksPath .githooks` turns on the checks. every commit that touches rust: `cargo fmt --check`. every push: `cargo fmt --check`, clippy and the full test run, once; a push that changes only `.github/`, `LICENSE` or `CHANGELOG.md` skips them.

run it: `cargo run --release -p heatsync-tui -- streamer_one` · the offline demo: `-- --mock` (`-- --mock scene` adds the test tabs: every kind of row the terminal draws)

a picture of the real app, headless (needs `dwl foot grim libwebp wlr-randr`; nothing shows on your screen, no login of yours is read): `scripts/shot.sh out.webp --wait 25 -- streamer_one+kick:streamer_one`
`--size WxH`, `--crop` (terminal only), `--frames N` (N pictures in a row, written as one looping animated webp, needs `img2webp`), `--keys jjj` (type keys first, needs wtype), `--home DIR` (a prepared config) are optional; everything it starts is stopped on exit


ci runs `cargo fmt --check`, the clippy and test lines above on linux for every push and every pull request, a draft included, in about two minutes. the wide checks run once a night (`nightly`): windows, macos, the tests in nine fake terminals, the tests as the crates.io tarball runs them, and the advisory audit. a red night says what changed since the last green one and whose fault it is, and bisects a real break to its commit. to check a branch that touches `cfg(windows)`, `cfg(macos)`, terminal-reading tests or `Cargo.*` before it lands: `gh workflow run nightly --ref <branch>`, then `gh run watch $(gh run list -w nightly -b main -L 1 --json databaseId --jq '.[0].databaseId') --exit-status`.

## commits and pull requests

- conventional commits, lowercase, small and atomic: `fix(streamrow): went-live verb wears yellow`
- one change per pull request. a behaviour change comes with a test
- before you open it, run `cargo fmt`, then clippy and the tests for the crate you changed only: `-p heatsync-core` for `core/`, `-p heatsync-tui` for `tui/`, in place of `--workspace`. the whole workspace on three systems is ci's job, not your machine's
- open it as a draft (`gh pr create --draft`): ci runs on every push to it. mark it ready when ci is green
- chat text is untrusted: strip it with `core/src/sanitize.rs` before it reaches the terminal

## releasing (maintainer)

the push gate is linux only, so **a release needs more than a green push**: rust checked on linux alone misses mac and windows, and the windows, mac, any-terminal and packaged checks run in the nightly. `sh scripts/release-gate.sh` (step 2) refuses to go on until main's ci and a nightly run are both green on the commit being released; `release.yml` checks the same on the tag and builds nothing before it passes.

1. bump `version` in `core/Cargo.toml` and `tui/Cargo.toml`, and the `heatsync-core` version beside the path in `tui/Cargo.toml`. add a `## x.y.z - date` section to `CHANGELOG.md`, run `cargo build --release` so `Cargo.lock` follows, commit
2. push that commit to main, wait for ci, then `gh workflow run nightly --ref main` and `gh run watch $(gh run list -w nightly -b main -L 1 --json databaseId --jq '.[0].databaseId') --exit-status` (about 10 minutes, up to 25 if github is slow giving out macs). `sh scripts/release-gate.sh` must print `release gate passed`; if it does not, it says exactly what to run. no green nightly on the commit = no `cargo publish`, no tag. then `sh scripts/audit.sh` (no crate in the lock has a known vulnerability), `sh scripts/packaged-test.sh`, `sh scripts/test-any-terminal.sh`, then `cargo publish -p heatsync-core -p heatsync-tui` (core goes first). the first script runs the tests from the crate as it will be published, where nothing beside the crate exists; the second runs them told they are on the linux console, in kitty, wezterm, iterm2 and more, since a test must not read the terminal it is run from; a published version cannot be changed, and the arch package builds from it (its own check only starts the built program: `packaging/aur/PKGBUILD`)
3. `git tag vX.Y.Z && git push origin main vX.Y.Z`: the release workflow builds the linux, arm64 and windows binaries, packs the linux ones into a `.deb`, `.rpm` and `.apk` (`packaging/pkg.sh`, nfpm pinned by checksum), and publishes the github release with its `SHA256SUMS`. the tag has to match `tui/Cargo.toml`. once it is out, `sh packaging/sign.sh` signs that `SHA256SUMS` with the release key and adds `SHA256SUMS.sig` to the release: `heatsync-tui update` installs nothing from a release without it
4. `sh packaging/aur.sh`, read and commit its diff, then `sh packaging/aur.sh push`
5. `sh packaging/taps.sh`, read the homebrew and scoop diffs, then `sh packaging/taps.sh push`. each tap's CI installs what was pushed: `gh run list -R mellen9999/homebrew-heatsync` (and `scoop-heatsync`) should go green
6. `sh packaging/winget.sh`, read and commit its diff, then `sh packaging/winget.sh pr`. it closes your older winget pull request still waiting, so a moderator never ships an old exe

## licence

MIT. by contributing you agree your work is released under the repo's [LICENSE](LICENSE).

## security

found a vulnerability? don't open a public issue. see [SECURITY.md](SECURITY.md).
