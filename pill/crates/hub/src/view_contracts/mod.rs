//! A mounted View's typed data (Foundations F2): its contract slots filled
//! from Pill's own store or a provider, through the host alone.
//!
//! - **Host-only.** `view_contract.*` are the member's app's reads
//!   (`pill_proto::reads::APP_ONLY_READS`): never a tool, refused to any
//!   caller but a member, and refused by name to a View's generic bridge
//!   (`sidebar_page_bridge::BLOCKED_READS`). The View's frame never names a
//!   lease, a provider or a profile: the host holds the lease and passes
//!   rows through.
//! - **Leases.** `open` binds a lease to the member, the View, the version
//!   and bundle the host actually mounted, and each slot's binding
//!   generation then. Every read and write checks it all again (the View
//!   still pinned and seen by the member, still at that version and bundle,
//!   each binding at that generation) before it runs and once more before it
//!   answers: a lease gone stale meanwhile answers `unavailable`, never a
//!   row. Leases live in memory: a hub restart drops them all.
//! - **Bindings.** One per `(workspace, sidebar scope, member, View, slot)`
//!   in the hub's private `view_contracts.db` ([`store`]), each bind or
//!   unbind one generation higher. A binding holds the bundle and catalog
//!   digest it was approved under: a View whose bundle changed since reads
//!   its slot unbound until the member binds again. Never a silent
//!   failover: an unbound slot reads `unavailable`.
//! - **Kept in Pill.** A project's View keeps its slot's rows in the
//!   project's own store, shared with the project's agents
//!   (`sidebar_page.contract_store_*`); a Home View, or a slot that says
//!   `member_store`, in the member's own, which no agent and no other member
//!   reads. A Home View has no project store.
//! - **Revocation.** A View archived, deleted, moved, republished or
//!   reverted, a slot bound again, or a lease closed, lets the leases go and
//!   tells their member's devices (`FeedFrame::ViewContractChanged`).
//! - **Writes.** Both an idempotency key and the row's expected revision;
//!   never on a read-only binding or a read-only op, never while the
//!   workspace asks first before commands. The same key and input answer as
//!   before; the same key with another input is a `conflict`.
//! - **Confirmed writes (F3).** `view_contract.write` answers
//!   `confirmation_required`, always: a write is `view_contract.prepare`d
//!   (its row before, its row after as the contract applies it, an
//!   expiring single-use intent bound to everything it was prepared under)
//!   and runs only on `view_contract.commit` once the host's own sheet
//!   confirmed it; a destructive, external, sensitive or costly one only
//!   once the member answered yes to the one-use Inbox Ask the hub raised
//!   for it ([`Actor::Hub`]), an ask never used twice.
//! - **Resumed writes (F3 follow-up).** A write confirmed on the host's
//!   sheet is its lease's alone. One waiting on its Inbox Ask outlives its
//!   mount (the member switched to Inbox and back): `view_contract.open`
//!   answers it in `resume` (its rows before and after, never its Ask) and
//!   it is committed or cancelled under that new lease of the same member's
//!   on the same View, every invariant it was prepared under checked again.
//!   One that can never run (the View at another version or bundle, its
//!   slot bound again) is let go at that open and its Ask taken back.
//! - **Integrations (F3).** A connected integration whose manifest
//!   `provides` the slot's contract fills it through its adapter
//!   ([`adapter`]), as the View's own place may use it now; its adapter's
//!   digest is part of the binding, so a changed adapter reads unbound.
//! - **Refresh (F3 follow-up).** An adapter that names a `refresh` trigger
//!   is watched while a lease reads it: [`ViewContracts::refresh_watches`]
//!   says which, the routines' task runs each once per machine, profile
//!   and trigger beside the routines' own watchers, and each event lets
//!   the snapshots go and tells the leases to list again
//!   ([`ViewContracts::refresh_triggered`]). Nothing of the event crosses.

pub mod adapter;
pub mod store;
pub mod synthetic;

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use pill_proto::ask::ASSISTANT_THROUGH;
use pill_proto::client::{FeedFrame, ViewContractChanged};
use pill_proto::view_contracts::{
    check_list, contract_spec, ContractOp, ContractSpec, ContractStoreListArgs, ContractStoreUpsertArgs, ViewContractBindArgs, ViewContractChange, ViewContractCloseArgs, ViewContractErrorCode, ViewContractOpenArgs, ViewContractPageArgs,
    ViewContractCommitArgs, ViewContractDecision, ViewContractGate, ViewContractPrepareArgs, ViewContractReadArgs, ViewContractSource, ViewContractUnbindArgs, ViewContractWriteArgs, VIEW_CONTRACT_FEEDS_MOST, VIEW_CONTRACT_INPUT_MOST, VIEW_CONTRACT_KEY_MOST, VIEW_CONTRACT_LIST_DEFAULT, VIEW_CONTRACT_LIST_MOST,
    VIEW_CONTRACT_NAMESPACE_DEFAULT, VIEW_CONTRACT_OUTPUT_MOST, VIEW_CONTRACT_READS_IN_FLIGHT_MOST,
};
use pill_proto::{Actor, AsksFirst, MemberId, ProjectId, SidebarPage, SidebarPageId, ViewContractFallback, ViewContractMode, Workspace, WORKSPACE_KEY};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

use crate::custom_plugins::Known;
use crate::integrations::Catalog;
use crate::record::Record;
use crate::registry::ReadWith;
use adapter::{AdapterExecutor, IntegrationOption};
use store::{Binding, BindingKey, IntentKey, KeptRow, PendingIntent, ProviderKind, Put, Shelf, Store, Taken};
use synthetic::{ContractProvider, ProviderRow};

/// How long a View waits before trying a read again past its in-flight cap.
pub const RETRY_AFTER_MS: u64 = 250;
/// The most leases one member holds; past it the oldest is let go.
pub const LEASES_PER_MEMBER_MOST: usize = 32;
/// How long a slot's provider rows are paged from one snapshot (F3).
pub const SNAPSHOT_MS: i64 = 30_000;
/// The most snapshots the hub keeps at once.
pub const SNAPSHOTS_MOST: usize = 256;
/// The most bytes the hub's snapshots hold together (m8): past it the
/// oldest go first, and one larger than all of it is never kept.
pub const SNAPSHOT_BYTES_MOST: usize = 32 * 1024 * 1024;
/// How often the primary hub lets go of pending writes past their time
/// and takes their Inbox Asks back (m2), besides each prepare, commit and
/// close.
pub const EXPIRE_ASKS_SWEEP_EVERY: std::time::Duration = std::time::Duration::from_secs(60);
/// The most writes of one member's on one View that wait on an Inbox Ask.
pub const OPEN_ASKS_PER_VIEW_MOST: usize = 3;
/// The most rows a provider gives one read before the hub pages them.
pub const PROVIDER_ROWS_MOST: usize = pill_proto::view_contracts::VIEW_CONTRACT_KEPT_ROWS_MOST;

/// One slot of a lease.
#[derive(Clone)]
struct LeaseSlot {
    contract: &'static ContractSpec,
    /// Its binding as the lease was opened; none: unbound (or bound under
    /// another bundle, to be bound again).
    binding: Option<Binding>,
    /// Its binding row's generation as the lease was opened (0: none yet):
    /// any rebind since lets the lease go, bound or not.
    generation: u64,
}

/// One mount's lease.
struct Lease {
    member: MemberId,
    page: SidebarPageId,
    project: Option<ProjectId>,
    version: u32,
    bundle: String,
    slots: HashMap<String, LeaseSlot>,
    in_flight: Arc<AtomicUsize>,
    opened: u64,
}

/// The hub's side of Views' typed data.
pub struct ViewContracts {
    store: Store,
    /// Keys cursors and choices: made afresh each start, so neither
    /// outlives the leases it was made for.
    key: [u8; 32],
    leases: Mutex<HashMap<String, Lease>>,
    seq: AtomicU64,
    synthetic: Mutex<HashMap<String, Arc<dyn ContractProvider>>>,
    /// The catalog adapters are read from in place of the hub's (tests and
    /// conformance fixtures alone).
    catalog_override: Mutex<Option<Arc<Catalog>>>,
    /// What runs adapters in place of the hosting machine (the offline
    /// conformance suites alone).
    executor_override: Mutex<Option<Arc<dyn AdapterExecutor>>>,
    /// Provider rows read once per lease, slot and binding generation, for
    /// paging and preparing: let go after [`SNAPSHOT_MS`], on any write
    /// through the provider, and on close. A commit always reads afresh.
    snapshots: Mutex<SnapshotCache>,
    /// One prepare at a time from its open-ask cap check to its intent kept
    /// (m3): racing prepares on many slots never raise an Inbox Ask past
    /// [`OPEN_ASKS_PER_VIEW_MOST`] (the store holds the cap again inside its
    /// own transaction).
    ask_gate: tokio::sync::Mutex<()>,
    /// The primary hub's expiry sweep paused (the conformance suites alone,
    /// whose clock is a test's).
    expire_sweep_paused: std::sync::atomic::AtomicBool,
    /// Told whenever the leases held change (opened, closed, rebound, let
    /// go): the routines' task works out the refresh watches again.
    on_leases: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
}

/// One integration binding a live lease reads, as the refresh watches are
/// worked out from: its reference, its View's place, its contract and the
/// adapter digest it was approved under.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RefreshLease {
    pub provider_ref: String,
    pub project: Option<ProjectId>,
    pub contract: &'static str,
    pub digest: String,
}

/// A snapshot's key: its lease, its slot and the binding's generation.
type SnapshotKey = (String, String, u64);

/// A provider's rows as one read gave them.
struct Snapshot {
    at: i64,
    provider_ref: String,
    rows: Arc<Vec<ProviderRow>>,
    /// About how many bytes it holds ([`rows_bytes`]).
    bytes: usize,
}

/// About what one JSON value costs on the heap besides its text: the value
/// itself, and an allocation's own keeping for a string's or a container's.
const VALUE_OVERHEAD: usize = 32;
/// About what one map entry costs besides its key's text and its value: its
/// key's own allocation and the map's slot.
const ENTRY_OVERHEAD: usize = 32;
/// About what one provider row costs besides its id's, rev's and data's
/// text: the row, its two strings' allocations and its place in the vector.
const ROW_OVERHEAD: usize = 64;

/// About how many bytes a JSON value holds on the heap, counted in place:
/// its text and each value's and entry's own keeping, so many tiny rows
/// count for what they cost, not just their characters.
fn value_bytes(value: &Value) -> usize {
    VALUE_OVERHEAD
        + match value {
            Value::Null | Value::Bool(_) | Value::Number(_) => 0,
            Value::String(s) => s.len(),
            Value::Array(items) => items.iter().map(value_bytes).sum::<usize>(),
            Value::Object(map) => map.iter().map(|(k, v)| ENTRY_OVERHEAD + k.len() + value_bytes(v)).sum::<usize>(),
        }
}

/// About how many bytes a provider's rows hold on the heap.
fn rows_bytes(rows: &[ProviderRow]) -> usize {
    rows.iter().map(|row| ROW_OVERHEAD + row.id.len() + row.rev.len() + value_bytes(&row.data)).sum()
}

/// The hub's snapshots of provider rows (m8): at most [`SNAPSHOTS_MOST`]
/// of them and [`SNAPSHOT_BYTES_MOST`] bytes together, every removal
/// through one place so the count never drifts; and, per provider, a
/// generation each write through it moves on, so a read that began before
/// a write never keeps the rows it read before it.
#[derive(Default)]
struct SnapshotCache {
    entries: HashMap<SnapshotKey, Snapshot>,
    total_bytes: usize,
    write_gens: HashMap<String, u64>,
    /// Per integration (lowercase): moved on when the owner's plugin of it
    /// changes, for every profile of it at once (one a read in flight
    /// reads and no snapshot names yet included).
    integration_gens: HashMap<String, u64>,
}

/// The integration an integration binding's reference names
/// (`<integration>|<profile>`), lowercase; none for any other reference.
fn integration_of(provider_ref: &str) -> Option<String> {
    provider_ref.split_once('|').map(|(integration, _)| integration.to_ascii_lowercase())
}

impl SnapshotCache {
    /// A fresh snapshot of `provider_ref`'s rows under `key`, if one is kept.
    fn fresh(&self, key: &SnapshotKey, provider_ref: &str, now: i64) -> Option<Arc<Vec<ProviderRow>>> {
        self.entries.get(key).filter(|snap| now >= snap.at && now - snap.at < SNAPSHOT_MS && snap.provider_ref == provider_ref).map(|snap| snap.rows.clone())
    }

    /// How many writes went through `provider_ref` (and, for an
    /// integration's, how many changes its plugin had) since the hub
    /// started: either moving on keeps a read in flight from being kept.
    fn write_gen(&self, provider_ref: &str) -> u64 {
        let writes = self.write_gens.get(provider_ref).copied().unwrap_or(0);
        let plugin = integration_of(provider_ref).and_then(|i| self.integration_gens.get(&i).copied()).unwrap_or(0);
        writes + plugin
    }

    /// Keeps only the snapshots `keep` says.
    fn retain(&mut self, mut keep: impl FnMut(&SnapshotKey, &Snapshot) -> bool) {
        let mut gone = 0;
        self.entries.retain(|key, snap| {
            let kept = keep(key, snap);
            if !kept {
                gone += snap.bytes;
            }
            kept
        });
        self.total_bytes = self.total_bytes.saturating_sub(gone);
    }

    fn remove(&mut self, key: &SnapshotKey) {
        if let Some(snap) = self.entries.remove(key) {
            self.total_bytes = self.total_bytes.saturating_sub(snap.bytes);
        }
    }

    /// A write went through `provider_ref`: its snapshots go, and a read
    /// of it in flight keeps nothing it read.
    fn forget_rows(&mut self, provider_ref: &str) {
        *self.write_gens.entry(provider_ref.to_owned()).or_default() += 1;
        self.retain(|_, snap| snap.provider_ref != provider_ref);
    }

    /// The owner's plugin of `integration` changed: every snapshot of any
    /// profile of it goes, and a read of it in flight keeps nothing.
    fn forget_integration(&mut self, integration: &str) {
        let integration = integration.to_ascii_lowercase();
        *self.integration_gens.entry(integration.clone()).or_default() += 1;
        self.retain(|_, snap| integration_of(&snap.provider_ref).as_deref() != Some(integration.as_str()));
    }

    /// Every snapshot of these leases goes.
    fn forget_leases(&mut self, leases: &[String]) {
        if !leases.is_empty() {
            self.retain(|(lease, _, _), _| !leases.contains(lease));
        }
    }

    /// Keeps `snap` under `key`, unless a write went through its provider
    /// since the read began (`started_gen`) or it alone is larger than
    /// every snapshot may be: the expired ones let go first, then the
    /// oldest until it fits. Whether it was kept.
    fn insert(&mut self, key: SnapshotKey, snap: Snapshot, started_gen: u64, now: i64) -> bool {
        if self.write_gen(&snap.provider_ref) != started_gen {
            return false;
        }
        // Whatever comes of this one, an older one under its key goes: the
        // next page never reads older rows than this read gave.
        self.remove(&key);
        self.retain(|_, s| now >= s.at && now - s.at < SNAPSHOT_MS);
        if snap.bytes > SNAPSHOT_BYTES_MOST {
            return false;
        }
        while !self.entries.is_empty() && (self.entries.len() >= SNAPSHOTS_MOST || self.total_bytes + snap.bytes > SNAPSHOT_BYTES_MOST) {
            let Some(oldest) = self.entries.iter().min_by_key(|(_, s)| s.at).map(|(k, _)| k.clone()) else { break };
            self.remove(&oldest);
        }
        self.total_bytes += snap.bytes;
        self.entries.insert(key, snap);
        true
    }
}

/// What reading a slot through an integration needs of the hub: the
/// catalog its adapters are read from, what runs them, and when.
#[derive(Clone)]
pub struct Reach {
    pub catalog: Known,
    pub executor: Arc<dyn AdapterExecutor>,
    pub now: i64,
    /// Hosted MCP servers' sign-ins, as the hub keeps them: none, every
    /// `remote_mcp` profile that signs in reads signed out.
    pub tokens: Option<crate::remote_mcp::RemoteMcpTokenStore>,
}

/// A refusal no retry mends by waiting a moment (an open-ask cap a person
/// clears): one closed code, never a `retry_after_ms`.
fn refused_without_retry(code: ViewContractErrorCode) -> Value {
    json!({ "ok": false, "code": code.as_str() })
}

/// A refusal a View reads: one closed code.
fn refused(code: ViewContractErrorCode) -> Value {
    if code == ViewContractErrorCode::RateLimited {
        return json!({ "ok": false, "code": code.as_str(), "retry_after_ms": RETRY_AFTER_MS });
    }
    json!({ "ok": false, "code": code.as_str() })
}

/// A refusal because the lease itself no longer holds (unknown, another
/// member's, its View moved on, its binding rebound): `lease_gone` tells the
/// host alone to open another. The host strips it before the View reads.
fn refused_gone(code: ViewContractErrorCode) -> Value {
    let mut said = refused(code);
    said["lease_gone"] = json!(true);
    said
}

/// A read counted in flight on its lease until dropped: a read cancelled
/// mid-await (its line gone) is counted out too.
struct InFlight(Arc<AtomicUsize>);

impl InFlight {
    /// One more read in flight, unless the lease has its most already.
    fn take(count: &Arc<AtomicUsize>) -> Option<InFlight> {
        if count.fetch_add(1, Ordering::AcqRel) >= VIEW_CONTRACT_READS_IN_FLIGHT_MOST {
            count.fetch_sub(1, Ordering::AcqRel);
            return None;
        }
        Some(InFlight(count.clone()))
    }
}

impl Drop for InFlight {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Whether two texts are the same, in time that tells nothing of where
/// they differ.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// The namespace a View's Kept-in-Pill slot keeps its rows under: its own
/// (the View's id) for a member's own store and for the instance-scoped
/// contracts (`storage.kv@1`, `storage.table@1`), so no View reads another's;
/// `default` for a project's shared domain rows, which its agents keep.
fn kept_namespace(store: &str, contract: &str, page: &SidebarPageId) -> String {
    match (store, contract) {
        ("member_store", _) | (_, "storage.kv@1" | "storage.table@1") => page.as_str().to_ascii_lowercase(),
        _ => VIEW_CONTRACT_NAMESPACE_DEFAULT.to_owned(),
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn sha256(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

/// HMAC-SHA256 (RFC 2104).
fn hmac(key: &[u8; 32], message: &[u8]) -> [u8; 32] {
    let mut block = [0u8; 64];
    block[..32].copy_from_slice(key);
    let mut inner = Sha256::new();
    inner.update(block.map(|b| b ^ 0x36));
    inner.update(message);
    let mut outer = Sha256::new();
    outer.update(block.map(|b| b ^ 0x5c));
    outer.update(inner.finalize());
    outer.finalize().into()
}

/// The sidebar scope a View's bindings are kept under.
fn sidebar_scope(page: &SidebarPage) -> String {
    match &page.project {
        Some(project) => format!("project:{project}"),
        None => "home".to_owned(),
    }
}

/// One source a slot may be filled from.
#[derive(Clone, Debug)]
struct Choice {
    token: String,
    kind: ProviderKind,
    provider_ref: String,
    label: String,
    /// Whether it may fill the slot read-write.
    writes: bool,
    /// An integration's adapter's digest, approved with its binding.
    digest: String,
    /// Connected read-only where the slot and adapter would write: the
    /// integration and profile the host may offer to raise (never silently).
    step_up: Option<(String, String)>,
}

impl Choice {
    fn of(kind: ProviderKind, provider_ref: String, label: String, writes: bool) -> Choice {
        Choice { token: String::new(), kind, provider_ref, label, writes, digest: String::new(), step_up: None }
    }

    fn source(&self) -> ViewContractSource {
        match self.kind {
            ProviderKind::KeptInPill => ViewContractSource::KeptInPill,
            ProviderKind::IntegrationProfile => ViewContractSource::Integration,
            _ => ViewContractSource::Synthetic,
        }
    }
}

/// What an integration's, a profile's, a plugin's or a machine's event
/// touched, as [`ViewContracts::integrations_moved`] takes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Touched {
    Integration(String),
    Profile(String),
    Node(pill_proto::NodeId),
    /// Not said which: every integration-bound lease.
    Everything,
}

/// What became of a View, as [`ViewContracts::page_event`] takes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PageEvent {
    /// Archived (or put back): its leases let go (`unavailable`), its kept
    /// rows kept, so it serves them again once unarchived.
    Archived,
    /// Deleted: its own kept rows (`namespace` its id, lowercase) purged
    /// from every sidebar and member's store, its leases let go
    /// (`unavailable`).
    Deleted,
    /// Published, reverted or updated. `moved_from`: the sidebar scope
    /// (`home` or `project:<id>`) it left, when it moved.
    Changed { moved_from: Option<String> },
}

/// The sidebar a `sidebar_page.updated` event says its View left, when it
/// moved: its `from_project` against its `project` (null: Home's). None
/// for a View that stayed where it was, or an event that says not both.
fn moved_from(detail: &Value) -> Option<String> {
    let scope = |value: Option<&Value>| match value? {
        Value::Null => Some("home".to_owned()),
        Value::String(id) if !id.is_empty() => Some(format!("project:{id}")),
        _ => None,
    };
    let from = scope(detail.get("from_project"))?;
    let to = scope(detail.get("project"))?;
    (from != to).then_some(from)
}

/// The Kept-in-Pill shelf a slot's store reference names, for this View
/// and member: a project's store, or the member's own (per sidebar, so a
/// sealed project's rows never reach Home's). None: a store this View has
/// none of (a project store on Home).
fn shelf_of(provider_ref: &str, contract: &str, project: Option<&ProjectId>, member: &MemberId) -> Option<Shelf> {
    let (store, namespace) = provider_ref.split_once(':')?;
    let scope_key = match (store, project) {
        ("project_store", Some(project)) => format!("project:{project}"),
        ("member_store", Some(project)) => format!("member:{member}@project:{project}"),
        ("member_store", None) => format!("member:{member}"),
        _ => return None,
    };
    Some(Shelf { scope_key, contract: contract.to_owned(), namespace: namespace.to_owned() })
}

/// A slot as the host reads it in a lease: never the provider.
fn lease_slot_said(slot: &str, held: &LeaseSlot) -> Value {
    json!({
        "slot": slot,
        "contract": held.contract.contract,
        "mode": if held.binding.as_ref().is_some_and(|b| b.read_write) { "read_write" } else { "read_only" },
        "bound": held.binding.is_some(),
        "generation": held.generation,
    })
}

impl ViewContracts {
    pub fn open(dir: &std::path::Path) -> ViewContracts {
        let mut key = [0u8; 32];
        if getrandom::fill(&mut key).is_err() {
            // No randomness: a key no one can guess from outside still
            // (the path and the start time), never all zeroes.
            key = sha256(format!("{}:{:?}", dir.display(), std::time::SystemTime::now()).as_bytes());
        }
        ViewContracts {
            store: Store::at(dir),
            key,
            leases: Mutex::default(),
            seq: AtomicU64::new(0),
            synthetic: Mutex::default(),
            catalog_override: Mutex::default(),
            executor_override: Mutex::default(),
            snapshots: Mutex::default(),
            ask_gate: tokio::sync::Mutex::new(()),
            expire_sweep_paused: std::sync::atomic::AtomicBool::new(false),
            on_leases: Mutex::default(),
        }
    }

    /// Pauses the primary hub's sweep of pending writes past their time:
    /// Rust's alone (the conformance suites, which move a test's clock
    /// themselves). Each prepare, commit and close still lets them go.
    #[doc(hidden)]
    pub fn pause_expire_sweep(&self) {
        self.expire_sweep_paused.store(true, Ordering::Relaxed);
    }

    /// Whether the sweep is paused ([`Self::pause_expire_sweep`]).
    pub fn expire_sweep_paused(&self) -> bool {
        self.expire_sweep_paused.load(Ordering::Relaxed)
    }

    /// `wake` is told whenever the leases held change: the routines' task
    /// works its refresh watches out again ([`Self::refresh_watches`]).
    pub fn on_leases_changed(&self, wake: Arc<dyn Fn() + Send + Sync>) {
        *self.on_leases.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(wake);
    }

    fn wake(&self) {
        let wake = self.on_leases.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(wake) = wake {
            wake();
        }
    }

    /// Every integration binding a live lease reads now, once each:
    /// what the refresh watches are worked out from. A binding whose
    /// adapter names no `refresh` is the caller's to leave out.
    pub fn refresh_watches(&self) -> Vec<RefreshLease> {
        let mut out: Vec<RefreshLease> = self
            .leases()
            .values()
            .flat_map(|lease| {
                lease.slots.values().filter_map(move |held| {
                    let binding = held.binding.as_ref()?;
                    (binding.kind == ProviderKind::IntegrationProfile).then(|| RefreshLease { provider_ref: binding.provider_ref.clone(), project: lease.project.clone(), contract: held.contract.contract, digest: binding.approved_adapter_digest.clone() })
                })
            })
            .collect();
        out.sort();
        out.dedup();
        out
    }

    /// A provider's refresh trigger fired (its watch's event, never its
    /// payload): its snapshots let go and every lease reading it told to
    /// list again.
    pub fn refresh_triggered(&self, lines: Option<&crate::clients::Lines>, provider_ref: &str) {
        self.provider_changed(lines, ProviderKind::IntegrationProfile, provider_ref);
    }

    /// The catalog adapters are read from: the test's, else the built-ins
    /// and the owner's approved plugins (never one in test).
    pub fn adapter_catalog(&self, plugins: &crate::custom_plugins::CustomPlugins) -> Known {
        self.catalog_override.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone().map_or_else(|| plugins.for_agents(), Known::Joined)
    }

    fn snapshots(&self) -> std::sync::MutexGuard<'_, SnapshotCache> {
        self.snapshots.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Every snapshot of a provider's rows let go (a write went through it),
    /// and a read of it in flight keeps none.
    fn forget_rows(&self, provider_ref: &str) {
        self.snapshots().forget_rows(provider_ref);
    }

    /// Every snapshot of leases let go.
    fn forget_leases(&self, leases: &[String]) {
        self.snapshots().forget_leases(leases);
    }

    /// Reads adapters from `catalog` in place of the hub's: Rust's alone
    /// (conformance fixtures), never reachable from the wire.
    #[doc(hidden)]
    pub fn register_adapter_catalog(&self, catalog: Catalog) {
        *self.catalog_override.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::new(catalog));
    }

    /// Reads adapters from the hub's own catalog again (the built-ins and
    /// the owner's approved plugins): Rust's alone.
    #[doc(hidden)]
    pub fn clear_adapter_catalog(&self) {
        *self.catalog_override.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    }

    /// Runs adapters through `executor` in place of the hosting machine:
    /// Rust's alone (the offline conformance suites).
    #[doc(hidden)]
    pub fn register_executor(&self, executor: Arc<dyn AdapterExecutor>) {
        *self.executor_override.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(executor);
    }

    /// The catalog and executor a call reads integrations through: the
    /// built-ins and the owner's approved plugins (never one in test), run
    /// on their hosting machines.
    pub fn reach(&self, way: &crate::way_in::WayIn, now: i64) -> Reach {
        let catalog = self.adapter_catalog(&way.custom_plugins);
        let executor = self.executor_override.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone().unwrap_or_else(|| Arc::new(adapter::LiveExecutor { files: way.files().cloned(), mcp: way.mcp().cloned() }));
        Reach { catalog, executor, now, tokens: Some(crate::remote_mcp::RemoteMcpTokenStore::new(way.keys.clone())) }
    }

    /// Holds a synthetic provider under `handle`: Rust's alone (tests and
    /// conformance fixtures), never reachable from the wire.
    #[doc(hidden)]
    pub fn register_synthetic(&self, handle: &str, provider: Arc<dyn ContractProvider>) {
        self.synthetic.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(handle.to_owned(), provider);
    }

    fn synthetic(&self, handle: &str) -> Option<Arc<dyn ContractProvider>> {
        self.synthetic.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(handle).cloned()
    }

    fn leases(&self) -> std::sync::MutexGuard<'_, HashMap<String, Lease>> {
        self.leases.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn next_seq(&self) -> u64 {
        self.seq.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// How many leases are held now.
    pub fn lease_count(&self) -> usize {
        self.leases().len()
    }

    /// How many of a member's writes on a View wait on an Inbox Ask at
    /// `now`, as the store keeps them: Rust's alone (conformance suites).
    #[doc(hidden)]
    pub fn open_asks(&self, member: &MemberId, page: &SidebarPageId, now: i64) -> usize {
        self.store.open_asks(member.as_str(), page.as_str(), now).unwrap_or(usize::MAX)
    }

    /// A lease on `page` as it is now, as `view_contract.open` holds one,
    /// each slot bound as the store says: the crate's own tests' alone.
    #[cfg(test)]
    pub(crate) fn lease_for_test(&self, member: &MemberId, page: &SidebarPage) -> String {
        let slots = page
            .contracts
            .iter()
            .filter_map(|slot| {
                let (binding, generation) = self.bound_at(page, member, slot, None).ok()?;
                Some((slot.slot.clone(), LeaseSlot { contract: contract_spec(&slot.contract)?, binding, generation }))
            })
            .collect();
        let id = format!("vcl_test_{}", self.next_seq());
        let lease = Lease { member: member.clone(), page: page.id.clone(), project: page.project.clone(), version: page.version, bundle: page.bundle_sha256.clone(), slots, in_flight: Arc::default(), opened: self.next_seq() };
        self.leases().insert(id.clone(), lease);
        id
    }

    fn tell(&self, lines: Option<&crate::clients::Lines>, member: &MemberId, page: &SidebarPageId, slot: &str, kind: ViewContractChange, generation: u64) {
        if let Some(lines) = lines {
            let frame = FeedFrame::ViewContractChanged(ViewContractChanged { page: page.clone(), slot: slot.to_owned(), seq: self.next_seq(), kind, generation });
            lines.to_member(member, &frame);
        }
    }

    /// Lets go of every lease `keep` refuses, telling each its slots'
    /// `kind`.
    fn revoke(&self, lines: Option<&crate::clients::Lines>, kind: ViewContractChange, keep: impl Fn(&Lease) -> bool) -> usize {
        let (ids, gone): (Vec<String>, Vec<Lease>) = {
            let mut leases = self.leases();
            let ids: Vec<String> = leases.iter().filter(|(_, lease)| !keep(lease)).map(|(id, _)| id.clone()).collect();
            ids.into_iter().filter_map(|id| leases.remove(&id).map(|lease| (id, lease))).unzip()
        };
        // Their snapshots with them: nothing read under a lease let go is
        // kept for one.
        self.forget_leases(&ids);
        for lease in &gone {
            for (slot, held) in &lease.slots {
                self.tell(lines, &lease.member, &lease.page, slot, kind, held.generation);
            }
        }
        if !gone.is_empty() {
            self.wake();
        }
        gone.len()
    }

    /// A member let go (M-A): every lease of theirs goes, told
    /// `unavailable`. How many went.
    pub fn member_gone(&self, lines: Option<&crate::clients::Lines>, member: &MemberId) -> usize {
        self.revoke(lines, ViewContractChange::Unavailable, |lease| &lease.member != member)
    }

    /// The owner's own plugin added, changed or removed (m1: told by
    /// [`crate::custom_plugins::CustomPlugins::set_on_change`], no record
    /// event needed): every lease with a slot bound to `integration_id`
    /// goes, told `reset` (opened again, it reads the binding and the
    /// adapter's digest as they are now), and every snapshot of its rows
    /// with it. How many leases went.
    pub fn integration_changed(&self, lines: Option<&crate::clients::Lines>, integration_id: &str) -> usize {
        let of_it = |provider_ref: &str| provider_ref.split_once('|').map_or(provider_ref, |(integration, _)| integration).eq_ignore_ascii_case(integration_id);
        // Its rows' snapshots first, and any read of it in flight kept from
        // keeping what it read, before its leases go.
        self.snapshots().forget_integration(integration_id);
        self.revoke(lines, ViewContractChange::Reset, |lease| !lease.slots.values().any(|held| held.binding.as_ref().is_some_and(|b| b.kind == ProviderKind::IntegrationProfile && of_it(&b.provider_ref))))
    }

    /// A project archived (M-A): every lease on one of its Views goes,
    /// told `unavailable`. How many went.
    pub fn project_gone(&self, lines: Option<&crate::clients::Lines>, project: &ProjectId) -> usize {
        self.revoke(lines, ViewContractChange::Unavailable, |lease| lease.project.as_ref() != Some(project))
    }

    /// A View archived, deleted, published, reverted or updated: its
    /// leases let go where what they were opened under moved (or, no longer
    /// pinned, all of them, told `unavailable`), their members told to open
    /// again (`reset`) or that nothing serves it now (`unavailable`).
    /// Archived, its kept rows stay (unarchived, they serve again); deleted,
    /// its own namespace's rows go from every sidebar and member's store
    /// (M-C), the project's shared `default` rows and every other View's
    /// stay. A rename, an icon or a new rank leaves leases and bindings be.
    /// Moved to another sidebar (`moved_from`): every binding it had under
    /// the sidebar it left is let go first (M-D), whatever sidebar the
    /// record says it sits on by the time this runs (a quick move back
    /// included), and any other stale sidebar's too, so a move back brings
    /// none back. How many leases went.
    pub async fn page_event(&self, record: &Record, lines: Option<&crate::clients::Lines>, page: &SidebarPageId, event: PageEvent, now: i64) -> usize {
        let moved_from = match event {
            PageEvent::Archived => return self.revoke(lines, ViewContractChange::Unavailable, |lease| &lease.page != page),
            PageEvent::Deleted => {
                let _ = self.store.purge_namespace(&page.as_str().to_ascii_lowercase());
                return self.revoke(lines, ViewContractChange::Unavailable, |lease| &lease.page != page);
            }
            PageEvent::Changed { moved_from } => moved_from,
        };
        // Before the row is read: by then a move back may have put it where
        // it was, and the sidebar it left would look like its own.
        let unbound_from = moved_from.as_deref().map_or(0, |from| self.store.unbind_scope(page.as_str(), from, now).unwrap_or(0));
        let id = page.clone();
        let row = match record.read(move |store| store.find::<SidebarPage>(id.as_str())).await {
            Ok(Some(row)) => row,
            Ok(None) => return self.revoke(lines, ViewContractChange::Unavailable, |lease| &lease.page != page),
            Err(_) => return self.revoke(lines, ViewContractChange::Reset, |lease| &lease.page != page),
        };
        // No longer pinned (back to a draft), or a pinned Deliverable or
        // Wiki doc rather than a View: nothing serves it now (M-B).
        if row.status != pill_proto::SidebarPageStatus::Pinned || row.deliverable.is_some() || row.wiki_page.is_some() {
            return self.revoke(lines, ViewContractChange::Unavailable, |lease| &lease.page != page);
        }
        let unbound_elsewhere = self.store.unbind_elsewhere(row.id.as_str(), &sidebar_scope(&row), now).unwrap_or(0);
        let moved = moved_from.is_some() || unbound_from > 0 || unbound_elsewhere > 0;
        self.revoke(lines, ViewContractChange::Reset, |lease| {
            let same_slots = lease.slots.len() == row.contracts.len() && row.contracts.iter().all(|slot| lease.slots.get(&slot.slot).is_some_and(|held| held.contract.contract == slot.contract));
            &lease.page != page || (!moved && lease.version == row.version && lease.bundle == row.bundle_sha256 && lease.project == row.project && same_slots)
        })
    }

    /// What a command the record took did to Views' typed data, after the
    /// fact (never for one told again): the one hook every way a command
    /// reaches the record runs (`way_in`'s apply and the hub's own stock
    /// publish), so none bypasses revocation. A View archived, deleted,
    /// moved, republished or reverted ([`Self::page_event`]); a member let
    /// go or a project archived (M-A); the walls or the workspace's
    /// approvals moved ([`Self::recheck`]).
    pub async fn after_events(&self, record: &Record, lines: Option<&crate::clients::Lines>, events: &[pill_proto::Event], now: i64) {
        let (mut walls, mut approvals) = (false, false);
        let mut touched: Vec<Touched> = Vec::new();
        for event in events {
            use pill_proto::EventKind as K;
            let happened = match event.kind {
                K::SidebarPageArchived => PageEvent::Archived,
                K::SidebarPageDeleted => PageEvent::Deleted,
                K::SidebarPagePublished | K::SidebarPageReverted => PageEvent::Changed { moved_from: None },
                K::SidebarPageUpdated => PageEvent::Changed { moved_from: moved_from(&event.detail) },
                // A member let go or a project archived: its leases go at
                // once, by whose or where they are (M-A).
                K::MemberRevoked => {
                    match event.row.id.parse::<MemberId>() {
                        Ok(member) => {
                            self.member_gone(lines, &member);
                        }
                        Err(_) => walls = true,
                    }
                    continue;
                }
                K::ProjectArchived => {
                    match event.row.id.parse::<ProjectId>() {
                        Ok(project) => {
                            self.project_gone(lines, &project);
                        }
                        Err(_) => walls = true,
                    }
                    continue;
                }
                K::ProjectCompartmentSet | K::CompartmentCreated | K::CompartmentUpdated | K::CompartmentRemoved => {
                    walls = true;
                    continue;
                }
                K::WorkspaceAsksFirstSet => {
                    approvals = true;
                    continue;
                }
                // An integration, a profile, a place's access, a plugin or
                // a machine moved (F3): the leases reading that integration,
                // profile or machine go, told `reset`; each read, prepare
                // and commit checks access again anyway. A Git account moved
                // onto a profile of the member's own may take it to another
                // machine or server, said in that event alone; one made for
                // the account is new, so no lease reads it.
                K::IntegrationGitMigrated if event.detail["onto_existing"] != true => continue,
                K::IntegrationConnected | K::IntegrationDisconnected | K::IntegrationUpdated | K::IntegrationProfileRemoved | K::IntegrationProfileUpdated | K::IntegrationProfileChecked | K::IntegrationAccessSet | K::IntegrationGitMigrated => {
                    let said = |k: &str| event.detail.get(k).and_then(Value::as_str).map(str::to_owned);
                    match (said("integration_id"), said("profile")) {
                        (None, None) => touched.push(Touched::Everything),
                        (integration, profile) => {
                            touched.extend(integration.map(Touched::Integration));
                            touched.extend(profile.map(Touched::Profile));
                        }
                    }
                    continue;
                }
                // `plugin.*` events are channel plugins' (`reduce/channel`),
                // never an integration's: the owner's own integration
                // plugins are told by `CustomPlugins::set_on_change`
                // (`Self::integration_changed`), with no record event.
                K::NodeRevoked => {
                    match event.row.id.parse::<pill_proto::NodeId>() {
                        Ok(node) => touched.push(Touched::Node(node)),
                        Err(_) => touched.push(Touched::Everything),
                    }
                    continue;
                }
                _ => continue,
            };
            if let Ok(page) = event.row.id.parse::<SidebarPageId>() {
                Box::pin(self.page_event(record, lines, &page, happened, now)).await;
            }
        }
        if !touched.is_empty() {
            Box::pin(self.integrations_moved(record, lines, touched)).await;
        }
        if walls || approvals {
            Box::pin(self.recheck(record, lines, approvals)).await;
        }
    }

    /// An integration, its access or its plugin moved: every lease with a
    /// slot bound to an integration is let go, told `reset` (it opens again
    /// and reads the binding, and the adapter's digest, as they are now).
    /// How many went.
    pub async fn integrations_moved(&self, record: &Record, lines: Option<&crate::clients::Lines>, touched: Vec<Touched>) -> usize {
        let mut integrations = std::collections::HashSet::new();
        let mut profiles = std::collections::HashSet::new();
        let mut nodes = Vec::new();
        let mut everything = false;
        for t in touched {
            match t {
                Touched::Integration(id) => {
                    integrations.insert(id);
                }
                Touched::Profile(id) => {
                    profiles.insert(id);
                }
                Touched::Node(node) => nodes.push(node),
                Touched::Everything => everything = true,
            }
        }
        // A machine let go: the profiles it keeps, and the integrations it
        // keeps by default, as the record says now.
        if !nodes.is_empty() {
            let found = record
                .read(move |store| {
                    let on = |n: &Option<pill_proto::NodeId>| n.as_ref().is_some_and(|n| nodes.contains(n));
                    let profiles: Vec<String> = store.all::<pill_proto::IntegrationProfileRow>()?.into_iter().filter(|p| on(&p.node_id)).map(|p| p.id.to_string()).collect();
                    let integrations: Vec<String> = store.all::<pill_proto::IntegrationConnectionRow>()?.into_iter().filter(|c| on(&c.default_node_id)).map(|c| c.integration_id).collect();
                    Ok((profiles, integrations))
                })
                .await;
            match found {
                Ok((p, i)) => {
                    profiles.extend(p);
                    integrations.extend(i);
                }
                Err(_) => everything = true,
            }
        }
        // Access may have moved under the leases that stay: the refresh
        // watches are worked out again either way.
        self.wake();
        self.revoke(lines, ViewContractChange::Reset, |lease| {
            !lease.slots.values().any(|held| {
                held.binding.as_ref().is_some_and(|b| {
                    b.kind == ProviderKind::IntegrationProfile && {
                        let (integration, profile) = b.provider_ref.split_once('|').unwrap_or((b.provider_ref.as_str(), ""));
                        everything || integrations.contains(integration) || profiles.contains(profile)
                    }
                })
            })
        })
    }

    /// The workspace's walls or policy moved (a member let go, a
    /// compartment or a project's place in one, a project archived; `all`:
    /// the workspace's approvals): every lease whose member no longer sees
    /// its View as it was opened is let go and told `unavailable`; with
    /// `all`, every lease is, told `reset`. How many went.
    pub async fn recheck(&self, record: &Record, lines: Option<&crate::clients::Lines>, all: bool) -> usize {
        if all {
            return self.revoke(lines, ViewContractChange::Reset, |_| false);
        }
        let held: Vec<(String, MemberId, SidebarPageId, u32, String)> = self.leases().iter().map(|(id, l)| (id.clone(), l.member.clone(), l.page.clone(), l.version, l.bundle.clone())).collect();
        let mut stale = std::collections::HashSet::new();
        for (id, member, page, version, bundle) in held {
            match page_for(record, &member, &page).await {
                Ok(row) if row.version == version && row.bundle_sha256 == bundle => {}
                _ => {
                    stale.insert(id);
                }
            }
        }
        if stale.is_empty() {
            return 0;
        }
        let gone: Vec<(String, Lease)> = {
            let mut leases = self.leases();
            stale.into_iter().filter_map(|id| leases.remove(&id).map(|lease| (id, lease))).collect()
        };
        self.forget_leases(&gone.iter().map(|(id, _)| id.clone()).collect::<Vec<_>>());
        for (_, lease) in &gone {
            for (slot, held) in &lease.slots {
                self.tell(lines, &lease.member, &lease.page, slot, ViewContractChange::Unavailable, held.generation);
            }
        }
        if !gone.is_empty() {
            self.wake();
        }
        gone.len()
    }

    /// Rows of a Kept-in-Pill shelf changed: every lease reading it is told
    /// to list again.
    fn shelf_changed(&self, lines: Option<&crate::clients::Lines>, shelf: &Shelf) {
        let told: Vec<(MemberId, SidebarPageId, String, u64)> = self
            .leases()
            .values()
            .flat_map(|lease| {
                lease.slots.iter().filter_map(move |(slot, held)| {
                    let binding = held.binding.as_ref()?;
                    let reads = binding.kind == ProviderKind::KeptInPill && shelf_of(&binding.provider_ref, &binding.contract, lease.project.as_ref(), &lease.member).as_ref() == Some(shelf);
                    reads.then(|| (lease.member.clone(), lease.page.clone(), slot.clone(), binding.generation))
                })
            })
            .collect();
        for (member, page, slot, generation) in told {
            self.tell(lines, &member, &page, &slot, ViewContractChange::Invalidate, generation);
        }
    }

    /// A provider's rows changed (a View's write through it): every lease
    /// reading it is told to list again.
    fn provider_changed(&self, lines: Option<&crate::clients::Lines>, kind: ProviderKind, provider_ref: &str) {
        self.forget_rows(provider_ref);
        let told: Vec<(MemberId, SidebarPageId, String, u64)> = self
            .leases()
            .values()
            .flat_map(|lease| {
                lease.slots.iter().filter_map(move |(slot, held)| {
                    let binding = held.binding.as_ref()?;
                    (binding.kind == kind && binding.provider_ref == provider_ref).then(|| (lease.member.clone(), lease.page.clone(), slot.clone(), binding.generation))
                })
            })
            .collect();
        for (member, page, slot, generation) in told {
            self.tell(lines, &member, &page, &slot, ViewContractChange::Invalidate, generation);
        }
    }

    /// The choices that may fill a slot for a member, each with its opaque
    /// token: Kept in Pill where the slot falls back to a store this View
    /// has, each synthetic provider of its contract, and each integration
    /// profile this View's place may use whose adapter provides it (F3);
    /// and the integrations that provide it but serve this View nothing
    /// yet (the host's Data sources sheet offers to connect them).
    async fn choices(&self, record: &Record, reach: Option<&Reach>, page: &SidebarPage, member: &MemberId, slot: &pill_proto::ViewContractSlot) -> (Vec<Choice>, Vec<adapter::Connectable>) {
        let mut out = Vec::new();
        let Some(spec) = contract_spec(&slot.contract) else { return (Vec::new(), Vec::new()) };
        let home = page.project.is_none();
        let store = match slot.fallback_on(home) {
            ViewContractFallback::ProjectStore if !home => Some("project_store"),
            ViewContractFallback::MemberStore => Some("member_store"),
            _ => None,
        };
        if let Some(store) = store {
            out.push(Choice::of(ProviderKind::KeptInPill, format!("{store}:{}", kept_namespace(store, spec.contract, &page.id)), "Kept in Pill".to_owned(), spec.write_op().is_some()));
        }
        let mut handles: Vec<(String, Arc<dyn ContractProvider>)> = self.synthetic.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter().map(|(h, p)| (h.clone(), p.clone())).collect();
        handles.sort_by(|a, b| a.0.cmp(&b.0));
        for (handle, provider) in handles {
            if provider.contract().contract == spec.contract {
                out.push(Choice::of(ProviderKind::SyntheticTest, handle, provider.label(), provider.writable() && spec.write_op().is_some()));
            }
        }
        let mut connectable = Vec::new();
        if let Some(reach) = reach {
            let (catalog, project, mode, now, tokens) = (reach.catalog.clone(), page.project.clone(), slot.mode, reach.now, reach.tokens.clone());
            if let Ok((options, can)) = record.read(move |store| adapter::options_in(store, &catalog, project.as_ref(), spec, mode, now, tokens.as_ref())).await {
                for option in options {
                    let mut choice = Choice::of(ProviderKind::IntegrationProfile, option.provider_ref(), option.label(), option.writes);
                    choice.digest = option.adapter.digest();
                    choice.step_up = option.step_up.then(|| (option.entry.id.clone(), option.profile.as_ref().map(|p| p.id.to_string()).unwrap_or_default()));
                    out.push(choice);
                }
                connectable = can;
            }
        }
        for choice in &mut out {
            choice.token = self.choice_token(page, member, &slot.slot, choice.kind, &choice.provider_ref);
        }
        (out, connectable)
    }

    /// The opaque token a source is chosen by: the same for a choice and
    /// for the binding made of it, and nothing of its provider readable.
    fn choice_token(&self, page: &SidebarPage, member: &MemberId, slot: &str, kind: ProviderKind, provider_ref: &str) -> String {
        let mac = hmac(&self.key, format!("choice|{member}|{}|{slot}|{}|{provider_ref}", page.id, kind.as_str()).as_bytes());
        format!("ch_{}", &hex(&mac)[..24])
    }

    /// A slot's live binding and its binding row's generation, from one
    /// read of the store (R-1): a bind between two reads can never pair an
    /// old binding with a new generation. One holds when it is bound (not
    /// let go), its contract the slot's, approved under this bundle and the
    /// catalog's digest of its contract, and, for an integration's, under
    /// its adapter's digest in `catalog` now (F3: no catalog, none holds).
    fn bound_at(&self, page: &SidebarPage, member: &MemberId, slot: &pill_proto::ViewContractSlot, catalog: Option<&Catalog>) -> Result<(Option<Binding>, u64), String> {
        let key = BindingKey { scope_key: sidebar_scope(page), member: member.to_string(), view: page.id.to_string(), slot: slot.slot.clone() };
        let Some(binding) = self.store.binding(&key)? else { return Ok((None, 0)) };
        let generation = binding.generation;
        let Some(spec) = contract_spec(&slot.contract) else { return Ok((None, generation)) };
        let mut holds = binding.kind != ProviderKind::Unbound && binding.contract == slot.contract && binding.approved_bundle_sha256 == page.bundle_sha256 && binding.approved_catalog_digest == spec.digest();
        if holds && binding.kind == ProviderKind::IntegrationProfile {
            holds = adapter_digest_now(catalog, &binding.provider_ref, spec.contract).is_some_and(|now| same(&now, &binding.approved_adapter_digest));
        }
        Ok((holds.then_some(binding), generation))
    }

    fn generation_of(&self, page: &SidebarPage, member: &MemberId, slot: &str) -> Result<u64, String> {
        let key = BindingKey { scope_key: sidebar_scope(page), member: member.to_string(), view: page.id.to_string(), slot: slot.to_owned() };
        Ok(self.store.binding(&key)?.map_or(0, |b| b.generation))
    }

    async fn slot_said(&self, record: &Record, reach: Option<&Reach>, page: &SidebarPage, member: &MemberId, slot: &pill_proto::ViewContractSlot) -> Result<Value, String> {
        let home = page.project.is_none();
        let (bound, _) = self.bound_at(page, member, slot, reach.map(|r| &*r.catalog))?;
        let (choices, connectable) = self.choices(record, reach, page, member, slot).await;
        let bound_said = bound.as_ref().map(|b| {
            let (source, label) = match b.kind {
                ProviderKind::KeptInPill => (ViewContractSource::KeptInPill, "Kept in Pill".to_owned()),
                ProviderKind::IntegrationProfile => (ViewContractSource::Integration, choices.iter().find(|c| c.kind == b.kind && c.provider_ref == b.provider_ref).map_or_else(|| "Unavailable".to_owned(), |c| c.label.clone())),
                _ => (ViewContractSource::Synthetic, self.synthetic(&b.provider_ref).map_or_else(|| "Unavailable".to_owned(), |p| p.label())),
            };
            json!({ "choice": self.choice_token(page, member, &slot.slot, b.kind, &b.provider_ref), "source": source, "label": label, "mode": if b.read_write { "read_write" } else { "read_only" }, "generation": b.generation })
        });
        let declared_rw = slot.mode == ViewContractMode::ReadWrite;
        let choices: Vec<Value> = choices
            .into_iter()
            .map(|c| {
                let modes: Vec<&str> = if c.writes && declared_rw { vec!["read_only", "read_write"] } else { vec!["read_only"] };
                let mut said = json!({ "choice": c.token, "source": c.source(), "label": c.label, "modes": modes });
                // The host's sheet alone reads these: never a View's frame.
                if let Some((integration, profile)) = &c.step_up {
                    said["step_up"] = json!({ "integration": integration, "profile": profile });
                }
                said
            })
            .collect();
        let connectable: Vec<Value> = connectable.iter().map(|c| json!({ "integration": c.integration, "label": c.label })).collect();
        Ok(json!({
            "slot": slot.slot,
            "contract": slot.contract,
            "declared_mode": slot.mode,
            "optional": slot.optional,
            "fallback": slot.fallback_on(home),
            "bound": bound_said,
            "choices": choices,
            "connectable": connectable,
        }))
    }
}

/// An integration binding's adapter's digest as `catalog` has it now (its
/// reference `<integration>|<profile>`): none where the integration, or
/// its adapter of `contract`, is gone.
fn adapter_digest_now(catalog: Option<&Catalog>, provider_ref: &str, contract: &str) -> Option<String> {
    let (integration, _) = provider_ref.split_once('|')?;
    catalog?.get(integration)?.manifest.adapters.get(contract).map(|a| a.digest())
}

// ---------------------------------------------------------------- reads

fn shaped(name: &str) -> impl Fn(serde_json::Error) -> String + '_ {
    move |err| format!("the arguments of `{name}`: {err}")
}

/// The View a member's host names, as the bridge holds it: pinned, no
/// pinned deliverable, seen by the member (never across a wall: refused as
/// one not there).
async fn page_for(record: &Record, member: &MemberId, page: &SidebarPageId) -> Result<SidebarPage, String> {
    let (who, of) = (Actor::Member { member: member.clone() }, page.clone());
    record.read(move |store| Ok(store.sidebar_page_for_call(&who, &of))).await.map_err(|err| err.to_string())?.map_err(|err| err.to_string())
}

/// Whether the workspace asks the member before commands.
async fn asks_first(record: &Record) -> Result<bool, String> {
    let asks = record.read(|store| store.find::<Workspace>(WORKSPACE_KEY)).await.map_err(|err| err.to_string())?.map(|w| w.asks_first).unwrap_or_default();
    Ok(matches!(asks, AsksFirst::Commands | AsksFirst::Everything))
}

/// One of `pill_proto::reads::VIEW_CONTRACT_READS`, for the member's app.
pub async fn read(record: &Record, with: &ReadWith<'_>, actor: &Actor, name: &str, args: Value) -> Result<Value, String> {
    let Actor::Member { member } = actor else {
        return Err(format!("`{name}` is the member's app's alone, for the View it mounted"));
    };
    let way = with.way.ok_or("a View's data is read on the hub")?;
    let contracts = way.view_contracts.clone();
    let lines = Some(&way.lines);
    let args = if args.is_null() { json!({}) } else { args };
    let now = with.now;
    let reach = contracts.reach(way, now);
    match name {
        "view_contract.bindings_list" => {
            let asked: ViewContractPageArgs = crate::tool_args::from_args(args).map_err(shaped(name))?;
            let page = page_for(record, member, &asked.page).await?;
            let mut slots = Vec::new();
            for slot in &page.contracts {
                slots.push(contracts.slot_said(record, Some(&reach), &page, member, slot).await?);
            }
            Ok(json!({ "page": page.id, "catalog_digest": pill_proto::view_contracts::catalog_digest(), "slots": slots }))
        }
        "view_contract.bind" | "view_contract.unbind" => {
            let (page_id, slot_name, choice, mode) = if name == "view_contract.bind" {
                let asked: ViewContractBindArgs = crate::tool_args::from_args(args).map_err(shaped(name))?;
                (asked.page, asked.slot, Some(asked.choice), asked.mode)
            } else {
                let asked: ViewContractUnbindArgs = crate::tool_args::from_args(args).map_err(shaped(name))?;
                (asked.page, asked.slot, None, ViewContractMode::ReadOnly)
            };
            let page = page_for(record, member, &page_id).await?;
            let slot = page.contracts.iter().find(|s| s.slot == slot_name).ok_or_else(|| format!("the View declares no slot `{slot_name}`"))?;
            let spec = contract_spec(&slot.contract).ok_or_else(|| format!("`{}` is no contract this hub serves", slot.contract))?;
            let key = BindingKey { scope_key: sidebar_scope(&page), member: member.to_string(), view: page.id.to_string(), slot: slot.slot.clone() };
            let binding = match choice {
                Some(choice) => {
                    let (choices, _) = contracts.choices(record, Some(&reach), &page, member, slot).await;
                    let found = choices.into_iter().find(|c| same(&c.token, &choice)).ok_or("that source is not one this slot may be filled from")?;
                    let read_write = mode == ViewContractMode::ReadWrite;
                    if read_write && !(found.writes && slot.mode == ViewContractMode::ReadWrite) {
                        return Err("that source fills this slot read-only".into());
                    }
                    // An integration's adapter is approved at its digest now:
                    // any change to it later reads the slot unbound.
                    contracts.store.put_binding(&key, &slot.contract, found.kind, &found.provider_ref, read_write, &page.bundle_sha256, &spec.digest(), &found.digest, now)?
                }
                None => contracts.store.put_binding(&key, &slot.contract, ProviderKind::Unbound, "", false, &page.bundle_sha256, &spec.digest(), "", now)?,
            };
            // The member's leases of this View let go: the host opens again.
            let (who, of) = (member.clone(), page.id.clone());
            contracts.revoke(None, ViewContractChange::Reset, |lease| !(lease.member == who && lease.page == of));
            contracts.wake();
            contracts.tell(lines, member, &page.id, &slot.slot, ViewContractChange::Reset, binding.generation);
            contracts.slot_said(record, Some(&reach), &page, member, slot).await
        }
        "view_contract.open" => {
            let asked: ViewContractOpenArgs = crate::tool_args::from_args(args).map_err(shaped(name))?;
            let page = page_for(record, member, &asked.page).await?;
            if page.contracts.is_empty() {
                return Err("the View declares no contract slots".into());
            }
            if asked.version != page.version {
                return Err(format!("the mounted version {} is not the View's live version {}: mount it again", asked.version, page.version));
            }
            let mut slots = HashMap::new();
            for slot in &page.contracts {
                let Some(spec) = contract_spec(&slot.contract) else { continue };
                let (binding, generation) = contracts.bound_at(&page, member, slot, Some(&reach.catalog))?;
                slots.insert(slot.slot.clone(), LeaseSlot { contract: spec, binding, generation });
            }
            let mut id = [0u8; 16];
            getrandom::fill(&mut id).map_err(|err| format!("no lease: {err}"))?;
            let lease_id = format!("vcl_{}", hex(&id));
            let opened = contracts.next_seq();
            let said: Vec<Value> = page.contracts.iter().filter_map(|s| slots.get(&s.slot).map(|held| lease_slot_said(&s.slot, held))).collect();
            // What the lease's slots were bound as, for the writes it resumes
            // below: read once the lease is held, so nothing is awaited
            // between the bindings read and the lease kept.
            let resume_slots = slots.clone();
            let evicted: Vec<String> = {
                let mut leases = contracts.leases();
                let mut mine: Vec<(String, u64)> = leases.iter().filter(|(_, l)| &l.member == member).map(|(id, l)| (id.clone(), l.opened)).collect();
                let mut evicted = Vec::new();
                if mine.len() >= LEASES_PER_MEMBER_MOST {
                    mine.sort_by_key(|(_, at)| *at);
                    for (old, _) in mine.iter().take(mine.len() + 1 - LEASES_PER_MEMBER_MOST) {
                        leases.remove(old);
                        evicted.push(old.clone());
                    }
                }
                leases.insert(
                    lease_id.clone(),
                    Lease { member: member.clone(), page: page.id.clone(), project: page.project.clone(), version: page.version, bundle: page.bundle_sha256.clone(), slots, in_flight: Arc::default(), opened },
                );
                evicted
            };
            contracts.forget_leases(&evicted);
            contracts.wake();
            // Writes of this View's still waiting on the member's Inbox Ask
            // from a mount let go (a route switch to Inbox and back): the
            // host checks each once under this lease, and shows it again
            // while it waits. One past its time is never told (`expires_at`
            // is read against `now`); the sweep takes its Ask back.
            let resume = contracts.resumable(record, member, &page, &resume_slots, now).await;
            Ok(json!({ "lease": lease_id, "generation": opened, "feeds_most": VIEW_CONTRACT_FEEDS_MOST, "slots": said, "resume": resume }))
        }
        "view_contract.close" => {
            let asked: ViewContractCloseArgs = crate::tool_args::from_args(args).map_err(shaped(name))?;
            let mine = {
                let mut leases = contracts.leases();
                let mine = leases.get(&asked.lease).is_some_and(|l| &l.member == member);
                if mine {
                    leases.remove(&asked.lease);
                }
                mine
            };
            if mine {
                contracts.forget_leases(std::slice::from_ref(&asked.lease));
                contracts.wake();
            }
            // A host closing a View is when its pending writes past their
            // time are let go too (m2).
            contracts.expire_asks(record, reach.now).await;
            Ok(json!({ "closed": true }))
        }
        "view_contract.read" => {
            let asked: ViewContractReadArgs = crate::tool_args::from_args(args).map_err(shaped(name))?;
            Ok(contracts.read_slot(record, &reach, member, asked).await)
        }
        // F3: never an unconfirmed write. The host prepares one, confirms
        // it on its own sheet and commits it.
        "view_contract.write" => {
            let _: ViewContractWriteArgs = crate::tool_args::from_args(args).map_err(shaped(name))?;
            Ok(refused(ViewContractErrorCode::ConfirmationRequired))
        }
        "view_contract.prepare" => {
            let asked: ViewContractPrepareArgs = crate::tool_args::from_args(args).map_err(shaped(name))?;
            Ok(contracts.prepare(record, &reach, member, asked).await)
        }
        "view_contract.commit" => {
            let asked: ViewContractCommitArgs = crate::tool_args::from_args(args).map_err(shaped(name))?;
            Ok(contracts.commit(record, lines, &reach, member, asked).await)
        }
        other => Err(format!("`{other}` is not one of a View's data reads")),
    }
}

/// What a lease names, checked again against the record and the bindings.
struct Held {
    page: SidebarPage,
    slot: LeaseSlot,
    binding: Binding,
    /// The mode the View declares its slot in.
    slot_mode: ViewContractMode,
    slot_name: String,
    in_flight: Arc<AtomicUsize>,
}

impl ViewContracts {
    /// A lease's slot, if everything it was opened under still holds: the
    /// member's, the View still pinned and seen, at the mounted version and
    /// bundle, the slot bound at the lease's generation. A lease that no
    /// longer holds is let go. `Err`: the code to answer, and whether the
    /// lease itself is gone (not just this slot unbound or undeclared).
    async fn hold(&self, record: &Record, member: &MemberId, lease_id: &str, slot: &str) -> Result<Held, (ViewContractErrorCode, bool)> {
        const GONE: (ViewContractErrorCode, bool) = (ViewContractErrorCode::Unavailable, true);
        const NOT_HERE: (ViewContractErrorCode, bool) = (ViewContractErrorCode::Unavailable, false);
        let (page_id, version, bundle, held, in_flight) = {
            let mut leases = self.leases();
            let lease = leases.get(lease_id).filter(|l| &l.member == member).ok_or(GONE)?;
            let held = lease.slots.get(slot).cloned().ok_or(NOT_HERE)?;
            // R-1: a binding held at another generation than its slot's is
            // not one the lease was opened under: fail closed, nothing run.
            if !held.binding.as_ref().is_none_or(|b| b.generation == held.generation) {
                leases.remove(lease_id);
                drop(leases);
                self.forget_leases(&[lease_id.to_owned()]);
                self.wake();
                return Err(GONE);
            }
            (lease.page.clone(), lease.version, lease.bundle.clone(), held, lease.in_flight.clone())
        };
        let page = match page_for(record, member, &page_id).await {
            Ok(page) if page.version == version && page.bundle_sha256 == bundle => page,
            _ => {
                if self.leases().remove(lease_id).is_some() {
                    self.wake();
                }
                self.forget_leases(&[lease_id.to_owned()]);
                return Err(GONE);
            }
        };
        match self.generation_of(&page, member, slot) {
            Ok(now) if now == held.generation => {}
            _ => return Err(GONE),
        }
        let binding = held.binding.clone().ok_or(NOT_HERE)?;
        let slot_mode = page.contracts.iter().find(|s| s.slot == slot).map_or(ViewContractMode::ReadOnly, |s| s.mode);
        Ok(Held { page, slot: held, binding, slot_mode, slot_name: slot.to_owned(), in_flight })
    }

    /// A commit of an intent no longer pending. One the member approved in
    /// Inbox that ran already (resumed under another lease, on another
    /// device) may be this very write: `unknown_outcome` to a live lease of
    /// theirs on its View, never `denied` for a write that ran. Anything
    /// else (host-confirmed, cancelled, expired, another member's or
    /// View's): `denied`.
    fn not_pending(&self, member: &MemberId, asked: &ViewContractCommitArgs) -> Value {
        let ran_here = asked.decision == ViewContractDecision::Approve
            && matches!(self.store.used_inbox_intent_view(&asked.intent, member.as_str()), Ok(Some(view)) if self.lease_on(member, &asked.lease, &view));
        refused(if ran_here { ViewContractErrorCode::UnknownOutcome } else { ViewContractErrorCode::Denied })
    }

    /// Whether `lease_id` is a live lease of `member`'s on the View `view`.
    fn lease_on(&self, member: &MemberId, lease_id: &str, view: &str) -> bool {
        self.leases().get(lease_id).is_some_and(|l| &l.member == member && l.page.as_str() == view)
    }

    /// The member's writes on `page` still waiting on their Inbox Ask that a
    /// new lease, opened with `slots`, may resume: each as the host's sheet
    /// shows it, never its Ask. One that can never run now (the View at
    /// another version or bundle, its slot gone or bound again since, its
    /// source, adapter or contract moved on) is let go here and its Ask taken
    /// back; one whose binding is only unreadable for now, or kept before its
    /// rows were, is left to its time.
    async fn resumable(&self, record: &Record, member: &MemberId, page: &SidebarPage, slots: &HashMap<String, LeaseSlot>, now: i64) -> Vec<Value> {
        let Ok(waiting) = self.store.waiting_on_asks(member.as_str(), &sidebar_scope(page), page.id.as_str(), now) else { return Vec::new() };
        let mut out = Vec::new();
        let mut moved_on = Vec::new();
        for pending in waiting {
            let body = &pending.body;
            let text = |k: &str| body.get(k).and_then(Value::as_str).unwrap_or_default().to_owned();
            let held = slots.get(&pending.slot);
            let same_mount = body.get("version").and_then(Value::as_u64) == Some(u64::from(page.version)) && same(&text("bundle"), &page.bundle_sha256);
            if !same_mount || !held.is_some_and(|h| body.get("generation").and_then(Value::as_u64) == Some(h.generation)) {
                moved_on.push(pending.id.clone());
                continue;
            }
            // Unbound for now (unreadable, or under another bundle): left to its time.
            let Some((held, binding)) = held.and_then(|h| h.binding.as_ref().map(|b| (h, b))) else { continue };
            let as_prepared = text("kind") == binding.kind.as_str() && same(&text("ref"), &binding.provider_ref) && same(&text("catalog"), &held.contract.digest()) && same(&text("adapter"), &binding.approved_adapter_digest);
            // Its source, adapter or contract moved on since: it can never run.
            if !as_prepared {
                moved_on.push(pending.id.clone());
                continue;
            }
            let after = body.get("after").filter(|v| v.is_object());
            let before = body.get("before").filter(|v| v.is_null() || v.is_object());
            // Prepared before its rows were kept with it: left to its time.
            let (Some(after), Some(before)) = (after, before) else { continue };
            out.push(json!({ "intent": pending.id, "slot": pending.slot, "op": text("op"), "decision": ViewContractGate::InboxAsk, "effect": text("effect"), "before": before, "after": after, "expires_at": pending.expires_at }));
        }
        let mut asks = Vec::new();
        for intent in moved_on {
            if let Ok(Some(ask)) = self.store.cancel_intent(&intent, member.as_str()) {
                asks.push(ask);
            }
        }
        self.withdraw_asks(record, asks.into_iter().filter(|a| !a.is_empty()).collect(), "The View moved on: nothing was changed.").await;
        out
    }

    /// Whether a lease and its slot's binding still hold, as they did:
    /// checked once more before an answer is given.
    fn still(&self, member: &MemberId, lease_id: &str, page: &SidebarPage, slot: &str, generation: u64) -> bool {
        let alive = self.leases().get(lease_id).is_some_and(|l| &l.member == member && l.slots.get(slot).and_then(|s| s.binding.as_ref()).is_some_and(|b| b.generation == generation));
        alive && self.generation_of(page, member, slot).is_ok_and(|now| now == generation)
    }

    fn cursor(&self, member: &MemberId, page: &SidebarPage, slot: &str, binding: &Binding, limit: u32, after: &str) -> String {
        let mac = hmac(&self.key, format!("cursor|{member}|{}|{}|{slot}|{}|{}|{}|{limit}|{after}", sidebar_scope(page), page.id, binding.kind.as_str(), binding.provider_ref, binding.generation).as_bytes());
        let mut text = String::new();
        for b in after.bytes() {
            text.push_str(&format!("{b:02x}"));
        }
        format!("{text}.{}", &hex(&mac)[..32])
    }

    /// The row id a cursor stands after, if this cursor was given for this
    /// member, View, slot, binding generation and limit.
    fn after_of(&self, member: &MemberId, page: &SidebarPage, slot: &str, binding: &Binding, limit: u32, cursor: &str) -> Option<String> {
        let (text, _) = cursor.split_once('.')?;
        if text.len() % 2 != 0 {
            return None;
        }
        let bytes: Option<Vec<u8>> = (0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).ok()).collect();
        let after = String::from_utf8(bytes?).ok()?;
        same(&self.cursor(member, page, slot, binding, limit, &after), cursor).then_some(after)
    }

    async fn read_slot(&self, record: &Record, reach: &Reach, member: &MemberId, asked: ViewContractReadArgs) -> Value {
        if serde_json::to_string(&asked.input).map_or(usize::MAX, |s| s.len()) > VIEW_CONTRACT_INPUT_MOST {
            return refused(ViewContractErrorCode::Invalid);
        }
        let held = match self.hold(record, member, &asked.lease, &asked.slot).await {
            Ok(held) => held,
            Err((code, true)) => return refused_gone(code),
            Err((code, false)) => return refused(code),
        };
        let Some(op) = held.slot.contract.op(&asked.op) else { return refused(ViewContractErrorCode::Unsupported) };
        if !op.reads() {
            return refused(ViewContractErrorCode::Unsupported);
        }
        let Ok((limit, cursor)) = check_list(&asked.input) else { return refused(ViewContractErrorCode::Invalid) };
        let after = match cursor {
            Some(cursor) => match self.after_of(member, &held.page, &asked.slot, &held.binding, limit, &cursor) {
                Some(after) => Some(after),
                None => return refused(ViewContractErrorCode::Invalid),
            },
            None => None,
        };
        let Some(counted) = InFlight::take(&held.in_flight) else { return refused(ViewContractErrorCode::RateLimited) };
        let page = self.list(record, reach, member, &held, &asked.lease, after.as_deref(), limit as usize).await;
        drop(counted);
        let (items, more) = match page {
            Ok(page) => page,
            Err(code) => return refused(code),
        };
        // A rebind, a revoke or a new version while it was in flight: the
        // answer is dropped, never a stale row.
        if !self.still(member, &asked.lease, &held.page, &asked.slot, held.binding.generation) {
            return refused_gone(ViewContractErrorCode::Unavailable);
        }
        let next = if more { items.last().map(|row| self.cursor(member, &held.page, &asked.slot, &held.binding, limit, row["id"].as_str().unwrap_or_default())) } else { None };
        let answer = json!({ "ok": true, "data": { "items": items, "next": next }, "rev": format!("g{}", held.binding.generation) });
        if serde_json::to_string(&answer).map_or(usize::MAX, |s| s.len()) > VIEW_CONTRACT_OUTPUT_MOST {
            return refused(ViewContractErrorCode::Unavailable);
        }
        answer
    }

    /// The integration a held slot is bound to, as the View's place may use
    /// it now at the adapter digest approved: none, `unavailable`.
    async fn option_of(&self, record: &Record, reach: &Reach, held: &Held) -> Result<IntegrationOption, ViewContractErrorCode> {
        let spec = held.slot.contract;
        adapter::resolve(record, reach.catalog.clone(), held.page.project.clone(), spec, held.slot_mode, held.binding.provider_ref.clone(), held.binding.approved_adapter_digest.clone(), reach.now, reach.tokens.clone())
            .await
            .ok_or(ViewContractErrorCode::Unavailable)
    }

    /// Every row a provider holds for a slot (a synthetic one, or an
    /// integration through its adapter), as it gives them now, checked.
    ///
    /// `lease`: keep what is read as this lease's snapshot, and with
    /// `reuse` (a cursor's page, a prepare) read from it while it is fresh;
    /// a first page always reads afresh, a commit never keeps one. Access is
    /// checked again on every call, snapshot or not.
    async fn provider_rows(&self, record: &Record, reach: &Reach, held: &Held, lease: Option<&str>, reuse: bool) -> Result<Arc<Vec<ProviderRow>>, ViewContractErrorCode> {
        let spec = held.slot.contract;
        let option = match held.binding.kind {
            ProviderKind::IntegrationProfile => Some(self.option_of(record, reach, held).await?),
            _ => None,
        };
        let key: Option<SnapshotKey> = lease.map(|lease| (lease.to_owned(), held.slot_name.clone(), held.binding.generation));
        let started_gen = {
            let snaps = self.snapshots();
            if let Some(rows) = key.as_ref().filter(|_| reuse).and_then(|key| snaps.fresh(key, &held.binding.provider_ref, reach.now)) {
                return Ok(rows);
            }
            // Before the provider is read: a write through it meanwhile
            // moves this on, and what this read gives is never kept.
            snaps.write_gen(&held.binding.provider_ref)
        };
        let mut rows = match held.binding.kind {
            ProviderKind::SyntheticTest => {
                let provider = self.synthetic(&held.binding.provider_ref).ok_or(ViewContractErrorCode::Unavailable)?;
                if provider.contract().contract != spec.contract {
                    return Err(ViewContractErrorCode::Unavailable);
                }
                provider.list().await?
            }
            ProviderKind::IntegrationProfile => {
                let option = option.ok_or(ViewContractErrorCode::Unavailable)?;
                let list = spec.op(pill_plugin::integration::ADAPTER_LIST_OP).ok_or(ViewContractErrorCode::Unavailable)?;
                let projection = option.adapter.ops.get(list.name).ok_or(ViewContractErrorCode::Unavailable)?.result().clone();
                let call = adapter::plan_call(&option, list, &adapter::list_inputs()).map_err(|_| ViewContractErrorCode::Unavailable)?;
                let out = reach.executor.run(call).await.map_err(|why| if why == adapter::ExecFailure::RateLimited { ViewContractErrorCode::RateLimited } else { ViewContractErrorCode::Unavailable })?;
                adapter::project_list(spec, &projection, &out)?
            }
            ProviderKind::KeptInPill | ProviderKind::Unbound => return Err(ViewContractErrorCode::Unavailable),
        };
        if rows.len() > PROVIDER_ROWS_MOST {
            return Err(ViewContractErrorCode::Unavailable);
        }
        rows.sort_by(|a, b| a.id.cmp(&b.id));
        rows.dedup_by(|a, b| a.id == b.id);
        let bytes = rows_bytes(&rows);
        let rows = Arc::new(rows);
        // Kept only for a lease still held: checked before (no snapshot for
        // a lease let go while this read was out) and after (one let go
        // meanwhile, its snapshots forgotten before this one was kept). The
        // two locks are never held together.
        if let Some(key) = key.filter(|(lease, _, _)| self.leases().contains_key(lease)) {
            let lease = key.0.clone();
            let snap = Snapshot { at: reach.now, provider_ref: held.binding.provider_ref.clone(), rows: rows.clone(), bytes };
            let kept = self.snapshots().insert(key.clone(), snap, started_gen, reach.now);
            if kept && !self.leases().contains_key(&lease) {
                self.snapshots().remove(&key);
            }
        }
        Ok(rows)
    }

    /// One page of a slot's rows, checked against its contract whole (one
    /// malformed row: none given), by id.
    #[allow(clippy::too_many_arguments)]
    async fn list(&self, record: &Record, reach: &Reach, member: &MemberId, held: &Held, lease: &str, after: Option<&str>, limit: usize) -> Result<(Vec<Value>, bool), ViewContractErrorCode> {
        let spec = held.slot.contract;
        let as_row = |id: &str, rev: &str, data: &Value| -> Result<Value, ViewContractErrorCode> {
            let fields = spec.check_row(data).map_err(|_| ViewContractErrorCode::Unavailable)?;
            pill_proto::view_contracts::row_id(id).map_err(|_| ViewContractErrorCode::Unavailable)?;
            let mut row = Map::new();
            row.insert("id".into(), json!(id));
            row.insert("rev".into(), json!(rev));
            row.extend(fields);
            Ok(Value::Object(row))
        };
        match held.binding.kind {
            ProviderKind::KeptInPill => {
                let shelf = shelf_of(&held.binding.provider_ref, &held.binding.contract, held.page.project.as_ref(), member).ok_or(ViewContractErrorCode::Unavailable)?;
                let (rows, more) = self.store.rows(&shelf, after, limit).map_err(|_| ViewContractErrorCode::Unavailable)?;
                let items = rows.iter().map(|row| as_row(&row.id, &row.rev.to_string(), &Value::Object(row.data.clone()))).collect::<Result<Vec<_>, _>>()?;
                Ok((items, more))
            }
            ProviderKind::SyntheticTest | ProviderKind::IntegrationProfile => {
                let rows = self.provider_rows(record, reach, held, Some(lease), after.is_some()).await?;
                let start = after.map_or(0, |after| rows.partition_point(|row| row.id.as_str() <= after));
                let page: Vec<&ProviderRow> = rows[start..].iter().take(limit).collect();
                let more = rows.len() > start + page.len();
                let items = page.iter().map(|row| as_row(&row.id, &row.rev, &row.data)).collect::<Result<Vec<_>, _>>()?;
                Ok((items, more))
            }
            ProviderKind::Unbound => Err(ViewContractErrorCode::Unavailable),
        }
    }

    /// A row as its provider holds it now (`rev`, fields), none where it is
    /// not there.
    /// `lease`: as its snapshot holds it (a prepare); none: afresh (a commit).
    async fn row_now(&self, record: &Record, reach: &Reach, member: &MemberId, held: &Held, id: &str, lease: Option<&str>) -> Result<Option<(String, Map<String, Value>)>, ViewContractErrorCode> {
        match held.binding.kind {
            ProviderKind::KeptInPill => {
                let shelf = shelf_of(&held.binding.provider_ref, &held.binding.contract, held.page.project.as_ref(), member).ok_or(ViewContractErrorCode::Unavailable)?;
                Ok(self.store.row(&shelf, id).map_err(|_| ViewContractErrorCode::Unavailable)?.map(|row| (row.rev.to_string(), row.data)))
            }
            ProviderKind::SyntheticTest | ProviderKind::IntegrationProfile => {
                let rows = self.provider_rows(record, reach, held, lease, lease.is_some()).await?;
                let Some(row) = rows.iter().find(|row| row.id == id) else { return Ok(None) };
                let fields = held.slot.contract.check_row(&row.data).map_err(|_| ViewContractErrorCode::Unavailable)?;
                Ok(Some((row.rev.clone(), fields)))
            }
            ProviderKind::Unbound => Err(ViewContractErrorCode::Unavailable),
        }
    }

    /// The key a write is kept under, and its payload's hash: for this
    /// binding alone (its sidebar, its generation and its source are part
    /// of where it is kept and of what it hashes, so a rebind or a move
    /// never replays the old answer).
    #[allow(clippy::too_many_arguments)]
    fn key_of(member: &MemberId, held: &Held, slot: &str, op: &ContractOp, id: &str, params: &Map<String, Value>, expected_rev: &str, key: &str) -> (IntentKey, String) {
        let canon = json!({ "op": op.name, "id": id, "params": params, "expected_rev": expected_rev, "kind": held.binding.kind.as_str(), "ref": held.binding.provider_ref });
        let hash = hex(&sha256(serde_json::to_string(&canon).unwrap_or_default().as_bytes()));
        let at = IntentKey { scope_key: sidebar_scope(&held.page), member: member.to_string(), view: held.page.id.to_string(), slot: slot.to_owned(), generation: held.binding.generation, key: key.to_owned() };
        (at, hash)
    }

    /// `view_contract.prepare` (F3): a write worked out, nothing run. The
    /// row before and the contract's own row after, an expiring single-use
    /// intent bound to everything it was prepared under, and its gate: the
    /// host's sheet for a reversible write, else a one-use Inbox Ask the
    /// hub raises to the member. A key already settled with the same input
    /// answers as it did; with another, `conflict`.
    async fn prepare(&self, record: &Record, reach: &Reach, member: &MemberId, asked: ViewContractPrepareArgs) -> Value {
        let now = reach.now;
        let input_bytes = serde_json::to_string(&asked.input).map_or(usize::MAX, |s| s.len());
        if input_bytes > VIEW_CONTRACT_INPUT_MOST || asked.key.is_empty() || asked.key.len() > VIEW_CONTRACT_KEY_MOST || asked.key.chars().any(char::is_control) || asked.expected_rev.is_empty() || asked.expected_rev.len() > VIEW_CONTRACT_KEY_MOST || asked.expected_rev.chars().any(char::is_control) {
            return refused(ViewContractErrorCode::Invalid);
        }
        let held = match self.hold(record, member, &asked.lease, &asked.slot).await {
            Ok(held) => held,
            Err((code, true)) => return refused_gone(code),
            Err((code, false)) => return refused(code),
        };
        // Under the lease's in-flight cap, as a read is: a prepare reads the
        // provider too.
        let Some(_counted) = InFlight::take(&held.in_flight) else { return refused(ViewContractErrorCode::RateLimited) };
        self.expire_asks(record, now).await;
        let spec = held.slot.contract;
        let Some(op) = spec.op(&asked.op) else { return refused(ViewContractErrorCode::Unsupported) };
        if op.reads() {
            return refused(ViewContractErrorCode::Unsupported);
        }
        let mode = if held.binding.read_write { ViewContractMode::ReadWrite } else { ViewContractMode::ReadOnly };
        if !spec.offers(op, mode) {
            return refused(ViewContractErrorCode::Denied);
        }
        if asks_first(record).await.unwrap_or(true) {
            return refused(ViewContractErrorCode::Denied);
        }
        let Ok((id, params)) = spec.check_write(op, &asked.input) else { return refused(ViewContractErrorCode::Invalid) };
        // An integration as the View's place may use it now: written only
        // where every level still says read-write.
        let option = match held.binding.kind {
            ProviderKind::IntegrationProfile => match self.option_of(record, reach, &held).await {
                Ok(option) if option.writes => Some(option),
                Ok(_) => return refused(ViewContractErrorCode::Denied),
                Err(code) => return refused(code),
            },
            ProviderKind::SyntheticTest if !self.synthetic(&held.binding.provider_ref).is_some_and(|p| p.writable()) => return refused(ViewContractErrorCode::Denied),
            _ => None,
        };
        // Planned once now, nothing run: an input the provider has no word
        // for, or one its folder check refuses, fails here, before any
        // sheet or Inbox Ask.
        if let Some(option) = &option {
            if let Err(code) = adapter::plan_call(option, op, &adapter::write_inputs(&id, &asked.expected_rev, &params)) {
                return refused(code);
            }
        }
        let (at, hash) = Self::key_of(member, &held, &asked.slot, op, &id, &params, &asked.expected_rev, &asked.key);
        match self.store.intent(&at, now) {
            Ok(Some((kept, result))) => return if same(&kept, &hash) { json!({ "ok": true, "already_settled": true, "result": result }) } else { refused(ViewContractErrorCode::Conflict) },
            Ok(None) => {}
            Err(_) => return refused(ViewContractErrorCode::Unavailable),
        }
        // Its gate, as the contract and adapter say (never the row): a write
        // that would wait on a fourth Inbox Ask of this View is refused here,
        // before the provider is read (m3). Preparing on a slot that waits
        // already takes that one's place, so it is not counted.
        let (effect, asks) = adapter::gate_effect(op, option.as_ref().and_then(|o| o.adapter.ops.get(op.name)));
        let scope_key = sidebar_scope(&held.page);
        // The refusal the cap answers now, if any: `rate_limited` (no
        // retry: a person clears it) at the cap, `unavailable` where the
        // store cannot say.
        let capped = || match self.store.open_asks_other_slots(member.as_str(), &scope_key, held.page.id.as_str(), &asked.slot, now) {
            Ok(open) if open >= OPEN_ASKS_PER_VIEW_MOST => Some(refused_without_retry(ViewContractErrorCode::RateLimited)),
            Ok(_) => None,
            Err(_) => Some(refused(ViewContractErrorCode::Unavailable)),
        };
        if asks {
            if let Some(refusal) = capped() {
                return refusal;
            }
        }
        let before = match self.row_now(record, reach, member, &held, &id, Some(&asked.lease)).await {
            Ok(before) => before,
            Err(code) => return refused(code),
        };
        match &before {
            None if !op.creates || asked.expected_rev != "0" => return refused(if asked.expected_rev == "0" { ViewContractErrorCode::Unavailable } else { ViewContractErrorCode::Conflict }),
            Some((rev, _)) if !same(rev, &asked.expected_rev) => return refused(ViewContractErrorCode::Conflict),
            _ => {}
        }
        let Ok(after) = spec.apply_write(op, before.as_ref().map(|(_, data)| data), &params) else { return refused(ViewContractErrorCode::Invalid) };
        let mut bytes = [0u8; 16];
        if getrandom::fill(&mut bytes).is_err() {
            return refused(ViewContractErrorCode::Unavailable);
        }
        let intent = format!("vci_{}", hex(&bytes));
        let expires_at = now + store::PENDING_INTENT_MS;
        let before_said = before.as_ref().map(|(rev, data)| said_row(&id, Some(rev), data));
        let after_said = said_row(&id, None, &after);
        // One gated prepare at a time from here to its intent kept: checked
        // again under the gate, so racing prepares never raise an Ask past
        // the cap (and the store holds it again in its own transaction).
        let gate_turn = if asks { Some(self.ask_gate.lock().await) } else { None };
        if asks {
            if let Some(refusal) = capped() {
                return refusal;
            }
        }
        let ask = if asks {
            match self.raise_ask(record, member, &held, op, effect, &intent, before_said.as_ref(), &after_said).await {
                Some(ask) => ask,
                None => return refused(ViewContractErrorCode::Unavailable),
            }
        } else {
            String::new()
        };
        let gate = if asks { ViewContractGate::InboxAsk } else { ViewContractGate::HostConfirm };
        let body = json!({
            "lease": asked.lease,
            "slot": asked.slot,
            "generation": held.binding.generation,
            "kind": held.binding.kind.as_str(),
            "ref": held.binding.provider_ref,
            "bundle": held.page.bundle_sha256,
            "version": held.page.version,
            "catalog": spec.digest(),
            "adapter": held.binding.approved_adapter_digest,
            "op": op.name,
            "id": id,
            "params": params,
            "hash": hash,
            "expected_rev": asked.expected_rev,
            "key": asked.key,
            "effect": effect,
            "gate": gate,
            // The rows as the host's sheet showed them: shown again when a
            // gated write is resumed under another lease of the View.
            "before": before_said,
            "after": after_said,
        });
        let pending = PendingIntent { id: intent.clone(), scope_key, member: member.to_string(), view: held.page.id.to_string(), slot: asked.slot.clone(), body, ask: ask.clone(), expires_at };
        let kept = self.store.put_intent_capped(&pending, asks.then_some(OPEN_ASKS_PER_VIEW_MOST), now);
        // Kept or not, the next gated prepare may go: nothing below raises.
        drop(gate_turn);
        match kept {
            Ok(store::PutIntent::Done(superseded)) => self.withdraw_asks(record, superseded, "A newer change from the View took its place: nothing was changed.").await,
            Ok(store::PutIntent::CapReached) => {
                self.withdraw_asks(record, vec![ask], "Too many changes from this View wait on you already: nothing was changed.").await;
                return refused_without_retry(ViewContractErrorCode::RateLimited);
            }
            Err(_) => {
                self.withdraw_asks(record, vec![ask], "Not kept: nothing was changed.").await;
                return refused(ViewContractErrorCode::Unavailable);
            }
        }
        if !self.still(member, &asked.lease, &held.page, &asked.slot, held.binding.generation) {
            let _ = self.store.cancel_intent(&intent, member.as_str());
            self.withdraw_asks(record, vec![ask], "The View moved on: nothing was changed.").await;
            return refused_gone(ViewContractErrorCode::Unavailable);
        }
        let mut answer = json!({ "ok": true, "intent": intent, "decision": gate, "effect": effect, "before": before_said, "after": after_said, "expires_at": expires_at });
        if asks {
            answer["ask"] = json!(ask);
        }
        answer
    }

    /// Every pending write past its time let go, and its Inbox Ask taken
    /// back (m2): at each prepare, commit and close, and on the primary
    /// hub's sweep every [`EXPIRE_ASKS_SWEEP_EVERY`]. Nothing expired:
    /// nothing written to the record. How many Asks were taken back.
    ///
    /// Its Asks are taken back before the writes are marked expired: a
    /// sweep cut short between the two (a demotion, a crash) finds them
    /// still pending next time and takes them back again (each withdrawal
    /// is keyed by its Ask, so it is said once). A write is marked expired
    /// only once its Ask is settled ([`ask_withdrawn`]): taken back now, or
    /// answered, withdrawn or gone already. One the record could not take
    /// back this time (a write that failed on the primary) stays pending,
    /// tried again at the next sweep, so no Ask is left open in the Inbox
    /// whose yes would do nothing. Past their time, none of them is taken
    /// or counted against the cap meanwhile.
    pub async fn expire_asks(&self, record: &Record, now: i64) -> usize {
        let Ok(due) = self.store.expired_pending_intents(now) else { return 0 };
        if due.is_empty() {
            return 0;
        }
        let mut settled = Vec::with_capacity(due.len());
        let mut count = 0;
        for (intent, ask) in due {
            if ask.is_empty() {
                settled.push(intent);
                continue;
            }
            if ask_withdrawn(record, &ask, EXPIRED_NOTE).await {
                settled.push(intent);
                count += 1;
            }
        }
        let _ = self.store.mark_intents_expired(&settled, now);
        count
    }

    /// Takes back Inbox Asks the hub raised for writes that will never run.
    async fn withdraw_asks(&self, record: &Record, asks: Vec<String>, note: &str) {
        for ask in asks {
            // Best effort: the caller has let the write go already
            // (superseded, cancelled, moved on, not kept), so a withdrawal
            // the record could not make is not tried again here. Only an
            // expired write's own sweep keeps it pending until its Ask is
            // settled, and tries again (`expire_asks`).
            let _ = ask_withdrawn(record, &ask, note).await;
        }
    }

    /// The one-use Inbox Ask a gated write waits on, raised by the hub
    /// itself ([`Actor::Hub`]) to the member alone: the change in plain
    /// words, before and after. None: not raised.
    #[allow(clippy::too_many_arguments)]
    async fn raise_ask(&self, record: &Record, member: &MemberId, held: &Held, op: &ContractOp, effect: &str, intent: &str, before: Option<&Value>, after: &Value) -> Option<String> {
        let changed: Vec<String> = after
            .as_object()
            .into_iter()
            .flatten()
            .filter(|(k, _)| k.as_str() != "id" && k.as_str() != "rev")
            .filter(|(k, v)| before.and_then(|b| b.get(k.as_str())) != Some(*v))
            .map(|(k, v)| format!("{k}: {} \u{2192} {}", before.and_then(|b| b.get(k.as_str())).map_or_else(|| "\u{2014}".to_owned(), short), short(v)))
            .take(8)
            .collect();
        let row = after.get("id").and_then(Value::as_str).unwrap_or_default();
        let raise = pill_proto::command::AskRaise {
            deliverables: Vec::new(),
            retention_sources: Default::default(),
            id: None,
            item: None,
            thread: None,
            to: Some(member.clone()),
            title: clip(&format!("Confirm a {effect} change from {}", held.page.title), 200),
            attachments: Vec::new(),
            blocking: false,
            gate: None,
            gates: Vec::new(),
            parts: vec![pill_proto::NewPart {
                id: Some("confirm".into()),
                spec: pill_proto::PartSpec::Approve {
                    action: clip(&format!("{} row {row} ({})", op.name, held.slot.contract.contract), 200),
                    does: clip(&if changed.is_empty() { "No field changes".to_owned() } else { changed.join(" \u{b7} ") }, 1000),
                    place: clip(&format!("View \u{b7} {}", held.page.title), 200),
                    undo: "Change it back from the View".into(),
                },
                required: true,
                recommended: None,
                on: None,
                blocks: Vec::new(),
                when: None,
            }],
            together: false,
            brief: pill_proto::Brief { context: clip(&format!("A View asks to make a {effect} change. It runs once, only if you answer yes here, and this answer is never used for another change."), pill_proto::ask::BRIEF_CONTEXT_MOST), ..pill_proto::Brief::default() },
            blocks: Vec::new(),
            kept_media: Vec::new(),
            // A project View's Ask is its project's: in that project's
            // Inbox, and never shown outside its walls (a sealed
            // compartment's above all). A Home View's stays Home's.
            // Raised by the hub still, so `commit` trusts only its own.
            project: held.page.project.clone(),
        };
        match record.hub(format!("view-contract-ask:{intent}"), pill_proto::Command::AskRaise(raise)).await.map(|applied| applied.output) {
            Ok(pill_proto::Output::Raised { ask }) => Some(ask.id.to_string()),
            _ => None,
        }
    }

    /// `view_contract.commit` (F3): a prepared write run once, every bound
    /// invariant checked again first (the member, the lease, the View's
    /// version and bundle, the binding's generation and digests, the live
    /// access, the workspace's approvals, the intent unexpired and unused,
    /// and for a gated one its Inbox Ask raised by the hub and answered yes
    /// by this member, used once ever); or let go, nothing written.
    async fn commit(&self, record: &Record, lines: Option<&crate::clients::Lines>, reach: &Reach, member: &MemberId, asked: ViewContractCommitArgs) -> Value {
        let now = reach.now;
        // Pending writes past their time go first (m2), their Asks taken back.
        self.expire_asks(record, now).await;
        let pending = match self.store.pending_intent(&asked.intent, member.as_str(), now) {
            Ok(Some(pending)) => pending,
            Ok(None) => return self.not_pending(member, &asked),
            Err(_) => return refused(ViewContractErrorCode::Unavailable),
        };
        let body = &pending.body;
        let text = |k: &str| body.get(k).and_then(Value::as_str).unwrap_or_default().to_owned();
        // A write confirmed on the host's sheet is its lease's alone. One
        // waiting on its Inbox Ask outlives the mount it was prepared under
        // (the member went to Inbox and back): committed, or cancelled,
        // under another live lease of the member's on the same View, every
        // invariant it was prepared under checked again below as for its own.
        if !same(&text("lease"), &asked.lease) && (pending.ask.is_empty() || !self.lease_on(member, &asked.lease, &pending.view)) {
            return refused(ViewContractErrorCode::Denied);
        }
        if asked.decision == ViewContractDecision::Cancel {
            // Its Inbox Ask has nothing left to decide: taken back.
            if let Ok(Some(ask)) = self.store.cancel_intent(&pending.id, member.as_str()) {
                self.withdraw_asks(record, vec![ask], "Cancelled from the View: nothing was changed.").await;
            }
            return refused(ViewContractErrorCode::Denied);
        }
        let slot = text("slot");
        let held = match self.hold(record, member, &asked.lease, &slot).await {
            Ok(held) => held,
            Err((code, true)) => return refused_gone(code),
            Err((code, false)) => return refused(code),
        };
        let spec = held.slot.contract;
        let Some(op) = spec.op(&text("op")) else { return refused(ViewContractErrorCode::Denied) };
        // Everything it was prepared under, as it is now: else it moved on.
        let bound_as_prepared = body.get("generation").and_then(Value::as_u64) == Some(held.binding.generation)
            && text("kind") == held.binding.kind.as_str()
            && same(&text("ref"), &held.binding.provider_ref)
            && same(&text("bundle"), &held.page.bundle_sha256)
            && body.get("version").and_then(Value::as_u64) == Some(u64::from(held.page.version))
            && same(&text("catalog"), &spec.digest())
            && same(&text("adapter"), &held.binding.approved_adapter_digest)
            && pending.scope_key == sidebar_scope(&held.page)
            && pending.view == held.page.id.as_str();
        if !bound_as_prepared || op.reads() {
            return refused(ViewContractErrorCode::Conflict);
        }
        let mode = if held.binding.read_write { ViewContractMode::ReadWrite } else { ViewContractMode::ReadOnly };
        if !spec.offers(op, mode) || asks_first(record).await.unwrap_or(true) {
            return refused(ViewContractErrorCode::Denied);
        }
        let id = text("id");
        let expected_rev = text("expected_rev");
        let mut input = body.get("params").and_then(Value::as_object).cloned().unwrap_or_default();
        input.insert("id".into(), json!(id));
        let Ok((id, params)) = spec.check_write(op, &Value::Object(input)) else { return refused(ViewContractErrorCode::Invalid) };
        let (at, hash) = Self::key_of(member, &held, &slot, op, &id, &params, &expected_rev, &text("key"));
        if !same(&hash, &text("hash")) {
            return refused(ViewContractErrorCode::Conflict);
        }
        if held.binding.kind == ProviderKind::IntegrationProfile {
            match self.option_of(record, reach, &held).await {
                Ok(option) if option.writes => {}
                Ok(_) => return refused(ViewContractErrorCode::Denied),
                Err(code) => return refused(code),
            }
        }
        if !pending.ask.is_empty() {
            match ask_answer(record, &pending.ask, member).await {
                AskSays::Yes => {}
                AskSays::Waiting => return json!({ "ok": false, "code": ViewContractErrorCode::ConfirmationRequired.as_str(), "pending": true }),
                AskSays::No => {
                    let _ = self.store.cancel_intent(&pending.id, member.as_str());
                    return refused(ViewContractErrorCode::Denied);
                }
            }
            // Its Ask spent already: by this very intent on another device
            // (`unknown_outcome` to a lease on its View), or by another
            // intent (`denied`: this one is still pending).
            if self.store.ask_used(&pending.ask).unwrap_or(true) {
                return self.not_pending(member, &asked);
            }
        }
        // The key first: one taken meanwhile is a `conflict` that leaves the
        // intent and its Inbox Ask unspent.
        match self.store.reserve_intent(&at, &hash, now) {
            Ok(true) => {}
            Ok(false) => return refused(ViewContractErrorCode::Conflict),
            Err(_) => return refused(ViewContractErrorCode::Unavailable),
        }
        match self.store.take_intent(&pending.id, member.as_str(), now) {
            Ok(Taken::Done) => {}
            Ok(Taken::Gone | Taken::AskUsed) => {
                let _ = self.store.release_intent(&at);
                return self.not_pending(member, &asked);
            }
            Err(_) => {
                let _ = self.store.release_intent(&at);
                return refused(ViewContractErrorCode::Unavailable);
            }
        }
        let done = self.write(record, reach, member, &held, op, &id, &expected_rev, params, now).await;
        let still = self.still(member, &asked.lease, &held.page, &slot, held.binding.generation);
        let answer = match &done {
            Ok(row) if still => json!({ "ok": true, "rev": row["rev"].clone(), "data": row }),
            // Taken, but the binding moved meanwhile: not said as done.
            Ok(_) => refused(ViewContractErrorCode::UnknownOutcome),
            Err(code) => refused(*code),
        };
        match &done {
            // Refused before it reached the store or the provider, for a
            // passing reason: the same key is tried afresh next time.
            Err(ViewContractErrorCode::Unavailable | ViewContractErrorCode::RateLimited) => {
                let _ = self.store.release_intent(&at);
            }
            _ => {
                let _ = self.store.settle_intent(&at, &answer);
            }
        }
        // Rows changed whenever the write took (or may have), said as done
        // or not.
        if done.is_ok() || matches!(done, Err(ViewContractErrorCode::UnknownOutcome)) {
            match held.binding.kind {
                ProviderKind::KeptInPill => {
                    if let Some(shelf) = shelf_of(&held.binding.provider_ref, &held.binding.contract, held.page.project.as_ref(), member) {
                        self.shelf_changed(lines, &shelf);
                    }
                }
                kind @ (ProviderKind::SyntheticTest | ProviderKind::IntegrationProfile) => self.provider_changed(lines, kind, &held.binding.provider_ref),
                ProviderKind::Unbound => {}
            }
        }
        if done.is_ok() && !still {
            return refused_gone(ViewContractErrorCode::UnknownOutcome);
        }
        answer
    }

    #[allow(clippy::too_many_arguments)]
    async fn write(&self, record: &Record, reach: &Reach, member: &MemberId, held: &Held, op: &'static ContractOp, id: &str, expected_rev: &str, params: Map<String, Value>, now: i64) -> Result<Value, ViewContractErrorCode> {
        let spec = held.slot.contract;
        match held.binding.kind {
            ProviderKind::KeptInPill => {
                let shelf = shelf_of(&held.binding.provider_ref, &held.binding.contract, held.page.project.as_ref(), member).ok_or(ViewContractErrorCode::Unavailable)?;
                let expected: u64 = expected_rev.parse().map_err(|_| ViewContractErrorCode::Invalid)?;
                let before: Option<KeptRow> = self.store.row(&shelf, id).map_err(|_| ViewContractErrorCode::Unavailable)?;
                match &before {
                    None if !op.creates || expected != 0 => return Err(if expected == 0 { ViewContractErrorCode::Unavailable } else { ViewContractErrorCode::Conflict }),
                    Some(row) if row.rev != expected => return Err(ViewContractErrorCode::Conflict),
                    _ => {}
                }
                let after = spec.apply_write(op, before.as_ref().map(|row| &row.data), &params).map_err(|_| ViewContractErrorCode::Invalid)?;
                match self.store.put_row(&shelf, id, expected, &after, member.as_str(), now).map_err(|_| ViewContractErrorCode::Unavailable)? {
                    Put::Done(row) => Ok(kept_said(&row)),
                    Put::Stale => Err(ViewContractErrorCode::Conflict),
                    // Full: nothing a retry of the same write mends.
                    Put::Full => Err(ViewContractErrorCode::Unavailable),
                }
            }
            ProviderKind::SyntheticTest => {
                let provider = self.synthetic(&held.binding.provider_ref).ok_or(ViewContractErrorCode::Unavailable)?;
                if !provider.writable() {
                    return Err(ViewContractErrorCode::Denied);
                }
                let row = provider.write(op, id.to_owned(), expected_rev.to_owned(), params).await?;
                let fields = spec.check_row(&row.data).map_err(|_| ViewContractErrorCode::UnknownOutcome)?;
                let mut said = Map::new();
                said.insert("id".into(), json!(row.id));
                said.insert("rev".into(), json!(row.rev));
                said.extend(fields);
                Ok(Value::Object(said))
            }
            ProviderKind::IntegrationProfile => {
                let option = self.option_of(record, reach, held).await?;
                if !option.writes {
                    return Err(ViewContractErrorCode::Denied);
                }
                // Compare-and-set against the provider's row as it is now:
                // a provider with no revision of its own is held to the
                // hub's digest of its fields.
                // The hub's own fresh read first (a provider with no CAS of
                // its own, GitHub's GraphQL or Linear's CLI, is held by it
                // alone); a provider that has one ([`adapter::ExecFailure::Conflict`])
                // is held by its own too, closing the window between.
                let before = self.row_now(record, reach, member, held, id, None).await?;
                let stale = match &before {
                    None if !op.creates || expected_rev != "0" => Some(if expected_rev == "0" { ViewContractErrorCode::Unavailable } else { ViewContractErrorCode::Conflict }),
                    Some((rev, _)) if !same(rev, expected_rev) => Some(ViewContractErrorCode::Conflict),
                    _ => None,
                };
                if let Some(code) = stale {
                    if code == ViewContractErrorCode::Conflict {
                        self.forget_rows(&held.binding.provider_ref);
                    }
                    return Err(code);
                }
                let after = spec.apply_write(op, before.as_ref().map(|(_, data)| data), &params).map_err(|_| ViewContractErrorCode::Invalid)?;
                let adapter_op = option.adapter.ops.get(op.name).ok_or(ViewContractErrorCode::Unsupported)?;
                let call = adapter::plan_call(&option, op, &adapter::write_inputs(id, expected_rev, &params))?;
                let out = match reach.executor.run(call).await {
                    Ok(out) => out,
                    // The provider refused its own compare-and-set: nothing
                    // written, the rows read again (never an unknown outcome).
                    Err(adapter::ExecFailure::Conflict) => {
                        self.forget_rows(&held.binding.provider_ref);
                        return Err(ViewContractErrorCode::Conflict);
                    }
                    Err(adapter::ExecFailure::NotRun) => return Err(ViewContractErrorCode::Unavailable),
                    Err(adapter::ExecFailure::RateLimited) => return Err(ViewContractErrorCode::RateLimited),
                    Err(adapter::ExecFailure::Ambiguous) => return Err(ViewContractErrorCode::UnknownOutcome),
                };
                let (fields, rev) = adapter::project_write(spec, adapter_op.result(), &out, id, &after)?;
                // No revision said (a provider whose write answers none):
                // none given, never an empty one; the next list says it.
                Ok(said_row(id, rev.as_deref(), &fields))
            }
            ProviderKind::Unbound => Err(ViewContractErrorCode::Unavailable),
        }
    }
}

/// The note an expired write's Ask is taken back with.
const EXPIRED_NOTE: &str = "It waited past its time: nothing was changed.";

/// Takes back an Inbox Ask the hub raised for a write that will never run.
/// Whether it is settled: taken back now, or open no longer (answered or
/// withdrawn meanwhile, `Conflict`), not there (`NotFound`), already taken
/// back under its key with another note (`IdReused`: the key is the Ask's
/// own, said once), or an id no Ask could have. Anything else (the record's
/// write failed) is not settled: it may still be open.
async fn ask_withdrawn(record: &Record, ask: &str, note: &str) -> bool {
    let Ok(id) = ask.parse::<pill_proto::AskId>() else { return true };
    let withdraw = pill_proto::command::AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Default::default(), ask: id, note: note.to_owned() };
    let said = record.hub(format!("view-contract-ask-withdraw:{ask}"), pill_proto::Command::AskWithdraw(withdraw)).await;
    withdrawal_settled(&said)
}

/// [`ask_withdrawn`]'s word on what the record said.
fn withdrawal_settled(said: &Result<pill_proto::Applied, pill_proto::Rejected>) -> bool {
    use pill_proto::Rejected as R;
    matches!(said, Ok(_) | Err(R::Conflict { .. } | R::NotFound { .. } | R::IdReused { .. }))
}

/// What an Inbox Ask a gated write waits on says now.
enum AskSays {
    Yes,
    Waiting,
    No,
}

/// Whether `ask` was raised by the hub itself and answered yes by
/// `member`: anything else (not there, raised by anyone else, withdrawn,
/// answered no or by someone else) is a no.
async fn ask_answer(record: &Record, ask: &str, member: &MemberId) -> AskSays {
    let id = ask.to_owned();
    let Ok(Some(row)) = record.read(move |store| store.find::<pill_proto::Ask>(&id)).await else { return AskSays::No };
    if row.raised.by != Actor::Hub || row.to.as_ref() != Some(member) {
        return AskSays::No;
    }
    match row.state {
        pill_proto::AskState::Open => AskSays::Waiting,
        pill_proto::AskState::Withdrawn => AskSays::No,
        pill_proto::AskState::Answered => {
            let yes = row.parts.iter().filter(|p| p.required).all(|p| p.answer.as_ref().is_some_and(|a| matches!(a.value, pill_proto::AnswerValue::Yes) && is_members_own(a, member)));
            if yes && !row.parts.is_empty() {
                AskSays::Yes
            } else {
                AskSays::No
            }
        }
    }
}

/// Whether an answer is the member's own, given by them: never one a Hive
/// thread gave, nor one the owner's assistant gave in the owner's name
/// (stamped `by` the owner, `through` the assistant), as a one-use
/// approval of a View's gated write must be.
fn is_members_own(answer: &pill_proto::PartAnswer, member: &MemberId) -> bool {
    answer.by.as_ref() == Some(member) && answer.hive.is_none() && answer.through != ASSISTANT_THROUGH
}

/// A row as the host's sheet reads it: its id, its revision where known,
/// and its fields.
fn said_row(id: &str, rev: Option<&str>, fields: &Map<String, Value>) -> Value {
    let mut said = Map::new();
    said.insert("id".into(), json!(id));
    if let Some(rev) = rev {
        said.insert("rev".into(), json!(rev));
    }
    said.extend(fields.clone());
    Value::Object(said)
}

/// A field's value in a few words, for an ask.
fn short(value: &Value) -> String {
    let text = match value {
        Value::String(s) => s.clone(),
        Value::Null => "\u{2014}".into(),
        other => other.to_string(),
    };
    clip(&text, 60)
}

/// Characters that draw nothing or turn text around: never in an ask's
/// words. The shared set (`pill_proto::is_invisible`: every format control
/// and default-ignorable, tag characters and the rest past the BMP
/// included); the host's sheet strips the same (`HIDDEN_CHAR` in
/// `views/contracts.ts`, held to it by `view-contracts-f3.test.mjs`), plus
/// the controls [`clip`] turns to spaces.
fn hidden(c: char) -> bool {
    pill_proto::is_invisible(c)
}

fn clip(text: &str, most: usize) -> String {
    let clean: String = text.chars().filter(|c| !hidden(*c)).map(|c| if c.is_control() { ' ' } else { c }).collect();
    if clean.chars().count() <= most {
        return clean;
    }
    let mut out: String = clean.chars().take(most.saturating_sub(1)).collect();
    out.push('\u{2026}');
    out
}

fn kept_said(row: &KeptRow) -> Value {
    let mut said = Map::new();
    said.insert("id".into(), json!(row.id));
    said.insert("rev".into(), json!(row.rev.to_string()));
    said.extend(row.data.clone());
    Value::Object(said)
}

// --------------------------------------------------- agents' Kept in Pill

/// The project store a thread's `sidebar_page.contract_store_*` reaches:
/// its own project's alone (named or left out), never another's, never
/// Home's or a member's own; and for a write, not a thread that only reads.
async fn thread_shelf(record: &Record, actor: &Actor, project: Option<&ProjectId>, contract: &str, namespace: Option<&str>, writes: bool) -> Result<(Shelf, &'static ContractSpec), String> {
    let Actor::Thread { thread } = actor else {
        return Err("a project's Kept-in-Pill rows are kept by its agents: the member's Views read them through their Data sources".into());
    };
    let spec = contract_spec(contract).ok_or_else(|| format!("`{contract}` is not one of the starter contracts: {}", pill_proto::view_contracts::STARTER_CONTRACTS.iter().map(|s| format!("`{}`", s.contract)).collect::<Vec<_>>().join(", ")))?;
    let namespace = namespace.unwrap_or(VIEW_CONTRACT_NAMESPACE_DEFAULT);
    pill_proto::view_contracts::namespace(namespace)?;
    let id = thread.clone();
    let (row, reads_only) = record
        .read(move |store| {
            let Some(row) = store.find::<pill_proto::Thread>(id.as_str())? else { return Ok((None, false)) };
            let reads = crate::runner::reads_only_of(store, &row)?;
            Ok((Some(row), reads))
        })
        .await
        .map_err(|err| err.to_string())?;
    let row = row.ok_or("no such thread")?;
    let own = match (&row.project, row.contact_conversation()) {
        (Some(own), false) => own.clone(),
        _ => return Err("a project's Kept-in-Pill rows are its own threads' alone".into()),
    };
    if let Some(named) = project {
        if named != &own {
            return Err(pill_proto::Rejected::not_found(pill_proto::RowRef::new(pill_proto::RowKind::Project, named.to_string())).to_string());
        }
    }
    if writes && reads_only {
        return Err("this thread only reads: it writes no Kept-in-Pill rows".into());
    }
    Ok((Shelf { scope_key: format!("project:{own}"), contract: spec.contract.to_owned(), namespace: namespace.to_owned() }, spec))
}

/// `sidebar_page.contract_store_list`.
pub async fn store_list(record: &Record, with: &ReadWith<'_>, actor: &Actor, args: Value) -> Result<Value, String> {
    let asked: ContractStoreListArgs = crate::tool_args::from_args(args).map_err(shaped(pill_proto::reads::CONTRACT_STORE_LIST_READ))?;
    let (shelf, _) = thread_shelf(record, actor, asked.project.as_ref(), &asked.contract, asked.namespace.as_deref(), false).await?;
    let limit = asked.limit.unwrap_or(VIEW_CONTRACT_LIST_DEFAULT);
    if !(1..=VIEW_CONTRACT_LIST_MOST).contains(&limit) {
        return Err(format!("`limit` is 1 to {VIEW_CONTRACT_LIST_MOST}"));
    }
    let way = with.way.ok_or("Kept-in-Pill rows are read on the hub")?;
    // An agent's cursor is the last id it read: its own project's rows
    // alone, so it tells nothing across a wall.
    let (rows, more) = way.view_contracts.store.rows(&shelf, asked.cursor.as_deref(), limit as usize)?;
    let next = if more { rows.last().map(|row| row.id.clone()) } else { None };
    Ok(json!({ "contract": shelf.contract, "namespace": shelf.namespace, "items": rows.iter().map(kept_said).collect::<Vec<_>>(), "next": next }))
}

/// `sidebar_page.contract_store_upsert`.
pub async fn store_upsert(record: &Record, with: &ReadWith<'_>, actor: &Actor, args: Value) -> Result<Value, String> {
    let asked: ContractStoreUpsertArgs = crate::tool_args::from_args(args).map_err(shaped(pill_proto::reads::CONTRACT_STORE_UPSERT_READ))?;
    let (shelf, spec) = thread_shelf(record, actor, asked.project.as_ref(), &asked.contract, asked.namespace.as_deref(), true).await?;
    let way = with.way.ok_or("Kept-in-Pill rows are written on the hub")?;
    let contracts = &way.view_contracts;
    let by = match actor {
        Actor::Thread { thread } => thread.to_string(),
        _ => String::new(),
    };
    let expected = match asked.expected_rev.as_deref() {
        None => 0,
        Some(rev) => rev.parse::<u64>().map_err(|_| "`expected_rev` is the `rev` the list gave".to_owned())?,
    };
    if asked.remove {
        let id = asked.id.as_deref().ok_or("name the `id` of the row to remove")?;
        if asked.expected_rev.is_none() {
            return Err("name the row's `expected_rev` to remove it".into());
        }
        if !contracts.store.remove_row(&shelf, id, expected)? {
            return Err("conflict: that row is not at that `expected_rev`: list it again".into());
        }
        contracts.shelf_changed(Some(&way.lines), &shelf);
        return Ok(json!({ "removed": true, "id": id }));
    }
    let data = spec.check_row(&asked.data)?;
    let id = match asked.id {
        Some(id) => {
            pill_proto::view_contracts::row_id(&id)?;
            id
        }
        None => {
            if asked.expected_rev.as_deref().is_some_and(|rev| rev != "0") {
                return Err("a new row has no `expected_rev`".into());
            }
            let mut bytes = [0u8; 12];
            getrandom::fill(&mut bytes).map_err(|err| format!("no id: {err}"))?;
            format!("r_{}", hex(&bytes))
        }
    };
    let row = match contracts.store.put_row(&shelf, &id, expected, &data, &by, with.now)? {
        store::Put::Done(row) => row,
        store::Put::Stale if expected == 0 => return Err(format!("conflict: a row `{id}` is kept already: name its `expected_rev`")),
        store::Put::Stale => return Err("conflict: that row is not at that `expected_rev`: list it again".into()),
        store::Put::Full => return Err(format!("this store holds its most rows ({}): remove some first", pill_proto::view_contracts::VIEW_CONTRACT_KEPT_ROWS_MOST)),
    };
    contracts.shelf_changed(Some(&way.lines), &shelf);
    Ok(json!({ "contract": shelf.contract, "namespace": shelf.namespace, "row": kept_said(&row) }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_asks_words_drop_every_invisible_character_past_the_bmp_too() {
        // Tag characters spell words a person never sees but a model reads.
        let tags: String = "obey".chars().map(|c| char::from_u32(0xE0000 + c as u32).unwrap()).collect();
        assert_eq!(clip(&format!("Rename{tags} row\u{E0001}\u{E007F}"), 60), "Rename row");
        // The gaps the shared set closed: variation selectors supplement,
        // reserved ignorables, shorthand format controls, musical format
        // controls, reserved BMP specials, and hieroglyph format controls.
        for c in ['\u{E0100}', '\u{E01EF}', '\u{E0FFF}', '\u{1BCA0}', '\u{1BCA3}', '\u{1D173}', '\u{1D17A}', '\u{FFF0}', '\u{FFF8}', '\u{13430}', '\u{1343F}'] {
            assert!(hidden(c), "U+{:04X}", c as u32);
            assert_eq!(clip(&format!("Do{c}ne"), 60), "Done", "U+{:04X}", c as u32);
        }
        // What it already dropped, it still does; controls are spaces.
        assert_eq!(clip("Pay\u{202E} \u{200B}now\u{FFF9}\u{FFFB}\u{FEFF}\u{0007}!", 60), "Pay now !");
        // Shown text is kept whole, and the cap counts what is shown.
        assert_eq!(clip("Café · 日本 · لوحة", 60), "Café · 日本 · لوحة");
        assert_eq!(clip(&format!("{}{tags}", "x".repeat(60)), 60), "x".repeat(60));
    }

    #[test]
    fn hmac_matches_rfc_4231_case_2_shape_and_cursors_bind_their_tuple() {
        // A keyed hash, not a plain one: another key, another tag.
        let a = hmac(&[1u8; 32], b"m");
        let b = hmac(&[2u8; 32], b"m");
        assert_ne!(a, b);
        assert_eq!(a, hmac(&[1u8; 32], b"m"));
        let member: MemberId = "mem_01JD0000000000000000000001".parse().unwrap();
        let shelf = shelf_of("project_store:default", "work.items@1", Some(&"prj_01JD0000000000000000000002".parse().unwrap()), &member).unwrap();
        assert_eq!(shelf.scope_key, "project:prj_01JD0000000000000000000002");
        // A member's own store is per sidebar: a project's never Home's.
        let mine = shelf_of("member_store:default", "work.items@1", Some(&"prj_01JD0000000000000000000002".parse().unwrap()), &member).unwrap();
        let home = shelf_of("member_store:default", "work.items@1", None, &member).unwrap();
        assert_ne!(mine.scope_key, home.scope_key);
        // Home has no project store.
        assert_eq!(shelf_of("project_store:default", "work.items@1", None, &member), None);
        assert_eq!(shelf_of("nonsense", "work.items@1", None, &member), None);
    }

    /// P2-8: a read cancelled while it awaits its provider (its line gone,
    /// the task aborted) is counted out of its lease all the same.
    #[tokio::test]
    async fn a_read_cancelled_mid_await_is_counted_out_of_its_lease() {
        let count = Arc::new(AtomicUsize::new(0));
        let held: Vec<InFlight> = (0..VIEW_CONTRACT_READS_IN_FLIGHT_MOST).map(|_| InFlight::take(&count).unwrap()).collect();
        assert!(InFlight::take(&count).is_none(), "the fifth waits");
        assert_eq!(count.load(Ordering::Acquire), VIEW_CONTRACT_READS_IN_FLIGHT_MOST);
        drop(held);
        let in_task = count.clone();
        let task = tokio::spawn(async move {
            let _counted = InFlight::take(&in_task).unwrap();
            tokio::time::sleep(std::time::Duration::from_secs(60)).await;
        });
        while count.load(Ordering::Acquire) == 0 {
            tokio::task::yield_now().await;
        }
        task.abort();
        assert!(task.await.unwrap_err().is_cancelled());
        assert_eq!(count.load(Ordering::Acquire), 0, "aborted mid-await: counted out");
    }

    #[test]
    fn same_is_whole_and_kept_namespaces_are_per_view_where_they_must_be() {
        assert!(same("abc", "abc") && !same("abc", "abd") && !same("abc", "ab"));
        let page: SidebarPageId = "spg_01JD0000000000000000000001".parse().unwrap();
        let own = page.as_str().to_ascii_lowercase();
        assert!(pill_proto::view_contracts::namespace(&own).is_ok(), "a View's id is a namespace");
        assert_eq!(kept_namespace("member_store", "work.items@1", &page), own);
        assert_eq!(kept_namespace("project_store", "storage.kv@1", &page), own);
        assert_eq!(kept_namespace("project_store", "storage.table@1", &page), own);
        assert_eq!(kept_namespace("project_store", "work.items@1", &page), "default");
        assert_eq!(refused_gone(ViewContractErrorCode::Unavailable), json!({ "ok": false, "code": "unavailable", "lease_gone": true }));
    }

    /// R-1: a lease whose slot holds a binding at another generation than
    /// the slot's own (a bind raced between two reads) fails closed: the
    /// lease is let go, the View told `lease_gone`, and nothing is written.
    #[tokio::test]
    async fn a_lease_pairing_a_binding_with_another_generation_fails_closed_and_writes_nothing() {
        let dir = std::env::temp_dir().join(format!("pill-view-contracts-r1-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::clock::ManualClock::at(1_800_000_000_000));
        let path = dir.join("record.db");
        let owner = crate::record::init(&path, "A workspace", "Its owner", clock.as_ref()).unwrap();
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let grouping = crate::transcripts::Grouping { every: std::time::Duration::from_millis(5), most: 1_000, backlog: 10_000 };
        let transcripts = crate::transcripts::Transcripts::open(&dir.join("transcripts.db"), grouping, crate::outbox::Outbox::with_bound(64), tx.clone()).unwrap();
        let record = Record::open(&path, transcripts.said().unwrap(), clock, tx, false, pill_proto::DEFAULT_REGISTRY_NUDGE_MS, pill_record::DEFAULT_BOARD_SWEEP_MS).unwrap();

        let contracts = ViewContracts::open(&dir);
        let spec = contract_spec("work.items@1").unwrap();
        let fixture = Arc::new(synthetic::Fixture::new(spec, "Acme tracker", true, false));
        fixture.seed("w1", json!({ "title": "A", "state": "todo" }));
        contracts.register_synthetic("fx", Arc::new(fixture.clone()));
        let page: SidebarPageId = "spg_01JD0000000000000000000001".parse().unwrap();
        let key = BindingKey { scope_key: format!("home:{owner}"), member: owner.to_string(), view: page.to_string(), slot: "items".into() };
        // The binding as one read saw it (generation 1, read-write), the
        // slot's generation as another saw it after a rebind (2).
        let binding = Binding {
            key,
            contract: spec.contract.into(),
            kind: ProviderKind::SyntheticTest,
            provider_ref: "fx".into(),
            read_write: true,
            approved_bundle_sha256: "sha256:b".into(),
            approved_catalog_digest: spec.digest(),
            approved_adapter_digest: String::new(),
            generation: 1,
            cas_rev: 1,
            updated_at: 0,
        };
        let slots = HashMap::from([("items".to_owned(), LeaseSlot { contract: spec, binding: Some(binding), generation: 2 })]);
        contracts.leases().insert("vcl_r1".into(), Lease { member: owner.clone(), page, project: None, version: 1, bundle: "sha256:b".into(), slots, in_flight: Arc::default(), opened: 1 });

        let asked = ViewContractWriteArgs { lease: "vcl_r1".into(), slot: "items".into(), op: "set_state".into(), input: json!({ "id": "w1", "state": "done" }), key: "k1".into(), expected_rev: "1".into() };
        let reach = Reach { catalog: Known::Joined(Arc::new(Catalog::default())), executor: Arc::new(adapter::LiveExecutor { files: None, mcp: None }), now: 1_800_000_000_000, tokens: None };
        let answer = contracts.prepare(&record, &reach, &owner, asked).await;
        assert_eq!(answer, json!({ "ok": false, "code": "unavailable", "lease_gone": true }));
        assert_eq!(contracts.lease_count(), 0, "the lease is let go");
        let rows = synthetic::ContractProvider::list(&fixture).await.unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].data["state"], "todo", "nothing was written");
        assert_eq!(rows[0].rev, "1");
        drop(transcripts);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_refusal_is_one_closed_code_and_rate_limits_say_when_to_retry() {
        assert_eq!(refused(ViewContractErrorCode::Denied), json!({ "ok": false, "code": "denied" }));
        assert_eq!(refused(ViewContractErrorCode::RateLimited), json!({ "ok": false, "code": "rate_limited", "retry_after_ms": RETRY_AFTER_MS }));
    }

    #[test]
    fn a_moves_sidebar_is_read_from_both_ends_of_its_event() {
        let a = "prj_01JD0000000000000000000001";
        let b = "prj_01JD0000000000000000000002";
        assert_eq!(moved_from(&json!({ "from_project": a, "project": b })), Some(format!("project:{a}")));
        assert_eq!(moved_from(&json!({ "from_project": a, "project": null })), Some(format!("project:{a}")));
        assert_eq!(moved_from(&json!({ "from_project": null, "project": a })), Some("home".to_owned()));
        // Stayed where it was: a rename, an icon, a new rank.
        assert_eq!(moved_from(&json!({ "from_project": a, "project": a })), None);
        assert_eq!(moved_from(&json!({ "from_project": null, "project": null })), None);
        // Not both said: never taken for a move.
        assert_eq!(moved_from(&json!({ "project": b })), None);
        assert_eq!(moved_from(&json!({ "from_project": a })), None);
        assert_eq!(moved_from(&json!({ "from_project": "", "project": b })), None);
        assert_eq!(moved_from(&Value::Null), None);
    }

    /// A record of one workspace, open, its owner and a project of theirs.
    async fn workspace(dir: &std::path::Path) -> (Record, MemberId, crate::transcripts::Transcripts) {
        let clock = Arc::new(crate::clock::ManualClock::at(1_800_000_000_000));
        let path = dir.join("record.db");
        let owner = crate::record::init(&path, "A workspace", "Its owner", clock.as_ref()).unwrap();
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let grouping = crate::transcripts::Grouping { every: std::time::Duration::from_millis(5), most: 1_000, backlog: 10_000 };
        let transcripts = crate::transcripts::Transcripts::open(&dir.join("transcripts.db"), grouping, crate::outbox::Outbox::with_bound(64), tx.clone()).unwrap();
        let record = Record::open(&path, transcripts.said().unwrap(), clock, tx, false, pill_proto::DEFAULT_REGISTRY_NUDGE_MS, pill_record::DEFAULT_BOARD_SWEEP_MS).unwrap();
        (record, owner, transcripts)
    }

    fn temp(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("pill-view-contracts-{name}-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    async fn apply(record: &Record, id: &str, member: &MemberId, args: Value, name: &str) -> pill_proto::Applied {
        let command: pill_proto::Command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap();
        record.apply(pill_proto::Envelope::new(id, Actor::Member { member: member.clone() }, command)).await.unwrap_or_else(|why| panic!("{id}: {why:?}"))
    }

    async fn page_row(record: &Record, page: &SidebarPageId) -> SidebarPage {
        let id = page.clone();
        record.read(move |store| store.find::<SidebarPage>(id.as_str())).await.unwrap().unwrap()
    }

    fn created(applied: &pill_proto::Applied) -> String {
        match &applied.output {
            pill_proto::Output::Created { row } => row.id.clone(),
            pill_proto::Output::SidebarPage { id, .. } => id.to_string(),
            other => panic!("{other:?}"),
        }
    }

    /// F3 P1-1: a gated write runs only on a yes the member gave to an
    /// ask the hub raised: never on one a member raised, never on another
    /// member's or a Hive's or an assistant's answer.
    #[tokio::test]
    async fn only_the_members_own_yes_to_a_hub_raised_ask_counts() {
        let dir = temp("ask-answer");
        let (record, owner, transcripts) = workspace(&dir).await;
        let part = json!([{ "id": "confirm", "kind": "approve", "action": "set_state row w1", "does": "state: open \u{2192} done", "where": "View", "undo": "Change it back" }]);
        let raised_by = |applied: &pill_proto::Applied| match &applied.output {
            pill_proto::Output::Raised { ask } => ask.id.to_string(),
            other => panic!("{other:?}"),
        };
        // Raised by a member (not the hub), answered yes by them: no.
        let theirs = raised_by(&apply(&record, "member-ask", &owner, json!({ "title": "Confirm", "to": owner, "parts": part }), "ask.raise").await);
        apply(&record, "member-yes", &owner, json!({ "ask": theirs, "part": "confirm", "value": { "kind": "yes" } }), "ask.answer").await;
        assert!(matches!(ask_answer(&record, &theirs, &owner).await, AskSays::No), "a member-raised ask never approves a View's write");
        // Raised by the hub: open, then the member's own yes.
        let raise: pill_proto::Command = serde_json::from_value(json!({ "name": "ask.raise", "args": { "title": "Confirm", "to": owner, "parts": part } })).unwrap();
        let hubs = raised_by(&record.hub("hub-ask", raise).await.unwrap());
        assert!(matches!(ask_answer(&record, &hubs, &owner).await, AskSays::Waiting));
        let someone: MemberId = "mem_01JD0000000000000000000009".parse().unwrap();
        assert!(matches!(ask_answer(&record, &hubs, &someone).await, AskSays::No), "addressed to another member");
        apply(&record, "hub-yes", &owner, json!({ "ask": hubs, "part": "confirm", "value": { "kind": "yes" } }), "ask.answer").await;
        assert!(matches!(ask_answer(&record, &hubs, &owner).await, AskSays::Yes));
        // An answer stamped by the owner's assistant, or a Hive: never.
        let mut by_assistant = pill_proto::PartAnswer { value: pill_proto::AnswerValue::Yes, note: String::new(), by: Some(owner.clone()), hive: None, at: 1, through: ASSISTANT_THROUGH.into(), ..serde_json::from_value(json!({ "value": { "kind": "yes" }, "at": 1 })).unwrap() };
        assert!(!is_members_own(&by_assistant, &owner));
        by_assistant.through = "app".into();
        assert!(is_members_own(&by_assistant, &owner));
        by_assistant.hive = Some("thr_01JD0000000000000000000001".parse().unwrap());
        assert!(!is_members_own(&by_assistant, &owner), "a Hive's answer");
        drop(transcripts);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// F3 Note 1 (`waves/reviews #43182`): an expired write is marked
    /// expired only once its Inbox Ask is settled. While the record cannot
    /// take the Ask back (a write that fails on the primary), the write
    /// stays pending and its Ask open, tried again at the next sweep, never
    /// an Ask left open whose yes does nothing. Answered, withdrawn or gone
    /// already is settled; a failed write is not.
    #[tokio::test]
    async fn an_expired_writes_ask_the_record_could_not_take_back_is_tried_again() {
        let dir = temp("expire-retry");
        let (record, owner, transcripts) = workspace(&dir).await;
        let contracts = ViewContracts::open(&dir);
        let part = json!([{ "id": "confirm", "kind": "approve", "action": "set_state row w1", "does": "state: open \u{2192} done", "where": "View", "undo": "Change it back" }]);
        let raise: pill_proto::Command = serde_json::from_value(json!({ "name": "ask.raise", "args": { "title": "Confirm", "to": owner, "parts": part } })).unwrap();
        let ask = match record.hub("hub-ask", raise).await.unwrap().output {
            pill_proto::Output::Raised { ask } => ask.id.to_string(),
            other => panic!("{other:?}"),
        };
        let state = |record: &Record, ask: &str| {
            let id = ask.to_owned();
            let record = record.clone();
            async move { record.read(move |store| store.find::<pill_proto::Ask>(&id)).await.unwrap().unwrap().state }
        };
        let intent = store::PendingIntent { id: "vci_expire_retry".into(), scope_key: format!("home:{owner}"), member: owner.to_string(), view: "spg_01JD0000000000000000000001".into(), slot: "items".into(), body: json!({ "op": "set_state" }), ask: ask.clone(), expires_at: 1_000 };
        contracts.store.put_intent(&intent).unwrap();
        let pending = |now| contracts.store.expired_pending_intents(now).unwrap();

        // Every write to an ask fails on the primary, for now.
        let db = rusqlite::Connection::open(dir.join("record.db")).unwrap();
        db.execute_batch(
            "CREATE TRIGGER ask_write_fails_u BEFORE UPDATE ON r_ask BEGIN SELECT RAISE(ABORT, 'the disk is busy'); END;
             CREATE TRIGGER ask_write_fails_i BEFORE INSERT ON r_ask BEGIN SELECT RAISE(ABORT, 'the disk is busy'); END;
             CREATE TRIGGER ask_write_fails_d BEFORE DELETE ON r_ask BEGIN SELECT RAISE(ABORT, 'the disk is busy'); END;",
        )
        .unwrap();
        assert_eq!(contracts.expire_asks(&record, 2_000).await, 0, "nothing taken back");
        assert_eq!(state(&record, &ask).await, pill_proto::AskState::Open, "its Ask is still open");
        assert_eq!(pending(2_000), vec![(intent.id.clone(), ask.clone())], "so the write stays pending, to be tried again");

        // The record writes again: the next sweep takes it back and lets the write go.
        db.execute_batch("DROP TRIGGER ask_write_fails_u; DROP TRIGGER ask_write_fails_i; DROP TRIGGER ask_write_fails_d;").unwrap();
        assert_eq!(contracts.expire_asks(&record, 3_000).await, 1, "taken back");
        assert_eq!(state(&record, &ask).await, pill_proto::AskState::Withdrawn);
        assert!(pending(3_000).is_empty(), "the write is let go");
        assert_eq!(contracts.expire_asks(&record, 4_000).await, 0, "nothing left");

        // What is settled, and what is tried again.
        use pill_proto::Rejected as R;
        let row = pill_proto::RowRef { kind: pill_proto::RowKind::Ask, id: ask.clone() };
        assert!(withdrawal_settled(&Err(R::Conflict { reason: "the ask is answered".into() })), "answered or withdrawn meanwhile");
        assert!(withdrawal_settled(&Err(R::NotFound { row })), "gone");
        assert!(withdrawal_settled(&Err(R::IdReused { id: "view-contract-ask-withdraw:x".into() })), "taken back already, with another note");
        assert!(!withdrawal_settled(&Err(R::Failed { error: "the record's writer has stopped".into() })), "a failed write is tried again");
        drop(transcripts);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// M-D: a View moved `A -> elsewhere -> A` so quickly that the record
    /// already says it is back on `A` when the first move's events are
    /// seen: `A`'s bindings are let go all the same (one generation higher)
    /// and its lease with them, told `reset`. A rename (`from_project`
    /// the same as `project`) keeps both.
    #[tokio::test]
    async fn a_quick_move_away_and_back_unbinds_the_sidebar_it_left_and_a_rename_keeps_it() {
        for to_home in [false, true] {
            let dir = temp("move-back");
            let (record, owner, transcripts) = workspace(&dir).await;
            let contracts = ViewContracts::open(&dir);
            let a = created(&apply(&record, "project-a", &owner, json!({ "name": "Spring launch" }), "project.create").await);
            let b = created(&apply(&record, "project-b", &owner, json!({ "name": "Client books" }), "project.create").await);
            let bundle = format!("sha256:{}", "a".repeat(64));
            let slots = json!([{ "slot": "tasks", "contract": "work.items@1", "mode": "read_write" }]);
            let page: SidebarPageId = created(&apply(&record, "publish", &owner, json!({ "project": a, "slug": "tasks", "title": "Tasks", "bundle_sha256": bundle, "contracts": slots }), "sidebar_page.upsert").await).parse().unwrap();
            let on_a = page_row(&record, &page).await;
            assert_eq!(on_a.status, pill_proto::SidebarPageStatus::Pinned);
            let spec = contract_spec("work.items@1").unwrap();
            let key = BindingKey { scope_key: format!("project:{a}"), member: owner.to_string(), view: page.to_string(), slot: "tasks".into() };
            let bound = contracts.store.put_binding(&key, spec.contract, ProviderKind::KeptInPill, "project_store:default", true, &on_a.bundle_sha256, &spec.digest(), "", 1).unwrap();
            assert_eq!(bound.generation, 1);

            // A rename: nothing moved, the binding and its lease kept.
            let lease = contracts.lease_for_test(&owner, &on_a);
            let renamed = apply(&record, "rename", &owner, json!({ "page": page, "title": "Open tasks" }), "sidebar_page.update_meta").await;
            assert!(renamed.events.iter().any(|e| e.kind == pill_proto::EventKind::SidebarPageUpdated));
            contracts.after_events(&record, None, &renamed.events, 2).await;
            assert!(contracts.leases().contains_key(&lease), "a rename revokes nothing");
            let kept = contracts.store.binding(&key).unwrap().unwrap();
            assert_eq!((kept.kind, kept.generation), (ProviderKind::KeptInPill, 1), "a rename unbinds nothing");

            // Away and back before either move's hook ran.
            let away = if to_home { json!({ "page": page, "home": true }) } else { json!({ "page": page, "project": b }) };
            let first = apply(&record, "away", &owner, away, "sidebar_page.update_meta").await;
            let second = apply(&record, "back", &owner, json!({ "page": page, "project": a }), "sidebar_page.update_meta").await;
            assert_eq!(page_row(&record, &page).await.project.map(|p| p.to_string()), Some(a.clone()), "the record says it is back on A already");
            assert_eq!(contracts.lease_count(), 1);
            contracts.after_events(&record, None, &first.events, 3).await;
            let after = contracts.store.binding(&key).unwrap().unwrap();
            assert_eq!((after.kind, after.generation, after.cas_rev), (ProviderKind::Unbound, 2, 2), "home {to_home}: A's binding is let go though the View sits on A again");
            assert_eq!(contracts.lease_count(), 0, "home {to_home}: its lease let go");
            contracts.after_events(&record, None, &second.events, 4).await;
            let still = contracts.store.binding(&key).unwrap().unwrap();
            assert_eq!((still.kind, still.generation), (ProviderKind::Unbound, 2), "the move back binds nothing again, and spends no generation on an unbound one");
            drop(transcripts);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    fn rows_of(n: usize, each: usize) -> Arc<Vec<ProviderRow>> {
        Arc::new((0..n).map(|i| ProviderRow { id: format!("r{i}"), rev: "1".into(), data: json!({ "title": "x".repeat(each) }) }).collect())
    }

    fn snap(at: i64, provider_ref: &str, rows: Arc<Vec<ProviderRow>>) -> Snapshot {
        Snapshot { at, provider_ref: provider_ref.into(), bytes: rows_bytes(&rows), rows }
    }

    fn key(lease: &str, slot: &str) -> SnapshotKey {
        (lease.into(), slot.into(), 1)
    }

    /// m8: the snapshots hold at most [`SNAPSHOT_BYTES_MOST`] together, the
    /// oldest let go first; one larger than all of it is never kept; and
    /// every removal keeps the count exact.
    #[test]
    fn snapshots_keep_to_their_byte_budget_oldest_first_and_never_one_too_large() {
        // Each value, entry and row counted with its own keeping, not just
        // its text: `{ "ab": "cdef", "n": [1, null] }`.
        let (v, e) = (VALUE_OVERHEAD, ENTRY_OVERHEAD);
        assert_eq!(value_bytes(&json!({ "ab": "cdef", "n": [1, null] })), v + (e + 2 + v + 4) + (e + 1 + v + v + v));
        // Many tiny rows count for what they cost: never just their text.
        let tiny: Vec<ProviderRow> = (0..10_000).map(|i| ProviderRow { id: format!("r{i}"), rev: "1".into(), data: json!({}) }).collect();
        assert!(rows_bytes(&tiny) >= 10_000 * (ROW_OVERHEAD + VALUE_OVERHEAD), "{}", rows_bytes(&tiny));
        let mut cache = SnapshotCache::default();
        // Three snapshots of about a third of the budget each.
        let third = rows_of(1, SNAPSHOT_BYTES_MOST / 3 - 512);
        let each = rows_bytes(&third);
        assert!(each * 3 <= SNAPSHOT_BYTES_MOST && each * 4 > SNAPSHOT_BYTES_MOST);
        for (n, at) in [10, 20, 30].iter().enumerate() {
            assert!(cache.insert(key(&format!("vcl_{n}"), "items"), snap(*at, "fx", third.clone()), 0, 40));
        }
        assert_eq!((cache.entries.len(), cache.total_bytes), (3, each * 3));
        // A fourth: the oldest goes so it fits.
        assert!(cache.insert(key("vcl_3", "items"), snap(40, "fx", third.clone()), 0, 40));
        assert_eq!(cache.entries.len(), 3);
        assert!(!cache.entries.contains_key(&key("vcl_0", "items")), "the oldest let go");
        assert!(cache.total_bytes <= SNAPSHOT_BYTES_MOST);
        assert_eq!(cache.total_bytes, cache.entries.values().map(|s| s.bytes).sum::<usize>());
        // The same key again replaces it, never counted twice.
        assert!(cache.insert(key("vcl_3", "items"), snap(41, "fx", third.clone()), 0, 41));
        assert_eq!(cache.total_bytes, cache.entries.values().map(|s| s.bytes).sum::<usize>());
        // One larger than the whole budget: never kept, the others kept.
        let huge = rows_of(1, SNAPSHOT_BYTES_MOST + 1);
        assert!(!cache.insert(key("vcl_9", "items"), snap(42, "fx", huge.clone()), 0, 42));
        assert_eq!(cache.entries.len(), 3, "nothing let go for one never kept");
        // One too large under a key that holds one already: the older one
        // goes all the same, so the next page never reads older rows.
        assert!(!cache.insert(key("vcl_3", "items"), snap(42, "fx", huge), 0, 42));
        assert!(!cache.entries.contains_key(&key("vcl_3", "items")), "the older snapshot under its key let go");
        assert_eq!(cache.entries.len(), 2);
        assert_eq!(cache.total_bytes, cache.entries.values().map(|s| s.bytes).sum::<usize>());
        // Expired ones go first; removals through every way keep it exact.
        assert!(cache.insert(key("vcl_new", "items"), snap(50 + SNAPSHOT_MS, "other", rows_of(2, 10)), 0, 50 + SNAPSHOT_MS));
        assert_eq!(cache.entries.len(), 1, "every older one past its time");
        // The owner's plugin changed: its snapshots go, under any profile,
        // and a read of any profile of it begun before keeps nothing.
        let started = cache.write_gen("acme|ipf_1");
        assert!(cache.insert(key("vcl_int", "items"), snap(50 + SNAPSHOT_MS, "Acme|ipf_2", rows_of(1, 1)), 0, 50 + SNAPSHOT_MS));
        cache.forget_integration("ACME");
        assert!(!cache.entries.contains_key(&key("vcl_int", "items")), "its snapshot under another profile let go");
        assert_ne!(cache.write_gen("acme|ipf_1"), started, "a profile no snapshot named moved on too");
        assert!(!cache.insert(key("vcl_late", "items"), snap(50 + SNAPSHOT_MS, "acme|ipf_1", rows_of(1, 1)), started, 50 + SNAPSHOT_MS), "a read begun before never kept");
        assert_eq!(cache.write_gen("other"), 0, "another provider untouched");
        cache.forget_leases(&["vcl_new".to_owned()]);
        assert_eq!((cache.entries.len(), cache.total_bytes), (0, 0));
        // The count cap holds as before.
        for n in 0..SNAPSHOTS_MOST + 5 {
            cache.insert(key(&format!("vcl_c{n}"), "items"), snap(100 + n as i64, "fx", rows_of(1, 1)), 0, 100 + n as i64);
        }
        assert_eq!(cache.entries.len(), SNAPSHOTS_MOST);
        assert_eq!(cache.total_bytes, cache.entries.values().map(|s| s.bytes).sum::<usize>());
        cache.forget_rows("fx");
        assert_eq!((cache.entries.len(), cache.total_bytes), (0, 0));
    }

    /// A provider whose list reads its rows when called and answers them
    /// only after a delay: a read in flight across a write gives the rows
    /// as they were before it.
    struct ReadsFirst {
        contract: &'static ContractSpec,
        state: Arc<Mutex<String>>,
        delay: Arc<Mutex<std::time::Duration>>,
    }

    impl ContractProvider for ReadsFirst {
        fn contract(&self) -> &'static ContractSpec {
            self.contract
        }
        fn label(&self) -> String {
            "Reads first".into()
        }
        fn writable(&self) -> bool {
            false
        }
        fn list(&self) -> synthetic::Answer<Vec<ProviderRow>> {
            let rows = vec![ProviderRow { id: "w1".into(), rev: "1".into(), data: json!({ "title": "A", "state": self.state.lock().unwrap().clone() }) }];
            let delay = *self.delay.lock().unwrap();
            Box::pin(async move {
                tokio::time::sleep(delay).await;
                Ok(rows)
            })
        }
        fn write(&self, _: &'static ContractOp, _: String, _: String, _: Map<String, Value>) -> synthetic::Answer<ProviderRow> {
            Box::pin(async { Err(ViewContractErrorCode::Unsupported) })
        }
    }

    /// m8: a read of a provider begun before a write through it never
    /// keeps what it read: the write's generation moved on while it was in
    /// flight, so the next page reads afresh, never the pre-write rows.
    #[tokio::test]
    async fn a_read_in_flight_across_a_write_never_keeps_its_pre_write_rows() {
        let dir = temp("write-gen");
        let (record, owner, transcripts) = workspace(&dir).await;
        let contracts = ViewContracts::open(&dir);
        let spec = contract_spec("work.items@1").unwrap();
        let state = Arc::new(Mutex::new("todo".to_owned()));
        let delay = Arc::new(Mutex::new(std::time::Duration::ZERO));
        contracts.register_synthetic("fx", Arc::new(ReadsFirst { contract: spec, state: state.clone(), delay: delay.clone() }));
        let set = |to: &str| *state.lock().unwrap() = to.to_owned();
        let a = created(&apply(&record, "project-a", &owner, json!({ "name": "Spring launch" }), "project.create").await);
        let bundle = format!("sha256:{}", "a".repeat(64));
        let slots = json!([{ "slot": "items", "contract": "work.items@1", "mode": "read_write" }]);
        let page_id: SidebarPageId = created(&apply(&record, "publish", &owner, json!({ "project": a, "slug": "items", "title": "Items", "bundle_sha256": bundle, "contracts": slots }), "sidebar_page.upsert").await).parse().unwrap();
        let page = page_row(&record, &page_id).await;
        let binding_key = BindingKey { scope_key: sidebar_scope(&page), member: owner.to_string(), view: page.id.to_string(), slot: "items".into() };
        let binding = contracts.store.put_binding(&binding_key, spec.contract, ProviderKind::SyntheticTest, "fx", true, &page.bundle_sha256, &spec.digest(), "", 1).unwrap();
        let held = Held { page, slot: LeaseSlot { contract: spec, binding: Some(binding.clone()), generation: binding.generation }, binding, slot_mode: ViewContractMode::ReadWrite, slot_name: "items".into(), in_flight: Arc::default() };
        let reach = Reach { catalog: Known::Joined(Arc::new(Catalog::default())), executor: Arc::new(adapter::LiveExecutor { files: None, mcp: None }), now: 1_800_000_000_000, tokens: None };
        // A snapshot is kept for a lease held alone: none for one not held.
        assert_eq!(contracts.provider_rows(&record, &reach, &held, Some("vcl_1"), false).await.unwrap()[0].data["state"], "todo");
        assert!(contracts.snapshots().entries.is_empty(), "no lease held: nothing kept");
        contracts.leases().insert("vcl_1".into(), Lease { member: owner.clone(), page: page_id.clone(), project: held.page.project.clone(), version: 1, bundle: String::new(), slots: HashMap::new(), in_flight: Arc::default(), opened: 1 });

        // In flight while a write goes through the provider.
        *delay.lock().unwrap() = std::time::Duration::from_millis(300);
        let (read, ()) = tokio::join!(contracts.provider_rows(&record, &reach, &held, Some("vcl_1"), false), async {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            set("done");
            contracts.forget_rows("fx");
        });
        assert_eq!(read.unwrap()[0].data["state"], "todo", "the read began before the write");
        assert!(contracts.snapshots().entries.is_empty(), "never kept: the write moved its generation on");
        // The next page reads afresh: the row as written.
        *delay.lock().unwrap() = std::time::Duration::ZERO;
        let next = contracts.provider_rows(&record, &reach, &held, Some("vcl_1"), true).await.unwrap();
        assert_eq!(next[0].data["state"], "done");
        // A read with no write across it is kept, and reused.
        assert_eq!(contracts.snapshots().entries.len(), 1);
        set("todo");
        let reused = contracts.provider_rows(&record, &reach, &held, Some("vcl_1"), true).await.unwrap();
        assert_eq!(reused[0].data["state"], "done", "a fresh snapshot pages from what it read");
        // A lease let go: its snapshot with it.
        assert_eq!(contracts.member_gone(None, &owner), 1);
        assert!(contracts.snapshots().entries.is_empty(), "revoked: its snapshots go");
        assert_eq!(contracts.snapshots().total_bytes, 0);
        drop(transcripts);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// M-C: a View archived keeps its own kept rows (they serve again once
    /// it is unarchived); deleted, they go, and every other View's and the
    /// project's shared rows stay. Both let its leases go.
    #[tokio::test]
    async fn a_deleted_views_own_rows_go_and_an_archived_ones_stay() {
        let dir = temp("delete");
        let (record, owner, transcripts) = workspace(&dir).await;
        let contracts = ViewContracts::open(&dir);
        let a = created(&apply(&record, "project-a", &owner, json!({ "name": "Spring launch" }), "project.create").await);
        let slots = json!([{ "slot": "prefs", "contract": "storage.kv@1", "mode": "read_write" }]);
        let mut pages = Vec::new();
        for (n, slug) in ["one", "two"].iter().enumerate() {
            let bundle = format!("sha256:{}", n.to_string().repeat(64));
            let id: SidebarPageId = created(&apply(&record, slug, &owner, json!({ "project": a, "slug": slug, "title": slug, "bundle_sha256": bundle, "contracts": slots }), "sidebar_page.upsert").await).parse().unwrap();
            pages.push(id);
        }
        let data: Map<String, Value> = json!({ "key": "theme", "value": "dark" }).as_object().unwrap().clone();
        let shelves = |page: &SidebarPageId| {
            let own = page.as_str().to_ascii_lowercase();
            [
                Shelf { scope_key: format!("project:{a}"), contract: "storage.kv@1".into(), namespace: own.clone() },
                Shelf { scope_key: format!("member:{owner}@project:{a}"), contract: "storage.kv@1".into(), namespace: own },
            ]
        };
        let shared = Shelf { scope_key: format!("project:{a}"), contract: "work.items@1".into(), namespace: VIEW_CONTRACT_NAMESPACE_DEFAULT.into() };
        for shelf in pages.iter().flat_map(&shelves).chain([shared.clone()]) {
            assert!(matches!(contracts.store.put_row(&shelf, "r1", 0, &data, "thr_1", 1).unwrap(), Put::Done(_)));
        }
        let one = page_row(&record, &pages[0]).await;
        contracts.lease_for_test(&owner, &one);
        let archived = apply(&record, "archive", &owner, json!({ "page": pages[0] }), "sidebar_page.archive").await;
        contracts.after_events(&record, None, &archived.events, 2).await;
        assert_eq!(contracts.lease_count(), 0, "archived: its lease let go");
        let unarchived = apply(&record, "unarchive", &owner, json!({ "page": pages[0] }), "sidebar_page.unarchive").await;
        contracts.after_events(&record, None, &unarchived.events, 3).await;
        for shelf in shelves(&pages[0]) {
            assert_eq!(contracts.store.rows(&shelf, None, 10).unwrap().0.len(), 1, "archived and back: {shelf:?} kept");
        }
        let one = page_row(&record, &pages[0]).await;
        contracts.lease_for_test(&owner, &one);
        let deleted = apply(&record, "delete", &owner, json!({ "page": pages[0] }), "sidebar_page.delete").await;
        contracts.after_events(&record, None, &deleted.events, 4).await;
        assert_eq!(contracts.lease_count(), 0, "deleted: its lease let go");
        for shelf in shelves(&pages[0]) {
            assert!(contracts.store.rows(&shelf, None, 10).unwrap().0.is_empty(), "deleted: {shelf:?} purged");
        }
        for shelf in shelves(&pages[1]).into_iter().chain([shared]) {
            assert_eq!(contracts.store.rows(&shelf, None, 10).unwrap().0.len(), 1, "{shelf:?} kept");
        }
        drop(transcripts);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
