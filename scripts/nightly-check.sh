#!/bin/sh
# one named nightly check, as a command. nightly-trace.sh re-runs and bisects with it, so a red night is replayed with
# exactly what the night ran. the names are the job names in nightly.yml
#   sh scripts/nightly-check.sh windows|macos|any-terminal|packaged|audit
set -u
case "${1:-}" in
  # the windows and mac legs: lint then tests (a lint that only fails there is a cfg(windows) / cfg(macos) slip)
  windows | macos)
    cargo clippy --workspace --locked -- -D warnings && cargo test --workspace --locked
    ;;
  any-terminal) sh scripts/test-any-terminal.sh --workspace --locked ;;
  packaged) sh scripts/packaged-test.sh ;;
  audit) sh scripts/audit.sh ;;
  *)
    echo "nightly-check: unknown check '${1:-}' (windows, macos, any-terminal, packaged, audit)" >&2
    exit 2
    ;;
esac
