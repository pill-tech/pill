//! An installed harness's CLI on this machine against its newest release,
//! asked from the app ([`HubFrame::HarnessUpdates`]): how it stands, a
//! check for a newer one, an update applied or called off. And the version
//! each installed harness says it is, for what the node carries.
//!
//! The engine keeps the record of harness updates
//! (`zeron_engine::harness_updates`) and does the checking and updating.
//! The node switches its update checks off at start
//! ([`Node::stop_harness_update_checks`]): the hub delivers the harnesses,
//! so the engine never looks upstream or updates anything on its own. With
//! its policy `off` the engine neither checks a harness nor applies an
//! update when asked, though: it settles the row as dormant first. So a
//! check or an update asked for here turns that one harness's policy to
//! `notify` (look and say, never update unasked: never `auto-when-idle`),
//! which has the engine check it once, and back to `off` once the check (or
//! the update after it) ends, however it ends ([`PolicyOn`]). One check or
//! update at a time per harness: another asked meanwhile is told how the
//! first goes at once ([`Slot`]). A harness whose policy is not `off` (set so
//! on the engine by hand) is left as it is, and checked explicitly.
//!
//! An update can wait a long while: the engine holds one whose installer
//! cannot run beside the harness's chats until they end
//! (`waiting-for-idle`). So the answer to an update comes within
//! [`APPLY_WAIT`]: how it ended, or `updating` with why it waits; the
//! update goes on, and the hub is told what the node carries once it ends.
//!
//! [`HubFrame::HarnessUpdates`]: pill_proto::wire::HubFrame::HarnessUpdates
//! [`Node::stop_harness_update_checks`]: crate::node::Node::stop_harness_update_checks

use std::collections::HashMap;
use std::future::Future;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use pill_proto::wire::{
    HarnessUpdatesAction, HarnessUpdatesOrder, HarnessUpdatesState, NodeFrame, Settings, HARNESS_NOT_INSTALLED, HARNESS_UPDATE_AVAILABLE,
    HARNESS_UPDATE_CHECKING, HARNESS_UPDATE_CURRENT, HARNESS_UPDATE_ERROR, HARNESS_UPDATE_MANUAL, HARNESS_UPDATE_UNKNOWN, HARNESS_UPDATE_UPDATING,
};
use serde_json::{Value, json};
use tokio::sync::{OwnedMutexGuard, mpsc, oneshot};
use zeron_rpc::methods;

use crate::brand::pill_brand_text;
use crate::node::Node;

/// How long an installed harness has to say its version, for what the
/// node carries: all are asked at once, so a node's hello waits at most
/// this long for them, and only for those it has not asked since they
/// last changed on disk.
pub const PROBE_WAIT: Duration = Duration::from_secs(3);

/// How long the engine's record of harness updates has to give its rows.
const SNAPSHOT_WAIT: Duration = Duration::from_secs(2);

/// How long the check the engine starts when a harness turns to `notify`
/// has to end: within the hub's wait for a check.
const CHECK_SETTLE: Duration = Duration::from_secs(50);

/// How long an update's answer waits for it to end before it says
/// `updating`: a quick update, or one refused at once, says how it ended.
pub const APPLY_WAIT: Duration = Duration::from_secs(3);

/// The engine's policy that has it never look or update unasked.
const POLICY_OFF: &str = "off";
/// The engine's policy that has it look and say, and update only when asked.
const POLICY_NOTIFY: &str = "notify";

/// What answering here asks of the engine and the machine: the node's
/// own ([`NodeOps`]), or a stand-in in tests.
pub trait EngineOps: Clone + Send + Sync + 'static {
    /// One of the engine's calls.
    fn call(&self, method: &'static str, params: Value) -> impl Future<Output = Result<Value, String>> + Send;
    /// The engine's record of harness updates: its rows now, then again at
    /// each change, until the receiver is dropped.
    fn watch(&self) -> impl Future<Output = Result<mpsc::UnboundedReceiver<Value>, String>> + Send;
    /// The harnesses the engine knows, as its rows.
    fn harnesses(&self) -> impl Future<Output = Vec<Value>> + Send;
    /// What the harness says its version is, asked of it on this machine.
    fn probe(&self, harness: &str) -> impl Future<Output = Option<String>> + Send;
    /// After an update ended: what the node carries, told the hub again.
    fn carries_changed(&self) -> impl Future<Output = ()> + Send;
    /// Forget what the harness last said its version is, so it is asked
    /// again: before a check, and once an update ended.
    fn invalidate_probe(&self, harness: &str);
    /// One check or update at a time, per harness.
    fn slots(&self) -> &Slots;
    fn apply_wait(&self) -> Duration {
        APPLY_WAIT
    }
    fn settle_wait(&self) -> Duration {
        CHECK_SETTLE
    }
}

/// The node's own engine and machine.
#[derive(Clone)]
pub struct NodeOps(pub Arc<Node>);

impl EngineOps for NodeOps {
    fn call(&self, method: &'static str, params: Value) -> impl Future<Output = Result<Value, String>> + Send {
        let node = self.0.clone();
        async move { node.engine.call(method, params).await.map_err(|why| pill_brand_text(&why.to_string())) }
    }

    fn watch(&self) -> impl Future<Output = Result<mpsc::UnboundedReceiver<Value>, String>> + Send {
        let node = self.0.clone();
        async move {
            let mut frames = node.engine.watch(methods::WATCH_HARNESS_UPDATES, json!({})).await.map_err(|why| pill_brand_text(&why.to_string()))?;
            let (to, rows) = mpsc::unbounded_channel();
            // Ends, and the engine's stream with it, once nobody reads.
            tokio::spawn(async move {
                loop {
                    tokio::select! {
                        frame = frames.recv() => {
                            let Some(frame) = frame else { break };
                            if to.send(frame).is_err() {
                                break;
                            }
                        }
                        () = to.closed() => break,
                    }
                }
            });
            Ok(rows)
        }
    }

    fn harnesses(&self) -> impl Future<Output = Vec<Value>> + Send {
        let node = self.0.clone();
        async move { node.harnesses().await }
    }

    fn probe(&self, harness: &str) -> impl Future<Output = Option<String>> + Send {
        let node = self.0.clone();
        let harness = harness.to_owned();
        async move { probe_one(&node.shared.settings(), &harness).await }
    }

    fn carries_changed(&self) -> impl Future<Output = ()> + Send {
        let node = self.0.clone();
        async move {
            node.tell_carries().await;
        }
    }

    fn invalidate_probe(&self, harness: &str) {
        let settings = self.0.shared.settings();
        if let Some(setup) = settings.harnesses.iter().find(|table| table.harness == harness).and_then(|table| table.setup.as_ref()) {
            crate::setup::forget_probed_version(setup);
        }
    }

    fn slots(&self) -> &Slots {
        &self.0.harness_update_slots
    }
}

/// Each harness's [`Slot`], by its id.
#[derive(Default)]
pub struct Slots(Mutex<HashMap<String, Arc<Slot>>>);

impl Slots {
    fn of(&self, harness: &str) -> Arc<Slot> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).entry(harness.to_owned()).or_default().clone()
    }
}

/// Nothing under way for the harness ([`Slot::doing`]).
const IDLE: u8 = 0;
/// A check under way, or the check before an update.
const CHECKING: u8 = 1;
/// An update under way.
const APPLYING: u8 = 2;

/// One harness's check or update under way: held for as long as it runs
/// (an update's own task holds it to its end), what it is doing, whether a
/// cancel came before an update began, and why the last update failed.
#[derive(Default)]
pub struct Slot {
    held: Arc<tokio::sync::Mutex<()>>,
    doing: AtomicU8,
    cancelled: AtomicBool,
    /// Why the last update failed, said until the next check or update: an
    /// update that fails after its answer went out is told no one else, and
    /// the engine's row forgets it once the policy is back to `off`.
    last_error: Mutex<Option<String>>,
}

impl Slot {
    fn set_last_error(&self, why: Option<String>) {
        *self.last_error.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = why;
    }

    fn last_error(&self) -> Option<String> {
        self.last_error.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
}

/// Puts a slot back to [`IDLE`] when dropped.
struct Done(Arc<Slot>);

impl Drop for Done {
    fn drop(&mut self) {
        self.0.doing.store(IDLE, Ordering::Release);
    }
}

/// Answers an order off the node's line, with its own frame.
pub fn take(node: &Arc<Node>, order: HarnessUpdatesOrder) {
    let ops = NodeOps(node.clone());
    tokio::spawn(async move {
        let frame = answer(&ops, order).await;
        ops.0.link.send(NodeFrame::HarnessUpdatesState(frame));
    });
}

/// After the hub's settings land: what the node carries, found again and
/// told the hub when it is not what it was last told. A node's first hello
/// may come before it holds any harness's settings, so before it could ask
/// any harness its version.
pub fn carries_after_settings(node: &Arc<Node>) {
    let node = node.clone();
    tokio::spawn(async move { node.tell_carries_if_changed().await });
}

/// After a sandbox's hub welcomed it: its hello named only the versions known
/// without running a harness ([`Node::carries_for_hello`]), so what the
/// harnesses say themselves is found beside the session. A sandbox with no
/// settings yet has no way to ask one: theirs follow
/// ([`carries_after_settings`]).
pub fn carries_after_welcome(node: &Arc<Node>) {
    if !node.shared.settings().harnesses.is_empty() {
        carries_after_settings(node);
    }
}

/// The version of each of `names` that runs from the managed install under
/// `root` ([`crate::harness_install::harnesses_dir`]), read off its files
/// alone: what its command there says it runs, where that install is whole.
/// Nothing is run. One a variable points elsewhere, or not installed there,
/// is left out.
pub fn managed_versions(root: &std::path::Path, names: &[String]) -> HashMap<String, String> {
    use crate::harness_install::{complete, override_var, pin, recorded_version, wrapper_version};
    let one = |name: &String| {
        if override_var(name).is_some_and(|var| std::env::var_os(var).is_some_and(|set| !set.is_empty())) {
            return None;
        }
        let pin = pin(name)?;
        let version = recorded_version(root, pin).or_else(|| wrapper_version(root, pin).filter(|version| complete(&root.join(&pin.harness).join(version), pin, None)))?;
        Some((name.clone(), version))
    };
    names.iter().filter_map(one).collect()
}

/// The version of each of `names` whose command, found as its settings say
/// and as a run finds it, is an install that recorded its version
/// ([`crate::harness_install::recorded_command`]): read, not asked. The rest
/// are left out, for [`probe_installed`] to ask.
pub async fn recorded_installed(settings: &Settings, names: &[String]) -> HashMap<String, String> {
    let reads = names.iter().map(|name| async move {
        let setup = settings.harnesses.iter().find(|table| &table.harness == name)?.setup.as_ref()?;
        let command = crate::setup::find_async(setup).await?;
        let (version, _) = crate::harness_install::recorded_command(name, &command)?;
        Some((name.clone(), version))
    });
    futures::future::join_all(reads).await.into_iter().flatten().collect()
}

/// The version each of `names` says it is, asked at once, each within
/// [`PROBE_WAIT`] ([`probe_one`]). One that says none is left out; none is
/// asked where the node takes no such look ([`crate::host_probes::SKIP_VAR`]).
pub async fn probe_installed(settings: &Settings, names: &[String]) -> HashMap<String, String> {
    if crate::host_probes::global().skipped() {
        return HashMap::new();
    }
    let asks = names.iter().map(|name| async move { Some((name.clone(), probe_one(settings, name).await?)) });
    futures::future::join_all(asks).await.into_iter().flatten().collect()
}

/// What one installed harness says its version is: Antigravity's the
/// engine's own install of it, any other by its command and version
/// arguments in the hub's settings ([`crate::setup::probe_version`], which
/// keeps what each binary said for as long as the file is the same). None
/// with no settings, not found or silent.
pub async fn probe_one(settings: &Settings, name: &str) -> Option<String> {
    if name == "antigravity"
        && let (Some(installed), _) = zeron_harness::acp::managed_antigravity_versions()
    {
        return Some(installed);
    }
    let setup = settings.harnesses.iter().find(|table| table.harness == name)?.setup.as_ref()?;
    crate::setup::probe_version(setup, PROBE_WAIT).await
}

/// One order's answer: never an error of its own, only a state that says
/// why.
pub async fn answer<E: EngineOps>(ops: &E, order: HarnessUpdatesOrder) -> HarnessUpdatesState {
    let HarnessUpdatesOrder { id, harness, action } = order;
    let rows = ops.harnesses().await;
    let Some(listed) = rows.iter().find(|row| row.get("id").and_then(Value::as_str) == Some(harness.as_str()) && row.get("installed").and_then(Value::as_bool).unwrap_or(false)) else {
        return said(&id, &harness, HARNESS_NOT_INSTALLED, None);
    };
    let slot = ops.slots().of(&harness);
    match action {
        HarnessUpdatesAction::Status => standing(ops, &id, &harness, &slot).await,
        HarnessUpdatesAction::Cancel => cancel(ops, &id, &harness, &slot).await,
        HarnessUpdatesAction::Check | HarnessUpdatesAction::Apply => {
            if listed.get("enabled").and_then(Value::as_bool) == Some(false) {
                return said(&id, &harness, HARNESS_UPDATE_UNKNOWN, Some("the engine has this harness turned off on this machine, so it does not look for its updates".into()));
            }
            // Another check or update under way: how it goes, at once.
            let Ok(held) = slot.held.clone().try_lock_owned() else {
                return standing(ops, &id, &harness, &slot).await;
            };
            if action == HarnessUpdatesAction::Check {
                check(ops, &id, &harness, &slot, held).await
            } else {
                apply(ops, &id, &harness, slot, held).await
            }
        }
    }
}

/// How the harness stands: the engine's row as it is now, the version the
/// harness says itself, and what is under way here.
async fn standing<E: EngineOps>(ops: &E, id: &str, harness: &str, slot: &Slot) -> HarnessUpdatesState {
    let row = snapshot_row(ops, harness).await;
    let state = state_of(id, harness, row.as_ref(), ops.probe(harness).await);
    let doing = slot.doing.load(Ordering::Acquire);
    // The last update failed, and nothing since says otherwise.
    if doing == IDLE
        && state.state != HARNESS_UPDATE_ERROR
        && state.state != HARNESS_UPDATE_CURRENT
        && let Some(why) = slot.last_error()
    {
        return HarnessUpdatesState { state: HARNESS_UPDATE_ERROR.into(), can_apply: false, error: Some(why), ..state };
    }
    under_way(state, doing)
}

/// What is under way here stands over a row that does not show it yet.
fn under_way(state: HarnessUpdatesState, doing: u8) -> HarnessUpdatesState {
    match doing {
        APPLYING if state.state != HARNESS_UPDATE_UPDATING => HarnessUpdatesState { state: HARNESS_UPDATE_UPDATING.into(), can_apply: false, ..state },
        CHECKING if state.state != HARNESS_UPDATE_UPDATING && state.state != HARNESS_UPDATE_CHECKING => HarnessUpdatesState { state: HARNESS_UPDATE_CHECKING.into(), can_apply: false, ..state },
        _ => state,
    }
}

/// A check asked for: the engine's own, once.
async fn check<E: EngineOps>(ops: &E, id: &str, harness: &str, slot: &Arc<Slot>, held: OwnedMutexGuard<()>) -> HarnessUpdatesState {
    slot.doing.store(CHECKING, Ordering::Release);
    slot.set_last_error(None);
    let _done = Done(slot.clone());
    let _held = held;
    let mut policy = match PolicyOn::begin(ops, harness).await {
        Ok(policy) => policy,
        Err(why) => return said(id, harness, HARNESS_UPDATE_ERROR, Some(why)),
    };
    let row = policy.check().await;
    policy.restore().await;
    // Asked again: an update from outside (through a launcher that stays the same file) shows.
    ops.invalidate_probe(harness);
    match row {
        Ok(row) => state_of(id, harness, row.as_ref(), ops.probe(harness).await),
        Err(why) => said(id, harness, HARNESS_UPDATE_ERROR, Some(why)),
    }
}

/// An update asked for: checked first (the engine applies only a release
/// it found, to the install it found it for), then, unless called off
/// meanwhile, applied by a task of its own that holds the slot and the
/// `notify` policy to its end. Answered within the ops' wait.
async fn apply<E: EngineOps>(ops: &E, id: &str, harness: &str, slot: Arc<Slot>, held: OwnedMutexGuard<()>) -> HarnessUpdatesState {
    slot.cancelled.store(false, Ordering::Release);
    slot.doing.store(CHECKING, Ordering::Release);
    slot.set_last_error(None);
    let done = Done(slot.clone());
    let mut policy = match PolicyOn::begin(ops, harness).await {
        Ok(policy) => policy,
        Err(why) => return said(id, harness, HARNESS_UPDATE_ERROR, Some(why)),
    };
    let row = match policy.check().await {
        Ok(row) => row,
        Err(why) => {
            policy.restore().await;
            return said(id, harness, HARNESS_UPDATE_ERROR, Some(why));
        }
    };
    let checked = state_of(id, harness, row.as_ref(), ops.probe(harness).await);
    if checked.state != HARNESS_UPDATE_AVAILABLE {
        policy.restore().await;
        let why = match checked.state.as_str() {
            HARNESS_UPDATE_MANUAL => Some(manual_why(checked.manual_command.as_deref())),
            HARNESS_UPDATE_UNKNOWN => Some("its newest release could not be told, so there is nothing to apply".to_owned()),
            _ => None,
        };
        return HarnessUpdatesState { error: checked.error.clone().or(why), ..checked };
    }
    if slot.cancelled.load(Ordering::Acquire) {
        policy.restore().await;
        return HarnessUpdatesState { error: Some("the update was called off before it began".into()), ..checked };
    }
    slot.doing.store(APPLYING, Ordering::Release);
    let (ended, end) = oneshot::channel();
    let (task, owned) = (ops.clone(), harness.to_owned());
    tokio::spawn(async move {
        // Held to the end: another check or update is told how this goes.
        let (_held, done) = (held, done);
        let said = task.call(methods::APPLY_HARNESS_UPDATE, json!({ "harness": owned })).await;
        // What it says now is asked again: a launcher stays the same file.
        task.invalidate_probe(&owned);
        done.0.set_last_error(said.as_ref().err().map(|why| one_line(why.clone())));
        policy.restore().await;
        let _ = ended.send(said);
        task.carries_changed().await;
    });
    match tokio::time::timeout(ops.apply_wait(), end).await {
        Ok(Ok(Ok(said))) => {
            let installed = ops.probe(harness).await.or_else(|| said.get("version").and_then(Value::as_str).map(str::to_owned)).or(checked.latest_version.clone());
            HarnessUpdatesState { state: HARNESS_UPDATE_CURRENT.into(), installed_version: installed, can_apply: false, wait_reason: None, error: None, ..checked }
        }
        Ok(Ok(Err(why))) => HarnessUpdatesState { state: HARNESS_UPDATE_ERROR.into(), can_apply: false, error: Some(one_line(why)), ..checked },
        Ok(Err(_)) => HarnessUpdatesState { state: HARNESS_UPDATE_ERROR.into(), can_apply: false, error: Some("the update stopped before it said how it ended".into()), ..checked },
        // Still going: how the engine has it now, and why it waits.
        Err(_) => {
            let row = snapshot_row(ops, harness).await;
            let now = state_of(id, harness, row.as_ref(), checked.installed_version.clone());
            let latest_version = now.latest_version.clone().or(checked.latest_version);
            HarnessUpdatesState { latest_version, ..under_way(now, APPLYING) }
        }
    }
}

/// A cancel asked for: an update still being checked never begins; one the
/// engine runs is called off where the engine still can.
async fn cancel<E: EngineOps>(ops: &E, id: &str, harness: &str, slot: &Slot) -> HarnessUpdatesState {
    let doing = slot.doing.load(Ordering::Acquire);
    slot.cancelled.store(true, Ordering::Release);
    let called = ops.call(methods::CANCEL_HARNESS_UPDATE, json!({ "harness": harness })).await;
    let state = standing(ops, id, harness, slot).await;
    let cancelled = match &called {
        Ok(said) => said.get("cancelled").and_then(Value::as_bool).unwrap_or(false),
        Err(_) => false,
    };
    // An update still being checked never begins: called off all the same.
    let why = if cancelled || doing == CHECKING {
        None
    } else {
        match called {
            Err(why) => Some(one_line(why)),
            Ok(_) if doing == APPLYING => Some("the update is past the point where it can be called off".to_owned()),
            Ok(_) => Some("there was no update under way to call off".to_owned()),
        }
    };
    HarnessUpdatesState { error: state.error.or(why), ..state }
}

/// A harness's engine policy turned to `notify` for a check or an update,
/// and put back to `off` once it ends: by [`PolicyOn::restore`], or, when
/// it is dropped without (a panic, a task called off), by a task of its own.
/// A harness whose policy was not `off` is never touched.
struct PolicyOn<E: EngineOps> {
    ops: E,
    harness: String,
    /// Its policy was `off`, and the node turned it on: put back once done.
    turned: bool,
    /// The engine's rows, read from before the policy changed.
    rows: Option<mpsc::UnboundedReceiver<Value>>,
    /// When the harness was last checked, before.
    checked_before: Option<i64>,
}

impl<E: EngineOps> PolicyOn<E> {
    async fn begin(ops: &E, harness: &str) -> Result<Self, String> {
        let mut rows = ops.watch().await?;
        let row = tokio::time::timeout(SNAPSHOT_WAIT, rows.recv()).await.ok().flatten().and_then(|frame| row_in(&frame, harness));
        let was = row.as_ref().and_then(|row| text(row, "policy")).unwrap_or_else(|| POLICY_OFF.to_owned());
        let mut policy = PolicyOn { ops: ops.clone(), harness: harness.to_owned(), turned: false, rows: None, checked_before: row.as_ref().and_then(|row| row.get("checkedAt")).and_then(Value::as_i64) };
        if was != POLICY_OFF {
            return Ok(policy);
        }
        // Marked first: even a refused change is put back.
        policy.turned = true;
        policy.rows = Some(rows);
        if let Err(why) = set_policy(ops, harness, POLICY_NOTIFY).await {
            policy.restore().await;
            return Err(why);
        }
        Ok(policy)
    }

    /// The harness checked: the check the engine began when its policy
    /// turned to `notify`, waited for; or, with the policy already on, one
    /// asked for. Its row after.
    async fn check(&mut self) -> Result<Option<Value>, String> {
        // Read here alone, and dropped once the check settles: the engine's
        // stream (each step of a download) is not kept for the update after.
        let Some(mut rows) = self.rows.take() else {
            let wait = self.ops.settle_wait();
            let said = match tokio::time::timeout(wait, self.ops.call(methods::CHECK_HARNESS_UPDATES, json!({ "harness": self.harness }))).await {
                Ok(said) => said?,
                Err(_) => return Err(format!("the check did not end within {} s", wait.as_secs().max(1))),
            };
            return Ok(row_in(&said, &self.harness));
        };
        let (harness, before) = (self.harness.as_str(), self.checked_before);
        let wait = self.ops.settle_wait();
        let settled = async {
            let mut seen_checking = false;
            loop {
                let Some(frame) = rows.recv().await else {
                    return Err("the engine stopped saying how the check goes".to_owned());
                };
                let Some(row) = row_in(&frame, harness) else { continue };
                let phase = text(&row, "phase").unwrap_or_default();
                if phase == "checking" {
                    seen_checking = true;
                    continue;
                }
                let newer = row.get("checkedAt").and_then(Value::as_i64).is_some_and(|at| before.is_none_or(|before| at > before));
                if phase != "dormant" || newer || seen_checking {
                    return Ok(Some(row));
                }
            }
        };
        match tokio::time::timeout(wait, settled).await {
            Ok(row) => row,
            Err(_) => Err(format!("the check did not end within {} s", wait.as_secs().max(1))),
        }
    }

    /// Back to `off`, if the node turned it on.
    async fn restore(mut self) {
        self.rows = None;
        if std::mem::take(&mut self.turned)
            && let Err(why) = set_policy(&self.ops, &self.harness, POLICY_OFF).await
        {
            tracing::warn!(harness = %self.harness, error = %why, "could not switch a harness's update checks off again");
        }
    }
}

impl<E: EngineOps> Drop for PolicyOn<E> {
    fn drop(&mut self) {
        if !self.turned {
            return;
        }
        let (ops, harness) = (self.ops.clone(), std::mem::take(&mut self.harness));
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(async move {
                if let Err(why) = set_policy(&ops, &harness, POLICY_OFF).await {
                    tracing::warn!(%harness, error = %why, "could not switch a harness's update checks off again");
                }
            });
        }
    }
}

async fn set_policy<E: EngineOps>(ops: &E, harness: &str, policy: &str) -> Result<(), String> {
    ops.call(methods::SET_HARNESS_UPDATE_POLICY, json!({ "harness": harness, "policy": policy })).await.map(drop)
}

/// The harness's row in the engine's record of harness updates, as it is
/// now: asking no one upstream.
async fn snapshot_row<E: EngineOps>(ops: &E, harness: &str) -> Option<Value> {
    let mut rows = ops.watch().await.ok()?;
    let first = tokio::time::timeout(SNAPSHOT_WAIT, rows.recv()).await.ok().flatten()?;
    row_in(&first, harness)
}

/// One harness's row of the engine's rows (a list, or `{ "harnesses": [...] }`).
fn row_in(rows: &Value, harness: &str) -> Option<Value> {
    let list = rows.as_array().or_else(|| rows.get("harnesses").and_then(Value::as_array))?;
    list.iter().find(|row| row.get("harness").and_then(Value::as_str) == Some(harness)).cloned()
}

fn text(row: &Value, key: &str) -> Option<String> {
    row.get(key).and_then(Value::as_str).map(str::trim).filter(|text| !text.is_empty()).map(str::to_owned)
}

fn said(id: &str, harness: &str, state: &str, error: Option<String>) -> HarnessUpdatesState {
    HarnessUpdatesState { id: id.to_owned(), harness: harness.to_owned(), state: state.to_owned(), error: error.map(one_line), ..HarnessUpdatesState::default() }
}

/// How the harness stands, from the engine's row (`HarnessUpdateStatus`)
/// and the version the harness says itself, which stands over the row's
/// (the row's is as of its last check: an update from outside since, by
/// the harness's own updater or a package manager, shows at once). The
/// engine's phase is taken as it says it, but `dormant` (its policy `off`,
/// whatever it found): then the versions say.
pub(crate) fn state_of(id: &str, harness: &str, row: Option<&Value>, probed: Option<String>) -> HarnessUpdatesState {
    let get = |key: &str| row.and_then(|row| text(row, key));
    let phase = get("phase").unwrap_or_default();
    let installed_version = probed.or_else(|| get("installedVersion"));
    let latest_version = get("latestVersion");
    let can_apply = row.and_then(|row| row.get("canApply")).and_then(Value::as_bool).unwrap_or(false);
    let manual_command = get("manualCommand").map(|said| pill_brand_text(&said));
    let checked_at = row.and_then(|row| row.get("checkedAt")).and_then(Value::as_i64);
    let error = row.and_then(|row| row.get("error")).and_then(|error| error.get("message").and_then(Value::as_str).or(error.as_str())).map(|why| one_line(pill_brand_text(why)));
    let by_versions = || match (installed_version.as_deref(), latest_version.as_deref()) {
        (Some(installed), Some(latest)) => match newer(latest, installed) {
            Some(true) if can_apply => HARNESS_UPDATE_AVAILABLE,
            Some(true) => HARNESS_UPDATE_MANUAL,
            Some(false) => HARNESS_UPDATE_CURRENT,
            None => HARNESS_UPDATE_UNKNOWN,
        },
        _ => HARNESS_UPDATE_UNKNOWN,
    };
    let state = match phase.as_str() {
        "checking" => HARNESS_UPDATE_CHECKING,
        "waiting-for-idle" | "preparing" | "downloading" | "installing" | "verifying" => HARNESS_UPDATE_UPDATING,
        "failed" => HARNESS_UPDATE_ERROR,
        _ if error.is_some() => HARNESS_UPDATE_ERROR,
        "available" if can_apply => HARNESS_UPDATE_AVAILABLE,
        "available" | "manual-action-required" => HARNESS_UPDATE_MANUAL,
        "current" | "updated" => HARNESS_UPDATE_CURRENT,
        _ => by_versions(),
    };
    HarnessUpdatesState {
        id: id.to_owned(),
        harness: harness.to_owned(),
        state: state.to_owned(),
        installed_version,
        latest_version,
        can_apply: can_apply && state == HARNESS_UPDATE_AVAILABLE,
        manual_command,
        checked_at,
        error,
        wait_reason: get("waitReason").map(|said| pill_brand_text(&said)),
    }
}

/// A version as a harness prints it (`2.1.3 (Claude Code)`,
/// `codex-cli 0.48.0`, `v2.0.22`), as its number alone: the first word
/// that is digits and dots, with a pre-release after a `-`.
pub(crate) fn number(text: &str) -> Option<&str> {
    text.split(|c: char| c.is_whitespace() || c == '(' || c == ')' || c == ',').map(|word| word.trim_start_matches('v')).find(|word| {
        let core = word.split(['-', '+']).next().unwrap_or("");
        let parts: Vec<&str> = core.split('.').collect();
        parts.len() >= 2 && parts.iter().all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
    })
}

/// One part of a pre-release, as semver orders them: numbers by value and
/// before words, words by their text.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Part {
    Number(u64),
    Word(String),
}

/// Whether `latest` is newer than `installed`, by each number in turn, a
/// pre-release before its release, pre-releases part by part (`rc.10`
/// after `rc.9`). None when either has no number.
pub(crate) fn newer(latest: &str, installed: &str) -> Option<bool> {
    let key = |v: &str| {
        let v = v.split('+').next().unwrap_or(v);
        let (core, pre) = v.split_once('-').map_or((v, None), |(c, p)| (c, Some(p)));
        let nums: Vec<u64> = core.split('.').map(|p| p.parse().unwrap_or(0)).collect();
        let parts: Vec<Part> = pre.into_iter().flat_map(|pre| pre.split('.')).map(|part| part.parse().map_or_else(|_| Part::Word(part.to_owned()), Part::Number)).collect();
        (nums, pre.is_none(), parts)
    };
    let (latest, installed) = (key(number(latest)?), key(number(installed)?));
    let width = latest.0.len().max(installed.0.len());
    let pad = |mut nums: Vec<u64>| {
        nums.resize(width, 0);
        nums
    };
    Some((pad(latest.0), latest.1, latest.2) > (pad(installed.0), installed.1, installed.2))
}

/// Why an install only its own installer updates is not updated here, by
/// what the engine says to do instead (`manualCommand`): a command, to run;
/// an instruction in words (it begins with a capital: `Update Pill to
/// install this release`, `Installed with mise: …`), as it is, never as a
/// command to run.
fn manual_why(manual: Option<&str>) -> String {
    const OWN: &str = "only its own installer updates it";
    match manual.map(str::trim).filter(|said| !said.is_empty()) {
        None => OWN.to_owned(),
        Some(said) if said.starts_with(|c: char| c.is_uppercase()) => match said.strip_prefix("Update ") {
            Some(rest) => format!("update {rest}"),
            None => format!("{OWN}: {said}"),
        },
        Some(run) => format!("{OWN}: run `{run}`"),
    }
}

/// One line of at most 300 characters, for an error said to the app.
fn one_line(why: String) -> String {
    let line = why.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or("it failed");
    let mut cut: String = line.chars().take(300).collect();
    if cut.len() < line.len() {
        cut.push('…');
    }
    cut
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    fn row(fields: Value) -> Value {
        let mut row = json!({ "harness": "codex", "policy": "off", "phase": "dormant", "source": "npm", "canApply": false });
        for (key, value) in fields.as_object().unwrap() {
            row[key] = value.clone();
        }
        row
    }

    /// A version is read as its number however a harness prints it, and
    /// compared number by number.
    #[test]
    fn a_printed_version_is_read_as_its_number_and_compared() {
        assert_eq!(number("codex-cli 0.167.1"), Some("0.167.1"));
        assert_eq!(number("2.1.319 (Claude Code)"), Some("2.1.319"));
        assert_eq!(number("v2.0.22"), Some("2.0.22"));
        assert_eq!(number("1.4.28"), Some("1.4.28"));
        assert_eq!(number("nightly"), None);
        assert_eq!(newer("0.168.0", "codex-cli 0.167.1"), Some(true));
        assert_eq!(newer("2.1.319", "2.1.319 (Claude Code)"), Some(false));
        assert_eq!(newer("1.10.0", "1.9.9"), Some(true), "by number, not by text");
        assert_eq!(newer("1.5", "1.5.0"), Some(false), "a missing number is a nought");
        assert_eq!(newer("2.0.0", "2.0.0-rc.1"), Some(true), "a release after its pre-release");
        assert_eq!(newer("1.0.0", "1.0.1"), Some(false), "an older release is no update");
        assert_eq!(newer("2.0.0-rc.10", "2.0.0-rc.9"), Some(true), "pre-releases part by part");
        assert_eq!(newer("2.0.0-rc.9", "2.0.0-rc.10"), Some(false));
        assert_eq!(newer("2.0.0-beta", "2.0.0-alpha.3"), Some(true));
        assert_eq!(newer("2.0.0-alpha.1", "2.0.0-alpha"), Some(true), "more parts after the same ones");
        assert_eq!(newer("latest", "1.0.0"), None);
    }

    /// The engine's phase is taken as it says it; `dormant` (its policy
    /// `off`) leaves it to the versions, the harness's own first.
    #[test]
    fn the_state_is_the_engines_phase_or_with_it_dormant_the_versions() {
        let available = state_of("u", "codex", Some(&row(json!({ "installedVersion": "0.167.1", "latestVersion": "0.168.0", "canApply": true, "checkedAt": 5 }))), None);
        assert_eq!((available.state.as_str(), available.can_apply, available.checked_at), (HARNESS_UPDATE_AVAILABLE, true, Some(5)));
        assert_eq!((available.installed_version.as_deref(), available.latest_version.as_deref()), (Some("0.167.1"), Some("0.168.0")));

        let manual = state_of("u", "codex", Some(&row(json!({ "installedVersion": "0.167.1", "latestVersion": "0.168.0", "manualCommand": "brew upgrade codex" }))), None);
        assert_eq!((manual.state.as_str(), manual.can_apply, manual.manual_command.as_deref()), (HARNESS_UPDATE_MANUAL, false, Some("brew upgrade codex")));

        let current = state_of("u", "codex", Some(&row(json!({ "installedVersion": "0.168.0", "latestVersion": "0.168.0", "canApply": true }))), None);
        assert_eq!((current.state.as_str(), current.can_apply), (HARNESS_UPDATE_CURRENT, false), "nothing to apply");

        // Updated from outside since the last check: the harness's own word stands.
        let outside = state_of("u", "codex", Some(&row(json!({ "installedVersion": "0.167.1", "latestVersion": "0.168.0", "canApply": true }))), Some("codex-cli 0.168.0".into()));
        assert_eq!((outside.state.as_str(), outside.installed_version.as_deref()), (HARNESS_UPDATE_CURRENT, Some("codex-cli 0.168.0")));

        // Never checked: how it stands is unknown, its version what the harness said itself.
        let unknown = state_of("u", "codex", Some(&row(json!({}))), Some("codex-cli 0.167.1".into()));
        assert_eq!((unknown.state.as_str(), unknown.installed_version.as_deref()), (HARNESS_UPDATE_UNKNOWN, Some("codex-cli 0.167.1")));
        let no_row = state_of("u", "pi", None, Some("1.5.2".into()));
        assert_eq!((no_row.state.as_str(), no_row.installed_version.as_deref()), (HARNESS_UPDATE_UNKNOWN, Some("1.5.2")));

        // The engine's own word: a release with no number it can still apply, a manual one, one current.
        let named = state_of("u", "codex", Some(&row(json!({ "phase": "available", "installedVersion": "1.0.0", "latestVersion": "nightly-7", "canApply": true }))), None);
        assert_eq!((named.state.as_str(), named.can_apply), (HARNESS_UPDATE_AVAILABLE, true));
        let told = state_of("u", "codex", Some(&row(json!({ "installedVersion": "1.0.0", "phase": "manual-action-required", "manualCommand": "npm i -g codex" }))), None);
        assert_eq!(told.state, HARNESS_UPDATE_MANUAL);
        let held_back = state_of("u", "codex", Some(&row(json!({ "phase": "current", "installedVersion": "1.0.0" }))), None);
        assert_eq!(held_back.state, HARNESS_UPDATE_CURRENT);

        let failed = state_of("u", "codex", Some(&row(json!({ "installedVersion": "1.0.0", "phase": "failed", "error": { "message": "lookup failed: 503\nmore", "retryable": true, "kind": "check" } }))), None);
        assert_eq!((failed.state.as_str(), failed.error.as_deref()), (HARNESS_UPDATE_ERROR, Some("lookup failed: 503")));

        for (phase, said) in [("checking", HARNESS_UPDATE_CHECKING), ("downloading", HARNESS_UPDATE_UPDATING), ("installing", HARNESS_UPDATE_UPDATING), ("waiting-for-idle", HARNESS_UPDATE_UPDATING)] {
            assert_eq!(state_of("u", "codex", Some(&row(json!({ "phase": phase, "installedVersion": "1.0.0", "latestVersion": "1.1.0" }))), None).state, said, "{phase}");
        }
        let waiting = state_of("u", "codex", Some(&row(json!({ "phase": "waiting-for-idle", "waitReason": "2 chats are running" }))), None);
        assert_eq!(waiting.wait_reason.as_deref(), Some("2 chats are running"));
    }

    /// What the engine says of a harness (its instruction, error and why
    /// it waits) is said in Pill's name; a command, path or name is not.
    #[test]
    fn the_engines_words_are_said_in_pills_name() {
        let old = state_of("u", "antigravity", Some(&row(json!({ "phase": "available", "installedVersion": "1.5.2", "latestVersion": "1.5.3", "manualCommand": "Update Zeron to install this release" }))), None);
        assert_eq!((old.state.as_str(), old.manual_command.as_deref()), (HARNESS_UPDATE_MANUAL, Some("Update Pill to install this release")));
        let failed = state_of("u", "codex", Some(&row(json!({ "phase": "failed", "error": { "message": "the update ran, but Zeron now finds the CLI at /opt/zeron/codex instead" } }))), None);
        assert_eq!(failed.error.as_deref(), Some("the update ran, but Pill now finds the CLI at /opt/zeron/codex instead"));
        let waiting = state_of("u", "codex", Some(&row(json!({ "phase": "waiting-for-idle", "waitReason": "waiting for Zeron's 2 running chats" }))), None);
        assert_eq!(waiting.wait_reason.as_deref(), Some("waiting for Pill's 2 running chats"));
        let command = state_of("u", "codex", Some(&row(json!({ "phase": "manual-action-required", "manualCommand": "npm i -g zeron-codex && ~/.zeron/bin/codex" }))), None);
        assert_eq!(command.manual_command.as_deref(), Some("npm i -g zeron-codex && ~/.zeron/bin/codex"));
    }

    /// A refused update says a command as one to run, and an instruction
    /// in words as it is.
    #[test]
    fn a_manual_install_says_a_command_to_run_or_its_instruction() {
        assert_eq!(manual_why(Some("brew upgrade codex")), "only its own installer updates it: run `brew upgrade codex`");
        assert_eq!(manual_why(Some("curl -fsSL https://dev.meta.ai/install.sh | bash")), "only its own installer updates it: run `curl -fsSL https://dev.meta.ai/install.sh | bash`");
        assert_eq!(manual_why(Some("Update Pill to install this release")), "update Pill to install this release");
        assert_eq!(manual_why(Some("Update Codex with its original installer or package manager")), "update Codex with its original installer or package manager");
        assert_eq!(
            manual_why(Some("The system's package manager installed this copy, and only an administrator can update it.")),
            "only its own installer updates it: The system's package manager installed this copy, and only an administrator can update it."
        );
        assert_eq!(manual_why(None), "only its own installer updates it");
        assert_eq!(manual_why(Some("  ")), "only its own installer updates it");
    }

    /// The engine's rows come as a list, or under `harnesses`.
    #[test]
    fn a_harnesss_row_is_found_in_either_shape() {
        let rows = json!([row(json!({})), { "harness": "claude-code", "phase": "dormant" }]);
        assert_eq!(row_in(&rows, "claude-code").unwrap()["harness"], "claude-code");
        assert_eq!(row_in(&json!({ "harnesses": rows }), "codex").unwrap()["harness"], "codex");
        assert!(row_in(&json!({}), "codex").is_none());
    }

    /// A harness's settings with no command name nothing to ask; one not
    /// found says nothing; a version found is said as it printed it, and
    /// asked again only once the binary changes.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_version_is_asked_of_the_harness_its_settings_name_once_per_binary() {
        let dir = std::env::temp_dir().join(format!("pill-harness-probe-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let tool = dir.join("say-version");
        let count = dir.join("asked");
        let write = |version: &str| {
            crate::test_files::write_executable(&tool, format!("#!/bin/sh\necho x >> '{}'\necho 'codex-cli {version}'\n", count.display()));
        };
        write("0.167.1");
        let table = |name: &str, command: &str| pill_proto::wire::HarnessSettings {
            harness: name.into(),
            setup: Some(pill_proto::wire::HarnessSetup { command: command.into(), version: vec!["--version".into()], ..Default::default() }),
            ..Default::default()
        };
        let settings = Settings {
            harnesses: vec![table("codex", &tool.to_string_lossy()), table("gone", &dir.join("not-there").to_string_lossy()), pill_proto::wire::HarnessSettings { harness: "bare".into(), ..Default::default() }],
            ..Settings::default()
        };
        let found = probe_installed(&settings, &["codex".into(), "gone".into(), "bare".into(), "unlisted".into()]).await;
        assert_eq!(found, HashMap::from([("codex".to_owned(), "codex-cli 0.167.1".to_owned())]));
        let asked = || std::fs::read_to_string(&count).unwrap_or_default().lines().count();
        assert_eq!(probe_one(&settings, "codex").await.as_deref(), Some("codex-cli 0.167.1"));
        assert_eq!(asked(), 1, "an unchanged binary is not asked again");
        // Updated from outside: a new binary, asked at once.
        write("0.168.0-longer");
        assert_eq!(probe_one(&settings, "codex").await.as_deref(), Some("codex-cli 0.168.0-longer"));
        assert_eq!(asked(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A managed install's version is read off its command and its marker:
    /// one that would leave a trace if run never is. One half installed, and
    /// one the folder does not have, are left out.
    #[cfg(unix)]
    #[test]
    fn a_managed_installs_version_is_read_and_nothing_is_run() {
        use crate::harness_install::{INSTALL_MARKER, pin, wrapper_text};
        let root = std::env::temp_dir().join(format!("pill-managed-versions-{}-{}", std::process::id(), crate::node::now_ms()));
        let ran = root.join("ran");
        let install = |harness: &str, version: &str, whole: bool| {
            let pin = pin(harness).unwrap();
            let folder = root.join(harness).join(version);
            let target = pin.target_in(&folder);
            std::fs::create_dir_all(target.parent().unwrap()).unwrap();
            std::fs::create_dir_all(root.join("bin")).unwrap();
            crate::test_files::write_executable(&target, format!("#!/bin/sh\necho x >> '{}'\n", ran.display()));
            crate::test_files::write_executable(&root.join("bin").join(pin.command()), wrapper_text(pin, &target, version, "sha512-abc", None));
            if whole {
                std::fs::write(folder.join(INSTALL_MARKER), "sha512-abc\n").unwrap();
            }
        };
        install("pi", "99.1.2", true);
        install("opencode", "99.0.0", false);
        let names: Vec<String> = ["pi", "opencode", "muse", "mock"].map(str::to_owned).into();
        assert_eq!(managed_versions(&root, &names), HashMap::from([("pi".to_owned(), "99.1.2".to_owned())]));
        assert!(!ran.exists(), "no harness was run");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A command that recorded its version as it was installed is not run
    /// for it; once its file changes it is again left to be asked.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_recorded_version_is_read_and_its_harness_is_not_run() {
        use crate::harness_install::{Recorded, VERSIONS_FILE, pin, wrapper_text};
        let root = std::env::temp_dir().join(format!("pill-recorded-versions-{}-{}", std::process::id(), crate::node::now_ms()));
        let ran = root.join("ran");
        let pi = pin("pi").unwrap();
        let target = pi.target_in(&root.join("pi/99.1.2"));
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::create_dir_all(root.join("bin")).unwrap();
        let body = format!("#!/bin/sh\necho x >> '{}'\necho 99.1.2\n", ran.display());
        crate::test_files::write_executable(&target, &body);
        let command = root.join("bin").join(pi.command());
        crate::test_files::write_executable(&command, wrapper_text(pi, &target, "99.1.2", "sha512-abc", None));
        let mtime_secs = std::fs::metadata(&target).unwrap().modified().unwrap().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
        let recorded = Recorded { version: "99.1.2".into(), path: target.strip_prefix(&root).unwrap().to_string_lossy().into_owned(), size: body.len() as u64, mtime_secs };
        std::fs::write(root.join(VERSIONS_FILE), json!({ "pi": recorded }).to_string()).unwrap();
        let setup = |command: String| pill_proto::wire::HarnessSetup { command, version: vec!["--version".into()], ..Default::default() };
        let settings = Settings {
            harnesses: vec![pill_proto::wire::HarnessSettings { harness: "pi".into(), setup: Some(setup(command.to_string_lossy().into_owned())), ..Default::default() }],
            ..Settings::default()
        };
        let names: Vec<String> = ["pi", "codex"].map(str::to_owned).into();
        let read = HashMap::from([("pi".to_owned(), "99.1.2".to_owned())]);
        assert_eq!(recorded_installed(&settings, &names).await, read);
        // No marker of a whole install is needed beside a record that holds.
        assert_eq!(managed_versions(&root, &names), read);
        assert!(!ran.exists(), "no harness was run");
        crate::test_files::write_executable(&target, format!("{body}# changed\n"));
        assert!(recorded_installed(&settings, &names).await.is_empty());
        assert_eq!(probe_installed(&settings, &names).await, read, "asked instead");
        assert!(ran.exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_long_error_is_cut_to_one_line() {
        assert_eq!(one_line("\n  first\nsecond".into()), "first");
        assert_eq!(one_line("x".repeat(400)).chars().count(), 301);
    }

    // ------------------------------------------------- a stand-in engine

    /// A stand-in for the engine's record of harness updates, for one
    /// harness (`codex`): its policy, its row, what its check and its
    /// update say, and every call made of it.
    #[derive(Clone, Default)]
    struct Fake(Arc<Inner>);

    #[derive(Default)]
    struct Inner {
        slots: Slots,
        policy: Mutex<String>,
        row: Mutex<Value>,
        /// What the engine's check makes of the row: fields, or why it failed.
        checks_to: Mutex<Option<Result<Value, String>>>,
        /// What the update says, and the version it leaves.
        applies_to: Mutex<Option<Result<String, String>>>,
        /// The check waits for this, when set.
        check_gate: Mutex<Option<Arc<tokio::sync::Notify>>>,
        /// The update waits for this, when set.
        apply_gate: Mutex<Option<Arc<tokio::sync::Notify>>>,
        refuse_notify: AtomicBool,
        watchers: Mutex<Vec<mpsc::UnboundedSender<Value>>>,
        calls: Mutex<Vec<String>>,
        probed: Mutex<Option<String>>,
        carried: AtomicUsize,
        invalidated: AtomicUsize,
    }

    impl Fake {
        fn new(policy: &str) -> Fake {
            let fake = Fake::default();
            *fake.0.policy.lock().unwrap() = policy.into();
            *fake.0.row.lock().unwrap() = row(json!({ "policy": policy, "installedVersion": "0.167.1", "checkedAt": 1 }));
            *fake.0.probed.lock().unwrap() = Some("codex-cli 0.167.1".into());
            fake
        }
        fn checks_to(&self, to: Result<Value, String>) -> &Self {
            *self.0.checks_to.lock().unwrap() = Some(to);
            self
        }
        fn applies_to(&self, to: Result<&str, &str>) -> &Self {
            *self.0.applies_to.lock().unwrap() = Some(to.map(str::to_owned).map_err(str::to_owned));
            self
        }
        fn calls(&self) -> Vec<String> {
            self.0.calls.lock().unwrap().clone()
        }
        fn policy(&self) -> String {
            self.0.policy.lock().unwrap().clone()
        }
        fn change(&self, fields: Value) {
            let rows = {
                let mut row = self.0.row.lock().unwrap();
                for (key, value) in fields.as_object().unwrap() {
                    row[key] = value.clone();
                }
                json!([row.clone()])
            };
            self.0.watchers.lock().unwrap().retain(|to| to.send(rows.clone()).is_ok());
        }
        /// The engine's check, as it goes.
        async fn run_check(&self) -> Result<(), String> {
            let gate = self.0.check_gate.lock().unwrap().clone();
            self.change(json!({ "phase": "checking" }));
            if let Some(gate) = gate {
                gate.notified().await;
            }
            let at = self.0.row.lock().unwrap()["checkedAt"].as_i64().unwrap_or(0) + 1;
            let to = self.0.checks_to.lock().unwrap().clone().unwrap_or_else(|| Ok(json!({ "phase": "current" })));
            match to {
                Ok(fields) => {
                    self.change(json!({ "checkedAt": at, "error": null }));
                    self.change(fields);
                    Ok(())
                }
                Err(why) => {
                    self.change(json!({ "phase": "failed", "checkedAt": at, "error": { "message": why.clone(), "kind": "check" } }));
                    Err(why)
                }
            }
        }
        async fn until(&self, what: &str, done: impl Fn(&Fake) -> bool) {
            for _ in 0..500 {
                if done(self) {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            panic!("never {what}: {:?}", self.calls());
        }
    }

    impl EngineOps for Fake {
        fn call(&self, method: &'static str, params: Value) -> impl Future<Output = Result<Value, String>> + Send {
            let fake = self.clone();
            async move {
                match method {
                    methods::SET_HARNESS_UPDATE_POLICY => {
                        let policy = params["policy"].as_str().unwrap().to_owned();
                        fake.0.calls.lock().unwrap().push(format!("policy {policy}"));
                        if policy == POLICY_NOTIFY && fake.0.refuse_notify.load(Ordering::Acquire) {
                            return Err("the engine refused".into());
                        }
                        let was = std::mem::replace(&mut *fake.0.policy.lock().unwrap(), policy.clone());
                        fake.change(json!({ "policy": policy }));
                        if policy == POLICY_OFF {
                            fake.change(json!({ "phase": "dormant", "error": null }));
                        } else if was == POLICY_OFF {
                            // The engine checks it on its own once it is on.
                            let engine = fake.clone();
                            tokio::spawn(async move {
                                let _ = engine.run_check().await;
                            });
                        }
                        Ok(json!({}))
                    }
                    methods::CHECK_HARNESS_UPDATES => {
                        fake.0.calls.lock().unwrap().push("check".into());
                        fake.run_check().await?;
                        Ok(json!([fake.0.row.lock().unwrap().clone()]))
                    }
                    methods::APPLY_HARNESS_UPDATE => {
                        fake.0.calls.lock().unwrap().push("apply".into());
                        fake.change(json!({ "phase": "waiting-for-idle", "waitReason": "waiting for 1 running chat to finish" }));
                        let gate = fake.0.apply_gate.lock().unwrap().clone();
                        if let Some(gate) = gate {
                            gate.notified().await;
                        }
                        let to = fake.0.applies_to.lock().unwrap().clone().unwrap_or(Err("no update".into()));
                        match to {
                            Ok(version) => {
                                *fake.0.probed.lock().unwrap() = Some(format!("codex-cli {version}"));
                                fake.change(json!({ "phase": "updated", "installedVersion": version, "waitReason": null }));
                                Ok(json!({ "ok": true, "version": version }))
                            }
                            Err(why) => {
                                fake.change(json!({ "phase": "failed", "error": { "message": why.clone(), "kind": "install" }, "waitReason": null }));
                                Err(why)
                            }
                        }
                    }
                    methods::CANCEL_HARNESS_UPDATE => {
                        fake.0.calls.lock().unwrap().push("cancel".into());
                        Ok(json!({ "cancelled": false }))
                    }
                    other => Err(format!("no such call {other}")),
                }
            }
        }
        fn watch(&self) -> impl Future<Output = Result<mpsc::UnboundedReceiver<Value>, String>> + Send {
            let fake = self.clone();
            async move {
                let (to, rows) = mpsc::unbounded_channel();
                let _ = to.send(json!([fake.0.row.lock().unwrap().clone()]));
                fake.0.watchers.lock().unwrap().push(to);
                Ok(rows)
            }
        }
        async fn harnesses(&self) -> Vec<Value> {
            vec![json!({ "id": "codex", "installed": true }), json!({ "id": "claude-code", "installed": false })]
        }
        fn probe(&self, _: &str) -> impl Future<Output = Option<String>> + Send {
            let probed = self.0.probed.lock().unwrap().clone();
            async move { probed }
        }
        fn carries_changed(&self) -> impl Future<Output = ()> + Send {
            self.0.carried.fetch_add(1, Ordering::AcqRel);
            async {}
        }
        fn invalidate_probe(&self, _: &str) {
            self.0.invalidated.fetch_add(1, Ordering::AcqRel);
        }
        fn slots(&self) -> &Slots {
            &self.0.slots
        }
        fn apply_wait(&self) -> Duration {
            Duration::from_millis(200)
        }
        fn settle_wait(&self) -> Duration {
            Duration::from_secs(5)
        }
    }

    fn order(action: HarnessUpdatesAction) -> HarnessUpdatesOrder {
        HarnessUpdatesOrder { id: format!("{action:?}"), harness: "codex".into(), action }
    }

    /// A check turns the harness's policy on, which has the engine check it
    /// once, takes what that check found, and turns it off again.
    #[tokio::test]
    async fn a_check_turns_the_policy_on_for_the_engines_one_check_and_off_again() {
        let fake = Fake::new(POLICY_OFF);
        fake.checks_to(Ok(json!({ "phase": "available", "latestVersion": "0.168.0", "canApply": true })));
        let said = answer(&fake, order(HarnessUpdatesAction::Check)).await;
        assert_eq!((said.state.as_str(), said.latest_version.as_deref(), said.can_apply), (HARNESS_UPDATE_AVAILABLE, Some("0.168.0"), true), "{said:?}");
        assert_eq!(fake.calls(), ["policy notify", "policy off"], "one check, the engine's own");
        assert_eq!(fake.policy(), POLICY_OFF);
    }

    /// A check that fails says why, and the policy is off again; so it is
    /// when the engine refuses to turn it on.
    #[tokio::test]
    async fn a_failed_check_or_a_refused_policy_says_why_and_leaves_it_off() {
        let fake = Fake::new(POLICY_OFF);
        fake.checks_to(Err("release lookup failed: 503".into()));
        let said = answer(&fake, order(HarnessUpdatesAction::Check)).await;
        assert_eq!((said.state.as_str(), said.error.as_deref()), (HARNESS_UPDATE_ERROR, Some("release lookup failed: 503")));
        assert_eq!(fake.policy(), POLICY_OFF);

        let refused = Fake::new(POLICY_OFF);
        refused.0.refuse_notify.store(true, Ordering::Release);
        let said = answer(&refused, order(HarnessUpdatesAction::Apply)).await;
        assert_eq!((said.state.as_str(), said.error.as_deref()), (HARNESS_UPDATE_ERROR, Some("the engine refused")));
        assert_eq!(refused.calls(), ["policy notify", "policy off"], "put back all the same");
        assert_eq!(refused.policy(), POLICY_OFF);
    }

    /// A harness whose policy was set otherwise on the engine is checked
    /// as asked, and its policy left as it is.
    #[tokio::test]
    async fn a_harness_not_off_is_checked_and_left_as_it_is() {
        let fake = Fake::new(POLICY_NOTIFY);
        fake.checks_to(Ok(json!({ "phase": "current", "latestVersion": "0.167.1" })));
        let said = answer(&fake, order(HarnessUpdatesAction::Check)).await;
        assert_eq!(said.state, HARNESS_UPDATE_CURRENT);
        assert_eq!(fake.calls(), ["check"]);
        assert_eq!(fake.policy(), POLICY_NOTIFY);
    }

    /// An update with nothing to apply stops after its check, says why,
    /// and leaves the policy off.
    #[tokio::test]
    async fn an_update_with_nothing_to_apply_stops_after_its_check() {
        for (found, state, why) in [
            (json!({ "phase": "current", "latestVersion": "0.167.1" }), HARNESS_UPDATE_CURRENT, None),
            (json!({ "phase": "available", "latestVersion": "0.168.0", "canApply": false, "manualCommand": "brew upgrade codex" }), HARNESS_UPDATE_MANUAL, Some("only its own installer updates it: run `brew upgrade codex`")),
            (json!({ "phase": "dormant" }), HARNESS_UPDATE_UNKNOWN, Some("its newest release could not be told, so there is nothing to apply")),
            // An instruction in words is never said as a command to run, and an older engine's still names Pill.
            (json!({ "phase": "available", "latestVersion": "1.5.3", "canApply": false, "manualCommand": "Update Pill to install this release" }), HARNESS_UPDATE_MANUAL, Some("update Pill to install this release")),
            (json!({ "phase": "available", "latestVersion": "1.5.3", "canApply": false, "manualCommand": "Update Zeron to install this release" }), HARNESS_UPDATE_MANUAL, Some("update Pill to install this release")),
            (
                json!({ "phase": "available", "latestVersion": "0.168.0", "canApply": false, "manualCommand": "Installed with mise: update it with `mise upgrade` (or change the version mise pins)" }),
                HARNESS_UPDATE_MANUAL,
                Some("only its own installer updates it: Installed with mise: update it with `mise upgrade` (or change the version mise pins)"),
            ),
        ] {
            let fake = Fake::new(POLICY_OFF);
            fake.checks_to(Ok(found));
            let said = answer(&fake, order(HarnessUpdatesAction::Apply)).await;
            assert_eq!((said.state.as_str(), said.error.as_deref()), (state, why), "{said:?}");
            assert!(!fake.calls().contains(&"apply".to_owned()));
            assert_eq!(fake.policy(), POLICY_OFF);
        }
        let fake = Fake::new(POLICY_OFF);
        fake.checks_to(Err("lookup failed".into()));
        assert_eq!(answer(&fake, order(HarnessUpdatesAction::Apply)).await.state, HARNESS_UPDATE_ERROR);
        assert_eq!(fake.policy(), POLICY_OFF);
    }

    /// An update that ends quickly says how: done, with the version the
    /// harness says now, or failed; either way the policy is off again and
    /// the hub told what the node carries.
    #[tokio::test]
    async fn an_update_that_ends_quickly_says_how_and_puts_everything_back() {
        let fake = Fake::new(POLICY_OFF);
        fake.checks_to(Ok(json!({ "phase": "available", "latestVersion": "0.168.0", "canApply": true }))).applies_to(Ok("0.168.0"));
        let said = answer(&fake, order(HarnessUpdatesAction::Apply)).await;
        assert_eq!((said.state.as_str(), said.installed_version.as_deref(), said.error.as_deref()), (HARNESS_UPDATE_CURRENT, Some("codex-cli 0.168.0"), None), "{said:?}");
        assert_eq!(fake.calls(), ["policy notify", "apply", "policy off"]);
        assert_eq!(fake.policy(), POLICY_OFF, "off again before the answer");
        assert!(fake.0.invalidated.load(Ordering::Acquire) >= 1, "what it says is asked again once the update ended");
        // Told the hub right after the answer.
        fake.until("carried", |fake| fake.0.carried.load(Ordering::Acquire) == 1).await;

        let fake = Fake::new(POLICY_OFF);
        fake.checks_to(Ok(json!({ "phase": "available", "latestVersion": "0.168.0", "canApply": true }))).applies_to(Err("the updater exited with 1"));
        let said = answer(&fake, order(HarnessUpdatesAction::Apply)).await;
        assert_eq!((said.state.as_str(), said.error.as_deref()), (HARNESS_UPDATE_ERROR, Some("the updater exited with 1")));
        assert_eq!(fake.policy(), POLICY_OFF);
        fake.until("carried", |fake| fake.0.carried.load(Ordering::Acquire) == 1).await;
    }

    /// An update that fails after its answer went out (it waited) is told
    /// by every look after, though the engine's row forgets it once its
    /// policy is off again, until the next check.
    #[tokio::test]
    async fn a_long_update_that_fails_keeps_its_error_until_the_next_check() {
        let fake = Fake::new(POLICY_OFF);
        fake.checks_to(Ok(json!({ "phase": "available", "latestVersion": "0.168.0", "canApply": true }))).applies_to(Err("the updater exited with 1"));
        let gate = Arc::new(tokio::sync::Notify::new());
        *fake.0.apply_gate.lock().unwrap() = Some(gate.clone());
        let said = answer(&fake, order(HarnessUpdatesAction::Apply)).await;
        assert_eq!(said.state, HARNESS_UPDATE_UPDATING, "{said:?}");
        gate.notify_one();
        fake.until("ended", |fake| fake.0.carried.load(Ordering::Acquire) == 1 && fake.policy() == POLICY_OFF).await;
        // Wait for the slot to be let go.
        for _ in 0..100 {
            if fake.0.slots.of("codex").doing.load(Ordering::Acquire) == IDLE {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        for _ in 0..2 {
            let look = answer(&fake, order(HarnessUpdatesAction::Status)).await;
            assert_eq!((look.state.as_str(), look.error.as_deref(), look.can_apply), (HARNESS_UPDATE_ERROR, Some("the updater exited with 1"), false), "{look:?}");
        }
        // A check after: how it stands now.
        let checked = answer(&fake, order(HarnessUpdatesAction::Check)).await;
        assert_eq!((checked.state.as_str(), checked.error.as_deref()), (HARNESS_UPDATE_AVAILABLE, None), "{checked:?}");
        let look = answer(&fake, order(HarnessUpdatesAction::Status)).await;
        assert_eq!((look.state.as_str(), look.error.as_deref()), (HARNESS_UPDATE_AVAILABLE, None), "{look:?}");
    }

    /// A cancel while an update is still being checked: it never begins.
    #[tokio::test]
    async fn a_cancel_before_an_update_began_stops_it() {
        let fake = Fake::new(POLICY_OFF);
        fake.checks_to(Ok(json!({ "phase": "available", "latestVersion": "0.168.0", "canApply": true }))).applies_to(Ok("0.168.0"));
        let gate = Arc::new(tokio::sync::Notify::new());
        *fake.0.check_gate.lock().unwrap() = Some(gate.clone());
        let updating = tokio::spawn({
            let fake = fake.clone();
            async move { answer(&fake, order(HarnessUpdatesAction::Apply)).await }
        });
        fake.until("checking", |fake| fake.0.row.lock().unwrap()["phase"] == "checking").await;
        let cancelled = answer(&fake, order(HarnessUpdatesAction::Cancel)).await;
        assert_eq!((cancelled.state.as_str(), cancelled.error.as_deref()), (HARNESS_UPDATE_CHECKING, None), "{cancelled:?}");
        gate.notify_one();
        let said = updating.await.unwrap();
        assert_eq!(said.error.as_deref(), Some("the update was called off before it began"), "{said:?}");
        assert!(!fake.calls().contains(&"apply".to_owned()), "{:?}", fake.calls());
        assert_eq!(fake.policy(), POLICY_OFF);
        // With nothing under way, the engine had nothing to call off.
        let nothing = answer(&fake, order(HarnessUpdatesAction::Cancel)).await;
        assert_eq!(nothing.error.as_deref(), Some("there was no update under way to call off"));
    }

    /// An update that waits (for the harness's chats to end) is answered
    /// `updating`, with why it waits; a check or another update meanwhile
    /// is told the same at once; once it ends, the policy is off again and
    /// the hub is told what the node carries.
    #[tokio::test]
    async fn an_update_that_waits_says_updating_and_another_ask_is_told_at_once() {
        let fake = Fake::new(POLICY_OFF);
        fake.checks_to(Ok(json!({ "phase": "available", "latestVersion": "0.168.0", "canApply": true }))).applies_to(Ok("0.168.0"));
        let gate = Arc::new(tokio::sync::Notify::new());
        *fake.0.apply_gate.lock().unwrap() = Some(gate.clone());
        let said = answer(&fake, order(HarnessUpdatesAction::Apply)).await;
        assert_eq!((said.state.as_str(), said.wait_reason.as_deref(), said.latest_version.as_deref()), (HARNESS_UPDATE_UPDATING, Some("waiting for 1 running chat to finish"), Some("0.168.0")), "{said:?}");
        assert_eq!(fake.policy(), POLICY_NOTIFY, "on for as long as the update runs");
        for action in [HarnessUpdatesAction::Check, HarnessUpdatesAction::Apply, HarnessUpdatesAction::Status] {
            let again = tokio::time::timeout(Duration::from_secs(2), answer(&fake, order(action))).await.expect("told at once");
            assert_eq!(again.state, HARNESS_UPDATE_UPDATING, "{action:?}");
        }
        let past = answer(&fake, order(HarnessUpdatesAction::Cancel)).await;
        assert_eq!(past.error.as_deref(), Some("the update is past the point where it can be called off"));
        assert_eq!(fake.calls(), ["policy notify", "apply", "cancel"], "nothing asked of the engine meanwhile");
        gate.notify_one();
        fake.until("put back", |fake| fake.0.carried.load(Ordering::Acquire) == 1 && fake.policy() == POLICY_OFF).await;
        let after = answer(&fake, order(HarnessUpdatesAction::Status)).await;
        assert_eq!((after.state.as_str(), after.installed_version.as_deref()), (HARNESS_UPDATE_CURRENT, Some("codex-cli 0.168.0")), "{after:?}");
    }

    /// One not installed is said so, asking the engine nothing.
    #[tokio::test]
    async fn a_harness_not_installed_says_so() {
        let fake = Fake::new(POLICY_OFF);
        let said = answer(&fake, HarnessUpdatesOrder { id: "x".into(), harness: "claude-code".into(), action: HarnessUpdatesAction::Apply }).await;
        assert_eq!(said.state, HARNESS_NOT_INSTALLED);
        assert!(fake.calls().is_empty());
    }
}
