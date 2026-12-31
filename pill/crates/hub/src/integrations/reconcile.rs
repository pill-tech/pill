//! Connected built-in integrations kept at the versions this hub pins
//! (`itm_01MA9M1BW7XP1QHZ25VQW80648`): a hub updated with a manifest that
//! pins a newer release has every machine that keeps a connected one
//! install it, with no Disconnect and Connect again.
//!
//! - **What.** Strictly the hub's own built-in catalog
//!   ([`super::catalog()`]), never the owner's plugins: a connection kept and
//!   enabled (never one paused, never an integration not connected), of a
//!   built-in (`built_in`, never `custom`) that Pill installs at a pinned
//!   version into its own folder ([`MANAGED`]: a release, npm, uv or cargo).
//!   Never a program already on the machine (`system_binary`), a hosted
//!   server (`remote_mcp`), Homebrew's (`brew_fallback`: installed for the
//!   whole machine, not Pill's to move), nor a manifest that names no
//!   install. Its plan ([`super::plan_install_in`]) names its program and
//!   version, and installs into its own folder.
//! - **Where.** The machine its connection names and each of its profiles'
//!   ([`super::pair_node`]), once each: paired, not revoked, and never one a
//!   sandbox provider started. One away stays wanted (what failed on it is
//!   kept for when it is back), but an install starts only on one connected
//!   now that runs integrations, with profiles, for the hub, and never on a
//!   cloud sandbox's link.
//! - **Once.** One install for each machine, plugin folder and version
//!   ([`ReconcileKey`]: built-ins sharing one folder install it once), on
//!   each of the machine's connections: the same connection asks nothing
//!   again; a machine connecting again, or a hub with a newer pin, asks once.
//!   A machine finds a version in place already and only links it, so asking
//!   again is cheap there too (`pill-node`'s `Runner::install`).
//! - **When.** At once as the hub starts; when a machine connects
//!   ([`IntegrationReconciler::node_up`]); when the record changes (a new
//!   connection or profile); and when a failed install's wait is over.
//! - **Failing.** Never in anyone's way: a failure is said in the hub's log
//!   (never a secret: a machine's reason is redacted there) and tried again
//!   after [`RETRY_BASE`], doubling to [`RETRY_MAX`]. One that never reached
//!   its machine (away, no answer) is tried at once when the machine
//!   connects again. One the machine answered (it failed there, or refused)
//!   keeps its wait across connections and is let be after
//!   [`MAX_ANSWERED_FAILURES`], until it is wanted afresh (its pin moved, its
//!   connection paused and resumed) or the hub starts again. A connection
//!   row changed (its `rev` moved: [`Want::connection_rev`], any edit, a
//!   route's too, or paused and resumed between two passes) gives it at
//!   most one try at once per [`RETRY_MAX`]: one waiting is tried now, its
//!   failures still counted; one let be is given one try, and let be again
//!   if its machine answers it failed. Never what was installed. What runs
//!   it now keeps running.
//!
//! Strictly the leader's: it runs in [`crate::follow`], whose installs
//! under way end with it ([`crate::connections::Detached`]) when a move
//! demotes the hub.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use pill_plugin::installer::InstallStrategy;
use pill_plugin::integration::IntegrationTier;
use pill_proto::integrations_exec::{InstallOrder, InstallStep, IntegrationOp, IntegrationResult};
use pill_proto::{HubState, IntegrationConnectionRow, IntegrationProfileRow, Node, NodeId, Revision, Workspace, WORKSPACE_KEY};
use tokio::sync::{Notify, Semaphore};
use tokio::time::Instant;

use super::{Catalog, Entry, ANSWER_GRACE, INSTALL_WAIT};
use crate::connections::Detached;
use crate::way_in::WayIn;

/// Installs under way at once.
pub const AT_ONCE: usize = 4;
/// How long a failed install waits before it is tried again, the first
/// time: doubled each time after, to [`RETRY_MAX`].
pub const RETRY_BASE: Duration = Duration::from_secs(60);
/// The longest a failed install waits before it is tried again.
pub const RETRY_MAX: Duration = Duration::from_secs(60 * 60);
/// The ways in Pill installs a pinned version into its own folder: the
/// only ones kept at the version pinned.
pub const MANAGED: [InstallStrategy; 4] = [InstallStrategy::GithubRelease, InstallStrategy::Npm, InstallStrategy::Uv, InstallStrategy::Cargo];

/// One install: a machine, its plugin's folder and the version's.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ReconcileKey {
    pub node: NodeId,
    pub plugin_id: String,
    pub version: String,
}

/// An install wanted: a key on a machine paired and not revoked, and the
/// machine's present connection when it is connected now (none: away, or
/// not one an install may run on).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Want {
    pub key: ReconcileKey,
    pub conn: Option<u64>,
    pub order: InstallOrder,
    /// The newest `rev` of the enabled connections that want it (built-ins
    /// sharing one folder, each): one edited or toggled moves it, and what
    /// failed under an older one is forgotten.
    pub connection_rev: Revision,
    /// The built-ins that want it (built-ins sharing one folder, each).
    pub integrations: BTreeSet<String>,
}

/// What the record says, as one read.
#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    /// The hub is running: neither paused nor off.
    pub running: bool,
    pub connections: Vec<IntegrationConnectionRow>,
    pub profiles: Vec<IntegrationProfileRow>,
    /// The machines paired, not revoked, and never one a sandbox provider
    /// started.
    pub paired: HashSet<NodeId>,
    /// The system each paired machine names (`macOS 27`, `Ubuntu 24.04`):
    /// an integration is never installed on one its manifest does not run
    /// on ([`super::os_refusal`]). A machine missing here, or of a system
    /// not known for sure, is never refused on a guess.
    pub systems: HashMap<NodeId, String>,
}

impl Snapshot {
    /// The record as one read.
    pub fn read(store: &pill_record::SqliteStore) -> Result<Snapshot, pill_record::StoreError> {
        let running = store.find::<Workspace>(WORKSPACE_KEY)?.is_none_or(|w| w.hub_state == HubState::Running);
        let machines: Vec<Node> = store.all::<Node>()?.into_iter().filter(|node| !node.revoked && node.sandbox.is_none()).collect();
        let paired = machines.iter().map(|node| node.id.clone()).collect();
        let systems = machines.into_iter().map(|node| (node.id, node.os)).collect();
        Ok(Snapshot { running, connections: store.all::<IntegrationConnectionRow>()?, profiles: store.all::<IntegrationProfileRow>()?, paired, systems })
    }
}

/// A future the reconciler waits on.
pub type Waits<T> = Pin<Box<dyn Future<Output = T> + Send + 'static>>;

/// What the reconciler reads and asks: the record, and machines.
pub trait World: Send + Sync + 'static {
    /// The record's revision now.
    fn revision(&self) -> Revision;
    /// The record, as one read.
    fn snapshot(&self) -> Waits<Result<Snapshot, String>>;
    /// The machine's present connection, when it is one an integration may
    /// be installed on: connected now, running integrations (with profiles)
    /// for the hub, and never a cloud sandbox's link.
    fn conn(&self, node: &NodeId) -> Option<u64>;
    /// `order` installed on `node`, waited for.
    fn install(&self, node: &NodeId, order: InstallOrder) -> Waits<Result<IntegrationResult, String>>;
}

/// The hub's own record and machines.
pub struct Hub(pub Arc<WayIn>);

impl World for Hub {
    fn revision(&self) -> Revision {
        self.0.record.revision()
    }

    fn snapshot(&self) -> Waits<Result<Snapshot, String>> {
        let record = self.0.record.clone();
        Box::pin(async move { record.read(Snapshot::read).await.map_err(|why| why.to_string()) })
    }

    fn conn(&self, node: &NodeId) -> Option<u64> {
        let files = self.0.files()?;
        // A machine whose pill.dev is from before integration profiles is
        // never sent an install: `Files::integration` refuses one to it.
        if self.0.outbox.is_sandbox_link(node) || !files.runs_integrations(node) || !files.runs_integration_profiles_v2(node) {
            return None;
        }
        self.0.outbox.connection(node)
    }

    fn install(&self, node: &NodeId, order: InstallOrder) -> Waits<Result<IntegrationResult, String>> {
        let (way, node) = (self.0.clone(), node.clone());
        Box::pin(async move {
            let files = way.files().cloned().ok_or("the hub is still starting")?;
            files.integration(&node, IntegrationOp::Install { install: order }, INSTALL_WAIT + ANSWER_GRACE).await
        })
    }
}

/// Whether `entry` is a built-in kept at its pinned version: built in and
/// not the owner's, installed by Pill ([`MANAGED`]) into its own folder at a
/// version it names. Its order, when it is.
pub fn managed_order(entry: &Entry, catalog: &Catalog) -> Option<InstallOrder> {
    let manifest = &entry.manifest;
    if !manifest.built_in || manifest.tier == IntegrationTier::Custom {
        return None;
    }
    let spec = manifest.install.as_ref()?;
    if !MANAGED.contains(&spec.strategy) {
        return None;
    }
    let order = super::plan_install_in(entry, catalog).ok()?;
    let own_folder = matches!(&order.step, InstallStep::Download { .. } | InstallStep::Command { bin_dir: Some(_), .. });
    (own_folder && order.program.is_some() && order.version.is_some()).then_some(order)
}

/// The installs wanted ([`managed_order`] for each connected, enabled
/// built-in of `catalog`, on each of its paired machines), once each by
/// [`ReconcileKey`], each with the connection `conn` finds its machine on
/// now. A machine away is still wanted (what failed on it is kept for when
/// it is back); only one connected is started. Never a machine whose system
/// the integration does not run on ([`super::os_refusal`]): a Mac-only one
/// is never installed on a Linux machine.
pub fn plan(catalog: &Catalog, snapshot: &Snapshot, conn: impl Fn(&NodeId) -> Option<u64>) -> Vec<Want> {
    let mut wants: BTreeMap<ReconcileKey, Want> = BTreeMap::new();
    for connection in snapshot.connections.iter().filter(|c| c.enabled && c.tier != pill_proto::IntegrationTier::Custom) {
        let Some(entry) = catalog.get(&connection.integration_id) else { continue };
        let Some(order) = managed_order(entry, catalog) else { continue };
        let mut nodes: BTreeSet<NodeId> = connection.default_node_id.iter().cloned().collect();
        nodes.extend(snapshot.profiles.iter().filter(|p| p.integration_id == connection.integration_id).filter_map(|p| super::pair_node(Some(connection), Some(p))));
        let runs_on = |node: &NodeId| snapshot.systems.get(node).is_none_or(|os| super::os_refusal(entry, os).is_none());
        for node in nodes.into_iter().filter(|node| snapshot.paired.contains(node) && runs_on(node)) {
            let conn = conn(&node);
            let key = ReconcileKey { node, plugin_id: order.plugin_id.clone(), version: order.version.clone().unwrap_or_default() };
            wants
                .entry(key.clone())
                .and_modify(|want| {
                    want.connection_rev = want.connection_rev.max(connection.rev);
                    want.integrations.insert(connection.integration_id.clone());
                })
                .or_insert_with(|| Want { key, conn, order: order.clone(), connection_rev: connection.rev, integrations: BTreeSet::from([connection.integration_id.clone()]) });
        }
    }
    wants.into_values().collect()
}

/// How long a key failed `failures` times waits: [`RETRY_BASE`], doubled
/// for each failure after the first, to [`RETRY_MAX`].
pub fn backoff(failures: u32) -> Duration {
    let doubled = RETRY_BASE.saturating_mul(1u32.checked_shl(failures.saturating_sub(1)).unwrap_or(u32::MAX));
    doubled.min(RETRY_MAX)
}

/// How many failures its machine answered (an install that failed or was
/// refused there) a key is tried for before it is let be: the first try and
/// four more over about a quarter of an hour. Tried again only once it is
/// no longer wanted and wanted again (its pin moved, its connection paused
/// and resumed) or the hub starts again. Its connection row changed (its
/// `rev` moved: [`Want::connection_rev`]) gives it one try, at most once per
/// [`RETRY_MAX`], let be again if that one fails too.
pub const MAX_ANSWERED_FAILURES: u32 = 5;

/// A key's failures, and when it is tried again.
///
/// - **Answered** (the machine said it failed, or refused): counted across
///   the machine's connections, its wait kept when it connects again, and
///   let be at [`MAX_ANSWERED_FAILURES`]: trying again says the same.
/// - **Not delivered** (away, the line dropped, no answer in time): counted
///   on one connection; the machine connecting again tries it at once.
#[derive(Clone, Copy, Debug)]
struct Retry {
    answered: u32,
    undelivered: u32,
    /// Whether the last failure was answered.
    last_answered: bool,
    next_at: Instant,
    conn: u64,
    /// The [`Want::connection_rev`] it was last tried or seen under: another
    /// gives it a try at once ([`IntegrationReconciler::reconcile`]).
    connection_rev: Revision,
    /// When its connection row changing may next give it a try at once:
    /// once per [`RETRY_MAX`], so a row written again and again (its routes)
    /// never keeps a failing install going.
    next_rev_reset_at: Option<Instant>,
}

impl Retry {
    fn parked(&self) -> bool {
        self.answered >= MAX_ANSWERED_FAILURES
    }

    /// Whether it may be tried now on `conn`.
    fn due(&self, conn: u64, now: Instant) -> bool {
        !self.parked() && (self.next_at <= now || (!self.last_answered && self.conn != conn))
    }
}

/// How an install ended.
enum Ended {
    /// Installed, at the version its machine said (when it said one).
    Installed(Option<String>),
    /// The machine answered: it failed there, or refused.
    Answered(String),
    /// It never reached the machine, or no answer came.
    Undelivered(String),
}

#[derive(Default)]
struct State {
    /// What each key's machine last installed, and on which connection.
    reconciled: HashMap<ReconcileKey, Reconciled>,
    in_flight: HashSet<ReconcileKey>,
    retry: HashMap<ReconcileKey, Retry>,
    /// What the last pass wanted: none while the hub is paused or off. An
    /// install waiting for room that is no longer wanted never runs.
    wanted: HashSet<ReconcileKey>,
    /// The record's revision last planned from.
    planned: Option<Revision>,
    /// What the last pass wanted, as [`IntegrationReconciler::status`]
    /// says it: the built-ins that want each key, and whether its machine
    /// was connected for an install then.
    shown: BTreeMap<ReconcileKey, (BTreeSet<String>, bool)>,
}

/// An install a machine said it made: kept while its key is wanted, and
/// across the hub paused and resumed, its version with it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Reconciled {
    /// The connection it was made on.
    conn: u64,
    /// The version the machine said, else the one pinned.
    version: String,
}

/// Where a key stands ([`IntegrationReconciler::status`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PinState {
    /// Its machine installed the pinned version (on this connection or one
    /// before it).
    Current,
    /// An install is under way, or waiting for room.
    Installing,
    /// An install failed, and is tried again after its wait.
    Retrying,
    /// Its machine answered it failed [`MAX_ANSWERED_FAILURES`] times: let
    /// be until its pin moves, its connection changes, or the hub starts
    /// again. Settings' own install is the way on.
    Held,
    /// Its machine is away, or not one an install runs on now.
    Away,
    /// Wanted, not yet started.
    Pending,
}

/// One machine's pinned install of a connected built-in: what this hub
/// pins, what the machine said it installed, and where it stands. Never a
/// machine's reason (it is said in the hub's log alone).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct PinStatus {
    pub node: NodeId,
    /// The built-ins that want it, sorted.
    pub integration_ids: Vec<String>,
    pub plugin_id: String,
    pub pinned_version: String,
    /// What the machine said it last installed at this pin.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub installed_version: Option<String>,
    pub state: PinState,
    /// Failures counted since it was last installed (answered and not).
    pub failures: u32,
    /// Seconds until it is tried again, while it is [`PinState::Retrying`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retry_in_secs: Option<u64>,
}

/// A key under way, let go however its task ends.
struct Going {
    state: Arc<Mutex<State>>,
    key: ReconcileKey,
}

impl Drop for Going {
    fn drop(&mut self) {
        lock(&self.state).in_flight.remove(&self.key);
    }
}

fn lock(state: &Mutex<State>) -> std::sync::MutexGuard<'_, State> {
    state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The hub's reconciler of connected built-ins' versions.
pub struct IntegrationReconciler {
    world: Arc<dyn World>,
    /// The built-in catalog, asked for only once a connection is kept
    /// ([`IntegrationReconciler::reconcile`]).
    catalog: Box<dyn Fn() -> &'static Catalog + Send + Sync>,
    state: Arc<Mutex<State>>,
    room: Arc<Semaphore>,
    woken: Arc<Notify>,
    pending: AtomicBool,
    /// The installs under way, ended when this is dropped.
    under_way: Detached,
}

impl IntegrationReconciler {
    /// The hub's: its record, its machines and its built-in catalog.
    pub fn new(way: Arc<WayIn>) -> IntegrationReconciler {
        IntegrationReconciler::with_lazy(Arc::new(Hub(way)), super::catalog)
    }

    /// One over `world` and `catalog` (tests).
    pub fn with(world: Arc<dyn World>, catalog: &'static Catalog) -> IntegrationReconciler {
        IntegrationReconciler::with_lazy(world, move || catalog)
    }

    fn with_lazy(world: Arc<dyn World>, catalog: impl Fn() -> &'static Catalog + Send + Sync + 'static) -> IntegrationReconciler {
        IntegrationReconciler {
            world,
            catalog: Box::new(catalog),
            state: Arc::default(),
            room: Arc::new(Semaphore::new(AT_ONCE)),
            woken: Arc::default(),
            // A hub started plans at once.
            pending: AtomicBool::new(true),
            under_way: Detached::default(),
        }
    }

    /// A machine connected (welcomed again): its installs are planned now.
    pub fn node_up(&self, _node: &NodeId) {
        self.pending.store(true, Ordering::SeqCst);
        self.woken.notify_one();
    }

    /// Resolves when a pass is due: a machine connected, an install ended,
    /// or a failed install's wait is over. A key let be wakes nothing.
    pub async fn woken(&self) {
        let next = {
            let state = lock(&self.state);
            let now = Instant::now();
            // Only a wait still to come: one over already that no pass
            // started (the hub paused) would wake at once, again and again;
            // the slow tick or the record moving tries it instead.
            state.retry.iter().filter(|(key, retry)| !state.in_flight.contains(*key) && !retry.parked() && retry.next_at > now).map(|(_, retry)| retry.next_at).min()
        };
        match next {
            Some(at) => {
                tokio::select! {
                    _ = tokio::time::sleep_until(at) => {}
                    _ = self.woken.notified() => {}
                }
            }
            None => self.woken.notified().await,
        }
        self.pending.store(true, Ordering::SeqCst);
    }

    /// Start the installs due now. Never waits on one: each runs on its
    /// own, [`AT_ONCE`] at a time. Only when woken, the record changed, or
    /// on the slow tick (`full`).
    pub async fn pass(&self, full: bool) {
        let revision = self.world.revision();
        let changed = lock(&self.state).planned != Some(revision);
        if !self.pending.swap(false, Ordering::SeqCst) && !full && !changed {
            return;
        }
        let snapshot = match self.world.snapshot().await {
            Ok(snapshot) => snapshot,
            Err(why) => {
                eprintln!("pill-hub: the record was not read for its integrations' versions: {why}");
                self.pending.store(true, Ordering::SeqCst);
                return;
            }
        };
        lock(&self.state).planned = Some(revision);
        self.reconcile(&snapshot);
    }

    /// Starts what `snapshot` wants on a machine connected now and is not
    /// installed on that connection, under way, waiting after a failure, or
    /// let be.
    pub fn reconcile(&self, snapshot: &Snapshot) {
        // Paused or off, nothing starts, and nothing waiting for room runs.
        if !snapshot.running {
            let mut state = lock(&self.state);
            state.wanted.clear();
            state.shown.clear();
            return;
        }
        // With nothing connected there is nothing to want, and the built-ins'
        // manifests are not read to find that out.
        let wants = if snapshot.connections.is_empty() { Vec::new() } else { plan((self.catalog)(), snapshot, |node| self.world.conn(node)) };
        let now = Instant::now();
        let start: Vec<(Want, u64)> = {
            let mut state = lock(&self.state);
            state.wanted = wants.iter().map(|want| want.key.clone()).collect();
            state.shown = wants.iter().map(|want| (want.key.clone(), (want.integrations.clone(), want.conn.is_some()))).collect();
            let State { reconciled, retry, wanted, in_flight, .. } = &mut *state;
            // No longer wanted: forgotten, so wanted again (a pin moved, a
            // connection paused and resumed) it is tried afresh.
            reconciled.retain(|key, _| wanted.contains(key));
            retry.retain(|key, _| wanted.contains(key));
            let mut start = Vec::new();
            for want in wants {
                // Its connection row changed since it was tried (even away):
                // tried at once, at most once per `RETRY_MAX`; one let be
                // gets one try. Its failures still count, and what was
                // installed stays installed. One under way sees it as it ends.
                if !in_flight.contains(&want.key) {
                    if let Some(retry) = retry.get_mut(&want.key).filter(|retry| retry.connection_rev != want.connection_rev) {
                        retry.connection_rev = want.connection_rev;
                        if retry.next_rev_reset_at.is_none_or(|at| at <= now) {
                            retry.next_at = now;
                            retry.next_rev_reset_at = Some(now + RETRY_MAX);
                            if retry.parked() {
                                retry.answered = MAX_ANSWERED_FAILURES - 1;
                            }
                        }
                    }
                }
                let Some(conn) = want.conn else { continue };
                if reconciled.get(&want.key).is_some_and(|made| made.conn == conn) || in_flight.contains(&want.key) {
                    continue;
                }
                if retry.get(&want.key).is_some_and(|retry| !retry.due(conn, now)) {
                    continue;
                }
                in_flight.insert(want.key.clone());
                start.push((want, conn));
            }
            start
        };
        for (want, conn) in start {
            self.start(want, conn);
        }
    }

    fn start(&self, want: Want, conn: u64) {
        let going = Going { state: self.state.clone(), key: want.key.clone() };
        let (world, state, room, woken) = (self.world.clone(), self.state.clone(), self.room.clone(), self.woken.clone());
        self.under_way.spawn(async move {
            let Ok(_room) = room.acquire_owned().await else { return };
            let Want { key, order, connection_rev, .. } = want;
            // No longer wanted while it waited for room (paused, unpinned,
            // disconnected), or connected again (planned again on the new
            // connection): not run.
            if !lock(&state).wanted.contains(&key) || world.conn(&key.node) != Some(conn) {
                drop(going);
                woken.notify_one();
                return;
            }
            let integration = order.integration_id.clone();
            let ended = match world.install(&key.node, order).await {
                Ok(IntegrationResult::Installed { installed: true, version, .. }) => Ended::Installed(version),
                Ok(IntegrationResult::Installed { reason, .. }) => Ended::Answered(reason.unwrap_or_else(|| "it was not installed".into())),
                Ok(IntegrationResult::Refused { reason }) => Ended::Answered(reason),
                Ok(other) => Ended::Answered(format!("the machine answered something else: {}", super::kind(&other))),
                Err(why) => Ended::Undelivered(why),
            };
            let (what, at) = (format!("integration {integration} ({})", key.plugin_id), format!("pinned version {} on node {}", key.version, key.node));
            let said = {
                let mut held = lock(&state);
                let before = held.retry.get(&key).copied();
                // A row changed while it ran is seen as it ends: its `rev`
                // kept is the one it ran under.
                let next_rev_reset_at = before.and_then(|retry| retry.next_rev_reset_at);
                match ended {
                    Ended::Installed(version) => {
                        held.retry.remove(&key);
                        let made = Reconciled { conn, version: version.unwrap_or_else(|| key.version.clone()) };
                        // Said once while it is wanted, not on every
                        // connection again.
                        held.reconciled.insert(key.clone(), made).is_none().then(|| format!("pill-hub: {what} is at its {at}"))
                    }
                    Ended::Answered(why) => {
                        let answered = before.map_or(0, |retry| retry.answered) + 1;
                        held.retry.insert(key.clone(), Retry { answered, undelivered: 0, last_answered: true, next_at: Instant::now() + backoff(answered), conn, connection_rev, next_rev_reset_at });
                        Some(if answered >= MAX_ANSWERED_FAILURES {
                            format!("pill-hub: {what} was not brought to its {at} after {answered} tries, and is let be until its pin moves, its connection is paused and resumed, or the hub starts again (its connection changed gives it one try, at most once an hour): {why}")
                        } else {
                            format!("pill-hub: {what} was not brought to its {at}, tried again later: {why}")
                        })
                    }
                    Ended::Undelivered(why) => {
                        let undelivered = before.filter(|retry| retry.conn == conn).map_or(0, |retry| retry.undelivered) + 1;
                        let answered = before.map_or(0, |retry| retry.answered);
                        held.retry.insert(key.clone(), Retry { answered, undelivered, last_answered: false, next_at: Instant::now() + backoff(undelivered), conn, connection_rev, next_rev_reset_at });
                        Some(format!("pill-hub: {what} could not be brought to its {at}, tried again later or when it connects again: {why}"))
                    }
                }
            };
            if let Some(said) = said {
                eprintln!("{said}");
            }
            drop(going);
            // A pass now sees it ended (and when to try it again).
            woken.notify_one();
        });
    }

    /// Where each install the last pass wanted stands, by machine and
    /// folder: `integration.catalog`'s `pinned_installs`. None while the
    /// hub is paused or off, or before its first pass.
    ///
    /// An install under way is said first, then one made: a key installed
    /// before stays [`PinState::Current`] while a check of it on a new
    /// connection fails and is tried again (what was installed is still
    /// there), its `failures` alone saying so.
    pub fn status(&self) -> Vec<PinStatus> {
        let state = lock(&self.state);
        let now = Instant::now();
        state
            .shown
            .iter()
            .map(|(key, (integrations, connected))| {
                let retry = state.retry.get(key);
                let (pin_state, retry_in_secs) = if state.in_flight.contains(key) {
                    (PinState::Installing, None)
                } else if state.reconciled.contains_key(key) {
                    (PinState::Current, None)
                } else if let Some(retry) = retry {
                    if retry.parked() {
                        (PinState::Held, None)
                    } else if !connected {
                        (PinState::Away, None)
                    } else {
                        (PinState::Retrying, Some(retry.next_at.saturating_duration_since(now).as_secs()))
                    }
                } else if !connected {
                    (PinState::Away, None)
                } else {
                    (PinState::Pending, None)
                };
                PinStatus {
                    node: key.node.clone(),
                    integration_ids: integrations.iter().cloned().collect(),
                    plugin_id: key.plugin_id.clone(),
                    pinned_version: key.version.clone(),
                    installed_version: state.reconciled.get(key).map(|made| made.version.clone()),
                    state: pin_state,
                    failures: retry.map_or(0, |retry| retry.answered + retry.undelivered),
                    retry_in_secs,
                }
            })
            .collect()
    }

    /// Installs under way now.
    pub fn under_way(&self) -> usize {
        self.under_way.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::atomic::AtomicU64;

    /// Machines as a test sets them, and what each install asked.
    #[derive(Default)]
    struct Stand {
        revision: AtomicU64,
        snapshot: Mutex<Snapshot>,
        conns: Mutex<HashMap<NodeId, u64>>,
        /// What each install answers, by integration: none, installed.
        answers: Mutex<HashMap<String, Result<IntegrationResult, String>>>,
        asked: Mutex<Vec<(NodeId, InstallOrder)>>,
        /// Holds every install until let go.
        gate: Mutex<Option<Arc<Semaphore>>>,
    }

    impl World for Stand {
        fn revision(&self) -> Revision {
            Revision(self.revision.load(Ordering::SeqCst))
        }

        fn snapshot(&self) -> Waits<Result<Snapshot, String>> {
            let snapshot = self.snapshot.lock().unwrap().clone();
            Box::pin(async move { Ok(snapshot) })
        }

        fn conn(&self, node: &NodeId) -> Option<u64> {
            self.conns.lock().unwrap().get(node).copied()
        }

        fn install(&self, node: &NodeId, order: InstallOrder) -> Waits<Result<IntegrationResult, String>> {
            self.asked.lock().unwrap().push((node.clone(), order.clone()));
            let answer = self.answers.lock().unwrap().get(&order.integration_id).cloned().unwrap_or(Ok(IntegrationResult::Installed { installed: true, version: order.version.clone(), reason: None }));
            let gate = self.gate.lock().unwrap().clone();
            Box::pin(async move {
                if let Some(gate) = gate {
                    let _ = gate.acquire().await;
                }
                answer
            })
        }
    }

    impl Stand {
        fn asked(&self) -> Vec<(NodeId, String, String)> {
            self.asked.lock().unwrap().iter().map(|(node, order)| (node.clone(), order.integration_id.clone(), order.version.clone().unwrap_or_default())).collect()
        }

        fn take_asked(&self) -> Vec<(NodeId, String, String)> {
            let asked = self.asked();
            self.asked.lock().unwrap().clear();
            asked
        }

        fn connect(&self, node: &NodeId, conn: u64) {
            self.conns.lock().unwrap().insert(node.clone(), conn);
        }

        fn away(&self, node: &NodeId) {
            self.conns.lock().unwrap().remove(node);
        }

        fn set(&self, snapshot: Snapshot) {
            *self.snapshot.lock().unwrap() = snapshot;
            self.revision.fetch_add(1, Ordering::SeqCst);
        }

        fn answer(&self, integration: &str, answer: Result<IntegrationResult, String>) {
            self.answers.lock().unwrap().insert(integration.into(), answer);
        }
    }

    fn node(n: u8) -> NodeId {
        NodeId::parse(&format!("nod_01ARZ3NDEKTSV4RRFFQ69G5FA{}", (b'0' + n) as char)).unwrap()
    }

    fn connection(integration: &str, node: Option<&NodeId>, enabled: bool) -> IntegrationConnectionRow {
        serde_json::from_value(json!({
            "id": format!("icn_01M90GF409V5KE71TTKBFF{:04}", integration.len() * 7 + usize::from(enabled)),
            "integration_id": integration,
            "default_node_id": node,
            "enabled": enabled,
            "created_at": 1, "updated_at": 1, "rev": 1, "created_rev": 1,
        }))
        .unwrap()
    }

    fn profile(integration: &str, slug: &str, node: Option<&NodeId>) -> IntegrationProfileRow {
        serde_json::from_value(json!({
            "id": format!("ipf_01M90GF409V5KE71TTKBFF{:04}", integration.len() * 11 + slug.len()),
            "integration_id": integration,
            "name": slug, "slug": slug,
            "node_id": node,
            "created_at": 1, "updated_at": 1, "rev": 1, "created_rev": 1,
        }))
        .unwrap()
    }

    fn built_in(id: &str) -> Entry {
        super::super::catalog().get(id).unwrap_or_else(|| panic!("{id} is built in")).clone()
    }

    /// `entry` with its install pinned at `version`.
    fn pinned(mut entry: Entry, version: &str) -> Entry {
        entry.manifest.install.as_mut().expect("an install").version = Some(version.into());
        entry
    }

    fn leak(catalog: Catalog) -> &'static Catalog {
        Box::leak(Box::new(catalog))
    }

    fn snapshot(connections: Vec<IntegrationConnectionRow>, profiles: Vec<IntegrationProfileRow>, paired: &[&NodeId]) -> Snapshot {
        Snapshot { running: true, connections, profiles, paired: paired.iter().map(|node| (*node).clone()).collect(), systems: HashMap::new() }
    }

    async fn settled(reconciler: &IntegrationReconciler) {
        for _ in 0..500 {
            if reconciler.under_way() == 0 && lock(&reconciler.state).in_flight.is_empty() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
        panic!("installs still under way");
    }

    /// The connections what was installed was installed on.
    fn reconciled_on(reconciler: &IntegrationReconciler) -> Vec<u64> {
        lock(&reconciler.state).reconciled.values().map(|made| made.conn).collect()
    }

    /// A key's (answered, undelivered, conn) failures.
    fn retry_of(reconciler: &IntegrationReconciler, integration_folder: &str) -> Option<(u32, u32, u64)> {
        lock(&reconciler.state).retry.iter().find(|(key, _)| key.plugin_id == integration_folder).map(|(_, retry)| (retry.answered, retry.undelivered, retry.conn))
    }

    /// The wake an ended install left taken, then whether `woken()` comes
    /// within `within`.
    async fn wakes_within(reconciler: &IntegrationReconciler, within: Duration) -> bool {
        let _ = tokio::time::timeout(Duration::ZERO, reconciler.woken.notified()).await;
        tokio::time::timeout(within, reconciler.woken()).await.is_ok()
    }

    #[test]
    fn only_built_ins_pill_installs_at_a_pinned_version_into_their_own_folder_are_kept() {
        let catalog = super::super::catalog();
        for id in ["actionlint", "bruno", "beancount"] {
            let order = managed_order(&built_in(id), catalog).unwrap_or_else(|| panic!("{id} is kept at its pinned version"));
            assert!(order.program.is_some() && order.version.is_some(), "{id}: {order:?}");
        }
        // What a uv install puts beside its package is part of what is kept:
        // a machine with Telegram's server from before python-socks was
        // installed beside it is sent the new folder, never left with the old.
        let telegram = built_in("telegram");
        let order = managed_order(&telegram, catalog).expect("telegram is kept at its pinned version");
        assert!(order.version.as_deref().is_some_and(|version| version.ends_with(".w-c6260076c4b5.py312")), "{order:?}");
        let mut before = telegram;
        before.manifest.install.as_mut().unwrap().with.clear();
        let before = managed_order(&before, catalog).expect("kept as it was before too");
        assert!(before.plugin_id == order.plugin_id && before.version != order.version, "another folder of the same plugin's: {before:?}");
        // A cargo install too, by a synthetic built-in (the catalog need not
        // ship one): kept at its pinned version, in its own folder's `bin`.
        let mut by_cargo_tool = built_in("actionlint");
        by_cargo_tool.id = "synthetic-cargo-tool".into();
        by_cargo_tool.manifest.id = "dev.pill.synthetic-cargo-tool".into();
        by_cargo_tool.manifest.binary_name = Some("synthetic-cargo-tool".into());
        by_cargo_tool.manifest.install = Some(serde_json::from_value(json!({ "strategy": "cargo", "version": "1.2.3", "package_spec": "synthetic-cargo-tool" })).unwrap());
        let order = managed_order(&by_cargo_tool, catalog).unwrap_or_else(|| panic!("a pinned cargo built-in is kept"));
        assert!(order.program.is_some() && order.version.as_deref() == Some("1.2.3"), "{order:?}");
        assert!(matches!(order.step, InstallStep::Command { bin_dir: Some(_), .. }), "{order:?}");
        // And any the catalog ships, found by their strategy, none named.
        let by_cargo = catalog.iter().filter(|entry| entry.manifest.built_in && entry.manifest.install.as_ref().is_some_and(|spec| spec.strategy == InstallStrategy::Cargo));
        for entry in by_cargo {
            let order = managed_order(entry, catalog).unwrap_or_else(|| panic!("{} is kept at its pinned version", entry.id));
            assert!(order.program.is_some() && order.version.is_some(), "{}: {order:?}", entry.id);
        }
        for id in ["ffmpeg", "tailscale", "attio", "better-stack"] {
            assert_eq!(managed_order(&built_in(id), catalog), None, "{id} is never installed by the reconciler");
        }
        // The owner's own plugin, though its install is a pinned release.
        let mut custom = built_in("actionlint");
        custom.id = "my-actionlint".into();
        custom.manifest.tier = IntegrationTier::Custom;
        assert_eq!(managed_order(&custom, catalog), None);
        let mut unmarked = built_in("actionlint");
        unmarked.manifest.built_in = false;
        assert_eq!(managed_order(&unmarked, catalog), None);
        // Doubling from a minute, to an hour.
        assert_eq!([backoff(1), backoff(2), backoff(3), backoff(7), backoff(40)], [RETRY_BASE, RETRY_BASE * 2, RETRY_BASE * 4, RETRY_MAX, RETRY_MAX]);
    }

    /// Only an enabled connection of a managed built-in, on a machine paired:
    /// never one not connected, paused, the owner's own, a program on the
    /// machine, a hosted server or Homebrew's; never a machine revoked or a
    /// sandbox's. A machine away is wanted with no connection (nothing starts
    /// on it). Built-ins sharing one folder install it once.
    #[test]
    fn the_plan_holds_to_connected_enabled_managed_built_ins_on_paired_connected_machines() {
        let (mac, studio, revoked, away) = (node(1), node(2), node(3), node(4));
        let mut custom = built_in("actionlint");
        custom.id = "my-tool".into();
        custom.manifest.id = "me.example.my-tool".into();
        custom.manifest.tier = IntegrationTier::Custom;
        custom.manifest.built_in = false;
        let catalog = super::super::catalog().joined([custom]);
        let mut paused = connection("bruno", Some(&mac), false);
        paused.enabled = false;
        let mut custom_row = connection("my-tool", Some(&mac), true);
        custom_row.tier = pill_proto::IntegrationTier::Custom;
        let snap = snapshot(
            vec![
                connection("actionlint", Some(&mac), true),
                paused,
                custom_row,
                connection("ffmpeg", Some(&mac), true),
                connection("tailscale", Some(&mac), true),
                connection("attio", None, true),
                connection("nextcloud-files", Some(&mac), true),
                connection("nextcloud-talk", Some(&mac), true),
                connection("beancount", Some(&revoked), true),
                connection("cosign", Some(&away), true),
            ],
            vec![profile("actionlint", "work", Some(&studio)), profile("actionlint", "home", None), profile("actionlint", "old", Some(&revoked))],
            &[&mac, &studio, &away],
        );
        let conns: HashMap<NodeId, u64> = [(mac.clone(), 7), (studio.clone(), 9), (revoked.clone(), 3)].into();
        let wants = plan(&catalog, &snap, |node| conns.get(node).copied());
        let said: Vec<(NodeId, String, Option<u64>)> = wants.iter().map(|want| (want.key.node.clone(), want.order.integration_id.clone(), want.conn)).collect();
        let shared = managed_order(&built_in("nextcloud-files"), &catalog).unwrap().plugin_id;
        assert_eq!(managed_order(&built_in("nextcloud-talk"), &catalog).unwrap().plugin_id, shared, "one folder for both");
        let mut expected = vec![(mac.clone(), "actionlint".to_owned(), Some(7)), (studio.clone(), "actionlint".to_owned(), Some(9)), (mac.clone(), "nextcloud-files".to_owned(), Some(7)), (away.clone(), "cosign".to_owned(), None)];
        expected.sort();
        let mut said = said;
        said.sort();
        assert_eq!(said, expected, "{wants:#?}");
        // Paused, off: nothing starts.
        let stand = Arc::new(Stand::default());
        let reconciler = IntegrationReconciler::with(stand.clone(), leak(catalog));
        reconciler.reconcile(&Snapshot { running: false, ..snap });
        assert_eq!(reconciler.under_way(), 0);
    }

    /// A Mac-only integration is never installed on a Linux machine its
    /// profile names: only on the Mac, and on a machine of a system not
    /// known for sure (never refused on a guess).
    #[test]
    fn the_plan_never_installs_on_a_machine_whose_system_the_integration_does_not_run_on() {
        let (mac, linux, unknown) = (node(1), node(2), node(3));
        let mut mac_only = built_in("actionlint");
        mac_only.manifest.runtime.os_support = vec![pill_plugin::integration::OsKind::Macos];
        let catalog = Catalog::of([mac_only]);
        let mut snap = snapshot(
            vec![connection("actionlint", Some(&mac), true)],
            vec![profile("actionlint", "box", Some(&linux)), profile("actionlint", "spare", Some(&unknown))],
            &[&mac, &linux, &unknown],
        );
        snap.systems = [(mac.clone(), "macOS 27".to_owned()), (linux.clone(), "Ubuntu 24.04".to_owned()), (unknown.clone(), String::new())].into();
        let mut planned: Vec<NodeId> = plan(&catalog, &snap, |_| Some(1)).into_iter().map(|want| want.key.node).collect();
        planned.sort();
        let mut expected = vec![mac.clone(), unknown.clone()];
        expected.sort();
        assert_eq!(planned, expected, "never the Linux machine");
        // The same integration running everywhere: the Linux machine too.
        let everywhere = Catalog::of([built_in("actionlint")]);
        assert_eq!(plan(&everywhere, &snap, |_| Some(1)).len(), 3);
    }

    /// The built-ins are asked for once a connection is kept, and never by a
    /// hub starting, planning or paused with none.
    #[tokio::test]
    async fn the_catalog_is_asked_for_only_once_something_is_connected() {
        let mac = node(1);
        let stand = Arc::new(Stand::default());
        stand.connect(&mac, 1);
        stand.set(snapshot(vec![], vec![], &[&mac]));
        let asked = Arc::new(AtomicBool::new(false));
        let hub = IntegrationReconciler::with_lazy(stand.clone(), {
            let asked = asked.clone();
            move || {
                asked.store(true, Ordering::SeqCst);
                super::super::catalog()
            }
        });
        hub.pass(true).await;
        hub.node_up(&mac);
        hub.pass(false).await;
        assert!(!asked.load(Ordering::SeqCst), "nothing is connected");
        stand.set(snapshot(vec![connection("actionlint", Some(&mac), true)], vec![], &[&mac]));
        hub.pass(true).await;
        settled(&hub).await;
        assert!(asked.load(Ordering::SeqCst));
        assert_eq!(stand.take_asked().len(), 1, "installed as ever");
    }

    /// A connected built-in pinned at v1, then a hub with v2: installed at
    /// v1 once, the same connection asks nothing again, v2 asks once, and a
    /// machine connecting again asks once more.
    #[tokio::test]
    async fn a_connected_built_in_follows_its_pin_once_per_connection() {
        let mac = node(1);
        let v1 = leak(Catalog::of([pinned(built_in("actionlint"), "v1.0.0")]));
        let v2 = leak(Catalog::of([pinned(built_in("actionlint"), "v2.0.0")]));
        let stand = Arc::new(Stand::default());
        stand.connect(&mac, 1);
        stand.set(snapshot(vec![connection("actionlint", Some(&mac), true)], vec![], &[&mac]));
        let hub = IntegrationReconciler::with(stand.clone(), v1);
        hub.pass(false).await;
        settled(&hub).await;
        assert_eq!(stand.take_asked(), [(mac.clone(), "actionlint".into(), "v1.0.0".into())], "the hub started: v1 asked once");
        // Woken again, the record moved, the slow tick: nothing more.
        hub.node_up(&node(9));
        hub.pass(false).await;
        let same = stand.snapshot.lock().unwrap().clone();
        stand.set(same);
        hub.pass(false).await;
        hub.pass(true).await;
        settled(&hub).await;
        assert!(stand.take_asked().is_empty(), "the same connection asks nothing again");

        // The hub updated, its pin v2: asked once, then nothing.
        let hub = IntegrationReconciler::with(stand.clone(), v2);
        hub.pass(false).await;
        settled(&hub).await;
        hub.pass(true).await;
        settled(&hub).await;
        assert_eq!(stand.take_asked(), [(mac.clone(), "actionlint".into(), "v2.0.0".into())]);

        // The machine connects again: asked once more, on the new connection.
        stand.connect(&mac, 2);
        hub.node_up(&mac);
        hub.pass(false).await;
        settled(&hub).await;
        hub.pass(true).await;
        settled(&hub).await;
        assert_eq!(stand.take_asked(), [(mac.clone(), "actionlint".into(), "v2.0.0".into())]);
        assert_eq!(reconciled_on(&hub), [2]);

        // Away: nothing asked, and what was installed is kept while it is
        // still wanted.
        stand.away(&mac);
        hub.pass(true).await;
        settled(&hub).await;
        assert!(stand.take_asked().is_empty());
        assert_eq!(lock(&hub.state).reconciled.len(), 1, "still wanted while away");
        // Paused: no longer wanted, and what was kept of it is let go.
        let mut paused = stand.snapshot.lock().unwrap().clone();
        paused.connections[0].enabled = false;
        stand.set(paused);
        hub.pass(false).await;
        assert!(lock(&hub.state).reconciled.is_empty(), "kept only while wanted");
    }

    /// An install that never reached its machine (away, the line dropped,
    /// no answer in time) is never marked done: it waits a minute, then
    /// twice that, and is tried again only then (its wait is what wakes the
    /// pass); the machine connecting again tries it at once; installed, its
    /// wait is forgotten. A wait over that no pass started (the hub paused)
    /// wakes nothing again and again.
    #[tokio::test(start_paused = true)]
    async fn an_undelivered_install_backs_off_and_a_new_connection_tries_it_at_once() {
        let mac = node(1);
        let catalog = leak(Catalog::of([built_in("actionlint")]));
        let folder = managed_order(&built_in("actionlint"), catalog).unwrap().plugin_id;
        let stand = Arc::new(Stand::default());
        stand.connect(&mac, 1);
        stand.set(snapshot(vec![connection("actionlint", Some(&mac), true)], vec![], &[&mac]));
        stand.answer("actionlint", Err("its machine did not answer in time".into()));
        let hub = Arc::new(IntegrationReconciler::with(stand.clone(), catalog));
        hub.pass(false).await;
        settled(&hub).await;
        assert_eq!(stand.take_asked().len(), 1);
        assert_eq!(retry_of(&hub, &folder), Some((0, 1, 1)));
        assert!(lock(&hub.state).reconciled.is_empty(), "never marked done");

        // Before its wait is over: nothing.
        tokio::time::advance(RETRY_BASE - Duration::from_secs(1)).await;
        hub.pass(true).await;
        settled(&hub).await;
        assert!(stand.take_asked().is_empty());

        // Its wait is what wakes the pass: the ended install's own wake
        // taken first, so only the wait is left to wake it.
        let _ = tokio::time::timeout(Duration::ZERO, hub.woken.notified()).await;
        let waking = {
            let hub = hub.clone();
            tokio::spawn(async move { hub.woken().await })
        };
        tokio::task::yield_now().await;
        assert!(!waking.is_finished(), "not before its wait is over");
        tokio::time::advance(Duration::from_secs(2)).await;
        tokio::time::timeout(Duration::from_secs(1), waking).await.expect("woken by its wait").unwrap();
        hub.pass(false).await;
        settled(&hub).await;
        assert_eq!(stand.take_asked().len(), 1, "tried again once its wait is over");
        assert_eq!(retry_of(&hub, &folder), Some((0, 2, 1)), "twice the wait now");
        tokio::time::advance(RETRY_BASE + Duration::from_secs(1)).await;
        hub.pass(true).await;
        settled(&hub).await;
        assert!(stand.take_asked().is_empty(), "two minutes, not one");

        // Connected again: tried at once, its wait forgotten.
        stand.connect(&mac, 2);
        hub.node_up(&mac);
        hub.pass(false).await;
        settled(&hub).await;
        assert_eq!(stand.take_asked().len(), 1);
        assert_eq!(retry_of(&hub, &folder), Some((0, 1, 2)), "counted afresh on the new connection");

        // A wait over that no pass started (the hub paused): woken() does
        // not fire on it again and again.
        tokio::time::advance(RETRY_BASE + Duration::from_secs(1)).await;
        let now = stand.snapshot.lock().unwrap().clone();
        stand.set(Snapshot { running: false, ..now.clone() });
        hub.pass(true).await;
        assert!(stand.take_asked().is_empty(), "paused: nothing starts");
        assert!(!wakes_within(&hub, Duration::from_secs(5)).await, "no wake from a wait already over");
        stand.set(now);

        // Installed after its wait: done, its wait forgotten.
        stand.answers.lock().unwrap().clear();
        hub.pass(true).await;
        settled(&hub).await;
        assert_eq!(stand.take_asked().len(), 1);
        assert_eq!(retry_of(&hub, &folder), None);
        assert_eq!(reconciled_on(&hub), [2]);
        hub.pass(true).await;
        settled(&hub).await;
        assert!(stand.take_asked().is_empty());
    }

    /// An install its machine answered as failed (or refused) keeps its
    /// wait when the machine connects again or goes away and comes back,
    /// and after [`MAX_ANSWERED_FAILURES`] is let be: no wake, no try on
    /// the slow tick or a new connection. Paused and resumed (no longer
    /// wanted, then wanted again), it is tried at once; a hub with another
    /// pin (another key, a new reconciler) tries it at once too.
    #[tokio::test(start_paused = true)]
    async fn an_answered_failure_keeps_its_wait_across_connections_and_is_let_be_after_five() {
        let mac = node(1);
        let catalog = leak(Catalog::of([built_in("actionlint")]));
        let folder = managed_order(&built_in("actionlint"), catalog).unwrap().plugin_id;
        let stand = Arc::new(Stand::default());
        stand.connect(&mac, 1);
        stand.set(snapshot(vec![connection("actionlint", Some(&mac), true)], vec![], &[&mac]));
        stand.answer("actionlint", Ok(IntegrationResult::Installed { installed: false, version: None, reason: Some("its SHA-256 is not the one pinned".into()) }));
        let hub = Arc::new(IntegrationReconciler::with(stand.clone(), catalog));
        hub.pass(false).await;
        settled(&hub).await;
        assert_eq!(stand.take_asked().len(), 1);
        assert_eq!(retry_of(&hub, &folder), Some((1, 0, 1)));

        // Connected again, and away then back: its wait kept.
        stand.connect(&mac, 2);
        hub.node_up(&mac);
        hub.pass(false).await;
        settled(&hub).await;
        stand.away(&mac);
        hub.pass(true).await;
        stand.connect(&mac, 3);
        hub.node_up(&mac);
        hub.pass(false).await;
        settled(&hub).await;
        assert!(stand.take_asked().is_empty(), "a new connection says nothing new of an answered failure");
        assert_eq!(retry_of(&hub, &folder), Some((1, 0, 1)));

        // Each wait over: tried again, refused too, to the fifth.
        stand.answer("actionlint", Ok(IntegrationResult::Refused { reason: "this machine does not know that install".into() }));
        for tries in 2..=MAX_ANSWERED_FAILURES {
            assert!(wakes_within(&hub, backoff(tries - 1) + Duration::from_secs(1)).await, "its wait wakes the pass ({tries})");
            hub.pass(false).await;
            settled(&hub).await;
            assert_eq!(stand.take_asked().len(), 1, "try {tries}");
            assert_eq!(retry_of(&hub, &folder), Some((tries, 0, 3)));
        }

        // Let be: no wake, no try on the slow tick or a new connection.
        assert!(!wakes_within(&hub, RETRY_MAX * 2).await, "a key let be wakes nothing");
        hub.pass(true).await;
        stand.connect(&mac, 4);
        hub.node_up(&mac);
        hub.pass(false).await;
        settled(&hub).await;
        assert!(stand.take_asked().is_empty(), "let be until it is wanted afresh");

        // Paused, then resumed: wanted afresh, tried at once.
        stand.answers.lock().unwrap().clear();
        let resumed = stand.snapshot.lock().unwrap().clone();
        let mut paused = resumed.clone();
        paused.connections[0].enabled = false;
        stand.set(paused);
        hub.pass(false).await;
        assert_eq!(retry_of(&hub, &folder), None, "no longer wanted: forgotten");
        stand.set(resumed);
        hub.pass(false).await;
        settled(&hub).await;
        assert_eq!(stand.take_asked().len(), 1);
        assert_eq!(reconciled_on(&hub), [4]);

        // Let be at one pin, a hub with another tries its own at once.
        stand.answer("actionlint", Ok(IntegrationResult::Refused { reason: "refused".into() }));
        let v1 = leak(Catalog::of([pinned(built_in("actionlint"), "v1.0.0")]));
        let old = IntegrationReconciler::with(stand.clone(), v1);
        for _ in 0..MAX_ANSWERED_FAILURES {
            tokio::time::advance(RETRY_MAX).await;
            old.pass(true).await;
            settled(&old).await;
        }
        assert_eq!(stand.take_asked().len(), MAX_ANSWERED_FAILURES as usize);
        assert!(lock(&old.state).retry.values().all(Retry::parked));
        stand.answers.lock().unwrap().clear();
        let v2 = leak(Catalog::of([pinned(built_in("actionlint"), "v2.0.0")]));
        let new = IntegrationReconciler::with(stand.clone(), v2);
        new.pass(false).await;
        settled(&new).await;
        assert_eq!(stand.take_asked(), [(mac.clone(), "actionlint".into(), "v2.0.0".into())]);
    }

    /// `Snapshot::read` over a real record: the hub's state; every
    /// connection and profile as kept (enabled or not, for `plan` to hold
    /// to); and paired machines alone, never one revoked or one a sandbox
    /// provider started.
    #[test]
    fn the_record_is_read_as_paired_machines_and_every_connection_and_profile() {
        use pill_proto::command::*;
        use pill_proto::{Actor, CapabilityTier, Command, Envelope, IntegrationConnect, IntegrationProfileAdd, Output};
        use pill_record::RecordStore;
        let mut store = pill_record::SqliteStore::in_memory().unwrap();
        let now = 1_800_000_000_000;
        let me = Actor::Member { member: store.init("A workspace", "The owner", now).unwrap() };
        let mut n = 0;
        let mut send = |store: &mut pill_record::SqliteStore, actor: Actor, command: Command| {
            n += 1;
            store.apply(&Envelope::new(format!("c{n}"), actor, command), now).unwrap_or_else(|why| panic!("refused: {why:?}"))
        };
        let made = |output: &Output| match output {
            Output::Created { row } => row.id.parse::<NodeId>().unwrap(),
            other => panic!("{other:?}"),
        };
        let mut pair = |store: &mut pill_record::SqliteStore, name: &str, key: &str| made(&send(store, me.clone(), Command::NodePair(NodePair { id: None, name: name.into(), public_key: format!("sha256:{}", key.repeat(32)) })).output);
        let machine = pair(&mut store, "Studio", "1a");
        let boxed = pair(&mut store, "bt-1f2e", "2b");
        let gone = pair(&mut store, "Old laptop", "3c");
        let connect = |id: &str, node: &NodeId, enabled: bool| {
            Command::IntegrationConnect(IntegrationConnect { integration_id: id.into(), tier: pill_proto::IntegrationTier::OpenSourceCli, default_node: Some(node.clone()), way: None, vault: None, enabled: Some(enabled), capability_tiers: Vec::new() })
        };
        send(&mut store, me.clone(), connect("actionlint", &machine, true));
        send(&mut store, me.clone(), connect("bruno", &machine, false));
        let profile = |id: &str, node: &NodeId| {
            Command::IntegrationProfileAdd(IntegrationProfileAdd { integration_id: id.into(), name: "Work".into(), slug: None, account_label: String::new(), host: None, node: Some(node.clone()), capability_tier: CapabilityTier::Standard, git: None, provider: None, fields: Default::default(), start_unchecked: false })
        };
        send(&mut store, me.clone(), connect("cosign", &gone, true));
        send(&mut store, me.clone(), profile("actionlint", &boxed));
        send(&mut store, me.clone(), profile("bruno", &machine));
        // Kept naming them, then one machine found to be a sandbox's and
        // another revoked.
        send(&mut store, me.clone(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: pill_proto::SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("boat-api-key".into()), fields: None, capabilities: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: false }));
        let provider = store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers[0].id.clone();
        send(&mut store, Actor::Hub, Command::HubNodeReported(NodeReported { node: boxed.clone(), os: "Ubuntu 24.04".into(), sandbox: Some(provider), capacity: None, threads_dir: None, home: None }));
        send(&mut store, me.clone(), Command::NodeRevoke(OnNode { node: gone.clone() }));

        let read = Snapshot::read(&store).unwrap();
        assert!(read.running);
        assert_eq!(read.paired, [machine.clone()].into(), "never a revoked machine or a sandbox's");
        let connected: Vec<(String, bool)> = read.connections.iter().map(|c| (c.integration_id.clone(), c.enabled)).collect();
        for kept in [("actionlint".to_owned(), true), ("bruno".to_owned(), false)] {
            assert!(connected.contains(&kept), "enabled or not, every connection is read: {connected:?}");
        }
        assert!(read.profiles.iter().any(|p| p.integration_id == "bruno" && p.node_id.as_ref() == Some(&machine)), "every profile is read");
        // Planned from it: the enabled connection on the paired machine alone:
        // never its profile on the sandbox's machine, nor the one connected
        // on the revoked machine.
        let wants = plan(super::super::catalog(), &read, |_| Some(1));
        let planned: Vec<(NodeId, String)> = wants.iter().map(|want| (want.key.node.clone(), want.order.integration_id.clone())).collect();
        assert_eq!(planned, [(machine.clone(), "actionlint".to_owned())]);

        // Paused, then off: not running.
        send(&mut store, me.clone(), Command::WorkspacePauseHub(NoArgs {}));
        assert!(!Snapshot::read(&store).unwrap().running, "paused");
        send(&mut store, me.clone(), Command::WorkspaceResumeHub(NoArgs {}));
        assert!(Snapshot::read(&store).unwrap().running);
        send(&mut store, me.clone(), Command::WorkspaceTurnOffHub(NoArgs {}));
        assert!(!Snapshot::read(&store).unwrap().running, "off");
    }

    /// An install under way is never asked twice; at most [`AT_ONCE`] run
    /// at once; one whose machine connected again while it waited for room
    /// is planned again on the new connection; and a reconciler dropped (a
    /// hub demoted) ends what it had under way.
    #[tokio::test]
    async fn installs_under_way_are_asked_once_at_most_four_at_once_and_end_with_the_reconciler() {
        let ids = ["actionlint", "bruno", "beancount", "cosign", "agent-browser"];
        let catalog = leak(Catalog::of(ids.iter().map(|id| built_in(id))));
        let nodes: Vec<NodeId> = (1..=2).map(node).collect();
        let stand = Arc::new(Stand::default());
        for (n, node) in nodes.iter().enumerate() {
            stand.connect(node, n as u64 + 1);
        }
        let connections = ids.iter().map(|id| connection(id, Some(&nodes[0]), true)).collect();
        let profiles = ids.iter().map(|id| profile(id, "second", Some(&nodes[1]))).collect();
        stand.set(snapshot(connections, profiles, &[&nodes[0], &nodes[1]]));
        let gate = Arc::new(Semaphore::new(0));
        *stand.gate.lock().unwrap() = Some(gate.clone());
        let hub = IntegrationReconciler::with(stand.clone(), catalog);
        hub.pass(false).await;
        for _ in 0..200 {
            if stand.asked().len() == AT_ONCE {
                break;
            }
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert_eq!(stand.asked().len(), AT_ONCE, "four at once");
        assert_eq!(lock(&hub.state).in_flight.len(), 10, "every one under way or waiting for room");
        hub.pass(true).await;
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert_eq!(stand.asked().len(), AT_ONCE, "none asked twice");
        // The second machine connects again while its installs wait.
        stand.connect(&nodes[1], 5);
        gate.add_permits(100);
        settled(&hub).await;
        let asked = stand.take_asked();
        let first: HashSet<_> = asked.iter().filter(|(node, ..)| node == &nodes[0]).collect();
        assert_eq!(first.len(), ids.len(), "each once on the first machine: {asked:?}");
        hub.node_up(&nodes[1]);
        hub.pass(false).await;
        settled(&hub).await;
        let again = stand.take_asked();
        assert!(again.iter().all(|(node, ..)| node == &nodes[1]), "{again:?}");
        let reconciled = lock(&hub.state).reconciled.clone();
        assert_eq!(reconciled.len(), 10);
        assert!(reconciled.iter().all(|(key, made)| made.conn == if key.node == nodes[1] { 5 } else { 1 }), "{reconciled:?}");

        // Paused while installs wait for room: those waiting never run.
        let waiting = Arc::new(Semaphore::new(0));
        *stand.gate.lock().unwrap() = Some(waiting.clone());
        stand.connect(&nodes[0], 7);
        hub.node_up(&nodes[0]);
        hub.pass(false).await;
        for _ in 0..200 {
            if stand.asked().len() == AT_ONCE {
                break;
            }
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
        assert_eq!(stand.asked().len(), AT_ONCE);
        assert_eq!(lock(&hub.state).in_flight.len(), ids.len(), "one still waiting for room");
        let running = stand.snapshot.lock().unwrap().clone();
        stand.set(Snapshot { running: false, ..running.clone() });
        hub.pass(false).await;
        waiting.add_permits(100);
        settled(&hub).await;
        assert_eq!(stand.take_asked().len(), AT_ONCE, "the one waiting for room never ran once the hub paused");
        stand.set(running);

        // Dropped with installs under way: they end, never answered.
        let held = Arc::new(Semaphore::new(0));
        *stand.gate.lock().unwrap() = Some(held.clone());
        stand.connect(&nodes[0], 6);
        let hub = IntegrationReconciler::with(stand.clone(), catalog);
        hub.pass(false).await;
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert_eq!(hub.under_way(), ids.len() * 2);
        let state = hub.state.clone();
        drop(hub);
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert!(lock(&state).in_flight.is_empty(), "let go as their tasks ended");
        assert!(lock(&state).reconciled.is_empty());
    }

    /// `integration`'s connection in the stand's record edited: its `rev`
    /// moved to `rev`, still enabled.
    fn edit(stand: &Stand, integration: &str, rev: u64) {
        let mut now = stand.snapshot.lock().unwrap().clone();
        let row = now.connections.iter_mut().find(|c| c.integration_id == integration).expect("connected");
        row.rev = Revision(rev);
        row.enabled = true;
        stand.set(now);
    }

    /// Tried `tries` more times, each wait over, on the slow tick, until
    /// its machine's answered failures let it be.
    async fn let_be(hub: &IntegrationReconciler, stand: &Stand, folder: &str, tries: u32) {
        for _ in 0..tries {
            tokio::time::advance(RETRY_MAX).await;
            hub.pass(true).await;
            settled(hub).await;
        }
        assert_eq!(stand.take_asked().len(), tries as usize);
        assert_eq!(retry_of(hub, folder).map(|(answered, ..)| answered), Some(MAX_ANSWERED_FAILURES));
        assert!(lock(&hub.state).retry.values().all(Retry::parked));
        tokio::time::advance(RETRY_MAX).await;
        hub.pass(true).await;
        settled(hub).await;
        assert!(stand.take_asked().is_empty(), "let be");
    }

    /// R2-N1 (P2-1): a key let be after its machine's answered failures
    /// gets one try at once when its connection row changes (its `rev`
    /// moved, even paused and resumed between two passes), and is let be
    /// again when that try fails too. Another change within [`RETRY_MAX`]
    /// gives nothing; one after it, one more try.
    #[tokio::test(start_paused = true)]
    async fn a_key_let_be_gets_one_try_per_hour_when_its_connection_changes() {
        let mac = node(1);
        let catalog = leak(Catalog::of([built_in("actionlint")]));
        let folder = managed_order(&built_in("actionlint"), catalog).unwrap().plugin_id;
        let stand = Arc::new(Stand::default());
        stand.connect(&mac, 1);
        stand.set(snapshot(vec![connection("actionlint", Some(&mac), true)], vec![], &[&mac]));
        stand.answer("actionlint", Ok(IntegrationResult::Refused { reason: "refused".into() }));
        let hub = IntegrationReconciler::with(stand.clone(), catalog);
        let_be(&hub, &stand, &folder, MAX_ANSWERED_FAILURES).await;

        // Changed: one try at once, refused, let be again.
        edit(&stand, "actionlint", 2);
        hub.pass(false).await;
        settled(&hub).await;
        assert_eq!(stand.take_asked().len(), 1, "one try at once");
        assert_eq!(retry_of(&hub, &folder), Some((MAX_ANSWERED_FAILURES, 0, 1)), "let be again after one more answered failure");
        hub.pass(true).await;
        settled(&hub).await;
        assert!(stand.take_asked().is_empty());

        // Changed again within the hour: nothing.
        tokio::time::advance(RETRY_MAX / 2).await;
        edit(&stand, "actionlint", 3);
        hub.pass(false).await;
        settled(&hub).await;
        assert!(stand.take_asked().is_empty(), "at most one try per hour from its row changing");
        // The hour over with no change: still let be.
        tokio::time::advance(RETRY_MAX).await;
        hub.pass(true).await;
        settled(&hub).await;
        assert!(stand.take_asked().is_empty(), "only a change gives a try");

        // Changed after the hour: one more try, installed now.
        stand.answers.lock().unwrap().clear();
        edit(&stand, "actionlint", 4);
        hub.pass(false).await;
        settled(&hub).await;
        assert_eq!(stand.take_asked().len(), 1);
        assert_eq!(retry_of(&hub, &folder), None);
        assert_eq!(reconciled_on(&hub), [1]);
    }

    /// R2-N1 (P2-1): a key waiting after an answered failure is tried at
    /// once when its connection row changes, its failures still counted (a
    /// row written again and again never keeps it from being let be); a
    /// second change within [`RETRY_MAX`] leaves its wait as it is.
    #[tokio::test(start_paused = true)]
    async fn a_waiting_key_is_tried_once_when_its_connection_changes_and_keeps_its_count() {
        let mac = node(1);
        let catalog = leak(Catalog::of([built_in("actionlint")]));
        let folder = managed_order(&built_in("actionlint"), catalog).unwrap().plugin_id;
        let stand = Arc::new(Stand::default());
        stand.connect(&mac, 1);
        stand.set(snapshot(vec![connection("actionlint", Some(&mac), true)], vec![], &[&mac]));
        stand.answer("actionlint", Ok(IntegrationResult::Refused { reason: "refused".into() }));
        let hub = IntegrationReconciler::with(stand.clone(), catalog);
        hub.pass(false).await;
        settled(&hub).await;
        assert_eq!(stand.take_asked().len(), 1);
        assert_eq!(retry_of(&hub, &folder), Some((1, 0, 1)));

        edit(&stand, "actionlint", 2);
        hub.pass(false).await;
        settled(&hub).await;
        assert_eq!(stand.take_asked().len(), 1, "tried at once, not after its wait");
        assert_eq!(retry_of(&hub, &folder), Some((2, 0, 1)), "its count goes on, never back to none");

        edit(&stand, "actionlint", 3);
        hub.pass(false).await;
        settled(&hub).await;
        assert!(stand.take_asked().is_empty(), "a second change within the hour keeps its wait");
        assert_eq!(retry_of(&hub, &folder), Some((2, 0, 1)));
        // Its own wait over: tried as before.
        tokio::time::advance(backoff(2) + Duration::from_secs(1)).await;
        hub.pass(true).await;
        settled(&hub).await;
        assert_eq!(stand.take_asked().len(), 1);
        assert_eq!(retry_of(&hub, &folder), Some((3, 0, 1)));
    }

    /// R2-N1: a key installed on a connection is never installed again on
    /// it when its connection is edited: only failures are forgotten.
    #[tokio::test(start_paused = true)]
    async fn an_edited_connection_never_installs_again_what_is_installed() {
        let mac = node(1);
        let catalog = leak(Catalog::of([built_in("actionlint")]));
        let stand = Arc::new(Stand::default());
        stand.connect(&mac, 1);
        stand.set(snapshot(vec![connection("actionlint", Some(&mac), true)], vec![], &[&mac]));
        let hub = IntegrationReconciler::with(stand.clone(), catalog);
        hub.pass(false).await;
        settled(&hub).await;
        assert_eq!(stand.take_asked().len(), 1);
        for rev in 2..5 {
            edit(&stand, "actionlint", rev);
            hub.pass(false).await;
            settled(&hub).await;
            hub.pass(true).await;
            settled(&hub).await;
        }
        assert!(stand.take_asked().is_empty(), "installed on this connection: nothing asked again");
        assert_eq!(reconciled_on(&hub), [1]);
    }

    /// R2-N1: built-ins sharing one folder want it under the newest `rev`
    /// of their connections, so changing either one gives the key let be
    /// its one try (at most once per [`RETRY_MAX`]).
    #[tokio::test(start_paused = true)]
    async fn editing_either_connection_of_a_shared_folder_tries_it_again() {
        let mac = node(1);
        let catalog = super::super::catalog();
        let folder = managed_order(&built_in("nextcloud-files"), catalog).unwrap().plugin_id;
        let stand = Arc::new(Stand::default());
        stand.connect(&mac, 1);
        let mut files = connection("nextcloud-files", Some(&mac), true);
        files.rev = Revision(4);
        let mut talk = connection("nextcloud-talk", Some(&mac), true);
        talk.rev = Revision(6);
        stand.set(snapshot(vec![files, talk], vec![], &[&mac]));
        let wants = plan(catalog, &stand.snapshot.lock().unwrap().clone(), |_| Some(1));
        assert_eq!(wants.len(), 1, "one folder, one install");
        assert_eq!(wants[0].connection_rev, Revision(6), "the newest of its connections'");
        for id in ["nextcloud-files", "nextcloud-talk"] {
            stand.answer(id, Ok(IntegrationResult::Refused { reason: "refused".into() }));
        }
        let hub = IntegrationReconciler::with(stand.clone(), catalog);
        let_be(&hub, &stand, &folder, MAX_ANSWERED_FAILURES).await;

        edit(&stand, "nextcloud-talk", 8);
        hub.pass(false).await;
        settled(&hub).await;
        assert_eq!(stand.take_asked().len(), 1, "the one edited, tried at once");
        assert_eq!(retry_of(&hub, &folder).map(|(answered, ..)| answered), Some(MAX_ANSWERED_FAILURES), "let be again");

        tokio::time::advance(RETRY_MAX + Duration::from_secs(1)).await;
        edit(&stand, "nextcloud-files", 9);
        hub.pass(false).await;
        settled(&hub).await;
        assert_eq!(stand.take_asked().len(), 1, "the other edited, tried at once");
    }

    /// R2-N1: a machine away keeps what failed on it; its connection
    /// edited meanwhile ends its wait, so the machine coming back (on a
    /// connection the old wait would have held) tries it at once.
    #[tokio::test(start_paused = true)]
    async fn a_connection_edited_while_its_machine_is_away_is_tried_when_it_is_back() {
        let mac = node(1);
        let catalog = leak(Catalog::of([built_in("actionlint")]));
        let folder = managed_order(&built_in("actionlint"), catalog).unwrap().plugin_id;
        let stand = Arc::new(Stand::default());
        stand.connect(&mac, 1);
        stand.set(snapshot(vec![connection("actionlint", Some(&mac), true)], vec![], &[&mac]));
        stand.answer("actionlint", Ok(IntegrationResult::Refused { reason: "refused".into() }));
        let hub = IntegrationReconciler::with(stand.clone(), catalog);
        hub.pass(false).await;
        settled(&hub).await;
        assert_eq!(stand.take_asked().len(), 1);
        assert_eq!(retry_of(&hub, &folder), Some((1, 0, 1)), "waiting after an answered failure");

        // Away, then edited: its wait is over while it is away, its count
        // kept.
        stand.away(&mac);
        hub.pass(true).await;
        assert!(retry_of(&hub, &folder).is_some(), "kept while away");
        edit(&stand, "actionlint", 2);
        hub.pass(false).await;
        settled(&hub).await;
        assert_eq!(retry_of(&hub, &folder), Some((1, 0, 1)), "its count kept");
        assert!(stand.take_asked().is_empty(), "nothing starts while it is away");

        // Back: tried at once, though its old wait is not over.
        stand.answers.lock().unwrap().clear();
        stand.connect(&mac, 2);
        hub.node_up(&mac);
        hub.pass(false).await;
        settled(&hub).await;
        assert_eq!(stand.take_asked().len(), 1);
        assert_eq!(reconciled_on(&hub), [2]);
    }

    fn status_of(hub: &IntegrationReconciler, node: &NodeId) -> PinStatus {
        hub.status().into_iter().find(|row| &row.node == node).unwrap_or_else(|| panic!("{node} is wanted: {:?}", hub.status()))
    }

    /// `itm_01MA86QCQHGGAMRJPJGMTV9AY8`: where a connected built-in's pinned
    /// install stands on each machine, as `integration.catalog` says it. A
    /// machine connected at v1, the hub's pin bumped to v2: pending, then
    /// installing while its machine works, then current at v2 with the
    /// version its machine said. A machine away is away; one whose machine
    /// answered it failed is retrying (its failures counted, its wait said),
    /// then held once let be; a machine's reason is never said. Paused,
    /// nothing is said of it.
    #[tokio::test]
    async fn each_machines_pinned_install_is_said_as_it_stands() {
        let (mac, studio, away) = (node(1), node(2), node(3));
        let v1 = leak(Catalog::of([pinned(built_in("actionlint"), "v1.0.0")]));
        let v2 = leak(Catalog::of([pinned(built_in("actionlint"), "v2.0.0")]));
        let stand = Arc::new(Stand::default());
        stand.connect(&mac, 1);
        stand.set(snapshot(vec![connection("actionlint", Some(&mac), true)], vec![], &[&mac]));
        let hub = IntegrationReconciler::with(stand.clone(), v1);
        assert!(hub.status().is_empty(), "nothing is said before the first pass");
        hub.pass(false).await;
        settled(&hub).await;
        let at_v1 = status_of(&hub, &mac);
        assert_eq!((at_v1.state, at_v1.pinned_version.as_str(), at_v1.installed_version.as_deref()), (PinState::Current, "v1.0.0", Some("v1.0.0")));
        assert_eq!(at_v1.integration_ids, ["actionlint"]);
        assert_eq!(stand.take_asked(), [(mac.clone(), "actionlint".into(), "v1.0.0".into())]);

        // The hub updated, its pin v2: installing while the machine works,
        // then current at what it said.
        let gate = Arc::new(Semaphore::new(0));
        *stand.gate.lock().unwrap() = Some(gate.clone());
        stand.answer("actionlint", Ok(IntegrationResult::Installed { installed: true, version: Some("v2.0.0 (built 2026-12-20)".into()), reason: None }));
        let hub = IntegrationReconciler::with(stand.clone(), v2);
        hub.pass(false).await;
        for _ in 0..100 {
            if status_of(&hub, &mac).state == PinState::Installing {
                break;
            }
            tokio::task::yield_now().await;
        }
        let installing = status_of(&hub, &mac);
        assert_eq!((installing.state, installing.pinned_version.as_str(), installing.installed_version.as_deref()), (PinState::Installing, "v2.0.0", None), "v1 is never said to be v2's");
        gate.add_permits(16);
        settled(&hub).await;
        let at_v2 = status_of(&hub, &mac);
        assert_eq!((at_v2.state, at_v2.installed_version.as_deref(), at_v2.failures, at_v2.retry_in_secs), (PinState::Current, Some("v2.0.0 (built 2026-12-20)"), 0, None));
        assert_eq!(stand.take_asked(), [(mac.clone(), "actionlint".into(), "v2.0.0".into())], "the pin alone was asked for");

        // Another machine whose install fails there, and one away.
        *stand.gate.lock().unwrap() = None;
        stand.connect(&studio, 5);
        stand.set(snapshot(
            vec![connection("actionlint", Some(&mac), true)],
            vec![profile("actionlint", "work", Some(&studio)), profile("actionlint", "old", Some(&away))],
            &[&mac, &studio, &away],
        ));
        stand.answer("actionlint", Ok(IntegrationResult::Installed { installed: false, version: None, reason: Some("token ghp_synthetic0123 rejected".into()) }));
        hub.pass(false).await;
        settled(&hub).await;
        let failing = status_of(&hub, &studio);
        assert_eq!((failing.state, failing.failures, failing.installed_version.as_deref()), (PinState::Retrying, 1, None));
        assert!(failing.retry_in_secs.is_some_and(|secs| secs <= RETRY_BASE.as_secs()), "{failing:?}");
        let said = serde_json::to_string(&hub.status()).unwrap();
        assert!(!said.contains("ghp_synthetic0123") && !said.contains("rejected"), "a machine's reason is never said: {said}");
        let gone = status_of(&hub, &away);
        assert_eq!((gone.state, gone.failures), (PinState::Away, 0));
        assert_eq!(status_of(&hub, &mac).state, PinState::Current, "the first machine is still at its pin");

        // Let be after five answered failures: held, not retrying.
        lock(&hub.state).retry.values_mut().for_each(|retry| {
            retry.answered = MAX_ANSWERED_FAILURES;
        });
        let held = status_of(&hub, &studio);
        assert_eq!((held.state, held.failures, held.retry_in_secs), (PinState::Held, MAX_ANSWERED_FAILURES, None));

        // Serialized as the wire says it.
        let row = serde_json::to_value(status_of(&hub, &mac)).unwrap();
        assert_eq!(row, json!({ "node": mac.to_string(), "integration_ids": ["actionlint"], "plugin_id": at_v2.plugin_id, "pinned_version": "v2.0.0", "installed_version": "v2.0.0 (built 2026-12-20)", "state": "current", "failures": 0 }));
        let row = serde_json::to_value(status_of(&hub, &away)).unwrap();
        assert_eq!(row["state"], "away");
        assert!(row.get("installed_version").is_none() && row.get("retry_in_secs").is_none(), "{row}");

        // Paused: nothing said. Resumed on the same connection, nothing is
        // installed again, and the version its machine said is still there.
        let now = stand.snapshot.lock().unwrap().clone();
        stand.set(Snapshot { running: false, ..now.clone() });
        hub.pass(false).await;
        assert!(hub.status().is_empty());
        stand.take_asked();
        stand.set(now);
        hub.pass(false).await;
        settled(&hub).await;
        assert!(stand.take_asked().iter().all(|(node, ..)| node != &mac), "installed on this connection: not sent again");
        assert_eq!(status_of(&hub, &mac), at_v2, "as it stood before the pause");
    }

    /// `itm_01MA86QCQHGGAMRJPJGMTV9AY8`, Review 1 P2-2: the hub paused while
    /// an install runs, and resumed once it ended. What the machine said it
    /// installed is said with `current`, never a row at its pin with no
    /// version; and while paused, nothing is said of it.
    #[tokio::test]
    async fn an_install_that_ended_while_the_hub_was_paused_keeps_its_version_when_resumed() {
        let mac = node(1);
        let catalog = leak(Catalog::of([pinned(built_in("actionlint"), "v2.0.0")]));
        let stand = Arc::new(Stand::default());
        let gate = Arc::new(Semaphore::new(0));
        *stand.gate.lock().unwrap() = Some(gate.clone());
        stand.answer("actionlint", Ok(IntegrationResult::Installed { installed: true, version: Some("v2.0.0 (built 2026-12-20)".into()), reason: None }));
        stand.connect(&mac, 1);
        let running = snapshot(vec![connection("actionlint", Some(&mac), true)], vec![], &[&mac]);
        stand.set(running.clone());
        let hub = IntegrationReconciler::with(stand.clone(), catalog);
        hub.pass(false).await;
        for _ in 0..100 {
            if !stand.asked().is_empty() {
                break;
            }
            tokio::task::yield_now().await;
        }
        assert_eq!(stand.take_asked().len(), 1, "its machine is at work");

        stand.set(Snapshot { running: false, ..running.clone() });
        hub.pass(false).await;
        gate.add_permits(16);
        settled(&hub).await;
        assert!(hub.status().is_empty(), "paused: nothing said");

        stand.set(running);
        hub.pass(false).await;
        settled(&hub).await;
        assert!(stand.take_asked().is_empty(), "installed on this connection: not sent again");
        let row = status_of(&hub, &mac);
        assert_eq!((row.state, row.installed_version.as_deref()), (PinState::Current, Some("v2.0.0 (built 2026-12-20)")));
    }

    /// `itm_01MA86QCQHGGAMRJPJGMTV9AY8`: the reconciler converges only onto
    /// the exact audited pin a built-in's manifest carries in this Pill
    /// build, never an unreviewed upstream update. Dia (`no_auto_update`,
    /// a pinned release) is kept, its order the manifest's own URLs and
    /// SHA-256s at its version; a built-in whose pin is `latest`, a range or
    /// a wildcard, that would update itself (`no_auto_update: false`), whose
    /// release has no SHA-256 or a bad one, or that names no version is
    /// never installed by it.
    #[test]
    fn only_the_exact_audited_pin_is_ever_installed_never_an_unpinned_update() {
        let catalog = super::super::catalog();
        let dia = built_in("dia");
        let spec = dia.manifest.install.clone().expect("Dia's install");
        assert!(spec.no_auto_update && spec.strategy == InstallStrategy::GithubRelease, "{spec:?}");
        let order = managed_order(&dia, catalog).expect("Dia is kept at its pin");
        assert_eq!(order.version.as_deref(), spec.version.as_deref(), "the manifest's pin, as it is");
        let InstallStep::Download { assets, .. } = &order.step else { panic!("a release: {:?}", order.step) };
        assert!(!assets.is_empty());
        for (target, asset) in assets {
            let target: pill_plugin::installer::PlatformTarget = serde_json::from_value(json!(target)).unwrap();
            assert_eq!(Some(&asset.url), spec.download_urls.get(&target), "{target:?}: the pinned URL alone");
            assert_eq!(Some(&asset.sha256), spec.sha256.get(&target), "{target:?}: the pinned SHA-256 alone");
        }

        let with = |edit: &dyn Fn(&mut pill_plugin::installer::InstallSpec)| {
            let mut entry = dia.clone();
            edit(entry.manifest.install.as_mut().unwrap());
            managed_order(&entry, catalog)
        };
        for version in ["latest", "*", "^0.1.8", ">=0.1.8", "0.1.x", ""] {
            assert_eq!(with(&|spec| spec.version = Some(version.into())), None, "never installed at {version:?}");
        }
        assert_eq!(with(&|spec| spec.version = None), None, "a release that names no version");
        assert_eq!(with(&|spec| spec.no_auto_update = false), None, "a tool let update itself");
        assert_eq!(with(&|spec| spec.sha256.clear()), None, "a release with no SHA-256");
        assert_eq!(with(&|spec| spec.sha256.values_mut().for_each(|sha| *sha = "not-a-sha".into())), None, "a bad SHA-256");
        // npm and uv, the same: a range is never a pin.
        for id in ["bruno", "beancount"] {
            let mut entry = built_in(id);
            assert!(managed_order(&entry, catalog).is_some(), "{id} is kept at its pin");
            entry.manifest.install.as_mut().unwrap().version = Some("latest".into());
            assert_eq!(managed_order(&entry, catalog), None, "{id} is never installed at latest");
        }
    }
}
