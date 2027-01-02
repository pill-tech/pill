//! The frames between a client and a hub: the feed that keeps a client's own
//! copy current. `docs/sync.md` says what each one means and when it is
//! sent; a client can be written from that document alone.
//!
//! A client keeps one WebSocket to its hub. Every message on it is binary:
//!
//! ```text
//! byte 0   the version of these frames, [`FEED_VERSION`]
//! byte 1   flags; bit 0 ([`FLAG_DEFLATE`]): the rest is raw DEFLATE (RFC 1951)
//! byte 2…  one JSON object in UTF-8, tagged by `t`
//! ```
//!
//! On a line where both said [`BINARY_BYTES_FEATURE`], a frame that carries a
//! file's bytes (an `attachment.upload` piece up, an `attachment.file` piece
//! down) carries them as they are, after its JSON, never as base64
//! ([`FLAG_BINARY`]):
//!
//! ```text
//! byte 0   FEED_VERSION
//! byte 1   FLAG_BINARY (alone: never deflated)
//! byte 2…5 the JSON's length, u32 big-endian
//! then     the JSON, then the bytes, to the end of the message
//! ```
//!
//! Frames only ever gain fields. Every field added after the first version
//! has a default, and a frame whose `t` is not known reads as `Unknown` and
//! is ignored, so an older client and a newer hub (or the reverse) keep
//! working. The version byte goes up only when an old reader could no longer
//! make sense of a new writer.
//!
//! Nothing here names a harness, a provider or a kind of work.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::command::Expect;
use crate::event::{CommandId, Output, Rejected};
use crate::ids::{BoardChannelId, ContactId, DeliverableId, DeviceId, MemberId, Millis, NodeId, PageId, PairingId, PlaceId, ProjectId, ThreadId};
use crate::board::BoardPost;
use crate::rows::{AnyRow, Change, Note, Page, Revision, SyncCollection};
use crate::transcript::EntryBody;
use crate::wire::{ActionDetail, AskDetail, ChangedFile, ChangesScope, EntryFrame, FilePiece, FolderPage, TurnMark};

/// The version of these frames, the first byte of every message.
pub const FEED_VERSION: u8 = 1;

/// The oldest version of the frames' meaning a hub or a client still speaks.
/// A hello says the range it speaks ([`Hello::min_version`],
/// [`Hello::max_version`]) and the hub answers with the highest both speak
/// ([`Welcome::version`]). A client from before ranges speaks only
/// [`FEED_VERSION`].
pub const CLIENT_MIN_VERSION: u32 = 1;

/// The newest version of the frames' meaning this side speaks.
pub const CLIENT_VERSION: u32 = FEED_VERSION as u32;

/// What this side of the client line can do beyond its version's frames,
/// said in [`Hello::features`]; the hub answers with those both have.
///
/// `notifications_v1`: the client takes [`FeedFrame::Notify`] and
/// [`FeedFrame::NotifyDismiss`]; a client that did not say so is sent
/// neither.
///
/// `page_window`: the hub reads [`PageRequest::after`] and
/// [`PageRequest::around`]; a client sends neither to a hub that did not
/// say so.
///
/// `sidebar_page_member_store`: the hub keeps a View's member-scoped store
/// (`scope: "member"`, a View's `window.localStorage`) apart from its shared
/// one. A hub without it drops `scope` and would write a member's own state
/// into the View's shared store, so a client sends no member-scoped write to
/// one.
///
/// `sidebar_page_auth`: the hub keeps a member's sign-ins for Views sealed
/// ([`Wanted::SidebarPageAuth`], [`FeedFrame::SidebarPageAuthChanged`]) and
/// gives them to the View's actions; a View's `pill.auth` is refused on a
/// hub without it.
///
/// `working_set`: the client holds a bounded working set rather than every
/// row ever made. A catch-up sends it the threads that matter now (running,
/// queued, holding background work, pinned, those an open ask, claimed
/// item, open access request, job under way or held notice names, and each place's first
/// listed discussions: 150 of the place on screen, 25 of Home, 10 of every
/// other project), the `seen` rows of those threads, the newest notices and
/// those past the member's `needs_you` mark, and the open items of the
/// place on screen, those claimed and those an open ask or pending wake
/// names (with their `item_thing` links), and the jobs under way and those
/// of the threads it holds. The rest it asks for a page at a
/// time ([`Wanted::ThreadsPage`], [`Wanted::NoticesPage`],
/// [`Wanted::ItemsPage`]) or by id ([`Wanted::Threads`], [`Wanted::Items`],
/// [`Wanted::ThreadJobs`]).
/// A hub that does not answer with it sends every row, as before, and a
/// client that held a working set takes a whole catch-up from nothing.
///
/// `pipelined_upload`: see [`PIPELINED_UPLOAD_FEATURE`].
///
/// `binary_bytes`: a file's bytes go as they are ([`FLAG_BINARY`]): an
/// `attachment.upload` command's `data` from the client, an `attachment.file`
/// read's `bytes_b64` from the hub. A side that did not say so is sent
/// neither.
///
/// `binary_files`: see [`BINARY_FILES_FEATURE`].
/// `project_propose_team`: see [`PROJECT_PROPOSE_TEAM_FEATURE`].
///
/// `threads_page_filters`: see [`THREADS_PAGE_FILTERS_FEATURE`].
///
/// `threads_page_scopes`: see [`THREADS_PAGE_SCOPES_FEATURE`].
///
/// `working_set_jobs`: see [`WORKING_SET_JOBS_FEATURE`].
///
/// `notice_ref`: see [`NOTICE_REF_FEATURE`].
///
/// `view_ref`: see [`VIEW_REF_FEATURE`].
///
/// `view_sections`: see [`VIEW_SECTIONS_FEATURE`].
///
/// `integration_owner_step_input`: the hub takes the code an integration's
/// sign-in page shows (`integration.owner_step_input`, and `owner_step`'s
/// `login_complete`). A client offers a way in that needs one only on a hub
/// that said so: an older one knows neither the command nor the way.
///
/// `remote_commands_threads`: see [`REMOTE_COMMANDS_THREADS_FEATURE`].
///
/// `integration_pr_card`: see [`INTEGRATION_PR_CARD_FEATURE`].
///
/// `dictation_chunked_audio`: see [`DICTATION_CHUNKED_AUDIO_FEATURE`].
///
/// `deliverables_paged`: see [`DELIVERABLES_PAGED_FEATURE`].
///
/// `extension_pair_node`: see [`EXTENSION_PAIR_NODE_FEATURE`].
///
/// `terminal_clipboard`: see [`crate::terminal::TERMINAL_CLIPBOARD_FEATURE`].
///
/// `integration_connected_redirect`: see [`INTEGRATION_CONNECTED_REDIRECT_FEATURE`].
///
/// `other_item_counts`: see [`OTHER_ITEM_COUNTS_FEATURE`].
///
/// `items_page_no_outcome`: see [`ITEMS_PAGE_NO_OUTCOME_FEATURE`].
///
/// `deliverables_watch`: see [`DELIVERABLES_WATCH_FEATURE`].
///
/// `slow_link_tuning`: see [`SLOW_LINK_TUNING_FEATURE`].
///
/// `cua_frame_deferral`: see [`CUA_FRAME_DEFERRAL_FEATURE`].
///
/// `computer_use_takeover`: see [`crate::cua::CUA_TAKEOVER_CLIENT_FEATURE`].
///
/// `device_node_link`: see [`DEVICE_NODE_LINK_FEATURE`].
///
/// `sidebar_page_approval_policy`: see [`PAGE_APPROVAL_POLICY_FEATURE`].
///
/// `notification_channels_v1`: see
/// [`crate::notifications::NOTIFICATION_CHANNELS_FEATURE`].
///
/// `role_pick_whole`: see [`ROLE_PICK_WHOLE_FEATURE`].
///
/// `integration_suggest_dismiss`: see [`INTEGRATION_SUGGEST_DISMISS_FEATURE`].
pub const CLIENT_FEATURES: &[&str] = &["catch_up_parts", "app_version", crate::notifications::NOTIFICATIONS_FEATURE, PAGE_WINDOW_FEATURE, SIDEBAR_PAGE_MEMBER_STORE_FEATURE, PAGE_AUTH_FEATURE, WORKING_SET_FEATURE, WORKING_SET_JOBS_FEATURE, PIPELINED_UPLOAD_FEATURE, BINARY_BYTES_FEATURE, BINARY_FILES_FEATURE, THREADS_PAGE_FILTERS_FEATURE, THREADS_PAGE_SCOPES_FEATURE, crate::terminal::TERMINAL_PTY_CLIENT_FEATURE, PROJECT_PROPOSE_TEAM_FEATURE, crate::integrations_exec::INTEGRATION_OWNER_STEP_INPUT_FEATURE, REMOTE_COMMANDS_THREADS_FEATURE, INTEGRATION_PR_CARD_FEATURE, DICTATION_CHUNKED_AUDIO_FEATURE, WEB_DEPLOY_ACTIONS_FEATURE, DELIVERABLES_PAGED_FEATURE, NOTICE_REF_FEATURE, EXTENSION_PAIR_NODE_FEATURE, crate::terminal::TERMINAL_CLIPBOARD_FEATURE, INTEGRATION_CONNECTED_REDIRECT_FEATURE, OTHER_ITEM_COUNTS_FEATURE, ITEMS_PAGE_NO_OUTCOME_FEATURE, DELIVERABLES_WATCH_FEATURE, SLOW_LINK_TUNING_FEATURE, VIEW_REF_FEATURE, CUA_FRAME_DEFERRAL_FEATURE, crate::cua::CUA_TAKEOVER_CLIENT_FEATURE, DEVICE_NODE_LINK_FEATURE, PAGE_APPROVAL_POLICY_FEATURE, crate::notifications::NOTIFICATION_CHANNELS_FEATURE, VIEW_SECTIONS_FEATURE, ROLE_PICK_WHOLE_FEATURE, INTEGRATION_SUGGEST_DISMISS_FEATURE];

/// The feature that says a hub keeps which machine a device runs on
/// (`Device::node`, `device.set_node`). A hub that did not say so knows
/// neither, so a client shows no link and sends none.
pub const DEVICE_NODE_LINK_FEATURE: &str = "device_node_link";

/// The feature that says a hub takes a recording of any length in pieces:
/// [`Wanted::DictationBegin`] as PCM (what
/// [`crate::dictation::DictationStatus::streaming_pcm`] says too) or, with
/// its `mime_type`, as the client recorded it, up to hours of it. Said in
/// the welcome, so a client knows it before the first press of a mic. A hub
/// that did not say so reads no `mime_type` (it would take the pieces for
/// PCM) and drops a stream past ten minutes.
pub const DICTATION_CHUNKED_AUDIO_FEATURE: &str = "dictation_chunked_audio";

/// The feature that says a client holds a bounded working set
/// ([`CLIENT_FEATURES`]).
pub const WORKING_SET_FEATURE: &str = "working_set";

/// The feature that says a hub's working set ([`WORKING_SET_FEATURE`])
/// holds the jobs that matter now alone (those under way, those of the
/// threads it holds, and the newest of those that wake one of them), and
/// that it answers [`Wanted::ThreadJobs`] for any thread's. A client asks
/// for a thread's jobs, and takes a copy kept from before afresh, only on a
/// hub that said this.
pub const WORKING_SET_JOBS_FEATURE: &str = "working_set_jobs";

/// The feature that says a hub narrows a page of [`Wanted::ThreadsPage`]
/// by its filters (`query`, `hidden_hub`, `contact`, `channel`, `routine`,
/// `origin_thread`). A hub that did not say so reads none of them and
/// answers the whole bucket, so a client asks them only of one that did.
pub const THREADS_PAGE_FILTERS_FEATURE: &str = "threads_page_filters";

/// The feature that says a hub narrows a page of [`Wanted::ThreadsPage`]
/// by its scopes too (`outcome`, `search_kind`). A hub that said only
/// [`THREADS_PAGE_FILTERS_FEATURE`] reads neither and answers the page
/// unscoped, its `total` and `has_more` of the wider list, so a client
/// asks them only of one that said this.
pub const THREADS_PAGE_SCOPES_FEATURE: &str = "threads_page_scopes";

/// The feature that says a hub takes a pull request card's commands
/// (`integration.pr_refresh`, `integration.pr_action`). A hub that did not
/// say so knows neither, so a client draws the card read-only and sends
/// them only to one that did.
pub const INTEGRATION_PR_CARD_FEATURE: &str = "integration_pr_card";

/// The feature that says a hub keeps a Connect card's Not now on its thread
/// (`integration.suggest_dismiss`, `Thread::suggestions_dismissed`). A hub
/// that did not say so knows no such command: there a client closes the
/// card on its own screen alone and sends nothing.
pub const INTEGRATION_SUGGEST_DISMISS_FEATURE: &str = "integration_suggest_dismiss";

/// The feature that says a hub reads `query`, `kind`, `include_pages` and
/// `cursor` of `deliverables.list`. A hub that did not say so passes over
/// them and answers its newest again, whatever the cursor, so a client asks
/// them only of one that did.
pub const DELIVERABLES_PAGED_FEATURE: &str = "deliverables_paged";

/// The feature that says a hub's `integration.extension_pair` read takes a
/// `node`: a new browser's checklist on that machine, before anything is
/// connected there. A hub that did not say so leaves `node` unread and
/// answers for the machine its connection names, so a client names one only
/// to a hub that did.
pub const EXTENSION_PAIR_NODE_FEATURE: &str = "extension_pair_node";

/// The feature that says a hub sends an integration's sign-in back to the
/// app's own page (`bounce_origin` of `integration.remote_mcp_oauth_start`)
/// for a client the member made and for a program's own sign-in too. A hub
/// that did not say so passes over it there and sends its loopback address,
/// so a client shows, and asks for, the page's address only on one that did.
pub const INTEGRATION_CONNECTED_REDIRECT_FEATURE: &str = "integration_connected_redirect";

/// The feature that says how many open items of each project are in no
/// outcome (the sidebar's "Other"), which a working set does not hold all
/// of: every project's on the first [`CaughtUp`] of a catch-up
/// ([`CaughtUp::other_items`]), then those that changed on each batch
/// ([`Rows::other_items`]). Sent only on a line where both said this; any
/// other is sent the frames as they were.
pub const OTHER_ITEM_COUNTS_FEATURE: &str = "other_item_counts";

/// The feature that says a hub narrows a page of [`Wanted::ItemsPage`] to
/// the items in no outcome (`no_outcome`). A hub that did not say so reads
/// no such field and answers the whole project's page, so a client asks it
/// only of one that did.
pub const ITEMS_PAGE_NO_OUTCOME_FEATURE: &str = "items_page_no_outcome";

/// The feature that says a hub takes [`ClientFrame::Deliverables`] and tells
/// a client watching that deliverables or pages changed
/// ([`FeedFrame::Deliverables`]). A hub that did not say so knows no such
/// frame, so a client sends it only to one that did, and reads its list
/// again on a timer elsewhere.
pub const DELIVERABLES_WATCH_FEATURE: &str = "deliverables_watch";

/// The feature that says a hub paces a line for a slow link when its client
/// says it is on one ([`ClientFrame::Pace`], [`Hello::low_bandwidth`]):
/// live changes gathered longer into fewer frames, smaller frames in a
/// catch-up, and what is sent deflated harder. A client says either only to
/// a hub whose welcome said this.
pub const SLOW_LINK_TUNING_FEATURE: &str = "slow_link_tuning";

/// The feature that says a hub holds back the live pictures of a screen
/// ([`FeedFrame::CuaPip`], [`FeedFrame::IntegrationPip`]) from a line on a
/// slow link whose client asked for that ([`Pace::defer_live_screens`]), and
/// says what they show in words instead ([`FeedFrame::LiveScreenHeld`]),
/// until the client asks for a thread's ([`Pace::live_screen_threads`]). A
/// line that asks for nothing is sent every picture, slow or not. Only with
/// [`SLOW_LINK_TUNING_FEATURE`], and a client says those fields only to a hub
/// whose welcome said this.
pub const CUA_FRAME_DEFERRAL_FEATURE: &str = "cua_frame_deferral";

/// The most threads one line may ask the live pictures of while the rest
/// are held back ([`Pace::live_screen_threads`]): the first of a longer list
/// count, the rest are not read.
pub const LIVE_SCREEN_THREADS_MOST: usize = 16;

/// The most pictures one line may say its client has
/// ([`Pace::live_screens_received`]): the first of a longer list count.
pub const LIVE_SCREENS_RECEIVED_MOST: usize = 32;

/// The longest `query` a page of [`Wanted::ThreadsPage`] is narrowed by,
/// in characters, once trimmed: a longer one is answered `failed`.
pub const THREADS_PAGE_QUERY_MAX: usize = 500;

/// The most rows a page of [`Wanted::ThreadsPage`] or
/// [`Wanted::NoticesPage`] holds, and how many when none is said.
pub const PAGE_ROWS_MOST: u32 = 200;
pub const PAGE_ROWS_DEFAULT: u32 = 50;

/// The hub takes the pieces of one `attachment.upload` pipelined: a piece
/// told again after a line drop, its bytes already in place before where
/// the upload has got to, is taken as it was (`keep_piece`), so an app may
/// have several on their way at once.
pub const PIPELINED_UPLOAD_FEATURE: &str = "pipelined_upload";

/// The feature that says a file's bytes go as they are ([`FLAG_BINARY`]).
pub const BINARY_BYTES_FEATURE: &str = "binary_bytes";

/// The feature that says a machine's or a kept file's piece answered for
/// [`Wanted::File`] ([`FeedFrame::Files`] with `piece`) may come with its
/// bytes as they are after the frame ([`FLAG_BINARY`], the piece's
/// `base64` left out), as an `attachment.file` answer does under
/// [`BINARY_BYTES_FEATURE`]. Its own feature, beside that one: a client
/// that said `binary_bytes` before it read a binary `files` frame (it
/// refuses any binary message but a read's answer) never gets one, and
/// reads every piece in base64 as before. Only on a line where both said
/// this and [`BINARY_BYTES_FEATURE`].
pub const BINARY_FILES_FEATURE: &str = "binary_files";

/// The feature a hub says when a proposed project (`project.propose`) is a
/// name, an icon and a team alone, and its yes makes nothing else. A hub
/// from before it also makes the starter roles, folders, gates, rules and
/// other sections a proposal holds: a client, whose editor draws the name
/// and the team, shows those as the hub drew them and never confirms them
/// from a row, unless the hub said this.
pub const PROJECT_PROPOSE_TEAM_FEATURE: &str = "project_propose_team";

/// The feature a hub says when a machine's remote commands
/// ([`crate::Node::remote_commands`]) turned off keep threads at other
/// places from starting on it or moving onto it too. A hub from before it
/// holds back their commands alone (`job.start` with `node`): a client says
/// the switch, and the ask for it, covers threads only on a hub that said
/// this.
pub const REMOTE_COMMANDS_THREADS_FEATURE: &str = "remote_commands_threads";

/// The feature a hub says when a reference may name a notice
/// ([`crate::attach::RefKind::Notice`]): in `thread.send_attached`'s `refs`,
/// as an inline chip and in `entities.resolve`. A hub from before it reads
/// neither the kind (it refuses the whole command) nor the chip, so a client
/// sends one a notice's id as plain words.
pub const NOTICE_REF_FEATURE: &str = "notice_ref";

/// The feature a hub says when a reference may name a View
/// ([`crate::attach::RefKind::View`], a Sidebar Page's `spg_` id): in
/// `thread.send_attached`'s `refs`, as an inline chip and in
/// `entities.resolve`. A hub from before it reads neither the kind (it
/// refuses the whole command) nor the chip, so a client offers no View to
/// one, and sends one's id as plain words.
pub const VIEW_REF_FEATURE: &str = "view_ref";

/// The feature that says a hub's agents read a View by its sections
/// (`sidebar_page_read` with `outline` or `section`) and change it by them
/// (`sidebar_page_patch`). The words the app writes for an agent name those
/// only on a hub that said this: an app may be newer than its hub, whose
/// agents then have neither.
pub const VIEW_SECTIONS_FEATURE: &str = "view_sections";

/// The feature a hub says when a model the member picks in a role's ask
/// (`ask.edit`) is the whole of what the role runs at: picked with no effort
/// or no speed, the role's own are emptied. A hub from before it keeps the
/// role's effort: a client goes on showing it beside such a pick, so none
/// is confirmed unseen, unless the hub said this.
pub const ROLE_PICK_WHOLE_FEATURE: &str = "role_pick_whole";

/// The feature that says a hub answers [`PageRequest::after`] and
/// [`PageRequest::around`].
pub const PAGE_WINDOW_FEATURE: &str = "page_window";

/// The feature a hub says it keeps a View's member-scoped store with.
pub const SIDEBAR_PAGE_MEMBER_STORE_FEATURE: &str = "sidebar_page_member_store";

/// The feature a hub says it takes a web deploy's two owner actions with
/// ([`crate::integrations_exec::WEB_DEPLOY_PROMOTE_ASK_COMMAND`] and
/// [`crate::integrations_exec::WEB_DEPLOY_ROLLBACK_COMMAND`]). On a hub that
/// did not say so a deploy's card is read alone: neither is offered or sent.
pub const WEB_DEPLOY_ACTIONS_FEATURE: &str = "web_deploy_actions";

/// The feature a hub says it keeps a member's sign-ins for Views with.
pub const PAGE_AUTH_FEATURE: &str = "sidebar_page_auth";

/// The feature a hub says when its approvals of Views' scripts say the rules
/// and the schedule they were given for
/// ([`crate::sidebar_page::SidebarPageApproval`]'s `policy_version` and
/// `approved_schedule_ms`), and one that says neither lets nothing run. A
/// hub from before it says neither of any and runs what they approve: a
/// client counts an approval there by its closure and machine alone. It says
/// too that the hub holds a yes to the action as its owner was shown it
/// ([`crate::sidebar_page::SidebarPageActionApprove`]'s `expected_*`); one
/// from before it reads neither and approves whatever is live.
pub const PAGE_APPROVAL_POLICY_FEATURE: &str = "sidebar_page_approval_policy";

/// The rest of the message is raw DEFLATE of the JSON.
pub const FLAG_DEFLATE: u8 = 0x01;

/// The JSON is followed by bytes, as they are: its length (u32 big-endian)
/// comes first. Only on a line where both said [`BINARY_BYTES_FEATURE`], and
/// never with [`FLAG_DEFLATE`].
pub const FLAG_BINARY: u8 = 0x02;

/// The bytes before the body: the version and the flags.
pub const HEADER_LEN: usize = 2;

/// The bytes before a binary message's JSON: the header and the JSON's length.
pub const BINARY_HEADER_LEN: usize = HEADER_LEN + 4;

/// Why a message could not be taken apart.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum HeaderError {
    #[error("a message has at least {HEADER_LEN} bytes")]
    Short,
    #[error("version {0} of the frames is not one this reader knows")]
    Version(u8),
    #[error("flags {0:#04x} are not ones this reader knows")]
    Flags(u8),
    #[error("a binary message's JSON runs past its end")]
    BinaryLength,
}

/// A message taken apart: whether its JSON is deflated, the JSON, and the
/// bytes after it when it is binary ([`FLAG_BINARY`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Parts<'a> {
    pub deflated: bool,
    pub json: &'a [u8],
    pub raw: Option<&'a [u8]>,
}

/// As [`split`], and a binary message ([`FLAG_BINARY`]) too.
pub fn split_binary(message: &[u8]) -> Result<Parts<'_>, HeaderError> {
    if message.len() >= HEADER_LEN && message[0] == FEED_VERSION && message[1] == FLAG_BINARY {
        let body = &message[HEADER_LEN..];
        let Some(len) = body.get(..4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize) else {
            return Err(HeaderError::BinaryLength);
        };
        let rest = &body[4..];
        if len > rest.len() {
            return Err(HeaderError::BinaryLength);
        }
        return Ok(Parts { deflated: false, json: &rest[..len], raw: Some(&rest[len..]) });
    }
    let (deflated, json) = split(message)?;
    Ok(Parts { deflated, json, raw: None })
}

/// A binary message ([`FLAG_BINARY`]): the JSON of a frame, then `raw`.
pub fn binary_message(json: &[u8], raw: &[u8]) -> Vec<u8> {
    let len = u32::try_from(json.len()).expect("a frame's JSON is under 4 GiB");
    let mut out = Vec::with_capacity(BINARY_HEADER_LEN + json.len() + raw.len());
    out.extend_from_slice(&[FEED_VERSION, FLAG_BINARY]);
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(json);
    out.extend_from_slice(raw);
    out
}

/// A file's bytes as they came beside a frame ([`FLAG_BINARY`]): never
/// written to JSON, nor printed whole.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct RawBytes(pub Vec<u8>);

impl std::fmt::Debug for RawBytes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "RawBytes({} bytes)", self.0.len())
    }
}

/// The two bytes that start a message.
pub fn header(deflated: bool) -> [u8; HEADER_LEN] {
    [FEED_VERSION, if deflated { FLAG_DEFLATE } else { 0 }]
}

/// Splits a message into whether its body is deflated, and its body.
pub fn split(message: &[u8]) -> Result<(bool, &[u8]), HeaderError> {
    if message.len() < HEADER_LEN {
        return Err(HeaderError::Short);
    }
    if message[0] != FEED_VERSION {
        return Err(HeaderError::Version(message[0]));
    }
    if message[1] & !FLAG_DEFLATE != 0 {
        return Err(HeaderError::Flags(message[1]));
    }
    Ok((message[1] & FLAG_DEFLATE != 0, &message[HEADER_LEN..]))
}

// ---------------------------------------------------------------------------
// Client to hub
// ---------------------------------------------------------------------------

/// What a client sends.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum ClientFrame {
    /// First frame on every connection: who the device is and what it has.
    Hello(Hello),
    /// Which project is on screen.
    View(View),
    /// A thread came on screen.
    Open(OpenThread),
    /// A thread left the screen.
    Close(CloseThread),
    /// Older pieces of a thread, by range.
    Page(PageRequest),
    /// What an action was given and what it returned.
    Detail(DetailRequest),
    /// Rows a client does not always hold.
    Get(GetRequest),
    /// A command.
    Cmd(CommandFrame),
    Ping(Ping),
    /// The project whose message board is on screen, or none. While it is,
    /// the hub says when that board changes ([`FeedFrame::Board`]).
    Board(BoardWatch),
    /// A list of deliverables came on screen, or left it. While one is, the
    /// hub says when what it lists changes ([`FeedFrame::Deliverables`]).
    /// Sent only to a hub that said [`DELIVERABLES_WATCH_FEATURE`].
    Deliverables(DeliverablesWatch),
    /// In place of a hello, from a screen that has a pairing link and no
    /// device yet: the link's token and a name for the device. Answered
    /// [`FeedFrame::Paired`] with the device's own token, then the line
    /// closes and the screen says hello with it.
    Pair(Pair),
    /// Whether this device is in use now: while one of a member's devices
    /// is, the others may keep quiet (his `suppress_when_focused_elsewhere`).
    Focus(crate::notifications::Focus),
    /// This device takes pushes: its provider token and its push key, kept
    /// sealed by the hub, never in the record nor in a log.
    RegisterPush(crate::notifications::RegisterPush),
    /// This device takes no more pushes.
    UnregisterPush,
    /// In place of a hello, from a `secrets.pill.link` form with an intake
    /// link: its spec, or the secret typed in. Answered
    /// [`FeedFrame::SecretIntakeReply`]; the line closes after a refusal and
    /// is never a device's (no rows, feed or command).
    SecretIntake(crate::vault::SecretIntake),
    /// Whether the line is on a slow link now, to a hub that said
    /// [`SLOW_LINK_TUNING_FEATURE`]. Never answered.
    Pace(Pace),
    /// Before a hello, from a device that proves itself with a key it cannot
    /// hand out rather than say its token: answered
    /// [`FeedFrame::DeviceChallenge`], which the hello's [`Hello::proof`]
    /// signs. It names no device, so it tells whoever asks nothing. Only to a
    /// hub that offered [`crate::features::WEB_TOKEN_HARDENING_FEATURE`].
    DeviceProve,
    /// The public half of this device's own key, with the device's own token,
    /// from a line already let in as the device: kept beside it, in place of
    /// any before. Answered [`FeedFrame::DeviceKeyKept`].
    DeviceKeyAdd(DeviceKeyAdd),
    /// A frame from a newer client.
    #[serde(other)]
    Unknown,
}

/// How a line is to be paced ([`SLOW_LINK_TUNING_FEATURE`]), until the next
/// one says otherwise.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pace {
    #[serde(default)]
    pub low_bandwidth: bool,
    /// While the line is on a slow link, live pictures of screens are held
    /// back from it, and said in words ([`CUA_FRAME_DEFERRAL_FEATURE`]).
    /// Never on by itself: a client that cannot ask for a held picture must
    /// not be left without it.
    #[serde(default, skip_serializing_if = "is_false")]
    pub defer_live_screens: bool,
    /// The threads whose live pictures are sent all the same: all of them,
    /// each time ([`LIVE_SCREEN_THREADS_MOST`]). One counts while the line
    /// has the thread open, and until it closes it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub live_screen_threads: Vec<ThreadId>,
    /// The newest picture the client has of each screen of those threads
    /// ([`LIVE_SCREENS_RECEIVED_MOST`]): as one of them is opened, a picture
    /// kept from the line before is sent unless it is said here. The hub
    /// cannot tell by itself: what it wrote to a line that dropped may never
    /// have come. A client that says none is sent it again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub live_screens_received: Vec<LiveScreenReceived>,
}

/// A live picture a client has ([`Pace::live_screens_received`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveScreenReceived {
    pub thread_id: ThreadId,
    /// The integration session it is of; none: the thread's desktop.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<crate::IntegrationSessionId>,
    pub seq: u64,
    /// With its number, as a desktop's begin again at 1 each time a thread
    /// takes one.
    pub timestamp_ms: crate::Millis,
}

impl LiveScreenReceived {
    /// Whether it is the picture `words` are said of.
    pub fn is_of(&self, words: &LiveScreenHeld) -> bool {
        self.thread_id == words.thread_id && self.session_id == words.session_id && self.seq == words.seq && self.timestamp_ms == words.timestamp_ms
    }
}

/// A live screen whose pictures are held back from this line
/// ([`CUA_FRAME_DEFERRAL_FEATURE`]): what its newest one shows, in words.
/// Said when the pictures are first held, and again only when the words
/// change; once more, `ended` and with no words, when the screen is no more.
/// Only to a line that has the thread open. A line that opens the thread
/// while one is held back from others, or shortly after (a client back on a
/// new line), is told of it at once.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveScreenHeld {
    pub thread_id: ThreadId,
    /// The integration session whose screen it is; none: the desktop the
    /// thread drives with computer use.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<crate::IntegrationSessionId>,
    /// The number of the picture these words were first said of. The picture
    /// that comes once asked for has this number or a later one: the newest
    /// is kept, and the same words are not said again of it.
    pub seq: u64,
    pub timestamp_ms: crate::Millis,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_app: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_action_label: Option<String>,
    /// The page a cloud browser was on, `https://` alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// The screen is no more (its session ended, the thread drives the
    /// desktop no longer): nothing of it is held back, and none comes if it
    /// is asked for.
    #[serde(default, skip_serializing_if = "is_false")]
    pub ended: bool,
}

/// The most bytes of an app's name or a step's words said of a held picture
/// ([`LiveScreenHeld`]): longer ones are cut.
pub const LIVE_SCREEN_WORDS_MOST: usize = 256;
/// The most bytes of a page's address said of one: a longer one is left out,
/// as part of an address is another page's.
pub const LIVE_SCREEN_URL_MOST: usize = 2_048;

impl LiveScreenHeld {
    pub(crate) fn of(thread_id: ThreadId, session_id: Option<crate::IntegrationSessionId>, seq: u64, timestamp_ms: crate::Millis) -> LiveScreenHeld {
        LiveScreenHeld { thread_id, session_id, seq, timestamp_ms, active_app: None, last_action_label: None, url: None, ended: false }
    }

    /// With what the picture shows, within the bounds of the words.
    pub(crate) fn saying(self, active_app: Option<&str>, last_action_label: Option<&str>, url: Option<&str>) -> LiveScreenHeld {
        let cut = |said: Option<&str>| said.map(|said| crate::routine_script::truncate_utf8(said, LIVE_SCREEN_WORDS_MOST).0.to_owned());
        LiveScreenHeld {
            active_app: cut(active_app),
            last_action_label: cut(last_action_label),
            url: url.filter(|url| url.len() <= LIVE_SCREEN_URL_MOST).map(str::to_owned),
            ..self
        }
    }

    /// The screen is no more.
    pub fn ended(thread_id: ThreadId, session_id: Option<crate::IntegrationSessionId>) -> LiveScreenHeld {
        LiveScreenHeld { ended: true, ..LiveScreenHeld::of(thread_id, session_id, 0, 0) }
    }

    /// Whether both say the same of the same screen, whichever pictures they
    /// are of.
    pub fn says_as(&self, other: &LiveScreenHeld) -> bool {
        self.thread_id == other.thread_id
            && self.session_id == other.session_id
            && self.active_app == other.active_app
            && self.last_action_label == other.last_action_label
            && self.url == other.url
            && self.ended == other.ended
    }
}

impl From<&crate::cua::CuaPipFrameEvent> for LiveScreenHeld {
    fn from(frame: &crate::cua::CuaPipFrameEvent) -> LiveScreenHeld {
        LiveScreenHeld::of(frame.thread_id.clone(), None, frame.seq, frame.timestamp_ms).saying(frame.active_app.as_deref(), frame.last_action_label.as_deref(), None)
    }
}

/// What every device proof signs, before the hub it is for, the device and
/// the challenge ([`device_proof_message`]).
pub const DEVICE_PROOF_CONTEXT: &str = "pill-device-proof-v1";

/// The words a device signs to prove its key on one line: the context, the
/// hub's `hpk_` key as the device was told it when its key was kept, the
/// device's id and the line's own challenge, a line each. A proof made for
/// one hub, device or line is no other's.
pub fn device_proof_message(hub_key: &str, device: &str, nonce: &str) -> Vec<u8> {
    format!("{DEVICE_PROOF_CONTEXT}\n{hub_key}\n{device}\n{nonce}").into_bytes()
}

/// A device's proof that it holds the key kept for it, in its hello.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceProof {
    pub device: String,
    /// The key it signed with, as [`DeviceKeyKept::key`] named it.
    pub key: String,
    /// ECDSA P-256 with SHA-256 over [`device_proof_message`]: `r` and `s`,
    /// 64 bytes, unpadded base64url.
    pub sig: String,
}

/// What a line's proof must sign: 32 random bytes, unpadded base64url, good
/// for that line's hello alone.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceChallenge {
    pub nonce: String,
}

/// A device's public key: an uncompressed P-256 point (65 bytes), unpadded
/// base64url.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceKeyAdd {
    pub public_key: String,
    /// The device's own token. A line may have been let in by less (a session,
    /// or the key before), which gives a device no new way in.
    pub token: String,
}

impl std::fmt::Debug for DeviceKeyAdd {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeviceKeyAdd").field("public_key", &self.public_key).finish_non_exhaustive()
    }
}

/// Whether the hub kept a device's key: its name and the hub's key every
/// proof is made for, or why not.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceKeyKept {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hub_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// A screen pairs with a pairing link's token.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pair {
    pub token: String,
    pub name: String,
    /// The hub's key the link named (`#k=`): a link made by another hub is
    /// refused before its token is spent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hub_key: Option<String>,
    /// The screen's system, such as `iOS 26`, shown to the member who
    /// approves it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub os: Option<String>,
    /// What it runs in, such as `Safari`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client: Option<String>,
}

/// The link was good: the screen waits for a signed-in member to approve
/// it, until `expires_at`. Then [`FeedFrame::Paired`] comes, or a `bye`
/// with why not.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PairWaiting {
    pub request: PairingId,
    pub expires_at: Millis,
}

/// The device a pairing link made: its id, its member, its own token (shown
/// this once) and the hub's key the link named.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Paired {
    pub device: DeviceId,
    pub member: MemberId,
    pub token: String,
    pub hub_key: String,
    /// The hub offers [`crate::features::WEB_TOKEN_HARDENING_FEATURE`]: said
    /// here so a browser never writes the token down plain, not even until
    /// its first welcome.
    #[serde(default, skip_serializing_if = "is_false")]
    pub hardens: bool,
}

/// The answer to one of the reads (`pill-hub get reads`), as its tool
/// gives it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReadGot {
    pub req: u64,
    pub answer: serde_json::Value,
}

/// The last revision a client has for each collection. Zero: it has nothing
/// of that collection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Have {
    #[serde(default)]
    pub core: Revision,
    #[serde(default)]
    pub open: Revision,
    #[serde(default)]
    pub threads: Revision,
}

impl Have {
    /// The same revision for every collection.
    pub fn all(rev: Revision) -> Have {
        Have { core: rev, open: rev, threads: rev }
    }

    pub fn of(&self, collection: SyncCollection) -> Revision {
        match collection {
            SyncCollection::Core => self.core,
            SyncCollection::Open => self.open,
            SyncCollection::Threads => self.threads,
        }
    }

    pub fn set(&mut self, collection: SyncCollection, rev: Revision) {
        match collection {
            SyncCollection::Core => self.core = rev,
            SyncCollection::Open => self.open = rev,
            SyncCollection::Threads => self.threads = rev,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Hello {
    /// What the device was given when it was paired.
    pub token: String,
    #[serde(default)]
    pub have: Have,
    /// The project on screen, if one is.
    #[serde(default)]
    pub project: Option<ProjectId>,
    /// For each thread whose last pieces the client holds, the number of the
    /// last one. The hub sends only what follows it.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub tails: BTreeMap<ThreadId, u64>,
    /// The client takes a catch-up in parts, each ending in its own
    /// [`CaughtUp`]: core, then what a first screen draws, then the thread
    /// index, then the rest. Thread rows come cut to [`SLIM_THREAD`], both in
    /// a collection sent whole and in changes since a revision (a delta).
    #[serde(default, skip_serializing_if = "is_false")]
    pub parts: bool,
    /// The newest version of the frames the client speaks. A client from
    /// before ranges says none: it speaks [`FEED_VERSION`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<u32>,
    /// The oldest version of the frames the client speaks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_version: Option<u32>,
    /// The newest version of the frames the client speaks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_version: Option<u32>,
    /// What the client can do beyond its version's frames.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub features: Vec<String>,
    /// The line is on a slow link, as [`Pace::low_bandwidth`]: said here so
    /// the catch-up that follows the hello is paced for it too. Said only
    /// to a hub whose welcome said [`SLOW_LINK_TUNING_FEATURE`] before.
    #[serde(default, skip_serializing_if = "is_false")]
    pub low_bandwidth: bool,
    /// In place of `token` (left empty): the device's proof of its key, over
    /// the challenge this line was just given ([`ClientFrame::DeviceProve`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proof: Option<DeviceProof>,
}

/// A thread row cut to the fields a list draws ([`SLIM_THREAD`]), in JSON:
/// what a thread row holds in a catch-up taken in parts ([`Hello::parts`]).
/// The rest comes when the client asks for the row ([`Wanted::Threads`]) or
/// with the row's next change.
pub fn slim_thread(thread: &crate::Thread) -> String {
    let Ok(serde_json::Value::Object(mut fields)) = serde_json::to_value(thread) else {
        return "{}".into();
    };
    // Who a turn is for counts only while it runs: the hub keeps it after the
    // turn ends, and a list has no use for it then.
    let running = fields.get("state").and_then(|state| state.as_str()) == Some("running");
    fields.retain(|field, value| SLIM_THREAD.contains(&field.as_str()) && !(SLIM_WHEN_SET.contains(&field.as_str()) && unset(value)) && (running || field != "turn_by"));
    serde_json::to_string(&fields).unwrap_or_else(|_| "{}".into())
}

/// Of [`SLIM_THREAD`], the fields left out where they are empty (`null` or
/// `[]`), so most rows of a catch-up do not grow by them.
pub const SLIM_WHEN_SET: &[&str] = &["model", "harness", "place", "pinned_place", "outcomes", "queued", "assistant", "waits_on_helpers"];

fn unset(value: &serde_json::Value) -> bool {
    value.is_null() || value.as_array().is_some_and(|a| a.is_empty())
}

/// The fields of a thread row a list draws: see [`slim_thread`].
pub const SLIM_THREAD: &[&str] = &[
    "id",
    "project",
    "title",
    "role",
    "state",
    "origin",
    "parent",
    "pinned",
    // Kept out of auto-settle (`thread.set_auto_settle`): the row's menu ticks
    // Don't auto settle from it. Left out when false, as the row leaves it.
    "no_auto_settle",
    "rank",
    // Orders its list with `rank`. Left out where none (the row skips it).
    "bumped_rev",
    "snoozed_until",
    "last_seq",
    "last_line",
    "last_at",
    "turn",
    "running_since",
    // Who sent the message the turn took, kept only while the thread runs: a
    // member's own turn with Hive takes none of Hive's `at_once`, so a list
    // counts a role's running threads as the hub does.
    "turn_by",
    // When a person first wrote in it, kept at rest too: what tells an
    // agent's discussion a member wrote in from one they never did, as the
    // hub does (`Thread::members_discussion`), once `turn_by` is gone.
    // Left out where none (the row skips it).
    "joined_at",
    // A project's "Project setup" discussion: the member's from the start,
    // listed in Discussions before he writes in it. Left out where false.
    "project_setup",
    "last_turn",
    // Its wait for a turn cancelled with messages still queued: read with
    // `queued`, so a device never says such a thread is starting. Left out
    // where none (the row skips it).
    "wait_cancelled_at",
    "quiet",
    "model",
    "harness",
    "place",
    "pinned_place",
    "outcomes",
    "queued",
    // The commands members' messages in `queued` came with: a device tells
    // the copy of its own send by them.
    "sent_with",
    "reply_sent",
    "handle",
    "hue",
    "rev",
    "created_rev",
    "assistant",
    // What it waits on in the background, so a list folds it into Waiting:
    // its harness's own background work, its helpers. Each left out where
    // unset (the row skips false and empty lists), so an idle row grows by
    // nothing. A peer wait is left out: it lasts only while a turn runs.
    "holds_work",
    "waits_on_helpers",
    "helper_wait_indefinite",
];

/// A project's board came on screen (`board.sub`), or (no project) left
/// it. While it is, the hub pushes the messages that change in `scope`
/// (`*`, `dev/`, `dev/hub`) as frames, from the seq after `after`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BoardWatch {
    #[serde(default)]
    pub project: Option<ProjectId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    /// The newest seq the client holds: frames resume after it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<u64>,
    /// The revision the client's own read was at: with it, every message
    /// changed after it (new, edited, replied to) is pushed, so nothing
    /// between that read and the live frames is lost.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rev: Option<Revision>,
}

/// A list of deliverables and pages came on screen (`watch`), or left it.
/// Another while one is watched takes its place: a line watches one scope.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DeliverablesWatch {
    /// False, or left out: nothing is watched any more.
    #[serde(default)]
    pub watch: bool,
    /// The project whose list it is; none for the whole workspace's: every
    /// project's, and work outside projects.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectId>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct View {
    #[serde(default)]
    pub project: Option<ProjectId>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OpenThread {
    pub thread: ThreadId,
    /// The number of the last piece the client has of it. Zero: none.
    #[serde(default)]
    pub have: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CloseThread {
    pub thread: ThreadId,
}

/// A page of a thread's stored pieces, answered with [`Pieces`] carrying the
/// same `req`. One of three, the first given of `around`, `after`, `before`:
///
/// - `before`: the pieces numbered below it, the `limit` nearest to it (an
///   older page). What every client sent before `page_window`.
/// - `after`: the pieces numbered above it, the `limit` nearest to it (a
///   newer page, read on from a window away from the live tail).
/// - `around`: a window of at most `limit` pieces with piece `around` in its
///   middle, as near as the thread's ends allow (a jump far back in one
///   round trip). The answer says [`Pieces::window`].
///
/// None of them: the thread's last page. `after` and `around` are only sent
/// to a hub that said [`PAGE_WINDOW_FEATURE`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PageRequest {
    pub req: u64,
    pub thread: ThreadId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub around: Option<u64>,
    /// How many stored pieces at most. Left out, the hub's own page size.
    #[serde(default)]
    pub limit: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DetailRequest {
    pub req: u64,
    pub thread: ThreadId,
    /// The number of the action's piece.
    pub seq: u64,
}

/// Rows a client does not always hold, one request each.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GetRequest {
    pub req: u64,
    #[serde(flatten)]
    pub what: Wanted,
}

/// Whether a usage dashboard's ask names no filter: left out on the wire.
fn filter_is_empty(filter: &impl std::ops::Deref<Target = crate::usage::UsageFilter>) -> bool {
    filter.is_empty()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "what", rename_all = "snake_case")]
pub enum Wanted {
    /// The items of a project that are no longer owed and changed after
    /// `since`.
    ClosedItems {
        project: ProjectId,
        #[serde(default)]
        since: Revision,
    },
    /// Thread rows whole, for threads the client holds cut to
    /// [`SLIM_THREAD`] or does not hold (a working set): from a client with
    /// a working set, [`PAGE_ROWS_MOST`] ids at most. A thread the hub does
    /// not hold is left out.
    Threads { threads: Vec<ThreadId> },
    /// The jobs of a thread a working set may not hold
    /// ([`WORKING_SET_JOBS_FEATURE`]): its own, and those whose end wakes it
    /// (`Job::notify_thread`), the newest [`PAGE_ROWS_MOST`] at most.
    /// Answered by [`FeedFrame::Got`]; a thread the hub does not hold has
    /// none.
    ThreadJobs { thread: ThreadId },
    /// A page and one version's content, to read in full: the latest
    /// version when none is named. Answered with [`PageRead`].
    Page {
        page: PageId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        version: Option<u32>,
    },
    /// A picture an icon names, by where the hub keeps it. Answered with
    /// [`PictureRead`].
    Picture { at: String },
    /// One page of a folder on a machine, read by that machine's node: a
    /// member reads anything on his own machines (`~` is that machine's
    /// home, and the page says the folder it resolved to). `node` names the
    /// machine; else the place's, else the one connected. Answered by
    /// [`FeedFrame::Files`] with `page`.
    Folder {
        /// The machine to read on: answered as offline when it is not
        /// connected.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        node: Option<NodeId>,
        #[serde(default)]
        place: Option<PlaceId>,
        #[serde(default)]
        project: Option<ProjectId>,
        path: String,
        /// The name the previous page ended at.
        #[serde(default)]
        after: Option<String>,
        #[serde(default)]
        limit: Option<u32>,
    },
    /// A piece of a file on a machine, as [`Wanted::Folder`]. Answered by
    /// [`FeedFrame::Files`] with `piece`, which names the machine it was
    /// read on. A file read a piece at a time sends that machine as `node`
    /// with every piece after the first (`node: piece.node`), so it all
    /// comes from one machine; the hub also keeps a thread's file found by
    /// asking several machines on the one that answered its first piece,
    /// for a while.
    File {
        /// The machine to read on, as [`Wanted::Folder`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        node: Option<NodeId>,
        #[serde(default)]
        place: Option<PlaceId>,
        #[serde(default)]
        project: Option<ProjectId>,
        path: String,
        #[serde(default)]
        offset: u64,
        #[serde(default)]
        length: Option<u64>,
        /// A file a thread made or names (a link in its reply): read on the
        /// machine the thread runs on (else its place's; with neither, the
        /// connected machines are asked and the first that has it answers).
        /// A path that is not absolute is in the thread's folder.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thread: Option<ThreadId>,
    },
    /// Every setting, with the schemas of the commands that change it, as
    /// the record lists them (`pill_proto::settings_json`): what a client
    /// draws its settings from. Answered by [`FeedFrame::Settings`].
    Settings,
    /// What a node's machine has, for first run: its harnesses (installed,
    /// signed in), the forge tools signed in (host and login) and the git
    /// repositories under `folders`. The node's last answer unless `fresh`
    /// or `folders` is given. Answered by [`FeedFrame::Found`].
    Found {
        node: NodeId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        folders: Option<Vec<String>>,
        #[serde(default)]
        fresh: bool,
    },
    /// What a thread's turn changed in its folder, read by its node: each
    /// file with its git status and unified patch, the branch, and notes
    /// on lines from checks and review. Answered by [`FeedFrame::Changes`].
    Changes {
        thread: ThreadId,
        #[serde(default)]
        scope: ChangesScope,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        base: Option<String>,
        /// With scope `turn`: that turn's changes from its checkpoints (any
        /// transcript seq of the turn names it). Left out: the last turn.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        turn_seq: Option<u64>,
    },
    /// Hive's few lines on what moved, closed or got stuck in a project
    /// since the member last looked. Answered by [`FeedFrame::SinceSeen`].
    SinceSeen { project: ProjectId },
    /// What a thread sent on a channel (`channel.send`), as the record
    /// wrote it (`channel.sent`), oldest first. Answered by
    /// [`FeedFrame::ChannelSent`].
    ChannelSent { thread: ThreadId },
    /// The channels of a project's message board, by name. Answered by
    /// [`FeedFrame::Got`] with `board_channel` rows.
    BoardChannels { project: ProjectId },
    /// One of the board's reads (`board.read`, `board.tasks`,
    /// `board.leases`, `board.schedules`, `board.search`...), with its
    /// arguments, as the member. Answered by [`FeedFrame::BoardGot`].
    BoardRead {
        name: String,
        #[serde(default)]
        args: Value,
    },
    /// The subscription providers the hub signs in and reaches, as the
    /// `providers.list` read gives them (public fields only, never a client
    /// secret): what a client offers to add. Answered by
    /// [`FeedFrame::Providers`].
    Providers,
    /// One of the reads, by its name (`sandboxes.list`, `hub.move_preflight`,
    /// `places.list`...), as the member. Answered by [`FeedFrame::ReadGot`].
    Read {
        name: String,
        #[serde(default)]
        args: serde_json::Value,
    },
    /// The usage dashboard for a window: totals, the series over time, the
    /// breakdowns, the rhythm and the price rows, valued at API list prices
    /// (`docs/usage.md`). With `live`, the connection is sent
    /// [`FeedFrame::UsageTick`] as usage lands, until a later ask without
    /// it. Answered by [`FeedFrame::UsageDashboard`].
    UsageDashboard {
        #[serde(default)]
        range: crate::usage::UsageRange,
        /// IANA; left out, the hub's usage time zone.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tz: Option<String>,
        #[serde(default)]
        group_by: crate::usage::UsageGroup,
        /// Boxed: its sets (threads and outcomes too) would make every
        /// ask as large as this one. The same on the wire.
        #[serde(default, skip_serializing_if = "filter_is_empty")]
        filter: Box<crate::usage::UsageFilter>,
        #[serde(default)]
        live: bool,
    },
    /// The usage settings, after `change` when one is given: time zone,
    /// prices of the member's own, monthly plans. Answered by
    /// [`FeedFrame::UsageSettings`].
    UsageSettings {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        change: Option<crate::usage::UsageChange>,
    },
    /// Speech written down by the hub's transcription model, then cleaned
    /// up by its cleanup model unless `skip_cleanup`. The audio is base64,
    /// at most [`crate::dictation::DICTATION_AUDIO_MOST`] bytes decoded,
    /// of a type in [`crate::dictation::AUDIO_TYPES`]. Answered by
    /// [`FeedFrame::DictationResult`], `needs_setup` when no model is
    /// chosen yet. `project` and `thread` say where the member speaks
    /// from: the hub adds the names of the projects seen from there to the
    /// vocabulary, the thread's own project first (the thread's project wins
    /// over `project`). Both are left out by an older client.
    DictationTranscribe {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project: Option<ProjectId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thread: Option<ThreadId>,
        audio_base64: String,
        mime_type: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        filename: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        skip_cleanup: Option<bool>,
    },
    /// How dictation stands: the settings, and each local model as the hub
    /// has it now. Answered by [`FeedFrame::DictationStatus`].
    DictationStatus,
    /// The member began to dictate from `project` / `thread` (as
    /// [`Wanted::DictationTranscribe`] will say): the hub readies what the
    /// recording's transcription and cleanup will need (its HTTPS client,
    /// a standby of the cleanup harness on its node) while they speak.
    /// Never a model request, never kept. Answered at once by an empty
    /// [`FeedFrame::Got`]; an older hub answers `failed`
    /// ([`Wanted::Unknown`]), which the client passes over.
    DictationWarm {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project: Option<ProjectId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thread: Option<ThreadId>,
    },
    /// A recording streamed while the member speaks begins: 16-bit mono
    /// PCM at `rate` ([`crate::dictation::PCM_STREAM_RATE`], the one rate
    /// taken) follows in [`Wanted::DictationChunk`]s, and
    /// [`Wanted::DictationEnd`] has it written down as
    /// [`Wanted::DictationTranscribe`] would. `id` is the client's
    /// ([`crate::dictation::stream_id_ok`]), kept for this connection alone:
    /// another connection never reaches it. `project`, `thread` and
    /// `skip_cleanup` as for [`Wanted::DictationTranscribe`]. Offered by a
    /// hub whose [`crate::dictation::DictationStatus::streaming_pcm`] says
    /// so. Answered by an empty [`FeedFrame::Got`].
    ///
    /// With `mime_type` (one of [`crate::dictation::AUDIO_TYPES`]) the pieces
    /// are the recording's own bytes as the client recorded it (WebM, M4A),
    /// of any length each, `rate` is not read, and `filename` names it as
    /// for [`Wanted::DictationTranscribe`]: only for a hub that said
    /// [`DICTATION_CHUNKED_AUDIO_FEATURE`].
    DictationBegin {
        id: String,
        #[serde(default)]
        rate: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project: Option<ProjectId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thread: Option<ThreadId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        skip_cleanup: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mime_type: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        filename: Option<String>,
    },
    /// The next piece of a streamed recording: `seq` counts from 0 with no
    /// gap, and `pcm_b64` is base64 of an even number of bytes (any number,
    /// where the recording comes as it was recorded), at most
    /// [`crate::dictation::DICTATION_CHUNK_MOST`] decoded. A piece out of
    /// turn, too large, or past what one recording holds is refused, and
    /// the recording is dropped. Answered by an empty [`FeedFrame::Got`].
    DictationChunk {
        id: String,
        seq: u32,
        pcm_b64: String,
    },
    /// A streamed recording is over: PCM is written down as a 16 kHz WAV,
    /// with no converter on the hub's machine, and one that came as it was
    /// recorded as if it had been sent whole. Answered by
    /// [`FeedFrame::DictationResult`], as [`Wanted::DictationTranscribe`].
    DictationEnd {
        id: String,
    },
    /// A streamed recording is called off: whatever the hub holds of it
    /// goes. One already ended or never begun is no error. Answered by an
    /// empty [`FeedFrame::Got`].
    DictationAbort {
        id: String,
    },
    /// How read aloud stands on the hub: the settings, each local model as
    /// the hub has it now, the presets. Answered by
    /// [`FeedFrame::TtsStatus`]; an older hub answers `failed`
    /// ([`Wanted::Unknown`]).
    TtsStatus,
    /// Speak `text` (at most [`crate::tts::TTS_TEXT_MOST`] bytes) with the
    /// hub's local model or cloud provider, as the `tts` row says. `voice`
    /// and `rate` ([`crate::tts::TTS_RATE_LEAST`] to
    /// [`crate::tts::TTS_RATE_MOST`]) replace the row's for this once.
    /// `session_id` is the client's ([`crate::tts::session_id_ok`]), kept
    /// for this connection alone: another connection never reaches it.
    /// Answered by [`FeedFrame::TtsStarted`] (or [`FeedFrame::TtsError`]
    /// with its `req`), then the audio comes as [`FeedFrame::TtsChunk`]s to
    /// this connection only, and [`FeedFrame::TtsEnd`] or
    /// [`FeedFrame::TtsError`] closes it: none of them before its
    /// `TtsStarted`. The text is never kept nor logged.
    ///
    /// A new session of the same connection ends the one before, as
    /// [`Wanted::TtsCancel`] does: at once, in the order asked, and with no
    /// word of it (no `TtsEnd`, no `TtsError`). So does one asked for under
    /// the id of the one before, which it replaces: what comes under that
    /// id before the new one's `TtsStarted` (told by its `req`) is the old
    /// one's, and all after it the new one's. One ended before it was
    /// answered is answered by a `TtsError` with its `req`. An ask refused
    /// for what it says itself (its id, its text, its pace) ends nothing;
    /// one the hub's settings refuse has ended the one before already.
    TtsSpeak {
        // `rate` is written first: a `get`'s fields go in one order for
        // every `what` (`client/sync/src/frames.ts`), where `rate` comes
        // before the fields only this one has.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rate: Option<f32>,
        session_id: String,
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        voice: Option<String>,
    },
    /// A spoken session is called off at once: what the hub runs for it
    /// stops, and no more of its audio is sent. One already ended or never
    /// begun is no error. Answered by an empty [`FeedFrame::Got`].
    TtsCancel {
        session_id: String,
    },
    /// A harness's own account on the member's machines (Muse Code), kept
    /// in its home inside each node's folder: how it stands on each paired
    /// machine (`status`, every machine unless one is named), or a
    /// device-code sign-in started or called off, or a sign-out, on the
    /// machine named. The member's own: never a thread's. Answered by
    /// [`FeedFrame::HarnessSignIn`].
    HarnessSignIn {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        node: Option<NodeId>,
        harness: String,
        #[serde(default)]
        action: crate::wire::HarnessSignInAction,
    },
    /// An installed harness's CLI on the member's machines: how it stands
    /// against its newest release on each paired machine (`status`, or
    /// `check` to look upstream now; every machine unless one is named), or
    /// an update applied or called off on the machine named. The member's
    /// own: never a thread's. Answered by [`FeedFrame::HarnessUpdates`].
    HarnessUpdates {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        node: Option<NodeId>,
        harness: String,
        #[serde(default)]
        action: crate::wire::HarnessUpdatesAction,
    },
    /// The member's own sign-ins for a View (`pill.auth`): how one stands,
    /// every one the View may use, one connected or one let go. `page` is
    /// the View (needed for its own, `scope: page`); a View in a sealed
    /// project uses its own alone. Only ever the member's own: never an
    /// agent's, never another member's, and never a value back. Answered by
    /// [`FeedFrame::SidebarPageAuth`].
    SidebarPageAuth {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        page: Option<crate::ids::SidebarPageId>,
        #[serde(default)]
        scope: crate::sidebar_page::PageAuthScope,
        provider: String,
        #[serde(default)]
        action: crate::sidebar_page::PageAuthClientAction,
    },
    /// One page of threads a client with a working set
    /// ([`WORKING_SET_FEATURE`]) does not hold: those of `project` (Home's
    /// alone with `home_only`; every place when neither), of `bucket`,
    /// after the cursor a page before gave (`after`), `limit` of them
    /// (50 when none is said; 1 to [`PAGE_ROWS_MOST`]). Answered by
    /// [`FeedFrame::ThreadsPage`], thread rows cut to [`SLIM_THREAD`] with
    /// the member's `seen` rows of them; a cursor that cannot be read is
    /// answered `failed`.
    ///
    /// On a line where both said [`THREADS_PAGE_FILTERS_FEATURE`], the page
    /// is narrowed by every filter given, each on its own, before it is cut
    /// (its `total` counts what matches them all):
    /// - `query`: the title holds it, case aside; trimmed, an empty one is
    ///   none, and one longer than [`THREADS_PAGE_QUERY_MAX`] characters is
    ///   answered `failed`;
    /// - `hidden_hub`: true, the hub's hidden check-ins alone; false, all
    ///   but them;
    /// - `contact`: a contact's conversations (no routine's run): those a
    ///   channel began with them, and the Assistant's sessions with them
    ///   (never their linked agent's);
    /// - `channel`: those on that line, as `contact` reads them; with both,
    ///   the same source says both;
    /// - `routine`: the threads a routine opened;
    /// - `origin_thread`: the threads a thread started.
    ///
    /// On a line where both said [`THREADS_PAGE_SCOPES_FEATURE`], also:
    /// - `outcome`: the hub's workers that bear on an outcome: scoped to it
    ///   or one of its parts (at any depth), or to a task in any of them
    ///   (linked to one, or an open item of one); never a project's;
    /// - `search_kind`: a project's Discussions as the app lists them, or
    ///   every other thread, as `threads.search` tells them apart (a hidden
    ///   check-in is neither).
    ThreadsPage {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project: Option<ProjectId>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        home_only: bool,
        #[serde(default, skip_serializing_if = "ThreadPageBucket::is_all")]
        bucket: ThreadPageBucket,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        outcome: Option<crate::ids::OutcomeId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        limit: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        query: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hidden_hub: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        contact: Option<ContactId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        channel: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        routine: Option<crate::ids::RoutineId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        origin_thread: Option<ThreadId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        search_kind: Option<ThreadPageSearchKind>,
    },
    /// One page of the notices, newest first, as [`Wanted::ThreadsPage`]:
    /// of `project`, Home's alone with `home_only`, or all. Answered by
    /// [`FeedFrame::NoticesPage`], with the rows (cut) of their threads:
    /// who posted each, else the one it is about.
    NoticesPage {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project: Option<ProjectId>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        home_only: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        limit: Option<u32>,
    },
    /// One page of the open items a working set does not hold: those of
    /// `project` (Home's alone with `home_only`; every project's when
    /// neither), and of `outcome` within them when one is named, in their
    /// order (`rank`, then the oldest made), as [`Wanted::ThreadsPage`].
    /// Answered by [`FeedFrame::ItemsPage`], each item with its links to
    /// things (`item_thing`).
    ///
    /// On a line where both said [`ITEMS_PAGE_NO_OUTCOME_FEATURE`],
    /// `no_outcome` narrows it to the items in no outcome; with an
    /// `outcome` too it is answered `failed`.
    ItemsPage {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project: Option<ProjectId>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        home_only: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        outcome: Option<crate::ids::OutcomeId>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        no_outcome: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        limit: Option<u32>,
    },
    /// Open items by id, each with its links to things (`item_thing`), for
    /// items a working set does not hold: [`PAGE_ROWS_MOST`] ids at most.
    /// An item the hub does not hold open is left out. Answered by
    /// [`FeedFrame::Got`].
    Items { items: Vec<crate::ids::ItemId> },
    /// A metered integration session's last frames, oldest first: `limit`
    /// of them (all it holds, at most
    /// [`crate::integration_sessions::INTEGRATION_SESSION_FRAMES_MOST`],
    /// when none is said). Held in the hub's memory alone. Answered by
    /// [`FeedFrame::IntegrationSessionFrames`].
    IntegrationSessionFrames {
        session_id: crate::ids::IntegrationSessionId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        limit: Option<u16>,
        /// The live view the screen holds stopped answering (a Run Cloud
        /// viewer's signed token ran out, `ios-simulator:auth-error`): the
        /// hub asks its provider for a fresh one first, at most once every
        /// 15 seconds a session, one ask at a time.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        refresh_live_url: bool,
    },
    /// A standalone terminal opened on a machine or cloud sandbox
    /// ([`crate::terminal`]): a login shell in `cwd` (its home when none),
    /// `cols` × `rows`. The owner's alone. Answered by
    /// [`FeedFrame::TerminalOpened`].
    TerminalOpen {
        node: NodeId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cwd: Option<String>,
        cols: u16,
        rows: u16,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        shell: Option<String>,
    },
    /// The terminals of one machine, or of every machine and sandbox
    /// connected (none named). Answered by [`FeedFrame::TerminalListed`].
    TerminalList {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        node: Option<NodeId>,
    },
    /// This line watches a terminal from now on: it is sent its output
    /// after `after_seq` (all its node holds when none) as
    /// [`FeedFrame::TerminalEvent`]s, then each live event. Answered by
    /// [`FeedFrame::TerminalSubscribed`] after the output it lacked.
    TerminalSubscribe {
        node: NodeId,
        terminal_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after_seq: Option<u64>,
    },
    /// This line stops watching a terminal; its shell keeps running.
    /// Answered by [`FeedFrame::TerminalAck`].
    TerminalUnsubscribe { node: NodeId, terminal_id: String },
    /// Input typed into a terminal this line watches, numbered from 1 by
    /// `viewer_id` so it is written once however often it is sent; at most
    /// [`crate::terminal::TERMINAL_INPUT_MOST`] bytes. Taken in the order
    /// sent. Answered by [`FeedFrame::TerminalAck`].
    TerminalInput { node: NodeId, terminal_id: String, viewer_id: String, seq: u64, data_b64: String },
    /// A terminal this line watches resized. Answered by
    /// [`FeedFrame::TerminalAck`].
    TerminalResize { node: NodeId, terminal_id: String, cols: u16, rows: u16 },
    /// The owner's own input on the desktop `thread` drives, which this line
    /// took over ([`crate::cua::CUA_TAKEOVER_COMMAND`]). Taken in the order
    /// sent, passed to the machine and kept nowhere. Answered by
    /// [`FeedFrame::TerminalAck`]. Only to a hub that says
    /// [`crate::cua::CUA_TAKEOVER_CLIENT_FEATURE`].
    CuaInput {
        /// One more for each input of the line's.
        seq: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        node: Option<NodeId>,
        thread: ThreadId,
        event: crate::cua::CuaHumanInput,
    },
    /// A terminal's shell ended and its output let go. Answered by
    /// [`FeedFrame::TerminalAck`].
    TerminalClose { node: NodeId, terminal_id: String },
    /// How a terminal stands (whether closing it would end a program).
    /// Answered by [`FeedFrame::TerminalStatus`].
    TerminalStatus { node: NodeId, terminal_id: String },
    /// The text on a machine's clipboard, because the owner asked for it by
    /// a control of their own: never because of anything a terminal printed.
    /// The owner's alone, and only of a machine whose remote commands are on.
    /// Answered by [`FeedFrame::TerminalClipboard`].
    TerminalClipboardRead { node: NodeId },
    /// Something a newer client asks for: answered `failed`, and the line
    /// stays open.
    #[serde(other)]
    Unknown,
}

/// Which threads a page of [`Wanted::ThreadsPage`] holds. A listed
/// discussion is a thread a list shows (not a hidden check-in, a worker the
/// hub dispatched, a routine's unlisted run nor a helper): Home's threads,
/// or a project's discussions with Hive.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThreadPageBucket {
    /// Archived listed discussions, the most lately active first.
    Settled,
    /// Every thread that is no listed discussion (workers, check-ins,
    /// routine runs, helpers), the most lately active first.
    Agent,
    /// Listed discussions not archived, as a list orders them: pinned
    /// first, then the member's order, then the newest made.
    Listed,
    /// Every thread, the most lately active first.
    #[default]
    All,
    /// A bucket from a newer client: the page is answered `failed`, and
    /// the line stays open.
    #[serde(other)]
    Unknown,
}

impl ThreadPageBucket {
    pub fn is_all(&self) -> bool {
        *self == ThreadPageBucket::All
    }
}

/// Which of search's kinds a page of [`Wanted::ThreadsPage`] holds
/// (`search_kind`), as `threads.search` tells them apart
/// ([`crate::reads::ThreadSearchKind`]): a project's Discussions as the app
/// lists them, or every other thread. Its own type on the line, so a kind
/// from a newer client is answered `failed` and the line stays open, as an
/// unknown bucket is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThreadPageSearchKind {
    Discussions,
    Threads,
    /// A kind from a newer client: the page is answered `failed`.
    #[serde(other)]
    Unknown,
}

impl ThreadPageSearchKind {
    /// The kind of `threads.search` it is; none for one this hub does not know.
    pub fn known(self) -> Option<crate::reads::ThreadSearchKind> {
        match self {
            ThreadPageSearchKind::Discussions => Some(crate::reads::ThreadSearchKind::Discussions),
            ThreadPageSearchKind::Threads => Some(crate::reads::ThreadSearchKind::Threads),
            ThreadPageSearchKind::Unknown => None,
        }
    }
}

/// A command, as the client sends it. Who sends it is the member the
/// connection's token belongs to; a client never says.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CommandFrame {
    /// Chosen by the client and never used again for another command.
    pub id: CommandId,
    /// The command's name, as in the record's list.
    pub name: String,
    #[serde(default)]
    pub args: Value,
    /// Rows and the revisions the client saw.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub expect: Vec<Expect>,
    /// The bytes that came after its JSON in a binary message
    /// ([`FLAG_BINARY`]): an `attachment.upload` piece's, in place of `data`.
    #[serde(skip)]
    pub raw: Option<RawBytes>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ping {
    #[serde(default)]
    pub n: u64,
}

// ---------------------------------------------------------------------------
// Hub to client
// ---------------------------------------------------------------------------

/// What a hub sends.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum FeedFrame {
    /// The answer to [`Hello`].
    Welcome(Welcome),
    /// Changes to rows the client holds.
    Rows(Rows),
    /// Every collection is at `rev`.
    CaughtUp(CaughtUp),
    /// The client fell behind: what was waiting for it was dropped, and a
    /// catch-up from what it has follows.
    Behind(Behind),
    /// A command was applied.
    Done(Done),
    /// A command was refused. Nothing changed.
    Refused(Refused),
    /// A run of a thread's pieces.
    Pieces(Pieces),
    /// One piece of an open thread, as it arrived.
    Piece(OnePiece),
    /// The threads whose last pieces the hub keeps current for this client.
    Warm(Warm),
    /// The answer to [`DetailRequest`].
    Detail(DetailReply),
    /// The answer to [`GetRequest`].
    Got(Got),
    /// The answer to a [`GetRequest`] for a folder or a file.
    Files(FilesGot),
    /// The answer to a [`GetRequest`] for a page: the row, and the content
    /// of the version asked for.
    PageRead(PageRead),
    /// The answer to a [`GetRequest`] for a picture.
    PictureRead(PictureRead),
    /// The answer to a [`GetRequest`] for the settings.
    Settings(SettingsGot),
    /// A request, or the opening of a thread, could not be answered.
    Failed(Failed),
    Pong(Ping),
    /// The hub is about to close the connection, and why.
    Bye(Bye),
    /// The workspace's health mark, whole.
    Health(HealthFrame),
    /// The answer to [`Pair`].
    Paired(Paired),
    /// Before the answer to [`Pair`]: it waits for a member's approval.
    PairWaiting(PairWaiting),
    /// The answer to [`ClientFrame::DeviceProve`].
    DeviceChallenge(DeviceChallenge),
    /// The answer to [`ClientFrame::DeviceKeyAdd`].
    DeviceKeyKept(DeviceKeyKept),
    /// The answer to a [`Wanted::Read`].
    ReadGot(ReadGot),
    /// The address a harness's own sign-in on a node asks to be opened:
    /// sent to the member's devices that are connected, kept nowhere.
    SignInLink(SignInLink),
    /// An open thread's turn failed on an account its person must verify,
    /// and the one-time address to do it at. Sent only to a client of the
    /// workspace's owner that has that thread open ([`ClientFrame::Open`]),
    /// as it comes and again as one opens it while it stands, and written
    /// nowhere.
    VerificationRequired(crate::verification::VerificationRequired),
    /// An open thread's verification stands no longer.
    VerificationCleared(crate::verification::VerificationCleared),
    /// How the catchers of a sign-in's return stand: sent to the member's
    /// devices that are connected, kept nowhere. `caught` is the word to
    /// finish it.
    OauthCapture(OauthCaptureSaid),
    /// What a node's machine has, for [`Wanted::Found`].
    Found(FoundGot),
    /// What a thread's turn changed, for [`Wanted::Changes`].
    Changes(ChangesGot),
    /// What moved since the member looked, for [`Wanted::SinceSeen`].
    SinceSeen(SinceSeenGot),
    /// What a thread sent on a channel, for [`Wanted::ChannelSent`].
    ChannelSent(ChannelSentGot),
    /// A board read's answer, for [`Wanted::BoardRead`].
    BoardGot(BoardGot),
    /// Messages of a board on screen that changed, whole, in seq order:
    /// coalesced over 16 to 50 ms, at most 256 to a frame.
    BoardFrame(BoardFrame),
    /// More changed than one frame carries: read the range.
    BoardGap(BoardGap),
    /// The subscription providers the hub knows, for [`Wanted::Providers`].
    Providers(ProvidersGot),
    /// A message board on screen changed: which channels. Sent only while a
    /// client watches that board ([`ClientFrame::Board`]); it reads what it
    /// wants again.
    Board(BoardChanged),
    /// Deliverables or pages a client watches changed: which. Sent only
    /// while it watches them ([`ClientFrame::Deliverables`]); it reads what
    /// it shows again.
    Deliverables(DeliverablesChanged),
    /// The usage dashboard, for [`Wanted::UsageDashboard`].
    UsageDashboard(crate::usage::UsageDashboardGot),
    /// Usage that landed since the last tick, for a live dashboard.
    UsageTick(crate::usage::UsageTick),
    /// The usage settings, for [`Wanted::UsageSettings`].
    UsageSettings(crate::usage::UsageSettingsGot),
    /// What a dictation gave, for [`Wanted::DictationTranscribe`].
    DictationResult(DictationResultGot),
    /// How dictation stands, for [`Wanted::DictationStatus`].
    DictationStatus(DictationStatusGot),
    /// How read aloud stands on the hub, for [`Wanted::TtsStatus`].
    TtsStatus(TtsStatusGot),
    /// A spoken session began, for [`Wanted::TtsSpeak`]: its audio follows.
    TtsStarted(TtsStarted),
    /// A piece of a spoken session's audio, to the connection that asked
    /// alone, in `seq` order from 0. Kept nowhere.
    TtsChunk(TtsChunk),
    /// A spoken session's audio is all sent.
    TtsEnd(TtsEnd),
    /// A spoken session could not begin, or stopped: why, in words. Never
    /// the text.
    TtsError(TtsError),
    /// How a harness's own account stands on the member's machines, for
    /// [`Wanted::HarnessSignIn`].
    HarnessSignIn(HarnessSignInGot),
    /// How an installed harness's CLI stands on the member's machines, for
    /// [`Wanted::HarnessUpdates`].
    HarnessUpdates(HarnessUpdatesGot),
    /// One live picture-in-picture frame of the desktop an open thread
    /// drives with computer use. Sent only to a client that has that thread
    /// open ([`ClientFrame::Open`]), never to another, and kept nowhere.
    CuaPip(crate::cua::CuaPipFrameEvent),
    /// A live screen of an open thread whose pictures are held back from
    /// this line, in words. Sent only to a client that asked for them to be
    /// ([`Pace::defer_live_screens`]), in place of [`FeedFrame::CuaPip`] and
    /// [`FeedFrame::IntegrationPip`].
    LiveScreenHeld(LiveScreenHeld),
    /// A notification, for a client that takes them
    /// ([`crate::notifications::NOTIFICATIONS_FEATURE`]): shown in place,
    /// or as the system's own on a desktop app. Kept nowhere.
    Notify(crate::notifications::ClientNotification),
    /// Notifications with this collapse id leave the screen: their ask was
    /// answered, their notice read. An empty one names none, and only the
    /// badge is set. For a client that takes them.
    NotifyDismiss(crate::notifications::NotifyDismiss),
    /// One key of a View's store changed: a key of the member's own store
    /// (`scope: "member"`, its `window.localStorage` included) to that
    /// member's connected devices alone, or of the View's shared store to
    /// every member's. Kept nowhere.
    SidebarPageStoreChanged(SidebarPageStoreChanged),
    /// A mounted View's contract slot changed (Foundations F2): its rows
    /// (`invalidate`), its binding or the mount (`reset`), or nothing serves
    /// it now (`unavailable`). To the devices of the member whose lease it
    /// is alone; never a row, a provider or a profile. Kept nowhere.
    ViewContractChanged(ViewContractChanged),
    /// How the member's sign-ins for a View stand, for
    /// [`Wanted::SidebarPageAuth`]: never a value.
    SidebarPageAuth(SidebarPageAuthGot),
    /// One of the member's sign-ins for Views was connected, renewed by a
    /// run, or let go: to that member's connected devices alone, never a
    /// value. Kept nowhere.
    SidebarPageAuthChanged(SidebarPageAuthChanged),
    /// A page of threads, for [`Wanted::ThreadsPage`].
    ThreadsPage(PageGot),
    /// A page of notices, for [`Wanted::NoticesPage`].
    NoticesPage(PageGot),
    /// A page of open items, for [`Wanted::ItemsPage`].
    ItemsPage(PageGot),
    /// One live frame of a metered integration session (a cloud simulator,
    /// a cloud browser). Sent only to a client that has the session's
    /// thread open ([`ClientFrame::Open`]), never to another, and kept
    /// nowhere.
    IntegrationPip(crate::integration_sessions::IntegrationPipFrameEvent),
    /// A session's last frames, for [`Wanted::IntegrationSessionFrames`].
    IntegrationSessionFrames(crate::integration_sessions::IntegrationSessionFramesGot),
    /// A running cloud browser's whole live view, as it arrives or changes:
    /// sent only to a client that has the session's thread open, kept
    /// nowhere.
    IntegrationSessionLiveUrl(crate::integration_sessions::IntegrationSessionLiveUrlEvent),
    /// The answer to a [`ClientFrame::SecretIntake`].
    SecretIntakeReply(crate::vault::SecretIntakeReply),
    /// A terminal opened, for [`Wanted::TerminalOpen`].
    TerminalOpened(crate::terminal::TerminalOpened),
    /// Terminals, for [`Wanted::TerminalList`].
    TerminalListed(crate::terminal::TerminalListed),
    /// A terminal this line now watches, for [`Wanted::TerminalSubscribe`].
    TerminalSubscribed(crate::terminal::TerminalSubscribed),
    /// How a terminal stands, for [`Wanted::TerminalStatus`].
    TerminalStatus(crate::terminal::TerminalStatusGot),
    /// Typing, a resize, an unsubscribe or a close was taken.
    TerminalAck(crate::terminal::TerminalAck),
    /// One event of a terminal this line watches: sent only to it, and
    /// kept nowhere.
    TerminalEvent(crate::terminal::TerminalEventFrame),
    /// The text on a machine's clipboard, for
    /// [`Wanted::TerminalClipboardRead`]: to the line that asked alone, and
    /// kept nowhere.
    TerminalClipboard(crate::terminal::TerminalClipboardGot),
    /// A frame from a newer hub.
    #[serde(other)]
    Unknown,
}

/// What a dictation gave.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DictationResultGot {
    pub req: u64,
    #[serde(flatten)]
    pub result: crate::dictation::DictationResult,
}

/// How dictation stands.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DictationStatusGot {
    pub req: u64,
    pub status: crate::dictation::DictationStatus,
}

/// How read aloud stands on the hub.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TtsStatusGot {
    pub req: u64,
    pub status: crate::tts::TtsStatus,
}

/// A spoken session began.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TtsStarted {
    /// The [`Wanted::TtsSpeak`] it answers.
    pub req: u64,
    pub session_id: String,
}

/// A piece of a spoken session's audio: whole on its own (a WAV, or PCM
/// as `mime_type` says), at most [`crate::tts::TTS_CHUNK_MOST`] bytes
/// decoded.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TtsChunk {
    pub session_id: String,
    /// From 0, with no gap.
    pub seq: u32,
    pub audio_base64: String,
    /// `audio/wav`, `audio/pcm` (16-bit little-endian), or `audio/mpeg`.
    pub mime_type: String,
    pub sample_rate: u32,
    pub channels: u16,
}

/// A spoken session's audio is all sent.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TtsEnd {
    pub session_id: String,
}

/// A spoken session could not begin, or stopped.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TtsError {
    /// The [`Wanted::TtsSpeak`] it answers, when it never began.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub req: Option<u64>,
    pub session_id: String,
    pub error: String,
}

/// How a harness's own account stands on the member's machines, one row
/// per machine asked, by name.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HarnessSignInGot {
    pub req: u64,
    pub harness: String,
    #[serde(default)]
    pub nodes: Vec<NodeHarnessSignIn>,
}

/// Away: the machine is not connected ([`NodeHarnessSignIn::state`]).
pub const HARNESS_SIGN_IN_OFFLINE: &str = "offline";
/// The machine runs a pill.dev from before in-app sign-in.
pub const HARNESS_SIGN_IN_UNSUPPORTED: &str = "unsupported";

/// How a harness's own account stands on one machine. `state` is the
/// node's ([`crate::wire::HarnessSignInStateFrame::state`]), or the hub's
/// own [`HARNESS_SIGN_IN_OFFLINE`] or [`HARNESS_SIGN_IN_UNSUPPORTED`]. It
/// can carry a secret (the code of a sign-in that waits): sent to the
/// member alone and kept nowhere.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NodeHarnessSignIn {
    pub node: NodeId,
    pub name: String,
    pub online: bool,
    /// Whether the machine signs harnesses in from here.
    pub supported: bool,
    pub state: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verification_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<crate::wire::HarnessSignInUsage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// How an installed harness's CLI stands on the member's machines, one
/// row per machine asked, by name.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HarnessUpdatesGot {
    pub req: u64,
    pub harness: String,
    #[serde(default)]
    pub nodes: Vec<NodeHarnessUpdate>,
}

/// Away: the machine is not connected ([`NodeHarnessUpdate::state`]).
pub const HARNESS_UPDATES_OFFLINE: &str = "offline";
/// The machine runs a pill.dev from before in-app harness updates.
pub const HARNESS_UPDATES_UNSUPPORTED: &str = "unsupported";

/// How an installed harness's CLI stands on one machine. `state` is the
/// node's ([`crate::wire::HarnessUpdatesState::state`]), or the hub's own
/// [`HARNESS_UPDATES_OFFLINE`] or [`HARNESS_UPDATES_UNSUPPORTED`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodeHarnessUpdate {
    pub node: NodeId,
    pub name: String,
    pub online: bool,
    /// Whether the machine checks and updates harnesses from here.
    pub supported: bool,
    pub state: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub installed_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latest_version: Option<String>,
    #[serde(default)]
    pub can_apply: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manual_command: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// While it is `updating` and waits: why, in words for the person.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wait_reason: Option<String>,
}

/// The health row, whole. One for the workspace: the hub works it out, the
/// record does not keep it, and it has no revision. A client holds the last
/// one it was sent. It is sent after `welcome` when the hub has one, and
/// again when it changes, at most once a second.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HealthFrame {
    pub row: Health,
}

/// The address to open to sign an account in, which a harness on one of
/// the member's nodes gave for an account it holds there, and the code to
/// check on that page when it shows one. It can carry a secret: the hub
/// sends it only to the devices of the member who started the sign-in
/// that are connected when it comes, and keeps it nowhere; the record's
/// sign-in row says how the sign-in stands.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SignInLink {
    pub account: String,
    pub link: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
}

/// No machine that could catch the return is connected: it is pasted.
pub const OAUTH_CAPTURE_NONE: &str = "none";
/// A machine was asked to listen and has not said yet.
pub const OAUTH_CAPTURE_STARTING: &str = "starting";
/// Every machine asked said it cannot listen, one at least for another
/// reason than its port being taken: it is pasted.
pub const OAUTH_CAPTURE_UNAVAILABLE: &str = "unavailable";
/// The return was caught and waits with the hub: the member's
/// `account.finish_sign_in` (with nothing pasted) or
/// `integration.remote_mcp_oauth_poll` finishes the sign-in with it.
pub const OAUTH_CAPTURE_CAUGHT: &str = "caught";

/// How the catchers of one sign-in's return stand
/// ([`FeedFrame::OauthCapture`]): of the account's sign-in `account`, or of
/// an integration's `flow_id`. Never the return itself.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OauthCaptureSaid {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flow_id: Option<String>,
    /// [`OAUTH_CAPTURE_NONE`], [`OAUTH_CAPTURE_STARTING`],
    /// [`crate::wire::OAUTH_CAPTURE_LISTENING`] (one machine at least does),
    /// [`crate::wire::OAUTH_CAPTURE_PORT_IN_USE`] (the port is taken on each
    /// asked), [`OAUTH_CAPTURE_UNAVAILABLE`] or [`OAUTH_CAPTURE_CAUGHT`];
    /// open, for a newer hub's.
    pub state: String,
    /// The port the return comes to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
}

/// One key of a View's store, as it is now: its value (none when
/// `removed`) and its own revision. A member's own key reaches only that
/// member's devices.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SidebarPageStoreChanged {
    pub page: crate::ids::SidebarPageId,
    #[serde(default)]
    pub scope: crate::sidebar_page::SidebarPageStoreScope,
    pub key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
    #[serde(default)]
    pub entry_rev: u64,
    #[serde(default)]
    pub removed: bool,
    #[serde(default)]
    pub updated_at: Millis,
}

/// One slot of a mounted View changed ([`FeedFrame::ViewContractChanged`]):
/// which, in what order (`seq`, the hub's, rising), how, and the binding's
/// generation now. Nothing else.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViewContractChanged {
    pub page: crate::ids::SidebarPageId,
    pub slot: String,
    pub seq: u64,
    pub kind: crate::view_contracts::ViewContractChange,
    #[serde(default)]
    pub generation: u64,
}

/// How the member's sign-ins for a View stand: `status` for one
/// (`status`, `connect`, `disconnect`), `items` for every one the View may
/// use (`list`). Never a value.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SidebarPageAuthGot {
    pub req: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<crate::sidebar_page::PageAuthStatus>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<crate::sidebar_page::PageAuthStatus>,
}

/// One of a member's sign-ins for Views, as it stands now: `page` is the
/// View a View's own one is for (none for one of every View's).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SidebarPageAuthChanged {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<crate::ids::SidebarPageId>,
    pub status: crate::sidebar_page::PageAuthStatus,
}

/// What a node's machine has: `node`, `at`, `harnesses`, `git`, `repos`
/// and how each install goes, as setup reads them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FoundGot {
    pub req: u64,
    pub found: Value,
}

/// What a thread's turn changed, shaped for a diff view and a file tree:
/// each file's path, status and patch.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChangesGot {
    pub req: u64,
    pub thread: ThreadId,
    #[serde(default)]
    pub branch: Option<String>,
    #[serde(default)]
    pub files: Vec<ChangedFile>,
    #[serde(default)]
    pub additions: u32,
    #[serde(default)]
    pub deletions: u32,
    #[serde(default)]
    pub truncated: bool,
    /// Failing checks and review comments, each on the line of the new
    /// side it is about.
    #[serde(default)]
    pub notes: Vec<DiffNote>,
}

/// A note on lines of a changed file, from a pull request's checks or its
/// review: what a diff view pins to those lines.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DiffNote {
    pub path: String,
    pub line: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_line: Option<u32>,
    /// `check` (a failing check's line) or `review` (a review comment).
    pub kind: String,
    pub text: String,
    /// Which check, or who wrote it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
}

/// A few plain lines on a project since the member last looked, kept until
/// something in it changes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SinceSeenGot {
    pub req: u64,
    pub project: ProjectId,
    pub lines: Vec<String>,
    /// The revision the member had seen.
    pub since: Revision,
}

/// What a thread sent on a channel, oldest first, as of `rev`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChannelSentGot {
    pub req: u64,
    pub thread: ThreadId,
    pub rev: Revision,
    pub sent: Vec<SentOnChannel>,
}

/// One `channel.send` a thread made: its words, the channel, and who it
/// went to (none for the member on his assistant line).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SentOnChannel {
    /// The event's place in the record's history.
    pub seq: u64,
    pub at: Millis,
    pub channel: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contact: Option<ContactId>,
    /// It went to the member, on his own assistant line.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub member: bool,
    pub messages: Vec<String>,
    /// What files it carried, by name alone (never a path): `Attachment`
    /// for one only the hub knows by id.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<String>,
}

/// Whether the system is well: the mark at the bottom left, its three
/// parts, and what the hub checks. `well` is false only for a fault: a
/// harness not working, or a place away.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Health {
    pub well: bool,
    /// When the hub worked it out.
    pub at: Millis,
    #[serde(default)]
    pub recall: RecallHealth,
    #[serde(default)]
    pub harnesses: Vec<HarnessHealth>,
    #[serde(default)]
    pub places: Vec<PlaceHealth>,
    /// Each place, account, connection, Git account, channel or provider
    /// the hub has checked, as the record keeps its health. Shown, not
    /// counted in `well`: what is down holds the work that needs it.
    #[serde(default)]
    pub checks: Vec<CheckHealth>,
}

/// One thing the hub checks: how it is, when it was last checked and is
/// checked next, and its last day.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CheckHealth {
    pub of: crate::rows::Needs,
    pub state: crate::rows::HealthState,
    #[serde(default)]
    pub reason: String,
    /// Since when it is in this state.
    pub since: Millis,
    pub checked_at: Millis,
    /// When its last check found it at fault: each check that finds the
    /// same fault again moves it. None while it is good, and from the first
    /// good check of one that blocks, whose state is kept until the second.
    /// Left out by a hub from before it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fault_at: Option<Millis>,
    #[serde(default)]
    pub next_check_at: Option<Millis>,
    /// The last day as 24 hourly cells, oldest first, the hour ending now
    /// last: each the worst state of its hour, none before it was first
    /// checked ([`crate::rows::Health::hours`]).
    #[serde(default)]
    pub hours: Vec<Option<crate::rows::HealthState>>,
    /// For a Fix, while it is not good.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diagnostic: Option<Diagnostic>,
    /// A plugin's plan with its provider and what it allows
    /// (`PluginTier`), where its `health` said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tier: Option<crate::tier::PluginTier>,
}

impl CheckHealth {
    /// A health row as the mark shows it at `now`.
    pub fn of_row(row: &crate::rows::Health, now: Millis) -> CheckHealth {
        CheckHealth {
            of: row.of.clone(),
            state: row.state,
            reason: row.reason.clone(),
            since: row.since,
            checked_at: row.checked_at,
            fault_at: (row.state != crate::rows::HealthState::Good && row.good_in_a_row == 0).then_some(row.checked_at),
            next_check_at: row.next_check_at,
            hours: row.hours(now),
            diagnostic: None,
            tier: row.tier.clone(),
        }
    }
}

/// Recall's part, live from the hub's Memory index. `known` is false until
/// the hub has read its index once: the rest is then empty, and is no
/// fault.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RecallHealth {
    #[serde(default)]
    pub known: bool,
    /// How far Memory's index is behind, in whole seconds: since the oldest
    /// session it holds that is not indexed whole yet; 0 when caught up.
    /// Written as a whole number; read from a whole number or (as hubs
    /// before R4C wrote it) a fraction, rounded.
    #[serde(default, deserialize_with = "whole_seconds")]
    pub behind_s: Option<u64>,
    /// Memory's search answered the hub's probe at its last look.
    #[serde(default)]
    pub answering: Option<bool>,
    /// When it last answered.
    #[serde(default)]
    pub last_answered: Option<Millis>,
    /// `ok`, `behind` (indexing, under the threshold) or `error` (behind
    /// past [`RECALL_BEHIND_ERROR_S`] while sessions wait, or not
    /// answering). None until known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<RecallState>,
    /// Sessions indexed whole.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub indexed: Option<u64>,
    /// Sessions waiting for their entries to be indexed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending: Option<u64>,
    /// Sessions their node could not read whole.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed: Option<u64>,
    /// Threads in the work registry: what agents' `recall_search` reads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub threads: Option<u64>,
    /// What went wrong, in words, while not answering.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// For a Fix: the issue and its facts, when it is in error.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diagnostic: Option<Diagnostic>,
}

/// Seconds as a whole number, from a whole number or a fraction (rounded);
/// none for null, a negative or a value that is no number.
fn whole_seconds<'de, D: serde::Deserializer<'de>>(from: D) -> Result<Option<u64>, D::Error> {
    let value: Option<serde_json::Value> = Option::deserialize(from)?;
    Ok(value.and_then(|v| v.as_u64().or_else(|| v.as_f64().filter(|f| f.is_finite() && *f >= 0.0).map(|f| f.round() as u64))))
}

/// Behind more than this, with sessions waiting, Memory is in error.
pub const RECALL_BEHIND_ERROR_S: u64 = 120;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecallState {
    Ok,
    Behind,
    Error,
}

/// What a Status item in error says for its Fix: the template thread it
/// opens is prefilled from it, and the member adds what he knows before
/// sending an agent to look.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Diagnostic {
    /// What it is about: `recall`, `harness`, `place` or `check`.
    pub area: String,
    /// The item, by name: `Memory`, `claude-code`, `MacBook Pro`.
    pub subject: String,
    /// The thread's title: `Memory is 9 minutes behind`.
    pub title: String,
    /// One sentence: what is wrong.
    pub summary: String,
    /// What is known of it, label and value, in order.
    #[serde(default)]
    pub facts: Vec<DiagnosticFact>,
    /// Where an agent looks first.
    #[serde(default)]
    pub look_at: Vec<String>,
    /// The template brief, whole: what a Fix thread opens with.
    pub prompt: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiagnosticFact {
    pub label: String,
    pub value: String,
}

impl Diagnostic {
    /// One built from its parts, its brief written from them.
    pub fn new(area: &str, subject: &str, title: String, summary: String, facts: Vec<(&str, String)>, look_at: Vec<String>) -> Diagnostic {
        let facts: Vec<DiagnosticFact> = facts.into_iter().map(|(label, value)| DiagnosticFact { label: label.to_owned(), value }).collect();
        let mut prompt = format!("Investigate and fix: {title}.\n\n{summary}\n\nWhat the hub sees now:\n");
        for fact in &facts {
            prompt.push_str(&format!("- {}: {}\n", fact.label, fact.value));
        }
        if !look_at.is_empty() {
            prompt.push_str("\nLook first at:\n");
            for at in &look_at {
                prompt.push_str(&format!("- {at}\n"));
            }
        }
        prompt.push_str("\nFind the cause before changing anything, say what you found, fix it, and confirm the Status item is well again.");
        Diagnostic { area: area.to_owned(), subject: subject.to_owned(), title, summary, facts, look_at, prompt }
    }
}

/// One added harness.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct HarnessHealth {
    pub name: String,
    pub working: bool,
    /// Why it is not working, in words.
    #[serde(default)]
    pub why: Option<String>,
    #[serde(default)]
    pub errors_last_hour: u64,
    #[serde(default)]
    pub last_error: Option<ProviderError>,
    /// For a Fix, while it is not working.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diagnostic: Option<Diagnostic>,
}

/// A request a provider answered with an error.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ProviderError {
    pub at: Millis,
    pub status: u64,
    pub reason: String,
}

/// The hub, or a paired node: up, or away since when.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PlaceHealth {
    /// `hub` or `node`.
    pub kind: String,
    #[serde(default)]
    pub id: Option<String>,
    pub name: String,
    pub up: bool,
    #[serde(default)]
    pub away_since: Option<Millis>,
    /// When its last heartbeat came, while it is connected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beat_at: Option<Millis>,
    /// Away only while it restarts into its update: `up` is false, and it
    /// is no fault. Left out when false, as from a hub from before it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub updating: bool,
    /// Paired before the hub started, and not back yet in the moments after
    /// it: `up` is false, and it is no fault. Left out when false, as from a
    /// hub from before it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reconnecting: bool,
    /// For a Fix, while it is away for no such reason.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diagnostic: Option<Diagnostic>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Welcome {
    /// The member the token belongs to.
    pub member: MemberId,
    /// The workspace revision when the hub read the hello.
    pub rev: Revision,
    /// How long changes to rows are gathered before they are sent.
    #[serde(default)]
    pub batch_ms: u64,
    /// The most stored pieces in a thread's last screenful.
    #[serde(default)]
    pub screenful: u32,
    /// The most threads kept warm for one client.
    #[serde(default)]
    pub warm_most: u32,
    /// The version of the frames the hub picked: the highest both speak.
    /// `None` from a hub from before ranges, which speaks [`FEED_VERSION`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<u32>,
    /// The features both the client and the hub have, then the parts of the
    /// app this hub offers, each as `feat:<id>` ([`crate::features`]): those
    /// are the hub's to say, whether or not the hello named them. A hub from
    /// before a feature never says it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub features: Vec<String>,
    /// The version of the app the hub serves. A client that sees it change
    /// across reconnects offers a reload; it never reloads by itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_version: Option<String>,
    /// The device this line is, as the hub names it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    /// Which hub this is: the `hpk_` key a direct pairing link names, and
    /// `/pill.json` says. A screen learns it from its first welcome, keeps
    /// it, and from then on goes down no way to a hub whose `/pill.json` or
    /// welcome says another. None from a hub from before it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hub_key: Option<String>,
    /// The hub's Ed25519 key (43 characters of base64url), the one the
    /// relay proves: said while the hub takes end-to-end streams straight
    /// to it (`/e2e`). A screen pins it from a welcome over a way it
    /// already trusts, and a direct way that is not this machine goes only
    /// through that handshake, checked against it. None from a hub from
    /// before it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hub_e2e_key: Option<String>,
    /// The key to seal the first frames of the next line through a relay to.
    /// None from a hub that reads none said there, and from one from before it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relay_early_key: Option<RelayEarlyKey>,
}

/// A hub's short-lived key for what a client says inside the end-to-end hello
/// of a stream through a relay (pill.link's version 3,
/// `vendor/pill-link/docs/protocol.md`, "Early data"): its [`Hello`], and after
/// it only [`Pace`] and [`ClientFrame::Open`]. Whoever carries them can play
/// them again, so nothing that acts is ever taken there.
///
/// The hub keeps the secret half in memory alone, and wipes it `ttl_ms` from
/// now at the latest. A client keeps this only from a line on which the hub
/// proved its Ed25519 key ([`Welcome::hub_e2e_key`]), and uses it for that hub.
/// One the hub no longer has costs a round trip, never the line.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RelayEarlyKey {
    /// Which key it is: 8 bytes, unpadded base64url.
    pub id: String,
    /// The X25519 public key: 32 bytes, unpadded base64url.
    pub key: String,
    /// How long the hub still reads what is sealed to it, in milliseconds.
    pub ttl_ms: u64,
}

/// Changes to rows. Apply `reset`, then `changes` in order.
///
/// With `to`, every collection is at `to` once the frame is applied.
/// Without it the frame is part of a catch-up, which ends with
/// [`CaughtUp`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Rows {
    /// The revision the changes start after.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<Revision>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<Revision>,
    /// Collections to empty before the changes are applied: what follows
    /// for them is every row they hold.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reset: Vec<SyncCollection>,
    #[serde(default)]
    pub changes: Vec<Change>,
    /// The thread rows put here are cut to [`SLIM_THREAD`].
    #[serde(default, skip_serializing_if = "is_false")]
    pub slim: bool,
    /// How many rows the whole catch-up sends, across every part: said on
    /// its first `rows` frame only, so a screen can show how far along it
    /// is. Never on a batch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub catch_up_total: Option<u32>,
    /// How many rows the part of a catch-up this frame starts sends: said
    /// on the first `rows` frame of each part only. Never on a batch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part_total: Option<u32>,
    /// How many open items each project has in no outcome as of `to`, of
    /// the projects whose count this batch changed alone (zero: none left).
    /// Never on a catch-up's frames, and only on a line where both said
    /// [`OTHER_ITEM_COUNTS_FEATURE`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub other_items: Option<BTreeMap<ProjectId, u32>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaughtUp {
    pub rev: Revision,
    /// What is whole at `rev`, in a catch-up taken in parts. Empty: every
    /// collection, and the catch-up is over.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<Part>,
    /// How many open items each project has in no outcome as of `rev`, in
    /// place of all said before: a project left out has none. On the first
    /// `caught_up` of a catch-up alone, and only on a line where both said
    /// [`OTHER_ITEM_COUNTS_FEATURE`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub other_items: Option<BTreeMap<ProjectId, u32>>,
}

/// The parts of a catch-up taken in parts, in the order they come. Each
/// holds what the parts before it hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    /// The core collection.
    Core,
    /// What a first screen draws: the asks, and the threads of the project
    /// the hello named (none when it named none). A collection sent as
    /// changes rather than whole comes all in this part.
    First,
    /// The thread collection.
    Threads,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Behind {
    /// The revision the catch-up that follows starts from.
    #[serde(default)]
    pub from: Revision,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Done {
    pub id: CommandId,
    /// The workspace revision after the command. What the client drew
    /// ahead of the answer stands once its copy is at this revision.
    pub rev: Revision,
    pub output: Output,
    /// The id had been applied before: this is the first answer again.
    #[serde(default, skip_serializing_if = "is_false")]
    pub again: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Refused {
    pub id: CommandId,
    /// The reason in words.
    pub reason: String,
    /// The reason as data, tagged by `why`.
    pub rejected: Rejected,
}

/// One piece of a thread as a client is sent it: a piece of the thread's
/// list, or several pieces of one block of text joined into one.
///
/// What an action was given and what it returned is not here; it is asked
/// for with [`DetailRequest`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Piece {
    /// The piece's number within its thread. For joined pieces, the number
    /// of the last.
    pub seq: u64,
    /// For joined pieces, the number of the first. Zero: the same as `seq`.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub first: u64,
    /// When the node first had it.
    pub at: Millis,
    /// The block this piece belongs to, numbered within the thread. `text`
    /// and `thinking` pieces of one block join in order; a piece of any
    /// other kind replaces the earlier piece of its block.
    #[serde(default)]
    pub block: u64,
    /// More pieces of this block may follow.
    #[serde(default, skip_serializing_if = "is_false")]
    pub open: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<EntryBody>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<TurnMark>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask: Option<AskDetail>,
    /// The text and thinking of `block` are taken back
    /// ([`EntryFrame::retract`]): the client lets go of every text and
    /// thinking piece of the block it holds, and of any that comes later
    /// from an older page. Pieces that say it of one block, numbered one
    /// after another, join into one.
    #[serde(default, skip_serializing_if = "is_false")]
    pub retract: bool,
    /// On a `TurnMark::Ended` piece served from the live tail, the highest
    /// `EventKind::ChannelSent` event `seq` recorded for this thread as of
    /// the turn's end (`0` when the thread has no channel sends yet): a
    /// client holding every send up to it has every send of the turn.
    /// Omitted on all other pieces and by older hubs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sent_seq: Option<u64>,
}

impl Piece {
    /// The number of the first stored piece this one holds.
    pub fn first(&self) -> u64 {
        if self.first == 0 {
            self.seq
        } else {
            self.first
        }
    }

    /// A stored piece as a client is sent it.
    pub fn of(stored: &EntryFrame) -> Piece {
        Piece {
            seq: stored.seq,
            first: 0,
            at: stored.at,
            block: stored.block,
            open: stored.open,
            entry: stored.entry.clone(),
            turn: stored.turn.clone(),
            ask: stored.ask.clone(),
            retract: stored.retract,
            sent_seq: None,
        }
    }

    /// Adds `next` to this piece when both are text, or both thinking, of
    /// one block and `next` follows directly. Returns whether it did.
    pub fn join(&mut self, next: &Piece) -> bool {
        if self.block != next.block
            || next.first() != self.seq + 1
            || self.turn.is_some()
            || next.turn.is_some()
            || self.ask.is_some()
            || next.ask.is_some()
        {
            return false;
        }
        match (&mut self.entry, &next.entry) {
            // What takes a block back, said again of it: one piece.
            (None, None) if self.retract && next.retract => {}
            _ if self.retract || next.retract => return false,
            (Some(EntryBody::Text { text }), Some(EntryBody::Text { text: more }))
            | (Some(EntryBody::Thinking { text }), Some(EntryBody::Thinking { text: more })) => {
                text.push_str(more);
            }
            _ => return false,
        }
        self.first = self.first();
        self.seq = next.seq;
        self.open = next.open;
        true
    }
}

/// Joins text with text and thinking with thinking within a block, so a
/// long answer is one piece and not one for every few words.
pub fn join(pieces: impl IntoIterator<Item = Piece>) -> Vec<Piece> {
    let mut out: Vec<Piece> = Vec::new();
    for piece in pieces {
        if let Some(last) = out.last_mut() {
            if last.join(&piece) {
                continue;
            }
        }
        out.push(piece);
    }
    out
}

/// A run of a thread's pieces with no gap: they hold every stored piece
/// numbered above `after` up to the last one's `seq`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pieces {
    pub thread: ThreadId,
    pub after: u64,
    pub pieces: Vec<Piece>,
    /// Set on the answer to a [`PageRequest`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub req: Option<u64>,
    /// The thread is open for this client: each further piece follows as
    /// it arrives.
    #[serde(default, skip_serializing_if = "is_false")]
    pub live: bool,
    /// On the answer to a page: stored pieces numbered at or below `after`
    /// are left. Said only when the hub knows it.
    #[serde(default, skip_serializing_if = "is_false")]
    pub has_older: bool,
    /// On the answer to an `after` or `around` page: stored pieces numbered
    /// above the last one sent are left.
    #[serde(default, skip_serializing_if = "is_false")]
    pub has_newer: bool,
    /// The answer to an `around` page: a window of the thread away from its
    /// live tail, not a page to put in front of the run held.
    #[serde(default, skip_serializing_if = "is_false")]
    pub window: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OnePiece {
    pub thread: ThreadId,
    pub p: Piece,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Warm {
    pub threads: Vec<ThreadId>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DetailReply {
    pub req: u64,
    pub thread: ThreadId,
    pub seq: u64,
    /// Empty when nothing is kept beside that piece.
    #[serde(default)]
    pub detail: Option<ActionDetail>,
}

/// The answer to [`Wanted::ThreadsPage`].
pub type ThreadsPageGot = PageGot;
/// The answer to [`Wanted::NoticesPage`].
pub type NoticesPageGot = PageGot;
/// The answer to [`Wanted::ItemsPage`].
pub type ItemsPageGot = PageGot;

/// A page of rows a client does not hold ([`Wanted::ThreadsPage`],
/// [`Wanted::NoticesPage`]). `rows` holds the page's rows and the rows that
/// go with them (a thread's `seen`, a notice's thread); `total`
/// counts the rows matched, across every page. `next_cursor` is what the
/// next page is asked `after`, while `has_more`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PageGot {
    pub req: u64,
    /// The revision the rows were read at.
    pub rev: Revision,
    pub rows: Vec<AnyRow>,
    pub total: u32,
    pub has_more: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Got {
    pub req: u64,
    /// The revision the rows were read at.
    pub rev: Revision,
    pub rows: Vec<AnyRow>,
}

/// The subscription providers the hub knows, each as `providers.list` gives
/// it. Public fields only.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProvidersGot {
    pub req: u64,
    pub providers: Vec<ProviderView>,
}

/// One subscription provider as anyone may see it: never a client secret.
/// (Its fields are written in the order the frame files keep them.)
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProviderView {
    /// The base address its requests go to.
    pub address: String,
    /// How its accounts are reached: `claude`, `codex`, `cloudcode`.
    #[serde(default)]
    pub dialect: Option<String>,
    /// The gateway's name for its API: `messages`, `responses`, `gemini`.
    pub format: String,
    pub id: String,
    /// The models a new account of it serves by default: the record's name,
    /// and the provider's own.
    #[serde(default)]
    pub models: std::collections::BTreeMap<String, String>,
    pub name: String,
    #[serde(default)]
    pub plans: Vec<ProviderPlan>,
    /// How long before a token runs out the hub renews it.
    #[serde(default)]
    pub renew_lead_ms: Option<i64>,
    /// Its terms allow one person's own use only.
    #[serde(default)]
    pub risk_notice: bool,
    /// `oauth`: signed in through the hub. `paste`: a token is pasted.
    pub sign_in: String,
}

/// A plan of a provider's, and what a window of it is worth.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProviderPlan {
    pub name: String,
    pub worth: f64,
}

/// What a board read answered.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BoardGot {
    pub req: u64,
    /// The revision it was read at.
    pub rev: Revision,
    pub name: String,
    pub result: Value,
}

/// Messages that changed on a board on screen: new ones, and ones whose
/// labels, task, acks or replies moved. `from` and `to` are the lowest and
/// highest seq among them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BoardFrame {
    pub project: ProjectId,
    pub rev: Revision,
    pub from: u64,
    pub to: u64,
    pub msgs: Vec<BoardPost>,
}

/// More changed than a frame carries: the client reads `from`..`to`.
/// `from` is always one past the newest seq this board's frames reached,
/// `to` the board's head: `from > to` says there is no range to page, and
/// the client reads its newest page again in place of all it holds. Either
/// only older messages changed (edits, replies), or what it holds is of a
/// record since rolled back, and may be gone: it is to read the board afresh.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BoardGap {
    pub project: ProjectId,
    pub rev: Revision,
    pub from: u64,
    pub to: u64,
}

/// A watched board changed at `rev`: these channels were made or posted in,
/// and, with `schedules`, a schedule of it was set, fired or ended (which
/// moves no channel: the list of them is read again). With `tasks`, a task
/// or lease moved in a channel outside the scope watched: no frame carries
/// it to this client, yet its leases are the whole board's. A client also
/// reads its leases again on any [`BoardGap`], whatever its scope: a task
/// may have moved in what the gap skipped.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BoardChanged {
    pub project: ProjectId,
    pub rev: Revision,
    pub channels: Vec<BoardChannelId>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub schedules: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub tasks: bool,
}

/// Deliverables or pages changed at `rev`, in one place: a project, or
/// outside projects. It says what to read again, never what it now is.
///
/// With neither `deliverables` nor `pages`, more changed than a frame
/// names: anything in the scope watched may have. Where the whole workspace
/// is watched, such a frame with no `project` speaks for all of it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DeliverablesChanged {
    pub rev: Revision,
    /// Where: none outside projects.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectId>,
    /// The deliverables that changed, themselves or in a revision or a note
    /// of theirs: at most [`crate::deliverable::DELIVERABLES_TOUCHED_MOST`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deliverables: Vec<DeliverableId>,
    /// Agents' pages changed there.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pages: bool,
}

/// A folder's page or a file's piece, as the place's node read it. A
/// folder or file it could not read says why in its own `error`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FilesGot {
    pub req: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<FolderPage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub piece: Option<FilePiece>,
}

/// A page as it is read: its row as of `rev`, the version given, and that
/// version's content, which the hub keeps and the record does not; and
/// every note on the page (any version, oldest first) with how many are
/// open. An older hub sends no notes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PageRead {
    pub req: u64,
    pub rev: Revision,
    pub page: Page,
    pub version: u32,
    pub content: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<Note>,
    #[serde(default, skip_serializing_if = "no_notes_open")]
    pub open_notes: usize,
}

fn no_notes_open(n: &usize) -> bool {
    *n == 0
}

/// A picture as the hub keeps it: its type (PNG, JPEG, GIF or WebP) and
/// its bytes in base64, at most 1 MiB of them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PictureRead {
    pub req: u64,
    pub at: String,
    pub media_type: String,
    pub data: String,
}

/// Every setting, as `pill_proto::settings_json` lists them: each with its
/// name, its scope and the commands that change it (each with its
/// description, whether it is a member's alone, and the schema of its
/// arguments); and the settings that are no command yet, each with why.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SettingsGot {
    pub req: u64,
    pub settings: Value,
    #[serde(default)]
    pub not_commands: Value,
}

/// Something the client asked for could not be done: a request with a
/// `req`, or the opening of a thread.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Failed {
    /// The request. Zero when it had none.
    #[serde(default)]
    pub req: u64,
    /// The thread that could not be opened.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    pub reason: String,
}

/// Why the hub closes a connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ByeWhy {
    /// The token is no paired device's.
    Token,
    /// The first frame was not a hello, or came too late.
    Hello,
    /// A message could not be read.
    Protocol,
    /// Nothing was read by the client for too long.
    Dead,
    /// The hub is stopping, or could not check the hello's token just now
    /// (its record could not be read): nothing is said of the token. Dial
    /// again, backing off; never sign out.
    Stopping,
    /// The hub is swapping to a new release (the reason names it): back in
    /// a second or two, serving its new app. Dial again soon; a client
    /// from before reads it as `Other` and dials again as it always does.
    Updating,
    /// A reason from a newer hub.
    #[serde(other)]
    Other,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bye {
    pub why: ByeWhy,
    #[serde(default)]
    pub reason: String,
    /// With `updating`: the version the hub is swapping to, so a client
    /// never reads it out of the reason's words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
}

fn is_false(value: &bool) -> bool {
    !*value
}

fn is_zero(value: &u64) -> bool {
    *value == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::TypedId;
    use crate::rows::RowRef;
    use crate::rows::RowKind;

    #[test]
    fn recall_health_from_an_older_hub_still_reads() {
        let older: RecallHealth = serde_json::from_value(serde_json::json!({ "known": true, "behind_s": 3.6, "answering": true })).unwrap();
        assert_eq!((older.known, older.behind_s, older.state), (true, Some(4), None));
        let now: RecallHealth = serde_json::from_value(serde_json::json!({ "known": true, "behind_s": 12 })).unwrap();
        assert_eq!(now.behind_s, Some(12));
        let bare: RecallHealth = serde_json::from_value(serde_json::json!({})).unwrap();
        assert_eq!(bare, RecallHealth::default());
        let nulls: RecallHealth = serde_json::from_value(serde_json::json!({ "behind_s": null })).unwrap();
        assert_eq!(nulls.behind_s, None);
        assert_eq!(serde_json::to_value(&now).unwrap()["behind_s"], serde_json::json!(12), "written whole");
        let d: Diagnostic = serde_json::from_value(serde_json::json!({ "title": "Memory is behind" })).unwrap();
        assert_eq!(d.title, "Memory is behind");
    }

    fn thread() -> ThreadId {
        ThreadId::from_ulid(ulid::Ulid::from_parts(1, 2))
    }

    /// A recording begun as PCM is written as it was before recordings came
    /// in their own format, so older hubs and clients read each other; one
    /// begun with its type says it and its name, and needs no rate.
    #[test]
    fn a_streamed_recording_begins_as_pcm_as_before_or_says_its_type() {
        assert!(CLIENT_FEATURES.contains(&DICTATION_CHUNKED_AUDIO_FEATURE));
        assert_eq!(DICTATION_CHUNKED_AUDIO_FEATURE, "dictation_chunked_audio");
        let pcm = serde_json::json!({"t": "get", "req": 1, "what": "dictation_begin", "id": "a", "rate": 16_000});
        let read: ClientFrame = serde_json::from_value(pcm.clone()).unwrap();
        let ClientFrame::Get(GetRequest { what: Wanted::DictationBegin { mime_type, filename, rate, .. }, .. }) = &read else { panic!("{read:?}") };
        assert_eq!((mime_type, filename, *rate), (&None, &None, 16_000));
        assert_eq!(serde_json::to_value(&read).unwrap(), pcm, "nothing added for PCM");
        let recorded = serde_json::json!({"t": "get", "req": 2, "what": "dictation_begin", "id": "b", "mime_type": "audio/mp4", "filename": "speech.mp4"});
        let read: ClientFrame = serde_json::from_value(recorded).unwrap();
        let ClientFrame::Get(GetRequest { what: Wanted::DictationBegin { mime_type, filename, rate, .. }, .. }) = &read else { panic!("{read:?}") };
        assert_eq!((mime_type.as_deref(), filename.as_deref(), *rate), (Some("audio/mp4"), Some("speech.mp4"), 0));
        let back: ClientFrame = serde_json::from_value(serde_json::to_value(&read).unwrap()).unwrap();
        assert_eq!(back, read);
    }

    #[test]
    fn a_dictation_says_where_it_is_spoken_from_or_not_at_all() {
        let older = serde_json::json!({"t": "get", "req": 1, "what": "dictation_transcribe", "audio_base64": "AA==", "mime_type": "audio/webm"});
        let read: ClientFrame = serde_json::from_value(older.clone()).unwrap();
        let ClientFrame::Get(GetRequest { what: Wanted::DictationTranscribe { project, thread: from, .. }, .. }) = &read else { panic!("{read:?}") };
        assert_eq!((project, from), (&None, &None));
        assert_eq!(serde_json::to_value(&read).unwrap(), older, "nothing added when neither is given");
        let project = ProjectId::from_ulid(ulid::Ulid::from_parts(3, 4));
        let scoped = ClientFrame::Get(GetRequest {
            req: 2,
            what: Wanted::DictationTranscribe {
                project: Some(project.clone()),
                thread: Some(thread()),
                audio_base64: "AA==".into(),
                mime_type: "audio/webm".into(),
                filename: None,
                skip_cleanup: Some(true),
            },
        });
        let json = serde_json::to_value(&scoped).unwrap();
        assert_eq!(json["project"], serde_json::json!(project.to_string()));
        assert_eq!(json["thread"], serde_json::json!(thread().to_string()));
        assert_eq!(serde_json::from_value::<ClientFrame>(json).unwrap(), scoped);
        let only_project = serde_json::json!({"t": "get", "req": 3, "what": "dictation_transcribe", "project": project.to_string(), "audio_base64": "AA==", "mime_type": "audio/webm"});
        let read: ClientFrame = serde_json::from_value(only_project.clone()).unwrap();
        assert_eq!(serde_json::to_value(&read).unwrap(), only_project);
    }

    fn text(seq: u64, block: u64, open: bool, words: &str) -> Piece {
        Piece {
            seq,
            first: 0,
            at: seq as Millis,
            block,
            open,
            entry: Some(EntryBody::Text { text: words.into() }),
            turn: None,
            ask: None,
            retract: false,
            sent_seq: None,
        }
    }

    #[test]
    fn a_request_for_something_newer_reads_as_unknown_and_keeps_its_number() {
        let get: ClientFrame = serde_json::from_str(r#"{"t":"get","req":12,"what":"a_later_kind","path":"x"}"#).unwrap();
        assert_eq!(get, ClientFrame::Get(GetRequest { req: 12, what: Wanted::Unknown }));
    }

    #[test]
    fn a_message_starts_with_its_version_and_flags() {
        let mut message = header(true).to_vec();
        message.extend_from_slice(b"{}");
        assert_eq!(split(&message), Ok((true, &b"{}"[..])));
        assert_eq!(split(&[FEED_VERSION, 0]), Ok((false, &b""[..])));
        assert_eq!(split(&[FEED_VERSION]), Err(HeaderError::Short));
        assert_eq!(split(&[FEED_VERSION + 1, 0, b'{']), Err(HeaderError::Version(FEED_VERSION + 1)));
        assert_eq!(split(&[FEED_VERSION, 0x80, b'{']), Err(HeaderError::Flags(0x80)));
    }

    #[test]
    fn a_frame_with_an_unknown_tag_is_read_and_ignored() {
        let client: ClientFrame = serde_json::from_str(r#"{"t":"from_a_later_version","x":1}"#).unwrap();
        assert_eq!(client, ClientFrame::Unknown);
        let hub: FeedFrame = serde_json::from_str(r#"{"t":"from_a_later_version"}"#).unwrap();
        assert_eq!(hub, FeedFrame::Unknown);
    }

    #[test]
    fn a_hello_with_only_a_token_has_nothing() {
        let ClientFrame::Hello(hello) = serde_json::from_str(r#"{"t":"hello","token":"k"}"#).unwrap() else {
            panic!("not a hello");
        };
        assert_eq!(hello.have, Have::default());
        assert!(hello.project.is_none() && hello.tails.is_empty());
        let ClientFrame::Hello(hello) =
            serde_json::from_str(r#"{"t":"hello","token":"k","have":{"threads":7},"added_later":true}"#).unwrap()
        else {
            panic!("not a hello");
        };
        assert_eq!(hello.have.of(SyncCollection::Threads), Revision(7));
        assert_eq!(hello.have.of(SyncCollection::Core), Revision::ZERO);
    }

    #[test]
    fn a_request_for_closed_items_reads_flat() {
        let project = ProjectId::from_ulid(ulid::Ulid::from_parts(3, 4));
        let text = format!(r#"{{"t":"get","req":5,"what":"closed_items","project":"{project}"}}"#);
        let ClientFrame::Get(get) = serde_json::from_str(&text).unwrap() else {
            panic!("not a get");
        };
        assert_eq!(get.req, 5);
        assert_eq!(get.what, Wanted::ClosedItems { project, since: Revision::ZERO });
    }

    #[test]
    fn text_of_one_block_joins_and_nothing_else_does() {
        let mut action = text(4, 2, false, "");
        action.entry = Some(EntryBody::Action {
            label: "a step".into(),
            state: crate::transcript::ActionState::Done,
            output: None,
            job: None,
            subagent: None,
            category: None, tool_id: None, visibility: None,
            integration: None,
            row_hint: None,
            inner_tools: Vec::new(),
            inner_calls: Vec::new(),
            created_entities: Vec::new(), inner_past: 0, images: Vec::new(),
        });
        let mut thinking = text(6, 4, true, "hm");
        thinking.entry = Some(EntryBody::Thinking { text: "hm".into() });
        let joined = join([
            text(1, 1, true, "One "),
            text(2, 1, true, "two "),
            text(3, 1, false, "three."),
            action.clone(),
            text(5, 3, true, "Four"),
            thinking.clone(),
        ]);
        assert_eq!(joined.len(), 4);
        assert_eq!((joined[0].first(), joined[0].seq, joined[0].open), (1, 3, false));
        assert_eq!(joined[0].entry, Some(EntryBody::Text { text: "One two three.".into() }));
        assert_eq!(joined[1], action);
        assert_eq!((joined[2].first(), joined[2].seq), (5, 5));
        assert_eq!(joined[3], thinking);
        // Joined pieces join on: a page that ends in the middle of a block
        // and the page after it.
        let mut first = joined[0].clone();
        assert!(!first.join(&text(5, 1, false, "not next")));
        assert!(first.join(&text(4, 1, false, " More.")));
        assert_eq!((first.first(), first.seq), (1, 4));
    }

    /// What takes a block back joins only with what takes the same block
    /// back, numbered next; never with its text, nor another block's.
    #[test]
    fn a_retract_joins_only_a_retract_of_its_block() {
        let retract = |seq: u64, block: u64| Piece { entry: None, retract: true, ..text(seq, block, false, "") };
        let joined = join([text(1, 1, true, "PARTIAL-"), retract(2, 1), retract(3, 1), retract(4, 2), text(5, 3, false, "1241")]);
        assert_eq!(joined.len(), 4);
        assert_eq!(joined[0].entry, Some(EntryBody::Text { text: "PARTIAL-".into() }), "text never joins what takes it back");
        assert!(joined[1].retract && joined[1].entry.is_none());
        assert_eq!((joined[1].first(), joined[1].seq, joined[1].block), (2, 3, 1));
        assert_eq!((joined[2].first(), joined[2].seq, joined[2].block), (4, 4, 2));
        assert!(!joined[3].retract);
        // Out and back the same; a piece that does not say it says nothing of it.
        let json = serde_json::to_value(&joined[1]).unwrap();
        assert_eq!(json["retract"], serde_json::json!(true));
        assert_eq!(serde_json::from_value::<Piece>(json).unwrap(), joined[1]);
        assert!(serde_json::to_value(&joined[0]).unwrap().get("retract").is_none());
    }

    /// A turn's end mark may say the newest channel send of its thread: it
    /// goes out only when said (`0` included), comes back the same, reads
    /// as unsaid from an older hub, and a stored piece never says it.
    #[test]
    fn an_end_marks_sent_seq_is_said_only_when_known_and_never_joins() {
        use crate::wire::TurnOutcome;
        let ended = |sent_seq: Option<u64>| Piece {
            entry: None,
            turn: Some(TurnMark::Ended { outcome: TurnOutcome::Completed, error: None, how: None, grant: None, prompt_persisted: false, turn_id: None }),
            sent_seq,
            ..text(7, 7, false, "")
        };
        assert!(serde_json::to_value(ended(None)).unwrap().get("sent_seq").is_none(), "unsaid is left out");
        for seq in [0, 102] {
            let piece = ended(Some(seq));
            let json = serde_json::to_value(&piece).unwrap();
            assert_eq!(json["sent_seq"], serde_json::json!(seq));
            assert_eq!(serde_json::from_value::<Piece>(json).unwrap(), piece);
        }
        let older = serde_json::to_value(ended(None)).unwrap();
        assert_eq!(serde_json::from_value::<Piece>(older).unwrap().sent_seq, None);
        assert!(serde_json::to_value(text(1, 1, false, "hi")).unwrap().get("sent_seq").is_none());
        let stored = EntryFrame {
            thread: thread(),
            seq: 9,
            at: 9,
            block: 9,
            open: false,
            entry: None,
            detail: None,
            turn: Some(TurnMark::Ended { outcome: TurnOutcome::Completed, error: None, how: None, grant: None, prompt_persisted: false, turn_id: None }),
            ask: None,
            retract: false,
        };
        assert_eq!(Piece::of(&stored).sent_seq, None, "only the live tail stamps it");
        // An end mark never joins, either way round.
        let mut before = text(6, 7, true, "done");
        assert!(!before.join(&ended(Some(102))));
        let mut end = ended(Some(102));
        let mut after = text(8, 7, false, "x");
        after.first = 8;
        assert!(!end.join(&after));
        assert_eq!(join([text(6, 7, true, "done"), ended(Some(102))]).len(), 2);
    }

    /// The notification frames, on the wire as the mobile and desktop apps
    /// read them; a push token never shows in a frame's debug form.
    #[test]
    fn notification_frames_go_out_and_come_back_the_same() {
        use crate::notifications::*;
        let register = ClientFrame::RegisterPush(RegisterPush {
            provider: PushProvider::Fcm,
            environment: Some(PushEnvironment::Production),
            device_token: PushSecret("t".repeat(40)),
            push_public_key: PushSecret("A".repeat(43)),
            topic: None,
        });
        let wire = serde_json::to_value(&register).unwrap();
        assert_eq!(wire["t"], "register_push");
        assert_eq!(wire["provider"], "fcm");
        assert!(!format!("{register:?}").contains("tttt"));
        for (frame, t) in [
            (ClientFrame::Focus(Focus { focused: true, surface: Some("inbox".into()) }), "focus"),
            (register.clone(), "register_push"),
            (ClientFrame::UnregisterPush, "unregister_push"),
        ] {
            let text = serde_json::to_string(&frame).unwrap();
            assert_eq!(serde_json::from_str::<ClientFrame>(&text).unwrap(), frame, "{text}");
            assert_eq!(serde_json::from_str::<serde_json::Value>(&text).unwrap()["t"], t);
        }
        let notify = FeedFrame::Notify(ClientNotification {
            v: 1,
            id: "ntf_1".into(),
            kind: "agent_ping".into(),
            title: "Done".into(),
            body: "The build is green".into(),
            project_id: None,
            project_name: None,
            deep_link: Some("pill://thread/thr_01JD0000000000000000000001".into()),
            collapse_id: None,
            badge: Some(2),
            sound: Some("default".into()),
            quick_approve: None,
            quick_reply: None,
            channel: None,
        });
        let dismiss = FeedFrame::NotifyDismiss(NotifyDismiss { collapse_id: "ask:ask_1".into(), badge: 0 });
        for (frame, t) in [(notify, "notify"), (dismiss, "notify_dismiss")] {
            let text = serde_json::to_string(&frame).unwrap();
            assert_eq!(serde_json::from_str::<FeedFrame>(&text).unwrap(), frame, "{text}");
            assert_eq!(serde_json::from_str::<serde_json::Value>(&text).unwrap()["t"], t);
        }
        assert!(CLIENT_FEATURES.contains(&NOTIFICATIONS_FEATURE));
    }

    /// In-app and push apart is a feature of its own: a hub that said
    /// `notifications_v1` alone reads neither `in_app` nor `push`, so an
    /// app falls back to the choices both ways share.
    #[test]
    fn in_app_and_push_apart_is_said_as_its_own_feature() {
        use crate::notifications::{NOTIFICATIONS_FEATURE, NOTIFICATION_CHANNELS_FEATURE};
        assert!(CLIENT_FEATURES.contains(&NOTIFICATION_CHANNELS_FEATURE));
        assert_ne!(NOTIFICATION_CHANNELS_FEATURE, NOTIFICATIONS_FEATURE, "never the older feature overloaded");
        assert_eq!(NOTIFICATION_CHANNELS_FEATURE, "notification_channels_v1", "the name the app asks for");
    }

    /// A View's sign-in goes to the hub in a `get`, and its `Debug` (what a
    /// log of the frame would show) never holds a value of it.
    #[test]
    fn a_sign_in_rides_a_get_and_its_debug_holds_no_value() {
        use crate::sidebar_page::{PageAuthBundle, PageAuthClientAction, PageAuthKind, PageAuthScope};
        assert!(CLIENT_FEATURES.contains(&PAGE_AUTH_FEATURE));
        // NI-W1: a web deploy card's owner actions, on a hub that says it takes them.
        assert_eq!(WEB_DEPLOY_ACTIONS_FEATURE, "web_deploy_actions");
        assert_eq!(CLIENT_FEATURES.iter().filter(|f| **f == WEB_DEPLOY_ACTIONS_FEATURE).count(), 1);
        assert!(CLIENT_FEATURES.contains(&NOTICE_REF_FEATURE));
        assert_eq!(VIEW_REF_FEATURE, "view_ref");
        assert_eq!(CLIENT_FEATURES.iter().filter(|f| **f == VIEW_REF_FEATURE).count(), 1);
        // A wire capability, never a part of the app with a stage.
        assert_eq!((DEVICE_NODE_LINK_FEATURE, CLIENT_FEATURES.iter().filter(|f| **f == DEVICE_NODE_LINK_FEATURE).count()), ("device_node_link", 1));
        assert!(crate::features::PRODUCT_FEATURES.iter().all(|f| f.id != DEVICE_NODE_LINK_FEATURE));
        assert_eq!((VIEW_SECTIONS_FEATURE, CLIENT_FEATURES.iter().filter(|f| **f == VIEW_SECTIONS_FEATURE).count()), ("view_sections", 1));
        assert!(crate::features::PRODUCT_FEATURES.iter().all(|f| f.id != VIEW_SECTIONS_FEATURE));
        let bundle = PageAuthBundle {
            kind: PageAuthKind::OAuth,
            access_token: Some("tok_access_9f8e7d".into()),
            refresh_token: Some("tok_refresh_6c5b4a".into()),
            extra_headers: [("X-Key".to_owned(), "hdr_value_3d2c1b".to_owned())].into(),
            ..Default::default()
        };
        let get = ClientFrame::Get(GetRequest {
            req: 9,
            what: Wanted::SidebarPageAuth { page: Some("spg_01JD0000000000000000000019".parse().unwrap()), scope: PageAuthScope::Page, provider: "github".into(), action: PageAuthClientAction::Connect { bundle } },
        });
        let text = serde_json::to_string(&get).unwrap();
        assert_eq!(serde_json::from_str::<ClientFrame>(&text).unwrap(), get, "{text}");
        let shown = format!("{get:?}");
        for value in ["tok_access_9f8e7d", "tok_refresh_6c5b4a", "hdr_value_3d2c1b"] {
            assert!(text.contains(value), "the frame carries it");
            assert!(!shown.contains(value), "{value} in {shown}");
        }
        // Left out, an ask is the View's own sign-in's status.
        let bare: ClientFrame = serde_json::from_str(r#"{"t":"get","req":1,"what":"sidebar_page_auth","provider":"github"}"#).unwrap();
        let ClientFrame::Get(GetRequest { what: Wanted::SidebarPageAuth { page: None, scope: PageAuthScope::Page, action: PageAuthClientAction::Status, .. }, .. }) = bare else { panic!("{bare:?}") };
    }

    #[test]
    fn every_frame_goes_out_and_comes_back_the_same() {
        let project = ProjectId::from_ulid(ulid::Ulid::from_parts(3, 4));
        let member = MemberId::from_ulid(ulid::Ulid::from_parts(5, 6));
        let client = [
            ClientFrame::Hello(Hello {
                token: "k".into(),
                have: Have { core: Revision(1), open: Revision(2), threads: Revision(3) },
                project: Some(project.clone()),
                tails: BTreeMap::from([(thread(), 9)]),
                parts: true,
                version: Some(CLIENT_VERSION),
                min_version: Some(CLIENT_MIN_VERSION),
                max_version: Some(CLIENT_VERSION),
                features: vec!["catch_up_parts".into()],
                low_bandwidth: true,
                proof: None,
            }),
            ClientFrame::Pace(Pace { low_bandwidth: true, ..Pace::default() }),
            ClientFrame::Pace(Pace { low_bandwidth: true, defer_live_screens: true, live_screen_threads: vec![thread()], live_screens_received: Vec::new() }),
            ClientFrame::View(View { project: None }),
            ClientFrame::Open(OpenThread { thread: thread(), have: 4 }),
            ClientFrame::Close(CloseThread { thread: thread() }),
            ClientFrame::Page(PageRequest { req: 1, thread: thread(), before: Some(40), after: None, around: None, limit: Some(20) }),
            ClientFrame::Page(PageRequest { req: 5, thread: thread(), before: None, after: Some(40), around: None, limit: Some(20) }),
            ClientFrame::Page(PageRequest { req: 6, thread: thread(), before: None, after: None, around: Some(40), limit: None }),
            ClientFrame::Detail(DetailRequest { req: 2, thread: thread(), seq: 7 }),
            ClientFrame::Get(GetRequest {
                req: 3,
                what: Wanted::ClosedItems { project: project.clone(), since: Revision(8) },
            }),
            ClientFrame::Get(GetRequest { req: 4, what: Wanted::Threads { threads: vec![thread()] } }),
            ClientFrame::Cmd(CommandFrame {
                id: "c1".into(),
                name: "thread.rename".into(),
                args: serde_json::json!({ "thread": thread(), "title": "A title" }),
                expect: vec![Expect { row: RowRef::new(RowKind::Thread, thread().to_string()), rev: Revision(3) }],
                raw: None,
            }),
            ClientFrame::Ping(Ping { n: 11 }),
        ];
        for frame in client {
            let text = serde_json::to_string(&frame).unwrap();
            assert_eq!(serde_json::from_str::<ClientFrame>(&text).unwrap(), frame, "{text}");
        }

        let gone = Change::Gone { row: RowRef::new(RowKind::Thread, thread().to_string()), rev: Revision(12) };
        let hub = [
            FeedFrame::Welcome(Welcome { member, rev: Revision(12), batch_ms: 100, screenful: 400, warm_most: 64, version: Some(1), features: vec![], app_version: None, device: None, hub_key: None, hub_e2e_key: None, relay_early_key: None }),
            FeedFrame::Rows(Rows {
                from: Some(Revision(11)),
                to: Some(Revision(12)),
                reset: Vec::new(),
                changes: vec![gone.clone()],
                slim: false,
                catch_up_total: None,
                part_total: None,
                other_items: None,
            }),
            FeedFrame::Rows(Rows {
                from: None,
                to: None,
                reset: vec![SyncCollection::Threads],
                changes: vec![gone.clone()],
                slim: true,
                catch_up_total: None,
                part_total: None,
                other_items: None,
            }),
            FeedFrame::Rows(Rows {
                from: None,
                to: None,
                reset: vec![SyncCollection::Open],
                changes: vec![gone],
                slim: false,
                catch_up_total: Some(10_175),
                part_total: Some(9_500),
                other_items: None,
            }),
            FeedFrame::CaughtUp(CaughtUp { rev: Revision(12), part: None, other_items: None }),
            FeedFrame::CaughtUp(CaughtUp { rev: Revision(12), part: Some(Part::First), other_items: None }),
            FeedFrame::Behind(Behind { from: Revision(10) }),
            FeedFrame::Done(Done { id: "c1".into(), rev: Revision(13), output: Output::Done, again: true }),
            FeedFrame::Refused(Refused {
                id: "c2".into(),
                reason: "no".into(),
                rejected: Rejected::invalid("no"),
            }),
            FeedFrame::Pieces(Pieces {
                thread: thread(),
                after: 2,
                pieces: vec![text(3, 1, true, "words")],
                req: Some(1),
                live: false,
                has_older: false,
                has_newer: false,
                window: false,
            }),
            FeedFrame::Pieces(Pieces {
                thread: thread(),
                after: 2,
                pieces: vec![text(3, 1, true, "words")],
                req: Some(7),
                live: false,
                has_older: true,
                has_newer: true,
                window: true,
            }),
            FeedFrame::Piece(OnePiece { thread: thread(), p: text(4, 1, false, " more") }),
            FeedFrame::Warm(Warm { threads: vec![thread()] }),
            FeedFrame::Detail(DetailReply { req: 2, thread: thread(), seq: 7, detail: Some(ActionDetail::default()) }),
            FeedFrame::Got(Got { req: 3, rev: Revision(13), rows: Vec::new() }),
            FeedFrame::Files(FilesGot {
                req: 5,
                page: Some(FolderPage { id: "f1".into(), path: "~/work".into(), ..FolderPage::default() }),
                piece: None,
            }),
            FeedFrame::Settings(SettingsGot { req: 6, settings: serde_json::json!([]), not_commands: serde_json::json!([]) }),
            FeedFrame::Failed(Failed { req: 4, thread: None, reason: "why".into() }),
            FeedFrame::Failed(Failed { req: 0, thread: Some(thread()), reason: "why".into() }),
            FeedFrame::Pong(Ping { n: 11 }),
            FeedFrame::Bye(Bye { why: ByeWhy::Token, reason: "not a paired device".into(), to: None }),
            FeedFrame::Health(HealthFrame { row: Health { well: true, at: 7, ..Health::default() } }),
            FeedFrame::SignInLink(SignInLink { account: "gemini".into(), link: "https://a.invalid/sign-in".into(), code: None }),
            FeedFrame::OauthCapture(OauthCaptureSaid { account: Some("codex".into()), flow_id: None, state: crate::wire::OAUTH_CAPTURE_PORT_IN_USE.into(), port: Some(1455) }),
        ];
        for frame in hub {
            let text = serde_json::to_string(&frame).unwrap();
            assert_eq!(serde_json::from_str::<FeedFrame>(&text).unwrap(), frame, "{text}");
        }
        let bye: Bye = serde_json::from_str(r#"{"why":"from_a_later_version"}"#).unwrap();
        assert_eq!(bye.why, ByeWhy::Other);
    }

    // -----------------------------------------------------------------------
    // The frame files: one example of every frame, both ways, in
    // `pill/client/sync/frames`. The client's own tests read each one and
    // write it back the same, so a frame or a field added on one side and
    // not the other fails a test on that side.
    // -----------------------------------------------------------------------

    /// The `t` of a client's frame. A frame added here must have an example
    /// in [`examples`] below.
    fn client_tag(frame: &ClientFrame) -> &'static str {
        match frame {
            ClientFrame::Hello(_) => "hello",
            ClientFrame::View(_) => "view",
            ClientFrame::Open(_) => "open",
            ClientFrame::Close(_) => "close",
            ClientFrame::Page(_) => "page",
            ClientFrame::Detail(_) => "detail",
            ClientFrame::Get(_) => "get",
            ClientFrame::Cmd(_) => "cmd",
            ClientFrame::Ping(_) => "ping",
            ClientFrame::Pace(_) => "pace",
            ClientFrame::DeviceProve => "device_prove",
            ClientFrame::DeviceKeyAdd(_) => "device_key_add",
            ClientFrame::Board(_) => "board",
            ClientFrame::Deliverables(_) => "deliverables",
            ClientFrame::Pair(_) => "pair",
            ClientFrame::Focus(_) => "focus",
            ClientFrame::RegisterPush(_) => "register_push",
            ClientFrame::UnregisterPush => "unregister_push",
            ClientFrame::SecretIntake(_) => "secret_intake",
            ClientFrame::Unknown => "unknown",
        }
    }

    const CLIENT_TAGS: [&str; 19] = ["hello", "view", "open", "close", "page", "detail", "get", "cmd", "ping", "pace", "board", "deliverables", "pair", "focus", "register_push", "unregister_push", "secret_intake", "device_prove", "device_key_add"];

    /// The `t` of a hub's frame.
    fn hub_tag(frame: &FeedFrame) -> &'static str {
        match frame {
            FeedFrame::Welcome(_) => "welcome",
            FeedFrame::Rows(_) => "rows",
            FeedFrame::CaughtUp(_) => "caught_up",
            FeedFrame::Behind(_) => "behind",
            FeedFrame::Done(_) => "done",
            FeedFrame::Refused(_) => "refused",
            FeedFrame::Pieces(_) => "pieces",
            FeedFrame::Piece(_) => "piece",
            FeedFrame::Warm(_) => "warm",
            FeedFrame::Detail(_) => "detail",
            FeedFrame::Got(_) => "got",
            FeedFrame::Files(_) => "files",
            FeedFrame::PageRead(_) => "page_read",
            FeedFrame::PictureRead(_) => "picture_read",
            FeedFrame::Settings(_) => "settings",
            FeedFrame::Failed(_) => "failed",
            FeedFrame::Pong(_) => "pong",
            FeedFrame::Bye(_) => "bye",
            FeedFrame::Health(_) => "health",
            FeedFrame::SignInLink(_) => "sign_in_link",
            FeedFrame::VerificationRequired(_) => "verification_required",
            FeedFrame::VerificationCleared(_) => "verification_cleared",
            FeedFrame::OauthCapture(_) => "oauth_capture",
            FeedFrame::Found(_) => "found",
            FeedFrame::Changes(_) => "changes",
            FeedFrame::SinceSeen(_) => "since_seen",
            FeedFrame::ChannelSent(_) => "channel_sent",
            FeedFrame::BoardGot(_) => "board_got",
            FeedFrame::BoardFrame(_) => "board_frame",
            FeedFrame::BoardGap(_) => "board_gap",
            FeedFrame::Board(_) => "board",
            FeedFrame::Deliverables(_) => "deliverables",
            FeedFrame::Providers(_) => "providers",
            FeedFrame::Paired(_) => "paired",
            FeedFrame::PairWaiting(_) => "pair_waiting",
            FeedFrame::DeviceChallenge(_) => "device_challenge",
            FeedFrame::DeviceKeyKept(_) => "device_key_kept",
            FeedFrame::ReadGot(_) => "read_got",
            FeedFrame::UsageDashboard(_) => "usage_dashboard",
            FeedFrame::UsageTick(_) => "usage_tick",
            FeedFrame::UsageSettings(_) => "usage_settings",
            FeedFrame::DictationResult(_) => "dictation_result",
            FeedFrame::DictationStatus(_) => "dictation_status",
            FeedFrame::TtsStatus(_) => "tts_status",
            FeedFrame::TtsStarted(_) => "tts_started",
            FeedFrame::TtsChunk(_) => "tts_chunk",
            FeedFrame::TtsEnd(_) => "tts_end",
            FeedFrame::TtsError(_) => "tts_error",
            FeedFrame::HarnessSignIn(_) => "harness_sign_in",
            FeedFrame::HarnessUpdates(_) => "harness_updates",
            FeedFrame::CuaPip(_) => "cua_pip",
            FeedFrame::LiveScreenHeld(_) => "live_screen_held",
            FeedFrame::Notify(_) => "notify",
            FeedFrame::NotifyDismiss(_) => "notify_dismiss",
            FeedFrame::SidebarPageStoreChanged(_) => "sidebar_page_store_changed",
            FeedFrame::ViewContractChanged(_) => "view_contract_changed",
            FeedFrame::SidebarPageAuth(_) => "sidebar_page_auth",
            FeedFrame::SidebarPageAuthChanged(_) => "sidebar_page_auth_changed",
            FeedFrame::ThreadsPage(_) => "threads_page",
            FeedFrame::NoticesPage(_) => "notices_page",
            FeedFrame::ItemsPage(_) => "items_page",
            FeedFrame::IntegrationPip(_) => "integration_pip",
            FeedFrame::IntegrationSessionFrames(_) => "integration_session_frames",
            FeedFrame::IntegrationSessionLiveUrl(_) => "integration_session_live_url",
            FeedFrame::SecretIntakeReply(_) => "secret_intake_reply",
            FeedFrame::TerminalOpened(_) => "terminal_opened",
            FeedFrame::TerminalListed(_) => "terminal_listed",
            FeedFrame::TerminalSubscribed(_) => "terminal_subscribed",
            FeedFrame::TerminalStatus(_) => "terminal_status",
            FeedFrame::TerminalAck(_) => "terminal_ack",
            FeedFrame::TerminalEvent(_) => "terminal_event",
            FeedFrame::TerminalClipboard(_) => "terminal_clipboard",
            FeedFrame::Unknown => "unknown",
        }
    }

    const HUB_TAGS: [&str; 72] = [
        "welcome", "rows", "caught_up", "behind", "done", "refused", "pieces", "piece", "warm", "detail", "got",
        "files", "page_read", "picture_read", "settings", "failed", "pong", "bye", "health", "sign_in_link", "verification_required", "verification_cleared", "oauth_capture",
        "found", "changes", "since_seen", "channel_sent", "board_got", "board_frame", "board_gap", "board", "deliverables", "providers", "paired", "pair_waiting", "device_challenge", "device_key_kept", "read_got", "usage_dashboard",
        "usage_tick", "usage_settings", "dictation_result", "dictation_status", "harness_sign_in", "harness_updates", "cua_pip", "live_screen_held",
        "notify", "notify_dismiss",
        "sidebar_page_store_changed", "view_contract_changed", "sidebar_page_auth", "sidebar_page_auth_changed", "threads_page", "notices_page", "items_page",
        "integration_pip", "integration_session_frames", "integration_session_live_url",
        "secret_intake_reply",
        "terminal_opened", "terminal_listed", "terminal_subscribed", "terminal_status", "terminal_ack", "terminal_event", "terminal_clipboard",
        "tts_status", "tts_started", "tts_chunk", "tts_end", "tts_error",
    ];

    /// A list counts a role's running threads as the hub does
    /// (`running_in_role`): a member's own turn with Hive takes none of its
    /// room, so a running thread's row cut for a list keeps who its turn is
    /// for. The hub keeps `turn_by` after the turn ends; the cut row drops it
    /// then, as a list reads it only while the thread runs.
    #[test]
    fn a_slim_thread_row_keeps_who_its_turn_is_for_while_it_runs() {
        let row = |state: &str, turn_by: serde_json::Value| {
            let mut row = serde_json::json!({
                "id": "thr_01JD0000000000000000000001", "project": "prj_01JD0000000000000000000002", "title": "Plan the launch",
                "role": "rol_01JD0000000000000000000004", "state": state, "origin": {"kind": "member", "member": "mem_01JD0000000000000000000003"},
                "parent": null, "pinned": false, "snoozed_until": null, "last_seq": 812, "last_line": "Done.", "last_at": 1794873600000u64,
                "rev": 22229, "created_rev": 100});
            if !turn_by.is_null() {
                row["turn_by"] = turn_by;
            }
            let thread: crate::Thread = serde_json::from_value(row).unwrap();
            serde_json::from_str::<serde_json::Value>(&slim_thread(&thread)).unwrap()
        };
        assert!(SLIM_THREAD.contains(&"turn_by"));
        let member = serde_json::json!({"kind": "member", "member": "mem_01JD0000000000000000000003"});
        assert_eq!(row("running", member.clone())["turn_by"], member);
        let agent = serde_json::json!({"kind": "thread", "thread": "thr_01JD0000000000000000000009"});
        assert_eq!(row("running", agent.clone())["turn_by"], agent);
        // Running with no one named: nothing to keep.
        assert!(row("running", serde_json::Value::Null).get("turn_by").is_none());
        // The turn over: the hub still holds who it was for, the cut row leaves it out.
        for state in ["warm", "asleep", "queued"] {
            let cut = row(state, member.clone());
            assert!(cut.get("turn_by").is_none(), "{state}: {cut}");
            assert_eq!(cut["state"], state);
        }
    }

    /// A list tells an agent's discussion a member wrote in from one they
    /// never did as the hub does (`Thread::members_discussion`): the cut row
    /// keeps `joined_at` at rest, when `turn_by` is gone, and has none where
    /// no person wrote in it (G15).
    #[test]
    fn a_slim_thread_row_keeps_when_a_person_wrote_in_it_at_rest() {
        let row = |state: &str, joined_at: Option<u64>| {
            let mut row = serde_json::json!({
                "id": "thr_01JD0000000000000000000001", "project": "prj_01JD0000000000000000000002", "title": "Plan the launch",
                "role": "rol_01JD0000000000000000000004", "state": state, "origin": {"kind": "thread", "thread": "thr_01JD0000000000000000000009"},
                "parent": null, "pinned": false, "snoozed_until": null, "last_seq": 812, "last_line": "Done.", "last_at": 1794873600000u64,
                "turn_by": {"kind": "member", "member": "mem_01JD0000000000000000000003"},
                "rev": 22229, "created_rev": 100});
            if let Some(at) = joined_at {
                row["joined_at"] = at.into();
            }
            let thread: crate::Thread = serde_json::from_value(row).unwrap();
            assert!(thread.members_discussion(), "the hub reads it as the member's");
            serde_json::from_str::<serde_json::Value>(&slim_thread(&thread)).unwrap()
        };
        assert!(SLIM_THREAD.contains(&"joined_at"));
        for state in ["running", "warm", "asleep", "queued"] {
            assert_eq!(row(state, Some(1794873500000))["joined_at"], 1794873500000u64, "{state}");
            assert!(row(state, None).get("joined_at").is_none(), "{state}: none where nobody wrote in it");
        }
        // At rest the cut row has no `turn_by`: `joined_at` is all a list reads.
        assert!(row("warm", Some(1)).get("turn_by").is_none());
    }

    /// A thread kept out of auto-settle keeps `no_auto_settle` in its cut
    /// row, so a list read from a catch-up in parts ticks its Don't auto
    /// settle; one that may settle grows by nothing.
    #[test]
    fn a_slim_thread_row_keeps_dont_auto_settle_only_when_set() {
        let row = |kept: bool| {
            let mut row = serde_json::json!({
                "id": "thr_01JD0000000000000000000001", "project": "prj_01JD0000000000000000000002", "title": "Plan the launch",
                "role": "rol_01JD0000000000000000000004", "state": "asleep", "origin": {"kind": "member", "member": "mem_01JD0000000000000000000003"},
                "parent": null, "pinned": false, "snoozed_until": null, "last_seq": 812, "last_line": "Done.", "last_at": 1794873600000u64,
                "rev": 22229, "created_rev": 100});
            if kept {
                row["no_auto_settle"] = true.into();
            }
            let thread: crate::Thread = serde_json::from_value(row).unwrap();
            assert_eq!(thread.no_auto_settle, kept);
            serde_json::from_str::<serde_json::Value>(&slim_thread(&thread)).unwrap()
        };
        assert!(SLIM_THREAD.contains(&"no_auto_settle"));
        assert_eq!(row(true)["no_auto_settle"], true, "kept out: said in the cut row");
        assert!(row(false).get("no_auto_settle").is_none(), "may settle: left out");
    }

    /// A list folds a thread waiting in the background into Waiting, so the
    /// cut row keeps what it waits on: its harness's background work, its
    /// helpers. An idle row grows by none of them; a peer wait (only ever
    /// while a turn runs) is never in the cut row.
    #[test]
    fn a_slim_thread_row_keeps_what_it_waits_on_and_an_idle_row_grows_by_nothing() {
        let base = || {
            serde_json::json!({
                "id": "thr_01JD0000000000000000000001", "project": "prj_01JD0000000000000000000002", "title": "Plan the launch",
                "role": "rol_01JD0000000000000000000004", "state": "asleep", "origin": {"kind": "member", "member": "mem_01JD0000000000000000000003"},
                "parent": null, "pinned": false, "snoozed_until": null, "last_seq": 812, "last_line": "Done.", "last_at": 1794873600000u64,
                "rev": 22229, "created_rev": 100})
        };
        let cut = |row: serde_json::Value| {
            let thread: crate::Thread = serde_json::from_value(row).unwrap();
            serde_json::from_str::<serde_json::Value>(&slim_thread(&thread)).unwrap()
        };
        let idle = cut(base());
        for field in ["holds_work", "waits_on_helpers", "helper_wait_indefinite"] {
            assert!(SLIM_THREAD.contains(&field), "{field}");
            assert!(idle.get(field).is_none(), "{field}: {idle}");
        }
        assert!(!SLIM_THREAD.contains(&"waiting_on"), "a peer wait lasts only while a turn runs");
        let mut row = base();
        row["holds_work"] = true.into();
        row["waiting_on"] = serde_json::json!({"question": "Which base?", "thread": "thr_01JD0000000000000000000009", "until": 1794873700000u64});
        row["waits_on_helpers"] = serde_json::json!(["thr_01JD0000000000000000000008"]);
        row["helper_wait_indefinite"] = true.into();
        let waiting = cut(row);
        assert_eq!(waiting["holds_work"], true);
        assert!(waiting.get("waiting_on").is_none(), "{waiting}");
        assert_eq!(waiting["waits_on_helpers"], serde_json::json!(["thr_01JD0000000000000000000008"]));
        assert_eq!(waiting["helper_wait_indefinite"], true);
    }

    /// One live frame of a session, as the hub writes it (without its `t`).
    /// A standalone terminal with every field it can carry.
    fn terminal_session(node: &str) -> serde_json::Value {
        serde_json::json!({"id": "pty-1", "node": node, "cwd": "/home/a/src", "shell": "zsh", "cols": 80, "rows": 24, "title": "notes.md",
            "program": "vim", "busy": true, "exited": false, "exit_code": 0, "created_at": 1794873600000u64, "host_replies": true, "clipboard_read": true})
    }

    /// Every terminal ask a client makes reads back as it was written, and
    /// one a newer client makes is passed over.
    #[test]
    fn a_clients_terminal_asks_read_back_as_written() {
        use serde_json::json;
        let node = || NodeId::parse("nod_01JD0000000000000000000008").unwrap();
        let asks = [
            Wanted::TerminalOpen { node: node(), cwd: Some("~/src".into()), cols: 80, rows: 24, shell: Some("/bin/zsh".into()) },
            Wanted::TerminalOpen { node: node(), cwd: None, cols: 80, rows: 24, shell: None },
            Wanted::TerminalList { node: None },
            Wanted::TerminalList { node: Some(node()) },
            Wanted::TerminalSubscribe { node: node(), terminal_id: "pty-1".into(), after_seq: Some(41) },
            Wanted::TerminalUnsubscribe { node: node(), terminal_id: "pty-1".into() },
            Wanted::TerminalInput { node: node(), terminal_id: "pty-1".into(), viewer_id: "tab-a".into(), seq: 3, data_b64: "bHMNCg==".into() },
            Wanted::TerminalResize { node: node(), terminal_id: "pty-1".into(), cols: 120, rows: 40 },
            Wanted::TerminalClose { node: node(), terminal_id: "pty-1".into() },
            Wanted::TerminalStatus { node: node(), terminal_id: "pty-1".into() },
            Wanted::TerminalClipboardRead { node: node() },
        ];
        for what in asks {
            let get = ClientFrame::Get(GetRequest { req: 7, what });
            let text = serde_json::to_string(&get).unwrap();
            assert_eq!(serde_json::from_str::<ClientFrame>(&text).unwrap(), get, "{text}");
        }
        let get: ClientFrame = serde_json::from_value(json!({"t": "get", "req": 8, "what": "terminal_subscribe", "node": "nod_01JD0000000000000000000008", "terminal_id": "pty-1"})).unwrap();
        assert_eq!(get, ClientFrame::Get(GetRequest { req: 8, what: Wanted::TerminalSubscribe { node: node(), terminal_id: "pty-1".into(), after_seq: None } }));
        let later: ClientFrame = serde_json::from_value(json!({"t": "get", "req": 9, "what": "terminal_split", "node": "nod_01JD0000000000000000000008"})).unwrap();
        assert_eq!(later, ClientFrame::Get(GetRequest { req: 9, what: Wanted::Unknown }));
        assert!(CLIENT_FEATURES.contains(&crate::terminal::TERMINAL_PTY_CLIENT_FEATURE));
    }

    fn integration_frame() -> serde_json::Value {
        serde_json::json!({"session_id": "ise_01JD0000000000000000000001", "thread_id": "thr_01JD0000000000000000000002", "kind": "run_cloud_ios", "seq": 3,
            "timestamp_ms": 1794873600000u64, "mime_type": "image/png", "width": 390, "height": 844, "data_base64": "iVBORw0KGgo=",
            "last_action_label": "Tapped \"Sign in\"", "url": "https://app.example.com/login"})
    }

    /// Every example, by file name: `client-…` from a client, `hub-…` from a
    /// hub. Each has every field its frame can carry.
    fn examples() -> Vec<(&'static str, serde_json::Value)> {
        use serde_json::json;
        const THR: &str = "thr_01JD0000000000000000000001";
        const PRJ: &str = "prj_01JD0000000000000000000002";
        const MEM: &str = "mem_01JD0000000000000000000003";
        const ITM: &str = "itm_01JD0000000000000000000004";
        const ASK: &str = "ask_01JD0000000000000000000005";
        const PLC: &str = "plc_01JD0000000000000000000006";
        const PAG: &str = "pag_01JD0000000000000000000007";
        const NOD: &str = "nod_01JD0000000000000000000008";
        const BLOB: &str = "sha256:0000000000000000000000000000000000000000000000000000000000000001";
        const BCH: &str = "bch_01JD0000000000000000000011";
        const BPO: &str = "bpo_01JD0000000000000000000012";
        const BPR: &str = "bpo_01JD0000000000000000000013";
        let board_channel = json!({"id": BCH, "project": PRJ, "path": "dev/hub", "name": "dev/hub", "topic": "What the next thread should know",
            "by": {"kind": "thread", "thread": THR}, "at": 1794873600000u64, "archived": false, "threads": 1, "messages": 2,
            "last_seq": 48180u64, "last_at": 1794873600002u64, "rev": 22231, "created_rev": 22200});
        let board_post = json!({"id": BPO, "seq": 48179u64, "channel": BCH, "project": PRJ, "path": "dev/hub", "by": {"kind": "member", "member": MEM},
            "handle": "alex", "kind": "task", "body": "Lease reaper and ready queue", "labels": {"kind": "feature", "task": "claimed", "claim.holder": "workhorse-4f", "claim.until": "1794874500000"},
            "data": {"schema": "bench@1", "value": {"name": "pages", "p99_ms": 1.9}},
            "attachments": [{"page": PAG, "name": "plan", "size": 120}],
            "acks": {"on-it": [{"kind": "thread", "thread": THR}]},
            "mentions": [THR],
            "task": {"state": "claimed", "owner": {"kind": "member", "member": MEM}, "needs": [48100u64], "lease_default": 900, "epoch": 1,
                "claim": {"claim": "bcl_01JD0000000000000000000014", "holder": THR, "handle": "workhorse-4f", "until": 1794874500000u64, "at": 1794873600000u64, "renewals": 0}},
            "replies": 1, "last_reply_at": 1794873600002u64, "last_reply_seq": 48180u64, "revision": 0, "deleted": false, "at": 1794873600001u64,
            "rev": 22231, "created_rev": 22220});
        let board_reply = json!({"id": BPR, "seq": 48180u64, "channel": BCH, "project": PRJ, "path": "dev/hub", "parent": BPO, "root_seq": 48179u64, "reply_to": 48179u64,
            "by": {"kind": "thread", "thread": THR}, "handle": "workhorse-4f", "hue": 3, "kind": "post", "body": "Claimed; reaper first.",
            "schedule": {"id": "bsc_01JD0000000000000000000015", "n": 2},
            "replies": 0, "revision": 1, "deleted": false, "edited_at": 1794873600003u64, "at": 1794873600002u64, "rev": 22231, "created_rev": 22231});
        let thread_row = json!({
            "id": THR, "project": PRJ, "title": "Plan the launch", "named_by": "member", "role": null, "model": "a model",
            "harness": "a harness", "chosen": false, "place": null, "node": null, "state": "running",
            "account": null, "origin": {"kind": "member", "member": MEM}, "parent": null, "outcomes": [],
            "queued": [{"id": "01JD0000000000000000000009", "text": "And the date?", "by": {"kind": "member", "member": MEM}, "at": 1794873600000u64}],
            "context": null, "pinned": false, "snoozed_until": null, "last_seq": 812, "last_line": "Done.",
            "last_at": 1794873600000u64, "pinned_place": null, "rev": 22229, "created_rev": 100
        });
        let text = json!({"seq": 812, "first": 790, "at": 1794873600000u64, "block": 41, "open": true,
            "entry": {"kind": "text", "text": "The first three are done."}});
        let action = json!({"seq": 813, "at": 1794873600001u64, "block": 42,
            "entry": {"kind": "action", "label": "Read the plan", "state": "done", "output": null, "job": null}});
        let started = json!({"seq": 814, "at": 1794873600002u64, "block": 43,
            "turn": {"mark": "started", "harness": "a harness", "model": "a model"}});
        let ended = json!({"seq": 815, "at": 1794873600003u64, "block": 44,
            "turn": {"mark": "ended", "outcome": "failed", "error": "the model stopped"}, "sent_seq": 102});
        let asked = json!({"seq": 816, "at": 1794873600004u64, "block": 45,
            "entry": {"kind": "ask", "ask": ASK},
            "ask": {"kind": "approve", "state": "answered",
                "questions": [{"id": "q1", "header": "Send", "text": "Send it now?", "options": ["Yes", "No"], "many": false, "multiline": false, "prefill": null}],
                "answers": [{"question": "q1", "labels": ["Yes"]}]}});
        vec![
            ("client-hello", json!({"t": "hello", "token": "a-token", "have": {"core": 1, "open": 2, "threads": 3}, "project": PRJ, "tails": {THR: 812}, "parts": true,
                "version": 1, "min_version": 1, "max_version": 1, "features": ["catch_up_parts", "app_version", "page_window"]})),
            ("client-view", json!({"t": "view", "project": PRJ})),
            ("client-focus", json!({"t": "focus", "focused": true, "surface": "inbox"})),
            ("client-register_push", json!({"t": "register_push", "provider": "apns", "environment": "production",
                "device_token": "a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1", "push_public_key": "JrNeZCB99ODs0DEw6jiIBM4iXNmPlVfEQkZEsvQvDTo", "topic": "dev.pill.app"})),
            ("client-unregister_push", json!({"t": "unregister_push"})),
            ("client-device_prove", json!({"t": "device_prove"})),
            ("client-device_key_add", json!({"t": "device_key_add", "public_key": "BGsX0fLhLEJH-Lzm5WOkQPJ3A32BLeszoPShOUXYmMKWT-NC4v4af5uO5-tKfA-eFivOM1drMV7Oy7ZAaDe_UfU", "token": "0123456789abcdef"})),
            ("client-hello-proof", json!({"t": "hello", "token": "", "have": {"core": 1, "open": 2, "threads": 3}, "project": null,
                "proof": {"device": "dev_01JD0000000000000000000016", "key": "0123456789abcdef", "sig": "c2ln"}})),
            ("client-secret_intake-get_spec", json!({"t": "secret_intake", "op": "get_spec", "token": "sit_0123456789abcdef", "hub_key": "hpk_0123456789abcdef0123"})),
            ("client-secret_intake-submit", json!({"t": "secret_intake", "op": "submit", "token": "sit_0123456789abcdef", "label": "Travel card",
                "payload": {"cardholder": "A Member", "cvv": "123", "exp_month": 12, "exp_year": 2028, "kind": "card", "number": "4242424242424242", "v": 1}})),
            ("client-open", json!({"t": "open", "thread": THR, "have": 812})),
            ("client-close", json!({"t": "close", "thread": THR})),
            ("client-page", json!({"t": "page", "req": 3, "thread": THR, "before": 791, "limit": 400})),
            ("client-page-after", json!({"t": "page", "req": 4, "thread": THR, "after": 1190, "limit": 400})),
            ("client-page-around", json!({"t": "page", "req": 5, "thread": THR, "around": 52000, "limit": 200})),
            ("client-detail", json!({"t": "detail", "req": 9, "thread": THR, "seq": 813})),
            ("client-get", json!({"t": "get", "req": 7, "what": "closed_items", "project": PRJ, "since": 22000})),
            ("client-get-threads", json!({"t": "get", "req": 8, "what": "threads", "threads": [THR]})),
            ("client-get-folder", json!({"t": "get", "req": 9, "what": "folder", "place": PLC, "project": PRJ, "path": "~/work/film", "after": "b.txt", "limit": 200})),
            ("client-get-file", json!({"t": "get", "req": 10, "what": "file", "place": PLC, "project": PRJ, "path": "~/work/film/shot list.txt", "offset": 0, "length": 65536})),
            ("client-get-picture", json!({"t": "get", "req": 12, "what": "picture", "at": BLOB})),
            ("client-get-page", json!({"t": "get", "req": 11, "what": "page", "page": PAG, "version": 1})),
            ("client-get-settings", json!({"t": "get", "req": 12, "what": "settings"})),
            ("client-get-found", json!({"t": "get", "req": 13, "what": "found", "node": NOD, "folders": ["~/work"], "fresh": true})),
            ("client-get-changes", json!({"t": "get", "req": 14, "what": "changes", "thread": THR, "scope": "turn"})),
            ("client-get-since_seen", json!({"t": "get", "req": 15, "what": "since_seen", "project": PRJ})),
            ("client-get-channel_sent", json!({"t": "get", "req": 16, "what": "channel_sent", "thread": THR})),
            ("client-cmd", json!({"t": "cmd", "id": "01JD0000000000000000000010", "name": "thread.rename",
                "args": {"thread": THR, "title": "The launch"}, "expect": [{"row": {"kind": "thread", "id": THR}, "rev": 22100}]})),
            ("client-ping", json!({"t": "ping", "n": 5})),
            ("client-pace", json!({"t": "pace", "low_bandwidth": true})),
            ("client-pace-live_screens", json!({"t": "pace", "low_bandwidth": true, "defer_live_screens": true, "live_screen_threads": [THR]})),
            ("client-pace-live_screens_received", json!({"t": "pace", "low_bandwidth": true, "defer_live_screens": true, "live_screen_threads": [THR],
                "live_screens_received": [{"thread_id": THR, "seq": 3, "timestamp_ms": 1796083200000i64},
                    {"thread_id": THR, "session_id": "ise_01JD0000000000000000000001", "seq": 9, "timestamp_ms": 1796083200000i64}]})),
            ("client-hello-low_bandwidth", json!({"t": "hello", "token": "a-token", "have": {"core": 1, "open": 2, "threads": 3}, "project": null,
                "parts": true, "version": 1, "min_version": 1, "max_version": 1, "features": ["slow_link_tuning"], "low_bandwidth": true})),
            ("client-board", json!({"t": "board", "project": PRJ, "scope": "dev/", "after": 48100u64, "rev": 4821u64})),
            ("client-deliverables", json!({"t": "deliverables", "watch": true, "project": PRJ})),
            ("client-deliverables-all", json!({"t": "deliverables", "watch": true})),
            ("client-deliverables-stop", json!({"t": "deliverables", "watch": false})),
            ("client-get-board_channels", json!({"t": "get", "req": 16, "what": "board_channels", "project": PRJ})),
            ("client-get-providers", json!({"t": "get", "req": 18, "what": "providers"})),
            ("client-get-read", json!({"t": "get", "req": 19, "what": "read", "name": "sandboxes.list", "args": {"provider": "sbx_01JD0000000000000000000014", "list": "live", "page": 1}})),
            ("client-pair", json!({"t": "pair", "token": "pd_0123456789abcdef", "name": "iPhone", "hub_key": "hpk_0123456789abcdef0123", "os": "iOS 26", "client": "Safari"})),
            ("client-get-usage_dashboard", json!({"t": "get", "req": 19, "what": "usage_dashboard", "range": "30d", "tz": "Asia/Dubai",
                "group_by": "model", "filter": {"include": {"models": ["claude-opus-5-5"]}, "exclude": {"projects": ["Outside Pill"]}}, "live": true})),
            ("client-get-usage_settings", json!({"t": "get", "req": 20, "what": "usage_settings",
                "change": {"op": "price", "model": "kimi-k3", "tier": 0, "from": "2026-11-01", "usd_in": 0.6, "usd_out": 2.5, "usd_cache_read": 0.15}})),
            ("client-get-dictation_transcribe", json!({"t": "get", "req": 21, "what": "dictation_transcribe", "audio_base64": "GkXfow==",
                "mime_type": "audio/webm;codecs=opus", "filename": "dictation.webm", "skip_cleanup": false})),
            ("client-get-dictation_transcribe-scoped", json!({"t": "get", "req": 23, "what": "dictation_transcribe", "project": PRJ, "thread": THR,
                "audio_base64": "GkXfow==", "mime_type": "audio/webm;codecs=opus"})),
            ("client-get-dictation_status", json!({"t": "get", "req": 22, "what": "dictation_status"})),
            ("client-get-dictation_warm", json!({"t": "get", "req": 25, "what": "dictation_warm", "project": PRJ, "thread": THR})),
            ("client-get-dictation_begin", json!({"t": "get", "req": 26, "what": "dictation_begin", "id": "0f8c6a2e-9b1d-4c33-a1f0-2b7c5e9d1a44", "rate": 16000,
                "project": PRJ, "thread": THR, "skip_cleanup": false})),
            ("client-get-dictation_begin-recorded", json!({"t": "get", "req": 30, "what": "dictation_begin", "id": "0f8c6a2e-9b1d-4c33-a1f0-2b7c5e9d1a44", "rate": 16000,
                "project": PRJ, "thread": THR, "mime_type": "audio/mp4", "filename": "speech.mp4"})),
            ("client-get-dictation_chunk", json!({"t": "get", "req": 27, "what": "dictation_chunk", "id": "0f8c6a2e-9b1d-4c33-a1f0-2b7c5e9d1a44", "seq": 0, "pcm_b64": "AAABAP//"})),
            ("client-get-dictation_end", json!({"t": "get", "req": 28, "what": "dictation_end", "id": "0f8c6a2e-9b1d-4c33-a1f0-2b7c5e9d1a44"})),
            ("client-get-dictation_abort", json!({"t": "get", "req": 29, "what": "dictation_abort", "id": "0f8c6a2e-9b1d-4c33-a1f0-2b7c5e9d1a44"})),
            ("client-get-tts_status", json!({"t": "get", "req": 41, "what": "tts_status"})),
            ("client-get-tts_speak", json!({"t": "get", "req": 42, "what": "tts_speak", "session_id": "5d1c2b7e-0a4f-4e8b-9c3d-6f2a1b0e9d77",
                "text": "The venue is booked.", "voice": "af_heart", "rate": 1.25})),
            ("client-get-tts_cancel", json!({"t": "get", "req": 43, "what": "tts_cancel", "session_id": "5d1c2b7e-0a4f-4e8b-9c3d-6f2a1b0e9d77"})),
            ("client-get-harness_sign_in", json!({"t": "get", "req": 23, "what": "harness_sign_in", "node": NOD, "harness": "muse", "action": "start"})),
            ("client-get-harness_updates", json!({"t": "get", "req": 24, "what": "harness_updates", "node": NOD, "harness": "codex", "action": "apply"})),
            ("client-get-integration_session_frames", json!({"t": "get", "req": 41, "what": "integration_session_frames", "session_id": "ise_01JD0000000000000000000001"})),
            ("client-get-integration_session_frames-refresh", json!({"t": "get", "req": 43, "what": "integration_session_frames", "session_id": "ise_01JD0000000000000000000001", "refresh_live_url": true})),
            ("client-get-sidebar_page_auth", json!({"t": "get", "req": 30, "what": "sidebar_page_auth", "page": "spg_01JD0000000000000000000019", "scope": "page", "provider": "github",
                "action": {"op": "connect", "bundle": {"kind": "oauth", "access_token": "gho_example", "token_type": "Bearer", "refresh_token": "ghr_example",
                    "expires_at": 1794877200000u64, "extra_headers": {"X-Api-Version": "2022-11-28"}, "account_label": "octo@example.com"}}})),
            ("client-get-threads_page", json!({"t": "get", "req": 30, "what": "threads_page", "project": PRJ, "bucket": "settled",
                "after": "[1794873600000,100,\"thr_01JD0000000000000000000002\"]", "limit": 50})),
            ("client-get-threads_page-home", json!({"t": "get", "req": 31, "what": "threads_page", "home_only": true, "bucket": "listed", "limit": 200})),
            ("client-get-threads_page-filters", json!({"t": "get", "req": 36, "what": "threads_page", "home_only": true, "bucket": "listed", "limit": 50,
                "query": "launch plan", "hidden_hub": false, "contact": "ctc_01JD0000000000000000000023", "channel": "telegram",
                "routine": "rtn_01JD0000000000000000000024", "origin_thread": THR})),
            ("client-get-threads_page-scopes", json!({"t": "get", "req": 37, "what": "threads_page", "project": PRJ, "bucket": "agent",
                "outcome": "out_01JD0000000000000000000021", "hidden_hub": true, "search_kind": "threads"})),
            ("client-get-items_page", json!({"t": "get", "req": 33, "what": "items_page", "project": PRJ, "outcome": "out_01JD0000000000000000000021",
                "after": "[\"000001\",22100,\"itm_01JD0000000000000000000022\"]", "limit": 100})),
            ("client-get-items", json!({"t": "get", "req": 34, "what": "items", "items": ["itm_01JD0000000000000000000022"]})),
            ("client-get-items_page-home", json!({"t": "get", "req": 35, "what": "items_page", "home_only": true, "limit": 50})),
            ("client-get-items_page-no-outcome", json!({"t": "get", "req": 38, "what": "items_page", "project": PRJ, "no_outcome": true, "limit": 50})),
            ("client-get-cua_input", json!({"t": "get", "req": 39, "what": "cua_input", "thread": THR, "node": NOD, "seq": 3,
                "event": {"kind": "click", "x": 0.5, "y": 0.25, "button": "right", "count": 1, "modifiers": ["shift"]}})),
            ("client-get-cua_input-text", json!({"t": "get", "req": 40, "what": "cua_input", "thread": THR, "seq": 4, "event": {"kind": "type_text", "text": "Hello"}})),
            ("client-get-notices_page", json!({"t": "get", "req": 32, "what": "notices_page", "project": PRJ, "after": "[1794873600000,22200,\"ntc_01JD0000000000000000000020\"]", "limit": 50})),
            ("client-get-board_read", json!({"t": "get", "req": 17, "what": "board_read", "name": "board.read", "args": {"channel": "dev/hub", "after": 48100u64, "limit": 50}})),
            ("hub-welcome", json!({"t": "welcome", "member": MEM, "rev": 22221, "batch_ms": 100, "screenful": 400, "warm_most": 64,
                "version": 1, "features": ["app_version", "catch_up_parts"], "app_version": "0.1.0+a1b2c3", "device": "dev_01JD0000000000000000000015", "hub_key": "hpk_0123456789abcdef0123",
                "hub_e2e_key": "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8"})),
            ("hub-welcome-early_key", json!({"t": "welcome", "member": MEM, "rev": 22221, "batch_ms": 100, "screenful": 400, "warm_most": 64, "version": 1,
                "relay_early_key": {"id": "AAECAwQFBgc", "key": "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8", "ttl_ms": 86400000}})),
            ("hub-paired", json!({"t": "paired", "device": "dev_01JD0000000000000000000015", "member": MEM, "token": "0123456789abcdef", "hub_key": "hpk_0123456789abcdef0123"})),
            ("hub-paired-hardens", json!({"t": "paired", "device": "dev_01JD0000000000000000000015", "member": MEM, "token": "0123456789abcdef", "hub_key": "hpk_0123456789abcdef0123", "hardens": true})),
            ("hub-device_challenge", json!({"t": "device_challenge", "nonce": "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8"})),
            ("hub-device_key_kept", json!({"t": "device_key_kept", "key": "0123456789abcdef", "hub_key": "hpk_0123456789abcdef0123"})),
            ("hub-device_key_kept-refused", json!({"t": "device_key_kept", "error": "that is no device key"})),
            ("hub-secret_intake_reply-spec", json!({"t": "secret_intake_reply", "ok": true, "spec": {"title": "Add a card", "what": "The card for travel bookings",
                "requester": "Assistant", "name": "TRAVEL_CARD", "secret_kind": "card", "label": "Travel card", "fields": [], "scope": "workspace", "expires_at": 1797712559459u64}})),
            ("hub-secret_intake_reply-kept", json!({"t": "secret_intake_reply", "ok": true, "kept": {"name": "TRAVEL_CARD", "kind": "card", "label": "Travel card",
                "meta": {"brand": "visa", "cardholder": "A Member", "exp_month": 12, "exp_year": 2028, "last4": "4242"}}})),
            ("hub-secret_intake_reply-error", json!({"t": "secret_intake_reply", "ok": false, "error": "the link expired"})),
            ("hub-pair_waiting", json!({"t": "pair_waiting", "request": "prq_01JD0000000000000000000016", "expires_at": 1794873780000u64})),
            ("hub-read_got", json!({"t": "read_got", "req": 19, "answer": {"items": [{"id": "sb-0001", "up_s": 60}], "total": 1, "page": 1}})),
            ("hub-rows-catch-up", json!({"t": "rows", "reset": ["threads"], "changes": [{"change": "put", "row": {"kind": "thread", "row": thread_row}}]})),
            // The first frame of a catch-up, and of one of its parts, says how many rows follow.
            ("hub-rows-catch-up-progress", json!({"t": "rows", "reset": ["open"], "changes": [{"change": "gone", "row": {"kind": "item", "id": ITM}, "rev": 22230}],
                "catch_up_total": 10175, "part_total": 9500})),
            ("hub-rows-batch", json!({"t": "rows", "from": 22221, "to": 22230, "changes": [
                {"change": "put", "row": {"kind": "thread", "row": thread_row}},
                {"change": "gone", "row": {"kind": "item", "id": ITM}, "rev": 22230}]})),
            // The projects whose tasks in no outcome this batch changed the count of (`other_item_counts`): zero, none left.
            ("hub-rows-batch-other-items", json!({"t": "rows", "from": 22221, "to": 22230, "changes": [
                {"change": "gone", "row": {"kind": "item", "id": ITM}, "rev": 22230}], "other_items": {PRJ: 0}})),
            ("hub-rows-catch-up-slim", json!({"t": "rows", "reset": ["threads"], "changes": [{"change": "put", "row": {"kind": "thread", "row": {
                "id": THR, "project": PRJ, "title": "Plan the launch", "role": null, "state": "running",
                "origin": {"kind": "member", "member": MEM}, "parent": null, "pinned": false, "snoozed_until": null,
                "last_seq": 812, "last_line": "Done.", "last_at": 1794873600000u64, "model": "Sonnet 5.5", "harness": "Claude Code",
                "turn_by": {"kind": "member", "member": MEM},
                "queued": [{"id": "qm1", "text": "Also check the mobile gateway.", "by": {"kind": "member", "member": MEM}, "at": 1794873600000u64}],
                "rev": 22229, "created_rev": 100}}}], "slim": true})),
            // A contact's conversation keeps its tag cut to a list: Threads leaves the Assistant's threads out by it.
            ("hub-rows-catch-up-assistant-slim", json!({"t": "rows", "reset": ["threads"], "changes": [{"change": "put", "row": {"kind": "thread", "row": {
                "id": THR, "project": null, "title": "Lisbon flights", "role": null, "state": "asleep",
                "origin": {"kind": "channel", "channel": "iMessage", "contact": "ctc_01JD0000000000000000000012"}, "parent": null, "pinned": false,
                "snoozed_until": null, "last_seq": 4, "last_line": "Booked.", "last_at": 1794873600000u64,
                "assistant": {"session_context": "message_assistant", "contact_id": "ctc_01JD0000000000000000000012", "contact_name": "Noor",
                    "contact_tier": "trusted", "line": "iMessage", "agent": false, "stored": true, "reads": true},
                "rev": 22229, "created_rev": 100}}}], "slim": true})),
            ("hub-caught_up", json!({"t": "caught_up", "rev": 22221})),
            ("hub-caught_up-part", json!({"t": "caught_up", "rev": 22221, "part": "first"})),
            ("hub-caught_up-other-items", json!({"t": "caught_up", "rev": 22221, "part": "core", "other_items": {PRJ: 2}})),
            ("hub-behind", json!({"t": "behind", "from": 22229})),
            ("hub-done", json!({"t": "done", "id": "01JD0000000000000000000010", "rev": 22230, "output": {"kind": "created", "row": {"kind": "thread", "id": THR}}, "again": true})),
            ("hub-refused", json!({"t": "refused", "id": "01JD0000000000000000000011", "reason": "thr_… does not exist",
                "rejected": {"why": "not_found", "row": {"kind": "thread", "id": THR}}})),
            ("hub-pieces-open", json!({"t": "pieces", "thread": THR, "after": 789, "pieces": [text, action, started, ended, asked], "live": true})),
            ("hub-pieces-page", json!({"t": "pieces", "thread": THR, "after": 390, "pieces": [text], "req": 3})),
            ("hub-pieces-window", json!({"t": "pieces", "thread": THR, "after": 789, "pieces": [text], "req": 5, "has_older": true, "has_newer": true, "window": true})),
            ("hub-piece", json!({"t": "piece", "thread": THR, "p": {"seq": 817, "at": 1794873600005u64, "block": 46, "open": true, "entry": {"kind": "thinking", "text": "Which"}}})),
            ("hub-warm", json!({"t": "warm", "threads": [THR]})),
            ("hub-detail", json!({"t": "detail", "req": 9, "thread": THR, "seq": 813,
                "detail": {"tool": "read", "input": {"path": "plan.md"}, "output": "…", "exit_code": 0, "closed_by_node": false}})),
            ("hub-got", json!({"t": "got", "req": 7, "rev": 22229, "rows": [{"kind": "thread", "row": thread_row}]})),
            ("hub-files-page", json!({"t": "files", "req": 9, "page": {"id": "9", "path": "~/work/film", "entries": [
                {"name": "cuts", "kind": "folder", "size": 0, "modified": 1794873600000u64, "hidden": false},
                {"name": "shot list.txt", "kind": "file", "size": 2048, "modified": 1794873600000u64, "hidden": false}],
                "after": null, "error": null}})),
            ("hub-files-piece", json!({"t": "files", "req": 10, "piece": {"id": "10", "path": "~/work/film/shot list.txt", "offset": 0,
                "size": 2048, "text": "1. Wide of the harbour", "length": 22, "error": null}})),
            ("hub-page_read", json!({"t": "page_read", "req": 11, "rev": 22231, "page": {
                "id": PAG, "project": PRJ, "thread": THR, "title": "The launch plan", "kind": "plan",
                "versions": [{"number": 1, "blob": BLOB, "by": {"kind": "thread", "thread": THR}, "at": 1794873600000u64}],
                "sign_off": null, "inline": false, "rev": 22230, "created_rev": 22230},
                "version": 1, "content": "The launch plan: book the venue first."})),
            ("hub-picture_read", json!({"t": "picture_read", "req": 12, "at": BLOB, "media_type": "image/png", "data": "iVBORw0KGgo="})),
            ("hub-settings", json!({"t": "settings", "req": 12, "settings": [
                {"name": "Memory", "scope": "project", "commands": [{"name": "project.set_memory", "description": "Turn memory on or off for a project.",
                    "member_only": false, "args": {"type": "object", "properties": {"project": {"type": "string"}, "on": {"type": "boolean"}}}}]}],
                "not_commands": []})),
            ("hub-failed-request", json!({"t": "failed", "req": 3, "reason": "the store could not be read"})),
            ("hub-failed-open", json!({"t": "failed", "req": 0, "thread": THR, "reason": "the store could not be read"})),
            ("hub-pong", json!({"t": "pong", "n": 5})),
            ("hub-bye", json!({"t": "bye", "why": "stopping", "reason": "the hub is stopping"})),
            ("hub-found", json!({"t": "found", "req": 13, "found": {"node": NOD, "at": 1794873600000u64,
                "harnesses": [{"harness": "a harness", "installed": true, "version": "1.2.3", "path": "/usr/local/bin/a", "can_install": true,
                    "sessions": null, "signed_in": true, "error": null}],
                "git": [{"forge": "a forge", "cli": "a-tool", "installed": true, "path": "/usr/local/bin/a-tool", "host": "forge.example", "login": "someone", "error": null}],
                "repos": [{"path": "~/work/app", "branch": "main", "remote": "https://forge.example/someone/app.git", "host": "forge.example"}],
                "installing": []}})),
            ("hub-changes", json!({"t": "changes", "req": 14, "thread": THR, "branch": "launch-page", "files": [
                {"path": "src/page.ts", "status": "modified", "additions": 1, "deletions": 1, "binary": false,
                    "patch": "diff --git a/src/page.ts b/src/page.ts\n--- a/src/page.ts\n+++ b/src/page.ts\n@@ -1 +1 @@\n-old\n+new\n"},
                {"path": "src/new.ts", "old_path": "src/old.ts", "status": "renamed", "additions": 0, "deletions": 0, "binary": false, "patch": ""}],
                "additions": 1, "deletions": 1, "truncated": false,
                "notes": [{"path": "src/page.ts", "line": 1, "kind": "check", "text": "expected new to be old", "by": "unit tests", "link": "https://ci.example/run/1"}]})),
            ("hub-since_seen", json!({"t": "since_seen", "req": 15, "project": PRJ, "lines": ["Two tasks closed: the venue and the guest list.", "The press kit is stuck: its thread went quiet."], "since": 22000})),
            ("hub-channel_sent", json!({"t": "channel_sent", "req": 16, "thread": THR, "rev": 22000, "sent": [
                {"seq": 812, "at": 1794873600000u64, "channel": "iMessage", "contact": "ctc_01JD0000000000000000000007", "messages": ["found two", "the 6pm one’s cheaper"]},
                {"seq": 830, "at": 1794873660000u64, "channel": "iMessage", "messages": ["Noor has her flight."]}]})),
            ("hub-got-board_channels", json!({"t": "got", "req": 16, "rev": 22231, "rows": [{"kind": "board_channel", "row": board_channel}]})),
            ("hub-providers", json!({"t": "providers", "req": 18, "providers": [{"id": "google-antigravity", "name": "Antigravity", "format": "gemini",
                "address": "https://daily-cloudcode-pa.googleapis.com", "sign_in": "oauth", "dialect": "cloudcode",
                "plans": [{"name": "Pro", "worth": 1.5}], "models": {"gemini-4-neon-high": "gemini-4-neon-high(high)"},
                "risk_notice": true, "renew_lead_ms": 300000}]})),
            ("hub-usage_dashboard", json!({"t": "usage_dashboard", "req": 19, "view": {"v": 1, "asOf": 1795780800000u64, "watermark": 48211993,
                "priceBook": "2026-11-27.1", "tz": "Asia/Dubai", "range": {"from": 1793188800000u64, "to": 1795780800000u64, "grain": "day", "buckets": 30, "partialLast": true},
                "totals": {"events": 141378, "usd": 6217.72}}})),
            ("hub-usage_tick", json!({"t": "usage_tick", "from": 48211993, "watermark": 48211995, "at": 1795780860000u64,
                "deltas": [{"bucket_hour": 498828, "day": 20785, "model": 2, "harness": 3, "role": 4, "project": 5, "provider": 1, "tier": 0, "events": 2,
                    "input": 1800, "output": 1400, "reasoning": 0, "cache_read": 70000, "cache_write_short": 4500, "cache_write_long": 1200, "gen_ms": 20000}],
                "dims": [{"id": 2, "kind": 2, "name": "claude-opus-5-5", "display": "Claude Opus 5.5", "provider": 1}]})),
            ("hub-usage_settings", json!({"t": "usage_settings", "req": 20, "settings": {"tz": "Asia/Dubai", "machineTz": "Asia/Dubai", "prices": [], "plans": []}})),
            ("hub-dictation_result", json!({"t": "dictation_result", "req": 21, "ok": true, "text": "I want to buy bananas.",
                "raw_text": "I want to buy eggs and bananas, wait no, eggs just bananas", "cleaned_text": "I want to buy bananas.",
                "used_cleanup": true, "cleanup_warning": "slow", "provider": "openrouter", "model": "google/gemini-2.5-flash",
                "duration_ms": 1840, "error": "none", "needs_setup": false})),
            ("hub-integration_pip", {
                let mut frame = integration_frame();
                frame.as_object_mut().unwrap().insert("t".into(), json!("integration_pip"));
                frame
            }),
            ("hub-integration_session_frames", json!({"t": "integration_session_frames", "req": 41, "session_id": "ise_01JD0000000000000000000001", "frames": [integration_frame()],
                "live_url": "https://live.browser-use.com/?wss=wss%3A%2F%2Fexample.cdp.invalid%2Fdevtools", "live_url_seq": 2})),
            ("hub-integration_session_live_url", json!({"t": "integration_session_live_url", "session_id": "ise_01JD0000000000000000000001", "thread_id": "thr_01JD0000000000000000000002",
                "seq": 2, "live_url": "https://live.browser-use.com/?wss=wss%3A%2F%2Fexample.cdp.invalid%2Fdevtools"})),
            ("hub-terminal_opened", json!({"t": "terminal_opened", "req": 50, "session": terminal_session(NOD)})),
            ("hub-terminal_listed", json!({"t": "terminal_listed", "req": 51, "sessions": [terminal_session(NOD)],
                "notes": [{"node": "nod_01JD0000000000000000000017", "reason": "Update this machine's Pill Node to use the interactive terminal"}]})),
            ("hub-terminal_subscribed", json!({"t": "terminal_subscribed", "req": 52, "session": terminal_session(NOD)})),
            ("hub-terminal_status", json!({"t": "terminal_status", "req": 53, "session": terminal_session(NOD)})),
            ("hub-terminal_ack", json!({"t": "terminal_ack", "req": 54})),
            ("hub-terminal_event", json!({"t": "terminal_event", "node": NOD, "terminal_id": "pty-1", "event": {"kind": "exit", "seq": 12, "exit_code": 130, "signal": "SIGINT"}})),
            ("hub-terminal_clipboard", json!({"t": "terminal_clipboard", "req": 55, "text": "git switch main\n"})),
            ("hub-cua_pip", json!({"t": "cua_pip", "thread_id": "thr_01JD0000000000000000000002", "seq": 3, "timestamp_ms": 1794873600000u64,
                "mime_type": "image/png", "width": 960, "height": 600, "data_base64": "iVBORw0KGgo=", "active_app": "Safari",
                "last_action_label": "Clicked \"Save\" in Safari", "cursor": {"x_norm": 0.5, "y_norm": 0.25, "action_kind": "click"}, "target_kind": "window"})),
            ("hub-live_screen_held", json!({"t": "live_screen_held", "thread_id": THR, "seq": 3, "timestamp_ms": 1794873600000u64,
                "active_app": "Safari", "last_action_label": "Clicked \"Save\" in Safari"})),
            ("hub-live_screen_held-session", json!({"t": "live_screen_held", "thread_id": THR, "session_id": "ise_01JD0000000000000000000001", "seq": 3,
                "timestamp_ms": 1794873600000u64, "last_action_label": "Opened the pricing page", "url": "https://example.com/pricing"})),
            ("hub-live_screen_held-ended", json!({"t": "live_screen_held", "thread_id": THR, "session_id": "ise_01JD0000000000000000000001", "seq": 0,
                "timestamp_ms": 0, "ended": true})),
            ("hub-dictation_status", json!({"t": "dictation_status", "req": 22, "status": {"configured": true,
                "transcription": {"mode": "api", "local_model": "whisper-base-en-q5_1", "provider": "openrouter", "base_url": "https://openrouter.ai/api/v1",
                    "wire_format": "chat_input_audio", "model": "google/gemini-2.5-flash", "key_ref": "dictation:openrouter", "language": "en"},
                "key_present": true,
                "cleanup": {"enabled": true, "harness": "Claude Code", "model": "claude-haiku-5-5", "prompt": "", "skip_short": true, "short_max_words": 40},
                "effective_prompt": "Tidy it.", "default_prompt": "Tidy it.", "vocab_count": 2,
                "catalog": [{"id": "whisper-base-en-q5_1", "label": "Whisper Base", "language": "English", "note": "Lightest", "runtime": "whisper_ggml",
                    "recommended": false, "bytes": 59721011u64, "state": "downloading", "received": 1024u64, "error": "stopped", "installed_at": 1794873600000u64, "active": false}],
                "presets": [{"id": "openrouter", "label": "OpenRouter", "base_url": "https://openrouter.ai/api/v1", "wire_format": "chat_input_audio", "example": "google/gemini-2.5-flash"}],
                "runners": {"whisper_ggml": "/usr/local/bin/whisper-cli"}, "ffmpeg": true, "streaming_pcm": true}})),
            ("hub-tts_status", json!({"t": "tts_status", "req": 41, "status": {"configured": true,
                "config": {"mode": "local", "local_model": "kokoro-82m", "local_voice": "af_heart", "provider": "openai", "base_url": "https://api.openai.com/v1",
                    "wire_format": "openai_speech", "api_model": "gpt-4o-mini-tts", "api_voice": "alloy", "key_ref": "tts:openai"},
                "key_present": true,
                "catalog": [{"id": "kokoro-82m", "label": "Kokoro-82M", "languages": ["en-US", "en-GB", "zh"], "note": "Many voices", "runtime": "sherpa_onnx_tts",
                    "license": "Apache-2.0", "license_note": "Lexicon pronunciation", "recommended": false, "bytes": 157000000u64, "default_voice": "af_heart",
                    "voices": [{"id": "af_heart", "label": "Heart", "language": "en-US", "sid": 3}, {"id": "zoey", "label": "Zoey", "language": "en-US", "file": "voice-zoey.safetensors"}],
                    "state": "downloading", "received": 1024u64, "error": "stopped", "installed_at": 1794873600000u64, "active": true, "total_bytes": 571000000u64,
                    "runner": "downloading", "runner_error": "disk full"}],
                "presets": [{"id": "openai", "label": "OpenAI", "base_url": "https://api.openai.com/v1", "wire_format": "openai_speech", "example_model": "gpt-4o-mini-tts", "example_voice": "alloy"}],
                "runners": {"sherpa_onnx_tts": "/var/lib/pill/tts/runners/sherpa_onnx_tts/bin/sherpa-onnx-offline-tts"}, "text_most": 32768}})),
            ("hub-tts_started", json!({"t": "tts_started", "req": 42, "session_id": "5d1c2b7e-0a4f-4e8b-9c3d-6f2a1b0e9d77"})),
            ("hub-tts_chunk", json!({"t": "tts_chunk", "session_id": "5d1c2b7e-0a4f-4e8b-9c3d-6f2a1b0e9d77", "seq": 0, "audio_base64": "UklGRiQAAABXQVZF",
                "mime_type": "audio/wav", "sample_rate": 24000, "channels": 1})),
            ("hub-tts_end", json!({"t": "tts_end", "session_id": "5d1c2b7e-0a4f-4e8b-9c3d-6f2a1b0e9d77"})),
            ("hub-tts_error", json!({"t": "tts_error", "req": 42, "session_id": "5d1c2b7e-0a4f-4e8b-9c3d-6f2a1b0e9d77", "error": "the hub is speaking for another device"})),
            ("hub-harness_sign_in", json!({"t": "harness_sign_in", "req": 23, "harness": "muse", "nodes": [
                {"node": NOD, "name": "Laptop", "online": true, "supported": true, "state": "waiting",
                    "verification_url": "https://muse.invalid/device", "user_code": "ABCD-1234"},
                {"node": "nod_01JD0000000000000000000017", "name": "Studio", "online": true, "supported": true, "state": "signed_in",
                    "label": "a@example.com", "avatar_url": "https://muse.invalid/a.png",
                    "usage": {"tier": "pro", "windows": [{"label": "Session", "used_percent": 42.5, "resets_at_ms": 1794873600000u64},
                        {"label": "Week", "used_percent": 104.5}]}},
                {"node": "nod_01JD0000000000000000000018", "name": "Tower", "online": false, "supported": false, "state": "offline",
                    "error": "Tower is away"}]})),
            ("hub-harness_updates", json!({"t": "harness_updates", "req": 24, "harness": "codex", "nodes": [
                {"node": NOD, "name": "Laptop", "online": true, "supported": true, "state": "available",
                    "installed_version": "codex-cli 0.167.1", "latest_version": "0.168.0", "can_apply": true, "checked_at": 1794873600000u64},
                {"node": "nod_01JD0000000000000000000017", "name": "Studio", "online": true, "supported": true, "state": "updating",
                    "installed_version": "0.167.1", "latest_version": "0.168.0", "can_apply": false, "manual_command": "brew upgrade codex",
                    "wait_reason": "waiting for 2 running chats to finish"},
                {"node": "nod_01JD0000000000000000000018", "name": "Tower", "online": false, "supported": false, "state": "offline",
                    "can_apply": false, "error": "Tower is away"}]})),
            ("hub-board_got", json!({"t": "board_got", "req": 17, "rev": 22231, "name": "board.read", "result": {"shape": "thread", "channel": board_channel, "root": board_post, "posts": [board_reply], "more": false}})),
            ("hub-board_frame", json!({"t": "board_frame", "project": PRJ, "rev": 22231, "from": 48179u64, "to": 48180u64, "msgs": [board_post, board_reply]})),
            ("hub-board_gap", json!({"t": "board_gap", "project": PRJ, "rev": 22231, "from": 48181u64, "to": 49000u64})),
            ("hub-board", json!({"t": "board", "project": PRJ, "rev": 22231, "channels": [BCH]})),
            ("hub-board-schedules", json!({"t": "board", "project": PRJ, "rev": 22232, "channels": [], "schedules": true})),
            ("hub-board-tasks", json!({"t": "board", "project": PRJ, "rev": 22233, "channels": [], "tasks": true})),
            ("hub-deliverables", json!({"t": "deliverables", "rev": 22234, "project": PRJ, "deliverables": ["del_01JD0000000000000000000025", "del_01JD0000000000000000000026"], "pages": true})),
            ("hub-deliverables-pages", json!({"t": "deliverables", "rev": 22235, "pages": true})),
            ("hub-deliverables-more", json!({"t": "deliverables", "rev": 22236, "project": PRJ})),
            ("hub-notify", json!({"t": "notify", "v": 1, "id": "ntf_0123456789abcdef0123456789", "kind": "inbox_ask_blocking", "title": "Publish the build?",
                "body": "Publish the build: puts it on the internal track.", "project_id": PRJ, "project_name": "Example", "deep_link": format!("pill://inbox/{ASK}"),
                "collapse_id": format!("ask:{ASK}"), "badge": 3, "sound": "default",
                "quick_approve": {"ask_id": ASK, "approve_label": "Approve", "decline_label": "Decline", "approve_value": "yes", "decline_value": "no"}})),
            ("hub-notify_dismiss", json!({"t": "notify_dismiss", "collapse_id": format!("ask:{ASK}"), "badge": 0})),
            ("hub-sidebar_page_store_changed", json!({"t": "sidebar_page_store_changed", "page": "spg_01JD0000000000000000000019", "scope": "member",
                "key": "__ls__:theme", "value": "dark", "entry_rev": 3, "removed": false, "updated_at": 1794873600000u64})),
            ("hub-view_contract_changed", json!({"t": "view_contract_changed", "page": "spg_01JD0000000000000000000019", "slot": "tasks", "seq": 7, "kind": "invalidate", "generation": 3})),
            ("hub-sidebar_page_auth", json!({"t": "sidebar_page_auth", "req": 30,
                "status": {"connected": true, "provider": "github", "scope": "page", "kind": "oauth", "account_label": "octo@example.com",
                    "updated_at": 1794873600000u64, "expires_at": 1794877200000u64, "expired": false, "version": 3},
                "items": [{"connected": true, "provider": "github", "scope": "page", "kind": "oauth", "account_label": "octo@example.com",
                    "updated_at": 1794873600000u64, "expires_at": 1794877200000u64, "expired": false, "version": 3},
                    {"connected": true, "provider": "linear", "scope": "workspace", "kind": "api_key", "updated_at": 1794870000000u64, "expired": false, "version": 1}]})),
            ("hub-sidebar_page_auth_changed", json!({"t": "sidebar_page_auth_changed", "page": "spg_01JD0000000000000000000019",
                "status": {"connected": false, "provider": "github", "scope": "page", "expired": false}})),
            ("hub-threads_page", json!({"t": "threads_page", "req": 30, "rev": 22231, "rows": [{"kind": "thread", "row": thread_row},
                {"kind": "seen", "row": {"member": MEM, "row": {"kind": "thread", "id": THR}, "seen_rev": 22229, "at": 1794873600000u64, "rev": 22230, "created_rev": 22230}}],
                "total": 1500, "has_more": true, "next_cursor": "[1794873600000,100,\"thr_01JD0000000000000000000002\"]"})),
            ("hub-items_page", json!({"t": "items_page", "req": 33, "rev": 22231, "rows": [], "total": 0, "has_more": false})),
            ("hub-notices_page", json!({"t": "notices_page", "req": 32, "rev": 22231, "rows": [{"kind": "notice", "row": {"id": "ntc_01JD0000000000000000000020",
                "from": {"kind": "thread", "thread": THR}, "text": "The launch plan is ready.", "key": null, "project": PRJ, "thread": THR, "at": 1794873600000u64, "past": false,
                "pinned_deliverables_count": 0, "rev": 22200, "created_rev": 22200}}, {"kind": "thread", "row": thread_row}], "total": 1421, "has_more": false})),
            ("hub-sign_in_link", json!({"t": "sign_in_link", "account": "gemini", "link": "https://accounts.example/sign-in?client=pill", "code": "ABCD-1234"})),
            ("hub-verification_required", json!({"t": "verification_required", "thread": "thr_01JD0000000000000000000002", "harness": "antigravity",
                "reason": "Verify your account to continue.", "verification_url": "https://accounts.google.com/v3/signin/continue?plt=sample", "credentials_cleared": true, "expires_at": 1794874500000u64})),
            ("hub-verification_cleared", json!({"t": "verification_cleared", "thread": "thr_01JD0000000000000000000002"})),
            ("hub-oauth_capture", json!({"t": "oauth_capture", "account": "codex", "state": "port_in_use", "port": 1455})),
            ("hub-oauth_capture-flow", json!({"t": "oauth_capture", "flow_id": "rmo_1", "state": "listening", "port": 51180})),
            ("hub-health", json!({"t": "health", "row": {"well": false, "at": 1794873600000u64,
                "recall": {"known": false, "behind_s": null, "answering": null, "last_answered": null},
                "harnesses": [{"name": "a harness", "working": false, "why": "the provider answered 429 (rate limited)", "errors_last_hour": 3,
                    "last_error": {"at": 1794873590000u64, "status": 429, "reason": "the provider answered 429 (rate limited)"}}],
                "places": [{"kind": "hub", "id": null, "name": "the hub", "up": true, "away_since": null},
                    {"kind": "node", "id": "nod_01JD0000000000000000000006", "name": "a laptop", "up": false, "away_since": 1794873000000u64}],
                "checks": [{"of": {"kind": "channel", "channel": "iMessage"}, "state": "degraded", "reason": "slow to answer",
                    "since": 1794870000000u64, "checked_at": 1794873540000u64, "fault_at": 1794873540000u64, "next_check_at": 1794873840000u64,
                    "hours": [null, null, "good", "good", "degraded"]}]}})),
        ]
    }

    /// A bucket or a request from a newer client reads as unknown: the hub
    /// answers `failed` and the line stays open, never a protocol error.
    #[test]
    fn a_page_bucket_from_a_newer_client_reads_as_unknown() {
        let get: ClientFrame = serde_json::from_str(r#"{"t":"get","req":5,"what":"threads_page","bucket":"recently_opened","limit":10}"#).unwrap();
        let ClientFrame::Get(GetRequest { what: Wanted::ThreadsPage { bucket, limit, .. }, .. }) = get else { panic!("{get:?}") };
        assert_eq!((bucket, limit), (ThreadPageBucket::Unknown, Some(10)));
        let get: ClientFrame = serde_json::from_str(r#"{"t":"get","req":6,"what":"threads_page"}"#).unwrap();
        let ClientFrame::Get(GetRequest { what: Wanted::ThreadsPage { bucket, .. }, .. }) = get else { panic!("{get:?}") };
        assert_eq!(bucket, ThreadPageBucket::All);
    }

    /// A page's filters ride the `get` only when given, so a page without
    /// them is the same frame as before; an older hub (which reads no
    /// filter) takes one with them all the same, its fields left unread.
    #[test]
    fn a_page_of_threads_carries_its_filters_only_when_given() {
        use crate::ids::RoutineId;
        assert!(CLIENT_FEATURES.contains(&THREADS_PAGE_FILTERS_FEATURE));
        let plain = ClientFrame::Get(GetRequest {
            req: 1,
            what: Wanted::ThreadsPage { project: None, home_only: true, bucket: ThreadPageBucket::Listed, outcome: None, after: None, limit: None, query: None, hidden_hub: None, contact: None, channel: None, routine: None, origin_thread: None, search_kind: None },
        });
        assert_eq!(serde_json::to_string(&plain).unwrap(), r#"{"t":"get","req":1,"what":"threads_page","home_only":true,"bucket":"listed"}"#);
        let text = r#"{"t":"get","req":2,"what":"threads_page","bucket":"agent","query":"Launch","hidden_hub":false,"contact":"ctc_01JD0000000000000000000023","channel":"telegram","routine":"rtn_01JD0000000000000000000024","origin_thread":"thr_01JD0000000000000000000001"}"#;
        let frame: ClientFrame = serde_json::from_str(text).unwrap();
        let ClientFrame::Get(GetRequest { what: Wanted::ThreadsPage { query, hidden_hub, contact, channel, routine, origin_thread, bucket, .. }, .. }) = &frame else { panic!("{frame:?}") };
        assert_eq!(*bucket, ThreadPageBucket::Agent);
        assert_eq!(query.as_deref(), Some("Launch"));
        assert_eq!(*hidden_hub, Some(false));
        assert_eq!(contact.as_ref().map(ToString::to_string).as_deref(), Some("ctc_01JD0000000000000000000023"));
        assert_eq!(channel.as_deref(), Some("telegram"));
        assert_eq!(routine.as_ref().map(RoutineId::to_string).as_deref(), Some("rtn_01JD0000000000000000000024"));
        assert_eq!(origin_thread.as_ref().map(ToString::to_string).as_deref(), Some("thr_01JD0000000000000000000001"));
        assert_eq!(serde_json::to_string(&frame).unwrap(), text, "and back the same");
    }

    /// A page of the items in no outcome is asked for under a feature of its
    /// own, and the field rides the `get` only when set: a page without it
    /// is the same frame as before.
    #[test]
    fn a_page_of_items_says_no_outcome_only_when_asked() {
        assert!(CLIENT_FEATURES.contains(&ITEMS_PAGE_NO_OUTCOME_FEATURE));
        assert_eq!(ITEMS_PAGE_NO_OUTCOME_FEATURE, "items_page_no_outcome", "as the app's `frames.ts` says it");
        for (text, said) in [
            (r#"{"t":"get","req":1,"what":"items_page","project":"prj_01JD0000000000000000000002"}"#, false),
            (r#"{"t":"get","req":2,"what":"items_page","project":"prj_01JD0000000000000000000002","no_outcome":true,"limit":50}"#, true),
        ] {
            let frame: ClientFrame = serde_json::from_str(text).unwrap();
            let ClientFrame::Get(GetRequest { what: Wanted::ItemsPage { no_outcome, outcome, .. }, .. }) = &frame else { panic!("{frame:?}") };
            assert_eq!((*no_outcome, outcome.is_none()), (said, true));
            assert_eq!(serde_json::to_string(&frame).unwrap(), text, "and back the same");
        }
    }

    /// The counts of items in no outcome ride `caught_up` and a batch only
    /// when said: a frame without them is the same bytes as before, and an
    /// empty snapshot (no project has any) is still said.
    #[test]
    fn the_counts_of_items_in_no_outcome_are_left_out_unless_said() {
        assert_eq!(OTHER_ITEM_COUNTS_FEATURE, "other_item_counts", "as the app's `frames.ts` says it");
        assert_eq!(CLIENT_FEATURES.iter().filter(|f| **f == OTHER_ITEM_COUNTS_FEATURE).count(), 1);
        let plain = FeedFrame::CaughtUp(CaughtUp { rev: Revision(7), part: None, other_items: None });
        assert_eq!(serde_json::to_string(&plain).unwrap(), r#"{"t":"caught_up","rev":7}"#);
        let none = FeedFrame::CaughtUp(CaughtUp { rev: Revision(7), part: Some(Part::Core), other_items: Some(BTreeMap::new()) });
        assert_eq!(serde_json::to_string(&none).unwrap(), r#"{"t":"caught_up","rev":7,"part":"core","other_items":{}}"#);
        let batch = FeedFrame::Rows(Rows { from: Some(Revision(7)), to: Some(Revision(8)), ..Rows::default() });
        assert_eq!(serde_json::to_string(&batch).unwrap(), r#"{"t":"rows","from":7,"to":8,"changes":[]}"#);
        let project = ProjectId::parse("prj_01JD0000000000000000000002").unwrap();
        let batch = FeedFrame::Rows(Rows { from: Some(Revision(7)), to: Some(Revision(8)), other_items: Some(BTreeMap::from([(project, 0)])), ..Rows::default() });
        let text = serde_json::to_string(&batch).unwrap();
        assert_eq!(text, r#"{"t":"rows","from":7,"to":8,"changes":[],"other_items":{"prj_01JD0000000000000000000002":0}}"#);
        assert_eq!(serde_json::from_str::<FeedFrame>(&text).unwrap(), batch);
    }

    /// A thread's jobs are asked for by its id, under a feature of their own.
    #[test]
    fn a_threads_jobs_are_asked_for_by_its_id() {
        assert!(CLIENT_FEATURES.contains(&WORKING_SET_JOBS_FEATURE));
        assert_ne!(WORKING_SET_JOBS_FEATURE, WORKING_SET_FEATURE, "never the older feature overloaded");
        let text = r#"{"t":"get","req":5,"what":"thread_jobs","thread":"thr_01JD0000000000000000000001"}"#;
        let frame: ClientFrame = serde_json::from_str(text).unwrap();
        let ClientFrame::Get(GetRequest { what: Wanted::ThreadJobs { thread }, .. }) = &frame else { panic!("{frame:?}") };
        assert_eq!(thread.to_string(), "thr_01JD0000000000000000000001");
        assert_eq!(serde_json::to_string(&frame).unwrap(), text, "and back the same");
    }

    /// A pull request card's commands are offered under a feature of their
    /// own: welcomed to a client that says it, never to one that does not.
    #[test]
    fn a_pull_request_cards_commands_are_a_feature_of_their_own() {
        assert_eq!(INTEGRATION_PR_CARD_FEATURE, "integration_pr_card");
        assert_eq!(CLIENT_FEATURES.iter().filter(|said| **said == INTEGRATION_PR_CARD_FEATURE).count(), 1);
    }

    /// A Connect card's Not now is kept by a hub that says so, and is no part
    /// of the app with a stage of its own.
    #[test]
    fn a_hub_says_it_keeps_a_connect_cards_not_now() {
        assert_eq!(INTEGRATION_SUGGEST_DISMISS_FEATURE, "integration_suggest_dismiss", "as the app's `frames.ts` says it");
        assert_eq!(CLIENT_FEATURES.iter().filter(|said| **said == INTEGRATION_SUGGEST_DISMISS_FEATURE).count(), 1);
        assert!(crate::features::PRODUCT_FEATURES.iter().all(|f| f.id != INTEGRATION_SUGGEST_DISMISS_FEATURE));
    }

    /// A hub says it reads a browser's checklist on a machine named outright.
    #[test]
    fn a_hub_says_it_reads_a_browsers_checklist_on_a_named_machine() {
        assert!(CLIENT_FEATURES.contains(&EXTENSION_PAIR_NODE_FEATURE));
        assert_eq!(EXTENSION_PAIR_NODE_FEATURE, "extension_pair_node", "as the app's `frames.ts` says it");
    }

    /// A hub says it sends the member's own client back to the app's page.
    #[test]
    fn a_hub_says_it_sends_a_members_own_client_back_to_the_apps_page() {
        assert!(CLIENT_FEATURES.contains(&INTEGRATION_CONNECTED_REDIRECT_FEATURE));
        assert_eq!(INTEGRATION_CONNECTED_REDIRECT_FEATURE, "integration_connected_redirect", "as the app's `frames.ts` says it");
    }

    /// Watching deliverables is a feature of its own, and what neither side
    /// says is left out: a frame that names nothing says anything may have
    /// changed.
    #[test]
    fn a_watch_of_deliverables_and_what_changed_go_out_and_come_back_the_same() {
        assert_eq!(DELIVERABLES_WATCH_FEATURE, "deliverables_watch", "as the app's `frames.ts` says it");
        assert_eq!(CLIENT_FEATURES.iter().filter(|said| **said == DELIVERABLES_WATCH_FEATURE).count(), 1);
        let project: ProjectId = "prj_01JD0000000000000000000002".parse().unwrap();
        let deliverable: DeliverableId = "del_01JD0000000000000000000025".parse().unwrap();
        for (frame, text) in [
            (DeliverablesWatch { watch: true, project: Some(project.clone()) }, r#"{"t":"deliverables","watch":true,"project":"prj_01JD0000000000000000000002"}"#),
            (DeliverablesWatch { watch: true, project: None }, r#"{"t":"deliverables","watch":true}"#),
            (DeliverablesWatch::default(), r#"{"t":"deliverables","watch":false}"#),
        ] {
            let frame = ClientFrame::Deliverables(frame);
            assert_eq!(serde_json::to_string(&frame).unwrap(), text);
            assert_eq!(serde_json::from_str::<ClientFrame>(text).unwrap(), frame);
        }
        assert_eq!(serde_json::from_str::<ClientFrame>(r#"{"t":"deliverables"}"#).unwrap(), ClientFrame::Deliverables(DeliverablesWatch::default()), "one that does not say it watches does not");
        for (frame, text) in [
            (
                DeliverablesChanged { rev: Revision(7), project: Some(project), deliverables: vec![deliverable], pages: true },
                r#"{"t":"deliverables","rev":7,"project":"prj_01JD0000000000000000000002","deliverables":["del_01JD0000000000000000000025"],"pages":true}"#,
            ),
            (DeliverablesChanged { rev: Revision(8), project: None, deliverables: Vec::new(), pages: false }, r#"{"t":"deliverables","rev":8}"#),
        ] {
            let frame = FeedFrame::Deliverables(frame);
            assert_eq!(serde_json::to_string(&frame).unwrap(), text);
            assert_eq!(serde_json::from_str::<FeedFrame>(text).unwrap(), frame);
        }
    }

    /// How a line is paced for a slow link: said in a feature of its own, the
    /// hello's word left out unless set, and both read by a hub from before
    /// them as nothing said (an unknown frame, a field not read).
    #[test]
    fn a_slow_link_is_said_only_when_there_is_one() {
        assert_eq!(SLOW_LINK_TUNING_FEATURE, "slow_link_tuning", "as the app's `frames.ts` says it");
        assert_eq!(CLIENT_FEATURES.iter().filter(|said| **said == SLOW_LINK_TUNING_FEATURE).count(), 1);
        for low_bandwidth in [true, false] {
            let text = format!(r#"{{"t":"pace","low_bandwidth":{low_bandwidth}}}"#);
            assert_eq!(serde_json::from_str::<ClientFrame>(&text).unwrap(), ClientFrame::Pace(Pace { low_bandwidth, ..Pace::default() }));
            assert_eq!(serde_json::to_string(&ClientFrame::Pace(Pace { low_bandwidth, ..Pace::default() })).unwrap(), text, "no word of live screens unless said");
        }
        let plain = serde_json::to_string(&Hello::default()).unwrap();
        assert!(!plain.contains("low_bandwidth"), "{plain}");
        let from_before: Hello = serde_json::from_str(r#"{"token":"t"}"#).unwrap();
        assert!(!from_before.low_bandwidth);
        // A hello takes a field it does not know, as a hub from before `low_bandwidth` took that one.
        let later: Hello = serde_json::from_str(r#"{"token":"t","from_a_later_app":true}"#).unwrap();
        assert_eq!(later, from_before);
    }

    /// Live pictures are held back only from a line that asks for it: the
    /// fields are left out unless set, and a `pace` without them (an app from
    /// before them) asks for nothing.
    #[test]
    fn live_screens_are_held_back_only_when_asked() {
        assert_eq!(CUA_FRAME_DEFERRAL_FEATURE, "cua_frame_deferral", "as the app's `frames.ts` says it");
        for feature in [CUA_FRAME_DEFERRAL_FEATURE, SLOW_LINK_TUNING_FEATURE, crate::terminal::TERMINAL_CLIPBOARD_FEATURE] {
            assert_eq!(CLIENT_FEATURES.iter().filter(|said| **said == feature).count(), 1, "{feature}");
        }
        let ClientFrame::Pace(before) = serde_json::from_str(r#"{"t":"pace","low_bandwidth":true}"#).unwrap() else { panic!("a pace") };
        assert!(before.low_bandwidth && !before.defer_live_screens && before.live_screen_threads.is_empty() && before.live_screens_received.is_empty());
        let text = r#"{"t":"pace","low_bandwidth":true,"defer_live_screens":true,"live_screen_threads":["thr_01JD0000000000000000000001"]}"#;
        let threads = vec![ThreadId::parse("thr_01JD0000000000000000000001").unwrap()];
        let said = ClientFrame::Pace(Pace { low_bandwidth: true, defer_live_screens: true, live_screen_threads: threads, live_screens_received: Vec::new() });
        assert_eq!(serde_json::from_str::<ClientFrame>(text).unwrap(), said);
        assert_eq!(serde_json::to_string(&said).unwrap(), text);
    }

    /// What is said of a held picture is every word of it and none of its
    /// bytes; and it is the same words whichever picture they are of.
    #[test]
    fn a_held_live_screen_is_said_in_words_alone() {
        let mut frame = crate::cua::CuaPipFrameEvent {
            thread_id: thread(),
            seq: 3,
            timestamp_ms: 5,
            mime_type: "image/png".into(),
            width: 960,
            height: 600,
            data_base64: "A".repeat(crate::cua::PIP_MAX_BASE64),
            active_app: Some("Safari".into()),
            last_action_label: Some("Clicked Save".into()),
            cursor: None,
            target_kind: None,
        };
        let held = LiveScreenHeld::from(&frame);
        let text = serde_json::to_string(&FeedFrame::LiveScreenHeld(held.clone())).unwrap();
        assert!(text.len() < 250 && !text.contains("AAAA") && !text.contains("session_id"), "{text}");
        assert_eq!((held.active_app.as_deref(), held.last_action_label.as_deref(), held.seq), (Some("Safari"), Some("Clicked Save"), 3));
        (frame.seq, frame.timestamp_ms) = (4, 6);
        assert!(held.says_as(&LiveScreenHeld::from(&frame)));
        frame.last_action_label = Some("Typed".into());
        assert!(!held.says_as(&LiveScreenHeld::from(&frame)));

        // Words of any length are cut, between characters; an address is
        // whole or not said.
        frame.active_app = Some("é".repeat(10_000));
        let app = LiveScreenHeld::from(&frame).active_app.unwrap();
        assert!(app.len() <= LIVE_SCREEN_WORDS_MOST && app.len() > LIVE_SCREEN_WORDS_MOST - 4 && app.chars().all(|c| c == 'é'));
        let at = |url: String| LiveScreenHeld::of(thread(), None, 1, 1).saying(None, None, Some(&url)).url;
        let long = format!("https://example.com/{}", "a".repeat(LIVE_SCREEN_URL_MOST));
        assert_eq!(at(long[..LIVE_SCREEN_URL_MOST].to_owned()).map(|url| url.len()), Some(LIVE_SCREEN_URL_MOST));
        assert_eq!(at(long), None);

        // The picture a client has is known by its number and its time: a
        // desktop taken again numbers its pictures from 1 again.
        let words = LiveScreenHeld::from(&frame);
        let has = LiveScreenReceived { thread_id: thread(), session_id: None, seq: words.seq, timestamp_ms: words.timestamp_ms };
        assert!(has.is_of(&words));
        for other in [
            LiveScreenReceived { seq: words.seq + 1, ..has.clone() },
            LiveScreenReceived { timestamp_ms: words.timestamp_ms + 1, ..has.clone() },
            LiveScreenReceived { session_id: Some("ise_01JD0000000000000000000001".parse().unwrap()), ..has.clone() },
        ] {
            assert!(!other.is_of(&words), "{other:?}");
        }

        // One that is no more says nothing else.
        let ended = serde_json::to_value(FeedFrame::LiveScreenHeld(LiveScreenHeld::ended(thread(), None))).unwrap();
        assert_eq!(ended, serde_json::json!({ "t": "live_screen_held", "thread_id": thread(), "seq": 0, "timestamp_ms": 0, "ended": true }));
    }

    /// A hub says its approvals carry the rules they were given under.
    #[test]
    fn a_hub_says_its_views_approvals_say_their_rules() {
        assert!(CLIENT_FEATURES.contains(&PAGE_APPROVAL_POLICY_FEATURE));
        assert_eq!(PAGE_APPROVAL_POLICY_FEATURE, "sidebar_page_approval_policy", "as the app's `frames.ts` says it");
    }

    /// A page's scopes ride the `get` only when given, under a feature of
    /// their own: a hub that said `threads_page_filters` alone reads
    /// neither, so the client never sends them to it.
    #[test]
    fn a_page_of_threads_carries_its_scopes_only_when_given() {
        use ThreadPageSearchKind as ThreadSearchKind;
        assert!(CLIENT_FEATURES.contains(&THREADS_PAGE_SCOPES_FEATURE));
        assert_ne!(THREADS_PAGE_SCOPES_FEATURE, THREADS_PAGE_FILTERS_FEATURE, "never the older feature overloaded");
        let text = r#"{"t":"get","req":3,"what":"threads_page","project":"prj_01JD0000000000000000000002","bucket":"agent","outcome":"out_01JD0000000000000000000021","hidden_hub":true}"#;
        let frame: ClientFrame = serde_json::from_str(text).unwrap();
        let ClientFrame::Get(GetRequest { what: Wanted::ThreadsPage { outcome, search_kind, hidden_hub, .. }, .. }) = &frame else { panic!("{frame:?}") };
        assert_eq!(outcome.as_ref().map(ToString::to_string).as_deref(), Some("out_01JD0000000000000000000021"));
        assert_eq!((*search_kind, *hidden_hub), (None, Some(true)));
        assert_eq!(serde_json::to_string(&frame).unwrap(), text, "and back the same");
        for (word, kind) in [("discussions", ThreadSearchKind::Discussions), ("threads", ThreadSearchKind::Threads)] {
            let text = format!(r#"{{"t":"get","req":4,"what":"threads_page","bucket":"settled","query":"plan","search_kind":"{word}"}}"#);
            let frame: ClientFrame = serde_json::from_str(&text).unwrap();
            let ClientFrame::Get(GetRequest { what: Wanted::ThreadsPage { search_kind, outcome, .. }, .. }) = &frame else { panic!("{frame:?}") };
            assert_eq!((*search_kind, outcome.is_none()), (Some(kind), true));
            assert_eq!(serde_json::to_string(&frame).unwrap(), text);
        }
        // A kind from a newer client reads as unknown: answered `failed`, never a protocol error.
        let get: ClientFrame = serde_json::from_str(r#"{"t":"get","req":5,"what":"threads_page","search_kind":"people"}"#).unwrap();
        let ClientFrame::Get(GetRequest { what: Wanted::ThreadsPage { search_kind, .. }, .. }) = get else { panic!("{get:?}") };
        assert_eq!(search_kind, Some(ThreadPageSearchKind::Unknown));
        assert_eq!(ThreadPageSearchKind::Unknown.known(), None);
        assert_eq!(ThreadPageSearchKind::Threads.known(), Some(crate::reads::ThreadSearchKind::Threads));
    }

    fn frames_dir() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../client/sync/frames")
    }

    /// The file's text: the frame as this side writes it.
    fn written(name: &str, example: serde_json::Value) -> (String, &'static str) {
        if name.ends_with("-slim") {
            // Rows cut to what a list draws are written from the full ones.
            let frame: FeedFrame = serde_json::from_value(example).unwrap_or_else(|e| panic!("{name}: {e}"));
            let FeedFrame::Rows(rows) = &frame else { panic!("{name} is not rows") };
            let changes: Vec<String> = rows
                .changes
                .iter()
                .map(|change| match change {
                    Change::Put { row: crate::AnyRow::Thread(thread) } => {
                        format!(r#"{{"change":"put","row":{{"kind":"thread","row":{}}}}}"#, slim_thread(thread))
                    }
                    other => serde_json::to_string(other).unwrap(),
                })
                .collect();
            let reset = serde_json::to_string(&rows.reset).unwrap();
            return (format!(r#"{{"t":"rows","reset":{reset},"changes":[{}],"slim":true}}"#, changes.join(",")), hub_tag(&frame));
        }
        if name.starts_with("client-") {
            let frame: ClientFrame = serde_json::from_value(example).unwrap_or_else(|e| panic!("{name}: {e}"));
            (serde_json::to_string(&frame).unwrap(), client_tag(&frame))
        } else {
            let frame: FeedFrame = serde_json::from_value(example).unwrap_or_else(|e| panic!("{name}: {e}"));
            (serde_json::to_string(&frame).unwrap(), hub_tag(&frame))
        }
    }

    /// Writes the files with `PILL_WRITE_FRAMES=1`; otherwise checks them.
    #[test]
    fn the_frame_files_hold_every_frame_as_this_side_writes_it() {
        let dir = frames_dir();
        let write = std::env::var("PILL_WRITE_FRAMES").is_ok_and(|v| v == "1");
        if write {
            std::fs::create_dir_all(&dir).unwrap();
        }
        let mut client_seen = std::collections::BTreeSet::new();
        let mut hub_seen = std::collections::BTreeSet::new();
        let mut names = std::collections::BTreeSet::new();
        for (name, example) in examples() {
            let given = example.clone();
            let (text, tag) = written(name, example);
            assert_ne!(tag, "unknown", "{name} is not a frame this side knows");
            // Every field of the example is a field of the frame: nothing
            // was dropped on the way in.
            let back: serde_json::Value = serde_json::from_str(&text).unwrap();
            assert_eq!(back, given, "{name} did not come back as it was given:\n{back}\n{given}");
            if name.starts_with("client-") {
                client_seen.insert(tag);
            } else {
                hub_seen.insert(tag);
            }
            names.insert(format!("{name}.json"));
            let path = dir.join(format!("{name}.json"));
            let line = format!("{text}\n");
            if write {
                std::fs::write(&path, &line).unwrap();
            } else {
                let on_disk = std::fs::read_to_string(&path)
                    .unwrap_or_else(|e| panic!("{}: {e}; write the files with PILL_WRITE_FRAMES=1", path.display()));
                assert_eq!(on_disk, line, "{} is not what this side writes", path.display());
            }
        }
        assert_eq!(client_seen.into_iter().collect::<Vec<_>>(), { let mut t = CLIENT_TAGS.to_vec(); t.sort(); t });
        assert_eq!(hub_seen.into_iter().collect::<Vec<_>>(), { let mut t = HUB_TAGS.to_vec(); t.sort(); t });
        // No file in the folder that this side does not write.
        for entry in std::fs::read_dir(&dir).unwrap() {
            let name = entry.unwrap().file_name().to_string_lossy().into_owned();
            if name.ends_with(".json") {
                assert!(names.contains(&name), "{name} is in the folder and is no frame of this side's");
            }
        }
        // Every file reads, and is written back the same.
        for name in &names {
            let text = std::fs::read_to_string(dir.join(name)).unwrap();
            let again = if name.ends_with("-slim.json") {
                written(name.trim_end_matches(".json"), serde_json::from_str(text.trim_end()).unwrap()).0
            } else if name.starts_with("client-") {
                serde_json::to_string(&serde_json::from_str::<ClientFrame>(text.trim_end()).unwrap()).unwrap()
            } else {
                serde_json::to_string(&serde_json::from_str::<FeedFrame>(text.trim_end()).unwrap()).unwrap()
            };
            assert_eq!(again, text.trim_end(), "{name} is not written back the same");
        }
    }

    #[test]
    fn a_binary_message_carries_its_json_then_its_bytes_and_nothing_else_reads_as_one() {
        let json = br#"{"t":"cmd","id":"c1","name":"attachment.upload","args":{"upload_id":"ul_1","offset":0,"done":false}}"#;
        let raw: Vec<u8> = (0..=255u8).cycle().take(70_000).collect();
        let message = binary_message(json, &raw);
        assert_eq!(&message[..2], &[FEED_VERSION, FLAG_BINARY]);
        assert_eq!(message.len(), BINARY_HEADER_LEN + json.len() + raw.len(), "no base64: the bytes as they are");
        let parts = split_binary(&message).unwrap();
        assert_eq!((parts.deflated, parts.json, parts.raw), (false, &json[..], Some(&raw[..])));
        // Empty bytes are bytes too (the last piece of an upload may hold none).
        assert_eq!(split_binary(&binary_message(b"{}", &[])).unwrap().raw, Some(&[][..]));
        // A JSON length past the end, or a header cut short, is refused.
        let mut long = message.clone();
        long[2..6].copy_from_slice(&u32::MAX.to_be_bytes());
        assert_eq!(split_binary(&long), Err(HeaderError::BinaryLength));
        assert_eq!(split_binary(&[FEED_VERSION, FLAG_BINARY, 0, 0]), Err(HeaderError::BinaryLength));
        // A reader that knows only the old flags refuses a binary message (as a hub or client from before it would).
        assert_eq!(split(&message), Err(HeaderError::Flags(FLAG_BINARY)));
        // Binary and deflated together is no message.
        assert_eq!(split_binary(&[FEED_VERSION, FLAG_BINARY | FLAG_DEFLATE, 0, 0, 0, 0]), Err(HeaderError::Flags(FLAG_BINARY | FLAG_DEFLATE)));
        // A plain message reads as before, with no bytes.
        let plain = [&header(false)[..], &json[..]].concat();
        assert_eq!(split_binary(&plain).unwrap(), Parts { deflated: false, json: &json[..], raw: None });
        assert!(CLIENT_FEATURES.contains(&BINARY_BYTES_FEATURE));
        assert!(CLIENT_FEATURES.contains(&BINARY_FILES_FEATURE));
        assert!(CLIENT_FEATURES.contains(&PROJECT_PROPOSE_TEAM_FEATURE));
        assert!(CLIENT_FEATURES.contains(&REMOTE_COMMANDS_THREADS_FEATURE));
        assert!(CLIENT_FEATURES.contains(&ROLE_PICK_WHOLE_FEATURE));
        assert_eq!(format!("{:?}", RawBytes(raw)), "RawBytes(70000 bytes)", "never printed whole");
    }
}
