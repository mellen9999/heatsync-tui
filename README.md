# heatsync tui

heat-sorted live multichat in the terminal. twitch, kick and youtube (read-only), real emotes, vim keys. it follows your terminal's colour scheme: that is its theme.

## install

pick one. each gives you the same `heatsync-tui`.

**1. download it** (no rust needed). linux, on a 64-bit pc or arm board:

```sh
mkdir -p ~/.local/bin
curl -fL -o ~/.local/bin/heatsync-tui "https://github.com/mellen9999/heatsync-tui/releases/latest/download/heatsync-tui-$(uname -m)-linux"
chmod +x ~/.local/bin/heatsync-tui
heatsync-tui --version
```

if that last line says "command not found", `~/.local/bin` isn't on your PATH yet: run `~/.local/bin/heatsync-tui` instead, or add `export PATH="$HOME/.local/bin:$PATH"` to your `~/.bashrc` (`~/.zshrc` for zsh) and open a new terminal.

- `uname -m` fills in `x86_64` (most pcs) or `aarch64` (raspberry pi 4/5 on a 64-bit os, asahi). anything else makes curl say "error: 404": there is no build for that machine, use cargo below
- old or odd distro, or alpine, and the file won't start? get the static build (x86_64 only): end the url with `heatsync-tui-x86_64-linux-musl`
- **windows** (10 or newer, 64-bit): open powershell in the folder you want it in and run

  ```powershell
  curl.exe -fL -o heatsync-tui.exe https://github.com/mellen9999/heatsync-tui/releases/latest/download/heatsync-tui-x86_64-windows.exe
  .\heatsync-tui.exe --version
  ```

  it's a terminal app: run it from powershell or windows terminal, not by double-clicking. the exe isn't code-signed, so if you download it in a browser instead, windows says "windows protected your pc": click **more info**, then **run anyway**. downloading with the powershell command above usually skips that
- proof it's the real file: every release has a `SHA256SUMS`. on linux, download it next to the binary and run `sha256sum -c --ignore-missing SHA256SUMS`; on windows `Get-FileHash heatsync-tui.exe` should print the same hash as the windows line
- update: run the same commands again

**2. cargo** (needs [rust](https://rustup.rs) and a c compiler: `gcc` or `clang` on linux and mac, the visual studio build tools on windows):

```sh
cargo install heatsync-tui
```

**3. arch** (builds it for you, also installs the short name `hs`):

```sh
paru -S heatsync-tui
```

## run

```
heatsync-tui                                   # your saved channels (or a demo set)
heatsync-tui xqc forsen kick:trainwreckstv     # pick channels (youtube: yt:@handle for a channel, yt:<video id> for one stream)
heatsync-tui login                             # pair this terminal (see login)
heatsync-tui --mock                            # offline demo: fake chat, plus a `scene` tab with every kind of row (pictures, a thread, a folded run, word rules, a muted line) and a youtube channel that is not live
```

keys (press `?` in the app for this list): `j`/`k` (or `h`/`l`) switch channel · `enter` on the mentions tab: go to where the newest came from ·
`i` compose · `o` pick a live channel (opens it as a tab; `x` closes it) · `m` manage · `pgup pgdn` scroll back a page, `ctrl+u ctrl+d` half a page, `g G` oldest line or back to live, `/` search the chat (a word, or `@name`; enter keeps it, `n N` walk the matches, esc clears), `r R` jump to / clear the read line (the red rule where you stopped reading when you left the tab) · `x` close · `T` move tab bar · `#` number after a tab name: off, unread or heat · `v` message cursor (`j`/`k` `ctrl-d`/`ctrl-u` `g`/`G` move · `r` reply · `y` yank · `d` delete · `b` block an emote on the line · `o` open a link on the line · `f` follow the line's sender · `esc` back; `enter` opens a folded run of timeouts or bans, spelled `v enter` in the ? list; `t` opens the thread of a reply, `v t` in the ? list; `c` opens the sender's card (age, how long they follow this channel, archive count, their last lines, and twitch pronouns beside the name, asked of heatsync.org by twitch id), `v c` in the ? list; `Y` copies the sender's name and `L` the line's heatsync log link, `v Y L` in the ? list; `h` on a followed channel's event line in the mentions tab hides that channel's events (the site's "hide events from <channel>"; kept on your account, `v h` in the ? list); on the card `y` and `l` do the same) · `t` timestamps · `H` 24h or 12h clock · `B` big emote-only lines · `E` 7tv personal emotes · `L` tab opens the emote list · `A` bell on a ping · `W` title flash on a ping · `D` desktop notification on a ping · `Q` mute pings in this tab (`/quiet`: no bell, flash or notification; the row and the mentions list stay) · `S` streamer mode (`/streamer`: whisper and dm words are held back, a ping makes no sound and its notification never says the words; this machine only, kept in the config) · `/` in the box lists the commands · `P` hide the pinned message · `space` pause · `q` quit.
open channels + tab-bar position persist in `~/.config/heatsync/config`.

youtube: `yt:@handle` (or a channel url) follows the channel, not one stream: the tab keeps its name in the config, says once when the channel is not live, asks again every 90 seconds and lights up by itself when the next stream starts. `yt:<video id>` (or a watch url) is that one stream and goes quiet when it ends. a bare 11-character word is a video id, so old configs keep working; spell an 11-character handle with its `@`. a channel id (`UC…`) works like a handle. a handle tab reads the global emotes only; sending goes to the stream it shows now.

## language

speaks the same 34 languages as the browser extension. it follows your system language (`LC_ALL`, `LC_MESSAGES`, `LANG`; the user locale on windows), english when yours isn't there. pick one yourself:

```
heatsync-tui lang          # what it is now + the list
heatsync-tui lang de       # force german (also: ja, pt_BR, zh_TW, … or auto)
```

it's the `lang=` line in `~/.config/heatsync/config`. right-to-left scripts (arabic, hebrew) are shown as text, the layout isn't mirrored.

## login

`heatsync-tui login` pairs this terminal with your heatsync account: it shows a
code, you approve it on heatsync.org, and a revocable token lands in
`~/.config/heatsync` (mode 0600). on the approve page you tick what the
terminal may do. chat (send chat, feed posts, dms, whispers) is always on; two
boxes are optional:

- **mod** — ban / timeout / delete from the tui
- **account** — read your dms, whispers and mention hits (also signs the live socket in)

run `heatsync-tui login` again any time to change the ticks. no login = read-only.
`HEATSYNC_TOKEN` in the environment still overrides the socket login.

## tabs and commands

open with `/mentions`, `/feed`, `/whispers`, `/modlog` — they pin left and stay open next run.

| tab | what it holds | how you talk |
|-----|---------------|--------------|
| mentions | everything that pinged you, plus what your heatsync mention rules caught while you were away | read-only · `enter` jumps to the source tab |
| feed | the live heatsync feed | type to post an OP · `r` on a row (cursor mode) replies to it |
| whispers | twitch whispers + heatsync dms, history loads on open | `r` on a row fills in `/w <them> ` or `/dm <them> ` |
| modlog | the bans, timeouts, deletes and chat clears in your open twitch and kick rooms, newest at the bottom (who and how long, with the time; not which mod, not unbans) — kept for the run, not saved to disk | read-only · `enter` jumps to the room (in cursor mode: the room of the row under it) |

- type `/` as the first thing in the box and the commands list above the box, narrowing as you type (`/ti` → `/timeout`; names and other names both match, names that start with it first). tab or the arrows move, `enter` fills the command and a space into the box when there is more to type (it never sends a half-typed command); a command that is already whole and needs nothing (`/mentions`) just runs, `esc` closes and leaves your text; a space after the name closes it, and then `enter` sends as always. tab on the one command left picks it. every command shows, whether or not you can use it yet
- `/help` prints every command into the tab you're in (only you see it, nothing is sent) · `/help <command>` prints that one's usage. a `/word` that isn't a command is refused with a line and stays in the box, so it never lands in chat as text: `//word` sends it on purpose. `/me <text>` goes out as typed
- `/ban <user>` · `/unban <user>` · `/timeout <user> [10m|1h] [reason]` · `/delete <user|message-id>` run as real mod actions through heatsync (needs the `mod` permission)
- `/open <channel>` opens a channel as a tab, like `o` does (`a+kick:b` merges); a tab that already covers it is just selected, `x` closes a tab. `/join` does the same
- `/layout <heatsync.org/m/ link>` load a shared layout · `/sharelayout` (`/sl`) share yours. a tab's extra channels ride in the link as `t2:` `k2:` `y2:` after its own (`t:a,k:b,t2:c`); an older build opens the same link as the tab's own channels
- `/blockemote <emote>` hide that exact emote (not every emote with the name) · `/unblockemote <emote>` · `/blockedemotes` lists them. kept in `~/.config/heatsync/config`; logged in, your heatsync account gets them too, so the extension agrees. logged in it says `blocked <emote>` once the account has it, and if the account won't take it, it takes the change back and says `couldn't block <emote> — try again`
- people, same words as the desktop app: `/mute <user> [10m|2h|3d|perm]` strips their words for a while (a day by default; the line, name and time stay) · `/unmute` · `/block <user>` removes them (again to undo) · `/unblock` · `/hide <user>` hides them in this tab only, until you restart · `/unhide` · `/mutes` and `/blocks` list. a name is kept on the tab's platform (`twitch:bob`); your own lines are never touched. a blocked person never pings you. `/nopings <user>` (or `/nopings kick:<user>` from the mentions or feed tab) keeps a person's lines but never lets them ping you: no mention or rule highlight, bell, notification or mentions row. `/pings <user>` undoes it and `/nopings` alone lists. logged in, it is synced with your heatsync account like mutes. kept in `~/.config/heatsync/filters`, the desktop app's file format. logged in, your mutes are read from your heatsync account at start (added to yours, nothing of yours is removed) a mute made or lifted on another device lands while you chat, and every `/mute` / `/unmute` is filed there too, in order, retried, and said in the status line if it still fails; logged out or offline the local file is all there is: a mute or no-ping changed with no login is noted in `~/.config/heatsync/unsent` and filed on your account, in order, at the next start that has a login (a mute you lifted does not come back from the account). your account's blocks are read at start the same way, but a `/block` stays on this machine (the account takes no blocks from a terminal). the emote commands are `/blockemote`, `/unblockemote`, `/blockedemotes`
- word rules: `/rule add hide <word or phrase>` takes matching lines away · `/rule add highlight [red|green|yellow|blue|magenta|cyan|white] <word or phrase>` lights the line in the dim twin of that colour (yellow by default; a ping still wins) · `/rule` lists them with numbers · `/rule del|on|off|up|down <number>`. a rule is a whole word or phrase, any case; the first hide wins, else the first highlight; your own lines are never hidden. kept as the `rules` line of the same `filters` file, in the desktop app's JSON, so a rule of another kind (regex, user, badge, message type, an expression of those) in a shared file works here too, and one scoped to a channel applies in that tab (`/rule add` writes word rules; the other kinds are made on the site, the extension or the desktop app). a highlight that asks to notify, or has a sound, pings like a mention: the mentions row, and the bell and notification you set (the sound itself is your terminal's bell). the rules are the site's (`core/tests/filter-rules.vectors.json`)
- quiet the chat: `/hidebots` `/hidecmds` `/hidedupes` hide known bots, `!commands` and repeated lines (each again to undo; off by default; `hide_bots=on` `hide_cmds=on` `hide_dupes=on` in the config)
- a merged tab sends each line to ONE feed until you choose more: the first feed (twitch, kick, youtube) that is live and that you can send on, else the first you can send on. `ctrl+n` steps the send to the next feed, `alt+t` / `alt+k` / `alt+y` turn a feed on or off to send to several (never the last). the box tag shows where it goes (`xqc·tw+kk`; `tw1+tw2` when the tab holds two twitch channels). a reply goes to the feed the line it answers came from, and also to the feeds you turned on; when you can't send there and another feed can carry it, the line opens with `@name` instead. a line one feed refuses comes back into an empty box; if you've typed since, your text stays and the refusal sits on its row. a line over the tightest feed's cap turns red from where it runs out (kick counts what you see as one letter, and its 2048 bytes too)
- `/emote add <name>` add the emote `<name>` draws as in this tab to your heatsync emotes · `/emote rm <name>` · `/emote mv <old> <new>` · `/emote undo` takes back the last change · `/emotes` lists yours (`j`/`k` `ctrl-d`/`ctrl-u` `g`/`G` move · `/` filters · `esc` closes). needs a login with the account box ticked: run `heatsync-tui login` again if it says so. every add, remove, rename, block and unblock says what happened in the same words as the site, the extension and the desktop app (`core/tests/emote-notice.vectors.json`), in your language, in the status line and in the tab
- a tab's emotes re-read from heatsync.org on a reconnect and about every 5 minutes while it's open; `/emotes refresh` does it now. when a streamer adds, renames or removes an emote on heatsync, their open tabs re-read within a few seconds. if heatsync can't be reached the old set stays and it says so once
- a tab holds up to six channels, two of them youtube, and more than one of a platform (`o` then merge, `a+b` in `/open`, or the manager: `m`, `e`, then `+` and type `name`, `kick:name` or `yt:@handle`; a number picks one of the tab's channels to retype, and empty takes it out; `t` `k` `y` still pick the first channel of that platform). a seventh, or a third youtube one, is turned away with the cap said. a row wears `[T]` `[K]` `[Y]` in a merged tab and `[T2]` when the tab holds two or more channels of that platform (its number there); a line that names no room is the platform's first. a mod action on a row (`d` delete) acts in the room that row was said in, never the tab's lead one; `/ban` and the rest typed in the box act in the one channel the line would go to, and with several on it says so and does nothing. the rules are the site's (`core/tests/tab-legs.vectors.json`)
- `tab` completes an emote after two letters: the exact name first, then the room's, then globals; within each, names that start with it, then ones where it starts a word, then ones that hold it, shorter first; people sit after the room's emotes and before the rest. emotes you send lead the list once what you typed starts their name (a used `MegaPog` never beats the room's `PogU` for `pog`); that history is kept on this machine only, in `usage` next to the config; a single use stops counting after about 4 weeks (a habit stays), and two terminals add to the same file. your own heatsync emotes come after the room's and before the globals (needs the `account` permission; a server that can't list them yet just leaves them out). a name is listed once, as the picture the room sends for it: your saved copy of the room's `PogU` is not a second `PogU`. on a merged tab each line reads its own room's emotes, so a kick line draws kick's emotes and a twitch line twitch's. a word you type in a room means that room's emote. on kick, a kick emote you've used on kick goes out as kick's own: it counts once a line from your own kick login came back carrying it, in that room (so the first send after launch is plain words until then). other people's kick emotes draw on their own line only and are never learned, so nothing a chatter sends can rename a word for you or cost you a line (heatsync can't list kick's emotes). the rules are the site's emote law, tile marks and notices (`core/tests/emote-law.vectors.json`, `core/tests/emote-mark.vectors.json`, `core/tests/emote-notice.vectors.json`; refresh with `scripts/sync-emote-vectors.sh`; `scripts/emote-vectors-sha.sh [emote-law|emote-mark|emote-notice|send-targets|mention-match|filter-rules|send-limits|kick-leg|tab-legs]` prints a file's sha256)
- `alt+1`..`alt+9` jump to that tab · what you've sent is remembered across restarts (last 200, `~/.config/heatsync/history`; whispers and dms are never saved)
- `/w <user> <msg>` twitch whisper · `/dm <user> <msg>` heatsync dm — works from any tab
- `/r <msg>` answers whoever whispered or dm'd you last this run, the same way they wrote · `/user <name>` (or `/u`) opens that person's card, `esc` goes back to the box
- `/follow <twitch login>` follows the heatsync account that twitch login belongs to; `/unfollow <name>` takes back whoever you followed (by that name this run, else the same login lookup). `f` in the message cursor follows the line's own sender by the id the line carries (twitch and kick lines only; a youtube or id-less line says so and sends nothing). the status line names the account the server really followed and how to undo it. heatsync only, not twitch or kick. needs the account permission from `heatsync-tui login`. with no login it still works: the person (a line's own id, or a typed name looked up on the site's public lookup) is kept on this machine in `~/.config/heatsync/follows` (200 at most, the extension's list), and the next start with a login moves each one to your account, one at a time (`/unfollow` takes one back here until then)
- `/op <text>` post to the feed · `/re <text>` reply to the newest OP in the feed tab. with no login they post as anonymous, like the site and the extension (no token is sent; the site paces it per address and the status line says how long to wait); the status line says `anonymous` so nobody posts without a name by accident
- `/w` and `/dm` look the name up on heatsync (and remember it); an unknown name leaves your text in the composer. whispering needs twitch linked with whispers allowed (the tui prints the exact link if not).
- sends and reads need the matching tick above; if one is missing the tui says so in a line and which command fixes it.

## emotes

emotes draw as real images (animated) in terminals that support inline
graphics, detected automatically — nothing to set:

- kitty · ghostty · wezterm — kitty graphics, flicker-free
- foot · mlterm · contour · gnome-terminal (vte 0.78+) — sixel
- iterm2 · mintty — inline images
- anything else — emote names as text, fully usable

works inside tmux (it asks tmux for the outer terminal).

holiday emotes first: off by default. `/holiday` turns it on and off, kept in `~/.config/heatsync/config` (`holiday_emotes_first=on`). october and december: halloween and christmas emotes come up first when you type or open the picker. it only changes the order of the list, never what a word draws as. it follows the site's emote law (`core/tests/emote-law.vectors.json`).

a line of only emotes (up to 5) is drawn twice as big: 4 rows tall instead of 2. off by default: `B` turns it on and off, kept in `~/.config/heatsync/config` (`big_emote_lines=on`). it follows the site's rule (`core/tests/emote-only.vectors.json`) and never touches events, notices or any line with a fill.

7tv personal emotes (the set a 7tv subscriber picked, which 7tv shows in any chat) draw on that chatter's own twitch lines and nowhere else, drawn like any other emote, and over the room's emote of the same name (the emote law). they are never offered in tab-complete or the picker. on by default: `E` turns them off and on, kept in `~/.config/heatsync/config` (`personal_emotes=off`); off sends nothing to 7tv. while on, the app asks twitch for each open channel's id and 7tv which chatters there have a personal set (`events.7tv.io`, by channel id) and for each set's emotes (`7tv.io`, by set id): never a chatter's id, never yours. at most 500 chatters' sets (2500 emotes) are held, in memory only.

alt-enter (in the box) sends the newest refused line again, to the feeds that refused it only: a leg that posted is never sent twice, a feed with no linked account is not tried. a line you just sent reads dim until every feed it went to has answered (an echo, a refusal, a hold or the `?` of an unconfirmed send).

mouse: off by default. `mouse=on` in `~/.config/heatsync/config` turns clicks on: a click on a link opens it, a click on a name opens that person's card (`esc` goes back). while it is on, hold shift to select text with a drag (the terminal hands plain presses to the app). only press and release are asked for, never motion or drag. the linux console and `TERM=dumb` are never asked.

shared chat: a line that is the other channel's copy in a twitch shared chat wears `[shared:otherchan]` before the name (`[shared]` until the server has named that channel), the words the site and desktop use.

prediction: while a twitch prediction is open or locked on the tab you are on, one row under the heat bar says `prediction title · a 62% vs b 38%` with the clock (or `locked`) at the right edge, and after it closes the winner (or `refunded`) for 5 minutes. read only, asked of twitch's public page every 15s while one is up (45s otherwise) and only for the tab on screen; the desktop app's wording. polls have no public source, so none are shown.

automod hold: when automod holds a line of yours for a mod, the row says `… automod is checking your message` and stays (it may still post, so the words are not handed back to the box and a resend would post it twice). a mod letting it through turns the row into the plain line and says so on the status line; ten minutes of nothing turns it into `✗ not posted: no mod let it through in time`. a line automod blocks outright is `✗` at once and goes back to the box.

account settings: logged in, the terminal reads your heatsync settings once at start (read-only, a terminal login never changes them) and follows the ones it has: `zebra`, `timestamps`, `timestamp_format`, `big_emote_lines`, `hide_bots`, `hide_cmds`, `hide_dupes`, `personal_emotes`, `tab_opens_list`, `holiday_emotes_first`. a key written in `~/.config/heatsync/config` is this machine's own call and the account never moves it; a key you turn on or off here against the account becomes that call. a server without the route changes nothing.

zebra: every other message sits on a `#444444` stripe, the full width of the pane, all its rows (a wrapped line, a 2-row emote line) alike. a message keeps its stripe as chat scrolls and when history loads in above it. lines with a solid fill (events, first messages, pings) and red timeout / ban rows are not striped, and a reply's dim context line lifts to a lighter gray on a stripe. emotes and badges sit on the stripe, not in a black box. `zebra=on` in `~/.config/heatsync/config` turns it on (off is the default, like twitch, 7tv and ffz). on a terminal without 24-bit colour it is the nearest gray (256-colour index 238); on the linux console it is black with the blink attribute, which the console draws as a bright background.

badges: a role badge draws as its picture, one row tall and square, wherever the terminal can show pictures (kitty, sixel, the linux console); otherwise, and until a picture is ready, it stays its letter in the same space, so a line never moves when one lands. twitch badges come from the room's own set (the right tier of a subscriber badge too); a kick subscriber wears the tier its months earn. other kick badges and youtube's stay letters. at most 3 a name. `badges=letters` in `~/.config/heatsync/config` keeps the letters and asks for nothing (`pictures` is the default). a room's badge list is fetched once when its tab is open, again every 6 hours, from heatsync.org (it is told the room name, nothing about you); the pictures come from twitch's cdn and heatsync.org.

tab opens the emote list: off by default, `L` turns it on and off, kept in `~/.config/heatsync/config` (`tab_opens_list=on`). on, tab on a word of 2+ letters lists the matching emotes above the box instead of completing in place; arrows or tab move, enter picks, esc closes. a word nothing matches completes the old way.

links: in the message cursor (`v`), `o` lists the links of the line, each with the host it opens, and enter opens the one highlighted in your browser (`j`/`k` or arrows move, esc closes). the finder is the site's and the desktop app's own rule, so a link wrapped over several rows works. only `http` and `https` ever open; each link is read by the url parser browsers use (`user@host` tricks, backslashes and percent-encoded hosts resolve to the real host, shown before it opens) and the opener gets that parser's own form, never the chat text; a host with letters from another alphabet is not opened and says why, so a lookalike can't pass for the real one; the opener (`xdg-open`, `open`, or `rundll32` on windows) gets the link as one argument, never through a shell. no display (an ssh login) or no opener says so and opens nothing. links are blue and underlined: click one with `mouse=on` (see mouse below), or press `o` in the message cursor anywhere.

timestamps: `t` shows the time before each line, `H` picks how it reads: 24h (`14:05`, default) or 12h (`2:05pm`), the site's two choices, kept in `~/.config/heatsync/config` (`timestamp_format=12h`). every visible row redraws at once; the stamp is always the same width.

a ping (a line that names you as a whole word, in any case and with or without the `@`, or replies to you, or a rule your account matched, or a highlight rule that notifies) can reach you outside the window. it only ever happens for a line that just arrived, never for the backlog a tab loads, and never for your own lines. kept in `~/.config/heatsync/config`:
- `A` bell: off (default, like twitch, 7tv and ffz) → away (rings the terminal bell once, at most one a second, only while the window is not focused) → always (`mention_bell=`)
- `W` title: while the window is not focused the title reads `(3) heatsync`, counting pings, and the old title comes back when you return (on by default, `mention_title=off`)
- `D` notification: asks the terminal for a desktop notification, "name pinged you in #channel" plus the line, at most one every 3 seconds. off by default because not every terminal answers it: foot, ghostty and wezterm take `OSC 777`, iterm2 `OSC 9`, kitty `OSC 99`; one that doesn't just ignores it (`mention_notify=on`). a whisper or dm says only who it came from, never its words.

"not focused" comes from the terminal's focus reports. a terminal that sends none never counts as away, so the away bell and the title flash stay quiet there: set the bell to always. inside tmux add `set -g focus-events on` for focus, and `set -g allow-passthrough on` for `D` (inside tmux the notification is sent through tmux's passthrough; the bell and title need nothing extra).

the title flash asks the terminal to remember its title first and gives it back on focus and on quit. a terminal without a title stack ignores that, so there "(n) heatsync" stays as the title after you quit.

## more

[changelog](https://github.com/mellen9999/heatsync-tui/blob/main/CHANGELOG.md) · [contributing](https://github.com/mellen9999/heatsync-tui/blob/main/CONTRIBUTING.md) · [security](https://github.com/mellen9999/heatsync-tui/blob/main/SECURITY.md) · MIT
