# heatsync tui

![the offline demo: three rooms, one of them twitch, kick and youtube in a single tab, with emotes drawn as pictures](https://raw.githubusercontent.com/mellen9999/heatsync-tui/main/docs/hero.webp)

the offline demo, `heatsync-tui --mock` · [a short loop of it](https://raw.githubusercontent.com/mellen9999/heatsync-tui/main/docs/demo.webp)

live multichat in the terminal — twitch, kick and youtube (read-only), real emotes, vim keys. it follows your terminal's colour scheme: that is its theme.

## install

pick one. each gives you the same `heatsync-tui`.

**download it** (no rust needed). linux, 64-bit pc or arm board:

```sh
mkdir -p ~/.local/bin
curl -fL -o ~/.local/bin/heatsync-tui "https://github.com/mellen9999/heatsync-tui/releases/latest/download/heatsync-tui-$(uname -m)-linux"
chmod +x ~/.local/bin/heatsync-tui
heatsync-tui --version
```

- "command not found"? add `export PATH="$HOME/.local/bin:$PATH"` to your `~/.bashrc` (`~/.zshrc` for zsh) and open a new terminal
- curl says "error: 404"? there is no build for that machine, use cargo
- old distro or alpine? end the url with `heatsync-tui-x86_64-linux-musl` for the static build
- update: run the same commands again

**windows** (64-bit): open powershell in the folder you want it in.

```powershell
curl.exe -fL -o heatsync-tui.exe https://github.com/mellen9999/heatsync-tui/releases/latest/download/heatsync-tui-x86_64-windows.exe
.\heatsync-tui.exe --version
```

run it from powershell or windows terminal, not by double-clicking. the exe isn't code-signed: if a browser download makes windows say "protected your pc", click more info, then run anyway. every release has a `SHA256SUMS` to check the file against.

**cargo** (needs [rust](https://rustup.rs) and a c compiler):

```sh
cargo install heatsync-tui
```

**cargo binstall** (the prebuilt binary, no compiler needed):

```sh
cargo binstall heatsync-tui
```

**arch** (builds it for you, also installs the short name `hs`):

```sh
paru -S heatsync-tui
```

**homebrew** (macos and linux, builds it for you):

```sh
brew install mellen9999/heatsync/heatsync-tui
```

**scoop** (windows):

```powershell
scoop bucket add heatsync https://github.com/mellen9999/scoop-heatsync
scoop install heatsync-tui
```

## run

```
heatsync-tui                                   # your saved channels (or a demo set)
heatsync-tui xqc forsen kick:trainwreckstv     # pick channels (youtube: yt:@handle or yt:<video id>)
heatsync-tui login twitch                      # send chat, no account needed (kick works the same)
heatsync-tui login                             # pair this terminal with your heatsync account
heatsync-tui --mock                            # offline demo: fake chat, no network
```

your open channels and settings persist in `~/.config/heatsync/config`. it speaks the site's languages and follows your system's; `heatsync-tui lang` shows and sets it.

## where emotes draw as pictures

| terminal | emotes |
|---|---|
| foot | pictures (sixel) |
| kitty, ghostty | pictures (kitty graphics), by protocol, not tested here |
| wezterm, iterm2, mintty | pictures (iterm2 images), by protocol, not tested here |
| mlterm, contour, st, vte ones like gnome terminal | pictures (sixel) when the terminal says it draws sixel, by protocol, not tested here |
| tmux | pictures if the terminal around it is kitty, ghostty, wezterm, foot, mlterm or contour, and your tmux config has `set -g allow-passthrough on`; by protocol, not tested here |
| the linux console, with no desktop running | pictures drawn straight to the screen. your user must be able to open `/dev/fb0` (on most systems that is the `video` group) |
| any other terminal | names, each emote stays a word on the line |

no pictures on the linux console? `heatsync-tui diag` says whether it is on and why not. `heatsync-tui --mock` shows what your terminal does, with no network.

## keys

- `j`/`k` — switch channel
- `i` — write a message (start with `/` for the commands)
- `o` — pick a live channel · `x` closes this tab
- `m` — manage your channels
- `/` — search this chat
- `v` — message cursor: reply, copy, delete, follow the sender
- `q` — quit

press `?` in the app for every key and `/help` for every command.

## login

two logins. have one, both or neither. neither = read-only.

**no heatsync account.** `heatsync-tui login twitch` (or `kick`) shows a code and the address heatsync.org/cli, and opens it where it can. type the code there, then sign in with the platform when the page asks. the terminal asks "is that you?" with the name that came back: say yes and you can send.

- it is twitch's or kick's own login, not a heatsync account. the platform names heatsync as the app asking: that is this program
- the login stays on this machine (`~/.config/heatsync/token`, mode 0600)
- your lines go straight from here to the platform
- heatsync.org only helps you sign in and renews the login. when you send it also gets your emote picks, so other heatsync apps draw them on your line and your name wears the heatsync mark (heatsync keeps your id and name for that, 30 days past your last line)
- `heatsync-tui logout twitch` (or `kick`) forgets it here and ends it at the platform

**heatsync account.** `heatsync-tui login` shows a code, you approve it on heatsync.org, and a revocable token lands in `~/.config/heatsync` (mode 0600).
it adds what needs an account: mod tools, dms and whispers, your settings, follows and blocks synced. on the approve page you tick what the terminal may do:

- chat — always on
- **mod** — ban, timeout, delete
- **account** — your dms, whispers and mention hits

run it again any time to change the ticks. with an account login, sends go through heatsync.org and it wins over a login made without one. youtube stays read-only either way.

## privacy

- reading chat needs no account.
- no analytics, no telemetry. it only talks to heatsync.org, the chat platforms and the emote providers' image servers.
- a login stays on this machine, readable by you only. end it with `logout`, or revoke an account login any time on heatsync.org. more: [heatsync.org/legal/privacy](https://heatsync.org/legal/privacy).

## build

```sh
cargo build --release
cargo test --workspace
```

## more

[changelog](https://github.com/mellen9999/heatsync-tui/blob/main/CHANGELOG.md) · [contributing](https://github.com/mellen9999/heatsync-tui/blob/main/CONTRIBUTING.md) · [security](https://github.com/mellen9999/heatsync-tui/blob/main/SECURITY.md)

MIT
