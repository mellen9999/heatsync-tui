# heatsync tui

![the offline demo: three rooms, one of them twitch, kick and youtube in a single tab, with emotes drawn as pictures](https://raw.githubusercontent.com/mellen9999/heatsync-tui/main/docs/hero.webp)

the offline demo, `heatsync-tui --mock` · [a short loop of it](https://raw.githubusercontent.com/mellen9999/heatsync-tui/main/docs/demo.webp)

live multichat in the terminal — twitch, kick and youtube, real emotes, vim keys. it follows your terminal's colour scheme: that is its theme.

`p` plays the open tab's stream: an mpv window on a desktop, or in full colour above the chat on the linux console. see [watching a stream](#watching-a-stream).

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
- a mac with apple silicon? end the url with `heatsync-tui-aarch64-macos`
- update: `heatsync-tui update` (the footer says when a new version is out)

**debian, ubuntu** (64-bit pc or arm board):

```sh
# debian 12 or newer, ubuntu 22.04 or newer
curl -fLO https://github.com/mellen9999/heatsync-tui/releases/latest/download/heatsync-tui-$(uname -m).deb && sudo apt install ./heatsync-tui-$(uname -m).deb
```

**fedora** (64-bit pc or arm board):

```sh
# fedora 35 or newer
curl -fLO https://github.com/mellen9999/heatsync-tui/releases/latest/download/heatsync-tui-$(uname -m).rpm && sudo dnf install ./heatsync-tui-$(uname -m).rpm
```

**opensuse** (64-bit pc or arm board):

```sh
# leap 16 or newer
curl -fLO https://github.com/mellen9999/heatsync-tui/releases/latest/download/heatsync-tui-$(uname -m).rpm && sudo zypper install --allow-unsigned-rpm ./heatsync-tui-$(uname -m).rpm
```

**alpine** (x86_64):

```sh
curl -fLO https://github.com/mellen9999/heatsync-tui/releases/latest/download/heatsync-tui-x86_64.apk && sudo apk add --allow-untrusted ./heatsync-tui-x86_64.apk
```

- these are the release's own binary, with no repository. the files aren't signed, which is why zypper and apk need their flag
- on an older distro the install refuses and names glibc: use the static download above (x86_64) instead
- remove with `sudo apt remove heatsync-tui`, `sudo dnf remove heatsync-tui`, `sudo zypper remove heatsync-tui` or `sudo apk del heatsync-tui`
- update: the footer says when a newer one is out, and `heatsync-tui update` prints the line that fetches it

**windows** (64-bit): open powershell in the folder you want it in.

```powershell
curl.exe -fL -o heatsync-tui.exe https://github.com/mellen9999/heatsync-tui/releases/latest/download/heatsync-tui-x86_64-windows.exe
.\heatsync-tui.exe --version
```

run it from powershell or windows terminal, not by double-clicking. the exe isn't code-signed: if a browser download makes windows say "protected your pc", click more info, then run anyway. every release has a `SHA256SUMS` to check the file against. update: `.\heatsync-tui.exe update`

**cargo** (needs [rust](https://rustup.rs) and a c compiler):

```sh
# rust 1.90 or newer
cargo install --locked heatsync-tui
```

**cargo binstall** (the prebuilt binary, no compiler needed):

```sh
cargo binstall heatsync-tui
```

**arch** (builds it for you, also installs the short name `hs`):

```sh
paru -S heatsync-tui
```

**homebrew** (macos and linux; apple silicon gets the ready-made binary, elsewhere it builds it for you):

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
heatsync-tui                                   # your saved channels (first run: o picks a live one)
heatsync-tui streamer_one streamer_two kick:streamer_three     # pick channels (youtube: yt:@handle, or yt:<video id> for one live video; a plain lowercase 11-character name like yt:examplename is a handle)
heatsync-tui streamer_one+kick:streamer_one streamer_two               # + puts rooms in one tab, up to six: streamer_one's twitch and kick together, streamer_two beside it
heatsync-tui top                               # the busiest live channels, by the name that opens each
heatsync-tui login twitch                      # one login, no account needed: chat, whispers, follows and every mod tool (kick works the same: chat and mod)
heatsync-tui import follows                    # read who you follow on twitch into your follow list (asks twitch first, keeps nothing on heatsync)
heatsync-tui emotes export                    # your saved emotes as one line of text (emotes import reads one back)
heatsync-tui login                             # pair this terminal with your heatsync account
heatsync-tui --mock                            # offline demo: fake chat, no network
heatsync-tui --color never                     # no colour at all, bold and reverse instead (NO_COLOR works too; `--color always` ignores it)
```

your open channels and settings persist in `~/.config/heatsync/config` (windows: `%APPDATA%\heatsync\config`). it speaks the site's languages. like the site, it shows english until a language has been read over by a person, unless you pick one: `heatsync-tui lang` shows and sets it.

emote pictures it has fetched are kept in `~/.cache/heatsync/pics` (windows: `%LOCALAPPDATA%\heatsync\pics`), trimmed to a fixed size and age, so the next start does not fetch them again. nothing else is cached; delete the folder any time.

## where emotes draw as pictures

| terminal | emotes |
|---|---|
| foot, mlterm, contour | pictures (sixel) |
| xterm | pictures (sixel) when it is started as a sixel terminal: `xterm -ti vt340` |
| kitty, ghostty | pictures (kitty graphics) |
| wezterm | pictures (iterm2 images) |
| iterm2, mintty | pictures (iterm2 images), by protocol: they run on mac and windows and were not run here |
| tmux | pictures when the terminal around it is foot, kitty, ghostty, wezterm or mlterm, with nothing to set: the app turns passthrough on for its own pane and puts it back when it quits. contour or xterm around tmux gets names |
| the linux console, with no desktop running | pictures drawn straight to the screen, emoji from the colour emoji font you have (`noto-fonts-emoji` on arch, `fonts-noto-color-emoji` on debian and ubuntu). your user must be able to open `/dev/fb0` (on most systems that is the `video` group) |
| st, alacritty, gnome terminal and the other vte ones, any other terminal | names, each emote stays a word on the line |

foot, mlterm, contour, xterm, kitty, ghostty, wezterm, st, alacritty and gnome terminal were each run, bare and around tmux where the table says so, and looked at (`scripts/term-matrix`). want names anyway? put `emotes=names` in `~/.config/heatsync/config`.

tmux that draws sixel itself (foot around it) keeps 20 pictures at most, for every pane together: there the newest lines get the pictures, a line's logo and badges are one picture, and a line past the cap shows its emotes, with its logo and badges as letters. older lines show emote names.

twitch's gif keyboard sends a line that is only a caption (`[Mood Lol GIF by Giphy]`). where the table says pictures the gif draws in the caption's place, from giphy or tenor like the site's, and the caption stays as its words everywhere else.

no pictures where the table says pictures? `heatsync-tui diag` says what your terminal answered and why. `heatsync-tui --mock` shows what your terminal does, with no network.

## inside tmux

tmux works with nothing set, and these lines in `~/.tmux.conf` make the rest work (then `tmux source ~/.tmux.conf`):

```
set -g focus-events on                  # the away bell, the title flash and notifications know when you leave
set -g set-clipboard on                 # copying (v then y) reaches your clipboard, even over ssh
set -g allow-passthrough on             # desktop notifications (D) get out of tmux
set -sg escape-time 10                  # esc is instant, not half a second late
set -g set-titles on                    # a ping shows in your window's title, not only in tmux
set -g extended-keys on                 # more key combinations reach the app (nothing needs it yet)
set -as terminal-features ',*:RGB'      # full colour, when your terminal has it
```

the app tells you once, when it starts, if `focus-events` is off. a copy that only tmux holds says so (`copied inside tmux only`): paste it with your tmux key, then `]`.

## on the linux console

no desktop, just the text screen (tty1, tty2…), bare or with tmux on it: the app knows, even through tmux. it uses all 16 console colours and draws plain ascii marks where a console font has no glyph (`*` `+` `o` `!` for events, `H` for a heatsync plus member's mark), so a line never moves.

where the console shows pictures, the heatsync plus mark and the heatsync badge you picked are pictures too (drawn by the app itself, no font needed); the ascii mark holds their place until they are built.

on that console an emoji in a line is as tall as an emote (two rows, four cells wide) and four rows tall on a line of only emoji. a reply's dim context row and the message box keep it at one row. `emoji_size=1x` (in `s`) brings back the one-row size.

a terminal that draws pictures (kitty, foot, wezterm) does the same, with the emoji from the colour emoji font you have, and an overlay emote typed right after an emoji (`🏜️ RainTime`) is drawn on it as one picture.

beside a chatter's role badges, on a picture tier with `badges=pictures`: the sub badge they picked on heatsync (`sub_flair=off`), chatterino's and frankerfacez's badges (`third_party_badges=off`) and their 7tv badge (`seventv_paints=off`). a text-only terminal draws none.

chatterino's list and the 7tv badge come through heatsync.org, so neither sees you. frankerfacez's badge list (read every six hours) and pictures come from frankerfacez itself, which sees this machine's address; `third_party_badges=off` never asks. betterttv's badges are svg, so they do not show.

an active heatsync plus member wears heatsync's badge among their badges, before their name, from day one, with art for how long they have been subbed (seventeen steps, to ten years): a picture on a picture tier, an `H` in the step's colour elsewhere. it replaces any heatsync badge they picked.

their user card (`c`) says how long they have been subbed.

while it runs, the console's sixteen colours are heatsync's own: true yellow, the link blue, the gray, every row fill. quit, a crash, `kill` and ctrl-z all give the console its own colours back.

the colours belong to the whole screen: other tmux panes and anything else on that console change colour while heatsync runs. `console_palette=off` in `~/.config/heatsync/config` keeps the console's own.

if the app is killed hard (`kill -9`) and the colours stay wrong, run `printf '\033]R'`.

through tmux the colours only reach the console when tmux lets them out: add `set -g allow-passthrough on` to `~/.tmux.conf`. the app says so once when it starts, and uses the console's own colours until then.

## watching a stream

`p` (or `/watch`) plays the open tab's live stream. it needs yt-dlp and mpv installed, and it picks where to play from where you are:

- on the linux console (bare, or tmux on it): in full colour at the top of the chat, drawn to the display itself like an emote, with the sound in step. it takes about 40% of the height and the chat keeps the rest.
- `p` again, or the escape key, stops it and the chat gets its rows back. it pauses by itself while the console shows something else (another tmux window, another tty).
- on a desktop: a window of its own, like a video link.
- on any other text screen (an ssh login): nothing plays, a line in the tab says so and the chat stays.

the console picture is a small copy of the stream (360p at most, 15 frames a second) so it stays light on a small machine.

## replaying a vod

`/vod <vod link or id> [time]` opens a twitch vod's chat in a tab of its own, paced in time and marked `▶ replay`.

`space` pauses, `,` `.` seek 5 seconds, `<` `>` a minute, `[` `]` change speed, `t` types a time to jump to, `w` opens the video, `x` closes.

the video is not driven: seek it to the same time yourself.

## keys

- `j`/`k` — switch channel
- `i` — write a message (start with `/` for the commands)
- `o` — pick a live channel: `j` `k` move, `i` types a filter (the box's vi keys edit it), `+` merges, `*` opens your live follows · `x` closes this tab
- `m` — manage your channels
- a merged tab shows a chip per channel in the box, like [T] [K] [Y], lit where the line goes: `alt+shift+1-6` flips that chip in or out (never the last one) · `ctrl+n` sends to the next channel alone · alt-t, alt-k and alt-y flip twitch, kick and youtube
- with the mouse on, a click on a chip sends to that channel alone, and ctrl+click or shift+click adds it (or takes it out). the keys above do the same without the mouse
- `p` — watch this tab's live stream (the same as `/watch`, see watching a stream) · `p` again stops a video on the console
- `s` — settings: every option in one list, changed with enter and saved in the config; `R` there puts them all back to default (asks first); `f` there picks which followed channels and games show their event lines (needs a heatsync login)
- `/` — search this chat · `ctrl+k` searches the whole archive, and enter on a line opens its room's log there
- the whispers tab (`/whispers`, open from the first run between the feed and mentions, `x` on it closes it for good): your whispers and dms, `w` lists the conversations · with no heatsync login it says so and names the command to run (heatsync-tui login)
- the mentions tab (`/mentions`, open from the first run, `x` on it closes it for good): every line that @s you or says your name, from every open room, each with its room · it lights red on a new one · `enter` on a line jumps to that line in its room
- `@` — the lines that said your name while you were away (needs a heatsync login): `j` `k` move, enter opens that room's log at the line, and opening the list marks it read on your account
- `f` — a letter on every link and name on screen: type one to open it (a name opens its card) · a video link (youtube, a twitch clip or vod, a video file) plays in mpv when mpv and yt-dlp are installed, anything else opens in the browser
- `v` then `e` — the line's emotes: copy the name, open its page, save it to your list, rename, remove, block
- `v` — message cursor: reply, copy, follow, mute, block, report, whisper, dm or @mention the sender, delete, pin, time out and ban (mods; a ban asks first, `s` turns that off) · `enter` on a line lists what it can do as a menu · `5j` moves 5 lines · `v` again picks a range to copy
- `v` then `!` — report the person who said the line to heatsync's moderators: the same reason, note and send steps as `r` on their card
- `v` then `E` or `d` on your own feed post — edit it (its first 10 minutes) or delete it (asks first); `d` on your own dm deletes it for everyone in the conversation (asks first)
- `q` — quit

the yellow number at the end of the tab bar is how many lines a minute this chat is getting.

press `?` (or f1, ctrl+/) in the app for every key and `/help` for every command.

`/trending` lists the people with the most heat on heatsync into the tab you are in, no login needed: place, name, heat, and a dot for each platform they are live on.

while you write, tab completes an emote or a name. it also looks the word up in every emote heatsync knows (7tv, bttv, ffz), so an emote this room does not have still tabs: type 4shr, press tab, get 4Shrug.

type a colon and a name, like :skull, and the emoji of that name lead the list, the emotes after them (the settings screen can put the emotes back on top), and tab or enter takes the highlighted row. the names are the site's, kept in the app: nothing is asked over the network.

/emotes opens the list of what you can use here, no login needed: what you pinned, the last 24 you sent, yours, this room's, then the globals of each provider. j and k move, enter puts the emote in the box, f pins or unpins it, / filters.

h is the site's "here" chip: only what works in this room. it is kept, and shared with your account.

the letter after a name says who sees it when it is sent here: H heatsync users, 7 B F that addon's users, T K Y that platform's viewers, none everyone. tab's list wears the same letters.

pins from your heatsync account show too, and with that login a pin you make here goes to the account (its list is read first, so a pin made in another app since is kept); if the account will not take one, it stays pinned on this machine and the app says so.

/gif cat jam searches heatsync's gif library, and /gif alone lists the busiest. no login needed. j and k move, typing narrows what came, enter puts the gif's link in the box and enter again sends it. nothing is asked in the demo.

with no login, pins and your last sends stay in two small files next to the config and go nowhere.

with a heatsync login, /emote import streamer_one takes a streamer's 7tv, bttv and ffz emotes into yours (add kick for a kick channel, or 7tv, bttv, ffz to pick providers); /emote undo takes the whole import back.

with no login your emotes still work: on a chat line press v, then e, to save one, rename it or remove it. the list is a file called emotes next to the config, tab-completable and under yours in /emotes. /emote add, rm, mv and import work the same (import takes a room open in a tab).

a saved word is typed as the emote it is. one you gave another name sends under its real name, so the room sees the picture. a recent or a browse pick never becomes a typed word: only a pick you sent is saved.

/emotes code copies your whole list as one line of text (it starts hsl1), /emotes load <code> merges one in, and the site reads the same code. from a shell, heatsync-tui emotes export prints it and heatsync-tui emotes import reads it as an argument or on stdin, which is how a long one gets in.

the first time you log in to heatsync with emotes saved on this machine, the bottom line asks once whether to bring them into your account (y or n). nothing is sent before y, and /emotes bring does it later. logging out clears your recent sends and counts, never your list.

the box takes a shell's line keys (ctrl-w, ctrl-u, ctrl-k, ctrl-a, ctrl-e), and up and down bring back the lines you sent.

the box is the desktop app's: no tag, no prompt, "type to chat" while empty, and a thin bar cursor while you type (a block in vi's normal mode and on the linux console). a merged tab shows its chips in the row.

a long line wraps over up to four rows that grow upward, then scrolls. a counter like 480/500 shows at the right once you are within a tenth of what the room takes, red past it.

ctrl-z suspends to the shell and fg brings it back (not on windows); ctrl-l redraws the screen. the mouse is off, so dragging selects and copies text like in any terminal; settings turns on click-a-link and click-a-name, and while it is on, hold shift to select.

made for dark terminals: chat is light text on your terminal's own background. event rows (subs, raids, pings), badges and the heat badge get a fill of their own.

## the marks on a line

a line wears the mark of the chat it is in, `[T]` `[K]` `[Y]` (their logos where the terminal draws pictures). a line sent to several chats wears each chat's mark side by side. a line that lives only on heatsync wears none.

on the linux console every name ends in a plain white `:` (a line that said your name still has its red row).

names, `@names` inside a line and tabs with something new are bold, like the desktop app. every tab ends in a white `│`. the mentions and feed tabs are open on a fresh install, as in the desktop app; `x` on one closes it for good.

## login

two logins. have one, both or neither. neither = read-only.

**no heatsync account.** `heatsync-tui login twitch` (or `kick`) shows a code and the address heatsync.org/cli, and opens it where it can. type the code there, then sign in with the platform when the page asks. the terminal asks "is that you?" with the name that came back: say yes and you can send.

- it is twitch's or kick's own login, not a heatsync account. the platform names heatsync as the app asking: that is this program
- the login stays on this machine (`~/.config/heatsync/token`, mode 0600)
- your lines go straight from here to the platform
- heatsync.org only helps you sign in, renews the login and ends a kick one. when you send it also gets your emote picks, so other heatsync apps draw them on your line (heatsync keeps your id and name as someone who sends through it, until 30 days past your last line)
- `share_emotes=off` (press `s` in the app, or write it in the config file) stops that: nothing is asked and your line leaves exactly as you typed it
- `heatsync-tui logout twitch` (or `kick`) forgets it here and ends it at the platform
- one login covers all of it, asked once. twitch's consent screen lists everything this terminal uses: chat, emotes, whispers, who you follow, ban / timeout / delete / `/nuke`, and the mod tools (chat modes, shield, announcements, polls, predictions, vips, mods, blocked terms, shoutouts, raids)
- kick's screen lists chat and the two moderation permissions (ban, delete). mod tools only work where the platform lets you moderate, and the platform says no itself when it does not
- `heatsync-tui login twitch mod`, `login twitch whispers` and `login kick mod` still work: they run the same login, so old notes and habits do not break
- a login made before this keeps working and is never signed out. nothing opens a page by itself: when twitch says it holds less, one line says so (once a run), and a feature that needs a missing permission says so when you use it
- both name the one command that allows everything at once, `heatsync-tui login twitch`. `heatsync-tui status` says how many permissions a login still lacks. the only page the app opens is the one you ask for with `I` (import follows)
- twitch whispers read and send straight at twitch, with no heatsync account
- twitch keeps no whisper history, so the tab shows what arrives while it is open, and nothing is written to disk. sending needs a verified phone on your twitch account. dms are heatsync's own and need `heatsync-tui login`
- `heatsync-tui import follows` reads who you follow on twitch into your follow list on this machine. a login made now already holds the follows permission; an older one is asked once, with the others, only when you press it. a no leaves everything as it was. kick has no way to read who you follow
- kick follows: the heatsync extension's "copy my kick follows" button copies them as one line; paste it here and press enter (`/kickfollows`) to add them to your follow list. nothing is removed, the line is never sent to a chat; a channel with no heatsync account is kept by name for its live lines
- went-live and switched-to rows for your follows need no heatsync account: after `import follows` they come from twitch itself (the game too); with only follows kept here, from heatsync's public live status (went live only, twitch and kick). about every 90s, nothing kept
- `/follow name` on a twitch or kick channel heatsync has no account for keeps just the name in `~/.config/heatsync/watch` and reads it for went-live and switched-to rows through the public live status, with or without a login; nothing is sent to follow it. `/unfollow name` removes it

**heatsync account.** `heatsync-tui login` shows a code, you approve it on heatsync.org, and a revocable token lands in `~/.config/heatsync` (mode 0600).
it adds what needs an account: sending to youtube, mod tools on youtube and the rest on twitch and kick (below), dms (`/group` for a group one) and whispers, and your follows, mutes, no-pings and blocks kept in step with the site.
the follow-events checklist (`f` on the settings screen) lists every channel you follow with a box: space shows or hides its went-live, game and offline lines, a and n show and hide all in view, / searches, tab goes to the games a game switch shows for.

it edits your account's `followEventChannels` and `followEventGames`, the same two the site's chat settings edit. heatsync's server applies them before a followed channel's line is sent, and this terminal reads them too, so a channel you hid on the phone stays quiet in a tab you have open for it.

your account's settings are read at start and when they change, and a switch you flip on the `s` screen goes back to it (a failed write says so; the switch stays as you set it). pinned emotes too (the **account** tick). on the approve page you tick what the terminal may do:

- chat — always on
- **mod** — ban, timeout, delete, pin in twitch and kick rooms; chat modes, shield, polls, lists and held messages in twitch rooms (`/modtools`)
- **account** — your dms, whispers, notes on people, pins, mention hits and pinned emotes

the mod log (`/modlog`) names the mod on each action. kick says who. twitch does once the mod log watch is on for that room, and this terminal starts it for each open twitch room you moderate (renewed every 25 minutes; a room that is not yours is skipped, quietly).
it needs a heatsync login that ticked moderate and the `modlog` grant from the site's mod log tab.

the same frame adds the unbans and lifted timeouts twitch's chat never shows, as rows of their own (`tab` in the filter picks `unban`).

run it again any time to change the ticks. with an account login, sends go through heatsync.org and it wins over a login made without one.
youtube sends only with this login, once youtube is linked and posting allowed on heatsync.org: the first send that finds it unlinked opens one google consent for both. an already linked youtube asks google once more for posting (google asks for a new permission on its own screen).

## privacy

- reading chat needs no account.
- no analytics, no telemetry. it talks to heatsync.org, the chat platforms (twitch's api only with a twitch login: your emotes, and what you ask of it, a follow import or a mod action), the emote providers' image servers and 7tv's live feed.
- 7tv's live feed: a room's 7tv emotes change the moment its editors change them (a line says who did what), and a chatter's own 7tv emotes draw on their lines. it tells 7tv which rooms are open, never who you are. `personal_emotes=off` (or `E` in the app) stops the second.
- a line sent with a twitch or kick login files its emote picks with heatsync.org first (a hello, once a day, when it has none) and carries the answer on its end as a few characters that draw as nothing. that is how other heatsync apps draw your emotes. `share_emotes=off` stops both.
- tab on a word asks heatsync.org which emotes carry it: that one word, with no login attached. `emote_search=off` (or `s` in the app) stops it, and tab then knows only the emotes already here.
- the word you pause on (a quarter second, the caret on it) is looked up on heatsync.org as you type, to make tab instant: the same word to the same place, no login, no name, never a word you keep typing. `search_while_typing=off` (or `tab` on the `emote_search` row) looks up only on tab.
- the `:` list does the same for a `:word` of three letters or more, after a tenth of a second: what heatsync.org knows joins the end of the list, so no row moves under the pick. never in the emoji-only list; `emote_search=off` and `search_while_typing=off` stop it too.
- the server keeps a looked-up word only as an hour-long cache entry, tied to no one.
- with `holiday_emotes_first` on, in october and december, tab also asks heatsync.org for the season's own picture of the emote names the list shows: the season and those names, no login, never while you type. `holiday_emotes_first=off` (or `/holiday` in the app) stops it.
- a twitch line that comes with bits (a cheer) asks heatsync.org once for that room's cheer pictures: the room's name, no login. the pictures are twitch's own, fetched from its image host (d3aqoihi2n8ty8.cloudfront.net). nothing is asked in the demo or for a line with no bits.
- with a twitch login made in the terminal, opening a twitch room asks twitch's own api (api.twitch.tv) once for the emotes you may use there: your subs and the room's follower emotes. the login's token goes to twitch and nowhere else, and the answer is kept for the run.
- a twitch login made long ago needs `heatsync-tui login twitch` again, for the emote permission, and the app says so once. with only a heatsync account, heatsync.org is asked instead, with that room's number. nothing is asked with neither login or in the demo.
- an `@name` in a twitch line that nobody in the room has spoken as is looked up once, in the background and never while you type, on twitch's public chat-colour lookup (gql.twitch.tv), the call the went-live rows make. only the login goes; the answer is kept for the run.
- a twitch room's own mod and vip badge art, when the streamer made some, comes from heatsync.org (the room's name, no login), then from frankerfacez's image host (cdn.frankerfacez.com). nothing about you is sent.
- the chatters on screen are looked up on heatsync.org in small batches, no login attached: their id (for paints, badges and the plus mark) and a twitch chatter's login (for the heat bar). `heat_bars=off` stops the logins.
- a chatter whose 7tv name paint is a picture has it read once from 7tv's own image server (cdn.7tv.app), never while you type: its colours become the name's gradient. nothing about you is sent, and one picture serves everyone who wears it. `seventv_paints=off` reads none.
- a name paint draws in 24-bit colour, in the nearest of 256 on a 256-colour terminal, and not at all on the linux console (8 colours), where the name keeps its plain colour.
- the names of the twitch and kick channels you have open go to heatsync.org every 90 seconds (and a moment after you open one), no login attached, so a live one gets a ● on its tab. nothing is asked in the demo.
- `community_mutes=on` (off by default) asks heatsync.org every ten minutes which names many people muted in each twitch and kick channel you have open: the channel's name, no login. those names' lines are hidden there. nothing is asked in the demo.
- `chat_logs=on` (off by default) saves every live line of every open channel on this machine, one file a day: `logs/<platform>/<channel>/<yyyy-mm-dd>.log` in the settings folder (`~/.config/heatsync`), owner-only. nothing is sent anywhere; read one with `less`.
- link previews (on by default, as in the other apps; `link_previews=off` or `S` streamer mode turns them off) ask heatsync.org for the title of the first https link of each line on screen. the link goes to heatsync.org and nowhere else, so the page it points to never sees you.
- with link previews on, a link to one line of heatsync's chat logs (`heatsync.org/search/logs/…?m=`) draws the line itself: who said what, where and when.
- with link previews on, a youtube link (watch, youtu.be, shorts, live) also draws the video's picture under its line (up to 8 rows, play mark) on kitty, sixel, iterm and the linux console. heatsync.org fetches it, so youtube never sees you. a text-only terminal keeps just the link.
- inside tmux's own sixel a video's picture comes last: it only takes a picture the emotes and badges on screen have left over, else the line shows just its link.
- a downloaded copy asks heatsync.org once a day for the newest version number and sends nothing else (`update_check=off` in the config stops it). a copy from a package manager never asks.
- `update` downloads from github and installs nothing unless the release's `SHA256SUMS` is signed with the heatsync release key, then checks the file against that list. a file somebody else put on the release page is refused.
- a `.deb`, `.rpm` or `.apk` from the releases page asks the same way, once a day. it has no repository, so `update` prints the line that fetches the newest file instead of replacing it.
- signing in with a code tells heatsync.org this machine's name, so the approve page can say which terminal is asking.
- a login stays on this machine, readable by you only. end it with `logout`, or revoke an account login any time on heatsync.org. more: [heatsync.org/legal/privacy](https://heatsync.org/legal/privacy).

## build

```sh
cargo build --release
cargo test --workspace
```

## more

[changelog](https://github.com/mellen9999/heatsync-tui/blob/main/CHANGELOG.md) · [contributing](https://github.com/mellen9999/heatsync-tui/blob/main/CONTRIBUTING.md) · [security](https://github.com/mellen9999/heatsync-tui/blob/main/SECURITY.md)

MIT · [trademark](https://github.com/mellen9999/heatsync-tui/blob/main/TRADEMARK.md) — not affiliated with twitch, kick, youtube, 7tv, bttv or ffz.

the licences of the open-source code inside it: `heatsync-tui --licenses`, or the file `tui/THIRD-PARTY-NOTICES.txt` (it is also beside LICENSE in every package).
