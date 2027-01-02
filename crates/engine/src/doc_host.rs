//! DocHost — per-chat `SessionDoc` handles: snapshot persistence (debounced), edge room
//! sync (offline-tolerant), and the HOST-ONLY durable command executor.
//!
//! Pragmatic port of zeron's `session-docs.ts` + the `main.ts` executor (spec:
//! feature-inventory §3.3, ARCHITECTURE §2 "command plane"):
//! - the doc IS the outbox: commands and user entries commit locally and sync whenever a
//!   room connection exists; the engine is fully functional with sync disabled;
//! - on every doc change (local commit or remote import) the handle re-emits the joined
//!   transcript to watchers, drains pending commands, and schedules a snapshot save;
//! - command drain: evaluate via `evaluate_command` (with the DocsStore processed
//!   ledger), mark processed BEFORE execute, execute through the sessions engine, then
//!   write the outcome status back into the doc as the sole outcome writer.
//!
//! Chat ownership is gated on the workspace doc (`chats[chat_id].deviceId`), with
//! claim-on-first-command for unknown chats. Queueing a command for a chat hosted on
//! another device POSTs a durable nudge to that device's room (§7 cold-chat delivery);
//! the host's relay receives it and warm-opens the doc, which drains the queue.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError, Weak};

use base64::Engine as _;
use serde::Serialize;
use sha2::{Digest as _, Sha256};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use zeron_doc::{
    CommandBasedOn, CommandDisposition, DocError, EvaluationContext,
    MessagePart, MessageRole, MessageStatus, QueueDeliveryGate, QueuedMessage, QueuedRowKey,
    SessionCommandEntry, SessionCommandKind, SessionCommandPayload, SessionCommandStatus, SessionDoc, SessionMessageEntry,
    SubagentStatus,
    evaluate_command,
};
use zeron_proto::{ConversationSourceContext, HarnessId, UserInputAnswer, UserInputQuestion};
use zeron_sync::DocsStore;

use crate::chat2_checkpoint::{CheckpointPost, chat2_checkpoint_parts, post_chat2_checkpoint};
use crate::http_error::describe_http_error;
use crate::project_actions::{
    ProjectActionSetupHandoff, ProjectActionsStore, launch_project_setup_action,
};
use crate::sessions::{Message, SendId, SentBy, SessionsEngine, SteerLiveness, SteerOutcome};
use crate::workspace_host::WorkspaceHost;
use crate::{EngineError, Terminals, new_id, now_ms};

/// Debounce window for local snapshot saves after a doc change.
const SNAPSHOT_DEBOUNCE_MS: u64 = 1_000;
/// The largest checkpoint a chat room takes, in parts past one request's most
/// (`MAX_STAGED_CHECKPOINT_BYTES` in the edge).
const ROOM_CHECKPOINT_LIMIT: usize = 256 * 1024 * 1024;

fn checkpoint_fits(bytes: usize) -> bool {
    bytes <= ROOM_CHECKPOINT_LIMIT
}

/// An edit client renews every 20s. Sixty seconds tolerates two missed
/// heartbeats without turning a vanished client into an invisible permanent
/// lock. Expiry fails closed into ReviewRequired rather than releasing.
pub const QUEUE_EDIT_LEASE_MS: i64 = 60_000;

/// A Cloud machine woken on the person's say-so takes a while to boot and read
/// its chat: a waiting message whose clock runs out within this long goes
/// again with a fresh one rather than expire on the way.
const WAKE_BOOT_MARGIN_MS: i64 = 60 * 60 * 1000;

/// Warm-doc LRU: how many unwatched, run-less docs stay fully open. Everything
/// beyond this (and beyond [`zeron_doc::DOC_LRU_BYTE_BUDGET`]) is evicted
/// oldest-access-first — reopening from the SQLite snapshot measured within
/// ~11ms of a warm doc, so the cap trades no perceptible open latency.
const WARM_DOC_CAP: usize = 12;

/// No eviction pass runs ([`DocHostInner::eviction`]).
const EVICT_IDLE: u8 = 0;
/// One runs, and no ask came since it started.
const EVICT_RUNNING: u8 = 1;
/// One runs, and was asked for again since it started: one more after it.
const EVICT_AGAIN: u8 = 2;

/// What a test runs on an eviction candidate between its pending-commands
/// read and its removal.
#[cfg(test)]
type EvictionHook = Box<dyn Fn(&Arc<ChatDocHandle>) + Send + Sync>;
/// Called by the sync scheduler around its tick's last eviction pass: with
/// `false` just before it, `true` just after.
#[cfg(test)]
type TickEvictionHook = Box<dyn Fn(&DocHost, bool) + Send + Sync>;
/// Where a Stop and the prompt it cancels can cross, or a row on its way and
/// a send under its id, for a test to have the other come just then.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CancelSeam {
    /// A command has executed, and nothing yet says so.
    Executed,
    /// A Stop has found a prompt pending and not yet marked it.
    FoundPending,
    /// It has marked what was still on its way, and not yet looked again.
    Marked,
    /// A row is out of the queue, and its message not yet written.
    Delivering,
    /// The request it was held with is taken too, and it is not yet handed on.
    Unheld,
    /// A command's message has a new id, and is not yet dispatched.
    Renamed,
    /// An agent's message may go under its id, and is not yet written.
    Allowed,
    /// A prompt is not yet handed on, and its write to the transcript is
    /// behind it: made, failed, or left for later (a steer's with no message
    /// id, or while an agent update is pending).
    Written,
    /// A prompt is about to look whether its id is free.
    Claiming,
    /// It has looked, and not yet let go of the lock it looked under.
    Looked,
    /// A relayed prompt has its turn, and has not yet looked for its row.
    Relayed,
    /// A send has been taken, and has not yet thawed the queue.
    Thawing,
}
#[cfg(test)]
type CancelSeamHook = Arc<dyn Fn(CancelSeam) + Send + Sync>;

/// Resident-memory estimate per compressed snapshot byte. Loro snapshots are
/// columnar+compressed; the in-memory doc plus mirror runs well above the blob
/// size. A rough multiplier is enough here — the budget is a safety ceiling,
/// the count cap does the day-to-day work.
const RESIDENT_BYTES_PER_SNAPSHOT_BYTE: usize = 6;

/// Floor per open doc (room socket buffers, tasks) regardless of content size.
const DOC_RESIDENT_FLOOR_BYTES: usize = 512 * 1024;

/// Connection reuse grace is independent of document eviction. Caller-owned
/// handles and explicit writers protect the open-to-subscribe handoff.
const SYNC_IDLE_MS: i64 = 10_000;
/// How long a just-focused doc with an unserved focus stays out of LRU
/// eviction ([`ChatDocHandle::focus_pending`]). Bounded, so a focus that is
/// never admitted (or never watched) cannot pin a doc for good.
const FOCUS_RESIDENT_GRACE_MS: i64 = 10_000;
const SYNC_QUANTUM_MS: i64 = 30_000;
const ACTIVE_SYNC_CAP: usize = 28;
const SYNC_ADMISSION_BATCH: usize = 4;
/// The least time between two sync dispatcher passes, and the retry delay
/// while a pass leaves work in flight.
const SYNC_PASS_SPACING: std::time::Duration = std::time::Duration::from_millis(100);
const SYNC_CATCH_UP_QUANTUM_MS: i64 = 300_000;
/// How long a connection with nothing else to do stays open for its wake to
/// become durable. Closing it any sooner only has the wake join again.
const WAKE_RECEIPT_HOLD_MS: i64 = 10_000;
/// The wait after sync work fails, doubled by each failure in a row.
const SYNC_RETRY_MIN: std::time::Duration = std::time::Duration::from_millis(200);
const SYNC_RETRY_MAX: std::time::Duration = std::time::Duration::from_secs(30);
/// A quiesce for a Cloud sleep the stop never followed lifts after this.
const QUIESCE_LEASE: std::time::Duration = std::time::Duration::from_secs(180);

#[cfg(test)]
thread_local! {
    /// How many resident estimates this thread has read ([`ChatDocHandle::resident_estimate`]).
    static RESIDENT_ESTIMATES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

// All live-transport scenarios share the process budget, including tests in
// sibling modules. Hold through shutdown so one fixture cannot rotate another.
#[cfg(test)]
static SYNC_TEST_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SyncAdmission {
    Join,
    Seed,
}

/// Sync work that failed, by chat, and when the dispatcher tries it again.
/// Without the wait, work that never succeeds (a chat that can't be read, a
/// wake that can't become durable) ran, and logged, on every pass.
#[derive(Default)]
struct SyncRetries(HashMap<String, SyncRetry>);

struct SyncRetry {
    until: tokio::time::Instant,
    wait: std::time::Duration,
    /// `until` still has to wake the dispatcher.
    armed: bool,
    /// The wake that failed to become durable. A newer one doesn't wait.
    wake: Option<i64>,
    failed_at: i64,
}

impl SyncRetries {
    /// The key for the disk scan's own read: no chat has an empty id.
    const DISK_SCAN: &str = "";

    fn failed(&mut self, id: &str, wake: Option<i64>) {
        let wait = self
            .0
            .get(id)
            .filter(|last| last.wake == wake)
            .map_or(SYNC_RETRY_MIN, |last| (last.wait * 2).min(SYNC_RETRY_MAX));
        let retry = SyncRetry {
            until: tokio::time::Instant::now() + wait,
            wait,
            armed: true,
            wake,
            failed_at: now_ms(),
        };
        self.0.insert(id.to_string(), retry);
    }

    fn succeeded(&mut self, id: &str) {
        self.0.remove(id);
    }

    /// Whether this work still waits in the pass at `now`. What the next pass
    /// would try goes along with this one: chats that failed together retry
    /// together, not in a pass each. Someone asking for the chat
    /// since it failed (`handle`, if it has a sync request) ends the wait.
    fn holds(
        &self,
        id: &str,
        wake: Option<i64>,
        handle: Option<&ChatDocHandle>,
        now: tokio::time::Instant,
    ) -> bool {
        self.0.get(id).is_some_and(|retry| {
            retry.wake == wake
                && retry.until > now + SYNC_PASS_SPACING
                && !handle.is_some_and(|h| h.last_access.load(Ordering::Relaxed) > retry.failed_at)
        })
    }

    /// When the dispatcher must run next for a retry.
    fn next(&self) -> Option<tokio::time::Instant> {
        self.0.values().filter(|retry| retry.armed).map(|retry| retry.until).min()
    }

    /// Whether any wait has ended ([`Self::holds`]) since the last call. An entry outlives its
    /// wait, so a retry that fails too waits longer, but not for good: its
    /// work may be gone (the chat deleted, the wake retired elsewhere).
    fn take_due(&mut self, now: tokio::time::Instant) -> bool {
        self.0.retain(|_, retry| retry.armed || now < retry.until + SYNC_RETRY_MAX * 10);
        let mut due = false;
        for retry in self.0.values_mut().filter(|retry| retry.armed && retry.until <= now + SYNC_PASS_SPACING) {
            retry.armed = false;
            due = true;
        }
        due
    }
}

/// Queued-attachment transfer pacing: chunk pushes are bounded per call (a
/// stalled-but-open relay link never fails on its own) and a timeout marks
/// the link suspect; attempts retry on this backoff, cut short by the online
/// bus / system wake.
const TRANSFER_CHUNK_B64: usize = 60_000;
const TRANSFER_CHUNK_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);
const TRANSFER_COMMIT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);
const TRANSFER_BACKOFF_BASE: std::time::Duration = std::time::Duration::from_secs(2);
const TRANSFER_BACKOFF_CAP: std::time::Duration = std::time::Duration::from_secs(30);
/// A command whose attachment bytes are still in transit waits at most this
/// long before the drain rejects it loudly (and the transfer task gives up on
/// the same clock) — a chat must never wedge behind bytes that aren't coming.
/// Bytes safely in the edge's store ARE coming: a Cloud host checks there
/// before this cap applies (doc_host_attachments.rs), however long it slept.
const ATTACHMENT_WAIT_MAX: std::time::Duration = std::time::Duration::from_secs(15 * 60);
const ATTACHMENT_WAIT_MAX_MS: i64 = ATTACHMENT_WAIT_MAX.as_millis() as i64;
/// Re-check cadence while a chat's queue is deferred on in-transit bytes
/// (the happy path is event-driven — UploadCommit kicks the drain — this
/// timer only covers the give-up transition and missed kicks).
const ATTACHMENT_WAIT_RECHECK: std::time::Duration = std::time::Duration::from_secs(30);

/// Transfer attempt outcome: transient failures retry (the link may heal),
/// permanent ones stop (the host actively refused, or the bytes are gone).
enum TransferError {
    Transient(String),
    Permanent(String),
}

/// Peer-relay delivery fallback pacing (`spawn_command_delivery`): the grace
/// the normal rows→edge path gets before the relay road opens, the poll while
/// waiting, the relay retry curve, its per-call deadline, and the give-up cap
/// (the command stays durably queued in the doc regardless).
const ROWS_GRACE: std::time::Duration = std::time::Duration::from_secs(10);
const ROWS_POLL: std::time::Duration = std::time::Duration::from_secs(1);
const RELAY_BACKOFF_BASE: std::time::Duration = std::time::Duration::from_secs(5);
const RELAY_BACKOFF_CAP: std::time::Duration = std::time::Duration::from_secs(30);
const RELAY_CALL_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20);
const RELAY_GIVE_UP: std::time::Duration = std::time::Duration::from_secs(15 * 60);
/// Hosts below this stamped engine version don't serve `RelayCommand`.
const RELAY_MIN_VERSION: (u64, u64, u64) = (0, 2, 12);

/// Edge connection config. The bearer is a **provider**, never a snapshot:
/// every room (re)connect and HTTP request re-reads it, so WorkOS access-token
/// refreshes (~1h expiry) take effect without an engine restart. Dev bearers
/// (which never expire) ride the same seam as a [`zeron_rpc::StaticToken`].
#[derive(Clone)]
pub struct EdgeConfig {
    /// Edge base URL (`http(s)://…`); rewritten to `ws(s)` for the room socket.
    pub url: String,
    /// Fresh-bearer provider (the relay's `TokenSource`), consulted per
    /// connect/request. Temporary failures preserve the signed-in session.
    pub token: Arc<dyn zeron_rpc::TokenSource>,
    /// This engine's device id, carried on room dials (`&device=`) so the
    /// edge can attribute sockets in logs. Debugging the 2026-08-04 deaf
    /// socket meant reverse-engineering devices from rotating IPv6 privacy
    /// addresses; never again. Empty = omitted (tests).
    pub device_id: String,
}

impl std::fmt::Debug for EdgeConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EdgeConfig")
            .field("url", &self.url)
            .field("token", &"<provider>")
            .finish()
    }
}

impl EdgeConfig {
    pub fn new(url: impl Into<String>, token: Arc<dyn zeron_rpc::TokenSource>) -> Self {
        Self {
            url: url.into(),
            token,
            device_id: String::new(),
        }
    }

    /// Attribute this engine's room sockets in edge logs.
    pub fn with_device(mut self, device_id: impl Into<String>) -> Self {
        self.device_id = device_id.into();
        self
    }

    /// Fixed bearer — dev mode and tests, where tokens never expire.
    pub fn with_static_token(url: impl Into<String>, token: impl Into<String>) -> Self {
        Self::new(url, Arc::new(zeron_rpc::StaticToken(token.into())))
    }

    /// The current bearer, or a distinct signed-out/temporarily-unavailable error.
    pub async fn bearer(&self) -> Result<String, zeron_rpc::TokenError> {
        self.token.token().await
    }

    pub fn token_changes(&self) -> Option<tokio::sync::watch::Receiver<u64>> {
        self.token.subscribe()
    }

    /// A per-dial room URL provider for `path` (e.g. `/session/{chatId}/ws`):
    /// the bearer is re-fetched before every connect, so reconnects after a
    /// token expiry present a fresh `?token=` instead of the boot-time one.
    pub fn room_url(&self, path: impl Into<String>) -> Arc<dyn zeron_sync::UrlProvider> {
        self.room_url_with_host(path, None)
    }

    fn room_url_with_host(
        &self,
        path: impl Into<String>,
        host_device: Option<String>,
    ) -> Arc<dyn zeron_sync::UrlProvider> {
        let ws_base = self.url.replacen("http", "ws", 1);
        Arc::new(EdgeRoomUrl {
            base: format!("{}{}", ws_base.trim_end_matches('/'), path.into()),
            token: self.token.clone(),
            device_id: self.device_id.clone(),
            host_device,
        })
    }
}

struct EdgeRoomUrl {
    base: String,
    token: Arc<dyn zeron_rpc::TokenSource>,
    device_id: String,
    host_device: Option<String>,
}

impl zeron_sync::UrlProvider for EdgeRoomUrl {
    fn url(&self) -> futures::future::BoxFuture<'static, Result<String, zeron_sync::SyncError>> {
        let token = self.token.clone();
        let base = self.base.clone();
        let device = self.device_id.clone();
        let host = self.host_device.clone();
        Box::pin(async move {
            let token = token.token().await.map_err(zeron_sync::SyncError::from)?;
            let mut url = format!("{base}?token={token}");
            if !device.is_empty() {
                url.push_str(&format!("&device={device}"));
            }
            if let Some(host) = host {
                let mut parsed = reqwest::Url::parse(&url)
                    .map_err(|e| zeron_sync::SyncError::Protocol(e.to_string()))?;
                parsed.query_pairs_mut().append_pair("hostDevice", &host);
                url = parsed.into();
            }
            Ok(url)
        })
    }
}

mod relay;
pub use relay::relay_layer_enabled;

#[derive(Debug, Clone)]
pub struct DocHostConfig {
    pub device_id: String,
    /// Harness for doc-command runs on chats without a workspace `config` row.
    pub default_harness: HarnessId,
    /// When present, each opened chat joins its edge session room. `None` = fully
    /// offline operation (local snapshots only).
    pub edge: Option<EdgeConfig>,
}

struct DocHostInner {
    /// Opens direct links to other devices. Set only with the relay layer on.
    store: Arc<DocsStore>,
    config: DocHostConfig,
    /// Set-once (first wins), cleared by `shutdown_workers`: sessions and
    /// doc-host reference each other through Arcs, so a retired runtime's
    /// graph only drops once this back-edge is severed.
    sessions: Mutex<Option<SessionsEngine>>,
    /// Quiesced for a Cloud sleep ([`DocHost::quiesce_for_sleep`]): drains
    /// leave new work pending in the room, for the machine once it wakes.
    quiesced: AtomicBool,
    /// Set for good as the engine goes down ([`DocHost::pause_all_queues`]):
    /// no queue, open or opened since, sends a row from here on.
    queues_closed: AtomicBool,
    boot_recovery_finished: AtomicBool,
    /// Bumped per quiesce: only the newest one's lease lifts it.
    quiesce_generation: AtomicU64,
    /// How many times the sync scheduler ran [`DocHost::wakeup_is_durable`].
    #[cfg(test)]
    wake_checks: AtomicUsize,
    /// Stands in for [`WARM_DOC_CAP`].
    #[cfg(test)]
    warm_doc_cap: AtomicUsize,
    /// Drains between their quiesce check and the end of their dispatch (a
    /// run they start is registered — and Working — by then).
    dispatching: Arc<AtomicUsize>,
    workspace: OnceLock<WorkspaceHost>,
    /// Worktree materialization for Run commands (see `set_repos`).
    repos: OnceLock<crate::repos::Repos>,
    project_action_runtime: OnceLock<(ProjectActionsStore, Terminals)>,
    /// Cancels every worker spawned through `spawn_worker` — the loops'
    /// own exit conditions (weak handle death, closed channels) don't cover
    /// runtime replacement, where Edge-capable tasks must stop doing
    /// network work even while something still pins the graph.
    shutdown: CancellationToken,
    edge_disconnected: AtomicBool,
    /// Wakes the sync dispatcher ([`DocHost::spawn_sync_scheduler`]) when
    /// something it serves changed outside the store: a sync request, a
    /// failed publication, a new handle, the workspace being wired. Store
    /// changes arrive through [`DocsStore::watch_sync_jobs`]/`watch_outbox`.
    /// Shared rather than owned, so the waiting loops hold no strong ref to
    /// this graph; dropping it notifies both so they see it gone and end.
    sync_kick: Arc<tokio::sync::Notify>,
    /// Wakes remote-wake delivery once the workspace it needs is wired.
    remote_wake_kick: Arc<tokio::sync::Notify>,
    /// Passes the sync dispatcher has run (idle tests count them).
    #[cfg(test)]
    scheduler_passes: AtomicUsize,
    /// Pages remote-wake delivery has read (idle tests count them).
    #[cfg(test)]
    remote_wake_scans: AtomicUsize,
    /// Tracks every spawned worker so `shutdown_workers` can await them.
    tasks: TaskTracker,
    handles: Mutex<HashMap<String, Arc<ChatDocHandle>>>,
    document_loads: AtomicU64,
    focus_clock: AtomicU64,
    /// Serializes a chat's cold open against another cold open, or the
    /// final flush of its retiring handle, of the same chat only
    /// ([`Opening`]); never blocks access to already-live handles.
    opening: Opening,
    /// One eviction pass at a time ([`DocHost::evict_over_budget`]): a pass
    /// that waited reads the warm set after the one before it ended. Taken
    /// before any chat's hold in `opening`; no open ever takes it.
    evicting: Mutex<()>,
    /// When the last bulk eviction asked the allocator to return free pages
    /// ([`DocHost::evict_over_budget`]).
    malloc_relief: Mutex<MallocRelief>,
    /// Every eviction pass that closed a doc: (docs closed, estimated
    /// bytes, whether it asked for a malloc pressure relief).
    #[cfg(test)]
    eviction_passes: Mutex<Vec<(usize, usize, bool)>>,
    /// Where the one eviction runner ([`DocHost::request_eviction`])
    /// stands: [`EVICT_IDLE`], [`EVICT_RUNNING`] or [`EVICT_AGAIN`]. One
    /// atomic, changed only by read-modify-writes, so an ask and the
    /// runner's hand-off are ordered on any CPU: an ask is never lost.
    eviction: AtomicU8,
    /// How many eviction runners [`DocHost::request_eviction`] started.
    #[cfg(test)]
    eviction_runners: AtomicUsize,
    /// Called on an eviction candidate between its pending-commands read
    /// and its removal ([`DocHost::evict_over_budget`]).
    #[cfg(test)]
    after_ledger_read: Mutex<Option<EvictionHook>>,
    /// Called around the sync scheduler tick's last eviction pass.
    #[cfg(test)]
    around_tick_eviction: Mutex<Option<TickEvictionHook>>,
    /// Called on an eviction candidate once its chat is held in `opening`,
    /// before its removal ([`DocHost::evict_over_budget`]).
    #[cfg(test)]
    holding_to_close: Mutex<Option<EvictionHook>>,
    /// Called on a doc an eviction closed, once it is out of `handles` and
    /// before its final flush, its chat still held in `opening`
    /// ([`DocHost::evict_over_budget`]).
    #[cfg(test)]
    before_final_flush: Mutex<Option<EvictionHook>>,
    /// Called in [`DocHost::purge_chat_doc_if_idle`] once its handles are
    /// out of `handles`, before the delete (with its check for sync work).
    #[cfg(test)]
    before_purge_delete: Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
    /// chat2 seeds in flight (one per chat — reopen storms must not race
    /// duplicate rebuild+checkpoint POSTs; benign server-side, wasteful).
    seeding: Mutex<HashSet<String>>,
    /// chat2 quiet-waiters armed (one per chat): the cutover watcher re-arms
    /// on every registry change, and a long run would stack a tick loop per
    /// change without this.
    seed_waiting: Mutex<HashSet<String>>,
    /// Attachment-wait re-drain timers armed (one per chat): a command
    /// deferred on in-transit attachment bytes re-checks on a cadence, and
    /// each deferral must not stack another timer.
    drain_waiting: Mutex<HashSet<String>>,
    /// Uploads store (engine assembly) — resolves `pending://` attachment
    /// refs and jails transfer reads to the uploads dir.
    uploads: OnceLock<crate::uploads::Uploads>,
    /// Connectivity watch (`WatchConnectivity`): lazily-started monitor
    /// publishes the edge posture on change (see `watch_connectivity`).
    connectivity: OnceLock<watch::Sender<zeron_proto::Connectivity>>,
    connectivity_started: AtomicBool,
    /// In-flight queued-attachment transfers, published per landed chunk
    /// (see `watch_transfers`). Entries live exactly as long as bytes are
    /// moving: added when a file's push starts, removed on commit or failure
    /// (a retry re-adds), so consumers can render a real percent while the
    /// relay leg runs and fall back to indeterminate otherwise.
    transfers: watch::Sender<Vec<zeron_proto::TransferProgress>>,
    connectivity_grace: Mutex<DegradeGrace>,
    /// Command ids currently BETWEEN mark-processed and their resolution in a
    /// drain. Distinguishes "executing right now" from "consumed by the
    /// ledger but dead" (a crash between mark and resolve): the drain
    /// terminalizes the latter as Rejected instead of leaving a forever-
    /// Pending entry no retry could ever reach (2026-08-19 swallowed-send).
    executing: Mutex<HashSet<String>>,
    /// Called where a Stop and the prompt it cancels can cross.
    #[cfg(test)]
    cancel_seam: Mutex<Option<CancelSeamHook>>,
    /// Peer links (engine assembly, edge runtimes only) — the transport that
    /// pushes queued attachment bytes to a remote host.
    links: OnceLock<Arc<zeron_rpc::LinkCache>>,
    /// Shared client for sidecar blob PUT/GET (30s timeout, uploads.rs
    /// discipline — diff_sync's untimed client hung on dead links).
    http: reqwest::Client,
    /// Chats with a worker draining their held sends (doc_host_attachments.rs).
    held_active: Mutex<HashSet<String>>,
    /// Releasing a held send and removing one exclude each other: a removed
    /// send never goes out, and a send that went out reads as not removed.
    held_gate: Mutex<()>,
    /// Cuts a held send's backoff short on the user's retry.
    held_kick: tokio::sync::Notify,
    /// The outbox as the local interface shows it.
    held_status: watch::Sender<Vec<zeron_proto::HeldSendStatus>>,
    /// A Cloud host's looks in the attachment store, by `pending://` ref.
    store_looks: Mutex<HashMap<String, attachment_store::StoreLook>>,
}

/// The chats being opened cold, or whose retiring handle is being flushed
/// by an eviction, each held by one caller at a time
/// ([`DocHost::open_local`], [`DocHost::evict_over_budget`]): a cold open
/// of a chat never races its retiring handle's final flush, while opening
/// one chat never waits on another's flush or cold SQLite load.
///
/// Lock order: an eviction pass's `evicting`, then a chat's hold, then
/// `handles`; a chat's hold is never waited on while `handles` is held
/// (nothing holding `handles` waits for a chat), and nothing holding a
/// chat waits for `evicting`. `chats` itself is a leaf, held only to look
/// at and change the set, never across any other lock or any I/O. An entry
/// is there only while it is held, so the set never grows past the opens
/// and flushes going on.
#[derive(Default)]
struct Opening {
    chats: Mutex<HashSet<String>>,
    /// Told whenever a chat is let go: whoever waits for it looks again.
    freed: Condvar,
}

impl Opening {
    /// Holds `chat_id`, once no one else does, until the guard is dropped.
    /// Blocks the calling thread meanwhile.
    fn hold(&self, chat_id: &str) -> OpeningHeld<'_> {
        let mut chats = lock(&self.chats);
        while chats.contains(chat_id) {
            chats = self.freed.wait(chats).unwrap_or_else(PoisonError::into_inner);
        }
        chats.insert(chat_id.to_owned());
        OpeningHeld { opening: self, chat_id: chat_id.to_owned() }
    }

    /// Whether `chat_id` is held now.
    #[cfg(test)]
    fn held(&self, chat_id: &str) -> bool {
        lock(&self.chats).contains(chat_id)
    }
}

/// One chat held in [`Opening`]: let go when dropped.
struct OpeningHeld<'a> {
    opening: &'a Opening,
    chat_id: String,
}

impl Drop for OpeningHeld<'_> {
    fn drop(&mut self) {
        lock(&self.opening.chats).remove(&self.chat_id);
        // Waiters for several chats share the one condvar: each looks again.
        self.opening.freed.notify_all();
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// [`evaluate_command`] for `entry` against `doc`, reading the transcript
/// only where the rules look at it: an Interrupt aimed at a turn
/// (`based_on.turn_id`), whose current and past turns both come from that
/// one read. Any other command reads no entry. A chat nobody shows reads
/// its transcript whole every time, so a steer drained mid-turn there held
/// the chat's streaming writer for the whole read (B81). The read is let go
/// before this returns, never held across the command's execution.
fn evaluate_against_doc(
    doc: &SessionDoc,
    entry: &SessionCommandEntry,
    commands: &[SessionCommandEntry],
    relayed: &[RelayedPrompt],
    is_processed: &dyn Fn(&str) -> bool,
) -> CommandDisposition {
    let aims_at_turn = entry.kind() == SessionCommandKind::Interrupt
        && entry.based_on.as_ref().is_some_and(|b| b.turn_id.is_some());
    let messages = if aims_at_turn {
        doc.read_entries_shared().unwrap_or_default()
    } else {
        Vec::new()
    };
    let current_turn_id = messages.last().map(|m| m.id.clone());
    let turn_is_past =
        |turn_id: &str| stop_target_ended(&messages, commands, relayed, entry, turn_id);
    evaluate_command(
        entry,
        &EvaluationContext {
            is_processed,
            now_ms: now_ms(),
            entries: commands,
            current_turn_id: current_turn_id.as_deref(),
            turn_is_past: &turn_is_past,
        },
    )
}

/// A steer's `pending://` refs: those its prompt names and those among its
/// own files (`Steer::attachments`), each once — waited for and localized
/// as a run's files are.
fn steer_pending_refs(prompt: &str, attachments: &[String]) -> Vec<String> {
    let mut refs = crate::uploads::pending_refs_in(prompt);
    for file in attachments {
        if crate::uploads::is_pending_ref(file) && !refs.contains(file) {
            refs.push(file.clone());
        }
    }
    refs
}

/// The queued-attachment transfers a command's `pending://` refs imply —
/// shared by the retry escort and the retry re-issue.
fn command_transfers(entry: &SessionCommandEntry) -> Vec<crate::uploads::AttachmentTransfer> {
    let refs: Vec<String> = match &entry.payload {
        SessionCommandPayload::Run { request, .. } => request
            .attachments
            .iter()
            .filter(|p| crate::uploads::is_pending_ref(p))
            .cloned()
            .collect(),
        SessionCommandPayload::Steer { prompt, attachments, .. } => steer_pending_refs(prompt, attachments),
        _ => Vec::new(),
    };
    refs.iter()
        .filter_map(|r| crate::uploads::parse_pending_ref(r))
        .map(
            |(upload_id, file_name)| crate::uploads::AttachmentTransfer {
                upload_id: upload_id.to_string(),
                file_name: file_name.to_string(),
            },
        )
        .collect()
}

/// Whether the turn a Stop was aimed at (`turn_id`, the transcript's last
/// entry when it was sent) has ended, which makes the Stop moot. It has once
/// a user message the Stop never covered lands after that entry: the start
/// of a later turn. Messages sent before the Stop (a steer into the turn it
/// aims at, a send it cancels) are the Stop's to act on, so their entries
/// never make it moot: counting them dropped the user's Stop whenever the
/// drain ran a steer sent just before it first.
///
/// A prompt the host ran by relay ahead of its doc row (`relayed`) has no
/// place in the doc yet, so it counts as sent before the Stop when it was
/// issued no later than the Stop, as every prompt does for a relayed Stop
/// ahead of its own row. Replies and System entries never make a Stop moot.
fn stop_target_ended(
    messages: &[Arc<SessionMessageEntry>],
    commands: &[SessionCommandEntry],
    relayed: &[RelayedPrompt],
    stop: &SessionCommandEntry,
    turn_id: &str,
) -> bool {
    let Some(at) = messages.iter().position(|m| m.id == turn_id) else {
        return false;
    };
    let mut later_users = messages[at + 1..]
        .iter()
        .filter(|m| m.role == MessageRole::User)
        .peekable();
    if later_users.peek().is_none() {
        return false;
    }
    let stop_at = commands.iter().position(|c| c.id == stop.id);
    let sent_before: HashSet<&str> = commands
        .iter()
        .enumerate()
        .filter(|(i, c)| match stop_at {
            Some(stop_at) => *i < stop_at,
            // A relayed Stop can arrive ahead of its own doc row.
            None => c.issued_at <= stop.issued_at,
        })
        .filter_map(|(_, c)| match &c.payload {
            SessionCommandPayload::Run { message_id, .. } => Some(message_id.as_str()),
            SessionCommandPayload::Steer { message_id, .. } => {
                Some(message_id.as_deref().unwrap_or(c.id.as_str()))
            }
            _ => None,
        })
        .chain(
            relayed
                .iter()
                .filter(|r| r.issued_at <= stop.issued_at)
                .map(|r| r.message_id.as_str()),
        )
        .collect();
    later_users.any(|m| !sent_before.contains(m.id.as_str()))
}

/// A Run or Steer a host ran by peer relay before its doc row arrived:
/// the message id its user entry lands under, and when it was sent.
#[derive(Debug, Clone)]
struct RelayedPrompt {
    command_id: String,
    message_id: String,
    issued_at: i64,
}

/// Why an agent's message is refused where [`id_taken`].
const ID_TAKEN: &str =
    "this chat already has another message under that message id: send it under a new one";

/// What is said under a message id, and whether an agent said it, as recorded
/// where it is kept: with the command, the queue row or the transcript entry.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Said {
    by_agent: bool,
    /// `None` where it doesn't read as one text.
    words: Option<String>,
}

impl Said {
    /// (An engine from before the record still heads what an agent sends
    /// another chat. Anything else that doesn't say is not an agent's.)
    fn new(by_agent: bool, words: String) -> Self {
        let by_agent = by_agent || zeron_proto::agent_messages::agent_message_sender(&words).is_some();
        Self { by_agent, words: Some(words) }
    }

    /// Whether the two can't go under one id, which shows only the first and
    /// drops the second. An agent picks its messages' ids, so an agent's goes
    /// with nothing but an agent's in the same words, sent again. Anyone else
    /// may say their own message anew under its id.
    fn clashes(&self, other: &Self) -> bool {
        (self.by_agent || other.by_agent) && self != other
    }
}

/// The messages on their way into the chat: not in its queue, and maybe not
/// in its transcript yet. Whoever looks whether an id is free claims it here
/// before letting go of the lock.
#[derive(Default)]
struct UnderWay {
    /// The row out of the queue and not yet in the transcript, one at a time
    /// under `drain_lock` ([`DocHost::take_row`]).
    row: Option<QueuedMessage>,
    /// The Run or Steer being executed, one at a time under
    /// `command_drain_lock` ([`DocHost::claim_id`]).
    send: Option<ClaimedSend>,
}

/// A send that left its message in the queue ([`ChatDocHandle::left_rows`]).
struct LeftBy {
    command: String,
    /// The very row: another may come in under its id once it is gone.
    row: QueuedRowKey,
}

struct ClaimedSend {
    command: String,
    message_id: String,
    said: Said,
    /// A Stop sent after it has cancelled it ([`UnderWay::send_stopped`]).
    stopped: bool,
}

impl UnderWay {
    /// Whether a Stop sent after the Run or Steer being executed has cancelled
    /// it: what that Stop froze is not this send's to thaw. Kept here once it
    /// is so, apart from the Stop's mark: its dispatch takes that, or one of the
    /// same message whose sender isn't known that crosses with this one
    /// ([`SentBy`]).
    /// The lock is to be held until the queue is thawed: a Stop says so under
    /// it ([`DocHost::cancel_pending_prompts`]) and freezes the queue after, so
    /// it is seen here, or its freeze comes last.
    fn send_stopped(&self) -> bool {
        self.send.as_ref().is_some_and(|send| send.stopped)
    }
}

/// Holds what [`DocHost::claim_id`] claimed, until the message is in the chat
/// with its sender, or is known not to go there.
struct ClaimedId<'a>(&'a ChatDocHandle);

/// A command as it is to be run, holding its message's id if it sends one.
type ClaimedEntry<'a, 'e> = (Option<ClaimedId<'a>>, std::borrow::Cow<'e, SessionCommandEntry>);

impl Drop for ClaimedId<'_> {
    fn drop(&mut self) {
        lock(&self.0.under_way).send = None;
    }
}

/// What the chat has under `id` out of its queue: on its way, and shown.
/// Not the command `running`, which is the one that asks.
fn said_under(handle: &ChatDocHandle, under_way: &UnderWay, id: &str, running: Option<&str>) -> Result<Vec<Said>, DocError> {
    let mut said = Vec::new();
    said.extend(under_way.row.iter().filter(|row| row.id == id).map(|row| row_said(handle, row)));
    said.extend(
        under_way
            .send
            .iter()
            .filter(|send| send.message_id == id && running != Some(send.command.as_str()))
            .map(|send| send.said.clone()),
    );
    said.extend(shown_under(handle, id)?);
    Ok(said)
}

/// What the transcript shows under `id`.
fn shown_under(handle: &ChatDocHandle, id: &str) -> Result<Option<Said>, DocError> {
    // (`has_entry` too: one that is there and doesn't read is not an agent's.)
    if !handle.doc.has_entry(id)? {
        return Ok(None);
    }
    Ok(Some(match handle.doc.read_entry(id)? {
        Some(SessionMessageEntry { role: MessageRole::User, parts, by_agent, .. }) => match parts.as_slice() {
            [MessagePart::Text { text, .. }] => Said::new(by_agent, text.clone()),
            _ => Said { by_agent, words: None },
        },
        _ => Said { by_agent: false, words: None },
    }))
}

/// Whether `mine` clashes with what the chat has under `id`, in its queue too.
fn clashes_here(
    handle: &ChatDocHandle,
    under_way: &UnderWay,
    id: &str,
    mine: &Said,
    running: Option<&str>,
) -> Result<bool, DocError> {
    Ok(said_under(handle, under_way, id, running)?.iter().any(|said| said.clashes(mine))
        || handle.doc.read_queue()?.iter().any(|row| row.id == id && row_said(handle, row).clashes(mine)))
}

/// Whether the chat has a message under the id an agent sends `payload` under
/// that isn't an agent's with the same words, sent again: in its transcript,
/// its queue, on its way, or a command it was sent by. `running`: the
/// command as its host gets to it, for which those queued after it don't
/// count; `None` before it is queued, behind them all. One still to run
/// counts: it may wait for its files while this one passes it. One held does
/// not for what its row came to say, edited there, and failed with
/// ([`row_failed_with`]): sent again, that is the message's own words.
fn id_taken(
    handle: &ChatDocHandle,
    under_way: &UnderWay,
    running: Option<&str>,
    payload: &SessionCommandPayload,
) -> Result<bool, DocError> {
    let (Some(id), Some(words)) = (payload.message_id(), payload.message_text()) else {
        return Ok(false);
    };
    let mine = Said { by_agent: true, words: Some(words.into_owned()) };
    if clashes_here(handle, under_way, id, &mine, running)? {
        return Ok(true);
    }
    let commands = handle.doc.read_commands()?;
    // Relayed ahead of its row, it is behind every one here.
    let behind = commands.iter().position(|other| running == Some(other.id.as_str())).unwrap_or(commands.len());
    let failed_with_mine = row_failed_with(&commands, id, &mine);
    Ok(commands.iter().enumerate().any(|(at, other)| {
        let sent = match other.status {
            SessionCommandStatus::Applied => !(failed_with_mine && was_held(other.resolution.as_deref())),
            SessionCommandStatus::Pending => at < behind,
            _ => false,
        };
        sent && running != Some(other.id.as_str())
            && sent_under(other) == id
            && command_said(other).is_some_and(|said| said.clashes(&mine))
    }))
}

/// The id a command's message goes under: one sent with none lands under its
/// command's.
fn sent_under(entry: &SessionCommandEntry) -> &str {
    entry.payload.message_id().unwrap_or(&entry.id)
}

/// Whether the row a held send left under `id` failed for want of its files
/// saying `mine` ([`DocHost::fail_queued_row`]). Such a failure is recorded
/// after the send, with the row's time, which is never later than the send's:
/// one sent since that failed by itself, its id never looked at, is not it.
fn row_failed_with(commands: &[SessionCommandEntry], id: &str, mine: &Said) -> bool {
    commands.iter().enumerate().any(|(at, failed)| {
        sent_under(failed) == id
            && failed.status == SessionCommandStatus::Rejected
            && failed.resolution.as_deref() == Some(FILES_LOST)
            && command_said(failed).as_ref() == Some(mine)
            && commands[..at].iter().any(|held| {
                sent_under(held) == id
                    && held.status == SessionCommandStatus::Applied
                    && was_held(held.resolution.as_deref())
                    && failed.issued_at <= held.issued_at
            })
    })
}

/// What a Run or Steer says.
fn command_said(entry: &SessionCommandEntry) -> Option<Said> {
    entry.payload.message_text().map(|words| Said::new(entry.by_agent, words.into_owned()))
}

/// What a queue row says, as the transcript shows it: its files are named,
/// unless it is a send held for the turn's end, which goes out as it was sent.
fn row_said(handle: &ChatDocHandle, row: &QueuedMessage) -> Said {
    let words = if lock(&handle.held_sends).contains_key(&row.key()) {
        row.text.clone()
    } else {
        queued_message_prompt(&row.text, &row.attachments)
    };
    Said::new(row.by_agent, words)
}

/// A row taken from the queue ([`DocHost::take_row`]): the chat's still
/// ([`UnderWay`]) until this is dropped, its message written or it put back.
struct TakenRow<'a> {
    handle: &'a ChatDocHandle,
    item: QueuedMessage,
}

impl std::ops::Deref for TakenRow<'_> {
    type Target = QueuedMessage;

    fn deref(&self) -> &QueuedMessage {
        &self.item
    }
}

impl Drop for TakenRow<'_> {
    fn drop(&mut self) {
        lock(&self.handle.under_way).row = None;
    }
}

/// What a prompt held in the queue is applied with: it is dispatched from
/// there ([`DocHost::hold_until_turn_end`]).
const HELD_FOR_TURN: &str = "held until the turn ends";
const HELD_FOR_UPDATE: &str = "held until the agent update finishes";
/// What a prompt sent before a Stop that came first is resolved with.
const CANCELLED_BY_STOP: &str = "cancelled by the Stop sent after it";

/// Whether a command so resolved left its message in the queue.
fn was_held(resolution: Option<&str>) -> bool {
    matches!(resolution, Some(HELD_FOR_TURN | HELD_FOR_UPDATE))
}

/// What a send fails with whose files aren't coming: a command's, or a queue
/// row's ([`DocHost::fail_queued_row`]).
const FILES_LOST: &str = "attachments never arrived";

/// How the outcome begins of a command that nobody saw the end of: cut short
/// as it ran, or run by relay with its row still to say so.
const CUT_SHORT: &str = "interrupted before completion";
/// The same, as the device that sends it again says it where its time was up.
const TIME_RAN_OUT: &str = "its time ran out while it waited";

/// Whether `sent` may have left its message in the queue though no outcome
/// says it was held. One applied any other way, refused, or never run did not.
fn may_have_held(sent: &SessionCommandEntry) -> bool {
    match sent.status {
        SessionCommandStatus::Pending => true,
        SessionCommandStatus::Rejected => {
            sent.resolution.as_deref().is_some_and(|why| why.starts_with(CUT_SHORT) || why.starts_with(TIME_RAN_OUT))
        }
        _ => false,
    }
}

/// Which of one message's `dead` attempts, in the order the doc has them, goes
/// out again: the latest speaks for it, but for two. A send that may have left a
/// row ([`may_have_held`]) that failed since is not the latest, whatever its
/// time: the row says what the message came to, edited or not. And one refused
/// as the id was another message's ([`ID_TAKEN`]) is not that message: it goes
/// again only where nothing else does.
///
/// A send still pending counts though this device never ran it: its host may
/// have, by relay, and its outcome not be here yet.
fn attempt_to_send_again<'a>(dead: &[&'a SessionCommandEntry]) -> Option<&'a SessionCommandEntry> {
    let mut left_a_row = vec![false; dead.len()];
    for (then, row) in dead.iter().enumerate() {
        if row.status == SessionCommandStatus::Rejected && row.resolution.as_deref() == Some(FILES_LOST) {
            for at in sends_that_left(dead, then, row) {
                left_a_row[at] = true;
            }
        }
    }
    dead.iter()
        .zip(left_a_row)
        .filter(|(_, left_a_row)| !left_a_row)
        .map(|(sent, _)| *sent)
        // (The last of those with the same time.)
        .max_by_key(|sent| (sent.resolution.as_deref() != Some(ID_TAKEN), sent.issued_at))
}

/// Where in `dead` the sends are that may have left the `row` that failed, the
/// one at `then`.
///
/// It has the time of the send that left it, or an earlier one where that
/// sender's clock is ahead ([`DocHost::hold_until_turn_end`]), and is recorded
/// after it. That send's own entry may land later still, where it ran by relay:
/// then the same time tells that the row is its own. With neither to go by, it
/// is the first to land since that could be: from another device than the row,
/// which is its host's, and with other words, as a retry of the row has the
/// same. Only the first: one after it is a new send.
fn sends_that_left(dead: &[&SessionCommandEntry], then: usize, row: &SessionCommandEntry) -> Vec<usize> {
    let held = || dead.iter().enumerate().filter(|(_, sent)| may_have_held(sent));
    let known: Vec<usize> = held()
        .filter(|(at, sent)| {
            row.issued_at == sent.issued_at || *at < then && row.issued_at < sent.issued_at
        })
        .map(|(at, _)| at)
        .collect();
    if !known.is_empty() {
        return known;
    }
    held()
        .find(|(at, sent)| {
            *at > then
                && row.issued_at < sent.issued_at
                && row.issued_by != sent.issued_by
                && row.by_agent == sent.by_agent
                && command_said(row) != command_said(sent)
        })
        .map(|(at, _)| at)
        .into_iter()
        .collect()
}

/// The most relayed prompts a chat remembers while their rows are dark.
const RELAYED_PROMPTS_KEPT: usize = 64;

/// Retires a transfer's progress entry on drop — the one exit point for
/// `push_attachments`' many returns (commit landed, chunk timeout, host
/// refusal), so no failure path can leave a phantom ring behind.
struct TransferProgressGuard<'a> {
    host: &'a DocHost,
    upload_id: &'a str,
}

impl Drop for TransferProgressGuard<'_> {
    fn drop(&mut self) {
        self.host.transfer_progress_clear(self.upload_id);
    }
}

/// How long raw degradation must persist before connectivity reports it.
/// Room joins, idle-link wakes, and navigation dials resolve well under a
/// second on healthy networks; real outages outlive this comfortably. Recovery
/// is never delayed.
const DEGRADE_GRACE: std::time::Duration = std::time::Duration::from_secs(4);

/// A bulk eviction pass that closed at least this many docs asks the
/// system allocator to hand freed pages back ([`MallocRelief`]).
const RELIEF_MIN_EVICTED_DOCS: usize = 4;
/// ... or one that closed at least this many estimated resident bytes.
const RELIEF_MIN_EVICTED_BYTES: usize = 8 * 1024 * 1024;
/// The least time between two pressure-relief calls: a relief walks every
/// malloc zone, so a storm of small passes must not each pay for one.
const RELIEF_COOLDOWN: std::time::Duration = std::time::Duration::from_secs(30);

/// Gate for returning freed heap to the OS after a bulk doc eviction.
///
/// macOS `libmalloc` keeps freed pages of a large burst of frees as "empty
/// dirty" memory charged to the process (541 MB measured after a Phase C
/// bulk eviction) until something asks for it back. One pass that closes a
/// handful of docs (or several MiB of them) asks once, at most once per
/// [`RELIEF_COOLDOWN`]. Pure over injected `Instant`s so the threshold and
/// the cooldown are unit-testable on every platform; only the call itself
/// ([`release_free_malloc_pages`]) is macOS-only.
#[derive(Default)]
struct MallocRelief {
    last: Option<std::time::Instant>,
}

impl MallocRelief {
    /// Whether a pass that closed `evicted_count` docs of `evicted_bytes`
    /// estimated bytes at `now` should relieve; records `now` when it does.
    fn should_relieve(&mut self, evicted_count: usize, evicted_bytes: usize, now: std::time::Instant) -> bool {
        if evicted_count < RELIEF_MIN_EVICTED_DOCS && evicted_bytes < RELIEF_MIN_EVICTED_BYTES {
            return false;
        }
        if let Some(prev) = self.last
            && now.saturating_duration_since(prev) < RELIEF_COOLDOWN
        {
            return false;
        }
        self.last = Some(now);
        true
    }
}

/// Ask every malloc zone to return its free pages to the OS
/// (`malloc_zone_pressure_relief(NULL, 0)`: all zones, no goal).
#[cfg(target_os = "macos")]
fn release_free_malloc_pages() {
    unsafe extern "C" {
        fn malloc_zone_pressure_relief(zone: *mut std::ffi::c_void, goal: usize) -> usize;
    }
    // SAFETY: a NULL zone means "every zone" and a goal of 0 means "as much
    // as you can"; the call only returns free pages and touches no live
    // allocation. Callers hold no lock of ours while it runs.
    unsafe {
        malloc_zone_pressure_relief(std::ptr::null_mut(), 0);
    }
}

/// Elsewhere nothing: no glibc-only `malloc_trim`, which would break the
/// musl static builds.
#[cfg(not(target_os = "macos"))]
fn release_free_malloc_pages() {}

/// One tracked degradation source in [`DegradeGrace`].
enum GraceKey<'a> {
    OsPath,
    Registry,
    Chat(&'a str),
}

/// Show-slow / hide-fast hysteresis over raw connectivity signals. Pure over
/// injected `Instant`s so the grace window is unit-testable.
#[derive(Default)]
struct DegradeGrace {
    os_path: Option<std::time::Instant>,
    registry: Option<std::time::Instant>,
    chats: HashMap<String, std::time::Instant>,
}

impl DegradeGrace {
    /// Feed one raw sample; returns whether to REPORT the source as degraded.
    /// Healthy clears the timer instantly; degraded reports only once it has
    /// persisted for [`DEGRADE_GRACE`].
    fn degraded(&mut self, key: GraceKey, raw: bool, now: std::time::Instant) -> bool {
        let slot: &mut Option<std::time::Instant> = match key {
            GraceKey::OsPath => &mut self.os_path,
            GraceKey::Registry => &mut self.registry,
            GraceKey::Chat(id) => {
                if raw && !self.chats.contains_key(id) {
                    self.chats.insert(id.to_string(), now);
                }
                match self.chats.get_mut(id) {
                    Some(_) if !raw => {
                        self.chats.remove(id);
                        return false;
                    }
                    Some(since) => return now.duration_since(*since) >= DEGRADE_GRACE,
                    None => return false,
                }
            }
        };
        if !raw {
            *slot = None;
            return false;
        }
        let since = *slot.get_or_insert(now);
        now.duration_since(since) >= DEGRADE_GRACE
    }

    /// Drop timers for chats that no longer have open docs.
    fn retain_chats(&mut self, keep: impl Fn(&str) -> bool) {
        self.chats.retain(|id, _| keep(id));
    }
}

/// One read of an open chat's admission flags and client. Connectivity and
/// sync-state reporting share it so a tick does not re-fetch each handle.
struct ChatConnectionSnapshot {
    sync_started: bool,
    sync_requested: bool,
    stats: Option<zeron_sync::ChatStatsSnapshot>,
    delivery_live: bool,
}

impl ChatConnectionSnapshot {
    fn read(handle: &ChatDocHandle) -> Self {
        let sync_started = handle.sync_started.load(Ordering::Acquire);
        let sync_requested = handle.sync_requested.load(Ordering::Acquire);
        let client = lock(&handle.chat2);
        Self {
            sync_started,
            sync_requested,
            stats: client.as_ref().map(|client| client.stats()),
            delivery_live: sync_started
                && client.as_ref().is_some_and(|client| client.delivery_live()),
        }
    }

    fn sync_expected(&self) -> bool {
        self.sync_started || self.sync_requested
    }
}

/// The engine's own docs, never a chat's: the registry (every chat's row,
/// with the harness session each resumes), the workspace doc and its legacy
/// id. Never purged ([`DocHost::purge_chat`],
/// [`DocHost::purge_chat_doc_if_idle`]).
pub const SYSTEM_DOC_IDS: [&str; 3] = [zeron_doc::REGISTRY_DOC_ID, crate::workspace_host::WORKSPACE_DOC_ID, "workspace"];

/// Whether `doc_id` is one of [`SYSTEM_DOC_IDS`].
pub fn is_system_doc(doc_id: &str) -> bool {
    SYSTEM_DOC_IDS.contains(&doc_id)
}

#[derive(Clone)]
pub struct DocHost {
    inner: Arc<DocHostInner>,
}

/// A [`DocHost`] that doesn't keep it alive: for what outlives the engine
/// graph (a process-wide hook), so a shut-down graph can still be freed.
#[derive(Clone)]
pub(crate) struct WeakDocHost(Weak<DocHostInner>);

impl WeakDocHost {
    pub(crate) fn upgrade(&self) -> Option<DocHost> {
        self.0.upgrade().map(|inner| DocHost { inner })
    }
}

/// How a taken queue row reaches the agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum QueueSend {
    /// Nothing is running: start a turn with it.
    NextTurn,
    /// Something is running and can take input mid-turn: steer it in.
    Steer,
    /// The user said now: stop what is running first.
    Interrupt,
}

const ATTACHMENT_ONLY_PROMPT: &str = "See the attached image(s).";
const ATTACHMENT_PROMPT_HEADER: &str = "Attached images (local files — open them to view):";

/// Queue rows keep the user's editable text separate from attachment paths.
/// Rebuild the transcript/harness transport only when the row is dispatched.
///
/// Older clients stored the already-expanded prompt in `text`; recognize the
/// exact trailer implied by `attachments` so those rows are not expanded a
/// second time after an upgrade.
fn queued_message_prompt(text: &str, attachments: &[String]) -> String {
    // Text that already names every file (a steer held for the turn's end,
    // whose sender wrote its own list of them) is not given a second list.
    if attachments.is_empty() || attachments.iter().all(|path| text.contains(path.as_str())) {
        return text.to_string();
    }
    let refs = attachments
        .iter()
        .map(|path| format!("- {path}"))
        .collect::<Vec<_>>()
        .join("\n");
    let trailer = format!("\n\n{ATTACHMENT_PROMPT_HEADER}\n{refs}");
    let body = text.strip_suffix(&trailer).unwrap_or(text);
    let body = if body.trim().is_empty() {
        ATTACHMENT_ONLY_PROMPT
    } else {
        body
    };
    format!("{body}{trailer}")
}

/// What a queue row says: its words, or for files with no words, what a run
/// of them says. A row needs text on every device (one without is refused and
/// dropped as read), so files alone must not come to an empty one.
fn queued_row_text(text: &str, has_files: bool) -> &str {
    if has_files && text.trim().is_empty() {
        ATTACHMENT_ONLY_PROMPT
    } else {
        text
    }
}

fn queue_text_hash(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))
}

#[derive(Debug, Clone, Serialize)]
#[serde(
    tag = "outcome",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum BeginQueueEditOutcome {
    Acquired {
        lease_id: String,
        text: String,
        attachments: Vec<String>,
        base_text_hash: String,
        expires_at_ms: i64,
    },
    Locked {
        owner_device_id: String,
        expires_at_ms: i64,
    },
    Missing,
}

#[derive(Debug, Clone, Serialize)]
#[serde(
    tag = "outcome",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum RenewQueueEditOutcome {
    Renewed { expires_at_ms: i64 },
    Lost,
    Missing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FinishQueueEditAction {
    Commit,
    Cancel,
    Discard,
    ReleaseUnchanged,
}

#[derive(Debug, Clone, Serialize)]
#[serde(
    tag = "outcome",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum FinishQueueEditOutcome {
    Committed,
    Cancelled,
    Discarded,
    Released,
    Conflict { current_text: String },
    Lost,
    Missing,
}

/// Content and its historical presentation cutoff travel atomically, even
/// when the watch coalesces several backfill and live commits.
#[derive(Clone, Default)]
pub struct TranscriptSnapshot {
    /// Shared with the doc's entry cache: a commit copies none of them.
    pub entries: Arc<Vec<Arc<SessionMessageEntry>>>,
    pub replay_baseline: Arc<zeron_doc::TranscriptBaseline>,
}

/// One open chat doc: the `SessionDoc`, its change plumbing, and the room client.
pub struct ChatDocHandle {
    chat_id: String,
    device_id: String,
    doc: Arc<SessionDoc>,
    /// The host's [`DocHostInner::sync_kick`]: a connected chat losing its
    /// last viewer or writer may now close, so the dispatcher looks again.
    sync_kick: Arc<tokio::sync::Notify>,
    /// A task waits for this chat's viewers to leave ([`Self::note_viewer`]).
    unwatch_waiter: Arc<AtomicBool>,
    /// Cancelled as the handle drops: that waiter holds sender clones, and
    /// must let them go then, so its viewers' streams end (and resubscribe)
    /// exactly as if it weren't there.
    unwatch_cancel: CancellationToken,
    /// The runtime this handle was opened on, for that waiter: a view may
    /// attach from a plain thread.
    runtime: Option<tokio::runtime::Handle>,
    messages_tx: watch::Sender<TranscriptSnapshot>,
    /// Serialize historical imports with publication so an async doc-change
    /// task cannot publish recovered content before its presentation cutoff.
    transcript_import: Mutex<()>,
    transcript_history: Arc<Mutex<crate::transcript_history::TranscriptHistory>>,
    /// Pending-message queue watch (WatchQueue). Cheap to rebuild — a handful
    /// of short rows — so unlike the transcript mirror it publishes on every
    /// change without a dirty flag.
    queue_tx: watch::Sender<Vec<QueuedMessage>>,
    /// Bumped on every change to the doc (`WatchWaitingMessages` follows it).
    changes: watch::Receiver<u64>,
    /// Serializes everything that TAKES from the queue. Both the doc-change
    /// task and the turn-end status watcher call `drain_queue`, and nothing
    /// keeps those two apart: without this they interleave across the
    /// `dispatch` await, each taking a different head and each sending, so a
    /// queue meant to release one message releases all of them.
    ///
    /// It also covers the gap a send-now's interrupt opens — between stopping
    /// the turn and starting its own the chat reads Idle, and an idle chat with
    /// a queue is exactly what the flush drains.
    drain_lock: tokio::sync::Mutex<()>,
    /// The messages on their way into the chat, whose ids are taken.
    under_way: Mutex<UnderWay>,
    /// The commands whose message went under a new id ([`Said::clashes`]), and
    /// that id: a Stop knows the message by the old one.
    renamed_sends: Mutex<Vec<(String, String)>>,
    /// The queue rows that commands left ([`DocHost::hold_until_turn_end`]),
    /// each with those commands.
    left_rows: Mutex<HashMap<String, Vec<LeftBy>>>,
    /// Serialize prompt commands while still allowing interrupt/input controls.
    command_drain_lock: tokio::sync::Mutex<()>,
    /// One agent's send at a time ([`DocHost::queue_agent_command`]).
    agent_sends: Mutex<()>,
    /// Queue rows held as explicit steers for a turn-boundary agent. They
    /// lead ordinary queued rows, in the order they were steered.
    steered_rows: Mutex<Vec<QueuedRowKey>>,
    /// Sends held for a turn-boundary agent's turn end (rather than queued
    /// by the user), with the run configuration each was sent with: the row
    /// carries only its text and images. By the row, not its id alone: another
    /// device's row may come in under the same one.
    held_sends: Mutex<HashMap<QueuedRowKey, zeron_proto::RunRequest>>,
    /// The latest Stop command that has acted. A prompt sent before it that
    /// only executes now (a loaded host, a slow agent) was cancelled by it:
    /// running it would start the stopped work again in a fresh runtime.
    stopped_by: Mutex<Option<String>>,
    /// Prompts this host ran by peer relay before their doc rows reached it
    /// (rows dark past the grace): a Stop relayed after them must still
    /// count them as its own, though no doc row places them before it.
    /// Dropped once their row syncs.
    relayed_prompts: Mutex<Vec<RelayedPrompt>>,
    /// An explicit user interrupt freezes automatic queue delivery. The next
    /// explicit prompt or queue send resumes it; incidental doc/status changes
    /// must not turn Cancel into "send the next row". Nor does a send that
    /// Cancel itself cancelled, however late it gets here
    /// ([`DocHost::thaw_after_send`]).
    queue_paused: AtomicBool,
    /// The queue is paused because it was restored from disk, not by a person.
    queue_frozen_by_recovery: AtomicBool,
    /// When the queue last began a turn of its own (epoch ms; 0: none since
    /// the last explicit send). A turn it began that ends in an error pauses
    /// it, so the queue never runs its rows one after another into an agent
    /// that keeps failing (B75). Read once at that turn's end, whatever is
    /// queued; every explicit send (a Run, a steer, one parked for the turn's
    /// end, Send now, Steer now) clears it, so a turn someone sent is never
    /// taken for the queue's own.
    queue_turn_since: AtomicI64,
    /// True when the doc changed while nobody watched: the mirror rebuild is
    /// deferred to the next `watch_messages` attach instead of paid per commit.
    mirror_dirty: AtomicBool,
    /// Epoch ms of the last open/watch touch — the LRU eviction key.
    last_access: AtomicI64,
    /// User navigation only. Opens, watches, writes and reconnects never bump it.
    last_focus: AtomicU64,
    sync_focus_served: AtomicU64,
    /// Last known snapshot blob size — the eviction budget estimate's input.
    snapshot_bytes: AtomicUsize,
    /// The sync generation this handle was BUILT for (1 = legacy s2,
    /// 2 = chat2). Gen-1 handles no longer join any room (the s2 client is
    /// gone); they serve the local fat doc read-only until the host's seed
    /// flips the chat to chat2. The staleness checks compare this against
    /// the registry — inferring mode from `chat2_local_sub` misread
    /// edge-less chat2 handles (no subscription is ever installed offline)
    /// as stale s2 and retired them on every open, dropping the doc out
    /// from under live runs.
    room_gen: u32,
    /// A threshold checkpoint POST is in flight (review H1: the quiesce
    /// tick must not stack concurrent full-snapshot uploads).
    checkpointing: Arc<AtomicBool>,
    /// Set when a chat2 seed replaced this handle's lineage on disk: every
    /// further snapshot save from this handle is a stale FAT doc that would
    /// clobber the thin one — retired handles never persist again (unless no
    /// thin lineage exists on disk at all; `save_snapshot` double-checks, so
    /// a doc that was never seeded can't lose its only copy).
    retired: AtomicBool,
    /// chat2 relay client (docs/chat2-sync.md C3) — populated once the
    /// registry names roomGen 2 for this chat and the join resolves.
    chat2: Mutex<Option<zeron_sync::ChatClient>>,
    sync_started: AtomicBool,
    sync_requested: AtomicBool,
    sync_background: AtomicBool,
    sync_last_started: AtomicI64,
    sync_wait_since: AtomicI64,
    /// A fairness admission gets a full turn, even under repeated navigation.
    sync_service_until: AtomicI64,
    sync_wake_version: AtomicI64,
    sync_wake_ticket: AtomicU64,
    /// The captured wake's durability mark: 1 + the persister's change count
    /// when the wake was first checked after its catch-up. 0 = not set.
    wake_durable_mark: AtomicU64,
    /// Since when only the captured wake's receipt has kept this connection
    /// open ([`WAKE_RECEIPT_HOLD_MS`]). 0 = something else does.
    wake_held_since: AtomicI64,
    sync_cancel: Mutex<CancellationToken>,
    writers: Arc<AtomicUsize>,
    pub(crate) persistence: Option<Arc<crate::chat_persistence::ChatPersistence>>,
    /// Local commits made before the relay connects (the dial can take up
    /// to a minute; offline, forever): buffered here by the subscription
    /// below and drained into the client on join (review B3 — a user
    /// message typed during the dial must not silently never sync).
    chat2_pending_local: Mutex<Vec<(String, Vec<u8>)>>,
    publication_failed: AtomicBool,
    /// Local-update feed into the chat2 client (drop = unsubscribe).
    chat2_local_sub: Mutex<Option<loro::Subscription>>,
    /// The relay layer's state for this chat. None with the flag off.
    relay: Mutex<Option<Arc<relay::ChatRelayState>>>,
    /// Doc subscription (drop = unsubscribe) — bumps the change watch on every commit.
    _sub: loro::Subscription,
}

/// A running agent explicitly owns a writer lease until its final cleanup.
/// Reference counting remains a conservative compatibility guard for read APIs.
struct ResetFlag(Arc<AtomicBool>);
impl Drop for ResetFlag {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

/// One drain counted in [`DocHostInner::dispatching`] until dropped.
struct DispatchGuard(Arc<AtomicUsize>);
impl Drop for DispatchGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

pub struct DocWriter {
    doc: Arc<SessionDoc>,
    writers: Arc<AtomicUsize>,
    sync_kick: Arc<tokio::sync::Notify>,
}
impl std::ops::Deref for DocWriter {
    type Target = SessionDoc;
    fn deref(&self) -> &Self::Target {
        &self.doc
    }
}
impl Drop for DocWriter {
    fn drop(&mut self) {
        if self.writers.fetch_sub(1, Ordering::AcqRel) == 1 {
            // The last writer: its connection may close now.
            self.sync_kick.notify_one();
        }
    }
}
impl Drop for DocHostInner {
    fn drop(&mut self) {
        // The dispatch loops wait on these alone when idle: let them see the
        // host gone and end, as their old polling did.
        self.sync_kick.notify_one();
        self.remote_wake_kick.notify_one();
    }
}

/// The next change of a followed watch; never resolves while unset.
async fn changed<T>(rx: &mut Option<watch::Receiver<T>>) -> Option<Result<(), watch::error::RecvError>> {
    match rx {
        Some(rx) => Some(rx.changed().await),
        None => std::future::pending().await,
    }
}

impl Drop for ChatDocHandle {
    fn drop(&mut self) {
        lock(&self.sync_cancel).cancel();
        self.unwatch_cancel.cancel();
    }
}

/// The provider the chat's own latest switch seam moved to: `None` when the
/// chat never switched, `Some(None)` for a seam naming no known harness.
/// Seams above a fork's seam were copied from the source chat and don't
/// count: the fork's own provider history starts there.
pub(crate) fn latest_switch(
    entries: &[impl std::borrow::Borrow<SessionMessageEntry>],
) -> Option<Option<HarnessId>> {
    for entry in entries.iter().rev().map(std::borrow::Borrow::borrow) {
        for part in &entry.parts {
            match part {
                MessagePart::Switch { to_harness, .. } => {
                    return Some(to_harness.as_deref().and_then(HarnessId::from_slug));
                }
                MessagePart::Fork { .. } => return None,
                _ => {}
            }
        }
    }
    None
}

/// [`latest_switch`] of `doc`'s transcript, read from the one entry it
/// stops at (the newest holding a seam), not the whole transcript: a Run
/// asks on every send (B81).
pub(crate) fn latest_switch_in(doc: &SessionDoc) -> Result<Option<Option<HarnessId>>, DocError> {
    Ok(doc
        .read_latest_seam_entry()?
        .and_then(|seam| latest_switch(std::slice::from_ref(&seam))))
}

impl ChatDocHandle {
    /// The outbox entries a join should upload. With the relay layer off, all.
    pub(crate) fn uploadable_updates(&self, pending: Vec<(String, Vec<u8>)>) -> Vec<(String, Vec<u8>)> {
        match &*lock(&self.relay) {
            Some(state) => state.uploadable(pending),
            None => pending,
        }
    }

    /// This host is storing a chat: what it imports must go into rows as well.
    pub(crate) fn republishes_imports(&self) -> bool {
        lock(&self.relay).as_ref().is_some_and(|state| state.republishes_queue_rows())
    }

    pub(crate) fn republish(&self, bytes: Vec<u8>) {
        if let Some(client) = &*lock(&self.chat2) {
            client.enqueue_batch(uuid::Uuid::new_v4().to_string(), bytes);
        }
    }

    /// The turn ending now is followed at once by a message the user has
    /// already sent: one still on its way through the command log (a burst
    /// the agent outran), or one held for a turn-boundary agent's turn end.
    /// The work goes on, so the end is not a completion to notify.
    pub(crate) fn continues_with_sent_message(&self) -> bool {
        // Not yet in the transcript: delivery writes the user's message
        // before dispatching it, so the command that started the turn now
        // ending (still marked pending a moment longer) never counts. Nor
        // does a steer only for the turn in flight (`only_if_running`): the
        // turn ending now refuses it rather than going on with it, so it
        // never holds this end back.
        let in_flight = self.doc.read_commands().is_ok_and(|commands| {
            let pending: Vec<&str> = commands
                .iter()
                .filter(|c| c.status == SessionCommandStatus::Pending)
                .filter_map(|c| match &c.payload {
                    SessionCommandPayload::Run { message_id, .. } => Some(message_id.as_str()),
                    SessionCommandPayload::Steer {
                        message_id,
                        only_if_running: false,
                        ..
                    } => {
                        Some(message_id.as_deref().unwrap_or(c.id.as_str()))
                    }
                    _ => None,
                })
                .collect();
            !pending.is_empty()
                && self.doc.read_entries_shared().is_ok_and(|entries| {
                    pending
                        .iter()
                        .any(|id| !entries.iter().any(|e| e.id == *id))
                })
        });
        if in_flight {
            return true;
        }
        if self.queue_paused.load(Ordering::Acquire) {
            return false;
        }
        let Ok(Some(head)) = self.doc.read_queue().map(|q| q.into_iter().next()) else {
            return false;
        };
        head.delivery_gate.is_none()
            && (lock(&self.held_sends).contains_key(&head.key())
                || lock(&self.steered_rows).contains(&head.key()))
    }

    /// Live views and agents retain their documents and resist idle retirement.
    /// At capacity their transports can yield without dropping these leases.
    fn sync_protected(&self) -> bool {
        self.messages_tx.receiver_count() > 0
            || self.queue_tx.receiver_count() > 0
            || self.writers.load(Ordering::Acquire) > 0
    }

    /// A user focus the dispatcher has not served yet, on a doc touched
    /// within [`FOCUS_RESIDENT_GRACE_MS`]: the chat navigated to, between
    /// `FOCUS_CHAT` and the watch that follows it. Nothing else holds the
    /// handle in that gap, so an LRU pass over the warm cap closed it and the
    /// watch reopened it without its focus: no interactive winner, and the
    /// focused chat waited out a whole fair-turn quantum for a slot.
    fn focus_pending(&self) -> bool {
        self.sync_requested.load(Ordering::Acquire)
            && self.last_focus.load(Ordering::Acquire)
                > self.sync_focus_served.load(Ordering::Acquire)
            && now_ms() - self.last_access.load(Ordering::Relaxed) < FOCUS_RESIDENT_GRACE_MS
    }

    pub fn chat_id(&self) -> &str {
        &self.chat_id
    }

    pub(crate) fn commit_voice(
        &self,
        transcript: &zeron_proto::voice::VoiceTranscript,
    ) -> Result<Option<String>, EngineError> {
        let _owner = lock(&self.transcript_import);
        zeron_doc::voice::commit_voice_transcript(
            &self.doc,
            transcript,
            &self.device_id,
            chrono::Utc::now().timestamp_millis(),
        )
        .map_err(EngineError::from)
    }

    pub fn doc(&self) -> &SessionDoc {
        &self.doc
    }

    /// What `request_id` asks, where no run waits on it: the doc shows it as
    /// an OPEN question on a SETTLED entry. A still-streaming entry's belongs
    /// to the live run (a just-consumed resolver racing a second answer must
    /// not spawn a duplicate turn).
    pub fn open_question(&self, request_id: &str) -> Option<Vec<UserInputQuestion>> {
        let entries = self.doc.read_entries_shared().ok()?;
        entries
            .iter()
            .rev()
            .filter(|e| e.status != Some(MessageStatus::Streaming))
            .find_map(|e| {
                e.parts.iter().find_map(|p| match p {
                    MessagePart::Input {
                        request_id: rid,
                        questions,
                        resolved: false,
                        ..
                    } if rid == request_id => Some(questions.clone()),
                    _ => None,
                })
            })
    }

    pub fn writer(&self) -> DocWriter {
        self.writers.fetch_add(1, Ordering::AcqRel);
        DocWriter {
            doc: self.doc.clone(),
            writers: self.writers.clone(),
            sync_kick: self.sync_kick.clone(),
        }
    }

    pub fn doc_arc(&self) -> Arc<SessionDoc> {
        self.doc.clone()
    }

    /// Joined transcript watch — re-sent on every doc change (WatchDocMessages).
    ///
    /// Attach-time refresh: the mirror is only maintained while watched, so a
    /// doc that changed unwatched materializes here, once, instead of on every
    /// commit it sat through in the background.
    pub fn watch_messages(&self) -> watch::Receiver<TranscriptSnapshot> {
        self.touch();
        // Attach is a user signal: verify a quiet room is actually alive
        // (a doc-wedged DO keeps answering pings while delivering nothing,
        // and the background probe cadence can be hours out). Coalescing
        // no-op on a healthy or recently-active room.
        if let Some(chat2) = lock(&self.chat2).as_ref() {
            chat2.probe();
        }
        // Subscribe BEFORE the dirty check: a commit racing this attach then
        // sees a live receiver and publishes, instead of re-marking dirty
        // after our refresh and leaving the new watcher a cleared mirror.
        let _import = lock(&self.transcript_import);
        let rx = {
            if self.messages_tx.receiver_count() == 0 {
                // A new viewing session must not inherit the former viewer's
                // live-part protection, even if no commit happened while away.
                *lock(&self.transcript_history) = Default::default();
            }
            self.messages_tx.subscribe()
        };
        self.note_viewer();
        // Watched: its every commit reads the transcript, so reads keep it.
        self.doc.set_keep_read_cache(true);
        if self.mirror_dirty.load(Ordering::Acquire) {
            self.publish_messages_locked();
        }
        rx
    }

    /// Queue watch — the composer's held messages, re-sent on every doc change.
    pub fn watch_queue(&self) -> watch::Receiver<Vec<QueuedMessage>> {
        self.touch();
        let rx = self.queue_tx.subscribe();
        self.note_viewer();
        self.publish_queue();
        rx
    }

    /// A viewer protects this chat's connection; when the last one leaves,
    /// kick the dispatcher, which no longer polls for it. One waiter per
    /// chat at a time, however often views attach.
    fn note_viewer(&self) {
        let Some(runtime) = tokio::runtime::Handle::try_current()
            .ok()
            .or_else(|| self.runtime.clone())
        else {
            return;
        };
        if self.unwatch_waiter.swap(true, Ordering::AcqRel) {
            return;
        }
        let (messages, queue) = (self.messages_tx.clone(), self.queue_tx.clone());
        let (waiter, kick) = (self.unwatch_waiter.clone(), self.sync_kick.clone());
        let gone = self.unwatch_cancel.clone();
        runtime.spawn(async move {
            loop {
                // The handle dropping ends the waiter (and its sender
                // clones) at once: the streams must close with the handle.
                tokio::select! {
                    _ = gone.cancelled() => return,
                    _ = async { messages.closed().await; queue.closed().await } => {}
                }
                waiter.store(false, Ordering::Release);
                kick.notify_one();
                // A view that attached meanwhile saw the waiter still set and
                // started none: stay for it, unless one has since started.
                if (messages.receiver_count() > 0 || queue.receiver_count() > 0)
                    && !waiter.swap(true, Ordering::AcqRel)
                {
                    continue;
                }
                break;
            }
        });
    }

    /// `commands` with the ids their messages are shown under here.
    fn as_shown<'a>(&self, commands: &'a [SessionCommandEntry]) -> std::borrow::Cow<'a, [SessionCommandEntry]> {
        let renamed = lock(&self.renamed_sends);
        if renamed.is_empty() {
            return commands.into();
        }
        let mut commands = commands.to_vec();
        for command in &mut commands {
            if let Some((_, to)) = renamed.iter().find(|(id, _)| *id == command.id) {
                command.payload.set_message_id(to);
            }
        }
        commands.into()
    }

    /// Where a newly steered row goes: after the rows already steered, ahead
    /// of every ordinary row. Records `row` as steered.
    fn steer_slot(&self, row: &QueuedMessage) -> Result<usize, DocError> {
        let mut steered = lock(&self.steered_rows);
        let queue: Vec<QueuedRowKey> = self.doc.read_queue()?.iter().map(QueuedMessage::key).collect();
        steered.retain(|row| queue.contains(row));
        let slot = queue.iter().take_while(|row| steered.contains(row)).count();
        steered.push(row.key());
        Ok(slot)
    }

    fn publish_queue(&self) {
        match self.doc.read_queue() {
            Ok(items) => {
                self.queue_tx.send_if_modified(|slot| {
                    if *slot == items {
                        false
                    } else {
                        *slot = items;
                        true
                    }
                });
            }
            Err(err) => {
                tracing::warn!(chat = %self.chat_id, error = %err, "queue read failed");
            }
        }
    }

    fn touch(&self) {
        self.last_access.store(now_ms(), Ordering::Relaxed);
    }

    pub fn connected(&self) -> bool {
        lock(&self.chat2).is_some()
    }

    /// The row `key` is out of the queue unsent: so is what it was to be sent
    /// with, and its place among the steered.
    fn forget_send(&self, key: &QueuedRowKey) {
        lock(&self.held_sends).remove(key);
        lock(&self.steered_rows).retain(|row| row != key);
    }

    /// Note a Run or Steer this host is about to run by relay while its doc
    /// row is not here yet (see `relayed_prompts`).
    fn note_relayed_prompt(&self, entry: &SessionCommandEntry) {
        let message_id = match &entry.payload {
            SessionCommandPayload::Run { message_id, .. } => message_id.clone(),
            SessionCommandPayload::Steer { message_id, .. } => {
                message_id.clone().unwrap_or_else(|| entry.id.clone())
            }
            _ => return,
        };
        let mut relayed = lock(&self.relayed_prompts);
        // Rows that never sync (a chat moved off this host) leave no more
        // than this many behind.
        if relayed.len() >= RELAYED_PROMPTS_KEPT {
            relayed.remove(0);
        }
        relayed.push(RelayedPrompt {
            command_id: entry.id.clone(),
            message_id,
            issued_at: entry.issued_at,
        });
    }

    /// The prompts run by relay whose doc rows `commands` still lacks; those
    /// whose rows have synced are forgotten (a row places them).
    fn relayed_ahead_of_rows(&self, commands: &[SessionCommandEntry]) -> Vec<RelayedPrompt> {
        let mut relayed = lock(&self.relayed_prompts);
        relayed.retain(|r| !commands.iter().any(|c| c.id == r.command_id));
        relayed.clone()
    }

    /// Whether the message on its way under `id` is an agent's. `None`: none
    /// is, by what this host was told.
    fn under_way_by_agent(&self, id: &str) -> Option<bool> {
        let under_way = lock(&self.under_way);
        let row = under_way.row.iter().filter(|row| row.id == id).map(|row| row_said(self, row).by_agent);
        let send = under_way.send.iter().filter(|send| send.message_id == id).map(|send| send.said.by_agent);
        row.chain(send).next()
    }

    /// Write a complete user message entry, idempotent by id (the client-minted message
    /// id — a re-executed command or optimistic echo never duplicates the entry).
    /// The id is looked up in the doc's entry index, not a read of the whole
    /// transcript: every Run and Steer writes here (B81).
    pub fn write_user_message(
        &self,
        message_id: &str,
        text: &str,
        created_at: i64,
    ) -> Result<(), DocError> {
        if self.doc.has_entry(message_id)? {
            return Ok(());
        }
        self.doc
            .push_message(&self.user_entry(message_id, text, created_at))
    }

    /// Write a user message sent again under its own id into the restart
    /// `fork`, pending: its entry, above the cut and with the words it was
    /// first sent with, is one [`Self::write_user_message`] leaves alone.
    /// The marker as now kept, where it moved
    /// ([`SessionDoc::resend_below_cut`]).
    pub fn resend_user_message(
        &self,
        fork: &zeron_doc::FreshFork,
        message_id: &str,
        text: &str,
        created_at: i64,
    ) -> Result<Option<zeron_doc::FreshFork>, DocError> {
        let mut entry = self.user_entry(message_id, text, created_at);
        if self.under_way_by_agent(message_id).is_none() {
            entry.by_agent = self.doc.read_entry(message_id)?.is_some_and(|first| first.by_agent);
        }
        self.doc.resend_below_cut(fork, &entry)
    }

    fn user_entry(&self, message_id: &str, text: &str, created_at: i64) -> SessionMessageEntry {
        SessionMessageEntry {
            id: message_id.to_string(),
            role: MessageRole::User,
            parts: vec![MessagePart::Text {
                id: "t0".into(),
                text: text.to_string(),
            }],
            created_at,
            device_id: self.device_id.clone(),
            status: Some(MessageStatus::Complete),
            continuation_of: None,
            duration_ms: None,
            by_agent: self.under_way_by_agent(message_id).unwrap_or(false),
        }
    }

    /// Record that the chat moved from provider `from` to provider `to`: a
    /// system entry carrying the [`MessagePart::Switch`] seam, plus the
    /// `providerSwitched` meta flag that makes the next fresh provider session
    /// owe the transcript. Idempotent against a retried dispatch: nothing is
    /// written while the chat's latest seam already points at `to`. Returns
    /// whether a seam was written.
    pub fn write_provider_switch(
        &self,
        from: (HarnessId, &str),
        to: (HarnessId, &str),
        created_at: i64,
    ) -> Result<bool, DocError> {
        let ((from_id, from), (to_id, to)) = (from, to);
        // The send that switches wrote its message first: the seam goes
        // before it (and any other unanswered message), so it reads as the
        // new provider's question, not the old one's. (`None`: no entry.)
        let Some(unanswered) = self.doc.unanswered_user_entries()? else {
            return Ok(false);
        };
        if latest_switch_in(&self.doc)? == Some(Some(to_id)) {
            return Ok(false);
        }
        let id = format!("switch:{created_at}");
        self.doc.insert_message_before_last(unanswered, &SessionMessageEntry {
            id: id.clone(),
            role: MessageRole::System,
            parts: vec![MessagePart::Switch {
                id,
                from: from.to_string(),
                to: to.to_string(),
                from_harness: Some(from_id.as_str().to_owned()),
                to_harness: Some(to_id.as_str().to_owned()),
            }],
            created_at,
            device_id: self.device_id.clone(),
            status: Some(MessageStatus::Complete),
            continuation_of: None,
            duration_ms: None,
            by_agent: false,
        })?;
        self.doc.mark_provider_switched()?;
        Ok(true)
    }

    /// Recovery sweep: settle this device's running subagent chips (including
    /// chips in completed parent turns), then stamp abandoned `streaming`
    /// entries `aborted`, appending
    /// `note` as a visible error part so the transcript says WHY the turn
    /// ended (zeron folded "Run interrupted by backend restart" the same
    /// way). Returns the stamped entries' `(id, created_at)` — recovery uses
    /// them for the resume-freshness check.
    pub fn mark_abandoned_streams(&self, note: &str) -> Result<Vec<(String, i64)>, DocError> {
        let mut stamped = Vec::new();
        let mut chips_changed = false;
        for entry in self.doc.read_entries_shared()? {
            if entry.role != MessageRole::Assistant || entry.device_id != self.device_id {
                continue;
            }
            for part in &entry.parts {
                if let MessagePart::Tool {
                    id,
                    subagent_status: Some(SubagentStatus::Running),
                    ..
                } = part
                {
                    chips_changed |=
                        self.doc
                            .update_subagent_chip(id, None, Some("failed"), None)?;
                }
            }
            if entry.status == Some(MessageStatus::Streaming)
                && self
                    .doc
                    .set_message_status(&entry.id, MessageStatus::Aborted)?
            {
                let part_id = format!("{}-recovery", entry.id);
                if let Err(err) = self.doc.append_error_part(&entry.id, &part_id, note) {
                    tracing::warn!(chat = %self.chat_id, error = %err, "recovery note append failed");
                }
                stamped.push((entry.id.clone(), entry.created_at));
            }
        }
        if chips_changed || !stamped.is_empty() {
            self.publish_messages();
        }
        Ok(stamped)
    }

    /// A turn ended with nothing in the transcript to say so (its reply never
    /// reached this disk, or it never got to run): write that it failed, so
    /// the chat doesn't just stop at the user's message. Idempotent per `key`.
    pub fn note_turn_failure(&self, key: &str, note: &str) -> Result<(), DocError> {
        let id = format!("{key}-interrupted");
        if self.doc.read_entries_shared()?.iter().any(|entry| entry.id == id) {
            return Ok(());
        }
        self.doc.push_message(&SessionMessageEntry {
            id: id.clone(),
            role: MessageRole::Assistant,
            parts: Vec::new(),
            created_at: now_ms(),
            device_id: self.device_id.clone(),
            status: Some(MessageStatus::Aborted),
            continuation_of: None,
            duration_ms: None,
            by_agent: false,
        })?;
        self.doc
            .append_error_part(&id, &format!("{id}-note"), note)?;
        self.publish_messages();
        Ok(())
    }

    pub(crate) fn publish_messages(&self) {
        let _import = lock(&self.transcript_import);
        self.publish_messages_locked();
    }

    // Caller holds transcript_import, shared with attach and mirror clearing.
    fn publish_messages_locked(&self) {
        self.mirror_dirty.store(false, Ordering::Release);
        match self.doc.read_entries_shared() {
            Ok(entries) => {
                let replay_baseline =
                    lock(&self.transcript_history).snapshot(self.doc.doc(), &entries);
                let joined = zeron_doc::join_continuation_shared(entries);
                // send_replace: update the watch even with no subscribers yet, so a
                // late subscriber's first borrow sees the current transcript.
                self.messages_tx.send_replace(TranscriptSnapshot {
                    entries: Arc::new(joined),
                    replay_baseline: replay_baseline.clone(),
                });
            }
            Err(err) => {
                tracing::warn!(chat = %self.chat_id, error = %err, "transcript read failed");
            }
        }
    }

    pub(crate) fn import_transcript<T>(&self, import: impl FnOnce() -> T) -> T {
        let _guard = lock(&self.transcript_import);
        import()
    }

    /// Per-commit publish path: unwatched docs just mark the mirror dirty —
    /// rebuilding a full transcript nobody reads was a per-tick cost on every
    /// open doc (and kept a second transcript copy hot).
    fn publish_messages_if_watched(&self) {
        // Serialize the receiver check AND clear with attach. Otherwise an
        // unwatched worker can clear the mirror after a new watcher rebuilt it.
        let _import = lock(&self.transcript_import);
        if self.messages_tx.receiver_count() == 0 {
            self.mirror_dirty.store(true, Ordering::Release);
            // Shrink the stale mirror: watch_messages rebuilds on attach.
            self.messages_tx.send_replace(TranscriptSnapshot::default());
            // And the doc's read cache, which the mirror shared: a chat
            // nobody shows holds its transcript no more than it used to.
            self.doc.set_keep_read_cache(false);
            *lock(&self.transcript_history) = Default::default();
        } else {
            self.publish_messages_locked();
        }
    }

    /// Nothing for [`DocHost::drain_queue`] to do here: no row queued, no
    /// end of a queue's turn to read, no recovery freeze to lift. A drain
    /// then reads all three and returns without a change.
    fn queue_idle(&self) -> bool {
        self.queue_turn_since.load(Ordering::Acquire) == 0
            && !self.queue_frozen_by_recovery.load(Ordering::Acquire)
            && self.doc.queue_is_empty()
    }

    /// Rough resident cost for the LRU budget.
    fn resident_estimate(&self) -> usize {
        #[cfg(test)]
        RESIDENT_ESTIMATES.with(|n| n.set(n.get() + 1));
        let bytes = self
            .snapshot_bytes
            .load(Ordering::Relaxed)
            .max(self.persistence.as_ref().map_or(0, |p| p.snapshot_bytes()));
        // (The read cache a watched chat keeps comes on top.)
        (bytes * RESIDENT_BYTES_PER_SNAPSHOT_BYTE).max(DOC_RESIDENT_FLOOR_BYTES)
            + self.doc.cached_bytes()
    }
}

impl DocHost {
    pub(crate) fn downgrade(&self) -> WeakDocHost {
        WeakDocHost(Arc::downgrade(&self.inner))
    }

    /// A host with no workspace yet: every chat without a registry row reads
    /// as one being born. An engine that has a workspace uses
    /// [`Self::with_workspace`].
    pub fn new(store: Arc<DocsStore>, config: DocHostConfig) -> Self {
        let host = Self::assemble(store, config);
        host.start_dispatchers();
        host
    }

    /// A host whose dispatchers start with the registry already wired. The
    /// sync dispatcher's first pass takes up wakes stored by the last run,
    /// and a chat with no row is admitted as one being born on chat2: run
    /// before [`Self::set_workspace`], that pass joined other devices'
    /// legacy chats and stamped their local copies chat2 for good.
    pub fn with_workspace(store: Arc<DocsStore>, config: DocHostConfig, workspace: WorkspaceHost) -> Self {
        let host = Self::assemble(store, config);
        host.set_workspace(workspace);
        host.start_dispatchers();
        host
    }

    fn start_dispatchers(&self) {
        if tokio::runtime::Handle::try_current().is_ok() {
            self.spawn_sync_scheduler();
            self.spawn_remote_wake_delivery();
        }
    }

    fn assemble(store: Arc<DocsStore>, config: DocHostConfig) -> Self {
        Self {
            inner: Arc::new(DocHostInner {
                store,
                config,
                sessions: Mutex::new(None),
                quiesced: AtomicBool::new(false),
                queues_closed: AtomicBool::new(false),
                boot_recovery_finished: AtomicBool::new(false),
                quiesce_generation: AtomicU64::new(0),
                #[cfg(test)]
                wake_checks: AtomicUsize::new(0),
                #[cfg(test)]
                warm_doc_cap: AtomicUsize::new(WARM_DOC_CAP),
                dispatching: Arc::new(AtomicUsize::new(0)),
                workspace: OnceLock::new(),
                repos: OnceLock::new(),
                project_action_runtime: OnceLock::new(),
                shutdown: CancellationToken::new(),
                edge_disconnected: AtomicBool::new(false),
                sync_kick: Arc::new(tokio::sync::Notify::new()),
                remote_wake_kick: Arc::new(tokio::sync::Notify::new()),
                #[cfg(test)]
                scheduler_passes: AtomicUsize::new(0),
                #[cfg(test)]
                remote_wake_scans: AtomicUsize::new(0),
                tasks: TaskTracker::new(),
                handles: Mutex::new(HashMap::new()),
                document_loads: AtomicU64::new(0),
                focus_clock: AtomicU64::new(0),
                opening: Opening::default(),
                evicting: Mutex::new(()),
                malloc_relief: Mutex::new(MallocRelief::default()),
                #[cfg(test)]
                eviction_passes: Mutex::new(Vec::new()),
                eviction: AtomicU8::new(EVICT_IDLE),
                #[cfg(test)]
                eviction_runners: AtomicUsize::new(0),
                #[cfg(test)]
                after_ledger_read: Mutex::new(None),
                #[cfg(test)]
                around_tick_eviction: Mutex::new(None),
                #[cfg(test)]
                holding_to_close: Mutex::new(None),
                #[cfg(test)]
                before_final_flush: Mutex::new(None),
                #[cfg(test)]
                before_purge_delete: Mutex::new(None),
                seeding: Mutex::new(HashSet::new()),
                seed_waiting: Mutex::new(HashSet::new()),
                drain_waiting: Mutex::new(HashSet::new()),
                uploads: OnceLock::new(),
                connectivity: OnceLock::new(),
                connectivity_started: AtomicBool::new(false),
                transfers: watch::channel(Vec::new()).0,
                held_active: Mutex::new(HashSet::new()),
                held_gate: Mutex::new(()),
                held_kick: tokio::sync::Notify::new(),
                held_status: watch::channel(Vec::new()).0,
                store_looks: Mutex::new(HashMap::new()),
                connectivity_grace: Mutex::new(DegradeGrace::default()),
                executing: Mutex::new(HashSet::new()),
                #[cfg(test)]
                cancel_seam: Mutex::new(None),
                links: OnceLock::new(),
                http: reqwest::Client::builder()
                    .pool_max_idle_per_host(2)
                    .pool_idle_timeout(std::time::Duration::from_secs(10))
                    .connect_timeout(std::time::Duration::from_secs(15))
                    .read_timeout(std::time::Duration::from_secs(30))
                    .timeout(std::time::Duration::from_secs(30))
                    .build()
                    .unwrap_or_else(|_| reqwest::Client::new()),
            }),
        }
    }

    /// Every background task rides the tracker, raced against the shutdown
    /// token: the loops' own exits stay authoritative in normal operation;
    /// the token is the retirement override.
    fn spawn_worker(&self, fut: impl std::future::Future<Output = ()> + Send + 'static) {
        let cancel = self.inner.shutdown.clone();
        self.inner.tasks.spawn(async move {
            tokio::select! {
                _ = cancel.cancelled() => {}
                _ = fut => {}
            }
        });
    }

    /// `spawn_worker` for sites that pre-resolve a runtime handle (callers
    /// reachable from bare sync contexts, where `tasks.spawn` would panic).
    fn spawn_worker_on(
        &self,
        runtime: &tokio::runtime::Handle,
        fut: impl std::future::Future<Output = ()> + Send + 'static,
    ) {
        let cancel = self.inner.shutdown.clone();
        self.inner.tasks.spawn_on(
            async move {
                tokio::select! {
                    _ = cancel.cancelled() => {}
                    _ = fut => {}
                }
            },
            runtime,
        );
    }

    /// The sessions engine, once wired. `None` before assembly or after
    /// `shutdown_workers` — callers treat both as "executor unavailable".
    fn sessions(&self) -> Option<SessionsEngine> {
        lock(&self.inner.sessions).clone()
    }

    /// Entered by a drain that may start work; `None` while quiesced. Count
    /// first, check second (both SeqCst): a quiesce that set its flag then
    /// either sees this drain counted or this drain sees the flag.
    fn dispatch_guard(&self) -> Option<DispatchGuard> {
        self.inner.dispatching.fetch_add(1, Ordering::SeqCst);
        let guard = DispatchGuard(self.inner.dispatching.clone());
        (!self.inner.quiesced.load(Ordering::SeqCst)).then_some(guard)
    }

    /// Before a Cloud sleep stops this engine: start nothing the stop would
    /// cut off. Commands arriving from here on stay pending in their chat's
    /// room and run on the woken machine (its boot reconcile finds them).
    /// `Err(why)` when a turn is in flight or a command is already waiting:
    /// the sleep is declined and work resumes at once. A quiesce the stop
    /// never follows lifts itself after [`QUIESCE_LEASE`].
    pub async fn quiesce_for_sleep(&self) -> Result<(), String> {
        let generation = self.inner.quiesce_generation.fetch_add(1, Ordering::SeqCst) + 1;
        self.inner.quiesced.store(true, Ordering::SeqCst);
        // Drains already past their check finish dispatching first.
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
        while self.inner.dispatching.load(Ordering::SeqCst) > 0 {
            if tokio::time::Instant::now() >= deadline {
                self.lift_quiesce();
                return Err("work is still being dispatched".into());
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        let running = self
            .sessions()
            .map_or(0, |sessions| sessions.active_count());
        // Sleeping stops the engine, and a parked chat's subagents with it.
        let background = self
            .sessions()
            .map_or(0, |sessions| sessions.background_count());
        let busy = if running > 0 {
            Some(format!("{running} chat(s) have a turn in flight"))
        } else if background > 0 {
            Some(format!("{background} chat(s) have background work running"))
        } else if self.has_waiting_commands() {
            Some("a message is waiting to run".to_string())
        } else {
            None
        };
        if let Some(why) = busy {
            self.lift_quiesce();
            return Err(why);
        }
        if let Err(why) = self.checkpoint_relayed_chats_for_sleep().await {
            self.lift_quiesce();
            return Err(why);
        }
        let host = self.clone();
        self.spawn_worker(async move {
            tokio::time::sleep(QUIESCE_LEASE).await;
            if host.inner.quiesce_generation.load(Ordering::SeqCst) == generation {
                tracing::warn!(
                    "quiesced for a sleep that never stopped this engine; resuming work"
                );
                host.lift_quiesce();
            }
        });
        Ok(())
    }

    /// Start no new work until [`Self::lift_quiesce`]: a new version trying out
    /// an update, whose changes may yet be undone. Controls keep working, as
    /// they do in a quiesce, and what queues meanwhile runs when it's lifted.
    pub fn hold_work(&self) {
        self.inner.quiesced.store(true, Ordering::SeqCst);
    }

    /// End a quiesce and run everything that queued meanwhile. A boot that held
    /// work has done its recovery by now, whatever it was holding for.
    pub fn lift_quiesce(&self) {
        self.inner.boot_recovery_finished.store(true, Ordering::Release);
        if !self.inner.quiesced.swap(false, Ordering::SeqCst) {
            return;
        }
        let handles: Vec<_> = lock(&self.inner.handles).values().cloned().collect();
        for handle in handles {
            let host = self.clone();
            self.spawn_worker(async move {
                host.drain_commands(&handle).await;
                host.drain_queue(&handle).await;
            });
        }
    }

    /// Boot recovery reads this disk, and a machine that died can come back
    /// with a disk older than its chat's room: a turn that was running then
    /// has no open journal here, so recovery never saw it. Once the room has
    /// caught up, a reply still streaming from this device with no run behind
    /// it, or a message marked delivered that this disk's ledger has never
    /// heard of, is such a turn. It says so; a message still pending just runs.
    async fn settle_rolled_back_turn(&self, weak: Weak<ChatDocHandle>) {
        const CATCH_UP_WAIT: std::time::Duration = std::time::Duration::from_secs(120);
        let deadline = tokio::time::Instant::now() + CATCH_UP_WAIT;
        let handle = loop {
            let Some(handle) = weak.upgrade() else {
                return;
            };
            let caught_up = self.inner.config.edge.is_none()
                || lock(&handle.chat2).as_ref().is_some_and(|c| c.caught_up());
            if caught_up {
                break handle;
            }
            drop(handle);
            if tokio::time::Instant::now() >= deadline {
                return; // the next boot looks again
            }
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        };
        let Some(sessions) = self.sessions() else {
            return;
        };
        if !self.is_host(&handle.chat_id)
            || sessions.has_run(&handle.chat_id)
            || sessions.reviving(&handle.chat_id)
        {
            return;
        }
        let Ok(commands) = handle.doc.read_commands() else {
            return;
        };
        let is_processed = |id: &str| self.inner.store.is_processed(id).unwrap_or(true);
        // Running or about to: this isn't a lost turn.
        if commands.iter().any(|c| {
            c.status == SessionCommandStatus::Pending || lock(&self.inner.executing).contains(&c.id)
        }) {
            return;
        }
        let stamped = match handle.mark_abandoned_streams(ROLLED_BACK_NOTE) {
            Ok(stamped) => stamped,
            Err(err) => {
                tracing::warn!(chat = %handle.chat_id, error = %err, "settling a lost turn failed");
                return;
            }
        };
        if !stamped.is_empty() {
            tracing::warn!(chat = %handle.chat_id, "a turn was lost with this machine's disk");
            return;
        }
        let Some(last) = handle
            .doc
            .read_last_entry()
            .ok()
            .flatten()
            .filter(|entry| entry.role == MessageRole::User)
        else {
            return;
        };
        let lost = commands.iter().any(|c| {
            matches!(&c.payload, SessionCommandPayload::Run { message_id, .. } if *message_id == last.id)
                && c.status == SessionCommandStatus::Applied
                && !is_processed(&c.id)
        });
        if lost {
            tracing::warn!(chat = %handle.chat_id, "a turn was lost with this machine's disk");
            if let Err(err) = handle.note_turn_failure(&last.id, ROLLED_BACK_NOTE) {
                tracing::warn!(chat = %handle.chat_id, error = %err, "noting a lost turn failed");
            }
        }
    }

    /// A hosted chat has a command no drain has executed yet.
    pub(crate) fn has_waiting_commands(&self) -> bool {
        let handles: Vec<_> = lock(&self.inner.handles).values().cloned().collect();
        let is_processed = |id: &str| self.inner.store.is_processed(id).unwrap_or(false);
        handles.iter().any(|handle| {
            self.is_host(&handle.chat_id)
                && handle.doc.read_commands().is_ok_and(|commands| {
                    commands
                        .iter()
                        .any(|c| c.status == SessionCommandStatus::Pending && !is_processed(&c.id))
                })
        })
    }

    /// Wire the sessions engine (engine assembly; see `SessionsEngine::set_doc_host`).
    pub fn set_sessions(&self, sessions: SessionsEngine) {
        let statuses = sessions.watch_sessions();
        {
            // First set wins (the OnceLock contract this slot replaced).
            let mut slot = lock(&self.inner.sessions);
            if slot.is_none() {
                *slot = Some(sessions);
            }
        }
        // Commands may already be pending in warm-opened docs.
        let handles: Vec<_> = lock(&self.inner.handles).values().cloned().collect();
        for handle in handles {
            let host = self.clone();
            self.spawn_worker(async move {
                host.drain_commands(&handle).await;
                host.drain_queue(&handle).await;
            });
        }
        self.spawn_queue_flush_watcher(statuses);
    }

    /// The turn-end hook for held messages. Doc changes drive `drain_queue` for
    /// everything else, but a turn ENDING is not a doc change the queue can
    /// see — so watch session status instead and re-drain the warm chats that
    /// may have something to send. A drain is not free even with nothing
    /// queued: it starts with the host lookup (a registry row read), and this
    /// fires for every warm chat on every status change of any session. So a
    /// chat [`ChatDocHandle::queue_idle`] (no queue turn to read, no recovery
    /// freeze, nothing queued) is passed over, which is exactly when a drain
    /// would change nothing.
    fn spawn_queue_flush_watcher(&self, mut statuses: watch::Receiver<Vec<zeron_proto::Session>>) {
        let host = self.clone();
        self.spawn_worker(async move {
            while statuses.changed().await.is_ok() {
                let handles: Vec<_> = lock(&host.inner.handles).values().cloned().collect();
                for handle in handles {
                    // This runs for every warm chat on every status change of
                    // any session. A chat with nothing for a drain to do skips
                    // it, and with it the host lookup every drain starts with
                    // (a registry row read).
                    if handle.queue_idle() {
                        continue;
                    }
                    host.drain_queue(&handle).await;
                }
            }
        });
    }

    /// Retire this host's workers (runtime replacement, e.g. sign-out): cancel
    /// and await every spawned task, drop every open chat handle (ending the
    /// weak-keyed room/join loops and watcher streams), and sever the sessions
    /// back-edge so the replaced engine graph can actually drop. Idempotent.
    pub async fn shutdown_workers(&self) {
        self.inner.shutdown.cancel();
        self.inner.tasks.close();
        self.inner.tasks.wait().await;
        // Stop room actors before the final snapshot so shutdown does not
        // leave a scheduled debounce behind an already-dropped document.
        let clients: Vec<_> = lock(&self.inner.handles)
            .values()
            .filter_map(|handle| lock(&handle.chat2).take())
            .collect();
        futures::future::join_all(clients.into_iter().map(|client| client.shutdown())).await;
        // Snapshot open docs BEFORE releasing their handles: the handles map
        // holds the only strong doc refs, and an unflushed doc dies with it.
        let host = self.clone();
        if let Err(error) = tokio::task::spawn_blocking(move || host.flush_all()).await {
            tracing::error!(%error, "shutdown snapshot flush failed");
        }
        // Take the map under the lock, drop the handles outside it.
        let handles = std::mem::take(&mut *lock(&self.inner.handles));
        drop(handles);
        lock(&self.inner.seeding).clear();
        lock(&self.inner.seed_waiting).clear();
        lock(&self.inner.sessions).take();
    }

    /// Freeze every open queue before settling live runs during shutdown.
    /// Interrupting a run publishes Idle, which normally wakes the turn-end
    /// queue drainer; without this barrier quitting the host could promote a
    /// queued row in the narrow window before workers are retired.
    ///
    /// For good: a send still on its way as this is called (a Run or Steer, a
    /// row sent now) thaws its queue when a run has taken it, and a chat opened
    /// since starts unfrozen, so each freeze alone could be lifted again before
    /// the engine is down. The rows wait in their queues for the next start. No
    /// lock is waited for, lest a stuck delivery hold the shutdown up: a row
    /// already out of its queue still goes where it was going.
    pub fn pause_all_queues(&self) {
        self.inner.queues_closed.store(true, Ordering::SeqCst);
        let handles: Vec<_> = lock(&self.inner.handles).values().cloned().collect();
        for handle in handles {
            handle.queue_paused.store(true, Ordering::Release);
        }
    }

    /// The engine is going down ([`Self::pause_all_queues`]).
    fn queues_closed(&self) -> bool {
        self.inner.queues_closed.load(Ordering::SeqCst)
    }

    /// Refused before its row is taken, which stays where it is in the queue.
    fn refuse_if_queues_closed(&self) -> Result<(), EngineError> {
        if self.queues_closed() {
            return Err(EngineError::Other("the engine is shutting down; the message remains queued".into()));
        }
        Ok(())
    }

    /// Test-only retirement sentinel: reports true once the doc-host graph
    /// has actually been freed.
    #[doc(hidden)]
    pub fn retirement_probe(&self) -> Box<dyn Fn() -> bool + Send + Sync> {
        let weak = Arc::downgrade(&self.inner);
        Box::new(move || weak.upgrade().is_none())
    }

    /// Wire the repos engine (engine assembly) — worktree materialization for
    /// Run commands carrying a [`zeron_proto::WorktreeSpec`].
    pub fn set_repos(&self, repos: crate::repos::Repos) {
        let _ = self.inner.repos.set(repos);
    }

    pub fn set_project_action_runtime(
        &self,
        project_actions: ProjectActionsStore,
        terminals: Terminals,
    ) {
        let _ = self
            .inner
            .project_action_runtime
            .set((project_actions, terminals));
    }

    /// Wire the uploads store (engine assembly) — `pending://` ref resolution
    /// and the transfer-read jail.
    pub fn set_uploads(&self, uploads: crate::uploads::Uploads) {
        let _ = self.inner.uploads.set(uploads);
        // Sends still held for their attachment bytes pick up where they were.
        // Here because they read those bytes from this store.
        if tokio::runtime::Handle::try_current().is_ok() {
            self.resume_held_sends();
        }
    }

    /// Wire the peer-link cache (engine assembly, edge runtimes only) — the
    /// transport for queued attachment transfers to a remote host.
    pub fn set_links(&self, links: Arc<zeron_rpc::LinkCache>) {
        let _ = self.inner.links.set(links);
    }

    /// Boot recovery has been through every chat it cut off, and each it means
    /// to pick back up is marked: queues it restored can go now, or after those
    /// turns.
    pub fn boot_recovery_finished(&self) {
        self.inner.boot_recovery_finished.store(true, Ordering::Release);
        self.kick_drains();
    }

    /// A Cloud machine restarts on every wake, which nobody there asked for or
    /// sees, so a message queued before a sleep or a kill was meant to go, and
    /// frozen it would wait for a prompt that may never come. Not ahead of a turn
    /// the kill cut off, though: boot recovery brings that back first, and a row
    /// sent now would read to it as the chat having moved on.
    fn thaw_recovered_queue(&self, handle: &ChatDocHandle, sessions: &SessionsEngine) {
        if !handle.queue_frozen_by_recovery.load(Ordering::Acquire)
            || !zeron_proto::is_cloud_device(&self.inner.config.device_id, "")
            || !self.inner.boot_recovery_finished.load(Ordering::Acquire)
            || sessions.revival_pending(&handle.chat_id)
        {
            return;
        }
        if handle.queue_frozen_by_recovery.swap(false, Ordering::AcqRel) {
            handle.queue_paused.store(false, Ordering::Release);
        }
    }

    /// Re-evaluate every open chat's commands and queue NOW. Called after an
    /// upload commit lands bytes on this device: a Run or queued row deferred
    /// on those bytes (`pending://` refs not yet on disk) becomes executable
    /// the moment its transfer completes — event-driven, not timer luck.
    pub fn kick_drains(&self) {
        let handles: Vec<Arc<ChatDocHandle>> =
            lock(&self.inner.handles).values().cloned().collect();
        for handle in handles {
            let host = self.clone();
            self.spawn_worker(async move {
                host.drain_commands(&handle).await;
                host.drain_queue(&handle).await;
            });
        }
    }

    /// Wire the workspace host (engine assembly) — the source of chat-ownership rows.
    pub fn set_workspace(&self, workspace: WorkspaceHost) {
        let chats = workspace.watch_chats();
        if self.inner.workspace.set(workspace).is_ok() {
            self.spawn_cutover_watcher(chats);
            self.spawn_migration_sweep();
            self.kick_sync();
            self.inner.remote_wake_kick.notify_one();
        }
    }

    /// Host migration sweep: proactively seed this device's own s2 chats
    /// onto chat2, one per tick. The lazy open()-triggered seed could never
    /// fire in real usage — idle chats are never opened, a headless host's
    /// only opens are nudges (which arrive exactly when a run starts), and
    /// viewing a chat used to pin it. Every safety gate stays (s2 room
    /// joined, 2s frontier quiet, no live writer, no pending commands,
    /// frontier seal at the flip) — only the trigger changes: the host owns
    /// migrating its chats. Aborted seeds retry after a gap; a migrated
    /// fleet makes the tick a cheap no-op scan.
    fn spawn_migration_sweep(&self) {
        const TICK: std::time::Duration = std::time::Duration::from_secs(30);
        const RETRY_GAP_MS: i64 = 10 * 60 * 1000;
        let host = self.clone();
        self.spawn_worker(async move {
            let mut attempted: HashMap<String, i64> = HashMap::new();
            loop {
                tokio::time::sleep(TICK).await;
                let Some(edge) = host.inner.config.edge.clone() else {
                    return; // edge-less engine: nothing to migrate onto
                };
                let Some(ws) = host.workspace() else { continue };
                let chats: Vec<Arc<zeron_proto::Chat>> = ws.watch_chats().borrow().clone();
                let device = host.inner.config.device_id.clone();
                let now = now_ms();
                let candidate = chats.into_iter().find(|c| {
                    c.device_id == device
                        && c.room_gen.unwrap_or(1) < 2
                        && !attempted
                            .get(&c.id)
                            .is_some_and(|t| now - *t <= RETRY_GAP_MS)
                });
                let Some(chat) = candidate else { continue };
                attempted.insert(chat.id.clone(), now);
                // A cached (warm) handle never re-enters open()'s build path,
                // so arm the quiet-waiter directly; a cold chat opens, which
                // arms it on the way up.
                let cached = lock(&host.inner.handles).get(&chat.id).cloned();
                match cached {
                    Some(handle) => {
                        if handle.room_gen < 2 && !handle.retired.load(Ordering::Relaxed) {
                            tracing::debug!(chat = %chat.id, "migration sweep: arming seed on warm s2 chat");
                            host.spawn_chat2_seed_when_quiet(edge, &chat.id, &handle);
                        }
                    }
                    None => {
                        tracing::debug!(chat = %chat.id, "migration sweep: opening cold s2 chat to seed");
                        if let Err(err) = host.open(&chat.id) {
                            tracing::warn!(chat = %chat.id, error = %err, "migration sweep open failed");
                        }
                    }
                }
            }
        });
    }

    /// Live cutover convergence: when a registry chat row flips to roomGen 2
    /// while this device holds an s2-mode handle, retire it NOW — a viewer
    /// watching the chat at flip time otherwise stays frozen on the dead s2
    /// room until they happen to reopen (the host writes only to chat2 from
    /// the flip on). Dropping the handle ends the watch streams cleanly; the
    /// UI's transcript/standing watches resubscribe and the fresh open takes
    /// the chat2 adopt path. A handle with a LIVE local writer (a running
    /// turn's doc ref) is left alone — the host never flips mid-run, and a
    /// racing writer must never lose its doc out from under it.
    fn spawn_cutover_watcher(&self, mut chats: watch::Receiver<Vec<Arc<zeron_proto::Chat>>>) {
        let host = self.clone();
        self.spawn_worker(async move {
            loop {
                if chats.changed().await.is_err() {
                    return; // workspace host gone (shutdown)
                }
                let flipped: Vec<String> = chats
                    .borrow_and_update()
                    .iter()
                    .filter(|c| c.room_gen.unwrap_or(1) >= 2)
                    .map(|c| c.id.clone())
                    .collect();
                if flipped.is_empty() {
                    continue;
                }
                let mut dropped: Vec<String> = Vec::new();
                let mut stuck_live: Vec<(String, Arc<ChatDocHandle>)> = Vec::new();
                {
                    let mut handles = lock(&host.inner.handles);
                    for chat_id in flipped {
                        let Some(handle) = handles.get(&chat_id) else {
                            continue;
                        };
                        if handle.room_gen >= 2 {
                            continue; // already chat2-mode
                        }
                        let live_writer = Arc::strong_count(&handle.doc) > 1;
                        if live_writer {
                            // A run is writing into this s2 doc while the
                            // registry already says chat2 — the born-gen2
                            // race (this open beat its own CreateChat mint,
                            // 2026-08-11: transcript never reached any other
                            // device). No thin lineage exists on disk yet,
                            // so retiring here would suppress the doc's only
                            // persistence and abort the quiet-seed. Leave it
                            // live; seed once the run quiesces — the seed
                            // posts the chat2 checkpoint, persists the thin
                            // lineage, and retires the handle itself.
                            stuck_live.push((chat_id, handle.clone()));
                            continue;
                        }
                        handle.retired.store(true, Ordering::Relaxed);
                        handles.remove(&chat_id);
                        tracing::info!(chat = %chat_id,
                            "s2 handle dropped on chat2 cutover; watchers resubscribe onto the new room");
                        dropped.push(chat_id);
                    }
                }
                for (chat_id, handle) in stuck_live {
                    if host.is_host(&chat_id)
                        && let Some(edge) = host.inner.config.edge.clone()
                    {
                        host.spawn_chat2_seed_when_quiet(edge, &chat_id, &handle);
                    }
                }
                // Watchers resubscribe on their own — but a NUDGE-opened
                // handle has none, and its s2 room never carried the queued
                // command anyway (the sender pushed to chat2). On a born-
                // chat2 chat the nudge beats the registry row by design
                // (direct HTTP vs room sync), so the first open lands here
                // and dying silently strands the first message until the
                // next nudge — every new remote session's first send sat
                // ~30s+ until the user re-sent (user report). If we host
                // the chat, reopen NOW: the fresh open dials the chat2
                // room and the change-driven drain executes the command.
                for chat_id in dropped {
                    if !host.is_host(&chat_id) {
                        continue;
                    }
                    match host.open(&chat_id) {
                        Ok(_) => tracing::info!(chat = %chat_id,
                            "reopened as chat2 after cutover drop (host, pending work possible)"),
                        Err(err) => tracing::warn!(chat = %chat_id, error = %err,
                            "chat2 reopen after cutover drop failed"),
                    }
                }
            }
        });
    }

    /// The workspace host, once wired (tests may assemble a DocHost without one).
    pub fn workspace(&self) -> Option<&WorkspaceHost> {
        self.inner.workspace.get()
    }

    pub fn device_id(&self) -> &str {
        &self.inner.config.device_id
    }

    /// Open (or return) the chat's doc handle: load the local snapshot (or init fresh),
    /// start the change-driven task, and request budgeted sync when configured.
    pub fn open(&self, chat_id: &str) -> Result<Arc<ChatDocHandle>, EngineError> {
        let handle = self.open_local(chat_id)?;
        self.activate_sync(&handle);
        Ok(handle)
    }

    /// Explicit viewport navigation; automatic watch retries and MCP reads use
    /// `open` instead. The sequence also orders focuses in the same millisecond.
    pub fn focus_chat(&self, chat_id: &str) -> Result<(), EngineError> {
        let handle = self.open_local(chat_id)?;
        let focus = self.inner.focus_clock.fetch_add(1, Ordering::AcqRel) + 1;
        handle.last_focus.fetch_max(focus, Ordering::AcqRel);
        self.activate_sync(&handle);
        Ok(())
    }

    /// Materialize one authoritative local document without acquiring a network
    /// connection. Durable publication is installed before exposing any writer.
    pub fn open_local(&self, chat_id: &str) -> Result<Arc<ChatDocHandle>, EngineError> {
        // A chat with no id has no room to sync with: it dialed one forever.
        if chat_id.is_empty() {
            return Err(EngineError::Other("a chat needs an id".into()));
        }
        // The registry names the sync room generation (docs/chat2-sync.md
        // M2): absent row / absent field = legacy s2. Read it BEFORE the
        // cached-handle check — a cached s2-mode handle for a chat another
        // device has since cut over to chat2 would otherwise serve its frozen
        // fat lineage forever (the host writes only to the chat2 room now;
        // this device's s2 room has gone permanently silent).
        let chat_row = self
            .workspace()
            .and_then(|w| w.chat(chat_id).ok().flatten());
        // A row that EXISTS without `roomGen` is a pre-cutover legacy chat
        // (gen 1). A MISSING row is a chat being born right now: its
        // CreateChat mint (which stamps roomGen 2) is racing this open —
        // the composer attaches the transcript watch before its own mutate
        // lands, and a nudge beats registry sync by design. Defaulting the
        // absent row to 1 minted brand-new s2 rooms post-cutover: the host
        // ran the whole session against a room no other device reads (they
        // follow the row's gen 2 to an empty chat2 room), the run's live doc
        // ref blocked every heal, and the transcript never synced anywhere
        // (2026-08-11).
        let registry_gen = match chat_row.as_ref() {
            Some(row) => row.room_gen.unwrap_or(1),
            None => 2,
        };
        {
            let mut handles = lock(&self.inner.handles);
            if let Some(handle) = handles.get(chat_id) {
                let stale = registry_gen >= 2 && handle.room_gen < 2;
                if (stale || handle.retired.load(Ordering::Relaxed)) && !self.pinned(handle) {
                    // A seed flipped this chat under a cached fat handle
                    // (review B1): drop it so this open converges onto the
                    // thin lineage + chat2 room. Retire only at the drop:
                    // marking a PINNED stale handle retired while it kept
                    // serving suppressed the only persistence a stuck-live
                    // doc had and aborted its quiet-seed (born-gen2 race,
                    // 2026-08-11) — the cutover watcher and the seed itself
                    // own converging pinned handles.
                    handle.retired.store(true, Ordering::Relaxed);
                    handles.remove(chat_id);
                } else {
                    handle.touch();
                    return Ok(handle.clone());
                }
            }
        }
        // This chat's own: a cold open of another chat, or another chat's
        // eviction flush, never holds this one up.
        let opening = self.inner.opening.hold(chat_id);
        if let Some(handle) = lock(&self.inner.handles).get(chat_id) {
            handle.touch();
            return Ok(handle.clone());
        }
        // B2/M5 guard: the LOCAL epoch is the second cutover signal. A crash
        // between the thin save and the registry flip (or a not-yet-synced
        // registry) must NOT route an epoch-2 doc back onto s2 — the s2
        // room's fat doc would merge into the unrelated thin lineage and
        // duplicate every message. Local epoch >= 2 forces the chat2 branch
        // and best-effort completes the flip.
        self.inner.document_loads.fetch_add(1, Ordering::Relaxed);
        let stored = self.inner.store.load_snapshot_with_cursor(chat_id)?;
        let stored_epoch = stored.as_ref().map(|(_, _, e)| *e).unwrap_or(0);
        let room_gen = if stored_epoch >= crate::chat2_host::CHAT2_DOC_EPOCH {
            if registry_gen < 2
                && let Some(ws) = self.workspace()
            {
                let _ = ws.set_chat_room_gen(chat_id, 2);
                tracing::info!(chat = %chat_id,
                    "completed interrupted chat2 flip (local epoch 2, registry said s2)");
            }
            2
        } else {
            registry_gen
        };
        let deferred_adoption = room_gen >= 2
            && stored_epoch < crate::chat2_host::CHAT2_DOC_EPOCH
            && self.inner.config.edge.is_none()
            && stored.is_some();
        let mut snapshot_len = 0usize;
        let mut chat2_cursor = 0u64;
        let mut requeue_commands: Vec<SessionCommandEntry> = Vec::new();
        let doc = if room_gen >= 2 {
            match stored {
                Some((bytes, cursor, epoch)) if epoch >= crate::chat2_host::CHAT2_DOC_EPOCH => {
                    snapshot_len = bytes.len();
                    chat2_cursor = cursor;
                    let raw = loro::LoroDoc::new();
                    raw.import(&bytes)
                        .map_err(|e| EngineError::Other(format!("snapshot import failed: {e}")))?;
                    SessionDoc::from_doc(raw)
                }
                Some((bytes, _cursor, epoch)) if self.inner.config.edge.is_none() => {
                    // Offline/edge-less: adopting would blank a readable
                    // transcript with no way to catch up (review B4). Keep
                    // the old doc read-only-ish; the adopt runs on the next
                    // online open.
                    tracing::info!(chat = %chat_id, old_epoch = epoch,
                        "chat2 adopt deferred (no edge configured)");
                    snapshot_len = bytes.len();
                    let raw = loro::LoroDoc::new();
                    raw.import(&bytes)
                        .map_err(|e| EngineError::Other(format!("snapshot import failed: {e}")))?;
                    SessionDoc::from_doc(raw)
                }
                Some((bytes, _cursor, epoch)) => {
                    // M3 discard-and-adopt: this device's doc predates the
                    // chat2 lineage. Keep the old snapshot under a suffixed
                    // id for rollback, carry over OUR OWN unresolved
                    // commands, and start fresh — the chat2 catch-up
                    // (checkpoint + rows) repopulates the transcript. This
                    // is the self-repair path: no user action, ever.
                    tracing::info!(chat = %chat_id, old_epoch = epoch,
                        "chat2 adopt: discarding pre-chat2 local doc (rollback copy kept)");
                    let rollback_id = format!("{chat_id}.pre-chat2");
                    // A re-adopt after a mid-catch-up crash reruns this path
                    // with a near-empty doc under `chat_id` — the FIRST
                    // rollback copy is the real transcript; never overwrite
                    // it (review B5).
                    if matches!(self.inner.store.load_snapshot(&rollback_id), Ok(None)) {
                        let _ = self.inner.store.save_snapshot(&rollback_id, &bytes);
                    }
                    if let Ok(raw) = {
                        let old = loro::LoroDoc::new();
                        old.import(&bytes).map(|_| old)
                    } {
                        let old_doc = SessionDoc::from_doc(raw);
                        if let Ok(commands) = old_doc.read_commands() {
                            requeue_commands = commands
                                .into_iter()
                                .filter(|c| {
                                    c.status == SessionCommandStatus::Pending
                                        && c.issued_by == self.inner.config.device_id
                                })
                                .collect();
                        }
                    }
                    SessionDoc::init(chat_id)?
                }
                None => {
                    // Born on chat2 (or a cold reader's first open): stamp
                    // the epoch-2 lineage NOW. Plain snapshot saves preserve
                    // an existing row's epoch but default a NEW row to 0 —
                    // without this stamp, the next open reads "pre-chat2
                    // doc" and the M3 adopt DISCARDS everything written
                    // since (caught by the restart_resume suite: first-turn
                    // transcripts vanished on reopen).
                    let doc = SessionDoc::init(chat_id)?;
                    if let Ok(snapshot) = doc.export_snapshot() {
                        let _ = self.inner.store.save_snapshot_with_cursor(
                            chat_id,
                            &snapshot,
                            0,
                            crate::chat2_host::CHAT2_DOC_EPOCH,
                        );
                    }
                    doc
                }
            }
        } else {
            match stored {
                Some((bytes, _, _)) => {
                    snapshot_len = bytes.len();
                    let raw = loro::LoroDoc::new();
                    raw.import(&bytes)
                        .map_err(|e| EngineError::Other(format!("snapshot import failed: {e}")))?;
                    SessionDoc::from_doc(raw)
                }
                None => SessionDoc::init(chat_id)?,
            }
        };
        // Parked rows replayed in full: retire them after a save covers them.
        let mut parked_retirement: Option<(String, i64)> = None;
        // Recover committed outgoing operations even when the snapshot debounce
        // did not run before a crash. Imported updates do not echo as local writes.
        if room_gen >= 2 {
            for (_, bytes) in self.inner.store.pending_chat_updates(chat_id)? {
                doc.import(&bytes)
                    .map_err(|e| EngineError::Other(e.to_string()))?;
            }
            // The same for what a crash left unsaved of what came by relay. A row
            // this build can't read is skipped, as a stored row would be.
            let (received, _) = self.inner.store.pending_chat_inbox(chat_id)?;
            for bytes in received {
                if let Err(err) = doc.import(&bytes) {
                    tracing::warn!(chat = %chat_id, error = %err, "chat relay: couldn't replay a kept update");
                }
            }
            // Updates that came ahead of their history. Once all of them are in, none
            // is needed again; until then all stay.
            let parked_key = crate::chat2_host::parked_inbox(chat_id);
            let (parked, newest) = self.inner.store.pending_chat_inbox(&parked_key)?;
            if !parked.is_empty() {
                let mut waiting = false;
                for bytes in &parked {
                    match doc.import(bytes) {
                        Ok(status) => waiting |= status.pending.is_some(),
                        Err(err) => tracing::warn!(chat = %chat_id, error = %err, "chat relay: couldn't replay a parked update"),
                    }
                }
                // Retired only once a save holds them (below): until then
                // these ops are in memory only, and the rows their one copy.
                if !waiting {
                    parked_retirement = Some((parked_key, newest));
                }
            }
        }
        let doc = Arc::new(doc);
        let persistence = (room_gen >= 2 && !deferred_adoption).then(|| {
            crate::chat_persistence::ChatPersistence::new(
                &doc,
                self.inner.store.clone(),
                chat_id.to_string(),
                chat2_cursor,
            )
        });
        if let Some((parked_key, newest)) = parked_retirement {
            // Imports at open precede the change subscription, so nothing
            // marks the doc dirty: save now, and let the rows go only if that
            // save landed (else they replay again at the next open).
            match &persistence {
                Some(persistence) => {
                    persistence.dirty(true);
                    persistence.flush_sync();
                    if persistence.is_clean() {
                        self.inner.store.retire_chat_inbox(&parked_key, newest)?;
                    }
                }
                None => tracing::info!(chat = %chat_id, "parked updates replayed; kept until a chat2 save holds them"),
            }
        }
        let changed_persistence = persistence.clone();

        let (changed_tx, changed_rx) = watch::channel(0u64);
        let (messages_tx, _) = watch::channel(TranscriptSnapshot::default());
        let transcript_history = Arc::new(Mutex::new(
            crate::transcript_history::TranscriptHistory::default(),
        ));
        let history = transcript_history.clone();
        let watched = messages_tx.clone();
        let weak_doc = Arc::downgrade(&doc);
        let sub = doc.doc().subscribe_root(Arc::new(move |diff| {
            // This callback runs before the change worker can publish. The
            // import origin belongs to the event, so concurrent local commits
            // cannot inherit a remote replay's presentation classification.
            if watched.receiver_count() > 0 {
                if let Some(doc) = weak_doc.upgrade() {
                    lock(&history).observe(doc.doc(), &diff);
                }
            } else {
                *lock(&history) = Default::default();
            }
            if let Some(persistence) = &changed_persistence {
                persistence.dirty(false);
            }
            changed_tx.send_modify(|v| *v = v.wrapping_add(1));
        }));
        // The mirror starts dirty and empty; watch_messages materializes it
        // once on attach instead of maintaining an unwatched transcript.
        let initial_queue = doc.read_queue().unwrap_or_default();
        // A queue already present when a handle is materialized came from a
        // persisted snapshot (or a synced checkpoint), not from a prompt the
        // user submitted to this live engine. Keep that recovered work frozen
        // until an explicit prompt / Send now / Steer action thaws it. Rows
        // appended after the handle exists retain the normal automatic drain.
        // A Cloud machine thaws it itself (`thaw_recovered_queue`).
        let recovered_queue_pending = !initial_queue.is_empty();
        let (queue_tx, _) = watch::channel(initial_queue);

        // Reads keep the transcript's entries only while someone watches it
        // (`watch_messages`); until then each read reads it whole, as ever.
        doc.set_keep_read_cache(false);
        let handle = Arc::new(ChatDocHandle {
            chat_id: chat_id.to_string(),
            device_id: self.inner.config.device_id.clone(),
            doc: doc.clone(),
            sync_kick: self.inner.sync_kick.clone(),
            unwatch_waiter: Arc::new(AtomicBool::new(false)),
            unwatch_cancel: CancellationToken::new(),
            runtime: tokio::runtime::Handle::try_current().ok(),
            messages_tx,
            transcript_import: Mutex::default(),
            transcript_history,
            queue_tx,
            changes: changed_rx.clone(),
            drain_lock: tokio::sync::Mutex::new(()),
            under_way: Mutex::default(),
            left_rows: Mutex::default(),
            renamed_sends: Mutex::new(Vec::new()),
            command_drain_lock: tokio::sync::Mutex::new(()),
            agent_sends: Mutex::new(()),
            steered_rows: Mutex::new(Vec::new()),
            held_sends: Mutex::new(HashMap::new()),
            stopped_by: Mutex::new(None),
            relayed_prompts: Mutex::new(Vec::new()),
            queue_paused: AtomicBool::new(recovered_queue_pending),
            queue_frozen_by_recovery: AtomicBool::new(recovered_queue_pending),
            queue_turn_since: AtomicI64::new(0),
            mirror_dirty: AtomicBool::new(true),
            last_access: AtomicI64::new(now_ms()),
            last_focus: AtomicU64::new(0),
            sync_focus_served: AtomicU64::new(0),
            snapshot_bytes: AtomicUsize::new(snapshot_len),
            room_gen,
            retired: AtomicBool::new(false),
            checkpointing: Arc::new(AtomicBool::new(false)),
            chat2: Mutex::new(None),
            sync_started: AtomicBool::new(false),
            sync_requested: AtomicBool::new(false),
            sync_background: AtomicBool::new(false),
            sync_last_started: AtomicI64::new(0),
            sync_wait_since: AtomicI64::new(0),
            sync_service_until: AtomicI64::new(0),
            sync_wake_version: AtomicI64::new(0),
            sync_wake_ticket: AtomicU64::new(0),
            wake_durable_mark: AtomicU64::new(0),
            wake_held_since: AtomicI64::new(0),
            sync_cancel: Mutex::new(CancellationToken::new()),
            writers: Arc::new(AtomicUsize::new(0)),
            persistence,
            chat2_pending_local: Mutex::new(Vec::new()),
            publication_failed: AtomicBool::new(false),
            chat2_local_sub: Mutex::new(None),
            relay: Mutex::new(None),
            _sub: sub,
        });
        // Snapshot recovery may restore several independently edited rows.
        // Each row needs its own checked expiry wake; otherwise a non-head
        // edit could remain displayed as live indefinitely.
        self.arm_existing_queue_edit_expiries(&handle);

        // Edge room join — offline-tolerant AND supervised. `ChatClient` only
        // self-reconnects AFTER a first successful join; a one-shot attempt
        // here (the pre-LRU design) left the doc silently local-only until
        // app restart whenever the dial hit a transient gap — a post-wake
        // network, `Auth::token()` momentarily `None` around a refresh, an
        // edge deploy. The LRU made that dice-roll constant (every reopen),
        // and a watched doc is pinned against eviction, so nothing ever
        // retried: the exact "transcript frozen until restart" report.
        // Retry on the workspace host's capped, jittered backoff; a system
        // wake redials immediately; eviction/purge ends the loop via `weak`.
        if self.inner.config.edge.is_some() && room_gen >= 2 {
            // Subscription BEFORE the dial (review B3): every local
            // commit lands in the client when connected, else in the
            // pending buffer the join drains — nothing composed during
            // (or before) the dial is lost to the room.
            // A one-time full replay heals history stranded by older clients.
            // Its durable marker is independent of the download cursor.
            if !self.inner.store.chat_outbox_initialized(chat_id)? {
                let updates = crate::chat2_host::publication_updates(doc.doc())
                    .map_err(EngineError::Other)?;
                self.inner.store.initialize_chat_outbox(chat_id, &updates)?;
            }
            let weak_push = Arc::downgrade(&handle);
            let publication_store = self.inner.store.clone();
            let publication_chat = chat_id.to_string();
            let publication_kick = self.inner.sync_kick.clone();
            // Concurrent commits can run their hooks out of order; this
            // device's ops still go out in commit order (OwnOpsOrder).
            let own_order = Mutex::new(crate::chat2_host::OwnOpsOrder::new(doc.doc()));
            let sub = doc
                .doc()
                .subscribe_local_update(Box::new(move |bytes: &Vec<u8>| {
                    if let Some(handle) = weak_push.upgrade() {
                        // The buffer push happens WHILE HOLDING the client
                        // lock (verify pass: releasing it between the None
                        // check and the push let the join's store+drain
                        // slip between, orphaning the update forever).
                        let client_guard = lock(&handle.chat2);
                        let relay_state = lock(&handle.relay).clone();
                        for bytes in lock(&own_order).order(handle.doc.doc(), bytes) {
                            let batch_id = uuid::Uuid::new_v4().to_string();
                            if let Err(err) = publication_store.enqueue_chat_update(&publication_chat, &batch_id, &bytes) {
                                handle.publication_failed.store(true, Ordering::Release);
                                lock(&handle.chat2_pending_local).push((batch_id.clone(), bytes.clone()));
                                // The dispatcher retries the durable write.
                                publication_kick.notify_one();
                                tracing::error!(chat = %publication_chat, %err, "chat2: durable outbox write failed");
                            }
                            if relay_state.as_ref().is_some_and(|state| state.publish_local(&batch_id, &bytes)) {
                                continue;
                            }
                            if let Some(client) = &*client_guard {
                                client.enqueue_batch(batch_id, bytes);
                            }
                        }
                    }
                    true
                }));
            *lock(&handle.chat2_local_sub) = Some(sub);
            // Re-queue survives the adopt: our own pending commands
            // become fresh entries in the new lineage (the
            // processed_commands ledger still guards double execution).
            // Committed AFTER the local-update subscription above — a
            // commit before it never enters the pending buffer or the
            // client, so the requeued command would sit in the local doc
            // and never reach the room (the host would never see it).
            for command in &requeue_commands {
                let _ = doc.queue_command(command);
            }
        }
        // Publish only after the durable subscription and bootstrap are installed.
        lock(&self.inner.handles).insert(chat_id.to_string(), handle.clone());
        drop(opening);
        self.kick_sync();
        self.spawn_worker(chat_task(self.clone(), Arc::downgrade(&handle), changed_rx));
        self.request_eviction();
        Ok(handle)
    }

    /// Connection lifetime is independent of the document and its outbox.
    /// Concurrent callers activate at most one supervisor for this handle.
    /// Called on the device control link. Acceptance never cold-opens a chat.
    pub fn enqueue_wakeup(&self, chat_id: &str) -> Result<(), EngineError> {
        self.inner
            .store
            .schedule_sync_job(chat_id, if chat_id == "*" { "reconcile" } else { "wake" })?;
        Ok(())
    }

    pub fn activate_sync(&self, handle: &Arc<ChatDocHandle>) {
        handle.sync_background.store(false, Ordering::Release);
        if !handle.sync_started.load(Ordering::Acquire) {
            let _ = handle.sync_wait_since.compare_exchange(
                0,
                now_ms(),
                Ordering::AcqRel,
                Ordering::Acquire,
            );
        }
        if self.inner.config.edge.is_some() && !self.inner.edge_disconnected.load(Ordering::Acquire)
        {
            handle.sync_requested.store(true, Ordering::Release);
            self.kick_sync();
        }
    }

    /// Run the sync dispatcher's next pass (at most one per
    /// [`SYNC_PASS_SPACING`]). Call after changing anything it reads that
    /// the store's own change signals don't cover.
    pub(crate) fn kick_sync(&self) {
        self.inner.sync_kick.notify_one();
    }

    /// Resolve an actual operation before reserving a client slot. Generation
    /// comes from the opened handle, including the local epoch override; an
    /// absent registry row is still the legitimate born-chat2 race.
    fn prepare_sync_admission(
        &self,
        handle: &ChatDocHandle,
        wake_version: Option<i64>,
    ) -> Result<Option<SyncAdmission>, EngineError> {
        if handle.room_gen >= 2 {
            return Ok(Some(SyncAdmission::Join));
        }
        let row = match self.workspace() {
            Some(workspace) => workspace.chat(&handle.chat_id)?,
            None => None,
        };
        match row {
            None => Ok(Some(SyncAdmission::Seed)),
            Some(row) if row.device_id == self.inner.config.device_id => {
                Ok(Some(SyncAdmission::Seed))
            }
            Some(row) if row.room_gen.unwrap_or(1) < 2 => {
                // Only retire the receipt examined before this decision. A
                // newer wake must survive, and outgoing updates are untouched.
                if let Some(version) = wake_version {
                    self.inner
                        .store
                        .complete_sync_job(&handle.chat_id, "wake", version)?;
                }
                handle.sync_requested.store(false, Ordering::Release);
                Ok(None)
            }
            // Registry cutover overtook a pinned legacy handle. Let the
            // cutover watcher replace it; do not lose its pending work.
            Some(_) => Ok(None),
        }
    }

    /// Cold candidates stay metadata-only until a connection can be admitted.
    /// Local epoch wins over an older registry row, exactly as in `open_local`.
    fn prepare_stored_sync_admission(
        &self,
        chat_id: &str,
        wake_version: Option<i64>,
    ) -> Result<Option<SyncAdmission>, EngineError> {
        if self.inner.store.snapshot_epoch(chat_id)? >= crate::chat2_host::CHAT2_DOC_EPOCH {
            return Ok(Some(SyncAdmission::Join));
        }
        let row = match self.workspace() {
            Some(ws) => ws.chat(chat_id)?,
            None => None,
        };
        match row {
            None => Ok(Some(SyncAdmission::Join)),
            Some(row) if row.room_gen.unwrap_or(1) >= 2 => Ok(Some(SyncAdmission::Join)),
            Some(row) if row.device_id == self.inner.config.device_id => {
                Ok(Some(SyncAdmission::Seed))
            }
            Some(_) => {
                if let Some(version) = wake_version {
                    self.inner
                        .store
                        .complete_sync_job(chat_id, "wake", version)?;
                }
                Ok(None)
            }
        }
    }

    /// One dispatcher per host; waiting chats are flags on existing handles,
    /// never a spawned task per connection request. Oldest service wins within
    /// each class, with one background admission every four selections.
    ///
    /// It runs a pass only when something it serves changed: a durable sync
    /// job or outbox row (the store's change signals), a sync request,
    /// failed publication or new handle ([`Self::kick_sync`]), a chat's last
    /// viewer or writer leaving, a socket waiter anywhere in the process, a
    /// teardown ending, the registry's chats or its first sync. A pass that
    /// leaves work in flight (a connection catching up, owing a wake
    /// receipt or counting down its idle grace, a client closing, a chat
    /// waiting for a slot, reconciliation or a disk page still to go, a
    /// failed write to retry, a pinned warm set over budget) arms one
    /// [`SYNC_PASS_SPACING`] timer, since those advance with time and
    /// client state rather than events. Work that failed (a store read, a
    /// wake that didn't become durable) waits out a growing delay of its own
    /// instead ([`SyncRetries`]). With none of that, nothing wakes it: an
    /// idle engine runs no pass at all. Passes stay at least
    /// [`SYNC_PASS_SPACING`] apart, which bounds admissions to
    /// [`SYNC_ADMISSION_BATCH`] per spacing however fast events arrive.
    fn spawn_sync_scheduler(&self) {
        let weak = Arc::downgrade(&self.inner);
        let kick = self.inner.sync_kick.clone();
        let mut jobs = self.inner.store.watch_sync_jobs();
        let mut outbox = self.inner.store.watch_outbox();
        let mut socket_contention = zeron_sync::budget::shared().watch_socket_contention();
        self.spawn_worker(async move {
            use futures::{StreamExt, stream::FuturesUnordered};
            // Followed once the workspace is wired: ownership and cutover
            // decide admission, and reconciliation waits for the first sync.
            let mut registry_chats: Option<watch::Receiver<Vec<Arc<zeron_proto::Chat>>>> = None;
            let mut registry_synced: Option<watch::Receiver<bool>> = None;
            let mut busy = true;
            let mut last_pass: Option<tokio::time::Instant> = None;
            let mut turn = 0u64;
            let mut disk_cursor = String::new();
            // Something may be owed behind `disk_cursor`: the scan goes round
            // once more from the top when it ends. A disk scan spans passes,
            // so a chat it has gone by can lose its connection (its wake not
            // yet durable), get a new wake, fail a store read or be left
            // waiting for a slot before the scan's last page, and that page
            // alone would leave nothing to start another scan. Set by events,
            // retries coming due and chats waiting for a slot, not by every
            // scan that spans passes: rows that stay (a chat that can't be
            // admitted) would keep an idle engine scanning for good.
            let mut rescan = false;
            // Store reads that failed, and wakes that closed a connection
            // without becoming durable. Apart, so that a chat that reads
            // fine doesn't clear its wake's growing wait.
            let mut reads = SyncRetries::default();
            let mut wakes = SyncRetries::default();
            // (winner, fairness turn). Reserve a released slot until teardown
            // ends; a disk-page change must not steal it from the winner.
            let mut handoff: Option<(String, bool)> = None;
            let mut contention_since = None;
            // Closing clients keep their admission slots until teardown ends,
            // but no individual close can suspend unrelated admissions/work.
            // Track teardown independently of this cancellable dispatcher:
            // host shutdown must join these actors before its final snapshot.
            let mut stopping = FuturesUnordered::<tokio::task::JoinHandle<String>>::new();
            let mut stopping_ids = HashSet::new();
            loop {
                if let Some(last) = last_pass {
                    let retry_at = reads.next().into_iter().chain(wakes.next()).min();
                    tokio::select! {
                        _ = tokio::time::sleep_until(last + SYNC_PASS_SPACING), if busy => {}
                        _ = tokio::time::sleep_until(retry_at.unwrap_or(last)), if retry_at.is_some() => {}
                        _ = kick.notified() => rescan = true,
                        Ok(()) = jobs.changed() => rescan = true,
                        Ok(()) = outbox.changed() => rescan = true,
                        Ok(()) = socket_contention.changed() => rescan = true,
                        Some(Ok(())) = changed(&mut registry_chats) => rescan = true,
                        Some(Ok(())) = changed(&mut registry_synced) => rescan = true,
                        Some(result) = stopping.next(), if !stopping.is_empty() => {
                            match result {
                                Ok(id) => { stopping_ids.remove(&id); }
                                Err(error) => tracing::error!(%error, "chat sync teardown failed"),
                            }
                            // The pass after a teardown hands its slot over.
                            busy = true;
                            rescan = true;
                            continue;
                        }
                    }
                    // However fast events come, passes keep their spacing.
                    tokio::time::sleep_until(last + SYNC_PASS_SPACING).await;
                }
                let pass_at = tokio::time::Instant::now();
                last_pass = Some(pass_at);
                rescan |= reads.take_due(pass_at);
                rescan |= wakes.take_due(pass_at);
                // Whatever changes from here on wakes the next pass. The timer
                // may have won over a change that is taken in here.
                rescan |= jobs.borrow_and_update().has_changed();
                rescan |= outbox.borrow_and_update().has_changed();
                rescan |= socket_contention.borrow_and_update().has_changed();
                let Some(inner) = weak.upgrade() else { return };
                let host = Self { inner };
                #[cfg(test)]
                host.inner.scheduler_passes.fetch_add(1, Ordering::Relaxed);
                if let Some(ws) = host.workspace()
                    && registry_chats.is_none()
                {
                    registry_chats = Some(ws.watch_chats());
                    registry_synced = Some(ws.watch_registry_synced());
                }
                for rx in [&mut registry_chats].into_iter().flatten() {
                    rescan |= rx.borrow_and_update().has_changed();
                }
                for rx in [&mut registry_synced].into_iter().flatten() {
                    rescan |= rx.borrow_and_update().has_changed();
                }
                busy = host.evict_over_budget_off_workers().await;
                if host.inner.edge_disconnected.load(Ordering::Acquire) {
                    continue;
                }
                let Some(edge) = host.inner.config.edge.clone() else {
                    continue;
                };
                // Overflow reconciliation is metadata-only and resumable. Wait
                // for registry truth before deciding the hosted set is complete.
                if let Some(ws) = host.workspace()
                    && ws.sync_status().is_some_and(|s| s.synced)
                {
                    let progress = host.inner.store.reconciliation_progress();
                    // A page to accept, or a read to retry: the next pass
                    // goes on. `None` = nothing to reconcile.
                    busy |= !matches!(progress, Ok(None));
                    // The registry's own chats: `synced` shows before a
                    // publish sends the chats that came with it, and a page
                    // read in between could end the job without them. An
                    // empty page ends it too, so a failed read accepts none,
                    // and a chat whose row doesn't parse is on its page.
                    if let Ok(Some((version, cursor))) = progress
                        && let Ok(ids) = ws.hosted_chat_ids(&cursor, 32)
                    {
                        let _ = host.inner.store.reconcile_page(version, &ids);
                    }
                }
                let handles: Vec<_> = lock(&host.inner.handles).values().cloned().collect();
                for handle in &handles {
                    if !handle.publication_failed.load(Ordering::Acquire) {
                        continue;
                    }
                    let _client = lock(&handle.chat2);
                    let mut failed = lock(&handle.chat2_pending_local);
                    failed.retain(|(id, bytes)| {
                        host.inner
                            .store
                            .enqueue_chat_update(&handle.chat_id, id, bytes)
                            .is_err()
                    });
                    if failed.is_empty() {
                        handle.publication_failed.store(false, Ordering::Release);
                    }
                }

                // A scan from the top sees everything up to now.
                if disk_cursor.is_empty() {
                    rescan = false;
                }
                // A failed read clears the cursor, so its retry scans from the top.
                let durable = if reads.holds(SyncRetries::DISK_SCAN, None, None, pass_at) {
                    Vec::new()
                } else {
                    match host.inner.store.pending_sync_docs(&disk_cursor, 4) {
                        Ok(page) => {
                            reads.succeeded(SyncRetries::DISK_SCAN);
                            page
                        }
                        Err(error) => {
                            tracing::warn!(%error, "durable sync discovery deferred");
                            reads.failed(SyncRetries::DISK_SCAN, None);
                            Vec::new()
                        }
                    }
                };
                // A full page may have more behind it: the scan goes on. A
                // short one ends it, and the next scan starts from the top:
                // at once if this one may have left something behind.
                let durable_more = durable.len() == 4;
                busy |= durable_more || std::mem::take(&mut rescan);
                if durable.is_empty() {
                    disk_cursor.clear();
                }
                // Discover actual contenders before deciding whether to retire
                // a client. A connected chat's outbox is not slot contention.
                let disk_healthy = !handles.iter()
                    .any(|h| h.publication_failed.load(Ordering::Acquire));
                // A None handle is a cold, metadata-only candidate. Discovery
                // advances at capacity without loading and evicting its history.
                let mut candidates: Vec<_> = handles.iter()
                    .filter(|h| h.sync_requested.load(Ordering::Acquire)
                        && !h.sync_started.load(Ordering::Acquire)
                        && !stopping_ids.contains(&h.chat_id))
                    .map(|h| (h.chat_id.clone(), Some(h.clone()))).collect();
                if disk_healthy {
                    for id in durable {
                        disk_cursor = id.clone();
                        if candidates.iter().any(|(chat, _)| chat == &id)
                            || stopping_ids.contains(&id)
                            || handles.iter().any(|h| h.chat_id == id && h.sync_started.load(Ordering::Acquire))
                        {
                            continue;
                        }
                        candidates.push((id, None));
                    }
                }
                if !durable_more {
                    disk_cursor.clear();
                }
                if let Some((id, _)) = &handoff
                    && !candidates.iter().any(|(chat, _)| chat == id)
                {
                    candidates.push((id.clone(), handles.iter().find(|h| &h.chat_id == id).cloned()));
                }
                let mut waiting = Vec::new();
                for (id, handle) in candidates {
                    if reads.holds(&id, None, handle.as_deref(), pass_at) {
                        continue;
                    }
                    let wake_version = match host.inner.store.sync_job_version(&id, "wake") {
                        Ok(version) => version,
                        Err(error) => {
                            tracing::warn!(chat = %id, %error, "sync admission deferred: wake read failed");
                            reads.failed(&id, None);
                            continue;
                        }
                    };
                    // Only the wake itself waits: updates to send or a viewer
                    // are work of their own.
                    if wake_version.is_none() {
                        wakes.succeeded(&id);
                    } else if wakes.holds(&id, wake_version, handle.as_deref(), pass_at)
                        && !handle.as_ref().is_some_and(|h| h.sync_protected())
                        && !host.inner.store.has_pending_chat_updates(&id).unwrap_or(true)
                    {
                        continue;
                    }
                    let admission = match &handle {
                        Some(h) => host.prepare_sync_admission(h, wake_version),
                        None => host.prepare_stored_sync_admission(&id, wake_version),
                    };
                    match admission {
                        Ok(Some(_)) => waiting.push((id, handle, wake_version)),
                        Ok(None) => reads.succeeded(&id),
                        Err(error) => {
                            tracing::warn!(chat = %id, %error, "sync admission eligibility deferred");
                            reads.failed(&id, None);
                        }
                    }
                }
                // Ownership/cutover changes can invalidate a reserved winner.
                if handoff.as_ref().is_some_and(|(id, _)| !waiting.iter().any(|(chat, _, _)| chat == id)) {
                    handoff = None;
                }
                // A connection still moving on its own clock: catching up,
                // owing a wake receipt, or free to close once its idle grace
                // runs out. A caught-up connection a viewer or writer holds,
                // with no wake to receipt, needs nothing until one of those
                // changes, and each of those wakes this loop.
                let mut unsettled = false;
                for handle in &handles {
                    if !handle.sync_started.load(Ordering::Acquire)
                        || stopping_ids.contains(&handle.chat_id)
                    {
                        continue;
                    }
                    // A focus during teardown remains unserved and can
                    // reclaim a slot. Only resident, non-closing clients
                    // acknowledge focus here.
                    handle.sync_focus_served.fetch_max(handle.last_focus.load(Ordering::Acquire), Ordering::AcqRel);
                    let mut captured = handle.sync_wake_version.load(Ordering::Acquire);
                    // Unread, a wake may still be owed: the retry looks again,
                    // since nothing else might run a pass for a viewed chat.
                    let wake_read = if reads.holds(&handle.chat_id, None, None, pass_at) {
                        None
                    } else {
                        match host.inner.store.sync_job_version(&handle.chat_id, "wake") {
                            Ok(version) => {
                                reads.succeeded(&handle.chat_id);
                                Some(version)
                            }
                            Err(error) => {
                                tracing::warn!(chat = %handle.chat_id, %error, "wake check deferred: wake read failed");
                                reads.failed(&handle.chat_id, None);
                                None
                            }
                        }
                    };
                    let pending_wake = wake_read.flatten();
                    let mut wake_owed = wake_read != Some(None);
                    if let Some(version) = pending_wake.filter(|v| *v != captured) {
                        // Keep the healthy transport. Retirement of this wake
                        // requires a read started after its version was seen.
                        if let Some(client) = lock(&handle.chat2).as_ref() {
                            let ticket = client.request_catch_up();
                            handle.sync_wake_ticket.store(ticket, Ordering::Release);
                            handle.sync_wake_version.store(version, Ordering::Release);
                            handle.wake_durable_mark.store(0, Ordering::Release);
                            handle.wake_held_since.store(0, Ordering::Release);
                            captured = version;
                        }
                    }
                    // Only a wake still on disk at the captured version is
                    // owed a receipt. Once complete_sync_job deletes the row,
                    // `captured` keeps its old value; without this check every
                    // 100 ms tick re-read the whole command ledger and forced
                    // a full snapshot export for as long as the chat synced
                    // (84% of a live engine's CPU, Nov 10). A newer wake has a
                    // different version and is captured above.
                    let wake_read_complete = captured != 0
                        && pending_wake == Some(captured)
                        && lock(&handle.chat2).as_ref().is_some_and(|c|
                            c.catch_up_completed(handle.sync_wake_ticket.load(Ordering::Acquire)));
                    if wake_read_complete
                        && host.wakeup_is_durable(handle)
                        && host
                            .inner
                            .store
                            .complete_sync_job(&handle.chat_id, "wake", captured)
                            .is_ok()
                    {
                        wake_owed = false;
                        wakes.succeeded(&handle.chat_id);
                    }
                    let caught_up = lock(&handle.chat2).as_ref().is_some_and(|c| c.caught_up());
                    // A quiet document can still be receiving its checkpoint
                    // or commands. Incomplete catch-up only yields via rotate's
                    // explicit service deadline, never the short reuse grace.
                    let done = caught_up
                        && !handle.sync_protected()
                        && handle.relay_lets_socket_close()
                        && (now_ms() - handle.last_access.load(Ordering::Relaxed) >= SYNC_IDLE_MS
                            || (handle.sync_background.load(Ordering::Acquire) && caught_up))
                        && !host
                            .inner
                            .store
                            .has_pending_chat_updates(&handle.chat_id)
                            .unwrap_or(true);
                    // A wake not yet durable keeps the connection a while: once
                    // closed, it could only join again for the same wake.
                    let held = done && wake_owed && {
                        let now = now_ms();
                        let _ = handle.wake_held_since.compare_exchange(0, now, Ordering::AcqRel, Ordering::Acquire);
                        now - handle.wake_held_since.load(Ordering::Acquire) < WAKE_RECEIPT_HOLD_MS
                    };
                    if !(done && wake_owed) {
                        handle.wake_held_since.store(0, Ordering::Release);
                    }
                    if done && !held {
                        if wake_owed && pending_wake == Some(captured) {
                            wakes.failed(&handle.chat_id, pending_wake);
                        }
                        handle.sync_requested.store(false, Ordering::Release);
                        stopping_ids.insert(handle.chat_id.clone());
                        stopping.push(host.inner.tasks.spawn(host.stop_sync_owned(handle.clone())));
                    } else if !(caught_up && pending_wake.is_none() && handle.sync_protected()) {
                        // (An unread wake on such a connection waits for its retry.)
                        unsettled = true;
                    }
                }
                // Closing clients still own capacity until teardown is joined.
                let running = handles.iter().filter(|h|
                    h.sync_started.load(Ordering::Acquire) || stopping_ids.contains(&h.chat_id)
                ).count();
                let available = ACTIVE_SYNC_CAP.saturating_sub(running);
                let now = now_ms();
                let contended = available == 0 && !waiting.is_empty();
                let budget = zeron_sync::budget::shared().stats();
                let global_contended = !budget.resource_paused && budget.sockets >= budget.socket_limit && budget.socket_waiting > 0;
                // (A socket waiter arriving later signals `socket_contention`.)
                // A descriptor-exhaustion pause ends on a clock, not an
                // event: contention behind it is looked at again then.
                busy |= global_contended
                    || (budget.resource_paused
                        && budget.sockets >= budget.socket_limit
                        && budget.socket_waiting > 0);
                // A teardown gap or the end of a paged disk scan is not the
                // end of contention. Resetting there starves cold jobs under
                // continuous navigation or a full set of active writers.
                if available > 0 && waiting.is_empty() {
                    contention_since = None;
                }
                let since = if !waiting.is_empty() { *contention_since.get_or_insert(now) } else { now };
                for (_, h, _) in &waiting {
                    if let Some(h) = h {
                        let _ = h.sync_wait_since.compare_exchange(0, now, Ordering::AcqRel, Ordering::Acquire);
                    }
                }
                let newest_focus = waiting.iter().filter_map(|(id, h, _)| {
                    let h = h.as_ref()?;
                    let focus = h.last_focus.load(Ordering::Acquire);
                    (focus > h.sync_focus_served.load(Ordering::Acquire)).then(|| (focus, id.clone()))
                }).max();
                let oldest_waiter = waiting.iter().filter(|(_, h, _)| {
                    now - h.as_ref().map_or(since, |h| h.sync_wait_since.load(Ordering::Acquire)) >= SYNC_QUANTUM_MS
                }).min_by_key(|(id, h, _)| (
                    h.as_ref().map_or(0, |h| h.sync_last_started.load(Ordering::Acquire)), id.clone(),
                ));
                // Three focus turns, then one overdue service turn. A served
                // focus cannot immediately take its slot back after rotation.
                let fair = oldest_waiter.is_some() && (newest_focus.is_none() || (turn + 1).is_multiple_of(4));
                let winner = if fair {
                    oldest_waiter.map(|(id, _, _)| id.clone())
                } else {
                    newest_focus.as_ref().map(|(_, id)| id.clone())
                };
                let latest_focus = handles.iter().map(|h| h.last_focus.load(Ordering::Acquire)).max().unwrap_or(0);
                if disk_healthy && (contended || global_contended) && handoff.is_none() && stopping_ids.is_empty() {
                    let mut victims = Vec::new();
                    for h in &handles {
                        if !h.sync_started.load(Ordering::Acquire)
                            || h.sync_service_until.load(Ordering::Acquire) > now {
                            continue;
                        }
                        let protected = h.sync_protected();
                        let focus = h.last_focus.load(Ordering::Acquire);
                        let caught_up = lock(&h.chat2).as_ref().is_some_and(|c| c.caught_up());
                        if !contended && !caught_up { continue; }
                        let pending = host.inner.store.has_pending_chat_updates(&h.chat_id).unwrap_or(true);
                        let age = now - h.sync_last_started.load(Ordering::Acquire);
                        let service_complete = (caught_up && age >= SYNC_QUANTUM_MS) || age >= SYNC_CATCH_UP_QUANTUM_MS;
                        let eligible = if !protected {
                            (caught_up && !pending) || service_complete
                        } else if fair || !contended {
                            // Keep the most recently focused thread live while
                            // the other slots provide bounded service turns.
                            service_complete && (focus == 0 || focus != latest_focus || running == 1)
                        } else {
                            newest_focus.as_ref().is_some_and(|(newest, _)| *newest > focus)
                        };
                        if eligible {
                            victims.push((protected, h.writers.load(Ordering::Acquire) > 0, focus,
                                h.sync_last_started.load(Ordering::Acquire), h.clone(), caught_up, pending));
                        }
                    }
                    // Reclaim idle work first, then viewed-only docs, then
                    // writers in least-recent-user-focus order. One handoff
                    // retires one transport, never a whole batch of agents.
                    victims.sort_by_key(|(protected, writer, focus, started, h, _, _)|
                        (*protected, *writer, *focus, *started, h.chat_id.clone()));
                    if let Some((protected, _, _, _, handle, caught_up, pending)) = victims.into_iter().next() {
                        let wake = host.inner.store.sync_job_version(&handle.chat_id, "wake");
                        let unfinished = protected || !caught_up || pending || wake.as_ref().map_or(true, |v| v.is_some());
                        // Only its wake is left to do: with more such chats
                        // than slots, each would take the next one's in turn.
                        if !protected && caught_up && !pending
                            && let Ok(Some(version)) = wake
                            && version == handle.sync_wake_version.load(Ordering::Acquire)
                        {
                            wakes.failed(&handle.chat_id, Some(version));
                        }
                        handle.sync_requested.store(unfinished, Ordering::Release);
                        handle.sync_wait_since.store(now, Ordering::Release);
                        handoff = winner.map(|id| (id, fair));
                        stopping_ids.insert(handle.chat_id.clone());
                        stopping.push(host.inner.tasks.spawn(host.stop_sync_owned(handle)));
                    }
                }
                let admission_limit = if disk_healthy {
                    available.min(SYNC_ADMISSION_BATCH)
                } else {
                    0
                };
                let mut admitted = 0;
                while admitted < admission_limit && !waiting.is_empty() {
                    turn += 1;
                    waiting.sort_by_key(|(id, h, _)| {
                        let protected = h.as_ref().is_some_and(|h| h.sync_protected());
                        let focus = h.as_ref().map_or(0, |h| {
                            let focus = h.last_focus.load(Ordering::Acquire);
                            if focus > h.sync_focus_served.load(Ordering::Acquire) { focus } else { 0 }
                        });
                        (
                            handoff.as_ref().map(|(chat, _)| chat) != Some(id),
                            if turn.is_multiple_of(4) { protected } else { !protected },
                            std::cmp::Reverse(if turn.is_multiple_of(4) { 0 } else { focus }),
                            h.as_ref().map_or(0, |h| h.sync_last_started.load(Ordering::Acquire)),
                            id.clone(),
                        )
                    });
                    let (id, cached, wake_version) = waiting.remove(0);
                    let handle = match cached {
                        Some(h) => h,
                        None => match host.open_local(&id) {
                            Ok(h) => {
                                h.sync_background.store(true, Ordering::Release);
                                h.sync_requested.store(true, Ordering::Release);
                                h
                            }
                            Err(error) => {
                                tracing::warn!(chat = %id, %error, "durable sync work deferred");
                                reads.failed(&id, None);
                                continue;
                            }
                        },
                    };
                    // Opening may observe a newer registry/lineage. Recheck
                    // ownership before admission, retaining the captured wake.
                    let action = match host.prepare_sync_admission(&handle, wake_version) {
                        Ok(Some(action)) => action,
                        Ok(None) => continue,
                        Err(error) => {
                            tracing::warn!(chat = %id, %error, "sync admission recheck failed");
                            reads.failed(&id, None);
                            continue;
                        }
                    };
                    reads.succeeded(&id);
                    if handle.sync_started.swap(true, Ordering::AcqRel) {
                        continue;
                    }
                    admitted += 1;
                    let fair_turn = handoff.as_ref().is_some_and(|(chat, fair)| chat == &id && *fair);
                    if handoff.as_ref().is_some_and(|(chat, _)| chat == &id) {
                        handoff = None;
                    }
                    handle.sync_wait_since.store(0, Ordering::Release);
                    handle.sync_service_until.store(if fair_turn { now_ms() + SYNC_QUANTUM_MS } else { 0 }, Ordering::Release);
                    handle.sync_focus_served.fetch_max(handle.last_focus.load(Ordering::Acquire), Ordering::AcqRel);
                    handle.sync_last_started.store(now_ms(), Ordering::Release);
                    handle.sync_wake_version.store(wake_version.unwrap_or(0), Ordering::Release);
                    handle.wake_durable_mark.store(0, Ordering::Release);
                    handle.wake_held_since.store(0, Ordering::Release);
                    handle.sync_wake_ticket.store(0, Ordering::Release);
                    match action {
                        SyncAdmission::Join => {
                            let cursor = handle.persistence.as_ref().map_or(0, |p| p.cursor());
                            host.spawn_chat2_join(edge.clone(), &handle, cursor);
                        }
                        SyncAdmission::Seed => {
                            host.spawn_chat2_seed_when_quiet(edge.clone(), &handle.chat_id, &handle);
                        }
                    }
                }
                // A cold chat left waiting for a slot is known only from this
                // page of the scan: `busy` alone would end on the last page
                // with the chat behind it.
                rescan |= waiting.iter().any(|(_, handle, _)| handle.is_none());
                // Work in flight advances with time and client state (catch-up,
                // idle grace, service quanta, teardown), not with events.
                busy |= !waiting.is_empty()
                    // (A cold admission's handle isn't in `handles`.)
                    || admitted > 0
                    || handoff.is_some()
                    || !stopping.is_empty()
                    || unsettled
                    || handles.iter().any(|h| h.publication_failed.load(Ordering::Acquire));
                // Every handle this tick holds is let go before the pass:
                // a doc counts as idle there only while the map's is its
                // one strong reference, so a clone kept here would pin every
                // warm doc and make the pass close none. (`candidates` went
                // into `waiting`; each admission's `handle` and the
                // `victims` ended with their own scopes; a stop under way
                // holds its doc until it ends, as a running sync should.)
                drop(waiting);
                drop(handles);
                #[cfg(test)]
                if let Some(hook) = lock(&host.inner.around_tick_eviction).as_ref() {
                    hook(&host, false);
                }
                busy |= host.evict_over_budget_off_workers().await;
                #[cfg(test)]
                if let Some(hook) = lock(&host.inner.around_tick_eviction).as_ref() {
                    hook(&host, true);
                }
            }
        });
    }

    fn stop_sync_owned(
        &self,
        handle: Arc<ChatDocHandle>,
    ) -> impl std::future::Future<Output = String> + Send + 'static {
        let host = self.clone();
        async move {
            host.stop_sync(&handle).await;
            handle.chat_id.clone()
        }
    }

    async fn stop_sync(&self, handle: &ChatDocHandle) {
        lock(&handle.sync_cancel).cancel();
        let client = lock(&handle.chat2).take();
        if let Some(client) = client {
            client.shutdown().await;
        }
        handle.sync_started.store(false, Ordering::Release);
    }

    /// Catch-up alone is not a durable handoff: a crash before the snapshot
    /// debounce/command drain would otherwise lose the only discovery receipt.
    fn wakeup_is_durable(&self, handle: &ChatDocHandle) -> bool {
        #[cfg(test)]
        self.inner.wake_checks.fetch_add(1, Ordering::Relaxed);
        if handle.publication_failed.load(Ordering::Acquire) {
            return false;
        }
        if self.is_host(&handle.chat_id) {
            let Ok(commands) = handle.doc.read_commands() else {
                return false;
            };
            if commands.iter().any(|c| {
                c.status == SessionCommandStatus::Pending
                    && !self.inner.store.is_processed(&c.id).unwrap_or(false)
            }) {
                return false;
            }
        }
        let Some(persistence) = handle.persistence.as_ref() else {
            // Legacy (pre-chat2) handle: unchanged.
            self.save_snapshot(handle);
            return false;
        };
        // Durable once a save covers every change made up to the first check
        // after catch-up. The save itself happens on the persister's worker:
        // this runs on the 100 ms scheduler, where a forced export of a big
        // doc (30–170 ms, block_in_place) stalled every other chat's sync.
        let mut mark = handle.wake_durable_mark.load(Ordering::Acquire);
        if mark == 0 {
            mark = persistence.generation() + 1;
            handle.wake_durable_mark.store(mark, Ordering::Release);
            persistence.request_flush();
        }
        persistence.saved_generation() + 1 >= mark
    }

    fn spawn_sync_worker(
        &self,
        cancel: CancellationToken,
        fut: impl std::future::Future<Output = ()> + Send + 'static,
    ) {
        self.spawn_worker(async move {
            tokio::select! { _ = cancel.cancelled() => {}, _ = fut => {} }
        });
    }

    /// Install a supervised chat2 client. Construction is local-first; only
    /// caught_up() proves the checkpoint and row replay actually completed.
    fn spawn_chat2_join(&self, edge: EdgeConfig, handle: &Arc<ChatDocHandle>, cursor: u64) {
        let cancel = CancellationToken::new();
        *lock(&handle.sync_cancel) = cancel.clone();
        let priority = if handle.sync_background.load(Ordering::Acquire) {
            zeron_sync::budget::Priority::Background
        } else {
            zeron_sync::budget::Priority::Interactive
        };
        let chat = handle.chat_id.clone();
        let doc = handle.doc.clone();
        let store = self.inner.store.clone();
        let http = self.inner.http.clone();
        let device = self.inner.config.device_id.clone();
        let weak = Arc::downgrade(handle);
        let host = self.clone();
        let mut token_changes = edge.token_changes();
        self.spawn_sync_worker(cancel.clone(), async move {
            let sink = Arc::new(crate::chat2_host::EngineChatSink::for_handle(
                &doc,
                store,
                chat.clone(),
                weak.clone(),
            ));
            // The sink holds only a Weak doc ref (a strong one made every
            // chat2 handle read as perma-pinned — LRU eviction dead); this
            // task's own strong ref dies when the join resolves.
            drop(doc);
            let fetcher = Arc::new(crate::chat2_host::EdgeCheckpointFetcher::new(
                http,
                edge.clone(),
                chat.clone(),
            ).with_priority(priority));
            let remote_host = host.remote_host_for(&chat);
            let url = edge.room_url_with_host(format!("/chat2/{chat}/ws"), remote_host.clone());
            let relay_state = relay::relay_layer_enabled()
                .then(|| host.relay_state_for(&weak, &device, sink.clone()))
                .flatten();
            let relay = relay_state.as_ref().map(|state| state.relay.clone());
            let mut wake = zeron_sync::wake::subscribe();
            // Sibling-dial successes end a backoff wait immediately, exactly
            // like the joined clients' own reconnect loops (chat_client.rs).
            // Without this, a NEW chat whose first joins hit a network blip
            // waited out the full accumulated backoff (→30s) while every
            // established room redialed instantly on recovery — fresh sends
            // to new sessions stalled while other chats hummed (2026-08-19
            // user report, reproduced on two networks).
            let mut online = zeron_sync::wake::subscribe_online();
            let mut backoff = crate::workspace_host::JOIN_RETRY_BASE;
            loop {
                if weak.upgrade().is_none() {
                    return; // evicted or purged while dialing
                }
                // Dual transport: WS dial + a plain-HTTPS pull/push seam
                // (rows GET / POST on the same bearer auth as the checkpoint
                // fetch) — bootstraps in ~1 RTT and keeps syncing at backoff
                // cadence on networks that never pass the WS upgrade. With
                // the transport, connect resolves immediately (local-first).
                let transport = Arc::new(crate::chat2_host::EdgeChatTransport::new(
                    host.inner.http.clone(),
                    edge.clone(),
                    chat.clone(),
                    device.clone(),
                ).with_host_device(remote_host.clone()).with_priority(priority).with_relay(relay.is_some()));
                let dial = tokio::time::timeout(
                    std::time::Duration::from_secs(60),
                    zeron_sync::ChatClient::connect_via_relay(
                        url.clone(),
                        sink.clone(),
                        fetcher.clone(),
                        &device,
                        cursor,
                        transport,
                        relay.clone(),
                    ),
                )
                .await;
                match dial {
                    Ok(Ok(client)) => {
                        if matches!(edge.bearer().await, Err(zeron_rpc::TokenError::SignedOut)) {
                            return;
                        }
                        let Some(handle) = weak.upgrade() else {
                            return; // evicted mid-dial: drop leaves the room
                        };
                        let mut events = client.events();
                        let mut lifecycle_events = client.events();
                        {
                            // Store + drain under ONE client-lock critical
                            // section: the subscription pushes to the buffer
                            // while holding this same lock, so every commit
                            // is either drained here or enqueued directly
                            // after — never dropped between (verify pass).
                            let mut client_slot = lock(&handle.chat2);
                            if host.inner.edge_disconnected.load(Ordering::Acquire) || cancel.is_cancelled() { return; }
                            // Include commits made after the sink's initial
                            // load but before installation. The same lock is
                            // held by the local-update subscription.
                            let pending = host.inner.store.pending_chat_updates(&chat).unwrap_or_default();
                            let pending = match &relay_state {
                                Some(state) => state.uploadable(pending),
                                None => pending,
                            };
                            for (id, bytes) in pending {
                                client.enqueue_batch(id, bytes);
                            }
                            let pending: Vec<(String, Vec<u8>)> =
                                lock(&handle.chat2_pending_local).clone();
                            for (batch_id, update) in pending {
                                client.enqueue_batch(batch_id, update);
                            }
                            *client_slot = Some(client);
                        }
                        tracing::info!(chat = %chat, "chat2 client admitted (catch-up pending)");
                        match relay_state.clone() {
                            Some(state) => host.spawn_relay_maintenance(&handle, state, cancel.clone()),
                            None => host.spawn_rollback_heal(&handle, cancel.clone()),
                        }
                        // A missed event, failed POST or actor restart must not
                        // forget rejected operations. Any author can checkpoint
                        // its own durable history, including a non-host desktop.
                        let checkpoint_host = host.clone();
                        let checkpoint_weak = weak.clone();
                        host.spawn_sync_worker(cancel.clone(), async move {
                            loop {
                                tokio::time::sleep(std::time::Duration::from_secs(10)).await;
                                let Some(handle) = checkpoint_weak.upgrade() else { return };
                                if checkpoint_host.inner.edge_disconnected.load(Ordering::Acquire) { return; }
                                let known = lock(&handle.chat2).as_ref().is_some_and(|c|c.stats().server_known);
                                if known && checkpoint_host.inner.store.rejected_chat_updates(&handle.chat_id).is_ok_and(|v| !v.is_empty()) {
                                    checkpoint_host.spawn_chat2_checkpoint(&handle, "durable-rejection");
                                }
                            }
                        });

                        // Bootstrap heal: a room with NO checkpoint can't
                        // cover its rows' causal deps for cold readers — a
                        // pre-0.1.34 first contact whose init batch never
                        // went up (every reader parks every row on missing
                        // deps, transcript invisible forever), or a host
                        // whose WS pushes strand. The checkpoint is the
                        // universal patch: full doc over plain HTTP. Checked
                        // once, shortly after join (an idle chat never hits
                        // the quiesce tick, so the tick can't be the only
                        // trigger).
                        if host.is_host(&chat) {
                            let host = host.clone();
                            let weak = weak.clone();
                            host.clone().spawn_sync_worker(cancel.clone(), async move {
                                // With the pull-first transport the client
                                // constructs before any state answer — wait
                                // until the server's view is KNOWN (bounded)
                                // or the all-zero placeholder stats would
                                // misread as "no checkpoint" and upload a
                                // spurious full-doc heal on a thin link.
                                for _ in 0..40u32 {
                                    tokio::time::sleep(std::time::Duration::from_secs(3)).await;
                                    let Some(handle) = weak.upgrade() else { return };
                                    let known = lock(&handle.chat2)
                                        .as_ref()
                                        .is_some_and(|c| c.stats().server_known);
                                    if known {
                                        break;
                                    }
                                }
                                let Some(handle) = weak.upgrade() else { return };
                                let no_checkpoint = lock(&handle.chat2)
                                    .as_ref()
                                    .is_some_and(|c| c.stats().server_known && c.stats().checkpoint_size == 0);
                                let has_content = handle
                                    .doc
                                    .read_entries()
                                    .map(|e| !e.is_empty())
                                    .unwrap_or(false);
                                let relayed = lock(&handle.relay).is_some()
                                    && host.workspace().and_then(|ws| ws.chat(&handle.chat_id).ok().flatten())
                                        .is_some_and(|chat| chat.room_gen.unwrap_or(1) >= zeron_proto::relay_gen::RELAY_ROOM_GEN);
                                if no_checkpoint && has_content && !relayed {
                                    tracing::info!(chat = %handle.chat_id,
                                        "chat2 room has rows but no checkpoint; posting bootstrap checkpoint");
                                    host.spawn_chat2_checkpoint(&handle, "bootstrap");
                                }
                            });
                        }
                        // Host recovery duties (C3): a wiped room needs a
                        // seed checkpoint or fresh readers see only
                        // post-reset rows; rejected pushes reach peers only
                        // through a checkpoint. Watcher dies with the handle.
                        if host.is_host(&chat) {
                            let host = host.clone();
                            let weak = weak.clone();
                            let chat = chat.clone();
                            host.clone().spawn_sync_worker(cancel.clone(), async move {
                                use zeron_sync::chat_client::ChatEvent;
                                loop {
                                    match events.recv().await {
                                        Ok(ChatEvent::ServerReset) => {
                                            let Some(handle) = weak.upgrade() else { return };
                                            tracing::warn!(chat = %chat, "chat2 room reset; posting seed checkpoint");
                                            host.spawn_chat2_checkpoint(&handle, "server-reset");
                                        }
                                        Ok(ChatEvent::PushRejected) => {
                                            let Some(handle) = weak.upgrade() else { return };
                                            tracing::warn!(chat = %chat, "chat2 push rejected; compensating via checkpoint");
                                            host.spawn_chat2_checkpoint(&handle, "push-rejected");
                                        }
                                        Ok(_) => {}
                                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                                        Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
                                    }
                                }
                            });
                        }
                        drop(handle);
                        if token_changes.is_none() {
                            return;
                        }
                        loop {
                            tokio::select! {
                                event = lifecycle_events.recv() => match event {
                                    Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                                    Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
                                },
                                _ = crate::workspace_host::token_changed(&mut token_changes) => {
                                    if matches!(edge.bearer().await, Err(zeron_rpc::TokenError::SignedOut)) {
                                        if let Some(handle) = weak.upgrade() {
                                            lock(&handle.chat2).take();
                                            // Keep journaling local cleanup after credentials disappear.
                                        }
                                        tracing::info!(chat = %chat,
                                            "chat2 credentials removed; leaving room");
                                        return;
                                    }
                                }
                            }
                        }
                    }
                    Ok(Err(err)) => {
                        tracing::warn!(chat = %chat, error = %err,
                            backoff_ms = backoff.as_millis() as u64,
                            "chat2 join failed; retrying");
                    }
                    Err(_) => {
                        tracing::warn!(chat = %chat,
                            backoff_ms = backoff.as_millis() as u64,
                            "chat2 join timed out; retrying");
                    }
                }
                // Drain stale online events first: only successes DURING this
                // wait count, or our own last dial would cut every wait to
                // zero (same discipline as chat_client's wait_backoff).
                while online.try_recv().is_ok() {}
                tokio::select! {
                    _ = tokio::time::sleep(backoff + crate::workspace_host::join_retry_jitter()) => {
                        backoff = (backoff * 2).min(crate::workspace_host::JOIN_RETRY_CAP);
                    }
                    _ = wake.recv() => {
                        backoff = crate::workspace_host::JOIN_RETRY_BASE;
                    }
                    _ = online.recv() => {
                        backoff = crate::workspace_host::JOIN_RETRY_BASE;
                    }
                    _ = crate::workspace_host::token_changed(&mut token_changes) => {
                        backoff = crate::workspace_host::JOIN_RETRY_BASE;
                    }
                }
            }
        });
    }

    /// Host-side chat2 seed (docs/chat2-sync.md M1/M2): rebuild thin, POST
    /// the seed checkpoint, persist the thin lineage locally, THEN flip the
    /// registry — each step idempotent, a crash before the flip leaves the
    /// chat on s2 and the next open retries (M5).
    /// Defer a chat2 seed until the chat is verifiably quiet: the s2 room has
    /// joined (the rebuild must include every row the room holds — seeding
    /// from the pre-backfill local doc forked other devices' rows into the
    /// retired lineage) and the doc frontier has stopped moving (a
    /// nudge-burst in flight — an incoming queued command — must land and
    /// execute first). Holds only a weak handle: eviction ends the wait.
    fn spawn_chat2_seed_when_quiet(
        &self,
        edge: EdgeConfig,
        chat_id: &str,
        handle: &Arc<ChatDocHandle>,
    ) {
        const TICK: std::time::Duration = std::time::Duration::from_millis(500);
        const QUIET_TICKS: u32 = 4; // 2s of frontier silence
        if !lock(&self.inner.seed_waiting).insert(chat_id.to_string()) {
            return; // a quiet-waiter is already armed for this chat
        }
        let host = self.clone();
        let chat = chat_id.to_string();
        let weak = Arc::downgrade(handle);
        self.spawn_worker(async move {
            async {
                // The old join-wait gate (seed only after the s2 room had
                // backfilled) is gone with the s2 client: no device writes
                // an s2 room anymore, so the host's local doc IS the
                // authority for a straggler gen-1 chat. Only the quiet gate
                // remains (no seed under a moving frontier).
                let mut quiet = 0u32;
                let mut last_vv: Option<Vec<u8>> = None;
                loop {
                    tokio::time::sleep(TICK).await;
                    let Some(handle) = weak.upgrade() else { return };
                    if handle.retired.load(Ordering::Relaxed) {
                        return;
                    }
                    let vv = handle.doc.doc().oplog_vv().encode();
                    if last_vv.as_ref() == Some(&vv) {
                        quiet += 1;
                        if quiet >= QUIET_TICKS {
                            let doc = handle.doc.clone();
                            drop(handle);
                            host.spawn_chat2_seed(edge, &chat, doc);
                            return;
                        }
                    } else {
                        quiet = 0;
                        last_vv = Some(vv);
                    }
                }
            }
            .await;
            // Cleared on EVERY exit path so an aborted wait (evicted handle,
            // room never joined, seed handed off) can re-arm later.
            lock(&host.inner.seed_waiting).remove(&chat);
        });
    }

    fn spawn_chat2_seed(&self, edge: EdgeConfig, chat_id: &str, doc: Arc<SessionDoc>) {
        {
            let mut seeding = lock(&self.inner.seeding);
            if !seeding.insert(chat_id.to_string()) {
                return; // seed already in flight
            }
        }
        let host = self.clone();
        let chat = chat_id.to_string();
        self.spawn_worker(async move {
            let outcome = host.seed_chat2(&edge, &chat, doc).await;
            lock(&host.inner.seeding).remove(&chat);
            match outcome {
                Ok(()) => {
                    tracing::info!(chat = %chat, "chat2 seeded; registry flipped to roomGen 2");
                }
                Err(err) => {
                    tracing::warn!(chat = %chat, error = %err,
                        "chat2 seed failed; chat stays on s2 (retries next open)");
                }
            }
        });
    }

    async fn seed_chat2(
        &self,
        edge: &EdgeConfig,
        chat_id: &str,
        doc: Arc<SessionDoc>,
    ) -> Result<(), String> {
        use base64::Engine as _;
        let vv_at_rebuild = doc.doc().oplog_vv().encode();
        let rebuilt = zeron_doc::rebuild::rebuild_thin_doc(&doc).map_err(|e| e.to_string())?;
        // The seed's own doc ref must be gone before the pinned re-check
        // below: `pinned` reads `Arc::strong_count(&handle.doc) > 1`, and
        // holding this clone made that true unconditionally — every seed
        // aborted "became active mid-seed" and the cutover never flipped a
        // single chat (v0.1.32 DOA).
        drop(doc);
        if !rebuilt.sidecar.is_empty() {
            // Sidecar PARKED (docs/chat2-sync.md A2): full outputs are not
            // uploaded; they survive in the rollback snapshot + run journal.
            tracing::info!(chat = %chat_id, payloads = rebuilt.sidecar.len(),
                "chat2 seed: sidecar parked; outputs stay local");
        }
        let snapshot = rebuilt.doc.export_snapshot().map_err(|e| e.to_string())?;
        let frontier = rebuilt.doc.doc().oplog_vv().encode();
        let bearer = edge.bearer().await.map_err(|e| e.to_string())?;
        let url = format!(
            "{}/chat2/{}/checkpoint?seqCovered=0",
            edge.url.trim_end_matches('/'),
            chat_id
        );
        let _permit = zeron_sync::budget::shared()
            .http(zeron_sync::budget::Priority::Background)
            .await
            .map_err(|e| e.to_string())?;
        let res = self
            .inner
            .http
            .post(&url)
            .bearer_auth(&bearer)
            .header(
                "x-chat2-frontier",
                base64::engine::general_purpose::STANDARD.encode(&frontier),
            )
            .body(snapshot.clone())
            .send()
            .await
            .map_err(|e| format!("seed checkpoint POST: {}", describe_http_error(e)))?;
        if !res.status().is_success() {
            return Err(format!("seed checkpoint HTTP {}", res.status()));
        }
        // PINNED RE-CHECK before anything irreversible (review B1): if a
        // run/watcher attached during the rebuild+POST, abort — everything
        // they write would fork away from the thin lineage. The orphan
        // checkpoint in the chat2 room is harmless (wholly replaced by the
        // next seed's seqCovered=0 POST); the chat stays on s2 and the next
        // quiet open retries.
        {
            let handles = lock(&self.inner.handles);
            if let Some(handle) = handles.get(chat_id) {
                if self.seed_blocked(handle) {
                    return Err("chat became active mid-seed; aborted before flip".into());
                }
                // Frontier seal (review B1's TOCTOU): ANY doc movement since
                // the rebuild — a synced remote row, a local write that has
                // already released its doc ref — means the thin lineage is
                // missing it. Borrowed read (no Arc clone: that would trip
                // the pinned check we just passed).
                if handle.doc.doc().oplog_vv().encode() != vv_at_rebuild {
                    return Err("doc advanced mid-seed; aborted before flip".into());
                }
            }
        }
        // Rollback copy of the fat lineage BEFORE the thin one replaces it —
        // never overwriting an existing copy (review B5).
        let rollback_id = format!("{chat_id}.pre-chat2");
        if matches!(self.inner.store.load_snapshot(&rollback_id), Ok(None))
            && let Ok(Some(old)) = self.inner.store.load_snapshot(chat_id)
        {
            let _ = self.inner.store.save_snapshot(&rollback_id, &old);
        }
        self.inner
            .store
            .save_snapshot_with_cursor(chat_id, &snapshot, 0, crate::chat2_host::CHAT2_DOC_EPOCH)
            .map_err(|e| e.to_string())?;
        // Registry flip LAST — the cutover signal every device dials by.
        let flipped = self
            .workspace()
            .ok_or("no workspace host")?
            .set_chat_room_gen(chat_id, 2)
            .map_err(|e| e.to_string())?;
        if !flipped {
            return Err("chat row vanished during seed".into());
        }
        // The live handle still holds the FAT doc on the s2 room. Retire it:
        // it must never persist again (it would clobber the thin lineage);
        // drop it entirely when unpinned so the next open converges onto
        // chat2. A pinned (watched/running) handle keeps working against s2
        // until it closes — the flip is registry-side, readers already moved.
        let dropped = {
            let mut handles = lock(&self.inner.handles);
            if let Some(handle) = handles.get(chat_id) {
                handle.retired.store(true, Ordering::Relaxed);
                // Drop unless a live WRITER holds the doc. Watchers do not
                // keep the fat handle alive: their streams end with it and
                // they resubscribe onto the chat2 adopt path (the same
                // contract the cutover watcher enforces for remote flips).
                if Arc::strong_count(&handle.doc) == 1 {
                    handles.remove(chat_id);
                    true
                } else {
                    false
                }
            } else {
                false
            }
        };
        tracing::info!(chat = %chat_id, handle_dropped = dropped, "chat2 seed complete");
        Ok(())
    }

    /// Boot-time transcript salvage (born-gen2 aftermath, 2026-08-11): a chat
    /// we host whose chat2 doc has NO message entries while its run journal
    /// has events lost its transcript to a stuck s2 handle (the retired flag
    /// suppressed every snapshot save; the post-restart reopen born a blank
    /// lineage). The full fat doc still exists in the legacy s2 room — the
    /// stuck engine pushed every op into it until it died — and sometimes in
    /// a `.pre-chat2` rollback on disk. Re-append its entries (thinned) into
    /// the LIVE chat2 lineage as ordinary incremental updates: no lineage
    /// replacement, no checkpoint surgery, every device converges through
    /// the normal room flow. Idempotent: a doc with any message entry is
    /// never touched, and the salvage only runs on the hosting device.
    pub fn spawn_transcript_salvage(&self, journals_dir: std::path::PathBuf) {
        let host = self.clone();
        self.spawn_worker(async move {
            // Let boot settle (registry load, room joins) before sweeping.
            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
            let Some(ws) = host.workspace() else { return };
            let chats: Vec<Arc<zeron_proto::Chat>> = ws.watch_chats().borrow().clone();
            for chat in chats {
                if chat.device_id != host.inner.config.device_id {
                    continue; // only the host owns its chats' history
                }
                if chat.room_gen.unwrap_or(1) < 2 {
                    continue; // still s2-mode: transcript lives in its room
                }
                let journal = journals_dir.join(format!("{}.jsonl", chat.id));
                let journaled = std::fs::metadata(&journal)
                    .map(|m| m.len() > 0)
                    .unwrap_or(false);
                if !journaled {
                    continue; // never ran here — an empty doc is just new
                }
                if let Err(err) = host.salvage_chat_transcript(&chat.id).await {
                    let _ = host.inner.store.schedule_sync_job(&chat.id, "recovery");
                    tracing::warn!(chat = %chat.id, error = %err, "transcript salvage failed");
                }
            }
            let mut after = String::new();
            loop {
                tokio::time::sleep(std::time::Duration::from_secs(30)).await;
                let jobs = host
                    .inner
                    .store
                    .pending_sync_jobs("recovery", &after, 1)
                    .unwrap_or_default();
                let Some(chat) = jobs.into_iter().next() else {
                    after.clear();
                    continue;
                };
                after = chat.clone();
                let version = host
                    .inner
                    .store
                    .sync_job_version(&chat, "recovery")
                    .ok()
                    .flatten();
                if host.salvage_chat_transcript(&chat).await.is_ok()
                    && let Some(version) = version
                {
                    let _ = host
                        .inner
                        .store
                        .complete_sync_job(&chat, "recovery", version);
                }
            }
        });
    }

    async fn salvage_chat_transcript(&self, chat_id: &str) -> Result<(), String> {
        // Inspection must not register a handle or start sync. A healthy
        // history used to open one room per journal during every boot.
        let stored = self
            .inner
            .store
            .load_snapshot_with_cursor(chat_id)
            .map_err(|e| e.to_string())?;
        if let Some((bytes, _, epoch)) = &stored {
            // A pre-chat2 snapshot may be discarded by open() during adoption;
            // its entries are a recovery SOURCE, not proof the new doc is healthy.
            if *epoch >= crate::chat2_host::CHAT2_DOC_EPOCH || self.inner.config.edge.is_none() {
                let raw = loro::LoroDoc::new();
                raw.import(bytes).map_err(|e| e.to_string())?;
                for (_, update) in self
                    .inner
                    .store
                    .pending_chat_updates(chat_id)
                    .map_err(|e| e.to_string())?
                {
                    raw.import(&update).map_err(|e| e.to_string())?;
                }
                if !SessionDoc::from_doc(raw)
                    .read_entries()
                    .map_err(|e| e.to_string())?
                    .is_empty()
                {
                    return Ok(());
                }
            }
        }
        let rollback_id = format!("{chat_id}.pre-chat2");
        let source = self
            .inner
            .store
            .load_snapshot(&rollback_id)
            .map_err(|e| e.to_string())?
            .or_else(|| {
                stored
                    .filter(|(_, _, epoch)| *epoch < crate::chat2_host::CHAT2_DOC_EPOCH)
                    .map(|(bytes, _, _)| bytes)
            });
        let Some(bytes) = source else { return Ok(()) };
        let raw = loro::LoroDoc::new();
        raw.import(&bytes).map_err(|e| e.to_string())?;
        let fat = SessionDoc::from_doc(raw);
        let rebuilt = zeron_doc::rebuild::rebuild_thin_doc(&fat).map_err(|e| e.to_string())?;
        let entries = rebuilt.doc.read_entries().map_err(|e| e.to_string())?;
        if entries.is_empty() {
            return Ok(());
        }
        let handle = self.open(chat_id).map_err(|e| e.to_string())?;
        if self.inner.config.edge.is_some() {
            tokio::time::timeout(std::time::Duration::from_secs(90), async {
                loop {
                    if lock(&handle.chat2).as_ref().is_some_and(|c| c.caught_up()) {
                        break;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                }
            })
            .await
            .map_err(|_| "recovery deferred: remote history has not converged".to_string())?;
        }
        if !handle
            .doc()
            .read_entries()
            .map_err(|e| e.to_string())?
            .is_empty()
        {
            return Ok(()); // transcript present — nothing lost
        }
        // Fat source: the M3 adopt's rollback copy on disk. (The other
        // source — the legacy s2 room — went away with the s2 client; any
        // transcript that existed only there was salvaged by earlier
        // releases or is reachable in the room's storage server-side.)
        // Thin before appending (docs/chat2-sync.md A2): full outputs are
        // parked, exactly like a seed — they survive in the rollback copy
        // saved below and the run journal.
        if matches!(self.inner.store.load_snapshot(&rollback_id), Ok(None)) {
            let _ = self.inner.store.save_snapshot(&rollback_id, &bytes);
        }
        // Re-check emptiness at the last instant: a run that started during
        // the room fetch must not get history interleaved under it.
        let _drain = handle.drain_lock.lock().await;
        let _import = lock(&handle.transcript_import);
        if Arc::strong_count(&handle.doc) > 1
            || !handle
                .doc()
                .read_entries()
                .map_err(|e| e.to_string())?
                .is_empty()
        {
            return Err("doc gained entries mid-salvage; aborted".into());
        }
        for entry in &entries {
            handle
                .doc()
                .push_message(entry)
                .map_err(|e| e.to_string())?;
        }
        tracing::info!(chat = %chat_id, entries = entries.len(),
            "transcript salvaged into chat2 lineage");
        Ok(())
    }

    /// chat2 host duties on the doc-quiesce tick (docs/chat2-sync.md C3):
    /// - threshold checkpoint: when the room's row log passes 512KB or 200
    ///   rows, post a full checkpoint so cold readers load one compact blob
    ///   instead of replaying the log (the alert-shaped growth bound);
    /// - tail sidecar: publish the last-64 transcript JSON for thin/instant
    ///   readers (the iOS fallback path).
    async fn chat2_maintenance(&self, handle: &Arc<ChatDocHandle>) {
        if handle.retired.load(Ordering::Relaxed) {
            return;
        }
        // Relaying: no stored rows to trim. A device-hosted chat isn't stored at
        // all, and a Cloud host's checkpoints follow their own policy.
        if lock(&handle.relay).as_ref().is_some_and(|state| state.relaying()) {
            return;
        }
        let stats = match &*lock(&handle.chat2) {
            Some(client) => client.stats(),
            None => return,
        };
        let Some(edge) = self.inner.config.edge.clone() else {
            return;
        };
        let chat_id = handle.chat_id.clone();
        // A whale's last 64 joined messages can still contain its entire
        // history. Materialization/encoding must not occupy a network worker.
        let doc = handle.doc.clone();
        let body = tokio::task::spawn_blocking(move || {
            let tail =
                zeron_doc::materialize_tail(&doc, now_ms(), zeron_doc::TAIL_MESSAGE_COUNT).ok()?;
            serde_json::to_vec(&tail).ok()
        })
        .await
        .ok()
        .flatten();
        if let Some(body) = body {
            let http = self.inner.http.clone();
            let edge_tail = edge.clone();
            let chat = chat_id.clone();
            self.spawn_worker(async move {
                let Ok(bearer) = edge_tail.bearer().await else {
                    return;
                };
                let url = format!(
                    "{}/chat2/{}/tail",
                    edge_tail.url.trim_end_matches('/'),
                    chat
                );
                let Ok(_permit) = zeron_sync::budget::shared()
                    .http(zeron_sync::budget::Priority::Background)
                    .await
                else {
                    return;
                };
                let _ = http
                    .put(&url)
                    .bearer_auth(&bearer)
                    .header("content-type", "application/json")
                    .body(body)
                    .send()
                    .await;
            });
        }
        // Threshold checkpoint, one in flight at a time (review H1).
        let snapshot = handle
            .snapshot_bytes
            .load(Ordering::Relaxed)
            .max(handle.persistence.as_ref().map_or(0, |p| p.snapshot_bytes()));
        if !threshold_checkpoint_due(stats.row_bytes, stats.row_count, snapshot as u64) {
            return;
        }
        self.spawn_chat2_checkpoint(handle, "threshold");
    }

    /// POST a full checkpoint for a chat2 room (one in flight per handle).
    /// Callers: the quiesce-tick threshold above, and the client recovery
    /// events (`ServerReset` — a wiped room needs a seed checkpoint or every
    /// fresh reader sees only post-reset rows; `PushRejected` — the rejected
    /// ops reach peers only through a checkpoint).
    fn spawn_chat2_checkpoint(&self, handle: &Arc<ChatDocHandle>, reason: &'static str) {
        if self.inner.edge_disconnected.load(Ordering::Acquire) {
            return;
        }
        let Some(edge) = self.inner.config.edge.clone() else {
            return;
        };
        // On a relayed chat only its host stores a checkpoint: a viewer's is behind
        // the host's as often as not, and the room may hold nothing else.
        if let Some(workspace) = self.workspace()
            && let Ok(Some(chat)) = workspace.chat(&handle.chat_id)
            && !relay::posts_checkpoint(reason, chat.room_gen.unwrap_or(1), workspace.is_host(&handle.chat_id))
        {
            return;
        }
        // A relaying host's socket closes when idle, and it still owes checkpoints.
        let relay_state = lock(&handle.relay).clone();
        // So does a build with the layer off, healing what one with it on left.
        let relay_era = reason.starts_with("relay-")
            || relay_state.as_ref().is_some_and(|state| state.relaying());
        let stats = match &*lock(&handle.chat2) {
            Some(client) => client.stats(),
            None if relay_era => Default::default(),
            None => return,
        };
        let chat_id = handle.chat_id.clone();
        // A checkpoint can be all the room holds. A doc that hasn't caught up may
        // have less than what it would replace.
        if relay_era
            && let Some(state) = &relay_state
            && (!state.checkpoint_may_run() || !state.caught_up() || state.refused_as_too_large())
        {
            return;
        }
        if handle
            .checkpointing
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        let in_flight = handle.checkpointing.clone();
        let publication_store = self.inner.store.clone();
        let snapshot_doc = handle.doc.clone();
        // A relay-era checkpoint prunes nothing: stored rows stay where they are.
        // Sampled before the export below, so a mode change after this makes the
        // result too old to count as the checkpoint that change owes.
        let at_floor = relay_era;
        let seq_covered = if at_floor { stats.seq_floor } else { stats.cursor };
        let mode_epoch = relay_state.as_ref().map_or(0, |state| state.mode_epoch());
        let http = self.inner.http.clone();
        let weak_note = Arc::downgrade(handle);
        let relay_host = self.clone();
        let reset = ResetFlag(in_flight);
        self.spawn_worker(async move {
            let _reset = reset;
            // A heal the room's stored checkpoint already covers needs no upload: a
            // host back from a legacy hold that relayed nothing since its last
            // checkpoint would otherwise send the whole chat again for each old reader.
            if reason == relay::HEAL_REASON
                && let Some(state) = &relay_state
                && let Some(version) = state.heal_claim()
                && let Ok(bearer) = edge.bearer().await
            {
                let answer = crate::chat2_checkpoint::post_heal_claim(&http, &edge.url, &chat_id, &bearer, &version.encode()).await;
                state.heal_claim_answered(answer, mode_epoch);
                if answer == crate::chat2_checkpoint::HealClaim::Healed {
                    tracing::info!(chat = %chat_id, "chat2 heal: the room's checkpoint already covers it; nothing sent");
                    return;
                }
            }
            let store = publication_store.clone();
            let chat = chat_id.clone();
            let prepared = tokio::task::spawn_blocking(move || {
                let rejected = store.rejected_chat_updates(&chat).unwrap_or_default();
                let snapshot = snapshot_doc.export_snapshot().ok()?;
                let frontier = loro::LoroDoc::decode_import_blob_meta(&snapshot, true).ok()?.partial_end_vv.encode();
                let vv = loro::VersionVector::decode(&frontier).ok()?;
                let covered_rejections: Vec<String> = rejected.into_iter().filter_map(|(id, bytes)| {
                    loro::LoroDoc::decode_import_blob_meta(&bytes, true).ok()
                        .filter(|m| vv.includes_vv(&m.partial_end_vv)).map(|_| id)
                }).collect();
                Some((snapshot, frontier, covered_rejections))
            }).await;
            let Ok(Some((snapshot, frontier, covered_rejections))) = prepared else {
                return;
            };
            // The room refuses it, and only after receiving all of it: a chat past the
            // limit sent that much on every retry.
            if !checkpoint_fits(snapshot.len()) {
                tracing::warn!(chat = %chat_id, bytes = snapshot.len(), reason, "chat2 checkpoint too big for the room; not sent");
                if let Some(state) = &relay_state {
                    state.checkpoint_refused(413, "", None);
                }
                return;
            }

            let Ok(bearer) = edge.bearer().await else {
                return;
            };
            // The relay's flags go with the commit, whole or in parts.
            let commit_flags = format!(
                "{}{}",
                if at_floor { "&atFloor=1" } else { "" },
                if reason == relay::HEAL_REASON { "&heal=1" } else { "" }
            );
            let Ok(_permit) = zeron_sync::budget::shared().http(zeron_sync::budget::Priority::Background).await else {
                return;
            };
            let size = snapshot.len() as u64;
            let frontier_sent = frontier.clone();
            let parts = chat2_checkpoint_parts(snapshot.len());
            match post_chat2_checkpoint(&http, &edge.url, &chat_id, &bearer, seq_covered, &frontier, &commit_flags, snapshot).await {
                Ok(()) => {
                    tracing::info!(chat = %chat_id, seq_covered, reason, size, parts, "chat2 checkpoint posted");
                    if let Some(state) = &relay_state
                        && let Ok(version) = loro::VersionVector::decode(&frontier_sent)
                    {
                        state.checkpoint_landed(version, reason, mode_epoch);
                    }
                    if relay_state.is_none() && reason == relay::HEAL_REASON {
                        relay_host.finish_rollback_heal(&chat_id);
                    }
                    for batch_id in &covered_rejections {
                        if let Err(err) = publication_store.acknowledge_chat_update(&chat_id,batch_id) {
                            tracing::warn!(%err, "chat2: checkpoint obligation retirement failed; will retry");
                        }
                    }

                    if !at_floor
                        && let Some(handle) = weak_note.upgrade()
                        && let Some(client) = &*lock(&handle.chat2)
                    {
                        client.note_checkpoint(seq_covered, size);
                    }
                }
                Err(CheckpointPost::Rejected(status, body)) => {
                    tracing::warn!(chat = %chat_id, status, %body, size, parts, "chat2 checkpoint rejected");
                    if let Some(state) = &relay_state {
                        state.checkpoint_failed();
                        state.checkpoint_refused(status, &body, weak_note.upgrade().as_deref());
                    }
                }
                Err(CheckpointPost::Failed(err)) => {
                    tracing::warn!(chat = %chat_id, error = %err, size, parts, "chat2 checkpoint POST failed");
                    if let Some(state) = &relay_state {
                        state.checkpoint_failed();
                    }
                }
            }
        });
    }

    /// LRU eviction: while the warm set exceeds [`WARM_DOC_CAP`] or the
    /// resident estimate exceeds `DOC_LRU_BYTE_BUDGET`, close the
    /// least-recently-touched unpinned docs. Pinned (never evicted):
    /// - watched docs (`messages_tx` has receivers — a UI transcript);
    /// - docs with a live writer (`Arc<SessionDoc>` held outside the handle —
    ///   a run streaming into it);
    /// - host-side docs with pending commands (the executor owes them work).
    ///
    /// Eviction flushes a final snapshot, so reopen loses nothing; missed
    /// remote updates re-arrive through the room join's VV backfill.
    ///
    /// True when the warm set is still over budget: every doc that could
    /// close was pinned, so the dispatcher retries while that lasts.
    ///
    /// One pass reads every handle's estimate once to see it is over budget,
    /// once more after its wait on `evicting` (the set may have changed
    /// meanwhile), and again only after a doc actually closes: a warm set
    /// that is all pinned (every chat with a run going) costs two reads of
    /// each, not one per doc it walks past.
    /// Every chat's quiesce tick and every scheduler pass call this, so the
    /// old per-candidate re-sum grew with the square of the warm set.
    ///
    /// A pass that closed many docs ends by asking the allocator to return
    /// what they freed ([`MallocRelief`]), after every lock is let go.
    fn evict_over_budget(&self) -> bool {
        let mut evicted_count = 0usize;
        let mut evicted_bytes = 0usize;
        // The pass drops each closed handle, `handles` and each chat it
        // held in `opening` before it returns: nothing of ours is held
        // while the allocator walks.
        let over = self.evict_over_budget_pass(&mut evicted_count, &mut evicted_bytes);
        if evicted_count > 0 {
            let relieved =
                lock(&self.inner.malloc_relief).should_relieve(evicted_count, evicted_bytes, std::time::Instant::now());
            #[cfg(test)]
            lock(&self.inner.eviction_passes).push((evicted_count, evicted_bytes, relieved));
            if relieved {
                release_free_malloc_pages();
            }
            tracing::debug!(
                evicted_count,
                evicted_bytes,
                relieved,
                "libmalloc pressure relief after bulk doc eviction"
            );
        }
        over
    }

    /// One eviction pass ([`DocHost::evict_over_budget`]): counts the docs
    /// it closes and their estimated resident bytes into the two counters.
    fn evict_over_budget_pass(&self, evicted_count: &mut usize, evicted_bytes: &mut usize) -> bool {
        let warm = |handles: &HashMap<String, Arc<ChatDocHandle>>| {
            (
                handles.len(),
                handles.values().map(|h| h.resident_estimate()).sum::<usize>(),
            )
        };
        let over = |(count, estimate): (usize, usize)| {
            count > self.warm_doc_cap() || estimate > zeron_doc::DOC_LRU_BYTE_BUDGET
        };
        let by_age = |handles: &HashMap<String, Arc<ChatDocHandle>>| -> Vec<(i64, String)> {
            handles
                .values()
                .map(|h| (h.last_access.load(Ordering::Relaxed), h.chat_id.clone()))
                .collect()
        };
        // Under budget, nothing waits: neither on `evicting` (another pass)
        // nor on any chat's hold in `opening` (a cold open in progress), so
        // the common pass that has nothing to close is never held up.
        if !over(warm(&lock(&self.inner.handles))) {
            return false;
        }
        // One pass at a time; opens never wait on this.
        let _evicting = lock(&self.inner.evicting);
        // Read after the wait on `evicting`, always: docs opened, closed or
        // touched meanwhile (a close and a cold open keep the count) change
        // the order and the size this pass works from. Only the chat about
        // to close is held in `opening`, from just before it is looked at
        // again until its final flush: a cold open of any other chat goes on
        // meanwhile.
        let (mut by_age_list, mut size) = {
            let handles = lock(&self.inner.handles);
            (by_age(&handles), warm(&handles))
        };
        by_age_list.sort_unstable();
        for (_, chat_id) in by_age_list {
            if !over(size) {
                return false;
            }
            // What is in memory is looked at under the map's lock; the
            // pending-commands ledger (a doc read, a SQLite read) outside it,
            // so nothing that only wants a handle waits on that read.
            let candidate = {
                let handles = lock(&self.inner.handles);
                match handles.get(&chat_id) {
                    Some(handle)
                        if !self.pinned_in_memory(handle)
                            && !handle.focus_pending()
                            && Arc::strong_count(handle) == 1 =>
                    {
                        Some((handle.clone(), *handle.changes.borrow()))
                    }
                    _ => None,
                }
            };
            let Some((candidate, version)) = candidate else { continue };
            if self.commands_pending(&candidate) {
                continue;
            }
            // Between the ledger read and the removal: a test changes the
            // doc here, as a command queued meanwhile does.
            #[cfg(test)]
            if let Some(hook) = lock(&self.inner.after_ledger_read).as_ref() {
                hook(&candidate);
            }
            // Which handle was looked at, without holding it: a weak one
            // leaves the strong count to whoever else holds it.
            let looked_at = Arc::downgrade(&candidate);
            drop(candidate);
            // Do not let a cold reopen of this chat race its retiring
            // handle's final flush: held across the removal and the flush.
            // Taken before `handles`, never under it.
            let _opening = self.inner.opening.hold(&chat_id);
            #[cfg(test)]
            if let Some(hook) = lock(&self.inner.holding_to_close).as_ref()
                && let Some(candidate) = looked_at.upgrade()
            {
                hook(&candidate);
            }
            let evicted = {
                let mut handles = lock(&self.inner.handles);
                match handles.get(&chat_id) {
                    // Looked at again, after the wait on `opening`: the same
                    // handle (not one a cold open put since, whose order
                    // this pass never read), a handle taken since (a warm
                    // open takes no `opening`) holds it, and a doc changed
                    // since (a command queued and let go) is read again
                    // next pass.
                    Some(handle)
                        if std::ptr::eq(Arc::as_ptr(handle), looked_at.as_ptr())
                            && !self.pinned_in_memory(handle)
                            && !handle.focus_pending()
                            && Arc::strong_count(handle) == 1
                            && *handle.changes.borrow() == version =>
                    {
                        let evicted = handles.remove(&chat_id);
                        // The set changed: read it again, under the same lock.
                        size = warm(&handles);
                        evicted
                    }
                    _ => None,
                }
            };
            if let Some(handle) = evicted {
                *evicted_count += 1;
                *evicted_bytes = evicted_bytes.saturating_add(handle.resident_estimate());
                // Out of the map, not yet flushed: a test holds the flush
                // here, as a slow disk does.
                #[cfg(test)]
                if let Some(hook) = lock(&self.inner.before_final_flush).as_ref() {
                    hook(&handle);
                }
                // Final flush outside the map lock; ≤1s of changes could be
                // pending in the snapshot debounce.
                self.save_snapshot_compacted(&handle);
                tracing::debug!(chat = %handle.chat_id, "doc evicted (LRU)");
            }
        }
        // Answered from the size read after the wait on `evicting` and again
        // under the map's lock on every close, not a third read of each. It
        // can be stale: the chat2 cutover watcher, `open_local`'s stale
        // drop, seed completion and `purge_chat` remove handles without
        // `opening`, and estimates move. Only the scheduler's `busy` hint
        // reads it, so the worst is one re-pass too many or one skipped.
        over(size)
    }

    /// Asks for an eviction pass without running one here. The pass runs
    /// on the blocking pool, one at a time: callers while one runs only
    /// ask for another after it, and return at once. Every chat's quiesce
    /// tick and every open ask, so a pass that waits (on `evicting`, for a
    /// pass already running; on the hold in `opening` of the chat it is
    /// about to close, for a cold open of that chat) never parks an async
    /// worker, and a burst of asks is one or two passes, not one each.
    fn request_eviction(&self) {
        if self.inner.shutdown.is_cancelled() {
            return;
        }
        // Idle: this ask starts the runner. Running: it asks for one more
        // pass after the running one (again, as often as it likes).
        let (Ok(was) | Err(was)) = self.inner.eviction.try_update(Ordering::AcqRel, Ordering::Acquire, |state| {
            Some(if state == EVICT_IDLE { EVICT_RUNNING } else { EVICT_AGAIN })
        });
        if was != EVICT_IDLE {
            return;
        }
        #[cfg(test)]
        self.inner.eviction_runners.fetch_add(1, Ordering::Relaxed);
        match tokio::runtime::Handle::try_current() {
            Ok(runtime) => {
                let host = self.clone();
                self.inner.tasks.spawn_blocking_on(move || host.run_requested_evictions(), &runtime);
            }
            // No runtime here (a plain thread): the pass runs here, as a
            // blocking caller expects.
            Err(_) => self.run_requested_evictions(),
        }
    }

    /// The passes asked for, until none is asked for any more: one pass,
    /// then back to idle unless an ask came during it, in which case one
    /// more. Only this runner moves the state off running or again, so
    /// one compare-and-swap decides between an ask and the hand-off.
    fn run_requested_evictions(&self) {
        /// Back to idle if a pass panics, so the next ask starts a runner.
        struct Idle<'a>(&'a AtomicU8);
        impl Drop for Idle<'_> {
            fn drop(&mut self) {
                if std::thread::panicking() {
                    self.0.store(EVICT_IDLE, Ordering::Release);
                }
            }
        }
        let state = &self.inner.eviction;
        let _idle = Idle(state);
        loop {
            self.evict_over_budget();
            match state.compare_exchange(EVICT_RUNNING, EVICT_IDLE, Ordering::AcqRel, Ordering::Acquire) {
                Ok(_) => return,
                // Asked again while that pass ran: this pass covers every
                // ask up to here, later ones set again for the next.
                // A swap, not a store: it reads (and acquires) the latest ask.
                Err(_) => {
                    state.swap(EVICT_RUNNING, Ordering::AcqRel);
                }
            }
        }
    }

    /// [`DocHost::evict_over_budget`] for an async caller: the cheap look
    /// first, and a pass, if one is needed, on the blocking pool.
    async fn evict_over_budget_off_workers(&self) -> bool {
        if !self.over_budget() {
            return false;
        }
        // Tracked: shutdown waits for a pass under way before its final
        // flush, as for the runner's.
        let host = self.clone();
        self.inner.tasks.spawn_blocking(move || host.evict_over_budget()).await.unwrap_or(false)
    }

    fn warm_doc_cap(&self) -> usize {
        let cap = WARM_DOC_CAP;
        #[cfg(test)]
        let cap = self.inner.warm_doc_cap.load(Ordering::Relaxed).max(cap);
        cap
    }

    /// Whether the warm set is over its cap or its byte budget now.
    fn over_budget(&self) -> bool {
        let handles = lock(&self.inner.handles);
        handles.len() > self.warm_doc_cap()
            || handles.values().map(|h| h.resident_estimate()).sum::<usize>() > zeron_doc::DOC_LRU_BYTE_BUDGET
    }

    /// Seed-specific activity gate: a live WRITER (a run's doc ref) or
    /// pending host commands block a seed — watchers do NOT. Pure readers
    /// cannot lose writes, and the flip drops the handle so their streams
    /// end and resubscribe onto the chat2 adopt path. `pinned()` below keeps
    /// counting watchers for EVICTION, where a watched doc must stay
    /// resident. (Watcher-pinned seeds made "open a chat to look at it"
    /// self-defeating: the act of viewing blocked its own migration.)
    fn seed_blocked(&self, handle: &Arc<ChatDocHandle>) -> bool {
        if Arc::strong_count(&handle.doc) > 1 {
            return true;
        }
        if self.is_host(&handle.chat_id) {
            let is_processed = |id: &str| self.inner.store.is_processed(id).unwrap_or(false);
            match handle.doc.read_commands() {
                Ok(commands) => commands
                    .iter()
                    .any(|c| c.status == SessionCommandStatus::Pending && !is_processed(&c.id)),
                // Unreadable ledger: never flip blind.
                Err(_) => true,
            }
        } else {
            false
        }
    }

    fn pinned(&self, handle: &Arc<ChatDocHandle>) -> bool {
        self.pinned_in_memory(handle) || self.commands_pending(handle)
    }

    /// The pins read from memory alone: a sync under way, a failed disk
    /// write, a watcher, a relay socket kept open, a live writer.
    fn pinned_in_memory(&self, handle: &Arc<ChatDocHandle>) -> bool {
        if handle.sync_started.load(Ordering::Acquire) {
            return true;
        }
        // Durable batches may outlive this handle. Only failed disk writes
        // require retaining the in-memory copy until persistence recovers.
        if handle.publication_failed.load(Ordering::Acquire) {
            return true;
        }
        if handle.messages_tx.receiver_count() > 0 || handle.queue_tx.receiver_count() > 0 {
            return true;
        }
        if !handle.relay_lets_socket_close() {
            return true;
        }
        // The handle itself holds one doc ref; more means a live writer.
        Arc::strong_count(&handle.doc) > 1
    }

    /// A host-side doc whose commands the executor still owes work: read
    /// from the doc and the processed-commands ledger.
    fn commands_pending(&self, handle: &Arc<ChatDocHandle>) -> bool {
        if !self.is_host(&handle.chat_id) {
            return false;
        }
        let is_processed = |id: &str| self.inner.store.is_processed(id).unwrap_or(false);
        match handle.doc.read_commands() {
            Ok(commands) => commands
                .iter()
                .any(|c| c.status == SessionCommandStatus::Pending && !is_processed(&c.id)),
            // Unreadable ledger: keep the doc, never evict blind.
            Err(_) => true,
        }
    }

    /// Probe every open chat's room (window-focus liveness sweep). Each
    /// room ignores the hint unless it has been broadcast-quiet ≥30s.
    pub fn probe_open_chats(&self) {
        let handles: Vec<Arc<ChatDocHandle>> =
            lock(&self.inner.handles).values().cloned().collect();
        for handle in handles {
            // chat2 rooms verify liveness on user signals — a
            // deaf-but-ponging DO otherwise freezes a watched transcript
            // for the whole background probe quiet window.
            if let Some(chat2) = lock(&handle.chat2).as_ref() {
                chat2.probe();
            }
        }
    }

    /// Window-focus fast path: one cheap HTTP probe of the edge decides
    /// whether to un-park every reconnect backoff NOW (success → online
    /// event → immediate redials with fresh backoff) or to leave them
    /// backing off (failure — a dial can't succeed either, so don't burn
    /// the attempt). Recovery rides the "user looked at the app" event
    /// instead of timer luck.
    pub fn probe_edge_reachability(&self) {
        let Some(edge) = self.inner.config.edge.clone() else {
            return;
        };
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let url = format!("{}/health", edge.url.trim_end_matches('/'));
        let http = self.inner.http.clone();
        self.spawn_worker_on(&runtime, async move {
            let res = http
                .get(&url)
                .timeout(std::time::Duration::from_secs(3))
                .send()
                .await;
            if let Ok(res) = res
                && res.status().is_success()
            {
                zeron_sync::wake::notify_online();
            }
        });
    }

    /// The in-flight queued-attachment transfer set: current entries first,
    /// then a fresh snapshot per landed chunk (see `push_attachments`).
    pub fn watch_transfers(&self) -> watch::Receiver<Vec<zeron_proto::TransferProgress>> {
        self.inner.transfers.subscribe()
    }

    /// Publish one transfer's progress (upserted by uploadId).
    fn transfer_progress_set(&self, upload_id: &str, file_name: &str, done: u64, total: u64) {
        self.inner.transfers.send_modify(|list| {
            match list.iter_mut().find(|t| t.upload_id == upload_id) {
                Some(t) => {
                    t.done = done;
                    t.total = total;
                }
                None => list.push(zeron_proto::TransferProgress {
                    upload_id: upload_id.to_string(),
                    file_name: file_name.to_string(),
                    done,
                    total,
                }),
            }
        });
    }

    /// Retire a transfer's progress entry (commit landed, or the attempt
    /// failed and the retry will re-publish).
    fn transfer_progress_clear(&self, upload_id: &str) {
        self.inner.transfers.send_modify(|list| {
            list.retain(|t| t.upload_id != upload_id);
        });
    }

    /// The connectivity stream: current posture first, then every change.
    /// Lazily starts a monitor — a 1s recompute over in-memory stats
    /// (atomics + small locks), published only when the value changes. The
    /// retry countdown renders client-side from `retry_at_ms`, so quiet
    /// periods emit nothing at all.
    pub fn watch_connectivity(&self) -> watch::Receiver<zeron_proto::Connectivity> {
        let tx = self
            .inner
            .connectivity
            .get_or_init(|| watch::channel(self.compute_connectivity()).0);
        let rx = tx.subscribe();
        if !self.inner.connectivity_started.swap(true, Ordering::SeqCst)
            && tokio::runtime::Handle::try_current().is_ok()
        {
            let host = self.clone();
            self.spawn_worker(async move {
                let mut tick = tokio::time::interval(std::time::Duration::from_secs(1));
                tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
                loop {
                    tick.tick().await;
                    let next = host.compute_connectivity();
                    if let Some(tx) = host.inner.connectivity.get() {
                        tx.send_if_modified(|cur| {
                            if *cur == next {
                                false
                            } else {
                                *cur = next;
                                true
                            }
                        });
                    }
                }
            });
        }
        rx
    }

    /// One snapshot of the edge posture: OS path status beats registry-room
    /// state beats per-chat rooms. `Disabled` (the default) = local profile.
    ///
    /// Degradation is HYSTERETIC (v0.2.12 feedback): a room mid-join, an
    /// idle link waking for a send, or a navigation-triggered dial all read
    /// "disconnected" for a few hundred ms on a healthy network — surfacing
    /// those flashed amber warnings and "Queued" badges at every chat
    /// switch. Raw degradation must persist [`DEGRADE_GRACE`] before it is
    /// reported; recovery reports instantly.
    fn compute_connectivity(&self) -> zeron_proto::Connectivity {
        use zeron_proto::{ChatConnectivity, Connectivity, ConnectivityState};
        let workspace = self.workspace();
        let edge_expected = self.inner.config.edge.is_some()
            || workspace.as_ref().is_some_and(|w| w.edge_expected());
        if !edge_expected {
            return Connectivity::default();
        }
        let now = std::time::Instant::now();
        let mut handles: Vec<Arc<ChatDocHandle>> =
            lock(&self.inner.handles).values().cloned().collect();
        handles.sort_by(|a, b| a.chat_id.cmp(&b.chat_id));
        let mut grace = lock(&self.inner.connectivity_grace);
        grace.retain_chats(|id| handles.iter().any(|handle| handle.chat_id == id));
        let chats = handles
            .into_iter()
            .map(|handle| {
                let snapshot = ChatConnectionSnapshot::read(&handle);
                let stats = snapshot.stats.unwrap_or_default();
                // An idle chat deliberately has no room. Clear any previous
                // timer so selecting it starts a fresh grace window.
                let connected = !grace.degraded(
                    GraceKey::Chat(&handle.chat_id),
                    snapshot.sync_expected() && !stats.connected,
                    now,
                );
                ChatConnectivity {
                    sync_state: self.chat_sync_state_for_handle(&handle, &snapshot),
                    chat_id: handle.chat_id.clone(),
                    connected,
                    delivery_live: snapshot.delivery_live,
                    pending_pushes: stats.pending_pushes,
                }
            })
            .collect();
        let reconnect = workspace.as_ref().and_then(|w| w.reconnect_state());
        let registry_connected = workspace
            .as_ref()
            .and_then(|w| w.sync_status())
            .is_some_and(|s| s.connected);
        let path_offline =
            grace.degraded(GraceKey::OsPath, zeron_sync::wake::path_is_offline(), now);
        let registry_down = grace.degraded(GraceKey::Registry, !registry_connected, now);
        let (state, retry_at_ms, last_failure) = if path_offline {
            (
                ConnectivityState::Offline,
                0,
                reconnect.and_then(|r| r.last_failure),
            )
        } else if !registry_down {
            (ConnectivityState::Connected, 0, None)
        } else {
            let reconnect = reconnect.unwrap_or_default();
            (
                ConnectivityState::Reconnecting,
                reconnect.retry_at_ms,
                reconnect.last_failure,
            )
        };
        Connectivity {
            state,
            retry_at_ms,
            last_failure,
            chats,
        }
    }

    pub fn chat_sync_state(&self, chat_id: &str) -> zeron_proto::ChatSyncState {
        use zeron_proto::ChatSyncState as S;
        let handle = lock(&self.inner.handles).get(chat_id).cloned();
        let Some(handle) = handle else {
            return S::Local;
        };
        let snapshot = ChatConnectionSnapshot::read(&handle);
        self.chat_sync_state_for_handle(&handle, &snapshot)
    }

    fn chat_sync_state_for_handle(
        &self,
        handle: &ChatDocHandle,
        snapshot: &ChatConnectionSnapshot,
    ) -> zeron_proto::ChatSyncState {
        use zeron_proto::ChatSyncState as S;
        if handle.publication_failed.load(Ordering::Acquire) {
            return S::StorageError;
        }
        if self.inner.config.edge.is_none() {
            return S::Local;
        }
        if !snapshot.sync_started {
            return if snapshot.sync_requested {
                S::Waiting
            } else {
                S::Local
            };
        }
        match snapshot.stats {
            Some(stats) if snapshot.delivery_live && stats.pending_pushes == 0 => S::Synced,
            Some(_) if !snapshot.delivery_live && zeron_sync::wake::path_is_offline() => S::Offline,
            _ => S::Connecting,
        }
    }

    pub fn sync_resources(&self) -> serde_json::Value {
        let handles = lock(&self.inner.handles);
        let mut reasons =
            serde_json::json!({"views":0,"writers":0,"storageFailures":0,"connections":0});
        let mut waiting = 0usize;
        let mut oldest = 0i64;
        for h in handles.values() {
            if h.messages_tx.receiver_count() > 0 || h.queue_tx.receiver_count() > 0 {
                reasons["views"] = (reasons["views"].as_u64().unwrap() + 1).into();
            }
            if h.writers.load(Ordering::Acquire) > 0 {
                reasons["writers"] = (reasons["writers"].as_u64().unwrap() + 1).into();
            }
            if h.publication_failed.load(Ordering::Acquire) {
                reasons["storageFailures"] =
                    (reasons["storageFailures"].as_u64().unwrap() + 1).into();
            }
            if h.sync_started.load(Ordering::Acquire) {
                reasons["connections"] = (reasons["connections"].as_u64().unwrap() + 1).into();
            } else if h.sync_requested.load(Ordering::Acquire) {
                waiting += 1;
                oldest = oldest.max(now_ms() - h.last_access.load(Ordering::Relaxed));
            }
        }
        #[cfg(target_os = "linux")]
        let open_fds = std::fs::read_dir("/proc/self/fd")
            .ok()
            .map(|fds| fds.count());
        #[cfg(not(target_os = "linux"))]
        let open_fds: Option<usize> = None;
        #[cfg(unix)]
        let fd_limit = unsafe {
            let mut limit: libc::rlimit = std::mem::zeroed();
            (libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) == 0).then_some(limit.rlim_cur as u64)
        };
        #[cfg(not(unix))]
        let fd_limit: Option<u64> = None;
        serde_json::json!({
            "budget": zeron_sync::budget::shared().stats(),
            "activeClientLimit": ACTIVE_SYNC_CAP,
            "openDocuments": handles.len(), "waitingDocuments": waiting,
            "documentLoads": self.inner.document_loads.load(Ordering::Relaxed),
            "oldestWaitingAccessAgeMs": oldest, "retainedBy": reasons,
            "openFileDescriptors": open_fds, "fileDescriptorLimit": fd_limit,
            "durable": self.inner.store.sync_work_counts().ok().map(|(batches, jobs)| serde_json::json!({"pendingBatches": batches, "pendingJobs": jobs})),
        })
    }

    /// Per-open-chat room introspection for SyncStatus / `zeron sync`.
    /// `None` room = still dialing (join retry loop) or edge-less.
    pub fn sync_statuses(&self) -> Vec<(String, Option<zeron_sync::ChatStatsSnapshot>)> {
        let handles: Vec<Arc<ChatDocHandle>> =
            lock(&self.inner.handles).values().cloned().collect();
        let mut rows: Vec<(String, Option<zeron_sync::ChatStatsSnapshot>)> = handles
            .iter()
            .map(|h| {
                (
                    h.chat_id.clone(),
                    lock(&h.chat2).as_ref().map(|client| client.stats()),
                )
            })
            .collect();
        rows.sort_by(|a, b| a.0.cmp(&b.0));
        rows
    }

    /// The files `chat_id`'s own messages name, its sub-agents' docs'
    /// (`{chat}--sub--*`) with them, each once
    /// ([`SessionDoc::read_media_paths`]): read before [`Self::purge_chat`],
    /// as nothing else names the ones stored before their names had their
    /// chat. As the docs have them: what takes one checks it first
    /// ([`crate::uploads::Uploads::purge_chats_media`]). A doc open here is
    /// read in memory, any other from its saved snapshot without being
    /// opened: no handle is made, nothing syncs and nothing is written. One
    /// that cannot be read is said and passed over. Blocking.
    pub fn chat_media_paths(&self, chat_id: &str) -> zeron_doc::ChatMediaPaths {
        let mut media = zeron_doc::ChatMediaPaths::default();
        if chat_id.is_empty() || is_system_doc(chat_id) {
            return media;
        }
        let (mut images, mut visuals) = (HashSet::new(), HashSet::new());
        let mut add = |doc_id: &str, doc: &SessionDoc| match doc.read_media_paths() {
            Ok(found) => {
                media.images.extend(found.images.into_iter().filter(|path| images.insert(path.clone())));
                media.visuals.extend(found.visuals.into_iter().filter(|path| visuals.insert(path.clone())));
            }
            Err(err) => tracing::warn!(doc = %doc_id, error = %err, "the files a chat's doc names could not be read"),
        };
        let open: HashMap<String, Arc<ChatDocHandle>> = lock(&self.inner.handles)
            .iter()
            .filter(|(id, _)| zeron_sync::in_doc_tree(id, chat_id))
            .map(|(id, handle)| (id.clone(), handle.clone()))
            .collect();
        for (id, handle) in &open {
            add(id, &handle.doc);
        }
        let store = &self.inner.store;
        let saved = store.list_snapshot_tree_ids(chat_id).unwrap_or_else(|err| {
            tracing::warn!(chat = %chat_id, error = %err, "a chat's saved docs could not be listed: the files they name are not known");
            Vec::new()
        });
        for id in saved.iter().filter(|id| !open.contains_key(*id)) {
            let bytes = match store.load_snapshot_readonly(id) {
                Ok(Some(bytes)) => bytes,
                Ok(None) => continue,
                Err(err) => {
                    tracing::warn!(doc = %id, error = %err, "a chat's saved doc could not be loaded: the files it names are not known");
                    continue;
                }
            };
            let raw = loro::LoroDoc::new();
            if let Err(err) = raw.import(&bytes) {
                tracing::warn!(doc = %id, error = %err, "a chat's saved doc did not decode: the files it names are not known");
                continue;
            }
            // This device's own writes a crash left out of the snapshot
            // (what a relay sent that is not saved yet is not looked at).
            // Without them the snapshot is read alone: that only names less.
            // A fork is saved whole, its seam with what it copied, before its
            // chat is listed ([`Self::persist_fork`]), so none of them can be
            // the seam that keeps another chat's files out of this.
            let pending = store.pending_chat_updates(id).unwrap_or_else(|err| {
                tracing::warn!(doc = %id, error = %err, "the updates kept beside a chat's saved doc could not be read: files they alone name are not known");
                Vec::new()
            });
            for (_, update) in pending {
                if let Err(err) = raw.import(&update) {
                    tracing::warn!(doc = %id, error = %err, "an update of a chat's saved doc did not decode: passed over");
                }
            }
            add(id, &SessionDoc::from_doc(raw));
        }
        media
    }

    /// Drop a chat's doc unconditionally and delete its local snapshot — the
    /// chat is gone (DeleteChat / DeleteSpace cascade) — with its
    /// sub-agents' docs (`{chat}--sub--*`, open or on disk). Watchers see
    /// the stream end; a racing writer keeps its orphaned doc until the run
    /// ends. The engine's own docs ([`is_system_doc`]) are never purged.
    pub fn purge_chat(&self, chat_id: &str) {
        if is_system_doc(chat_id) {
            tracing::warn!(doc = %chat_id, "a system doc is never purged as a chat");
            return;
        }
        let removed: Vec<Arc<ChatDocHandle>> = {
            let mut handles = lock(&self.inner.handles);
            let ids: Vec<String> = handles.keys().filter(|id| zeron_sync::in_doc_tree(id, chat_id)).cloned().collect();
            ids.iter().filter_map(|id| handles.remove(id)).collect()
        };
        drop(removed);
        if let Err(err) = self.inner.store.delete_snapshot_tree(chat_id) {
            tracing::warn!(chat = %chat_id, error = %err, "snapshot delete failed");
        }
    }

    /// Delete `doc_id`'s doc from memory and disk only while nothing works
    /// on it: with `include_subagents`, its sub-agents' docs
    /// (`{doc_id}--sub--*`) too, all or none. `Ok(false)`, nothing changed,
    /// for one of the engine's own docs ([`is_system_doc`]; the registry
    /// keeps every chat's row and the harness session its next run resumes,
    /// so a purged chat still resumes), for a chat whose next session is
    /// owed the conversation instead of resuming one
    /// ([`SessionsEngine::owes_history`]: the doc is all that holds it), for
    /// sync work kept on disk (a batch to publish, a relay update not yet
    /// saved, a sync job), or for a doc open in memory that is pinned (watched, synced, written to by a run,
    /// a failed write, commands owed, a seed or held send under way). An
    /// open doc that is idle is closed without its final flush (it is
    /// deleted next). Blocking.
    pub fn purge_chat_doc_if_idle(&self, doc_id: &str, include_subagents: bool) -> Result<bool, EngineError> {
        if doc_id.is_empty() || is_system_doc(doc_id) {
            return Ok(false);
        }
        let target = |id: &str| if include_subagents { zeron_sync::in_doc_tree(id, doc_id) } else { id == doc_id };
        if self.inner.store.has_pending_sync_work(doc_id, include_subagents)? {
            return Ok(false);
        }
        // Work under way that no handle pins: a seed, a quiet-waiter, a
        // deferred drain, a held send. Or the conversation still to be told.
        let marked = || {
            [&self.inner.seeding, &self.inner.seed_waiting, &self.inner.drain_waiting, &self.inner.held_active]
                .into_iter()
                .any(|marks| lock(marks).iter().any(|id| target(id)))
                || self.sessions().is_some_and(|sessions| sessions.owes_history(doc_id))
        };
        if marked() {
            return Ok(false);
        }
        // What is open, looked at under the map's lock; the commands ledger
        // (a doc read, a SQLite read) outside it, as an eviction does.
        let open: Vec<(Arc<ChatDocHandle>, u64)> = {
            let handles = lock(&self.inner.handles);
            let mut open = Vec::new();
            for (id, handle) in handles.iter() {
                if !target(id) {
                    continue;
                }
                if self.pinned_in_memory(handle) || Arc::strong_count(handle) > 1 {
                    return Ok(false);
                }
                open.push((handle.clone(), *handle.changes.borrow()));
            }
            open
        };
        if open.iter().any(|(handle, _)| self.commands_pending(handle)) {
            return Ok(false);
        }
        let looked: Vec<(String, Weak<ChatDocHandle>, u64)> = open
            .into_iter()
            .map(|(handle, version)| (handle.chat_id.clone(), Arc::downgrade(&handle), version))
            .collect();
        // No cold open of these races their removal and the delete: held
        // until the rows are gone, in one order (a single open or eviction
        // holds one chat; concurrent purges take theirs sorted).
        let mut held: Vec<&str> = looked.iter().map(|(id, _, _)| id.as_str()).chain([doc_id]).collect();
        held.sort_unstable();
        held.dedup();
        let _opening: Vec<OpeningHeld<'_>> = held.iter().map(|id| self.inner.opening.hold(id)).collect();
        // Looked at again once held: work marked while this waited keeps it.
        if marked() {
            return Ok(false);
        }
        let removed: Vec<Arc<ChatDocHandle>> = {
            let mut handles = lock(&self.inner.handles);
            // Looked at again: the same handles, still idle and unchanged,
            // and none opened since.
            let same = handles.iter().filter(|(id, _)| target(id)).count() == looked.len()
                && looked.iter().all(|(id, weak, version)| {
                    handles.get(id).is_some_and(|handle| {
                        std::ptr::eq(Arc::as_ptr(handle), weak.as_ptr())
                            && !self.pinned_in_memory(handle)
                            && Arc::strong_count(handle) == 1
                            && *handle.changes.borrow() == *version
                    })
                });
            if !same {
                return Ok(false);
            }
            looked.iter().filter_map(|(id, _, _)| handles.remove(id)).collect()
        };
        // The delete looks for sync work in its own transaction: work that
        // came while the docs were looked at keeps them, and the closed
        // handles are flushed as an eviction's are.
        #[cfg(test)]
        if let Some(hook) = lock(&self.inner.before_purge_delete).as_ref() {
            hook();
        }
        let deleted = self.inner.store.delete_snapshot_if_no_pending_sync(doc_id, include_subagents);
        if !matches!(deleted, Ok(true)) {
            for handle in &removed {
                self.save_snapshot_compacted(handle);
            }
            return deleted.map_err(EngineError::from);
        }
        drop(removed);
        tracing::debug!(doc = %doc_id, include_subagents, "idle chat doc purged");
        Ok(true)
    }

    /// Composer path: append an immutable pending command entry (rule 1). Durable by
    /// construction — the change subscription kicks the drain, so a local host executes
    /// immediately and an offline doc simply holds the entry until it syncs.
    pub fn queue_command(
        &self,
        chat_id: &str,
        payload: SessionCommandPayload,
    ) -> Result<String, EngineError> {
        self.queue_command_with_transfers(chat_id, payload, Vec::new())
    }

    /// [`Self::queue_command`] plus queued-attachment transfers: the command's
    /// `pending://` refs name bytes already committed to THIS device's uploads
    /// dir; when another device hosts the chat, a background task pushes them
    /// over the peer link (retry until they land) while the command is
    /// already durably queued. The send is a local write — attachment bytes
    /// chase it, never gate it (2026-08-19 incident).
    /// The question (or approval) `chat_id` waits on, latest first: its
    /// request id, or `None` when nothing waits.
    pub(crate) fn pending_input(&self, chat_id: &str) -> Result<Option<String>, EngineError> {
        let handle = self.open(chat_id)?;
        let entries = handle.doc.read_entries_shared()?;
        Ok(entries.iter().rev().flat_map(|e| e.parts.iter().rev()).find_map(|part| match part {
            zeron_doc::MessagePart::Input { request_id, resolved: false, .. } => Some(request_id.clone()),
            _ => None,
        }))
    }

    /// Record who sent message (or queued row) `id` of `chat_id`, beside
    /// its transcript (`SessionDoc::sent_by`; synced with the chat, shown
    /// nowhere).
    pub(crate) fn mark_sent_by(&self, chat_id: &str, id: &str, by: serde_json::Value) -> Result<(), EngineError> {
        self.open(chat_id)?.doc.mark_sent_by(id, by)?;
        Ok(())
    }

    pub fn queue_command_with_transfers(
        &self,
        chat_id: &str,
        payload: SessionCommandPayload,
        transfers: Vec<crate::uploads::AttachmentTransfer>,
    ) -> Result<String, EngineError> {
        self.queue_command_from(chat_id, payload, transfers, false)
    }

    fn queue_command_from(
        &self,
        chat_id: &str,
        payload: SessionCommandPayload,
        transfers: Vec<crate::uploads::AttachmentTransfer>,
        by_agent: bool,
    ) -> Result<String, EngineError> {
        let handle = self.open(chat_id)?;
        // A chat hosted on Cloud: the bytes go to the edge's store first, and
        // the message enters the chat only once they're there.
        if matches!(
            payload,
            SessionCommandPayload::Run { .. } | SessionCommandPayload::Steer { .. }
        ) && let Some(id) = self.hold_if_needed(chat_id, &payload, &transfers, by_agent)?
        {
            self.unarchive_on_send(chat_id);
            return Ok(id);
        }
        let id = new_id();
        let now = now_ms();
        // The last entry alone: a whole read here held a long chat's writers
        // for the whole transcript on every send and steer (B81).
        let based_on = handle.doc.read_last_entry()?.map(|m| CommandBasedOn {
            turn_id: Some(m.id.clone()),
            frontier: None,
        });
        let is_message = matches!(
            payload,
            SessionCommandPayload::Run { .. } | SessionCommandPayload::Steer { .. }
        );
        let entry = SessionCommandEntry {
            id: id.clone(),
            payload,
            issued_by: self.inner.config.device_id.clone(),
            issued_at: now,
            based_on,
            expires_at: Some(now + self.command_ttl(chat_id)),
            status: SessionCommandStatus::Pending,
            resolution: None,
            by_agent,
        };
        handle.doc.queue_command(&entry)?;
        // Sending a message revives an archived chat: the user is acting in it
        // again, so the LWW row flips back to active on every device. Best-
        // effort — the command itself is durable regardless.
        if is_message {
            self.unarchive_on_send(chat_id);
        }
        // The cold host must discover the command even after its room rows
        // are ACKed. Persist that wake independently and recover it on restart.
        self.nudge_remote_host(chat_id);
        self.spawn_command_delivery(chat_id, entry, transfers);
        Ok(id)
    }

    /// [`Self::queue_command`] for an agent, which picks its message's id:
    /// refused where this chat has another under it ([`id_taken`]), as
    /// far as its transcript is here, or this device still holds them to send
    /// ([`Self::held_under_id`]). The host looks again as it runs it
    /// ([`Self::execute`]). One at a time, so that of two sent at once under
    /// one id the second finds the first.
    pub fn queue_agent_command(
        &self,
        chat_id: &str,
        payload: SessionCommandPayload,
    ) -> Result<String, EngineError> {
        let handle = self.open(chat_id)?;
        let _one = lock(&handle.agent_sends);
        // The outbox first: what leaves it is in the chat before it is gone.
        if self.held_under_id(chat_id, &payload)? || id_taken(&handle, &lock(&handle.under_way), None, &payload)? {
            return Err(EngineError::Other(ID_TAKEN.into()));
        }
        self.queue_command_from(chat_id, payload, Vec::new(), true)
    }

    /// How a command queued here stands and why, waiting up to `within` for
    /// one still pending. `None` where the chat shows no such command.
    pub async fn command_outcome(
        &self,
        chat_id: &str,
        command_id: &str,
        within: std::time::Duration,
    ) -> Result<Option<(SessionCommandStatus, Option<String>)>, EngineError> {
        // Opening one would make it.
        if !self.workspace().is_some_and(|w| w.chat_row_exists(chat_id)) {
            return Ok(None);
        }
        let handle = self.open(chat_id)?;
        let mut changes = handle.changes.clone();
        let until = tokio::time::Instant::now() + within;
        loop {
            changes.mark_unchanged();
            let commands = handle.doc.read_commands()?;
            let found = commands.into_iter().find(|entry| entry.id == command_id);
            let settled = found.as_ref().is_none_or(|entry| entry.status != SessionCommandStatus::Pending);
            if settled || !matches!(tokio::time::timeout_at(until, changes.changed()).await, Ok(Ok(()))) {
                return Ok(found.map(|entry| (entry.status, entry.resolution)));
            }
        }
    }

    /// A send revives an archived chat on every device (best-effort).
    fn unarchive_on_send(&self, chat_id: &str) {
        let Some(workspace) = self.workspace() else {
            return;
        };
        match workspace.chat(chat_id) {
            Ok(Some(chat)) if chat.archived => {
                if let Err(err) = workspace.set_chat_archived(chat_id, false) {
                    tracing::warn!(chat = %chat_id, error = %err, "unarchive on send failed");
                }
            }
            _ => {}
        }
    }

    /// Hold a message for later: append it to the doc's queue. Any device may
    /// write here (unlike `messages`), and the change subscription kicks
    /// [`Self::drain_queue`], so a queue that lands while the agent is already
    /// idle goes straight out instead of waiting for a turn that never comes.
    pub fn queue_message(
        &self,
        chat_id: &str,
        text: &str,
        attachments: Vec<String>,
    ) -> Result<String, EngineError> {
        self.queue_message_with_behavior(chat_id, text, attachments, false)
    }

    /// Append a message while preserving the submitter's active-turn policy
    /// on the synchronized row. This matters when another device hosts the
    /// chat: the host, not the submitting UI, decides when to drain it.
    pub fn queue_message_with_behavior(
        &self,
        chat_id: &str,
        text: &str,
        attachments: Vec<String>,
        hold_for_turn_end: bool,
    ) -> Result<String, EngineError> {
        self.queue_message_with_transfers(
            chat_id,
            text,
            attachments,
            hold_for_turn_end,
            Vec::new(),
        )
    }

    /// [`Self::queue_message_with_behavior`] plus the row's `pending://` bytes,
    /// already committed to THIS device's uploads dir: a Cloud-hosted chat's
    /// row waits until they're in the edge's store, like a command does.
    pub fn queue_message_with_transfers(
        &self,
        chat_id: &str,
        text: &str,
        attachments: Vec<String>,
        hold_for_turn_end: bool,
        transfers: Vec<crate::uploads::AttachmentTransfer>,
    ) -> Result<String, EngineError> {
        let handle = self.open(chat_id)?;
        let id = new_id();
        let item = QueuedMessage {
            id: id.clone(),
            text: queued_row_text(text, !attachments.is_empty()).to_string(),
            attachments,
            hold_for_turn_end,
            issued_by: self.inner.config.device_id.clone(),
            issued_at: now_ms(),
            edited_at: None,
            delivery_gate: None,
            by_agent: false,
        };
        if self.hold_row_if_needed(chat_id, &item, &transfers)? {
            self.unarchive_on_send(chat_id);
            return Ok(id);
        }
        handle.doc.push_queued(&item)?;
        handle.publish_queue();
        self.spawn_row_transfers(chat_id, transfers);
        // Same reasoning as a command: the user is acting in this chat again.
        self.unarchive_on_send(chat_id);
        self.nudge_remote_host(chat_id);
        Ok(id)
    }

    /// Retype a queued message. Empty text deletes the row — emptying the box
    /// is how you say "drop it". `false` when the row is already gone.
    ///
    /// Other words lift no Stop: a row whose command one cancelled, still here
    /// for its next delivery to drop ([`Self::cancel_pending_prompt`]), is
    /// dropped in its new words too, and shown in them. It is the same message
    /// to whoever stopped it, and one said again is a message of its own.
    pub fn update_queued_message(
        &self,
        chat_id: &str,
        id: &str,
        text: &str,
    ) -> Result<bool, EngineError> {
        let handle = self.open(chat_id)?;
        let row = handle.doc.read_queue()?.into_iter().find(|row| row.id == id);
        let changed = handle.doc.set_queued_text(id, text, now_ms())?;
        if changed {
            if text.trim().is_empty() {
                if let Some(row) = row {
                    handle.forget_send(&row.key());
                }
                self.forget_row_mark(&handle, id);
            }
            handle.publish_queue();
        }
        Ok(changed)
    }

    /// Reorder a queued message (drag, or the up/down buttons).
    pub fn move_queued_message(
        &self,
        chat_id: &str,
        id: &str,
        to_index: usize,
    ) -> Result<bool, EngineError> {
        let handle = self.open(chat_id)?;
        let changed = handle.doc.move_queued(id, to_index)?;
        if changed {
            handle.publish_queue();
        }
        Ok(changed)
    }

    /// Cancel one queued message at the chat host. Removal shares the same
    /// lock as automatic and explicit delivery, so the acknowledgement is the
    /// linearization point: `true` guarantees this host did not take the row.
    pub async fn remove_queued_message(
        &self,
        chat_id: &str,
        id: &str,
    ) -> Result<bool, EngineError> {
        if !self.is_host(chat_id) {
            return Err(EngineError::Other(format!(
                "device {} does not host chat {chat_id}",
                self.inner.config.device_id
            )));
        }
        let handle = self.open(chat_id)?;
        let _drain = self.hold_queue(&handle).await;
        let row = handle.doc.read_queue()?.into_iter().find(|row| row.id == id);
        let removed = match &row {
            Some(row) => handle.doc.remove_queued_row(&row.key())?,
            None => handle.doc.remove_queued(id)?, // one that doesn't read
        };
        if removed {
            if let Some(row) = row {
                handle.forget_send(&row.key());
            }
            self.forget_row_mark(&handle, id);
            handle.publish_queue();
        }
        Ok(removed)
    }

    /// Acquire the host-side right to edit one queued row. This operation and
    /// every queue take share `drain_lock`, making the ACK the linearization
    /// point: after Acquired the row cannot race into the agent.
    pub async fn begin_queued_message_edit(
        &self,
        chat_id: &str,
        id: &str,
        owner_device_id: &str,
        owner_instance_id: &str,
    ) -> Result<BeginQueueEditOutcome, EngineError> {
        if !self.is_host(chat_id) {
            return Err(EngineError::Other(format!(
                "device {} does not host chat {chat_id}",
                self.inner.config.device_id
            )));
        }
        let handle = self.open(chat_id)?;
        let _drain = self.hold_queue(&handle).await;
        let now = now_ms();
        let Some(item) = handle
            .doc
            .read_queue()?
            .into_iter()
            .find(|item| item.id == id)
        else {
            return Ok(BeginQueueEditOutcome::Missing);
        };
        // The same editor asking again (its Acquired reply was lost to a
        // dropped app socket, or it reopened the chat) takes its own lease
        // over: refusing it locked a person out of their own message for a
        // whole lease, told it was "being edited on another device".
        if let Some(QueueDeliveryGate::Editing {
            owner_device_id: held_device,
            owner_instance_id: held_instance,
            expires_at_ms,
            ..
        }) = &item.delivery_gate
            && *expires_at_ms > now
            && !(held_device == owner_device_id && held_instance == owner_instance_id)
        {
            return Ok(BeginQueueEditOutcome::Locked {
                owner_device_id: held_device.clone(),
                expires_at_ms: *expires_at_ms,
            });
        }

        let lease_id = new_id();
        let expires_at_ms = now + QUEUE_EDIT_LEASE_MS;
        let gate = QueueDeliveryGate::Editing {
            lease_id: lease_id.clone(),
            owner_device_id: owner_device_id.to_string(),
            owner_instance_id: owner_instance_id.to_string(),
            acquired_at_ms: now,
            expires_at_ms,
            base_text_hash: queue_text_hash(&item.text),
        };
        let base_text_hash = queue_text_hash(&item.text);
        if !handle.doc.set_queued_delivery_gate(id, Some(&gate))? {
            return Ok(BeginQueueEditOutcome::Missing);
        }
        handle.publish_queue();
        // A crash immediately after the client sees Acquired must not reopen
        // the row as sendable from a pre-lease snapshot.
        self.save_snapshot(&handle);
        self.arm_queue_edit_expiry(&handle, id, &lease_id, expires_at_ms);
        Ok(BeginQueueEditOutcome::Acquired {
            lease_id,
            text: item.text,
            attachments: item.attachments,
            base_text_hash,
            expires_at_ms,
        })
    }

    /// Extend an edit lease. An already-expired generation is never revived;
    /// it remains blocked and will be surfaced as ReviewRequired.
    pub async fn renew_queued_message_edit(
        &self,
        chat_id: &str,
        id: &str,
        lease_id: &str,
    ) -> Result<RenewQueueEditOutcome, EngineError> {
        if !self.is_host(chat_id) {
            return Err(EngineError::Other(format!(
                "device {} does not host chat {chat_id}",
                self.inner.config.device_id
            )));
        }
        let handle = self.open(chat_id)?;
        let _drain = self.hold_queue(&handle).await;
        let now = now_ms();
        let Some(item) = handle
            .doc
            .read_queue()?
            .into_iter()
            .find(|item| item.id == id)
        else {
            return Ok(RenewQueueEditOutcome::Missing);
        };
        let QueueDeliveryGate::Editing {
            lease_id: current,
            owner_device_id,
            owner_instance_id,
            acquired_at_ms,
            expires_at_ms,
            base_text_hash,
        } = item
            .delivery_gate
            .unwrap_or(QueueDeliveryGate::ReviewRequired {
                previous_lease_id: String::new(),
                owner_device_id: String::new(),
                since_ms: now,
                base_text_hash: String::new(),
            })
        else {
            return Ok(RenewQueueEditOutcome::Lost);
        };
        if current != lease_id || expires_at_ms <= now {
            if current == lease_id && expires_at_ms <= now {
                let review = QueueDeliveryGate::ReviewRequired {
                    previous_lease_id: current,
                    owner_device_id,
                    since_ms: now,
                    base_text_hash,
                };
                let _ = handle.doc.set_queued_delivery_gate(id, Some(&review));
                handle.publish_queue();
                self.save_snapshot(&handle);
            }
            return Ok(RenewQueueEditOutcome::Lost);
        }
        let expires_at_ms = now + QUEUE_EDIT_LEASE_MS;
        let renewed = QueueDeliveryGate::Editing {
            lease_id: current,
            owner_device_id,
            owner_instance_id,
            acquired_at_ms,
            expires_at_ms,
            base_text_hash,
        };
        if !handle.doc.set_queued_delivery_gate(id, Some(&renewed))? {
            return Ok(RenewQueueEditOutcome::Missing);
        }
        handle.publish_queue();
        self.arm_queue_edit_expiry(&handle, id, lease_id, expires_at_ms);
        Ok(RenewQueueEditOutcome::Renewed { expires_at_ms })
    }

    /// Resolve an edit lease. A late finish may still resolve the matching
    /// ReviewRequired generation, but can never affect a newer lease.
    pub async fn finish_queued_message_edit(
        &self,
        chat_id: &str,
        id: &str,
        lease_id: &str,
        action: FinishQueueEditAction,
        text: Option<&str>,
        expected_text_hash: Option<&str>,
    ) -> Result<FinishQueueEditOutcome, EngineError> {
        self.finish_queued_message_edit_with_attachments(
            chat_id,
            id,
            lease_id,
            action,
            text,
            expected_text_hash,
            None,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn finish_queued_message_edit_with_attachments(
        &self,
        chat_id: &str,
        id: &str,
        lease_id: &str,
        action: FinishQueueEditAction,
        text: Option<&str>,
        expected_text_hash: Option<&str>,
        attachments: Option<&[String]>,
    ) -> Result<FinishQueueEditOutcome, EngineError> {
        if !self.is_host(chat_id) {
            return Err(EngineError::Other(format!(
                "device {} does not host chat {chat_id}",
                self.inner.config.device_id
            )));
        }
        if action == FinishQueueEditAction::Commit
            && (text.is_none() || expected_text_hash.is_none())
        {
            return Err(EngineError::Other(
                "commit requires text and expectedTextHash".into(),
            ));
        }
        let handle = self.open(chat_id)?;
        let outcome = {
            let _drain = self.hold_queue(&handle).await;
            let Some(item) = handle
                .doc
                .read_queue()?
                .into_iter()
                .find(|item| item.id == id)
            else {
                return Ok(FinishQueueEditOutcome::Missing);
            };
            let (current_lease, base_text_hash) = match &item.delivery_gate {
                Some(QueueDeliveryGate::Editing {
                    lease_id,
                    base_text_hash,
                    ..
                }) => (lease_id, base_text_hash),
                Some(QueueDeliveryGate::ReviewRequired {
                    previous_lease_id,
                    base_text_hash,
                    ..
                }) => (previous_lease_id, base_text_hash),
                None => return Ok(FinishQueueEditOutcome::Lost),
            };
            if current_lease != lease_id {
                return Ok(FinishQueueEditOutcome::Lost);
            }
            if action == FinishQueueEditAction::Commit
                && (expected_text_hash != Some(base_text_hash.as_str())
                    || queue_text_hash(&item.text) != *base_text_hash)
            {
                return Ok(FinishQueueEditOutcome::Conflict {
                    current_text: item.text,
                });
            }

            let replacement = match action {
                FinishQueueEditAction::Commit => Some(queued_row_text(
                    text.unwrap_or_default(),
                    attachments.map_or(!item.attachments.is_empty(), |kept| !kept.is_empty()),
                )),
                FinishQueueEditAction::Cancel | FinishQueueEditAction::ReleaseUnchanged => None,
                FinishQueueEditAction::Discard => Some(""),
            };
            if !handle.doc.finish_queued_edit_with_attachments(
                id,
                replacement,
                if action == FinishQueueEditAction::Commit {
                    attachments
                } else {
                    None
                },
                now_ms(),
            )? {
                return Ok(FinishQueueEditOutcome::Missing);
            }
            // Edited down to nothing, the row went.
            if replacement.is_some_and(|text| text.trim().is_empty()) {
                handle.forget_send(&item.key());
                self.forget_row_mark(&handle, id);
            }
            handle.publish_queue();
            self.save_snapshot(&handle);
            match action {
                FinishQueueEditAction::Commit => FinishQueueEditOutcome::Committed,
                FinishQueueEditAction::Cancel => FinishQueueEditOutcome::Cancelled,
                FinishQueueEditAction::Discard => FinishQueueEditOutcome::Discarded,
                FinishQueueEditAction::ReleaseUnchanged => FinishQueueEditOutcome::Released,
            }
        };
        // Turn-end may already have happened while the edit was open.
        self.drain_queue(&handle).await;
        Ok(outcome)
    }

    fn arm_existing_queue_edit_expiries(&self, handle: &Arc<ChatDocHandle>) {
        let Ok(queue) = handle.doc.read_queue() else {
            return;
        };
        for item in queue {
            if let Some(QueueDeliveryGate::Editing {
                lease_id,
                expires_at_ms,
                ..
            }) = item.delivery_gate
            {
                self.arm_queue_edit_expiry(handle, &item.id, &lease_id, expires_at_ms);
            }
        }
    }

    fn arm_queue_edit_expiry(
        &self,
        handle: &Arc<ChatDocHandle>,
        id: &str,
        lease_id: &str,
        expires_at_ms: i64,
    ) {
        let delay_ms = expires_at_ms.saturating_sub(now_ms()).max(0) as u64;
        let host = self.clone();
        let handle = handle.clone();
        let id = id.to_string();
        let lease_id = lease_id.to_string();
        self.spawn_worker(async move {
            tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
            host.expire_queued_message_edit(&handle, &id, &lease_id, expires_at_ms)
                .await;
        });
    }

    /// Expire exactly the lease generation that scheduled this wake. A stale
    /// timer from before a renewal observes a different deadline and no-ops;
    /// timers for other rows are completely independent.
    async fn expire_queued_message_edit(
        &self,
        handle: &Arc<ChatDocHandle>,
        id: &str,
        lease_id: &str,
        scheduled_expires_at_ms: i64,
    ) {
        let changed = {
            let _drain = self.hold_queue(handle).await;
            let Ok(queue) = handle.doc.read_queue() else {
                return;
            };
            let Some(item) = queue.into_iter().find(|item| item.id == id) else {
                return;
            };
            let Some(QueueDeliveryGate::Editing {
                lease_id: current_lease_id,
                owner_device_id,
                expires_at_ms,
                base_text_hash,
                ..
            }) = item.delivery_gate
            else {
                return;
            };
            if current_lease_id != lease_id
                || expires_at_ms != scheduled_expires_at_ms
                || expires_at_ms > now_ms()
            {
                return;
            }
            let review = QueueDeliveryGate::ReviewRequired {
                previous_lease_id: current_lease_id,
                owner_device_id,
                since_ms: now_ms(),
                base_text_hash,
            };
            let Ok(changed) = handle.doc.set_queued_delivery_gate(id, Some(&review)) else {
                return;
            };
            if changed {
                handle.publish_queue();
                self.save_snapshot(handle);
            }
            changed
        };
        if changed {
            // If this was the head, the drain now observes ReviewRequired. If
            // it was not, publishing still updates every client's row state.
            self.drain_queue(handle).await;
        }
    }

    /// "Send this one now": take it out of the queue and put it in front of the
    /// agent, interrupting whatever is running. Deliberately blunt — it is the
    /// explicit override. The empty-composer Enter gesture reaches this path
    /// only when the selected provider cannot steer the row.
    ///
    /// `true` only where a run took it. `false` where nothing was sent, and the
    /// row is in the queue no longer: another device already took it, or a Stop
    /// had cancelled it. That one is not sent again by this
    /// ([`Self::dispatch_queued`]): it leaves the queue for the transcript,
    /// unrun, and what runs by then goes on. One that could not be sent is an
    /// error, and still queued.
    pub async fn send_queued_now(&self, chat_id: &str, id: &str) -> Result<bool, EngineError> {
        if !self.is_host(chat_id) {
            return Err(EngineError::Other(format!(
                "device {} does not host chat {chat_id}",
                self.inner.config.device_id
            )));
        }
        let handle = self.open(chat_id)?;
        // Sending one now sends ONE: the lock keeps the flush out of the idle
        // window the interrupt opens, and out of the take itself.
        let _drain = self.hold_queue(&handle).await;
        self.refuse_if_queues_closed()?;
        let Some(candidate) = handle
            .doc
            .read_queue()?
            .into_iter()
            .find(|item| item.id == id)
        else {
            return Ok(false);
        };
        if candidate.delivery_gate.is_some() {
            return Err(EngineError::Other(
                "queued message is blocked for editing or review".into(),
            ));
        }
        let Some(item) = self.take_row(&handle, &candidate.key())? else {
            return Ok(false);
        };
        self.send_taken_now(&handle, &item, QueueSend::Interrupt).await
    }

    /// The row `item`, taken because someone said now, goes out, which thaws
    /// the queue as any explicit send does, once a run has taken it (`true`).
    /// Where none
    /// did (a Stop cancelled it, or it failed) nothing was sent, and nothing
    /// here touches the freeze or whose turn is running: another send may have
    /// thawed the queue meanwhile. Under `drain_lock`, which a Stop's freeze
    /// waits for.
    async fn send_taken_now(
        &self,
        handle: &Arc<ChatDocHandle>,
        item: &QueuedMessage,
        send: QueueSend,
    ) -> Result<bool, EngineError> {
        handle.publish_queue();
        match self.dispatch_queued(handle, item, send).await {
            Ok(true) => {
                handle.queue_turn_since.store(0, Ordering::Release);
                handle.queue_paused.store(false, Ordering::Release);
                Ok(true)
            }
            Ok(false) => Ok(false),
            Err(err) => {
                // Put it back rather than swallowing what the user typed — at the
                // head, because the user just said this one was the urgent one.
                let _ = handle.doc.insert_queued(0, item);
                handle.publish_queue();
                Err(err)
            }
        }
    }

    /// Promote one held row without ever interrupting a turn. A live,
    /// steerable turn receives it as steering; if that turn has already ended,
    /// it starts normally as the next turn. Turn-boundary providers retain it
    /// in their mailbox until ready. A row's files go with it as the steer's
    /// attachments (images as images); one whose files from another device
    /// haven't landed yet stays queued, and the call says why. `true` where a
    /// run took it, or it now leads the queue to go as the turn ends; `false`
    /// as in [`Self::send_queued_now`].
    pub async fn steer_queued_now(&self, chat_id: &str, id: &str) -> Result<bool, EngineError> {
        if !self.is_host(chat_id) {
            return Err(EngineError::Other(format!(
                "device {} does not host chat {chat_id}",
                self.inner.config.device_id
            )));
        }
        let handle = self.open(chat_id)?;
        let _drain = self.hold_queue(&handle).await;
        self.refuse_if_queues_closed()?;
        let Some(candidate) = handle
            .doc
            .read_queue()?
            .into_iter()
            .find(|item| item.id == id)
        else {
            return Ok(false);
        };
        // Its files ride the steer, as images where they are. Ones still on
        // their way from another device can't go yet (the drain waits for
        // them; a steer says so).
        if !self.missing_row_attachments(&candidate).is_empty() {
            return Err(EngineError::Other(
                "this message's images are still uploading".into(),
            ));
        }
        if candidate.delivery_gate.is_some() {
            return Err(EngineError::Other(
                "queued message is blocked for editing or review".into(),
            ));
        }
        let Some(item) = self.take_row(&handle, &candidate.key())? else {
            return Ok(false);
        };
        // (Not one a Stop cancelled: nothing is to be sent next, and it goes
        // now, unrun, as it does below.)
        if self.sessions().is_some_and(|sessions| {
            sessions.defers_to_turn_end(chat_id, None)
                && !sessions.message_cancelled(chat_id, &item.id, &self.row_sent_by(&handle, &item))
        }) {
            // Send next: lead the ordinary rows; the drain delivers it the
            // moment the current turn ends.
            handle
                .doc
                .insert_queued(handle.steer_slot(&item)?, &item)?;
            handle.queue_turn_since.store(0, Ordering::Release);
            handle.queue_paused.store(false, Ordering::Release);
            handle.publish_queue();
            return Ok(true);
        }
        // Always attempt the non-interrupting path first. If no turn exists,
        // `dispatch_queued` falls through to NextTurn; if a new turn appeared
        // after our capability check, the prompt steers that turn instead.
        self.send_taken_now(&handle, &item, QueueSend::Steer).await
    }

    /// Host-only: hand queued messages to the agent when there is somewhere to
    /// put them.
    ///
    /// - Idle: send the head as the next turn (and loop — the agent is free).
    /// - Turn in flight: hold. The turn-end watcher comes back for it.
    ///
    /// One at a time by design: each send changes the status this reads.
    pub async fn drain_queue(&self, handle: &Arc<ChatDocHandle>) {
        let Some(_dispatch) = self.dispatch_guard() else {
            return; // quiesced for a Cloud sleep; lifting it re-drains
        };
        let Some(sessions) = self.sessions() else {
            return; // executor not wired yet; the set_sessions kick re-drains
        };
        if !self.is_host(&handle.chat_id) {
            return;
        }
        // One drain at a time per chat. Waiters are cheap: whoever takes the
        // lock next re-reads the queue and the status, so a drain that became
        // unnecessary while it waited simply finds nothing to do.
        let _drain = self.hold_queue(handle).await;
        self.thaw_recovered_queue(handle, &sessions);
        if handle.queue_paused.load(Ordering::Acquire) {
            return;
        }
        loop {
            // Each step, whatever has thawed the queue since: nothing is
            // awaited between this and the row being taken.
            if self.queues_closed() {
                return;
            }
            // One reading of the session per step: whether the queue's turn
            // failed and whether a turn is in flight come from the same
            // `Session`. Read apart, a drain woken at the run's end could see
            // the turn still running (no outcome yet) and then, a moment
            // later, no longer in flight, and send the next row into the
            // agent that had just failed.
            let session = sessions.session_status(&handle.chat_id);
            let in_flight = session.as_ref().is_some_and(crate::sessions::is_active);
            // The end of a turn the queue began is read here, before anything
            // else, even with nothing queued behind it: left unread, a later
            // turn someone sent would be taken for the queue's own.
            let queue_turn_failed = Self::queued_turn_errored(handle, session.as_ref());
            let Ok(Some(head)) = handle.doc.read_queue().map(|q| q.into_iter().next()) else {
                return;
            };
            // A turn the queue began of itself that ended in an error: the
            // next row waits for an explicit send, as after a Stop, rather
            // than going straight into the agent that just failed (B75). A
            // turn someone sent that fails still releases the queue once, and
            // so does one sent while the queue's turn ran (parked for its end:
            // that send cleared the mark).
            if queue_turn_failed && !in_flight {
                tracing::warn!(chat = %handle.chat_id,
                    "a turn the queue began ended in an error: the queue waits for an explicit send");
                handle.queue_paused.store(true, Ordering::Release);
                return;
            }
            match &head.delivery_gate {
                Some(QueueDeliveryGate::Editing {
                    lease_id,
                    owner_device_id,
                    expires_at_ms,
                    base_text_hash,
                    ..
                }) if *expires_at_ms <= now_ms() => {
                    let review = QueueDeliveryGate::ReviewRequired {
                        previous_lease_id: lease_id.clone(),
                        owner_device_id: owner_device_id.clone(),
                        since_ms: now_ms(),
                        base_text_hash: base_text_hash.clone(),
                    };
                    let _ = handle.doc.set_queued_delivery_gate(&head.id, Some(&review));
                    handle.publish_queue();
                    self.save_snapshot(handle);
                    return;
                }
                Some(QueueDeliveryGate::Editing {
                    lease_id,
                    expires_at_ms,
                    ..
                }) => {
                    self.arm_queue_edit_expiry(handle, &head.id, lease_id, *expires_at_ms);
                    return;
                }
                Some(QueueDeliveryGate::ReviewRequired { .. }) => return,
                None => {}
            }
            // In flight, not just Working: an agent parked on a question owns
            // the turn too, and the composer queues on the same reading. Taking
            // `AwaitingInput` for idle would send the follow-up as a fresh turn
            // and abandon the question. In flight at this step's reading, or
            // since: a turn that began after it holds the row as well.
            if in_flight || sessions.turn_in_flight(&handle.chat_id) {
                return; // All queued messages wait, including rows from older clients.
            }
            // A row from another device names its images by `pending://` ref
            // while the bytes chase it over the peer link. Hold it (in order)
            // until they land — UploadCommit re-drains — rather than handing
            // the agent refs it cannot open.
            let missing = self.missing_row_attachments(&head);
            if !missing.is_empty() {
                self.fetch_from_store(&handle.chat_id, &missing);
                // Nothing on the way: the row fails, with a retry, rather than
                // wait for bytes that aren't coming.
                if self.row_bytes_lost(&head, &missing) && self.fail_queued_row(handle, &head) {
                    self.forget_store_looks(&missing);
                    continue;
                }
                tracing::info!(chat = %handle.chat_id, row = %head.id,
                    "queued row held: attachment bytes in transit");
                self.arm_attachment_wait(handle);
                return;
            }
            let send = QueueSend::NextTurn;
            // A send or steer someone made, held for the turn's end, is
            // theirs when it goes, never the queue's own turn.
            let explicit = lock(&handle.held_sends).contains_key(&head.key())
                || lock(&handle.steered_rows).contains(&head.key());
            // Take it only once we know it is going out — a row that stays in
            // the queue on a failed send is recoverable; a vanished one is not.
            let Ok(Some(item)) = self.take_row(handle, &head.key()) else {
                return;
            };
            lock(&handle.steered_rows).retain(|row| *row != item.key());
            handle.publish_queue();
            let since = if explicit { 0 } else { now_ms() };
            handle.queue_turn_since.store(since, Ordering::Release);
            match self.dispatch_queued(handle, &item, send).await {
                Ok(true) => {}
                // No turn began, for a later one to be taken for.
                Ok(false) => handle.queue_turn_since.store(0, Ordering::Release),
                Err(err) => {
                    tracing::warn!(chat = %handle.chat_id, error = %err, "queued send failed");
                    handle.queue_turn_since.store(0, Ordering::Release);
                    handle.queue_paused.store(true, Ordering::Release);
                    let _ = handle.doc.insert_queued(0, &item);
                    handle.publish_queue();
                    return;
                }
            }
        }
    }

    /// A Stop acts on everything sent before it, in the order the user sent
    /// it. Controls bypass the prompt drain (so a stalled provider stays
    /// stoppable), which let a Stop execute before a send queued ahead of it
    /// had dispatched: with no turn yet it did nothing and the turn then ran
    /// in full; mid-turn, the earlier steer landed after the Stop and read as
    /// the user's next message, re-running in the fresh runtime. Wait for
    /// earlier prompts to dispatch (milliseconds) — bounded short while a
    /// turn is in flight, so a provider wedged on backpressure still stops.
    async fn await_earlier_prompts(
        &self,
        sessions: &SessionsEngine,
        handle: &Arc<ChatDocHandle>,
        stop_id: &str,
    ) {
        let started = tokio::time::Instant::now();
        loop {
            let bound = if sessions.turn_in_flight(&handle.chat_id) {
                std::time::Duration::from_secs(2)
            } else {
                std::time::Duration::from_secs(15)
            };
            if started.elapsed() >= bound {
                return;
            }
            let Ok(commands) = handle.doc.read_commands() else {
                return;
            };
            let Some(at) = commands.iter().position(|c| c.id == stop_id) else {
                return;
            };
            let earlier_prompt = commands[..at].iter().any(|c| {
                c.status == SessionCommandStatus::Pending
                    && matches!(
                        c.payload,
                        SessionCommandPayload::Run { .. } | SessionCommandPayload::Steer { .. }
                    )
            });
            if !earlier_prompt {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    }

    /// A prompt queued after a control that is still executing (a Stop
    /// tearing the runtime down) waits for it: running ahead of it put the
    /// user's next message into the runtime the Stop was killing.
    async fn await_earlier_controls(&self, handle: &Arc<ChatDocHandle>, prompt_id: &str) {
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(30);
        while tokio::time::Instant::now() < deadline {
            let Ok(commands) = handle.doc.read_commands() else {
                return;
            };
            let Some(at) = commands.iter().position(|c| c.id == prompt_id) else {
                return;
            };
            let earlier_control = {
                let executing = lock(&self.inner.executing);
                commands[..at].iter().any(|c| {
                    c.status == SessionCommandStatus::Pending
                        && !matches!(
                            c.payload,
                            SessionCommandPayload::Run { .. } | SessionCommandPayload::Steer { .. }
                        )
                        && executing.contains(&c.id)
                })
            };
            if !earlier_control {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    }

    /// Stop the active turn without treating the resulting Idle transition as
    /// permission to release the next queued message. The same lock used by
    /// drains closes the race between clicking Cancel and the status watcher.
    /// A parked runtime still running background work is stopped too: the
    /// idle reaper spares it, so Stop is what ends that work.
    async fn interrupt_and_pause_queue(
        &self,
        sessions: &SessionsEngine,
        handle: &Arc<ChatDocHandle>,
    ) -> Result<bool, EngineError> {
        let _drain = self.hold_queue(handle).await;
        // Counted with no turn to stop too: a run that died may have left
        // messages sent before this Stop on their way again.
        sessions.count_user_stop(&handle.chat_id);
        // Those a Stop's mark is on go with no turn to stop too. The mark is
        // in memory, and its command, run again after a restart, may take it
        // first: the row would be left to run.
        let cancelled = self.cancelled_rows(handle);
        self.show_rows_unrun(handle, cancelled);
        if !sessions.turn_in_flight(&handle.chat_id)
            && !sessions.holds_background_work(&handle.chat_id)
        {
            return Ok(false);
        }
        handle.queue_frozen_by_recovery.store(false, Ordering::Release);
        handle.queue_paused.store(true, Ordering::Release);
        self.cancel_held_sends(handle);
        match sessions.interrupt(&handle.chat_id).await {
            Ok(true) => Ok(true),
            Ok(false) => {
                handle.queue_paused.store(false, Ordering::Release);
                Ok(false)
            }
            Err(err) => {
                handle.queue_paused.store(false, Ordering::Release);
                Err(err)
            }
        }
    }

    /// Whether the last turn the queue began of itself has ended, in an
    /// error. Its end is read once: whatever it said, the mark is cleared.
    /// Read from the drain step's one `session` reading, never a fresh one.
    fn queued_turn_errored(handle: &ChatDocHandle, session: Option<&zeron_proto::Session>) -> bool {
        let since = handle.queue_turn_since.load(Ordering::Acquire);
        if since == 0 {
            return false;
        }
        let Some(outcome) = session
            .and_then(|session| session.last_turn_outcome.as_ref())
            .filter(|outcome| outcome.finished_at.timestamp_millis() >= since)
        else {
            return false; // not ended yet (or never begun): nothing to read
        };
        handle.queue_turn_since.store(0, Ordering::Release);
        outcome.status == zeron_proto::DoneStatus::Errored
    }

    /// Take out of a chat's queue, at its host, every row `take` picks, under
    /// the lock every delivery takes: once this returns none of them can
    /// reach the agent. The rows taken, in queue order. For the queue's owner
    /// to clear rows it alone knows are stale (a hub's reminder for a turn
    /// that is over, say), without touching the rest.
    pub async fn drop_queued_where(
        &self,
        chat_id: &str,
        take: impl Fn(&QueuedMessage) -> bool,
    ) -> Result<Vec<QueuedMessage>, EngineError> {
        if !self.is_host(chat_id) {
            return Err(EngineError::Other(format!(
                "device {} does not host chat {chat_id}",
                self.inner.config.device_id
            )));
        }
        let handle = self.open(chat_id)?;
        let _drain = self.hold_queue(&handle).await;
        let picked: Vec<QueuedMessage> = handle
            .doc
            .read_queue()?
            .into_iter()
            .filter(|row| take(row))
            .collect();
        let mut taken = Vec::with_capacity(picked.len());
        for row in picked {
            if handle.doc.remove_queued_row(&row.key())? {
                handle.forget_send(&row.key());
                self.forget_row_mark(&handle, &row.id);
                taken.push(row);
            }
        }
        if !taken.is_empty() {
            handle.publish_queue();
        }
        Ok(taken)
    }

    /// A Stop cancels the messages sent during the turn it stops: the sends
    /// and steers held for that turn's end leave the queue (the user's own
    /// queued rows stay, paused) and land in the transcript unrun — never
    /// to start the stopped work again in the next runtime.
    fn cancel_held_sends(&self, handle: &Arc<ChatDocHandle>) {
        let held: Vec<QueuedRowKey> = {
            let sends = lock(&handle.held_sends);
            let mut steered = lock(&handle.steered_rows);
            sends.keys().cloned().chain(steered.drain(..)).collect()
        };
        self.show_rows_unrun(handle, held);
    }

    /// The rows in the queue left by a command a Stop's mark is on, as their
    /// delivery would find them ([`Self::may_have_left`]). One held before the
    /// engine restarted is among no `held_sends` or `steered_rows` since, and a
    /// command given to the engine again there finds its row waiting already
    /// ([`Self::hold_until_turn_end`]): only its mark tells that it is stopped.
    fn cancelled_rows(&self, handle: &ChatDocHandle) -> Vec<QueuedRowKey> {
        let Some(sessions) = self.sessions() else {
            return Vec::new();
        };
        let _under_way = lock(&handle.under_way);
        let rows = handle.doc.read_queue().unwrap_or_default();
        rows.iter()
            .filter(|row| {
                let marked = sessions.cancelled_commands(&handle.chat_id, &row.id);
                marked.iter().any(|command| self.may_have_left(handle, row, command))
            })
            .map(QueuedMessage::key)
            .collect()
    }

    /// These rows, which a Stop cancelled, leave the queue for the transcript,
    /// unrun, and no mark of a command that is over stays for them. Under
    /// `drain_lock`.
    fn show_rows_unrun(&self, handle: &Arc<ChatDocHandle>, rows: Vec<QueuedRowKey>) {
        let mut changed = false;
        for key in rows {
            let taken = self.take_row(handle, &key);
            // (Once taken: till then it says how the row is shown.)
            let row = taken.as_ref().ok().and_then(|row| row.as_ref());
            let goes_by = row.map_or(key, |row| row.key());
            // As its delivery would have shown it, its files named.
            let whole = row.and_then(|row| row_said(handle, row).words);
            handle.forget_send(&goes_by);
            let (Ok(Some(row)), Some(whole)) = (taken, whole) else {
                continue;
            };
            changed = true;
            {
                // (Under way till its message is written, but never dispatched.)
                let _under_way = lock(&handle.under_way);
                self.forget_spent_marks(handle, None, &row.id);
            }
            #[cfg(test)]
            self.at_seam(CancelSeam::Delivering);
            if let Err(err) = handle.write_user_message(&row.id, &whole, row.issued_at) {
                tracing::warn!(chat = %handle.chat_id, error = %err, "cancelled held send write failed");
            }
        }
        if changed {
            handle.publish_queue();
        }
    }

    /// A queue row is taken out unsent: the mark a Stop left on its message,
    /// which its delivery would have taken ([`Self::spend_cancel_mark`]),
    /// goes with it ([`Self::forget_spent_marks`]).
    fn forget_row_mark(&self, handle: &ChatDocHandle, row_id: &str) {
        let under_way = lock(&handle.under_way);
        self.forget_spent_marks(handle, under_way.row.as_ref(), row_id);
    }

    /// The marks on the message id `id` that no dispatch is to take go, or
    /// they would drop what goes out next under it. Not one left on a command
    /// still to come that sends the same message, which takes it itself: a
    /// row's own, should it still be executing, as it is resolved. Nor one
    /// whose command left another row, in the queue or `out` of it on its way,
    /// nor a revival's. Under `under_way`.
    fn forget_spent_marks(&self, handle: &ChatDocHandle, out: Option<&QueuedMessage>, id: &str) {
        let Some(sessions) = self.sessions() else {
            return;
        };
        let chat_id = &handle.chat_id;
        if sessions.cancelled_commands(chat_id, id).is_empty() || sessions.reviving_message(chat_id, id) {
            return;
        }
        let (Ok(commands), Ok(rows)) = (handle.doc.read_commands(), handle.doc.read_queue()) else {
            return;
        };
        sessions.forget_cancelled_row(chat_id, id, |command| {
            self.command_over(&commands, command) && !self.left_one_of(handle, rows.iter().chain(out), id, command)
        });
    }

    /// Whether a command is over, as `commands` say or the processed ledger
    /// does.
    fn command_over(&self, commands: &[SessionCommandEntry], command_id: &str) -> bool {
        match commands.iter().find(|c| c.id == command_id) {
            Some(c) if c.status != SessionCommandStatus::Pending => true,
            // Run by relay, its row still pending: over once it is claimed
            // and no longer executing.
            _ => {
                self.inner.store.is_processed(command_id).unwrap_or(false)
                    && !lock(&self.inner.executing).contains(command_id)
            }
        }
    }

    /// Take a row out of the queue to hand it on or put it back elsewhere.
    /// Under `drain_lock`, and kept until that is done ([`TakenRow`]). Under a
    /// new id, which it keeps if it is put back, where it clashes with what is
    /// shown or on its way under its own ([`Said::clashes`]), or with a message
    /// still to come that a Stop cancelled: sent again by who doesn't know whose
    /// it is ([`SentBy`]), it would be dropped for that one.
    fn take_row<'a>(&self, handle: &'a ChatDocHandle, key: &QueuedRowKey) -> Result<Option<TakenRow<'a>>, DocError> {
        let mut under_way = lock(&handle.under_way);
        let Some(mut item) = handle.doc.take_queued_row(key)? else {
            return Ok(None);
        };
        // What an earlier delivery under this id left behind is not for this
        // one. (That delivery's worker waits for the drain this one is in.)
        self.forget_spent_marks(handle, Some(&item), &key.id);
        let mine = row_said(handle, &item);
        // (Out of the queue already: no failed look may lose it.)
        let clash = said_under(handle, &under_way, &key.id, None)
            .map_or(true, |said| said.iter().any(|said| said.clashes(&mine)));
        let cancelled = self.cancelled_others(handle, &key.id, &mine);
        // (Not by what it was sent by: edited since, it says something else.)
        let cancelled = !cancelled.is_empty() && {
            let own = self.left_by(handle, &item);
            cancelled.iter().any(|command| !own.contains(command))
        };
        if clash || cancelled {
            let to = new_id();
            self.rename_row(handle, &mut item, to);
        }
        under_way.row = Some(item.clone());
        Ok(Some(TakenRow { handle, item }))
    }

    /// The commands a Stop's mark is on under the message id `id` whose message
    /// clashes with `mine` ([`Said::clashes`]). Dispatched under that id by a
    /// sender not known ([`SentBy`]: a revival of it), `mine` would be dropped
    /// for theirs.
    fn cancelled_others(&self, handle: &ChatDocHandle, id: &str, mine: &Said) -> Vec<String> {
        let mut marked = self.sessions().map_or_else(Vec::new, |sessions| sessions.cancelled_commands(&handle.chat_id, id));
        if !marked.is_empty() {
            let commands = handle.doc.read_commands().unwrap_or_default();
            marked.retain(|command| {
                let sent = commands.iter().find(|sent| sent.id == *command);
                sent.and_then(command_said).is_some_and(|said| said.clashes(mine))
            });
        }
        marked
    }

    /// Whether what is on its way under `id`, or shown and maybe still to
    /// reach the agent, is another message than the one `command` sends, and
    /// clashes with it. Not one shown where a row waits under `id`, or is on its
    /// way, that may be the command's own: it was left by it, whatever it says
    /// since it was edited, or it says the same. That row is told apart as it is
    /// taken, and takes the mark left here along ([`Self::take_row`]); on its
    /// way, it may be what is shown. Nor anything once `command` has claimed
    /// `id`, which it can't where that clashes ([`Self::claim_id`]), nor can a
    /// row that clashes be taken under it then ([`Self::take_row`]). What is
    /// there says the same, maybe in other words since: what is shown names its
    /// files by their paths here ([`Self::resolve_request_attachments`]), and a
    /// held row reads as if it listed its own once its request is taken to be
    /// sent ([`row_said`]).
    fn another_under(&self, handle: &ChatDocHandle, under_way: &UnderWay, id: &str, command: &SessionCommandEntry) -> bool {
        let Some(said) = command_said(command) else {
            return false;
        };
        let row = under_way.row.as_ref().filter(|row| row.id == id);
        let send = under_way.send.as_ref().filter(|send| send.message_id == id);
        if send.is_some_and(|send| send.command == command.id) {
            return false;
        }
        row.is_some_and(|row| row_said(handle, row).clashes(&said) && !self.left_by(handle, row).contains(&command.id))
            || send.is_some_and(|send| send.said.clashes(&said))
            || (shown_under(handle, id).is_ok_and(|shown| shown.is_some_and(|shown| shown.clashes(&said)))
                && !handle.doc.read_queue().map_or(true, |rows| {
                    rows.iter().chain(&under_way.row).any(|row| {
                        let own = || self.left_by(handle, row).contains(&command.id);
                        row.id == id && (own() || !row_said(handle, row).clashes(&said))
                    })
                }))
    }

    /// The row `item` goes by the id `to` from here on, with all that is kept
    /// for it: the commands that left it, the request it was sent with and its
    /// place among the steered. Another row's under the old id, an agent's or
    /// not, stay with it. Under `under_way`. Whoever left it is noted from here
    /// on, if nothing did since a restart: no command sends a message under the
    /// new id, to be found by it ([`Self::left_by`]).
    fn rename_row(&self, handle: &ChatDocHandle, item: &mut QueuedMessage, to: String) {
        let was = item.key();
        let commands = self.left_by(handle, item);
        for command in &commands {
            self.rename_send(handle, command, &to);
        }
        item.id = to;
        let now = item.key();
        let own: Vec<_> = commands.into_iter().map(|command| LeftBy { command, row: now.clone() }).collect();
        let mut rows = lock(&handle.left_rows);
        let mut others = rows.remove(&was.id).unwrap_or_default();
        others.retain(|sent| sent.row != was);
        for (id, left) in [(&now.id, own), (&was.id, others)] {
            if !left.is_empty() {
                rows.insert(id.clone(), left);
            }
        }
        drop(rows);
        let mut held = lock(&handle.held_sends);
        if let Some(request) = held.remove(&was) {
            held.insert(now.clone(), request);
        }
        drop(held);
        for steered in lock(&handle.steered_rows).iter_mut().filter(|row| **row == was) {
            *steered = now.clone();
        }
    }

    /// Everything that takes from the queue or changes a row of it by its id
    /// holds this. The rows in it that can't go under one id
    /// ([`Said::clashes`]) have been parted.
    async fn hold_queue<'a>(&self, handle: &'a ChatDocHandle) -> tokio::sync::MutexGuard<'a, ()> {
        let drain = handle.drain_lock.lock().await;
        if let Err(err) = self.part_rows(handle) {
            tracing::warn!(chat = %handle.chat_id, error = %err, "queued rows under one id not parted");
        }
        drain
    }

    /// A row another device queued can come in under the id of one that waits
    /// here: neither device knew of the other's. One of them keeps the id and
    /// what clashes with it gets a new one. That is the one being edited,
    /// whose editor knows it by the id, or else a person's, or the first.
    fn part_rows(&self, handle: &ChatDocHandle) -> Result<(), DocError> {
        if handle.doc.queue_is_empty() || !self.is_host(&handle.chat_id) {
            return Ok(());
        }
        let _under_way = lock(&handle.under_way);
        let queue = handle.doc.read_queue()?;
        let mut parted = false;
        for (at, row) in queue.iter().enumerate() {
            let same_id = || queue.iter().enumerate().filter(|(_, other)| other.id == row.id);
            if same_id().nth(1).is_none() {
                continue;
            }
            let keeps = same_id().min_by_key(|(at, row)| (row.delivery_gate.is_none(), row_said(handle, row).by_agent, *at));
            let mine = row_said(handle, row);
            if keeps.is_none_or(|(kept, other)| kept == at || !row_said(handle, other).clashes(&mine)) {
                continue;
            }
            let to = new_id();
            if handle.doc.rename_queued_row(&row.key(), &to)? {
                self.rename_row(handle, &mut row.clone(), to);
                parted = true;
            }
        }
        if parted {
            handle.publish_queue();
        }
        Ok(())
    }

    /// The commands that left the queue row `row`, as noted then or, once no
    /// note is left (as after a restart), those that are over and may have left
    /// it ([`Self::may_have_left`]), as a Stop's mark is kept for them. Another's
    /// row under that id is none of theirs.
    fn left_by(&self, handle: &ChatDocHandle, row: &QueuedMessage) -> Vec<String> {
        let key = row.key();
        let noted: Vec<String> = lock(&handle.left_rows)
            .values()
            .flatten()
            .filter(|left| left.row == key)
            .map(|left| left.command.clone())
            .collect();
        if !noted.is_empty() {
            return noted;
        }
        let commands = handle.doc.read_commands().unwrap_or_default();
        commands
            .iter()
            .filter(|sent| {
                sent.payload.message_id().unwrap_or(&sent.id) == row.id
                    && self.command_over(&commands, &sent.id)
                    && self.may_have_left(handle, row, &sent.id)
            })
            .map(|sent| sent.id.clone())
            .collect()
    }

    /// Whose marks cancel `row` as it goes out: those of the commands that left
    /// it. Not one on another command that sends the same message again and is
    /// yet to run: the row is not that one's copy, and would run it after its
    /// Stop by taking its mark. Where none that is over left it, as when its
    /// command is given to the engine again after a restart, those that may have.
    fn row_sent_by(&self, handle: &ChatDocHandle, row: &QueuedMessage) -> SentBy {
        let _under_way = lock(&handle.under_way);
        let mut commands = self.left_by(handle, row);
        if commands.is_empty() {
            let sent = handle.doc.read_commands().unwrap_or_default();
            commands = sent
                .into_iter()
                .filter(|sent| sent.payload.message_id().unwrap_or(&sent.id) == row.id)
                .map(|sent| sent.id)
                .collect();
            // (One whose mark was put on this id, or that is not in the doc.)
            if let Some(sessions) = self.sessions() {
                commands.extend(sessions.cancelled_commands(&handle.chat_id, &row.id));
            }
            commands.retain(|command| self.may_have_left(handle, row, command));
        }
        SentBy::commands(commands)
    }

    /// Whether `command_id` may have left one of `rows` that is under `id`
    /// ([`Self::may_have_left`]).
    fn left_one_of<'r>(
        &self,
        handle: &ChatDocHandle,
        rows: impl IntoIterator<Item = &'r QueuedMessage>,
        id: &str,
        command_id: &str,
    ) -> bool {
        rows.into_iter().any(|row| row.id == id && self.may_have_left(handle, row, command_id))
    }

    /// Whether `row`, under the id of the message `command_id` sends, may be
    /// the one it left in the queue, and not another message's that has the
    /// same id. Under `under_way`, as a row goes by a new id there
    /// ([`Self::rename_row`]).
    fn may_have_left(&self, handle: &ChatDocHandle, row: &QueuedMessage, command_id: &str) -> bool {
        {
            let key = row.key();
            let left = lock(&handle.left_rows);
            let mut noted = left.values().flatten().filter(|left| left.command == command_id || left.row == key).peekable();
            if noted.peek().is_some() {
                return noted.any(|left| left.command == command_id && left.row == key);
            }
        }
        // Nothing noted of either, as after a restart. What a command leaves
        // in the queue is put there by this host, an agent's as an agent's
        // ([`Self::hold_until_turn_end`]).
        if row.issued_by != self.inner.config.device_id {
            return false;
        }
        let by_agent = row_said(handle, row).by_agent;
        let commands = handle.doc.read_commands().unwrap_or_default();
        let sent_at = match commands.iter().find(|sent| sent.id == command_id) {
            Some(sent) if command_said(sent).is_none_or(|said| said.by_agent != by_agent) => return false,
            Some(sent) if was_held(sent.resolution.as_deref()) => return true,
            Some(sent) if !may_have_held(sent) => return false,
            Some(sent) => Some(sent.issued_at),
            None => {
                let relayed = lock(&handle.relayed_prompts);
                relayed.iter().find(|sent| sent.command_id == command_id).map(|sent| sent.issued_at)
            }
        };
        // No outcome says that it left one: cut short by a restart, or run by
        // relay. Its row is no later than the command: it has the command's
        // own time, or an earlier one where the sender's clock is ahead or the
        // command is a retry of the send that left it. (Nothing known of the
        // command: it may be its row.)
        sent_at.is_none_or(|at| row.issued_at <= at)
    }

    /// Take the id `entry`'s message goes under, in one look with whether it
    /// is free: nothing else can take it in between, and nothing sees it taken
    /// by a send that is then refused. An agent's is refused (`None`) where the
    /// id [is taken](id_taken). Anyone else's, sent before an agent's took its
    /// id but here only now, goes under a new one: that is the entry given back.
    fn claim_id<'a, 'e>(
        &self,
        handle: &'a ChatDocHandle,
        entry: &'e SessionCommandEntry,
    ) -> Result<Option<ClaimedEntry<'a, 'e>>, DocError> {
        use std::borrow::Cow;
        let Some(said) = command_said(entry) else {
            return Ok(Some((None, Cow::Borrowed(entry))));
        };
        let mut entry = Cow::Borrowed(entry);
        let mut message_id = entry.payload.message_id().unwrap_or(&entry.id).to_owned();
        let mut under_way = lock(&handle.under_way);
        // What an earlier delivery under this id left behind is not for this
        // one, as in [`Self::take_row`]. (Its own mark stays: it is not over.)
        self.forget_spent_marks(handle, under_way.row.as_ref(), &message_id);
        if said.by_agent {
            if id_taken(handle, &under_way, Some(&entry.id), &entry.payload)? {
                return Ok(None);
            }
            // A Stop's mark on a message sent after it under that id is not
            // for this one. That one has yet to claim the id: its mark waits
            // for it elsewhere, as where the Stop came later
            // ([`Self::cancel_pending_prompts`]).
            if let Some(sessions) = self.sessions() {
                for command in self.cancelled_others(handle, &message_id, &said) {
                    sessions.cancelled_command_sends(&handle.chat_id, &command, &new_id());
                }
            }
        } else if clashes_here(handle, &under_way, &message_id, &said, Some(&entry.id))?
            || !self.cancelled_others(handle, &message_id, &said).is_empty()
        {
            message_id = new_id();
            entry.to_mut().payload.set_message_id(&message_id);
            self.rename_send(handle, &entry.id, &message_id);
        }
        // (A Stop's mark on it may have been kept off this id till now.)
        if let Some(sessions) = self.sessions() {
            sessions.cancelled_command_sends(&handle.chat_id, &entry.id, &message_id);
        }
        #[cfg(test)]
        self.at_seam(CancelSeam::Looked);
        let stopped =
            self.sessions().is_some_and(|sessions| sessions.cancelled_with_command(&handle.chat_id, &entry.id).is_some());
        under_way.send = Some(ClaimedSend { command: entry.id.clone(), message_id, said, stopped });
        Ok(Some((Some(ClaimedId(handle)), entry)))
    }

    /// The message `command` sends goes under the id `to` here. A Stop knows
    /// it by the one it was sent under: its mark, left already or still to be
    /// ([`Self::cancel_pending_prompts`]), is on the one it goes by, and the
    /// message is one sent before that Stop ([`stop_target_ended`]).
    fn rename_send(&self, handle: &ChatDocHandle, command: &str, to: &str) {
        let mut renamed = lock(&handle.renamed_sends);
        renamed.retain(|(id, _)| id != command);
        if renamed.len() >= RELAYED_PROMPTS_KEPT {
            renamed.remove(0);
        }
        renamed.push((command.to_owned(), to.to_owned()));
        for sent in lock(&handle.relayed_prompts).iter_mut().filter(|sent| sent.command_id == command) {
            sent.message_id = to.to_owned();
        }
        // (Before the list is let go: no Stop marks the old id in between.)
        if let Some(sessions) = self.sessions() {
            sessions.cancelled_command_sends(&handle.chat_id, command, to);
        }
    }

    /// Send one taken queue row. `false`: no run took it, and it is in the
    /// transcript unrun, for a Stop cancelled it. However it is sent: a Stop
    /// is undone by saying the message again, never by a row it left behind,
    /// so "send now" drops one as a steer does
    /// ([`SessionsEngine::steer_now_into`]), before it stops anything.
    async fn dispatch_queued(
        &self,
        handle: &Arc<ChatDocHandle>,
        item: &QueuedMessage,
        send: QueueSend,
    ) -> Result<bool, EngineError> {
        let Some(sessions) = self.sessions() else {
            return Err(EngineError::Other("sessions engine not wired".into()));
        };
        #[cfg(test)]
        self.at_seam(CancelSeam::Delivering);
        let chat_id = &handle.chat_id;
        // Keep the queue row's identity when it becomes a real user message.
        // The submitting viewport learns this id from QueueMessage and can
        // therefore wait without disturbing the active turn's runway, then
        // anchor the prompt only once this exact row reaches the transcript.
        let message_id = item.id.clone();
        let sent_by = self.row_sent_by(handle, item);
        if !self.missing_row_attachments(item).is_empty() {
            return Err(EngineError::Other(
                "this message's images are still uploading".into(),
            ));
        }
        let mut attachments = item.attachments.clone();
        // A send held for the turn end goes out exactly as it was sent: its
        // text never carried the queue's image note.
        let held = lock(&handle.held_sends).remove(&item.key());
        #[cfg(test)]
        self.at_seam(CancelSeam::Unheld);
        let mut prompt = if held.is_some() {
            item.text.clone()
        } else {
            queued_message_prompt(&item.text, &attachments)
        };
        self.resolve_attachment_refs(&mut prompt, &mut attachments);
        // A Stop cancelled it, marked in the queue already with its command yet
        // to be resolved, and not cleared from there
        // ([`Self::cancel_held_sends`]): a host's own stop clears none. (Marked
        // before, it is never held: [`Self::hold_until_turn_end`].) Out of the
        // queue, and no dispatch writes it: still the user's message, it stays
        // in the transcript, unrun. (Written already, this changes nothing.
        // Never an error, which would put the row back with its mark spent, to
        // run.)
        let show_unrun = |whole: &str| {
            if let Err(err) = handle.write_user_message(&message_id, whole, item.issued_at.min(now_ms())) {
                tracing::warn!(chat = %chat_id, error = %err, "cancelled queued message write failed");
            }
        };
        // Looked at before the turn in flight is touched: that one began, or
        // went on, after the Stop, and would be lost for nothing.
        if sessions.take_cancelled_message(chat_id, &message_id, &sent_by) {
            tracing::info!(chat = %chat_id, ?send, "queued message cancelled by a later Stop: not dispatched");
            show_unrun(&prompt);
            return Ok(false);
        }
        if send == QueueSend::Steer {
            match sessions
                .steer_now(
                    chat_id,
                    prompt.as_str(),
                    attachments.clone(),
                    SendId { id: Some(message_id.clone()), by: sent_by.clone() },
                    now_ms(),
                    false,
                )
                .await?
            {
                SteerOutcome::Accepted => return Ok(true),
                SteerOutcome::DeferredByUpdate => {
                    return Err(EngineError::Other(
                        "agent update pending; the message remains queued".into(),
                    ));
                }
                // The run died under us between the status read and the send;
                // fall through and start a fresh turn with it.
                SteerOutcome::NotSteerable => {}
            }
        }
        // Same reading of "busy" as the drain: a turn parked on a question is
        // still a turn, and it has to be stopped before this one starts.
        // The message replaces the turn, not the agent: its background work
        // keeps running (only the user's Stop tears that down).
        if send == QueueSend::Interrupt && sessions.turn_in_flight(chat_id) {
            sessions.stop_turn(chat_id).await?;
        }
        let previous = sessions.last_request(chat_id);
        // ... and on its model, effort and options, not the chat's saved ones.
        let request = held.or_else(|| {
            self.request_from_chat_row(chat_id, &prompt)
                .map(|mut current| {
                    if let Some(previous) = &previous {
                        current.auto_approve = previous.auto_approve;
                        current.worktree = previous.worktree.clone();
                    }
                    current
                })
                .or(previous)
        });
        let Some(mut request) = request else {
            return Err(EngineError::Other(
                "no live run and no prior run config".into(),
            ));
        };
        // A row keeps one text, the whole message's: a held run's framing and
        // its words apart are its request's still, where nothing was
        // rewritten in them since.
        if prompt != request.combined_prompt() {
            request.prompt = prompt;
            request.prompt_prefix = None;
        }
        request.resume = None; // dispatch re-derives the harness session
        request.attachments = attachments;
        let harness = self.harness_for_request(chat_id, &request);
        let whole = request.combined_prompt().into_owned();
        let send = SendId { id: Some(message_id.clone()), by: sent_by };
        let run = self
            .dispatch_with_source_context(&sessions, chat_id, harness, request, send)
            .await?;
        // No run took it: a Stop has cancelled it since.
        if run.is_empty() {
            show_unrun(&whole);
        }
        Ok(!run.is_empty())
    }

    /// The Run or Steer being executed has been taken by a run: the deliberate
    /// action that thaws a queue frozen by Cancel, and makes the turn now
    /// running no longer the queue's own: how it ends never pauses it (B75).
    /// Not where a Stop has cancelled the send meanwhile
    /// ([`UnderWay::send_stopped`]).
    fn thaw_after_send(&self, handle: &ChatDocHandle) {
        #[cfg(test)]
        self.at_seam(CancelSeam::Thawing);
        let under_way = lock(&handle.under_way);
        if !under_way.send_stopped() {
            handle.queue_turn_since.store(0, Ordering::Release);
            handle.queue_paused.store(false, Ordering::Release);
        }
    }

    /// Persist remote host discovery separately from the outgoing room rows.
    /// A row ACK does not prove a cold host has been told to open its room.
    fn nudge_remote_host(&self, chat_id: &str) {
        if self.inner.config.edge.is_none() || self.remote_host_for(chat_id).is_none() {
            return;
        }
        if let Err(err) = self.inner.store.schedule_sync_job(chat_id, "remote-wake") {
            tracing::warn!(chat = %chat_id, %err, "remote host wake persistence failed");
        }
    }

    /// The chat's host device when it is NOT this engine (mirrors
    /// `nudge_remote_host`'s ownership read).
    fn remote_host_for(&self, chat_id: &str) -> Option<String> {
        let workspace = self.workspace()?;
        let host_device = match workspace.chat(chat_id) {
            Ok(Some(chat)) => chat.device_id,
            _ => return None,
        };
        (host_device != self.inner.config.device_id).then_some(host_device)
    }

    /// Durable-delivery escort for one queued command aimed at a REMOTE host:
    ///
    /// 1. push any queued attachment bytes over the peer link (retry until
    ///    they land — the relayed command must never outrun its bytes);
    /// 2. give the normal path (chat2 rows → edge → host's room) a short
    ///    grace to ack;
    /// 3. rows still not at the edge but the peer link alive → relay-forward
    ///    the entry itself ([`zeron_rpc::methods::RELAY_COMMAND`]). The
    ///    host's processed ledger claims the client-minted id, so the doc
    ///    row arriving later dedupes to a no-op — exactly-once by
    ///    construction (the 2026-08-18 03:45 incident shape: nudges flowed,
    ///    rows didn't; there was no second road for the command).
    ///
    /// Stops the moment any path lands. No-op for locally-hosted chats.
    fn spawn_command_delivery(
        &self,
        chat_id: &str,
        entry: SessionCommandEntry,
        transfers: Vec<crate::uploads::AttachmentTransfer>,
    ) {
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return; // bare sync callers (unit tests) skip rather than panic
        };
        let host = self.clone();
        let chat = chat_id.to_string();
        self.spawn_worker_on(&runtime, async move {
            let Some(target) = host.remote_host_for(&chat) else {
                return; // local host (or no row yet claimed remotely)
            };
            if !transfers.is_empty() && !host.deliver_attachments(&chat, &transfers).await {
                return; // gave up; the drain's wait cap surfaces the failure
            }
            let mut wake = zeron_sync::wake::subscribe();
            let mut online = zeron_sync::wake::subscribe_online();
            let give_up = tokio::time::Instant::now() + RELAY_GIVE_UP;
            let grace_end = tokio::time::Instant::now() + ROWS_GRACE;
            while tokio::time::Instant::now() < grace_end {
                if host.rows_flushed(&chat) {
                    return; // rows on the edge — the normal path has it
                }
                tokio::time::sleep(ROWS_POLL).await;
            }
            let mut backoff = RELAY_BACKOFF_BASE;
            loop {
                if host.rows_flushed(&chat) {
                    return; // the normal path won while we were retrying
                }
                match host.relay_command(&target, &chat, &entry).await {
                    Ok(outcome) => {
                        tracing::info!(chat = %chat, device = %target, command = %entry.id,
                            outcome, "command delivered via peer relay");
                        return;
                    }
                    Err(err) => {
                        tracing::warn!(chat = %chat, device = %target, error = %err,
                            backoff_ms = backoff.as_millis() as u64,
                            "peer-relay delivery retrying");
                    }
                }
                if tokio::time::Instant::now() >= give_up {
                    tracing::warn!(chat = %chat, command = %entry.id,
                        "peer-relay delivery gave up; command remains queued in the doc");
                    return;
                }
                while wake.try_recv().is_ok() {}
                while online.try_recv().is_ok() {}
                tokio::select! {
                    _ = tokio::time::sleep(backoff) => {}
                    _ = wake.recv() => {}
                    _ = online.recv() => {}
                }
                backoff = (backoff * 2).min(RELAY_BACKOFF_CAP);
            }
        });
    }

    /// Step 1 of the escort: push staged bytes until they land (event-driven
    /// backoff), `true` on success. Re-resolves the host each attempt (a
    /// claim can move the chat).
    async fn deliver_attachments(
        &self,
        chat: &str,
        transfers: &[crate::uploads::AttachmentTransfer],
    ) -> bool {
        let mut wake = zeron_sync::wake::subscribe();
        let mut online = zeron_sync::wake::subscribe_online();
        let mut backoff = TRANSFER_BACKOFF_BASE;
        let deadline = tokio::time::Instant::now() + ATTACHMENT_WAIT_MAX;
        loop {
            let Some(target) = self.remote_host_for(chat) else {
                return true; // became locally hosted: bytes already here
            };
            match self.push_attachments(&target, transfers).await {
                Ok(()) => {
                    tracing::info!(chat = %chat, device = %target,
                        count = transfers.len(), "queued attachments delivered");
                    // The bytes beat the drain's next look — kick it via the
                    // durable nudge (the host's UploadCommit already kicked
                    // its local drains too).
                    self.nudge_remote_host(chat);
                    return true;
                }
                Err(TransferError::Permanent(err)) => {
                    tracing::warn!(chat = %chat, device = %target, error = %err,
                        "queued attachment transfer failed permanently");
                    return false;
                }
                Err(TransferError::Transient(err)) => {
                    tracing::warn!(chat = %chat, device = %target, error = %err,
                        backoff_ms = backoff.as_millis() as u64,
                        "queued attachment transfer retrying");
                }
            }
            if tokio::time::Instant::now() >= deadline {
                tracing::warn!(chat = %chat, "queued attachment transfer gave up (wait cap)");
                return false;
            }
            while wake.try_recv().is_ok() {}
            while online.try_recv().is_ok() {}
            tokio::select! {
                _ = tokio::time::sleep(backoff) => {}
                _ = wake.recv() => {}
                _ = online.recv() => {}
            }
            backoff = (backoff * 2).min(TRANSFER_BACKOFF_CAP);
        }
    }

    /// Every local chat2 batch acked while connected — our rows are ON the
    /// edge, and the host's own room connection will deliver them. (A room
    /// that hasn't joined keeps pre-join updates in a local buffer, so
    /// `connected` is load-bearing here, not just the empty queue.)
    fn rows_flushed(&self, chat_id: &str) -> bool {
        let handle = lock(&self.inner.handles).get(chat_id).cloned();
        handle
            .and_then(|h| lock(&h.chat2).as_ref().map(|c| c.stats()))
            .is_some_and(|s| s.connected && s.pending_pushes == 0)
    }

    /// One relay attempt: version-gate the host, then forward the entry over
    /// the peer link. Timeouts mark the link suspect (drop + redial next
    /// attempt); a host-side refusal is permanent for THIS attempt but the
    /// escort keeps retrying until the give-up cap (the refusal may be
    /// "attachments not landed yet").
    async fn relay_command(
        &self,
        target: &str,
        chat_id: &str,
        entry: &SessionCommandEntry,
    ) -> Result<&'static str, String> {
        let supported = self
            .workspace()
            .and_then(|ws| ws.read_devices().ok())
            .into_iter()
            .flatten()
            .find(|d| d.id == target)
            .and_then(|d| d.version.as_deref().and_then(zeron_proto::version_triple))
            .is_some_and(|v| v >= RELAY_MIN_VERSION);
        if !supported {
            return Err("host does not support relay delivery (version gate)".into());
        }
        let links = self
            .inner
            .links
            .get()
            .ok_or_else(|| "peer links not wired".to_string())?;
        let client = links
            .client(target)
            .await
            .map_err(|e| format!("peer link: {e}"))?;
        let params = serde_json::json!({ "chatId": chat_id, "entry": entry });
        let call = client.call(zeron_rpc::methods::RELAY_COMMAND, params);
        match tokio::time::timeout(RELAY_CALL_TIMEOUT, call).await {
            Err(_) => {
                links.invalidate(target);
                Err("relay call timed out; peer link suspect".into())
            }
            Ok(Err(zeron_rpc::RpcError::Failed(err))) => Err(format!("host refused: {err}")),
            Ok(Err(err)) => {
                links.invalidate(target);
                Err(format!("relay call failed: {err}"))
            }
            Ok(Ok(reply)) => Ok(match reply.get("outcome").and_then(|v| v.as_str()) {
                Some("executed") => "executed",
                Some("duplicate") => "duplicate",
                Some("expired") => "expired",
                Some("superseded") => "superseded",
                _ => "accepted",
            }),
        }
    }

    /// User-driven retry (the failed-send affordance): re-kick every
    /// delivery road for a chat whose queued sends haven't been adopted —
    /// fresh chat2 socket (a zombie room is the usual suspect), host nudge,
    /// a local drain pass, and a fresh delivery escort per still-pending
    /// command with its attachment transfers re-derived from the entries'
    /// `pending://` refs (idempotent: re-pushing landed bytes re-commits the
    /// same file; the processed ledger keeps execution exactly-once).
    pub fn retry_delivery(&self, chat_id: &str) -> Result<(), EngineError> {
        self.retry_delivery_within(chat_id, 0)
    }

    /// The person woke a chat's Cloud machine (a size picked, a fresh
    /// machine): what waited for it while it couldn't be woken goes now,
    /// however long that was. A message's clock only runs once its machine can
    /// take it, so one whose clock ran out while it waited — or would while
    /// the machine boots — goes again with a fresh one, as a retry would send
    /// it, and every other road is re-kicked as a retry does.
    /// (A chat this device has no row for has nothing of ours waiting: its
    /// doc isn't opened, which could mint it in the wrong room.)
    pub fn restart_waiting_clocks(&self, chat_id: &str) -> Result<(), EngineError> {
        let known = self
            .workspace()
            .and_then(|w| w.chat(chat_id).ok().flatten())
            .is_some();
        if !known {
            return Ok(());
        }
        self.retry_delivery_within(chat_id, WAKE_BOOT_MARGIN_MS)
    }

    /// [`Self::retry_delivery`], also re-issuing a pending attempt whose clock
    /// runs out within `ending_within` ms: it can't execute (or won't, by the
    /// time its host reads it), and re-sending it is what the caller asked.
    fn retry_delivery_within(&self, chat_id: &str, ending_within: i64) -> Result<(), EngineError> {
        let handle = self.open(chat_id)?;
        if let Some(chat2) = lock(&handle.chat2).as_ref() {
            chat2.redial();
        }
        // A message still in the outbox isn't there for the host to find, and a
        // woken machine bills: the send wakes it once its bytes are stored.
        let held_messages = self.held_message_ids(chat_id);
        if held_messages.is_empty() {
            self.nudge_remote_host(chat_id);
        }
        self.retry_held_sends(chat_id)?;
        let peer_transfers = self.peer_transfers_needed(chat_id);
        let commands = handle.doc.read_commands()?;
        let ends_by = now_ms() + ending_within;
        let ending = |c: &SessionCommandEntry| {
            c.status == SessionCommandStatus::Pending && c.effective_expiry() <= ends_by
        };
        let pending: Vec<SessionCommandEntry> = commands
            .iter()
            .filter(|c| {
                c.status == SessionCommandStatus::Pending
                    && !ending(c)
                    && !self.inner.store.is_processed(&c.id).unwrap_or(false)
            })
            .cloned()
            .collect();
        for entry in pending {
            let transfers = if peer_transfers {
                command_transfers(&entry)
            } else {
                Vec::new()
            };
            self.spawn_command_delivery(chat_id, entry, transfers);
        }
        // Dead attempts: a Run/Steer whose user message never landed and
        // whose command can never execute again — Rejected (execute failed,
        // or the dead-command sweep terminalized it), or consumed by the
        // ledger with no outcome and not currently executing (crash between
        // mark and resolve). Exactly-once is per command ID, so a
        // user-driven retry mints a FRESH attempt: new id, same payload and
        // message id (the executor's user-entry pre-write dedupes by message
        // id). One re-issue per message — see `attempt_to_send_again`.
        let messages = handle.doc.read_entries_shared().unwrap_or_default();
        let message_landed = |mid: &str| messages.iter().any(|m| m.id == mid);
        let mut dead_attempts: HashMap<&str, Vec<&SessionCommandEntry>> = HashMap::new();
        for c in &commands {
            let Some(mid) = (match &c.payload {
                SessionCommandPayload::Run { message_id, .. } => Some(message_id.as_str()),
                SessionCommandPayload::Steer { message_id, .. } => message_id.as_deref(),
                _ => None,
            }) else {
                continue;
            };
            if message_landed(mid) || held_messages.iter().any(|held| held == mid) {
                continue;
            }
            let dead = match c.status {
                // Rejected: execute failed or the sweep terminalized a crash
                // window. Expired: the entry outlived its TTL undelivered —
                // an explicit user retry is exactly the consent to re-send.
                SessionCommandStatus::Rejected | SessionCommandStatus::Expired => true,
                // Its clock ran out unexecuted (its host would mark it
                // Expired), or is about to: the same consent applies.
                SessionCommandStatus::Pending if ending(c) => {
                    !lock(&self.inner.executing).contains(&c.id)
                }
                SessionCommandStatus::Pending => {
                    self.inner.store.is_processed(&c.id).unwrap_or(false)
                        && !lock(&self.inner.executing).contains(&c.id)
                }
                _ => false,
            };
            if !dead {
                continue;
            }
            // A LIVE pending attempt for the same message (queued or being
            // escorted above) makes a re-issue a duplicate — skip.
            let live_attempt = commands.iter().any(|o| {
                o.id != c.id
                    && o.status == SessionCommandStatus::Pending
                    && !ending(o)
                    && !self.inner.store.is_processed(&o.id).unwrap_or(false)
                    && match (&o.payload, &c.payload) {
                        (
                            SessionCommandPayload::Run { message_id: a, .. },
                            SessionCommandPayload::Run { message_id: b, .. },
                        ) => a == b,
                        (
                            SessionCommandPayload::Steer { message_id: a, .. },
                            SessionCommandPayload::Steer { message_id: b, .. },
                        ) => a == b,
                        _ => false,
                    }
            });
            if live_attempt {
                continue;
            }
            dead_attempts.entry(mid).or_default().push(c);
        }
        for old in dead_attempts.values().filter_map(|dead| attempt_to_send_again(dead)) {
            if old.status == SessionCommandStatus::Pending {
                // Terminalize the consumed-but-dead original so the doc tells
                // the truth and the next retry pass doesn't see it again.
                let why = if ending(old) { TIME_RAN_OUT } else { CUT_SHORT };
                let why = format!("{why} — superseded by retry");
                self.resolve_command(&handle, &old.id, SessionCommandStatus::Rejected, Some(&why));
            }
            let now = now_ms();
            let reissue = SessionCommandEntry {
                id: new_id(),
                payload: old.payload.clone(),
                issued_by: self.inner.config.device_id.clone(),
                issued_at: now,
                based_on: messages.last().map(|m| CommandBasedOn {
                    turn_id: Some(m.id.clone()),
                    frontier: None,
                }),
                expires_at: Some(now + self.command_ttl(chat_id)),
                status: SessionCommandStatus::Pending,
                resolution: None,
                by_agent: old.by_agent,
            };
            tracing::info!(chat = %chat_id, old = %old.id, new = %reissue.id,
                "retry re-issues a dead send attempt");
            let transfers = command_transfers(&reissue);
            if self.hold_reissue(chat_id, &reissue, &transfers)? {
                continue;
            }
            handle.doc.queue_command(&reissue)?;
            self.spawn_command_delivery(chat_id, reissue, transfers);
        }
        // Locally-hosted (or already-synced) commands: a drain pass is the
        // whole retry.
        if tokio::runtime::Handle::try_current().is_ok() {
            let host = self.clone();
            let handle = handle.clone();
            self.spawn_worker(async move { host.drain_commands(&handle).await });
        }
        Ok(())
    }

    /// Host side of [`zeron_rpc::methods::RELAY_COMMAND`]: evaluate the
    /// forwarded entry against OUR doc (dedupe/TTL/supersede rules apply
    /// unchanged), claim its client-minted id in the processed ledger, then
    /// execute. The claim is what makes the doc row arriving later — over
    /// chat2 sync — a no-op in the drain: exactly-once across both roads.
    pub async fn ingest_relayed_command(
        &self,
        chat_id: &str,
        entry: SessionCommandEntry,
    ) -> Result<&'static str, EngineError> {
        let handle = self.open(chat_id)?;
        // The sender sequences attachment transfers BEFORE the relay; refuse
        // (retryably) rather than run without the images.
        let missing = self.missing_attachments(&entry);
        if !missing.is_empty() {
            self.fetch_from_store(chat_id, &missing);
            return Err(EngineError::Other("attachments not landed yet".into()));
        }
        let sessions = self
            .sessions()
            .ok_or_else(|| EngineError::Other("executor unavailable".into()))?;
        let _prompt_guard = if matches!(
            entry.payload,
            SessionCommandPayload::Run { .. } | SessionCommandPayload::Steer { .. }
        ) {
            Some(handle.command_drain_lock.lock().await)
        } else {
            None
        };
        #[cfg(test)]
        self.at_seam(CancelSeam::Relayed);
        let commands = handle.doc.read_commands()?;
        let is_processed = |id: &str| self.inner.store.is_processed(id).unwrap_or(false);
        let relayed = handle.relayed_ahead_of_rows(&commands);
        let disposition =
            evaluate_against_doc(&handle.doc, &entry, &handle.as_shown(&commands), &relayed, &is_processed);
        if matches!(disposition, CommandDisposition::Skip) {
            return Ok("duplicate");
        }
        let row_here = commands.iter().any(|c| c.id == entry.id);
        // In-flight claim first (the drain's dead-command sweep must see this
        // id as alive, not crashed, while the execute below runs).
        if !lock(&self.inner.executing).insert(entry.id.clone()) {
            return Ok("duplicate");
        }
        // Claim BEFORE executing (the drain's own mark-before-execute rule).
        let marked = self.inner.store.mark_processed(&entry.id);
        let result = match marked {
            Err(err) => Err(err.into()),
            Ok(false) => Ok("duplicate"),
            Ok(true) => match disposition {
                CommandDisposition::Skip => Ok("duplicate"),
                CommandDisposition::Expired => Ok("expired"),
                CommandDisposition::Superseded => Ok("superseded"),
                CommandDisposition::Execute => {
                    if _prompt_guard.is_some() {
                        // Noted before it runs: a Stop relayed meanwhile
                        // must see it, its entry may land any moment.
                        if !row_here {
                            handle.note_relayed_prompt(&entry);
                        }
                        self.await_earlier_controls(&handle, &entry.id).await;
                    }
                    match self.execute(&sessions, &handle, &entry).await {
                        Ok(_) => {
                            #[cfg(test)]
                            self.at_seam(CancelSeam::Executed);
                            Ok("executed")
                        }
                        Err(err) => Err(err),
                    }
                }
            },
        };
        lock(&self.inner.executing).remove(&entry.id);
        // Over, though its row may not say so for a while yet.
        self.spend_cancel_mark(&sessions, &handle, &entry.id);
        result
    }

    /// One transfer attempt: chunked `UploadChunk` + `UploadCommit` straight
    /// over the peer link (same wire the UI's legacy path used, so old and
    /// new engines interoperate). Timeouts mark the link suspect —
    /// `invalidate` drops the cached socket so the retry dials fresh instead
    /// of feeding a zombie pipe forever (2026-08-19 incident).
    async fn push_attachments(
        &self,
        target: &str,
        transfers: &[crate::uploads::AttachmentTransfer],
    ) -> Result<(), TransferError> {
        use TransferError::{Permanent, Transient};
        let Some(links) = self.inner.links.get() else {
            return Err(Permanent("peer links not wired".into()));
        };
        let Some(uploads) = self.inner.uploads.get() else {
            return Err(Permanent("uploads not wired".into()));
        };
        let client = links
            .client(target)
            .await
            .map_err(|e| Transient(format!("peer link: {e}")))?;
        for transfer in transfers {
            // Bytes come from the uploads jail only — a transfer names an
            // upload identity, never an arbitrary path.
            let source = uploads.pending_target(&transfer.upload_id, &transfer.file_name);
            let bytes = tokio::fs::read(&source)
                .await
                .map_err(|e| Permanent(format!("staged attachment missing: {e}")))?;
            // Progress entry for the sender's thumbnail ring, updated per
            // landed chunk. The guard retires it on EVERY exit — commit,
            // timeout, refusal — so a dead attempt falls back to the
            // indeterminate spinner and the retry re-publishes from 0.
            let total = bytes.len() as u64;
            self.transfer_progress_set(&transfer.upload_id, &transfer.file_name, 0, total);
            let _progress = TransferProgressGuard {
                host: self,
                upload_id: &transfer.upload_id,
            };
            let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
            let mut start = 0usize;
            let mut seq = 0u64;
            loop {
                let end = (start + TRANSFER_CHUNK_B64).min(b64.len());
                let params = serde_json::json!({
                    "uploadId": transfer.upload_id, "seq": seq, "data": &b64[start..end],
                });
                let call = client.call(zeron_rpc::methods::UPLOAD_CHUNK, params);
                match tokio::time::timeout(TRANSFER_CHUNK_TIMEOUT, call).await {
                    Err(_) => {
                        links.invalidate(target);
                        return Err(Transient("chunk push timed out; peer link suspect".into()));
                    }
                    Ok(Err(zeron_rpc::RpcError::Failed(err))) => {
                        return Err(Permanent(format!("host refused chunk: {err}")));
                    }
                    Ok(Err(err)) => {
                        links.invalidate(target);
                        return Err(Transient(format!("chunk push failed: {err}")));
                    }
                    Ok(Ok(_)) => {}
                }
                start = end;
                seq += 1;
                // b64 → raw: 4 chars carry 3 bytes; min-clamp absorbs the
                // final chunk's padding overshoot.
                let done = ((start as u64) * 3 / 4).min(total);
                self.transfer_progress_set(&transfer.upload_id, &transfer.file_name, done, total);
                if start >= b64.len() {
                    break;
                }
            }
            let params = serde_json::json!({
                "uploadId": transfer.upload_id, "fileName": transfer.file_name,
            });
            let call = client.call(zeron_rpc::methods::UPLOAD_COMMIT, params);
            match tokio::time::timeout(TRANSFER_COMMIT_TIMEOUT, call).await {
                Err(_) => {
                    links.invalidate(target);
                    return Err(Transient("commit timed out; peer link suspect".into()));
                }
                Ok(Err(zeron_rpc::RpcError::Failed(err))) => {
                    return Err(Permanent(format!("host refused commit: {err}")));
                }
                Ok(Err(err)) => {
                    links.invalidate(target);
                    return Err(Transient(format!("commit failed: {err}")));
                }
                Ok(Ok(_)) => {}
            }
        }
        Ok(())
    }

    /// Upload a tool result's full output/diff to the R2 sidecar
    /// (`PUT {edge}/blob/{chatId}/{partId}[.diff]`, docs/chat2-sync.md A2).
    /// Fire-and-forget: the doc already carries the summary, so a lost upload
    /// degrades to "full output unavailable" — it must never block or fail
    /// the run. Offline/edge-less engines skip silently.
    pub fn upload_tool_sidecar(&self, chat_id: &str, payload: zeron_doc::SidecarPayload) {
        let Some(edge) = self.inner.config.edge.clone() else {
            return;
        };
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return; // bare sync callers (unit tests) skip rather than panic
        };
        let http = self.inner.http.clone();
        let base = format!(
            "{}/blob/{}/{}",
            edge.url.trim_end_matches('/'),
            chat_id,
            encode_part_segment(&payload.part_id)
        );
        self.spawn_worker_on(&runtime, async move {
            let Ok(bearer) = edge.bearer().await else {
                return; // token unavailable; serve the local summary
            };
            let mut puts: Vec<(String, &'static str, Vec<u8>)> = Vec::new();
            if let Some(output) = &payload.output {
                puts.push((
                    base.clone(),
                    "text/plain; charset=utf-8",
                    output.clone().into_bytes(),
                ));
            }
            if let Some(diff) = &payload.diff
                && let Ok(json) = serde_json::to_vec(diff)
            {
                puts.push((format!("{base}.diff"), "application/json", json));
            }
            for (url, content_type, body) in puts {
                let sent = http
                    .put(&url)
                    .bearer_auth(&bearer)
                    .header("content-type", content_type)
                    .body(body)
                    .send()
                    .await;
                match sent {
                    Ok(res) if res.status().is_success() => {}
                    Ok(res) => tracing::warn!(url, status = res.status().as_u16(),
                        "tool sidecar upload rejected"),
                    Err(err) => {
                        let err = describe_http_error(err);
                        tracing::warn!(url, error = %err, "tool sidecar upload failed (best-effort)")
                    }
                }
            }
        });
    }

    /// Fetch a sidecar blob by its doc-resident ref (`{chatId}/{partId}` or
    /// `…​.diff`) — the UI's lazy "Show full output" path, served over RPC
    /// because the UI crate has no HTTP client or edge bearer.
    pub async fn fetch_tool_blob(&self, blob_ref: &str) -> Result<String, EngineError> {
        // Same shape `apply_sidecar_refs` writes; anything else is a forged ref.
        let valid = blob_ref.split_once('/').is_some_and(|(chat, part)| {
            !chat.is_empty()
                && chat.len() <= 128
                && chat
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
                && !part.is_empty()
                && part.len() <= 200
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._:#~-".contains(&b))
        });
        if !valid {
            return Err(EngineError::Other(format!("bad blob ref: {blob_ref}")));
        }
        let Some(edge) = self.inner.config.edge.clone() else {
            return Err(EngineError::Other("offline: no edge configured".into()));
        };
        let bearer = edge.bearer().await?;
        // `valid` above guarantees the split; re-split to encode the part
        // segment for transport (PART_RE allows `#`, which a raw URL would
        // truncate as a fragment — the 2026-08-10 silent-collision bug).
        let (chat, part) = blob_ref.split_once('/').expect("validated above");
        let url = format!(
            "{}/blob/{}/{}",
            edge.url.trim_end_matches('/'),
            chat,
            encode_part_segment(part)
        );
        let res = self
            .inner
            .http
            .get(&url)
            .bearer_auth(&bearer)
            .send()
            .await
            .map_err(|e| {
                EngineError::Other(format!("sidecar fetch failed: {}", describe_http_error(e)))
            })?;
        if !res.status().is_success() {
            return Err(EngineError::Other(format!(
                "sidecar fetch: HTTP {}",
                res.status().as_u16()
            )));
        }
        res.text().await.map_err(|e| {
            EngineError::Other(format!(
                "sidecar body read failed: {}",
                describe_http_error(e)
            ))
        })
    }

    /// §2.2 writer discipline: we host a chat iff its workspace row's `deviceId` is
    /// ours; a chat with no row is claimable (claim-on-first-command). Without a
    /// wired workspace host (bare-DocHost tests) every open chat is ours — M2's
    /// behavior, now the degenerate case.
    fn is_host(&self, chat_id: &str) -> bool {
        self.workspace().is_none_or(|ws| ws.is_host(chat_id))
    }

    /// Chat-config harness when the workspace row carries one, else the default.
    pub(crate) fn harness_for(&self, chat_id: &str) -> HarnessId {
        self.workspace()
            .and_then(|ws| ws.chat_config(chat_id))
            .map(|config| config.harness)
            .unwrap_or(self.inner.config.default_harness)
    }

    /// The harness a request dispatches on: the request's own pick when it
    /// carries one (rides the command plane, immune to registry-row races),
    /// else [`Self::harness_for`].
    pub(crate) fn harness_for_request(
        &self,
        chat_id: &str,
        request: &zeron_proto::RunRequest,
    ) -> HarnessId {
        request.harness.unwrap_or_else(|| self.harness_for(chat_id))
    }

    /// Drain pending commands (host-only): evaluate → mark processed BEFORE execute →
    /// execute → write the outcome as the sole outcome writer.
    pub async fn drain_commands(&self, handle: &Arc<ChatDocHandle>) {
        self.drain_command_kind(handle, false).await;
    }

    async fn drain_command_kind(&self, handle: &Arc<ChatDocHandle>, controls_only: bool) {
        // A quiesced engine still serves controls (interrupt, answers): only
        // new work waits for the machine to wake.
        let _dispatch = if controls_only {
            None
        } else {
            match self.dispatch_guard() {
                Some(guard) => Some(guard),
                None => return, // quiesced for a Cloud sleep; lifting it re-drains
            }
        };
        let Some(sessions) = self.sessions() else {
            return; // executor not wired yet (or retired); the set_sessions kick re-drains
        };
        if !self.is_host(&handle.chat_id) {
            return;
        }
        // Do not let another drain overtake a prompt waiting for mailbox
        // capacity (or preflight). Controls bypass this lock so a stalled
        // provider can still be interrupted or have its question answered.
        let mut prompt_guard = if controls_only {
            None
        } else {
            handle.command_drain_lock.try_lock().ok()
        };
        // Entries this pass decided to leave alone (processed dedupe hits).
        let mut skipped: HashSet<String> = HashSet::new();
        loop {
            let commands = match handle.doc.read_commands() {
                Ok(commands) => commands,
                Err(err) => {
                    tracing::warn!(chat = %handle.chat_id, error = %err, "command read failed");
                    return;
                }
            };
            let is_processed = |id: &str| self.inner.store.is_processed(id).unwrap_or(false);
            // Dead-command sweep: Pending in the doc, consumed by the ledger,
            // and NOT mid-execution in this process — the crash window
            // between mark-processed and the outcome write. Left alone it is
            // a send no drain or retry can ever reach ("Sending…" forever,
            // 2026-08-19); terminalize it so the truth lands in the doc and
            // a user retry can mint a fresh attempt. `commands` may predate a
            // racing drain that has since resolved the command and released
            // its claim (resolve comes first), so once no claim is seen the
            // status is read again rather than overwriting that outcome.
            let still_pending = |id: &str| {
                handle.doc.read_commands().is_ok_and(|now| {
                    now.iter()
                        .any(|c| c.id == id && c.status == SessionCommandStatus::Pending)
                })
            };
            for c in &commands {
                if c.status == SessionCommandStatus::Pending
                    && !skipped.contains(&c.id)
                    && is_processed(&c.id)
                    && !lock(&self.inner.executing).contains(&c.id)
                    && still_pending(&c.id)
                {
                    tracing::warn!(chat = %handle.chat_id, command = %c.id,
                        "command consumed but never resolved (crash mid-execute?); rejecting");
                    self.resolve_command(
                        handle,
                        &c.id,
                        SessionCommandStatus::Rejected,
                        Some(&format!("{CUT_SHORT} — retry to send again")),
                    );
                    skipped.insert(c.id.clone());
                }
            }
            let Some(entry) = commands
                .iter()
                .find(|c| {
                    c.status == SessionCommandStatus::Pending
                        && !skipped.contains(&c.id)
                        && !is_processed(&c.id)
                        && (prompt_guard.is_some()
                            || !matches!(
                                c.payload,
                                SessionCommandPayload::Run { .. }
                                    | SessionCommandPayload::Steer { .. }
                            ))
                })
                .cloned()
            else {
                if prompt_guard.is_none() && !controls_only {
                    // Wait after handling controls, then re-read: simply
                    // returning here could miss a newly appended prompt.
                    prompt_guard = Some(handle.command_drain_lock.lock().await);
                    continue;
                }
                return;
            };
            let relayed = handle.relayed_ahead_of_rows(&commands);
            let disposition =
                evaluate_against_doc(&handle.doc, &entry, &handle.as_shown(&commands), &relayed, &is_processed);
            // Queued-attachment gate (BEFORE the processed mark — a deferred
            // command must stay eligible): a Run/Steer naming `pending://`
            // refs whose bytes haven't landed on this device yet waits for
            // the transfer instead of running without its images. The wait is
            // bounded unless they're safely stored; past it the command fails
            // loudly.
            if matches!(disposition, CommandDisposition::Execute) {
                let missing = self.missing_attachments(&entry);
                if !missing.is_empty() {
                    self.fetch_from_store(&handle.chat_id, &missing);
                    if now_ms().saturating_sub(entry.issued_at) < ATTACHMENT_WAIT_MAX_MS
                        || self.bytes_on_their_way(&missing)
                    {
                        tracing::info!(chat = %handle.chat_id, command = %entry.id,
                            missing = missing.len(), "command deferred: attachment bytes in transit");
                        self.arm_attachment_wait(handle);
                        return; // preserve order; UploadCommit / the wait timer re-kick
                    }
                    // In-flight claim, as for an execute: between the mark and
                    // the outcome, a racing drain's dead-command sweep would
                    // otherwise take this for a crash and write its own reason.
                    if !lock(&self.inner.executing).insert(entry.id.clone()) {
                        skipped.insert(entry.id.clone());
                        continue;
                    }
                    if let Err(err) = self.inner.store.mark_processed(&entry.id) {
                        tracing::error!(chat = %handle.chat_id, error = %err,
                            "processed-ledger write failed; halting drain");
                        lock(&self.inner.executing).remove(&entry.id);
                        return;
                    }
                    tracing::warn!(chat = %handle.chat_id, command = %entry.id,
                        "command rejected: attachments never arrived");
                    self.forget_store_looks(&missing);
                    self.resolve_command(
                        handle,
                        &entry.id,
                        SessionCommandStatus::Rejected,
                        Some(FILES_LOST),
                    );
                    lock(&self.inner.executing).remove(&entry.id);
                    continue;
                }
            }
            // In-flight claim: guards the dead-command sweep (an id in
            // `executing` is alive, not crashed) and serializes racing
            // drains on the same entry.
            if !lock(&self.inner.executing).insert(entry.id.clone()) {
                skipped.insert(entry.id.clone());
                continue;
            }
            // Mark BEFORE executing: a crash mid-execution must never double-run a
            // command whose side effect may already have happened.
            if let Err(err) = self.inner.store.mark_processed(&entry.id) {
                tracing::error!(chat = %handle.chat_id, error = %err, "processed-ledger write failed; halting drain");
                lock(&self.inner.executing).remove(&entry.id);
                return;
            }
            match disposition {
                CommandDisposition::Skip => {
                    skipped.insert(entry.id.clone());
                }
                CommandDisposition::Expired => {
                    self.resolve_command(handle, &entry.id, SessionCommandStatus::Expired, None);
                }
                CommandDisposition::Superseded => {
                    self.resolve_command(handle, &entry.id, SessionCommandStatus::Superseded, None);
                }
                CommandDisposition::Execute => {
                    let prompts = matches!(
                        entry.payload,
                        SessionCommandPayload::Run { .. } | SessionCommandPayload::Steer { .. }
                    );
                    if prompts {
                        crate::wake_trace::mark_command(entry.issued_at);
                        self.await_earlier_controls(handle, &entry.id).await;
                    }
                    let (status, resolution) = match self.execute(&sessions, handle, &entry).await {
                        Ok(outcome) => outcome,
                        Err(err) => (SessionCommandStatus::Rejected, Some(err.to_string())),
                    };
                    #[cfg(test)]
                    self.at_seam(CancelSeam::Executed);
                    self.resolve_command(handle, &entry.id, status, resolution.as_deref());
                }
            }
            lock(&self.inner.executing).remove(&entry.id);
        }
    }

    /// The command's `pending://` attachment refs whose bytes are NOT on this
    /// device's disk yet. Empty when the command names none, when everything
    /// has landed, or when no uploads store is wired (tests) — absence of the
    /// subsystem must never wedge a queue.
    fn missing_attachments(&self, entry: &SessionCommandEntry) -> Vec<String> {
        let refs: Vec<String> = match &entry.payload {
            SessionCommandPayload::Run { request, .. } => request
                .attachments
                .iter()
                .filter(|p| crate::uploads::is_pending_ref(p))
                .cloned()
                .collect(),
            SessionCommandPayload::Steer { prompt, attachments, .. } => {
                steer_pending_refs(prompt, attachments)
            }
            _ => Vec::new(),
        };
        if refs.is_empty() {
            return refs;
        }
        let Some(uploads) = self.inner.uploads.get() else {
            return Vec::new();
        };
        refs.into_iter()
            .filter(|r| uploads.resolve_pending(r).is_none())
            .collect()
    }

    /// Arm (once per chat) the deferred-command re-check loop: while a
    /// pending unprocessed command still waits on attachment bytes, re-drain
    /// on a cadence so the bounded wait actually expires even if every
    /// event-driven kick was missed.
    fn arm_attachment_wait(&self, handle: &Arc<ChatDocHandle>) {
        let chat = handle.chat_id.clone();
        if !lock(&self.inner.drain_waiting).insert(chat.clone()) {
            return;
        }
        let weak = Arc::downgrade(handle);
        let host = self.clone();
        self.spawn_worker(async move {
            loop {
                tokio::time::sleep(ATTACHMENT_WAIT_RECHECK).await;
                let Some(handle) = weak.upgrade() else { break };
                if !host.awaiting_attachments(&handle) {
                    break;
                }
                host.drain_commands(&handle).await;
                host.drain_queue(&handle).await;
                let Some(handle) = weak.upgrade() else { break };
                if !host.awaiting_attachments(&handle) {
                    break;
                }
            }
            lock(&host.inner.drain_waiting).remove(&chat);
        });
    }

    /// True while some pending, unprocessed command still waits on bytes.
    fn awaiting_attachments(&self, handle: &Arc<ChatDocHandle>) -> bool {
        let commands = handle.doc.read_commands().unwrap_or_default();
        let command_waiting = commands.iter().any(|c| {
            c.status == SessionCommandStatus::Pending
                && !self.inner.store.is_processed(&c.id).unwrap_or(false)
                && !self.missing_attachments(c).is_empty()
        });
        command_waiting
            || handle
                .doc
                .read_queue()
                .ok()
                .and_then(|q| q.into_iter().next())
                .is_some_and(|head| !self.missing_row_attachments(&head).is_empty())
    }

    /// Rewrite a request's landed `pending://` refs to this device's absolute
    /// paths — in the attachments list AND the prompt text — so the harness
    /// (and the persisted user entry) see ordinary local files, exactly like
    /// the legacy pre-upload flow produced.
    fn resolve_request_attachments(&self, request: &mut zeron_proto::RunRequest) {
        self.resolve_attachment_refs(&mut request.prompt, &mut request.attachments);
        if let Some(prefix) = &mut request.prompt_prefix {
            *prefix = self.resolve_prompt_attachments(prefix);
        }
    }

    /// Rewrite landed `pending://` refs in `attachments` (and wherever the
    /// prompt names them) to this device's absolute paths.
    fn resolve_attachment_refs(&self, prompt: &mut String, attachments: &mut [String]) {
        let Some(uploads) = self.inner.uploads.get() else {
            return;
        };
        for path in attachments.iter_mut() {
            if let Some(abs) = uploads.localize(path) {
                *prompt = crate::uploads::rewrite_pending_ref(prompt, path, &abs);
                *path = abs;
            }
        }
        // Paths only the prompt names (older clients sent no list).
        for path in crate::uploads::attachment_lines_in(&prompt.clone()) {
            if let Some(abs) = uploads.localize(&path) {
                *prompt = crate::uploads::rewrite_pending_ref(prompt, &path, &abs);
            }
        }
    }

    /// A queue row's `pending://` refs whose bytes are not on this device
    /// yet ([`Self::missing_attachments`] for rows). Covers refs in the
    /// row's text too: older clients inlined the attachment trailer.
    fn missing_row_attachments(&self, item: &QueuedMessage) -> Vec<String> {
        let Some(uploads) = self.inner.uploads.get() else {
            return Vec::new();
        };
        let mut refs: Vec<String> = item
            .attachments
            .iter()
            .filter(|p| crate::uploads::is_pending_ref(p))
            .cloned()
            .collect();
        for r in crate::uploads::pending_refs_in(&item.text) {
            if !refs.contains(&r) {
                refs.push(r);
            }
        }
        refs.into_iter()
            .filter(|r| uploads.resolve_pending(r).is_none())
            .collect()
    }

    /// [`Self::resolve_request_attachments`] for a bare prompt (Steer).
    fn resolve_prompt_attachments(&self, prompt: &str) -> String {
        let Some(uploads) = self.inner.uploads.get() else {
            return prompt.to_string();
        };
        let mut out = prompt.to_string();
        let mut refs = crate::uploads::pending_refs_in(prompt);
        for path in crate::uploads::attachment_lines_in(prompt) {
            if !refs.contains(&path) {
                refs.push(path);
            }
        }
        for r in refs {
            if let Some(abs) = uploads.localize(&r) {
                out = crate::uploads::rewrite_pending_ref(&out, &r, &abs);
            }
        }
        out
    }

    /// Host-only outcome write (ledger rule 2). A Stop's mark on the command
    /// goes once the outcome is written, never before: a Stop that finds it
    /// still pending until then marks it, and none does after.
    fn resolve_command(
        &self,
        handle: &Arc<ChatDocHandle>,
        command_id: &str,
        status: SessionCommandStatus,
        resolution: Option<&str>,
    ) {
        if let Err(err) = handle
            .doc
            .set_command_status(command_id, status, resolution)
        {
            tracing::warn!(
                chat = %handle.chat_id,
                command = %command_id,
                error = %err,
                "command outcome write failed"
            );
        }
        if let Some(sessions) = self.sessions() {
            self.spend_cancel_mark(&sessions, handle, command_id);
        }
    }

    /// `command_id` is over: the mark a Stop left on it
    /// ([`SessionsEngine::cancel_sent_command`]) is spent. The Stop may have
    /// come after its dispatch had looked for one, or it never got to a
    /// dispatch; left there, the mark would silently drop the message when it
    /// is sent again under the same id.
    ///
    /// Kept where something of the message is still to be dispatched, which
    /// takes the mark itself: a revival of it, or its own row in the queue
    /// ([`Self::may_have_left`]). Another message's row under the same id is no
    /// reason to: nobody stopped it, and the mark would drop it. A send
    /// held for the turn's end ([`Self::hold_until_turn_end`]) goes from
    /// there, and where the Stop clears no held ones
    /// ([`Self::cancel_held_sends`]) has nothing but its mark to stop it. A
    /// row taken out unsent takes its mark with it. One being delivered now is
    /// in the queue no longer ([`UnderWay`]), its dispatch perhaps yet to
    /// look: its mark goes once that delivery is over, however the command
    /// ended. Another's delivery is not waited for: the mark could drop what
    /// goes out next. Not kept for one a dying run left behind, to be sent
    /// again: that a Stop came since is told by the Stops counted
    /// ([`SessionsEngine::count_user_stop`]).
    fn spend_cancel_mark(
        &self,
        sessions: &SessionsEngine,
        handle: &Arc<ChatDocHandle>,
        command_id: &str,
    ) {
        let chat_id = &handle.chat_id;
        let (message_id, queued, leaving) = {
            // One look: its row goes by no new id meanwhile, mark and all, nor
            // from the queue to its delivery.
            let under_way = lock(&handle.under_way);
            let Some(message_id) = sessions.cancelled_with_command(chat_id, command_id) else {
                return;
            };
            let queued =
                handle.doc.read_queue().map_or(true, |rows| self.left_one_of(handle, &rows, &message_id, command_id));
            let leaving = self.left_one_of(handle, &under_way.row, &message_id, command_id);
            (message_id, queued, leaving)
        };
        if queued || sessions.reviving_message(chat_id, &message_id) {
            return;
        }
        if leaving {
            // (With no runtime to wait on, what goes out next under that id
            // finds the mark spent: [`Self::take_row`], [`Self::claim_id`].)
            let Some(runtime) = handle.runtime.clone() else {
                return;
            };
            let (host, sessions, handle, command_id) =
                (self.clone(), sessions.clone(), handle.clone(), command_id.to_owned());
            self.spawn_worker_on(&runtime, async move {
                drop(handle.drain_lock.lock().await);
                host.spend_cancel_mark(&sessions, &handle, &command_id);
            });
            return;
        }
        sessions.forget_cancelled_command(chat_id, command_id);
    }

    /// A Stop cancels these `(command, message)` prompts, which it found
    /// still pending. One that is over by now, with nothing of its message
    /// still to go out, gets no mark: another's under its id, whose sender isn't
    /// known ([`SentBy`]), could take it before it was spent. One resolved between that look and its mark has
    /// nobody left to spend the mark, so each is looked at again once marked:
    /// it is either still on its way, and spends the mark as it is resolved, or
    /// its mark goes here.
    fn cancel_pending_prompts(
        &self,
        sessions: &SessionsEngine,
        handle: &Arc<ChatDocHandle>,
        prompts: &[(String, String)],
    ) {
        #[cfg(test)]
        self.at_seam(CancelSeam::FoundPending);
        {
            let mut under_way = lock(&handle.under_way);
            let commands = handle.doc.read_commands().unwrap_or_default();
            let queue = handle.doc.read_queue();
            let renamed = lock(&handle.renamed_sends);
            for (command_id, message_id) in prompts {
                let goes_by = renamed.iter().find(|(id, _)| id == command_id).map_or(message_id, |(_, to)| to);
                let to_go = || {
                    queue.as_ref().map_or(true, |rows| {
                        self.left_one_of(handle, rows.iter().chain(&under_way.row), goes_by, command_id)
                    }) || sessions.reviving_message(&handle.chat_id, goes_by)
                };
                if self.command_over(&commands, command_id) && !to_go() {
                    continue;
                }
                // Being executed, it is told apart from its mark, which may be
                // taken before it has looked ([`UnderWay::send_stopped`]).
                if let Some(send) = under_way.send.as_mut().filter(|send| send.command == *command_id) {
                    send.stopped = true;
                }
                // Another message that has that id, its sender not known
                // ([`SentBy`]), would be dropped for this one. This one has yet to claim the id: its mark is back
                // on it then ([`Self::claim_id`]).
                let another = commands
                    .iter()
                    .find(|sent| sent.id == *command_id)
                    .is_some_and(|sent| self.another_under(handle, &under_way, goes_by, sent));
                let apart = another.then(new_id);
                sessions.cancel_sent_command(&handle.chat_id, command_id, apart.as_ref().unwrap_or(goes_by));
            }
        }
        #[cfg(test)]
        self.at_seam(CancelSeam::Marked);
        let Ok(commands) = handle.doc.read_commands() else {
            return;
        };
        for (command_id, _) in prompts {
            if self.command_over(&commands, command_id) {
                self.spend_cancel_mark(sessions, handle, command_id);
            }
        }
    }

    /// A Stop of the chat's owner came while the prompt queued as
    /// `command_id`, which sends `message_id`, was still pending: if it still
    /// is, it is dropped when the engine gets to it, so the stopped work never
    /// begins after the Stop. True when its row had no outcome yet, which is
    /// no promise that it was dropped: it may have been past its dispatch by
    /// then, or, run by relay ahead of its row, over already (nothing of the
    /// cancel is left on it then). What it began is the Stop's to end, so
    /// stop the chat's turn after this whatever it says.
    ///
    /// It marks, and no more: it freezes no queue and takes no row out. A row
    /// the command left in the queue is dropped as the queue next comes to it,
    /// or someone sends it now ([`Self::dispatch_queued`]), or at the next Stop
    /// sent as a command ([`Self::cancelled_rows`]). The mark is in memory: an
    /// engine that goes down before any of those has forgotten it, and the row
    /// is then like any other that waits. Whoever stops the chat this way and
    /// must rule that out takes the row out itself
    /// ([`Self::remove_queued_message`]).
    pub fn cancel_pending_prompt(
        &self,
        chat_id: &str,
        command_id: &str,
        message_id: &str,
    ) -> Result<bool, EngineError> {
        let handle = self.open_local(chat_id)?;
        let over = handle
            .doc
            .read_commands()?
            .iter()
            .any(|c| c.id == command_id && c.status != SessionCommandStatus::Pending);
        if over {
            return Ok(false);
        }
        if let Some(sessions) = self.sessions() {
            let prompt = (command_id.to_owned(), message_id.to_owned());
            self.cancel_pending_prompts(&sessions, &handle, &[prompt]);
        }
        Ok(true)
    }

    /// Runs the test's hook for `seam`, if it set one.
    #[cfg(test)]
    fn at_seam(&self, seam: CancelSeam) {
        let hook = lock(&self.inner.cancel_seam).clone();
        if let Some(hook) = hook {
            hook(seam);
        }
    }

    /// `entry` is a prompt sent before the Stop that has already acted on
    /// this chat: the Stop cancelled it. Returns its message id.
    fn cancelled_by_stop(
        &self,
        handle: &Arc<ChatDocHandle>,
        entry: &SessionCommandEntry,
    ) -> Option<String> {
        let message_id = match &entry.payload {
            SessionCommandPayload::Run { message_id, .. } => message_id.clone(),
            SessionCommandPayload::Steer { message_id, .. } => {
                message_id.clone().unwrap_or_else(|| entry.id.clone())
            }
            _ => return None,
        };
        let stop = lock(&handle.stopped_by).clone()?;
        let commands = handle.doc.read_commands().ok()?;
        let at = commands.iter().position(|c| c.id == entry.id)?;
        let stop_at = commands.iter().position(|c| c.id == stop)?;
        (at < stop_at).then_some(message_id)
    }

    async fn execute(
        &self,
        sessions: &SessionsEngine,
        handle: &Arc<ChatDocHandle>,
        entry: &SessionCommandEntry,
    ) -> Result<(SessionCommandStatus, Option<String>), EngineError> {
        let chat_id = &handle.chat_id;
        let by_agent = command_said(entry).map_or(entry.by_agent, |said| said.by_agent);
        #[cfg(test)]
        self.at_seam(CancelSeam::Claiming);
        // An agent picks its message's id, and one the chat already has another
        // under is never written ([`ChatDocHandle::write_user_message`]): it
        // would be acted on and shown to nobody. The engine it asked may
        // not have had this transcript to look in. Anyone else's send may say
        // its message anew (the pill node's does, its rules said again).
        // Before a Stop's cancel, which would say it was this chat's.
        let Some((_claimed, entry)) = self.claim_id(handle, entry)? else {
            // Never dispatched: a Stop's mark on it is not for whatever else
            // has that id, in the queue say.
            sessions.forget_cancelled_command(chat_id, &entry.id);
            tracing::info!(chat = %chat_id, command = %entry.id, "an agent's message under an id the chat has another under: refused");
            return Ok((SessionCommandStatus::Rejected, Some(ID_TAKEN.into())));
        };
        #[cfg(test)]
        if matches!(entry, std::borrow::Cow::Owned(_)) {
            self.at_seam(CancelSeam::Renamed);
        }
        let entry = entry.as_ref();
        if let Some(message_id) = self.cancelled_by_stop(handle, entry) {
            // A steer only for the turn in flight was never the transcript's
            // until a turn took it: refused, so its sender sees it never ran
            // (`watch_steer`'s `Refused`, not `Taken`), and nothing written.
            if let SessionCommandPayload::Steer {
                only_if_running: true,
                ..
            } = &entry.payload
            {
                // Refused, never dispatched: the mark the Stop may have
                // left on it goes, and is not kept for a queue row of the
                // same message ([`Self::spend_cancel_mark`]).
                sessions.forget_cancelled_command(chat_id, &entry.id);
                tracing::info!(chat = %chat_id, "steer only for the running turn sent before a Stop that has acted: refused");
                return Ok((
                    SessionCommandStatus::Rejected,
                    Some(CANCELLED_BY_STOP.into()),
                ));
            }
            // Still the user's message: it stays in the transcript, unrun.
            let prompt = entry.payload.message_text().unwrap_or_default();
            if let Err(err) =
                handle.write_user_message(&message_id, &prompt, entry.issued_at.min(now_ms()))
            {
                tracing::warn!(chat = %chat_id, error = %err, "cancelled message write failed");
            }
            tracing::info!(chat = %chat_id, "prompt sent before a Stop that has acted: cancelled");
            return Ok((
                SessionCommandStatus::Applied,
                Some(CANCELLED_BY_STOP.into()),
            ));
        }
        #[cfg(test)]
        if by_agent {
            self.at_seam(CancelSeam::Allowed);
        }
        match &entry.payload {
            SessionCommandPayload::Run {
                request,
                message_id,
            } => {
                let mut request = request.clone();
                // Queued-attachment refs (`pending://`) resolve to this
                // host's absolute paths before anything persists or
                // dispatches — the drain already gated on the bytes being
                // present, so every ref resolves here.
                self.resolve_request_attachments(&mut request);
                // Worktree directive (WorktreeSpec): materialize on THIS host at
                // drain time — the durable command plane replaces the sender's
                // old blocking CreateWorktree relay RPC, whose lost reply wedged
                // the composer on "Sending…" while the run proceeded anyway.
                // `take()` resolves the request before dispatch, so the journal
                // and steer→new-turn fallbacks reuse the created path instead of
                // minting another checkout.
                let worktree_spec = request.worktree.take();
                let fresh_worktree = match &worktree_spec {
                    Some(spec) => {
                        let (cwd, fresh) = self.materialize_worktree(chat_id, spec).await?;
                        request.cwd = cwd;
                        fresh
                    }
                    None => None,
                };
                // Nor does an agent say where a chat runs: the engine it asked
                // goes by its own row of the chat, which may be behind, or be
                // one the agent made there. This host's own says. (No agent's
                // send names a worktree: words that only look like one's do.)
                if by_agent
                    && worktree_spec.is_none()
                    && let Some(ws) = self.workspace()
                    && let Some(chat) = ws.chat(chat_id)?
                    && chat.device_id == self.inner.config.device_id
                {
                    request.cwd = ws.set_folder(&chat);
                }
                // Claim-on-first-command: a run for a chat with no workspace row
                // creates the row under our device id (we are about to host it).
                if let Some(ws) = self.workspace() {
                    ws.claim_chat(chat_id, Some(&request.cwd))?;
                    // Older clients send `~` for a projectless run; a chat
                    // created with a scratch folder runs there instead.
                    if zeron_proto::projectless::is_home_cwd(&request.cwd)
                        && let Ok(Some(chat)) = ws.chat(chat_id)
                        && let Some(cwd) = chat.cwd.filter(|cwd| {
                            chat.space_id.is_none() && zeron_proto::projectless::is_scratch_cwd(cwd)
                        })
                    {
                        request.cwd = cwd;
                    }
                    // A pre-existing row (the client's createChat raced ahead)
                    // still carries the repo folder — repoint it at the fresh
                    // worktree, and stamp the actual `zeron/<name>` branch so
                    // the footer and the title-rename flow see it.
                    if let Some(wt) = &fresh_worktree {
                        if let Err(err) = ws.set_chat_cwd(chat_id, &wt.path) {
                            tracing::warn!(chat = %chat_id, error = %err, "worktree cwd stamp failed");
                        }
                        if let Err(err) = ws.set_chat_branch(chat_id, &wt.branch) {
                            tracing::warn!(chat = %chat_id, error = %err, "worktree branch stamp failed");
                        }
                    }
                }
                if let Some(spec) = worktree_spec.as_ref()
                    && spec.space_id.is_some()
                {
                    self.complete_worktree_setup_handoff(
                        &entry.id,
                        chat_id,
                        spec,
                        fresh_worktree.as_ref(),
                    );
                }
                let harness = self.harness_for_request(chat_id, &request);
                // A row with no config renders no harness glyph (and every
                // later dispatch falls back to the engine default), so stamp
                // what this run actually executes with. Claimed rows and
                // catalog-not-loaded createChats both land here; the racing
                // real createChat carries the same picked values.
                if let Some(ws) = self.workspace()
                    && ws.chat_config(chat_id).is_none()
                {
                    let config = zeron_proto::ChatConfig {
                        harness,
                        model: request.model.clone(),
                        reasoning: request.reasoning,
                        model_options: request.model_options.clone(),
                        sandbox: request.sandbox,
                        access: request.access,
                        plan: request.plan,
                    };
                    if let Err(err) = ws.set_chat_config(chat_id, &config) {
                        tracing::warn!(chat = %chat_id, error = %err, "run-config backfill failed");
                    }
                }
                // A run on another provider than the live turn's (a stale
                // client, another device's switch) waits for the turn: the
                // provider never changes by killing a turn mid-flight.
                let other_provider = sessions.live_harness(chat_id).is_some_and(|live| live != harness);
                // Sent before the turn now running had started: the sender never
                // saw that turn, so it can't be a steer into it. Two messages sent
                // to a sleeping Cloud machine (or an offline host) start one turn
                // each; steering the second into the first cut the first off with
                // an empty reply.
                // Only when an earlier send started that turn: nothing else changes.
                let sent_before_turn = sessions
                    .turn_started_ms(chat_id)
                    .is_some_and(|started| entry.issued_at < started)
                    && self.live_turn_sent_earlier(handle, entry, message_id);
                if other_provider
                    || sent_before_turn
                    || sessions.defers_to_turn_end(chat_id, Some((harness, &request)))
                {
                    let held = self.hold_until_turn_end(
                        handle,
                        message_id,
                        &request.combined_prompt(),
                        entry.issued_at,
                        false,
                        Some(&request),
                        &[],
                    )?;
                    return Ok((
                        SessionCommandStatus::Applied,
                        Some(if held { HELD_FOR_TURN } else { CANCELLED_BY_STOP }.into()),
                    ));
                }
                // Timestamp canonicalization: the user message lands in
                // history at the moment the user SENT it (the entry's
                // issued_at, clamped against clock skew) — not whenever this
                // host got around to draining a queued command. Idempotent by
                // id, so the dispatch path's own execution-time write dedupes
                // to a no-op. A provider switch's seam lands with it, above.
                sessions.note_provider_switch(chat_id, harness, handle);
                if let Err(err) = handle.write_user_message(
                    message_id,
                    &request.combined_prompt(),
                    entry.issued_at.min(now_ms()),
                ) {
                    tracing::warn!(chat = %chat_id, error = %err, "canonical user-message write failed");
                }
                #[cfg(test)]
                self.at_seam(CancelSeam::Written);
                let run = self
                    .dispatch_with_source_context(
                        sessions,
                        chat_id,
                        harness,
                        request,
                        SendId { id: Some(message_id.clone()), by: SentBy::commands([entry.id.clone()]) },
                    )
                    .await?;
                // Only after dispatch succeeds, so a failed send cannot
                // silently unfreeze the queue, nor one that no run took: the
                // Stop that cancelled it is what froze it.
                if !run.is_empty() {
                    self.thaw_after_send(handle);
                }
                Ok((SessionCommandStatus::Applied, None))
            }
            SessionCommandPayload::Steer {
                prompt,
                prompt_prefix,
                message_id,
                only_if_running,
                keep_if_orphaned,
                non_preemptive,
                attachments,
            } => {
                // A steer sent without a message id lands under its
                // command's id, as a Stop's cancel list names it.
                let outcome = self
                    .deliver_prompt(
                        sessions,
                        handle,
                        Message { prefix: prompt_prefix.as_deref(), prompt },
                        attachments.clone(),
                        message_id.clone().or_else(|| Some(entry.id.clone())),
                        SentBy::commands([entry.id.clone()]),
                        entry.issued_at,
                        *only_if_running,
                        *keep_if_orphaned,
                        *non_preemptive,
                    )
                    .await;
                // One only for the running turn never falls back to a
                // dispatch, which is what takes the mark a Stop left on a
                // send it cancelled: refused, or failed, its own goes here, or it would
                // drop the hub's later send of it under the same id (one it
                // carries into the next turn, or has in the queue).
                if *only_if_running && matches!(outcome, Ok((SessionCommandStatus::Rejected, _)) | Err(_)) {
                    sessions.forget_cancelled_command(chat_id, &entry.id);
                }
                outcome
            }
            SessionCommandPayload::Interrupt {} => {
                self.await_earlier_prompts(sessions, handle, &entry.id)
                    .await;
                *lock(&handle.stopped_by) = Some(entry.id.clone());
                // Sends before this Stop that are still on their way (a slow
                // dispatch the wait above gave up on) are cancelled with it.
                if let Ok(commands) = handle.doc.read_commands()
                    && let Some(at) = commands.iter().position(|c| c.id == entry.id)
                {
                    let earlier: Vec<(String, String)> = commands[..at]
                        .iter()
                        .filter(|c| c.status == SessionCommandStatus::Pending)
                        .filter_map(|c| match &c.payload {
                            SessionCommandPayload::Run { message_id, .. } => {
                                Some((c.id.clone(), message_id.clone()))
                            }
                            SessionCommandPayload::Steer { message_id, .. } => Some((
                                c.id.clone(),
                                message_id.clone().unwrap_or_else(|| c.id.clone()),
                            )),
                            _ => None,
                        })
                        .collect();
                    self.cancel_pending_prompts(sessions, handle, &earlier);
                }
                self.interrupt_and_pause_queue(sessions, handle).await?;
                Ok((SessionCommandStatus::Applied, None))
            }
            SessionCommandPayload::RespondInput {
                request_id,
                answers,
                answered_by,
                only_if_asking,
            } => {
                if sessions.respond_input(chat_id, request_id, answers.clone())? {
                    return Ok((SessionCommandStatus::Applied, None));
                }
                // Let past for the run that asked alone: nobody allowed a turn.
                if *only_if_asking {
                    return Ok((
                        SessionCommandStatus::Rejected,
                        Some("the run that asked is gone".into()),
                    ));
                }
                // No live resolver. Only a question still open gets the
                // orphan fallback: any other id is a stale/buggy answer and
                // must still reject.
                let Some(questions) = handle.open_question(request_id) else {
                    return Ok((
                        SessionCommandStatus::Rejected,
                        Some("no pending input request".into()),
                    ));
                };
                // Closed without an answer: there is nothing to deliver, and
                // a resumed turn would only say so. Record it and stop.
                if answers.is_empty() {
                    handle.doc.resolve_input(request_id, answers)?;
                    return Ok((
                        SessionCommandStatus::Applied,
                        Some("closed unanswered".into()),
                    ));
                }
                // The run died under the question (engine restart, crash).
                // The question is still open in the doc and the command is
                // durable, so honor it anyway — stamp the part resolved and
                // deliver the answers as the next (resumed) turn, the same
                // fallback a dead-run steer takes. The question UI stays up
                // until the user answers (user requirement); this is what
                // makes that answer still WORK.
                let request = sessions
                    .last_request(chat_id)
                    .or_else(|| self.request_from_chat_row(chat_id, ""));
                let Some(mut request) = request else {
                    return Ok((
                        SessionCommandStatus::Rejected,
                        Some("no pending input request and no prior run config".into()),
                    ));
                };
                // A turn another chat's agent begins says so, as a message
                // of its would: these are not the person's words.
                let answer = respond_input_prompt(&questions, answers);
                request.prompt = match answered_by {
                    Some(by) => zeron_proto::agent_messages::agent_message(
                        &by.label,
                        &by.chat_id,
                        &answer,
                    ),
                    None => answer,
                };
                request.prompt_prefix = None;
                request.resume = None; // dispatch re-derives the harness session
                request.attachments = Vec::new();
                if let Err(err) = handle.doc.resolve_input(request_id, answers) {
                    tracing::warn!(chat = %chat_id, request = %request_id, error = %err,
                        "orphaned input resolve failed");
                }
                let harness = self.harness_for_request(chat_id, &request);
                self.dispatch_with_source_context(sessions, chat_id, harness, request, SendId::default())
                    .await?;
                Ok((
                    SessionCommandStatus::Applied,
                    Some("answered as new turn".into()),
                ))
            }
        }
    }

    /// Park a prompt for a turn-boundary agent in the visible queue instead
    /// of its mailbox, keeping the message id so the transcript entry written
    /// at delivery is the same message. Steers lead ordinary rows.
    /// The running turn is the latest message in the transcript, sent as a run no
    /// later than `entry` and not `entry`'s own: a second send that went out while
    /// the host was away, now arriving behind the first.
    fn live_turn_sent_earlier(
        &self,
        handle: &Arc<ChatDocHandle>,
        entry: &SessionCommandEntry,
        message_id: &str,
    ) -> bool {
        let Some(live) = handle.doc.read_entries_shared().ok().and_then(|entries| {
            entries
                .iter()
                .rev()
                .find(|e| e.role == MessageRole::User)
                .map(|e| e.id.clone())
        }) else {
            return false;
        };
        if live == message_id {
            return false;
        }
        handle.doc.read_commands().is_ok_and(|commands| {
            handle.as_shown(&commands).iter().any(|c| {
                c.id != entry.id
                    && c.issued_at <= entry.issued_at
                    && matches!(&c.payload, SessionCommandPayload::Run { message_id, .. } if *message_id == live)
            })
        })
    }

    /// The message of the command being executed waits in the queue for the
    /// turn now running to end: a Run with the `request` it was sent with, a
    /// steer ahead of what is merely queued. `false`: it does not, for a Stop
    /// sent after it has cancelled it ([`UnderWay::send_stopped`]). It is in the
    /// transcript, unrun: that Stop may have cleared the held ones already
    /// ([`Self::cancel_held_sends`]), and as a row it would wait in the queue
    /// that Stop froze, to be edited and sent for nothing, or to run after all
    /// once a restart has forgotten the mark.
    #[allow(clippy::too_many_arguments)]
    fn hold_until_turn_end(
        &self,
        handle: &Arc<ChatDocHandle>,
        message_id: &str,
        prompt: &str,
        issued_at: i64,
        steer: bool,
        request: Option<&zeron_proto::RunRequest>,
        attachments: &[String],
    ) -> Result<bool, EngineError> {
        // A held run's files are its request's; a held steer's, its own
        // (`Steer::attachments`): the drain gives them to the run it starts.
        let mut item = QueuedMessage {
            id: message_id.to_string(),
            text: prompt.to_string(),
            attachments: request.map_or_else(|| attachments.to_vec(), |r| r.attachments.clone()),
            hold_for_turn_end: false,
            issued_by: self.inner.config.device_id.clone(),
            issued_at: issued_at.min(now_ms()),
            edited_at: None,
            delivery_gate: None,
            by_agent: false,
        };
        // Until the row is in, so that its id is the send's or the row's
        // throughout, and never both's.
        let mut under_way = lock(&handle.under_way);
        let mut send = under_way.send.take_if(|send| send.message_id == item.id);
        item.by_agent = send.as_ref().is_some_and(|send| send.said.by_agent);
        let queue = handle.doc.read_queue()?;
        let there: Vec<&QueuedMessage> = queue.iter().filter(|row| row.id == item.id).collect();
        // (Both as sent, not as shown: this one is no row yet.)
        let mine = Said::new(item.by_agent, item.text.clone());
        let clash = there.iter().any(|row| Said::new(row.by_agent, row.text.clone()).clashes(&mine));
        if clash {
            // It synced since this one's id was found free.
            item.id = new_id();
            if let Some(send) = &send {
                self.rename_send(handle, &send.command, &item.id);
            }
        }
        let waits = !there.is_empty() && !clash; // a redelivered command: already held
        if !waits && let Some(send) = send.take_if(|send| send.stopped) {
            // (Under way till its command is over, which spends the mark.)
            under_way.send = Some(ClaimedSend { message_id: item.id.clone(), ..send });
            drop(under_way);
            tracing::info!(chat = %handle.chat_id, "send cancelled by a later Stop: not held for the turn's end");
            // As the queue would have sent it.
            let whole =
                if request.is_some() { item.text } else { queued_message_prompt(&item.text, &item.attachments) };
            if let Err(err) = handle.write_user_message(&item.id, &whole, item.issued_at) {
                tracing::warn!(chat = %handle.chat_id, error = %err, "cancelled send write failed");
            }
            return Ok(false);
        }
        if let Some(send) = send {
            let mut left = lock(&handle.left_rows);
            left.retain(|row, _| {
                *row == item.id
                    || queue.iter().chain(&under_way.row).any(|queued| queued.id == *row)
            });
            let row = there.first().filter(|_| !clash).map_or_else(|| item.key(), |row| row.key());
            let by = LeftBy { command: send.command, row };
            left.entry(item.id.clone()).or_default().push(by);
        }
        if waits {
            return Ok(true);
        }
        if let Some(request) = request {
            lock(&handle.held_sends).insert(item.key(), request.clone());
        }
        if steer {
            handle
                .doc
                .insert_queued(handle.steer_slot(&item)?, &item)?;
        } else {
            handle.doc.push_queued(&item)?;
        }
        // Sending is the deliberate action that thaws a queue frozen by Cancel,
        // and makes the turn now running no longer the queue's own: how it
        // ends never holds this send back (B75). (A Cancel sent after it that
        // comes now freezes the queue after this, and takes the row out.)
        handle.queue_turn_since.store(0, Ordering::Release);
        handle.queue_paused.store(false, Ordering::Release);
        drop(under_way);
        handle.publish_queue();
        Ok(true)
    }

    /// [`Self::deliver_prompt`]'s steer only into the turn running now
    /// (`only_if_running`): rejected, never held for the turn's end nor
    /// started as a new turn. `unsteerable_turn`: a live turn without a
    /// mailbox.
    #[allow(clippy::too_many_arguments)]
    async fn deliver_into_running_turn(
        &self,
        sessions: &SessionsEngine,
        handle: &Arc<ChatDocHandle>,
        said: Message<'_>,
        attachments: Vec<String>,
        send: SendId,
        issued_at: i64,
        unsteerable_turn: bool,
        keep_if_orphaned: bool,
        non_preemptive: bool,
    ) -> Result<(SessionCommandStatus, Option<String>), EngineError> {
        let chat_id = &handle.chat_id;
        if !sessions.turn_in_flight(chat_id) {
            return Ok((
                SessionCommandStatus::Rejected,
                Some("the turn it was sent into ended before it could be steered".into()),
            ));
        }
        if unsteerable_turn || sessions.defers_to_turn_end(chat_id, None) {
            return Ok((
                SessionCommandStatus::Rejected,
                Some("the turn it was sent into is not taking mid-turn steers".into()),
            ));
        }
        // Taken, a durable one (`keep_if_orphaned`) outlives the turn:
        // one that dies before the agent confirms it sends it again as a
        // turn of its own, for its sender counts it delivered.
        let liveness = if keep_if_orphaned {
            SteerLiveness::LiveThenKept
        } else {
            SteerLiveness::LiveOnly
        };
        match sessions
            .steer_now_into(
                chat_id,
                said,
                attachments,
                send,
                issued_at,
                liveness,
                non_preemptive,
            )
            .await?
        {
            SteerOutcome::Accepted => {
                #[cfg(test)]
                self.at_seam(CancelSeam::Thawing);
                let under_way = lock(&handle.under_way);
                if !under_way.send_stopped() {
                    handle.queue_paused.store(false, Ordering::Release);
                }
                Ok((SessionCommandStatus::Applied, None))
            }
            SteerOutcome::NotSteerable => Ok((
                SessionCommandStatus::Rejected,
                Some("the turn it was sent into ended before it could be steered".into()),
            )),
            SteerOutcome::DeferredByUpdate => Ok((
                SessionCommandStatus::Rejected,
                Some("the turn it was sent into is not taking mid-turn steers".into()),
            )),
        }
    }

    /// Put a typed prompt in front of a live agent: steer it in, or — with no
    /// live steerable run — deliver the durable command as the next turn.
    /// After an engine restart `last_request` is empty too, so rebuild the run
    /// config from the chat's workspace row (zeron derived dispatch config from
    /// the chat row the same way — sessions.ts:601-620); dispatch's engine-owned
    /// resume then reattaches the prior harness conversation.
    ///
    /// Turn-boundary drivers retain explicit steers until their next boundary.
    #[allow(clippy::too_many_arguments)]
    async fn deliver_prompt(
        &self,
        sessions: &SessionsEngine,
        handle: &Arc<ChatDocHandle>,
        said: Message<'_>,
        attachments: Vec<String>,
        message_id: Option<String>,
        sent_by: SentBy,
        issued_at: i64,
        only_if_running: bool,
        keep_if_orphaned: bool,
        non_preemptive: bool,
    ) -> Result<(SessionCommandStatus, Option<String>), EngineError> {
        let chat_id = &handle.chat_id;
        // The steer's own image files (`Steer::attachments`): inlined by a
        // harness that takes images, wherever the prompt goes: live, held
        // for the turn's end (on its queue row, which the drain runs with
        // them), or as the run it starts. Their `pending://` refs resolve to
        // this host's paths first, as a run's do.
        // Explicit steering uses the run mailbox when the agent reads it
        // mid-turn. A turn-boundary agent would read it only after the turn,
        // so it waits in the queue, ahead of ordinary rows, and reaches the
        // transcript when it is actually delivered. Never interrupt to hurry
        // steering.
        let mut attachments = attachments;
        let mut prompt = said.prompt.to_string();
        self.resolve_attachment_refs(&mut prompt, &mut attachments);
        let prompt = self.resolve_prompt_attachments(&prompt);
        let prefix = said.prefix.map(|prefix| self.resolve_prompt_attachments(prefix));
        let said = Message { prefix: prefix.as_deref(), prompt: &prompt };
        // What the transcript, and a queue row it waits in, keep of it.
        let whole = said.whole();
        // A live turn without a mailbox can't take it either: the fresh
        // dispatch below would interrupt it.
        let unsteerable_turn =
            sessions.turn_in_flight(chat_id) && !sessions.live_run_steerable(chat_id);
        // A steer only for the turn running when it is read: one that
        // turn can't take now, or that comes after it ended, is refused,
        // never held for a next turn nor started as one, and leaves nothing
        // in the transcript (the mailbox writes it once it takes it).
        if only_if_running {
            return self
                .deliver_into_running_turn(
                    sessions,
                    handle,
                    said,
                    attachments,
                    SendId { id: message_id, by: sent_by },
                    issued_at,
                    unsteerable_turn,
                    keep_if_orphaned,
                    non_preemptive,
                )
                .await;
        }
        if !whole.trim().is_empty()
            && (unsteerable_turn || sessions.defers_to_turn_end(chat_id, None))
        {
            let id = message_id.unwrap_or_else(new_id);
            let held = self.hold_until_turn_end(handle, &id, &whole, issued_at, true, None, &attachments)?;
            return Ok((
                SessionCommandStatus::Applied,
                Some(if held { HELD_FOR_TURN } else { CANCELLED_BY_STOP }.into()),
            ));
        }
        // The transcript shows the send while mailbox backpressure holds it.
        // A pending agent update instead holds it in the queue below, where a
        // transcript copy would duplicate it until the update finishes.
        if !sessions.live_run_update_pending(chat_id)
            && let Some(message_id) = message_id.as_deref()
            && let Err(err) =
                handle.write_user_message(message_id, &whole, issued_at.min(now_ms()))
        {
            tracing::warn!(chat = %chat_id, error = %err, "canonical user-message write failed");
        }
        #[cfg(test)]
        self.at_seam(CancelSeam::Written);
        // A steer is read at once: while a command runs, its turn stops in
        // place first (the runtime and its background work stay). Not a
        // system's (`non_preemptive`): it waits for the step boundary.
        let send = SendId { id: message_id.clone(), by: sent_by };
        match sessions
            .steer_now(chat_id, said, attachments.clone(), send.clone(), issued_at, non_preemptive)
            .await?
        {
            SteerOutcome::Accepted => {
                self.thaw_after_send(handle);
                Ok((SessionCommandStatus::Applied, None))
            }
            SteerOutcome::NotSteerable => {
                if let Some(message_id) = message_id.as_deref() {
                    handle.write_user_message(message_id, &whole, issued_at.min(now_ms()))?;
                }
                let request = sessions
                    .last_request(chat_id)
                    .or_else(|| self.request_from_chat_row(chat_id, &whole));
                let Some(mut request) = request else {
                    return Ok((
                        SessionCommandStatus::Rejected,
                        Some("no live run and no prior run config".into()),
                    ));
                };
                request.prompt = said.prompt.to_owned();
                request.prompt_prefix = said.prefix.map(str::to_owned);
                request.resume = None; // dispatch re-derives the harness session
                // A reused config must not re-inline the PREVIOUS turn's
                // images: only this prompt's own (its refs ride its text).
                request.attachments = attachments;
                let harness = self.harness_for_request(chat_id, &request);
                let run = self
                    .dispatch_with_source_context(sessions, chat_id, harness, request, send)
                    .await?;
                // (None where a Stop cancelled it, as with a Run.)
                if !run.is_empty() {
                    self.thaw_after_send(handle);
                }
                Ok((
                    SessionCommandStatus::Applied,
                    Some("queued as new turn".into()),
                ))
            }
            SteerOutcome::DeferredByUpdate => {
                let id = message_id.unwrap_or_else(new_id);
                let held = self.hold_until_turn_end(handle, &id, &whole, issued_at, true, None, &attachments)?;
                // The completed turn's status publication normally re-drains
                // this queue. Also cover completion racing the enqueue itself.
                self.drain_queue(handle).await;
                Ok((
                    SessionCommandStatus::Applied,
                    Some(if held { HELD_FOR_UPDATE } else { CANCELLED_BY_STOP }.into()),
                ))
            }
        }
    }

    async fn capture_source_context(&self, cwd: &str) -> Option<ConversationSourceContext> {
        let repos = self.inner.repos.get()?;
        let path = Path::new(cwd);
        let identity = repos.checkout_identity(path).await.ok()?;
        let branch = repos.current_branch(path).await.ok()?;
        let head_sha = repos.head_sha(path).await.ok().flatten();
        Some(ConversationSourceContext {
            checkout_id: identity.id,
            repo_root: identity.root.to_string_lossy().into_owned(),
            cwd: cwd.to_string(),
            branch,
            head_sha,
            observed_at: chrono::Utc::now(),
        })
    }

    /// Every fresh harness dispatch crosses this boundary, including
    /// steer/input fallbacks and crash recovery. Capture immediately before
    /// dispatch so the conversation records the checkout the harness will
    /// actually observe, rather than whichever checkout state was current on
    /// an earlier turn.
    pub(crate) async fn dispatch_with_source_context(
        &self,
        sessions: &SessionsEngine,
        chat_id: &str,
        harness: HarnessId,
        request: zeron_proto::RunRequest,
        send: impl Into<SendId>,
    ) -> Result<String, EngineError> {
        self.stamp_source_context(chat_id, &request.cwd).await;
        sessions
            .dispatch_send(chat_id, harness, request, send)
            .await
    }

    /// Records the checkout at `cwd`, as it is now, as the one the chat's
    /// next run works in ([`Self::dispatch_with_source_context`]).
    pub(crate) async fn stamp_source_context(&self, chat_id: &str, cwd: &str) {
        if let Some(workspace) = self.workspace()
            && let Some(context) = self.capture_source_context(cwd).await
            && let Err(err) = workspace.set_chat_source_context(chat_id, &context)
        {
            tracing::warn!(chat = %chat_id, error = %err, "conversation source stamp failed");
        }
    }

    async fn materialize_worktree(
        &self,
        chat_id: &str,
        spec: &zeron_proto::WorktreeSpec,
    ) -> Result<(String, Option<zeron_proto::Worktree>), EngineError> {
        if let Some(ws) = self.workspace()
            && let Ok(Some(chat)) = ws.chat(chat_id)
            && let Some(cwd) = chat.cwd
            && crate::workspace_host::linked_worktree_root(std::path::Path::new(&cwd)).is_some_and(
                |root| same_file::is_same_file(&root, &spec.repo_path).unwrap_or(false),
            )
        {
            tracing::info!(chat = %chat_id, cwd = %cwd, "worktree spec: reusing the chat's existing worktree");
            return Ok((cwd, None));
        }
        let repos = self
            .inner
            .repos
            .get()
            .ok_or_else(|| EngineError::Other("repos engine not wired".into()))?;
        let worktree = repos
            .create_worktree(std::path::Path::new(&spec.repo_path), &spec.base)
            .await?;
        tracing::info!(
            chat = %chat_id,
            path = %worktree.path,
            branch = %worktree.branch,
            "worktree materialized for run"
        );
        Ok((worktree.path.clone(), Some(worktree)))
    }

    fn complete_worktree_setup_handoff(
        &self,
        command_id: &str,
        chat_id: &str,
        spec: &zeron_proto::WorktreeSpec,
        fresh_worktree: Option<&zeron_proto::Worktree>,
    ) {
        let Some((project_actions, terminals)) = self.inner.project_action_runtime.get() else {
            return;
        };
        let outcome = match (spec.space_id.as_deref(), fresh_worktree) {
            (Some(space_id), Some(worktree)) => self
                .resolve_and_launch_worktree_setup(
                    project_actions,
                    terminals,
                    space_id,
                    spec,
                    worktree,
                )
                .unwrap_or_else(|err| ProjectActionSetupHandoff {
                    setup_action: None,
                    setup_error: Some(err.to_string()),
                }),
            _ => ProjectActionSetupHandoff {
                setup_action: None,
                setup_error: None,
            },
        };
        if let Some(run) = &outcome.setup_action {
            let _ = terminals.associate_chat(&run.terminal.id, chat_id);
        }
        project_actions.complete_setup_handoff(command_id, chat_id, outcome);
    }

    fn resolve_and_launch_worktree_setup(
        &self,
        project_actions: &ProjectActionsStore,
        terminals: &Terminals,
        space_id: &str,
        spec: &zeron_proto::WorktreeSpec,
        worktree: &zeron_proto::Worktree,
    ) -> Result<ProjectActionSetupHandoff, EngineError> {
        let workspace = self
            .workspace()
            .ok_or_else(|| EngineError::Other("workspace host not wired".into()))?;
        let space = workspace
            .space(space_id)?
            .ok_or_else(|| EngineError::Other("Project not found".into()))?;
        if space.device_id != self.inner.config.device_id {
            return Err(EngineError::Other(
                "Project belongs to another device".into(),
            ));
        }
        let project_root = std::fs::canonicalize(&space.path)?;
        let requested_root = std::fs::canonicalize(&spec.repo_path)?;
        if project_root != requested_root {
            return Err(EngineError::Other(
                "Project path does not match worktree repository".into(),
            ));
        }
        // The store keys configuration by the original Space path, which may
        // be a symlink. Keep canonical paths for validation and execution only.
        let setup_action = project_actions
            .setup_action(space_id, std::path::Path::new(&space.path))?
            .map(|action| {
                launch_project_setup_action(
                    terminals,
                    &action,
                    &project_root,
                    std::path::Path::new(&worktree.path),
                    120,
                    32,
                )
            })
            .transpose()?;
        Ok(ProjectActionSetupHandoff {
            setup_action,
            setup_error: None,
        })
    }

    /// A steer-turned-run with no in-process `last_request` (engine restarted
    /// since the last turn): rebuild the run config from the chat's workspace
    /// row — cwd from the row (else its project's), model/reasoning/options/sandbox from its config
    /// (composer defaults otherwise). `None` without a workspace host or row.
    // (Also the RespondInput dead-run fallback's config source.)
    pub(crate) fn request_from_chat_row(
        &self,
        chat_id: &str,
        prompt: &str,
    ) -> Option<zeron_proto::RunRequest> {
        let workspace = self.workspace()?;
        let chat = match workspace.chat(chat_id) {
            Ok(chat) => chat?,
            Err(err) => {
                tracing::warn!(chat = %chat_id, error = %err, "workspace chat read failed");
                return None;
            }
        };
        // Never empty: a harness given no folder runs in this process's own.
        let cwd = workspace.set_folder(&chat);
        let config = chat.config;
        Some(zeron_proto::RunRequest {
            mcp: None,
            prompt: prompt.to_string(),
            prompt_prefix: None,
            harness: config.as_ref().map(|c| c.harness),
            model: config.as_ref().and_then(|c| c.model.clone()),
            reasoning: config.as_ref().and_then(|c| c.reasoning),
            model_options: config
                .as_ref()
                .map(|c| c.model_options.clone())
                .unwrap_or_default(),
            cwd,
            sandbox: config
                .as_ref()
                .map(|c| c.sandbox)
                .unwrap_or(zeron_proto::SandboxLevel::WorkspaceWrite),
            auto_approve: false,
            access: config.as_ref().map(|c| c.access).unwrap_or_default(),
            plan: config.as_ref().is_some_and(|c| c.plan),
            attachments: Vec::new(),
            resume: None,
            worktree: None,
            env: Default::default(),
            bare_system_prompt: None,
            extra_mcp: Vec::new(),
        })
    }

    fn save_snapshot(&self, handle: &ChatDocHandle) {
        self.persist(handle, false);
    }

    /// Save with any snapshot deltas folded in: the handle is going away
    /// (eviction, shutdown), so the next open reads one blob.
    fn save_snapshot_compacted(&self, handle: &ChatDocHandle) {
        self.persist(handle, true);
    }

    fn persist(&self, handle: &ChatDocHandle, compact: bool) {
        if handle.retired.load(Ordering::Relaxed) {
            // A chat2 seed replaced this lineage on disk; persisting this
            // handle's fat doc would clobber the thin one. But retired with
            // NO thin lineage on disk (a stuck handle from the born-gen2
            // race) means this doc is its transcript's only copy — skipping
            // the save turned an app quit into total loss (2026-08-11);
            // persist it, and let the adopt path convert it on reopen.
            // The epoch column alone: no blob read or delta merge.
            let thin_on_disk = matches!(
                self.inner.store.snapshot_epoch(&handle.chat_id),
                Ok(epoch) if epoch >= crate::chat2_host::CHAT2_DOC_EPOCH
            );
            if thin_on_disk {
                return;
            }
        }
        if let Some(persistence) = &handle.persistence {
            if compact {
                persistence.compact_sync();
            } else {
                persistence.flush_sync();
            }
            return;
        }
        match handle.doc.export_snapshot() {
            Ok(bytes) => {
                handle.snapshot_bytes.store(bytes.len(), Ordering::Relaxed);
                if let Err(err) = self.inner.store.save_snapshot(&handle.chat_id, &bytes) {
                    tracing::warn!(chat = %handle.chat_id, error = %err, "snapshot save failed");
                }
            }
            Err(err) => {
                tracing::warn!(chat = %handle.chat_id, error = %err, "snapshot export failed");
            }
        }
    }

    /// A fork must be durable before publishing its discoverable registry row.
    pub(crate) fn persist_fork(&self, handle: &ChatDocHandle) -> Result<(), EngineError> {
        let bytes = handle.doc.export_snapshot()?;
        self.inner.store.save_snapshot(&handle.chat_id, &bytes)?;
        handle.snapshot_bytes.store(bytes.len(), Ordering::Relaxed);
        Ok(())
    }

    /// Persist every open doc now (shutdown path; bypasses the debounce).
    /// The store's WAL folded into its file ([`DocsStore::flush_for_sleep`]):
    /// before a Cloud sleep's snapshot, and at shutdown.
    pub fn checkpoint_store(&self) -> bool {
        self.inner.store.flush_for_sleep()
    }

    /// The store this host writes (its path, and what its open recovered).
    pub fn store(&self) -> &Arc<DocsStore> {
        &self.inner.store
    }

    /// Before a restart into another version: no more snapshot deltas, every
    /// open chat saved whole (deltas folded in), and the WAL in the file. An
    /// older version ignores the deltas table, so whatever this leaves there
    /// it would never see; after this there is nothing.
    pub fn prepare_for_version_change(&self) {
        self.inner.store.stop_snapshot_deltas();
        self.flush_all();
        self.checkpoint_store();
    }

    pub fn flush_all(&self) {
        let handles: Vec<_> = lock(&self.inner.handles).values().cloned().collect();
        for handle in handles {
            self.save_snapshot_compacted(&handle);
        }
    }

    /// Close all account-scoped room memberships before graceful engine
    /// draining. Auth-aware join supervisors will not install a late client.
    pub fn disconnect_edge(&self) {
        self.inner.edge_disconnected.store(true, Ordering::Release);
        let handles: Vec<_> = lock(&self.inner.handles).values().cloned().collect();
        for handle in handles {
            lock(&handle.chat2).take();
            // Retain the durable subscription through agent shutdown cleanup.
        }
    }
}

/// When a chat2 room's row log has grown enough to replace it with a full
/// checkpoint (docs/chat2-sync.md C3). Small chats keep the original bound:
/// 512 KB or 200 rows. A big chat's checkpoint is its whole snapshot (47 MB
/// for the largest live one), and posting it every 200 rows uploaded about
/// 250× the rows it pruned. So the bound grows with the snapshot, to a
/// sixteenth of it in bytes and one row per 64 KB, capped at the room's
/// alert line (2 MB of rows) and 2,000 rows. A cold reader then replays at
/// most that many rows on top of the checkpoint it downloads anyway.
fn threshold_checkpoint_due(row_bytes: u64, row_count: u64, snapshot_bytes: u64) -> bool {
    const BASE_ROW_BYTES: u64 = 512 * 1024;
    const BASE_ROWS: u64 = 200;
    const MAX_ROW_BYTES: u64 = 2 * 1024 * 1024;
    const MAX_ROWS: u64 = 2_000;
    let byte_bound = (snapshot_bytes / 16).clamp(BASE_ROW_BYTES, MAX_ROW_BYTES);
    let row_bound = (snapshot_bytes / (64 * 1024)).clamp(BASE_ROWS, MAX_ROWS);
    row_bytes > byte_bound || row_count > row_bound
}

#[cfg(test)]
mod threshold_checkpoint_tests {
    use super::threshold_checkpoint_due as due;
    const MB: u64 = 1024 * 1024;

    #[test]
    fn small_chats_keep_the_original_bound() {
        for snapshot in [0, 100 * 1024, 4 * MB, 8 * MB] {
            assert!(!due(512 * 1024, 200, snapshot));
            assert!(due(512 * 1024 + 1, 0, snapshot));
            assert!(due(0, 201, snapshot));
        }
    }

    #[test]
    fn a_big_chat_waits_for_rows_worth_its_upload() {
        let whale = 47 * MB;
        // The live 47 MB chat checkpointed at 201 rows (~100 KB of rows).
        assert!(!due(100 * 1024, 201, whale));
        assert!(!due(2 * MB, 752, whale));
        assert!(due(0, 753, whale));
        assert!(due(2 * MB + 1, 0, whale));
    }

    #[test]
    fn bounds_never_pass_the_rooms_alert_line() {
        assert!(due(2 * MB + 1, 0, 4096 * MB));
        assert!(due(0, 2_001, 4096 * MB));
        assert!(!due(2 * MB, 2_000, 4096 * MB));
    }
}

/// The resumed-turn prompt for answers to a question whose run died: each
/// answer paired with its question text so the reattached conversation reads
/// naturally. Pure.
pub fn respond_input_prompt(
    questions: &[UserInputQuestion],
    answers: &[UserInputAnswer],
) -> String {
    let mut lines = vec!["Answering your earlier question:".to_string()];
    for answer in answers {
        let picked = answer.labels.join(", ");
        let question = questions
            .iter()
            .find(|q| q.id == answer.question_id)
            .map(|q| q.question.trim())
            .filter(|q| !q.is_empty());
        match question {
            Some(question) => lines.push(format!("{question} — {picked}")),
            None => lines.push(picked),
        }
    }
    lines.join("\n")
}

/// Percent-encode one URL path segment of a sidecar part id. PART_RE's
/// alphabet includes `#` and `:` — legal in R2 keys and doc refs, but a raw
/// `#` in a URL is a fragment delimiter (the request would silently hit the
/// truncated key, colliding parts). The Worker decodes before validating.
fn encode_part_segment(part_id: &str) -> String {
    let mut out = String::with_capacity(part_id.len());
    for byte in part_id.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod transfer_progress_tests {
    use super::{DocHost, DocHostConfig, TransferProgressGuard};
    use std::sync::Arc;

    fn host() -> (tempfile::TempDir, DocHost) {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = Arc::new(zeron_sync::DocsStore::open(dir.path()).expect("store opens"));
        let host = DocHost::new(
            store,
            DocHostConfig {
                device_id: "dev-test".into(),
                default_harness: zeron_proto::HarnessId::Mock,
                edge: None,
            },
        );
        (dir, host)
    }

    /// A commit in a long, watched chat (a reply streaming in a whale)
    /// publishes for the entry it changed, not by reading every entry
    /// again: V3 Release (7,900 entries, 49 MB) paid ~200 ms a commit, more
    /// than the 120 ms tick, and sends waited behind it.
    #[tokio::test]
    async fn a_commit_in_a_watched_whale_costs_what_it_changed() {
        let (_dir, host) = host();
        let source = zeron_doc::SessionDoc::init("watched-whale").unwrap();
        for i in 0..3000 {
            source
                .push_message(&zeron_doc::SessionMessageEntry {
                    id: format!("row-{i}"),
                    role: zeron_doc::MessageRole::User,
                    parts: vec![zeron_doc::MessagePart::Text {
                        id: "text".into(),
                        text: "x".repeat(2048),
                    }],
                    created_at: i,
                    device_id: "remote".into(),
                    status: None,
                    continuation_of: None,
                    duration_ms: None,
                    by_agent: false,
                })
                .unwrap();
        }
        host.inner
            .store
            .save_snapshot_with_cursor("watched-whale", &source.export_snapshot().unwrap(), 0, 2)
            .unwrap();
        drop(source);
        let handle = host.open("watched-whale").unwrap();
        let start = std::time::Instant::now();
        let rx = handle.watch_messages();
        let attach = start.elapsed();
        assert_eq!(rx.borrow().entries.len(), 3000);

        let mut writer = zeron_doc::SegmentWriter::begin(handle.doc(), "reply", "dev-test", 1).unwrap();
        let mut commits = std::time::Duration::ZERO;
        for n in 1..=5 {
            let words = "streamed ".repeat(n);
            writer
                .sync(&[zeron_doc::MessagePart::Text { id: "t".into(), text: words.clone() }])
                .unwrap();
            let start = std::time::Instant::now();
            handle.publish_messages_if_watched();
            commits += start.elapsed();
            let published = rx.borrow().entries.clone();
            assert_eq!(published.len(), 3001);
            assert_eq!(
                published.last().unwrap().parts,
                vec![zeron_doc::MessagePart::Text { id: "t".into(), text: words }],
            );
        }
        let commit = commits / 5;
        eprintln!("watched whale: attach {attach:?}, a commit {commit:?}");
        assert!(
            commit * 5 < attach,
            "a commit ({commit:?}) should cost far less than reading the whole chat ({attach:?})"
        );
        let published: Vec<_> = rx.borrow().entries.iter().map(|e| (**e).clone()).collect();
        assert_eq!(handle.doc().read_entries_whole().unwrap(), published);
    }

    /// The open chat's waiting-messages watch runs on every change to it:
    /// with nothing waiting it reads no transcript (beta.5 read and copied
    /// every entry per commit, on a runtime worker).
    #[tokio::test]
    async fn waiting_messages_in_a_whale_cost_what_waits() {
        let (_dir, host) = host();
        let source = zeron_doc::SessionDoc::init("waiting-whale").unwrap();
        for i in 0..3000 {
            source
                .push_message(&zeron_doc::SessionMessageEntry {
                    id: format!("row-{i}"),
                    role: zeron_doc::MessageRole::User,
                    parts: vec![zeron_doc::MessagePart::Text {
                        id: "text".into(),
                        text: "x".repeat(2048),
                    }],
                    created_at: i,
                    device_id: "remote".into(),
                    status: None,
                    continuation_of: None,
                    duration_ms: None,
                    by_agent: false,
                })
                .unwrap();
        }
        host.inner
            .store
            .save_snapshot_with_cursor("waiting-whale", &source.export_snapshot().unwrap(), 0, 2)
            .unwrap();
        drop(source);
        let handle = host.open("waiting-whale").unwrap();
        let start = std::time::Instant::now();
        let whole = handle.doc().read_entries_whole().unwrap();
        let read = start.elapsed();
        assert_eq!(whole.len(), 3000);
        assert!(host.waiting_messages("waiting-whale").unwrap().is_empty());
        let start = std::time::Instant::now();
        for _ in 0..5 {
            assert!(host.waiting_messages("waiting-whale").unwrap().is_empty());
        }
        let each = start.elapsed() / 5;
        eprintln!("waiting whale: whole read {read:?}, waiting_messages {each:?}");
        assert!(each * 5 < read, "waiting_messages ({each:?}) should cost far less than a whole read ({read:?})");
    }

    #[tokio::test]
    async fn whale_snapshot_opens_and_reopens_without_network() {
        let (_dir, host) = host();
        let source = zeron_doc::SessionDoc::init("persisted-whale").unwrap();
        for i in 0..2000 {
            source
                .push_message(&zeron_doc::SessionMessageEntry {
                    id: format!("row-{i}"),
                    role: zeron_doc::MessageRole::User,
                    parts: vec![zeron_doc::MessagePart::Text {
                        id: "text".into(),
                        text: "x".repeat(2048),
                    }],
                    created_at: i,
                    device_id: "remote".into(),
                    status: None,
                    continuation_of: None,
                    duration_ms: None,
                    by_agent: false,
                })
                .unwrap();
        }
        host.inner
            .store
            .save_snapshot_with_cursor("persisted-whale", &source.export_snapshot().unwrap(), 0, 2)
            .unwrap();
        drop(source);
        let start = std::time::Instant::now();
        let handle = host.open("persisted-whale").unwrap();
        let rx = handle.watch_messages();
        assert_eq!(rx.borrow().entries.len(), 2000);
        eprintln!("offline whale cold open: {:?}", start.elapsed());
        drop(rx);
        // An unwatched commit clears the mirror; attach still serves local data.
        handle.publish_messages_if_watched();
        let start = std::time::Instant::now();
        assert_eq!(handle.watch_messages().borrow().entries.len(), 2000);
        eprintln!("offline whale rebuilt mirror: {:?}", start.elapsed());
    }

    #[tokio::test]
    async fn transcript_attach_and_unwatched_clear_share_a_critical_section() {
        let (_dir, host) = host();
        let handle = host.open("cached").unwrap();
        handle
            .write_user_message("row", "locally persisted transcript", 0)
            .unwrap();
        let rx = handle.watch_messages();
        assert_eq!(rx.borrow().entries.len(), 1);
        drop(rx);

        // Freeze attach's critical section. An unwatched publisher must not
        // pass its receiver check and clear the mirror while attach owns it.
        let guard = super::lock(&handle.transcript_import);
        let (started_tx, started_rx) = std::sync::mpsc::channel();
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let worker_handle = handle.clone();
        let worker = std::thread::spawn(move || {
            started_tx.send(()).unwrap();
            worker_handle.publish_messages_if_watched();
            done_tx.send(()).unwrap();
        });
        started_rx.recv().unwrap();
        let result = done_rx.recv_timeout(std::time::Duration::from_millis(100));
        // Simulate the subscription attaching before the worker can inspect it.
        let rx = handle.messages_tx.subscribe();
        drop(guard);
        worker.join().unwrap();
        assert!(
            matches!(result, Err(std::sync::mpsc::RecvTimeoutError::Timeout)),
            "unwatched clear escaped attach's critical section"
        );
        assert_eq!(rx.borrow().entries.len(), 1, "no empty reset after attach");
        drop(rx);
        handle.publish_messages_if_watched();
        assert!(handle.messages_tx.borrow().entries.is_empty());
        assert_eq!(
            handle.watch_messages().borrow().entries.len(),
            1,
            "offline reopen rebuilds from local content"
        );
    }

    #[test]
    fn set_upserts_by_upload_id_and_clear_retires_only_its_entry() {
        let (_dir, host) = host();
        let rx = host.watch_transfers();
        assert!(rx.borrow().is_empty());

        host.transfer_progress_set("u1", "a.png", 0, 1_000);
        host.transfer_progress_set("u2", "b.png", 0, 400);
        host.transfer_progress_set("u1", "a.png", 300, 1_000);
        let snapshot = rx.borrow().clone();
        assert_eq!(snapshot.len(), 2, "upsert must not duplicate u1");
        let u1 = snapshot.iter().find(|t| t.upload_id == "u1").unwrap();
        assert_eq!((u1.done, u1.total), (300, 1_000));

        host.transfer_progress_clear("u1");
        let snapshot = rx.borrow().clone();
        assert_eq!(snapshot.len(), 1, "u2 must survive u1's retirement");
        assert_eq!(snapshot[0].upload_id, "u2");
    }

    #[test]
    fn guard_retires_the_entry_on_every_exit_path() {
        let (_dir, host) = host();
        let rx = host.watch_transfers();
        host.transfer_progress_set("u1", "a.png", 0, 9);
        {
            let _guard = TransferProgressGuard {
                host: &host,
                upload_id: "u1",
            };
            assert_eq!(rx.borrow().len(), 1);
            // An early return / error propagation drops the guard here.
        }
        assert!(
            rx.borrow().is_empty(),
            "a failed attempt must not leave a phantom ring behind"
        );
    }

    #[test]
    fn late_subscriber_sees_current_set_first() {
        let (_dir, host) = host();
        host.transfer_progress_set("u1", "a.png", 750, 1_000);
        // watch_stream's contract: current value first, then changes — a UI
        // attaching mid-transfer must render the ring immediately.
        let rx = host.watch_transfers();
        assert_eq!(rx.borrow().len(), 1);
        assert_eq!(rx.borrow()[0].done, 750);
    }
}

#[cfg(test)]
mod source_context_tests {
    use super::{DocHost, DocHostConfig};
    use std::process::Command;
    use std::sync::Arc;

    fn git(repo: &std::path::Path, args: &[&str]) {
        let status = Command::new("git")
            .args(args)
            .current_dir(repo)
            .status()
            .expect("git runs");
        assert!(status.success(), "git {args:?} failed");
    }

    #[tokio::test]
    async fn capture_source_context_reads_the_dispatch_checkout() {
        let dir = tempfile::tempdir().expect("tempdir");
        let repo = dir.path().join("repo");
        std::fs::create_dir(&repo).unwrap();
        git(&repo, &["init", "-b", "feature/captured"]);
        git(&repo, &["config", "user.name", "Zeron Test"]);
        git(&repo, &["config", "user.email", "zeron@example.com"]);
        std::fs::write(repo.join("README.md"), "capture\n").unwrap();
        git(&repo, &["add", "README.md"]);
        git(&repo, &["commit", "-m", "capture"]);

        let store =
            Arc::new(zeron_sync::DocsStore::open(dir.path().join("docs")).expect("store opens"));
        let host = DocHost::new(
            store,
            DocHostConfig {
                device_id: "device-a".into(),
                default_harness: zeron_proto::HarnessId::Mock,
                edge: None,
            },
        );
        host.set_repos(crate::repos::Repos::new(
            &dir.path().join("data"),
            "device-a",
        ));

        let context = host
            .capture_source_context(repo.to_str().unwrap())
            .await
            .expect("source context");
        assert_eq!(context.branch, "feature/captured");
        assert_eq!(context.cwd, repo.to_string_lossy());
        assert_eq!(
            context.repo_root,
            repo.canonicalize().unwrap().to_string_lossy()
        );
        assert!(context.head_sha.is_some());
        assert!(!context.checkout_id.is_empty());
    }
}

#[cfg(test)]
mod degrade_grace_tests {
    use super::{DEGRADE_GRACE, DegradeGrace, GraceKey};
    use std::time::{Duration, Instant};

    #[test]
    fn blips_shorter_than_the_grace_never_report() {
        let mut g = DegradeGrace::default();
        let t0 = Instant::now();
        // A 300ms room join: degraded at t0, healthy again shortly after.
        assert!(!g.degraded(GraceKey::Chat("c1"), true, t0));
        assert!(!g.degraded(GraceKey::Chat("c1"), true, t0 + Duration::from_millis(300)));
        assert!(!g.degraded(GraceKey::Chat("c1"), false, t0 + Duration::from_millis(600)));
        // The recovery cleared the timer — a fresh blip starts from zero.
        assert!(!g.degraded(GraceKey::Chat("c1"), true, t0 + Duration::from_secs(10)));
    }

    #[test]
    fn persistent_degradation_reports_after_the_grace_and_clears_instantly() {
        let mut g = DegradeGrace::default();
        let t0 = Instant::now();
        assert!(!g.degraded(GraceKey::Registry, true, t0));
        assert!(!g.degraded(GraceKey::Registry, true, t0 + DEGRADE_GRACE / 2));
        assert!(g.degraded(GraceKey::Registry, true, t0 + DEGRADE_GRACE));
        assert!(g.degraded(GraceKey::Registry, true, t0 + DEGRADE_GRACE * 3));
        // Hide-fast: one healthy sample reports Connected immediately.
        assert!(!g.degraded(GraceKey::Registry, false, t0 + DEGRADE_GRACE * 4));
    }

    #[test]
    fn sources_are_independent_and_closed_chats_are_dropped() {
        let mut g = DegradeGrace::default();
        let t0 = Instant::now();
        assert!(!g.degraded(GraceKey::Chat("gone"), true, t0));
        assert!(!g.degraded(GraceKey::OsPath, true, t0));
        // The chat's doc closes; its timer must not leak.
        g.retain_chats(|id| id != "gone");
        assert!(g.chats.is_empty());
        // OsPath kept its own timer through the retain.
        assert!(g.degraded(GraceKey::OsPath, true, t0 + DEGRADE_GRACE));
    }

    #[tokio::test]
    async fn dormant_chat_clears_old_degradation_before_reconnection() {
        use super::{DocHost, DocHostConfig, EdgeConfig, lock};
        use std::sync::Arc;
        use std::sync::atomic::Ordering;
        use zeron_proto::{ChatSyncState, HarnessId};

        let dir = tempfile::tempdir().unwrap();
        let host = DocHost::new(
            Arc::new(zeron_sync::DocsStore::open(dir.path()).unwrap()),
            DocHostConfig {
                device_id: "local".into(),
                default_harness: HarnessId::Mock,
                edge: Some(EdgeConfig::with_static_token("http://127.0.0.1:1", "test")),
            },
        );
        let handle = host.open_local("dormant").unwrap();
        lock(&host.inner.connectivity_grace)
            .chats
            .insert("dormant".into(), Instant::now() - DEGRADE_GRACE * 2);

        let dormant = host.compute_connectivity();
        assert_eq!(dormant.chats[0].sync_state, ChatSyncState::Local);
        assert!(dormant.chats[0].connected);
        assert!(!dormant.chats[0].delivery_live);
        assert!(
            !lock(&host.inner.connectivity_grace)
                .chats
                .contains_key("dormant")
        );

        // Focus requests a connection. Its first down sample gets a new grace
        // period even though the doc was dormant longer than DEGRADE_GRACE.
        handle.sync_requested.store(true, Ordering::Release);
        let waking = host.compute_connectivity();
        assert_eq!(waking.chats[0].sync_state, ChatSyncState::Waiting);
        assert!(waking.chats[0].connected);
        assert!(!waking.chats[0].delivery_live);

        lock(&host.inner.connectivity_grace)
            .chats
            .insert("dormant".into(), Instant::now() - DEGRADE_GRACE);
        assert!(!host.compute_connectivity().chats[0].connected);

        // An active chat with the same sustained outage also reports down.
        handle.sync_started.store(true, Ordering::Release);
        handle.sync_requested.store(false, Ordering::Release);
        let active = host.compute_connectivity();
        assert_eq!(active.chats[0].sync_state, ChatSyncState::Connecting);
        assert!(!active.chats[0].connected);
        assert!(!active.chats[0].delivery_live);
        host.shutdown_workers().await;
    }
}

#[cfg(test)]
mod part_segment_tests {
    use super::encode_part_segment;

    #[test]
    fn hash_and_colon_are_escaped_unreserved_pass_through() {
        assert_eq!(encode_part_segment("m1#c1"), "m1%23c1");
        assert_eq!(encode_part_segment("tool:call_9"), "tool%3Acall_9");
        assert_eq!(encode_part_segment("plain-id_0.diff~"), "plain-id_0.diff~");
    }
}

#[cfg(test)]
mod stop_target_tests {
    use std::sync::Arc;

    use zeron_doc::{
        CommandBasedOn, MessageRole, SessionCommandEntry, SessionCommandPayload,
        SessionCommandStatus, SessionMessageEntry,
    };

    use super::RelayedPrompt;
    use MessageRole::{Assistant, User};

    /// With no prompt run by relay ahead of its row.
    fn stop_target_ended(
        messages: &[Arc<SessionMessageEntry>],
        commands: &[SessionCommandEntry],
        stop: &SessionCommandEntry,
        turn_id: &str,
    ) -> bool {
        super::stop_target_ended(messages, commands, &[], stop, turn_id)
    }

    fn relayed(message_id: &str, issued_at: i64) -> RelayedPrompt {
        RelayedPrompt {
            command_id: format!("cmd-{message_id}"),
            message_id: message_id.into(),
            issued_at,
        }
    }

    fn transcript(entries: &[(&str, MessageRole)]) -> Vec<Arc<SessionMessageEntry>> {
        entries
            .iter()
            .map(|(id, role)| {
                Arc::new(SessionMessageEntry {
                    id: (*id).into(),
                    role: *role,
                    parts: Vec::new(),
                    created_at: 0,
                    device_id: "device-a".into(),
                    status: None,
                    continuation_of: None,
                    duration_ms: None,
                    by_agent: false,
                })
            })
            .collect()
    }

    fn command(id: &str, payload: SessionCommandPayload, issued_at: i64) -> SessionCommandEntry {
        SessionCommandEntry {
            id: id.into(),
            payload,
            issued_by: "device-a".into(),
            issued_at,
            based_on: Some(CommandBasedOn {
                turn_id: Some("a1".into()),
                frontier: None,
            }),
            expires_at: None,
            status: SessionCommandStatus::Pending,
            resolution: None,
            by_agent: false,
        }
    }

    fn steer(id: &str, message_id: Option<&str>, issued_at: i64) -> SessionCommandEntry {
        command(
            id,
            SessionCommandPayload::Steer {
                prompt: "also this".into(),
                prompt_prefix: None,
                message_id: message_id.map(Into::into),
                only_if_running: false,
                keep_if_orphaned: false,
                non_preemptive: false,
                attachments: Vec::new(),
            },
            issued_at,
        )
    }

    fn stop(issued_at: i64) -> SessionCommandEntry {
        command("stop", SessionCommandPayload::Interrupt {}, issued_at)
    }

    #[test]
    fn a_steer_sent_before_the_stop_never_ends_its_turn() {
        let messages = transcript(&[
            ("u1", User),
            ("a1", Assistant),
            ("s1", User),
            ("a2", Assistant),
        ]);
        let commands = [steer("c1", Some("s1"), 1), stop(2)];
        assert!(!stop_target_ended(&messages, &commands, &commands[1], "a1"));
        // A steer sent without a message id lands under its command's id.
        let messages = transcript(&[("u1", User), ("a1", Assistant), ("c1", User)]);
        let commands = [steer("c1", None, 1), stop(2)];
        assert!(!stop_target_ended(&messages, &commands, &commands[1], "a1"));
    }

    #[test]
    fn a_message_the_stop_never_covered_ends_its_turn() {
        // The next turn, from a queued row or another dispatch.
        let messages = transcript(&[
            ("u1", User),
            ("a1", Assistant),
            ("u2", User),
            ("a2", Assistant),
        ]);
        let commands = [stop(2)];
        assert!(stop_target_ended(&messages, &commands, &commands[0], "a1"));
        // A steer sent after the Stop is not the Stop's.
        let messages = transcript(&[("u1", User), ("a1", Assistant), ("s3", User)]);
        let commands = [stop(2), steer("c3", Some("s3"), 3)];
        assert!(stop_target_ended(&messages, &commands, &commands[0], "a1"));
        // Even past the Stop's own steer.
        let messages = transcript(&[("u1", User), ("a1", Assistant), ("s1", User), ("u2", User)]);
        let commands = [steer("c1", Some("s1"), 1), stop(2)];
        assert!(stop_target_ended(&messages, &commands, &commands[1], "a1"));
    }

    #[test]
    fn a_relayed_stop_ahead_of_its_row_covers_what_was_sent_no_later() {
        let messages = transcript(&[("u1", User), ("a1", Assistant), ("s1", User)]);
        let relayed = stop(2);
        assert!(!stop_target_ended(
            &messages,
            &[steer("c1", Some("s1"), 1)],
            &relayed,
            "a1"
        ));
        assert!(stop_target_ended(
            &messages,
            &[steer("c1", Some("s1"), 3)],
            &relayed,
            "a1"
        ));
    }

    #[test]
    fn only_entries_after_the_aimed_one_count() {
        let messages = transcript(&[("u1", User), ("a1", Assistant)]);
        let commands = [stop(2)];
        assert!(!stop_target_ended(&messages, &commands, &commands[0], "a1"));
        assert!(!stop_target_ended(
            &messages,
            &commands,
            &commands[0],
            "unseen"
        ));
        // Replies alone never start a turn.
        let messages = transcript(&[("u1", User), ("a1", Assistant), ("a2", Assistant)]);
        assert!(!stop_target_ended(&messages, &commands, &commands[0], "a1"));
    }

    #[test]
    fn a_prompt_run_by_relay_ahead_of_its_row_is_the_stops_when_sent_no_later() {
        // Both came by relay: no row on the host places either.
        let messages = transcript(&[("u1", User), ("a1", Assistant), ("s1", User)]);
        let stop = stop(2);
        let ended = |relayed: &[RelayedPrompt]| {
            super::stop_target_ended(&messages, &[], relayed, &stop, "a1")
        };
        assert!(
            ended(&[]),
            "without the record the steer reads as a later turn"
        );
        assert!(!ended(&[relayed("s1", 1)]));
        assert!(!ended(&[relayed("s1", 2)]));
        assert!(ended(&[relayed("s1", 3)]), "sent after the Stop");
        assert!(ended(&[relayed("other", 1)]), "another prompt's record");
        // The Stop's own row is here, the steer's isn't.
        let commands = [stop.clone()];
        assert!(!super::stop_target_ended(
            &messages,
            &commands,
            &[relayed("s1", 1)],
            &stop,
            "a1"
        ));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_relayed_prompt_is_forgotten_once_its_row_arrives() {
        use super::{DocHost, DocHostConfig, DocsStore, RELAYED_PROMPTS_KEPT};
        let dir = tempfile::tempdir().unwrap();
        let host = DocHost::new(
            Arc::new(DocsStore::open(dir.path()).unwrap()),
            DocHostConfig {
                device_id: "host".into(),
                default_harness: zeron_proto::HarnessId::Mock,
                edge: None,
            },
        );
        let handle = host.open_local("relayed").unwrap();
        handle.note_relayed_prompt(&steer("c1", Some("s1"), 1));
        handle.note_relayed_prompt(&steer("c2", None, 2));
        handle.note_relayed_prompt(&stop(3));
        let ids =
            |kept: Vec<RelayedPrompt>| kept.into_iter().map(|r| r.message_id).collect::<Vec<_>>();
        assert_eq!(ids(handle.relayed_ahead_of_rows(&[])), ["s1", "c2"]);
        assert_eq!(ids(handle.relayed_ahead_of_rows(&[steer("c1", Some("s1"), 1)])), ["c2"]);
        assert_eq!(
            ids(handle.relayed_ahead_of_rows(&[])),
            ["c2"],
            "forgotten for good"
        );
        for i in 0..100 {
            handle.note_relayed_prompt(&steer(&format!("x{i}"), None, i));
        }
        let kept = handle.relayed_ahead_of_rows(&[]);
        assert_eq!(kept.len(), RELAYED_PROMPTS_KEPT);
        assert_eq!(
            kept.last().unwrap().message_id,
            "x99",
            "the oldest go first"
        );
        drop(handle);
        host.shutdown_workers().await;
    }
}

#[cfg(test)]
mod queued_message_prompt_tests {
    use super::{ATTACHMENT_ONLY_PROMPT, ATTACHMENT_PROMPT_HEADER, queued_message_prompt};

    #[test]
    fn dispatch_adds_the_attachment_transport_to_visible_queue_text() {
        let paths = vec!["/tmp/image.png".to_string()];
        assert_eq!(
            queued_message_prompt("inspect this", &paths),
            format!("inspect this\n\n{ATTACHMENT_PROMPT_HEADER}\n- /tmp/image.png")
        );
    }

    #[test]
    fn legacy_expanded_rows_are_not_expanded_twice() {
        let paths = vec!["/tmp/image.png".to_string()];
        let legacy = format!("inspect this\n\n{ATTACHMENT_PROMPT_HEADER}\n- /tmp/image.png");
        assert_eq!(queued_message_prompt(&legacy, &paths), legacy);
    }

    /// A steer held for its turn's end keeps its own files on its row; its
    /// text already names them (the node's `Attached images (local files):`
    /// list), so the drain gives it no second list of them.
    #[test]
    fn text_that_names_every_file_is_given_no_second_list() {
        let paths = vec!["/s/a.png".to_string(), "/s/b.jpg".to_string()];
        let held = "look\n\nAttached images (local files): /s/a.png, /s/b.jpg";
        assert_eq!(queued_message_prompt(held, &paths), held);
        // One it does not name: the list, as ever.
        let partly = "look at /s/a.png";
        assert_eq!(queued_message_prompt(partly, &paths), format!("{partly}\n\n{ATTACHMENT_PROMPT_HEADER}\n- /s/a.png\n- /s/b.jpg"));
    }

    /// A steer's own `pending://` files are waited for and sent as a run's
    /// are: beside those its prompt lists, each once.
    #[test]
    fn a_steers_pending_files_are_transfers_like_a_runs() {
        use zeron_doc::{SessionCommandEntry, SessionCommandPayload, SessionCommandStatus};
        let steer = |prompt: &str, attachments: Vec<String>| SessionCommandEntry {
            id: "c1".into(),
            payload: SessionCommandPayload::Steer { prompt: prompt.into(), prompt_prefix: None, message_id: None, only_if_running: false, keep_if_orphaned: false, non_preemptive: false, attachments },
            issued_by: "dev".into(),
            issued_at: 1,
            based_on: None,
            expires_at: None,
            status: SessionCommandStatus::Pending,
            resolution: None,
            by_agent: false,
        };
        let listed = format!("look\n\n{ATTACHMENT_PROMPT_HEADER}\n- pending://up-1/a.png");
        let entry = steer(&listed, vec!["pending://up-2/b.png".into(), "pending://up-1/a.png".into(), "/abs/c.png".into()]);
        let transfers: Vec<(String, String)> = super::command_transfers(&entry).into_iter().map(|t| (t.upload_id, t.file_name)).collect();
        assert_eq!(transfers, [("up-1".to_owned(), "a.png".to_owned()), ("up-2".to_owned(), "b.png".to_owned())]);
        assert_eq!(super::steer_pending_refs("plain", &["/abs/c.png".into()]), Vec::<String>::new(), "a path on this host waits for nothing");
    }

    #[test]
    fn attachment_only_rows_get_a_non_empty_prompt_body() {
        let paths = vec!["/tmp/image.png".to_string()];
        assert_eq!(
            queued_message_prompt("", &paths),
            format!("{ATTACHMENT_ONLY_PROMPT}\n\n{ATTACHMENT_PROMPT_HEADER}\n- /tmp/image.png")
        );
    }
}

/// Per-chat background task: reacts to doc changes (local commits and remote imports)
/// by re-publishing the transcript watch, draining commands, and debouncing snapshots.
/// Why a Cloud chat's reply stopped when its machine lost its place.
const ROLLED_BACK_NOTE: &str =
    "The Cloud machine stopped during this turn and lost its place. Send a message to continue.";

/// Holds only a weak handle so a dropped host tears the task down.
async fn chat_task(host: DocHost, weak: Weak<ChatDocHandle>, mut changed_rx: watch::Receiver<u64>) {
    // Prompt delivery may wait for mailbox capacity. Keep a separate watcher
    // for interrupt/question controls so that wait cannot block recovery.
    let control_host = host.clone();
    let control_weak = weak.clone();
    let mut control_changes = changed_rx.clone();
    host.spawn_worker(async move {
        loop {
            let Some(handle) = control_weak.upgrade() else {
                break;
            };
            control_host.drain_command_kind(&handle, true).await;
            drop(handle);
            if control_changes.changed().await.is_err() {
                break;
            }
        }
    });
    if crate::runner::session().is_some() {
        let settling = host.clone();
        let settling_weak = weak.clone();
        host.spawn_worker(async move { settling.settle_rolled_back_turn(settling_weak).await });
    }
    // Initial pass: the snapshot may already carry pending commands. The
    // mirror stays lazy — it materializes on the first watch attach.
    {
        let Some(handle) = weak.upgrade() else { return };
        host.drain_commands(&handle).await;
        host.drain_queue(&handle).await;
    }
    let mut save_deadline: Option<tokio::time::Instant> = None;
    loop {
        let sleep_until = save_deadline.unwrap_or_else(tokio::time::Instant::now);
        tokio::select! {
            changed = changed_rx.changed() => {
                if changed.is_err() {
                    break; // doc handle (and its change sender) is gone
                }
                let Some(handle) = weak.upgrade() else { break };
                let publishing = handle.clone();
                // The watch's publish runs beside the drains, not before them:
                // a send's command (or a queued row) is taken at once, never
                // behind a long chat's publish. The next pass waits for it.
                let published = tokio::task::spawn_blocking(move || {
                    publishing.publish_messages_if_watched();
                    publishing.publish_queue();
                });
                host.drain_commands(&handle).await;
                host.drain_queue(&handle).await;
                let _ = published.await;
                if save_deadline.is_none() {
                    save_deadline = Some(
                        tokio::time::Instant::now()
                            + std::time::Duration::from_millis(SNAPSHOT_DEBOUNCE_MS),
                    );
                }
            }
            _ = tokio::time::sleep_until(sleep_until), if save_deadline.is_some() => {
                save_deadline = None;
                let Some(handle) = weak.upgrade() else { break };
                // chat2 has its own coalescing blocking-pool persister. The
                // legacy worker must not duplicate every scheduled export.
                // The export and its write run on the blocking pool: ninety
                // chats' ticks never hold the async workers between them.
                if handle.persistence.is_none() {
                    let (saving, saved) = (host.clone(), handle.clone());
                    // Tracked: shutdown waits for it before its final flush.
                    let _ = host.inner.tasks.spawn_blocking(move || saving.save_snapshot(&saved)).await;
                }
                // chat2 host duties ride the same quiesce tick (C3):
                // threshold checkpoints + the tail sidecar publish.
                host.chat2_maintenance(&handle).await;
                // Post-quiesce eviction pass: sizes just refreshed. Asked
                // for, not run here: one pass at a time, off these workers.
                host.request_eviction();
            }
        }
    }
}

#[cfg(test)]
mod publication_eviction_tests {
    use super::*;

    /// A clean stop (flush_all: shutdown, Cloud sleep) and the step before a
    /// restart into another version leave no snapshot deltas: an older
    /// version ignores that table, so anything left there it would lose.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_clean_stop_leaves_zero_snapshot_deltas() {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(DocsStore::open(dir.path()).unwrap());
        let host = DocHost::new(
            store.clone(),
            DocHostConfig {
                device_id: "host".into(),
                default_harness: HarnessId::Mock,
                edge: None,
            },
        );
        let ids = ["one", "two", "three"];
        let handles: Vec<_> = ids.iter().map(|id| host.open_local(id).unwrap()).collect();
        let edit = |round: usize| {
            for handle in &handles {
                let text = handle.doc.doc().get_text("body");
                text.insert(text.len_unicode(), &format!("round {round} ")).unwrap();
                handle.doc.doc().commit();
                handle.persistence.as_ref().unwrap().flush_sync();
            }
        };
        let deltas = || ids.iter().map(|id| store.snapshot_delta_stats(id).unwrap().0).sum::<u64>();
        for round in 0..3 {
            edit(round);
        }
        assert!(deltas() > 0, "the fixture made no deltas");
        host.flush_all();
        assert_eq!(deltas(), 0, "a clean stop left deltas behind");
        for handle in &handles {
            let (bytes, _, _) = store.load_snapshot_with_cursor(&handle.chat_id).unwrap().unwrap();
            let loaded = loro::LoroDoc::new();
            loaded.import(&bytes).unwrap();
            assert_eq!(loaded.get_deep_value(), handle.doc.doc().get_deep_value());
        }
        edit(3);
        assert!(deltas() > 0, "deltas resume after a clean stop that didn't end the process");
        host.prepare_for_version_change();
        assert_eq!(deltas(), 0, "a restart into another version left deltas behind");
        // Its last moments save whole: nothing new lands in the table.
        edit(4);
        edit(5);
        assert_eq!(deltas(), 0);
        drop(handles);
        host.shutdown_workers().await;
    }

    #[tokio::test]
    async fn wakeup_handoff_waits_for_snapshot_persistence() {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(DocsStore::open(dir.path()).unwrap());
        let host = DocHost::new(
            store,
            DocHostConfig {
                device_id: "host".into(),
                default_harness: HarnessId::Mock,
                edge: None,
            },
        );
        let handle = host.open_local("receipt").unwrap();
        let db = rusqlite::Connection::open(dir.path().join("docs.sqlite3")).unwrap();
        db.execute_batch("CREATE TRIGGER no_snapshot BEFORE INSERT ON snapshots BEGIN SELECT RAISE(FAIL,'disk unavailable'); END;").unwrap();
        handle
            .doc
            .doc()
            .get_text("body")
            .insert(0, "received before crash")
            .unwrap();
        handle.doc.doc().commit();
        assert!(
            !host.wakeup_is_durable(&handle),
            "cannot retire receipt while snapshot is only in memory"
        );
        // Still not durable while every write fails, however often it asks.
        tokio::time::sleep(std::time::Duration::from_millis(1_200)).await;
        assert!(!host.wakeup_is_durable(&handle));
        db.execute_batch("DROP TRIGGER no_snapshot;").unwrap();
        // The persister retries on its own worker; the receipt follows it.
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            while !host.wakeup_is_durable(&handle) {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("receipt retires once the snapshot is on disk");
        host.shutdown_workers().await;
    }

    /// The 100 ms sync scheduler never exports a snapshot itself while a
    /// wake waits to be durable (30–170 ms on a big chat, during which no
    /// other chat's sync is served): the persister saves on its own worker.
    /// One thread here, so a save the check made itself shows up at once.
    #[tokio::test(flavor = "current_thread")]
    async fn a_wake_check_never_saves_on_the_schedulers_thread() {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(DocsStore::open(dir.path()).unwrap());
        let host = DocHost::new(
            store,
            DocHostConfig {
                device_id: "host".into(),
                default_harness: HarnessId::Mock,
                edge: None,
            },
        );
        let handle = host.open_local("streaming").unwrap();
        let persistence = handle.persistence.clone().expect("chat2 persister");
        let text = handle.doc.doc().get_text("body");
        text.insert(0, "streamed after catch-up").unwrap();
        handle.doc.doc().commit();
        let before = persistence.saves();
        for _ in 0..3 {
            let _ = host.wakeup_is_durable(&handle);
            assert_eq!(persistence.saves(), before, "the check saved on the caller's thread");
        }
        // Streaming goes on; the receipt still follows the persister's save.
        text.insert(text.len_unicode(), " more").unwrap();
        handle.doc.doc().commit();
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            while !host.wakeup_is_durable(&handle) {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("a streaming chat's wake still retires");
        assert!(persistence.saves() - before <= 2);
        host.shutdown_workers().await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn failed_disk_writes_pin_edits_and_resume_admission_after_recovery() {
        let _budget_guard = SYNC_TEST_LOCK.lock().await;
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(DocsStore::open(dir.path()).unwrap());
        let host = DocHost::new(
            store.clone(),
            DocHostConfig {
                device_id: "host".into(),
                default_harness: HarnessId::Mock,
                edge: Some(EdgeConfig::with_static_token("http://127.0.0.1:1", "test")),
            },
        );
        let handle = host.open_local("failed").unwrap();
        let db = rusqlite::Connection::open(dir.path().join("docs.sqlite3")).unwrap();
        db.execute_batch("CREATE TRIGGER injected_disk_failure BEFORE INSERT ON chat_outbox WHEN NEW.doc_id='failed' BEGIN SELECT RAISE(FAIL,'injected disk failure'); END;").unwrap();
        handle
            .doc
            .doc()
            .get_text("body")
            .insert(0, "must survive a failed write")
            .unwrap();
        handle.doc.doc().commit();
        let other = host.open("waiting-for-storage").unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        assert_eq!(
            host.chat_sync_state("failed"),
            zeron_proto::ChatSyncState::StorageError
        );
        assert!(!other.sync_started.load(Ordering::Acquire));
        assert!(host.pinned(&handle));
        db.execute_batch("DROP TRIGGER injected_disk_failure;")
            .unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(3), async {
            while handle.publication_failed.load(Ordering::Acquire)
                || !other.sync_started.load(Ordering::Acquire)
            {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
        })
        .await
        .unwrap();
        assert!(lock(&handle.chat2_pending_local).is_empty());
        host.shutdown_workers().await;
        let reopened = DocHost::new(
            store,
            DocHostConfig {
                device_id: "host".into(),
                default_harness: HarnessId::Mock,
                edge: None,
            },
        );
        assert_eq!(
            reopened
                .open_local("failed")
                .unwrap()
                .doc
                .doc()
                .get_text("body")
                .to_string(),
            "must survive a failed write"
        );
        reopened.shutdown_workers().await;
    }

    #[tokio::test]
    async fn caller_and_watch_protect_the_open_to_attach_handoff() {
        let dir = tempfile::tempdir().unwrap();
        let host = DocHost::new(
            Arc::new(DocsStore::open(dir.path()).unwrap()),
            DocHostConfig {
                device_id: "host".into(),
                default_harness: HarnessId::Mock,
                edge: None,
            },
        );
        // The passes an open asks for run on the blocking pool: each look
        // waits for the runner to be done with every ask so far.
        let settled = |host: &DocHost| {
            let host = host.clone();
            async move {
                tokio::time::timeout(std::time::Duration::from_secs(5), async {
                    while host.inner.eviction.load(Ordering::Acquire) != EVICT_IDLE {
                        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                    }
                })
                .await
                .expect("the eviction passes the opens asked for end");
            }
        };
        let held = host.open_local("held").unwrap();
        for i in 0..30 {
            host.open_local(&format!("other-{i}")).unwrap();
        }
        settled(&host).await;
        assert!(lock(&host.inner.handles).contains_key("held"));
        let watch = held.watch_messages();
        drop(held);
        for i in 30..60 {
            host.open_local(&format!("other-{i}")).unwrap();
        }
        settled(&host).await;
        assert!(lock(&host.inner.handles).contains_key("held"));
        drop(watch);
        host.open_local("overflow").unwrap();
        settled(&host).await;
        assert!(!lock(&host.inner.handles).contains_key("held"));
        host.shutdown_workers().await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn opening_many_chats_bounds_active_clients() {
        let _budget_guard = SYNC_TEST_LOCK.lock().await;
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(DocsStore::open(dir.path()).unwrap());
        let host = DocHost::new(
            store,
            DocHostConfig {
                device_id: "host".into(),
                default_harness: HarnessId::Mock,
                edge: Some(EdgeConfig::with_static_token("http://127.0.0.1:1", "test")),
            },
        );
        for i in 0..300 {
            host.open(&format!("chat-{i}")).unwrap();
        }
        tokio::time::sleep(std::time::Duration::from_millis(600)).await;
        let running = lock(&host.inner.handles)
            .values()
            .filter(|h| h.sync_started.load(Ordering::Acquire))
            .count();
        assert!(
            running > 0 && running <= ACTIVE_SYNC_CAP,
            "active clients: {running}"
        );
        host.shutdown_workers().await;
    }

    #[tokio::test]
    async fn local_open_journals_without_starting_sync_and_reuses_the_document() {
        let _budget_guard = SYNC_TEST_LOCK.lock().await;
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(DocsStore::open(dir.path()).unwrap());
        let host = DocHost::new(
            store.clone(),
            DocHostConfig {
                device_id: "writer".into(),
                default_harness: HarnessId::Mock,
                edge: Some(EdgeConfig::with_static_token("http://127.0.0.1:1", "test")),
            },
        );
        let handle = host.open_local("local").unwrap();
        handle
            .doc
            .doc()
            .get_text("body")
            .insert(0, "offline update")
            .unwrap();
        handle.doc.doc().commit();
        assert!(!handle.sync_started.load(Ordering::Acquire));
        assert!(lock(&handle.chat2).is_none());
        assert!(!store.pending_chat_updates("local").unwrap().is_empty());
        assert!(lock(&handle.chat2_pending_local).is_empty());
        let same = host.open("local").unwrap();
        assert!(Arc::ptr_eq(&handle, &same));
        assert!(handle.sync_requested.load(Ordering::Acquire));
        host.shutdown_workers().await;
    }

    #[tokio::test]
    async fn a_chat_without_an_id_is_never_opened() {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(DocsStore::open(dir.path()).unwrap());
        let host = DocHost::new(
            store.clone(),
            DocHostConfig {
                device_id: "writer".into(),
                default_harness: HarnessId::Mock,
                edge: Some(EdgeConfig::with_static_token("http://127.0.0.1:1", "test")),
            },
        );
        assert!(host.open("").is_err());
        assert!(host.open_local("").is_err());
        let steer = SessionCommandPayload::Steer { prompt: "hi".into(), prompt_prefix: None, message_id: None, only_if_running: false, keep_if_orphaned: false, non_preemptive: false, attachments: Vec::new() };
        assert!(host.queue_command_with_transfers("", steer, Vec::new()).is_err());
        assert!(lock(&host.inner.handles).is_empty());
        host.shutdown_workers().await;
    }

    #[tokio::test]
    async fn salvage_inspection_does_not_open_healthy_or_unrecoverable_chats() {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(DocsStore::open(dir.path()).unwrap());
        let host = DocHost::new(
            store.clone(),
            DocHostConfig {
                device_id: "host".into(),
                default_harness: HarnessId::Mock,
                edge: Some(EdgeConfig::with_static_token("http://127.0.0.1:1", "test")),
            },
        );
        for n in 0..300 {
            let id = format!("healthy-{n}");
            let doc = SessionDoc::init(&id).unwrap();
            let entry: SessionMessageEntry = serde_json::from_value(serde_json::json!({
                "id": "message", "role": "user", "parts": [], "createdAt": 1, "deviceId": "host"
            }))
            .unwrap();
            doc.push_message(&entry).unwrap();
            store
                .save_snapshot_with_cursor(&id, &doc.export_snapshot().unwrap(), 0, 2)
                .unwrap();
            host.salvage_chat_transcript(&id).await.unwrap();
        }
        host.salvage_chat_transcript("no-recovery-source")
            .await
            .unwrap();
        assert!(lock(&host.inner.handles).is_empty());
        host.shutdown_workers().await;
    }

    /// Twelve chats open and read (as their drains read them), one watched:
    /// only the watched one keeps its transcript's entries, and the memory
    /// budget counts them.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn only_a_watched_chat_keeps_its_read_cache() {
        let _budget_guard = SYNC_TEST_LOCK.lock().await;
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(DocsStore::open(dir.path()).unwrap());
        let host = DocHost::new(
            store,
            DocHostConfig { device_id: "here".into(), default_harness: HarnessId::Mock, edge: None },
        );
        let handles: Vec<_> = (0..12).map(|i| host.open(&format!("chat-{i}")).unwrap()).collect();
        for handle in &handles {
            for m in 0..100 {
                handle.write_user_message(&format!("m{m}"), &"words ".repeat(40), m).unwrap();
            }
        }
        let watch = handles[0].watch_messages();
        for handle in &handles {
            assert_eq!(handle.doc().read_entries().unwrap().len(), 100);
            handle.write_user_message("later", "a change", 500).unwrap();
            handle.publish_messages_if_watched();
            assert_eq!(handle.doc().read_entries().unwrap().len(), 101);
        }
        assert_eq!(handles[0].doc().entries_cached(), 101, "the watched chat keeps its entries");
        let watched = handles[0].doc().cached_bytes();
        assert!(watched > 100 * 240, "its entries' bytes are counted: {watched}");
        for handle in &handles[1..] {
            assert_eq!(handle.doc().entries_cached(), 0, "an unwatched chat keeps no entries");
        }
        let floor = handles[1].resident_estimate();
        assert!(handles[0].resident_estimate() >= floor + watched, "the budget counts the watched chat's cache");
        // Let go of: on its next change it keeps nothing either.
        drop(watch);
        handles[0].write_user_message("after", "a change", 600).unwrap();
        handles[0].publish_messages_if_watched();
        assert_eq!(handles[0].doc().entries_cached(), 0);
        drop(handles);
        host.shutdown_workers().await;
    }

    /// A send or steer stamps `based_on` with the transcript's last entry,
    /// read alone (B81 follow-up): none on an empty chat, the newest entry
    /// after, watched or not.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_queued_command_is_based_on_the_last_entry() {
        let _budget_guard = SYNC_TEST_LOCK.lock().await;
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(DocsStore::open(dir.path()).unwrap());
        let host = DocHost::new(
            store,
            DocHostConfig {
                device_id: "here".into(),
                default_harness: HarnessId::Mock,
                edge: None,
            },
        );
        let handle = host.open("based").unwrap();
        let steer = || SessionCommandPayload::Steer {
            prompt: "go".into(),
            prompt_prefix: None,
            message_id: None,
            only_if_running: true,
            keep_if_orphaned: false,
            non_preemptive: false,
            attachments: Vec::new(),
        };
        let based_on = |id: &str| {
            handle
                .doc()
                .read_commands()
                .unwrap()
                .into_iter()
                .find(|c| c.id == id)
                .map(|c| c.based_on.and_then(|b| b.turn_id))
                .expect("the command is queued")
        };
        let first = host
            .queue_command_with_transfers("based", steer(), Vec::new())
            .unwrap();
        assert_eq!(based_on(&first), None, "an empty chat: based on nothing");
        for m in 0..50 {
            handle
                .write_user_message(&format!("m{m}"), "words", m)
                .unwrap();
        }
        // Unwatched, every read of the transcript is whole: the send reads
        // none of it, only the last entry.
        let reads = handle.doc().entries_read();
        let unwatched = host
            .queue_command_with_transfers("based", steer(), Vec::new())
            .unwrap();
        assert_eq!(
            handle.doc().entries_read(),
            reads,
            "the send read no entry through a whole read"
        );
        assert_eq!(based_on(&unwatched).as_deref(), Some("m49"));
        let watch = handle.watch_messages();
        handle.write_user_message("m50", "words", 50).unwrap();
        let watched = host
            .queue_command_with_transfers("based", steer(), Vec::new())
            .unwrap();
        assert_eq!(based_on(&watched).as_deref(), Some("m50"));
        assert_eq!(
            based_on(&watched),
            handle
                .doc()
                .read_entries()
                .unwrap()
                .last()
                .map(|e| e.id.clone()),
            "what the whole read's last entry says"
        );
        drop(watch);
        drop(handle);
        host.shutdown_workers().await;
    }

    /// A drained or relayed command reads the transcript only when it is an
    /// Interrupt aimed at a turn (B81 follow-up): a Run, a Steer, an answer
    /// and an untargeted Interrupt are evaluated on an unwatched chat
    /// without reading one entry; an aimed Interrupt still reads it, and
    /// still settles as it did.
    #[test]
    fn only_an_interrupt_aimed_at_a_turn_reads_the_transcript() {
        let doc = SessionDoc::init("eval").unwrap();
        for m in 0..20 {
            doc.push_message(&SessionMessageEntry {
                id: format!("m{m}"),
                role: MessageRole::User,
                parts: vec![MessagePart::Text {
                    id: "t0".into(),
                    text: "words".into(),
                }],
                created_at: m,
                device_id: "here".into(),
                status: Some(MessageStatus::Complete),
                continuation_of: None,
                duration_ms: None,
                by_agent: false,
            })
            .unwrap();
        }
        // As a chat nobody shows: each read of the transcript is whole.
        doc.set_keep_read_cache(false);
        let command =
            |id: &str, payload: SessionCommandPayload, turn: Option<&str>| SessionCommandEntry {
                id: id.into(),
                payload,
                issued_by: "here".into(),
                issued_at: now_ms(),
                based_on: turn.map(|t| CommandBasedOn {
                    turn_id: Some(t.into()),
                    frontier: None,
                }),
                expires_at: None,
                status: SessionCommandStatus::Pending,
                resolution: None,
                by_agent: false,
            };
        let request: zeron_proto::RunRequest = serde_json::from_str(
            r#"{"prompt":"p","model":null,"reasoning":null,"cwd":".","sandbox":"workspace-write","resume":null}"#,
        )
        .unwrap();
        let never = |_: &str| false;
        let evaluate = |c: &SessionCommandEntry| {
            evaluate_against_doc(&doc, c, std::slice::from_ref(c), &[], &never)
        };
        let reads = doc.entries_read();
        for c in [
            command(
                "run",
                SessionCommandPayload::Run {
                    request,
                    message_id: "m20".into(),
                },
                Some("m19"),
            ),
            command(
                "steer",
                SessionCommandPayload::Steer {
                    prompt: "go".into(),
                    prompt_prefix: None,
                    message_id: None,
                    only_if_running: false,
                    keep_if_orphaned: false,
                    non_preemptive: false,
                    attachments: Vec::new(),
                },
                Some("m3"),
            ),
            command(
                "answer",
                SessionCommandPayload::RespondInput {
                    request_id: "q".into(),
                    answers: Vec::new(),
                    answered_by: None,
                    only_if_asking: false,
                },
                Some("m3"),
            ),
            command("stop-any", SessionCommandPayload::Interrupt {}, None),
        ] {
            assert_eq!(evaluate(&c), CommandDisposition::Execute, "{}", c.id);
        }
        assert_eq!(
            doc.entries_read(),
            reads,
            "no entry read for a command whose rules don't look at turns"
        );
        // Aimed at a turn: read (whole, 20 entries), and settled by it.
        let past = command("stop-past", SessionCommandPayload::Interrupt {}, Some("m3"));
        assert_eq!(
            evaluate(&past),
            CommandDisposition::Superseded,
            "a stop aimed at a finished turn is moot"
        );
        assert_eq!(doc.entries_read(), reads + 20);
        let live = command(
            "stop-live",
            SessionCommandPayload::Interrupt {},
            Some("m19"),
        );
        assert_eq!(
            evaluate(&live),
            CommandDisposition::Execute,
            "a stop aimed at the current turn runs"
        );
        let unseen = command(
            "stop-unseen",
            SessionCommandPayload::Interrupt {},
            Some("later"),
        );
        assert_eq!(
            evaluate(&unseen),
            CommandDisposition::Execute,
            "a stop aimed at a turn not here yet runs"
        );
    }

    /// A Run's user message and provider-switch seam on a chat nobody
    /// shows (B81 follow-up 2): written as before (deduped by id, the seam
    /// above the unanswered messages, written once), reading no entry
    /// through the transcript read, before a restart and after it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_send_and_its_switch_seam_read_no_entry_whole() {
        let _budget_guard = SYNC_TEST_LOCK.lock().await;
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(DocsStore::open(dir.path()).unwrap());
        let config = || DocHostConfig {
            device_id: "here".into(),
            default_harness: HarnessId::Mock,
            edge: None,
        };
        let host = DocHost::new(store.clone(), config());
        let handle = host.open("long").unwrap();
        assert!(
            !handle
                .write_provider_switch(
                    (HarnessId::Codex, "Codex"),
                    (HarnessId::ClaudeCode, "Claude"),
                    1
                )
                .unwrap(),
            "an empty chat gets no seam"
        );
        for m in 0..300 {
            handle
                .write_user_message(&format!("m{m}"), "words", m)
                .unwrap();
            if m % 3 == 2 && m < 299 {
                handle
                    .doc()
                    .push_message(&SessionMessageEntry {
                        id: format!("a{m}"),
                        role: MessageRole::Assistant,
                        parts: vec![MessagePart::Text {
                            id: "t0".into(),
                            text: "reply".into(),
                        }],
                        created_at: m,
                        device_id: "here".into(),
                        status: Some(MessageStatus::Complete),
                        continuation_of: None,
                        duration_ms: None,
                        by_agent: false,
                    })
                    .unwrap();
            }
        }
        // Four messages wait for a reply: the switch's seam goes above all.
        handle.write_user_message("waiting", "words", 400).unwrap();
        handle.doc().set_keep_read_cache(false);
        let reads = handle.doc().entries_read();
        let count = |id: &str| {
            handle
                .doc()
                .read_entries_whole()
                .unwrap()
                .iter()
                .filter(|e| e.id == id)
                .count()
        };
        // Sent again (a re-executed command, an echo): one entry.
        handle.write_user_message("m7", "again", 999).unwrap();
        handle.write_user_message("waiting", "again", 999).unwrap();
        assert_eq!(
            latest_switch_in(handle.doc()).unwrap(),
            None,
            "never switched"
        );
        assert!(
            handle
                .write_provider_switch(
                    (HarnessId::Codex, "Codex"),
                    (HarnessId::ClaudeCode, "Claude"),
                    500
                )
                .unwrap()
        );
        assert!(
            !handle
                .write_provider_switch(
                    (HarnessId::Codex, "Codex"),
                    (HarnessId::ClaudeCode, "Claude"),
                    501
                )
                .unwrap(),
            "a retried dispatch writes no second seam"
        );
        assert_eq!(
            handle.doc().entries_read(),
            reads,
            "no entry read through the transcript read"
        );
        assert_eq!(count("m7"), 1);
        assert_eq!(count("waiting"), 1);
        let whole = handle.doc().read_entries_whole().unwrap();
        let tail: Vec<&str> = whole
            .iter()
            .rev()
            .take(6)
            .rev()
            .map(|e| e.id.as_str())
            .collect();
        assert_eq!(
            tail,
            ["a296", "switch:500", "m297", "m298", "m299", "waiting"],
            "the seam above the unanswered"
        );
        assert_eq!(
            latest_switch_in(handle.doc()).unwrap(),
            Some(Some(HarnessId::ClaudeCode))
        );
        assert_eq!(
            latest_switch_in(handle.doc()).unwrap(),
            latest_switch(&whole)
        );
        assert_eq!(
            handle.doc().last_non_user_entry_id().unwrap().as_deref(),
            Some("switch:500")
        );
        drop(handle);
        host.shutdown_workers().await;
        drop(host);

        // After a restart, the same chat from disk: the same answers.
        let host = DocHost::new(store, config());
        let handle = host.open("long").unwrap();
        handle.doc().set_keep_read_cache(false);
        let reads = handle.doc().entries_read();
        let before = handle.doc().read_entries_whole().unwrap().len();
        handle.write_user_message("m0", "again", 999).unwrap();
        handle.write_user_message("waiting", "again", 999).unwrap();
        assert!(
            !handle
                .write_provider_switch(
                    (HarnessId::Codex, "Codex"),
                    (HarnessId::ClaudeCode, "Claude"),
                    600
                )
                .unwrap()
        );
        assert_eq!(
            handle.doc().read_entries_whole().unwrap().len(),
            before,
            "nothing written twice"
        );
        handle
            .write_user_message("after-restart", "new", 1000)
            .unwrap();
        assert_eq!(handle.doc().read_entries_whole().unwrap().len(), before + 1);
        assert_eq!(handle.doc().entries_read(), reads);
        drop(handle);
        host.shutdown_workers().await;
    }

    /// The turn-end flush passes over a chat only when a drain there would
    /// find nothing: a queued row, or a queue's turn whose end is still to
    /// be read, makes it drain.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_chat_with_nothing_queued_is_passed_over_by_the_turn_end_flush() {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(DocsStore::open(dir.path()).unwrap());
        let host = DocHost::new(
            store,
            DocHostConfig { device_id: "here".into(), default_harness: HarnessId::Mock, edge: None },
        );
        let handle = host.open("quiet").unwrap();
        assert!(handle.queue_idle(), "nothing queued, no queue turn");
        handle.doc.push_queued(&QueuedMessage::new("q1", "next", "someone")).unwrap();
        assert!(!handle.queue_idle(), "a queued row is something to send");
        assert!(handle.doc.take_queued("q1").unwrap().is_some());
        assert!(handle.queue_idle());
        handle.queue_turn_since.store(now_ms(), Ordering::Release);
        assert!(!handle.queue_idle(), "the end of the queue's own turn is still to be read");
        handle.queue_turn_since.store(0, Ordering::Release);
        handle.queue_frozen_by_recovery.store(true, Ordering::Release);
        assert!(!handle.queue_idle(), "a recovery freeze is still to be lifted");
        drop(handle);
        host.shutdown_workers().await;
    }

    /// A warm set the LRU cannot shrink (every doc held, as by a run each)
    /// costs one estimate per doc a pass, not one sum per doc it walks past;
    /// once the docs are let go, a pass still closes them down to the cap.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_eviction_pass_over_a_held_warm_set_reads_each_doc_once() {
        let _budget_guard = SYNC_TEST_LOCK.lock().await;
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(DocsStore::open(dir.path()).unwrap());
        let host = DocHost::new(
            store,
            DocHostConfig { device_id: "here".into(), default_harness: HarnessId::Mock, edge: None },
        );
        let warm = 4 * WARM_DOC_CAP;
        let held: Vec<_> = (0..warm).map(|i| host.open(&format!("held-{i}")).unwrap()).collect();
        RESIDENT_ESTIMATES.with(|n| n.set(0));
        assert!(host.evict_over_budget(), "every doc is held: still over the cap");
        let reads = RESIDENT_ESTIMATES.with(|n| n.get());
        assert_eq!(lock(&host.inner.handles).len(), warm, "nothing held is closed");
        assert_eq!(reads, 2 * warm, "one read of each doc to start and one to answer, got {reads}");
        drop(held);
        // (A chat's own task may hold its handle for a moment yet.)
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            while host.evict_over_budget() {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("let go, the warm set goes back under the cap");
        assert_eq!(lock(&host.inner.handles).len(), WARM_DOC_CAP);
        host.shutdown_workers().await;
    }

    /// Wave L2b: the malloc pressure-relief gate fires only for a bulk pass
    /// (enough docs or enough bytes) and at most once per cooldown.
    #[test]
    fn malloc_relief_needs_a_bulk_pass_and_respects_the_cooldown() {
        let t0 = std::time::Instant::now();
        let mut gate = MallocRelief::default();
        assert!(!gate.should_relieve(0, 0, t0), "nothing closed");
        assert!(!gate.should_relieve(RELIEF_MIN_EVICTED_DOCS - 1, RELIEF_MIN_EVICTED_BYTES - 1, t0), "below both thresholds");
        assert!(gate.last.is_none(), "a pass under the threshold starts no cooldown");
        assert!(gate.should_relieve(RELIEF_MIN_EVICTED_DOCS, 0, t0), "enough docs");
        assert!(!gate.should_relieve(RELIEF_MIN_EVICTED_DOCS * 10, usize::MAX, t0), "same instant: cooling down");
        let almost = t0 + RELIEF_COOLDOWN - std::time::Duration::from_millis(1);
        assert!(!gate.should_relieve(RELIEF_MIN_EVICTED_DOCS, 0, almost), "one ms short of the cooldown");
        let after = t0 + RELIEF_COOLDOWN;
        assert!(gate.should_relieve(1, RELIEF_MIN_EVICTED_BYTES, after), "enough bytes, cooldown over");
        assert_eq!(gate.last, Some(after), "the cooldown restarts from the relief");
        // A clock read earlier than the last relief never panics or relieves.
        assert!(!gate.should_relieve(RELIEF_MIN_EVICTED_DOCS, 0, t0));
        let mut bytes_only = MallocRelief::default();
        assert!(bytes_only.should_relieve(1, RELIEF_MIN_EVICTED_BYTES, t0), "one big doc is a bulk pass");
    }

    /// A pass that closes a bulk of docs asks for one relief; the next bulk
    /// pass inside the cooldown does not, and a pass that closes nothing
    /// never does.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_bulk_eviction_pass_asks_for_one_malloc_relief_per_cooldown() {
        let _budget_guard = SYNC_TEST_LOCK.lock().await;
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(DocsStore::open(dir.path()).unwrap());
        let host = DocHost::new(
            store,
            DocHostConfig { device_id: "here".into(), default_harness: HarnessId::Mock, edge: None },
        );
        assert!(!host.evict_over_budget(), "empty: under budget");
        assert!(lock(&host.inner.eviction_passes).is_empty(), "nothing closed, nothing recorded");
        // Background passes (each open asks for one) may split the close,
        // so the test reads every pass rather than assuming one. A pass
        // records itself only after its last doc left `handles`, so a warm
        // set back under the cap may have a record still to come: settled
        // means `closed` docs are on record, too.
        let extra = 5 * RELIEF_MIN_EVICTED_DOCS;
        async fn settle(host: &DocHost, prefix: &str, count: usize, closed: usize) {
            let recorded = || lock(&host.inner.eviction_passes).iter().map(|p| p.0).sum::<usize>();
            let opened: Vec<_> = (0..count).map(|i| host.open(&format!("{prefix}-{i}")).unwrap()).collect();
            drop(opened);
            tokio::time::timeout(std::time::Duration::from_secs(5), async {
                while host.evict_over_budget()
                    || lock(&host.inner.handles).len() > WARM_DOC_CAP
                    || recorded() < closed
                {
                    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                }
            })
            .await
            .expect("let go, the warm set goes back under the cap and every close is recorded");
        }
        settle(&host, "bulk", WARM_DOC_CAP + extra, extra).await;
        let first = lock(&host.inner.eviction_passes).clone();
        assert_eq!(first.iter().map(|p| p.0).sum::<usize>(), extra, "every doc over the cap closed: {first:?}");
        let bulk_passes = first.iter().filter(|p| p.0 >= RELIEF_MIN_EVICTED_DOCS).count();
        assert!(bulk_passes >= 1, "{extra} docs let go at once close in a bulk pass: {first:?}");
        let relieved: Vec<_> = first.iter().filter(|p| p.2).collect();
        assert_eq!(relieved.len(), 1, "one relief per cooldown: {first:?}");
        assert!(
            relieved[0].0 >= RELIEF_MIN_EVICTED_DOCS || relieved[0].1 >= RELIEF_MIN_EVICTED_BYTES,
            "only a bulk pass relieves: {first:?}"
        );
        assert!(lock(&host.inner.malloc_relief).last.is_some());
        // A second bulk inside the cooldown closes docs but asks nothing.
        // (The first bulk's warm survivors are the oldest now: they close too.)
        settle(&host, "again", WARM_DOC_CAP + extra, 2 * extra + WARM_DOC_CAP).await;
        let all = lock(&host.inner.eviction_passes).clone();
        assert_eq!(
            all.iter().map(|p| p.0).sum::<usize>(),
            2 * extra + WARM_DOC_CAP,
            "the second bulk closes too: {all:?}"
        );
        assert_eq!(all.iter().filter(|p| p.2).count(), 1, "inside the cooldown: no second relief: {all:?}");
        host.shutdown_workers().await;
    }

    /// A chat leaving the engine's cache takes its doc with it, read cache
    /// and all: what `read_entries` keeps lives in the doc, not beside it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_evicted_chat_frees_its_doc_and_read_cache() {
        let _budget_guard = SYNC_TEST_LOCK.lock().await;
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(DocsStore::open(dir.path()).unwrap());
        let host = DocHost::new(
            store,
            DocHostConfig { device_id: "here".into(), default_harness: HarnessId::Mock, edge: None },
        );
        let handle = host.open("big").unwrap();
        for i in 0..200 {
            handle.write_user_message(&format!("m{i}"), "words", i).unwrap();
        }
        // Watched and read, as a chat looked at, then let go.
        let watch = handle.watch_messages();
        assert_eq!(handle.doc().read_entries().unwrap().len(), 200);
        assert_eq!(handle.doc().entries_cached(), 200);
        drop(watch);
        // A change while nobody watches lets the read cache go.
        handle.write_user_message("unwatched", "words", 999).unwrap();
        handle.publish_messages_if_watched();
        assert_eq!(handle.doc().entries_cached(), 0, "an unwatched chat keeps no second copy");
        let doc = Arc::downgrade(&handle.doc_arc());
        drop(handle);
        for i in 0..WARM_DOC_CAP {
            host.open(&format!("other-{i}")).unwrap();
        }
        host.open("overflow").unwrap();
        // `big` is the oldest, so the first a pass looks at, but its own task
        // may hold it a moment yet (201 writes to publish and drain), and a
        // pass passes over a held doc: it closes the next oldest instead and
        // the set is back at its cap. One more doc (the newest) puts it over
        // again for the next pass. Waited for, as a loaded parallel run took
        // past 5 s.
        tokio::time::timeout(std::time::Duration::from_secs(30), async {
            for extra in 0.. {
                host.evict_over_budget();
                let big_warm = lock(&host.inner.handles).contains_key("big");
                if !big_warm && doc.upgrade().is_none() {
                    break;
                }
                if big_warm && lock(&host.inner.handles).len() <= WARM_DOC_CAP {
                    drop(host.open(&format!("extra-{extra}")).unwrap());
                }
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("the evicted chat's doc (and its read cache) is freed");
        host.shutdown_workers().await;
    }

    /// A pass that waits on the hold in `opening` of the chat it is about
    /// to close (a slow cold open of that chat) waits on the blocking pool:
    /// however many chats' quiesce ticks and opens ask for one meanwhile,
    /// the async workers stay free for everything else (the node's link,
    /// its jobs), one runner takes every ask, and once that chat is let go
    /// the warm set goes back under its cap. (Passes themselves follow one
    /// another under `evicting`; no open waits on that.) Before, each ask
    /// ran the pass on the worker that asked, and two asks parked both of
    /// this runtime's workers.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn eviction_asks_never_park_async_workers_behind_opening() {
        let _budget_guard = SYNC_TEST_LOCK.lock().await;
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(DocsStore::open(dir.path()).unwrap());
        let host = DocHost::new(
            store,
            DocHostConfig { device_id: "here".into(), default_harness: HarnessId::Mock, edge: None },
        );
        let warm = WARM_DOC_CAP + 6;
        let held: Vec<_> = (0..warm).map(|i| host.open(&format!("doc-{i}")).unwrap()).collect();
        let settled = |host: &DocHost| host.inner.eviction.load(Ordering::Acquire) == EVICT_IDLE;
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            while !settled(&host) {
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("the passes the opens asked for end: every doc is held");
        // Something else holds the oldest doc's chat in `opening`, as a slow
        // cold open of it does: the pass, which closes the oldest first,
        // waits on it before it closes anything.
        held[0].last_access.store(0, Ordering::Relaxed);
        let (holding_tx, holding_rx) = std::sync::mpsc::channel::<()>();
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let holder = {
            let host = host.clone();
            std::thread::spawn(move || {
                let _opening = host.inner.opening.hold("doc-0");
                holding_tx.send(()).unwrap();
                let _ = release_rx.recv();
            })
        };
        holding_rx.recv().unwrap();
        // Let go, the docs can close: over the cap, a pass has work to do.
        drop(held);
        let runners = host.inner.eviction_runners.load(Ordering::Relaxed);
        // Many chats' quiesce ticks at once, each asking for a pass.
        let asks: Vec<_> = (0..64)
            .map(|_| {
                let host = host.clone();
                tokio::spawn(async move { host.request_eviction() })
            })
            .collect();
        for ask in asks {
            tokio::time::timeout(std::time::Duration::from_secs(1), ask)
                .await
                .expect("an ask returns at once, never waiting on `opening`")
                .unwrap();
        }
        // Unrelated work on the same workers goes on at once.
        let started = std::time::Instant::now();
        for _ in 0..8 {
            tokio::time::timeout(std::time::Duration::from_millis(500), tokio::spawn(async {}))
                .await
                .expect("an async worker is free while a pass waits on `opening`")
                .unwrap();
        }
        assert!(
            started.elapsed() < std::time::Duration::from_millis(500),
            "unrelated tasks waited {:?}",
            started.elapsed()
        );
        // (A chat's own quiesce tick may have started the one runner
        // just before `runners` was read.)
        assert!(
            host.inner.eviction_runners.load(Ordering::Relaxed) - runners <= 1,
            "every ask is taken by one runner"
        );
        assert_ne!(host.inner.eviction.load(Ordering::Acquire), EVICT_IDLE, "the runner waits on `opening`, off the workers");
        assert!(lock(&host.inner.handles).len() > WARM_DOC_CAP, "nothing closed while `opening` is held");
        release_tx.send(()).unwrap();
        holder.join().unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            while lock(&host.inner.handles).len() > WARM_DOC_CAP || !settled(&host) {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("once `opening` is let go, the runner closes the warm set down to its cap");
        host.shutdown_workers().await;
    }

    /// A doc changed between the pending-commands read (done outside the
    /// map's lock) and its removal is not closed on that read: the change
    /// may be a command the executor now owes. The pass goes on to the next
    /// doc by age instead. The same pass with no change closes the oldest.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_doc_changed_since_its_ledger_read_is_not_evicted_on_it() {
        let _budget_guard = SYNC_TEST_LOCK.lock().await;
        for change in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let store = Arc::new(DocsStore::open(dir.path()).unwrap());
            let host = DocHost::new(
                store,
                DocHostConfig { device_id: "here".into(), default_harness: HarnessId::Mock, edge: None },
            );
            // One doc over the cap, all held while they open: the passes
            // the opens ask for close nothing.
            let held: Vec<_> = (0..=WARM_DOC_CAP).map(|i| host.open(&format!("doc-{i}")).unwrap()).collect();
            tokio::time::timeout(std::time::Duration::from_secs(5), async {
                while host.inner.eviction.load(Ordering::Acquire) != EVICT_IDLE {
                    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                }
            })
            .await
            .expect("the passes the opens asked for end");
            // `doc-0` is the oldest, so the first candidate; the rest by
            // their number.
            for (i, handle) in held.iter().enumerate() {
                handle.last_access.store(i as i64, Ordering::Relaxed);
            }
            let written = Arc::new(AtomicBool::new(false));
            if change {
                let written = written.clone();
                *lock(&host.inner.after_ledger_read) = Some(Box::new(move |candidate: &Arc<ChatDocHandle>| {
                    if candidate.chat_id != "doc-0" || written.swap(true, Ordering::AcqRel) {
                        return;
                    }
                    let version = *candidate.changes.borrow();
                    candidate.write_user_message("m", "words", 1).unwrap();
                    let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
                    while *candidate.changes.borrow() == version {
                        assert!(std::time::Instant::now() < until, "a write moves the doc's change count");
                        std::thread::sleep(std::time::Duration::from_millis(2));
                    }
                }));
            }
            drop(held);
            // Each doc's own task (its first command and queue drains) may
            // hold its handle a moment yet, and a pass passes over a held
            // doc: under a loaded parallel run the first pass found `doc-0`
            // held and closed `doc-1` instead, the hook never seeing `doc-0`.
            // Passes until one looks at `doc-0`; one that closed another doc
            // first gets one more (the newest, so the last by age) to put the
            // set over its cap again. As in the sibling tests.
            let looked_at = |handles: &HashMap<String, Arc<ChatDocHandle>>| {
                if change { written.load(Ordering::Acquire) } else { !handles.contains_key("doc-0") }
            };
            let retried = tokio::time::timeout(std::time::Duration::from_secs(30), async {
                for extra in 0.. {
                    let pass = host.clone();
                    let still_over = tokio::task::spawn_blocking(move || pass.evict_over_budget()).await.unwrap();
                    let (looked, at_cap) = {
                        let handles = lock(&host.inner.handles);
                        (looked_at(&handles), handles.len() <= WARM_DOC_CAP)
                    };
                    if looked {
                        assert!(!still_over, "one doc closed brings the set to its cap");
                        return extra;
                    }
                    if at_cap {
                        drop(host.open(&format!("extra-{extra}")).unwrap());
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                }
                unreachable!()
            })
            .await
            .expect("a pass came to look at doc-0");
            {
                let handles = lock(&host.inner.handles);
                assert_eq!(handles.len(), WARM_DOC_CAP);
                if change {
                    assert!(written.load(Ordering::Acquire), "the hook changed the candidate mid-pass");
                    // Another doc closed instead (the set is at its cap):
                    // the next oldest its task did not hold.
                    assert!(handles.contains_key("doc-0"), "the doc changed since its ledger read stays");
                } else {
                    assert!(!handles.contains_key("doc-0"), "unchanged, the oldest closes");
                    if retried == 0 {
                        assert!(handles.contains_key("doc-1"));
                    }
                }
            }
            *lock(&host.inner.after_ledger_read) = None;
            host.shutdown_workers().await;
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn lru_eviction_replays_unacknowledged_updates_after_reopen() {
        let _budget_guard = SYNC_TEST_LOCK.lock().await;
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(DocsStore::open(dir.path()).unwrap());
        let host = DocHost::new(
            store.clone(),
            DocHostConfig {
                device_id: "writer".into(),
                default_harness: HarnessId::Codex,
                edge: Some(EdgeConfig::with_static_token("http://127.0.0.1:1", "test")),
            },
        );
        let handle = host.open("evicted").unwrap();
        handle
            .doc
            .doc()
            .get_text("body")
            .insert(0, "unacknowledged cleanup")
            .unwrap();
        handle.doc.doc().commit();
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            while lock(&handle.chat2).is_none() {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        assert!(lock(&handle.chat2).as_ref().unwrap().stats().pending_pushes > 0);
        for i in 0..WARM_DOC_CAP {
            host.open(&format!("other-{i}")).unwrap();
        }

        // The queued batch is sync work: left running, the dispatcher admits
        // "evicted" again on its next pass, and a doc with a sync under way
        // is never evicted. No more admissions, and the pass that may have
        // looked before that has ended once another starts.
        host.inner.edge_disconnected.store(true, Ordering::Release);
        let seen = host.inner.scheduler_passes.load(Ordering::Relaxed);
        tokio::time::timeout(std::time::Duration::from_secs(30), async {
            while host.inner.scheduler_passes.load(Ordering::Relaxed) == seen {
                host.kick_sync();
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("the dispatcher runs another pass");
        host.stop_sync(&handle).await;
        // A save of the doc under way holds it a moment.
        tokio::time::timeout(std::time::Duration::from_secs(30), async {
            while host.pinned(&handle) {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("durably queued ops need not retain the whole doc in memory");
        drop(handle);
        host.open("overflow").unwrap();
        // The doc's own task may hold its handle a moment too, and a pass
        // closes the next oldest instead: passes until "evicted" goes, each
        // with one doc more than the cap (as in the sibling test above).
        tokio::time::timeout(std::time::Duration::from_secs(30), async {
            for extra in 0.. {
                let pass = host.clone();
                tokio::task::spawn_blocking(move || pass.evict_over_budget()).await.unwrap();
                let at_cap = {
                    let handles = lock(&host.inner.handles);
                    if !handles.contains_key("evicted") {
                        return;
                    }
                    handles.len() <= WARM_DOC_CAP
                };
                if at_cap {
                    drop(host.open(&format!("extra-{extra}")).unwrap());
                }
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("a doc with only durably queued ops is evicted");
        let before = store.pending_chat_updates("evicted").unwrap();
        let reopened = host.open("evicted").unwrap();
        assert_eq!(
            reopened.doc.doc().get_text("body").to_string(),
            "unacknowledged cleanup"
        );
        assert_eq!(store.pending_chat_updates("evicted").unwrap(), before);
        drop(reopened);
        host.shutdown_workers().await;
    }

    /// `opening` is per chat: while one chat is held (its cold load, or
    /// its retiring handle's final flush), another chat opens cold at
    /// once, and a cold open of the held chat waits until it is let go.
    /// Nothing is left in the set once every hold is let go.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn opening_one_chat_never_waits_on_another_chats_hold() {
        let _budget_guard = SYNC_TEST_LOCK.lock().await;
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(DocsStore::open(dir.path()).unwrap());
        let host = DocHost::new(
            store,
            DocHostConfig { device_id: "here".into(), default_harness: HarnessId::Mock, edge: None },
        );
        let runtime = tokio::runtime::Handle::current();
        // A cold open on a thread of its own, as a blocking caller does.
        let open_on_a_thread = |chat: &'static str| {
            let (tx, rx) = std::sync::mpsc::channel();
            let (host, runtime) = (host.clone(), runtime.clone());
            let thread = std::thread::spawn(move || {
                let _runtime = runtime.enter();
                let _ = tx.send(host.open_local(chat).map(|h| h.chat_id.clone()));
            });
            (rx, thread)
        };
        // What an open is given before it counts as waiting on a hold: a
        // cold open took past 5 s under a loaded parallel run. Only the
        // negative check below (300 ms) is timed tightly.
        let wait = std::time::Duration::from_secs(30);
        let (holding_tx, holding_rx) = std::sync::mpsc::channel::<()>();
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let holder = {
            let host = host.clone();
            std::thread::spawn(move || {
                let _held = host.inner.opening.hold("chat-a");
                holding_tx.send(()).unwrap();
                let _ = release_rx.recv();
            })
        };
        holding_rx.recv().unwrap();
        assert!(host.inner.opening.held("chat-a"));

        // Another chat: opened cold at once, chat-a's hold notwithstanding.
        let (b, b_thread) = open_on_a_thread("chat-b");
        let opened = b.recv_timeout(wait).expect("chat-b opens while chat-a is held");
        assert_eq!(opened.unwrap(), "chat-b");
        b_thread.join().unwrap();
        assert!(!host.inner.opening.held("chat-b"), "let go once opened");

        // The held chat itself: its cold open waits for the hold.
        let (a, a_thread) = open_on_a_thread("chat-a");
        assert!(
            a.recv_timeout(std::time::Duration::from_millis(300)).is_err(),
            "chat-a's cold open waits while chat-a is held"
        );
        assert!(!lock(&host.inner.handles).contains_key("chat-a"));
        release_tx.send(()).unwrap();
        holder.join().unwrap();
        let opened = a.recv_timeout(wait).expect("chat-a opens once let go");
        assert_eq!(opened.unwrap(), "chat-a");
        a_thread.join().unwrap();
        assert!(lock(&host.inner.opening.chats).is_empty(), "no chat stays in the set");
        host.shutdown_workers().await;
    }

    /// An eviction holds only the chat it closes, from just before its
    /// removal through its final flush: another chat opens cold meanwhile,
    /// and a reopen of the closed chat finds what its final flush wrote.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_eviction_holds_only_the_chat_it_closes_through_its_flush() {
        let _budget_guard = SYNC_TEST_LOCK.lock().await;
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(DocsStore::open(dir.path()).unwrap());
        let host = DocHost::new(
            store,
            DocHostConfig { device_id: "here".into(), default_harness: HarnessId::Mock, edge: None },
        );
        let held: Vec<_> = (0..=WARM_DOC_CAP).map(|i| host.open(&format!("doc-{i}")).unwrap()).collect();
        // Each doc written to, so the closed one's final flush is what its
        // reopen reads (whichever closes: a write may touch a doc). So are
        // the docs opened below: a later pass may close one of those.
        let write = |handle: &ChatDocHandle| {
            handle.doc.doc().get_text("body").insert(0, &format!("flushed {}", handle.chat_id)).unwrap();
            handle.doc.doc().commit();
        };
        for handle in &held {
            write(handle);
        }
        tokio::time::timeout(std::time::Duration::from_secs(30), async {
            while host.inner.eviction.load(Ordering::Acquire) != EVICT_IDLE {
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("the passes the opens asked for end");
        // Once a pass holds the chat it is about to close, another chat
        // opens cold, on a thread of its own, before the pass goes on: a new
        // chat each time, as the last one may be warm still, or the candidate.
        let closing: Arc<Mutex<Option<(String, bool, bool)>>> = Arc::default();
        {
            let (host_in_hook, closing) = (host.clone(), closing.clone());
            let runtime = tokio::runtime::Handle::current();
            let others = AtomicUsize::new(0);
            *lock(&host.inner.holding_to_close) = Some(Box::new(move |candidate: &Arc<ChatDocHandle>| {
                if lock(&closing).is_some() {
                    return;
                }
                let held_now = host_in_hook.inner.opening.held(&candidate.chat_id);
                let (host, runtime) = (host_in_hook.clone(), runtime.clone());
                let other = format!("other-{}", others.fetch_add(1, Ordering::Relaxed));
                let (tx, rx) = std::sync::mpsc::channel();
                std::thread::spawn(move || {
                    let _runtime = runtime.enter();
                    let _ = tx.send(host.open_local(&other).map(|handle| write(&handle)).is_ok());
                });
                // Under the outer 30 s: a blocked cold open fails as itself
                // (`other_opened`), not as no pass closing a doc.
                let opened = rx.recv_timeout(std::time::Duration::from_secs(20)) == Ok(true);
                *lock(&closing) = Some((candidate.chat_id.clone(), held_now, opened));
            }));
        }
        drop(held);
        // Each doc was just written, so its own task may hold its handle a
        // moment yet (publishing and draining the change), and a pass passes
        // over a held doc: one pass right away came to close none under a
        // loaded parallel run. Passes until one closes the doc it held.
        let (closed, held_now, other_opened) = tokio::time::timeout(std::time::Duration::from_secs(30), async {
            for extra in 0.. {
                let pass = host.clone();
                tokio::task::spawn_blocking(move || pass.evict_over_budget()).await.unwrap();
                let seen = lock(&closing).clone();
                if let Some(seen) = seen {
                    if !lock(&host.inner.handles).contains_key(&seen.0) {
                        return seen;
                    }
                    // Held again (its task took the change) between the look
                    // and the removal: the pass closed another doc instead and
                    // the set is at its cap. One more doc (the newest, so the
                    // last looked at) puts it over again for the next pass.
                    // What the hook saw still held while the pass did.
                    assert!(seen.1, "its chat held before its removal");
                    assert!(seen.2, "another chat opened while the pass held {}", seen.0);
                    *lock(&closing) = None;
                    write(&host.open(&format!("extra-{extra}")).unwrap());
                }
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
            unreachable!()
        })
        .await
        .expect("a pass came to close a doc");
        *lock(&host.inner.holding_to_close) = None;
        // The pass that closed it may be another than ours (the extra doc's
        // open asks for one): it may still be in its final flush, `closed`
        // held. Passes follow one another under `evicting`, so once that is
        // free the pass is done.
        let wait_evict = host.clone();
        tokio::task::spawn_blocking(move || drop(lock(&wait_evict.inner.evicting)))
            .await
            .unwrap();
        assert!(held_now, "its chat held before its removal");
        assert!(other_opened, "another chat opened while the pass held {closed}");
        assert!(!lock(&host.inner.handles).contains_key(&closed), "{closed} closed");
        assert!(!host.inner.opening.held(&closed), "let go after its flush");
        let reopened = host.open_local(&closed).unwrap();
        assert_eq!(reopened.doc.doc().get_text("body").to_string(), format!("flushed {closed}"), "the reopen reads its final flush");
        drop(reopened);
        host.shutdown_workers().await;
    }

    /// A cold reopen of the very chat an eviction closes, once its handle
    /// is out of the map and before its final flush, waits for that flush
    /// (the chat is still held in `opening`): it never loads what the disk
    /// had before the flush, and once the flush is let go it reads what the
    /// flush wrote, a change made after the doc left the map, which only
    /// that flush can have saved by then (never left to the debounce).
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_cold_reopen_of_the_chat_an_eviction_closes_waits_for_its_final_flush() {
        let _budget_guard = SYNC_TEST_LOCK.lock().await;
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(DocsStore::open(dir.path()).unwrap());
        let host = DocHost::new(
            store,
            DocHostConfig { device_id: "here".into(), default_harness: HarnessId::Mock, edge: None },
        );
        let held: Vec<_> = (0..=WARM_DOC_CAP).map(|i| host.open(&format!("doc-{i}")).unwrap()).collect();
        for handle in &held {
            handle.doc.doc().get_text("body").insert(0, &format!("flushed {}", handle.chat_id)).unwrap();
            handle.doc.doc().commit();
        }
        tokio::time::timeout(std::time::Duration::from_secs(30), async {
            while host.inner.eviction.load(Ordering::Acquire) != EVICT_IDLE {
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("the passes the opens asked for end");
        // The pass holds the closed doc's flush here: its last change, made
        // after it left the map, then a cold reopen of its chat on a thread
        // of its own, which must still be waiting once the flush goes on.
        type Reopen = (String, bool, bool, std::thread::JoinHandle<Option<String>>);
        let reopen: Arc<Mutex<Option<Reopen>>> = Arc::default();
        {
            let (host_in_hook, reopen) = (host.clone(), reopen.clone());
            let runtime = tokio::runtime::Handle::current();
            *lock(&host.inner.before_final_flush) = Some(Box::new(move |closing: &Arc<ChatDocHandle>| {
                if lock(&reopen).is_some() {
                    return;
                }
                let chat = closing.chat_id.clone();
                assert!(!lock(&host_in_hook.inner.handles).contains_key(&chat), "out of the map before its flush");
                closing.doc.doc().get_text("body").insert(0, "last words, ").unwrap();
                closing.doc.doc().commit();
                let held_now = host_in_hook.inner.opening.held(&chat);
                let (host, runtime, at) = (host_in_hook.clone(), runtime.clone(), chat.clone());
                let (tx, rx) = std::sync::mpsc::channel();
                let thread = std::thread::spawn(move || {
                    let _runtime = runtime.enter();
                    let read = host.open_local(&at).ok().map(|reopened| reopened.doc.doc().get_text("body").to_string());
                    let _ = tx.send(());
                    read
                });
                // Long past the moment a reopen that did not wait would have
                // loaded the chat from disk.
                let waited = rx.recv_timeout(std::time::Duration::from_millis(300)) == Err(std::sync::mpsc::RecvTimeoutError::Timeout);
                *lock(&reopen) = Some((chat, held_now, waited, thread));
            }));
        }
        drop(held);
        // As in `an_eviction_holds_only_the_chat_it_closes_through_its_flush`:
        // passes until one closes a doc (a just-written doc's own task may
        // hold its handle a moment yet, and a pass passes over it).
        tokio::time::timeout(std::time::Duration::from_secs(30), async {
            while lock(&reopen).is_none() {
                let pass = host.clone();
                tokio::task::spawn_blocking(move || pass.evict_over_budget()).await.unwrap();
                if lock(&reopen).is_none() {
                    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                }
            }
        })
        .await
        .expect("a pass came to flush a doc it closed");
        *lock(&host.inner.before_final_flush) = None;
        let (closed, held_now, waited, thread) = lock(&reopen).take().unwrap();
        assert!(held_now, "{closed} held in `opening` until its flush");
        assert!(waited, "the cold reopen of {closed} waited for its final flush");
        let read = tokio::task::spawn_blocking(move || thread.join().unwrap()).await.unwrap();
        assert_eq!(read, Some(format!("last words, flushed {closed}")), "the reopen read what the final flush wrote");
        // The reopen asked for a pass of its own, which may hold the next
        // chat it closes for a moment, and so may a sync tick's own pass
        // (run beside the runner, not through it): once both are done, none
        // is held. Waited for, not looked at once the runner is idle (a
        // tick's pass still held one then under a loaded run).
        tokio::time::timeout(std::time::Duration::from_secs(30), async {
            while host.inner.eviction.load(Ordering::Acquire) != EVICT_IDLE
                || !lock(&host.inner.opening.chats).is_empty()
            {
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("no chat stays in the set");
        host.shutdown_workers().await;
    }

    /// The sync scheduler's last eviction pass of a tick sees docs idle
    /// that became so during the tick: the tick's own clones of every warm
    /// handle are let go before it, so they pin none of them (before, every
    /// warm doc had two strong references there and the pass closed none).
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_schedulers_last_pass_of_a_tick_closes_docs_idle_since_its_start() {
        let _budget_guard = SYNC_TEST_LOCK.lock().await;
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(DocsStore::open(dir.path()).unwrap());
        let host = DocHost::new(
            store,
            DocHostConfig {
                device_id: "here".into(),
                default_harness: HarnessId::Mock,
                edge: Some(EdgeConfig::with_static_token("http://127.0.0.1:1", "test")),
            },
        );
        let warm = WARM_DOC_CAP + 3;
        let held: Vec<_> = (0..warm).map(|i| host.open_local(&format!("doc-{i}")).unwrap()).collect();
        let settled = |host: &DocHost| host.inner.eviction.load(Ordering::Acquire) == EVICT_IDLE;
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            while !settled(&host) {
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("the passes the opens asked for end: every doc is held");
        assert_eq!(lock(&host.inner.handles).len(), warm, "nothing closed while held");
        // Just before a tick's last pass, the docs are let go (as a run
        // ends mid-tick); just after it, how many are warm is noted.
        let held = Arc::new(Mutex::new(Some(held)));
        let after: Arc<Mutex<Option<usize>>> = Arc::default();
        let done = Arc::new(tokio::sync::Notify::new());
        {
            let (held, after, done) = (held.clone(), after.clone(), done.clone());
            let let_go = AtomicBool::new(false);
            *lock(&host.inner.around_tick_eviction) = Some(Box::new(move |host: &DocHost, passed: bool| {
                if !passed {
                    if let Some(held) = lock(&held).take() {
                        drop(held);
                        let_go.store(true, Ordering::Release);
                    }
                } else if let_go.swap(false, Ordering::AcqRel) {
                    *lock(&after) = Some(lock(&host.inner.handles).len());
                    done.notify_one();
                }
            }));
        }
        host.kick_sync();
        tokio::time::timeout(std::time::Duration::from_secs(10), done.notified())
            .await
            .expect("a scheduler tick runs its last pass");
        let warm_after = lock(&after).expect("noted");
        assert!(
            warm_after <= WARM_DOC_CAP,
            "the tick's last pass closed the warm set down to its cap: {warm_after} warm"
        );
        *lock(&host.inner.around_tick_eviction) = None;
        host.shutdown_workers().await;
    }
}

#[cfg(test)]
#[path = "doc_host_sync_tests.rs"]
mod sync_lifecycle_tests;

#[path = "doc_host_delivery.rs"]
mod remote_delivery;

#[path = "doc_host_attachments.rs"]
mod attachment_store;

#[cfg(test)]
mod sent_message_tests {
    use super::*;

    fn pending_steer(id: &str, message: &str, only_if_running: bool) -> SessionCommandEntry {
        SessionCommandEntry {
            id: id.into(),
            payload: SessionCommandPayload::Steer {
                prompt: "go on".into(),
                prompt_prefix: None,
                message_id: Some(message.into()),
                only_if_running,
                keep_if_orphaned: only_if_running,
                non_preemptive: false,
                attachments: Vec::new(),
            },
            issued_by: "host".into(),
            issued_at: now_ms(),
            based_on: None,
            expires_at: None,
            status: SessionCommandStatus::Pending,
            resolution: None,
            by_agent: false,
        }
    }

    /// B67 follow-up Minor 2: a steer only for the running turn
    /// (`only_if_running`), still pending as the turn ends, is refused by
    /// that end rather than going on with it: it never holds the end back
    /// as a continuation (its completion, a parked wait). A steer that is
    /// not only for its turn, still on its way, does.
    #[tokio::test]
    async fn a_pending_steer_only_for_the_running_turn_never_continues_its_end() {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(DocsStore::open(dir.path()).unwrap());
        let host = DocHost::new(
            store,
            DocHostConfig {
                device_id: "host".into(),
                default_harness: HarnessId::Mock,
                edge: None,
            },
        );
        let handle = host.open_local("chat-turn-only-steer").unwrap();
        handle
            .doc
            .queue_command(&pending_steer("c-live", "m-live", true))
            .unwrap();
        assert!(
            !handle.continues_with_sent_message(),
            "a pending only-if-running steer is no continuation"
        );
        handle
            .doc
            .queue_command(&pending_steer("c-any", "m-any", false))
            .unwrap();
        assert!(
            handle.continues_with_sent_message(),
            "a pending steer for any turn, not yet in the transcript, is"
        );
        drop(handle);
        host.shutdown_workers().await;
    }

    /// A steer only for the running turn (`only_if_running`) that a Stop
    /// sent after it cancelled is refused, and never written: a hub's
    /// durable steer sees it never ran. One for any turn is still the
    /// user's message, kept in the transcript unrun.
    #[tokio::test]
    async fn a_steer_only_for_the_running_turn_cancelled_by_a_stop_is_refused_unwritten() {
        let dir = tempfile::tempdir().unwrap();
        let docs = tempfile::tempdir().unwrap();
        let core = crate::EngineCore::assemble(
            dir.path(),
            Arc::new(crate::registry::HarnessRegistry::new()),
            HarnessId::Mock,
            None,
        )
        .unwrap();
        let store = Arc::new(DocsStore::open(docs.path()).unwrap());
        let host = DocHost::new(
            store,
            DocHostConfig {
                device_id: "host".into(),
                default_harness: HarnessId::Mock,
                edge: None,
            },
        );
        let handle = host.open_local("chat-stop-cancels-live-steer").unwrap();
        let live = pending_steer("c-live", "m-live", true);
        let any = pending_steer("c-any", "m-any", false);
        let stop = SessionCommandEntry {
            id: "c-stop".into(),
            payload: SessionCommandPayload::Interrupt {},
            ..pending_steer("c-stop", "m-stop", false)
        };
        for entry in [&live, &any, &stop] {
            handle.doc.queue_command(entry).unwrap();
        }
        // The Stop has acted, cancelling the sends before it: one that sends
        // the same message as another among them.
        for (command, message) in [("c-again", "m-live"), ("c-live", "m-live"), ("c-any", "m-any")] {
            core.sessions.cancel_sent_command(&handle.chat_id, command, message);
        }
        let marked = |command: &str| core.sessions.cancelled_with_command(&handle.chat_id, command).is_some();
        *lock(&handle.stopped_by) = Some(stop.id.clone());
        let written = |id: &str| {
            handle
                .doc
                .read_entries()
                .unwrap()
                .iter()
                .filter(|e| e.id == id)
                .count()
        };
        let (status, why) = host.execute(&core.sessions, &handle, &live).await.unwrap();
        assert_eq!(status, SessionCommandStatus::Rejected, "refused: it never ran");
        assert_eq!(why.as_deref(), Some("cancelled by the Stop sent after it"));
        assert_eq!(written("m-live"), 0, "nothing written for it");
        assert!(!marked("c-live"), "refused, never dispatched: its mark was taken, not left to linger");
        assert!(marked("c-again"), "the other's is left for its own dispatch");
        let (status, _) = host.execute(&core.sessions, &handle, &any).await.unwrap();
        assert_eq!(status, SessionCommandStatus::Applied, "the user's message, cancelled");
        assert_eq!(written("m-any"), 1, "kept in the transcript, unrun");
        drop(handle);
        host.shutdown_workers().await;
        core.sessions.shutdown().await;
    }

    /// waves/active #51456 M2: a steer only for the running turn a Stop
    /// cancelled, refused on its way into the turn (none running; the Stop
    /// not yet acted on the host), never reaches a dispatch, which is what
    /// takes a cancelled send's mark: refused, its mark is taken all the
    /// same. Left, it would linger unpruned and drop the hub's later send
    /// of the message under the same id (one it carries into the next turn).
    #[tokio::test]
    async fn a_refused_steer_only_for_the_running_turn_leaves_no_cancelled_mark() {
        let dir = tempfile::tempdir().unwrap();
        let docs = tempfile::tempdir().unwrap();
        let core = crate::EngineCore::assemble(
            dir.path(),
            Arc::new(crate::registry::HarnessRegistry::new()),
            HarnessId::Mock,
            None,
        )
        .unwrap();
        let store = Arc::new(DocsStore::open(docs.path()).unwrap());
        let host = DocHost::new(
            store,
            DocHostConfig {
                device_id: "host".into(),
                default_harness: HarnessId::Mock,
                edge: None,
            },
        );
        let handle = host.open_local("chat-refused-steer-mark").unwrap();
        let live = pending_steer("c-live", "m-live", true);
        handle.doc.queue_command(&live).unwrap();
        for (command, message) in [("c-again", "m-live"), ("c-live", "m-live"), ("c-other", "m-other")] {
            core.sessions.cancel_sent_command(&handle.chat_id, command, message);
        }
        let marked = |command: &str| core.sessions.cancelled_with_command(&handle.chat_id, command).is_some();
        let (status, why) = host.execute(&core.sessions, &handle, &live).await.unwrap();
        assert_eq!(status, SessionCommandStatus::Rejected);
        assert_eq!(
            why.as_deref(),
            Some("the turn it was sent into ended before it could be steered")
        );
        assert!(!marked("c-live"), "its mark was taken with the refusal");
        assert!(
            marked("c-again") && marked("c-other"),
            "another send's mark is left for its own dispatch, of the same message or not"
        );
        drop(handle);
        host.shutdown_workers().await;
        core.sessions.shutdown().await;
    }

    const CHAT: &str = "chat-stop-crossing";

    /// Keeps every prompt it is run with. One that says `hold` works until it
    /// is stopped, any other is done at once. It takes no steers, so what is
    /// sent meanwhile is held for the turn's end; one that `dies` takes them,
    /// reads none, and goes down under its turn as it is told to. One that takes
    /// them `between_turns` does so at a turn's end alone.
    struct Told {
        prompts: Arc<Mutex<Vec<String>>>,
        folders: Arc<Mutex<Vec<String>>>,
        dies: Option<Arc<tokio::sync::Notify>>,
        between_turns: bool,
    }

    #[async_trait::async_trait]
    impl zeron_harness::Harness for Told {
        fn id(&self) -> HarnessId {
            HarnessId::Mock
        }
        fn display_name(&self) -> &str {
            "Told"
        }
        fn supports_steering(&self) -> bool {
            self.dies.is_some() || self.between_turns
        }
        fn steering_mode(&self) -> zeron_proto::SteeringMode {
            if self.dies.is_some() {
                zeron_proto::SteeringMode::StepBoundary
            } else {
                zeron_proto::SteeringMode::TurnBoundary
            }
        }
        fn reasoning_levels(&self) -> &[zeron_proto::ReasoningLevel] {
            &[]
        }
        async fn models(&self) -> Result<Vec<zeron_proto::Model>, zeron_harness::HarnessError> {
            Ok(Vec::new())
        }
        async fn run(
            &self,
            request: zeron_proto::RunRequest,
            controls: zeron_harness::RunControls,
        ) -> Result<
            futures::stream::BoxStream<'static, Result<zeron_proto::AgentEvent, zeron_harness::HarnessError>>,
            zeron_harness::HarnessError,
        > {
            use futures::StreamExt;
            let hold = request.prompt.contains("hold");
            let dies = self.dies.clone();
            lock(&self.folders).push(request.cwd);
            lock(&self.prompts).push(request.prompt);
            let working = futures::stream::iter([Ok(zeron_proto::AgentEvent::TextDelta { text: "on it".into() })]);
            let over = futures::stream::once(async move {
                // Whole: its mailbox is open for as long as the turn is.
                let controls = controls;
                let died = async {
                    match &dies {
                        Some(dies) => dies.notified().await,
                        None => std::future::pending().await,
                    }
                };
                let (status, error) = if hold {
                    tokio::select! {
                        () = controls.interrupt.cancelled() => (zeron_proto::DoneStatus::Interrupted, None),
                        () = died => (zeron_proto::DoneStatus::Errored, Some("it went down".to_owned())),
                    }
                } else {
                    (zeron_proto::DoneStatus::Completed, None)
                };
                Ok(zeron_proto::AgentEvent::Done { status, result: None, error, session_id: None })
            });
            Ok(working.chain(over).boxed())
        }
    }

    /// An engine whose one harness is [`Told`].
    struct Rig {
        core: crate::EngineCore,
        handle: Arc<ChatDocHandle>,
        told: Arc<Mutex<Vec<String>>>,
        folders: Arc<Mutex<Vec<String>>>,
        _dir: tempfile::TempDir,
    }

    impl Rig {
        fn new() -> Self {
            Self::on(CHAT, None)
        }

        fn on(chat: &str, dies: Option<Arc<tokio::sync::Notify>>) -> Self {
            Self::with(chat, dies, false)
        }

        fn with(chat: &str, dies: Option<Arc<tokio::sync::Notify>>, between_turns: bool) -> Self {
            let dir = tempfile::tempdir().unwrap();
            let (told, folders) = (Arc::new(Mutex::new(Vec::new())), Arc::new(Mutex::new(Vec::new())));
            let registry = crate::registry::HarnessRegistry::new();
            registry.register(Arc::new(Told { prompts: told.clone(), folders: folders.clone(), dies, between_turns }));
            let core = crate::EngineCore::assemble(dir.path(), Arc::new(registry), HarnessId::Mock, None).unwrap();
            let handle = core.doc_host.open(chat).unwrap();
            Self { core, handle, told, folders, _dir: dir }
        }

        fn host(&self) -> &DocHost {
            &self.core.doc_host
        }

        fn run(id: &str, message: &str, prompt: &str) -> SessionCommandEntry {
            let request = serde_json::json!({
                "prompt": prompt, "harness": "mock", "model": null, "reasoning": null, "cwd": "/tmp",
                "sandbox": "workspace-write", "autoApprove": true, "access": "supervised", "resume": null,
            });
            SessionCommandEntry {
                payload: SessionCommandPayload::Run {
                    request: serde_json::from_value(request).unwrap(),
                    message_id: message.into(),
                },
                ..pending_steer(id, message, false)
            }
        }

        fn steer(id: &str, message: &str, prompt: &str) -> SessionCommandEntry {
            SessionCommandEntry {
                payload: SessionCommandPayload::Steer {
                    prompt: prompt.into(),
                    prompt_prefix: None,
                    message_id: Some(message.into()),
                    only_if_running: false,
                    keep_if_orphaned: false,
                    non_preemptive: false,
                    attachments: Vec::new(),
                },
                ..pending_steer(id, message, false)
            }
        }

        fn send(&self, entry: &SessionCommandEntry) {
            self.handle.doc.queue_command(entry).unwrap();
        }

        /// A run or a steer.
        fn prompt(kind: &str, id: &str, message: &str, words: &str) -> SessionCommandEntry {
            match kind {
                "run" => Self::run(id, message, words),
                _ => Self::steer(id, message, words),
            }
        }

        /// A turn that works until it is stopped, and when it was sent: a
        /// while ago, for others to have been sent before it began.
        async fn works(&self) -> i64 {
            let sent = now_ms() - 3000;
            self.send(&SessionCommandEntry { issued_at: sent, ..Self::run("c-1", "m-1", "hold: first") });
            self.until("the turn runs", || {
                self.was_told("first") == 1 && self.core.sessions.turn_in_flight(&self.handle.chat_id)
            })
            .await;
            assert_eq!(self.resolved("c-1").await.0, SessionCommandStatus::Applied);
            sent
        }

        fn paused(&self) -> bool {
            self.handle.queue_paused.load(Ordering::Acquire)
        }

        /// A drain takes nothing from the queue, `row` and its words in it.
        async fn stays_frozen(&self, row: &str, what: &str) {
            self.host().drain_queue(&self.handle).await;
            assert!(self.paused() && self.queued(row), "{what}: still frozen: {}", self.state());
            assert_eq!(self.was_told("other"), 0, "{what}");
        }

        /// The next send someone makes runs, and the queue goes out after it.
        async fn a_new_send_thaws(&self, what: &str) {
            self.runs_again("m-3", "third").await;
            assert!(!self.paused(), "{what}: thawed");
            self.host().drain_queue(&self.handle).await;
            self.until(what, || self.was_told("other") == 1 && self.handle.doc.queue_is_empty()).await;
        }

        /// What the next command to have executed crosses with.
        fn as_the_next_executes(&self, then: impl Fn(&DocHost) + Send + Sync + 'static) {
            let (host, once) = (self.host().clone(), AtomicBool::new(false));
            *lock(&self.host().inner.cancel_seam) = Some(Arc::new(move |seam| {
                if seam == CancelSeam::Executed && !once.swap(true, Ordering::AcqRel) {
                    then(&host);
                }
            }));
        }

        /// For a seam, which can't await: back once the harness is told `words`.
        /// It is never steered, so a send that comes before then takes the
        /// place of their run, and they are not told at all. In place, as their
        /// run may be next on the seam's own worker, where no other takes it.
        fn once_told(&self, words: &'static str) -> impl Fn() + Send + Sync + 'static {
            let told = self.told.clone();
            move || {
                tokio::task::block_in_place(|| {
                    let by = std::time::Instant::now() + std::time::Duration::from_secs(30);
                    while !lock(&told).iter().any(|prompt| prompt.contains(words)) {
                        assert!(std::time::Instant::now() < by, "not told in time: {words}");
                        std::thread::sleep(std::time::Duration::from_millis(1));
                    }
                })
            }
        }

        /// How `id` was resolved, once it is.
        async fn resolved(&self, id: &str) -> (SessionCommandStatus, Option<String>) {
            let of = || self.handle.doc.read_commands().unwrap().into_iter().find(|c| c.id == id);
            self.until(id, || of().is_some_and(|c| c.status != SessionCommandStatus::Pending)).await;
            let c = of().unwrap();
            (c.status, c.resolution)
        }

        async fn until(&self, what: &str, is: impl Fn() -> bool) {
            let by = tokio::time::Instant::now() + std::time::Duration::from_secs(30);
            while !is() {
                assert!(tokio::time::Instant::now() < by, "not in time: {what}: {}", self.state());
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
        }

        /// Where everything sent is, for a test that waited in vain.
        fn state(&self) -> String {
            let rows: Vec<_> = self.handle.doc.read_queue().unwrap().into_iter().map(|row| (row.id, row.text)).collect();
            let commands = self.handle.doc.read_commands().unwrap();
            let commands: Vec<_> = commands.into_iter().map(|c| (c.id, c.status, c.resolution)).collect();
            format!(
                "told {:?}, queued {rows:?} (paused: {}), commands {commands:?}, shown {:?}, session {:?}",
                lock(&self.told),
                self.handle.queue_paused.load(Ordering::Acquire),
                self.users(),
                self.core.sessions.session_status(&self.handle.chat_id),
            )
        }

        /// The queue delivers nothing from here on: nor does the drain at the
        /// end of the turn before, which may have looked already.
        async fn pause(&self) {
            let _no_drain = self.handle.drain_lock.lock().await;
            self.handle.queue_paused.store(true, Ordering::Release);
        }

        fn marked(&self, command: &str) -> bool {
            self.core.sessions.cancelled_with_command(&self.handle.chat_id, command).is_some()
        }

        fn queued(&self, message: &str) -> bool {
            self.handle.doc.read_queue().unwrap().iter().any(|row| row.id == message)
        }

        fn key(&self, message: &str) -> QueuedRowKey {
            Self::key_in(&self.handle, message)
        }

        /// The key of the one row that waits under this id.
        fn key_in(handle: &ChatDocHandle, message: &str) -> QueuedRowKey {
            let rows = handle.doc.read_queue().unwrap();
            let mut under = rows.iter().filter(|row| row.id == message);
            let key = under.next().unwrap().key();
            assert!(under.next().is_none(), "two rows wait under {message}");
            key
        }

        fn agents(entry: SessionCommandEntry) -> SessionCommandEntry {
            SessionCommandEntry { by_agent: true, ..entry }
        }

        fn row(id: &str, text: &str, files: &[&str]) -> QueuedMessage {
            QueuedMessage {
                id: id.into(),
                text: text.into(),
                attachments: files.iter().map(|file| file.to_string()).collect(),
                hold_for_turn_end: false,
                issued_by: "device-b".into(),
                issued_at: now_ms(),
                edited_at: None,
                delivery_gate: None,
                by_agent: false,
            }
        }

        /// The row this host leaves of `entry` as it holds it for the turn's
        /// end ([`DocHost::hold_until_turn_end`]).
        fn held(&self, entry: &SessionCommandEntry) -> QueuedMessage {
            QueuedMessage {
                issued_by: self.host().inner.config.device_id.clone(),
                issued_at: entry.issued_at,
                by_agent: entry.by_agent,
                ..Self::row(entry.payload.message_id().unwrap(), &entry.payload.message_text().unwrap(), &[])
            }
        }

        /// The agent's `c-1` left its `m-1` in the paused queue, and nothing
        /// says so since a restart: no note, and no outcome. No command runs
        /// while what this gives back is held, nor does a drain find `c-1` cut
        /// short before [`Self::stop_first`].
        async fn left_before_a_restart(&self) -> tokio::sync::MutexGuard<'_, ()> {
            // (A run for the queue's rows to go by.)
            self.says("by row", "c-0", "m-0", "before").await;
            let held_back = self.handle.command_drain_lock.lock().await;
            self.pause().await;
            let first = Self::agents(Self::run("c-1", "m-1", "STOPPED"));
            lock(&self.host().inner.executing).insert("c-1".into());
            self.send(&first);
            self.handle.doc.push_queued(&self.held(&first)).unwrap();
            self.host().inner.store.mark_processed("c-1").unwrap();
            held_back
        }

        /// A Stop finds `c-1` still pending, and no longer executing by the
        /// time it looks whether to mark it. It may be found cut short then.
        fn stop_first(&self, cut_short: bool) {
            let host = self.host().clone();
            *lock(&self.host().inner.cancel_seam) = Some(Arc::new(move |seam| {
                if seam == CancelSeam::FoundPending {
                    lock(&host.inner.executing).remove("c-1");
                }
            }));
            assert!(self.host().cancel_pending_prompt(CHAT, "c-1", "m-1").unwrap(), "still pending");
            if cut_short {
                self.host().resolve_command(&self.handle, "c-1", SessionCommandStatus::Rejected, Some(CUT_SHORT));
            }
        }

        /// `c-1` is known to have left its row after all.
        fn note_first(&self) {
            let by = LeftBy { command: "c-1".into(), row: self.key("m-1") };
            lock(&self.handle.left_rows).insert("m-1".into(), vec![by]);
        }

        /// The rows under `m-1` are parted, `c-1` over since the restart: the
        /// id its row goes by then. Under `drain_lock`.
        fn part_first(&self) -> String {
            lock(&self.host().inner.executing).remove("c-1");
            self.host().part_rows(&self.handle).unwrap();
            let rows = self.handle.doc.read_queue().unwrap();
            let own = rows.into_iter().find(|row| row.by_agent).unwrap();
            assert!(own.id != "m-1" && self.queued("m-1"), "the premise");
            own.id
        }

        fn first_marked_on(&self) -> Option<String> {
            self.core.sessions.cancelled_with_command(CHAT, "c-1")
        }

        async fn the_queue_goes_out(&self) {
            self.handle.queue_paused.store(false, Ordering::Release);
            self.host().drain_queue(&self.handle).await;
            self.until("the queue is out", || self.handle.doc.queue_is_empty()).await;
        }

        /// The ids of the person's side of the transcript.
        fn users(&self) -> Vec<String> {
            let entries = self.handle.doc.read_entries().unwrap();
            entries.into_iter().filter(|entry| entry.role == MessageRole::User).map(|entry| entry.id).collect()
        }

        /// The ids `words` are shown under.
        fn shown(&self, words: &str) -> Vec<String> {
            let entries = self.handle.doc.read_entries().unwrap();
            entries
                .into_iter()
                .filter(|entry| matches!(entry.parts.as_slice(), [MessagePart::Text { text, .. }] if text == words))
                .map(|entry| entry.id)
                .collect()
        }

        fn was_told(&self, words: &str) -> usize {
            lock(&self.told).iter().filter(|prompt| prompt.contains(words)).count()
        }

        /// Someone says `words` under `message`, by a command's row or by
        /// relay or from the queue, and the turn it begins is over.
        async fn says(&self, how: &str, id: &str, message: &str, words: &str) {
            match how {
                "by row" => {
                    self.send(&Self::run(id, message, words));
                    assert_eq!(self.resolved(id).await.0, SessionCommandStatus::Applied, "{how}: {words}");
                }
                "by relay" => {
                    let said = self.host().ingest_relayed_command(CHAT, Self::run(id, message, words)).await;
                    assert_eq!(said.unwrap(), "executed", "{how}: {words}");
                }
                _ => {
                    self.handle.doc.push_queued(&Self::row(message, words, &[])).unwrap();
                    self.host().drain_queue(&self.handle).await;
                }
            }
            self.until(&format!("{how}: {words}"), || {
                self.was_told(words) == 1 && !self.core.sessions.turn_in_flight(CHAT)
            })
            .await;
        }

        /// `message` sent again runs, once.
        async fn runs_again(&self, message: &str, words: &str) {
            self.send(&Self::run(&format!("c-{words}"), message, words));
            assert_eq!(self.resolved(&format!("c-{words}")).await.0, SessionCommandStatus::Applied);
            self.until(&format!("{message} runs again"), || self.was_told(words) == 1).await;
        }

        /// The harness is never told `words`, sent before this: it takes one
        /// turn at a time, and has been told what is sent after them. Looked
        /// at sooner, they could be on their way to it still.
        async fn never_told(&self, words: &str, what: &str) {
            self.until(what, || !self.core.sessions.turn_in_flight(CHAT)).await;
            self.says("by row", "c-last", "m-last", "the last of it").await;
            assert_eq!(self.was_told(words), 0, "{what}: {words}");
        }

        async fn close(self) {
            *lock(&self.host().inner.cancel_seam) = None;
            self.core.sessions.shutdown().await;
            self.host().shutdown_workers().await;
        }
    }

    /// What an agent sent from another device, whose engine may not have had
    /// this transcript: the host refuses other words under an id the chat has
    /// a message under, by row or by relay, and never says them to the
    /// harness. The agent's own message sent again goes.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn an_agents_words_under_another_messages_id_never_run() {
        let rig = Rig::new();
        let said = |words: &str| zeron_proto::agent_messages::agent_message("Asker (asker)", "asker", words);
        let refused = (SessionCommandStatus::Rejected, Some(ID_TAKEN.to_owned()));
        rig.send(&Rig::run("c-1", "m-1", "first"));
        assert_eq!(rig.resolved("c-1").await.0, SessionCommandStatus::Applied);
        rig.until("the first runs", || rig.was_told("first") == 1).await;
        rig.send(&Rig::run("c-2", "m-1", &said("unseen")));
        assert_eq!(rig.resolved("c-2").await, refused);
        rig.send(&Rig::steer("c-3", "m-1", &said("unseen")));
        assert_eq!(rig.resolved("c-3").await, refused);
        rig.host().ingest_relayed_command(CHAT, Rig::steer("c-4", "m-1", &said("unseen"))).await.unwrap();
        // With no line to say who sent it (the chat's own agent, or one that
        // names no chat), the sending engine's mark says it is an agent's.
        let plain = |entry| SessionCommandEntry { by_agent: true, ..entry };
        rig.send(&plain(Rig::run("c-10", "m-1", "unseen")));
        assert_eq!(rig.resolved("c-10").await, refused);
        rig.host().ingest_relayed_command(CHAT, plain(Rig::steer("c-11", "m-1", "unseen"))).await.unwrap();

        // Its own, again: the words are the ones shown.
        for (id, times) in [("c-5", 1), ("c-6", 2)] {
            rig.send(&Rig::run(id, "m-2", &said("mine")));
            assert_eq!(rig.resolved(id).await.0, SessionCommandStatus::Applied, "{id}");
            rig.until("both run", || rig.was_told("mine") == times).await;
        }

        // One waiting for the turn's end is in the queue alone.
        rig.send(&Rig::run("c-7", "m-3", "hold: busy"));
        rig.until("busy", || rig.was_told("busy") == 1).await;
        rig.send(&Rig::steer("c-8", "m-4", &said("waits")));
        assert_eq!(rig.resolved("c-8").await.0, SessionCommandStatus::Applied);
        assert!(rig.queued("m-4"), "the premise");
        rig.send(&Rig::steer("c-9", "m-4", &said("unseen")));
        assert_eq!(rig.resolved("c-9").await, refused);
        assert!(rig.queued("m-4"), "the one that waits still does");

        assert_eq!(rig.was_told("unseen"), 0);
        let shown = rig.handle.doc.read_entries().unwrap();
        assert_eq!(shown.iter().filter(|entry| entry.id == "m-1").count(), 1);
        rig.close().await;
    }

    /// Nor under the id of one still to run: it waits for its files, and an
    /// agent's relayed meanwhile would pass it and be shown in its place.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn an_agents_words_never_pass_a_message_that_waits_under_its_id() {
        let rig = Rig::new();
        let mut waits = Rig::run("c-1", "m-1", "first");
        if let SessionCommandPayload::Run { request, .. } = &mut waits.payload {
            request.attachments = vec![crate::uploads::pending_ref("up-1", "a.png")];
        }
        rig.send(&waits);
        assert!(!rig.host().missing_attachments(&waits).is_empty(), "the premise");
        let whole = waits.payload.message_text().unwrap().into_owned();
        for words in ["unseen", whole.as_str()] {
            let agents = SessionCommandEntry { by_agent: true, ..Rig::run("c-2", "m-1", words) };
            let refused = rig.host().execute(&rig.core.sessions, &rig.handle, &agents).await.unwrap();
            assert_eq!(refused, (SessionCommandStatus::Rejected, Some(ID_TAKEN.to_owned())), "{words}");
        }
        // One sent after it doesn't count against it.
        let mine = SessionCommandEntry { by_agent: true, ..Rig::run("c-3", "m-3", "mine") };
        rig.send(&mine);
        rig.send(&Rig::run("c-4", "m-3", "later"));
        assert!(!id_taken(&rig.handle, &lock(&rig.handle.under_way), Some("c-3"), &mine.payload).unwrap());
        assert_eq!(rig.was_told("unseen"), 0);
        rig.close().await;
    }

    /// Nor under the id of a row on its way: out of the queue and not yet in
    /// the transcript, however it is taken out. Not in the row's own words
    /// either: both would run and one be shown, maybe without the row's files.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn an_agents_words_never_go_under_the_id_of_a_row_on_its_way() {
        for (way, with_file) in ["the drain", "sent now", "steered now", "a Stop"].into_iter().flat_map(|way| [(way, false), (way, true)]) {
            let rig = Rig::new();
            rig.send(&Rig::run("c-1", "m-1", "first"));
            assert_eq!(rig.resolved("c-1").await.0, SessionCommandStatus::Applied);
            rig.until("the first is over", || !rig.core.sessions.turn_in_flight(CHAT) && rig.was_told("first") == 1).await;
            // No row is taken while this is held.
            let held_back = rig.handle.drain_lock.lock().await;
            rig.handle.queue_paused.store(way != "the drain", Ordering::Release);
            let files = if with_file { vec!["/tmp/a.png".to_owned()] } else { Vec::new() };
            let row = rig.host().queue_message(CHAT, "waits", files).unwrap();
            let looks = Arc::new(Mutex::new(Vec::new()));
            let (host, handle, id, seen) = (rig.host().clone(), rig.handle.clone(), row.clone(), looks.clone());
            *lock(&rig.host().inner.cancel_seam) = Some(Arc::new(move |seam| {
                if seam != CancelSeam::Delivering {
                    return;
                }
                let on_its_way = !handle.doc.read_queue().unwrap().iter().any(|row| row.id == id)
                    && !handle.doc.has_entry(&id).unwrap();
                let words = |words| Rig::steer("c-2", &id, words).payload;
                let refused = ["unseen", "waits"].into_iter().all(|said| {
                    let sent = host.queue_agent_command(CHAT, words(said));
                    matches!(sent, Err(EngineError::Other(why)) if why == ID_TAKEN)
                });
                // As its host gets to one.
                let taken = |said| id_taken(&handle, &lock(&handle.under_way), Some("c-2"), &words(said)).unwrap();
                lock(&seen).push((on_its_way, refused, taken("unseen"), taken("waits")));
            }));
            if way == "a Stop" {
                lock(&rig.handle.steered_rows).push(rig.key(&row));
                rig.host().cancel_held_sends(&rig.handle);
            }
            drop(held_back);
            match way {
                "the drain" => rig.host().drain_queue(&rig.handle).await,
                "sent now" => assert!(rig.host().send_queued_now(CHAT, &row).await.unwrap()),
                "steered now" => assert!(rig.host().steer_queued_now(CHAT, &row).await.unwrap()),
                _ => {}
            }
            rig.until(way, || rig.handle.doc.has_entry(&row).unwrap()).await;
            assert_eq!(*lock(&looks), [(true, true, true, true)], "{way}, with a file: {with_file}");
            rig.until("it is no longer on its way", || lock(&rig.handle.under_way).row.is_none()).await;
            assert_eq!(rig.was_told("unseen"), 0, "{way}");
            rig.close().await;
        }
    }

    /// A message whose id an agent used here before it arrived is shown all
    /// the same, under a new one: a queue row, however it is sent, and
    /// someone's own run or steer. The agent's was passed, the chat having
    /// nothing under that id yet.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_message_that_comes_after_an_agent_used_its_id_is_shown() {
        for relayed in [false, true] {
            for way in ["the drain", "sent now", "steered now", "a Stop", "a run", "a steer"] {
                let rig = Rig::new();
                let agents = SessionCommandEntry { by_agent: true, ..Rig::run("c-1", "m-1", "AGENTS") };
                if relayed {
                    rig.host().ingest_relayed_command(CHAT, agents).await.unwrap();
                } else {
                    rig.send(&agents);
                    assert_eq!(rig.resolved("c-1").await.0, SessionCommandStatus::Applied);
                }
                rig.until("the agent's is over", || {
                    !rig.core.sessions.turn_in_flight(CHAT) && rig.was_told("AGENTS") == 1
                }).await;

                if way != "the drain" {
                    rig.pause().await;
                }
                let row = Rig::row("m-1", "THEIRS", &[]);
                match way {
                    "a run" => rig.send(&Rig::run("c-2", "m-1", "THEIRS")),
                    "a steer" => rig.send(&Rig::steer("c-2", "m-1", "THEIRS")),
                    _ => {
                        rig.handle.doc.push_queued(&row).unwrap();
                        match way {
                            "the drain" => rig.host().drain_queue(&rig.handle).await,
                            "sent now" => assert!(rig.host().send_queued_now(CHAT, "m-1").await.unwrap()),
                            "steered now" => assert!(rig.host().steer_queued_now(CHAT, "m-1").await.unwrap()),
                            _ => {
                                let _no_drain = rig.handle.drain_lock.lock().await;
                                lock(&rig.handle.steered_rows).push(row.key());
                                rig.host().cancel_held_sends(&rig.handle);
                            }
                        }
                    }
                }
                let what = format!("{way}, relayed: {relayed}");
                let runs = usize::from(way != "a Stop");
                rig.until(&what, || rig.was_told("THEIRS") == runs && !rig.queued("m-1")).await;
                assert_eq!(rig.shown("AGENTS"), ["m-1"], "{what}");
                let theirs = rig.shown("THEIRS");
                assert!(theirs.len() == 1 && theirs[0] != "m-1", "{what}: {theirs:?}");
                rig.close().await;
            }
        }
    }

    /// Nor is it dropped for the agent's where that still waits in the queue,
    /// or is on its way out of it: both are told, and both are shown.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_message_that_finds_an_agents_waiting_under_its_id_is_shown() {
        for relayed in [false, true] {
            for way in ["a run", "a run, where a turn takes steers", "a steer", "on its way"] {
                let what = format!("{way}, relayed: {relayed}");
                let rig = Rig::on(CHAT, way.contains("takes").then(|| Arc::new(tokio::sync::Notify::new())));
                // Runs sent before the turn began, so held until it ends.
                let sent = now_ms();
                let run = |ago, id, message, words| SessionCommandEntry { issued_at: sent - ago, ..Rig::run(id, message, words) };
                rig.send(&run(3000, "c-0", "m-0", "hold: busy"));
                assert_eq!(rig.resolved("c-0").await.0, SessionCommandStatus::Applied);
                rig.until("busy", || rig.was_told("busy") == 1 && rig.core.sessions.turn_in_flight(CHAT)).await;
                let agents = SessionCommandEntry { by_agent: true, ..run(2000, "c-1", "m-1", "AGENTS") };
                if relayed {
                    rig.host().ingest_relayed_command(CHAT, agents).await.unwrap();
                } else {
                    rig.send(&agents);
                    assert_eq!(rig.resolved("c-1").await.0, SessionCommandStatus::Applied);
                }
                assert!(rig.queued("m-1"), "{what}: the premise");
                let theirs = match way {
                    "a steer" => Rig::steer("c-2", "m-1", "THEIRS"),
                    _ => run(1000, "c-2", "m-1", "THEIRS"),
                };
                let renamed = Arc::new(AtomicBool::new(false));
                if way == "on its way" {
                    // Theirs looks while the agent's is out of the queue, and
                    // goes once the agent's has: two runs that start at once
                    // are not what this is about.
                    let (handle, told, renamed) = (rig.handle.clone(), rig.told.clone(), renamed.clone());
                    let once = AtomicBool::new(false);
                    // In place: see `once_told`.
                    let wait = |is: &dyn Fn() -> bool| {
                        tokio::task::block_in_place(|| {
                            let by = std::time::Instant::now() + std::time::Duration::from_secs(10);
                            while !is() && std::time::Instant::now() < by {
                                std::thread::sleep(std::time::Duration::from_millis(1));
                            }
                        })
                    };
                    *lock(&rig.host().inner.cancel_seam) = Some(Arc::new(move |seam| match seam {
                        CancelSeam::Delivering if !once.swap(true, Ordering::AcqRel) => {
                            handle.doc.queue_command(&theirs).unwrap();
                            wait(&|| renamed.load(Ordering::Acquire));
                        }
                        CancelSeam::Renamed => {
                            renamed.store(true, Ordering::Release);
                            wait(&|| lock(&told).iter().any(|words| words == "AGENTS"));
                        }
                        _ => {}
                    }));
                    assert!(rig.host().send_queued_now(CHAT, "m-1").await.unwrap(), "{what}");
                } else {
                    rig.send(&theirs);
                    assert_eq!(rig.resolved("c-2").await.0, SessionCommandStatus::Applied, "{what}");
                    assert_eq!(rig.handle.doc.read_queue().unwrap().len(), 2, "{what}: both wait");
                    rig.core.sessions.interrupt(CHAT).await.unwrap();
                }
                rig.until(&what, || rig.was_told("AGENTS") == 1 && rig.was_told("THEIRS") == 1).await;
                assert_eq!(renamed.load(Ordering::Acquire), way == "on its way", "{what}: looked while the agent's was on its way");
                assert_eq!(rig.shown("AGENTS"), ["m-1"], "{what}");
                let theirs = rig.shown("THEIRS");
                assert!(theirs.len() == 1 && theirs[0] != "m-1", "{what}: {theirs:?}");
                rig.close().await;
            }
        }
    }

    /// Nor is a row another device queued under the id of an agent's that
    /// waits here taken for it: whatever is done with one of them, the other
    /// goes out as it was sent. The person's keeps the id their devices know
    /// it by.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_row_that_syncs_in_under_the_id_of_an_agents_that_waits_is_told_from_it() {
        for first in [false, true] {
            for way in ["the drain", "sent now", "steered now", "a Stop", "removed", "dropped"] {
                let what = format!("{way}, theirs first: {first}");
                let rig = Rig::new();
                // Sent before the turn began, so held until it ends.
                let sent = now_ms();
                rig.send(&SessionCommandEntry { issued_at: sent - 3000, ..Rig::run("c-0", "m-0", "hold: busy") });
                rig.until("busy", || rig.was_told("busy") == 1 && rig.core.sessions.turn_in_flight(CHAT)).await;
                rig.send(&SessionCommandEntry { issued_at: sent - 2000, ..Rig::agents(Rig::run("c-1", "m-1", "AGENTS")) });
                assert_eq!(rig.resolved("c-1").await.0, SessionCommandStatus::Applied, "{what}");
                assert!(rig.queued("m-1") && lock(&rig.handle.held_sends).len() == 1, "{what}: the premise");

                // In one step with what is done of it, so that the drain at
                // its coming has not been by.
                let no_drain = rig.handle.drain_lock.lock().await;
                let theirs = Rig::row("m-1", "THEIRS", &["/tmp/theirs.png"]);
                let at = if first { 0 } else { usize::MAX };
                rig.handle.doc.insert_queued(at, &theirs).unwrap();
                let now = async {
                    match way {
                        "sent now" => assert!(rig.host().send_queued_now(CHAT, "m-1").await.unwrap(), "{what}"),
                        "steered now" => assert!(rig.host().steer_queued_now(CHAT, "m-1").await.unwrap(), "{what}"),
                        "a Stop" => {
                            rig.host().interrupt_and_pause_queue(&rig.core.sessions, &rig.handle).await.unwrap();
                        }
                        "removed" => assert!(rig.host().remove_queued_message(CHAT, "m-1").await.unwrap(), "{what}"),
                        "dropped" => {
                            let dropped = rig.host().drop_queued_where(CHAT, |row| row.text == "THEIRS").await.unwrap();
                            assert_eq!(dropped.len(), 1, "{what}");
                        }
                        _ => {}
                    }
                };
                let let_go = async { drop(no_drain) };
                tokio::join!(now, let_go);
                // Sent or steered now (this harness takes no steers), it has
                // ended the turn itself: a Stop would cancel what it began.
                if !["sent now", "steered now", "a Stop"].contains(&way) {
                    rig.until(&what, || rig.handle.doc.read_queue().unwrap().iter().filter(|row| row.id == "m-1").count() < 2).await;
                    rig.core.sessions.interrupt(CHAT).await.unwrap();
                }

                let row = || rig.handle.doc.read_queue().unwrap().into_iter().map(|row| (row.id, row.text)).collect::<Vec<_>>();
                match way {
                    // The agent's was cancelled and is shown so. The person's
                    // own row stays, for them to send.
                    "a Stop" => {
                        rig.until(&what, || rig.shown("AGENTS").len() == 1).await;
                        assert_eq!(row(), [("m-1".into(), "THEIRS".into())], "{what}");
                        assert_eq!(rig.was_told("THEIRS"), 0, "{what}");
                        rig.never_told("AGENTS", &what).await;
                    }
                    "removed" | "dropped" => {
                        rig.until(&what, || rig.was_told("AGENTS") == 1 && row().is_empty()).await;
                        rig.never_told("THEIRS", &what).await;
                    }
                    _ => {
                        rig.until(&what, || rig.was_told("AGENTS") == 1 && rig.was_told("THEIRS") == 1).await;
                        // Not as the held one's: a row's files are named to
                        // the harness, a run's words go as they were sent.
                        let told = lock(&rig.told).clone();
                        let of = |words: &str| told.iter().find(|said| said.contains(words)).unwrap().clone();
                        assert!(!of("AGENTS").contains("png"), "{what}: {told:?}");
                        assert!(of("THEIRS").contains("theirs.png"), "{what}: {told:?}");
                        assert_eq!(rig.users().iter().filter(|id| *id == "m-1").count(), 1, "{what}");
                    }
                }
                if way != "removed" && way != "dropped" {
                    let agents = rig.shown("AGENTS");
                    assert!(agents.len() == 1 && agents[0] != "m-1", "{what}: {agents:?}");
                }
                assert!(lock(&rig.handle.held_sends).is_empty(), "{what}: no request is left for another row");
                rig.close().await;
            }
        }
    }

    /// A send that waits for the turn's end and is taken out of the queue by
    /// hand leaves nothing for a later row under its id to go out with.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_send_removed_from_the_queue_by_hand_leaves_no_request() {
        for way in ["removed", "blanked", "discarded", "blanked in an edit"] {
            let rig = Rig::new();
            rig.send(&Rig::run("c-0", "m-0", "hold: busy"));
            rig.until("busy", || rig.was_told("busy") == 1 && rig.core.sessions.turn_in_flight(CHAT)).await;
            rig.send(&Rig::steer("c-1", "m-1", "waits"));
            assert_eq!(rig.resolved("c-1").await.0, SessionCommandStatus::Applied);
            let key = rig.key("m-1");
            let request = match Rig::run("c-1", "m-1", "waits").payload {
                SessionCommandPayload::Run { request, .. } => request,
                _ => unreachable!(),
            };
            lock(&rig.handle.held_sends).insert(key.clone(), request);
            *lock(&rig.handle.steered_rows) = vec![key];
            let gone = match way {
                "removed" => rig.host().remove_queued_message(CHAT, "m-1").await.unwrap(),
                "blanked" => rig.host().update_queued_message(CHAT, "m-1", " ").unwrap(),
                _ => {
                    let BeginQueueEditOutcome::Acquired { lease_id, base_text_hash, .. } =
                        rig.host().begin_queued_message_edit(CHAT, "m-1", "here", "editor").await.unwrap()
                    else {
                        panic!("not to be edited");
                    };
                    let (action, text) = match way {
                        "discarded" => (FinishQueueEditAction::Discard, None),
                        _ => (FinishQueueEditAction::Commit, Some(" ")),
                    };
                    let ended = rig.host().finish_queued_message_edit(CHAT, "m-1", &lease_id, action, text, Some(&base_text_hash)).await.unwrap();
                    matches!(ended, FinishQueueEditOutcome::Discarded | FinishQueueEditOutcome::Committed)
                }
            };
            assert!(gone && !rig.queued("m-1"), "{way}");
            assert!(lock(&rig.handle.held_sends).is_empty() && lock(&rig.handle.steered_rows).is_empty(), "{way}");
            rig.close().await;
        }
    }

    /// A Stop that cancels an agent's message still to come drops that one
    /// alone: a person's that goes out under the same id runs and is shown,
    /// whether the Stop came before it did or as it went.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_stop_on_an_agents_message_never_drops_a_persons_under_its_id() {
        for way in ["sent now", "steered now"] {
            for as_it_goes in [false, true] {
                let what = format!("{way}, as it goes: {as_it_goes}");
                let rig = Rig::new();
                rig.says("by row", "c-0", "m-0", "before").await;
                rig.pause().await;
                rig.handle.doc.push_queued(&Rig::row("m-1", "THEIRS", &[])).unwrap();
                // The agent's is not executed while this is held.
                let no_commands = rig.handle.command_drain_lock.lock().await;
                rig.send(&Rig::agents(Rig::run("c-1", "m-1", "AGENTS")));
                if as_it_goes {
                    let (host, once) = (rig.host().clone(), AtomicBool::new(false));
                    *lock(&rig.host().inner.cancel_seam) = Some(Arc::new(move |seam| {
                        if seam == CancelSeam::Delivering && !once.swap(true, Ordering::AcqRel) {
                            assert!(host.cancel_pending_prompt(CHAT, "c-1", "m-1").unwrap());
                        }
                    }));
                } else {
                    assert!(rig.host().cancel_pending_prompt(CHAT, "c-1", "m-1").unwrap(), "{what}");
                }
                let sent = match way {
                    "sent now" => rig.host().send_queued_now(CHAT, "m-1").await,
                    _ => rig.host().steer_queued_now(CHAT, "m-1").await,
                };
                assert!(sent.unwrap(), "{what}");
                rig.until(&what, || rig.was_told("THEIRS") == 1 && rig.shown("THEIRS").len() == 1).await;
                assert!(rig.marked("c-1"), "{what}: kept for the agent's own");
                drop(no_commands);
                rig.host().drain_commands(&rig.handle).await;
                rig.resolved("c-1").await;
                rig.until(&what, || !rig.marked("c-1")).await;
                rig.never_told("AGENTS", &what).await;
                assert_eq!((rig.was_told("THEIRS"), rig.shown("THEIRS").len()), (1, 1), "{what}");
                rig.close().await;
            }
        }
    }

    /// Its mark, kept off the id while another message was on its way under
    /// it, still drops the agent's own once that one is gone and it has the id.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_stops_mark_kept_off_an_id_drops_the_message_that_claims_it() {
        let rig = Rig::new();
        let no_commands = rig.handle.command_drain_lock.lock().await;
        rig.send(&Rig::agents(Rig::run("c-1", "m-1", "AGENTS")));
        let theirs = Rig::row("m-1", "THEIRS", &[]);
        lock(&rig.handle.under_way).row = Some(theirs);
        assert!(rig.host().cancel_pending_prompt(CHAT, "c-1", "m-1").unwrap());
        assert!(rig.core.sessions.cancelled_with_command(CHAT, "c-1").is_some_and(|id| id != "m-1"), "the premise");
        lock(&rig.handle.under_way).row = None;
        drop(no_commands);
        rig.host().drain_commands(&rig.handle).await;
        assert_eq!(rig.resolved("c-1").await.0, SessionCommandStatus::Applied);
        rig.until("the mark is spent", || !rig.marked("c-1")).await;
        rig.never_told("AGENTS", "the mark is spent").await;
        rig.close().await;
    }

    /// Nor the other way round: a Stop on a person's message still to come
    /// drops that one alone, and not an agent's that took its id first. The
    /// agent's runs and is shown, the person's is shown and never runs,
    /// whether the Stop came before the agent's went, as it did, or since.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_stop_on_a_persons_message_never_drops_an_agents_that_has_its_id() {
        for when in ["before", "as it goes", "since"] {
            let rig = Rig::new();
            let stop = |host: &DocHost| assert!(host.cancel_pending_prompt(CHAT, "c-2", "m-1").unwrap(), "{when}");
            // No command is executed but by hand while this is held.
            let no_commands = rig.handle.command_drain_lock.lock().await;
            let agents = Rig::agents(Rig::run("c-1", "m-1", "AGENTS"));
            rig.send(&agents);
            rig.send(&Rig::run("c-2", "m-1", "THEIRS"));
            match when {
                "before" => stop(rig.host()),
                "as it goes" => {
                    let (host, once) = (rig.host().clone(), AtomicBool::new(false));
                    *lock(&rig.host().inner.cancel_seam) = Some(Arc::new(move |seam| {
                        if seam == CancelSeam::Allowed && !once.swap(true, Ordering::AcqRel) {
                            assert!(host.cancel_pending_prompt(CHAT, "c-2", "m-1").unwrap());
                        }
                    }));
                }
                _ => {}
            }
            lock(&rig.host().inner.executing).insert("c-1".into());
            rig.core.doc_host.inner.store.mark_processed("c-1").unwrap();
            let (status, resolution) = rig.host().execute(&rig.core.sessions, &rig.handle, &agents).await.unwrap();
            assert_eq!(status, SessionCommandStatus::Applied, "{when}");
            rig.host().resolve_command(&rig.handle, "c-1", status, resolution.as_deref());
            lock(&rig.host().inner.executing).remove("c-1");
            if when == "since" {
                stop(rig.host());
            }
            let on = rig.core.sessions.cancelled_with_command(CHAT, "c-2");
            assert!(on.as_ref().is_some_and(|id| id != "m-1"), "{when}: kept for the person's own: {on:?}");
            rig.until(when, || rig.was_told("AGENTS") == 1 && rig.shown("AGENTS") == ["m-1"]).await;

            drop(no_commands);
            rig.host().drain_commands(&rig.handle).await;
            assert_eq!(rig.resolved("c-2").await.0, SessionCommandStatus::Applied, "{when}");
            rig.until(when, || !rig.marked("c-2") && rig.shown("THEIRS").len() == 1).await;
            assert_ne!(rig.shown("THEIRS"), ["m-1"], "{when}");
            rig.never_told("THEIRS", when).await;
            assert_eq!(rig.was_told("AGENTS"), 1, "{when}");
            rig.close().await;
        }
    }

    /// A Stop that finds an agent's message shown and not yet handed on still
    /// drops it, though it is not shown in its command's words: those name its
    /// file by reference, and what is shown by its path on this host.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_stop_drops_an_agents_message_shown_in_other_words_than_its_commands() {
        for (way, recorded) in ["run", "steer"].into_iter().flat_map(|way| [(way, true), (way, false)]) {
            let what = format!("{way}, its sender recorded: {recorded}");
            let rig = Rig::new();
            // (A run for a steer that starts a turn to go by.)
            rig.says("by row", "c-0", "m-0", "before").await;
            rig.core.uploads.commit_fetched("up-1", "a.png", b"png").unwrap();
            let file = crate::uploads::pending_ref("up-1", "a.png");
            let mut words = format!("STOPPED\n\n{ATTACHMENT_PROMPT_HEADER}\n- {file}");
            if !recorded {
                // As from an engine from before the record, or pasted.
                words = zeron_proto::agent_messages::agent_message("Other", "chat-2", &words);
            }
            let mut sent = if way == "run" { Rig::run("c-1", "m-1", &words) } else { Rig::steer("c-1", "m-1", &words) };
            sent.by_agent = recorded;
            match &mut sent.payload {
                SessionCommandPayload::Run { request, .. } => request.attachments = vec![file],
                SessionCommandPayload::Steer { attachments, .. } => *attachments = vec![file],
                _ => unreachable!(),
            }
            let said = command_said(&sent).unwrap();
            let stopped = Arc::new(AtomicBool::new(false));
            let (host, handle, once) = (rig.host().clone(), rig.handle.clone(), stopped.clone());
            *lock(&rig.host().inner.cancel_seam) = Some(Arc::new(move |seam| {
                if seam == CancelSeam::Written && !once.swap(true, Ordering::AcqRel) {
                    let shown = shown_under(&handle, "m-1").unwrap();
                    assert!(shown.is_some_and(|shown| shown.by_agent && shown.clashes(&said)), "the premise");
                    assert!(host.cancel_pending_prompt(CHAT, "c-1", "m-1").unwrap());
                }
            }));
            rig.send(&sent);
            assert_eq!(rig.resolved("c-1").await.0, SessionCommandStatus::Applied, "{what}");
            assert!(stopped.load(Ordering::Acquire), "{what}: stopped in that window");
            rig.until(&what, || !rig.marked("c-1")).await;
            rig.never_told("STOPPED", &what).await;
            assert_eq!(rig.users(), ["m-0", "m-1", "m-last"], "{what}: shown, once");
            rig.close().await;
        }
    }

    /// A Stop on an agent's message sent again drops it, though the first copy
    /// of it is on its way just then: a run that was held with a file its words
    /// don't name, whose row reads as if it listed it once the request it was
    /// held with is taken. The first copy, which nothing stopped, runs.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_stop_drops_an_agents_message_sent_again_while_its_held_copy_goes_out() {
        // (The stopped one is run or steered; the row is over before it goes, or
        // after: whichever is first, the mark is the stopped one's alone.)
        for (kind, file, row_first) in
            [("run", false, false), ("run", true, false), ("run", false, true), ("run", true, true), ("steer", false, true)]
        {
            let what = format!("{kind}, with a file: {file}, the row first: {row_first}");
            let rig = Rig::new();
            rig.core.uploads.commit_fetched("up-1", "a.png", b"png").unwrap();
            // Sent before the turn began, so held until it ends.
            let sent = now_ms();
            rig.send(&SessionCommandEntry { issued_at: sent - 3000, ..Rig::run("c-0", "m-0", "hold: busy") });
            assert_eq!(rig.resolved("c-0").await.0, SessionCommandStatus::Applied, "{what}");
            rig.until("busy", || rig.was_told("busy") == 1 && rig.core.sessions.turn_in_flight(CHAT)).await;
            let copy = |kind: &str, id: &str, issued_at| {
                let mut entry = SessionCommandEntry { issued_at, ..Rig::agents(Rig::prompt(kind, id, "m-1", "TWICE")) };
                if file && let SessionCommandPayload::Run { request, .. } = &mut entry.payload {
                    request.attachments = vec![crate::uploads::pending_ref("up-1", "a.png")];
                }
                entry
            };
            rig.send(&copy("run", "c-1", sent - 2000));
            assert_eq!(rig.resolved("c-1").await.1.as_deref(), Some(HELD_FOR_TURN), "{what}");
            rig.pause().await;
            assert!(rig.core.sessions.interrupt(CHAT).await.unwrap(), "{what}");
            rig.until("idle", || !rig.core.sessions.turn_in_flight(CHAT)).await;
            assert!(rig.queued("m-1") && rig.was_told("TWICE") == 0, "{what}: the premise");

            let again = copy(kind, "c-2", now_ms());
            let said = command_said(&again).unwrap();
            let claimed = AtomicBool::new(false);
            let may_go = Arc::new(AtomicBool::new(false));
            let seen = Arc::new(Mutex::new(None));
            // In place: see `once_told`.
            let wait = |is: &dyn Fn() -> bool| {
                tokio::task::block_in_place(|| {
                    let by = std::time::Instant::now() + std::time::Duration::from_secs(20);
                    while !is() && std::time::Instant::now() < by {
                        std::thread::sleep(std::time::Duration::from_millis(1));
                    }
                })
            };
            let (host, handle, sessions, told) =
                (rig.host().clone(), rig.handle.clone(), rig.core.sessions.clone(), rig.told.clone());
            let (saw, go) = (seen.clone(), may_go.clone());
            *lock(&rig.host().inner.cancel_seam) = Some(Arc::new(move |seam| match seam {
                CancelSeam::Delivering => {
                    handle.doc.queue_command(&again).unwrap();
                    // The chat's own task may wait for the queue by now, which
                    // is held till this row is sent.
                    let (host, handle) = (host.clone(), handle.clone());
                    tokio::spawn(async move { host.drain_commands(&handle).await });
                    wait(&|| claimed.load(Ordering::Acquire));
                }
                CancelSeam::Allowed => {
                    claimed.store(true, Ordering::Release);
                    wait(&|| go.load(Ordering::Acquire));
                }
                CancelSeam::Unheld => {
                    let clashes = {
                        let under_way = lock(&handle.under_way);
                        let claims = under_way.send.as_ref().is_some_and(|send| send.command == "c-2" && send.message_id == "m-1");
                        claims.then(|| under_way.row.as_ref().is_some_and(|row| row_said(&handle, row).clashes(&said)))
                    };
                    let pending = host.cancel_pending_prompt(CHAT, "c-2", "m-1").unwrap();
                    let on = sessions.cancelled_with_command(CHAT, "c-2");
                    if !row_first {
                        go.store(true, Ordering::Release);
                        wait(&|| {
                            let commands = handle.doc.read_commands().unwrap();
                            commands.iter().any(|c| c.id == "c-2" && c.status != SessionCommandStatus::Pending)
                                && !sessions.turn_in_flight(CHAT)
                        });
                    }
                    let runs = lock(&told).iter().filter(|prompt| prompt.contains("TWICE")).count();
                    *lock(&saw) = Some((clashes, pending, on, runs));
                }
                _ => {}
            }));
            let ran = rig.host().send_queued_now(CHAT, "m-1").await.unwrap();
            if row_first {
                // The row is over, and only then may the stopped one go.
                rig.until(&what, || !rig.core.sessions.turn_in_flight(CHAT)).await;
                assert_eq!((ran, rig.was_told("TWICE")), (true, 1), "{what}: the first copy is not dropped for the other");
                assert!(rig.marked("c-2"), "{what}: nor is the other's mark taken");
                may_go.store(true, Ordering::Release);
            }
            assert!(ran, "{what}");
            let (clashes, pending, on, runs) = lock(&seen).clone().unwrap();
            assert_eq!((clashes, pending), (Some(file), true), "{what}: claimed, pending, and the row reads otherwise");
            assert_eq!(on.as_deref(), Some("m-1"), "{what}: its mark is on the id it has claimed");
            assert_eq!(runs, 0, "{what}: the stopped one never ran");
            assert_eq!(rig.resolved("c-2").await.0, SessionCommandStatus::Applied, "{what}");
            rig.until(&what, || !rig.core.sessions.turn_in_flight(CHAT)).await;
            // Once this is told, all that was sent before it has been.
            rig.says("by row", "c-last", "m-last", "the last of it").await;
            assert_eq!(rig.users(), ["m-0", "m-1", "m-last"], "{what}: shown once");
            assert!(!rig.marked("c-2"), "{what}: no mark is left");
            assert_eq!(rig.was_told("TWICE"), 1, "{what}: the first copy did, alone");
            rig.close().await;
        }
    }

    /// Nor a person's own send that passes it while it waits for its files.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_stop_on_an_agents_message_that_waits_never_drops_a_persons_that_passes_it() {
        let rig = Rig::new();
        let mut waits = Rig::agents(Rig::run("c-1", "m-1", "AGENTS"));
        if let SessionCommandPayload::Run { request, .. } = &mut waits.payload {
            request.attachments = vec![crate::uploads::pending_ref("up-1", "a.png")];
        }
        rig.send(&waits);
        assert!(!rig.host().missing_attachments(&waits).is_empty(), "the premise");
        assert!(rig.host().cancel_pending_prompt(CHAT, "c-1", "m-1").unwrap());
        let theirs = Rig::run("c-2", "m-1", "THEIRS");
        let (status, _) = rig.host().execute(&rig.core.sessions, &rig.handle, &theirs).await.unwrap();
        assert_eq!(status, SessionCommandStatus::Applied);
        rig.until("theirs runs", || rig.was_told("THEIRS") == 1 && rig.shown("THEIRS").len() == 1).await;
        assert!(rig.marked("c-1"), "the agent's is still cancelled");
        rig.close().await;
    }

    /// Which of the rows under one id keeps it: the one being edited, or a
    /// person's, or the first. What clashes with it goes under a new one, with
    /// what is kept for it. Rows that may share an id do.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn rows_that_clash_under_one_id_are_parted() {
        let gate = QueueDeliveryGate::ReviewRequired {
            previous_lease_id: "lease-1".into(),
            owner_device_id: "phone".into(),
            since_ms: 1,
            base_text_hash: "hash".into(),
        };
        let agents = |text: &str| QueuedMessage { by_agent: true, issued_by: "host".into(), ..Rig::row("m-1", text, &[]) };
        let theirs = |text: &str| Rig::row("m-1", text, &[]);
        let edited = |row: QueuedMessage| QueuedMessage { delivery_gate: Some(gate.clone()), ..row };
        for (what, rows, keep) in [
            ("a person's after an agent's", vec![agents("a"), theirs("b")], vec![false, true]),
            ("a person's before an agent's", vec![theirs("b"), agents("a")], vec![true, false]),
            ("the same words", vec![agents("a"), theirs("a")], vec![false, true]),
            ("an agent's that is being edited", vec![theirs("b"), edited(agents("a"))], vec![false, true]),
            ("two agents'", vec![agents("a"), agents("b")], vec![true, false]),
            ("an agent's own, again", vec![agents("a"), agents("a")], vec![true, true]),
            ("a person's own, again", vec![theirs("a"), theirs("b")], vec![true, true]),
        ] {
            let rig = Rig::new();
            rig.pause().await;
            let no_drain = rig.handle.drain_lock.lock().await;
            for (n, row) in rows.iter().enumerate() {
                let row = QueuedMessage { issued_at: n as i64, ..row.clone() };
                rig.handle.doc.push_queued(&row).unwrap();
                lock(&rig.handle.steered_rows).push(row.key());
            }
            rig.host().part_rows(&rig.handle).unwrap();
            let now = rig.handle.doc.read_queue().unwrap();
            assert_eq!(now.iter().map(|row| row.id == "m-1").collect::<Vec<_>>(), keep, "{what}");
            assert_eq!(now.iter().map(|row| &row.text).collect::<Vec<_>>(), rows.iter().map(|row| &row.text).collect::<Vec<_>>(), "{what}");
            assert_eq!(*lock(&rig.handle.steered_rows), now.iter().map(QueuedMessage::key).collect::<Vec<_>>(), "{what}");
            drop(no_drain);
            rig.close().await;
        }
    }

    /// Nor is an agent's taken for a person's once it is sent again by a retry:
    /// the attempt that failed says whose it was, and so does the new one.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn an_agents_send_that_is_retried_is_an_agents_still() {
        let rig = Rig::new();
        for (id, by_agent) in [("m-1", true), ("m-2", false)] {
            let dead = SessionCommandEntry { by_agent, expires_at: Some(1), ..Rig::run(&format!("c-{id}"), id, id) };
            rig.send(&dead);
            assert_eq!(rig.resolved(&dead.id).await.0, SessionCommandStatus::Expired);
        }
        rig.host().retry_delivery(CHAT).unwrap();
        for (id, by_agent) in [("m-1", true), ("m-2", false)] {
            rig.until(id, || rig.handle.doc.has_entry(id).unwrap()).await;
            assert_eq!(rig.handle.doc.read_entry(id).unwrap().unwrap().by_agent, by_agent, "{id}");
        }
        rig.close().await;
    }

    /// Nor where someone has edited the agent's in the queue, so that it says
    /// what no agent sent, waiting there still or sent since.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_message_under_the_id_of_an_agents_that_was_edited_is_shown() {
        for came in ["by row", "by relay", "by relay, its row after"] {
            for way in ["it waits", "it was sent", "it was sent, theirs from the queue"] {
                let what = format!("{way}, the agent's {came}");
                let rig = Rig::new();
                let sent = now_ms();
                let run = |ago, id, message, words| SessionCommandEntry { issued_at: sent - ago, ..Rig::run(id, message, words) };
                rig.send(&run(3000, "c-0", "m-0", "hold: busy"));
                assert_eq!(rig.resolved("c-0").await.0, SessionCommandStatus::Applied);
                rig.until("busy", || rig.was_told("busy") == 1 && rig.core.sessions.turn_in_flight(CHAT)).await;
                let agents = SessionCommandEntry { by_agent: true, ..run(2000, "c-1", "m-1", "AGENTS") };
                if came != "by row" {
                    rig.host().ingest_relayed_command(CHAT, agents.clone()).await.unwrap();
                    if came != "by relay" {
                        // It says nothing of the row it left in the queue.
                        rig.send(&agents);
                        assert_eq!(rig.resolved("c-1").await.0, SessionCommandStatus::Rejected, "{what}: the premise");
                    }
                } else {
                    rig.send(&agents);
                    assert_eq!(rig.resolved("c-1").await.0, SessionCommandStatus::Applied);
                }
                assert!(rig.host().update_queued_message(CHAT, "m-1", "EDITED").unwrap(), "{what}: the premise");
                if way == "it waits" {
                    rig.send(&run(1000, "c-2", "m-1", "THEIRS"));
                    assert_eq!(rig.resolved("c-2").await.0, SessionCommandStatus::Applied, "{what}");
                    assert_eq!(rig.handle.doc.read_queue().unwrap().len(), 2, "{what}: both wait");
                }
                rig.core.sessions.interrupt(CHAT).await.unwrap();
                if way != "it waits" {
                    rig.until(&what, || rig.was_told("EDITED") == 1 && !rig.core.sessions.turn_in_flight(CHAT)).await;
                    let how = if way == "it was sent" { "by row" } else { "from the queue" };
                    rig.says(how, "c-2", "m-1", "THEIRS").await;
                }
                rig.until(&what, || rig.was_told("EDITED") == 1 && rig.was_told("THEIRS") == 1).await;
                assert_eq!((rig.shown("EDITED"), rig.was_told("AGENTS")), (vec!["m-1".to_owned()], 0), "{what}");
                let theirs = rig.shown("THEIRS");
                assert!(theirs.len() == 1 && theirs[0] != "m-1", "{what}: {theirs:?}");
                rig.close().await;
            }
        }
    }

    /// Nor where the two cross: a row taken after the host found the agent's
    /// id free, and before it wrote the agent's words.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_row_taken_as_an_agents_send_goes_under_its_id_is_shown() {
        let rig = Rig::new();
        let (host, handle) = (rig.host().clone(), rig.handle.clone());
        *lock(&rig.host().inner.cancel_seam) = Some(Arc::new(move |seam| {
            if seam == CancelSeam::Allowed {
                handle.queue_paused.store(true, Ordering::Release);
                handle.doc.push_queued(&Rig::row("m-1", "THEIRS", &[])).unwrap();
                let row = host.take_row(&handle, &Rig::key_in(&handle, "m-1")).unwrap().unwrap();
                handle.write_user_message(&row.id, &row.text, row.issued_at).unwrap();
            }
        }));
        rig.send(&SessionCommandEntry { by_agent: true, ..Rig::run("c-1", "m-1", "AGENTS") });
        assert_eq!(rig.resolved("c-1").await.0, SessionCommandStatus::Applied);
        rig.until("the agent's runs", || rig.was_told("AGENTS") == 1).await;
        assert_eq!(rig.shown("AGENTS"), ["m-1"]);
        assert_eq!(rig.shown("THEIRS").len(), 1);
        rig.close().await;
    }

    /// Nor where the row still waits as the agent's words are queued: it keeps
    /// its id, and the agent's, no copy of it, go under another.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn an_agents_send_held_beside_a_row_that_came_under_its_id_is_shown() {
        for relayed in [false, true] {
            let rig = Rig::new();
            let sent = now_ms();
            let run = |ago, id, message, words| SessionCommandEntry { issued_at: sent - ago, ..Rig::run(id, message, words) };
            rig.send(&run(3000, "c-0", "m-0", "hold: busy"));
            assert_eq!(rig.resolved("c-0").await.0, SessionCommandStatus::Applied);
            rig.until("busy", || rig.was_told("busy") == 1 && rig.core.sessions.turn_in_flight(CHAT)).await;
            let (handle, once) = (rig.handle.clone(), AtomicBool::new(false));
            *lock(&rig.host().inner.cancel_seam) = Some(Arc::new(move |seam| {
                if seam == CancelSeam::Allowed && !once.swap(true, Ordering::AcqRel) {
                    handle.doc.push_queued(&Rig::row("m-1", "THEIRS", &[])).unwrap();
                }
            }));
            let agents = Rig::agents(run(2000, "c-1", "m-1", "AGENTS"));
            if relayed {
                assert_eq!(rig.host().ingest_relayed_command(CHAT, agents).await.unwrap(), "executed");
            } else {
                rig.send(&agents);
                assert_eq!(rig.resolved("c-1").await.0, SessionCommandStatus::Applied);
            }
            let waiting: Vec<String> = rig.handle.doc.read_queue().unwrap().into_iter().map(|row| row.text).collect();
            assert_eq!(waiting, ["THEIRS", "AGENTS"], "relayed: {relayed}");
            rig.core.sessions.interrupt(CHAT).await.unwrap();
            rig.until("both run", || rig.was_told("AGENTS") == 1 && rig.was_told("THEIRS") == 1).await;
            assert_eq!(rig.shown("THEIRS"), ["m-1"], "relayed: {relayed}");
            let agents = rig.shown("AGENTS");
            assert!(agents.len() == 1 && agents[0] != "m-1", "relayed: {relayed}: {agents:?}");
            rig.close().await;
        }
    }

    /// The look whether an id is free and the taking of it are one: a row that
    /// comes between them waits, and then finds the id taken.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn no_row_is_taken_between_a_sends_look_at_its_id_and_its_claim() {
        let rig = Rig::new();
        rig.handle.queue_paused.store(true, Ordering::Release);
        let (host, handle) = (rig.host().clone(), rig.handle.clone());
        let taken = Arc::new(Mutex::new(None));
        let thread = taken.clone();
        *lock(&rig.host().inner.cancel_seam) = Some(Arc::new(move |seam| {
            if seam != CancelSeam::Looked || lock(&thread).is_some() {
                return;
            }
            handle.doc.push_queued(&Rig::row("m-1", "THEIRS", &[])).unwrap();
            let (host, handle) = (host.clone(), handle.clone());
            let taker = std::thread::spawn(move || {
                let row = host.take_row(&handle, &Rig::key_in(&handle, "m-1")).unwrap().unwrap();
                handle.write_user_message(&row.id, &row.text, row.issued_at).unwrap();
            });
            // Time enough for it to be through, were it let.
            let by = std::time::Instant::now() + std::time::Duration::from_millis(500);
            while !taker.is_finished() && std::time::Instant::now() < by {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            *lock(&thread) = Some(taker);
        }));
        rig.send(&Rig::agents(Rig::run("c-1", "m-1", "AGENTS")));
        assert_eq!(rig.resolved("c-1").await.0, SessionCommandStatus::Applied);
        lock(&taken).take().unwrap().join().unwrap();
        assert_eq!(rig.shown("AGENTS"), ["m-1"]);
        assert_eq!(rig.shown("THEIRS").len(), 1);
        rig.close().await;
    }

    /// A row keeps its id where an agent's send under it is refused, taken
    /// just before the host looks at that send, or once it is refused and its
    /// row doesn't say so yet.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_row_keeps_its_id_beside_an_agents_send_that_is_refused() {
        for (at, waits) in [(CancelSeam::Claiming, true), (CancelSeam::Executed, true), (CancelSeam::Executed, false)] {
            let what = format!("{at:?}, the row there first: {waits}");
            let rig = Rig::new();
            rig.says("by row", "c-0", "m-0", "before").await;
            rig.pause().await;
            let theirs = || Rig::row("m-1", "THEIRS", &[]);
            if waits {
                rig.handle.doc.push_queued(&theirs()).unwrap();
            }
            let (host, handle, once) = (rig.host().clone(), rig.handle.clone(), AtomicBool::new(false));
            *lock(&rig.host().inner.cancel_seam) = Some(Arc::new(move |seam| {
                if seam != at || once.swap(true, Ordering::AcqRel) {
                    return;
                }
                if !waits {
                    handle.doc.push_queued(&theirs()).unwrap();
                }
                let row = host.take_row(&handle, &Rig::key_in(&handle, "m-1")).unwrap().unwrap();
                handle.write_user_message(&row.id, &row.text, row.issued_at).unwrap();
            }));
            let mut agents = Rig::agents(Rig::steer("c-1", "m-1", "AGENTS"));
            if let SessionCommandPayload::Steer { only_if_running, .. } = &mut agents.payload {
                // Refused for that where its id is free.
                *only_if_running = !waits;
            }
            rig.send(&agents);
            assert_eq!(rig.resolved("c-1").await.0, SessionCommandStatus::Rejected, "{what}");
            assert_eq!(rig.users(), ["m-0", "m-1"], "{what}");
            assert_eq!(rig.was_told("AGENTS"), 0, "{what}");
            rig.close().await;
        }
    }

    /// A person's row they have edited is theirs, though an agent sent
    /// something under its id: it goes under a new one, the agent's command
    /// keeps its own, and said anew it is that message still.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_persons_edited_row_is_never_an_agents() {
        for came in ["by relay", "by row, held"] {
            let rig = Rig::new();
            let agents = Rig::agents(Rig::run("c-1", "m-1", "AGENTS"));
            if came == "by relay" {
                rig.host().ingest_relayed_command(CHAT, agents).await.unwrap();
            } else {
                rig.send(&SessionCommandEntry { issued_at: now_ms() - 3000, ..Rig::run("c-0", "m-0", "hold: busy") });
                rig.until("busy", || rig.was_told("busy") == 1 && rig.core.sessions.turn_in_flight(CHAT)).await;
                rig.send(&SessionCommandEntry { issued_at: now_ms() - 2000, ..agents });
                assert_eq!(rig.resolved("c-1").await.1.as_deref(), Some(HELD_FOR_TURN), "the premise");
                rig.core.sessions.interrupt(CHAT).await.unwrap();
            }
            rig.until("the agent's is over", || rig.was_told("AGENTS") == 1 && !rig.core.sessions.turn_in_flight(CHAT)).await;
            rig.handle.doc.push_queued(&QueuedMessage { edited_at: Some(now_ms()), ..Rig::row("m-1", "FINAL", &[]) }).unwrap();
            rig.host().drain_queue(&rig.handle).await;
            rig.until("theirs is over", || rig.was_told("FINAL") == 1 && !rig.core.sessions.turn_in_flight(CHAT)).await;
            let theirs = rig.shown("FINAL");
            assert!(theirs.len() == 1 && theirs[0] != "m-1", "{came}: {theirs:?}");
            assert!(lock(&rig.handle.renamed_sends).is_empty(), "{came}: the agent's is not what was renamed");
            let users = rig.users();
            rig.says("by row", "c-2", &theirs[0], "anew").await;
            assert_eq!(rig.users(), users, "{came}");
            rig.close().await;
        }
    }

    /// Who sent a message is kept with it, from the command to the queue to
    /// the transcript, and not told by its words: the same ones from a person
    /// are a message of their own.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_message_keeps_who_sent_it() {
        let rig = Rig::new();
        let by_agent = |id: &str| rig.handle.doc.read_entry(id).unwrap().unwrap().by_agent;
        rig.says("by row", "c-0", "m-0", "theirs").await;
        rig.send(&SessionCommandEntry { issued_at: now_ms() - 3000, ..Rig::run("c-1", "m-1", "hold: busy") });
        rig.until("busy", || rig.was_told("busy") == 1 && rig.core.sessions.turn_in_flight(CHAT)).await;
        rig.send(&SessionCommandEntry { issued_at: now_ms() - 2000, ..Rig::agents(Rig::run("c-2", "m-2", "waits")) });
        assert_eq!(rig.resolved("c-2").await.1.as_deref(), Some(HELD_FOR_TURN), "the premise");
        assert!(rig.host().update_queued_message(CHAT, "m-2", "edited").unwrap());
        assert!(rig.handle.doc.read_queue().unwrap()[0].by_agent, "edited, it is the agent's still");
        rig.core.sessions.interrupt(CHAT).await.unwrap();
        rig.until("it runs", || rig.was_told("edited") == 1 && !rig.core.sessions.turn_in_flight(CHAT)).await;
        assert_eq!((by_agent("m-0"), by_agent("m-1"), by_agent("m-2")), (false, false, true));

        rig.send(&Rig::run("c-3", "m-2", "edited"));
        rig.until("a person's runs", || rig.was_told("edited") == 2).await;
        let shown = rig.shown("edited");
        assert_eq!(shown.len(), 2);
        assert!(!by_agent(&shown[1]));
        rig.close().await;
    }

    /// And when a restart sends it again, below its cut.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_message_sent_again_by_a_restart_keeps_who_sent_it() {
        let rig = Rig::new();
        for (id, by_agent) in [("m-1", true), ("m-2", false)] {
            let first = SessionMessageEntry { by_agent, ..rig.handle.user_entry(id, "first", now_ms()) };
            rig.handle.doc.push_message(&first).unwrap();
            let fork = zeron_doc::FreshFork { through: Some(id.into()), pending: true, prior: None };
            assert!(rig.handle.resend_user_message(&fork, id, "again", now_ms()).unwrap().is_some(), "{id}: the premise");
            assert_eq!(rig.shown("again").last().map(String::as_str), Some(id));
            assert_eq!(rig.handle.doc.read_entry(id).unwrap().unwrap().by_agent, by_agent, "{id}");
        }
        rig.close().await;
    }

    /// A message that doesn't say who sent it (an older engine wrote it) is
    /// not an agent's to say again, unless it is headed as one.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn an_unmarked_message_is_not_an_agents() {
        let rig = Rig::new();
        let headed = zeron_proto::agent_messages::agent_message("Asker (asker)", "asker", "headed");
        rig.handle.write_user_message("m-1", "plain", now_ms()).unwrap();
        rig.handle.write_user_message("m-2", &headed, now_ms()).unwrap();
        let taken = |id: &str, words: &str| {
            id_taken(&rig.handle, &lock(&rig.handle.under_way), None, &Rig::run("c-1", id, words).payload).unwrap()
        };
        assert!(taken("m-1", "plain"));
        assert!(!taken("m-2", &headed));
        assert!(taken("m-2", "other"));
        rig.close().await;
    }

    /// Nor where only its files tell the two apart.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_row_with_files_is_not_taken_for_an_agents_same_words() {
        let rig = Rig::new();
        rig.send(&SessionCommandEntry { by_agent: true, ..Rig::run("c-1", "m-1", "look") });
        assert_eq!(rig.resolved("c-1").await.0, SessionCommandStatus::Applied);
        rig.until("the agent's is over", || !rig.core.sessions.turn_in_flight(CHAT) && rig.was_told("look") == 1).await;
        rig.handle.doc.push_queued(&Rig::row("m-1", "look", &["/tmp/a.png"])).unwrap();
        rig.host().drain_queue(&rig.handle).await;
        rig.until("the row runs", || rig.was_told("a.png") == 1).await;
        assert_eq!(rig.shown("look"), ["m-1"]);
        let users = rig.users();
        assert!(users.len() == 2 && users[1] != "m-1", "{users:?}");
        rig.close().await;
    }

    /// An agent's own, sent again with its files and held for the turn's end,
    /// is the one shown already, and stays so when a Stop cancels it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn an_agents_own_held_again_with_files_is_shown_once_by_a_stop() {
        let rig = Rig::new();
        rig.handle.queue_paused.store(true, Ordering::Release);
        let shown = SessionMessageEntry { by_agent: true, ..rig.handle.user_entry("m-1", "look", now_ms()) };
        rig.handle.doc.push_message(&shown).unwrap();
        let SessionCommandPayload::Run { request, .. } = Rig::run("c-1", "m-1", "look").payload else {
            unreachable!()
        };
        let again = QueuedMessage { by_agent: true, ..Rig::row("m-1", "look", &["/tmp/a.png"]) };
        lock(&rig.handle.held_sends).insert(again.key(), request);
        rig.handle.doc.push_queued(&again).unwrap();
        rig.host().cancel_held_sends(&rig.handle);
        assert!(rig.handle.doc.read_queue().unwrap().is_empty() && lock(&rig.handle.held_sends).is_empty());
        assert_eq!(rig.users(), ["m-1"]);
        rig.close().await;
    }

    /// A Stop knows a message by the id it was sent under: it cancels one
    /// that goes under a new id all the same, marked before it does or after,
    /// or in the queue, and leaves no mark. And one sent before a Stop is no
    /// later turn that makes the Stop moot.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_stop_finds_a_message_under_its_new_id() {
        for when in ["before", "after", "in the queue", "running"] {
            let rig = Rig::new();
            rig.send(&SessionCommandEntry { by_agent: true, ..Rig::run("c-1", "m-1", "AGENTS") });
            assert_eq!(rig.resolved("c-1").await.0, SessionCommandStatus::Applied);
            rig.until("the agent's is over", || !rig.core.sessions.turn_in_flight(CHAT) && rig.was_told("AGENTS") == 1).await;
            let last = rig.handle.doc.read_entries().unwrap().last().unwrap().id.clone();
            let cancelled = |host: &DocHost| assert!(host.cancel_pending_prompt(CHAT, "c-2", "m-1").unwrap());
            let held_back = rig.handle.command_drain_lock.lock().await;
            let theirs = Rig::run("c-2", "m-1", "hold: THEIRS");
            rig.send(&theirs);
            match when {
                "before" => cancelled(rig.host()),
                "after" => {
                    let host = rig.host().clone();
                    *lock(&rig.host().inner.cancel_seam) = Some(Arc::new(move |seam| {
                        if seam == CancelSeam::Renamed {
                            cancelled(&host);
                        }
                    }));
                }
                "in the queue" => {
                    rig.pause().await;
                    rig.handle.doc.push_queued(&rig.held(&theirs)).unwrap();
                    cancelled(rig.host());
                    // Claimed as a drain claims it: another looking on (the
                    // turn before's, a row's) takes one marked and unclaimed
                    // for a crash's, and refuses it.
                    lock(&rig.host().inner.executing).insert("c-2".into());
                    rig.core.doc_host.inner.store.mark_processed("c-2").unwrap();
                    rig.host().resolve_command(&rig.handle, "c-2", SessionCommandStatus::Applied, Some(HELD_FOR_TURN));
                    lock(&rig.host().inner.executing).remove("c-2");
                    assert!(rig.marked("c-2"), "the premise");
                    rig.handle.queue_paused.store(false, Ordering::Release);
                    rig.host().drain_queue(&rig.handle).await;
                }
                _ => {}
            }
            drop(held_back);
            assert_eq!(rig.resolved("c-2").await.0, SessionCommandStatus::Applied, "{when}");
            if when == "running" {
                rig.until("theirs runs", || rig.was_told("THEIRS") == 1 && rig.core.sessions.turn_in_flight(CHAT)).await;
                rig.send(&SessionCommandEntry {
                    payload: SessionCommandPayload::Interrupt {},
                    based_on: Some(zeron_doc::CommandBasedOn { turn_id: Some(last), ..Default::default() }),
                    ..pending_steer("c-3", "c-3", false)
                });
                assert_eq!(rig.resolved("c-3").await.0, SessionCommandStatus::Applied);
                rig.until("it stops", || !rig.core.sessions.turn_in_flight(CHAT)).await;
            } else {
                rig.until("the mark is spent", || !rig.marked("c-2")).await;
                assert_eq!(rig.was_told("THEIRS"), 0, "{when}");
            }
            rig.close().await;
        }
    }

    /// Not where the words shown are someone's own: said anew under its id
    /// (the pill node's, its rules said again), it is that message still. An
    /// agent's sent under it and never shown is no reason, whatever became of
    /// it, not even one in the same words: that is refused too. Nor need the
    /// chat have a command that says whose they are: what the queue sent has
    /// none, and what came by relay has none yet.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_message_said_anew_keeps_its_id() {
        for theirs in ["by row", "by relay", "from the queue"] {
            for (agents, words) in ["refused", "refused by relay", "refused by relay, its row here", "expired", "expired by relay"]
                .into_iter()
                .flat_map(|agents| [(agents, "unseen"), (agents, "first")])
            {
                let what = format!("{agents}, in the words {words}, theirs {theirs}");
                let rig = Rig::new();
                rig.says("by row", "c-0", "m-0", "before").await;
                rig.says(theirs, "c-1", "m-1", "first").await;
                let mut sent = SessionCommandEntry { by_agent: true, ..Rig::run("c-2", "m-1", words) };
                if agents.starts_with("expired") {
                    sent.expires_at = Some(1);
                }
                match agents {
                    "refused" => {
                        rig.send(&sent);
                        assert_eq!(rig.resolved("c-2").await.1.as_deref(), Some(ID_TAKEN), "{what}");
                    }
                    "expired" => {
                        rig.send(&sent);
                        assert_eq!(rig.resolved("c-2").await.0, SessionCommandStatus::Expired, "{what}");
                    }
                    _ => {
                        rig.host().ingest_relayed_command(CHAT, sent.clone()).await.unwrap();
                        if agents.ends_with("here") {
                            rig.send(&sent);
                            assert_ne!(rig.resolved("c-2").await.1.as_deref(), Some(ID_TAKEN), "the premise");
                        }
                    }
                }
                rig.says(theirs, "c-3", "m-1", "anew").await;
                assert_eq!(rig.users(), ["m-0", "m-1"], "{what}");
                assert_eq!((rig.was_told("unseen"), rig.was_told("first")), (0, 1), "{what}");
                rig.close().await;
            }
        }
    }

    /// Nor is an agent's that came first and left nothing, though it said what
    /// the message then says.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn an_agents_send_that_left_nothing_is_not_whose_words_are_shown() {
        for relayed in [false, true] {
            for agents in ["expired", "only for a turn that is over"] {
                let what = format!("{agents}, relayed: {relayed}");
                let rig = Rig::new();
                rig.says("by row", "c-0", "m-0", "before").await;
                let mut sent = SessionCommandEntry { by_agent: true, ..Rig::steer("c-1", "m-1", "first") };
                if agents == "expired" {
                    sent.expires_at = Some(1);
                } else if let SessionCommandPayload::Steer { only_if_running, .. } = &mut sent.payload {
                    *only_if_running = true;
                }
                if relayed {
                    rig.host().ingest_relayed_command(CHAT, sent).await.unwrap();
                } else {
                    rig.send(&sent);
                    assert!(matches!(
                        rig.resolved("c-1").await.0,
                        SessionCommandStatus::Expired | SessionCommandStatus::Rejected
                    ));
                }
                rig.says("from the queue", "c-2", "m-1", "first").await;
                rig.says("from the queue", "c-3", "m-1", "anew").await;
                assert_eq!(rig.users(), ["m-0", "m-1"], "{what}");
                rig.close().await;
            }
        }
    }

    /// Its own message is an agent's to send again at any time: also between
    /// the end of the first and the word of how it ended.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn an_agent_says_its_own_again_as_the_first_ends() {
        let rig = Rig::new();
        let again = Arc::new(Mutex::new(None));
        let (answer, once_told) = (again.clone(), rig.once_told("mine"));
        rig.as_the_next_executes(move |host| {
            let sent = host.queue_agent_command(CHAT, Rig::run("c-2", "m-1", "mine").payload);
            *lock(&answer) = Some(sent.map_err(|err| err.to_string()));
            once_told();
        });
        rig.send(&SessionCommandEntry { by_agent: true, ..Rig::run("c-1", "m-1", "mine") });
        rig.until("said again", || lock(&again).is_some()).await;
        assert!(matches!(*lock(&again), Some(Ok(_))), "{:?}", lock(&again));
        rig.until("both run", || rig.was_told("mine") == 2).await;
        assert_eq!(rig.shown("mine"), ["m-1"]);
        rig.close().await;
    }

    /// Also where the first is shown and its row doesn't say yet how it ended,
    /// as a device that isn't the chat's host may see it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn an_agent_says_its_own_again_while_the_first_is_pending() {
        let rig = Rig::new();
        let no_drain = rig.handle.command_drain_lock.lock().await;
        let shown = SessionMessageEntry { by_agent: true, ..rig.handle.user_entry("m-1", "mine", now_ms()) };
        rig.handle.doc.push_message(&shown).unwrap();
        rig.send(&Rig::agents(Rig::run("c-1", "m-1", "mine")));
        let again = |words| rig.host().queue_agent_command(CHAT, Rig::run("c-2", "m-1", words).payload);
        assert!(matches!(again("other"), Err(EngineError::Other(why)) if why == ID_TAKEN));
        again("mine").unwrap();
        let once_told = rig.once_told("mine");
        rig.as_the_next_executes(move |_| once_told());
        drop(no_drain);
        rig.until("both run", || rig.was_told("mine") == 2).await;
        assert_eq!((rig.shown("mine"), rig.was_told("other")), (vec!["m-1".to_owned()], 0));
        rig.close().await;
    }

    /// A message relayed right behind an agent's under its id is shown, though
    /// the agent's own row is here and still pending, as it runs or waits.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_message_relayed_behind_an_agents_whose_row_is_here_is_shown() {
        for waits in [false, true] {
            let rig = Rig::new();
            let sent = now_ms();
            let run = |ago, id, message, words| SessionCommandEntry { issued_at: sent - ago, ..Rig::run(id, message, words) };
            if waits {
                rig.send(&run(3000, "c-0", "m-0", "hold: busy"));
                assert_eq!(rig.resolved("c-0").await.0, SessionCommandStatus::Applied);
                rig.until("busy", || rig.was_told("busy") == 1 && rig.core.sessions.turn_in_flight(CHAT)).await;
            }
            let held_back = rig.handle.command_drain_lock.lock().await;
            let agents = Rig::agents(run(2000, "c-1", "m-1", "AGENTS"));
            // Its row comes as its relay has its turn: no drain runs it before.
            let (rows, row, once) = (rig.handle.clone(), agents.clone(), AtomicBool::new(false));
            *lock(&rig.host().inner.cancel_seam) = Some(Arc::new(move |seam| {
                if seam == CancelSeam::Relayed && !once.swap(true, Ordering::AcqRel) {
                    rows.doc.queue_command(&row).unwrap();
                }
            }));
            // One after the other, each in line for the lock before the next.
            let mut relays = Vec::new();
            for entry in [agents.clone(), run(1000, "c-2", "m-1", "THEIRS")] {
                let host = rig.host().clone();
                relays.push(tokio::spawn(async move { host.ingest_relayed_command(CHAT, entry).await.unwrap() }));
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
            drop(held_back);
            for relay in relays {
                assert_eq!(relay.await.unwrap(), "executed", "waits: {waits}");
            }
            assert!(rig.handle.doc.read_commands().unwrap().iter().any(|c| c.id == "c-1"), "the premise");
            if waits {
                assert_eq!(rig.handle.doc.read_queue().unwrap().len(), 2, "both wait");
                rig.core.sessions.interrupt(CHAT).await.unwrap();
            }
            rig.until("both run", || rig.was_told("AGENTS") == 1 && rig.was_told("THEIRS") == 1).await;
            assert_eq!(rig.shown("AGENTS"), ["m-1"], "waits: {waits}");
            let theirs = rig.shown("THEIRS");
            assert!(theirs.len() == 1 && theirs[0] != "m-1", "waits: {waits}: {theirs:?}");
            rig.close().await;
        }
    }

    /// Nor is one refused for its id, though a Stop sent after it has acted:
    /// it is not said to be this chat's.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn an_agents_send_under_a_taken_id_is_refused_though_a_stop_cancelled_it() {
        let rig = Rig::new();
        rig.says("by row", "c-0", "m-0", "before").await;
        rig.says("from the queue", "c-1", "m-1", "first").await;
        rig.send(&Rig::run("c-4", "m-2", "hold: busy"));
        assert_eq!(rig.resolved("c-4").await.0, SessionCommandStatus::Applied);
        rig.until("busy", || rig.was_told("busy") == 1 && rig.core.sessions.turn_in_flight(CHAT)).await;
        let no_drain = rig.handle.command_drain_lock.lock().await;
        let agents = SessionCommandEntry { by_agent: true, ..Rig::run("c-2", "m-1", "first") };
        rig.send(&agents);
        rig.send(&SessionCommandEntry { payload: SessionCommandPayload::Interrupt {}, ..pending_steer("c-3", "c-3", false) });
        assert_eq!(rig.resolved("c-3").await.0, SessionCommandStatus::Applied);
        assert!(rig.host().cancelled_by_stop(&rig.handle, &agents).is_some(), "the premise");
        drop(no_drain);
        assert_eq!(rig.resolved("c-2").await, (SessionCommandStatus::Rejected, Some(ID_TAKEN.to_owned())));
        rig.close().await;
    }

    /// A queue row is looked at as it is shown: one with files is not the
    /// agent's that said its bare words under its id.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn an_agents_words_again_never_go_under_the_id_of_a_row_with_files() {
        let rig = Rig::new();
        let agents = |id| SessionCommandEntry { by_agent: true, ..Rig::run(id, "m-1", "look") };
        rig.send(&agents("c-1"));
        assert_eq!(rig.resolved("c-1").await.0, SessionCommandStatus::Applied);
        let taken = || id_taken(&rig.handle, &lock(&rig.handle.under_way), Some("c-2"), &agents("c-2").payload).unwrap();
        assert!(!taken(), "its own, again");
        rig.pause().await;
        rig.handle.doc.push_queued(&Rig::row("m-1", "look", &["/tmp/a.png"])).unwrap();
        assert!(taken());
        rig.close().await;
    }

    /// The new id is that of the command that left the row alone, as noted
    /// then or, since a restart, as its row says: no other agent's still being
    /// executed under the old one, nor any for a person's row.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_row_under_a_new_id_renames_the_send_that_left_it_alone() {
        for (left, by_agent) in [("as noted", true), ("as its row says", true), ("as noted, the row a person's", false), ("by none", false)] {
            let rig = Rig::new();
            rig.handle.queue_paused.store(true, Ordering::Release);
            let no_drain = rig.handle.command_drain_lock.lock().await;
            let shown = SessionMessageEntry { by_agent: !by_agent, ..rig.handle.user_entry("m-1", "SHOWN", now_ms()) };
            rig.handle.doc.push_message(&shown).unwrap();
            let first = Rig::agents(Rig::run("c-1", "m-1", "HELD"));
            // (No earlier than the row, whose time does not tell them apart.)
            let second = SessionCommandEntry { issued_at: first.issued_at, ..Rig::agents(Rig::run("c-2", "m-1", "HELD")) };
            for sent in [&first, &second] {
                lock(&rig.host().inner.executing).insert(sent.id.clone());
                rig.send(sent);
            }
            let row = QueuedMessage { by_agent, ..rig.held(&first) };
            if left.starts_with("as noted") {
                // (The agent's own, which a person's row is not.)
                let by = LeftBy { command: "c-1".into(), row: QueuedRowKey { by_agent: true, ..row.key() } };
                lock(&rig.handle.left_rows).insert("m-1".into(), vec![by]);
            } else {
                rig.host().resolve_command(&rig.handle, "c-1", SessionCommandStatus::Applied, Some(HELD_FOR_TURN));
            }
            rig.handle.doc.push_queued(&row).unwrap();
            let row = rig.host().take_row(&rig.handle, &rig.key("m-1")).unwrap().unwrap();
            assert_ne!(row.id, "m-1", "{left}");
            let renamed: Vec<String> = lock(&rig.handle.renamed_sends).iter().map(|(sent, _)| sent.clone()).collect();
            assert_eq!(renamed, if by_agent { vec!["c-1"] } else { Vec::new() }, "{left}");
            drop(row);
            lock(&rig.host().inner.executing).clear();
            drop(no_drain);
            rig.close().await;
        }
    }

    /// An agent's run goes in the folder this host has for the chat, whatever
    /// the engine it asked took it for. Anyone else's goes where it says.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn an_agents_run_goes_in_the_folder_its_host_has_for_the_chat() {
        let rig = Rig::new();
        let folder = |name: &str| {
            let at = rig._dir.path().join(name);
            std::fs::create_dir_all(&at).unwrap();
            at.to_string_lossy().into_owned()
        };
        let (set, other) = (folder("set"), folder("other"));
        let device = rig.host().device_id().to_owned();
        rig.core.workspace.create_chat(CHAT, None, Some(&device), None, Some(set.clone())).unwrap();
        // An engine from before the mark says it is an agent's by its first line alone.
        let headed = zeron_proto::agent_messages::agent_message("Asker (asker)", "asker", "older");
        for (id, words, by_agent, runs_in) in
            [("agents", "agents", true, &set), ("persons", "persons", false, &other), ("older", &headed, false, &set)]
        {
            let mut run = SessionCommandEntry { by_agent, ..Rig::run(id, id, words) };
            if let SessionCommandPayload::Run { request, .. } = &mut run.payload {
                request.cwd = other.clone();
            }
            rig.send(&run);
            assert_eq!(rig.resolved(id).await.0, SessionCommandStatus::Applied);
            rig.until(id, || rig.was_told(id) == 1).await;
            assert_eq!(lock(&rig.folders).last(), Some(runs_in), "{id}");
        }
        rig.close().await;
    }

    /// An answer to a question whose run is gone begins a turn: another
    /// chat's agent's says who it is from, as its message would, and the
    /// person's is as it was.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn an_agents_answer_to_a_gone_run_names_its_chat() {
        use zeron_proto::agent_messages::agent_message_sender;
        let rig = Rig::new();
        rig.send(&Rig::run("c-1", "m-1", "first"));
        assert_eq!(rig.resolved("c-1").await.0, SessionCommandStatus::Applied);
        rig.until("the first runs", || rig.was_told("first") == 1).await;
        let by = zeron_doc::AnsweredBy { chat_id: "asker".into(), label: "Asker (asker)".into() };
        for (request, from) in [("q-1", Some(by)), ("q-2", None)] {
            let question = serde_json::json!({
                "id": "q", "header": "Pick", "question": "Which one?", "options": [], "multiSelect": false,
            });
            rig.handle
                .doc
                .push_message(&SessionMessageEntry {
                    id: format!("asked-{request}"),
                    role: MessageRole::Assistant,
                    parts: vec![MessagePart::Input {
                        id: request.into(),
                        request_id: request.into(),
                        questions: vec![serde_json::from_value(question).unwrap()],
                        resolved: false,
                        answers: None,
                    }],
                    created_at: now_ms(),
                    device_id: "host".into(),
                    status: Some(MessageStatus::Complete),
                    continuation_of: None,
                    duration_ms: None,
                    by_agent: false,
                })
                .unwrap();
            let id = format!("c-{request}");
            rig.send(&SessionCommandEntry {
                payload: SessionCommandPayload::RespondInput {
                    request_id: request.into(),
                    answers: vec![UserInputAnswer { question_id: "q".into(), labels: vec![format!("words of {request}")] }],
                    answered_by: from.clone(),
                    only_if_asking: false,
                },
                ..pending_steer(&id, &id, false)
            });
            assert_eq!(rig.resolved(&id).await, (SessionCommandStatus::Applied, Some("answered as new turn".into())));
            let words = format!("words of {request}");
            rig.until(request, || rig.was_told(&words) == 1).await;
            let prompt = lock(&rig.told).iter().find(|prompt| prompt.contains(&words)).cloned().unwrap();
            let answer = format!("Answering your earlier question:\nWhich one? — {words}");
            match from {
                Some(by) => {
                    let (sender, body) = agent_message_sender(&prompt).unwrap_or_else(|| panic!("{prompt}"));
                    assert_eq!((sender.chat_id, body), (by.chat_id, answer.as_str()));
                }
                None => assert_eq!(prompt, answer),
            }
        }
        rig.close().await;
    }

    /// An answer let past only for the run that asked begins no turn once that
    /// run is gone, and leaves the question open for one that may.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn an_answer_for_the_run_that_asked_alone_begins_no_turn() {
        let rig = Rig::new();
        rig.send(&Rig::run("c-1", "m-1", "first"));
        assert_eq!(rig.resolved("c-1").await.0, SessionCommandStatus::Applied);
        rig.until("the first runs", || rig.was_told("first") == 1).await;
        let question = serde_json::json!({
            "id": "q", "header": "Pick", "question": "Which one?", "options": [], "multiSelect": false,
        });
        let asked = MessagePart::Input {
            id: "q-1".into(),
            request_id: "q-1".into(),
            questions: vec![serde_json::from_value(question).unwrap()],
            resolved: false,
            answers: None,
        };
        let entry = SessionMessageEntry {
            id: "asked".into(),
            role: MessageRole::Assistant,
            parts: vec![asked],
            status: Some(MessageStatus::Complete),
            ..rig.handle.user_entry("asked", "", now_ms())
        };
        rig.handle.doc.push_message(&entry).unwrap();
        let open = || {
            let entries = rig.handle.doc.read_entries().unwrap();
            entries.iter().flat_map(|e| &e.parts).any(|p| matches!(p, MessagePart::Input { resolved: false, .. }))
        };
        let answer = |id: &str, only: bool| SessionCommandEntry {
            // As it comes: the one who lets it past says so by this name.
            payload: serde_json::from_value(serde_json::json!({
                "kind": "respondInput", "requestId": "q-1", "onlyIfAsking": only,
                "answers": [{ "questionId": "q", "labels": [format!("words of {id}")] }],
            }))
            .unwrap(),
            ..pending_steer(id, id, false)
        };
        rig.send(&answer("c-2", true));
        assert_eq!(rig.resolved("c-2").await, (SessionCommandStatus::Rejected, Some("the run that asked is gone".into())));
        assert!(open(), "its question was closed");
        // Whoever queued it can learn so, and an agent may ask.
        let outcome = async |command: &str| {
            let asked = serde_json::json!({ "chatId": CHAT, "commandId": command });
            let rpc = rig.core.rpc_service();
            let asking = zeron_rpc::RpcService::handle(&*rpc, zeron_rpc::methods::COMMAND_OUTCOME, asked);
            match zeron_rpc::with_caller(zeron_rpc::Caller::Agent { chat: None }, asking).await {
                Ok(zeron_rpc::RpcReply::Value(outcome)) => outcome,
                _ => panic!("{command}: no outcome"),
            }
        };
        assert!(zeron_rpc::agent_allowed(zeron_rpc::methods::COMMAND_OUTCOME));
        assert_eq!(outcome("c-2").await, serde_json::json!({ "status": "rejected", "resolution": "the run that asked is gone" }));
        assert_eq!(outcome("no-such").await, serde_json::json!({ "status": null, "resolution": null }));
        rig.send(&answer("c-3", false));
        assert_eq!(rig.resolved("c-3").await, (SessionCommandStatus::Applied, Some("answered as new turn".into())));
        rig.until("the other runs", || rig.was_told("words of c-3") == 1).await;
        assert!(!open());
        assert_eq!(rig.was_told("words of c-2"), 0, "a turn was begun with it");
        rig.close().await;
    }

    /// A chat with no folder of its own that comes back with no run to go by
    /// (the engine was started again) runs in its project's.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_revived_chat_with_no_folder_runs_in_its_projects() {
        let rig = Rig::new();
        let project = rig._dir.path().join("project").to_string_lossy().into_owned();
        std::fs::create_dir_all(&project).unwrap();
        let device = rig.host().device_id().to_owned();
        let workspace = &rig.core.workspace;
        workspace.create_space("space", &device, &project, None, false).unwrap();
        workspace.create_chat(CHAT, Some("space"), None, None, Some(String::new())).unwrap();
        assert_eq!(workspace.chat(CHAT).unwrap().unwrap().cwd.as_deref(), Some(""), "the premise");
        rig.send(&Rig::steer("c-1", "m-1", "go on"));
        assert_eq!(rig.resolved("c-1").await.0, SessionCommandStatus::Applied);
        rig.until("it runs", || rig.was_told("go on") == 1).await;
        assert_eq!(*lock(&rig.folders), [project]);
        rig.close().await;
    }

    /// A Stop finds a run still pending that is past its dispatch, and marks
    /// its message: the run began, so nothing takes the mark, and it goes as
    /// the run is resolved. The message sent again under its id runs, where a
    /// mark left behind would have dropped it without a word. So of one run by
    /// relay, whose row lands meanwhile or is still to.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_stop_too_late_to_drop_a_run_never_drops_the_message_sent_again() {
        for (relayed, lands) in [(false, false), (true, true), (true, false)] {
            let rig = Rig::new();
            let first = Rig::run("c-1", "m-1", "hold: first");
            let row = first.clone();
            rig.as_the_next_executes(move |host| {
                if lands {
                    host.open_local(CHAT).unwrap().doc.queue_command(&row).unwrap();
                }
                assert!(host.cancel_pending_prompt(CHAT, "c-1", "m-1").unwrap(), "still pending");
                assert!(host.sessions().unwrap().cancelled_with_command(CHAT, "c-1").is_some(), "the premise");
            });
            if relayed {
                assert_eq!(rig.host().ingest_relayed_command(CHAT, first).await.unwrap(), "executed");
            } else {
                rig.send(&first);
                assert_eq!(rig.resolved("c-1").await, (SessionCommandStatus::Applied, None));
            }
            rig.until("the mark is spent", || !rig.marked("c-1")).await;
            rig.until("the first runs", || rig.was_told("first") == 1).await;
            // What it began is the Stop's to end.
            assert!(rig.core.sessions.interrupt(CHAT).await.unwrap());
            assert!(!rig.host().cancel_pending_prompt(CHAT, "c-1", "m-1").unwrap() || relayed, "over by now");
            rig.until("the later Stop leaves no mark", || !rig.marked("c-1")).await;
            rig.runs_again("m-1", "again").await;
            rig.close().await;
        }
    }

    /// The same of the user's Stop, a command of its own: it gives up waiting
    /// for a run that is slow to be resolved, and cancels it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn an_interrupt_too_late_to_drop_a_run_never_drops_the_message_sent_again() {
        let rig = Rig::new();
        let executed = Arc::new(AtomicBool::new(false));
        rig.as_the_next_executes({
            let executed = executed.clone();
            move |host| {
                executed.store(true, Ordering::Release);
                // In place: see `once_told`.
                tokio::task::block_in_place(|| {
                    let by = std::time::Instant::now() + std::time::Duration::from_secs(20);
                    while host.sessions().unwrap().cancelled_with_command(CHAT, "c-1").is_none() {
                        assert!(std::time::Instant::now() < by, "the Stop never marked it");
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                });
            }
        });
        rig.send(&Rig::run("c-1", "m-1", "hold: first"));
        rig.until("dispatched", || executed.load(Ordering::Acquire)).await;
        rig.send(&SessionCommandEntry {
            payload: SessionCommandPayload::Interrupt {},
            ..pending_steer("c-stop", "m-stop", false)
        });
        assert_eq!(rig.resolved("c-1").await.0, SessionCommandStatus::Applied);
        assert_eq!(rig.resolved("c-stop").await.0, SessionCommandStatus::Applied);
        rig.until("the mark is spent", || !rig.marked("c-1")).await;
        rig.runs_again("m-1", "again").await;
        rig.close().await;
    }

    /// A steer only for the running turn that fails on its way, a Stop having
    /// marked it just before, is dispatched by nobody: its mark goes with it,
    /// and that of another command that sends the same message stays.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_failed_steer_only_for_the_running_turn_leaves_no_cancelled_mark() {
        let chat = "chat-failed-steer-mark";
        let rig = Rig::on(chat, Some(Arc::new(tokio::sync::Notify::new())));
        rig.send(&Rig::run("c-1", "m-1", "hold: first"));
        rig.until("the turn runs", || rig.was_told("hold: first") == 1 && rig.core.sessions.turn_in_flight(chat)).await;
        let mut live = pending_steer("c-live", "m-live", true);
        let SessionCommandPayload::Steer { keep_if_orphaned, .. } = &mut live.payload else { unreachable!() };
        *keep_if_orphaned = false;
        crate::sessions::as_a_steers_write_fails(chat, "m-live", {
            let sessions = rig.core.sessions.clone();
            move || {
                for command in ["c-live", "c-again"] {
                    sessions.cancel_sent_command(chat, command, "m-live");
                }
            }
        });
        assert!(rig.host().execute(&rig.core.sessions, &rig.handle, &live).await.is_err(), "the premise");
        let marked = |command: &str| rig.core.sessions.cancelled_with_command(chat, command).is_some();
        assert!(!marked("c-live"), "its mark went with it");
        assert!(marked("c-again"), "another's is left for its own dispatch");
        rig.close().await;
    }

    /// A run is resolved between a Stop's look at it and the mark the Stop
    /// leaves: nobody else is left to spend the mark, so the Stop does.
    #[tokio::test]
    async fn a_run_resolved_as_a_stop_marks_it_leaves_no_mark() {
        for relayed in [false, true] {
            let rig = Rig::new();
            // No prompt is executed while this is held.
            let held_back = rig.handle.command_drain_lock.lock().await;
            rig.send(&Rig::run("c-1", "m-1", "first"));
            let (host, handle) = (rig.host().clone(), rig.handle.clone());
            *lock(&rig.host().inner.cancel_seam) = Some(Arc::new(move |seam| {
                if seam != CancelSeam::FoundPending {
                    return;
                }
                if relayed {
                    // Over, its row still pending.
                    host.inner.store.mark_processed("c-1").unwrap();
                } else {
                    host.resolve_command(&handle, "c-1", SessionCommandStatus::Applied, None);
                }
            }));
            assert!(rig.host().cancel_pending_prompt(CHAT, "c-1", "m-1").unwrap(), "pending as it looked");
            assert!(!rig.marked("c-1"), "relayed: {relayed}");
            *lock(&rig.host().inner.cancel_seam) = None;
            drop(held_back);
            rig.runs_again("m-1", "again").await;
            assert_eq!(rig.was_told("first"), 0);
            rig.close().await;
        }
    }

    /// A run a Stop cancels before its dispatch never begins, and uses the
    /// mark up: sent again, its message runs.
    #[tokio::test]
    async fn a_run_cancelled_before_its_dispatch_is_dropped_and_leaves_no_mark() {
        let rig = Rig::new();
        let held_back = rig.handle.command_drain_lock.lock().await;
        rig.send(&Rig::run("c-1", "m-1", "first"));
        assert!(rig.host().cancel_pending_prompt(CHAT, "c-1", "m-1").unwrap());
        assert!(rig.marked("c-1"), "kept for its dispatch");
        drop(held_back);
        rig.host().drain_commands(&rig.handle).await;
        assert_eq!(rig.resolved("c-1").await.0, SessionCommandStatus::Applied);
        rig.until("the mark is spent", || !rig.marked("c-1")).await;
        rig.runs_again("m-1", "again").await;
        assert_eq!(rig.was_told("first"), 0, "never begun");
        rig.close().await;
    }

    /// A send held for the turn's end is applied, and still on its way: a
    /// Stop's mark on it stays with its row, and drops it as the row is
    /// delivered once the turn is over.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_held_send_keeps_the_mark_that_drops_it_at_the_turns_end() {
        let rig = Rig::new();
        rig.send(&Rig::run("c-1", "m-1", "hold: first"));
        rig.until("the turn runs", || rig.was_told("first") == 1 && rig.core.sessions.turn_in_flight(CHAT)).await;
        assert_eq!(rig.resolved("c-1").await.0, SessionCommandStatus::Applied);
        rig.as_the_next_executes(|host| assert!(host.cancel_pending_prompt(CHAT, "c-2", "m-2").unwrap()));
        // The agent takes no steers: this one waits for the turn's end.
        rig.send(&Rig::steer("c-2", "m-2", "second"));
        assert_eq!(rig.resolved("c-2").await.1.as_deref(), Some(HELD_FOR_TURN));
        // Its outcome is written, and what is done after that with it.
        drop(rig.handle.command_drain_lock.lock().await);
        assert!(rig.queued("m-2") && rig.marked("c-2"), "its row's, and its mark with it");
        // A host's own stop: the queue is not cleared by it.
        assert!(rig.core.sessions.interrupt(CHAT).await.unwrap());
        rig.until("the row went", || !rig.queued("m-2") && !rig.marked("c-2")).await;
        rig.runs_again("m-3", "third").await;
        assert_eq!(rig.was_told("second"), 0, "stopped before it began");
        rig.runs_again("m-2", "again").await;
        rig.close().await;
    }

    /// A send a Stop marks while it is pending is shown once and never runs: a
    /// run or a steer, a person's or an agent's, with files or without. Marked
    /// before it is held for the turn's end, it never is. Marked in the queue,
    /// by a Stop that clears none of the held ones, it is so however its row
    /// then leaves.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_send_held_after_the_stop_that_cancelled_it_is_shown_once_unrun() {
        for way in ["never held", "the drain", "sent now", "steered now"] {
            for (kind, by_agent, file) in
                [("run", false, false), ("run", true, false), ("steer", false, false), ("steer", true, false), ("steer", false, true)]
            {
                let what = format!("{way}, {kind}, an agent's: {by_agent}, with a file: {file}");
                let rig = Rig::new();
                // (A run is held for a turn that began only after it was sent.)
                let sent = now_ms();
                rig.send(&SessionCommandEntry { issued_at: sent - 3000, ..Rig::run("c-1", "m-1", "hold: first") });
                rig.until("the turn runs", || rig.was_told("first") == 1 && rig.core.sessions.turn_in_flight(CHAT)).await;
                assert_eq!(rig.resolved("c-1").await.0, SessionCommandStatus::Applied, "{what}");

                let held_back = rig.handle.command_drain_lock.lock().await;
                let mut second = match kind {
                    "run" => Rig::run("c-2", "m-2", "second"),
                    _ => Rig::steer("c-2", "m-2", "second"),
                };
                (second.by_agent, second.issued_at) = (by_agent, sent - 2000);
                if file && let SessionCommandPayload::Steer { attachments, .. } = &mut second.payload {
                    attachments.push("/tmp/a.png".into());
                }
                let held = way != "never held";
                if held {
                    rig.as_the_next_executes(|host| assert!(host.cancel_pending_prompt(CHAT, "c-2", "m-2").unwrap()));
                }
                rig.send(&second);
                if !held {
                    // The Stop, which finds it pending, and none held yet.
                    assert!(rig.host().cancel_pending_prompt(CHAT, "c-2", "m-2").unwrap(), "{what}");
                    let _no_drain = rig.handle.drain_lock.lock().await;
                    rig.host().cancel_held_sends(&rig.handle);
                }
                drop(held_back);
                rig.host().drain_commands(&rig.handle).await;
                let why = if held { HELD_FOR_TURN } else { CANCELLED_BY_STOP };
                assert_eq!(rig.resolved("c-2").await.1.as_deref(), Some(why), "{what}");
                // Its outcome is written, and what is done after that with it.
                drop(rig.handle.command_drain_lock.lock().await);
                assert_eq!((rig.queued("m-2"), rig.marked("c-2")), (held, held), "{what}: the premise");
                assert_eq!(rig.users().len(), if held { 1 } else { 2 }, "{what}: shown at once where it is not held");

                if way != "the drain" {
                    rig.pause().await;
                }
                assert!(rig.core.sessions.interrupt(CHAT).await.unwrap(), "{what}");
                rig.until(&what, || !rig.core.sessions.turn_in_flight(CHAT)).await;
                match way {
                    "sent now" => assert!(!rig.host().send_queued_now(CHAT, "m-2").await.unwrap(), "{what}"),
                    "steered now" => assert!(!rig.host().steer_queued_now(CHAT, "m-2").await.unwrap(), "{what}"),
                    _ => {}
                }
                rig.until(&what, || !rig.queued("m-2") && !rig.marked("c-2")).await;
                // No delivery is under way once this is had.
                drop(rig.handle.drain_lock.lock().await);
                assert_eq!(rig.users(), ["m-1", "m-2"], "{what}: shown once");
                let shown = rig.handle.doc.read_entry("m-2").unwrap().unwrap();
                let said = if file { queued_message_prompt("second", &["/tmp/a.png".to_owned()]) } else { "second".to_owned() };
                assert_eq!(rig.shown(&said), ["m-2"], "{what}: as it would have been sent");
                assert_eq!(shown.by_agent, by_agent, "{what}");
                assert_eq!(shown.created_at, second.issued_at, "{what}: when it was sent");
                rig.never_told("second", &what).await;
                assert_eq!(rig.users(), ["m-1", "m-2", "m-last"], "{what}");
                rig.close().await;
            }
        }
    }

    /// A send a Stop marks while it is pending, and that comes to be held for
    /// the turn's end only once the Stop has frozen the queue, leaves it frozen:
    /// what else waits there goes out with the next send someone makes, and not
    /// before. It is no row of that queue itself, to be edited there in vain or
    /// to run once a restart has forgotten the Stop: it is shown unrun, and
    /// said again it runs. One made after the Stop thaws the queue.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_send_held_after_the_stop_that_cancelled_it_leaves_the_queue_frozen() {
        for (kind, stopped) in [("run", true), ("steer", true), ("run", false), ("steer", false)] {
            let what = format!("{kind}, stopped: {stopped}");
            let rig = Rig::new();
            let sent = rig.works().await;
            let other = rig.host().queue_message(CHAT, "other", Vec::new()).unwrap();

            let held_back = rig.handle.command_drain_lock.lock().await;
            // (A run is held for a turn that began only after it was sent.)
            rig.send(&SessionCommandEntry { issued_at: sent + 1000, ..Rig::prompt(kind, "c-2", "m-2", "second") });
            if stopped {
                assert!(rig.host().cancel_pending_prompt(CHAT, "c-2", "m-2").unwrap(), "{what}");
            }
            // The Stop has frozen the queue, and waits for the turn to end.
            rig.pause().await;
            drop(held_back);
            rig.host().drain_commands(&rig.handle).await;
            let why = if stopped { CANCELLED_BY_STOP } else { HELD_FOR_TURN };
            assert_eq!(rig.resolved("c-2").await.1.as_deref(), Some(why), "{what}");
            // Its outcome is written, and what is done after that with it.
            drop(rig.handle.command_drain_lock.lock().await);
            assert!(rig.core.sessions.turn_in_flight(CHAT), "{what}: the premise");
            assert_eq!(rig.paused(), stopped, "{what}");
            assert_eq!(rig.queued("m-2"), !stopped, "{what}");
            assert!(!rig.marked("c-2"), "{what}: the mark is spent");
            if stopped {
                assert_eq!(rig.users(), ["m-1", "m-2"], "{what}: shown at once, unrun");
                assert!(!rig.host().update_queued_message(CHAT, "m-2", "reworded").unwrap(), "{what}: no row to edit");
                let edit = rig.host().begin_queued_message_edit(CHAT, "m-2", "here", "editor").await.unwrap();
                assert!(matches!(edit, BeginQueueEditOutcome::Missing), "{what}: nor to hold for an edit");
            }

            assert!(rig.core.sessions.interrupt(CHAT).await.unwrap(), "{what}");
            rig.until(&what, || !rig.core.sessions.turn_in_flight(CHAT)).await;
            if stopped {
                rig.stays_frozen(&other, &what).await;
                rig.a_new_send_thaws(&what).await;
                assert_eq!(rig.was_told("second"), 0, "{what}: stopped before it began");
                rig.runs_again("m-2", "again").await;
            } else {
                rig.until(&what, || rig.was_told("second") == 1 && rig.was_told("other") == 1).await;
            }
            rig.close().await;
        }
    }

    /// Nor does one that finds the turn over and is dropped as it is
    /// dispatched, as a run or as the turn a steer falls back to.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_send_dropped_at_its_dispatch_leaves_the_queue_its_stop_froze() {
        for kind in ["run", "steer"] {
            let rig = Rig::new();
            rig.works().await;
            let other = rig.host().queue_message(CHAT, "other", Vec::new()).unwrap();
            let held_back = rig.handle.command_drain_lock.lock().await;
            rig.send(&Rig::prompt(kind, "c-2", "m-2", "second"));
            assert!(rig.host().cancel_pending_prompt(CHAT, "c-2", "m-2").unwrap(), "{kind}");
            assert!(rig.host().interrupt_and_pause_queue(&rig.core.sessions, &rig.handle).await.unwrap(), "{kind}");
            rig.until(kind, || !rig.core.sessions.turn_in_flight(CHAT)).await;
            drop(held_back);
            rig.host().drain_commands(&rig.handle).await;
            assert_eq!(rig.resolved("c-2").await.0, SessionCommandStatus::Applied, "{kind}");
            rig.stays_frozen(&other, kind).await;
            assert_eq!(rig.users(), ["m-1", "m-2"], "{kind}: shown, unrun");
            rig.a_new_send_thaws(kind).await;
            assert_eq!(rig.was_told("second"), 0, "{kind}: stopped before it began");
            rig.close().await;
        }
    }

    /// Nor does one a run has taken, where the Stop comes before it has thawed
    /// the queue: the freeze is the later of the two.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_stop_that_comes_as_a_send_is_taken_keeps_the_queue_frozen() {
        for kind in ["run", "steer", "taken steer", "steer for the running turn"] {
            let taken = kind != "run" && kind != "steer";
            let rig = Rig::on(CHAT, taken.then(|| Arc::new(tokio::sync::Notify::new())));
            if taken {
                rig.works().await;
            } else {
                rig.says("by row", "c-1", "m-1", "first").await;
            }
            rig.pause().await;
            let other = rig.host().queue_message(CHAT, "other", Vec::new()).unwrap();
            let (host, handle, once) = (rig.host().clone(), rig.handle.clone(), AtomicBool::new(false));
            *lock(&rig.host().inner.cancel_seam) = Some(Arc::new(move |seam| {
                if seam == CancelSeam::Thawing && !once.swap(true, Ordering::AcqRel) {
                    assert!(host.cancel_pending_prompt(CHAT, "c-2", "m-2").unwrap(), "still pending");
                    handle.queue_paused.store(true, Ordering::Release);
                }
            }));
            let mut second = Rig::prompt(if kind == "run" { "run" } else { "steer" }, "c-2", "m-2", "hold: second");
            if kind == "steer for the running turn"
                && let SessionCommandPayload::Steer { only_if_running, .. } = &mut second.payload
            {
                *only_if_running = true;
            }
            rig.send(&second);
            assert_eq!(rig.resolved("c-2").await.0, SessionCommandStatus::Applied, "{kind}");
            assert!(rig.paused(), "{kind}");
            assert!(rig.core.sessions.interrupt(CHAT).await.unwrap(), "{kind}");
            rig.until(kind, || !rig.core.sessions.turn_in_flight(CHAT) && !rig.marked("c-2")).await;
            rig.stays_frozen(&other, kind).await;
            rig.a_new_send_thaws(kind).await;
            rig.close().await;
        }
    }

    /// Nor where the Stop's mark is gone by the time it would thaw the queue:
    /// the mark goes by the message's id, and a steer taken into a turn whose
    /// tool is stopped goes again meanwhile under that id, taking it
    /// ([`SessionsEngine::steer_now_into`]). That the Stop came is not forgotten
    /// with it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_stop_whose_mark_is_taken_meanwhile_keeps_the_queue_frozen() {
        for (kind, stopped) in [
            ("run", true),
            ("steer", true),
            ("taken steer", true),
            ("steer for the running turn", true),
            ("run", false),
            ("taken steer", false),
        ] {
            let what = format!("{kind}, stopped: {stopped}");
            let taken = kind != "run" && kind != "steer";
            let rig = Rig::on(CHAT, taken.then(|| Arc::new(tokio::sync::Notify::new())));
            if taken {
                rig.works().await;
            } else {
                rig.says("by row", "c-1", "m-1", "first").await;
            }
            rig.pause().await;
            let other = rig.host().queue_message(CHAT, "other", Vec::new()).unwrap();
            let (host, handle, once) = (rig.host().clone(), rig.handle.clone(), AtomicBool::new(false));
            let sessions = rig.core.sessions.clone();
            *lock(&rig.host().inner.cancel_seam) = Some(Arc::new(move |seam| {
                if seam == CancelSeam::Thawing && !once.swap(true, Ordering::AcqRel) {
                    if stopped {
                        assert!(host.cancel_pending_prompt(CHAT, "c-2", "m-2").unwrap(), "still pending");
                        assert!(sessions.take_cancelled_message(CHAT, "m-2", &SentBy::default()), "as the steer sent again takes it");
                    }
                    handle.queue_paused.store(true, Ordering::Release);
                }
            }));
            let mut second = Rig::prompt(if kind == "run" { "run" } else { "steer" }, "c-2", "m-2", "hold: second");
            if kind == "steer for the running turn"
                && let SessionCommandPayload::Steer { only_if_running, .. } = &mut second.payload
            {
                *only_if_running = true;
            }
            rig.send(&second);
            assert_eq!(rig.resolved("c-2").await.0, SessionCommandStatus::Applied, "{what}");
            assert!(!rig.marked("c-2"), "{what}: the premise");
            assert_eq!(rig.paused(), stopped, "{what}");
            // (A taken steer is the turn's: with no mark, its end may send it.)
            if !taken {
                assert!(rig.core.sessions.interrupt(CHAT).await.unwrap(), "{what}");
                rig.until(&what, || !rig.core.sessions.turn_in_flight(CHAT)).await;
                if stopped {
                    rig.stays_frozen(&other, &what).await;
                    rig.a_new_send_thaws(&what).await;
                } else {
                    rig.until(&what, || rig.was_told("other") == 1).await;
                }
            }
            rig.close().await;
        }
    }

    /// The Stop as its sender sends it, a command of its own, whichever step of
    /// a send before it it comes at: still to be looked at, about to be held or
    /// dispatched, or taken by a run and about to thaw the queue. The turn is
    /// stopped, the send leaves no row behind, and the queue stays frozen until
    /// someone's next send.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_stop_command_keeps_the_queue_frozen_whenever_the_send_before_it_acts() {
        for (kind, at) in [
            ("run", None),
            ("steer", None),
            ("steer", Some(CancelSeam::Allowed)),
            ("run", Some(CancelSeam::Thawing)),
            ("steer", Some(CancelSeam::Thawing)),
        ] {
            let what = format!("{kind}, the Stop at {at:?}");
            let rig = Rig::new();
            if at == Some(CancelSeam::Thawing) {
                rig.says("by row", "c-1", "m-1", "first").await;
            } else {
                rig.works().await;
            }
            rig.pause().await;
            let other = rig.host().queue_message(CHAT, "other", Vec::new()).unwrap();
            let stop = SessionCommandEntry { payload: SessionCommandPayload::Interrupt {}, ..pending_steer("c-3", "c-3", false) };
            let mut second = Rig::prompt(kind, "c-2", "m-2", "hold: second");
            // (Only an agent's send has that step.)
            second.by_agent = at == Some(CancelSeam::Allowed);
            if let Some(at) = at {
                let (handle, stop, once) = (rig.handle.clone(), stop.clone(), AtomicBool::new(false));
                *lock(&rig.host().inner.cancel_seam) = Some(Arc::new(move |seam| {
                    if seam != at || once.swap(true, Ordering::AcqRel) {
                        return;
                    }
                    // Thawed by another send, say, with the turn still running.
                    handle.queue_paused.store(false, Ordering::Release);
                    handle.doc.queue_command(&stop).unwrap();
                    tokio::task::block_in_place(|| {
                        let by = std::time::Instant::now() + std::time::Duration::from_secs(30);
                        while !handle.queue_paused.load(Ordering::Acquire) {
                            assert!(std::time::Instant::now() < by, "the Stop never froze the queue");
                            std::thread::sleep(std::time::Duration::from_millis(5));
                        }
                    });
                }));
                rig.send(&second);
            } else {
                // The Stop gives up waiting for it.
                let held_back = rig.handle.command_drain_lock.lock().await;
                rig.send(&second);
                rig.send(&stop);
                assert_eq!(rig.resolved("c-3").await.0, SessionCommandStatus::Applied, "{what}");
                assert!(rig.paused() && rig.marked("c-2"), "{what}: the premise");
                drop(held_back);
                rig.host().drain_commands(&rig.handle).await;
            }
            assert_eq!(rig.resolved("c-2").await.0, SessionCommandStatus::Applied, "{what}");
            assert_eq!(rig.resolved("c-3").await.0, SessionCommandStatus::Applied, "{what}");
            rig.until(&what, || !rig.core.sessions.turn_in_flight(CHAT) && !rig.marked("c-2")).await;
            assert!(!rig.queued("m-2"), "{what}");
            assert_eq!(rig.users(), ["m-1", "m-2"], "{what}: shown once");
            rig.stays_frozen(&other, &what).await;
            rig.a_new_send_thaws(&what).await;
            if at != Some(CancelSeam::Thawing) {
                assert_eq!(rig.was_told("second"), 0, "{what}: stopped before it began");
            }
            rig.close().await;
        }
    }

    /// The row `m-2` its `c-2` left in the frozen queue, cancelled by a host's
    /// own stop, which clears none of the held ones.
    async fn leaves_a_cancelled_row(rig: &Rig) {
        let held_back = rig.handle.command_drain_lock.lock().await;
        rig.pause().await;
        let second = Rig::steer("c-2", "m-2", "second");
        rig.send(&second);
        rig.handle.doc.push_queued(&rig.held(&second)).unwrap();
        assert!(rig.host().cancel_pending_prompt(CHAT, "c-2", "m-2").unwrap());
        rig.host().resolve_command(&rig.handle, "c-2", SessionCommandStatus::Applied, Some(HELD_FOR_TURN));
        drop(held_back);
        assert!(rig.paused() && rig.queued("m-2") && rig.marked("c-2"), "the premise");
    }

    /// A send someone makes as a cancelled row is sent or steered now thaws the
    /// queue, and it stays thawed: that row, which no run took, puts back
    /// neither the freeze nor whose turn is running. Until then the freeze
    /// holds: it is not lifted for a row that may yet go nowhere.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_send_made_as_a_cancelled_row_is_sent_now_thaws_the_queue_for_good() {
        for way in ["sent now", "steered now"] {
            let rig = Rig::new();
            rig.works().await;
            leaves_a_cancelled_row(&rig).await;
            rig.host().queue_message(CHAT, "other", Vec::new()).unwrap();
            rig.handle.queue_turn_since.store(now_ms(), Ordering::Release);
            let (host, handle, once) = (rig.host().clone(), rig.handle.clone(), AtomicBool::new(false));
            *lock(&rig.host().inner.cancel_seam) = Some(Arc::new(move |seam| {
                if seam != CancelSeam::Delivering || once.swap(true, Ordering::AcqRel) {
                    return;
                }
                assert!(handle.queue_paused.load(Ordering::Acquire), "frozen for as long as nothing is sent");
                handle.doc.queue_command(&Rig::steer("c-3", "m-3", "third")).unwrap();
                // (The chat's own task may be waiting for the queue, which the
                // row now going out holds: another drain takes the send.)
                let (host, sent_to) = (host.clone(), handle.clone());
                tokio::spawn(async move { host.drain_commands(&sent_to).await });
                tokio::task::block_in_place(|| {
                    let by = std::time::Instant::now() + std::time::Duration::from_secs(30);
                    while handle.queue_paused.load(Ordering::Acquire) {
                        assert!(std::time::Instant::now() < by, "the new send never thawed the queue");
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                });
            }));
            let went = match way {
                "sent now" => rig.host().send_queued_now(CHAT, "m-2").await,
                _ => rig.host().steer_queued_now(CHAT, "m-2").await,
            };
            assert!(!went.unwrap(), "{way}: not sent");
            assert!(!rig.paused(), "{way}: the new send's thaw holds");
            assert_eq!(rig.handle.queue_turn_since.load(Ordering::Acquire), 0, "{way}: nor is the turn the queue's own again");
            assert!(rig.core.sessions.turn_in_flight(CHAT), "{way}: the turn goes on");
            assert_eq!(rig.resolved("c-3").await.1.as_deref(), Some(HELD_FOR_TURN), "{way}");
            assert!(rig.core.sessions.interrupt(CHAT).await.unwrap(), "{way}");
            rig.until(way, || rig.was_told("third") == 1 && rig.was_told("other") == 1).await;
            assert_eq!(rig.was_told("second"), 0, "{way}: never run");
            rig.close().await;
        }
    }

    /// A row that can't be sent now goes back to the head of the queue, which
    /// stays as it was: frozen, and the turn now running still its own.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_row_that_fails_to_be_sent_now_leaves_the_queue_as_it_was() {
        let rig = Rig::new();
        rig.works().await;
        rig.pause().await;
        rig.host().queue_message(CHAT, "other", Vec::new()).unwrap();
        // (Its file is on no device.)
        let row = Rig::row("m-2", "second", &["pending://11111111-aaaa/a.png"]);
        rig.handle.doc.push_queued(&row).unwrap();
        let since = now_ms();
        rig.handle.queue_turn_since.store(since, Ordering::Release);
        assert!(rig.host().send_queued_now(CHAT, "m-2").await.is_err());
        assert_eq!(rig.handle.doc.read_queue().unwrap()[0].id, "m-2", "back, and first");
        assert!(rig.paused(), "still frozen");
        assert_eq!(rig.handle.queue_turn_since.load(Ordering::Acquire), since, "still the queue's turn");
        assert!(rig.core.sessions.turn_in_flight(CHAT), "the turn goes on");
        rig.close().await;
    }

    /// A cancelled row the queue comes to is dropped, and no turn of the
    /// queue's own began with it: the next turn, someone's, is not taken for
    /// one.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_cancelled_row_the_queue_drops_begins_no_turn_of_its_own() {
        let rig = Rig::new();
        rig.says("by row", "c-1", "m-1", "first").await;
        leaves_a_cancelled_row(&rig).await;
        rig.the_queue_goes_out().await;
        // (Nor is another drain at it.)
        drop(rig.handle.drain_lock.lock().await);
        assert_eq!(rig.users(), ["m-1", "m-2"], "shown, unrun");
        assert_eq!(rig.handle.queue_turn_since.load(Ordering::Acquire), 0);
        assert!(!rig.paused() && rig.handle.queue_idle());
        rig.never_told("second", "dropped").await;
        rig.close().await;
    }

    /// A row a Stop cancelled, sent or steered now while another turn runs, is
    /// shown unrun and changes nothing else: the turn goes on, still the
    /// queue's own if it was, and a frozen queue stays so. One no Stop
    /// cancelled takes the turn's place, or goes next, and thaws it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_cancelled_row_sent_now_never_costs_the_turn_that_runs() {
        for (way, steers, stopped) in [
            ("sent now", "never", true),
            ("sent now", "mid-turn", true),
            ("sent now", "between turns", true),
            ("steered now", "never", true),
            ("steered now", "mid-turn", true),
            ("steered now", "between turns", true),
            ("sent now", "never", false),
            ("sent now", "between turns", false),
            ("steered now", "never", false),
            ("steered now", "between turns", false),
        ] {
            let what = format!("{way}, the agent takes steers {steers}, stopped: {stopped}");
            let mid_turn = (steers == "mid-turn").then(|| Arc::new(tokio::sync::Notify::new()));
            let rig = Rig::with(CHAT, mid_turn, steers == "between turns");
            rig.works().await;
            let held_back = rig.handle.command_drain_lock.lock().await;
            rig.send(&Rig::steer("c-2", "m-2", "second"));
            rig.host().hold_until_turn_end(&rig.handle, "m-2", "second", now_ms(), true, None, &[]).unwrap();
            if stopped {
                assert!(rig.host().cancel_pending_prompt(CHAT, "c-2", "m-2").unwrap(), "{what}");
            }
            rig.host().resolve_command(&rig.handle, "c-2", SessionCommandStatus::Applied, Some(HELD_FOR_TURN));
            drop(held_back);
            let other = rig.host().queue_message(CHAT, "other", Vec::new()).unwrap();
            rig.pause().await;
            let since = now_ms();
            rig.handle.queue_turn_since.store(since, Ordering::Release);
            assert!(rig.queued("m-2") && rig.marked("c-2") == stopped, "{what}: the premise");

            let went = match way {
                "sent now" => rig.host().send_queued_now(CHAT, "m-2").await,
                _ => rig.host().steer_queued_now(CHAT, "m-2").await,
            };
            assert_eq!(went.unwrap(), !stopped, "{what}: sent, where no Stop had cancelled it");
            if stopped {
                assert!(rig.core.sessions.turn_in_flight(CHAT), "{what}: the turn goes on");
                assert!(!rig.queued("m-2") && !rig.marked("c-2"), "{what}: out of the queue, its mark spent");
                assert_eq!(rig.users(), ["m-1", "m-2"], "{what}: shown once");
                assert_eq!(rig.handle.queue_turn_since.load(Ordering::Acquire), since, "{what}: still the queue's turn");
                rig.stays_frozen(&other, &what).await;
                assert!(rig.core.sessions.interrupt(CHAT).await.unwrap(), "{what}: it was there to stop");
                rig.until(&what, || !rig.core.sessions.turn_in_flight(CHAT)).await;
                rig.a_new_send_thaws(&what).await;
                assert_eq!(rig.was_told("second"), 0, "{what}: never run");
            } else {
                assert!(!rig.paused(), "{what}: thawed");
                if way == "steered now" && steers == "between turns" {
                    assert!(rig.core.sessions.turn_in_flight(CHAT) && rig.queued("m-2"), "{what}: it goes next");
                    assert!(rig.core.sessions.interrupt(CHAT).await.unwrap(), "{what}");
                }
                rig.until(&what, || rig.was_told("second") == 1 && rig.was_told("other") == 1).await;
            }
            rig.close().await;
        }
    }

    /// What a client is told of a row sent or steered now: `sent` only where a
    /// run took it, not of one a Stop had cancelled, nor of one no longer there.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_client_is_told_sent_only_of_a_row_that_a_run_took() {
        for method in [zeron_rpc::methods::SEND_QUEUED_MESSAGE_NOW, zeron_rpc::methods::STEER_QUEUED_MESSAGE_NOW] {
            let rig = Rig::new();
            let client = zeron_rpc::memory_client(rig.core.rpc_service());
            let sent = async |id: &str| {
                let reply = client.call(method, serde_json::json!({ "chatId": CHAT, "id": id })).await.unwrap();
                reply["sent"].as_bool().unwrap()
            };
            rig.works().await;
            leaves_a_cancelled_row(&rig).await;
            let other = rig.host().queue_message(CHAT, "other", Vec::new()).unwrap();
            assert!(!sent("m-2").await, "{method}: cancelled");
            assert_eq!(rig.users(), ["m-1", "m-2"], "{method}: shown, unrun");
            assert!(!sent("m-2").await, "{method}: gone");
            assert!(rig.core.sessions.turn_in_flight(CHAT), "{method}: the turn goes on");
            assert!(sent(&other).await, "{method}: taken by a run");
            rig.until(method, || rig.was_told("other") == 1).await;
            rig.never_told("second", method).await;
            rig.close().await;
        }
    }

    /// As the engine goes down its queues close for good: no row goes out
    /// though a send made since thaws the queue, nor from a chat opened since.
    /// One someone sends now is refused, and keeps its place.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn no_later_thaw_sends_a_row_as_the_engine_goes_down() {
        let rig = Rig::new();
        rig.says("by row", "c-1", "m-1", "first").await;
        rig.pause().await;
        rig.handle.doc.push_queued(&Rig::row("m-2", "second", &[])).unwrap();
        rig.handle.doc.push_queued(&Rig::row("m-3", "third", &[])).unwrap();
        rig.host().pause_all_queues();

        rig.says("by row", "c-4", "m-4", "fourth").await;
        rig.until("the premise: thawed", || !rig.paused()).await;
        rig.host().drain_queue(&rig.handle).await;
        for (way, went) in [
            ("sent now", rig.host().send_queued_now(CHAT, "m-3").await),
            ("steered now", rig.host().steer_queued_now(CHAT, "m-3").await),
        ] {
            assert!(went.unwrap_err().to_string().contains("remains queued"), "{way}");
        }
        let since = rig.host().open("chat-opened-since").unwrap();
        since.doc.push_queued(&Rig::row("m-5", "fifth", &[])).unwrap();
        assert!(!since.queue_paused.load(Ordering::Acquire), "the premise: never frozen");
        rig.host().drain_queue(&since).await;

        let waiting = |handle: &ChatDocHandle| {
            handle.doc.read_queue().unwrap().into_iter().map(|row| row.id).collect::<Vec<_>>()
        };
        assert_eq!(waiting(&rig.handle), ["m-2", "m-3"], "{}", rig.state());
        assert_eq!(waiting(&since), ["m-5"]);
        for words in ["second", "third", "fifth"] {
            assert_eq!(rig.was_told(words), 0, "{words}");
        }
        drop(since);
        rig.close().await;
    }

    /// Nor does a row that was on its way, sent now, as the engine began to go
    /// down: a run takes it, which thaws the queue, and the next one stays.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_row_on_its_way_as_the_engine_goes_down_lets_no_other_out() {
        for way in ["sent now", "steered now"] {
            let rig = Rig::new();
            rig.says("by row", "c-1", "m-1", "first").await;
            rig.pause().await;
            rig.handle.doc.push_queued(&Rig::row("m-2", "second", &[])).unwrap();
            rig.handle.doc.push_queued(&Rig::row("m-3", "third", &[])).unwrap();
            let host = rig.host().clone();
            *lock(&rig.host().inner.cancel_seam) = Some(Arc::new(move |seam| {
                if seam == CancelSeam::Delivering {
                    host.pause_all_queues();
                }
            }));
            let went = match way {
                "sent now" => rig.host().send_queued_now(CHAT, "m-2").await,
                _ => rig.host().steer_queued_now(CHAT, "m-2").await,
            };
            assert!(went.unwrap(), "{way}");
            assert!(!rig.paused(), "{way}: the premise: thawed");
            rig.until(way, || rig.was_told("second") == 1 && !rig.core.sessions.turn_in_flight(CHAT)).await;
            rig.host().drain_queue(&rig.handle).await;
            assert!(rig.queued("m-3"), "{way}: {}", rig.state());
            assert_eq!(rig.was_told("third"), 0, "{way}");
            rig.close().await;
        }
    }

    /// A Stop takes out a row that a Stop's mark is on, though this engine
    /// never held its send (it has restarted since), and with no turn to stop
    /// too: the mark is in memory, and would be forgotten before the row. The
    /// others wait on.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_stop_takes_out_a_marked_row_this_engine_never_held() {
        for running in [false, true] {
            let what = format!("a turn runs: {running}");
            let rig = Rig::new();
            if running {
                rig.works().await;
            } else {
                rig.says("by row", "c-1", "m-1", "first").await;
            }
            leaves_a_cancelled_row(&rig).await;
            let other = rig.host().queue_message(CHAT, "other", Vec::new()).unwrap();
            let stopped = rig.host().interrupt_and_pause_queue(&rig.core.sessions, &rig.handle).await.unwrap();
            assert_eq!(stopped, running, "{what}");
            assert!(!rig.queued("m-2") && !rig.marked("c-2"), "{what}: out, its mark with it");
            assert_eq!(rig.users(), ["m-1", "m-2"], "{what}: shown, unrun");
            rig.until(&what, || !rig.core.sessions.turn_in_flight(CHAT)).await;
            rig.stays_frozen(&other, &what).await;
            rig.runs_again("m-2", "again").await;
            rig.never_told("second", &what).await;
            rig.close().await;
        }
    }

    /// So too where its command is still to be run again since the restart,
    /// which would take the mark and leave the row to run.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_stop_takes_out_the_row_of_a_command_still_pending_since_a_restart() {
        let rig = Rig::new();
        let held_back = rig.left_before_a_restart().await;
        rig.stop_first(false);
        assert!(rig.queued("m-1") && rig.marked("c-1"), "the premise");
        assert!(!rig.host().interrupt_and_pause_queue(&rig.core.sessions, &rig.handle).await.unwrap(), "no turn to stop");
        assert!(!rig.queued("m-1"), "{}", rig.state());
        assert_eq!(rig.users(), ["m-0", "m-1"], "shown, unrun");
        drop(held_back);
        rig.host().drain_commands(&rig.handle).await;
        rig.resolved("c-1").await;
        rig.the_queue_goes_out().await;
        rig.never_told("STOPPED", "its command run again").await;
        assert_eq!(rig.users(), ["m-0", "m-1", "m-last"], "shown once");
        rig.close().await;
    }

    /// A steer held with its files is shown with them by the Stop that cancels
    /// it, as it is wherever else it is dropped.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_held_steers_files_are_shown_by_the_stop_that_cancels_it() {
        let rig = Rig::new();
        rig.works().await;
        let file = "/tmp/a.png".to_owned();
        let held_back = rig.handle.command_drain_lock.lock().await;
        rig.pause().await;
        rig.host().hold_until_turn_end(&rig.handle, "m-2", "second", now_ms(), true, None, std::slice::from_ref(&file)).unwrap();
        assert!(rig.host().interrupt_and_pause_queue(&rig.core.sessions, &rig.handle).await.unwrap());
        drop(held_back);
        assert!(!rig.queued("m-2"));
        assert_eq!(rig.shown(&queued_message_prompt("second", &[file])), ["m-2"]);
        rig.never_told("second", "stopped").await;
        rig.close().await;
    }

    /// Other words lift no Stop: a cancelled row edited since is dropped all
    /// the same however it leaves the queue, and shown in them. Said again, it
    /// runs.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_cancelled_row_edited_since_is_still_dropped() {
        for way in ["the drain", "sent now", "steered now", "a Stop"] {
            let rig = Rig::new();
            rig.says("by row", "c-1", "m-1", "first").await;
            leaves_a_cancelled_row(&rig).await;
            assert!(rig.host().update_queued_message(CHAT, "m-2", "second, edited").unwrap(), "{way}");
            assert!(rig.marked("c-2"), "{way}: cancelled still");
            match way {
                "sent now" => assert!(!rig.host().send_queued_now(CHAT, "m-2").await.unwrap(), "{way}"),
                "steered now" => assert!(!rig.host().steer_queued_now(CHAT, "m-2").await.unwrap(), "{way}"),
                "a Stop" => {
                    rig.host().interrupt_and_pause_queue(&rig.core.sessions, &rig.handle).await.unwrap();
                }
                _ => rig.the_queue_goes_out().await,
            }
            // (Nor is another drain at it.)
            drop(rig.handle.drain_lock.lock().await);
            assert!(!rig.queued("m-2") && !rig.marked("c-2"), "{way}");
            assert_eq!(rig.shown("second, edited"), ["m-2"], "{way}");
            rig.runs_again("m-2", "again").await;
            rig.never_told("second", way).await;
            rig.close().await;
        }
    }

    /// A held row taken out unsent, however it is, takes the Stop's mark on it
    /// along: its message sent again later runs. The mark on a command that
    /// sends the same message again, still to come, is not the row's: it stays,
    /// and drops that one.
    #[tokio::test]
    async fn a_held_row_taken_out_unsent_takes_its_mark_along_and_no_other() {
        for by in ["the Stop", "its owner", "the user", "emptied", "discarded", "emptied in an edit", "its files lost"] {
            let rig = Rig::new();
            let held_back = rig.handle.command_drain_lock.lock().await;
            // Paused, the queue delivers nothing by itself.
            rig.send(&Rig::run("c-1", "m-1", "first"));
            rig.host().hold_until_turn_end(&rig.handle, "m-1", "first", now_ms(), true, None, &[]).unwrap();
            rig.handle.queue_paused.store(true, Ordering::Release);
            assert!(rig.host().cancel_pending_prompt(CHAT, "c-1", "m-1").unwrap());
            rig.host().resolve_command(&rig.handle, "c-1", SessionCommandStatus::Applied, Some(HELD_FOR_TURN));
            rig.send(&Rig::run("c-2", "m-1", "second"));
            assert!(rig.host().cancel_pending_prompt(CHAT, "c-2", "m-1").unwrap());
            assert!(rig.queued("m-1") && rig.marked("c-1") && rig.marked("c-2"), "{by}: the premise");
            let edited = |action, text: Option<&'static str>| {
                let host = rig.host().clone();
                async move {
                    let BeginQueueEditOutcome::Acquired { lease_id, base_text_hash, .. } =
                        host.begin_queued_message_edit(CHAT, "m-1", "here", "editor").await.unwrap()
                    else {
                        panic!("not to be edited");
                    };
                    host.finish_queued_message_edit(CHAT, "m-1", &lease_id, action, text, Some(&base_text_hash)).await.unwrap()
                }
            };
            match by {
                "the Stop" => rig.host().cancel_held_sends(&rig.handle),
                "its owner" => assert_eq!(rig.host().drop_queued_where(CHAT, |_| true).await.unwrap().len(), 1),
                "the user" => assert!(rig.host().remove_queued_message(CHAT, "m-1").await.unwrap()),
                "emptied" => {
                    assert!(rig.host().update_queued_message(CHAT, "m-1", "reworded").unwrap());
                    assert!(rig.marked("c-1"), "still queued");
                    assert!(rig.host().update_queued_message(CHAT, "m-1", " ").unwrap());
                }
                "discarded" => {
                    assert!(matches!(edited(FinishQueueEditAction::Cancel, None).await, FinishQueueEditOutcome::Cancelled));
                    assert!(rig.marked("c-1"), "still queued");
                    assert!(matches!(edited(FinishQueueEditAction::Discard, None).await, FinishQueueEditOutcome::Discarded));
                }
                "emptied in an edit" => {
                    assert!(matches!(edited(FinishQueueEditAction::Commit, Some(" ")).await, FinishQueueEditOutcome::Committed));
                }
                _ => {
                    rig.host().workspace().unwrap().claim_chat(CHAT, Some("/tmp")).unwrap();
                    let row = rig.handle.doc.read_queue().unwrap().remove(0);
                    assert!(rig.host().fail_queued_row(&rig.handle, &row));
                }
            }
            assert!(!rig.queued("m-1") && !rig.marked("c-1"), "{by}");
            assert!(rig.marked("c-2"), "{by}: the one still to come keeps its own");
            drop(held_back);
            rig.host().drain_commands(&rig.handle).await;
            assert_eq!(rig.resolved("c-2").await.0, SessionCommandStatus::Applied, "{by}");
            rig.until("its mark is spent", || !rig.marked("c-2")).await;
            rig.runs_again("m-1", "again").await;
            assert_eq!((rig.was_told("first"), rig.was_told("second")), (0, 0), "{by}: neither began");
            rig.close().await;
        }
    }

    /// A send held in the queue, an agent's or a person's, which a person then
    /// edits and gives a file that never comes: sent again, the edited words are
    /// told, once, under its id, and the first ones never. By relay no outcome
    /// says that it was held, its sender's clock may be ahead, and its entry may
    /// land after its row failed, or both. An agent's other words are refused under that
    /// id throughout, and are not what goes again, though they came last.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_row_edited_by_a_person_is_sent_again_once_its_file_is_lost() {
        for (by, by_agent) in [
            ("row", true),
            ("relay", true),
            ("relay, its clock ahead", true),
            ("relay, its clock ahead", false),
            ("relay, its entry late", true),
            ("relay, its entry late", false),
            ("relay, its clock ahead and its entry late", true),
            ("relay, its clock ahead and its entry late", false),
        ] {
            let what = format!("by {by}, an agent's: {by_agent}");
            let (by_relay, ahead, late) = (by != "row", by.contains("ahead"), by.ends_with("late"));
            let rig = Rig::new();
            // Sent before the turn began, so held until it ends.
            let sent = now_ms();
            rig.send(&SessionCommandEntry { issued_at: sent - 3000, ..Rig::run("c-0", "m-0", "hold: busy") });
            rig.until("busy", || rig.was_told("busy") == 1 && rig.core.sessions.turn_in_flight(CHAT)).await;
            let first = if ahead {
                // (A steer: a run sent since the turn began would end it.)
                SessionCommandEntry {
                    issued_at: sent + 60_000,
                    issued_by: "device-b".into(),
                    ..Rig::steer("c-1", "m-1", "FIRST")
                }
            } else {
                SessionCommandEntry { issued_at: sent - 2000, ..Rig::run("c-1", "m-1", "FIRST") }
            };
            let first = SessionCommandEntry { by_agent, ..first };
            if by_relay {
                assert_eq!(rig.host().ingest_relayed_command(CHAT, first.clone()).await.unwrap(), "executed", "{what}");
            }
            let lands = async || {
                rig.send(&first);
                let (status, why) = rig.resolved("c-1").await;
                if by_relay {
                    assert_eq!(status, SessionCommandStatus::Rejected, "{what}: the premise");
                    assert!(why.unwrap().starts_with(CUT_SHORT), "{what}: the premise");
                } else {
                    let held = (SessionCommandStatus::Applied, Some(HELD_FOR_TURN));
                    assert_eq!((status, why.as_deref()), held, "{what}: the premise");
                }
            };
            if !late {
                lands().await;
            }
            assert!(rig.queued("m-1"), "{what}: the premise");

            let BeginQueueEditOutcome::Acquired { lease_id, base_text_hash, .. } =
                rig.host().begin_queued_message_edit(CHAT, "m-1", "here", "editor").await.unwrap()
            else {
                panic!("{what}: not to be edited");
            };
            let commit = FinishQueueEditAction::Commit;
            let files = [crate::uploads::pending_ref("up-1", "a.png")];
            let edited = rig
                .host()
                .finish_queued_message_edit_with_attachments(
                    CHAT, "m-1", &lease_id, commit, Some("EDITED"), Some(&base_text_hash), Some(&files),
                )
                .await;
            assert!(matches!(edited.unwrap(), FinishQueueEditOutcome::Committed), "{what}");
            rig.core.sessions.interrupt(CHAT).await.unwrap();
            rig.until("idle", || !rig.core.sessions.turn_in_flight(CHAT)).await;

            rig.host().workspace().unwrap().claim_chat(CHAT, Some("/tmp")).unwrap();
            {
                let _no_drain = rig.handle.drain_lock.lock().await;
                let row = rig.handle.doc.read_queue().unwrap().remove(0);
                assert!(row.id == "m-1" && row.text == "EDITED" && row.by_agent == by_agent, "{what}: {row:?}");
                assert!(!by_relay || row.issued_by != "device-b", "{what}: the row is its host's");
                assert!(rig.host().fail_queued_row(&rig.handle, &row), "{what}");
            }
            assert!(!rig.queued("m-1") && rig.was_told("EDITED") == 0, "{what}: the premise");
            if late {
                lands().await;
            }

            let refused = (SessionCommandStatus::Rejected, Some(ID_TAKEN.to_owned()));
            if !by_relay {
                let other = Rig::agents(Rig::run("c-2", "m-1", "OTHER"));
                assert!(other.issued_at > first.issued_at, "{what}: the premise");
                assert!(rig.host().queue_agent_command(CHAT, other.payload.clone()).is_err(), "{what}");
                rig.send(&other);
                assert_eq!(rig.resolved("c-2").await, refused, "{what}");
            }

            rig.core.uploads.commit_fetched("up-1", "a.png", b"png").unwrap();
            rig.host().retry_delivery(CHAT).unwrap();
            rig.until(&what, || rig.was_told("EDITED") == 1).await;
            rig.until(&what, || !rig.core.sessions.turn_in_flight(CHAT)).await;
            assert_eq!(rig.users().iter().filter(|id| *id == "m-1").count(), 1, "{what}");

            // It is there now: nothing is left to send again.
            rig.host().retry_delivery(CHAT).unwrap();
            let other = Rig::agents(Rig::run("c-3", "m-1", "OTHER"));
            assert!(rig.host().queue_agent_command(CHAT, other.payload.clone()).is_err(), "{what}");
            rig.send(&other);
            assert_eq!(rig.resolved("c-3").await, refused, "{what}");
            rig.never_told("OTHER", &what).await;
            assert_eq!((rig.was_told("FIRST"), rig.was_told("EDITED")), (0, 1), "{what}");
            rig.close().await;
        }
    }

    /// Of one message's attempts that failed, the one that goes again.
    #[test]
    fn the_latest_attempt_goes_again_but_for_what_its_row_came_to() {
        let cut_short = format!("{CUT_SHORT} — retry to send again");
        let was = |id: &str, issued_at: i64, why: &str| SessionCommandEntry {
            issued_at,
            status: SessionCommandStatus::Rejected,
            resolution: Some(why.to_owned()),
            ..Rig::run(id, "m-1", id)
        };
        let goes = |dead: &[SessionCommandEntry]| {
            let dead: Vec<_> = dead.iter().collect();
            attempt_to_send_again(&dead).map(|sent| sent.id.clone())
        };
        let ahead = was("ahead", 900, &cut_short);
        let row = was("row", 100, FILES_LOST);
        let refused = was("refused", 950, ID_TAKEN);
        let from_b = |id: &str, at: i64| SessionCommandEntry { issued_by: "device-b".into(), ..was(id, at, &cut_short) };
        let late = from_b("late", 900);
        let pending = SessionCommandEntry {
            status: SessionCommandStatus::Pending,
            resolution: None,
            ..from_b("pending", 900)
        };
        // The row sent again, from another device and cut short.
        let copy = |at: i64| SessionCommandEntry { payload: row.payload.clone(), ..from_b("copy", at) };
        for (what, dead, expected) in [
            ("nothing", vec![], None),
            ("the latest, in any order", vec![was("new", 300, "no"), was("old", 200, "no")], Some("new")),
            ("the last of two at once", vec![was("old", 200, "no"), was("new", 200, "no")], Some("new")),
            ("the row, its sender's clock ahead", vec![ahead.clone(), row.clone()], Some("row")),
            ("the row, its send landed late", vec![row.clone(), was("late", 100, &cut_short)], Some("row")),
            ("the row, others refused since", vec![ahead.clone(), row.clone(), refused.clone()], Some("row")),
            ("those refused, alone", vec![refused.clone()], Some("refused")),
            ("one cut short, no row failed", vec![ahead.clone(), refused], Some("ahead")),
            // Sent again, held, edited and failed once more.
            (
                "the later row",
                vec![ahead.clone(), row.clone(), was("again", 200, &cut_short), was("row-2", 200, FILES_LOST)],
                Some("row-2"),
            ),
            ("one sent since", vec![ahead.clone(), row.clone(), was("since", 300, "no")], Some("since")),
            ("one sent since, cut short", vec![ahead, row.clone(), was("since", 300, &cut_short)], Some("since")),
            // It failed by itself, so the row is not its own.
            ("one that left no row", vec![was("alone", 300, "no"), row.clone()], Some("alone")),
            // Its host may have run it, its outcome not here yet.
            ("the row, its send still pending here", vec![pending.clone(), row.clone()], Some("row")),
            ("the row, its send pending and landed late", vec![row.clone(), pending], Some("row")),
            // Its clock ahead and its entry late.
            ("the row, its send the first since", vec![row.clone(), late.clone()], Some("row")),
            (
                "the later row, the first's send landed last",
                vec![row.clone(), copy(200), was("row-2", 200, FILES_LOST), late.clone()],
                Some("row-2"),
            ),
            ("a new one after that", vec![row.clone(), late.clone(), from_b("new", 950)], Some("new")),
            ("the row's own retry", vec![row.clone(), late, copy(950)], Some("copy")),
            ("the row's own retry, alone", vec![row.clone(), copy(950)], Some("copy")),
            ("one the row's device sent since", vec![row.clone(), was("since", 300, &cut_short)], Some("since")),
            ("an agent's, the row a person's", vec![row, Rig::agents(from_b("other", 900))], Some("other")),
        ] {
            assert_eq!(goes(&dead).as_deref(), expected, "{what}");
        }
    }

    /// A row that failed for want of its files leaves nothing behind of what it
    /// was to be sent with, nor of its place among the steered.
    #[tokio::test]
    async fn a_row_whose_files_are_lost_leaves_nothing_of_its_send() {
        let rig = Rig::new();
        rig.pause().await;
        rig.host().workspace().unwrap().claim_chat(CHAT, Some("/tmp")).unwrap();
        let SessionCommandPayload::Run { request, .. } = Rig::run("c-1", "m-1", "first").payload else { unreachable!() };
        for steer in [false, true] {
            let _no_drain = rig.handle.drain_lock.lock().await;
            let with = (!steer).then_some(&request);
            rig.host().hold_until_turn_end(&rig.handle, "m-1", "first", now_ms(), steer, with, &[]).unwrap();
            let kept = || (lock(&rig.handle.held_sends).len(), lock(&rig.handle.steered_rows).len());
            assert_eq!(kept(), if steer { (0, 1) } else { (1, 0) }, "the premise");
            let row = rig.handle.doc.read_queue().unwrap().remove(0);
            assert!(rig.host().fail_queued_row(&rig.handle, &row));
            assert_eq!(kept(), (0, 0), "steered: {steer}");
        }
        rig.close().await;
    }

    /// Only the words a held send's row failed with are let by that send.
    #[tokio::test]
    async fn a_held_send_lets_by_only_what_its_row_failed_with() {
        use SessionCommandStatus::{Applied, Rejected};
        let rig = Rig::new();
        let held_back = rig.handle.command_drain_lock.lock().await;
        let was = |id: &str, words: &str, issued_at: i64, status: SessionCommandStatus, why: Option<&str>| {
            rig.send(&SessionCommandEntry { issued_at, ..Rig::agents(Rig::run(id, "m-1", words)) });
            rig.handle.doc.set_command_status(id, status, why).unwrap();
        };
        let taken = |words: &str| {
            let sent = Rig::run("c-new", "m-1", words).payload;
            id_taken(&rig.handle, &lock(&rig.handle.under_way), None, &sent).unwrap()
        };
        was("c-1", "first", 100, Applied, Some(HELD_FOR_TURN));
        assert!(taken("edited"));
        was("c-2", "refused", 100, Rejected, Some(ID_TAKEN));
        was("c-3", "by itself", 200, Rejected, Some(FILES_LOST));
        was("c-4", "edited", 100, Rejected, Some(FILES_LOST));
        assert!(!taken("edited"), "its row's");
        assert!(taken("other") && taken("refused") && taken("by itself"));
        // Sent again, held, edited and failed once more.
        was("c-5", "edited", 300, Applied, Some(HELD_FOR_UPDATE));
        assert!(taken("edited again"));
        was("c-6", "edited again", 300, Rejected, Some(FILES_LOST));
        assert!(!taken("edited again") && taken("other") && taken("by itself"));
        // One that ran is no row's.
        was("c-7", "ran", 400, Applied, None);
        assert!(taken("edited again") && taken("edited"));
        drop(held_back);
        rig.close().await;
    }

    /// A row taken out as its own command is still executing leaves the mark
    /// to that command, which spends it as it is resolved.
    #[tokio::test]
    async fn a_row_taken_out_before_its_command_is_resolved_leaves_no_mark() {
        let rig = Rig::new();
        let held_back = rig.handle.command_drain_lock.lock().await;
        rig.send(&Rig::run("c-1", "m-1", "first"));
        rig.host().hold_until_turn_end(&rig.handle, "m-1", "first", now_ms(), true, None, &[]).unwrap();
        rig.handle.queue_paused.store(true, Ordering::Release);
        assert!(rig.host().cancel_pending_prompt(CHAT, "c-1", "m-1").unwrap());
        assert!(rig.host().update_queued_message(CHAT, "m-1", "").unwrap());
        rig.host().resolve_command(&rig.handle, "c-1", SessionCommandStatus::Applied, Some(HELD_FOR_TURN));
        rig.until("the mark goes", || !rig.marked("c-1")).await;
        drop(held_back);
        rig.runs_again("m-1", "again").await;
        rig.close().await;
    }

    /// A steer taken into a run that dies before the agent reads it is sent
    /// again as a turn. A Stop that comes with it still on its way, the run
    /// gone and no turn left to stop, cancels it all the same, though the
    /// command that sent it is resolved by then and has spent the mark the
    /// Stop left on it. Sent again after that, it runs.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_stop_cancels_a_dead_runs_steer_still_to_be_sent_again() {
        for by in ["nobody", "the user", "its host"] {
            let chat = format!("{CHAT}-orphan-{by}");
            let dies = Arc::new(tokio::sync::Notify::new());
            let rig = Rig::on(&chat, Some(dies.clone()));
            rig.send(&Rig::run("c-1", "m-1", "hold: first"));
            rig.until("the turn runs", || rig.was_told("first") == 1 && rig.core.sessions.turn_in_flight(&chat)).await;
            assert_eq!(rig.resolved("c-1").await.0, SessionCommandStatus::Applied);
            let (goes, let_go) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
            // In place: what this thread has just woken (the dying run) may be
            // queued on it, and would wait for as long as it does.
            let wait_for = |what: &'static str, flag: Arc<AtomicBool>| {
                move || {
                    tokio::task::block_in_place(|| {
                        let by = std::time::Instant::now() + std::time::Duration::from_secs(20);
                        while !flag.load(Ordering::Acquire) {
                            assert!(std::time::Instant::now() < by, "not in time: {what}");
                            std::thread::sleep(std::time::Duration::from_millis(5));
                        }
                    })
                }
            };
            crate::sessions::as_an_orphan_goes_again(&chat, {
                let (goes, let_go) = (goes.clone(), wait_for("the Stop is over", let_go.clone()));
                move || {
                    goes.store(true, Ordering::Release);
                    let_go();
                }
            });
            // The run takes it and dies, all before its command is resolved.
            rig.as_the_next_executes({
                let (chat, gone, stopped) = (chat.clone(), wait_for("the steer goes again", goes.clone()), by != "nobody");
                move |host| {
                    dies.notify_one();
                    gone();
                    if stopped {
                        assert!(host.cancel_pending_prompt(&chat, "c-2", "m-2").unwrap(), "still pending");
                    }
                }
            });
            rig.send(&Rig::steer("c-2", "m-2", "second"));
            assert_eq!(rig.resolved("c-2").await, (SessionCommandStatus::Applied, None), "{by}: the run took it");
            rig.until("its mark is spent", || !rig.marked("c-2")).await;
            assert!(goes.load(Ordering::Acquire) && !rig.core.sessions.turn_in_flight(&chat), "{by}: the premise");
            match by {
                "the user" => {
                    rig.send(&SessionCommandEntry {
                        payload: SessionCommandPayload::Interrupt {},
                        ..pending_steer("c-stop", "m-stop", false)
                    });
                    assert_eq!(rig.resolved("c-stop").await.0, SessionCommandStatus::Applied);
                }
                "its host" => assert!(!rig.core.sessions.stop_turn(&chat).await.unwrap(), "no turn to stop"),
                _ => {}
            }
            let_go.store(true, Ordering::Release);
            if by == "nobody" {
                rig.until("it goes again", || rig.was_told("second") == 1).await;
            }
            rig.runs_again("m-2", "again").await;
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            assert_eq!(rig.was_told("second"), usize::from(by == "nobody"), "stopped by {by}");
            rig.close().await;
        }
    }

    /// A held row out of the queue may be on its way to its dispatch, which
    /// has yet to look for the mark: it is left until that delivery is over,
    /// then goes. So too where the command's outcome is that it was cut short.
    #[tokio::test]
    async fn a_held_row_being_delivered_keeps_its_mark_until_it_is() {
        for (status, resolution) in [
            (SessionCommandStatus::Applied, Some(HELD_FOR_TURN)),
            (SessionCommandStatus::Rejected, Some("interrupted before completion")),
        ] {
            let rig = Rig::new();
            let held_back = rig.handle.command_drain_lock.lock().await;
            rig.pause().await;
            let first = Rig::run("c-1", "m-1", "first");
            rig.send(&first);
            rig.handle.doc.push_queued(&rig.held(&first)).unwrap();
            assert!(rig.host().cancel_pending_prompt(CHAT, "c-1", "m-1").unwrap());
            let drain = rig.handle.drain_lock.lock().await;
            let delivering = rig.host().take_row(&rig.handle, &rig.key("m-1")).unwrap().unwrap();
            rig.host().resolve_command(&rig.handle, "c-1", status, resolution);
            for _ in 0..50 {
                tokio::task::yield_now().await;
            }
            assert!(rig.marked("c-1"), "{status:?}: its dispatch may yet look");
            drop(delivering);
            drop(drain);
            rig.until("the mark goes", || !rig.marked("c-1")).await;
            drop(held_back);
            rig.close().await;
        }
    }

    /// Another's delivery under way is none of a stopped command's: its mark
    /// goes at once, not after, when it could drop what goes out next.
    #[tokio::test]
    async fn a_stopped_commands_mark_never_waits_for_anothers_delivery() {
        for id in ["m-1", "m-2"] {
            let rig = Rig::new();
            let held_back = rig.handle.command_drain_lock.lock().await;
            rig.pause().await;
            rig.send(&Rig::run("c-1", "m-1", "first"));
            rig.handle.doc.push_queued(&Rig::row(id, "THEIRS", &[])).unwrap();
            let drain = rig.handle.drain_lock.lock().await;
            let delivering = rig.host().take_row(&rig.handle, &rig.key(id)).unwrap().unwrap();
            assert!(rig.host().cancel_pending_prompt(CHAT, "c-1", "m-1").unwrap(), "still pending");
            assert!(rig.marked("c-1"), "{id}: the premise");
            rig.host().resolve_command(&rig.handle, "c-1", SessionCommandStatus::Applied, None);
            assert!(!rig.marked("c-1"), "{id}: spent at once");
            drop(delivering);
            drop(drain);
            drop(held_back);
            rig.close().await;
        }
    }

    /// A stopped command that left no row is over while another message waits
    /// in the queue under its id: nobody stopped that one, and it goes out.
    /// So where the Stop comes as the command is over already, by relay, its
    /// row still pending. (On one thread: on more, a drain may find that row
    /// before the Stop does, and resolve it as cut short.)
    #[tokio::test]
    async fn a_stopped_command_that_left_no_row_never_drops_anothers_under_its_id() {
        for relayed in [false, true] {
            let rig = Rig::new();
            // (A queue row starts a run only as the one before it was.)
            rig.says("by row", "c-0", "m-0", "before").await;
            let held_back = rig.handle.command_drain_lock.lock().await;
            rig.pause().await;
            rig.send(&Rig::run("c-1", "m-1", "first"));
            rig.handle.doc.push_queued(&Rig::row("m-1", "THEIRS", &[])).unwrap();
            if relayed {
                rig.host().inner.store.mark_processed("c-1").unwrap();
            }
            assert!(rig.host().cancel_pending_prompt(CHAT, "c-1", "m-1").unwrap(), "still pending");
            if !relayed {
                assert!(rig.marked("c-1"), "the premise");
                rig.host().resolve_command(&rig.handle, "c-1", SessionCommandStatus::Applied, None);
            }
            let marked = rig.marked("c-1");
            drop(held_back);
            rig.host().drain_commands(&rig.handle).await;
            rig.handle.queue_paused.store(false, Ordering::Release);
            rig.host().drain_queue(&rig.handle).await;
            rig.until("theirs is out of the queue", || !rig.queued("m-1")).await;
            rig.never_told("first", "stopped").await;
            let (told, state) = (rig.was_told("THEIRS"), rig.state());
            assert_eq!((told, marked), (1, false), "relayed: {relayed}: nobody stopped it: {state}");
            rig.close().await;
        }
    }

    /// Nor does one whose row has gone out since: what waits under its id now
    /// is another's.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_stopped_command_whose_row_is_gone_never_drops_anothers_under_its_id() {
        let rig = Rig::new();
        rig.send(&Rig::run("c-1", "m-1", "hold: first"));
        rig.until("the turn runs", || rig.was_told("first") == 1 && rig.core.sessions.turn_in_flight(CHAT)).await;
        let held = rig.host().ingest_relayed_command(CHAT, Rig::steer("c-2", "m-2", "second")).await;
        assert_eq!(held.unwrap(), "executed");
        assert!(rig.queued("m-2"), "the premise");
        assert!(rig.core.sessions.interrupt(CHAT).await.unwrap());
        rig.until("its row goes out", || rig.was_told("second") == 1 && !rig.core.sessions.turn_in_flight(CHAT)).await;
        rig.pause().await;
        rig.handle.doc.push_queued(&Rig::row("m-2", "THEIRS", &[])).unwrap();
        {
            // (As another row's drain may: it is not to be waited for.)
            let _draining = rig.handle.drain_lock.lock().await;
            rig.host().cancel_pending_prompt(CHAT, "c-2", "m-2").unwrap();
            assert!(!rig.marked("c-2"), "spent at once: {}", rig.state());
        }
        rig.handle.queue_paused.store(false, Ordering::Release);
        rig.host().drain_queue(&rig.handle).await;
        rig.until("theirs is out of the queue", || !rig.queued("m-2")).await;
        rig.until("its turn is over", || !rig.core.sessions.turn_in_flight(CHAT)).await;
        rig.says("by row", "c-last", "m-last", "the last of it").await;
        assert_eq!(rig.was_told("THEIRS"), 1, "nobody stopped it: {}", rig.state());
        rig.close().await;
    }

    /// A stopped command's own row keeps the mark, and is dropped by it, where
    /// no outcome says that it was held: run by relay, its row yet to sync or
    /// still pending, and since a restart not noted either.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_stopped_commands_own_row_is_dropped_though_no_outcome_says_it_was_held() {
        for (lands, noted) in [(false, true), (true, true), (false, false), (true, false)] {
            let what = format!("its row lands: {lands}, noted: {noted}");
            let rig = Rig::new();
            rig.send(&Rig::run("c-1", "m-1", "hold: first"));
            rig.until("the turn runs", || rig.was_told("first") == 1 && rig.core.sessions.turn_in_flight(CHAT)).await;
            let second = Rig::steer("c-2", "m-2", "second");
            assert_eq!(rig.host().ingest_relayed_command(CHAT, second.clone()).await.unwrap(), "executed");
            assert!(rig.queued("m-2"), "{what}: the premise");
            if !noted {
                lock(&rig.handle.left_rows).clear();
                lock(&rig.handle.relayed_prompts).clear();
            }
            if lands {
                rig.send(&second);
            }
            // (Landed, it may be found cut short by now, and be over.)
            if !rig.host().cancel_pending_prompt(CHAT, "c-2", "m-2").unwrap() {
                rig.core.sessions.cancel_sent_command(CHAT, "c-2", "m-2");
                rig.host().spend_cancel_mark(&rig.core.sessions, &rig.handle, "c-2");
            }
            assert!(rig.marked("c-2"), "{what}: its row's to take");
            assert!(rig.core.sessions.interrupt(CHAT).await.unwrap());
            rig.until("the row went", || !rig.queued("m-2") && !rig.marked("c-2")).await;
            rig.never_told("second", &what).await;
            rig.close().await;
        }
    }

    /// So too where its sender's clock is ahead of this host's: its row has
    /// this host's time, and with no note of it left, not the command's own.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_stopped_commands_own_row_is_dropped_though_its_senders_clock_is_ahead() {
        let rig = Rig::new();
        rig.send(&Rig::run("c-1", "m-1", "hold: first"));
        rig.until("the turn runs", || rig.was_told("first") == 1 && rig.core.sessions.turn_in_flight(CHAT)).await;
        let second = SessionCommandEntry { issued_at: now_ms() + 3_600_000, ..Rig::steer("c-2", "m-2", "second") };
        assert_eq!(rig.host().ingest_relayed_command(CHAT, second.clone()).await.unwrap(), "executed");
        let rows = rig.handle.doc.read_queue().unwrap();
        assert!(rows.iter().any(|row| row.id == "m-2" && row.issued_at < second.issued_at), "the premise");
        // (Its time is still known, by the relay: only who left the row is not.)
        lock(&rig.handle.left_rows).clear();
        rig.core.sessions.cancel_sent_command(CHAT, "c-2", "m-2");
        rig.host().spend_cancel_mark(&rig.core.sessions, &rig.handle, "c-2");
        assert!(rig.marked("c-2"), "its row's to take");
        assert!(rig.core.sessions.interrupt(CHAT).await.unwrap());
        rig.until("the row went", || !rig.queued("m-2") && !rig.marked("c-2")).await;
        rig.never_told("second", "stopped").await;
        rig.close().await;
    }

    /// With no note to say whose a row is, it may be the command's where this
    /// host put it there, no later than the command was sent, unless the
    /// outcome says it left none. Another device's never is.
    #[tokio::test]
    async fn a_row_nothing_tells_of_is_a_commands_by_its_host_time_and_outcome() {
        use SessionCommandStatus::{Applied, Expired, Pending, Rejected, Superseded};
        let (held, cut_short, out_of_time) =
            (HELD_FOR_TURN.to_owned(), format!("{CUT_SHORT} — retry"), format!("{TIME_RAN_OUT} — retry"));
        for (status, resolution, earlier, later) in [
            (Pending, None, true, false),
            (Rejected, Some(&cut_short), true, false),
            (Rejected, Some(&out_of_time), true, false),
            // (It did leave one, and another's is told by its note.)
            (Applied, Some(&held), true, true),
            (Applied, None, false, false),
            (Rejected, Some(&ID_TAKEN.to_owned()), false, false),
            (Rejected, None, false, false),
            (Expired, None, false, false),
            (Superseded, None, false, false),
        ] {
            let rig = Rig::new();
            let held_back = rig.handle.command_drain_lock.lock().await;
            let sent = Rig::run("c-1", "m-1", "first");
            rig.send(&sent);
            if status != Pending {
                rig.handle.doc.set_command_status("c-1", status, resolution.map(String::as_str)).unwrap();
            }
            let what = format!("{status:?}, {resolution:?}");
            let own = rig.held(&sent);
            for (after, may) in [(-1, earlier), (0, earlier), (1, later)] {
                let row = QueuedMessage { issued_at: sent.issued_at + after, ..own.clone() };
                let theirs = QueuedMessage { issued_by: "device-b".into(), ..row.clone() };
                let _under_way = lock(&rig.handle.under_way);
                let may_have_left = |row, command| rig.host().may_have_left(&rig.handle, row, command);
                assert_eq!(may_have_left(&row, "c-1"), may, "{what}, {after} ms after");
                assert!(!may_have_left(&theirs, "c-1"), "{what}, {after} ms after, another device's");
                let agents = QueuedMessage { by_agent: true, ..row.clone() };
                assert!(!may_have_left(&agents, "c-1"), "{what}, {after} ms after, an agent's");
                assert!(may_have_left(&row, "c-unknown") && !may_have_left(&theirs, "c-unknown"), "nothing known");
                // Noted as another command's, it is that one's alone.
                let by = LeftBy { command: "c-2".into(), row: row.key() };
                lock(&rig.handle.left_rows).insert("m-1".into(), vec![by]);
                assert!(!may_have_left(&row, "c-1") && may_have_left(&row, "c-2"), "{what}: as noted");
                lock(&rig.handle.left_rows).clear();
            }
            drop(held_back);
            rig.close().await;
        }
    }

    /// Two agents' rows under one id are parted, and the Stop's mark goes with
    /// the row of the command it is on, whichever of them keeps the id: that
    /// one is dropped, and the other goes out.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_stopped_agents_row_keeps_its_mark_as_anothers_under_its_id_is_parted() {
        for theirs_first in [false, true] {
            let rig = Rig::new();
            rig.send(&Rig::run("c-1", "m-1", "hold: first"));
            rig.until("the turn runs", || rig.was_told("first") == 1 && rig.core.sessions.turn_in_flight(CHAT)).await;
            rig.as_the_next_executes(|host| assert!(host.cancel_pending_prompt(CHAT, "c-2", "m-2").unwrap()));
            rig.send(&Rig::agents(Rig::steer("c-2", "m-2", "second")));
            assert_eq!(rig.resolved("c-2").await.1.as_deref(), Some(HELD_FOR_TURN));
            drop(rig.handle.command_drain_lock.lock().await);
            assert!(rig.queued("m-2") && rig.marked("c-2"), "the premise");
            let theirs = QueuedMessage { by_agent: true, ..Rig::row("m-2", "THEIRS", &[]) };
            if theirs_first {
                rig.handle.doc.insert_queued(0, &theirs).unwrap();
            } else {
                rig.handle.doc.push_queued(&theirs).unwrap();
            }
            // A host's own stop: the queue is not cleared by it.
            assert!(rig.core.sessions.interrupt(CHAT).await.unwrap());
            rig.until("both went", || rig.handle.doc.queue_is_empty() && !rig.marked("c-2")).await;
            rig.never_told("second", "stopped").await;
            assert_eq!(rig.was_told("THEIRS"), 1, "theirs first: {theirs_first}: nobody stopped it: {}", rig.state());
            rig.close().await;
        }
    }

    /// Another's row taken out unsent takes no mark along from a stopped
    /// command whose own still waits under that id, or is on its way.
    #[tokio::test]
    async fn anothers_row_taken_out_unsent_leaves_the_mark_to_the_stopped_commands_own() {
        for under_way in [false, true] {
            let rig = Rig::new();
            let held_back = rig.handle.command_drain_lock.lock().await;
            rig.pause().await;
            let first = Rig::run("c-1", "m-1", "first");
            rig.send(&first);
            rig.handle.doc.push_queued(&rig.held(&first)).unwrap();
            assert!(rig.host().cancel_pending_prompt(CHAT, "c-1", "m-1").unwrap());
            rig.host().resolve_command(&rig.handle, "c-1", SessionCommandStatus::Applied, Some(HELD_FOR_TURN));
            let drain = rig.handle.drain_lock.lock().await;
            let delivering = under_way.then(|| rig.host().take_row(&rig.handle, &rig.key("m-1")).unwrap().unwrap());
            rig.handle.doc.insert_queued(0, &Rig::row("m-1", "THEIRS", &[])).unwrap();
            // (Emptied: the one way out that waits for no delivery.)
            assert!(rig.host().update_queued_message(CHAT, "m-1", "").unwrap());
            assert!(!rig.handle.doc.read_queue().unwrap().iter().any(|row| row.text == "THEIRS"), "the premise");
            assert!(rig.marked("c-1"), "under way: {under_way}: its own row's to take");
            drop(delivering);
            drop(drain);
            drop(held_back);
            rig.close().await;
        }
    }

    /// A Stop that finds a command over already, with none of its message to
    /// go out, puts no mark on it even for a moment: another's message on its
    /// way under that id would take it.
    #[tokio::test]
    async fn a_command_found_over_is_never_marked() {
        let rig = Rig::new();
        let held_back = rig.handle.command_drain_lock.lock().await;
        rig.pause().await;
        rig.send(&Rig::run("c-1", "m-1", "first"));
        rig.handle.doc.push_queued(&Rig::row("m-1", "THEIRS", &[])).unwrap();
        rig.host().inner.store.mark_processed("c-1").unwrap();
        let (seen, sessions) = (Arc::new(Mutex::new(Vec::new())), rig.core.sessions.clone());
        let marks = seen.clone();
        *lock(&rig.host().inner.cancel_seam) = Some(Arc::new(move |seam| {
            if seam == CancelSeam::Marked {
                lock(&marks).push(sessions.cancelled_with_command(CHAT, "c-1"));
            }
        }));
        assert!(rig.host().cancel_pending_prompt(CHAT, "c-1", "m-1").unwrap(), "still pending");
        assert_eq!(*lock(&seen), [None]);
        drop(held_back);
        rig.close().await;
    }

    /// A revival of a stopped message takes the mark itself: it is put on
    /// though the command is over, and no row taken out under its id takes it
    /// along.
    #[tokio::test]
    async fn a_revival_on_its_way_keeps_the_mark_that_drops_it() {
        let rig = Rig::new();
        let held_back = rig.handle.command_drain_lock.lock().await;
        rig.pause().await;
        rig.send(&Rig::run("c-1", "m-1", "first"));
        rig.host().inner.store.mark_processed("c-1").unwrap();
        rig.core.sessions.expect_revival(CHAT, "m-1");
        assert!(rig.host().cancel_pending_prompt(CHAT, "c-1", "m-1").unwrap(), "still pending");
        assert!(rig.marked("c-1"), "the revival's to take");
        rig.handle.doc.push_queued(&Rig::row("m-1", "THEIRS", &[])).unwrap();
        assert!(rig.host().remove_queued_message(CHAT, "m-1").await.unwrap());
        assert!(rig.marked("c-1"), "still the revival's");
        drop(held_back);
        rig.close().await;
    }

    /// A Stop that comes once a stopped command's row was dispatched leaves a
    /// mark that goes with that delivery. The next row under its id may be
    /// taken by the same drain, before that is seen to: it finds none.
    #[tokio::test]
    async fn the_next_row_under_an_id_finds_no_mark_left_of_the_delivery_before() {
        let rig = Rig::new();
        let held_back = rig.handle.command_drain_lock.lock().await;
        rig.pause().await;
        let first = Rig::run("c-1", "m-1", "first");
        rig.send(&first);
        rig.handle.doc.push_queued(&rig.held(&first)).unwrap();
        rig.host().inner.store.mark_processed("c-1").unwrap();
        let drain = rig.handle.drain_lock.lock().await;
        let delivering = rig.host().take_row(&rig.handle, &rig.key("m-1")).unwrap().unwrap();
        assert!(rig.host().cancel_pending_prompt(CHAT, "c-1", "m-1").unwrap(), "still pending");
        assert!(rig.marked("c-1"), "its dispatch may yet look");
        drop(delivering);
        rig.handle.doc.push_queued(&Rig::row("m-1", "THEIRS", &[])).unwrap();
        let theirs = rig.host().take_row(&rig.handle, &rig.key("m-1")).unwrap().unwrap();
        assert!(!rig.marked("c-1"), "nobody stopped this one");
        drop(theirs);
        drop(drain);
        drop(held_back);
        rig.close().await;
    }

    /// Nor does the message sent again under that id, which waits for no drain.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn the_next_send_under_an_id_finds_no_mark_left_of_the_delivery_before() {
        let rig = Rig::new();
        let held_back = rig.handle.command_drain_lock.lock().await;
        rig.pause().await;
        let first = Rig::run("c-1", "m-1", "first");
        rig.send(&first);
        rig.handle.doc.push_queued(&rig.held(&first)).unwrap();
        let drain = rig.handle.drain_lock.lock().await;
        let delivering = rig.host().take_row(&rig.handle, &rig.key("m-1")).unwrap().unwrap();
        assert!(rig.host().cancel_pending_prompt(CHAT, "c-1", "m-1").unwrap(), "still pending");
        rig.host().resolve_command(&rig.handle, "c-1", SessionCommandStatus::Applied, Some(HELD_FOR_TURN));
        drop(delivering);
        assert!(rig.marked("c-1"), "the premise: the drain it was in goes on");
        drop(held_back);
        rig.send(&Rig::run("c-2", "m-1", "AGAIN"));
        // (The chat's own worker may be waiting for that drain.)
        rig.host().drain_commands(&rig.handle).await;
        assert_eq!(rig.resolved("c-2").await.0, SessionCommandStatus::Applied);
        rig.until("m-1 runs again", || rig.was_told("AGAIN") == 1).await;
        assert!(!rig.marked("c-1"));
        drop(drain);
        rig.close().await;
    }

    /// Since a restart nothing notes who left a row. A stopped command's own,
    /// where no outcome says that it was held either, still takes the mark
    /// along, and is dropped by it: here, edited since, it says something else
    /// than was sent.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_stopped_commands_row_edited_since_a_restart_takes_its_mark_along() {
        for cut_short in [false, true] {
            let rig = Rig::new();
            let held_back = rig.left_before_a_restart().await;
            assert!(rig.host().update_queued_message(CHAT, "m-1", "STOPPED, edited").unwrap());
            rig.stop_first(cut_short);
            assert_eq!(rig.first_marked_on().as_deref(), Some("m-1"), "the premise");
            rig.the_queue_goes_out().await;
            drop(held_back);
            rig.never_told("STOPPED", &format!("cut short: {cut_short}")).await;
            rig.close().await;
        }
    }

    /// So too where it is parted from another's under its id, which goes out.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_stopped_commands_row_parted_since_a_restart_takes_its_mark_along() {
        for cut_short in [false, true] {
            let rig = Rig::new();
            let held_back = rig.left_before_a_restart().await;
            // (Parted by no drain of the chat's own worker before the Stop.)
            let drain = rig.handle.drain_lock.lock().await;
            rig.handle.doc.push_queued(&Rig::row("m-1", "THEIRS", &[])).unwrap();
            rig.stop_first(cut_short);
            assert_eq!(rig.first_marked_on().as_deref(), Some("m-1"), "the premise");
            drop(drain);
            rig.the_queue_goes_out().await;
            drop(held_back);
            rig.never_told("STOPPED", &format!("cut short: {cut_short}")).await;
            assert_eq!(rig.was_told("THEIRS"), 1, "cut short: {cut_short}: nobody stopped it: {}", rig.state());
            rig.close().await;
        }
    }

    /// And where, edited, it is on its way as the Stop comes.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_stopped_commands_row_on_its_way_since_a_restart_is_marked() {
        for cut_short in [false, true] {
            let rig = Rig::new();
            let held_back = rig.left_before_a_restart().await;
            assert!(rig.host().update_queued_message(CHAT, "m-1", "STOPPED, edited").unwrap());
            let drain = rig.handle.drain_lock.lock().await;
            let delivering = rig.host().take_row(&rig.handle, &rig.key("m-1")).unwrap().unwrap();
            rig.stop_first(cut_short);
            assert_eq!(rig.first_marked_on().as_ref(), Some(&delivering.id), "cut short: {cut_short}: its dispatch's");
            drop(delivering);
            drop(drain);
            drop(held_back);
            rig.close().await;
        }
    }

    /// Nor does it lose the mark as it goes by a new id, parted from another's
    /// before the Stop or after: edited, it is known for the command's by that
    /// alone from there on. The other goes out. (On one thread: on more, a
    /// drain may find the command cut short before the Stop finds it pending.)
    #[tokio::test]
    async fn a_stopped_commands_row_edited_and_parted_since_a_restart_keeps_its_mark() {
        for (parted, cut_short) in [(false, false), (false, true), (true, false), (true, true)] {
            let what = format!("parted before the Stop: {parted}, cut short: {cut_short}");
            let rig = Rig::new();
            let held_back = rig.left_before_a_restart().await;
            let drain = rig.handle.drain_lock.lock().await;
            assert!(rig.host().update_queued_message(CHAT, "m-1", "STOPPED, edited").unwrap());
            rig.handle.doc.push_queued(&Rig::row("m-1", "THEIRS", &[])).unwrap();
            if parted {
                rig.part_first();
            }
            rig.stop_first(cut_short);
            assert!(rig.first_marked_on().is_some(), "{what}: the premise");
            drop(drain);
            rig.the_queue_goes_out().await;
            drop(held_back);
            rig.never_told("STOPPED", &what).await;
            assert_eq!(rig.was_told("THEIRS"), 1, "{what}: nobody stopped it: {}", rig.state());
            rig.close().await;
        }
    }

    /// And where it goes by a new id already, and is on its way under that one
    /// as the Stop comes.
    #[tokio::test]
    async fn a_stopped_commands_row_parted_and_on_its_way_since_a_restart_is_marked() {
        for cut_short in [false, true] {
            let rig = Rig::new();
            let held_back = rig.left_before_a_restart().await;
            let drain = rig.handle.drain_lock.lock().await;
            assert!(rig.host().update_queued_message(CHAT, "m-1", "STOPPED, edited").unwrap());
            rig.handle.doc.push_queued(&Rig::row("m-1", "THEIRS", &[])).unwrap();
            let goes_by = rig.part_first();
            let delivering = rig.host().take_row(&rig.handle, &rig.key(&goes_by)).unwrap().unwrap();
            rig.stop_first(cut_short);
            assert_eq!(rig.first_marked_on().as_ref(), Some(&delivering.id), "cut short: {cut_short}: its dispatch's");
            drop(delivering);
            drop(drain);
            drop(held_back);
            rig.close().await;
        }
    }

    /// A stopped command's row that was edited is still its own where the
    /// transcript shows another's message under its id: it takes the mark along
    /// to a new one, and is dropped by it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_stopped_commands_edited_row_is_dropped_though_anothers_is_shown_under_its_id() {
        for (noted, cut_short) in [(false, false), (false, true), (true, false), (true, true)] {
            let what = format!("noted: {noted}, cut short: {cut_short}");
            let rig = Rig::new();
            let held_back = rig.left_before_a_restart().await;
            if noted {
                rig.note_first();
            }
            assert!(rig.host().update_queued_message(CHAT, "m-1", "STOPPED, edited").unwrap());
            rig.handle.write_user_message("m-1", "SHOWN", now_ms()).unwrap();
            rig.stop_first(cut_short);
            rig.the_queue_goes_out().await;
            drop(held_back);
            rig.never_told("STOPPED", &what).await;
            rig.close().await;
        }
    }

    /// Nor is it another's where it is what the transcript shows: on its way,
    /// its message is written before its dispatch last looks for a mark.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_stopped_commands_edited_row_on_its_way_is_marked_though_it_is_shown() {
        for (noted, cut_short) in [(false, false), (false, true), (true, false), (true, true)] {
            let rig = Rig::new();
            let held_back = rig.left_before_a_restart().await;
            if noted {
                rig.note_first();
            }
            assert!(rig.host().update_queued_message(CHAT, "m-1", "STOPPED, edited").unwrap());
            let drain = rig.handle.drain_lock.lock().await;
            let delivering = rig.host().take_row(&rig.handle, &rig.key("m-1")).unwrap().unwrap();
            rig.handle.write_user_message(&delivering.id, &delivering.text, delivering.issued_at).unwrap();
            rig.stop_first(cut_short);
            let marked = rig.first_marked_on();
            assert_eq!(marked.as_ref(), Some(&delivering.id), "noted: {noted}, cut short: {cut_short}: its dispatch's");
            drop(delivering);
            drop(drain);
            drop(held_back);
            rig.close().await;
        }
    }
}

#[cfg(test)]
mod purge_tests {
    use super::{DocHost, DocHostConfig, is_system_doc};
    use std::sync::Arc;

    const ROOT: &str = "6f1d2c3b-4a59-4e87-8d6c-5b4a39281706";
    const SIBLING: &str = "6f1d2c3b-4a59-4e87-8d6c-5b4a39281707";

    fn host() -> (tempfile::TempDir, DocHost) {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = Arc::new(zeron_sync::DocsStore::open(dir.path()).expect("store opens"));
        let host = DocHost::new(
            store,
            DocHostConfig {
                device_id: "dev-test".into(),
                default_harness: zeron_proto::HarnessId::Mock,
                edge: None,
            },
        );
        (dir, host)
    }

    fn sub(name: &str) -> String {
        format!("{ROOT}--sub--{name}")
    }

    /// A real (empty) chat doc saved for `id`, as a load expects one.
    fn save_doc(store: &zeron_sync::DocsStore, id: &str) {
        let doc = zeron_doc::SessionDoc::init(id).unwrap();
        store.save_snapshot_with_cursor(id, &doc.export_snapshot().unwrap(), 0, 2).unwrap();
    }

    fn open_in_memory(host: &DocHost, id: &str) -> bool {
        super::lock(&host.inner.handles).contains_key(id)
    }

    fn message(id: &str, parts: Vec<zeron_doc::MessagePart>) -> zeron_doc::SessionMessageEntry {
        zeron_doc::SessionMessageEntry {
            id: id.into(),
            role: zeron_doc::MessageRole::Assistant,
            parts,
            created_at: 1,
            device_id: "dev-test".into(),
            status: Some(zeron_doc::MessageStatus::Complete),
            continuation_of: None,
            duration_ms: None,
            by_agent: false,
        }
    }

    fn image(path: &str) -> zeron_doc::MessagePart {
        zeron_doc::MessagePart::Image { id: format!("{path}:i"), path: path.into(), name: "i.png".into(), mime_type: "image/png".into() }
    }

    fn visual(path: &str) -> zeron_doc::MessagePart {
        zeron_doc::MessagePart::Visual { id: format!("{path}:v"), path: path.into(), title: "V".into() }
    }

    /// The files a chat names are read from its docs and its sub-agents',
    /// open or only saved, each once; a saved doc is not opened for it, one
    /// that does not decode is passed over, and nothing on disk changes.
    #[tokio::test]
    async fn doc_host_media_paths_are_the_trees_open_and_saved() {
        let (dir, host) = host();
        let store = host.inner.store.clone();
        let saved = |id: &str, parts: Vec<zeron_doc::MessagePart>| {
            let doc = zeron_doc::SessionDoc::init(id).unwrap();
            doc.push_message(&message("m1", parts)).unwrap();
            store.save_snapshot_with_cursor(id, &doc.export_snapshot().unwrap(), 0, 2).unwrap();
            doc
        };
        saved(ROOT, vec![image("/u/root"), image("/u/both")]);
        let sub_doc = saved(&sub("a"), vec![visual("/u/sub-v"), image("/u/both")]);
        saved(SIBLING, vec![image("/u/sibling")]);
        saved(&format!("{SIBLING}--sub--a"), vec![image("/u/sibling-sub")]);
        store.save_snapshot(&sub("broken"), b"no doc at all").unwrap();
        // Written but not in the sub-agent's snapshot yet.
        let before = sub_doc.doc().oplog_vv();
        sub_doc.push_message(&message("m2", vec![image("/u/pending")])).unwrap();
        let update = sub_doc.doc().export(loro::ExportMode::updates(&before)).unwrap();
        store.enqueue_chat_update(&sub("a"), "batch", &update).unwrap();
        let rows = || {
            let conn = rusqlite::Connection::open(dir.path().join("docs.sqlite3")).unwrap();
            let mut read = conn.prepare("SELECT doc_id, bytes, saved_at FROM snapshots ORDER BY doc_id").unwrap();
            read.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, Vec<u8>>(1)?, row.get::<_, i64>(2)?)))
                .unwrap()
                .collect::<Result<Vec<_>, _>>()
                .unwrap()
        };
        let disk = rows();
        let sorted = |mut media: zeron_doc::ChatMediaPaths| {
            media.images.sort();
            media.visuals.sort();
            (media.images, media.visuals)
        };
        assert_eq!(
            sorted(host.chat_media_paths(ROOT)),
            (vec!["/u/both".into(), "/u/pending".into(), "/u/root".into()], vec!["/u/sub-v".to_owned()])
        );
        assert!(super::lock(&host.inner.handles).is_empty(), "nothing was opened");
        assert_eq!(rows(), disk, "nor written");
        assert!(store.has_pending_chat_updates(&sub("a")).unwrap());

        // Open, what memory has is read: its newest message not saved yet.
        let open = host.open_local(&sub("open")).unwrap();
        open.doc().push_message(&message("m1", vec![visual("/u/open-v")])).unwrap();
        assert!(host.chat_media_paths(ROOT).visuals.contains(&"/u/open-v".to_owned()));
        assert_eq!(host.chat_media_paths(&sub("open")).visuals, ["/u/open-v"]);
        for none in ["", "registry1", "workspace2", "workspace", "no-such-chat"] {
            assert_eq!(host.chat_media_paths(none), zeron_doc::ChatMediaPaths::default(), "{none}");
        }
    }

    /// The registry keeps every chat's row and the harness session its next
    /// run resumes: a chat's purge, and its sub-agents', never touch it.
    #[tokio::test]
    async fn doc_host_purge_chat_takes_subagent_docs_and_keeps_the_registry() {
        let (_dir, host) = host();
        let store = host.inner.store.clone();
        store.save_snapshot("registry1", b"rows and resume sessions").unwrap();
        store.save_snapshot("workspace2", b"workspace").unwrap();
        for id in [sub("a"), sub("b"), SIBLING.to_owned(), format!("{SIBLING}--sub--a")] {
            store.save_snapshot(&id, b"saved").unwrap();
        }
        drop(host.open_local(ROOT).unwrap());
        drop(host.open_local(&sub("open")).unwrap());
        store.save_snapshot(ROOT, b"saved").unwrap();
        assert!(open_in_memory(&host, ROOT) && open_in_memory(&host, &sub("open")));

        host.purge_chat(ROOT);
        assert!(!open_in_memory(&host, ROOT) && !open_in_memory(&host, &sub("open")));
        for id in [ROOT.to_owned(), sub("a"), sub("b"), sub("open")] {
            assert!(!store.has_snapshot(&id).unwrap(), "{id}");
        }
        for id in ["registry1", "workspace2", SIBLING, &format!("{SIBLING}--sub--a")] {
            assert!(store.has_snapshot(id).unwrap(), "{id} kept");
        }

        // The engine's own docs are never purged as a chat.
        host.purge_chat("registry1");
        host.purge_chat("workspace2");
        assert!(store.has_snapshot("registry1").unwrap());
        assert!(store.has_snapshot("workspace2").unwrap());
        assert!(is_system_doc("workspace") && !is_system_doc(ROOT));
    }

    #[tokio::test]
    async fn doc_host_idle_purge_refuses_system_docs_held_docs_and_pending_sync() {
        let (_dir, host) = host();
        let store = host.inner.store.clone();
        store.save_snapshot("registry1", b"rows").unwrap();
        store.save_snapshot("workspace2", b"workspace").unwrap();
        for id in ["registry1", "workspace2", "workspace"] {
            assert!(!host.purge_chat_doc_if_idle(id, true).unwrap(), "{id}");
            assert!(!host.purge_chat_doc_if_idle(id, false).unwrap(), "{id}");
        }
        assert!(!host.purge_chat_doc_if_idle("", true).unwrap());
        assert!(store.has_snapshot("registry1").unwrap() && store.has_snapshot("workspace2").unwrap());

        for id in [ROOT.to_owned(), sub("a"), sub("b")] {
            save_doc(&store, &id);
        }
        // A sub-agent's doc held open (a run writing to it) keeps the tree.
        let held = host.open_local(&sub("a")).unwrap();
        assert!(!host.purge_chat_doc_if_idle(ROOT, true).unwrap());
        assert!(store.has_snapshot(ROOT).unwrap() && open_in_memory(&host, &sub("a")));
        drop(held);

        // A batch a sub-agent has yet to publish keeps the tree, not the root alone.
        store.enqueue_chat_update(&sub("b"), "batch-1", b"ops").unwrap();
        assert!(store.has_pending_sync_work(ROOT, true).unwrap());
        assert!(!host.purge_chat_doc_if_idle(ROOT, true).unwrap());
        assert!(store.has_snapshot(ROOT).unwrap());
        assert!(!host.purge_chat_doc_if_idle(&sub("b"), false).unwrap());
        store.acknowledge_chat_update(&sub("b"), "batch-1").unwrap();

        // A relay update not yet saved, on the root's parked inbox, too.
        let parked = store.journal_chat_inbox(&format!("{ROOT}#parked"), b"relay").unwrap();
        assert!(!host.purge_chat_doc_if_idle(ROOT, false).unwrap());
        store.retire_chat_inbox(&format!("{ROOT}#parked"), parked).unwrap();

        // One sub-agent's doc alone, its root and sibling kept.
        assert!(host.purge_chat_doc_if_idle(&sub("b"), false).unwrap());
        assert!(!store.has_snapshot(&sub("b")).unwrap());
        assert!(store.has_snapshot(ROOT).unwrap() && store.has_snapshot(&sub("a")).unwrap());

        // Idle, open or not: the whole tree goes, from memory and disk.
        assert!(open_in_memory(&host, &sub("a")));
        assert!(host.purge_chat_doc_if_idle(ROOT, true).unwrap());
        assert!(!open_in_memory(&host, &sub("a")));
        assert!(!store.has_snapshot(ROOT).unwrap() && !store.has_snapshot(&sub("a")).unwrap());
        assert!(store.has_snapshot("registry1").unwrap());
    }

    /// Sync work that lands after the idle look, before the delete, keeps
    /// the doc: the delete checks in its own transaction, and the closed
    /// handle is flushed back to disk.
    #[tokio::test]
    async fn doc_host_idle_purge_refuses_sync_work_that_lands_before_the_delete() {
        let (_dir, host) = host();
        let store = host.inner.store.clone();
        save_doc(&store, ROOT);
        drop(host.open_local(ROOT).unwrap());
        let landed = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        {
            let store = store.clone();
            let landed = landed.clone();
            *super::lock(&host.inner.before_purge_delete) = Some(Box::new(move || {
                store.enqueue_chat_update(ROOT, "late-batch", b"ops").unwrap();
                landed.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }));
        }
        assert!(!host.purge_chat_doc_if_idle(ROOT, true).unwrap());
        assert_eq!(landed.load(std::sync::atomic::Ordering::SeqCst), 1, "the look passed; the delete refused");
        assert!(store.has_snapshot(ROOT).unwrap(), "kept on disk");
        assert!(store.has_pending_sync_work(ROOT, false).unwrap(), "the batch kept too");
        assert!(store.load_snapshot(ROOT).unwrap().is_some());
        assert!(!open_in_memory(&host, ROOT), "closed, its state flushed");
        *super::lock(&host.inner.before_purge_delete) = None;
        // Published: the next look takes it.
        store.acknowledge_chat_update(ROOT, "late-batch").unwrap();
        assert!(host.purge_chat_doc_if_idle(ROOT, true).unwrap());
        assert!(!store.has_snapshot(ROOT).unwrap());
    }
}
