//! The link to every node.
//!
//! A node dials in over one WebSocket and speaks the frames in
//! `pill_proto::wire`. Its first frame is a hello with its id and its key.
//! It is accepted only if they are a paired node's; otherwise the connection
//! is closed with the reason and nothing else is read from it.
//!
//! The answer to a hello is a welcome with the last piece the hub holds for
//! each of the node's threads, so the node sends only what the hub lacks.
//! A second connection from the same node takes the place of the first. A
//! node that goes away is marked so; what happens to its running threads is
//! the runner's to decide, after a set time.

use std::collections::{HashMap, HashSet, VecDeque};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use pill_proto::remote_cua::CuaRpcReply;
use pill_proto::skills_mcp::{mcp_request_id, mcp_rpc_error, McpProxyReply, MCP_ACCESS_DENIED};
use pill_proto::version::{intersect_features, negotiate, Range};
use pill_proto::wire::{
    tool_catalog_hash, Ack, Carries, Heartbeat, Hello, HubFrame, JobOut, JobOutKind, NodeFrame, ToolCatalog, ToolResult, ToolsRef, Welcome, HELD_CATALOGS_MAX, TOOL_CATALOG_FEATURE,
    TOOL_CATALOG_MISSING, known_features, THREAD_BASES_FEATURE, WIRE_MIN_VERSION, WIRE_VERSION,
};
use pill_proto::{Millis, NodeId, ThreadId};
use serde::Serialize;
use tokio::net::TcpSocket;
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tokio_tungstenite::tungstenite::http::StatusCode;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::tungstenite::protocol::CloseFrame;
use tokio_tungstenite::tungstenite::Message;

use crate::clock::Clock;
use crate::files::ManagedMark;
use crate::keys::{Admit, Keys};
use crate::outbox::{Acks, Out, Outbox, Put, Speaks, NEWER_CONNECTION};
use crate::runner::delegation::CallSummary;
use crate::runner::Msg;
use crate::settings::NodeSettings;
use crate::transcripts::{Host, Meta, Taken, Transcripts};

/// How often a thread may show a gap before its pieces are left with the
/// node. Each of the first times, the connection is dropped so that the node
/// sends again from what the hub holds.
const GAP_RETRIES: u32 = 2;

/// How many times one node's connection may be dropped for gaps within
/// [`NODE_GAP_WINDOW_MS`], over all its threads. A node behind a hub that
/// lost pieces of many threads at once would otherwise be dropped
/// [`GAP_RETRIES`] times for each of them, and be away for all that time.
/// Past it, a thread's gap is recorded at once and the line stays up.
const NODE_GAP_CLOSES_MAX: usize = 4;
const NODE_GAP_WINDOW_MS: Millis = 5 * 60 * 1000;
// One thread's own retries fit within it.
const _: () = assert!(GAP_RETRIES as usize <= NODE_GAP_CLOSES_MAX);

/// The times one node's connection was dropped for a gap, within the last
/// [`NODE_GAP_WINDOW_MS`].
#[derive(Debug, Default)]
struct GapCloses {
    at: VecDeque<Millis>,
    /// Whether it has been said that this node's drops are held back, since
    /// it last was dropped.
    told: bool,
}

/// Whether a gap may drop a node's connection now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GapClose {
    /// Yes: it is counted.
    Close,
    /// No, it has been dropped as often as it may be: the first time this
    /// is said since it last was.
    Held { first: bool },
}

impl GapCloses {
    fn ask(&mut self, now: Millis) -> GapClose {
        while self.at.front().is_some_and(|&at| now.saturating_sub(at) >= NODE_GAP_WINDOW_MS) {
            self.at.pop_front();
        }
        if self.at.len() < NODE_GAP_CLOSES_MAX {
            self.at.push_back(now);
            self.told = false;
            return GapClose::Close;
        }
        GapClose::Held { first: !std::mem::replace(&mut self.told, true) }
    }

    /// Whether a drop of it still counts at `now`: one with none is as good
    /// as never dropped, and may be let go without changing what
    /// [`GapCloses::ask`] answers next.
    fn live(&self, now: Millis) -> bool {
        self.at.back().is_some_and(|&at| now.saturating_sub(at) < NODE_GAP_WINDOW_MS)
    }
}

/// A node as the hub sees it now.
#[derive(Clone, Debug, Default, Serialize)]
pub struct NodeNow {
    pub connected: bool,
    /// When its present connection was welcomed.
    pub since: Option<Millis>,
    /// When it went away, while it is away.
    pub away_since: Option<Millis>,
    pub last_seen: Option<Millis>,
    pub engine: String,
    pub version: String,
    pub carries: Carries,
    /// Whether its present connection said it runs an Isolated VM.
    pub microvm: bool,
    pub heartbeat: Option<Heartbeat>,
    /// When the hub read `heartbeat`, by its clock: None until the present
    /// connection's first. What a system job's progress is judged from.
    #[serde(skip)]
    pub heartbeat_read: Option<Millis>,
    /// How many times it has been welcomed since the hub started.
    pub welcomes: u64,
    /// What its last welcome cost: threads named, bytes, microseconds from
    /// the hello being read to the welcome being written.
    pub welcome_threads: u64,
    pub welcome_bytes: u64,
    pub welcome_us: u64,
    /// Frames of a kind this hub does not know, from a newer node. They
    /// are counted and otherwise ignored.
    pub unknown_frames: u64,
    /// The handshake (spec 19), read from a node of any version: its
    /// binary's version, the newest frames it speaks, what it can do.
    pub binary_version: String,
    pub protocol_version: u32,
    pub capabilities: Vec<String>,
    /// What its present connection can do beyond its frames, both sides
    /// having it (`wire::known_features()`: those every node says, and those
    /// it says only when its machine can, as `files_reveal`): `harness_ask`
    /// among them.
    pub features: Vec<String>,
    /// Its CPU, when it said (`x86_64`, `aarch64`).
    pub arch: Option<String>,
    /// The sandbox provider whose sandbox it runs in: never updated in place.
    pub sandbox: Option<String>,
    /// How its last update ended, as it said in its hello.
    pub update_outcome: Option<pill_proto::fleet::UpdateOutcome>,
    /// The last word on an update under way (`UpdateState`).
    pub update_report: Option<pill_proto::fleet::UpdateReport>,
    /// Which process of it was last welcomed ([`Hello::boot_id`]): None from
    /// a node from before. The hub's own, never shown.
    #[serde(skip)]
    pub boot_id: Option<String>,
    /// The node's own last look at its disk, logs and stores
    /// ([`NodeFrame::Diagnostics`]), bounded as it was read. Kept while the
    /// node is away and across its connections, so a node in trouble can
    /// still be read (`node.diagnostics`); shown nowhere else. Cleared at a
    /// hello that no longer says [`pill_proto::wire::NODE_DIAGNOSTICS_FEATURE`],
    /// and gone when the hub restarts (held in memory alone).
    #[serde(skip)]
    pub diagnostics: Option<pill_proto::node_diag::NodeDiagnostics>,
    /// When the hub read `diagnostics`, by its clock.
    #[serde(skip)]
    pub diagnostics_read: Option<Millis>,
}

/// Whether `hello` is of another process of its node than the one welcomed
/// before it, which said `before` ([`Hello::boot_id`]). The same id is the
/// same process, whatever else the hello says: an update's outcome is said
/// again until a welcome reaches the node. A node from before says no id:
/// there the outcome of an update alone tells.
fn is_another_process(before: Option<&str>, hello: &Hello) -> bool {
    match (before, hello.boot_id.as_deref()) {
        (None, None) => hello.update.is_some(),
        (before, now) => before != now,
    }
}

/// Whether the record has a thread living anywhere but on the machine `node`:
/// on another, or in a cloud sandbox of its own (never both,
/// `Thread::sandbox_provider`). One it names nowhere for lives nowhere yet. One
/// whose last turn the hub placed on no machine (`Thread::turn_off_machines`)
/// lives on none until its next is placed, whatever else its row names.
pub(crate) fn lives_elsewhere(row: &pill_proto::Thread, node: &NodeId) -> bool {
    row.turn_off_machines.is_some()
        || match &row.node {
            Some(named) => named != node,
            None => row.sandbox_provider.is_some(),
        }
}

/// What a read says of a node's update from its last word on it
/// (`hub.status`, `record.rows` of `nodes`): its state, the version and how
/// far it is. None unless one is under way or went wrong, so a node with
/// nothing to say of one reads as it always did. The node's own words for a
/// failure stay the hub's log's.
pub(crate) fn update_told(report: &pill_proto::fleet::UpdateReport) -> Option<serde_json::Value> {
    use pill_proto::fleet::NodeUpdateState as S;
    match report.state {
        S::Staging | S::Draining | S::Swapping | S::Failed | S::RolledBack => {}
        S::Current | S::Waiting | S::QueuedOffline | S::Done | S::Skipped | S::Unknown => return None,
    }
    let mut told = serde_json::json!({ "state": report.state, "version": report.version });
    if let Some(progress) = &report.progress {
        told["progress"] = serde_json::json!(progress);
    }
    Some(told)
}

/// A paired node, with how it is now.
#[derive(Clone, Debug, Serialize)]
pub struct NodeReport {
    pub id: NodeId,
    pub name: String,
    pub revoked: bool,
    pub paired_at: Millis,
    #[serde(flatten)]
    pub now: NodeNow,
}

/// A connection that was turned away.
#[derive(Clone, Debug, Serialize)]
pub struct Refusal {
    pub at: Millis,
    /// The id it gave, if it got as far as a hello.
    pub node: Option<NodeId>,
    pub reason: String,
}

/// Remote computer use through the hub ([`remote_cua`]): a child of this
/// module, so it reads the links as they stand.
#[path = "remote_cua.rs"]
mod remote_cua;
/// A person driving the desktop a thread holds ([`cua_takeover`]): a child of
/// this module, as [`remote_cua`] is.
#[path = "cua_takeover.rs"]
pub mod cua_takeover;
pub(crate) use remote_cua::thread_refusal as cua_thread_refusal;

/// When each machine was last seen ([`node_seen`]): a child of this module,
/// so it reads the nodes as they stand.
#[path = "node_seen.rs"]
mod node_seen;
pub use node_seen::WeakNodes;

struct Inner {
    keys: Arc<Keys>,
    transcripts: Transcripts,
    outbox: Outbox,
    /// The threads' seats at the gateway: what a node says its threads run
    /// or hold opens or closes them as it is read
    /// ([`crate::tokens::Tokens::note_node_state`]), never behind the
    /// runner's queue. Set once the hub has them.
    tokens: std::sync::OnceLock<Arc<crate::tokens::Tokens>>,
    /// The gateway told to ask again of a seat that changed, where the hub
    /// keeps one.
    gateway: std::sync::OnceLock<Arc<crate::gateway::Kept>>,
    runner: mpsc::UnboundedSender<Msg>,
    clock: Arc<dyn Clock>,
    hello: Duration,
    settings: NodeSettings,
    /// The hub's tools, for the calls nodes' threads make. Held weakly: the
    /// tools hold the way in, the consults and the asker, which hold these
    /// nodes; the hub ([`crate::Hub::tools`]) holds the tools while it runs.
    tools: std::sync::Weak<crate::tools::Tools>,
    past: Arc<crate::past::Past>,
    setup: Arc<crate::setup::Setup>,
    files: Arc<crate::files::Files>,
    /// System jobs asked of a node's harness, waiting for its answer.
    asks: Arc<crate::asker::Asks>,
    next_conn: AtomicU64,
    /// Barriers sent to sandboxes' links, waiting for their answers
    /// ([`Nodes::flush_sandbox_orders`]).
    barriers: Barriers,
    /// The next barrier's number, and of the settings a sandbox is welcomed
    /// with. It starts from the hub's clock, so such an id is never one a
    /// sandbox noted done before the hub started.
    next_barrier: AtomicU64,
    now: Mutex<HashMap<NodeId, NodeNow>>,
    /// When each node's present connection last said anything at all (any
    /// frame, a ping or a pong), by the hub's clock: stamped as each is
    /// read, without the lock on `now`, so a node streaming frames is
    /// heard even when it sends no heartbeat between them.
    heard: Mutex<HashMap<NodeId, Arc<AtomicI64>>>,
    /// When each machine was last seen, as the record is told it.
    seen: node_seen::Seen,
    /// The features each sandbox link connected now said (in common with
    /// the hub's), by its connection: a link is never in `now`, so what it
    /// does is read here ([`Nodes::says`]).
    link_features: Mutex<HashMap<NodeId, (u64, Vec<String>)>>,
    refused: Mutex<VecDeque<Refusal>>,
    refusals: AtomicU64,
    unread: AtomicU64,
    /// Frames a sandbox's link sent for a thread it does not run, dropped.
    foreign_link_frames: AtomicU64,
    /// The hub is stopping or restarting: no node is welcomed.
    draining: AtomicBool,
    /// The drain is a stop ([`STOPPING`]), not a restart ([`RESTARTING`]):
    /// what each node is told as its connection is closed or refused.
    stopping: AtomicBool,
    /// The hub moved away: no node is welcomed here again.
    moved: AtomicBool,
    /// Welcomed connections still being served, and a nudge when one ends:
    /// a drain waits for them, so that what each node sent is taken in.
    open: AtomicUsize,
    ended: tokio::sync::Notify,
    /// What nodes say of their machines in their hellos, kept one at a time
    /// in order.
    machine_line: std::sync::OnceLock<mpsc::UnboundedSender<pill_proto::command::NodeReported>>,
    /// Reports of Isolated VMs, counted and kept one at a time in order.
    vm_line: std::sync::OnceLock<mpsc::UnboundedSender<pill_proto::command::NodeVmReported>>,
    /// Reports of computer use, kept one at a time in order.
    cua_line: std::sync::OnceLock<mpsc::UnboundedSender<pill_proto::command::NodeCuaReported>>,
    /// Reports of what a machine's folder holds, kept one at a time in
    /// order.
    storage_line: std::sync::OnceLock<mpsc::UnboundedSender<pill_proto::command::NodeStorageReported>>,
    /// How each Mac's Spotlight exclusions stand, as `storage_line` is.
    spotlight_line: std::sync::OnceLock<mpsc::UnboundedSender<pill_proto::command::NodeSpotlightReported>>,
    /// OS permissions nodes say they lack or wait on, put to the owner as
    /// asks one at a time in order ([`crate::os_permission_asks`]).
    os_permission_line: std::sync::OnceLock<mpsc::UnboundedSender<(NodeId, pill_proto::wire::OsPermissionAlert)>>,
    /// The clients' lines: a thread's live pictures of the desktop go to
    /// those that have it open.
    lines: std::sync::OnceLock<crate::clients::Lines>,
    /// Each computer-use node's threads that hold or wait for its desktop,
    /// as it last said, and which of them it was last told are watched.
    cua_threads: Mutex<HashMap<NodeId, Vec<ThreadId>>>,
    cua_watch_sent: Mutex<HashMap<NodeId, Vec<ThreadId>>>,
    /// Remote computer use: calls of one place's threads to another
    /// machine's desktop ([`remote_cua`]).
    remote_cua: remote_cua::Router,
    /// Which screens drive a desktop in place of its thread's agent
    /// ([`cua_takeover`]).
    cua_takeovers: cua_takeover::Takeovers,
    /// What each cloud sandbox's link said it can do, under the connection
    /// that said it: a link is never in [`Inner::now`] (`with_now` passes
    /// it over), so [`Nodes::says_now`] reads its features here.
    sandbox_features: Mutex<HashMap<NodeId, (u64, Vec<String>)>>,
    /// Each node's connections dropped for gaps, lately ([`GapCloses`]).
    gap_closes: Mutex<HashMap<NodeId, GapCloses>>,
    /// The record, for a machine that joins with a token and for what a
    /// node says of its machine. Set once the hub has it.
    record: std::sync::OnceLock<crate::record::Record>,
    /// The Agent-Managed nodes connected (`Node::agent_managed`), with the
    /// project each is of, as each last said hello: none of them a machine
    /// of the workspace's. Noted with a node's line
    /// ([`Inner::note_and_put`]), under [`Inner::noting`].
    managed: Mutex<HashMap<NodeId, Option<pill_proto::ProjectId>>>,
    /// Whose each node was as of its last welcome that was let in
    /// ([`Inner::let_in`]): what one turned away puts back
    /// ([`Inner::let_go_turned_away`]), never what another turned away
    /// beside it noted. One not here was never let in with a mark.
    managed_let_in: Mutex<HashMap<NodeId, ManagedMark>>,
    /// The models harnesses signed in on nodes' own machines list, kept in
    /// the record one list at a time, in the order they came.
    harness_models: Arc<HarnessLists>,
    /// Its one writer, started as the hub reads its machines or with the first
    /// list, and ended with this.
    harness_models_writer: std::sync::OnceLock<ListsWriter>,
    /// Join attempts from each remote address, and from all of them: a
    /// guess at a token is turned away here, before the record is asked.
    join_from: crate::limit::Attempts,
    join_all: crate::limit::Attempts,
    /// Those with a token that lets machines in now, by the token.
    join_live: crate::limit::Attempts,
    /// Where usage nodes import from transcripts is kept.
    usage: std::sync::OnceLock<Arc<crate::usage::Requests>>,
    /// The rollout of updates, told what nodes say of theirs.
    fleet: std::sync::OnceLock<Arc<crate::fleet::Fleet>>,
    /// The way in (whose a thread's files are, where the hub keeps them)
    /// and the files each turn granted its node, for the files a node
    /// copies onto its machine ([`NodeFrame::ReadAttachment`]).
    staging: std::sync::OnceLock<(std::sync::Weak<crate::way_in::WayIn>, crate::attachments::Granted)>,
    /// The way in (the record, the skills' files) and the hub's skills each
    /// thread's last turn was given, for the files a node or link reads of
    /// them ([`NodeFrame::ReadSkillBlob`], [`NodeFrame::ReadSkillBundle`]).
    skills: std::sync::OnceLock<(std::sync::Weak<crate::way_in::WayIn>, Arc<crate::hub_skills::SkillGrants>)>,
    /// The hub's MCP servers ([`crate::mcp_proxy`]): each host sent what it
    /// runs as it is welcomed, and every proxied call and its answer.
    mcp: std::sync::OnceLock<Arc<crate::mcp_proxy::McpHub>>,
    /// The grants out, told of each node welcomed again before it shows
    /// connected ([`crate::grants::Grants::node_welcomed`]).
    grants: std::sync::OnceLock<Arc<crate::grants::Grants>>,
    /// Each node's reads of kept files going now.
    reads: crate::attachments::ReadGates,
    /// Routines' scripts on nodes: told of each paired node that comes and
    /// goes, and of what its watchers and runs say.
    routines: std::sync::OnceLock<mpsc::UnboundedSender<crate::routines::Msg>>,
    /// How long a line may be silent before it is pinged, and then cut
    /// ([`SILENT_PING`], [`SILENT_GRACE`]), and how long a write to it may
    /// wait ([`WRITE_TIMEOUT`]), in milliseconds: shorter in
    /// tests ([`Nodes::set_link_timeouts`]).
    silent_ping_ms: AtomicU64,
    silent_grace_ms: AtomicU64,
    write_timeout_ms: AtomicU64,
    /// Sidebar Pages' actions: told when a node comes back, so a refresh
    /// that waited for it goes.
    page_actions: std::sync::OnceLock<std::sync::Weak<crate::sidebar_page_actions::Actions>>,
    /// Connected built-ins kept at their pinned versions: told when a
    /// machine (never a sandbox's) comes back, so its installs are checked.
    integration_reconciler: std::sync::OnceLock<std::sync::Weak<crate::integrations::reconcile::IntegrationReconciler>>,
    /// The Agent-Managed nodes' tunnels: told when a machine joined with a
    /// token.
    agent_nodes: std::sync::OnceLock<std::sync::Weak<crate::agent_managed_nodes::AgentNodes>>,
    /// How often a reader held up on a frame pings its node ([`STALLED_PING`]),
    /// in milliseconds: shorter in tests.
    stalled_ping_ms: AtomicU64,
    /// What each thread's running actions were given, by block, until each
    /// ends: the files a finished one wrote are checked against the wiki's
    /// watched paths ([`Inner::note_written_files`]). Bounded.
    open_actions: Mutex<OpenActions>,
    /// Held while a connection's features are noted and its line put
    /// ([`Inner::note_and_put`]), and while a turned-away welcome or a
    /// link's end lets go of them ([`Inner::let_go_turned_away`],
    /// [`Inner::link_went_away`]): a line is never routable before what its
    /// hello said is noted, and nothing a newer connection noted is let go
    /// of for an older one. Held too while a node is shown connected or
    /// away and that is said ([`Inner::went_away`]), so an older
    /// connection's end never undoes what a newer one showed. Taken before
    /// every other lock here, with none held; never held across an
    /// `.await`.
    noting: Mutex<()>,
    /// The newest connection each paired node said hello on
    /// ([`Inner::note_hello`]), whether or not its line was put: what an
    /// older one says of the machine is passed over from then on
    /// ([`Inner::says_still`]). Changed and read under [`Inner::noting`]
    /// alone.
    hellos: Mutex<HashMap<NodeId, u64>>,
    /// The sandbox links whose line was put ([`Inner::put_link`]) and whose
    /// end is not said yet: each owes the runner one [`Msg::NodeDown`], said
    /// up or not. The runner passes over the end of an older connection, and
    /// its wait for a node away, while a newer one's line is routable: were
    /// that one to end before it is said up and say nothing, a turn open on
    /// the link would never be settled. Changed under [`Inner::noting`]
    /// alone, so the end is said once, whichever of the link's connections
    /// ends last ([`Inner::link_went_away`]). Never a paired node, even one
    /// that runs in a cloud sandbox.
    links_put: Mutex<HashSet<NodeId>>,
    /// As [`Inner::links_put`], the paired nodes whose line was put
    /// ([`Inner::note_and_put`]): each owes the runner a [`Msg::NodeDown`],
    /// shown connected or not, said by whichever of its connections ends
    /// last ([`Inner::went_away`]). Changed under [`Inner::noting`] alone.
    nodes_put: Mutex<HashSet<NodeId>>,
    /// Tests only: how long taking each frame read from a node waits first,
    /// in milliseconds, so a reader is held up on it.
    #[cfg(test)]
    slow_take_ms: AtomicU64,
    /// Tests only: a connection whose line is put stops before it is
    /// checked against the record ([`still_in`]), says so on the first
    /// signal, and goes on once the second is given.
    #[cfg(test)]
    before_still_in: Mutex<Option<(Arc<tokio::sync::Notify>, Arc<tokio::sync::Notify>)>>,
    /// Tests only: a sandbox's link whose line is put stops there, before
    /// its link-up's awaits, says so on the first signal, and goes on once
    /// the second is given.
    #[cfg(test)]
    after_link_put: Mutex<Option<(Arc<tokio::sync::Notify>, Arc<tokio::sync::Notify>)>>,
    /// Tests only: the next connection (a node's or a sandbox's link) whose
    /// line is taken as it ends stops there, before it is said to be away,
    /// says so on the first signal, and goes on once the second is given.
    /// That one alone.
    #[cfg(test)]
    before_went_away: Mutex<Option<(Arc<tokio::sync::Notify>, Arc<tokio::sync::Notify>)>>,
    /// Tests only: as `before_went_away`, the next connection (a node's or
    /// a sandbox's link) just let in as the present one, before its
    /// link-up's awaits.
    #[cfg(test)]
    after_shown: Mutex<Option<(Arc<tokio::sync::Notify>, Arc<tokio::sync::Notify>)>>,
}

/// The most threads whose running actions [`OpenActions`] keeps; past
/// it, the one noted longest ago is let go.
const OPEN_ACTION_THREADS_MOST: usize = 1_024;

/// The most running actions of one thread [`OpenActions`] keeps; past it,
/// the lowest block is let go.
const OPEN_ACTIONS_PER_THREAD_MOST: usize = 64;

/// The most calls one running action is kept with (a call typed anew as
/// it learns more); past it, the oldest is let go.
const OPEN_ACTION_INPUTS_MOST: usize = 8;

/// The most files one kept call names.
const OPEN_ACTION_FILES_MOST: usize = 64;

/// The most bytes [`OpenActions`] holds in all; past it, the threads noted
/// longest ago are let go, then the lowest blocks of the one noted now.
const OPEN_ACTION_BYTES_MOST: usize = 16 * 1024 * 1024;

/// What each thread's running actions were given, by block, kept only until
/// each ends (or its turn starts or ends), so a finished action's files are
/// known though its call came on an earlier piece. Only what is read of
/// each call ([`CallSummary`]): never a file's content or an edit's text,
/// and a block's newest shell command alone. In memory, bounded by count
/// and by bytes.
#[derive(Default)]
struct OpenActions {
    threads: HashMap<ThreadId, OpenThread>,
    noted: u64,
    bytes: usize,
}

#[derive(Default)]
struct OpenThread {
    at: u64,
    bytes: usize,
    blocks: HashMap<u64, Vec<CallSummary>>,
}

fn calls_bytes(calls: &[CallSummary]) -> usize {
    calls.iter().map(CallSummary::bytes).sum()
}

impl OpenActions {
    fn clear(&mut self, thread: &ThreadId) {
        if let Some(gone) = self.threads.remove(thread) {
            self.bytes -= gone.bytes;
        }
    }

    fn keep(&mut self, thread: &ThreadId, block: u64, mut call: CallSummary) {
        self.noted += 1;
        if !self.threads.contains_key(thread) && self.threads.len() >= OPEN_ACTION_THREADS_MOST {
            self.let_go_oldest(thread);
        }
        let open = self.threads.entry(thread.clone()).or_default();
        open.at = self.noted;
        let mut freed = 0;
        if !open.blocks.contains_key(&block) && open.blocks.len() >= OPEN_ACTIONS_PER_THREAD_MOST {
            if let Some(lowest) = open.blocks.keys().min().copied() {
                freed += open.blocks.remove(&lowest).map_or(0, |calls| calls_bytes(&calls));
            }
        }
        let calls = open.blocks.entry(block).or_default();
        if calls.len() >= OPEN_ACTION_INPUTS_MOST {
            freed += calls.remove(0).bytes();
        }
        // Only the newest command of a block is ever read.
        if call.command.is_some() {
            for older in calls.iter_mut() {
                if let Some(command) = older.command.take() {
                    freed += command.len();
                }
            }
        }
        call.files.truncate(OPEN_ACTION_FILES_MOST);
        let added = call.bytes();
        calls.push(call);
        open.bytes = open.bytes + added - freed;
        self.bytes = self.bytes + added - freed;
        while self.bytes > OPEN_ACTION_BYTES_MOST {
            if self.threads.len() > 1 {
                self.let_go_oldest(thread);
                continue;
            }
            let Some(open) = self.threads.get_mut(thread) else { break };
            let Some(lowest) = open.blocks.keys().min().copied() else { break };
            let gone = open.blocks.remove(&lowest).map_or(0, |calls| calls_bytes(&calls));
            open.bytes -= gone;
            self.bytes -= gone;
            if open.blocks.is_empty() {
                self.clear(thread);
                break;
            }
        }
    }

    /// Lets go of the thread noted longest ago, other than `keeping`.
    fn let_go_oldest(&mut self, keeping: &ThreadId) {
        let oldest = self.threads.iter().filter(|(thread, _)| *thread != keeping).min_by_key(|(_, open)| open.at).map(|(thread, _)| thread.clone());
        if let Some(oldest) = oldest {
            self.clear(&oldest);
        }
    }

    fn take(&mut self, thread: &ThreadId, block: u64) -> Vec<CallSummary> {
        let Some(open) = self.threads.get_mut(thread) else { return Vec::new() };
        let calls = open.blocks.remove(&block).unwrap_or_default();
        let gone = calls_bytes(&calls);
        open.bytes -= gone;
        self.bytes -= gone;
        if open.blocks.is_empty() {
            self.clear(thread);
        }
        calls
    }
}

/// Whether an action runs a shell command: its tool (`exec`), else, for a
/// node that gave none, the kind of call it kept.
fn runs_command(tool_id: Option<&str>, kind: Option<&str>) -> bool {
    match tool_id {
        Some(id) => id == "exec",
        None => kind == Some("exec"),
    }
}

/// What a running or finished action's call is kept as: what is read of it
/// ([`CallSummary::of_bounded`]), its command only when it runs one.
fn summary_of(tool_id: Option<&str>, call: &serde_json::Value) -> CallSummary {
    let kind = call.get("kind").and_then(serde_json::Value::as_str);
    CallSummary::of_bounded(call, OPEN_ACTION_FILES_MOST, runs_command(tool_id, kind))
}

/// The files a piece of a thread's transcript says were written: a
/// finished file-changing action's ([`crate::runner::delegation::summary_changed_files`]),
/// and a shell command's ([`crate::runner::delegation::exec_written_paths`],
/// its block's newest command), with every call its block was given
/// (`kept`, oldest first, then the piece's own); none for one that exited
/// with a failure. A `changes` entry's files.
fn written_files(piece: &pill_proto::wire::EntryFrame, mut kept: Vec<CallSummary>) -> Vec<String> {
    use pill_proto::transcript::{ActionState, EntryBody};
    match &piece.entry {
        Some(EntryBody::Action { state: ActionState::Done, tool_id, .. }) => {
            let detail = piece.detail.as_ref();
            if detail.and_then(|detail| detail.exit_code).is_some_and(|code| code != 0) {
                return Vec::new();
            }
            kept.extend(detail.and_then(|detail| detail.input.as_ref()).map(|input| summary_of(tool_id.as_deref(), input)));
            let mut files = crate::runner::delegation::summary_changed_files(tool_id.as_deref(), &kept);
            if runs_command(tool_id.as_deref(), kept.last().and_then(|call| call.kind.as_deref())) {
                if let Some(command) = kept.iter().rev().find_map(|call| call.command.as_deref()) {
                    files.extend(crate::runner::delegation::exec_written_paths(command));
                }
            }
            let mut seen: HashSet<String> = HashSet::new();
            files.retain(|file| !file.trim().is_empty() && seen.insert(file.clone()));
            files
        }
        Some(EntryBody::Changes { files, .. }) => files.iter().map(|file| file.path.clone()).filter(|path| !path.trim().is_empty()).collect(),
        _ => Vec::new(),
    }
}

/// The most a link timeout may be set to: a day. Far past any real one,
/// and an instant that far on never overflows.
const LINK_TIMEOUT_MOST_MS: u64 = 86_400_000;

/// A duration in whole milliseconds, from one to [`LINK_TIMEOUT_MOST_MS`].
fn whole_ms(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX).clamp(1, LINK_TIMEOUT_MOST_MS)
}

/// Join attempts let through from one address in [`JOIN_WINDOW`], and
/// from every address together.
const JOIN_PER_ADDRESS: usize = 10;

/// Why a node from before Isolated VMs has none.
pub const TOO_OLD_FOR_VM: &str = "This machine runs a version of pill without Isolated VMs: update it there";
/// How often computer-use nodes are told which of their threads are
/// watched, when that changed.
const CUA_WATCH_EVERY: Duration = Duration::from_secs(1);

/// Why a node from before computer use has none.
pub const TOO_OLD_FOR_CUA: &str = "This machine runs a version of pill without computer use: update it there";
const JOIN_ALL: usize = 60;
/// Joins let through in [`JOIN_WINDOW`] with one token that lets machines in,
/// from wherever: a fleet may join at once from one address.
const JOIN_PER_TOKEN: usize = 60;
/// The most of a connection read before it is let in: a hello. What a node
/// says there is ids, names and versions (one with hundreds of turns under
/// way, jobs and skills says some 50 KiB).
const HELLO_MOST: usize = 64 << 10;
/// And what opens its WebSocket, beside it.
const HANDSHAKE_MOST: usize = 16 << 10;
const JOIN_WINDOW: Duration = Duration::from_secs(60);

/// The most of a machine's name or system a node's hello is taken for.
const SAID_MAX: usize = 128;

/// What a node says of its machine, trimmed and cut to [`SAID_MAX`]
/// characters.
fn said(text: &str) -> String {
    text.trim().chars().take(SAID_MAX).collect::<String>().trim_end().to_owned()
}

/// Why a join was turned away by the limit on attempts.
const TOO_MANY_JOINS: &str = "too many join attempts from here: wait a minute and try again";

/// How long a draining hub goes on reading a node told it is restarting,
/// for what the node sent before it heard; and how long a sandbox's link
/// closed from the hub waits for the sandbox to answer the close.
pub(crate) const DRAIN_READ: Duration = Duration::from_secs(2);

/// Why a sandbox's link ended, closed from the hub.
const CLOSED_FROM_HUB: &str = "the link was closed from the hub";
/// Why a sandbox's link ended, closed by the sandbox.
const LINK_CLOSED_BY_SANDBOX: &str = "the sandbox closed its link";

/// How the ids of the orders a sandbox's link is sent as barriers begin
/// ([`Nodes::flush_sandbox_orders`]). What follows is a number, never a
/// thread: the answer is never taken for a thread's.
const BARRIER_PREFIX: &str = "sandbox-revoke:";

/// Barriers sent to sandboxes' links, waiting for their answers, by the id
/// of the order sent as one ([`Nodes::flush_sandbox_orders`]): the link,
/// the connection it was sent on, and who waits.
#[derive(Default)]
struct Barriers {
    waiting: Mutex<HashMap<String, Barrier>>,
}

/// A barrier waiting for its answer: the link it was sent to, the
/// connection it was sent on, and who waits.
type Barrier = (NodeId, u64, tokio::sync::oneshot::Sender<bool>);

impl Barriers {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Barrier>> {
        self.waiting.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Waits for the answer to barrier `id`, sent to `link` on `conn`.
    fn wait(&self, id: &str, link: &NodeId, conn: u64) -> tokio::sync::oneshot::Receiver<bool> {
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.lock().insert(id.to_owned(), (link.clone(), conn, tx));
        rx
    }

    /// No one waits for barrier `id` any longer.
    fn forget(&self, id: &str) {
        self.lock().remove(id);
    }

    /// An answer to barrier `id`, read on `conn` of `link`: to whoever waits
    /// for it, only where it was sent on that very connection, so an answer
    /// on a link dialled again never vouches for frames sent on the one
    /// before. One no one waits for any longer (it came late) is dropped.
    /// Whether someone waited for it.
    fn answer(&self, link: &NodeId, conn: u64, id: &str, ok: bool) -> bool {
        let waiting = {
            let mut waiting = self.lock();
            match waiting.get(id) {
                Some((on, c, _)) if on == link && *c == conn => waiting.remove(id),
                _ => None,
            }
        };
        waiting.is_some_and(|(_, _, tx)| tx.send(ok).is_ok())
    }

    /// `conn` of `link` ended: barriers sent on it are never answered now,
    /// and whoever waits for one hears so at once.
    fn connection_ended(&self, link: &NodeId, conn: u64) {
        self.lock().retain(|_, (on, c, _)| !(on == link && *c == conn));
    }
}

/// How many frames wait for the stores lane of one connection ([`Lanes`]):
/// a node's usage and past sessions, which are not dropped, so the reader
/// waits for room past it.
const STORES_WAITING: usize = 64;
/// How many bytes of frames (as read off the line) wait for the stores lane
/// of one connection at most, the frame being taken counted: a backfill of
/// past sessions comes in frames of up to megabytes each, which
/// [`STORES_WAITING`] alone would let hold the hub's memory by the hundred
/// megabytes per connection. A frame larger than this waits until the lane
/// is empty and then goes alone, so no frame is ever stuck behind it.
const STORES_WAITING_BYTES: usize = 8 << 20;
/// How many frames of a node's a connection reads ahead, and how many bytes
/// of them at most, while the frame before them is still being taken
/// ([`take_reading`]): enough that its pings behind a burst are read and
/// answered, and that what it says of its threads behind a burst of small
/// frames (pieces, contexts, calls) is read and taken into their seats at
/// once ([`AheadFrame::state_noted`]); few enough that a hub held up holds
/// little of each node's, the bytes bounding it whatever the count. The
/// bytes are a soft bound: the frame read last may go past it, by up to
/// one frame.
const READ_AHEAD: usize = 1024;
const READ_AHEAD_BYTES: usize = 8 << 20;
/// While a connection's reader is behind (a frame being taken waits, or
/// frames read ahead wait their turn), the hub pings the node itself this
/// often, from when it first fell behind ([`Stall`]): its ping may wait
/// behind frames past the read ahead, and a node that hears nothing for
/// three heartbeats (47 seconds) gives the line up and dials again, into
/// the same queue.
const STALLED_PING: Duration = Duration::from_secs(10);
/// How long the reader is pinged through with no frame taken to its end:
/// one taken for longer than this is stuck, and the node is let give the
/// line up. Every frame taken starts it again, however long the reader
/// has been behind.
const STALLED_PING_FOR: Duration = Duration::from_secs(300);
/// How long a node's line may say nothing at all (no frame, no ping, no
/// pong) before the hub pings it to ask whether it is still there. A live
/// node beats every 15 seconds, so only a half-dead line goes this long.
pub const SILENT_PING: Duration = Duration::from_secs(60);
/// How long after that ping the line may still say nothing before the hub
/// cuts it ([`SilentWatch`]): a node that answers neither the ping nor with
/// anything else is gone, though its TCP connection may look open.
pub const SILENT_GRACE: Duration = Duration::from_secs(15);
/// The longest one of the hub's writes to a node (a welcome, a ping, a
/// frame fed, a flush) may wait with nothing going on its line before the
/// writer gives the line up ([`until_stalled`]): a peer whose TCP window
/// never opens again never holds a writer forever. A slow line that still
/// moves has up to [`MAX_WRITE_MULTIPLIER`] of it for one write.
pub const WRITE_TIMEOUT: Duration = Duration::from_secs(20);
/// How many [`WRITE_TIMEOUT`]s one write may take at most, however steadily
/// its bytes go: 20 s × 15 = 300 s, [`STALLED_PING_FOR`]. A 3 MiB frame
/// still goes at ~10 KB/s; a line trickling a byte every few seconds is
/// given up.
pub const MAX_WRITE_MULTIPLIER: u32 = 15;

/// How the bytes of one line's transport move, as [`Tracked`] sees them
/// below the WebSocket (and below TLS): how many went each way and when
/// last. Lock-free; clones share it.
#[derive(Clone)]
pub(crate) struct StreamProgress(Arc<StreamProgressInner>);

struct StreamProgressInner {
    /// The clock the times below count from: tokio's, so paused in tests.
    origin: tokio::time::Instant,
    write_bytes: AtomicU64,
    last_write_us: AtomicU64,
    read_bytes: AtomicU64,
    last_read_us: AtomicU64,
}

impl Default for StreamProgress {
    fn default() -> Self {
        Self::new()
    }
}

impl StreamProgress {
    /// Progress with nothing moved yet, its clock starting now. One never
    /// handed to a [`Tracked`] never moves: its writes wait [`WRITE_TIMEOUT`]
    /// as before there was progress to look at.
    pub(crate) fn new() -> StreamProgress {
        StreamProgress(Arc::new(StreamProgressInner {
            origin: tokio::time::Instant::now(),
            write_bytes: AtomicU64::new(0),
            last_write_us: AtomicU64::new(0),
            read_bytes: AtomicU64::new(0),
            last_read_us: AtomicU64::new(0),
        }))
    }

    fn now_us(&self) -> u64 {
        u64::try_from(self.0.origin.elapsed().as_micros()).unwrap_or(u64::MAX)
    }

    fn at(&self, us: u64) -> tokio::time::Instant {
        self.0.origin + Duration::from_micros(us)
    }

    fn wrote(&self, n: usize) {
        self.0.last_write_us.fetch_max(self.now_us(), Ordering::Relaxed);
        self.0.write_bytes.fetch_add(n as u64, Ordering::Release);
    }

    fn read(&self, n: usize) {
        self.0.last_read_us.fetch_max(self.now_us(), Ordering::Relaxed);
        self.0.read_bytes.fetch_add(n as u64, Ordering::Release);
    }

    /// The bytes the transport took so far.
    pub(crate) fn write_bytes(&self) -> u64 {
        self.0.write_bytes.load(Ordering::Acquire)
    }

    /// The bytes the transport took so far, and when it last took any.
    fn write_state(&self) -> (u64, tokio::time::Instant) {
        let bytes = self.0.write_bytes.load(Ordering::Acquire);
        (bytes, self.at(self.0.last_write_us.load(Ordering::Relaxed)))
    }

    /// The bytes read off the transport so far.
    pub(crate) fn read_bytes(&self) -> u64 {
        self.0.read_bytes.load(Ordering::Acquire)
    }

    /// The bytes read off the transport so far, and when it last read any
    /// (its start, if never).
    fn read_state(&self) -> (u64, tokio::time::Instant) {
        let bytes = self.0.read_bytes.load(Ordering::Acquire);
        (bytes, self.at(self.0.last_read_us.load(Ordering::Relaxed)))
    }
}

/// A transport whose every byte read and written is counted in its
/// [`StreamProgress`]: wrapped below TLS, what it counts is what the
/// kernel's socket took, so a write that waits on a slow line that still
/// moves is told from one on a line that has wedged, and a large frame
/// arriving slowly from a silent line.
pub(crate) struct Tracked<S> {
    inner: S,
    progress: StreamProgress,
}

impl<S> Tracked<S> {
    pub(crate) fn new(inner: S) -> (Tracked<S>, StreamProgress) {
        let progress = StreamProgress::new();
        (Tracked { inner, progress: progress.clone() }, progress)
    }
}

impl<S: tokio::io::AsyncRead + Unpin> tokio::io::AsyncRead for Tracked<S> {
    fn poll_read(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, buf: &mut tokio::io::ReadBuf<'_>) -> std::task::Poll<std::io::Result<()>> {
        let this = self.get_mut();
        let before = buf.filled().len();
        let polled = std::pin::Pin::new(&mut this.inner).poll_read(cx, buf);
        if let std::task::Poll::Ready(Ok(())) = &polled {
            let read = buf.filled().len().saturating_sub(before);
            if read > 0 {
                this.progress.read(read);
            }
        }
        polled
    }
}

impl<S: tokio::io::AsyncWrite + Unpin> tokio::io::AsyncWrite for Tracked<S> {
    fn poll_write(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, buf: &[u8]) -> std::task::Poll<std::io::Result<usize>> {
        let this = self.get_mut();
        let polled = std::pin::Pin::new(&mut this.inner).poll_write(cx, buf);
        if let std::task::Poll::Ready(Ok(n)) = &polled {
            if *n > 0 {
                this.progress.wrote(*n);
            }
        }
        polled
    }

    fn poll_write_vectored(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, bufs: &[std::io::IoSlice<'_>]) -> std::task::Poll<std::io::Result<usize>> {
        let this = self.get_mut();
        let polled = std::pin::Pin::new(&mut this.inner).poll_write_vectored(cx, bufs);
        if let std::task::Poll::Ready(Ok(n)) = &polled {
            if *n > 0 {
                this.progress.wrote(*n);
            }
        }
        polled
    }

    fn is_write_vectored(&self) -> bool {
        self.inner.is_write_vectored()
    }

    fn poll_flush(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.get_mut().inner).poll_flush(cx)
    }

    fn poll_shutdown(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.get_mut().inner).poll_shutdown(cx)
    }
}

/// Why a write was given up ([`until_stalled`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WriteTimeout {
    /// Nothing went for a whole stall timeout.
    Stalled,
    /// It went on past its hard cap ([`MAX_WRITE_MULTIPLIER`]).
    Cap,
}

/// Waits for `fut` (a write to a node's line) for as long as the line
/// moves: given up once no byte has gone for `stall_timeout`
/// ([`WriteTimeout::Stalled`]), or at `hard_deadline` however it moves
/// ([`WriteTimeout::Cap`]). A burst taken at once and then nothing is given
/// up `stall_timeout` after the burst, never later.
async fn until_stalled<F: std::future::Future>(fut: F, progress: &StreamProgress, stall_timeout: Duration, hard_deadline: tokio::time::Instant) -> Result<F::Output, WriteTimeout> {
    let mut seen_bytes = progress.write_bytes();
    let mut fut = std::pin::pin!(fut);
    let mut sleep = std::pin::pin!(tokio::time::sleep_until((tokio::time::Instant::now() + stall_timeout).min(hard_deadline)));
    loop {
        tokio::select! {
            biased;
            res = fut.as_mut() => return Ok(res),
            () = sleep.as_mut() => {
                let now = tokio::time::Instant::now();
                if now >= hard_deadline {
                    return Err(WriteTimeout::Cap);
                }
                let (now_bytes, last_write) = progress.write_state();
                let next = (now_bytes != seen_bytes).then_some(last_write + stall_timeout);
                seen_bytes = now_bytes;
                match next {
                    Some(next) if next > now => sleep.as_mut().reset(next.min(hard_deadline)),
                    _ => return Err(WriteTimeout::Stalled),
                }
            }
        }
    }
}

/// The hard cap of a write begun now under `write_timeout`.
fn write_cap(write_timeout: Duration) -> tokio::time::Instant {
    tokio::time::Instant::now() + write_timeout.saturating_mul(MAX_WRITE_MULTIPLIER)
}

/// Why a write was given up, said.
fn write_timed_out(why: WriteTimeout, write_timeout: Duration) -> String {
    match why {
        WriteTimeout::Stalled => format!("timed out: nothing went for {} ms", write_timeout.as_millis()),
        WriteTimeout::Cap => format!(
            "timed out: still going after its cap of {} ms ({MAX_WRITE_MULTIPLIER} × {} ms)",
            write_timeout.saturating_mul(MAX_WRITE_MULTIPLIER).as_millis(),
            write_timeout.as_millis()
        ),
    }
}
/// The longest a close is waited on: a peer that is gone never answers it.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(2);
/// How many job frames wait for the jobs lane of one connection.
const JOBS_WAITING: usize = 1024;
/// How long a closed connection's lanes have to take what they were given,
/// while the hub drains: well inside the hub's own drain, so one stuck lane
/// leaves the rest of it (settling, the record's barrier) its time.
const LANES_DRAIN: Duration = DRAIN_READ;
/// How long a node's hello waits for the jobs lanes of its connections
/// before it to take what they were given, before its jobs are put right
/// ([`crate::jobs::Jobs::reconnected_after`]): a lane held up past it
/// (a frame wedged on the record) is not waited on longer, nor is the new
/// connection's reading held up meanwhile.
#[doc(hidden)]
pub const LANES_BEFORE_HELLO: Duration = Duration::from_secs(5);
/// How long a connection that ended while the hub is not draining gives
/// the job frames it read ahead and never took to find room in its jobs
/// lane ([`Inner::hand_jobs_ahead`]): a lane that is full (wedged on the
/// record) is not waited on past it, so the node is seen away all the same.
const AHEAD_TO_JOBS: Duration = Duration::from_secs(2);

/// What became of a frame handed to its lane ([`Lanes::hand`]). Only ever
/// returned, never kept: a frame taken back is as large as it was read.
#[allow(clippy::large_enum_variant)]
#[derive(Debug)]
enum Hand {
    /// It waits in its lane, to be taken in its turn.
    Queued,
    /// For no lane, or its lane's task is gone: the reader takes it.
    Take(NodeFrame),
    /// Let go: its lane let an earlier frame go, or the connection was
    /// told to stop while it waited for room in the stores lane.
    LetGo,
    /// No room in its lane in time: let go, and its lane with it.
    Late,
}

/// The frames of one node's connection whose taking waits on the record or
/// a store: its usage (the record's places, then the usage store), its past
/// sessions (and how each source stands, in their order), and the frames of
/// its jobs other than folders packed for a sandbox (a job's state read and
/// written in the record). Each lane takes its frames in the order they
/// came, by a task of its own, so the connection's reader goes on to the
/// next frame at once: a pack's `Started`, a file's piece, a tool call, a
/// heartbeat, a piece of a transcript are never taken behind a slow read.
/// A lane waits for room only once it is full.
struct Lanes {
    stores: Lane<NodeFrame>,
    jobs: Lane<NodeFrame>,
    tasks: Vec<tokio::task::JoinHandle<()>>,
    /// They are a sandbox's link's: only what a link may say
    /// ([`Inner::said_by_link`]) is ever handed to them.
    of_link: bool,
    /// The other end of this very connection said it reads whether a thread
    /// that asks for a run is in its Isolated VM ([`Speaks::helper_in_vm`]):
    /// kept here, as the connection may be gone once the runner takes what was
    /// asked on it.
    helper_in_vm: bool,
}

impl Lanes {
    /// The lanes of one connection of `node`'s (`conn`), or of a sandbox's
    /// link (`of_link`), whose other end reads what `speaks` says.
    fn start(inner: &Arc<Inner>, node: &NodeId, sent: &SentCatalogs, conn: u64, of_link: bool, speaks: Speaks) -> Lanes {
        // The jobs lane is open, for the node's next hello to wait on,
        // until its task took the last frame it was given
        // ([`crate::jobs::Jobs::lanes_open`]).
        let jobs_open = inner.files.jobs().map(|jobs| jobs.lane_opened(node));
        let start = |waiting: usize, bytes: Option<usize>, open: Option<crate::jobs::JobsLane>| {
            let (tx, mut rx) = lane::<NodeFrame>(waiting, bytes);
            let (inner, node, sent) = (inner.clone(), node.clone(), sent.clone());
            let task = tokio::spawn(async move {
                let _open = open;
                while let Some((frame, taking)) = rx.recv().await {
                    // A link's was cut to its own threads' as it was handed
                    // to its lane: theirs still, though its sandbox was let
                    // go since.
                    let frame = match frame {
                        NodeFrame::Usage(usage) if of_link => {
                            inner.take_usage(&node, usage, true).await;
                            continue;
                        }
                        frame => frame,
                    };
                    // None of these frames closes the connection. It may
                    // have ended by now: how a source stood on it is then
                    // passed over ([`Msg::SourceState`]).
                    let _ = inner.take_frame(&node, &sent, Some(conn), frame, false, of_link).await;
                    drop(taking);
                }
            });
            (tx, task)
        };
        let (stores, stores_task) = start(STORES_WAITING, Some(STORES_WAITING_BYTES), None);
        let (jobs, jobs_task) = start(JOBS_WAITING, None, jobs_open);
        Lanes { stores, jobs, tasks: vec![stores_task, jobs_task], of_link, helper_in_vm: speaks.helper_in_vm }
    }

    /// The lane `frame` goes to, if any.
    fn lane_of(&self, inner: &Inner, frame: &NodeFrame) -> Option<&Lane<NodeFrame>> {
        match frame {
            // A harness's models go into the record: never ahead of, nor
            // behind, a heartbeat or a turn's frames.
            NodeFrame::Usage(_) | NodeFrame::Sessions(_) | NodeFrame::SourceState(_) | NodeFrame::HarnessModels(_) => Some(&self.stores),
            // A pack's frames are only handed to whoever waits for them,
            // most as they are read ([`Inner::pack_read`]).
            NodeFrame::JobOut(out) if !inner.files.jobs().is_some_and(|jobs| jobs.is_pack(&out.job)) => Some(&self.jobs),
            _ => None,
        }
    }

    /// Whether `frame` goes to the jobs lane.
    fn goes_to_jobs(&self, inner: &Inner, frame: &NodeFrame) -> bool {
        self.lane_of(inner, frame).is_some_and(|lane| std::ptr::eq(lane, &self.jobs))
    }

    /// A job's start is marked as it is handed, before it waits in the
    /// jobs lane ([`crate::jobs::Jobs::heard_started`]).
    fn mark_started(&self, inner: &Inner, node: &NodeId, frame: &NodeFrame) {
        if let NodeFrame::JobOut(JobOut { job, out: JobOutKind::Started }) = frame {
            if let Some(jobs) = inner.files.jobs() {
                jobs.heard_started(node, job);
            }
        }
    }

    /// Hands `frame` (`bytes` long as read) to its lane ([`Hand`]): back
    /// to the reader when it goes to none, or its lane's task is gone.
    /// A lane that let a frame go takes no more ([`Lane::is_let_go`]): the
    /// frame is let go at once, its job's start never marked. Otherwise it
    /// waits for room, and is let go, its lane with it from now on
    /// ([`Lane::let_go_from_now`]): past `until`, when given ([`Hand::Late`]);
    /// and, for the stores lane only, once `stop` says the connection was
    /// told to stop ([`stop_told`]), so a stores lane wedged on a slow write
    /// never holds the reader of a connection cut or drained. Unacknowledged,
    /// the node says what was let go again. A frame for the jobs lane waits
    /// for room on a stop as before.
    async fn hand(&self, inner: &Inner, node: &NodeId, frame: NodeFrame, bytes: usize, until: Option<tokio::time::Instant>, stop: Option<&tokio::sync::watch::Receiver<bool>>) -> Hand {
        let Some(lane) = self.lane_of(inner, &frame) else { return Hand::Take(frame) };
        if lane.is_let_go() {
            return Hand::LetGo;
        }
        self.mark_started(inner, node, &frame);
        let stop = stop.filter(|_| std::ptr::eq(lane, &self.stores)).cloned();
        let told = async move {
            if let Some(mut stop) = stop {
                if stop.wait_for(|&stopped| stopped).await.is_ok() {
                    return;
                }
            }
            // Not the stores lane, or its sender gone: never told.
            std::future::pending::<()>().await
        };
        let late = async move {
            match until {
                Some(until) => tokio::time::sleep_until(until).await,
                None => std::future::pending::<()>().await,
            }
        };
        tokio::select! {
            biased;
            sent = lane.send(frame, bytes) => match sent {
                Ok(()) => Hand::Queued,
                // Its task is gone: taken here, as before there were lanes.
                Err(frame) => Hand::Take(frame),
            },
            () = told => {
                lane.let_go_from_now();
                eprintln!("pill-hub: node {node}'s connection was told to stop while its frame waited for room in the stores lane; it and the lane's frames after it are let go (the node says them again)");
                Hand::LetGo
            }
            () = late => {
                lane.let_go_from_now();
                Hand::Late
            }
        }
    }

    /// As [`Lanes::hand`], never waiting: a lane with no room for it now
    /// lets it go, and takes no more.
    fn try_hand(&self, inner: &Inner, node: &NodeId, frame: NodeFrame, bytes: usize) -> Hand {
        let Some(lane) = self.lane_of(inner, &frame) else { return Hand::Take(frame) };
        if lane.is_let_go() {
            return Hand::LetGo;
        }
        self.mark_started(inner, node, &frame);
        match lane.try_send(frame, bytes) {
            Ok(()) => Hand::Queued,
            Err(frame) if lane.tx.is_closed() => Hand::Take(frame),
            Err(_) => {
                lane.let_go_from_now();
                Hand::LetGo
            }
        }
    }

    /// No more frames: each lane takes what it was given and ends, within
    /// `within` when that is waited on.
    async fn close(self, within: Option<Duration>) {
        let Lanes { stores, jobs, tasks, of_link: _, helper_in_vm: _ } = self;
        drop((stores, jobs));
        let Some(within) = within else { return };
        let all = futures_util::future::join_all(tasks);
        let _ = tokio::time::timeout(within, all).await;
    }
}

/// One lane of a connection's ([`Lanes`]): at most `waiting` frames wait in
/// it, and, when it is bounded in bytes too, at most that many bytes of
/// them, the frame being taken counted (each frame holds its bytes'
/// [`Taking`] until it is taken). The reader waits for room once it is
/// full, in the order the frames came: they are taken in that order. Once
/// it let a frame go ([`Lane::let_go_from_now`]), it takes none after it
/// on this connection: what it took stays a prefix of what the node said,
/// and the node says the rest again from the hub's last mark.
struct Lane<T> {
    tx: mpsc::Sender<(T, Taking)>,
    bytes: Option<(Arc<tokio::sync::Semaphore>, u32)>,
    let_go: AtomicBool,
}

/// A frame's bytes held in its lane, let go once it is taken.
struct Taking {
    _bytes: Option<tokio::sync::OwnedSemaphorePermit>,
}

/// A new lane: what frames are handed to, and what its task takes them
/// from. `bytes`: the most bytes of frames that wait in it at once, if any.
fn lane<T>(waiting: usize, bytes: Option<usize>) -> (Lane<T>, mpsc::Receiver<(T, Taking)>) {
    let (tx, rx) = mpsc::channel(waiting.max(1));
    // A permit a byte; a frame asks for at most all of them at once, in a
    // `u32` as a semaphore takes them.
    let bytes = bytes.map(|most| {
        let most = u32::try_from(most.clamp(1, tokio::sync::Semaphore::MAX_PERMITS)).unwrap_or(u32::MAX);
        (Arc::new(tokio::sync::Semaphore::new(most as usize)), most)
    });
    (Lane { tx, bytes, let_go: AtomicBool::new(false) }, rx)
}

impl<T> Lane<T> {
    /// Whether it let a frame go: it takes no more.
    fn is_let_go(&self) -> bool {
        self.let_go.load(Ordering::Acquire)
    }

    /// A frame for it was let go: from now on it takes none, so a frame
    /// after it is never taken without it (a past session's rows skipped
    /// for good, a job's end taken before its output).
    fn let_go_from_now(&self) {
        self.let_go.store(true, Ordering::Release);
    }

    /// Hands `frame`, `bytes` long, to the lane once it has room for it:
    /// the frame back if its task is gone. A frame larger than the lane's
    /// bytes waits until it is empty, then goes alone.
    async fn send(&self, frame: T, bytes: usize) -> Result<(), T> {
        let taking = match &self.bytes {
            Some((room, most)) => {
                let wanted = u32::try_from(bytes).unwrap_or(u32::MAX).clamp(1, *most);
                // The semaphore is never closed.
                match room.clone().acquire_many_owned(wanted).await {
                    Ok(permit) => Taking { _bytes: Some(permit) },
                    Err(_) => return Err(frame),
                }
            }
            None => Taking { _bytes: None },
        };
        self.tx.send((frame, taking)).await.map_err(|mpsc::error::SendError((frame, _))| frame)
    }

    /// As [`Lane::send`], never waiting: the frame back unless the lane has
    /// room for it now and its task is there.
    fn try_send(&self, frame: T, bytes: usize) -> Result<(), T> {
        let taking = match &self.bytes {
            Some((room, most)) => {
                let wanted = u32::try_from(bytes).unwrap_or(u32::MAX).clamp(1, *most);
                match room.clone().try_acquire_many_owned(wanted) {
                    Ok(permit) => Taking { _bytes: Some(permit) },
                    Err(_) => return Err(frame),
                }
            }
            None => Taking { _bytes: None },
        };
        self.tx.try_send((frame, taking)).map_err(|err| err.into_inner().0)
    }
}

/// The tag of a job's frame ([`NodeFrame::JobOut`]) as it is written.
const JOB_OUT_TAG: &str = "job_out";

/// The tag of a piece of a file ([`NodeFrame::FilePiece`]) as it is written.
const FILE_PIECE_TAG: &str = "file_piece";

/// Whose a job's frame is ([`NodeFrame::JobOut`]), read without keeping what
/// it printed.
#[derive(serde::Deserialize)]
struct JobSaid {
    job: pill_proto::JobId,
}

/// The tag of a frame, when it leads its text as a node writes it
/// (`{"frame":"<tag>",…}`) and is plain: none (to be parsed whole) when the
/// text is written otherwise, or the tag is escaped.
/// A frame's text that carried a password manager's items (VS-1) is
/// written over once taken: its values live on only in wiped buffers.
fn wipe_vault_text(text: &mut String) {
    if frame_tag(text).is_some_and(|tag| VAULT_ITEM_TAGS.contains(&tag)) {
        zeroize::Zeroize::zeroize(text);
    }
}

/// The tags of the frames that carry a password manager's items (VS-1): a
/// pull's batch, a write-back's answer (upstream's item on a conflict) and
/// a live fetch's item (VS-1R3). One list, so the wipe and the hand-off of
/// what was read ahead never disagree.
const VAULT_ITEM_TAGS: [&str; 3] = ["vault_sync_batch", "vault_sync_pushed", "vault_sync_jit_fetched"];

fn frame_tag(text: &str) -> Option<&str> {
    let (tag, _) = text.strip_prefix(r#"{"frame":""#)?.split_once('"')?;
    (!tag.contains('\\')).then_some(tag)
}

/// What a node's connection read while the frame before was still being
/// taken ([`take_reading`]): its frames, to be taken next in the order they
/// came, and whether the node's side has ended.
#[derive(Default)]
struct Ahead {
    frames: VecDeque<AheadFrame>,
    bytes: usize,
    /// It closed, or could not be read: nothing more is read from it.
    ended: bool,
    /// Why it could not be read, when it could not.
    error: Option<String>,
}

impl Ahead {
    /// Whether one more frame may be read ahead.
    fn has_room(&self) -> bool {
        !self.ended && self.frames.len() < READ_AHEAD && self.bytes < READ_AHEAD_BYTES
    }

    /// The first frame read ahead, to be taken next.
    fn next(&mut self) -> Option<AheadFrame> {
        let frame = self.frames.pop_front()?;
        self.bytes -= frame.text.len();
        Some(frame)
    }

    /// One more frame read ahead, behind the others.
    fn push(&mut self, frame: AheadFrame) {
        self.bytes += frame.text.len();
        self.frames.push_back(frame);
    }

    /// Every frame read ahead let go, a password manager's items wiped
    /// first (VS-1R).
    fn clear(&mut self) {
        for frame in &mut self.frames {
            wipe_vault_text(&mut frame.text);
        }
        self.frames.clear();
        self.bytes = 0;
    }
}

/// What was read ahead and never taken is wiped as it goes, whichever way
/// the connection ended.
impl Drop for Ahead {
    fn drop(&mut self) {
        self.clear();
    }
}

/// One frame of a node's as it was read off its line, waiting its turn to
/// be taken.
///
/// Only a frame read is judged as it is read: at most [`READ_AHEAD`] frames
/// or [`READ_AHEAD_BYTES`] wait here. Once that is full nothing more is
/// read until the frame being taken is, so what a node says of a thread
/// behind them waits unread in the line (its TCP buffers, then its own
/// writer) and is judged only once the reader goes on: a take held up long
/// (a full lane, a stalled transcript write) still holds that word up.
#[derive(Clone, Debug, PartialEq, Eq)]
struct AheadFrame {
    text: String,
    /// It was judged as it was read: what it says of a thread
    /// ([`NodeFrame::State`]) went to the thread's seat at the gateway then
    /// ([`Inner::note_state_read`]), whether or not the seat took it (only
    /// the node holding the thread, on its present connection, is heard).
    /// Taking it tells the runner and never judges it again, so a word taken
    /// late never undoes a newer one.
    state_noted: bool,
}

/// Whether a node's frame, as read off its line, says what a thread is
/// doing ([`NodeFrame::State`]): its tag, `"frame":"state"`, comes first, as
/// every node writes its frames. Looks at the frame's first bytes only, so
/// a large frame of any other kind costs nothing more to read. One written
/// with its tag elsewhere is not seen here, and is noted only when taken.
fn says_state(text: &str) -> bool {
    let Some(rest) = text.trim_start().strip_prefix('{') else { return false };
    let Some(rest) = rest.trim_start().strip_prefix("\"frame\"") else { return false };
    let Some(rest) = rest.trim_start().strip_prefix(':') else { return false };
    rest.trim_start().starts_with("\"state\"")
}

/// The tags of the frames of a sandbox's gateway tunnel, node to hub.
const GATEWAY_TUNNEL_TAGS: [&str; 4] = ["gateway_http_req", "gateway_http_req_chunk", "gateway_http_req_end", "gateway_http_cancel"];

/// Whether a sandbox's frame, as read off its link, is its gateway tunnel's.
/// Looks at its tag alone ([`frame_tag`]), so any other frame costs nothing
/// more to read.
fn says_gateway_tunnel(text: &str) -> bool {
    frame_tag(text).is_some_and(|tag| GATEWAY_TUNNEL_TAGS.contains(&tag))
}

/// What was made of a frame the moment it was read off its line, before the
/// frames read before it are taken ([`take_reading`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ReadAhead {
    /// Nothing: it is taken in its turn.
    Pass,
    /// What it says of a thread was taken into its seat
    /// ([`AheadFrame::state_noted`]); the rest is taken in its turn.
    StateNoted,
    /// All of it was taken: it is never kept, nor taken again.
    Taken,
}

/// How long a connection's reader has been behind, for the hub's own pings
/// to its node ([`STALLED_PING`]): the clock starts when it first falls
/// behind and runs on across every frame taken until it has caught up, so
/// a run of frames each taken a little slowly is pinged through as one.
struct Stall {
    /// Running while it is behind: the next ping is due at its next tick.
    ticks: Option<tokio::time::Interval>,
    /// When a frame was last taken to its end, or it fell behind.
    progress: tokio::time::Instant,
    /// How often it pings: [`STALLED_PING`], shorter in tests.
    every: Duration,
}

impl Default for Stall {
    fn default() -> Self {
        Stall::every(STALLED_PING)
    }
}

impl Stall {
    fn every(every: Duration) -> Stall {
        Stall { ticks: None, progress: tokio::time::Instant::now(), every }
    }

    /// A frame being taken waits: the clock starts, unless it runs already.
    fn behind(&mut self) {
        if self.ticks.is_none() {
            let now = tokio::time::Instant::now();
            let mut ticks = tokio::time::interval_at(now + self.every, self.every);
            ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            self.ticks = Some(ticks);
            self.progress = now;
        }
    }

    /// A frame was taken to its end.
    fn progressed(&mut self) {
        if self.ticks.is_some() {
            self.progress = tokio::time::Instant::now();
        }
    }

    /// Whether the hub pings the node while it waits now.
    fn pinging(&self) -> bool {
        self.ticks.is_some() && self.progress.elapsed() < STALLED_PING_FOR
    }

    /// When the next ping is due; never, while it is not behind.
    async fn due(&mut self) {
        match &mut self.ticks {
            Some(ticks) => {
                ticks.tick().await;
            }
            None => std::future::pending().await,
        }
    }

    /// Caught up: nothing waits. The clock stops.
    fn caught_up(&mut self) {
        self.ticks = None;
    }
}

/// What a silent line's watch says is due ([`SilentWatch::tick`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SilentTick {
    /// The line has said nothing for [`SILENT_PING`]: ping the node.
    Ping,
    /// Nor anything for [`SILENT_GRACE`] after that ping: cut the line.
    Cut,
    /// A large frame of the node's is still arriving, slowly, with nothing
    /// whole for a while: the node is alive, and is told the hub is (an
    /// empty ping, which it hears as the hub's word, and which never keeps
    /// a writer of its own waiting). Its own silence check counts no frame
    /// whole of the hub's for three heartbeats (47 seconds), less than
    /// [`SILENT_PING`]: without this, the hub, deep in a slow upload, says
    /// nothing, and the node gives the line up as the upload ends.
    KeepAlive,
}

/// Watches a node's line for silence: nothing heard for `ping_after`, the
/// node is pinged once; still nothing for `grace` after, the line is cut.
/// Anything heard ([`Self::heard`]) starts it over. The bytes of a large
/// frame still arriving, slowly, read off the line's transport (`progress`,
/// [`Tracked`]) put it off too, the silence counted from the last of them,
/// and are answered with a keep-alive at most every `keepalive_every`
/// ([`SilentTick::KeepAlive`]); but only for `read_cap` from when they
/// began: a frame that never ends is silence all the same. A line that
/// brings no byte at all says nothing until `ping_after`, as ever. Safe to
/// poll in a `tokio::select!`: a [`Self::tick`] dropped before it fires
/// changes nothing it would not have.
struct SilentWatch {
    ping_after: Duration,
    grace: Duration,
    keepalive_every: Duration,
    read_cap: Duration,
    progress: StreamProgress,
    /// The bytes read off the transport as of the last look.
    seen_read: u64,
    /// Since when the line has been silent: when last heard, or the last
    /// byte read of a frame arriving.
    silent_since: tokio::time::Instant,
    /// When the last keep-alive went, or the line was last heard.
    last_keepalive: tokio::time::Instant,
    /// When the bytes since the line was last heard were first seen.
    frame_started_at: Option<tokio::time::Instant>,
    /// Pinged: when the line is cut, unless something comes first.
    grace_deadline: Option<tokio::time::Instant>,
    sleep: std::pin::Pin<Box<tokio::time::Sleep>>,
}

impl SilentWatch {
    fn new(ping_after: Duration, grace: Duration, keepalive_every: Duration, read_cap: Duration, progress: StreamProgress) -> SilentWatch {
        let now = tokio::time::Instant::now();
        let seen_read = progress.read_bytes();
        let mut watch = SilentWatch {
            ping_after,
            grace,
            keepalive_every,
            read_cap,
            progress,
            seen_read,
            silent_since: now,
            last_keepalive: now,
            frame_started_at: None,
            grace_deadline: None,
            sleep: Box::pin(tokio::time::sleep_until(now)),
        };
        watch.rearm(now);
        watch
    }

    /// Sleeps until what is due next, looking at the line's bytes at least
    /// every `keepalive_every` meanwhile.
    fn rearm(&mut self, now: tokio::time::Instant) {
        let due = self.grace_deadline.unwrap_or(self.silent_since + self.ping_after);
        self.sleep.as_mut().reset(due.min(now + self.keepalive_every));
    }

    /// The node said something, or the hub was busy with what it said: the
    /// silence starts over.
    fn heard(&mut self) {
        let now = tokio::time::Instant::now();
        self.seen_read = self.progress.read_bytes();
        self.silent_since = now;
        self.last_keepalive = now;
        self.frame_started_at = None;
        self.grace_deadline = None;
        self.rearm(now);
    }

    /// Waits until the line has been silent long enough to ping, or, once
    /// pinged, long enough to cut; or, while a frame arrives slowly, until
    /// a keep-alive is due.
    async fn tick(&mut self) -> SilentTick {
        loop {
            self.sleep.as_mut().await;
            let now = tokio::time::Instant::now();
            let (read, last_read) = self.progress.read_state();
            if read != self.seen_read {
                self.seen_read = read;
                let started = *self.frame_started_at.get_or_insert(last_read);
                if now.saturating_duration_since(started) < self.read_cap {
                    self.silent_since = self.silent_since.max(last_read);
                    self.grace_deadline = None;
                    if now >= self.last_keepalive + self.keepalive_every {
                        self.last_keepalive = now;
                        self.rearm(now);
                        return SilentTick::KeepAlive;
                    }
                    self.rearm(now);
                    continue;
                }
            }
            // Past its cap, a frame that never ends is no word from the node.
            let capped = self.frame_started_at.is_some_and(|started| now.saturating_duration_since(started) >= self.read_cap);
            match self.grace_deadline {
                Some(deadline) if now >= deadline => return SilentTick::Cut,
                None if capped || now >= self.silent_since + self.ping_after => {
                    self.grace_deadline = Some(now + self.grace);
                    self.rearm(now);
                    return SilentTick::Ping;
                }
                _ => {}
            }
            self.rearm(now);
        }
    }
}

/// Why a connection's reader stopped reading while it was behind: what the
/// connection's own loop would have heard, had it been waiting.
#[derive(Debug, PartialEq, Eq)]
enum Stop {
    /// Closed from outside its full queue ([`crate::outbox`]'s `cut`), and
    /// why.
    Cut(String),
    /// Its writer ended: the line was closed from this side.
    Written,
}

/// `stopping`, which, once it ends, also says so on `told`: what a frame
/// in hand waiting for room in the stores lane hears ([`Lanes::hand`]),
/// while the reader only waits for it ([`take_reading`]).
async fn stop_told(stopping: impl std::future::Future<Output = Stop>, told: &tokio::sync::watch::Sender<bool>) -> Stop {
    let stop = stopping.await;
    told.send_replace(true);
    stop
}

/// A frame for a lane that found no room in it in time
/// ([`Inner::take_within`]): let go, never taken.
#[derive(Debug, PartialEq, Eq)]
struct Late;

/// How [`drain_reading`] ended.
#[derive(Debug, PartialEq, Eq)]
enum Drained {
    /// Every frame read was taken; nothing waits. It may have closed in the
    /// meantime ([`Ahead::ended`]).
    Taken,
    /// Taking a frame said to close the line, and why.
    Closed(String),
    /// Told to stop: the frame in hand was taken, nothing after it (one
    /// waiting for room in the stores lane was let go instead, and that
    /// lane takes no more, [`Lanes::hand`]); what was read ahead and not
    /// taken is left in `ahead`.
    Stopped(Stop),
}

/// Takes `first` and then every frame read ahead while it and those after
/// it were being taken ([`take_reading`]), in the order they came, until
/// none waits. Each frame is shown to `read` as it is read, `first` too,
/// before any frame read after it is taken: what a node says of a thread
/// is taken into its seat there, in the order the node said it, never
/// behind frames being taken before it ([`AheadFrame::state_noted`], handed
/// to `take` with its frame); one `read` took whole ([`ReadAhead::Taken`])
/// is never handed to `take`. Told to stop (`stopping`: the line cut, or its writer
/// ended) while one is being taken, it reads nothing more, takes that
/// frame to its end, and goes no further: [`Drained::Stopped`]. Its end
/// is `take`'s: one waiting for room in a wedged stores lane is let go
/// on the stop ([`stop_told`], [`Lanes::hand`]), and a lane that let a
/// frame go takes none after it on this connection, so what it took stays
/// a prefix of what the node said (the node says the rest again from the
/// hub's last mark when it is back). While it is
/// behind, the hub's pings run on one clock ([`Stall`]), stopped once
/// every frame read is taken.
#[allow(clippy::too_many_arguments)]
async fn drain_reading<S, E, T, F, St>(
    first: String,
    read: impl Fn(&str) -> ReadAhead,
    mut take: T,
    source: &mut S,
    ahead: &mut Ahead,
    stall: &mut Stall,
    mut stopping: std::pin::Pin<&mut St>,
    heard: impl Fn(),
    pong: impl Fn(),
    ping: impl Fn(),
) -> Drained
where
    S: futures_util::Stream<Item = Result<Message, E>> + Unpin,
    E: std::fmt::Display,
    T: FnMut(String, bool) -> F,
    F: std::future::Future<Output = Option<String>>,
    St: std::future::Future<Output = Stop>,
{
    let mut stopped = None;
    let mut next = match read(&first) {
        ReadAhead::Taken => None,
        said => Some(AheadFrame { text: first, state_noted: said == ReadAhead::StateNoted }),
    };
    let drained = loop {
        let Some(AheadFrame { text, state_noted }) = next.take().or_else(|| ahead.next()) else { break Drained::Taken };
        let why = take_reading(take(text, state_noted), source, ahead, stall, stopping.as_mut(), &mut stopped, &read, &heard, &pong, &ping).await;
        if let Some(stop) = stopped.take() {
            break Drained::Stopped(stop);
        }
        if let Some(why) = why {
            break Drained::Closed(why);
        }
    };
    if ahead.frames.is_empty() {
        stall.caught_up();
    }
    drained
}

/// Waits for `taking` (one frame of a node's being taken) while reading the
/// node's line on: a ping is answered at once (`pong`), what it says is
/// word that it is alive (`heard`), and its frames are kept in `ahead`, to
/// be taken after this one, in their order, up to [`READ_AHEAD`] of them
/// or [`READ_AHEAD_BYTES`]. Each is shown to `read` the moment it is read,
/// in the order they came: what it says of a thread's seat at the gateway
/// is never kept waiting behind the frame being taken, nor behind those
/// read before it ([`AheadFrame::state_noted`]), nor is a frame `read` takes
/// whole ([`ReadAhead::Taken`]), which is not kept and takes no room.
/// Past that nothing more is read, so a hub held up holds little of each
/// node's: what the node says behind that waits unread in the line, its
/// word of a thread too, until this frame is taken; and while it is behind the hub pings the node itself (`ping`)
/// every [`STALLED_PING`] of `stall`'s clock, as its ping may wait unread
/// behind those frames. Told to stop (`stopping` ends, kept in `stopped`),
/// it reads nothing more, pings no more, and only waits for the frame.
///
/// The frame is always taken to its end, never let go halfway (a piece of
/// a transcript taken and not yet written would be lost): only once it is
/// does the reader go on. Returns what taking it returned.
#[allow(clippy::too_many_arguments)]
async fn take_reading<S, E, St>(
    taking: impl std::future::Future<Output = Option<String>>,
    source: &mut S,
    ahead: &mut Ahead,
    stall: &mut Stall,
    mut stopping: std::pin::Pin<&mut St>,
    stopped: &mut Option<Stop>,
    read: &impl Fn(&str) -> ReadAhead,
    heard: &impl Fn(),
    pong: &impl Fn(),
    ping: &impl Fn(),
) -> Option<String>
where
    S: futures_util::Stream<Item = Result<Message, E>> + Unpin,
    E: std::fmt::Display,
    St: std::future::Future<Output = Stop>,
{
    let mut taking = std::pin::pin!(taking);
    // Most frames are taken at once: nothing to wait on.
    if let Some(why) = futures_util::FutureExt::now_or_never(taking.as_mut()) {
        stall.progressed();
        return why;
    }
    stall.behind();
    loop {
        tokio::select! {
            biased;
            why = taking.as_mut() => {
                stall.progressed();
                return why;
            }
            stop = stopping.as_mut(), if stopped.is_none() => *stopped = Some(stop),
            message = source.next(), if stopped.is_none() && ahead.has_room() => {
                if matches!(message, Some(Ok(_))) {
                    heard();
                }
                match message {
                    Some(Ok(Message::Text(text))) => match read(&text) {
                        ReadAhead::Taken => {}
                        said => ahead.push(AheadFrame { text, state_noted: said == ReadAhead::StateNoted }),
                    },
                    Some(Ok(Message::Ping(_))) => pong(),
                    Some(Err(err)) => {
                        ahead.error = Some(err.to_string());
                        ahead.ended = true;
                    }
                    Some(Ok(Message::Close(_))) | None => ahead.ended = true,
                    Some(Ok(_)) => {}
                }
            }
            () = stall.due(), if stopped.is_none() && stall.pinging() => ping(),
        }
    }
}

/// One welcomed connection being served; counted while it lives.
struct Open<'a>(&'a Inner);

impl<'a> Open<'a> {
    fn new(inner: &'a Inner) -> Open<'a> {
        inner.open.fetch_add(1, Ordering::AcqRel);
        Open(inner)
    }
}

impl Drop for Open<'_> {
    fn drop(&mut self) {
        self.0.open.fetch_sub(1, Ordering::AcqRel);
        self.0.ended.notify_waiters();
    }
}

/// What a node is told when the hub restarts under it. It dials again,
/// and the hub that comes back catches it up; a node the hub's own machine
/// runs goes on with its turns meanwhile (`pill-node`'s restart grace).
pub const RESTARTING: &str = "the hub is restarting";
/// What a node is told when the hub stops under it. It dials again, as
/// for a restart, but a node the hub's own machine runs that no hub keeps
/// any longer stops (`pill-node`'s lifeline).
pub const STOPPING: &str = "the hub is stopping";
/// What a node is told when the hub moved to another machine.
pub const HUB_MOVED: &str = "hub_moved";

/// Told to a node whose hello could not be checked against the record just
/// now (it could not be read): nothing is said of the node, which dials
/// again, as after a restart.
pub const CHECK_AGAIN: &str = "the hub could not check this node just now: dial again";

#[derive(Clone)]
pub struct Nodes {
    inner: Arc<Inner>,
}

/// How many dials may wait to be accepted: as many as `TcpListener::bind`
/// takes (mio's 128).
const LISTEN_BACKLOG: u32 = 128;

/// The port nodes dial, taken before they are let in: bound, so a port
/// another process listens on is found out at once, and not listened on, so
/// no dial is taken until [`Nodes::listen_on`]: refused on Linux, left
/// unanswered on macOS. Dropped, it is let go.
///
/// Not proof against every process: on Linux another that asks to share the
/// address (`SO_REUSEADDR`, as a second hub does) may still bind it, and
/// whichever of the two listens first has it.
pub struct HeldPort {
    /// As it was asked for, to be named in what goes wrong.
    address: String,
    socket: TcpSocket,
}

/// Why a port was not held, by the address as it was asked for.
#[derive(Debug, thiserror::Error)]
#[error("{address}: {err}")]
pub struct NotHeld {
    address: String,
    err: std::io::Error,
}

impl NotHeld {
    /// Whether all that is wrong is that this machine does not have the
    /// address now (`EADDRNOTAVAIL`), as a tailnet's while Tailscale is
    /// signed out or still starting: it may have it later. A port another
    /// process listens on is not that.
    pub fn address_missing(&self) -> bool {
        self.err.kind() == std::io::ErrorKind::AddrNotAvailable
    }
}

impl From<NotHeld> for String {
    fn from(why: NotHeld) -> String {
        why.to_string()
    }
}

impl HeldPort {
    /// Binds the first of what `address` names that can be, as
    /// `TcpListener::bind` does. Of several refusals, one that is not a
    /// missing address is the one told.
    pub async fn hold(address: &str) -> Result<HeldPort, NotHeld> {
        let named = |err: std::io::Error| NotHeld { address: address.to_owned(), err };
        let mut why: Option<NotHeld> = None;
        for at in tokio::net::lookup_host(address).await.map_err(named)? {
            match Self::bound(at) {
                Ok(socket) => return Ok(HeldPort { address: address.to_owned(), socket }),
                Err(err) if why.as_ref().is_none_or(NotHeld::address_missing) => why = Some(named(err)),
                Err(_) => {}
            }
        }
        Err(why.unwrap_or_else(|| named(std::io::Error::new(std::io::ErrorKind::InvalidInput, "it names no address"))))
    }

    fn bound(at: SocketAddr) -> std::io::Result<TcpSocket> {
        let socket = if at.is_ipv4() { TcpSocket::new_v4() } else { TcpSocket::new_v6() }?;
        // A hub started again takes the port its last connections linger on.
        // On Windows it would let two processes listen there at once.
        #[cfg(not(windows))]
        socket.set_reuseaddr(true)?;
        socket.bind(at)?;
        Ok(socket)
    }
}

impl Nodes {
    /// Sets (or takes back) the address one node reaches the gateway by
    /// (an Agent-Managed server's, through its tunnel): sent to it at once
    /// when it changed and it is connected, else with its next welcome.
    pub fn set_node_address(&self, node: &NodeId, address: Option<String>) {
        if self.inner.settings.set_node_address(node, address) && self.inner.outbox.connected(node) {
            self.inner.settings.send(&self.inner.outbox, node);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn new(
        keys: Arc<Keys>,
        transcripts: Transcripts,
        outbox: Outbox,
        runner: mpsc::UnboundedSender<Msg>,
        clock: Arc<dyn Clock>,
        hello: Duration,
        settings: NodeSettings,
        tools: &Arc<crate::tools::Tools>,
        past: Arc<crate::past::Past>,
        setup: Arc<crate::setup::Setup>,
        files: Arc<crate::files::Files>,
    ) -> Nodes {
        let since = clock.now();
        let nodes = Nodes {
            inner: Arc::new(Inner {
                keys,
                transcripts,
                outbox,
                tokens: std::sync::OnceLock::new(),
                gateway: std::sync::OnceLock::new(),
                runner,
                clock,
                hello,
                settings,
                tools: Arc::downgrade(tools),
                past,
                setup,
                files,
                asks: Arc::new(crate::asker::Asks::default()),
                next_conn: AtomicU64::new(1),
                barriers: Barriers::default(),
                next_barrier: AtomicU64::new(u64::try_from(since).unwrap_or_default().saturating_mul(1000)),
                now: Mutex::new(HashMap::new()),
                refused: Mutex::new(VecDeque::new()),
                refusals: AtomicU64::new(0),
                heard: Mutex::new(HashMap::new()),
                seen: node_seen::Seen::default(),
                link_features: Mutex::new(HashMap::new()),
                unread: AtomicU64::new(0),
                foreign_link_frames: AtomicU64::new(0),
                draining: AtomicBool::new(false),
                stopping: AtomicBool::new(false),
                moved: AtomicBool::new(false),
                open: AtomicUsize::new(0),
                ended: tokio::sync::Notify::new(),
                record: std::sync::OnceLock::new(),
                managed: Mutex::new(HashMap::new()),
                managed_let_in: Mutex::new(HashMap::new()),
                harness_models: Arc::new(HarnessLists::new(since)),
                harness_models_writer: std::sync::OnceLock::new(),
                machine_line: std::sync::OnceLock::new(),
                vm_line: std::sync::OnceLock::new(),
                cua_line: std::sync::OnceLock::new(),
                storage_line: std::sync::OnceLock::new(),
                spotlight_line: std::sync::OnceLock::new(),
                os_permission_line: std::sync::OnceLock::new(),
                lines: std::sync::OnceLock::new(),
                cua_threads: Mutex::default(),
                cua_watch_sent: Mutex::default(),
                remote_cua: remote_cua::Router::default(),
                cua_takeovers: cua_takeover::Takeovers::default(),
                sandbox_features: Mutex::default(),
                gap_closes: Mutex::default(),
                join_from: crate::limit::Attempts::new(JOIN_PER_ADDRESS, JOIN_WINDOW),
                join_all: crate::limit::Attempts::new(JOIN_ALL, JOIN_WINDOW),
                join_live: crate::limit::Attempts::new(JOIN_PER_TOKEN, JOIN_WINDOW),
                usage: std::sync::OnceLock::new(),
                fleet: std::sync::OnceLock::new(),
                staging: std::sync::OnceLock::new(),
                skills: std::sync::OnceLock::new(),
                mcp: std::sync::OnceLock::new(),
                grants: std::sync::OnceLock::new(),
                reads: crate::attachments::ReadGates::default(),
                routines: std::sync::OnceLock::new(),
                silent_ping_ms: AtomicU64::new(whole_ms(SILENT_PING)),
                silent_grace_ms: AtomicU64::new(whole_ms(SILENT_GRACE)),
                write_timeout_ms: AtomicU64::new(whole_ms(WRITE_TIMEOUT)),
                page_actions: std::sync::OnceLock::new(),
                integration_reconciler: std::sync::OnceLock::new(),
                agent_nodes: std::sync::OnceLock::new(),
                stalled_ping_ms: AtomicU64::new(whole_ms(STALLED_PING)),
                open_actions: Mutex::default(),
                noting: Mutex::default(),
                hellos: Mutex::default(),
                links_put: Mutex::default(),
                nodes_put: Mutex::default(),
                #[cfg(test)]
                slow_take_ms: AtomicU64::new(0),
                #[cfg(test)]
                before_still_in: Mutex::default(),
                #[cfg(test)]
                after_link_put: Mutex::default(),
                #[cfg(test)]
                before_went_away: Mutex::default(),
                #[cfg(test)]
                after_shown: Mutex::default(),
            }),
        };
        nodes.inner.remote_cua.set_inner(&nodes.inner);
        nodes
    }

    /// How long a node's line may be silent before the hub pings it
    /// (`silent_ping`), how long after that ping before it is cut
    /// (`silent_grace`), and how long each of the hub's writes to it may
    /// wait for room (`write_timeout`): for connections made from now on.
    /// Each is at least a millisecond.
    #[doc(hidden)]
    pub fn set_link_timeouts(&self, silent_ping: Duration, silent_grace: Duration, write_timeout: Duration) {
        self.inner.silent_ping_ms.store(whole_ms(silent_ping), Ordering::Release);
        self.inner.silent_grace_ms.store(whole_ms(silent_grace), Ordering::Release);
        self.inner.write_timeout_ms.store(whole_ms(write_timeout), Ordering::Release);
    }

    /// Tests only: a reader held up on a frame pings its node every `every`
    /// ([`STALLED_PING`]), and taking each frame waits `slow` first, for
    /// connections made from now on.
    #[cfg(test)]
    fn set_slow_reader(&self, every: Duration, slow: Duration) {
        self.inner.stalled_ping_ms.store(whole_ms(every), Ordering::Release);
        self.inner.slow_take_ms.store(u64::try_from(slow.as_millis()).unwrap_or(u64::MAX), Ordering::Release);
    }

    /// Tests only: the next connections stop once their line is put, before
    /// they are checked against the record: `reached` is signalled there,
    /// and each waits for `go`.
    #[cfg(test)]
    pub(crate) fn pause_before_still_in(&self) -> (Arc<tokio::sync::Notify>, Arc<tokio::sync::Notify>) {
        let (reached, go) = (Arc::new(tokio::sync::Notify::new()), Arc::new(tokio::sync::Notify::new()));
        *self.inner.before_still_in.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some((reached.clone(), go.clone()));
        (reached, go)
    }

    /// Tests only: the next sandbox links stop once their line is put,
    /// before their link-up's awaits: `reached` is signalled there, and
    /// each waits for `go`.
    #[cfg(test)]
    fn pause_after_link_put(&self) -> (Arc<tokio::sync::Notify>, Arc<tokio::sync::Notify>) {
        let (reached, go) = (Arc::new(tokio::sync::Notify::new()), Arc::new(tokio::sync::Notify::new()));
        *self.inner.after_link_put.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some((reached.clone(), go.clone()));
        (reached, go)
    }

    /// Tests only: the next connection that ends stops once its line is
    /// taken, before it is said to be away: `reached` is signalled there,
    /// and it waits for `go`. The ones after it do not stop.
    #[cfg(test)]
    fn pause_before_went_away(&self) -> (Arc<tokio::sync::Notify>, Arc<tokio::sync::Notify>) {
        let (reached, go) = (Arc::new(tokio::sync::Notify::new()), Arc::new(tokio::sync::Notify::new()));
        *self.inner.before_went_away.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some((reached.clone(), go.clone()));
        (reached, go)
    }

    /// Tests only: as [`Nodes::pause_before_went_away`], for the next
    /// connection (a node's or a sandbox's link) just let in as the present
    /// one, before its link-up's awaits.
    #[cfg(test)]
    fn pause_after_shown(&self) -> (Arc<tokio::sync::Notify>, Arc<tokio::sync::Notify>) {
        let (reached, go) = (Arc::new(tokio::sync::Notify::new()), Arc::new(tokio::sync::Notify::new()));
        *self.inner.after_shown.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some((reached.clone(), go.clone()));
        (reached, go)
    }

    /// From now on, the record is told to remove a harness's models no node
    /// lists only once `settle` has passed since the hub started
    /// ([`HARNESS_MODELS_SETTLE_MS`]).
    pub fn set_harness_models_settle(&self, settle: Millis) {
        self.inner.harness_models.settle.store(settle, Ordering::Release);
        self.inner.harness_models.wake.notify_one();
    }

    /// Keeps every node's lists of its harnesses' models in the file at
    /// `path`, and takes up those kept there before the hub started
    /// ([`HarnessLists`]). Before any node joins.
    pub fn keep_harness_models_at(&self, path: std::path::PathBuf) {
        self.inner.harness_models.keep_at(path);
    }

    /// Lets go of the lists of harnesses' models no node has sent again for
    /// [`HARNESS_MODELS_KEPT_MS`], as the hub does by itself every
    /// [`HARNESS_MODELS_SWEEP`].
    pub fn sweep_harness_models(&self) {
        self.inner.sweep_harness_models();
    }

    /// Lets machines join with a token, through this record.
    pub fn let_join(&self, record: crate::record::Record) {
        if self.inner.record.set(record).is_err() {
            return;
        }
        let inner = Arc::downgrade(&self.inner);
        tokio::spawn(async move {
            let mut every = tokio::time::interval_at(tokio::time::Instant::now() + HARNESS_MODELS_SWEEP, HARNESS_MODELS_SWEEP);
            every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                every.tick().await;
                let Some(inner) = inner.upgrade() else { return };
                inner.sweep_harness_models();
            }
        });
    }

    /// Where the usage nodes import is kept.
    pub fn set_usage(&self, usage: Arc<crate::usage::Requests>) {
        let _ = self.inner.usage.set(usage);
    }

    /// Tells routines' scripts of nodes that come and go, and what their
    /// watchers and runs say.
    /// Sidebar Pages' actions, told when a node comes back.
    pub(crate) fn set_page_actions(&self, actions: &Arc<crate::sidebar_page_actions::Actions>) {
        let _ = self.inner.page_actions.set(Arc::downgrade(actions));
    }

    /// Connected built-ins' versions, told when a machine comes back. Held
    /// weakly: the leader's follow owns it, and a demotion ends it.
    pub(crate) fn set_integration_reconciler(&self, reconciler: &Arc<crate::integrations::reconcile::IntegrationReconciler>) {
        let _ = self.inner.integration_reconciler.set(Arc::downgrade(reconciler));
    }

    /// The Agent-Managed nodes' tunnels, told when a machine joins with a
    /// token ([`crate::agent_managed_nodes::AgentNodes::node_joined`]).
    pub(crate) fn set_agent_nodes(&self, agent_nodes: &Arc<crate::agent_managed_nodes::AgentNodes>) {
        let _ = self.inner.agent_nodes.set(Arc::downgrade(agent_nodes));
    }

    /// Whether `node` is connected now, and on a line that runs Sidebar
    /// Pages' actions; with its features, None when it is away.
    pub(crate) fn page_actions_now(&self, node: &NodeId) -> Option<bool> {
        let now = self.inner.now.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        now.get(node).filter(|now| now.connected).map(|now| now.features.iter().chain(&now.capabilities).any(|f| f == pill_proto::wire::CAP_PAGE_ACTIONS))
    }

    pub(crate) fn set_routines(&self, routines: mpsc::UnboundedSender<crate::routines::Msg>) {
        let _ = self.inner.routines.set(routines);
    }

    /// Tells the rollout of updates what nodes say of theirs.
    pub fn set_fleet(&self, fleet: Arc<crate::fleet::Fleet>) {
        let _ = self.inner.fleet.set(fleet);
    }

    /// Serves the files a turn names to the node it runs on, to copy onto
    /// its machine ([`NodeFrame::ReadAttachment`]).
    pub fn serve_attachments(&self, way: std::sync::Weak<crate::way_in::WayIn>, granted: crate::attachments::Granted) {
        let _ = self.inner.staging.set((way, granted));
    }

    /// Serves the files of the hub's skills a turn was given to the node or
    /// link it was sent to ([`NodeFrame::ReadSkillBlob`]), and notes which
    /// take them.
    pub fn serve_skills(&self, way: std::sync::Weak<crate::way_in::WayIn>, grants: Arc<crate::hub_skills::SkillGrants>) {
        let _ = self.inner.skills.set((way, grants));
    }

    /// Hosts the hub's MCP servers on their nodes and passes on calls of
    /// them from everywhere else ([`crate::mcp_proxy`]).
    pub fn serve_mcp(&self, mcp: Arc<crate::mcp_proxy::McpHub>) {
        let _ = self.inner.mcp.set(mcp);
    }

    /// The clients' lines, for the live pictures of computer use. From then
    /// on each computer-use node is told, as it changes, which of its
    /// threads that drive or wait for its desktop a screen has open: it
    /// takes live frames of those alone.
    pub fn set_lines(&self, lines: crate::clients::Lines) {
        if self.inner.lines.set(lines).is_err() {
            return;
        }
        let weak = Arc::downgrade(&self.inner);
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(CUA_WATCH_EVERY);
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tick.tick().await;
                let Some(inner) = weak.upgrade() else { break };
                inner.tell_watched();
            }
        });
    }

    /// Tells the grants out of each node welcomed again.
    pub fn set_grants(&self, grants: Arc<crate::grants::Grants>) {
        let _ = self.inner.grants.set(grants);
    }

    /// The threads' seats at the gateway, and the gateway (where the hub
    /// keeps one): from now on what a node says its threads run or hold
    /// opens or closes their seats as it is read, and a node that comes
    /// back sets what they held waiting on its word as it is welcomed.
    pub fn set_gateway_seats(&self, tokens: Arc<crate::tokens::Tokens>, gateway: Option<Arc<crate::gateway::Kept>>) {
        let _ = self.inner.tokens.set(tokens);
        if let Some(gateway) = gateway {
            let _ = self.inner.gateway.set(gateway);
        }
    }

    /// Lets a cloud thread sandbox's link go for good
    /// ([`Outbox::forget_sandbox`]: its connection, if any, cut), and all
    /// that is kept of it by its id, now (`Inner::link_went_away`): its
    /// serving, should it still be ending, finds its end said. Its drops
    /// for gaps go with it: kept across its own ends while they count,
    /// they have nothing to count for now.
    ///
    /// One step under [`Inner::noting`]: a connection of it still on its way
    /// in finds it let go, and never puts its line ([`Inner::put_link`]).
    pub(crate) fn forget_sandbox(&self, link: &NodeId, why: &str) {
        let inner = &self.inner;
        let _noting = inner.noting.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        inner.outbox.forget_sandbox(link, why);
        if !inner.closing() {
            inner.link_went_away_locked(link);
        }
        inner.link_features.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(link);
        inner.sandbox_features.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(link);
        inner.gap_closes.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(link);
    }

    /// The harnesses' grants, once the hub has set them.
    pub fn grants(&self) -> Option<Arc<crate::grants::Grants>> {
        self.inner.grants.get().cloned()
    }

    /// Sends a sandbox's link an order it answers only once it has carried
    /// out every frame queued for it before (its settings again, under an id
    /// of their own: `pill-node` takes settings on the same line of orders
    /// as a grant, after each grant before them is written or taken back),
    /// and waits, at most `within`, for that answer. `conn` is the
    /// connection the frames it vouches for were sent on: only that one's
    /// answer counts. `true` once the sandbox said it carried them out;
    /// `false` where the link has no connection or another one than `conn`
    /// (dialled again since: the frames sent on the one before may never
    /// have been carried out), the order could not be queued, the
    /// connection ended first, the sandbox said it could not, or the time
    /// ran out.
    pub(crate) async fn flush_sandbox_orders(&self, link: &NodeId, conn: u64, within: Duration) -> bool {
        let inner = &self.inner;
        if inner.outbox.connection(link) != Some(conn) {
            return false;
        }
        let id = format!("{BARRIER_PREFIX}{}", inner.next_barrier.fetch_add(1, Ordering::AcqRel));
        // Waiting before it is sent: an answer can never come first. Let go
        // however this ends (in time, late, or called off).
        let rx = inner.barriers.wait(&id, link, conn);
        struct Waiting<'a>(&'a Inner, String);
        impl Drop for Waiting<'_> {
            fn drop(&mut self) {
                self.0.barriers.forget(&self.1);
            }
        }
        let _waiting = Waiting(inner, id.clone());
        let sent = inner.settings.send_or_base(&inner.outbox, link, conn, |mut settings| {
            settings.id = id;
            settings
        });
        if !sent {
            return false;
        }
        matches!(tokio::time::timeout(within, rx).await, Ok(Ok(true)))
    }

    /// Orders a node to update itself. False when it is not connected.
    pub fn order_update(&self, node: &NodeId, order: pill_proto::fleet::UpdateOrder) -> bool {
        let connected = self.inner.now.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).is_some_and(|now| now.connected);
        if connected {
            self.inner.outbox.send(node, &HubFrame::Update(order));
        }
        connected
    }

    /// Tells a node the rollout behind order `id` was called off
    /// ([`HubFrame::UpdateCancel`]): one still staging or draining it stops
    /// before its swap. False when it is not connected.
    pub fn send_update_cancel(&self, node: &NodeId, id: &str) -> bool {
        let connected = self.inner.now.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).is_some_and(|now| now.connected);
        if connected {
            self.inner.outbox.send(node, &HubFrame::UpdateCancel(pill_proto::fleet::UpdateCancel { id: id.to_owned() }));
        }
        connected
    }

    /// The hub is restarting: every node's connection is told so and
    /// closed, and no node is welcomed from now on. Returns how many were
    /// connected.
    pub fn drain(&self) -> usize {
        self.drain_for(RESTARTING)
    }

    /// As [`Nodes::drain`], every node told `why`: [`RESTARTING`], or
    /// [`STOPPING`] for a stop (then also each refused while it drains).
    pub fn drain_for(&self, why: &'static str) -> usize {
        self.inner.stopping.store(why == STOPPING, Ordering::Release);
        self.inner.draining.store(true, Ordering::Release);
        self.inner.outbox.close_all(why)
    }

    /// The hub moved to another machine: every node's connection is closed,
    /// saying so, and none is welcomed here from now on. Returns how many
    /// were connected.
    pub fn hub_moved(&self) -> usize {
        self.inner.moved.store(true, Ordering::Release);
        self.inner.outbox.close_all(HUB_MOVED)
    }

    /// Whether the hub is stopping, restarting or moved away: it closed
    /// every line itself, and welcomes none from then on.
    pub(crate) fn closing(&self) -> bool {
        self.inner.closing()
    }

    /// Waits until every connection a drain closed has ended: what each
    /// node sent before it was told is taken in by then.
    pub async fn drained(&self) {
        loop {
            let ended = self.inner.ended.notified();
            tokio::pin!(ended);
            ended.as_mut().enable();
            if self.inner.open.load(Ordering::Acquire) == 0 {
                return;
            }
            ended.await;
        }
    }

    /// Listens where nodes dial in, and serves every connection until the
    /// task is dropped. Returns the address it listens on.
    pub async fn listen(&self, address: &str) -> Result<(SocketAddr, tokio::task::JoinHandle<()>), String> {
        self.listen_on(HeldPort::hold(address).await?)
    }

    /// As [`Nodes::listen`], at a port held for it: the same socket, so no
    /// dial is taken there until now, and none is refused after one was.
    pub fn listen_on(&self, held: HeldPort) -> Result<(SocketAddr, tokio::task::JoinHandle<()>), String> {
        let (bound, taking) = self.taking(held)?;
        Ok((bound, tokio::spawn(taking)))
    }

    /// Listens at a held port: where, and what takes the dials for as long
    /// as it is run.
    fn taking(&self, held: HeldPort) -> Result<(SocketAddr, impl std::future::Future<Output = ()> + Send + 'static), String> {
        let HeldPort { address, socket } = held;
        let listener = socket.listen(LISTEN_BACKLOG).map_err(|err| format!("{address}: {err}"))?;
        let bound = listener.local_addr().map_err(|err| err.to_string())?;
        let inner = self.inner.clone();
        // From now on the hub's MCP servers' hosts may dial back in.
        if let Some(mcp) = inner.mcp.get() {
            mcp.note_listening();
        }
        let knocks = crate::knocks::Knocks::new("nodes not let in yet", crate::knocks::NODES);
        let taking = async move {
            loop {
                let Ok((stream, peer)) = listener.accept().await else {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    continue;
                };
                // Before anything is spent on it: closed at once while too many
                // are open that are no node the hub knows yet.
                let Some((place, mut turn)) = knocks.enter(peer.ip()) else { continue };
                let _ = stream.set_nodelay(true);
                let inner = inner.clone();
                tokio::spawn(async move {
                    // A paired node fetching a release file the hub holds: it
                    // shows its key in the head read here, and keeps its place
                    // until that key is checked.
                    if let Some(fleet) = inner.fleet.get() {
                        let head = tokio::select! {
                            () = turn.is_over() => return,
                            head = crate::front::peek_head(&stream) => head,
                        };
                        if head.is_some_and(|head| !head.is_upgrade() && head.path.starts_with("/fleet/artifact/")) {
                            return tokio::select! {
                                () = turn.is_over() => {}
                                () = fleet.relay(stream, &inner.keys, inner.record.get(), || place.let_in()) => {}
                            };
                        }
                    }
                    // Never cut half way once it is let in: its place is let
                    // go of then, and only one that has it is put out.
                    tokio::select! {
                        () = turn.is_over() => {}
                        () = inner.serve_held(Box::new(stream), peer.ip().to_string(), Some(place)) => {}
                    }
                });
            }
        };
        Ok((bound, taking))
    }

    /// Takes nodes at an address this machine does not have yet, once it
    /// has it: `hold` is tried every `every` until it does. `waits` is told
    /// why each time that changes, and none once nodes are taken. One task,
    /// the wait and the listening alike: dropped, both end.
    pub async fn listen_once_there<F, H>(&self, every: Duration, hold: H, waits: impl Fn(Option<String>))
    where
        F: std::future::Future<Output = Result<HeldPort, NotHeld>>,
        H: Fn() -> F,
    {
        let mut said = None;
        loop {
            let why = match hold().await {
                Ok(held) => match self.taking(held) {
                    Ok((_, taking)) => {
                        waits(None);
                        return taking.await;
                    }
                    Err(why) => why,
                },
                Err(why) => why.to_string(),
            };
            if said.as_ref() != Some(&why) {
                waits(Some(why.clone()));
                said = Some(why);
            }
            tokio::time::sleep(every).await;
        }
    }

    /// Listens on a local socket for this machine's own node. Only a
    /// process of the hub's own user is heard, as the system says it; the
    /// node's key is then checked like any node's. The socket's folder must
    /// be the hub's user's alone.
    #[cfg(unix)]
    pub fn listen_local(&self, path: &std::path::Path) -> Result<tokio::task::JoinHandle<()>, String> {
        use std::os::unix::fs::PermissionsExt;
        let folder = path.parent().ok_or_else(|| format!("{}: no folder", path.display()))?;
        std::fs::create_dir_all(folder).map_err(|err| format!("{}: {err}", folder.display()))?;
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700)).map_err(|err| format!("{}: {err}", folder.display()))?;
        // A socket left by a hub that stopped: nobody listens there.
        if std::os::unix::net::UnixStream::connect(path).is_ok() {
            return Err(format!("{}: a hub is already listening there", path.display()));
        }
        let _ = std::fs::remove_file(path);
        let listener = tokio::net::UnixListener::bind(path).map_err(|err| format!("{}: {err}", path.display()))?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).map_err(|err| format!("{}: {err}", path.display()))?;
        // SAFETY: getuid cannot fail and touches nothing.
        let me = unsafe { libc::getuid() };
        let inner = self.inner.clone();
        Ok(tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    continue;
                };
                match stream.peer_cred() {
                    Ok(peer) if peer.uid() == me => {}
                    _ => {
                        inner.refuse(None, "a process of another user dialled the local socket");
                        continue;
                    }
                }
                let inner = inner.clone();
                tokio::spawn(async move { inner.serve(Box::new(stream), "local".to_owned()).await });
            }
        }))
    }

    /// Listens for this machine's own node on Windows: a named pipe that
    /// only the hub's own user may open, from this machine alone, named in
    /// the file at `path` (`crate::win_os`); the node's key is then checked
    /// like any node's. The pipe's DACL is what the peer's uid is on Unix.
    /// The file's folder is made the hub's user's alone.
    #[cfg(windows)]
    pub fn listen_local(&self, path: &std::path::Path) -> Result<tokio::task::JoinHandle<()>, String> {
        use pill_platform::storage::{OsStorage, PrivateStorage};
        let folder = path.parent().ok_or_else(|| format!("{}: no folder", path.display()))?;
        OsStorage.ensure_dir_private(folder).map_err(|err| format!("{}: {err}", folder.display()))?;
        let mut listener = crate::win_os::PipeListener::bind(path).map_err(|err| format!("{}: {err}", path.display()))?;
        let inner = self.inner.clone();
        Ok(tokio::spawn(async move {
            loop {
                let Ok(pipe) = listener.accept().await else {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    continue;
                };
                let inner = inner.clone();
                tokio::spawn(async move { inner.serve(Box::new(pipe), "local".to_owned()).await });
            }
        }))
    }

    /// Every paired node, with how it is now.
    /// Where clients' reads of files on a place go.
    pub fn files(&self) -> Arc<crate::files::Files> {
        self.inner.files.clone()
    }

    pub fn setup(&self) -> Arc<crate::setup::Setup> {
        self.inner.setup.clone()
    }

    /// The system jobs asked of nodes' harnesses, waiting for answers.
    pub fn asks(&self) -> Arc<crate::asker::Asks> {
        self.inner.asks.clone()
    }

    /// The nodes connected now, with how each is: what a system job is
    /// asked of picks among them.
    pub fn connected_now(&self) -> Vec<(NodeId, NodeNow)> {
        let now = self.inner.now.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut connected: Vec<(NodeId, NodeNow)> = now.iter().filter(|(_, n)| n.connected).map(|(id, n)| (id.clone(), n.clone())).collect();
        connected.sort_by(|a, b| a.1.since.cmp(&b.1.since).then_with(|| a.0.cmp(&b.0)));
        connected
    }

    /// Whether `id`, a node or a sandbox's link, is connected now and says
    /// `feature`.
    pub fn says(&self, id: &NodeId, feature: &str) -> bool {
        let node = self.inner.now.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(id).is_some_and(|now| now.connected && now.features.iter().any(|f| f == feature));
        node || self.inner.link_features.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(id).is_some_and(|(_, said)| said.iter().any(|f| f == feature))
    }

    /// Whether `id` is a cloud sandbox's link connected now: never a node
    /// (one [`Nodes::connected_now`] lists), only a link served on its
    /// present connection, and no longer once that ends.
    pub fn is_sandbox_link(&self, id: &NodeId) -> bool {
        self.inner.link_features.lock().unwrap_or_else(std::sync::PoisonError::into_inner).contains_key(id)
    }

    /// Whether `id` is an Agent-Managed server, as noted before its line was
    /// routable ([`Inner::note_managed`]); a node the hub could read no row
    /// of counts as one ([`welcome_mark`]).
    pub(crate) fn is_agent_managed(&self, id: &NodeId) -> bool {
        self.inner.managed.lock().unwrap_or_else(std::sync::PoisonError::into_inner).contains_key(id)
    }

    /// Whether `id` is a node whose hello named the sandbox provider it runs
    /// in ([`NodeNow::sandbox`]): a cloud sandbox, never anyone's machine.
    pub fn in_sandbox(&self, id: &NodeId) -> bool {
        self.inner.now.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(id).is_some_and(|now| now.sandbox.is_some())
    }

    /// When `node`'s present connection last said anything at all, by the
    /// hub's clock: its welcome, or any frame, ping or pong read since.
    /// None for a node never welcomed since the hub started, or a sandbox's
    /// link not connected now.
    pub fn heard(&self, node: &NodeId) -> Option<pill_proto::Millis> {
        self.inner.heard.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).map(|heard| heard.load(Ordering::Acquire))
    }

    /// `node`'s last heartbeat on its present connection, with when the hub
    /// read it (its clock): how often it beats, and how each system job's
    /// run there stands. None before the connection's first, or for a node
    /// not connected.
    pub fn beat(&self, node: &NodeId) -> Option<(pill_proto::Millis, Heartbeat)> {
        let now = self.inner.now.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let now = now.get(node).filter(|now| now.connected)?;
        Some((now.heartbeat_read?, now.heartbeat.clone()?))
    }

    /// Serves a cloud thread sandbox's link the hub dialled
    /// ([`crate::sandbox_links`]): see `Inner::serve_sandbox`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn serve_sandbox(
        &self,
        link: NodeId,
        thread: ThreadId,
        socket: Socket,
        progress: StreamProgress,
        forwarder: Option<Arc<crate::gateway_tunnel::GatewayTunnelForwarder>>,
        welcomed: tokio::sync::oneshot::Sender<Result<String, String>>,
        fresh: bool,
        allow_older: bool,
        release: &str,
    ) -> String {
        self.inner.clone().serve_sandbox(link, thread, socket, progress, forwarder, welcomed, fresh, allow_older, release).await
    }

    /// The outbox frames to nodes go through.
    pub fn outbox(&self) -> &Outbox {
        &self.inner.outbox
    }

    /// The member stopped `thread`'s computer use: its remote calls stop
    /// now, and none is passed on for the rest of its turn ([`remote_cua`]).
    pub(crate) fn remote_cua_stop_thread(&self, thread: &ThreadId) {
        self.inner.remote_cua_stop_thread(thread);
    }

    /// The machines the hub passed `thread`'s calls to in its open turn, or
    /// is passing one to now: where a stop that names no machine goes first.
    pub(crate) fn remote_cua_driven(&self, thread: &ThreadId) -> Vec<NodeId> {
        self.inner.remote_cua_driven(thread)
    }

    /// Whether `node` is connected now and takes computer use from other
    /// places on its present connection (`remote_computer_use`).
    pub(crate) fn speaks_remote_cua_now(&self, node: &NodeId) -> bool {
        self.inner.remote_cua_target_speaks(node)
    }

    /// A machine's computer use was set: the links are told again what
    /// they may drive.
    pub(crate) fn remote_cua_kick(&self) {
        self.inner.remote_cua.kick();
    }

    /// Whether `node` is connected now on a line that speaks computer use:
    /// an order for its computer use reaches it now, else it waits.
    pub fn speaks_cua_now(&self, node: &NodeId) -> bool {
        let now = self.inner.now.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        now.get(node).is_some_and(|now| now.connected && now.features.iter().any(|f| f == pill_proto::cua::CUA_FEATURE))
    }

    /// Whether `node` is connected now on a line that says `feature`: a
    /// node as [`Inner::now`] has it, or a cloud sandbox's link (never in
    /// `now`) as its present connection said it
    /// ([`Inner::sandbox_features`]).
    pub fn says_now(&self, node: &NodeId, feature: &str) -> bool {
        {
            let now = self.inner.now.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(now) = now.get(node) {
                return now.connected && now.features.iter().any(|f| f == feature);
            }
        }
        let conn = {
            let kept = self.inner.sandbox_features.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            kept.get(node).filter(|(_, features)| features.iter().any(|f| f == feature)).map(|(conn, _)| *conn)
        };
        conn.is_some_and(|conn| self.inner.outbox.connection(node) == Some(conn))
    }

    /// The nodes connected now.
    pub fn online(&self) -> std::collections::HashSet<NodeId> {
        let now = self.inner.now.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        now.iter().filter(|(_, n)| n.connected).map(|(id, _)| id.clone()).collect()
    }

    /// What reads say of the nodes' updates now ([`update_told`]), by node:
    /// only those with one to tell of. A node that went away as it staged or
    /// drained may have stopped since: neither is said of it until it is
    /// back and says so. One that went away as it swapped is restarting onto
    /// the version, which is still said.
    pub(crate) fn updates_told(&self) -> HashMap<NodeId, serde_json::Value> {
        use pill_proto::fleet::NodeUpdateState as S;
        let now = self.inner.now.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        now.iter()
            .filter_map(|(id, n)| {
                let report = n.update_report.as_ref()?;
                if !n.connected && matches!(report.state, S::Staging | S::Draining) {
                    return None;
                }
                Some((id.clone(), update_told(report)?))
            })
            .collect()
    }

    pub fn list(&self) -> Vec<NodeReport> {
        let now = self.inner.now.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        self.inner
            .keys
            .nodes()
            .into_iter()
            .map(|paired| NodeReport {
                now: now.get(&paired.id).cloned().unwrap_or_default(),
                id: paired.id,
                name: paired.name,
                revoked: paired.revoked,
                paired_at: paired.paired_at,
            })
            .collect()
    }

    /// The last connections that were turned away, oldest first, and how
    /// many there have been in all.
    pub fn refused(&self) -> (u64, Vec<Refusal>) {
        let kept = self.inner.refused.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        (self.inner.refusals.load(Ordering::Relaxed), kept.iter().cloned().collect())
    }

    pub fn carries(&self, node: &NodeId) -> Option<Carries> {
        self.inner.now.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).map(|now| now.carries.clone())
    }

    /// Frames from nodes that could not be read.
    pub fn unread(&self) -> u64 {
        self.inner.unread.load(Ordering::Relaxed)
    }

    /// How many frames sandbox links sent for threads they do not run, all
    /// dropped.
    pub fn foreign_link_frames(&self) -> u64 {
        self.inner.foreign_link_frames.load(Ordering::Relaxed)
    }
}

/// How a fresh sandbox refused for a `pill-node` too old to go on with its
/// thread is said: for good, never a passing failure (see
/// [`sandbox_too_old`]).
pub(crate) const SANDBOX_TOO_OLD: &str = "the sandbox's pill-node is too old to go on with a thread that already ran";

/// Whether a sandbox's link was refused because its `pill-node` cannot go
/// on with the thread ([`SANDBOX_TOO_OLD`]): it never will, so the sandbox
/// is let go rather than dialled again.
pub(crate) fn sandbox_too_old(why: &str) -> bool {
    why.starts_with(SANDBOX_TOO_OLD)
}

/// How a sandbox's server that took its link and sent no hello in time is
/// said: it may be wedged as it woke, so a bootstrap may start it anew;
/// for now, never for good.
pub(crate) const SANDBOX_NO_HELLO: &str = "the sandbox said no hello in time";

/// How a sandbox's link that broke as its welcome was written, or was
/// dropped or replaced before the runner heard it is up, is said: its
/// server sent a hello, so the network between (or the hub), not the
/// server, ended it.
pub(crate) const SANDBOX_LINK_BROKE_BEFORE_WELCOME: &str = "the sandbox's link broke before it was welcomed";

/// How a sandbox's link that took no welcome in time is said, followed by
/// how long it was given (` <n> ms`): its server sent a hello.
pub(crate) const SANDBOX_TOOK_NO_WELCOME: &str = "the sandbox's link took no welcome in";

/// How a sandbox's link that ended before its handshake was over is said,
/// its serve gone with no word (a panic, an abort): most often before a
/// hello, as a wedged server's would, but at any point before its welcome,
/// after a hello too.
pub(crate) const SANDBOX_LINK_ENDED_BEFORE_WELCOME: &str = "the sandbox's link ended before it was welcomed";

/// How a sandbox's link refused for a `pill-node` of an older release than
/// the hub's is said ([`sandbox_stale`]): never served a turn, given the
/// hub's release's in place and dialled again.
pub(crate) const SANDBOX_STALE: &str = "the sandbox's pill-node is of an older release than the hub's";

/// Why a sandbox's link is refused for a `pill-node` of release `had`,
/// older than `release`, the one the hub gives its sandboxes now (its
/// own, or a newer one its machines took: `crate::sandbox_bin::sandbox_release`).
/// [`SANDBOX_STALE`] first, and `had` before " on a ", as
/// `crate::sandbox_links` reads it back.
pub(crate) fn sandbox_stale_said(had: &str, release: &str) -> String {
    format!("{SANDBOX_STALE} ({had} on a hub whose sandboxes take {release})")
}

/// Whether a sandbox's link was refused for an older `pill-node`
/// ([`SANDBOX_STALE`]).
pub(crate) fn sandbox_stale(why: &str) -> bool {
    why.starts_with(SANDBOX_STALE)
}

/// A node's line: over the network, or the local socket this machine's own
/// node dials.
pub(crate) trait Line: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static {}
impl<T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static> Line for T {}

pub(crate) type Socket = tokio_tungstenite::WebSocketStream<Box<dyn Line>>;
type Sink = futures_util::stream::SplitSink<Socket, Message>;

async fn close(sink: &mut Sink, why: &str) {
    // A reason longer than a close frame can carry is cut.
    let reason: String = why.chars().take(100).collect();
    let frame = CloseFrame { code: CloseCode::Policy, reason: reason.into() };
    // A peer that is gone never makes room for it: never waited on for long.
    let _ = tokio::time::timeout(CLOSE_TIMEOUT, async {
        let _ = sink.send(Message::Close(Some(frame))).await;
        let _ = sink.close().await;
    })
    .await;
}

/// What one connection has done with lists of tools, by hash. Made new with
/// each connection: a node that dials again is sent each list again before
/// the first thread that names it.
#[derive(Default)]
pub(crate) struct Catalogs {
    /// The lists sent to the node.
    sent: HashSet<String>,
    /// The lists the node said it does not hold after they were sent (it
    /// could not keep them, or no longer holds them): each thread's list
    /// under one of these hashes goes whole from then on, so the line never
    /// goes round sending one again.
    whole: HashSet<String>,
}

impl Catalogs {
    /// What a new connection starts from: the lists its node's hello says it
    /// holds ([`Hello::tool_catalogs`]) count as sent, so a thread named by
    /// one is sent only its [`HubFrame::ToolsRef`]. Only to a node that takes
    /// lists by hash (`catalogs`), at most [`HELD_CATALOGS_MAX`], each a
    /// [`tool_catalog_hash`]: anything else is passed over. A list it
    /// names and turns out not to hold goes whole from then on
    /// ([`forget_missing_catalog`]), as one sent and let go.
    pub(crate) fn held(hello: &Hello, catalogs: bool) -> SentCatalogs {
        let mut held = Catalogs::default();
        if catalogs {
            held.sent = hello
                .tool_catalogs
                .iter()
                .take(HELD_CATALOGS_MAX)
                .filter(|hash| hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
                .cloned()
                .collect();
        }
        Arc::new(Mutex::new(held))
    }
}

pub(crate) type SentCatalogs = Arc<Mutex<Catalogs>>;

/// What goes out on a line for one frame. To a node that takes lists by hash
/// (`catalogs`), a thread's whole list ([`HubFrame::Tools`]) goes as a
/// [`HubFrame::ToolsRef`] under the same id, after the list itself
/// ([`HubFrame::ToolCatalog`]) the first time this connection sends it.
/// Every other frame, and every frame to a node without it, goes as it is.
pub(crate) fn expand_tools(text: String, catalogs: bool, sent: &Mutex<Catalogs>) -> Vec<String> {
    // The tag is the first field serde writes.
    if !catalogs || !text.starts_with(r#"{"frame":"tools","#) {
        return vec![text];
    }
    let Ok(HubFrame::Tools(order)) = serde_json::from_str::<HubFrame>(&text) else {
        return vec![text];
    };
    let hash = tool_catalog_hash(&order.tools);
    let mut out = Vec::with_capacity(2);
    let new = {
        let mut sent = sent.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if sent.whole.contains(&hash) {
            return vec![text];
        }
        sent.sent.insert(hash.clone())
    };
    if new {
        match serde_json::to_string(&HubFrame::ToolCatalog(ToolCatalog { hash: hash.clone(), tools: order.tools })) {
            Ok(catalog) => out.push(catalog),
            Err(_) => {
                sent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).sent.remove(&hash);
                return vec![text];
            }
        }
    }
    match serde_json::to_string(&HubFrame::ToolsRef(ToolsRef { id: order.id, thread: order.thread, hash })) {
        Ok(reference) => out.push(reference),
        Err(_) => return vec![text],
    }
    out
}

/// Whether a frame is a branch handoff's order (`git_bundle_*`): up to a
/// mebibyte of a bundle, base64ed, or one that must keep its place among
/// those. The tag is the first field serde writes.
fn is_bulk(text: &str) -> bool {
    text.starts_with(r#"{"frame":"git_bundle_"#)
}

/// How many bulk frames ([`is_bulk`]) a writer holds back at most while
/// others pass them: past it, it takes nothing more off its queue until one
/// has gone, so a node that takes nothing still fills its queue and is cut.
const HELD_BULK_MOST: usize = 64;

/// How a node's line is pinged by its writer ([`write_out_within`]).
#[derive(Clone, Default)]
struct Pings {
    /// A question whether the node is still there, its line silent
    /// ([`SilentWatch`]): an empty ping.
    probe: Arc<tokio::sync::Notify>,
    /// Word that the hub is alive though its reader is held up on a slow
    /// frame ([`take_reading`]): a ping carrying
    /// [`pill_proto::wire::BUSY_PING_PAYLOAD`], so a node whose writes it
    /// holds up waits its turn rather than giving the line up.
    busy: Arc<tokio::sync::Notify>,
}

/// Sends what the hub has for a node, until the line is closed. Whatever is
/// ready together goes out together, the acknowledgements gathered beside
/// the queue with it. Each write is timed by [`WRITE_TIMEOUT`].
///
/// `pings` ask it to ping the node: [`Pings`].
#[cfg(test)]
async fn write_out(sink: Sink, rx: mpsc::Receiver<Out>, acks: Acks, catalogs: bool, sent: SentCatalogs, pings: Pings) {
    write_out_within(pill_proto::IdGen::new().id(1), sink, rx, acks, catalogs, sent, pings, StreamProgress::new(), WRITE_TIMEOUT).await
}

/// One write to a node's line, timed by `write_timeout` over `progress`
/// ([`until_stalled`]). False when the line is given up: it broke, or it
/// stopped moving, or went on past its cap (said, as nothing else would say
/// why the writer stopped).
async fn wrote<E>(who: &NodeId, write: impl std::future::Future<Output = Result<(), E>>, progress: &StreamProgress, write_timeout: Duration) -> bool {
    match until_stalled(write, progress, write_timeout, write_cap(write_timeout)).await {
        Ok(Ok(())) => true,
        Ok(Err(_)) => false,
        Err(why) => {
            eprintln!("pill-hub: writing to {who}'s line {}: the line is given up", write_timed_out(why, write_timeout));
            false
        }
    }
}

/// As [`write_out`], each write (a ping; an acknowledgement or a frame fed;
/// a flush) timed by `write_timeout` over `progress`: a line that takes
/// nothing for that long is given up, and the writer ends, so a half-dead
/// peer never holds it; one that moves, however slowly, has up to
/// [`MAX_WRITE_MULTIPLIER`] of it. Timed write by write, not over a whole
/// batch: a batch takes all the queue holds (up to the outbox's bound,
/// files' pieces among it), which a slow line that is alive may take longer
/// than that to carry.
///
/// A branch handoff's frames ([`is_bulk`]) give way to every other: they go
/// one at a time, in their own order, each once nothing else is queued, so
/// they wait for as long as other frames come faster than the line takes
/// them. A tool's answer queued behind several of them on a slow line would
/// otherwise reach the node after its caller stopped waiting, as if the hub
/// had never answered. All of them go before the line is closed. A ping goes
/// before either: it is late after the one frame on the line at most.
#[allow(clippy::too_many_arguments)]
async fn write_out_within(who: NodeId, mut sink: Sink, mut rx: mpsc::Receiver<Out>, acks: Acks, catalogs: bool, sent: SentCatalogs, pings: Pings, progress: StreamProgress, write_timeout: Duration) {
    let progress = &progress;
    let mut held: std::collections::VecDeque<String> = std::collections::VecDeque::new();
    loop {
        let mut closing = None;
        let mut ended = false;
        let mut out = tokio::select! {
            // In this order, not at random: one held back is always ready,
            // and would else go before a ping as often as not.
            biased;
            // A question whether the node is still there, its line silent:
            // anything the node says counts.
            () = pings.probe.notified() => {
                if !wrote(&who, sink.send(Message::Ping(Vec::new())), progress, write_timeout).await {
                    return;
                }
                continue;
            }
            // Word to the node that the hub is alive, though its reader is
            // held up: the node's writes wait their turn.
            () = pings.busy.notified() => {
                if !wrote(&who, sink.send(Message::Ping(pill_proto::wire::BUSY_PING_PAYLOAD.to_vec())), progress, write_timeout).await {
                    return;
                }
                continue;
            }
            () = acks.woken() => None,
            out = rx.recv(), if held.len() < HELD_BULK_MOST => {
                ended = out.is_none();
                out
            }
            // One held back is ready to go: whatever else is, goes first.
            () = std::future::ready(()), if !held.is_empty() => None,
        };
        for ack in acks.take() {
            let Ok(text) = serde_json::to_string(&HubFrame::Ack(ack)) else { continue };
            if !wrote(&who, sink.feed(Message::Text(text)), progress, write_timeout).await {
                return;
            }
        }
        loop {
            match out.take() {
                Some(Out::Frame(text)) if is_bulk(&text) => held.push_back(text),
                Some(Out::Frame(text)) => {
                    for text in expand_tools(text, catalogs, &sent) {
                        if !wrote(&who, sink.feed(Message::Text(text)), progress, write_timeout).await {
                            return;
                        }
                    }
                }
                Some(Out::Flush) | None => {}
                Some(Out::Close(why)) => {
                    closing = Some(why);
                    break;
                }
            }
            if held.len() >= HELD_BULK_MOST {
                break;
            }
            match rx.try_recv() {
                Ok(more) => out = Some(more),
                Err(_) => break,
            }
        }
        if !wrote(&who, sink.flush(), progress, write_timeout).await {
            return;
        }
        // One, then whatever else came meanwhile; all of them before the end.
        let last = ended || closing.is_some();
        while let Some(text) = held.pop_front() {
            if !wrote(&who, sink.send(Message::Text(text)), progress, write_timeout).await {
                return;
            }
            if !last {
                break;
            }
        }
        if let Some(why) = closing {
            close(&mut sink, &why).await;
            return;
        }
        if ended {
            return;
        }
    }
}

/// What a node's hello is let do.
#[derive(Debug, PartialEq, Eq)]
enum Door {
    /// In: a paired node's, as the record says.
    In,
    /// Not paired, and it shows a join token: the record is asked to pair it.
    Join,
    /// Turned away, and why: not paired, revoked, or the wrong key.
    Refused(&'static str),
    /// Could not be checked just now: told to dial again, never refused.
    Again(String),
}

/// Whether a hello is a paired node's ([`crate::node_admitted`]): what is
/// held is read again while stale and a `Yes` is checked against the
/// node's row in the record, so a node revoked there is turned away even
/// while the nodes held say it is live, on every hello and so on every
/// dial back. A hub with no record (only in tests) has what is held alone.
async fn door(record: Option<&crate::record::Record>, keys: &Keys, hello: &Hello) -> Door {
    let admit = match record {
        Some(record) => match crate::node_admitted(record, keys, &hello.node, &hello.key).await {
            Ok(admit) => admit,
            Err(why) => return Door::Again(why),
        },
        None => keys.admits(&hello.node, &hello.key),
    };
    match admit {
        Admit::Yes { .. } => Door::In,
        Admit::Unpaired if hello.join.as_deref().is_some_and(|t| !t.trim().is_empty()) => Door::Join,
        other => Door::Refused(other.reason()),
    }
}

/// Whether the join token of this digest lets a machine in now: a look, with
/// nothing written. One that fails says no, and the attempt is counted as any
/// other.
async fn lets_in(record: &crate::record::Record, digest: &str) -> bool {
    let (digest, now) = (digest.to_owned(), record.now());
    let live = record.read_fast(move |store| {
        let ws = store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)?;
        Ok(ws.is_some_and(|ws| ws.enrollments.iter().any(|e| e.kind == pill_proto::EnrollKind::Node && e.digest.eq_ignore_ascii_case(&digest) && e.usable(now).is_ok())))
    });
    live.await.unwrap_or(false)
}

/// The answer to a WebSocket opened on the nodes' address: a node is never a
/// page in a browser, so one that says an `Origin` is refused, whatever it is.
#[allow(clippy::result_large_err)]
fn no_page(request: &Request, response: Response) -> Result<Response, ErrorResponse> {
    if !request.headers().contains_key("origin") {
        return Ok(response);
    }
    let mut refused = ErrorResponse::new(Some("a page may not open a node's line".to_owned()));
    *refused.status_mut() = StatusCode::FORBIDDEN;
    Err(refused)
}

/// Whether a hello said nothing of its machine that goes on its row.
fn says_nothing(said: &pill_proto::command::NodeReported) -> bool {
    said.os.is_empty() && said.sandbox.is_none() && said.capacity.is_none() && said.threads_dir.is_none() && said.home.is_none()
}

/// Whether the node's row still says where it keeps its threads' folders, or
/// its home: then a hello that says nothing is kept too, as it takes that
/// back (a thread's own folder is told by the one, what `~/` is by the
/// other). A row that cannot be read counts as one that does: keeping the
/// hello again changes nothing.
async fn folders_kept(record: &crate::record::Record, node: &NodeId) -> bool {
    let at = node.clone();
    match record.read_fast(move |store| store.find::<pill_proto::Node>(at.as_str())).await {
        Ok(row) => row.is_some_and(|row| row.threads_dir.is_some() || row.home.is_some()),
        Err(_) => true,
    }
}

/// Whether a node let in by `door` is still a paired node's, its line now
/// put where a revoke cuts it: `None` keeps it, else why its line is
/// closed. A row that cannot be read says nothing of the node: it is told
/// to dial again, never that it is not paired.
async fn still_in(record: &crate::record::Record, node: &NodeId, key: &str) -> Option<&'static str> {
    match crate::node_in_record(record, node, key).await {
        Ok(Admit::Yes { .. }) => None,
        Ok(other) => Some(other.reason()),
        Err(_) => Some(CHECK_AGAIN),
    }
}

impl Inner {
    /// What a node is told while the hub drains: [`STOPPING`] for a stop,
    /// else [`RESTARTING`].
    fn drain_reason(&self) -> &'static str {
        if self.stopping.load(Ordering::Acquire) { STOPPING } else { RESTARTING }
    }

    /// Pairs the machine of a hello that shows a join token, if the record
    /// finds the token lets one more in. The token itself is never kept:
    /// only its digest is shown to the record. `place`, the connection's among
    /// those not known, is let go of before a good token is spent.
    async fn join(&self, hello: &Hello, from: &str, place: &mut Option<crate::knocks::Place>) -> Result<(), String> {
        let Some(record) = self.record.get() else {
            return Err("this hub takes no join tokens".into());
        };
        // Counted before anything is written: one that lets machines in now,
        // by itself, so tokens made up elsewhere never keep its machines out;
        // any other, by its address, then all together.
        let token = hello.join.as_deref().unwrap_or("").trim();
        let shown = crate::keys::digest(token);
        let live = lets_in(record, &shown).await;
        let allowed = match live {
            true => self.join_live.allow(&shown),
            false => self.join_from.allow(from) && self.join_all.allow("all"),
        };
        if !allowed {
            return Err(TOO_MANY_JOINS.into());
        }
        if hello.key.trim().len() < 32 {
            return Err("a joining node shows a key of its own, at least 32 characters".into());
        }
        let name = hello.machine.as_deref().map(said).filter(|m| !m.is_empty()).unwrap_or_else(|| "A machine".into());
        let joined = pill_proto::command::NodeJoined {
            digest: shown,
            id: Some(hello.node.clone()),
            name,
            os: hello.os.as_deref().map(said).unwrap_or_default(),
            public_key: crate::keys::digest(&hello.key),
        };
        let id = format!("node-joined:{}", hello.node);
        // A good token, about to be spent: the connection is not cut from here
        // on. Its place given to another already, the token is left as it is.
        if live && place.take().is_some_and(|place| !place.let_in()) {
            return Err(format!("{CHECK_AGAIN} (too many machines at once)"));
        }
        match record.hub(id, pill_proto::Command::HubNodeJoined(joined)).await {
            Ok(_) => {
                // The refresh may fail (what is held is then marked stale);
                // whether the join let it in is the record's to say.
                let _ = crate::mirror(record, &self.keys).await;
                match crate::node_in_record(record, &hello.node, &hello.key).await {
                    Ok(Admit::Yes { .. }) => {
                        if let Some(agent_nodes) = self.agent_nodes.get().and_then(std::sync::Weak::upgrade) {
                            agent_nodes.node_joined();
                        }
                        Ok(())
                    }
                    Ok(other) => Err(other.reason().to_owned()),
                    Err(why) => Err(format!("{CHECK_AGAIN} ({why})")),
                }
            }
            Err(rejected) => Err(format!("the join token was refused: {rejected}")),
        }
    }

    fn refuse(&self, node: Option<NodeId>, reason: &str) {
        self.refusals.fetch_add(1, Ordering::Relaxed);
        let mut kept = self.refused.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if kept.len() >= 50 {
            kept.pop_front();
        }
        kept.push_back(Refusal { at: self.clock.now(), node, reason: reason.to_owned() });
    }

    /// A Codex Security scan `node` says a turn of a thread it runs sealed:
    /// read from the thread's own folder there
    /// ([`sealed_scan_of`]) and published off the loop
    /// ([`crate::codex_security::publish_sealed`]): its artifacts the
    /// thread's Deliverables, and a routine's scan an Inbox Notice. A thread
    /// not of Codex Security, or gone, publishes nothing.
    fn codex_security_scan(&self, node: &NodeId, frame: pill_proto::wire::CodexSecurityScanFrame) {
        let Some(record) = self.record.get().cloned() else { return };
        let node = node.clone();
        tokio::spawn(async move {
            let thread = frame.thread.clone();
            let read = record.read(move |store| store.find::<pill_proto::Thread>(thread.as_str())).await;
            let Ok(Some(row)) = read else { return };
            if !row.harness.as_deref().is_some_and(crate::codex_security::is_codex_security) {
                eprintln!("pill-hub: a sealed scan was said of thread {} that is not Codex Security's: passed over", frame.thread);
                return;
            }
            let scan = match sealed_scan_of(&frame, row.folder.as_deref(), row.turn_routine.is_some()) {
                Ok(scan) => scan,
                Err(why) => {
                    eprintln!("pill-hub: a sealed scan of thread {} was not published: {why}", frame.thread);
                    return;
                }
            };
            if let Err(why) = crate::codex_security::publish_sealed(&record, &scan, &frame.thread, &node, row.place.as_ref()).await {
                eprintln!("pill-hub: {why}");
            }
        });
    }

    /// An OS permission a node says it lacks, or that it has again, goes to
    /// the one task that asks the owner of them, in the order it was said
    /// ([`crate::os_permission_asks::start`]).
    fn permission_blocked(&self, node: &NodeId, alert: pill_proto::wire::OsPermissionAlert) {
        let Some(record) = self.record.get() else { return };
        let line = self.os_permission_line.get_or_init(|| crate::os_permission_asks::start(record.clone()));
        let _ = line.send((node.clone(), alert));
    }

    /// `node`, let in at the door, said hello on connection `conn`: from now
    /// on nothing an older connection of its says of the machine is kept,
    /// though this one is not welcomed yet, or never is.
    fn note_hello(&self, node: &NodeId, conn: u64) {
        let _noting = self.noting.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut hellos = self.hellos.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let newest = hellos.entry(node.clone()).or_default();
        *newest = (*newest).max(conn);
    }

    /// Whether what `node` says of its machine on `conn` is its word still:
    /// it has said hello on no newer connection ([`Inner::note_hello`]).
    /// Asked under [`Inner::noting`], held until what it said is on its way
    /// to the record, so a newer one's word always goes after it.
    fn says_still(&self, node: &NodeId, conn: Option<u64>) -> bool {
        let hellos = self.hellos.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        conn.is_none_or(|conn| hellos.get(node).is_none_or(|newest| conn >= *newest))
    }

    /// What a node said of its machine in its hello on `conn` goes on its
    /// row, in the order it said it: nothing of a connection older than its
    /// newest ([`Inner::says_still`]). One that says nothing of it is kept
    /// only where the row still holds a threads' folder or a home, which it
    /// takes back ([`folders_kept`]): asked in its turn, once all said
    /// before it is on the row.
    fn machine_reported(&self, conn: Option<u64>, said: pill_proto::command::NodeReported) {
        let Some(record) = self.record.get() else { return };
        let _noting = self.noting.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if !self.says_still(&said.node, conn) {
            return;
        }
        let line = self.machine_line.get_or_init(|| {
            let (tx, mut rx) = mpsc::unbounded_channel::<pill_proto::command::NodeReported>();
            let record = record.clone();
            tokio::spawn(async move {
                let mut n: u64 = 0;
                while let Some(said) = rx.recv().await {
                    if says_nothing(&said) && !folders_kept(&record, &said.node).await {
                        continue;
                    }
                    n += 1;
                    // Each hello is its own command: a machine that goes from
                    // A to B and back to A is kept as A again, never answered
                    // with what the first A was (the record keeps a command
                    // id's first result).
                    let id = report_id("node-reported", &said.node, n, crate::files::process_nonce());
                    if let Err(err) = record.hub(id, pill_proto::Command::HubNodeReported(said)).await {
                        eprintln!("pill-hub: what a node said of its machine was not kept: {err}");
                    }
                }
            });
            tx
        });
        let _ = line.send(said);
    }

    /// What a node said of its Isolated VM on `conn` goes on its row, in the
    /// order it said it: nothing of a connection older than its newest
    /// ([`Inner::says_still`]).
    fn vm_reported(&self, node: &NodeId, conn: Option<u64>, report: pill_proto::vm::VmReport) {
        let Some(record) = self.record.get() else { return };
        let _noting = self.noting.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if !self.says_still(node, conn) {
            return;
        }
        // One line, read by one task: a later report never lands before an
        // earlier one.
        let line = self.vm_line.get_or_init(|| {
            let (tx, mut rx) = mpsc::unbounded_channel::<pill_proto::command::NodeVmReported>();
            let record = record.clone();
            tokio::spawn(async move {
                let mut n: u64 = 0;
                while let Some(said) = rx.recv().await {
                    n += 1;
                    let id = report_id("node-vm", &said.node, n, crate::files::process_nonce());
                    if let Err(err) = record.hub(id, pill_proto::Command::HubNodeVmReported(said)).await {
                        eprintln!("pill-hub: what a node said of its Isolated VM was not kept: {err}");
                    }
                }
            });
            tx
        });
        let _ = line.send(pill_proto::command::NodeVmReported { node: node.clone(), report });
    }

    /// The models a harness signed in on a paired node's own machine lists
    /// (Muse Code, Codex or Claude Code) go into the record
    /// (`hub.harness_models_discovered`) as every node's lists together
    /// ([`HarnessLists`]): each node's latest list kept, in place of the one
    /// before, and the record told the union of all of them, one harness at
    /// a time by one writer. Only a harness that lists its models from a
    /// node's machine ([`pill_proto::api::discovers_models_on_nodes`]) does
    /// so; never from a node a sandbox provider started
    /// (its link's frames are dropped before they come here); and an empty
    /// list is never kept: the harness may only have failed to answer. A
    /// list the record refuses is said and let be; the node's connection
    /// stays.
    fn harness_models_listed(&self, node: &NodeId, frame: pill_proto::wire::HarnessModelsFrame) {
        let harness = pill_proto::api::harness_id(&frame.harness);
        if !pill_proto::api::discovers_models_on_nodes(&harness) || frame.models.is_empty() {
            return;
        }
        let in_sandbox = self.now.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).is_some_and(|now| now.sandbox.is_some());
        // Nor an Agent-Managed server's: what its agent's harness lists is
        // never the workspace's. Only a node known to be a machine: one
        // nothing is noted of (its welcome turned away) lists none either.
        if in_sandbox || !self.files.is_marked_machine(node) {
            return;
        }
        if self.harness_models_written() {
            self.harness_models.put(node, &harness, frame.models, self.clock.now());
        }
    }

    /// Starts the one writer of [`HarnessLists`], unless it runs. False with
    /// no record yet to tell.
    fn harness_models_written(&self) -> bool {
        let Some(record) = self.record.get() else { return false };
        self.harness_models_writer.get_or_init(|| {
            let (record, clock, lists) = (record.clone(), self.clock.clone(), self.harness_models.clone());
            ListsWriter(tokio::spawn(async move { lists.write(&record, clock.as_ref()).await }).abort_handle())
        });
        true
    }

    /// [`Nodes::sweep_harness_models`].
    fn sweep_harness_models(&self) {
        if self.harness_models_written() {
            self.harness_models.sweep(self.clock.now());
        }
    }

    /// Only `machines`' lists count: those of a node that is none of them,
    /// taken up from the file as the hub started, are let go of.
    fn keep_harness_models_of(&self, machines: &std::collections::HashSet<NodeId>) {
        if self.harness_models_written() {
            self.harness_models.keep_only(machines);
        }
    }

    /// `node` lost its access: what its harnesses listed counts no more.
    fn forget_harness_models(&self, node: &NodeId) {
        if self.harness_models_written() {
            self.harness_models.forget(node);
        }
    }

    /// What a node said of its computer use on `conn` goes on its row, in
    /// the order it said it: nothing of a connection older than its newest
    /// ([`Inner::says_still`]).
    fn cua_reported(&self, node: &NodeId, conn: Option<u64>, report: pill_proto::cua::ComputerUseStatus) {
        // Its desktop's threads, for what it is told is watched.
        let threads: Vec<ThreadId> = report.lease.holder.iter().chain(&report.lease.queued).cloned().collect();
        let had = {
            let _noting = self.noting.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if !self.says_still(node, conn) {
                return;
            }
            self.remote_cua_reported(node, &report);
            self.keep_cua_report(node, report);
            self.cua_threads.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), threads.clone())
        };
        // Those that hold or wait for it no more, and for no other machine's,
        // drive no desktop: no picture of one is held back for them.
        if let Some(lines) = self.lines.get() {
            for thread in had.iter().flatten().filter(|thread| !self.cua_listed(None, thread)) {
                lines.cua_ended(thread);
            }
        }
        // A new holder (a thread of another place's, too) is shown the
        // desktop at once, not at the next tick.
        if had.as_ref() != Some(&threads) {
            self.tell_watched();
        }
    }

    /// Whether a machine (`node`, or any) last said `thread` holds or waits
    /// for its desktop.
    fn cua_listed(&self, node: Option<&NodeId>, thread: &ThreadId) -> bool {
        let said = self.cua_threads.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        said.iter().any(|(of, threads)| node.is_none_or(|node| of == node) && threads.contains(thread))
    }

    /// Sends a node's report of its computer use on its way to the record.
    fn keep_cua_report(&self, node: &NodeId, report: pill_proto::cua::ComputerUseStatus) {
        let Some(record) = self.record.get() else { return };
        let line = self.cua_line.get_or_init(|| {
            let (tx, mut rx) = mpsc::unbounded_channel::<pill_proto::command::NodeCuaReported>();
            let record = record.clone();
            tokio::spawn(async move {
                let mut n: u64 = 0;
                while let Some(said) = rx.recv().await {
                    n += 1;
                    let id = report_id("node-cua", &said.node, n, crate::files::process_nonce());
                    if let Err(err) = record.hub(id, pill_proto::Command::HubNodeCuaReported(said)).await {
                        eprintln!("pill-hub: what a node said of its computer use was not kept: {err}");
                    }
                }
            });
            tx
        });
        let _ = line.send(pill_proto::command::NodeCuaReported { node: node.clone(), report });
    }

    /// What a machine said its folder holds goes on its row, in the order
    /// it said it.
    fn storage_reported(&self, node: &NodeId, report: pill_proto::storage::NodeStorageReport) {
        let Some(record) = self.record.get() else { return };
        let line = self.storage_line.get_or_init(|| {
            let (tx, mut rx) = mpsc::unbounded_channel::<pill_proto::command::NodeStorageReported>();
            let record = record.clone();
            tokio::spawn(async move {
                let mut n: u64 = 0;
                while let Some(said) = rx.recv().await {
                    n += 1;
                    let id = report_id("node-storage", &said.node, n, crate::files::process_nonce());
                    if let Err(err) = record.hub(id, pill_proto::Command::HubNodeStorageReported(said)).await {
                        eprintln!("pill-hub: what a node said of its folder was not kept: {err}");
                    }
                }
            });
            tx
        });
        let _ = line.send(pill_proto::command::NodeStorageReported { node: node.clone(), report });
    }

    /// How a Mac said its Spotlight exclusions stand on `conn` goes on its
    /// row, in the order it said it: nothing of a connection older than its
    /// newest ([`Inner::says_still`]).
    fn spotlight_reported(&self, node: &NodeId, conn: Option<u64>, report: pill_proto::spotlight::NodeSpotlightReport) {
        let Some(record) = self.record.get() else { return };
        let _noting = self.noting.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if !self.says_still(node, conn) {
            return;
        }
        let line = self.spotlight_line.get_or_init(|| {
            let (tx, mut rx) = mpsc::unbounded_channel::<pill_proto::command::NodeSpotlightReported>();
            let record = record.clone();
            tokio::spawn(async move {
                let mut n: u64 = 0;
                while let Some(said) = rx.recv().await {
                    n += 1;
                    let id = report_id("node-spotlight", &said.node, n, crate::files::process_nonce());
                    if let Err(err) = record.hub(id, pill_proto::Command::HubNodeSpotlightReported(said)).await {
                        eprintln!("pill-hub: what a Mac said of its Spotlight exclusions was not kept: {err}");
                    }
                }
            });
            tx
        });
        let _ = line.send(pill_proto::command::NodeSpotlightReported { node: node.clone(), report });
    }

    /// Whether the node's present connection speaks of its storage.
    fn speaks_storage(&self, node: &NodeId) -> bool {
        self.now.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).is_some_and(|now| now.features.iter().any(|f| f == pill_proto::storage::NODE_STORAGE_GC_FEATURE))
    }

    /// Tells each computer-use node which of its desktop's threads a screen
    /// has open now, when that is not what it was last told.
    fn tell_watched(&self) {
        let Some(lines) = self.lines.get() else { return };
        let threads: Vec<(NodeId, Vec<ThreadId>)> = self.cua_threads.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter().map(|(node, threads)| (node.clone(), threads.clone())).collect();
        for (node, threads) in threads {
            if !self.speaks_cua(&node) {
                continue;
            }
            let watched = watched_of(&threads, |thread| lines.watching(thread));
            // Held from here until it is noted: a newer connection put
            // meanwhile forgets what the one before it was told
            // ([`Inner::note_and_put`]) only after that is noted, never
            // between the two. Only the outbox's own lock is taken under it.
            let mut sent = self.cua_watch_sent.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if sent.get(&node) == Some(&watched) {
                continue;
            }
            // Kept as told only once it went: a tick while the node's line
            // is being set up again (after its hello, before its outbox) is
            // tried again on the next one.
            if self.outbox.send(&node, &HubFrame::CuaWatch(pill_proto::wire::CuaWatch { threads: watched.clone() })) {
                sent.insert(node, watched);
            }
        }
    }

    /// Whether the node's present connection speaks computer use.
    fn speaks_cua(&self, node: &NodeId) -> bool {
        self.now.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).is_some_and(|now| now.features.iter().any(|f| f == pill_proto::cua::CUA_FEATURE))
    }

    /// Where each thread a node's usage names is, as the record has it:
    /// only the node's own threads, or all of them for a sandbox's link
    /// (`of_link`), whose usage names none but those it ran though no row
    /// says so. A thread of another node's, or one the record cannot place,
    /// is left out, and its events count as the rest.
    async fn usage_places(&self, node: &NodeId, frame: &pill_proto::wire::UsageFrame, of_link: bool) -> HashMap<String, crate::usage::Placed> {
        let threads: std::collections::BTreeSet<String> = frame.events.iter().filter_map(|event| event.thread.clone()).collect();
        let Some(record) = self.record.get().filter(|_| !threads.is_empty()) else { return HashMap::new() };
        let node = node.clone();
        let read = record
            .read(move |store| {
                let mut places = HashMap::new();
                for thread in threads {
                    let Some(row) = store.find::<pill_proto::Thread>(&thread)? else { continue };
                    if row.node.as_ref() != Some(&node) && !of_link {
                        continue;
                    }
                    let reaching = crate::reach::reaching(store, &row)?;
                    let role = row.role.as_ref().map(|role| role.to_string()).unwrap_or_default();
                    let project = crate::usage::ingest::placed_key(row.project.as_ref(), &reaching);
                    places.insert(thread, crate::usage::Placed { role, project });
                }
                Ok(places)
            })
            .await;
        read.unwrap_or_else(|err| {
            eprintln!("pill-hub: the threads a node's usage names could not be read: {err}");
            HashMap::new()
        })
    }

    fn with_now(&self, node: &NodeId, change: impl FnOnce(&mut NodeNow)) {
        // A cloud sandbox's link is never a node: nothing of it is kept
        // among the nodes, so none of it shows as a machine.
        if self.outbox.is_sandbox_link(node) {
            return;
        }
        change(self.now.lock().unwrap_or_else(std::sync::PoisonError::into_inner).entry(node.clone()).or_default());
    }

    /// How long a line may be silent before it is pinged, then before it is
    /// cut, and how long a write to it may wait ([`Nodes::set_link_timeouts`]).
    /// How often a reader held up on a frame pings its node ([`STALLED_PING`]).
    fn stalled_ping(&self) -> Duration {
        Duration::from_millis(self.stalled_ping_ms.load(Ordering::Acquire).max(1))
    }

    /// How a line's silent watch keeps a slow frame alive: a keep-alive at
    /// most every [`STALLED_PING`] (never past the silence itself), for at
    /// most [`MAX_WRITE_MULTIPLIER`] write timeouts, the longest one frame
    /// may take ([`SilentWatch`]).
    fn silent_watch(&self, silent_ping: Duration, silent_grace: Duration, write_timeout: Duration, progress: StreamProgress) -> SilentWatch {
        SilentWatch::new(silent_ping, silent_grace, self.stalled_ping().min(silent_ping), write_timeout.saturating_mul(MAX_WRITE_MULTIPLIER), progress)
    }

    fn link_timeouts(&self) -> (Duration, Duration, Duration) {
        let ms = |of: &AtomicU64| Duration::from_millis(of.load(Ordering::Acquire).max(1));
        (ms(&self.silent_ping_ms), ms(&self.silent_grace_ms), ms(&self.write_timeout_ms))
    }

    /// Serves one node's connection. `from` names where it came from (the
    /// remote address, or `local`), for the limit on join attempts.
    async fn serve(self: Arc<Self>, stream: Box<dyn Line>, from: String) {
        self.serve_held(stream, from, None).await
    }

    /// As [`Inner::serve`], `place` its place among the connections of no
    /// node known yet ([`crate::knocks`]), let go of once it is let in.
    async fn serve_held(self: Arc<Self>, stream: Box<dyn Line>, from: String, mut place: Option<crate::knocks::Place>) {
        // Numbered before its WebSocket opens, and so before it can say
        // hello. A node has one connection at a time and may give this one
        // up at any point after that, its welcome not come in time or never
        // waited for: the one it dials next always has a higher number,
        // however long this one is held up here
        // ([`crate::outbox::Put::Superseded`]).
        let conn = self.next_conn.fetch_add(1, Ordering::AcqRel);
        // Counted below the WebSocket (TCP, or the local socket): how its
        // writes are timed, and how a large frame arriving slowly is told
        // from silence.
        let (stream, progress) = Tracked::new(stream);
        // Read no further than a handshake and a hello until it is let in:
        // nobody unknown has the hub hold a node's frame's worth of bytes.
        let gate = Arc::new(pill_sync::gate::Gate::new(HELLO_MOST + HANDSHAKE_MOST));
        let stream: Box<dyn Line> = Box::new(pill_sync::gate::Metered::new(stream, gate.clone()));
        let socket = match tokio::time::timeout(self.hello, tokio_tungstenite::accept_hdr_async(stream, no_page)).await {
            Ok(Ok(socket)) => socket,
            _ => {
                self.refuse(None, "it did not open a WebSocket");
                return;
            }
        };
        let (mut sink, mut source) = socket.split();

        // The first frame says who the node is. Nothing is read past it
        // until it is known to be a paired node's.
        let first = tokio::time::timeout(self.hello, async {
            loop {
                match source.next().await {
                    Some(Ok(Message::Text(text))) => return Some(text),
                    Some(Ok(Message::Ping(_))) | Some(Ok(Message::Pong(_))) => continue,
                    _ => return None,
                }
            }
        })
        .await;
        if gate.spent() {
            let why = format!("its hello is over {} KiB", HELLO_MOST >> 10);
            self.refuse(None, &why);
            close(&mut sink, &why).await;
            return;
        }
        let read_at = Instant::now();
        let live: Option<Vec<ThreadId>>;
        let hello: Hello = match first {
            Ok(Some(text)) => match serde_json::from_str::<NodeFrame>(&text) {
                Ok(NodeFrame::Hello(hello)) => {
                    live = live_of(&text);
                    hello
                }
                _ => {
                    self.refuse(None, "its first frame was not a hello");
                    close(&mut sink, "the first frame must be a hello").await;
                    return;
                }
            },
            _ => {
                self.refuse(None, "it said no hello in time");
                close(&mut sink, "no hello in time").await;
                return;
            }
        };
        let node = hello.node.clone();
        if self.moved.load(Ordering::Acquire) {
            close(&mut sink, HUB_MOVED).await;
            return;
        }
        if self.draining.load(Ordering::Acquire) {
            close(&mut sink, self.drain_reason()).await;
            return;
        }
        // The highest version of the frames both speak; a node from before
        // ranges speaks only the one it names.
        let wire = match negotiate(Range::new(WIRE_MIN_VERSION, WIRE_VERSION), Range::of_peer(hello.wire, hello.min_version, hello.max_version)) {
            Ok(wire) => wire,
            Err(why) => {
                let why = format!("no version of the frames in common: {why}");
                self.refuse(Some(node), &why);
                close(&mut sink, &why).await;
                return;
            }
        };
        let features = intersect_features(&known_features(), &hello.features);
        match door(self.record.get(), &self.keys, &hello).await {
            Door::In => {}
            // A machine not paired yet that shows a join token: paired if
            // the record finds the token lets it in.
            Door::Join => {
                if let Err(why) = self.join(&hello, &from, &mut place).await {
                    self.refuse(Some(node), &why);
                    close(&mut sink, &why).await;
                    return;
                }
            }
            Door::Refused(why) => {
                self.refuse(Some(node), why);
                close(&mut sink, why).await;
                return;
            }
            Door::Again(why) => {
                self.refuse(Some(node), &format!("{CHECK_AGAIN} ({why})"));
                close(&mut sink, CHECK_AGAIN).await;
                return;
            }
        }
        // Known: it takes no place among those that are not, and its frames
        // are as large as a node's may be from now on. Its place given to
        // another meanwhile, it is on its way out: it dials again.
        if place.is_some_and(|place| !place.let_in()) {
            return;
        }
        gate.open();
        // Held up here while the node dials again, all that follows of its
        // hello is an older connection's word.
        #[cfg(test)]
        self.outbox.paused(BEFORE_REPORTS).await;
        self.note_hello(&node, conn);
        // What it says of its machine goes on its row: its system, its
        // memory and CPUs (what its Isolated VM's caps are held to), the
        // provider whose sandbox it runs in, where it keeps its threads'
        // own folders, and its home folder.
        // One that says nothing of it goes too, in its turn: it may take
        // back where they are.
        let said = pill_proto::command::NodeReported {
            node: node.clone(),
            os: hello.os.as_deref().map(said).unwrap_or_default(),
            sandbox: hello.sandbox.as_deref().and_then(|p| pill_proto::SandboxProviderId::parse(p.trim()).ok()),
            capacity: hello.capacity.filter(|c| c.total_ram_mb > 0 && c.total_cpus > 0),
            threads_dir: hello.threads_dir.as_deref().and_then(pill_proto::threads_dir_ok),
            home: hello.home.as_deref().and_then(pill_proto::home_ok),
        };
        self.machine_reported(Some(conn), said);
        // What it says of its Isolated VM.
        // A node that does not speak of one (from before Isolated VMs, or
        // put back to such a version) has none: what an earlier version
        // said is not kept as if it still held.
        // With all else it reads and does, kept with its line
        // ([`crate::outbox::Line::speaking`]): what a frame sent on it may
        // hold is read there from the moment it is routable.
        let speaks = Speaks::of(&features);
        let microvm = speaks.microvm;
        match (hello.microvm.clone(), microvm) {
            (Some(report), true) => self.vm_reported(&node, Some(conn), report),
            (_, false) => self.vm_reported(&node, Some(conn), pill_proto::vm::VmReport::unavailable(pill_proto::VmDriverKind::None, TOO_OLD_FOR_VM)),
            (None, true) => {}
        }
        // What it says of its computer use. One that does not speak of it
        // has none: what an earlier version said is not kept as if it
        // still held.
        let computer_use = speaks.computer_use;
        match (hello.computer_use.clone(), computer_use) {
            (Some(report), true) => self.cua_reported(&node, Some(conn), report),
            (_, false) => self.cua_reported(&node, Some(conn), pill_proto::cua::ComputerUseStatus { available: false, last_error: Some(TOO_OLD_FOR_CUA.into()), ..Default::default() }),
            (None, true) => {}
        }

        // A Mac whose Pill is from before Spotlight exclusions cannot say so
        // itself: its page says to update it, whatever a newer version said
        // before it.
        if hello.sandbox.is_none() && hello.os.as_deref().is_some_and(pill_proto::is_mac_os) && !features.iter().any(|f| f == pill_proto::spotlight::NODE_SPOTLIGHT_EXCLUSIONS_FEATURE) {
            self.spotlight_reported(&node, Some(conn), pill_proto::spotlight::NodeSpotlightReport::needs_update());
        }

        // Welcomed: the last piece the hub holds for each of its threads.
        let have: Vec<Ack> = self.transcripts.have(&node);
        let threads = have.len() as u64;
        // What it holds of each folder of past sessions, and which sessions to
        // try again. A node that sends entries now is asked again for those
        // it sent alone before.
        let (sources, retry) = {
            let (past, on, sends_bodies) = (self.past.clone(), node.clone(), hello.sends_bodies);
            tokio::task::spawn_blocking(move || {
                if sends_bodies {
                    if let Err(err) = past.sends_bodies(&on) {
                        eprintln!("pill-hub: the sessions a node sent alone could not be asked for again: {err}");
                    }
                }
                (past.versions(&on), if sends_bodies { past.retries(&on) } else { Vec::new() })
            })
            .await
            .unwrap_or_default()
        };
        // The last batch of imported usage held of this node's.
        let (usage, usage_epoch) = match self.usage.get() {
            Some(store) => {
                let (store, on) = (store.clone(), node.to_string());
                tokio::task::spawn_blocking(move || store.import_held(&on)).await.unwrap_or_default()
            }
            None => (0, String::new()),
        };
        #[cfg(test)]
        self.outbox.paused(BEFORE_WELCOME).await;
        let features_now = features.clone();
        // It takes lists of tools by hash.
        let catalogs = features.iter().any(|f| f == TOOL_CATALOG_FEATURE);
        let Ok(welcome) = serde_json::to_string(&HubFrame::Welcome(Welcome { wire, features, have, sources, retry, usage, usage_epoch, restored: self.transcripts.recent_restore() })) else {
            return;
        };
        let bytes = welcome.len() as u64;
        let (silent_ping, silent_grace, write_timeout) = self.link_timeouts();
        // A line that takes none of the welcome for long is given up.
        match until_stalled(sink.send(Message::Text(welcome)), &progress, write_timeout, write_cap(write_timeout)).await {
            Ok(Ok(())) => {}
            Ok(Err(_)) => return,
            Err(_) => {
                close(&mut sink, "the welcome could not be written in time").await;
                return;
            }
        }
        let welcome_us = read_at.elapsed().as_micros() as u64;
        // A sandbox's link is never a node: nothing of it is kept here
        // ([`Inner::with_now`]).
        let noted = !self.outbox.is_sandbox_link(&node);
        // Its row, for whether it is an Agent-Managed server: never a
        // machine of the workspace's for files, model lists or the machines
        // others drive. Read before its line is put, so it is noted with it
        // ([`Inner::note_and_put`]): never routable while nothing says whose
        // it is. What its hello says of itself is no word on it.
        // Fails closed: a row that cannot be read keeps the mark it had,
        // and a node with none yet is taken as Agent-Managed (of no
        // project) until its next welcome reads it ([`welcome_mark`]).
        let row = match self.record.get() {
            Some(record) if noted => {
                let id = node.clone();
                let read = record.read_fast(move |store| store.find::<pill_proto::Node>(id.as_str())).await.map_err(|err| err.to_string());
                if let Err(err) = &read {
                    eprintln!("pill-hub: node {node}'s row could not be read at its welcome; it stays what it was known to be, and with nothing known it is kept apart as Agent-Managed until it is: {err}");
                }
                Some(read)
            }
            _ => None,
        };
        // Whether it is a machine a device may run on ([`Inner::seen`]), as
        // its row says and never by its own word alone: a sandbox that left
        // that out of its hello is none. `None` where the row was not read.
        let machine = match &row {
            Some(Ok(row)) => Some(row.as_ref().is_some_and(pill_proto::Node::is_machine) && hello.sandbox.is_none()),
            _ => hello.sandbox.is_some().then_some(false),
        };
        // Bounded: a node that stops reading is cut off, not let grow the
        // hub without end.
        let (line, rx) = self.outbox.line();
        let line = line.speaking(speaks);
        let _open = Open::new(&self);
        // Where the hello stands among the jobs sent, before this
        // connection can be sent one: a job sent on it is not one the
        // hello could name, and is never failed for it.
        let jobs_mark = self.files.jobs().map(|jobs| jobs.hello_mark());
        // The jobs lanes of its connections before this one, which may
        // still be taking what they were given (a job's end said just
        // before the last one went): its jobs are put right only after
        // them ([`crate::jobs::Jobs::reconnected_after`]).
        let jobs_before = self.files.jobs().map(|jobs| jobs.lanes_open(&node)).unwrap_or_default();
        // Writing has a task of its own, so that the hub goes on reading a
        // node's frames while its own to that node wait for room. It starts
        // before the line is put where frames for the node go: whatever is
        // sent from then on (the settings, harnesses and every `NodeUp`
        // burst below, a fleet's orders meanwhile) is drained as it comes,
        // never left to fill the queue and cut the node
        // ([`crate::outbox::TOO_FAR_BEHIND`]) before anything reads it.
        // The lists of tools this connection has sent: none yet, but for
        // those the node said it holds.
        let sent = Catalogs::held(&hello, catalogs);
        let pings = Pings::default();
        let mut writer = tokio::spawn(write_out_within(node.clone(), sink, rx, line.acks.clone(), catalogs, sent.clone(), pings.clone(), progress.clone(), write_timeout));
        // What its hello said it can do, and whose its row says it is, are
        // noted in the same step, before its line is routable: a read gated
        // on them (`takes_*`) asked the moment the node shows connected is
        // never refused as if it ran an older pill.dev, nor let through to a
        // server of another project's.
        #[cfg(test)]
        self.outbox.paused(BEFORE_PUT).await;
        let put = self.note_and_put(&node, conn, line.clone(), noted.then(|| Noted { os: Some(hello.os.as_deref().unwrap_or_default()), features: &features_now, sandbox: hello.sandbox.is_some(), row }));
        // The node dialled again since this connection's welcome: told so by
        // the writer already running, with nothing noted, shown, asked or
        // said of it. What the newer one did, and its end, are its own.
        if !put.installed() {
            drop(line);
            if tokio::time::timeout(Duration::from_secs(5), &mut writer).await.is_err() {
                writer.abort();
            }
            return;
        }
        // A move or a drain that began since the hello did not see this
        // connection. A drain lets it on, to be told and read until it
        // closes; a move ends it here.
        let mut turned_away = None;
        if self.moved.load(Ordering::Acquire) {
            line.close(HUB_MOVED);
            turned_away = Some(HUB_MOVED);
        } else if self.draining.load(Ordering::Acquire) {
            line.close(self.drain_reason());
        }
        // A revoke the record took after `door` read the node's row found no
        // line of this one's to cut (`Outbox::drop_node`): looked at again
        // now that it is there, so a revoke either sees this line or is
        // seen here.
        #[cfg(test)]
        {
            let pause = self.before_still_in.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            if let Some((reached, go)) = pause {
                reached.notify_one();
                go.notified().await;
            }
        }
        if turned_away.is_none() {
            if let Some(record) = self.record.get() {
                if let Some(why) = still_in(record, &node, &hello.key).await {
                    self.refuse(Some(node.clone()), why);
                    line.close(why);
                    turned_away = Some(why);
                }
            }
        }
        // Turned away: told why by the writer already running, and never
        // shown connected, sent settings, or said to be up. The connection
        // before it may have ended without a word, finding this one's line
        // in its place: the node is said to be away here if it still shows
        // connected, whether this line was taken here or dropped before
        // ([`Outbox::drop_node`], a full queue). One away already, or on a
        // newer line, is not said to go ([`Inner::went_away`]).
        if turned_away.is_some() {
            drop(line);
            self.let_go_turned_away(&node, conn, noted);
            if !self.closing() {
                self.went_away(&node);
            }
            self.asks.connection_ended(&node, conn);
            // Reads of files bound to it alone (a job's pull's pieces).
            self.files.connection_ended(&node, conn);
            if tokio::time::timeout(Duration::from_secs(5), &mut writer).await.is_err() {
                writer.abort();
            }
            return;
        }
        if noted {
            self.let_in(&node, conn);
        }
        // What its threads held when it went waits on its word from this
        // connection: set now, before any frame of it is read, so its word
        // read before the runner hears it is back is never waited on again.
        let awaited = self.await_word(&node, conn);
        let at = self.clock.now();
        // Heard from now, and on every message read from it from here on.
        let heard = Arc::new(AtomicI64::new(at));
        // Shown connected only while its line is still the node's, under
        // the lock an end is said under ([`Inner::went_away`]): one that was
        // replaced or ended meanwhile never shows connected a node a newer
        // connection's end has said is away, nor puts its own hello in
        // place of the newer one's: its version among the grants and what
        // it carries among the settings neither. Its own end is heard
        // below. What it said it can do, where it was shown.
        let mut came = None;
        let shown: Option<Vec<String>> = {
            let _noting = self.noting.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let present = self.outbox.connection(&node) == Some(conn);
            present.then(|| {
                // What it was told was taken back while away may never have
                // reached it: a refused turn tells it once more. Forgotten
                // before it shows connected, so a turn sent once it does is
                // never told twice.
                if let Some(grants) = self.grants.get() {
                    grants.node_welcomed(&node, &hello.version);
                }
                // What it is to install by this is read, and sent, below.
                self.settings.carried(&node, hello.carries.clone());
                self.heard.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), heard.clone());
                // What it said, for its terminals: told once `now` is let go
                // (their viewers' lines are pushed to). None for a sandbox's
                // link, whose own welcome tells them.
                let mut terminal_features: Option<Vec<String>> = None;
                let mut restarted = false;
                self.with_now(&node, |now| {
                    restarted = is_another_process(now.boot_id.as_deref(), &hello);
                    now.boot_id = hello.boot_id.clone();
                    now.connected = true;
                    now.since = Some(at);
                    now.away_since = None;
                    now.last_seen = Some(at);
                    // A former connection's heartbeat says nothing of this one's jobs.
                    now.heartbeat_read = None;
                    now.engine = hello.engine.clone();
                    now.version = hello.version.clone();
                    now.binary_version = hello.binary_version().to_owned();
                    now.protocol_version = hello.protocol_version();
                    now.capabilities = hello.capabilities();
                    now.arch = hello.arch.clone();
                    now.sandbox = hello.sandbox.clone();
                    now.update_outcome = hello.update.clone();
                    now.update_report = None;
                    now.carries = hello.carries.clone();
                    now.microvm = microvm;
                    // Its files' and skills' gates were noted with its line
                    // ([`Inner::note_and_put`]).
                    now.features = features_now;
                    // One that no longer looks at itself (put back to a version
                    // from before node diagnostics) has no look: what an earlier
                    // version looked is not kept as if it still held.
                    if !now.features.iter().any(|f| f == pill_proto::wire::NODE_DIAGNOSTICS_FEATURE) {
                        now.diagnostics = None;
                        now.diagnostics_read = None;
                    }
                    // A machine that syncs password managers is back (VS-1 P2-9):
                    // the scheduler looks for a pull it owes at once.
                    if now.sandbox.is_none() && now.features.iter().any(|f| f == pill_proto::vault::VAULT_SYNC_FEATURE) {
                        crate::vault_sync::kick();
                    }
                    terminal_features = Some(now.features.clone());
                    self.files.note_carries(&node, &now.carries);
                    now.welcomes += 1;
                    now.welcome_threads = threads;
                    now.welcome_bytes = bytes;
                    now.welcome_us = welcome_us;
                });
                // Known as a machine from here on. One that is none (a
                // sandbox, a server an agent made) is let go of, should it
                // have been taken for one before it said so; one whose row
                // was not read stays what it was known to be.
                if noted {
                    match machine {
                        Some(true) => came = self.seen.came(&node, at),
                        Some(false) => self.seen.forget(&node),
                        None => came = self.seen.saw(&node, at, true),
                    }
                }
                // What was asked of its process before is never answered now:
                // whoever waits hears so at once.
                if restarted {
                    self.files.node_restarted(&node, conn);
                }
                // And what the line before may have lost is sent again.
                self.files.resend_unanswered(&node, conn);
                // Its terminals' viewers hear it is back, outside the nodes'
                // lock.
                if let Some(features) = &terminal_features {
                    self.files.terminals().node_up(&node, features);
                }
                terminal_features.unwrap_or_default()
            })
        };
        self.write_seen(came);
        #[cfg(test)]
        {
            let pause = self.after_shown.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
            if let Some((reached, go)) = pause {
                reached.notify_one();
                go.notified().await;
            }
        }
        // On this connection alone: one replaced or ended since sends the
        // newer one nothing of its own, which is sent all of it by its own
        // welcome.
        if shown.is_some() {
            self.settings.send_on(&self.outbox, &node, conn);
        }
        // The machines its threads may drive from here, and what it hosts
        // of the hub's MCP servers: never to a node a sandbox provider
        // started. Never for one not shown: its end, finding the node away
        // already, would leave them kept.
        if let Some(said) = &shown {
            self.link_up(&node, conn, said, None, hello.sandbox.is_some()).await;
        }
        // One never shown, or replaced or ended since, starts none of what
        // follows: the newer one's own welcome does, and a node that is away
        // has nothing to be asked.
        let present = || shown.is_some() && self.outbox.connection(&node) == Some(conn);
        // Its connected built-ins checked at the versions this hub pins:
        // never on a machine a sandbox provider started.
        if hello.sandbox.is_none() && !self.outbox.is_sandbox_link(&node) && present() {
            if let Some(reconciler) = self.integration_reconciler.get().and_then(std::sync::Weak::upgrade) {
                reconciler.node_up(&node);
            }
        }
        // Its threads' sessions a retention purge could not reach while it
        // was away: asked of it again now.
        let way = self.staging.get().map(|(way, _)| way.clone()).or_else(|| self.skills.get().map(|(way, _)| way.clone()));
        if let Some(way) = way.and_then(|way| way.upgrade()).filter(|_| present()) {
            crate::retention::on_node_welcomed(&way, &node);
            // And what it holds of a sign-in let go while it was away.
            crate::integrations::oauth_pkce::node_back(&way, &node);
            // And what a profile gone or moved since left there.
            crate::integrations::wipes_node_back(&way, &node);
            // The sign-ins' returns it may catch.
            crate::oauth_capture::node_back(&way, &node).await;
        }
        // A harness the record names that this node has not installed, by
        // what it carries (noted as it was shown): on this connection alone,
        // as its settings.
        if shown.is_some() {
            self.settings.send_orders(&self.outbox, &node, Some(conn));
        }
        // Said up only while its line is still the node's, and so its
        // `NodeDown` still to come: the runner never hears of a node up last
        // that is away, nor of an older connection once a newer one took its
        // place. Replaced or dropped since it was shown (during the awaits
        // above): what they put in place for it goes again, but for what the
        // newer connection said it takes.
        let said_up = shown.is_some() && {
            let _noting = self.noting.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let up = self.outbox.connection(&node) == Some(conn);
            if up {
                let _ = self.runner.send(Msg::NodeUp { node: node.clone(), conn, live, open: self.transcripts.may_be_open_on(&node), speaks, await_word_conn: awaited.then_some(conn) });
            } else {
                self.undo_overtaken_link_up(&node);
            }
            up
        };
        // All that its coming back starts, only once it is said up: what an
        // overtaken connection's hello held is not how the node is now.
        if said_up {
            // Its watchers are said afresh on every welcome: it stopped them
            // when its last connection ended.
            if let Some(actions) = self.page_actions.get().and_then(std::sync::Weak::upgrade) {
                actions.node_up(node.clone());
            }
            if let Some(routines) = self.routines.get() {
                let _ = routines.send(crate::routines::Msg::NodeUp);
            }
            // The jobs it runs, against those the record has: each side is
            // put right.
            if let (Some(jobs), Some(mark)) = (self.files.jobs().cloned(), jobs_mark) {
                let (on, running) = (node.clone(), hello.jobs.clone());
                tokio::spawn(async move { jobs.reconnected_after(jobs_before, LANES_BEFORE_HELLO, &on, running, mark).await });
            }
            // A node first seen since the hub started (just paired, most
            // often) is asked what it has, for first run to confirm: unless,
            // by the time the task runs, it has answered or is on a look
            // already (a client's `found` asked first), checked under the
            // lock a look starts under, so it is never asked twice by this look.
            if self.setup.last(&node).is_none() {
                let (setup, outbox, looked) = (self.setup.clone(), self.outbox.clone(), node.clone());
                tokio::spawn(async move {
                    let _ = setup.look_if_none(&outbox, &looked, Vec::new()).await;
                });
            }
        }

        let lanes = Lanes::start(&self, &node, &sent, conn, false, speaks);
        // Frames read while the one before them was still being taken, and
        // how long the reader has been behind.
        let mut ahead = Ahead::default();
        // Word that the reader was told to stop ([`stop_told`]), for a frame
        // in hand waiting for room in the stores lane ([`Lanes::hand`]).
        let (told_stop, stop) = tokio::sync::watch::channel(false);
        let mut stall = Stall::every(self.stalled_ping());
        let mut written = false;
        // A line that says nothing at all for long is pinged, and cut if it
        // still says nothing: a half-dead TCP connection (the node's side
        // wedged, ours still open) never holds the node as connected. A
        // large frame still arriving, slowly, is not silence: the node is
        // kept alive meanwhile, and counts as heard.
        let mut silent = self.silent_watch(silent_ping, silent_grace, write_timeout, progress);
        let why = 'read: loop {
            tokio::select! {
                // Closed from outside its full queue: it fell too far
                // behind, or a newer connection took its place.
                why = line.cut() => {
                    eprintln!("pill-hub: node {node}'s connection is closed: {why}");
                    writer.abort();
                    written = true;
                    if self.draining.load(Ordering::Acquire) {
                        self.read_rest(&node, &sent, Some(conn), &lanes, &mut source, &mut ahead).await;
                    }
                    break None;
                }
                // The line was closed from this side: a newer connection
                // took its place, it could not be written to, or the hub is
                // draining and the node has been told.
                _ = &mut writer => {
                    written = true;
                    if self.draining.load(Ordering::Acquire) {
                        self.read_rest(&node, &sent, Some(conn), &lanes, &mut source, &mut ahead).await;
                    }
                    break None;
                }
                tick = silent.tick() => match tick {
                    SilentTick::Ping => pings.probe.notify_one(),
                    // A frame arriving slowly: the node is heard (its system
                    // jobs are not taken for stalled), and is told the hub is
                    // there.
                    SilentTick::KeepAlive => {
                        heard.store(self.clock.now(), Ordering::Release);
                        pings.probe.notify_one();
                    }
                    SilentTick::Cut => {
                        let why = format!("silent for {}s: no frame, ping, or pong after a probe ping", (silent_ping + silent_grace).as_secs_f64());
                        eprintln!("pill-hub: cutting silent node {node}: {why}");
                        break 'read Some(why);
                    }
                },
                message = source.next() => {
                    // Anything it says (a frame, a ping, a pong) is word
                    // that it is alive, heartbeat or not: a node busy
                    // sending frames sends no heartbeat between them.
                    if matches!(message, Some(Ok(_))) {
                        heard.store(self.clock.now(), Ordering::Release);
                        silent.heard();
                    }
                    match message {
                        Some(Ok(Message::Text(text))) => {
                            // Taken in the order they came, this frame and
                            // those read while it was being taken; its
                            // pings answered all the while, and the line's
                            // cut and its writer's end heard as above.
                            let drained = {
                                let stopping = async {
                                    tokio::select! {
                                        why = line.cut() => Stop::Cut(why),
                                        _ = &mut writer => Stop::Written,
                                    }
                                };
                                // Heard by a frame in hand waiting for room
                                // in the stores lane, too: it is let go.
                                let stopping = stop_told(stopping, &told_stop);
                                tokio::pin!(stopping);
                                let (inner, node, sent, lanes, stop) = (&*self, &node, &sent, &lanes, &stop);
                                drain_reading(
                                    text,
                                    |text: &str| inner.read_from_node(node, Some(conn), text),
                                    |mut text: String, state_noted: bool| async move {
                                        let taken = inner.take(node, sent, Some(conn), lanes, &text, state_noted, Some(stop)).await;
                                        wipe_vault_text(&mut text);
                                        taken
                                    },
                                    &mut source,
                                    &mut ahead,
                                    &mut stall,
                                    stopping,
                                    || heard.store(self.clock.now(), Ordering::Release),
                                    || {
                                        let _ = line.tx.try_send(Out::Flush);
                                    },
                                    || pings.busy.notify_one(),
                                )
                                .await
                            };
                            match drained {
                                Drained::Taken if ahead.ended => {
                                    if let Some(err) = ahead.error.take() {
                                        eprintln!("pill-hub: node {node}'s connection ended with read error: {err}");
                                    }
                                    break None;
                                }
                                // The time the hub took over what it read
                                // is never the node's silence.
                                Drained::Taken => silent.heard(),
                                Drained::Closed(why) => {
                                    eprintln!("pill-hub: closing node {node}: {why}");
                                    break 'read Some(why);
                                }
                                // As the arms above, once the frame in hand
                                // was taken (or, waiting for room in the
                                // stores lane, let go: that lane takes no
                                // more): what was read ahead of it is taken
                                // only while the hub drains, within its
                                // time, before anything read after it, and
                                // never by a lane that let a frame go.
                                Drained::Stopped(stop) => {
                                    if let Stop::Cut(why) = &stop {
                                        eprintln!("pill-hub: node {node}'s connection is closed: {why}");
                                        writer.abort();
                                    }
                                    written = true;
                                    if self.draining.load(Ordering::Acquire) {
                                        self.read_rest(&node, &sent, Some(conn), &lanes, &mut source, &mut ahead).await;
                                    }
                                    break None;
                                }
                            }
                        }
                        // The answer to a ping is how the node knows the line is alive.
                        Some(Ok(Message::Ping(_))) => {
                            // A full queue is being written already.
                            let _ = line.tx.try_send(Out::Flush);
                        }
                        Some(Err(err)) => {
                            eprintln!("pill-hub: node {node}'s connection ended with read error: {err}");
                            break None;
                        }
                        Some(Ok(Message::Close(_))) | None => break None,
                        Some(Ok(_)) => {}
                    }
                }
            }
        };
        if let Some(why) = why {
            line.close(&why);
        }
        drop(line);
        // Stopped (cut, or its writer ended) or closed while frames read
        // ahead still waited, or left once a draining hub's time to read
        // the rest ran out: the job frames among them still go to the jobs
        // lane, in their order, so a job's end the node said before it went
        // is not lost with them. Never behind the stores lane.
        self.end_lanes(&node, lanes, &mut ahead).await;
        let away = self.let_go_ended(&node, conn);
        // A system job asked on this connection is answered on it or not
        // at all: whoever waits is told the node went away. After the
        // outbox let go of it, so a job asked from now on sees the
        // connection gone (the asker looks again once it waits). So are
        // the reads of files bound to it (a job's pull's pieces, asked
        // again once it is back): one waiting hears so at once. Every
        // other wait on the node survives its reconnect.
        self.asks.connection_ended(&node, conn);
        self.files.connection_ended(&node, conn);
        if away {
            #[cfg(test)]
            self.paused_before_went_away().await;
            self.went_away(&node);
        }
        // What is left to say is said, unless the node no longer listens.
        if !written && tokio::time::timeout(Duration::from_secs(5), &mut writer).await.is_err() {
            writer.abort();
        }
    }

    /// Serves the link to one cloud thread sandbox, which the hub dialled:
    /// the sandbox server says hello, is welcomed with what the hub holds of
    /// its thread, and is then taken as a node's line is, under `link`.
    /// Never a node: no key is asked, no row is written, nothing of it is
    /// kept among the nodes. The gateway tunnel's frames go to `forwarder`,
    /// its answers back out on the link, waiting for room; every request
    /// in flight is stopped when the link drops. `welcomed` hears whether
    /// it was, with the version its hello said. One of an older release
    /// than `release`, the one the hub gives its sandboxes now (its own,
    /// or a newer one its machines took), is never welcomed
    /// ([`SANDBOX_STALE`]), so a sandbox woken or dialled again is upgraded
    /// in one pass, unless
    /// `allow_older`: a link reached again for a turn still open on it,
    /// which is never cut for an upgrade (its link upgrades it at its next
    /// turn). `fresh`: the sandbox was made for a thread that ran
    /// elsewhere, and holds nothing of it yet. `progress`: how the link's
    /// transport moves ([`Tracked`], wrapped by its dial below TLS), how
    /// its writes are timed. Returns why it ended.
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn serve_sandbox(
        self: Arc<Self>,
        link: NodeId,
        thread: ThreadId,
        socket: Socket,
        progress: StreamProgress,
        forwarder: Option<Arc<crate::gateway_tunnel::GatewayTunnelForwarder>>,
        welcomed: tokio::sync::oneshot::Sender<Result<String, String>>,
        fresh: bool,
        allow_older: bool,
        release: &str,
    ) -> String {
        // Numbered as it is dialled, before anything is read of it, as a
        // node's connection is.
        let conn = self.next_conn.fetch_add(1, Ordering::AcqRel);
        // Its line is put only while the link is still the hub's
        // ([`Inner::put_link`]): it is registered before it is dialled, so
        // one that is not by then was let go meanwhile. Unit tests that
        // serve a link they never registered are let through.
        let registered = !cfg!(test) || self.outbox.is_sandbox_link(&link);
        let (mut sink, mut source) = socket.split();
        let first = tokio::time::timeout(self.hello, async {
            loop {
                match source.next().await {
                    Some(Ok(Message::Text(text))) => return Some(text),
                    Some(Ok(Message::Ping(_))) | Some(Ok(Message::Pong(_))) => continue,
                    _ => return None,
                }
            }
        })
        .await;
        let (hello, live) = match first {
            Ok(Some(text)) => match serde_json::from_str::<NodeFrame>(&text) {
                Ok(NodeFrame::Hello(hello)) => (hello, live_of(&text)),
                _ => {
                    close(&mut sink, "the first frame must be a hello").await;
                    return refused(welcomed, "the sandbox's first frame was not a hello".into());
                }
            },
            _ => {
                close(&mut sink, "no hello in time").await;
                return refused(welcomed, SANDBOX_NO_HELLO.into());
            }
        };
        if self.moved.load(Ordering::Acquire) || self.draining.load(Ordering::Acquire) {
            close(&mut sink, if self.moved.load(Ordering::Acquire) { RESTARTING } else { self.drain_reason() }).await;
            return refused(welcomed, "the hub is stopping".into());
        }
        let wire = match negotiate(Range::new(WIRE_MIN_VERSION, WIRE_VERSION), Range::of_peer(hello.wire, hello.min_version, hello.max_version)) {
            Ok(wire) => wire,
            Err(why) => {
                let why = format!("no version of the frames in common: {why}");
                close(&mut sink, &why).await;
                return refused(welcomed, why);
            }
        };
        // A sandbox server of an older release than the sandboxes' never
        // serves a turn: what that release fixed on its side would not run.
        // Refused before its welcome, so its link puts that release's in
        // place; but never under a turn still open on it.
        if !allow_older && crate::sandbox_links::node_release(&hello.version, release) == crate::sandbox_links::NodeRelease::Older {
            let why = sandbox_stale_said(&crate::sandbox_links::shown_version(&hello.version), &crate::sandbox_bin::release_of(release));
            close(&mut sink, &why).await;
            return refused(welcomed, why);
        }
        let mut features = intersect_features(&known_features(), &hello.features);
        // A cloud sandbox never fills a card's field (VC-4): its word that
        // it does is not taken, whatever its hello says.
        // Nor syncs a password manager or fills a login (VS-1), nor fetches
        // a synced item live (VS-1R3).
        const NEVER_IN_A_SANDBOX: [&str; 6] = [
            pill_proto::vault::VAULT_CARD_FILL_FEATURE,
            pill_proto::vault::VAULT_LOGIN_FILL_FEATURE,
            pill_proto::vault::VAULT_LOGIN_ANYWHERE_FEATURE,
            pill_proto::vault::VAULT_FILL_FRAME_HOST_FEATURE,
            pill_proto::vault::VAULT_SYNC_FEATURE,
            pill_proto::vault::VAULT_SYNC_JIT_FEATURE,
        ];
        features.retain(|f| !NEVER_IN_A_SANDBOX.contains(&f.as_str()));
        // What it reads and does, kept with its line as a node's is.
        let speaks = Speaks::of(&features).in_sandbox();
        // It takes lists of tools by hash.
        let catalogs = features.iter().any(|f| f == TOOL_CATALOG_FEATURE);
        // What the hub holds of its thread (and of any other the link runs),
        // so it sends only what the hub lacks. Its thread is named at 0 too
        // where the sandbox may have run it (never `fresh`, or the hub was
        // put back lately): one that acknowledged pieces the hub lost sends
        // them again from the first, else it would number on past them and
        // every later piece be a gap. For one that never ran it, 0 says
        // nothing. A dropped thread has no view, so is never named.
        let mut have: Vec<Ack> = self.transcripts.have(&link);
        if let Some(view) = self.transcripts.view(&thread).filter(|v| v.last_seq > 0 || !fresh || self.transcripts.reclaims()) {
            if !have.iter().any(|a| a.thread == thread) {
                have.push(Ack { thread: thread.clone(), seq: view.last_seq });
            }
        }
        // A fresh sandbox goes on with a thread that already said something
        // from the hub's base, only on a node that honours it: an older one
        // numbers from 1 again, and its pieces would land on ones the hub
        // has. One that ran the thread before holds it in its own store and
        // numbers on from there, whatever its age.
        let goes_on = have.iter().any(|a| a.thread == thread && a.seq > 0);
        if fresh && goes_on && !features.iter().any(|f| f == THREAD_BASES_FEATURE) {
            let why = format!("{SANDBOX_TOO_OLD} (it lacks `{THREAD_BASES_FEATURE}`): update the sandbox's image");
            close(&mut sink, &why).await;
            return refused(welcomed, why);
        }
        let (usage, usage_epoch) = match self.usage.get() {
            Some(store) => {
                let (store, on) = (store.clone(), link.to_string());
                tokio::task::spawn_blocking(move || store.import_held(&on)).await.unwrap_or_default()
            }
            None => (0, String::new()),
        };
        #[cfg(test)]
        self.outbox.paused(BEFORE_WELCOME).await;
        // Kept for [`Nodes::says`] and [`Nodes::says_now`] once the link is
        // in, and for its link-up below.
        let link_features = features.clone();
        let Ok(text) = serde_json::to_string(&HubFrame::Welcome(Welcome { wire, features, have, sources: Vec::new(), retry: Vec::new(), usage, usage_epoch, restored: self.transcripts.recent_restore() })) else {
            return refused(welcomed, "the welcome could not be written".into());
        };
        let (silent_ping, silent_grace, write_timeout) = self.link_timeouts();
        match until_stalled(sink.send(Message::Text(text)), &progress, write_timeout, write_cap(write_timeout)).await {
            Ok(Ok(())) => {}
            Ok(Err(_)) => return refused(welcomed, SANDBOX_LINK_BROKE_BEFORE_WELCOME.into()),
            Err(_) => {
                close(&mut sink, "the welcome could not be written in time").await;
                return refused(welcomed, format!("{SANDBOX_TOOK_NO_WELCOME} {} ms", write_timeout.as_millis()));
            }
        }
        self.warm_skills(&thread, &link_features);
        let (line, rx) = self.outbox.line();
        let line = line.speaking(speaks);
        let _open = Open::new(&self);
        // The lists of tools this link has sent: none yet, but for those
        // the sandbox said it holds.
        let sent = Catalogs::held(&hello, catalogs);
        // The hub pings a silent link ([`SilentWatch`]), and one whose
        // reader is held up on a frame ([`Stall`]), as a node's line.
        let pings = Pings::default();
        // Its writer runs before the line is put where frames for it go, as
        // a node's does: the settings and `NodeUp` burst below are drained
        // as they come, never left to fill its queue unread.
        let mut writer = tokio::spawn(write_out_within(link.clone(), sink, rx, line.acks.clone(), catalogs, sent.clone(), pings.clone(), progress.clone(), write_timeout));
        #[cfg(test)]
        self.outbox.paused(BEFORE_PUT).await;
        // What it says is noted with its line, for [`Nodes::says`] and
        // [`Nodes::says_now`]. Its files are read as a machine's are:
        // volumes, Quick Go-To, recent files, noted with its line as a
        // node's are ([`Inner::put_link`]). A sandbox's desktop is no one's:
        // never a path shown on it. The hub dialled it itself: no row says whose
        // it is, and it is no Agent-Managed server.
        let put = self.put_link(&link, conn, line.clone(), registered, &link_features, Noted { os: None, features: &hello.features, sandbox: true, row: None });
        // Dialled again since its welcome, or let go: told so by its writer,
        // with nothing kept or said of it, as a node's is. Whoever waits on
        // it hears its link broke.
        if !put.installed() {
            drop(line);
            let why = refused(welcomed, SANDBOX_LINK_BROKE_BEFORE_WELCOME.into());
            if tokio::time::timeout(Duration::from_secs(5), &mut writer).await.is_err() {
                writer.abort();
            }
            return why;
        }
        #[cfg(test)]
        {
            let pause = self.after_link_put.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            if let Some((reached, go)) = pause {
                reached.notify_one();
                go.notified().await;
            }
        }
        // Heard from now, and on every message read from it from here on,
        // as a node's line ([`Nodes::heard`]): a system job asked of it (a
        // read-only consult of its thread) is never taken as stalled while
        // it still says anything.
        let heard = Arc::new(AtomicI64::new(self.clock.now()));
        // Let in only while its line is still the link's, under the lock an
        // end is said under ([`Inner::link_went_away`]), as a node's
        // connection is shown: one replaced or dropped as its line was put
        // never puts its own hello in place of a newer one's, nor leaves
        // anything kept of a link that is away. Its own end is heard below.
        let present = {
            let _noting = self.noting.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let present = self.outbox.connection(&link) == Some(conn);
            if present {
                self.heard.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(link.clone(), heard.clone());
                // What it was told was taken back while it slept or was away
                // may never have reached it: a refused turn tells it once
                // more. Forgotten before it is said up, as a node's is.
                if let Some(grants) = self.grants.get() {
                    grants.node_welcomed(&link, &hello.version);
                }
                // A sandbox's terminals as a machine's: its viewers hear it
                // is back.
                self.files.terminals().node_up(&link, &hello.features);
                // And what staged on it will never be used, as a node's.
                self.files.discard_left_staged(&link);
                // What was asked of a process before is let go, and what the
                // line before may have lost sent again, as a node's.
                let before = self.files.link_booted(&link, hello.boot_id.clone());
                if is_another_process(before.as_deref(), &hello) {
                    self.files.node_restarted(&link, conn);
                }
                self.files.resend_unanswered(&link, conn);
            }
            present
        };
        #[cfg(test)]
        {
            let pause = self.after_shown.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
            if let Some((reached, go)) = pause {
                reached.notify_one();
                go.notified().await;
            }
        }
        // The machines its thread may drive from the sandbox, and the hub's
        // MCP servers: it reaches them, and hosts none.
        if present {
            self.link_up(&link, conn, &link_features, Some(&thread), true).await;
        }
        // As a node's: what its thread held waits on its word from this link.
        let awaited = self.await_word(&link, conn);
        // Only the base settings: none of a machine's skills or MCP servers.
        // Under an id of this connection's own, never one the sandbox noted
        // done before: a barrier before it last slept carried the settings of
        // then ([`Nodes::flush_sandbox_orders`]), and settings changed back
        // since to ones it took before would be passed over as done, leaving
        // it on those. On this connection alone, as a node's.
        if present {
            self.settings.send_as(&self.outbox, &link, Some(conn), |settings| {
                let mut settings = settings?;
                settings.id = format!("{}~{}", settings.id, self.next_barrier.fetch_add(1, Ordering::AcqRel));
                Some(settings)
            });
        }
        // Never an order to install a harness: a sandbox installs the one a
        // turn needs as that turn starts, and nothing it is not asked to run
        // (a machine installs every harness the workspace added). Not kept
        // among what nodes carry either, so no order made from that later
        // (a harness's row changed) is ever for it.
        // A sandbox drives no one's desktop: never computer use.
        // A sandbox goes on from the hub's base by its welcome (`thread_bases`), never `CreateThread::base`.
        // `NodeUp` is queued to the runner before the welcome is answered:
        // the link waiting on `welcomed` marks the sandbox running and says
        // it is ready (`Msg::SandboxReady`) as that resolves, and a turn
        // that readiness starts must find this connection's `NodeUp` already
        // ahead of it, never settled after it as a node that came back
        // without the turn it was just handed.
        // Only while its line is still the link's, and so its `NodeDown`
        // still to come, as a node's: one replaced or dropped meanwhile is
        // never said up, and whoever waits on `welcomed` hears its link
        // broke, never that it is ready. Its server said a hello: nothing to
        // start it anew for, so never as one that ended before its handshake
        // ([`SANDBOX_LINK_ENDED_BEFORE_WELCOME`]).
        let said_up = {
            let _noting = self.noting.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let up = self.outbox.connection(&link) == Some(conn);
            if up {
                let _ = self.runner.send(Msg::NodeUp { node: link.clone(), conn, live, open: self.transcripts.may_be_open_on(&link), speaks, await_word_conn: awaited.then_some(conn) });
            } else if present {
                self.undo_overtaken_link_up(&link);
            }
            up
        };
        // A View's refreshes that waited for this sandbox to wake go now, as
        // a node's do.
        if said_up {
            if let Some(actions) = self.page_actions.get().and_then(std::sync::Weak::upgrade) {
                actions.node_up(link.clone());
            }
        }
        let _ = welcomed.send(if said_up { Ok(hello.version.clone()) } else { Err(SANDBOX_LINK_BROKE_BEFORE_WELCOME.into()) });
        // The gateway's answers: out on the link in order, waiting for room
        // rather than cutting the link.
        let (answers, mut answered) = mpsc::channel::<HubFrame>(64);
        let pump = {
            let tx = line.tx.clone();
            tokio::spawn(async move {
                while let Some(frame) = answered.recv().await {
                    let Ok(text) = serde_json::to_string(&frame) else { continue };
                    if tx.send(Out::Frame(text)).await.is_err() {
                        return;
                    }
                }
            })
        };
        // What waits on the record or a store is taken beside the reader,
        // and the link read on while a frame is taken, as a node's line.
        let lanes = Lanes::start(&self, &link, &sent, conn, true, speaks);
        let mut ahead = Ahead::default();
        let (told_stop, stop) = tokio::sync::watch::channel(false);
        let mut stall = Stall::every(self.stalled_ping());
        let mut silent = self.silent_watch(silent_ping, silent_grace, write_timeout, progress);
        let mut why = loop {
            tokio::select! {
                why = line.cut() => {
                    writer.abort();
                    if self.draining.load(Ordering::Acquire) {
                        self.read_rest(&link, &sent, Some(conn), &lanes, &mut source, &mut ahead).await;
                    }
                    break why;
                }
                _ = &mut writer => {
                    self.link_closed_here(&link, &sent, conn, &lanes, &line, &mut source, &mut ahead).await;
                    break CLOSED_FROM_HUB.to_owned();
                }
                tick = silent.tick() => match tick {
                    SilentTick::Ping => pings.probe.notify_one(),
                    // A frame arriving slowly: the link is heard, as a
                    // node's line is.
                    SilentTick::KeepAlive => {
                        heard.store(self.clock.now(), Ordering::Release);
                        pings.probe.notify_one();
                    }
                    SilentTick::Cut => {
                        let why = format!("silent for {}s: no frame, ping, or pong after a probe ping", (silent_ping + silent_grace).as_secs_f64());
                        eprintln!("pill-hub: cutting silent sandbox link {link}: {why}");
                        line.close(&why);
                        break why;
                    }
                },
                message = source.next() => {
                    // Anything it says (a frame, a ping, a pong) is word
                    // that it is alive.
                    if matches!(message, Some(Ok(_))) {
                        silent.heard();
                        heard.store(self.clock.now(), Ordering::Release);
                    }
                    match message {
                        Some(Ok(Message::Text(text))) => {
                            // As a node's frames are taken: in the order
                            // they came, its pings answered all the while,
                            // the line's cut and its writer's end heard.
                            let drained = {
                                let stopping = async {
                                    tokio::select! {
                                        why = line.cut() => Stop::Cut(why),
                                        _ = &mut writer => Stop::Written,
                                    }
                                };
                                let stopping = stop_told(stopping, &told_stop);
                                tokio::pin!(stopping);
                                let (inner, link, sent, lanes, stop) = (&*self, &link, &sent, &lanes, &stop);
                                let tunnel = forwarder.as_deref().map(|forwarder| (forwarder, &answers));
                                drain_reading(
                                    text,
                                    |text: &str| inner.read_from_link(link, conn, tunnel, text),
                                    |mut text: String, state_noted: bool| async move {
                                        let taken = inner.take_from_link(link, sent, conn, lanes, tunnel, &text, state_noted, stop).await;
                                        wipe_vault_text(&mut text);
                                        taken
                                    },
                                    &mut source,
                                    &mut ahead,
                                    &mut stall,
                                    stopping,
                                    || heard.store(self.clock.now(), Ordering::Release),
                                    || {
                                        let _ = line.tx.try_send(Out::Flush);
                                    },
                                    || pings.busy.notify_one(),
                                )
                                .await
                            };
                            match drained {
                                Drained::Taken if ahead.ended => {
                                    break match ahead.error.take() {
                                        Some(err) => format!("the sandbox's link broke: {err}"),
                                        None => LINK_CLOSED_BY_SANDBOX.to_owned(),
                                    };
                                }
                                // The time the hub took over it is never the
                                // link's silence.
                                Drained::Taken => {
                                    silent.heard();
                                    heard.store(self.clock.now(), Ordering::Release);
                                }
                                Drained::Closed(why) => {
                                    line.close(&why);
                                    break why;
                                }
                                // As the arms above, once the frame in hand
                                // was taken, or let go by a full stores lane.
                                Drained::Stopped(Stop::Cut(why)) => {
                                    writer.abort();
                                    if self.draining.load(Ordering::Acquire) {
                                        self.read_rest(&link, &sent, Some(conn), &lanes, &mut source, &mut ahead).await;
                                    }
                                    break why;
                                }
                                Drained::Stopped(Stop::Written) => {
                                    self.link_closed_here(&link, &sent, conn, &lanes, &line, &mut source, &mut ahead).await;
                                    break CLOSED_FROM_HUB.to_owned();
                                }
                            }
                        }
                        Some(Ok(Message::Ping(_))) => {
                            let _ = line.tx.try_send(Out::Flush);
                        }
                        Some(Ok(Message::Close(_))) | None => break LINK_CLOSED_BY_SANDBOX.to_owned(),
                        Some(Err(err)) => break format!("the sandbox's link broke: {err}"),
                        Some(Ok(_)) => {}
                    }
                }
            }
        };
        if let Some(forwarder) = &forwarder {
            forwarder.cancel_all();
        }
        pump.abort();
        drop(line);
        // Its job frames read ahead and never taken still go to the jobs
        // lane, as a node's do.
        self.end_lanes(&link, lanes, &mut ahead).await;
        let away = self.let_go_ended(&link, conn);
        {
            let mut said = self.link_features.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if said.get(&link).is_some_and(|(of, _)| *of == conn) {
                said.remove(&link);
            }
        }
        // Its features go with this connection alone: a newer one's stay.
        {
            let mut kept = self.sandbox_features.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if kept.get(&link).is_some_and(|(at, _)| *at == conn) {
                kept.remove(&link);
            }
        }
        // When it was heard, as this connection's alone: a newer one put
        // its own in place.
        {
            let mut kept = self.heard.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if kept.get(&link).is_some_and(|at| Arc::ptr_eq(at, &heard)) {
                kept.remove(&link);
            }
        }
        self.asks.connection_ended(&link, conn);
        // Reads of files bound to it too (a job's pull's pieces): whoever
        // waits hears so at once; every other wait survives a reconnect.
        self.files.connection_ended(&link, conn);
        // Barriers sent on this connection are never answered now: whoever
        // waits for one hears so at once.
        self.barriers.connection_ended(&link, conn);
        if away {
            #[cfg(test)]
            self.paused_before_went_away().await;
            self.link_went_away(&link);
        }
        if !writer.is_finished() && tokio::time::timeout(Duration::from_secs(5), &mut writer).await.is_err() {
            writer.abort();
        }
        if why.is_empty() {
            why = "the link ended".into();
        }
        why
    }

    /// A sandbox link's writer ended: closed from the hub in its turn, every
    /// frame queued before the close written. The sandbox's answer to the
    /// close is waited for, a while at most, before the link counts as ended
    /// ([`Outbox::close_graceful`]). That answer says only that the close was
    /// read: `pill-node` reads frames off to its line of orders and answers a
    /// close at once, whatever is still on that line, so what must be carried
    /// out before the close is waited for first
    /// ([`Nodes::flush_sandbox_orders`]). What the sandbox sends meanwhile is
    /// dropped: its pieces are sent again from its spool when it is next
    /// reached. While the hub drains it is taken instead, up to the sandbox's
    /// close and within the same time ([`Inner::read_rest`]), as a node's is.
    #[allow(clippy::too_many_arguments)]
    async fn link_closed_here<S>(&self, link: &NodeId, sent: &SentCatalogs, conn: u64, lanes: &Lanes, line: &crate::outbox::Line, source: &mut S, ahead: &mut Ahead)
    where
        S: futures_util::Stream<Item = Result<Message, tokio_tungstenite::tungstenite::Error>> + Unpin,
    {
        if self.draining.load(Ordering::Acquire) {
            self.read_rest(link, sent, Some(conn), lanes, source, ahead).await;
            return;
        }
        // It closed already, read behind the frame that was being taken.
        if ahead.ended {
            return;
        }
        let answered = async {
            while let Some(Ok(message)) = source.next().await {
                if matches!(message, Message::Close(_)) {
                    return;
                }
            }
        };
        tokio::select! {
            _ = tokio::time::timeout(DRAIN_READ, answered) => {}
            _ = line.cut() => {}
        }
    }

    /// The hub is draining and the node has been told: what it sent before
    /// it heard is still taken in, until it closes or [`DRAIN_READ`] passes.
    ///
    /// What was read ahead and not yet taken ([`Ahead`]) is taken first,
    /// in its order and within the same time.
    ///
    /// A frame for a lane waits for room in it only within that time too
    /// ([`Inner::take_within`]): a stores lane held up on a slow write never
    /// keeps a draining hub here past it. Past it, that frame and the rest
    /// are let go; one the reader takes itself is still taken to its end.
    async fn read_rest<S>(&self, node: &NodeId, sent: &SentCatalogs, conn: Option<u64>, lanes: &Lanes, source: &mut S, ahead: &mut Ahead)
    where
        S: futures_util::Stream<Item = Result<Message, tokio_tungstenite::tungstenite::Error>> + Unpin,
    {
        let until = tokio::time::Instant::now() + DRAIN_READ;
        let ended = |taken: Result<Option<String>, Late>| match taken {
            Ok(None) => false,
            Ok(Some(_)) => true,
            Err(Late) => {
                eprintln!("pill-hub: node {node}'s frame found no room in its lane within {} ms of the drain; it and the rest are let go", DRAIN_READ.as_millis());
                true
            }
        };
        while let Some(AheadFrame { mut text, state_noted }) = ahead.next() {
            let late = tokio::time::Instant::now() >= until;
            let stop = late || ended(self.take_within(node, sent, conn, lanes, &text, state_noted, Some(until), None).await);
            // Taken or let go, a password manager's items are wiped (VS-1R).
            wipe_vault_text(&mut text);
            if stop {
                return;
            }
        }
        if ahead.ended {
            return;
        }
        while let Ok(Some(Ok(message))) = tokio::time::timeout_at(until, source.next()).await {
            match message {
                Message::Text(mut text) => {
                    let stop = ended(self.take_within(node, sent, conn, lanes, &text, false, Some(until), None).await);
                    wipe_vault_text(&mut text);
                    if stop {
                        return;
                    }
                }
                Message::Close(_) => return,
                _ => {}
            }
        }
    }

    /// A connection ended with frames read ahead and never taken
    /// ([`Drained::Stopped`], [`Drained::Closed`], or left by
    /// [`Inner::read_rest`] once its time ran out): those for its jobs lane
    /// (a job's start, output and end) are still handed to it, in their
    /// order, so a job's end the node said before it went is taken as it
    /// would have been, before its next hello puts its jobs right
    /// ([`crate::jobs::Jobs::reconnected_after`]). Each waits for room only
    /// until `within` passes, when given; without it (the hub drains, and
    /// had its time) only a frame the lane has room for now is handed.
    /// Past either, the rest are let go, and the jobs lane takes no more;
    /// a jobs lane that let a frame go already (late while the rest was
    /// read) is handed none, so it never takes a job's end without what
    /// came before it. Nothing else is taken: the stores
    /// lane's frames (usage, past sessions) wait on the record or a store
    /// and are never waited on here (unacknowledged, the node says them
    /// again), and the rest were for a line that is gone. `ahead` is left
    /// empty. Returns how many were handed.
    async fn hand_jobs_ahead(&self, node: &NodeId, lanes: &Lanes, ahead: &mut Ahead, within: Option<Duration>) -> usize {
        let until = within.map(|within| tokio::time::Instant::now() + within);
        let mut handed = 0;
        // It let a frame go already: none after it is taken.
        if lanes.jobs.is_let_go() {
            ahead.clear();
            return 0;
        }
        while let Some(AheadFrame { mut text, .. }) = ahead.next() {
            // A password manager's items are no job's: wiped, let go.
            if frame_tag(&text).is_some_and(|tag| VAULT_ITEM_TAGS.contains(&tag)) {
                wipe_vault_text(&mut text);
                continue;
            }
            // Most frames read ahead are for no lane, or the stores lane:
            // known by their tag, they are never parsed whole.
            if frame_tag(&text).is_some_and(|tag| tag != JOB_OUT_TAG) {
                continue;
            }
            let Ok(frame) = serde_json::from_str::<NodeFrame>(&text) else { continue };
            if !lanes.goes_to_jobs(self, &frame) {
                continue;
            }
            let bytes = text.len();
            let hand = match until {
                Some(until) => lanes.hand(self, node, frame, bytes, Some(until), None).await,
                None => lanes.try_hand(self, node, frame, bytes),
            };
            let why = match hand {
                Hand::Queued => {
                    handed += 1;
                    continue;
                }
                Hand::Take(_) => "its task is gone",
                Hand::LetGo => "it had no room",
                Hand::Late => "it had no room in time",
            };
            eprintln!("pill-hub: node {node}'s jobs lane took {handed} of the job frames it read ahead before its connection ended: {why}; the rest are let go");
            break;
        }
        ahead.clear();
        handed
    }

    /// A connection's reading ended, `ahead` what it read and never took:
    /// its job frames go to its jobs lane ([`Inner::hand_jobs_ahead`]),
    /// waiting for room up to [`AHEAD_TO_JOBS`] unless the hub drains (its
    /// time to read the rest, [`Inner::read_rest`], spent already), then
    /// its lanes close. What they were given is still taken: a job's end
    /// that came just before the connection did is not lost with it.
    /// Waited on only while the hub drains, read again after the frames
    /// were handed (it may have begun to meanwhile), so it is taken before
    /// the hub stops.
    async fn end_lanes(&self, node: &NodeId, lanes: Lanes, ahead: &mut Ahead) {
        if !ahead.frames.is_empty() {
            let within = (!self.draining.load(Ordering::Acquire)).then_some(AHEAD_TO_JOBS);
            self.hand_jobs_ahead(node, &lanes, ahead, within).await;
        }
        let draining = self.draining.load(Ordering::Acquire);
        lanes.close(draining.then_some(LANES_DRAIN)).await;
    }

    /// Tests only: stops the connection ending now, if it is the one asked
    /// to ([`Nodes::pause_before_went_away`]).
    #[cfg(test)]
    async fn paused_before_went_away(&self) {
        let pause = self.before_went_away.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        if let Some((reached, go)) = pause {
            reached.notify_one();
            go.notified().await;
        }
    }

    /// Whether `node` shows away: never welcomed, or its last end said
    /// already ([`Inner::went_away`]). Never so of a sandbox's link, which
    /// is not kept among the nodes ([`Inner::with_now`]). Asked under
    /// [`Inner::noting`], where it changes.
    fn shown_away(&self, node: &NodeId) -> bool {
        !self.outbox.is_sandbox_link(node) && !self.now.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).is_some_and(|now| now.connected)
    }

    /// Whether the hub is stopping, restarting or moved away
    /// ([`Nodes::drain_for`], [`Nodes::hub_moved`]): it closes every line
    /// itself then, and none of the nodes went away for it.
    fn closing(&self) -> bool {
        self.draining.load(Ordering::Acquire) || self.moved.load(Ordering::Acquire)
    }

    /// The line of connection `conn` of a node's or a sandbox link's,
    /// ending, forgotten if it is still kept. Whether its end is to be said
    /// ([`Inner::went_away`], [`Inner::link_went_away`]): it was taken here,
    /// or dropped before ([`Outbox::drop_node`], a graceful close's cut, a
    /// full queue) with none in its place. Never while the hub itself closes
    /// every line ([`Inner::closing`]).
    fn let_go_ended(&self, id: &NodeId, conn: u64) -> bool {
        let took = self.outbox.take(id, conn);
        !self.closing() && (took || !self.outbox.holds_line(id))
    }

    /// Lets go of what `id` (a node, or a sandbox's link) was given of the
    /// hub's remote computer use and MCP servers, but for what its hello
    /// said (`said`) it takes. Called under [`Inner::noting`].
    fn let_go_unsaid(&self, id: &NodeId, said: &[String]) {
        let says = |feature: &str| said.iter().any(|f| f == feature);
        if !says(pill_proto::remote_cua::REMOTE_CUA_FEATURE) {
            self.remote_cua_link_down(id);
        }
        if !says(pill_proto::wire::HUB_MCP_PROXY_FEATURE) {
            if let Some(mcp) = self.mcp.get() {
                mcp.link_down(id);
            }
        }
    }

    /// Gives connection `conn` of `id` (a node, or a sandbox's link), just
    /// let in, what it said (`said`) it takes: the machines its threads may
    /// drive (`thread`: the one a sandbox's link was dialled for), and the
    /// hub's MCP servers (`sandbox`: it hosts none). What it does not take
    /// goes first, should a connection before it have been given it: that
    /// one's end, finding this one's line in its place, leaves it. Nothing
    /// once another connection took its place; one that does meanwhile is
    /// put right after ([`Inner::undo_overtaken_link_up`]).
    async fn link_up(&self, id: &NodeId, conn: u64, said: &[String], thread: Option<&ThreadId>, sandbox: bool) {
        let speaks_mcp = said.iter().any(|f| f == pill_proto::wire::HUB_MCP_PROXY_FEATURE);
        {
            let _noting = self.noting.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if self.outbox.connection(id) != Some(conn) {
                return;
            }
            self.let_go_unsaid(id, said);
            // A call that waits for it as a host hears it hosts none.
            if let Some(mcp) = self.mcp.get().filter(|_| !speaks_mcp && !sandbox) {
                mcp.note_unspeaking(id, conn);
            }
        }
        // Looked at again before each, the lock let go of: one replaced
        // since gives nothing more. Both at once: calls wait for a host to
        // be sent what it hosts, never for the machines it may drive.
        if self.outbox.connection(id) != Some(conn) {
            return;
        }
        let mcp_up = async {
            // One that does not speak them was let go of above, under the
            // lock: never here, where it might be a newer connection's.
            let Some(mcp) = self.mcp.get().filter(|_| speaks_mcp) else { return };
            if self.outbox.connection(id) == Some(conn) {
                mcp.link_up(id, conn, said, sandbox).await;
            }
        };
        if said.iter().any(|f| f == pill_proto::cua::CUA_TAKEOVER_FEATURE) {
            self.cua_takeover_watch();
        }
        tokio::join!(self.remote_cua_link_up(id, conn, said, thread), mcp_up);
    }

    /// A connection of `id`'s replaced or dropped during its link-up
    /// ([`Inner::link_up`]) may have put in place what the newer one had let
    /// go of, or what the link's end had: it goes again. All of it where
    /// `id` has no line or shows away; else what the connection it has now
    /// did not say it takes. A newer one not let in yet puts its own right
    /// as it is. Called under [`Inner::noting`].
    fn undo_overtaken_link_up(&self, id: &NodeId) {
        if !self.outbox.holds_line(id) {
            return self.let_go_unsaid(id, &[]);
        }
        let node = self.now.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(id).map(|now| if now.connected { now.features.clone() } else { Vec::new() });
        let said = node.or_else(|| {
            let present = self.outbox.connection(id);
            let kept = self.sandbox_features.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            kept.get(id).filter(|(of, _)| present == Some(*of)).map(|(_, said)| said.clone())
        });
        if let Some(said) = said {
            self.let_go_unsaid(id, &said);
        }
    }

    /// A node's connection ended and it has no other: it shows away, and
    /// its routines and the runner hear it is down.
    ///
    /// All of it under [`Inner::noting`], where a newer connection's line is
    /// put and shown: a node that dialled again since its line was taken
    /// stays as that connection has it, whose own end (or its being turned
    /// away) says so in its turn. Said to the runner once for each time the
    /// node had a line ([`Inner::nodes_put`]), one that ended before it was
    /// shown too: the runner may have passed over an older one's end while
    /// that line was routable. One away all along stays away since it was,
    /// and its routines, never told it came, are not told it went. A
    /// revoke tells the runner itself besides (`Command::NodeRevoke`), at
    /// once and for a node with no line too: the runner takes a second
    /// `NodeDown` as the same going away, its time away counted from the
    /// last.
    fn went_away(&self, node: &NodeId) {
        let noting = self.noting.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if self.outbox.holds_line(node) {
            return;
        }
        // It listens for no sign-in's return: one given it as its line was
        // put, before it ever showed connected, goes too.
        self.oauth_capture_gone(node);
        // Nor of Spotlight, until a hello of its says it does.
        self.settings.note_spotlight(node, false);
        let owed = self.nodes_put.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(node);
        let was_shown = !self.shown_away(node);
        if !was_shown && !owed {
            return;
        }
        self.remote_cua_link_down(node);
        // Its terminals' viewers hear it went; its shells keep running there.
        self.files.terminals().node_down(node);
        if let Some(mcp) = self.mcp.get() {
            mcp.link_down(node);
        }
        self.reads.forget(node);
        // A password manager's pull sent to it is given up at once (VS-1
        // P2-2): it only reads, so its pool's next machine may take it.
        self.files.give_up_vault_pulls(node);
        let at = self.clock.now();
        if was_shown {
            self.with_now(node, |now| {
                now.connected = false;
                now.away_since = Some(at);
                now.last_seen = Some(at);
            });
            if let Some(routines) = self.routines.get() {
                let _ = routines.send(crate::routines::Msg::NodeDown(node.clone()));
            }
        }
        let _ = self.runner.send(Msg::NodeDown { node: node.clone(), at });
        let left = was_shown.then(|| self.seen.saw(node, at, true)).flatten();
        drop(noting);
        self.write_seen(left);
    }

    /// `node` listens for no sign-in's return any more
    /// ([`crate::oauth_capture::node_gone`]).
    fn oauth_capture_gone(&self, node: &NodeId) {
        if let Some(way) = self.skills.get().and_then(|(way, _)| way.upgrade()) {
            crate::oauth_capture::node_gone(&way, node);
        }
    }

    /// A node or sandbox link welcomed on `conn`: of its threads whose
    /// tokens its last word kept served, each waits for it to say again
    /// what it holds ([`crate::tokens::Tokens::await_word`]). Called as it
    /// is welcomed, before any of its frames is read. True when any waits:
    /// the runner then lets go of what it says nothing of a little after
    /// (`Msg::WordDue`).
    fn await_word(&self, node: &NodeId, conn: u64) -> bool {
        if self.outbox.connection(node) != Some(conn) {
            return false;
        }
        let Some(tokens) = self.tokens.get() else { return false };
        let held: Vec<ThreadId> = self.transcripts.threads_on(node).into_iter().map(|(thread, _)| thread).collect();
        tokens.await_word(&held, conn) > 0
    }

    /// What a node says of a thread, taken into its seat at the gateway as
    /// it is read ([`crate::tokens::Tokens::note_node_state`]): only from
    /// the node or link holding the thread, on its present connection. The
    /// gateway asks again when that changed whether the token is served.
    fn note_node_state(&self, node: &NodeId, conn: Option<u64>, frame: &pill_proto::wire::StateFrame) {
        if !conn.is_none_or(|c| self.outbox.connection(node) == Some(c)) {
            return;
        }
        if !self.transcripts.view(&frame.thread).is_some_and(|view| view.held_by(node)) {
            return;
        }
        let Some(tokens) = self.tokens.get() else { return };
        if tokens.note_node_state_at(&frame.thread, frame.state, frame.last_seq, frame.holds_work, frame.holds_background) {
            if let Some(gateway) = self.gateway.get() {
                gateway.ask_again(&frame.thread);
            }
        }
    }

    /// A frame of a node's, the moment it is read off the node's line on
    /// `conn` ([`take_reading`]), however many frames before it still wait
    /// to be taken: what it says of a thread ([`NodeFrame::State`]) is taken
    /// into the thread's seat at the gateway now ([`Inner::note_node_state`]),
    /// in the order the node said it, so a turn its node runs is served at
    /// once and never behind a transcript's write or a full lane.
    /// [`ReadAhead::StateNoted`] when it was: taking the frame later only
    /// tells the runner ([`AheadFrame::state_noted`]). Any other frame is
    /// looked at no further than its first bytes ([`says_state`]).
    fn note_state_read(&self, node: &NodeId, conn: Option<u64>, text: &str) -> ReadAhead {
        if !says_state(text) {
            return ReadAhead::Pass;
        }
        let Ok(NodeFrame::State(frame)) = serde_json::from_str::<NodeFrame>(text) else { return ReadAhead::Pass };
        self.note_node_state(node, conn, &frame);
        ReadAhead::StateNoted
    }

    /// A frame of a node's or a sandbox's link, the moment it is read: what
    /// it says of a thread is noted ([`Inner::note_state_read`]), and what a
    /// folder's pack waits for is taken whole ([`Inner::pack_read`]).
    fn read_from_node(&self, node: &NodeId, conn: Option<u64>, text: &str) -> ReadAhead {
        match self.note_state_read(node, conn, text) {
            ReadAhead::Pass if self.pack_read(node, text) => ReadAhead::Taken,
            said => said,
        }
    }

    /// Takes a frame a folder's pack waits for as it is read: what the pack
    /// says ([`crate::jobs::Jobs::is_pack`]: its start, what it printed, its
    /// end) and a piece of a file, its archive's among them. Each only goes
    /// to whoever waits for it, by its own id, and needs nothing said before
    /// it but the pack's own frames, taken here in their order. So a pack's
    /// start never waits behind a transcript's write or a full lane until its
    /// time to start runs out ("Its machine did not start it"). A sandbox's
    /// link may say both ([`Inner::said_by_link`]). Any other job's frame, one
    /// whose tag does not lead its text and one that cannot be read are left
    /// to be taken in their turn. Never waits.
    fn pack_read(&self, node: &NodeId, text: &str) -> bool {
        match frame_tag(text) {
            Some(JOB_OUT_TAG) => {
                let Some(jobs) = self.files.jobs() else { return false };
                if !serde_json::from_str::<JobSaid>(text).is_ok_and(|said| jobs.is_pack(&said.job)) {
                    return false;
                }
                let Ok(NodeFrame::JobOut(out)) = serde_json::from_str::<NodeFrame>(text) else { return false };
                // A pack's is handed over with nothing to wait on. One given
                // up in this very moment is no pack any more, and its frame
                // is let go: whoever gave it up has its machine stop it.
                let _ = futures_util::FutureExt::now_or_never(jobs.out(node, out));
                true
            }
            Some(FILE_PIECE_TAG) => {
                let Ok(frame @ NodeFrame::FilePiece(_)) = serde_json::from_str::<NodeFrame>(text) else { return false };
                self.files.answered(node, frame);
                true
            }
            _ => false,
        }
    }

    /// As [`Inner::read_from_node`], of a sandbox's link: a frame of its
    /// gateway tunnel is handed to `tunnel` whole as it is read, so a model
    /// request's body never waits behind a transcript's write or a full lane
    /// while the gateway waits for it. Both happen in the order the sandbox
    /// said them: a thread's seat is noted before the request that needs it.
    /// One that cannot be read is left to be taken in its turn, and counted
    /// then ([`Inner::parsed`]).
    fn read_from_link(&self, link: &NodeId, conn: u64, tunnel: Option<(&crate::gateway_tunnel::GatewayTunnelForwarder, &mpsc::Sender<HubFrame>)>, text: &str) -> ReadAhead {
        let noted = self.read_from_node(link, Some(conn), text);
        let Some((forwarder, answers)) = tunnel else { return noted };
        if noted != ReadAhead::Pass || !says_gateway_tunnel(text) {
            return noted;
        }
        let Ok(frame) = serde_json::from_str::<NodeFrame>(text) else { return ReadAhead::Pass };
        match forwarder.handle_inline(frame, answers) {
            None => ReadAhead::Taken,
            Some(_) => ReadAhead::Pass,
        }
    }

    /// A piece of a file the hub keeps, for a node to copy onto its
    /// machine: only for a thread the record holds, to the node a turn
    /// naming the file was sent to ([`crate::attachments::may_stage`]) or,
    /// after a restart, the node the thread runs on while a waiting message
    /// of it names the file ([`crate::attachments::may_stage_again`]); and
    /// only a file the thread's sender may send
    /// ([`crate::attachments::read_piece`]), a thread of work's read as the
    /// owner's unscoped (`Sender::Work(None)`). The grant is the message's:
    /// a thread's message was held to the project and sealed walls when it
    /// was sent ([`crate::deliverables::kept_seen`], run for thread callers
    /// alone), and a member's is the member's own grant. Its carry into the
    /// thread's project is noted only once the record took that message
    /// (`after_files`), which may land after the turn asks for the file. A
    /// few of a node's reads at a time, off the line; past [`crate::attachments::READS_MOST`] going,
    /// refused at once ([`crate::attachments::ReadGates`]). Answered under
    /// the read's id, a refusal naming no path.
    fn read_attachment(&self, node: &NodeId, req: pill_proto::wire::ReadAttachment) {
        let refused = |req: &pill_proto::wire::ReadAttachment, why: &str| pill_proto::wire::AttachmentPiece { id: req.id.clone(), offset: req.offset, error: Some(why.to_owned()), ..Default::default() };
        let Some((way, granted)) = self.staging.get() else {
            self.outbox.send(node, &HubFrame::AttachmentPiece(refused(&req, crate::attachments::NOT_STAGED)));
            return;
        };
        let Some(ticket) = self.reads.enter(node) else {
            // Refused for now only: the node asks again after a while.
            let busy = pill_proto::wire::AttachmentPiece { busy: true, ..refused(&req, crate::attachments::READS_BUSY) };
            self.outbox.send(node, &HubFrame::AttachmentPiece(busy));
            return;
        };
        let runs_on = self.transcripts.view(&req.thread).and_then(|view| view.runner());
        let granted = crate::attachments::may_stage(granted, node, &req.thread, &req.attachment);
        let (way, outbox, node) = (way.upgrade(), self.outbox.clone(), node.clone());
        tokio::spawn(async move {
            let piece = async {
                let way = way?;
                // The thread, and with no grant whether it runs on this
                // node and a message of it still waiting names the file.
                let (thread, at, id) = (req.thread.clone(), node.clone(), req.attachment.clone());
                let allowed = way
                    .record
                    .read(move |store| {
                        let Some(row) = store.find::<pill_proto::Thread>(thread.as_str())? else { return Ok(false) };
                        let hosts = runs_on.as_ref() == Some(&at) || row.node.as_ref() == Some(&at);
                        Ok(granted || crate::attachments::may_stage_again(hosts, &row.queued, &id))
                    })
                    .await
                    .unwrap_or(false);
                if !allowed {
                    return None;
                }
                let stores = way.stores.get().cloned()?;
                // Staged for one of its messages, which was held to its
                // project's wall when it was sent (`kept_seen`): the
                // owner's files are read for a thread of work as such,
                // never waiting on that message's carry being noted
                // (`after_files`), which may land after its turn starts.
                let sender = match way.sender_of(&pill_proto::Actor::Thread { thread: req.thread.clone() }).await {
                    crate::attachments::Sender::Work(_) => crate::attachments::Sender::Work(None),
                    other => other,
                };
                let _turn = ticket.permit().await?;
                let asked = req.clone();
                tokio::task::spawn_blocking(move || crate::attachments::read_piece(&stores, &sender, &asked)).await.ok()
            }
            .await
            .unwrap_or_else(|| refused(&req, crate::attachments::NOT_STAGED));
            drop(ticket);
            if piece.error.is_some() {
                eprintln!("pill-hub: node {node} was refused file {} of thread {}", req.attachment, req.thread);
            }
            outbox.send(&node, &HubFrame::AttachmentPiece(piece));
        });
    }

    /// Whether a node or link takes the hub's skills, as its welcome said
    /// ([`pill_proto::wire::HUB_SKILLS_FEATURE`]): a turn sent to one that
    /// does not is given none.
    fn note_hub_skills(&self, node: &NodeId, features: &[String]) {
        if let Some((_, grants)) = self.skills.get() {
            grants.note_speaks(node, features.iter().any(|feature| feature == pill_proto::wire::HUB_SKILLS_FEATURE));
        }
    }

    /// Puts `line` where frames for `node` go ([`Outbox::put`]), noting
    /// first, when `noted` says them, the system and the features its hello
    /// said and whether it runs in a cloud sandbox: where its files, saves,
    /// jobs, integrations and the hub's skills are gated
    /// ([`crate::files::Files::note_system`],
    /// [`crate::files::Files::note_features`],
    /// [`Inner::note_hub_skills`]); and whose it is, as its row says
    /// ([`Inner::note_managed`]). One step under [`Inner::noting`], so a
    /// line is never routable ([`Outbox::connected`]) before they are
    /// noted, and a connection turned away or ended meanwhile never lets
    /// go of what this one noted. From the same step on, a paired node's end
    /// is owed to the runner ([`Inner::nodes_put`]), and what is watched of
    /// its desktop is to be said to it again.
    ///
    /// Nothing at all of a connection no newer than one the node has had
    /// ([`crate::outbox::Put::Superseded`]): its line is told to close.
    fn note_and_put(&self, node: &NodeId, conn: u64, line: crate::outbox::Line, noted: Option<Noted<'_>>) -> Put {
        let _noting = self.noting.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let paired = noted.is_some();
        let put = self.put_noted(node, conn, line, noted);
        if put.installed() {
            if paired {
                self.nodes_put.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone());
            }
            self.cua_watch_sent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(node);
        }
        put
    }

    /// As [`Inner::note_and_put`], of a cloud sandbox's link, with what it
    /// says (`said`), kept under this connection's number: an older one's
    /// end lets go of its own alone. From the same step on, its end is owed
    /// to the runner ([`Inner::links_put`]). Nothing of one let go since it
    /// was dialled (`registered`: it was the hub's then), whose sandbox is
    /// gone ([`Nodes::forget_sandbox`]).
    fn put_link(&self, link: &NodeId, conn: u64, line: crate::outbox::Line, registered: bool, said: &[String], noted: Noted<'_>) -> Put {
        let _noting = self.noting.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if registered && !self.outbox.is_sandbox_link(link) {
            line.close("the thread's sandbox was let go");
            return Put::Superseded;
        }
        if !self.outbox.accepts(link, conn) {
            line.close(NEWER_CONNECTION);
            return Put::Superseded;
        }
        self.links_put.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(link.clone());
        self.link_features.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(link.clone(), (conn, said.to_vec()));
        self.sandbox_features.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(link.clone(), (conn, said.to_vec()));
        self.put_noted(link, conn, line, Some(noted))
    }

    /// What [`Inner::note_and_put`] does, called under [`Inner::noting`].
    fn put_noted(&self, node: &NodeId, conn: u64, line: crate::outbox::Line, noted: Option<Noted<'_>>) -> Put {
        // Before anything is noted: what a newer one noted is never written
        // over. No line is put but under `noting`, so it still holds below.
        if !self.outbox.accepts(node, conn) {
            line.close(NEWER_CONNECTION);
            return Put::Superseded;
        }
        if let Some(Noted { os, features, sandbox, row }) = noted {
            if let Some(os) = os {
                self.files.note_system(node, os);
            }
            self.files.note_features(node, features, sandbox);
            self.note_hub_skills(node, features);
            self.settings.note_spotlight(node, features.iter().any(|f| f == pill_proto::spotlight::NODE_SPOTLIGHT_EXCLUSIONS_FEATURE));
            let mark = match row {
                Some(read) => welcome_mark(self.files.managed_mark(node), read),
                None => ManagedMark::Machine,
            };
            self.note_managed(node, mark);
        }
        self.outbox.put(node, conn, line)
    }

    /// Notes whether `node` is an Agent-Managed server, and of which
    /// project, here and for its files. Called under [`Inner::noting`]
    /// alone, so the two always say the same.
    fn note_managed(&self, node: &NodeId, mark: ManagedMark) {
        let managed = match mark {
            ManagedMark::Machine => None,
            ManagedMark::AgentManaged(project) => Some(project),
        };
        let mut held = self.managed.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        self.files.note_agent_managed(node, managed.clone());
        match managed {
            Some(project) => held.insert(node.clone(), project),
            None => held.remove(node),
        };
    }

    /// Whether `node` is an Agent-Managed server that the record says takes
    /// no work of `thread`'s ([`crate::runner::server_refuses_in`]): it was
    /// never its project's, or left it. Asked of the record as each frame
    /// comes, never of what the hub notes: a piece being written as a thread
    /// leaves may note the server as its machine again, and the first piece
    /// of a thread that never ran would. An error where the record cannot be
    /// read, which is no refusal: what was sent may be the server's to send.
    /// Any other machine refuses none, and nothing is read for it.
    async fn server_refuses(&self, node: &NodeId, thread: &ThreadId) -> Result<bool, crate::record::RecordError> {
        if !self.managed.lock().unwrap_or_else(std::sync::PoisonError::into_inner).contains_key(node) {
            return Ok(false);
        }
        let record = self.record.get().ok_or(crate::record::RecordError::Stopped)?;
        let (of, on) = (thread.clone(), node.clone());
        record.read_fast(move |store| crate::runner::server_refuses_in(store, &of, &on)).await
    }

    /// Whether a piece of `thread`'s from the machine `node` may make it the
    /// thread's: only of one a piece may claim ([`Transcripts::claimable`]),
    /// which the record has live nowhere else ([`lives_elsewhere`]). One the
    /// record has not is lived in nowhere. False where it cannot be read: the
    /// next piece then shows a gap, and the node sends this one again. A
    /// thread noted anywhere is told by that, and nothing is read for it.
    async fn may_claim(&self, node: &NodeId, thread: &ThreadId) -> bool {
        if !self.transcripts.claimable(thread) {
            return false;
        }
        let Some(record) = self.record.get() else { return false };
        let of = thread.clone();
        let row = record.read_fast(move |store| store.find::<pill_proto::Thread>(of.as_str())).await;
        row.is_ok_and(|row| row.is_none_or(|row| !lives_elsewhere(&row, node)))
    }

    /// Whether a move demoted this copy: a node's pieces are the hub's it
    /// moved to from then on. None is written or acknowledged here, though
    /// the nodes' lines stay open until [`Nodes::hub_moved`] closes them: a
    /// node keeps a piece nobody acknowledged, and sends it to that hub.
    /// Acknowledged here, it may be let go before that hub ever has it.
    fn demoted(&self) -> bool {
        self.record.get().is_some_and(crate::record::Record::is_demoted)
    }

    /// Takes nothing of `frame`, of a thread whose work the record says
    /// `node`, an Agent-Managed server, does not take, or (`unread`) that it
    /// could not be asked of. A piece is acknowledged where it is refused,
    /// as one of a dropped thread is, or it would be sent again on every
    /// reconnect; never where the record was not read, as it may be a
    /// thread's of the server's own project: the next piece then shows a
    /// gap, and the server sends it again. A call is answered, either way,
    /// as one of a thread that does not live there.
    fn turn_away(&self, node: &NodeId, frame: NodeFrame, unread: bool) {
        match frame {
            NodeFrame::Entry(piece) if !unread => {
                self.outbox.ack(node, piece.thread, piece.seq);
            }
            NodeFrame::ToolCall(call) => {
                // None: the hub is gone, and this connection goes with it.
                let Some(tools) = self.tools.upgrade() else { return };
                // Under an id of its own: the call may be one answered
                // before and sent again, and a node that takes this says
                // nothing of having that answer.
                let id = tools.transient_id(&call);
                let error = Some("that thread does not live on this node".to_owned());
                self.outbox.send(node, &HubFrame::ToolResult(ToolResult { id, call: call.call, thread: call.thread, content: String::new(), error, images: Vec::new() }));
            }
            NodeFrame::CuaRpcReq(req) => {
                self.outbox.send(node, &HubFrame::CuaRpcReply(CuaRpcReply::failed(req.req_id, crate::mcp_proxy::NOT_HERE)));
            }
            NodeFrame::McpProxyReq(req) if crate::mcp_proxy::expects_reply(&req.message) && self.mcp.get().is_some_and(|mcp| mcp.speaks(node)) => {
                let why = crate::mcp_proxy::NOT_HERE;
                let message = mcp_rpc_error(mcp_request_id(&req.message), MCP_ACCESS_DENIED, why);
                self.outbox.send(node, &HubFrame::McpProxyReply(McpProxyReply { call_id: req.call_id, session_id: req.session_id, message: Some(message), error: Some(why.into()) }));
            }
            _ => {}
        }
    }

    /// A node's welcome let in: whose it was noted to be with its line is
    /// what a later one turned away puts back. Not once another connection
    /// has taken its place, whose own welcome says it. Only now is it told
    /// what staged on it will never be used
    /// ([`crate::files::Files::discard_left_staged`]).
    fn let_in(&self, node: &NodeId, conn: u64) {
        let _noting = self.noting.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if self.outbox.connection(node) != Some(conn) {
            return;
        }
        self.files.discard_left_staged(node);
        let mark = self.files.managed_mark(node);
        let mut let_in = self.managed_let_in.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        match mark {
            Some(mark) => let_in.insert(node.clone(), mark),
            None => let_in.remove(node),
        };
    }

    /// A welcome turned away once its line was put ([`Inner::note_and_put`]):
    /// its line forgotten, if still the node's (`true` then), and what its
    /// hello noted (`noted`) let go of, unless a newer connection of the
    /// node's holds its line now, having noted its own. Left as it was, a
    /// revoked or turned-away hello would leave its word kept as if it
    /// still held. Whose the node is goes back to what its last welcome let
    /// in noted (a server's mark is never lost to a redial turned away),
    /// and to nothing where none was.
    fn let_go_turned_away(&self, node: &NodeId, conn: u64, noted: bool) -> bool {
        let _noting = self.noting.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let took = self.outbox.take(node, conn);
        if noted && !self.outbox.holds_line(node) {
            self.note_hub_skills(node, &[]);
            self.settings.note_spotlight(node, false);
            self.files.forget_features(node);
            let before = self.managed_let_in.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).cloned();
            match before {
                Some(mark) => self.note_managed(node, mark),
                None => {
                    self.managed.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(node);
                    self.files.forget_agent_managed(node);
                }
            }
        }
        took
    }

    /// A sandbox link's connection ended: unless that link has dialled back
    /// since, the machines and MCP servers it used let go of it, the runner
    /// hears it is down, and what is kept of it by its id goes: its gate on
    /// reads, whether it takes the hub's skills, and what its files noted of
    /// it, whose it is too ([`crate::files::Files::forget_node`]; but for
    /// what it is still to remove, while its sandbox is the hub's). A link is
    /// named anew for every sandbox, so each one ever served would leave its
    /// entries behind otherwise. One that dialled back at once has said all
    /// of it anew in its hello, and keeps it.
    ///
    /// Its drops for gaps ([`GapCloses`]) are not something it says: they
    /// are the hub's own history of it, and a drop for a gap is itself an
    /// end of its connection, after which it dials back under the same id.
    /// They stay while one still counts within [`NODE_GAP_WINDOW_MS`] and
    /// its sandbox is still the hub's, or every drop would start its
    /// budget over. Each link's end lets go of every entry, a node's too,
    /// with no drop that counts any more (as good as none); one of a
    /// sandbox let go or destroyed goes at once ([`Nodes::forget_sandbox`]).
    ///
    /// The runner hears it is down once for each time the link had a line
    /// ([`Inner::links_put`]), one that ended before it was said up too: an
    /// older connection's end that comes after a newer one's says nothing
    /// again. What is kept goes each time.
    fn link_went_away(&self, link: &NodeId) {
        // Under the lock a newer connection notes and puts under
        // ([`Inner::note_and_put`]): one that noted its own has put its
        // line too, and keeps them.
        let _noting = self.noting.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        self.link_went_away_locked(link);
    }

    /// What [`Inner::link_went_away`] does, called under [`Inner::noting`].
    fn link_went_away_locked(&self, link: &NodeId) {
        if self.outbox.holds_line(link) {
            return;
        }
        self.remote_cua_link_down(link);
        if let Some(mcp) = self.mcp.get() {
            mcp.link_down(link);
        }
        self.reads.forget(link);
        let (now, bound) = (self.clock.now(), self.outbox.is_sandbox_link(link));
        self.gap_closes.lock().unwrap_or_else(std::sync::PoisonError::into_inner).retain(|id, closes| closes.live(now) && (bound || id != link));
        self.note_hub_skills(link, &[]);
        self.settings.note_spotlight(link, false);
        self.oauth_capture_gone(link);
        // One still the hub's may dial back under the same id.
        if bound {
            self.files.forget_node_away(link);
        } else {
            self.files.forget_node(link);
        }
        if self.links_put.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(link) {
            let _ = self.runner.send(Msg::NodeDown { node: link.clone(), at: now });
        }
    }

    /// Packs the skills `thread`'s next turn in its sandbox would be given
    /// ([`crate::hub_skills::sandbox_bundles`]), as its link is welcomed and
    /// while that turn is made ready: the sandbox asks for them packed the
    /// moment its `StartTurn` comes. On a task of its own, holding nothing
    /// up, and nothing of it is sent: a link that asks for one is weighed
    /// then. Only for a link that takes them.
    fn warm_skills(&self, thread: &ThreadId, features: &[String]) {
        if !features.iter().any(|feature| feature == pill_proto::wire::HUB_SKILLS_FEATURE) {
            return;
        }
        let Some((way, grants)) = self.skills.get() else { return };
        let Some(way) = way.upgrade() else { return };
        let (grants, thread) = (grants.clone(), thread.clone());
        tokio::spawn(async move {
            let (record, blobs) = (way.record.clone(), way.skill_blobs.clone());
            drop(way);
            let Ok(skills) = record.read(move |store| crate::hub_skills::sandbox_bundles(store, &thread)).await else { return };
            let _ = tokio::task::spawn_blocking(move || grants.packs.warm(&blobs, &skills)).await;
        });
    }

    /// A piece of a file of the hub's skills, for a node or a sandbox's
    /// link to lay out for its turns: only a file of a live skill that is
    /// on, given to the last turn of a thread it holds now, still allowed
    /// there ([`crate::hub_skills::authorized_entry`]); refused otherwise,
    /// in the same words whatever the reason ([`crate::hub_skills::NOT_GIVEN`]).
    /// A few of a node's reads at a time, off the line, with its reads of
    /// kept files ([`crate::attachments::ReadGates`]); past those, told to
    /// ask again.
    fn read_skill_blob(&self, node: &NodeId, req: pill_proto::ReadSkillBlob) {
        use crate::hub_skills::{refused, NOT_GIVEN};
        let Some((way, grants)) = self.skills.get() else {
            self.outbox.send(node, &HubFrame::SkillBlobPiece(refused(&req, NOT_GIVEN)));
            return;
        };
        let Some(ticket) = self.reads.enter(node) else {
            let busy = pill_proto::SkillBlobPiece { busy: true, ..refused(&req, crate::attachments::READS_BUSY) };
            self.outbox.send(node, &HubFrame::SkillBlobPiece(busy));
            return;
        };
        // The threads it holds now (their ids alone), each with what its
        // last turn there was given.
        let held = self.transcripts.thread_ids_on(node);
        let given = grants.given_on(node, &held);
        let (way, grants, served, outbox, node) = (way.upgrade(), grants.clone(), grants.clone(), self.outbox.clone(), node.clone());
        tokio::spawn(async move {
            let piece = async {
                let way = way?;
                let sha256 = req.sha256.clone();
                let entry = way.record.read(move |store| crate::hub_skills::authorized_entry(store, &grants.index, &given, &sha256)).await.ok().flatten()?;
                let _turn = ticket.permit().await?;
                let (blobs, asked) = (way.skill_blobs.clone(), req.clone());
                tokio::task::spawn_blocking(move || crate::hub_skills::read_piece(&blobs, &entry, &asked)).await.ok()
            }
            .await
            .unwrap_or_else(|| refused(&req, NOT_GIVEN));
            drop(ticket);
            if piece.error.is_some() {
                eprintln!("pill-hub: {node} was refused a file of a skill");
            } else {
                served.note_served(&node);
            }
            outbox.send(&node, &HubFrame::SkillBlobPiece(piece));
        });
    }

    /// A piece of a whole skill packed in one archive, for a node or a
    /// sandbox's link that lacks several of its files: only a skill
    /// [`Inner::read_skill_blob`] would serve every file of
    /// ([`crate::hub_skills::authorized_bundle`]), refused in the same words,
    /// and let in by the same count of the node's reads.
    fn read_skill_bundle(&self, node: &NodeId, req: pill_proto::ReadSkillBundle) {
        use crate::hub_skills::{refused_bundle, NOT_GIVEN};
        let Some((way, grants)) = self.skills.get() else {
            self.outbox.send(node, &HubFrame::SkillBundlePiece(refused_bundle(&req, NOT_GIVEN)));
            return;
        };
        let Some(ticket) = self.reads.enter(node) else {
            let busy = pill_proto::SkillBundlePiece { busy: true, ..refused_bundle(&req, crate::attachments::READS_BUSY) };
            self.outbox.send(node, &HubFrame::SkillBundlePiece(busy));
            return;
        };
        let held = self.transcripts.thread_ids_on(node);
        let given = grants.given_on(node, &held);
        let (way, grants, served, outbox, node) = (way.upgrade(), grants.clone(), grants.clone(), self.outbox.clone(), node.clone());
        tokio::spawn(async move {
            let piece = async {
                let way = way?;
                let (weighed, hash) = (grants.clone(), req.bundle_hash.clone());
                let files = way.record.read(move |store| crate::hub_skills::authorized_bundle(store, &weighed.index, &given, &hash)).await.ok().flatten()?;
                let _turn = ticket.permit().await?;
                let (blobs, asked) = (way.skill_blobs.clone(), req.clone());
                tokio::task::spawn_blocking(move || crate::hub_skills::read_bundle_piece(&grants.packs, &blobs, &files, &asked)).await.ok()
            }
            .await
            .unwrap_or_else(|| refused_bundle(&req, NOT_GIVEN));
            drop(ticket);
            if piece.error.is_some() {
                eprintln!("pill-hub: {node} was refused a skill's bundle");
            } else {
                served.note_served(&node);
            }
            outbox.send(&node, &HubFrame::SkillBundlePiece(piece));
        });
    }

    /// Takes one frame from a node, or hands it to its lane ([`Lanes`]).
    /// `conn`: the connection it was read on; `state_noted`: what it says of
    /// a thread was taken into its seat as it was read
    /// ([`Inner::note_state_read`]); `stop`: the connection's word that it
    /// was told to stop, on which a frame waiting for room in the stores
    /// lane is let go ([`Lanes::hand`]). Returns a reason when the
    /// connection is to be closed.
    #[allow(clippy::too_many_arguments)]
    async fn take(&self, node: &NodeId, sent: &SentCatalogs, conn: Option<u64>, lanes: &Lanes, text: &str, state_noted: bool, stop: Option<&tokio::sync::watch::Receiver<bool>>) -> Option<String> {
        self.take_within(node, sent, conn, lanes, text, state_noted, None, stop).await.unwrap_or_default()
    }

    /// As [`Inner::take`]; a frame for a lane waits for room in it only
    /// until `until`, when given: past it the frame is let go ([`Late`]),
    /// and its lane takes no more. A frame for a lane that let one go
    /// already is let go at once, never late ([`Lanes::hand`]). One the
    /// reader takes itself is always taken to its end.
    #[allow(clippy::too_many_arguments)]
    async fn take_within(
        &self,
        node: &NodeId,
        sent: &SentCatalogs,
        conn: Option<u64>,
        lanes: &Lanes,
        text: &str,
        state_noted: bool,
        until: Option<tokio::time::Instant>,
        stop: Option<&tokio::sync::watch::Receiver<bool>>,
    ) -> Result<Option<String>, Late> {
        let Some(frame) = self.parsed(text).await else { return Ok(None) };
        self.take_parsed(node, sent, conn, lanes, frame, text.len(), state_noted, until, stop).await
    }

    /// As [`Inner::take`], of a sandbox's link: the gateway tunnel's frames
    /// go to `tunnel`, if any (what carries them, and where its answers go),
    /// at once and never behind a lane. Only one whose tag does not lead its
    /// text comes here: the rest went there as they were read
    /// ([`Inner::read_from_link`]).
    #[allow(clippy::too_many_arguments)]
    async fn take_from_link(
        &self,
        link: &NodeId,
        sent: &SentCatalogs,
        conn: u64,
        lanes: &Lanes,
        tunnel: Option<(&crate::gateway_tunnel::GatewayTunnelForwarder, &mpsc::Sender<HubFrame>)>,
        text: &str,
        state_noted: bool,
        stop: &tokio::sync::watch::Receiver<bool>,
    ) -> Option<String> {
        let mut frame = self.parsed(text).await?;
        if let Some((forwarder, answers)) = tunnel {
            frame = forwarder.handle(frame, answers).await?;
        }
        self.take_parsed(link, sent, Some(conn), lanes, frame, text.len(), state_noted, None, Some(stop)).await.unwrap_or_default()
    }

    /// A frame's text, parsed; none, and counted, when it cannot be.
    async fn parsed(&self, text: &str) -> Option<NodeFrame> {
        #[cfg(test)]
        {
            let slow = self.slow_take_ms.load(Ordering::Acquire);
            if slow > 0 {
                tokio::time::sleep(Duration::from_millis(slow)).await;
            }
        }
        let frame = serde_json::from_str(text).ok();
        if frame.is_none() {
            self.unread.fetch_add(1, Ordering::Relaxed);
        }
        frame
    }

    /// What [`Inner::take_within`] does with a frame once parsed, `bytes`
    /// long as read. A sandbox link's is cut to what a link may say here, as
    /// it is handed to its lane, not as it is read: its sandbox may be let go
    /// while it waits there, and [`Inner::take_frame`] would then take it as a
    /// machine's. Its usage is not cut again as its lane takes it
    /// ([`Inner::take_usage`]): a thread let go in between still used it.
    #[allow(clippy::too_many_arguments)]
    async fn take_parsed(
        &self,
        node: &NodeId,
        sent: &SentCatalogs,
        conn: Option<u64>,
        lanes: &Lanes,
        mut frame: NodeFrame,
        bytes: usize,
        state_noted: bool,
        until: Option<tokio::time::Instant>,
        stop: Option<&tokio::sync::watch::Receiver<bool>>,
    ) -> Result<Option<String>, Late> {
        if lanes.of_link {
            let Some(said) = self.said_by_link(node, frame) else { return Ok(None) };
            frame = said;
        }
        // That a thread is in no VM is no word of one that does not read the
        // question; that it is in one is always taken (`Runner::caller_of`).
        if let NodeFrame::Helper(asked) = &mut frame {
            asked.in_vm = asked.in_vm.filter(|in_vm| *in_vm || lanes.helper_in_vm);
        }
        if let NodeFrame::AskerCheck(asked) = &mut frame {
            asked.in_vm = asked.in_vm.filter(|in_vm| *in_vm || lanes.helper_in_vm);
        }
        match lanes.hand(self, node, frame, bytes, until, stop).await {
            Hand::Queued | Hand::LetGo => Ok(None),
            Hand::Late => Err(Late),
            Hand::Take(frame) => Ok(self.take_frame(node, sent, conn, frame, state_noted, lanes.of_link).await),
        }
    }

    /// A thread's piece taken in order ([`Taken::Next`]): what is read of a
    /// running action's call is kept by its block until it ends; a finished one's files
    /// (none for a failed one), and a `changes` entry's, are noted to the
    /// wiki's watched paths as that thread's writes. A turn's start or end
    /// lets go of what its actions left. Never waits.
    fn note_written_files(&self, piece: &pill_proto::wire::EntryFrame) {
        use pill_proto::transcript::{ActionState, EntryBody};
        use pill_proto::wire::TurnMark;
        let turn_bound = matches!(piece.turn, Some(TurnMark::Started { .. } | TurnMark::Ended { .. }));
        if !turn_bound && !matches!(piece.entry, Some(EntryBody::Action { .. } | EntryBody::Changes { .. })) {
            return;
        }
        // What a running call is kept as, read before the lock is taken.
        let running = match &piece.entry {
            Some(EntryBody::Action { state: ActionState::Running, tool_id, .. }) => piece.detail.as_ref().and_then(|detail| detail.input.as_ref()).map(|input| summary_of(tool_id.as_deref(), input)),
            _ => None,
        };
        let kept = {
            let mut open = self.open_actions.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if turn_bound {
                open.clear(&piece.thread);
            }
            match &piece.entry {
                Some(EntryBody::Action { state: ActionState::Running, .. }) => {
                    if let Some(call) = running {
                        open.keep(&piece.thread, piece.block, call);
                    }
                    return;
                }
                Some(EntryBody::Action { state: ActionState::Failed, .. }) => {
                    open.take(&piece.thread, piece.block);
                    return;
                }
                Some(EntryBody::Action { state: ActionState::Done, .. }) => open.take(&piece.thread, piece.block),
                Some(EntryBody::Changes { .. }) => Vec::new(),
                _ => return,
            }
        };
        let files = written_files(piece, kept);
        if files.is_empty() {
            return;
        }
        let Some(record) = self.record.get() else { return };
        for path in files {
            self.files.note_written(record, Some(piece.thread.clone()), Some(piece.thread.clone()), &path);
        }
    }

    /// A turn's end taken in order ([`Taken::Next`]) that says it failed on
    /// a leased account: the lease's broker is told now
    /// ([`crate::grants::Grants::report_bound_failure_early`]), never behind
    /// the end's write and the runner, which still accounts for it as its
    /// thread's. Not one stopped or cut, nor one accounted for already, or
    /// of a turn the hub recorded as over
    /// ([`crate::transcripts::ThreadView::told_seq`],
    /// [`crate::transcripts::ThreadView::cut_seq`]): nothing is reported of
    /// those. Called as the end is taken, with its thread as it stands
    /// (`view`) and what the end says read before ([`Self::failed_lease`]):
    /// it never waits, and asks nothing of the transcripts, which are held
    /// meanwhile.
    fn report_failed_lease_early(&self, node: &NodeId, piece: &pill_proto::wire::EntryFrame, failed: &FailedLease<'_>, view: &crate::transcripts::ThreadView) {
        let Some(grants) = self.grants.get() else { return };
        if piece.seq <= view.told_seq || (view.cut_seq != 0 && piece.seq > view.cut_seq) {
            return;
        }
        grants.report_bound_failure_early(piece.thread.as_str(), node, failed.grant, failed.error, failed.outcome, self.clock.now());
    }

    /// What a turn's end says of the leased account it failed on, for
    /// [`Self::report_failed_lease_early`]: none where that has nothing to
    /// tell, whatever the thread. Read before the end is taken: a long error
    /// takes long to read, and every thread is held up as one is taken.
    fn failed_lease<'a>(&self, piece: &'a pill_proto::wire::EntryFrame) -> Option<FailedLease<'a>> {
        use pill_proto::wire::{TurnEnd, TurnMark, TurnOutcome};
        let Some(TurnMark::Ended { outcome: TurnOutcome::Failed, how, error: Some(error), grant: Some(grant), .. }) = &piece.turn else { return None };
        if matches!(how, Some(TurnEnd::Cut | TurnEnd::Stopped)) || !pill_proto::wire::is_leased_account(&grant.account) || !self.grants.get()?.leases_antigravity() {
            return None;
        }
        Some(FailedLease { grant, error, outcome: crate::grant_broker::outcome_of(error)? })
    }

    /// A thread's turn fails on an account its person must verify, with the
    /// one-time address to do it at. Taken only of a thread `node` runs, for
    /// an address of Google's ([`crate::verifications::checked`]), and only
    /// of an account known to be the person's own, whatever the node says (it
    /// drops the others itself): a leased account's address is no member's
    /// to open. Nor on a hub that offers no card to open it from
    /// ([`crate::clients::Lines::offer_verifications`]). Told to the owner's
    /// screens that have the thread open, and written nowhere.
    async fn verification_required(&self, node: &NodeId, frame: pill_proto::verification::VerificationRequiredFrame) {
        if !self.lines.get().is_some_and(|lines| lines.offers_verifications()) {
            return;
        }
        let thread = frame.thread.clone();
        if !self.transcripts.view(&thread).is_some_and(|view| view.node.as_ref() == Some(node) || view.link.as_ref() == Some(node)) {
            return;
        }
        let Some(required) = crate::verifications::checked(frame, self.clock.now()) else {
            eprintln!("pill-hub: node {node} said thread {thread}'s account must be verified at no address of Google's: dropped");
            return;
        };
        let (Some(lines), Some(grants), Some(record)) = (self.lines.get(), self.grants.get(), self.record.get()) else { return };
        let context = record
            .read(|store| Ok((store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)?.map(|ws| ws.routing).unwrap_or_default(), store.all::<pill_proto::Account>()?)))
            .await;
        if !context.is_ok_and(|(routing, accounts)| grants.runs_on_own_account(thread.as_str(), &routing, &accounts)) {
            eprintln!("pill-hub: thread {thread}'s account must be verified, but it is not known to be the person's own: its address is dropped");
            return;
        }
        lines.verification_required(required, &self.clock).await;
    }

    /// What of `frame` is taken from the sandbox's link `link`: none when it
    /// is dropped whole.
    fn said_by_link(&self, link: &NodeId, mut frame: NodeFrame) -> Option<NodeFrame> {
        // What only a machine says (its updates, its past sessions,
        // what setup finds on it) is never taken from a sandbox's link.
        // A job's output is: the jobs take it only from where they sent
        // the job.
        if matches!(
            frame,
            NodeFrame::UpdateState(_)
                | NodeFrame::Vm(_)
                | NodeFrame::SourceState(_)
                | NodeFrame::Sessions(_)
                | NodeFrame::SessionPage(_)
                | NodeFrame::Found(_)
                | NodeFrame::Installing(_)
                | NodeFrame::HarnessModels(_)
                // Its OS permissions are no owner's to grant.
                | NodeFrame::PermissionBlocked(_)
                // Its disk goes with the sandbox: no machine's to clean.
                | NodeFrame::Storage(_)
                // Nor its health a machine's of the workspace's.
                | NodeFrame::Diagnostics(_)
                // A sandbox hosts none of the hub's MCP servers.
                | NodeFrame::McpProxyReply(_)
                | NodeFrame::McpProxyServerNotice(_)
                | NodeFrame::McpTestResult(_)
                // No person browses in one: no sign-in comes back there.
                | NodeFrame::OauthCaptureState(_)
                | NodeFrame::OauthCaptureCaught(_)
        ) {
            return None;
        }
        // A link speaks only for the threads it runs: its own, and the
        // helpers it was given leave to run. Anything of another thread
        // is dropped whole: nothing kept, nothing acknowledged.
        let owns = |thread: &ThreadId| self.transcripts.view(thread).is_some_and(|view| view.link.as_ref() == Some(link));
        if link_scope(&frame).is_some_and(|thread| !owns(&thread)) {
            self.foreign_link_frames.fetch_add(1, Ordering::Relaxed);
            return None;
        }
        if let NodeFrame::Usage(usage) = &mut frame {
            usage.events.retain(|event| event.thread.as_deref().and_then(|t| ThreadId::parse(t).ok()).is_some_and(|t| owns(&t)));
        }
        Some(frame)
    }

    /// Keeps the usage a node said, and tells it the last batch held.
    /// `of_link`: it is a sandbox's link's, cut to the threads the link ran as
    /// it was handed to its lane ([`Inner::said_by_link`]). They are not
    /// looked at again: the link may have let them go while it waited there.
    async fn take_usage(&self, node: &NodeId, frame: pill_proto::wire::UsageFrame, of_link: bool) {
        // The prompt cache lifetimes each thread's harness was seen
        // writing: what its pre-expiry compaction is timed against
        // first.
        for (thread, ttl, at) in crate::runner::idle_compaction::observed_cache_ttls(&frame.events) {
            let _ = self.runner.send(Msg::CacheTtlObserved { node: node.clone(), thread, ttl, at });
        }
        let Some(store) = self.usage.get().cloned() else { return };
        let places = self.usage_places(node, &frame, of_link).await;
        let (on, now, epoch) = (node.to_string(), self.clock.now(), frame.epoch.clone());
        match tokio::task::spawn_blocking(move || store.import_leased(&on, &frame, now, &places)).await {
            Ok(Ok((upto, leased))) => {
                self.outbox.send(node, &HubFrame::UsageAck(pill_proto::wire::UsageAck { upto, epoch }));
                // What the node's leased Antigravity accounts used
                // of what was newly counted: told pill-router, in
                // the background, where it takes it.
                if !leased.events.is_empty() {
                    if let Some(grants) = self.grants.get() {
                        let _ = grants.report_leased_usage(node, leased, now);
                    }
                }
            }
            Ok(Err(err)) => eprintln!("pill-hub: usage from a node could not be kept: {err}"),
            Err(err) => eprintln!("pill-hub: usage from a node could not be kept: {err}"),
        }
    }

    /// Takes one frame, read. `conn`: the connection it was read on, which
    /// may have ended by the time a lane takes its frame (a node's state
    /// never goes to one). `state_noted`: what it says of a thread was
    /// taken into the thread's seat already, as it was read
    /// ([`Inner::note_state_read`]), and is not again. `of_link`: that
    /// connection was a cloud sandbox's link's ([`Lanes::of_link`]), which the
    /// hub may have let go of by now. Returns a reason when the connection is to
    /// be closed.
    async fn take_frame(&self, node: &NodeId, sent: &SentCatalogs, conn: Option<u64>, frame: NodeFrame, state_noted: bool, of_link: bool) -> Option<String> {
        let mut frame = frame;
        if self.outbox.is_sandbox_link(node) {
            frame = self.said_by_link(node, frame)?;
        }
        // What an Agent-Managed server writes into a thread, or calls as one,
        // is taken only while the record has it take the thread's work.
        let as_thread = match &frame {
            NodeFrame::Entry(piece) => Some(&piece.thread),
            NodeFrame::ToolCall(call) => Some(&call.thread),
            NodeFrame::McpProxyReq(req) => Some(&req.thread),
            NodeFrame::CuaRpcReq(req) => Some(&req.thread),
            NodeFrame::VerificationRequired(said) => Some(&said.thread),
            _ => None,
        };
        if let Some(thread) = as_thread {
            let refuses = self.server_refuses(node, thread).await;
            // Before a refusal, which acknowledges a piece.
            if matches!(frame, NodeFrame::Entry(_)) && self.demoted() {
                return None;
            }
            if !matches!(refuses, Ok(false)) {
                self.turn_away(node, frame, refuses.is_err());
                return None;
            }
        }
        match frame {
            NodeFrame::Entry(mut piece) => {
                // A turn's end that says the leased grant it ran on: this
                // node says it of every turn it can vouch for, so a failure
                // it says none for is never blamed on what the thread was
                // handed. Learnt from the end alone, which a failure is
                // blamed from: a node that said it only at a turn's start
                // would leave every failure unblamed.
                if let Some(grant) = grant_said_at_end(piece.turn.as_ref()) {
                    if let Some(grants) = self.grants.get() {
                        grants.note_turn_grant(node, grant);
                    }
                }
                // A turn's start, with the harness and model the hub ran it on.
                self.transcripts.stamp(&mut piece);
                // A secret an agent kept is taken out of what its call says
                // before anyone hears the piece or it is written.
                crate::sealed_args::seal_piece(&mut piece);
                let piece = Arc::new(piece);
                let by_link = self.outbox.is_sandbox_link(node);
                // Waited for before anything is judged of the piece, so it
                // is handed to the writer as it is taken. What its being
                // taken does at once waits for that room too, then: with as
                // many pieces waiting to be written as may, a turn's end
                // neither shows in its thread's `turn_view` nor lets go of
                // the machines it drove (`remote_cua_turn_marked`), and a
                // failed lease is not yet told of, until the writer has
                // written some. Behind that alone: never this piece's own
                // write, nor the runner.
                let room = self.transcripts.room().await;
                let may_claim = !by_link && self.may_claim(node, &piece.thread).await;
                // Again, as a move may have demoted this copy while the piece
                // waited above. Nothing is waited for from here until it is
                // taken, and what its being taken acknowledges.
                if self.demoted() {
                    return None;
                }
                let taken = {
                    // Before the piece is taken, and so every thread held;
                    // told as it is, ahead of its write and the runner.
                    let failed = self.failed_lease(&piece);
                    // Read on a line a newer one took the place of since (it
                    // waited above, say): let go, as the newer line says it
                    // again from what its welcome said the hub has. Taken
                    // here, a turn's start would show open one the newer
                    // hello has said is not live, and nothing would cut it.
                    // A start is so judged and taken in one with what was
                    // open as that hello is passed on (`noting`). One whose
                    // line ended with none after it is taken as ever.
                    let _noting = matches!(piece.turn, Some(pill_proto::wire::TurnMark::Started { .. })).then(|| self.noting.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
                    if conn.is_some_and(|conn| self.outbox.connection(node).is_some_and(|now| now != conn)) {
                        return None;
                    }
                    self.transcripts.take_claiming(node, &piece, by_link, may_claim, room, self.clock.now(), |view| {
                        if let Some(failed) = &failed {
                            self.report_failed_lease_early(node, &piece, failed, view);
                        }
                    })
                };
                match taken {
                    Taken::Next => {
                        // Taken once, in order: what it wrote is checked
                        // against the wiki's watched paths, never waited on.
                        self.note_written_files(&piece);
                        // Its account serves it: nothing left to verify.
                        if matches!(piece.turn, Some(pill_proto::wire::TurnMark::Ended { outcome: pill_proto::wire::TurnOutcome::Completed, .. })) {
                            if let Some(lines) = self.lines.get() {
                                lines.verification_over(&piece.thread, self.clock.now());
                            }
                        }
                        // A turn that ended lets go of the machines it drove,
                        // as its end is taken: the write may take long. A
                        // start says whose turn is open.
                        if piece.turn.is_some() {
                            self.remote_cua_turn_marked(&piece.thread);
                        }
                    }
                    Taken::Repeat { have } => {
                        // Written already: the node may drop it. One that is
                        // taken and not yet written is acknowledged by its write.
                        if piece.seq <= have {
                            self.outbox.ack(node, piece.thread.clone(), have);
                        }
                    }
                    Taken::Gap { have, times } => {
                        let at = have.saturating_add(1);
                        if times <= GAP_RETRIES {
                            let close = self.gap_closes.lock().unwrap_or_else(std::sync::PoisonError::into_inner).entry(node.clone()).or_default().ask(self.clock.now());
                            match close {
                                GapClose::Close => {
                                    return Some(format!(
                                        "piece {} of {} came when {at} was next: send again from what the hub holds",
                                        piece.seq, piece.thread
                                    ));
                                }
                                GapClose::Held { first } => {
                                    if first {
                                        eprintln!(
                                            "pill-hub: node {node} was dropped {NODE_GAP_CLOSES_MAX} times for gaps within {}s: further gaps are recorded without dropping it",
                                            NODE_GAP_WINDOW_MS / 1000
                                        );
                                    }
                                    if self.transcripts.record_gap(&piece.thread, at) {
                                        let _ = self.runner.send(Msg::Gap { node: node.clone(), thread: piece.thread.clone(), at });
                                    }
                                }
                            }
                        } else if times == GAP_RETRIES + 1 && self.transcripts.record_gap(&piece.thread, at) {
                            let _ = self.runner.send(Msg::Gap { node: node.clone(), thread: piece.thread.clone(), at });
                        }
                    }
                    // A thread whose transcript was dropped: the node may
                    // drop the piece too, or it would send it on every
                    // reconnect for good.
                    Taken::Gone => {
                        self.outbox.ack(node, piece.thread.clone(), piece.seq);
                    }
                    Taken::Foreign => {}
                }
            }
            NodeFrame::State(frame) => {
                // Its seat at the gateway first, as it is read: a turn its
                // node runs, or work its harness holds, asks models with the
                // thread's token at once, and must never wait for the runner
                // behind the record. Only the node or link holding the
                // thread counts, on its present connection: a connection a
                // newer one replaced never undoes what that one said. One
                // noted as it was read ([`Inner::note_state_read`]) is not
                // noted again: a newer word noted since stands.
                if !state_noted {
                    self.note_node_state(node, conn, &frame);
                }
                let _ = self.runner.send(Msg::State { node: node.clone(), conn, frame });
            }
            NodeFrame::Helper(frame) => {
                let _ = self.runner.send(Msg::Helper { node: node.clone(), of_link, frame });
            }
            NodeFrame::AskerCheck(frame) => {
                let _ = self.runner.send(Msg::AskerCheck { node: node.clone(), frame });
            }
            // A thread's draining slot is done (NH-3): its lease goes.
            NodeFrame::SlotDrained(frame) => {
                let _ = self.runner.send(Msg::SlotDrained { node: node.clone(), frame });
            }
            // What came of the smaller copies a frame let it make.
            NodeFrame::PreviewsMade(frame) => {
                let _ = self.runner.send(Msg::PreviewsMade { node: node.clone(), frame });
            }
            // The slots it still has draining (NH-3): their leases put back.
            NodeFrame::DrainingSlots(frame) => {
                let _ = self.runner.send(Msg::DrainingSlots { node: node.clone(), frame });
            }
            NodeFrame::Quiet(frame) => {
                let _ = self.runner.send(Msg::Quiet { node: node.clone(), frame });
            }
            NodeFrame::Applied(applied) => {
                // A barrier's answer ([`Nodes::flush_sandbox_orders`]): to
                // whoever waits for it, only where it was read on the very
                // connection of `node` it was sent on ([`Barriers::answer`]).
                // One without a connection, a machine's (never sent one) or
                // a late one is dropped. Never to the runner, which sent no
                // such order.
                if applied.id.starts_with(BARRIER_PREFIX) {
                    if let Some(conn) = conn {
                        // The sandbox could not vouch for its take-backs:
                        // why, in the hub's log, as the node's own log says.
                        if !applied.ok {
                            let error = applied.error.as_deref().unwrap_or("no reason given");
                            eprintln!("pill-hub: node {node} did not carry out sleep barrier {}: {error}", applied.id);
                        }
                        self.barriers.answer(node, conn, &applied.id, applied.ok);
                    }
                    return None;
                }
                if !applied.ok && (applied.id.starts_with("harness:") || applied.id.starts_with("gc-run:") || applied.id.starts_with("storage-refresh:")) {
                    let error = applied.error.as_deref().unwrap_or("no reason given");
                    eprintln!("pill-hub: node {node} did not carry out {}: {error}", applied.id);
                }
                forget_missing_catalog(sent, &applied);
                // Whether a call's answer reached it: before any later frame
                // of its thread's is read.
                if let Some(tools) = self.tools.upgrade() {
                    tools.applied(node, &applied);
                }
                let _ = self.runner.send(Msg::Applied { node: node.clone(), applied });
            }
            NodeFrame::Heartbeat(beat) => {
                let at = self.clock.now();
                self.with_now(node, |now| {
                    now.last_seen = Some(at);
                    now.heartbeat_read = Some(at);
                    now.heartbeat = Some(beat);
                });
                self.write_seen(self.seen.saw(node, at, false));
            }
            // Its own look at its disk, logs and stores: kept, bounded, for
            // `node.diagnostics` alone, and only from one whose connection
            // speaks of it: a frame still in hand from a connection since
            // replaced never puts back a look its newer hello cleared. A
            // sandbox's link keeps nothing.
            NodeFrame::Diagnostics(look) => {
                let at = self.clock.now();
                let look = look.bounded();
                self.with_now(node, |now| {
                    if !now.features.iter().any(|f| f == pill_proto::wire::NODE_DIAGNOSTICS_FEATURE) {
                        return;
                    }
                    now.last_seen = Some(at);
                    now.diagnostics_read = Some(at);
                    now.diagnostics = Some(look);
                });
            }
            // Only a node that said it runs one speaks of its Isolated VM.
            NodeFrame::UpdateState(report) => {
                self.with_now(node, |now| now.update_report = Some(report.clone()));
                if let Some(fleet) = self.fleet.get() {
                    fleet.reported(node, &report);
                }
            }
            NodeFrame::Vm(report) => {
                if self.now.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).is_some_and(|now| now.microvm) {
                    self.vm_reported(node, conn, report);
                }
            }
            // Only a node that speaks computer use says how it stands.
            NodeFrame::Cua(status) => {
                if self.speaks_cua(node) {
                    self.cua_reported(node, conn, status);
                }
            }
            // A live picture of the desktop a thread drives: only of a
            // thread this node holds, only to the screens that have it
            // open, and kept nowhere.
            NodeFrame::CuaPip(frame) => {
                // Of a thread it holds, or of another place's thread that
                // drives its desktop from there: never of any other.
                let held = self.transcripts.view(&frame.thread_id).is_some_and(|view| view.node.as_ref() == Some(node)) || self.remote_cua_holds(node, &frame.thread_id);
                if held && self.speaks_cua(node) && frame.data_base64.len() <= pill_proto::cua::PIP_MAX_BASE64 {
                    if let Some(lines) = self.lines.get() {
                        lines.cua_pip(&frame);
                        // Taken before the thread let its desktop go, and here
                        // after: it is held back for nobody.
                        if !self.cua_listed(Some(node), &frame.thread_id) {
                            lines.cua_ended(&frame.thread_id);
                        }
                    }
                }
            }
            NodeFrame::VerificationRequired(frame) => self.verification_required(node, frame).await,
            // Remote computer use ([`remote_cua`]): a call of a thread this
            // link runs, a cancel of one, a machine's answer, and what a
            // machine says in a calling thread's list.
            NodeFrame::CuaRpcReq(req) => self.remote_cua_take_req(node, req),
            NodeFrame::CuaRpcCancel(cancel) => self.remote_cua_cancel(node, &cancel),
            NodeFrame::CuaRpcReply(reply) => self.remote_cua_reply(node, reply),
            NodeFrame::CuaEntry(entry) => self.remote_cua_entry(node, entry),
            // The hub's MCP servers ([`crate::mcp_proxy`]): a message of a
            // thread this place runs for a server hosted elsewhere, a cancel
            // of one, a session ended; a host's answer, its server's own
            // message and what it found trying a server. Nothing of it from
            // a node or link that did not say it takes them.
            NodeFrame::McpProxyReq(req) => {
                if let Some(mcp) = self.mcp.get().filter(|mcp| mcp.speaks(node)) {
                    mcp.take_req(node, req);
                }
            }
            NodeFrame::McpProxyCancel(cancel) => {
                if let Some(mcp) = self.mcp.get().filter(|mcp| mcp.speaks(node)) {
                    mcp.take_cancel(node, &cancel);
                }
            }
            NodeFrame::McpProxyClose(close) => {
                if let Some(mcp) = self.mcp.get().filter(|mcp| mcp.speaks(node)) {
                    mcp.take_close(node, close);
                }
            }
            NodeFrame::McpProxyReply(reply) => {
                if let Some(mcp) = self.mcp.get() {
                    mcp.take_reply(node, reply);
                }
            }
            NodeFrame::McpProxyServerNotice(notice) => {
                if let Some(mcp) = self.mcp.get() {
                    mcp.take_notice(node, notice);
                }
            }
            NodeFrame::McpTestResult(result) => {
                if let Some(mcp) = self.mcp.get() {
                    mcp.take_test_result(node, result);
                }
            }
            NodeFrame::Carries(carries) => {
                // Kept only while the connection that said it is the node's
                // still, under the lock a newer one is put and shown under:
                // what that one carries is never written over by an older
                // one's word read late.
                {
                    let _noting = self.noting.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    if conn.is_some_and(|conn| self.outbox.connection(node) != Some(conn)) {
                        return None;
                    }
                    self.with_now(node, |now| now.carries = carries.clone());
                    self.files.note_carries(node, &carries);
                    // A sandbox's link is never ordered to install a harness:
                    // it installs what a turn needs as the turn starts.
                    if self.outbox.is_sandbox_link(node) {
                        return None;
                    }
                    self.settings.carried(node, carries);
                }
                self.settings.send_orders(&self.outbox, node, conn);
            }
            NodeFrame::Context(frame) => {
                // Only of a thread this node holds.
                if self.transcripts.view(&frame.thread).is_some_and(|view| view.held_by(node)) {
                    self.transcripts.set(&frame.thread, Meta::Context { used: frame.used, limit: frame.limit });
                }
            }
            // What the node holds for a running turn, and what it ended
            // after a stop, are shown with the thread.
            // What it hands back ([`HeldFrame::returned`]) is the runner's
            // to take or refuse ([`crate::runner::Msg::HeldReturned`]), at
            // most so many a frame: from a node the hub sent it to, or that
            // holds the thread or ran its last turn (`host`), so a thread
            // that moved since is still handed back what its last node held.
            // A sandbox's link never gets here for a thread it does not run
            // (`link_scope` dropped the frame whole above). It is no longer
            // shown held.
            NodeFrame::Held(mut frame) => {
                let returned = std::mem::take(&mut frame.returned);
                let view = self.transcripts.view(&frame.thread);
                let holds = view.as_ref().is_some_and(|view| view.held_by(node));
                let ran_last = view.as_ref().and_then(|view| view.prev_host()).is_some_and(|host| matches!(&host, Host::Node(h) | Host::Sandbox(h) if h == node));
                if holds {
                    let messages = frame.messages.into_iter().filter(|id| !returned.iter().any(|back| &back.id == id)).collect();
                    self.transcripts.set(&frame.thread, Meta::Held(messages));
                }
                if !returned.is_empty() {
                    let messages: Vec<_> = returned.into_iter().take(crate::runner::MOST_RETURNED_PER_FRAME).collect();
                    let _ = self.runner.send(Msg::HeldReturned { node: node.clone(), thread: frame.thread, messages, host: holds || ran_last });
                }
            }
            NodeFrame::Ended(frame) => {
                if self.transcripts.view(&frame.thread).is_some_and(|view| view.held_by(node)) {
                    self.transcripts.set(&frame.thread, Meta::Stopped { what: frame.what, processes: frame.processes });
                }
            }
            // A Codex Security scan a turn sealed: its artifacts become the
            // thread's Deliverables, from the node that runs it alone.
            NodeFrame::CodexSecurityScan(frame) => {
                if self.transcripts.view(&frame.thread).is_some_and(|view| view.held_by(node)) {
                    self.codex_security_scan(node, frame);
                }
            }
            NodeFrame::HelperWithdrawn(frame) => {
                let _ = self.runner.send(Msg::HelperWithdrawn { node: node.clone(), frame });
            }
            // An OS permission the machine lacks or waits on (a macOS
            // privacy prompt nobody is there to answer): put to the owner,
            // once, and withdrawn as the machine says it is resolved.
            NodeFrame::PermissionBlocked(alert) => self.permission_blocked(node, alert),
            // What a machine's folder holds: only from one whose connection
            // speaks of it (a sandbox's link is passed over above).
            NodeFrame::Storage(report) => {
                if self.speaks_storage(node) {
                    self.storage_reported(node, report);
                }
            }
            // How a Mac's Spotlight exclusions stand: the same.
            NodeFrame::Spotlight(report) => {
                if self.now.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).is_some_and(|now| now.features.iter().any(|f| f == pill_proto::spotlight::NODE_SPOTLIGHT_EXCLUSIONS_FEATURE)) {
                    self.spotlight_reported(node, conn, report);
                }
            }
            // A standalone terminal's answer, or its live output for the
            // lines that watch it: kept nowhere ([`crate::terminals`]).
            NodeFrame::Terminal(frame) => self.files.terminals().from_node(node, frame),
            // A thread's harness calls one of the hub's tools.
            // None once the hub is gone: this connection goes with it.
            NodeFrame::ToolCall(frame) => {
                if let Some(tools) = self.tools.upgrade() {
                    tools.call(node.clone(), frame);
                }
            }
            // A call the node no longer waits for: a read, or a call not
            // started, is stopped, and what it waits on with it (a Memory
            // answer, stopped on its node); a command that started is let
            // finish ([`Tools::cancel`]).
            NodeFrame::CancelToolCall(cancel) => {
                if let Some(tools) = self.tools.upgrade() {
                    tools.cancel(node, &cancel);
                }
            }
            // Past sessions: how a folder stands goes into the record; the
            // rows go into the hub's own store; a page goes to whoever
            // opened the session.
            NodeFrame::SourceState(frame) => {
                if let Some(conn) = conn {
                    let _ = self.runner.send(Msg::SourceState { node: node.clone(), conn, frame });
                }
            }
            NodeFrame::Sessions(mut frame) => {
                // Memory indexes what a session's calls were given: never a
                // secret an agent kept.
                frame.bodies.iter_mut().flatten().flat_map(|body| &mut body.entries).for_each(crate::sealed_args::seal_past);
                let (past, on, source) = (self.past.clone(), node.clone(), frame.source.clone());
                match tokio::task::spawn_blocking(move || past.take(&on, &frame)).await {
                    Ok(Ok(taken)) => {
                        if taken.written > 0 || taken.ingested > 0 || taken.unreadable > 0 {
                            let _ = self.runner.send(Msg::SourceIngested { node: node.clone(), source });
                        }
                    }
                    Ok(Err(err)) => eprintln!("pill-hub: past sessions from a node could not be kept: {err}"),
                    Err(err) => eprintln!("pill-hub: past sessions from a node could not be kept: {err}"),
                }
            }
            NodeFrame::SessionPage(mut page) => {
                page.entries.iter_mut().for_each(crate::sealed_args::seal_past);
                self.past.page(node, page)
            }
            // Usage read from transcripts: kept once, and the node told the
            // last batch held, so it lets go of it.
            NodeFrame::Usage(frame) => self.take_usage(node, frame, self.outbox.is_sandbox_link(node)).await,
            // What setup reads: the harnesses on the node's machine, and
            // how an install goes. Kept for clients to ask.
            NodeFrame::Found(frame) => self.setup.found(node, frame),
            // The models a harness signed in on the node's own machine
            // lists, kept as the workspace's models.
            NodeFrame::HarnessModels(frame) => self.harness_models_listed(node, frame),
            NodeFrame::Installing(frame) => self.setup.installing(node, frame),
            // Answers to a client's files request, to the client waiting.
            frame @ (NodeFrame::FolderPage(_) | NodeFrame::FilePiece(_) | NodeFrame::Changes(_) | NodeFrame::Rewind(_) | NodeFrame::Forge(_) | NodeFrame::ConnectionChecked(_) | NodeFrame::VaultCardFilled(_) | NodeFrame::VaultLoginFilled(_) | NodeFrame::VaultSyncProbed(_) | NodeFrame::VaultSyncBatch(_) | NodeFrame::VaultSyncPushed(_) | NodeFrame::VaultSyncJitFetched(_) | NodeFrame::VolumesPage(_) | NodeFrame::FilesFound(_) | NodeFrame::RecentFilesPage(_) | NodeFrame::HarnessSignInState(_) | NodeFrame::HarnessUpdatesState(_) | NodeFrame::FileRevealed(_) | NodeFrame::ReaderRunResult(_) | NodeFrame::IntegrationAnswer(_) | NodeFrame::PageActionResult(_)) => self.files.answered(node, frame),
            // Answers to a save of a file on a node (`crate::file_write`), to the save waiting.
            frame @ (NodeFrame::FileStatResult(_) | NodeFrame::FileStageResult(_) | NodeFrame::FileCommitResult(_) | NodeFrame::FileHistoryResult(_) | NodeFrame::FileRestoreResult(_) | NodeFrame::FileStagesAborted(_) | NodeFrame::FileEditResult(_) | NodeFrame::FileMkdirResult(_) | NodeFrame::FileMoveResult(_) | NodeFrame::FileDeleteResult(_)) => self.files.answered(node, frame),
            // A node's own skill folders, to the read that asked
            // (`node.detect_local_skills`): never from a sandbox's link.
            frame @ NodeFrame::LocalSkillsDetected(_) => self.files.answered(node, frame),
            // Answers to a branch handoff's orders (`crate::git_handoff`), to the call waiting.
            frame @ (NodeFrame::GitBundleExported(_) | NodeFrame::GitBundlePiece(_) | NodeFrame::GitBundleBaseChecked(_) | NodeFrame::GitBundleStaged(_) | NodeFrame::GitBundleApplied(_) | NodeFrame::GitCheckpointBranchesResult(_)) => self.files.answered(node, frame),
            NodeFrame::HarnessAnswer(answer) => self.asks.answered(node, answer),
            // A sign-in's return, or how its listener stands: taken only for
            // an order this very node was given (`crate::oauth_capture`).
            // What came of one handed to a program: only for its own.
            frame @ (NodeFrame::OauthCaptureState(_) | NodeFrame::OauthCaptureCaught(_) | NodeFrame::OauthCaptureDelivered(_)) => {
                if let Some(way) = self.skills.get().and_then(|(way, _)| way.upgrade()) {
                    crate::oauth_capture::heard(&way, node, frame);
                }
            }
            // What a job printed, that it started or ended.
            NodeFrame::JobOut(frame) => {
                if let Some(jobs) = self.files.jobs().cloned() {
                    jobs.out(node, frame).await;
                }
            }
            // Matches of a search an agent asked for (`files.grep`), to the
            // one waiting; a client's own searches are not the hub's yet.
            NodeFrame::SearchFound(found) => self.files.search_found(node, found),
            // A harness's own sign-in on a node: every account goes through
            // the hub now, and no sign-in is done on a node, so what an older
            // node still sends of one is let be.
            NodeFrame::SignInLink(_) | NodeFrame::SignInEnded(_) => {}
            NodeFrame::Hello(_) => {}
            // The gateway tunnel is a cloud thread sandbox's, on its own
            // link (`hub::gateway_tunnel`). A paired node that sends a
            // request anyway is told no at once, never left waiting.
            NodeFrame::GatewayHttpReq(req) => {
                let error = Some("this hub carries gateway requests only for cloud thread sandboxes".to_owned());
                self.outbox.send(node, &HubFrame::GatewayHttpEnd(pill_proto::sandbox_tunnel::GatewayHttpEnd { req_id: req.req_id, error }));
            }
            NodeFrame::GatewayHttpReqChunk(_) | NodeFrame::GatewayHttpReqEnd(_) | NodeFrame::GatewayHttpCancel(_) => {}
            NodeFrame::ReadAttachment(req) => self.read_attachment(node, req),
            NodeFrame::ReadSkillBlob(req) => self.read_skill_blob(node, req),
            NodeFrame::ReadSkillBundle(req) => self.read_skill_bundle(node, req),
            // Routines' scripts on a node: what its watchers print, how
            // they stand, and how a gate or script ran. Taken only from the
            // node each was sent to (`crate::routines`).
            NodeFrame::RoutineWatchEvent(frame) => {
                // What the hub runs by itself is never a node's to speak of,
                // whatever id one was paired under.
                if let Some(routines) = self.routines.get().filter(|_| !crate::integrations::runs_in_hub(node)) {
                    let _ = routines.send(crate::routines::Msg::WatchEvent(node.clone(), frame));
                }
            }
            NodeFrame::RoutineWatchState(frame) => {
                if let Some(routines) = self.routines.get().filter(|_| !crate::integrations::runs_in_hub(node)) {
                    let _ = routines.send(crate::routines::Msg::WatchState(node.clone(), frame));
                }
            }
            NodeFrame::RoutineScriptResult(frame) => {
                if let Some(routines) = self.routines.get() {
                    let _ = routines.send(crate::routines::Msg::ScriptResult(node.clone(), frame));
                }
            }
            // A frame of a kind a newer node knows and this hub does not:
            // said the first time a node sends one, counted, and ignored.
            NodeFrame::Unknown => {
                let mut first = false;
                self.with_now(node, |now| {
                    now.unknown_frames += 1;
                    first = now.unknown_frames == 1;
                });
                if first {
                    eprintln!("pill-hub: node {node} sent a frame of a kind this hub does not know; such frames are ignored");
                }
            }
        }
        None
    }
}

/// How long after the hub starts it tells the record to keep a harness's
/// models no node lists yet (`keep_unlisted`): its nodes dial again one by
/// one after a restart, and a model only a node not back yet lists is never
/// removed and added again meanwhile. Past it, the next list of any node
/// removes what none lists.
pub const HARNESS_MODELS_SETTLE_MS: Millis = 10 * 60 * 1000;

/// How long a node's list of a harness's models counts with no newer one
/// from it. A node that can still list them sends its list again every few
/// hours and each time it connects, so one this old is of a node that is
/// gone, or whose harness is signed out, removed or no longer says: kept, it
/// would hold the harness to models it may no longer have.
pub const HARNESS_MODELS_KEPT_MS: Millis = 7 * 24 * 60 * 60 * 1000;

/// How often lists past [`HARNESS_MODELS_KEPT_MS`] are looked for.
pub const HARNESS_MODELS_SWEEP: Duration = Duration::from_secs(60 * 60);

/// Every paired node's latest list of each harness's models, and the
/// harnesses whose union the record has not been told yet: one entry for
/// each node and harness, whatever the node sends, so it never grows with
/// the lists sent. A node that goes away keeps its list here for
/// [`HARNESS_MODELS_KEPT_MS`], the hub's restarts included
/// ([`HarnessLists::keep_at`]): a brief drop never takes its models away.
pub(crate) struct HarnessLists {
    state: Mutex<ListsNow>,
    wake: tokio::sync::Notify,
    /// When the hub started, by its clock.
    since: Millis,
    settle: AtomicI64,
    /// The file they are kept in; none: in memory alone.
    file: std::sync::OnceLock<std::path::PathBuf>,
}

/// One node's list of one harness's models, and when it came.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
struct NodeList {
    at: Millis,
    models: Vec<pill_proto::wire::DiscoveredHarnessModel>,
}

/// Lists by harness, then node.
type ListsByHarness = std::collections::BTreeMap<String, std::collections::BTreeMap<String, NodeList>>;

/// What the file holds ([`HarnessLists::keep_at`]).
#[derive(serde::Serialize, serde::Deserialize)]
struct ListsKept {
    began: Millis,
    lists: ListsByHarness,
    #[serde(default)]
    owed: std::collections::BTreeSet<String>,
}

struct ListsNow {
    lists: ListsByHarness,
    dirty: std::collections::BTreeSet<String>,
    /// The harnesses whose models gone from the lists the record may still
    /// hold: told while the hub settles (`keep_unlisted`), of a node whose
    /// access was taken away, or in a write that failed. Each is told whole
    /// once the hub has settled. Kept in the file, so a hub that stops
    /// before then still says it.
    owed: std::collections::BTreeSet<String>,
    /// Since when lists are kept: no harness is said to be listed by no node
    /// before [`HARNESS_MODELS_KEPT_MS`] of it, in which every node had time
    /// to say otherwise.
    began: Millis,
    /// The last sweep, and since when the hub has run with no long gap
    /// between two: one means its machine slept, its nodes with it maybe, and
    /// they have as long to come back as after a start.
    swept: Millis,
    awake: Millis,
    /// The harnesses listed by no node since one last did, as the record is
    /// told: each a week unlisted, or whose last list went with its node's
    /// access.
    none: std::collections::BTreeSet<String>,
    /// The nodes whose access was taken away since the hub started: a list of
    /// one still on its way as it was is never taken. For good, as no node is
    /// paired again under its id.
    revoked: std::collections::HashSet<String>,
    /// The file is behind.
    unsaved: bool,
}

/// The one writer of [`HarnessLists`], ended as this is dropped: it holds the
/// record, and would keep it open for good behind a hub that is gone.
struct ListsWriter(tokio::task::AbortHandle);

impl Drop for ListsWriter {
    fn drop(&mut self) {
        self.0.abort();
    }
}

impl HarnessLists {
    fn new(since: Millis) -> HarnessLists {
        let state = ListsNow { lists: Default::default(), dirty: Default::default(), owed: Default::default(), began: since, swept: since, awake: since, none: Default::default(), revoked: Default::default(), unsaved: false };
        HarnessLists { state: Mutex::new(state), wake: tokio::sync::Notify::new(), since, settle: AtomicI64::new(HARNESS_MODELS_SETTLE_MS), file: std::sync::OnceLock::new() }
    }

    fn held(&self) -> std::sync::MutexGuard<'_, ListsNow> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Kept in the file at `path` from now on, with the lists it holds taken
    /// up. One that is not there, or does not read, begins now. No time in it
    /// is taken as later than now.
    fn keep_at(&self, path: std::path::PathBuf) {
        let kept = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice::<ListsKept>(&bytes).map_err(|err| err.to_string()).map(Some),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(err.to_string()),
        };
        let kept = kept.unwrap_or_else(|err| {
            eprintln!("pill-hub: the harness models kept at {} could not be read, and are listed anew: {err}", path.display());
            None
        });
        {
            let mut state = self.held();
            match kept {
                Some(kept) => {
                    state.began = kept.began.min(self.since);
                    for (harness, nodes) in kept.lists.into_iter().filter(|(harness, _)| pill_proto::api::discovers_models_on_nodes(harness)) {
                        let mine = state.lists.entry(harness).or_default();
                        for (node, list) in nodes {
                            mine.entry(node).or_insert(NodeList { at: list.at.min(self.since), ..list });
                        }
                    }
                    for harness in kept.owed.into_iter().filter(|harness| pill_proto::api::discovers_models_on_nodes(harness)) {
                        if !state.lists.contains_key(&harness) {
                            state.none.insert(harness.clone());
                        }
                        state.owed.insert(harness);
                    }
                }
                None => state.unsaved = true,
            }
        }
        let _ = self.file.set(path);
        self.save();
    }

    /// Writes the file where it is behind, waiting for the disk: never on
    /// the runtime's own threads once the hub runs. By one caller at a time:
    /// the start, then the writer, which waits for each to end.
    fn save(&self) {
        let Some(path) = self.file.get() else { return };
        let bytes = {
            let mut state = self.held();
            if !std::mem::take(&mut state.unsaved) {
                return;
            }
            serde_json::to_vec(&ListsKept { began: state.began, lists: state.lists.clone(), owed: state.owed.clone() })
        };
        let written = bytes.map_err(std::io::Error::other).and_then(|bytes| crate::sandboxes::write_whole(path, &bytes));
        if let Err(err) = written {
            eprintln!("pill-hub: the harness models nodes list could not be kept at {}: {err}", path.display());
            self.held().unsaved = true;
        }
    }

    /// `node`'s latest list of `harness`'s models, come at `now`, at most
    /// [`pill_proto::catalog::CATALOG_MOST`] of them, in place of its last.
    /// Nothing from a node that lost its access: its connection may be read
    /// for a moment after ([`HarnessLists::forget`]).
    fn put(&self, node: &NodeId, harness: &str, mut models: Vec<pill_proto::wire::DiscoveredHarnessModel>, now: Millis) {
        models.truncate(pill_proto::catalog::CATALOG_MOST);
        let mut state = self.held();
        if state.revoked.contains(node.as_str()) {
            return;
        }
        state.lists.entry(harness.to_owned()).or_default().insert(node.to_string(), NodeList { at: now, models });
        state.none.remove(harness);
        state.dirty.insert(harness.to_owned());
        state.unsaved = true;
        drop(state);
        self.wake.notify_one();
    }

    /// Every list of `node`'s let go of, and none taken from it any more: its
    /// access was taken away.
    fn forget(&self, node: &NodeId) {
        self.held().revoked.insert(node.to_string());
        self.take_away(|of| of == node.as_str());
    }

    /// Every list let go of but those of `machines`, the nodes that may list
    /// one: a hub that stopped before the file said a node lost its access
    /// took its lists up again as it started.
    fn keep_only(&self, machines: &std::collections::HashSet<NodeId>) {
        self.take_away(|of| !NodeId::parse(of).is_ok_and(|of| machines.contains(&of)));
    }

    /// Every list of the nodes `gone` says lost their access let go of, and
    /// the record owed that at once, that no node lists a harness any more
    /// too: unlike a node only away, none of these comes back to list it.
    fn take_away(&self, gone: impl Fn(&str) -> bool) {
        let mut state = self.held();
        for harness in self.let_go(&mut state, |node, _| gone(node)) {
            if !state.lists.contains_key(&harness) {
                state.none.insert(harness.clone());
                state.dirty.insert(harness.clone());
            }
            state.owed.insert(harness);
        }
        drop(state);
        self.wake.notify_one();
    }

    /// Each list that `gone` says so of let go of, and the record owed what
    /// the harness's others list. Gives the harnesses that had one. Nothing
    /// is owed here where none is left: that is the caller's to say.
    fn let_go(&self, state: &mut ListsNow, gone: impl Fn(&str, &NodeList) -> bool) -> Vec<String> {
        let mut changed = Vec::new();
        for (harness, nodes) in &mut state.lists {
            let before = nodes.len();
            nodes.retain(|node, list| !gone(node, list));
            if nodes.len() != before {
                changed.push(harness.clone());
                state.unsaved = true;
                if !nodes.is_empty() {
                    state.dirty.insert(harness.clone());
                }
            }
        }
        state.lists.retain(|_, nodes| !nodes.is_empty());
        changed
    }

    /// How long until the hub has settled, at `now`; none once it has.
    fn settles_in(&self, now: Millis) -> Option<Millis> {
        let left = self.settle.load(Ordering::Acquire) - now.saturating_sub(self.since);
        (left > 0).then_some(left)
    }

    /// The next harness to tell the record of, at `now`: its nodes' lists as
    /// one, or that none lists it. Until the hub has settled, what is not
    /// listed is kept (its nodes may be on their way back), and that none
    /// lists one waits: both are owed until then.
    fn next(&self, now: Millis) -> Option<pill_proto::command::HarnessModelsDiscovered> {
        let settling = self.settles_in(now).is_some();
        let mut state = self.held();
        while let Some(harness) = state.dirty.pop_first() {
            let lists = state.lists.get(&harness).into_iter().flatten().map(|(node, list)| (node.clone(), list.models.clone())).collect();
            let (models, none_listed) = (harness_models_union(&lists), state.none.contains(&harness));
            let was_owed = if settling { !state.owed.insert(harness.clone()) } else { state.owed.remove(&harness) };
            state.unsaved |= was_owed != settling;
            let waits = none_listed && settling;
            if waits || !none_listed && models.is_empty() {
                continue;
            }
            return Some(pill_proto::command::HarnessModelsDiscovered { harness, models, keep_unlisted: settling, none_listed });
        }
        None
    }

    /// Lets go of each list [`HARNESS_MODELS_KEPT_MS`] old at `now`, and has
    /// the record told of each harness no node has listed for as long, once
    /// until one does. Nothing until the hub has run for the settle time
    /// since it started, or since its machine woke: its nodes may only be on
    /// their way back.
    fn sweep(&self, now: Millis) {
        let mut state = self.held();
        let slept = now.saturating_sub(state.swept) > 2 * HARNESS_MODELS_SWEEP.as_millis() as Millis;
        state.swept = now;
        if slept {
            state.awake = now;
        }
        if now.saturating_sub(state.awake) < self.settle.load(Ordering::Acquire) {
            return;
        }
        self.let_go(&mut state, |_, list| now.saturating_sub(list.at) >= HARNESS_MODELS_KEPT_MS);
        if now.saturating_sub(state.began) >= HARNESS_MODELS_KEPT_MS {
            for harness in pill_proto::api::NODE_MODEL_DISCOVERY_HARNESSES {
                if !state.lists.contains_key(*harness) && state.none.insert((*harness).to_owned()) {
                    state.dirty.insert((*harness).to_owned());
                }
            }
        }
        drop(state);
        self.wake.notify_one();
    }

    /// The writer: each harness whose lists changed told to the record as
    /// their union (or that no node lists any), under an id of its own across
    /// the hub's restarts (a command id the record has seen is answered from
    /// its note, never applied again), then the file kept up. What is owed
    /// ([`ListsNow::owed`]) is told again once the hub has settled, at once
    /// where that was while the writer was busy, and what the record did not
    /// take at the next word of any list, or sweep.
    async fn write(self: Arc<Self>, record: &crate::record::Record, clock: &dyn Clock) {
        /// The longest wait for the hub to settle before its clock is read
        /// again: it may be set, and its machine may sleep.
        const LOOK_AGAIN: Duration = Duration::from_secs(60);
        let start = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or_default();
        let mut seq: u64 = 0;
        // Whether what is owed was queued since the hub settled: until it
        // was, a hub found settled is not waited on.
        let mut settled = false;
        loop {
            match self.settles_in(clock.now()) {
                Some(left) if !self.held().owed.is_empty() => {
                    let _ = tokio::time::timeout(Duration::from_millis(left as u64).min(LOOK_AGAIN), self.wake.notified()).await;
                }
                None if !settled => {}
                _ => self.wake.notified().await,
            }
            settled = self.settles_in(clock.now()).is_none();
            if settled {
                let mut state = self.held();
                let owed = state.owed.clone();
                state.dirty.extend(owed);
            }
            while let Some(listed) = self.next(clock.now()) {
                seq += 1;
                let harness = listed.harness.clone();
                let id = format!("harness-models:{harness}:{start}-{seq}");
                if let Err(err) = record.hub(id, pill_proto::Command::HubHarnessModelsDiscovered(listed)).await {
                    eprintln!("pill-hub: the models a node's harness listed were not kept: {err}");
                    let mut state = self.held();
                    state.owed.insert(harness);
                    state.unsaved = true;
                }
            }
            let lists = self.clone();
            if let Err(err) = tokio::task::spawn_blocking(move || lists.save()).await {
                eprintln!("pill-hub: the harness models nodes list could not be kept: {err}");
                self.held().unsaved = true;
            }
        }
    }
}

/// The union of every node's list of one harness's models, the same
/// whatever order the lists came in: nodes in id order, each model where
/// it is first listed; a model more than one lists has every effort and
/// every speed any of them lists, the larger window and output ceiling, the first default
/// effort, and is the default where any says so. The defaults first; at
/// most [`pill_proto::catalog::CATALOG_MOST`].
pub(crate) fn harness_models_union(lists: &std::collections::BTreeMap<String, Vec<pill_proto::wire::DiscoveredHarnessModel>>) -> Vec<pill_proto::wire::DiscoveredHarnessModel> {
    let mut out: Vec<pill_proto::wire::DiscoveredHarnessModel> = Vec::new();
    let mut at: HashMap<String, usize> = HashMap::new();
    for model in lists.values().flatten() {
        let Some(&i) = at.get(&model.id) else {
            at.insert(model.id.clone(), out.len());
            out.push(model.clone());
            continue;
        };
        let kept = &mut out[i];
        kept.efforts = pill_proto::api::known_efforts(kept.efforts.iter().chain(&model.efforts).map(String::as_str));
        kept.speeds = pill_proto::api::known_speeds(kept.speeds.iter().chain(&model.speeds).map(String::as_str));
        kept.is_default |= model.is_default;
        if kept.default_effort.is_none() {
            kept.default_effort.clone_from(&model.default_effort);
        }
        kept.context_window = kept.context_window.max(model.context_window);
        kept.max_output_tokens = kept.max_output_tokens.max(model.max_output_tokens);
    }
    out.sort_by_key(|model| !model.is_default);
    out.truncate(pill_proto::catalog::CATALOG_MOST);
    out
}

/// A sealed scan as `node` sent it of its thread (Codex Security's, with
/// `work` its work folder in the record, and `scheduled` whether a routine
/// started the turn, as the record says; the node's word is never taken
/// for it): read only from the node's own folder for that thread
/// (`…/threads/<thread>/codex-security-out/<run>`) or Codex Security's
/// home's (`…/out/<thread>/<run>`), and never from inside the work folder
/// it scans, however its path ends ([`crate::codex_security::within`]).
pub(crate) fn sealed_scan_of(frame: &pill_proto::wire::CodexSecurityScanFrame, work: Option<&str>, scheduled: bool) -> Result<crate::codex_security::SealedScan, String> {
    use crate::codex_security::{within, ScanAt, ScanFile, ScanStatus, SealedScan};
    // With no work folder in the record, the thread works in the node's
    // folder of its own for it (`…/threads/<thread>`), so a scan there would
    // be inside what it scans: only Codex Security's home's is its own.
    let own_folder = || {
        let dir = frame.dir.replace('\\', "/");
        let parts: Vec<&str> = dir.split('/').collect();
        parts.windows(2).any(|pair| pair[0] == "threads" && pair[1] == frame.thread.as_str())
    };
    let inside = match work {
        Some(work) => within(&frame.dir, work),
        None => own_folder(),
    };
    if inside {
        return Err("A scan's results are never kept inside the folder it scans.".to_owned());
    }
    let status = ScanStatus::parse(&frame.status).ok_or_else(|| "That is not how a scan ends.".to_owned())?;
    let files: Vec<ScanFile> = frame.files.iter().map(|f| ScanFile { path: f.path.clone(), sha256: f.sha256.clone(), bytes: f.bytes }).collect();
    let at = ScanAt { dir: &frame.dir, thread: &frame.thread, thread_folder: None, run_id: &frame.run_id };
    SealedScan::read_counted(at, status, &files, frame.counts.map(Into::into).unwrap_or_default(), scheduled)
}

/// The thread a frame from a sandbox's link speaks for, when it speaks for
/// one: the link must run it ([`Inner::take_frame`]). A helper it asks to
/// start, or let go of, is asked for by its parent, which the link must
/// run; an acknowledgement names its thread in its id.
fn link_scope(frame: &NodeFrame) -> Option<ThreadId> {
    let thread = match frame {
        NodeFrame::Entry(piece) => &piece.thread,
        NodeFrame::State(frame) => &frame.thread,
        NodeFrame::Helper(frame) => &frame.parent,
        NodeFrame::AskerCheck(frame) => &frame.parent,
        NodeFrame::HelperWithdrawn(frame) => &frame.parent,
        NodeFrame::Quiet(frame) => &frame.thread,
        NodeFrame::Context(frame) => &frame.thread,
        NodeFrame::Held(frame) => &frame.thread,
        NodeFrame::Ended(frame) => &frame.thread,
        NodeFrame::CodexSecurityScan(frame) => &frame.thread,
        NodeFrame::ToolCall(frame) => &frame.thread,
        NodeFrame::CancelToolCall(frame) => &frame.thread,
        NodeFrame::CuaRpcReq(req) => &req.thread,
        NodeFrame::CuaRpcCancel(cancel) => &cancel.thread,
        NodeFrame::McpProxyReq(req) => &req.thread,
        NodeFrame::McpProxyCancel(cancel) => &cancel.thread,
        NodeFrame::McpProxyClose(close) => &close.thread,
        NodeFrame::ReadAttachment(req) => &req.thread,
        NodeFrame::SlotDrained(frame) => &frame.thread,
        NodeFrame::PreviewsMade(frame) => &frame.thread,
        NodeFrame::VerificationRequired(frame) => &frame.thread,
        NodeFrame::Applied(applied) => return applied.id.split(':').nth(1).and_then(|t| ThreadId::parse(t).ok()),
        _ => return None,
    };
    Some(thread.clone())
}

/// A sandbox's link turned away before its welcome: whoever waits hears why.
fn refused(welcomed: tokio::sync::oneshot::Sender<Result<String, String>>, why: String) -> String {
    let _ = welcomed.send(Err(why.clone()));
    why
}

/// The threads whose turns a node says are live in its hello, by their
/// ids: `live`, whose items are the node's turns (`{thread, turn, running}`)
/// or bare thread ids. None from a node that does not say.
fn live_of(hello: &str) -> Option<Vec<ThreadId>> {
    let hello: serde_json::Value = serde_json::from_str(hello).ok()?;
    let live = hello.get("live")?.as_array()?;
    Some(
        live.iter()
            .filter_map(|item| item.get("thread").unwrap_or(item).as_str().and_then(|id| ThreadId::parse(id).ok()))
            .collect(),
    )
}

/// A node that holds no list under a hash this connection sent it (it
/// could not keep it, or let it go) says so: from then on this connection
/// gives each thread that list whole ([`HubFrame::Tools`]), as to a node
/// without lists by hash, so a list the node cannot keep is never sent round
/// again. The thread's tools are sent again by the runner, which marks them
/// as the node's only when they are applied.
fn forget_missing_catalog(sent: &Mutex<Catalogs>, applied: &pill_proto::wire::Applied) {
    if applied.ok {
        return;
    }
    if let Some(hash) = applied.error.as_deref().and_then(|error| error.strip_prefix(TOOL_CATALOG_MISSING)) {
        let hash = hash.trim();
        let mut sent = sent.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        sent.sent.remove(hash);
        sent.whole.insert(hash.to_owned());
    }
}

/// The record command id of a node's `n`th Isolated VM or computer-use
/// report since this hub started (`what` says which): the node, the count,
/// and this process's nonce ([`crate::files::process_nonce`]). Never the
/// process id: a hub started again under the same PID (PID 1 in a
/// container, a boot-time service) would repeat an earlier hub's ids, which
/// the record keeps for weeks and refuses with another payload
/// (`Rejected::IdReused`), so the node's state would stay stale.
fn report_id(what: &str, node: &NodeId, n: u64, nonce: &str) -> String {
    format!("{what}:{node}:{n}:{nonce}")
}

/// A turn's end that failed on a leased account, and what its error says of
/// that account ([`Inner::failed_lease`]).
struct FailedLease<'a> {
    grant: &'a pill_proto::wire::TurnGrant,
    error: &'a str,
    outcome: crate::grant_broker::Outcome,
}

/// The leased grant a turn's end says it ran on, where it says one: what a
/// node is learnt to say its grants from ([`crate::grants::Grants::note_turn_grant`]).
/// Never a turn's start: its failure is blamed from its end.
fn grant_said_at_end(turn: Option<&pill_proto::wire::TurnMark>) -> Option<&pill_proto::wire::TurnGrant> {
    match turn? {
        pill_proto::wire::TurnMark::Ended { grant: Some(grant), .. } => Some(grant),
        _ => None,
    }
}

/// Tests only: where a node's connection stops once let in, before anything
/// its hello says is kept; where one (a node's or a sandbox's link) does once
/// its hello is taken, before its welcome is sent; where a welcomed one does
/// before its line is put; and where what links may drive does once read
/// from the record ([`Outbox::pause_at`]): the next one alone.
#[cfg(test)]
const BEFORE_REPORTS: &str = "let in, before what its hello says of its machine is kept";
#[cfg(test)]
const BEFORE_WELCOME: &str = "its hello taken, before its welcome";
#[cfg(test)]
const BEFORE_PUT: &str = "welcomed, before its line is put";
#[cfg(test)]
const CUA_TARGETS_READ: &str = "cua targets read";

/// What is noted of a node or a sandbox's link with its line, before the
/// line is routable ([`Inner::note_and_put`]).
struct Noted<'a> {
    /// The system a paired node's hello said it runs on, none said as an
    /// empty one. `None` for a sandbox's link: nothing is noted of its own.
    os: Option<&'a str>,
    /// The features its hello said.
    features: &'a [String],
    /// Whether it runs in a cloud sandbox: a node's own word, never one on
    /// whether it is Agent-Managed.
    sandbox: bool,
    /// A paired node's row as the record has it, or why it could not be
    /// read: whether it is an Agent-Managed server ([`welcome_mark`]).
    /// `None` for a sandbox's link the hub dialled, and with no record to
    /// read: not one.
    row: Option<Result<Option<pill_proto::Node>, String>>,
}

/// Whose a node is as it is welcomed, from its row (`read`) and the mark it
/// had before (`previous`; `None`: nothing known of it): as its row says
/// when it is read. A read that failed changes nothing known: a machine
/// stays one and a server its project's; a node nothing is known of is
/// Agent-Managed, of no project, so a server is never let among the
/// machines for files, name matching or model lists by one. With no row at
/// all, nothing says it is a machine (still): a server keeps its project,
/// and any other is Agent-Managed, of no project.
pub(crate) fn welcome_mark(previous: Option<ManagedMark>, read: Result<Option<pill_proto::Node>, String>) -> ManagedMark {
    match (read, previous) {
        (Ok(Some(row)), _) => row.agent_managed.map_or(ManagedMark::Machine, |managed| ManagedMark::AgentManaged(managed.owner_project)),
        (Err(_), Some(known)) => known,
        (Ok(None), Some(ManagedMark::AgentManaged(project))) => ManagedMark::AgentManaged(project),
        (Ok(None) | Err(_), _) => ManagedMark::AgentManaged(None),
    }
}

#[cfg(test)]
mod vault_wipe_tests {
    use super::{wipe_vault_text, VAULT_ITEM_TAGS};

    /// Every frame that carries a password manager's items is written over
    /// once taken: a pull's batch, a write-back's answer and a live fetch's
    /// item (VS-1R3); any other frame is left as it is.
    #[test]
    fn a_frame_with_a_managers_items_is_wiped_and_no_other() {
        for tag in VAULT_ITEM_TAGS {
            let mut text = format!(r#"{{"frame":"{tag}","id":"v1","ok":true,"item":{{"password":"hunter2-0123"}}}}"#);
            wipe_vault_text(&mut text);
            assert!(!text.contains("hunter2-0123"), "{tag}: wiped");
        }
        assert!(VAULT_ITEM_TAGS.contains(&"vault_sync_jit_fetched"));
        let mut other = r#"{"frame":"job_out","id":"j1","text":"hunter2-0123"}"#.to_owned();
        wipe_vault_text(&mut other);
        assert!(other.contains("hunter2-0123"), "no other frame");
    }
}

#[cfg(test)]
mod welcome_mark_tests {
    use super::{welcome_mark, ManagedMark};
    use pill_proto::{AgentManagedNode, Node, ProjectId};

    fn row(managed: Option<ProjectId>) -> Node {
        let mut node: Node = serde_json::from_value(serde_json::json!({
            "id": "nod_01JD0000000000000000000001", "name": "web", "public_key": "k", "rev": 1, "created_rev": 1
        }))
        .unwrap_or_else(|err| panic!("a node row: {err}"));
        node.agent_managed = managed.map(|project| AgentManagedNode {
            integration_id: "dev.pill.hetzner-cloud".into(),
            integration_name: "Hetzner Cloud".into(),
            profile_id: "ipf_01JD0000000000000000000001".parse().unwrap(),
            external_id: None,
            label: "web".into(),
            owner_project: Some(project),
            owner_thread: None,
            transport: Default::default(),
            persistent: false,
            host_display: None,
            created_at: 0,
        });
        node
    }

    /// A row read says; one that could not be read changes nothing known,
    /// a machine's mark as well as a server's, and with nothing known the
    /// node is taken as Agent-Managed of no project; no row at all never
    /// says a machine.
    #[test]
    fn a_failed_read_keeps_what_is_known_and_never_makes_a_server_a_machine() {
        use ManagedMark::{AgentManaged, Machine};
        let shop: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
        let server = || AgentManaged(Some(shop.clone()));
        let busy = || Err("busy".to_owned());
        for previous in [None, Some(Machine), Some(server()), Some(AgentManaged(None))] {
            assert_eq!(welcome_mark(previous.clone(), Ok(Some(row(Some(shop.clone()))))), server(), "its row says a server, over {previous:?}");
            assert_eq!(welcome_mark(previous.clone(), Ok(Some(row(None)))), Machine, "its row says a machine, over {previous:?}");
        }
        assert_eq!(welcome_mark(Some(Machine), busy()), Machine, "a known machine stays one");
        assert_eq!(welcome_mark(Some(server()), busy()), server(), "a known server keeps its project");
        assert_eq!(welcome_mark(Some(AgentManaged(None)), busy()), AgentManaged(None));
        assert_eq!(welcome_mark(None, busy()), AgentManaged(None), "unknown: kept apart");
        assert_eq!(welcome_mark(Some(server()), Ok(None)), server(), "no row: a server keeps its project");
        assert_eq!(welcome_mark(Some(Machine), Ok(None)), AgentManaged(None), "no row: nothing says it is a machine still");
        assert_eq!(welcome_mark(None, Ok(None)), AgentManaged(None));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sealed scan a node says of a thread is read from the node's own
    /// folder for it, or Codex Security's home's, alone: never from inside
    /// the work folder it scans, however the path ends; a routine's turn
    /// makes it a scheduled one, by the record's word alone.
    #[test]
    fn a_sealed_scan_is_read_only_from_its_own_threads_folder_outside_the_repo() {
        use pill_proto::wire::{CodexSecurityCounts, CodexSecurityScanFile, CodexSecurityScanFrame};
        let thread = ThreadId::parse("thr_01M9TMJKSQ160JH95HKR810MPF").unwrap();
        let frame = |dir: &str, status: &str| CodexSecurityScanFrame {
            thread: thread.clone(),
            run_id: "run-7".into(),
            dir: dir.into(),
            status: status.into(),
            files: vec![
                CodexSecurityScanFile { path: "report.md".into(), sha256: Some("a".repeat(64)), bytes: Some(9) },
                CodexSecurityScanFile { path: "findings.json".into(), sha256: None, bytes: Some(2) },
            ],
            counts: Some(CodexSecurityCounts { high: 1, ..Default::default() }),
        };
        let own = format!("/data/threads/{thread}/codex-security-out/run-7");
        let scan = sealed_scan_of(&frame(&own, "completed"), Some("/work/repo"), false).expect("the node's folder of its own, outside the repo");
        assert_eq!(scan.dir, own);
        assert_eq!(scan.artifacts[0].file, "report.md");
        assert_eq!(scan.artifacts[0].sha256.as_deref(), Some("a".repeat(64).as_str()));
        assert_eq!(scan.counts.high, 1);
        assert!(!scan.scheduled);
        assert!(sealed_scan_of(&frame(&own, "completed"), Some("/work/repo"), true).unwrap().scheduled, "a routine's turn, as the record says");
        // No work folder in the record: the thread works in the node's own
        // folder for it, so only Codex Security's home's is outside it.
        assert!(sealed_scan_of(&frame(&own, "completed"), None, false).is_err(), "inside the folder it works in");
        let home = format!("/home/me/.pill/homes/codex-security/out/{thread}/run-7");
        assert!(sealed_scan_of(&frame(&home, "completed"), Some("/work/repo"), false).is_ok(), "Codex Security's home's");
        assert!(sealed_scan_of(&frame(&home, "completed"), None, true).is_ok_and(|scan| scan.scheduled), "and with no work folder");
        let beside = format!("/work/repo2/threads/{thread}/codex-security-out/run-7");
        assert!(sealed_scan_of(&frame(&beside, "completed"), Some("/work/repo"), false).is_ok(), "a sibling folder is not inside the repo");
        assert!(sealed_scan_of(&frame(&format!(r"C:\pill\threads\{thread}\codex-security-out\run-7"), "completed"), Some(r"C:\work\repo"), false).is_ok(), "a Windows node's");
        for dir in [
            "/work/repo/codex-security-out/run-7".to_owned(),
            format!("/work/repo/threads/{thread}/codex-security-out/run-7"),
            format!("/work/repo/out/{thread}/run-7"),
            format!("/work/repo/./sub/out/{thread}/run-7"),
            format!(r"C:\work\repo\out\{thread}\run-7"),
        ] {
            let work = if dir.starts_with("C:") { r"C:\work\repo\" } else { "/work/repo/" };
            assert!(sealed_scan_of(&frame(&dir, "completed"), Some(work), false).is_err(), "inside the repo: {dir}");
        }
        for dir in ["/work/other/codex-security-out/run-7", "/data/threads/thr_OTHER/codex-security-out/run-7", "/etc", "relative/codex-security-out/run-7"] {
            assert!(sealed_scan_of(&frame(dir, "completed"), Some("/work/repo"), false).is_err(), "{dir}");
        }
        assert!(sealed_scan_of(&frame(&own, "exploded"), Some("/work/repo"), false).is_err(), "no end known");
        let mut climbing = frame(&own, "completed");
        climbing.run_id = "../run-7".into();
        assert!(sealed_scan_of(&climbing, Some("/work/repo"), false).is_err());
    }

    /// A node's VM and computer-use report ids carry this process's nonce,
    /// never its process id.
    #[test]
    fn report_ids_carry_this_processs_nonce_never_its_pid() {
        let node = NodeId::parse("nod_01JD0000000000000000000001").unwrap();
        let nonce = crate::files::process_nonce();
        for what in ["node-vm", "node-cua"] {
            let id = report_id(what, &node, 1, nonce);
            assert_eq!(id, format!("{what}:{node}:1:{nonce}"));
            assert!(!id.ends_with(&format!(":{}", std::process::id())), "{id}");
        }
    }

    /// A hub started again under the same process id: by PID, its first
    /// VM report took the id of an earlier hub's first, kept by the record,
    /// and was refused as reused, leaving the node's VM state stale. By
    /// nonce, each process's ids are its own, and the report is applied.
    #[tokio::test]
    async fn a_report_after_a_restart_under_the_same_pid_is_applied() {
        use pill_proto::vm::{VmReport, VmSettings};
        let dir = door_tests::scratch("report-after-restart");
        let (record, _owner, node, _transcripts) = door_tests::with_a_node(&dir).await;
        let report = |available: bool| {
            let report = VmReport { available, reason: None, driver: pill_proto::VmDriverKind::VirtualizationFramework, settings: VmSettings::default(), active: Vec::new() };
            pill_proto::Command::HubNodeVmReported(pill_proto::command::NodeVmReported { node: node.clone(), report })
        };
        async fn available(record: &crate::record::Record, node: &NodeId) -> Option<bool> {
            let id = node.clone();
            record.read(move |store| store.find::<pill_proto::Node>(id.as_str())).await.unwrap().unwrap().microvm.map(|vm| vm.available)
        }

        // As it was: both processes PID 1, the second's report refused.
        let by_pid = |n: u64| format!("node-vm:{node}:{n}:1");
        record.hub(by_pid(1), report(true)).await.unwrap();
        let refused = record.hub(by_pid(1), report(false)).await;
        assert!(matches!(refused, Err(pill_proto::Rejected::IdReused { .. })), "{refused:?}");
        assert_eq!(available(&record, &node).await, Some(true), "left stale");

        // By nonce: an earlier process's first report, then this one's.
        let earlier = crate::files::order_nonce();
        let now = crate::files::process_nonce();
        assert_ne!(earlier, now);
        record.hub(report_id("node-vm", &node, 1, &earlier), report(true)).await.unwrap();
        record.hub(report_id("node-vm", &node, 1, now), report(false)).await.expect("applied, not refused as reused");
        assert_eq!(available(&record, &node).await, Some(false));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A barrier's answer vouches only for the connection it was sent on:
    /// one read on a link dialled again since, or on another link, is
    /// dropped, and the barrier still waits; its own connection ending tells
    /// whoever waits at once, and leaves others' alone.
    #[test]
    fn a_barrier_is_answered_only_on_the_link_and_connection_it_was_sent_on() {
        let link = NodeId::parse("nod_01JD0000000000000000000001").unwrap();
        let other = NodeId::parse("nod_01JD0000000000000000000002").unwrap();
        let barriers = Barriers::default();
        let mut rx = barriers.wait("sandbox-revoke:1", &link, 7);
        assert!(!barriers.answer(&link, 8, "sandbox-revoke:1", true), "a connection dialled since");
        assert!(!barriers.answer(&other, 7, "sandbox-revoke:1", true), "another link");
        assert!(rx.try_recv().is_err(), "still waiting");
        assert!(barriers.answer(&link, 7, "sandbox-revoke:1", true));
        assert_eq!(rx.try_recv(), Ok(true));
        assert!(!barriers.answer(&link, 7, "sandbox-revoke:1", true), "answered once; a late one is dropped");

        // Its connection ends: the wait is over, unanswered. Another
        // connection's barrier waits on.
        let mut ended = barriers.wait("sandbox-revoke:2", &link, 7);
        let mut kept = barriers.wait("sandbox-revoke:3", &link, 8);
        barriers.connection_ended(&link, 7);
        assert_eq!(ended.try_recv(), Err(tokio::sync::oneshot::error::TryRecvError::Closed));
        assert!(kept.try_recv().is_err());
        assert!(barriers.answer(&link, 8, "sandbox-revoke:3", false));
        assert_eq!(kept.try_recv(), Ok(false));
        // Called off: never answered.
        let _gone = barriers.wait("sandbox-revoke:4", &link, 8);
        barriers.forget("sandbox-revoke:4");
        assert!(!barriers.answer(&link, 8, "sandbox-revoke:4", true));
    }

    /// A node is dropped for gaps at most so often within the window, over
    /// all its threads; past that it stays up, said once, until the window
    /// has moved on.
    #[test]
    fn a_nodes_drops_for_gaps_are_capped_within_a_window() {
        let mut closes = GapCloses::default();
        let start: Millis = 1_800_000_000_000;
        for n in 0..NODE_GAP_CLOSES_MAX as Millis {
            assert_eq!(closes.ask(start + n * 1000), GapClose::Close, "drop {n}");
        }
        assert_eq!(closes.ask(start + 10_000), GapClose::Held { first: true });
        for n in 0..20 {
            assert_eq!(closes.ask(start + 11_000 + n), GapClose::Held { first: false }, "said once");
        }
        // The first drop leaves the window: one more may be.
        assert_eq!(closes.ask(start + NODE_GAP_WINDOW_MS - 1), GapClose::Held { first: false });
        assert_eq!(closes.ask(start + NODE_GAP_WINDOW_MS), GapClose::Close);
        assert_eq!(closes.ask(start + NODE_GAP_WINDOW_MS), GapClose::Held { first: true }, "said again after a drop");
        // Long after, the whole budget is back.
        let later = start + 10 * NODE_GAP_WINDOW_MS;
        for _ in 0..NODE_GAP_CLOSES_MAX {
            assert_eq!(closes.ask(later), GapClose::Close);
        }
        assert!(matches!(closes.ask(later), GapClose::Held { .. }));
    }

    #[test]
    fn a_hellos_live_turns_are_read_as_turns_or_as_thread_ids() {
        let thread = "thr_01M7RXAANZ2SN60W5G9YW12PZC";
        let turns = format!(r#"{{"frame":"hello","live":[{{"thread":"{thread}","turn":"message-1","running":true}}]}}"#);
        let ids = format!(r#"{{"frame":"hello","live":["{thread}"]}}"#);
        let wanted = Some(vec![ThreadId::parse(thread).unwrap()]);
        assert_eq!(live_of(&turns), wanted);
        assert_eq!(live_of(&ids), wanted);
        assert_eq!(live_of(r#"{"frame":"hello"}"#), None);
    }

    #[test]
    fn what_a_node_says_of_its_machine_is_cut_to_128_characters() {
        assert_eq!(said("  Studio  "), "Studio");
        let long = "é".repeat(300);
        assert_eq!(said(&long).chars().count(), SAID_MAX);
        assert_eq!(said(&format!("{} x", "a".repeat(127))), "a".repeat(127), "no space left at the end of the cut");
    }

    fn tools_frame(thread: &ThreadId, tools: &[&str]) -> String {
        let tools = tools.iter().map(|name| pill_proto::wire::ToolSpec { name: (*name).into(), ..Default::default() }).collect();
        serde_json::to_string(&HubFrame::Tools(pill_proto::wire::ToolsOrder { id: format!("tools:{thread}:d"), thread: thread.clone(), tools })).unwrap()
    }

    fn read(text: &str) -> HubFrame {
        serde_json::from_str(text).unwrap()
    }

    #[test]
    fn a_node_without_catalogs_is_sent_each_whole_list() {
        let thread = ThreadId::parse("thr_01M7RXAANZ2SN60W5G9YW12PZC").unwrap();
        let text = tools_frame(&thread, &["look"]);
        let sent = Mutex::default();
        assert_eq!(expand_tools(text.clone(), false, &sent), vec![text.clone()]);
        assert_eq!(expand_tools(text.clone(), false, &sent), vec![text]);
        assert!(sent.lock().unwrap().sent.is_empty());
    }

    #[test]
    fn a_list_goes_once_per_connection_and_threads_name_it_by_hash() {
        let (a, b) = (ThreadId::parse("thr_01M7RXAANZ2SN60W5G9YW12PZC").unwrap(), ThreadId::parse("thr_01M7RXAANZ2SN60W5G9YW12PZD").unwrap());
        let sent = Mutex::default();
        let first = expand_tools(tools_frame(&a, &["look", "post"]), true, &sent);
        assert_eq!(first.len(), 2, "{first:?}");
        let HubFrame::ToolCatalog(catalog) = read(&first[0]) else { panic!("{}", first[0]) };
        let HubFrame::ToolsRef(reference) = read(&first[1]) else { panic!("{}", first[1]) };
        assert_eq!(catalog.tools.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["look", "post"]);
        assert_eq!(catalog.hash, tool_catalog_hash(&catalog.tools));
        assert_eq!((reference.id.as_str(), &reference.thread, &reference.hash), (format!("tools:{a}:d").as_str(), &a, &catalog.hash));
        // Another thread with the same list: its name only.
        let second = expand_tools(tools_frame(&b, &["look", "post"]), true, &sent);
        assert_eq!(second.len(), 1);
        let HubFrame::ToolsRef(again) = read(&second[0]) else { panic!("{}", second[0]) };
        assert_eq!((&again.thread, &again.hash), (&b, &catalog.hash));
        // Another list goes whole, once.
        let other = expand_tools(tools_frame(&a, &["look"]), true, &sent);
        assert_eq!(other.len(), 2);
        assert!(matches!(read(&other[0]), HubFrame::ToolCatalog(c) if c.hash != catalog.hash));
        // A new connection starts with nothing sent: the list goes again.
        let fresh = Mutex::default();
        let redial = expand_tools(tools_frame(&b, &["look", "post"]), true, &fresh);
        assert_eq!(redial.len(), 2);
        assert!(matches!(read(&redial[0]), HubFrame::ToolCatalog(c) if c.hash == catalog.hash));
    }

    #[test]
    fn other_frames_go_as_they_are() {
        let sent = Mutex::default();
        for text in [
            r#"{"frame":"tool_result","id":"r","call":"c","thread":"thr_01M7RXAANZ2SN60W5G9YW12PZC","content":"x"}"#.to_owned(),
            r#"{"frame":"tools_ref","id":"r","thread":"thr_01M7RXAANZ2SN60W5G9YW12PZC","hash":"h"}"#.to_owned(),
            "not json".to_owned(),
        ] {
            assert_eq!(expand_tools(text.clone(), true, &sent), vec![text]);
        }
        assert!(sent.lock().unwrap().sent.is_empty());
    }

    /// A node that says it holds no list it was sent is given that list
    /// whole from then on, on this connection: never sent round again. Other
    /// lists still go by hash, and a new connection starts afresh.
    #[test]
    fn a_list_a_node_could_not_keep_goes_whole_on_that_connection() {
        let thread = ThreadId::parse("thr_01M7RXAANZ2SN60W5G9YW12PZC").unwrap();
        let sent = Mutex::default();
        let text = tools_frame(&thread, &["look"]);
        let first = expand_tools(text.clone(), true, &sent);
        let HubFrame::ToolCatalog(catalog) = read(&first[0]) else { panic!() };
        // Some other failure changes nothing.
        let other = pill_proto::wire::Applied { id: format!("tools:{thread}:d"), ok: false, error: Some("this node has no thread".into()), stopped: false, rotated: false };
        forget_missing_catalog(&sent, &other);
        assert_eq!(expand_tools(text.clone(), true, &sent).len(), 1);
        let missing = pill_proto::wire::Applied { id: format!("tools:{thread}:d"), ok: false, error: Some(format!("{TOOL_CATALOG_MISSING}{}", catalog.hash)), stopped: false, rotated: false };
        forget_missing_catalog(&sent, &missing);
        for _ in 0..3 {
            assert_eq!(expand_tools(text.clone(), true, &sent), vec![text.clone()], "whole, every time");
        }
        // Said again changes nothing.
        forget_missing_catalog(&sent, &missing);
        assert_eq!(expand_tools(text.clone(), true, &sent), vec![text.clone()]);
        let another = expand_tools(tools_frame(&thread, &["look", "post"]), true, &sent);
        assert!(matches!(read(&another[0]), HubFrame::ToolCatalog(_)), "another list still goes by hash");
        let fresh = Mutex::default();
        assert_eq!(expand_tools(text, true, &fresh).len(), 2, "a new connection sends it by hash again");
    }

    fn hello_holding(held: &[String]) -> Hello {
        let mut hello: Hello = serde_json::from_value(serde_json::json!({ "wire": 1, "node": "nod_01M7RXAANZ2SN60W5G9YW12PZC", "key": "k", "engine": "test" })).unwrap();
        hello.tool_catalogs = held.to_vec();
        hello
    }

    /// A node that says in its hello which lists it holds is sent none of
    /// them again on that connection: a thread named by one gets its name
    /// alone. A list it named and does not hold goes whole from then on; a
    /// list it did not name goes by hash, once; and what it says is read
    /// only from a node that takes lists by hash, and only as hashes.
    #[test]
    fn a_list_the_node_says_it_holds_is_not_sent_again() {
        let thread = ThreadId::parse("thr_01M7RXAANZ2SN60W5G9YW12PZC").unwrap();
        let look = tools_frame(&thread, &["look"]);
        let HubFrame::Tools(order) = read(&look) else { panic!() };
        let held = tool_catalog_hash(&order.tools);
        let hello = hello_holding(&[held.clone(), "not a hash".into(), "AB".repeat(32)]);

        let sent = Catalogs::held(&hello, true);
        assert_eq!(sent.lock().unwrap().sent, HashSet::from([held.clone()]), "only well-formed hashes count");
        let out = expand_tools(look.clone(), true, &sent);
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(matches!(read(&out[0]), HubFrame::ToolsRef(r) if r.hash == held));
        // Another list it did not name: by hash, once.
        let other = expand_tools(tools_frame(&thread, &["look", "post"]), true, &sent);
        assert!(matches!(read(&other[0]), HubFrame::ToolCatalog(_)));
        // It named it and did not hold it after all: whole from then on.
        let missing = pill_proto::wire::Applied { id: format!("tools:{thread}:d"), ok: false, error: Some(format!("{TOOL_CATALOG_MISSING}{held}")), stopped: false, rotated: false };
        forget_missing_catalog(&sent, &missing);
        assert_eq!(expand_tools(look.clone(), true, &sent), vec![look.clone()]);

        // A node without lists by hash: nothing it says counts.
        let plain = Catalogs::held(&hello, false);
        assert!(plain.lock().unwrap().sent.is_empty());
        assert_eq!(expand_tools(look.clone(), false, &plain), vec![look.clone()]);
        // No more than the most a hello may name.
        let many: Vec<String> = (0..HELD_CATALOGS_MAX + 10).map(|n| format!("{n:064x}")).collect();
        assert_eq!(Catalogs::held(&hello_holding(&many), true).lock().unwrap().sent.len(), HELD_CATALOGS_MAX);
        // A hello from before names none: each list goes once.
        let before = Catalogs::held(&hello_holding(&[]), true);
        assert_eq!(expand_tools(look, true, &before).len(), 2);
    }
}

/// A node's hello checked against the record (`door`), and what the fleet
/// relay's tests share of it.
#[cfg(test)]
pub(crate) mod door_tests {
    use super::{door, still_in, Door, CHECK_AGAIN};
    use crate::keys::{Admit, Keys};
    use crate::record::Record;
    use pill_proto::command::{NodePair, OnNode};
    use pill_proto::wire::Hello;
    use pill_proto::{Actor, Command, Envelope, MemberId, NodeId, Output};

    pub(crate) const KEY: &str = "the studio machine's own key, long enough";

    pub(crate) fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("pill-hub-door-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A record of one workspace, open, with one node paired under `KEY`:
    /// the record, its owner, the node, and the transcripts it reads (kept
    /// for as long as the record is).
    pub(crate) async fn with_a_node(dir: &std::path::Path) -> (Record, MemberId, NodeId, crate::transcripts::Transcripts) {
        use crate::clock::ManualClock;
        use std::sync::Arc;
        let clock = Arc::new(ManualClock::at(1_800_000_000_000));
        let path = dir.join("record.db");
        let owner = crate::record::init(&path, "A workspace", "Its owner", clock.as_ref()).unwrap();
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let grouping = crate::transcripts::Grouping { every: std::time::Duration::from_millis(5), most: 1_000, backlog: 10_000 };
        let outbox = crate::outbox::Outbox::with_bound(64);
        let transcripts = crate::transcripts::Transcripts::open(&dir.join("transcripts.db"), grouping, outbox, tx.clone()).unwrap();
        let record = Record::open(&path, transcripts.said().unwrap(), clock, tx, false, pill_proto::DEFAULT_REGISTRY_NUDGE_MS, pill_record::DEFAULT_BOARD_SWEEP_MS).unwrap();
        let pair = NodePair { id: None, name: "Studio".into(), public_key: crate::keys::digest(KEY) };
        let node = match record.apply(as_member(&owner, "pair", Command::NodePair(pair))).await.unwrap().output {
            Output::Created { row } => NodeId::parse(&row.id).unwrap(),
            other => panic!("{other:?}"),
        };
        (record, owner, node, transcripts)
    }

    pub(crate) async fn revoke(record: &Record, owner: &MemberId, node: &NodeId) {
        record.apply(as_member(owner, "revoke", Command::NodeRevoke(OnNode { node: node.clone() }))).await.unwrap();
    }

    fn as_member(member: &MemberId, id: &str, command: Command) -> Envelope {
        Envelope::new(id.to_owned(), Actor::Member { member: member.clone() }, command)
    }

    fn hello(node: &NodeId, key: &str, join: Option<&str>) -> Hello {
        serde_json::from_value(serde_json::json!({ "wire": 1, "node": node, "key": key, "engine": "test", "join": join })).unwrap()
    }

    /// A node the record has never paired.
    pub(crate) fn stranger() -> NodeId {
        pill_proto::IdGen::new().id(1)
    }

    fn keys(dir: &std::path::Path) -> Keys {
        Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap()
    }

    /// The check that a node's line is still a paired node's reads its row
    /// on the record's point look-up readers: answered at once while every
    /// shared reader is held by a long read and more wait behind them, and
    /// a node revoked meanwhile is turned away all the same, as its row in
    /// the record says.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_line_is_checked_at_once_while_every_shared_reader_is_held() {
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        use std::sync::Arc;
        use std::time::{Duration, Instant};
        let dir = scratch("fast-check");
        let (record, owner, node, _transcripts) = with_a_node(&dir).await;
        let held = Arc::new(AtomicBool::new(true));
        let inside = Arc::new(AtomicUsize::new(0));
        let long: Vec<_> = (0..record.readers() * 2)
            .map(|_| {
                let (record, held, inside) = (record.clone(), held.clone(), inside.clone());
                tokio::spawn(async move {
                    record
                        .read(move |_| {
                            inside.fetch_add(1, Ordering::SeqCst);
                            while held.load(Ordering::SeqCst) {
                                std::thread::sleep(Duration::from_millis(5));
                            }
                            Ok(())
                        })
                        .await
                })
            })
            .collect();
        let until = Instant::now() + Duration::from_secs(5);
        while inside.load(Ordering::SeqCst) < record.readers() && Instant::now() < until {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert_eq!(inside.load(Ordering::SeqCst), record.readers(), "every shared reader held");

        let checked = tokio::time::timeout(Duration::from_millis(500), still_in(&record, &node, KEY)).await;
        assert_eq!(checked.expect("checked while every shared reader is held"), None, "still a paired node's");
        let admit = tokio::time::timeout(Duration::from_millis(500), crate::node_in_record(&record, &node, KEY)).await.expect("read at once").unwrap();
        assert!(matches!(admit, Admit::Yes { .. }), "{admit:?}");
        revoke(&record, &owner, &node).await;
        let checked = tokio::time::timeout(Duration::from_millis(500), still_in(&record, &node, KEY)).await.expect("checked at once");
        assert_eq!(checked, Some(Admit::Revoked.reason()), "the row says it is revoked");

        held.store(false, Ordering::SeqCst);
        for read in long {
            read.await.unwrap().unwrap();
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_node_revoked_in_the_record_is_turned_away_though_the_nodes_held_say_it_is_live() {
        let dir = scratch("revoked");
        let keys = keys(&dir);
        let (live, owner, node, _transcripts) = with_a_node(&dir).await;
        let record = Some(&live);

        // Never read: read on the hello, and the paired node is let in.
        assert!(!keys.current());
        assert_eq!(door(record, &keys, &hello(&node, KEY, None)).await, Door::In);
        assert!(keys.current());
        assert_eq!(door(record, &keys, &hello(&node, "not its key", None)).await, Door::Refused(Admit::WrongKey.reason()));
        // Current, and a node it does not hold: not paired, known without
        // the record; with a join token, it may join.
        let stranger = stranger();
        assert_eq!(door(record, &keys, &hello(&stranger, KEY, None)).await, Door::Refused(Admit::Unpaired.reason()));
        assert_eq!(door(record, &keys, &hello(&stranger, KEY, Some("a-join-token"))).await, Door::Join);

        // Revoked in the record with no read after (as when the refresh
        // after a revoke fails): what is held still says live, the record
        // says revoked, and the record is believed, on this hello and on
        // every dial back.
        revoke(&live, &owner, &node).await;
        assert!(matches!(keys.admits(&node, KEY), Admit::Yes { .. }), "what is held is stale");
        for _ in 0..2 {
            assert_eq!(door(record, &keys, &hello(&node, KEY, None)).await, Door::Refused(Admit::Revoked.reason()));
        }
        // A join token shown by a revoked node pairs nothing.
        assert_eq!(door(record, &keys, &hello(&node, KEY, Some("a-join-token"))).await, Door::Refused(Admit::Revoked.reason()));
        // Once read, what is held says the same.
        crate::mirror(&live, &keys).await.unwrap();
        assert_eq!(keys.admits(&node, KEY), Admit::Revoked);
        assert_eq!(door(record, &keys, &hello(&node, KEY, None)).await, Door::Refused(Admit::Revoked.reason()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_hello_that_cannot_be_checked_is_told_to_dial_again_never_refused() {
        let dir = scratch("unreadable");
        let keys = keys(&dir);
        let (live, _owner, node, _transcripts) = with_a_node(&dir).await;
        let row = live.read({
            let node = node.clone();
            move |store| store.find::<pill_proto::Node>(node.as_str())
        });
        let row = row.await.unwrap().unwrap();
        let stopped = Record::stopped();
        let record = Some(&stopped);

        // Never read, and the record cannot be read to fill it: nothing is
        // known of the node, so it dials again; a join token is not tried.
        let again = |door: Door| matches!(door, Door::Again(why) if why.contains("could not be read"));
        assert!(again(door(record, &keys, &hello(&node, KEY, None)).await));
        assert!(again(door(record, &keys, &hello(&node, KEY, Some("a-join-token"))).await));
        assert!(!keys.current());

        // Held and current, but its row cannot be read: not let in on what
        // is held alone.
        keys.mirror(std::slice::from_ref(&row), &[]);
        assert!(matches!(door(record, &keys, &hello(&node, KEY, None)).await, Door::Again(why) if why.contains("stopped")));
        // A node not held, while what is held is current: not paired.
        let stranger = stranger();
        assert_eq!(door(record, &keys, &hello(&stranger, KEY, None)).await, Door::Refused(Admit::Unpaired.reason()));

        // A refresh that failed (as one after a join or a revoke can): what
        // is held is stale, and a node it does not let in may have been
        // paired since, so it dials again.
        assert!(crate::mirror(&stopped, &keys).await.is_err());
        assert!(!keys.current());
        assert!(again(door(record, &keys, &hello(&stranger, KEY, None)).await));
        assert!(again(door(record, &keys, &hello(&node, "not its key", None)).await));
        assert!(!CHECK_AGAIN.is_empty() && CHECK_AGAIN.len() <= 100, "fits a close frame");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_line_put_after_a_revoke_is_closed_once_it_is_there() {
        let dir = scratch("still-in");
        let (live, owner, node, _transcripts) = with_a_node(&dir).await;

        // Live in the record: its line is kept.
        assert_eq!(still_in(&live, &node, KEY).await, None);
        // Revoked after `door` let it in: its line is closed as revoked.
        revoke(&live, &owner, &node).await;
        assert_eq!(still_in(&live, &node, KEY).await, Some(Admit::Revoked.reason()));
        // A row that cannot be read: told to dial again, never refused.
        assert_eq!(still_in(&Record::stopped(), &node, KEY).await, Some(CHECK_AGAIN));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// The threads of `threads` a screen has open (`watching`), in order: what a
/// computer-use node is told is watched.
fn watched_of(threads: &[ThreadId], watching: impl Fn(&ThreadId) -> bool) -> Vec<ThreadId> {
    let mut watched: Vec<ThreadId> = threads.iter().filter(|thread| watching(thread)).cloned().collect();
    watched.sort();
    watched.dedup();
    watched
}

#[cfg(test)]
mod cua_watch_tests {
    use super::*;

    #[test]
    fn a_node_is_told_only_the_threads_a_screen_has_open() {
        let thread = |n: u8| -> ThreadId { format!("thr_01JD00000000000000000000{n:02}").parse().unwrap() };
        let open = [thread(2)];
        assert_eq!(watched_of(&[thread(1), thread(2), thread(2)], |t| open.contains(t)), [thread(2)]);
        assert!(watched_of(&[thread(1)], |t| open.contains(t)).is_empty(), "nobody watches: no frames");
    }
}

/// A node's pings are answered while one of its frames waits on the record
/// or a full lane ([`take_reading`], [`drain_reading`]).
#[cfg(test)]
mod reading_ahead {
    use super::*;
    use crate::outbox::TOO_FAR_BEHIND;
    use std::sync::atomic::AtomicUsize;

    type Said = Result<Message, &'static str>;
    type Source = std::pin::Pin<Box<dyn futures_util::Stream<Item = Said> + Send>>;

    /// A node's line, as the hub reads it: what is sent down `tx`.
    fn line() -> (mpsc::UnboundedSender<Said>, Source) {
        let (tx, rx) = mpsc::unbounded_channel::<Said>();
        let source = futures_util::stream::unfold(rx, |mut rx| async move { rx.recv().await.map(|said| (said, rx)) });
        (tx, Box::pin(source))
    }

    fn counter() -> (Arc<AtomicUsize>, impl Fn()) {
        let n = Arc::new(AtomicUsize::new(0));
        let counted = n.clone();
        (n, move || {
            counted.fetch_add(1, Ordering::SeqCst);
        })
    }

    /// Never told to stop.
    fn never() -> std::pin::Pin<Box<std::future::Pending<Stop>>> {
        Box::pin(std::future::pending())
    }

    /// A frame read is never taken into a seat: for tests of the reading.
    fn unread(_: &str) -> ReadAhead {
        ReadAhead::Pass
    }

    /// The texts of the frames read ahead, in their order.
    fn texts(ahead: &Ahead) -> Vec<String> {
        ahead.frames.iter().map(|frame| frame.text.clone()).collect()
    }

    /// The frame `source` has ready now, if any.
    fn ready(source: &mut Source) -> Option<Said> {
        futures_util::FutureExt::now_or_never(source.next()).flatten()
    }

    /// A frame waiting for room in its full lane (as a node's usage waits
    /// for the stores lane, held behind the record) holds up neither the
    /// answer to the node's ping nor the reading of the frames behind it,
    /// which are taken after it, in their order.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_ping_is_answered_while_a_frame_waits_for_its_full_lane() {
        let (lane, mut lane_rx) = mpsc::channel::<u32>(1);
        lane.send(0).await.unwrap();
        let (node, mut source) = line();
        let (heard, on_heard) = counter();
        let (pongs, on_pong) = counter();
        let (pings, on_ping) = counter();
        let (mut ahead, mut stall, mut stopped) = (Ahead::default(), Stall::default(), None);
        let mut stopping = never();
        let taking = async {
            lane.send(1).await.unwrap();
            None::<String>
        };
        node.send(Ok(Message::Text("behind it".into()))).unwrap();
        node.send(Ok(Message::Ping(Vec::new()))).unwrap();
        node.send(Ok(Message::Text("and behind that".into()))).unwrap();
        {
            let reading = take_reading(taking, &mut source, &mut ahead, &mut stall, stopping.as_mut(), &mut stopped, &unread, &on_heard, &on_pong, &on_ping);
            tokio::pin!(reading);
            let began = Instant::now();
            tokio::time::timeout(Duration::from_millis(500), async {
                tokio::select! {
                    _ = &mut reading => panic!("taken before its lane had room"),
                    () = async {
                        while pongs.load(Ordering::SeqCst) == 0 || heard.load(Ordering::SeqCst) < 3 {
                            tokio::time::sleep(Duration::from_millis(5)).await;
                        }
                    } => {}
                }
            })
            .await
            .expect("the ping is answered while the frame before it waits for its lane");
            assert!(began.elapsed() < Duration::from_millis(500));
            // The lane has room again: the frame is taken.
            assert_eq!(lane_rx.recv().await, Some(0));
            assert_eq!(tokio::time::timeout(Duration::from_secs(2), &mut reading).await.expect("taken once there is room"), None);
        }
        assert_eq!(lane_rx.recv().await, Some(1));
        assert_eq!(pongs.load(Ordering::SeqCst), 1);
        assert_eq!(pings.load(Ordering::SeqCst), 0, "not held up long enough for the hub to ping");
        assert!(stopped.is_none());
        assert!(!ahead.ended);
        assert_eq!(ahead.next().map(|frame| frame.text).as_deref(), Some("behind it"));
        assert_eq!(ahead.next().map(|frame| frame.text).as_deref(), Some("and behind that"));
        assert_eq!((ahead.next(), ahead.bytes), (None, 0));
    }

    /// A lane bounded in bytes (the stores lane, [`STORES_WAITING_BYTES`])
    /// waits for room once its frames hold that many bytes, however few of
    /// its frames wait; the frame being taken counts until it is taken. A
    /// frame larger than the bound waits until the lane is empty and then
    /// goes alone, never stuck; everything is taken in the order it came,
    /// none dropped; and with its task gone a frame comes back.
    #[tokio::test]
    async fn a_lane_bounded_in_bytes_waits_for_room_takes_an_oversized_frame_alone_and_keeps_order() {
        let short = Duration::from_millis(50);
        let (lane, mut rx) = lane::<String>(64, Some(100));
        // 60 + 40 bytes: full, with 2 of its 64 frames.
        lane.send("a".repeat(60), 60).await.unwrap();
        lane.send("b".repeat(40), 40).await.unwrap();
        {
            let third = lane.send("c".into(), 1);
            tokio::pin!(third);
            assert!(tokio::time::timeout(short, &mut third).await.is_err(), "waits for room in bytes, not frames");
            let (first, taking) = rx.recv().await.unwrap();
            assert_eq!(first, "a".repeat(60));
            assert!(tokio::time::timeout(short, &mut third).await.is_err(), "the frame being taken still holds its bytes");
            drop(taking);
            tokio::time::timeout(Duration::from_secs(1), &mut third).await.expect("room once the first is taken").unwrap();
        }
        {
            // 1000 bytes, past the bound: waits until the lane is empty.
            let big = lane.send("d".repeat(1000), 1000);
            tokio::pin!(big);
            assert!(tokio::time::timeout(short, &mut big).await.is_err());
            let (second, taking) = rx.recv().await.unwrap();
            assert_eq!(second, "b".repeat(40));
            drop(taking);
            assert!(tokio::time::timeout(short, &mut big).await.is_err(), "one byte still waits ahead of it");
            let (third, taking) = rx.recv().await.unwrap();
            assert_eq!(third, "c");
            drop(taking);
            tokio::time::timeout(Duration::from_secs(1), &mut big).await.expect("goes alone, never stuck").unwrap();
        }
        {
            // Behind it, even one byte waits until it is taken.
            let after = lane.send("e".into(), 1);
            tokio::pin!(after);
            assert!(tokio::time::timeout(short, &mut after).await.is_err());
            let (big, taking) = rx.recv().await.unwrap();
            assert_eq!(big.len(), 1000);
            drop(taking);
            tokio::time::timeout(Duration::from_secs(1), &mut after).await.expect("room once it is taken").unwrap();
        }
        let (last, taking) = rx.recv().await.unwrap();
        assert_eq!(last, "e");
        drop(taking);
        // Its task gone (with frames still waiting): the frame comes back,
        // and what waited lets its bytes go.
        lane.send("f".repeat(90), 90).await.unwrap();
        drop(rx);
        assert_eq!(tokio::time::timeout(Duration::from_secs(1), lane.send("g".repeat(50), 50)).await.expect("never stuck"), Err("g".repeat(50)));
    }

    /// A lane with no bound in bytes waits only for room in frames, as
    /// the jobs lane does.
    #[tokio::test]
    async fn a_lane_with_no_bound_in_bytes_waits_only_for_room_in_frames() {
        let (lane, mut rx) = lane::<String>(2, None);
        lane.send("x".repeat(1 << 20), 1 << 20).await.unwrap();
        lane.send("y".repeat(1 << 20), 1 << 20).await.unwrap();
        let third = lane.send("z".into(), 1);
        tokio::pin!(third);
        assert!(tokio::time::timeout(Duration::from_millis(50), &mut third).await.is_err(), "full in frames");
        let (first, _) = rx.recv().await.unwrap();
        assert_eq!(first.len(), 1 << 20);
        tokio::time::timeout(Duration::from_secs(1), &mut third).await.expect("room in frames").unwrap();
    }

    /// Held up long on one frame, the hub pings the node itself every
    /// [`STALLED_PING`] for at most [`STALLED_PING_FOR`] without a frame
    /// taken; no more than [`READ_AHEAD`] frames are read ahead; and its
    /// close is read ahead too, to end the line once the frames before it
    /// are taken.
    #[tokio::test(start_paused = true)]
    async fn held_up_long_the_hub_pings_the_node_itself_and_reads_ahead_only_so_far() {
        let (node, mut source) = line();
        let (_, on_heard) = counter();
        let (_, on_pong) = counter();
        let (pings, on_ping) = counter();
        let (mut ahead, mut stall, mut stopped) = (Ahead::default(), Stall::default(), None);
        let mut stopping = never();
        for n in 0..READ_AHEAD + 5 {
            node.send(Ok(Message::Text(format!("frame {n}")))).unwrap();
        }
        node.send(Ok(Message::Close(None))).unwrap();
        let held = STALLED_PING_FOR + Duration::from_secs(60);
        let taking = async move {
            tokio::time::sleep(held).await;
            None::<String>
        };
        assert_eq!(take_reading(taking, &mut source, &mut ahead, &mut stall, stopping.as_mut(), &mut stopped, &unread, &on_heard, &on_pong, &on_ping).await, None);
        let every = (STALLED_PING_FOR.as_secs() / STALLED_PING.as_secs()) as usize;
        let pinged = pings.load(Ordering::SeqCst);
        assert!((every - 1..=every).contains(&pinged), "{pinged} pings, about {every}");
        assert_eq!(ahead.frames.len(), READ_AHEAD, "read ahead only so far");
        assert!(!ahead.ended, "its close is behind the frames not read");

        // Taken: in the order they came.
        let taken: Vec<String> = std::iter::from_fn(|| ahead.next().map(|frame| frame.text)).collect();
        assert_eq!(taken.first().map(String::as_str), Some("frame 0"));
        assert_eq!(taken.last(), Some(&format!("frame {}", READ_AHEAD - 1)));
        assert_eq!(ahead.bytes, 0);
        stall.caught_up();
        // A frame taken at once reads nothing ahead: what is left is read
        // by the connection's own loop.
        let quiet = || {};
        assert_eq!(take_reading(std::future::ready(None), &mut source, &mut ahead, &mut stall, stopping.as_mut(), &mut stopped, &unread, &quiet, &quiet, &quiet).await, None);
        assert!(ahead.frames.is_empty());
        // Held up again, the rest is read ahead, its close with it.
        let slow = async {
            tokio::time::sleep(Duration::from_secs(1)).await;
            Some("its reason".to_owned())
        };
        assert_eq!(take_reading(slow, &mut source, &mut ahead, &mut stall, stopping.as_mut(), &mut stopped, &unread, &quiet, &quiet, &quiet).await.as_deref(), Some("its reason"));
        let rest: Vec<String> = (READ_AHEAD..READ_AHEAD + 5).map(|n| format!("frame {n}")).collect();
        assert_eq!(texts(&ahead), rest);
        assert!(ahead.ended, "its close read: the line ends once these are taken");
    }

    /// A line that broke while a frame of it was being taken: why is kept in
    /// the words the reader logs for one that breaks while it waits.
    #[tokio::test(start_paused = true)]
    async fn an_error_read_ahead_is_kept_as_it_is_shown() {
        let (node, mut source) = line();
        node.send(Err("the peer went away")).unwrap();
        let (mut ahead, mut stall, mut stopped) = (Ahead::default(), Stall::default(), None);
        let mut stopping = never();
        let quiet = || {};
        let slow = async {
            tokio::time::sleep(Duration::from_secs(1)).await;
            None
        };
        assert_eq!(take_reading(slow, &mut source, &mut ahead, &mut stall, stopping.as_mut(), &mut stopped, &unread, &quiet, &quiet, &quiet).await, None);
        assert!(ahead.ended);
        assert_eq!(ahead.error.as_deref(), Some("the peer went away"), "never as it is debugged");
    }

    /// A burst longer than the read ahead, each frame taken a little slowly
    /// (none for as long as [`STALLED_PING`]), with the node's ping behind
    /// it: the hub pings the node itself on one clock for the whole of it,
    /// first within [`STALLED_PING`] of falling behind, every frame taken
    /// in its order, and the clock stops once all are.
    #[tokio::test(start_paused = true)]
    async fn a_long_burst_of_slow_frames_is_pinged_through_on_one_clock() {
        let (node, mut source) = line();
        let frames = READ_AHEAD + 7;
        for n in 1..frames {
            node.send(Ok(Message::Text(format!("frame {n}")))).unwrap();
        }
        node.send(Ok(Message::Ping(Vec::new()))).unwrap();
        let (mut ahead, mut stall) = (Ahead::default(), Stall::default());
        let began = tokio::time::Instant::now();
        let pinged_at: Arc<Mutex<Vec<Duration>>> = Arc::default();
        let taken: Arc<Mutex<Vec<String>>> = Arc::default();
        let (pongs, on_pong) = counter();
        let drained = drain_reading(
            "frame 0".to_owned(),
            unread,
            |text: String, _: bool| {
                let taken = taken.clone();
                async move {
                    tokio::time::sleep(Duration::from_secs(2)).await;
                    taken.lock().unwrap().push(text);
                    None
                }
            },
            &mut source,
            &mut ahead,
            &mut stall,
            never().as_mut(),
            || {},
            on_pong,
            || pinged_at.lock().unwrap().push(began.elapsed()),
        )
        .await;
        assert_eq!(drained, Drained::Taken);
        let taken = taken.lock().unwrap().clone();
        assert_eq!(taken, (0..frames).map(|n| format!("frame {n}")).collect::<Vec<_>>(), "every frame, in its order");
        assert_eq!(pongs.load(Ordering::SeqCst), 1, "its ping behind the burst, answered");
        let pinged_at = pinged_at.lock().unwrap().clone();
        let first = *pinged_at.first().expect("the hub pinged the node while behind");
        assert!(first <= STALLED_PING + Duration::from_secs(1), "first ping at {first:?}");
        let whole = began.elapsed();
        assert!(pinged_at.len() as u64 >= whole.as_secs() / STALLED_PING.as_secs() - 1, "{} pings over {whole:?}", pinged_at.len());
        assert!(pinged_at.windows(2).all(|two| two[1] - two[0] <= STALLED_PING + Duration::from_secs(2)), "{pinged_at:?}");
        assert!(stall.ticks.is_none(), "caught up: the clock stopped");
    }

    /// Cut while a frame is being taken (it fell too far behind), the
    /// reader reads nothing more and takes nothing after the frame in hand,
    /// which it takes to its end; what it read ahead is left untaken, and
    /// what the node sends after is left unread.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn cut_while_a_frame_is_taken_nothing_after_it_is_taken() {
        let (node, mut source) = line();
        node.send(Ok(Message::Text("read ahead".into()))).unwrap();
        let (cut, cut_heard) = tokio::sync::oneshot::channel::<String>();
        let stopping = async move { Stop::Cut(cut_heard.await.unwrap()) };
        tokio::pin!(stopping);
        let release = Arc::new(tokio::sync::Notify::new());
        let taken: Arc<Mutex<Vec<String>>> = Arc::default();
        let (mut ahead, mut stall) = (Ahead::default(), Stall::default());
        let draining = drain_reading(
            "in hand".to_owned(),
            unread,
            |text: String, _: bool| {
                let (taken, release) = (taken.clone(), release.clone());
                async move {
                    if text == "in hand" {
                        release.notified().await;
                    }
                    taken.lock().unwrap().push(text);
                    None
                }
            },
            &mut source,
            &mut ahead,
            &mut stall,
            stopping,
            || {},
            || {},
            || {},
        );
        let driving = async {
            tokio::time::sleep(Duration::from_millis(50)).await;
            cut.send(TOO_FAR_BEHIND.to_owned()).unwrap();
            tokio::time::sleep(Duration::from_millis(50)).await;
            // Sent after the cut: never read by this reader.
            node.send(Ok(Message::Text("after the cut".into()))).unwrap();
            node.send(Ok(Message::Ping(Vec::new()))).unwrap();
            tokio::time::sleep(Duration::from_millis(50)).await;
            release.notify_one();
        };
        let (drained, ()) = tokio::time::timeout(Duration::from_secs(5), async { tokio::join!(draining, driving) }).await.expect("the reader stops once the frame in hand is taken");
        assert_eq!(drained, Drained::Stopped(Stop::Cut(TOO_FAR_BEHIND.to_owned())));
        assert_eq!(*taken.lock().unwrap(), ["in hand"], "the frame in hand taken to its end, nothing after it");
        assert_eq!(texts(&ahead), ["read ahead"], "read ahead before the cut, left untaken");
        assert!(matches!(ready(&mut source), Some(Ok(Message::Text(text))) if text == "after the cut"), "sent after the cut, left unread");
    }

    /// Its writer ends while a frame is being taken: the same, said as the
    /// writer's end.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_writer_ending_while_a_frame_is_taken_stops_the_reader() {
        let (node, mut source) = line();
        let writer = tokio::spawn(async {});
        let stopping = async move {
            let _ = writer.await;
            Stop::Written
        };
        tokio::pin!(stopping);
        let (mut ahead, mut stall) = (Ahead::default(), Stall::default());
        let draining = drain_reading(
            "in hand".to_owned(),
            unread,
            |_: String, _: bool| async {
                tokio::time::sleep(Duration::from_millis(200)).await;
                None
            },
            &mut source,
            &mut ahead,
            &mut stall,
            stopping,
            || {},
            || {},
            || {},
        );
        let driving = async {
            tokio::time::sleep(Duration::from_millis(100)).await;
            node.send(Ok(Message::Text("after its end".into()))).unwrap();
        };
        let (drained, ()) = tokio::join!(draining, driving);
        assert_eq!(drained, Drained::Stopped(Stop::Written));
        assert!(ahead.frames.is_empty());
        assert!(matches!(ready(&mut source), Some(Ok(Message::Text(text))) if text == "after its end"));
    }

    /// Asked to, the writer pings the node: a WebSocket ping on its line,
    /// whatever else it has to send. A probe of a silent line
    /// ([`SilentWatch`]) is an empty ping; word that the reader is held up
    /// ([`take_reading`]'s `ping`) carries [`pill_proto::wire::BUSY_PING_PAYLOAD`].
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn write_out_distinguishes_probe_ping_from_busy_ping() {
        use tokio_tungstenite::tungstenite::protocol::Role;
        let (hub_end, node_end) = tokio::io::duplex(1 << 16);
        let hub: Socket = tokio_tungstenite::WebSocketStream::from_raw_socket(Box::new(hub_end) as Box<dyn Line>, Role::Server, None).await;
        let mut node = tokio_tungstenite::WebSocketStream::from_raw_socket(node_end, Role::Client, None).await;
        let (sink, _source) = hub.split();
        let (tx, rx) = mpsc::channel::<Out>(8);
        let pings = Pings::default();
        let writer = tokio::spawn(write_out(sink, rx, Acks::default(), false, SentCatalogs::default(), pings.clone()));
        pings.probe.notify_one();
        let heard = tokio::time::timeout(Duration::from_secs(2), node.next()).await.expect("the node hears the hub's probe").unwrap().unwrap();
        assert_eq!(heard, Message::Ping(Vec::new()), "a probe is an empty ping");
        pings.busy.notify_one();
        let heard = tokio::time::timeout(Duration::from_secs(2), node.next()).await.expect("the node hears the hub is busy").unwrap().unwrap();
        assert_eq!(heard, Message::Ping(pill_proto::wire::BUSY_PING_PAYLOAD.to_vec()), "word that the hub is busy");
        pings.probe.notify_one();
        let heard = tokio::time::timeout(Duration::from_secs(2), node.next()).await.unwrap().unwrap().unwrap();
        assert_eq!(heard, Message::Ping(Vec::new()));
        // And it goes on writing frames after.
        tx.send(Out::Frame("after the ping".into())).await.unwrap();
        let heard = tokio::time::timeout(Duration::from_secs(2), node.next()).await.unwrap().unwrap().unwrap();
        assert_eq!(heard, Message::Text("after the ping".into()));
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(2), writer).await;
    }

    /// The writer of a line whose node reads as `node_end` is read, its
    /// queue holding `queued` as it starts.
    async fn writing(queued: Vec<Out>, pipe: usize) -> (mpsc::Sender<Out>, tokio_tungstenite::WebSocketStream<tokio::io::DuplexStream>, tokio::task::JoinHandle<()>) {
        writing_pinged(queued, pipe, Pings::default()).await
    }

    /// As [`writing`], asked to ping its node by `pings`.
    async fn writing_pinged(queued: Vec<Out>, pipe: usize, pings: Pings) -> (mpsc::Sender<Out>, tokio_tungstenite::WebSocketStream<tokio::io::DuplexStream>, tokio::task::JoinHandle<()>) {
        use tokio_tungstenite::tungstenite::protocol::Role;
        let (hub_end, node_end) = tokio::io::duplex(pipe);
        let (hub_end, progress) = Tracked::new(hub_end);
        let hub: Socket = tokio_tungstenite::WebSocketStream::from_raw_socket(Box::new(hub_end) as Box<dyn Line>, Role::Server, None).await;
        let node = tokio_tungstenite::WebSocketStream::from_raw_socket(node_end, Role::Client, None).await;
        let (sink, _) = hub.split();
        let (tx, rx) = mpsc::channel::<Out>(256);
        for out in queued {
            tx.try_send(out).unwrap();
        }
        let writer = tokio::spawn(write_out_within(pill_proto::IdGen::new().id(1), sink, rx, Acks::default(), false, SentCatalogs::default(), pings, progress, Duration::from_secs(30)));
        (tx, node, writer)
    }

    /// The `n` of the next frame its node reads; none once it is closed.
    async fn next_n(node: &mut tokio_tungstenite::WebSocketStream<tokio::io::DuplexStream>) -> Option<u64> {
        match tokio::time::timeout(Duration::from_secs(10), node.next()).await.expect("heard in time") {
            Some(Ok(Message::Text(text))) => Some(serde_json::from_str::<serde_json::Value>(&text).unwrap()["n"].as_u64().unwrap()),
            _ => None,
        }
    }

    /// The handoff incident of 2027-01-01: a tool's answer queued behind a
    /// fetch's frames on a slow line goes after the one on the line at most,
    /// never after them all; they keep their own order, go on while answers
    /// keep coming, and all go before the line is closed.
    #[tokio::test]
    async fn a_tools_answer_never_waits_behind_a_handoffs_frames() {
        assert!(is_bulk(&serde_json::to_string(&HubFrame::GitBundleDiscard(pill_proto::wire::GitBundleDiscard::default())).unwrap()), "as the hub writes it");
        let small = |n: u64| Out::Frame(format!(r#"{{"frame":"tool_result","n":{n}}}"#));
        let bulk = |n: u64| Out::Frame(format!(r#"{{"frame":"git_bundle_stage_piece","n":{n},"pad":"{}"}}"#, "a".repeat(1 << 16)));
        // A pipe far smaller than a piece: the writer waits on its node's reads.
        let (tx, mut node, writer) = writing(vec![bulk(1), bulk(2), bulk(3), small(100), bulk(4)], 1024).await;
        assert_eq!(next_n(&mut node).await, Some(100), "queued behind three of them");
        // More come as the first of them is on the line.
        tokio::time::sleep(Duration::from_millis(50)).await;
        tx.send(small(101)).await.unwrap();
        assert_eq!(next_n(&mut node).await, Some(1));
        assert_eq!(next_n(&mut node).await, Some(101), "after the one on the line alone");
        for n in 2..=4 {
            tokio::time::sleep(Duration::from_millis(50)).await;
            tx.send(small(100 + n)).await.unwrap();
            assert_eq!((next_n(&mut node).await, next_n(&mut node).await), (Some(n), Some(100 + n)), "one each time the queue is empty");
        }
        // Closed: all there is goes first, more of it than is held at once.
        let most = HELD_BULK_MOST as u64 + 20;
        for n in 0..most {
            tx.send(Out::Frame(format!(r#"{{"frame":"git_bundle_stage_piece","n":{n}}}"#))).await.unwrap();
        }
        tx.send(Out::Close("done".into())).await.unwrap();
        for n in 0..most {
            assert_eq!(next_n(&mut node).await, Some(n));
        }
        assert_eq!(next_n(&mut node).await, None, "closed after them");
        drop(node);
        tokio::time::timeout(Duration::from_secs(10), writer).await.expect("its writer ends").unwrap();
    }

    /// A ping asked for while a handoff's frames wait goes after the one on
    /// the line, before the next of them, every time: never by chance.
    #[tokio::test]
    async fn a_ping_never_waits_behind_a_handoffs_frames() {
        const FRAMES: u64 = 24;
        let queued = (0..FRAMES).map(|n| Out::Frame(format!(r#"{{"frame":"git_bundle_stage_piece","n":{n},"pad":"{}"}}"#, "a".repeat(1 << 14)))).collect();
        let pings = Pings::default();
        let (tx, mut node, writer) = writing_pinged(queued, 1024, pings.clone()).await;
        // Each is on the line, more than the pipe holds, as the ping after
        // it is asked for.
        for n in 0..FRAMES - 1 {
            tokio::time::sleep(Duration::from_millis(5)).await;
            let (ping, payload) = if n % 2 == 0 { (&pings.probe, Vec::new()) } else { (&pings.busy, pill_proto::wire::BUSY_PING_PAYLOAD.to_vec()) };
            ping.notify_one();
            assert_eq!(next_n(&mut node).await, Some(n));
            let next = tokio::time::timeout(Duration::from_secs(10), node.next()).await.expect("heard in time").unwrap().unwrap();
            assert_eq!(next, Message::Ping(payload), "after frame {n}");
        }
        assert_eq!(next_n(&mut node).await, Some(FRAMES - 1));
        drop((tx, node));
        tokio::time::timeout(Duration::from_secs(10), writer).await.expect("its writer ends").unwrap();
    }

    /// What is read ahead is bounded in bytes as in frames.
    #[test]
    fn read_ahead_is_bounded_in_bytes() {
        let mut ahead = Ahead::default();
        assert!(ahead.has_room());
        ahead.bytes = READ_AHEAD_BYTES;
        ahead.push(AheadFrame { text: "x".to_string(), state_noted: false });
        assert!(!ahead.has_room());
        let mut ended = Ahead::default();
        ended.ended = true;
        assert!(!ended.has_room());
        assert_eq!(ended.next(), None);
    }

    /// What a node says of a thread is told apart from every other frame by
    /// its first bytes alone: its tag first, as every node writes it,
    /// whitespace aside. A frame of another kind is never taken for one,
    /// whatever it carries.
    #[test]
    fn a_state_is_told_by_its_tag_first() {
        let thread = ThreadId::parse("thr_01M7RXAANZ2SN60W5G9YW12PZC").unwrap();
        let state = NodeFrame::State(pill_proto::wire::StateFrame { thread, state: pill_proto::wire::LiveState::Running, at: 1, last_seq: 2, holds_work: true, holds_background: false });
        let written = serde_json::to_string(&state).unwrap();
        assert!(says_state(&written), "as a node writes it: {written}");
        assert!(says_state(" { \"frame\" : \"state\" , \"thread\": \"x\" }"));
        assert!(!says_state(r#"{"frame":"source_state","source":"s"}"#));
        assert!(!says_state(r#"{"frame":"states"}"#));
        assert!(!says_state(r#"{"frame":"entry","text":"{\"frame\":\"state\"}"}"#));
        assert!(!says_state(r#"{"frame":"tool_call","args":{"frame":"state"}}"#));
        assert!(!says_state(r#"{"thread":"x","frame":"state"}"#), "its tag elsewhere: noted only when taken");
        assert!(!says_state(""));
    }

    /// While the hub's reader is held up taking one frame, each frame read
    /// behind it that says what a thread is doing is shown to `read` the
    /// moment it is read, in the order the node said them, never behind the
    /// frame in hand; each is then taken in its turn, marked as noted, so
    /// a stale word is never noted again behind a newer one. A first frame
    /// that is a state is noted as it is read too, and taken marked.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_state_read_behind_a_frame_held_up_is_noted_at_once_and_taken_marked() {
        let (node, mut source) = line();
        let warm = r#"{"frame":"state","state":"warm"}"#;
        let running = r#"{"frame":"state","state":"running"}"#;
        node.send(Ok(Message::Text(warm.into()))).unwrap();
        node.send(Ok(Message::Text(r#"{"frame":"entry"}"#.into()))).unwrap();
        node.send(Ok(Message::Text(running.into()))).unwrap();
        let noted: Arc<Mutex<Vec<String>>> = Arc::default();
        let taken: Arc<Mutex<Vec<(String, bool)>>> = Arc::default();
        let release = Arc::new(tokio::sync::Notify::new());
        let read = |text: &str| {
            let said = says_state(text);
            if said {
                noted.lock().unwrap().push(text.to_owned());
                return ReadAhead::StateNoted;
            }
            ReadAhead::Pass
        };
        let (mut ahead, mut stall) = (Ahead::default(), Stall::default());
        let mut stopping = never();
        let draining = drain_reading(
            "in hand".to_owned(),
            read,
            |text: String, state_noted: bool| {
                let (taken, release) = (taken.clone(), release.clone());
                async move {
                    if text == "in hand" {
                        release.notified().await;
                    }
                    taken.lock().unwrap().push((text, state_noted));
                    None
                }
            },
            &mut source,
            &mut ahead,
            &mut stall,
            stopping.as_mut(),
            || {},
            || {},
            || {},
        );
        let driving = async {
            let began = Instant::now();
            while noted.lock().unwrap().len() < 2 {
                assert!(began.elapsed() < Duration::from_secs(2), "noted while the frame in hand is held: {:?}", noted.lock().unwrap());
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
            assert!(taken.lock().unwrap().is_empty(), "nothing taken yet: the frame in hand is held");
            assert_eq!(*noted.lock().unwrap(), [warm, running], "noted in the order said");
            release.notify_one();
        };
        let (drained, ()) = tokio::time::timeout(Duration::from_secs(5), async { tokio::join!(draining, driving) }).await.expect("drained");
        assert_eq!(drained, Drained::Taken);
        let taken = taken.lock().unwrap().clone();
        let wanted = [("in hand", false), (warm, true), (r#"{"frame":"entry"}"#, false), (running, true)].map(|(text, noted)| (text.to_owned(), noted));
        assert_eq!(taken, wanted, "taken in order, the states marked as noted");
        assert_eq!(noted.lock().unwrap().len(), 2, "each noted once");

        // A state that is the first frame read: noted as read, taken marked.
        let asleep = r#"{"frame":"state","state":"asleep"}"#;
        let taken: Arc<Mutex<Vec<(String, bool)>>> = Arc::default();
        let drained = drain_reading(
            asleep.to_owned(),
            read,
            |text: String, state_noted: bool| {
                let taken = taken.clone();
                async move {
                    taken.lock().unwrap().push((text, state_noted));
                    None
                }
            },
            &mut source,
            &mut ahead,
            &mut stall,
            never().as_mut(),
            || {},
            || {},
            || {},
        )
        .await;
        assert_eq!(drained, Drained::Taken);
        assert_eq!(*taken.lock().unwrap(), [(asleep.to_owned(), true)]);
        assert_eq!(noted.lock().unwrap().last().map(String::as_str), Some(asleep));
        assert_eq!(noted.lock().unwrap().len(), 3);
    }

    /// The gateway tunnel's frames are told by their tag, as a sandbox
    /// writes it, and no other frame is, whatever it carries.
    #[test]
    fn a_gateway_tunnels_frame_is_told_by_its_tag() {
        use pill_proto::sandbox_tunnel::{GatewayHttpCancel, GatewayHttpReq, GatewayHttpReqChunk, GatewayHttpReqEnd};
        let req = GatewayHttpReq { req_id: "r".into(), method: "POST".into(), path_and_query: "/v1/messages".into(), headers: Vec::new(), body_b64: String::new(), body_chunked: true };
        for frame in [
            NodeFrame::GatewayHttpReq(req),
            NodeFrame::GatewayHttpReqChunk(GatewayHttpReqChunk { req_id: "r".into(), data_b64: "AA==".into() }),
            NodeFrame::GatewayHttpReqEnd(GatewayHttpReqEnd { req_id: "r".into() }),
            NodeFrame::GatewayHttpCancel(GatewayHttpCancel { req_id: "r".into() }),
        ] {
            let written = serde_json::to_string(&frame).unwrap();
            assert!(says_gateway_tunnel(&written), "{written}");
        }
        for other in [
            r#"{"frame":"gateway_http_later"}"#,
            r#"{"frame":"entry","text":"{\"frame\":\"gateway_http_req\"}"}"#,
            r#"{"req_id":"r","frame":"gateway_http_req"}"#,
            r#"{"frame":"state"}"#,
            "",
        ] {
            assert!(!says_gateway_tunnel(other), "{other}");
        }
    }

    /// A frame `read` takes whole is never kept nor taken again: more of
    /// them than are ever read ahead go by while the frame in hand is held,
    /// each in the order it came among the states noted, and take no room
    /// from the frames that wait. The same when it is the first frame read.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_frame_taken_as_it_is_read_is_never_kept_and_takes_no_room() {
        let (node, mut source) = line();
        let state = r#"{"frame":"state","state":"running"}"#;
        let mut said = vec![state.to_owned()];
        said.extend((0..READ_AHEAD * 2).map(|n| format!(r#"{{"frame":"gateway_http_req_chunk","n":{n}}}"#)));
        said.push(r#"{"frame":"gateway_http_req_end"}"#.to_owned());
        for text in &said {
            node.send(Ok(Message::Text(text.clone()))).unwrap();
        }
        node.send(Ok(Message::Text("behind them".into()))).unwrap();
        let seen: Arc<Mutex<Vec<String>>> = Arc::default();
        let taken: Arc<Mutex<Vec<(String, bool)>>> = Arc::default();
        let release = Arc::new(tokio::sync::Notify::new());
        let read = |text: &str| {
            seen.lock().unwrap().push(text.to_owned());
            if text == "behind them" {
                release.notify_one();
            }
            match () {
                () if says_state(text) => ReadAhead::StateNoted,
                () if says_gateway_tunnel(text) => ReadAhead::Taken,
                () => ReadAhead::Pass,
            }
        };
        let take = |text: String, state_noted: bool| {
            let (taken, release) = (taken.clone(), release.clone());
            async move {
                if text == "in hand" {
                    release.notified().await;
                }
                taken.lock().unwrap().push((text, state_noted));
                None
            }
        };
        let (mut ahead, mut stall) = (Ahead::default(), Stall::default());
        let drained = tokio::time::timeout(Duration::from_secs(5), drain_reading("in hand".to_owned(), read, take, &mut source, &mut ahead, &mut stall, never().as_mut(), || {}, || {}, || {}))
            .await
            .expect("all of them are read while the frame in hand is held");
        assert_eq!(drained, Drained::Taken);
        assert_eq!(seen.lock().unwrap()[1..=said.len()], said, "read in the order they came");
        let wanted = [("in hand", false), (state, true), ("behind them", false)].map(|(text, noted)| (text.to_owned(), noted));
        assert_eq!(*taken.lock().unwrap(), wanted);
        assert_eq!((ahead.frames.len(), ahead.bytes), (0, 0));

        // The first frame read, taken as it was read: nothing is left.
        let drained = drain_reading(said[1].clone(), read, take, &mut source, &mut ahead, &mut stall, never().as_mut(), || {}, || {}, || {}).await;
        assert_eq!(drained, Drained::Taken);
        assert_eq!(taken.lock().unwrap().len(), wanted.len(), "never taken again");
        assert!(stall.ticks.is_none());
    }
}

#[cfg(test)]
mod harness_models_tests {
    use std::collections::BTreeMap;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    use pill_proto::command::HarnessModelsDiscovered;
    use pill_proto::wire::DiscoveredHarnessModel;

    use super::door_tests::{scratch, with_a_node};
    use super::{harness_models_union, HarnessLists, HARNESS_MODELS_KEPT_MS, HARNESS_MODELS_SETTLE_MS, HARNESS_MODELS_SWEEP};
    use crate::clock::Clock;
    use pill_proto::{Actor, Command, Envelope, Millis, NodeId};

    const WEEK: Millis = HARNESS_MODELS_KEPT_MS;
    const HOUR: Millis = HARNESS_MODELS_SWEEP.as_millis() as Millis;

    fn node(n: u8) -> NodeId {
        NodeId::parse(&format!("nod_01JD{n:022}")).unwrap()
    }

    /// The harnesses the record is owed word of, and whether that is that no
    /// node lists any; owed no more.
    fn owed(lists: &HarnessLists) -> Vec<(String, bool)> {
        let mut state = lists.held();
        let dirty = std::mem::take(&mut state.dirty);
        dirty.into_iter().map(|harness| (harness.clone(), state.none.contains(&harness))).collect()
    }

    fn listing(lists: &HarnessLists, harness: &str) -> Vec<String> {
        lists.held().lists.get(harness).into_iter().flatten().map(|(node, _)| node.clone()).collect()
    }

    /// A list goes a week after it came, hour by hour looked for; a harness
    /// none lists is said so once, and only a week after lists were first
    /// kept, until one lists it again.
    #[test]
    fn a_list_goes_a_week_after_it_came_and_none_left_is_said_once() {
        let lists = HarnessLists::new(0);
        lists.put(&node(1), "codex", vec![model("gpt-a", &[])], 0);
        lists.put(&node(2), "codex", vec![model("gpt-b", &[])], HOUR);
        assert_eq!(owed(&lists), [("codex".to_owned(), false)]);
        for now in (HOUR..WEEK).step_by(HOUR as usize) {
            lists.sweep(now);
            assert!(owed(&lists).is_empty(), "nothing to say at {now}");
        }
        lists.sweep(WEEK);
        assert_eq!(listing(&lists, "codex"), [node(2).to_string()]);
        let said = owed(&lists);
        assert!(said.contains(&("codex".to_owned(), false)), "the rest of its lists: {said:?}");
        assert!(said.contains(&("muse".to_owned(), true)), "none listed it in a week: {said:?}");
        lists.sweep(WEEK + HOUR);
        assert_eq!(owed(&lists), [("codex".to_owned(), true)], "none left; the others were said");
        lists.sweep(WEEK + 2 * HOUR);
        assert!(owed(&lists).is_empty(), "once");
        lists.put(&node(1), "codex", vec![model("gpt-a", &[])], WEEK + 2 * HOUR);
        assert_eq!(owed(&lists), [("codex".to_owned(), false)]);
    }

    /// The hub's machine slept for longer than a list counts, its nodes with
    /// it: they have the settle time to list again before any goes.
    #[test]
    fn a_machine_that_slept_gives_its_nodes_time_to_come_back() {
        let lists = HarnessLists::new(0);
        lists.put(&node(1), "muse", vec![model("muse-wonder-1.0", &[])], 0);
        lists.put(&node(2), "muse", vec![model("muse-spark-1.3", &[])], 0);
        owed(&lists);
        lists.sweep(HOUR);
        let woke = 2 * WEEK;
        lists.sweep(woke);
        assert_eq!(listing(&lists, "muse").len(), 2, "only just awake");
        lists.put(&node(1), "muse", vec![model("muse-wonder-1.0", &[])], woke + 1);
        owed(&lists);
        const { assert!(HARNESS_MODELS_SETTLE_MS <= HOUR) };
        lists.sweep(woke + HOUR);
        assert_eq!(listing(&lists, "muse"), [node(1).to_string()], "the one that did not come back");
        assert!(owed(&lists).contains(&("muse".to_owned(), false)));
    }

    /// What the record is told next at `now`, until there is nothing more:
    /// each harness, how many models, and whether what is not listed is kept
    /// and whether none lists any.
    fn told(lists: &HarnessLists, now: Millis) -> Vec<(String, usize, bool, bool)> {
        std::iter::from_fn(|| lists.next(now)).map(|said| (said.harness, said.models.len(), said.keep_unlisted, said.none_listed)).collect()
    }

    /// A node that lost its access lists nothing at once, the only one that
    /// listed a harness too: no week is waited for one that never comes back.
    #[test]
    fn the_last_list_of_a_node_with_no_access_is_said_to_be_none_at_once() {
        let settled = HARNESS_MODELS_SETTLE_MS;
        let lists = HarnessLists::new(0);
        lists.put(&node(1), "muse", vec![model("muse-wonder-1.0", &[])], 0);
        lists.put(&node(1), "codex", vec![model("gpt-a", &[])], 0);
        lists.put(&node(2), "codex", vec![model("gpt-b", &[])], 0);
        assert_eq!(told(&lists, settled), [("codex".to_owned(), 2, false, false), ("muse".to_owned(), 1, false, false)]);
        lists.forget(&node(1));
        assert_eq!(told(&lists, settled), [("codex".to_owned(), 1, false, false), ("muse".to_owned(), 0, false, true)]);
        lists.forget(&node(1));
        assert!(told(&lists, settled).is_empty(), "once");
        // Another node lists it after all.
        lists.put(&node(2), "muse", vec![model("muse-spark-1.3", &[])], settled);
        assert_eq!(told(&lists, settled), [("muse".to_owned(), 1, false, false)]);
    }

    /// A list still on its way from a node as it lost its access is never
    /// taken, in the file neither: no harness has a list of it again, one
    /// said to be listed by none stays so, and other nodes' count as before.
    #[test]
    fn a_list_that_comes_after_its_node_lost_its_access_is_never_taken() {
        let settled = HARNESS_MODELS_SETTLE_MS;
        let dir = std::env::temp_dir().join(format!("pill-harness-late-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("harness-models.json");
        let lists = HarnessLists::new(0);
        lists.keep_at(file.clone());
        lists.put(&node(1), "muse", vec![model("muse-wonder-1.0", &[])], 0);
        lists.put(&node(1), "codex", vec![model("gpt-a", &[])], 0);
        lists.put(&node(2), "codex", vec![model("gpt-b", &[])], 0);
        told(&lists, settled);
        lists.forget(&node(1));
        assert_eq!(told(&lists, settled), [("codex".to_owned(), 1, false, false), ("muse".to_owned(), 0, false, true)]);
        for harness in ["muse", "codex", "claude-code"] {
            lists.put(&node(1), harness, vec![model("late", &[])], settled);
            assert!(!listing(&lists, harness).contains(&node(1).to_string()), "{harness}");
        }
        assert!(told(&lists, settled).is_empty(), "nothing to say of it");
        assert!(lists.held().none.contains("muse"), "still listed by none");
        lists.save();
        assert!(!std::fs::read_to_string(&file).unwrap().contains(node(1).as_str()));
        lists.put(&node(2), "muse", vec![model("muse-spark-1.3", &[])], settled);
        assert_eq!(told(&lists, settled), [("muse".to_owned(), 1, false, false)]);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A clock by which the hub settles in the middle of the writer's first
    /// pass: as soon as that owes the record a harness, and for good. It
    /// counts how often it is read.
    struct SettlesMidPass {
        lists: Arc<HarnessLists>,
        settled: AtomicBool,
        reads: AtomicUsize,
    }

    impl Clock for SettlesMidPass {
        fn now(&self) -> Millis {
            self.reads.fetch_add(1, Ordering::SeqCst);
            if !self.lists.held().owed.is_empty() {
                self.settled.store(true, Ordering::SeqCst);
            }
            if self.settled.load(Ordering::SeqCst) { HARNESS_MODELS_SETTLE_MS } else { 0 }
        }
    }

    /// The hub settles while the writer is busy telling the record a list
    /// that keeps what is not on it: what that left owed is told at once
    /// after, with no list, sweep or hour to wait for, and the model no node
    /// lists any more goes.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn what_is_owed_is_told_at_once_where_the_hub_settles_during_a_pass() {
        let dir = scratch("settles-mid-pass");
        let (record, owner, _, _transcripts) = with_a_node(&dir).await;
        let add = serde_json::from_value(serde_json::json!({ "name": "codex", "version": "1" })).unwrap();
        record.apply(Envelope::new("codex", Actor::Member { member: owner }, Command::HarnessAdd(add))).await.unwrap();
        let before = HarnessModelsDiscovered { harness: "codex".into(), models: vec![model("gpt-a", &[]), model("gpt-b", &[])], keep_unlisted: false, none_listed: false };
        record.hub("before", Command::HubHarnessModelsDiscovered(before)).await.unwrap();
        let rows = || async { record.read(|store| store.all::<pill_proto::Model>()).await.unwrap().into_iter().map(|row| row.name).collect::<Vec<_>>() };
        assert_eq!(rows().await.len(), 2);

        let lists = Arc::new(HarnessLists::new(0));
        lists.put(&node(1), "codex", vec![model("gpt-a", &[])], 0);
        let clock = Arc::new(SettlesMidPass { lists: lists.clone(), settled: AtomicBool::new(false), reads: AtomicUsize::new(0) });
        let writer = {
            let (lists, record, clock) = (lists.clone(), record.clone(), clock.clone());
            tokio::spawn(async move { lists.write(&record, clock.as_ref()).await })
        };
        let until = tokio::time::Instant::now() + Duration::from_secs(10);
        while rows().await != ["gpt-a"] {
            assert!(tokio::time::Instant::now() < until, "still {:?}, owed {:?}", rows().await, lists.held().owed);
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert!(clock.settled.load(Ordering::SeqCst));
        assert!(lists.held().owed.is_empty());
        writer.abort();
        let _ = std::fs::remove_dir_all(dir);
    }

    /// What the record does not take once the hub has settled stays owed for
    /// the next word of any list, or sweep: the writer tries once for each,
    /// and never over and over by itself.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn what_the_record_does_not_take_is_not_tried_over_and_over() {
        let lists = Arc::new(HarnessLists::new(0));
        lists.put(&node(1), "codex", vec![model("gpt-a", &[])], 0);
        let clock = Arc::new(SettlesMidPass { lists: lists.clone(), settled: AtomicBool::new(true), reads: AtomicUsize::new(0) });
        let writer = {
            let (lists, clock) = (lists.clone(), clock.clone());
            tokio::spawn(async move { lists.write(&crate::record::Record::stopped(), clock.as_ref()).await })
        };
        // At rest: the clock is read no more.
        let rests = || async {
            let until = tokio::time::Instant::now() + Duration::from_secs(10);
            loop {
                let reads = clock.reads.load(Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(200)).await;
                if reads > 0 && clock.reads.load(Ordering::SeqCst) == reads {
                    return reads;
                }
                assert!(tokio::time::Instant::now() < until, "still trying after {reads} looks at the clock");
            }
        };
        let first = rests().await;
        assert!(lists.held().owed.contains("codex"), "owed still");
        lists.wake.notify_one();
        // The writer may be slow to run on a busy machine: it is seen to
        // look again before it is seen to rest.
        let until = tokio::time::Instant::now() + Duration::from_secs(10);
        while clock.reads.load(Ordering::SeqCst) <= first {
            assert!(tokio::time::Instant::now() < until, "not tried again at the next word");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert!(rests().await > first, "at rest again, after it tried");
        assert!(lists.held().owed.contains("codex"));
        writer.abort();
    }

    /// While the hub settles nothing is removed, and all that was left in the
    /// record is owed it until then, a restart in between included.
    #[test]
    fn what_is_kept_while_the_hub_settles_is_owed_until_it_has() {
        let dir = std::env::temp_dir().join(format!("pill-harness-owed-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("harness-models.json");
        let owes = |lists: &HarnessLists| lists.held().owed.iter().cloned().collect::<Vec<_>>();
        let lists = HarnessLists::new(0);
        lists.keep_at(file.clone());
        lists.put(&node(1), "muse", vec![model("muse-wonder-1.0", &[])], 0);
        lists.put(&node(1), "codex", vec![model("gpt-a", &[])], 0);
        lists.put(&node(2), "codex", vec![model("gpt-b", &[])], 0);
        lists.forget(&node(1));
        assert_eq!(told(&lists, 1), [("codex".to_owned(), 1, true, false)], "muse waits: none is removed yet");
        assert_eq!(owes(&lists), ["codex", "muse"]);
        lists.save();

        let again = HarnessLists::new(2);
        again.keep_at(file.clone());
        assert_eq!(owes(&again), ["codex", "muse"]);
        assert_eq!(again.settles_in(2), Some(HARNESS_MODELS_SETTLE_MS));
        let settled = 2 + HARNESS_MODELS_SETTLE_MS;
        assert_eq!(again.settles_in(settled), None);
        let due = again.held().owed.clone();
        again.held().dirty.extend(due);
        assert_eq!(told(&again, settled), [("codex".to_owned(), 1, false, false), ("muse".to_owned(), 0, false, true)]);
        assert!(owes(&again).is_empty());
        again.save();
        let last = HarnessLists::new(settled);
        last.keep_at(file);
        assert!(owes(&last).is_empty(), "and never again");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Lists outlast the hub's restarts with the time they came, so one of a
    /// node that is gone still goes in its week however often the hub starts
    /// again; a file that does not read begins anew.
    #[test]
    fn lists_are_kept_across_restarts_with_when_they_came() {
        let dir = std::env::temp_dir().join(format!("pill-harness-lists-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("harness-models.json");
        let start = |at: Millis| {
            let lists = HarnessLists::new(at);
            lists.keep_at(file.clone());
            lists
        };
        let first = start(0);
        first.put(&node(1), "codex", vec![model("gpt-a", &["low"])], HOUR);
        first.put(&node(2), "codex", vec![model("gpt-b", &[])], HOUR);
        first.forget(&node(2));
        first.save();
        for day in 1..7 {
            let again = start(day * 24 * HOUR);
            assert_eq!(listing(&again, "codex"), [node(1).to_string()], "day {day}");
            assert!(owed(&again).is_empty(), "the record has it");
            again.sweep(day * 24 * HOUR + HOUR);
            assert_eq!(listing(&again, "codex").len(), 1, "day {day}");
        }
        let last = start(WEEK);
        last.sweep(WEEK + HOUR);
        assert!(owed(&last).contains(&("codex".to_owned(), true)));
        last.save();
        assert!(listing(&start(WEEK + HOUR), "codex").is_empty());

        std::fs::write(&file, "not json").unwrap();
        let anew = start(3 * WEEK);
        anew.sweep(3 * WEEK + HOUR);
        assert!(owed(&anew).is_empty(), "no week was watched yet");
        assert!(std::fs::read_to_string(&file).unwrap().contains(&format!("{}", 3 * WEEK)), "kept from then on");
        let _ = std::fs::remove_dir_all(dir);
    }

    fn model(id: &str, efforts: &[&str]) -> DiscoveredHarnessModel {
        DiscoveredHarnessModel { id: id.into(), efforts: efforts.iter().map(|e| (*e).to_owned()).collect(), ..DiscoveredHarnessModel::default() }
    }

    /// Two nodes whose Muse lists differ (another version, another plan):
    /// the record is told every model either lists, the same whichever
    /// came first, so none goes and comes back as they report in turn.
    #[test]
    fn the_union_of_nodes_lists_holds_every_model_whatever_order_they_came_in() {
        let a = vec![
            DiscoveredHarnessModel { is_default: true, context_window: Some(200_000), ..model("muse-wonder-1.0", &["low", "high"]) },
            model("muse-spark-1.3", &["low"]),
        ];
        let b = vec![
            model("muse-ember-1.1", &["max"]),
            DiscoveredHarnessModel { context_window: Some(1_000_000), max_output_tokens: Some(128_000), default_effort: Some("high".into()), ..model("muse-wonder-1.0", &["minimal", "max"]) },
        ];
        let one = BTreeMap::from([("nod_a".to_owned(), a.clone()), ("nod_b".to_owned(), b.clone())]);
        let mut other = BTreeMap::new();
        other.insert("nod_b".to_owned(), b);
        other.insert("nod_a".to_owned(), a);
        let union = harness_models_union(&one);
        assert_eq!(union, harness_models_union(&other));
        assert_eq!(union.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["muse-wonder-1.0", "muse-spark-1.3", "muse-ember-1.1"]);
        let wonder = &union[0];
        assert!(wonder.is_default);
        assert_eq!(wonder.efforts, ["minimal", "low", "high", "max"]);
        assert_eq!((wonder.context_window, wonder.max_output_tokens), (Some(1_000_000), Some(128_000)));
        assert_eq!(wonder.default_effort.as_deref(), Some("high"));
        assert!(harness_models_union(&BTreeMap::new()).is_empty());
    }

    /// A model's speeds are every speed any node lists, canonical and in
    /// order; a node listing none narrows nothing.
    #[test]
    fn the_union_of_nodes_lists_holds_every_speed() {
        let a = vec![DiscoveredHarnessModel { speeds: vec!["standard".into(), "fast".into()], ..model("m", &[]) }];
        let b = vec![DiscoveredHarnessModel { speeds: vec!["ultrafast".into(), "standard".into()], ..model("m", &[]) }];
        let c = vec![model("m", &[])];
        let union = harness_models_union(&BTreeMap::from([("nod_a".to_owned(), a), ("nod_b".to_owned(), b), ("nod_c".to_owned(), c)]));
        assert_eq!(union[0].speeds, ["standard", "fast", "ultrafast"]);
    }
}

/// A node's line that says nothing is pinged, then cut ([`SilentWatch`]),
/// and the hub's writes to a line that makes no room give up in time
/// ([`write_out_within`]): a half-dead TCP connection never holds a node as
/// connected, nor the hub's writer, for ever.
#[cfg(test)]
mod silent_cut_tests {
    use super::door_tests::{scratch, KEY};
    use super::*;
    use crate::outbox::TOO_FAR_BEHIND;
    use pill_proto::command::NodePair;
    use pill_proto::{Actor, Command, Envelope, Output};
    use tokio::io::AsyncReadExt;
    use tokio_tungstenite::tungstenite::protocol::Role;

    /// A hub, and beside it nodes' connections served under timeouts a test
    /// sets, whose ups and downs the test hears (`runner`); one node paired.
    struct World {
        hub: crate::Hub,
        nodes: Nodes,
        node: NodeId,
        owner: pill_proto::MemberId,
        runner: mpsc::UnboundedReceiver<Msg>,
        dir: std::path::PathBuf,
        /// The hub's clock: it moves only when a test moves it.
        clock: Arc<crate::ManualClock>,
    }

    impl World {
        async fn start(name: &str) -> World {
            Self::start_with(name, None).await
        }

        /// As [`World::start`], its nodes' connections served through
        /// `outbox` when given (else the hub's).
        async fn start_with(name: &str, outbox: Option<Outbox>) -> World {
            let dir = scratch(name);
            let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
            let config = crate::Config::at(&dir);
            let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
            let hub = crate::Hub::start(config, clock.clone()).await.unwrap();
            let pair = NodePair { id: None, name: "Studio".into(), public_key: crate::keys::digest(KEY) };
            let node = match hub.record.apply(Envelope::new("pair", Actor::Member { member: owner.clone() }, Command::NodePair(pair))).await.unwrap().output {
                Output::Created { row } => NodeId::parse(&row.id).unwrap(),
                other => panic!("{other:?}"),
            };
            crate::mirror(&hub.record, &hub.keys).await.unwrap();
            let (tx, runner) = mpsc::unbounded_channel();
            let past = crate::past::Past::open(&dir.join("silent-sessions.db")).unwrap();
            let nodes = Nodes::new(
                hub.keys.clone(),
                hub.transcripts.clone(),
                outbox.unwrap_or_else(|| hub.nodes.outbox().clone()),
                tx,
                clock.clone(),
                Duration::from_secs(5),
                NodeSettings::new(Default::default()),
                &hub.tools,
                past,
                Arc::new(crate::setup::Setup::with_forges(Vec::new())),
                hub.nodes.files(),
            );
            nodes.let_join(hub.record.clone());
            World { hub, nodes, node, owner, runner, dir, clock }
        }

        /// Whether the hub's runner hears `node` went away within `within`.
        async fn went_down(&mut self, node: &NodeId, within: Duration) -> bool {
            let until = tokio::time::Instant::now() + within;
            loop {
                match tokio::time::timeout_at(until, self.runner.recv()).await {
                    Ok(Some(Msg::NodeDown { node: down, .. })) if &down == node => return true,
                    Ok(Some(_)) => continue,
                    _ => return false,
                }
            }
        }

        /// Waits until `node` shows connected (`true`) or not.
        async fn online_becomes(&self, node: &NodeId, connected: bool, within: Duration) {
            let until = Instant::now() + within;
            while self.nodes.online().contains(node) != connected {
                assert!(Instant::now() < until, "{node} did not show connected = {connected} in {within:?}");
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        }

        /// Ends what the hub does by itself on this world's lines (its
        /// retention sweep at start asks for the purges owed, too), as its
        /// stop would: from now on only the world's own nodes send there.
        async fn quiet_hub(&mut self) {
            for task in self.hub.tasks.drain(..) {
                task.abort();
                let _ = task.await;
            }
        }

        async fn end(self) {
            self.hub.stop().await;
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn hello(node: &NodeId) -> String {
        serde_json::json!({
            "frame": "hello",
            "wire": WIRE_VERSION,
            "min_version": WIRE_MIN_VERSION,
            "max_version": WIRE_VERSION,
            "node": node,
            "key": KEY,
            "engine": "stand-in",
            "version": crate::config::VERSION,
        })
        .to_string()
    }

    /// `node` dials in saying `boot_id`, and how its last update ended where
    /// `updated`; shown connected, as its `welcomes`th time, once this returns.
    async fn dial_booted(world: &World, address: SocketAddr, node: &NodeId, boot_id: Option<&str>, updated: bool, welcomes: u64) -> NodeSocket {
        let mut said: serde_json::Value = serde_json::from_str(&hello(node)).unwrap();
        if let Some(boot_id) = boot_id {
            said["boot_id"] = boot_id.into();
        }
        if updated {
            said["update"] = serde_json::json!({ "id": "upd-1", "to": crate::config::VERSION, "state": "done" });
        }
        let (mut socket, _) = tokio_tungstenite::connect_async(format!("ws://{address}/")).await.unwrap();
        socket.send(Message::Text(said.to_string())).await.unwrap();
        let until = Instant::now() + Duration::from_secs(10);
        while world.nodes.inner.now.lock().unwrap().get(node).map_or(0, |now| now.welcomes) < welcomes {
            assert!(Instant::now() < until, "never shown connected");
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
        socket
    }

    /// An ask of `node` that waits on through a reconnect, once it went out
    /// on `socket`.
    async fn asks_on(world: &World, node: &NodeId, id: &'static str, socket: &mut NodeSocket) -> tokio::task::JoinHandle<Result<NodeFrame, String>> {
        let (files, to) = (world.nodes.inner.files.clone(), node.clone());
        let asked = tokio::spawn(async move {
            let order = HubFrame::ReadFile(pill_proto::wire::ReadFile { id: id.into(), path: "/a".into(), ..Default::default() });
            files.ask_within(&to, id.into(), order, Duration::from_secs(60)).await
        });
        let went_out = async {
            loop {
                match socket.next().await {
                    Some(Ok(Message::Text(text))) if text.contains(id) => return,
                    Some(Ok(_)) => {}
                    other => panic!("its line ended: {other:?}"),
                }
            }
        };
        tokio::time::timeout(Duration::from_secs(10), went_out).await.expect("the order went out");
        asked
    }

    /// A node that dials again as the same process keeps what was asked of it
    /// waiting, whatever its hello says of an update; one that is another
    /// process by now has it let go at once, as its machine went away. A node
    /// from before says no boot id: how its update ended tells instead.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn what_was_asked_of_a_node_is_let_go_only_once_it_is_another_process() {
        let world = World::start("boot-id").await;
        let (address, listening) = world.nodes.listen("127.0.0.1:0").await.unwrap();
        let node = world.node.clone();
        let mut welcomes = 0;
        // Each: what the node says as it is asked, what as it dials again,
        // and whether that is another process.
        let cases = [
            (Some("a"), (Some("a"), false), false),
            (Some("a"), (Some("a"), true), false),
            (Some("a"), (Some("b"), false), true),
            (Some("b"), (Some("c"), true), true),
            (None, (None, false), false),
            (None, (None, true), true),
            (None, (Some("d"), false), true),
        ];
        for (n, (before, (after, updated), restarted)) in cases.into_iter().enumerate() {
            welcomes += 1;
            let mut first = dial_booted(&world, address, &node, before, false, welcomes).await;
            let asked = asks_on(&world, &node, "files-before", &mut first).await;
            welcomes += 1;
            let mut second = dial_booted(&world, address, &node, after, updated, welcomes).await;
            let newer = asks_on(&world, &node, "files-after", &mut second).await;
            let answer = |id: &str| world.nodes.inner.files.answered(&node, NodeFrame::FilePiece(pill_proto::wire::FilePiece { id: id.into(), path: "/a".into(), ..Default::default() }));
            if !restarted {
                tokio::time::sleep(Duration::from_millis(100)).await;
                assert!(!asked.is_finished(), "case {n}: it waits on through the reconnect");
                answer("files-before");
            }
            let got = tokio::time::timeout(Duration::from_secs(5), asked).await.expect("heard at once").unwrap();
            if restarted {
                assert_eq!(got.err().as_deref(), Some(crate::files::MACHINE_WENT_AWAY), "case {n}");
            } else {
                assert!(matches!(got, Ok(NodeFrame::FilePiece(_))), "case {n}: {got:?}");
            }
            assert!(!newer.is_finished(), "case {n}: what went on the newer connection waits on");
            answer("files-after");
            assert!(newer.await.unwrap().is_ok(), "case {n}");
        }
        listening.abort();
        world.end().await;
    }

    /// A handoff's order that went out on a line that then dropped is sent
    /// again as its node dials back, a machine or a cloud sandbox's link: the
    /// fetch goes on, never waiting five minutes for an answer that cannot
    /// come. One that comes back as another process has it let go at once.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_handoffs_order_lost_with_its_line_reaches_the_node_as_it_dials_back() {
        use pill_proto::wire::{GitBundleStagePiece, GitBundleStaged, GitStageKind, GIT_HANDOFF_FEATURE, GIT_ORDER_REPLAY_FEATURE};
        async fn staged_on<S>(socket: &mut tokio_tungstenite::WebSocketStream<S>) -> HubFrame
        where
            S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
        {
            loop {
                let message = tokio::time::timeout(Duration::from_secs(10), socket.next()).await.expect("sent in time").expect("open").expect("read");
                let Message::Text(text) = message else { continue };
                if text.contains("git_bundle_stage_piece") {
                    return serde_json::from_str(&text).unwrap();
                }
            }
        }
        let says = [GIT_HANDOFF_FEATURE, GIT_ORDER_REPLAY_FEATURE];
        let world = World::start("order-replay").await;
        let inner = world.nodes.inner.clone();
        let order = HubFrame::GitBundleStagePiece(GitBundleStagePiece { id: "stage-1".into(), thread: ThreadId::parse("thr_01M7RXAANZ2SN60W5G9YW12PZC").unwrap(), kind: GitStageKind::Bundle, token: None, offset: 0, base64: "YWJj".into() });
        let asks = |to: &NodeId| {
            let (files, to, order) = (inner.files.clone(), to.clone(), order.clone());
            tokio::spawn(async move { files.ask_within(&to, "stage-1".into(), order, Duration::from_secs(300)).await })
        };
        let answer = |from: &NodeId| inner.files.answered(from, NodeFrame::GitBundleStaged(GitBundleStaged { id: "stage-1".into(), token: Some("gh-a".into()), received: 3, error: None }));
        let soon = |asked: tokio::task::JoinHandle<Result<NodeFrame, String>>| async move { tokio::time::timeout(Duration::from_secs(5), asked).await.expect("heard at once").unwrap() };

        // A machine.
        let (address, listening) = world.nodes.listen("127.0.0.1:0").await.unwrap();
        let node = world.node.clone();
        let dials = |boot: &'static str, welcomes: u64| {
            let (node, inner) = (node.clone(), inner.clone());
            async move {
                let mut said: serde_json::Value = serde_json::from_str(&hello(&node)).unwrap();
                said["boot_id"] = boot.into();
                said["features"] = serde_json::json!(says);
                let (mut socket, _) = tokio_tungstenite::connect_async(format!("ws://{address}/")).await.unwrap();
                socket.send(Message::Text(said.to_string())).await.unwrap();
                let until = Instant::now() + Duration::from_secs(10);
                while inner.now.lock().unwrap().get(&node).map_or(0, |now| now.welcomes) < welcomes {
                    assert!(Instant::now() < until, "never shown connected");
                    tokio::time::sleep(Duration::from_millis(2)).await;
                }
                socket
            }
        };
        let mut first = dials("a", 1).await;
        let asked = asks(&node);
        assert_eq!(staged_on(&mut first).await, order);
        drop(first);
        let mut second = dials("a", 2).await;
        assert_eq!(staged_on(&mut second).await, order, "the same order, under its id");
        answer(&node);
        assert!(matches!(soon(asked).await, Ok(NodeFrame::GitBundleStaged(_))));
        let asked = asks(&node);
        staged_on(&mut second).await;
        drop(second);
        let _third = dials("b", 3).await;
        assert_eq!(soon(asked).await.err().as_deref(), Some(crate::files::MACHINE_WENT_AWAY), "another process");
        listening.abort();

        // A cloud sandbox's link, still the hub's while it is away.
        let mut ids = pill_proto::IdGen::new();
        let link: NodeId = ids.id(2);
        inner.outbox.register_sandbox(&link, ids.id(1), "sb".into(), ids.id(1));
        let (mut sandbox, serving) = sandbox_saying(&world, &link, &says).await;
        let asked = asks(&link);
        assert_eq!(staged_on(&mut sandbox).await, order);
        drop(sandbox);
        over(serving).await;
        let (mut sandbox, serving) = sandbox_saying(&world, &link, &says).await;
        assert_eq!(staged_on(&mut sandbox).await, order);
        answer(&link);
        assert!(matches!(soon(asked).await, Ok(NodeFrame::GitBundleStaged(_))));
        let asked = asks(&link);
        staged_on(&mut sandbox).await;
        drop(sandbox);
        over(serving).await;
        inner.files.link_booted(&link, Some("another".into()));
        let (sandbox, serving) = sandbox_saying(&world, &link, &says).await;
        assert_eq!(soon(asked).await.err().as_deref(), Some(crate::files::MACHINE_WENT_AWAY), "another process");
        drop(sandbox);
        over(serving).await;
        world.end().await;
    }

    /// SEC-3A H-3: a connection closed to make room for another never takes a
    /// join token with it: it is let in before the token is spent, and where
    /// its place was given away already the token is left for its next dial.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_join_token_is_spent_only_on_a_connection_let_in() {
        use crate::knocks::{Knocks, Room, GRACE};
        let world = World::start("join-let-in").await;
        let (record, inner) = (&world.hub.record, &world.nodes.inner);
        let token = "pm_a-good-token";
        let digest = crate::keys::digest(token);
        let made = pill_proto::command::NodeJoinToken { multi: false, expires: None, max_uses: None, digest: digest.clone() };
        record.apply(Envelope::new("token", Actor::Member { member: world.owner.clone() }, Command::NodeJoinToken(made))).await.unwrap();
        let joining: Hello = {
            let mut said: serde_json::Value = serde_json::from_str(&hello(&pill_proto::IdGen::new().id(5))).unwrap();
            said["key"] = "the joining machine's own key, long enough".into();
            said["join"] = token.into();
            serde_json::from_value(said).unwrap()
        };

        let knocks = Knocks::new("tests", Room { each: 1, elsewhere: 1, here: 1 });
        let peer = "192.0.2.7".parse().unwrap();
        let (given_away, _) = knocks.enter(peer).unwrap();
        tokio::time::sleep(GRACE + Duration::from_millis(100)).await;
        let (kept, mut turn) = knocks.enter(peer).expect("the first gives way");
        let why = inner.join(&joining, "192.0.2.7", &mut Some(given_away)).await.unwrap_err();
        assert!(why.starts_with(CHECK_AGAIN), "told to dial again: {why}");
        assert!(lets_in(record, &digest).await, "the token was spent");

        let mut place = Some(kept);
        inner.join(&joining, "192.0.2.7", &mut place).await.expect("its next dial joins");
        assert!(place.is_none(), "let in as it joined");
        assert!(!lets_in(record, &digest).await, "used once");
        let (_next, _) = knocks.enter(peer).expect("its place is free");
        assert!(tokio::time::timeout(Duration::from_millis(50), turn.is_over()).await.is_err(), "and it is never put out");

        // A made-up token lets nobody in: its connection keeps its place.
        let made_up = Hello { join: Some("pm_made-up".into()), ..joining };
        let other = Knocks::new("tests", Room { each: 1, elsewhere: 1, here: 1 });
        let mut place = Some(other.enter(peer).unwrap().0);
        inner.join(&made_up, "192.0.2.7", &mut place).await.unwrap_err();
        assert!(place.is_some());
        world.end().await;
    }

    /// One WebSocket frame read off the raw line, below tungstenite, so a
    /// ping is seen and never answered: its opcode and its payload, unmasked.
    /// None once the line has closed.
    async fn raw_frame<R: tokio::io::AsyncRead + Unpin>(line: &mut R) -> Option<(u8, Vec<u8>)> {
        let mut head = [0u8; 2];
        line.read_exact(&mut head).await.ok()?;
        let opcode = head[0] & 0x0f;
        let len = match head[1] & 0x7f {
            126 => {
                let mut len = [0u8; 2];
                line.read_exact(&mut len).await.ok()?;
                u64::from(u16::from_be_bytes(len))
            }
            127 => {
                let mut len = [0u8; 8];
                line.read_exact(&mut len).await.ok()?;
                u64::from_be_bytes(len)
            }
            n => u64::from(n),
        };
        let mut mask = [0u8; 4];
        let masked = head[1] & 0x80 != 0;
        if masked {
            line.read_exact(&mut mask).await.ok()?;
        }
        let mut payload = vec![0u8; usize::try_from(len).ok()?];
        line.read_exact(&mut payload).await.ok()?;
        if masked {
            for (n, byte) in payload.iter_mut().enumerate() {
                *byte ^= mask[n % 4];
            }
        }
        Some((opcode, payload))
    }

    const TEXT: u8 = 0x1;
    const CLOSE: u8 = 0x8;
    const PING: u8 = 0x9;

    /// What a half-dead peer hears until the hub closes its line: whether
    /// it was welcomed first, when the first ping came, and the close's
    /// reason with when it came.
    struct Heard {
        welcomed: bool,
        pinged: Option<Duration>,
        closed: Option<(Duration, String)>,
    }

    async fn hear_until_closed<R: tokio::io::AsyncRead + Unpin>(line: &mut R, within: Duration) -> Heard {
        let began = Instant::now();
        let mut heard = Heard { welcomed: false, pinged: None, closed: None };
        let mut first_text = true;
        while heard.closed.is_none() {
            let left = within.saturating_sub(began.elapsed());
            let Ok(Some((opcode, payload))) = tokio::time::timeout(left, raw_frame(line)).await else { break };
            match opcode {
                TEXT if first_text => {
                    first_text = false;
                    heard.welcomed = matches!(serde_json::from_slice::<HubFrame>(&payload), Ok(HubFrame::Welcome(_)));
                }
                PING => {
                    heard.pinged.get_or_insert(began.elapsed());
                }
                CLOSE => heard.closed = Some((began.elapsed(), String::from_utf8_lossy(payload.get(2..).unwrap_or_default()).into_owned())),
                _ => {}
            }
        }
        heard
    }

    /// HC-M1 (Step 4, P2-1/M2/M3): a sandbox's link away for good leaves
    /// nothing kept by its id: its gate on reads, whether it takes the hub's
    /// skills, everything its files noted at its welcome
    /// ([`crate::files::Files::forget_node`]), and its drops for gaps once
    /// none of them counts (its sandbox no longer the hub's here; one still
    /// counting is kept across its ends, see
    /// `a_sandbox_links_gap_drops_are_capped_across_its_own_drops`). But a
    /// link that dialled back at once, live again under a new connection,
    /// keeps what it said anew in its hello.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_links_entries_go_once_it_is_away_and_stay_while_it_is_back() {
        let world = World::start("forget-link").await;
        let grants = Arc::new(crate::hub_skills::SkillGrants::default());
        world.nodes.serve_skills(std::sync::Weak::new(), grants.clone());
        let inner = &world.nodes.inner;
        let link: NodeId = pill_proto::IdGen::new().id(1);
        let every: Vec<String> = [
            pill_proto::wire::FILES_V2_FEATURE,
            pill_proto::wire::HARNESS_SIGN_IN_FEATURE,
            pill_proto::wire::HARNESS_UPDATES_FEATURE,
            pill_proto::wire::HUB_SKILLS_FEATURE,
            pill_proto::wire::GIT_HANDOFF_FEATURE,
            pill_proto::integrations_exec::INTEGRATION_EXEC_FEATURE,
        ]
        .iter()
        .map(|feature| (*feature).to_owned())
        .collect();
        let said = |inner: &Inner| {
            inner.files.note_features(&link, &every, true);
            inner.files.note_carries(&link, &pill_proto::wire::Carries::default());
            inner.files.note_root_named(&link, "/work");
            inner.note_hub_skills(&link, &every);
            drop(inner.reads.enter(&link));
            inner.gap_closes.lock().unwrap().entry(link.clone()).or_default();
        };
        let gates = inner.reads.nodes();
        let kept = |inner: &Inner| (inner.files.holds(&link), inner.reads.nodes() > gates, inner.gap_closes.lock().unwrap().contains_key(&link), grants.speaks(&link));
        said(inner);
        assert_eq!(kept(inner), (true, true, true, true), "what its hello said is kept while it is here");

        // Dialled back at once: a newer connection is live when the old
        // one's end comes to let go. What it said anew stays.
        let (line, _rx) = inner.outbox.line();
        inner.outbox.put(&link, 7, line);
        inner.link_went_away(&link);
        assert_eq!(kept(inner), (true, true, true, true), "a link live again keeps all it said anew");

        // Away for good: nothing of it is left.
        assert!(inner.outbox.take(&link, 7));
        inner.link_went_away(&link);
        assert_eq!(kept(inner), (false, false, false, false), "away for good: its files' entries (every one), its gate on reads, its drops for gaps (none counting) and its word on the hub's skills all go");
        world.end().await;
    }

    /// A piece of `thread` far ahead of what the hub holds of it: a gap.
    fn ahead_of(thread: &ThreadId) -> NodeFrame {
        NodeFrame::Entry(pill_proto::wire::EntryFrame {
            thread: thread.clone(),
            seq: 50,
            at: 1,
            block: 0,
            open: false,
            entry: Some(pill_proto::transcript::EntryBody::Text { text: "ahead".into() }),
            detail: None,
            turn: None,
            ask: None,
            retract: false,
        })
    }

    /// A sandbox's link served on connection `conn` takes `frame`, and, if
    /// that drops it, ends as its serving does: the connection forgotten
    /// and, away, what is kept of it by its id let go. With the connection's
    /// queue, whose end must be held for the connection to count as live.
    async fn link_takes(inner: &Arc<Inner>, link: &NodeId, conn: u64, frame: NodeFrame) -> (Option<String>, mpsc::Receiver<Out>) {
        let (line, rx) = inner.outbox.line();
        inner.outbox.put(link, conn, line);
        let taken = inner.take_frame(link, &SentCatalogs::default(), Some(conn), frame, false, true).await;
        if taken.is_some() && inner.outbox.take(link, conn) {
            inner.link_went_away(link);
        }
        (taken, rx)
    }

    /// `itm_01MA0VQ7V7KKM5G8AP4F86A88H`: a sandbox's link dropped for a gap
    /// dials back under the same id, and keeps its drops of the window: it
    /// is dropped at most [`NODE_GAP_CLOSES_MAX`] times in it over all the
    /// threads it runs, never [`GAP_RETRIES`] times for each. Past that, a
    /// gap is recorded at once and the line stays up. Once the window has
    /// passed with it away, nothing of it is kept.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_sandbox_links_gap_drops_are_capped_across_its_own_drops() {
        let mut world = World::start("link-gap-budget").await;
        let inner = world.nodes.inner.clone();
        let mut ids = pill_proto::IdGen::new();
        let link: NodeId = ids.id(1);
        let threads: Vec<ThreadId> = (0..3).map(|_| ids.id(1)).collect();
        inner.outbox.register_sandbox(&link, ids.id(1), "sb-1".into(), threads[0].clone());
        for thread in &threads {
            world.hub.transcripts.set(thread, Meta::Link(Some(link.clone())));
        }
        let mut conn = 0;
        // Its own thread and a helper's, each dropped for its retries: the
        // window's drops are spent, each one followed by the link dialling
        // back under the same id.
        for thread in [&threads[0], &threads[0], &threads[1], &threads[1]] {
            conn += 1;
            let (why, _queue) = link_takes(&inner, &link, conn, ahead_of(thread)).await;
            assert!(why.as_deref().is_some_and(|why| why.contains("send again")), "{why:?}");
            world.clock.advance(1_000);
        }
        // A third thread's gap: recorded, and the line stays up.
        conn += 1;
        let (why, _queue) = link_takes(&inner, &link, conn, ahead_of(&threads[2])).await;
        assert_eq!(why, None, "its drops of the window are spent, though it dialled back after each");
        assert_eq!(inner.outbox.connection(&link), Some(conn), "the line stays up");
        assert_eq!(world.hub.transcripts.view(&threads[2]).unwrap().gap_at, 1, "the gap is recorded at once");
        let mut gaps = Vec::new();
        while let Ok(msg) = world.runner.try_recv() {
            if let Msg::Gap { node, thread, at } = msg {
                gaps.push((node, thread, at));
            }
        }
        assert_eq!(gaps, vec![(link.clone(), threads[2].clone(), 1)]);

        // Away past the window: nothing of it is kept, and it would be
        // dropped again as a link never dropped.
        assert!(inner.outbox.take(&link, conn));
        world.clock.advance(NODE_GAP_WINDOW_MS);
        inner.link_went_away(&link);
        assert!(!inner.gap_closes.lock().unwrap().contains_key(&link), "away past the window: its drops go");
        world.end().await;
    }

    /// A sandbox let go or destroyed leaves none of its gap drops behind,
    /// whether it was away when it went or connected, and even while they
    /// are within the window. Another link's drops (and a node's) stay.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_sandbox_let_go_leaves_no_gap_drops_behind() {
        let world = World::start("link-gap-gone").await;
        let inner = world.nodes.inner.clone();
        let mut ids = pill_proto::IdGen::new();
        let (away, connected, other): (NodeId, NodeId, NodeId) = (ids.id(1), ids.id(1), ids.id(1));
        for link in [&away, &connected, &other] {
            let thread: ThreadId = ids.id(1);
            inner.outbox.register_sandbox(link, ids.id(1), "sb".into(), thread.clone());
            world.hub.transcripts.set(&thread, Meta::Link(Some(link.clone())));
            assert!(link_takes(&inner, link, 1, ahead_of(&thread)).await.0.is_some());
        }
        let node = world.node.clone();
        inner.gap_closes.lock().unwrap().entry(node.clone()).or_default().ask(world.clock.now());
        let kept = |link: &NodeId| inner.gap_closes.lock().unwrap().contains_key(link);
        assert!(kept(&away) && kept(&connected) && kept(&other), "dropped for a gap, each keeps its drop while it may dial back");

        // Away when it is let go.
        world.nodes.forget_sandbox(&away, "the thread's sandbox is let go");
        assert!(!kept(&away), "let go while away: its drops go");
        // Connected when it is destroyed: its connection is cut, never
        // taken back by its serving.
        let (line, _rx) = inner.outbox.line();
        inner.outbox.put(&connected, 2, line);
        world.nodes.forget_sandbox(&connected, "the thread's sandbox was destroyed");
        assert!(!inner.outbox.take(&connected, 2), "its serving finds its connection gone");
        assert!(!kept(&connected), "destroyed while connected: its drops go");
        assert!(!inner.outbox.is_sandbox_link(&connected));

        assert!(kept(&other) && kept(&node), "another link's drops, and a node's, stay");
        world.end().await;
    }

    /// A node's drops for gaps are as before: kept whatever its
    /// connections do, capped within the window, and a sandbox link's end
    /// lets none of them go while they count.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_nodes_gap_drops_stay_as_before() {
        let mut world = World::start("node-gap-budget").await;
        let inner = world.nodes.inner.clone();
        let node = world.node.clone();
        let mut ids = pill_proto::IdGen::new();
        let threads: Vec<ThreadId> = (0..3).map(|_| ids.id(1)).collect();
        let mut conn = 0;
        let mut takes = |inner: Arc<Inner>, thread: ThreadId| {
            conn += 1;
            let node = node.clone();
            async move {
                let (line, _rx) = inner.outbox.line();
                inner.outbox.put(&node, conn, line);
                let taken = inner.take_frame(&node, &SentCatalogs::default(), Some(conn), ahead_of(&thread), false, false).await;
                if taken.is_some() {
                    assert!(inner.outbox.take(&node, conn));
                }
                taken
            }
        };
        for thread in [&threads[0], &threads[0], &threads[1], &threads[1]] {
            assert!(takes(inner.clone(), thread.clone()).await.is_some());
        }
        // A sandbox's link ending meanwhile lets none of the node's drops go.
        let link: NodeId = ids.id(1);
        inner.outbox.register_sandbox(&link, ids.id(1), "sb".into(), ids.id(1));
        inner.link_went_away(&link);
        assert_eq!(takes(inner.clone(), threads[2].clone()).await, None, "its drops of the window are spent");
        assert_eq!(world.hub.transcripts.view(&threads[2]).unwrap().gap_at, 1, "the gap is recorded at once");
        assert!(std::iter::from_fn(|| world.runner.try_recv().ok()).any(|msg| matches!(msg, Msg::Gap { node: n, .. } if n == node)));
        // Past the window, it may be dropped again.
        world.clock.advance(NODE_GAP_WINDOW_MS);
        let thread: ThreadId = ids.id(1);
        assert!(takes(inner.clone(), thread).await.is_some(), "a new window");
        world.end().await;
    }

    /// The nodes' port, held as the hub starts: no dial is taken until nodes
    /// are let in (refused on Linux, left unanswered on macOS), no one else
    /// can bind it, and it is the same socket that then listens, so none is
    /// refused after one was taken. Where another already listens, it cannot
    /// be held.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_held_port_is_refused_until_it_is_listened_on_and_never_after() {
        let world = World::start("held-port").await;
        let held = HeldPort::hold("127.0.0.1:0").await.unwrap();
        let at = held.socket.local_addr().unwrap();
        let dial = || tokio::net::TcpStream::connect(at);
        match tokio::time::timeout(Duration::from_millis(500), dial()).await {
            Ok(Ok(_)) => panic!("a dial was taken before it is listened on"),
            Ok(Err(err)) => assert_eq!(err.kind(), std::io::ErrorKind::ConnectionRefused),
            Err(_) if cfg!(target_os = "linux") => panic!("Linux refuses it at once"),
            Err(_) => {}
        }
        let other = socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::STREAM, None).unwrap();
        assert_eq!(other.bind(&at.into()).expect_err("held").kind(), std::io::ErrorKind::AddrInUse);

        let (address, listening) = world.nodes.listen_on(held).unwrap();
        assert_eq!(address, at);
        for _ in 0..20 {
            dial().await.expect("listened on");
        }
        let why = HeldPort::hold(&at.to_string()).await.err().expect("listened on by another");
        assert!(why.to_string().starts_with(&at.to_string()), "it names the port: {why}");
        assert!(!why.address_missing(), "a port in use is no missing address: {why}");
        listening.abort();
        world.end().await;
    }

    /// An address this machine does not have now, and has later (a tailnet's,
    /// as Tailscale comes up after the hub): waited for, said while it is,
    /// and nodes are then taken there with no restart. Ended, it lets the
    /// port go.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn nodes_are_taken_at_a_missing_address_once_it_is_there() {
        // TEST-NET-1: no machine's own.
        let missing = HeldPort::hold("192.0.2.1:7421").await.err().expect("no machine has it");
        assert!(missing.address_missing() && missing.to_string().starts_with("192.0.2.1:7421: "), "{missing}");

        let world = World::start("missing-address").await;
        let mcp = with_mcp(&world);
        // Any free port, known once it is held: one picked before could be
        // taken by another test meanwhile. Where every 127.* address is this
        // machine's, one the other tests' ports are not on.
        let free = if cfg!(target_os = "linux") { "127.0.0.2:0" } else { "127.0.0.1:0" };
        let at: Arc<Mutex<Option<SocketAddr>>> = Arc::default();
        let there = Arc::new(AtomicBool::new(false));
        let waits: Arc<Mutex<Vec<Option<String>>>> = Arc::default();
        let listening = tokio::spawn({
            let (nodes, at, there, waits) = (world.nodes.clone(), at.clone(), there.clone(), waits.clone());
            async move {
                let hold = || async {
                    let address = if there.load(Ordering::Acquire) { free } else { "192.0.2.1:7421" };
                    HeldPort::hold(address).await.inspect(|held| *at.lock().unwrap() = Some(held.socket.local_addr().unwrap()))
                };
                nodes.listen_once_there(Duration::from_millis(20), hold, |why| waits.lock().unwrap().push(why)).await;
            }
        });
        tokio::time::sleep(Duration::from_millis(200)).await;
        let said = waits.lock().unwrap().clone();
        assert!(matches!(&said[..], [Some(why)] if why.starts_with("192.0.2.1:7421: ")), "said once, however often it is tried: {said:?}");
        assert_eq!(*at.lock().unwrap(), None, "nothing is held yet");
        assert!(!mcp.listening(), "no host can dial back in yet");
        there.store(true, Ordering::Release);
        let within = tokio::time::Instant::now() + Duration::from_secs(10);
        // Told only once it listens, a moment after a dial could get in.
        while waits.lock().unwrap().last() != Some(&None) {
            assert!(tokio::time::Instant::now() < within, "it waits still: {:?}", waits.lock().unwrap());
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let at = at.lock().unwrap().expect("held");
        tokio::net::TcpStream::connect(at).await.expect("nodes are taken");
        assert!(mcp.listening(), "MCP hosts are awaited from now");
        listening.abort();
        let _ = listening.await;
        // Let go with the task. With the other tests beside it the port is
        // sometimes in use a moment more; a listener left behind would have
        // it for good.
        let within = tokio::time::Instant::now() + Duration::from_secs(5);
        while let Err(err) = std::net::TcpListener::bind(at) {
            assert!(tokio::time::Instant::now() < within, "the port is not let go with the task: {err}");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        world.end().await;
    }

    /// The live incident: a node's side of its TCP line wedged, the hub's
    /// side open. The node says nothing and answers no ping, though its
    /// line still carries the hub's frames to it. The hub pings it once it
    /// has been silent, cuts it once it stays silent after, says it went
    /// away, and the node dials again cleanly.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn silent_node_is_pinged_then_cut_on_half_dead_link() {
        let mut world = World::start("silent-cut").await;
        let (ping_after, grace) = (Duration::from_millis(150), Duration::from_millis(150));
        world.nodes.set_link_timeouts(ping_after, grace, Duration::from_millis(500));
        let (address, listening) = world.nodes.listen("127.0.0.1:0").await.unwrap();
        let node = world.node.clone();

        let tcp = tokio::net::TcpStream::connect(address).await.unwrap();
        let (mut socket, _) = tokio_tungstenite::client_async(format!("ws://{address}/"), tcp).await.unwrap();
        // Sent through tungstenite, which never reads again: from here the
        // line is read below it, so no ping is ever answered.
        socket.send(Message::Text(hello(&node))).await.unwrap();
        let heard = hear_until_closed(socket.get_mut(), Duration::from_secs(10)).await;
        assert!(heard.welcomed, "welcomed first");
        let pinged = heard.pinged.expect("the hub pinged the silent node");
        let (closed_at, why) = heard.closed.expect("the hub closed the silent node's line");
        assert!(why.contains("silent"), "closed for its silence: {why:?}");
        assert!(pinged < closed_at, "pinged ({pinged:?}) before the cut ({closed_at:?})");
        assert!(closed_at >= ping_after + grace - Duration::from_millis(20), "cut only after the ping and its grace: {closed_at:?}");
        assert!(closed_at < Duration::from_secs(3), "cut promptly: {closed_at:?}");
        // The line itself ends.
        let ended = tokio::time::timeout(Duration::from_secs(10), raw_frame(socket.get_mut())).await;
        assert!(matches!(ended, Ok(None)), "the hub let the line go");

        assert!(world.went_down(&node, Duration::from_secs(5)).await, "the hub said the node went away");
        world.online_becomes(&node, false, Duration::from_secs(5)).await;

        // It dials again, and is welcomed as ever.
        let (mut again, _) = tokio_tungstenite::connect_async(format!("ws://{address}/")).await.unwrap();
        again.send(Message::Text(hello(&node))).await.unwrap();
        let welcome = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                match again.next().await {
                    Some(Ok(Message::Text(text))) => return serde_json::from_str::<HubFrame>(&text).ok(),
                    Some(Ok(_)) => continue,
                    _ => return None,
                }
            }
        })
        .await
        .expect("an answer to the hello again");
        assert!(matches!(welcome, Some(HubFrame::Welcome(_))), "welcomed again");
        world.online_becomes(&node, true, Duration::from_secs(5)).await;

        drop(again);
        listening.abort();
        world.end().await;
    }

    /// The watchdog's restore the hub read as it started
    /// ([`crate::transcripts::Transcripts::restored`]) is named in a node's
    /// welcome while it is recent, and not once it is a day past: the
    /// window in which the hub takes a thread it holds nothing of as its
    /// node's.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_welcome_names_the_restore_only_while_it_is_recent() {
        use pill_proto::wire::{HubRestored, HUB_RESTORE_RECENT_MS};
        let world = World::start("welcome-restored").await;
        let (address, listening) = world.nodes.listen("127.0.0.1:0").await.unwrap();
        let node = world.node.clone();
        let welcomed = || {
            let node = node.clone();
            async move {
                let (mut socket, _) = tokio_tungstenite::connect_async(format!("ws://{address}/")).await.unwrap();
                socket.send(Message::Text(hello(&node))).await.unwrap();
                let frame = tokio::time::timeout(Duration::from_secs(10), async {
                    loop {
                        match socket.next().await {
                            Some(Ok(Message::Text(text))) => return serde_json::from_str::<HubFrame>(&text).ok(),
                            Some(Ok(_)) => continue,
                            _ => return None,
                        }
                    }
                })
                .await
                .expect("an answer to the hello");
                match frame {
                    Some(HubFrame::Welcome(welcome)) => (socket, welcome),
                    other => panic!("not welcomed: {other:?}"),
                }
            }
        };

        // A restore a day past: named in no welcome.
        world.hub.transcripts.restored(HubRestored { id: "r0".into(), at: crate::now_ms() - HUB_RESTORE_RECENT_MS - 1, copy_at: 0 });
        let (socket, welcome) = welcomed().await;
        assert_eq!(welcome.restored, None, "a restore long past is never named");
        world.online_becomes(&node, true, Duration::from_secs(5)).await;
        drop(socket);
        world.online_becomes(&node, false, Duration::from_secs(5)).await;

        // A restore a minute ago: named whole.
        let recent = HubRestored { id: "r1".into(), at: crate::now_ms() - 60_000, copy_at: crate::now_ms() - 120_000 };
        world.hub.transcripts.restored(recent.clone());
        let (socket, welcome) = welcomed().await;
        assert_eq!(welcome.restored, Some(recent), "a recent restore is named");

        drop(socket);
        listening.abort();
        world.end().await;
    }

    /// R1 of #18886: a node that says the leased grant a turn ran on, with
    /// its end, is known to say the grant of every turn
    /// ([`crate::grants::Grants::note_turn_grant`]); dialling back on the
    /// same version keeps that, on another it is learnt again.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_node_that_says_a_turns_lease_is_known_to_until_it_comes_back_on_another_version() {
        let world = World::start("grant-reporting").await;
        let grants = crate::grants::Grants::new();
        world.nodes.set_grants(grants.clone());
        let (address, listening) = world.nodes.listen("127.0.0.1:0").await.unwrap();
        let node = world.node.clone();
        let dial = |version: &'static str| {
            let node = node.clone();
            async move {
                let (mut socket, _) = tokio_tungstenite::connect_async(format!("ws://{address}/")).await.unwrap();
                let mut said: serde_json::Value = serde_json::from_str(&hello(&node)).unwrap();
                said["version"] = serde_json::json!(version);
                socket.send(Message::Text(said.to_string())).await.unwrap();
                let welcome = tokio::time::timeout(Duration::from_secs(10), async {
                    loop {
                        match socket.next().await {
                            Some(Ok(Message::Text(text))) => return serde_json::from_str::<HubFrame>(&text).ok(),
                            Some(Ok(_)) => continue,
                            _ => return None,
                        }
                    }
                })
                .await
                .expect("an answer to the hello");
                assert!(matches!(welcome, Some(HubFrame::Welcome(_))), "welcomed on {version}");
                socket
            }
        };
        let mut socket = dial("0.1.1-redpill.12").await;
        world.online_becomes(&node, true, Duration::from_secs(5)).await;
        assert!(!grants.node_reports_grants(&node), "not known before it says one");
        let grant = serde_json::json!({ "account": "pill-router:ag-a", "token_digest": pill_proto::wire::TurnGrant::token_digest_of("tok-a") });
        let started = serde_json::json!({
            "frame": "entry", "thread": "thr_01JD0000000000000000000001", "seq": 1, "at": 1_900_000_000_000_i64,
            "turn": { "mark": "started", "harness": "antigravity", "grant": grant },
        });
        let ended = serde_json::json!({
            "frame": "entry", "thread": "thr_01JD0000000000000000000001", "seq": 2, "at": 1_900_000_000_001_i64,
            "turn": { "mark": "ended", "outcome": "completed", "how": "done", "grant": grant },
        });
        assert!(matches!(serde_json::from_value::<NodeFrame>(started.clone()), Ok(NodeFrame::Entry(_))), "a turn's start");
        assert!(matches!(serde_json::from_value::<NodeFrame>(ended.clone()), Ok(NodeFrame::Entry(_))), "a turn's end");
        socket.send(Message::Text(started.to_string())).await.unwrap();
        socket.send(Message::Text(ended.to_string())).await.unwrap();
        let until = Instant::now() + Duration::from_secs(5);
        while !grants.node_reports_grants(&node) {
            assert!(Instant::now() < until, "the node is known to say its grants");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        // Back on the same version: kept.
        drop(socket);
        world.online_becomes(&node, false, Duration::from_secs(5)).await;
        let socket = dial("0.1.1-redpill.12").await;
        world.online_becomes(&node, true, Duration::from_secs(5)).await;
        assert!(grants.node_reports_grants(&node), "the same version: kept");
        // Back on another: learnt again.
        drop(socket);
        world.online_becomes(&node, false, Duration::from_secs(5)).await;
        let socket = dial("0.1.1-redpill.1").await;
        world.online_becomes(&node, true, Duration::from_secs(5)).await;
        assert!(!grants.node_reports_grants(&node), "another version: learnt again");
        drop(socket);
        listening.abort();
        world.end().await;
    }

    /// A turn's end on `thread` that failed with `error` on `grant`, as its
    /// node sends it.
    fn failed_end(thread: &str, seq: u64, how: Option<pill_proto::wire::TurnEnd>, error: &str, grant: &pill_proto::wire::TurnGrant) -> NodeFrame {
        let frame = serde_json::json!({
            "frame": "entry", "thread": thread, "seq": seq, "at": 1_900_000_000_000_i64,
            "turn": { "mark": "ended", "outcome": "failed", "error": error, "how": how, "grant": grant },
        });
        serde_json::from_value(frame).unwrap()
    }

    /// `itm_01MAG0T162`: a turn that failed at a limit on a leased account
    /// is told to pill-router as its end is read off the wire, with no
    /// runner hearing of it (none reads this one's grants): the node's lease
    /// is let go and the account left out of every other turn's leases by
    /// the time the frame is taken. The runner, coming to it later, accounts
    /// for the turn's tries as ever and sends no second report; nor does the
    /// same end sent again.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_leased_turns_limit_is_told_to_the_router_as_its_end_is_read_and_once() {
        use crate::grants::tests::{bound, failed_of, feedback_told, granted_on_lease, leased_answer, spoiled_out, told_at_least, turn, Router, BANNER, HOUR, THREAD};
        use crate::Clock as _;
        const SIBLING: &str = "thr_01JD0000000000000000000002";
        let world = World::start("early-lease-failure").await;
        let now = world.clock.now();
        let router = Router::start(vec![leased_answer("ag-1", "ya29.one", now + HOUR), (200, serde_json::json!({ "ok": true }))]).await;
        let grants = Arc::new(router.grants(None, None));
        world.nodes.set_grants(grants.clone());
        let (node, sibling) = (world.node.clone(), NodeId::parse("nod_01JD0000000000000000000009").unwrap());
        granted_on_lease(&grants, &node, turn(THREAD, "m1"), now).await;
        let grant = bound("ag-1", "ya29.one");
        let sent = SentCatalogs::default();
        let end = || failed_end(THREAD, 1, Some(pill_proto::wire::TurnEnd::Failed), BANNER, &grant);

        assert_eq!(world.nodes.inner.take_frame(&node, &sent, None, end(), false, false).await, None);
        // At once, on the reader's own task.
        assert_eq!(spoiled_out(&grants, &node), Some(("ag-1".to_owned(), "ya29.one".to_owned(), true)), "let go as the end was read");
        let next = grants.lease_needed(&sibling, "antigravity", &Default::default(), &[], &turn(SIBLING, "s1"), now).expect("another node's turn leases");
        assert_eq!(next.exclude_accounts, vec!["ag-1".to_owned()], "left out of every thread's");
        let next = grants.lease_needed(&node, "antigravity", &Default::default(), &[], &turn(SIBLING, "s1"), now).expect("not handed the spent lease");
        assert_eq!(next.exclude_accounts, vec!["ag-1".to_owned()]);
        told_at_least(&router, 1).await;
        let told = feedback_told(&router);
        let session = format!("node:{node}");
        assert_eq!((told[0].body["account_id"].as_str(), told[0].body["outcome"].as_str(), told[0].body["session"].as_str()), (Some("ag-1"), Some("quota_exhausted"), Some(session.as_str())));
        assert_eq!(failed_of(&grants, THREAD), None, "the turn's own tries are the runner's to count");

        // The runner comes to it, most of a minute later.
        let failure = crate::grants::TurnFailure {
            thread: THREAD,
            message: Some("m1"),
            turn: Some("turn-1"),
            harness: Some("antigravity"),
            node: Some(&node),
            error: BANNER,
            stopped: false,
            now: now + 57_000,
            grant: Some(&grant),
        };
        let reported = grants.report_failed_turn_with(failure).expect("a leased failure");
        assert!(reported.rotate && !reported.banned);
        reported.done.await.unwrap();
        assert_eq!(failed_of(&grants, THREAD), Some((vec!["ag-1".to_owned()], 1)));
        assert_eq!(feedback_told(&router).len(), 1, "no second report");

        // Its node sends the end again: taken already.
        assert_eq!(world.nodes.inner.take_frame(&node, &sent, None, end(), false, false).await, None);
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(feedback_told(&router).len(), 1, "a repeat is not told");
        world.end().await;
    }

    /// What a failed turn's error says of its leased account is read before
    /// its end is taken: however long that takes, no thread is held up by it.
    /// Its lease is let go all the same by the time the end is taken.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_failed_leases_error_is_read_with_no_thread_held_up() {
        use crate::grants::tests::{bound, granted_on_lease, leased_answer, spoiled_out, turn, Router, HOUR};
        use crate::Clock as _;
        let world = World::start("early-lease-long-error").await;
        let (node, inner, now) = (world.node.clone(), world.nodes.inner.clone(), world.clock.now());
        // An error that takes long to read: a wait named over and over, and
        // never said.
        let mut error = format!("429 Too Many Requests: {}", "retry after ".repeat(1_000));
        let takes = loop {
            let began = Instant::now();
            assert!(crate::grant_broker::outcome_of(&error).is_some(), "a limit");
            let took = began.elapsed();
            if took >= Duration::from_millis(300) {
                break took;
            }
            if error.len() > 2 << 20 {
                // However long, it is read at once: nothing could be held up.
                return world.end().await;
            }
            error = error.repeat(2);
        };
        let ok = || (200, serde_json::json!({ "ok": true }));
        let router = Router::start(vec![leased_answer("ag-1", "ya29.one", now + HOUR), ok(), ok(), ok()]).await;
        let grants = Arc::new(router.grants(None, None));
        world.nodes.set_grants(grants.clone());
        let grant = bound("ag-1", "ya29.one");
        granted_on_lease(&grants, &node, turn("thr_01JD0000000000000000000030", "m1"), now).await;
        // The longest any thread is waited for as an end is taken. Looked at
        // more than once: a busy machine may hold up the one that looks.
        let mut longest = Duration::MAX;
        for n in 0..3 {
            let end = failed_end(&format!("thr_01JD000000000000000000003{n}"), 1, Some(pill_proto::wire::TurnEnd::Failed), &error, &grant);
            let over = Arc::new(AtomicBool::new(false));
            let (began, looking) = std::sync::mpsc::channel();
            let looks = {
                let (inner, over) = (inner.clone(), over.clone());
                std::thread::spawn(move || {
                    let (any, mut longest) = (pill_proto::IdGen::new().id(1), Duration::ZERO);
                    began.send(()).unwrap();
                    while !over.load(Ordering::SeqCst) {
                        let asked = Instant::now();
                        inner.transcripts.last_said(&any);
                        longest = longest.max(asked.elapsed());
                        std::thread::sleep(Duration::from_micros(200));
                    }
                    longest
                })
            };
            looking.recv().unwrap();
            assert_eq!(inner.take_frame(&node, &SentCatalogs::default(), None, end, false, false).await, None);
            assert_eq!(spoiled_out(&grants, &node).map(|(_, _, spoiled)| spoiled), Some(true), "told as its end was taken");
            over.store(true, Ordering::SeqCst);
            longest = longest.min(looks.join().unwrap());
            if longest < takes / 4 {
                break;
            }
        }
        assert!(longest < takes / 4, "held up for {longest:?}, where its error takes {takes:?} to read");
        world.end().await;
    }

    /// `itm_01MAG0T162`: ends that say nothing of a leased account now are
    /// not told as they are read, and let go of no lease: one stopped or
    /// cut, one accounted for already, a late end of a turn the hub cut, one
    /// on no lease, a request Google refused (the runner's alone), and one
    /// that is no limit.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn an_end_that_blames_no_lease_is_not_told_as_it_is_read() {
        use crate::grants::tests::{bound, feedback_told, granted_on_lease, leased_answer, spoiled_out, told_at_least, turn, Router, BANNER, HOUR};
        use crate::transcripts::Meta;
        use crate::Clock as _;
        use pill_proto::wire::TurnEnd;
        const REFUSED: &str = "Antigravity ended the turn on a provider error: Request contains an invalid argument.";
        let world = World::start("early-lease-guards").await;
        let now = world.clock.now();
        let router = Router::start(vec![leased_answer("ag-1", "ya29.one", now + HOUR), (200, serde_json::json!({ "ok": true }))]).await;
        let grants = Arc::new(router.grants(None, None));
        world.nodes.set_grants(grants.clone());
        let node = world.node.clone();
        let leased = bound("ag-1", "ya29.one");
        let own = pill_proto::wire::TurnGrant { account: "Antigravity Ultra".into(), ..leased.clone() };
        let sent = SentCatalogs::default();
        let failed = Some(TurnEnd::Failed);
        let cases = [
            ("cut", Some(TurnEnd::Cut), BANNER, &leased, None),
            ("stopped", Some(TurnEnd::Stopped), BANNER, &leased, None),
            ("accounted for", failed, BANNER, &leased, Some(Meta::Told(2))),
            ("late, of a cut turn", failed, BANNER, &leased, Some(Meta::Cut(1))),
            ("on no lease", failed, BANNER, &own, None),
            ("a refused request", failed, REFUSED, &leased, None),
            ("no limit", failed, "the model said something wrong", &leased, None),
        ];
        let take = |frame: NodeFrame| world.nodes.inner.take_frame(&node, &sent, None, frame, false, false);
        for (n, (what, how, error, grant, meta)) in cases.into_iter().enumerate() {
            let id = format!("thr_01JD000000000000000000001{n}");
            granted_on_lease(&grants, &node, turn(&id, "m1"), now).await;
            let started = serde_json::json!({ "frame": "entry", "thread": id, "seq": 1, "at": now, "turn": { "mark": "started", "harness": "antigravity" } });
            assert_eq!(take(serde_json::from_value(started).unwrap()).await, None);
            if let Some(meta) = meta {
                world.hub.transcripts.set_durable(&ThreadId::parse(&id).unwrap(), meta).await;
            }
            assert_eq!(take(failed_end(&id, 2, how, error, grant)).await, None);
            assert_eq!(spoiled_out(&grants, &node).map(|(_, _, spoiled)| spoiled), Some(false), "{what}: the lease is kept");
            assert_eq!(grants.lease_needed(&node, "antigravity", &Default::default(), &[], &turn(&id, "m2"), now), None, "{what}: no account left out");
        }
        // One that does is told, and it alone.
        let id = "thr_01JD0000000000000000000020";
        granted_on_lease(&grants, &node, turn(id, "m1"), now).await;
        assert_eq!(take(failed_end(id, 1, None, BANNER, &leased)).await, None);
        assert_eq!(spoiled_out(&grants, &node).map(|(_, _, spoiled)| spoiled), Some(true));
        told_at_least(&router, 1).await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(feedback_told(&router).len(), 1);
        world.end().await;
    }

    /// Review 1 M1 of the R1 fix: a node is learnt to say its grants from a
    /// turn's end alone, the mark a failure is blamed from; a start that
    /// says one, or an end that says none, teaches nothing.
    #[test]
    fn a_node_is_learnt_to_say_its_grants_from_a_turns_end_alone() {
        use pill_proto::wire::{TurnGrant, TurnMark, TurnOutcome};
        let grant = TurnGrant { account: "pill-router:ag-a".into(), token_digest: TurnGrant::token_digest_of("tok-a"), auth_rejected: false };
        let started = TurnMark::Started { harness: Some("antigravity".into()), model: None, member: false, grant: Some(grant.clone()), turn_id: None };
        let ended = |grant| TurnMark::Ended { outcome: TurnOutcome::Failed, error: Some("429".into()), how: None, grant, prompt_persisted: false, turn_id: None };
        assert_eq!(super::grant_said_at_end(Some(&started)), None, "a start");
        assert_eq!(super::grant_said_at_end(Some(&ended(None))), None, "an end with none");
        assert_eq!(super::grant_said_at_end(Some(&ended(Some(grant.clone())))), Some(&grant));
        assert_eq!(super::grant_said_at_end(None), None);
    }

    /// A node that says nothing but answers the hub's pings (as tungstenite
    /// does, on its own) is alive: pinged each time it goes quiet, never cut.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn node_answering_probe_ping_with_pong_stays_connected() {
        let mut world = World::start("silent-pong").await;
        world.nodes.set_link_timeouts(Duration::from_millis(100), Duration::from_millis(300), Duration::from_millis(500));
        let (address, listening) = world.nodes.listen("127.0.0.1:0").await.unwrap();
        let node = world.node.clone();

        let (mut socket, _) = tokio_tungstenite::connect_async(format!("ws://{address}/")).await.unwrap();
        socket.send(Message::Text(hello(&node))).await.unwrap();
        let pings = Arc::new(AtomicUsize::new(0));
        let closed = Arc::new(AtomicBool::new(false));
        let reading = {
            let (pings, closed) = (pings.clone(), closed.clone());
            tokio::spawn(async move {
                while let Some(message) = socket.next().await {
                    match message {
                        Ok(Message::Ping(_)) => {
                            pings.fetch_add(1, Ordering::SeqCst);
                        }
                        Ok(Message::Close(_)) | Err(_) => break,
                        Ok(_) => {}
                    }
                }
                closed.store(true, Ordering::SeqCst);
            })
        };
        world.online_becomes(&node, true, Duration::from_secs(5)).await;
        tokio::time::sleep(Duration::from_millis(1_500)).await;

        assert!(pings.load(Ordering::SeqCst) >= 3, "pinged each time it went quiet: {}", pings.load(Ordering::SeqCst));
        assert!(!closed.load(Ordering::SeqCst), "its line stays open");
        assert!(world.nodes.online().contains(&node), "still connected");
        while let Ok(msg) = world.runner.try_recv() {
            assert!(!matches!(msg, Msg::NodeDown { .. }), "never said to have gone away");
        }

        reading.abort();
        listening.abort();
        world.end().await;
    }

    /// A cloud sandbox's link the hub dialled goes the same way: silent, it
    /// is pinged, then cut, and said to have gone away.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn silent_sandbox_link_is_pinged_then_cut() {
        let mut world = World::start("silent-sandbox").await;
        let (ping_after, grace) = (Duration::from_millis(150), Duration::from_millis(150));
        world.nodes.set_link_timeouts(ping_after, grace, Duration::from_millis(500));
        let link: NodeId = pill_proto::IdGen::new().id(1);
        let thread = ThreadId::parse("thr_01M7RXAANZ2SN60W5G9YW12PZC").unwrap();

        let (hub_end, sandbox_end) = tokio::io::duplex(1 << 16);
        let (hub_end, progress) = Tracked::new(hub_end);
        let socket: Socket = tokio_tungstenite::WebSocketStream::from_raw_socket(Box::new(hub_end) as Box<dyn Line>, Role::Client, None).await;
        let mut sandbox = tokio_tungstenite::WebSocketStream::from_raw_socket(sandbox_end, Role::Server, None).await;
        let (welcomed_tx, welcomed_rx) = tokio::sync::oneshot::channel();
        let serving = {
            let (nodes, link) = (world.nodes.clone(), link.clone());
            tokio::spawn(async move { nodes.serve_sandbox(link, thread, socket, progress, None, welcomed_tx, false, false, crate::config::VERSION).await })
        };
        sandbox.send(Message::Text(hello(&link))).await.unwrap();
        let heard = hear_until_closed(sandbox.get_mut(), Duration::from_secs(10)).await;
        assert_eq!(welcomed_rx.await.unwrap(), Ok(crate::config::VERSION.to_owned()));
        assert!(heard.welcomed, "welcomed first");
        let pinged = heard.pinged.expect("the hub pinged the silent link");
        let (closed_at, said) = heard.closed.expect("the hub closed the silent link");
        assert!(said.contains("silent"), "{said:?}");
        assert!(pinged < closed_at && closed_at >= ping_after + grace - Duration::from_millis(20), "{pinged:?} {closed_at:?}");

        let why = tokio::time::timeout(Duration::from_secs(10), serving).await.expect("the link's serving ends").unwrap();
        assert!(why.contains("silent"), "{why:?}");
        assert!(world.went_down(&link, Duration::from_secs(5)).await, "the hub said the link went away");
        world.end().await;
    }

    /// A cloud sandbox's link is never in `now`: what it says is read from
    /// its hello while it is connected ([`Nodes::says`]), only the features
    /// the hub knows, and no longer once it went away.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_sandbox_links_features_are_read_while_it_is_connected() {
        let world = World::start("link-says").await;
        let link: NodeId = pill_proto::IdGen::new().id(1);
        let thread = ThreadId::parse("thr_01M7RXAANZ2SN60W5G9YW12PZC").unwrap();
        assert!(!world.nodes.says(&link, pill_proto::wire::CONSULT_DETACH_FEATURE), "nothing before it connects");
        let (hub_end, sandbox_end) = tokio::io::duplex(1 << 16);
        let (hub_end, progress) = Tracked::new(hub_end);
        let socket: Socket = tokio_tungstenite::WebSocketStream::from_raw_socket(Box::new(hub_end) as Box<dyn Line>, Role::Client, None).await;
        let mut sandbox = tokio_tungstenite::WebSocketStream::from_raw_socket(sandbox_end, Role::Server, None).await;
        let (welcomed_tx, welcomed_rx) = tokio::sync::oneshot::channel();
        let serving = {
            let (nodes, link) = (world.nodes.clone(), link.clone());
            tokio::spawn(async move { nodes.serve_sandbox(link, thread, socket, progress, None, welcomed_tx, false, false, crate::config::VERSION).await })
        };
        let mut said: serde_json::Value = serde_json::from_str(&hello(&link)).unwrap();
        said["features"] = serde_json::json!([pill_proto::wire::CONSULT_DETACH_FEATURE, "not-a-feature-of-the-hubs"]);
        sandbox.send(Message::Text(said.to_string())).await.unwrap();
        assert_eq!(welcomed_rx.await.unwrap(), Ok(crate::config::VERSION.to_owned()));
        let until = Instant::now() + Duration::from_secs(5);
        while !world.nodes.says(&link, pill_proto::wire::CONSULT_DETACH_FEATURE) {
            assert!(Instant::now() < until, "the link's features are read once it is welcomed");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(!world.nodes.says(&link, "not-a-feature-of-the-hubs"), "only the features the hub knows");
        assert!(!world.nodes.says(&link, pill_proto::wire::READ_ONLY_CONSULT_FEATURE), "only what it said");
        assert!(world.nodes.connected_now().iter().all(|(id, _)| id != &link), "never a node");
        drop(sandbox);
        tokio::time::timeout(Duration::from_secs(10), serving).await.expect("the link's serving ends").unwrap();
        assert!(!world.nodes.says(&link, pill_proto::wire::CONSULT_DETACH_FEATURE), "no longer once it went away");
        world.end().await;
    }

    /// A cloud sandbox's `NodeUp` is queued to the runner before its
    /// welcome resolves: whatever the link waiting on `welcomed` starts as
    /// it resolves (`Msg::SandboxReady`, a turn dispatched on it) comes
    /// after that `NodeUp`, never settled by a stale one queued behind it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_sandbox_links_node_up_is_queued_before_its_welcome_resolves() {
        let mut world = World::start("sandbox-node-up-first").await;
        let link: NodeId = pill_proto::IdGen::new().id(1);
        let thread = ThreadId::parse("thr_01M7RXAANZ2SN60W5G9YW12PZC").unwrap();
        let (hub_end, sandbox_end) = tokio::io::duplex(1 << 16);
        let (hub_end, progress) = Tracked::new(hub_end);
        let socket: Socket = tokio_tungstenite::WebSocketStream::from_raw_socket(Box::new(hub_end) as Box<dyn Line>, Role::Client, None).await;
        let mut sandbox = tokio_tungstenite::WebSocketStream::from_raw_socket(sandbox_end, Role::Server, None).await;
        let (welcomed_tx, welcomed_rx) = tokio::sync::oneshot::channel();
        let serving = {
            let (nodes, link) = (world.nodes.clone(), link.clone());
            tokio::spawn(async move { nodes.serve_sandbox(link, thread, socket, progress, None, welcomed_tx, false, false, crate::config::VERSION).await })
        };
        sandbox.send(Message::Text(hello(&link))).await.unwrap();
        // What the hub writes is read off as it comes, never left to fill the line.
        let reading = tokio::spawn(async move { while let Some(Ok(_)) = sandbox.next().await {} });
        let said = tokio::time::timeout(Duration::from_secs(10), welcomed_rx).await.expect("welcomed in time").unwrap();
        assert_eq!(said, Ok(crate::config::VERSION.to_owned()));
        // At the instant the welcome resolved, its `NodeUp` is already queued.
        let mut up = None;
        while let Ok(msg) = world.runner.try_recv() {
            if let Msg::NodeUp { node, conn, .. } = msg {
                if node == link {
                    up = Some(conn);
                }
            }
        }
        assert!(up.is_some(), "the link's NodeUp was queued before its welcome resolved");
        reading.abort();
        serving.abort();
        world.end().await;
    }

    /// A sandbox server older than the release the hub gives its
    /// sandboxes now (a newer one its machines took, the hub itself still
    /// on its own) is refused before its welcome, as stale, so a woken or
    /// re-dialled sandbox is upgraded in one pass; never one with a turn
    /// open on it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_sandbox_older_than_the_sandboxes_release_is_refused_before_its_welcome() {
        let world = World::start("sandbox-stale-release").await;
        let newer = crate::sandbox_bin::newer_release(&crate::sandbox_bin::hub_release());
        for allow_older in [false, true] {
            let link: NodeId = pill_proto::IdGen::new().id(1);
            let thread = ThreadId::parse("thr_01M7RXAANZ2SN60W5G9YW12PZC").unwrap();
            let (hub_end, sandbox_end) = tokio::io::duplex(1 << 16);
            let (hub_end, progress) = Tracked::new(hub_end);
            let socket: Socket = tokio_tungstenite::WebSocketStream::from_raw_socket(Box::new(hub_end) as Box<dyn Line>, Role::Client, None).await;
            let mut sandbox = tokio_tungstenite::WebSocketStream::from_raw_socket(sandbox_end, Role::Server, None).await;
            let (welcomed_tx, welcomed_rx) = tokio::sync::oneshot::channel();
            let serving = {
                let (nodes, link, newer) = (world.nodes.clone(), link.clone(), newer.clone());
                tokio::spawn(async move { nodes.serve_sandbox(link, thread, socket, progress, None, welcomed_tx, false, allow_older, &newer).await })
            };
            sandbox.send(Message::Text(hello(&link))).await.unwrap();
            let said = tokio::time::timeout(Duration::from_secs(10), welcomed_rx).await.expect("answered in time").unwrap();
            if allow_older {
                assert_eq!(said, Ok(crate::config::VERSION.to_owned()), "kept for the turn open on it");
            } else {
                let why = said.expect_err("refused before its welcome");
                assert!(sandbox_stale(&why), "{why}");
                assert!(why.contains(&newer) && why.contains(" on a "), "names the sandboxes' release: {why}");
            }
            drop(sandbox);
            let _ = tokio::time::timeout(Duration::from_secs(10), serving).await;
        }
        world.end().await;
    }

    /// A cloud sandbox's link, served as the hub serves one, saying
    /// `features` in its hello: the sandbox's end, and the serving's end.
    async fn sandbox_saying(world: &World, link: &NodeId, features: &[&str]) -> (tokio_tungstenite::WebSocketStream<tokio::io::DuplexStream>, tokio::task::JoinHandle<String>) {
        sandbox_of(world, link, ThreadId::parse("thr_01M7RXAANZ2SN60W5G9YW12PZC").unwrap(), features).await
    }

    /// [`sandbox_saying`], `thread`'s.
    async fn sandbox_of(world: &World, link: &NodeId, thread: ThreadId, features: &[&str]) -> (tokio_tungstenite::WebSocketStream<tokio::io::DuplexStream>, tokio::task::JoinHandle<String>) {
        let (hub_end, sandbox_end) = tokio::io::duplex(1 << 20);
        let (hub_end, progress) = Tracked::new(hub_end);
        let socket: Socket = tokio_tungstenite::WebSocketStream::from_raw_socket(Box::new(hub_end) as Box<dyn Line>, Role::Client, None).await;
        let mut sandbox = tokio_tungstenite::WebSocketStream::from_raw_socket(sandbox_end, Role::Server, None).await;
        let (welcomed_tx, welcomed_rx) = tokio::sync::oneshot::channel();
        let serving = {
            let (nodes, link) = (world.nodes.clone(), link.clone());
            tokio::spawn(async move { nodes.serve_sandbox(link, thread, socket, progress, None, welcomed_tx, false, false, crate::config::VERSION).await })
        };
        let mut said: serde_json::Value = serde_json::from_str(&hello(link)).unwrap();
        said["features"] = serde_json::json!(features);
        sandbox.send(Message::Text(said.to_string())).await.unwrap();
        assert_eq!(tokio::time::timeout(Duration::from_secs(10), welcomed_rx).await.expect("welcomed in time").unwrap(), Ok(crate::config::VERSION.to_owned()));
        (sandbox, serving)
    }

    /// The skills a sandbox's thread would be given there are packed as its
    /// link is welcomed, before any turn or any read of it: those its thread
    /// may have alone, and none for a link that takes no skills.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_sandboxs_skills_are_packed_as_its_link_is_welcomed() {
        let world = World::start("sandbox-skills-packed").await;
        let owner = Actor::Member { member: world.owner.clone() };
        let does = |id: &str, name: &str, args: serde_json::Value| {
            let command: Command = serde_json::from_value(serde_json::json!({ "name": name, "args": args })).unwrap();
            let (record, envelope) = (world.hub.record.clone(), Envelope::new(id, owner.clone(), command));
            async move { record.apply(envelope).await.unwrap().output }
        };
        does("provider", "sandbox_provider.add", serde_json::json!({ "kind": "integrated", "plugin": "boat.dev", "credential": "boat-api-key" })).await;
        let pill_proto::Output::Created { row } = does("thread", "thread.create", serde_json::json!({ "title": "Boots" })).await else { panic!("a thread") };
        let thread: ThreadId = row.id.parse().unwrap();
        let way = world.hub.way.clone();
        let mut hashes = Vec::new();
        for (slug, runtime) in [("given", pill_proto::RuntimeScope::All), ("machines-only", pill_proto::RuntimeScope::Scoped { nodes: pill_proto::NodeScope::All, sandboxes: false, vms: false })] {
            let kept: Vec<pill_proto::SkillFileEntry> = ["SKILL.md", "more.md"]
                .iter()
                .map(|path| {
                    let bytes = format!("{slug} {path}");
                    pill_proto::SkillFileEntry { path: (*path).into(), sha256: way.skill_blobs.put(bytes.as_bytes()).unwrap(), size: bytes.len() as u64, executable: false }
                })
                .collect();
            hashes.push(pill_proto::skill_bundle_hash(&kept));
            let access = pill_proto::AccessPolicy { audience: pill_proto::AudienceScope::All, runtime };
            let create = Command::SkillCreate(pill_proto::SkillCreate { slug: slug.into(), name: slug.into(), access: Some(access), kept, ..Default::default() });
            world.hub.record.apply(Envelope::new(slug, owner.clone(), create)).await.unwrap();
        }
        let grants = Arc::new(crate::hub_skills::SkillGrants::default());
        world.nodes.serve_skills(Arc::downgrade(&way), grants.clone());
        let packed: Arc<Mutex<Vec<String>>> = Arc::default();
        *grants.packs.as_packed.lock().unwrap() = Some(Arc::new({
            let packed = packed.clone();
            move |hash| packed.lock().unwrap().push(hash.to_owned())
        }));
        let mut ids = pill_proto::IdGen::new();

        // One of before the hub's skills.
        let (_old_end, old) = sandbox_of(&world, &ids.id(1), thread.clone(), &[]).await;
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(packed.lock().unwrap().is_empty(), "nothing for a link that takes none");

        let (_end, serving) = sandbox_of(&world, &ids.id(1), thread, &[pill_proto::wire::HUB_SKILLS_FEATURE]).await;
        let until = Instant::now() + Duration::from_secs(10);
        while !grants.packs.holds(&hashes[0]) {
            assert!(Instant::now() < until, "never packed");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(*packed.lock().unwrap(), hashes[..1], "that one alone, once");
        old.abort();
        serving.abort();
        world.end().await;
    }

    /// A cloud sandbox's link is one ([`Nodes::is_sandbox_link`]) only
    /// while it is connected, and is heard from as a node's line is
    /// ([`Nodes::heard`]): from its welcome, again on whatever it says (a
    /// system job on it is never taken as stalled while it still talks),
    /// and nothing kept once it went away. A replaced connection's end
    /// never takes away a newer one's.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_sandbox_link_is_heard_from_while_it_is_connected() {
        let world = World::start("sandbox-heard").await;
        let link: NodeId = pill_proto::IdGen::new().id(1);
        assert!(!world.nodes.is_sandbox_link(&link), "nothing before it connects");
        assert_eq!(world.nodes.heard(&link), None);
        let welcomed_at = world.clock.now();
        let (mut sandbox, serving) = sandbox_saying(&world, &link, &[pill_proto::wire::READ_ONLY_CONSULT_FEATURE]).await;
        assert!(world.nodes.is_sandbox_link(&link), "a link, connected");
        assert!(world.nodes.connected_now().iter().all(|(id, _)| id != &link), "never a node");
        assert_eq!(world.nodes.heard(&link), Some(welcomed_at), "heard from its welcome");

        // Anything it says moves it on: a ping, then a frame.
        let later = world.clock.advance(7_000);
        sandbox.send(Message::Ping(Vec::new())).await.unwrap();
        let until = Instant::now() + Duration::from_secs(5);
        while world.nodes.heard(&link) != Some(later) {
            assert!(Instant::now() < until, "a ping is heard: {:?}", world.nodes.heard(&link));
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let latest = world.clock.advance(9_000);
        sandbox.send(Message::Text(serde_json::to_string(&NodeFrame::HarnessAnswer(pill_proto::wire::HarnessAnswer { id: "ask:none".into(), ..Default::default() })).unwrap())).await.unwrap();
        let until = Instant::now() + Duration::from_secs(5);
        while world.nodes.heard(&link) != Some(latest) {
            assert!(Instant::now() < until, "a frame is heard: {:?}", world.nodes.heard(&link));
            tokio::time::sleep(Duration::from_millis(20)).await;
        }

        // Gone: neither a link nor heard from any more.
        drop(sandbox);
        tokio::time::timeout(Duration::from_secs(10), serving).await.expect("the link's serving ends").unwrap();
        assert!(!world.nodes.is_sandbox_link(&link), "no longer once it went away");
        assert_eq!(world.nodes.heard(&link), None, "nothing kept of a link gone");

        // Replaced: the first connection's end leaves the newer one's.
        let moved: NodeId = pill_proto::IdGen::new().id(2);
        let (_first_end, first) = sandbox_saying(&world, &moved, &[]).await;
        let again = world.clock.advance(1_000);
        let (_second_end, _second) = sandbox_saying(&world, &moved, &[]).await;
        tokio::time::timeout(Duration::from_secs(10), first).await.expect("the replaced link's serving ends").unwrap();
        assert!(world.nodes.is_sandbox_link(&moved), "the newer connection is still in");
        assert_eq!(world.nodes.heard(&moved), Some(again), "the newer connection's word is kept");
        world.end().await;
    }

    /// Hill-Climb Wave 5A-Node: a cloud sandbox's link is never in
    /// `Inner::now`, so [`Nodes::says_now`] reads what its present
    /// connection said: true while it is connected and said it, false once
    /// it is gone or a newer connection did not say it, and a replaced
    /// connection's end never takes a newer one's features away.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_sandbox_link_says_only_what_its_present_connection_said() {
        let world = World::start("sandbox-says").await;
        let shapes = pill_proto::wire::TOOL_RUN_SHAPES_FEATURE;
        let ended = |serving: tokio::task::JoinHandle<String>| async move {
            tokio::time::timeout(Duration::from_secs(10), serving).await.expect("the replaced link's serving ends").unwrap()
        };

        // Said: true while connected, false once gone.
        let link: NodeId = pill_proto::IdGen::new().id(1);
        let (sandbox, serving) = sandbox_saying(&world, &link, &[shapes]).await;
        assert!(world.nodes.says_now(&link, shapes));
        assert!(!world.nodes.says_now(&link, "no_such_feature"));
        drop(sandbox);
        ended(serving).await;
        assert!(!world.nodes.says_now(&link, shapes), "gone: says nothing");

        // Not said: false.
        let quiet: NodeId = pill_proto::IdGen::new().id(2);
        let (_quiet_end, _quiet_serving) = sandbox_saying(&world, &quiet, &[]).await;
        assert!(!world.nodes.says_now(&quiet, shapes));

        // Said, then replaced by a connection that does not say it: false,
        // and the first's end (after the second's welcome) changes nothing.
        let moved: NodeId = pill_proto::IdGen::new().id(3);
        let (_first_end, first) = sandbox_saying(&world, &moved, &[shapes]).await;
        assert!(world.nodes.says_now(&moved, shapes));
        let (_second_end, _second) = sandbox_saying(&world, &moved, &[]).await;
        assert!(!world.nodes.says_now(&moved, shapes), "the newer connection did not say it");
        ended(first).await;
        assert!(!world.nodes.says_now(&moved, shapes));

        // Not said, then replaced by one that says it: the first's end
        // never takes the newer one's away.
        let back: NodeId = pill_proto::IdGen::new().id(4);
        let (_first_end, first) = sandbox_saying(&world, &back, &[]).await;
        let (_second_end, _second) = sandbox_saying(&world, &back, &[shapes]).await;
        ended(first).await;
        assert!(world.nodes.says_now(&back, shapes), "a replaced connection's end left the newer one's features");
        world.end().await;
    }

    /// A line whose peer reads nothing fills, and the hub's writer gives it
    /// up once a write has waited its time, rather than waiting for ever.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn hub_write_out_times_out_when_sink_is_wedged() {
        let (hub_end, node_end) = tokio::io::duplex(1024);
        let (hub_end, progress) = Tracked::new(hub_end);
        let hub: Socket = tokio_tungstenite::WebSocketStream::from_raw_socket(Box::new(hub_end) as Box<dyn Line>, Role::Server, None).await;
        let (sink, _source) = hub.split();
        let (tx, rx) = mpsc::channel::<Out>(8);
        let began = Instant::now();
        let writer = tokio::spawn(write_out_within(pill_proto::IdGen::new().id(1), sink, rx, Acks::default(), false, SentCatalogs::default(), Pings::default(), progress, Duration::from_millis(150)));
        tx.send(Out::Frame("x".repeat(256 * 1024))).await.unwrap();
        tokio::time::timeout(Duration::from_secs(1), writer).await.expect("the writer gives the wedged line up").unwrap();
        assert!(began.elapsed() < Duration::from_secs(1), "{:?}", began.elapsed());
        // Its queue and its peer were there all along: only the line's room
        // ran out.
        drop((tx, node_end));
    }

    /// Whether `took` is `wanted`, to the timer's millisecond.
    fn about(took: Duration, wanted: Duration) -> bool {
        took >= wanted && took <= wanted + Duration::from_millis(2)
    }

    /// The watch pings only after a whole silence, and cuts only after a
    /// whole grace past an unanswered ping: anything heard starts it over,
    /// a ping answered among it, and so does the hub's own slow work on
    /// what it heard, however long it held the watch unpolled.
    #[tokio::test(start_paused = true)]
    async fn silent_watch_resets_after_heard_and_slow_hub_work() {
        let (ping_after, grace) = (Duration::from_millis(100), Duration::from_millis(50));
        let mut silent = SilentWatch::new(ping_after, grace, ping_after, Duration::from_secs(3600), StreamProgress::new());
        // Heard more often than the silence: never due.
        for _ in 0..5 {
            tokio::select! {
                tick = silent.tick() => panic!("{tick:?} while the node was heard"),
                () = tokio::time::sleep(Duration::from_millis(80)) => silent.heard(),
            }
        }
        let at = tokio::time::Instant::now();
        assert_eq!(silent.tick().await, SilentTick::Ping);
        assert!(about(at.elapsed(), ping_after), "{:?}", at.elapsed());
        // The ping answered: no cut, the next ping after a whole silence.
        silent.heard();
        let at = tokio::time::Instant::now();
        assert_eq!(silent.tick().await, SilentTick::Ping);
        assert!(about(at.elapsed(), ping_after), "{:?}", at.elapsed());
        // The hub held up for long over what it read, the watch unpolled
        // past the ping's grace: heard after it, nothing is due at once.
        tokio::time::sleep(Duration::from_secs(10)).await;
        silent.heard();
        let at = tokio::time::Instant::now();
        assert_eq!(silent.tick().await, SilentTick::Ping);
        assert!(about(at.elapsed(), ping_after), "a whole silence again, never a cut at once: {:?}", at.elapsed());
        // Unanswered: cut after the grace.
        let at = tokio::time::Instant::now();
        assert_eq!(silent.tick().await, SilentTick::Cut);
        assert!(about(at.elapsed(), grace), "{:?}", at.elapsed());

        // A tick dropped before it fires changes nothing.
        let mut silent = SilentWatch::new(ping_after, grace, ping_after, Duration::from_secs(3600), StreamProgress::new());
        let at = tokio::time::Instant::now();
        assert!(tokio::time::timeout(Duration::from_millis(60), silent.tick()).await.is_err());
        assert_eq!(silent.tick().await, SilentTick::Ping);
        assert!(about(at.elapsed(), ping_after), "{:?}", at.elapsed());
    }

    /// A large frame to a node over a slow line that still moves (the node
    /// takes a KiB every half a write timeout) goes whole, long past one
    /// write timeout, and the writer goes on.
    #[tokio::test(start_paused = true)]
    async fn write_out_slow_progressing_large_frame_completes_past_write_timeout() {
        let write_timeout = Duration::from_secs(2);
        let (hub_end, mut node_end) = tokio::io::duplex(1024);
        let (hub_end, progress) = Tracked::new(hub_end);
        let hub: Socket = tokio_tungstenite::WebSocketStream::from_raw_socket(Box::new(hub_end) as Box<dyn Line>, Role::Server, None).await;
        let (sink, _source) = hub.split();
        let (tx, rx) = mpsc::channel::<Out>(8);
        let got = Arc::new(AtomicUsize::new(0));
        let reading = {
            let got = got.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 1024];
                loop {
                    tokio::time::sleep(write_timeout / 2).await;
                    match node_end.read(&mut buf).await {
                        Ok(n) if n > 0 => {
                            got.fetch_add(n, Ordering::SeqCst);
                        }
                        _ => break,
                    }
                }
            })
        };
        let frame = 16 * 1024;
        let began = tokio::time::Instant::now();
        let writer = tokio::spawn(write_out_within(pill_proto::IdGen::new().id(1), sink, rx, Acks::default(), false, SentCatalogs::default(), Pings::default(), progress.clone(), write_timeout));
        tx.send(Out::Frame("x".repeat(frame))).await.unwrap();
        while got.load(Ordering::SeqCst) < frame {
            assert!(!writer.is_finished(), "the writer gave up a line that moves, after {:?}", began.elapsed());
            assert!(began.elapsed() < write_timeout * MAX_WRITE_MULTIPLIER, "{} bytes arrived", got.load(Ordering::SeqCst));
            tokio::time::sleep(write_timeout / 4).await;
        }
        let took = began.elapsed();
        assert!(took > write_timeout * 5 / 2, "slow enough to have outlived a fixed timeout: {took:?}");
        assert!(!writer.is_finished(), "the writer goes on");
        assert!(progress.write_bytes() >= frame as u64);
        drop(tx);
        tokio::time::timeout(Duration::from_secs(5), writer).await.expect("the writer ends with its queue").unwrap();
        reading.abort();
    }

    /// A line that takes a burst and then nothing is given up a write
    /// timeout after the burst; one that trickles a few bytes now and then,
    /// each sooner than a write timeout, at the write's cap
    /// ([`MAX_WRITE_MULTIPLIER`]).
    #[tokio::test(start_paused = true)]
    async fn write_out_wedged_sink_and_trickle_cap_cut_cleanly() {
        let write_timeout = Duration::from_secs(1);
        // Wedged: its peer never reads.
        {
            let (hub_end, node_end) = tokio::io::duplex(1024);
            let (hub_end, progress) = Tracked::new(hub_end);
            let hub: Socket = tokio_tungstenite::WebSocketStream::from_raw_socket(Box::new(hub_end) as Box<dyn Line>, Role::Server, None).await;
            let (sink, _source) = hub.split();
            let (tx, rx) = mpsc::channel::<Out>(8);
            let began = tokio::time::Instant::now();
            let writer = tokio::spawn(write_out_within(pill_proto::IdGen::new().id(1), sink, rx, Acks::default(), false, SentCatalogs::default(), Pings::default(), progress.clone(), write_timeout));
            tx.send(Out::Frame("w".repeat(256 * 1024))).await.unwrap();
            tokio::time::timeout(write_timeout * 4, writer).await.expect("the writer gives the wedged line up").unwrap();
            let took = began.elapsed();
            assert!(took >= write_timeout && took < write_timeout + write_timeout / 2, "a write timeout after the burst, not more: {took:?}");
            assert!(progress.write_bytes() > 0, "the burst was taken");
            drop((tx, node_end));
        }
        // A trickle: its peer takes eight bytes every half a write timeout.
        {
            let (hub_end, mut node_end) = tokio::io::duplex(64);
            let (hub_end, progress) = Tracked::new(hub_end);
            let hub: Socket = tokio_tungstenite::WebSocketStream::from_raw_socket(Box::new(hub_end) as Box<dyn Line>, Role::Server, None).await;
            let (sink, _source) = hub.split();
            let (tx, rx) = mpsc::channel::<Out>(8);
            let reading = tokio::spawn(async move {
                let mut buf = [0u8; 8];
                loop {
                    tokio::time::sleep(write_timeout / 2).await;
                    if !matches!(node_end.read(&mut buf).await, Ok(n) if n > 0) {
                        break;
                    }
                }
            });
            let began = tokio::time::Instant::now();
            let writer = tokio::spawn(write_out_within(pill_proto::IdGen::new().id(1), sink, rx, Acks::default(), false, SentCatalogs::default(), Pings::default(), progress.clone(), write_timeout));
            tx.send(Out::Frame("t".repeat(64 * 1024))).await.unwrap();
            tokio::time::timeout(write_timeout * (MAX_WRITE_MULTIPLIER + 5), writer).await.expect("the writer gives the trickling line up at its cap").unwrap();
            let took = began.elapsed();
            let cap = write_timeout * MAX_WRITE_MULTIPLIER;
            assert!(took >= cap && took < cap + write_timeout / 2, "at the cap: {took:?}");
            assert!(progress.write_bytes() > 64, "it trickled on all the while: {} bytes", progress.write_bytes());
            drop(tx);
            reading.abort();
        }
    }

    /// The ticks a silent watch gives until it cuts, or until `until`, each
    /// with when it came (from `began`).
    async fn ticks_until(silent: &mut SilentWatch, began: tokio::time::Instant, until: Option<SilentTick>) -> Vec<(Duration, SilentTick)> {
        let mut ticks = Vec::new();
        loop {
            let tick = silent.tick().await;
            ticks.push((began.elapsed(), tick));
            if tick == SilentTick::Cut || Some(tick) == until {
                return ticks;
            }
        }
    }

    /// A line that brings no byte says nothing until its silence (no
    /// keep-alive), is pinged, then cut. The bytes of a large frame
    /// arriving slowly, for longer than the silence, get a keep-alive every
    /// `keepalive_every` and no ping or cut; once they stop, the line is
    /// pinged a whole silence after the last of them; bytes after that ping
    /// call its cut off; then, still nothing, it is cut.
    #[tokio::test(start_paused = true)]
    async fn silent_watch_keeps_a_slow_frame_alive_and_probes_a_silent_line() {
        use tokio::io::AsyncWriteExt;
        let tolerance = Duration::from_millis(20);
        let near = |took: Duration, wanted: Duration| took >= wanted && took <= wanted + tolerance;
        let (ping_after, grace, keepalive) = (Duration::from_secs(1), Duration::from_millis(500), Duration::from_millis(300));
        let cap = Duration::from_secs(60);

        // No byte at all: no keep-alive, pinged, then cut.
        let mut silent = SilentWatch::new(ping_after, grace, keepalive, cap, StreamProgress::new());
        let began = tokio::time::Instant::now();
        let ticks = ticks_until(&mut silent, began, None).await;
        assert_eq!(ticks.iter().map(|(_, t)| *t).collect::<Vec<_>>(), [SilentTick::Ping, SilentTick::Cut], "{ticks:?}");
        assert!(near(ticks[0].0, ping_after), "{ticks:?}");
        assert!(near(ticks[1].0, ping_after + grace), "{ticks:?}");

        // A frame arriving a hundred bytes every 400 ms, for longer than a
        // silence and its grace together.
        let (hub_end, node_end) = tokio::io::duplex(64 * 1024);
        let (mut hub_end, progress) = Tracked::new(hub_end);
        let reading = tokio::spawn(async move {
            let mut buf = [0u8; 4096];
            while matches!(hub_end.read(&mut buf).await, Ok(n) if n > 0) {}
        });
        let mut silent = SilentWatch::new(ping_after, grace, keepalive, cap, progress.clone());
        let every = Duration::from_millis(400);
        let trickle = tokio::spawn(async move {
            let mut node_end = node_end;
            for _ in 0..13 {
                node_end.write_all(&[b'a'; 100]).await.unwrap();
                tokio::time::sleep(every).await;
            }
            node_end
        });
        let began = tokio::time::Instant::now();
        let ticks = ticks_until(&mut silent, began, Some(SilentTick::Ping)).await;
        let (pinged_at, last) = *ticks.last().unwrap();
        assert_eq!(last, SilentTick::Ping, "{ticks:?}");
        let alive: Vec<Duration> = ticks.iter().filter(|(_, t)| *t == SilentTick::KeepAlive).map(|(at, _)| *at).collect();
        assert_eq!(alive.len() + 1, ticks.len(), "only keep-alives before the ping: {ticks:?}");
        assert!(alive.len() >= 10, "a keep-alive every {keepalive:?} while the bytes came: {ticks:?}");
        assert!(alive.windows(2).all(|two| two[1] - two[0] >= keepalive), "never more often than every {keepalive:?}: {ticks:?}");
        assert!(near(pinged_at, every * 12 + ping_after), "a whole silence after the last byte: {ticks:?}");
        assert_eq!(progress.read_bytes(), 1300);

        // Bytes again within the probe's grace: no cut.
        let mut node_end = trickle.await.unwrap();
        let late = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(200)).await;
            node_end.write_all(b"late").await.unwrap();
            node_end
        });
        let began = tokio::time::Instant::now();
        let ticks = ticks_until(&mut silent, began, None).await;
        let kinds: Vec<SilentTick> = ticks.iter().map(|(_, t)| *t).collect();
        assert_eq!(kinds, [SilentTick::KeepAlive, SilentTick::Ping, SilentTick::Cut], "bytes after the probe call its cut off: {ticks:?}");
        assert!(near(ticks[1].0, Duration::from_millis(200) + ping_after), "{ticks:?}");
        assert!(near(ticks[2].0, Duration::from_millis(200) + ping_after + grace), "{ticks:?}");
        drop(late.await.unwrap());
        reading.abort();
    }

    /// A frame that trickles on past the cap (the longest one frame may
    /// take) is kept alive only until then: the line is then pinged at
    /// once, and cut after its grace, though its bytes still come.
    #[tokio::test(start_paused = true)]
    async fn silent_watch_past_the_read_cap_stops_keeping_alive_probes_then_cuts() {
        use tokio::io::AsyncWriteExt;
        let (ping_after, grace, keepalive, cap) = (Duration::from_secs(2), Duration::from_secs(1), Duration::from_millis(500), Duration::from_secs(3));
        let (hub_end, mut node_end) = tokio::io::duplex(64 * 1024);
        let (mut hub_end, progress) = Tracked::new(hub_end);
        let reading = tokio::spawn(async move {
            let mut buf = [0u8; 4096];
            while matches!(hub_end.read(&mut buf).await, Ok(n) if n > 0) {}
        });
        let trickle = tokio::spawn(async move {
            loop {
                if node_end.write_all(&[b'a'; 10]).await.is_err() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
        });
        let mut silent = SilentWatch::new(ping_after, grace, keepalive, cap, progress);
        let began = tokio::time::Instant::now();
        let ticks = ticks_until(&mut silent, began, None).await;
        let pings: Vec<Duration> = ticks.iter().filter(|(_, t)| *t == SilentTick::Ping).map(|(at, _)| *at).collect();
        assert_eq!(pings.len(), 1, "one probe: {ticks:?}");
        let pinged_at = pings[0];
        assert!(pinged_at >= cap && pinged_at <= cap + keepalive * 2, "probed once past the cap: {ticks:?}");
        assert!(ticks.iter().filter(|(_, t)| *t == SilentTick::KeepAlive).all(|(at, _)| *at < pinged_at), "no keep-alive past the cap: {ticks:?}");
        assert!(ticks.iter().any(|(_, t)| *t == SilentTick::KeepAlive), "kept alive before the cap: {ticks:?}");
        let (cut_at, last) = *ticks.last().unwrap();
        assert_eq!(last, SilentTick::Cut);
        assert!(cut_at >= pinged_at + grace && cut_at <= pinged_at + grace + Duration::from_millis(20), "cut a grace after the probe: {ticks:?}");
        trickle.abort();
        reading.abort();
    }

    /// Over a real `serve`: while the hub's reader is held up taking a
    /// node's frame, it pings the node with word that it is busy
    /// ([`pill_proto::wire::BUSY_PING_PAYLOAD`]); once caught up and the
    /// node goes silent, the silent watch's probe is an empty ping.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn serve_slow_take_reading_emits_busy_ping_while_silent_watch_emits_empty_ping() {
        let world = World::start("busy-vs-probe").await;
        world.nodes.set_link_timeouts(Duration::from_millis(600), Duration::from_secs(3), Duration::from_secs(5));
        world.nodes.set_slow_reader(Duration::from_millis(150), Duration::from_millis(1_000));
        let (address, listening) = world.nodes.listen("127.0.0.1:0").await.unwrap();
        let node = world.node.clone();

        let tcp = tokio::net::TcpStream::connect(address).await.unwrap();
        let (mut socket, _) = tokio_tungstenite::client_async(format!("ws://{address}/"), tcp).await.unwrap();
        socket.send(Message::Text(hello(&node))).await.unwrap();
        // A frame the hub's reader is held up taking.
        socket.send(Message::Text(r#"{"frame":"not_a_frame_the_hub_knows"}"#.into())).await.unwrap();
        let began = Instant::now();
        let line = socket.get_mut();
        let mut pings: Vec<(Duration, Vec<u8>)> = Vec::new();
        loop {
            let left = Duration::from_secs(8).saturating_sub(began.elapsed());
            let Ok(Some((opcode, payload))) = tokio::time::timeout(left, raw_frame(line)).await else { break };
            match opcode {
                PING => {
                    let probe = payload.is_empty();
                    pings.push((began.elapsed(), payload));
                    if probe {
                        break;
                    }
                }
                CLOSE => break,
                _ => {}
            }
        }
        let busy: Vec<Duration> = pings.iter().filter(|(_, p)| p == pill_proto::wire::BUSY_PING_PAYLOAD).map(|(at, _)| *at).collect();
        let probes: Vec<Duration> = pings.iter().filter(|(_, p)| p.is_empty()).map(|(at, _)| *at).collect();
        assert!(pings.iter().all(|(_, p)| p.is_empty() || p == pill_proto::wire::BUSY_PING_PAYLOAD), "only probes and busy pings: {pings:?}");
        assert!(busy.len() >= 2, "busy pings while the reader was held up: {pings:?}");
        assert_eq!(probes.len(), 1, "the probe once the line went silent: {pings:?}");
        assert!(busy.iter().all(|at| *at < probes[0]), "busy while held up, the probe after: {pings:?}");

        drop(socket);
        listening.abort();
        world.end().await;
    }

    /// Over a real `serve`, with the hub's own seats at the gateway: while
    /// the reader is held up taking a frame (slow, as behind a transcript's
    /// write or a full lane), what the node says next of a thread it holds
    /// opens the thread's seat the moment it is read, before the frame in
    /// hand or the runner hears anything of it; a stale word read before a
    /// newer one, taken later in its turn, never closes the seat again;
    /// and the runner is still told each, in the order said.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn serve_opens_a_seat_on_a_state_read_behind_a_held_up_frame_and_never_undoes_it() {
        use pill_proto::wire::{LiveState, StateFrame};
        let mut world = World::start("state-read-ahead").await;
        let tokens = world.hub.tokens.clone();
        world.nodes.set_gateway_seats(tokens.clone(), None);
        let slow = Duration::from_millis(1_500);
        world.nodes.set_slow_reader(Duration::from_millis(150), slow);
        let (address, listening) = world.nodes.listen("127.0.0.1:0").await.unwrap();
        let node = world.node.clone();
        // Held by the node: only then is what it says of the thread heard.
        let thread = ThreadId::parse("thr_01M7RXAANZ2SN60W5G9YW12PZC").unwrap();
        world.hub.transcripts.set(&thread, Meta::Link(Some(node.clone())));
        let said = |state: LiveState, holds_work: bool| {
            serde_json::to_string(&NodeFrame::State(StateFrame { thread: thread.clone(), state, at: 1, last_seq: 0, holds_work, holds_background: false })).unwrap()
        };

        let tcp = tokio::net::TcpStream::connect(address).await.unwrap();
        let (mut socket, _) = tokio_tungstenite::client_async(format!("ws://{address}/"), tcp).await.unwrap();
        socket.send(Message::Text(hello(&node))).await.unwrap();
        world.online_becomes(&node, true, Duration::from_secs(5)).await;
        assert!(!tokens.holds_work(&thread));

        // A frame the reader is held up taking, then a stale word and a
        // newer one behind it.
        socket.send(Message::Text(r#"{"frame":"not_a_frame_the_hub_knows"}"#.into())).await.unwrap();
        let began = Instant::now();
        socket.send(Message::Text(said(LiveState::Warm, false))).await.unwrap();
        socket.send(Message::Text(said(LiveState::Running, true))).await.unwrap();
        while !tokens.holds_work(&thread) {
            assert!(began.elapsed() < slow / 2, "the seat opens as the word is read, not once the frame before it is taken");
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
        let states = |runner: &mut mpsc::UnboundedReceiver<Msg>| {
            let mut states = Vec::new();
            while let Ok(msg) = runner.try_recv() {
                if let Msg::State { frame, .. } = msg {
                    states.push((frame.state, frame.holds_work));
                }
            }
            states
        };
        let mut told = states(&mut world.runner);
        assert!(told.is_empty(), "opened before the runner was told anything: {told:?}");

        // Each frame is taken in its turn, slowly: the stale word taken
        // after the newer one was noted never closes the seat.
        let until = Instant::now() + slow * 6;
        while told.len() < 2 {
            assert!(Instant::now() < until, "the runner is told both in time: {told:?}");
            assert!(tokens.holds_work(&thread), "never undone by the stale word taken late: {told:?}");
            told.extend(states(&mut world.runner));
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert_eq!(told, [(LiveState::Warm, false), (LiveState::Running, true)], "the runner is told each, in the order said");
        assert!(tokens.holds_work(&thread), "still open once all is taken");

        // Caught up: a word read first, nothing ahead of it, is noted as before.
        socket.send(Message::Text(said(LiveState::Asleep, false))).await.unwrap();
        let began = Instant::now();
        while tokens.holds_work(&thread) {
            assert!(began.elapsed() < slow / 2, "a first frame's word is noted as it is read");
            tokio::time::sleep(Duration::from_millis(2)).await;
        }

        drop(socket);
        listening.abort();
        world.end().await;
    }

    /// The first whole WebSocket frame of the hub's (unmasked) in `read`,
    /// taken out of it: its opcode and payload.
    fn take_frame(read: &mut Vec<u8>) -> Option<(u8, Vec<u8>)> {
        let head = read.get(..2)?;
        let opcode = head[0] & 0x0f;
        let (len, at) = match head[1] & 0x7f {
            126 => (usize::from(u16::from_be_bytes(read.get(2..4)?.try_into().ok()?)), 4),
            127 => (usize::try_from(u64::from_be_bytes(read.get(2..10)?.try_into().ok()?)).ok()?, 10),
            n => (usize::from(n), 2),
        };
        let payload = read.get(at..at + len)?.to_vec();
        read.drain(..at + len);
        Some((opcode, payload))
    }

    /// Over a real `serve`: a node uploading a large frame slowly, nothing
    /// of it whole for longer than the silence and its grace together, is
    /// kept alive with empty pings (never word that the hub is busy), is
    /// counted as heard all the while, and is never cut.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn serve_keeps_a_slow_upload_alive_with_empty_pings_and_counts_it_heard() {
        use tokio::io::AsyncWriteExt;
        let world = World::start("slow-upload").await;
        let (silent_ping, grace) = (Duration::from_millis(800), Duration::from_millis(800));
        world.nodes.set_link_timeouts(silent_ping, grace, Duration::from_secs(5));
        world.nodes.set_slow_reader(Duration::from_millis(200), Duration::ZERO);
        let (address, listening) = world.nodes.listen("127.0.0.1:0").await.unwrap();
        let node = world.node.clone();

        let tcp = tokio::net::TcpStream::connect(address).await.unwrap();
        let (mut socket, _) = tokio_tungstenite::client_async(format!("ws://{address}/"), tcp).await.unwrap();
        socket.send(Message::Text(hello(&node))).await.unwrap();
        let (mut from_hub, mut to_hub) = socket.get_mut().split();
        // Welcomed: from here nothing of the node's is whole.
        let welcomed = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                match raw_frame(&mut from_hub).await {
                    Some((TEXT, payload)) => return matches!(serde_json::from_slice::<HubFrame>(&payload), Ok(HubFrame::Welcome(_))),
                    Some(_) => continue,
                    None => return false,
                }
            }
        })
        .await
        .unwrap();
        assert!(welcomed, "welcomed first");
        // Shown connected once its line is in, heard from then on.
        world.online_becomes(&node, true, Duration::from_secs(5)).await;
        let heard_before = world.nodes.heard(&node).expect("heard at its welcome");
        world.clock.advance(60_000);

        // A 1 MiB text frame, masked (by a zero key) as a client's, its body
        // trickling in for three times the silence and its grace.
        let mut head = vec![0x81u8, 0x80 | 127];
        head.extend_from_slice(&(1u64 << 20).to_be_bytes());
        head.extend_from_slice(&[0, 0, 0, 0]);
        to_hub.write_all(&head).await.unwrap();
        let began = Instant::now();
        let mut ticks = tokio::time::interval(Duration::from_millis(100));
        let mut pings: Vec<(Duration, Vec<u8>)> = Vec::new();
        let mut closed = None;
        // Read as it comes (a read is safe to drop in a select, a frame's
        // exact read is not), and taken apart frame by frame.
        let mut read = Vec::new();
        'trickle: while began.elapsed() < (silent_ping + grace) * 3 {
            tokio::select! {
                _ = ticks.tick() => to_hub.write_all(&[b'a'; 64]).await.unwrap(),
                n = from_hub.read_buf(&mut read) => {
                    if !matches!(n, Ok(n) if n > 0) {
                        closed = Some("the line ended".to_owned());
                        break;
                    }
                    while let Some((opcode, payload)) = take_frame(&mut read) {
                        match opcode {
                            PING => pings.push((began.elapsed(), payload)),
                            CLOSE => {
                                closed = Some(String::from_utf8_lossy(payload.get(2..).unwrap_or_default()).into_owned());
                                break 'trickle;
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
        assert_eq!(closed, None, "never cut while the frame came: {pings:?}");
        assert!(pings.len() >= 5, "kept alive with pings: {pings:?}");
        assert!(pings.iter().all(|(_, payload)| payload.is_empty()), "every keep-alive an empty ping, never busy: {pings:?}");
        assert!(pings.first().is_some_and(|(at, _)| *at < silent_ping), "the first keep-alive before the silence: {pings:?}");
        let heard = world.nodes.heard(&node).expect("heard");
        assert!(heard >= heard_before + 60_000, "the keep-alive counts the node as heard: {heard} after {heard_before}");
        assert!(world.nodes.online().contains(&node), "still connected");

        drop(socket);
        listening.abort();
        world.end().await;
    }

    /// A frame of a burst, numbered.
    fn burst(n: usize) -> String {
        format!(r#"{{"frame":"burst","n":{n}}}"#)
    }

    /// A node's side reading its line until it closes: the numbers of the
    /// burst frames it read, in order, as they come, and once it ends, the
    /// close's reason (`None`: the line ended with no close).
    fn hear_bursts<S>(mut socket: tokio_tungstenite::WebSocketStream<S>) -> (Arc<Mutex<Vec<u64>>>, tokio::task::JoinHandle<Option<String>>)
    where
        S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
    {
        let heard = Arc::new(Mutex::new(Vec::new()));
        let reading = {
            let heard = heard.clone();
            tokio::spawn(async move {
                while let Some(message) = socket.next().await {
                    match message {
                        Ok(Message::Text(text)) => {
                            let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else { continue };
                            if value["frame"] == "burst" {
                                heard.lock().unwrap().push(value["n"].as_u64().unwrap());
                            }
                        }
                        Ok(Message::Close(frame)) => return Some(frame.map(|f| f.reason.to_string()).unwrap_or_default()),
                        Err(_) => return None,
                        Ok(_) => {}
                    }
                }
                None
            })
        };
        (heard, reading)
    }

    async fn until_heard(heard: &Mutex<Vec<u64>>, n: usize, within: Duration) {
        let until = Instant::now() + within;
        while heard.lock().unwrap().len() < n {
            assert!(Instant::now() < until, "heard {} of {n} frames in {within:?}", heard.lock().unwrap().len());
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    }

    fn said_up(world: &mut World, node: &NodeId) -> bool {
        said_up_down(world, node).0 > 0
    }

    /// How many times the runner was told, since last asked, that `node`
    /// is up, and that it is down.
    fn said_up_down(world: &mut World, node: &NodeId) -> (usize, usize) {
        let (mut up, mut down) = (0, 0);
        while let Ok(msg) = world.runner.try_recv() {
            up += usize::from(matches!(msg, Msg::NodeUp { node: ref n, .. } if n == node));
            down += usize::from(matches!(msg, Msg::NodeDown { node: ref n, .. } if n == node));
        }
        (up, down)
    }

    /// When `node` went away, as the hub shows it.
    fn away_since(world: &World, node: &NodeId) -> Option<Millis> {
        world.nodes.inner.now.lock().unwrap().get(node).and_then(|now| now.away_since)
    }

    /// A burst past the old bound of 512 frames, sent all at once the
    /// moment a reconnecting node's line is put (as its `NodeUp` work and a
    /// fleet's orders are), never cuts it: every frame arrives, in order.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_reconnect_burst_past_512_frames_is_never_cut() {
        const BURST: usize = 1024;
        let world = World::start("burst-default").await;
        let (address, listening) = world.nodes.listen("127.0.0.1:0").await.unwrap();
        let (node, outbox) = (world.node.clone(), world.nodes.outbox().clone());
        let (reached, go) = world.nodes.pause_before_still_in();
        let (mut socket, _) = tokio_tungstenite::connect_async(format!("ws://{address}/")).await.unwrap();
        socket.send(Message::Text(hello(&node))).await.unwrap();
        tokio::time::timeout(Duration::from_secs(10), reached.notified()).await.expect("its line is put");
        for n in 0..BURST {
            assert!(outbox.send_text(&node, burst(n)), "frame {n} fits");
        }
        go.notify_one();
        let (heard, reading) = hear_bursts(socket);
        until_heard(&heard, BURST, Duration::from_secs(10)).await;
        assert_eq!(*heard.lock().unwrap(), (0..BURST as u64).collect::<Vec<_>>(), "every frame, in order");
        assert_eq!(outbox.overflows(), 0, "never cut for falling behind");
        world.online_becomes(&node, true, Duration::from_secs(5)).await;
        assert!(!reading.is_finished(), "its line stays open");
        reading.abort();
        listening.abort();
        world.end().await;
    }

    /// A node's writer runs from the moment its line is put: frames sent to
    /// it while it is still being checked against the record, and before
    /// it is said to be up, are written as they come, so a small queue is
    /// never filled by them.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn the_writer_drains_a_line_before_it_is_checked_and_said_up() {
        const BOUND: usize = 64;
        const BURST: usize = 1024;
        let mut world = World::start_with("burst-small", Some(Outbox::with_bound(BOUND))).await;
        let (address, listening) = world.nodes.listen("127.0.0.1:0").await.unwrap();
        let (node, outbox) = (world.node.clone(), world.nodes.outbox().clone());
        let (reached, go) = world.nodes.pause_before_still_in();
        let (mut socket, _) = tokio_tungstenite::connect_async(format!("ws://{address}/")).await.unwrap();
        socket.send(Message::Text(hello(&node))).await.unwrap();
        tokio::time::timeout(Duration::from_secs(10), reached.notified()).await.expect("its line is put");
        let (heard, reading) = hear_bursts(socket);
        // Far more than its queue holds, half a queue at a time, each half
        // read by the node while the connection still waits to be checked.
        for chunk in (0..BURST).collect::<Vec<_>>().chunks(BOUND / 2) {
            for &n in chunk {
                assert!(outbox.send_text(&node, burst(n)), "frame {n} fits");
            }
            until_heard(&heard, chunk[chunk.len() - 1] + 1, Duration::from_secs(5)).await;
        }
        assert!(!world.nodes.online().contains(&node), "not yet shown connected");
        assert!(!said_up(&mut world, &node), "not yet said to be up");
        go.notify_one();
        world.online_becomes(&node, true, Duration::from_secs(5)).await;
        assert_eq!(*heard.lock().unwrap(), (0..BURST as u64).collect::<Vec<_>>(), "every frame, in order");
        assert_eq!(outbox.overflows(), 0, "never cut for falling behind");
        assert!(!reading.is_finished(), "its line stays open");
        reading.abort();
        listening.abort();
        world.end().await;
    }

    /// A node revoked after it was let in, while its line is being put, is
    /// told why by its writer (the frames sent before reaching it too) and
    /// let go: never shown connected, never said to be up.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_node_revoked_as_its_line_is_put_is_told_and_never_said_up() {
        let mut world = World::start("revoked-while-put").await;
        let (address, listening) = world.nodes.listen("127.0.0.1:0").await.unwrap();
        let (node, outbox) = (world.node.clone(), world.nodes.outbox().clone());
        let (reached, go) = world.nodes.pause_before_still_in();
        let (mut socket, _) = tokio_tungstenite::connect_async(format!("ws://{address}/")).await.unwrap();
        socket.send(Message::Text(hello(&node))).await.unwrap();
        tokio::time::timeout(Duration::from_secs(10), reached.notified()).await.expect("its line is put");
        let (heard, reading) = hear_bursts(socket);
        for n in 0..10 {
            assert!(outbox.send_text(&node, burst(n)), "frame {n} fits");
        }
        until_heard(&heard, 10, Duration::from_secs(5)).await;
        super::door_tests::revoke(&world.hub.record, &world.owner, &node).await;
        go.notify_one();
        let closed = tokio::time::timeout(Duration::from_secs(10), reading).await.expect("its line ends").unwrap();
        let why = closed.expect("told why with a close frame");
        assert!(!why.is_empty(), "the close says why");
        assert_eq!(*heard.lock().unwrap(), (0..10).collect::<Vec<_>>(), "the frames before it arrived first");
        let until = Instant::now() + Duration::from_secs(5);
        while outbox.connection(&node).is_some() {
            assert!(Instant::now() < until, "its line is let go");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(!world.nodes.online().contains(&node), "never shown connected");
        // It was away before it dialled, and replaced no connection: its
        // time away is not begun again. Its line was routable, though: the
        // runner, which may have passed over an older end for it, hears its.
        assert_eq!(said_up_down(&mut world, &node), (0, 1), "never said up, its line's end said once");
        assert_eq!(away_since(&world, &node), None, "its time away is not reset");
        listening.abort();
        world.end().await;
    }

    /// A node connected now dials again and is turned away (revoked as the
    /// new line is put): the line it replaced is gone with it, so the node
    /// is said to be away, once, and shows away.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_redial_turned_away_after_replacing_a_live_line_says_the_node_went_away() {
        let mut world = World::start("revoked-redial").await;
        let (address, listening) = world.nodes.listen("127.0.0.1:0").await.unwrap();
        let (node, outbox) = (world.node.clone(), world.nodes.outbox().clone());
        let (mut first, _) = tokio_tungstenite::connect_async(format!("ws://{address}/")).await.unwrap();
        first.send(Message::Text(hello(&node))).await.unwrap();
        world.online_becomes(&node, true, Duration::from_secs(5)).await;
        let (_, first_reading) = hear_bursts(first);
        let first_conn = outbox.connection(&node).expect("connected");
        // Shown connected before its link-up's awaits end and its `NodeUp`
        // is queued: waited for, never read once at the instant it shows.
        let (mut up, until) = (0, Instant::now() + Duration::from_secs(5));
        while up == 0 {
            up += said_up_down(&mut world, &node).0;
            if up == 0 {
                assert!(Instant::now() < until, "never said up once connected");
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        }
        assert_eq!(up, 1, "said up once connected");

        let (reached, go) = world.nodes.pause_before_still_in();
        let (mut again, _) = tokio_tungstenite::connect_async(format!("ws://{address}/")).await.unwrap();
        again.send(Message::Text(hello(&node))).await.unwrap();
        tokio::time::timeout(Duration::from_secs(10), reached.notified()).await.expect("its line is put");
        assert_ne!(outbox.connection(&node), Some(first_conn), "the new line took the old one's place");
        super::door_tests::revoke(&world.hub.record, &world.owner, &node).await;
        go.notify_one();

        let (_, reading) = hear_bursts(again);
        let closed = tokio::time::timeout(Duration::from_secs(10), reading).await.expect("its line ends").unwrap();
        assert!(closed.is_some_and(|why| !why.is_empty()), "told why");
        let old = tokio::time::timeout(Duration::from_secs(10), first_reading).await.expect("the replaced line ends").unwrap();
        assert!(old.as_deref().is_some_and(|why| why.contains("newer connection")), "the old line was told a newer one took its place: {old:?}");
        world.online_becomes(&node, false, Duration::from_secs(5)).await;
        assert!(away_since(&world, &node).is_some(), "shows away since then");
        assert_eq!(outbox.connection(&node), None);
        tokio::time::sleep(Duration::from_millis(100)).await;
        // Never said up on the turned-away line; said away once.
        assert_eq!(said_up_down(&mut world, &node), (0, 1));
        listening.abort();
        world.end().await;
    }

    /// DUR-3d P2-2/P2-3: a node's look at itself, driven through the hub's
    /// own nodes and read back through `node.diagnostics` as each reader
    /// reads it: kept and bounded, kept while it is away, cleared when it
    /// comes back on a version without node diagnostics, and never kept
    /// from a sandbox's link. Which rows each reader reads (Agent-Managed
    /// servers, sandboxes) is the test after this one, and
    /// `node_diag::tests`' matrix.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_nodes_look_is_kept_bounded_and_read_as_each_reader_sees_it() {
        use pill_proto::node_diag::{FileSize, NodeDiagnostics, StoreSize, MOST_LOGS, MOST_NAME_CHARS};
        let world = World::start("node-diagnostics").await;
        let nodes = world.hub.nodes.clone();
        let (address, listening) = nodes.listen("127.0.0.1:0").await.unwrap();
        let node = world.node.clone();
        let me = Actor::Member { member: world.owner.clone() };
        let make = |id: &'static str, command: Command| {
            let (record, me) = (world.hub.record.clone(), me.clone());
            async move {
                match record.apply(Envelope::new(id, me, command)).await.unwrap().output {
                    Output::Created { row } => row.id,
                    other => panic!("{other:?}"),
                }
            }
        };
        let project = make("diag-project", Command::ProjectCreate(serde_json::from_value(serde_json::json!({ "name": "Spring launch" })).unwrap())).await;
        let in_project: ThreadId = make("diag-worker", Command::ThreadCreate(serde_json::from_value(serde_json::json!({ "project": project, "title": "Builds" })).unwrap())).await.parse().unwrap();
        let home: ThreadId = make("diag-home", Command::ThreadCreate(serde_json::from_value(serde_json::json!({ "title": "Errands" })).unwrap())).await.parse().unwrap();
        let readers = [me.clone(), Actor::Thread { thread: in_project }, Actor::Thread { thread: home }];
        let read = |actor: Actor| {
            let (record, places, now) = (world.hub.record.clone(), world.hub.places.clone(), world.clock.now());
            async move {
                let with = crate::registry::ReadWith { now, transcripts: None, past: None, places: Some(&*places), way: None, stores: None, decider: None, outbox: None, shown: pill_proto::Shown::Unsaid };
                crate::board::read(&record, &with, &actor, pill_proto::reads::NODE_DIAGNOSTICS_READ, serde_json::json!({})).await.unwrap()
            }
        };
        let look_of = |answer: &serde_json::Value| answer["nodes"].as_array().unwrap().iter().find(|n| n["node"] == serde_json::json!(node)).cloned();
        let dial = |features: &'static [&'static str]| {
            let node = node.clone();
            async move {
                let (mut socket, _) = tokio_tungstenite::connect_async(format!("ws://{address}/")).await.unwrap();
                let mut said: serde_json::Value = serde_json::from_str(&hello(&node)).unwrap();
                said["features"] = serde_json::json!(features);
                socket.send(Message::Text(said.to_string())).await.unwrap();
                let welcome = tokio::time::timeout(Duration::from_secs(10), async {
                    loop {
                        match socket.next().await {
                            Some(Ok(Message::Text(text))) => return serde_json::from_str::<HubFrame>(&text).ok(),
                            Some(Ok(_)) => continue,
                            _ => return None,
                        }
                    }
                })
                .await
                .expect("an answer to the hello");
                assert!(matches!(welcome, Some(HubFrame::Welcome(_))), "welcomed");
                socket
            }
        };
        let held = |nodes: &Nodes| nodes.list().into_iter().find(|r| r.id == node).and_then(|r| r.now.diagnostics);
        let until_online = |want: bool| {
            let (nodes, node) = (nodes.clone(), node.clone());
            async move {
                let until = Instant::now() + Duration::from_secs(10);
                while nodes.online().contains(&node) != want {
                    assert!(Instant::now() < until, "{node} shows connected = {want}");
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            }
        };

        // A look past its bounds is kept bounded.
        let mut socket = dial(&[pill_proto::wire::NODE_DIAGNOSTICS_FEATURE]).await;
        until_online(true).await;
        let sent = NodeDiagnostics {
            at: 7,
            logs: (0..MOST_LOGS + 4).map(|i| FileSize { name: format!("{i}-{}", "l".repeat(300)), bytes: 1_000 - i as u64, modified: None }).collect(),
            stores: vec![StoreSize { name: "s".repeat(400), bytes: 9, ..Default::default() }],
            ..Default::default()
        };
        socket.send(Message::Text(serde_json::to_string(&NodeFrame::Diagnostics(sent)).unwrap())).await.unwrap();
        let until = Instant::now() + Duration::from_secs(10);
        while held(&nodes).is_none() {
            assert!(Instant::now() < until, "the look is kept");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        for actor in readers.clone() {
            let answer = read(actor.clone()).await;
            let one = look_of(&answer).unwrap_or_else(|| panic!("{actor:?} reads the workspace's machine: {answer}"));
            let look: NodeDiagnostics = serde_json::from_value(one["look"].clone()).unwrap();
            assert_eq!(look.logs.len(), MOST_LOGS, "{actor:?}");
            assert!(look.logs.iter().all(|f| f.name.chars().count() == MOST_NAME_CHARS), "{actor:?}");
            assert_eq!(look.stores[0].name.chars().count(), MOST_NAME_CHARS, "{actor:?}");
            assert_eq!(one["link"]["connected"], true);
        }

        // Away: the last look is kept, said with the away flag.
        drop(socket);
        until_online(false).await;
        let away = look_of(&read(me.clone()).await).unwrap();
        assert!(away["look"].is_object(), "kept while away: {away}");
        assert!(away["flags"].as_array().unwrap().iter().any(|f| f["code"] == "away"), "{away}");

        // Back on a version without node diagnostics: the look is cleared,
        // and it reads as an older node.
        let socket = dial(&[]).await;
        until_online(true).await;
        assert!(held(&nodes).is_none(), "a rollback hello clears the look");
        let older = look_of(&read(me.clone()).await).unwrap();
        assert_eq!(older["look"], serde_json::Value::Null);
        assert_eq!(older["flags"][0]["code"], "no_look");
        assert_eq!(older["flags"][0]["detail"], crate::node_diag::OLDER_NODE);
        // A look still in hand from the connection before is not put back.
        let late = NodeFrame::Diagnostics(NodeDiagnostics { at: 8, ..Default::default() });
        assert_eq!(nodes.inner.take_frame(&node, &SentCatalogs::default(), None, late, false, false).await, None);
        assert!(held(&nodes).is_none(), "a late look stays cleared");
        drop(socket);
        until_online(false).await;

        // A sandbox's link: what it says of itself is never kept.
        let inner = nodes.inner.clone();
        let mut ids = pill_proto::IdGen::new();
        let link: NodeId = ids.id(1);
        inner.outbox.register_sandbox(&link, ids.id(1), "sb-diag".into(), ids.id(1));
        let _ = link_takes(&inner, &link, 3, NodeFrame::Diagnostics(NodeDiagnostics { at: 1, ..Default::default() })).await;
        assert!(!inner.now.lock().unwrap().contains_key(&link), "a sandbox's link keeps no look");
        listening.abort();
        world.end().await;
    }

    /// DUR-3d m1: `node.diagnostics` over rows in the record: a workspace
    /// machine, `Shop`'s Agent-Managed server and a provider's sandbox, each
    /// paired with the hub. The member reads the machine and the server, a
    /// thread of `Shop` the same, one of another project (and one of none)
    /// the machine alone; the sandbox, no one. What a reader is not shown is
    /// refused by id word for word as an id nothing is paired as.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn an_agent_managed_server_is_read_by_its_own_project_and_the_member_alone() {
        let world = World::start("node-diagnostics-scope").await;
        let (_, ours) = project_with_thread(&world, "Shop").await;
        let (_, theirs) = project_with_thread(&world, "Other").await;
        let home = Actor::Thread { thread: thread_made(&world, "Errands", serde_json::json!({})).await };
        let server = server_of(&world, &ours).await;
        applied(&world, "provider", "sandbox_provider.add", serde_json::json!({ "kind": "integrated", "plugin": "boat.dev", "credential": "boat-api-key" })).await;
        let sandbox = match applied(&world, "sandbox", "node.pair", serde_json::json!({ "name": "boat-1", "public_key": crate::keys::digest("the sandbox's own key") })).await {
            Output::Created { row } => NodeId::parse(&row.id).unwrap(),
            other => panic!("{other:?}"),
        };
        let provider = world.hub.record.read(|store| store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)).await.unwrap().unwrap().sandbox_providers[0].id.clone();
        let said = pill_proto::command::NodeReported { node: sandbox.clone(), os: String::new(), capacity: None, sandbox: Some(provider), threads_dir: None, home: None };
        world.hub.record.hub("sandbox-said", Command::HubNodeReported(said)).await.unwrap();
        crate::mirror(&world.hub.record, &world.hub.keys).await.unwrap();

        let rows = world.hub.record.read(|store| store.all::<pill_proto::Node>()).await.unwrap();
        let row = |id: &NodeId| rows.iter().find(|row| &row.id == id).unwrap();
        assert!(row(&server).agent_managed.is_some() && row(&sandbox).sandbox.is_some() && row(&world.node).is_machine(), "the premise: one of each");
        let paired: Vec<NodeId> = world.hub.nodes.list().into_iter().map(|report| report.id).collect();
        assert!([&world.node, &server, &sandbox].iter().all(|id| paired.contains(id)), "the premise: the hub holds all three");

        let read = |actor: &Actor, args: serde_json::Value| {
            let (record, places, now, actor) = (world.hub.record.clone(), world.hub.places.clone(), world.clock.now(), actor.clone());
            async move {
                let with = crate::registry::ReadWith { now, transcripts: None, past: None, places: Some(&*places), way: None, stores: None, decider: None, outbox: None, shown: pill_proto::Shown::Unsaid };
                crate::board::read(&record, &with, &actor, pill_proto::reads::NODE_DIAGNOSTICS_READ, args).await
            }
        };
        let ghost: NodeId = pill_proto::IdGen::new().id(99);
        let me = Actor::Member { member: world.owner.clone() };
        for (who, actor, sees_server) in [("the member", &me, true), ("its project's thread", &ours, true), ("another project's thread", &theirs, false), ("a thread of no project", &home, false)] {
            let answer = read(actor, serde_json::json!({})).await.unwrap();
            let mut told: Vec<String> = answer["nodes"].as_array().unwrap().iter().map(|node| node["node"].as_str().unwrap().to_owned()).collect();
            let mut want = vec![world.node.to_string()];
            want.extend(sees_server.then(|| server.to_string()));
            told.sort();
            want.sort();
            assert_eq!(told, want, "{who}: {answer}");
            assert_eq!(answer.to_string().contains(SERVER), sees_server, "{who}: {answer}");

            let unknown = read(actor, serde_json::json!({ "node": ghost })).await.unwrap_err();
            for (id, shown) in [(&world.node, true), (&server, sees_server), (&sandbox, false)] {
                match read(actor, serde_json::json!({ "node": id })).await {
                    Ok(one) => {
                        assert!(shown, "{who} reads {id}: {one}");
                        assert_eq!((one["nodes"].as_array().unwrap().len(), one["nodes"][0]["node"].as_str()), (1, Some(id.as_str())), "{who}");
                    }
                    Err(why) => {
                        assert!(!shown, "{who} is refused {id}: {why}");
                        assert_eq!(why.replace(id.as_str(), "it"), unknown.replace(ghost.as_str(), "it"), "{who}");
                    }
                }
            }
        }
        world.end().await;
    }

    type NodeSocket = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

    /// `node` dials in, saying it runs `version` and speaks the hub's MCP
    /// servers.
    async fn dial_as(address: SocketAddr, node: &NodeId, version: &str) -> NodeSocket {
        let mut said: serde_json::Value = serde_json::from_str(&hello(node)).unwrap();
        said["version"] = version.into();
        said["features"] = serde_json::json!([pill_proto::wire::HUB_MCP_PROXY_FEATURE]);
        let (mut socket, _) = tokio_tungstenite::connect_async(format!("ws://{address}/")).await.unwrap();
        socket.send(Message::Text(said.to_string())).await.unwrap();
        socket
    }

    /// The hub's MCP servers, served to the world's nodes.
    fn with_mcp(world: &World) -> Arc<crate::mcp_proxy::McpHub> {
        let mcp = crate::mcp_proxy::McpHub::new(world.hub.record.clone(), world.hub.keys.clone(), world.nodes.outbox().clone(), world.hub.transcripts.clone());
        world.nodes.serve_mcp(mcp.clone());
        mcp
    }

    async fn paused(reached: &tokio::sync::Notify) {
        tokio::time::timeout(Duration::from_secs(10), reached.notified()).await.expect("it stops there");
    }

    /// Waits until exactly `open` connections are being served: every other
    /// has done all it does, its end said.
    async fn until_open(world: &World, open: usize) {
        let until = Instant::now() + Duration::from_secs(10);
        while world.nodes.inner.open.load(Ordering::Acquire) != open {
            assert!(Instant::now() < until, "{} connections are served, not {open}", world.nodes.inner.open.load(Ordering::Acquire));
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    }

    /// Waits until the runner is told `node` is up, once, and nothing of it
    /// going away.
    async fn until_said_up(world: &mut World, node: &NodeId) {
        let until = Instant::now() + Duration::from_secs(10);
        loop {
            match said_up_down(world, node) {
                (0, 0) => assert!(Instant::now() < until, "never said up"),
                said => return assert_eq!(said, (1, 0), "said up, once"),
            }
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    }

    fn version_shown(world: &World, node: &NodeId) -> String {
        world.nodes.inner.now.lock().unwrap().get(node).map(|now| now.version.clone()).unwrap_or_default()
    }

    /// `itm_01MAGG61CNGT2SX5Z2PYA026ND`: a node's connection ends and it
    /// dials again before that end is said. The end, said late, is of a
    /// connection that is the node's no more: the node stays connected, as
    /// its new hello has it, and the runner never hears it went away.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_connections_end_said_late_never_takes_a_redialled_node_down() {
        let mut world = World::start("late-end-redialled").await;
        let mcp = with_mcp(&world);
        assert!(!mcp.listening());
        let (address, listening) = world.nodes.listen("127.0.0.1:0").await.unwrap();
        assert!(mcp.listening(), "its hosts are awaited from now");
        let (node, outbox) = (world.node.clone(), world.nodes.outbox().clone());
        let first = dial_as(address, &node, "0.1.0").await;
        until_said_up(&mut world, &node).await;
        assert_eq!(version_shown(&world, &node), "0.1.0");

        let (reached, go) = world.nodes.pause_before_went_away();
        drop(first);
        paused(&reached).await;
        assert!(!outbox.holds_line(&node), "its line is taken, its end not said yet");
        let second = dial_as(address, &node, "0.2.0").await;
        until_said_up(&mut world, &node).await;
        go.notify_one();
        until_open(&world, 1).await;
        assert!(world.nodes.online().contains(&node), "still connected");
        assert_eq!(away_since(&world, &node), None, "not away");
        assert_eq!(version_shown(&world, &node), "0.2.0", "as its new hello has it");
        assert!(mcp.speaks(&node), "what its new connection was given stays");
        assert_eq!(said_up_down(&mut world, &node), (0, 0), "never said to have gone away");

        // The new connection's own end is said as any other's, once.
        drop(second);
        until_open(&world, 0).await;
        assert!(!world.nodes.online().contains(&node));
        assert!(away_since(&world, &node).is_some());
        assert!(!mcp.speaks(&node));
        assert_eq!(said_up_down(&mut world, &node), (0, 1));
        listening.abort();
        world.end().await;
    }

    /// As above, but the redial is turned away. It replaced no line (the
    /// old one was taken already), and the old connection's end may find
    /// the redial's in its place: whichever of the two is through first,
    /// the node is said to have gone away, once.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_connections_end_said_late_beside_a_redial_turned_away_says_the_node_went_once() {
        for old_end_first in [true, false] {
            let mut world = World::start(if old_end_first { "late-end-first" } else { "late-end-last" }).await;
            let (address, listening) = world.nodes.listen("127.0.0.1:0").await.unwrap();
            let (node, outbox) = (world.node.clone(), world.nodes.outbox().clone());
            let first = dial_as(address, &node, "0.1.0").await;
            until_said_up(&mut world, &node).await;

            let (ending, end) = world.nodes.pause_before_went_away();
            drop(first);
            paused(&ending).await;
            let (put, go) = world.nodes.pause_before_still_in();
            let (_, reading) = hear_bursts(dial_as(address, &node, "0.2.0").await);
            paused(&put).await;
            super::door_tests::revoke(&world.hub.record, &world.owner, &node).await;
            if old_end_first {
                end.notify_one();
                until_open(&world, 1).await;
                assert!(outbox.holds_line(&node), "the redial's line is in its place");
                assert_eq!(said_up_down(&mut world, &node), (0, 0), "the redial's to say, once it is through");
                go.notify_one();
            } else {
                go.notify_one();
                until_open(&world, 1).await;
                assert!(!world.nodes.online().contains(&node), "away once the redial is turned away");
                let since = away_since(&world, &node);
                assert_eq!(said_up_down(&mut world, &node), (0, 1));
                world.clock.advance(1_000);
                end.notify_one();
                until_open(&world, 0).await;
                assert_eq!(away_since(&world, &node), since, "its time away is not begun again");
                assert_eq!(said_up_down(&mut world, &node), (0, 0), "nor is it said again");
            }
            until_open(&world, 0).await;
            assert!(!world.nodes.online().contains(&node), "shows away");
            assert!(away_since(&world, &node).is_some(), "since then");
            assert!(!outbox.holds_line(&node));
            assert_eq!(version_shown(&world, &node), "0.1.0", "the redial was never shown");
            if old_end_first {
                assert_eq!(said_up_down(&mut world, &node), (0, 1), "said once");
            }
            assert!(tokio::time::timeout(Duration::from_secs(10), reading).await.expect("the redial's line ends").unwrap().is_some_and(|why| !why.is_empty()), "told why");
            listening.abort();
            world.end().await;
        }
    }

    /// A connection replaced before it was shown connected never is: not
    /// over the newer one's hello, nor once that one has gone too and the
    /// node is away.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_connection_replaced_before_it_is_shown_never_shows_the_node_connected() {
        for newer_stays in [true, false] {
            let mut world = World::start(if newer_stays { "stale-shown-beside" } else { "stale-shown-after" }).await;
            let mcp = with_mcp(&world);
            let (address, listening) = world.nodes.listen("127.0.0.1:0").await.unwrap();
            let node = world.node.clone();
            let (reached, go) = world.nodes.pause_before_still_in();
            let _older = dial_as(address, &node, "0.1.0").await;
            paused(&reached).await;
            // The newer one does not stop there.
            *world.nodes.inner.before_still_in.lock().unwrap() = None;
            let mut newer = Some(dial_as(address, &node, "0.2.0").await);
            until_said_up(&mut world, &node).await;
            if !newer_stays {
                newer = None;
                until_open(&world, 1).await;
                assert_eq!(said_up_down(&mut world, &node), (0, 1));
            }
            go.notify_one();
            until_open(&world, usize::from(newer_stays)).await;
            assert_eq!(world.nodes.online().contains(&node), newer_stays, "as the newer connection left it");
            assert_eq!(away_since(&world, &node).is_none(), newer_stays);
            assert_eq!(version_shown(&world, &node), "0.2.0", "never the older one's hello");
            assert_eq!(mcp.speaks(&node), newer_stays);
            assert_eq!(said_up_down(&mut world, &node), (0, 0), "nothing said of the older one");
            drop(newer);
            listening.abort();
            world.end().await;
        }
    }

    /// A connection shown connected whose node a newer connection's end has
    /// said is away, before the older one's link-up is through: the runner
    /// is not told the node is up after it was told it is down, and nothing
    /// the link-up put in place for it is kept.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_node_gone_during_an_older_connections_link_up_is_not_said_up() {
        let mut world = World::start("gone-in-link-up").await;
        let mcp = with_mcp(&world);
        let (address, listening) = world.nodes.listen("127.0.0.1:0").await.unwrap();
        let node = world.node.clone();
        let (reached, go) = world.nodes.pause_after_shown();
        let _older = dial_as(address, &node, "0.1.0").await;
        paused(&reached).await;
        assert!(world.nodes.online().contains(&node), "shown connected");
        let newer = dial_as(address, &node, "0.2.0").await;
        until_said_up(&mut world, &node).await;
        drop(newer);
        until_open(&world, 1).await;
        assert_eq!(said_up_down(&mut world, &node), (0, 1));
        go.notify_one();
        until_open(&world, 0).await;
        assert!(!world.nodes.online().contains(&node), "away still");
        assert!(!mcp.speaks(&node), "nothing kept for it");
        assert_eq!(said_up_down(&mut world, &node), (0, 0), "never said up last");
        listening.abort();
        world.end().await;
    }

    /// What `id` was told to remove of what is staged on it, up to now.
    async fn discards_heard<S>(world: &World, id: &NodeId, socket: &mut tokio_tungstenite::WebSocketStream<S>) -> Vec<serde_json::Value>
    where
        S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
    {
        frames_heard(world, id, socket).await.into_iter().filter(|frame| frame["frame"] == "git_bundle_discard").collect()
    }

    /// A sandbox's link is told once to remove all an earlier hub left staged
    /// on it: never again as it dials back, when what is staged there is of
    /// fetches still under way, but then of those given up while it was away.
    /// Let go for good, nothing of that is kept.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_sandbox_link_that_dials_back_is_told_only_of_what_was_given_up_meanwhile() {
        let world = World::start("link-discards").await;
        let inner = world.nodes.inner.clone();
        let mut ids = pill_proto::IdGen::new();
        let link: NodeId = ids.id(1);
        inner.outbox.register_sandbox(&link, ids.id(1), "sb".into(), ids.id(1));
        let says = [pill_proto::wire::GIT_HANDOFF_FEATURE, pill_proto::wire::GIT_BUNDLE_DISCARD_FEATURE];
        let (mut sandbox, mut serving) = sandbox_saying(&world, &link, &says).await;
        assert_eq!(discards_heard(&world, &link, &mut sandbox).await, [serde_json::json!({ "frame": "git_bundle_discard", "all": true })]);
        for given_up in [None, Some("gh-a"), Some("gh-b")] {
            drop(sandbox);
            over(serving).await;
            inner.files.discard_staged(&link, given_up.iter().map(|token| (*token).to_owned()).collect());
            (sandbox, serving) = sandbox_saying(&world, &link, &says).await;
            let told: Vec<_> = given_up.iter().map(|token| serde_json::json!({ "frame": "git_bundle_discard", "tokens": [token] })).collect();
            assert_eq!(discards_heard(&world, &link, &mut sandbox).await, told);
        }
        drop(sandbox);
        over(serving).await;
        assert!(inner.files.holds(&link), "it may dial back yet");
        world.nodes.forget_sandbox(&link, "the thread's sandbox was destroyed");
        assert!(!inner.files.holds(&link), "let go for good");
        world.end().await;
    }

    /// A node turned away once its line was put, revoked or as the hub moved,
    /// is never told to remove what is staged on it, which may be another
    /// hub's by then; and nothing is kept of its having been.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_node_turned_away_is_never_told_to_remove_what_is_staged_on_it() {
        for moved in [false, true] {
            let world = World::start(&format!("discard-turned-away-{moved}")).await;
            let (address, listening) = world.nodes.listen("127.0.0.1:0").await.unwrap();
            let (node, inner) = (world.node.clone(), world.nodes.inner.clone());
            let (reached, go) = inner.outbox.pause_at(BEFORE_PUT);
            let says = [pill_proto::wire::GIT_HANDOFF_FEATURE, pill_proto::wire::GIT_BUNDLE_DISCARD_FEATURE];
            let mut socket = dial_saying(address, &node, "0.1.0", &says, false).await;
            paused(&reached).await;
            if moved {
                world.nodes.hub_moved();
            } else {
                super::door_tests::revoke(&world.hub.record, &world.owner, &node).await;
            }
            go.notify_one();
            let mut told = Vec::new();
            loop {
                match tokio::time::timeout(Duration::from_secs(10), socket.next()).await.expect("its line ends") {
                    Some(Ok(Message::Text(text))) => told.push(serde_json::from_str::<serde_json::Value>(&text).unwrap()["frame"].as_str().unwrap().to_owned()),
                    Some(Ok(Message::Close(_)) | Err(_)) | None => break,
                    Some(Ok(_)) => {}
                }
            }
            assert!(told.iter().any(|frame| frame == "welcome") && !told.iter().any(|frame| frame == "git_bundle_discard"), "moved {moved}: {told:?}");
            until_open(&world, 0).await;
            assert!(!inner.files.holds(&node), "moved {moved}");
            listening.abort();
            world.end().await;
        }
    }

    /// A sandbox's link that dials back before its old connection's end is
    /// said keeps what its new hello said and what it was given, and the
    /// runner never hears it is down; its last end is said once.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_sandbox_links_end_said_late_never_takes_a_redialled_link_down() {
        let mut world = World::start("late-end-link").await;
        let mcp = with_mcp(&world);
        let files = world.nodes.inner.files.clone();
        let link: NodeId = pill_proto::IdGen::new().id(1);
        let said = [pill_proto::wire::HUB_MCP_PROXY_FEATURE, pill_proto::wire::FILES_AGENT_READS_FEATURE];
        let (first, first_serving) = sandbox_saying(&world, &link, &said).await;
        assert_eq!(said_up_down(&mut world, &link), (1, 0));

        let (reached, go) = world.nodes.pause_before_went_away();
        drop(first);
        paused(&reached).await;
        let (second, second_serving) = sandbox_saying(&world, &link, &said).await;
        go.notify_one();
        tokio::time::timeout(Duration::from_secs(10), first_serving).await.expect("the old link's serving ends").unwrap();
        assert!(world.nodes.outbox().connected(&link), "still connected");
        assert!(mcp.speaks(&link) && files.takes_agent_reads(&link), "what it said anew and was given stays");
        assert_eq!(said_up_down(&mut world, &link), (1, 0), "said up again, never down");

        drop(second);
        tokio::time::timeout(Duration::from_secs(10), second_serving).await.expect("the link's serving ends").unwrap();
        assert!(!mcp.speaks(&link) && !files.holds(&link), "away for good: nothing kept");
        assert_eq!(said_up_down(&mut world, &link), (0, 1), "said down once");
        world.end().await;
    }

    /// What a node or a sandbox says it can do, for the tests of what its
    /// connection is given and what goes with its end.
    const GIVEN: [&str; 3] = [pill_proto::wire::HUB_MCP_PROXY_FEATURE, pill_proto::remote_cua::REMOTE_CUA_FEATURE, pill_proto::terminal::TERMINAL_PTY_FEATURE];

    /// As [`dial_as`], saying `features`, and that it has the harness `x`
    /// installed or not.
    async fn dial_saying(address: SocketAddr, node: &NodeId, version: &str, features: &[&str], installed: bool) -> NodeSocket {
        let mut said: serde_json::Value = serde_json::from_str(&hello(node)).unwrap();
        said["version"] = version.into();
        said["features"] = serde_json::json!(features);
        said["carries"] = serde_json::json!({ "harnesses": [{ "name": "x", "installed": installed }] });
        let (mut socket, _) = tokio_tungstenite::connect_async(format!("ws://{address}/")).await.unwrap();
        socket.send(Message::Text(said.to_string())).await.unwrap();
        socket
    }

    /// The hub's welcome names `skill_bundles` to a node, and to a sandbox's
    /// link, that says it: without it a node never asks for a skill whole,
    /// and only gets slower. One that does not say it is not told of it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_welcome_says_that_the_hub_sends_skills_whole() {
        async fn told<S>(mut socket: tokio_tungstenite::WebSocketStream<S>) -> bool
        where
            S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
        {
            loop {
                let message = tokio::time::timeout(Duration::from_secs(10), socket.next()).await.expect("welcomed in time").expect("open").expect("read");
                let Message::Text(text) = message else { continue };
                if let Ok(HubFrame::Welcome(welcome)) = serde_json::from_str::<HubFrame>(&text) {
                    return welcome.features.iter().any(|feature| feature == pill_proto::wire::SKILL_BUNDLES_FEATURE);
                }
            }
        }
        let world = World::start("welcome-skill-bundles").await;
        let (address, listening) = world.nodes.listen("127.0.0.1:0").await.unwrap();
        let link: NodeId = pill_proto::IdGen::new().id(1);
        let today: &[&str] = &[pill_proto::wire::HUB_SKILLS_FEATURE, pill_proto::wire::SKILL_BUNDLES_FEATURE];
        let older: &[&str] = &[pill_proto::wire::HUB_SKILLS_FEATURE];
        for (says, hears) in [(today, true), (older, false)] {
            assert_eq!(told(dial_saying(address, &world.node, "0.1.0", says, true).await).await, hears, "a node saying {says:?}");
            let (sandbox, serving) = sandbox_saying(&world, &link, says).await;
            assert_eq!(told(sandbox).await, hears, "a sandbox saying {says:?}");
            over(serving).await;
        }
        listening.abort();
        world.end().await;
    }

    type SandboxEnd = tokio_tungstenite::WebSocketStream<tokio::io::DuplexStream>;
    type Welcomed = tokio::sync::oneshot::Receiver<Result<String, String>>;

    /// As [`sandbox_saying`], on `version`, its welcome not waited for.
    async fn sandbox_dialling(world: &World, link: &NodeId, version: &str, features: &[&str]) -> (SandboxEnd, tokio::task::JoinHandle<String>, Welcomed) {
        let thread = ThreadId::parse("thr_01M7RXAANZ2SN60W5G9YW12PZC").unwrap();
        let (hub_end, sandbox_end) = tokio::io::duplex(1 << 20);
        let (hub_end, progress) = Tracked::new(hub_end);
        let socket: Socket = tokio_tungstenite::WebSocketStream::from_raw_socket(Box::new(hub_end) as Box<dyn Line>, Role::Client, None).await;
        let mut sandbox = tokio_tungstenite::WebSocketStream::from_raw_socket(sandbox_end, Role::Server, None).await;
        let (welcomed_tx, welcomed) = tokio::sync::oneshot::channel();
        let serving = {
            let (nodes, link) = (world.nodes.clone(), link.clone());
            tokio::spawn(async move { nodes.serve_sandbox(link, thread, socket, progress, None, welcomed_tx, false, true, crate::config::VERSION).await })
        };
        let mut said: serde_json::Value = serde_json::from_str(&hello(link)).unwrap();
        said["version"] = version.into();
        said["features"] = serde_json::json!(features);
        sandbox.send(Message::Text(said.to_string())).await.unwrap();
        (sandbox, serving, welcomed)
    }

    async fn welcome_of(welcomed: Welcomed) -> Result<String, String> {
        tokio::time::timeout(Duration::from_secs(10), welcomed).await.expect("answered in time").expect("answered")
    }

    /// Reads a line off until it closes, so what the hub writes always has
    /// room, and its close is answered.
    fn read_off<S>(mut socket: tokio_tungstenite::WebSocketStream<S>) -> tokio::task::JoinHandle<()>
    where
        S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
    {
        tokio::spawn(async move { while let Some(Ok(_)) = socket.next().await {} })
    }

    async fn over(serving: tokio::task::JoinHandle<String>) {
        tokio::time::timeout(Duration::from_secs(10), serving).await.expect("the link's serving ends").unwrap();
    }

    /// The kinds of the frames `id` was sent up to now: read off its end of
    /// the line up to a burst frame sent it here, and one of a handoff's,
    /// which others pass ([`is_bulk`]).
    async fn kinds_heard<S>(world: &World, id: &NodeId, socket: &mut tokio_tungstenite::WebSocketStream<S>) -> Vec<String>
    where
        S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
    {
        frames_heard(world, id, socket).await.iter().map(|frame| frame["frame"].as_str().unwrap_or_default().to_owned()).collect()
    }

    /// As [`kinds_heard`], the frames themselves.
    async fn frames_heard<S>(world: &World, id: &NodeId, socket: &mut tokio_tungstenite::WebSocketStream<S>) -> Vec<serde_json::Value>
    where
        S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
    {
        const LAST_OF_BULK: &str = "git_bundle_last_heard";
        assert!(world.nodes.outbox().send_text(id, burst(0)), "connected");
        assert!(world.nodes.outbox().send_text(id, format!(r#"{{"frame":"{LAST_OF_BULK}"}}"#)), "connected");
        let (mut frames, mut left) = (Vec::new(), 2);
        while left > 0 {
            let message = tokio::time::timeout(Duration::from_secs(10), socket.next()).await.expect("heard in time").expect("open").expect("read");
            let Message::Text(text) = message else { continue };
            let frame: serde_json::Value = serde_json::from_str(&text).unwrap();
            if frame["frame"] == "burst" || frame["frame"] == LAST_OF_BULK {
                left -= 1;
            } else {
                frames.push(frame);
            }
        }
        frames
    }

    /// Fills `id`'s queue until it is cut for falling behind: its end of the
    /// line is not read meanwhile, so its writer stops at a full pipe.
    fn overflow(outbox: &Outbox, id: &NodeId) {
        let cuts = outbox.overflows();
        let frame = format!(r#"{{"frame":"burst","n":0,"pad":"{}"}}"#, "a".repeat(1 << 16));
        while outbox.send_text(id, frame.clone()) {}
        assert_eq!(outbox.overflows(), cuts + 1, "cut for falling behind");
        assert!(!outbox.holds_line(id), "its line is dropped");
    }

    /// Ends the writer of `id`'s present line, its line kept: what a write
    /// that fails leaves, until the connection's own end.
    async fn end_writer(outbox: &Outbox, id: &NodeId) {
        let closing = {
            let (outbox, id) = (outbox.clone(), id.clone());
            tokio::spawn(async move { outbox.close_graceful(&id, "its writer ends", Duration::from_secs(60)).await })
        };
        let until = Instant::now() + Duration::from_secs(10);
        while outbox.connected(id) {
            assert!(Instant::now() < until, "its writer ends");
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
        assert!(outbox.holds_line(id), "its line is kept still");
        closing.abort();
    }

    /// Whether the router of remote computer use keeps `id` among the links
    /// it tells what they may drive.
    fn cua_keeps(world: &World, id: &NodeId) -> bool {
        world.nodes.inner.remote_cua.kept_on(id).is_some()
    }

    /// Whether the terminals keep `id` as a machine up, whatever its line:
    /// asked of one, they would wait for its answer.
    async fn terminals_keep(world: &World, id: &NodeId) -> bool {
        let outbox = world.nodes.outbox();
        let (line, _held) = outbox.line();
        let conn = world.nodes.inner.next_conn.fetch_add(1, Ordering::AcqRel);
        assert!(outbox.put(id, conn, line).installed());
        let asked = tokio::time::timeout(Duration::from_millis(300), world.nodes.inner.files.terminals().list(1, Some(id.clone()))).await;
        outbox.take(id, conn);
        !matches!(asked, Ok(Err(why)) if why == pill_proto::terminal::TERMINAL_MACHINE_OFFLINE)
    }

    /// A paired node whose line the hub itself drops, by a revoke (the way
    /// in's own, `Command::NodeRevoke`) or a write that failed
    /// ([`Outbox::drop_node`]), is said to have gone away by its connection's
    /// end as one that hung up is, once: shown away since then, its
    /// routines and the runner told, nothing it was given or asked kept.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_node_whose_line_the_hub_drops_is_said_to_have_gone_away() {
        for revoked in [true, false] {
            let mut world = World::start(if revoked { "dropped-revoked" } else { "dropped-unwritten" }).await;
            let mcp = with_mcp(&world);
            let (routines, mut routines_heard) = mpsc::unbounded_channel();
            world.nodes.set_routines(routines);
            let (address, listening) = world.nodes.listen("127.0.0.1:0").await.unwrap();
            let (node, inner) = (world.node.clone(), world.nodes.inner.clone());
            let gates = inner.reads.nodes();
            let mut socket = dial_saying(address, &node, "0.1.0", &GIVEN, true).await;
            until_said_up(&mut world, &node).await;
            assert!(mcp.speaks(&node));
            drop(inner.reads.enter(&node));
            assert!(inner.reads.nodes() > gates);
            // A password manager's pull it is still to answer.
            let pulling = {
                let (files, node) = (inner.files.clone(), node.clone());
                let pull = serde_json::from_value(serde_json::json!({ "id": "", "source": "s", "provider": "bitwarden" })).unwrap();
                tokio::spawn(async move { files.vault_sync_pull(&node, pull).await })
            };
            loop {
                let message = tokio::time::timeout(Duration::from_secs(10), socket.next()).await.expect("asked in time").unwrap().unwrap();
                if matches!(&message, Message::Text(text) if text.contains("vault_sync_pull")) {
                    break;
                }
            }

            if revoked {
                let revoke = Command::NodeRevoke(pill_proto::command::OnNode { node: node.clone() });
                world.hub.way.apply(Envelope::new("revoke", Actor::Member { member: world.owner.clone() }, revoke)).await.unwrap();
            } else {
                world.nodes.outbox().drop_node(&node, "the hub could not write what this node sent");
            }
            let reading = read_off(socket);
            until_open(&world, 0).await;
            assert!(!world.nodes.online().contains(&node), "shows away");
            assert!(away_since(&world, &node).is_some(), "since then");
            // As its connection's end says it, to these nodes' runner: a
            // revoke's own word besides (`Command::NodeRevoke`) goes to the
            // hub's, which is not heard here.
            assert_eq!(said_up_down(&mut world, &node), (0, 1), "its connection's end says it once");
            let downs = std::iter::from_fn(|| routines_heard.try_recv().ok()).filter(|msg| matches!(msg, crate::routines::Msg::NodeDown(down) if *down == node)).count();
            assert_eq!(downs, 1, "its routines hear it once");
            assert!(!mcp.speaks(&node));
            assert_eq!(inner.reads.nodes(), gates);
            assert!(tokio::time::timeout(Duration::from_secs(10), pulling).await.expect("given up at once").unwrap().is_err());
            assert!(!terminals_keep(&world, &node).await);
            assert!(!cua_keeps(&world, &node));
            reading.abort();
            listening.abort();
            world.end().await;
        }
    }

    /// A redial whose line is dropped while it is checked against the
    /// record (a revoke's cut, or its queue filled), having replaced a live
    /// one whose end found it in its place: turned away or not, the node is
    /// said to have gone away, once.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_redial_dropped_while_it_is_checked_says_the_node_went_away() {
        for (name, revoked, overflowed) in [("dropped-checked-revoked", true, false), ("dropped-checked-behind-revoked", true, true), ("dropped-checked-behind", false, true)] {
            let mut world = World::start_with(name, Some(Outbox::with_bound(64))).await;
            let (address, listening) = world.nodes.listen("127.0.0.1:0").await.unwrap();
            let (node, outbox) = (world.node.clone(), world.nodes.outbox().clone());
            let first = dial_as(address, &node, "0.1.0").await;
            until_said_up(&mut world, &node).await;
            let first = read_off(first);
            let (reached, go) = world.nodes.pause_before_still_in();
            let second = dial_as(address, &node, "0.2.0").await;
            paused(&reached).await;
            until_open(&world, 1).await;
            assert_eq!(said_up_down(&mut world, &node), (0, 0), "the redial's line is in its place");
            if revoked {
                super::door_tests::revoke(&world.hub.record, &world.owner, &node).await;
            }
            if overflowed {
                overflow(&outbox, &node);
            } else {
                outbox.drop_node(&node, "this node is no longer paired");
            }
            go.notify_one();
            let second = read_off(second);
            until_open(&world, 0).await;
            assert!(!world.nodes.online().contains(&node), "{name}: shows away");
            assert!(away_since(&world, &node).is_some());
            assert_eq!(version_shown(&world, &node), "0.1.0", "the redial was never shown");
            assert_eq!(said_up_down(&mut world, &node), (0, 1), "{name}: said once");
            first.abort();
            second.abort();
            listening.abort();
            world.end().await;
        }
    }

    /// A node cut for falling behind that dials again before that end is
    /// said stays connected; cut with none in its place, it is said away.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_node_cut_for_falling_behind_beside_a_redial_stays_as_the_redial_has_it() {
        let mut world = World::start_with("behind-redialled", Some(Outbox::with_bound(64))).await;
        let mcp = with_mcp(&world);
        let (address, listening) = world.nodes.listen("127.0.0.1:0").await.unwrap();
        let (node, outbox) = (world.node.clone(), world.nodes.outbox().clone());
        let _first = dial_as(address, &node, "0.1.0").await;
        until_said_up(&mut world, &node).await;
        let (reached, go) = world.nodes.pause_before_went_away();
        overflow(&outbox, &node);
        paused(&reached).await;
        let _second = dial_as(address, &node, "0.2.0").await;
        until_said_up(&mut world, &node).await;
        go.notify_one();
        until_open(&world, 1).await;
        assert!(world.nodes.online().contains(&node) && mcp.speaks(&node));
        assert_eq!(said_up_down(&mut world, &node), (0, 0));
        overflow(&outbox, &node);
        until_open(&world, 0).await;
        assert!(!world.nodes.online().contains(&node) && !mcp.speaks(&node));
        assert_eq!(said_up_down(&mut world, &node), (0, 1));
        listening.abort();
        world.end().await;
    }

    /// As above, of a sandbox's link: a cut is its end as any other.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_sandbox_link_cut_for_falling_behind_is_said_down_unless_it_dialled_back() {
        let mut world = World::start_with("link-behind", Some(Outbox::with_bound(64))).await;
        let mcp = with_mcp(&world);
        let (outbox, files) = (world.nodes.outbox().clone(), world.nodes.inner.files.clone());
        let link: NodeId = pill_proto::IdGen::new().id(1);
        let (first, first_serving) = sandbox_saying(&world, &link, &GIVEN).await;
        assert_eq!(said_up_down(&mut world, &link), (1, 0));
        let (reached, go) = world.nodes.pause_before_went_away();
        overflow(&outbox, &link);
        paused(&reached).await;
        let (second, second_serving) = sandbox_saying(&world, &link, &GIVEN).await;
        go.notify_one();
        drop(first);
        over(first_serving).await;
        assert!(outbox.connected(&link) && mcp.speaks(&link) && files.holds(&link));
        assert_eq!(said_up_down(&mut world, &link), (1, 0), "up again, never down");
        overflow(&outbox, &link);
        drop(second);
        over(second_serving).await;
        assert!(!mcp.speaks(&link) && !files.holds(&link), "nothing kept");
        assert_eq!(said_up_down(&mut world, &link), (0, 1), "said down once");
        assert!(world.nodes.inner.links_put.lock().unwrap().is_empty());
        world.end().await;
    }

    /// A connection whose writer ended before it was shown never shows the
    /// node connected, nor is said up; its end is said once, whether a
    /// connection it replaced had shown the node or not, and the node's time
    /// away begins with it only if one had.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_connection_whose_writer_ended_before_it_is_shown_is_never_said_up() {
        for shown_before in [true, false] {
            let mut world = World::start(if shown_before { "writer-ended-redial" } else { "writer-ended-first" }).await;
            let mcp = with_mcp(&world);
            let (address, listening) = world.nodes.listen("127.0.0.1:0").await.unwrap();
            let (node, outbox) = (world.node.clone(), world.nodes.outbox().clone());
            let mut lines = Vec::new();
            if shown_before {
                let first = dial_as(address, &node, "0.1.0").await;
                until_said_up(&mut world, &node).await;
                lines.push(read_off(first));
            }
            let (reached, go) = world.nodes.pause_before_still_in();
            lines.push(read_off(dial_as(address, &node, "0.2.0").await));
            paused(&reached).await;
            end_writer(&outbox, &node).await;
            go.notify_one();
            until_open(&world, 0).await;
            assert!(!world.nodes.online().contains(&node) && !outbox.holds_line(&node) && !mcp.speaks(&node));
            assert_ne!(version_shown(&world, &node), "0.2.0", "never shown");
            assert_eq!(said_up_down(&mut world, &node), (0, 1), "never up, and down once");
            assert_eq!(away_since(&world, &node).is_some(), shown_before);
            assert!(world.nodes.inner.nodes_put.lock().unwrap().is_empty());
            lines.iter().for_each(tokio::task::JoinHandle::abort);
            listening.abort();
            world.end().await;
        }
    }

    /// As above, of a sandbox's link: whoever waits for its welcome hears
    /// it broke, never that it is ready, nor that its server stalled.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_sandbox_link_whose_writer_ended_or_that_was_dropped_before_it_is_let_in_is_never_ready() {
        for (name, shown_before, dropped) in [("link-writer-redial", true, false), ("link-writer-first", false, false), ("link-dropped-redial", true, true), ("link-dropped-first", false, true)] {
            let mut world = World::start(name).await;
            let mcp = with_mcp(&world);
            let (outbox, inner) = (world.nodes.outbox().clone(), world.nodes.inner.clone());
            let link: NodeId = pill_proto::IdGen::new().id(1);
            let mut servings = Vec::new();
            if shown_before {
                let (first, serving) = sandbox_saying(&world, &link, &GIVEN).await;
                read_off(first);
                servings.push(serving);
                assert_eq!(said_up_down(&mut world, &link), (1, 0));
            }
            let (reached, go) = world.nodes.pause_after_link_put();
            let (sandbox, serving, welcomed) = sandbox_dialling(&world, &link, "0.2.0", &GIVEN).await;
            read_off(sandbox);
            servings.push(serving);
            paused(&reached).await;
            if dropped {
                outbox.drop_node(&link, "the thread's sandbox is put to sleep");
            } else {
                end_writer(&outbox, &link).await;
            }
            go.notify_one();
            assert_eq!(welcome_of(welcomed).await, Err(SANDBOX_LINK_BROKE_BEFORE_WELCOME.to_owned()), "{name}");
            for serving in servings {
                over(serving).await;
            }
            assert_eq!(said_up_down(&mut world, &link), (0, 1), "{name}: never up, and down once, whether a connection before it was up or not");
            assert!(inner.links_put.lock().unwrap().is_empty());
            assert!(!mcp.speaks(&link) && !inner.files.holds(&link) && world.nodes.heard(&link).is_none());
            assert!(!terminals_keep(&world, &link).await && !cua_keeps(&world, &link), "{name}");
            world.end().await;
        }
    }

    /// A link that was up ends as it dials back, and the new connection is
    /// dropped before it is said up: the link's end is said after that
    /// one's, once, whether the older end was said before (the runner may
    /// have passed it over, the new line routable by then) or comes last.
    /// A turn open on the link is never left waiting for a word.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_sandbox_link_dropped_before_it_is_said_up_is_said_down_after_an_older_ones_end() {
        for (name, older_first, let_in) in [("link-owed-put", true, false), ("link-owed-in", true, true), ("link-owed-put-last", false, false), ("link-owed-in-last", false, true)] {
            let mut world = World::start(name).await;
            let inner = world.nodes.inner.clone();
            let link: NodeId = pill_proto::IdGen::new().id(1);
            let (older, older_serving) = sandbox_saying(&world, &link, &GIVEN).await;
            assert_eq!(said_up_down(&mut world, &link), (1, 0));
            // Its line taken, its end not said yet.
            let (ending, end) = world.nodes.pause_before_went_away();
            drop(older);
            paused(&ending).await;
            let mut older_serving = Some(older_serving);
            if older_first {
                end.notify_one();
                over(older_serving.take().unwrap()).await;
                assert_eq!(said_up_down(&mut world, &link), (0, 1), "{name}: the older one's end");
            }
            let (reached, go) = if let_in { world.nodes.pause_after_shown() } else { world.nodes.pause_after_link_put() };
            let (newer, newer_serving, welcomed) = sandbox_dialling(&world, &link, "0.2.0", &GIVEN).await;
            read_off(newer);
            paused(&reached).await;
            assert!(world.nodes.outbox().connected(&link), "{name}: routable, never said up");
            world.nodes.outbox().drop_node(&link, "the thread's sandbox is put to sleep");
            go.notify_one();
            assert_eq!(welcome_of(welcomed).await, Err(SANDBOX_LINK_BROKE_BEFORE_WELCOME.to_owned()), "{name}");
            over(newer_serving).await;
            assert_eq!(said_up_down(&mut world, &link), (0, 1), "{name}: its own end is said");
            if let Some(serving) = older_serving {
                end.notify_one();
                over(serving).await;
                assert_eq!(said_up_down(&mut world, &link), (0, 0), "{name}: the older one's says nothing again");
            }
            assert!(inner.links_put.lock().unwrap().is_empty(), "{name}: nothing owed");
            world.end().await;
        }
    }

    /// A paired node that runs in a cloud sandbox is no sandbox's link: its
    /// end is a node's ([`Inner::went_away`]), and nothing is kept of it as
    /// a link's owed.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_paired_node_in_a_cloud_sandbox_is_never_kept_as_a_link() {
        let mut world = World::start("node-in-sandbox-no-link").await;
        let (address, listening) = world.nodes.listen("127.0.0.1:0").await.unwrap();
        let (node, inner) = (world.node.clone(), world.nodes.inner.clone());
        let mut said: serde_json::Value = serde_json::from_str(&hello(&node)).unwrap();
        said["sandbox"] = "boat.dev".into();
        let (mut socket, _) = tokio_tungstenite::connect_async(format!("ws://{address}/")).await.unwrap();
        socket.send(Message::Text(said.to_string())).await.unwrap();
        until_said_up(&mut world, &node).await;
        assert!(inner.links_put.lock().unwrap().is_empty());
        drop(socket);
        until_open(&world, 0).await;
        assert_eq!(said_up_down(&mut world, &node), (0, 1));
        assert!(inner.links_put.lock().unwrap().is_empty());
        listening.abort();
        world.end().await;
    }

    /// The grants of the world's hub, told of its nodes, and a word on
    /// `id`'s turns that they keep only while it stays on one version.
    fn vouched(world: &World, id: &NodeId) -> Arc<crate::grants::Grants> {
        let grants = world.nodes.grants().unwrap_or_else(|| {
            let grants = world.hub.nodes.grants().expect("the hub's grants");
            world.nodes.set_grants(grants.clone());
            grants
        });
        grants.note_turn_grant(id, &pill_proto::wire::TurnGrant { account: format!("{}a", pill_proto::wire::LEASED_ACCOUNT_PREFIX), token_digest: String::new(), auth_rejected: false });
        assert!(grants.node_reports_grants(id));
        grants
    }

    /// A sandbox's link replaced as its line is put, or during its
    /// link-up, that goes on once the newer one is up or has gone again:
    /// nothing of its own is put over the newer one's (its version among the
    /// grants, what it takes) nor left behind it, the runner never hears it
    /// up, nor the link down twice, and its waiter hears it broke.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_sandbox_link_replaced_before_it_is_up_leaves_the_newer_one_as_it_is() {
        for (name, let_in, newer_stays) in [("link-stale-put-beside", false, true), ("link-stale-put-after", false, false), ("link-stale-in-beside", true, true), ("link-stale-in-after", true, false)] {
            let mut world = World::start(name).await;
            let mcp = with_mcp(&world);
            let (outbox, inner) = (world.nodes.outbox().clone(), world.nodes.inner.clone());
            let link: NodeId = pill_proto::IdGen::new().id(1);
            let grants = vouched(&world, &link);
            let (reached, go) = if let_in { world.nodes.pause_after_shown() } else { world.nodes.pause_after_link_put() };
            let (older, older_serving, older_welcomed) = sandbox_dialling(&world, &link, "0.1.0", &GIVEN).await;
            read_off(older);
            paused(&reached).await;
            // The newer one does not stop there, and takes none of it.
            *inner.after_link_put.lock().unwrap() = None;
            let (mut newer, newer_serving, newer_welcomed) = sandbox_dialling(&world, &link, "0.2.0", &[]).await;
            assert_eq!(welcome_of(newer_welcomed).await, Ok("0.2.0".to_owned()));
            assert_eq!(said_up_down(&mut world, &link), (1, 0));
            vouched(&world, &link);
            let kept = if newer_stays {
                Some((newer, newer_serving))
            } else {
                newer.close(None).await.unwrap();
                read_off(newer);
                over(newer_serving).await;
                assert_eq!(said_up_down(&mut world, &link), (0, 1));
                None
            };
            go.notify_one();
            assert_eq!(welcome_of(older_welcomed).await, Err(SANDBOX_LINK_BROKE_BEFORE_WELCOME.to_owned()), "{name}");
            over(older_serving).await;
            assert_eq!(said_up_down(&mut world, &link), (0, 0), "{name}: nothing said of the older one");
            assert!(grants.node_reports_grants(&link), "{name}: the newer one's version stays");
            assert!(!mcp.speaks(&link), "{name}: the newer one takes none");
            assert_eq!(world.nodes.heard(&link).is_some(), newer_stays);
            assert_eq!(outbox.connected(&link), newer_stays);
            if let Some((mut newer, serving)) = kept {
                let heard = kinds_heard(&world, &link, &mut newer).await;
                assert!(!heard.iter().any(|kind| kind == "cua_targets"), "{name}: told of no machine to drive: {heard:?}");
                newer.close(None).await.unwrap();
                read_off(newer);
                over(serving).await;
                assert_eq!(said_up_down(&mut world, &link), (0, 1));
            }
            assert!(!inner.files.holds(&link) && inner.links_put.lock().unwrap().is_empty());
            assert!(!terminals_keep(&world, &link).await && !cua_keeps(&world, &link), "{name}: nothing left");
            world.end().await;
        }
    }

    /// A link's end is said once, whichever of its connections' ends comes
    /// last: an older one's after the newer one's says nothing again, and
    /// one let go for good while connected is said down there and then, its
    /// own serving's end finding it said.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_sandbox_links_end_is_said_once_whichever_connection_ends_last() {
        let mut world = World::start("link-down-once").await;
        let mcp = with_mcp(&world);
        let inner = world.nodes.inner.clone();
        let mut ids = pill_proto::IdGen::new();
        let link: NodeId = ids.id(1);
        let gates = inner.reads.nodes();
        let (older, older_serving) = sandbox_saying(&world, &link, &GIVEN).await;
        // The older one's close is never answered: it ends after the newer.
        let (newer, newer_serving) = sandbox_saying(&world, &link, &GIVEN).await;
        assert_eq!(said_up_down(&mut world, &link), (2, 0));
        drop(newer);
        over(newer_serving).await;
        assert_eq!(said_up_down(&mut world, &link), (0, 1));
        drop(older);
        over(older_serving).await;
        inner.link_went_away(&link);
        assert_eq!(said_up_down(&mut world, &link), (0, 0), "not said again");

        for connected in [true, false] {
            let gone: NodeId = ids.id(1);
            let thread: ThreadId = ids.id(1);
            inner.outbox.register_sandbox(&gone, ids.id(1), "sb".into(), thread);
            let (sandbox, serving) = sandbox_saying(&world, &gone, &GIVEN).await;
            drop(inner.reads.enter(&gone));
            inner.gap_closes.lock().unwrap().entry(gone.clone()).or_default().ask(world.clock.now());
            assert_eq!(said_up_down(&mut world, &gone), (1, 0));
            let (sandbox, serving) = if connected {
                (Some(sandbox), Some(serving))
            } else {
                drop(sandbox);
                over(serving).await;
                assert_eq!(said_up_down(&mut world, &gone), (0, 1));
                (None, None)
            };
            world.nodes.forget_sandbox(&gone, "the thread's sandbox was destroyed");
            assert_eq!(said_up_down(&mut world, &gone), (0, usize::from(connected)), "said as it is let go");
            let kept = |inner: &Inner| inner.files.holds(&gone) || inner.gap_closes.lock().unwrap().contains_key(&gone) || inner.reads.nodes() > gates || mcp.speaks(&gone) || !inner.links_put.lock().unwrap().is_empty();
            assert!(!kept(&inner), "nothing of it is kept");
            if let (Some(sandbox), Some(serving)) = (sandbox, serving) {
                read_off(sandbox);
                over(serving).await;
            }
            assert_eq!(said_up_down(&mut world, &gone), (0, 0), "its serving's end says nothing again");
            assert!(!kept(&inner) && !cua_keeps(&world, &gone));
        }
        world.end().await;
    }

    /// A harness `x` the workspace added.
    fn harness_x() -> pill_proto::Harness {
        pill_proto::Harness {
            name: "x".into(),
            state: Default::default(),
            icon: None,
            version: "1".into(),
            from: String::new(),
            settings: Default::default(),
            retire_failed: None,
            rev: pill_proto::Revision::ZERO,
            created_rev: pill_proto::Revision::ZERO,
        }
    }

    /// A node's connection replaced before it is shown, or during its
    /// link-up, by one that takes less: its version among the grants, what
    /// it carries, its settings and what it takes never reach over the newer
    /// one's, and the runner never hears it up over it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_connection_replaced_during_its_welcome_never_reaches_over_the_newer_one() {
        for in_link_up in [false, true] {
            let mut world = World::start(if in_link_up { "stale-in-link-up" } else { "stale-before-shown" }).await;
            let mcp = with_mcp(&world);
            let (address, listening) = world.nodes.listen("127.0.0.1:0").await.unwrap();
            let (node, inner) = (world.node.clone(), world.nodes.inner.clone());
            let _ = inner.settings.harnesses(vec![harness_x()]);
            let grants = vouched(&world, &node);
            let (reached, go) = if in_link_up { world.nodes.pause_after_shown() } else { world.nodes.pause_before_still_in() };
            let older = dial_saying(address, &node, "0.1.0", &GIVEN, false).await;
            paused(&reached).await;
            *inner.before_still_in.lock().unwrap() = None;
            let mut newer = dial_saying(address, &node, "0.2.0", &[], true).await;
            until_said_up(&mut world, &node).await;
            vouched(&world, &node);
            let before = kinds_heard(&world, &node, &mut newer).await;
            assert!(before.iter().any(|kind| kind == "settings"), "the newer one is sent its own: {before:?}");
            go.notify_one();
            let older = read_off(older);
            until_open(&world, 1).await;
            assert_eq!(said_up_down(&mut world, &node), (0, 0), "never said up over the newer one");
            assert_eq!(version_shown(&world, &node), "0.2.0");
            assert!(grants.node_reports_grants(&node), "the newer one's version stays");
            assert!(inner.settings.orders(&node).is_empty(), "what the newer one carries stays");
            assert!(!mcp.speaks(&node), "nor is it given what it does not take");
            // Its own welcome's (what it has looked at, its settings again)
            // may still come: only what the older one said it takes, or
            // lacks, would be the older one's.
            let after = kinds_heard(&world, &node, &mut newer).await;
            assert!(!after.iter().any(|kind| ["harness", "cua_targets", "mcp_host_catalog"].contains(&kind.as_str())), "sent nothing of the older one's: {after:?}");
            assert!(!cua_keeps(&world, &node));
            older.abort();
            listening.abort();
            world.end().await;
        }
    }

    /// A node back on a connection that takes less, or more, than the one it
    /// replaced has what it says now, whether the older one is through with
    /// its link-up or still in it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_redial_that_takes_less_or_more_is_given_what_it_says() {
        for (name, in_link_up, more) in [("takes-less", false, false), ("takes-more", false, true), ("takes-more-in-link-up", true, true)] {
            let mut world = World::start(name).await;
            let mcp = with_mcp(&world);
            let (address, listening) = world.nodes.listen("127.0.0.1:0").await.unwrap();
            let node = world.node.clone();
            let (had, has): (&[&str], &[&str]) = if more { (&[], &GIVEN) } else { (&GIVEN, &[]) };
            let pause = in_link_up.then(|| world.nodes.pause_after_shown());
            let older = read_off(dial_saying(address, &node, "0.1.0", had, true).await);
            match &pause {
                Some((reached, _)) => paused(reached).await,
                None => until_said_up(&mut world, &node).await,
            }
            let newer = read_off(dial_saying(address, &node, "0.2.0", has, true).await);
            until_said_up(&mut world, &node).await;
            if let Some((_, go)) = &pause {
                go.notify_one();
            }
            until_open(&world, 1).await;
            assert_eq!(mcp.speaks(&node), more, "{name}");
            assert_eq!(said_up_down(&mut world, &node), (0, 0));
            assert_eq!(cua_keeps(&world, &node), more, "{name}");
            older.abort();
            newer.abort();
            listening.abort();
            world.end().await;
        }
    }

    /// What a link-up put in place that the connection the node has now does
    /// not take goes again ([`Inner::undo_overtaken_link_up`]); what it takes
    /// stays. One whose connection ended puts nothing in place at all.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn what_an_overtaken_link_up_put_in_place_late_goes_again() {
        let given: Vec<String> = GIVEN.iter().map(|f| (*f).to_owned()).collect();
        for sandbox in [false, true] {
            for (name, takes, stays) in [("late-link-up-less", false, true), ("late-link-up-same", true, true), ("late-link-up-gone", true, false)] {
                let mut world = World::start(&format!("{name}-{sandbox}")).await;
                let mcp = with_mcp(&world);
                let (address, listening) = world.nodes.listen("127.0.0.1:0").await.unwrap();
                let inner = world.nodes.inner.clone();
                let says: &[&str] = if takes { &GIVEN } else { &[] };
                let id = if sandbox { pill_proto::IdGen::new().id(1) } else { world.node.clone() };
                let reading = if sandbox { read_off(sandbox_saying(&world, &id, says).await.0) } else { read_off(dial_saying(address, &id, "0.2.0", says, true).await) };
                until_said_up(&mut world, &id).await;
                let conn = inner.outbox.connection(&id).expect("connected");
                if !stays {
                    reading.abort();
                    until_open(&world, 0).await;
                }
                inner.remote_cua_link_up(&id, conn, &given, None).await;
                mcp.link_up(&id, conn, &given, sandbox).await;
                assert_eq!((mcp.speaks(&id), cua_keeps(&world, &id)), (stays, stays), "{name}, sandbox {sandbox}");
                {
                    let _noting = inner.noting.lock().unwrap();
                    inner.undo_overtaken_link_up(&id);
                }
                let kept = takes && stays;
                assert_eq!(mcp.speaks(&id), kept, "{name}, sandbox {sandbox}");
                assert_eq!(cua_keeps(&world, &id), kept, "{name}, sandbox {sandbox}");
                reading.abort();
                listening.abort();
                world.end().await;
            }
        }
    }

    /// How many times routines were told a node came and `node` went, up to
    /// now.
    fn routines_told(routines: &mut mpsc::UnboundedReceiver<crate::routines::Msg>, node: &NodeId) -> (usize, usize) {
        let (mut ups, mut downs) = (0, 0);
        while let Ok(msg) = routines.try_recv() {
            ups += usize::from(matches!(msg, crate::routines::Msg::NodeUp));
            downs += usize::from(matches!(msg, crate::routines::Msg::NodeDown(ref down) if down == node));
        }
        (ups, downs)
    }

    async fn close_heard(reading: tokio::task::JoinHandle<Option<String>>) -> String {
        tokio::time::timeout(Duration::from_secs(10), reading).await.expect("its line ends").unwrap().expect("told why")
    }

    /// `itm_01MAJ648PNGTRSRHSTJDZ7A01M`: a node's connection held up between
    /// its welcome and its line being put, while the node dials again. Once
    /// it goes on, with the newer connection live or gone again, it is told
    /// to close and nothing of it is kept or said: the newer one's line, its
    /// features, whose the node is and what it was told is watched all stay,
    /// and a node that is away is not brought back.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_connection_held_up_before_its_line_is_put_never_takes_a_newer_ones_place() {
        held_up_at(BEFORE_PUT, "put").await;
    }

    /// As above, held up between its hello and its welcome: a node that is
    /// not welcomed in time, or starts again, dials without having read one.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_connection_held_up_before_its_welcome_never_takes_a_newer_ones_place() {
        held_up_at(BEFORE_WELCOME, "welcome").await;
    }

    async fn held_up_at(point: &'static str, name: &str) {
        for newer_stays in [true, false] {
            let mut world = World::start(&format!("held-up-{name}-{newer_stays}")).await;
            let mcp = with_mcp(&world);
            let (routines, mut routines_heard) = mpsc::unbounded_channel();
            world.nodes.set_routines(routines);
            let (address, listening) = world.nodes.listen("127.0.0.1:0").await.unwrap();
            let (node, inner) = (world.node.clone(), world.nodes.inner.clone());
            let (reached, go) = inner.outbox.pause_at(point);
            let (_, older) = hear_bursts(dial_saying(address, &node, "0.1.0", &GIVEN, false).await);
            paused(&reached).await;
            assert!(!inner.outbox.holds_line(&node), "its line not put yet");

            let mut newer = Some(read_off(dial_saying(address, &node, "0.2.0", &[pill_proto::wire::FILES_AGENT_READS_FEATURE], true).await));
            until_said_up(&mut world, &node).await;
            let live = inner.outbox.connection(&node);
            // What only a connection put in its place would change.
            {
                let _noting = inner.noting.lock().unwrap();
                inner.note_managed(&node, ManagedMark::AgentManaged(None));
            }
            inner.cua_watch_sent.lock().unwrap().insert(node.clone(), Vec::new());
            inner.files.note_system(&node, "Ubuntu 24.04");
            if !newer_stays {
                newer.take().unwrap().abort();
                // The older one counts as served only from its welcome on.
                until_open(&world, usize::from(point == BEFORE_PUT)).await;
                assert_eq!(said_up_down(&mut world, &node), (0, 1));
            }
            let since = away_since(&world, &node);
            world.clock.advance(1_000);

            go.notify_one();
            assert_eq!(close_heard(older).await, NEWER_CONNECTION);
            until_open(&world, usize::from(newer_stays)).await;
            assert_eq!(inner.outbox.connection(&node), live.filter(|_| newer_stays), "as the newer one left it");
            assert_eq!(inner.outbox.holds_line(&node), newer_stays);
            assert_eq!(world.nodes.online().contains(&node), newer_stays);
            assert_eq!(away_since(&world, &node), since);
            assert_eq!(version_shown(&world, &node), "0.2.0");
            assert!(inner.files.takes_agent_reads(&node), "the newer one's features stay");
            assert!(inner.files.isolates_integration_home(&node), "and its system");
            assert_eq!(inner.files.noted_managed(&node), Some(Some(None)), "whose it is stays");
            assert_eq!(inner.managed.lock().unwrap().get(&node), Some(&None));
            assert!(inner.cua_watch_sent.lock().unwrap().contains_key(&node), "what it was told is watched stays told");
            assert!(!mcp.speaks(&node) && !cua_keeps(&world, &node), "nothing it takes is kept");
            assert_eq!(inner.nodes_put.lock().unwrap().contains(&node), newer_stays, "one end owed for the newer one alone");
            assert_eq!(said_up_down(&mut world, &node), (0, 0), "the runner hears nothing of it");
            assert_eq!(routines_told(&mut routines_heard, &node), (1, usize::from(!newer_stays)), "routines hear the newer one alone");
            newer.iter().for_each(tokio::task::JoinHandle::abort);
            listening.abort();
            world.end().await;
        }
    }

    /// As above, of a sandbox's link; and of one whose sandbox is let go
    /// meanwhile, which nothing brings back: its number is forgotten with it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_sandbox_link_held_up_before_its_line_is_put_never_comes_in_after_a_newer_one_or_its_end() {
        link_held_up_at(BEFORE_PUT, "put").await;
    }

    /// As above, held up between its hello and its welcome.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_sandbox_link_held_up_before_its_welcome_never_comes_in_after_a_newer_one_or_its_end() {
        link_held_up_at(BEFORE_WELCOME, "welcome").await;
    }

    async fn link_held_up_at(point: &'static str, held: &str) {
        #[derive(Clone, Copy, PartialEq)]
        enum Meanwhile {
            Redialled,
            RedialledAndGone,
            LetGo,
        }
        for (name, meanwhile) in [("link-held-beside", Meanwhile::Redialled), ("link-held-after", Meanwhile::RedialledAndGone), ("link-held-let-go", Meanwhile::LetGo)] {
            let mut world = World::start(&format!("{name}-{held}")).await;
            let mcp = with_mcp(&world);
            let inner = world.nodes.inner.clone();
            let mut ids = pill_proto::IdGen::new();
            let link: NodeId = ids.id(1);
            inner.outbox.register_sandbox(&link, ids.id(1), "sb".into(), ids.id(1));
            let (reached, go) = inner.outbox.pause_at(point);
            let (older, older_serving, older_welcomed) = sandbox_dialling(&world, &link, "0.1.0", &GIVEN).await;
            let (_, older) = hear_bursts(older);
            paused(&reached).await;
            assert!(!inner.outbox.holds_line(&link) && !world.nodes.is_sandbox_link(&link), "nothing of it is noted yet");

            let mut kept = None;
            if meanwhile == Meanwhile::LetGo {
                world.nodes.forget_sandbox(&link, "the thread's sandbox was destroyed");
            } else {
                let (newer, serving, welcomed) = sandbox_dialling(&world, &link, "0.2.0", &[pill_proto::wire::FILES_AGENT_READS_FEATURE]).await;
                assert_eq!(welcome_of(welcomed).await, Ok("0.2.0".to_owned()));
                assert_eq!(said_up_down(&mut world, &link), (1, 0));
                if meanwhile == Meanwhile::Redialled {
                    kept = Some((newer, serving));
                } else {
                    drop(newer);
                    over(serving).await;
                    assert_eq!(said_up_down(&mut world, &link), (0, 1));
                }
            }
            let live = inner.outbox.connection(&link);

            go.notify_one();
            assert_eq!(welcome_of(older_welcomed).await, Err(SANDBOX_LINK_BROKE_BEFORE_WELCOME.to_owned()), "{name}");
            assert!(!close_heard(older).await.is_empty(), "{name}: told why");
            over(older_serving).await;
            let stays = kept.is_some();
            assert_eq!(inner.outbox.connection(&link), live, "{name}");
            assert_eq!(inner.outbox.holds_line(&link), stays, "{name}");
            assert_eq!(inner.link_features.lock().unwrap().get(&link).map(|(conn, _)| *conn), live, "{name}: under the newer one's number");
            assert_eq!(inner.sandbox_features.lock().unwrap().get(&link).map(|(conn, _)| *conn), live, "{name}");
            assert_eq!(world.nodes.says(&link, pill_proto::wire::FILES_AGENT_READS_FEATURE), stays, "{name}");
            assert!(!world.nodes.says(&link, pill_proto::terminal::TERMINAL_PTY_FEATURE), "{name}: never what the older one said");
            assert_eq!((inner.files.holds(&link), inner.files.takes_agent_reads(&link)), (stays, stays), "{name}");
            assert_eq!(world.nodes.heard(&link).is_some(), stays, "{name}");
            assert_eq!(inner.links_put.lock().unwrap().contains(&link), stays, "{name}");
            assert!(!mcp.speaks(&link) && !cua_keeps(&world, &link), "{name}");
            assert_eq!(said_up_down(&mut world, &link), (0, 0), "{name}: the runner hears nothing of it");
            if let Some((newer, serving)) = kept {
                drop(newer);
                over(serving).await;
                assert_eq!(said_up_down(&mut world, &link), (0, 1), "{name}: the newer one's own end");
            }
            world.end().await;
        }
    }

    /// `itm_01MAJVWBQRV3PZRGEBSRPPGRTN`, as of a sandbox's link: a node that
    /// was up ends as it dials again, and the new connection is dropped once
    /// its line is put, before it is shown. The runner hears that end too,
    /// whether the older one's was said before it or comes last; a node away
    /// already stays away since it was, its routines told nothing more.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_node_dropped_before_it_is_shown_is_said_down_after_an_older_ones_end() {
        for older_first in [true, false] {
            let mut world = World::start(if older_first { "node-owed" } else { "node-owed-last" }).await;
            let (routines, mut routines_heard) = mpsc::unbounded_channel();
            world.nodes.set_routines(routines);
            let (address, listening) = world.nodes.listen("127.0.0.1:0").await.unwrap();
            let (node, inner) = (world.node.clone(), world.nodes.inner.clone());
            let older = dial_as(address, &node, "0.1.0").await;
            until_said_up(&mut world, &node).await;
            let (ending, end) = world.nodes.pause_before_went_away();
            drop(older);
            paused(&ending).await;
            if older_first {
                end.notify_one();
                until_open(&world, 0).await;
                assert_eq!(said_up_down(&mut world, &node), (0, 1), "the older one's end");
                assert!(inner.nodes_put.lock().unwrap().is_empty());
            }
            let since = away_since(&world, &node);
            assert_eq!(since.is_some(), older_first);
            world.clock.advance(1_000);

            let (reached, go) = world.nodes.pause_before_still_in();
            let newer = read_off(dial_as(address, &node, "0.2.0").await);
            paused(&reached).await;
            assert!(inner.outbox.connected(&node), "routable, never shown");
            inner.outbox.drop_node(&node, "the hub could not write what this node sent");
            go.notify_one();
            until_open(&world, usize::from(!older_first)).await;
            assert_eq!(said_up_down(&mut world, &node), (0, 1), "its own end is said");
            if older_first {
                assert_eq!(away_since(&world, &node), since, "away since the older one's end");
            } else {
                assert!(away_since(&world, &node).is_some());
                end.notify_one();
                until_open(&world, 0).await;
                assert_eq!(said_up_down(&mut world, &node), (0, 0), "the older one's says nothing again");
            }
            assert_eq!(version_shown(&world, &node), "0.1.0", "the newer one was never shown");
            assert!(inner.nodes_put.lock().unwrap().is_empty(), "nothing owed");
            assert_eq!(routines_told(&mut routines_heard, &node), (1, 1), "its routines hear it come and go once");
            newer.abort();
            listening.abort();
            world.end().await;
        }
    }

    /// The kinds of the frames sent down `rx` so far, taken out.
    fn kinds_sent(rx: &mut mpsc::Receiver<Out>) -> Vec<String> {
        std::iter::from_fn(|| rx.try_recv().ok())
            .filter_map(|out| if let Out::Frame(text) = out { Some(serde_json::from_str::<serde_json::Value>(&text).unwrap()["frame"].as_str().unwrap_or_default().to_owned()) } else { None })
            .collect()
    }

    /// A turn the record does not run, sent and its start not taken, is kept
    /// no longer than the refusal of what it asked: no piece may ever say it
    /// is over. Nothing else here would let go of it (no link came up, so the
    /// router looks at none by itself).
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_refused_turn_ahead_of_its_start_is_not_kept() {
        use pill_proto::remote_cua::{CuaRpcOp, CuaRpcReq};
        let world = World::start("cua-refused-ahead").await;
        let mcp = with_mcp(&world);
        let (node, inner) = (world.node.clone(), world.nodes.inner.clone());
        let thread = thread_made(&world, "Ended before it began", serde_json::json!({})).await;
        world.hub.transcripts.set(&thread, crate::transcripts::Meta::Link(Some(node.clone())));
        let turn: pill_proto::TurnId = "trn_01ARZ3NDEKTSV4RRFFQ69G5F08".parse().unwrap();
        mcp.give(&node, &thread, Some((&turn, Default::default())), None, &[]);
        let view = world.hub.transcripts.turn_view(&thread).unwrap();
        assert!(mcp.turn_held(&view, &node, &thread).is_some(), "the premise: sent, and not begun");

        let refused = world.nodes.may_type_on(&thread, &node).await.unwrap_err();
        assert!(refused.contains("turn has ended"), "{refused}");
        assert!(!inner.remote_cua.keeps_turn(&thread), "typed for no more");

        let (line, mut rx) = inner.outbox.line();
        assert!(inner.outbox.put(&node, 1, line).installed());
        let op = CuaRpcOp::Call { name: "click".into(), arguments: serde_json::json!({ "x": 10, "y": 20 }) };
        inner.remote_cua_take_req(&node, CuaRpcReq { req_id: "r1".into(), thread: thread.clone(), target: None, turn_mark: None, op });
        let until = Instant::now() + Duration::from_secs(10);
        while !kinds_sent(&mut rx).contains(&"cua_rpc_reply".to_owned()) {
            assert!(Instant::now() < until, "the call is answered");
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
        assert!(!inner.remote_cua.keeps_turn(&thread), "called for no more");

        inner.remote_cua_stop_thread(&thread);
        assert!(inner.remote_cua.keeps_turn(&thread), "the premise: one is kept until something lets go of it");
        world.end().await;
    }

    /// `itm_01MAJVWBQRV3PZRGEBSRPPGRTN`: a link-up whose connection was
    /// replaced puts nothing in place, and one replaced while it reads the
    /// record sends the newer connection nothing made for its own. The newer
    /// one's link-up then tells it all afresh.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_link_up_never_reaches_a_connection_that_took_its_place() {
        let world = World::start("link-up-conn").await;
        let mcp = with_mcp(&world);
        let (node, inner) = (world.node.clone(), world.nodes.inner.clone());
        let given: Vec<String> = GIVEN.iter().map(|f| (*f).to_owned()).collect();
        let put = |conn: u64| {
            let (line, rx) = inner.outbox.line();
            assert!(inner.outbox.put(&node, conn, line).installed());
            rx
        };
        let _first = put(1);
        let mut second = put(2);
        inner.remote_cua_link_up(&node, 1, &given, None).await;
        mcp.link_up(&node, 1, &given, false).await;
        assert!(!cua_keeps(&world, &node) && !mcp.speaks(&node), "replaced before its link-up: nothing in place");
        assert!(kinds_sent(&mut second).is_empty());

        // Replaced while the machines it may drive are read.
        let (reached, go) = inner.outbox.pause_at(CUA_TARGETS_READ);
        let linking = {
            let (inner, node, given) = (inner.clone(), node.clone(), given.clone());
            tokio::spawn(async move { inner.remote_cua_link_up(&node, 2, &given, None).await })
        };
        paused(&reached).await;
        let mut third = put(3);
        go.notify_one();
        linking.await.unwrap();
        assert!(!kinds_sent(&mut third).contains(&"cua_targets".to_owned()), "never told what the one before it may drive");
        inner.remote_cua_link_up(&node, 3, &given, None).await;
        assert!(kinds_sent(&mut third).contains(&"cua_targets".to_owned()), "told by its own link-up");
        inner.remote_cua_link_up(&node, 2, &given, None).await;
        assert_eq!(inner.remote_cua.kept_on(&node), Some(3), "an older one's never takes its place");

        // Replaced while what it hosts is read.
        let (reached, go) = inner.outbox.pause_at("mcp catalogs read");
        let linking = {
            let (mcp, node, given) = (mcp.clone(), node.clone(), given.clone());
            tokio::spawn(async move { mcp.link_up(&node, 3, &given, false).await })
        };
        paused(&reached).await;
        let mut fourth = put(4);
        go.notify_one();
        linking.await.unwrap();
        assert!(!kinds_sent(&mut fourth).contains(&"mcp_host_catalog".to_owned()), "never sent the one before it's catalog");
        assert!(!mcp.catalog_sent_to(&node), "nor noted as sent it");
        mcp.link_up(&node, 4, &given, false).await;
        assert!(kinds_sent(&mut fourth).contains(&"mcp_host_catalog".to_owned()), "sent it by its own link-up");
        world.end().await;
    }

    /// `itm_01MAPK56G839V7J40NDVBG4SVV`: a host is ready for the hub's MCP
    /// calls without waiting for the machines it may drive to be read; one
    /// that does not take them is known to at once.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_host_is_ready_for_calls_while_its_machines_are_still_read() {
        let world = World::start("link-up-together").await;
        let mcp = with_mcp(&world);
        let (node, inner) = (world.node.clone(), world.nodes.inner.clone());
        let given: Vec<String> = GIVEN.iter().map(|f| (*f).to_owned()).collect();
        let (line, mut sent) = inner.outbox.line();
        assert!(inner.outbox.put(&node, 1, line).installed());
        let (reached, go) = inner.outbox.pause_at(CUA_TARGETS_READ);
        let linking = {
            let (inner, node) = (inner.clone(), node.clone());
            tokio::spawn(async move { inner.link_up(&node, 1, &given, None, false).await })
        };
        paused(&reached).await;
        tokio::time::timeout(Duration::from_secs(10), async {
            while !mcp.hosts_now(&node) {
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
        })
        .await
        .expect("ready meanwhile");
        assert!(!linking.is_finished());
        go.notify_one();
        linking.await.unwrap();
        let sent = kinds_sent(&mut sent);
        assert!(sent.contains(&"cua_targets".to_owned()) && sent.contains(&"mcp_host_catalog".to_owned()), "{sent:?}");
        assert!(!mcp.unspeaking(&node));

        // Back on an older Pill.
        let (line, _older) = inner.outbox.line();
        assert!(inner.outbox.put(&node, 2, line).installed());
        inner.link_up(&node, 2, &[], None, false).await;
        assert!(mcp.unspeaking(&node) && !mcp.hosts_now(&node));
        world.end().await;
    }

    /// `itm_01MAJVWBQRV3PZRGEBSRPPGRTN`: what an older connection says it
    /// carries, read only once a newer one is in its place, is never kept
    /// over that one's, nor orders anything of it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn what_an_older_connection_carries_is_never_kept_over_a_newer_ones() {
        let world = World::start("late-carries").await;
        let (node, inner) = (world.node.clone(), world.nodes.inner.clone());
        let _ = inner.settings.harnesses(vec![harness_x()]);
        let carries = |installed: bool| NodeFrame::Carries(serde_json::from_value(serde_json::json!({ "harnesses": [{ "name": "x", "installed": installed }] })).unwrap());
        let (older, mut older_rx) = inner.outbox.line();
        inner.outbox.put(&node, 1, older);
        assert_eq!(inner.take_frame(&node, &SentCatalogs::default(), Some(1), carries(false), false, false).await, None);
        assert_eq!(kinds_sent(&mut older_rx), ["harness"], "ordered what it lacks, on its own connection");

        let (newer, mut newer_rx) = inner.outbox.line();
        inner.outbox.put(&node, 2, newer);
        assert_eq!(inner.take_frame(&node, &SentCatalogs::default(), Some(2), carries(true), false, false).await, None);
        assert_eq!(inner.take_frame(&node, &SentCatalogs::default(), Some(1), carries(false), false, false).await, None);
        assert!(world.nodes.carries(&node).unwrap().harnesses[0].installed, "what the newer one carries stays");
        assert!(inner.settings.orders(&node).is_empty(), "among the settings too");
        assert!(kinds_sent(&mut newer_rx).is_empty(), "nothing is ordered of it");
        world.end().await;
    }

    /// `itm_01MAJVWBQRV3PZRGEBSRPPGRTN`: a connection replaced or dropped
    /// before it is said up starts nothing its coming back would: routines
    /// are not told, and the jobs its hello named are not put right on the
    /// newer one.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_connection_never_said_up_starts_nothing_of_its_coming_back() {
        for (name, shown, replaced) in [("unsaid-put-replaced", false, true), ("unsaid-shown-replaced", true, true), ("unsaid-put-dropped", false, false), ("unsaid-shown-dropped", true, false)] {
            let mut world = World::start(name).await;
            let (routines, mut routines_heard) = mpsc::unbounded_channel();
            world.nodes.set_routines(routines);
            let (address, listening) = world.nodes.listen("127.0.0.1:0").await.unwrap();
            let (node, inner) = (world.node.clone(), world.nodes.inner.clone());
            // It runs a job the record does not hold: said up, it is told to
            // stop it.
            let naming_a_job = || async {
                let mut said: serde_json::Value = serde_json::from_str(&hello(&node)).unwrap();
                said["jobs"] = serde_json::json!(["job_01JD0000000000000000000001"]);
                let (mut socket, _) = tokio_tungstenite::connect_async(format!("ws://{address}/")).await.unwrap();
                socket.send(Message::Text(said.to_string())).await.unwrap();
                socket
            };
            let (reached, go) = if shown { world.nodes.pause_after_shown() } else { world.nodes.pause_before_still_in() };
            let older = read_off(naming_a_job().await);
            paused(&reached).await;
            *inner.before_still_in.lock().unwrap() = None;
            if replaced {
                let mut newer = dial_as(address, &node, "0.2.0").await;
                until_said_up(&mut world, &node).await;
                go.notify_one();
                until_open(&world, 1).await;
                // Longer than its jobs wait for the lanes before them.
                tokio::time::sleep(Duration::from_millis(300)).await;
                let heard = kinds_heard(&world, &node, &mut newer).await;
                assert!(!heard.contains(&"stop_job".to_owned()), "{name}: {heard:?}");
                assert_eq!(routines_told(&mut routines_heard, &node), (1, 0), "{name}: the newer one alone");
                assert_eq!(said_up_down(&mut world, &node), (0, 0), "{name}");
                drop(newer);
            } else {
                inner.outbox.drop_node(&node, "the hub could not write what this node sent");
                go.notify_one();
                until_open(&world, 0).await;
                assert_eq!(routines_told(&mut routines_heard, &node), (0, usize::from(shown)), "{name}");
                assert_eq!(said_up_down(&mut world, &node), (0, 1), "{name}");
            }
            until_open(&world, 0).await;

            // One said up does start them.
            let mut last = naming_a_job().await;
            tokio::time::timeout(Duration::from_secs(10), async {
                while let Some(Ok(message)) = last.next().await {
                    if matches!(&message, Message::Text(text) if text.contains("\"stop_job\"")) {
                        return;
                    }
                }
                panic!("{name}: its line closed");
            })
            .await
            .expect("told to stop the job it alone knows of");
            assert_eq!(routines_told(&mut routines_heard, &node).0, 1, "{name}");
            older.abort();
            listening.abort();
            world.end().await;
        }
    }

    /// What the record holds of `node`.
    async fn row_of(world: &World, node: &NodeId) -> pill_proto::Node {
        let id = node.clone();
        world.hub.record.read(move |store| store.find::<pill_proto::Node>(id.as_str())).await.unwrap().expect("its row")
    }

    /// Waits until the record says `node`'s system is `os`: long, as each
    /// report queued before it is a commit of its own, up to a second each
    /// on a busy disk.
    async fn until_os(world: &World, node: &NodeId, os: &str) {
        let until = Instant::now() + Duration::from_secs(90);
        while row_of(world, node).await.os != os {
            assert!(Instant::now() < until, "{os}: what it said is kept");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    /// A machine's system, its Isolated VM and its computer use as one hello
    /// (`mark`) says them: the last held by `holder`.
    fn machine_said(mark: &str, holder: &ThreadId) -> (String, pill_proto::vm::VmReport, pill_proto::cua::ComputerUseStatus) {
        let vm = pill_proto::vm::VmReport::unavailable(pill_proto::VmDriverKind::None, format!("said by {mark}"));
        let lease = pill_proto::cua::CuaLeaseSummary { holder: Some(holder.clone()), ..Default::default() };
        let cua = pill_proto::cua::ComputerUseStatus { available: false, last_error: Some(format!("said by {mark}")), lease, ..Default::default() };
        (format!("System of {mark}"), vm, cua)
    }

    /// A turn's start read on a connection a newer one took the place of is
    /// let go: the newer hello said what is live, and that start, taken after
    /// it, would show open a turn nothing would ever cut. The newer one says
    /// it again. One whose connection ended with none after it is taken.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_turns_start_read_on_a_replaced_connection_is_let_go() {
        let world = World::start("late-start").await;
        let (node, inner) = (world.node.clone(), world.nodes.inner.clone());
        let mut ids = pill_proto::IdGen::new();
        let (thread, alone): (ThreadId, ThreadId) = (ids.id(1), ids.id(1));
        let begins = |thread: &ThreadId| {
            let NodeFrame::Entry(piece) = ahead_of(thread) else { unreachable!() };
            let turn = Some(pill_proto::wire::TurnMark::Started { harness: None, model: None, member: false, grant: None, turn_id: None });
            NodeFrame::Entry(pill_proto::wire::EntryFrame { seq: 1, entry: None, turn, ..piece })
        };
        let (older, _older_rx) = inner.outbox.line();
        inner.outbox.put(&node, 1, older);
        let (newer, _newer_rx) = inner.outbox.line();
        inner.outbox.put(&node, 2, newer);
        let open = || inner.transcripts.may_be_open_on(&node);
        assert_eq!(inner.take_frame(&node, &SentCatalogs::default(), Some(1), begins(&thread), false, false).await, None);
        inner.transcripts.flush().await;
        assert!(open().is_empty(), "never taken: {:?}", open());
        assert_eq!(inner.take_frame(&node, &SentCatalogs::default(), Some(2), begins(&thread), false, false).await, None);
        inner.transcripts.flush().await;
        assert_eq!(open().get(&thread), Some(&1), "said again on the newer one");

        assert!(inner.outbox.take(&node, 2));
        assert_eq!(inner.take_frame(&node, &SentCatalogs::default(), Some(2), begins(&alone), false, false).await, None);
        inner.transcripts.flush().await;
        assert_eq!(open().get(&alone), Some(&1), "its last words are heard");
        world.end().await;
    }

    /// Demotes `world`'s hub as a move does, what it does of that by itself
    /// ended first ([`World::quiet_hub`]): the nodes' lines stay open, as
    /// they do until [`Nodes::hub_moved`].
    async fn demote(world: &World) {
        let start: Command = serde_json::from_value(serde_json::json!({ "name": "workspace.move_hub", "args": { "dest": { "kind": "new", "mode": "standalone" }, "digest": format!("sha256:{}", "ab".repeat(32)) } })).unwrap();
        world.hub.record.apply(Envelope::new("move", Actor::Member { member: world.owner.clone() }, start)).await.unwrap();
        let demoted = Command::HubDemoted(pill_proto::command::HubDemoted { to: "a new machine".into(), export_id: "e1".into() });
        world.hub.record.hub("demoted:e1", demoted).await.unwrap();
        assert!(world.hub.record.is_demoted());
    }

    /// `itm_01MBA916F0ZBCHR22M2PMZBAEK`: a piece that comes once a move
    /// demoted this copy, its node's line not closed yet, is neither written
    /// nor acknowledged here, so its node keeps it for the hub it moved to:
    /// the next of a thread, one of a thread held nowhere, one sent again, one
    /// past a gap, one of a dropped thread, and one a server is refused.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_piece_that_comes_once_this_copy_is_demoted_is_neither_written_nor_acknowledged() {
        let mut world = World::start("demoted-piece").await;
        let (_, attached) = project_with_thread(&world, "Shop").await;
        let server = server_of(&world, &attached).await;
        world.quiet_hub().await;
        let (node, inner) = (world.node.clone(), world.nodes.inner.clone());
        let mut ids = pill_proto::IdGen::new();
        let (thread, fresh, dropped): (ThreadId, ThreadId, ThreadId) = (ids.id(1), ids.id(1), ids.id(1));
        let (line, _line_rx) = inner.outbox.line();
        let acks = line.acks.clone();
        assert!(inner.outbox.put(&node, 1, line).installed());
        let (line, _server_rx) = inner.outbox.line();
        let server_acks = line.acks.clone();
        assert!(inner.outbox.put(&server, 1, line).installed());
        inner.note_managed(&server, ManagedMark::AgentManaged(None));
        let sends = |node: &NodeId, thread: &ThreadId, seq: u64| {
            let NodeFrame::Entry(piece) = ahead_of(thread) else { unreachable!() };
            let frame = NodeFrame::Entry(pill_proto::wire::EntryFrame { seq, block: seq, ..piece });
            let (inner, node) = (inner.clone(), node.clone());
            async move {
                assert_eq!(inner.take_frame(&node, &SentCatalogs::default(), Some(1), frame, false, false).await, None);
                inner.transcripts.flush().await;
            }
        };
        let comes = |thread: &ThreadId, seq: u64| sends(&node, thread, seq);
        let acked = || acks.take().into_iter().map(|ack| (ack.thread, ack.seq)).collect::<Vec<_>>();
        let written = |thread: &ThreadId| inner.transcripts.view(thread).map(|view| view.last_seq);

        // The hub still: what would be acknowledged for good is.
        comes(&thread, 1).await;
        assert_eq!((written(&thread), acked()), (Some(1), vec![(thread.clone(), 1)]));
        comes(&thread, 1).await;
        assert_eq!(acked(), [(thread.clone(), 1)], "sent again");
        comes(&dropped, 1).await;
        inner.transcripts.forget(&dropped);
        let _ = acked();
        comes(&dropped, 2).await;
        assert_eq!(acked(), [(dropped.clone(), 2)], "of a dropped thread");
        sends(&server, &fresh, 1).await;
        assert_eq!(server_acks.take().len(), 1, "refused of a server");

        demote(&world).await;
        for (of, seq) in [(&thread, 2), (&fresh, 1), (&thread, 1), (&thread, 50), (&dropped, 3)] {
            comes(of, seq).await;
            assert!(acked().is_empty(), "piece {seq} of {of}");
        }
        assert_eq!((written(&thread), written(&fresh)), (Some(1), None), "nothing more is written");
        sends(&server, &fresh, 2).await;
        assert!(server_acks.take().is_empty(), "refused of a server");

        assert_eq!((inner.outbox.connection(&node), inner.outbox.connection(&server)), (Some(1), Some(1)), "their lines were open all the while");
        world.end().await;
    }

    /// As above, of a piece that came while this copy was the hub still, and
    /// waited for room to be written as it was demoted.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_piece_waiting_for_room_as_this_copy_is_demoted_is_neither_written_nor_acknowledged() {
        let mut world = World::start("demoted-waiting-piece").await;
        world.quiet_hub().await;
        let (node, inner) = (world.node.clone(), world.nodes.inner.clone());
        let thread: ThreadId = pill_proto::IdGen::new().id(1);
        let (line, _line_rx) = inner.outbox.line();
        let acks = line.acks.clone();
        assert!(inner.outbox.put(&node, 1, line).installed());
        let NodeFrame::Entry(piece) = ahead_of(&thread) else { unreachable!() };
        let frame = NodeFrame::Entry(pill_proto::wire::EntryFrame { seq: 1, ..piece });

        let full = inner.transcripts.fill_room();
        let sent = SentCatalogs::default();
        let mut taking = Box::pin(inner.take_frame(&node, &sent, Some(1), frame, false, false));
        assert!(futures_util::poll!(taking.as_mut()).is_pending(), "it waits for room");
        demote(&world).await;
        drop(full);
        assert_eq!(taking.await, None);
        inner.transcripts.flush().await;
        assert!(inner.transcripts.view(&thread).is_none(), "never taken");
        assert!(acks.take().is_empty());
        assert_eq!(inner.outbox.connection(&node), Some(1), "its line was open all the while");
        world.end().await;
    }

    /// `#79111` Minor 1: how far a node's clock is ahead of the hub's is noted
    /// of a thread as its pieces come, by the hub's clock then. One that came
    /// late, one sent again and another thread's change nothing of it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn how_far_ahead_a_nodes_clock_is_is_noted_as_its_pieces_come() {
        let world = World::start("piece-ahead").await;
        let (node, inner) = (world.node.clone(), world.nodes.inner.clone());
        let mut ids = pill_proto::IdGen::new();
        let (thread, behind): (ThreadId, ThreadId) = (ids.id(1), ids.id(1));
        let (line, _line_rx) = inner.outbox.line();
        inner.outbox.put(&node, 1, line);
        let t0 = world.clock.now();
        let comes = |thread: &ThreadId, seq: u64, at: Millis| {
            let NodeFrame::Entry(piece) = ahead_of(thread) else { unreachable!() };
            let frame = NodeFrame::Entry(pill_proto::wire::EntryFrame { seq, at, block: seq, ..piece });
            let (inner, node) = (inner.clone(), node.clone());
            async move { assert_eq!(inner.take_frame(&node, &SentCatalogs::default(), Some(1), frame, false, false).await, None) }
        };
        let noted = |thread: &ThreadId| inner.transcripts.ahead(thread);
        assert_eq!(noted(&thread), 0, "nothing of it yet");
        comes(&thread, 1, t0 + 180_000).await;
        assert_eq!(noted(&thread), 180_000);
        world.clock.set(t0 + 600_000);
        comes(&thread, 2, t0 + 181_000).await;
        assert_eq!(noted(&thread), 180_000, "kept on its way, it says less");
        comes(&thread, 1, t0 + 9_000_000).await;
        assert_eq!(noted(&thread), 180_000, "sent again: it was taken already");
        comes(&thread, 3, t0 + 600_000 + 240_000).await;
        assert_eq!(noted(&thread), 240_000, "the most seen");
        comes(&behind, 1, t0).await;
        assert_eq!((noted(&behind), noted(&thread)), (0, 240_000), "each its own");
        world.end().await;
    }

    /// How far ahead its node's clock is is noted of a piece before the
    /// writer is handed it, so whoever reads it written knows: looked at as
    /// it is handed in, where once it is taken may be too late.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn how_far_ahead_a_nodes_clock_is_is_noted_before_the_writer_has_the_piece() {
        let world = World::start("noted-before").await;
        let (node, inner) = (world.node.clone(), world.nodes.inner.clone());
        let thread: ThreadId = pill_proto::IdGen::new().id(1);
        let handed = Arc::new(Mutex::new(Vec::new()));
        inner.transcripts.on_hand_in({
            let handed = handed.clone();
            Arc::new(move |piece, ahead| handed.lock().unwrap().push((piece.seq, ahead)))
        });
        let t0 = world.clock.now();
        for (seq, ahead) in [(1, 180_000), (2, 60_000), (3, 240_000)] {
            let NodeFrame::Entry(piece) = ahead_of(&thread) else { unreachable!() };
            let frame = NodeFrame::Entry(pill_proto::wire::EntryFrame { seq, at: t0 + ahead, block: seq, ..piece });
            assert_eq!(inner.take_frame(&node, &SentCatalogs::default(), None, frame, false, false).await, None);
        }
        assert_eq!(*handed.lock().unwrap(), [(1, 180_000), (2, 180_000), (3, 240_000)], "the most seen, that piece's own with it");
        world.end().await;
    }

    /// A piece waiting for room to be written is not taken yet: read on a
    /// connection replaced meanwhile, it is let go, and the newer one's,
    /// the same piece and those after it, are taken and written in order.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_piece_waiting_for_room_as_its_connection_is_replaced_is_let_go() {
        let world = World::start("late-room").await;
        let (node, inner) = (world.node.clone(), world.nodes.inner.clone());
        let thread: ThreadId = pill_proto::IdGen::new().id(1);
        let says = |seq: u64| {
            let NodeFrame::Entry(piece) = ahead_of(&thread) else { unreachable!() };
            NodeFrame::Entry(pill_proto::wire::EntryFrame { seq, ..piece })
        };
        let reads = |conn: u64, seqs: std::ops::RangeInclusive<u64>| {
            let (inner, node) = (inner.clone(), node.clone());
            let frames: Vec<NodeFrame> = seqs.map(says).collect();
            tokio::spawn(async move {
                for frame in frames {
                    assert_eq!(inner.take_frame(&node, &SentCatalogs::default(), Some(conn), frame, false, false).await, None);
                }
            })
        };
        let (older, _older_rx) = inner.outbox.line();
        inner.outbox.put(&node, 1, older);
        reads(1, 1..=1).await.unwrap();
        inner.transcripts.flush().await;

        let full = inner.transcripts.fill_room();
        let late = reads(1, 2..=2);
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(!late.is_finished(), "it waits");
        assert!(!inner.transcripts.unwritten(&thread), "and is not taken while it does");
        let (newer, _newer_rx) = inner.outbox.line();
        inner.outbox.put(&node, 2, newer);
        let again = reads(2, 2..=6);
        drop(full);
        late.await.unwrap();
        again.await.unwrap();
        inner.transcripts.flush().await;
        assert_eq!(inner.transcripts.view(&thread).unwrap().last_seq, 6);
        let tally = inner.transcripts.tally();
        assert_eq!((tally.taken, tally.repeats, tally.gaps, tally.failed_writes), (6, 0, 0, 0), "each taken once, off the newer one");
        assert_eq!(inner.outbox.connection(&node), Some(2));
        world.end().await;
    }

    /// `itm_01MAMX6MJG023PXY74RB5P0VTK`: a node's connection held up before
    /// what its hello says of the machine is kept, while the node dials
    /// again. Once it goes on, the newer one there still or gone, none of it
    /// is kept over what the newer one said: the machine's system, its
    /// Isolated VM or its computer use; nor is what it says of them later,
    /// read late.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn what_an_older_connection_says_of_its_machine_is_never_kept_over_a_newer_ones() {
        for newer_stays in [true, false] {
            let mut world = World::start(&format!("late-machine-{newer_stays}")).await;
            let (address, listening) = world.nodes.listen("127.0.0.1:0").await.unwrap();
            let (node, inner) = (world.node.clone(), world.nodes.inner.clone());
            let mut ids = pill_proto::IdGen::new();
            let (old_holder, new_holder): (ThreadId, ThreadId) = (ids.id(1), ids.id(2));
            let dial = |mark: &'static str, holder: ThreadId| {
                let node = node.clone();
                async move {
                    let (os, vm, cua) = machine_said(mark, &holder);
                    let mut said: serde_json::Value = serde_json::from_str(&hello(&node)).unwrap();
                    said["features"] = serde_json::json!(["microvm", pill_proto::cua::CUA_FEATURE]);
                    said["os"] = os.into();
                    said["microvm"] = serde_json::to_value(vm).unwrap();
                    said["computer_use"] = serde_json::to_value(cua).unwrap();
                    let (mut socket, _) = tokio_tungstenite::connect_async(format!("ws://{address}/")).await.unwrap();
                    socket.send(Message::Text(said.to_string())).await.unwrap();
                    socket
                }
            };
            let says = |row: &pill_proto::Node| {
                let vm = row.microvm.as_ref().and_then(|vm| vm.reason.clone()).unwrap_or_default();
                let cua = row.computer_use.as_ref().and_then(|cua| cua.last_error.clone()).unwrap_or_default();
                (row.os.clone(), vm, cua)
            };
            let said_by = |mark: &str| (format!("System of {mark}"), format!("said by {mark}"), format!("said by {mark}"));

            let (reached, go) = inner.outbox.pause_at(BEFORE_REPORTS);
            let (_, older) = hear_bursts(dial("the older one", old_holder.clone()).await);
            paused(&reached).await;
            assert_eq!(says(&row_of(&world, &node).await), Default::default(), "nothing of it is kept yet");
            let newer = read_off(dial("the newer one", new_holder.clone()).await);
            until_said_up(&mut world, &node).await;
            let conn = inner.outbox.connection(&node).expect("connected");
            if !newer_stays {
                newer.abort();
                until_open(&world, 0).await;
            }
            go.notify_one();
            assert_eq!(close_heard(older).await, NEWER_CONNECTION);

            // Said later on each: the older one's, read late, is passed over.
            let (_, vm, cua) = machine_said("the older one", &old_holder);
            for late in [NodeFrame::Vm(vm), NodeFrame::Cua(cua)] {
                assert_eq!(inner.take_frame(&node, &SentCatalogs::default(), Some(conn - 1), late, false, false).await, None);
            }

            // Reports are kept in the order they are said: once another
            // node's, said now, are, all of these were.
            let pair = NodePair { id: None, name: "Another".into(), public_key: crate::keys::digest("another-key") };
            let other = match world.hub.record.apply(Envelope::new("pair-another", Actor::Member { member: world.owner.clone() }, Command::NodePair(pair))).await.unwrap().output {
                Output::Created { row } => NodeId::parse(&row.id).unwrap(),
                other => panic!("{other:?}"),
            };
            let (os, vm, cua) = machine_said("another", &new_holder);
            inner.machine_reported(Some(1), pill_proto::command::NodeReported { node: other.clone(), os, sandbox: None, capacity: None, threads_dir: None, home: None });
            inner.vm_reported(&other, Some(1), vm);
            inner.cua_reported(&other, Some(1), cua);
            let until = Instant::now() + Duration::from_secs(10);
            while says(&row_of(&world, &other).await) != said_by("another") {
                assert!(Instant::now() < until, "another node's word is kept");
                tokio::time::sleep(Duration::from_millis(5)).await;
            }

            assert_eq!(says(&row_of(&world, &node).await), said_by("the newer one"), "the newer one stays: {newer_stays}");
            assert_eq!(inner.cua_threads.lock().unwrap().get(&node), Some(&vec![new_holder.clone()]), "nor whose the desktop is");

            // The newer one's own word later is kept.
            let (_, vm, cua) = machine_said("the newer one, later", &new_holder);
            for later in [NodeFrame::Vm(vm), NodeFrame::Cua(cua)] {
                assert_eq!(inner.take_frame(&node, &SentCatalogs::default(), Some(conn), later, false, false).await, None);
            }
            let until = Instant::now() + Duration::from_secs(10);
            let (_, vm, cua) = said_by("the newer one, later");
            loop {
                let (_, vm_kept, cua_kept) = says(&row_of(&world, &node).await);
                if (&vm_kept, &cua_kept) == (&vm, &cua) {
                    break;
                }
                assert!(Instant::now() < until, "what it says later is kept");
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            newer.abort();
            listening.abort();
            world.end().await;
        }
    }

    /// Where a node keeps its threads' folders is what its newest hello said:
    /// one that says nothing of its machine takes it back, in its turn even
    /// right behind the one that said it, and never when it is an older
    /// connection's, held up while the node dialed again.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_hello_that_says_nothing_takes_a_threads_folder_back_in_its_turn_alone() {
        let mut world = World::start("threads-dir-order").await;
        let (address, listening) = world.nodes.listen("127.0.0.1:0").await.unwrap();
        let (node, inner) = (world.node.clone(), world.nodes.inner.clone());
        let dial = |threads_dir: Option<&'static str>| {
            let node = node.clone();
            async move {
                let mut said: serde_json::Value = serde_json::from_str(&hello(&node)).unwrap();
                for says in ["os", "sandbox", "capacity"] {
                    said.as_object_mut().unwrap().remove(says);
                }
                said["threads_dir"] = threads_dir.into();
                let (mut socket, _) = tokio_tungstenite::connect_async(format!("ws://{address}/")).await.unwrap();
                socket.send(Message::Text(said.to_string())).await.unwrap();
                socket
            }
        };
        // Reports are kept in the order they are said: once another node's,
        // said now, is, all said before it were.
        let pair = NodePair { id: None, name: "Another".into(), public_key: crate::keys::digest("another-key") };
        let other = match world.hub.record.apply(Envelope::new("pair-another", Actor::Member { member: world.owner.clone() }, Command::NodePair(pair))).await.unwrap().output {
            Output::Created { row } => NodeId::parse(&row.id).unwrap(),
            other => panic!("{other:?}"),
        };
        let says = |node: &NodeId, os: &str, threads_dir: Option<&str>| pill_proto::command::NodeReported { node: node.clone(), os: os.into(), sandbox: None, capacity: None, threads_dir: threads_dir.map(str::to_owned), home: None };

        // Said and taken back at once, over and over: the last word holds.
        for _ in 0..20 {
            inner.machine_reported(None, says(&node, "", Some("/srv/a/threads")));
            inner.machine_reported(None, says(&node, "", None));
        }
        inner.machine_reported(None, says(&other, "one", None));
        until_os(&world, &other, "one").await;
        assert_eq!(row_of(&world, &node).await.threads_dir, None, "taken back right behind it");
        inner.machine_reported(None, says(&node, "", None));
        inner.machine_reported(None, says(&node, "", Some("/srv/b/threads")));
        inner.machine_reported(None, says(&other, "two", None));
        until_os(&world, &other, "two").await;
        assert_eq!(row_of(&world, &node).await.threads_dir.as_deref(), Some("/srv/b/threads"));

        // An older connection that says nothing, held up while a newer one
        // says where they are: nothing of it is taken back.
        let (reached, go) = inner.outbox.pause_at(BEFORE_REPORTS);
        let (_, older) = hear_bursts(dial(None).await);
        paused(&reached).await;
        let newer = read_off(dial(Some("/srv/c/threads")).await);
        until_said_up(&mut world, &node).await;
        go.notify_one();
        assert_eq!(close_heard(older).await, NEWER_CONNECTION);
        inner.machine_reported(None, says(&other, "three", None));
        until_os(&world, &other, "three").await;
        assert_eq!(row_of(&world, &node).await.threads_dir.as_deref(), Some("/srv/c/threads"), "the newer one's stays");
        newer.abort();
        listening.abort();
        world.end().await;
    }

    /// `itm_01MAMX6MJG023PXY74RB5P0VTK`: a node's connection overtaken before
    /// it is said up, by one held up before it is itself, or dropped with
    /// none in its place. None of what a node's coming back starts is started
    /// for it: its built-ins are not checked, the purges it owes, what its
    /// machine has, its settings and the harnesses it lacks are not sent on
    /// the newer connection, and a page's refresh waiting for it waits on.
    /// One that is said up starts each of them, once.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn an_overtaken_connection_starts_none_of_what_a_node_coming_back_does() {
        const STARTED: [&str; 4] = ["settings", "integration", "harness", "look_around"];
        let features = [pill_proto::integrations_exec::INTEGRATION_EXEC_FEATURE, pill_proto::integrations_exec::INTEGRATION_RETENTION_PURGE_FEATURE];
        for (name, shown, replaced) in [("overtaken-put", false, true), ("overtaken-shown", true, true), ("gone-put", false, false), ("gone-shown", true, false)] {
            let mut world = World::start(name).await;
            world.quiet_hub().await;
            let (address, listening) = world.nodes.listen("127.0.0.1:0").await.unwrap();
            let (node, inner, way) = (world.node.clone(), world.nodes.inner.clone(), world.hub.way.clone());
            let _ = inner.settings.harnesses(vec![harness_x()]);
            let own = inner.settings.for_node(&node).expect("its settings").id;
            let reconciler = Arc::new(crate::integrations::reconcile::IntegrationReconciler::new(way.clone()));
            world.nodes.set_integration_reconciler(&reconciler);
            let checked = || async { tokio::time::timeout(Duration::ZERO, reconciler.woken()).await.is_ok() };
            // Of this world's nodes alone, and never ticking: only a node
            // that comes back lets its refresh go.
            let link = Arc::new(crate::sidebar_page_actions::NodesLink { nodes: world.nodes.clone() });
            let actions = crate::sidebar_page_actions::Actions::new(world.hub.record.clone(), way.sidebar_pages.clone(), world.hub.keys.clone(), world.clock.clone(), link, Arc::new(crate::sidebar_page_actions::StaticSmoke));
            world.nodes.set_page_actions(&actions);
            actions.wait_for(&node);
            world.nodes.serve_skills(Arc::downgrade(&way), Arc::new(crate::hub_skills::SkillGrants::default()));
            let owing: ThreadId = pill_proto::IdGen::new().id(1);
            world.hub.transcripts.set(&owing, Meta::Node(node.clone()));
            assert_eq!(world.hub.transcripts.view(&owing).and_then(|view| view.node), Some(node.clone()), "the premise: its thread");
            world.hub.transcripts.owe_session_purge(std::slice::from_ref(&owing), 1);

            let (reached, go) = if shown { world.nodes.pause_after_shown() } else { world.nodes.pause_before_still_in() };
            let older = read_off(dial_saying(address, &node, "0.1.0", &features, false).await);
            paused(&reached).await;
            *inner.before_still_in.lock().unwrap() = None;
            let (mut last, held) = if replaced {
                let (reached, held) = world.nodes.pause_after_shown();
                let newer = dial_saying(address, &node, "0.2.0", &features, false).await;
                paused(&reached).await;
                (Some(newer), Some(held))
            } else {
                inner.outbox.drop_node(&node, "the hub could not write what this node sent");
                (None, None)
            };
            go.notify_one();
            until_open(&world, usize::from(replaced)).await;
            // What it would start goes on tasks of its own.
            tokio::time::sleep(Duration::from_millis(300)).await;
            if let Some(newer) = &mut last {
                let heard = frames_heard(&world, &node, newer).await;
                let early: Vec<&str> = STARTED.into_iter().filter(|kind| sent_of(&heard, kind, &own) > 0).collect();
                assert!(early.is_empty(), "{name}: sent on the newer one: {early:?}");
            }
            assert!(!checked().await, "{name}: its built-ins are not checked");
            assert_eq!(actions.pending().1, 1, "{name}: the refresh waits on");
            assert!(!said_up(&mut world, &node), "{name}");

            // Said up, it starts them all.
            let mut last = match last {
                Some(newer) => newer,
                None => dial_saying(address, &node, "0.2.0", &features, false).await,
            };
            if let Some(held) = held {
                held.notify_one();
            }
            until_said_up_since(&mut world, &node).await;
            let mut heard = Vec::new();
            let until = Instant::now() + Duration::from_secs(10);
            while !STARTED.iter().all(|kind| sent_of(&heard, kind, &own) > 0) {
                assert!(Instant::now() < until, "{name}: started only {heard:?}");
                heard.extend(frames_heard(&world, &node, &mut last).await);
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            for kind in STARTED {
                assert_eq!(sent_of(&heard, kind, &own), 1, "{name}: {kind}, once: {heard:?}");
            }
            assert!(checked().await, "{name}: its built-ins are checked");
            assert_eq!(actions.pending().1, 0, "{name}: the refresh goes");
            older.abort();
            listening.abort();
            world.end().await;
        }
    }

    /// How many of `frames` are of the kind `kind`: of settings, only those a
    /// welcome here sends, `own` their id. The hub beside this world's nodes
    /// sends settings of its own on the same lines as its record changes.
    fn sent_of(frames: &[serde_json::Value], kind: &str, own: &str) -> usize {
        frames.iter().filter(|frame| frame["frame"] == kind && (kind != "settings" || frame["id"].as_str().is_some_and(|id| id.starts_with(own)))).count()
    }

    /// Waits until the runner is told `node` is up, whatever it was told of
    /// it going away before.
    async fn until_said_up_since(world: &mut World, node: &NodeId) {
        let until = Instant::now() + Duration::from_secs(10);
        while !said_up(world, node) {
            assert!(Instant::now() < until, "never said up");
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    }

    /// `itm_01MAMX6MJG023PXY74RB5P0VTK`: a sandbox's link replaced once it is
    /// let in sends the newer one no settings of its own; that one is sent
    /// its own, once.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn an_overtaken_sandbox_link_sends_the_newer_one_no_settings() {
        let world = World::start("link-overtaken-settings").await;
        let inner = world.nodes.inner.clone();
        let _ = inner.settings.harnesses(vec![harness_x()]);
        let link: NodeId = pill_proto::IdGen::new().id(1);
        let own = inner.settings.for_node(&link).expect("its settings").id;
        let (reached, go) = world.nodes.pause_after_shown();
        let (older, older_serving, older_welcomed) = sandbox_dialling(&world, &link, "0.1.0", &[]).await;
        let older = read_off(older);
        paused(&reached).await;
        let (reached, held) = world.nodes.pause_after_shown();
        let (mut newer, serving, welcomed) = sandbox_dialling(&world, &link, "0.2.0", &[]).await;
        paused(&reached).await;
        go.notify_one();
        assert_eq!(welcome_of(older_welcomed).await, Err(SANDBOX_LINK_BROKE_BEFORE_WELCOME.to_owned()));
        over(older_serving).await;
        let heard = frames_heard(&world, &link, &mut newer).await;
        assert_eq!(sent_of(&heard, "settings", &own), 0, "{heard:?}");
        held.notify_one();
        assert_eq!(welcome_of(welcomed).await, Ok("0.2.0".to_owned()));
        let heard = frames_heard(&world, &link, &mut newer).await;
        assert_eq!(sent_of(&heard, "settings", &own), 1, "{heard:?}");
        older.abort();
        drop(newer);
        over(serving).await;
        world.end().await;
    }

    /// The hub closing every line itself, as it drains or moves away, says
    /// nothing went away: not of a node, nor of a sandbox's link, nor of a
    /// node whose redial is turned away meanwhile.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_hub_that_closes_every_line_says_none_of_them_went_away() {
        for moved in [false, true] {
            for redialling in [false, true] {
                let mut world = World::start(&format!("closing-{moved}-{redialling}")).await;
                let (address, listening) = world.nodes.listen("127.0.0.1:0").await.unwrap();
                let node = world.node.clone();
                let link: NodeId = pill_proto::IdGen::new().id(1);
                let mut lines = vec![read_off(dial_as(address, &node, "0.1.0").await)];
                until_said_up(&mut world, &node).await;
                let (sandbox, serving) = sandbox_saying(&world, &link, &GIVEN).await;
                lines.push(read_off(sandbox));
                assert_eq!(said_up_down(&mut world, &link), (1, 0));
                let pause = redialling.then(|| world.nodes.pause_before_still_in());
                if let Some((reached, _)) = &pause {
                    lines.push(read_off(dial_as(address, &node, "0.2.0").await));
                    paused(reached).await;
                    super::door_tests::revoke(&world.hub.record, &world.owner, &node).await;
                }
                assert_eq!(if moved { world.nodes.hub_moved() } else { world.nodes.drain() }, 2);
                if let Some((_, go)) = &pause {
                    go.notify_one();
                }
                over(serving).await;
                until_open(&world, 0).await;
                let mut downs = 0;
                while let Ok(msg) = world.runner.try_recv() {
                    downs += usize::from(matches!(msg, Msg::NodeDown { .. }));
                }
                assert_eq!(downs, 0, "moved {moved}, redialling {redialling}");
                assert!(world.nodes.online().contains(&node), "shown as it was");
                lines.iter().for_each(tokio::task::JoinHandle::abort);
                listening.abort();
                world.end().await;
            }
        }
    }

    /// A hello that says it reads for agents and lists files the new way.
    fn hello_reading(node: &NodeId) -> String {
        let mut said: serde_json::Value = serde_json::from_str(&hello(node)).unwrap();
        said["features"] = serde_json::json!([pill_proto::wire::FILES_AGENT_READS_FEATURE, pill_proto::wire::FILES_V2_FEATURE, pill_proto::wire::HUB_SKILLS_FEATURE]);
        said.to_string()
    }

    /// The moment a node's line is routable (`Outbox::connected`), before
    /// it is even checked against the record, what its hello said it can do
    /// is already noted: an agent's read of it gated on a feature is never
    /// refused as if it ran an older pill.dev. Paused there, every time.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_line_is_routable_only_once_its_features_are_noted() {
        let world = World::start("noted-before-routable").await;
        let grants = Arc::new(crate::hub_skills::SkillGrants::default());
        world.nodes.serve_skills(std::sync::Weak::new(), grants.clone());
        let (address, listening) = world.nodes.listen("127.0.0.1:0").await.unwrap();
        let (node, outbox) = (world.node.clone(), world.nodes.outbox().clone());
        let files = world.nodes.inner.files.clone();
        assert!(!files.takes_agent_reads(&node), "nothing said before it dials");
        let (reached, go) = world.nodes.pause_before_still_in();
        let (mut socket, _) = tokio_tungstenite::connect_async(format!("ws://{address}/")).await.unwrap();
        socket.send(Message::Text(hello_reading(&node))).await.unwrap();
        tokio::time::timeout(Duration::from_secs(10), reached.notified()).await.expect("its line is put");
        assert!(outbox.connected(&node), "its line is routable");
        assert!(files.takes_agent_reads(&node), "its agent reads are noted with its line");
        assert!(files.takes_hub_skills(&node) && grants.speaks(&node), "its word on the hub's skills too");
        go.notify_one();
        let (_, reading) = hear_bursts(socket);
        world.online_becomes(&node, true, Duration::from_secs(5)).await;
        assert!(files.takes_agent_reads(&node), "still noted once let in");
        reading.abort();
        listening.abort();
        world.end().await;
    }

    /// A welcome turned away after its features were noted with its line
    /// (revoked as it was put) leaves none of them kept.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_welcome_turned_away_leaves_no_features_noted() {
        let world = World::start("noted-turned-away").await;
        let grants = Arc::new(crate::hub_skills::SkillGrants::default());
        world.nodes.serve_skills(std::sync::Weak::new(), grants.clone());
        let (address, listening) = world.nodes.listen("127.0.0.1:0").await.unwrap();
        let (node, outbox) = (world.node.clone(), world.nodes.outbox().clone());
        let files = world.nodes.inner.files.clone();
        let (reached, go) = world.nodes.pause_before_still_in();
        let (mut socket, _) = tokio_tungstenite::connect_async(format!("ws://{address}/")).await.unwrap();
        socket.send(Message::Text(hello_reading(&node))).await.unwrap();
        tokio::time::timeout(Duration::from_secs(10), reached.notified()).await.expect("its line is put");
        assert!(files.holds(&node), "noted with its line");
        super::door_tests::revoke(&world.hub.record, &world.owner, &node).await;
        go.notify_one();
        let (_, reading) = hear_bursts(socket);
        let closed = tokio::time::timeout(Duration::from_secs(10), reading).await.expect("its line ends").unwrap();
        assert!(closed.is_some_and(|why| !why.is_empty()), "told why");
        let until = Instant::now() + Duration::from_secs(5);
        while outbox.holds_line(&node) {
            assert!(Instant::now() < until, "its line is let go");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        // Its line is taken and its features let go of in one step under
        // `noting` ([`Inner::let_go_turned_away`]): once that lock is had,
        // the step is over, never read halfway through.
        drop(world.nodes.inner.noting.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
        assert!(!files.holds(&node), "nothing its hello said is kept");
        assert!(!files.takes_agent_reads(&node) && !grants.speaks(&node), "its gates are gone with it");
        listening.abort();
        world.end().await;
    }

    /// A turned-away welcome lets go of what it noted only while no newer
    /// connection of the node's holds its line: one that took its place
    /// noted its own with that line, and keeps it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_turned_away_welcome_never_lets_go_of_a_newer_connections_features() {
        let world = World::start("noted-overlap").await;
        let grants = Arc::new(crate::hub_skills::SkillGrants::default());
        world.nodes.serve_skills(std::sync::Weak::new(), grants.clone());
        let inner = &world.nodes.inner;
        let node: NodeId = pill_proto::IdGen::new().id(1);
        let said: Vec<String> = [pill_proto::wire::FILES_AGENT_READS_FEATURE, pill_proto::wire::HUB_SKILLS_FEATURE, pill_proto::spotlight::NODE_SPOTLIGHT_EXCLUSIONS_FEATURE].iter().map(|f| (*f).to_owned()).collect();
        let (older, _older_rx) = inner.outbox.line();
        let (newer, _newer_rx) = inner.outbox.line();
        assert_eq!(inner.note_and_put(&node, 1, older, Some(Noted { os: None, features: &said, sandbox: false, row: None })), Put::Put, "the first replaces none");
        assert_eq!(inner.note_and_put(&node, 2, newer, Some(Noted { os: None, features: &said, sandbox: false, row: None })), Put::Replaced, "the newer takes its place");
        // The older one is turned away: its line is no longer the node's,
        // and what the newer one noted stays.
        assert!(!inner.let_go_turned_away(&node, 1, true), "its line was no longer the node's");
        assert!(inner.files.takes_agent_reads(&node) && grants.speaks(&node) && inner.settings.speaks_spotlight(&node), "the newer connection's features stay");
        assert!(inner.outbox.connected(&node));
        // The newer one is turned away too: nothing is left.
        assert!(inner.let_go_turned_away(&node, 2, true), "its line was the node's");
        assert!(!inner.files.holds(&node) && !grants.speaks(&node) && !inner.settings.speaks_spotlight(&node), "nothing of either hello is kept");
        // A line dropped from outside (a revoke's cut) before the turn-away
        // is let go of all the same.
        let (cut, _cut_rx) = inner.outbox.line();
        inner.note_and_put(&node, 3, cut, Some(Noted { os: None, features: &said, sandbox: false, row: None }));
        inner.outbox.drop_node(&node, "revoked");
        assert!(!inner.let_go_turned_away(&node, 3, true), "its line was cut already");
        assert!(!inner.files.holds(&node), "what it noted goes with it");
        world.end().await;
    }

    /// A project of the world's and a thread of its.
    async fn project_with_thread(world: &World, name: &str) -> (pill_proto::ProjectId, Actor) {
        let made = |id: String, command: Command| async move {
            match world.hub.record.apply(Envelope::new(id, Actor::Member { member: world.owner.clone() }, command)).await.unwrap().output {
                Output::Created { row } => row.id,
                other => panic!("{other:?}"),
            }
        };
        let create = serde_json::from_value(serde_json::json!({ "name": name })).unwrap();
        let project: pill_proto::ProjectId = made(format!("project-{name}"), Command::ProjectCreate(create)).await.parse().unwrap();
        let create = serde_json::from_value(serde_json::json!({ "title": name, "project": project })).unwrap();
        let thread: ThreadId = made(format!("thread-{name}"), Command::ThreadCreate(create)).await.parse().unwrap();
        (project, Actor::Thread { thread })
    }

    /// An Agent-Managed server of `thread`'s project, in the record as one
    /// that joined with its attach's token under [`SERVER_KEY`], never yet
    /// welcomed since the hub started. Its name is [`SERVER`].
    async fn server_of(world: &World, thread: &Actor) -> NodeId {
        const CLOUD: &str = "hetzner-cloud";
        let Actor::Thread { thread } = thread else { panic!("not a thread") };
        let record = &world.hub.record;
        let digest = crate::keys::digest("a join token of its own");
        for (name, args) in [
            ("integration.connect", serde_json::json!({ "integration_id": CLOUD, "tier": "open_source_cli" })),
            ("integration.profile_add", serde_json::json!({ "integration_id": CLOUD, "name": "Work", "account_label": "ops", "capability_tier": "admin" })),
            (
                "agent_node.attach",
                serde_json::json!({
                    "integration_id": CLOUD, "profile": "work", "label": SERVER, "purpose": "Serve the staging site",
                    "transport": "outbound_join", "thread": thread, "integration_name": "Hetzner Cloud", "digest": digest,
                }),
            ),
        ] {
            let command: Command = serde_json::from_value(serde_json::json!({ "name": name, "args": args })).unwrap();
            record.apply(Envelope::new(name, Actor::Member { member: world.owner.clone() }, command)).await.unwrap();
        }
        let joined = pill_proto::command::NodeJoined { digest, id: None, name: "ubuntu-4gb".into(), os: "Ubuntu 24.04".into(), public_key: crate::keys::digest(SERVER_KEY) };
        let node = match record.hub("joined", Command::HubNodeJoined(joined)).await.unwrap().output {
            Output::Created { row } => NodeId::parse(&row.id).unwrap(),
            other => panic!("{other:?}"),
        };
        crate::mirror(record, &world.hub.keys).await.unwrap();
        node
    }

    const SERVER: &str = "Staging web";
    const SERVER_KEY: &str = "the staging server's own key, long enough";

    /// As [`hello_reading`], from the server of [`server_of`].
    fn hello_of_server(node: &NodeId) -> String {
        let mut said: serde_json::Value = serde_json::from_str(&hello_reading(node)).unwrap();
        said["key"] = SERVER_KEY.into();
        said.to_string()
    }

    /// As [`hello_of_server`], saying besides that it runs in a cloud sandbox.
    fn hello_in_a_sandbox(node: &NodeId) -> String {
        let mut said: serde_json::Value = serde_json::from_str(&hello_of_server(node)).unwrap();
        said["sandbox"] = "boat.dev".into();
        said.to_string()
    }

    /// `itm_01MAFKZYRAHEQ1ADKH4MDP0240`: an Agent-Managed server's first
    /// welcome since the hub started, paused the moment its line is
    /// routable: it is known for one already. Never among the machines, nor
    /// found by its name or as the one connected; by its id refused to
    /// another project's thread by every read, no frame sent to it; its own
    /// project's thread reads on it. The same once it is let in, whatever
    /// its hello says it runs in.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_server_is_kept_to_its_project_from_the_moment_its_line_is_routable() {
        for (name, said) in [("server-mid-welcome", hello_of_server as fn(&NodeId) -> String), ("server-mid-welcome-sandbox", hello_in_a_sandbox)] {
            let world = World::start(name).await;
            let (shop, ours) = project_with_thread(&world, "Shop").await;
            let (_, other) = project_with_thread(&world, "Other").await;
            let amn = server_of(&world, &ours).await;
            let (address, listening) = world.nodes.listen("127.0.0.1:0").await.unwrap();
            let (inner, record, way) = (world.nodes.inner.clone(), world.hub.record.clone(), world.hub.way.clone());
            let (files, outbox) = (inner.files.clone(), world.nodes.outbox().clone());
            assert!(!files.holds(&amn) && inner.managed.lock().unwrap().is_empty(), "nothing noted before it dials");

            let (reached, go) = world.nodes.pause_before_still_in();
            let (mut socket, _) = tokio_tungstenite::connect_async(format!("ws://{address}/")).await.unwrap();
            socket.send(Message::Text(said(&amn))).await.unwrap();
            tokio::time::timeout(Duration::from_secs(10), reached.notified()).await.expect("its line is put");
            assert!(outbox.connected(&amn), "its line is routable");

            let kept_apart = || async {
                assert!(!files.connected_nodes().contains(&amn), "never among the machines");
                assert!(files.node_named(Some(SERVER), None).is_err(), "never by its name");
                assert!(files.node_named(None, None).is_err(), "never as the one connected");
                for (read, args) in [
                    ("files.list_on_node", serde_json::json!({ "node": amn, "path": "/srv" })),
                    ("files.read_from_node", serde_json::json!({ "node": amn, "path": "/srv/a.txt" })),
                    ("files.volumes", serde_json::json!({ "node": amn })),
                    ("files.grep", serde_json::json!({ "node": amn, "path": "/srv", "query": "key" })),
                ] {
                    let refused = tokio::time::timeout(Duration::from_secs(5), files.agent_read(&record, Some(&way), &other, read, args)).await.expect("refused at once");
                    assert_eq!(refused, Err("no machine is paired as that".to_owned()), "{read}");
                }
                assert_eq!(files.noted_managed(&amn), Some(Some(Some(shop.clone()))));
                assert_eq!(inner.managed.lock().unwrap().get(&amn), Some(&Some(shop.clone())));
            };
            kept_apart().await;
            // All it was sent while paused: its welcome, and no order.
            let welcome = tokio::time::timeout(Duration::from_secs(5), socket.next()).await.expect("welcomed").unwrap().unwrap();
            assert!(matches!(serde_json::from_str(welcome.to_text().unwrap()), Ok(HubFrame::Welcome(_))), "{welcome:?}");
            // Only its own settings may come besides: `Runner::send_tools`
            // hears of the new node in its own time, and pushes them if its
            // line is routable by then.
            let deadline = Instant::now() + Duration::from_millis(200);
            while let Some(left) = deadline.checked_duration_since(Instant::now()) {
                match tokio::time::timeout(left, socket.next()).await {
                    Err(_) => break,
                    Ok(Some(Ok(Message::Text(text)))) if matches!(serde_json::from_str(&text), Ok(HubFrame::Settings(_))) => {}
                    Ok(other) => panic!("nothing another project's thread asked was sent to it: {other:?}"),
                }
            }

            go.notify_one();
            world.online_becomes(&amn, true, Duration::from_secs(5)).await;
            kept_apart().await;
            // Its own project's thread reads on it: its order arrives.
            let asked = {
                let (files, record, way, amn) = (files.clone(), record.clone(), way.clone(), amn.clone());
                tokio::spawn(async move { files.agent_read(&record, Some(&way), &ours, "files.read_from_node", serde_json::json!({ "node": amn, "path": "/srv/ours.txt" })).await })
            };
            let arrived = async {
                while let Some(Ok(message)) = socket.next().await {
                    if let Message::Text(text) = message {
                        assert!(!text.contains("/srv/a.txt"), "never another project's order: {text}");
                        if let Ok(HubFrame::ReadFile(read)) = serde_json::from_str::<HubFrame>(&text) {
                            return read.path;
                        }
                    }
                }
                panic!("its line ended")
            };
            assert_eq!(tokio::time::timeout(Duration::from_secs(5), arrived).await.expect("the order arrives"), "/srv/ours.txt");
            asked.abort();
            listening.abort();
            world.end().await;
        }
    }

    /// A paired machine's first welcome, paused as its line is put: known
    /// for a machine already, never passed over while it is let in.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_machine_is_known_for_one_from_the_moment_its_line_is_routable() {
        let world = World::start("machine-mid-welcome").await;
        let (address, listening) = world.nodes.listen("127.0.0.1:0").await.unwrap();
        let (node, files) = (world.node.clone(), world.nodes.inner.files.clone());
        let (reached, go) = world.nodes.pause_before_still_in();
        let (mut socket, _) = tokio_tungstenite::connect_async(format!("ws://{address}/")).await.unwrap();
        socket.send(Message::Text(hello_reading(&node))).await.unwrap();
        tokio::time::timeout(Duration::from_secs(10), reached.notified()).await.expect("its line is put");
        assert_eq!(files.connected_nodes(), vec![node.clone()]);
        assert_eq!(files.node_named(Some("Studio"), None), Ok(node.clone()));
        assert_eq!(files.node_named(None, None), Ok(node.clone()));
        go.notify_one();
        world.online_becomes(&node, true, Duration::from_secs(5)).await;
        assert_eq!(files.noted_managed(&node), Some(None));
        drop(socket);
        listening.abort();
        world.end().await;
    }

    /// Dials as `node` and is revoked as its line is put: its line is let
    /// go of, and all of the turn-away's step with it, when this returns.
    async fn dials_and_is_revoked(world: &World, address: std::net::SocketAddr, node: &NodeId) {
        let outbox = world.nodes.outbox().clone();
        let (reached, go) = world.nodes.pause_before_still_in();
        let (mut socket, _) = tokio_tungstenite::connect_async(format!("ws://{address}/")).await.unwrap();
        socket.send(Message::Text(hello_of_server(node))).await.unwrap();
        tokio::time::timeout(Duration::from_secs(10), reached.notified()).await.expect("its line is put");
        assert!(world.nodes.inner.files.noted_managed(node).is_some_and(|mark| mark.is_some()), "noted a server with its line");
        super::door_tests::revoke(&world.hub.record, &world.owner, node).await;
        go.notify_one();
        let (_, reading) = hear_bursts(socket);
        let closed = tokio::time::timeout(Duration::from_secs(10), reading).await.expect("its line ends").unwrap();
        assert!(closed.is_some_and(|why| !why.is_empty()), "told why");
        let until = Instant::now() + Duration::from_secs(5);
        while outbox.holds_line(node) {
            assert!(Instant::now() < until, "its line is let go");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        drop(world.nodes.inner.noting.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
    }

    /// A server's first welcome turned away leaves nothing of whose it is;
    /// one let in before keeps its mark through a redial turned away.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_server_turned_away_goes_back_to_the_mark_it_had() {
        for welcomed_before in [false, true] {
            let world = World::start(if welcomed_before { "server-redial-turned-away" } else { "server-turned-away" }).await;
            let (shop, ours) = project_with_thread(&world, "Shop").await;
            let amn = server_of(&world, &ours).await;
            let (address, listening) = world.nodes.listen("127.0.0.1:0").await.unwrap();
            let inner = world.nodes.inner.clone();
            let mut first = None;
            if welcomed_before {
                let (mut socket, _) = tokio_tungstenite::connect_async(format!("ws://{address}/")).await.unwrap();
                socket.send(Message::Text(hello_of_server(&amn))).await.unwrap();
                world.online_becomes(&amn, true, Duration::from_secs(5)).await;
                first = Some(hear_bursts(socket));
            }
            dials_and_is_revoked(&world, address, &amn).await;
            let held = inner.managed.lock().unwrap().get(&amn).cloned();
            if welcomed_before {
                assert_eq!(inner.files.noted_managed(&amn), Some(Some(Some(shop.clone()))), "still a server of its project's");
                assert_eq!(held, Some(Some(shop)));
            } else {
                assert!(!inner.files.holds(&amn), "nothing is kept of it");
                assert_eq!(held, None);
            }
            drop(first);
            listening.abort();
            world.end().await;
        }
    }

    /// Connections of one server overlapping: an older one turned away
    /// never touches what a newer one noted; what a turned-away one puts
    /// back is the last let in, never what another turned away noted.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_overlapping_turn_away_never_touches_a_newer_lines_mark() {
        let world = World::start("server-overlap").await;
        let (shop, ours) = project_with_thread(&world, "Shop").await;
        let amn = server_of(&world, &ours).await;
        let id = amn.clone();
        let server = world.hub.record.read_fast(move |store| store.find::<pill_proto::Node>(id.as_str())).await.unwrap();
        assert!(server.as_ref().is_some_and(|row| row.agent_managed.is_some()));
        let inner = &world.nodes.inner;
        let said: Vec<String> = vec![pill_proto::wire::FILES_AGENT_READS_FEATURE.to_owned()];
        let mut open = Vec::new();
        let mut put = |conn: u64, row: Result<Option<pill_proto::Node>, String>| {
            let (line, rx) = inner.outbox.line();
            open.push(rx);
            inner.note_and_put(&amn, conn, line, Some(Noted { os: None, features: &said, sandbox: false, row: Some(row) }))
        };
        let marked = || (inner.files.noted_managed(&amn), inner.managed.lock().unwrap().get(&amn).cloned());
        let of_shop = (Some(Some(Some(shop.clone()))), Some(Some(shop.clone())));

        // Cold: both turned away, the older first: nothing is left.
        put(1, Ok(server.clone()));
        put(2, Ok(server.clone()));
        assert!(!inner.let_go_turned_away(&amn, 1, true));
        assert_eq!(marked(), of_shop, "the newer line keeps its mark");
        inner.let_in(&amn, 1);
        assert!(inner.managed_let_in.lock().unwrap().is_empty(), "one replaced is not the one let in");
        assert!(inner.let_go_turned_away(&amn, 2, true));
        assert_eq!(marked(), (None, None), "none was let in: nothing is left");
        assert!(!inner.files.holds(&amn));

        // A row not read, with none known: a server of no project, no less.
        put(3, Err("busy".into()));
        assert_eq!(marked(), (Some(Some(None)), Some(None)));
        put(4, Ok(server.clone()));
        inner.let_in(&amn, 4);
        assert!(!inner.let_go_turned_away(&amn, 3, true));
        assert_eq!(marked(), of_shop, "the older's end leaves the live line's mark");

        // Let in once, its mark outlives every redial turned away.
        for (conn, row) in [(5, Ok(server.clone())), (6, Err("busy".into())), (7, Ok(None))] {
            put(conn, row);
            assert_eq!(marked(), of_shop);
            assert!(inner.let_go_turned_away(&amn, conn, true));
            assert_eq!(marked(), of_shop, "still a server of its project's");
        }

        // What it puts back is what was let in, never what the one turned
        // away noted, where the two differ.
        let machine = server.map(|row| pill_proto::Node { agent_managed: None, ..row });
        let a_machine = (Some(None), None);
        put(8, Ok(machine.clone()));
        assert_eq!(marked(), a_machine);
        assert!(inner.let_go_turned_away(&amn, 8, true));
        assert_eq!(marked(), of_shop, "let in as a server: one again");
        put(9, Ok(machine));
        inner.let_in(&amn, 9);
        put(10, Err("busy".into()));
        assert_eq!(marked(), a_machine, "not read: the machine it is known to be");
        put(11, Ok(None));
        assert_eq!(marked(), (Some(Some(None)), Some(None)), "no row: kept apart meanwhile");
        assert!(!inner.let_go_turned_away(&amn, 10, true));
        assert_eq!(marked(), (Some(Some(None)), Some(None)), "the older's end leaves the live line's mark");
        assert!(inner.let_go_turned_away(&amn, 11, true));
        assert_eq!(marked(), a_machine, "let in as a machine: one again");
        world.end().await;
    }

    /// The moment a sandbox link's line is routable (`Outbox::connected`),
    /// before its link-up's awaits, what its hello said is already noted:
    /// its files' gates, its word on the hub's skills, and what it says
    /// ([`Nodes::says`], its sandbox's features), under this connection.
    /// Paused there, every time.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_links_line_is_routable_only_once_its_features_are_noted() {
        let world = World::start("link-noted-before-routable").await;
        let grants = Arc::new(crate::hub_skills::SkillGrants::default());
        world.nodes.serve_skills(std::sync::Weak::new(), grants.clone());
        let inner = world.nodes.inner.clone();
        let (outbox, files) = (world.nodes.outbox().clone(), inner.files.clone());
        let link: NodeId = pill_proto::IdGen::new().id(1);
        let thread = ThreadId::parse("thr_01M7RXAANZ2SN60W5G9YW12PZC").unwrap();
        assert!(!files.takes_agent_reads(&link), "nothing said before it dials");
        let (reached, go) = world.nodes.pause_after_link_put();
        let (hub_end, sandbox_end) = tokio::io::duplex(1 << 16);
        let (hub_end, progress) = Tracked::new(hub_end);
        let socket: Socket = tokio_tungstenite::WebSocketStream::from_raw_socket(Box::new(hub_end) as Box<dyn Line>, Role::Client, None).await;
        let mut sandbox = tokio_tungstenite::WebSocketStream::from_raw_socket(sandbox_end, Role::Server, None).await;
        let (welcomed_tx, welcomed_rx) = tokio::sync::oneshot::channel();
        let serving = {
            let (nodes, link) = (world.nodes.clone(), link.clone());
            tokio::spawn(async move { nodes.serve_sandbox(link, thread, socket, progress, None, welcomed_tx, false, false, crate::config::VERSION).await })
        };
        sandbox.send(Message::Text(hello_reading(&link))).await.unwrap();
        // What the hub writes is read off as it comes, never left to fill the line.
        let reading = tokio::spawn(async move { while let Some(Ok(_)) = sandbox.next().await {} });
        tokio::time::timeout(Duration::from_secs(10), reached.notified()).await.expect("its line is put");
        assert!(outbox.connected(&link), "its line is routable");
        let conn = outbox.connection(&link).expect("its line is put");
        assert!(files.takes_agent_reads(&link), "its agent reads are noted with its line");
        assert_eq!(files.noted_managed(&link), Some(None), "no Agent-Managed server, known with its line");
        // A sandbox reads no skill folders of its own for the hub
        // ([`crate::files::Files::takes_hub_skills`]): its word on the
        // hub's skills is the grants' alone.
        assert!(grants.speaks(&link), "its word on the hub's skills too");
        assert!(!files.takes_hub_skills(&link), "never a machine's skill folders");
        let said = inner.link_features.lock().unwrap().get(&link).cloned();
        assert!(said.is_some_and(|(at, said)| at == conn && said.iter().any(|f| f == pill_proto::wire::FILES_AGENT_READS_FEATURE)), "what it says is read under this connection");
        assert!(world.nodes.says(&link, pill_proto::wire::FILES_AGENT_READS_FEATURE));
        assert!(inner.sandbox_features.lock().unwrap().get(&link).is_some_and(|(at, _)| *at == conn), "its sandbox's features, under this connection");
        go.notify_one();
        let said = tokio::time::timeout(Duration::from_secs(10), welcomed_rx).await.expect("welcomed in time").unwrap();
        assert_eq!(said, Ok(crate::config::VERSION.to_owned()));
        assert!(files.takes_agent_reads(&link), "still noted once welcomed");
        reading.abort();
        serving.abort();
        world.end().await;
    }

    /// A sandbox link's end never lets go of what a newer connection of it
    /// noted with its line, however close the two come
    /// ([`Inner::link_went_away`] under [`Inner::noting`]).
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_links_end_never_lets_go_of_a_newer_lines_features() {
        let world = World::start("noted-link-end").await;
        let inner = &world.nodes.inner;
        let link: NodeId = pill_proto::IdGen::new().id(1);
        let said: Vec<String> = vec![pill_proto::wire::FILES_AGENT_READS_FEATURE.to_owned()];
        let (older, _older_rx) = inner.outbox.line();
        inner.note_and_put(&link, 1, older, Some(Noted { os: None, features: &said, sandbox: true, row: None }));
        let (newer, _newer_rx) = inner.outbox.line();
        inner.note_and_put(&link, 2, newer, Some(Noted { os: None, features: &said, sandbox: true, row: None }));
        // The older connection ends after the newer one put its line.
        assert!(!inner.outbox.take(&link, 1));
        inner.link_went_away(&link);
        assert!(inner.files.takes_agent_reads(&link), "the newer line keeps what it noted");
        assert!(inner.outbox.take(&link, 2));
        inner.link_went_away(&link);
        assert!(!inner.files.holds(&link), "away for good: nothing kept");
        world.end().await;
    }

    /// A connection's own lanes, beside it, whose tasks never take a frame:
    /// a stores lane wedged on a slow write (one frame in, `stores` deep),
    /// and a jobs lane `jobs` deep. The receivers, to look at what was
    /// handed, and kept so the lanes stay open.
    type Untaken = mpsc::Receiver<(NodeFrame, Taking)>;
    async fn wedged_lanes(stores: usize, jobs: usize) -> (Lanes, Untaken, Untaken) {
        let (stores, stores_rx) = lane::<NodeFrame>(stores, None);
        let (jobs, jobs_rx) = lane::<NodeFrame>(jobs, None);
        let lanes = Lanes { stores, jobs, tasks: Vec::new(), of_link: false, helper_in_vm: false };
        lanes.stores.send(usage(1), 0).await.expect("its receiver is kept");
        (lanes, stores_rx, jobs_rx)
    }

    fn usage(upto: u64) -> NodeFrame {
        NodeFrame::Usage(pill_proto::wire::UsageFrame { upto, ..Default::default() })
    }

    fn job_out(job: &pill_proto::JobId, out: JobOutKind) -> NodeFrame {
        NodeFrame::JobOut(JobOut { job: job.clone(), out })
    }

    fn read_ahead(frames: &[NodeFrame]) -> Ahead {
        let mut ahead = Ahead::default();
        for frame in frames {
            ahead.push(AheadFrame { text: serde_json::to_string(frame).unwrap(), state_noted: false });
        }
        ahead
    }

    /// What a lane was handed and has not given its task, in order.
    fn handed(rx: &mut Untaken) -> Vec<NodeFrame> {
        std::iter::from_fn(|| rx.try_recv().ok().map(|(frame, _)| frame)).collect()
    }

    /// A connection that ended (not while the hub drains) with frames read
    /// ahead and never taken: its job frames among them go to its jobs
    /// lane, in their order, at once, while its stores lane is wedged on a
    /// slow write; nothing else is taken, nor waited on; nothing is left.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn job_frames_read_ahead_go_to_the_jobs_lane_in_order_never_behind_a_wedged_stores_lane() {
        let world = World::start("ahead-to-jobs").await;
        let inner = world.nodes.inner.clone();
        let (lanes, mut stores_rx, mut jobs_rx) = wedged_lanes(1, JOBS_WAITING).await;
        let job: pill_proto::JobId = pill_proto::IdGen::new().id(7);
        let printed = JobOutKind::Printed { stream: pill_proto::wire::JobStream::Stdout, text: "ok\n".into() };
        let ended = JobOutKind::Ended { exit_code: Some(0), stopped: false };
        let mut ahead = read_ahead(&[
            usage(2),
            job_out(&job, JobOutKind::Started),
            usage(3),
            job_out(&job, printed.clone()),
            job_out(&job, ended.clone()),
        ]);
        ahead.push(AheadFrame { text: "not a frame".into(), state_noted: false });

        let count = tokio::time::timeout(Duration::from_millis(500), inner.hand_jobs_ahead(&world.node, &lanes, &mut ahead, Some(AHEAD_TO_JOBS)))
            .await
            .expect("never waits on the stores lane, nor for room the jobs lane has");
        assert_eq!(count, 3);
        assert_eq!(handed(&mut jobs_rx), vec![job_out(&job, JobOutKind::Started), job_out(&job, printed), job_out(&job, ended)], "in the order they came");
        assert_eq!(handed(&mut stores_rx), vec![usage(1)], "the stores lane's frames read ahead are left");
        assert!(ahead.frames.is_empty() && ahead.bytes == 0, "nothing is left read ahead");

        drop(lanes);
        world.end().await;
    }

    /// The jobs lane full (wedged on the record), a job frame read ahead
    /// waits for room in it only within its time: the connection's end is
    /// never held up past it, and what is left is let go.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn job_frames_read_ahead_wait_for_a_full_jobs_lane_only_within_their_time() {
        let world = World::start("ahead-to-full-jobs").await;
        let inner = world.nodes.inner.clone();
        let (lanes, _stores_rx, mut jobs_rx) = wedged_lanes(1, 1).await;
        let job: pill_proto::JobId = pill_proto::IdGen::new().id(7);
        let ended = JobOutKind::Ended { exit_code: Some(0), stopped: false };
        let mut ahead = read_ahead(&[job_out(&job, JobOutKind::Started), job_out(&job, ended)]);

        let within = Duration::from_millis(300);
        let began = Instant::now();
        let count = tokio::time::timeout(within * 5, inner.hand_jobs_ahead(&world.node, &lanes, &mut ahead, Some(within))).await.expect("bounded by its time");
        assert!(began.elapsed() >= within, "waited for room within its time: {:?}", began.elapsed());
        assert_eq!(count, 1, "the first fit; the second found no room in time");
        assert_eq!(handed(&mut jobs_rx), vec![job_out(&job, JobOutKind::Started)]);
        assert!(ahead.frames.is_empty() && ahead.bytes == 0, "what is left is let go");

        drop(lanes);
        world.end().await;
    }

    /// A draining hub reading the rest of a node's frames never waits on
    /// its stores lane, wedged on a slow write, past its time to drain
    /// ([`DRAIN_READ`]): the frame that found no room is let go with the
    /// rest, and the drain goes on.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn reading_the_rest_never_waits_on_a_wedged_stores_lane_past_its_time() {
        let world = World::start("rest-past-stores").await;
        let inner = world.nodes.inner.clone();
        let (lanes, mut stores_rx, mut jobs_rx) = wedged_lanes(1, JOBS_WAITING).await;
        let job: pill_proto::JobId = pill_proto::IdGen::new().id(7);
        // Read ahead: usage that finds the stores lane full, and a job's end
        // behind it. The line itself says nothing more.
        let mut ahead = read_ahead(&[usage(2), job_out(&job, JobOutKind::Ended { exit_code: Some(0), stopped: false })]);
        let mut source = futures_util::stream::pending::<Result<Message, tokio_tungstenite::tungstenite::Error>>();
        let sent: SentCatalogs = Default::default();

        let began = Instant::now();
        tokio::time::timeout(DRAIN_READ * 3, inner.read_rest(&world.node, &sent, Some(1), &lanes, &mut source, &mut ahead))
            .await
            .expect("the drain's time bounds waiting for room in a lane");
        let took = began.elapsed();
        assert!(took >= DRAIN_READ - Duration::from_millis(50), "waited for room until its time ran out: {took:?}");
        assert!(took < DRAIN_READ + Duration::from_secs(1), "and no longer: {took:?}");
        assert_eq!(handed(&mut stores_rx), vec![usage(1)], "the usage that found no room was let go");
        assert!(handed(&mut jobs_rx).is_empty(), "nothing after it is taken past the drain's time");

        drop(lanes);
        world.end().await;
    }

    /// A draining hub's time to read the rest ran out on a frame for its
    /// wedged stores lane ([`Late`]), with a job's end read ahead behind
    /// it: that end is still handed to the open jobs lane, never waiting
    /// for room in it, so the drain takes no longer for it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_job_frame_left_by_the_rest_is_rescued_into_the_jobs_lane_without_waiting() {
        let world = World::start("rest-left-to-jobs").await;
        let inner = world.nodes.inner.clone();
        let (lanes, mut stores_rx, mut jobs_rx) = wedged_lanes(1, JOBS_WAITING).await;
        let job: pill_proto::JobId = pill_proto::IdGen::new().id(7);
        let ended = job_out(&job, JobOutKind::Ended { exit_code: Some(0), stopped: false });
        let mut ahead = read_ahead(&[usage(2), ended.clone()]);
        let mut source = futures_util::stream::pending::<Result<Message, tokio_tungstenite::tungstenite::Error>>();
        let sent: SentCatalogs = Default::default();

        tokio::time::timeout(DRAIN_READ * 3, inner.read_rest(&world.node, &sent, Some(1), &lanes, &mut source, &mut ahead)).await.expect("bounded by the drain's time");
        assert_eq!(ahead.frames.len(), 1, "the job's end is left read ahead, behind the usage let go");
        let count = tokio::time::timeout(Duration::from_millis(500), inner.hand_jobs_ahead(&world.node, &lanes, &mut ahead, None)).await.expect("never waits");
        assert_eq!(count, 1);
        assert_eq!(handed(&mut jobs_rx), vec![ended], "rescued into the open jobs lane");
        assert_eq!(handed(&mut stores_rx), vec![usage(1)]);
        assert!(ahead.frames.is_empty() && ahead.bytes == 0, "nothing is left read ahead");

        drop(lanes);
        world.end().await;
    }

    /// The same with the jobs lane full: never waiting, the job frames read
    /// ahead are let go at once.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn job_frames_read_ahead_never_wait_for_a_full_jobs_lane_while_draining() {
        let world = World::start("rest-full-jobs").await;
        let inner = world.nodes.inner.clone();
        let (lanes, _stores_rx, mut jobs_rx) = wedged_lanes(1, 1).await;
        let job: pill_proto::JobId = pill_proto::IdGen::new().id(7);
        let printed = job_out(&job, JobOutKind::Printed { stream: pill_proto::wire::JobStream::Stdout, text: "ok\n".into() });
        lanes.jobs.send(printed.clone(), 0).await.expect("its receiver is kept");
        let mut ahead = read_ahead(&[job_out(&job, JobOutKind::Started), job_out(&job, JobOutKind::Ended { exit_code: Some(0), stopped: false })]);

        let count = tokio::time::timeout(Duration::from_millis(500), inner.hand_jobs_ahead(&world.node, &lanes, &mut ahead, None)).await.expect("never waits for room");
        assert_eq!(count, 0, "no room: let go");
        assert_eq!(handed(&mut jobs_rx), vec![printed], "only what it held before");
        assert!(ahead.frames.is_empty() && ahead.bytes == 0, "what is left is let go");

        drop(lanes);
        world.end().await;
    }

    /// A frame is known by its tag without being parsed whole only when
    /// the tag leads its text, plain, as a node writes it.
    #[test]
    fn a_frame_is_known_by_its_leading_tag_only_when_plain() {
        let job: pill_proto::JobId = pill_proto::IdGen::new().id(7);
        assert_eq!(frame_tag(&serde_json::to_string(&job_out(&job, JobOutKind::Started)).unwrap()), Some(JOB_OUT_TAG));
        assert_eq!(frame_tag(&serde_json::to_string(&usage(1)).unwrap()), Some("usage"));
        assert_eq!(frame_tag(r#"{ "frame": "usage" }"#), None, "written otherwise: parsed whole");
        assert_eq!(frame_tag(r#"{"frame":"job\u005fout"}"#), None, "escaped: parsed whole");
        assert_eq!(frame_tag("not a frame"), None);
    }

    /// A node's line as `serve` reads it: what is sent down `tx`.
    type Wire = Result<Message, tokio_tungstenite::tungstenite::Error>;
    fn wire() -> (mpsc::UnboundedSender<Wire>, std::pin::Pin<Box<dyn futures_util::Stream<Item = Wire> + Send>>) {
        let (tx, rx) = mpsc::unbounded_channel::<Wire>();
        (tx, Box::pin(futures_util::stream::unfold(rx, |mut rx| async move { rx.recv().await.map(|said| (said, rx)) })))
    }

    /// As `serve` reads a connection: its reader holds usage (`first`) in
    /// hand, waiting for room in its stores lane, wedged on a slow write,
    /// while `behind` is read ahead; once the last of `behind` is read, it
    /// is told to stop (`stop`). It unwinds at once, the usage in hand let
    /// go, everything read ahead left there.
    async fn stopped_while_handing_to_a_wedged_stores_lane(inner: &Inner, node: &NodeId, lanes: &Lanes, first: &NodeFrame, behind: &[NodeFrame], stop: Stop, ahead: &mut Ahead) -> Unwound {
        let (line, mut source) = wire();
        let texts: Vec<String> = behind.iter().map(|frame| serde_json::to_string(frame).unwrap()).collect();
        for text in &texts {
            line.send(Ok(Message::Text(text.clone()))).unwrap();
        }
        let last = texts.last().cloned().unwrap_or_default();
        let read_last = tokio::sync::Notify::new();
        let (go, gone) = tokio::sync::oneshot::channel::<Stop>();
        let (told, stopped) = tokio::sync::watch::channel(false);
        let stopping = stop_told(async move { gone.await.unwrap() }, &told);
        tokio::pin!(stopping);
        let sent: SentCatalogs = Default::default();
        let mut stall = Stall::default();
        let (sent, stopped) = (&sent, &stopped);
        let reading = drain_reading(
            serde_json::to_string(first).unwrap(),
            |text: &str| {
                if text == last {
                    read_last.notify_one();
                }
                ReadAhead::Pass
            },
            |text: String, state_noted: bool| async move { inner.take(node, sent, Some(1), lanes, &text, state_noted, Some(stopped)).await },
            &mut source,
            ahead,
            &mut stall,
            stopping,
            || {},
            || {},
            || {},
        );
        let driving = async {
            read_last.notified().await;
            go.send(stop).unwrap();
        };
        let (drained, ()) = tokio::time::timeout(Duration::from_secs(5), async { tokio::join!(reading, driving) })
            .await
            .expect("told to stop, the reader is never held by the wedged stores lane");
        Unwound { drained, line, source }
    }

    /// What [`stopped_while_handing_to_a_wedged_stores_lane`] left: how
    /// its reading ended, and its line, still open.
    struct Unwound {
        drained: Drained,
        #[allow(dead_code)]
        line: mpsc::UnboundedSender<Wire>,
        source: std::pin::Pin<Box<dyn futures_util::Stream<Item = Wire> + Send>>,
    }

    /// Cut while not draining, its reader parked handing usage to its
    /// wedged stores lane with a job's end read ahead behind it: the reader
    /// unwinds at once, the usage let go (the node says it again), and the
    /// job's end goes to the jobs lane well within [`AHEAD_TO_JOBS`].
    /// Before, the reader waited for room in the stores lane for as long as
    /// it stayed wedged, cut or not.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn cut_while_handing_to_a_wedged_stores_lane_hands_the_job_frames_read_ahead() {
        let world = World::start("cut-wedged-stores").await;
        let inner = world.nodes.inner.clone();
        let (lanes, mut stores_rx, mut jobs_rx) = wedged_lanes(1, JOBS_WAITING).await;
        let job: pill_proto::JobId = pill_proto::IdGen::new().id(7);
        let ended = job_out(&job, JobOutKind::Ended { exit_code: Some(0), stopped: false });
        let mut ahead = Ahead::default();

        let Unwound { drained, .. } = stopped_while_handing_to_a_wedged_stores_lane(&inner, &world.node, &lanes, &usage(2), std::slice::from_ref(&ended), Stop::Cut(TOO_FAR_BEHIND.to_owned()), &mut ahead).await;
        assert_eq!(drained, Drained::Stopped(Stop::Cut(TOO_FAR_BEHIND.to_owned())));
        assert_eq!(ahead.frames.len(), 1, "the job's end, read ahead, left untaken by the reader");

        tokio::time::timeout(AHEAD_TO_JOBS, inner.end_lanes(&world.node, lanes, &mut ahead)).await.expect("within its time");
        assert_eq!(handed(&mut jobs_rx), vec![ended], "the job's end goes to the jobs lane");
        assert_eq!(handed(&mut stores_rx), vec![usage(1)], "the usage in hand was let go");
        world.end().await;
    }

    /// Told to stop while the hub drains, its reader parked handing usage
    /// to its wedged stores lane, with more usage and a job's end read
    /// ahead: the connection is done within the drain's time to read the
    /// rest and its lanes' time to close ([`DRAIN_READ`] +
    /// [`LANES_DRAIN`]), never held past them by the wedged lane; the
    /// usage read ahead is let go at once (its lane let one go), and the
    /// job's end behind it is still taken.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn told_to_stop_while_draining_and_handing_to_a_wedged_stores_lane_ends_within_the_drain() {
        let world = World::start("drain-wedged-stores").await;
        let inner = world.nodes.inner.clone();
        inner.draining.store(true, Ordering::Release);
        let (mut lanes, mut stores_rx, mut jobs_rx) = wedged_lanes(1, JOBS_WAITING).await;
        // Its stores lane's task, wedged on its write: never ends.
        lanes.tasks.push(tokio::spawn(std::future::pending::<()>()));
        let job: pill_proto::JobId = pill_proto::IdGen::new().id(7);
        let ended = job_out(&job, JobOutKind::Ended { exit_code: Some(0), stopped: false });
        let mut ahead = Ahead::default();
        let sent: SentCatalogs = Default::default();

        let began = Instant::now();
        let done = tokio::time::timeout((DRAIN_READ + LANES_DRAIN) * 2, async {
            let Unwound { drained, mut source, .. } = stopped_while_handing_to_a_wedged_stores_lane(&inner, &world.node, &lanes, &usage(2), &[usage(3), ended.clone()], Stop::Written, &mut ahead).await;
            assert_eq!(drained, Drained::Stopped(Stop::Written));
            assert_eq!(ahead.frames.len(), 2, "read ahead, left untaken by the reader");
            // As `serve` does once its reader stopped while draining.
            inner.read_rest(&world.node, &sent, Some(1), &lanes, &mut source, &mut ahead).await;
            inner.end_lanes(&world.node, lanes, &mut ahead).await;
        })
        .await;
        let took = began.elapsed();
        assert!(done.is_ok(), "never held by the wedged stores lane: {took:?}");
        assert!(took < DRAIN_READ + LANES_DRAIN + Duration::from_secs(1), "within the drain's time: {took:?}");
        assert_eq!(handed(&mut jobs_rx), vec![ended], "the job's end read ahead behind the usage let go is still taken");
        assert_eq!(handed(&mut stores_rx), vec![usage(1)], "the usage in hand and the usage read ahead were let go");
        world.end().await;
    }

    /// While the hub drains, a stores lane that let the frame in hand go on
    /// the stop takes none after it, though room frees: the usage read
    /// ahead behind it is let go too, never taken without the one before it
    /// (a past session's rows would be skipped for good, its source's
    /// version taken past them). The job's end read ahead is still taken.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_stores_lane_that_let_a_frame_go_on_a_stop_takes_none_after_it() {
        let world = World::start("stores-let-go-prefix").await;
        let inner = world.nodes.inner.clone();
        inner.draining.store(true, Ordering::Release);
        let (lanes, mut stores_rx, mut jobs_rx) = wedged_lanes(1, JOBS_WAITING).await;
        let job: pill_proto::JobId = pill_proto::IdGen::new().id(7);
        let ended = job_out(&job, JobOutKind::Ended { exit_code: Some(0), stopped: false });
        let mut ahead = Ahead::default();
        let sent: SentCatalogs = Default::default();

        let Unwound { drained, mut source, .. } = stopped_while_handing_to_a_wedged_stores_lane(&inner, &world.node, &lanes, &usage(2), &[usage(3), ended.clone()], Stop::Written, &mut ahead).await;
        assert_eq!(drained, Drained::Stopped(Stop::Written));
        assert!(lanes.stores.is_let_go(), "the stores lane let the usage in hand go");
        // Its slow write ends: the stores lane has room again.
        assert_eq!(stores_rx.recv().await.map(|(frame, _)| frame), Some(usage(1)));

        // As `serve` does once its reader stopped while draining.
        tokio::time::timeout(DRAIN_READ * 2, async {
            inner.read_rest(&world.node, &sent, Some(1), &lanes, &mut source, &mut ahead).await;
            inner.end_lanes(&world.node, lanes, &mut ahead).await;
        })
        .await
        .expect("within the drain's time");
        assert!(handed(&mut stores_rx).is_empty(), "the usage read ahead after the one let go is never taken, room or not");
        assert_eq!(handed(&mut jobs_rx), vec![ended], "the jobs lane let none go: the job's end is taken");
        world.end().await;
    }

    /// While the hub drains, a job frame read ahead finds no room in the
    /// jobs lane within the time to read the rest ([`Late`]): that lane
    /// takes no more, so the job's end read ahead behind it is never handed
    /// once room frees (taken without what came before it).
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_jobs_lane_late_while_reading_the_rest_takes_no_job_frame_after_it() {
        let world = World::start("jobs-late-prefix").await;
        let inner = world.nodes.inner.clone();
        inner.draining.store(true, Ordering::Release);
        let (lanes, _stores_rx, mut jobs_rx) = wedged_lanes(1, 1).await;
        let job: pill_proto::JobId = pill_proto::IdGen::new().id(7);
        let printed = job_out(&job, JobOutKind::Printed { stream: pill_proto::wire::JobStream::Stdout, text: "ok\n".into() });
        lanes.jobs.send(printed.clone(), 0).await.expect("its receiver is kept");
        let mut ahead = read_ahead(&[job_out(&job, JobOutKind::Started), job_out(&job, JobOutKind::Ended { exit_code: Some(0), stopped: false })]);
        let mut source = futures_util::stream::pending::<Result<Message, tokio_tungstenite::tungstenite::Error>>();
        let sent: SentCatalogs = Default::default();

        tokio::time::timeout(DRAIN_READ * 3, inner.read_rest(&world.node, &sent, Some(1), &lanes, &mut source, &mut ahead)).await.expect("bounded by the drain's time");
        assert!(lanes.jobs.is_let_go(), "late: the jobs lane takes no more");
        assert_eq!(ahead.frames.len(), 1, "the job's end is left read ahead");
        // The jobs lane takes what it held: room again.
        assert_eq!(jobs_rx.recv().await.map(|(frame, _)| frame), Some(printed));

        tokio::time::timeout(Duration::from_millis(500), inner.end_lanes(&world.node, lanes, &mut ahead)).await.expect("never waits");
        assert!(handed(&mut jobs_rx).is_empty(), "the job's end after the start let go is never handed");
        assert!(ahead.frames.is_empty() && ahead.bytes == 0, "what is left is let go");
        world.end().await;
    }

    /// Over a real `serve`: a node's connection is cut (its node dialled
    /// again) while its reader is held up taking a frame, with a job's
    /// frame read ahead behind it. Not draining, that frame still goes to
    /// the old connection's jobs lane and is taken: the hub, holding no
    /// such job, has the node stop it, on its new connection. Before, what
    /// was read ahead was dropped with the connection.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn serve_hands_a_job_frame_read_ahead_to_the_jobs_lane_when_cut_while_not_draining() {
        let world = World::start("cut-ahead-to-jobs").await;
        let slow = Duration::from_millis(1_500);
        world.nodes.set_slow_reader(Duration::from_millis(150), slow);
        let (address, listening) = world.nodes.listen("127.0.0.1:0").await.unwrap();
        let node = world.node.clone();
        let job: pill_proto::JobId = pill_proto::IdGen::new().id(7);

        async fn dial(address: SocketAddr, node: &NodeId) -> tokio_tungstenite::WebSocketStream<tokio::net::TcpStream> {
            let tcp = tokio::net::TcpStream::connect(address).await.unwrap();
            let (mut socket, _) = tokio_tungstenite::client_async(format!("ws://{address}/"), tcp).await.unwrap();
            socket.send(Message::Text(hello(node))).await.unwrap();
            socket
        }
        let mut first = dial(address, &node).await;
        world.online_becomes(&node, true, Duration::from_secs(5)).await;
        // A frame the reader is held up taking, and a job's start, read
        // ahead behind it.
        first.send(Message::Text(r#"{"frame":"not_a_frame_the_hub_knows"}"#.into())).await.unwrap();
        first.send(Message::Text(serde_json::to_string(&job_out(&job, JobOutKind::Started)).unwrap())).await.unwrap();
        // Word that the hub is busy: its reader is held up on the frame in
        // hand, the job's start (sent before) read ahead behind it.
        let busy = tokio::time::timeout(slow, async {
            loop {
                match first.next().await {
                    Some(Ok(Message::Ping(payload))) if payload == pill_proto::wire::BUSY_PING_PAYLOAD => return true,
                    Some(Ok(_)) => {}
                    _ => return false,
                }
            }
        })
        .await;
        assert_eq!(busy, Ok(true), "the hub said it was busy while held up");

        // The node dials again: the first connection is cut, its frame in
        // hand taken to its end, and what it read ahead not taken by its
        // reader.
        let mut second = dial(address, &node).await;
        let stopped = tokio::time::timeout(slow * 4, async {
            loop {
                match second.next().await {
                    Some(Ok(Message::Text(text))) => {
                        if matches!(serde_json::from_str::<HubFrame>(&text), Ok(HubFrame::StopJob(stop)) if stop.job == job) {
                            return true;
                        }
                    }
                    Some(Ok(_)) => {}
                    _ => return false,
                }
            }
        })
        .await;
        assert_eq!(stopped, Ok(true), "the job's start read ahead was taken by the old connection's jobs lane");

        drop((first, second));
        listening.abort();
        world.end().await;
    }

    /// What a member asks of the hub, through its one way in.
    async fn asked(world: &World, id: &str, name: &str, args: serde_json::Value) -> Output {
        let command: Command = serde_json::from_value(serde_json::json!({ "name": name, "args": args })).unwrap();
        world.hub.way.apply(Envelope::new(id, Actor::Member { member: world.owner.clone() }, command)).await.unwrap().output
    }

    async fn job_asked(world: &World, id: &str, args: serde_json::Value) -> pill_proto::JobId {
        match asked(world, id, "job.start", args).await {
            Output::Created { row } => row.id.parse().unwrap(),
            other => panic!("{other:?}"),
        }
    }

    async fn job_row(world: &World, job: &pill_proto::JobId) -> pill_proto::Job {
        let id = job.clone();
        world.hub.record.read(move |store| store.find::<pill_proto::Job>(id.as_str())).await.unwrap().unwrap()
    }

    async fn until_job_done(world: &World, job: &pill_proto::JobId) {
        let until = Instant::now() + Duration::from_secs(10);
        loop {
            let row = job_row(world, job).await;
            if row.state == pill_proto::JobState::Done {
                return;
            }
            assert!(Instant::now() < until, "the job's end is taken: {row:?}");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// A sandbox's link of the hub's, and the thread of a project it runs.
    async fn link_with_thread(world: &World) -> (NodeId, ThreadId) {
        let mut ids = pill_proto::IdGen::new();
        let link: NodeId = ids.id(1);
        let (_, thread) = project_with_thread(world, "Builds").await;
        let Actor::Thread { thread } = thread else { panic!("not a thread") };
        world.nodes.outbox().register_sandbox(&link, ids.id(1), "sb".into(), thread.clone());
        world.hub.transcripts.set(&thread, Meta::Link(Some(link.clone())));
        (link, thread)
    }

    /// As [`sandbox_dialling`], welcomed, its gateway tunnel's frames
    /// carried by `forwarder`.
    async fn sandbox_tunnelled(world: &World, link: &NodeId, thread: &ThreadId, forwarder: crate::gateway_tunnel::GatewayTunnelForwarder) -> (SandboxEnd, tokio::task::JoinHandle<String>) {
        let (hub_end, sandbox_end) = tokio::io::duplex(1 << 20);
        let (hub_end, progress) = Tracked::new(hub_end);
        let socket: Socket = tokio_tungstenite::WebSocketStream::from_raw_socket(Box::new(hub_end) as Box<dyn Line>, Role::Client, None).await;
        let mut sandbox = tokio_tungstenite::WebSocketStream::from_raw_socket(sandbox_end, Role::Server, None).await;
        let (welcomed_tx, welcomed) = tokio::sync::oneshot::channel();
        let serving = {
            let (nodes, link, thread) = (world.nodes.clone(), link.clone(), thread.clone());
            tokio::spawn(async move { nodes.serve_sandbox(link, thread, socket, progress, Some(Arc::new(forwarder)), welcomed_tx, false, true, crate::config::VERSION).await })
        };
        sandbox.send(Message::Text(hello(link))).await.unwrap();
        assert_eq!(welcome_of(welcomed).await, Ok(crate::config::VERSION.to_owned()));
        (sandbox, serving)
    }

    async fn say(socket: &mut SandboxEnd, frame: &NodeFrame) {
        socket.send(Message::Text(serde_json::to_string(frame).unwrap())).await.unwrap();
    }

    /// Reads the hub's frames until `done`, each shown to it.
    async fn hear_until(socket: &mut SandboxEnd, what: &str, within: Duration, mut done: impl FnMut(HubFrame) -> bool) {
        let heard = tokio::time::timeout(within, async {
            loop {
                match socket.next().await {
                    Some(Ok(Message::Text(text))) => {
                        if serde_json::from_str::<HubFrame>(&text).is_ok_and(&mut done) {
                            return;
                        }
                    }
                    Some(Ok(_)) => {}
                    other => panic!("the link ended, waiting for {what}: {other:?}"),
                }
            }
        })
        .await;
        assert!(heard.is_ok(), "{what}, within {within:?}");
    }

    /// Holds the link's reader up on a frame it takes slowly
    /// ([`Nodes::set_slow_reader`]), with `behind` read ahead behind it: the
    /// hub said it is busy, after they were sent.
    async fn held_up_with(socket: &mut SandboxEnd, behind: &[NodeFrame]) {
        socket.send(Message::Text(r#"{"frame":"not_a_frame_the_hub_knows"}"#.into())).await.unwrap();
        for frame in behind {
            say(socket, frame).await;
        }
        let busy = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                match socket.next().await {
                    Some(Ok(Message::Ping(payload))) if payload == pill_proto::wire::BUSY_PING_PAYLOAD => return true,
                    Some(Ok(_)) => {}
                    _ => return false,
                }
            }
        })
        .await;
        assert_eq!(busy, Ok(true), "the hub said it was busy while held up");
    }

    /// Every reader of the record, held until the flag is let go.
    async fn readers_held(world: &World) -> (Arc<AtomicBool>, Vec<tokio::task::JoinHandle<Result<(), crate::record::RecordError>>>) {
        let (hold, inside) = (Arc::new(AtomicBool::new(true)), Arc::new(AtomicUsize::new(0)));
        let holding = (0..16)
            .map(|_| {
                let (record, hold, inside) = (world.hub.record.clone(), hold.clone(), inside.clone());
                tokio::spawn(async move {
                    record
                        .read(move |_| {
                            inside.fetch_add(1, Ordering::SeqCst);
                            while hold.load(Ordering::SeqCst) {
                                std::thread::sleep(Duration::from_millis(5));
                            }
                            Ok(())
                        })
                        .await
                })
            })
            .collect();
        let until = Instant::now() + Duration::from_secs(10);
        while inside.load(Ordering::SeqCst) < world.hub.record.readers() {
            assert!(Instant::now() < until, "the record's readers, all held");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
        (hold, holding)
    }

    /// `itm_01MANGAC6PTZFBZCW98HZ6JJQG`: a cloud sandbox's link, as a node's
    /// line (`tests/nodes/node_lanes.rs`). While every reader of the record
    /// is held, its usage and a job's frames, whose taking reads the record,
    /// wait in the link's lanes, and what is behind them is taken at once: a
    /// file's piece, a sleep barrier's answer and a request to the gateway (a
    /// folder's pack too: `node_lanes.rs`, over a link the hub dialled). Once
    /// the record reads again, the lanes take their frames in the order they
    /// came. Before, the link's one reader waited on each in turn.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn serve_sandbox_takes_a_piece_a_barrier_and_a_gateway_request_while_the_record_is_held() {
        use crate::jobs::NodeReads;
        use pill_proto::wire::{FilePiece, ReadFile};
        let soon = Duration::from_secs(5);
        let world = World::start("link-lanes").await;
        world.nodes.set_usage(world.hub.usage.clone());
        let (link, thread) = link_with_thread(&world).await;
        // Nothing listens there: a request sent on ends at once, its error said.
        let forwarder = crate::gateway_tunnel::GatewayTunnelForwarder::new("http://127.0.0.1:1").unwrap();
        let (mut sandbox, serving) = sandbox_tunnelled(&world, &link, &thread, forwarder).await;
        let conn = world.nodes.outbox().connection(&link).expect("connected");

        // A job of the thread's in its sandbox, a read of a file there and a
        // barrier: each sent to the link, and yet to be answered.
        let job = job_asked(&world, "job", serde_json::json!({ "thread": thread, "command": "cargo build" })).await;
        let reading = {
            let (files, link) = (world.nodes.inner.files.clone(), link.clone());
            tokio::spawn(async move { files.piece(&link, ReadFile { id: "a-read".into(), path: "/work/a".into(), ..Default::default() }).await })
        };
        let flushing = {
            let (nodes, link) = (world.nodes.clone(), link.clone());
            tokio::spawn(async move { nodes.flush_sandbox_orders(&link, conn, Duration::from_secs(20)).await })
        };
        let (mut sent, mut read, mut barrier) = (false, false, None);
        hear_until(&mut sandbox, "the job, the read and the barrier, sent", Duration::from_secs(10), |frame| {
            match frame {
                HubFrame::RunJob(run) if run.job == job => sent = true,
                HubFrame::ReadFile(order) if order.id == "a-read" => read = true,
                HubFrame::Settings(settings) if settings.id.starts_with(BARRIER_PREFIX) => barrier = Some(settings.id),
                _ => {}
            }
            sent && read && barrier.is_some()
        })
        .await;
        let barrier = barrier.unwrap();

        let (hold, holding) = readers_held(&world).await;

        // Its usage and the job's frames, then all the rest behind them.
        let whole: pill_proto::wire::UsageFrame = serde_json::from_str(include_str!("../../node/tests/fixtures/usage_frame.json")).unwrap();
        for at in 0..2 {
            let mut one = whole.clone();
            one.upto = at as u64 + 1;
            one.events = vec![whole.events[at].clone()];
            one.events[0].thread = Some(thread.to_string());
            say(&mut sandbox, &NodeFrame::Usage(one)).await;
        }
        say(&mut sandbox, &job_out(&job, JobOutKind::Started)).await;
        say(&mut sandbox, &job_out(&job, JobOutKind::Ended { exit_code: Some(0), stopped: false })).await;
        say(&mut sandbox, &NodeFrame::FilePiece(FilePiece { id: "a-read".into(), path: "/work/a".into(), ..Default::default() })).await;
        say(&mut sandbox, &NodeFrame::Applied(pill_proto::wire::Applied { id: barrier, ok: true, error: None, stopped: false, rotated: false })).await;
        let request = pill_proto::sandbox_tunnel::GatewayHttpReq { req_id: "g1".into(), method: "POST".into(), path_and_query: "/v1/messages".into(), headers: Vec::new(), body_b64: String::new(), body_chunked: false };
        say(&mut sandbox, &NodeFrame::GatewayHttpReq(request)).await;

        let (mut answered, mut early, mut stops) = (false, Vec::new(), 0);
        hear_until(&mut sandbox, "the gateway's answer, the record held", soon, |frame| {
            match frame {
                HubFrame::GatewayHttpEnd(end) if end.req_id == "g1" => answered = true,
                HubFrame::UsageAck(ack) => early.push(ack.upto),
                HubFrame::StopJob(stop) if stop.job == job => stops += 1,
                _ => {}
            }
            answered
        })
        .await;
        assert!(tokio::time::timeout(soon, flushing).await.expect("the barrier's answer, the record held").unwrap());
        assert!(tokio::time::timeout(soon, reading).await.expect("the file's piece, the record held").unwrap().is_ok());
        assert!(hold.load(Ordering::SeqCst) && early.is_empty(), "no usage is taken while the record is held: {early:?}");

        // The record reads again: the lanes take what waited, in its order.
        hold.store(false, Ordering::SeqCst);
        for held in holding {
            held.await.unwrap().unwrap();
        }
        let mut acked = Vec::new();
        hear_until(&mut sandbox, "the usage, acknowledged", Duration::from_secs(10), |frame| {
            match frame {
                HubFrame::UsageAck(ack) => acked.push(ack.upto),
                HubFrame::StopJob(stop) if stop.job == job => stops += 1,
                _ => {}
            }
            acked.len() == 2
        })
        .await;
        assert_eq!(acked, [1, 2], "in the order it came");
        until_job_done(&world, &job).await;
        // Taken out of order, its start would find it ended, and stop it.
        assert_eq!(stops, 0, "the job its sandbox started and ended is never stopped there");

        drop(sandbox);
        over(serving).await;
        world.end().await;
    }

    /// `bugs/triage` 80773: a model request whose body comes in pieces is
    /// carried to the gateway and answered while the link's reader is held up
    /// on a frame before it (a transcript's write, a full lane). Before, its
    /// pieces waited behind that frame, and the gateway gave the request up.
    /// Its thread's word that it works, said just before it, is in the
    /// thread's seat by the time the gateway hears of the request. A tunnel's
    /// frame that cannot be read is counted once, in its turn.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn serve_sandbox_carries_a_body_in_pieces_while_its_reader_is_held_up() {
        use pill_proto::sandbox_tunnel::{b64_encode, GatewayHttpReq, GatewayHttpReqChunk, GatewayHttpReqEnd, REQ_CHUNK};
        use pill_proto::wire::{LiveState, StateFrame};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let world = World::start("link-tunnel-ahead").await;
        let tokens = world.hub.tokens.clone();
        world.nodes.set_gateway_seats(tokens.clone(), None);
        let slow = Duration::from_millis(3_000);
        world.nodes.set_slow_reader(Duration::from_millis(150), slow);
        let (link, thread) = link_with_thread(&world).await;

        // A stand-in gateway: how much body it was sent, and whether the
        // thread's seat was open as it was dialled.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let gateway = {
            let (tokens, thread) = (tokens.clone(), thread.clone());
            tokio::spawn(async move {
                let (mut stream, _) = listener.accept().await.unwrap();
                let open = tokens.holds_work(&thread);
                let (mut read, mut part) = (Vec::new(), vec![0u8; 64 * 1024]);
                let (at, length) = loop {
                    let n = stream.read(&mut part).await.unwrap();
                    assert!(n > 0, "the request's head");
                    read.extend_from_slice(&part[..n]);
                    let Some(at) = read.windows(4).position(|w| w == b"\r\n\r\n") else { continue };
                    let head = String::from_utf8_lossy(&read[..at]).to_ascii_lowercase();
                    let length = head.lines().find_map(|line| line.strip_prefix("content-length: ")?.parse::<usize>().ok());
                    break (at + 4, length.expect("its length is said"));
                };
                while read.len() < at + length {
                    let n = stream.read(&mut part).await.unwrap();
                    assert!(n > 0, "the request's body");
                    read.extend_from_slice(&part[..n]);
                }
                stream.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\nok").await.unwrap();
                (open, read.split_off(at))
            })
        };
        let forwarder = crate::gateway_tunnel::GatewayTunnelForwarder::new(&base).unwrap();
        let (mut sandbox, serving) = sandbox_tunnelled(&world, &link, &thread, forwarder).await;
        assert!(!tokens.holds_work(&thread));

        let body: Vec<u8> = (0..REQ_CHUNK + 4_321).map(|i| (i % 251) as u8).collect();
        let unread = world.nodes.inner.unread.load(Ordering::SeqCst);
        sandbox.send(Message::Text(r#"{"frame":"not_a_frame_the_hub_knows"}"#.into())).await.unwrap();
        let began = Instant::now();
        sandbox.send(Message::Text(r#"{"frame":"gateway_http_req","req_id":7}"#.into())).await.unwrap();
        say(&mut sandbox, &NodeFrame::State(StateFrame { thread: thread.clone(), state: LiveState::Running, at: 1, last_seq: 0, holds_work: true, holds_background: false })).await;
        let request = GatewayHttpReq { req_id: "g1".into(), method: "POST".into(), path_and_query: "/v1/responses".into(), headers: Vec::new(), body_b64: String::new(), body_chunked: true };
        say(&mut sandbox, &NodeFrame::GatewayHttpReq(request)).await;
        for piece in body.chunks(REQ_CHUNK) {
            say(&mut sandbox, &NodeFrame::GatewayHttpReqChunk(GatewayHttpReqChunk { req_id: "g1".into(), data_b64: b64_encode(piece) })).await;
        }
        say(&mut sandbox, &NodeFrame::GatewayHttpReqEnd(GatewayHttpReqEnd { req_id: "g1".into() })).await;

        let mut status = None;
        hear_until(&mut sandbox, "the gateway's answer, the reader held up", Duration::from_secs(2), |frame| match frame {
            HubFrame::GatewayHttpHead(head) if head.req_id == "g1" => {
                status = Some(head.status);
                false
            }
            HubFrame::GatewayHttpEnd(end) if end.req_id == "g1" => {
                assert_eq!(end.error, None);
                true
            }
            _ => false,
        })
        .await;
        assert_eq!(status, Some(200));
        assert!(began.elapsed() < slow, "answered before the frame ahead of it was taken: {:?}", began.elapsed());
        let (open, sent) = gateway.await.unwrap();
        assert!(open, "the thread's seat was open before the gateway heard of its request");
        assert!(sent == body, "the body, whole and in order");
        assert_eq!(world.nodes.inner.unread.load(Ordering::SeqCst), unread, "the one that cannot be read waits its turn");
        // Caught up, that one is counted, once.
        let until = Instant::now() + slow * 4;
        while world.nodes.inner.unread.load(Ordering::SeqCst) == unread {
            assert!(Instant::now() < until, "counted once it is taken");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(world.nodes.inner.unread.load(Ordering::SeqCst), unread + 1);

        drop(sandbox);
        over(serving).await;
        world.end().await;
    }

    /// While the reader of a sandbox's link is held up taking a frame, the
    /// link's ping is answered and the hub says it is busy, as on a node's
    /// line; caught up and silent, it is probed with an empty ping.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn serve_sandbox_answers_pings_and_says_it_is_busy_while_its_reader_is_held_up() {
        const PONG: u8 = 0xA;
        let world = World::start("link-busy").await;
        world.nodes.set_link_timeouts(Duration::from_millis(600), Duration::from_secs(3), Duration::from_secs(5));
        let slow = Duration::from_millis(1_500);
        world.nodes.set_slow_reader(Duration::from_millis(150), slow);
        let (link, _) = link_with_thread(&world).await;
        let (mut sandbox, serving, welcomed) = sandbox_dialling(&world, &link, crate::config::VERSION, &[]).await;
        assert!(welcome_of(welcomed).await.is_ok());
        sandbox.send(Message::Text(r#"{"frame":"not_a_frame_the_hub_knows"}"#.into())).await.unwrap();
        sandbox.send(Message::Ping(b"there?".to_vec())).await.unwrap();
        let began = Instant::now();
        let (mut ponged, mut busy, mut probed) = (None, Vec::new(), None);
        while probed.is_none() {
            let left = Duration::from_secs(8).saturating_sub(began.elapsed());
            let Ok(Some((opcode, payload))) = tokio::time::timeout(left, raw_frame(sandbox.get_mut())).await else { break };
            match opcode {
                PONG if payload == b"there?" => ponged = Some(began.elapsed()),
                PING if payload == pill_proto::wire::BUSY_PING_PAYLOAD => busy.push(began.elapsed()),
                PING => {
                    assert!(payload.is_empty(), "only probes and busy pings: {payload:?}");
                    probed = Some(began.elapsed());
                }
                CLOSE => break,
                _ => {}
            }
        }
        assert!(ponged.is_some_and(|at| at < slow), "its ping answered while the frame is being taken: {ponged:?}");
        assert!(busy.len() >= 2, "busy pings while the reader was held up: {busy:?}");
        let probed = probed.expect("the probe once the link went silent");
        assert!(busy.iter().all(|at| *at < probed), "busy while held up, the probe after: {busy:?} {probed:?}");
        drop(sandbox);
        over(serving).await;
        world.end().await;
    }

    /// A large frame arriving slowly over a sandbox's link counts the link
    /// as heard, as a node's line, and never cuts it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn serve_sandbox_counts_a_slow_upload_as_heard() {
        use tokio::io::AsyncWriteExt;
        let world = World::start("link-slow-upload").await;
        let silence = Duration::from_millis(600);
        world.nodes.set_link_timeouts(silence, silence, Duration::from_secs(5));
        world.nodes.set_slow_reader(Duration::from_millis(150), Duration::ZERO);
        let (link, _) = link_with_thread(&world).await;
        let (mut sandbox, serving, welcomed) = sandbox_dialling(&world, &link, crate::config::VERSION, &[]).await;
        assert!(welcome_of(welcomed).await.is_ok());
        let before = world.nodes.heard(&link).expect("heard at its welcome");
        world.clock.advance(60_000);
        // A 1 MiB text frame, its body trickling in past the silence and its grace.
        let mut head = vec![0x81u8, 127];
        head.extend_from_slice(&(1u64 << 20).to_be_bytes());
        sandbox.get_mut().write_all(&head).await.unwrap();
        let began = Instant::now();
        while began.elapsed() < silence * 4 {
            sandbox.get_mut().write_all(&[b'a'; 64]).await.unwrap();
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(!serving.is_finished(), "never cut while the frame came");
        assert_eq!(world.nodes.heard(&link), Some(before + 60_000), "the keep-alive counts the link as heard");
        drop(sandbox);
        over(serving).await;
        world.end().await;
    }

    /// A sandbox's link closed from the hub while its reader is held up on
    /// a frame: the sandbox's answer to the close is still waited for before
    /// the link counts as ended, as when the reader waits on nothing.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn serve_sandbox_closed_from_the_hub_while_held_up_waits_for_the_close_to_be_answered() {
        let world = World::start("link-close-held-up").await;
        let slow = Duration::from_millis(500);
        world.nodes.set_slow_reader(Duration::from_millis(100), slow);
        let (link, _) = link_with_thread(&world).await;
        let (mut sandbox, serving, welcomed) = sandbox_dialling(&world, &link, crate::config::VERSION, &[]).await;
        assert!(welcome_of(welcomed).await.is_ok());
        held_up_with(&mut sandbox, &[]).await;
        let closing = {
            let (outbox, link) = (world.nodes.outbox().clone(), link.clone());
            tokio::spawn(async move { outbox.close_graceful(&link, "asleep", Duration::from_secs(20)).await })
        };
        // The frame in hand is taken by now, and the close not answered.
        tokio::time::sleep(slow + Duration::from_millis(400)).await;
        assert!(!closing.is_finished() && !serving.is_finished(), "the close is not answered yet");
        let reading = read_off(sandbox);
        assert_eq!(tokio::time::timeout(Duration::from_secs(1), closing).await.expect("ended as it is answered").unwrap(), crate::outbox::Closed::Ended);
        assert_eq!(tokio::time::timeout(Duration::from_secs(5), serving).await.unwrap().unwrap(), CLOSED_FROM_HUB);
        reading.await.unwrap();
        world.end().await;
    }

    /// A sandbox's link cut (dialled again) while its reader is held up on
    /// a frame, a job's start read ahead behind it: that start still goes to
    /// the old connection's jobs lane, and the hub, holding no such job, has
    /// the sandbox stop it on its new one.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn serve_sandbox_hands_a_job_frame_read_ahead_to_the_jobs_lane_when_cut() {
        let world = World::start("link-cut-ahead").await;
        world.nodes.set_slow_reader(Duration::from_millis(150), Duration::from_millis(1_000));
        let (link, _) = link_with_thread(&world).await;
        let job: pill_proto::JobId = pill_proto::IdGen::new().id(7);
        let (mut first, first_serving, welcomed) = sandbox_dialling(&world, &link, crate::config::VERSION, &[]).await;
        assert!(welcome_of(welcomed).await.is_ok());
        held_up_with(&mut first, &[job_out(&job, JobOutKind::Started)]).await;
        let (mut second, second_serving, welcomed) = sandbox_dialling(&world, &link, crate::config::VERSION, &[]).await;
        assert!(welcome_of(welcomed).await.is_ok());
        hear_until(&mut second, "the job's stop", Duration::from_secs(5), |frame| matches!(frame, HubFrame::StopJob(stop) if stop.job == job)).await;
        drop((first, second));
        over(first_serving).await;
        over(second_serving).await;
        world.end().await;
    }

    /// The hub drains while the reader of a sandbox's link is held up on a
    /// frame, a job's start and end read ahead behind it: both are taken
    /// before the link counts as ended.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn serve_sandbox_takes_a_jobs_end_read_ahead_while_the_hub_drains() {
        let world = World::start("link-drain-ahead").await;
        world.nodes.set_slow_reader(Duration::from_millis(100), Duration::from_millis(400));
        let (link, thread) = link_with_thread(&world).await;
        let (mut sandbox, serving, welcomed) = sandbox_dialling(&world, &link, crate::config::VERSION, &[]).await;
        assert!(welcome_of(welcomed).await.is_ok());
        let job = job_asked(&world, "job", serde_json::json!({ "thread": thread, "command": "cargo build" })).await;
        hear_until(&mut sandbox, "the job, sent", Duration::from_secs(10), |frame| matches!(frame, HubFrame::RunJob(run) if run.job == job)).await;
        held_up_with(&mut sandbox, &[job_out(&job, JobOutKind::Started), job_out(&job, JobOutKind::Ended { exit_code: Some(0), stopped: false })]).await;
        assert_eq!(world.nodes.drain(), 1);
        tokio::time::timeout(DRAIN_READ + LANES_DRAIN + Duration::from_secs(2), world.nodes.drained()).await.expect("within the drain's time");
        assert_eq!(job_row(&world, &job).await.state, pill_proto::JobState::Done, "taken before the link ended");
        drop(sandbox);
        over(serving).await;
        world.end().await;
    }

    /// `itm_01MAQCZGCAFTWAWDSHZQB27GQA`: a piece of a file read behind a
    /// frame the link's reader is held up on (a transcript's write, a full
    /// lane) goes to whoever waits for it as it is read (a folder's pack
    /// too: `tests/nodes/node_lanes.rs`).
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn serve_sandbox_hands_a_piece_over_while_its_reader_is_held_up() {
        use crate::jobs::NodeReads;
        use pill_proto::wire::{FilePiece, ReadFile};
        let world = World::start("link-piece-ahead").await;
        let slow = Duration::from_millis(3_000);
        world.nodes.set_slow_reader(Duration::from_millis(150), slow);
        let (link, _) = link_with_thread(&world).await;
        let (mut sandbox, serving, welcomed) = sandbox_dialling(&world, &link, crate::config::VERSION, &[]).await;
        assert!(welcome_of(welcomed).await.is_ok());
        let reading = {
            let (files, link) = (world.nodes.inner.files.clone(), link.clone());
            tokio::spawn(async move { files.piece(&link, ReadFile { id: "a-read".into(), path: "/work/a".into(), ..Default::default() }).await })
        };
        hear_until(&mut sandbox, "the read, sent", Duration::from_secs(10), |frame| matches!(frame, HubFrame::ReadFile(order) if order.id == "a-read")).await;
        let began = Instant::now();
        held_up_with(&mut sandbox, &[NodeFrame::FilePiece(FilePiece { id: "a-read".into(), path: "/work/a".into(), ..Default::default() })]).await;
        assert!(tokio::time::timeout(slow, reading).await.expect("the piece, the reader held up").unwrap().is_ok());
        assert!(began.elapsed() < slow, "before the frame ahead of it was taken: {:?}", began.elapsed());
        drop(sandbox);
        over(serving).await;
        world.end().await;
    }

    /// `itm_01MAQCZGCAFTWAWDSHZQB27GQA`: usage waiting in a link's lane as
    /// its sandbox is torn down is kept as its thread's, in its project:
    /// once the thread is off the link and its sandbox not yet destroyed,
    /// and once the link is forgotten too. Before, the first dropped it, and
    /// the second counted it as no thread's.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn usage_in_a_links_lane_outlives_its_threads_sandbox() {
        use pill_proto::usage::{UsageFilter, UsageGroup, UsageRange, UsageSets};
        for forgotten in [false, true] {
            let world = World::start(if forgotten { "link-usage-forgotten" } else { "link-usage-unlinked" }).await;
            world.nodes.set_usage(world.hub.usage.clone());
            let (link, thread) = link_with_thread(&world).await;
            let id = thread.clone();
            let project = world.hub.record.read(move |store| store.find::<pill_proto::Thread>(id.as_str())).await.unwrap().unwrap().project.unwrap();
            let (mut sandbox, serving, welcomed) = sandbox_dialling(&world, &link, crate::config::VERSION, &[]).await;
            assert!(welcome_of(welcomed).await.is_ok());

            // The first is being taken, the second behind it in the lane, by
            // the time the ping after them is answered.
            let (hold, holding) = readers_held(&world).await;
            let whole: pill_proto::wire::UsageFrame = serde_json::from_str(include_str!("../../node/tests/fixtures/usage_frame.json")).unwrap();
            for at in 0..2 {
                let mut one = whole.clone();
                one.upto = at as u64 + 1;
                one.events = vec![whole.events[at].clone()];
                one.events[0].thread = Some(thread.to_string());
                say(&mut sandbox, &NodeFrame::Usage(one)).await;
            }
            sandbox.send(Message::Ping(b"there?".to_vec())).await.unwrap();
            let ponged = tokio::time::timeout(Duration::from_secs(5), async {
                while let Some(Ok(message)) = sandbox.next().await {
                    if matches!(&message, Message::Pong(said) if said == b"there?") {
                        return true;
                    }
                }
                false
            })
            .await;
            assert_eq!(ponged, Ok(true), "both read");

            world.hub.transcripts.set(&thread, Meta::Link(None));
            if forgotten {
                world.nodes.forget_sandbox(&link, "the thread's sandbox was destroyed");
            }
            hold.store(false, Ordering::SeqCst);
            for held in holding {
                held.await.unwrap().unwrap();
            }

            let filter = UsageFilter { include: UsageSets { projects: vec![project.to_string()], ..UsageSets::default() }, ..UsageFilter::default() };
            let ask = crate::usage::read::Ask { range: UsageRange::D30, tz: Some("UTC".into()), group_by: UsageGroup::Model, filter, now: whole.events[1].at + 60_000, scope: None };
            let until = Instant::now() + Duration::from_secs(10);
            loop {
                let counted = world.hub.usage.dashboard(&ask).unwrap()["totals"]["events"].clone();
                if counted == 2 {
                    break;
                }
                assert!(Instant::now() < until, "both kept as the project's (link forgotten: {forgotten}): {counted}");
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            drop(sandbox);
            over(serving).await;
            world.end().await;
        }
    }

    /// What a sandbox's link may say is settled as it is handed to its
    /// lane: its sandbox let go meanwhile, nothing only a machine
    /// says waits there, nor usage of a thread it does not run, to be taken
    /// as a machine's.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_links_lane_is_never_handed_what_only_a_machine_says() {
        let world = World::start("link-lane-gate").await;
        let inner = world.nodes.inner.clone();
        let (link, thread) = link_with_thread(&world).await;
        let foreign: ThreadId = pill_proto::IdGen::new().id(9);
        let (mut lanes, mut stores_rx, _jobs_rx) = wedged_lanes(8, 8).await;
        lanes.of_link = true;
        world.nodes.forget_sandbox(&link, "the thread's sandbox was destroyed");
        assert!(!inner.outbox.is_sandbox_link(&link));

        let models = pill_proto::wire::HarnessModelsFrame { harness: "muse".into(), models: Vec::new(), at: 0 };
        let mut both: pill_proto::wire::UsageFrame = serde_json::from_str(include_str!("../../node/tests/fixtures/usage_frame.json")).unwrap();
        both.events[0].thread = Some(foreign.to_string());
        both.events[1].thread = Some(thread.to_string());
        let mut own = both.clone();
        own.events.remove(0);
        for frame in [NodeFrame::HarnessModels(models), NodeFrame::Usage(both)] {
            let text = serde_json::to_string(&frame).unwrap();
            assert_eq!(inner.take_within(&link, &SentCatalogs::default(), Some(1), &lanes, &text, false, None, None).await, Ok(None));
        }
        assert_eq!(handed(&mut stores_rx), vec![usage(1), NodeFrame::Usage(own)], "its own thread's usage alone");
        drop(lanes);
        world.end().await;
    }

    /// `itm_01MAGABD06HK6TGQ5TAZXH8N2R`: `Shop`'s Agent-Managed server
    /// ([`server_of`]) and threads named to read and work in its
    /// `/srv/site`: one of its own project's that lives there (`ours`), one
    /// of `Other`'s (`other`), and a helper that lives there whose `parent`
    /// is still in its project ([`Walled::cross`] moves it).
    struct Walled {
        shop: pill_proto::ProjectId,
        elsewhere: pill_proto::ProjectId,
        amn: NodeId,
        ours: ThreadId,
        other: ThreadId,
        parent: ThreadId,
        straddler: ThreadId,
    }

    async fn applied(world: &World, id: &str, name: &str, args: serde_json::Value) -> Output {
        let command: Command = serde_json::from_value(serde_json::json!({ "name": name, "args": args })).unwrap();
        world.hub.record.apply(Envelope::new(id, Actor::Member { member: world.owner.clone() }, command)).await.unwrap().output
    }

    async fn thread_made(world: &World, title: &str, args: serde_json::Value) -> ThreadId {
        let mut args = args;
        args["title"] = title.into();
        match applied(world, &format!("walled-{title}"), "thread.create", args).await {
            Output::Created { row } => row.id.parse().unwrap(),
            other => panic!("{other:?}"),
        }
    }

    async fn thread_row(world: &World, thread: &ThreadId) -> pill_proto::Thread {
        let id = thread.clone();
        world.hub.record.read(move |store| store.find::<pill_proto::Thread>(id.as_str())).await.unwrap().unwrap()
    }

    /// Waits until the record says `thread` lives on `node`: its turn let
    /// in and started there. The hub's own runner ends a turn with nothing
    /// to say as soon as it hears of it, before it could be started here, so
    /// the thread is held from it until then; let go, it ends the turn.
    async fn lives_on(world: &World, thread: &ThreadId, node: &NodeId) {
        use pill_proto::command::{TurnStart, TurnWanted};
        let _held = crate::rewinds::RewindHold::take(thread, Some(world.hub.runner.clone())).expect("nothing else holds it");
        let until = Instant::now() + Duration::from_secs(10);
        for n in 0.. {
            let row = thread_row(world, thread).await;
            if row.node.as_ref() == Some(node) {
                return;
            }
            assert!(Instant::now() < until, "{thread} never lived on {node}: {row:?}");
            let next = match (row.state, row.turn) {
                (pill_proto::ThreadState::Running, Some(turn)) => Command::HubTurnStarted(TurnStart {
                    thread: thread.clone(),
                    turn,
                    node: Some(node.clone()),
                    harness: None,
                    model: None,
                    after: None,
                    place: None,
                    message: None,
                    sandbox_provider: None,
                    sandbox_workspace: None,
                    in_vm: false,
                    node_begun: false,
                }),
                _ => Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false }),
            };
            let _ = world.hub.record.hub(format!("lives-{thread}-{n}"), next).await;
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    impl Walled {
        async fn start(world: &World) -> Walled {
            let (shop, attached) = project_with_thread(world, "Shop").await;
            let (elsewhere, _) = project_with_thread(world, "Other").await;
            let amn = server_of(world, &attached).await;
            let there = |project: &pill_proto::ProjectId| serde_json::json!({ "project": project, "folder": "/srv/site", "paths": ["/srv/site"] });
            let on_it = |mut args: serde_json::Value| {
                args["target"] = format!("node:{amn}").into();
                args
            };
            let ours = thread_made(world, "Ours", on_it(there(&shop))).await;
            let other = thread_made(world, "Theirs", there(&elsewhere)).await;
            let parent = thread_made(world, "Parent", there(&shop)).await;
            let mut helper = on_it(there(&shop));
            helper["parent"] = serde_json::json!({ "thread": parent, "as": "helper" });
            let straddler = thread_made(world, "Straddler", helper).await;
            lives_on(world, &ours, &amn).await;
            lives_on(world, &straddler, &amn).await;
            Walled { shop, elsewhere, amn, ours, other, parent, straddler }
        }

        /// The straddler's parent moved to `Other`, once the straddler is
        /// at rest: the server no longer admits its work, and the move takes
        /// it off its row. Put back there, as a move from before moves did
        /// so left it: what each read and save is held to then is the check
        /// of its own.
        async fn cross(&self, world: &World) {
            let until = Instant::now() + Duration::from_secs(10);
            for n in 0.. {
                if thread_row(world, &self.straddler).await.state != pill_proto::ThreadState::Running {
                    break;
                }
                assert!(Instant::now() < until, "the straddler never rested");
                let _ = world.hub.record.hub(format!("rests-{n}"), Command::HubTurnEnded(pill_proto::command::OnThread { thread: self.straddler.clone() })).await;
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            applied(world, "cross", "thread.move", serde_json::json!({ "thread": self.parent, "project": self.elsewhere })).await;
            assert_eq!(thread_row(world, &self.straddler).await.node, None, "the move let go of it");
            {
                let raw = rusqlite::Connection::open(world.hub.config.record_path()).unwrap();
                raw.busy_timeout(Duration::from_secs(5)).unwrap();
                assert_eq!(raw.execute("UPDATE r_thread SET body = json_set(body, '$.node', ?1) WHERE id = ?2", [self.amn.as_str(), self.straddler.as_str()]).unwrap(), 1);
            }
            assert_eq!(thread_row(world, &self.straddler).await.node.as_ref(), Some(&self.amn), "the premise: its row names it");
        }

        /// The server's line put, as its welcome puts it.
        async fn up(&self, world: &World, conn: u64) -> mpsc::Receiver<Out> {
            let id = self.amn.clone();
            let row = world.hub.record.read(move |store| store.find::<pill_proto::Node>(id.as_str())).await.unwrap();
            let said: Vec<String> = [pill_proto::wire::FILES_AGENT_READS_FEATURE, pill_proto::wire::FILES_REVEAL_FEATURE, pill_proto::wire::FILE_WRITE_FEATURE].iter().map(|f| (*f).to_owned()).collect();
            let inner = &world.nodes.inner;
            let (line, sent) = inner.outbox.line();
            inner.note_and_put(&self.amn, conn, line, Some(Noted { os: None, features: &said, sandbox: false, row: Some(Ok(row)) }));
            assert!(inner.outbox.connected(&self.amn));
            sent
        }

        /// A deliverable on it that `ours` registered: read as whoever reads
        /// it, never more ([`crate::deliverables::reader_for`]).
        fn deliverable(&self) -> pill_proto::Deliverable {
            serde_json::from_value(serde_json::json!({
                "id": "del_01ARZ3NDEKTSV4RRFFQ69G5FAV", "name": "a.md", "media_type": "text/markdown", "scope": "work", "source": { "kind": "node", "node": self.amn, "path": "/srv/site/a.md" },
                "revision_count": 0, "created_at": 1, "updated_at": 1, "created_by": { "kind": "thread", "thread": self.ours }, "rev": 1, "created_rev": 1,
            }))
            .unwrap()
        }

        async fn deliverable_read(&self, world: &World, actor: &Actor) -> Result<Vec<u8>, crate::deliverables::ByteSourceError> {
            use crate::deliverables::DeliverableByteSource;
            crate::deliverables::HubByteSource::new(Arc::downgrade(&world.hub.way)).read_source(actor, &self.deliverable()).await
        }

        async fn read_by_id(&self, world: &World, actor: &Actor) -> Result<serde_json::Value, String> {
            let files = &world.nodes.inner.files;
            files.agent_read(&world.hub.record, Some(&world.hub.way), actor, "files.read_from_node", serde_json::json!({ "node": self.amn, "path": "/srv/site/a.md" })).await
        }

        /// What each way a thread that runs there reads or saves on it says:
        /// a stat, a lease and the history of its files, a file saved into
        /// its folder, a build AppDrop reads there, then its own file by
        /// path, whole and in pieces.
        async fn own_ways(&self, world: &World, thread: &ThreadId) -> [Result<(), String>; 7] {
            let (files, record, way) = (&world.nodes.inner.files, &world.hub.record, Some(world.hub.way.as_ref()));
            let (writes, me) = (files.writes(), Actor::Thread { thread: thread.clone() });
            let args = || pill_proto::node_files::FileStatArgs { path: "a.md".into(), ..Default::default() };
            let history = pill_proto::node_files::FileHistoryArgs { path: "a.md".into(), ..Default::default() };
            [
                writes.stat(record, way, &me, args()).await.map(|_| ()).map_err(|err| err.message),
                writes.acquire_lease(record, way, &me, args()).await.map(|_| ()).map_err(|err| err.message),
                writes.history(record, way, &me, history).await.map(|_| ()).map_err(|err| err.message),
                crate::file_save::prepare(&world.hub.way, files, thread, "a.md").await.map(|_| ()),
                crate::deliverables::thread_reach_for(&world.hub.way, thread, "/srv/site/app.apk").await.map(|(node, _)| assert_eq!(node, self.amn)),
                files.thread_file(record, thread, "a.md", false, 1 << 20).await.map(|_| ()).map_err(|err| err.to_string()),
                files.agent_pieces(record, &me, &crate::registry::Machines::Any, "a.md", None, None).await.map(|_| ()),
            ]
        }
    }

    /// Whether a frame has to do with a file.
    fn of_a_file(frame: &HubFrame) -> bool {
        matches!(
            frame,
            HubFrame::ReadFile(_) | HubFrame::RevealFile(_) | HubFrame::FileStat(_) | HubFrame::FileHistory(_) | HubFrame::FileStage(_) | HubFrame::FileCommit(_) | HubFrame::FileRestore(_) | HubFrame::Integration(_)
        )
    }

    /// No order on a file was sent on `sent`.
    fn asked_nothing(sent: &mut mpsc::Receiver<Out>) {
        while let Ok(out) = sent.try_recv() {
            if let Out::Frame(text) = out {
                let frame: HubFrame = serde_json::from_str(&text).unwrap();
                assert!(!of_a_file(&frame), "asked of it: {text}");
            }
        }
    }

    /// `work` done while the server answers what it is asked on `sent`:
    /// every file there holds `hello`, saved last under lease 4. It takes
    /// what is staged, and is never asked to commit it.
    async fn answering<T>(world: &World, amn: &NodeId, sent: &mut mpsc::Receiver<Out>, work: impl std::future::Future<Output = T>) -> T {
        use pill_proto::node_files::{FileHistoryReply, FileStageReply, FileStatReply, FileVersion};
        use pill_proto::wire::{FileHistoryResult, FilePiece, FileStageResult, FileStagesAborted, FileStatResult};
        const HELD: &str = "hello";
        let files = &world.nodes.inner.files;
        let work = async {
            tokio::pin!(work);
            loop {
                let out = tokio::select! {
                    done = &mut work => return done,
                    out = sent.recv() => out.expect("its line is open"),
                };
                let Out::Frame(text) = out else { continue };
                match serde_json::from_str::<HubFrame>(&text).unwrap() {
                    HubFrame::ReadFile(read) => {
                        let from = (read.offset as usize).min(HELD.len());
                        let to = read.length.map_or(HELD.len(), |most| (from + most as usize).min(HELD.len()));
                        let piece = FilePiece { id: read.id, path: read.path, offset: read.offset, size: HELD.len() as u64, length: (to - from) as u64, text: Some(HELD[from..to].into()), ..FilePiece::default() };
                        files.answered(amn, NodeFrame::FilePiece(piece));
                    }
                    HubFrame::FileStat(order) => {
                        let version = FileVersion { sha256: "e".repeat(64), size: HELD.len() as u64, mtime_ns: 1, exists: true };
                        let reply = FileStatReply { path: order.args.path, version, writable: true, media_type: None, lease_epoch: Some(4) };
                        files.answered(amn, NodeFrame::FileStatResult(FileStatResult { id: order.id, reply: Some(reply), error: None }));
                    }
                    HubFrame::FileHistory(order) => {
                        files.answered(amn, NodeFrame::FileHistoryResult(FileHistoryResult { id: order.id, reply: Some(FileHistoryReply::default()), error: None }));
                    }
                    HubFrame::FileStage(order) => {
                        let received = order.args.offset + crate::pictures::base64_decode(&order.args.base64).unwrap().len() as u64;
                        let reply = FileStageReply { token: "a-token".into(), received, sha256: None };
                        files.answered(amn, NodeFrame::FileStageResult(FileStageResult { id: order.id, reply: Some(reply), error: None }));
                    }
                    HubFrame::FileAbortStages(order) => {
                        files.answered(amn, NodeFrame::FileStagesAborted(FileStagesAborted { id: order.id, aborted: 1, error: None }));
                    }
                    HubFrame::FileCommit(order) => panic!("asked to commit {order:?}"),
                    _ => {}
                }
            }
        };
        tokio::time::timeout(Duration::from_secs(10), work).await.expect("answered in time")
    }

    /// Another project's thread, and one whose row still names a server
    /// that no longer admits its work, reach nothing on it by any read or
    /// save, and are told the same fixed words connected, away, away with
    /// its project not known, or away with nothing noted since the hub
    /// started: never its name, nor that it is away. Its own project's
    /// thread, the member and the hub are told it is away.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_server_is_not_there_to_another_projects_work_connected_away_or_cold() {
        use crate::deliverables::{ByteSourceError, MACHINE_AWAY, MACHINE_GONE};
        const NOT_THERE: &str = "no machine is paired as that";
        let world = World::start("server-walls").await;
        let walled = Walled::start(&world).await;
        walled.cross(&world).await;
        let home = Actor::Thread { thread: thread_made(&world, "Home", serde_json::json!({})).await };
        let files = world.nodes.inner.files.clone();
        let (record, way) = (&world.hub.record, &world.hub.way);
        let as_thread = |thread: &ThreadId| Actor::Thread { thread: thread.clone() };
        let gone = |said: Result<Vec<u8>, ByteSourceError>| assert_eq!(said, Err(ByteSourceError::Unavailable(MACHINE_GONE.into())));
        let mut sent = walled.up(&world, 1).await;
        for state in ["connected", "away", "away, its project not known", "away, nothing noted"] {
            match state {
                "away" => assert!(world.nodes.inner.outbox.take(&walled.amn, 1)),
                "away, its project not known" => files.note_agent_managed(&walled.amn, Some(None)),
                "away, nothing noted" => files.forget_agent_managed(&walled.amn),
                _ => {}
            }
            for thread in [&walled.other, &walled.straddler] {
                gone(walled.deliverable_read(&world, &as_thread(thread)).await);
                assert_eq!(walled.read_by_id(&world, &as_thread(thread)).await, Err(NOT_THERE.to_owned()), "{state}");
            }
            let (gone, not_there) = (Err(MACHINE_GONE.to_owned()), Err(NOT_THERE.to_owned()));
            assert_eq!(walled.own_ways(&world, &walled.straddler).await, [gone.clone(), gone.clone(), gone.clone(), gone.clone(), gone, not_there.clone(), not_there], "{state}");
            // No `output_file` lands on a server, whoever's it is.
            let (theirs, ours) = (files.writes().output_destination(way, &walled.straddler).await, files.writes().output_destination(way, &walled.ours).await);
            assert!(theirs.is_err() && theirs == ours, "{state}: {theirs:?} {ours:?}");
            let by_thread = serde_json::json!({ "thread": walled.ours, "path": "/srv/site/a.md" });
            assert_eq!(files.agent_read(record, Some(way), &home, "files.reveal", by_thread.clone()).await, Err(NOT_THERE.to_owned()), "{state}");
            if state == "connected" {
                continue;
            }

            let away = format!("{SERVER} is away");
            for actor in [as_thread(&walled.ours), Actor::Member { member: world.owner.clone() }, Actor::Hub] {
                assert_eq!(walled.deliverable_read(&world, &actor).await, Err(ByteSourceError::Unavailable(MACHINE_AWAY.into())), "{state}: {actor:?}");
                assert_eq!(walled.read_by_id(&world, &actor).await, Err(away.clone()), "{state}: {actor:?}");
            }
            let fixed = Err(MACHINE_AWAY.to_owned());
            assert_eq!(walled.own_ways(&world, &walled.ours).await, [fixed.clone(), fixed.clone(), fixed.clone(), fixed.clone(), fixed, Err(away.clone()), Err(away)], "{state}");
            let shown = files.agent_read(record, Some(way), &Actor::Hub, "files.reveal", by_thread).await;
            assert_eq!(shown, Err(format!("{SERVER} is offline")), "{state}");
        }
        asked_nothing(&mut sent);

        // A machine of the workspace's not back since the hub started is
        // still said to be away, to any thread.
        let studio = serde_json::json!({ "node": world.node, "path": "/srv/site/a.md" });
        assert!(files.managed_mark(&world.node).is_none(), "the premise: nothing noted");
        assert_eq!(files.agent_read(record, Some(way), &as_thread(&walled.other), "files.read_from_node", studio).await, Err("Studio is away".to_owned()));
        world.end().await;
    }

    /// Its own project's thread reads and saves on a connected server by
    /// every way another's is refused, and the member reads a deliverable
    /// there.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_servers_own_projects_thread_reads_and_saves_on_it() {
        let world = World::start("server-own").await;
        let walled = Walled::start(&world).await;
        let mut sent = walled.up(&world, 1).await;
        for actor in [Actor::Thread { thread: walled.ours.clone() }, Actor::Member { member: world.owner.clone() }, Actor::Hub] {
            let read = answering(&world, &walled.amn, &mut sent, walled.deliverable_read(&world, &actor)).await;
            assert_eq!(read, Ok(b"hello".to_vec()), "{actor:?}");
        }
        // The helper too, until its parent is another project's.
        for thread in [&walled.ours, &walled.straddler] {
            let ways = answering(&world, &walled.amn, &mut sent, walled.own_ways(&world, thread)).await;
            assert_eq!(ways, [Ok(()), Ok(()), Ok(()), Ok(()), Ok(()), Ok(()), Ok(())]);
        }
        world.end().await;
    }

    /// A lease taken while the server admitted a thread's work saves and
    /// restores nothing once it no longer does: looked at again before
    /// either, with nothing asked of the server.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_lease_taken_before_a_thread_left_the_servers_project_saves_nothing_after() {
        let world = World::start("server-lease").await;
        let walled = Walled::start(&world).await;
        let mut sent = walled.up(&world, 1).await;
        let files = world.nodes.inner.files.clone();
        let (record, way, writes) = (&world.hub.record, Some(world.hub.way.as_ref()), files.writes());
        let me = Actor::Thread { thread: walled.straddler.clone() };
        let args = pill_proto::node_files::FileStatArgs { path: "a.md".into(), ..Default::default() };
        let lease = answering(&world, &walled.amn, &mut sent, writes.acquire_lease(record, way, &me, args)).await.expect("its project's still");
        walled.cross(&world).await;
        let saved = writes.commit(record, way, &lease, "a-token", None, None, false).await.unwrap_err();
        let restored = writes.restore(record, way, &lease, "a-snapshot", None, None).await.unwrap_err();
        for refused in [saved, restored] {
            assert_eq!(refused.message, crate::deliverables::MACHINE_GONE);
        }
        asked_nothing(&mut sent);
        world.end().await;
    }

    /// A file being saved into a thread's folder as the thread leaves the
    /// server's project: what was staged is dropped, never committed.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_save_under_way_as_a_thread_leaves_the_servers_project_is_never_committed() {
        use crate::file_save::{prepare, save, SaveError, Source, WholeSaves, WholeTo};
        let world = World::start("server-save").await;
        let walled = Walled::start(&world).await;
        let mut sent = walled.up(&world, 1).await;
        let (way, files, thread) = (&world.hub.way, world.nodes.inner.files.clone(), &walled.straddler);
        let (dest, lease) = answering(&world, &walled.amn, &mut sent, prepare(way, &files, thread, "a.md")).await.expect("its project's still");
        walled.cross(&world).await;
        let mut source = Source::whole(b"new words".to_vec(), WholeSaves::new(1).permit(WholeTo::Save).await.unwrap());
        let saved = answering(&world, &walled.amn, &mut sent, save(way, &files, thread, &dest, &lease, &mut source, None)).await;
        assert_eq!(saved, Err(SaveError::Failed(crate::deliverables::MACHINE_GONE.into())));
        world.end().await;
    }

    /// After a hub restart, with nothing noted of it, a server that is away
    /// is found by its name by no thread it is not for: it reads word for
    /// word as a name no machine has, asked for as a machine's or as a
    /// place's, and never hides a machine of the workspace's that goes by
    /// the same name.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn an_away_servers_name_reads_as_one_no_machine_has() {
        let world = World::start("server-name").await;
        let walled = Walled::start(&world).await;
        walled.cross(&world).await;
        let (files, record, way) = (world.nodes.inner.files.clone(), &world.hub.record, &world.hub.way);
        assert!(files.managed_mark(&walled.amn).is_none() && !world.nodes.inner.outbox.connected(&walled.amn), "the premise: cold");
        let home = Actor::Thread { thread: thread_made(&world, "Home", serde_json::json!({})).await };
        let (other, straddler, ours) = (Actor::Thread { thread: walled.other.clone() }, Actor::Thread { thread: walled.straddler.clone() }, Actor::Thread { thread: walled.ours.clone() });
        const NO_ONES: &str = "Nobody web";
        let place = |name: &str| -> pill_proto::Place {
            serde_json::from_value(serde_json::json!({
                "id": "plc_01JD0000000000000000000001", "name": name, "where": "away", "at_once": 1, "when_full": { "then": "queue" }, "state": "on", "rev": 1, "created_rev": 1
            }))
            .unwrap()
        };
        let by_name = |actor: Actor, tool: &'static str, name: &'static str| {
            let files = files.clone();
            async move { files.agent_read(record, Some(way), &actor, tool, serde_json::json!({ "node": name, "path": "/srv/site/a.md" })).await.unwrap_err() }
        };
        // Two places in the record, away and naming no node, one with the
        // server's name. (Renamed there: a server joins under a name no
        // place has, and a place may be added under it after.)
        let mut places = Vec::new();
        for (n, name) in [SERVER, NO_ONES].into_iter().enumerate() {
            let made = applied(&world, &format!("place-{n}"), "place.add", serde_json::json!({ "name": format!("Spare {n}"), "where": "away", "at_once": 1, "when_full": { "then": "queue" } })).await;
            let Output::Created { row } = made else { panic!("{made:?}") };
            let raw = rusqlite::Connection::open(world.hub.config.record_path()).unwrap();
            raw.busy_timeout(Duration::from_secs(5)).unwrap();
            assert_eq!(raw.execute("UPDATE r_place SET body = json_set(body, '$.name', ?1) WHERE id = ?2", [name, row.id.as_str()]).unwrap(), 1);
            places.push(row.id);
        }
        let revealed = |actor: Actor, place: String| {
            let files = files.clone();
            async move { files.agent_read(record, Some(way), &actor, "files.reveal", serde_json::json!({ "place": place, "path": "/srv/site/a.md" })).await.unwrap_err() }
        };
        // With no machine connected, then with the studio.
        for connected in [false, true] {
            if connected {
                let (line, rx) = world.nodes.inner.outbox.line();
                std::mem::forget(rx);
                files.note_agent_managed(&world.node, None);
                world.nodes.inner.outbox.put(&world.node, 1, line);
            }
            for (actor, tool) in [(&other, "files.read_from_node"), (&straddler, "files.read_from_node"), (&home, "files.reveal")] {
                let (server, no_ones) = (by_name(actor.clone(), tool, SERVER).await, by_name(actor.clone(), tool, NO_ONES).await);
                assert!(server.starts_with(&format!("no machine is paired as {SERVER}; connected: ")), "{server}");
                assert_eq!(server.replace(SERVER, NO_ONES), no_ones, "{tool}, connected: {connected}");
                // As a place's name, in each way a place is looked up.
                let (server, no_ones) = (place(SERVER), place(NO_ONES));
                let said = |found: Result<NodeId, String>| found.map_err(|why| why.replace(SERVER, NO_ONES));
                assert_eq!(said(files.node_resolved(record, actor, None, Some(&server)).await), files.node_resolved(record, actor, None, Some(&no_ones)).await);
                assert_eq!(said(files.node_named_for(record, actor, None, Some(&server)).await), files.node_named_for(record, actor, None, Some(&no_ones)).await);
            }
            // Shown by a place of the server's name: as by one no machine
            // is named after, and never that a server is away.
            let (server, no_ones) = (revealed(home.clone(), places[0].clone()).await, revealed(home.clone(), places[1].clone()).await);
            assert_eq!(server.replace(SERVER, NO_ONES), no_ones, "connected: {connected}");
            assert!(!server.contains("offline") && !server.contains("away"), "{server}");
            assert_eq!(revealed(Actor::Hub, places[0].clone()).await, format!("{SERVER} is offline"), "the premise: it is found by that name");
            // Its own project's thread, and the hub, are told it is away.
            for actor in [&ours, &Actor::Hub] {
                assert_eq!(by_name(actor.clone(), "files.read_from_node", SERVER).await, format!("{SERVER} is away"));
            }
        }

        // A machine of the workspace's by the same name is the one found.
        let id = walled.amn.clone();
        let server = record.read(move |store| store.find::<pill_proto::Node>(id.as_str())).await.unwrap().unwrap();
        let studio = pill_proto::Node { id: world.node.clone(), agent_managed: None, ..server.clone() };
        world.hub.keys.mirror(&[server, studio], &[]);
        assert_eq!(files.node_resolved(record, &other, Some(SERVER), None).await, Ok(world.node.clone()));
        world.end().await;
    }

    /// A thread the hub still notes on a server that no longer takes its
    /// work (it moved before the hub let go of one) reads no diff there and
    /// hands no branch off: it is told, as anyone who asks for its diff is,
    /// that it is on no machine, connected or away, never which, and the
    /// server is asked nothing. Nor does another project's thread read the
    /// diff of one that does run there. Its own project's is read, and told
    /// it is away. The member's app asks for one as the tool does.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_thread_noted_on_a_server_it_left_reads_no_diff_and_hands_off_no_branch_there() {
        use crate::transcripts::Meta;
        use pill_proto::wire::{ChangesFrame, GitBundleExported};
        let world = World::start("server-stale-view").await;
        let walled = Walled::start(&world).await;
        walled.cross(&world).await;
        for thread in [&walled.ours, &walled.other, &walled.straddler] {
            world.hub.transcripts.set(thread, Meta::Node(walled.amn.clone()));
        }
        let (record, way, files) = (&world.hub.record, &world.hub.way, world.nodes.inner.files.clone());
        let as_thread = |thread: &ThreadId| Actor::Thread { thread: thread.clone() };
        let me = Actor::Member { member: world.owner.clone() };
        let changes = |actor: Actor, of: &ThreadId| {
            let args = serde_json::json!({ "thread": of });
            async move {
                let with = crate::registry::ReadWith { now: crate::now_ms(), transcripts: None, past: None, places: None, way: Some(way), stores: None, decider: None, outbox: None, shown: pill_proto::Shown::Unsaid };
                crate::reads::read(record, &with, &actor, "thread.changes", args).await
            }
        };
        let app = crate::clients::needs(record.clone(), world.hub.transcripts.clone(), world.hub.keys.clone(), way.clone(), files.clone(), Arc::new(crate::setup::Setup::with_forges(Vec::new())), world.hub.usage.clone(), 16).rows;
        let in_app = |of: &ThreadId| {
            let wanted = pill_proto::client::Wanted::Changes { thread: of.clone(), scope: Default::default(), base: None, turn_seq: None };
            let asked = app.ask(world.owner.clone(), 1, wanted);
            async move {
                match asked.await? {
                    pill_proto::client::FeedFrame::Changes(got) => Ok(got.branch),
                    other => panic!("{other:?}"),
                }
            }
        };
        let publish = |thread: &ThreadId| {
            let thread = thread.clone();
            async move { crate::git_handoff::call(way, &thread, "branch_publish", &serde_json::json!({})).await.1 }
        };
        let on_none = |thread: &ThreadId| format!("thread {thread} is on no machine yet");

        let mut sent = walled.up(&world, 1).await;
        files.note_features(&walled.amn, &[pill_proto::wire::GIT_HANDOFF_FEATURE.to_owned()], false);
        for connected in [true, false] {
            if !connected {
                assert!(world.nodes.inner.outbox.take(&walled.amn, 1));
            }
            for left in [&walled.other, &walled.straddler] {
                for actor in [as_thread(left), me.clone()] {
                    assert_eq!(changes(actor.clone(), left).await, Err(on_none(left)), "connected: {connected}, {actor:?}");
                }
                assert_eq!(in_app(left).await, Err(on_none(left)), "connected: {connected}");
                assert_eq!(publish(left).await, Some(format!("{}: send it a message first", on_none(left))), "connected: {connected}");
            }
            // One that does run there, asked of by another project's thread.
            assert_eq!(changes(as_thread(&walled.other), &walled.ours).await, Err(on_none(&walled.ours)), "connected: {connected}");
            while let Ok(out) = sent.try_recv() {
                if let Out::Frame(text) = out {
                    let frame: HubFrame = serde_json::from_str(&text).unwrap();
                    assert!(!matches!(frame, HubFrame::ReadChanges(_) | HubFrame::GitBundleExport(_)), "asked of it: {text}");
                }
            }
            if !connected {
                let away = changes(as_thread(&walled.ours), &walled.ours).await.unwrap_err();
                assert_eq!(away, crate::files::MACHINE_WENT_AWAY, "its own is told as ever");
                assert_eq!(in_app(&walled.ours).await, Err(crate::files::MACHINE_WENT_AWAY.to_owned()), "and in the app");
                let old = publish(&walled.ours).await.unwrap();
                assert!(old.starts_with(&format!("{SERVER} is away or runs")), "{old}");
                continue;
            }
            // Its own project's thread, and the member of it: read there.
            let answers = async {
                let (own, members, published) = (changes(as_thread(&walled.ours), &walled.ours).await, changes(me.clone(), &walled.ours).await, publish(&walled.ours).await);
                assert_eq!(in_app(&walled.ours).await, Ok(Some("site".to_owned())));
                (own.unwrap(), members.unwrap(), published.unwrap())
            };
            tokio::pin!(answers);
            let (own, members, published) = tokio::time::timeout(Duration::from_secs(20), async {
                loop {
                    let out = tokio::select! {
                        done = &mut answers => return done,
                        out = sent.recv() => out.expect("its line is open"),
                    };
                    let Out::Frame(text) = out else { continue };
                    match serde_json::from_str::<HubFrame>(&text).unwrap() {
                        HubFrame::ReadChanges(read) => files.answered(&walled.amn, NodeFrame::Changes(ChangesFrame { branch: Some("site".into()), ..ChangesFrame::to(read.id, read.thread) })),
                        HubFrame::GitBundleExport(order) => files.answered(&walled.amn, NodeFrame::GitBundleExported(GitBundleExported { id: order.id, error: Some("nothing to hand off".into()), ..Default::default() })),
                        _ => {}
                    }
                }
            })
            .await
            .expect("answered in time");
            assert_eq!((own["branch"].as_str(), members["branch"].as_str()), (Some("site"), Some("site")));
            assert!(published.contains("nothing to hand off"), "asked of the server: {published}");
        }
        world.end().await;
    }

    /// A rewind's preview for a thread noted on a server it left says it is
    /// on no machine, the server asked nothing. Where the record cannot say
    /// whether the server takes its work, the preview fails, as the rewind
    /// itself does: it never says there are no files to put back.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_rewinds_preview_fails_where_the_record_cannot_say_whether_a_server_takes_the_thread() {
        use pill_proto::transcript::{EntryBody, MessageFrom};
        use pill_proto::wire::{EntryFrame, TurnMark, TurnOutcome};
        let world = World::start("server-preview").await;
        let walled = Walled::start(&world).await;
        let (thread, transcripts) = (&walled.other, &world.hub.transcripts);
        let entry = EntryBody::Message { from: MessageFrom::Member { member: world.owner.clone() }, text: "First".into(), mentions: Vec::new(), files: Vec::new(), via: None, in_app: true, via_from: None, sender_name: None, attached: None };
        let pieces = [
            (Some(entry), None),
            (None, Some(TurnMark::Started { harness: None, model: None, member: false, grant: None, turn_id: None })),
            (None, Some(TurnMark::Ended { outcome: TurnOutcome::Completed, error: None, how: None, grant: None, prompt_persisted: false, turn_id: None })),
        ];
        for (seq, (entry, turn)) in (1..).zip(pieces) {
            let piece = EntryFrame { thread: thread.clone(), seq, at: 1_000, block: seq, open: false, entry, detail: None, turn, ask: None, retract: false };
            let _ = transcripts.take(&walled.amn, &piece);
            transcripts.write(&walled.amn, piece).await;
        }
        // Heard by the runner first, which lets go of the server as it hears
        // of a turn begun there: noted on it only after.
        transcripts.flush().await;
        world.hub.settle().await;
        transcripts.set(thread, crate::transcripts::Meta::Node(walled.amn.clone()));
        transcripts.flush().await;
        let noted = || transcripts.view(thread).and_then(|view| view.runner());
        let mut sent = walled.up(&world, 1).await;
        let preview = || async {
            let with = crate::registry::ReadWith { now: crate::now_ms(), transcripts: None, past: None, places: None, way: Some(&world.hub.way), stores: None, decider: None, outbox: None, shown: pill_proto::Shown::Unsaid };
            crate::reads::read(&world.hub.record, &with, &Actor::Member { member: world.owner.clone() }, "thread.rewind_preview", serde_json::json!({ "thread": thread, "message_seq": 1 })).await
        };
        assert_eq!(preview().await.unwrap()["restore_unavailable"], "no_machine");

        let raw = rusqlite::Connection::open(world.hub.config.record_path()).unwrap();
        raw.busy_timeout(Duration::from_secs(5)).unwrap();
        raw.execute_batch("ALTER TABLE r_node RENAME TO r_node_away").unwrap();
        let failed = preview().await;
        raw.execute_batch("ALTER TABLE r_node_away RENAME TO r_node").unwrap();
        assert_eq!(noted().as_ref(), Some(&walled.amn), "the premise: still noted on the server");
        let why = failed.unwrap_err();
        assert!(why.contains("r_node") && !why.contains("no machine"), "{why}");
        assert_eq!(preview().await.unwrap()["restore_unavailable"], "no_machine", "read again, it answers");
        while let Ok(out) = sent.try_recv() {
            if let Out::Frame(text) = out {
                assert!(!matches!(serde_json::from_str(&text).unwrap(), HubFrame::ReadRewind(_)), "asked of it: {text}");
            }
        }
        world.end().await;
    }

    /// `deliverable_inspect` of a file on a server, through the tool: one a
    /// thread registered is read with the caller's own reach, so its
    /// project's thread reads it and one the server no longer admits is
    /// told that machine is not paired. One the member registered is his to
    /// share: whoever sees it reads it
    /// ([`crate::deliverables::reader_for`]).
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_threads_deliverable_on_a_server_is_inspected_with_its_readers_own_reach() {
        let world = World::start("server-inspect").await;
        let walled = Walled::start(&world).await;
        walled.cross(&world).await;
        let register = |by: Actor, name: &'static str| {
            let args = serde_json::json!({ "project": walled.shop, "name": name, "media_type": "text/markdown", "source": { "kind": "node", "node": walled.amn, "path": format!("/srv/site/{name}") } });
            let command: Command = serde_json::from_value(serde_json::json!({ "name": "deliverable.register", "args": args })).unwrap();
            let record = &world.hub.record;
            async move {
                match record.apply(Envelope::new(format!("register-{name}"), by, command)).await.unwrap().output {
                    Output::Deliverable { deliverable: pill_proto::DeliverableOut::Registered { deliverable, .. } } => deliverable,
                    other => panic!("{other:?}"),
                }
            }
        };
        let threads = register(Actor::Thread { thread: walled.ours.clone() }, "ours.md").await;
        let members = register(Actor::Member { member: world.owner.clone() }, "shared.md").await;
        let mut sent = walled.up(&world, 1).await;
        let inspect = |thread: &ThreadId, deliverable: &pill_proto::DeliverableId| {
            let (tools, thread, args) = (world.hub.tools.clone(), thread.clone(), serde_json::json!({ "deliverable": deliverable }));
            async move { Box::pin(tools.call_as_thread(&thread, &format!("inspect-{thread}-{}", args["deliverable"]), "deliverable_inspect", args)).await }
        };
        for (thread, deliverable) in [(&walled.ours, &threads), (&walled.straddler, &members)] {
            let (said, refused) = answering(&world, &walled.amn, &mut sent, inspect(thread, deliverable)).await;
            assert_eq!(refused, None);
            assert_eq!(serde_json::from_str::<serde_json::Value>(&said).unwrap()["sha256"], pill_proto::sha256_hex(b"hello"), "{said}");
        }
        let (said, refused) = answering(&world, &walled.amn, &mut sent, inspect(&walled.straddler, &threads)).await;
        let refused = refused.unwrap_or_else(|| panic!("read: {said}"));
        assert!(refused.contains(crate::deliverables::MACHINE_GONE) && !refused.contains(SERVER), "{refused}");
        world.end().await;
    }

    /// A contact's conversation is told a server is not there, connected or
    /// away, whichever project it is of.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_contacts_conversation_reaches_no_server() {
        use crate::deliverables::{ByteSourceError, MACHINE_GONE};
        use pill_proto::command::{ChannelAdd, ChannelReceived, PluginInstall};
        use pill_proto::{AccessChoice, AssistantRequest, ChannelAddress, ContactApprove, Place, PluginOffers, PluginPermissions, PluginSource, RunsAt, Thread, Tier};
        let world = World::start("server-contact").await;
        let walled = Walled::start(&world).await;
        let (record, me) = (&world.hub.record, Actor::Member { member: world.owner.clone() });
        let phone = |number: &str| ChannelAddress { kind: "phone".into(), address: number.into() };
        let plugin = PluginInstall {
            id: "dev.pill.sendblue".into(),
            name: "iMessage".into(),
            version: "1.0.0".into(),
            kind: "channel".into(),
            manifest_hash: "sha256:1".into(),
            source: PluginSource::BuiltIn,
            package: "/hub/plugins/dev.pill.sendblue".into(),
            permissions: PluginPermissions::default(),
            offers: PluginOffers { audience: pill_proto::Audience::Groups, addresses: vec!["phone".into(), "group_id".into()], ..PluginOffers::default() },
        };
        record.hub("contact-plugin", Command::HubPluginBuiltIn(plugin)).await.unwrap();
        let line = ChannelAdd { name: "imessage".into(), plugin: Some("dev.pill.sendblue".into()), assistant: true, member_address: Some(phone("+15550100")), ..ChannelAdd::default() };
        record.apply(Envelope::new("contact-line", me.clone(), Command::ChannelAdd(line))).await.unwrap();
        record.hub("contact-hi", Command::HubChannelReceived(ChannelReceived::text("imessage", phone("+15550111"), "hi it's Maya", 1))).await.unwrap();
        let studio = world.node.clone();
        let (request, place) = record
            .read(move |store| {
                let request = store.all::<AssistantRequest>()?.into_iter().find(|asked| asked.from.address == "+15550111").expect("her request").id;
                Ok((request, store.all::<Place>()?.into_iter().find(|place| place.node.as_ref() == Some(&studio)).expect("the studio's place").id))
            })
            .await
            .unwrap();
        let approve = ContactApprove { request, access: AccessChoice::preset(Tier::Trusted), runs_at: Some(RunsAt::Place(place)), name: Some("Maya".into()), contact: None, confirm_preapproval: false, preapproval: None, messages: Vec::new(), change_access: false };
        record.apply(Envelope::new("contact-approve", me, Command::AssistantContactApprove(approve))).await.unwrap();
        let talk = record.read(|store| Ok(store.all::<Thread>()?.into_iter().find(Thread::contact_conversation).expect("her conversation").id)).await.unwrap();
        let maya = Actor::Thread { thread: talk.clone() };

        let files = &world.nodes.inner.files;
        let mut sent = walled.up(&world, 1).await;
        for connected in [true, false] {
            if !connected {
                assert!(world.nodes.inner.outbox.take(&walled.amn, 1));
            }
            assert_eq!(files.reachable_for(record, &maya, &walled.amn).await, Err(MACHINE_GONE), "connected: {connected}");
            // Nor is anything asked there for her conversation, should the
            // hub note it on the server.
            assert!(crate::runner::server_refuses(record, &talk, &walled.amn).await, "connected: {connected}");
            assert!(!crate::runner::server_refuses(record, &talk, &world.node).await, "a machine is no server");
            world.hub.transcripts.set(&talk, crate::transcripts::Meta::Node(walled.amn.clone()));
            let with = crate::registry::ReadWith { now: crate::now_ms(), transcripts: None, past: None, places: None, way: Some(&world.hub.way), stores: None, decider: None, outbox: None, shown: pill_proto::Shown::Unsaid };
            let changes = crate::reads::read(record, &with, &Actor::Member { member: world.owner.clone() }, "thread.changes", serde_json::json!({ "thread": talk })).await;
            assert_eq!(changes, Err(format!("thread {talk} is on no machine yet")), "connected: {connected}");
            assert!(matches!(walled.deliverable_read(&world, &maya).await, Err(ByteSourceError::Refused(_))), "connected: {connected}");
        }
        asked_nothing(&mut sent);
        world.end().await;
    }

    /// A thread in an Isolated VM opens no file on a machine for a public
    /// download link, and reads no deliverable whose file is on one: its
    /// VM's own host, named or through its project's folders, neither.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_thread_in_a_vm_links_and_opens_no_machines_file() {
        use crate::deliverables::{ByteSourceError, DeliverableByteSource};
        let world = World::start("vm-links-nothing").await;
        let (_, inside) = project_with_thread(&world, "Inside").await;
        let Actor::Thread { thread } = &inside else { unreachable!() };
        let report = pill_proto::vm::VmReport { available: true, ..Default::default() };
        world.hub.record.hub("vm-report", Command::HubNodeVmReported(pill_proto::command::NodeVmReported { node: world.node.clone(), report })).await.unwrap();
        let to = pill_proto::command::ThreadSetTarget { thread: thread.clone(), target: Some(format!("vm:{}", world.node).parse().unwrap()), continue_with: None };
        world.hub.record.apply(Envelope::new("into-the-vm", Actor::Member { member: world.owner.clone() }, Command::ThreadSetTarget(to))).await.unwrap();

        let files = world.nodes.files();
        for named in [Some(world.node.as_str()), None] {
            let linked = files.agent_pieces(&world.hub.record, &inside, &crate::registry::Machines::Any, "/Users/me/.aws/credentials", named, None).await.map(|(_, size)| size);
            assert_eq!(linked, Err(crate::files::VM_READS_NO_MACHINE.to_owned()), "{named:?}");
        }
        let deliverable: pill_proto::Deliverable = serde_json::from_value(serde_json::json!({
            "id": "del_01ARZ3NDEKTSV4RRFFQ69G5FAV", "name": "a.md", "media_type": "text/markdown", "scope": "work", "source": { "kind": "node", "node": world.node, "path": "/srv/site/a.md" },
            "revision_count": 0, "created_at": 1, "updated_at": 1, "created_by": { "kind": "thread", "thread": thread }, "rev": 1, "created_rev": 1,
        }))
        .unwrap();
        let read = crate::deliverables::HubByteSource::new(Arc::downgrade(&world.hub.way)).read_source(&inside, &deliverable).await;
        assert!(matches!(&read, Err(ByteSourceError::Refused(why)) if why == crate::files::VM_READS_NO_MACHINE), "{read:?}");
        world.end().await;
    }

    /// Only a node known to be a machine lists a harness's models for the
    /// workspace: never a server, nor one nothing is noted of (its welcome
    /// turned away).
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn only_a_known_machine_lists_models() {
        let world = World::start("models-marked").await;
        let (inner, node) = (&world.nodes.inner, &world.node);
        let listed = || pill_proto::wire::HarnessModelsFrame {
            harness: "muse".into(),
            models: vec![pill_proto::wire::DiscoveredHarnessModel { id: "muse-wonder-1.0".into(), ..Default::default() }],
            at: 0,
        };
        let kept = || inner.harness_models.state.lock().unwrap().lists.get("muse").is_some_and(|lists| lists.contains_key(node.as_str()));
        inner.harness_models_listed(node, listed());
        assert!(!kept(), "nothing noted of it");
        let shop: pill_proto::ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
        for server in [Some(shop), None] {
            inner.files.note_agent_managed(node, Some(server));
            inner.harness_models_listed(node, listed());
            assert!(!kept(), "a server");
        }
        inner.files.note_agent_managed(node, None);
        inner.harness_models_listed(node, listed());
        assert!(kept(), "a machine");
        world.end().await;
    }

    /// A machine's frames are read until its connection ends, a moment after
    /// its access is taken away, and it is still known as a machine then: a
    /// list among them is let be.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_list_read_after_its_machine_was_revoked_is_let_be() {
        let world = World::start("models-late").await;
        let (inner, node) = (&world.nodes.inner, &world.node);
        let listed = || pill_proto::wire::HarnessModelsFrame {
            harness: "muse".into(),
            models: vec![pill_proto::wire::DiscoveredHarnessModel { id: "muse-wonder-1.0".into(), ..Default::default() }],
            at: 0,
        };
        let kept = || inner.harness_models.state.lock().unwrap().lists.get("muse").is_some_and(|lists| lists.contains_key(node.as_str()));
        inner.files.note_agent_managed(node, None);
        inner.harness_models_listed(node, listed());
        assert!(kept(), "a machine");
        let revoke = Command::NodeRevoke(pill_proto::command::OnNode { node: node.clone() });
        world.hub.record.apply(Envelope::new("revoke", Actor::Member { member: world.owner.clone() }, revoke)).await.unwrap();
        world.nodes.forget_seen(node);
        assert!(!kept(), "its access was taken away");
        assert!(inner.files.is_marked_machine(node), "its connection has not ended yet");
        inner.harness_models_listed(node, listed());
        assert!(!kept(), "a late list");
        world.end().await;
    }
}
