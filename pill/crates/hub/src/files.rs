//! Files on a place, for clients and for agents: a folder listed a page at
//! a time and a file read a piece at a time, by the node of that place
//! (`pill-files`). The hub copies nothing: it sends the order and hands
//! back the node's answer.
//!
//! What may be read: a member's own client reads anything on his own
//! machines (`unrestricted`: they are all his), on the machine he names, a
//! thread runs on, or a place's. His agents read the same way, on any
//! connected node or on the hub's own machine (`node: "hub"`), with
//! `files.list_on_node` and `files.read_from_node`: any path, at once, no
//! ask. A contact's conversation reads none of it; a file it sends is held
//! to its own folder ([`Files::thread_file`]).

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use pill_proto::client::{NodeHarnessSignIn, NodeHarnessUpdate, Wanted, HARNESS_SIGN_IN_OFFLINE, HARNESS_SIGN_IN_UNSUPPORTED, HARNESS_UPDATES_OFFLINE, HARNESS_UPDATES_UNSUPPORTED};
use pill_proto::ask::HOST_FILE_PART;
use pill_proto::node_files::HostRead;
use pill_proto::wire::{Carries, HarnessSignInAction, HarnessSignInOrder, HarnessUpdatesAction, HarnessUpdatesOrder, HARNESS_SIGN_IN_ERROR, HARNESS_UPDATE_ERROR};
use pill_proto::wire::{ChangesFrame, ChangesScope, ConnectionCheckFrame, ConnectionCheckOrder, FindFiles, ForgeFrame, ForgeOrder, HubFrame, ListFolder, ListVolumes, NodeFrame, ReadChanges, ReadFile, ReadRewind, RecentFiles, RevealFile, RewindFrame, RewindOrder};
use pill_proto::{Actor, IntegrationProfileId, Item, NodeFindArgs, NodeId, NodeListArgs, NodeReadArgs, NodeRecentArgs, NodeRevealArgs, NodeVolumesArgs, Place, Project, ProjectId, Thread, ThreadId, ThreadState};
use pill_record::{plainly, SqliteStore};
use serde_json::{json, Value};
use pill_sync::Read;
use tokio::sync::oneshot;

use crate::integrations::used_places::{Noting, Used, UsedPlaces};
use crate::integrations::{Errand, LeftAlert, Planned};
use crate::keys::Keys;
use crate::outbox::{Outbox, Speaks};
use crate::record::Record;
use crate::registry::Machines;

/// The harnesses whose own account a member signs in on his machines from
/// the app ([`Files::harness_sign_in`]): those that keep a sign-in of their
/// own on a node that no hub account stands for.
pub(crate) const SIGNS_IN_ON_NODES: &[&str] = &["muse"];
/// What a sign-in or sign-out on a machine is told while the hub holds the
/// harness's account.
pub const HUB_HOLDS_MUSE: &str = "Muse is signed in at the hub. Manage it from the Account section above.";

/// Whether the hub holds an account of `harness` (an id) among `accounts`:
/// one of its provider, not leased, that names a credential, whatever its
/// state. One that needs signing in again still counts: its turns are
/// refused until it is ([`crate::grants::Grants::for_turn`]), so a sign-in
/// made on a machine meanwhile would never be used.
pub fn hub_holds_sign_in(harness: &str, accounts: &[pill_proto::Account]) -> bool {
    let Some(provider) = pill_proto::api::harness_kind(harness).account else { return false };
    pill_proto::api::sign_in_of(accounts, provider).is_some_and(|a| !a.leased && !a.credential.trim().is_empty())
}

/// Why a fill ([`Files::vault_card_fill`], [`Files::vault_login_fill`]) has
/// no answer: whether its value may have reached the machine is all that
/// says if it counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FillUnanswered {
    /// It was never queued for the machine: its value never left the hub.
    NotSent(NotSent),
    /// It was, and no answer came in time, or none ever will: it may have
    /// been filled all the same.
    NoAnswer(&'static str),
}

/// Why a fill was not sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotSent {
    /// The machine has no connection that takes it.
    Away,
    /// The node on its present connection does not fill that kind of secret.
    CannotFill,
    /// It names a frame, which that node would pass over.
    CannotNameFrame,
}

/// How a wait for a node's answer ended without one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AskEnded {
    /// The order was never queued for it.
    NotSent,
    /// Nor was it, for a wipe of what it reads or writes there began since it
    /// was let go ([`Files::may_go`]): it is looked at again.
    HeldBack,
    WentAway,
    NoAnswer,
}

impl AskEnded {
    fn said(self) -> &'static str {
        match self {
            AskEnded::NotSent | AskEnded::HeldBack | AskEnded::WentAway => MACHINE_WENT_AWAY,
            AskEnded::NoAnswer => MACHINE_DID_NOT_ANSWER,
        }
    }
}

/// What an order was let go on ([`Files::may_go`]): each profile it reads or
/// writes on its node, none of them being wiped or still to be, and how many
/// turns to wipe had been taken by then.
struct PastWipes<'a> {
    of: &'a [(ProfileOnNode, Planned)],
    turns: u64,
}

/// A removed profile not wiped off its node yet ([`Files::mark_unwiped`]).
struct Unwiped {
    removal: u64,
    /// Who is told of what its node says it could not delete, where another's
    /// first use has it wiped: none where nobody is.
    alert: Option<LeftAlert>,
}

/// Whether the record says an order may go ([`Files::may_go`]).
enum MayGo {
    /// `tested`: a profile it is for was tested before.
    Goes { tested: bool },
    /// What it was planned for is gone: why, in words.
    Gone(&'static str),
    /// One gone by now used that place, and it was not wiped since.
    Owed(Used),
}

/// Whether what a machine starts by itself, an MCP server or a trigger, may be
/// started under a profile's slug there ([`Files::starts`]).
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Starts {
    /// Nothing of another's is there, and the place is noted as used.
    Clean,
    /// What another left there is to be wiped first, or is being: whose, where
    /// that is not known to be to do yet.
    Owed(Option<Used>),
    /// It was removed, or is kept elsewhere by now.
    Gone,
}

/// What a machine starts by itself, no order of the hub's ([`Files::starts`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StartedThere {
    /// An integration's MCP server.
    McpServer,
    /// An integration's trigger.
    Trigger(pill_proto::TriggerRunKind),
}

impl StartedThere {
    /// Whether it only looks, and leaves no sign-in there: a poll of an
    /// integration's own program, one call that reads. A poll of its MCP
    /// server's tool starts that server, which may sign in, and so may a program
    /// that goes on running for its stream.
    fn looks(self) -> bool {
        matches!(self, StartedThere::Trigger(pill_proto::TriggerRunKind::Poll))
    }
}

/// A profile's slug on a machine and that profile, or none for its
/// connection's own use.
pub(crate) type Starting = (ProfileOnNode, Option<IntegrationProfileId>);

/// How an integration order ended without an answer.
enum Unanswered {
    /// It was never queued, and is given back to be looked at again
    /// ([`AskEnded::HeldBack`]).
    HeldBack(Box<pill_proto::integrations_exec::IntegrationOp>),
    Failed(IntegrationCallError),
}

impl From<IntegrationCallError> for Unanswered {
    fn from(err: IntegrationCallError) -> Unanswered {
        Unanswered::Failed(err)
    }
}

/// The most files staged on a node away it is told to remove once it is back
/// ([`Files::discard_staged`]): any past it go once they waited too long.
const STAGED_OWED_MOST: usize = 1024;

/// How long a node has to answer before the client is told it did not.
const ANSWER: Duration = Duration::from_secs(20);
/// How long a password manager's pull or write-back on a node is waited on
/// (VS-1): a manager's CLI may take a while to list a large vault; longer
/// than the node's own bound on it (180 s), so the node answers first.
const VAULT_SYNC_ANSWER: Duration = Duration::from_secs(210);
/// How long a node has to rewind a thread: its turn stopped and drained,
/// a safety snapshot taken and the files put back (or rolled back).
const REWIND_ANSWER: Duration = Duration::from_secs(120);
/// How long a node has to stop a thread's turn for a rewind of its
/// conversation alone: past it, the conversation is rewound without it.
pub const CHAT_ONLY_REWIND_ANSWER: Duration = Duration::from_secs(6);
/// How long a node has to say how a harness's CLI stands, or to call off
/// its update ([`Files::harness_updates`]).
const UPDATES_STATUS_ANSWER: Duration = Duration::from_secs(30);
/// How long a node has to look upstream for a harness's newest release:
/// a package manager's own lookup (Homebrew, npm) can take a while.
const UPDATES_CHECK_ANSWER: Duration = Duration::from_secs(60);
/// How long a node has to answer an update: its check first, then a few
/// seconds of the update itself. One that takes longer (it waits for the
/// harness's chats to end, or downloads) is answered `updating` and goes
/// on; the node tells what it carries once it ends.
const UPDATES_APPLY_ANSWER: Duration = Duration::from_secs(90);
/// The first piece of a whole file read for a send: enough to learn its
/// size, and its type from its first bytes.
const FIRST_PIECE: u64 = 64 << 10;
/// Why a file a thread in a cloud sandbox names is not read: its sandbox's
/// link is not connected now ([`Files::thread_file`]).
pub const SANDBOX_AWAY: &str = "the thread's sandbox is away";
/// Why a file in a thread's cloud sandbox is not shown in a file manager
/// (`files.reveal`): a sandbox has no desktop.
pub const SANDBOX_NOT_SHOWN: &str = "this file is in the thread's cloud sandbox, which has no file manager to show it in";

/// What a machine that went away mid-read is said to have done
/// ([`Files::ask`]); one that never answered in time; none at all to read
/// on; one away (`"<its name> is away"`). Kept here, beside what says them,
/// so [`FileError::machine_away`] reads them as said.
pub const MACHINE_WENT_AWAY: &str = "the machine went away";
pub const MACHINE_DID_NOT_ANSWER: &str = "the machine did not answer";
pub const NO_MACHINE_CONNECTED: &str = "no machine is connected";
const IS_AWAY: &str = " is away";

/// Whether `why` says, alone or within more, that a machine left an order
/// unanswered ([`Files::ask`]).
pub(crate) fn says_unanswered(why: &str) -> bool {
    why.contains(MACHINE_WENT_AWAY) || why.contains(MACHINE_DID_NOT_ANSWER)
}

/// Whether a failed read of a thread's file may be answered from the
/// picture its reply named, kept once its turn ended
/// ([`Files::kept_reply_image`]): its machine or sandbox away, or the file
/// gone. Never a read refused for where the file is or who asks (outside
/// the thread's folder, denied, not allowed).
pub(crate) fn fallback_eligible_error(why: &str) -> bool {
    let lower = why.to_ascii_lowercase();
    if ["outside", "denied", "not allowed", "permission"].iter().any(|refused| lower.contains(refused)) {
        return false;
    }
    why == SANDBOX_AWAY
        || why == MACHINE_WENT_AWAY
        || why == MACHINE_DID_NOT_ANSWER
        || why == NO_MACHINE_CONNECTED
        || why.ends_with(IS_AWAY)
        || ["offline", "not connected", "unreachable", "timed out", "no such file", "not found", "enoent", "does not exist", "is on none of the connected machines", "os error 2"]
            .iter()
            .any(|gone| lower.contains(gone))
}

/// Whether a fill may go to a node that `fills` its kind of secret or not,
/// and reads what `speaks` says; `framed`: it names a frame.
fn takes_fill(fills: bool, framed: bool, speaks: Speaks) -> Result<(), NotSent> {
    if !fills {
        return Err(NotSent::CannotFill);
    }
    if framed && !speaks.fill_frame_host {
        return Err(NotSent::CannotNameFrame);
    }
    Ok(())
}

/// "`name` is away": a machine or a place named, not connected.
fn away(name: &str) -> String {
    format!("{name}{IS_AWAY}")
}

/// What a machine from before `input_files` is said to be, before a file is
/// read for it.
pub(crate) fn input_files_refused(name: &str) -> String {
    format!("{name} runs a pill.dev from before integration input files: update pill.dev on that machine, then retry")
}

/// What a run asked for more output than its machine, one from before
/// large outputs, gives back is told: before anything is sent there.
pub(crate) fn large_output_refused(name: &str) -> String {
    format!("{name} runs a pill.dev from before large integration output files (over 8 MiB): update pill.dev on that machine, then retry")
}

/// How a file too large to read is said ([`Files::thread_file`]), from its
/// first piece or as it grew while read.
fn over_most(size: u64, most: u64) -> String {
    format!("the file is {}{OVER_THE}{} it may be", crate::attachments::size_words(size), crate::attachments::size_words(most))
}
fn grew_past(most: u64) -> String {
    format!("the file{GREW_PAST}{} it may be while it was read", crate::attachments::size_words(most))
}
const OVER_THE: &str = ", over the ";
const GREW_PAST: &str = " grew past the ";
/// Each later piece: the most a node gives at once.
const WHOLE_PIECE: u64 = 1 << 20;
/// How long each machine has to answer when a file a thread names is
/// looked for on all of them ([`Files::first_with`]).
const ASK_ALL: Duration = Duration::from_secs(8);
// Every wait for a node's bulk answer (a file's piece, a folder's page,
// volumes, matches, recent files, changes) is within how long the node
// keeps such a frame ([`pill_proto::wire::BULK_TTL`]): one raised past it
// would leave the hub waiting for frames a node already let go.
const _: () = assert!(ANSWER.as_nanos() <= pill_proto::wire::BULK_TTL.as_nanos(), "ANSWER must not outlast BULK_TTL");
const _: () = assert!(ASK_ALL.as_nanos() <= pill_proto::wire::BULK_TTL.as_nanos(), "ASK_ALL must not outlast BULK_TTL");
/// How long the machine that answered a file's first piece, found by
/// asking several, keeps its later pieces ([`Winners`]), and for how many
/// files at most.
const WINNER_KEPT: Duration = Duration::from_secs(120);
const WINNERS_MOST: usize = 256;
/// How many thread look-ups of a member's reads ([`LookedCache`]) are kept
/// at most, and for how long: an Ask's images, all of one thread, look the
/// same thread up once, not once each.
const LOOKED_CACHE_CAP: usize = 256;
const LOOKED_CACHE_TTL: Duration = Duration::from_secs(15);

/// An order waiting for its answer ([`Files::ask_within`]).
struct Waiter {
    /// The connection it went on: the node's process that took it is the one
    /// on the other end ([`Files::node_restarted`]).
    sent_on: u64,
    /// Whether it is let go as that connection ends
    /// ([`Files::ask_on_connection`]), or waits on through a reconnect.
    bound: bool,
    /// Sent again should its node be back before it is answered
    /// ([`Files::resend_unanswered`]).
    again: Option<Again>,
    /// Where its answer goes.
    to: oneshot::Sender<NodeFrame>,
}

/// An order that may be sent again under its id: a handoff's alone.
struct Again {
    /// As it was sent.
    text: String,
    /// Whether it changes nothing on its node, and so may be done twice.
    only_reads: bool,
}

impl Again {
    /// What is kept of `order`, sent as `text`, to send it again.
    fn of(order: &HubFrame, text: &str) -> Option<Again> {
        let only_reads = match order {
            HubFrame::GitBundleCheckBase(_) | HubFrame::GitCheckpointBranches(_) => true,
            HubFrame::GitBundleReadPiece(piece) => !piece.release,
            HubFrame::GitBundleExport(_) | HubFrame::GitBundleStagePiece(_) | HubFrame::GitBundleApply(_) => false,
            _ => return None,
        };
        Some(Again { text: text.to_owned(), only_reads })
    }
}

pub struct Files {
    outbox: Outbox,
    keys: Arc<Keys>,
    /// Standalone terminals on the machines and sandboxes connected
    /// ([`crate::terminals`]): told each node's welcome and end here.
    terminals: crate::terminals::Terminals,
    /// This instance's own part of every order's id ([`order_nonce`]): an
    /// answer a node held across a hub restart is never taken as a newer
    /// order's of the same count.
    nonce: String,
    next: AtomicU64,
    /// Orders waiting for their answers, by the node asked and the order's
    /// id: only the node an order went to can answer it. One bound to the
    /// connection it went on ([`Files::ask_on_connection`]) is let go once
    /// that ends ([`Files::connection_ended`]); any other waits on through
    /// a reconnect, its node holding its answer for the newer connection,
    /// until the node is back as another process ([`Files::node_restarted`]).
    waiting: Mutex<HashMap<(NodeId, String), Waiter>>,
    /// Each profile being wiped off a node now, by the node, its integration
    /// and its slug ([`Files::wipe_turn`]): it ends as its turn is dropped.
    ///
    /// Held as an order of a profile's is queued ([`Files::still_past`]), so
    /// always taken first: then `unwiped`, then the outbox's own, never the
    /// other way round, and none across an await.
    wiping: Mutex<HashMap<ProfileOnNode, tokio::sync::watch::Receiver<()>>>,
    /// How many such turns were ever taken, of any profile: counted, and
    /// compared, with `wiping` held.
    wipe_turns: AtomicU64,
    /// Tests only: each task of wipes holds a receiver of it until it is over
    /// ([`Files::spawn_wipes`]).
    #[cfg(test)]
    wipe_tasks: tokio::sync::watch::Sender<()>,
    /// Tests only: every wait begun for a wipe's turn to be over, by that turn's
    /// own channel ([`Files::wiped`]).
    #[cfg(test)]
    wipe_waits: tokio::sync::watch::Sender<Vec<tokio::sync::watch::Receiver<()>>>,
    /// Tests only: how long is waited before each time a wipe is tried again,
    /// where a test sets it (`WIPE_BACKOFF` otherwise).
    #[cfg(test)]
    pub(crate) wipe_backoff: std::sync::OnceLock<[Duration; 2]>,
    /// Each removed profile whose folder and secrets its node has not said are
    /// gone, by which removal it was: a node addresses both by the slug, so a
    /// profile added since under it is kept from them until they are
    /// ([`Files::ensure_profile_clean`]). Kept while the node is away, for
    /// they are still on it, and found again as the hub starts
    /// ([`Files::settle_used`]).
    unwiped: Mutex<HashMap<ProfileOnNode, Unwiped>>,
    /// Where each profile, and each connection's own use, may have left
    /// something, kept across a restart.
    used: UsedPlaces,
    /// How often each profile was signed in anew, since the hub started
    /// ([`Files::signed_in_anew`]).
    signed_in: Mutex<HashMap<IntegrationProfileId, u64>>,
    /// The last removal's number.
    removals: AtomicU64,
    /// Jobs run on nodes, and what they print (`crate::jobs`).
    jobs: std::sync::OnceLock<Arc<crate::jobs::Jobs>>,
    /// The way in: where the hub keeps files, and whose a thread's are
    /// ([`Files::kept_piece`]).
    way: std::sync::OnceLock<std::sync::Weak<crate::way_in::WayIn>>,
    /// This hub's own data as a thread's read is held to it
    /// ([`HubDataWalls`]), resolved once the way in keeps files
    /// ([`Files::own_hub_data_walls`]): no folder looked up again per path
    /// or listing entry.
    hub_data_walls: std::sync::OnceLock<HubDataWalls>,
    /// Threads in cloud sandboxes of their own, and helpers run over their
    /// links: a file such a thread names is read on its sandbox's link
    /// ([`Files::sandbox_of`]), never on a machine of the owner's in its
    /// stead. Unset where the hub makes none (a unit test's files).
    sandbox_links: crate::sandbox_links::HeldLinks,
    /// Tests' cloud sandboxes by thread, read before the links' own
    /// ([`Files::sandbox_of`]).
    #[cfg(test)]
    sandbox_stub: Mutex<HashMap<ThreadId, crate::sandbox_links::ThreadSandboxLink>>,
    /// The machine each file of a thread with no machine of its own was
    /// read from, so its later pieces come from there too ([`Winners`]).
    winners: Mutex<Winners>,
    /// The thread, place and project a member's read of a thread's file
    /// last looked up, kept a short while ([`LookedCache`]).
    looked: Mutex<LookedCache>,
    /// Which nodes said they answer the volumes, Quick Go-To and recent
    /// files ([`pill_proto::wire::FILES_V2_FEATURE`]), as each last said.
    files_v2: Mutex<HashMap<NodeId, bool>>,
    /// The member's approvals of an agent's use of a machine's files asked
    /// and not yet used ([`Files::confirm_host_file_access`]), by what was
    /// asked: the ask, and when it was raised. A call that stopped waiting
    /// leaves its ask open, and the same call made again waits on that one.
    host_asks: Mutex<HashMap<String, (pill_proto::AskId, Instant)>>,
    /// Held while one of those asks is looked for and raised.
    host_raising: tokio::sync::Mutex<()>,
    /// How long such a call waits for its answer, in milliseconds
    /// ([`HOST_ASK_WAIT`]).
    host_ask_wait_ms: std::sync::atomic::AtomicU64,
    /// Whose each node is ([`ManagedMark`]), noted before its line is
    /// routable: a machine of the workspace's (or a sandbox's link), or an
    /// Agent-Managed server (`Node::agent_managed`). A server is never asked
    /// for a file another machine may hold, never found by a name, and read
    /// by its id only by the member or a thread of its project
    /// ([`Files::managed_read_ok`]). A node with no mark is not known to be
    /// a machine: connected, it is kept apart as a server is, and read by
    /// the member and the hub alone.
    managed: Mutex<HashMap<NodeId, ManagedMark>>,
    /// Which nodes said they sign a harness's own account in from here
    /// ([`pill_proto::wire::HARNESS_SIGN_IN_FEATURE`]), as each last said.
    harness_sign_in: Mutex<HashMap<NodeId, bool>>,
    /// Whether each node said it checks and updates a harness's CLI from
    /// here ([`pill_proto::wire::HARNESS_UPDATES_FEATURE`]), and whether it
    /// runs in a cloud sandbox, as each last said.
    harness_updates: Mutex<HashMap<NodeId, UpdatesSaid>>,
    /// What each node last said it carries (its hello, then each
    /// `Carries`): the harnesses installed there and their versions. The
    /// record's node rows do not keep them; `harness.versions` reads them
    /// from here, the last word of a node away included.
    carries: Mutex<HashMap<NodeId, Carries>>,
    /// Which nodes said they show a path in their desktop's file manager
    /// ([`pill_proto::wire::FILES_REVEAL_FEATURE`]), as each last said.
    files_reveal: Mutex<HashMap<NodeId, bool>>,
    /// Which nodes said they catch a sign-in's return on their loopback
    /// ([`pill_proto::wire::OAUTH_CAPTURE_FEATURE`]), as each last said;
    /// never a cloud sandbox's link.
    oauth_capture: Mutex<HashMap<NodeId, bool>>,
    /// Whether each node hands a sign-in's return to the program that waits
    /// for it there ([`pill_proto::wire::OAUTH_CALLBACK_DELIVER_FEATURE`]),
    /// a cloud sandbox's included; and whether it says what came of it
    /// ([`pill_proto::wire::OAUTH_CALLBACK_ACK_FEATURE`]).
    oauth_deliver: Mutex<HashMap<NodeId, (bool, bool)>>,
    /// Which nodes said they run integrations they keep for threads
    /// elsewhere ([`pill_proto::integrations_exec::INTEGRATION_EXEC_FEATURE`]),
    /// as each last said.
    integration_exec: Mutex<HashMap<NodeId, bool>>,
    /// How each node said, at its last welcome, that it holds a call from
    /// elsewhere: one word, so a read while it is welcomed again never mixes
    /// the old with the new.
    integration_calls_held: Mutex<HashMap<NodeId, pill_proto::integrations_exec::CallsHeld>>,
    /// Which nodes said they run a call from elsewhere's declared helper
    /// programs
    /// ([`pill_proto::integrations_exec::INTEGRATION_EXEC_HELPERS_FEATURE`]).
    integration_exec_helpers: Mutex<HashMap<NodeId, bool>>,
    /// Which nodes said they have Pill's own `pill-printenv` beside them
    /// ([`pill_proto::integrations_exec::INTEGRATION_SECRET_ENV_HELPER_FEATURE`]).
    integration_secret_env_helper: Mutex<HashMap<NodeId, bool>>,
    /// Which nodes said they let a call from elsewhere reach the address
    /// ranges its manifest names
    /// ([`pill_proto::integrations_exec::INTEGRATION_EGRESS_CIDRS_FEATURE`]).
    integration_egress_cidrs: Mutex<HashMap<NodeId, bool>>,
    /// Whether each said it tunnels a call from elsewhere to its declared
    /// ports ([`pill_proto::integrations_exec::INTEGRATION_EGRESS_PORTS_FEATURE`]).
    integration_egress_ports: Mutex<HashMap<NodeId, bool>>,
    /// Whether each said, in macOS's Seatbelt, that it lets a call from
    /// elsewhere connect to its declared local sockets
    /// ([`pill_proto::integrations_exec::INTEGRATION_UNIX_SOCKETS_FEATURE`]).
    integration_unix_sockets: Mutex<HashMap<NodeId, bool>>,
    /// The tier each node said it holds a call from elsewhere's network in
    /// ([`pill_proto::integrations_exec::INTEGRATION_EGRESS_TIER_FEATURES`]):
    /// shown, never routed on ([`Files::calls_held`] is).
    integration_confinement_tier: Mutex<HashMap<NodeId, &'static str>>,
    /// Which nodes said they run a profile's seed files, folders, file
    /// secrets and bound arguments, a probe's cleanup and site check, an
    /// install and a profile's kept secrets
    /// ([`pill_proto::integrations_exec::INTEGRATION_PROFILES_V2_FEATURE`]).
    integration_profiles_v2: Mutex<HashMap<NodeId, bool>>,
    /// Which machines said they take the hub's skills and read their own
    /// skill folders ([`pill_proto::wire::HUB_SKILLS_FEATURE`]), as each
    /// last said; never a cloud sandbox's link.
    hub_skills: Mutex<HashMap<NodeId, bool>>,
    /// Which machines said they answer a read of their telemetry
    /// ([`pill_proto::wire::MACHINE_TELEMETRY_FEATURE`]), as each last
    /// said; never a cloud sandbox's link.
    machine_telemetry: Mutex<HashMap<NodeId, bool>>,
    /// Whether each node said it takes branch handoffs
    /// ([`pill_proto::wire::GIT_HANDOFF_FEATURE`]).
    git_handoff: Mutex<HashMap<NodeId, bool>>,
    /// Whether each node said it lands a fetch from origin on its tracking
    /// refs and tags ([`pill_proto::wire::GIT_FETCH_REFS_FEATURE`]).
    git_fetch_refs: Mutex<HashMap<NodeId, bool>>,
    /// Whether each node said it lists what a checkpoint keeps
    /// ([`pill_proto::wire::GIT_CHECKPOINT_BRANCHES_FEATURE`]).
    git_checkpoint_branches: Mutex<HashMap<NodeId, bool>>,
    /// Whether each node said it takes a bridge of several packs
    /// ([`pill_proto::wire::GIT_BRIDGE_MULTIPACK_FEATURE`]).
    git_bridge_multipack: Mutex<HashMap<NodeId, bool>>,
    /// Whether each node said it removes what is staged on it for a fetch
    /// given up ([`pill_proto::wire::GIT_BUNDLE_DISCARD_FEATURE`]).
    git_bundle_discard: Mutex<HashMap<NodeId, bool>>,
    /// Whether each node said it does a handoff's order once by its id, sent
    /// again or not ([`pill_proto::wire::GIT_ORDER_REPLAY_FEATURE`]).
    git_order_replay: Mutex<HashMap<NodeId, bool>>,
    /// The process each sandbox's link last said it is
    /// ([`pill_proto::wire::Hello::boot_id`]), kept while it may dial back.
    link_boots: Mutex<HashMap<NodeId, String>>,
    /// Each node told, since this hub started, to remove all an earlier one
    /// left staged on it, and what it is still to be told of: fetches given
    /// up while it was away ([`Files::discard_staged`]).
    staged_owed: Mutex<HashMap<NodeId, Vec<String>>>,
    /// Which nodes said they check a stdio MCP server's sign-in themselves
    /// ([`pill_proto::integrations_exec::INTEGRATION_MCP_PROBE_FEATURE`]).
    integration_mcp_probe: Mutex<HashMap<NodeId, bool>>,
    /// Which nodes said they hold a stdio MCP server's test tool's answer
    /// to the manifest's `test_json_match`
    /// ([`pill_proto::integrations_exec::INTEGRATION_MCP_JSON_PROBE_FEATURE`]).
    integration_mcp_json_probe: Mutex<HashMap<NodeId, bool>>,
    /// Which nodes said they read their owner's own plugin files for the hub
    /// ([`pill_proto::integrations_exec::INTEGRATION_CUSTOM_PLUGINS_FEATURE`]).
    integration_custom_plugins: Mutex<HashMap<NodeId, bool>>,
    /// Whether each node purges threads' sessions for a retention policy
    /// ([`pill_proto::integrations_exec::INTEGRATION_RETENTION_PURGE_FEATURE`]).
    integration_retention_purge: Mutex<HashMap<NodeId, bool>>,
    integration_trigger_v3: Mutex<HashMap<NodeId, bool>>,
    /// Which nodes said they check a probe's JSON, point a profile's file
    /// variables, scrub an integration's own output redaction and run the
    /// owner's sign-out step
    /// ([`pill_proto::integrations_exec::INTEGRATION_RUNTIME_V3_FEATURE`]).
    integration_runtime_v3: Mutex<HashMap<NodeId, bool>>,
    /// Which nodes said they run a live sign-in session (§15.3)
    /// ([`pill_proto::integrations_exec::INTEGRATION_OWNER_STEP_STREAM_FEATURE`]).
    integration_owner_step_stream: Mutex<HashMap<NodeId, bool>>,
    /// Which node said, at its last welcome, that it takes the code an owner
    /// pastes back to finish a sign-in
    /// ([`pill_proto::integrations_exec::INTEGRATION_OWNER_STEP_INPUT_FEATURE`]).
    integration_owner_step_input: Mutex<HashMap<NodeId, bool>>,
    /// Which nodes said they pipe a run's own standard input
    /// ([`pill_proto::integrations_exec::INTEGRATION_EXEC_STDIN_FEATURE`]).
    integration_exec_stdin: Mutex<HashMap<NodeId, bool>>,
    /// Which nodes said they give back a run's standard output as bytes
    /// for `output_file`
    /// ([`pill_proto::integrations_exec::INTEGRATION_EXEC_OUTPUT_FILE_FEATURE`]).
    integration_exec_output_file: Mutex<HashMap<NodeId, bool>>,
    /// Which of them give back one past 8 MiB, a piece at a time
    /// ([`pill_proto::integrations_exec::INTEGRATION_EXEC_OUTPUT_FILE_STREAM_FEATURE`]).
    integration_exec_output_file_stream: Mutex<HashMap<NodeId, bool>>,
    /// Which nodes put files in a run's own folder before it starts
    /// ([`pill_proto::integrations_exec::INTEGRATION_EXEC_INPUT_FILES_FEATURE`]).
    integration_exec_input_files: Mutex<HashMap<NodeId, bool>>,
    /// Which cloud sandboxes' links said they save files
    /// ([`pill_proto::wire::FILE_WRITE_FEATURE`]): for `output_file` alone,
    /// written in the sandbox's own folder. Kept apart from
    /// [`crate::file_write::HubFileWrite`], which saves nothing over a
    /// sandbox's link.
    sandbox_file_write: Mutex<HashMap<NodeId, bool>>,
    /// Which nodes said they run an owner's sign-in at a terminal
    /// ([`pill_proto::integrations_exec::INTEGRATION_OWNER_STEP_TERMINAL_FEATURE`]).
    integration_owner_step_terminal: Mutex<HashMap<NodeId, bool>>,
    /// The nodes that said, at their last welcome, that they answer such a
    /// sign-in that waits for a key
    /// ([`pill_proto::integrations_exec::INTEGRATION_OWNER_STEP_TERMINAL_ENTER_FEATURE`]).
    integration_owner_step_terminal_enter: Mutex<HashMap<NodeId, bool>>,
    /// The nodes that said, at their last welcome, that they run an OAuth
    /// device sign-in themselves
    /// ([`pill_proto::integrations_exec::INTEGRATION_OAUTH_DEVICE_FEATURE`]).
    integration_oauth_device: Mutex<HashMap<NodeId, bool>>,
    /// Which nodes said they write a run's own secret config file
    /// ([`pill_proto::integrations_exec::INTEGRATION_SECRET_CONFIG_FILE_FEATURE`]).
    integration_secret_config_file: Mutex<HashMap<NodeId, bool>>,
    /// Which nodes said they write a run's pinned config file
    /// ([`pill_proto::integrations_exec::INTEGRATION_PINNED_CONFIG_FILE_FEATURE`]).
    integration_pinned_config_file: Mutex<HashMap<NodeId, bool>>,
    /// Which nodes said they point `HOME` at the profile's own folder where
    /// a run asks for it
    /// ([`pill_proto::integrations_exec::INTEGRATION_ISOLATE_HOME_FEATURE`]).
    integration_isolate_home: Mutex<HashMap<NodeId, bool>>,
    /// Which nodes said they start a run in the folder it names
    /// ([`pill_proto::integrations_exec::INTEGRATION_RUN_FOLDER_FEATURE`]).
    integration_run_folder: Mutex<HashMap<NodeId, bool>>,
    /// Which nodes said they write a kept secret to a file in the profile's
    /// own home
    /// ([`pill_proto::integrations_exec::INTEGRATION_HOME_SECRET_FILES_FEATURE`]).
    integration_home_secret_files: Mutex<HashMap<NodeId, bool>>,
    /// Which nodes run on a system where a program finds that home
    /// ([`pill_proto::integrations_exec::keeps_home_secret_files`]).
    integration_home_secret_system: Mutex<HashMap<NodeId, bool>>,
    /// Which nodes run on a system that gives every profile a `HOME` of its
    /// own whatever they said ([`Files::note_system`]).
    integration_own_home: Mutex<HashMap<NodeId, bool>>,
    /// Which nodes said they sign a profile in to AWS IAM Identity Center
    /// themselves
    /// ([`pill_proto::integrations_exec::INTEGRATION_AWS_SSO_FEATURE`]).
    integration_aws_sso: Mutex<HashMap<NodeId, bool>>,
    /// Which nodes said they sign a profile in to Telegram themselves
    /// ([`pill_proto::integrations_exec::INTEGRATION_TELEGRAM_AUTH_FEATURE`]).
    integration_telegram_auth: Mutex<HashMap<NodeId, bool>>,
    /// Which nodes said they hold Pill's own Telegram app
    /// ([`pill_proto::integrations_exec::INTEGRATION_TELEGRAM_DEFAULT_APP_FEATURE`]).
    integration_telegram_default_app: Mutex<HashMap<NodeId, bool>>,
    /// Which nodes said they read and upload AppDrop builds
    /// ([`pill_proto::integrations_exec::INTEGRATION_APPDROP_FEATURE`]).
    integration_appdrop: Mutex<HashMap<NodeId, bool>>,
    /// Which nodes said they hand the hub a forge profile's own Git token
    /// ([`pill_proto::integrations_exec::INTEGRATION_GIT_TOKEN_FEATURE`]):
    /// never a cloud sandbox's link, which keeps no profile.
    integration_git_token: Mutex<HashMap<NodeId, bool>>,
    /// Which nodes said they read a built-in way's secret from an app
    /// signed in there
    /// ([`pill_proto::integrations_exec::INTEGRATION_LOCAL_SECRET_IMPORT_FEATURE`]).
    integration_local_secret_import: Mutex<HashMap<NodeId, bool>>,
    /// Whether each node looks for and adopts a sign-in already on it
    /// ([`pill_proto::integrations_exec::INTEGRATION_LOCAL_SIGNIN_ADOPT_FEATURE`]).
    integration_local_signin_adopt: Mutex<HashMap<NodeId, bool>>,
    /// Which nodes said they open a vault for one secret lease and give a
    /// run a leased value
    /// ([`pill_proto::integrations_exec::INTEGRATION_VAULT_LEASE_FEATURE`]).
    integration_vault_lease: Mutex<HashMap<NodeId, bool>>,
    /// Whether each node, at its last welcome, has macOS ask for a
    /// permission and opens a pane of Privacy & Security
    /// ([`pill_proto::integrations_exec::INTEGRATION_LOCAL_PERMISSION_NATIVE_FEATURE`]).
    integration_local_permission: Mutex<HashMap<NodeId, bool>>,
    /// Which nodes said they copy a secret between two of their profiles
    /// ([`pill_proto::integrations_exec::INTEGRATION_PROFILE_SECRET_COPY_FEATURE`]).
    integration_profile_secret_copy: Mutex<HashMap<NodeId, bool>>,
    /// What callers may see of threads and the folders their projects work
    /// in ([`Scope`]), each kept for [`SCOPE_KEPT`] under the record's
    /// revision it was read at, and served only while the record has taken
    /// nothing since: worked out on a warm or fresh find, a look at recent
    /// files, a listing of a `threads` folder, or when a node is due its
    /// project folders; never on a key typed.
    scopes: Mutex<VecDeque<(String, pill_proto::Revision, Instant, Scope)>>,
    /// When the project folders were last named to each node for each
    /// caller: named again on a warm query, once [`ROOTS_RENAMED`] passes,
    /// or once the node is welcomed again.
    roots_named: Mutex<HashMap<(NodeId, String), Instant>>,
    /// Files saved back on nodes: the leases minted, the nodes that save
    /// ([`crate::file_write`]).
    write: crate::file_write::HubFileWrite,
    /// The saves that landed, gathered into bursts and checked against the
    /// wiki's watched paths ([`crate::stale_work::WatchPathTrigger`]): the
    /// deliverables' own, once the hub shares it
    /// ([`Files::share_watch_paths`]), so a patch and its write-back are
    /// one burst.
    watch_paths: std::sync::RwLock<Arc<crate::stale_work::WatchPathTrigger>>,
    /// Which nodes said they read for an agent by lines, a few levels deep
    /// and by a search held to the walls
    /// ([`pill_proto::wire::FILES_AGENT_READS_FEATURE`]), as each last said.
    agent_reads: Mutex<HashMap<NodeId, bool>>,
    /// Which nodes said they write for an agent anywhere their user may
    /// (`files_*_on_node`, [`pill_proto::wire::FILES_AGENT_WRITES_FEATURE`]),
    /// as each last said: never a cloud sandbox's link.
    agent_writes: Mutex<HashMap<NodeId, bool>>,
    /// Which nodes said they hold an agent to the folders it is allowed
    /// ([`pill_proto::wire::FILES_FOLDER_POLICY_FEATURE`]), as each last said.
    folder_policy: Mutex<HashMap<NodeId, bool>>,
    /// The home folder of each node's user, as it said it since its welcome
    /// (`crate::folder_access`).
    pub(crate) homes: Mutex<HashMap<NodeId, String>>,
    /// Searches waiting for their matches (`files.grep`), by the node asked
    /// and the order's id: each [`pill_proto::wire::SearchFound`] it sends
    /// goes on to the one waiting, until the last.
    searching: Mutex<HashMap<(NodeId, String), SearchWaiting>>,
}

/// A search waiting for its matches: the connection its order was sent on,
/// and where what the node finds goes.
type SearchWaiting = (u64, tokio::sync::mpsc::UnboundedSender<pill_proto::wire::SearchFound>);

/// What a node said of harness updates at its welcome
/// ([`Files::note_features`]).
#[derive(Clone, Copy, Debug, Default)]
struct UpdatesSaid {
    /// It checks and updates a harness's CLI from here.
    supported: bool,
    /// It runs in a cloud sandbox: never asked unless named.
    sandbox: bool,
}

/// How long a node has to answer a [`HarnessUpdatesOrder`].
fn updates_answer(action: HarnessUpdatesAction) -> Duration {
    match action {
        HarnessUpdatesAction::Apply => UPDATES_APPLY_ANSWER,
        HarnessUpdatesAction::Check => UPDATES_CHECK_ANSWER,
        HarnessUpdatesAction::Status | HarnessUpdatesAction::Cancel => UPDATES_STATUS_ANSWER,
    }
}

/// A nonce of its own for each [`Files`]: the time it was made, 64 random
/// bits, and a count within the process, so no two instances share one,
/// in one process or across restarts, even made in the same millisecond.
pub(crate) fn order_nonce() -> String {
    static MADE: AtomicU64 = AtomicU64::new(0);
    let mut random = [0u8; 8];
    // Without randomness, the time and the count still part them.
    let _ = getrandom::fill(&mut random);
    let millis = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_millis());
    format!("{millis:x}.{:016x}.{:x}", u64::from_le_bytes(random), MADE.fetch_add(1, Ordering::Relaxed))
}

/// This process's own nonce ([`order_nonce`], made once): the part of the
/// hub's command ids that a restart never repeats, where a process id
/// would (a container's hub is PID 1 each time it starts), so a command
/// of an earlier hub is never taken for a new one and answered as done.
pub(crate) fn process_nonce() -> &'static str {
    static NONCE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    NONCE.get_or_init(order_nonce)
}

impl Files {
    /// An order's id, the hub's own: what it is, this instance's nonce, and
    /// its count here.
    pub(crate) fn order_id(&self, what: &str) -> String {
        format!("{what}-{}-{}", self.nonce, self.next.fetch_add(1, Ordering::Relaxed))
    }

    pub fn new(outbox: Outbox, keys: Arc<Keys>) -> Arc<Files> {
        Arc::new(Files {
            terminals: crate::terminals::Terminals::new(outbox.clone()),
            outbox,
            keys,
            nonce: order_nonce(),
            next: AtomicU64::new(1),
            waiting: Mutex::new(HashMap::new()),
            wiping: Mutex::new(HashMap::new()),
            wipe_turns: AtomicU64::new(0),
            #[cfg(test)]
            wipe_tasks: tokio::sync::watch::Sender::new(()),
            #[cfg(test)]
            wipe_waits: tokio::sync::watch::Sender::new(Vec::new()),
            #[cfg(test)]
            wipe_backoff: std::sync::OnceLock::new(),
            unwiped: Mutex::new(HashMap::new()),
            used: UsedPlaces::default(),
            signed_in: Mutex::new(HashMap::new()),
            removals: AtomicU64::new(0),
            jobs: std::sync::OnceLock::new(),
            way: std::sync::OnceLock::new(),
            hub_data_walls: std::sync::OnceLock::new(),
            sandbox_links: crate::sandbox_links::HeldLinks::default(),
            #[cfg(test)]
            sandbox_stub: Mutex::default(),
            winners: Mutex::new(Winners::default()),
            looked: Mutex::new(LookedCache::default()),
            files_v2: Mutex::new(HashMap::new()),
            managed: Mutex::new(HashMap::new()),
            harness_sign_in: Mutex::new(HashMap::new()),
            harness_updates: Mutex::new(HashMap::new()),
            carries: Mutex::new(HashMap::new()),
            files_reveal: Mutex::new(HashMap::new()),
            oauth_capture: Mutex::new(HashMap::new()),
            oauth_deliver: Mutex::new(HashMap::new()),
            integration_exec: Mutex::new(HashMap::new()),
            integration_calls_held: Mutex::new(HashMap::new()),
            integration_exec_helpers: Mutex::new(HashMap::new()),
            integration_secret_env_helper: Mutex::new(HashMap::new()),
            integration_egress_cidrs: Mutex::new(HashMap::new()),
            integration_egress_ports: Mutex::new(HashMap::new()),
            integration_unix_sockets: Mutex::new(HashMap::new()),
            integration_confinement_tier: Mutex::new(HashMap::new()),
            integration_profiles_v2: Mutex::new(HashMap::new()),
            hub_skills: Mutex::new(HashMap::new()),
            machine_telemetry: Mutex::new(HashMap::new()),
            git_handoff: Mutex::new(HashMap::new()),
            git_fetch_refs: Mutex::new(HashMap::new()),
            git_checkpoint_branches: Mutex::new(HashMap::new()),
            git_bridge_multipack: Mutex::new(HashMap::new()),
            git_bundle_discard: Mutex::new(HashMap::new()),
            git_order_replay: Mutex::new(HashMap::new()),
            link_boots: Mutex::new(HashMap::new()),
            staged_owed: Mutex::new(HashMap::new()),
            integration_mcp_probe: Mutex::new(HashMap::new()),
            integration_mcp_json_probe: Mutex::new(HashMap::new()),
            integration_custom_plugins: Mutex::new(HashMap::new()),
            integration_retention_purge: Mutex::new(HashMap::new()),
            integration_trigger_v3: Mutex::new(HashMap::new()),
            integration_runtime_v3: Mutex::new(HashMap::new()),
            integration_owner_step_stream: Mutex::new(HashMap::new()),
            integration_owner_step_input: Mutex::new(HashMap::new()),
            integration_exec_stdin: Mutex::new(HashMap::new()),
            integration_exec_output_file: Mutex::new(HashMap::new()),
            integration_exec_output_file_stream: Mutex::new(HashMap::new()),
            integration_exec_input_files: Mutex::new(HashMap::new()),
            sandbox_file_write: Mutex::new(HashMap::new()),
            integration_owner_step_terminal: Mutex::new(HashMap::new()),
            integration_owner_step_terminal_enter: Mutex::new(HashMap::new()),
            integration_oauth_device: Mutex::new(HashMap::new()),
            integration_secret_config_file: Mutex::new(HashMap::new()),
            integration_pinned_config_file: Mutex::new(HashMap::new()),
            integration_isolate_home: Mutex::new(HashMap::new()),
            integration_run_folder: Mutex::new(HashMap::new()),
            integration_home_secret_files: Mutex::new(HashMap::new()),
            integration_home_secret_system: Mutex::new(HashMap::new()),
            integration_own_home: Mutex::new(HashMap::new()),
            integration_aws_sso: Mutex::new(HashMap::new()),
            integration_telegram_auth: Mutex::new(HashMap::new()),
            integration_telegram_default_app: Mutex::new(HashMap::new()),
            integration_appdrop: Mutex::new(HashMap::new()),
            integration_git_token: Mutex::new(HashMap::new()),
            integration_local_secret_import: Mutex::new(HashMap::new()),
            integration_local_signin_adopt: Mutex::new(HashMap::new()),
            integration_vault_lease: Mutex::new(HashMap::new()),
            integration_local_permission: Mutex::new(HashMap::new()),
            integration_profile_secret_copy: Mutex::new(HashMap::new()),
            scopes: Mutex::new(VecDeque::new()),
            roots_named: Mutex::new(HashMap::new()),
            write: crate::file_write::HubFileWrite::new(),
            watch_paths: std::sync::RwLock::new(crate::stale_work::WatchPathTrigger::new()),
            agent_reads: Mutex::new(HashMap::new()),
            agent_writes: Mutex::new(HashMap::new()),
            folder_policy: Mutex::new(HashMap::new()),
            homes: Mutex::new(HashMap::new()),
            searching: Mutex::new(HashMap::new()),
            host_asks: Mutex::new(HashMap::new()),
            host_raising: tokio::sync::Mutex::new(()),
            host_ask_wait_ms: std::sync::atomic::AtomicU64::new(HOST_ASK_WAIT.as_millis() as u64),
        })
    }

    /// A save landed on a machine (`path`, as the machine resolved it):
    /// the wiki pages watching it are flagged for review once its burst
    /// settles. `acted_by`: the thread that saved it (none for a member);
    /// `context`: the thread it was saved for, whose project it is in.
    /// Never waits ([`crate::stale_work`]).
    pub(crate) fn note_written(&self, record: &Record, acted_by: Option<ThreadId>, context: Option<ThreadId>, path: &str) {
        self.watch_paths().note(record, crate::stale_work::Written::File { acted_by, context, path: path.to_owned() });
    }

    /// The trigger that checks saves against the wiki's watched paths.
    pub fn watch_paths(&self) -> Arc<crate::stale_work::WatchPathTrigger> {
        self.watch_paths.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    /// Checks saves with `trigger` from now on: the hub hands the
    /// deliverables' own, so both kinds of write share one burst.
    pub fn share_watch_paths(&self, trigger: Arc<crate::stale_work::WatchPathTrigger>) {
        *self.watch_paths.write().unwrap_or_else(std::sync::PoisonError::into_inner) = trigger;
    }

    /// Whether a node is an Agent-Managed server, and of which project, as
    /// its row says at its welcome (`None`: a machine of the workspace's, or
    /// a sandbox's link). Noted before its line is routable: a node
    /// connected with none noted is taken as no machine.
    pub fn note_agent_managed(&self, node: &NodeId, managed: Option<Option<ProjectId>>) {
        let mark = match managed {
            Some(project) => ManagedMark::AgentManaged(project),
            None => ManagedMark::Machine,
        };
        self.managed.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), mark);
    }

    /// Lets go of whose `node` is, as before any welcome noted it: a first
    /// welcome turned away, or a sandbox's link away for good.
    pub(crate) fn forget_agent_managed(&self, node: &NodeId) {
        self.managed.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(node);
    }

    /// Whose `node` is, as last noted; `None`: nothing noted.
    pub(crate) fn managed_mark(&self, node: &NodeId) -> Option<ManagedMark> {
        self.managed.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).cloned()
    }

    /// Whether `node` is known to be a machine of the workspace's (or a
    /// sandbox's link): never one nothing is noted of.
    pub(crate) fn is_marked_machine(&self, node: &NodeId) -> bool {
        self.managed_mark(node) == Some(ManagedMark::Machine)
    }

    /// Whose each node is, as last noted.
    fn managed_marks(&self) -> HashMap<NodeId, ManagedMark> {
        self.managed.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    /// Whether `actor` may use `node`'s files by its id: the member and the
    /// hub on any; a thread on a machine its work reaches, and to anyone
    /// else as if it were not paired ([`Files::machine_reachable_for`]). An
    /// Agent-Managed server only for a thread of its project (every side of
    /// its work). Fails closed: a node nothing is noted of is refused to all
    /// but the member and the hub, whatever its own hello said of itself (a
    /// sandbox, say). Every read and every change of an agent's asks it.
    pub(crate) async fn managed_read_ok(&self, record: &Record, actor: &Actor, node: &NodeId) -> Result<(), String> {
        if matches!(actor, Actor::Member { .. } | Actor::Hub) {
            return Ok(());
        }
        let project = match self.managed_mark(node) {
            Some(ManagedMark::Machine) => return self.machine_reachable_for(record, actor, node).await,
            Some(ManagedMark::AgentManaged(project)) => project,
            None => return Err(NO_SUCH_MACHINE.into()),
        };
        if self.works_only_in(record, actor, project).await? {
            Ok(())
        } else {
            Err(NO_SUCH_MACHINE.into())
        }
    }

    /// Whether `actor`'s work reaches `node`, a machine or a sandbox's link:
    /// the member's and the hub's does; a thread's only a machine the record
    /// would run a command of its on (`crate::targets::machines_reached`:
    /// compartments and each place's reach, never one revoked or not in the
    /// record), and the link of the cloud sandbox it runs in, its own or the
    /// one it helps in. A contact's conversation, a thread in an Isolated VM
    /// and anyone else reach none. Refused in the words of a machine that is
    /// not there, never told apart.
    pub(crate) async fn machine_reachable_for(&self, record: &Record, actor: &Actor, node: &NodeId) -> Result<(), String> {
        let Some(reached) = self.reachable_machines(record, actor).await? else { return Ok(()) };
        if reached.contains(node) {
            Ok(())
        } else {
            Err(NO_SUCH_MACHINE.into())
        }
    }

    /// The machines `actor` may use the files of, and be told of, by id
    /// ([`Files::machine_reachable_for`]): `None` for the member and the
    /// hub, every one.
    pub(crate) async fn reachable_machines(&self, record: &Record, actor: &Actor) -> Result<Option<HashSet<NodeId>>, String> {
        let thread = match actor {
            Actor::Member { .. } | Actor::Hub => return Ok(None),
            Actor::Thread { thread } => thread.clone(),
            Actor::Page { page, .. } => return self.view_reaches(record, page).await.map(Some),
            _ => return Ok(Some(HashSet::new())),
        };
        let id = thread.clone();
        let (mut reached, in_sandbox) = record
            .read(move |store| {
                let Some(row) = store.find::<Thread>(id.as_str())? else { return Ok((HashSet::new(), None)) };
                let confined = row.contact_conversation() || crate::file_write::runs_in_vm(store, &row)?;
                Ok((crate::targets::machines_reached(store, &row)?, (!confined).then_some(row)))
            })
            .await
            .map_err(|err| err.to_string())?;
        if let Some(link) = in_sandbox.and_then(|row| self.runs_in_of(&row).link) {
            reached.insert(link);
        }
        Ok(Some(reached))
    }

    /// The machine a View means by a name, a place or (none named) the one
    /// connected, among those its work reaches: any other, there or not, in
    /// the same words, naming none. Of those, only one of `machines`: weighed
    /// once it is found to be reached, so the words tell of no other.
    pub(crate) async fn view_machine(&self, record: &Record, page: &pill_proto::SidebarPageId, member: &pill_proto::MemberId, machines: &Machines, named: Option<&str>, place: Option<&pill_proto::PlaceId>) -> Result<NodeId, String> {
        let actor = Actor::Page { page: page.clone(), member: member.clone() };
        let place = find_place(record, &actor, place).await?;
        machines.allow_some()?;
        match self.node_resolved(record, &actor, named, place.as_ref()).await {
            Err(why) if why == MANY_CONNECTED || why == NO_MACHINE_CONNECTED => Err(why),
            Err(_) => Err(VIEW_NO_MACHINE.into()),
            Ok(node) => {
                machines.allow(&node)?;
                self.managed_read_ok(record, &actor, &node).await.map(|()| node).map_err(|_| VIEW_NO_MACHINE.into())
            }
        }
    }

    /// The machines a View's reads may go to: those a thread of work in its
    /// scope reaches (`crate::targets::machines_covered`: sealed
    /// compartments, each place's reach and its project's own Agent-Managed
    /// servers), no cloud sandbox ever. None for a View that is gone, and
    /// for a pin, which runs nothing.
    async fn view_reaches(&self, record: &Record, page: &pill_proto::SidebarPageId) -> Result<HashSet<NodeId>, String> {
        let Some(row) = view_row(record, page).await? else { return Ok(HashSet::new()) };
        let scope = crate::sidebar_page_bridge::scope_thread(&row)?;
        record.read(move |store| crate::targets::machines_covered(store, &scope)).await.map_err(|err| err.to_string())
    }

    /// Whether `actor` is a thread, never a contact's conversation, whose
    /// every side of its work is in `project` (none: no thread's is), or a
    /// View on that project's sidebar.
    async fn works_only_in(&self, record: &Record, actor: &Actor, project: Option<ProjectId>) -> Result<bool, String> {
        if let (Actor::Page { page, .. }, Some(project)) = (actor, &project) {
            return Ok(view_row(record, page).await?.is_some_and(|row| row.project.as_ref() == Some(project)));
        }
        let (Actor::Thread { thread }, Some(project)) = (actor, project) else { return Ok(false) };
        let thread = thread.clone();
        let reaching = record
            .read(move |store| match store.find::<Thread>(thread.as_str())? {
                Some(row) if !row.contact_conversation() => Ok(Some(crate::reach::reaching(store, &row)?)),
                _ => Ok(None),
            })
            .await
            .map_err(|err| err.to_string())?;
        // As `AgentManagedNode::admits` holds it: a thread's own work.
        Ok(reaching.is_some_and(|work| work.own.root.is_some() && work.sides().all(|side| side.project.as_ref() == Some(&project))))
    }

    /// Whether `node`, paired and not connected, is never said to be away
    /// to `actor`, who is told it is not there: a machine its work does not
    /// reach, or an Agent-Managed server it may not read on
    /// ([`Files::managed_read_ok`]). Whose it is, as noted; with nothing
    /// noted (none has welcomed it since the hub started) or a server's
    /// project not known, as its row says. Fails closed: a row not there or
    /// not read is withheld. Never from the member or the hub.
    async fn withheld_away(&self, record: &Record, actor: &Actor, node: &NodeId) -> bool {
        if matches!(actor, Actor::Member { .. } | Actor::Hub) {
            return false;
        }
        let project = match self.managed_mark(node) {
            Some(ManagedMark::Machine) => return self.machine_reachable_for(record, actor, node).await.is_err(),
            Some(ManagedMark::AgentManaged(Some(project))) => Some(project),
            Some(ManagedMark::AgentManaged(None)) | None => {
                let id = node.clone();
                match record.read(move |store| store.find::<pill_proto::Node>(id.as_str())).await {
                    Ok(Some(row)) => match row.agent_managed {
                        None => return self.machine_reachable_for(record, actor, node).await.is_err(),
                        Some(managed) => managed.owner_project,
                    },
                    Ok(None) | Err(_) => return true,
                }
            }
        };
        !self.works_only_in(record, actor, project).await.unwrap_or(false)
    }

    /// Whether `actor` may reach `node`, named by its id, now; or why not,
    /// in fixed words that name no machine: connected, as
    /// [`Files::managed_read_ok`] says; not, [`Files::unreachable_words`].
    /// One the actor may not read on reads as one no longer paired, connected
    /// or away.
    pub(crate) async fn reachable_for(&self, record: &Record, actor: &Actor, node: &NodeId) -> Result<(), &'static str> {
        if self.connected(&self.keys.nodes()).contains(node) {
            return self.managed_read_ok(record, actor, node).await.map_err(|_| crate::deliverables::MACHINE_GONE);
        }
        Err(match self.withheld_away(record, actor, node).await {
            true => crate::deliverables::MACHINE_GONE,
            false => self.unreachable_words(node),
        })
    }

    /// Asks the member before a thread uses the files of a machine that is
    /// not its own, where he is to be asked: its approvals ask everything
    /// first ([`AsksFirst::Everything`]), whatever it does there; or it reads
    /// a project's `.env` ([`HostRead::Env`]), whatever its approvals. The
    /// one gate of every read and change through the hub, called once the
    /// machine is known to be reached and no path is a key or a login, so
    /// neither is ever asked about. Nothing to ask of the member, the hub,
    /// or a thread on its own machine or in its own sandbox.
    ///
    /// The call waits for the answer up to [`HOST_ASK_WAIT`]. A yes is told
    /// to the record as used before anything is sent, so it stands for this
    /// one call alone, and the machine's reach is weighed again. A no, an ask
    /// withdrawn, no one to ask or no answer yet all refuse the call, the
    /// machine not asked. One not answered yet stays open: the same call
    /// made again, or beside it, waits on it, and is never asked twice. The
    /// yes is the member's own: neither Hive's nor his Assistant's is one.
    ///
    /// [`AsksFirst::Everything`]: pill_proto::AsksFirst::Everything
    pub(crate) async fn confirm_host_file_access(&self, record: &Record, actor: &Actor, op: HostOp, node: &NodeId, paths: &[&str]) -> Result<(), String> {
        self.confirm_host_file(record, actor, op, node, paths, "").await.map(|_| ())
    }

    /// [`Files::confirm_host_file_access`] for one `change` of the files
    /// (what is written, hashed): a yes to it stands for no other. Whether
    /// the member was asked.
    pub(crate) async fn confirm_host_file(&self, record: &Record, actor: &Actor, op: HostOp, node: &NodeId, paths: &[&str], change: &str) -> Result<bool, String> {
        if let Actor::Page { page, member } = actor {
            return self.confirm_view_file(record, page, member, op, node, paths).await;
        }
        let Actor::Thread { thread } = actor else { return Ok(false) };
        if self.runs_in_sandbox_at(record, thread, node).await? {
            return Ok(false);
        }
        let id = thread.clone();
        let (home, everything, to) = record
            .read(move |store| {
                let Some(row) = store.find::<Thread>(id.as_str())? else { return Ok((None, true, None)) };
                let role = match &row.role {
                    Some(role) => store.find::<pill_proto::Role>(role.as_str())?,
                    None => None,
                };
                let workspace = store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)?.map(|w| w.asks_first).unwrap_or_default();
                let everything = role.and_then(|role| role.asks_first).unwrap_or(workspace) == pill_proto::AsksFirst::Everything;
                // The machine its turns run on, a server its project manages too.
                let home = match &row.node {
                    Some(node) => Some(node.clone()),
                    None => crate::targets::home_of(store, &row)?,
                };
                Ok((home, everything, asked_member(store, &row)?))
            })
            .await
            .map_err(|err| err.to_string())?;
        let env = op.reads_whole() && paths.iter().any(|path| pill_proto::node_files::host_read(path) == HostRead::Env);
        if home.as_ref() == Some(node) || !(everything || env) {
            return Ok(false);
        }
        let machine = self.name_of(node);
        let what = op.words(paths, &machine);
        let Some(to) = to else { return Err(format!("{what}: the member is asked first, and there is no one to ask")) };
        let key = format!("{thread}\u{0}{op:?}\u{0}{node}\u{0}{change}\u{0}{}", paths.join("\u{0}"));
        let ask = self.host_ask(record, HostAsker::Thread(thread), &key, &what, &machine, env, to).await?;
        self.host_yes(record, actor, node, &key, &what, ask).await
    }

    /// [`Files::confirm_host_file`] for a View: the machine's owner is asked
    /// first for a project's `.env`, and for everything where the workspace
    /// asks everything first. The member viewing it, when the machine is
    /// theirs; else its owner, told who has the View open: a member never
    /// says yes for another's machine, though they see the same Views. No
    /// owner, nothing read. A View may read again and again, so it has no
    /// more than a few such asks open at once with each owner.
    async fn confirm_view_file(&self, record: &Record, page: &pill_proto::SidebarPageId, member: &pill_proto::MemberId, op: HostOp, node: &NodeId, paths: &[&str]) -> Result<bool, String> {
        let env = op.reads_whole() && paths.iter().any(|path| pill_proto::node_files::host_read(path) == HostRead::Env);
        let everything = record.read(|store| store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)).await.map_err(|err| err.to_string())?.map(|w| w.asks_first).unwrap_or_default() == pill_proto::AsksFirst::Everything;
        if !(env || everything) {
            return Ok(false);
        }
        let Some(view) = view_row(record, page).await? else { return Err(VIEW_GONE.into()) };
        // The View is told of no machine by its name; its owner is.
        let what = op.words(paths, "that machine");
        let machine = self.name_of(node);
        let (of, viewing) = (node.clone(), member.clone());
        let (owners, viewer) = record
            .read(move |store| Ok((store.node_owners(&of)?, store.find::<pill_proto::Member>(viewing.as_str())?.map(|row| row.name))))
            .await
            .map_err(|err| err.to_string())?;
        let Some(to) = owners.iter().find(|owner| *owner == member).or(owners.first()).cloned() else {
            return Err(format!("{what}: its owner is asked first, and there is no one to ask"));
        };
        // One ask for each read a member's View makes, and room for a few
        // with each owner asked: a yes to one member's View is never spent
        // by another's.
        let mine = format!("{page}\u{0}{to}\u{0}");
        let key = format!("{mine}{member}\u{0}{op:?}\u{0}{node}\u{0}{}", paths.join("\u{0}"));
        let open = {
            let mut asks = self.host_asks();
            asks.retain(|_, (_, at)| at.elapsed() < HOST_ASK_KEPT);
            asks.keys().filter(|kept| kept.starts_with(&mine) && **kept != key).count()
        };
        if open >= pill_proto::SIDEBAR_PAGE_OPEN_ASKS_MOST {
            return Err(format!("{what}: this View has {open} such asks open already: wait for one to be answered"));
        }
        let title = view_ask_title(&view.title, viewer.as_deref().filter(|_| to != *member), &op.words(paths, &machine));
        let ask = self.host_ask(record, HostAsker::View(&view), &key, &title, &machine, env, to).await?;
        let actor = Actor::Page { page: page.clone(), member: member.clone() };
        self.host_yes(record, &actor, node, &key, &what, ask).await
    }

    /// Waits for the member's yes to `ask` and uses it, once, for one call
    /// ([`Files::confirm_host_file_access`]): anything else refuses it.
    async fn host_yes(&self, record: &Record, actor: &Actor, node: &NodeId, key: &str, what: &str, ask: pill_proto::AskId) -> Result<bool, String> {
        let Some(row) = self.host_answer(record, &ask).await? else {
            return Err(format!("{what}: the member was asked and has not answered yet, so nothing was done. Make the same call again once he has"));
        };
        // Let go of, unless the same call raised another since.
        {
            let mut asks = self.host_asks();
            if asks.get(key).is_some_and(|(kept, _)| *kept == ask) {
                asks.remove(key);
            }
        }
        let given = row.parts.iter().find(|part| part.id == HOST_FILE_PART).and_then(|part| part.answer.as_ref()).filter(|_| row.state == pill_proto::AskState::Answered);
        if !given.is_some_and(|given| matches!(given.value, pill_proto::AnswerValue::Yes)) {
            return Err(format!("{what}: the member said no, so nothing was done"));
        }
        let Some(by) = given.and_then(pill_record::ask_answer_members_own).cloned() else {
            return Err(format!("{what}: the yes was not the member's own, so nothing was done. Make the same call again to ask him"));
        };
        // For a View, whose member may be anyone's: only the yes of one who
        // owns the machine as it is used.
        if matches!(actor, Actor::Page { .. }) {
            let of = node.clone();
            let owners = record.read(move |store| store.node_owners(&of)).await.map_err(|err| err.to_string())?;
            if !owners.contains(&by) {
                return Err(format!("{what}: the yes was not its owner's, so nothing was done"));
            }
        }
        // Used once, by the call that told the record first.
        let used = pill_proto::Command::HubAnswerUsed(pill_proto::command::AnswerUse { ask: ask.clone(), part: HOST_FILE_PART.to_owned(), draft: None, spend: None, last_message: None, unapplied: None });
        match record.hub(format!("host-file-used:{ask}"), used).await {
            Ok(applied) if matches!(applied.output, pill_proto::Output::AnswerUsed) && !applied.replayed => {}
            _ => return Err(format!("{what}: the member's yes was used already, so nothing was done")),
        }
        // Walls may have moved while he was asked.
        self.managed_read_ok(record, actor, node).await?;
        Ok(true)
    }

    fn host_asks(&self) -> std::sync::MutexGuard<'_, HashMap<String, (pill_proto::AskId, Instant)>> {
        self.host_asks.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The ask for one use of a machine's files (`key`): the one raised for
    /// the same call before, while it may still be used, else a new one.
    /// One is raised at a time, so two of the same call share one.
    #[allow(clippy::too_many_arguments)]
    async fn host_ask(&self, record: &Record, asker: HostAsker<'_>, key: &str, what: &str, machine: &str, env: bool, to: pill_proto::MemberId) -> Result<pill_proto::AskId, String> {
        let _raising = self.host_raising.lock().await;
        let kept = {
            let mut asks = self.host_asks();
            asks.retain(|_, (_, at)| at.elapsed() < HOST_ASK_KEPT);
            asks.get(key).map(|(ask, _)| ask.clone())
        };
        if let Some(ask) = kept {
            return Ok(ask);
        }
        let mut nonce = [0u8; 16];
        getrandom::fill(&mut nonce).map_err(|_| "the member could not be asked, so nothing was done".to_owned())?;
        let does = if env { "It is a project's .env file: it often holds keys and passwords, and the agent reads all of it." } else { "This agent asks before everything it does on another machine." };
        let does = match asker {
            HostAsker::Thread(_) => does,
            HostAsker::View(_) if env => "It is a project's .env file: it often holds keys and passwords, and the View's script reads all of it.",
            HostAsker::View(_) => "This workspace asks before everything done on a machine.",
        };
        let raise = pill_proto::command::AskRaise {
            deliverables: Vec::new(),
            retention_sources: Default::default(),
            kept_media: Vec::new(),
            // A View's is its project's; a thread's is where its thread is.
            project: match asker {
                HostAsker::Thread(_) => None,
                HostAsker::View(view) => view.project.clone(),
            },
            id: None,
            item: None,
            thread: match asker {
                HostAsker::Thread(thread) => Some(thread.clone()),
                HostAsker::View(_) => None,
            },
            // The member's alone: never a Hive's nor a parent thread's.
            to: Some(to),
            title: what.to_owned(),
            attachments: Vec::new(),
            blocking: false,
            gate: None,
            gates: Vec::new(),
            parts: vec![pill_proto::NewPart {
                id: Some(HOST_FILE_PART.to_owned()),
                spec: pill_proto::PartSpec::Approve { action: what.to_owned(), does: does.to_owned(), place: machine.to_owned(), undo: "This once: the next is asked again".to_owned() },
                required: true,
                recommended: None,
                on: None,
                blocks: Vec::new(),
                when: None,
            }],
            together: false,
            brief: Default::default(),
            blocks: Vec::new(),
        };
        let raised = record.hub(format!("host-file-ask-{:032x}", u128::from_be_bytes(nonce)), pill_proto::Command::AskRaise(raise)).await;
        let ask = match raised.map(|applied| applied.output) {
            Ok(pill_proto::Output::Raised { ask }) => ask.id,
            Ok(_) => return Err("the member could not be asked, so nothing was done".into()),
            Err(why) => return Err(format!("the member could not be asked, so nothing was done: {why}")),
        };
        self.host_asks().insert(key.to_owned(), (ask.clone(), Instant::now()));
        Ok(ask)
    }

    /// The ask once it is settled, waited for up to [`HOST_ASK_WAIT`]: `None`
    /// while it is still open then. Looked at as the record moves on.
    async fn host_answer(&self, record: &Record, ask: &pill_proto::AskId) -> Result<Option<pill_proto::Ask>, String> {
        let until = tokio::time::Instant::now() + Duration::from_millis(self.host_ask_wait_ms.load(std::sync::atomic::Ordering::Relaxed));
        let mut moved = record.follow();
        loop {
            let id = ask.clone();
            moved.mark_unchanged();
            let row = record.read_fast(move |store| store.find::<pill_proto::Ask>(id.as_str())).await.map_err(|err| err.to_string())?;
            match row {
                Some(row) if row.state != pill_proto::AskState::Open => return Ok(Some(row)),
                Some(_) => {}
                None => return Err("the ask is gone, so nothing was done".into()),
            }
            if !matches!(tokio::time::timeout_at(until, moved.changed()).await, Ok(Ok(()))) {
                return Ok(None);
            }
        }
    }

    /// Tests only: how long a call waits for the member's answer.
    #[doc(hidden)]
    pub fn set_host_ask_wait(&self, wait: Duration) {
        self.host_ask_wait_ms.store(wait.as_millis() as u64, std::sync::atomic::Ordering::Relaxed);
    }

    /// Standalone terminals ([`crate::terminals`]).
    pub fn terminals(&self) -> &crate::terminals::Terminals {
        &self.terminals
    }

    /// The system a node's hello said it runs on (`Ubuntu 24.04`), noted
    /// before its features: one that gives every profile a `HOME` of its own
    /// anyway need not say that it can
    /// ([`Files::isolates_integration_home`]).
    pub fn note_system(&self, node: &NodeId, os: &str) {
        let own = pill_proto::integrations_exec::home_is_the_profiles(os);
        self.integration_own_home.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), own);
        let finds = pill_proto::integrations_exec::keeps_home_secret_files(os);
        self.integration_home_secret_system.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), finds);
    }

    /// What a node said it can do, at its welcome: whether it answers the
    /// volumes, Quick Go-To and recent files, and whether it shows a path in
    /// its desktop's file manager. A node in a cloud sandbox (`sandbox`: its
    /// hello named a provider, or it is a sandbox's own link) never shows
    /// one, whatever it said: its desktop is no one's. Its terminals are
    /// told apart ([`crate::terminals::Terminals::node_up`], by the welcome
    /// itself once no lock of the nodes' is held): their viewers' lines are
    /// pushed to.
    pub fn note_features(&self, node: &NodeId, features: &[String], sandbox: bool) {
        let v2 = features.iter().any(|feature| feature == pill_proto::wire::FILES_V2_FEATURE);
        self.files_v2.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), v2);
        let agent_reads = features.iter().any(|feature| feature == pill_proto::wire::FILES_AGENT_READS_FEATURE);
        self.agent_reads.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), agent_reads);
        // A sandbox's link is never written on for an agent elsewhere.
        let agent_writes = !sandbox && features.iter().any(|feature| feature == pill_proto::wire::FILES_AGENT_WRITES_FEATURE);
        self.agent_writes.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), agent_writes);
        // Beside its agent reads alone: a node that would be read piece by
        // piece in their stead is never taken to hold a read to folders.
        let folder_policy = agent_reads && features.iter().any(|feature| feature == pill_proto::wire::FILES_FOLDER_POLICY_FEATURE);
        self.folder_policy.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), folder_policy);
        // Welcomed again: its home is asked for again.
        self.homes.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(node);
        let signs_in = features.iter().any(|feature| feature == pill_proto::wire::HARNESS_SIGN_IN_FEATURE);
        self.harness_sign_in.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), signs_in);
        let updates = features.iter().any(|feature| feature == pill_proto::wire::HARNESS_UPDATES_FEATURE);
        self.harness_updates.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), UpdatesSaid { supported: updates && !sandbox, sandbox });
        let reveal = !sandbox && features.iter().any(|feature| feature == pill_proto::wire::FILES_REVEAL_FEATURE);
        self.files_reveal.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), reveal);
        let catches = !sandbox && features.iter().any(|feature| feature == pill_proto::wire::OAUTH_CAPTURE_FEATURE);
        self.oauth_capture.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), catches);
        let delivers = [pill_proto::wire::OAUTH_CALLBACK_DELIVER_FEATURE, pill_proto::wire::OAUTH_CALLBACK_ACK_FEATURE].map(|of| features.iter().any(|feature| feature == of)).into();
        self.oauth_deliver.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), delivers);
        // A sandbox's link saves nothing on the owner's machines, as it
        // reveals nothing there.
        self.write.note_features(node, if sandbox { &[] } else { features });
        let runs = features.iter().any(|feature| feature == pill_proto::integrations_exec::INTEGRATION_EXEC_FEATURE);
        self.integration_exec.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), runs);
        let held = pill_proto::integrations_exec::CallsHeld::said(|said| features.iter().any(|feature| feature == said));
        self.integration_calls_held.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), held);
        // Said beside egress confinement, or a Windows container, alone: a
        // helper or a tier without either is never taken.
        let confines = held.egress || held.container;
        let helpers = confines && features.iter().any(|feature| feature == pill_proto::integrations_exec::INTEGRATION_EXEC_HELPERS_FEATURE);
        self.integration_exec_helpers.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), helpers);
        // Whatever it confines: a call from its own machine reads the same
        // seed files.
        let secret_env_helper = features.iter().any(|feature| feature == pill_proto::integrations_exec::INTEGRATION_SECRET_ENV_HELPER_FEATURE);
        self.integration_secret_env_helper.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), secret_env_helper);
        // Beside egress confinement alone: Windows without its setup reaches
        // no address.
        let cidrs = held.egress && features.iter().any(|feature| feature == pill_proto::integrations_exec::INTEGRATION_EGRESS_CIDRS_FEATURE);
        self.integration_egress_cidrs.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), cidrs);
        // Said beside egress confinement alone: a proxy that holds none
        // tunnels nowhere.
        let ports = held.egress && features.iter().any(|feature| feature == pill_proto::integrations_exec::INTEGRATION_EGRESS_PORTS_FEATURE);
        self.integration_egress_ports.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), ports);
        let said = |feature: &str| features.iter().any(|f| f == feature);
        let tier = held_tier(said);
        // Said beside egress confinement in macOS's Seatbelt alone: no other
        // tier can name one socket, whatever a node says.
        let unix_sockets = lets_out_to_unix_sockets(said);
        self.integration_unix_sockets.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), unix_sockets);
        let mut tiers = self.integration_confinement_tier.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        match tier {
            Some(tier) => {
                tiers.insert(node.clone(), tier);
            }
            None => {
                tiers.remove(node);
            }
        }
        drop(tiers);
        let profiles_v2 = features.iter().any(|feature| feature == pill_proto::integrations_exec::INTEGRATION_PROFILES_V2_FEATURE);
        self.integration_profiles_v2.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), profiles_v2);
        let skills = !sandbox && features.iter().any(|feature| feature == pill_proto::wire::HUB_SKILLS_FEATURE);
        self.hub_skills.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), skills);
        let telemetry = !sandbox && features.iter().any(|feature| feature == pill_proto::wire::MACHINE_TELEMETRY_FEATURE);
        self.machine_telemetry.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), telemetry);
        let handoffs = features.iter().any(|feature| feature == pill_proto::wire::GIT_HANDOFF_FEATURE);
        self.git_handoff.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), handoffs);
        let fetch_refs = handoffs && features.iter().any(|feature| feature == pill_proto::wire::GIT_FETCH_REFS_FEATURE);
        self.git_fetch_refs.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), fetch_refs);
        let checkpoint_branches = handoffs && features.iter().any(|feature| feature == pill_proto::wire::GIT_CHECKPOINT_BRANCHES_FEATURE);
        self.git_checkpoint_branches.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), checkpoint_branches);
        let bridge_multipack = handoffs && features.iter().any(|feature| feature == pill_proto::wire::GIT_BRIDGE_MULTIPACK_FEATURE);
        self.git_bridge_multipack.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), bridge_multipack);
        let discards = handoffs && features.iter().any(|feature| feature == pill_proto::wire::GIT_BUNDLE_DISCARD_FEATURE);
        self.git_bundle_discard.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), discards);
        let replays = handoffs && features.iter().any(|feature| feature == pill_proto::wire::GIT_ORDER_REPLAY_FEATURE);
        self.git_order_replay.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), replays);
        let mcp_probes = features.iter().any(|feature| feature == pill_proto::integrations_exec::INTEGRATION_MCP_PROBE_FEATURE);
        self.integration_mcp_probe.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), mcp_probes);
        let mcp_json_probes = features.iter().any(|feature| feature == pill_proto::integrations_exec::INTEGRATION_MCP_JSON_PROBE_FEATURE);
        self.integration_mcp_json_probe.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), mcp_json_probes);
        // Never a cloud sandbox's link: an owner's plugin file is on one of
        // the owner's own machines.
        let custom_plugins = !sandbox && features.iter().any(|feature| feature == pill_proto::integrations_exec::INTEGRATION_CUSTOM_PLUGINS_FEATURE);
        self.integration_custom_plugins.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), custom_plugins);
        let retention_purge = features.iter().any(|feature| feature == pill_proto::integrations_exec::INTEGRATION_RETENTION_PURGE_FEATURE);
        self.integration_retention_purge.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), retention_purge);
        let trigger_v3 = features.iter().any(|feature| feature == pill_proto::wire::INTEGRATION_TRIGGER_V3_FEATURE);
        self.integration_trigger_v3.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), trigger_v3);
        let runtime_v3 = features.iter().any(|feature| feature == pill_proto::integrations_exec::INTEGRATION_RUNTIME_V3_FEATURE);
        self.integration_runtime_v3.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), runtime_v3);
        let owner_step_stream = features.iter().any(|feature| feature == pill_proto::integrations_exec::INTEGRATION_OWNER_STEP_STREAM_FEATURE);
        self.integration_owner_step_stream.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), owner_step_stream);
        let owner_step_input = features.iter().any(|feature| feature == pill_proto::integrations_exec::INTEGRATION_OWNER_STEP_INPUT_FEATURE);
        self.integration_owner_step_input.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), owner_step_input);
        let exec_stdin = features.iter().any(|feature| feature == pill_proto::integrations_exec::INTEGRATION_EXEC_STDIN_FEATURE);
        self.integration_exec_stdin.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), exec_stdin);
        let exec_output_file = features.iter().any(|feature| feature == pill_proto::integrations_exec::INTEGRATION_EXEC_OUTPUT_FILE_FEATURE);
        self.integration_exec_output_file.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), exec_output_file);
        let exec_output_file_stream = features.iter().any(|feature| feature == pill_proto::integrations_exec::INTEGRATION_EXEC_OUTPUT_FILE_STREAM_FEATURE);
        self.integration_exec_output_file_stream.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), exec_output_file_stream);
        let exec_input_files = features.iter().any(|feature| feature == pill_proto::integrations_exec::INTEGRATION_EXEC_INPUT_FILES_FEATURE);
        self.integration_exec_input_files.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), exec_input_files);
        // A sandbox's link saves files in its own folder for `output_file`
        // alone: never through `self.write`, which stays as it is above.
        let sandbox_saves = sandbox && features.iter().any(|feature| feature == pill_proto::wire::FILE_WRITE_FEATURE);
        self.sandbox_file_write.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), sandbox_saves);
        let owner_step_terminal = features.iter().any(|feature| feature == pill_proto::integrations_exec::INTEGRATION_OWNER_STEP_TERMINAL_FEATURE);
        self.integration_owner_step_terminal.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), owner_step_terminal);
        let terminal_enter = features.iter().any(|feature| feature == pill_proto::integrations_exec::INTEGRATION_OWNER_STEP_TERMINAL_ENTER_FEATURE);
        self.integration_owner_step_terminal_enter.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), terminal_enter);
        let oauth_device = features.iter().any(|feature| feature == pill_proto::integrations_exec::INTEGRATION_OAUTH_DEVICE_FEATURE);
        self.integration_oauth_device.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), oauth_device);
        let secret_config_file = features.iter().any(|feature| feature == pill_proto::integrations_exec::INTEGRATION_SECRET_CONFIG_FILE_FEATURE);
        self.integration_secret_config_file.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), secret_config_file);
        let pinned_config_file = features.iter().any(|feature| feature == pill_proto::integrations_exec::INTEGRATION_PINNED_CONFIG_FILE_FEATURE);
        self.integration_pinned_config_file.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), pinned_config_file);
        let isolate_home = features.iter().any(|feature| feature == pill_proto::integrations_exec::INTEGRATION_ISOLATE_HOME_FEATURE);
        self.integration_isolate_home.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), isolate_home);
        let run_folder = features.iter().any(|feature| feature == pill_proto::integrations_exec::INTEGRATION_RUN_FOLDER_FEATURE);
        self.integration_run_folder.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), run_folder);
        let home_secret_files = features.iter().any(|feature| feature == pill_proto::integrations_exec::INTEGRATION_HOME_SECRET_FILES_FEATURE);
        self.integration_home_secret_files.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), home_secret_files);
        let aws_sso = features.iter().any(|feature| feature == pill_proto::integrations_exec::INTEGRATION_AWS_SSO_FEATURE);
        self.integration_aws_sso.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), aws_sso);
        let telegram_auth = features.iter().any(|feature| feature == pill_proto::integrations_exec::INTEGRATION_TELEGRAM_AUTH_FEATURE);
        self.integration_telegram_auth.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), telegram_auth);
        let telegram_default_app = features.iter().any(|feature| feature == pill_proto::integrations_exec::INTEGRATION_TELEGRAM_DEFAULT_APP_FEATURE);
        self.integration_telegram_default_app.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), telegram_default_app);
        let appdrop = features.iter().any(|feature| feature == pill_proto::integrations_exec::INTEGRATION_APPDROP_FEATURE);
        self.integration_appdrop.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), appdrop);
        let git_token = !sandbox && features.iter().any(|feature| feature == pill_proto::integrations_exec::INTEGRATION_GIT_TOKEN_FEATURE);
        self.integration_git_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), git_token);
        let local_secret_import = features.iter().any(|feature| feature == pill_proto::integrations_exec::INTEGRATION_LOCAL_SECRET_IMPORT_FEATURE);
        self.integration_local_secret_import.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), local_secret_import);
        // Never a cloud sandbox's link: a person is signed in on no such machine.
        let local_signin = !sandbox && features.iter().any(|feature| feature == pill_proto::integrations_exec::INTEGRATION_LOCAL_SIGNIN_ADOPT_FEATURE);
        self.integration_local_signin_adopt.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), local_signin);
        let vault_lease = !sandbox && features.iter().any(|feature| feature == pill_proto::integrations_exec::INTEGRATION_VAULT_LEASE_FEATURE);
        self.integration_vault_lease.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), vault_lease);
        // Never a cloud sandbox's link: a permission is a Mac's own.
        let local_permission = !sandbox && features.iter().any(|feature| feature == pill_proto::integrations_exec::INTEGRATION_LOCAL_PERMISSION_NATIVE_FEATURE);
        self.integration_local_permission.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), local_permission);
        let profile_secret_copy = features.iter().any(|feature| feature == pill_proto::integrations_exec::INTEGRATION_PROFILE_SECRET_COPY_FEATURE);
        self.integration_profile_secret_copy.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), profile_secret_copy);
        // A node welcomed again (restarted, reconnected) holds no project
        // folders: they are named to it again with the next find.
        self.roots_named.lock().unwrap_or_else(std::sync::PoisonError::into_inner).retain(|(at, _), _| at != node);
        // Whether it gives a job its secrets (`job_env`).
        if let Some(jobs) = self.jobs.get() {
            jobs.note_features(node, features);
        }
    }

    /// Lets go of everything kept of `node` by its id since its welcome
    /// ([`Files::note_features`], [`Files::note_carries`],
    /// [`Files::note_agent_managed`]): a sandbox's link, away for good, is
    /// never named again, and one that dials again says it all again in its
    /// hello. Its jobs' word (`job_env`) is the jobs' own to let go.
    pub fn forget_node(&self, node: &NodeId) {
        self.forget_node_away(node);
        self.staged_owed.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(node);
        self.link_boots.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(node);
    }

    /// [`Files::forget_node`] of a sandbox's link that may yet dial back,
    /// under the same id: that it was told to remove what an earlier hub left
    /// staged, what it is still to be told of, and which process it was, are
    /// this hub's own to remember. Told of everything again, it would remove what fetches
    /// still under way staged before its line dropped.
    pub(crate) fn forget_node_away(&self, node: &NodeId) {
        self.terminals.node_down(node);
        self.drop_noted(node);
        self.forget_agent_managed(node);
        self.carries.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(node);
        self.searching.lock().unwrap_or_else(std::sync::PoisonError::into_inner).retain(|(at, _), _| at != node);
    }

    /// Lets go of what `node`'s hello said it can do
    /// ([`Files::note_features`]), its jobs' word with it (as not said): a
    /// welcome noted with its line, then turned away before it was let in
    /// (revoked meanwhile, the hub moving), leaves nothing of its hello kept
    /// as if it still held. Whose it is ([`Files::note_agent_managed`]) is
    /// not its hello's word, and is put back apart.
    pub fn forget_features(&self, node: &NodeId) {
        self.drop_noted(node);
        if let Some(jobs) = self.jobs.get() {
            jobs.note_features(node, &[]);
        }
    }

    /// Drops every entry [`Files::note_features`] keeps of `node` here.
    fn drop_noted(&self, node: &NodeId) {
        fn drop_from<V>(map: &Mutex<HashMap<NodeId, V>>, node: &NodeId) {
            map.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(node);
        }
        drop_from(&self.files_v2, node);
        drop_from(&self.agent_reads, node);
        drop_from(&self.agent_writes, node);
        drop_from(&self.folder_policy, node);
        drop_from(&self.homes, node);
        drop_from(&self.harness_sign_in, node);
        drop_from(&self.harness_updates, node);
        drop_from(&self.files_reveal, node);
        drop_from(&self.oauth_capture, node);
        drop_from(&self.oauth_deliver, node);
        drop_from(&self.integration_exec, node);
        drop_from(&self.integration_calls_held, node);
        drop_from(&self.integration_exec_helpers, node);
        drop_from(&self.integration_secret_env_helper, node);
        drop_from(&self.integration_egress_cidrs, node);
        drop_from(&self.integration_egress_ports, node);
        drop_from(&self.integration_unix_sockets, node);
        drop_from(&self.integration_confinement_tier, node);
        drop_from(&self.integration_profiles_v2, node);
        drop_from(&self.hub_skills, node);
        drop_from(&self.machine_telemetry, node);
        drop_from(&self.git_handoff, node);
        drop_from(&self.git_fetch_refs, node);
        drop_from(&self.git_checkpoint_branches, node);
        drop_from(&self.git_bridge_multipack, node);
        drop_from(&self.git_bundle_discard, node);
        drop_from(&self.git_order_replay, node);
        drop_from(&self.integration_mcp_probe, node);
        drop_from(&self.integration_mcp_json_probe, node);
        drop_from(&self.integration_custom_plugins, node);
        drop_from(&self.integration_retention_purge, node);
        drop_from(&self.integration_trigger_v3, node);
        drop_from(&self.integration_runtime_v3, node);
        drop_from(&self.integration_owner_step_stream, node);
        drop_from(&self.integration_owner_step_input, node);
        drop_from(&self.integration_exec_stdin, node);
        drop_from(&self.integration_exec_output_file, node);
        drop_from(&self.integration_exec_output_file_stream, node);
        drop_from(&self.integration_exec_input_files, node);
        drop_from(&self.sandbox_file_write, node);
        drop_from(&self.integration_owner_step_terminal, node);
        drop_from(&self.integration_owner_step_terminal_enter, node);
        drop_from(&self.integration_oauth_device, node);
        drop_from(&self.integration_secret_config_file, node);
        drop_from(&self.integration_pinned_config_file, node);
        drop_from(&self.integration_isolate_home, node);
        drop_from(&self.integration_run_folder, node);
        drop_from(&self.integration_home_secret_files, node);
        drop_from(&self.integration_home_secret_system, node);
        drop_from(&self.integration_own_home, node);
        drop_from(&self.integration_aws_sso, node);
        drop_from(&self.integration_telegram_auth, node);
        drop_from(&self.integration_telegram_default_app, node);
        drop_from(&self.integration_appdrop, node);
        drop_from(&self.integration_git_token, node);
        drop_from(&self.integration_local_secret_import, node);
        drop_from(&self.integration_local_signin_adopt, node);
        drop_from(&self.integration_vault_lease, node);
        drop_from(&self.integration_local_permission, node);
        drop_from(&self.integration_profile_secret_copy, node);
        self.roots_named.lock().unwrap_or_else(std::sync::PoisonError::into_inner).retain(|(at, _), _| at != node);
        self.write.forget_node(node);
    }

    /// The password manager pulls sent to `node` that wait for its answer,
    /// given up (it went away): each waiter hears [`MACHINE_WENT_AWAY`] at
    /// once, and its source's pool passes on to its next machine. A pull
    /// only reads, so sending it elsewhere is safe; a write-back is never
    /// given up so (it may yet apply).
    pub(crate) fn give_up_vault_pulls(&self, node: &NodeId) {
        self.waiting().retain(|(at, id), _| !(at == node && id.starts_with("vault-pull-")));
    }

    /// Whose `node` is noted to be, as [`Files::note_agent_managed`] takes
    /// it; the outer `None`: nothing noted. For tests.
    #[cfg(test)]
    pub(crate) fn noted_managed(&self, node: &NodeId) -> Option<Option<Option<ProjectId>>> {
        self.managed_marks().remove(node).map(|mark| match mark {
            ManagedMark::Machine => None,
            ManagedMark::AgentManaged(project) => Some(project),
        })
    }

    /// Whether anything is kept of `node` by its id ([`Files::forget_node`]):
    /// for tests.
    #[cfg(test)]
    pub(crate) fn holds(&self, node: &NodeId) -> bool {
        fn has<V>(map: &Mutex<HashMap<NodeId, V>>, node: &NodeId) -> bool {
            map.lock().unwrap_or_else(std::sync::PoisonError::into_inner).contains_key(node)
        }
        has(&self.files_v2, node)
            || has(&self.managed, node)
            || has(&self.harness_sign_in, node)
            || has(&self.harness_updates, node)
            || has(&self.carries, node)
            || has(&self.files_reveal, node)
            || has(&self.oauth_capture, node)
            || has(&self.oauth_deliver, node)
            || has(&self.integration_exec, node)
            || has(&self.integration_calls_held, node)
            || has(&self.integration_exec_helpers, node)
            || has(&self.integration_secret_env_helper, node)
            || has(&self.integration_egress_cidrs, node)
            || has(&self.integration_egress_ports, node)
            || has(&self.integration_unix_sockets, node)
            || has(&self.integration_confinement_tier, node)
            || has(&self.integration_profiles_v2, node)
            || has(&self.hub_skills, node)
            || has(&self.machine_telemetry, node)
            || has(&self.sandbox_file_write, node)
            || has(&self.git_handoff, node)
            || has(&self.git_fetch_refs, node)
            || has(&self.git_checkpoint_branches, node)
            || has(&self.git_bridge_multipack, node)
            || has(&self.git_bundle_discard, node)
            || has(&self.git_order_replay, node)
            || has(&self.link_boots, node)
            || has(&self.staged_owed, node)
            || has(&self.integration_owner_step_stream, node)
            || has(&self.integration_owner_step_input, node)
            || has(&self.integration_exec_stdin, node)
            || has(&self.integration_exec_output_file, node)
            || has(&self.integration_exec_output_file_stream, node)
            || has(&self.integration_exec_input_files, node)
            || has(&self.sandbox_file_write, node)
            || has(&self.integration_owner_step_terminal, node)
            || has(&self.integration_owner_step_terminal_enter, node)
            || has(&self.integration_oauth_device, node)
            || has(&self.integration_mcp_probe, node)
            || has(&self.integration_mcp_json_probe, node)
            || has(&self.integration_custom_plugins, node)
            || has(&self.integration_retention_purge, node)
            || has(&self.integration_trigger_v3, node)
            || has(&self.integration_runtime_v3, node)
            || has(&self.integration_secret_config_file, node)
            || has(&self.integration_pinned_config_file, node)
            || has(&self.integration_isolate_home, node)
            || has(&self.integration_run_folder, node)
            || has(&self.integration_home_secret_files, node)
            || has(&self.integration_home_secret_system, node)
            || has(&self.integration_own_home, node)
            || has(&self.agent_reads, node)
            || has(&self.agent_writes, node)
            || has(&self.folder_policy, node)
            || has(&self.homes, node)
            || has(&self.integration_aws_sso, node)
            || has(&self.integration_telegram_auth, node)
            || has(&self.integration_telegram_default_app, node)
            || has(&self.integration_appdrop, node)
            || has(&self.integration_git_token, node)
            || has(&self.integration_local_secret_import, node)
            || has(&self.integration_local_signin_adopt, node)
            || has(&self.integration_vault_lease, node)
            || has(&self.integration_local_permission, node)
            || has(&self.integration_profile_secret_copy, node)
            || self.roots_named.lock().unwrap_or_else(std::sync::PoisonError::into_inner).keys().any(|(at, _)| at == node)
            || self.write.holds(node)
    }

    /// Notes that `node` was named the project folder `root`: for tests.
    #[cfg(test)]
    pub(crate) fn note_root_named(&self, node: &NodeId, root: &str) {
        self.roots_named.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert((node.clone(), root.to_owned()), Instant::now());
    }

    /// What a node said it carries, at its hello or since: kept for
    /// [`Files::live_carries`].
    pub fn note_carries(&self, node: &NodeId, carries: &Carries) {
        self.carries.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), carries.clone());
    }

    /// What each node last said it carries, by node: those that said
    /// anything since the hub started.
    pub fn live_carries(&self) -> HashMap<NodeId, Carries> {
        self.carries.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    /// Refused at once for a node that does not answer them (one from
    /// before), rather than waited on until the answer's time runs out.
    /// Whether `node` said it reads for an agent by lines, a few levels deep
    /// and by a search held to the walls
    /// ([`pill_proto::wire::FILES_AGENT_READS_FEATURE`]).
    pub fn takes_agent_reads(&self, node: &NodeId) -> bool {
        self.agent_reads.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).copied().unwrap_or(false)
    }

    /// Whether `node` said it writes for an agent anywhere its user may
    /// ([`pill_proto::wire::FILES_AGENT_WRITES_FEATURE`]): never a cloud
    /// sandbox's link.
    pub fn takes_agent_writes(&self, node: &NodeId) -> bool {
        self.agent_writes.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).copied().unwrap_or(false)
    }

    /// Whether `node` said it holds an agent to the folders it is allowed,
    /// links followed, beside every other wall
    /// ([`pill_proto::wire::FILES_FOLDER_POLICY_FEATURE`]).
    pub(crate) fn takes_folder_policy(&self, node: &NodeId) -> bool {
        self.folder_policy.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).copied().unwrap_or(false)
    }

    /// Whether `node` said it says its volumes, and its home folder with
    /// them ([`pill_proto::wire::FILES_V2_FEATURE`]).
    pub(crate) fn says_volumes(&self, node: &NodeId) -> bool {
        self.files_v2.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).copied().unwrap_or(false)
    }

    /// Whether `node` said it runs in a cloud sandbox, as it last said.
    pub(crate) fn is_sandbox_link(&self, node: &NodeId) -> bool {
        self.harness_updates.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).is_some_and(|said| said.sandbox)
    }

    /// A search an agent asked of `node`, kept waiting for its matches
    /// ([`Files::search_found`]): refused while that machine already runs
    /// [`SEARCHES_PER_NODE_MOST`] of them, so no burst of calls walks one
    /// disk many times over at once.
    fn start_search(&self, node: &NodeId) -> Result<(tokio::sync::mpsc::UnboundedReceiver<pill_proto::wire::SearchFound>, Searching<'_>), String> {
        let (to, found) = tokio::sync::mpsc::unbounded_channel();
        let conn = self.outbox.connection(node).ok_or(MACHINE_WENT_AWAY)?;
        let mut waiting = self.searching.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if waiting.keys().filter(|(at, _)| at == node).count() >= SEARCHES_PER_NODE_MOST {
            return Err(format!("{} is already running {SEARCHES_PER_NODE_MOST} searches: try again in a moment", self.name_of(node)));
        }
        let key = (node.clone(), self.order_id("grep"));
        waiting.insert(key.clone(), (conn, to));
        Ok((found, Searching { files: self, key, conn, ended: std::sync::atomic::AtomicBool::new(false) }))
    }

    /// Matches a node found for a search the hub asked of it
    /// ([`Files::grep`]): to the one waiting, from that node alone; the last
    /// ends its wait.
    pub fn search_found(&self, node: &NodeId, found: pill_proto::wire::SearchFound) {
        let key = (node.clone(), found.id.clone());
        let mut waiting = self.searching.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let ended = found.end.is_some();
        if let Some((_, to)) = waiting.get(&key) {
            if to.send(found).is_err() || ended {
                waiting.remove(&key);
            }
        }
    }

    fn takes_files_v2(&self, node: &NodeId) -> Result<(), String> {
        let v2 = self.files_v2.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).copied().unwrap_or(false);
        if v2 {
            Ok(())
        } else {
            Err(format!("{} runs a pill.dev from before its volumes, Quick Go-To and recent files: update this machine's pill.dev, then retry", self.name_of(node)))
        }
    }

    /// Whether `node`, a machine, said at its last welcome that it answers a
    /// read of its telemetry ([`pill_proto::wire::MACHINE_TELEMETRY_FEATURE`]).
    pub fn takes_machine_telemetry(&self, node: &NodeId) -> bool {
        self.machine_telemetry.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).copied().unwrap_or(false)
    }

    /// Whether `node` has a line to the hub now.
    pub fn has_line(&self, node: &NodeId) -> bool {
        self.outbox.connected(node)
    }

    /// Whether `node`, a machine, said at its last welcome that it reads its
    /// own skill folders for the hub ([`pill_proto::wire::HUB_SKILLS_FEATURE`]).
    pub fn takes_hub_skills(&self, node: &NodeId) -> bool {
        self.hub_skills.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).copied().unwrap_or(false)
    }

    /// Whether `node` said, at its last welcome, that it shows a path in its
    /// desktop's file manager ([`pill_proto::wire::FILES_REVEAL_FEATURE`]),
    /// and is no cloud sandbox ([`Files::note_features`]).
    pub fn can_reveal(&self, node: &NodeId) -> bool {
        self.files_reveal.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).copied().unwrap_or(false)
    }

    /// Whether `node`, connected now, catches a sign-in's return: one that
    /// says so, and is known to be a machine a person of the workspace's
    /// paired, never a cloud sandbox nor an Agent-Managed server. A return's
    /// `state` is told to no other, and to one of these only where it is the
    /// signing-in member's own ([`crate::oauth_capture`]).
    pub(crate) fn catches_oauth(&self, node: &NodeId) -> bool {
        let says = self.oauth_capture.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).copied().unwrap_or(false);
        says && self.is_marked_machine(node) && self.outbox.connected(node)
    }

    /// Every node that does ([`Files::catches_oauth`]).
    pub(crate) fn oauth_capture_nodes(&self) -> Vec<NodeId> {
        self.outbox.nodes().into_iter().filter(|node| self.catches_oauth(node)).collect()
    }

    /// Whether `node`, connected now, hands a sign-in's return to its own
    /// program that waits for it.
    pub(crate) fn takes_oauth_return(&self, node: &NodeId) -> bool {
        self.oauth_deliver.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).is_some_and(|(takes, _)| *takes) && self.outbox.connected(node)
    }

    /// Whether `node` says what came of a return it was given to hand on.
    pub(crate) fn acks_oauth_return(&self, node: &NodeId) -> bool {
        self.oauth_deliver.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).is_some_and(|(_, acks)| *acks)
    }

    /// A frame of [`crate::oauth_capture`]'s, to `node`: lost where it is
    /// away, which is then said (`false`). An order is given again as it
    /// connects; a return handed on is not.
    pub(crate) fn send_oauth_capture(&self, node: &NodeId, frame: &HubFrame) -> bool {
        self.outbox.send(node, frame)
    }

    /// Refused at once for a node that does not show paths (a headless
    /// server, a cloud sandbox, one from before), rather than waited on.
    fn takes_reveal(&self, node: &NodeId) -> Result<(), String> {
        if self.can_reveal(node) {
            Ok(())
        } else {
            Err(format!("{} can't show files in a file manager: it has no desktop, or runs a pill.dev from before (update it, then retry)", self.name_of(node)))
        }
    }

    /// What `actor` may see of threads, and the folders the projects it sees
    /// work in: its sight and the rest read whole from one state of the
    /// record, then kept for [`SCOPE_KEPT`] under that state's revision and
    /// served only while the record has taken nothing since: a compartment
    /// sealed, a thread moved or archived, any change at all, works it out
    /// again on the next call. Only for a warm or fresh find, recent files,
    /// a listing of a `threads` folder, or a node due its project folders:
    /// a find typed a key at a time asks [`Files::seen_of`] instead.
    async fn scope(&self, record: &Record, actor: &Actor) -> Result<Scope, String> {
        let caller = caller_key(actor);
        let now = Instant::now();
        let current = record.revision();
        let kept = |(k, rev, at, _): &(String, pill_proto::Revision, Instant, Scope)| *k == caller && *rev == current && now.saturating_duration_since(*at) < SCOPE_KEPT;
        if let Some((_, _, _, scope)) = self.scopes.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter().find(|entry| kept(entry)) {
            return Ok(scope.clone());
        }
        // The sight and the scope read in one state of the record, with the
        // revision of that state: never a scope worked out from an older
        // sight kept under a newer revision.
        let asker = actor.clone();
        let (rev, scope) = record
            .read(move |store| {
                use pill_record::RecordStore as _;
                let sight = match sight_in(store, &asker)? {
                    Ok(sight) => sight,
                    Err(why) => return Ok(Err(why)),
                };
                Ok(Ok((store.revision(), scope_from(store, sight.as_ref())?)))
            })
            .await
            .map_err(|err| err.to_string())??;
        let mut scopes = self.scopes.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        // A newer scope of this caller's kept meanwhile (a later read that
        // ended first) stays: this one, older, is served to this call alone.
        if scopes.iter().any(|(k, kept_at, at, _)| *k == caller && *kept_at > rev && now.saturating_duration_since(*at) < SCOPE_KEPT) {
            return Ok(scope);
        }
        // Let go of this caller's last, and of any scope the record has
        // moved past or that is too old: neither is ever served again.
        scopes.retain(|(k, kept_at, at, _)| *k != caller && *kept_at >= rev && now.saturating_duration_since(*at) < SCOPE_KEPT);
        scopes.push_back((caller, rev, now, scope.clone()));
        while scopes.len() > SCOPES_KEPT {
            scopes.pop_front();
        }
        Ok(scope)
    }

    /// Which of `named` (thread ids a node said) a thread caller sees: each
    /// looked up alone (its row, its project and compartment), as its
    /// sight would decide it, never a table read whole. `None` for the
    /// member and the hub, who see every thread.
    async fn seen_of(&self, record: &Record, actor: &Actor, named: Vec<String>) -> Result<Option<Arc<HashSet<String>>>, String> {
        // A View reads no thread's own folder, whoever's.
        if matches!(actor, Actor::Page { .. }) {
            return Ok(Some(Arc::default()));
        }
        let Actor::Thread { thread } = actor else { return Ok(None) };
        if named.is_empty() {
            return Ok(Some(Arc::default()));
        }
        let me = thread.clone();
        let seen = record
            .read(move |store| {
                let mut seen: HashSet<String> = HashSet::new();
                let Some(row) = store.find::<Thread>(me.as_str())? else { return Ok(seen) };
                let mine = crate::reach::reaching(store, &row)?;
                let held = store.assistant_held_from(&row.id)?;
                for name in named {
                    if seen.contains(&name) {
                        continue;
                    }
                    let Ok(id) = ThreadId::parse(&name) else { continue };
                    if held.contains(&id) {
                        continue;
                    }
                    if id == row.id {
                        seen.insert(name);
                        continue;
                    }
                    let Some(other) = store.find::<Thread>(id.as_str())? else { continue };
                    if pill_proto::sees_thread(&mine, &crate::reach::reaching(store, &other)?) {
                        seen.insert(name);
                    }
                }
                Ok(seen)
            })
            .await
            .map_err(|err| err.to_string())?;
        Ok(Some(Arc::new(seen)))
    }

    /// Whether `node` is due the project folders for this caller: never
    /// named to it, or named longer than [`ROOTS_RENAMED`] ago (the node
    /// lets go of folders no one named in ten minutes).
    fn roots_due(&self, node: &NodeId, actor: &Actor) -> bool {
        let named = self.roots_named.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        named.get(&(node.clone(), caller_key(actor))).is_none_or(|at| at.elapsed() >= ROOTS_RENAMED)
    }

    /// The project folders were named to `node` for this caller now.
    fn roots_given(&self, node: &NodeId, actor: &Actor) {
        let mut named = self.roots_named.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if named.len() > 1_024 {
            named.clear();
        }
        named.insert((node.clone(), caller_key(actor)), Instant::now());
    }

    fn winners(&self) -> std::sync::MutexGuard<'_, Winners> {
        self.winners.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn looked(&self) -> std::sync::MutexGuard<'_, LookedCache> {
        self.looked.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Reads a file the hub keeps that a thread names by its path on the
    /// hub, from the hub's own disk ([`Files::kept_piece`]).
    pub fn set_way(&self, way: std::sync::Weak<crate::way_in::WayIn>) {
        let _ = self.way.set(way);
    }

    /// A file a thread names that the hub keeps, read here, never on the
    /// node: by its path on the hub (its uploads folder: a file a channel
    /// brought in, named by a turn from before files were copied onto the
    /// thread's node), or by the path of the node's copy of it
    /// (`.pill/attachments/<id>/<name>`), so it opens with the node asleep
    /// or gone. Only a plain file kept under an id the thread may send
    /// ([`crate::attachments::kept_path_for`],
    /// [`crate::attachments::staged_source_for`]). `None`: neither, or a
    /// preview the node made itself, so the node's to read. Every look at
    /// the disk is off the runtime.
    async fn kept_piece(&self, thread: &ThreadId, path: &str, offset: u64, length: Option<u64>) -> Option<Result<Read, String>> {
        let way = self.way.get()?.upgrade()?;
        let stores = way.stores.get()?.clone();
        let copy = crate::attachments::staged_copy_of(path);
        let (at, asked) = (stores.clone(), path.to_owned());
        let uploads = copy.is_none() && tokio::task::spawn_blocking(move || crate::attachments::names_uploads(&at, &asked)).await.unwrap_or(false);
        if copy.is_none() && !uploads {
            return None;
        }
        // The thread and whom it sends as, in one read of the record. Read
        // for the member's own app, never the thread's own use (that is
        // `kept_names_seen`'s, held to its project): a thread of work's
        // files are the owner's here, whatever project they were carried
        // to, as `attachment.picture` shows them to him.
        let id = thread.clone();
        let sender = match way.record.read(move |store| crate::way_in::thread_sender(store, &id)).await {
            Ok(Some(crate::attachments::Sender::Work(_))) => crate::attachments::Sender::Work(None),
            Ok(Some(sender)) => sender,
            Ok(None) => return Some(Err(format!("there is no thread {thread}"))),
            Err(err) => return Some(Err(err.to_string())),
        };
        let (shown, named) = (path.to_owned(), bare_path(path).to_owned());
        let id = self.order_id("files");
        // A line that takes bytes as they are: read as they are, never put
        // in base64 to be taken out of it again.
        let raw = pill_sync::raw::takes();
        let read = tokio::task::spawn_blocking(move || {
            let found = match &copy {
                Some((attachment, name)) => crate::attachments::staged_source_for(&stores, attachment, name, &sender),
                None => crate::attachments::kept_path_for(&stores, &named, &sender),
            };
            match found {
                Ok(Some(file)) if raw => Some(Ok(kept_bytes(&id, &file, &shown, offset, length))),
                Ok(Some(file)) => Some(Ok((pill_files::read_at(&id, &file, &shown, offset, length), None))),
                Ok(None) => None,
                Err(why) => Some(Err(why)),
            }
        });
        let read = read.await.unwrap_or_else(|_| Some(Err("the file could not be read".into())))?;
        Some(read.map(|(mut piece, bytes)| {
            if let Some(bytes) = bytes {
                // Taken by the line, or (no longer in its scope) in base64 as ever.
                if let Err(bytes) = pill_sync::raw::offer(bytes) {
                    piece.base64 = Some(crate::pictures::base64_encode(&bytes));
                }
            }
            Read::Piece(piece)
        }))
    }

    /// The threads' cloud sandboxes and their links, once made: held
    /// weakly, as they hold these files through their Git accounts.
    pub fn set_sandbox_links(&self, links: &Arc<crate::sandbox_links::SandboxLinks>) {
        self.sandbox_links.set(links);
    }

    /// The cloud sandbox `thread` runs in, its own or, for a helper over
    /// another thread's link, that thread's
    /// ([`crate::sandbox_links::SandboxLinks::thread_link`]): `None` for a
    /// thread with none, or one going or gone.
    pub(crate) fn sandbox_of(&self, thread: &ThreadId) -> Option<crate::sandbox_links::ThreadSandboxLink> {
        #[cfg(test)]
        if let Some(link) = self.sandbox_stub.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(thread).cloned() {
            return Some(link);
        }
        self.sandbox_links.here()?.thread_link(thread)
    }

    /// Where `row`'s thread runs now ([`crate::sidebar_pages::RunsIn`]): by
    /// the link that runs it, where one does, never by a sandbox of its own
    /// that does not.
    pub(crate) fn runs_in_of(&self, row: &Thread) -> crate::sidebar_pages::RunsIn {
        let running = self.sandbox_links.here().and_then(|links| links.running_binding(&row.id));
        let over_link = running.is_some() || self.helps_in_sandbox(&row.id);
        let link = match running {
            Some(b) => b.kept().then_some(b.link),
            None => self.sandbox_of(&row.id).map(|sandbox| sandbox.link),
        };
        crate::sidebar_pages::RunsIn::of(row, over_link, self.has_sandbox_binding(&row.id), link)
    }

    /// Where `thread` runs now; one the record does not have, nowhere.
    pub(crate) async fn runs_in(&self, record: &Record, thread: &ThreadId) -> Result<crate::sidebar_pages::RunsIn, String> {
        let id = thread.clone();
        let row = record.read(move |store| store.find::<Thread>(id.as_str())).await.map_err(|err| err.to_string())?;
        Ok(row.map(|row| self.runs_in_of(&row)).unwrap_or_default())
    }

    /// Whether `node` is the link of the cloud sandbox `thread` runs in now
    /// ([`Files::runs_in_of`]): its own disk there, never one of the owner's
    /// machines, nor a sandbox of its own that another's link runs it beside.
    pub(crate) async fn runs_in_sandbox_at(&self, record: &Record, thread: &ThreadId, node: &NodeId) -> Result<bool, String> {
        Ok(self.sandbox_link_kept(node) && self.runs_in(record, thread).await?.link.as_ref() == Some(node))
    }

    /// Whether `link` is the link of a cloud sandbox some thread still has,
    /// awake or asleep: never one being destroyed or gone, nor any once the
    /// hub that ran the sandboxes is gone (nothing then runs there).
    pub(crate) fn sandbox_link_kept(&self, link: &NodeId) -> bool {
        #[cfg(test)]
        if self.sandbox_stub.lock().unwrap_or_else(std::sync::PoisonError::into_inner).values().any(|kept| &kept.link == link) {
            return true;
        }
        self.sandbox_links.here().is_some_and(|links| links.link_kept(link))
    }

    /// Whether `thread` has a cloud sandbox binding of its own, in any
    /// state (one going or gone too). Taken to once the hub that ran the
    /// sandboxes is gone, as it is not known.
    pub(crate) fn has_sandbox_binding(&self, thread: &ThreadId) -> bool {
        self.sandbox_links.now().map_or(true, |links| links.is_some_and(|links| links.binding(thread).is_some()))
    }

    /// Whether a cloud sandbox's link is what runs `thread` now, whatever its
    /// row says: another thread's it helps in, with a sandbox of its own or
    /// none, or its own ([`crate::sandbox_links::SandboxLinks::running_link`]).
    /// Taken to once the hub that ran the sandboxes is gone, as
    /// `helps_in_sandbox` is.
    pub(crate) fn runs_over_link(&self, thread: &ThreadId) -> bool {
        self.sandbox_links.here().is_some_and(|links| links.running_link(thread).is_some()) || self.helps_in_sandbox(thread)
    }

    /// Whether `thread` is a helper run in another thread's cloud sandbox,
    /// over its link ([`crate::sandbox_links::SandboxLinks::helps_in_sandbox`]);
    /// taken to once the hub that ran the sandboxes is gone.
    pub(crate) fn helps_in_sandbox(&self, thread: &ThreadId) -> bool {
        self.sandbox_links.now().map_or(true, |links| links.is_some_and(|links| links.helps_in_sandbox(thread)))
    }

    /// Whether the hub's links say `thread` has a cloud sandbox, in any
    /// state (one going or gone too), or helps in another thread's. For one
    /// that lives on no machine, its files are then there or nowhere.
    fn sandboxed_now(&self, thread: &ThreadId) -> bool {
        self.has_sandbox_binding(thread) || self.helps_in_sandbox(thread)
    }

    /// Whether a line to `node` (a paired machine or a sandbox's link) is
    /// open now.
    pub(crate) fn line_open(&self, node: &NodeId) -> bool {
        self.outbox.connected(node)
    }

    /// The jobs on nodes, once they are made.
    pub fn jobs(&self) -> Option<&Arc<crate::jobs::Jobs>> {
        self.jobs.get()
    }

    pub fn set_jobs(&self, jobs: Arc<crate::jobs::Jobs>) {
        let _ = self.jobs.set(jobs);
    }

    fn waiting(&self) -> std::sync::MutexGuard<'_, HashMap<(NodeId, String), Waiter>> {
        self.waiting.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// `conn` of `node` ended: whoever waits for an order bound to it
    /// ([`Files::ask_on_connection`]: a job's pull's reads, asked again
    /// once the machine is back) hears its machine went away at once
    /// ([`MACHINE_WENT_AWAY`]), never after its whole wait. Every other
    /// order (writes and actions done once, reads whose answer the node
    /// holds across a reconnect) waits on, as do those bound to a newer
    /// connection of it.
    pub fn connection_ended(&self, node: &NodeId, conn: u64) {
        self.give_up_waiters(node, |waiter| waiter.bound && waiter.sent_on == conn);
    }

    /// `node` is back on `conn` as another process than the one before it (it
    /// was updated, crashed or was started again): what was sent on an earlier
    /// connection went to a process that is gone, its answer with it. Whoever
    /// waits for one hears its machine went away at once
    /// ([`MACHINE_WENT_AWAY`]): it may have been done, or not. What went on
    /// `conn`, or on a newer one, waits on.
    pub fn node_restarted(&self, node: &NodeId, conn: u64) {
        self.give_up_waiters(node, |waiter| waiter.sent_on < conn);
        self.searching.lock().unwrap_or_else(std::sync::PoisonError::into_inner).retain(|(at, _), (sent_on, _)| at != node || *sent_on >= conn);
    }

    /// The process `link` says it is now, kept, and nothing where it says
    /// none; the one it said before.
    pub(crate) fn link_booted(&self, link: &NodeId, boot_id: Option<String>) -> Option<String> {
        let mut boots = self.link_boots.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        match boot_id {
            Some(boot_id) => boots.insert(link.clone(), boot_id),
            None => boots.remove(link),
        }
    }

    /// `node` is back on `conn`, as the process it was (one that is another
    /// was let go of first, [`Files::node_restarted`]): a handoff's orders
    /// sent before `conn` and not answered yet are sent again on it under
    /// their ids. The line that ended may have taken them, or their answers,
    /// with it, and whoever waits would wait in vain. To a node that does not
    /// do each once ([`pill_proto::wire::GIT_ORDER_REPLAY_FEATURE`]), only
    /// those that change nothing there.
    pub(crate) fn resend_unanswered(&self, node: &NodeId, conn: u64) {
        let replays = self.git_order_replay.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).copied().unwrap_or(false);
        let lost: Vec<String> = self
            .waiting()
            .iter_mut()
            .filter(|((at, _), waiter)| at == node && waiter.sent_on < conn)
            .filter_map(|(_, waiter)| {
                let text = waiter.again.as_ref().filter(|again| replays || again.only_reads)?.text.clone();
                waiter.sent_on = conn;
                Some(text)
            })
            .collect();
        for text in lost {
            // Gone again already: sent once more on the next.
            if !self.outbox.send_text_on(node, conn, text) {
                return;
            }
        }
    }

    /// Lets go of `node`'s waiters that are `gone`, unanswered.
    fn give_up_waiters(&self, node: &NodeId, gone: impl Fn(&Waiter) -> bool) {
        let gone: Vec<Waiter> = {
            let mut waiting = self.waiting();
            let keys: Vec<(NodeId, String)> = waiting.iter().filter(|((at, _), waiter)| at == node && gone(waiter)).map(|(key, _)| key.clone()).collect();
            keys.into_iter().filter_map(|key| waiting.remove(&key)).collect()
        };
        // Dropped off the lock.
        drop(gone);
    }

    /// A node's answer to an order this sent it: to whoever waits for it.
    /// An answer nobody waits for any longer, or from a node the order did
    /// not go to, is dropped.
    pub fn answered(&self, node: &NodeId, frame: NodeFrame) {
        let id = match &frame {
            NodeFrame::FolderPage(page) => page.id.clone(),
            NodeFrame::FilePiece(piece) => piece.id.clone(),
            NodeFrame::Changes(changes) => changes.id.clone(),
            NodeFrame::Rewind(rewind) => rewind.id.clone(),
            NodeFrame::Forge(said) => said.id.clone(),
            NodeFrame::ConnectionChecked(checked) => checked.id.clone(),
            NodeFrame::VaultCardFilled(filled) => filled.id.clone(),
            NodeFrame::VaultLoginFilled(filled) => filled.id.clone(),
            NodeFrame::VaultSyncProbed(probed) => probed.id.clone(),
            NodeFrame::VaultSyncBatch(batch) => batch.id.clone(),
            NodeFrame::VaultSyncPushed(pushed) => pushed.id.clone(),
            NodeFrame::VaultSyncJitFetched(fetched) => fetched.id.clone(),
            NodeFrame::ReaderRunResult(ran) => ran.id.clone(),
            NodeFrame::VolumesPage(page) => page.id.clone(),
            NodeFrame::FilesFound(found) => found.id.clone(),
            NodeFrame::RecentFilesPage(page) => page.id.clone(),
            NodeFrame::HarnessSignInState(state) => state.id.clone(),
            NodeFrame::HarnessUpdatesState(state) => state.id.clone(),
            NodeFrame::FileRevealed(shown) => shown.id.clone(),
            NodeFrame::FileStatResult(result) => result.id.clone(),
            NodeFrame::FileStageResult(result) => result.id.clone(),
            NodeFrame::FileCommitResult(result) => result.id.clone(),
            NodeFrame::FileHistoryResult(result) => result.id.clone(),
            NodeFrame::FileRestoreResult(result) => result.id.clone(),
            NodeFrame::FileStagesAborted(result) => result.id.clone(),
            NodeFrame::FileEditResult(result) => result.id.clone(),
            NodeFrame::FileMkdirResult(result) => result.id.clone(),
            NodeFrame::FileMoveResult(result) => result.id.clone(),
            NodeFrame::FileDeleteResult(result) => result.id.clone(),
            NodeFrame::IntegrationAnswer(answer) => answer.id.clone(),
            NodeFrame::PageActionResult(ran) => ran.id.clone(),
            NodeFrame::LocalSkillsDetected(found) => found.id.clone(),
            NodeFrame::MachineTelemetry(said) => said.id.clone(),
            NodeFrame::GitBundleExported(said) => said.id.clone(),
            NodeFrame::GitBundlePiece(piece) => piece.id.clone(),
            NodeFrame::GitBundleBaseChecked(checked) => checked.id.clone(),
            NodeFrame::GitBundleStaged(staged) => staged.id.clone(),
            NodeFrame::GitBundleApplied(applied) => applied.id.clone(),
            NodeFrame::GitCheckpointBranchesResult(listed) => listed.id.clone(),
            _ => return,
        };
        if let Some(waiter) = self.waiting().remove(&(node.clone(), id)) {
            let _ = waiter.to.send(frame);
        }
    }

    /// Saving files back on nodes: stat, lease, stage, commit, history,
    /// restore ([`crate::file_write::Writes`]).
    pub fn writes(&self) -> crate::file_write::Writes<'_> {
        crate::file_write::Writes { files: self, state: &self.write }
    }

    /// Whether `node` is one the hub has paired, revoked or not: never a
    /// cloud sandbox's link, come and gone with its job.
    fn is_paired(&self, node: &NodeId) -> bool {
        self.keys.nodes().iter().any(|known| &known.id == node)
    }

    /// The paired machines connected now, none revoked: never an
    /// Agent-Managed server, nor a node not known to be none.
    pub(crate) fn connected_nodes(&self) -> Vec<NodeId> {
        // Who is connected before whose they are, here and wherever both
        // are read: a mark is noted before its line is put, so one found
        // connected has its own by then.
        let connected = self.connected(&self.keys.nodes());
        let marks = self.managed_marks();
        connected.into_iter().filter(|node| is_machine(marks.get(node), true)).collect()
    }

    /// The paired nodes connected now (none revoked): a line that is
    /// closing counts as gone already.
    fn connected(&self, paired: &[crate::keys::Paired]) -> Vec<NodeId> {
        self.outbox.nodes().into_iter().filter(|node| self.outbox.connected(node) && paired.iter().any(|known| &known.id == node && !known.revoked)).collect()
    }

    /// The node an agent names, by its id or its name; else the node of a
    /// place: the connected node named like it, or, with none, the one
    /// connected node there is. Several and none named like the place:
    /// none, since the hub cannot tell which machine it is.
    pub(crate) fn node_named(&self, named: Option<&str>, place: Option<&Place>) -> Result<NodeId, String> {
        self.node_found(named, place, &[])
    }

    /// The paired nodes that are not `actor`'s to know of, connected or
    /// away: every machine its work does not reach, and every Agent-Managed
    /// server but its own project's ([`Files::withheld_away`]). What it names
    /// (a machine, or a place), and what it means naming none, is looked for
    /// among the rest alone, as if these were not paired: none is matched by
    /// its name or id, taken as the one connected, said to be away or named
    /// among those connected, nor hides one of the same name. None from the
    /// member or the hub.
    async fn unsaid(&self, record: &Record, actor: &Actor) -> Vec<NodeId> {
        let reached = match self.reachable_machines(record, actor).await {
            Ok(None) => return Vec::new(),
            Ok(Some(reached)) => reached,
            Err(_) => HashSet::new(),
        };
        let mut unsaid = Vec::new();
        for node in self.keys.nodes() {
            // A server its project's threads name by its id is judged by its
            // own mark, as its reads are.
            let managed = !matches!(self.managed_mark(&node.id), Some(ManagedMark::Machine));
            if !reached.contains(&node.id) && (!managed || self.withheld_away(record, actor, &node.id).await) {
                unsaid.push(node.id);
            }
        }
        unsaid
    }

    /// [`Files::node_named`] for `actor`, among the machines that are its to
    /// know of alone ([`Files::unsaid`]). Named by an id, any other is not
    /// there, in the same words whether one is paired as it or not.
    pub(crate) async fn node_named_for(&self, record: &Record, actor: &Actor, named: Option<&str>, place: Option<&Place>) -> Result<NodeId, String> {
        let unsaid = self.unsaid(record, actor).await;
        self.node_named_among(actor, named, place, &unsaid)
    }

    fn node_named_among(&self, actor: &Actor, named: Option<&str>, place: Option<&Place>, unsaid: &[NodeId]) -> Result<NodeId, String> {
        let named = named.map(str::trim).filter(|named| !named.is_empty());
        let found = self.node_found(named, place, unsaid);
        // An id tells nothing of itself: one not paired and one withheld
        // are refused alike.
        if let (Err(_), Some(id), Actor::Thread { .. } | Actor::Page { .. }) = (&found, named.and_then(|named| NodeId::parse(named).ok()), actor) {
            if unsaid.contains(&id) || !self.keys.nodes().iter().any(|node| node.id == id && !node.revoked) {
                return Err(NO_SUCH_MACHINE.into());
            }
        }
        found
    }

    /// [`Files::node_named`], none of `unsaid` taken as paired.
    fn node_found(&self, named: Option<&str>, place: Option<&Place>, unsaid: &[NodeId]) -> Result<NodeId, String> {
        let paired: Vec<crate::keys::Paired> = self.keys.nodes().into_iter().filter(|node| !unsaid.contains(&node.id)).collect();
        // An Agent-Managed server (or a node connected and not known to be
        // none) is found by its id alone: never by a name its agent gave
        // it, a place's, or as the one connected.
        let up = self.connected(&paired);
        let marks = self.managed_marks();
        let machine = |node: &NodeId| is_machine(marks.get(node), up.contains(node));
        let connected: Vec<NodeId> = up.iter().filter(|node| machine(node)).cloned().collect();
        if let Some(named) = named.map(str::trim).filter(|n| !n.is_empty()) {
            if let Some(node) = paired.iter().find(|node| !node.revoked && !machine(&node.id) && node.id.as_str() == named) {
                return if up.contains(&node.id) { Ok(node.id.clone()) } else { Err(away(&node.name)) };
            }
            let Some(node) = paired.iter().find(|node| !node.revoked && machine(&node.id) && (node.id.as_str() == named || node.name == named)) else {
                let mut names: Vec<String> = paired.iter().filter(|node| connected.contains(&node.id)).map(|node| node.name.clone()).collect();
                names.sort();
                // `hub` reads the hub's kept files, unless a machine goes by it.
                if !names.iter().any(|name| name.eq_ignore_ascii_case(HUB_NODE)) {
                    names.push(format!("{HUB_NODE} (the hub's kept files)"));
                }
                return Err(format!("no machine is paired as {named}; connected: {}", names.join(", ")));
            };
            return if connected.contains(&node.id) { Ok(node.id.clone()) } else { Err(away(&node.name)) };
        }
        if let Some(place) = place {
            if let Some(named) = paired.iter().find(|node| !node.revoked && machine(&node.id) && node.name == place.name) {
                return if connected.contains(&named.id) { Ok(named.id.clone()) } else { Err(away(&place.name)) };
            }
        }
        // Named by nothing: the owner's own machines alone, a cloud
        // sandbox's link (a thread's own, come and gone with its job) never
        // counted among them; only when no other is connected is one taken.
        let machines: Vec<NodeId> = connected.iter().filter(|node| !self.is_sandbox_link(node)).cloned().collect();
        let pool = if machines.is_empty() { &connected } else { &machines };
        match pool.as_slice() {
            [one] => Ok(one.clone()),
            [] => Err(match place {
                Some(place) => away(&place.name),
                None => NO_MACHINE_CONNECTED.to_owned(),
            }),
            _ => Err(MANY_CONNECTED.to_owned()),
        }
    }

    /// The machine an agent's read goes to: the one it names, by id or
    /// name ([`Files::node_named`]); else its `place`'s, by the node the
    /// place names, else the one named like it, and only that one (a place
    /// whose machine is away is said to be away, never read elsewhere);
    /// else the one of the owner's machines connected; else, several
    /// connected, the one the calling thread's work runs on (its own
    /// target, its project's, its project's discussions'), then the one on
    /// the hub's own machine (`Workspace::local_node`), each only when it
    /// is connected. One named that is away is said to be only to an actor
    /// who may know of it ([`Files::node_named_for`]).
    pub(crate) async fn node_resolved(&self, record: &Record, actor: &Actor, named: Option<&str>, place: Option<&Place>) -> Result<NodeId, String> {
        let named = named.map(str::trim).filter(|named| !named.is_empty());
        if let Some(own) = self.own_sandbox_node(record, actor, named, place).await? {
            return Ok(own);
        }
        if let (None, Some(place)) = (named, place) {
            return self.node_of_place(record, actor, place).await;
        }
        let unsaid = self.unsaid(record, actor).await;
        match self.node_named_among(actor, named, place, &unsaid) {
            Err(why) if why == MANY_CONNECTED && named.is_none() => {
                let connected: Vec<NodeId> = self.connected_nodes().into_iter().filter(|node| !unsaid.contains(node)).collect();
                self.machines_meant(record, actor).await.into_iter().find(|node| connected.contains(node)).ok_or(why)
            }
            other => other,
        }
    }

    /// [`Files::node_resolved`], refused where that is none of `machines`.
    async fn node_resolved_among(&self, record: &Record, actor: &Actor, machines: &Machines, named: Option<&str>, place: Option<&Place>) -> Result<NodeId, String> {
        self.named_among(machines, named, place)?;
        let node = self.node_resolved(record, actor, named, place).await?;
        machines.allow(&node)?;
        Ok(node)
    }

    /// [`Files::named_among`], for a read that something else may refuse
    /// before its machine is found.
    pub(crate) async fn names_one_of(&self, record: &Record, actor: &Actor, machines: &Machines, named: Option<&str>, place: Option<&pill_proto::PlaceId>) -> Result<(), String> {
        if *machines == Machines::Any {
            return Ok(());
        }
        self.named_among(machines, named, find_place(record, actor, place).await?.as_ref())
    }

    /// Refuses the machine a read names (by its id or its name, else by a
    /// place) where it is none of `machines`, before it is said whether it is
    /// away. What it names by nothing, or by a name no machine has, is
    /// weighed once it is found.
    fn named_among(&self, machines: &Machines, named: Option<&str>, place: Option<&Place>) -> Result<(), String> {
        machines.allow_some()?;
        if *machines == Machines::Any {
            return Ok(());
        }
        let paired = |by: &str| self.keys.nodes().into_iter().find(|node| !node.revoked && (node.id.as_str() == by || node.name == by)).map(|node| node.id);
        let node = match (named.map(str::trim).filter(|named| !named.is_empty()), place) {
            (Some(named), _) => paired(named),
            (None, Some(place)) => place.node.clone().or_else(|| paired(&place.name)),
            (None, None) => None,
        };
        node.map_or(Ok(()), |node| machines.allow(&node))
    }

    /// The cloud sandbox an agent's use of files goes to
    /// ([`Files::node_resolved`]) when a thread that runs in one now, its
    /// own or the one it helps in ([`Files::runs_in_of`]), names no machine
    /// and no place, or names that sandbox's link by id (as a read's answer
    /// gave it): there, over its link, never on the owner's machines
    /// unasked. Its link away, or none while it is said to run in one
    /// ([`runs_in_sandbox`]): [`SANDBOX_AWAY`]. `None` for any other,
    /// routed as ever: a thread that moved to a machine (its sandbox kept,
    /// should it come back) reads where it runs now, one in an Isolated VM
    /// has no sandbox; a link is never found by a name, nor by another
    /// thread ([`Files::node_named`]).
    async fn own_sandbox_node(&self, record: &Record, actor: &Actor, named: Option<&str>, place: Option<&Place>) -> Result<Option<NodeId>, String> {
        let Actor::Thread { thread } = actor else { return Ok(None) };
        if place.is_some() || self.names_hub(named) {
            return Ok(None);
        }
        // A name that is no sandbox's link: the owner's machines'.
        if named.is_some_and(|named| !NodeId::parse(named).is_ok_and(|link| self.sandbox_link_kept(&link))) {
            return Ok(None);
        }
        let id = thread.clone();
        let row = record
            .read_fast(move |store| {
                let Some(row) = store.find::<Thread>(id.as_str())? else { return Ok(None) };
                if crate::file_write::runs_in_vm(store, &row)? {
                    return Ok(None);
                }
                let said = runs_in_sandbox(store, &row)?;
                Ok(Some((row, said)))
            })
            .await
            .map_err(|err| err.to_string())?;
        let Some((row, said)) = row else { return Ok(None) };
        let runs = self.runs_in_of(&row);
        // The link of another's, or of one of its own it does not run in now.
        if named.is_some_and(|named| runs.link.as_ref().is_none_or(|link| named != link.as_str())) {
            return Ok(None);
        }
        if !runs.sandbox && !said {
            return Ok(None);
        }
        match runs.link {
            Some(link) if self.outbox.connected(&link) => Ok(Some(link)),
            _ => Err(SANDBOX_AWAY.into()),
        }
    }

    /// The machine a place reads on: the node it names, else the paired one
    /// named like it, connected; never another. A server away that is not
    /// `actor`'s to know of is none named like it ([`Files::unsaid`]).
    async fn node_of_place(&self, record: &Record, actor: &Actor, place: &Place) -> Result<NodeId, String> {
        let unsaid = self.unsaid(record, actor).await;
        let paired = self.keys.nodes();
        let up = self.connected(&paired);
        let marks = self.managed_marks();
        let machine = |node: &NodeId| is_machine(marks.get(node), up.contains(node));
        if let Some(node) = &place.node {
            if unsaid.contains(node) {
                return Err(NO_SUCH_MACHINE.into());
            }
            return if up.contains(node) && machine(node) { Ok(node.clone()) } else { Err(away(&place.name)) };
        }
        match paired.into_iter().find(|node| !node.revoked && machine(&node.id) && node.name == place.name && !unsaid.contains(&node.id)) {
            Some(node) if up.contains(&node.id) => Ok(node.id),
            Some(_) => Err(away(&place.name)),
            None => Err(format!("{} names no paired machine: name the `node`", place.name)),
        }
    }

    /// The machines an agent means when it names none, in order: those
    /// the calling thread's work runs on (its own target, its project's,
    /// its project's discussions'), then the hub's own machine's.
    async fn machines_meant(&self, record: &Record, actor: &Actor) -> Vec<NodeId> {
        let thread = match actor {
            Actor::Thread { thread } => Some(thread.clone()),
            _ => None,
        };
        let targets = record
            .read(move |store| {
                let mut targets: Vec<Option<pill_proto::targets::ExecTarget>> = Vec::new();
                if let Some(row) = match &thread {
                    Some(thread) => store.find::<Thread>(thread.as_str())?,
                    None => None,
                } {
                    targets.push(row.target.clone());
                    if let Some(project) = &row.project {
                        if let Some(project) = store.find::<Project>(project.as_str())? {
                            targets.push(project.target.clone());
                            targets.push(project.discussion_target.clone());
                        }
                    }
                }
                let local = store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)?.and_then(|ws| ws.local_node);
                Ok((targets, local))
            })
            .await;
        let Ok((targets, local)) = targets else { return Vec::new() };
        let mut out: Vec<NodeId> = Vec::new();
        for target in targets.into_iter().flatten() {
            if let pill_proto::targets::ExecTarget::Node { node } | pill_proto::targets::ExecTarget::Vm { node } = target {
                if !out.contains(&node) {
                    out.push(node);
                }
            }
        }
        if let Some(local) = local.filter(|local| !out.contains(local)) {
            out.push(local);
        }
        out
    }

    /// Where a member's own read goes ([`Files::read`]): the machine he
    /// names; else the one a thread runs on (`thread_node`), else its
    /// place's (the node the place names, or the one named like it); else
    /// the one machine connected. Several connected and none of those: a
    /// file a thread names is looked for on all of them
    /// ([`Route::AskAll`]); a folder asks him to choose. A machine named
    /// that is not connected is offline: never read on another instead.
    /// None of `unsaid` ([`Files::unsaid`]) is found by a place's name.
    fn member_route(&self, named: Option<&NodeId>, thread_node: Option<&NodeId>, place: Option<&Place>, for_thread: bool, unsaid: &[NodeId]) -> Result<Route, String> {
        let paired: Vec<crate::keys::Paired> = self.keys.nodes().into_iter().filter(|node| !unsaid.contains(&node.id) || Some(&node.id) == thread_node).collect();
        let connected = self.connected(&paired);
        let marks = self.managed_marks();
        let (paired, connected) = machines_only(paired, connected, &marks, named, thread_node);
        member_route(named, thread_node, place, for_thread, &paired, &connected)
    }

    /// Reads what a member asked for (his own client: the file explorer, a
    /// file in a thread) on the machine it is on ([`Files::member_route`]);
    /// a file the hub keeps that a thread names by its path on the hub,
    /// here ([`Files::kept_piece`]). All the machines are his, so the read
    /// is a member's own (`unrestricted`): anything the node's user may
    /// read, no folder a project sends needed. The page or piece names the
    /// machine that answered. An agent's read of a paired machine is the
    /// same kind ([`Files::agent_read`]); of the hub, its kept files alone.
    ///
    /// On a member's line that takes a file's bytes as they are
    /// ([`pill_sync::raw::takes`]), a piece's bytes are offered to it
    /// ([`pill_sync::raw::offer`]) and the piece leaves its `base64` out: a
    /// kept file's are read as they are and never put in base64 at all; a
    /// machine's (base64 on the node's link) are decoded once, here. Up to
    /// a node's 1 MiB a piece, so a pill.link block of [`RELAY_BLOCK`] comes
    /// in one round trip. Any other caller gets the piece as ever.
    pub async fn read(&self, record: &Record, wanted: Wanted) -> Result<Read, String> {
        self.read_on_any_of(record, wanted, &Machines::Any).await
    }

    /// [`Files::read`], on one of `machines` alone: where it would go to
    /// any other, or be looked for on several, it is refused with nothing
    /// asked of them. A file the hub keeps is its own.
    pub(crate) async fn read_on_any_of(&self, record: &Record, wanted: Wanted, machines: &Machines) -> Result<Read, String> {
        let mut read = self.read_any(record, wanted, machines).await;
        if let Ok(Read::Piece(piece)) = &mut read {
            offer_piece_bytes(piece);
        }
        read
    }

    /// [`Files::read`] as `member` may: an owner reads any path on any
    /// machine. Another member reads only what the hub keeps for a thread
    /// (a file sent in it, by the path the thread names it by:
    /// [`Files::kept_piece`]), and no machine is asked for anything else.
    pub async fn read_as(&self, record: &Record, member: &pill_proto::MemberId, wanted: Wanted) -> Result<Read, String> {
        let actor = Actor::Member { member: member.clone() };
        let machines = Machines::Any.owners(record, &actor).await?;
        self.read_on_any_of(record, wanted, &machines).await
    }

    async fn read_any(&self, record: &Record, wanted: Wanted, machines: &Machines) -> Result<Read, String> {
        if let Wanted::File { thread: Some(thread), path, offset, length, .. } = &wanted {
            if let Some(read) = self.kept_piece(thread, path, *offset, *length).await {
                return read;
            }
        }
        let (named, place, project, thread) = match &wanted {
            Wanted::Folder { node, place, project, .. } => (node.clone(), place.clone(), project.clone(), None),
            Wanted::File { node, place, project, thread, .. } => (node.clone(), place.clone(), project.clone(), thread.clone()),
            _ => return Err("not a folder or a file".into()),
        };
        // The thread's machine, place and folder, and its project: rows
        // looked up by id, never a table read whole, on the record's own
        // readers for look-ups ([`Record::read_fast`]), so a file never
        // waits behind a long read. A thread's is kept a short while
        // ([`LookedCache`]): an Ask's images all look up the same thread.
        // With no thread or place named the record holds nothing the route
        // needs, so it is not read here at all.
        let looked_key: Option<LookedKey> = thread.clone().map(|id| (id, place.clone(), project.clone()));
        let cached = looked_key.as_ref().and_then(|key| self.looked().get(key, Instant::now()));
        let looked = match cached {
            Some(looked) => looked,
            None if thread.is_some() || place.is_some() => {
                let of = thread.clone();
                let looked = record
                    .read_fast(move |store| {
                        let row = match &of {
                            Some(id) => Some(store.find::<Thread>(id.as_str())?.ok_or_else(|| pill_record::StoreError::Other(format!("there is no thread {id}")))?),
                            None => None,
                        };
                        let at = row.as_ref().and_then(|t| t.place.clone()).or(place);
                        let place = match &at {
                            Some(id) => store.find::<Place>(id.as_str())?,
                            None => None,
                        };
                        let project = row.as_ref().map_or(project, |t| t.project.clone());
                        let works = row.as_ref().and_then(|t| t.folder.clone());
                        // The folder the record says it works in, whatever it is: a
                        // member's read is held to no folder.
                        let folder = works.clone().filter(|f| !f.trim().is_empty());
                        let in_sandbox = match &row {
                            Some(t) => runs_in_sandbox(store, t)?,
                            None => false,
                        };
                        let place_named = row.as_ref().is_none_or(|t| t.place.is_none()) && place.is_some();
                        Ok(Looked { thread_node: row.and_then(|t| t.node), place, project, folder, works, in_sandbox, place_named })
                    })
                    .await
                    .map_err(|err| err.to_string())?;
                if let Some(key) = &looked_key {
                    self.looked().put(key.clone(), looked.clone(), Instant::now());
                }
                looked
            }
            None => Looked { project, ..Looked::default() },
        };
        // A picture a thread's reply named, kept once its turn ended
        // ([`crate::reply_media`]): read from what was kept should its
        // machine be away or the file gone.
        let kept_read = match &wanted {
            Wanted::File { thread: Some(thread), path, offset, length, .. } if crate::reply_media::is_picture_name(path) => Some((thread.clone(), path.clone(), *offset, *length, [looked.folder.clone(), looked.works.clone()].into_iter().flatten().collect::<Vec<String>>())),
            _ => None,
        };
        let read = self.read_looked(record, wanted, named, thread, looked, machines).await;
        // A read that failed may have gone by a stale look-up (the thread
        // moved, its place changed): the next one looks again.
        let failed = match &read {
            Err(_) => true,
            Ok(Read::Piece(piece)) => piece.error.is_some(),
            Ok(Read::Page(page)) => page.error.is_some(),
        };
        if failed {
            if let Some(key) = &looked_key {
                self.looked().forget(key);
            }
            // Only a machine away or a file gone, however it was said (a
            // refusal, a machine with one connected whose file is gone);
            // never a read refused for where it is or who asks, but a member's
            // who is no owner: the thread is theirs to read, and so is what
            // was kept of its replies, though its machine is not.
            let gone = match &read {
                Err(_) if *machines == Machines::OwnersAlone => true,
                Err(why) => fallback_eligible_error(why),
                Ok(Read::Piece(piece)) => piece.error.as_deref().is_some_and(fallback_eligible_error),
                Ok(Read::Page(_)) => false,
            };
            if let Some((thread, path, offset, length, mut folders)) = kept_read.filter(|_| gone) {
                if let Some(workspace) = self.sandbox_of(&thread).and_then(|sb| sb.workspace) {
                    folders.push(workspace);
                }
                if let Some(kept) = self.kept_reply_image(&thread, &path, offset, length, &folders).await {
                    return Ok(kept);
                }
            }
        }
        read
    }

    /// A picture `thread`'s reply named by `path`, read from the file the
    /// hub kept of it once its turn ended
    /// ([`crate::transcripts::Transcripts::kept_image_for_thread`]), when
    /// it is a plain file in the uploads folder kept under an id the
    /// thread's sender may send ([`crate::attachments::may_send`]): a
    /// contact's conversation never reads another's. `None`: none kept, or
    /// not this thread's to read.
    async fn kept_reply_image(&self, thread: &ThreadId, path: &str, offset: u64, length: Option<u64>, folders: &[String]) -> Option<Read> {
        let way = self.way.get()?.upgrade()?;
        let stores = way.stores.get()?.clone();
        let keys = crate::reply_media::lookup_keys(path, folders);
        if keys.is_empty() {
            return None;
        }
        let (transcripts, id) = (way.transcripts.clone(), thread.clone());
        let att = tokio::task::spawn_blocking(move || keys.iter().find_map(|key| transcripts.kept_image_for_thread(&id, key).ok().flatten())).await.ok()??;
        // Whom it sends as, read for the member's own app (as
        // `kept_piece` reads it): a thread of work's kept pictures are the
        // owner's whatever project it was carried to or moved to since; a
        // contact's conversation still reads only its contact's own.
        let of = thread.clone();
        let sender = match way.record.read(move |store| crate::way_in::thread_sender(store, &of)).await.ok()?? {
            crate::attachments::Sender::Work(_) => crate::attachments::Sender::Work(None),
            sender => sender,
        };
        let (order, shown) = (self.order_id("files"), path.to_owned());
        let raw = pill_sync::raw::takes();
        let read = tokio::task::spawn_blocking(move || {
            if !crate::attachments::may_send(&stores.uploads, &att, &sender) {
                return None;
            }
            let meta = crate::attachments::recall(&stores.uploads, &att)?;
            if meta.runs_at.is_some() {
                return None;
            }
            let file = std::path::PathBuf::from(&meta.path);
            let inside = std::fs::symlink_metadata(&file).is_ok_and(|found| found.file_type().is_file())
                && match (std::fs::canonicalize(&file), std::fs::canonicalize(&stores.uploads)) {
                    (Ok(file), Ok(root)) => file.starts_with(&root),
                    _ => false,
                };
            if !inside {
                return None;
            }
            Some(if raw { kept_bytes(&order, &file, &shown, offset, length) } else { (pill_files::read_at(&order, &file, &shown, offset, length), None) })
        })
        .await
        .ok()??;
        let (mut piece, bytes) = read;
        if piece.error.is_some() {
            return None;
        }
        if let Some(bytes) = bytes {
            if let Err(bytes) = pill_sync::raw::offer(bytes) {
                piece.base64 = Some(crate::pictures::base64_encode(&bytes));
            }
        }
        Some(Read::Piece(piece))
    }

    /// The rest of [`Files::read`], once the thread, place and project it
    /// names are looked up: routed to a machine, and read there.
    async fn read_looked(&self, record: &Record, wanted: Wanted, named: Option<NodeId>, thread: Option<ThreadId>, looked: Looked, machines: &Machines) -> Result<Read, String> {
        let Looked { thread_node, place, project, folder, works, in_sandbox, place_named } = looked;
        // The machine named, or the thread's or the place's own: refused
        // before it is said whether it is away.
        machines.allow_some()?;
        if let Some(node) = named.as_ref().or(thread_node.as_ref()).or(place.as_ref().and_then(|place| place.node.as_ref())) {
            machines.allow(node)?;
        }
        let for_thread = matches!(&wanted, Wanted::File { thread: Some(_), .. });
        // A place the member names himself, for a thread at none: read
        // there, as he asked, whatever the thread runs in.
        let at_named_place = place_named && named.is_none();
        // A thread in a cloud sandbox (its own, or a helper over its
        // parent's link), with no machine of its own: its file is read on
        // its sandbox's link, connected or not ([`Files::sandbox_of`]).
        let thread_sandbox = match (&thread_node, &thread) {
            (None, Some(id)) if for_thread && !at_named_place => {
                // The hub that ran the sandboxes gone, it may run in one:
                // never read on another machine in its stead.
                self.sandbox_links.now()?;
                self.sandbox_of(id)
            }
            _ => None,
        };
        // Its file is read in its sandbox alone: with no link to it now
        // (asleep, not made yet, going or gone, or one the record still
        // says it runs in, [`runs_in_sandbox`]), the read fails as away,
        // never sent to the owner's machines unasked.
        let sandboxed = for_thread && thread_node.is_none() && !at_named_place && (in_sandbox || thread.as_ref().is_some_and(|id| thread_sandbox.is_some() || self.sandboxed_now(id)));
        let link_connected = thread_sandbox.as_ref().is_some_and(|sb| self.outbox.connected(&sb.link));
        // A path not absolute is in the folder it works in there, for
        // every piece alike while its link is connected, whichever machine
        // answers: a later piece reads the very file the first did.
        let sandbox_workspace = thread_sandbox.as_ref().filter(|_| link_connected).and_then(|sb| sb.workspace.clone());
        let folder = folder.or_else(|| sandbox_workspace.clone());
        // A file of a thread with no machine of its own, named by path:
        // its pieces all come from the machine that answered its first.
        let unpinned = match &wanted {
            Wanted::File { thread: Some(thread), path, offset, .. } if named.is_none() && thread_node.is_none() => Some(((thread.clone(), path.clone()), *offset)),
            _ => None,
        };
        let is_link = |node: &NodeId| thread_sandbox.as_ref().is_some_and(|sb| &sb.link == node);
        // A machine named (or that answered the first piece) that is no
        // paired one, for a thread in a sandbox: a link of a sandbox since
        // gone or replaced, away as its sandbox is.
        let stale_link = |node: &NodeId| sandboxed && !self.is_paired(node);
        let route = match &named {
            // A sandbox's link is no paired machine: named, it is read on
            // only for its own thread's file (a later piece names the
            // machine that answered the first), never a folder, nor another
            // thread's. Its link away, the read fails, never sent elsewhere.
            Some(node) if is_link(node) => {
                if !link_connected {
                    return Err(SANDBOX_AWAY.into());
                }
                Route::One(node.clone())
            }
            Some(node) if stale_link(node) => return Err(SANDBOX_AWAY.into()),
            Some(_) => self.member_route(named.as_ref(), thread_node.as_ref(), place.as_ref(), for_thread, &[])?,
            None => {
                let winner = match &unpinned {
                    Some((key, offset)) if *offset > 0 => self.winners().get(key, Instant::now()),
                    _ => None,
                };
                match (winner, &thread_sandbox) {
                    (Some(winner), _) if is_link(&winner) => {
                        if !link_connected {
                            return Err(SANDBOX_AWAY.into());
                        }
                        Route::One(winner)
                    }
                    (Some(winner), _) if stale_link(&winner) => return Err(SANDBOX_AWAY.into()),
                    (Some(winner), _) => self.member_route(Some(&winner), None, None, true, &[])?,
                    (None, Some(sb)) if link_connected => sandbox_route(&sb.link, self.connected_nodes()),
                    (None, _) if sandboxed => return Err(SANDBOX_AWAY.into()),
                    (None, _) => self.member_route(None, thread_node.as_ref(), place.as_ref(), for_thread, &[])?,
                }
            }
        };
        match (&route, machines) {
            (_, Machines::Any) => {}
            (Route::One(node), _) => machines.allow(node)?,
            // Looked for on several: never on the hub's own alone.
            (Route::AskAll(_) | Route::PlaceThenAll(..), Machines::HubsOwn(_)) => return Err(pill_record::DEVICE_ONLY.into()),
            (_, Machines::OwnersAlone) => return Err(crate::registry::MACHINES_OWNER_ONLY.into()),
        }
        // The folders a restricted read is held to: only a machine from
        // before `unrestricted` reads inside them (`files_v2` is newer), so
        // they are worked out (every project, thread and item looked
        // through) only when the read may go to one.
        let within = if self.route_reads_unrestricted(&route) {
            Vec::new()
        } else {
            record
                .read(move |store| {
                    let mut within = match &thread {
                        Some(id) => {
                            let mut within = thread_folders(store, id, None)?;
                            let line = match store.find::<Thread>(id.as_str())? {
                                Some(row) => seen_workspace_lineage(store, &row)?,
                                None => vec![id.to_string()],
                            };
                            if let Some(folder) = works_in_line(works.as_deref(), &line).filter(|f| !within.contains(f)) {
                                within.push(folder);
                            }
                            if let Some(folder) = sandbox_workspace.as_ref().filter(|f| !within.contains(f)) {
                                within.push(folder.clone());
                            }
                            within
                        }
                        None => Vec::new(),
                    };
                    for path in project_folders(store, project.as_ref())? {
                        if !within.contains(&path) {
                            within.push(path);
                        }
                    }
                    Ok(within)
                })
                .await
                .map_err(|err| err.to_string())?
        };
        let order = move |id: String| match wanted.clone() {
            Wanted::Folder { path, after, limit, .. } => HubFrame::ListFolder(ListFolder { id, path, within: within.clone(), after, limit, unrestricted: true, allowed_threads: None, ..ListFolder::default() }),
            Wanted::File { path, offset, length, thread, .. } => {
                // A path that is not absolute is in the folder the thread works in, when the record names it; else
                // the node puts it in the folder it gave the thread of its own.
                let path = match &folder {
                    Some(folder) if thread.is_some() => in_folder(&path, folder),
                    _ => path,
                };
                HubFrame::ReadFile(ReadFile { id, path, within: within.clone(), offset, length, thread, unrestricted: true, allowed_threads: None, ..ReadFile::default() })
            }
            _ => unreachable!("only a folder or a file is routed"),
        };
        let read = match route {
            Route::One(node) => self.read_on(node, &order).await,
            Route::AskAll(nodes) => self.first_with(nodes, &order, Vec::new()).await,
            // The place's machine first; a file it does not have is looked
            // for on the others.
            Route::PlaceThenAll(node, rest) => match self.read_on(node.clone(), &order).await? {
                Read::Piece(piece) if piece.error.is_some() => {
                    // Never a link's raw id: the sandbox is the thread's.
                    let at = if is_link(&node) { "the thread's sandbox".to_owned() } else { self.name_of(&node) };
                    let said = format!("{at}: {}", piece.error.unwrap_or_default());
                    self.first_with(rest, &order, vec![said]).await
                }
                read => Ok(read),
            },
        };
        // Its first piece read: the machine that answered keeps the rest.
        if let (Some((key, 0)), Ok(Read::Piece(piece))) = (&unpinned, &read) {
            if let (None, Some(node)) = (&piece.error, &piece.node) {
                self.winners().put(key.clone(), node.clone(), Instant::now());
            }
        }
        read
    }

    /// Whether every machine `route` may read on reads unrestricted
    /// (`files_v2`), so no folder needs naming. None to go to, or any one
    /// from before `files_v2`: read as before, its folders named.
    fn route_reads_unrestricted(&self, route: &Route) -> bool {
        let v2 = self.files_v2.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let is_v2 = |node: &NodeId| v2.get(node).copied().unwrap_or(false);
        match route {
            Route::One(node) => is_v2(node),
            Route::AskAll(nodes) => !nodes.is_empty() && nodes.iter().all(is_v2),
            Route::PlaceThenAll(node, rest) => is_v2(node) && rest.iter().all(is_v2),
        }
    }

    /// A member's own read on one machine, the answer naming it.
    async fn read_on(&self, node: NodeId, order: &impl Fn(String) -> HubFrame) -> Result<Read, String> {
        let id = self.order_id("files");
        match self.ask(&node, id.clone(), order(id)).await? {
            NodeFrame::FolderPage(mut page) => {
                page.node = Some(node);
                page.withheld = false;
                Ok(Read::Page(page))
            }
            NodeFrame::FilePiece(mut piece) => {
                piece.node = Some(node);
                Ok(Read::Piece(piece))
            }
            _ => Err(MACHINE_WENT_AWAY.into()),
        }
    }

    /// A paired machine's name, or its id when it has none.
    pub(crate) fn name_of(&self, node: &NodeId) -> String {
        self.keys.nodes().into_iter().find(|known| &known.id == node).map_or_else(|| node.to_string(), |known| known.name)
    }

    /// A file a thread names, looked for on every machine in `nodes` at
    /// once, each given [`ASK_ALL`] to answer: the first piece read without
    /// an error is the answer, naming its machine. None has it: what each
    /// said, after what was `missed` already.
    async fn first_with(&self, nodes: Vec<NodeId>, order: &impl Fn(String) -> HubFrame, mut missed: Vec<String>) -> Result<Read, String> {
        use futures_util::stream::{FuturesUnordered, StreamExt};
        let paired = self.keys.nodes();
        let name_of = |node: &NodeId| paired.iter().find(|known| &known.id == node).map_or_else(|| node.to_string(), |known| known.name.clone());
        let mut path = String::new();
        let mut asked: FuturesUnordered<_> = nodes
            .into_iter()
            .map(|node| {
                let id = self.order_id("files");
                let frame = order(id.clone());
                if let HubFrame::ReadFile(read) = &frame {
                    path.clone_from(&read.path);
                }
                async move {
                    let got = self.ask_within(&node, id, frame, ASK_ALL).await;
                    (node, got)
                }
            })
            .collect();
        while let Some((node, got)) = asked.next().await {
            match got {
                Ok(NodeFrame::FilePiece(mut piece)) if piece.error.is_none() => {
                    piece.node = Some(node);
                    return Ok(Read::Piece(piece));
                }
                Ok(NodeFrame::FilePiece(piece)) => missed.push(format!("{}: {}", name_of(&node), piece.error.unwrap_or_default())),
                Ok(_) => missed.push(format!("{}: the machine answered something else", name_of(&node))),
                Err(why) => missed.push(format!("{}: {why}", name_of(&node))),
            }
        }
        missed.sort();
        Err(format!("{path} is on none of the connected machines ({})", missed.join("; ")))
    }

    /// An agent's read of files on a connected node, or on the hub's own
    /// machine (`node: "hub"`), for `files.list_on_node` and
    /// `files.read_from_node`. Every machine is the owner's, so the member,
    /// the hub and every thread of his (a project's, Hive's, a worker's, his
    /// own assistant's) read any path at once, as a member's own read does
    /// (`unrestricted`): no task's paths, no folder a project sends, and no
    /// ask. A contact's conversation reads nothing here: the owner's
    /// machines are never theirs to look at.
    ///
    /// A View ([`Actor::Page`]) is held to more: a script an agent wrote runs
    /// in it while the member looks on, so what he may read is not what it
    /// may. It reads under every wall a thread's read is held to (Pill's own
    /// data, keys and logins, the machines its work reaches, the hub's kept
    /// files, a `.env` asked first), and only in its project's folders and
    /// those the machine's owner let it read (`folder_access`,
    /// `sidebar_page.allow_paths`), links followed there. Why a read is
    /// refused names no machine.
    pub async fn agent_read(&self, record: &Record, way: Option<&crate::way_in::WayIn>, actor: &Actor, name: &str, args: Value) -> Result<Value, String> {
        self.agent_read_with(record, way, actor, &Machines::Any, name, args, None).await
    }

    /// [`Files::agent_read`], on one of `machines` alone (or of the hub's
    /// kept files). `once`, for a caller that reads one file in several
    /// (`files_save_from_node`), holds what the member said yes to, so he is
    /// asked for the file whole, never for each piece.
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn agent_read_with(&self, record: &Record, way: Option<&crate::way_in::WayIn>, actor: &Actor, machines: &Machines, name: &str, args: Value, once: Option<&mut Option<HostGrant>>) -> Result<Value, String> {
        let args = if args.is_null() { json!({}) } else { args };
        let shape = |err: serde_json::Error| format!("the arguments of `{name}`: {err}");
        // Who reads: never a contact's conversation, nor a caller that is
        // no member, hub or thread. Checked before anything else, any
        // machine asked or any argument read.
        may_read_files(way, actor).await?;
        // A View lists folders and reads files, nothing else of a machine:
        // never a search, its disks, or a window opened there.
        if matches!(actor, Actor::Page { .. }) && !matches!(name, "files.list_on_node" | "files.read_from_node") {
            return Err(format!("a View does not make `{name}`"));
        }
        // A thread in an Isolated VM reads no machine outside it, however
        // the machine is named, or not: what looks at a machine alone is
        // refused here, a listing and a read below unless of the hub's own
        // kept files.
        let in_vm = crate::file_write::actor_in_vm(record, actor).await?;
        if in_vm && !matches!(name, "files.list_on_node" | "files.read_from_node") {
            return Err(VM_READS_NO_MACHINE.into());
        }
        if matches!(name, "files.volumes" | "files.find" | "files.recent") {
            return self.node_files(record, actor, machines, name, args).await;
        }
        if name == "files.grep" {
            return Box::pin(self.grep(record, actor, machines, args)).await;
        }
        if name == "files.reveal" {
            let asked: NodeRevealArgs = crate::tool_args::from_args(args).map_err(shape)?;
            return self.reveal(record, actor, machines, asked).await;
        }
        let (node, place, path, order) = match name {
            "files.list_on_node" => {
                let asked: NodeListArgs = crate::tool_args::from_args(args).map_err(shape)?;
                let tree = Tree {
                    depth: asked.depth.map(|depth| depth.clamp(1, pill_proto::NODE_TREE_DEPTH_MOST)),
                    glob: checked_glob(asked.glob)?,
                    include_hidden: asked.include_hidden,
                    include_ignored: asked.include_ignored,
                };
                let by_default = if tree.deep() { pill_proto::NODE_TREE_LIMIT } else { pill_proto::NODE_LIST_MOST };
                let limit = asked.limit.unwrap_or(by_default).clamp(1, pill_proto::NODE_LIST_MOST);
                (asked.node, asked.place, asked.path, Order::List { after: asked.after, limit, tree })
            }
            "files.read_from_node" => {
                let asked: NodeReadArgs = crate::tool_args::from_args(args).map_err(shape)?;
                // A read by lines asked wrongly is refused before any machine is.
                if let Some(why) = asked.lines_refused() {
                    return Err(why);
                }
                let length = asked.length.unwrap_or(pill_proto::NODE_READ_MOST).clamp(1, pill_proto::NODE_READ_MOST);
                let lines = asked.by_lines().then_some(LineArgs { start: asked.start_line, end: asked.end_line, tail: asked.tail_lines, numbers: asked.line_numbers });
                (asked.node, asked.place, asked.path, Order::Read { offset: asked.offset, length, lines })
            }
            other => return Err(format!("`{other}` is not a read of files on a node")),
        };
        if in_vm && !self.names_hub(node.as_deref()) {
            return Err(VM_READS_NO_MACHINE.into());
        }
        let path = agent_path(&path)?;
        // A place named is one the record has and the caller sees, whatever
        // else is named: checked before the hub's own kept files are read,
        // so `node: "hub"` tells nothing of a place across a sealed wall.
        let found = find_place(record, actor, place.as_ref()).await?;
        let id = self.order_id("files");
        // The hub itself: the files it keeps (its uploads), read here, off
        // the runtime; nothing else of its machine (its keys, its record).
        if self.names_hub(node.as_deref()) {
            if matches!(&order, Order::List { tree, .. } if tree.deep()) {
                return Err("the hub's kept files are listed one folder at a time: leave `depth` out".into());
            }
            let stores = way
                .and_then(|w| w.stores.get().cloned())
                .or_else(|| self.way.get().and_then(std::sync::Weak::upgrade).and_then(|w| w.stores.get().cloned()))
                .ok_or("the hub keeps no files yet")?;
            // A thread reads only the kept files it may use, by their own
            // folders ([`Files::read_kept_walled`]); the member and the hub
            // any.
            if let Actor::Page { page, .. } = actor {
                let held = way.is_none().then(|| self.way.get().and_then(std::sync::Weak::upgrade)).flatten();
                let Some(way) = way.or(held.as_deref()) else { return Err(kept_missing(&path)) };
                let Some(view) = view_row(record, page).await? else { return Err(VIEW_GONE.into()) };
                return Box::pin(self.read_kept_walled(way, KeptReader::View(view.project), stores.uploads.clone(), path, id, order)).await;
            }
            if let Actor::Thread { thread } = actor {
                let held = way.is_none().then(|| self.way.get().and_then(std::sync::Weak::upgrade)).flatten();
                let Some(way) = way.or(held.as_deref()) else { return Err(kept_missing(&path)) };
                return Box::pin(self.read_kept_walled(way, KeptReader::Thread(thread), stores.uploads.clone(), path, id, order)).await;
            }
            // An upload's bare name is pointed at `attachment_file` only
            // for a caller that may call it; looked up only for a path
            // not full, so a full path's read costs no more.
            let attachment_file = kept_relative(&path) && offers_attachment_file(record, actor).await;
            let read = tokio::task::spawn_blocking(move || read_kept(&stores.uploads, &path, id, order, attachment_file));
            return match tokio::time::timeout(ANSWER, read).await {
                Ok(Ok(read)) => read,
                Ok(Err(_)) => Err("the hub's read stopped".into()),
                Err(_) => Err("the hub took too long to answer".into()),
            };
        }
        // A thread's read is held to the walls of sealed compartments: a
        // thread's own folder it does not see is refused here, before any
        // machine is asked, in the same words whether that thread is sealed
        // or was never there; the node holds the rest to the threads named
        // ([`Files::walls_for`]).
        let mut walls = match actor {
            Actor::Thread { .. } | Actor::Page { .. } => Some(Box::pin(self.piece_walls_of(record, actor.clone(), &path, matches!(order, Order::List { .. }))).await?),
            _ => None,
        };
        // A View is told why, never which machines there are: not the names
        // of those connected, nor of one that is away.
        let node = match actor {
            Actor::Page { page, member } => self.view_machine(record, page, member, machines, node.as_deref(), found.as_ref().map(|place| &place.id)).await?,
            _ => self.node_resolved_among(record, actor, machines, node.as_deref(), found.as_ref()).await?,
        };
        self.managed_read_ok(record, actor, &node).await?;
        // Outside the folders it is allowed there: refused before the member
        // is asked anything of it, and looked at again once he answered.
        match &order {
            Order::Read { .. } => Box::pin(self.held_to(record, actor, &node, &[&path])).await?,
            Order::List { .. } => Box::pin(self.held_to_list(record, actor, &node, &path)).await?,
        };
        // Asked of the member first, where its approvals or the file say so.
        match once {
            Some(held) => {
                if !held.as_ref().is_some_and(|grant| grant.node == node && grant.path == path) {
                    let asked = self.confirm_host_file(record, actor, HostOp::Save, &node, &[&path], "").await?;
                    *held = Some(HostGrant { node: node.clone(), path: path.clone(), asked });
                }
            }
            None => self.confirm_host_file_access(record, actor, if matches!(order, Order::List { .. }) { HostOp::List } else { HostOp::Read }, &node, &[&path]).await?,
        }
        if let Some(walls) = &mut walls {
            walls.node = Some(node.clone());
        }
        // Held again just before the order is made, should the record have
        // moved while the machine was looked for ([`Files::allowed_now`]).
        let allowed = Box::pin(self.allowed_now(record, &mut walls)).await?;
        let asked = path.clone();
        // Under fine-grained folder access: a file is read only in the
        // folders the thread is allowed there; a folder is listed anywhere,
        // its folders alone outside them.
        let held = match &order {
            Order::Read { .. } => Box::pin(self.held_to(record, actor, &node, &[&path])).await?,
            Order::List { .. } => Box::pin(self.held_to_list(record, actor, &node, &path)).await?,
        };
        // A node from before agent reads lists one level at a time, and
        // reads by bytes alone: a read by lines is cut here from its pieces.
        let current = self.takes_agent_reads(&node);
        let mut glob_here = None;
        let frame = match order {
            // A View's folders are held by the machine itself: one that
            // reads by pieces here, or lists a level at a time, is not asked.
            _ if !current && matches!(actor, Actor::Page { .. }) => return Err(VIEW_OLD_MACHINE.into()),
            Order::List { tree, .. } if tree.deep() && !current => return Err(needs_update(&self.name_of(&node), "listings more than one level deep")),
            Order::List { after, limit, tree } => {
                if !current {
                    glob_here = tree.glob.clone();
                }
                let mut order = tree.order(id.clone(), path, after, limit, allowed);
                if let Some(held) = &held {
                    order.folders_only = true;
                    order.within = held.roots.clone();
                    order.thread = held.thread.clone();
                }
                HubFrame::ListFolder(order)
            }
            Order::Read { length, lines: Some(lines), .. } if !current => {
                let piece = Box::pin(self.lines_by_pieces(record, &node, path, walls, lines, length)).await?;
                return Ok(json!({ "node": node, "piece": piece }));
            }
            Order::Read { offset, length, lines } => {
                let mut order = read_order(id.clone(), path, offset, length, lines, allowed);
                hold_read(&mut order, held.as_ref());
                HubFrame::ReadFile(order)
            }
        };
        match self.ask(&node, id, frame).await? {
            NodeFrame::FolderPage(mut page) => {
                if let Some(why) = &page.error {
                    return Err(with_hint(why, page.failure.hint.as_deref()));
                }
                // That a key or a login was left out is the hub's to know,
                // where it copies a folder whole ([`Files::input_list`]).
                page.withheld = false;
                // Held again here, for a node from before the walls.
                if matches!(actor, Actor::Thread { .. } | Actor::Page { .. }) {
                    Box::pin(self.wall_page(record, actor, &asked, &mut page)).await?;
                }
                // A node from before globs: its page kept to the glob here.
                if let Some(glob) = glob_here.as_deref().map(pill_files::glob::Glob::new).transpose()? {
                    page.entries.retain(|entry| glob.matches(&entry.name));
                }
                let folders_only = match &held {
                    Some(held) => folders_alone(held, &mut page)?,
                    None => false,
                };
                // The folder led out of a View's folders (a link): a thread
                // is told the folders there, a View nothing.
                if let Some(held) = held.as_ref().filter(|held| folders_only && held.thread.is_none()) {
                    return Err(held.refusal(&asked));
                }
                let mut said = json!({ "page": page });
                // A View named the machine by its name; its id it is never
                // told.
                if !matches!(actor, Actor::Page { .. }) {
                    said["node"] = json!(node);
                }
                if folders_only {
                    said["folders_only"] = json!(true);
                }
                Ok(said)
            }
            NodeFrame::FilePiece(piece) => match &piece.error {
                Some(why) => {
                    let why = with_hint(why, piece.failure.hint.as_deref());
                    Err(match &held {
                        Some(held) => held.said(&asked, why),
                        None => why,
                    })
                }
                None if matches!(actor, Actor::Page { .. }) => Ok(json!({ "piece": piece })),
                None => Ok(json!({ "node": node, "piece": piece })),
            },
            _ => Err("the machine answered something else".into()),
        }
    }

    /// The threads whose own folders in a node's state (`threads`,
    /// `sandbox-packs`) a thread's read of `path` may reach there
    /// ([`pill_proto::wire::ReadFile::allowed_threads`]): those `path`
    /// names, once each is seen ([`Files::seen_of`]; one not seen, sealed or
    /// never there, refused in the same words, [`thread_dir_missing`]); for
    /// a listing of a `threads` folder itself, every thread it sees; for any
    /// other path, its own alone, with no read of the record. A View
    /// (`thread`: none) has no folder of its own there and sees no
    /// thread's, so its list is empty and any path into one is refused.
    pub(crate) async fn walls_for(&self, record: &Record, actor: &Actor, thread: Option<&ThreadId>, path: &str, list: bool) -> Result<Vec<String>, String> {
        // Pill's own data by its shape, before anything else and with no
        // read of the record: refused in the words of a missing file, for
        // a node from before the walls too ([`names_pill_data`]).
        if names_pill_data(path) || self.names_own_hub_data(path) {
            return Err(thread_dir_missing(path));
        }
        let named = thread_dir_ids(path);
        let seen = if named.is_empty() { None } else { self.seen_of(record, actor, named.clone()).await? };
        if named.iter().any(|named| !seen.as_deref().is_some_and(|seen| seen.contains(named))) {
            return Err(thread_dir_missing(path));
        }
        // A key or a login of the machine's user, by its name: refused here,
        // whichever pill.dev that machine runs, before it is asked and with
        // nothing asked of the member. The SSH folder is listed, its public
        // keys alone.
        if pill_proto::node_files::host_read(path) == HostRead::Never && !(list && pill_proto::node_files::is_ssh_folder(path)) {
            return Err(pill_proto::node_files::host_never_read(path));
        }
        if !named.is_empty() {
            let mut allowed = named;
            if let Some(thread) = thread.filter(|thread| !allowed.iter().any(|t| t == thread.as_str())) {
                allowed.push(thread.to_string());
            }
            return Ok(allowed);
        }
        if thread.is_none() {
            return if is_threads_parent_dir(path) { Err(thread_dir_missing(path)) } else { Ok(Vec::new()) };
        }
        if list && is_threads_parent_dir(path) {
            let scope = self.scope(record, actor).await?;
            let mut allowed: Vec<String> = scope.seen.as_deref().map(|seen| seen.iter().cloned().collect()).unwrap_or_default();
            if let Some(thread) = thread.filter(|thread| !allowed.iter().any(|t| t == thread.as_str())) {
                allowed.push(thread.to_string());
            }
            allowed.sort();
            return Ok(allowed);
        }
        Ok(thread.map(ToString::to_string).into_iter().collect())
    }

    /// A thread's walls on a read of `path` ([`Files::walls_for`]), with the
    /// record's revision read before they were worked out: what a read in
    /// pieces holds its first piece to ([`Files::allowed_now`]).
    async fn piece_walls(&self, record: &Record, thread: &ThreadId, path: &str, list: bool) -> Result<PieceWalls, String> {
        self.piece_walls_of(record, Actor::Thread { thread: thread.clone() }, path, list).await
    }

    /// [`Files::piece_walls`], for a thread or a View.
    async fn piece_walls_of(&self, record: &Record, actor: Actor, path: &str, list: bool) -> Result<PieceWalls, String> {
        let rev = record.revision();
        let allowed = Box::pin(self.walls_for(record, &actor, actor.thread(), path, list)).await?;
        Ok(PieceWalls { actor, path: path.to_owned(), list, rev, allowed, node: None })
    }

    /// The threads the next piece of a read may reach: those worked out
    /// for the read while the record has taken nothing since, else worked
    /// out again ([`Files::walls_for`]), so a compartment sealed or a
    /// thread moved mid-read refuses the next piece before the machine is
    /// asked for it, in the words of one never there. `None` for a read
    /// held to no walls (the member's, the hub's, a contact's own).
    async fn allowed_now(&self, record: &Record, walls: &mut Option<PieceWalls>) -> Result<Option<Vec<String>>, String> {
        let Some(walls) = walls else { return Ok(None) };
        // Read before the walls are worked out: a change landing meanwhile
        // leaves them older than the record, worked out again next piece.
        let rev = record.revision();
        if rev != walls.rev {
            walls.allowed = Box::pin(self.walls_for(record, &walls.actor, walls.actor.thread(), &walls.path, walls.list)).await?;
            // Its machine too: one that no longer reaches the thread's work
            // reads no further piece.
            if let Some(node) = &walls.node {
                self.managed_read_ok(record, &walls.actor, node).await?;
            }
            walls.rev = rev;
        }
        Ok(Some(walls.allowed.clone()))
    }

    /// Whether `path` names this hub's own data ([`HubDataWalls`]), once
    /// the hub keeps files at all. By the path's shape alone, whichever
    /// machine it is asked of: a node elsewhere keeping a folder of the same
    /// path is held to it too.
    fn names_own_hub_data(&self, path: &str) -> bool {
        self.own_hub_data_walls().is_some_and(|walls| walls.matches(path))
    }

    /// This hub's own data ([`HubDataWalls`]), its folders resolved the
    /// first time it is asked for once the way in keeps files, and kept.
    fn own_hub_data_walls(&self) -> Option<&HubDataWalls> {
        if let Some(walls) = self.hub_data_walls.get() {
            return Some(walls);
        }
        let way = self.way.get().and_then(std::sync::Weak::upgrade)?;
        let stores = way.stores.get()?;
        Some(self.hub_data_walls.get_or_init(|| HubDataWalls::of(&stores.uploads)))
    }

    /// A page a node listed for a thread, held to the walls again
    /// ([`Files::walls_for`]) by the folder it resolved to, for a node from
    /// before them: a thread's own folder it does not see refused as one
    /// not there, and a `threads` folder's entries of threads it does not
    /// see left out, `after` never one of them.
    async fn wall_page(&self, record: &Record, actor: &Actor, asked: &str, page: &mut pill_proto::wire::FolderPage) -> Result<(), String> {
        if names_pill_data(&page.path) || self.names_own_hub_data(&page.path) {
            return Err(thread_dir_missing(asked));
        }
        if pill_proto::node_files::host_read(&page.path) == HostRead::Never && !pill_proto::node_files::is_ssh_folder(&page.path) {
            return Err(pill_proto::node_files::host_never_read(asked));
        }
        let named = thread_dir_ids(&page.path);
        if !named.is_empty() {
            let seen = self.seen_of(record, actor, named.clone()).await?.unwrap_or_default();
            if named.iter().any(|named| !seen.contains(named)) {
                return Err(thread_dir_missing(asked));
            }
        }
        // A listing a few levels deep: each entry held to the walls by its
        // whole path, before the threads folder's own entries are. One
        // level deep, any folder but a `threads` one: Pill's own data
        // listed beside the user's (`.pill` in the home folder) left out by
        // its shape. Its entries add no thread's own folder to the one the
        // page lies in, held above, so no record is read for them.
        let deep = page.entries.iter().any(|entry| entry.name.contains('/'));
        if deep || (!page.entries.is_empty() && !is_threads_parent_dir(&page.path)) {
            let names: Vec<String> = page.entries.iter().map(|entry| entry.name.clone()).collect();
            let mut kept = if deep { Box::pin(self.walled_below(record, actor, &page.path, &names)).await? } else { self.walled_by_shape(&page.path, &names) };
            // A public key is a plain file of its own, never a link that
            // goes by a public key's name.
            let base = page.path.trim_end_matches(['/', '\\']).to_owned();
            for (keep, entry) in kept.iter_mut().zip(&page.entries) {
                if entry.kind != pill_proto::wire::FileKind::File && pill_proto::node_files::host_read(&format!("{base}/{}", entry.name)) == HostRead::PublicKey {
                    *keep = false;
                }
            }
            let mut at = 0;
            page.entries.retain(|_| {
                at += 1;
                kept[at - 1]
            });
            // Where the next page starts is never a name left out: the last
            // one kept, which the next page goes on after all the same.
            // None kept at all: the listing ends here, said to be cut short.
            if kept.iter().any(|keep| !keep) && page.after.is_some() {
                page.after = page.entries.last().map(|entry| entry.name.clone());
                if page.after.is_none() {
                    page.truncated = Some(true);
                }
            }
        }
        if is_threads_parent_dir(&page.path) {
            let names: Vec<String> = page.entries.iter().filter_map(|entry| thread_id_ci(&entry.name)).collect();
            if !names.is_empty() {
                let seen = self.seen_of(record, actor, names).await?.unwrap_or_default();
                let hidden = |name: &str| thread_id_ci(name).is_some_and(|id| !seen.contains(&id));
                page.entries.retain(|entry| !hidden(&entry.name));
                if page.after.as_deref().is_some_and(hidden) {
                    page.after = page.entries.last().map(|entry| entry.name.clone());
                }
            }
        }
        Ok(())
    }

    /// `node: "hub"` for a thread: only a kept file it may use
    /// ([`crate::deliverables::kept_seen`], as a message, a deliverable or
    /// a wiki's picture would use it), by its own folder
    /// (`<uploads>/<xx>/<sha>`) or its path (`<uploads>/<xx>/<sha>/<name>`):
    /// never the uploads folder itself, its index or lists, a two-letter
    /// folder, nor a name another file of the same content was kept under
    /// for someone else. Anything else is refused in the same words
    /// whether it is there or not ([`kept_missing`]).
    /// A View's the same, by the files its project's work may use
    /// ([`crate::deliverables::kept_seen_by_view`]).
    async fn read_kept_walled(&self, way: &crate::way_in::WayIn, reader: KeptReader<'_>, uploads: std::path::PathBuf, path: String, id: String, order: Order) -> Result<Value, String> {
        let list = matches!(order, Order::List { .. });
        // A path not full names `attachment_file` only to a thread that
        // may call it ([`kept_relative_hint`]); looked up for it alone, so
        // a full path's read costs no more.
        let (attachment_file, scope) = match reader {
            KeptReader::Thread(thread) => {
                let actor = Actor::Thread { thread: thread.clone() };
                let attachment_file = kept_relative(&path) && offers_attachment_file(&way.record, &actor).await;
                let sender = way.sender_of(&actor).await;
                let project = crate::deliverables::kept_project(way, thread, &sender, crate::deliverables::KeptTarget::None).await;
                (attachment_file, KeptScope::Thread { thread: thread.clone(), sender, project })
            }
            KeptReader::View(project) => (false, KeptScope::View { project }),
        };
        let blocking = |work: Box<dyn FnOnce() -> Result<KeptLook, String> + Send>| async move {
            match tokio::time::timeout(ANSWER, tokio::task::spawn_blocking(work)).await {
                Ok(Ok(found)) => found,
                Ok(Err(_)) => Err("the hub's read stopped".to_owned()),
                Err(_) => Err("the hub took too long to answer".to_owned()),
            }
        };
        let (dir, named) = (uploads.clone(), path.clone());
        let look = blocking(Box::new(move || kept_look(&dir, &named, list, false, attachment_file))).await?;
        let mut names = self.kept_names_seen(way, &scope, &look).await;
        let look = if names.is_empty() {
            // A preview's own folder: its file is listed under the
            // original's content, so looked for among what is kept.
            let (dir, named) = (uploads.clone(), path.clone());
            let look = blocking(Box::new(move || kept_look(&dir, &named, list, true, attachment_file))).await?;
            names = self.kept_names_seen(way, &scope, &look).await;
            look
        } else {
            look
        };
        if names.is_empty() {
            return Err(kept_missing(&path));
        }
        let resolved = look.resolved.to_string_lossy().into_owned();
        let shown = path.clone();
        let read = tokio::task::spawn_blocking(move || match order {
            Order::List { after, limit, tree } => {
                // Names another file of the same content was kept under for
                // someone else are left out before the page is cut, so no
                // page, `limit` or `after` tells of one; so are those its
                // glob does not match.
                let glob = tree.glob.as_deref().map(pill_files::glob::Glob::new).transpose()?;
                let order = ListFolder { id, path: resolved, within: Vec::new(), after, limit: Some(limit), unrestricted: true, allowed_threads: None, ..ListFolder::default() };
                let page = pill_files::list_unrestricted_filtering(&order, |name| !names.contains(name) || glob.as_ref().is_some_and(|glob| !glob.matches(name)));
                if let Some(why) = page.error {
                    return Err(why);
                }
                Ok(json!({ "node": HUB_NODE, "page": page }))
            }
            Order::Read { offset, length, lines } => {
                let piece = pill_files::read_unrestricted(&read_order(id, resolved.clone(), offset, length, lines, None));
                match piece.error {
                    // A file it may use read by lines (one not text, a line
                    // past what is looked through): said as it is, of the
                    // path as it was asked, never where the hub keeps it.
                    Some(why) if lines.is_some() && why.starts_with(&resolved) => Err(format!("{shown}{}", &why[resolved.len()..])),
                    Some(_) => Err(kept_missing(&shown)),
                    None => Ok(json!({ "node": HUB_NODE, "piece": piece })),
                }
            }
        });
        match tokio::time::timeout(ANSWER, read).await {
            Ok(Ok(read)) => read,
            Ok(Err(_)) => Err("the hub's read stopped".into()),
            Err(_) => Err("the hub took too long to answer".into()),
        }
    }

    /// The names in a kept folder ([`KeptLook`]) of the files kept under ids
    /// a thread may use ([`crate::deliverables::kept_seen`]), or a View.
    async fn kept_names_seen(&self, way: &crate::way_in::WayIn, scope: &KeptScope, look: &KeptLook) -> HashSet<String> {
        if look.found.is_empty() {
            return HashSet::new();
        }
        let ids: Vec<pill_proto::AttachmentId> = look.found.iter().map(|(id, _)| id.clone()).collect();
        let seen = match scope {
            KeptScope::Thread { thread, sender, project } => crate::deliverables::kept_seen(way, thread, sender.clone(), ids, project.clone()).await,
            KeptScope::View { project } => crate::deliverables::kept_seen_by_view(way, project.clone(), ids).await,
        };
        look.found.iter().filter(|(id, _)| seen.contains(id)).flat_map(|(_, names)| names.iter().cloned()).collect()
    }

    /// The node a read of its volumes or files names: by id or name, else
    /// its place's, else the one connected. Never the hub's own machine,
    /// whose files are its kept ones alone. A place named is one the record
    /// has and `actor` sees ([`find_place`]), checked before anything else.
    /// Asked of the member first, where the caller's approvals say so (`op`,
    /// of `paths`).
    #[allow(clippy::too_many_arguments)]
    async fn node_of(&self, record: &Record, actor: &Actor, machines: &Machines, named: Option<&str>, place: Option<&pill_proto::PlaceId>, op: HostOp, paths: &[&str]) -> Result<NodeId, String> {
        let found = find_place(record, actor, place).await?;
        if self.names_hub(named) {
            return Err("the hub's own machine has no volumes or index here: name a connected machine".into());
        }
        let node = self.node_resolved_among(record, actor, machines, named, found.as_ref()).await?;
        self.managed_read_ok(record, actor, &node).await?;
        self.confirm_host_file_access(record, actor, op, &node, paths).await?;
        Ok(node)
    }

    /// Which of `names` (paths from `base`, as a node said them: a deep
    /// listing's entries, a search's matches) a thread may be told of, held
    /// to the walls again here for a node from before them: none in Pill's
    /// own data, none in a thread's own folder it does not see.
    async fn walled_below(&self, record: &Record, actor: &Actor, base: &str, names: &[String]) -> Result<Vec<bool>, String> {
        let full = |name: &str| format!("{}/{}", base.trim_end_matches(['/', '\\']), name);
        let mut kept = self.walled_by_shape(base, names);
        let mut ids: Vec<String> = Vec::new();
        for name in names {
            for id in thread_dir_ids(&full(name)) {
                if !ids.contains(&id) {
                    ids.push(id);
                }
            }
        }
        if !ids.is_empty() {
            let seen = self.seen_of(record, actor, ids).await?.unwrap_or_default();
            for (keep, name) in kept.iter_mut().zip(names) {
                if thread_dir_ids(&full(name)).iter().any(|id| !seen.contains(id)) {
                    *keep = false;
                }
            }
        }
        Ok(kept)
    }

    /// Which of `names` (paths from `base`) a thread may be told of by
    /// their shape alone, with no read of the record: none in Pill's own
    /// data ([`names_pill_data`]), none in this hub's ([`Files::names_own_hub_data`]),
    /// and no key nor login of the machine's user (its SSH folder is named).
    fn walled_by_shape(&self, base: &str, names: &[String]) -> Vec<bool> {
        let base = base.trim_end_matches(['/', '\\']);
        let hub = self.own_hub_data_walls();
        names
            .iter()
            .map(|name| {
                let full = format!("{base}/{name}");
                let key = pill_proto::node_files::host_read(&full) == HostRead::Never && !pill_proto::node_files::is_ssh_folder(&full);
                !key && !names_pill_data(&full) && !hub.is_some_and(|hub| hub.matches(&full))
            })
            .collect()
    }

    /// A read by lines of a file on a node from before agent reads: its
    /// pieces read by bytes (the walls held there as for any read), and
    /// the lines cut from them here as the node would
    /// ([`pill_files::lines`]): a range from as much of the file's start
    /// as [`LINES_BY_PIECES_MOST`] holds, a tail from its last `most` bytes.
    /// A thread's `walls` are held before each piece ([`Files::allowed_now`]):
    /// sight lost mid-read refuses the next piece before it is asked for.
    async fn lines_by_pieces(&self, record: &Record, node: &NodeId, path: String, mut walls: Option<PieceWalls>, lines: LineArgs, most: u64) -> Result<pill_proto::wire::FilePiece, String> {
        let wanted = pill_files::lines::Lines::checked(lines.start, lines.end, lines.tail, lines.numbers, 0, Some(most))?;
        let piece_at = |offset: u64, length: u64, allowed: Option<Vec<String>>| {
            let id = self.order_id("files");
            let order = HubFrame::ReadFile(ReadFile { id: id.clone(), path: path.clone(), offset, length: Some(length), unrestricted: true, allowed_threads: allowed, ..ReadFile::default() });
            async move {
                match self.ask(node, id, order).await? {
                    NodeFrame::FilePiece(piece) => match &piece.error {
                        Some(why) => Err(with_hint(why, piece.failure.hint.as_deref())),
                        None => {
                            let bytes = match (&piece.text, &piece.base64) {
                                (Some(text), _) => text.as_bytes().to_vec(),
                                (None, Some(b64)) => crate::pictures::base64_decode(b64)?,
                                (None, None) => Vec::new(),
                            };
                            Ok((bytes, piece))
                        }
                    },
                    _ => Err("the machine answered something else".to_owned()),
                }
            }
        };
        let step = pill_proto::NODE_READ_MOST;
        let (first, said) = piece_at(0, step, Box::pin(self.allowed_now(record, &mut walls)).await?).await?;
        let size = said.size;
        let mut out = pill_proto::wire::FilePiece { id: said.id.clone(), path: said.path.clone(), size, ..pill_proto::wire::FilePiece::default() };
        let cut = if wanted.tail.is_some() {
            let from = size.saturating_sub(most);
            let bytes = if from == 0 && first.len() as u64 >= size { first } else { piece_at(from, most, Box::pin(self.allowed_now(record, &mut walls)).await?).await?.0 };
            pill_files::lines::tail(&bytes, from, None, &wanted)
        } else {
            let end = wanted.end.unwrap_or(u32::MAX);
            let mut bytes = first;
            // Read on until the lines asked for are all there, the file
            // ends, or as much as is read for this is.
            let start = wanted.start.unwrap_or(1);
            while (bytes.len() as u64) < size && (bytes.len() as u64) < LINES_BY_PIECES_MOST && !lines_held(&bytes, start, end, most) {
                let allowed = Box::pin(self.allowed_now(record, &mut walls)).await?;
                let (more, said) = piece_at(bytes.len() as u64, step, allowed).await?;
                if more.is_empty() || said.length == 0 {
                    break;
                }
                bytes.extend_from_slice(&more);
            }
            let to_end = bytes.len() as u64 >= size;
            let total = to_end.then(|| pill_files::lines::count(&bytes));
            pill_files::lines::range(&bytes, 0, 1, to_end, total, &wanted)
        }
        .map_err(|why| format!("{}: {why}", out.path))?;
        cut.into_piece(&mut out);
        Ok(out)
    }

    /// `files.grep`: a folder on a node searched as ripgrep searches, as an
    /// agent's own read (`unrestricted`) held to the walls of the sealed
    /// compartments a thread may not see: refused before any machine is
    /// asked for a thread's own folder it does not see, held there by the
    /// node, and every match held again here ([`Files::walled_below`]). A
    /// node from before agent reads is never asked: it would search with
    /// no walls (it is told to update). Waited on for [`GREP_WAIT`] at most,
    /// then stopped, what it found given.
    async fn grep(&self, record: &Record, actor: &Actor, machines: &Machines, args: Value) -> Result<Value, String> {
        let asked: pill_proto::NodeGrepArgs = crate::tool_args::from_args(args).map_err(|err| format!("the arguments of `files.grep`: {err}"))?;
        if asked.query.is_empty() || asked.query.chars().count() > pill_proto::GREP_QUERY_CHARS_MOST || asked.query.chars().any(|c| c == '\n' || c == '\r' || c == '\0') {
            return Err(format!("a query is one line of 1 to {} characters", pill_proto::GREP_QUERY_CHARS_MOST));
        }
        let path = agent_path(&asked.path)?;
        let glob = checked_glob(asked.glob)?;
        let found = find_place(record, actor, asked.place.as_ref()).await?;
        if self.names_hub(asked.node.as_deref()) {
            return Err("the hub's kept files are not searched: name a connected machine, or read a kept file by its path".into());
        }
        let mut walls = match actor {
            Actor::Thread { thread } => {
                // Listed, never searched.
                if pill_proto::node_files::is_ssh_folder(&path) {
                    return Err(pill_proto::node_files::host_never_read(&path));
                }
                Some(Box::pin(self.piece_walls(record, thread, &path, true)).await?)
            }
            _ => None,
        };
        let node = self.node_resolved_among(record, actor, machines, asked.node.as_deref(), found.as_ref()).await?;
        self.managed_read_ok(record, actor, &node).await?;
        // Under fine-grained folder access: only in the folders the thread
        // is allowed there, before the member is asked anything of another,
        // and again below, once he answered.
        Box::pin(self.held_to(record, actor, &node, &[&path])).await?;
        self.confirm_host_file_access(record, actor, HostOp::Grep, &node, &[&path, &asked.query]).await?;
        if let Some(walls) = &mut walls {
            walls.node = Some(node.clone());
        }
        let allowed = Box::pin(self.allowed_now(record, &mut walls)).await?;
        if !self.takes_agent_reads(&node) {
            return Err(needs_update(&self.name_of(&node), "searches of its files"));
        }
        let held = Box::pin(self.held_to(record, actor, &node, &[&path])).await?;
        let limit = asked.limit.unwrap_or(pill_proto::GREP_LIMIT).clamp(1, pill_proto::GREP_LIMIT_MOST);
        let what = match asked.what.unwrap_or_default() {
            pill_proto::GrepWhat::Contents => pill_proto::wire::SearchWhat::Contents,
            pill_proto::GrepWhat::Names => pill_proto::wire::SearchWhat::Names,
        };
        // One more than asked: whether there were more is known. Its id is
        // the one its wait is kept under (`start_search`).
        let order = pill_proto::wire::SearchFiles {
            folder: path.clone(),
            query: asked.query.clone(),
            what,
            regex: asked.regex,
            case: asked.case_sensitive,
            limit: Some(limit + 1),
            unrestricted: held.is_none(),
            within: held.as_ref().map(|held| held.roots.clone()).unwrap_or_default(),
            thread: held.as_ref().and_then(|held| held.thread.clone()),
            allowed_threads: allowed,
            glob,
            context_lines: asked.context_lines.map(|n| n.min(pill_proto::wire::SEARCH_CONTEXT_MOST)).filter(|n| *n > 0),
            ..pill_proto::wire::SearchFiles::default()
        };
        let (mut found_rx, waiting) = self.start_search(&node)?;
        let order = pill_proto::wire::SearchFiles { id: waiting.key.1.clone(), ..order };
        if !self.outbox.send_on(&node, waiting.conn, &HubFrame::SearchFiles(order)) {
            return Err(MACHINE_WENT_AWAY.into());
        }
        let mut matches: Vec<pill_proto::wire::FileMatch> = Vec::new();
        let deadline = tokio::time::Instant::now() + GREP_WAIT;
        let mut end: Option<pill_proto::wire::SearchEnd> = None;
        let mut timed_out = false;
        loop {
            match tokio::time::timeout_at(deadline, found_rx.recv()).await {
                Ok(Some(frame)) => {
                    // Never more held than may be given, however many come.
                    matches.extend(frame.matches.into_iter().take((limit as usize + 1).saturating_sub(matches.len())));
                    if frame.end.is_some() {
                        end = frame.end;
                        waiting.ended();
                        break;
                    }
                }
                // Let go as its machine restarted: no search there to stop.
                Ok(None) => {
                    waiting.ended();
                    return Err(MACHINE_WENT_AWAY.into());
                }
                // Stopped on the machine as the wait is let go (`Searching`).
                Err(_) => {
                    timed_out = true;
                    break;
                }
            }
        }
        drop(waiting);
        if let Some(why) = end.as_ref().and_then(|end| end.error.clone()) {
            return Err(match &held {
                Some(held) => held.said(&path, why),
                None => why,
            });
        }
        let folder = end.as_ref().and_then(|end| end.folder.clone()).unwrap_or_else(|| path.clone());
        if matches!(actor, Actor::Thread { .. }) && !matches.is_empty() {
            let names: Vec<String> = matches.iter().map(|m| m.path.clone()).collect();
            let kept = Box::pin(self.walled_below(record, actor, &folder, &names)).await?;
            let base = folder.trim_end_matches(['/', '\\']);
            let mut at = 0;
            matches.retain(|found| {
                at += 1;
                // Nor a line of a project's `.env`, which is read only once
                // the member said so.
                kept[at - 1] && pill_proto::node_files::host_read(&format!("{base}/{}", found.path)) == HostRead::Open
            });
        }
        let end = end.unwrap_or_default();
        let mut truncated = timed_out || end.limited || matches.len() > limit as usize;
        matches.truncate(limit as usize);
        // Never more than [`GREP_BYTES_MOST`] of matches given back.
        let mut bytes = 0usize;
        let fits = matches
            .iter()
            .take_while(|m| {
                bytes += serde_json::to_vec(m).map_or(usize::MAX / 2, |said| said.len());
                bytes <= GREP_BYTES_MOST
            })
            .count();
        if fits < matches.len() {
            matches.truncate(fits);
            truncated = true;
        }
        Ok(json!({
            "node": node,
            "path": folder,
            "matches": matches,
            "truncated": truncated,
            "timed_out": timed_out,
            // The matches the machine counted before it stopped: at most one
            // more than `limit`, so a lower bound when `truncated`.
            "total_matches": end.matches.max(matches.len() as u64),
            "files_searched": end.files,
            "ms": end.ms,
        }))
    }

    /// `files.volumes`, `files.find` and `files.recent`: asked of the node,
    /// and what it says of threads' own folders held to what the caller
    /// may see ([`crate::reads::Sight`]) before it is answered.
    async fn node_files(&self, record: &Record, actor: &Actor, machines: &Machines, name: &str, args: Value) -> Result<Value, String> {
        let shape = |err: serde_json::Error| format!("the arguments of `{name}`: {err}");
        let id = self.order_id("files");
        match name {
            "files.volumes" => {
                let asked: NodeVolumesArgs = crate::tool_args::from_args(args).map_err(shape)?;
                let node = self.node_of(record, actor, machines, asked.node.as_deref(), asked.place.as_ref(), HostOp::Volumes, &[]).await?;
                self.takes_files_v2(&node)?;
                match self.ask(&node, id.clone(), HubFrame::ListVolumes(ListVolumes { id, fresh: asked.fresh })).await? {
                    NodeFrame::VolumesPage(page) => match page.error {
                        Some(why) => Err(why),
                        None => Ok(json!({ "node": node, "os": page.os, "can_reveal": self.can_reveal(&node), "home": page.home, "volumes": page.volumes, "volumes_rev": page.volumes_rev, "refreshed_at": page.refreshed_at })),
                    },
                    _ => Err("the machine answered something else".into()),
                }
            }
            "files.find" => {
                let asked: NodeFindArgs = crate::tool_args::from_args(args).map_err(shape)?;
                let query = asked.query.trim().to_owned();
                if query.chars().count() > FIND_QUERY_CHARS_MOST || query.chars().any(char::is_control) {
                    return Err(format!("a query is one line of at most {FIND_QUERY_CHARS_MOST} characters"));
                }
                let root = match asked.root.as_deref().map(str::trim).filter(|r| !r.is_empty()) {
                    Some(root) => Some(agent_path(root)?),
                    None => None,
                };
                // What it looks for, too, where that names a key or a login:
                // refused before the member is asked anything.
                if let Actor::Thread { .. } = actor {
                    if let Some(never) = root.iter().chain(std::iter::once(&query)).find(|named| pill_proto::node_files::host_read(named) == HostRead::Never) {
                        return Err(pill_proto::node_files::host_never_read(never));
                    }
                }
                let node = self.node_of(record, actor, machines, asked.node.as_deref(), asked.place.as_ref(), HostOp::Find, &[&query]).await?;
                self.takes_files_v2(&node)?;
                // A warm or fresh find, or a node due them: the project
                // folders, and what the caller sees, read whole. A key typed:
                // neither; only the threads the answer names are looked up.
                let due = query.is_empty() || asked.fresh || self.roots_due(&node, actor);
                let scope = if due { Some(self.scope(record, actor).await?) } else { None };
                let roots = match &scope {
                    Some(scope) => {
                        self.roots_given(&node, actor);
                        scope.roots.to_vec()
                    }
                    None => Vec::new(),
                };
                let limit = asked.limit.unwrap_or(pill_proto::FIND_LIMIT).clamp(1, pill_proto::FIND_LIMIT_MOST);
                // Under fine-grained folder access files outside the
                // thread's folders are left out of the answer: as many as
                // may be are asked for, so those left out crowd none out.
                let held = Box::pin(self.held_on(record, actor, &node)).await?;
                let most = if held.is_some() { pill_proto::FIND_LIMIT_MOST } else { limit };
                let order = FindFiles { id: id.clone(), query, volume: asked.volume, root, kind: asked.kind, include_hidden: asked.include_hidden, limit: Some(most), fresh: asked.fresh, roots };
                match self.ask(&node, id, HubFrame::FindFiles(order)).await? {
                    NodeFrame::FilesFound(mut found) => {
                        if let Some(why) = found.error {
                            return Err(why);
                        }
                        // What it sees, as it is now the machine has answered
                        // (a fresh find takes seconds): a compartment sealed
                        // meanwhile is held here too; the scope kept, if the
                        // record has not moved.
                        let seen = match scope {
                            Some(_) => self.scope(record, actor).await?.seen,
                            None => self.seen_of(record, actor, threads_named(&found)).await?,
                        };
                        let hidden = held_hits(seen.as_deref(), &mut found);
                        found.total_matched = found.total_matched.saturating_sub(hidden);
                        if matches!(actor, Actor::Thread { .. }) {
                            keys_unfound(&mut found);
                        }
                        if let Some(held) = &held {
                            allowed_hits(held, limit as usize, &mut found);
                        }
                        Ok(json!({
                            "node": node, "query": found.query, "hits": found.hits, "total_matched": found.total_matched, "indexed_files": found.indexed_files,
                            "indexing": found.indexing, "truncated": found.truncated, "volumes_indexed": found.volumes_indexed, "indexed_at": found.indexed_at,
                            "path_jump": found.path_jump, "ms": found.ms,
                        }))
                    }
                    _ => Err("the machine answered something else".into()),
                }
            }
            "files.recent" => {
                let asked: NodeRecentArgs = crate::tool_args::from_args(args).map_err(shape)?;
                let node = self.node_of(record, actor, machines, asked.node.as_deref(), asked.place.as_ref(), HostOp::Recent, &[]).await?;
                self.takes_files_v2(&node)?;
                let scope = self.scope(record, actor).await?;
                let groups = asked.limit.unwrap_or(pill_proto::RECENT_THREADS).clamp(1, pill_proto::RECENT_THREADS_MOST) as usize;
                let files = asked.limit.unwrap_or(pill_proto::RECENT_FILES).clamp(1, pill_proto::RECENT_FILES_MOST);
                let per_thread = asked.per_thread_limit.unwrap_or(pill_proto::RECENT_PER_THREAD).clamp(1, pill_proto::RECENT_PER_THREAD_MOST);
                // Only threads the caller sees are looked at: the most lately
                // active first, a few times as many as it asks for, so those
                // it works in now are never crowded out by old ones.
                let looked = (groups * 3).clamp(RECENT_LOOKED_LEAST, RECENT_LOOKED_MOST);
                // Under fine-grained folder access: its own folder alone, and
                // files in the folders it is allowed there.
                let held = Box::pin(self.held_on(record, actor, &node)).await?;
                let only: Vec<String> = match &held {
                    Some(held) => held.thread.iter().map(ToString::to_string).collect(),
                    None => scope.active.iter().take(looked).cloned().collect(),
                };
                let most = if held.is_some() { pill_proto::RECENT_FILES_MOST } else { files };
                self.roots_given(&node, actor);
                let order = RecentFiles { id: id.clone(), scope: asked.scope, limit: Some(most), per_thread_limit: Some(per_thread), include_hidden: asked.include_hidden, threads: Some(only), roots: scope.roots.to_vec() };
                match self.ask(&node, id, HubFrame::RecentFiles(order)).await? {
                    NodeFrame::RecentFilesPage(page) => {
                        if let Some(why) = page.error {
                            return Err(why);
                        }
                        // What it sees, as it is now the machine has
                        // answered: a compartment sealed meanwhile is held
                        // here too; the scope kept, if the record has not moved.
                        let seen = self.scope(record, actor).await?.seen;
                        let mut threads = enrich_recent(record, seen.clone(), page.threads).await?;
                        let agent = matches!(actor, Actor::Thread { .. });
                        let named = |path: &str| !agent || pill_proto::node_files::host_read(path) == HostRead::Open;
                        for group in &mut threads {
                            group.entries.retain(|entry| named(&entry.path));
                            group.entries.truncate(per_thread as usize);
                        }
                        threads.truncate(groups);
                        let mut files_said = page.files;
                        // A file in a thread's own folder only for a caller that sees that thread.
                        files_said.retain(|file| file.thread_id.as_ref().is_none_or(|thread| seen.as_deref().is_none_or(|seen| seen.contains(thread))));
                        files_said.retain(|file| named(&file.path));
                        if let Some(held) = &held {
                            threads.retain(|group| held.thread.as_ref().is_some_and(|thread| group.thread_id == thread.as_str()));
                            files_said.retain(|file| held.found(&file.path, file.thread_id.as_deref()));
                        }
                        files_said.truncate(files as usize);
                        Ok(json!({ "node": node, "threads": threads, "files": files_said, "ms": page.ms }))
                    }
                    _ => Err("the machine answered something else".into()),
                }
            }
            other => Err(format!("`{other}` is not a read of files on a node")),
        }
    }

    /// `files.reveal`: a path shown in the desktop's file manager on the
    /// machine named (by id or name), else the one `thread` runs on, else
    /// its place's (before a `place` named), else `place`'s, else the one
    /// connected: the machine a member's own read
    /// of that thread's or place's file goes to ([`Files::read`]), never
    /// several. A path that is not absolute is in the folder `thread` works
    /// in. Who may: as [`Files::agent_read`] (checked before), a thread only
    /// when its tools hold `files_reveal` ([`crate::tools::allowed`]), and
    /// only of a thread it sees, at a place it sees ([`place_seen_in`]).
    /// Refused at once for a machine that does not show paths
    /// ([`Files::takes_reveal`]) or is offline.
    async fn reveal(&self, record: &Record, actor: &Actor, machines: &Machines, asked: NodeRevealArgs) -> Result<Value, String> {
        // Held to who may show files here as well as to the tool list: a
        // thread only when its tools hold `files_reveal` (the owner's and
        // Home's; never a project's Hive, `tools::HIVE_EXCLUDED`), whichever
        // way it calls.
        if let Actor::Thread { thread } = actor {
            let id = thread.clone();
            let caller = record.read(move |store| crate::tools::caller_in(store, &id)).await.map_err(|err| err.to_string())?;
            if !crate::tools::allowed("files_reveal", &caller) {
                return Err("`files_reveal` is not one of this thread's tools: only the owner's and Home threads show files on a machine".into());
            }
        }
        let path = agent_path(&asked.path)?;
        if self.names_hub(asked.node.as_deref()) {
            return Err("the hub's own machine shows no files here: name a connected machine".into());
        }
        if let Some(thread) = &asked.thread {
            if let Some(seen) = self.seen_of(record, actor, vec![thread.to_string()]).await? {
                if !seen.contains(thread.as_str()) {
                    return Err(format!("there is no thread {thread}"));
                }
            }
        }
        // The thread's machine and folder, and the place: rows looked up by
        // id, never a table read whole.
        let (of, at, who) = (asked.thread.clone(), asked.place.clone(), actor.clone());
        let (thread_node, place, folder, in_sandbox) = record
            .read(move |store| {
                let row = match &of {
                    Some(id) => Some(store.find::<Thread>(id.as_str())?.ok_or_else(|| pill_record::StoreError::Other(format!("there is no thread {id}")))?),
                    None => None,
                };
                // The thread's own place before one named, as a member's
                // read of its file goes ([`Files::read`]); a place named
                // that is not there is said, never passed over. One across
                // a sealed wall from the caller ([`place_seen_in`]) is one
                // not there: the thread's own goes unused, a place named is
                // refused in the very words of a missing one.
                let seen = |found: Option<Place>| -> Result<Option<Place>, pill_record::StoreError> {
                    match found {
                        Some(found) if place_used_in(store, &who, &found)? => Ok(Some(found)),
                        _ => Ok(None),
                    }
                };
                let place = match (row.as_ref().and_then(|t| t.place.clone()), &at) {
                    (Some(id), _) => seen(store.find::<Place>(id.as_str())?)?,
                    (None, Some(id)) => Some(seen(store.find::<Place>(id.as_str())?)?.ok_or_else(|| pill_record::StoreError::Other(format!("there is no place {id}")))?),
                    (None, None) => None,
                };
                let folder = row.as_ref().and_then(|t| t.folder.clone()).filter(|f| !f.trim().is_empty());
                let in_sandbox = match &row {
                    Some(t) => runs_in_sandbox(store, t)?,
                    None => false,
                };
                Ok((row.and_then(|t| t.node), place, folder, in_sandbox))
            })
            .await
            .map_err(|err| err.to_string())?;
        let named = asked.node.as_deref().map(str::trim).filter(|n| !n.is_empty());
        match (named, &thread_node) {
            (None, Some(node)) => machines.allow(node)?,
            _ => self.named_among(machines, named, place.as_ref())?,
        }
        // A thread's file in its cloud sandbox: no desktop there to show it
        // on, and never one of the owner's machines in its stead (a machine
        // of his named is still shown on). Said so, never a link's raw id;
        // and one that is not the caller's to know of reads as one not
        // paired ([`Files::unsaid`]).
        if let Some(thread) = asked.thread.as_ref().filter(|_| thread_node.is_none()) {
            if in_sandbox || self.sandboxed_now(thread) {
                let unsaid = self.unsaid(record, actor).await;
                let paired_named = named.is_some_and(|named| self.keys.nodes().iter().any(|known| (known.id.as_str() == named || known.name == named) && !unsaid.contains(&known.id)));
                if !paired_named {
                    return Err(SANDBOX_NOT_SHOWN.into());
                }
            }
        }
        let node = match named {
            Some(named) => self.node_named_for(record, actor, Some(named), None).await?,
            // Never a file looked for on several (`for_thread` false): one
            // machine, or why not, in a reveal's words.
            None => match self.member_route(None, thread_node.as_ref(), place.as_ref(), false, &self.unsaid(record, actor).await) {
                Ok(Route::One(node)) => node,
                Ok(Route::AskAll(_) | Route::PlaceThenAll(..)) => return Err(CHOOSE_TO_SHOW.into()),
                Err(why) if why == CHOOSE_TO_READ => return Err(CHOOSE_TO_SHOW.into()),
                // The thread's own machine away, and not the caller's to
                // know of: not there, never said by its name.
                Err(why) => {
                    return Err(match &thread_node {
                        Some(node) if self.withheld_away(record, actor, node).await => NO_SUCH_MACHINE.into(),
                        _ => why,
                    })
                }
            },
        };
        machines.allow(&node)?;
        self.managed_read_ok(record, actor, &node).await?;
        self.takes_reveal(&node)?;
        // A key or a login is never shown for an agent either.
        if matches!(actor, Actor::Thread { .. }) && pill_proto::node_files::host_read(&path) == HostRead::Never {
            return Err(pill_proto::node_files::host_never_read(&path));
        }
        // A thread's path not absolute: in the folder the record names, when
        // it names one; else the node finds it in the thread's own folder
        // there, by the thread sent with it.
        let shown = match &folder {
            Some(folder) if asked.thread.is_some() => in_folder(&path, folder),
            _ => bare_path(&path).to_owned(),
        };
        // Under fine-grained folder access: only what lies in the folders
        // the caller is allowed there, or in its own. Before the member is
        // asked, and again once he answered.
        // A `file://` address of another machine is no path here.
        let elsewhere = path.starts_with("file://") && !is_rooted(bare_path(&path));
        let shows = |held: &crate::folder_access::Held| !elsewhere && held.holds(&shown) && (is_rooted(&shown) || (held.thread.is_some() && asked.thread == held.thread));
        // The machine holds it to them again by where the path leads, before
        // anything is shown: one from before is asked to show nothing.
        let refused = |held: &Option<crate::folder_access::Held>| match held {
            Some(held) if !shows(held) => Err(held.refusal(&shown)),
            Some(held) if !self.takes_folder_policy(&node) => Err(held.needs_update()),
            _ => Ok(()),
        };
        refused(&Box::pin(self.held_on(record, actor, &node)).await?)?;
        self.confirm_host_file_access(record, actor, HostOp::Reveal, &node, &[&path]).await?;
        let held = Box::pin(self.held_on(record, actor, &node)).await?;
        refused(&held)?;
        let to = match &held {
            Some(held) => Some(pill_proto::wire::RevealHeld { within: held.roots.clone(), thread: held.thread.clone().ok_or(NO_SUCH_MACHINE)? }),
            None => None,
        };
        let path = shown;
        let named = path.clone();
        let id = self.order_id("files");
        match self.ask(&node, id.clone(), HubFrame::RevealFile(RevealFile { id, path, thread: asked.thread.clone(), held: to })).await? {
            NodeFrame::FileRevealed(shown) => match (shown.error, shown.path) {
                (Some(why), _) => Err(match &held {
                    Some(held) => held.said(&named, why),
                    None => why,
                }),
                // Where a link in its folders leads is not said.
                (None, Some(path)) => Ok(json!({ "node": node, "path": if held.is_some_and(|held| !held.in_folders(&path)) { named } else { path } })),
                (None, None) => Err("the machine said nothing of what it showed".into()),
            },
            _ => Err("the machine answered something else".into()),
        }
    }

    /// Holds `thread` to what it may read on `node`, for `file`, which an
    /// order that carries no folders and no walls is to read there (a
    /// plugin's file, checked by its machine): to the folders it may use
    /// there, where it is held to any ([`crate::folder_access`]), and always
    /// to the walls of sealed compartments ([`Files::walls_for`]). Refused as
    /// a read of it is, at once where the path alone says so, else by the
    /// machine, which opens it by where it truly leads. `led_to`: the file
    /// that order read in the end, looked at in its place, and never named
    /// where it may not be read. Whether the thread is held to folders there.
    ///
    /// A thread held to none, on a machine from before agent reads, which
    /// would not look past a link for a wall: by both paths' shape alone.
    pub(crate) async fn file_held(&self, record: &Record, thread: &ThreadId, node: &NodeId, file: &str, led_to: Option<&str>) -> Result<bool, String> {
        let actor = Actor::Thread { thread: thread.clone() };
        let held = Box::pin(self.held_to(record, &actor, node, &[file])).await?;
        let path = led_to.map_or_else(|| file.to_owned(), plain_path);
        let refused = |why: String| match (&held, led_to) {
            (Some(held), Some(_)) => held.refusal(file),
            (Some(held), None) => held.said(file, why),
            (None, Some(_)) => thread_dir_missing(file),
            (None, None) => why,
        };
        // The walls ride along, as on every read of a thread's: without them
        // the machine takes the folder it works in for one it was given.
        let allowed = Box::pin(self.walls_for(record, &actor, Some(thread), &path, false)).await.map_err(refused)?;
        if held.is_none() && !self.takes_agent_reads(node) {
            return Ok(false);
        }
        let id = self.order_id("files");
        let mut order = read_order(id.clone(), path, 0, 1, None, Some(allowed));
        hold_read(&mut order, held.as_ref());
        match self.ask(node, id, HubFrame::ReadFile(order)).await? {
            NodeFrame::FilePiece(piece) => match &piece.error {
                Some(why) => Err(refused(with_hint(why, piece.failure.hint.as_deref()))),
                None => Ok(held.is_some()),
            },
            _ => Err("the machine answered something else".into()),
        }
    }

    /// Why `node` cannot be reached now, in fixed words that name no
    /// machine ([`crate::deliverables::MACHINE_AWAY`]: paired, not
    /// connected; [`crate::deliverables::MACHINE_GONE`]: unknown, or no
    /// longer paired), for an agent, never told which machines are.
    pub(crate) fn unreachable_words(&self, node: &NodeId) -> &'static str {
        if self.keys.nodes().iter().any(|known| &known.id == node && !known.revoked) {
            crate::deliverables::MACHINE_AWAY
        } else {
            crate::deliverables::MACHINE_GONE
        }
    }

    /// Whether an agent names the hub itself ([`hub_named`]).
    pub(crate) fn names_hub(&self, named: Option<&str>) -> bool {
        hub_named(named, &self.keys.nodes(), crate::config::host_name().as_deref())
    }

    /// Where a file a thread names is read ([`Files::thread_file`],
    /// [`Files::agent_pieces`]): the machine it runs on (its cloud
    /// sandbox's link, never a machine of the owner's in its place), the
    /// path there (one not absolute in the folder it works in), the folders
    /// a node from before `unrestricted` holds it to, and the walls each
    /// piece is held to again (none for a contact's conversation, `own_only`,
    /// which its node holds to its own folder).
    async fn thread_route(&self, record: &Record, thread: &ThreadId, path: &str, own_only: bool) -> Result<ThreadRoute, FileError> {
        use FileError::{Machine, Said};
        let path = bare_path(path);
        if path.is_empty() {
            return Err(Said("name the file's path".into()));
        }
        if path.split(['/', '\\']).any(|part| part == "..") {
            return Err(Said("a path may not climb out with `..`".into()));
        }
        let id = thread.clone();
        let (node, place, within, folder, row_sandboxed, in_vm) = record
            .read(move |store| {
                let row = store.find::<Thread>(id.as_str())?.ok_or_else(|| pill_record::StoreError::Other(format!("there is no thread {id}")))?;
                // One in an Isolated VM: on its VM's host alone, never the
                // machine or place its row names from before, and in its own
                // folder there, never a folder of the machine's it was given
                // to work in.
                if crate::file_write::runs_in_vm(store, &row)? {
                    let host = crate::file_write::vm_host(store, &row)?.ok_or_else(|| pill_record::StoreError::Other("this thread's Isolated VM is on no machine now".into()))?;
                    let own = row.folder.filter(|folder| in_own_folder(folder, &row.id));
                    return Ok((Some(host), None, own.iter().cloned().collect(), own, false, true));
                }
                // It is said to run in a cloud sandbox: a turn of its own ran
                // there, the one running now was placed in one, or it is set
                // to run in one and none was made yet.
                let row_sandboxed = runs_in_sandbox(store, &row)?;
                let place = match &row.place {
                    Some(at) => store.find::<Place>(at.as_str())?,
                    None => None,
                };
                // The folder it works in, which may be one in Pill's state
                // of a thread of its line it still sees (a helper in its
                // starter's `<W>/tree`); a contact's conversation its own.
                let folder = if own_only { works_in(row.folder.as_deref(), &row.id) } else { works_in_line(row.folder.as_deref(), &seen_workspace_lineage(store, &row)?) };
                let mut within = if own_only { Vec::new() } else { thread_folders(store, &row.id, row.node.as_ref())? };
                if let Some(folder) = folder.as_ref().filter(|f| !within.contains(f)) {
                    within.push(folder.clone());
                }
                Ok((row.node.clone(), place, within, folder, row_sandboxed, false))
            })
            .await
            .map_err(|err| Machine(err.to_string()))?;
        let own_only = own_only || in_vm;
        // A path not absolute goes to the folder the machine has it work in:
        // where that is, is looked at once the machine says
        // ([`Files::thread_file`]).
        if in_vm && is_rooted(path) && !in_own_folder(path, thread) {
            return Err(Said(VM_SENDS_ITS_OWN.into()));
        }
        // A thread in a cloud sandbox (its own, or a helper over its
        // parent's link) reads there alone: its link away, the read fails,
        // never sent to a machine of the owner's instead. A path not
        // absolute is in the folder it works in there, which it may read.
        let sandbox = if node.is_none() { self.sandbox_of(thread) } else { None };
        let mut on_machine = false;
        let (node, folder, within) = match sandbox {
            Some(sb) => {
                if !self.outbox.connected(&sb.link) {
                    return Err(Machine(SANDBOX_AWAY.into()));
                }
                let mut within = within;
                let folder = folder.or(sb.workspace);
                if let Some(at) = folder.as_ref().filter(|f| !within.contains(f)) {
                    within.push(at.clone());
                }
                (sb.link, folder, within)
            }
            // A thread in a cloud sandbox whose link is going or gone, or
            // not made yet (it is said to run in one, a binding of its own
            // in any state, a helper's over another's): never read
            // on the place's machine in its stead. One on a machine of its
            // own reads there, whatever binding it keeps asleep from before.
            None if node.is_none() && (row_sandboxed || self.sandboxed_now(thread)) => {
                return Err(Machine(SANDBOX_AWAY.into()));
            }
            // The machine it runs on, else the place's: never another
            // project's Agent-Managed server, whatever its row still names.
            None => {
                let actor = Actor::Thread { thread: thread.clone() };
                let named = node.as_ref().map(|node| node.as_str());
                let node = if own_only {
                    // A contact's conversation, which reaches no machine's
                    // files: its own folder alone, where its contact is set
                    // to run, never an Agent-Managed server.
                    let node = self.node_named(named, place.as_ref()).map_err(Machine)?;
                    if !self.is_marked_machine(&node) {
                        return Err(Machine(NO_SUCH_MACHINE.into()));
                    }
                    node
                } else {
                    let node = self.node_named_for(record, &actor, named, place.as_ref()).await.map_err(Machine)?;
                    self.managed_read_ok(record, &actor, &node).await.map_err(Machine)?;
                    node
                };
                on_machine = !own_only;
                (node, folder, within)
            }
        };
        let path = match &folder {
            Some(folder) => in_folder(path, folder),
            None => path.to_owned(),
        };
        // An owner's thread reads any file on its machine, but for the own
        // folders of threads it does not see: one it names is refused here,
        // before the machine is asked, as one not there; the node holds
        // the read to its own and those it named, whatever link it follows
        // ([`Files::walls_for`]).
        // Held again before each piece once the record has moved
        // ([`Files::allowed_now`]): sight lost mid-read refuses the next
        // piece before the machine is asked for it.
        let mut walls = if own_only { None } else { Some(Box::pin(self.piece_walls(record, thread, &path, false)).await.map_err(Machine)?) };
        if let Some(walls) = walls.as_mut().filter(|_| on_machine) {
            walls.node = Some(node.clone());
        }
        Ok(ThreadRoute { node, path, within, walls, own_only, in_vm })
    }

    /// A whole file a thread names, read from the machine it runs on, for
    /// it to send (`channel.send` with `attachments`): a path that is not
    /// absolute is in the folder it works in. What it may read there: a
    /// contact's conversation (`own_only`), or a thread in an Isolated VM,
    /// the folder it works in and the one its node gave it alone, the node
    /// holding the read to them; any
    /// other thread, the owner's, any file there (`unrestricted`), its
    /// folders still sent for a node from before `unrestricted`. The
    /// file's size is known from its first small piece, so one over `most`
    /// (or empty) is refused before the rest is read; then it is read a
    /// piece at a time. Its name and its bytes.
    pub async fn thread_file(&self, record: &Record, thread: &ThreadId, path: &str, own_only: bool, most: u64) -> Result<(String, Vec<u8>), FileError> {
        use FileError::{Machine, Said};
        let ThreadRoute { node, path, within, mut walls, own_only, in_vm } = self.thread_route(record, thread, path, own_only).await?;
        let name = path.rsplit(['/', '\\']).next().filter(|n| !n.is_empty()).unwrap_or("file").to_owned();
        let mut bytes: Vec<u8> = Vec::new();
        let mut size = 0;
        loop {
            let offset = bytes.len() as u64;
            // A small first piece, to learn the size before reading more.
            let length = if offset == 0 { FIRST_PIECE } else { WHOLE_PIECE };
            let allowed = Box::pin(self.allowed_now(record, &mut walls)).await.map_err(Machine)?;
            // Under fine-grained folder access: only in the folders it is
            // allowed there, looked at again for each piece.
            let held = if own_only { None } else { Box::pin(self.held_to(record, &Actor::Thread { thread: thread.clone() }, &node, &[&path])).await.map_err(Said)? };
            let id = self.order_id("files");
            // A contact's conversation, or a thread in an Isolated VM: held
            // to its own folder. Any other thread is the owner's, and sends
            // any file on its machine it may read.
            let mut order = ReadFile { id: id.clone(), path: path.clone(), within: within.clone(), offset, length: Some(length), thread: Some(thread.clone()), unrestricted: !own_only, allowed_threads: allowed, ..ReadFile::default() };
            hold_read(&mut order, held.as_ref());
            let piece = match self.ask(&node, id, HubFrame::ReadFile(order)).await.map_err(Machine)? {
                NodeFrame::FilePiece(piece) => piece,
                _ => return Err(Machine("the machine answered something else".into())),
            };
            if let Some(why) = piece.error {
                return Err(Machine(match &held {
                    Some(held) => held.said(&path, why),
                    None => why,
                }));
            }
            // The path in full, as the machine read it: a VM's thread is
            // given nothing of a folder it worked in outside its own.
            if in_vm && !in_own_folder(&piece.path, thread) {
                return Err(Said(VM_SENDS_ITS_OWN.into()));
            }
            if offset == 0 {
                size = piece.size;
                if size == 0 {
                    return Err(Said("the file is empty".into()));
                }
                if size > most {
                    return Err(Said(over_most(size, most)));
                }
            }
            let chunk = match (piece.text, piece.base64) {
                (Some(text), _) => text.into_bytes(),
                (None, Some(data)) => crate::pictures::base64_decode(&data).map_err(Machine)?,
                (None, None) => Vec::new(),
            };
            if chunk.is_empty() {
                if (bytes.len() as u64) < size {
                    return Err(Said("the file changed while it was read: send it again".into()));
                }
                break;
            }
            bytes.extend_from_slice(&chunk);
            if bytes.len() as u64 > most {
                return Err(Said(grew_past(most)));
            }
            if bytes.len() as u64 >= size {
                break;
            }
        }
        Ok((name, bytes))
    }

    /// Where a file or folder `thread` names for a run (`integration_exec`'s
    /// `input_files`) is read: where [`Files::thread_file`] would read it (a
    /// cloud sandbox's thread in its sandbox alone), but always held to the
    /// thread's own folders, on its machine too: never `unrestricted`.
    pub(crate) async fn input_source(&self, record: &Record, thread: &ThreadId, from: &str, own_only: bool) -> Result<InputSource, FileError> {
        let mut route = self.thread_route(record, thread, from, own_only).await?;
        // The folder it works in itself, named `.`.
        if let Some(folder) = route.path.strip_suffix("/.") {
            route.path = folder.to_owned();
        }
        let sandbox = self.is_sandbox_link(&route.node);
        Ok(InputSource { thread: thread.clone(), route, sandbox })
    }

    /// What the next order for `path` of `source` is held to, worked out
    /// again for each: the places it may read (its folders, or under
    /// fine-grained folder access those it is allowed), the threads whose
    /// folders it may see, and the folder policy itself, for what is said of
    /// a refusal.
    async fn input_held(&self, record: &Record, source: &InputSource, path: &str, list: bool) -> Result<(Vec<String>, Vec<String>, Option<crate::folder_access::Held>), FileError> {
        use FileError::{Machine, Said};
        let InputSource { thread, route, .. } = source;
        if route.own_only {
            return Ok((route.within.clone(), vec![thread.to_string()], None));
        }
        let actor = Actor::Thread { thread: thread.clone() };
        let walls = Box::pin(self.piece_walls(record, thread, path, list)).await.map_err(Machine)?;
        // Still a machine this thread's work reaches.
        if let Some(node) = route.walls.as_ref().and_then(|walls| walls.node.as_ref()) {
            self.managed_read_ok(record, &actor, node).await.map_err(Machine)?;
        }
        let held = Box::pin(self.held_to(record, &actor, &route.node, &[path])).await.map_err(Said)?;
        let within = held.as_ref().map_or_else(|| route.within.clone(), |held| held.roots.clone());
        Ok((within, walls.allowed, held))
    }

    /// Asks the machine `source` is on, and says a sandbox gone meanwhile is
    /// away: never asked of any other in its place.
    async fn input_asked(&self, source: &InputSource, id: String, order: HubFrame) -> Result<NodeFrame, FileError> {
        let node = &source.route.node;
        self.ask_on_connection(node, id, order).await.map_err(|why| FileError::Machine(if source.sandbox && !self.outbox.connected(node) { SANDBOX_AWAY.to_owned() } else { why }))
    }

    /// One page of the folder `path` of `source`, itself alone: dot folders
    /// and a build's own listed like the rest, and whether a key or a login
    /// was left out of it ([`pill_proto::wire::FolderPage::withheld`]).
    /// Inner `Err`: what the machine said, that it is no folder among it.
    pub(crate) async fn input_list(&self, record: &Record, source: &InputSource, path: &str, after: Option<String>) -> Result<Result<pill_proto::wire::FolderPage, String>, FileError> {
        let (within, allowed, held) = self.input_held(record, source, path, true).await?;
        let id = self.order_id("files");
        let order = ListFolder { id: id.clone(), path: path.to_owned(), within, after, limit: Some(INPUT_PAGE), unrestricted: false, allowed_threads: Some(allowed), thread: Some(source.thread.clone()), ..ListFolder::default() };
        let mut page = match self.input_asked(source, id, HubFrame::ListFolder(order)).await? {
            NodeFrame::FolderPage(page) => page,
            _ => return Err(FileError::Machine("the machine answered something else".into())),
        };
        if let Some(why) = page.error.take() {
            return Ok(Err(held.map_or_else(|| why.clone(), |held| held.said(path, why.clone()))));
        }
        source.own_folder_only(&page.path)?;
        Ok(Ok(page))
    }

    /// At most `length` bytes of the file `path` of `source`, from `offset`,
    /// and the whole file's size. An empty file is one like any other.
    pub(crate) async fn input_piece(&self, record: &Record, source: &InputSource, path: &str, offset: u64, length: u64) -> Result<(u64, Vec<u8>), FileError> {
        use FileError::Machine;
        let (within, allowed, held) = self.input_held(record, source, path, false).await?;
        let id = self.order_id("files");
        let order = ReadFile { id: id.clone(), path: path.to_owned(), within, offset, length: Some(length), thread: Some(source.thread.clone()), unrestricted: false, allowed_threads: Some(allowed), ..ReadFile::default() };
        let piece = match self.input_asked(source, id, HubFrame::ReadFile(order)).await? {
            NodeFrame::FilePiece(piece) => piece,
            _ => return Err(Machine("the machine answered something else".into())),
        };
        if let Some(why) = piece.error {
            return Err(Machine(held.map_or_else(|| why.clone(), |held| held.said(path, why.clone()))));
        }
        source.own_folder_only(&piece.path)?;
        let bytes = match (piece.text, piece.base64) {
            (Some(text), _) => text.into_bytes(),
            (None, Some(data)) => crate::pictures::base64_decode(&data).map_err(Machine)?,
            (None, None) => Vec::new(),
        };
        if bytes.len() as u64 > length {
            return Err(Machine("the machine gave back more than was asked of a file".into()));
        }
        Ok((piece.size, bytes))
    }

    /// A file to be streamed a piece at a time (a download link's,
    /// `files.download_link`), read as `actor`'s own read. A thread naming
    /// no machine reads where it runs, or in its cloud sandbox, a path not
    /// absolute in the folder it works in ([`Files::thread_route`]); one
    /// naming a `node` (or `place`), and the member, read there as
    /// `files.read_from_node` reads. A thread's every piece is held to its
    /// walls again before its machine is asked ([`Files::allowed_now`]).
    /// The first byte is read here, so the file is known to be there and its
    /// size known: the reader and the size. On one of `machines` alone: its
    /// every piece is read on the machine found here.
    pub(crate) async fn agent_pieces(self: &Arc<Self>, record: &Record, actor: &Actor, machines: &Machines, path: &str, node: Option<&str>, place: Option<&pill_proto::PlaceId>) -> Result<(AgentPieces, u64), String> {
        // Never for a thread in an Isolated VM, a machine named or not.
        if crate::file_write::actor_in_vm(record, actor).await? {
            return Err(VM_READS_NO_MACHINE.into());
        }
        let path = agent_path(path)?;
        let named = node.map(str::trim).filter(|named| !named.is_empty());
        let (node, path, within, walls, on_thread) = match actor {
            Actor::Thread { thread } if named.is_none() && place.is_none() => {
                let ThreadRoute { node, path, within, walls, .. } = self.thread_route(record, thread, &path, false).await.map_err(|err| err.to_string())?;
                (node, path, within, walls, Some(thread.clone()))
            }
            Actor::Thread { .. } | Actor::Member { .. } | Actor::Hub => {
                let found = find_place(record, actor, place).await?;
                if self.names_hub(named) {
                    return Err("a file the hub keeps is linked by its `attachment` id".into());
                }
                let mut walls = match actor {
                    Actor::Thread { thread } => Some(Box::pin(self.piece_walls(record, thread, &path, false)).await?),
                    _ => None,
                };
                let node = self.node_resolved_among(record, actor, machines, named, found.as_ref()).await?;
                self.managed_read_ok(record, actor, &node).await?;
                // As [`Files::agent_read`]: before the member is asked, and
                // again for each piece.
                Box::pin(self.held_to(record, actor, &node, &[&path])).await?;
                self.confirm_host_file_access(record, actor, HostOp::Link, &node, &[&path]).await?;
                if let Some(walls) = &mut walls {
                    walls.node = Some(node.clone());
                }
                (node, path, Vec::new(), walls, None)
            }
            _ => return Err("only the member, the hub or a thread reads files on a node".into()),
        };
        machines.allow(&node)?;
        let name = path.rsplit(['/', '\\']).next().filter(|name| !name.is_empty()).unwrap_or("file").to_owned();
        let mut pieces = AgentPieces { files: self.clone(), record: record.clone(), actor: actor.clone(), node, path, within, thread: on_thread, walls: tokio::sync::Mutex::new(walls), name, expected_size: None };
        let (_, size) = pieces.read(0, 1).await?;
        // Every later piece is of a file this size, or the read fails.
        pieces.expected_size = Some(size);
        Ok((pieces, size))
    }

    /// Sends an order to a node and waits for its answer under the order's
    /// id.
    pub(crate) async fn ask(&self, node: &NodeId, id: String, order: HubFrame) -> Result<NodeFrame, String> {
        self.ask_within(node, id, order, ANSWER).await
    }

    /// As [`Files::ask`], waiting at most `wait`. Its wait is dropped
    /// however it ends, a wait given up on before the answer included (one
    /// of several asked at once, once another answered). It waits on
    /// through a reconnect of its node, never through its restart
    /// ([`Files::node_restarted`]).
    pub(crate) async fn ask_within(&self, node: &NodeId, id: String, order: HubFrame, wait: Duration) -> Result<NodeFrame, String> {
        self.ask_waiting(node, id, &order, wait, false, None).await.map_err(|ended| ended.said().into())
    }

    /// As [`Files::ask`], bound to the connection it goes on: should that
    /// end before it is answered, it hears its machine went away at once
    /// ([`Files::connection_ended`]). For a read asked again from the start
    /// once its machine is back (a job's pull's pieces), never for a write
    /// or an action done once.
    pub(crate) async fn ask_on_connection(&self, node: &NodeId, id: String, order: HubFrame) -> Result<NodeFrame, String> {
        self.ask_waiting(node, id, &order, ANSWER, true, None).await.map_err(|ended| ended.said().into())
    }

    /// [`Files::ask_within`], bound to its connection or not. `past`: queued
    /// only while no wipe has begun since the order was let go on it.
    async fn ask_waiting(&self, node: &NodeId, id: String, order: &HubFrame, wait: Duration, on_connection: bool, past: Option<&PastWipes<'_>>) -> Result<NodeFrame, AskEnded> {
        // The connection it goes on, and no other: should that end before it is
        // answered, one bound to it hears so at once
        // ([`Files::connection_ended`]), any other should its node be back as
        // another process ([`Files::node_restarted`]).
        let conn = self.outbox.connection(node).ok_or(AskEnded::NotSent)?;
        // Written out first: a large one holds up no wipe.
        let text = serde_json::to_string(order).map_err(|_| AskEnded::NotSent)?;
        // Never one a wipe may hold back, nor one let go with its connection.
        let again = if on_connection || past.is_some() { None } else { Again::of(order, &text) };
        // Queued once it waits: an end between the two is never missed.
        let send = || {
            // Held until it is queued: no wipe's turn is taken between.
            let _wiping = past.map(|past| self.still_past(past).ok_or(AskEnded::HeldBack)).transpose()?;
            self.outbox.send_text_on(node, conn, text).then_some(()).ok_or(AskEnded::NotSent)
        };
        self.ask_sent(node, id, wait, (conn, on_connection), again, send).await
    }

    /// Sends a fill on the machine's present connection, and only where the
    /// node on that very one can take it (`takes`): the machine may have come
    /// back with an older node since it was last asked. It waits on through a
    /// reconnect, as any ask does.
    async fn ask_fill(&self, node: &NodeId, id: String, order: HubFrame, takes: impl FnOnce(Speaks) -> Result<(), NotSent>) -> Result<NodeFrame, FillUnanswered> {
        let (conn, speaks) = self.outbox.link(node).ok_or(FillUnanswered::NotSent(NotSent::Away))?;
        takes(speaks).map_err(FillUnanswered::NotSent)?;
        self.ask_sent(node, id, ANSWER, (conn, false), None, || self.outbox.send_on(node, conn, &order).then_some(()).ok_or(AskEnded::NotSent)).await.map_err(|ended| match ended {
            AskEnded::NotSent | AskEnded::HeldBack => FillUnanswered::NotSent(NotSent::Away),
            AskEnded::WentAway => FillUnanswered::NoAnswer(MACHINE_WENT_AWAY),
            AskEnded::NoAnswer => FillUnanswered::NoAnswer(MACHINE_DID_NOT_ANSWER),
        })
    }

    /// Waits for the answer to what `send` queues for `node` under `id` on
    /// connection `sent_on`, let go as that ends where it is `bound` to it.
    /// `send` is called once, with the answer already waited for, and says why
    /// it queued nothing. `again`: what sends it again once its node is back
    /// ([`Files::resend_unanswered`]).
    async fn ask_sent(&self, node: &NodeId, id: String, wait: Duration, (sent_on, bound): (u64, bool), again: Option<Again>, send: impl FnOnce() -> Result<(), AskEnded>) -> Result<NodeFrame, AskEnded> {
        /// Takes the order off the waiting list when the ask ends.
        struct Waiting<'a> {
            files: &'a Files,
            key: (NodeId, String),
        }
        impl Drop for Waiting<'_> {
            fn drop(&mut self) {
                self.files.waiting().remove(&self.key);
            }
        }
        let (to, answer) = oneshot::channel();
        let key = (node.clone(), id);
        let has_again = again.is_some();
        self.waiting().insert(key.clone(), Waiter { sent_on, bound, again, to });
        let waiting = Waiting { files: self, key };
        if let Err(ended) = send() {
            // One sent again as its node comes back may have been since it
            // waits: it then waits on the line it went on, or waits no more,
            // its answer here already or its node another process.
            if !has_again || self.waiting().get(&waiting.key).is_some_and(|waiter| waiter.sent_on == sent_on) {
                return Err(ended);
            }
        }
        match tokio::time::timeout(wait, answer).await {
            Ok(Ok(frame)) => Ok(frame),
            Ok(Err(_)) => Err(AskEnded::WentAway),
            Err(_) => Err(AskEnded::NoAnswer),
        }
    }

    /// What a thread's turn changed in its folder, read by the node that
    /// holds the thread.
    pub async fn changes(&self, node: &NodeId, thread: pill_proto::ThreadId, scope: ChangesScope, base: Option<String>) -> Result<ChangesFrame, String> {
        self.changes_at(node, thread, scope, base, None).await
    }

    /// [`Files::changes`], of one turn (`turn_seq`, any transcript seq of
    /// it) read from its checkpoints.
    pub async fn changes_at(&self, node: &NodeId, thread: pill_proto::ThreadId, scope: ChangesScope, base: Option<String>, turn_seq: Option<u64>) -> Result<ChangesFrame, String> {
        if let Some(base) = &base {
            pill_proto::reads::check_base_ref(base)?;
        }
        let id = self.order_id("changes");
        let order = HubFrame::ReadChanges(ReadChanges { id: id.clone(), thread, scope, base, turn_seq });
        match self.ask(node, id, order).await? {
            NodeFrame::Changes(changes) => match changes.error {
                Some(why) => Err(why),
                None => Ok(changes),
            },
            _ => Err("the machine answered something else".into()),
        }
    }

    /// What rewinding a thread to its message `message_seq` would do to
    /// its files, read by the node that holds it. Nothing is written.
    pub async fn rewind_preview(&self, node: &NodeId, thread: pill_proto::ThreadId, message_seq: u64, versions: Vec<pill_proto::ThreadVersion>, version: Option<u32>) -> Result<RewindFrame, String> {
        let id = self.order_id("rewind-preview");
        let order = HubFrame::ReadRewind(ReadRewind { id: id.clone(), thread, message_seq, versions, version });
        match self.ask(node, id, order).await? {
            NodeFrame::Rewind(rewind) => match rewind.error {
                Some(why) => Err(why),
                None => Ok(rewind),
            },
            _ => Err("the machine answered something else".into()),
        }
    }

    /// A thread rewound on the node that holds it: its turn stopped and,
    /// with `restore_files`, its files put back. A refusal (`conflicts`)
    /// or a failure (`error`, `rolled_back`) is the frame's to say.
    pub async fn rewind(&self, node: &NodeId, order: RewindOrder) -> Result<RewindFrame, String> {
        self.rewind_within(node, order, REWIND_ANSWER).await
    }

    /// [`Files::rewind`], waiting at most `wait` for the node's answer.
    pub async fn rewind_within(&self, node: &NodeId, mut order: RewindOrder, wait: Duration) -> Result<RewindFrame, String> {
        let id = self.order_id("rewind");
        order.id = id.clone();
        match self.ask_within(node, id, HubFrame::Rewind(order), wait).await? {
            NodeFrame::Rewind(rewind) => Ok(rewind),
            _ => Err("the machine answered something else".into()),
        }
    }

    /// A forge's tool on a node asked about a pull request.
    pub async fn forge(&self, node: &NodeId, mut order: ForgeOrder) -> Result<ForgeFrame, String> {
        let id = self.order_id("forge");
        order.id = id.clone();
        match self.ask(node, id, HubFrame::ForgeCall(order)).await? {
            NodeFrame::Forge(said) => Ok(said),
            _ => Err("the machine answered something else".into()),
        }
    }

    /// A connection checked on a node: its CLI, MCP server or reader. The
    /// order's id is the hub's own.
    pub async fn check_connection(&self, node: &NodeId, mut order: ConnectionCheckOrder) -> Result<ConnectionCheckFrame, String> {
        let id = self.order_id("connection-check");
        order.id = id.clone();
        match self.ask(node, id, HubFrame::CheckConnection(order)).await? {
            NodeFrame::ConnectionChecked(checked) => Ok(checked),
            _ => Err("the machine answered something else".into()),
        }
    }

    /// A vaulted card's field typed into a page on a node (VC-1,
    /// `secret.card_fill`). The order's id is the hub's own; its value goes
    /// to that node alone, in memory, and is never logged here.
    pub async fn vault_card_fill(&self, node: &NodeId, mut order: pill_proto::wire::VaultCardFill) -> Result<pill_proto::wire::VaultCardFilled, FillUnanswered> {
        let id = self.order_id("vault-fill");
        order.id = id.clone();
        let framed = order.frame_host.is_some();
        match self.ask_fill(node, id, HubFrame::VaultCardFill(order), |speaks| takes_fill(speaks.fills_cards, framed, speaks)).await? {
            NodeFrame::VaultCardFilled(filled) => Ok(filled),
            _ => Err(FillUnanswered::NoAnswer("the machine answered something else")),
        }
    }

    /// A vaulted login's field typed on a node (VS-1, `secret.login_fill`):
    /// into a page, or by computer use. Its value goes to that node alone, in
    /// memory, and is never logged here. One kept to no site of its own, or
    /// for computer use, only to a node that knows of either.
    pub async fn vault_login_fill(&self, node: &NodeId, mut order: pill_proto::wire::VaultLoginFill) -> Result<pill_proto::wire::VaultLoginFilled, FillUnanswered> {
        let id = self.order_id("vault-login");
        order.id = id.clone();
        let framed = order.frame_host.is_some();
        let anywhere = order.origins.is_empty() || order.cua.is_some();
        match self.ask_fill(node, id, HubFrame::VaultLoginFill(order), |speaks| takes_fill(if anywhere { speaks.fills_logins_anywhere } else { speaks.fills_logins }, framed, speaks)).await? {
            NodeFrame::VaultLoginFilled(filled) => Ok(filled),
            _ => Err(FillUnanswered::NoAnswer("the machine answered something else")),
        }
    }

    /// Which password managers a node's machine has (VS-1).
    pub async fn vault_sync_probe(&self, node: &NodeId, mut order: pill_proto::wire::VaultSyncProbe) -> Result<pill_proto::wire::VaultSyncProbed, String> {
        let id = self.order_id("vault-probe");
        order.id = id.clone();
        match self.ask(node, id, HubFrame::VaultSyncProbe(order)).await? {
            NodeFrame::VaultSyncProbed(probed) => Ok(probed),
            _ => Err("the machine answered something else".into()),
        }
    }

    /// A source's items read on a node (VS-1): a pull may take a while, so
    /// it is waited on longer than an order is.
    pub async fn vault_sync_pull(&self, node: &NodeId, mut order: pill_proto::wire::VaultSyncPull) -> Result<pill_proto::wire::VaultSyncBatch, String> {
        let id = self.order_id("vault-pull");
        order.id = id.clone();
        match self.ask_within(node, id, HubFrame::VaultSyncPull(order), VAULT_SYNC_ANSWER).await? {
            NodeFrame::VaultSyncBatch(batch) => Ok(batch),
            _ => Err("the machine answered something else".into()),
        }
    }

    /// One item written back on a node (VS-1).
    pub async fn vault_sync_push(&self, node: &NodeId, mut order: pill_proto::wire::VaultSyncPush) -> Result<pill_proto::wire::VaultSyncPushed, String> {
        let id = self.order_id("vault-push");
        order.id = id.clone();
        match self.ask_within(node, id, HubFrame::VaultSyncPush(order), VAULT_SYNC_ANSWER).await? {
            NodeFrame::VaultSyncPushed(pushed) => Ok(pushed),
            _ => Err("the machine answered something else".into()),
        }
    }

    /// One item's values fetched on a node when used (a `jit_metadata`
    /// source of a machine pool, VS-1R3).
    pub async fn vault_sync_jit_fetch(&self, node: &NodeId, mut order: pill_proto::wire::VaultSyncJitFetch) -> Result<pill_proto::wire::VaultSyncJitFetched, String> {
        let id = self.order_id("vault-jit");
        order.id = id.clone();
        match self.ask_within(node, id, HubFrame::VaultSyncJitFetch(order), VAULT_SYNC_ANSWER).await? {
            NodeFrame::VaultSyncJitFetched(fetched) => Ok(fetched),
            _ => Err("the machine answered something else".into()),
        }
    }

    /// Whether `node` is connected now and said, at its last welcome, that
    /// it takes branch handoffs ([`pill_proto::wire::GIT_HANDOFF_FEATURE`]).
    pub fn takes_git_handoff(&self, node: &NodeId) -> bool {
        self.outbox.connected(node) && self.git_handoff.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).copied().unwrap_or(false)
    }

    /// Whether `node` is connected now and said, at its last welcome, that
    /// it lands a fetch from origin (`git_fetch`) on `refs/remotes/origin/*`
    /// and `refs/tags/*` ([`pill_proto::wire::GIT_FETCH_REFS_FEATURE`]),
    /// beside branch handoffs. A node without it is sent an origin branch
    /// onto `refs/pill/handoffs/origin/<branch>`, and no tag.
    pub fn takes_git_fetch_refs(&self, node: &NodeId) -> bool {
        self.takes_git_handoff(node) && self.git_fetch_refs.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).copied().unwrap_or(false)
    }

    /// Whether `node` is connected now and said, at its last welcome, that
    /// it lists every branch and detached worktree a checkpoint keeps
    /// ([`pill_proto::wire::GIT_CHECKPOINT_BRANCHES_FEATURE`]), beside
    /// branch handoffs. One without it has its checked-out branch alone
    /// checkpointed.
    pub fn takes_git_checkpoint_branches(&self, node: &NodeId) -> bool {
        self.takes_git_handoff(node) && self.git_checkpoint_branches.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).copied().unwrap_or(false)
    }

    /// Whether `node` is connected now and said, at its last welcome, that
    /// it takes a bridge of several packs
    /// ([`pill_proto::wire::GIT_BRIDGE_MULTIPACK_FEATURE`]), beside branch
    /// handoffs. One without it is sent a single pack of at most
    /// [`pill_proto::wire::GIT_HANDOFF_BRIDGE_MOST`].
    pub fn takes_git_bridge_multipack(&self, node: &NodeId) -> bool {
        self.takes_git_handoff(node) && self.git_bridge_multipack.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).copied().unwrap_or(false)
    }

    /// Whether `node` said, at its last welcome, that it removes what is
    /// staged on it for a fetch given up
    /// ([`pill_proto::wire::GIT_BUNDLE_DISCARD_FEATURE`]), connected now or
    /// not.
    fn discards_staged(&self, node: &NodeId) -> bool {
        self.git_bundle_discard.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).copied().unwrap_or(false)
    }

    /// Has `node` remove the files staged on it under `tokens`, for a fetch
    /// given up before it was told to take them: now, or once it is back
    /// ([`Files::discard_left_staged`]). Never waited for. A node that does
    /// not take it removes them once they waited too long.
    pub(crate) fn discard_staged(&self, node: &NodeId, tokens: Vec<String>) {
        // Held until they are sent or owed: a node back in between finds them
        // one way or the other.
        self.discard_or_owe(&mut self.staged_owed.lock().unwrap_or_else(std::sync::PoisonError::into_inner), node, tokens);
    }

    /// What [`Files::discard_staged`] does, `owed` in hand.
    fn discard_or_owe(&self, owed: &mut HashMap<NodeId, Vec<String>>, node: &NodeId, tokens: Vec<String>) {
        if tokens.is_empty() {
            return;
        }
        let order = HubFrame::GitBundleDiscard(pill_proto::wire::GitBundleDiscard { tokens: tokens.clone(), all: false });
        if self.discards_staged(node) && self.outbox.send(node, &order) {
            return;
        }
        // Kept only for one told of everything once, whatever is noted of it
        // while it is away: one not told yet is told that instead, and one
        // that does not take it is never told.
        if let Some(owed) = owed.get_mut(node) {
            let room = STAGED_OWED_MOST.saturating_sub(owed.len());
            owed.extend(tokens.into_iter().take(room));
        }
    }

    /// `node` is connected and let in, its features noted: it is told, the
    /// first time since this hub started, to remove all that is staged on it
    /// (whatever the hub before this one was sending or reading ended with
    /// it), and after that what was given up while it was away. Never called
    /// for one turned away: it may be another hub's by now.
    pub(crate) fn discard_left_staged(&self, node: &NodeId) {
        if !self.discards_staged(node) {
            return;
        }
        let mut owed = self.staged_owed.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        match owed.get_mut(node).map(std::mem::take) {
            Some(tokens) => self.discard_or_owe(&mut owed, node, tokens),
            None => {
                if self.outbox.send(node, &HubFrame::GitBundleDiscard(pill_proto::wire::GitBundleDiscard { tokens: Vec::new(), all: true })) {
                    owed.insert(node.clone(), Vec::new());
                }
            }
        }
    }

    /// The name a node goes by, for what is said to a thread.
    pub(crate) fn node_name(&self, node: &NodeId) -> String {
        self.name_of(node)
    }

    /// Whether `node` is connected now and said, at its last welcome, that
    /// it runs integrations for threads elsewhere
    /// ([`pill_proto::integrations_exec::INTEGRATION_EXEC_FEATURE`]).
    pub fn runs_integrations(&self, node: &NodeId) -> bool {
        self.outbox.connected(node) && self.integration_exec.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).copied().unwrap_or(false)
    }

    /// Whether `node` said, at its last welcome, that it holds a call from
    /// elsewhere in the OS's own sandbox
    /// ([`pill_proto::integrations_exec::INTEGRATION_SANDBOX_FEATURE`]):
    /// what Wave B's screens gate a member's `proxy_allowed` on.
    pub fn sandboxes_integrations(&self, node: &NodeId) -> bool {
        self.calls_held(node).sandbox
    }

    /// Whether `node` said, at its last welcome, that it lets a tool's call
    /// from elsewhere in: any it sandboxes, and one of a tool that is
    /// `offline` ([`crate::integrations::runs_offline`]) on Windows without
    /// its administrator setup too, which holds that much
    /// ([`pill_proto::integrations_exec::CallsHeld::refuses`]).
    pub fn lets_tool_in(&self, node: &NodeId, offline: bool) -> bool {
        let held = self.calls_held(node);
        held.sandbox || (offline && held.refuses(false, true).is_none())
    }

    /// Whether `node` would run a call from elsewhere of the tool `manifest`
    /// describes: it lets it in ([`Self::lets_tool_in`]), and to the local
    /// sockets it declares, if any
    /// ([`Self::reaches_integration_unix_sockets`]). Where not, turning Other
    /// machines and sandboxes on would open nothing.
    pub(crate) fn lets_manifest_in(&self, node: &NodeId, manifest: &pill_plugin::integration::IntegrationManifest) -> bool {
        self.lets_tool_in(node, crate::integrations::runs_offline(manifest)) && (manifest.permissions.unix_sockets.is_empty() || self.reaches_integration_unix_sockets(node))
    }

    /// Whether `node` said, at its last welcome, that it holds a call from
    /// elsewhere to its manifest's network alone
    /// ([`pill_proto::integrations_exec::INTEGRATION_EGRESS_CONFINEMENT_FEATURE`]):
    /// a call from elsewhere goes only to a node that says this and
    /// [`Self::sandboxes_integrations`] both.
    pub fn confines_integration_egress(&self, node: &NodeId) -> bool {
        self.calls_held(node).egress
    }

    /// How `node` said, at its last welcome, that it holds a call from
    /// elsewhere: [`Self::sandboxes_integrations`],
    /// [`Self::confines_integration_egress`], and whether in a Windows
    /// AppContainer. What a call from elsewhere is sent by.
    pub(crate) fn calls_held(&self, node: &NodeId) -> pill_proto::integrations_exec::CallsHeld {
        self.integration_calls_held.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).copied().unwrap_or_default()
    }

    /// Whether `node` said, at its last welcome, that it runs a call from
    /// elsewhere's declared helper programs
    /// ([`pill_proto::integrations_exec::INTEGRATION_EXEC_HELPERS_FEATURE`]),
    /// beside [`Self::confines_integration_egress`] or in a Windows
    /// AppContainer.
    pub fn runs_integration_exec_helpers(&self, node: &NodeId) -> bool {
        self.integration_exec_helpers.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).copied().unwrap_or(false)
    }

    /// Whether `node` said, at its last welcome, that it has Pill's own
    /// `pill-printenv` beside it
    /// ([`pill_proto::integrations_exec::INTEGRATION_SECRET_ENV_HELPER_FEATURE`]).
    /// Not known is no: it is sent the system's `printenv` in its place.
    pub fn has_integration_secret_env_helper(&self, node: &NodeId) -> bool {
        self.integration_secret_env_helper.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).copied().unwrap_or(false)
    }

    /// Whether `node` said, at its last welcome, that it lets a call from
    /// elsewhere reach the address ranges its manifest names
    /// ([`pill_proto::integrations_exec::INTEGRATION_EGRESS_CIDRS_FEATURE`]),
    /// beside [`Self::confines_integration_egress`].
    pub fn reaches_integration_cidrs(&self, node: &NodeId) -> bool {
        self.integration_egress_cidrs.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).copied().unwrap_or(false)
    }

    /// Whether `node` said, at its last welcome, that it tunnels a call from
    /// elsewhere to the ports its manifest declares besides 443
    /// ([`pill_proto::integrations_exec::INTEGRATION_EGRESS_PORTS_FEATURE`]),
    /// beside [`Self::confines_integration_egress`].
    pub fn reaches_integration_egress_ports(&self, node: &NodeId) -> bool {
        self.integration_egress_ports.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).copied().unwrap_or(false)
    }

    /// Whether `node` said, at its last welcome, that it lets a call from
    /// elsewhere connect to the local sockets its manifest declares
    /// ([`pill_proto::integrations_exec::INTEGRATION_UNIX_SOCKETS_FEATURE`]),
    /// beside [`Self::confines_integration_egress`] and in macOS's Seatbelt.
    pub fn reaches_integration_unix_sockets(&self, node: &NodeId) -> bool {
        self.integration_unix_sockets.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).copied().unwrap_or(false)
    }

    /// The tier `node` said, at its last welcome, that it holds a call from
    /// elsewhere's network in (`user_netns`, `landlock_tcp`, `seatbelt`,
    /// `appcontainer`;
    /// [`pill_proto::integrations_exec::INTEGRATION_EGRESS_TIER_FEATURES`]),
    /// read alone: `None` for a node that confines none, or says no tier.
    /// `appcontainer` where [`Self::confines_integration_egress`] is false
    /// is Windows without its administrator setup: offline calls alone.
    pub fn integration_confinement_tier(&self, node: &NodeId) -> Option<&'static str> {
        self.integration_confinement_tier.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).copied()
    }

    /// Whether `node` is connected now.
    pub fn node_online(&self, node: &NodeId) -> bool {
        self.outbox.connected(node)
    }

    /// Waits, at most `within`, for `node` to be connected: `true` once it
    /// is ([`Outbox::wait_connected`]).
    pub async fn wait_node(&self, node: &NodeId, within: std::time::Duration) -> bool {
        self.outbox.wait_connected(node, within).await
    }

    /// Whether `node` said, at its last welcome, that it runs what a
    /// profile adds to a run, a probe's cleanup and site check, an install
    /// and a profile's kept secrets, on any system
    /// ([`pill_proto::integrations_exec::INTEGRATION_PROFILES_V2_FEATURE`]).
    pub fn runs_integration_profiles_v2(&self, node: &NodeId) -> bool {
        self.integration_profiles_v2.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).copied().unwrap_or(false)
    }

    /// Whether `node` said, at its last welcome, that it checks a stdio MCP
    /// server's sign-in itself
    /// ([`pill_proto::integrations_exec::INTEGRATION_MCP_PROBE_FEATURE`]).
    pub fn probes_mcp_integrations(&self, node: &NodeId) -> bool {
        self.integration_mcp_probe.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).copied().unwrap_or(false)
    }

    /// Whether `node` said, at its last welcome, that it holds a stdio MCP
    /// server's test tool's answer to the manifest's `test_json_match`
    /// ([`pill_proto::integrations_exec::INTEGRATION_MCP_JSON_PROBE_FEATURE`]).
    pub fn probes_mcp_json_integrations(&self, node: &NodeId) -> bool {
        self.integration_mcp_json_probe.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).copied().unwrap_or(false)
    }

    /// Whether `node` said, at its last welcome, that it purges threads'
    /// sessions for a retention policy
    /// ([`pill_proto::integrations_exec::INTEGRATION_RETENTION_PURGE_FEATURE`]).
    pub fn purges_retention(&self, node: &NodeId) -> bool {
        self.integration_retention_purge.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).copied().unwrap_or(false)
    }

    /// Whether `node` said, at its last welcome, that it holds what triggers
    /// keep to their integration's retention
    /// ([`pill_proto::wire::INTEGRATION_TRIGGER_V3_FEATURE`]); none while it is
    /// away, for nothing it said stands then.
    pub fn bounds_triggers(&self, node: &NodeId) -> Option<bool> {
        self.integration_trigger_v3.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).copied()
    }

    /// Whether `node` said, at its last welcome, that it reads its owner's
    /// own plugin files for the hub
    /// ([`pill_proto::integrations_exec::INTEGRATION_CUSTOM_PLUGINS_FEATURE`]).
    pub fn reads_custom_plugins(&self, node: &NodeId) -> bool {
        self.integration_custom_plugins.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).copied().unwrap_or(false)
    }

    /// Whether `node` said, at its last welcome, that it runs what the third
    /// runtime wave adds
    /// ([`pill_proto::integrations_exec::INTEGRATION_RUNTIME_V3_FEATURE`]).
    pub fn runs_integration_runtime_v3(&self, node: &NodeId) -> bool {
        self.integration_runtime_v3.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).copied().unwrap_or(false)
    }

    /// Whether `node` said, at its last welcome, that it runs a live sign-in
    /// session
    /// ([`pill_proto::integrations_exec::INTEGRATION_OWNER_STEP_STREAM_FEATURE`]).
    pub fn streams_owner_step(&self, node: &NodeId) -> bool {
        self.integration_owner_step_stream.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).copied().unwrap_or(false)
    }

    /// Whether `node` said, at its last welcome, that it takes the code an
    /// owner pastes back to finish a sign-in
    /// ([`pill_proto::integrations_exec::INTEGRATION_OWNER_STEP_INPUT_FEATURE`]).
    pub fn takes_owner_step_input(&self, node: &NodeId) -> bool {
        self.integration_owner_step_input.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).copied().unwrap_or(false)
    }

    /// [`owner_step_input_refusal`] for `node`, before a sign-in the owner
    /// finishes with a pasted code starts there: said while nothing has run,
    /// never once he comes back with the code. None where it takes one.
    pub fn owner_step_input_missing(&self, node: &NodeId) -> Option<String> {
        (self.outbox.connected(node) && !self.takes_owner_step_input(node)).then(|| owner_step_input_refusal(&self.name_of(node)))
    }

    /// Whether `node` said, at its last welcome, that it pipes a run's own
    /// standard input
    /// ([`pill_proto::integrations_exec::INTEGRATION_EXEC_STDIN_FEATURE`]).
    pub fn runs_integration_exec_stdin(&self, node: &NodeId) -> bool {
        self.integration_exec_stdin.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).copied().unwrap_or(false)
    }

    /// Whether `node` said, at its last welcome, that it gives back a run's
    /// standard output as bytes for `output_file`
    /// ([`pill_proto::integrations_exec::INTEGRATION_EXEC_OUTPUT_FILE_FEATURE`]).
    pub fn runs_integration_exec_output_file(&self, node: &NodeId) -> bool {
        self.integration_exec_output_file.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).copied().unwrap_or(false)
    }

    /// Whether `node` said, at its last welcome, that it gives back an
    /// `output_file`'s bytes past 8 MiB, a piece at a time
    /// ([`pill_proto::integrations_exec::INTEGRATION_EXEC_OUTPUT_FILE_STREAM_FEATURE`]).
    pub fn streams_integration_exec_output_file(&self, node: &NodeId) -> bool {
        self.integration_exec_output_file_stream.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).copied().unwrap_or(false)
    }

    /// Whether `node` said, at its last welcome, that it puts files in a
    /// run's own folder before it starts (`input_files`)
    /// ([`pill_proto::integrations_exec::INTEGRATION_EXEC_INPUT_FILES_FEATURE`]).
    pub fn runs_integration_exec_input_files(&self, node: &NodeId) -> bool {
        self.integration_exec_input_files.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).copied().unwrap_or(false)
    }

    /// Whether `node` is there and takes files for a run: why not, asked
    /// before any of them is read.
    pub(crate) fn takes_input_files(&self, node: &NodeId) -> Result<(), String> {
        if !self.outbox.connected(node) {
            return Err(away(&self.name_of(node)));
        }
        if !self.runs_integration_exec_input_files(node) {
            return Err(input_files_refused(&self.name_of(node)));
        }
        Ok(())
    }

    /// Whether `node`, a cloud sandbox's link, said at its last welcome that
    /// it saves files ([`pill_proto::wire::FILE_WRITE_FEATURE`]): where a
    /// thread in that sandbox writes its `output_file`. Never true of an
    /// owner's machine ([`crate::file_write::HubFileWrite::saves_files`] is
    /// theirs).
    pub fn sandbox_saves_files(&self, node: &NodeId) -> bool {
        self.sandbox_file_write.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).copied().unwrap_or(false)
    }

    /// Whether `node` said, at its last welcome, that it runs an owner's
    /// sign-in at a terminal
    /// ([`pill_proto::integrations_exec::INTEGRATION_OWNER_STEP_TERMINAL_FEATURE`]).
    pub fn runs_owner_step_at_a_terminal(&self, node: &NodeId) -> bool {
        self.integration_owner_step_terminal.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).copied().unwrap_or(false)
    }

    /// Whether `node` said, at its last welcome, that it answers an owner's
    /// sign-in at a terminal that waits for a key
    /// ([`pill_proto::integrations_exec::INTEGRATION_OWNER_STEP_TERMINAL_ENTER_FEATURE`]).
    pub fn answers_owner_step_terminal(&self, node: &NodeId) -> bool {
        self.integration_owner_step_terminal_enter.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).copied().unwrap_or(false)
    }

    /// Whether `node` said, at its last welcome, that it runs an OAuth
    /// device sign-in itself
    /// ([`pill_proto::integrations_exec::INTEGRATION_OAUTH_DEVICE_FEATURE`]).
    pub fn signs_in_oauth_device(&self, node: &NodeId) -> bool {
        self.integration_oauth_device.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).copied().unwrap_or(false)
    }

    /// Whether `node` said, at its last welcome, that it writes a run's own
    /// secret config file
    /// ([`pill_proto::integrations_exec::INTEGRATION_SECRET_CONFIG_FILE_FEATURE`]).
    pub fn writes_integration_secret_config_file(&self, node: &NodeId) -> bool {
        self.integration_secret_config_file.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).copied().unwrap_or(false)
    }

    /// Whether `node` said, at its last welcome, that it writes a run's
    /// pinned config file
    /// ([`pill_proto::integrations_exec::INTEGRATION_PINNED_CONFIG_FILE_FEATURE`]).
    pub fn writes_integration_pinned_config_file(&self, node: &NodeId) -> bool {
        self.integration_pinned_config_file.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).copied().unwrap_or(false)
    }

    /// Whether a run on `node` has a `HOME` of the profile's own: it said, at
    /// its last welcome, that it points `HOME` there where a run asks for it
    /// ([`pill_proto::integrations_exec::INTEGRATION_ISOLATE_HOME_FEATURE`]),
    /// or its system does so for every run ([`Files::note_system`]): an older
    /// Linux machine runs one as it always has.
    pub fn isolates_integration_home(&self, node: &NodeId) -> bool {
        let said = self.integration_isolate_home.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).copied().unwrap_or(false);
        said || self.has_own_integration_home(node)
    }

    /// Whether `node`'s system gives every run a `HOME` of the profile's own,
    /// whatever its connection said ([`Files::note_system`]): a Linux one.
    /// Not known is no.
    pub fn has_own_integration_home(&self, node: &NodeId) -> bool {
        self.integration_own_home.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).copied().unwrap_or(false)
    }

    /// Whether `node` said, at its last welcome, that it starts a run in the
    /// folder it names
    /// ([`pill_proto::integrations_exec::INTEGRATION_RUN_FOLDER_FEATURE`]).
    pub fn starts_integrations_in_a_folder(&self, node: &NodeId) -> bool {
        self.integration_run_folder.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).copied().unwrap_or(false)
    }

    /// Whether `node` may be handed a secret its program reads from a file in
    /// the profile's own home, or why not, in words the sheet shows: it said,
    /// at its last welcome, that it writes one
    /// ([`pill_proto::integrations_exec::INTEGRATION_HOME_SECRET_FILES_FEATURE`]),
    /// and its system is one where the program finds it
    /// ([`Files::note_system`]). One that is away is not judged here: it is
    /// sent nothing, and told as away.
    pub fn keeps_home_secret_files(&self, node: &NodeId) -> Result<(), String> {
        let said = |map: &Mutex<HashMap<NodeId, bool>>| map.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).copied();
        let Some(writes) = said(&self.integration_home_secret_files) else { return Ok(()) };
        home_secret_files_gate(writes, said(&self.integration_home_secret_system).unwrap_or(false), &self.name_of(node))
    }

    /// Whether `node` said, at its last welcome, that it signs a profile in
    /// to AWS IAM Identity Center itself
    /// ([`pill_proto::integrations_exec::INTEGRATION_AWS_SSO_FEATURE`]).
    pub fn signs_in_aws_sso(&self, node: &NodeId) -> bool {
        self.integration_aws_sso.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).copied().unwrap_or(false)
    }

    /// Whether `node` said, at its last welcome, that it signs a profile in
    /// to Telegram itself
    /// ([`pill_proto::integrations_exec::INTEGRATION_TELEGRAM_AUTH_FEATURE`]).
    pub fn signs_in_telegram(&self, node: &NodeId) -> bool {
        self.integration_telegram_auth.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).copied().unwrap_or(false)
    }

    /// Whether `node` said, at its last welcome, that it holds Pill's own
    /// Telegram app
    /// ([`pill_proto::integrations_exec::INTEGRATION_TELEGRAM_DEFAULT_APP_FEATURE`]).
    pub fn holds_telegram_app(&self, node: &NodeId) -> bool {
        self.integration_telegram_default_app.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).copied().unwrap_or(false)
    }

    /// Whether `node` said, at its last welcome, that it reads and uploads
    /// AppDrop builds
    /// ([`pill_proto::integrations_exec::INTEGRATION_APPDROP_FEATURE`]).
    pub fn uploads_appdrop(&self, node: &NodeId) -> bool {
        self.integration_appdrop.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).copied().unwrap_or(false)
    }

    /// Whether `node` said, at its last welcome, that it hands the hub a
    /// forge profile's own Git token
    /// ([`pill_proto::integrations_exec::INTEGRATION_GIT_TOKEN_FEATURE`]).
    pub fn hands_git_tokens(&self, node: &NodeId) -> bool {
        self.integration_git_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).copied().unwrap_or(false)
    }

    /// Whether `node` said, at its last welcome, that it reads a built-in
    /// way's secret from an app signed in there
    /// ([`pill_proto::integrations_exec::INTEGRATION_LOCAL_SECRET_IMPORT_FEATURE`]).
    pub fn imports_local_secrets(&self, node: &NodeId) -> bool {
        self.integration_local_secret_import.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).copied().unwrap_or(false)
    }

    /// Whether `node` said, at its last welcome, that it looks for a
    /// sign-in already on that machine and adopts one
    /// ([`pill_proto::integrations_exec::INTEGRATION_LOCAL_SIGNIN_ADOPT_FEATURE`]).
    pub fn adopts_local_signins(&self, node: &NodeId) -> bool {
        self.integration_local_signin_adopt.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).copied().unwrap_or(false)
    }

    /// Whether `node` said it opens a vault for one secret lease and gives a
    /// run a leased value. Not known is no: nothing leased is sent to it.
    pub fn opens_vault_leases(&self, node: &NodeId) -> bool {
        self.integration_vault_lease.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).copied().unwrap_or(false)
    }

    /// Whether `node` said, at its last welcome, that it has macOS ask for a
    /// permission and opens a pane of Privacy & Security
    /// ([`pill_proto::integrations_exec::INTEGRATION_LOCAL_PERMISSION_NATIVE_FEATURE`]).
    pub fn asks_local_permissions(&self, node: &NodeId) -> bool {
        self.integration_local_permission.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).copied().unwrap_or(false)
    }

    /// Whether `node` said, at its last welcome, that it copies a secret
    /// between two of its profiles itself
    /// ([`pill_proto::integrations_exec::INTEGRATION_PROFILE_SECRET_COPY_FEATURE`]).
    pub fn copies_profile_secrets(&self, node: &NodeId) -> bool {
        self.integration_profile_secret_copy.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).copied().unwrap_or(false)
    }

    fn wiping(&self) -> std::sync::MutexGuard<'_, HashMap<ProfileOnNode, tokio::sync::watch::Receiver<()>>> {
        self.wiping.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn unwiped(&self) -> std::sync::MutexGuard<'_, HashMap<ProfileOnNode, Unwiped>> {
        self.unwiped.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The turn of a wipe of a profile's slug on a node: one at a time, and
    /// until it is dropped no order that reads or writes that profile there is
    /// sent ([`Files::integration_checked`]), nor is its MCP server among what
    /// the node may start ([`Files::wipe_pending`]). A removal takes it before
    /// the record says the profile is gone, so nothing of a profile added
    /// since can reach the node first. An order sent before is not waited
    /// for: the wipe ends what it runs.
    pub(crate) async fn wipe_turn(self: &Arc<Self>, key: &ProfileOnNode) -> OwnedWipeTurn {
        let over = self.wipe_slot(key).await;
        WipeTurn { files: self.clone(), key: key.clone(), _over: over }
    }

    /// Does `wipes`, or tells of one, in a task of its own. One it begins in turn
    /// is begun before it is over, so tests wait for both
    /// ([`Files::wipe_tasks_over`]).
    pub(crate) fn spawn_wipes(&self, wipes: impl std::future::Future<Output = ()> + Send + 'static) {
        #[cfg(test)]
        let wipes = {
            let over = self.wipe_tasks.subscribe();
            async move {
                wipes.await;
                drop(over);
            }
        };
        tokio::spawn(wipes);
    }

    /// Tests only: once no task of wipes is under way ([`Files::spawn_wipes`]):
    /// each wipe was done, or given up on and told.
    #[cfg(test)]
    pub(crate) async fn wipe_tasks_over(&self) {
        self.wipe_tasks.closed().await;
    }

    /// Tests only: once `least` wait for the wipe of `key` under way to be over
    /// ([`Files::wiped`]): none of them sends anything before it is.
    #[cfg(test)]
    pub(crate) async fn wipe_waited_for(&self, key: &ProfileOnNode, least: usize) {
        let mut waits = self.wipe_waits.subscribe();
        let waited = waits.wait_for(|waits| self.wiping().get(key).is_some_and(|turn| waits.iter().filter(|wait| wait.same_channel(turn)).count() >= least));
        assert!(waited.await.is_ok(), "its sender is kept here");
    }

    /// Waits until no wipe of `key` is under way, and is the next.
    async fn wipe_slot(&self, key: &ProfileOnNode) -> tokio::sync::watch::Sender<()> {
        loop {
            {
                let mut wiping = self.wiping();
                if !wiping.contains_key(key) {
                    let (over, until) = tokio::sync::watch::channel(());
                    wiping.insert(key.clone(), until);
                    self.wipe_turns.fetch_add(1, Ordering::Relaxed);
                    return over;
                }
            }
            self.wiped(key).await;
        }
    }

    /// Waits while the profile is being wiped, if it is.
    async fn wiped(&self, key: &ProfileOnNode) {
        loop {
            let Some(mut until) = self.wiping().get(key).cloned() else { return };
            #[cfg(test)]
            self.wipe_waits.send_modify(|waits| waits.push(until.clone()));
            // Nothing is ever sent on it: it ends with its turn.
            while until.changed().await.is_ok() {}
        }
    }

    /// A profile was removed, and what it kept on its node is not wiped yet:
    /// which removal this is. Its turn is held.
    pub(crate) fn mark_unwiped(&self, key: &ProfileOnNode) -> u64 {
        self.mark_unwiped_telling(key, None)
    }

    /// [`Files::mark_unwiped`], with who is told of what is left of it. Kept
    /// too, for a hub started again: one that could not be is said in the log.
    pub(crate) fn mark_unwiped_telling(&self, key: &ProfileOnNode, alert: Option<LeftAlert>) -> u64 {
        let removal = self.removals.fetch_add(1, Ordering::Relaxed) + 1;
        self.unwiped().insert(key.clone(), Unwiped { removal, alert });
        if let Some(way) = self.way.get().and_then(std::sync::Weak::upgrade) {
            if let Err(err) = self.used.owe(&self.keys, way.clock.now(), key) {
                eprintln!("pill-hub: that {}/{} is still to be wiped could not be kept: {err}", key.1, key.2);
            }
        }
        removal
    }

    /// What `used` left, which the record says is nobody's any more
    /// ([`crate::integrations::used_places::owed`]), is still to be wiped.
    /// Unless it was wiped since, as another found it so too: what is there by
    /// now is the next one's own.
    async fn mark_owed(&self, used: &Used) -> Result<(), String> {
        let key = used.place();
        let _turn = WipeTurn { files: self, key: key.clone(), _over: self.wipe_slot(&key).await };
        if self.unwiped_since(&key).is_none() && self.used.has(&self.keys, used)? {
            self.mark_unwiped(&key);
        }
        Ok(())
    }

    /// What a wipe of `key` left beside on its machine
    /// ([`crate::integrations::tell_left`]).
    pub(crate) fn tell_left(&self, key: &ProfileOnNode, alert: Option<LeftAlert>, left: &str) {
        crate::integrations::tell_left(self.way.get().and_then(std::sync::Weak::upgrade).as_deref(), key, alert, left);
    }

    /// The removal whose files may still be there, if any.
    pub(crate) fn unwiped_since(&self, key: &ProfileOnNode) -> Option<u64> {
        self.unwiped().get(key).map(|unwiped| unwiped.removal)
    }

    /// The places on `node` still to be wiped, in one order.
    pub(crate) fn unwiped_on(&self, node: &NodeId) -> Vec<ProfileOnNode> {
        let mut owed: Vec<ProfileOnNode> = self.unwiped().keys().filter(|key| key.0 == *node).cloned().collect();
        owed.sort();
        owed
    }

    /// The node said that `removal`'s files are gone: not so of a later one's.
    /// Its turn is held, and what waits for it is told as that ends. Whether it
    /// was that one.
    ///
    /// An error where that could not be kept: it is still to be wiped then, for
    /// a hub started again would wipe what the next one signed in with.
    pub(crate) fn clear_unwiped(&self, key: &ProfileOnNode, removal: u64) -> Result<bool, String> {
        if self.unwiped_since(key) != Some(removal) {
            return Ok(false);
        }
        if let Some(way) = self.way.get().and_then(std::sync::Weak::upgrade) {
            let unkept = |err: String| format!("that it was cleared could not be kept: {err}");
            let gone: Vec<String> = self.used.others(&self.keys, key, None).map_err(unkept)?.into_iter().map(|used| used.by).collect();
            self.used.wiped(&self.keys, way.clock.now(), key).map_err(unkept)?;
            crate::integrations::oauth_pkce::wiped(&way, key, &gone);
        }
        self.unwiped().remove(key);
        Ok(true)
    }

    /// Each place a profile, or a connection's own use, may have left something
    /// at. None where that could not be read, said in the log: what is known of
    /// each by the record alone is wiped then.
    pub(crate) fn used_places(&self) -> Vec<Used> {
        self.used.all(&self.keys).unwrap_or_else(|err| {
            eprintln!("pill-hub: the machines profiles were used on could not be read: {err}");
            Vec::new()
        })
    }

    /// Notes places before anything is left at them. One that could not be
    /// noted is said in the log and stops nothing: it is wiped as its profile is
    /// removed, unless that has moved by then or the hub starts again first.
    /// Whether they were.
    pub(crate) fn note_places(&self, places: Vec<Used>, noting: Noting) -> bool {
        let Some(way) = self.way.get().and_then(std::sync::Weak::upgrade) else { return false };
        let noted = self.used.note(&self.keys, way.clock.now(), places, noting);
        if let Err(err) = &noted {
            eprintln!("pill-hub: the machine a profile is used on could not be noted: {err}");
        }
        noted.is_ok()
    }

    /// Whether a place is known to have been used by that one still: no more
    /// once it is wiped. An error where that could not be read.
    pub(crate) fn still_used(&self, used: &Used) -> Result<bool, String> {
        self.used.has(&self.keys, used)
    }

    /// Whether that one may have left a sign-in there still: a place it is not
    /// listed at, or only looks went to, has none known of. An error where that
    /// could not be read.
    pub(crate) fn may_keep_sign_in(&self, used: &Used) -> Result<bool, String> {
        self.used.may_keep(&self.keys, used)
    }

    /// Whether no place of a profile is listed: one tested all the same was
    /// used by a hub from before the list. An error where that could not be read.
    pub(crate) fn used_nowhere(&self, by: &str) -> Result<bool, String> {
        self.used.lists_none_of(&self.keys, by)
    }

    /// Whether another than `used.by` is known to have used that place, and it
    /// was not wiped since. Not where that could not be read, said in the log.
    pub(crate) fn used_by_another(&self, used: &Used) -> bool {
        self.used.others(&self.keys, &used.place(), Some(&used.by)).map_or_else(
            |err| {
                eprintln!("pill-hub: whether another used {}/{} on its machine could not be read: {err}", used.integration, used.slug);
                false
            },
            |others| !others.is_empty(),
        )
    }

    /// As the hub starts, before any node is on its line: what removed profiles,
    /// and a forge's moved since, left on machines that never said it was gone is
    /// still to be wiped: as its machine is back
    /// ([`crate::integrations::wipes_node_back`]), and before another of the same
    /// slug uses it ([`crate::integrations::used_places`]).
    pub(crate) async fn settle_used(&self, way: &crate::way_in::WayIn) {
        let all = self.used_places();
        if all.is_empty() {
            return;
        }
        let catalog = way.custom_plugins.for_owner();
        let hosted: HashSet<String> = all.iter().filter(|used| catalog.get(&used.integration).is_some_and(|entry| entry.manifest.runtime.mode == pill_plugin::integration::RuntimeMode::RemoteMcp)).map(|used| used.integration.clone()).collect();
        // Read as `all` was, just now.
        let owing = self.used.owing(&self.keys).unwrap_or_default();
        let known = owing.clone();
        let found = way.record.read(move |store| crate::integrations::used_places::settled(store, &all, &known, |integration| hosted.contains(integration))).await;
        let owed = match found {
            Ok(found) => {
                for by in &found.anothers {
                    if let Err(err) = self.used.taken_over(&self.keys, way.clock.now(), by) {
                        eprintln!("pill-hub: that {}/{} is another profile's by now could not be kept: {err}", by.integration, by.slug);
                    }
                }
                found.owed
            }
            // Any other is looked at again as something is to go there.
            Err(err) => {
                eprintln!("pill-hub: what removed profiles left on machines could not be read: {err}");
                owing.into_iter().collect()
            }
        };
        for at in &owed {
            self.mark_unwiped(at);
        }
    }

    /// A profile was signed in anew.
    pub(crate) fn signed_in_anew(&self, profile: &IntegrationProfileId) {
        *self.signed_in.lock().unwrap_or_else(std::sync::PoisonError::into_inner).entry(profile.clone()).or_default() += 1;
    }

    /// How often it was, for telling whether it was since: a check of it moves
    /// nothing here.
    pub(crate) fn times_signed_in(&self, profile: &IntegrationProfileId) -> u64 {
        self.signed_in.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(profile).copied().unwrap_or_default()
    }

    /// Whether a forge profile's last check passed at `host` with the Git token
    /// its machine keeps ([`crate::integrations::git_token_checked_at`]). Where
    /// that cannot be read, or this hub is stopping, it has not.
    pub(crate) async fn git_token_checked(&self, profile: &IntegrationProfileId, host: &str) -> bool {
        let Some(way) = self.way.get().and_then(std::sync::Weak::upgrade) else { return false };
        let id = profile.clone();
        let row = way.record.read_fast(move |store| store.find::<pill_proto::IntegrationProfileRow>(id.as_str())).await.ok().flatten();
        row.is_some_and(|row| way.custom_plugins.for_owner().get(&row.integration_id).is_some_and(|entry| crate::integrations::git_token_checked_at(entry, &row, host)))
    }

    /// Whether a removed profile's sign-in may still be under this slug there.
    pub(crate) fn wipe_pending(&self, key: &ProfileOnNode) -> bool {
        self.wiping().contains_key(key) || self.unwiped().contains_key(key)
    }

    /// Whether nothing is wiped, or still to be, of any of `of`. `wiping` is
    /// this hub's own, held.
    fn none_pending(&self, wiping: &HashMap<ProfileOnNode, tokio::sync::watch::Receiver<()>>, of: &[(ProfileOnNode, Planned)]) -> bool {
        let unwiped = self.unwiped();
        !of.iter().any(|(key, _)| wiping.contains_key(key) || unwiped.contains_key(key))
    }

    /// How many turns to wipe were taken by now, where none of `of` is being
    /// wiped or still to be: what an order of theirs may be let go on.
    fn past_wipes(&self, of: &[(ProfileOnNode, Planned)]) -> Option<u64> {
        let wiping = self.wiping();
        self.none_pending(&wiping, of).then(|| self.wipe_turns.load(Ordering::Relaxed))
    }

    /// Whether no wipe began since an order was let go on `past`: not one
    /// under way, nor one over by now, whose removal the record may not have
    /// said yet as it was read. None can begin while what is given is held, so
    /// an order queued under it is ahead of every later wipe.
    fn still_past(&self, past: &PastWipes<'_>) -> Option<std::sync::MutexGuard<'_, HashMap<ProfileOnNode, tokio::sync::watch::Receiver<()>>>> {
        let wiping = self.wiping();
        (self.none_pending(&wiping, past.of) && self.wipe_turns.load(Ordering::Relaxed) == past.turns).then_some(wiping)
    }

    /// Tests only: whether that is so of any profile of `integration` there.
    #[cfg(test)]
    pub(crate) fn wipes_pending_of(&self, node: &NodeId, integration: &str) -> bool {
        let of = |key: &ProfileOnNode| key.0 == *node && key.1 == integration;
        self.wiping().keys().any(of) || self.unwiped().keys().any(of)
    }

    /// Before anything of a profile starts on its node: what one removed from
    /// under its slug left there is wiped first, now where it was not yet.
    /// Whether it was by this. An error where it could not be: nothing of the
    /// profile may start, for it would start signed in as the one removed.
    pub(crate) async fn ensure_profile_clean(&self, key: &ProfileOnNode) -> Result<bool, IntegrationCallError> {
        use pill_proto::integrations_exec::{IntegrationOp, IntegrationResult};
        self.wiped(key).await;
        if self.unwiped_since(key).is_none() {
            return Ok(false);
        }
        let _turn = WipeTurn { files: self, key: key.clone(), _over: self.wipe_slot(key).await };
        let Some(removal) = self.unwiped_since(key) else { return Ok(false) };
        let (node, integration, profile) = key;
        let op = IntegrationOp::ProfileWipe { integration_id: integration.clone(), profile: profile.clone() };
        // Of whoever had that name there: a profile, or a connection's own use.
        let not_clean = |why: &str| IntegrationCallError::Other(format!("an earlier sign-in that was removed is still on {}, under the same name, and could not be cleared yet: {why}", self.name_of(node)));
        match self.integration_asked(node, op, crate::integrations::WIPE_WAIT, false).await? {
            IntegrationResult::ProfileWiped { left, .. } => {
                // Told first: the machine says it once, so it would be lost with
                // a wipe that could not be kept as done.
                if let Some(left) = left {
                    let alert = self.unwiped().get(key).and_then(|unwiped| unwiped.alert.clone());
                    self.tell_left(key, alert, &left);
                }
                self.clear_unwiped(key, removal).map_err(|why| not_clean(&why))?;
                Ok(true)
            }
            IntegrationResult::Refused { reason } => Err(not_clean(&reason)),
            _ => Err(not_clean("the machine answered something else")),
        }
    }

    /// Whether what a machine starts by itself may be started under each of `of`
    /// now, an MCP server or a trigger: no order of it passes
    /// [`Files::may_go`], so it is held to the same here. Never under a slug
    /// where what one gone by now left is still there, whether or not that is
    /// known to be to do ([`crate::integrations::used_places`]); and each that
    /// may is noted as used first, or as only looked at where `what` starts does
    /// no more ([`StartedThere::looks`]). It waits for no wipe, and begins none
    /// ([`Files::may_start`] does).
    ///
    /// One noted already for as much, where no other is, is told from the list
    /// alone: the record is read for the rest. An error, for all of `of`
    /// together, where the list does not answer, or a row the rest are told by
    /// does not read: those of the integrations they name, never another's. So
    /// who asks for several integrations asks for each apart, or one's row would
    /// keep the others from starting
    /// ([`crate::mcp_proxy::McpHub::push_catalogs`]).
    pub(crate) async fn starts(&self, of: &[Starting], what: StartedThere) -> Result<Vec<Starts>, String> {
        let looks = what.looks();
        let way = self.way.get().and_then(std::sync::Weak::upgrade);
        loop {
            // Taken since, all of it is looked at again: one removed and wiped
            // meanwhile would be noted as using what is the next one's.
            let turns = {
                let _wiping = self.wiping();
                self.wipe_turns.load(Ordering::Relaxed)
            };
            let (mut starts, mut asked) = (Vec::with_capacity(of.len()), Vec::new());
            for (key, profile) in of {
                let by = profile.as_ref().map(|profile| profile.as_str());
                starts.push(if self.wipe_pending(key) { Starts::Owed(None) } else { Starts::Clean });
                if way.is_none() || starts.last() != Some(&Starts::Clean) {
                    continue;
                }
                let others = self.used.others(&self.keys, key, by)?;
                let noted = match by {
                    Some(by) if looks => self.used.has(&self.keys, &Used::of(key, by))?,
                    // Only looked at so far, it is noted again: as used.
                    Some(by) => self.used.may_keep(&self.keys, &Used::of(key, by))?,
                    None => false,
                };
                if !(noted && others.is_empty()) {
                    asked.push((starts.len() - 1, key.clone(), profile.clone(), others));
                }
            }
            let Some(way) = way.as_ref().filter(|_| !asked.is_empty()) else { return Ok(starts) };
            let looked = way.record.read(move |store| {
                let mut looked = Vec::with_capacity(asked.len());
                for (at, key, profile, others) in asked {
                    let planned = match profile {
                        Some(profile) => Planned::Profile(profile),
                        None => store.integration_connection_of(&key.1)?.map_or(Planned::Unconnected, |connection| Planned::Connection(connection.id)),
                    };
                    if !crate::integrations::profile_still_on(store, &key, &planned, Errand::Run)? {
                        looked.push((at, Starts::Gone, None));
                        continue;
                    }
                    let mut owed = None;
                    for used in others {
                        if crate::integrations::used_places::owed(store, &used)? {
                            owed = Some(used);
                            break;
                        }
                    }
                    let tested = match &planned {
                        Planned::Profile(id) if looks => store.find::<pill_proto::IntegrationProfileRow>(id.as_str())?.is_some_and(|row| row.last_tested_at.is_some()),
                        _ => false,
                    };
                    looked.push(match owed {
                        Some(used) => (at, Starts::Owed(Some(used)), None),
                        None => (at, Starts::Clean, planned.by().map(|by| (Used::of(&key, by), tested))),
                    });
                }
                Ok(looked)
            });
            let looked = looked.await.map_err(|err| err.to_string())?;
            let mut places = Vec::new();
            for (at, found, used) in looked {
                starts[at] = found;
                places.extend(used.filter(|(used, _)| !self.outbox.is_sandbox_link(&used.node)));
            }
            // As an order's is ([`Files::may_go`]): no wipe begins meanwhile.
            let _wiping = self.wiping();
            if self.wipe_turns.load(Ordering::Relaxed) != turns || places.iter().any(|(used, _)| self.unwiped_since(&used.place()).is_some()) {
                continue;
            }
            if looks {
                for (used, tested) in places {
                    self.note_places(vec![used], Noting::Look { tested });
                }
            } else {
                self.note_places(places.into_iter().map(|(used, _)| used).collect(), Noting::Use);
            }
            return Ok(starts);
        }
    }

    /// Before an MCP server or a trigger of `profile` (none: its connection's
    /// own use) starts on its machine: what another left under its slug there
    /// is wiped first ([`Files::ensure_profile_clean`]), and the place noted for
    /// `what` starts ([`Files::starts`]). Whether a wipe was waited for; none
    /// where it was removed or moved. An error where it could not be wiped, or
    /// that is not known: it may not start.
    pub(crate) async fn may_start(&self, key: &ProfileOnNode, profile: Option<&IntegrationProfileId>, what: StartedThere) -> Result<Option<bool>, IntegrationCallError> {
        let of = [(key.clone(), profile.cloned())];
        let unread = |err: String| IntegrationCallError::NotSent { why: format!("whether an earlier sign-in is still there under the same name could not be read: {err}"), transport: false };
        let mut waited = false;
        loop {
            match self.starts(&of, what).await.map_err(unread)?.pop() {
                Some(Starts::Owed(used)) => {
                    if let Some(used) = used {
                        self.mark_owed(&used).await.map_err(unread)?;
                    }
                    self.ensure_profile_clean(key).await?;
                    waited = true;
                }
                Some(Starts::Clean) => return Ok(Some(waited)),
                Some(Starts::Gone) | None => return Ok(None),
            }
        }
    }

    /// Whether an order may go to its node now: `of` is each profile it reads or
    /// writes there, with what it was `planned` for (that very one, a
    /// connection's own use, a setup before there is one). One, but for a copy
    /// between two ([`Files::integration_for_profile_copy`]). What a removed one
    /// left there under a slug is wiped first
    /// ([`Files::ensure_profile_clean`]); then the record must hold each profile
    /// or connection still ([`crate::integrations::profile_still_on`]), whether
    /// or not a wipe was pending: an order of a removed one's, sent after its
    /// wipe, would put back what was wiped, for the next of that name to find,
    /// or open a browser for a connection that is gone. But for one that only
    /// clears, locks or looks.
    ///
    /// Where one gone by now used that place, and it was never wiped (its
    /// removal did not know of it), that is wiped first too. And before anything
    /// can be left there, the place is noted as used
    /// ([`crate::integrations::used_places`]): only looked at, by an order that
    /// leaves no sign-in there.
    ///
    /// Given is what it may go on ([`Files::past_wipes`]): held to that again as
    /// it is queued ([`Files::still_past`]). Any error is of an order never
    /// sent ([`IntegrationCallError::not_sent`]), a failed wipe's too.
    async fn may_go(&self, of: &[(ProfileOnNode, Planned)], op: &pill_proto::integrations_exec::IntegrationOp, finishing: bool) -> Result<u64, IntegrationCallError> {
        use pill_proto::integrations_exec::IntegrationOp;
        let keeps_nothing = matches!(op, IntegrationOp::ProfileSecretClear { .. } | IntegrationOp::ProfileSecretsStatus { .. } | IntegrationOp::ExtensionPairCancel { .. } | IntegrationOp::ExtensionPairRevoke { .. } | IntegrationOp::VaultLock { .. });
        // A program's own test, or a token read, signs nothing in. An MCP server
        // started for its check is the server itself, which may.
        let looks = matches!(op, IntegrationOp::Probe { mcp: None, .. } | IntegrationOp::ProfileGitToken { .. });
        let errand = match op {
            IntegrationOp::Exec { .. } if finishing => Errand::Finish,
            IntegrationOp::Exec { .. } => Errand::Run,
            _ => Errand::Setup,
        };
        loop {
            for (key, _) in of {
                if self.wipe_pending(key) {
                    crate::reads::built_on_heap(|| self.ensure_profile_clean(key)).await.map_err(IntegrationCallError::before_sent)?;
                }
            }
            // One removed as another was wiped: each is looked at again.
            let Some(turns) = self.past_wipes(of) else { continue };
            let Some(way) = self.way.get().and_then(std::sync::Weak::upgrade).filter(|_| !keeps_nothing) else { return Ok(turns) };
            let unread = |err: &str| IntegrationCallError::NotSent { why: unread(of, err), transport: false };
            let mut asked = Vec::with_capacity(of.len());
            for (key, planned) in of {
                let others = self.used.others(&self.keys, key, planned.by()).map_err(|err| unread(&err))?;
                asked.push((key.clone(), planned.clone(), others));
            }
            let looked = way.record.read(move |store| {
                let mut tested = false;
                for (key, planned, others) in &asked {
                    if !crate::integrations::profile_still_on(store, key, planned, errand)? {
                        return Ok(MayGo::Gone(planned.gone()));
                    }
                    for used in others {
                        if crate::integrations::used_places::owed(store, used)? {
                            return Ok(MayGo::Owed(used.clone()));
                        }
                    }
                    if let Planned::Profile(id) = planned {
                        tested |= looks && store.find::<pill_proto::IntegrationProfileRow>(id.as_str())?.is_some_and(|row| row.last_tested_at.is_some());
                    }
                }
                Ok(MayGo::Goes { tested })
            });
            let tested = match looked.await.map_err(|err| unread(&err.to_string()))? {
                MayGo::Goes { tested } => tested,
                MayGo::Gone(why) => return Err(IntegrationCallError::NotSent { why: why.into(), transport: false }),
                MayGo::Owed(used) => {
                    self.mark_owed(&used).await.map_err(|err| unread(&err))?;
                    continue;
                }
            };
            // Under the same hold an order is queued: noted once its wipe is
            // over, a place would be known as used by one that is gone.
            let past = PastWipes { of, turns };
            let Some(_wiping) = self.still_past(&past) else { continue };
            if errand != Errand::Finish {
                let places = of.iter().filter(|(key, _)| !self.outbox.is_sandbox_link(&key.0)).filter_map(|(key, planned)| Some(Used::of(key, planned.by()?))).collect();
                self.note_places(places, if looks { Noting::Look { tested } } else { Noting::Use });
            }
            return Ok(turns);
        }
    }

    /// An integration run on the node that keeps it, or a step of an
    /// extension's setup there, waited for at most `wait`. Refused at once
    /// for a node that is away or does not run them. The order's id is the
    /// hub's own; nothing secret is in it. Why it failed, in words; see
    /// [`Files::integration_checked`] to tell a machine away or silent from
    /// the rest.
    ///
    /// One of a profile goes by [`Files::integration_planned`] instead.
    pub async fn integration(&self, node: &NodeId, op: pill_proto::integrations_exec::IntegrationOp, wait: Duration) -> Result<pill_proto::integrations_exec::IntegrationResult, String> {
        self.integration_checked(node, op, wait).await.map_err(IntegrationCallError::into_message)
    }

    /// [`Files::integration`] of an order that reads or writes what a profile
    /// keeps there: `planned` is what it was planned for. Refused once that is
    /// removed or disconnected, whoever has its slug by then
    /// ([`Files::may_go`]).
    pub async fn integration_planned(&self, node: &NodeId, planned: &Planned, op: pill_proto::integrations_exec::IntegrationOp, wait: Duration) -> Result<pill_proto::integrations_exec::IntegrationResult, String> {
        self.integration_checked_planned(node, planned, op, wait).await.map_err(IntegrationCallError::into_message)
    }

    /// [`Files::integration_planned`] for a profile by its id. None is what
    /// nothing is connected for ([`Planned::Unconnected`]), which no disconnect
    /// refuses: a connection's own use says its connection there instead.
    pub async fn integration_for_profile(&self, node: &NodeId, profile: Option<&IntegrationProfileId>, op: pill_proto::integrations_exec::IntegrationOp, wait: Duration) -> Result<pill_proto::integrations_exec::IntegrationResult, String> {
        self.integration_planned(node, &profile.cloned().map_or(Planned::Unconnected, Planned::Profile), op, wait).await
    }

    /// [`Files::integration_for_profile`] of a copy between two profiles of one
    /// machine ([`pill_proto::integrations_exec::IntegrationOp::ProfileSecretCopy`]),
    /// planned for that very pair: refused once either is removed, and never
    /// sent before what a removed one left under either slug is wiped, or the
    /// copy could read one removed profile's secret or be taken by the wipe of
    /// another.
    pub(crate) async fn integration_for_profile_copy(&self, node: &NodeId, from: &IntegrationProfileId, to: &IntegrationProfileId, op: pill_proto::integrations_exec::IntegrationOp, wait: Duration) -> Result<pill_proto::integrations_exec::IntegrationResult, String> {
        self.integration_of(node, Some(from), &Planned::Profile(to.clone()), op, wait, false).await.map_err(IntegrationCallError::into_message)
    }

    /// [`Files::integration_planned`] of a run that only ends, or asks after,
    /// what that very profile began on `node` (a metered session, a spend
    /// waiting on its owner): it goes there after the profile has moved to
    /// another machine too, where its own sign-in is still. Never once the
    /// profile is removed. Any other run goes only to the machine that keeps it.
    pub(crate) async fn integration_finishing(&self, node: &NodeId, planned: &Planned, op: pill_proto::integrations_exec::IntegrationOp, wait: Duration) -> Result<pill_proto::integrations_exec::IntegrationResult, String> {
        self.integration_of(node, None, planned, op, wait, true).await.map_err(IntegrationCallError::into_message)
    }

    /// Whether `node` is there and may be sent `op` now: what
    /// [`Files::integration`] refuses at once, asked before something good
    /// once is spent on the run (an approved draft's yes).
    pub(crate) fn integration_ready(&self, node: &NodeId, op: &pill_proto::integrations_exec::IntegrationOp) -> Result<(), String> {
        if !self.outbox.connected(node) {
            return Err(away(&self.name_of(node)));
        }
        self.integration_gates(node, op)
    }

    /// As [`Files::integration`], telling apart why it did not run: its
    /// machine gone or silent once it was sent
    /// ([`IntegrationCallError::Transport`]), never sent, its machine away or
    /// from before among why ([`IntegrationCallError::NotSent`]), or anything
    /// else (an unexpected answer).
    pub(crate) async fn integration_checked(&self, node: &NodeId, op: pill_proto::integrations_exec::IntegrationOp, wait: Duration) -> Result<pill_proto::integrations_exec::IntegrationResult, IntegrationCallError> {
        // Said by whoever plans it, or a removed profile's could not be told:
        // taken as for no profile, one of `default` would go whoever has it.
        if op.profile_scope().is_some() && self.way.get().is_some() {
            return Err(unsaid("which profile it is for"));
        }
        self.integration_checked_planned(node, &Planned::Unconnected, op, wait).await
    }

    /// [`Files::integration_checked`], as [`Files::integration_planned`].
    pub(crate) async fn integration_checked_planned(&self, node: &NodeId, planned: &Planned, op: pill_proto::integrations_exec::IntegrationOp, wait: Duration) -> Result<pill_proto::integrations_exec::IntegrationResult, IntegrationCallError> {
        // Said by whoever plans it, as above.
        if op.copies_from().is_some() && self.way.get().is_some() {
            return Err(unsaid("which profile it copies from"));
        }
        self.integration_of(node, None, planned, op, wait, false).await
    }

    /// An order past the wipe of each profile it reads or writes there, never
    /// beside one, nor on what a removed one left ([`Files::may_go`]): one
    /// removed between that look and the order being queued has it looked at
    /// again, not sent. No turn is held while it runs: a removal ends it.
    /// `from`: the profile a copy reads. `finishing`:
    /// [`Files::integration_finishing`].
    async fn integration_of(&self, node: &NodeId, from: Option<&IntegrationProfileId>, planned: &Planned, mut op: pill_proto::integrations_exec::IntegrationOp, wait: Duration, finishing: bool) -> Result<pill_proto::integrations_exec::IntegrationResult, IntegrationCallError> {
        let on = |(integration, slug): (&str, &str), planned: Planned| ((node.clone(), integration.to_owned(), slug.to_owned()), planned);
        let from = || from.cloned().map_or(Planned::Unconnected, Planned::Profile);
        let of: Vec<_> = op.copies_from().map(|scope| on(scope, from())).into_iter().chain(op.profile_scope().map(|scope| on(scope, planned.clone()))).collect();
        if of.is_empty() {
            return self.integration_asked(node, op, wait, false).await;
        }
        loop {
            let past = PastWipes { of: &of, turns: Box::pin(self.may_go(&of, &op, finishing)).await? };
            #[cfg(test)]
            self.outbox.paused(LET_GO).await;
            match self.integration_queued(node, op, wait, false, Some(&past)).await {
                Ok(answer) => return Ok(answer),
                Err(Unanswered::Failed(err)) => return Err(err),
                Err(Unanswered::HeldBack(held)) => op = *held,
            }
        }
    }

    /// As [`Files::integration_checked`], bound to the connection it goes on
    /// ([`Files::ask_on_connection`]): for a read that may be asked again
    /// once its machine is back (a piece of a kept output), never for a run.
    pub(crate) async fn integration_read(&self, node: &NodeId, op: pill_proto::integrations_exec::IntegrationOp, wait: Duration) -> Result<pill_proto::integrations_exec::IntegrationResult, IntegrationCallError> {
        self.integration_asked(node, op, wait, true).await
    }

    /// Either, of no profile's or a wipe itself: nothing holds it back.
    async fn integration_asked(&self, node: &NodeId, op: pill_proto::integrations_exec::IntegrationOp, wait: Duration, on_connection: bool) -> Result<pill_proto::integrations_exec::IntegrationResult, IntegrationCallError> {
        self.integration_queued(node, op, wait, on_connection, None).await.map_err(|ended| match ended {
            Unanswered::Failed(err) => err,
            Unanswered::HeldBack(_) => unreachable!("only an order let go past a wipe is held back"),
        })
    }

    /// Queues `op` and waits for its answer. `past`: given back unsent where a
    /// wipe began since it was let go on that.
    async fn integration_queued(&self, node: &NodeId, mut op: pill_proto::integrations_exec::IntegrationOp, wait: Duration, on_connection: bool, past: Option<&PastWipes<'_>>) -> Result<pill_proto::integrations_exec::IntegrationResult, Unanswered> {
        // Refused from here to its queueing, it was never sent, and says so.
        let gone = || IntegrationCallError::NotSent { why: away(&self.name_of(node)), transport: true };
        if !self.outbox.connected(node) {
            return Err(gone().into());
        }
        // A node without Pill's own secret helper could not read an order
        // that names it: it is sent the system's, as before there was one.
        if !self.has_integration_secret_env_helper(node) {
            op.lower_secret_env_helper();
        }
        #[cfg(test)]
        self.outbox.paused(GATES_READ).await;
        if let Err(why) = self.integration_gates(node, &op) {
            // Gone while its gates were read: its absence, not a machine from before.
            if !self.outbox.connected(node) {
                return Err(gone().into());
            }
            return Err(IntegrationCallError::NotSent { why, transport: false }.into());
        }
        use pill_proto::integrations_exec::{refused_for_restart, IntegrationAnswer, IntegrationResult};
        let id = self.order_id("integration");
        let order = HubFrame::Integration(pill_proto::integrations_exec::IntegrationOrder { id: id.clone(), op });
        match (self.ask_waiting(node, id, &order, wait, on_connection, past).await, order) {
            // Refused only for the machine's own stop or restart: it never
            // ran, and nothing about the call is why.
            (Ok(NodeFrame::IntegrationAnswer(IntegrationAnswer { result: IntegrationResult::Refused { reason }, .. })), _) if refused_for_restart(&reason) => Err(IntegrationCallError::NotSent { why: reason, transport: true }.into()),
            (Ok(NodeFrame::IntegrationAnswer(answer)), _) => Ok(answer.result),
            (Ok(_), _) => Err(IntegrationCallError::Other("the machine answered something else".into()).into()),
            (Err(AskEnded::HeldBack), HubFrame::Integration(order)) => Err(Unanswered::HeldBack(Box::new(order.op))),
            // Never queued: its connection ended first.
            (Err(ended @ AskEnded::NotSent), _) => Err(IntegrationCallError::NotSent { why: ended.said().into(), transport: true }.into()),
            (Err(ended), _) => Err(IntegrationCallError::Transport(ended.said().into()).into()),
        }
    }

    /// Whether `node` may be sent `op` at all: refused, in words, by the
    /// pill.dev it runs or what it can confine.
    pub(crate) fn integration_gates(&self, node: &NodeId, op: &pill_proto::integrations_exec::IntegrationOp) -> Result<(), String> {
        if !self.runs_integrations(node) {
            return Err(format!("{} runs a pill.dev from before integrations run for other machines: update this machine's pill.dev, then retry", self.name_of(node)));
        }
        // What a profile adds to a run, a probe's cleanup and site check, an
        // install and a profile's kept secrets are never dropped by a node
        // that does not know them; and a call from elsewhere is never run
        // unconfined. Each refused as it is: a node from before is updated,
        // a system that cannot confine never is.
        let held = self.calls_held(node);
        container_gate(op, held, &self.name_of(node))?;
        // What a Windows container may be sent at all, it holds whole: an
        // offline run needs no way to the network.
        let (sandbox, egress) = (held.sandbox || held.container, held.egress || held.container);
        integration_gate(op, self.runs_integration_profiles_v2(node), sandbox, egress, self.runs_integration_exec_helpers(node), &self.name_of(node))?;
        // An older node would drop the address ranges without a word, and run
        // the program with no network at all.
        egress_cidrs_gate(op, self.reaches_integration_cidrs(node), &self.name_of(node))?;
        egress_ports_gate(op, self.reaches_integration_egress_ports(node), &self.name_of(node))?;
        // An older node would drop the sockets without a word, and the
        // program would find its daemon gone.
        unix_sockets_gate(op, self.reaches_integration_unix_sockets(node), self.integration_confinement_tier(node), &self.name_of(node))?;
        // An older node would drop the MCP check and pass the probe on its
        // program being found.
        if op.needs_mcp_probe_feature() && !self.probes_mcp_integrations(node) {
            return Err(format!("{} runs a pill.dev from before MCP servers' sign-ins were checked: update this machine's pill.dev, then retry", self.name_of(node)));
        }
        // An older node would drop the JSON check of the test tool's answer,
        // or refuse it, and a server that returns its own error as an
        // ordinary answer would pass.
        if op.needs_mcp_json_probe_feature() && !self.probes_mcp_json_integrations(node) {
            return Err(format!("{} runs a pill.dev from before MCP servers' test answers were checked: update this machine's pill.dev, then retry", self.name_of(node)));
        }
        // An older node would not know the order at all: said plainly here.
        // An older node would not know it: its threads start a fresh
        // session instead (the hub's own fallback).
        if op.needs_retention_purge_feature() && !self.purges_retention(node) {
            return Err(format!("{} runs a pill.dev from before retention purges", self.name_of(node)));
        }
        // One from before was never sent a trigger whose state this purges.
        if op.needs_trigger_v3_feature() && !self.bounds_triggers(node).unwrap_or(false) {
            return Err(format!("{} runs a pill.dev from before triggers' retention", self.name_of(node)));
        }
        if op.needs_custom_plugins_feature() && !self.reads_custom_plugins(node) {
            return Err(format!("{} runs a pill.dev from before plugins of your own: update pill.dev on that machine, then retry", self.name_of(node)));
        }
        // An older node would drop a probe's JSON check (and pass a test
        // that exits 0 signed out), a profile's file variables or the
        // integration's own output redaction (and hand back a card
        // number), or fail to read the owner's sign-out step.
        runtime_v3_gate(op, self.runs_integration_runtime_v3(node), &self.name_of(node))?;
        // An older node would refuse a live sign-in as an order it cannot
        // read: said plainly here, before anything starts.
        if op.needs_owner_step_stream_feature() && !self.streams_owner_step(node) {
            return Err(format!("{} runs a pill.dev from before live sign-in sessions: update pill.dev on that machine, then retry", self.name_of(node)));
        }
        // An older node would run the sign-in on an empty input, or refuse
        // its second step as one it cannot read.
        owner_step_input_gate(op, self.takes_owner_step_input(node), &self.name_of(node))?;
        // An older node would drop a run's own standard input without a
        // word and run the program on an empty one (`gh api --input -`).
        if op.needs_exec_stdin_feature() && !self.runs_integration_exec_stdin(node) {
            return Err(format!("{} runs a pill.dev from before integration stdin piping: update pill.dev on that machine, then retry", self.name_of(node)));
        }
        // An older node would drop `raw_stdout` and give back lossy text in
        // place of the bytes `output_file` writes.
        if op.needs_exec_output_file_feature() && !self.runs_integration_exec_output_file(node) {
            return Err(format!("{} runs a pill.dev from before integration output files: update pill.dev on that machine, then retry", self.name_of(node)));
        }
        // An older node would cut a large output at 8 MiB, and keeps none
        // to be read a piece at a time.
        if op.needs_exec_output_file_stream_feature() && !self.streams_integration_exec_output_file(node) {
            return Err(large_output_refused(&self.name_of(node)));
        }
        // An older node would drop a run's files without a word and run the
        // program in an empty folder, and knows none staged for one.
        if op.needs_exec_input_files_feature() && !self.runs_integration_exec_input_files(node) {
            return Err(input_files_refused(&self.name_of(node)));
        }
        // An older node would run a sign-in that opens its window only at a
        // terminal on pipes, where it fails at once.
        owner_step_terminal_gate(op, self.runs_owner_step_at_a_terminal(node), &self.name_of(node))?;
        // An older node would leave the sign-in waiting for a key until its
        // time ran out.
        owner_step_terminal_enter_gate(op, self.answers_owner_step_terminal(node), &self.name_of(node))?;
        // An older node would drop the ask and run the program with no
        // words of its own, or say it signed out with the token still kept.
        oauth_device_gate(op, self.signs_in_oauth_device(node), &self.name_of(node))?;
        // An older node would drop the secret config file without a word,
        // and the tool would read its owner's own config in its place.
        secret_config_file_gate(op, self.writes_integration_secret_config_file(node), &self.name_of(node))?;
        // An older node would drop the pinned config file without a word,
        // and the tool would read the config of the folder it runs in.
        pinned_config_file_gate(op, self.writes_integration_pinned_config_file(node), &self.name_of(node))?;
        // An older node would drop the ask without a word, and on macOS the
        // tool would read and write its owner's own home.
        isolate_home_gate(op, self.isolates_integration_home(node), &self.name_of(node))?;
        // One that does not say it holds a browser for a call from elsewhere
        // is never sent a call for one, however it was planned: a machine may
        // have come back since as an older pill.dev, or on a kernel that
        // cannot. Not known is no.
        crate::integrations::held_browser_gate(op, || self.way.get().and_then(std::sync::Weak::upgrade).is_some_and(|way| way.places.nodes.get().is_some_and(|nodes| nodes.says(node, pill_proto::integrations_exec::INTEGRATION_REMOTE_BROWSER_FEATURE))), &self.name_of(node))?;
        // An older node would drop the folder without a word, and delete
        // what the tool made with its throwaway one.
        if op.needs_run_folder_feature() && !self.starts_integrations_in_a_folder(node) {
            return Err(crate::integrations::run_folder_update(&self.name_of(node)));
        }
        // An older node would start the program signed out, to open a
        // sign-in of its own on that machine.
        if op.needs_home_secret_files_feature() {
            self.keeps_home_secret_files(node)?;
        }
        // An older node would run the CLI's own `aws sso login`, whose cache
        // is the person's `~/.aws`, and hand the program no credentials.
        aws_sso_gate(op, self.signs_in_aws_sso(node), &self.name_of(node))?;
        // An older node would run Telegram's server signed out, or refuse a
        // prompt's answer; one built without Pill's Telegram app can do
        // neither.
        telegram_auth_gate(op, self.signs_in_telegram(node), self.holds_telegram_app(node), &self.name_of(node))?;
        // An older node would refuse an AppDrop order as one it cannot read:
        // said plainly here, before anything is registered at AppDrop.
        appdrop_gate(op, self.uploads_appdrop(node), &self.name_of(node))?;
        // An older node would refuse it as an order it does not know.
        if op.needs_git_token_feature() && !self.hands_git_tokens(node) {
            return Err(format!("{} runs a pill.dev from before forge profiles' Git tokens: update pill.dev on that machine, then retry", self.name_of(node)));
        }
        // An older node would refuse the order as one it cannot read: said
        // plainly, with the way that works there.
        local_secret_import_gate(op, self.imports_local_secrets(node))?;
        local_signin_gate(op, self.adopts_local_signins(node), &self.name_of(node))?;
        // An older node would not know a vault order, and would drop a
        // leased value without a word: never sent one (fails closed).
        if op.needs_vault_lease_feature() && !self.opens_vault_leases(node) {
            return Err(format!("{} runs a pill.dev from before vault secret leases: update pill.dev on that machine, then retry", self.name_of(node)));
        }
        // An older node would refuse either as an order it cannot read.
        local_permission_gate(op, self.asks_local_permissions(node), &self.name_of(node))?;
        profile_secret_copy_gate(op, self.copies_profile_secrets(node), &self.name_of(node))?;
        Ok(())
    }

    /// A connection's reader run on a node, waited for at most `wait`
    /// (a read may take minutes). The order's id is the hub's own.
    pub async fn run_reader(&self, node: &NodeId, mut order: pill_proto::wire::ReaderRunOrder, wait: Duration) -> Result<pill_proto::wire::ReaderRunFrame, String> {
        let id = self.order_id("reader-run");
        order.id = id.clone();
        match self.ask_within(node, id, HubFrame::RunReader(order), wait).await? {
            NodeFrame::ReaderRunResult(ran) => Ok(ran),
            _ => Err("the machine answered something else".into()),
        }
    }

    /// A harness's own account on the member's machines (Muse Code alone):
    /// how it stands on every paired machine, or on the one named; a
    /// sign-in started or called off, or a sign-out, on the one named. One
    /// row per machine, by name: one away, from before, slow or failing
    /// says so in its own row and never holds up the others. The member's
    /// alone; what a node says is passed on and kept nowhere.
    ///
    /// `hub_holds`: the hub holds a signed-in account of the harness
    /// ([`hub_holds_sign_in`]). Its nodes then run on the hub's grants, so a
    /// sign-in, a sign-in called off or a sign-out on a machine is refused;
    /// how each stands is still read, so a sign-in left on one shows.
    pub async fn harness_sign_in(&self, harness: &str, node: Option<&NodeId>, action: HarnessSignInAction, hub_holds: bool, told: Option<&HashSet<NodeId>>) -> Result<(String, Vec<NodeHarnessSignIn>), String> {
        let harness = pill_proto::api::harness_id(harness);
        if !SIGNS_IN_ON_NODES.contains(&harness.as_str()) {
            return Err(format!("{harness} does not sign in on a machine from here"));
        }
        if hub_holds && action != HarnessSignInAction::Status {
            return Err(HUB_HOLDS_MUSE.into());
        }
        if action != HarnessSignInAction::Status && node.is_none() {
            return Err("name the machine to sign in on".into());
        }
        let mut paired: Vec<crate::keys::Paired> = self.keys.nodes().into_iter().filter(|known| !known.revoked).collect();
        if let Some(node) = node {
            paired.retain(|known| &known.id == node);
            if paired.is_empty() {
                return Err(format!("no machine is paired as {node}"));
            }
        }
        // A thread's: only the machines it is told of are ever asked (TP-2
        // Review 2 R3), never every machine with the rows cut afterwards.
        paired.retain(|known| node_told(told, &known.id));
        paired.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then_with(|| a.id.as_str().cmp(b.id.as_str())));
        let asks = paired.into_iter().map(|known| self.harness_sign_in_on(known, &harness, action));
        Ok((harness.clone(), futures_util::future::join_all(asks).await))
    }

    /// One machine's row of [`Files::harness_sign_in`].
    async fn harness_sign_in_on(&self, known: crate::keys::Paired, harness: &str, action: HarnessSignInAction) -> NodeHarnessSignIn {
        let row = NodeHarnessSignIn {
            node: known.id.clone(),
            name: known.name.clone(),
            online: false,
            supported: false,
            state: String::new(),
            label: None,
            avatar_url: None,
            verification_url: None,
            user_code: None,
            usage: None,
            error: None,
        };
        if !self.outbox.connected(&known.id) {
            return NodeHarnessSignIn {
                state: HARNESS_SIGN_IN_OFFLINE.into(),
                error: Some(format!("{} is away: sign in once it is back, or run `pill-node sign-in {harness}` on it", known.name)),
                ..row
            };
        }
        let supported = self.harness_sign_in.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(&known.id).copied().unwrap_or(false);
        let row = NodeHarnessSignIn { online: true, ..row };
        if !supported {
            return NodeHarnessSignIn {
                state: HARNESS_SIGN_IN_UNSUPPORTED.into(),
                error: Some(format!("{} runs a Pill version from before in-app sign-in: update it, or run `pill-node sign-in {harness}` on it", known.name)),
                ..row
            };
        }
        let row = NodeHarnessSignIn { supported: true, ..row };
        let id = self.order_id("harness-sign-in");
        let order = HubFrame::HarnessSignIn(HarnessSignInOrder { id: id.clone(), harness: harness.to_owned(), action });
        match self.ask(&known.id, id, order).await {
            Ok(NodeFrame::HarnessSignInState(state)) => NodeHarnessSignIn {
                state: state.state,
                label: state.label,
                avatar_url: state.avatar_url,
                verification_url: state.verification_url,
                user_code: state.user_code,
                usage: state.usage,
                error: state.error,
                ..row
            },
            Ok(_) => NodeHarnessSignIn { state: HARNESS_SIGN_IN_ERROR.into(), error: Some("the machine answered something else".into()), ..row },
            Err(why) => NodeHarnessSignIn { state: HARNESS_SIGN_IN_ERROR.into(), error: Some(why), ..row },
        }
    }

    /// An installed harness's CLI on the member's machines: how it stands
    /// against its newest release (`Status`, as last checked; `Check`,
    /// looked up now) on every paired machine but a cloud sandbox, or on
    /// the one named; an update applied or called off on the one named.
    /// One row per machine, by name: one away, from before, slow or failing
    /// says so in its own row and never holds up the others. The member's
    /// alone; what a node says is passed on and kept nowhere.
    pub async fn harness_updates(&self, harness: &str, node: Option<&NodeId>, action: HarnessUpdatesAction, told: Option<&HashSet<NodeId>>) -> Result<(String, Vec<NodeHarnessUpdate>), String> {
        let harness = pill_proto::api::harness_id(harness);
        if harness.is_empty() {
            return Err("name the harness".into());
        }
        if matches!(action, HarnessUpdatesAction::Apply | HarnessUpdatesAction::Cancel) && node.is_none() {
            return Err("name the machine to update the harness on".into());
        }
        let mut paired: Vec<crate::keys::Paired> = self.keys.nodes().into_iter().filter(|known| !known.revoked).collect();
        // A cloud sandbox is no one's machine: by the record's word, or by
        // its hello's, for one the record has not been told of.
        let sandboxes = self.sandbox_nodes().await;
        let is_sandbox = |id: &NodeId| sandboxes.contains(id) || self.harness_updates.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(id).is_some_and(|said| said.sandbox);
        match node {
            Some(node) => {
                paired.retain(|known| &known.id == node);
                if paired.is_empty() {
                    return Err(format!("no machine is paired as {node}"));
                }
                if is_sandbox(node) {
                    return Err("harnesses on a cloud sandbox are not updated from here: each sandbox installs them fresh".into());
                }
            }
            None => paired.retain(|known| !is_sandbox(&known.id)),
        }
        // A thread's: only the machines it is told of are asked, or sent to
        // look for a release (TP-2 Review 2 R3), never every machine with
        // the rows cut afterwards.
        paired.retain(|known| node_told(told, &known.id));
        paired.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then_with(|| a.id.as_str().cmp(b.id.as_str())));
        let asks = paired.into_iter().map(|known| self.harness_updates_on(known, &harness, action));
        Ok((harness.clone(), futures_util::future::join_all(asks).await))
    }

    /// The nodes the record says run in a cloud sandbox; none when it cannot
    /// be read.
    async fn sandbox_nodes(&self) -> HashSet<NodeId> {
        let Some(way) = self.way.get().and_then(std::sync::Weak::upgrade) else {
            return HashSet::new();
        };
        match way.record.read(|store| store.all::<pill_proto::Node>()).await {
            Ok(rows) => rows.into_iter().filter(|row| row.sandbox.is_some()).map(|row| row.id).collect(),
            Err(_) => HashSet::new(),
        }
    }

    /// One machine's row of [`Files::harness_updates`].
    async fn harness_updates_on(&self, known: crate::keys::Paired, harness: &str, action: HarnessUpdatesAction) -> NodeHarnessUpdate {
        let row = NodeHarnessUpdate {
            node: known.id.clone(),
            name: known.name.clone(),
            online: false,
            supported: false,
            state: String::new(),
            installed_version: None,
            latest_version: None,
            can_apply: false,
            manual_command: None,
            checked_at: None,
            error: None,
            wait_reason: None,
        };
        if !self.outbox.connected(&known.id) {
            return NodeHarnessUpdate { state: HARNESS_UPDATES_OFFLINE.into(), error: Some(format!("{} is away: check again once it is back", known.name)), ..row };
        }
        let supported = self.harness_updates.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(&known.id).is_some_and(|said| said.supported);
        let row = NodeHarnessUpdate { online: true, ..row };
        if !supported {
            return NodeHarnessUpdate {
                state: HARNESS_UPDATES_UNSUPPORTED.into(),
                error: Some(format!("{} runs a Pill version from before in-app harness updates: update it first", known.name)),
                ..row
            };
        }
        let row = NodeHarnessUpdate { supported: true, ..row };
        let id = self.order_id("harness-updates");
        let order = HubFrame::HarnessUpdates(HarnessUpdatesOrder { id: id.clone(), harness: harness.to_owned(), action });
        match self.ask_within(&known.id, id, order, updates_answer(action)).await {
            Ok(NodeFrame::HarnessUpdatesState(state)) => NodeHarnessUpdate {
                state: state.state,
                installed_version: state.installed_version,
                latest_version: state.latest_version,
                can_apply: state.can_apply,
                manual_command: state.manual_command,
                checked_at: state.checked_at,
                error: state.error,
                wait_reason: state.wait_reason,
                ..row
            },
            Ok(_) => NodeHarnessUpdate { state: HARNESS_UPDATE_ERROR.into(), error: Some("the machine answered something else".into()), ..row },
            Err(why) => NodeHarnessUpdate { state: HARNESS_UPDATE_ERROR.into(), error: Some(why), ..row },
        }
    }

    /// A node asked what its machine has, with the folders to look in.
    pub async fn look(&self, setup: &crate::setup::Setup, node: &NodeId, folders: Vec<String>) -> Result<pill_proto::wire::FoundFrame, String> {
        setup.look(&self.outbox, node, folders).await
    }
}

/// Why a thread's file was not read ([`Files::thread_file`]): what the hub
/// says of it itself (empty, too large, a path that climbs out), or what
/// the machine said, which may name the machine's own folders.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileError {
    Said(String),
    Machine(String),
}

impl FileError {
    /// Whether no machine answered for the thread: its sandbox or machine
    /// away, gone or silent mid-read, none connected, or several and none
    /// named. Never the file's own fault (not there, outside what the
    /// thread may read, empty, too large).
    pub fn machine_away(&self) -> bool {
        let FileError::Machine(why) = self else { return false };
        why.ends_with(IS_AWAY) || why == MACHINE_WENT_AWAY || why == MACHINE_DID_NOT_ANSWER || why == NO_MACHINE_CONNECTED || why == MANY_CONNECTED || why == CHOOSE_TO_READ
    }

    /// Whether it was the thread's cloud sandbox that was away.
    pub fn sandbox_away(&self) -> bool {
        matches!(self, FileError::Machine(why) if why == SANDBOX_AWAY)
    }

    /// Whether the file was refused for its size alone: larger than the
    /// most it may be, from its first piece or as it grew while read.
    pub fn too_large(&self) -> bool {
        matches!(self, FileError::Said(why) if (why.starts_with("the file is ") && why.contains(OVER_THE)) || why.contains(GREW_PAST))
    }
}

impl std::fmt::Display for FileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FileError::Said(why) | FileError::Machine(why) => f.write_str(why),
        }
    }
}

/// Why a reveal names no machine: several connected, and none named nor
/// found by its thread or place ([`Files::reveal`]).
const CHOOSE_TO_SHOW: &str = "several machines are connected: choose the one to show it on";

/// Why a member's read of a folder names no machine: several connected,
/// and none named nor found by its thread or place ([`member_route`]).
const CHOOSE_TO_READ: &str = "several machines are connected: choose the one to read on";

/// How long a call waits for the member's yes to it
/// ([`Files::confirm_host_file_access`]): well under what a node gives a
/// call (30 s unless set), with time left for the machine to answer.
const HOST_ASK_WAIT: Duration = Duration::from_millis(pill_proto::ask::HOST_FILE_WAIT_MS as u64);
/// How long an ask a call stopped waiting on may still be used by the same
/// call made again.
const HOST_ASK_KEPT: Duration = Duration::from_secs(24 * 60 * 60);
/// The most characters of a path in such an ask's words, and of the file's
/// name at its end, which is always said.
const HOST_ASK_PATH: usize = 160;
const HOST_ASK_NAME: usize = 96;

/// What the owner of a machine is asked for a View's read there: which View,
/// for whom it is open when that is another member, and what it would do
/// (`words`). A name is another's to choose, so it is said plainly
/// ([`plainly`]), at most [`HOST_ASK_NAME`] characters of it, and left out
/// when there is nothing of it to read.
fn view_ask_title(view: &str, viewer: Option<&str>, words: &str) -> String {
    let said = |name: &str| cut_middle(&plainly(name.trim()), HOST_ASK_NAME);
    let open_by = viewer.map(said).filter(|name| !name.is_empty()).map(|name| format!(", open for {name}")).unwrap_or_default();
    let view = said(view);
    let view = if view.is_empty() { "A View".to_owned() } else { format!("The View \"{view}\"") };
    format!("{view}{open_by}: {words}")
}

/// `text`, at most `most` characters of it, its middle left out.
fn cut_middle(text: &str, most: usize) -> String {
    let count = text.chars().count();
    if count <= most {
        return text.to_owned();
    }
    let kept = most.saturating_sub(1);
    let tail = kept / 2;
    text.chars().take(kept - tail).chain(std::iter::once('\u{2026}')).chain(text.chars().skip(count - tail)).collect()
}

/// A path as the member is asked about it: put in one form (no `//` or
/// `/./` to pad it with), in plain characters, and, cut to
/// [`HOST_ASK_PATH`], its folder cut and the file's own name still said.
fn said_path(path: &str) -> String {
    let path = bare_path(path);
    let path = plainly(&pill_proto::node_files::normal_path(path).unwrap_or_else(|| path.to_owned()));
    if path.chars().count() <= HOST_ASK_PATH {
        return path;
    }
    let (folder, name) = match path.trim_end_matches(['/', '\\']).rfind(['/', '\\']) {
        Some(at) => path.split_at(at + 1),
        None => ("", path.as_str()),
    };
    let name = cut_middle(name, HOST_ASK_NAME);
    let room = HOST_ASK_PATH.saturating_sub(name.chars().count() + 2);
    format!("{}\u{2026}/{name}", folder.chars().take(room).collect::<String>())
}

/// What the member said yes to for a file read in several pieces
/// ([`Files::agent_read_with`]): that file, on that machine.
pub(crate) struct HostGrant {
    node: NodeId,
    path: String,
    /// Whether he was asked, and so waited for: not where his approvals ask
    /// nothing of it.
    asked: bool,
}

impl HostGrant {
    pub(crate) fn asked(&self) -> bool {
        self.asked
    }
}

/// What a thread does with another machine's files, as the member is asked
/// about it ([`Files::confirm_host_file_access`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HostOp {
    Read,
    List,
    Grep,
    Find,
    Volumes,
    Recent,
    Reveal,
    Save,
    Link,
    Write,
    Edit,
    Move,
    Delete,
    Mkdir,
}

impl HostOp {
    /// Whether it gives the thread a named file's own bytes.
    fn reads_whole(self) -> bool {
        matches!(self, HostOp::Read | HostOp::Save | HostOp::Link)
    }

    /// What it does, in the member's words: each path as [`said_path`] says
    /// it, and what is searched for in plain characters.
    fn words(self, paths: &[&str], machine: &str) -> String {
        let text = |text: &str| cut_middle(&plainly(text), HOST_ASK_PATH);
        let first = paths.first().map(|path| if self == HostOp::Find { text(path) } else { said_path(path) }).unwrap_or_default();
        let second = paths.get(1).map(|path| if self == HostOp::Grep { text(path) } else { said_path(path) }).unwrap_or_default();
        match self {
            HostOp::Read => format!("Read {first} on {machine}"),
            HostOp::List => format!("List {first} on {machine}"),
            HostOp::Grep => format!("Search {first} on {machine} for \u{201c}{second}\u{201d}"),
            HostOp::Find if first.is_empty() => format!("Find files on {machine}"),
            HostOp::Find => format!("Find files named \u{201c}{first}\u{201d} on {machine}"),
            HostOp::Volumes => format!("See the disks of {machine}"),
            HostOp::Recent => format!("See the recent files on {machine}"),
            HostOp::Reveal => format!("Show {first} on {machine}"),
            HostOp::Save => format!("Copy {first} from {machine}"),
            HostOp::Link => format!("Make a link to {first} on {machine}"),
            HostOp::Write => format!("Write {first} on {machine}"),
            HostOp::Edit => format!("Edit {first} on {machine}"),
            HostOp::Move => format!("Move {first} to {second} on {machine}"),
            HostOp::Delete => format!("Delete {first} on {machine}"),
            HostOp::Mkdir => format!("Make the folder {first} on {machine}"),
        }
    }
}

/// Who is asked about a thread's use of a machine's files: the member who
/// started it while still one, else the workspace's owner. None: no one.
fn asked_member(store: &SqliteStore, row: &Thread) -> Result<Option<pill_proto::MemberId>, pill_record::StoreError> {
    let members = store.all::<pill_proto::Member>()?;
    if let pill_proto::ThreadOrigin::Member { member } = &row.origin {
        if members.iter().any(|m| &m.id == member && !m.revoked) {
            return Ok(Some(member.clone()));
        }
    }
    Ok(members.iter().filter(|m| m.role == pill_proto::MemberRole::Owner && !m.revoked).map(|m| m.id.clone()).min_by(|a, b| a.as_str().cmp(b.as_str())))
}

/// Refused for a node the caller may not read on, in the words of one that
/// is not there ([`Files::managed_read_ok`]).
const NO_SUCH_MACHINE: &str = "no machine is paired as that";

/// Whose a node is, as the hub noted it before its line was routable
/// ([`Files::note_agent_managed`]). None noted is a third thing: not known,
/// never taken as [`ManagedMark::Machine`] of a node connected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ManagedMark {
    /// Known not to be Agent-Managed: a machine of the workspace's, or a
    /// cloud sandbox's link.
    Machine,
    /// An Agent-Managed server, of this project; `None`: not known which.
    AgentManaged(Option<ProjectId>),
}

/// Whether a node counts as a machine of the workspace's, by its mark: one
/// connected only when it is known to be. One away that nothing is noted of
/// (not yet back since the hub started) still does, to be said to be away:
/// nothing is ever sent to it.
fn is_machine(mark: Option<&ManagedMark>, connected: bool) -> bool {
    match mark {
        Some(ManagedMark::Machine) => true,
        Some(ManagedMark::AgentManaged(_)) => false,
        None => !connected,
    }
}

/// The machines a member's read may be routed among: an Agent-Managed
/// server, or a node connected and not known to be none ([`is_machine`]),
/// only where it is named by its id or is the thread's own, never by a
/// place's name nor asked among the others.
fn machines_only(paired: Vec<crate::keys::Paired>, connected: Vec<NodeId>, marks: &HashMap<NodeId, ManagedMark>, named: Option<&NodeId>, thread_node: Option<&NodeId>) -> (Vec<crate::keys::Paired>, Vec<NodeId>) {
    // One named or the thread's own is found by its id before any place's
    // name is looked at (`member_route`); any other is left out whole, so
    // never matched by a name its agent gave it.
    let kept = |node: &NodeId| is_machine(marks.get(node), connected.contains(node)) || Some(node) == named || Some(node) == thread_node;
    let paired = paired.into_iter().filter(|node| kept(&node.id)).collect();
    let among = connected.iter().filter(|node| kept(node)).cloned().collect();
    (paired, among)
}

/// Where a member's read of a file a thread in a cloud sandbox names goes
/// ([`Files::read`]): its sandbox's `link` first; a file not there is
/// looked for on the owner's machines `connected` now.
fn sandbox_route(link: &NodeId, connected: Vec<NodeId>) -> Route {
    let rest: Vec<NodeId> = connected.into_iter().filter(|node| node != link).collect();
    if rest.is_empty() {
        Route::One(link.clone())
    } else {
        Route::PlaceThenAll(link.clone(), rest)
    }
}

/// Where a member's own read goes, given the machines `paired` and those
/// `connected` now ([`Files::member_route`]).
fn member_route(named: Option<&NodeId>, thread_node: Option<&NodeId>, place: Option<&Place>, for_thread: bool, paired: &[crate::keys::Paired], connected: &[NodeId]) -> Result<Route, String> {
    let live = |node: &crate::keys::Paired| if connected.contains(&node.id) { Ok(Route::One(node.id.clone())) } else { Err(format!("{} is offline", node.name)) };
    let known = |id: &NodeId| paired.iter().find(|node| &node.id == id && !node.revoked);
    if let Some(named) = named {
        return match known(named) {
            Some(node) => live(node),
            None => Err("that machine isn't paired any more".into()),
        };
    }
    // The machine the thread runs on: there, or nowhere.
    if let Some(node) = thread_node.and_then(known) {
        return live(node);
    }
    if let Some(place) = place {
        let by_id = place.node.as_ref().and_then(known);
        if let Some(node) = by_id.or_else(|| paired.iter().find(|node| !node.revoked && node.name == place.name)) {
            // A thread's file not found on its place's machine is looked
            // for on the others connected: the thread has no machine of its
            // own (`thread_node`) to hold it to.
            let rest: Vec<NodeId> = connected.iter().filter(|other| **other != node.id).cloned().collect();
            return match live(node)? {
                Route::One(at) if for_thread && thread_node.is_none() && !rest.is_empty() => Ok(Route::PlaceThenAll(at, rest)),
                route => Ok(route),
            };
        }
    }
    match connected {
        [] => Err(NO_MACHINE_CONNECTED.into()),
        [one] => Ok(Route::One(one.clone())),
        many if for_thread => Ok(Route::AskAll(many.to_vec())),
        _ => Err(CHOOSE_TO_READ.into()),
    }
}

/// The place a read names, by its id alone, on the record's readers for
/// look-ups ([`Record::read_fast`]); none named, the record is not read at
/// all. One named that the record does not have, or whose reach does not
/// cover `actor`'s work ([`place_used_in`]), is refused in the same words.
pub(crate) async fn find_place(record: &Record, actor: &Actor, place: Option<&pill_proto::PlaceId>) -> Result<Option<Place>, String> {
    let Some(id) = place.cloned() else {
        return Ok(None);
    };
    let (asked, who) = (id.clone(), actor.clone());
    let found = record
        .read_fast(move |store| match store.find::<Place>(asked.as_str())? {
            Some(found) if place_used_in(store, &who, &found)? => Ok(Some(found)),
            _ => Ok(None),
        })
        .await
        .map_err(|err| err.to_string())?;
    found.map(Some).ok_or_else(|| format!("there is no place {id}"))
}

/// How long `node.telemetry` waits for a machine's answer: a sampler just
/// started takes its first sample (CPU measured over a moment) first.
pub const TELEMETRY_WAIT: std::time::Duration = std::time::Duration::from_secs(6);

/// `node.telemetry`: a paired machine's live telemetry
/// (`pill_proto::telemetry::MachineTelemetry`), asked of the machine itself
/// over its own line and answered as it says it, with `node` and
/// `available: true`. A machine that cannot say it now (offline, or a
/// pill.dev from before telemetry) is answered `available: false` with
/// `why` (`offline`, `update_needed`), never a fault: a screen shows
/// nothing for it, and an agent reads why. The owner's, or a thread's told
/// of the machine, on one of `machines` (as `node.detect_local_skills`);
/// never a cloud sandbox's.
pub(crate) async fn machine_telemetry(way: Option<&crate::way_in::WayIn>, record: &Record, actor: &Actor, machines: &crate::registry::Machines, args: Value) -> Result<Value, String> {
    let asked: pill_proto::telemetry::NodeTelemetryArgs = crate::tool_args::from_args(args).map_err(|err| format!("the arguments of `node.telemetry`: {err}"))?;
    if !matches!(actor, Actor::Member { .. } | Actor::Thread { .. }) {
        return Err("a machine's telemetry is read by a member or a thread".into());
    }
    machines.allow(&asked.node)?;
    let node = asked.node.clone();
    let paired = record.read(move |store| Ok(store.find::<pill_proto::Node>(node.as_str())?.is_some_and(|n| !n.revoked && n.sandbox.is_none()))).await.map_err(|err| err.to_string())?;
    let seen = nodes_seen(record, actor).await?;
    if !paired || !node_told(seen.as_ref(), &asked.node) {
        return Err(format!("no node {}", asked.node));
    }
    let files = way.and_then(|way| way.files.get()).ok_or("a machine's telemetry is read through the hub")?;
    let unavailable = |why: &str| Ok(json!({ "node": asked.node, "available": false, "why": why }));
    if !files.has_line(&asked.node) {
        return unavailable("offline");
    }
    if !files.takes_machine_telemetry(&asked.node) {
        return unavailable("update_needed");
    }
    let id = files.order_id("telemetry");
    let order = HubFrame::ReadMachineTelemetry(pill_proto::wire::ReadMachineTelemetry { id: id.clone() });
    let said = match files.ask_within(&asked.node, id, order, TELEMETRY_WAIT).await {
        Ok(NodeFrame::MachineTelemetry(said)) => said,
        Ok(_) => return Err("the machine answered something else".into()),
        Err(why) if why == MACHINE_WENT_AWAY => return unavailable("offline"),
        Err(why) => return Err(why),
    };
    if let Some(mut why) = said.error {
        cut_to(&mut why, pill_proto::telemetry::TELEMETRY_ERROR_CHARS_MOST);
        return Err(why);
    }
    let mut telemetry = said.telemetry.ok_or("the machine said no telemetry")?;
    clamp_telemetry(&mut telemetry);
    let mut answer = serde_json::to_value(&telemetry).map_err(|err| err.to_string())?;
    if let Some(fields) = answer.as_object_mut() {
        fields.insert("node".into(), json!(asked.node));
        fields.insert("available".into(), json!(true));
    }
    Ok(answer)
}

/// Cuts `text` to its first `most` characters.
fn cut_to(text: &mut String, most: usize) {
    if let Some((end, _)) = text.char_indices().nth(most) {
        text.truncate(end);
    }
}

/// What a machine says of itself, held to the sizes `node.telemetry`
/// promises whatever it sent: at most [`TELEMETRY_APPS`] apps a list and
/// [`TELEMETRY_SEGMENTS`] parts of memory, a minute of history
/// ([`TELEMETRY_HISTORY`], the newest kept), app and GPU names of
/// [`APP_NAME_CHARS_MOST`] characters, one-word facts (the OS, a memory
/// part, the pressure, the power source) of [`TELEMETRY_WORD_CHARS_MOST`],
/// and the disk's name and mount point of [`TELEMETRY_PATH_CHARS_MOST`].
///
/// [`TELEMETRY_APPS`]: pill_proto::telemetry::TELEMETRY_APPS
/// [`TELEMETRY_HISTORY`]: pill_proto::telemetry::TELEMETRY_HISTORY
/// [`APP_NAME_CHARS_MOST`]: pill_proto::telemetry::APP_NAME_CHARS_MOST
/// [`TELEMETRY_SEGMENTS`]: pill_proto::telemetry::TELEMETRY_SEGMENTS
/// [`TELEMETRY_WORD_CHARS_MOST`]: pill_proto::telemetry::TELEMETRY_WORD_CHARS_MOST
/// [`TELEMETRY_PATH_CHARS_MOST`]: pill_proto::telemetry::TELEMETRY_PATH_CHARS_MOST
pub(crate) fn clamp_telemetry(telemetry: &mut pill_proto::telemetry::MachineTelemetry) {
    use pill_proto::telemetry::{APP_NAME_CHARS_MOST, TELEMETRY_APPS, TELEMETRY_HISTORY, TELEMETRY_PATH_CHARS_MOST, TELEMETRY_SEGMENTS, TELEMETRY_WORD_CHARS_MOST};
    fn newest<T>(list: &mut Vec<T>) {
        if list.len() > TELEMETRY_HISTORY {
            list.drain(..list.len() - TELEMETRY_HISTORY);
        }
    }
    let name = |name: &mut String| cut_to(name, APP_NAME_CHARS_MOST);
    let word = |word: &mut String| cut_to(word, TELEMETRY_WORD_CHARS_MOST);
    word(&mut telemetry.os);
    if let Some(cpu) = telemetry.cpu.as_mut() {
        newest(&mut cpu.history_pct);
    }
    if let Some(memory) = telemetry.memory.as_mut() {
        newest(&mut memory.history_pct);
        if let Some(pressure) = memory.pressure.as_mut() {
            word(pressure);
        }
        memory.breakdown.truncate(TELEMETRY_SEGMENTS);
        for part in &mut memory.breakdown {
            word(&mut part.label);
        }
    }
    if let Some(gpu) = telemetry.gpu.as_mut() {
        newest(&mut gpu.history_pct);
        name(&mut gpu.name);
    }
    if let Some(network) = telemetry.network.as_mut() {
        newest(&mut network.history_rx);
        newest(&mut network.history_tx);
    }
    if let Some(disk) = telemetry.disk.as_mut() {
        cut_to(&mut disk.volume_name, TELEMETRY_PATH_CHARS_MOST);
        cut_to(&mut disk.mount_point, TELEMETRY_PATH_CHARS_MOST);
    }
    if let Some(battery) = telemetry.battery.as_mut() {
        word(&mut battery.power_source);
    }
    telemetry.memory_by_app.truncate(TELEMETRY_APPS);
    telemetry.power_by_app.truncate(TELEMETRY_APPS);
    for row in &mut telemetry.memory_by_app {
        name(&mut row.app_name);
    }
    for row in &mut telemetry.power_by_app {
        name(&mut row.app_name);
    }
}

/// The paired machines a caller of the machine reads (`git.detect`,
/// `memory.detect`, `node.detect_local_skills`, `node.telemetry`, a
/// harness's sign-in and updates) is told of, by id: `None` for the member and the hub, who are
/// told of every one. A thread (TP-2) is told of the machines its work
/// reaches alone ([`crate::targets::machines_reached`]): any other is never
/// named to it, nor what it says. Anyone else, and a thread the record does
/// not have, is told of none. Fails closed.
pub(crate) async fn nodes_seen(record: &Record, actor: &Actor) -> Result<Option<HashSet<NodeId>>, String> {
    let thread = match actor {
        Actor::Member { .. } | Actor::Hub => return Ok(None),
        Actor::Thread { thread } => thread.clone(),
        _ => return Ok(Some(HashSet::new())),
    };
    record
        .read(move |store| match store.find::<Thread>(thread.as_str())? {
            Some(row) => crate::targets::machines_reached(store, &row).map(Some),
            None => Ok(Some(HashSet::new())),
        })
        .await
        .map_err(|err| err.to_string())
}

/// Whether a machine is told of to a caller of the machine reads, as
/// [`nodes_seen`] says.
pub(crate) fn node_told(seen: Option<&HashSet<NodeId>>, node: &NodeId) -> bool {
    seen.is_none_or(|seen| seen.contains(node))
}

/// Whether `actor` may use `place`'s machine's files by naming the place:
/// the member and the hub any; a thread one whose reach covers its work,
/// never one it is only told of ([`place_seen_in`]).
pub(crate) fn place_used_in(store: &SqliteStore, actor: &Actor, place: &Place) -> Result<bool, pill_record::StoreError> {
    // A View's: one its project's work (or work outside projects) runs at.
    if let Actor::Page { page, .. } = actor {
        return Ok(match store.find::<pill_proto::SidebarPage>(page.as_str())? {
            Some(view) => crate::reach::of_work(store, view.project.as_ref())?.covers(&place.reach),
            None => false,
        });
    }
    let Actor::Thread { thread } = actor else { return place_seen_in(store, actor, place) };
    Ok(match store.find::<Thread>(thread.as_str())? {
        Some(row) => crate::reach::reaching(store, &row)?.covers(&place.reach),
        None => false,
    })
}

/// Whether `actor` is told of `place`: the member and the hub of every
/// one; a thread of one its reach covers or (for work with no side in a
/// sealed compartment) one that names nothing sealed, the record's
/// `setting::reach_seen`, so the wall holds both ways. A thread the record
/// does not have, and any other caller, of none.
pub(crate) fn place_seen_in(store: &SqliteStore, actor: &Actor, place: &Place) -> Result<bool, pill_record::StoreError> {
    match actor {
        Actor::Member { .. } | Actor::Hub => Ok(true),
        Actor::Thread { thread } => {
            let Some(row) = store.find::<Thread>(thread.as_str())? else { return Ok(false) };
            let mine = crate::reach::reaching(store, &row)?;
            Ok(mine.covers(&place.reach) || (!mine.sealed() && !crate::scope::names_sealed(store, &place.reach)?))
        }
        _ => Ok(false),
    }
}

/// What [`Files::read`] looks up of the thread and place a member's read
/// names, each by its id: the thread's machine, the place, the project, the
/// folder it works in (`folder`, held to none; `works`, as the record keeps
/// it), whether the record says the thread runs in a cloud sandbox
/// ([`runs_in_sandbox`]), and whether the place is one the read named
/// itself, the thread being at none (`place_named`).
#[derive(Clone, Debug, Default)]
struct Looked {
    thread_node: Option<NodeId>,
    place: Option<Place>,
    project: Option<ProjectId>,
    folder: Option<String>,
    works: Option<String>,
    in_sandbox: bool,
    place_named: bool,
}

/// Whether the record says `row` runs in a cloud sandbox: no machine of
/// its own, and its turn placed in one (`turn_in_sandbox`), it lives in
/// one (`sandbox_provider`), or, at no place, what it runs by (its own
/// target, else its role's, its project's, the workspace's) is one
/// ([`crate::file_write::isolated_kind`]); never one in an Isolated VM,
/// whatever it ran in before. Its files are read in that sandbox alone: with no live link to it (not made yet, going or gone),
/// nowhere ([`SANDBOX_AWAY`]), never on the owner's machines instead.
pub(crate) fn runs_in_sandbox(store: &SqliteStore, row: &Thread) -> Result<bool, pill_record::StoreError> {
    if row.node.is_some() {
        return Ok(false);
    }
    match crate::file_write::isolated_kind(store, row)? {
        Some(pill_proto::targets::TargetKind::Vm) => Ok(false),
        kind => Ok(row.turn_in_sandbox || row.sandbox_provider.is_some() || (row.place.is_none() && kind == Some(pill_proto::targets::TargetKind::Sandbox))),
    }
}

/// Where a member's own read goes ([`Files::member_route`]).
#[derive(Clone, Debug, PartialEq, Eq)]
enum Route {
    /// That machine alone.
    One(NodeId),
    /// A file a thread names, looked for on each of these.
    AskAll(Vec<NodeId>),
    /// A file a thread with no machine of its own names: its place's
    /// machine, then, when that one does not have it, the others.
    PlaceThenAll(NodeId, Vec<NodeId>),
}

/// The machine that answered the first piece of a file found by asking
/// several ([`Route::AskAll`], [`Route::PlaceThenAll`]), by thread and path,
/// for [`WINNER_KEPT`]: its later pieces are read there alone, so a file is
/// never put together from two machines. At most [`WINNERS_MOST`]; the
/// oldest goes first.
#[derive(Default)]
struct Winners {
    by_file: HashMap<(ThreadId, String), (NodeId, Instant)>,
}

impl Winners {
    fn get(&self, key: &(ThreadId, String), now: Instant) -> Option<NodeId> {
        self.by_file.get(key).filter(|(_, at)| now.saturating_duration_since(*at) < WINNER_KEPT).map(|(node, _)| node.clone())
    }

    fn put(&mut self, key: (ThreadId, String), node: NodeId, now: Instant) {
        self.by_file.retain(|_, (_, at)| now.saturating_duration_since(*at) < WINNER_KEPT);
        if !self.by_file.contains_key(&key) && self.by_file.len() >= WINNERS_MOST {
            if let Some(oldest) = self.by_file.iter().min_by_key(|(_, (_, at))| *at).map(|(key, _)| key.clone()) {
                self.by_file.remove(&oldest);
            }
        }
        self.by_file.insert(key, (node, now));
    }
}

/// What a member's read of a thread's file looks up by ([`Files::read`]):
/// the thread, and the place and project the read named.
type LookedKey = (ThreadId, Option<pill_proto::PlaceId>, Option<ProjectId>);

/// The thread look-ups of members' reads ([`Looked`]), each kept for
/// [`LOOKED_CACHE_TTL`] and at most [`LOOKED_CACHE_CAP`] of them: the
/// expired go first, then the oldest. Only a look-up that worked is kept,
/// and one whose read then failed is forgotten ([`LookedCache::forget`]).
#[derive(Default)]
struct LookedCache {
    by_key: HashMap<LookedKey, (Looked, Instant)>,
}

impl LookedCache {
    fn get(&self, key: &LookedKey, now: Instant) -> Option<Looked> {
        self.by_key.get(key).filter(|(_, at)| now.saturating_duration_since(*at) < LOOKED_CACHE_TTL).map(|(looked, _)| looked.clone())
    }

    fn put(&mut self, key: LookedKey, looked: Looked, now: Instant) {
        self.by_key.retain(|_, (_, at)| now.saturating_duration_since(*at) < LOOKED_CACHE_TTL);
        if !self.by_key.contains_key(&key) && self.by_key.len() >= LOOKED_CACHE_CAP {
            if let Some(oldest) = self.by_key.iter().min_by_key(|(_, (_, at))| *at).map(|(key, _)| key.clone()) {
                self.by_key.remove(&oldest);
            }
        }
        self.by_key.insert(key, (looked, now));
    }

    fn forget(&mut self, key: &LookedKey) {
        self.by_key.remove(key);
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.by_key.len()
    }
}

/// What an agent asked of a node's files.
enum Order {
    List { after: Option<String>, limit: u32, tree: Tree },
    Read { offset: u64, length: u64, lines: Option<LineArgs> },
}

/// A listing a few levels deep, as an agent asks for one
/// ([`pill_proto::NodeListArgs::depth`]).
#[derive(Clone, Debug, Default)]
struct Tree {
    depth: Option<u32>,
    glob: Option<String>,
    include_hidden: Option<bool>,
    include_ignored: Option<bool>,
}

impl Tree {
    /// More than one level down.
    fn deep(&self) -> bool {
        self.depth.unwrap_or(1) > 1
    }

    /// The listing order it is.
    fn order(&self, id: String, path: String, after: Option<String>, limit: u32, allowed: Option<Vec<String>>) -> ListFolder {
        ListFolder {
            id,
            path,
            after,
            limit: Some(limit),
            unrestricted: true,
            allowed_threads: allowed,
            depth: self.depth,
            glob: self.glob.clone(),
            include_hidden: self.include_hidden,
            include_ignored: self.include_ignored,
            ..ListFolder::default()
        }
    }
}

/// A read by lines, as an agent asks for one
/// ([`pill_proto::NodeReadArgs::start_line`] and the rest), checked.
#[derive(Clone, Copy, Debug)]
struct LineArgs {
    start: Option<u32>,
    end: Option<u32>,
    tail: Option<u32>,
    numbers: Option<bool>,
}

/// The size of one block a pill.link device reads a file by
/// (`client/app` `relayRange.ts` `RELAY_BLOCK`): two of a relay's 256 KiB
/// sealed fragments less the answer's own words, or one of its 512 KiB
/// ones. A machine's piece (a node reads up to 1 MiB) and a kept file's
/// both give one whole.
pub const RELAY_BLOCK: u64 = 510 * 1024;

/// The most of a kept file one piece holds, and what one gives when no
/// length is asked: as a node's own read ([`pill_files::read_at`]).
const KEPT_PIECE_MOST: u64 = 1 << 20;
const KEPT_PIECE: u64 = 64 << 10;

/// A piece of a kept file for a line that takes bytes as they are: text
/// when it is text (as [`pill_files::read_at`] cuts it), else its bytes as
/// they are, for the line ([`Files::kept_piece`]), never put in base64. A
/// read that fails is read again by [`pill_files::read_at`], which says why
/// in its own words.
fn kept_bytes(id: &str, file: &std::path::Path, shown: &str, offset: u64, length: Option<u64>) -> (pill_proto::wire::FilePiece, Option<Vec<u8>>) {
    use std::io::{Read as _, Seek as _, SeekFrom};
    let read = || -> std::io::Result<Option<(u64, Vec<u8>)>> {
        let mut opened = std::fs::File::open(file)?;
        let meta = opened.metadata()?;
        if !meta.is_file() {
            return Ok(None);
        }
        let length = length.map_or(KEPT_PIECE, |length| length.clamp(1, KEPT_PIECE_MOST));
        opened.seek(SeekFrom::Start(offset))?;
        let mut bytes = Vec::with_capacity(length.min(meta.len().saturating_sub(offset)) as usize);
        opened.take(length).read_to_end(&mut bytes)?;
        Ok(Some((meta.len(), bytes)))
    };
    let Ok(Some((size, mut bytes))) = read() else {
        return (pill_files::read_at(id, file, shown, offset, length), None);
    };
    let mut piece = pill_proto::wire::FilePiece { id: id.to_owned(), path: shown.to_owned(), offset, size, ..pill_proto::wire::FilePiece::default() };
    let text = match std::str::from_utf8(&bytes) {
        Ok(_) => true,
        // Text whose last character the piece cut: the piece ends before it.
        Err(err) if err.error_len().is_none() && err.valid_up_to() > 0 => {
            bytes.truncate(err.valid_up_to());
            true
        }
        Err(_) => false,
    };
    piece.length = bytes.len() as u64;
    if text {
        piece.text = Some(String::from_utf8(bytes).unwrap_or_default());
        return (piece, None);
    }
    (piece, Some(bytes))
}

/// A machine's piece, on a line that takes bytes as they are
/// ([`pill_sync::raw::takes`]): its base64 decoded once and offered as the
/// bytes they are, the piece leaving it out. On any other line, a piece
/// that failed, one already offered or text: left as it is.
fn offer_piece_bytes(piece: &mut pill_proto::wire::FilePiece) {
    use base64::Engine as _;
    if piece.error.is_some() || !pill_sync::raw::takes() {
        return;
    }
    let Some(bytes) = piece.base64.as_deref().and_then(|b64| base64::engine::general_purpose::STANDARD.decode(b64).ok()) else { return };
    if pill_sync::raw::offer(bytes).is_ok() {
        piece.base64 = None;
    }
}

/// The read order an agent's read is: by bytes, or by lines.
fn read_order(id: String, path: String, offset: u64, length: u64, lines: Option<LineArgs>, allowed: Option<Vec<String>>) -> ReadFile {
    let mut order = ReadFile { id, path, offset, length: Some(length), unrestricted: true, allowed_threads: allowed, ..ReadFile::default() };
    if let Some(lines) = lines {
        order.start_line = lines.start;
        order.end_line = lines.end;
        order.tail_lines = lines.tail;
        order.line_numbers = lines.numbers;
    }
    order
}

/// Holds a thread's read to the folders it is allowed there, when it is
/// held to any (`crate::folder_access`): the machine reads it only inside
/// them, or inside the thread's own folder.
fn hold_read(order: &mut ReadFile, held: Option<&crate::folder_access::Held>) {
    let Some(held) = held else { return };
    order.unrestricted = false;
    order.within = held.roots.clone();
    order.thread = held.thread.clone();
}

/// A path as a machine says where one truly leads, as its folders are
/// written: Windows gives it as `\\?\C:\…`, or `\\?\UNC\server\…`.
fn plain_path(path: &str) -> String {
    match path.strip_prefix(r"\\?\UNC\") {
        Some(share) => format!(r"\\{share}"),
        None => path.strip_prefix(r"\\?\").unwrap_or(path).to_owned(),
    }
}

/// Whether a page listed for a thread held to folders names folders alone,
/// as its machine said. One from before the word says everything: its page
/// is taken only in the folders allowed, by where it says the folder lies.
fn folders_alone(held: &crate::folder_access::Held, page: &mut pill_proto::wire::FolderPage) -> Result<bool, String> {
    let Some(alone) = page.folders_only.take() else {
        return if held.in_folders(&page.path) { Ok(false) } else { Err(held.needs_update()) };
    };
    if alone {
        let base = page.path.trim_end_matches(['/', '\\']).to_owned();
        page.entries.retain(|entry| entry.kind == pill_proto::wire::FileKind::Folder && !pill_proto::path_is_secret(&format!("{base}/{}", entry.name)));
    }
    Ok(alone)
}

/// What a query found for a thread held to folders: every folder, and the
/// files in those it is allowed (`limit` at most). How many matched is what
/// may be said: every match when all came, else those given, never how many
/// lie outside. A file the query named by its path outside them is not said
/// to be there.
fn allowed_hits(held: &crate::folder_access::Held, limit: usize, found: &mut pill_proto::wire::FilesFound) {
    found.hits.retain(|hit| hit.kind == pill_proto::HitKind::Folder || held.found(&hit.path, hit.thread_id.as_deref()));
    if found.path_jump.as_ref().is_some_and(|jump| jump.kind != Some(pill_proto::HitKind::Folder) && !held.found(&jump.path, jump.thread_id.as_deref())) {
        found.path_jump = None;
    }
    found.total_matched = found.hits.len() as u64;
    found.hits.truncate(limit);
}

/// A glob an agent names, checked: one line of at most
/// [`pill_proto::GLOB_CHARS_MOST`] characters that makes a pattern. Blank:
/// none.
fn checked_glob(glob: Option<String>) -> Result<Option<String>, String> {
    let Some(glob) = glob.map(|glob| glob.trim().to_owned()).filter(|glob| !glob.is_empty()) else { return Ok(None) };
    if glob.chars().count() > pill_proto::GLOB_CHARS_MOST || glob.chars().any(char::is_control) {
        return Err(format!("a glob is one line of at most {} characters", pill_proto::GLOB_CHARS_MOST));
    }
    pill_files::glob::Glob::new(&glob)?;
    Ok(Some(glob))
}

/// What a node from before agent reads is refused, in words.
pub(crate) fn needs_update(machine: &str, what: &str) -> String {
    format!("{machine} runs a pill.dev from before {what}: update pill.dev there")
}

/// A search an agent asked of a machine, while its matches are waited on
/// ([`Files::start_search`]): taken off the waiting list however the wait
/// ends, and, unless the machine said it ended, stopped there too, so a
/// call given up on (cancelled, timed out, its turn stopped) never leaves
/// a walk going.
struct Searching<'a> {
    files: &'a Files,
    key: (NodeId, String),
    /// The connection it goes on, and no other ([`Files::node_restarted`]).
    conn: u64,
    ended: std::sync::atomic::AtomicBool,
}

impl Searching<'_> {
    /// The machine said the search ended: nothing to stop.
    fn ended(&self) {
        self.ended.store(true, Ordering::Relaxed);
    }
}

impl Drop for Searching<'_> {
    fn drop(&mut self) {
        self.files.searching.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&self.key);
        if !self.ended.load(Ordering::Relaxed) {
            let _ = self.files.outbox.send(&self.key.0, &HubFrame::StopSearch(pill_proto::wire::StopSearch { id: self.key.1.clone() }));
        }
    }
}

/// The most searches an agent may have going on one machine at once.
pub(crate) const SEARCHES_PER_NODE_MOST: usize = 4;
/// The most bytes of matches one `files.grep` gives back.
const GREP_BYTES_MOST: usize = 256 * 1024;

/// What is said when nothing names the machine and several are connected.
const MANY_CONNECTED: &str = "more than one machine is connected: say which place";

/// How long a search an agent asked for (`files.grep`) is waited on before
/// it is stopped and what it found so far is given.
const GREP_WAIT: Duration = Duration::from_secs(30);
/// How much of a file a node from before reads by lines is read from its
/// start to find the lines asked for.
const LINES_BY_PIECES_MOST: u64 = 8 << 20;

/// What an agent names to read the hub's own machine
/// ([`Files::agent_read`]).
pub const HUB_NODE: &str = "hub";

/// The longest path an agent may name, in characters.
const AGENT_PATH_CHARS_MOST: usize = 4_096;

/// `path` trimmed, with one `file://` taken off its start, and the
/// `localhost` that may follow it, which names this same machine
/// (`file://localhost/srv/a` is `/srv/a`, never a path not absolute).
pub(crate) fn bare_path(path: &str) -> &str {
    const LOCAL: &str = "localhost";
    let path = path.trim();
    let Some(rest) = path.strip_prefix("file://") else { return path };
    match rest.get(..LOCAL.len()) {
        Some(host) if host.eq_ignore_ascii_case(LOCAL) && rest[LOCAL.len()..].starts_with('/') => &rest[LOCAL.len()..],
        _ => rest,
    }
}

/// A path an agent names for a read on a machine, checked: one line of
/// text, no control characters, and nothing that climbs out with `..`.
/// Any folder is fine (`/`, `~`, `~/.pill`, another thread's): where it
/// leads is the machine's to resolve ([`pill_files::list_unrestricted`],
/// [`pill_files::read_unrestricted`]), which takes only a full path or one
/// under `~`.
pub(crate) fn agent_path(path: &str) -> Result<String, String> {
    let path = path.trim();
    if path.is_empty() {
        return Err("name the path to read: `path`".into());
    }
    if path.chars().count() > AGENT_PATH_CHARS_MOST {
        return Err(format!("a path may be at most {AGENT_PATH_CHARS_MOST} characters"));
    }
    if path.chars().any(char::is_control) {
        return Err("a path is one line, with no control characters".into());
    }
    let bare = bare_path(path);
    if bare.split(['/', '\\']).any(|part| part == "..") {
        return Err("a path may not climb out with `..`".into());
    }
    // A `file://localhost` address goes on as the path it is: a machine
    // takes off `file://` alone.
    Ok(if bare.starts_with('/') && path.starts_with("file://") && !path.starts_with("file:///") { bare.to_owned() } else { path.to_owned() })
}

/// The longest query Quick Go-To takes, in characters.
const FIND_QUERY_CHARS_MOST: usize = 512;
/// The most project folders a query names for the node to index.
const FIND_ROOTS_MOST: usize = 64;
/// The most threads whose folders (where they work) are named, the newest.
const FIND_THREAD_FOLDERS_MOST: usize = 16;
/// How many threads a `files.recent` looks at, at least and at most.
const RECENT_LOOKED_LEAST: usize = 60;
const RECENT_LOOKED_MOST: usize = 300;
/// How many callers' scopes are kept, and for how long.
const SCOPES_KEPT: usize = 32;
const SCOPE_KEPT: Duration = Duration::from_secs(10);

/// Who asks, as scopes and project folders are kept for: a thread, the
/// member, or the hub.
fn caller_key(actor: &Actor) -> String {
    match actor {
        Actor::Thread { thread } => thread.to_string(),
        Actor::Member { member } => format!("member:{member}"),
        _ => "hub".into(),
    }
}

/// Every thread a node's answer names: its hits', its counts', and the path
/// a query named (by the node's word, and by its shape).
fn threads_named(found: &pill_proto::wire::FilesFound) -> Vec<String> {
    let mut named: Vec<String> = found.hits.iter().filter_map(|hit| hit.thread_id.clone()).chain(found.thread_matches.keys().cloned()).collect();
    if let Some(jump) = &found.path_jump {
        named.extend(jump.thread_id.clone());
        named.extend(pill_proto::thread_workspace_named(&jump.path));
    }
    named.sort();
    named.dedup();
    named
}
/// How long project folders named to a node stand before they are named
/// again: well within the ten minutes the node keeps them.
const ROOTS_RENAMED: Duration = Duration::from_secs(5 * 60);

/// What the node said, with what to do when it said it.
fn with_hint(why: &str, hint: Option<&str>) -> String {
    match hint {
        Some(hint) if !why.contains(hint) => format!("{why}. {hint}"),
        _ => why.to_owned(),
    }
}

/// What a thread in an Isolated VM is told when it would read, list, search
/// or show files on a machine: its VM is kept from every machine, its own
/// host's too. The hub's kept files alone are read, held to the thread's
/// walls ([`Files::read_kept_walled`]).
pub(crate) const VM_READS_NO_MACHINE: &str =
    "a thread in an isolated VM cannot read files on the owner's machines: only an upload the hub keeps, by the full path its message gives (`node: \"hub\"`); for anything else ask your project's Hive (or the member)";

/// What a thread in an Isolated VM is told when it sends a file by a path
/// outside its own folder in the machine's state.
pub(crate) const VM_SENDS_ITS_OWN: &str = "a thread in an isolated VM sends a file by its path only from its own folder (`.pill/node/threads/<this thread>`): copy it there first";

/// Whether `path` lies in `thread`'s own folder in a node's state, by its
/// shape ([`thread_dir_ids`]), wherever that state is: no other thread's
/// anywhere along it, and nothing that climbs out.
fn in_own_folder(path: &str, thread: &ThreadId) -> bool {
    is_rooted(path) && !path.split(['/', '\\']).any(|part| part == "..") && thread_dir_ids(path) == [thread.to_string()]
}

/// Whether `path` is absolute or under the home folder, as [`in_folder`]
/// takes one.
fn is_rooted(path: &str) -> bool {
    path.starts_with(['/', '~', '\\']) || path.as_bytes().get(1) == Some(&b':')
}

/// Who asks the member before one use of a machine's files
/// ([`Files::host_ask`]).
#[derive(Clone, Copy)]
enum HostAsker<'a> {
    Thread(&'a ThreadId),
    View(&'a pill_proto::SidebarPage),
}

/// Who reads the hub's kept files by path ([`Files::read_kept_walled`]).
enum KeptReader<'a> {
    Thread(&'a ThreadId),
    /// A View on the sidebar of this project (none: Home's).
    View(Option<ProjectId>),
}

/// [`KeptReader`], with what its use of a kept file is judged by.
enum KeptScope {
    Thread { thread: ThreadId, sender: crate::attachments::Sender, project: Option<ProjectId> },
    View { project: Option<ProjectId> },
}

/// Why a View's read of a machine it names, or names by its place, is
/// refused: one not paired, one its work does not reach and one away alike,
/// naming none.
const VIEW_NO_MACHINE: &str = "this View reaches no such machine, or it is away";
/// Why a machine from before agent reads is asked nothing for a View.
const VIEW_OLD_MACHINE: &str = "that machine's Pill is too old for a View to read files there: update it";
const VIEW_GONE: &str = "there is no such View";

/// The View a read is for, as the record has it now; none for one gone, and
/// for a pin, which runs nothing.
async fn view_row(record: &Record, page: &pill_proto::SidebarPageId) -> Result<Option<pill_proto::SidebarPage>, String> {
    let id = page.clone();
    let row = record.read_fast(move |store| store.find::<pill_proto::SidebarPage>(id.as_str())).await.map_err(|err| err.to_string())?;
    Ok(row.filter(|row| !row.is_pin()))
}

/// Who may read files on a node: the member, the hub, and every thread of
/// the owner's, and a View on its sidebar, in its own folders; never a contact's conversation, nor any other caller. A
/// thread in an Isolated VM is held further ([`VM_READS_NO_MACHINE`]).
/// Checked before any machine is asked.
async fn may_read_files(way: Option<&crate::way_in::WayIn>, actor: &Actor) -> Result<(), String> {
    match actor {
        Actor::Member { .. } | Actor::Hub => Ok(()),
        Actor::Thread { .. } => {
            let Some(way) = way else { return Err("files on a node are read on the hub".into()) };
            if let crate::attachments::Sender::Contact(_) = way.sender_of(actor).await {
                return Err("this conversation can't read files on the owner's machines".into());
            }
            Ok(())
        }
        // Held to its scope as it reads ([`Files::agent_read`]).
        Actor::Page { .. } if way.is_some() => Ok(()),
        _ => Err("only the member, the hub or a thread reads files on a node".into()),
    }
}

/// What a thread may see, read in `store`'s state of the record; `None`
/// for the member and the hub, who see all; `Err` for a thread the record
/// does not hold.
fn sight_in(store: &SqliteStore, actor: &Actor) -> Result<Result<Option<crate::reads::Sight>, String>, pill_record::StoreError> {
    let Actor::Thread { thread } = actor else { return Ok(Ok(None)) };
    match store.find::<Thread>(thread.as_str())? {
        Some(row) => Ok(Ok(Some(crate::reads::sight_of(store, row)?))),
        None => Ok(Err(format!("thread {thread} does not exist"))),
    }
}

/// A thread's walls on one read ([`Files::piece_walls`]): what it was
/// asked as, and the threads it may reach, as worked out at `rev`.
struct PieceWalls {
    actor: Actor,
    path: String,
    list: bool,
    /// The record's revision read before `allowed` was worked out.
    rev: pill_proto::Revision,
    allowed: Vec<String>,
    /// The machine it reads on, once known: held to the thread's reach
    /// again with the walls. None for the thread's own sandbox.
    node: Option<NodeId>,
}

/// Why a file read in pieces stopped: its machine said another size.
pub const FILE_CHANGED: &str = "the file changed while it was read";

/// Where a file a thread names is read ([`Files::thread_route`]).
struct ThreadRoute {
    node: NodeId,
    path: String,
    within: Vec<String>,
    walls: Option<PieceWalls>,
    /// Held to `within` on the machine: a contact's conversation, or a
    /// thread in an Isolated VM.
    own_only: bool,
    /// In an Isolated VM: in its own folder in the machine's state alone.
    in_vm: bool,
}

/// The entries of a folder asked for at a time ([`Files::input_list`]).
const INPUT_PAGE: u32 = 1_000;

/// A file or folder a thread names for a run, on the machine it was found
/// to be read on ([`Files::input_source`]).
pub(crate) struct InputSource {
    thread: ThreadId,
    route: ThreadRoute,
    /// On its cloud sandbox's link.
    sandbox: bool,
}

impl InputSource {
    /// Its path there.
    pub(crate) fn path(&self) -> &str {
        &self.route.path
    }

    /// Where its machine says it read, for a thread in an Isolated VM: in
    /// that thread's own folder there alone.
    fn own_folder_only(&self, read: &str) -> Result<(), FileError> {
        if self.route.in_vm && !in_own_folder(read, &self.thread) {
            return Err(FileError::Said(VM_SENDS_ITS_OWN.into()));
        }
        Ok(())
    }
}

/// A file read a piece at a time as an agent's (or the member's) own read,
/// on the machine (or cloud sandbox) it was found on ([`Files::agent_pieces`]).
/// A piece whose machine says the file is another size than it was when
/// its first byte was read fails (`the file changed while it was read`),
/// so a file grown or rebuilt mid-download is cut off, never passed off as
/// whole. One rewritten in place at the same size is not seen: a piece
/// carries no modification time, inode or tag to tell it by.
pub(crate) struct AgentPieces {
    files: Arc<Files>,
    record: Record,
    /// Who reads: a thread is held to the folders it is allowed.
    actor: Actor,
    node: NodeId,
    path: String,
    within: Vec<String>,
    /// The thread each order names: its own, for a read where it runs;
    /// none for a machine named, as `files.read_from_node`.
    thread: Option<ThreadId>,
    /// A thread's, held again before each piece ([`Files::allowed_now`]);
    /// none for the member and the hub.
    walls: tokio::sync::Mutex<Option<PieceWalls>>,
    /// The file's name: its path's last part.
    pub(crate) name: String,
    /// The file's size as its first byte's read said it, once read.
    expected_size: Option<u64>,
}

impl AgentPieces {
    /// Where it is read: the machine (or cloud sandbox's link), and its path
    /// there as every piece is asked of it.
    pub(crate) fn at(&self) -> (&NodeId, &str) {
        (&self.node, &self.path)
    }

    /// One piece, and the file's size as its machine said it.
    async fn read(&self, offset: u64, length: u64) -> Result<(Vec<u8>, u64), String> {
        let allowed = {
            let mut walls = self.walls.lock().await;
            Box::pin(self.files.allowed_now(&self.record, &mut walls)).await?
        };
        // Under fine-grained folder access: only in the folders it is
        // allowed there, looked at again for each piece.
        let held = Box::pin(self.files.held_to(&self.record, &self.actor, &self.node, &[&self.path])).await?;
        let id = self.files.order_id("files");
        let mut order = ReadFile { id: id.clone(), path: self.path.clone(), within: self.within.clone(), offset, length: Some(length), thread: self.thread.clone(), unrestricted: true, allowed_threads: allowed, ..ReadFile::default() };
        hold_read(&mut order, held.as_ref());
        let piece = match self.files.ask(&self.node, id, HubFrame::ReadFile(order)).await? {
            NodeFrame::FilePiece(piece) => piece,
            _ => return Err("the machine answered something else".into()),
        };
        if let Some(why) = &piece.error {
            let why = with_hint(why, piece.failure.hint.as_deref());
            return Err(match &held {
                Some(held) => held.said(&self.path, why),
                None => why,
            });
        }
        if self.expected_size.is_some_and(|expected| piece.size != expected) {
            return Err(FILE_CHANGED.into());
        }
        let bytes = match (piece.text, piece.base64) {
            (Some(text), _) => text.into_bytes(),
            (None, Some(data)) => crate::pictures::base64_decode(&data).map_err(|_| "the machine sent bytes that are not base64".to_owned())?,
            (None, None) => Vec::new(),
        };
        Ok((bytes, piece.size))
    }
}

impl crate::file_stream::PieceReader for AgentPieces {
    fn piece(&self, offset: u64, length: u64) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Vec<u8>, String>> + Send + '_>> {
        Box::pin(async move { self.read(offset, length).await.map(|(bytes, _)| bytes) })
    }
}

/// What a caller may see of threads, and the folders the projects it sees
/// work in ([`Files::scope`]).
#[derive(Clone)]
struct Scope {
    /// The threads it sees; `None` for the member and the hub, who see all.
    seen: Option<Arc<HashSet<String>>>,
    /// The folders its projects work in, for the node to index beside Home
    /// and its drives: what each sends and the paths its tasks name, and
    /// where its newest threads work. Only a hint of what to index: what a
    /// query finds is any file on the owner's machine, as any read of a
    /// node is (a sealed project's folders included, once any caller named
    /// them); threads' own folders alone are held to sight.
    roots: Arc<Vec<String>>,
    /// The threads it sees, the most lately active first.
    active: Arc<Vec<String>>,
}

/// [`Scope`], from one pass over the record's projects, threads and items.
fn scope_from(store: &SqliteStore, sight: Option<&crate::reads::Sight>) -> Result<Scope, pill_record::StoreError> {
    let all_projects = store.all::<Project>()?;
    let projects: HashSet<ProjectId> = all_projects.iter().filter(|p| sight.is_none_or(|s| s.sees_project(&p.id))).map(|p| p.id.clone()).collect();
    let threads = store.all::<Thread>()?;
    let items = store.all::<Item>()?;
    let mut roots: Vec<String> = Vec::new();
    let mut add = |paths: Vec<String>| {
        for path in paths {
            if roots.len() < FIND_ROOTS_MOST && !roots.contains(&path) {
                roots.push(path);
            }
        }
    };
    for project in all_projects.iter().filter(|p| projects.contains(&p.id)) {
        add(pill_proto::sent_folder_paths(&project.settings.sent.folders));
    }
    let in_seen_project = |project: &Option<ProjectId>| project.as_ref().is_some_and(|p| projects.contains(p));
    for thread in threads.iter().filter(|t| t.state != ThreadState::Archived && in_seen_project(&t.project)) {
        add(pill_proto::task_paths_kept(&thread.paths));
    }
    for item in items.iter().filter(|i| i.state.owed() && in_seen_project(&i.project)) {
        add(pill_proto::task_paths_kept(&item.paths));
    }
    let mut seen_threads: Vec<&Thread> = threads.iter().filter(|t| sight.is_none_or(|s| s.sees_thread(t))).collect();
    seen_threads.sort_by(|a, b| b.last_at.cmp(&a.last_at).then_with(|| b.id.cmp(&a.id)));
    let working: Vec<String> = seen_threads
        .iter()
        .filter(|t| t.state != ThreadState::Archived && in_seen_project(&t.project))
        .take(FIND_THREAD_FOLDERS_MOST)
        // Never a thread's own folder in Pill's state: those are the node's
        // to index, by thread.
        .filter_map(|t| t.folder.as_deref().filter(|f| pill_proto::thread_workspace_named(f).is_none()).and_then(|f| pill_proto::task_paths_ok(&[f.to_owned()]).ok()).and_then(|mut ok| ok.pop()))
        .collect();
    add(working);
    let active: Vec<String> = seen_threads.iter().take(RECENT_LOOKED_MOST).map(|t| t.id.to_string()).collect();
    let seen = sight.map(|s| Arc::new(s.threads.iter().map(ToString::to_string).collect::<HashSet<String>>()));
    Ok(Scope { seen, roots: Arc::new(roots), active: Arc::new(active) })
}

/// Hits inside threads' own folders the caller may not see, dropped, and
/// a path the query named that lies in one said not to be there (by the
/// thread the node said it is in, however its folder is named): how many
/// of `total_matched` lay in such threads, by the node's own count.
fn held_hits(seen: Option<&HashSet<String>>, found: &mut pill_proto::wire::FilesFound) -> u64 {
    let Some(seen) = seen else { return 0 };
    let hidden: u64 = found.thread_matches.iter().filter(|(thread, _)| !seen.contains(*thread)).map(|(_, n)| *n).sum();
    found.thread_matches.retain(|thread, _| seen.contains(thread));
    found.hits.retain(|hit| hit.thread_id.as_ref().is_none_or(|thread| seen.contains(thread)));
    if let Some(jump) = &mut found.path_jump {
        let by_node = jump.thread_id.as_ref().is_some_and(|thread| !seen.contains(thread));
        // A path shaped as a thread's own folder: held the same, whichever node said it.
        let by_shape = pill_proto::thread_workspace_named(&jump.path).is_some_and(|thread| !seen.contains(&thread));
        if by_node || by_shape {
            // Said as if it were not there: a sealed thread's folder tells nothing.
            *jump = pill_proto::PathJump { path: jump.path.clone(), status: pill_proto::JumpStatus::NotFound, ..pill_proto::PathJump::default() };
        }
    }
    hidden
}

/// Keys, logins and projects' `.env` files among what a node found, dropped
/// for a thread, for a node from before it left them out itself; a path the
/// query named that is one, said as one not there.
fn keys_unfound(found: &mut pill_proto::wire::FilesFound) {
    let open = |path: &str| pill_proto::node_files::host_read(path) == HostRead::Open;
    let had = found.hits.len();
    found.hits.retain(|hit| open(&hit.path));
    found.total_matched = found.total_matched.saturating_sub((had - found.hits.len()) as u64);
    if let Some(jump) = found.path_jump.as_mut().filter(|jump| !open(&jump.path)) {
        *jump = pill_proto::PathJump { path: jump.path.clone(), status: pill_proto::JumpStatus::NotFound, ..pill_proto::PathJump::default() };
    }
}

/// Each thread's folder a node said, kept only for a thread the record has
/// and the caller sees, with its title, role, project and last time; the
/// newest first.
async fn enrich_recent(record: &Record, seen: Option<Arc<HashSet<String>>>, groups: Vec<pill_proto::RecentThread>) -> Result<Vec<pill_proto::RecentThread>, String> {
    record
        .read(move |store| {
            let mut out: Vec<pill_proto::RecentThread> = Vec::new();
            for mut group in groups {
                if seen.as_ref().is_some_and(|seen| !seen.contains(&group.thread_id)) {
                    continue;
                }
                let Ok(id) = ThreadId::parse(&group.thread_id) else { continue };
                let Some(row) = store.find::<Thread>(id.as_str())? else { continue };
                group.thread_title = Some(match &seen {
                    Some(_) => store.title_for(&Actor::Hub, &row)?,
                    None => row.title.clone(),
                });
                group.thread_role = match &row.role {
                    Some(role) => store.find::<pill_proto::Role>(role.as_str())?.map(|r| r.name),
                    None => None,
                };
                group.project_id = row.project.as_ref().map(ToString::to_string);
                group.project_name = match &row.project {
                    Some(project) => store.find::<Project>(project.as_str())?.map(|p| p.name),
                    None => None,
                };
                group.last_at = row.last_at;
                out.push(group);
            }
            out.sort_by(|a, b| b.newest_at.cmp(&a.newest_at).then_with(|| b.last_at.cmp(&a.last_at)).then_with(|| a.thread_id.cmp(&b.thread_id)));
            Ok(out)
        })
        .await
        .map_err(|err| err.to_string())
}

/// Whether `named` is this machine's name `host`, without regard to case,
/// whole or before its first dot (`myserver` for `myserver.local`).
fn is_host(host: &str, named: &str) -> bool {
    let short = |name: &str| name.split('.').next().unwrap_or(name).to_owned();
    host.eq_ignore_ascii_case(named) || (!named.contains('.') && short(host).eq_ignore_ascii_case(named))
}

/// Whether two machine names are the same machine: whole, or before their
/// first dots, without regard to case (`myserver.lan` and `myserver.local`).
fn same_machine(a: &str, b: &str) -> bool {
    let short = |name: &str| name.split('.').next().unwrap_or(name).to_ascii_lowercase();
    a.eq_ignore_ascii_case(b) || short(a) == short(b)
}

/// Whether `named` is the hub itself, given the machines `paired` and the
/// hub's machine name `host`. A paired machine always wins: its id or
/// name, even `hub`. Else `hub` in any case is the hub; and the hub's
/// machine name is too, unless a paired machine is that machine already
/// (a node on the hub's own computer).
pub(crate) fn hub_named(named: Option<&str>, paired: &[crate::keys::Paired], host: Option<&str>) -> bool {
    let Some(named) = named.map(str::trim).filter(|n| !n.is_empty()) else { return false };
    let live = || paired.iter().filter(|node| !node.revoked);
    if live().any(|node| node.id.as_str() == named || node.name == named) {
        return false;
    }
    if named.eq_ignore_ascii_case(HUB_NODE) {
        return true;
    }
    host.is_some_and(|host| is_host(host, named) && !live().any(|node| same_machine(&node.name, host)))
}

/// A folder listed or a file read among the files the hub keeps
/// (`uploads`), for `node: "hub"`: `path` full or under `~`, resolved with
/// links followed, and read only when it lands inside `uploads`; anything
/// else on the hub's machine (its keys, its record, its quarantine, the
/// system's) is refused without saying whether it is there. Read as a
/// member's own read is ([`pill_files::list_unrestricted`],
/// [`pill_files::read_unrestricted`]): a plain file alone, never through a
/// link swapped in, and no dot name left out (an uploaded `.env` is one of
/// its files). `attachment_file`: whether the caller may call that tool
/// ([`kept_relative_hint`]). Blocking.
fn read_kept(uploads: &std::path::Path, path: &str, id: String, order: Order, attachment_file: bool) -> Result<Value, String> {
    let named = bare_path(path);
    let expanded = pill_files::expand(named);
    if !expanded.is_absolute() {
        return Err(kept_relative_hint(path, attachment_file));
    }
    let root = std::fs::canonicalize(uploads).map_err(|_| "the hub keeps no files yet".to_owned())?;
    let outside = || kept_outside(path);
    let resolved = match std::fs::canonicalize(&expanded) {
        Ok(resolved) => resolved,
        // Missing: said so only when it would have been among them.
        Err(_) if expanded.starts_with(uploads) || expanded.starts_with(&root) => return Err(format!("{path}: there is no such file among the hub's kept files")),
        Err(_) => return Err(outside()),
    };
    if !resolved.starts_with(&root) {
        return Err(outside());
    }
    let resolved = resolved.to_string_lossy().into_owned();
    match order {
        Order::List { after, limit, tree } => {
            let page = pill_files::list_unrestricted(&ListFolder { id, path: resolved, within: Vec::new(), after, limit: Some(limit), unrestricted: true, allowed_threads: None, glob: tree.glob, ..ListFolder::default() });
            match page.error {
                Some(why) => Err(why),
                None => Ok(json!({ "node": HUB_NODE, "page": page })),
            }
        }
        Order::Read { offset, length, lines } => {
            let piece = pill_files::read_unrestricted(&read_order(id, resolved, offset, length, lines, None));
            match piece.error {
                Some(why) => Err(why),
                None => Ok(json!({ "node": HUB_NODE, "piece": piece })),
            }
        }
    }
}

/// Whether `bytes`, a file's start, holds what a read of lines `start` to
/// `end` gives: every one of them, or `most` bytes from `start` on.
fn lines_held(bytes: &[u8], start: u32, end: u32, most: u64) -> bool {
    let mut ends = bytes.iter().enumerate().filter(|(_, byte)| **byte == b'\n').map(|(at, _)| at);
    let from = if start <= 1 {
        0
    } else {
        match ends.nth(start as usize - 2) {
            Some(at) => at + 1,
            None => return false,
        }
    };
    let rest = &bytes[from..];
    rest.len() as u64 >= most || rest.iter().filter(|byte| **byte == b'\n').count() as u64 > u64::from(end.saturating_sub(start))
}

/// What `node: "hub"` says of a path outside the files it keeps, for a
/// member's read ([`read_kept`]) and a thread's ([`kept_look`]) alike: the
/// way on (an upload's full path named in a message, or a machine), never
/// where the hub keeps them nor whether the path is there.
fn kept_outside(path: &str) -> String {
    format!("{path} is not inside the hub's kept files: node \"hub\" holds only uploads (att_*), read by the full path named in a message; name a connected machine instead of \"hub\"")
}

/// What `node: "hub"` says of a path that is not full, for a member's read
/// ([`read_kept`]) and a thread's ([`kept_look`]) alike (Hill-Climb 15F):
/// decided from the words named alone, before any file is looked at, so
/// the same whether an upload is there or not. An upload's name (`att_*`,
/// `attachments/...`) is never resolved here: the full path its message
/// named is asked for. Anything else: the hub has no working folder, and a
/// machine is named for a project's files. Never where the hub keeps them,
/// nor any machine's name. Its first part is read with `.` parts, either
/// slash and case set aside (`.\att_*`, `.//att_*`, `ATT_*`,
/// `Attachments\...`): words alone, nothing looked up. Hill-Climb 18A: an
/// upload's name is pointed at `attachment_file`, which reads it by its
/// id, only when `attachment_file` says the caller may call that tool
/// ([`offers_attachment_file`]); else never named.
fn kept_relative_hint(path: &str, attachment_file: bool) -> String {
    let named = bare_path(path);
    let first = named.split(['/', '\\']).find(|part| !part.is_empty() && *part != ".").unwrap_or("").to_ascii_lowercase();
    if first.starts_with("att_") || first == "attachments" {
        let tool = if attachment_file { "; for an att_* name use `attachment_file`" } else { "" };
        format!("{path}: node \"hub\" reads an upload only by its full path: pass the full upload path as given in the message, not an att_* name or attachments/ path{tool}")
    } else {
        format!("{path}: node \"hub\" has no working directory and serves only uploads (att_*) by the full path given in a message; for workspace files, name a connected machine instead of \"hub\"")
    }
}

/// Whether `path`, named to `node: "hub"`, is not full: refused in
/// [`kept_relative_hint`]'s words, as [`read_kept`] and [`kept_look`] read
/// it (`file://` and `~` set aside).
fn kept_relative(path: &str) -> bool {
    !pill_files::expand(bare_path(path)).is_absolute()
}

/// Whether `actor` may call `attachment_file`, as that tool holds it: the
/// member and the hub; a thread whose tools allow it
/// ([`crate::tools::allowed`]) that is no contact's conversation and has
/// no side in a sealed compartment ([`crate::reads::Held::Sealed`]).
async fn offers_attachment_file(record: &Record, actor: &Actor) -> bool {
    if crate::reads::held_from_thread(record, actor, "attachment.file", crate::reads::Held::Sealed).await.is_err() {
        return false;
    }
    let Actor::Thread { thread } = actor else { return true };
    let id = thread.clone();
    record
        .read(move |store| match store.find::<Thread>(id.as_str())? {
            Some(row) => Ok(crate::tools::allowed("attachment_file", &crate::tools::caller_for_row(store, &row)?)),
            None => Ok(false),
        })
        .await
        .unwrap_or(false)
}

/// What a thread is told of a kept file it may not use, or one not there,
/// or anything else among the hub's kept files that is no file of one: the
/// same words for each ([`Files::read_kept_walled`]).
fn kept_missing(path: &str) -> String {
    format!("{path}: there is no such file among the hub's kept files")
}

/// What a thread is told of a thread's own folder it does not see, sealed
/// or never there: the same words for each ([`Files::walls_for`]).
pub(crate) fn thread_dir_missing(path: &str) -> String {
    format!("{path}: No such file or directory")
}

/// A path's parts as a machine's path is compared here: trimmed, a
/// `file://` taken off, a Windows `\` read as `/`, a Windows `\\?\` (and
/// `\\?\UNC\`, a share's: `\\server\share`) taken off its start as a
/// node's `shown_path` does, and a Mac's `/System/Volumes/Data` (its disk's
/// own name for the same folders) taken off its start.
fn path_parts(path: &str) -> Vec<String> {
    let bare = bare_path(path).replace('\\', "/");
    const VERBATIM_UNC: &str = "//?/unc/";
    let bare = if bare.get(..VERBATIM_UNC.len()).is_some_and(|head| head.eq_ignore_ascii_case(VERBATIM_UNC)) {
        format!("//{}", &bare[VERBATIM_UNC.len()..])
    } else if let Some(rest) = bare.strip_prefix("//?/") {
        rest.to_owned()
    } else {
        bare
    };
    const MAC_DATA: &str = "/system/volumes/data";
    let bare = match bare.get(..MAC_DATA.len()) {
        Some(head) if head.eq_ignore_ascii_case(MAC_DATA) && bare[MAC_DATA.len()..].starts_with('/') => bare[MAC_DATA.len()..].to_owned(),
        _ => bare,
    };
    bare.split('/').filter(|part| !part.is_empty() && *part != ".").map(str::to_owned).collect()
}

/// Whether a folder's name is one a node keeps threads' own folders in:
/// `threads` or `sandbox-packs`, in any case.
fn is_threads_name(name: &str) -> bool {
    name.eq_ignore_ascii_case("threads") || name.eq_ignore_ascii_case(pill_proto::sandbox_jobs::SANDBOX_PACKS_DIR)
}

/// A thread's id as a folder names it, in any case: `thr_` and its 26
/// letters, said as the record says it.
pub(crate) fn thread_id_ci(name: &str) -> Option<String> {
    let lower = name.trim().to_ascii_lowercase();
    let rest = lower.strip_prefix("thr_")?;
    ThreadId::parse(&format!("thr_{}", rest.to_ascii_uppercase())).ok().map(|id| id.to_string())
}

/// The threads whose own folders in a node's state `path` names, by its
/// shape alone: every `threads/<thread>` or `sandbox-packs/<thread>` along
/// it, wherever the node's state lies, in any case, and whatever lies
/// inside (a `.ssh` too). None for a path that names none.
pub(crate) fn thread_dir_ids(path: &str) -> Vec<String> {
    let parts = path_parts(path);
    let mut ids: Vec<String> = Vec::new();
    for pair in parts.windows(2) {
        if is_threads_name(&pair[0]) {
            if let Some(id) = thread_id_ci(&pair[1]) {
                if !ids.contains(&id) {
                    ids.push(id);
                }
            }
        }
    }
    ids
}

/// Whether `path`, by its shape alone, names Pill's own data that no
/// thread reads on any machine: a home folder's `.pill` itself, a hub's
/// (`.pill/hub/...`, but for its local node's threads' own folders,
/// `.pill/hub/local-node/data/{threads,sandbox-packs}/...`, as
/// [`is_local_node_threads`] says), a node's other than its threads' own folders
/// (`.pill/node`, `.pill/node/homes/...`, `.pill/node/engine/...`: only
/// `.pill/node/threads/...` and `.pill/node/sandbox-packs/...` go on to the
/// threads' walls), and anything named through a Mac's volume file system
/// (`/.vol/<device>/<inode>`, which reaches a file by what it is, past every
/// folder on the way), in any case. In a home folder (`~`,
/// `/Users/<user>`, `/home/<user>`, `/root`, `<drive>:\Users\<user>`) all
/// of `.pill` is Pill's (`~/.pill/node.log` too) but for those threads'
/// own folders, so it is refused before any machine is asked. A file of
/// the same name elsewhere (an app's own `sessions.sqlite3`, a project's
/// own `.pill` folder and its settings, listed and read, but for a
/// `.pill/hub` or `.pill/node` in it) is the user's. The node walls the
/// rest by what each path really is.
pub(crate) fn names_pill_data(path: &str) -> bool {
    let parts: Vec<String> = path_parts(path).iter().map(|part| part.to_ascii_lowercase()).collect();
    let home_pill_itself = parts.last().is_some_and(|last| last == ".pill") && in_home_folder(&parts[..parts.len() - 1]);
    if parts.first().is_some_and(|first| first == ".vol") || home_pill_itself {
        return true;
    }
    for (at, pair) in parts.windows(2).enumerate() {
        if pair[0] != ".pill" {
            continue;
        }
        let threads = match pair[1].as_str() {
            "node" => parts.get(at + 2).is_some_and(|next| is_threads_name(next)),
            "hub" => is_local_node_threads(&parts[at + 2..]),
            _ => false,
        };
        if !threads && (pair[1] == "hub" || pair[1] == "node" || in_home_folder(&parts[..at])) {
            return true;
        }
    }
    false
}

/// Whether `parts` (lower-cased, as [`path_parts`] gives them) are a home
/// folder, the one Pill keeps its `.pill` folder in: `~`, `/Users/<user>`,
/// `/home/<user>`, `/root`, a Mac's root's `/var/root` (`/private/var/root`
/// as it really is), Fedora Atomic's `/var/home/<user>`, or
/// `<drive>:\Users\<user>`.
fn in_home_folder(parts: &[String]) -> bool {
    let drive = |part: &str| part.len() == 2 && part.ends_with(':') && part.as_bytes()[0].is_ascii_alphabetic();
    match parts {
        [one] => one == "~" || one == "root",
        [top, next] => top == "users" || top == "home" || (top == "var" && next == "root"),
        [first, top, next] => (drive(first.as_str()) && top == "users") || (first == "var" && top == "home") || (first == "private" && top == "var" && next == "root"),
        _ => false,
    }
}

/// Whether `path` names the hub's own data as this hub keeps it
/// ([`HubDataWalls`], made afresh: the hub keeps its own,
/// [`Files::own_hub_data_walls`]).
#[cfg(test)]
fn names_hub_data(uploads: &std::path::Path, path: &str) -> bool {
    HubDataWalls::of(uploads).matches(path)
}

/// The hub's own data as this hub keeps it, for a node on the hub's own
/// machine: the whole folder its uploads lie in (its record,
/// `transcripts.db`, `keys.db`, `local.key`, `owner`, the local node's
/// key, log and record, and all else it keeps beside them), wherever that
/// lies (`PILL_HUB_DATA`), as written and as resolved, with no read of the
/// record; but for the local node's threads' own folders
/// (`local-node/data/threads/...`, `local-node/data/sandbox-packs/...`,
/// [`is_local_node_threads`]), which go on to the threads' walls as any
/// node's do. The uploads folder itself is named too, as written and
/// resolved, so that one whose folder the system shares with everything
/// ([`shared_with_everything`]: the whole machine, the home folder, the
/// temporary one), never walled whole, is still held; and the uploads are
/// walled whole, with nothing in them let through. Beside uploads in such
/// a shared folder, what the hub keeps at its top is walled by name
/// (its record files and keys, [`pill_files::is_pill_top_file`], and its
/// local node's folder but for its threads' own). A path given from the
/// home folder (`~/...`) is read as the home folder's own.
struct HubDataWalls {
    /// The uploads folder, as written and resolved, a part at a time.
    uploads: Vec<Vec<String>>,
    /// The folder the uploads lie in, as written and resolved, a part at a
    /// time; none where the system shares it with everything.
    data: Vec<Vec<String>>,
    /// The folder the uploads lie in where the system shares it with
    /// everything (the home folder, the temporary one), as written and
    /// resolved: only the hub's own files at its top are walled.
    shared: Vec<Vec<String>>,
    /// The home folder (`HOME`, else `USERPROFILE`), a part at a time, for
    /// a path that starts `~`; none with no home.
    home: Vec<String>,
}

impl HubDataWalls {
    /// The walls of a hub keeping its uploads in `uploads`, its folders
    /// resolved now (an uploads folder not made yet resolved by its parent).
    /// Blocking, once.
    fn of(uploads: &std::path::Path) -> HubDataWalls {
        let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).filter(|home| !home.is_empty()).map(std::path::PathBuf::from);
        HubDataWalls::of_in(uploads, home.as_deref())
    }

    /// [`HubDataWalls::of`], with the home folder a `~/...` path is read
    /// in given (`home`).
    fn of_in(uploads: &std::path::Path, home: Option<&std::path::Path>) -> HubDataWalls {
        let folded = |dir: &std::path::Path| -> Vec<String> { path_parts(&dir.to_string_lossy()).iter().map(|part| part.to_lowercase()).collect() };
        let mut uploads_as = vec![uploads.to_path_buf()];
        match std::fs::canonicalize(uploads) {
            Ok(real) => uploads_as.push(real),
            Err(_) => {
                if let (Some(parent), Some(name)) = (uploads.parent().filter(|parent| !parent.as_os_str().is_empty()), uploads.file_name()) {
                    if let Ok(real) = std::fs::canonicalize(parent) {
                        uploads_as.push(real.join(name));
                    }
                }
            }
        }
        let (mut data_as, mut shared_as) = (Vec::new(), Vec::new());
        if let Some(data) = uploads.parent().filter(|data| !data.as_os_str().is_empty()) {
            // `/` itself is never walled, not even by name at its top.
            let into = if !shared_with_everything(data) {
                Some(&mut data_as)
            } else if data.parent().is_some() {
                Some(&mut shared_as)
            } else {
                None
            };
            if let Some(into) = into {
                into.push(data.to_path_buf());
                if let Ok(real) = std::fs::canonicalize(data) {
                    into.push(real);
                }
            }
        }
        let parts_of = |dirs: Vec<std::path::PathBuf>| -> Vec<Vec<String>> {
            let mut all: Vec<Vec<String>> = Vec::new();
            for parts in dirs.iter().map(|dir| folded(dir)) {
                if !parts.is_empty() && !all.contains(&parts) {
                    all.push(parts);
                }
            }
            all
        };
        let home = home.map(folded).unwrap_or_default();
        HubDataWalls { uploads: parts_of(uploads_as), data: parts_of(data_as), shared: parts_of(shared_as), home }
    }

    /// Whether `path`, by its shape, names the hub's own data: anything in
    /// its uploads, or anything in the folder they lie in but the local
    /// node's threads' own folders.
    fn matches(&self, path: &str) -> bool {
        let mut parts: Vec<String> = path_parts(path).iter().map(|part| part.to_lowercase()).collect();
        // `~/...` is the home folder's: read as it, so a hub data folder
        // in the home is held by that name too.
        if parts.first().is_some_and(|first| first == "~") && !self.home.is_empty() {
            parts.splice(..1, self.home.iter().cloned());
        }
        if self.uploads.iter().any(|prefix| !prefix.is_empty() && parts.starts_with(prefix)) {
            return true;
        }
        if self.data.iter().any(|prefix| !prefix.is_empty() && parts.starts_with(prefix) && !is_local_node_threads(&parts[prefix.len()..])) {
            return true;
        }
        // In a folder shared with everything: the hub's own files at its
        // top, its Agent-Managed servers' keys, and its local node's folder
        // but for its threads' own. No folder of a name a user's own may
        // have too (`run`, `pages`, `homes`...).
        self.shared.iter().any(|prefix| {
            if prefix.is_empty() || !parts.starts_with(prefix) {
                return false;
            }
            match &parts[prefix.len()..] {
                [name] => pill_files::is_pill_top_file(name) || name == crate::local::LOCAL_NODE_DIR || name == crate::agent_managed_nodes::AGENT_MANAGED_DIR,
                rest @ [first, ..] => first == crate::agent_managed_nodes::AGENT_MANAGED_DIR || (first == crate::local::LOCAL_NODE_DIR && !is_local_node_threads(rest)),
                [] => false,
            }
        })
    }
}

/// Whether `rest` (lower-cased parts, from the hub's data folder) lies in
/// the local node's threads' own folders, or is one of those folders
/// itself: `local-node/data/threads[/...]` or
/// `local-node/data/sandbox-packs[/...]` ([`crate::local`]).
fn is_local_node_threads(rest: &[String]) -> bool {
    rest.len() >= 3 && rest[0] == crate::local::LOCAL_NODE_DIR && rest[1] == crate::local::LOCAL_NODE_DATA_DIR && is_threads_name(&rest[2])
}

/// Whether a folder is one the system shares with everything: the whole
/// machine, the home folder, the temporary one (each as written or as it
/// really is). Not Pill's alone to wall off (as a node's
/// `drive::shared_with_everything`).
fn shared_with_everything(dir: &std::path::Path) -> bool {
    let real = |path: &std::path::Path| std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let folded = |dir: &std::path::Path| -> Vec<String> { path_parts(&dir.to_string_lossy()).iter().map(|part| part.to_lowercase()).collect() };
    let (as_written, as_is) = (folded(dir), folded(&real(dir)));
    if dir.parent().is_none() || as_written.is_empty() || as_is.is_empty() {
        return true;
    }
    let home = std::env::var_os("HOME").filter(|home| !home.is_empty()).map(std::path::PathBuf::from);
    home.into_iter().chain(std::iter::once(std::env::temp_dir())).any(|shared| {
        let (shared, shared_real) = (folded(&shared), folded(&real(&shared)));
        [&shared, &shared_real].iter().any(|shared| **shared == as_written || **shared == as_is)
    })
}

/// Whether `path` is a folder a node keeps threads' own folders in
/// ([`is_threads_name`]), whose listing names them.
pub(crate) fn is_threads_parent_dir(path: &str) -> bool {
    path_parts(path).last().is_some_and(|last| is_threads_name(last))
}

/// A path among the hub's kept files, looked at for a thread
/// ([`kept_look`]): where it resolved, and the ids kept there with the
/// names each keeps in it.
struct KeptLook {
    resolved: std::path::PathBuf,
    found: Vec<(pill_proto::AttachmentId, Vec<String>)>,
}

/// What a thread's read names among the hub's kept files
/// ([`Files::read_kept_walled`]): a content's own folder
/// (`<uploads>/<xx>/<sha>`, `list`) or a file in it
/// (`<uploads>/<xx>/<sha>/<name>`), and nothing else (the uploads folder,
/// its index and lists, a two-letter folder: [`kept_missing`]); and the ids
/// kept there, by that content's list (`.refs/<sha>`), or, for `previews`,
/// the ids whose previews it holds, from the index. `attachment_file`:
/// whether the thread may call that tool ([`kept_relative_hint`]).
/// Blocking.
fn kept_look(uploads: &std::path::Path, path: &str, list: bool, previews: bool, attachment_file: bool) -> Result<KeptLook, String> {
    let named = bare_path(path);
    let expanded = pill_files::expand(named);
    if !expanded.is_absolute() {
        return Err(kept_relative_hint(path, attachment_file));
    }
    let root = std::fs::canonicalize(uploads).map_err(|_| kept_missing(path))?;
    let outside = || kept_outside(path);
    let resolved = match std::fs::canonicalize(&expanded) {
        Ok(resolved) => resolved,
        Err(_) if expanded.starts_with(uploads) || expanded.starts_with(&root) => return Err(kept_missing(path)),
        Err(_) => return Err(outside()),
    };
    let Ok(rest) = resolved.strip_prefix(&root) else { return Err(outside()) };
    let parts: Vec<String> = rest.components().map(|part| part.as_os_str().to_string_lossy().into_owned()).collect();
    let (shard, sha) = match (list, parts.as_slice()) {
        (true, [shard, sha]) | (false, [shard, sha, _]) => (shard.clone(), sha.clone()),
        _ => return Err(kept_missing(path)),
    };
    let hex = |text: &str| text.bytes().all(|b| b.is_ascii_hexdigit());
    if shard.len() != 2 || sha.len() != 64 || !hex(&shard) || !hex(&sha) || !sha.starts_with(&shard) {
        return Err(kept_missing(path));
    }
    // The ids keeping this content, or (for `previews`) the ids whose
    // previews it holds: each read from that content's own list alone,
    // never the whole index.
    let ids = if previews { crate::attachments::ids_of_derivative(uploads, &sha) } else { crate::attachments::ids_of_content(uploads, &sha) };
    let metas: Vec<pill_proto::AttachmentMeta> = ids.iter().filter_map(|id| crate::attachments::recall(uploads, id)).collect();
    let mut found: Vec<(pill_proto::AttachmentId, Vec<String>)> = Vec::new();
    for meta in metas {
        let mut names: Vec<String> = Vec::new();
        for kept in std::iter::once(&meta.path).chain(meta.derivatives.iter().map(|made| &made.path)) {
            let Ok(file) = std::fs::canonicalize(kept) else { continue };
            let here = if list { file.parent() == Some(resolved.as_path()) } else { file == resolved };
            if let (true, Some(name)) = (here, file.file_name()) {
                let name = name.to_string_lossy().into_owned();
                if !names.contains(&name) {
                    names.push(name);
                }
            }
        }
        if !names.is_empty() && !found.iter().any(|(id, _)| *id == meta.id) {
            found.push((meta.id, names));
        }
    }
    Ok(KeptLook { resolved, found })
}

/// The folders a project's work may read: what it sends with its work and
/// the paths Hive named on its tasks (its threads', its open items'). For
/// no project: every project's, and the paths of threads outside any.
/// `path` as it is when absolute or under the home folder (`~`), else in
/// `folder`; `file://` and a leading `./` are dropped.
pub(crate) fn in_folder(path: &str, folder: &str) -> String {
    let path = bare_path(path);
    if path.starts_with('/') || path.starts_with('~') || path.starts_with('\\') || path.as_bytes().get(1) == Some(&b':') {
        return path.to_owned();
    }
    let rest = path.strip_prefix("./").unwrap_or(path);
    format!("{}/{}", folder.trim_end_matches(['/', '\\']), rest)
}

pub(crate) fn project_folders(store: &SqliteStore, project: Option<&ProjectId>) -> Result<Vec<String>, pill_record::StoreError> {
    let mut within: Vec<String> = Vec::new();
    let mut add = |paths: &[String]| {
        for path in paths {
            if !within.contains(path) {
                within.push(path.clone());
            }
        }
    };
    for row in store.all::<Project>()? {
        if project.is_none_or(|id| *id == row.id) {
            // An older record may hold a folder no task may read now (`/`,
            // `~`, a keys folder): it is left out, as a task's are.
            add(&pill_proto::sent_folder_paths(&row.settings.sent.folders));
        }
    }
    for thread in store.all::<Thread>()? {
        if thread.state != ThreadState::Archived && (project.is_none() || thread.project.as_ref() == project) {
            add(&pill_proto::task_paths_kept(&thread.paths));
        }
    }
    for item in store.all::<Item>()? {
        if item.state.owed() && (project.is_none() || item.project.as_ref() == project) {
            add(&pill_proto::task_paths_kept(&item.paths));
        }
    }
    Ok(within)
}

/// The folders one thread may read on `node` (`None`: on any node): its
/// own task's paths, those of the owed (open or later) items it holds a
/// claim on, what its project sends with its work on that node or on any
/// machine, and what it was let read on that node alone. Paths an older
/// record kept that no task may read now (`~`) are left out.
pub(crate) fn thread_folders(store: &SqliteStore, thread: &ThreadId, node: Option<&NodeId>) -> Result<Vec<String>, pill_record::StoreError> {
    let Some(row) = store.find::<Thread>(thread.as_str())? else { return Ok(Vec::new()) };
    // A folder in Pill's state its line gave it is kept; no other is.
    let line = workspace_lineage(store, &row)?;
    let line: Vec<&str> = line.iter().map(String::as_str).collect();
    let mut within = pill_proto::task_paths_kept_of(&row.paths, &line);
    if let Some(node) = node {
        // Checked when the member let it be read; put right again here, so
        // one an older record kept that no task may name now (a whole home,
        // a folder that holds keys or Pill's state) is never read.
        for grant in row.node_paths.iter().filter(|grant| &grant.node == node) {
            let Some(path) = pill_proto::task_paths_ok(std::slice::from_ref(&grant.path)).ok().and_then(|mut ok| ok.pop()) else { continue };
            if !within.contains(&path) {
                within.push(path);
            }
        }
    }
    // Its own owed claims alone, by the `claim_thread` index.
    for item in store.owed_items_claimed_by(thread)? {
        for path in &pill_proto::task_paths_kept(&item.paths) {
            if !within.contains(path) {
                within.push(path.clone());
            }
        }
    }
    if let Some(project) = &row.project {
        if let Some(project) = store.find::<Project>(project.as_str())? {
            // One bound to another machine is not read on this one; on no
            // node named, each folder is.
            for path in &pill_proto::sent_folder_paths_on_node(&project.settings.sent.folders, node) {
                if !within.contains(path) {
                    within.push(path.clone());
                }
            }
        }
    }
    Ok(within)
}

/// The one confinement tier among `features`
/// ([`pill_proto::integrations_exec::INTEGRATION_EGRESS_TIER_FEATURES`]):
/// none when a node says none, or more than one (never taken on trust).
fn confinement_tier(says: impl Fn(&str) -> bool) -> Option<&'static str> {
    let said: Vec<&'static str> = pill_proto::integrations_exec::INTEGRATION_EGRESS_TIER_FEATURES.iter().filter(|(feature, _)| says(feature)).map(|(_, tier)| *tier).collect();
    match said.as_slice() {
        [one] => Some(one),
        _ => None,
    }
}

/// The tier a node that `says` its features holds a call from elsewhere in
/// ([`confinement_tier`]): taken beside egress confinement, or in a Windows
/// container, alone.
pub(crate) fn held_tier(says: impl Fn(&str) -> bool) -> Option<&'static str> {
    let held = pill_proto::integrations_exec::CallsHeld::said(&says);
    if held.egress || held.container { confinement_tier(says) } else { None }
}

/// Whether a node that `says` its features lets a call from elsewhere out to
/// the local sockets its manifest declares: said beside egress confinement in
/// macOS's Seatbelt alone. The one rule for a call and for a trigger.
pub(crate) fn lets_out_to_unix_sockets(says: impl Fn(&str) -> bool) -> bool {
    pill_proto::integrations_exec::CallsHeld::said(&says).egress && held_tier(&says) == Some("seatbelt") && says(pill_proto::integrations_exec::INTEGRATION_UNIX_SOCKETS_FEATURE)
}

/// A profile where it is kept: the node, its integration and its slug.
pub(crate) type ProfileOnNode = (NodeId, String, String);

/// A wipe's turn ([`Files::wipe_turn`]), over once dropped.
pub(crate) struct WipeTurn<F: std::ops::Deref<Target = Files>> {
    files: F,
    key: ProfileOnNode,
    /// Dropped after `key` is let go of, which wakes whatever waits for it.
    _over: tokio::sync::watch::Sender<()>,
}

/// One that outlives the call it was taken in: a removal's, held from before
/// the record is told until its machine has answered.
pub(crate) type OwnedWipeTurn = WipeTurn<Arc<Files>>;

impl<F: std::ops::Deref<Target = Files>> Drop for WipeTurn<F> {
    fn drop(&mut self) {
        self.files.wiping().remove(&self.key);
        // Clean, or never removed after all: an MCP server left out of what
        // the node may start meanwhile is among it again.
        if self.files.unwiped_since(&self.key).is_none() {
            if let Some(way) = self.files.way.get().and_then(std::sync::Weak::upgrade) {
                if let Some(mcp) = way.mcp.get() {
                    mcp.refresh_soon();
                }
            }
        }
    }
}

/// Why an integration call did not run ([`Files::integration_checked`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum IntegrationCallError {
    /// Sent, and its machine went away or did not answer: nothing the call
    /// itself did, but it may have run.
    Transport(String),
    /// It never ran. The hub never sent it: what it was planned for is gone,
    /// or what a removed profile left there could not be wiped first
    /// (`transport`: for that wipe's machine was away, went away or did not
    /// answer), or its machine was away, or its connection ended as it was
    /// queued (`transport`), or that machine may not be sent it
    /// ([`Files::integration_gates`]). Or its machine, stopping or restarting,
    /// refused it before anything of it ran (`transport`).
    NotSent { why: String, transport: bool },
    /// Anything else: a wipe refused, an unexpected answer.
    Other(String),
}

impl IntegrationCallError {
    /// Why, in words.
    pub(crate) fn into_message(self) -> String {
        match self {
            Self::Transport(why) | Self::NotSent { why, .. } | Self::Other(why) => why,
        }
    }

    /// Whether its machine was away, gone or silent: before the call was sent
    /// ([`IntegrationCallError::not_sent`]) or after.
    pub(crate) fn is_transport(&self) -> bool {
        matches!(self, Self::Transport(_) | Self::NotSent { transport: true, .. })
    }

    /// Whether it is known never to have run (never sent, or refused by a
    /// machine that was stopping): it may be tried again.
    pub(crate) fn not_sent(&self) -> bool {
        matches!(self, Self::NotSent { .. })
    }

    /// What failed before a call was sent, as that call's own error.
    fn before_sent(self) -> Self {
        Self::NotSent { transport: self.is_transport(), why: self.into_message() }
    }
}

/// An order its caller did not say `what` of, never sent: a fault of the hub's
/// own, and safer refused than sent on another profile's sign-in.
fn unsaid(what: &str) -> IntegrationCallError {
    eprintln!("pill-hub: an integration order was refused: its caller did not say {what}");
    IntegrationCallError::NotSent { why: format!("Pill did not say {what}, so it was not sent: report this"), transport: false }
}

/// Why an order for `of` was not sent where the record could not say whether
/// each is there still: a profile named only where one of them is one.
fn unread(of: &[(ProfileOnNode, Planned)], err: &str) -> String {
    let what = if of.iter().any(|(_, planned)| matches!(planned, Planned::Profile(_))) {
        "that profile was removed"
    } else if of.iter().any(|(_, planned)| matches!(planned, Planned::Connection(_) | Planned::Elsewhere(_))) {
        "that integration is still connected"
    } else {
        "that may still be set up there"
    };
    format!("whether {what} could not be read: {err}")
}

/// Tests only: where an order let go ([`Files::may_go`]) stops, not queued yet
/// ([`Outbox::pause_at`]).
#[cfg(test)]
pub(crate) const LET_GO: &str = "integration-let-go";

/// Tests only: where an order whose machine was found there stops, that
/// machine's gates ([`Files::integration_gates`]) not read yet.
#[cfg(test)]
const GATES_READ: &str = "integration-gates-read";

/// Whether a node that holds a call from elsewhere in a Windows AppContainer
/// may be sent `op`, or, truthfully, why not (`#54761` n2): one run to its
/// end alone, and only one that reaches no network until an administrator
/// has made its setup. Any other node, and a machine's own run, is not its
/// to refuse ([`integration_gate`]).
fn container_gate(op: &pill_proto::integrations_exec::IntegrationOp, held: pill_proto::integrations_exec::CallsHeld, machine: &str) -> Result<(), String> {
    use pill_proto::integrations_exec::NotHeld;
    if !held.container || !op.needs_sandbox_feature() {
        return Ok(());
    }
    match held.refuses(op.reaches_network(), op.runs_once()) {
        None => Ok(()),
        Some(NotHeld::RunsOnce) => Err(format!("{machine} runs Windows, where a call from another machine or a sandbox runs once, to its end: a server or a live sign-in cannot be held there. Use this integration from a thread on {machine} itself")),
        Some(_) => Err(format!(
            "{machine} runs Windows without the one-time administrator setup that a call from another machine or a sandbox needs to reach the network: run `pill-node setup-windows-confinement` there as an administrator, with Pill up to date, then retry, or use this integration from a thread on {machine} itself"
        )),
    }
}

/// Whether a node that said `profiles_v2`, `sandbox` and `egress` may be
/// sent `op`, or, truthfully, why not: a node from before what the op
/// carries is told to update; one that is new enough but whose system
/// cannot hold a call from elsewhere in its sandbox (a Windows build with no
/// verified AppContainer, a Linux kernel without Landlock or one that can confine its files but not its
/// network) is told so, never to update, and still runs its own machine's
/// calls. A call from elsewhere needs both `sandbox` and `egress`
/// ([`pill_proto::integrations_exec::INTEGRATION_EGRESS_CONFINEMENT_FEATURE`]):
/// a node that says the sandbox alone runs a pill.dev from before its
/// network was held, and is told to update, never sent the call
/// unconfined. A call from elsewhere that names helper programs
/// (`runtime.exec_helpers`) needs `exec_helpers` too
/// ([`pill_proto::integrations_exec::INTEGRATION_EXEC_HELPERS_FEATURE`]):
/// a node from before it would refuse the helper, so it is told to update.
pub fn integration_gate(op: &pill_proto::integrations_exec::IntegrationOp, profiles_v2: bool, sandbox: bool, egress: bool, exec_helpers: bool, machine: &str) -> Result<(), String> {
    let needs_v2 = op.needs_profiles_v2_feature();
    let needs_sandbox = op.needs_sandbox_feature();
    if (needs_v2 || needs_sandbox) && !profiles_v2 && !sandbox {
        return Err(format!("{machine} runs a pill.dev from before integrations' profiles and sandbox: update this machine's pill.dev, then retry"));
    }
    if needs_v2 && !profiles_v2 {
        return Err(format!("{machine} runs a pill.dev from before integrations' profiles and installs: update this machine's pill.dev, then retry"));
    }
    if needs_sandbox && !sandbox {
        return Err(format!("{machine}'s system cannot hold a call from another machine or a sandbox in its own sandbox: use this integration from a thread on {machine} itself"));
    }
    if needs_sandbox && !egress {
        return Err(format!("{machine} runs a pill.dev from before integrations' network egress confinement: update this machine's pill.dev, then retry"));
    }
    if op.needs_exec_helpers_feature() && !exec_helpers {
        return Err(format!("{machine} runs a pill.dev from before integrations' helper programs: update this machine's pill.dev, then retry"));
    }
    Ok(())
}

/// Whether a node that said `cidrs` may be sent `op`, or why not: a call from
/// elsewhere that names address ranges (`permissions.network_cidrs`) goes only
/// to one that says
/// [`pill_proto::integrations_exec::INTEGRATION_EGRESS_CIDRS_FEATURE`]; one
/// from before is told to update. Asked once [`integration_gate`] has passed,
/// so of a node that holds a call's network.
pub fn egress_cidrs_gate(op: &pill_proto::integrations_exec::IntegrationOp, cidrs: bool, machine: &str) -> Result<(), String> {
    if op.needs_egress_cidrs_feature() && !cidrs {
        return Err(format!("{machine} runs a pill.dev from before integrations could reach a service by its addresses: update this machine's pill.dev, then retry"));
    }
    Ok(())
}

/// Whether a node that said `egress_ports`
/// ([`pill_proto::integrations_exec::INTEGRATION_EGRESS_PORTS_FEATURE`]) may
/// be sent `op`'s declared ports (`runtime.egress_ports`), once
/// [`integration_gate`] lets it have the call: none, and there is nothing to
/// ask. One no call may name (a profile's own mail server on port 25) is
/// refused as it is, never as an update; a node from before would refuse
/// every connection to them, so it is told to update.
fn egress_ports_gate(op: &pill_proto::integrations_exec::IntegrationOp, egress_ports: bool, machine: &str) -> Result<(), String> {
    let Some(run) = op.run().filter(|run| run.needs_egress_ports_feature()) else { return Ok(()) };
    pill_proto::integrations_exec::egress_ports_check(&run.egress_ports).map_err(|why| format!("{}: {why}. Use another port in its profile, or use it from a thread on {machine} itself", run.integration_id))?;
    if !egress_ports {
        return Err(format!("{machine} runs a pill.dev from before integrations' declared network ports: update this machine's pill.dev, then retry"));
    }
    Ok(())
}

/// Whether a node that said `unix_sockets`
/// ([`pill_proto::integrations_exec::INTEGRATION_UNIX_SOCKETS_FEATURE`]) may
/// be sent `op`'s declared local sockets (`permissions.unix_sockets`), once
/// [`integration_gate`] lets it have the call: none, and there is nothing to
/// ask. A Mac from before (`tier`: Seatbelt) is told to update; any other
/// system's sandbox cannot name one socket, so it is told that, never to
/// update. A call given files is held in its own machine's sandbox too, so
/// the way out it is told is one given none.
pub fn unix_sockets_gate(op: &pill_proto::integrations_exec::IntegrationOp, unix_sockets: bool, tier: Option<&str>, machine: &str) -> Result<(), String> {
    let Some(run) = op.run().filter(|run| run.needs_unix_sockets_feature()) else { return Ok(()) };
    pill_proto::integrations_exec::unix_sockets_check(&run.allowed_unix_sockets).map_err(|why| format!("{}: {why}", run.integration_id))?;
    if unix_sockets {
        return Ok(());
    }
    if tier == Some("seatbelt") {
        return Err(format!("{machine} runs a pill.dev from before integrations' local Unix sockets: update this machine's pill.dev, then retry"));
    }
    Err(format!("{machine}'s sandbox cannot allowlist local Unix sockets for a call held in it: use this integration from a thread on {machine} itself, without `input_files`"))
}

#[cfg(test)]
mod host_ask_tests {
    use super::*;

    /// What the member is asked says which file it is, however its path is
    /// padded, and hides nothing in it.
    #[test]
    fn a_path_is_asked_about_as_what_it_is() {
        assert_eq!(said_path("/repo/.env"), "/repo/.env");
        assert_eq!(said_path(&format!("/repo/{}.env", "./".repeat(500))), "/repo/.env");
        assert_eq!(said_path("/repo//src/./.env"), "/repo/src/.env");
        let deep = said_path(&format!("/repo/{}.env", "notes/".repeat(200)));
        assert!(deep.starts_with("/repo/notes/") && deep.ends_with("/.env") && deep.chars().count() <= HOST_ASK_PATH, "{deep}");
        let long = said_path(&format!("/repo/{}.env.production", "a".repeat(400)));
        assert!(long.ends_with(".env.production") && long.chars().count() <= HOST_ASK_PATH, "{long}");
        for hidden in ['\u{202E}', '\u{200B}', '\u{2066}', '\u{FEFF}', '\n'] {
            let said = said_path(&format!("/repo/{hidden}vne."));
            assert!(!said.contains(hidden) && said.contains(&format!("U+{:04X}", hidden as u32)), "{said}");
        }
        let title = HostOp::Read.words(&[&format!("/repo/{}.env", "x/".repeat(2_000))], "Studio");
        assert!(title.contains(".env on Studio"), "{title}");
        let grep = HostOp::Grep.words(&["/repo", "tok\u{202E}en"], "Studio");
        assert!(!grep.contains('\u{202E}'), "{grep}");
    }

    /// A path a query named in the folder of a thread the caller does not
    /// see reads as not there, by its shape alone: whatever it reaches in
    /// that folder, and however the thread's id is written.
    #[test]
    fn a_path_in_an_unseen_threads_folder_is_not_there_however_it_is_named() {
        let (seen, unseen) = ("thr_01JD0000000000000000000001", "thr_01JD0000000000000000000002");
        let sees = HashSet::from([seen.to_owned()]);
        for inside in ["", "/out", "/.git/hooks", "/.pill-overlays/x", "/.g\u{200B}it/hooks"] {
            for state in ["~/.pill/node/threads", "~/.p\u{200B}ill/node/threads", "~/.p\u{200E}ill/node/threads"] {
                for (thread, there) in [(seen.to_owned(), true), (seen.to_uppercase(), true), (unseen.to_owned(), false), (unseen.to_uppercase(), false), (unseen.to_lowercase(), false)] {
                    let path = format!("{state}/{thread}{inside}");
                    let mut found = pill_proto::wire::FilesFound { path_jump: Some(pill_proto::PathJump { path: path.clone(), status: pill_proto::JumpStatus::Found, ..Default::default() }), ..Default::default() };
                    assert_eq!(threads_named(&found), [if there { seen } else { unseen }], "{path:?}");
                    held_hits(Some(&sees), &mut found);
                    assert_eq!(found.path_jump.unwrap().status == pill_proto::JumpStatus::Found, there, "{path:?}");
                }
            }
        }
    }

    /// A project's `.env` a query named, as a key, reads as not there.
    #[test]
    fn an_env_a_query_named_is_not_there() {
        for (path, there) in [("/repo/.env", false), ("/repo/server.pem", false), ("/repo/main.rs", true)] {
            let mut found = pill_proto::wire::FilesFound { path_jump: Some(pill_proto::PathJump { path: path.into(), status: pill_proto::JumpStatus::Found, ..Default::default() }), ..Default::default() };
            keys_unfound(&mut found);
            assert_eq!(found.path_jump.unwrap().status == pill_proto::JumpStatus::Found, there, "{path}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pill_proto::command::*;
    use pill_proto::{ClosesOn, Command, Envelope, Millis, Output};
    use pill_record::RecordStore;

    /// What the record could not say is told of what the order was for: a
    /// profile only where there was one.
    #[test]
    fn what_could_not_be_read_names_a_profile_only_where_there_was_one() {
        let on = |planned: Planned| ((pill_proto::IdGen::new().id(1), "github".to_owned(), "default".to_owned()), planned);
        let (profile, connection) = (Planned::Profile("ipf_01ARZ3NDEKTSV4RRFFQ69G5FA1".parse().unwrap()), Planned::Connection("icn_01ARZ3NDEKTSV4RRFFQ69G5FA1".parse().unwrap()));
        let elsewhere = Planned::Elsewhere("icn_01ARZ3NDEKTSV4RRFFQ69G5FA1".parse().unwrap());
        let removed = "whether that profile was removed could not be read: disk full";
        let connected = "whether that integration is still connected could not be read: disk full";
        for (of, said) in [
            (vec![profile.clone()], removed),
            (vec![connection.clone(), profile], removed),
            (vec![connection], connected),
            (vec![elsewhere], connected),
            (vec![Planned::Unconnected], "whether that may still be set up there could not be read: disk full"),
        ] {
            let of: Vec<_> = of.into_iter().map(on).collect();
            assert_eq!(unread(&of, "disk full"), said);
        }
    }

    /// A fill is sent on the connection whose own node takes it, or not at
    /// all: whatever the machine's node before it did. Never sent, it says
    /// so; sent and not answered, it is never taken for one that was not.
    #[tokio::test(start_paused = true)]
    async fn a_fill_goes_only_to_the_node_that_takes_it_and_says_if_it_was_sent() {
        use pill_proto::vault::{CardField, LoginField, VAULT_CARD_FILL_FEATURE as CARD, VAULT_FILL_FRAME_HOST_FEATURE as FRAMED, VAULT_LOGIN_ANYWHERE_FEATURE as ANYWHERE, VAULT_LOGIN_FILL_FEATURE as LOGIN};
        use pill_proto::wire::{VaultCardFill, VaultCardFilled, VaultLoginFill};
        let dir = std::env::temp_dir().join(format!("pill-files-fills-{}", crate::keys::random_hex(8).unwrap()));
        std::fs::create_dir_all(&dir).unwrap();
        let keys = Arc::new(Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap());
        let node: NodeId = pill_proto::IdGen::new().id(1);
        let outbox = Outbox::default();
        let files = Files::new(outbox.clone(), keys);
        let card = |frame: Option<&str>| {
            let order = VaultCardFill { id: String::new(), card: "CARD".into(), field: CardField::CardCvv, value: "987".into(), thread: None, target: Some("T1".into()), selector: None, frame_host: frame.map(str::to_owned) };
            let (files, node) = (files.clone(), node.clone());
            async move { files.vault_card_fill(&node, order).await }
        };
        let login = |frame: Option<&str>| {
            let order = VaultLoginFill { id: String::new(), login: "LOGIN".into(), field: LoginField::Password, value: "pw".into(), origins: vec!["https://example.com".into()], allow_domains: Vec::new(), thread: None, target: Some("T1".into()), selector: None, frame_host: frame.map(str::to_owned), cua: None };
            let (files, node) = (files.clone(), node.clone());
            async move { files.vault_login_fill(&node, order).await }
        };
        let unpinned = |cua: bool| {
            let order = VaultLoginFill { id: String::new(), login: "LOGIN".into(), field: LoginField::Password, value: "pw".into(), origins: Vec::new(), allow_domains: Vec::new(), thread: None, target: (!cua).then(|| "T1".into()), selector: None, frame_host: None, cua: cua.then(Default::default) };
            let (files, node) = (files.clone(), node.clone());
            async move { files.vault_login_fill(&node, order).await.map(drop).unwrap_err() }
        };
        let not_sent = |why| Err(FillUnanswered::NotSent(why));
        assert_eq!((card(None).await, login(None).await.map(drop)), (not_sent(NotSent::Away), Err(FillUnanswered::NotSent(NotSent::Away))));

        // Each connection's own node, whatever the one before it said.
        let frame = Some("js.chargebee.com");
        let unanswered = FillUnanswered::NoAnswer(MACHINE_DID_NOT_ANSWER);
        let says: [(&[&str], [FillUnanswered; 4]); 4] = [
            (&[CARD, LOGIN, FRAMED], [unanswered; 4]),
            (&[CARD, LOGIN], [unanswered, FillUnanswered::NotSent(NotSent::CannotNameFrame), unanswered, FillUnanswered::NotSent(NotSent::CannotNameFrame)]),
            (&[CARD, FRAMED], [unanswered, unanswered, FillUnanswered::NotSent(NotSent::CannotFill), FillUnanswered::NotSent(NotSent::CannotFill)]),
            (&[], [FillUnanswered::NotSent(NotSent::CannotFill); 4]),
        ];
        for (conn, (features, ended)) in (1..).zip(says) {
            let (line, mut sent) = outbox.line();
            outbox.put(&node, conn, line.speaking(Speaks::of(features)));
            let told = [card(None).await.unwrap_err(), card(frame).await.unwrap_err(), login(None).await.map(drop).unwrap_err(), login(frame).await.map(drop).unwrap_err()];
            assert_eq!(told, ended, "{features:?}");
            let queued = std::iter::from_fn(|| sent.try_recv().ok()).filter(|out| matches!(out, crate::outbox::Out::Frame(_))).count();
            assert_eq!(queued, ended.iter().filter(|ended| **ended == unanswered).count(), "{features:?}: only what it takes");
            assert!(files.waiting().is_empty(), "none is waited for any more");
        }
        // One kept to no site, or for computer use, never goes to a node from
        // before, which knows of neither.
        for (conn, (features, ended)) in (5..).zip([(&[LOGIN][..], FillUnanswered::NotSent(NotSent::CannotFill)), (&[ANYWHERE][..], FillUnanswered::NotSent(NotSent::CannotFill)), (&[LOGIN, ANYWHERE][..], unanswered)]) {
            let (line, _sent) = outbox.line();
            outbox.put(&node, conn, line.speaking(Speaks::of(features)));
            assert_eq!([unpinned(false).await, unpinned(true).await], [ended; 2], "{features:?}");
        }

        // Answered, it is as the machine says.
        let (line, mut sent) = outbox.line();
        outbox.put(&node, 9, line.speaking(Speaks::of(&[CARD])));
        let answered = async {
            let Some(crate::outbox::Out::Frame(text)) = sent.recv().await else { panic!("sent") };
            let HubFrame::VaultCardFill(order) = serde_json::from_str(&text).unwrap() else { panic!("a fill") };
            let waiter = files.waiting().remove(&(node.clone(), order.id.clone())).expect("waited for");
            waiter.to.send(NodeFrame::VaultCardFilled(VaultCardFilled { id: order.id.clone(), ok: true, error: None })).unwrap();
        };
        let (filled, ()) = tokio::join!(card(None), answered);
        assert!(filled.unwrap().ok);
        // Its wait let go of with no answer, once sent: it may have filled it.
        let let_go = async {
            let Some(crate::outbox::Out::Frame(_)) = sent.recv().await else { panic!("sent") };
            files.waiting().clear();
        };
        let (ended, ()) = tokio::join!(card(None), let_go);
        assert_eq!(ended, Err(FillUnanswered::NoAnswer(MACHINE_WENT_AWAY)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What a machine's owner is asked for a View's read says the names in it
    /// plainly and short, whoever chose them: none hides, reorders or pushes
    /// out what is asked, and an empty one leaves no words hanging.
    #[test]
    fn a_views_ask_says_its_names_plainly() {
        let asks = "read /srv/web/.env on Studio";
        assert_eq!(view_ask_title("Board", None, asks), format!("The View \"Board\": {asks}"));
        assert_eq!(view_ask_title(" Board ", Some(" Bea "), asks), format!("The View \"Board\", open for Bea: {asks}"));
        for blank in ["", "  ", "\n\t"] {
            assert_eq!(view_ask_title(blank, Some(blank), asks), format!("A View: {asks}"), "{blank:?}");
        }
        let odd = view_ask_title("Bo\u{202E}ard", Some("Bea\n\nApproved\u{200B}"), asks);
        assert!(!odd.chars().any(pill_record::odd_char) && odd.contains("U+202E") && odd.ends_with(asks), "{odd}");
        let long = view_ask_title(&"b".repeat(5_000), Some(&"e".repeat(5_000)), asks);
        assert!(long.chars().count() < 2 * HOST_ASK_NAME + asks.len() + 40 && long.ends_with(asks), "{long}");
    }

    /// A thread's failed read falls back to the picture its reply named,
    /// kept, only when its machine or sandbox is away or the file is gone,
    /// however that was said: an error, or a piece one connected machine
    /// answered with its error. Never a read refused for where the file is
    /// or who asks.
    #[test]
    fn a_failed_read_falls_back_to_a_kept_picture_only_when_away_or_gone() {
        for gone in [
            SANDBOX_AWAY.to_owned(),
            MACHINE_WENT_AWAY.to_owned(),
            MACHINE_DID_NOT_ANSWER.to_owned(),
            NO_MACHINE_CONNECTED.to_owned(),
            away("the studio"),
            "/work/brand/shot.png: No such file or directory (os error 2)".to_owned(),
            "ENOENT: shot.png".to_owned(),
            "the file was not found".to_owned(),
            "shot.png does not exist".to_owned(),
            "shot.png is on none of the connected machines (a: gone)".to_owned(),
            "the node is offline".to_owned(),
            "the read timed out".to_owned(),
        ] {
            assert!(fallback_eligible_error(&gone), "{gone}");
        }
        for refused in [
            "/etc/shadow is outside the thread's folder",
            "Permission denied (os error 13)",
            "reading that file is not allowed here",
            "access denied: not found in the allow list",
            "the file is 20 MB, over the 16 MB it may be",
        ] {
            assert!(!fallback_eligible_error(refused), "{refused}");
        }
    }

    #[test]
    fn a_tasks_paths_are_what_its_project_and_its_thread_may_read() {
        let mut store = SqliteStore::in_memory().unwrap();
        let now: Millis = 1_800_000_000_000;
        let member = store.init("A workspace", "The owner", now).unwrap();
        let me = Actor::Member { member };
        let mut n = 0;
        let mut send = |store: &mut SqliteStore, command: Command| {
            n += 1;
            store.apply(&Envelope::new(format!("c{n}"), me.clone(), command), now).unwrap()
        };
        let made = |output: &Output| match output {
            Output::Created { row } => row.id.clone(),
            other => panic!("{other:?}"),
        };
        let project: ProjectId = made(&send(&mut store, Command::ProjectCreate(ProjectCreate { id: None, name: "Film".into(), icon: None, description: None, metadata: None, setup_thread: None, rank: None, hive: None, workhorse: None })).output).parse().unwrap();
        // Nothing sent, nothing named: nothing to read.
        assert!(project_folders(&store, Some(&project)).unwrap().is_empty());
        let thread: ThreadId = made(
            &send(
                &mut store,
                Command::ThreadCreate(ThreadCreate {
                    id: None,
                    project: Some(project.clone()),
                    title: "Cut the trailer".into(),
                    ask: None,
                    role: None,
                    model: None,
                    harness: None,
                    place: None,
                    origin: None,
                    parent: None,
                    outcomes: Vec::new(),
                    short_desc: None,
                    focus_paths: Vec::new(),
                    target: None,
                    anywhere: false,
                    paths: vec!["~/footage/trailer/".into()],
                    folder: None,
                    effort: None,
                    claim_item: None,
                    worktree: None,
                    claim_lease_ms: None,
                    expected_holder_role: None,
                    sandbox_image: None,
                    first_message: None,
                    speed: None,
                    source: None,
                    handoff: None,
                    handoff_post: None,
                }),
            )
            .output,
        )
        .parse()
        .unwrap();
        // The task's path, with no folder sent with the project's work.
        assert_eq!(project_folders(&store, Some(&project)).unwrap(), vec!["~/footage/trailer"]);
        assert_eq!(thread_folders(&store, &thread, None).unwrap(), vec!["~/footage/trailer"]);
        // An item Hive files names more: the project may read them, and the
        // thread once it claims the item.
        let filed = send(
            &mut store,
            Command::ItemFile(ItemFile {
                retention_sources: Default::default(),
                target: None,
                id: None,
                project: Some(project.clone()),
                outcome: None,
                thread: None,
                title: "Grade the trailer".into(),
                body: String::new(),
                rank: None,
                holder: None,
                closes_on: ClosesOn::Manual,
                waits_on: Vec::new(),
                gate: Vec::new(),
                things: Vec::new(),
                source: None,
                claim: None,
                max_runs: None,
                place: None,
                paths: vec!["/srv/luts".into()],
                repo: None,
                auto_dispatch: None,
                lanes: Vec::new(),
                touches: Vec::new(),
            }),
        );
        let item = match filed.output {
            Output::Filed { item, .. } => item,
            other => panic!("{other:?}"),
        };
        assert!(project_folders(&store, Some(&project)).unwrap().contains(&"/srv/luts".to_owned()));
        assert!(!thread_folders(&store, &thread, None).unwrap().contains(&"/srv/luts".to_owned()));
        send(&mut store, Command::ItemClaim(ItemClaim { item, thread: Some(thread.clone()), lease: 60_000 }));
        let mine = thread_folders(&store, &thread, None).unwrap();
        assert!(mine.contains(&"/srv/luts".to_owned()) && mine.contains(&"~/footage/trailer".to_owned()), "{mine:?}");
        // What the project sends is read too.
        send(&mut store, Command::ProjectSetSent(serde_json::from_value(json!({ "project": project, "sent": { "folders": ["~/work/film"] } })).unwrap()));
        assert!(thread_folders(&store, &thread, None).unwrap().contains(&"~/work/film".to_owned()));
        // The member lets the thread read one more path.
        send(&mut store, Command::ThreadAllowPaths(pill_proto::ThreadAllowPaths { thread: Some(thread.clone()), paths: vec!["/mnt/archive".into()], node: None, why: None }));
        assert!(thread_folders(&store, &thread, None).unwrap().contains(&"/mnt/archive".to_owned()));
        // Let read on one node, a path is read there alone.
        let mut ids = pill_proto::IdGen::new();
        let (a, b): (NodeId, NodeId) = (ids.id(1), ids.id(2));
        for (node, name) in [(&a, "a"), (&b, "b")] {
            send(&mut store, Command::NodePair(NodePair { id: Some(node.clone()), name: name.into(), public_key: crate::keys::digest(name) }));
        }
        send(&mut store, Command::ThreadAllowPaths(pill_proto::ThreadAllowPaths { thread: Some(thread.clone()), paths: vec!["/mnt/stills".into()], node: Some(a.clone()), why: None }));
        assert!(thread_folders(&store, &thread, Some(&a)).unwrap().contains(&"/mnt/stills".to_owned()));
        assert!(!thread_folders(&store, &thread, Some(&b)).unwrap().contains(&"/mnt/stills".to_owned()));
        assert!(!thread_folders(&store, &thread, None).unwrap().contains(&"/mnt/stills".to_owned()));
    }

    /// A thread's own folder in Pill's state, passed on to a thread it
    /// starts, is that thread's to read, and its threads' in turn; never a
    /// thread's outside its line, nor the project's as a whole.
    #[test]
    fn a_folder_in_pills_state_a_thread_passes_on_is_read_down_its_line_alone() {
        const SELF: &str = "thr_01JD0000000000000000000001";
        const OTHER: &str = "thr_01JD0000000000000000000002";
        let mut store = SqliteStore::in_memory().unwrap();
        let now: Millis = 1_800_000_000_000;
        let member = store.init("A workspace", "The owner", now).unwrap();
        let mut n = 0;
        let mut send = |store: &mut SqliteStore, actor: Actor, command: Command| {
            n += 1;
            store.apply(&Envelope::new(format!("c{n}"), actor, command), now).unwrap()
        };
        let me = Actor::Member { member };
        let made = |output: &Output| match output {
            Output::Created { row } => row.id.clone(),
            other => panic!("{other:?}"),
        };
        let create = |id: Option<&str>, title: &str, paths: Vec<String>| {
            Command::ThreadCreate(ThreadCreate {
                id: id.map(|id| ThreadId::parse(id).unwrap()),
                project: None,
                title: title.into(),
                ask: None,
                role: None,
                model: None,
                harness: None,
                place: None,
                origin: None,
                parent: None,
                outcomes: Vec::new(),
                short_desc: None,
                focus_paths: Vec::new(),
                target: None,
                anywhere: false,
                paths,
                folder: id.map(|id| format!("~/.pill/node/threads/{id}")),
                effort: None,
                claim_item: None,
                worktree: None,
                claim_lease_ms: None,
                expected_holder_role: None,
                sandbox_image: None,
                first_message: None,
                speed: None,
                source: None,
                handoff: None,
                handoff_post: None,
            })
        };
        let parent: ThreadId = made(&send(&mut store, me.clone(), create(Some(SELF), "Build", vec!["/srv/data".into()])).output).parse().unwrap();
        let stranger: ThreadId = made(&send(&mut store, me.clone(), create(Some(OTHER), "Someone else's", Vec::new())).output).parse().unwrap();
        let repo = format!("~/.pill/node/threads/{SELF}/repo");
        let child: ThreadId = made(&send(&mut store, Actor::Thread { thread: parent.clone() }, create(None, "Helper", vec![repo.clone()])).output).parse().unwrap();
        let grandchild: ThreadId = made(&send(&mut store, Actor::Thread { thread: child.clone() }, create(None, "Helper's helper", Vec::new())).output).parse().unwrap();
        let line = |thread: &ThreadId| workspace_lineage(&store, &store.find::<Thread>(thread.as_str()).unwrap().unwrap()).unwrap();
        assert_eq!(line(&grandchild), vec![grandchild.to_string(), child.to_string(), parent.to_string()]);
        assert_eq!(line(&stranger), vec![stranger.to_string()]);
        // Down its line, it is read.
        for thread in [&child, &grandchild] {
            assert!(thread_folders(&store, thread, None).unwrap().contains(&repo), "{thread}");
        }
        // Never by a thread outside its line, nor as the project's.
        assert!(!thread_folders(&store, &stranger, None).unwrap().contains(&repo));
        assert!(!project_folders(&store, None).unwrap().contains(&repo));
        // Its own folder in Pill's state is no path of its task's: the read
        // adds it only for a path inside it (`agent_read`).
        assert_eq!(thread_folders(&store, &parent, None).unwrap(), vec!["/srv/data".to_owned()]);
    }

    /// A folder an older record kept as sent with a project's work that no
    /// task may name now (`/`, `~`, a keys folder) is read by none of its
    /// threads: what is left is what a task could name.
    #[test]
    fn a_broad_folder_an_older_record_sends_is_read_by_no_thread() {
        let dir = std::env::temp_dir().join(format!("pill-sent-legacy-{}-{}", std::process::id(), line!()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("record.db");
        let mut store = SqliteStore::open(&path).unwrap();
        let now: Millis = 1_800_000_000_000;
        let member = store.init("A workspace", "The owner", now).unwrap();
        let me = Actor::Member { member };
        let mut n = 0;
        let mut send = |store: &mut SqliteStore, command: Command| {
            n += 1;
            store.apply(&Envelope::new(format!("c{n}"), me.clone(), command), now).unwrap()
        };
        let made = |output: &Output| match output {
            Output::Created { row } => row.id.clone(),
            other => panic!("{other:?}"),
        };
        let project: ProjectId = made(&send(&mut store, Command::ProjectCreate(ProjectCreate { id: None, name: "Film".into(), icon: None, description: None, metadata: None, setup_thread: None, rank: None, hive: None, workhorse: None })).output).parse().unwrap();
        let thread: ThreadId = made(
            &send(
                &mut store,
                Command::ThreadCreate(ThreadCreate {
                    id: None,
                    project: Some(project.clone()),
                    title: "Cut the trailer".into(),
                    ask: None,
                    role: None,
                    model: None,
                    harness: None,
                    place: None,
                    origin: None,
                    parent: None,
                    outcomes: Vec::new(),
                    short_desc: None,
                    focus_paths: Vec::new(),
                    target: None,
                    anywhere: false,
                    paths: vec!["/srv/footage".into()],
                    folder: None,
                    effort: None,
                    claim_item: None,
                    worktree: None,
                    claim_lease_ms: None,
                    expected_holder_role: None,
                    sandbox_image: None,
                    first_message: None,
                    speed: None,
                    source: None,
                    handoff: None,
                    handoff_post: None,
                }),
            )
            .output,
        )
        .parse()
        .unwrap();
        // As an older record wrote it, before sent folders were checked.
        let raw = rusqlite::Connection::open(&path).unwrap();
        let text: String = raw.query_row("SELECT body FROM r_project WHERE id = ?", [project.as_str()], |row| row.get(0)).unwrap();
        let mut value: serde_json::Value = serde_json::from_str(&text).unwrap();
        // And two bound to a machine each (RF-2): read only on their own.
        let node: NodeId = pill_proto::IdGen::new().id(1);
        let other: NodeId = pill_proto::IdGen::new().id(2);
        value["settings"]["sent"]["folders"] = json!(["/", "~", "~/.ssh", "/Users/ana", "~/work/film", { "path": "/srv/here", "node": node }, { "path": "/srv/elsewhere", "node": other }]);
        raw.execute("UPDATE r_project SET body = ? WHERE id = ?", [value.to_string(), project.to_string()]).unwrap();
        // And paths it was let read on one node, kept the same way.
        let text: String = raw.query_row("SELECT body FROM r_thread WHERE id = ?", [thread.as_str()], |row| row.get(0)).unwrap();
        let mut value: serde_json::Value = serde_json::from_str(&text).unwrap();
        value["node_paths"] = json!([
            { "node": node, "path": "~/.ssh" },
            { "node": node, "path": "~" },
            { "node": node, "path": "~/.pill/node/threads/thr_01JD0000000000000000000001" },
            { "node": node, "path": "/mnt/stills" },
        ]);
        raw.execute("UPDATE r_thread SET body = ? WHERE id = ?", [value.to_string(), thread.to_string()]).unwrap();
        drop(raw);
        let on_node = thread_folders(&store, &thread, Some(&node)).unwrap();
        assert!(on_node.contains(&"/mnt/stills".to_owned()), "{on_node:?}");
        assert!(on_node.contains(&"/srv/here".to_owned()) && on_node.contains(&"~/work/film".to_owned()), "{on_node:?}");
        assert!(!on_node.contains(&"/srv/elsewhere".to_owned()), "bound to another machine: {on_node:?}");
        let on_other = thread_folders(&store, &thread, Some(&other)).unwrap();
        assert!(on_other.contains(&"/srv/elsewhere".to_owned()) && !on_other.contains(&"/srv/here".to_owned()), "{on_other:?}");
        for never in ["~/.ssh", "~", "~/.pill/node/threads/thr_01JD0000000000000000000001"] {
            assert!(!on_node.iter().any(|p| p == never), "{never} in {on_node:?}");
        }
        let held = store.find::<Project>(project.as_str()).unwrap().unwrap();
        assert_eq!(held.settings.sent.folders.len(), 7, "the row reads as it was written");
        for within in [thread_folders(&store, &thread, None).unwrap(), project_folders(&store, Some(&project)).unwrap(), project_folders(&store, None).unwrap()] {
            for broad in ["/", "~", "~/.ssh", "/Users/ana"] {
                assert!(!within.iter().any(|p| p == broad), "{broad} in {within:?}");
            }
            assert!(within.contains(&"~/work/film".to_owned()), "{within:?}");
        }
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod route_tests {
    use super::{machines_only, member_route, sandbox_route, ManagedMark, Route};
    use crate::keys::Paired;
    use pill_proto::{NodeId, Place};
    use std::collections::HashMap;

    fn paired(id: &NodeId, name: &str, revoked: bool) -> Paired {
        Paired { id: id.clone(), name: name.into(), public_key: String::new(), revoked, paired_at: 0 }
    }

    fn place(name: &str, node: Option<&NodeId>) -> Place {
        let mut place: Place = serde_json::from_value(serde_json::json!({
            "id": "plc_01JD0000000000000000000006", "provider": "", "name": name, "where": "away", "at_once": 1, "when_full": { "then": "next" }, "state": "on",
            "rev": 1, "created_rev": 1,
        }))
        .unwrap();
        place.node = node.cloned();
        place
    }

    /// A member's own read goes to the machine he names, else the one the
    /// thread runs on, else its place's; a machine named that is away is
    /// offline, never read on another; unpinned with several connected, a
    /// thread's file is looked for on all of them and a folder asks which.
    #[test]
    fn a_members_read_goes_to_the_machine_named_then_the_threads_then_its_places() {
        let mut ids = pill_proto::IdGen::new();
        let (a, b, c, gone): (NodeId, NodeId, NodeId, NodeId) = (ids.id(1), ids.id(2), ids.id(3), ids.id(4));
        let all = vec![paired(&a, "studio", false), paired(&b, "laptop", false), paired(&c, "archive", false), paired(&gone, "old", true)];
        let up = vec![a.clone(), b.clone()];
        // Named: there, or offline, or no such machine.
        assert_eq!(member_route(Some(&b), Some(&a), None, true, &all, &up), Ok(Route::One(b.clone())));
        assert_eq!(member_route(Some(&c), None, None, false, &all, &up), Err("archive is offline".into()));
        let stranger: NodeId = ids.id(9);
        // Said without the machine's id.
        assert_eq!(member_route(Some(&stranger), None, None, false, &all, &up), Err("that machine isn't paired any more".into()));
        assert_eq!(member_route(Some(&gone), None, None, false, &all, &up), Err("that machine isn't paired any more".into()));
        // The thread's machine first, ahead of its place's.
        let at_laptop = place("laptop", Some(&b));
        assert_eq!(member_route(None, Some(&a), Some(&at_laptop), true, &all, &up), Ok(Route::One(a.clone())));
        // The thread's machine away: offline, never asked of the others.
        assert_eq!(member_route(None, Some(&c), Some(&at_laptop), true, &all, &up), Err("archive is offline".into()));
        // A machine the thread ran on that is no longer paired: its place's.
        assert_eq!(member_route(None, Some(&gone), Some(&at_laptop), true, &all, &up), Ok(Route::One(b.clone())));
        // The place's: by the node it names, else by its name. A thread's
        // file not there is looked for on the others connected; a folder,
        // or a thread's machine, is held to it.
        assert_eq!(member_route(None, None, Some(&at_laptop), true, &all, &up), Ok(Route::PlaceThenAll(b.clone(), vec![a.clone()])));
        assert_eq!(member_route(None, None, Some(&at_laptop), false, &all, &up), Ok(Route::One(b.clone())));
        assert_eq!(member_route(None, None, Some(&at_laptop), true, &all, std::slice::from_ref(&b)), Ok(Route::One(b.clone())));
        assert_eq!(member_route(None, None, Some(&place("studio", None)), false, &all, &up), Ok(Route::One(a.clone())));
        assert_eq!(member_route(None, None, Some(&place("archive", None)), false, &all, &up), Err("archive is offline".into()));
        // A place no machine answers to, or none: the one connected...
        assert_eq!(member_route(None, None, Some(&place("the cloud", None)), true, &all, std::slice::from_ref(&a)), Ok(Route::One(a.clone())));
        assert_eq!(member_route(None, None, None, false, &all, std::slice::from_ref(&b)), Ok(Route::One(b.clone())));
        // ...else, for a thread's file, every one connected; never "say which place".
        assert_eq!(member_route(None, None, None, true, &all, &up), Ok(Route::AskAll(up.clone())));
        assert_eq!(member_route(None, None, Some(&place("the cloud", None)), true, &all, &up), Ok(Route::AskAll(up.clone())));
        // A folder with several connected and none named: asked to choose.
        let folder = member_route(None, None, None, false, &all, &up).unwrap_err();
        assert!(folder.contains("choose") && !folder.contains("say which place"), "{folder}");
        assert_eq!(member_route(None, None, None, true, &all, &[]), Err("no machine is connected".into()));
        // A thread in a cloud sandbox: its link first, then the owner's
        // machines connected; with none, its link alone.
        let link: NodeId = ids.id(9);
        assert_eq!(sandbox_route(&link, up.clone()), Route::PlaceThenAll(link.clone(), up.clone()));
        assert_eq!(sandbox_route(&link, vec![link.clone()]), Route::One(link.clone()));
        assert_eq!(sandbox_route(&link, Vec::new()), Route::One(link.clone()));
    }

    /// An Agent-Managed server is asked for a member's read only when it
    /// is named by its id or is the thread's own: never among the others,
    /// never as a place's machine by its name.
    #[test]
    fn an_agent_managed_server_is_never_asked_among_the_machines() {
        let id = |n: u8| NodeId::parse(&format!("nod_01JD00000000000000000000{n:02}")).unwrap();
        let paired_node = |n: u8, name: &str| paired(&id(n), name, false);
        let (mac, studio, vps) = (id(1), id(2), id(3));
        let all = vec![paired_node(1, "MacBook"), paired_node(2, "Studio"), paired_node(3, "Studio web")];
        let up = vec![mac.clone(), studio.clone(), vps.clone()];
        let machines = HashMap::from([(mac.clone(), ManagedMark::Machine), (studio.clone(), ManagedMark::Machine)]);
        let mut managed = machines.clone();
        managed.insert(vps.clone(), ManagedMark::AgentManaged(None));
        // One connected that nothing is noted of is kept apart just the same.
        for marks in [&managed, &machines] {
            let (paired, connected) = machines_only(all.clone(), up.clone(), marks, None, None);
            assert_eq!(member_route(None, None, None, true, &paired, &connected), Ok(Route::AskAll(vec![mac.clone(), studio.clone()])), "never asked among the others");
            let named_like = place("Studio web", None);
            let route = member_route(None, None, Some(&named_like), true, &paired, &connected);
            assert_eq!(route, Ok(Route::AskAll(vec![mac.clone(), studio.clone()])), "never a place's machine by its name");
            let (paired, connected) = machines_only(all.clone(), up.clone(), marks, Some(&vps), None);
            assert_eq!(member_route(Some(&vps), None, None, true, &paired, &connected), Ok(Route::One(vps.clone())), "named by its id, it is read");
            let (paired, connected) = machines_only(all.clone(), up.clone(), marks, None, Some(&vps));
            assert_eq!(member_route(None, Some(&vps), None, true, &paired, &connected), Ok(Route::One(vps.clone())), "the thread's own");
        }
        // Away with nothing noted of it: a machine still, said to be offline.
        let (paired, connected) = machines_only(all, vec![mac, studio], &machines, None, None);
        assert_eq!(member_route(None, None, Some(&place("Studio web", None)), false, &paired, &connected), Err("Studio web is offline".into()));
    }

    /// The machine that answered a file's first piece keeps its later ones
    /// for a while, the newest answer winning; at the most, the oldest goes.
    #[test]
    fn a_files_winner_is_kept_for_a_while_and_the_oldest_goes_at_the_most() {
        use super::{Winners, WINNERS_MOST, WINNER_KEPT};
        use std::time::{Duration, Instant};
        let mut ids = pill_proto::IdGen::new();
        let (a, b): (NodeId, NodeId) = (ids.id(1), ids.id(2));
        let thread = pill_proto::ThreadId::parse("thr_01JD0000000000000000000001").unwrap();
        let key = |path: &str| (thread.clone(), path.to_owned());
        let at = Instant::now();
        let mut winners = Winners::default();
        assert_eq!(winners.get(&key("/srv/a"), at), None);
        winners.put(key("/srv/a"), a.clone(), at);
        assert_eq!(winners.get(&key("/srv/a"), at + Duration::from_secs(60)), Some(a.clone()));
        assert_eq!(winners.get(&key("/srv/b"), at), None, "by path");
        // A first piece read again: the newest machine keeps it.
        winners.put(key("/srv/a"), b.clone(), at + Duration::from_secs(1));
        assert_eq!(winners.get(&key("/srv/a"), at + Duration::from_secs(2)), Some(b.clone()));
        assert_eq!(winners.get(&key("/srv/a"), at + Duration::from_secs(1) + WINNER_KEPT), None, "gone once it is old");
        // Full: the oldest goes, never the one put.
        let mut winners = Winners::default();
        for n in 0..WINNERS_MOST {
            winners.put(key(&format!("/f/{n}")), a.clone(), at + Duration::from_millis(n as u64));
        }
        winners.put(key("/f/new"), b.clone(), at + Duration::from_secs(1));
        assert_eq!(winners.by_file.len(), WINNERS_MOST);
        assert_eq!(winners.get(&key("/f/0"), at + Duration::from_secs(1)), None);
        assert_eq!(winners.get(&key("/f/1"), at + Duration::from_secs(1)), Some(a.clone()));
        assert_eq!(winners.get(&key("/f/new"), at + Duration::from_secs(1)), Some(b));
    }
}

#[cfg(test)]
mod waiting_tests {
    use super::{owner_step_input_gate, Files, MACHINE_WENT_AWAY};
    use crate::keys::{Kek, Keys};
    use crate::outbox::Outbox;
    use pill_proto::wire::{HubFrame, ReadFile};
    use pill_proto::NodeId;
    use std::sync::Arc;
    use std::time::Duration;

    /// Review 2 P2-2: two hubs' `Files` (one before a restart, one after,
    /// even made in the same millisecond) never give the same order id,
    /// so an answer a node held across the restart is never taken as the
    /// newer hub's reader run or connection check of the same count.
    #[test]
    fn two_files_never_share_an_order_id() {
        let dir = std::env::temp_dir().join(format!("pill-files-nonce-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let keys = Arc::new(Keys::open_with_key(&dir.join("keys.db"), &dir.join("local.key"), Kek::random().unwrap()).unwrap());
        let (before, after) = (Files::new(Outbox::default(), keys.clone()), Files::new(Outbox::default(), keys));
        assert_ne!(before.nonce, after.nonce);
        let mut seen = std::collections::HashSet::new();
        for files in [&before, &after] {
            for what in ["reader-run", "connection-check"] {
                for _ in 0..50 {
                    let id = files.order_id(what);
                    assert!(id.starts_with(&format!("{what}-{}-", files.nonce)), "{id}");
                    assert!(seen.insert(id.clone()), "{id} given twice");
                }
            }
        }
        assert_eq!(seen.len(), 200);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Review 1/2 follow-up: a reveal's order carries this instance's nonce
    /// like every other `files-*` order, never a bare count a restarted hub
    /// gives again. An answer a node held from before the restart (a bare
    /// `files-1`) satisfies nothing; the reveal's own answer does.
    #[tokio::test]
    async fn a_reveal_order_carries_the_nonce_and_a_stale_answer_satisfies_nothing() {
        use pill_proto::wire::{FileRevealed, NodeFrame};
        let dir = std::env::temp_dir().join(format!("pill-files-reveal-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::clock::ManualClock::at(1_800_000_000_000));
        let path = dir.join("record.db");
        crate::record::init(&path, "A workspace", "Its owner", clock.as_ref()).unwrap();
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let grouping = crate::transcripts::Grouping { every: Duration::from_millis(5), most: 1_000, backlog: 10_000 };
        let transcripts = crate::transcripts::Transcripts::open(&dir.join("transcripts.db"), grouping, Outbox::with_bound(64), tx.clone()).unwrap();
        let record = crate::record::Record::open(&path, transcripts.said().unwrap(), clock, tx, false, pill_proto::DEFAULT_REGISTRY_NUDGE_MS, pill_record::DEFAULT_BOARD_SWEEP_MS).unwrap();
        let keys = Keys::open_with_key(&dir.join("keys.db"), &dir.join("local.key"), Kek::random().unwrap()).unwrap();
        let node: NodeId = pill_proto::IdGen::new().id(1);
        let row: pill_proto::Node = serde_json::from_value(serde_json::json!({ "id": node, "name": "studio", "public_key": "", "rev": pill_proto::Revision::ZERO, "created_rev": pill_proto::Revision::ZERO })).unwrap();
        keys.mirror(&[row], &[]);
        let outbox = Outbox::default();
        let files = Files::new(outbox.clone(), Arc::new(keys));
        let (line, mut sent) = outbox.line();
        files.note_agent_managed(&node, None);
        outbox.put(&node, 1, line);
        files.note_features(&node, &[pill_proto::wire::FILES_REVEAL_FEATURE.to_string()], false);

        let asked = files.agent_read(&record, None, &pill_proto::Actor::Hub, "files.reveal", serde_json::json!({ "node": "studio", "path": "/srv/a.txt" }));
        let answer = async {
            let HubFrame::RevealFile(reveal) = next_order(&mut sent).await else { panic!("not a reveal") };
            assert!(reveal.id.starts_with(&format!("files-{}-", files.nonce)), "{}", reveal.id);
            // What an earlier hub's first order was answered, held across
            // the restart: nobody waits for it.
            files.answered(&node, NodeFrame::FileRevealed(FileRevealed { id: "files-1".into(), path: Some("/elsewhere".into()), error: None }));
            assert_eq!(files.waiting().len(), 1, "the reveal still waits");
            files.answered(&node, NodeFrame::FileRevealed(FileRevealed { id: reveal.id, path: Some("/srv/a.txt".into()), error: None }));
        };
        let (got, ()) = tokio::time::timeout(Duration::from_secs(5), async { tokio::join!(asked, answer) }).await.expect("answered");
        assert_eq!(got.unwrap()["path"], "/srv/a.txt");
        assert!(files.waiting().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A record on disk with the project `Shop` and a thread of its, one of
    /// another project's (`Other`) and one of Home's, and one machine,
    /// `studio`, paired and connected, nothing noted of whose it is.
    async fn two_projects(name: &str) -> TwoProjects {
        use pill_proto::command::{ProjectCreate, ThreadCreate};
        use pill_proto::{Command, Envelope, Output, ProjectId, ThreadId};
        let dir = std::env::temp_dir().join(format!("pill-files-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::clock::ManualClock::at(1_800_000_000_000));
        let path = dir.join("record.db");
        let owner = crate::record::init(&path, "A workspace", "Its owner", clock.as_ref()).unwrap();
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let grouping = crate::transcripts::Grouping { every: Duration::from_millis(5), most: 1_000, backlog: 10_000 };
        let transcripts = crate::transcripts::Transcripts::open(&dir.join("transcripts.db"), grouping, Outbox::with_bound(64), tx.clone()).unwrap();
        let record = crate::record::Record::open(&path, transcripts.said().unwrap(), clock, tx, false, pill_proto::DEFAULT_REGISTRY_NUDGE_MS, pill_record::DEFAULT_BOARD_SWEEP_MS).unwrap();
        let made = |id: String, command: Command| {
            let (record, owner) = (record.clone(), owner.clone());
            async move {
                match record.apply(Envelope::new(id, pill_proto::Actor::Member { member: owner }, command)).await.unwrap().output {
                    Output::Created { row } => row.id,
                    other => panic!("{other:?}"),
                }
            }
        };
        let mut of = Vec::new();
        for name in ["Shop", "Other"] {
            let create: ProjectCreate = serde_json::from_value(serde_json::json!({ "name": name })).unwrap();
            let project: ProjectId = made(format!("project-{name}"), Command::ProjectCreate(create)).await.parse().unwrap();
            let create: ThreadCreate = serde_json::from_value(serde_json::json!({ "title": name, "project": project })).unwrap();
            let thread: ThreadId = made(format!("thread-{name}"), Command::ThreadCreate(create)).await.parse().unwrap();
            of.push((project, pill_proto::Actor::Thread { thread }));
        }
        let create: ThreadCreate = serde_json::from_value(serde_json::json!({ "title": "Home" })).unwrap();
        let home = pill_proto::Actor::Thread { thread: made("thread-home".into(), Command::ThreadCreate(create)).await.parse().unwrap() };
        let (_, other) = of.pop().unwrap();
        let (shop, ours) = of.pop().unwrap();
        let keys = Keys::open_with_key(&dir.join("keys.db"), &dir.join("local.key"), Kek::random().unwrap()).unwrap();
        let node: NodeId = pill_proto::IdGen::new().id(1);
        // In the record too: a thread uses only a machine it holds.
        let pair = pill_proto::command::NodePair { id: Some(node.clone()), name: "studio".into(), public_key: format!("sha256:{}", "1".repeat(64)) };
        made("pair-studio".into(), Command::NodePair(pair)).await;
        let row: pill_proto::Node = serde_json::from_value(serde_json::json!({ "id": node, "name": "studio", "public_key": "", "rev": pill_proto::Revision::ZERO, "created_rev": pill_proto::Revision::ZERO })).unwrap();
        keys.mirror(&[row], &[]);
        let outbox = Outbox::default();
        let files = Files::new(outbox.clone(), Arc::new(keys));
        let (line, sent) = outbox.line();
        outbox.put(&node, 1, line);
        TwoProjects { files, record, _transcripts: transcripts, shop, ours, other, home, node, sent, dir }
    }

    struct TwoProjects {
        files: Arc<Files>,
        record: crate::record::Record,
        _transcripts: crate::transcripts::Transcripts,
        shop: pill_proto::ProjectId,
        ours: pill_proto::Actor,
        other: pill_proto::Actor,
        home: pill_proto::Actor,
        node: NodeId,
        sent: tokio::sync::mpsc::Receiver<crate::outbox::Out>,
        dir: std::path::PathBuf,
    }

    /// A sign-in's `state` is sent only to a machine somebody paired
    /// that says it catches returns and is connected: never one nothing is
    /// noted of, an Agent-Managed server, or a cloud sandbox, whatever it
    /// says.
    #[tokio::test]
    async fn a_sign_ins_return_is_caught_only_on_paired_machines_that_say_so() {
        let w = two_projects("oauth-capture").await;
        let said = [pill_proto::wire::OAUTH_CAPTURE_FEATURE.to_string()];
        w.files.note_features(&w.node, &said, false);
        assert!(!w.files.catches_oauth(&w.node), "nothing noted of whose it is");
        w.files.note_agent_managed(&w.node, Some(None));
        assert!(!w.files.catches_oauth(&w.node), "a server's");
        w.files.note_agent_managed(&w.node, None);
        assert_eq!(w.files.oauth_capture_nodes(), vec![w.node.clone()]);
        w.files.note_features(&w.node, &said, true);
        assert!(!w.files.catches_oauth(&w.node), "a cloud sandbox");
        w.files.note_features(&w.node, &[], false);
        assert!(!w.files.catches_oauth(&w.node), "one that does not say it");
        w.files.note_features(&w.node, &said, false);
        let away: NodeId = pill_proto::IdGen::new().id(2);
        w.files.note_features(&away, &said, false);
        w.files.note_agent_managed(&away, None);
        assert_eq!(w.files.oauth_capture_nodes(), vec![w.node.clone()], "one that is away is given it as it connects");
        w.files.forget_features(&w.node);
        assert!(w.files.oauth_capture_nodes().is_empty());
        let _ = std::fs::remove_dir_all(&w.dir);
    }

    /// A node connected with nothing noted of whose it is (no welcome
    /// leaves one so) is no machine of the workspace's: not among them, not
    /// found by its name, a place's or as the one connected, and by its id
    /// refused to every thread, a sandbox by its own word or not. Known to
    /// be a machine, it is read as any; away and unknown, it is said to be
    /// away.
    #[tokio::test]
    async fn a_connected_node_nothing_is_noted_of_is_no_machine_and_refused_to_threads() {
        use pill_proto::Actor;
        let w = two_projects("unmarked").await;
        let (files, node) = (&w.files, &w.node);
        let named: pill_proto::Place = serde_json::from_value(serde_json::json!({
            "id": "plc_01JD0000000000000000000001", "name": "studio", "where": "away", "at_once": 1, "when_full": { "then": "queue" }, "state": "on", "rev": 1, "created_rev": 1
        }))
        .unwrap();
        let bound = pill_proto::Place { node: Some(node.clone()), ..named.clone() };
        for sandbox in [false, true] {
            files.note_features(node, &[pill_proto::wire::FILES_REVEAL_FEATURE.to_string()], sandbox);
            assert!(files.connected_nodes().is_empty(), "not among the machines");
            assert!(files.node_named(Some("studio"), None).unwrap_err().contains("no machine is paired as studio"), "not by its name");
            assert_eq!(files.node_named(None, None), Err(super::NO_MACHINE_CONNECTED.to_owned()), "not as the one connected");
            assert!(files.node_named(None, Some(&named)).is_err() && files.node_of_place(&w.record, &Actor::Hub, &named).await.is_err() && files.node_of_place(&w.record, &Actor::Hub, &bound).await.is_err(), "not as a place's");
            assert!(files.member_route(None, None, Some(&named), true, &[]).is_err() && files.member_route(None, None, None, true, &[]).is_err(), "nor asked for the member's file");
            for thread in [&w.ours, &w.other, &w.home] {
                assert_eq!(files.managed_read_ok(&w.record, thread, node).await, Err("no machine is paired as that".to_owned()), "refused to a thread");
                assert_eq!(files.node_of(&w.record, thread, &crate::registry::Machines::Any, Some(node.as_str()), None, super::HostOp::Volumes, &[]).await, Err("no machine is paired as that".to_owned()));
            }
            assert_eq!(files.managed_read_ok(&w.record, &Actor::Hub, node).await, Ok(()), "the hub's own is never held");
        }

        files.note_agent_managed(node, None);
        assert_eq!(files.connected_nodes(), vec![node.clone()]);
        assert_eq!(files.node_named(Some("studio"), None).as_ref(), Ok(node));
        assert_eq!(files.node_named(None, None).as_ref(), Ok(node));
        assert_eq!(files.node_of_place(&w.record, &Actor::Hub, &named).await.as_ref(), Ok(node));
        assert_eq!(files.node_of_place(&w.record, &Actor::Hub, &bound).await.as_ref(), Ok(node));
        assert!(files.member_route(None, None, Some(&named), true, &[]).is_ok());
        for thread in [&w.ours, &w.other, &w.home] {
            assert_eq!(files.managed_read_ok(&w.record, thread, node).await, Ok(()), "a machine is read by each thread whose work it reaches");
        }

        // Away, and nothing noted since the hub started: said to be away.
        files.forget_agent_managed(node);
        assert!(files.outbox.take(node, 1));
        assert_eq!(files.node_named(Some("studio"), None), Err(super::away("studio")));
        assert_eq!(files.node_of_place(&w.record, &Actor::Hub, &named).await, Err(super::away("studio")));
        let _ = std::fs::remove_dir_all(&w.dir);
    }

    /// A reveal naming an Agent-Managed server by its id is refused to a
    /// thread not of its project (one of Home's, the ones that reveal), in
    /// the words of one not there, and nothing is sent to it; so is one on
    /// a node nothing is noted of. A machine shows it the file, and a
    /// server the member's own hub.
    #[tokio::test]
    async fn a_reveal_by_id_on_an_agent_managed_server_is_refused_to_a_thread_not_of_its_project() {
        use pill_proto::wire::{FileRevealed, NodeFrame};
        let mut w = two_projects("reveal-managed").await;
        w.files.note_features(&w.node, &[pill_proto::wire::FILES_REVEAL_FEATURE.to_string()], false);
        let asked = || serde_json::from_value(serde_json::json!({ "node": w.node, "path": "/srv/a.txt" })).unwrap();
        let server = Some(Some(w.shop.clone()));
        for mark in [None, Some(server.clone()), Some(Some(None))] {
            w.files.forget_agent_managed(&w.node);
            if let Some(managed) = mark.clone() {
                w.files.note_agent_managed(&w.node, managed);
            }
            let refused = w.files.reveal(&w.record, &w.home, &crate::registry::Machines::Any, asked()).await;
            assert_eq!(refused, Err("no machine is paired as that".to_owned()), "{mark:?}");
        }
        assert!(w.sent.try_recv().is_err(), "nothing went to it");

        for (mark, actor) in [(None, &w.home), (server, &pill_proto::Actor::Hub)] {
            w.files.note_agent_managed(&w.node, mark);
            let asked = w.files.reveal(&w.record, actor, &crate::registry::Machines::Any, asked());
            let answer = async {
                let HubFrame::RevealFile(reveal) = next_order(&mut w.sent).await else { panic!("not a reveal") };
                w.files.answered(&w.node, NodeFrame::FileRevealed(FileRevealed { id: reveal.id, path: Some("/srv/a.txt".into()), error: None }));
            };
            let (got, ()) = tokio::time::timeout(Duration::from_secs(5), async { tokio::join!(asked, answer) }).await.expect("answered");
            assert_eq!(got.unwrap()["path"], "/srv/a.txt");
        }
        let _ = std::fs::remove_dir_all(&w.dir);
    }

    /// `git_fetch_refs` is taken from a node's hello beside branch handoffs
    /// alone, said again at each welcome, needs the node connected, and is
    /// let go with the node.
    #[test]
    fn a_nodes_git_fetch_refs_is_taken_beside_handoffs_and_let_go_with_it() {
        use pill_proto::wire::{GIT_BRIDGE_MULTIPACK_FEATURE, GIT_BUNDLE_DISCARD_FEATURE, GIT_CHECKPOINT_BRANCHES_FEATURE, GIT_FETCH_REFS_FEATURE, GIT_HANDOFF_FEATURE};
        let dir = std::env::temp_dir().join(format!("pill-files-fetch-refs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let keys = Keys::open_with_key(&dir.join("keys.db"), &dir.join("local.key"), Kek::random().unwrap()).unwrap();
        let outbox = Outbox::default();
        let files = Files::new(outbox.clone(), Arc::new(keys));
        let node: NodeId = pill_proto::IdGen::new().id(1);
        let said = |features: &[&str]| features.iter().map(|f| (*f).to_owned()).collect::<Vec<String>>();
        files.note_features(&node, &said(&[GIT_HANDOFF_FEATURE, GIT_FETCH_REFS_FEATURE]), false);
        assert!(!files.takes_git_fetch_refs(&node), "not while the node is away");
        let (line, _sent) = outbox.line();
        files.note_agent_managed(&node, None);
        outbox.put(&node, 1, line);
        assert!(files.takes_git_handoff(&node) && files.takes_git_fetch_refs(&node));
        // A node from before it: handoffs alone.
        files.note_features(&node, &said(&[GIT_HANDOFF_FEATURE]), false);
        assert!(files.takes_git_handoff(&node) && !files.takes_git_fetch_refs(&node), "said again at each welcome");
        // Never without handoffs themselves.
        files.note_features(&node, &said(&[GIT_FETCH_REFS_FEATURE]), false);
        assert!(!files.takes_git_fetch_refs(&node));
        files.note_features(&node, &said(&[GIT_HANDOFF_FEATURE, GIT_FETCH_REFS_FEATURE]), true);
        assert!(files.takes_git_fetch_refs(&node), "a cloud sandbox's link lands them too");
        // So is `git_checkpoint_branches`.
        assert!(!files.takes_git_checkpoint_branches(&node), "a node from before it");
        files.note_features(&node, &said(&[GIT_CHECKPOINT_BRANCHES_FEATURE]), true);
        assert!(!files.takes_git_checkpoint_branches(&node), "never without handoffs");
        files.note_features(&node, &said(&[GIT_HANDOFF_FEATURE, GIT_CHECKPOINT_BRANCHES_FEATURE]), true);
        assert!(files.takes_git_checkpoint_branches(&node));
        // And `git_bridge_multipack`.
        assert!(!files.takes_git_bridge_multipack(&node), "a node from before it");
        files.note_features(&node, &said(&[GIT_BRIDGE_MULTIPACK_FEATURE]), false);
        assert!(!files.takes_git_bridge_multipack(&node), "never without handoffs");
        files.note_features(&node, &said(&[GIT_HANDOFF_FEATURE, GIT_BRIDGE_MULTIPACK_FEATURE]), false);
        assert!(files.takes_git_bridge_multipack(&node));
        // And `git_bundle_discard`.
        assert!(!files.discards_staged(&node), "a node from before it");
        files.note_features(&node, &said(&[GIT_BUNDLE_DISCARD_FEATURE]), false);
        assert!(!files.discards_staged(&node), "never without handoffs");
        files.note_features(&node, &said(&[GIT_HANDOFF_FEATURE, GIT_BUNDLE_DISCARD_FEATURE]), false);
        assert!(files.discards_staged(&node));
        // And `git_order_replay`.
        let replays = || files.git_order_replay.lock().unwrap().get(&node).copied();
        assert_eq!(replays(), Some(false), "a node from before it");
        files.note_features(&node, &said(&[pill_proto::wire::GIT_ORDER_REPLAY_FEATURE]), false);
        assert_eq!(replays(), Some(false), "never without handoffs");
        files.note_features(&node, &said(&[GIT_HANDOFF_FEATURE, pill_proto::wire::GIT_ORDER_REPLAY_FEATURE]), false);
        assert_eq!(replays(), Some(true));
        // And the process a sandbox's link was, kept while it may be back.
        assert_eq!(files.link_booted(&node, Some("a".into())), None);
        files.forget_node_away(&node);
        assert_eq!(files.link_booted(&node, Some("b".into())), Some("a".into()));
        files.forget_node(&node);
        assert!(!files.holds(&node), "let go with the node");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `#18273`: a node's helper programs and confinement tier are taken
    /// from its hello only beside egress confinement, read alone, said again
    /// at each welcome and let go with the node.
    #[test]
    fn a_nodes_helpers_and_confinement_tier_are_taken_only_beside_egress_confinement() {
        use pill_proto::integrations_exec::{INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_EGRESS_LANDLOCK_TCP_FEATURE, INTEGRATION_EGRESS_USER_NETNS_FEATURE, INTEGRATION_EXEC_FEATURE, INTEGRATION_EXEC_HELPERS_FEATURE, INTEGRATION_SANDBOX_FEATURE};
        let dir = std::env::temp_dir().join(format!("pill-files-tier-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let keys = Keys::open_with_key(&dir.join("keys.db"), &dir.join("local.key"), Kek::random().unwrap()).unwrap();
        let files = Files::new(Outbox::default(), Arc::new(keys));
        let node: NodeId = pill_proto::IdGen::new().id(1);
        let said = |features: &[&str]| features.iter().map(|f| (*f).to_owned()).collect::<Vec<String>>();
        assert_eq!(files.integration_confinement_tier(&node), None);
        files.note_features(&node, &said(&[INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_EXEC_HELPERS_FEATURE, INTEGRATION_EGRESS_USER_NETNS_FEATURE]), false);
        assert!(files.runs_integration_exec_helpers(&node));
        assert_eq!(files.integration_confinement_tier(&node), Some("user_netns"));
        assert!(!files.reaches_integration_egress_ports(&node), "never taken on another feature's word");
        files.note_features(&node, &said(&[INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, pill_proto::integrations_exec::INTEGRATION_EGRESS_PORTS_FEATURE]), false);
        assert!(files.reaches_integration_egress_ports(&node));
        files.note_features(&node, &said(&[INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, pill_proto::integrations_exec::INTEGRATION_EGRESS_PORTS_FEATURE]), false);
        assert!(!files.reaches_integration_egress_ports(&node), "nor without egress confinement");
        files.note_features(&node, &said(&[INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_EGRESS_LANDLOCK_TCP_FEATURE]), false);
        assert!(!files.runs_integration_exec_helpers(&node), "said again at each welcome");
        assert_eq!(files.integration_confinement_tier(&node), Some("landlock_tcp"));
        // Without egress confinement, neither is taken.
        files.note_features(&node, &said(&[INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EXEC_HELPERS_FEATURE, INTEGRATION_EGRESS_USER_NETNS_FEATURE]), false);
        assert!(!files.runs_integration_exec_helpers(&node));
        assert_eq!(files.integration_confinement_tier(&node), None);
        // `#54761` n2: but by Windows without its setup, which says its tier
        // and helpers alone; what it over-said before is not taken.
        use pill_proto::integrations_exec::{CallsHeld, INTEGRATION_EGRESS_APPCONTAINER_FEATURE as CONTAINER, INTEGRATION_EGRESS_APPCONTAINER_PROXIED_FEATURE as PROXIED};
        let whole = [INTEGRATION_EXEC_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_EXEC_HELPERS_FEATURE, CONTAINER, PROXIED];
        for offline in [&[INTEGRATION_EXEC_FEATURE, INTEGRATION_EXEC_HELPERS_FEATURE, CONTAINER][..], &whole[..5]] {
            files.note_features(&node, &said(offline), false);
            assert_eq!(files.calls_held(&node), CallsHeld { sandbox: false, egress: false, container: true, servers: false }, "{offline:?}");
            assert!(!files.sandboxes_integrations(&node) && !files.confines_integration_egress(&node) && files.runs_integration_exec_helpers(&node));
            assert_eq!(files.integration_confinement_tier(&node), Some("appcontainer"));
            assert_eq!((files.lets_tool_in(&node, true), files.lets_tool_in(&node, false)), (true, false), "an offline tool alone: {offline:?}");
        }
        files.note_features(&node, &said(&whole), false);
        assert_eq!(files.calls_held(&node), CallsHeld { sandbox: true, egress: true, container: true, servers: false });
        assert!(files.lets_tool_in(&node, true) && files.lets_tool_in(&node, false), "set up, both");
        let servers: Vec<&str> = whole.into_iter().chain([pill_proto::integrations_exec::INTEGRATION_EGRESS_APPCONTAINER_MCP_FEATURE]).collect();
        files.note_features(&node, &said(&servers), false);
        assert_eq!(files.calls_held(&node), CallsHeld { sandbox: true, egress: true, container: true, servers: true }, "one that holds a server says so");
        files.forget_node(&node);
        assert_eq!(files.calls_held(&node), CallsHeld::default());
        assert!(!files.lets_tool_in(&node, true) && !files.lets_tool_in(&node, false), "one that said nothing lets none in");
        files.note_features(&node, &said(&[INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_EXEC_HELPERS_FEATURE, INTEGRATION_EGRESS_USER_NETNS_FEATURE]), false);
        files.forget_node(&node);
        assert!(!files.runs_integration_exec_helpers(&node) && files.integration_confinement_tier(&node).is_none() && !files.confines_integration_egress(&node));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A node's word that it lets a call out to declared local sockets is
    /// taken only from a Mac's Seatbelt beside egress confinement, said again
    /// at each welcome, let go with the node, and asked of every such order.
    #[test]
    fn a_nodes_local_sockets_are_taken_only_from_seatbelt() {
        use pill_proto::integrations_exec::{
            IntegrationOp, IntegrationRunSpec, INTEGRATION_EGRESS_APPCONTAINER_FEATURE as CONTAINER, INTEGRATION_EGRESS_APPCONTAINER_PROXIED_FEATURE as PROXIED, INTEGRATION_EGRESS_CONFINEMENT_FEATURE as EGRESS, INTEGRATION_EGRESS_LANDLOCK_TCP_FEATURE as LANDLOCK,
            INTEGRATION_EGRESS_SEATBELT_FEATURE as SEATBELT, INTEGRATION_EGRESS_USER_NETNS_FEATURE as NETNS, INTEGRATION_EXEC_FEATURE as EXEC, INTEGRATION_PROFILES_V2_FEATURE as PROFILES, INTEGRATION_SANDBOX_FEATURE as SANDBOX, INTEGRATION_UNIX_SOCKETS_FEATURE as SOCKETS,
        };
        let dir = std::env::temp_dir().join(format!("pill-files-sockets-{}", crate::keys::random_hex(8).unwrap()));
        std::fs::create_dir_all(&dir).unwrap();
        let keys = Keys::open_with_key(&dir.join("keys.db"), &dir.join("local.key"), Kek::random().unwrap()).unwrap();
        let outbox = Outbox::default();
        let files = Files::new(outbox.clone(), Arc::new(keys));
        let node: NodeId = pill_proto::IdGen::new().id(1);
        // Connected: one that is not is refused before any of this is asked.
        let (line, _sent) = outbox.line();
        outbox.put(&node, 1, line);
        let says = |features: &[&str]| files.note_features(&node, &features.iter().map(|f| (*f).to_owned()).collect::<Vec<String>>(), false);
        let exec = |proxied| IntegrationOp::Exec {
            run: IntegrationRunSpec { integration_id: "example-cli".into(), program: "example-cli".into(), proxied, allowed_unix_sockets: vec!["/run/app.sock".into()], ..IntegrationRunSpec::default() },
            timeout_ms: 1,
            max_output_bytes: 1,
            stdin: None,
            raw_stdout: false,
            ephemeral_secrets: Default::default(),
            input_files: Vec::new(),
            input_spool: None,
        };
        let base = [EXEC, PROFILES, SANDBOX, EGRESS];
        assert!(!files.reaches_integration_unix_sockets(&node));
        says(&[&base[..], &[SEATBELT, SOCKETS]].concat());
        assert!(files.reaches_integration_unix_sockets(&node));
        assert_eq!(files.integration_gates(&node, &exec(true)), Ok(()));
        // Said again at each welcome: a Mac from before is told to update.
        says(&[&base[..], &[SEATBELT]].concat());
        assert!(!files.reaches_integration_unix_sockets(&node));
        assert!(files.integration_gates(&node, &exec(true)).unwrap_err().contains("before integrations' local Unix sockets"));
        // Never on another tier's word, nor without egress confinement.
        for tier in [&[NETNS][..], &[LANDLOCK], &[CONTAINER, PROXIED], &[]] {
            says(&[&base[..], tier, &[SOCKETS]].concat());
            assert!(!files.reaches_integration_unix_sockets(&node), "{tier:?}");
            assert!(files.integration_gates(&node, &exec(true)).unwrap_err().contains("cannot allowlist local Unix sockets"), "{tier:?}");
            assert_eq!(files.integration_gates(&node, &exec(false)), Ok(()), "its own machine's runs are never held: {tier:?}");
        }
        says(&[EXEC, PROFILES, SANDBOX, SEATBELT, SOCKETS]);
        assert!(!files.reaches_integration_unix_sockets(&node), "nor without egress confinement");
        says(&[&base[..], &[SEATBELT, NETNS, SOCKETS]].concat());
        assert!(!files.reaches_integration_unix_sockets(&node), "nor beside a second tier");
        // Its owner is asked to let a tool that names one in from elsewhere
        // only where that would open something.
        let plain: pill_plugin::integration::IntegrationManifest = serde_json::from_slice(&std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/pandoc/pill-plugin.json")).unwrap()).unwrap();
        let mut talks = plain.clone();
        talks.permissions.unix_sockets = vec!["/run/app.sock".into()];
        for (features, lets) in [(&[&base[..], &[SEATBELT, SOCKETS]].concat(), true), (&[&base[..], &[SEATBELT]].concat(), false), (&[&base[..], &[NETNS, SOCKETS]].concat(), false), (&vec![EXEC, PROFILES, CONTAINER], false)] {
            says(features);
            assert_eq!((files.lets_manifest_in(&node, &talks), files.lets_manifest_in(&node, &plain)), (lets, true), "{features:?}");
        }
        says(&[&base[..], &[SEATBELT, SOCKETS]].concat());
        files.forget_node(&node);
        assert!(!files.reaches_integration_unix_sockets(&node) && !files.holds(&node));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A node's word that it reaches a manifest's address ranges is taken only
    /// beside egress confinement, said again at each welcome, let go with the
    /// node, and asked of every order that names some.
    #[test]
    fn a_nodes_address_ranges_are_taken_only_beside_egress_confinement() {
        use pill_proto::integrations_exec::{
            IntegrationOp, IntegrationRunSpec, INTEGRATION_EGRESS_APPCONTAINER_FEATURE as CONTAINER, INTEGRATION_EGRESS_CIDRS_FEATURE as CIDRS, INTEGRATION_EGRESS_CONFINEMENT_FEATURE as EGRESS, INTEGRATION_EXEC_FEATURE as EXEC,
            INTEGRATION_PROFILES_V2_FEATURE as PROFILES, INTEGRATION_SANDBOX_FEATURE as SANDBOX,
        };
        let dir = std::env::temp_dir().join(format!("pill-files-cidrs-{}", crate::keys::random_hex(8).unwrap()));
        std::fs::create_dir_all(&dir).unwrap();
        let keys = Keys::open_with_key(&dir.join("keys.db"), &dir.join("local.key"), Kek::random().unwrap()).unwrap();
        let outbox = Outbox::default();
        let files = Files::new(outbox.clone(), Arc::new(keys));
        let node: NodeId = pill_proto::IdGen::new().id(1);
        // Connected: one that is not is refused before any of this is asked.
        let (line, _sent) = outbox.line();
        outbox.put(&node, 1, line);
        let run = IntegrationRunSpec { integration_id: "telegram".into(), profile: "default".into(), program: "telegram-mcp".into(), proxied: true, allowed_cidrs: vec!["149.154.160.0/20".into()], ..IntegrationRunSpec::default() };
        let op = IntegrationOp::Exec { run, timeout_ms: 1, max_output_bytes: 1, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default(), input_files: Vec::new(), input_spool: None };
        assert!(!files.reaches_integration_cidrs(&node), "one that said nothing");
        for (said, reaches) in [
            (&[EXEC, PROFILES, SANDBOX, EGRESS, CIDRS][..], true),
            (&[EXEC, PROFILES, SANDBOX, EGRESS], false),
            (&[EXEC, PROFILES, SANDBOX, CIDRS], false),
            (&[EXEC, PROFILES, CONTAINER, CIDRS], false),
            (&[EXEC, PROFILES, SANDBOX, EGRESS, CONTAINER, CIDRS], false),
        ] {
            files.note_features(&node, &said.iter().map(|f| (*f).to_owned()).collect::<Vec<String>>(), false);
            assert_eq!((files.reaches_integration_cidrs(&node), files.integration_gates(&node, &op).is_ok()), (reaches, reaches), "{said:?}");
        }
        files.note_features(&node, &[EXEC, PROFILES, SANDBOX, EGRESS].map(str::to_owned), false);
        let why = files.integration_gates(&node, &op).unwrap_err();
        assert!(why.contains("reach a service by its addresses") && why.contains("update this machine's pill.dev"), "{why}");
        files.forget_node(&node);
        assert!(!files.reaches_integration_cidrs(&node) && !files.holds(&node), "let go with the node");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `#54761` n2: a call from elsewhere that names a host is never sent to a
    /// Windows machine without its administrator setup, one from before that
    /// said it could included; one that names none goes, as does the
    /// machine's own. Set up, both go; a server's check never does.
    #[tokio::test]
    async fn a_windows_machine_is_sent_a_call_from_elsewhere_only_as_it_holds_it() {
        use pill_proto::integrations_exec::{
            IntegrationAnswer, IntegrationOp, IntegrationResult, IntegrationRunSpec, McpProbe, INTEGRATION_EGRESS_APPCONTAINER_FEATURE as CONTAINER, INTEGRATION_EGRESS_APPCONTAINER_PROXIED_FEATURE as PROXIED,
            INTEGRATION_EGRESS_CONFINEMENT_FEATURE as EGRESS, INTEGRATION_EXEC_FEATURE, INTEGRATION_EXEC_HELPERS_FEATURE as HELPERS, INTEGRATION_MCP_PROBE_FEATURE, INTEGRATION_PROFILES_V2_FEATURE,
            INTEGRATION_SANDBOX_FEATURE as SANDBOX,
        };
        use pill_proto::wire::NodeFrame;
        let dir = std::env::temp_dir().join(format!("pill-files-windows-held-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let keys = Keys::open_with_key(&dir.join("keys.db"), &dir.join("local.key"), Kek::random().unwrap()).unwrap();
        let node: NodeId = pill_proto::IdGen::new().id(1);
        let row: pill_proto::Node = serde_json::from_value(serde_json::json!({ "id": node, "name": "studio", "public_key": "", "rev": pill_proto::Revision::ZERO, "created_rev": pill_proto::Revision::ZERO })).unwrap();
        keys.mirror(&[row], &[]);
        let outbox = Outbox::default();
        let files = Files::new(outbox.clone(), Arc::new(keys));
        let (line, mut sent) = outbox.line();
        files.note_agent_managed(&node, None);
        outbox.put(&node, 1, line);
        let run = IntegrationRunSpec { integration_id: "example".into(), profile: "work".into(), program: "example".into(), proxied: true, ..IntegrationRunSpec::default() };
        let exec = |run: IntegrationRunSpec| IntegrationOp::Exec { run, timeout_ms: 5_000, max_output_bytes: 64, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default(), input_files: Vec::new(), input_spool: None };
        let hosted = IntegrationRunSpec { allowed_hosts: vec!["api.example.com".into()], ..run.clone() };
        let helped = IntegrationRunSpec { exec_helpers: vec!["node".into()], ..run.clone() };
        let own = IntegrationRunSpec { proxied: false, ..hosted.clone() };
        let server = IntegrationOp::Probe { run: run.clone(), timeout_ms: 5_000, cleanup_args: Vec::new(), http: None, mcp: Some(McpProbe { tool: None }), expect_json: Default::default() };
        // Only the setup's word tells the last from the one before it.
        for (said, whole) in [(vec![HELPERS, CONTAINER], false), (vec![SANDBOX, EGRESS, HELPERS, CONTAINER], false), (vec![SANDBOX, EGRESS, HELPERS, CONTAINER, PROXIED], true)] {
            let features: Vec<String> = said.iter().chain(&[INTEGRATION_EXEC_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_MCP_PROBE_FEATURE]).map(|f| (*f).to_owned()).collect();
            files.note_features(&node, &features, false);
            let mut refused = vec![(server.clone(), "runs once, to its end")];
            let mut goes = vec![exec(run.clone()), exec(helped.clone()), exec(own.clone())];
            if whole {
                goes.push(exec(hosted.clone()));
            } else {
                refused.push((exec(hosted.clone()), "one-time administrator setup"));
            }
            for (op, why) in refused {
                let said_why = files.integration(&node, op, Duration::from_secs(5)).await.expect_err("never sent");
                assert!(said_why.contains(why) && said_why.contains("studio"), "{said:?}: {said_why}");
                assert!(sent.try_recv().is_err(), "nothing went to the machine: {said:?}");
            }
            for op in goes {
                let asked = files.integration(&node, op, Duration::from_secs(5));
                let answer = async {
                    let HubFrame::Integration(order) = next_order(&mut sent).await else { panic!("not an integration order") };
                    files.answered(&node, NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id, result: IntegrationResult::Refused { reason: "heard".into() } }));
                };
                let (got, ()) = tokio::time::timeout(Duration::from_secs(5), async { tokio::join!(asked, answer) }).await.expect("answered");
                assert!(matches!(got, Ok(IntegrationResult::Refused { .. })), "{said:?}: {got:?}");
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A seed file that names Pill's own secret helper goes as it is to a
    /// machine that says it has one, whatever that can confine, and with the
    /// system's `printenv` in its place to one from before it, whose helper
    /// programs are still asked of it.
    #[tokio::test]
    async fn a_secret_helper_goes_by_name_only_to_a_machine_that_has_it() {
        use pill_proto::integrations_exec::{
            IntegrationAnswer, IntegrationOp, IntegrationResult, IntegrationRunSpec, SeedFile, SeedPart, INTEGRATION_EGRESS_CONFINEMENT_FEATURE as EGRESS, INTEGRATION_EXEC_FEATURE as EXEC,
            INTEGRATION_EXEC_HELPERS_FEATURE as HELPERS, INTEGRATION_PROFILES_V2_FEATURE as PROFILES, INTEGRATION_SANDBOX_FEATURE as SANDBOX, INTEGRATION_SECRET_ENV_HELPER_FEATURE as SECRET,
        };
        use pill_proto::wire::NodeFrame;
        let dir = std::env::temp_dir().join(format!("pill-files-secret-helper-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let keys = Keys::open_with_key(&dir.join("keys.db"), &dir.join("local.key"), Kek::random().unwrap()).unwrap();
        let node: NodeId = pill_proto::IdGen::new().id(1);
        let outbox = Outbox::default();
        let files = Files::new(outbox.clone(), Arc::new(keys));
        let (line, mut sent) = outbox.line();
        files.note_agent_managed(&node, None);
        outbox.put(&node, 1, line);
        let named = |part: SeedPart, helper: &str, proxied: bool| IntegrationRunSpec {
            integration_id: "emails".into(),
            profile: "work".into(),
            program: "himalaya".into(),
            proxied,
            exec_helpers: vec![helper.into()],
            seed_files: vec![SeedFile { path: "config/c.toml".into(), parts: vec![SeedPart::Text("[\"".into()), part, SeedPart::Text("\"]".into())], overwrite: true, ..SeedFile::default() }],
            ..IntegrationRunSpec::default()
        };
        let exec = |run: IntegrationRunSpec| IntegrationOp::Exec { run, timeout_ms: 5_000, max_output_bytes: 64, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default(), input_files: Vec::new(), input_spool: None };
        assert!(!files.has_integration_secret_env_helper(&node), "not known is no");
        let confines = [EXEC, PROFILES, SANDBOX, EGRESS, HELPERS];
        for (said, proxied, has) in [
            (confines.to_vec(), true, false),
            (confines.iter().copied().chain([SECRET]).collect(), true, true),
            // One that confines nothing runs its own machine's calls alone,
            // and has the helper all the same.
            (vec![EXEC, PROFILES, SECRET], false, true),
            (vec![EXEC, PROFILES], false, false),
        ] {
            files.note_features(&node, &said.iter().map(|f| (*f).to_owned()).collect::<Vec<_>>(), false);
            assert_eq!(files.has_integration_secret_env_helper(&node), has, "{said:?}");
            let asked = files.integration(&node, exec(named(SeedPart::SecretEnvHelper, "pill-printenv", proxied)), Duration::from_secs(5));
            let answer = async {
                let HubFrame::Integration(order) = next_order(&mut sent).await else { panic!("not an integration order") };
                files.answered(&node, NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id, result: IntegrationResult::Refused { reason: "heard".into() } }));
                order.op
            };
            let (got, op) = tokio::time::timeout(Duration::from_secs(5), async { tokio::join!(asked, answer) }).await.expect("answered");
            assert!(matches!(got, Ok(IntegrationResult::Refused { .. })), "{said:?}: {got:?}");
            let wanted = if has { named(SeedPart::SecretEnvHelper, "pill-printenv", proxied) } else { named(SeedPart::Text("printenv".into()), "printenv", proxied) };
            assert_eq!(op, exec(wanted), "{said:?}");
        }
        // Its helper programs are asked of a machine from before both.
        files.note_features(&node, &[EXEC, PROFILES, SANDBOX, EGRESS].map(str::to_owned), false);
        let why = files.integration(&node, exec(named(SeedPart::SecretEnvHelper, "pill-printenv", true)), Duration::from_secs(5)).await.expect_err("never sent");
        assert!(why.contains("from before integrations' helper programs"), "{why}");
        assert!(sent.try_recv().is_err(), "nothing went to the machine");
        files.note_features(&node, &[SECRET.to_owned()], false);
        files.forget_node(&node);
        assert!(!files.has_integration_secret_env_helper(&node) && !files.holds(&node), "let go with the node");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A stdio MCP server's sign-in check goes only to a machine that says
    /// it runs one (`integration_mcp_probe`): an older one would drop `mcp`
    /// and pass the probe on its program being found (Review 1 P2-3). Once
    /// the machine says it, the order carries the check whole.
    #[tokio::test]
    async fn an_mcp_probe_goes_only_to_a_machine_that_runs_it() {
        use pill_proto::integrations_exec::{
            IntegrationAnswer, IntegrationOp, IntegrationResult, IntegrationRunSpec, McpProbe, McpProbeTool, INTEGRATION_EXEC_FEATURE, INTEGRATION_MCP_JSON_PROBE_FEATURE, INTEGRATION_MCP_PROBE_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_RUNTIME_V3_FEATURE, INTEGRATION_SANDBOX_FEATURE,
        };
        use pill_proto::wire::NodeFrame;
        let dir = std::env::temp_dir().join(format!("pill-files-mcp-probe-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let keys = Keys::open_with_key(&dir.join("keys.db"), &dir.join("local.key"), Kek::random().unwrap()).unwrap();
        let node: NodeId = pill_proto::IdGen::new().id(1);
        let row: pill_proto::Node = serde_json::from_value(serde_json::json!({ "id": node, "name": "studio", "public_key": "", "rev": pill_proto::Revision::ZERO, "created_rev": pill_proto::Revision::ZERO })).unwrap();
        keys.mirror(&[row], &[]);
        let outbox = Outbox::default();
        let files = Files::new(outbox.clone(), Arc::new(keys));
        let (line, mut sent) = outbox.line();
        files.note_agent_managed(&node, None);
        outbox.put(&node, 1, line);
        let run = IntegrationRunSpec { integration_id: "perplexity".into(), profile: "work".into(), program: "perplexity-mcp".into(), ..IntegrationRunSpec::default() };
        let tool = McpProbeTool { name: "perplexity_search".into(), arguments: serde_json::json!({ "query": "pill" }).as_object().cloned().unwrap() };
        let probe = || IntegrationOp::Probe { run: run.clone(), timeout_ms: 5_000, cleanup_args: Vec::new(), http: None, mcp: Some(McpProbe { tool: Some(tool.clone()) }), expect_json: Default::default() };
        let plain = IntegrationOp::Probe { run: run.clone(), timeout_ms: 5_000, cleanup_args: Vec::new(), http: None, mcp: None, expect_json: Default::default() };

        // Runs integrations, even in the OS's sandbox, but from before the
        // MCP check: refused, nothing sent; a plain probe still goes.
        let older = [INTEGRATION_EXEC_FEATURE.to_owned(), INTEGRATION_SANDBOX_FEATURE.to_owned()];
        files.note_features(&node, &older, false);
        assert!(!files.probes_mcp_integrations(&node));
        let why = files.integration(&node, probe(), Duration::from_secs(5)).await.expect_err("never sent to a machine from before");
        assert!(why.contains("from before MCP servers' sign-ins were checked") && why.contains("update this machine"), "{why}");
        assert!(sent.try_recv().is_err(), "nothing went to the machine");
        let asked = files.integration(&node, plain, Duration::from_secs(5));
        let answer = async {
            let HubFrame::Integration(order) = next_order(&mut sent).await else { panic!("not an integration order") };
            assert!(matches!(order.op, IntegrationOp::Probe { mcp: None, .. }));
            files.answered(&node, NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id, result: IntegrationResult::Probed { found: true, ok: true, reason: None } }));
        };
        let (got, ()) = tokio::time::timeout(Duration::from_secs(5), async { tokio::join!(asked, answer) }).await.expect("answered");
        assert!(matches!(got, Ok(IntegrationResult::Probed { ok: true, .. })));

        // Once it says it, the check goes whole and its answer comes back.
        let newer: Vec<String> = older.iter().cloned().chain([INTEGRATION_MCP_PROBE_FEATURE.to_owned()]).collect();
        files.note_features(&node, &newer, false);
        assert!(files.probes_mcp_integrations(&node));
        let asked = files.integration(&node, probe(), Duration::from_secs(5));
        let answer = async {
            let HubFrame::Integration(order) = next_order(&mut sent).await else { panic!("not an integration order") };
            let IntegrationOp::Probe { mcp: Some(McpProbe { tool: Some(sent_tool) }), .. } = &order.op else { panic!("{:?}", order.op) };
            assert_eq!(sent_tool.name, "perplexity_search");
            files.answered(&node, NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id, result: IntegrationResult::Probed { found: true, ok: false, reason: Some("its test tool perplexity_search failed: 401".into()) } }));
        };
        let (got, ()) = tokio::time::timeout(Duration::from_secs(5), async { tokio::join!(asked, answer) }).await.expect("answered");
        assert!(matches!(got, Ok(IntegrationResult::Probed { ok: false, .. })), "{got:?}");
        // Welcomed again without it (an older pill.dev put back): refused again.
        files.note_features(&node, &older, false);
        assert!(files.integration(&node, probe(), Duration::from_secs(5)).await.is_err());

        // A JSON check of the test tool's answer (`test_json_match`, InBody's
        // `{"status": "success"}`) goes only to a machine that matches it:
        // one that only runs the MCP check (and the third runtime wave) is
        // told to update, with nothing sent.
        let checked = || IntegrationOp::Probe { run: run.clone(), timeout_ms: 5_000, cleanup_args: Vec::new(), http: None, mcp: Some(McpProbe { tool: Some(tool.clone()) }), expect_json: [("status".to_owned(), serde_json::json!("success"))].into() };
        let mcp_only: Vec<String> = newer.iter().cloned().chain([INTEGRATION_PROFILES_V2_FEATURE.to_owned(), INTEGRATION_RUNTIME_V3_FEATURE.to_owned()]).collect();
        files.note_features(&node, &mcp_only, false);
        assert!(files.probes_mcp_integrations(&node) && !files.probes_mcp_json_integrations(&node));
        let why = files.integration(&node, checked(), Duration::from_secs(5)).await.expect_err("never sent to a machine from before");
        assert!(why.contains("from before MCP servers' test answers were checked") && why.contains("update this machine"), "{why}");
        assert!(sent.try_recv().is_err(), "nothing went to the machine");
        // Once it says it too, the check goes whole.
        let json_too: Vec<String> = mcp_only.iter().cloned().chain([INTEGRATION_MCP_JSON_PROBE_FEATURE.to_owned()]).collect();
        files.note_features(&node, &json_too, false);
        assert!(files.probes_mcp_json_integrations(&node));
        let asked = files.integration(&node, checked(), Duration::from_secs(5));
        let answer = async {
            let HubFrame::Integration(order) = next_order(&mut sent).await else { panic!("not an integration order") };
            let IntegrationOp::Probe { mcp: Some(McpProbe { tool: Some(sent_tool) }), expect_json, .. } = &order.op else { panic!("{:?}", order.op) };
            assert_eq!((sent_tool.name.as_str(), expect_json.get("status")), ("perplexity_search", Some(&serde_json::json!("success"))));
            files.answered(&node, NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id, result: IntegrationResult::Probed { found: true, ok: false, reason: Some("its test tool's JSON does not say `status` is \"success\"".into()) } }));
        };
        let (got, ()) = tokio::time::timeout(Duration::from_secs(5), async { tokio::join!(asked, answer) }).await.expect("answered");
        assert!(matches!(got, Ok(IntegrationResult::Probed { ok: false, .. })), "{got:?}");
        // A machine that forgets it is refused again.
        files.note_features(&node, &mcp_only, false);
        assert!(files.integration(&node, checked(), Duration::from_secs(5)).await.is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A live sign-in session (§15.3) goes only to a machine that says it
    /// runs one (`integration_owner_step_stream`): an older one is told to
    /// update, with nothing sent; once it says it, start, poll and cancel go.
    #[tokio::test]
    async fn a_live_sign_in_goes_only_to_a_machine_that_runs_one() {
        use pill_proto::integrations_exec::{IntegrationAnswer, IntegrationOp, IntegrationResult, IntegrationRunSpec, OwnerStep, INTEGRATION_EXEC_FEATURE, INTEGRATION_OWNER_STEP_STREAM_FEATURE};
        use pill_proto::wire::NodeFrame;
        let dir = std::env::temp_dir().join(format!("pill-files-owner-step-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let keys = Keys::open_with_key(&dir.join("keys.db"), &dir.join("local.key"), Kek::random().unwrap()).unwrap();
        let node: NodeId = pill_proto::IdGen::new().id(1);
        let row: pill_proto::Node = serde_json::from_value(serde_json::json!({ "id": node, "name": "studio", "public_key": "", "rev": pill_proto::Revision::ZERO, "created_rev": pill_proto::Revision::ZERO })).unwrap();
        keys.mirror(&[row], &[]);
        let outbox = Outbox::default();
        let files = Files::new(outbox.clone(), Arc::new(keys));
        let (line, mut sent) = outbox.line();
        files.note_agent_managed(&node, None);
        outbox.put(&node, 1, line);
        let run = IntegrationRunSpec { integration_id: "github".into(), profile: "default".into(), program: "gh".into(), argv: vec!["auth".into(), "login".into()], ..IntegrationRunSpec::default() };
        let ops = [
            IntegrationOp::OwnerStepStart { session_id: "ostep_1".into(), run: run.clone(), step: OwnerStep::Login, timeout_ms: 900_000, stdin_pipe: false },
            IntegrationOp::OwnerStepPoll { session_id: "ostep_1".into(), after_seq: 0, wait_ms: 0 },
            IntegrationOp::OwnerStepCancel { session_id: "ostep_1".into() },
        ];
        let older = [INTEGRATION_EXEC_FEATURE.to_owned()];
        files.note_features(&node, &older, false);
        assert!(!files.streams_owner_step(&node));
        for op in &ops {
            assert!(op.needs_owner_step_stream_feature());
            let why = files.integration(&node, op.clone(), Duration::from_secs(5)).await.expect_err("never sent to a machine from before");
            assert_eq!(why, "studio runs a pill.dev from before live sign-in sessions: update pill.dev on that machine, then retry");
        }
        assert!(sent.try_recv().is_err(), "nothing went to the machine");
        // The one-shot step still goes.
        assert!(!IntegrationOp::OwnerStep { run: run.clone(), step: OwnerStep::Login, timeout_ms: 1, code: None }.needs_owner_step_stream_feature());

        let newer = [INTEGRATION_EXEC_FEATURE.to_owned(), INTEGRATION_OWNER_STEP_STREAM_FEATURE.to_owned()];
        files.note_features(&node, &newer, false);
        assert!(files.streams_owner_step(&node));
        let asked = files.integration(&node, ops[0].clone(), Duration::from_secs(5));
        let answer = async {
            let HubFrame::Integration(order) = next_order(&mut sent).await else { panic!("not an integration order") };
            assert!(matches!(&order.op, IntegrationOp::OwnerStepStart { session_id, .. } if session_id == "ostep_1"));
            files.answered(&node, NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id, result: IntegrationResult::OwnerStepStarted { session_id: "ostep_1".into() } }));
        };
        let (got, ()) = tokio::time::timeout(Duration::from_secs(5), async { tokio::join!(asked, answer) }).await.expect("answered");
        assert!(matches!(got, Ok(IntegrationResult::OwnerStepStarted { .. })), "{got:?}");
        // Forgotten with the node: a link that dials again says it again.
        files.forget_node(&node);
        assert!(!files.streams_owner_step(&node));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A sign-in finished with a pasted code goes only to a machine that says
    /// it takes one (`integration_owner_step_input`), whichever way it takes
    /// it: an older one is told to update in words the sheet shows, with
    /// nothing sent. A sign-in with no code waits on none of it.
    #[tokio::test]
    async fn a_pasted_sign_in_code_goes_only_to_a_machine_that_takes_one() {
        use pill_proto::integrations_exec::{IntegrationAnswer, IntegrationOp, IntegrationResult, IntegrationRunSpec, OwnerStep, SecretString, INTEGRATION_EXEC_FEATURE, INTEGRATION_OWNER_STEP_INPUT_FEATURE, INTEGRATION_OWNER_STEP_STREAM_FEATURE};
        use pill_proto::wire::NodeFrame;
        let dir = std::env::temp_dir().join(format!("pill-files-owner-step-input-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let keys = Keys::open_with_key(&dir.join("keys.db"), &dir.join("local.key"), Kek::random().unwrap()).unwrap();
        let node: NodeId = pill_proto::IdGen::new().id(1);
        let row: pill_proto::Node = serde_json::from_value(serde_json::json!({ "id": node, "name": "studio", "public_key": "", "rev": pill_proto::Revision::ZERO, "created_rev": pill_proto::Revision::ZERO })).unwrap();
        keys.mirror(&[row], &[]);
        let outbox = Outbox::default();
        let files = Files::new(outbox.clone(), Arc::new(keys));
        assert_eq!(files.owner_step_input_missing(&node), None, "a machine away is said to be away, never outdated");
        let (line, mut sent) = outbox.line();
        outbox.put(&node, 1, line);
        let run = IntegrationRunSpec { integration_id: "gcp".into(), profile: "default".into(), program: "gcloud".into(), argv: vec!["auth".into(), "login".into()], ..IntegrationRunSpec::default() };
        let start = |stdin_pipe: bool| IntegrationOp::OwnerStepStart { session_id: "ostep_1".into(), run: run.clone(), step: OwnerStep::Login, timeout_ms: 900_000, stdin_pipe };
        let input = IntegrationOp::OwnerStepCode { session_id: "ostep_1".into(), code: SecretString::new("4/0AbCdEf") };
        let complete = IntegrationOp::OwnerStep { run: run.clone(), step: OwnerStep::LoginComplete, timeout_ms: 1, code: Some(SecretString::new("4/0AbCdEf")) };
        let older = [INTEGRATION_EXEC_FEATURE, INTEGRATION_OWNER_STEP_STREAM_FEATURE].map(str::to_owned);
        files.note_features(&node, &older, false);
        let says = "studio runs a Pill from before sign-ins finished with a code: update Pill on that machine, then try again";
        assert_eq!(files.owner_step_input_missing(&node).as_deref(), Some(says));
        for op in [start(true), input.clone(), complete] {
            assert_eq!(files.integration(&node, op, Duration::from_secs(5)).await.expect_err("never sent to a machine from before"), says);
        }
        assert!(sent.try_recv().is_err(), "nothing went to the machine");
        assert!(owner_step_input_gate(&start(false), false, "studio").is_ok(), "a sign-in with no code needs nothing new");

        // It survives the handshake's intersection with what the hub knows.
        let newer = pill_proto::version::intersect_features(&pill_proto::wire::known_features(), &[INTEGRATION_EXEC_FEATURE, INTEGRATION_OWNER_STEP_STREAM_FEATURE, INTEGRATION_OWNER_STEP_INPUT_FEATURE]);
        files.note_features(&node, &newer, false);
        assert!(files.takes_owner_step_input(&node) && files.owner_step_input_missing(&node).is_none());
        let asked = files.integration(&node, input, Duration::from_secs(5));
        let answer = async {
            let HubFrame::Integration(order) = next_order(&mut sent).await else { panic!("not an integration order") };
            assert!(matches!(&order.op, IntegrationOp::OwnerStepCode { session_id, code } if session_id == "ostep_1" && code.expose() == "4/0AbCdEf"));
            assert!(!format!("{order:?}").contains("4/0AbCdEf"), "never printed");
            files.answered(&node, NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id, result: IntegrationResult::OwnerStepInputAccepted { session_id: "ostep_1".into() } }));
        };
        let (got, ()) = tokio::time::timeout(Duration::from_secs(5), async { tokio::join!(asked, answer) }).await.expect("answered");
        assert!(matches!(got, Ok(IntegrationResult::OwnerStepInputAccepted { .. })), "{got:?}");
        files.forget_node(&node);
        assert!(!files.takes_owner_step_input(&node));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Uber sign-in P1: a sign-in at a terminal (`integration_owner_step_terminal`)
    /// survives the handshake's intersection with what the hub knows, so a
    /// machine that says it is sent one; one that does not say it is told to
    /// update, with nothing sent.
    #[tokio::test]
    async fn a_sign_in_at_a_terminal_survives_the_handshake() {
        use pill_proto::integrations_exec::{IntegrationAnswer, IntegrationOp, IntegrationResult, IntegrationRunSpec, OwnerStep, INTEGRATION_EXEC_FEATURE, INTEGRATION_OWNER_STEP_STREAM_FEATURE, INTEGRATION_OWNER_STEP_TERMINAL_FEATURE};
        use pill_proto::wire::NodeFrame;
        let dir = std::env::temp_dir().join(format!("pill-files-owner-step-terminal-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let keys = Keys::open_with_key(&dir.join("keys.db"), &dir.join("local.key"), Kek::random().unwrap()).unwrap();
        let node: NodeId = pill_proto::IdGen::new().id(1);
        let row: pill_proto::Node = serde_json::from_value(serde_json::json!({ "id": node, "name": "studio", "public_key": "", "rev": pill_proto::Revision::ZERO, "created_rev": pill_proto::Revision::ZERO })).unwrap();
        keys.mirror(&[row], &[]);
        let outbox = Outbox::default();
        let files = Files::new(outbox.clone(), Arc::new(keys));
        let (line, mut sent) = outbox.line();
        files.note_agent_managed(&node, None);
        outbox.put(&node, 1, line);
        let run = IntegrationRunSpec { integration_id: "uber".into(), profile: "personal".into(), program: "uber".into(), argv: vec!["login".into()], terminal: true, ..IntegrationRunSpec::default() };
        let start = IntegrationOp::OwnerStepStart { session_id: "ostep_1".into(), run, step: OwnerStep::Login, timeout_ms: 900_000, stdin_pipe: false };
        assert!(start.needs_owner_step_terminal_feature());

        // A hello without it: told to update, nothing sent.
        let without = pill_proto::version::intersect_features(&pill_proto::wire::known_features(), &[INTEGRATION_EXEC_FEATURE, INTEGRATION_OWNER_STEP_STREAM_FEATURE]);
        files.note_features(&node, &without, false);
        assert!(!files.runs_owner_step_at_a_terminal(&node));
        let why = files.integration(&node, start.clone(), Duration::from_secs(5)).await.expect_err("never sent to a machine from before");
        assert_eq!(why, "studio runs a Pill from before sign-ins that open their own window: update Pill on that machine, then try again");
        assert!(sent.try_recv().is_err(), "nothing went to the machine");

        // A hello that says it, as a current macOS or Linux node does: kept
        // through the hub's intersection, and the sign-in goes.
        let said = [INTEGRATION_EXEC_FEATURE, INTEGRATION_OWNER_STEP_STREAM_FEATURE, INTEGRATION_OWNER_STEP_TERMINAL_FEATURE];
        let negotiated = pill_proto::version::intersect_features(&pill_proto::wire::known_features(), &said);
        assert!(negotiated.iter().any(|feature| feature == INTEGRATION_OWNER_STEP_TERMINAL_FEATURE), "{negotiated:?}");
        files.note_features(&node, &negotiated, false);
        assert!(files.runs_owner_step_at_a_terminal(&node));
        let asked = files.integration(&node, start, Duration::from_secs(5));
        let answer = async {
            let HubFrame::Integration(order) = next_order(&mut sent).await else { panic!("not an integration order") };
            assert!(matches!(&order.op, IntegrationOp::OwnerStepStart { session_id, run, .. } if session_id == "ostep_1" && run.terminal));
            files.answered(&node, NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id, result: IntegrationResult::OwnerStepStarted { session_id: "ostep_1".into() } }));
        };
        let (got, ()) = tokio::time::timeout(Duration::from_secs(5), async { tokio::join!(asked, answer) }).await.expect("answered");
        assert!(matches!(got, Ok(IntegrationResult::OwnerStepStarted { .. })), "{got:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A run with its own standard input goes only to a machine that says it
    /// pipes one (`integration_exec_stdin`): an older one is told to update,
    /// with nothing sent; a run without one still goes to it; once it says
    /// it, the input goes whole.
    #[tokio::test]
    async fn a_run_with_its_own_input_goes_only_to_a_machine_that_pipes_it() {
        use pill_proto::integrations_exec::{IntegrationAnswer, IntegrationOp, IntegrationResult, IntegrationRunSpec, INTEGRATION_EXEC_FEATURE, INTEGRATION_EXEC_STDIN_FEATURE};
        use pill_proto::wire::NodeFrame;
        let dir = std::env::temp_dir().join(format!("pill-files-exec-stdin-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let keys = Keys::open_with_key(&dir.join("keys.db"), &dir.join("local.key"), Kek::random().unwrap()).unwrap();
        let node: NodeId = pill_proto::IdGen::new().id(1);
        let row: pill_proto::Node = serde_json::from_value(serde_json::json!({ "id": node, "name": "studio", "public_key": "", "rev": pill_proto::Revision::ZERO, "created_rev": pill_proto::Revision::ZERO })).unwrap();
        keys.mirror(&[row], &[]);
        let outbox = Outbox::default();
        let files = Files::new(outbox.clone(), Arc::new(keys));
        let (line, mut sent) = outbox.line();
        files.note_agent_managed(&node, None);
        outbox.put(&node, 1, line);
        let run = IntegrationRunSpec { integration_id: "github".into(), profile: "default".into(), program: "gh".into(), argv: vec!["api".into(), "graphql".into(), "--input".into(), "-".into()], ..IntegrationRunSpec::default() };
        let piped = IntegrationOp::Exec { run: run.clone(), timeout_ms: 1_000, max_output_bytes: 1_024, stdin: Some("{\"query\":\"{viewer{login}}\"}".into()), raw_stdout: false, ephemeral_secrets: Default::default(), input_files: Vec::new(), input_spool: None };
        let plain = IntegrationOp::Exec { run, timeout_ms: 1_000, max_output_bytes: 1_024, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default(), input_files: Vec::new(), input_spool: None };

        let older = [INTEGRATION_EXEC_FEATURE.to_owned()];
        files.note_features(&node, &older, false);
        assert!(!files.runs_integration_exec_stdin(&node));
        let why = files.integration(&node, piped.clone(), Duration::from_secs(5)).await.expect_err("never sent to a machine from before");
        assert_eq!(why, "studio runs a pill.dev from before integration stdin piping: update pill.dev on that machine, then retry");
        assert!(!why.contains("viewer"), "the input is never in what is said");
        assert!(sent.try_recv().is_err(), "nothing went to the machine");
        // A run without its own input still goes to it.
        let asked = files.integration(&node, plain.clone(), Duration::from_secs(5));
        let answer = async {
            let HubFrame::Integration(order) = next_order(&mut sent).await else { panic!("not an integration order") };
            assert!(matches!(&order.op, IntegrationOp::Exec { stdin: None, .. }));
            files.answered(&node, NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id, result: IntegrationResult::Unknown }));
        };
        let (got, ()) = tokio::time::timeout(Duration::from_secs(5), async { tokio::join!(asked, answer) }).await.expect("answered");
        assert!(got.is_ok(), "{got:?}");

        let newer = [INTEGRATION_EXEC_FEATURE.to_owned(), INTEGRATION_EXEC_STDIN_FEATURE.to_owned()];
        files.note_features(&node, &newer, false);
        assert!(files.runs_integration_exec_stdin(&node));
        let asked = files.integration(&node, piped.clone(), Duration::from_secs(5));
        let answer = async {
            let HubFrame::Integration(order) = next_order(&mut sent).await else { panic!("not an integration order") };
            assert!(matches!(&order.op, IntegrationOp::Exec { stdin: Some(input), .. } if input == "{\"query\":\"{viewer{login}}\"}"));
            files.answered(&node, NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id, result: IntegrationResult::Unknown }));
        };
        let (got, ()) = tokio::time::timeout(Duration::from_secs(5), async { tokio::join!(asked, answer) }).await.expect("answered");
        assert!(got.is_ok(), "{got:?}");
        // Forgotten with the node: a link that dials again says it again.
        files.forget_node(&node);
        assert!(!files.runs_integration_exec_stdin(&node));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A run whose output goes to a file (`output_file`) goes only to a
    /// machine that says it gives back bytes (`integration_exec_output_file`):
    /// an older one is told to update, with nothing sent. A cloud sandbox's
    /// link that saves files is kept apart for `output_file` alone: the
    /// hub's saves on the owner's machines still take nothing from it.
    #[tokio::test]
    async fn a_run_written_to_a_file_goes_only_to_a_machine_that_gives_bytes() {
        use pill_proto::integrations_exec::{IntegrationAnswer, IntegrationOp, IntegrationResult, IntegrationRunSpec, INTEGRATION_EXEC_FEATURE, INTEGRATION_EXEC_OUTPUT_FILE_FEATURE};
        use pill_proto::wire::{NodeFrame, FILE_WRITE_FEATURE};
        let dir = std::env::temp_dir().join(format!("pill-files-exec-output-file-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let keys = Keys::open_with_key(&dir.join("keys.db"), &dir.join("local.key"), Kek::random().unwrap()).unwrap();
        let node: NodeId = pill_proto::IdGen::new().id(1);
        let row: pill_proto::Node = serde_json::from_value(serde_json::json!({ "id": node, "name": "studio", "public_key": "", "rev": pill_proto::Revision::ZERO, "created_rev": pill_proto::Revision::ZERO })).unwrap();
        keys.mirror(&[row], &[]);
        let outbox = Outbox::default();
        let files = Files::new(outbox.clone(), Arc::new(keys));
        let (line, mut sent) = outbox.line();
        files.note_agent_managed(&node, None);
        outbox.put(&node, 1, line);
        let run = IntegrationRunSpec { integration_id: "github".into(), profile: "default".into(), program: "gh".into(), argv: vec!["api".into(), "repos/o/r/tarball".into()], ..IntegrationRunSpec::default() };
        let raw = IntegrationOp::Exec { run, timeout_ms: 1_000, max_output_bytes: 1_024, stdin: None, raw_stdout: true, ephemeral_secrets: Default::default(), input_files: Vec::new(), input_spool: None };
        assert!(raw.needs_exec_output_file_feature());

        let older = [INTEGRATION_EXEC_FEATURE.to_owned(), FILE_WRITE_FEATURE.to_owned()];
        files.note_features(&node, &older, false);
        assert!(!files.runs_integration_exec_output_file(&node));
        let why = files.integration(&node, raw.clone(), Duration::from_secs(5)).await.expect_err("never sent to a machine from before");
        assert_eq!(why, "studio runs a pill.dev from before integration output files: update pill.dev on that machine, then retry");
        assert!(sent.try_recv().is_err(), "nothing went to the machine");
        // An owner's machine that saves files: the hub's saves take it, and
        // it is never a sandbox's for `output_file`.
        assert!(files.write.saves_files(&node) && !files.sandbox_saves_files(&node));

        let newer = [INTEGRATION_EXEC_FEATURE.to_owned(), INTEGRATION_EXEC_OUTPUT_FILE_FEATURE.to_owned()];
        files.note_features(&node, &newer, false);
        assert!(files.runs_integration_exec_output_file(&node));
        let asked = files.integration(&node, raw.clone(), Duration::from_secs(5));
        let answer = async {
            let HubFrame::Integration(order) = next_order(&mut sent).await else { panic!("not an integration order") };
            assert!(matches!(&order.op, IntegrationOp::Exec { raw_stdout: true, .. }));
            files.answered(&node, NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id, result: IntegrationResult::Unknown }));
        };
        let (got, ()) = tokio::time::timeout(Duration::from_secs(5), async { tokio::join!(asked, answer) }).await.expect("answered");
        assert!(got.is_ok(), "{got:?}");

        // A cloud sandbox's link that saves files: kept for `output_file`
        // alone; the hub's saves on the owner's machines take nothing from it.
        let link = [INTEGRATION_EXEC_FEATURE.to_owned(), INTEGRATION_EXEC_OUTPUT_FILE_FEATURE.to_owned(), FILE_WRITE_FEATURE.to_owned()];
        files.note_features(&node, &link, true);
        assert!(files.sandbox_saves_files(&node));
        assert!(!files.write.saves_files(&node), "a sandbox's link saves nothing on the owner's machines");
        // A sandbox's link that does not say it: none.
        files.note_features(&node, &newer, true);
        assert!(!files.sandbox_saves_files(&node));
        files.note_features(&node, &link, true);
        // Forgotten with the node: a link that dials again says it again.
        files.forget_node(&node);
        assert!(!files.runs_integration_exec_output_file(&node) && !files.sandbox_saves_files(&node));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// More than 8 MiB of a run's output, or a piece of one kept, is asked
    /// only of a machine that says it gives it back so
    /// (`integration_exec_output_file_stream`): one that gives back bytes
    /// alone still runs with 8 MiB, and is told to update for more, with
    /// nothing sent.
    #[tokio::test]
    async fn a_large_output_is_asked_only_of_a_machine_that_streams_it() {
        use pill_proto::integrations_exec::{IntegrationOp, IntegrationRunSpec, EXEC_OUTPUT_FILE_INLINE_MOST, INTEGRATION_EXEC_FEATURE, INTEGRATION_EXEC_OUTPUT_FILE_FEATURE, INTEGRATION_EXEC_OUTPUT_FILE_STREAM_FEATURE};
        let dir = std::env::temp_dir().join(format!("pill-files-exec-output-stream-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let keys = Keys::open_with_key(&dir.join("keys.db"), &dir.join("local.key"), Kek::random().unwrap()).unwrap();
        let node: NodeId = pill_proto::IdGen::new().id(1);
        let row: pill_proto::Node = serde_json::from_value(serde_json::json!({ "id": node, "name": "studio", "public_key": "", "rev": pill_proto::Revision::ZERO, "created_rev": pill_proto::Revision::ZERO })).unwrap();
        keys.mirror(&[row], &[]);
        let outbox = Outbox::default();
        let files = Files::new(outbox.clone(), Arc::new(keys));
        let (line, mut sent) = outbox.line();
        files.note_agent_managed(&node, None);
        outbox.put(&node, 1, line);
        let run = IntegrationRunSpec { integration_id: "github".into(), profile: "default".into(), program: "gh".into(), argv: vec!["api".into(), "user".into()], ..IntegrationRunSpec::default() };
        let raw = |max_output_bytes: usize| IntegrationOp::Exec { run: run.clone(), timeout_ms: 1_000, max_output_bytes, stdin: None, raw_stdout: true, ephemeral_secrets: Default::default(), input_files: Vec::new(), input_spool: None };
        let piece = IntegrationOp::ReadOutputPiece { token: "a".repeat(32), offset: 0, length: 1, release: false };

        let older = [INTEGRATION_EXEC_FEATURE.to_owned(), INTEGRATION_EXEC_OUTPUT_FILE_FEATURE.to_owned()];
        files.note_features(&node, &older, false);
        assert!(files.runs_integration_exec_output_file(&node) && !files.streams_integration_exec_output_file(&node));
        assert_eq!(files.integration_gates(&node, &raw(EXEC_OUTPUT_FILE_INLINE_MOST)), Ok(()));
        for op in [raw(EXEC_OUTPUT_FILE_INLINE_MOST + 1), piece.clone()] {
            let why = files.integration(&node, op, Duration::from_secs(5)).await.expect_err("never sent to a machine from before");
            assert_eq!(why, "studio runs a pill.dev from before large integration output files (over 8 MiB): update pill.dev on that machine, then retry");
        }
        assert!(sent.try_recv().is_err(), "nothing went to the machine");

        let newer = [INTEGRATION_EXEC_FEATURE.to_owned(), INTEGRATION_EXEC_OUTPUT_FILE_FEATURE.to_owned(), INTEGRATION_EXEC_OUTPUT_FILE_STREAM_FEATURE.to_owned()];
        files.note_features(&node, &newer, false);
        assert!(files.streams_integration_exec_output_file(&node));
        for op in [raw(EXEC_OUTPUT_FILE_INLINE_MOST + 1), piece] {
            assert_eq!(files.integration_gates(&node, &op), Ok(()));
        }
        files.forget_node(&node);
        assert!(!files.streams_integration_exec_output_file(&node));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A run given files, and files staged for one or let go of, go only to a
    /// machine that puts them in its folder (`integration_exec_input_files`):
    /// an older one is told to update, with nothing sent.
    #[tokio::test]
    async fn a_run_given_files_goes_only_to_a_machine_that_takes_them() {
        use pill_proto::integrations_exec::{ExecInputFile, IntegrationOp, IntegrationRunSpec, INTEGRATION_EXEC_FEATURE, INTEGRATION_EXEC_INPUT_FILES_FEATURE};
        let dir = std::env::temp_dir().join(format!("pill-files-exec-input-files-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let keys = Keys::open_with_key(&dir.join("keys.db"), &dir.join("local.key"), Kek::random().unwrap()).unwrap();
        let node: NodeId = pill_proto::IdGen::new().id(1);
        let row: pill_proto::Node = serde_json::from_value(serde_json::json!({ "id": node, "name": "studio", "public_key": "", "rev": pill_proto::Revision::ZERO, "created_rev": pill_proto::Revision::ZERO })).unwrap();
        keys.mirror(&[row], &[]);
        let outbox = Outbox::default();
        let files = Files::new(outbox.clone(), Arc::new(keys));
        files.note_agent_managed(&node, None);
        assert!(files.takes_input_files(&node).unwrap_err().contains("away"));
        let (line, mut sent) = outbox.line();
        outbox.put(&node, 1, line);
        let run = IntegrationRunSpec { integration_id: "cloudflare".into(), profile: "default".into(), program: "cf".into(), argv: vec!["deploy".into()], ..IntegrationRunSpec::default() };
        let exec = |input_files: Vec<ExecInputFile>, input_spool: Option<String>| IntegrationOp::Exec { run: run.clone(), timeout_ms: 1_000, max_output_bytes: 1_024, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default(), input_files, input_spool };
        let token = "a".repeat(32);
        let given = [
            exec(vec![ExecInputFile { path: "a".into(), base64: String::new() }], None),
            exec(Vec::new(), Some(token.clone())),
            IntegrationOp::StageInputPiece { token: None, path: "a".into(), offset: 0, base64: String::new(), last: true, sha256: Some("0".repeat(64)) },
            IntegrationOp::ReleaseInputSpool { token },
        ];
        let said = "studio runs a pill.dev from before integration input files: update pill.dev on that machine, then retry";
        files.note_features(&node, &[INTEGRATION_EXEC_FEATURE.to_owned()], false);
        assert_eq!(files.takes_input_files(&node).unwrap_err(), said);
        for op in &given {
            assert_eq!(files.integration(&node, op.clone(), Duration::from_secs(5)).await.expect_err("never sent to a machine from before"), said);
        }
        assert_eq!(files.integration_gates(&node, &exec(Vec::new(), None)), Ok(()), "one given none runs there as before");
        assert!(sent.try_recv().is_err(), "nothing went to the machine");

        files.note_features(&node, &[INTEGRATION_EXEC_FEATURE.to_owned(), INTEGRATION_EXEC_INPUT_FILES_FEATURE.to_owned()], false);
        assert_eq!(files.takes_input_files(&node), Ok(()));
        for op in &given {
            assert_eq!(files.integration_gates(&node, op), Ok(()));
        }
        files.forget_node(&node);
        assert!(!files.runs_integration_exec_input_files(&node));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// One of the owner's plugin files is read only by a machine that says
    /// it can (`integration_custom_plugins`), never a cloud sandbox's link:
    /// an older one is told to update, with nothing sent.
    #[tokio::test]
    async fn a_plugin_file_is_read_only_by_a_machine_that_reads_one() {
        use pill_proto::integrations_exec::{IntegrationAnswer, IntegrationOp, IntegrationResult, INTEGRATION_CUSTOM_PLUGINS_FEATURE, INTEGRATION_EXEC_FEATURE};
        use pill_proto::wire::NodeFrame;
        let dir = std::env::temp_dir().join(format!("pill-files-custom-plugins-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let keys = Keys::open_with_key(&dir.join("keys.db"), &dir.join("local.key"), Kek::random().unwrap()).unwrap();
        let node: NodeId = pill_proto::IdGen::new().id(1);
        let row: pill_proto::Node = serde_json::from_value(serde_json::json!({ "id": node, "name": "studio", "public_key": "", "rev": pill_proto::Revision::ZERO, "created_rev": pill_proto::Revision::ZERO })).unwrap();
        keys.mirror(&[row], &[]);
        let outbox = Outbox::default();
        let files = Files::new(outbox.clone(), Arc::new(keys));
        let (line, mut sent) = outbox.line();
        files.note_agent_managed(&node, None);
        outbox.put(&node, 1, line);
        let check = || IntegrationOp::PluginCheck { file: "~/weatherdesk/pill-plugin.json".into() };

        let older = [INTEGRATION_EXEC_FEATURE.to_owned()];
        files.note_features(&node, &older, false);
        assert!(!files.reads_custom_plugins(&node));
        let why = files.integration(&node, check(), Duration::from_secs(5)).await.expect_err("never sent to a machine from before");
        assert!(why.contains("from before plugins of your own") && why.contains("update pill.dev on that machine"), "{why}");
        assert!(sent.try_recv().is_err(), "nothing went to the machine");

        // A sandbox's link that says it is still not one of the owner's machines.
        let newer: Vec<String> = older.iter().cloned().chain([INTEGRATION_CUSTOM_PLUGINS_FEATURE.to_owned()]).collect();
        files.note_features(&node, &newer, true);
        assert!(!files.reads_custom_plugins(&node), "a cloud sandbox holds none of the owner's plugin files");

        files.note_features(&node, &newer, false);
        assert!(files.reads_custom_plugins(&node));
        let asked = files.integration(&node, check(), Duration::from_secs(5));
        let answer = async {
            let HubFrame::Integration(order) = next_order(&mut sent).await else { panic!("not an integration order") };
            assert_eq!(order.op, IntegrationOp::PluginCheck { file: "~/weatherdesk/pill-plugin.json".into() });
            files.answered(&node, NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id, result: IntegrationResult::PluginChecked { manifest_json: "{}".into(), canonical_file: "/home/sam/weatherdesk/pill-plugin.json".into(), icon_svg: None } }));
        };
        let (got, ()) = tokio::time::timeout(Duration::from_secs(5), async { tokio::join!(asked, answer) }).await.expect("answered");
        assert!(matches!(got, Ok(IntegrationResult::PluginChecked { .. })), "{got:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An ask given up on before its answer, or one that cannot be sent,
    /// leaves nothing waiting: a late answer then goes nowhere.
    #[tokio::test]
    async fn an_ask_given_up_on_leaves_nothing_waiting() {
        let dir = std::env::temp_dir().join(format!("pill-files-waiting-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let keys = Keys::open_with_key(&dir.join("keys.db"), &dir.join("local.key"), Kek::random().unwrap()).unwrap();
        let outbox = Outbox::default();
        let files = Files::new(outbox.clone(), Arc::new(keys));
        let node: NodeId = pill_proto::IdGen::new().id(1);
        let order = |id: &str| HubFrame::ReadFile(ReadFile { id: id.into(), path: "/a".into(), ..ReadFile::default() });
        // No line to the node: refused at once, nothing kept.
        assert_eq!(files.ask(&node, "files-1".into(), order("files-1")).await.err().as_deref(), Some("the machine went away"));
        assert!(files.waiting().is_empty());
        // Sent, then given up on before any answer (as a losing ask of
        // several is dropped once another answers).
        let (line, mut sent) = outbox.line();
        files.note_agent_managed(&node, None);
        outbox.put(&node, 1, line);
        let given_up = tokio::time::timeout(Duration::from_millis(50), files.ask(&node, "files-2".into(), order("files-2"))).await;
        assert!(given_up.is_err(), "no answer came");
        assert!(sent.try_recv().is_ok(), "the order went out");
        assert!(files.waiting().is_empty(), "nothing waits for it any more");
        // Timed out on its own: nothing kept either.
        let timed_out = files.ask_within(&node, "files-3".into(), order("files-3"), Duration::from_millis(20)).await;
        assert_eq!(timed_out.err().as_deref(), Some("the machine did not answer"));
        assert!(files.waiting().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #39808: an ask bound to its connection ([`Files::ask_on_connection`])
    /// whose connection ends hears its machine went away at once, never
    /// after its whole wait as one it did not answer; an end of an older
    /// connection of the same machine leaves those bound to its newer one
    /// waiting, answered as ever.
    #[tokio::test]
    async fn an_ask_whose_connection_ended_hears_so_at_once() {
        let dir = std::env::temp_dir().join(format!("pill-files-conn-ended-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let keys = Keys::open_with_key(&dir.join("keys.db"), &dir.join("local.key"), Kek::random().unwrap()).unwrap();
        let outbox = Outbox::default();
        let files = Arc::new(Files::new(outbox.clone(), Arc::new(keys)));
        let node: NodeId = pill_proto::IdGen::new().id(1);
        let order = |id: &str| HubFrame::ReadFile(ReadFile { id: id.into(), path: "/a".into(), ..ReadFile::default() });
        let (line, mut sent) = outbox.line();
        files.note_agent_managed(&node, None);
        outbox.put(&node, 1, line);
        let asked = {
            let (files, node) = (files.clone(), node.clone());
            tokio::spawn(async move { files.ask_on_connection(&node, "files-1".into(), order("files-1")).await })
        };
        tokio::time::timeout(Duration::from_secs(5), async {
            while sent.try_recv().is_err() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("the order went out");
        assert_eq!(files.waiting().len(), 1);
        // Its machine dialled again: the ask on the newer connection waits
        // through the older one's end.
        let (newer, mut sent_newer) = outbox.line();
        outbox.put(&node, 2, newer);
        let waits = {
            let (files, node) = (files.clone(), node.clone());
            tokio::spawn(async move { files.ask_on_connection(&node, "files-2".into(), order("files-2")).await })
        };
        tokio::time::timeout(Duration::from_secs(5), async {
            while sent_newer.try_recv().is_err() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("the newer order went out");
        let started = std::time::Instant::now();
        files.connection_ended(&node, 1);
        let got = tokio::time::timeout(Duration::from_secs(2), asked).await.expect("heard at once, not after its wait").unwrap();
        assert_eq!(got.err().as_deref(), Some(MACHINE_WENT_AWAY));
        assert!(started.elapsed() < Duration::from_secs(2));
        assert_eq!(files.waiting().len(), 1, "the newer connection's ask still waits");
        files.answered(&node, pill_proto::wire::NodeFrame::FilePiece(pill_proto::wire::FilePiece { id: "files-2".into(), path: "/a".into(), ..Default::default() }));
        let got = tokio::time::timeout(Duration::from_secs(2), waits).await.expect("answered").unwrap();
        assert!(matches!(got, Ok(pill_proto::wire::NodeFrame::FilePiece(_))), "{got:?}");
        assert!(files.waiting().is_empty());
        // An ask after its connection ended, none in its place, is refused
        // at once, nothing kept.
        outbox.take(&node, 2);
        files.connection_ended(&node, 2);
        assert_eq!(files.ask_on_connection(&node, "files-3".into(), order("files-3")).await.err().as_deref(), Some(MACHINE_WENT_AWAY));
        assert!(files.waiting().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #39808 Review 1 P1-1: an ask not bound to its connection (a write,
    /// an action done once, a read whose answer its node holds across a
    /// reconnect) waits on through its connection's end and its machine
    /// dialling again, and is answered on the newer connection as ever.
    #[tokio::test]
    async fn an_ask_not_bound_to_its_connection_waits_through_a_reconnect() {
        let dir = std::env::temp_dir().join(format!("pill-files-conn-survives-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let keys = Keys::open_with_key(&dir.join("keys.db"), &dir.join("local.key"), Kek::random().unwrap()).unwrap();
        let outbox = Outbox::default();
        let files = Arc::new(Files::new(outbox.clone(), Arc::new(keys)));
        let node: NodeId = pill_proto::IdGen::new().id(1);
        let order = |id: &str| HubFrame::ReadFile(ReadFile { id: id.into(), path: "/a".into(), ..ReadFile::default() });
        let (line, mut sent) = outbox.line();
        files.note_agent_managed(&node, None);
        outbox.put(&node, 1, line);
        let asked = {
            let (files, node) = (files.clone(), node.clone());
            tokio::spawn(async move { files.ask_within(&node, "files-1".into(), order("files-1"), Duration::from_secs(30)).await })
        };
        tokio::time::timeout(Duration::from_secs(5), async {
            while sent.try_recv().is_err() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("the order went out");
        outbox.take(&node, 1);
        files.connection_ended(&node, 1);
        let (newer, _sent_newer) = outbox.line();
        outbox.put(&node, 2, newer);
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(!asked.is_finished(), "it waits on through the reconnect");
        assert_eq!(files.waiting().len(), 1);
        files.answered(&node, pill_proto::wire::NodeFrame::FilePiece(pill_proto::wire::FilePiece { id: "files-1".into(), path: "/a".into(), ..Default::default() }));
        let got = tokio::time::timeout(Duration::from_secs(2), asked).await.expect("answered").unwrap();
        assert!(matches!(got, Ok(pill_proto::wire::NodeFrame::FilePiece(_))), "{got:?}");
        assert!(files.waiting().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A member's own folder page or file piece with no thread, place or
    /// project, on a machine that reads unrestricted, never reads the
    /// record (here stopped: any read of it fails); on a machine from
    /// before, the record is read as before for the folders it is held to.
    #[tokio::test]
    async fn a_bare_member_read_on_a_machine_that_reads_unrestricted_skips_the_record() {
        use pill_proto::client::Wanted;
        use pill_proto::wire::{FilePiece, FolderPage, NodeFrame};
        use pill_sync::Read;
        let dir = std::env::temp_dir().join(format!("pill-files-bare-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let keys = Keys::open_with_key(&dir.join("keys.db"), &dir.join("local.key"), Kek::random().unwrap()).unwrap();
        let node: NodeId = pill_proto::IdGen::new().id(1);
        let row: pill_proto::Node = serde_json::from_value(serde_json::json!({ "id": node, "name": "studio", "public_key": "", "rev": pill_proto::Revision::ZERO, "created_rev": pill_proto::Revision::ZERO })).unwrap();
        keys.mirror(&[row], &[]);
        let outbox = Outbox::default();
        let files = Files::new(outbox.clone(), Arc::new(keys));
        let (line, mut sent) = outbox.line();
        files.note_agent_managed(&node, None);
        outbox.put(&node, 1, line);
        let record = crate::record::Record::stopped();
        let folder = |node: Option<NodeId>| Wanted::Folder { node, place: None, project: None, path: "~".into(), after: None, limit: None };
        let piece = |node: Option<NodeId>| Wanted::File { node, place: None, project: None, path: "~/a.bin".into(), offset: 0, length: Some(4), thread: None };

        // A machine from before `files_v2`: the record is read, and here fails.
        files.note_features(&node, &[], false);
        assert!(files.read(&record, folder(Some(node.clone()))).await.is_err());
        assert!(sent.try_recv().is_err(), "nothing went to the machine");

        // One that reads unrestricted: straight to it, no folders named.
        files.note_features(&node, &[pill_proto::wire::FILES_V2_FEATURE.to_string()], false);
        for (wanted, is_folder) in [(folder(Some(node.clone())), true), (folder(None), true), (piece(Some(node.clone())), false), (piece(None), false)] {
            let asked = files.read(&record, wanted);
            let answer = async {
                let order = loop {
                    match sent.try_recv() {
                        Ok(crate::outbox::Out::Frame(text)) => break serde_json::from_str::<HubFrame>(&text).unwrap(),
                        _ => tokio::time::sleep(Duration::from_millis(5)).await,
                    }
                };
                match order {
                    HubFrame::ListFolder(list) => {
                        assert!(is_folder);
                        assert!(list.unrestricted && list.within.is_empty(), "{list:?}");
                        files.answered(&node, NodeFrame::FolderPage(FolderPage { id: list.id, path: "/home/a".into(), ..FolderPage::default() }));
                    }
                    HubFrame::ReadFile(read) => {
                        assert!(!is_folder);
                        assert!(read.unrestricted && read.within.is_empty() && read.thread.is_none(), "{read:?}");
                        files.answered(&node, NodeFrame::FilePiece(FilePiece { id: read.id, path: read.path, ..FilePiece::default() }));
                    }
                    other => panic!("{other:?}"),
                }
            };
            let (read, ()) = tokio::time::timeout(Duration::from_secs(5), async { tokio::join!(asked, answer) }).await.expect("answered");
            match read.expect("read without the record") {
                Read::Page(page) => assert!(is_folder && page.node.as_ref() == Some(&node)),
                Read::Piece(piece) => assert!(!is_folder && piece.node.as_ref() == Some(&node)),
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The next order sent down a line, waited for.
    async fn next_order(sent: &mut tokio::sync::mpsc::Receiver<crate::outbox::Out>) -> HubFrame {
        loop {
            match sent.try_recv() {
                Ok(crate::outbox::Out::Frame(text)) => return serde_json::from_str::<HubFrame>(&text).unwrap(),
                _ => tokio::time::sleep(Duration::from_millis(5)).await,
            }
        }
    }

    /// A member's read of a thread's file, answered by `studio`: the order
    /// it was sent there.
    async fn read_on(files: &Files, record: &crate::record::Record, wanted: pill_proto::client::Wanted, studio: &NodeId, sent: &mut tokio::sync::mpsc::Receiver<crate::outbox::Out>) -> ReadFile {
        use pill_proto::wire::{FilePiece, NodeFrame};
        let asked = files.read(record, wanted);
        let answer = async {
            let HubFrame::ReadFile(read) = next_order(sent).await else { panic!("not a file read") };
            files.answered(studio, NodeFrame::FilePiece(FilePiece { id: read.id.clone(), path: read.path.clone(), ..FilePiece::default() }));
            read
        };
        let (got, read) = tokio::time::timeout(Duration::from_secs(5), async { tokio::join!(asked, answer) }).await.expect("answered");
        let Ok(pill_sync::Read::Piece(piece)) = got else { panic!("{got:?}") };
        assert_eq!(piece.node.as_ref(), Some(studio));
        read
    }

    /// A read that names a place or a thread still reads the record, on a
    /// machine that reads unrestricted too (here stopped: it fails, and
    /// nothing goes to the machine).
    #[tokio::test]
    async fn a_read_naming_a_place_or_a_thread_reads_the_record_on_any_machine() {
        use pill_proto::client::Wanted;
        let dir = std::env::temp_dir().join(format!("pill-files-named-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let keys = Keys::open_with_key(&dir.join("keys.db"), &dir.join("local.key"), Kek::random().unwrap()).unwrap();
        let node: NodeId = pill_proto::IdGen::new().id(1);
        let row: pill_proto::Node = serde_json::from_value(serde_json::json!({ "id": node, "name": "studio", "public_key": "", "rev": pill_proto::Revision::ZERO, "created_rev": pill_proto::Revision::ZERO })).unwrap();
        keys.mirror(&[row], &[]);
        let outbox = Outbox::default();
        let files = Files::new(outbox.clone(), Arc::new(keys));
        let (line, mut sent) = outbox.line();
        files.note_agent_managed(&node, None);
        outbox.put(&node, 1, line);
        files.note_features(&node, &[pill_proto::wire::FILES_V2_FEATURE.to_string()], false);
        let record = crate::record::Record::stopped();
        let place: pill_proto::PlaceId = pill_proto::IdGen::new().id(2);
        let thread: pill_proto::ThreadId = pill_proto::IdGen::new().id(3);
        for wanted in [
            Wanted::Folder { node: Some(node.clone()), place: Some(place.clone()), project: None, path: "~".into(), after: None, limit: None },
            Wanted::File { node: None, place: Some(place.clone()), project: None, path: "~/a.bin".into(), offset: 0, length: Some(4), thread: None },
            Wanted::File { node: Some(node.clone()), place: None, project: None, path: "a.bin".into(), offset: 0, length: Some(4), thread: Some(thread.clone()) },
            Wanted::File { node: None, place: None, project: None, path: "a.bin".into(), offset: 4, length: Some(4), thread: Some(thread.clone()) },
        ] {
            assert!(files.read(&record, wanted.clone()).await.is_err(), "{wanted:?}");
            assert!(sent.try_recv().is_err(), "nothing went to the machine: {wanted:?}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A thread's look-up is kept for its time, then looked up again; at
    /// the most kept, the expired go first, then the oldest.
    #[test]
    fn a_threads_lookup_is_kept_for_its_time_and_the_oldest_goes_at_the_most() {
        use super::{Looked, LookedCache, LookedKey, LOOKED_CACHE_CAP, LOOKED_CACHE_TTL};
        use std::time::Instant;
        let mut ids = pill_proto::IdGen::new();
        let looked = |folder: &str| Looked { folder: Some(folder.into()), ..Looked::default() };
        let keys: Vec<LookedKey> = (0..LOOKED_CACHE_CAP + 3).map(|n| (ids.id(n as pill_proto::Millis + 1), None, None)).collect();
        let start = Instant::now();
        let mut cache = LookedCache::default();
        let first = keys[0].clone();
        cache.put(first.clone(), looked("/a"), start);
        // Within its time: the same look-up, however often asked.
        for later in [Duration::ZERO, Duration::from_secs(1), LOOKED_CACHE_TTL - Duration::from_millis(1)] {
            assert_eq!(cache.get(&first, start + later).and_then(|l| l.folder).as_deref(), Some("/a"));
        }
        // Its time out: looked up again, and the fresh one kept.
        assert!(cache.get(&first, start + LOOKED_CACHE_TTL).is_none());
        cache.put(first.clone(), looked("/b"), start + LOOKED_CACHE_TTL);
        assert_eq!(cache.get(&first, start + LOOKED_CACHE_TTL).and_then(|l| l.folder).as_deref(), Some("/b"));
        // Another place or project named is another look-up.
        let elsewhere: LookedKey = (first.0.clone(), Some(ids.id(9)), None);
        assert!(cache.get(&elsewhere, start + LOOKED_CACHE_TTL).is_none());
        // Forgotten: looked up again at once.
        cache.forget(&first);
        assert!(cache.get(&first, start + LOOKED_CACHE_TTL).is_none());
        // Full: the oldest goes for a new one; the expired go before it.
        let mut cache = LookedCache::default();
        for (n, key) in keys.iter().take(LOOKED_CACHE_CAP).enumerate() {
            cache.put(key.clone(), looked("/f"), start + Duration::from_millis(n as u64));
        }
        assert_eq!(cache.len(), LOOKED_CACHE_CAP);
        let at = start + Duration::from_millis(LOOKED_CACHE_CAP as u64);
        let (newer, latest) = (keys[LOOKED_CACHE_CAP].clone(), keys[LOOKED_CACHE_CAP + 1].clone());
        cache.put(newer.clone(), looked("/new"), at);
        assert_eq!(cache.len(), LOOKED_CACHE_CAP);
        assert!(cache.get(&keys[0], at).is_none(), "the oldest went");
        assert!(cache.get(&keys[1], at).is_some() && cache.get(&newer, at).is_some());
        cache.put(latest, looked("/late"), start + LOOKED_CACHE_TTL + Duration::from_secs(1));
        assert_eq!(cache.len(), 1, "every expired one went first");
    }

    /// A thread's file read again within the look-up's time is routed by
    /// the one kept, the record not read (here stopped for the second);
    /// once a read fails, the look-up is forgotten and the next reads the
    /// record again.
    #[tokio::test]
    async fn a_threads_lookup_is_kept_until_a_read_by_it_fails() {
        use pill_proto::client::Wanted;
        use pill_proto::command::{PlaceAdd, ThreadCreate};
        use pill_proto::wire::{FilePiece, NodeFrame};
        use pill_proto::{Command, Envelope, Output};
        let dir = std::env::temp_dir().join(format!("pill-files-looked-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::clock::ManualClock::at(1_800_000_000_000));
        let path = dir.join("record.db");
        let owner = crate::record::init(&path, "A workspace", "Its owner", clock.as_ref()).unwrap();
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let grouping = crate::transcripts::Grouping { every: Duration::from_millis(5), most: 1_000, backlog: 10_000 };
        let transcripts = crate::transcripts::Transcripts::open(&dir.join("transcripts.db"), grouping, Outbox::with_bound(64), tx.clone()).unwrap();
        let record = crate::record::Record::open(&path, transcripts.said().unwrap(), clock, tx, false, pill_proto::DEFAULT_REGISTRY_NUDGE_MS, pill_record::DEFAULT_BOARD_SWEEP_MS).unwrap();
        let member = |id: &str, command: Command| Envelope::new(id, pill_proto::Actor::Member { member: owner.clone() }, command);
        let place: pill_proto::PlaceId = pill_proto::IdGen::new().id(2);
        let add: PlaceAdd = serde_json::from_value(serde_json::json!({ "id": place, "name": "studio", "where": "away", "at_once": 1, "when_full": { "then": "queue" } })).unwrap();
        record.apply(member("place", Command::PlaceAdd(add))).await.unwrap();
        let create: ThreadCreate = serde_json::from_value(serde_json::json!({ "title": "Cut", "place": place, "paths": ["/srv/cut"], "folder": "/srv/cut/work" })).unwrap();
        let made = record.apply(member("thread", Command::ThreadCreate(create))).await.unwrap();
        let Output::Created { row } = made.output else { panic!("{:?}", made.output) };
        let thread: pill_proto::ThreadId = row.id.parse().unwrap();

        let keys = Keys::open_with_key(&dir.join("keys.db"), &dir.join("local.key"), Kek::random().unwrap()).unwrap();
        let studio: NodeId = pill_proto::IdGen::new().id(4);
        let node = serde_json::from_value::<pill_proto::Node>(serde_json::json!({ "id": studio, "name": "studio", "public_key": "", "rev": pill_proto::Revision::ZERO, "created_rev": pill_proto::Revision::ZERO })).unwrap();
        keys.mirror(&[node], &[]);
        let outbox = Outbox::default();
        let files = Files::new(outbox.clone(), Arc::new(keys));
        let (line, mut sent) = outbox.line();
        files.note_agent_managed(&studio, None);
        outbox.put(&studio, 1, line);
        files.note_features(&studio, &[pill_proto::wire::FILES_V2_FEATURE.to_string()], false);
        let wanted = |offset: u64| Wanted::File { node: None, place: None, project: None, path: "shot.png".into(), offset, length: Some(4), thread: Some(thread.clone()) };

        // The first read looks the thread up; the next, of another image
        // or piece, is routed by what was kept.
        let read = read_on(&files, &record, wanted(0), &studio, &mut sent).await;
        assert_eq!(read.path, "/srv/cut/work/shot.png");
        assert_eq!(files.looked().len(), 1);
        let stopped = crate::record::Record::stopped();
        let read = read_on(&files, &stopped, wanted(0), &studio, &mut sent).await;
        assert_eq!(read.path, "/srv/cut/work/shot.png", "routed by the look-up kept");

        // A read that fails forgets it: the next looks again (and here,
        // the record stopped, fails with nothing sent).
        let asked = files.read(&stopped, wanted(0));
        let answer = async {
            let HubFrame::ReadFile(read) = next_order(&mut sent).await else { panic!("not a file read") };
            files.answered(&studio, NodeFrame::FilePiece(FilePiece { id: read.id, path: read.path, error: Some("not found".into()), ..FilePiece::default() }));
        };
        let (got, ()) = tokio::time::timeout(Duration::from_secs(5), async { tokio::join!(asked, answer) }).await.expect("answered");
        let Ok(pill_sync::Read::Piece(piece)) = got else { panic!("{got:?}") };
        assert!(piece.error.is_some());
        assert_eq!(files.looked().len(), 0, "forgotten once its read failed");
        assert!(files.read(&stopped, wanted(0)).await.is_err(), "looked up again");
        assert!(sent.try_recv().is_err(), "nothing went to the machine");
        // A look-up that fails is never kept.
        assert_eq!(files.looked().len(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An agent's read, or a node's volumes, naming no place never read
    /// the record (here stopped: any read of it fails); one naming a place
    /// still does.
    #[tokio::test]
    async fn an_agent_read_naming_no_place_skips_the_record() {
        use pill_proto::wire::{FilePiece, NodeFrame};
        let dir = std::env::temp_dir().join(format!("pill-files-agent-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let keys = Keys::open_with_key(&dir.join("keys.db"), &dir.join("local.key"), Kek::random().unwrap()).unwrap();
        let node: NodeId = pill_proto::IdGen::new().id(1);
        let row: pill_proto::Node = serde_json::from_value(serde_json::json!({ "id": node, "name": "studio", "public_key": "", "rev": pill_proto::Revision::ZERO, "created_rev": pill_proto::Revision::ZERO })).unwrap();
        keys.mirror(&[row], &[]);
        let outbox = Outbox::default();
        let files = Files::new(outbox.clone(), Arc::new(keys));
        let (line, mut sent) = outbox.line();
        files.note_agent_managed(&node, None);
        outbox.put(&node, 1, line);
        let record = crate::record::Record::stopped();
        let place: pill_proto::PlaceId = pill_proto::IdGen::new().id(2);

        assert_eq!(files.node_of(&record, &pill_proto::Actor::Hub, &crate::registry::Machines::Any, Some("studio"), None, super::HostOp::Volumes, &[]).await.as_ref(), Ok(&node));
        assert_eq!(files.node_of(&record, &pill_proto::Actor::Hub, &crate::registry::Machines::Any, None, None, super::HostOp::Volumes, &[]).await.as_ref(), Ok(&node), "the one connected");
        assert!(files.node_of(&record, &pill_proto::Actor::Hub, &crate::registry::Machines::Any, Some("studio"), Some(&place), super::HostOp::Volumes, &[]).await.is_err(), "a place named is looked up");

        let asked = files.agent_read(&record, None, &pill_proto::Actor::Hub, "files.read_from_node", serde_json::json!({ "node": "studio", "path": "/srv/a.txt" }));
        let answer = async {
            let HubFrame::ReadFile(read) = next_order(&mut sent).await else { panic!("not a file read") };
            files.answered(&node, NodeFrame::FilePiece(FilePiece { id: read.id, path: read.path, ..FilePiece::default() }));
        };
        let (got, ()) = tokio::time::timeout(Duration::from_secs(5), async { tokio::join!(asked, answer) }).await.expect("answered");
        assert!(got.is_ok(), "{got:?}");
        let named = files.agent_read(&record, None, &pill_proto::Actor::Hub, "files.read_from_node", serde_json::json!({ "place": place, "path": "/srv/a.txt" })).await;
        assert!(named.is_err(), "a place named reads the record");
        assert!(sent.try_recv().is_err(), "nothing more went to the machine");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A thread's file: its place and the folder it works in come from the
    /// record either way. On machines that all read unrestricted no folder
    /// is named; with one from before `files_v2` among those it may go to,
    /// the thread's folders are named as before.
    #[tokio::test]
    async fn a_threads_file_names_its_folders_only_to_a_machine_from_before_files_v2() {
        use pill_proto::client::Wanted;
        use pill_proto::command::{PlaceAdd, ThreadCreate};
        use pill_proto::{Command, Envelope, Output};
        let dir = std::env::temp_dir().join(format!("pill-files-thread-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::clock::ManualClock::at(1_800_000_000_000));
        let path = dir.join("record.db");
        let owner = crate::record::init(&path, "A workspace", "Its owner", clock.as_ref()).unwrap();
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let grouping = crate::transcripts::Grouping { every: Duration::from_millis(5), most: 1_000, backlog: 10_000 };
        let transcripts = crate::transcripts::Transcripts::open(&dir.join("transcripts.db"), grouping, Outbox::with_bound(64), tx.clone()).unwrap();
        let record = crate::record::Record::open(&path, transcripts.said().unwrap(), clock, tx, false, pill_proto::DEFAULT_REGISTRY_NUDGE_MS, pill_record::DEFAULT_BOARD_SWEEP_MS).unwrap();
        let member = |id: &str, command: Command| Envelope::new(id, pill_proto::Actor::Member { member: owner.clone() }, command);
        let place: pill_proto::PlaceId = pill_proto::IdGen::new().id(2);
        let add: PlaceAdd = serde_json::from_value(serde_json::json!({ "id": place, "name": "studio", "where": "away", "at_once": 1, "when_full": { "then": "queue" } })).unwrap();
        record.apply(member("place", Command::PlaceAdd(add))).await.unwrap();
        let create: ThreadCreate = serde_json::from_value(serde_json::json!({ "title": "Cut", "place": place, "paths": ["/srv/cut"], "folder": "/srv/cut/work" })).unwrap();
        let made = record.apply(member("thread", Command::ThreadCreate(create))).await.unwrap();
        let Output::Created { row } = made.output else { panic!("{:?}", made.output) };
        let thread: pill_proto::ThreadId = row.id.parse().unwrap();

        let keys = Keys::open_with_key(&dir.join("keys.db"), &dir.join("local.key"), Kek::random().unwrap()).unwrap();
        let (studio, other): (NodeId, NodeId) = (pill_proto::IdGen::new().id(4), pill_proto::IdGen::new().id(5));
        let node = |id: &NodeId, name: &str| serde_json::from_value::<pill_proto::Node>(serde_json::json!({ "id": id, "name": name, "public_key": "", "rev": pill_proto::Revision::ZERO, "created_rev": pill_proto::Revision::ZERO })).unwrap();
        keys.mirror(&[node(&studio, "studio"), node(&other, "laptop")], &[]);
        let outbox = Outbox::default();
        let files = Files::new(outbox.clone(), Arc::new(keys));
        let (line, mut sent) = outbox.line();
        files.note_agent_managed(&studio, None);
        outbox.put(&studio, 1, line);
        let wanted = || Wanted::File { node: None, place: None, project: None, path: "notes.txt".into(), offset: 0, length: Some(4), thread: Some(thread.clone()) };
        // The place's machine reads unrestricted, and is the only one: no folders named.
        files.note_features(&studio, &[pill_proto::wire::FILES_V2_FEATURE.to_string()], false);
        let read = read_on(&files, &record, wanted(), &studio, &mut sent).await;
        assert_eq!(read.path, "/srv/cut/work/notes.txt", "in the folder the record says it works in");
        assert!(read.unrestricted && read.within.is_empty() && read.thread.as_ref() == Some(&thread), "{read:?}");

        // The same machine from before `files_v2`: the thread's folders are named.
        files.note_features(&studio, &[], false);
        let read = read_on(&files, &record, wanted(), &studio, &mut sent).await;
        assert_eq!(read.path, "/srv/cut/work/notes.txt");
        assert!(read.unrestricted && read.within.contains(&"/srv/cut".to_owned()), "{read:?}");

        // Unrestricted again, but another machine from before is connected,
        // which the file is looked for on next: named as before.
        files.note_features(&studio, &[pill_proto::wire::FILES_V2_FEATURE.to_string()], false);
        let (line, _other_sent) = outbox.line();
        files.note_agent_managed(&other, None);
        outbox.put(&other, 1, line);
        files.note_features(&other, &[], false);
        let read = read_on(&files, &record, wanted(), &studio, &mut sent).await;
        assert!(read.within.contains(&"/srv/cut".to_owned()), "{read:?}");
        // Both reading unrestricted: none named again.
        files.note_features(&other, &[pill_proto::wire::FILES_V2_FEATURE.to_string()], false);
        let read = read_on(&files, &record, wanted(), &studio, &mut sent).await;
        assert!(read.within.is_empty(), "{read:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod agent_path_tests {
    use super::{agent_path, is_host};

    /// Any folder may be named, Pill's state and secrets included; only a
    /// path that is empty, climbs out or is more than one line is refused.
    #[test]
    fn an_agent_names_any_full_path_but_none_that_climbs_out() {
        for fine in ["/", "~", "~/.pill", "~/.pill/node/threads/thr_01JD0000000000000000000002/x", "/etc/hosts", "/Users/ana", "/Volumes/External", "~/.ssh", " /srv/a ", "file:///srv/a"] {
            assert_eq!(agent_path(fine).as_deref(), Ok(fine.trim()), "{fine}");
        }
        for bad in ["", "   ", "/srv/../etc", "..", "~/..", "file:///a/../b", "/a\\..\\b", "/a\nb", "/a\u{0}b", "/a\tb"] {
            assert!(agent_path(bad).is_err(), "{bad:?}");
        }
        assert!(agent_path(&format!("/{}", "a".repeat(5_000))).is_err());
        // `..` inside a name is no climb.
        assert!(agent_path("/srv/a..b/c").is_ok());
        // An address of this same machine is the path it names.
        for local in ["file://localhost/srv/a", " file://LocalHost/srv/a "] {
            assert_eq!(agent_path(local).as_deref(), Ok("/srv/a"), "{local}");
        }
        assert!(agent_path("file://localhost/srv/../etc").is_err());
        for (said, bare) in [("file:///srv/a", "/srv/a"), ("file://~/a", "~/a"), ("file://localhost/", "/"), ("file://localhosts/a", "localhosts/a"), ("file://att_1/a", "att_1/a"), (" /srv/a ", "/srv/a")] {
            assert_eq!(super::bare_path(said), bare, "{said}");
        }
    }

    #[test]
    fn the_hubs_machine_is_named_whole_or_short_in_any_case() {
        assert!(is_host("myserver.local", "myserver.local"));
        assert!(is_host("myserver.local", "MyServer"));
        assert!(is_host("MyServer", "myserver"));
        assert!(!is_host("myserver.local", "my"));
        assert!(!is_host("myserver.local", "myserver.lan"));
        assert!(!is_host("studio", "the edit suite"));
    }
}

#[cfg(test)]
mod hub_target_tests {
    use super::{hub_named, kept_look, kept_relative, read_kept, read_order, LineArgs, Order};
    use crate::keys::Paired;
    use pill_proto::NodeId;

    fn paired(id: &NodeId, name: &str, revoked: bool) -> Paired {
        Paired { id: id.clone(), name: name.into(), public_key: String::new(), revoked, paired_at: 0 }
    }

    /// A paired machine wins over the hub: by its id or name, `hub`
    /// included; the hub's machine name is the hub's only while no paired
    /// machine is that computer.
    #[test]
    fn a_paired_machine_is_named_before_the_hub_is() {
        let mut ids = pill_proto::IdGen::new();
        let (a, b, c): (NodeId, NodeId, NodeId) = (ids.id(1), ids.id(2), ids.id(3));
        let none: Vec<Paired> = Vec::new();
        assert!(hub_named(Some("hub"), &none, None));
        assert!(hub_named(Some(" HUB "), &none, Some("myserver.local")));
        assert!(!hub_named(None, &none, Some("myserver")));
        assert!(!hub_named(Some("  "), &none, Some("myserver")));
        // A machine paired as `hub`: that machine, never the hub's files.
        let named_hub = vec![paired(&a, "hub", false)];
        assert!(!hub_named(Some("hub"), &named_hub, None));
        assert!(!hub_named(Some(a.as_str()), &named_hub, None));
        // Revoked, it no longer stands in the way.
        assert!(hub_named(Some("hub"), &[paired(&a, "hub", true)], None));
        // The hub's machine name, whole or short, with no machine on it.
        let elsewhere = vec![paired(&b, "studio", false)];
        assert!(hub_named(Some("myserver"), &elsewhere, Some("myserver.local")));
        assert!(hub_named(Some("myserver.local"), &elsewhere, Some("myserver.local")));
        assert!(!hub_named(Some("studio"), &elsewhere, Some("myserver.local")));
        assert!(!hub_named(Some("my"), &elsewhere, Some("myserver.local")));
        // A node paired on the hub's own computer: its short name is that
        // node, never the hub's files; `hub` still is the hub.
        let on_hub = vec![paired(&c, "myserver.lan", false)];
        assert!(!hub_named(Some("myserver"), &on_hub, Some("myserver.local")));
        assert!(!hub_named(Some("myserver"), &on_hub, Some("myserver")));
        assert!(hub_named(Some("hub"), &on_hub, Some("myserver")));
        assert!(hub_named(Some("myserver"), &[paired(&c, "myserver.lan", true)], Some("myserver")));
    }

    fn read(uploads: &std::path::Path, path: &str) -> Result<serde_json::Value, String> {
        read_as(uploads, path, false)
    }

    fn list(uploads: &std::path::Path, path: &str) -> Result<serde_json::Value, String> {
        list_as(uploads, path, false)
    }

    /// A read by a caller that may call `attachment_file`, or not.
    fn read_as(uploads: &std::path::Path, path: &str, attachment_file: bool) -> Result<serde_json::Value, String> {
        read_kept(uploads, path, "r".into(), Order::Read { offset: 0, length: pill_proto::NODE_READ_MOST, lines: None }, attachment_file)
    }

    fn list_as(uploads: &std::path::Path, path: &str, attachment_file: bool) -> Result<serde_json::Value, String> {
        read_kept(uploads, path, "l".into(), Order::List { after: None, limit: pill_proto::NODE_LIST_MOST, tree: Default::default() }, attachment_file)
    }

    /// `node: "hub"` reads the hub's kept files and nothing else of its
    /// machine: not its keys, its record or its quarantine, not the
    /// system's, and not through a link out of its uploads.
    #[test]
    fn the_hub_reads_its_kept_files_alone() {
        let data = std::env::temp_dir().join(format!("pill-hub-kept-{}-{}", std::process::id(), line!()));
        let _ = std::fs::remove_dir_all(&data);
        let uploads = data.join("uploads");
        std::fs::create_dir_all(uploads.join("att_01")).unwrap();
        std::fs::create_dir_all(data.join("quarantine").join("att_02")).unwrap();
        std::fs::write(uploads.join("att_01").join("menu.txt"), "Soup.").unwrap();
        std::fs::write(uploads.join("att_01").join(".env"), "A=1").unwrap();
        for (name, body) in [("master.key", "MASTER"), ("keys.db", "KEYS"), ("record.sqlite3", "RECORD")] {
            std::fs::write(data.join(name), body).unwrap();
        }
        std::fs::write(data.join("quarantine").join("att_02").join("held.bin"), "HELD").unwrap();
        let root = std::fs::canonicalize(&uploads).unwrap();
        let at = |rest: &str| format!("{}/{rest}", root.display());
        let data_at = |rest: &str| format!("{}/{rest}", std::fs::canonicalize(&data).unwrap().display());

        // Its kept files: a folder, a file, an uploaded dot file.
        let page = list(&uploads, &at("att_01")).unwrap();
        let names: Vec<&str> = page["page"]["entries"].as_array().unwrap().iter().filter_map(|e| e["name"].as_str()).collect();
        assert_eq!(names, vec![".env", "menu.txt"], "{page}");
        assert_eq!(read(&uploads, &at("att_01/menu.txt")).unwrap()["piece"]["text"], "Soup.");
        // By lines too, as a machine's file is read (RF-1).
        std::fs::write(uploads.join("att_01").join("log.txt"), "one\ntwo\nthree\n").unwrap();
        let tail = read_kept(&uploads, &at("att_01/log.txt"), "r".into(), Order::Read { offset: 0, length: pill_proto::NODE_READ_MOST, lines: Some(LineArgs { start: None, end: None, tail: Some(2), numbers: None }) }, false).unwrap();
        assert_eq!(tail["piece"]["text"], "     2\ttwo\n     3\tthree\n", "{tail}");
        assert_eq!((tail["piece"]["start_line"].as_u64(), tail["piece"]["total_lines"].as_u64()), (Some(2), Some(3)));
        assert_eq!(read(&uploads, &format!("file://{}", at("att_01/.env"))).unwrap()["piece"]["text"], "A=1");
        assert!(list(&uploads, &root.display().to_string()).is_ok(), "the uploads folder itself");
        // A missing one inside, said so.
        assert!(read(&uploads, &at("att_01/gone.txt")).unwrap_err().contains("no such file among the hub's kept files"));

        // The rest of the hub's data, refused, never read.
        for outside in [data_at("master.key"), data_at("keys.db"), data_at("record.sqlite3"), data_at("quarantine/att_02/held.bin"), data_at("quarantine"), data_at(""), data_at("nope.txt"), "/".into(), "~".into(), "/etc/hosts".into()] {
            for said in [read(&uploads, &outside), list(&uploads, &outside)] {
                let why = said.expect_err(&outside);
                assert!(why.contains("is not inside the hub's kept files"), "{outside}: {why}");
                // The way on, said without naming where the hub keeps them.
                assert!(why.contains("name a connected machine instead of \"hub\""), "{outside}: {why}");
                assert!(!why.contains(&*root.to_string_lossy()), "{why}");
                for secret in ["MASTER", "KEYS", "RECORD", "HELD"] {
                    assert!(!why.contains(secret), "{why}");
                }
            }
        }
        // A thread's walled read ([`kept_look`]) refuses them in the same
        // words, the way on included (Hill-Climb 14D: `/` was refused bare).
        for outside in ["/".to_owned(), "~".to_owned(), "/etc/hosts".to_owned(), data_at("master.key"), data_at("quarantine")] {
            for (list, previews) in [(true, false), (false, false), (false, true)] {
                let Err(why) = kept_look(&uploads, &outside, list, previews, true) else { panic!("{outside} is not kept") };
                assert_eq!(why, read(&uploads, &outside).unwrap_err(), "{outside}");
                assert!(why.contains("is not inside the hub's kept files") && why.contains("(att_*)"), "{why}");
                assert!(why.contains("name a connected machine instead of \"hub\""), "{why}");
                assert!(!why.contains(&*root.to_string_lossy()), "{why}");
            }
        }
        #[cfg(target_os = "linux")]
        for proc in ["/proc/self/environ", "/proc/self/mem", "/proc/self/cwd/master.key"] {
            assert!(read(&uploads, proc).unwrap_err().contains("is not inside"), "{proc}");
        }
        // A link inside the uploads that leads out: refused, file or folder.
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(data.join("master.key"), uploads.join("att_01").join("key.txt")).unwrap();
            std::os::unix::fs::symlink(&data, uploads.join("att_01").join("up")).unwrap();
            assert!(read(&uploads, &at("att_01/key.txt")).unwrap_err().contains("is not inside"));
            assert!(read(&uploads, &at("att_01/up/master.key")).unwrap_err().contains("is not inside"));
            assert!(list(&uploads, &at("att_01/up")).unwrap_err().contains("is not inside"));
        }
        // A path that is not full, refused with the way on (Hill-Climb 15F).
        assert!(read(&uploads, "att_01/menu.txt").unwrap_err().contains("pass the full upload path as given in the message"));
        // No uploads folder yet: nothing kept.
        assert!(read(&data.join("none"), &at("att_01/menu.txt")).unwrap_err().contains("keeps no files yet"));
        let _ = std::fs::remove_dir_all(&data);
    }

    /// Hill-Climb 15F: a path that is not full, named to `node: "hub"`, is
    /// told the way on, for a member's read and a thread's walled one
    /// alike: an upload's full path from its message, or a machine. Decided
    /// from the words alone: the same whether the upload is there or not,
    /// whether the hub keeps any files yet or not, never resolving a bare
    /// `att_*`, never saying where the hub keeps them.
    #[test]
    fn a_path_not_full_named_to_the_hub_is_told_the_way_on_without_a_leak() {
        let data = std::env::temp_dir().join(format!("pill-hub-kept-{}-{}", std::process::id(), line!()));
        let _ = std::fs::remove_dir_all(&data);
        let uploads = data.join("uploads");
        let kept = "att_01JD0000000000000000000001";
        std::fs::create_dir_all(uploads.join(kept)).unwrap();
        std::fs::write(uploads.join(kept).join("menu.txt"), "Soup.").unwrap();
        let root = std::fs::canonicalize(&uploads).unwrap().to_string_lossy().into_owned();
        let data_text = data.to_string_lossy().into_owned();
        let none = data.join("none");
        // Every way a path is asked: a member's read and list, a thread's
        // look at a folder, a file and a preview, with uploads kept or none.
        let said_as = |path: &str, attachment_file: bool| -> Vec<String> {
            let mut said = Vec::new();
            for at in [&uploads, &none] {
                said.push(read_as(at, path, attachment_file).unwrap_err());
                said.push(list_as(at, path, attachment_file).unwrap_err());
                for (list, previews) in [(true, false), (false, false), (false, true)] {
                    let Err(why) = kept_look(at, path, list, previews, attachment_file) else { panic!("{path} is not full") };
                    said.push(why);
                }
            }
            said
        };
        let said = |path: &str| said_as(path, false);
        let no_leak = |why: &str| {
            assert!(!why.contains(&root) && !why.contains(&data_text) && !why.contains("pill-hub-kept"), "{why}");
            assert!(!why.contains("Soup."), "{why}");
        };
        let upload = format!("{kept}: node \"hub\" reads an upload only by its full path: pass the full upload path as given in the message, not an att_* name or attachments/ path");
        // An upload's name: kept, not kept, under `attachments/`, or that
        // folder itself; never resolved, the same words whether there.
        for path in [kept, "att_01JD0000000000000000000002", &format!("{kept}/menu.txt"), "attachments/att_01JD0000000000000000000001", "attachments", "./att_01JD0000000000000000000001", "file://att_01JD0000000000000000000001", ".\\att_01JD0000000000000000000001", ".//att_01JD0000000000000000000001", "ATT_01JD0000000000000000000001", "attachments\\att_01JD0000000000000000000001", "Attachments/att_01JD0000000000000000000001"] {
            let expected = upload.replacen(kept, path, 1);
            for why in said(path) {
                assert_eq!(why, expected, "{path}");
                assert!(!why.contains("attachment_file"), "{why}");
                no_leak(&why);
            }
            // Hill-Climb 18A: a caller that may call `attachment_file` is
            // pointed at it, in the same words otherwise.
            for why in said_as(path, true) {
                assert_eq!(why, format!("{expected}; for an att_* name use `attachment_file`"), "{path}");
                no_leak(&why);
            }
        }
        // There or not: the very same words.
        assert_eq!(said(kept)[0].replacen(kept, "X", 1), said("att_01JD0000000000000000000002")[0].replacen("att_01JD0000000000000000000002", "X", 1));
        // Anything else: no working folder; a machine for workspace files.
        for path in [".", "src/main.rs", "attachmentsx/a.txt", "menu.txt", "./attachmentsx", "../att_01JD0000000000000000000001"] {
            for why in said(path).into_iter().chain(said_as(path, true)) {
                assert_eq!(why, format!("{path}: node \"hub\" has no working directory and serves only uploads (att_*) by the full path given in a message; for workspace files, name a connected machine instead of \"hub\""), "{path}");
                no_leak(&why);
            }
        }
        // Hill-Climb 18A: the hub's own test of a path not full
        // ([`kept_relative`], which alone decides whether `attachment_file`
        // is looked up) agrees with every refusal above; and a full upload
        // path still reads, for a caller that may call `attachment_file` or
        // not.
        for path in [kept, "attachments/att_01JD0000000000000000000001", "file://att_01JD0000000000000000000001", ".", "src/main.rs"] {
            assert!(kept_relative(path), "{path}");
        }
        let full = uploads.join(kept).join("menu.txt").to_string_lossy().into_owned();
        assert!(!kept_relative(&full) && !kept_relative(&format!("file://{full}")) && !kept_relative("~/att_01JD0000000000000000000001"), "{full}");
        for attachment_file in [false, true] {
            let piece = read_as(&uploads, &full, attachment_file).unwrap();
            assert_eq!(piece["piece"]["text"], "Soup.", "{piece}");
        }
        // A machine's own read of a path not full is unchanged, word for word.
        for path in [".", "src/main.rs", kept] {
            let piece = pill_files::read_unrestricted(&read_order("r".into(), path.into(), 0, pill_proto::NODE_READ_MOST, None, None));
            assert_eq!(piece.error.as_deref(), Some(format!("{path}: name a full path, or one under ~").as_str()), "{path}");
        }
        let _ = std::fs::remove_dir_all(&data);
    }
}

#[cfg(test)]
mod in_folder_tests {
    use super::{in_folder, works_in};

    #[test]
    fn a_thread_working_in_a_whole_machine_home_or_secret_folder_is_not_let_read_it() {
        let me = pill_proto::ThreadId::parse("thr_01JD0000000000000000000001").unwrap();
        for broad in [
            "/",
            "~",
            "/Users/ana",
            "/home/ana",
            "/etc",
            "~/.ssh",
            "~/.pill/node",
            "~/.pill/node/threads",
            "~/.pill/node/threads/thr_01JD0000000000000000000002",
            "~/.pill/node/threads/thr_01JD0000000000000000000001/.ssh",
            "  ",
        ] {
            assert_eq!(works_in(Some(broad), &me), None, "{broad}");
        }
        assert_eq!(works_in(Some("~/work/film"), &me).as_deref(), Some("~/work/film"));
        assert_eq!(works_in(Some("/srv/work/film"), &me).as_deref(), Some("/srv/work/film"));
        // Its own folder in Pill's state is the one it works in.
        let own = "/Users/ana/.pill/node/threads/thr_01JD0000000000000000000001";
        assert_eq!(works_in(Some(own), &me).as_deref(), Some(own));
    }

    #[test]
    fn a_path_a_reply_names_is_in_the_folder_the_thread_works_in() {
        assert_eq!(in_folder("lamp.svg", "/w/t/"), "/w/t/lamp.svg");
        assert_eq!(in_folder("./out/lamp.svg", "/w/t"), "/w/t/out/lamp.svg");
        assert_eq!(in_folder("/abs/lamp.svg", "/w/t"), "/abs/lamp.svg");
        assert_eq!(in_folder("file:///abs/lamp.svg", "/w/t"), "/abs/lamp.svg");
        assert_eq!(in_folder("~/lamp.svg", "/w/t"), "~/lamp.svg");
    }
}

/// The folder a thread works in, as a place it may read: never a whole
/// machine, home or system folder, nor one that holds secrets, as no task's
/// path may be ([`pill_proto::task_paths_ok`]), but for its own folder in
/// Pill's state (`~/.pill/node/threads/<thread>`,
/// [`pill_proto::task_paths_ok_for`]).
pub(crate) fn works_in(folder: Option<&str>, thread: &ThreadId) -> Option<String> {
    let folder = folder.filter(|f| !f.trim().is_empty())?;
    pill_proto::task_paths_ok_for(&[folder.to_owned()], Some(thread.as_str())).ok()?.pop()
}

/// The threads whose own folders in Pill's state a thread may hold among
/// its paths: its own and its line's, as the record keeps them
/// ([`pill_record::workspace_lineage`]).
pub(crate) fn workspace_lineage(store: &SqliteStore, row: &Thread) -> Result<Vec<String>, pill_record::StoreError> {
    pill_record::workspace_lineage(row, |id| store.find::<Thread>(id.as_str()))
}

/// [`workspace_lineage`], held to the walls of sealed compartments: each
/// thread of its line but itself kept only while `row` still sees it
/// ([`pill_proto::sees_thread`]), so a line that was moved across a sealed
/// wall gives nothing of the far side's folders.
pub(crate) fn seen_workspace_lineage(store: &SqliteStore, row: &Thread) -> Result<Vec<String>, pill_record::StoreError> {
    let line = workspace_lineage(store, row)?;
    let mine = crate::reach::reaching(store, row)?;
    let mut seen: Vec<String> = Vec::with_capacity(line.len());
    for id in line {
        if id == row.id.as_str() {
            seen.push(id);
            continue;
        }
        let Ok(parsed) = ThreadId::parse(&id) else { continue };
        let Some(other) = store.find::<Thread>(parsed.as_str())? else { continue };
        if pill_proto::sees_thread(&mine, &crate::reach::reaching(store, &other)?) {
            seen.push(id);
        }
    }
    Ok(seen)
}

/// The folder a thread works in, as a place it may read: never a whole
/// machine, home or system folder, nor one that holds secrets, as no
/// task's path may be, but for a folder in Pill's state of a thread of its
/// `line` (its own, or one it comes from: a helper working in its
/// starter's `<W>/tree`; [`seen_workspace_lineage`]), as `thread.create`
/// let it be named ([`pill_proto::task_paths_ok_of`]). That folder alone:
/// never the rest of that thread's own folder.
pub(crate) fn works_in_line(folder: Option<&str>, line: &[String]) -> Option<String> {
    let folder = folder.filter(|f| !f.trim().is_empty())?;
    let line: Vec<&str> = line.iter().map(String::as_str).collect();
    pill_proto::task_paths_ok_of(&[folder.to_owned()], &line).ok()?.pop()
}

#[cfg(test)]
mod hub_holds_tests {
    use super::*;

    fn account(provider: &str, state: &str, credential: &str) -> pill_proto::Account {
        serde_json::from_value(serde_json::json!({ "name": "Muse", "kind": "sign_in", "provider": provider, "format": "responses", "address": "https://api.meta.ai", "credential": credential, "state": state, "rev": 1, "created_rev": 1 })).unwrap()
    }

    /// A sign-in or sign-out of Muse Code on a machine is refused while the
    /// hub holds its account, signed in or not; a look at how each stands is not.
    #[test]
    fn the_hub_holding_muse_codes_account_refuses_its_sign_in_on_a_machine() {
        assert!(hub_holds_sign_in("muse", &[account("muse", "ok", "account:Muse")]));
        assert!(hub_holds_sign_in("Muse Code", &[account("meta", "ok", "account:Muse")]), "by any name of its provider");
        assert!(!hub_holds_sign_in("muse", &[]));
        assert!(hub_holds_sign_in("muse", &[account("muse", "sign_in", "account:Muse")]), "lapsed: its turns are refused until it is signed in again at the hub");
        assert!(hub_holds_sign_in("muse", &[account("muse", "off", "account:Muse")]));
        assert!(!hub_holds_sign_in("muse", &[account("muse", "ok", "")]));
        assert!(!hub_holds_sign_in("muse", &[account("claude", "ok", "account:Muse")]));
        assert!(HUB_HOLDS_MUSE.contains("signed in at the hub") && !HUB_HOLDS_MUSE.contains('—'));
    }
}

/// Whether a node that said `runtime_v3` (or not) may be sent `op`, or,
/// for one from before, that it must be updated
/// ([`pill_proto::integrations_exec::IntegrationOp::needs_runtime_v3_feature`]).
pub fn runtime_v3_gate(op: &pill_proto::integrations_exec::IntegrationOp, runtime_v3: bool, machine: &str) -> Result<(), String> {
    if op.needs_runtime_v3_feature() && !runtime_v3 {
        return Err(format!("{machine} runs a pill.dev from before integrations' sign-in checks, sign-outs, session files and output redaction: update this machine's pill.dev, then retry"));
    }
    Ok(())
}

/// Whether a node that said `integration_secret_config_file` (or not) may
/// be sent `op`, or, for one from before, that it must be updated
/// ([`pill_proto::integrations_exec::IntegrationOp::needs_secret_config_file_feature`]).
pub fn secret_config_file_gate(op: &pill_proto::integrations_exec::IntegrationOp, secret_config_file: bool, machine: &str) -> Result<(), String> {
    if op.needs_secret_config_file_feature() && !secret_config_file {
        return Err(format!("{machine} runs a pill.dev from before integrations' private config files: update this machine's pill.dev, then retry"));
    }
    Ok(())
}

/// Whether a node that said `integration_pinned_config_file` (or not) may
/// be sent `op`, or, for one from before, that it must be updated
/// ([`pill_proto::integrations_exec::IntegrationOp::needs_pinned_config_file_feature`]).
pub fn pinned_config_file_gate(op: &pill_proto::integrations_exec::IntegrationOp, pinned_config_file: bool, machine: &str) -> Result<(), String> {
    // Plain words, as [`isolate_home_gate`]'s are.
    if op.needs_pinned_config_file_feature() && !pinned_config_file {
        return Err(format!("{machine} needs a newer Pill for this integration: update Pill on that machine, then try again"));
    }
    Ok(())
}

/// Whether a node that said `integration_owner_step_input` (or not) may be
/// sent `op`, or, for one from before, that it must be updated
/// ([`pill_proto::integrations_exec::IntegrationOp::needs_owner_step_input_feature`]).
pub fn owner_step_input_gate(op: &pill_proto::integrations_exec::IntegrationOp, takes: bool, machine: &str) -> Result<(), String> {
    if op.needs_owner_step_input_feature() && !takes {
        return Err(owner_step_input_refusal(machine));
    }
    Ok(())
}

/// A machine from before pasted sign-in codes, in plain words the setup
/// sheet shows as they are ([`owner_step_terminal_gate`]).
fn owner_step_input_refusal(machine: &str) -> String {
    format!("{machine} runs a Pill from before sign-ins finished with a code: update Pill on that machine, then try again")
}

/// Whether a node that gives a profile a `HOME` of its own (`isolate_home`:
/// [`Files::isolates_integration_home`]) or not may be sent
/// `op`, or, for one from before, that it must be updated
/// ([`pill_proto::integrations_exec::IntegrationOp::needs_isolate_home_feature`]).
pub fn isolate_home_gate(op: &pill_proto::integrations_exec::IntegrationOp, isolate_home: bool, machine: &str) -> Result<(), String> {
    // Plain words, as [`owner_step_terminal_gate`] says why: a browser
    // sign-in's sheet shows them.
    if op.needs_isolate_home_feature() && !isolate_home {
        return Err(format!("{machine} needs a newer Pill for this integration: update Pill on that machine, then try again"));
    }
    Ok(())
}

/// Whether a node that writes a kept secret to a file in the profile's own
/// home (`writes`), on a system where its program finds it (`finds`), or not,
/// may be handed one ([`Files::keeps_home_secret_files`]).
pub fn home_secret_files_gate(writes: bool, finds: bool, machine: &str) -> Result<(), String> {
    if !finds {
        return Err(format!("{machine} cannot run this integration: choose a Mac or a Linux machine for it"));
    }
    if !writes {
        return Err(format!("{machine} needs a newer Pill for this integration: update Pill on that machine, then try again"));
    }
    Ok(())
}

/// Whether a node that said `integration_owner_step_terminal` (or not) may
/// be sent `op`, or, for one from before (or one that cannot open a
/// terminal), that it must be updated
/// ([`pill_proto::integrations_exec::IntegrationOp::needs_owner_step_terminal_feature`]).
pub fn owner_step_terminal_gate(op: &pill_proto::integrations_exec::IntegrationOp, terminal: bool, machine: &str) -> Result<(), String> {
    // Plain words the setup sheet shows as they are: never "pill.dev",
    // which it reads as code and replaces with its own "Uber's sign-in
    // could not finish", which says nothing of the update this asks for.
    if op.needs_owner_step_terminal_feature() && !terminal {
        return Err(format!("{machine} runs a Pill from before sign-ins that open their own window: update Pill on that machine, then try again"));
    }
    Ok(())
}

/// Whether a node that said `integration_owner_step_terminal_enter` (or
/// not) may be sent `op`, or, for one from before, that it must be updated
/// ([`pill_proto::integrations_exec::IntegrationOp::needs_owner_step_terminal_enter_feature`]):
/// in plain words, as [`owner_step_terminal_gate`] says why.
pub fn owner_step_terminal_enter_gate(op: &pill_proto::integrations_exec::IntegrationOp, answers: bool, machine: &str) -> Result<(), String> {
    if op.needs_owner_step_terminal_enter_feature() && !answers {
        return Err(format!("{machine} runs a Pill from before this browser sign-in: update Pill on that machine, then try again"));
    }
    Ok(())
}

/// Whether a node that said `integration_oauth_device` (or not) may be sent
/// `op`, or, for one from before, that it must be updated
/// ([`pill_proto::integrations_exec::IntegrationOp::needs_oauth_device_feature`]):
/// its sign-in and its sign-out alike.
pub fn oauth_device_gate(op: &pill_proto::integrations_exec::IntegrationOp, oauth_device: bool, machine: &str) -> Result<(), String> {
    if op.needs_oauth_device_feature() && !oauth_device {
        return Err(format!("{machine} runs a Pill from before this browser sign-in: update Pill on that machine, then try again"));
    }
    Ok(())
}

/// Whether a node that said `integration_aws_sso` (or not) may be sent
/// `op`, or, for one from before, that it must be updated
/// ([`pill_proto::integrations_exec::IntegrationOp::needs_aws_sso_feature`]).
pub fn aws_sso_gate(op: &pill_proto::integrations_exec::IntegrationOp, aws_sso: bool, machine: &str) -> Result<(), String> {
    if op.needs_aws_sso_feature() && !aws_sso {
        return Err(format!("{machine} runs a pill.dev from before AWS IAM Identity Center sign-in: update pill.dev on that machine, then retry"));
    }
    Ok(())
}

/// Whether a node that said `integration_telegram_auth` and
/// `integration_telegram_default_app` (or not) may be sent `op`: one from
/// before is told to update, one without Pill's own Telegram app that it
/// needs an official build
/// ([`pill_proto::integrations_exec::IntegrationOp::needs_telegram_auth_feature`],
/// [`pill_proto::integrations_exec::IntegrationOp::needs_telegram_default_app_feature`]).
/// The sheet shows both as they are, so they say Pill, never "pill.dev".
pub fn telegram_auth_gate(op: &pill_proto::integrations_exec::IntegrationOp, telegram_auth: bool, default_app: bool, machine: &str) -> Result<(), String> {
    if op.needs_telegram_auth_feature() && !telegram_auth {
        return Err(format!("{machine} runs a Pill from before Telegram sign-in: update Pill on that machine, then try again"));
    }
    if op.needs_telegram_default_app_feature() && !default_app {
        return Err(pill_proto::integrations_exec::TELEGRAM_NO_DEFAULT_APP.to_owned());
    }
    Ok(())
}

/// Whether a node that said `integration_appdrop` (or not) may be sent
/// `op`, or, for one from before, that it must be updated
/// ([`pill_proto::integrations_exec::IntegrationOp::needs_appdrop_feature`]).
pub fn appdrop_gate(op: &pill_proto::integrations_exec::IntegrationOp, appdrop: bool, machine: &str) -> Result<(), String> {
    if op.needs_appdrop_feature() && !appdrop {
        return Err(format!("{machine} runs a pill.dev from before AppDrop uploads: update pill.dev on that machine, then retry"));
    }
    Ok(())
}

/// What a machine from before one-click sign-ins is told
/// ([`local_secret_import_gate`]): the sheet shows it as it is.
pub const LOCAL_SECRET_IMPORT_UPDATE: &str = "Update pill.dev on this machine for one-click Flighty sign-in, or switch to Account token.";

/// Whether a node that said `integration_local_secret_import` (or not) may
/// be sent `op`, or, for one from before, that it must be updated
/// ([`pill_proto::integrations_exec::IntegrationOp::needs_local_secret_import_feature`]).
pub fn local_secret_import_gate(op: &pill_proto::integrations_exec::IntegrationOp, imports: bool) -> Result<(), String> {
    if op.needs_local_secret_import_feature() && !imports {
        return Err(LOCAL_SECRET_IMPORT_UPDATE.to_owned());
    }
    Ok(())
}

/// Whether a node that said `integration_local_signin_adopt` (or not) may
/// be sent `op`, or, for one from before, that it must be updated
/// ([`pill_proto::integrations_exec::IntegrationOp::needs_local_signin_adopt_feature`]).
pub fn local_signin_gate(op: &pill_proto::integrations_exec::IntegrationOp, adopts: bool, machine: &str) -> Result<(), String> {
    if op.needs_local_signin_adopt_feature() && !adopts {
        return Err(format!("{machine} runs a pill.dev from before it could use a sign-in already there: update pill.dev on that machine, or sign in the usual way"));
    }
    Ok(())
}

/// Whether a node that said `integration_local_permission_native` (or not)
/// may be sent `op`, or, for one from before, that it must be updated
/// ([`pill_proto::integrations_exec::IntegrationOp::needs_local_permission_native_feature`]).
pub fn local_permission_gate(op: &pill_proto::integrations_exec::IntegrationOp, native: bool, machine: &str) -> Result<(), String> {
    if op.needs_local_permission_native_feature() && !native {
        return Err(format!("Update Pill on {machine} to open its settings from here"));
    }
    Ok(())
}

/// Whether a node that said `integration_profile_secret_copy` (or not) may
/// be sent `op`, in the sheet's own words
/// ([`pill_proto::integrations_exec::IntegrationOp::needs_profile_secret_copy_feature`]).
pub fn profile_secret_copy_gate(op: &pill_proto::integrations_exec::IntegrationOp, copies: bool, machine: &str) -> Result<(), String> {
    if op.needs_profile_secret_copy_feature() && !copies {
        return Err(format!("{machine} runs a Pill from before one-click setup from another integration: update Pill on that machine, or type the password"));
    }
    Ok(())
}

/// [`appdrop_gate`] asked before an AppDrop order is sent, in
/// [`Files::integration`]'s order: a machine that is not connected now is
/// away, never "from before AppDrop uploads" (what it said at its last
/// welcome is forgotten once the hub restarts, until it connects again).
pub fn appdrop_reach_gate(op: &pill_proto::integrations_exec::IntegrationOp, online: bool, appdrop: bool, machine: &str) -> Result<(), String> {
    if !online {
        return Err(away(machine));
    }
    appdrop_gate(op, appdrop, machine)
}

#[cfg(test)]
mod integration_gate_tests {
    use super::{appdrop_gate, appdrop_reach_gate, egress_ports_gate, home_secret_files_gate, integration_gate, isolate_home_gate, local_permission_gate, local_secret_import_gate, owner_step_terminal_gate, pinned_config_file_gate, profile_secret_copy_gate, runtime_v3_gate, secret_config_file_gate, unix_sockets_gate, LOCAL_SECRET_IMPORT_UPDATE};

    /// A sign-in already on a machine: looked for, used and canceled only on
    /// a node that said it can; one from before is told to update.
    #[test]
    fn a_local_signin_order_goes_only_to_a_node_that_said_it_takes_one() {
        use pill_proto::integrations_exec::{IntegrationOp, IntegrationRunSpec, LocalSigninSource};
        let source = LocalSigninSource::GithubLocalConfig;
        let detect = IntegrationOp::LocalSigninDetect { integration_id: "github".into(), source };
        let adopt = IntegrationOp::ProfileLocalSigninAdopt { run: IntegrationRunSpec::default(), source, timeout_ms: 1, expect_json: Default::default(), attempt: String::new() };
        let cancel = IntegrationOp::ProfileLocalSigninCancel { integration_id: "github".into(), profile: "work".into(), attempt: "press-0001".into() };
        for op in [&detect, &adopt, &cancel] {
            assert!(super::local_signin_gate(op, true, "Studio").is_ok());
            assert!(super::local_signin_gate(op, false, "Studio").unwrap_err().starts_with("Studio runs a pill.dev from before"));
        }
        assert!(super::local_signin_gate(&IntegrationOp::PluginCheck { file: "/x".into() }, false, "Studio").is_ok());
    }

    /// Flighty's one-click sign-in: the order goes only to a node that said
    /// it reads an app's sign-in; one from before is told, in the sheet's
    /// words, to update or paste a token; nothing else is gated by it.
    #[test]
    fn a_local_secret_import_goes_only_to_a_node_that_said_it_reads_one() {
        use pill_proto::integrations_exec::{IntegrationOp, LocalSecretSource};
        let import = IntegrationOp::ProfileSecretImport { integration_id: "flighty".into(), profile: "default".into(), source: LocalSecretSource::FlightyMacosApp, env: "FLIGHTY_TOKEN".into(), pattern: None };
        assert!(local_secret_import_gate(&import, true).is_ok());
        assert_eq!(local_secret_import_gate(&import, false).unwrap_err(), LOCAL_SECRET_IMPORT_UPDATE);
        assert_eq!(LOCAL_SECRET_IMPORT_UPDATE, "Update pill.dev on this machine for one-click Flighty sign-in, or switch to Account token.");
        assert!(local_secret_import_gate(&IntegrationOp::PluginCheck { file: "/x".into() }, false).is_ok());
    }

    /// Wave 4C: macOS asked, or a pane of its settings opened, only by a
    /// node that said it does either; a check goes to any.
    #[test]
    fn a_macs_permission_is_asked_for_only_by_a_node_that_said_it_asks() {
        use pill_proto::integrations_exec::{IntegrationOp, LocalPermissionPane};
        for op in [IntegrationOp::OpenPrivacyPane { pane: LocalPermissionPane::Calendars }, IntegrationOp::LocalPermissionAsk { integration_id: "apple-calendar".into() }] {
            assert!(local_permission_gate(&op, true, "Studio").is_ok());
            assert_eq!(local_permission_gate(&op, false, "Studio").unwrap_err(), "Update Pill on Studio to open its settings from here");
        }
        assert!(local_permission_gate(&IntegrationOp::PluginCheck { file: "/x".into() }, false, "Studio").is_ok());
    }

    /// A secret copied between two profiles goes only to a node that said it
    /// does that; one from before is told to update.
    #[test]
    fn a_profile_secret_copy_goes_only_to_a_node_that_said_it_does_one() {
        use pill_proto::integrations_exec::IntegrationOp;
        let copy = IntegrationOp::ProfileSecretCopy { from_integration: "emails".into(), from_profile: "work".into(), to_integration: "vdirsyncer".into(), to_profile: "icloud".into(), map: Default::default() };
        assert!(profile_secret_copy_gate(&copy, true, "studio").is_ok());
        assert_eq!(profile_secret_copy_gate(&copy, false, "studio").unwrap_err(), "studio runs a Pill from before one-click setup from another integration: update Pill on that machine, or type the password");
        assert!(profile_secret_copy_gate(&IntegrationOp::PluginCheck { file: "/x".into() }, false, "studio").is_ok());
    }

    /// AppDrop Slice 1: an AppDrop order goes only to a node that said it
    /// reads and uploads builds; anything else is untouched by the gate.
    #[test]
    fn an_appdrop_order_goes_only_to_a_node_that_said_it_uploads_builds() {
        use pill_proto::integrations_exec::IntegrationOp;
        let inspect = IntegrationOp::AppDropInspect { path: "/w/App.ipa".into(), within: vec!["/w".into()] };
        assert!(appdrop_gate(&inspect, true, "Mac").is_ok());
        let refused = appdrop_gate(&inspect, false, "Mac").unwrap_err();
        assert!(refused.contains("Mac") && refused.contains("update pill.dev"), "{refused}");
        assert!(appdrop_gate(&IntegrationOp::PluginCheck { file: "/x".into() }, false, "Mac").is_ok());
    }

    /// AppDrop Slice 1 Review 2 P2-A: a machine that is not connected (its
    /// features unknown since the hub restarted) is said to be away, never
    /// told to update pill.dev; a connected one is gated on its feature.
    #[test]
    fn an_appdrop_publish_from_a_machine_that_is_away_says_away_before_any_update() {
        use pill_proto::integrations_exec::IntegrationOp;
        let inspect = IntegrationOp::AppDropInspect { path: "/w/App.ipa".into(), within: vec!["/w".into()] };
        for appdrop in [false, true] {
            let away = appdrop_reach_gate(&inspect, false, appdrop, "Mac").unwrap_err();
            assert_eq!(away, "Mac is away");
        }
        let old = appdrop_reach_gate(&inspect, true, false, "Mac").unwrap_err();
        assert!(old.contains("update pill.dev") && !old.contains("away"), "{old}");
        assert!(appdrop_reach_gate(&inspect, true, true, "Mac").is_ok());
    }
    use pill_proto::integrations_exec::{IntegrationOp, IntegrationRunSpec, SeedFile};

    /// A3b-2 Review 2 P2-1: a node that cannot confine still runs its own
    /// machine's calls and what a profile adds; a call from elsewhere is
    /// refused there as its system's, never as an update; a node from
    /// before is told to update.
    #[test]
    fn a_refusal_says_whether_to_update_or_that_the_system_cannot_confine() {
        let plain = IntegrationRunSpec { integration_id: "your-browser".into(), profile: "work".into(), program: "bsk".into(), ..IntegrationRunSpec::default() };
        let seeded = IntegrationOp::Exec { run: IntegrationRunSpec { seed_files: vec![SeedFile::default()], ..plain.clone() }, timeout_ms: 1, max_output_bytes: 1, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default(), input_files: Vec::new(), input_spool: None };
        let proxied = IntegrationOp::Exec { run: IntegrationRunSpec { proxied: true, allowed_hosts: vec!["api.example.com".into()], ..plain.clone() }, timeout_ms: 1, max_output_bytes: 1, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default(), input_files: Vec::new(), input_spool: None };
        let bare = IntegrationOp::Exec { run: plain, timeout_ms: 1, max_output_bytes: 1, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default(), input_files: Vec::new(), input_spool: None };
        // Windows, or Linux without Landlock: new enough, cannot confine.
        assert!(integration_gate(&seeded, true, false, false, false, "Studio").is_ok());
        assert!(integration_gate(&bare, true, false, false, false, "Studio").is_ok());
        let why = integration_gate(&proxied, true, false, false, false, "Studio").unwrap_err();
        assert!(why.contains("system cannot hold") && !why.contains("update"), "{why}");
        // From before both.
        for op in [&seeded, &proxied] {
            assert!(integration_gate(op, false, false, false, false, "Studio").unwrap_err().contains("update this machine's pill.dev"));
        }
        assert!(integration_gate(&bare, false, false, false, false, "Studio").is_ok(), "a plain run needs neither");
        // Confines, but from before profiles v2 (an A3b-2 node).
        assert!(integration_gate(&seeded, false, true, false, false, "Studio").unwrap_err().contains("update this machine's pill.dev"));
        assert!(integration_gate(&seeded, true, true, true, false, "Studio").is_ok() && integration_gate(&proxied, true, true, true, false, "Studio").is_ok());
        assert!(integration_gate(&proxied, false, true, true, false, "Studio").is_ok(), "a proxied run carrying nothing of v2's");
    }

    /// `#17089`: a node that holds a call from elsewhere in its sandbox but
    /// says nothing of its network (a pill.dev from before egress
    /// confinement) is told to update, never sent the call; one whose
    /// system cannot confine at all is told so, never to update.
    #[test]
    fn a_call_from_elsewhere_needs_the_sandbox_and_egress_confinement_both() {
        let run = IntegrationRunSpec { integration_id: "github".into(), profile: "work".into(), program: "gh".into(), proxied: true, allowed_hosts: vec!["api.github.com".into()], ..IntegrationRunSpec::default() };
        let proxied = IntegrationOp::Exec { run: run.clone(), timeout_ms: 1, max_output_bytes: 1, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default(), input_files: Vec::new(), input_spool: None };
        let old = integration_gate(&proxied, true, true, false, false, "Studio").unwrap_err();
        assert_eq!(old, "Studio runs a pill.dev from before integrations' network egress confinement: update this machine's pill.dev, then retry");
        let offline = IntegrationOp::Exec { run: IntegrationRunSpec { allowed_hosts: Vec::new(), ..run.clone() }, timeout_ms: 1, max_output_bytes: 1, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default(), input_files: Vec::new(), input_spool: None };
        assert!(integration_gate(&offline, true, true, false, false, "Studio").unwrap_err().contains("network egress confinement"), "an offline call too: its network is held to none");
        let unsupported = integration_gate(&proxied, true, false, false, false, "Studio").unwrap_err();
        assert!(unsupported.contains("cannot hold a call from another machine") && !unsupported.contains("update"), "{unsupported}");
        assert!(integration_gate(&proxied, true, true, true, false, "Studio").is_ok());
        // The host's own run needs neither.
        let local = IntegrationOp::Exec { run: IntegrationRunSpec { proxied: false, ..run }, timeout_ms: 1, max_output_bytes: 1, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default(), input_files: Vec::new(), input_spool: None };
        assert!(integration_gate(&local, true, false, false, false, "Studio").is_ok());
    }

    /// `#18273`: a call from elsewhere naming helper programs
    /// (`runtime.exec_helpers`: a Node-based CLI's `node`) goes only to a node that
    /// says it runs them; one from before is told to update (it would
    /// refuse the helper), and one that cannot confine at all is still told
    /// so, never to update. A run naming none, or the host's own, needs
    /// nothing new.
    #[test]
    fn a_call_from_elsewhere_naming_helpers_needs_a_node_that_runs_them() {
        let run = IntegrationRunSpec { integration_id: "example-cli".into(), profile: "default".into(), program: "example-cli".into(), proxied: true, allowed_hosts: vec!["api.example.com".into()], exec_helpers: vec!["node".into()], ..IntegrationRunSpec::default() };
        let helped = IntegrationOp::Exec { run: run.clone(), timeout_ms: 1, max_output_bytes: 1, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default(), input_files: Vec::new(), input_spool: None };
        assert_eq!(integration_gate(&helped, true, true, true, false, "Studio").unwrap_err(), "Studio runs a pill.dev from before integrations' helper programs: update this machine's pill.dev, then retry");
        assert!(integration_gate(&helped, true, true, true, true, "Studio").is_ok());
        let unsupported = integration_gate(&helped, true, false, false, false, "Studio").unwrap_err();
        assert!(unsupported.contains("cannot hold a call from another machine") && !unsupported.contains("update"), "{unsupported}");
        assert!(integration_gate(&helped, true, true, false, false, "Studio").unwrap_err().contains("network egress confinement"), "egress first");
        let none = IntegrationOp::Exec { run: IntegrationRunSpec { exec_helpers: Vec::new(), ..run.clone() }, timeout_ms: 1, max_output_bytes: 1, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default(), input_files: Vec::new(), input_spool: None };
        assert!(integration_gate(&none, true, true, true, false, "Studio").is_ok(), "a run naming no helper needs nothing new");
        let local = IntegrationOp::Exec { run: IntegrationRunSpec { proxied: false, ..run }, timeout_ms: 1, max_output_bytes: 1, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default(), input_files: Vec::new(), input_spool: None };
        assert!(integration_gate(&local, true, false, false, false, "Studio").is_ok(), "the host's own run is not held");
    }

    /// A call from elsewhere naming address ranges
    /// (`permissions.network_cidrs`) goes only to a node that says it reaches
    /// them: one from before would drop them and run it with no network, and
    /// is told to update. A run naming none, or the host's own, needs
    /// nothing new.
    #[test]
    fn a_call_from_elsewhere_naming_address_ranges_needs_a_node_that_reaches_them() {
        use super::egress_cidrs_gate;
        let run = IntegrationRunSpec { integration_id: "telegram".into(), profile: "default".into(), program: "telegram-mcp".into(), proxied: true, allowed_cidrs: vec!["149.154.160.0/20".into()], ..IntegrationRunSpec::default() };
        let exec = |run: IntegrationRunSpec| IntegrationOp::Exec { run, timeout_ms: 1, max_output_bytes: 1, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default(), input_files: Vec::new(), input_spool: None };
        assert_eq!(
            egress_cidrs_gate(&exec(run.clone()), false, "Studio").unwrap_err(),
            "Studio runs a pill.dev from before integrations could reach a service by its addresses: update this machine's pill.dev, then retry"
        );
        assert!(egress_cidrs_gate(&exec(run.clone()), true, "Studio").is_ok());
        assert!(egress_cidrs_gate(&exec(IntegrationRunSpec { allowed_cidrs: Vec::new(), ..run.clone() }), false, "Studio").is_ok(), "a run naming none needs nothing new");
        assert!(egress_cidrs_gate(&exec(IntegrationRunSpec { proxied: false, ..run }), false, "Studio").is_ok(), "the host's own run is not held");
    }

    /// A call from elsewhere naming ports besides 443 (`runtime.egress_ports`)
    /// goes only to a node that says it reaches them; one from before is
    /// told to update. A port no call may name is refused as that, whatever
    /// the node says; the host's own run is held to neither.
    #[test]
    fn a_call_from_elsewhere_naming_ports_needs_a_node_that_reaches_them() {
        use pill_proto::integrations_exec::{EgressPort, EgressPortSecurity};
        let exec = |run: IntegrationRunSpec| IntegrationOp::Exec { run, timeout_ms: 1, max_output_bytes: 1, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default(), input_files: Vec::new(), input_spool: None };
        let named = |proxied: bool, ports: &[u16]| exec(IntegrationRunSpec { integration_id: "emails".into(), proxied, egress_ports: ports.iter().map(|port| EgressPort { port: *port, security: EgressPortSecurity::Tls }).collect(), ..IntegrationRunSpec::default() });
        assert_eq!(egress_ports_gate(&named(true, &[993]), false, "Studio").unwrap_err(), "Studio runs a pill.dev from before integrations' declared network ports: update this machine's pill.dev, then retry");
        assert_eq!(egress_ports_gate(&named(true, &[993]), true, "Studio"), Ok(()));
        for says in [false, true] {
            let why = egress_ports_gate(&named(true, &[993, 25]), says, "Studio").unwrap_err();
            assert!(why.starts_with("emails: port 25 ") && why.contains("from a thread on Studio itself") && !why.contains("update"), "{why}");
            assert_eq!(egress_ports_gate(&named(true, &[]), says, "Studio"), Ok(()), "a run naming none needs nothing new");
            assert_eq!(egress_ports_gate(&named(false, &[993, 25]), says, "Studio"), Ok(()), "the host's own run is not held");
        }
    }

    /// A call from elsewhere naming local sockets (`permissions.unix_sockets`)
    /// goes only to a Mac that says it lets one out to them: one from before
    /// is told to update, any other system that its sandbox cannot, never to
    /// update. A path no manifest may name is refused whatever the node says;
    /// the host's own run is held to none of it.
    #[test]
    fn a_call_from_elsewhere_naming_local_sockets_needs_a_mac_that_reaches_them() {
        let named = |proxied: bool, paths: &[&str]| IntegrationOp::Exec {
            run: IntegrationRunSpec { integration_id: "example-cli".into(), proxied, allowed_unix_sockets: paths.iter().map(|path| (*path).to_owned()).collect(), ..IntegrationRunSpec::default() },
            timeout_ms: 1,
            max_output_bytes: 1,
            stdin: None,
            raw_stdout: false,
            ephemeral_secrets: Default::default(),
            input_files: Vec::new(),
            input_spool: None,
        };
        let socket = ["~/.daemon/app.sock"];
        assert_eq!(unix_sockets_gate(&named(true, &socket), true, Some("seatbelt"), "Studio"), Ok(()));
        assert_eq!(unix_sockets_gate(&named(true, &socket), false, Some("seatbelt"), "Studio").unwrap_err(), "Studio runs a pill.dev from before integrations' local Unix sockets: update this machine's pill.dev, then retry");
        for tier in [Some("user_netns"), Some("landlock_tcp"), Some("appcontainer"), None] {
            assert_eq!(unix_sockets_gate(&named(true, &socket), false, tier, "Rig").unwrap_err(), "Rig's sandbox cannot allowlist local Unix sockets for a call held in it: use this integration from a thread on Rig itself, without `input_files`", "{tier:?}");
        }
        for (says, tier) in [(true, Some("seatbelt")), (false, Some("seatbelt")), (false, Some("user_netns")), (false, None)] {
            assert_eq!(unix_sockets_gate(&named(true, &[]), says, tier, "Studio"), Ok(()), "a run naming none needs nothing new");
            assert_eq!(unix_sockets_gate(&named(false, &["~/../x"]), says, tier, "Studio"), Ok(()), "the host's own run is not held");
            let why = unix_sockets_gate(&named(true, &["/run/a.sock", "/run/*.sock"]), says, tier, "Studio").unwrap_err();
            assert!(why.starts_with("example-cli: `/run/*.sock` ") && !why.contains("update"), "{why}");
        }
    }

    /// `#17876` N5: the one tier a node says is kept, read alone; none
    /// said, or more than one, is none.
    #[test]
    fn a_nodes_confinement_tier_is_the_one_it_says() {
        use pill_proto::integrations_exec::{INTEGRATION_EGRESS_LANDLOCK_TCP_FEATURE, INTEGRATION_EGRESS_SEATBELT_FEATURE, INTEGRATION_EGRESS_USER_NETNS_FEATURE};
        let said = |features: &[&str]| super::confinement_tier(|feature| features.contains(&feature));
        assert_eq!(said(&[INTEGRATION_EGRESS_USER_NETNS_FEATURE]), Some("user_netns"));
        assert_eq!(said(&[INTEGRATION_EGRESS_LANDLOCK_TCP_FEATURE]), Some("landlock_tcp"));
        assert_eq!(said(&[INTEGRATION_EGRESS_SEATBELT_FEATURE]), Some("seatbelt"));
        assert_eq!(said(&[pill_proto::integrations_exec::INTEGRATION_EGRESS_APPCONTAINER_FEATURE]), Some("appcontainer"));
        assert_eq!(said(&[]), None);
        assert_eq!(said(&[INTEGRATION_EGRESS_SEATBELT_FEATURE, INTEGRATION_EGRESS_USER_NETNS_FEATURE]), None, "two tiers is never taken on trust");
    }

    /// `itm_01M9WFBJET4S81Z8PMY4NYWDV1` §1: a probe's JSON check, a
    /// profile's file variables, an output redaction and the owner's
    /// sign-out go only to a node that says it runs them; nothing else waits
    /// on it.
    #[test]
    fn the_third_runtime_waves_parts_are_never_dropped_by_an_older_node() {
        use pill_proto::integrations_exec::{OutputRedactionRule, OwnerStep, RedactionPreset};
        let plain = IntegrationRunSpec { integration_id: "stripe-link".into(), profile: "work".into(), program: "link-cli".into(), ..IntegrationRunSpec::default() };
        let filed = IntegrationOp::Exec { run: IntegrationRunSpec { profile_files: [("LINK_AUTH_FILE".to_owned(), "link-cli/session.json".to_owned())].into(), ..plain.clone() }, timeout_ms: 1, max_output_bytes: 1, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default(), input_files: Vec::new(), input_spool: None };
        let redacted = IntegrationOp::Exec { run: IntegrationRunSpec { output_redaction: Some(OutputRedactionRule { presets: vec![RedactionPreset::PaymentCard], patterns: Vec::new() }), ..plain.clone() }, timeout_ms: 1, max_output_bytes: 1, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default(), input_files: Vec::new(), input_spool: None };
        let checked = IntegrationOp::Probe { run: plain.clone(), timeout_ms: 1, cleanup_args: Vec::new(), http: None, mcp: None, expect_json: [("authenticated".to_owned(), serde_json::json!(true))].into() };
        let logout = IntegrationOp::OwnerStep { run: plain.clone(), step: OwnerStep::Logout, timeout_ms: 1, code: None };
        for op in [&filed, &redacted, &checked, &logout] {
            let why = runtime_v3_gate(op, false, "Studio").unwrap_err();
            assert!(why.contains("update this machine's pill.dev") && why.starts_with("Studio"), "{why}");
            assert!(runtime_v3_gate(op, true, "Studio").is_ok());
        }
        let login = IntegrationOp::OwnerStep { run: plain.clone(), step: OwnerStep::Login, timeout_ms: 1, code: None };
        let bare = IntegrationOp::Exec { run: plain, timeout_ms: 1, max_output_bytes: 1, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default(), input_files: Vec::new(), input_spool: None };
        for op in [&login, &bare] {
            assert!(runtime_v3_gate(op, false, "Studio").is_ok(), "{op:?} needs nothing new");
        }
    }

    /// Wave AMN-1b: a run with a secret config file (Contabo's
    /// `cntb --config`), an agent's call, a probe or an owner's step alike,
    /// goes only to a node that says `integration_secret_config_file`; an
    /// older `runtime_v3` node is told to update, never sent one to drop.
    #[test]
    fn a_secret_config_file_is_never_dropped_by_an_older_node() {
        use pill_proto::integrations_exec::{OwnerStep, SecretConfigFileSpec, SecretConfigFormat, SecretConfigValue};
        let plain = IntegrationRunSpec { integration_id: "contabo".into(), profile: "default".into(), program: "cntb".into(), secret_envs: vec!["CNTB_OAUTH2_PASSWORD".into()], ..IntegrationRunSpec::default() };
        let config = SecretConfigFileSpec { flag: "--config".into(), format: SecretConfigFormat::Yaml, entries: [("oauth2-password".to_owned(), SecretConfigValue::SecretEnv("CNTB_OAUTH2_PASSWORD".into()))].into() };
        let filed = IntegrationRunSpec { secret_config_file: Some(config), ..plain.clone() };
        let exec = IntegrationOp::Exec { run: filed.clone(), timeout_ms: 1, max_output_bytes: 1, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default(), input_files: Vec::new(), input_spool: None };
        let probe = IntegrationOp::Probe { run: filed.clone(), timeout_ms: 1, cleanup_args: Vec::new(), http: None, mcp: None, expect_json: Default::default() };
        let login = IntegrationOp::OwnerStep { run: filed, step: OwnerStep::Login, timeout_ms: 1, code: None };
        for op in [&exec, &probe, &login] {
            let why = secret_config_file_gate(op, false, "Studio").unwrap_err();
            assert!(why.starts_with("Studio") && why.contains("update this machine's pill.dev"), "{why}");
            assert!(runtime_v3_gate(op, true, "Studio").is_ok(), "runtime_v3 alone says nothing of it");
            assert!(secret_config_file_gate(op, true, "Studio").is_ok());
        }
        let bare = IntegrationOp::Exec { run: plain, timeout_ms: 1, max_output_bytes: 1, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default(), input_files: Vec::new(), input_spool: None };
        assert!(secret_config_file_gate(&bare, false, "Studio").is_ok(), "a run with no file needs nothing new");
    }

    /// `itm_01MA5TKEHPPHYTZ38Y4XRV0RAG`: a run with a pinned config file goes
    /// only to a node that says `integration_pinned_config_file`, as its own
    /// welcome last said; one that writes secret ones and no more is told to
    /// update.
    #[test]
    fn a_pinned_config_file_is_never_dropped_by_an_older_node() {
        use pill_proto::integrations_exec::{OwnerStep, PinnedConfigFileSpec, INTEGRATION_PINNED_CONFIG_FILE_FEATURE, INTEGRATION_SECRET_CONFIG_FILE_FEATURE};
        let plain = IntegrationRunSpec { integration_id: "conftest".into(), profile: "default".into(), program: "conftest".into(), ..IntegrationRunSpec::default() };
        let pinned = IntegrationRunSpec { pinned_config_file: Some(PinnedConfigFileSpec { flag: "--config-file".into(), extension: "toml".into(), content: String::new() }), ..plain.clone() };
        for op in [
            IntegrationOp::Exec { run: pinned.clone(), timeout_ms: 1, max_output_bytes: 1, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default(), input_files: Vec::new(), input_spool: None },
            IntegrationOp::Probe { run: pinned.clone(), timeout_ms: 1, cleanup_args: Vec::new(), http: None, mcp: None, expect_json: Default::default() },
            IntegrationOp::OwnerStep { run: pinned, step: OwnerStep::Login, timeout_ms: 1, code: None },
        ] {
            assert_eq!(pinned_config_file_gate(&op, false, "Studio").unwrap_err(), "Studio needs a newer Pill for this integration: update Pill on that machine, then try again");
            assert!(secret_config_file_gate(&op, false, "Studio").is_ok() && runtime_v3_gate(&op, false, "Studio").is_ok(), "no other gate says it");
            assert!(pinned_config_file_gate(&op, true, "Studio").is_ok());
        }
        let bare = IntegrationOp::Exec { run: plain, timeout_ms: 1, max_output_bytes: 1, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default(), input_files: Vec::new(), input_spool: None };
        assert!(pinned_config_file_gate(&bare, false, "Studio").is_ok(), "a run with no file needs nothing new");
        assert_ne!(INTEGRATION_PINNED_CONFIG_FILE_FEATURE, INTEGRATION_SECRET_CONFIG_FILE_FEATURE);
    }

    /// `itm_01MA17E4M7D0DXKKTVH85CTSAS`: a run whose `HOME` is the profile's
    /// own (Contabo's `cntb`), an agent's call, a probe or an owner's step
    /// alike, goes only to a node that says `integration_isolate_home`; one
    /// that writes secret config files and no more is told to update, never
    /// sent one to run in its owner's own home.
    #[test]
    fn an_isolate_home_run_is_never_sent_to_an_older_node() {
        use pill_proto::integrations_exec::OwnerStep;
        let plain = IntegrationRunSpec { integration_id: "contabo".into(), profile: "default".into(), program: "cntb".into(), ..IntegrationRunSpec::default() };
        let homed = IntegrationRunSpec { isolate_home: true, ..plain.clone() };
        for op in [
            IntegrationOp::Exec { run: homed.clone(), timeout_ms: 1, max_output_bytes: 1, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default(), input_files: Vec::new(), input_spool: None },
            IntegrationOp::Probe { run: homed.clone(), timeout_ms: 1, cleanup_args: Vec::new(), http: None, mcp: None, expect_json: Default::default() },
            IntegrationOp::OwnerStep { run: homed.clone(), step: OwnerStep::Login, timeout_ms: 1, code: None },
            IntegrationOp::OwnerStepStart { session_id: "ostep_01".into(), run: homed, step: OwnerStep::Login, timeout_ms: 1, stdin_pipe: false },
        ] {
            let why = isolate_home_gate(&op, false, "Studio").unwrap_err();
            assert_eq!(why, "Studio needs a newer Pill for this integration: update Pill on that machine, then try again");
            assert!(secret_config_file_gate(&op, false, "Studio").is_ok() && runtime_v3_gate(&op, false, "Studio").is_ok(), "no other gate says it");
            assert!(isolate_home_gate(&op, true, "Studio").is_ok());
        }
        let bare = IntegrationOp::Exec { run: plain, timeout_ms: 1, max_output_bytes: 1, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default(), input_files: Vec::new(), input_spool: None };
        assert!(isolate_home_gate(&bare, false, "Studio").is_ok(), "a run that asks for none needs nothing new");
    }

    /// A call for a browser held for elsewhere goes only to a machine that says
    /// it holds them, however late it is sent; nothing else asks.
    #[test]
    fn a_held_browsers_run_is_never_sent_to_a_node_that_holds_none() {
        use crate::integrations::held_browser_gate;
        let plain = IntegrationRunSpec { integration_id: "agent-browser".into(), profile: "default".into(), program: "agent-browser".into(), proxied: true, ..IntegrationRunSpec::default() };
        let op = |run: IntegrationRunSpec| IntegrationOp::Exec { run, timeout_ms: 1, max_output_bytes: 1, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default(), input_files: Vec::new(), input_spool: None };
        let held = op(IntegrationRunSpec { remote_browser: true, ..plain.clone() });
        let why = held_browser_gate(&held, || false, "Studio").unwrap_err();
        assert!(why.starts_with("Studio cannot open a browser for another machine or a sandbox") && why.contains("Linux 6.12"), "{why}");
        assert_eq!(held_browser_gate(&held, || true, "Studio"), Ok(()));
        // Nor with files, in the order or staged for it, wherever it goes.
        let file = pill_proto::integrations_exec::ExecInputFile { path: "a.txt".into(), ..Default::default() };
        for (files, spool) in [(vec![file], None), (Vec::new(), Some("a".repeat(32)))] {
            let mut given = held.clone();
            let IntegrationOp::Exec { input_files, input_spool, .. } = &mut given else { unreachable!() };
            (*input_files, *input_spool) = (files, spool);
            assert!(held_browser_gate(&given, || true, "Studio").unwrap_err().contains("takes no `input_files`"));
        }
        for other in [op(plain.clone()), op(IntegrationRunSpec { remote_browser: true, proxied: false, ..plain })] {
            assert_eq!(held_browser_gate(&other, || unreachable!("not asked"), "Studio"), Ok(()));
        }
    }

    /// `itm_01MASTNR3NB76FK9M3RH3V4EF9`: a sign-in its program reads from the
    /// profile's own home is handed only to a machine that writes it there and
    /// gives every profile a home of its own; one that is away is not judged.
    #[test]
    fn a_home_secret_file_is_handed_only_to_a_machine_that_keeps_one() {
        use pill_proto::integrations_exec::INTEGRATION_HOME_SECRET_FILES_FEATURE;
        assert_eq!(home_secret_files_gate(true, true, "Studio"), Ok(()));
        assert_eq!(home_secret_files_gate(false, true, "Studio").unwrap_err(), "Studio needs a newer Pill for this integration: update Pill on that machine, then try again");
        for writes in [true, false] {
            assert_eq!(home_secret_files_gate(writes, false, "Studio").unwrap_err(), "Studio cannot run this integration: choose a Mac or a Linux machine for it");
        }
        let dir = std::env::temp_dir().join(format!("pill-files-home-secrets-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let keys = crate::keys::Keys::open_with_key(&dir.join("keys.db"), &dir.join("local.key"), crate::keys::Kek::random().unwrap()).unwrap();
        let files = super::Files::new(crate::outbox::Outbox::default(), std::sync::Arc::new(keys));
        let node: pill_proto::NodeId = "nod_01M90GF409V5KE71TTKBFF69GW".parse().unwrap();
        assert_eq!(files.keeps_home_secret_files(&node), Ok(()), "away: told so by the order itself");
        for (os, features, kept) in [("Ubuntu 24.04", true, true), ("Ubuntu 24.04", false, false), ("macOS 27", true, true), ("macOS 27", false, false), ("Windows 11", true, false), ("", true, false)] {
            files.note_system(&node, os);
            files.note_features(&node, &if features { vec![INTEGRATION_HOME_SECRET_FILES_FEATURE.to_owned()] } else { vec![] }, false);
            assert_eq!(files.keeps_home_secret_files(&node).is_ok(), kept, "{os}, {features}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `itm_01MAH8HM8XH85AXPADP0ZCZAZW`: a sign-in that waits for a key at
    /// its terminal (Heroku's), and an OAuth device sign-in or sign-out
    /// (PlanetScale's), each go only to a node that says it knows them; one
    /// from before is told to update in words the sheet shows as they are.
    /// Neither gate speaks for the other, nor for a run that asks neither.
    #[test]
    fn a_browser_sign_in_an_older_node_does_not_know_is_never_sent_to_it() {
        use super::{oauth_device_gate, owner_step_terminal_enter_gate};
        use pill_proto::integrations_exec::{OauthDeviceRun, OwnerStep};
        let plain = IntegrationRunSpec { integration_id: "example".into(), profile: "default".into(), program: "ex".into(), ..IntegrationRunSpec::default() };
        let waits = IntegrationRunSpec { terminal: true, terminal_enter_on: Some("Press any key".into()), ..plain.clone() };
        let device = IntegrationRunSpec { oauth_device: Some(OauthDeviceRun::default()), ..plain.clone() };
        let live = |run: &IntegrationRunSpec| IntegrationOp::OwnerStepStart { session_id: "ostep_01".into(), run: run.clone(), step: OwnerStep::Login, timeout_ms: 1, stdin_pipe: false };
        let out = |run: &IntegrationRunSpec| IntegrationOp::OwnerStep { run: run.clone(), step: OwnerStep::Logout, timeout_ms: 1, code: None };
        let says = "Studio runs a Pill from before this browser sign-in: update Pill on that machine, then try again";
        assert_eq!(owner_step_terminal_enter_gate(&live(&waits), false, "Studio").unwrap_err(), says);
        assert!(owner_step_terminal_enter_gate(&live(&waits), true, "Studio").is_ok() && oauth_device_gate(&live(&waits), false, "Studio").is_ok());
        for op in [live(&device), out(&device)] {
            assert_eq!(oauth_device_gate(&op, false, "Studio").unwrap_err(), says);
            assert!(oauth_device_gate(&op, true, "Studio").is_ok() && owner_step_terminal_enter_gate(&op, false, "Studio").is_ok());
        }
        let exec = IntegrationOp::Exec { run: plain.clone(), timeout_ms: 1, max_output_bytes: 1, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default(), input_files: Vec::new(), input_spool: None };
        for op in [live(&plain), out(&plain), exec, IntegrationOp::OwnerStepPoll { session_id: "ostep_01".into(), after_seq: 0, wait_ms: 0 }] {
            assert!(owner_step_terminal_enter_gate(&op, false, "Studio").is_ok() && oauth_device_gate(&op, false, "Studio").is_ok(), "{op:?}");
        }
    }

    /// Step 2's P2-2 (`itm_01MAH8HM8XH85AXPADP0ZCZAZW`): a run with a `HOME`
    /// of the profile's own (Railway, Netlify, Heroku) goes on to an older
    /// Linux machine, which gives every run one; an older Mac, or a machine
    /// that says nothing of its system, is told to update, and one updated
    /// runs it. Nothing of it is kept once the machine is gone.
    #[test]
    fn a_home_of_its_own_is_asked_only_of_a_machine_that_would_not_give_one() {
        use super::Files;
        use crate::keys::{Kek, Keys};
        use pill_proto::integrations_exec::INTEGRATION_ISOLATE_HOME_FEATURE;
        use pill_proto::NodeId;
        let dir = std::env::temp_dir().join(format!("pill-files-own-home-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let keys = Keys::open_with_key(&dir.join("keys.db"), &dir.join("local.key"), Kek::random().unwrap()).unwrap();
        let files = Files::new(crate::outbox::Outbox::default(), std::sync::Arc::new(keys));
        let run = IntegrationRunSpec { integration_id: "railway".into(), profile: "default".into(), program: "railway".into(), isolate_home: true, ..IntegrationRunSpec::default() };
        let op = IntegrationOp::Exec { run, timeout_ms: 1, max_output_bytes: 1, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default(), input_files: Vec::new(), input_spool: None };
        let node = |n: usize| -> NodeId { format!("nod_01ARZ3NDEKTSV4RRFFQ69G5FA{n}").parse().unwrap() };
        let sent = |node: &NodeId| isolate_home_gate(&op, files.isolates_integration_home(node), "Studio");
        for (n, os, says, runs) in [(0, "Ubuntu 24.04", false, true), (1, "Debian GNU/Linux 13", false, true), (2, "macOS 27.1", false, false), (3, "", false, false), (4, "macOS 27.1", true, true), (5, "Ubuntu 24.04", true, true)] {
            let node = node(n);
            files.note_system(&node, os);
            files.note_features(&node, &if says { vec![INTEGRATION_ISOLATE_HOME_FEATURE.to_owned()] } else { vec![] }, false);
            assert_eq!(sent(&node).is_ok(), runs, "{os:?}, says {says}: {:?}", sent(&node));
            assert_eq!(files.has_own_integration_home(&node), n < 2 || n == 5, "{os:?}: by its system alone, whatever it says");
            if !runs {
                assert!(sent(&node).unwrap_err().contains("update Pill on that machine"), "{os:?}");
            }
        }
        // Its last word holds, and goes with it.
        files.note_system(&node(0), "macOS 27.1");
        files.forget_node(&node(1));
        assert!(sent(&node(0)).is_err() && sent(&node(1)).is_err());
        assert!(!files.has_own_integration_home(&node(0)) && !files.has_own_integration_home(&node(1)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Review 1 (r3) M2 (`itm_01MA013QCQVFS5SADB1YNHRCF4`): a sign-in that
    /// runs at a terminal (Uber's `uber login`), one-shot or live, goes only
    /// to a node that says `integration_owner_step_terminal`; one from
    /// before is told to update, never sent one to run on pipes and fail as
    /// a sign-in that "could not finish".
    #[test]
    fn a_sign_in_at_a_terminal_is_never_sent_to_a_node_that_cannot_open_one() {
        use pill_proto::integrations_exec::OwnerStep;
        let run = IntegrationRunSpec { integration_id: "uber".into(), profile: "personal".into(), program: "uber".into(), argv: vec!["login".into()], ..IntegrationRunSpec::default() };
        let at = IntegrationRunSpec { terminal: true, ..run.clone() };
        let once = IntegrationOp::OwnerStep { run: at.clone(), step: OwnerStep::Login, timeout_ms: 1, code: None };
        let live = IntegrationOp::OwnerStepStart { session_id: "ostep_01".into(), run: at, step: OwnerStep::Login, timeout_ms: 1, stdin_pipe: false };
        for op in [&once, &live] {
            let why = owner_step_terminal_gate(op, false, "MacBook Pro").unwrap_err();
            assert_eq!(why, "MacBook Pro runs a Pill from before sign-ins that open their own window: update Pill on that machine, then try again");
            assert!(owner_step_terminal_gate(op, true, "MacBook Pro").is_ok());
            assert!(runtime_v3_gate(op, true, "MacBook Pro").is_ok() && secret_config_file_gate(op, true, "MacBook Pro").is_ok(), "no other gate says it");
        }
        // Every other run, and a poll or cancel, needs nothing new.
        for op in [
            IntegrationOp::OwnerStep { run: run.clone(), step: OwnerStep::Login, timeout_ms: 1, code: None },
            IntegrationOp::Exec { run, timeout_ms: 1, max_output_bytes: 1, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default(), input_files: Vec::new(), input_spool: None },
            IntegrationOp::OwnerStepPoll { session_id: "ostep_01".into(), after_seq: 0, wait_ms: 0 },
            IntegrationOp::OwnerStepCancel { session_id: "ostep_01".into() },
        ] {
            assert!(owner_step_terminal_gate(&op, false, "MacBook Pro").is_ok(), "{op:?}");
        }
    }
}

#[cfg(test)]
mod pill_data_shape_tests {
    use super::{names_pill_data, thread_dir_ids};

    /// P1-1/P1-2: Pill's own data is refused at the hub by its shape alone
    /// (a node from before the walls holds nothing of it): a hub's, a
    /// node's beyond its threads' own folders, a record file anywhere; and
    /// a Mac's Data volume or a Windows path spells none of it past.
    #[test]
    fn pills_own_data_is_named_by_its_shape() {
        for walled in [
            "~/.pill",
            "/Users/ana/.PILL/",
            "~/.pill/hub",
            "~/.pill/hub/record.sqlite3",
            "/Users/ana/.pill/hub/uploads/ab/abcd/plan.txt",
            "~/.pill/node",
            "~/.pill/node/",
            "~/.pill/node/homes/claude-code/.claude/projects/x/s.jsonl",
            "~/.pill/node/engine/a/docs.sqlite3",
            "~/.pill/node/sessions.sqlite3-wal",
            "~/.pill/node/file-history/abc/snapshots/1",
            "file:///System/Volumes/Data/Users/ana/.PILL/Node/node.sqlite3",
            "C:\\Users\\ana\\.pill\\node\\homes\\codex\\sessions\\r.jsonl",
            "/.vol/16777220/1234567",
            "/System/Volumes/Data/.vol/16777220/1234567",
            // R3: a home folder's `.pill` itself, in any home a machine
            // names; a hub's or node's state in any `.pill`.
            "/home/ana/.pill",
            "/root/.pill",
            "C:\\Users\\ana\\.pill",
            "file:///System/Volumes/Data/Users/ana/.pill",
            "/Users/ana/work/repo/.pill/hub",
            "/srv/app/.pill/node",
        ] {
            assert!(names_pill_data(walled), "{walled}");
        }
        // The user's own files of the same names are theirs to read.
        for open in [
            // R3: a project worktree's own `.pill` folder is listed.
            "/Users/ana/work/repo/.pill",
            "~/code/app/.pill",
            "/srv/app/.pill",
            "~/code/app/.pill/settings.json",
            "/srv/app/.pill/node.log",
            "/Users/ana/work/.pill/notes.md",
            "~/.pill/node/threads",
            "~/.pill/node/sandbox-packs/x",
            "~/code/app/sessions.sqlite3",
            "/srv/app/docs.sqlite3",
            "/srv/custom-data/node.sqlite3",
            "/srv/notes/node.sqlite3.bak",
            "/srv/film/cut.mov",
            "~/work/.pillow/hub",
            "/srv/vol/.vol-notes",
        ] {
            assert!(!names_pill_data(open), "{open}");
        }
    }

    /// Minor #4 / R1: the hub's own data, wherever it lies (`PILL_HUB_DATA`):
    /// the whole folder its uploads lie in, every database and key it keeps
    /// beside them, and nothing of a folder beside it.
    #[test]
    fn the_hubs_own_data_is_named_wherever_it_lies() {
        let uploads = std::path::Path::new("/srv/pill-hub-data/uploads");
        for walled in [
            "/srv/pill-hub-data",
            "/srv/pill-hub-data/",
            "/srv/pill-hub-data/uploads",
            "/srv/pill-hub-data/uploads/ab/abcd/plan.txt",
            "/srv/pill-hub-data/record.db",
            "/SRV/pill-hub-data/record.db-wal",
            "/srv/pill-hub-data/transcripts.db",
            "/srv/pill-hub-data/keys.db",
            "/srv/pill-hub-data/job-output.db",
            "/srv/pill-hub-data/usage.db",
            "/srv/pill-hub-data/local.key",
            "/srv/pill-hub-data/owner",
            "/srv/pill-hub-data/notes.txt",
            "file:///srv/pill-hub-data/uploads/.index",
            "file:///System/Volumes/Data/srv/pill-hub-data/local.key",
        ] {
            assert!(super::names_hub_data(uploads, walled), "{walled}");
        }
        for open in ["/srv/pill-hub-data-other/notes.txt", "/srv/uploads/x", "/srv/other/record.db"] {
            assert!(!super::names_hub_data(uploads, open), "{open}");
        }
    }

    /// P1-1: the local node's threads' own folders in the hub's data go on
    /// to the threads' walls, as any node's do; the rest of the local
    /// node's folder (its key, id, log, record and harnesses' homes) and
    /// everything in the uploads stays walled.
    #[test]
    fn the_local_nodes_threads_in_the_hubs_data_go_on_to_the_threads_walls() {
        let uploads = std::path::Path::new("/srv/pill-hub-data/uploads");
        let thread = "thr_01JD0000000000000000000002";
        for open in [
            format!("/srv/pill-hub-data/local-node/data/threads/{thread}/notes.md"),
            "/srv/pill-hub-data/local-node/data/threads".to_owned(),
            format!("/srv/pill-hub-data/local-node/data/sandbox-packs/{thread}/pack.tar"),
            "/srv/pill-hub-data/local-node/data/sandbox-packs".to_owned(),
            format!("file:///SRV/pill-hub-data/Local-Node/Data/Threads/{thread}/notes.md"),
        ] {
            assert!(!super::names_hub_data(uploads, &open), "{open}");
        }
        for walled in [
            "/srv/pill-hub-data/local-node".to_owned(),
            "/srv/pill-hub-data/local-node/data".to_owned(),
            "/srv/pill-hub-data/local-node/key".to_owned(),
            "/srv/pill-hub-data/local-node/id".to_owned(),
            "/srv/pill-hub-data/local-node/node.log".to_owned(),
            "/srv/pill-hub-data/local-node/data/node.sqlite3".to_owned(),
            "/srv/pill-hub-data/local-node/data/homes/claude/auth.json".to_owned(),
            "/srv/pill-hub-data/local-node/threads".to_owned(),
            "/srv/pill-hub-data/data/threads".to_owned(),
            format!("/srv/pill-hub-data/uploads/local-node/data/threads/{thread}/notes.md"),
        ] {
            assert!(super::names_hub_data(uploads, &walled), "{walled}");
        }
        // The same in a hub's `.pill/hub`, by its shape alone.
        for open in [format!("~/.pill/hub/local-node/data/threads/{thread}/notes.md"), "~/.pill/hub/local-node/data/sandbox-packs".to_owned(), format!("/Users/ana/.pill/hub/local-node/data/threads/{thread}")] {
            assert!(!names_pill_data(&open), "{open}");
        }
        for walled in [
            "~/.pill/hub",
            "~/.pill/hub/record.db",
            "~/.pill/hub/local-node",
            "~/.pill/hub/local-node/key",
            "~/.pill/hub/local-node/data",
            "~/.pill/hub/local-node/data/node.sqlite3",
            "~/.pill/hub/local-node/data/homes/codex/auth.json",
            "/srv/app/.pill/hub/local-node/key",
        ] {
            assert!(names_pill_data(walled), "{walled}");
        }
    }

    /// R1: the hub's data reached by a link is named both as written and as
    /// it really is.
    #[cfg(unix)]
    #[test]
    fn the_hubs_own_data_is_named_by_a_link_and_as_it_is() {
        let scratch = std::env::temp_dir().join(format!("pill-hub-data-link-{}-{}", std::process::id(), line!()));
        let _ = std::fs::remove_dir_all(&scratch);
        let real = scratch.join("real-hub");
        std::fs::create_dir_all(real.join("uploads")).unwrap();
        std::fs::write(real.join("record.db"), "RECORD").unwrap();
        let link = scratch.join("linked-hub");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let uploads = link.join("uploads");
        let real = std::fs::canonicalize(&real).unwrap();
        let at = |dir: &std::path::Path, rest: &str| format!("{}/{rest}", dir.display());
        for walled in [at(&link, "record.db"), at(&link, "local.key"), at(&link, "uploads/ab/plan.txt"), at(&real, "record.db"), at(&real, "keys.db"), at(&real, "uploads/ab/plan.txt"), real.display().to_string()] {
            assert!(super::names_hub_data(&uploads, &walled), "{walled}");
        }
        for open in [at(&scratch, "other/record.db"), at(&std::fs::canonicalize(&scratch).unwrap(), "notes.txt")] {
            assert!(!super::names_hub_data(&uploads, &open), "{open}");
        }
        let _ = std::fs::remove_dir_all(&scratch);
    }

    /// R1: uploads kept straight in a folder the system shares with
    /// everything (the temporary one here) wall the uploads alone, never
    /// the folder they lie in.
    #[test]
    fn uploads_in_a_shared_folder_wall_the_uploads_alone() {
        let temp = std::env::temp_dir();
        let uploads = temp.join("uploads");
        let at = |dir: &std::path::Path, rest: &str| format!("{}/{rest}", dir.display().to_string().trim_end_matches(['/', '\\']));
        assert!(super::names_hub_data(&uploads, &at(&temp, "uploads/ab/plan.txt")));
        assert!(super::names_hub_data(&uploads, &at(&temp, "uploads")));
        assert!(!super::names_hub_data(&uploads, &at(&temp, "other.txt")));
        assert!(!super::names_hub_data(&uploads, &temp.display().to_string()));
        // Uploads straight under the machine's root: never the root whole.
        let at_root = std::path::Path::new("/uploads");
        assert!(super::names_hub_data(at_root, "/uploads/x"));
        assert!(!super::names_hub_data(at_root, "/etc/hosts"));
        assert!(!super::names_hub_data(at_root, "/"));
    }

    /// Backlog M4: uploads kept straight in a folder shared with everything
    /// still wall, by name, what the hub keeps at its top beside them (its
    /// record files and keys) and its local node's folder, but for that
    /// node's threads' own folders; nothing else of the folder.
    #[test]
    fn a_hubs_own_files_beside_uploads_in_a_shared_folder_are_walled() {
        let temp = std::env::temp_dir();
        let uploads = temp.join("uploads");
        let at = |rest: &str| format!("{}/{rest}", temp.display().to_string().trim_end_matches(['/', '\\']));
        let thread = "thr_01JD0000000000000000000002";
        for walled in ["record.db", "RECORD.DB-wal", "keys.db", "transcripts.db-shm", "sessions.db", "git_handoffs.sqlite3", "local.key", "master.key", "relay-identity.key", "local-node", "local-node/key", "local-node/data/node.sqlite3", "agent_managed", "Agent_Managed/prj_x/id_ed25519", "agent_managed/known_hosts"] {
            assert!(super::names_hub_data(&uploads, &at(walled)), "{walled}");
        }
        for open in ["other.txt".to_owned(), "record.db.bak".to_owned(), "notes/record.db".to_owned(), "work/local.key".to_owned(), format!("local-node/data/threads/{thread}/notes.md"), "local-node/data/sandbox-packs".to_owned(), "run/x.pid".to_owned(), "pages".to_owned(), "homes/a".to_owned(), "work/agent_managed/key".to_owned()] {
            assert!(!super::names_hub_data(&uploads, &at(&open)), "{open}");
        }
        // Under the machine's root: nothing at its top by name.
        assert!(!super::names_hub_data(std::path::Path::new("/uploads"), "/record.db"));
    }

    /// Backlog M1 (`#34035`): a path given from the home folder (`~/...`)
    /// is the home folder's own, so a hub's data in the home
    /// (`install.sh`'s `~/.local/share/pill-hub`) is held by that name too.
    #[test]
    fn a_hubs_data_in_the_home_is_named_from_tilde_too() {
        let home = std::path::Path::new("/home/ana");
        let walls = super::HubDataWalls::of_in(&home.join(".local/share/pill-hub/uploads"), Some(home));
        for walled in ["~/.local/share/pill-hub", "~/.local/share/pill-hub/record.db", "~/.LOCAL/share/pill-hub/local.key", "~/.local/share/pill-hub/uploads/ab/plan.txt", "/home/ana/.local/share/pill-hub/keys.db"] {
            assert!(walls.matches(walled), "{walled}");
        }
        for open in ["~/.local/share/pill-hub/local-node/data/threads/thr_01JD0000000000000000000002/notes.md", "~/.local/share/other/record.db", "~/notes.md", "~", "/srv/pill-hub/record.db"] {
            assert!(!walls.matches(open), "{open}");
        }
        // With no home known, `~` is left as written.
        let homeless = super::HubDataWalls::of_in(&home.join(".local/share/pill-hub/uploads"), None);
        assert!(!homeless.matches("~/.local/share/pill-hub/record.db"));
        assert!(homeless.matches("/home/ana/.local/share/pill-hub/record.db"));
    }

    /// Where a Windows machine says a path leads is weighed as its folders
    /// are written.
    #[test]
    fn a_path_a_windows_machine_resolved_reads_as_its_folders_do() {
        for (said, plain) in [(r"\\?\C:\work\weather", r"C:\work\weather"), (r"\\?\UNC\server\share\w", r"\\server\share\w"), (r"C:\work", r"C:\work"), ("/home/sam/w", "/home/sam/w")] {
            assert_eq!(super::plain_path(said), plain);
        }
    }

    /// Backlog M2/M3 (`#34035`): a Windows `\\?\` (or `\\?\UNC\`) path is
    /// read as the path it names, so a home's `.pill` is caught in it; and
    /// a Mac's root's home (`/var/root`) and Fedora Atomic's homes
    /// (`/var/home/<user>`) are homes too.
    #[test]
    fn verbatim_windows_paths_and_other_homes_name_a_homes_pill() {
        for walled in [
            "\\\\?\\C:\\Users\\ana\\.pill",
            "\\\\?\\c:\\users\\ana\\.PILL\\node.log",
            "//?/C:/Users/ana/.pill",
            "/var/root/.pill",
            "/var/root/.pill/node.log",
            "/private/var/root/.pill",
            "/var/home/ana/.pill",
            "/var/home/ana/.pill/config.toml",
            "file:///System/Volumes/Data/private/var/root/.pill",
        ] {
            assert!(names_pill_data(walled), "{walled}");
        }
        for open in ["/var/root/work/.pill", "/var/home/ana/code/app/.pill", "/var/lib/.pill", "\\\\?\\C:\\work\\repo\\.pill", "\\\\?\\UNC\\server\\share\\.pill"] {
            assert!(!names_pill_data(open), "{open}");
        }
        assert_eq!(super::path_parts("\\\\?\\UNC\\server\\share\\x"), ["server", "share", "x"]);
        assert_eq!(super::path_parts("\\\\?\\C:\\Users\\ana"), ["C:", "Users", "ana"]);
        assert_eq!(thread_dir_ids("\\\\?\\C:\\Users\\ana\\.pill\\node\\threads\\thr_01JD0000000000000000000002\\a.md"), ["thr_01JD0000000000000000000002"]);
    }

    /// Walls depth-1: everything in a home folder's `.pill` is Pill's own
    /// (a log beside the node's state too, which a node of before the walls
    /// would read), refused by its shape before any machine is asked, in
    /// any home a machine names; but for its threads' own folders, which go
    /// on to the threads' walls.
    #[test]
    fn all_of_a_homes_pill_folder_is_named_by_its_shape() {
        for walled in [
            "~/.pill/node.log",
            "~/.PILL/Node.Log",
            "/Users/ana/.pill/node.log",
            "/home/ana/.pill/config.toml",
            "/root/.pill/pill-node.pid",
            "C:\\Users\\ana\\.pill\\node.log",
            "c:/users/ana/.pill/logs/today.log",
            "file:///System/Volumes/Data/Users/ana/.pill/node.log",
            "~/.pill/sandbox-packs/x",
            "~/.pill/threads/thr_01JD0000000000000000000002/notes.md",
            "~/.pill/node/node.log",
        ] {
            assert!(names_pill_data(walled), "{walled}");
        }
        for open in [
            "~/.pill/node/threads/thr_01JD0000000000000000000002/notes.md",
            "/Users/ana/.pill/node/sandbox-packs/thr_01JD0000000000000000000002/pack.tar",
            "C:\\Users\\ana\\.pill\\node\\threads",
            "/Users/ana/code/.pill/node.log",
            "/home/ana/src/app/.pill/config.toml",
            "/srv/.pill/node.log",
            "/Users/.pill/node.log",
            "/data/home/ana/.pill/node.log",
        ] {
            assert!(!names_pill_data(open), "{open}");
        }
    }

    #[test]
    fn a_threads_folder_is_named_by_its_shape() {
        let thread = "thr_01JD0000000000000000000002";
        assert!(!names_pill_data(&format!("~/.pill/node/threads/{thread}/notes.md")));
        assert_eq!(thread_dir_ids(&format!("~/.pill/node/threads/{thread}/notes.md")), vec![thread.to_owned()]);
    }
}

#[cfg(test)]
mod agent_reads_tests {
    use super::{lines_held, Files, MANY_CONNECTED};
    use crate::keys::{Kek, Keys};
    use crate::outbox::Outbox;
    use pill_proto::wire::{FilePiece, HubFrame, NodeFrame, FILES_AGENT_READS_FEATURE};
    use pill_proto::NodeId;
    use std::sync::Arc;
    use std::time::Duration;

    /// Two machines and a cloud sandbox's link paired and connected: the
    /// files, what each was sent, and their ids.
    fn three(name: &str) -> (Files2, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("pill-files-rf1-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let keys = Keys::open_with_key(&dir.join("keys.db"), &dir.join("local.key"), Kek::random().unwrap()).unwrap();
        let ids: Vec<NodeId> = (1..=3).map(|n| pill_proto::IdGen::new().id(n)).collect();
        let rows: Vec<pill_proto::Node> = ids
            .iter()
            .zip(["studio", "laptop", "sandbox-x"])
            .map(|(id, name)| serde_json::from_value(serde_json::json!({ "id": id, "name": name, "public_key": "", "rev": pill_proto::Revision::ZERO, "created_rev": pill_proto::Revision::ZERO })).unwrap())
            .collect();
        keys.mirror(&rows, &[]);
        let outbox = Outbox::default();
        let files = Files::new(outbox.clone(), Arc::new(keys));
        let mut sent = Vec::new();
        for id in &ids {
            let (line, got) = outbox.line();
            files.note_agent_managed(id, None);
            outbox.put(id, 1, line);
            sent.push(got);
        }
        (Files2 { files, ids, sent }, dir)
    }

    struct Files2 {
        files: Arc<Files>,
        ids: Vec<NodeId>,
        sent: Vec<tokio::sync::mpsc::Receiver<crate::outbox::Out>>,
    }

    async fn next_order(sent: &mut tokio::sync::mpsc::Receiver<crate::outbox::Out>) -> HubFrame {
        loop {
            match sent.try_recv() {
                Ok(crate::outbox::Out::Frame(text)) => return serde_json::from_str::<HubFrame>(&text).unwrap(),
                _ => tokio::time::sleep(Duration::from_millis(5)).await,
            }
        }
    }

    /// Named by nothing, a read goes to the one machine of the owner's
    /// connected: a cloud sandbox's link (a thread's own) is never counted
    /// among them, and is still read when it is named, or is all there is.
    #[tokio::test]
    async fn a_read_naming_no_machine_passes_over_sandbox_links() {
        let (w, dir) = three("default");
        let (studio, laptop, sandbox) = (w.ids[0].clone(), w.ids[1].clone(), w.ids[2].clone());
        w.files.note_features(&sandbox, &[], true);
        w.files.note_features(&studio, &[], false);
        w.files.note_features(&laptop, &[], false);
        assert_eq!(w.files.node_named(None, None), Err(MANY_CONNECTED.to_owned()), "two of the owner's machines");
        w.files.forget_node(&laptop);
        let _ = w.files.outbox.take(&laptop, 1);
        assert_eq!(w.files.node_named(None, None), Ok(studio.clone()), "the sandbox's link is not counted");
        assert_eq!(w.files.node_named(Some("sandbox-x"), None), Ok(sandbox.clone()), "named, it is read");
        let record = crate::record::Record::stopped();
        assert_eq!(w.files.node_resolved(&record, &pill_proto::Actor::Hub, None, None).await, Ok(studio));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A machine of the owner's that says it writes for agents is written
    /// on; a cloud sandbox's link never is, whatever it says; one welcomed
    /// again without it, or let go, is not.
    #[tokio::test]
    async fn agent_writes_are_taken_from_the_owners_machines_alone() {
        let (w, dir) = three("agent-writes");
        let (studio, laptop, sandbox) = (w.ids[0].clone(), w.ids[1].clone(), w.ids[2].clone());
        let writes = [pill_proto::wire::FILES_AGENT_WRITES_FEATURE.to_owned()];
        w.files.note_features(&studio, &writes, false);
        w.files.note_features(&sandbox, &writes, true);
        w.files.note_features(&laptop, &[], false);
        assert!(w.files.takes_agent_writes(&studio));
        assert!(!w.files.takes_agent_writes(&sandbox), "never a sandbox's link");
        assert!(!w.files.takes_agent_writes(&laptop), "a machine from before");
        w.files.forget_node(&studio);
        assert!(!w.files.takes_agent_writes(&studio) && !w.files.holds(&studio), "let go with the rest");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A read by lines of a node from before agent reads is cut here from
    /// plain pieces of bytes: the node is sent no line it would not know.
    #[tokio::test]
    async fn a_read_by_lines_of_an_older_node_is_cut_from_its_pieces() {
        let (mut w, dir) = three("older-lines");
        let studio = w.ids[0].clone();
        w.files.note_features(&studio, &[], false);
        let record = crate::record::Record::stopped();
        let body: String = (1..=20).map(|n| format!("row {n}\n")).collect();
        let files = w.files.clone();
        let asked = files.agent_read(&record, None, &pill_proto::Actor::Hub, "files.read_from_node", serde_json::json!({ "node": "studio", "path": "/srv/log.txt", "start_line": 3, "end_line": 4 }));
        let sent = &mut w.sent[0];
        let answer = async {
            let HubFrame::ReadFile(read) = next_order(sent).await else { panic!("not a file read") };
            assert!(!read.by_lines() && read.offset == 0, "{read:?}");
            files.answered(&studio, NodeFrame::FilePiece(FilePiece { id: read.id, path: read.path, size: body.len() as u64, length: body.len() as u64, text: Some(body.clone()), ..FilePiece::default() }));
        };
        let (got, ()) = tokio::time::timeout(Duration::from_secs(5), async { tokio::join!(asked, answer) }).await.expect("answered");
        let got = got.unwrap();
        assert_eq!(got["piece"]["text"], "     3\trow 3\n     4\trow 4\n", "{got}");
        assert_eq!((got["piece"]["total_lines"].as_u64(), got["piece"]["truncated"].as_bool()), (Some(20), Some(false)));

        // Asked wrongly: refused before any machine is asked.
        let why = files.agent_read(&record, None, &pill_proto::Actor::Hub, "files.read_from_node", serde_json::json!({ "node": "studio", "path": "/srv/log.txt", "tail_lines": 3, "start_line": 1 })).await.unwrap_err();
        assert!(why.contains("tail_lines"), "{why}");
        // Deeper than one level, or a search: never sent to it.
        let why = files.agent_read(&record, None, &pill_proto::Actor::Hub, "files.list_on_node", serde_json::json!({ "node": "studio", "path": "/srv", "depth": 3 })).await.unwrap_err();
        assert!(why.contains("update pill.dev"), "{why}");
        let why = files.agent_read(&record, None, &pill_proto::Actor::Hub, "files.grep", serde_json::json!({ "node": "studio", "path": "/srv", "query": "x" })).await.unwrap_err();
        assert!(why.contains("update pill.dev"), "{why}");
        assert!(w.sent[0].try_recv().is_err(), "nothing more went to the machine");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Hill-Climb 18A: a connected machine's folder named `att_x`, full or
    /// not, is that machine's to read: sent to it as named, and never told
    /// the hub's upload words nor pointed at `attachment_file`.
    #[tokio::test]
    async fn a_machines_att_folder_is_read_on_it_without_the_hubs_upload_hint() {
        let (mut w, dir) = three("att-folder");
        let studio = w.ids[0].clone();
        w.files.note_features(&studio, &[], false);
        let record = crate::record::Record::stopped();
        let files = w.files.clone();
        for (path, refused) in [("/srv/att_x/a.txt", None), ("att_x/a.txt", Some("att_x/a.txt: name a full path, or one under ~"))] {
            let asked = files.agent_read(&record, None, &pill_proto::Actor::Hub, "files.read_from_node", serde_json::json!({ "node": "studio", "path": path }));
            let sent = &mut w.sent[0];
            let answer = async {
                let HubFrame::ReadFile(read) = next_order(sent).await else { panic!("not a file read") };
                assert_eq!(read.path, path, "sent as named");
                let piece = match refused {
                    Some(why) => FilePiece { id: read.id, path: read.path, error: Some(why.to_owned()), ..FilePiece::default() },
                    None => FilePiece { id: read.id, path: read.path, size: 2, length: 2, text: Some("ok".into()), ..FilePiece::default() },
                };
                files.answered(&studio, NodeFrame::FilePiece(piece));
            };
            let (got, ()) = tokio::time::timeout(Duration::from_secs(5), async { tokio::join!(asked, answer) }).await.expect("answered");
            let said = match &got {
                Ok(read) => read.to_string(),
                Err(why) => why.clone(),
            };
            assert_eq!(got.is_err(), refused.is_some(), "{path}: {said}");
            assert!(!said.contains("attachment_file") && !said.contains("node \"hub\"") && !said.contains("upload"), "{path}: {said}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A node that reads for agents is sent the read by lines, the deep
    /// listing and the search whole, and a search's matches come back as
    /// they stream, cut to `limit` and said to be cut.
    #[tokio::test]
    async fn a_current_node_is_sent_lines_trees_and_searches_whole() {
        let (mut w, dir) = three("current");
        let studio = w.ids[0].clone();
        w.files.note_features(&studio, &[FILES_AGENT_READS_FEATURE.to_owned()], false);
        assert!(w.files.takes_agent_reads(&studio));
        let record = crate::record::Record::stopped();
        let files = w.files.clone();

        let asked = files.agent_read(&record, None, &pill_proto::Actor::Hub, "files.read_from_node", serde_json::json!({ "node": "studio", "path": "/srv/log.txt", "tail_lines": 5 }));
        let sent = &mut w.sent[0];
        let answer = async {
            let HubFrame::ReadFile(read) = next_order(sent).await else { panic!("not a file read") };
            assert_eq!((read.tail_lines, read.length, read.unrestricted), (Some(5), Some(pill_proto::NODE_READ_MOST), true));
            files.answered(&studio, NodeFrame::FilePiece(FilePiece { id: read.id, path: read.path, text: Some("x\n".into()), start_line: Some(9), end_line: Some(9), total_lines: Some(9), ..FilePiece::default() }));
        };
        let (got, ()) = tokio::time::timeout(Duration::from_secs(5), async { tokio::join!(asked, answer) }).await.expect("answered");
        assert_eq!(got.unwrap()["piece"]["total_lines"], 9);

        let asked = files.agent_read(&record, None, &pill_proto::Actor::Hub, "files.list_on_node", serde_json::json!({ "node": "studio", "path": "/srv", "depth": 9, "glob": "*.rs" }));
        let sent = &mut w.sent[0];
        let answer = async {
            let HubFrame::ListFolder(list) = next_order(sent).await else { panic!("not a listing") };
            assert_eq!((list.depth, list.glob.as_deref(), list.limit), (Some(pill_proto::NODE_TREE_DEPTH_MOST), Some("*.rs"), Some(pill_proto::NODE_TREE_LIMIT)));
            files.answered(&studio, NodeFrame::FolderPage(pill_proto::wire::FolderPage { id: list.id, path: list.path, ..Default::default() }));
        };
        let (got, ()) = tokio::time::timeout(Duration::from_secs(5), async { tokio::join!(asked, answer) }).await.expect("answered");
        assert!(got.is_ok(), "{got:?}");

        let asked = files.agent_read(&record, None, &pill_proto::Actor::Hub, "files.grep", serde_json::json!({ "node": "studio", "path": "~/src", "query": "TODO", "glob": "*.rs", "context_lines": 9, "limit": 2 }));
        let sent = &mut w.sent[0];
        let answer = async {
            let HubFrame::SearchFiles(search) = next_order(sent).await else { panic!("not a search") };
            assert!(search.unrestricted && search.allowed_threads.is_none() && search.within.is_empty(), "{search:?}");
            assert_eq!((search.what, search.limit, search.context_lines, search.glob.as_deref()), (pill_proto::wire::SearchWhat::Contents, Some(3), Some(5), Some("*.rs")));
            let hit = |n: u64| pill_proto::wire::FileMatch { path: format!("a{n}.rs"), line: Some(n), text: Some("// TODO".into()), ..Default::default() };
            files.search_found(&studio, pill_proto::wire::SearchFound { id: search.id.clone(), matches: vec![hit(1), hit(2)], end: None });
            let end = pill_proto::wire::SearchEnd { via: "walk".into(), files: 7, matches: 3, limited: true, folder: Some("/home/ana/src".into()), ..Default::default() };
            files.search_found(&studio, pill_proto::wire::SearchFound { id: search.id, matches: vec![hit(3)], end: Some(end) });
        };
        let (got, ()) = tokio::time::timeout(Duration::from_secs(5), async { tokio::join!(asked, answer) }).await.expect("answered");
        let got = got.unwrap();
        assert_eq!(got["matches"].as_array().unwrap().len(), 2, "{got}");
        assert_eq!((got["truncated"].as_bool(), got["path"].as_str(), got["files_searched"].as_u64()), (Some(true), Some("/home/ana/src"), Some(7)));
        assert!(files.searching.lock().unwrap().is_empty(), "nothing left waiting");
        // The hub's own kept files are not searched.
        let why = files.agent_read(&record, None, &pill_proto::Actor::Hub, "files.grep", serde_json::json!({ "node": "hub", "path": "/srv", "query": "x" })).await.unwrap_err();
        assert!(why.contains("not searched"), "{why}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A search let go before the machine said it ended (a call cancelled,
    /// a turn stopped, a wait run out) is stopped on the machine; no more
    /// than [`super::SEARCHES_PER_NODE_MOST`] go at once on one machine.
    #[tokio::test]
    async fn a_search_let_go_is_stopped_and_one_machine_runs_a_few_at_most() {
        let (mut w, dir) = three("search-bound");
        let studio = w.ids[0].clone();
        w.files.note_features(&studio, &[FILES_AGENT_READS_FEATURE.to_owned()], false);
        let record = crate::record::Record::stopped();
        let files = w.files.clone();
        let asked = files.agent_read(&record, None, &pill_proto::Actor::Hub, "files.grep", serde_json::json!({ "node": "studio", "path": "/srv", "query": "x" }));
        let sent = &mut w.sent[0];
        let search_id = {
            let started = async {
                let HubFrame::SearchFiles(search) = next_order(sent).await else { panic!("not a search") };
                search.id
            };
            // Its call let go of once the search went out.
            tokio::select! {
                _ = asked => panic!("never answered"),
                id = started => id,
            }
        };
        let HubFrame::StopSearch(stop) = tokio::time::timeout(Duration::from_secs(5), next_order(sent)).await.expect("stopped") else { panic!("not a stop") };
        assert_eq!(stop.id, search_id);
        assert!(files.searching.lock().unwrap().is_empty(), "nothing left waiting");

        // Four going on one machine: a fifth is refused at once, nothing sent.
        let held: Vec<_> = (0..super::SEARCHES_PER_NODE_MOST).map(|_| files.start_search(&studio).unwrap()).collect();
        let why = files.agent_read(&record, None, &pill_proto::Actor::Hub, "files.grep", serde_json::json!({ "node": "studio", "path": "/srv", "query": "x" })).await.unwrap_err();
        assert!(why.contains("already running") && why.contains("try again"), "{why}");
        let laptop = w.ids[1].clone();
        assert!(files.start_search(&laptop).is_ok(), "another machine's are its own");
        drop(held);
        assert!(files.start_search(&studio).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A search its machine's restart cut hears so at once, and nothing is
    /// sent to stop it there: the process that ran it is gone.
    #[tokio::test]
    async fn a_search_cut_by_a_restart_is_not_stopped_on_the_machine() {
        let (mut w, dir) = three("search-restart");
        let studio = w.ids[0].clone();
        w.files.note_features(&studio, &[FILES_AGENT_READS_FEATURE.to_owned()], false);
        let record = crate::record::Record::stopped();
        let files = w.files.clone();
        let asked = files.agent_read(&record, None, &pill_proto::Actor::Hub, "files.grep", serde_json::json!({ "node": "studio", "path": "/srv", "query": "x" }));
        let sent = &mut w.sent[0];
        let restarts = async {
            let HubFrame::SearchFiles(_) = next_order(sent).await else { panic!("not a search") };
            files.node_restarted(&studio, 2);
        };
        let (got, ()) = tokio::time::timeout(Duration::from_secs(5), async { tokio::join!(asked, restarts) }).await.expect("heard at once");
        assert_eq!(got.unwrap_err(), super::MACHINE_WENT_AWAY);
        assert!(files.searching.lock().unwrap().is_empty(), "nothing left waiting");
        assert!(w.sent[0].try_recv().is_err(), "nothing more went to the machine");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A place named reads on the node it names, else the paired machine
    /// named like it; one away is said to be away, never read on another
    /// machine connected (RF-1 M9).
    #[tokio::test]
    async fn a_place_reads_on_its_own_machine_or_none() {
        let (w, dir) = three("place-node");
        let (studio, laptop) = (w.ids[0].clone(), w.ids[1].clone());
        let place = |name: &str, node: Option<&NodeId>| -> pill_proto::Place {
            let mut place: pill_proto::Place = serde_json::from_value(serde_json::json!({
                "id": "plc_01JD0000000000000000000006", "provider": "", "name": name, "where": "away", "at_once": 1, "when_full": { "then": "next" }, "state": "on",
                "rev": 1, "created_rev": 1,
            }))
            .unwrap();
            place.node = node.cloned();
            place
        };
        let record = crate::record::Record::stopped();
        let hub = pill_proto::Actor::Hub;
        // Its node, though another is named like it.
        assert_eq!(w.files.node_resolved(&record, &hub, None, Some(&place("studio", Some(&laptop)))).await, Ok(laptop.clone()));
        // No node: the one named like it.
        assert_eq!(w.files.node_resolved(&record, &hub, None, Some(&place("studio", None))).await, Ok(studio.clone()));
        // Named after none: refused, never another machine.
        let why = w.files.node_resolved(&record, &hub, None, Some(&place("the cellar", None))).await.unwrap_err();
        assert!(why.contains("names no paired machine"), "{why}");
        // Its node away: away, though others are connected.
        let _ = w.files.outbox.take(&laptop, 1);
        let why = w.files.node_resolved(&record, &hub, None, Some(&place("studio", Some(&laptop)))).await.unwrap_err();
        assert!(why.contains("is away"), "{why}");
        // A machine named outright wins over the place.
        assert_eq!(w.files.node_resolved(&record, &hub, Some("studio"), Some(&place("x", Some(&laptop)))).await, Ok(studio));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_start_holds_the_lines_asked_for_once_they_are_all_there() {
        assert!(!lines_held(b"a\nb\n", 3, 4, 100));
        assert!(lines_held(b"a\nb\nc\nd\n", 3, 4, 100));
        assert!(!lines_held(b"a\nb\nc\n", 3, 4, 100));
        assert!(lines_held(b"a\nb\nccccccccccc", 3, u32::MAX, 5));
    }
}

#[cfg(test)]
mod binary_piece_tests {
    use super::{kept_bytes, offer_piece_bytes, RELAY_BLOCK};
    use pill_proto::wire::FilePiece;

    fn movie(n: usize) -> Vec<u8> {
        // Never UTF-8: a video's bytes, as `kept_bytes` must take them.
        (0..n).map(|i| if i % 7 == 0 { 0xff } else { (i * 31 % 251) as u8 }).collect()
    }

    #[test]
    fn a_kept_files_block_is_read_as_its_bytes_and_text_stays_text() {
        let dir = std::env::temp_dir().join(format!("pill-kept-bytes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let whole = movie(600 * 1024);
        let file = dir.join("movie.mp4");
        std::fs::write(&file, &whole).unwrap();

        // One pill.link block in one piece, its bytes as they are and no base64 made.
        let (piece, raw) = kept_bytes("r", &file, "movie.mp4", 0, Some(RELAY_BLOCK));
        assert_eq!((piece.size, piece.length, piece.offset), (whole.len() as u64, RELAY_BLOCK, 0));
        assert!(piece.base64.is_none() && piece.text.is_none() && piece.error.is_none(), "{piece:?}");
        assert_eq!(raw.as_deref(), Some(&whole[..RELAY_BLOCK as usize]));
        // The last block is the rest; past the end, nothing.
        let (piece, raw) = kept_bytes("r", &file, "movie.mp4", RELAY_BLOCK, Some(RELAY_BLOCK));
        assert_eq!(raw.as_deref(), Some(&whole[RELAY_BLOCK as usize..]));
        assert_eq!(piece.length, whole.len() as u64 - RELAY_BLOCK);
        // At most 1 MiB a piece, as a node's own read; 64 KiB when no length is asked.
        assert_eq!(kept_bytes("r", &file, "movie.mp4", 0, Some(8 << 20)).1.map(|b| b.len()), Some(whole.len().min(1 << 20)));
        assert_eq!(kept_bytes("r", &file, "movie.mp4", 0, None).1.map(|b| b.len()), Some(64 << 10));

        // Text is text, as `pill_files::read_at` gives it, cut before a character it would split.
        let notes = dir.join("notes.txt");
        std::fs::write(&notes, "héllo").unwrap();
        let (piece, raw) = kept_bytes("r", &notes, "notes.txt", 0, Some(2));
        assert_eq!((piece.text.as_deref(), piece.length, raw), (Some("h"), 1, None));
        let read_at = pill_files::read_at("r", &notes, "notes.txt", 0, Some(2));
        assert_eq!((read_at.text, read_at.length), (piece.text, piece.length));

        // A file that is not there says so in `read_at`'s own words, and offers nothing.
        let (gone, raw) = kept_bytes("r", &dir.join("gone.mp4"), "gone.mp4", 0, None);
        assert_eq!(gone.error, pill_files::read_at("r", &dir.join("gone.mp4"), "gone.mp4", 0, None).error);
        assert!(gone.error.is_some() && raw.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_machines_piece_is_decoded_once_for_a_line_that_takes_bytes_and_left_alone_elsewhere() {
        use base64::Engine as _;
        let bytes = movie(RELAY_BLOCK as usize);
        let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
        let piece = || FilePiece { id: "f".into(), path: "~/movie.mp4".into(), size: 9 << 20, length: RELAY_BLOCK, base64: Some(b64.clone()), ..FilePiece::default() };

        // No line in scope (an agent's read, a line that did not say `binary_bytes`): base64 as ever.
        let mut plain = piece();
        offer_piece_bytes(&mut plain);
        assert_eq!(plain.base64.as_deref(), Some(b64.as_str()));

        // A line that takes bytes: decoded once, offered, and the piece leaves base64 out.
        let (taken, raw) = pill_sync::raw::scope(async {
            let mut taken = piece();
            offer_piece_bytes(&mut taken);
            taken
        })
        .await;
        assert!(taken.base64.is_none());
        assert_eq!(taken.length, RELAY_BLOCK);
        assert_eq!(raw.as_deref(), Some(bytes.as_slice()));

        // A failed piece, or text, offers nothing even there.
        let (failed, raw) = pill_sync::raw::scope(async {
            let mut failed = FilePiece { error: Some("no such file".into()), ..piece() };
            offer_piece_bytes(&mut failed);
            let mut text = FilePiece { base64: None, text: Some("words".into()), ..piece() };
            offer_piece_bytes(&mut text);
            (failed, text)
        })
        .await;
        assert_eq!((failed.0.base64.as_deref(), failed.1.text.as_deref(), raw), (Some(b64.as_str()), Some("words"), None));
    }
}

#[cfg(test)]
mod scope_revision_tests {
    use super::Files;
    use crate::keys::{Kek, Keys};
    use crate::outbox::Outbox;
    use pill_proto::{Actor, Command, Envelope, ThreadId};
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    /// TEAR-W9-FU1: a caller's scope is kept under the record's revision
    /// it was read at and served only while the record is still there: at
    /// that revision, the same scope again, read once; once a compartment
    /// is sealed (well within [`super::SCOPE_KEPT`]), worked out again at
    /// once, the sealed thread gone from it and from what a listing of a
    /// `threads` folder may reach. One scope is kept per caller.
    /// A scratch folder of this test's own, let go however the test ends.
    struct Scratch(std::path::PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            static MADE: AtomicU32 = AtomicU32::new(0);
            let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
            let dir = std::env::temp_dir().join(format!("pill-files-{name}-{}-{nanos}-{}", std::process::id(), MADE.fetch_add(1, Ordering::Relaxed)));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[tokio::test]
    async fn a_scope_is_served_only_at_the_revision_it_was_read_at() {
        let scratch = Scratch::new("scope-rev");
        let dir = scratch.0.clone();
        let clock = Arc::new(crate::clock::ManualClock::at(1_800_000_000_000));
        let path = dir.join("record.db");
        let owner = crate::record::init(&path, "A workspace", "Its owner", clock.as_ref()).unwrap();
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let grouping = crate::transcripts::Grouping { every: Duration::from_millis(5), most: 1_000, backlog: 10_000 };
        let transcripts = crate::transcripts::Transcripts::open(&dir.join("transcripts.db"), grouping, Outbox::with_bound(64), tx.clone()).unwrap();
        let record = crate::record::Record::open(&path, transcripts.said().unwrap(), clock, tx, false, pill_proto::DEFAULT_REGISTRY_NUDGE_MS, pill_record::DEFAULT_BOARD_SWEEP_MS).unwrap();
        let keys = Keys::open_with_key(&dir.join("keys.db"), &dir.join("local.key"), Kek::random().unwrap()).unwrap();
        let files = Files::new(Outbox::default(), Arc::new(keys));
        let me = Actor::Member { member: owner };
        let n = AtomicU32::new(0);
        let send = |name: &str, args: serde_json::Value| {
            let command: Command = serde_json::from_value(serde_json::json!({ "name": name, "args": args })).unwrap();
            let id = format!("c{}", n.fetch_add(1, Ordering::Relaxed));
            let (record, me) = (record.clone(), me.clone());
            async move { record.apply(Envelope::new(id, me, command)).await.unwrap() }
        };
        let made = |applied: pill_proto::Applied| match applied.output {
            pill_proto::Output::Created { row } => row.id,
            other => panic!("{other:?}"),
        };
        let open = made(send("project.create", serde_json::json!({ "name": "Open" })).await);
        let client_b = made(send("project.create", serde_json::json!({ "name": "Client B" })).await);
        let wall = made(send("compartment.create", serde_json::json!({ "name": "B", "sealed": false })).await);
        send("project.set_compartment", serde_json::json!({ "project": client_b, "compartment": wall })).await;
        let worker = ThreadId::parse(&made(send("thread.create", serde_json::json!({ "project": open, "title": "Open work" })).await)).unwrap();
        let other = made(send("thread.create", serde_json::json!({ "project": client_b, "title": "Client B work" })).await);
        let actor = Actor::Thread { thread: worker.clone() };
        let kept_for_worker = || files.scopes.lock().unwrap().iter().filter(|(k, ..)| *k == worker.to_string()).count();

        let first = files.scope(&record, &actor).await.unwrap();
        assert!(first.seen.as_deref().unwrap().contains(&other), "an unsealed compartment's thread is seen");
        let again = files.scope(&record, &actor).await.unwrap();
        assert!(Arc::ptr_eq(first.seen.as_ref().unwrap(), again.seen.as_ref().unwrap()), "the record unchanged: the kept scope is served");
        assert_eq!(kept_for_worker(), 1);

        let before = record.revision();
        send("compartment.update", serde_json::json!({ "compartment": wall, "sealed": true })).await;
        assert_ne!(record.revision(), before);
        let sealed = files.scope(&record, &actor).await.unwrap();
        assert!(!Arc::ptr_eq(first.seen.as_ref().unwrap(), sealed.seen.as_ref().unwrap()), "worked out again once the record moved");
        assert!(!sealed.seen.as_deref().unwrap().contains(&other), "sealed: gone from the scope at once, not ten seconds on");
        let allowed = files.walls_for(&record, &actor, Some(&worker), "~/.pill/node/threads/", true).await.unwrap();
        assert!(!allowed.contains(&other) && allowed.contains(&worker.to_string()), "{allowed:?}");
        assert_eq!(kept_for_worker(), 1, "one scope kept per caller, the older let go");

        // A newer scope of the caller's, kept by a later read that ended
        // first, is never overwritten by an older one ending after it.
        let ahead = pill_proto::Revision(record.revision().0 + 1_000);
        let newer = super::Scope { seen: Some(Arc::default()), roots: Arc::default(), active: Arc::default() };
        {
            let mut scopes = files.scopes.lock().unwrap();
            scopes.retain(|(k, ..)| *k != worker.to_string());
            scopes.push_back((worker.to_string(), ahead, std::time::Instant::now(), newer.clone()));
        }
        let older = files.scope(&record, &actor).await.unwrap();
        assert!(!Arc::ptr_eq(older.seen.as_ref().unwrap(), newer.seen.as_ref().unwrap()), "not at the record's revision: never served");
        let scopes = files.scopes.lock().unwrap();
        let kept: Vec<_> = scopes.iter().filter(|(k, ..)| *k == worker.to_string()).collect();
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].1, ahead, "the newer scope stays");
        assert!(Arc::ptr_eq(kept[0].3.seen.as_ref().unwrap(), newer.seen.as_ref().unwrap()));
    }
}

#[cfg(test)]
mod download_pieces_tests {
    //! A download link's file read in pieces as its caller's own read
    //! ([`Files::agent_pieces`]): never the hub's kept files by path; a
    //! cloud sandbox thread's relative path in its sandbox's workspace; a
    //! thread's walls held again before every piece; a file whose size
    //! changes mid-read cut off.
    use super::{AgentPieces, Files, FILE_CHANGED};
    use crate::file_stream::PieceReader;
    use crate::keys::{Kek, Keys};
    use crate::outbox::Outbox;
    use crate::record::Record;
    use pill_proto::wire::{FilePiece, HubFrame, NodeFrame, ReadFile};
    use pill_proto::{Actor, Command, Envelope, NodeId, ThreadId};
    use serde_json::json;
    use std::sync::Arc;
    use std::time::Duration;

    struct World {
        files: Arc<Files>,
        ids: Vec<NodeId>,
        sent: Vec<tokio::sync::mpsc::Receiver<crate::outbox::Out>>,
        record: Record,
        me: Actor,
        dir: std::path::PathBuf,
        _transcripts: crate::transcripts::Transcripts,
    }

    impl Drop for World {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    impl World {
        /// A record, and two machines and a cloud sandbox's link paired
        /// and connected (`studio`, `laptop`, `sandbox-x`).
        fn start(name: &str) -> World {
            let dir = std::env::temp_dir().join(format!("pill-files-download-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let clock = Arc::new(crate::clock::ManualClock::at(1_800_000_000_000));
            let path = dir.join("record.db");
            let owner = crate::record::init(&path, "A workspace", "Its owner", clock.as_ref()).unwrap();
            let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
            let grouping = crate::transcripts::Grouping { every: Duration::from_millis(5), most: 1_000, backlog: 10_000 };
            let transcripts = crate::transcripts::Transcripts::open(&dir.join("transcripts.db"), grouping, Outbox::with_bound(64), tx.clone()).unwrap();
            let record = Record::open(&path, transcripts.said().unwrap(), clock, tx, false, pill_proto::DEFAULT_REGISTRY_NUDGE_MS, pill_record::DEFAULT_BOARD_SWEEP_MS).unwrap();
            let keys = Keys::open_with_key(&dir.join("keys.db"), &dir.join("local.key"), Kek::random().unwrap()).unwrap();
            let ids: Vec<NodeId> = (1..=3).map(|n| pill_proto::IdGen::new().id(n)).collect();
            let rows: Vec<pill_proto::Node> = ids
                .iter()
                .zip(["studio", "laptop", "sandbox-x"])
                .map(|(id, name)| serde_json::from_value(json!({ "id": id, "name": name, "public_key": "", "rev": pill_proto::Revision::ZERO, "created_rev": pill_proto::Revision::ZERO })).unwrap())
                .collect();
            keys.mirror(&rows, &[]);
            let outbox = Outbox::default();
            let files = Files::new(outbox.clone(), Arc::new(keys));
            let mut sent = Vec::new();
            for id in &ids {
                let (line, got) = outbox.line();
                files.note_agent_managed(id, None);
                outbox.put(id, 1, line);
                sent.push(got);
            }
            files.note_features(&ids[0], &[], false);
            files.note_features(&ids[1], &[], false);
            files.note_features(&ids[2], &[], true);
            World { files, ids, sent, record, me: Actor::Member { member: owner }, dir, _transcripts: transcripts }
        }

        async fn made(&self, id: &str, command: serde_json::Value) -> String {
            let command: Command = serde_json::from_value(command).unwrap();
            match self.record.apply(Envelope::new(id.to_owned(), self.me.clone(), command)).await.unwrap().output {
                pill_proto::Output::Created { row } => row.id,
                other => panic!("{other:?}"),
            }
        }

        async fn applied(&self, id: &str, command: serde_json::Value) {
            let command: Command = serde_json::from_value(command).unwrap();
            self.record.apply(Envelope::new(id.to_owned(), self.me.clone(), command)).await.unwrap();
        }
    }

    async fn next_read(sent: &mut tokio::sync::mpsc::Receiver<crate::outbox::Out>) -> ReadFile {
        loop {
            match sent.try_recv() {
                Ok(crate::outbox::Out::Frame(text)) => match serde_json::from_str::<HubFrame>(&text).unwrap() {
                    HubFrame::ReadFile(read) => return read,
                    _ => continue,
                },
                _ => tokio::time::sleep(Duration::from_millis(5)).await,
            }
        }
    }

    /// Answers the next read sent to `node`: a file of `size` bytes whose
    /// piece is `text`. The read it answered.
    async fn answer(files: &Files, node: &NodeId, sent: &mut tokio::sync::mpsc::Receiver<crate::outbox::Out>, size: u64, text: &str) -> ReadFile {
        let read = next_read(sent).await;
        files.answered(node, NodeFrame::FilePiece(FilePiece { id: read.id.clone(), path: read.path.clone(), size, length: text.len() as u64, text: Some(text.into()), ..FilePiece::default() }));
        read
    }

    async fn within<T>(work: impl std::future::Future<Output = T>) -> T {
        tokio::time::timeout(Duration::from_secs(10), work).await.expect("answered in time")
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_hubs_kept_files_are_linked_by_attachment_never_by_path() {
        let mut w = World::start("hub");
        let project = w.made("p", json!({ "name": "project.create", "args": { "name": "Builds" } })).await;
        let thread: ThreadId = w.made("t", json!({ "name": "thread.create", "args": { "project": project, "title": "Ship" } })).await.parse().unwrap();
        for actor in [Actor::Thread { thread }, w.me.clone()] {
            let why = w.files.agent_pieces(&w.record, &actor, &crate::registry::Machines::Any, "/uploads/app.zip", Some("hub"), None).await.err().expect("refused");
            assert!(why.contains("`attachment`"), "{why}");
        }
        assert!(w.sent.iter_mut().all(|sent| sent.try_recv().is_err()), "no machine was asked");
    }

    /// A thread in a cloud sandbox names a path in its workspace with no
    /// machine: read there, on its sandbox's link alone, as its own read;
    /// a later piece whose machine says another size is refused.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_sandbox_threads_relative_path_is_read_in_its_workspace_and_a_changed_size_is_refused() {
        let mut w = World::start("sandbox");
        let project = w.made("p", json!({ "name": "project.create", "args": { "name": "Builds" } })).await;
        let thread: ThreadId = w.made("t", json!({ "name": "thread.create", "args": { "project": project, "title": "Ship" } })).await.parse().unwrap();
        let link = w.ids[2].clone();
        w.files.sandbox_stub.lock().unwrap().insert(thread.clone(), crate::sandbox_links::ThreadSandboxLink { link: link.clone(), workspace: Some("/workspace".into()) });
        let actor = Actor::Thread { thread: thread.clone() };
        let files = w.files.clone();
        let sent = &mut w.sent[2];
        let (made, read) = within(async { tokio::join!(files.agent_pieces(&w.record, &actor, &crate::registry::Machines::Any, "build/app.zip", None, None), answer(&files, &link, sent, 10, "a")) }).await;
        let (pieces, size): (AgentPieces, u64) = made.expect("found");
        assert_eq!(size, 10);
        assert_eq!(pieces.name, "app.zip");
        assert_eq!((read.path.as_str(), read.offset, read.length, read.thread.as_ref()), ("/workspace/build/app.zip", 0, Some(1), Some(&thread)));
        assert!(read.unrestricted && read.allowed_threads.as_deref() == Some(&[thread.to_string()][..]), "{read:?}");

        let (piece, read) = within(async { tokio::join!(pieces.piece(1, 9), answer(&files, &link, sent, 10, "bcdefghij")) }).await;
        assert_eq!(piece.unwrap(), b"bcdefghij");
        assert_eq!((read.path.as_str(), read.offset), ("/workspace/build/app.zip", 1));

        // Grown since: cut off, never passed off as whole.
        let (piece, _) = within(async { tokio::join!(pieces.piece(1, 9), answer(&files, &link, sent, 12, "bcdefghij")) }).await;
        assert_eq!(piece.unwrap_err(), FILE_CHANGED);
        assert!(w.sent[0].try_recv().is_err() && w.sent[1].try_recv().is_err(), "never read on a machine of the owner's");
    }

    /// A thread's walls are held again before every piece: once the thread
    /// whose own folder it reads is sealed away mid-download, the next
    /// piece is refused before its machine is asked.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_wall_raised_mid_download_refuses_the_next_piece_before_the_machine_is_asked() {
        let mut w = World::start("walls");
        let open = w.made("p1", json!({ "name": "project.create", "args": { "name": "Builds" } })).await;
        let vault = w.made("p2", json!({ "name": "project.create", "args": { "name": "Client books" } })).await;
        let reader: ThreadId = w.made("t1", json!({ "name": "thread.create", "args": { "project": open, "title": "Ship" } })).await.parse().unwrap();
        let other: ThreadId = w.made("t2", json!({ "name": "thread.create", "args": { "project": vault, "title": "Books" } })).await.parse().unwrap();
        let path = format!("/srv/state/threads/{other}/build.bin");
        let studio = w.ids[0].clone();
        w.made("n1", json!({ "name": "node.pair", "args": { "id": studio, "name": "studio", "public_key": format!("sha256:{}", "1".repeat(64)) } })).await;
        let actor = Actor::Thread { thread: reader.clone() };
        let files = w.files.clone();
        let sent = &mut w.sent[0];
        let (made, read) = within(async { tokio::join!(files.agent_pieces(&w.record, &actor, &crate::registry::Machines::Any, &path, Some("studio"), None), answer(&files, &studio, sent, 10, "a")) }).await;
        let (pieces, _) = made.expect("seen: read");
        assert_eq!(read.path, path);
        let mut allowed = read.allowed_threads.clone().unwrap_or_default();
        allowed.sort();
        let mut both = vec![reader.to_string(), other.to_string()];
        both.sort();
        assert_eq!(allowed, both, "held to its own folder and the one it names");
        let (piece, _) = within(async { tokio::join!(pieces.piece(1, 4), answer(&files, &studio, sent, 10, "bcde")) }).await;
        assert_eq!(piece.unwrap(), b"bcde");

        let wall = w.made("c", json!({ "name": "compartment.create", "args": { "name": "Client", "sealed": true } })).await;
        w.applied("seal", json!({ "name": "project.set_compartment", "args": { "project": vault, "compartment": wall } })).await;
        let why = within(pieces.piece(5, 5)).await.unwrap_err();
        assert_eq!(why, super::thread_dir_missing(&path), "refused as a file not there");
        assert!(w.sent[0].try_recv().is_err(), "the machine was never asked for it");
    }

    /// A thread's file read in pieces on its project's Agent-Managed server,
    /// named by its id: whose thread it is, is asked again before every piece
    /// the record moved on before. Once the thread is another project's, the
    /// next piece is refused in the words of a machine not there, the server
    /// not asked for it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_thread_moved_off_its_server_mid_download_reads_no_further_piece_there() {
        let mut w = World::start("server");
        let shop = w.made("p1", json!({ "name": "project.create", "args": { "name": "Shop" } })).await;
        let other = w.made("p2", json!({ "name": "project.create", "args": { "name": "Other" } })).await;
        let thread = w.made("t", json!({ "name": "thread.create", "args": { "project": shop, "title": "Ship" } })).await;
        let server = w.ids[0].clone();
        w.made("n1", json!({ "name": "node.pair", "args": { "id": server, "name": "studio", "public_key": format!("sha256:{}", "1".repeat(64)) } })).await;
        w.files.note_agent_managed(&server, Some(Some(shop.parse().unwrap())));
        let actor = Actor::Thread { thread: thread.parse().unwrap() };
        let files = w.files.clone();
        let (made, read) = within(async { tokio::join!(files.agent_pieces(&w.record, &actor, &crate::registry::Machines::Any, "/srv/build.bin", Some(server.as_str()), None), answer(&files, &server, &mut w.sent[0], 10, "a")) }).await;
        let (pieces, _) = made.expect("its project's own server: read");
        assert_eq!(read.path, "/srv/build.bin");

        // The record moved on, the thread still the server's project's.
        w.applied("named", json!({ "name": "thread.rename", "args": { "thread": thread, "title": "Ship it" } })).await;
        let (piece, _) = within(async { tokio::join!(pieces.piece(1, 4), answer(&files, &server, &mut w.sent[0], 10, "bcde")) }).await;
        assert_eq!(piece.unwrap(), b"bcde");

        w.applied("moved", json!({ "name": "thread.move", "args": { "thread": thread, "project": other } })).await;
        let why = within(pieces.piece(5, 5)).await.unwrap_err();
        assert_eq!(why, super::NO_SUCH_MACHINE);
        assert!(w.sent[0].try_recv().is_err(), "the server was never asked for it");
    }
}

/// What waits on a machine that comes back as another process
/// ([`Files::node_restarted`]), and what one that restarts refuses.
#[cfg(test)]
mod node_restarted_tests {
    use super::{Files, IntegrationCallError, GATES_READ, MACHINE_WENT_AWAY};
    use crate::keys::{Kek, Keys};
    use crate::outbox::{Out, Outbox};
    use pill_proto::integrations_exec::{restarting_reason, stopping_reason, IntegrationAnswer, IntegrationOp, IntegrationResult, INTEGRATION_EXEC_FEATURE};
    use pill_proto::wire::{FilePiece, HubFrame, NodeFrame, ReadFile};
    use pill_proto::NodeId;
    use std::sync::Arc;
    use std::time::Duration;
    use tokio::sync::mpsc::Receiver;

    struct Rig {
        files: Arc<Files>,
        outbox: Outbox,
        node: NodeId,
        dir: std::path::PathBuf,
    }

    impl Drop for Rig {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    impl Rig {
        fn new(name: &str) -> Rig {
            Rig::with(name, Outbox::default())
        }

        fn with(name: &str, outbox: Outbox) -> Rig {
            let dir = std::env::temp_dir().join(format!("pill-files-restarted-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let keys = Keys::open_with_key(&dir.join("keys.db"), &dir.join("local.key"), Kek::random().unwrap()).unwrap();
            let files = Files::new(outbox.clone(), Arc::new(keys));
            let node: NodeId = pill_proto::IdGen::new().id(1);
            files.note_agent_managed(&node, None);
            Rig { files, outbox, node, dir }
        }

        fn dials(&self, conn: u64) -> Receiver<Out> {
            let (line, sent) = self.outbox.line();
            self.outbox.put(&self.node, conn, line);
            sent
        }

        /// Asks for a file under `id`, bound to its connection or not, until
        /// it went out on `sent`.
        async fn asks(&self, id: &'static str, bound: bool, sent: &mut Receiver<Out>) -> tokio::task::JoinHandle<Result<NodeFrame, String>> {
            let (files, node) = (self.files.clone(), self.node.clone());
            let asked = tokio::spawn(async move {
                let order = HubFrame::ReadFile(ReadFile { id: id.into(), path: "/a".into(), ..ReadFile::default() });
                if bound { files.ask_on_connection(&node, id.into(), order).await } else { files.ask_within(&node, id.into(), order, Duration::from_secs(60)).await }
            });
            let HubFrame::ReadFile(read) = next(sent).await else { panic!("a read") };
            assert_eq!(read.id, id);
            asked
        }

        fn answers(&self, id: &str) {
            self.files.answered(&self.node, NodeFrame::FilePiece(FilePiece { id: id.into(), path: "/a".into(), ..FilePiece::default() }));
        }
    }

    async fn next(sent: &mut Receiver<Out>) -> HubFrame {
        let out = tokio::time::timeout(Duration::from_secs(5), sent.recv()).await.expect("sent").expect("its line stands");
        let Out::Frame(text) = out else { panic!("a frame") };
        serde_json::from_str(&text).unwrap()
    }

    /// What was staged on a node is discarded: all an earlier hub left, as it
    /// first connects to this one; then each fetch's given up, at once or as
    /// it is back. One that does not take it is sent nothing.
    #[tokio::test]
    async fn a_node_is_told_what_staged_on_it_will_never_be_used() {
        use pill_proto::wire::{GitBundleDiscard, GIT_BUNDLE_DISCARD_FEATURE, GIT_HANDOFF_FEATURE};
        let rig = Rig::new("discard");
        let says = |features: &[&str]| rig.files.note_features(&rig.node, &features.iter().map(|f| (*f).to_owned()).collect::<Vec<_>>(), false);
        let comes = |conn: u64| {
            let sent = rig.dials(conn);
            rig.files.discard_left_staged(&rig.node);
            sent
        };
        let named = |tokens: &[&str]| HubFrame::GitBundleDiscard(GitBundleDiscard { tokens: tokens.iter().map(|t| (*t).to_owned()).collect(), all: false });
        let give_up = |token: &str| rig.files.discard_staged(&rig.node, vec![token.to_owned()]);

        says(&[GIT_HANDOFF_FEATURE]);
        let mut sent = comes(1);
        give_up("gh-old");
        assert!(sent.try_recv().is_err(), "a node from before it");

        // Updated: told of everything there, once.
        says(&[GIT_HANDOFF_FEATURE, GIT_BUNDLE_DISCARD_FEATURE]);
        let mut sent = comes(2);
        assert_eq!(next(&mut sent).await, HubFrame::GitBundleDiscard(GitBundleDiscard { tokens: vec![], all: true }));
        give_up("gh-a");
        assert_eq!(next(&mut sent).await, named(&["gh-a"]));
        assert!(rig.outbox.take(&rig.node, 2));
        give_up("gh-b");
        give_up("gh-c");
        let mut sent = comes(3);
        assert_eq!(next(&mut sent).await, named(&["gh-b", "gh-c"]));
        let mut sent = comes(4);
        assert!(sent.try_recv().is_err(), "nothing more to say");

        // A sandbox's link away, all else its hello said let go of: owed all
        // the same, and never told of everything again.
        assert!(rig.outbox.take(&rig.node, 4));
        rig.files.forget_node_away(&rig.node);
        give_up("gh-d");
        says(&[GIT_HANDOFF_FEATURE, GIT_BUNDLE_DISCARD_FEATURE]);
        let mut sent = comes(5);
        assert_eq!(next(&mut sent).await, named(&["gh-d"]));
        assert!(sent.try_recv().is_err());
        rig.files.forget_node(&rig.node);
        assert!(!rig.files.holds(&rig.node));
    }

    /// A handoff's order its node's line took with it is sent again, the
    /// same, as the node is back: once on each connection, until answered. A
    /// node that may do it twice is sent again only what changes nothing;
    /// no other order ever is.
    #[tokio::test]
    async fn a_handoffs_order_lost_with_its_line_is_sent_again() {
        use pill_proto::wire::{GitBundleReadPiece, GitBundleStagePiece, GitBundleStaged, GitStageKind, GIT_HANDOFF_FEATURE, GIT_ORDER_REPLAY_FEATURE};
        let stage = || HubFrame::GitBundleStagePiece(GitBundleStagePiece { id: "stage".into(), thread: pill_proto::ThreadId::parse("thr_01JD0000000000000000000009").unwrap(), kind: GitStageKind::Bundle, token: None, offset: 0, base64: "YWJj".into() });
        let read = |id: &str, release: bool| HubFrame::GitBundleReadPiece(GitBundleReadPiece { id: id.into(), token: "gh-a".into(), offset: 0, length: 1, release });
        for replays in [true, false] {
            let rig = Rig::new(&format!("resend-{replays}"));
            let says: Vec<String> = [GIT_HANDOFF_FEATURE, GIT_ORDER_REPLAY_FEATURE][..if replays { 2 } else { 1 }].iter().map(|f| (*f).to_owned()).collect();
            rig.files.note_features(&rig.node, &says, false);
            let mut sent = rig.dials(1);
            let mut waiting = Vec::new();
            for (id, order) in [("stage", stage()), ("read", read("read", false)), ("release", read("release", true))] {
                let (files, node, asked) = (rig.files.clone(), rig.node.clone(), order.clone());
                waiting.push((id, tokio::spawn(async move { files.ask_within(&node, id.into(), asked, Duration::from_secs(60)).await })));
                assert_eq!(next(&mut sent).await, order);
            }
            let file = rig.asks("file", false, &mut sent).await;
            let expected = if replays { vec!["read", "release", "stage"] } else { vec!["read"] };
            for conn in [2, 3] {
                let mut sent = rig.dials(conn);
                rig.files.resend_unanswered(&rig.node, conn);
                rig.files.resend_unanswered(&rig.node, conn);
                let mut again = Vec::new();
                for _ in &expected {
                    again.push(next(&mut sent).await);
                }
                assert!(sent.try_recv().is_err(), "replays {replays}: nothing more, nor twice");
                let mut ids: Vec<String> = Vec::new();
                for frame in again {
                    match &frame {
                        HubFrame::GitBundleStagePiece(o) => {
                            assert_eq!(frame, stage(), "the same order");
                            ids.push(o.id.clone());
                        }
                        HubFrame::GitBundleReadPiece(o) => ids.push(o.id.clone()),
                        other => panic!("{other:?}"),
                    }
                }
                ids.sort();
                assert_eq!(ids, expected, "replays {replays}");
            }
            // Answered, it is sent no more.
            for (id, asked) in waiting {
                rig.files.answered(&rig.node, NodeFrame::GitBundleStaged(GitBundleStaged { id: id.into(), token: None, received: 0, error: None }));
                assert!(ended(asked).await.is_ok(), "{id}");
            }
            let mut sent = rig.dials(4);
            rig.files.resend_unanswered(&rig.node, 4);
            assert!(sent.try_recv().is_err());
            rig.answers("file");
            assert!(ended(file).await.is_ok());
            assert!(rig.files.waiting().is_empty());
        }
    }

    /// An order whose line ended as it was being queued, its node back on
    /// another at that very moment: sent again on that one, its answer is
    /// waited for there, and taken even where it came before the first line
    /// was found ended. One sent again nowhere was never sent.
    #[tokio::test]
    async fn an_order_sent_again_before_its_first_line_is_found_ended_keeps_its_answer() {
        use super::{Again, AskEnded};
        use pill_proto::wire::{GitBundlePiece, GitBundleReadPiece, GIT_HANDOFF_FEATURE, GIT_ORDER_REPLAY_FEATURE};
        let order = HubFrame::GitBundleReadPiece(GitBundleReadPiece { id: "read".into(), token: "gh-a".into(), offset: 0, length: 1, release: false });
        let text = serde_json::to_string(&order).unwrap();
        let answer = || NodeFrame::GitBundlePiece(GitBundlePiece { id: "read".into(), size: 1, base64: Some("YQ==".into()), ..Default::default() });
        #[derive(Clone, Copy, PartialEq, Debug)]
        enum Comes {
            /// Before the first line is found ended.
            Early,
            /// After it.
            Late,
            /// Never: the node is another process.
            Restarted,
        }
        for comes in [Comes::Early, Comes::Late, Comes::Restarted] {
            let rig = Rig::new(&format!("raced-{comes:?}"));
            rig.files.note_features(&rig.node, &[GIT_HANDOFF_FEATURE.to_owned(), GIT_ORDER_REPLAY_FEATURE.to_owned()], false);
            let _first = rig.dials(1);
            let mut lines = vec![];
            let (files, node) = (rig.files.clone(), rig.node.clone());
            let asked = rig.files.ask_sent(&rig.node, "read".into(), Duration::from_secs(5), (1, false), Again::of(&order, &text), || {
                let mut sent = rig.dials(2);
                rig.files.resend_unanswered(&rig.node, 2);
                let Ok(Out::Frame(again)) = sent.try_recv() else { panic!("{comes:?}: sent again on the new line") };
                assert_eq!(again, text);
                lines.push(sent);
                match comes {
                    Comes::Early => files.answered(&node, answer()),
                    Comes::Late => {
                        let (files, node) = (files.clone(), node.clone());
                        tokio::spawn(async move {
                            tokio::time::sleep(Duration::from_millis(50)).await;
                            files.answered(&node, answer());
                        });
                    }
                    Comes::Restarted => files.node_restarted(&node, 3),
                }
                Err(AskEnded::NotSent)
            })
            .await;
            match comes {
                Comes::Restarted => assert!(matches!(asked, Err(AskEnded::WentAway))),
                _ => assert!(matches!(asked, Ok(frame) if frame == answer()), "{comes:?}"),
            }
            assert!(rig.files.waiting().is_empty(), "{comes:?}");
        }
        // Nothing sent it again, or nothing may: said at once as never sent.
        let rig = Rig::new("raced-nowhere");
        for again in [Again::of(&order, &text), None] {
            let asked = tokio::time::timeout(Duration::from_secs(2), rig.files.ask_sent(&rig.node, "read".into(), Duration::from_secs(60), (1, false), again, || Err(AskEnded::NotSent))).await.expect("at once");
            assert!(matches!(asked, Err(AskEnded::NotSent)));
            assert!(rig.files.waiting().is_empty());
        }
    }

    async fn ended(asked: tokio::task::JoinHandle<Result<NodeFrame, String>>) -> Result<NodeFrame, String> {
        tokio::time::timeout(Duration::from_secs(2), asked).await.expect("heard at once, not after its wait").unwrap()
    }

    /// Whoever waits on an order sent to the process before hears at once
    /// that its machine went away; what went on the connection it came back
    /// on, or on a newer one, or to another machine, waits on.
    #[tokio::test]
    async fn what_was_asked_of_the_process_before_is_let_go_at_once() {
        let rig = Rig::new("let-go");
        let mut first = rig.dials(1);
        let before = rig.asks("before", false, &mut first).await;
        let bound = rig.asks("bound", true, &mut first).await;
        let (mut searched, _search) = rig.files.start_search(&rig.node).unwrap();
        // Its line ends: only what is bound to it is let go.
        rig.files.connection_ended(&rig.node, 1);
        assert_eq!(ended(bound).await.err().as_deref(), Some(MACHINE_WENT_AWAY));
        let mut second = rig.dials(2);
        let after = rig.asks("after", false, &mut second).await;
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(!before.is_finished(), "it waits on through a reconnect");
        assert!(matches!(searched.try_recv(), Err(tokio::sync::mpsc::error::TryRecvError::Empty)), "and so does a search");

        rig.files.node_restarted(&pill_proto::IdGen::new().id(9), 2);
        assert!(!before.is_finished(), "another machine's restart is its own");
        rig.files.node_restarted(&rig.node, 2);
        assert_eq!(ended(before).await.err().as_deref(), Some(MACHINE_WENT_AWAY));
        assert!(tokio::time::timeout(Duration::from_secs(2), searched.recv()).await.expect("let go at once").is_none());
        // Said late, once a newer connection is asked: that one waits on.
        let mut third = rig.dials(3);
        let newest = rig.asks("newest", false, &mut third).await;
        rig.files.node_restarted(&rig.node, 2);
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(!after.is_finished() && !newest.is_finished());
        for (id, asked) in [("after", after), ("newest", newest)] {
            rig.answers(id);
            assert!(matches!(ended(asked).await, Ok(NodeFrame::FilePiece(_))), "{id}");
        }
        assert!(rig.files.waiting().is_empty());
    }

    /// An integration's call whose machine's connection ends as it is queued
    /// was never sent: said as one that never ran, for want of its machine.
    #[tokio::test]
    async fn an_integrations_call_that_was_never_queued_never_ran() {
        let rig = Rig::with("unqueued", Outbox::with_bound(1));
        rig.files.note_features(&rig.node, &[INTEGRATION_EXEC_FEATURE.to_owned()], false);
        let _sent = rig.dials(1);
        // Its queue is full: the next frame has the connection cut, unsent.
        assert!(rig.outbox.send(&rig.node, &HubFrame::ReadFile(ReadFile::default())));
        let err = rig.files.integration_checked(&rig.node, IntegrationOp::HostCheck { host_proof: None }, Duration::from_secs(60)).await.unwrap_err();
        assert_eq!(err, IntegrationCallError::NotSent { why: MACHINE_WENT_AWAY.into(), transport: true });
        assert!(rig.files.waiting().is_empty());
    }

    /// Nor was one whose machine is away, or may not be sent it: only the first
    /// is for want of its machine.
    #[tokio::test]
    async fn an_integrations_call_refused_before_it_is_queued_never_ran() {
        let rig = Rig::new("refused-unqueued");
        let call = || rig.files.integration_checked(&rig.node, IntegrationOp::HostCheck { host_proof: None }, Duration::from_secs(60));
        let away = call().await.unwrap_err();
        assert!(away.not_sent() && away.is_transport(), "{away:?}");
        assert!(away.into_message().contains("is away"));
        let mut sent = rig.dials(1);
        let older = call().await.unwrap_err();
        assert!(older.not_sent() && !older.is_transport(), "{older:?}");
        assert!(older.into_message().contains("update this machine's pill.dev"));
        assert!(sent.try_recv().is_err(), "neither was queued");
    }

    /// One whose machine goes as its gates are read is for want of its
    /// machine too, never told its machine is from before.
    #[tokio::test]
    async fn an_integrations_call_whose_machine_goes_as_its_gates_are_read_never_ran() {
        let rig = Rig::new("gates-unqueued");
        rig.files.note_features(&rig.node, &[INTEGRATION_EXEC_FEATURE.to_owned()], false);
        let mut sent = rig.dials(1);
        let (reached, on) = rig.outbox.pause_at(GATES_READ);
        let call = tokio::spawn({
            let (files, node) = (rig.files.clone(), rig.node.clone());
            async move { files.integration_checked(&node, IntegrationOp::HostCheck { host_proof: None }, Duration::from_secs(60)).await }
        });
        tokio::time::timeout(Duration::from_secs(5), reached.notified()).await.expect("found there");
        assert!(rig.outbox.take(&rig.node, 1));
        on.notify_one();
        let gone = tokio::time::timeout(Duration::from_secs(2), call).await.expect("heard at once").unwrap().unwrap_err();
        assert_eq!(gone, IntegrationCallError::NotSent { why: super::away(&rig.files.name_of(&rig.node)), transport: true });
        assert!(sent.try_recv().is_err() && rig.files.waiting().is_empty(), "never queued");
    }

    /// An integration's call cut by its machine's restart hears so at once,
    /// as one that may have run; one that machine refused as it stopped or
    /// restarted never ran, for want of its machine alone.
    #[tokio::test]
    async fn an_integrations_call_is_told_apart_cut_by_a_restart_or_refused_before_it() {
        let rig = Rig::new("integration");
        rig.files.note_features(&rig.node, &[INTEGRATION_EXEC_FEATURE.to_owned()], false);
        let call = || {
            let (files, node) = (rig.files.clone(), rig.node.clone());
            tokio::spawn(async move { files.integration_checked(&node, IntegrationOp::HostCheck { host_proof: None }, Duration::from_secs(60)).await })
        };
        type Called = Result<IntegrationResult, IntegrationCallError>;
        async fn soon(asked: tokio::task::JoinHandle<Called>) -> Called {
            tokio::time::timeout(Duration::from_secs(2), asked).await.expect("heard at once").unwrap()
        }
        let mut first = rig.dials(1);
        let cut = call();
        let HubFrame::Integration(_) = next(&mut first).await else { panic!("an integration's order") };
        let mut second = rig.dials(2);
        rig.files.node_restarted(&rig.node, 2);
        assert_eq!(soon(cut).await, Err(IntegrationCallError::Transport(MACHINE_WENT_AWAY.into())), "it may have run");
        for (reason, never_ran) in [(restarting_reason("0.2.0"), true), (stopping_reason("told by a signal"), true), ("not signed in".to_owned(), false)] {
            let refused = call();
            let HubFrame::Integration(order) = next(&mut second).await else { panic!("an integration's order") };
            rig.files.answered(&rig.node, NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id, result: IntegrationResult::Refused { reason: reason.clone() } }));
            let got = soon(refused).await;
            if never_ran {
                let err = got.unwrap_err();
                assert!(err.not_sent() && err.is_transport(), "{err:?}");
                assert_eq!(err.into_message(), reason);
            } else {
                assert!(matches!(got, Ok(IntegrationResult::Refused { .. })), "{got:?}");
            }
        }
    }
}
