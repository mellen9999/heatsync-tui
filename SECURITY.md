# security

## reporting a vulnerability

email **mellen@heatsync.org** with:

- a clear description of the issue
- steps to reproduce
- potential impact
- your preferred contact for follow-up

please don't open a public GitHub issue for security bugs. we'll acknowledge within 48 hours and aim to ship a fix within 7 days for critical issues.

## supported versions

the latest release.

## worth reporting

- a token in `~/.config/heatsync` (mode 0600) printed, logged, readable by other users, or sent anywhere it doesn't belong (heatsync's to heatsync.org, a platform's to that platform and, to renew or end it, heatsync.org). plain http is only allowed to loopback
- chat text that gets past the sanitiser and reaches your terminal as an escape sequence (retitle, clipboard write, anything else)
- a chat line, server frame or image that crashes or hangs the app
- a login or pairing flow that grants more than the boxes you ticked

## scope

with a heatsync account the terminal holds only a heatsync token (scoped to this client, revocable, expiring): heatsync.org holds the twitch and kick ones. after `heatsync-tui login twitch` or `login kick` (no account) that platform's own token is kept on this machine (`~/.config/heatsync/token`, mode 0600) and lines go straight to the platform; heatsync.org only helps sign in, renews it and ends a kick one. chat text is untrusted, so every control byte is stripped before it is drawn (`core/src/sanitize.rs`).
