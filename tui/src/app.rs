use crate::config::TabPos;
use crate::emote::fb::FbEmotes;
use crate::emote::render::EmoteStore;
use crate::net::ChatEvent;
use crate::paints::Paints;
use crate::{hsauth, kick, net, picker, twitch};
use heatsync_core::complete::Completion;
use heatsync_core::edit;
use heatsync_core::emote::EmoteSet;
use heatsync_core::room::RoomModes;
use heatsync_core::streamev::StreamEvents;
use heatsync_core::{mock, Channel, Platform};
use std::sync::mpsc::{Receiver, Sender};
use std::time::Instant;

/// feed source: offline synthetic, or the live relay thread.
pub(crate) enum Feed {
    Mock(mock::Driver),
    Live {
        rx: Receiver<ChatEvent>,
        start: Instant,
        connected: bool,
    },
}

/// which channel of a tab a slot edit works on.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Slot {
    /// the first channel of a platform (`t` `k` `y`): retype it, or add one when the tab has none.
    Of(Platform),
    /// the channel at this place in the tab (0 = the primary): retype it, empty takes it out.
    At(usize),
    /// one more channel, typed like the join prompt.
    New,
}

/// modes: switch channels in Normal, type a message in Insert, pick a live channel
/// in Pick, or manage channels rover-style in Manage. SlotPick/SlotEdit
/// are Manage sub-modes: pick one of a tab's channels (t/k/y, a number, or `+`), then retype it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum InputMode {
    Normal,
    Insert,
    Manage,
    /// e pressed in Manage — waiting for t/k/y, a number or `+` to choose which channel to edit.
    SlotPick,
    /// typing a new name for one channel of the row under the cursor, or a new channel to add.
    SlotEdit(Slot),
    /// the live-channel picker (`o`).
    Pick,
    /// the message cursor (`v`): move through scrollback, reply, yank, delete.
    Cursor,
    /// `/emotes`: your own heatsync emotes, a scrollable list.
    Emotes,
    /// `/`: typing a search of the chat (find.rs).
    Search,
    /// `?`: every key the chat view answers (keyhelp.rs), scrolled this far.
    Keys(usize),
    /// `c` in the message cursor: one person's card over the chat (card.rs).
    Card,
    /// `s`: every setting in one list (settings/).
    Settings,
    /// `f` on the `s` screen: which followed channels and games show their event lines (followevents.rs).
    FollowEvents,
    /// the first-run tour, and `/tour` (tour.rs).
    Tour,
    /// a moderator's list over the chat (panel/screen.rs).
    Panel,
    /// `/sets`: your saved emote sets, the star on each (setlist.rs).
    Sets,
    /// `w` on the whispers tab: your conversations, to open one (convos.rs).
    Convos,
    /// ctrl+k: the archive search (archive.rs).
    Archive,
}

/// a fetched pin for (platform, channel); `None` = the channel has none.
pub(crate) type PinMsg = (Platform, String, Option<heatsync_core::Pin>);

pub(crate) struct App {
    pub(crate) channels: Vec<Channel>,
    pub(crate) emotes: Vec<heatsync_core::tabsets::TabSets>, // index-aligned with channels
    /// the pooled global set (twitch + unlocked + bttv/ffz/7tv globals),
    /// merged under every channel set — channel emotes of the same name win.
    pub(crate) globals: EmoteSet,
    pub(crate) focus: usize,
    pub(crate) paused: bool,
    pub(crate) feed: Feed,
    /// youtube's polled batches, let out a line at a time (`heatsync_core::pace`)
    pub(crate) yt_pace: heatsync_core::pace::Pacer<heatsync_core::proto::ChatLine>,
    pub(crate) store: Option<EmoteStore>, // terminal graphics tier (sixel/kitty/…)
    pub(crate) fb: Option<FbEmotes>,      // bare-console framebuffer tier (TERM=linux)
    pub(crate) mode: InputMode,
    pub(crate) input: String,
    /// the composer: a vi line editor with its own insert/normal modes.
    pub(crate) line: edit::Line,
    /// what was typed in the tabs not on screen.
    pub(crate) drafts: crate::drafts::Drafts,
    /// a question waiting for its key, or a list's own footer line. everything else the app says is a row in
    /// the tab on screen (statusrow.rs), never a line by the box that waits for esc.
    pub(crate) status: Option<String>,
    pub(crate) said: crate::statusrow::Said,
    pub(crate) out: Option<net::Tx>, // outbound channel to the live WS thread
    pub(crate) twitch_tx: Option<std::sync::mpsc::Sender<twitch::Ask>>, // direct twitch sender
    /// the platform logins made here (`login twitch|kick`): what mod actions run on when there is no heatsync login.
    pub(crate) twitch_src: Option<std::sync::Arc<crate::grant::Source>>,
    pub(crate) kick_src: Option<std::sync::Arc<crate::grant::Source>>,
    // what the sender has to say back: NOTICE rejections, auth failure.
    pub(crate) twitch_notes: Option<Receiver<twitch::Note>>,
    pub(crate) kick_tx: Option<std::sync::mpsc::Sender<kick::Send>>, // direct kick sender
    // what the kick sender has to say back: a line kick would not take, a login that ended.
    pub(crate) kick_notes: Option<Receiver<twitch::Note>>,
    /// the heatsync login: sends and mod actions go through heatsync.org with it.
    pub(crate) hs: Option<hsauth::Client>,
    /// logins made in another terminal while this runs (see `livelogin.rs`); none in the demo.
    pub(crate) logins: Option<Receiver<crate::livelogin::Change>>,
    /// finished sends / mod actions come back here, from their own threads.
    pub(crate) hs_tx: Sender<hsauth::Note>,
    pub(crate) hs_notes: Receiver<hsauth::Note>,
    pub(crate) tab_pos: TabPos,
    pub(crate) manage_cursor: usize, // cursor in the Manage view
    /// a tab-completion walk in progress; any non-tab key ends it.
    pub(crate) completion: Option<Completion>,
    /// tab opens the emote list instead of completing in place (`L`, persisted, off by default).
    pub(crate) tab_list: bool,
    /// the live list asks for the hottest first, not the most watched (`live_sort=heat`, persisted).
    pub(crate) live_heat: bool,
    /// chat logs on this machine (`chat_logs`, persisted, off by default).
    pub(crate) chatlog: crate::chatlog::ChatLog,
    /// what heatsync's emote search found for a tabbed word (`emote_search`, persisted, on by default).
    pub(crate) found: crate::found::Found,
    /// the pictures a first tab lands on, loaded at idle after the sets load (`emotewarm`).
    pub(crate) emote_warm: crate::emotewarm::EmoteWarm,
    /// the pictures picked on purpose in the line being written: they leave with it.
    pub(crate) picks: heatsync_core::catalog::Picks,
    /// holiday emotes lead the list in october and december (`O`, persisted, off by default).
    pub(crate) holiday_first: bool,
    /// stamps count seconds too (`timestamp_seconds`, persisted, off by default).
    pub(crate) stamp_seconds: bool,
    /// a timeout or ban right under another folds into one row (`collapse_timeouts`, persisted, on by default).
    pub(crate) collapse_timeouts: bool,
    /// a stream event lights its tab while the tab is not on screen (`tab_event_light`, persisted, on by default).
    pub(crate) event_light: bool,
    /// which inline rows the chat tabs take: feed posts (`inline_op`, `inline_mop`, `inline_re`), the account's
    /// `inlineNotifs` map (persisted; on by default). a dm or whisper is always a row.
    pub(crate) inline: crate::inline::Inline,
    /// the first-message tag, the platform bar and the heat badge (`first_glow`, `platform_tags`, `heat_bars`).
    pub(crate) marks: crate::layout::Marks,
    /// a line sent with a login made here carries its emote ticket (`share_emotes`, persisted, on by
    /// default). off: no ticket is asked for and the line leaves exactly as typed.
    pub(crate) share_emotes: bool,
    /// a ban from a key asks once before it acts (`confirm_ban`, persisted, on by default).
    pub(crate) confirm_ban: bool,
    /// community mutes: the switch, the threshold and each channel's list (`crowd.rs`).
    pub(crate) crowd: crate::crowd::State,
    /// the mod log watch kept alive for the twitch rooms you moderate (`modwatch.rs`).
    pub(crate) modwatch: crate::modwatch::State,
    /// the quick reasons a ban offers (`/banreason`); with any, a ban always asks and a digit picks one.
    pub(crate) ban_reasons: Vec<String>,
    /// what a card, a name and the emote list show (`pronouns`, `seventv_paints`, `picker_here`).
    pub(crate) show: crate::show::Show,
    /// the rooms you are timed out of or banned from, said in the box (see `lock`).
    pub(crate) locks: heatsync_core::lock::Locks,
    /// the line a lock refused once: a second enter on it within seconds sends it anyway.
    pub(crate) lock_ask: Option<(String, std::time::Instant)>,
    /// the pin that was asked about (platform, room, line id) and when: a second `P` on it pins.
    pub(crate) pin_ask: Option<(
        (heatsync_core::Platform, String, String),
        std::time::Instant,
    )>,
    /// the people (`platform:login`, lowercase) whose note was typed in this run: a late answer from the
    /// account about one of them never puts the older note back over what was typed.
    pub(crate) note_typed: std::collections::HashSet<String>,
    /// the ban that was asked for and waits for its second press: the room, and who.
    pub(crate) ban_ask: Option<((heatsync_core::Platform, String), String)>,
    /// a `/nuke` counted and asked (the tab and the line as typed): the same line sent again deletes.
    /// any other key takes the question back.
    pub(crate) nuke_ask: Option<(usize, String)>,
    /// the local month 1-12; a field so a test can set the date.
    pub(crate) month: fn() -> u32,
    /// what a ping does outside the screen: bell, title, notification (`A` `W` `D`, persisted).
    pub(crate) alerts: crate::alert::Alerts,
    /// the emote list above the box while it is open.
    pub(crate) tab_pick: Option<crate::tablist::Pick>,
    /// my names (twitch login, kick login) for mention + reply-to-me pings.
    pub(crate) me: Vec<String>,
    /// my twitch logins alone (the terminal's own and the account's): a twitch timeout or ban that
    /// names one of these locks the box. a twitch user who merely shares my kick name must not.
    pub(crate) me_twitch: Vec<String>,
    /// my kick login alone: a kick line from this name is mine (it also sits in `me`).
    pub(crate) me_kick: Vec<String>,
    /// my youtube handle alone (no `@`, lowercase): a youtube line naming it pings; no other platform's does.
    pub(crate) me_yt: Vec<String>,
    /// the heatsync login's names arrive here once, from a startup thread.
    pub(crate) names_rx: Receiver<Vec<(Platform, String)>>,
    /// …and again whenever `account:changed` pushes.
    pub(crate) names_tx: Sender<Vec<(Platform, String)>>,
    /// your own heatsync emotes ("yours" in Tab), empty until the server says;
    /// refreshed on the emote cadence. a server without the route leaves it empty.
    pub(crate) inventory: Vec<heatsync_core::emote::Emote>,
    /// what the account's list said, as it said it: the part of `inventory` that is the account's.
    pub(crate) inv_account: Vec<heatsync_core::emote::Emote>,
    /// this machine's list (`liststore`): the rest of `inventory`, kept on the device for everyone.
    pub(crate) device: crate::liststore::Device,
    /// your own heatsync emotes are offered as you type and at tab (`suggest_heatsync_emotes`)
    pub(crate) suggest_mine: bool,
    pub(crate) inv_rx: Receiver<Option<(Vec<heatsync_core::emote::Emote>, Option<u64>)>>,
    pub(crate) inv_tx: Sender<Option<(Vec<heatsync_core::emote::Emote>, Option<u64>)>>,
    pub(crate) inv_due: std::time::Instant,
    pub(crate) inv_busy: bool,
    /// the emotes this person sends, for Tab (local only), and its saver.
    pub(crate) usage: heatsync_core::usage::Usage,
    pub(crate) usage_tx: Sender<crate::usagestore::Uses>,
    /// dim `HH:MM` before each line (`t`, persisted).
    pub(crate) stamps: bool,
    /// the stamp reads `2:05pm`, not `14:05` (`H`, persisted, 24h by default).
    pub(crate) twelve: bool,
    /// a line of only emotes draws them twice as big (`B`, persisted).
    pub(crate) big_lines: bool,
    /// every other message on a gray stripe (`zebra=`, persisted, off by default).
    pub(crate) zebra: bool,
    /// the number after a tab's name (`tab_counter=`, persisted, off by default).
    pub(crate) tab_counter: crate::tablabel::Counter,
    /// what leads the `:` list (`colon_list=emotes|emoji_only`, emoji first by default; the account's `colonListOrder`).
    pub(crate) colon_order: heatsync_core::complete::ColonOrder,
    /// a line's emoji on the console stay one row tall (`emoji_size=1x`, persisted; the emotes' height by default).
    pub(crate) emoji_small: bool,
    /// what the chat hides (bots, `!commands`, repeats; `hide_bots=` ... persisted, all off by default).
    pub(crate) filters: heatsync_core::filter::Filters,
    /// the people you muted or blocked (`~/.config/heatsync/filters`).
    pub(crate) people: heatsync_core::people::People,
    /// the private notes on people (`~/.config/heatsync/notes`).
    pub(crate) notes: heatsync_core::notes::Notes,
    /// your own slash commands (`~/.config/heatsync/commands`).
    pub(crate) usercmds: heatsync_core::usercmd::Cmds,
    /// what the account-sync threads say (mutes filed or read).
    pub(crate) sync: crate::mutesync::Pipe,
    /// the word rules (hide / highlight a phrase), kept in the same file.
    pub(crate) rules: heatsync_core::rules::Rules,
    /// badge pictures by room, and whether they are on (`badges=`, persisted, pictures by default).
    pub(crate) badges: crate::badgepics::BadgePics,
    /// 7tv personal emotes on the senders' own lines (`E`, persisted, on by default).
    pub(crate) personal: crate::personal::Hub,
    /// the picks of the emote tickets other people's lines carry, asked for once each (memory only).
    pub(crate) tickets: crate::ticketread::Tickets,
    /// the streamers' own emote sets a go-live row's title reads (see `titleemotes`), asked for once each.
    pub(crate) title_sets: crate::titleemotes::TitleSets,
    /// the picks a sender's app told the room for lines on their way (see `livepick`).
    pub(crate) livepicks: crate::livepick::LivePicks,
    /// the pictures of a gif-keyboard line told to the room before the line came (see `livegif`).
    pub(crate) livegifs: crate::livegif::LiveGifs,
    /// the follow-events checklist (`f` on the `s` screen).
    pub(crate) fev: crate::followevents::State,
    // emote sets are fetched off-thread (a blocking HTTP call would freeze the
    // UI); results arrive here keyed by (platform, name) and merge in.
    pub(crate) emote_tx: Sender<(Platform, String, EmoteSet)>,
    pub(crate) emote_rx: Receiver<(Platform, String, EmoteSet)>,
    // archived scrollback arrives the same way: fetched per channel at join,
    // merged in behind whatever live lines have already landed.
    pub(crate) hist_tx: Sender<crate::feed::Hist>,
    pub(crate) hist_rx: Receiver<crate::feed::Hist>,
    /// the channel picker: its state while open, the last fetch (reused for
    /// 30s), and the thread's way back.
    pub(crate) picker: Option<picker::Picker>,
    pub(crate) pick_cache: picker::Cache,
    pub(crate) pick_tx: Sender<picker::Fetched>,
    pub(crate) pick_rx: Receiver<picker::Fetched>,
    pub(crate) pick_inflight: bool,
    /// `/emotes`: the open list and its fetch.
    pub(crate) emote_list: crate::emotelist::State,
    /// the emotes pinned and the last ones sent (the emote list's own memory)
    pub(crate) shelf: crate::shelf::State,
    /// the menu of the emotes on the line under the message cursor (`e`)
    pub(crate) emote_menu: Option<crate::emotemenu::Menu>,
    pub(crate) panel: crate::panel::state::State,
    /// keeps open rooms' channel emotes current (reconnect, timer, `/emotes refresh`).
    pub(crate) refresh: crate::refresh::State,
    /// name paints + heatsync name colors, by sender id.
    pub(crate) paints: Paints,
    /// chatters whose name paint is hidden on this machine (`hidden_paints`; `v p` in the message cursor).
    pub(crate) hidden_paints: std::collections::BTreeSet<String>,
    /// the people whose name paint the account hides (`hiddenPaintUsers`, the site's and the extension's
    /// list), read with the account's settings; a paint in either list is hidden.
    pub(crate) acct_paints: std::collections::BTreeSet<String>,
    /// how hot a twitch chatter is on heatsync (`heat_bars`): the badge before the name.
    pub(crate) heat: crate::userheat::UserHeat,
    /// a link's title under its line (`link_previews`, off by default).
    pub(crate) previews: crate::preview::Previews,
    /// pins fetched on join arrive here from their own threads.
    pub(crate) pin_tx: Sender<PinMsg>,
    pub(crate) pin_rx: Receiver<PinMsg>,
    /// the other accounts of a streamer a tab was opened for (linkedlegs.rs).
    pub(crate) linked: crate::linkedlegs::Linked,
    /// the focused twitch tab's prediction, shown as one row at the top of the chat.
    pub(crate) preds: crate::prednet::Preds,
    /// which open channels are live, for the mark on their tab (livetabs.rs).
    pub(crate) live_tabs: crate::livetabs::LiveTabs,
    /// the name of a link opener that exited without success, from its reaping thread.
    pub(crate) open_tx: Sender<String>,
    pub(crate) open_rx: Receiver<String>,
    /// a newer version is out (a downloaded copy only): the footer says so.
    pub(crate) update: crate::update::Note,
    /// the message cursor's line, as an absolute sequence number (core::scroll).
    pub(crate) cursor: u64,
    /// a count typed in the message cursor, for the next move (`5j`); 0 = none.
    pub(crate) count: u32,
    /// the other end of a visual range in the message cursor (an absolute sequence number); None = no range.
    pub(crate) range: Option<u64>,
    /// the line being replied to: (message id, user). set by `r` in cursor mode.
    pub(crate) reply: Option<(String, String)>,
    /// rows the chat pane had at the last draw — half a page for ctrl-d/u.
    pub(crate) view_h: std::cell::Cell<u16>,
    /// the open reply thread: the root line's id (thread.rs).
    pub(crate) thread: Option<String>,
    /// the open user card (card.rs).
    pub(crate) card: Option<crate::card::Card>,
    /// ctrl+k: the archive search, and a room's log opened from it (archive.rs, userlog.rs).
    pub(crate) archive: Option<crate::userlog::Log>,
    /// the chat search: what was typed, and where the view was before.
    pub(crate) search: crate::find::Search,
    /// whole messages the chat pane held at the last draw — one page for pgup/pgdn.
    pub(crate) page_fit: std::cell::Cell<usize>,
    /// the settings screen's cursor, filter and scroll (`s`).
    pub(crate) settings: crate::settings::State,
    /// the first-run tour's card (`tour.rs`).
    pub(crate) tour: crate::tour::Tour,
    /// where the chat body sat in the last drawn frame (empty when none was drawn).
    pub(crate) chat_body: std::cell::Cell<ratatui::layout::Rect>,
    /// the links and names on screen that a click can take (filled while drawing, only when `mouse` is on).
    pub(crate) hits: std::cell::RefCell<Vec<crate::mouse::Hit>>,
    /// the terminal is asked for clicks (`mouse=on` in the config opts in; the console never is).
    pub(crate) mouse: bool,
    /// the hint letters are up over the chat (`f`): the next key picks a link or a name on screen.
    pub(crate) hints: bool,
    /// what the config says (kept so saving the config never loses it, on or off).
    pub(crate) mouse_pref: bool,
    /// stream-event pairing + anti-wall guards, between the feed and the tabs.
    pub(crate) streams: StreamEvents,
    /// the went-live and switched rows drawn lately, which another platform's telling of the same news joins.
    pub(crate) joins: heatsync_core::joinrow::Joins,
    /// which stream events draw a row (`event_*` in the config).
    pub(crate) events: heatsync_core::events::Switches,
    /// colours + paint ids chat showed for each login, for the stream rows.
    pub(crate) seen: crate::streamrow::Seen,
    /// last-seen room modes per channel, for `slow mode 30s`-style notes.
    pub(crate) rooms: RoomModes,
    /// the last line that went to one feed alone (platform, room, the words as typed): if that feed
    /// turns it down, the words come back to the box. a line that went to several feeds is never here.
    pub(crate) solo: Option<(Platform, String, String)>,
    /// feeds a send found unlinked (or lapsed): left out of merged sends, quietly, until the account answers again.
    pub(crate) unlinked: std::collections::HashSet<Platform>,
    /// mention log + feed backlog channel for the virtual tabs.
    pub(crate) special: crate::special::State,
    /// `/vod`: the answers on their way (replay.rs).
    pub(crate) vods: crate::replay::Io,
}

impl App {
    /// my names by platform: what a ping is matched against.
    pub(crate) fn names(&self) -> crate::layout::Names<'_> {
        crate::layout::Names::of(&self.me, &self.me_twitch, &self.me_kick, &self.me_yt)
    }

    /// the focused tab's emotes; an empty set while no tab is open (the box still takes `/join`, and its
    /// lists ask the set as they open).
    pub(crate) fn set_here(&self) -> &heatsync_core::emote::EmoteSet {
        static NONE: std::sync::LazyLock<heatsync_core::emote::EmoteSet> =
            std::sync::LazyLock::new(heatsync_core::emote::EmoteSet::new);
        self.emotes.get(self.focus).map_or(&NONE, |s| &**s)
    }

    /// the emotes the box's line is read against: the focused tab's, and for a `/w`, `/dm` or `/r` line (it goes
    /// to a person, not a room) the pooled globals alone, with yours on top, which is what the sent whisper draws.
    pub(crate) fn line_set(&self) -> &heatsync_core::emote::EmoteSet {
        if heatsync_core::slash::is_person_line(&self.line.text()) {
            &self.globals
        } else {
            self.set_here()
        }
    }

    /// your own heatsync emotes as the typing and tab offers read them: none with `suggest_heatsync_emotes` off.
    pub(crate) fn offered(&self) -> &[heatsync_core::emote::Emote] {
        if self.suggest_mine {
            &self.inventory
        } else {
            &[]
        }
    }

    /// the season the emote list leads with: only with the setting on and the local month in one.
    pub(crate) fn season(&self) -> Option<heatsync_core::seasons::Season> {
        heatsync_core::seasons::active(self.holiday_first, (self.month)())
    }
}
