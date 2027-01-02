# changelog

what changed in each release, newest first. the release workflow copies the section for a tag into the github release notes, so every `## x.y.z` heading needs a matching tag.

## 0.20.31 - 2027-01-02

### login

- nothing about a login changes: no login, token or saved file is read differently, rewritten or moved, and nobody is signed out

### emotes

- the widest an emote may get is 96 css px like the site's, three blocks' height, not eight cells: a 3:1 emote like hiii is whole in any cell size
- the block is the unit, not the device pixel: a 32px emote fills it in any cell size and a 20px one is 20/32 of it. a terminal cannot report a display scale, so native px no longer draw as raw device px
- one word for a favorite: `f` says favorite in the emote list as in the menu (it said pin), and the lines say added to and removed from favorites, or couldn't save your favorites, in 34 languages
- a favorite follows its emote's new word, in its place: a rename here or on the account from any app
- favorites sync with the account: a machine meeting an account with no list, or one it never saw, sends its pins up (nothing lost), a pin made elsewhere arrives live, a record goes up with the account's own fields only, and a refused save is sent again
- the emote menu's footer names only what works on the emote it points at: rename and remove for one of yours, save for one that is not

### chat

- the reply line wears no heatsync plus mark after the quoted name; the name keeps its paint
- a platform logo on a filled row sits on a black square like the desktop's, and frankerfacez's badges show beside the others (`third_party_badges=off` never asks)

## 0.20.30 - 2027-01-01

### login

- nothing about a login changes: no login, token or saved file is read differently, rewritten or moved, and nobody is signed out. the new account data this release reads (the channels you hid, the emote set counter) is held in memory only

### emotes

- an emote you remove on the site or another device leaves your emote list at once, with no restart. after a reconnect the list is read once, decided by the account's emote set counter, not on every comeback. a name a chatter's set no longer holds keeps its picture on the lines they said while they held it
- an emote smaller than its block draws at its own 1x size, centred, in the cells its pixels need, never stretched up, as on the site; the block keeps its row height
- a season copy you picked in the box stops being a pick when its season ends, so a box left open over new year's midnight sends the plain word. an empty answer from the season route is plain
- `f` in the emote menu pins or unpins the emote: the same favorites the emote list keeps
- the emote menu knows a saved picture the room draws at another size: `x` no longer says you don't have it

### the message box

- an emote in the draft is back inside the bar at its word, the bar still on the last row, on foot, xterm, contour, wezterm, iterm2 and mlterm (mode 8452, set once and given back on exit, suspend and panic). tmux drawing sixel itself and unchecked terminals keep the lifted box
- in tmux with passthrough on, the input bar's picture goes around tmux onto the bar, so the bar stays on the last row and the lifted bar shows the draft whole. without passthrough a status line says to set `allow-passthrough on`
- an emote standing in the bar in tmux is no longer written again on every key: the picture is drawn again only when its cells, its place or a redraw change it, so it stops flashing while you type
- tab reaches every name the tab has seen, not the newest 50: older names follow a bare word's emotes, and `@` offers them all

### chat

- a channel you hid on your account (the phone's or the site's "hide events from") draws no went-live, switched, offline, raid or hot-chat line here, in its own tab or any other, and its rows already drawn leave. signed out, this machine's own list does the same

### under the hood

- a beta build prints the commit it was built from

## 0.20.29 - 2026-12-31

### login

- a login made in another terminal (`heatsync-tui login`, `login twitch`, `login kick`) reaches the running app within a second or two, no restart, on windows too: twitch's connection dials again with the new token, kick sends with it from the next line, the heatsync socket signs in again. tabs, scrollback, the box and settings stay, and one row says you signed in to that platform as your name. a login file that is missing, cut, unreadable or half written changes nothing and never signs anyone out
- nothing about a login changes: a login made before this keeps working and is never signed out, and no login file or setting is rewritten or moved. the one saved file with a new shape is the pinned emotes file (below); one from before is read whole
- a reply to a locked thread says "this thread is locked" in your language

### chat

- a hot chatter wears a heat emoji before the name in place of the heat bar: ⚡ from 10, 🌡️ from 100, 🌶️ from 500, 🌋 from 2000, on the 7-day heat (a star a level on the linux console). the setting keeps its key, `heat_bars`; its label says badges
- a went-live or switched row reads `switched — game` like a go-live, in the darker yellow; a go-live and the switch into its game are one row, live or from the scrollback, in either order, and a real switch still shows. both rows wear the same badges
- the source label on an emote is a solid plate in the source's colour with black text, in the message box and the emote menu footer, as on the extension and desktop app
- a dm or group dm line wears no platform mark in a merged chat tab: it lives on heatsync alone
- a channel's own mod badge sits on the mod green square and its vip badge on black, in every picture tier and inside tmux
- platform logos draw inside tmux's own sixel, and the youtube logo draws on every youtube line: the line's video, else the tab's live video, else the channel page. only a line with none keeps `[Y]`
- a youtube member's badge draws as the channel's member picture, taken from the line that carries it; the letter until then
- an animated 7tv picture paint moves in the terminal as in the extension, following `animate_paints`, only while on screen, 8 steps a second, and keys never wait on it
- a link ending in a `#fragment` stays one whole link; a tag with a host-shaped tail is a tag, not a link
- the tour is three cards that each teach something: the live list, how to chat with no heatsync account, the line picker and the mention alert. the empty follows line signed out leads with `o` for who's live

### emotes

- `:word` searches every emote heatsync knows, not only the room's, yours and the globals: after a 100ms rest (3+ letters) the search tab uses is asked, and what it finds joins the end of the list with its own picture. the pick never moves
- an emoji in a chat line is a picture as tall as an emote on kitty, sixel and iterm2 terminals, not a small glyph. an overlay on an emoji or an emote stays one picture. on the linux console an emoji in the message box is a picture two rows tall, and `emoji_size 1x` keeps it on the text row
- an overlay emote like RainTime lies on an emoji, and a screen with no pictures keeps the overlay words of a stack as typed: `Praying RainTime` reads in full, the text tier says the overlay after the base
- a chatter's heatsync emotes are fetched even when their colour was heard first: RainTime and fog0 no longer stay words on their lines, or yours
- the echo of a line you sent draws its emote picture at once, not the word until the picture lands
- a just-uploaded emote is read from our own server when the cdn copy is not there yet, and asked for again at 2s, 5s, 15s, 45s, then slower for 15 minutes

### the message box

- `i` on a merged tab no longer moves the bar up a line and leaves a gap under it: sixel and tmux keep the send chips' letters, and the bar always owns the last row
- an emote in the draft no longer leaves a blank row under the bar: on sixel, tmux and iterm2 the box stands one row taller, the picture a row above and the words dim under it
- a struck send chip says why in the status line: not logged in, or youtube not live right now
- a send that youtube refuses is a red ✗ row every time, with youtube's own reason when it gives one (cleaned, one line, cut short), also when no stand-in is left. a send refused because the account is not linked says so every time, not only the first

### no restart, no refresh

- an emote change in an open room is read again within seconds (the 5 minute read stays as the fallback)
- a long run asks for a newer version every 6 hours, not only at start; a failed ask keeps the footer word it had
- the mouse setting takes effect at once: clicks are asked for or given back the moment it flips
- a pushed whole-row update to a feed row moves its heat as well as its text

### pinned emotes

- a pin never says full: past the limit the one used longest ago quietly drops. the account keeps its 32 newest, this machine keeps up to 300 with when each was last used. the pinned emotes file is written in that longer form the next time a pin changes; a file from before is read whole, none lost

## 0.20.28 - 2026-12-30

### logins and settings

- nothing about a login changes: a login made before this keeps working and is never signed out, and no saved file is rewritten or moved. a settings file from before reads the same; the one retired row, `inline_dm`, is ignored where it stands (a whisper or dm is always a row now)
- the settings screen runs page by page like the extension, language under system, gift subs and channel point redeems named as everywhere else
- `animate_paints` switches name paint motion off, as in the extension

### chat

- twitch, kick and youtube draw as their own logos in place of `[T]` `[K]` `[Y]` where the terminal draws pictures, a send to several chats wears each chat's logo, and `[H]` is gone. youtube's icon shows only on a line with a valid video, and a click on it opens the video
- a send wears the logo of each chat the server names, a bare count draws the one chat the row was seen in, and the message box's twitch and kick chips are logos where pictures draw
- a click on a send chip sends to that channel alone; ctrl or shift + click adds or takes one out (mouse on)
- heatsync name paints move and sit on their scene (gradient slide, hue, breath, glint, sparkle, ripple, flicker, neon, type, glitch, the backdrop's twinkling weather), 8 frames a second only while a moving paint is on screen and the window is in front, keys always first
- a live line lands at the bottom in arrival order whatever time its platform stamped it, in a merged twitch and kick tab too. a youtube poll comes out a line at a time at the gaps youtube stamped
- a `/me` line has no colon after the name, live, as you send it and from the scrollback
- the line you just sent wears your paint at once; a tag or an `@name` someone spoke as wears their colour and paint; a plus member's `H` stands after their name on the reply row
- a reply's context row reads `↪ @name`; the time on a striped row is the lighter gray; a go-live title's `#tags` sit on the black cutout; chat is exploding is a plain yellow volcano line
- a streamer's own ffz mod and vip badge art stands in for twitch's; a line from another room wears its own room's badge pictures
- a streamer's own mod badge sits on the mod green square, and their vip badge on black, as on twitch and in the extension, in every picture tier and inside tmux
- tab on a channel emote draws the picture, not a square: the open room's emotes are built at idle with the globals
- a file that flips every 20ms is drawn every 20ms
- a went-live title draws its emotes at chat size: the streamer's own room and the globals, never the open tab's
- under tmux's sixel cap emotes take the pictures first and badge pictures go to the newest four lines; a youtube link in a lively room or a history line still gets its still
- a room with no emotes is an answer, not "can't reach heatsync, retrying"; a signed-out kick or youtube room says read-only
- the type-a-message card of the tour says how to start sending (`q`, then `heatsync-tui login twitch`, no account), in all 34 languages

### person card

- follow on twitch, follow on kick and subscribe on youtube on a person's card: plain links to their own page, nothing sent anywhere. a followers-only refusal names the page to follow on

### follows and rows

- paste a `/kickfollows` line to add those kick channels to the follow list kept on this machine: never sent to a room, never removes a follow
- a channel you follow by name only (twitch or kick, no heatsync account) gets went-live and switched-to rows in every mode, and `/follow` on a name heatsync does not know keeps it by name; `/unfollow` takes it off. the list starts empty, is kept on this machine and a login never takes it off
- a twitch login reads twitch's live list every 30s, not 90s, and a category set before a channel goes live comes as a switched-to row, ahead of the go-live
- one stream start is one row: a go-live another platform tells inside ten minutes adds its mark to the row already drawn
- a switch to the game a channel was already on is no row; two go-lives of one read come in the order the streams started
- a followed streamer's row wears twitch's own chat colour and badges

### kick

- a followers-only refusal says how long to have followed (`followers-only mode: you need to have followed for 6 minutes`); no minimum known keeps the follow-the-channel words

## 0.20.27 - 2026-12-29

### login

- one login covers everything. `heatsync-tui login twitch` asks twitch once for chat, whispers, who you follow and every mod tool; `login kick` asks for chat and the two mod permissions. `login twitch mod`, `login twitch whispers` and `login kick mod` still work and run the same login
- a login made before this keeps working and is never signed out: chat, sending and reconnecting need nothing new. nothing opens a page by itself. when twitch says a login holds less, one line says so once a run and names `heatsync-tui login twitch`, and a feature that needs a missing permission (whispers, mod tools, follows) says so when you use it. `heatsync-tui status` says how many a login still lacks. the only page the app opens is the one you ask for with `I` (import follows)
- a new twitch login asks to read who you follow from the start, no second approval

### person card

- the card wears the name's colour or paint, as the extension's does, with its meta in dim gray
- its labels, headings, pronouns, age, followers and seen counts are white; only the follow and type rows keep a tone

### chat

- nothing waits by the message box for esc any more: what the app says is a dim row in the tab on screen, a question stays only while it stands, and a sent line or a followed channel's news no longer says itself twice. opening the whispers tab leaves nothing yellow by the box
- the empty message box says the desktop app's words: banned and timed out in full, the whisper and feed hints lead with the commands everyone knows
- history lines look like live ones: a first message wears its label and purple fill, a highlighted message and a `/me` line draw as they do live, and a sender's plus mark, badges and paint show on load. the plus mark sits right against the role badges
- went-live and switched-to rows come for followed channels with no heatsync account (from twitch itself after `import follows`, else from the follows kept here), name the game, and a switch is cyan and a go-live green. a heatsync login reads its account's live list too
- your name pings only on lines of its own platform: your twitch name on twitch, kick on kick, youtube on youtube, in merged tabs too
- name paints that are pictures draw as a gradient from their colours, 7tv repeats and ellipses match css, and a name inside a line's words wears that chatter's paint. 256-colour terminals get indexed gradients, tmux's rgb answer counts as truecolor
- a `#tag` in a line is plain magenta as the site draws it. a cheered line stays a plain line with its art, a timeout reads `timed out for 10m`, a kick gift `gifted 100 kicks`, and a first message reads `first message in this channel`, as on the site
- the `:` list leads with emoji and tab takes its first row. a picked "emotes first" is kept
- a restart reopens up to 50 tabs, a join past the socket's 50 rooms says so in its tab, and a tab label draws its channel name in lowercase
- one wheel notch is one tab, and the message box sits on the window's last rows in every mode, with no empty row above or under it
- a youtube chip is struck through while its channel is not on air, and a youtube leg that is not live says so in dim gray
- reset is the first item on the settings screen. a line's menu hides what cannot work for you: your own line, a key with no login, the streamer's line

### fixed

- a line typed while there is no connection (a socket that is down, a machine that slept, twitch out of reach) is refused where you can see it and its words come back to the box, never sent late and never twice
- a kick line with no heatsync login and no kick sign-in no longer says `sent (via ext)`; it says how to log in. a youtube send the server turns down asks to log in on that row only
- a full name book forgets the names heard longest ago, not an arbitrary quarter, so a person whose lines were still on screen no longer turns plain
- a reply aimed at you draws its context row white on the red fill, and the row of a reply you just sent already shows who it answers
- a chatter seen only in loaded history is heard, so their name in a later line is bold in their colour. a sender's whole heatsync emote set is held, not its first 64
- the mentions tab holds only the lines that mention you: went-live and switched-to rows stay in chat, from the server, from the follows this machine polls and from a joined room. `h` on one of those rows in a chat tab hides that channel's events
- the yellow cell at the left of a chatter's first line since you opened the app is gone, and so is the blank cell a merged tab kept for it before `[T]`; the purple first-message row and its tag stay

## 0.20.26 - 2026-12-27

### chat

- a line that pings you ends its name in a plain white `:` on the red row, in place of the blue bar that read as a purple rectangle. the keys screen drops the bar's line
- twitch whispers read and send with a twitch login alone, no heatsync account. `heatsync-tui login twitch whispers` asks twitch for the one extra permission (add `mod` for the mod permissions too), and the whispers tab says which part needs which login and the command that fixes it. heatsync dms still need a heatsync login
- twitch keeps no whisper history, so the tab shows whispers from now on, and says so when twitch ends the whisper connection or the first connect has to retry

### fixed

- the bottom row drops its green connected dot: connected shows only the count, and while chat is not connected yet it says so in yellow
- an update check waits out a new file that is briefly busy instead of calling the update broken

## 0.20.25 - 2026-12-27

### chat

- the chat looks like the desktop app: bold tab labels with a white line after each, no platform letter on tabs or the box, an orange [H] on lines sent through heatsync, the plus mark before the name, bold @names, a yellow left edge on a chatter's first line, and a reply's own @name dropped
- the message box is the desktop app's: no tag, no prompt, type to chat while it is empty, a bar cursor while typing (block in vi normal and on the console), wrapped over up to four rows growing upward, with n/limit near the cap
- [h] marks one message sent to two or more chats; [t], [k] and [y] stay the chat a line is in, signed in or not
- a chatter's first line since you opened the app keeps its : and says so in yellow, in place of the thin ▏ that read as a stray |
- a first line's yellow edge gets its own cell before the platform tag in a merged tab, so [T] is never covered and every row stays aligned
- a live tab's mark is red, the on-air light; connected and done stay green
- a youtube tab wears the live mark while its feed is connected, and loses it when the stream ends, is not live or chat goes off
- your own youtube handle pings you, with or without the @, in any case
- link previews are on by default, as in the desktop app and the extension: a youtube link draws its still under the line, last in the picture budget. `link_previews=off` or streamer mode turns them off
- a followed channel's first-game switch lands in the open tabs, and the hot-chat callout reads as the extension's

### tabs

- the mentions tab and the whispers tab are open from the first run, in this order: feed, whispers, mentions. each opens once per install, and an x on it keeps it closed. with no heatsync login the empty whispers tab says what fills it and the command that starts it
- a tab keeps 1000 lines, as the desktop app does, not 200: a merged tab's catch-up after a 90 second drop is about 340 lines, and the oldest twitch and kick lines of the gap fell off
- a chat taken out of a tab stays out after a restart, and on every device when signed in; a streamer's linked chats never fill it back in, and naming it again clears it

### fixed

- a reconnect drops no line it was told of: a youtube replay lands by its time, and the cap trims the oldest by time
- a line with no sender id gets the id the name was seen with, so backfilled rows keep the sender's paint, plus mark, badges and emote set
- signed out of heatsync with only a kick or twitch sign-in made here, an untouched tab sends to the feed that can send instead of bouncing off twitch, and youtube never takes the default
- a youtube send with no heatsync login says to log in, in place of looking sent
- the youtube copy of a reply opens with the @name it answers, once; an answer another platform carries no longer reads @@name
- inside tmux, the pictures of a frame leave in one passthrough: foot measured 42% fewer, and the console's too

## 0.20.24 - 2026-12-26

### fixed

- inside tmux, a line's badges are one picture, so history keeps its badges instead of falling back to letters; the picture cap follows tmux's own image limit
- one tmux open in foot and on a linux console: pictures draw for whichever one tmux is showing, whichever the app was started in
- on the console inside tmux, emotes on a zebra row sit on the row's own gray from the first frame, and coming back to the window sets the colours again
- the feed tab's login code leads its line, so a narrow window cuts the address and not the code; pressing I again while it waits shows the code again

## 0.20.23 - 2026-12-26

### chat

- tab is instant: the globals, your own emotes and the ones you send most load their pictures in the background soon after start, so a first tab on kappa draws the picture at once. nothing is searched or loaded while you type, and a picture that failed to load in the background never stops a line from drawing it
- fetched emote pictures are kept on disk, sixteen fetch at once, and each is drawn as it lands
- a whisper you send shows in the chat you sent it from as `you ► name`, in cyan; the whispers tab reads `name ► you` on one that came to you

### fixed

- whisper, dm and group lines are never saved to the up-arrow history, and plain whisper words come back only in the whispers tab. an old history file is emptied once, so your up-arrow history starts empty once after this update
- a youtube tab says its status once per spell, not again on every reconnect
- a season copy picked with tab is only that line's pick; the plain emote beside it is what gets saved, and a `/w` `/dm` `/r` line reads no room
- a line sent to twitch and kick at once is one row, even when the clock ticks over a second between the two sends

## 0.20.22 - 2026-12-25

### chat

- an active heatsync plus member wears heatsync's badge in place of the flame, its colour stepping with how long they have been subbed
- `/vod` replays a twitch vod's chat in a tab, in time
- × closes the prediction row: a click on it or `X` hides that prediction
- an emote's source word names what the picture really is: heatsync only when heatsync hosts it, none when nothing says

### settings

- fewer rows that say more: one clock row (off, 24h, 24h+seconds, 12h, 12h+seconds), one `event_yt` row for the five youtube paid events, `community_mutes` takes its threshold (off, 10 to 250) and `emote_search` takes `search_while_typing` (off, tab, typing)
- the color row goes: `--color` and `NO_COLOR` cover it. saved settings still load, and `/set` still takes the old names

### fixed

- `logout` with no platform word logs out of everything on this machine, one line per login ended

## 0.20.21 - 2026-12-24

### feed

- the empty follows tab brings your twitch follows in on `I` (or `/feed import`): twitch asks you first, then the tab fills with no restart. no heatsync account needed
- with no twitch login on this machine, `I` says so and how to log in. with nobody on this machine's list, the empty tab says that and names the import

### no account

- the mod panel works with no heatsync account: this machine's twitch login runs chat modes, shield, announce, polls, predictions, vip, mod, blocked terms, shoutout and raid, asking for each permission the first time it is used
- tags, saved posts, undo, redo, removed emotes and named sets work with no login. each is kept on this machine and moves to the account when you log in

### kick

- sign-out goes through heatsync, so the kick login really ends

### fixed

- a chat spike row no longer links to the moment's page, as on the site and the extension
- the poll switch drops its old 'polls are not read yet' note: polls are read now

## 0.20.20 - 2026-12-24

### follow

- a new heatsync follow also gives the same streamer's kick or twitch page when they linked one, at the end of the line that says you follow them

### chat

- a whisper or dm never draws a channel's emotes, in the whispers tab or copied into a chat tab, so a plain "hey" stays text
- a whisper or dm's words are cyan in the whispers tab too, and a link in them is white and underlined

## 0.20.19 - 2026-12-23

### feed

- the feed opens on the people you follow, never every post on the site. an empty list says so and points at `/feed hot` and `/feed new`, and a live post joins it only from someone you follow

### chat

- tab: the word you pause on is looked up while you type, so tab answers at once. `search_while_typing=off` looks it up only on tab
- an emote someone picked for their line is on it the first time it draws

## 0.20.18 - 2026-12-23

### chat

- signed out, your saved emotes stay on this machine: save, rename, remove and import work with no login. a code (`hsl1`) moves the list to another machine, and the first time you sign in it asks once before bringing the list to your account
- a whisper or dm row reads `name ► you: words` with the big solid arrow again, and a group line still names its group. in the whispers tab the tags read `[whisper ► bob]` and `[DM ► cat]`
- a `/me` sent from the terminal keeps its action wrapper in the room, where it had turned into the plain word ACTION
- tab: the pictures for the next matches load before you press tab, so each tab shows at once

### docs

- the readme no longer mentions a cap on your saved emotes

## 0.20.17 - 2026-12-22

### chat

- a post made with no login can be edited and deleted from the machine that made it. its owner key is kept in `~/.config/heatsync/post-tickets` (owner only), `e` and `d` work on it, the line menu offers them with no login, `/feed mine` lists this machine's posts, and the status line says only this machine can
- a hype train's level and percent re-word its one line in place, and a twitch shoutout is an olive line (a hype switch and a raids switch turn them off)
- a whisper or dm that comes in is a cyan row in the chat on screen, always, never a desktop notification. the bell and the title count stay. a copy of one has its link white and underlined
- tab completion puts your pinned emotes first, like the picker and the site
- a block, a ping rule or a name change from another device reaches the terminal live, not at the next reconnect

### login

- mod tools work with only the device twitch or kick login: the first mod action asks for the mod permission (`login twitch mod` or `login kick mod`), then bans, timeouts, unbans, deletes and `/nuke` go straight to the platform. with no login at all a mod command says how to log in
- `heatsync-tui import follows` reads who you follow on twitch with the device login. it asks only then, for one extra permission, a no leaves it as it was, and nothing is kept on heatsync

### report

- report a feed post or a person with no login too, every reason, queue only

## 0.20.16 - 2026-12-21

### chat

- the not-live and stream-ended row has no leading mark, its words start the row

### console

- inside tmux, badges draw as pictures again, on the newest lines first; a line past tmux's 20-picture cap keeps its emotes and wears its badges as letters
- a wide overlay on a narrow emote keeps its whole width, centred over the emote, in chat and in the box
- a text emoji with a variation selector (❤️ 🏳️‍🌈) no longer pushes the rest of its line one column right or leaves a stray letter behind on the next tab

### update

- a `.deb`, `.rpm` or `.apk` update is checked against the release's signed list of sums before it is offered

## 0.20.15 - 2026-12-21

### chat

- `/gif` finds a gif in heatsync's library; enter puts its link in the box, no login
- `/trending` lists the people with the most heat on heatsync into the tab
- `@` lists the lines that said your name while you were away; enter opens the room log, opening marks them seen
- `U` on the whispers tab marks every dm read
- a heatsync chat-log link draws the line it names under its row, behind the link previews switch
- kick: an unban, a room mode change and a raid in are rows of their own, the raid under the raid switch
- tab takes the highlighted row of the `:emoji` list, like enter does

### mod log

- the twitch mod-log watch starts itself for the open rooms you mod

### console

- emoji in a line are twice as big, as tall as an emote; `emoji_size=1x` in settings brings the small size back
- a reply's quote line draws its emoji as pictures
- a reply aimed at you keeps its quote line dim on black, not white on red
- the look follows the terminal tmux is attached to: reattach from foot and the striped rows stop flashing

### box

- an emote in the message box no longer scrolls the screen up a row on sixel terminals (foot, tmux); switching tmux windows and back no longer leaves the screen scrambled

## 0.20.14 - 2026-12-20

### chat

- settings you change on the `s` screen save to your account, and the six account settings the tui never read now work: ban confirm, ban reasons, link previews, emote motion, pronouns and 7tv paints
- the emote list has the site's `here` chip
- a merged tab's message box has a chip per channel: `alt+shift+1` to `6` flips one in or out
- a send that is refused, held or dropped names the channel it happened on, not the platform's first
- `!` on a chat line reports that person through their card; the line menu has a report row
- twitch gif lines draw the gif where the caption was
- `s` then `f` opens the follow-events checklist: every channel you follow with a box for its went-live, game and offline lines, and the games a game switch shows for. it saves to your account

### mod log

- the mod log names the moderator, on kick and twitch
- an unban or a lifted timeout is a row of its own

### console

- a chatter's sub flair, chatterino badge and 7tv badge draw as pictures beside the room's badges, a blank slot until they are built

## 0.20.13 - 2026-12-20

### chat

- followed people's feed posts (and your own) show inline in chat: [OP] red, [RE] cyan, the thread starter's [OP] magenta. the account's inlineNotifs map (op, mop, re, dm) sets what shows
- the `o` picker is vi-modal: full vi editing of the name, `i` `a` `I` `A` to type, esc clears then closes
- the vi message box treats a drawn emote and its overlays as one unit: h l w b e step over it, x s dw take it whole
- the key row shows `p watch` while the tab is live; the readme intro mentions `p`

### console

- the name marks are a plain white `:`
- with zebra on, a reply's quote line sits off the stripe
- emote pictures sit on the real stripe or fill colour, no grey square around them
- the heatsync flame and a picked heatsync badge draw as pictures, the ascii mark holding the place until built

## 0.20.12 - 2026-12-20

### chat

- a bare youtube name follows the channel
- picking or joining a channel opens every account the streamer holds (twitch, kick, youtube); a leg you take out stays out
- the feed tab is on by default, left of whispers, and can post signed out
- no heat bar across the top of the chat; the tab bar ends with the yellow lines a minute
- kick reads kick, not kk; tab names use T, K and Y
- the key row names v (lines) when there is a line to pick

### emotes

- emotes draw in the message box, overlays stack on emoji, the tab list shows the pictures and where each emote comes from
- your own sub emotes draw on the line you just sent
- animated webp trails fixed

### console

- tmux on the linux console counts as the console: 8 colours, ascii marks, real yellow, magenta [T], copy through tmux, a hint when tmux hides focus
- all 16 console colours, and heatsync's own palette while it runs
- /watch and p play the stream: a window on a desktop, full colour at the top of the chat on the linux console

## 0.20.11 - 2026-12-20

### chat

- hype train rows are on by default, like redeems; the switch keeps its settings row
- a connected streamer's twitch polls and predictions draw as notes in their room, each behind its own event switch
- youtube: jewel gifts and giving donations (an anonymous one too), polls and room mode changes draw as notes, and a banned viewer's lines are struck out
- heat has five levels like the site: spark 10, warm 100, hot 500, blowing up 2000; the tab's heat bar fills at blowing up
- a kick redeem's typed words follow its cost, like the site's redeem line
- a regex rule runs by the site's engine: what it refuses matches nothing
- /erase opens the page that removes your messages from the public archive, /account opens the account settings
- a typed channel, name or date stays one piece of its archive address

## 0.20.10 - 2026-12-18

### chat

- the message cursor's action words are bold in the action's colour
- copy is green
- mute, block, whisper, time out and ban the sender of a line from the v cursor and the user card
- a settings save on a busy disk no longer freezes the app
- the message box's vi keys
- holiday emotes first fetches the season's own picture of a name
- a cheer is drawn as twitch's art
- on windows the line times are in local time
- the typed line stays put when a reply shows after it
- closing the terminal window ends the app by itself, not by abort
- an idle screen writes nothing
- if no thread can be had for the writer, the save is written in place
- the windows build compiles again
- the /emote help line names what the command does now
- NO_COLOR, --color <when> and a color setting
- the unknown-command line teaches //word, and /help lists the rule
- every stream event has its switch
- the flame draws on a kick or youtube chatter who uses heatsync
- five more twitch notices draw as their event, and a kick ban or timeout names the moderator
- a twitch chatter's heat draws as a bar before their name
- a link's title can draw under its line
- v p hides one chatter's name paint on this machine, v p again shows it
- the stream-event switches are the shared hermesEvents ones
- /color and /clip, and status says when a login predates the mod panel
- a panic after the terminal is gone no longer aborts, and a closed terminal's stderr is kept so a red run says why
- a twitch or kick line sent through a heatsync login files its emote picks with it (emote_refs), off with share_emotes=off, never on youtube
- kick's broadcaster, moderator, vip, og, founder, staff and sub gifter badges are pictures
- /shrug, /tableflip and /unflip, and /me goes out right on every door
- /cmd
- --help shows the one-tab form
- the panic hook cleans what it writes to the terminal
- notes and your own commands can no longer be wiped by a size cap or a second app
- a command name that repeats in the shared file keeps its first line, as the desktop app reads it
- a person who left the public archive is told so, not that their log failed to load
- / in a person's log searches everything they said
- the colour map's five new ids
- a first-run tour walks a new install through the keys
- with no tab open the box shows what you type and its lists no longer crash the app
- enter on a line opens its menu
- W dms whoever said a line and @ puts their name in the box
- ctrl+k searches the whole archive in the app, and enter on a line opens its room's log there
- a /block made here is filed on the heatsync account
- a chatter's first line this session wears a yellow edge
- a removed line goes grey, not struck through
- counts and a visual range in the message cursor
- f puts a letter on every link and name on screen
- /lclear (/lc) empties the tab on screen for you only
- /clearsent forgets the lines up and down bring back
- /set <setting> [value] changes a setting by its config name
- /status says the tab's twitch channel in one line
- i in the message cursor puts the line's words into the box
- C in the message cursor copies the whole reply thread
- Q on a chat line starts a feed post that quotes it
- a hidden paint rides the account
- f1 and ctrl+/ open the key list
- live_sort setting puts the hottest streams first in o and top
- /category browses what is live by category
- a video link plays in mpv when mpv and yt-dlp are installed
- /people finds heatsync profiles by name
- /registry names a streamer's channels on the other platforms
- a chat spike line links its moment page
- /summary shows a tab's stream stats, the recap once it ends
- /feedback opens heatsync's feedback board
- chat_logs saves each channel's live chat to day files on this machine

### emotes

- :skull offers the emoji, in the `:` list and on tab
- another heatsync user's fresh pick draws as the picture on their line, and an emote unblocked on another device stops being hidden here
- /emotes is the list of what you can use here, with pins and recents
- e in the message cursor opens a menu for the emotes on the line
- /emote import <channel> takes a streamer's 7tv, bttv and ffz emotes into yours, and /emote undo takes it back
- your sub and follower emotes join the offer in a twitch room
- a pin made in the terminal reaches your heatsync account
- your kick channels past the twentieth are asked, and a check that got no answer says so
- a channel the server could not check is not called offline
- a heatsync sender's emotes draw on their first line even when the server's cache lacked them
- a sender's heatsync emote set is used only from hosts that serve emotes
- the sender-set time gates saturate
- the twitch login the sub-emote ask holds prints [REDACTED] for its token in a debug print
- flagged emotes follow the viewer's own switches like the other apps
- your saved emote sets in the terminal
- the emote menu's action words wear the map's colours
- the : list takes the account's order
- a lone emoji with a 0 after it is drawn as the emoji
- an emoji laid on an emoji is a stack
- a name ending in 0 asks the search for the name without it
- tab's emote search asks heatsync's own uploads too
- the terminal saves and deletes emote sets
- a picture that failed to load is asked for again the moment another picture loads
- turning an adult emote category on asks "are you 18 or older?" first
- * in the o list opens every live follow at once
- a chat-only twitch login gets its sub emotes from the sets twitch names it
- animate_emotes=off holds animated emotes on their first frame
- show heatsync emotes and suggest your heatsync emotes are two switches
- a room's 7tv emotes change the moment its editors change them, and the room says so
- o on a heatsync emote opens its page on heatsync.org

### feed

- a feed post carries the emotes its words are
- upvote, save, react and report a feed post from the terminal
- /note and /delnote
- P on a line in the v cursor pins it for the whole room, /unpin takes it down
- a profile id for a note is an allowlist of letters, digits, underscore, dash and colon, 64 at most
- a note fetch that lands after you typed /note or /delnote no longer puts the older note back
- quote a post
- /saved lists the posts you saved
- a post that quotes another shows the quoted author and first line under it
- follow the feed's tags from the terminal
- opening a post's replies counts one click on it, once a minute
- **bold** and *underlined* words in a post draw bold and underlined
- L on a post copies the post's own page
- replies and mentions that came while the app was closed are said at start
- your own post can be edited and deleted
- /pinned lists the posts heatsync's admins pinned
- hide anonymous posts is a switch
- /feed hot, new, following or #tag shows that view of the feed
- /feed mine lists your own posts
- /feed search finds the posts that say some words
- /feed @name lists the posts that mention a person

### dms and whispers

- a dm sent from the site's dm page shows live, a deleted dm is struck, and a dm sent again after a failure is stored once
- enter on a mention goes to its line in the room, not just the room
- the whispers tab can be read back past the newest 8 conversations and 15 lines each
- a group dm is the group's and your own dm from the site draws
- U on the whispers tab marks every whisper read, on the person's other devices too
- a dm thread you read here is read on your other devices
- a dm being typed shows as typing to the other side
- the whispers tab says who is typing to you
- r on your own whisper or dm answers the person it went to in every language
- w on the whispers tab lists your conversations and enter opens one
- your own dm can be deleted
- /group starts a group dm and sends to one
- a dm or whisper can show as a row in the chat on screen

### mod

- a reason typed after /ban or /timeout is sent
- ban, unban, timeout and delete work in a kick room
- chat modes from the box
- /shield, /warn, /announce and /shoutout (/so) from the box
- /vip, /unvip, /mod and /unmod from the box
- polls and predictions from the box
- /blocked, /unbanrequests, /chatters list screens and /automod
- /held, the messages automod is holding, allow or deny
- /modtools, one list of every mod tool (key M), shield and automod live
- a kick-only login says kick's mod tools need the heatsync login
- the mod panel's refusal says to log in again and tick moderate
- a timeout or ban shows in the message box with the time left
- enter on a mod tools row never changes anything at once
- /resolveprediction names the outcome and the room before it pays out
- the held list keeps the cursor on the same message when another mod settles a row above it, when a hold lands under a typed filter, and on a refresh
- the held list keeps its newest 500 messages and works out what shows once per draw
- everything the panel shows from outside goes through the app's sanitiser
- a ban, timeout, unban or delete says the room and the platform it ran on
- the panel starts no second call while one is out
- a twitch timeout or ban locks your box only when it names your twitch login
- a timeout a mod lifted early no longer holds your sends to the old end time
- P asks before it pins for the whole room
- /pin and /unpin in a mentions, feed, whispers or modlog tab are refused and send nothing
- / on the mod log tab narrows by word and action like the site's filter
- kick not answering says so
- a removal the relay replays from over two minutes back is struck through and no new row
- a timeout of you the relay replays runs from when it was given
- a ban of you is said for an hour from when it was given, then the box is quiet
- delete, time out and ban on youtube
- /nuke <term> [seconds] deletes the recent lines that say it
- /banreason keeps quick ban reasons; a ban asks with them and a digit picks one

### tabs and settings

- a channel going live rings
- the user card's copy name and copy link are bold in the copy colour, as the message cursor's actions are
- tabs can follow the heatsync account
- the flame, the first-message tag and the platform bar each have a switch
- the tab number and the letter badges follow the heatsync account
- case-insensitive emotes and the timeout fold each have a switch, and a live timeout finally folds
- the timestamp can count seconds
- /alert lists your word alerts
- h on a person's card reads everything they have said from the archive, newest first, a page at a time
- /importsettings reads the extension's or the site's settings file and /exportsettings writes one both can read
- /importsettings reads its file off the screen's thread with the size cap on the read itself, and in the demo it says nothing was saved
- the title flash follows the account's mentionTitleFlash
- tabs you open or close here go to your account's list
- /alert add, pause, resume and del
- the tab bar's place follows the account's tabPosition
- the filter rules are one list with the account's chatFilterRules
- the usage line is short enough to sit beside a draft on an 80 column row in every language
- r on a card reports the person to heatsync's moderators
- a rule deleted on the account stays deleted at every terminal start
- the routes, paths and pace for telling the account what the terminal did
- /alert try <word> | <a line> says whether an alert would catch that line, before you add it
- a live channel's tab wears a ●
- /rule notify <number> on|off makes a highlight rule ping
- a switch for the tab light on stream events
- /importsettings takes a chatterino, ffz, bttv or 7tv file's highlights and hidden words as rules
- R puts every setting back to its default, after a yes
- s opens the person's chat stats page
- C clips the room from a user card
- community mutes hide people many others muted in that channel
- /subscribe opens the streamer's subscribe page
- /only shows one platform's lines in a merged tab

### kick and youtube

- lines a room said while the connection was down come back when it does
- a line to a youtube tab sends with a heatsync login
- a youtube chatter's role badges draw
- a refused kick line says why
- a verified kick chatter shows the verified tick
- a kick room's missed lines come back after a socket drop
- a kick room's last day of subs, gifts and kicks lines is there when you open the tab
- a line the relay resent after a drop is history, it never rings
- a refused line is read by the shared case list
- a refusal that says how long to wait is told with the number

### login

- a login the server ended is dropped and said so, not retried forever
- a server's own error words can no longer read as a dead login
- a login made before the newest approve wording says the server's own sentence on every route that asks again, never logs out, never retries

## 0.20.9 - 2026-12-17

### emotes

- tab searches every emote heatsync knows (7tv, bttv, ffz), as the site, the extension and the desktop app do. `4shr` + tab is `4Shrug` in a room that does not have it. what the room, you and the globals have still comes first; finds follow, your spelling then the most carried, and join the `L` list too
- a find you send draws as a picture for other heatsync apps: with a twitch or kick login it rides the line's emote picks, with a heatsync login it is added to your emotes
- the word you press tab on goes to heatsync.org with no login attached. nothing is asked while you type. `emote_search=off` (or `s` in the app) stops it
- finds follow the same content rule as every emote in the terminal: a flagged one is never offered

### message box

- while you type, the shell's line keys work: ctrl-w takes the word before the cursor, ctrl-u everything before it, ctrl-k everything after it, ctrl-a and ctrl-e go to the ends, ctrl-h is backspace (for terminals that send it). before, a ctrl key did nothing in the box
- up and down bring back the lines you sent without leaving insert mode (esc then `k` and `j` still do)
- a character typed with AltGr on windows (ctrl and alt together: `@` `{` `[` on many layouts) is typed in the box, as it already was outside it

### said plainly

- the readme's privacy list names 7tv's live feed: with a twitch tab open the app tells 7tv which twitch rooms are open, to draw chatters' own 7tv emotes (`personal_emotes=off` stops it). it had said the app only talks to heatsync.org, the chat platforms and image servers. it also says a code login sends this machine's name
- `--help` and the arch package no longer call it heat-sorted: tabs stay in the order you open them
- the readme says mod tools are for twitch rooms, that `v` `d` is a mod's delete, and which of your account's things are kept in step both ways (follows, mutes, no-pings) and which are only read (blocks, ten settings)

## 0.20.8 - 2026-12-17

### fixes

- tab puts one space after the emote or name it picked, so the next word does not run into it (`PogUgg`). tab again swaps the pick and keeps the space
- in tmux 3.4 and newer, which keeps sixel pictures itself, a moving emote jumped back a frame every time a line of chat arrived: tmux drew its own older copy over the animation and it stayed until the next frame. the app now draws the current frame again right behind tmux. what is left: tmux's own status line refresh shows its copy for one frame
- the bottom row said `live` on every tab once chat was connected, which read as "this stream is live". connected is now the green dot and the channel count; a feed that is not there yet still gets its word
- `heatsync-tui status` with no heatsync login said only that. it names all three logins (heatsync, twitch, kick): who is logged in, and the command that logs each in or out

## 0.20.7 - 2026-12-17

### security

- `heatsync-tui update` installs nothing unless the release is signed with the heatsync release key. before, it checked the download against the release's own `SHA256SUMS`: that says the file is the one on the release page, not that the page is ours. the signature covers the version as well, so an older signed release cannot stand in for a newer one. the check starts with updates made by this version; 0.20.6 and older had none to make
- a release whose signature is not up yet (it is added a few minutes after a release) says so and to try again later, and changes nothing
- the crates the app is built from are checked against the RustSec advisory database on every change, every week, and before a release (`scripts/audit.sh`)

### command line

- `heatsync-tui log`, `search` and `top` called the program `heatsync` in their usage line, in every language. they say `heatsync-tui`
- an option the program does not know (`--verison`) shows the usage under the error, not the error alone
- in a terminal that cannot draw (`TERM=dumb`) the program says so in one line and exits, as it does when its output is piped

## 0.20.6 - 2026-12-16

### packaging

- the arch package builds again. 0.20.5 had a test that read a file from outside the crate, so the AUR build, which runs the tests from the crates.io download, stopped there; 0.20.5 was never pushed to the AUR. every other install of 0.20.5 was unaffected, and 0.20.6 changes nothing in the app itself
- the tests now run from the packed crate before every release and in CI (`scripts/packaged-test.sh`)

## 0.20.5 - 2026-12-16

### privacy

- `share_emotes=off` (the `s` screen, or the config file): a line sent with a twitch or kick login leaves exactly as typed and heatsync.org is asked nothing. on, the default, is what the app always did: the line's emote picks are filed first so other heatsync apps draw them and your name wears the mark
- `login twitch` and `login kick` say that up front, with how to turn it off. the note used to end "heatsync keeps nothing", which was true of the login and not of a send

### language

- the app now follows your computer's language only into a language a person has read over, like the website and the browser extension. today that is english alone, so a computer set to another language shows english until that language is signed off. a language you pick yourself (`heatsync-tui lang de`, or the language row in settings) is always used

### keys

- the key row at the bottom says `s settings`, not `s cfg`. the key is the same. an 80 column terminal still shows every hint; narrower, `q quit` goes first, then `s settings`

### licences

- `heatsync-tui --licenses` prints the licences of the open-source code inside the app. the same list, `tui/THIRD-PARTY-NOTICES.txt`, is in the repo and beside LICENSE in every `.deb`, `.rpm`, `.apk` and arch package

## 0.20.4 - 2026-12-15

### new

- on a narrow terminal the bottom row gives up the channel count (`· 6 ch`) before any key hint, so a few more hints fit. the state word and its dot stay
- the key row at the bottom lists `s cfg` (settings) just before `? keys`, in the tab view. on a narrow terminal `q quit` goes first, then `s cfg`

### fixed

- on the bare linux console an emoji draws as its picture, from the system's colour emoji font (noto color emoji), in the two cells it always took, not as a white block. flags, skin tones, keycaps and joined ones (families, jobs) included; on a big line it grows like an emote. with no such font, pictures off, or a sequence the font lacks, it is a dim `::` in the same two cells, and `heatsync-tui diag` says which font is used or how to get one

## 0.20.3 - 2026-12-15

### new

- every release has a `.deb` (debian 12 or newer, ubuntu 22.04 or newer), an `.rpm` (fedora, opensuse) and an `.apk` (alpine), for 64-bit pc and arm boards (the `.apk` is pc only). the README has the one line for each. they hold the release's own binary and come with no repository
- a copy installed from one of those asks for the newest version once a day like a downloaded one, and `heatsync-tui update` prints the exact line that fetches and installs the newest file (the package manager owns the installed one, so it isn't replaced in place)

## 0.20.2 - 2026-12-14

### new

- a dm you send carries the emotes its words are (yours, then the globals), and a dm you read draws the ones that came with it, live and in its history, as on the site, the extension and the desktop app. a twitch whisper stays text: twitch carries nothing else
- what you change elsewhere shows up with no restart: your own emote adds, removals and refreshes, changes to your site settings (a toggle made here stays), emotes blocked from another device, and a mod's warning with its reason on the status line. when the connection comes back it reads your mutes, no-pings, blocks, settings, blocked emotes, follows and emotes again

### fixes

- a whisper or dm you send shows up in the whispers tab at once, and one you send from the site or your other device shows up there too, once, for anyone the tab already knows (a stranger waits for the next history read)
- youtube's `[Y]` is plain white, as on the site: youtube's red is its trade dress, which no one may borrow
- in the manage list `x` reads remove, not leave
- the docs and code comments match the code, and every doc link resolves

## 0.20.1 - 2026-12-13

### fixes

- `heatsync-tui update` works: the downloaded version no longer deletes itself while its version is checked, which made every update stop at "can't put the new file in place" with nothing changed

## 0.20.0 - 2026-12-13

### new

- `s` opens a settings screen: every option in one list under plain headers (chat, hide, tabs, pings, this app), each with what it does in a line. `j`/`k` move, `enter` or `space` flips or cycles a row, `h`/`l` step it, `/` filters by name, `esc` closes. a change applies at once and is saved in the config with your comments and unknown keys left as they were. a value the file holds that this version can't read shows its default and says so; a value that follows your heatsync account is marked `(synced)`, and changing it here stays on this machine
- a downloaded copy keeps itself current: once a day it asks heatsync.org for the newest version, the footer says `0.20.1 is out · heatsync-tui update` when there is one, and `heatsync-tui update` fetches it, checks it against the release's `SHA256SUMS` and the version it says it is, and swaps it in. a copy from a package manager never asks, and `update` names its manager's command. `update_check=off` in the config stops the asking

### heatsync-core

- `EmoteSet::room_get`, `People::next_expiry` and `seasons::season_of_tags` are gone: nothing called them (the server sends an emote's season itself)

## 0.19.0 - 2026-12-13

`heatsync-core` moves to 0.19.0 with it (channel addresses, emote tickets and history emotes, youtube emoji, more invisible characters stripped).

### new

- a ready-made binary for macs with apple silicon, in each release and for `cargo binstall`
- a twitch or kick channel address works wherever a channel name does: `heatsync-tui https://www.twitch.tv/streamer_one`, `kick.com/streamer_one` or a popout chat page, on the command line, typed or pasted into the `o` box, and to `log`, `search` and `probe`
- `heatsync-tui top [n]` lists the n busiest live channels on twitch, kick and youtube (25 unless given), each with the name that opens it. `top` used to be another name for `hot`, whose number is hours; `hot` stays the hottest heatsync posts
- emotes someone picked while sending from heatsync signed out (the extension or this app) show as pictures on their line, as they do on the site, and their name wears the heatsync mark
- youtube: its own emoji and a channel's member emoji show as pictures instead of `:shortcut:` text, and a heatsync user's emotes show on youtube lines as they do on twitch and kick
- the chat history a tab opens with shows each name in the colour it was said in (not one made up from the name), on twitch the sub emotes people used from other channels as pictures, and a reply shows what it answers above it, as live

### fixes

- changing a setting in the app edits only that line of your config: your comments, blank lines, order, and keys this version doesn't know stay as you wrote them
- inside tmux an emote no longer disappears when a line next to it changes
- inside tmux the emotes you are typing (the preview and the `:` list) share tmux's picture limit with the chat, so older chat pictures don't drop out while you type
- kick: the chat history a tab opens with shows its emotes as pictures, not as `[emote:…]` codes, and a reply's quote or a pinned message names them instead of showing the code
- the `o` list keeps a youtube stream the site knows only by its channel: picking it joins whatever that channel has live, and shows the channel's name instead of its id
- a youtube tab opened by channel id (as the `o` list opens them) starts with its recent chat, like twitch and kick tabs
- the `o` list shows stream titles and names without control or text-direction characters
- `search` reads on past days that hold no match instead of stopping at the first one, so a word said last week is found; on a terminal it shows how far back it has looked, its rows carry the date, and when it stops before the oldest day it says how far back it got
- chat text loses the arabic letter mark, unicode line and paragraph breaks and the other invisible format characters, as it already lost the text-direction overrides
- `log`, `search` and `hot` print chat text without the control characters a chatter could type into it
- `log`, `search`, `top` and the other printing commands end quietly when piped into something that stops reading (`| head`), instead of printing a panic about a broken pipe
- `log <channel>` with no date prints the channel's newest lines
- a channel name that can be no channel (`streamer_one!`, another site's address) is refused with "not a channel" instead of opening a tab that never fills; `#streamer_one`, as irc writes it, is `streamer_one`
- youtube: a tab opened by video or channel id is labelled with the channel's name once the stream says it, and "connected" shows once with the name and title (not a bare line and then a second one); a new title on the same stream updates that line. a tab opened by @handle no longer drops the line that names the stream
- a picture that failed to load (a network blip, a laptop waking) is asked for again after 20 seconds, then 2 and 10 minutes, instead of staying a word for the whole session, and the global emotes are asked for again when the first ask finds none
- a `kill` or a closed window in the moment the app takes the screen no longer leaves the terminal raw and on the other screen
- a badge with no picture in that channel shows its letter without an empty gap after it
- an emote keeps the space before it instead of touching the word it follows
- signed out on a narrow terminal, the footer keeps `? keys` and the connection dot: the "not logged in" note gets shorter instead, never cutting the login command in half
- renaming a tab's channel refuses a name that can be no channel (instead of saving a dead tab), takes a pasted address (pasting one replaces the old name), and a `+` inside a pasted address's query no longer adds a second channel; `twitch.tv/team/…`, `/dashboard` and other site pages are no channel, and an embedded chat's address (`twitch.tv/embed/streamer_one/chat`) is its channel
- `log`, `search`, `hot` and `top` fail with the reason when the output can't be written (a full disk) instead of stopping quietly as if done; `log twitch.tv/streamer_one` stays on twitch
- youtube stream titles and channel names in the `o` list and `top` read as written: `q&a`, not `q&amp;a`
- a name or title cut short in the `o` list or `top` always ends in `…`, also beside a wide character or an accent, and never runs a column past the edge
- the line left above your prompt after quitting no longer says "connecting to 1 channels" (or 0 on a first run); one hidden channel moved to your account is said as one

### speed

- about half the cpu on a busy chat: names are looked up instead of searched, and the release build is optimized for speed (the binary is 2.4MB bigger). a quiet chat with a moving emote now costs only the emote's frames
- the pictures kept in memory are capped at 48MB as well as by count, so a big font on a big screen can't run memory into the hundreds of MB; on kitty and ghostty each picture is held once instead of twice
- about a third less memory over a long run on linux: the threads that fetch and decode pictures share two heaps, and their big buffers go back to the system when freed
- emote pictures and badges show up about twice as fast when a chat opens: eight downloads run at once instead of four, the ones at the bottom of the screen go first, and the decoding still uses at most four cores

## 0.18.2 - 2026-12-12

`heatsync-core` moves to 0.18.2 with it (one new locale key only).

### fixes

- a follow, a hidden channel or a noted mute that could not be saved says so
- a kick line that timed out may still have gone through: it stays in the chat and the status bar says so, instead of "not sent" and the words coming back for a double post
- start-up no longer waits on a slow heatsync renewal: after 4 seconds it goes on with the login it has and renews next time
- a login turned down on one thread forgets only its own file, never a newer login another terminal saved; reading the login never waits on a renewal, and two at once ask once

## 0.18.1 - 2026-12-12

`heatsync-core` moves to 0.18.1 with it (new locale keys only).

### fixes

- settings, history and the mentions log are saved whole or not at all (a crash mid-save no longer leaves half a file). a settings file this app can't read is left as it is and the status line says so, instead of being treated as empty and saved over. a save that fails says so
- a save through a link (a dotfiles folder, stow) writes the file the link points at and keeps the link
- a paste lands in the box as text: it never sends a line or runs a key
- in normal mode a letter with ctrl or alt is not the plain key: ctrl-x no longer closes the tab, ctrl-q no longer quits. ctrl-u and ctrl-d still scroll, and altgr still types
- a /w, /dm or feed post that fails puts your words back in the box
- /timeout past 14 days says the limit instead of quietly becoming ten minutes
- a refused kick or youtube send is marked on the tab that has the line waiting, not the tab you're looking at
- a hand-edited `channels=` line with more than fits (8 tabs, 6 channels each) opens the first ones and says so
- stepping through a thread whose first line has scrolled away no longer crashes; a rebuilt mentions tab keeps the cursor on a real line
- `log` checks its channel and date and keeps to the platform you asked for; the last days of a year no longer read as "1y 12mo"
- tests and `--mock` never touch your real settings folder; the demo keeps no history

## 0.18.0 - 2026-12-12

`heatsync-core` moves to 0.18.0 with it (its api changed, below).

### fixes

- inside tmux no badge or emote goes missing: tmux keeps only 20 pictures, every pane together, and dropped the oldest. there badges are the coloured letters and the newest lines get the pictures; an older line shows its emotes as words
- inside tmux a picture no longer wipes the others on its row (the badge before it went when the next one was drawn)
- the 🔥 sits right against your badges, with one gap before your name
- a parked view, the read line and the message cursor keep their line when history lands in front, a filter switch re-judges the tab, or a send's stand-in row gives way. before, each re-judge slid them one line older, and in a freshly joined channel stepping off the history jumped to the oldest line
- a timeout, ban or clear in one room of a merged tab no longer strikes the same chatter's lines in the other rooms
- a yank whose clipboard tool fails tries the next one, then the terminal; the status says `osc52 sent` when only the terminal was asked. macos tries `pbcopy`, windows `clip`
- a mute line in the filters file whose time is damaged is left alone instead of becoming a mute that never ends; an account list row naming a platform this app does not know is left out instead of applying everywhere
- a picture that declares a huge canvas or thousands of frames is refused instead of eating memory
- a stuck tmux can't freeze the app: every question to tmux gives up after 0.4s, and after a resize tmux is asked once for the whole redraw, not once per picture
- the framebuffer tier draws 15-bit consoles right and leaves 8-bit palette consoles to text
- a very long word no longer breaks the line layout; a capped message's `…` stays inside the row
- the connection to heatsync and the twitch sender give up on a dial after 15s, notice a dead line (30s of silence for heatsync, 3 minutes for twitch) and reconnect; the wait between retries starts short again after a healthy session
- a line that fails partway through a batch of sends says not sent, along with every line after it; kick saying a line was not sent is a refusal
- logging out of twitch renews the login first and ends the fresh token, so a login whose token had already expired is still ended at twitch
- a heatsync login reply that could add a line of its own to the session file is refused; `[::1]` counts as this machine

### core api

- removed `Filters::judge` (nothing used it; `Filters::look` is the whole verdict). new: `Channel::remove_line`, `Channel::prepend`, `scroll::ORIGIN`. `Channel::seq` now starts at `scroll::ORIGIN` instead of 0, and `Channel::new` holds at least one line

## 0.17.0 - 2026-12-12

`heatsync-core` moves to 0.17.0 with it.

every picture mode was run in the real terminal and looked at: foot, kitty, ghostty, wezterm, xterm, mlterm and contour draw pictures; inside tmux foot, kitty, ghostty, wezterm and mlterm do; st, gnome terminal and alacritty keep names. the harness is `scripts/term-matrix`.

### new

- `emotes=names` in the config file keeps every emote a word on the line, whatever the terminal can draw (`emotes=pictures` or no line turns pictures back on). `heatsync-tui diag` says when it is the reason, and says so when the value is one it does not know
- a terminal that only calls itself `xterm` is asked once at start what it draws (a bounded wait, nothing left in the input). one that says sixel gets pictures (`xterm -ti vt340`, mlterm); one that says no, or says nothing, keeps the names. `diag` says what it heard
- sixel pictures keep their see-through pixels: the row's colour shows behind an emote instead of a black box

### fixes

- kitty and ghostty: text on a line with a picture was skipped, and old text showed through after a scroll. a picture is now one-column cells the screen diff can step over
- wezterm: pictures were drawn twice or a cell off, with old text beside them, and stood still. they are placed after the text like sixel, and they move
- inside tmux the terminal around it is read from what it answered tmux, so wezterm (plain `xterm-256color` there) gets pictures
- contour draws sixel, not kitty (it has no unicode placeholders, so a kitty picture was a row of empty boxes). around tmux it gets names, where its pictures landed over the status bar
- inside tmux the app no longer leaves `allow-passthrough on` on its pane: the pane's own value is put back on every way out, an early error included
- a terminal with no 24-bit colour never gets a 24-bit escape for a picture's background
- no dark ring around a sixel emote on a light theme, and no trail behind a moving one inside tmux
- inside tmux no cursor blinks in the top-left corner while pictures play: tmux shows it for every picture it passes on until the frame ends, so the pictures now go out after the frame's end
- an older line the archive kept without badges (your own in your channel too) wears the badges its chatter shows on their newest line in that history

## 0.16.0 - 2026-12-12

`heatsync-core` moves to 0.16.0 with it.

### new

- send chat with no heatsync account. `heatsync-tui login twitch` (or `kick`) shows a code, you sign in with the platform on any device, and the login stays on this machine. your lines go straight to the platform, and the login is renewed before it ends. `logout twitch` (or `kick`) forgets it
- a send with no heatsync login carries your emote picks, so other heatsync apps draw them on your line and your name wears the heatsync mark. if that can't be arranged in a moment, the line goes out plain
- hiding a followed channel's events works signed out, kept on this machine; `h` in that channel's chat tab brings them back, and the next heatsync login moves the list to your account
- a login command in a message reads with the name you ran the program as (`hs login`, `heatsync-tui login`)
- a kick line that kick turns down says so, instead of vanishing
- `heatsync-tui --mock` is a demo worth opening: three invented rooms (one tab merging the same room on twitch, kick and youtube), a pool of invented people, everyday chat that keeps coming, a sub and a raid now and then, and ten small emotes the program draws itself (three of them move). a line you type shows as yours with your emotes drawn, and nothing is sent. it makes no network connection. `--mock scene` adds the test tabs the old demo opened with
- `cargo binstall heatsync-tui` fetches the prebuilt binary for linux (glibc, musl, arm64) and windows

### changed

- `login kick` is now the no-account kick login. the account login is plain `login`, and `status` names the platform logins too
- the footer and the send errors say which login to make, and that no account is needed

### fixes

- in a sixel terminal like foot, typing an emote while chat scrolled left pieces of its preview picture up the chat. a scroll now wipes and redraws every picture outside the scrolled rows
- on windows the settings, the heatsync login and the platform logins now save: the folder is found through `%APPDATA%` when powershell or cmd set no `HOME`
- `login` over ssh or on a bare tty no longer starts a browser: with no graphical session the opener picked a text browser, which took the keys in the terminal the login was asking its question in. the address is printed either way, and whatever opens it is never handed the terminal
- on windows `login` opens the browser, as a link in chat already did
- `login twitch` / `login kick`: keys pressed while it waited are no longer read as the answer to "is that you?" (an early enter said no and ended the new login)

### security

- a login renewed in one terminal can no longer undo a logout or an account switch made in another: the renewal only saves over the login it replaces, and a logout stays logged out
- two terminals renewing at once take turns writing the token file, so a used-up refresh token is never saved back
- `logout kick` now ends the login at kick, not only on this machine, and says "logged out here" with where to end it by hand when kick can't be reached (it never says logged out when it could not)
- a login's renewal token only ever goes to the server that issued it, whatever `HEATSYNC_URL` says later. a login saved before this counts as heatsync.org
- `login twitch` and `login kick` ask "is that you? [y/N]" with the name that came back before saving, so someone who types your code first can't put their account into your terminal. a no ends that login at the platform and saves nothing. with no keyboard attached nothing is asked
- a clock running ahead no longer renews on every send: a token's end is counted from when the answer arrived, and a login is renewed on the clock at most once a minute
- line breaks and other control characters are taken out of what is sent to twitch, so pasted text can't start a second command on the connection

## 0.15.1 - 2026-12-11

`heatsync-core` moves to 0.15.1 with it.

### fixes

- a twitch emote you don't own stays plain text on your own line, the way twitch sends it
- the readme is down to the core: the full key and command lists live in the app

## 0.15.0 - 2026-12-10

`heatsync-core` moves to 0.15.0 with it.

### new

- a tab holds up to six channels, several of one platform. share links carry them (`t2:`, `k2:`), a row wears `[T2]` for the second twitch room, and a mod action acts in the room the row came from
- follow, mute and the feed work signed out. follows are kept on this machine and move to your account when you log in, and changes made signed out are noted for the account. `/op` and `/re` post as anonymous
- `Q` or `/quiet` mutes pings for one tab, `S` or `/streamer` turns on streamer mode
- `/nopings` and `/pings`: a person's lines still show but never ping you, synced with your account
- `h` on a followed channel's event line hides that channel's events
- your account's settings are read at login. read-only: the config file still wins
- a youtube room that has not gone live yet is a chat the tab is in, with its own status line
- a merged tab sends to one feed until you choose more, `ctrl+n` steps it, and a reply goes where its line came from
- a line pings you on a whole-word name in any script, with or without the `@`
- filter rules read regex, user, badge, message-type and expression rules, with channel scope, notify and sound
- the send limit counts kick by grapheme and byte, and turns red there
- the about screen says beta

### changed

- the ping bell is off by default, like twitch, 7tv and ffz. `A` turns it to away or always
- the stripe is off by default. `zebra=on` turns it on
- a line you send reads dim until every feed has answered
- a youtube tab reads its handle without the `@`, and the `·yt` mark says the platform

### fixes

- a flagged emote never draws or completes, and the word stays plain text. a flagged room emote holds its word, so a same-named global emote never draws in its place. when the flag status is unknown, the emote stays hidden
- emote tickets come off every line, including replies and history, so a word shows as the same emote everywhere
- colours are lowered to xterm-256 on terminals without truecolor
- updated dependencies for rustsec advisories 2026-0649, 2026-0650, 2026-0659, 2026-0592 and 2026-0594

## 0.14.1 - 2026-12-02

### new

- `/holiday` now leads with the holiday version of the name you typed, e.g. pepeXmas for pepe in december

## 0.14.0 - 2026-12-01

`heatsync-core` moves to 0.14.0 with it.

### new

- `/holiday` turns on holiday emotes first: in october and december, halloween and christmas emotes lead tab's list. the name you typed still comes first, and a word always shows as the same emote. off by default; `/holiday` again turns it off

### fixes

- one line sent to twitch, kick and youtube from any heatsync app is one row here, not one per platform. a youtube copy that comes in late joins its row too
- a line you send from here is one row on every other heatsync app and for everyone watching: each send carries one tag on every platform
- a tab you open later shows a past send as one row, and so does a room after the connection comes back

## 0.13.2 - 2026-12-01

`heatsync-core` moves to 0.13.2 with it.

### fixes

- on the bare linux console the heatsync flame next to a name was a grey block, because a console font has no emoji. there it is now a black `H` on yellow in the same three cells, so a line does not move. every other terminal keeps the flame

## 0.13.1 - 2026-12-01

`heatsync-core` moves to 0.13.1 with it.

### fixes

- the channel manager (`m`) and a left or right tab bar follow your cursor and your focused tab past the bottom of the pane. before, with more rooms than rows, the cursor or the open tab could sit out of sight
- `--mock` has a room with a wide name and cjk, emoji, combining-mark and right-to-left lines, so a sweep sees them

## 0.13.0 - 2026-11-30

`heatsync-core` moves to 0.13.0 with it.

### the mod log

- `/modlog` opens a tab with every ban, timeout, delete and chat clear in the twitch and kick rooms you have open: who, what, how long, with the clock time on each row (whatever `t` is set to). newest at the bottom, `j`/`k` and pgup/pgdn like any tab, `enter` goes to that row's room
- it lives for the session: a room keeps its newest 500, nothing is saved to disk. it does not show which mod did it, and not unbans: twitch does not send either to a plain chat connection
- it never keeps what a deleted line said, only who it was from

### moderating

- `/ban`, `/unban`, `/timeout` and `/delete` run on twitch as before. on kick and youtube they say plainly that mod tools are not in the terminal yet and send nothing

### fixes

- the tab bar keeps the focused tab in view: when the tabs run past the edge it shows whole tabs around yours with `‹` and `›` at a cut end. before, a focused tab past the edge could not be seen
- the footer says nothing about new lines when there are none (it read `-- 0 new --`)
- `--mock` no longer pours chat into the whispers tab, and opens a mod log tab with every kind of action

## 0.12.0 - 2026-11-30

`heatsync-core` moves to 0.12.0 with it.

### stream extras

- a twitch prediction is one row under the heat bar while bets are open or locked on the tab you are on: `prediction title · yes 62% vs no 38%` with the clock (or `locked`) at the right edge, then who won (or `refunded`) for 5 minutes. read only, the desktop app's words. polls are not shown: twitch has no public way to read them without a moderator login
- a line from the other channel of a twitch shared chat wears `[shared:otherchan]` before the name, the site's words (`[shared]` until the name is known). it shows on event rows today and on chat lines once the server sends the room
- when automod holds a line of yours for a mod, the row says `… automod is checking your message` and stays, instead of looking refused. your words are not put back in the box (it may still post, and a resend would post it twice). a mod letting it through says so on the status line; ten minutes of nothing says it was not posted because no mod let it through in time

### the cursor and fills

- the line under the message cursor is one white plate with black text on every row it takes, edge to edge: the mark, the name, the reply line, a wrapped row, an opened run. pictures stay pictures
- a filled row (a highlight, a sub, a raid, a first message) now runs to the right edge on every row, the way the grey stripe does, not just as far as its text
- a red timeout or ban row is never on the grey stripe, where red does not read

### fixes

- a picture on the line under the cursor no longer comes out half cut: it is drawn again when the cursor lands on or leaves its row
- the channel list says `whispers`, not `whispers·`
- `--mock` shows every kind of row the tui draws (pictures, a thread, a folded run, word rules, a muted line, a merged tab, a youtube channel not live) and stays offline: the user card and the `o` list are canned

## 0.11.1 - 2026-11-30

`heatsync-core` moves to 0.11.1 with it (no change in it).

### fixes

- closing the terminal ends the program. in 0.11.0 a closed window, a killed pane or a dropped ssh left `heatsync-tui` running with nothing to draw on, using a full cpu core until it was killed by hand, and a plain `kill` did not stop it. if you ran 0.11.0, look for leftovers once: `pgrep -x heatsync-tui`, then `kill -9 <number>` for any that has no window

## 0.11.0 - 2026-11-30

`heatsync-core` moves to 0.11.0 with it.

### quiet the noise

- `/hidebots` `/hidecmds` `/hidedupes` hide known bots, `!commands` and repeated lines. each again to undo; off by default (`hide_bots=on` `hide_cmds=on` `hide_dupes=on` in the config)
- people, same words as the desktop app: `/mute <user> [10m|2h|3d|perm]` strips their words for a while (the line, name and time stay), `/block <user>` removes them, `/hide <user>` hides them in this tab until you restart; `/unmute` `/unblock` `/unhide` undo, `/mutes` and `/blocks` list. kept in `~/.config/heatsync/filters`, the desktop app's file. your own lines are never touched
- logged in, your mutes follow your heatsync account: read at start, filed on every `/mute` and `/unmute`, and a mute made on another device lands while you chat. your account's blocks are read at start too
- word rules: `/rule add hide <word or phrase>` takes matching lines away, `/rule add highlight [colour] <word or phrase>` lights the line. `/rule` lists them, `/rule del|on|off|up|down <number>` edits. same file and format as the desktop app
- the emote commands moved to make room: `/blockemote`, `/unblockemote`, `/blockedemotes` (were `/block`, `/unblock`, `/blocked`)

### move around

- scroll back without the cursor: `pgup` `pgdn` a page, `ctrl+u` `ctrl+d` half a page, `g` the oldest line, `G` back to live. the footer counts the lines below
- a read line: a red rule where you stopped reading when you left the tab. `r` jumps to it, `R` clears it
- search the chat: `/` opens it (a word, or `@name`), the tab narrows to the matches, `n` `N` walk them, `esc` puts the view back
- a run of timeouts and bans folds into one row (`▸ 5 people timed out`); `enter` in the message cursor opens it
- `t` in the message cursor opens a reply's thread: the chain's lines only, new replies joining

### who is this

- `c` in the message cursor opens the sender's card: account age, how long they follow the channel, badges, how many lines the archive has, their last lines in this tab, and twitch pronouns beside the name. `/user <name>` (or `/u`) opens it from the box
- `Y` copies the sender's name and `L` the line's log link; `y` and `l` do the same on the card

### the box

- `:` lists emotes as you type, the room's own first, each with its picture where the terminal can show pictures. same keys as the `/` list
- a draft is kept per tab: parked when you leave, back when you return
- `/r <msg>` answers whoever whispered or dm'd you last

### the mouse

- off by default. `mouse=on` in the config: a click on a link opens it and a click on a name opens that person's card, where the terminal reports clicks. only press and release are asked for, never motion or drag. while it is on, hold shift to select text with a drag. the linux console is never asked

### youtube

- a youtube tab can be a channel: `yt:@handle` (or a channel url) follows the channel past one stream, says once when it is not live, asks again by itself and lights up when the next stream starts. `yt:<video id>` is still that one stream
- a youtube stream's pinned message reaches its tab

### fixes

- a `kill` or a closed pane gives the terminal back the way it found it
- a long message crossing the top of the pane shows its last rows instead of leaving blank rows there
- with the message cursor on the oldest lines the pane stays full: the lines under the cursor show, instead of one line in an empty pane
- a narrow terminal no longer cuts a footer hint mid-word: whole hints drop, `? keys` last, and a status line is never the one dropped
- a draft longer than the box scrolls with the cursor instead of running off the edge
- the columns of the manage list line up whatever the names' lengths
- a "highlight my message" line is white on its teal row, like every other filled row; it was drawn reversed on top of the fill, teal words on a white band

### tabs

- no more temporary tabs. `o` and `/open` open a tab that stays until you close it with `x`. before, a tab opened that way was a "temp" one: it went away on quit unless you pressed `s`, and opening a second one closed the first. `s` and `/keep` are gone

## 0.10.1 - 2026-11-30

`heatsync-core` moves to 0.10.1 with it (no change in it).

### the linux console

- names keep their colour on a bare console. 0.10.0 picked each console colour by plain distance, which sends most name colours to grey, and a bold grey is white: on a console without 24-bit colour most names looked like the words after them. the hue is read first now, so a violet name is blue and a salmon one is red, the same in both colour modes

## 0.10.0 - 2026-11-30

`heatsync-core` moves to 0.10.0 with it.

### how a line looks

- badges draw as their pictures, one row tall, wherever the terminal can show pictures (kitty, sixel, the linux console). twitch: every badge set of the room, the right subscriber tier included. kick: the subscriber tier your months earn. until a picture is ready its letter sits in the same space, so a line never moves. `badges=letters` keeps the letters and asks for nothing
- every other message sits on a gray stripe, pictures included. a message keeps its stripe as chat scrolls. `zebra=off` turns it off
- every name has a colour: a chatter who never picked one gets a steady colour made from the name, the same one the site and the desktop app show
- dark name colours are lifted until they read on black and on a stripe. `readable=off` keeps the raw colour
- a name tagged in chat text wears that chatter's colour: any `@name`, and a bare name of someone who has spoken in the tab (everyday words never count). the reply line and event text too
- links in chat are blue and underlined (white on a filled row)
- a new chatter's first-message ritual row is purple, hype train rows are olive, like the site
- on a filled row the name's black box never touches the left edge

### sending

- a line sent to several feeds of a merged tab is one row, with where each feed stands on it (`… out on kk`, `✗ refused on kk: slow mode`), instead of one row per feed

### tabs

- a temporary tab says `temp` on its label, `s keep` comes first in the footer, and opening one says so
- `o a+kick:b` and `/open a+kick:b` open one merged temp tab with every feed; a name that is not a channel is refused with a line
- the number after a tab name is now a setting, off by default like the site and the desktop app: `tab_counter=unread` counts new lines, `tab_counter=heat` shows how busy the room is, `#` switches between them. a tab with nothing new shows no number

### the linux console

- emotes no longer flash when a line arrives, and are no longer painted over other tmux windows, a zoomed pane or copy mode: pictures are drawn only while the pane is really on screen
- notification rows read again: a raid, sub or first-message row could show as an empty coloured bar (its name and words were the bar's own colour), and the red row for a line that names you had no red at all. every colour on the console is now one of its own sixteen, chosen by the tui, and text is never the colour of what it sits on
- stripes use the console's bright background; pictures on a stripe sit on the same gray

### fixes

- a tab opens with its recent chat again, twitch and youtube included. the tui asked the server for more rows than it gives, was refused, and said nothing; it now asks within the limit, and a history that could not be loaded says so
- a merged tab's history is in time order whichever feed answers first; before, the feed that answered last sat on top, so the newest lines could be scrolled out of sight. a replayed backlog (kick) lands at its real time too, not at "now"
- animated pictures repaint at most 30 times a second however many move
- a late answer from the terminal can no longer end the app
- the `?` help title says `keys` again and the `W` row has its own words; one text was written twice, so both showed the same line
- sixel pictures no longer smear over the tab bar when chat scrolls (foot)

## 0.9.0 - 2026-11-30

`heatsync-core` moves to 0.9.0 with it.

### commands

- typing `/` at the start of the box lists the commands above the box, narrowing as you type (names and other names both match). tab or the arrows move, enter fills the command in, esc closes. enter on a whole command that needs nothing runs it in one press
- `/help` prints every command into the tab, `/help <command>` explains one; both stay on your screen and are never sent
- a `/word` that is not a command (`/vip bob`, `/xyz`) is refused with a line and stays in the box, instead of posting to chat as text. `//word` still sends it on purpose

### pings

- a ping rings the terminal bell, at most once a second. `A` picks when: only while the terminal is not focused (default), always, or off
- while the terminal is not focused the window title reads `(3) heatsync`, counting pings, and the old title comes back when you return. `W` turns it off
- `D` asks the terminal for a desktop notification on a ping: who and where, plus the line. off by default, because not every terminal answers it (foot, ghostty, wezterm, kitty and iterm2 do). a whisper's words are never put in it
- only a line that just arrived counts. a backlog replayed when a tab opens or the connection comes back never rings
- inside tmux: `set -g focus-events on` for the away bell and the title, `set -g allow-passthrough on` for `D`

### links and time

- `o` in the message cursor (`v`) lists the links of a line, each with the host it opens, and enter opens the one you pick in your browser. only `http` and `https` open, and a host with letters from another alphabet is refused, so a lookalike never opens
- `H` switches the line stamps between 24h (`14:05`) and 12h (`2:05pm`)

## 0.8.0 - 2026-11-30

`heatsync-core` moves to 0.8.0 with it.

### sending

- text past what the platform takes turns red in the box as you type: 500 characters on twitch and kick, 200 on youtube. a merged tab uses the tightest of its platforms
- alt-enter in the box sends the newest refused line again, only to the platforms that refused it. a platform that already posted it is never sent twice, an older refused line with the same words is left alone, and a box holding the same words is emptied so enter can't post it again

### emotes

- `L` makes tab open the emote list above the box (off by default, kept in your config as `tab_opens_list=on`). tab or the arrows move, enter picks, esc closes. off, tab completes in place as before
- when a streamer adds, renames or removes an emote on heatsync, their open tabs draw the change within seconds, no restart. before, it took up to 5 minutes or `/emotes`

## 0.7.0 - 2026-11-29

`heatsync-core` moves to 0.7.0 with it.

### emotes

- a 7tv subscriber's personal emotes draw on their own twitch lines, over the room's emote of the same name. `E` turns them off and on (kept in your config); off sends nothing to 7tv. at most 500 chatters' sets are held, in memory only

## 0.6.1 - 2026-11-29

`heatsync-core` moves to 0.6.1 with it.

### sending

- a merged tab with a platform you're not logged in to says so once, then leaves that platform out quietly instead of a refused line on every send; it comes back once you're logged in. a real refusal still shows on its line

## 0.6.0 - 2026-11-28

`heatsync-core` moves to 0.6.0 with it.

### sending

- a merged tab sends your line to every platform it holds, not just the first. `ctrl+n` steps through all of them or one at a time, and `alt+t` / `alt+k` / `alt+y` flips twitch, kick or youtube in or out. the box tag shows where it goes
- a reply goes only to the platform the line you answered came from
- a line refused on a one-platform send comes back to the box, if you haven't typed anything since

### emotes

- tab offers each emote once: your saved copy of the room's emote no longer shows up a second time beside the room's

### feed

- an edited post carries a plain `*` after its tags

## 0.5.3 - 2026-11-28

### fixed

- the AUR package builds again: one test read the README from outside the published crate, so `paru -S heatsync-tui` stopped at its check step

## 0.5.2 - 2026-11-28

`heatsync-core` moves to 0.5.2 with it.

### emotes

- a bttv or ffz modifier (`w!`, `h!`, `p!` and the rest) binds like the extension: to the next emote if one is ahead, else the last one. the modifier's own picture never shows
- adding, removing, renaming, blocking and unblocking an emote say the same words as the site, the extension and the desktop app

### chat

- a heatsync user wears the 🔥 after their name; a badge they picked stands in for it, never both
- a line you send shows `…` until the platform echoes it, `✗` with the reason if it was refused, and `?` if nothing came back after 20s
- lines the app says about itself wear no platform mark

## 0.5.1 - 2026-11-26

`heatsync-core` moves to 0.5.1 with it.

### emotes

- big emote-only lines are off by default, as on the site, the extension and the desktop app: a big line takes 4 rows instead of 2. `B` turns them on, and the terminal remembers it

## 0.5.0 - 2026-11-26

`heatsync-core` moves to 0.5.0 with it.

### emotes

- a word draws the same emote here as on the site, the extension and the desktop app: the room's own emote wins its name, then a pick the sender shipped, then yours. one rule, tested against the site's own cases
- your heatsync emotes from the composer: `/emote add`, `/emote rm`, `/emote mv`, `/emote undo`, and `/emotes` for a list you can scroll
- tab lists each name once: the exact name first, then the room's emotes, your own, then globals. emotes you send often move up, kept on this machine only
- kick rooms send kick's own emotes, once you've used one there
- a youtube tab draws its channel's emotes
- a line of only emotes (1 to 5) draws them twice as big. `B` turns that off and on
- when 7tv, bttv or ffz answers badly, the emotes you had stay instead of vanishing, and the room is read again on its own

### keys

- `?` lists every key the chat view answers, one plain line each. it wraps to fit a phone-width terminal
- the readme said `j`/`k` scroll. they switch channel

### smaller

- newer ratatui, crossterm, ureq and tungstenite

## 0.4.1 - 2026-11-12

`heatsync-core` moves to 0.4.1 with it.

### chat

- kick bans, timeouts and deleted lines now show, the way twitch's do: the line is struck through and a ban or timeout gets its own row. before, kick removals never reached the terminal

## 0.4.0 - 2026-11-12

`heatsync-core` moves to 0.4.0 with it (its unused vi module is gone).

### language

- speaks the same 34 languages as the browser extension. it follows your system language, english when yours isn't there. `heatsync-tui lang` shows the list, `heatsync-tui lang de` picks one, `auto` goes back
- long text in wide scripts (chinese, japanese, korean) is cut by its width on screen, not its letter count

### chat

- one platform message is one row: a reconnect no longer draws a kick or youtube room's recent lines (and their pings) a second time, and a line from the history never repeats live. a real second gift with the same words still shows
- a chatter typing "Login authentication failed" (or twitch's welcome words) no longer ends your sends. only twitch's own lines count
- a broken or hostile emote image shows as its name instead of closing the app
- `heatsync-tui hot` says "nothing hot" when nothing is, instead of listing the newest posts with a heat of 0
- `/block` files a block the way the extension, desktop and chatterino do, so a block made in one hides the emote in all of them. blocks made by older versions still work

### smaller

- 21 fewer crates and no jpeg decoder (emotes are gif, webp and png). the linux framebuffer is drawn with two kernel calls instead of two crates

## 0.3.1 - 2026-11-09

### chat

- mod anniversaries get their own green row, including twitch's `modiversary` notice

## 0.3.0 - 2026-11-08

### chat

- emote order fixed: the channel's emote wins a name clash, and platform tokens beat same-name set emotes
- the streamer's own heatsync emotes render for everyone in their channel
- `/block <emote>` hides one exact emote, `/unblock` brings it back, `/blocked` lists them. `b` does it from the message cursor
- notification rows are filled, and your picked heatsync badge shows

### composer and keys

- tab-complete keeps case twins (both spellings stay, the one you typed leads, order is stable)
- `alt+1` to `alt+9` jump to a tab
- lines you sent are remembered across restarts

## 0.2.0 - 2026-11-08

everything since 0.1.1, the last version on crates.io. `heatsync-core` moves to 0.2.0 with it (the tui needs the new core). 0.1.2 was never published; its fixes are in here.

### log in with heatsync

- `heatsync-tui login` pairs the terminal with your heatsync account: it shows a code, you approve it on heatsync.org and tick what the terminal may do. the token is revocable and lives in `~/.config/heatsync` (mode 0600). no third-party token site any more
- sends, mod actions and the live socket go through heatsync.org. the terminal never holds a twitch or kick token
- optional ticks: **mod** (`/ban`, `/unban`, `/timeout`, `/delete` from the composer) and **account** (your dms, whispers and mention hits). run `login` again to change them
- login drops you into the chat ui and says what twitch still needs; `heatsync-tui logout` forgets the login
- twitch send feedback (notice rejections show up), and a duplicate-message bypass so a repeated line still sends
- mod deletes strike the line through with a tag (clearmsg, clearchat, youtube delete)

### new tabs and commands

- `/mentions`, `/feed`, `/whispers`: virtual tabs, pinned left, saved between runs. mentions holds everything that pinged you plus what your heatsync mention rules caught while you were away, and followed-channel go-lives as dim `[chan]` rows. feed is the live heatsync feed (post an OP, reply with `r`). whispers holds twitch whispers and heatsync dms
- `/w <user> <msg>` whisper, `/dm <user> <msg>` heatsync dm, `/op <text>` post to the feed, `/re <text>` reply to the newest OP. unknown names are looked up on heatsync and remembered
- `/open <channel>` (or `o`, the live-channel picker: following, yours, top live) looks at a stream in one temp tab, underlined and never saved. `/keep` or `s` keeps it
- `/sharelayout` (`/sl`) shares your tabs as a heatsync.org/m/ link, `/layout <link>` loads someone else's
- `v` message cursor: move over lines, `r` reply, `y` yank, `d` delete
- `P` hides the pinned message bar; `t` toggles timestamps

### chat

- merged tabs: one channel across twitch, kick and youtube, interleaved, with `[T]` `[K]` `[Y]` tags. any mix, any order, and a merged tab upgrades in place
- youtube live chat (read-only): `yt:<video id>` or a pasted url
- stream events in the chat: go-live and switched-to rows (naming the streamer, in their colour and paint), subs, gifts, raids, redeems, cheers, category changes, spikes and mod actions, with guards so a flapping stream can't wall the chat. a yellow tab level marks unseen events
- reply context rows, `/me`, first-message and highlight styling, announcement and milestone notices, room mode changes (slow, followers-only, emote-only, sub-only)
- role badges, name paints and heatsync profile colours; tab completion for emotes and chatters; a live preview row for a draft that has an emote in it
- post edits, account changes and follows apply live without a restart
- history loads when a tab opens; long messages wrap onto indented rows, capped at eight

### emotes

- global emotes: twitch, bttv, ffz and 7tv globals plus the unlocked pool, under every tab
- emote refs come with each message (heatsync, native twitch, kick), so the right emote draws
- modifier parity with the extension: per-layer effects, ffz motion, `tall`/`wide`, `c!#hex` tint, binding directions, glued suffixes
- the manage editor (`m`, then `e`, then `t`/`k`/`y`) edits any source of a merged tab

### terminal and tmux

- under tmux, sixel images queue after the text and re-send only when they change, and animated frames go around as passthrough, so tmux stops deleting and repainting every image each frame
- chat that moved up scrolls with a real terminal scroll, so images move with the text
- an emote's cells are erased before its pixels land, and the quantiser scales its sampling to the frame size
- repaints are throttled (4fps, 2fps while typing) so keys over mosh only repaint the input line
- ctrl-c exits clean outside the chat ui

### look

- the 8-colour ansi palette. chat text is plain white; bold is for names and headers
- tab unread state; the composer says read-only only when nothing can send

### speed

- the event loop drains chat and finished emote loads on every wake, fetches emotes the moment a line arrives and only wakes for animations that are on screen

## 0.1.1 - 2026-08-25

first real release: live twitch and kick chat, heat sorting, real emotes in the terminal, vim keys.
