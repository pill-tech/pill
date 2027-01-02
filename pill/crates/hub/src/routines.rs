//! Routines' programs on nodes, and the record events that set routines off.
//!
//! The record decides; this runs what it decided on the nodes, and tells it
//! what came of it. One task, fed in order: every event the record appends
//! ([`crate::record::Record::subscribe`], beside the runner), each paired
//! node that comes and goes, what nodes' watchers and runs say, and a tick.
//!
//! - **Where a program runs.** A watcher, a gate and a script each say where
//!   (`RoutineRunsOn`), apart from one another and from where the routine's
//!   agent turn runs (`settings.place` / `settings.target`): a node that is
//!   paired, not revoked, running (not paused or off), connected, says it
//!   runs routines' scripts ([`CAP_ROUTINE_SCRIPTS`]), is no provider's
//!   sandbox, and serves the routine's work as its places say (a sealed
//!   compartment's work only where it is named). `node` is that node or
//!   none (it waits; never another); `place` the node of that place while
//!   it is on; `kind` and `project_default` the lowest id among those that
//!   fit, or, for a watcher, the node it already runs on while that still
//!   fits, so a node joining never moves it. A node or place gone, revoked
//!   or that never serves the work is broken for good.
//! - **Secrets.** The names a program is given (`env_keys`) are read from
//!   the hub's keys right before it is sent, never kept or said: only names
//!   any program may have, none the hub keeps for itself, and only secrets
//!   the routine's work may reach (as a thread doing that work would). One
//!   missing or out of reach fails it, by name: it never runs without.
//! - **Watchers.** Every node that runs scripts is told all the watchers it
//!   is to run (`RoutineWatchSync`) whenever that changes, and afresh each
//!   time it connects (it stopped them when it went away). A watcher whose
//!   node goes moves to another that fits, unless pinned. What a node says
//!   of a watcher is taken only from the node it was sent to; its lines are
//!   taken once each, by `(routine, node, instance, seq)`, and only for the
//!   watcher the routine has now (`fingerprint`), and set the routine off
//!   (`hub.routine_trigger_event`). A node that gave up on a crashing one
//!   (`parked`) crashes it in the record at once; one refused for room on
//!   its node is no crash. Turned on or put in test again, it starts afresh
//!   (`restart_nonce`).
//! - **One watcher for all who listen.** On a hub that offers live
//!   subscriptions, an integration's trigger runs once on its node for
//!   everyone who listens to it there with the same parameters
//!   ([`watch_key`]): routines, Views' leases and threads' subscriptions
//!   ([`Fans`]). Shared, it reads no filter of its own: every event comes to
//!   the hub, which reads each listener's ([`Worker::watch_event`]), so no
//!   one's filter has the node note as seen what another waits for. It runs
//!   under a routine's own id wherever one listens, so the routine goes on
//!   from there once the others left, and under one of the hub's making where
//!   none does; each time that changes its node hands over what it kept
//!   ([`Seat`]). A subscription's trouble is its own: while one listens, a
//!   failing trigger is never held against a routine beside it.
//! - **Gates and scripts.** A run the record says is due
//!   (`routine.gate_due`, `routine.script_due`, or one left waiting by a
//!   hub that stopped) is sent to its node with what set it off; its end
//!   goes back to the record (`hub.routine_gate_finished`,
//!   `hub.routine_script_finished`). One with nowhere to run after a short
//!   wait, one its node never answers (past its timeout and a grace), and
//!   one whose node went away and did not say how it ended fail, saying
//!   why. A routine turned off while its program runs has it cancelled.
//! - **Record events.** An `on` routine is set off by the record event it
//!   names when its filter matches: never by an event about a run or a
//!   routine, or made by one (invariant 9; the record checks again, with
//!   its reach, debounce, quiet hours and the rest).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use pill_proto::command::{RoutineGateFinished, RoutineScriptFinished, RoutineTriggerEvent, RoutineWatchStateChanged};
use pill_proto::fleet::NodeUpdateState;
use pill_proto::integrations_exec::{CallsHeld, IntegrationOp, IntegrationResult, NotHeld};
use pill_proto::wire::{
    HubFrame, RoutineScriptCancel, RoutineScriptIntegration, RoutineScriptResultFrame, RoutineScriptRun, RoutineScriptStage, RoutineWatchEventFrame, RoutineWatchSpec,
    IntegrationTriggerRun, RoutineWatchStateFrame, RoutineWatchSync, CAP_ROUTINE_SCRIPTS, INTEGRATION_TRIGGERS_FEATURE, INTEGRATION_TRIGGER_SHARED_FEATURE,
    INTEGRATION_MCP_TRIGGERS_FEATURE, INTEGRATION_TRIGGER_V2_FEATURE, INTEGRATION_TRIGGER_V3_FEATURE,
};
use pill_proto::integration_subscriptions::{IntegrationSubscription, SubscriptionStatus};
use pill_proto::{
    bounded_payload, debounce_or_default, evaluate_gate_result, truncate_utf8, Actor, CapabilityTier, Command, Compartment, CompartmentId, Event, EventKind,
    GateEvaluation, GateMode, IntegrationTriggerWatch, Millis, Node, NodeId, NormalizedTriggerEvent, Place, PlaceState, Project, ProjectId, ProjectReach, ProjectState, Reach, RoutineDoes, RoutineEventFilter,
    RoutineId, RoutineRunsOn, RoutineState, RoutineWatch, RoutineWatchReport, RoutineWhen, RowKind, Run, RunId, RunStage, RunTrigger, Scope,
    ThreadReach, TriggerMatchFilter, ROUTINE_ERROR_MAX, ROUTINE_PAYLOAD_MAX,
};
use sha2::{Digest, Sha256};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;

use crate::clock::Clock;
use crate::connections::{self, Serving};
use crate::files::{IntegrationCallError, ProfileOnNode, StartedThere, Starts};
use crate::integrations::runs_in_hub;
use crate::integrations::subscriptions::{self, HostState, Seat, Standing, Subscriptions, Taken, Told};
use crate::keys::Keys;
use crate::nodes::{NodeNow, Nodes};
use crate::record::Record;
use crate::sidebar_page_bridge::{gate_unnamed, machine_ids_unsaid, A_MACHINE, REMOTE_COMMAND_KEY};

/// How long a due gate or script waits for a node that may run it before
/// its run fails.
pub const DISPATCH_WAIT_MS: Millis = 30_000;
/// The most bytes of an event's detail a routine is given.
const ROUTINE_DETAIL_MAX: usize = 16_384;
/// How long what a subscription's thread could not be told now waits.
const TELL_AGAIN_MS: Millis = 5_000;
/// How long is waited before a machine that could not wipe a removed profile's
/// sign-in is asked again, for a trigger that waits for it.
const WIPE_AGAIN: Duration = Duration::from_secs(30);
/// Said of a trigger that waits for that.
const NOT_WIPED: &str = "a removed profile's sign-in is still on its machine, under this profile's name: it starts once that is cleared";
/// Why a trigger waits whose profile went as it was worked out: it is again as
/// that is told.
const NOT_THERE: &str = "its profile was removed, or moved to another machine";
/// How long past its own timeout a node may take to answer a gate or a
/// script before its run fails.
pub const ANSWER_GRACE_MS: Millis = 30_000;
/// How long after its node went away a run waits to hear how it ended
/// (the node says so once it is back) before it fails.
pub const DISCONNECT_GRACE_MS: Millis = 5_000;
/// The most a program's environment holds in all, names and values.
pub const ENV_MAX: usize = 16_384;
/// How long, after the hub starts (or a node connects soon after), a gate
/// or script a stopped hub left running waits to hear how it ended from
/// the node that ran it, before its run fails. It is never sent again: a
/// script run twice would do what it does twice.
pub const RECOVERY_GRACE_MS: Millis = 10_000;
/// How long after its start the hub keeps giving recovered runs more time
/// as nodes come back.
pub const RECOVERY_WINDOW_MS: Millis = 60_000;

/// What the routines' task is told, in order.
pub(crate) enum Msg {
    Events(Vec<Event>),
    /// A node was welcomed: whichever it is, its connection's `welcomes`
    /// says whether it was told its watchers yet.
    NodeUp,
    NodeDown(NodeId),
    WatchEvent(NodeId, RoutineWatchEventFrame),
    WatchState(NodeId, RoutineWatchStateFrame),
    ScriptResult(NodeId, RoutineScriptResultFrame),
    /// What a removed profile left on a machine under a slug triggers wait to
    /// run as was wiped, or could not be just now.
    ProfileWiped(ProfileOnNode),
    /// Time to look at what waits on time: runs with nowhere to go, runs
    /// past their deadline, runs whose node went away.
    Tick,
    /// A secret was kept, changed or let go (by its name; none: any):
    /// watchers given it are given the new one, or stop, at once.
    SecretsChanged(Option<String>),
    /// Answered once everything before it is dealt with.
    Settle(oneshot::Sender<()>),
    /// A gate's integration call ended, on the node that keeps it.
    PollDone(RunId, PollEnd),
    /// Views' leases changed (opened, closed, rebound, let go): their
    /// refresh watches are worked out again.
    ViewWatchesChanged,
    /// A thread's subscription was made or ended.
    SubscriptionsChanged,
    /// What gathered for a subscription is to be told (its debounce is over,
    /// or it could not be told before).
    SubscriptionDue(String, tokio::time::Instant),
}

/// How a gate's integration call ended: what it printed (scrubbed on its
/// node), or why it failed; where it ran and for how long.
pub(crate) struct PollEnd {
    host: NodeId,
    /// Where the gate's script was placed when the call was planned.
    gate_node: NodeId,
    integration: RoutineScriptIntegration,
    ms: u64,
    result: Result<String, PollFailed>,
}

/// Why a gate's integration call failed, in words. `infra`: it never ran
/// because its machine was away, went away or did not answer, nothing the
/// call or the routine did; such a failure holds nothing against the
/// routine. A machine from before, a refusal, a non-zero exit or a cut
/// answer is the routine's own.
#[derive(Clone, Debug, PartialEq, Eq)]
struct PollFailed {
    why: String,
    infra: bool,
}

impl PollFailed {
    fn own(why: String) -> Self {
        Self { why, infra: false }
    }
}

/// What a gate's integration call printed, kept until its script is sent,
/// with the node that script was placed on when the call was planned.
#[derive(Clone, Debug)]
struct Polled {
    stdout: String,
    gate_node: NodeId,
    integration: RoutineScriptIntegration,
}

/// The hub's side of routines' programs.
pub struct Routines {
    tx: mpsc::UnboundedSender<Msg>,
}

impl Routines {
    /// Starts the task, told of every event the record appends from now on
    /// and of nodes through `nodes`; it looks over what the record holds
    /// once at its start (watchers to run, runs left waiting on a gate or a
    /// script), and at what waits on time every `every`.
    ///
    /// With `views` (the hub's Views' typed data and the members' lines),
    /// it runs each refresh trigger a live lease's adapter names beside the
    /// routines' own watchers ([`Worker::view_refresh`]), each event letting
    /// that provider's snapshots go and telling its leases to list again.
    ///
    /// With `subscriptions` (a hub that offers them), it runs threads' live
    /// subscriptions too, and a trigger several listen to once for them all;
    /// with none, each routine's and View's runs by itself.
    ///
    /// With `tools` (a hub that offers them: its data folder, and its MCP
    /// servers), it runs triggers that poll an MCP server's tool: on the
    /// machine that keeps a `stdio_mcp` one, and here for a hosted one
    /// ([`crate::mcp_triggers`]).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn start(record: Record, nodes: Nodes, keys: Arc<Keys>, clock: Arc<dyn Clock>, plugins: Arc<crate::custom_plugins::CustomPlugins>, every: Duration, views: Option<(Arc<crate::view_contracts::ViewContracts>, crate::clients::Lines)>, subscriptions: Option<Arc<Subscriptions>>, tools: Option<(std::path::PathBuf, Arc<crate::mcp_proxy::McpHub>)>) -> (Arc<Routines>, Vec<JoinHandle<()>>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let told = tx.clone();
        record.subscribe(move |events| {
            let _ = told.send(Msg::Events(events.to_vec()));
        });
        nodes.set_routines(tx.clone());
        let secrets = tx.clone();
        keys.on_secret_change(move |name| {
            let _ = secrets.send(Msg::SecretsChanged(Some(name.to_owned())));
        });
        // What the record holds as this hub starts, before its tick can
        // stage anything: only runs staged by then were left by a stopped
        // hub.
        let start_rev = record.revision();
        let mut worker = Worker::new(record, nodes.clone(), keys, clock, start_rev);
        worker.tx = Some(tx.clone());
        worker.plugins = plugins;
        let polls_tools = tools.is_some();
        worker.tools = tools.map(|(data, mcp)| crate::mcp_triggers::McpTriggers::new(&data, mcp, worker.clock.clone(), tx.clone()));
        if let Some(subscriptions) = subscriptions {
            let woken = tx.clone();
            subscriptions.wire(
                Arc::new(move || {
                    let _ = woken.send(Msg::SubscriptionsChanged);
                }),
                Arc::new(move |node, os, run| host_state(node, nodes.connected_now().iter().find(|(id, _)| id == node).map(|(_, now)| now), os, run, true, polls_tools)),
            );
            worker.fans.seats = subscriptions.seats().unwrap_or_else(|err| {
                eprintln!("pill-hub: routines: which watchers were shared could not be read: {err}");
                HashMap::new()
            });
            worker.subscriptions = Some(subscriptions);
        }
        if let Some((contracts, feed)) = views {
            let woken = tx.clone();
            contracts.on_leases_changed(Arc::new(move || {
                let _ = woken.send(Msg::ViewWatchesChanged);
            }));
            worker.view_contracts = Some(contracts);
            worker.feed = Some(feed);
        }
        let running = tokio::spawn(worker.run(rx));
        let ticking = {
            let tx = tx.clone();
            tokio::spawn(async move {
                let mut interval = tokio::time::interval(every);
                interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
                loop {
                    interval.tick().await;
                    if tx.send(Msg::Tick).is_err() {
                        return;
                    }
                }
            })
        };
        (Arc::new(Routines { tx }), vec![running, ticking])
    }

    /// One that runs nothing: on a copy of the hub a move left behind.
    pub(crate) fn idle() -> Arc<Routines> {
        let (tx, _) = mpsc::unbounded_channel();
        Arc::new(Routines { tx })
    }

    /// Whether its task runs: false for [`Routines::idle`] (a copy a move
    /// left, a shadow hub).
    pub fn running(&self) -> bool {
        !self.tx.is_closed()
    }

    /// Returns once everything told before this is dealt with, the
    /// commands it led to committed.
    pub async fn settle(&self) {
        let (done, wait) = oneshot::channel();
        if self.tx.send(Msg::Settle(done)).is_ok() {
            let _ = wait.await;
        }
    }

    /// Looks at what waits on time now, by the hub's clock.
    pub fn tick(&self) {
        let _ = self.tx.send(Msg::Tick);
    }

    /// Views' leases changed: their refresh watches are worked out again.
    /// [`crate::view_contracts::ViewContracts`] says so by itself once the
    /// task was started with it.
    pub fn view_watches_changed(&self) {
        let _ = self.tx.send(Msg::ViewWatchesChanged);
    }

    /// Secrets changed: every watcher is given its secrets afresh (or is
    /// stopped, when one is gone or out of reach). The hub's keys say so by
    /// themselves on every put and drop ([`Keys::on_secret_change`]).
    pub fn secrets_changed(&self) {
        let _ = self.tx.send(Msg::SecretsChanged(None));
    }
}

/// Where a program runs, as worked out now.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Placed {
    Node(NodeId),
    /// Nowhere now; it may be later: why, and the node it waits for when
    /// it is pinned to one.
    Wait(String, Option<NodeId>),
    /// Pinned to a node connected now that cannot run it as it connected
    /// (too old to run routines' programs, or a cloud thread sandbox): a
    /// watcher waits for it to come back updated, a one-shot gate or script
    /// fails at once rather than wait for nothing.
    Unsupported(String, Option<NodeId>),
    /// Nowhere ever, as it stands: the node it names (when it names one).
    Broken(String, Option<NodeId>),
}

/// The rows a choice of node is made from.
#[derive(Default)]
struct Rows {
    nodes: Vec<Node>,
    places: Vec<Place>,
    projects: Vec<Project>,
    compartments: Vec<Compartment>,
    project_compartments: Vec<(ProjectId, Option<CompartmentId>)>,
}

impl Rows {
    fn of(&self) -> connections::Rows<'_> {
        connections::Rows { nodes: &self.nodes, places: &self.places, projects: &self.project_compartments, compartments: &self.compartments, threads: &[] }
    }

    fn project(&self, id: &ProjectId) -> Option<&Project> {
        self.projects.iter().find(|p| &p.id == id)
    }
}

/// The work a routine does, as a reach: its project, or outside projects.
fn work_of(scope: &Scope) -> Reach {
    match scope {
        Scope::Project { project } => Reach { projects: ProjectReach::Only { projects: vec![project.clone()] }, threads: ThreadReach::None, lines: Vec::new(), except: Vec::new() },
        Scope::Workspace => Reach { projects: ProjectReach::None, threads: ThreadReach::AllOutside, lines: Vec::new(), except: Vec::new() },
    }
}

/// Why a routine may not run its programs now: off or only proposed, or
/// its project paused (unless it keeps this routine), stopped or archived.
/// As the record's own check (`may_not_go_on`).
fn not_live(row: &pill_proto::Routine, rows: &Rows) -> Option<String> {
    if !matches!(row.state, RoutineState::On | RoutineState::Test) {
        return Some("it was turned off".into());
    }
    if let Scope::Project { project } = &row.scope {
        let Some(project) = rows.project(project) else { return Some("its project is gone".into()) };
        match (&project.state, &project.pause) {
            (ProjectState::Active, _) => {}
            (ProjectState::Archived, _) => return Some("its project was archived".into()),
            (_, Some(pause)) if pause.keep.routines.contains(&row.id) => {}
            _ => return Some("its project was paused".into()),
        }
    }
    None
}

/// Whether a node connected now says `feature`, as this hub knows it
/// ([`NodeNow::features`]): what an order and an MCP server's call are gated
/// by too, never the words of its hello as they came
/// ([`NodeNow::capabilities`]).
fn says(now: &NodeNow, feature: &str) -> bool {
    now.features.iter().any(|said| said == feature)
}

/// Whether a node connected now may be given a routine's program at all:
/// it says it runs them, and is no cloud thread sandbox or provider's.
fn runs_scripts(now: &NodeNow) -> bool {
    says(now, CAP_ROUTINE_SCRIPTS) && now.sandbox.is_none()
}

/// Whether a node connected now may be sent an integration's trigger at
/// all: it runs routines' programs, and says it runs triggers. One held in
/// its sandbox is asked of [`trigger_not_held`] besides.
fn runs_triggers(now: &NodeNow) -> bool {
    runs_scripts(now) && says(now, INTEGRATION_TRIGGERS_FEATURE)
}

/// Why a node connected now cannot hold a trigger's run in its own sandbox,
/// its network included, if it cannot ([`CallsHeld`]): none for a run that
/// is not held (`proxied`). A poll is one run to its end each time; a
/// stream is not, nor an MCP server a trigger polls, and Windows holds none.
fn trigger_not_held(now: &NodeNow, run: &pill_proto::wire::IntegrationTriggerRun) -> Option<NotHeld> {
    if !run.run.proxied {
        return None;
    }
    let held = CallsHeld::said(|feature| says(now, feature));
    held.refuses(run.run.reaches_network(), run.kind == pill_proto::TriggerRunKind::Poll)
}

/// Why a trigger's run waits for its machine to be updated, if it does: it
/// carries what a machine from before would drop without a word, as the
/// machine `says` its features. A profile's file variables and an output
/// redaction need `integration_runtime_v3`; a secret config file needs
/// `integration_secret_config_file` (an older machine would drop it, and
/// the tool would read its owner's own config in its place); a pinned one
/// needs `integration_pinned_config_file` (the tool would read the config of
/// the folder it runs in); a held run's
/// address ranges need `integration_egress_cidrs` (an older machine would
/// run it with no network); a `HOME` of the profile's own needs
/// `integration_isolate_home` (an older Mac would run the tool in its
/// owner's own), but on a system that gives every run one (`os`, as the
/// machine said it). One held in its machine's sandbox that names a
/// port no call may (its profile's mail server on 25) is never sent,
/// whatever the machine says: only its profile can put that right. Nor is
/// one that names a local socket no manifest may.
fn trigger_update_wait(run: &pill_proto::integrations_exec::IntegrationRunSpec, os: &str, says: impl Fn(&str) -> bool) -> Option<String> {
    if run.needs_egress_ports_feature() {
        if let Err(why) = pill_proto::integrations_exec::egress_ports_check(&run.egress_ports) {
            return Some(format!("this trigger runs held in its machine's sandbox, and {why}: use another port in its profile"));
        }
    }
    if run.needs_unix_sockets_feature() {
        if let Err(why) = pill_proto::integrations_exec::unix_sockets_check(&run.allowed_unix_sockets) {
            return Some(format!("this trigger runs held in its machine's sandbox, and {why}"));
        }
    }
    trigger_feature_wait(run, os, says).map(str::to_owned)
}

/// [`trigger_update_wait`]'s features alone.
fn trigger_feature_wait(run: &pill_proto::integrations_exec::IntegrationRunSpec, os: &str, says: impl Fn(&str) -> bool) -> Option<&'static str> {
    if run.needs_runtime_v3_feature() && !says(pill_proto::integrations_exec::INTEGRATION_RUNTIME_V3_FEATURE) {
        return Some("the machine that keeps its integration runs a pill.dev from before its session files and output redaction: update it");
    }
    if run.needs_secret_config_file_feature() && !says(pill_proto::integrations_exec::INTEGRATION_SECRET_CONFIG_FILE_FEATURE) {
        return Some("the machine that keeps its integration runs a pill.dev from before integrations' private config files: update it");
    }
    if run.needs_pinned_config_file_feature() && !says(pill_proto::integrations_exec::INTEGRATION_PINNED_CONFIG_FILE_FEATURE) {
        return Some("the machine that keeps its integration runs a pill.dev from before integrations' pinned config files: update it");
    }
    if run.needs_isolate_home_feature() && !pill_proto::integrations_exec::home_is_the_profiles(os) && !says(pill_proto::integrations_exec::INTEGRATION_ISOLATE_HOME_FEATURE) {
        return Some("the machine that keeps its integration runs a pill.dev from before integrations' own home folders: update it");
    }
    // It would run signed out, or open a sign-in of its own there.
    if run.needs_home_secret_files_feature() && !(pill_proto::integrations_exec::keeps_home_secret_files(os) && says(pill_proto::integrations_exec::INTEGRATION_HOME_SECRET_FILES_FEATURE)) {
        return Some("the machine that keeps its integration cannot keep its sign-in in a home folder of its own: update it, or choose a Mac or a Linux machine");
    }
    if run.needs_egress_cidrs_feature() && !says(pill_proto::integrations_exec::INTEGRATION_EGRESS_CIDRS_FEATURE) {
        return Some("the machine that keeps its integration runs a pill.dev from before integrations could reach a service by its addresses: update it");
    }
    // Held in the machine's sandbox, it would be refused its helper program
    // or its mail server's port there.
    if run.needs_exec_helpers_feature() && !says(pill_proto::integrations_exec::INTEGRATION_EXEC_HELPERS_FEATURE) {
        return Some("the machine that keeps its integration runs a pill.dev from before integrations' helper programs: update it");
    }
    // It would run signed out: nothing there mints its role's credentials.
    if run.aws_sso.is_some() && !says(pill_proto::integrations_exec::INTEGRATION_AWS_SSO_FEATURE) {
        return Some("the machine that keeps its integration runs a pill.dev from before AWS IAM Identity Center sign-in: update it");
    }
    if run.needs_egress_ports_feature() && !says(pill_proto::integrations_exec::INTEGRATION_EGRESS_PORTS_FEATURE) {
        return Some("the machine that keeps its integration runs a pill.dev from before integrations' declared network ports: update it");
    }
    // It would find its daemon gone there. Only a Mac's sandbox can name one
    // socket: any other is never told to update.
    if run.needs_unix_sockets_feature() && !crate::files::lets_out_to_unix_sockets(&says) {
        return Some(if crate::files::held_tier(&says) == Some("seatbelt") {
            "the machine that keeps its integration runs a pill.dev from before integrations' local Unix sockets: update it"
        } else {
            "the machine that keeps its integration cannot let a trigger held in its sandbox reach a local Unix socket: keep the integration on a Mac"
        });
    }
    None
}

/// Why a trigger waits for its machine to be updated, if it does: its run
/// ([`trigger_update_wait`]), or what it asks of the machine itself. A
/// machine from before `integration_trigger_v2` would drop a filter, a
/// parameter's check or a poll for a change of state without a word, and
/// wake the routine for everything.
fn trigger_wait(run: &pill_proto::wire::IntegrationTriggerRun, os: &str, says: impl Fn(&str) -> bool) -> Option<String> {
    // One from before could not even read what it is sent.
    if run.needs_mcp_triggers_feature() && !says(INTEGRATION_MCP_TRIGGERS_FEATURE) {
        return Some("the machine that keeps its integration runs a pill.dev from before triggers that poll an MCP server's tool: update it".into());
    }
    if run.needs_trigger_v2_feature() && !says(INTEGRATION_TRIGGER_V2_FEATURE) {
        return Some("the machine that keeps its integration runs a pill.dev from before triggers' parameters, filters and state changes: update it".into());
    }
    if run.needs_trigger_v3_feature() && !says(INTEGRATION_TRIGGER_V3_FEATURE) {
        return Some("the machine that keeps its integration runs a pill.dev from before this trigger's rules on what may be read and kept: update it".into());
    }
    trigger_update_wait(&run.run, os, says)
}

/// How the machine that keeps an integration stands for a trigger's run:
/// `now` is its connection, none while it is away, and `os` its system, as it
/// said it when it was paired. `subscribed`: a thread's
/// subscription listens, which only a machine that shares a trigger runs.
/// `tools`: whether this hub runs triggers that poll an MCP server's tool; it
/// is itself the machine of a hosted server's, and never away.
fn host_state(host: &NodeId, now: Option<&NodeNow>, os: &str, run: &IntegrationTriggerRun, subscribed: bool, tools: bool) -> HostState {
    if run.needs_mcp_triggers_feature() && !tools {
        return HostState::Unable(crate::integrations::MCP_TRIGGERS_NOT_OFFERED.into());
    }
    if runs_in_hub(host) {
        return HostState::Ready;
    }
    let Some(now) = now else { return HostState::Away("the machine that keeps its integration is away".into()) };
    let said = |feature: &str| says(now, feature);
    let why = if !runs_triggers(now) {
        Some("the machine that keeps its integration runs a pill.dev from before integration triggers: update it")
    } else {
        trigger_not_held(now, run).map(|why| match why {
            // Its server stays up between polls, which no Windows machine's
            // Pill holds one for, a thread's sessions held there or not: never
            // told to update.
            NotHeld::RunsOnce if run.mcp.is_some() => "the machine that keeps its integration runs Windows, which cannot hold an MCP server between a trigger's polls, and this one runs only held: keep the integration on another machine",
            NotHeld::NoEgress => "the machine that keeps its integration runs a pill.dev from before integrations' network egress confinement: update it",
            NotHeld::NoSandbox => "the machine that keeps its integration cannot hold an integration's run in its own sandbox (its system has none pill can use), and this trigger runs only held in one",
            NotHeld::NeedsSetup => "the machine that keeps its integration runs Windows without the one-time administrator setup this trigger needs to reach the network: run `pill-node setup-windows-confinement` there as an administrator, with Pill up to date",
            NotHeld::RunsOnce => "the machine that keeps its integration runs Windows, which cannot hold a trigger that streams, and this one runs only held: use one that polls, or keep the integration on another machine",
        })
    };
    if let Some(why) = why {
        return HostState::Unable(why.into());
    }
    if let Some(why) = trigger_wait(run, os, said) {
        return HostState::Unable(why);
    }
    if subscribed && !said(INTEGRATION_TRIGGER_SHARED_FEATURE) {
        return HostState::Unable("the machine that keeps its integration runs a pill.dev from before live subscriptions: update it".into());
    }
    HostState::Ready
}

/// Who listens to an integration's trigger, each by a filter of its own.
#[derive(Clone, Debug, PartialEq)]
enum Listener {
    /// Set off by each event, said with its profile as `profile` names it.
    Routine { id: RoutineId, profile: String, filter: Option<TriggerMatchFilter> },
    /// A View's leases on this provider, told to list again.
    View { provider_ref: String },
    /// A thread's live subscription.
    Subscription { id: String, filter: Option<TriggerMatchFilter> },
}

impl Listener {
    fn filter(&self) -> Option<&TriggerMatchFilter> {
        match self {
            Listener::Routine { filter, .. } | Listener::Subscription { filter, .. } => filter.as_ref(),
            Listener::View { .. } => None,
        }
    }

    fn routine(&self) -> Option<&RoutineId> {
        match self {
            Listener::Routine { id, .. } => Some(id),
            _ => None,
        }
    }

    fn subscription(&self) -> Option<&str> {
        match self {
            Listener::Subscription { id, .. } => Some(id),
            _ => None,
        }
    }

    /// Whether `other` is the same one, whatever its filter is now.
    fn is(&self, other: &Listener) -> bool {
        match (self, other) {
            (Listener::Routine { id: a, .. }, Listener::Routine { id: b, .. }) => a == b,
            (Listener::View { provider_ref: a }, Listener::View { provider_ref: b }) => a == b,
            (Listener::Subscription { id: a, .. }, Listener::Subscription { id: b, .. }) => a == b,
            _ => false,
        }
    }
}

/// A listener that is to have its trigger run now, and the run it alone
/// would make.
struct Wanted {
    listener: Listener,
    /// What it runs under when it is alone: a routine's or a View's refresh
    /// watch's own id. None for a subscription, never run so.
    alone: Option<RoutineWatchSpec>,
    host: NodeId,
    run: IntegrationTriggerRun,
    /// [`watch_key`].
    key: String,
    /// The level it was planned at.
    tier: CapabilityTier,
    /// The trigger's own `filter_fields`.
    filter_fields: Vec<String>,
}

/// What an integration's trigger runs once for: its machine, its integration,
/// its profile (by its own id, however a listener names it), its trigger (by
/// the id its manifest gives it), its parameters, and whether it is held in
/// its machine's sandbox. Filters are no part of it: they are read per
/// listener. Nor is a level: the least of its listeners' is run at.
fn watch_key(host: &NodeId, run: &IntegrationTriggerRun, profile: Option<&pill_proto::IntegrationProfileRow>) -> String {
    key_of(host, &run.integration_id, profile.map(|p| p.id.as_str()), &run.trigger_id, &run.params, run.run.proxied)
}

fn key_of(host: &NodeId, integration: &str, profile: Option<&str>, trigger: &str, params: &BTreeMap<String, String>, confined: bool) -> String {
    serde_json::json!([host, integration, profile.unwrap_or(pill_proto::integrations_exec::DEFAULT_PROFILE), trigger, params, confined]).to_string()
}

/// The machine a [`watch_key`] is of.
fn host_of(key: &str) -> Option<NodeId> {
    serde_json::from_str::<Vec<serde_json::Value>>(key).ok()?.first()?.as_str()?.parse().ok()
}

/// The key a stopped seat is kept under beside the one that now runs the same
/// trigger for someone else: the trigger's, and the id its state is under.
fn side_key(key: &str, seat: &RoutineId) -> String {
    let mut parts = key_parts(key);
    parts.push(seat.as_str().into());
    serde_json::Value::Array(parts).to_string()
}

/// The trigger's own key ([`watch_key`]) of a seat's, whether or not that is
/// one kept beside another ([`side_key`]).
fn trigger_key(key: &str) -> String {
    serde_json::Value::Array(key_parts(key)).to_string()
}

fn key_parts(key: &str) -> Vec<serde_json::Value> {
    let mut parts: Vec<serde_json::Value> = serde_json::from_str(key).unwrap_or_default();
    parts.truncate(WATCH_KEY_PARTS);
    parts
}

/// How many parts a [`watch_key`] has.
const WATCH_KEY_PARTS: usize = 6;

/// A trigger's `filter_fields`, as its manifest declares them.
fn filter_fields(entry: &crate::integrations::Entry, trigger: &str) -> Vec<String> {
    entry.manifest.triggers.iter().find(|t| t.id == trigger).map(|t| t.filter_fields.clone()).unwrap_or_default()
}

/// Whether an event, as its node said it, is for a listener with `filter`.
/// A line that is no event (none a node says) is everyone's.
fn is_for(filter: Option<&TriggerMatchFilter>, event: Option<&NormalizedTriggerEvent>) -> bool {
    match (filter, event) {
        (Some(filter), Some(event)) => filter.may_match(event),
        _ => true,
    }
}

/// An integration's trigger as it runs on a node, and everyone who listens.
struct Fan {
    key: String,
    node: NodeId,
    fingerprint: String,
    /// What it ran as before for the same trigger (another interval, alone,
    /// under another id): what those still say as they stop is taken, for
    /// their node has noted it as seen.
    earlier: Vec<String>,
    listeners: Vec<Listener>,
    /// The event its lines are: the trigger's id.
    trigger: String,
    /// Raised to start it again.
    nonce: u64,
    /// How its node last said it stands.
    report: Option<RoutineWatchReport>,
}

/// The most of what a trigger ran as before that is still taken.
const EARLIER_MOST: usize = 8;

impl Fan {
    /// Whether what `node` says under `fingerprint` is of this trigger.
    fn hears(&self, node: &NodeId, fingerprint: &str) -> bool {
        self.node == *node && (self.fingerprint == fingerprint || self.earlier.iter().any(|earlier| earlier == fingerprint))
    }

    fn parked(&self) -> bool {
        matches!(self.report, Some(RoutineWatchReport::Failed { parked: true, .. }))
    }

    /// Whether a thread's subscription listens.
    fn subscribed(&self) -> bool {
        self.listeners.iter().any(|l| l.subscription().is_some())
    }

    fn listens(&self, routine: &RoutineId) -> bool {
        self.listeners.iter().any(|l| l.routine() == Some(routine))
    }

    /// Whether its node, which gave up on it, is to try it again: for one
    /// who came to it since, or because a subscription that listened left (what
    /// it asked for may be all that failed).
    fn tries_again(&self, now: &[Listener]) -> bool {
        let gone = |one: &Listener| !now.iter().any(|l| l.is(one));
        self.parked() && (now.iter().any(|l| !self.listeners.iter().any(|was| was.is(l))) || self.listeners.iter().any(|was| was.subscription().is_some() && gone(was)))
    }
}

/// How a trigger stands, as a routine that listens to it is told: beside a
/// subscription (`subscribed`) a failure is no crash of the routine's, for it
/// may be of what the subscription alone asked. It waits; its node says how it
/// does by itself once the subscription is gone.
fn for_routine(report: &RoutineWatchReport, subscribed: bool) -> RoutineWatchReport {
    match report {
        RoutineWatchReport::Failed { node, error, .. } if subscribed => RoutineWatchReport::Waiting { node: Some(node.clone()), reason: error.clone() },
        report => report.clone(),
    }
}

/// Whether a routine is on, yet its row says its watcher is stopped: it has
/// just begun, or its health began afresh as it changed or was turned on.
fn said_stopped(routine: &pill_proto::Routine) -> bool {
    routine.state == RoutineState::On && routine.watch.as_ref().is_none_or(|watch| matches!(watch.status, pill_proto::RoutineWatchStatus::Stopped))
}

/// Integrations' triggers as they run, and under which id each does.
#[derive(Default)]
struct Fans {
    /// Those sent now, by the id each runs under: a routine's, a View's
    /// refresh watch's ([`view_watch_id`]) or one of its own
    /// ([`shared_watch_id`]).
    running: HashMap<RoutineId, Fan>,
    /// Which id each trigger last ran under, by its [`watch_key`], as the hub
    /// keeps it. One its routines left, all stopped, as someone else came to
    /// the same trigger is kept beside theirs ([`side_key`]).
    seats: HashMap<String, Seat>,
    /// An id a trigger ran under before, and the one it runs under since.
    moved: HashMap<RoutineId, RoutineId>,
}

/// The watchers each node is sent.
type Sent = Vec<(NodeId, RoutineWatchSpec)>;

/// How each routine stands whose node says nothing of it.
type Reports = Vec<(RoutineId, RoutineWatchReport)>;

/// What comes of working out who listens to what ([`Fans::seat`]).
#[derive(Default)]
struct Seated {
    /// What each node is sent.
    sent: Sent,
    /// How each routine stands whose node says nothing of it: one that began,
    /// or stopped, listening to a trigger that runs on, or whose health the
    /// record began afresh while it did.
    reports: Reports,
    /// What each subscription that joined a trigger in trouble waits for.
    waits: Vec<(String, NodeId, String)>,
    /// Seats to keep, or (none) to let go.
    seats: Vec<(String, Option<Seat>)>,
    /// Ids whose kept state its node is to forget.
    forget: Vec<(NodeId, RoutineId)>,
    /// Ids that ran on a node and run nowhere now.
    gone: Vec<(RoutineId, NodeId)>,
}

impl Fans {
    /// The trigger a word of `routine`'s watcher from `node` is of: the one
    /// that runs under that id now, or that did before and whose last words
    /// still come.
    fn hearing(&self, routine: &RoutineId, node: &NodeId, fingerprint: &str) -> Option<RoutineId> {
        let hears = |id: &&RoutineId| self.running.get(*id).is_some_and(|fan| fan.hears(node, fingerprint));
        Some(routine).filter(hears).or_else(|| self.moved.get(routine).filter(hears)).cloned()
    }

    /// Whether a routine's trigger runs, under whatever id.
    fn serves(&self, routine: &RoutineId) -> bool {
        self.running.values().any(|fan| fan.listens(routine))
    }

    /// The triggers ([`trigger_key`]) whose seat `routine` listens in.
    fn listened(&self, routine: &RoutineId) -> Vec<String> {
        self.seats.iter().filter(|(_, seat)| seat.routines.contains(routine)).map(|(key, _)| trigger_key(key)).collect()
    }

    /// Whether what `routine` kept may still be on its node for another
    /// watcher to go on from.
    fn handed_on(&self, routine: &RoutineId) -> bool {
        self.seats.values().any(|seat| !seat.adopted && seat.id != *routine && seat.adopt.iter().any(|from| from.routine == routine.as_str()))
    }

    /// Whether a trigger is to go on from what is kept under `routine`'s id,
    /// though that one is gone or runs another.
    fn keeps(&self, routine: &RoutineId) -> bool {
        self.seats.values().any(|seat| seat.needs(routine))
    }

    /// `id`'s node said a word of it as it runs now: it has what it goes on
    /// from. The seat to keep, when that is news.
    fn heard(&mut self, id: &RoutineId) -> Option<(String, Seat)> {
        let key = &self.running.get(id)?.key;
        let seat = self.seats.get_mut(key).filter(|seat| seat.id == *id && !seat.adopted && !seat.adopt.is_empty())?;
        seat.adopted = true;
        Some((key.clone(), seat.clone()))
    }

    /// Gives each trigger wanted the id it runs under and what its node is
    /// told: one for all who listen to the same ([`watch_key`]) where its node
    /// can share it (`shares`), else each by itself.
    ///
    /// It runs under a listening routine's own id: the one it has, else the
    /// oldest's. With no routine, a lone View's; else the one it has, while
    /// that is the hub's or a listening View's; else a new one of the hub's
    /// (`mark` makes each its own, so nothing said late of one before it is
    /// ever taken for it). Whenever it changes, its node hands over what it
    /// kept ([`Seat::handed_on`]). `held`: what those who only wait listen to,
    /// whose seat is kept. So is one that nobody listens to now, whosever id
    /// it is under, while a routine that listened to it is there
    /// (`existing`): once back, it goes on from the one state its node has
    /// ([`Seat::goes_on_for`]), by itself where another came to the same
    /// trigger meanwhile ([`Fans::apart`]). `resync`: the routines that are on
    /// and whose row says stopped ([`said_stopped`]): each is told again how
    /// its trigger stands, if that runs on as it was.
    fn seat(&mut self, wanted: Vec<Wanted>, held: &HashSet<String>, existing: &HashSet<RoutineId>, resync: &HashSet<RoutineId>, shares: impl Fn(&NodeId) -> bool, mut mark: impl FnMut() -> String) -> Seated {
        let mut together: BTreeMap<String, Vec<Wanted>> = BTreeMap::new();
        let mut alone: Vec<Wanted> = Vec::new();
        for one in wanted {
            if shares(&one.host) {
                together.entry(one.key.clone()).or_default().push(one);
            } else {
                alone.push(one);
            }
        }
        let mut was = std::mem::take(&mut self.running);
        let mut running: HashMap<RoutineId, Fan> = HashMap::new();
        let mut out = Seated::default();
        self.apart(&mut together, &alone, &mut was, existing, &mut out);
        let listened: HashSet<String> = together.keys().cloned().collect();
        for one in alone {
            let Some(spec) = one.alone else { continue };
            let fan = fan_after(was.get(&spec.routine).filter(|fan| fan.key == one.key), one.key, one.host.clone(), &spec, vec![one.listener]);
            if let Some(report) = fan.report.as_ref().filter(|report| resync.contains(&spec.routine) && !matches!(report, RoutineWatchReport::Stopped { .. })) {
                out.reports.push((spec.routine.clone(), for_routine(report, false)));
            }
            running.insert(spec.routine.clone(), fan);
            out.sent.push((one.host, spec));
        }
        for (key, group) in together {
            let goes_on = |seat: &Seat| !seat.stopped || group.iter().any(|one| one.listener.routine().is_some_and(|routine| seat.goes_on_for(routine, &one.run.cursor_epoch)));
            let (before, let_go) = match self.seats.get(&key).cloned() {
                Some(seat) if goes_on(&seat) => (Some(seat), None),
                seat => (None, seat),
            };
            out.forget.extend(let_go.filter(|seat| seat.left_behind(existing)).map(|seat| (group[0].host.clone(), seat.id)));
            // An id another trigger's listeners have yet to go on from (they
            // are stopped, or their node has not said it handed it over):
            // whose it is runs this under another till they have.
            let reserved = |id: &RoutineId| {
                before.as_ref().is_none_or(|seat| seat.id != *id)
                    && self.seats.iter().any(|(other, seat)| {
                        let waits = (seat.stopped || !listened.contains(other)) && (held.contains(&trigger_key(other)) || seat.routines.iter().any(|routine| existing.contains(routine)));
                        *other != key && ((waits && seat.id == *id) || (!seat.adopted && seat.adopt.iter().any(|from| from.routine == id.as_str())))
                    })
            };
            // The only one there is goes as it always went.
            let lone = group.first().filter(|_| group.len() == 1).and_then(|one| one.alone.as_ref()).filter(|spec| !reserved(&spec.routine));
            let of_its_own = |id: &RoutineId| group.iter().find(|one| one.alone.as_ref().is_some_and(|spec| spec.routine == *id));
            let has = |id: &RoutineId| group.iter().any(|one| one.listener.routine() == Some(id));
            let kept = before.as_ref().map(|seat| &seat.id);
            let id = kept
                .filter(|id| has(id))
                .or_else(|| group.iter().filter_map(|one| one.listener.routine()).filter(|routine| !reserved(routine)).min())
                .or_else(|| lone.map(|spec| &spec.routine))
                .or_else(|| kept.filter(|id| before.as_ref().is_some_and(|seat| seat.own) || of_its_own(id).is_some()))
                .cloned();
            let (id, new_epoch) = id.map_or_else(
                || {
                    let mark = mark();
                    (shared_watch_id(&key, &mark), mark)
                },
                |id| (id, String::new()),
            );
            let lead = of_its_own(&id);
            let (profile_id, epoch) = match (before.as_ref().filter(|seat| seat.id == id), lead) {
                // Shared, a routine's reset (or another name for its profile)
                // is not the others' to miss events over: it is taken up once
                // it is by itself.
                (Some(seat), _) if lone.is_none() => (seat.profile_id.clone(), seat.epoch.clone()),
                (_, Some(lead)) => (lead.run.profile_id.clone(), lead.run.cursor_epoch.clone()),
                (Some(seat), None) => (seat.profile_id.clone(), seat.epoch.clone()),
                (None, None) => (group[0].run.profile_id.clone(), new_epoch),
            };
            let (adopt, adopted) = match &before {
                None => (Vec::new(), false),
                // Reset: it goes on from nothing.
                Some(seat) if seat.id == id && seat.epoch != epoch => (Vec::new(), false),
                Some(seat) if seat.id != id && lone.is_some_and(|spec| seat.reset_since(&spec.routine, &epoch)) => (Vec::new(), false),
                Some(seat) if seat.id == id && seat.profile_id == profile_id => (seat.adopt.clone(), seat.adopted),
                Some(seat) => (seat.handed_on(), false),
            };
            let mut routines: Vec<RoutineId> = before.as_ref().map(|seat| seat.routines.iter().filter(|routine| existing.contains(*routine)).cloned().collect()).unwrap_or_default();
            for routine in group.iter().filter_map(|one| one.listener.routine()) {
                if !routines.contains(routine) {
                    routines.push(routine.clone());
                }
            }
            // Each as it came; one by itself, as it is.
            let mut marks: BTreeMap<RoutineId, String> = before.as_ref().map(|seat| seat.marks.clone()).unwrap_or_default();
            marks.retain(|routine, _| routines.contains(routine));
            for (routine, run) in group.iter().filter_map(|one| one.listener.routine().map(|routine| (routine, &one.run))) {
                let mark = marks.entry(routine.clone()).or_insert_with(|| run.cursor_epoch.clone());
                if lone.is_some() {
                    mark.clone_from(&run.cursor_epoch);
                }
            }
            let seat = Seat { id: id.clone(), own: lead.is_none(), profile_id, epoch, adopt, adopted, routines, stopped: false, marks };
            if before.as_ref() != Some(&seat) {
                out.seats.push((key.clone(), Some(seat.clone())));
                self.seats.insert(key.clone(), seat.clone());
            }
            let ran_as = before.as_ref().and_then(|seat| was.get(&seat.id)).filter(|fan| fan.key == key);
            if let Some(seat) = before.as_ref().filter(|seat| seat.id != id) {
                self.moved.values_mut().filter(|now| **now == seat.id).for_each(|now| *now = id.clone());
                self.moved.insert(seat.id.clone(), id.clone());
            }

            let listeners: Vec<Listener> = group.iter().map(|one| one.listener.clone()).collect();
            let joined: Vec<Listener> = listeners.iter().filter(|l| !ran_as.is_some_and(|fan| fan.listeners.iter().any(|was| was.is(l)))).cloned().collect();
            let host = group[0].host.clone();
            let mut spec = lone.cloned().unwrap_or_else(|| {
                let nonce = ran_as.map_or(0, |fan| fan.nonce + u64::from(fan.tries_again(&listeners)));
                shared_spec(&group, &seat, nonce)
            });
            if let Some(run) = spec.integration.as_mut().filter(|_| !seat.adopt.is_empty()) {
                run.adopt = seat.adopt.clone();
                spec.fingerprint = sha256_hex(&format!("{}\n{}", spec.fingerprint, serde_json::to_string(&seat.adopt).unwrap_or_default()));
            }
            let fan = fan_after(ran_as, key, host.clone(), &spec, listeners);
            // One that goes on as it was says nothing anew: a routine that
            // joined it, or whose row says stopped since it changed (how long
            // it gathers, say, or its filter, which the node is not told of),
            // is told how it stands. That it stopped is never told again.
            if let Some(report) = fan.report.as_ref().filter(|report| !matches!(report, RoutineWatchReport::Stopped { .. })) {
                let anew = |one: &Listener, id: &RoutineId| resync.contains(id) || joined.iter().any(|new| new.is(one));
                let told = fan.listeners.iter().filter_map(|one| one.routine().filter(|id| anew(one, id)));
                out.reports.extend(told.map(|id| (id.clone(), for_routine(report, fan.subscribed()))));
            }
            for one in joined {
                if let (Listener::Subscription { id, .. }, Some(RoutineWatchReport::Failed { error: why, .. } | RoutineWatchReport::Waiting { reason: why, .. })) = (&one, &fan.report) {
                    out.waits.push((id.clone(), host.clone(), why.clone()));
                }
                // A routine that listens through another's id has no use for
                // what it kept by itself: read on from there one day, it would
                // be told again what it is told meanwhile.
                if let Some(routine) = one.routine().filter(|routine| **routine != id) {
                    out.forget.push((host.clone(), routine.clone()));
                }
            }
            running.insert(id, fan);
            out.sent.push((host, spec));
        }
        // A trigger nobody listens to any more: its seat is kept while a
        // routine that listened to it is there. Any other is let go, and what
        // it kept under an id of its own with it.
        let runs: HashSet<&String> = running.values().map(|fan| &fan.key).collect();
        let over: Vec<String> = self.seats.keys().filter(|key| !runs.contains(key) && !held.contains(&trigger_key(key))).cloned().collect();
        for key in over {
            if let Some(seat) = self.seats.get_mut(&key).filter(|seat| seat.routines.iter().any(|routine| existing.contains(routine))) {
                if !seat.stopped {
                    seat.stopped = true;
                    if std::mem::take(&mut seat.adopted) {
                        seat.adopt.clear();
                    }
                    out.seats.push((key, Some(seat.clone())));
                }
                continue;
            }
            let Some(seat) = self.seats.remove(&key) else { continue };
            if let Some(host) = host_of(&key).filter(|_| seat.left_behind(existing)) {
                out.forget.push((host, seat.id));
            }
            out.seats.push((key, None));
        }
        for (id, fan) in &was {
            if !running.contains_key(id) {
                out.gone.push((id.clone(), fan.node.clone()));
            }
            // A routine that no longer listens to one that ran under another's
            // id: its node says nothing of it.
            let left = fan.listeners.iter().filter_map(Listener::routine).filter(|routine| *routine != id && !running.values().any(|fan| fan.listens(routine)));
            out.reports.extend(left.map(|routine| (routine.clone(), RoutineWatchReport::Stopped { reason: None })));
        }
        self.moved.retain(|was, now| was != now && running.contains_key(now));
        self.running = running;
        out.forget.retain(|(_, id)| !self.handed_on(id) && !self.keeps(id));
        out
    }

    /// Tells apart, of those who listen to one trigger (`together`), who goes
    /// on from a seat that stopped and who came since. The routines that
    /// listened to it lose nothing by whoever came while they were stopped,
    /// and those are told nothing from before: each run by themselves, the
    /// stopped seat kept under a key of its own ([`side_key`]), until one of
    /// the two is over. A View, told only to list again, goes with whoever
    /// is there.
    fn apart(&mut self, together: &mut BTreeMap<String, Vec<Wanted>>, alone: &[Wanted], was: &mut HashMap<RoutineId, Fan>, existing: &HashSet<RoutineId>, out: &mut Seated) {
        // The one beside takes the trigger's own place back once that is free.
        let beside: Vec<String> = self.seats.keys().filter(|key| trigger_key(key) != **key).cloned().collect();
        let mut beside: Vec<(bool, String)> = beside.into_iter().map(|key| (self.seats[&key].stopped, key)).collect();
        beside.sort();
        for (_, key) in beside {
            let whole = trigger_key(&key);
            if self.seats.contains_key(&whole) {
                continue;
            }
            let Some(seat) = self.seats.remove(&key) else { continue };
            was.values_mut().filter(|fan| fan.key == key).for_each(|fan| fan.key.clone_from(&whole));
            out.seats.extend([(key, None), (whole.clone(), Some(seat.clone()))]);
            self.seats.insert(whole, seat);
        }
        // A routine that runs another trigger now has left the ones it
        // listened to.
        let now: HashMap<RoutineId, String> = together.values().flatten().chain(alone).filter_map(|one| one.listener.routine().map(|routine| (routine.clone(), one.key.clone()))).collect();
        // One reset since has nothing to go on from in a seat that stopped.
        let marks: HashMap<RoutineId, String> = together.values().flatten().filter_map(|one| one.listener.routine().map(|routine| (routine.clone(), one.run.cursor_epoch.clone()))).collect();
        for (key, seat) in &mut self.seats {
            let whole = trigger_key(key);
            let (stopped, held_by) = (seat.stopped, seat.routines.len());
            let reset: Vec<RoutineId> = if stopped { seat.routines.iter().filter(|routine| marks.get(*routine).is_some_and(|mark| seat.reset_since(routine, mark))).cloned().collect() } else { Vec::new() };
            seat.routines.retain(|routine| now.get(routine).is_none_or(|runs| *runs == whole) && !reset.contains(routine));
            if seat.routines.len() != held_by {
                out.seats.push((key.clone(), Some(seat.clone())));
            }
        }
        let keys: Vec<String> = together.keys().cloned().collect();
        for key in keys {
            let Some(mut group) = together.remove(&key) else { continue };
            // Those of a seat already beside this one.
            let sides: Vec<String> = self.seats.keys().filter(|side| **side != key && trigger_key(side) == key).cloned().collect();
            let mut found: Option<String> = None;
            for side in sides {
                let theirs = |one: &Wanted| one.listener.routine().is_some_and(|routine| self.seats[&side].routines.contains(routine));
                let (back, rest): (Vec<Wanted>, Vec<Wanted>) = group.into_iter().partition(theirs);
                group = rest;
                if !back.is_empty() {
                    found.get_or_insert_with(|| side.clone());
                    together.insert(side, back);
                }
            }
            let is_view = |one: &Wanted| matches!(one.listener, Listener::View { .. });
            // This one stopped: who listened to it, and who came since.
            let kept_for_others = self.seats.get(&key).filter(|seat| seat.stopped && seat.routines.iter().any(|routine| existing.contains(routine))).cloned();
            if let Some(seat) = kept_for_others {
                let (back, came): (Vec<Wanted>, Vec<Wanted>) = group.into_iter().partition(|one| one.listener.routine().is_some_and(|routine| seat.routines.contains(routine)));
                if came.is_empty() || (!back.is_empty() && came.iter().all(is_view)) {
                    group = back.into_iter().chain(came).collect();
                } else {
                    let side = side_key(&key, &seat.id);
                    self.seats.remove(&key);
                    self.seats.insert(side.clone(), seat.clone());
                    out.seats.extend([(key.clone(), None), (side.clone(), Some(seat))]);
                    if !back.is_empty() {
                        found.get_or_insert_with(|| side.clone());
                        together.insert(side, back);
                    }
                    group = came;
                }
            }
            match found {
                Some(side) if group.iter().all(is_view) => together.entry(side).or_default().extend(group),
                _ if group.is_empty() => {}
                _ => {
                    together.insert(key, group);
                }
            }
        }
    }
}

/// Where an integration trigger goes now.
enum TriggerPlaced {
    /// To its machine.
    Sent(Box<Wanted>),
    /// Nowhere yet: why, the node it waits for, and the triggers
    /// ([`watch_key`]) whose place is kept for it.
    Wait(String, Option<NodeId>, Vec<String>),
    /// Nowhere until something changes (its grant, its manifest, its
    /// machine's pairing): why.
    Refused(String),
}

/// What a live routine's place may do with its integration trigger's profile
/// now ([`trigger_uses_of`]).
enum TriggerUse {
    /// Given it.
    Given(Box<crate::integrations::RoutineUse>),
    /// Not given it: its owner's to change.
    NotGiven,
    /// Whether it is could not be read: why.
    Unreadable(String),
}

/// An integration trigger's fingerprint: the routine's trigger and the run
/// planned for it (its profile, its arguments, its reset), so an event of
/// an older one is told apart and a change starts it afresh. Its profile found
/// good or not at a check is no such change ([`IntegrationTriggerRun::restarts_on`]).
pub fn trigger_fingerprint(trigger: &pill_proto::IntegrationTriggerWatch, run: &pill_proto::wire::IntegrationTriggerRun) -> String {
    let text = format!("{}\n{}", serde_json::to_string(trigger).unwrap_or_default(), run.restarts_on());
    Sha256::digest(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

fn sha256_hex(text: &str) -> String {
    Sha256::digest(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// What a node is told of a trigger several listen to, under `seat`: run at
/// the least level any of them is given and as often as the quickest asks,
/// with no filter (each is read here), and nothing left out for coming all at
/// once. What it asks beyond that is what those who listen now ask for.
fn shared_spec(group: &[Wanted], seat: &Seat, nonce: u64) -> RoutineWatchSpec {
    let least = group.iter().min_by_key(|one| (one.tier, one.alone.as_ref().map(|spec| spec.routine.clone()))).expect("somebody listens");
    let run = IntegrationTriggerRun {
        profile_id: seat.profile_id.clone(),
        cursor_epoch: seat.epoch.clone(),
        poll_interval_secs: group.iter().map(|one| one.run.poll_interval_secs).min().unwrap_or_default(),
        match_filter: None,
        shared: true,
        require_jid_resolve: group.iter().any(|one| one.listener.filter().is_some_and(TriggerMatchFilter::reads_whatsapp_jid)),
        keep_fields: least.filter_fields.clone(),
        adopt: Vec::new(),
        ..least.run.clone()
    };
    RoutineWatchSpec {
        routine: seat.id.clone(),
        script: RoutineWatchSpec::trigger_placeholder(),
        fingerprint: sha256_hex(&run.restarts_on()),
        content_sha256: None,
        debounce_ms: pill_proto::DEBOUNCE_MIN_MS,
        coalesce: true,
        env: BTreeMap::new(),
        restart_nonce: nonce,
        integration: Some(run),
    }
}

/// A trigger as `spec` runs it now. `ran_as`: as it ran before, for the same
/// [`watch_key`], whose last words are still taken; unchanged, how it stands
/// is too.
fn fan_after(ran_as: Option<&Fan>, key: String, node: NodeId, spec: &RoutineWatchSpec, listeners: Vec<Listener>) -> Fan {
    let mut earlier: Vec<String> = ran_as.map(|fan| fan.earlier.iter().chain([&fan.fingerprint]).filter(|was| **was != spec.fingerprint).cloned().collect()).unwrap_or_default();
    earlier.drain(..earlier.len().saturating_sub(EARLIER_MOST));
    let report = ran_as.filter(|fan| fan.fingerprint == spec.fingerprint && fan.nonce == spec.restart_nonce).and_then(|fan| fan.report.clone());
    let trigger = spec.integration.as_ref().map(|run| run.trigger_id.clone()).unwrap_or_default();
    Fan { key, node, fingerprint: spec.fingerprint.clone(), earlier, listeners, trigger, nonce: spec.restart_nonce, report }
}

/// What came of a call on the hub's own files, a failure said in the log.
fn or_said<T>(done: Result<T, String>) -> Option<T> {
    done.map_err(|err| eprintln!("pill-hub: routines: {err}")).ok()
}

/// Says `line` of `of` in the hub's log, unless it is what was last said of
/// it there (`said`).
fn log_once<K: Clone + Eq + std::hash::Hash>(said: &mut HashMap<K, String>, of: &K, line: String) {
    if said.get(of) != Some(&line) {
        eprintln!("{line}");
        said.insert(of.clone(), line);
    }
}

/// How a watcher stands as its node said it, by that node, whatever node the
/// report names.
fn reported(node: &NodeId, frame: RoutineWatchStateFrame) -> RoutineWatchReport {
    match frame.report {
        // Refused for room on its node: no crash, and nothing to back off
        // from; it waits, and is tried again with its next sync.
        RoutineWatchReport::Failed { error, .. } if frame.capacity_limit && !frame.parked => RoutineWatchReport::Waiting { node: Some(node.clone()), reason: error },
        RoutineWatchReport::Failed { error, parked, .. } => RoutineWatchReport::Failed { node: node.clone(), error, parked: parked || frame.parked },
        RoutineWatchReport::Starting { .. } => RoutineWatchReport::Starting { node: node.clone() },
        RoutineWatchReport::Running { started_at, .. } => RoutineWatchReport::Running { node: node.clone(), started_at },
        RoutineWatchReport::Waiting { reason, .. } => RoutineWatchReport::Waiting { node: Some(node.clone()), reason },
        stopped @ RoutineWatchReport::Stopped { .. } => stopped,
    }
}

/// A gate's integration call, as its node answered it: what it printed
/// (scrubbed there), or why it failed, in words and never longer than an
/// error is kept, and whether that was its machine's absence alone
/// ([`PollFailed::infra`]).
fn poll_result(answer: Result<IntegrationResult, IntegrationCallError>) -> Result<String, PollFailed> {
    match answer {
        Err(err) => {
            let infra = err.is_transport();
            Err(PollFailed { why: format!("its integration call did not run: {}", err.into_message()), infra })
        }
        Ok(ran) => poll_output(ran).map_err(PollFailed::own),
    }
}

/// What a node's answer to a gate's integration call came to.
fn poll_output(answer: IntegrationResult) -> Result<String, String> {
    match answer {
        IntegrationResult::Ran(out) if out.exit_code == Some(0) && !out.truncated => Ok(out.stdout),
        // Cut: the node marks it so whichever stream ran over, and also
        // where a reading stopped short dropped a cut-off piece at its end
        // (a character, a secret, a redaction's edge) or scrubbing shrank
        // what ran over. Only a stream at the cap is blamed for its length;
        // otherwise the output is told as cut, not as too long.
        IntegrationResult::Ran(out) if out.exit_code == Some(0) => Err(if out.stdout.len() >= ROUTINE_PAYLOAD_MAX {
            format!("its integration call printed more than {ROUTINE_PAYLOAD_MAX} bytes: narrow what it asks for")
        } else if out.stderr.len() >= ROUTINE_PAYLOAD_MAX {
            format!("its integration call's error output ran past {ROUTINE_PAYLOAD_MAX} bytes, so what it printed may not be whole: {}", tail_of(out.stderr.trim(), ROUTINE_ERROR_MAX / 2))
        } else if out.stderr.trim().is_empty() {
            format!("its integration call's output was truncated or incomplete (limit {ROUTINE_PAYLOAD_MAX} bytes), so what it printed may not be whole")
        } else {
            format!("its integration call's output was truncated or incomplete (limit {ROUTINE_PAYLOAD_MAX} bytes), so what it printed may not be whole: {}", tail_of(out.stderr.trim(), ROUTINE_ERROR_MAX / 2))
        }),
        IntegrationResult::Ran(out) => {
            let said = if out.stderr.trim().is_empty() { out.stdout.trim() } else { out.stderr.trim() };
            let code = out.exit_code.map_or_else(|| "a signal".to_owned(), |code| format!("code {code}"));
            Err(format!("its integration call exited with {code}: {}", tail_of(said, ROUTINE_ERROR_MAX / 2)))
        }
        IntegrationResult::Refused { reason } => Err(format!("its integration call was refused: {reason}")),
        _ => Err("its integration's machine answered something else".into()),
    }
}

/// Whether a node connected now is draining for, or swapping in, an update:
/// a one-shot gate or script sent there now would be cut short by it.
fn updating(now: &NodeNow) -> bool {
    now.update_report.as_ref().is_some_and(|report| matches!(report.state, NodeUpdateState::Draining | NodeUpdateState::Swapping))
}

/// Where a program that runs `runs_on` for work `scope` goes now, among the
/// nodes connected. `sticky`: the node it runs on now, kept while it fits.
/// `one_shot`: a gate or script, never sent to a node that is updating (it
/// waits, or goes to another that fits); a watcher (`false`) is left where
/// it runs, so a drain never churns it.
fn place(runs_on: &RoutineRunsOn, scope: &Scope, rows: &Rows, connected: &[(NodeId, NodeNow)], sticky: Option<&NodeId>, one_shot: bool) -> Placed {
    let work = work_of(scope);
    let of = rows.of();
    let usable = |id: &NodeId| -> Result<(), Placed> {
        let Some(row) = rows.nodes.iter().find(|n| &n.id == id) else {
            return Err(Placed::Broken("the node it runs on is no longer paired".into(), Some(id.clone())));
        };
        if row.revoked {
            return Err(Placed::Broken(format!("{} is revoked", row.name), Some(id.clone())));
        }
        if row.sandbox.is_some() {
            return Err(Placed::Broken(format!("{} is a provider's sandbox", row.name), Some(id.clone())));
        }
        // An Agent-Managed server is a project's own, never a machine a
        // routine's program (and the secrets it runs with) goes to.
        if !row.is_machine() {
            return Err(Placed::Broken(format!("{} is an Agent-Managed server, not a machine of the workspace's", row.name), Some(id.clone())));
        }
        match connections::serving(id, &work, &of) {
            Serving::No => return Err(Placed::Broken(format!("{} does not serve this routine's work", row.name), Some(id.clone()))),
            Serving::Off => return Err(Placed::Wait(format!("{}'s place for this work is off", row.name), Some(id.clone()))),
            Serving::Yes => {}
        }
        if !row.state.takes_work() {
            return Err(Placed::Wait(format!("{} is paused", row.name), Some(id.clone())));
        }
        match connected.iter().find(|(n, _)| n == id) {
            None => Err(Placed::Wait(format!("{} is not connected", row.name), Some(id.clone()))),
            Some((_, now)) if one_shot && updating(now) => Err(Placed::Wait(format!("{} is updating", row.name), Some(id.clone()))),
            Some((_, now)) if now.sandbox.is_some() => {
                Err(Placed::Unsupported(format!("{} is connected as a cloud thread sandbox, not a machine of its own", row.name), Some(id.clone())))
            }
            Some((_, now)) if !runs_scripts(now) => {
                Err(Placed::Unsupported(format!("{} runs a version of pill.dev that does not run routines' programs", row.name), Some(id.clone())))
            }
            Some(_) => Ok(()),
        }
    };
    match runs_on {
        RoutineRunsOn::Node { node } => match usable(node) {
            Ok(()) => Placed::Node(node.clone()),
            Err(placed) => placed,
        },
        RoutineRunsOn::Place { place } => {
            let Some(row) = rows.places.iter().find(|p| &p.id == place) else {
                return Placed::Broken("the place it runs at is gone".into(), None);
            };
            // A place no machine has joined yet (as the record lets one be
            // named) waits for one.
            let Some(node) = &row.node else {
                return Placed::Wait(format!("no machine has joined {} yet", row.name), None);
            };
            if !connections::covers(&row.reach, &work, &of) {
                return Placed::Broken(format!("{} does not serve this routine's work", row.name), Some(node.clone()));
            }
            if row.state != PlaceState::On {
                return Placed::Wait(format!("{} is off", row.name), Some(node.clone()));
            }
            match usable(node) {
                Ok(()) => Placed::Node(node.clone()),
                Err(placed) => placed,
            }
        }
        RoutineRunsOn::Kind { .. } | RoutineRunsOn::ProjectDefault => {
            let mut fit: Vec<&NodeId> = Vec::new();
            // One that would fit but for an update under way: what the
            // run waits on, when nothing else fits.
            let mut held: Option<Placed> = None;
            for (id, now) in connected {
                let kind_fits = match runs_on {
                    RoutineRunsOn::Kind { node_kind } => rows.nodes.iter().find(|n| &n.id == id).is_some_and(|row| connections::of_kind(node_kind, row, now)),
                    _ => true,
                };
                if !kind_fits {
                    continue;
                }
                match usable(id) {
                    Ok(()) => fit.push(id),
                    Err(placed @ Placed::Wait(..)) if one_shot && updating(now) => {
                        held.get_or_insert(placed);
                    }
                    Err(_) => {}
                }
            }
            fit.sort();
            match sticky.filter(|node| fit.contains(node)).or_else(|| fit.first().copied()) {
                Some(node) => Placed::Node(node.clone()),
                None => held.unwrap_or_else(|| {
                    Placed::Wait(
                        match runs_on {
                            RoutineRunsOn::Kind { node_kind } => format!("no {node_kind} machine that serves its work is connected"),
                            _ => "no machine that serves its work is connected".into(),
                        },
                        None,
                    )
                }),
            }
        }
    }
}

/// A watcher's fingerprint: what it runs and how, so a line or a state
/// said of an older one is told apart.
pub fn watch_fingerprint(watch: &RoutineWatch) -> String {
    let text = serde_json::to_string(watch).unwrap_or_default();
    Sha256::digest(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// What a watcher's lines carry together, one per line, oldest first,
/// within [`ROUTINE_PAYLOAD_MAX`], with how many were left out.
pub fn watch_payload(payloads: &[String], dropped: u32) -> Option<String> {
    let note = |n: u32| format!("[{n} more line{} left out]", if n == 1 { "" } else { "s" });
    let mut kept: Vec<&str> = Vec::new();
    let mut size = 0;
    let mut dropped = dropped;
    for line in payloads {
        // Room for the note, should one be needed.
        if size + line.len() + 1 + 40 > ROUTINE_PAYLOAD_MAX {
            dropped += 1;
            continue;
        }
        size += line.len() + 1;
        kept.push(line);
    }
    let mut text = kept.join("\n");
    if dropped > 0 {
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(&note(dropped));
    }
    let (text, _) = truncate_utf8(&text, ROUTINE_PAYLOAD_MAX);
    (!text.trim().is_empty()).then(|| text.to_owned())
}

/// What an event's structured parts are, for an `on` routine's filter.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EventParts {
    pub channel: Option<String>,
    pub labels: Vec<String>,
    pub state: Option<String>,
    pub actor_kind: Option<String>,
}

impl EventParts {
    pub fn matches(&self, filter: Option<&RoutineEventFilter>) -> bool {
        filter.is_none_or(|f| f.matches(self.channel.as_deref(), &self.labels, self.state.as_deref(), self.actor_kind.as_deref()))
    }
}

/// An actor's kind as a filter names it; none for a routine, which never
/// sets one off.
pub fn actor_kind(actor: &Actor) -> Option<&'static str> {
    match actor {
        Actor::Member { .. } => Some("member"),
        Actor::Thread { .. } => Some("thread"),
        Actor::Hub => Some("hub"),
        Actor::Outside { .. } => Some("outside"),
        Actor::Page { .. } => Some("page"),
        Actor::Routine { .. } => None,
    }
}

/// Labels as a filter matches them: each key, and each `key=value`.
fn labels_of(labels: &BTreeMap<String, String>) -> Vec<String> {
    let mut out = Vec::new();
    for (key, value) in labels {
        out.push(key.clone());
        if !value.is_empty() {
            out.push(format!("{key}={value}"));
        }
    }
    out
}

/// A value's words, for a state: a string, or a tagged object's tag.
fn state_words(value: &serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::String(s) => Some(s.clone()),
        serde_json::Value::Object(map) => ["state", "kind"].iter().find_map(|k| map.get(*k).and_then(|v| v.as_str()).map(str::to_owned)),
        _ => None,
    }
}

/// The keys of an event's detail that hold a machine and nothing else: the
/// one work runs on, what it may read there, where it is pinned.
const MACHINE_KEYS: &[&str] = &["node", "turn_node", "turn_vm_host", "node_paths", "folder_access_machines", "runs_at"];

/// The keys that say where something runs: a machine (`node:<nod_…>`,
/// `vm:<nod_…>`), or a sandbox, a place or a kind of node, which names none.
const WHERE_KEYS: &[&str] = &["target", "discussion_target", "runs_on"];

/// Whether what a key of [`WHERE_KEYS`] says names a machine.
fn names_a_machine(value: &serde_json::Value) -> bool {
    match value {
        serde_json::Value::String(text) => text.starts_with("node:") || text.starts_with("vm:") || text.contains(NodeId::PREFIX),
        serde_json::Value::Object(fields) => fields.contains_key("node") || fields.get("kind").is_some_and(|kind| kind == "node"),
        serde_json::Value::Array(items) => items.iter().any(names_a_machine),
        _ => false,
    }
}

/// An event's detail with no machine named in it. What a routine is given
/// is written into the message it queues (`threads.queued[].text`) or the
/// task it files (`items.body`), which a View reads as it was written, so a
/// machine is left out here: a key that holds one ([`MACHINE_KEYS`], one of
/// [`WHERE_KEYS`] that names one, or one that is itself a machine's id)
/// goes, and an id in any other words reads as a View reads it in the
/// record's own ([`gate_unnamed`]: `job.remote:machine:…`, "a machine").
fn machineless(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::String(text) if text.contains(NodeId::PREFIX) || text.starts_with(REMOTE_COMMAND_KEY) => *text = gate_unnamed(text),
        serde_json::Value::Array(items) => items.iter_mut().for_each(machineless),
        serde_json::Value::Object(fields) => {
            fields.retain(|key, value| !MACHINE_KEYS.contains(&key.as_str()) && !(WHERE_KEYS.contains(&key.as_str()) && names_a_machine(value)) && machine_ids_unsaid(key) == *key);
            fields.values_mut().for_each(machineless);
        }
        _ => {}
    }
}

/// What a routine is given of an event, within [`ROUTINE_PAYLOAD_MAX`]: the
/// event, the row it is about, its parts and its detail, none of them
/// naming a machine ([`machineless`]; a machine's own row is told by its
/// kind, its id as [`A_MACHINE`]), and `extra` as people wrote it (a board
/// post's words and labels, an item's or an ask's title), which a View
/// reads on its own row. The detail is cut to size only once no id is left
/// in it, so none is left there in part.
fn payload_of(ev: &Event, parts: &EventParts, extra: serde_json::Map<String, serde_json::Value>) -> String {
    let mut detail = ev.detail.clone();
    machineless(&mut detail);
    let detail_text = detail.to_string();
    if detail_text.len() > ROUTINE_DETAIL_MAX {
        detail = serde_json::Value::String(truncate_utf8(&detail_text, ROUTINE_DETAIL_MAX).0.to_owned());
    }
    let row = if ev.row.kind == RowKind::Node { A_MACHINE.to_owned() } else { machine_ids_unsaid(&ev.row.id) };
    let mut told = serde_json::json!({ "channel": parts.channel, "labels": parts.labels, "state": parts.state });
    machineless(&mut told);
    let mut payload = serde_json::json!({
        "event": ev.kind.as_str(),
        "seq": ev.seq,
        "row": { "kind": ev.row.kind, "id": row },
        "actor": parts.actor_kind,
        "channel": told["channel"],
        "labels": told["labels"],
        "state": told["state"],
        "detail": detail,
    });
    if let Some(fields) = payload.as_object_mut() {
        fields.extend(extra);
    }
    bounded_payload(&payload.to_string()).0
}

/// A routine an event may set off.
#[derive(Clone, Debug)]
struct OnRoutine {
    id: RoutineId,
    event: String,
    filter: Option<RoutineEventFilter>,
}

/// Whether an event is the record's own bookkeeping of a thing moving to
/// its compartment's wall (`"rewalled": true`): no routine is set off by
/// it, so an upgrade's burst of them starts nothing.
fn rewalled(ev: &Event) -> bool {
    ev.detail.get("rewalled").and_then(serde_json::Value::as_bool) == Some(true)
}

/// Whether an event is a deliverable there already linked to (or moved
/// to) an outcome (`deliverable.registered` with `"linked": true`): no
/// bytes changed and nothing new was registered, so no routine on
/// `deliverable.registered` is set off by it.
fn linked(ev: &Event) -> bool {
    ev.kind == EventKind::DeliverableRegistered && ev.detail.get("linked").and_then(serde_json::Value::as_bool) == Some(true)
}

fn same_name(a: &str, b: &str) -> bool {
    let norm = |s: &str| s.split_whitespace().map(str::to_lowercase).collect::<Vec<_>>().join(" ");
    norm(a) == norm(b)
}

/// What each work's secrets are, read once: by project, or none for work
/// outside projects.
pub(crate) type Reached = HashMap<Option<ProjectId>, (HashMap<String, bool>, bool)>;

/// A watcher sent to a node.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Assigned {
    node: NodeId,
    fingerprint: String,
}

/// A gate or script sent to a node, until it answers.
#[derive(Clone, Debug)]
struct InFlight {
    routine: RoutineId,
    node: NodeId,
    stage: RunStage,
    mode: GateMode,
    sent_at: Millis,
    deadline: Millis,
    /// When its node went away, while it is away.
    down_since: Option<Millis>,
    /// Why the hub cancelled it, when it did.
    cancelled: Option<String>,
}

/// A due gate or script with nowhere to run yet.
#[derive(Clone, Debug)]
struct Waiting {
    stage: RunStage,
    since: Millis,
    why: String,
}

struct Worker {
    record: Record,
    nodes: Nodes,
    keys: Arc<Keys>,
    clock: Arc<dyn Clock>,
    /// The owner's own plugins: a trigger or a gate's call runs on an
    /// approved one as on a built-in, never on one in test.
    plugins: Arc<crate::custom_plugins::CustomPlugins>,
    /// Command ids of this start, so none repeats one an earlier start sent.
    boot: String,
    n: u64,
    /// `on` routines that run, kept from the record.
    on: Vec<OnRoutine>,
    /// Watchers and the node each is sent to.
    watchers: HashMap<RoutineId, Assigned>,
    /// The node a routine's watcher was last sent to, once it runs nowhere:
    /// its stop is still taken from there.
    last_node: HashMap<RoutineId, NodeId>,
    /// What each node was last told to run, as a digest, under the welcome
    /// (`NodeNow::welcomes`) of the connection it was told on: a newer
    /// welcome is a connection that was told nothing yet, so it is told
    /// afresh; the same one is never told the same twice ([`sync_due`]).
    synced: HashMap<NodeId, (u64, String)>,
    /// Raised to start a watcher afresh.
    nonces: HashMap<RoutineId, u64>,
    /// A watcher said broken (or its secrets refused), by what was said, so
    /// it is said once.
    said_broken: HashMap<RoutineId, String>,
    /// A watcher said waiting for a node, by why.
    said_waiting: HashMap<RoutineId, String>,
    /// Why what an integration trigger's place may use could not be read, as
    /// the hub's log last said it ([`log_once`]): said there once, while it
    /// stands. The whole line, so a routine moved to another integration that
    /// does not read for the same reason is said again.
    said_unreadable: HashMap<RoutineId, String>,
    /// The same of what a thread may use of a subscription's integration, by
    /// the subscription.
    said_unreadable_subs: HashMap<String, String>,
    /// The newest line taken of each watcher on each node: its instance and
    /// its seq.
    lines: HashMap<(RoutineId, NodeId), (u64, u64)>,
    /// The newest instance whose state was taken, on each node.
    states: HashMap<(RoutineId, NodeId), u64>,
    in_flight: HashMap<RunId, InFlight>,
    waiting: HashMap<RunId, Waiting>,
    /// Gates and scripts a stopped hub left running: never sent again, and
    /// ended by what their node says of them, else failed once
    /// `recovered_until` passes.
    recovered: HashMap<RunId, Recovered>,
    /// The record's revision as the hub started, before its tick ran.
    start_rev: pill_proto::Revision,
    /// When the hub started, and when recovered runs stop waiting.
    started: Millis,
    recovered_until: Millis,
    /// Each watcher's environment as last read, by its fingerprint: read
    /// again when secrets or what they reach change.
    envs: HashMap<RoutineId, (String, EnvRead)>,
    /// A gate's or script's end the record refused only because it was
    /// frozen for a hub move, by its command id: sent again on each tick
    /// once it thaws, so the run is never left to be cut.
    pending_finishes: HashMap<String, Command>,
    /// The task's own line, for what it starts off it (a gate's integration
    /// call) to say how it ended.
    tx: Option<mpsc::UnboundedSender<Msg>>,
    /// Gates whose integration call runs now, since when.
    polling: HashMap<RunId, Millis>,
    /// Gates whose integration call ended, its output waiting for the
    /// gate's script to be sent.
    polled: HashMap<RunId, Polled>,
    /// The node each routine's integration trigger was last sent to: told
    /// to forget its cursor and seen items when the routine is removed.
    trigger_hosts: HashMap<RoutineId, NodeId>,
    /// Views' typed data, where the hub runs them: their leases' refresh
    /// watches run beside the routines' own.
    view_contracts: Option<Arc<crate::view_contracts::ViewContracts>>,
    /// The members' lines, where a View's slot is told to list again.
    feed: Option<crate::clients::Lines>,
    /// Integrations' triggers, one for all who listen to the same.
    fans: Fans,
    /// Hosted servers' triggers, which run in this hub, where it offers them.
    tools: Option<crate::mcp_triggers::McpTriggers>,
    /// Threads' live subscriptions, where this hub offers them.
    subscriptions: Option<Arc<Subscriptions>>,
    /// Those that listened as last read: what goes on running while the
    /// hub's file of them cannot be.
    listening: Vec<IntegrationSubscription>,
    /// The threads that hold one now.
    subscribed: HashSet<String>,
    /// When the subscriptions are to be looked at next: the next one's time
    /// is out, or one could not be dealt with before.
    next_look: Option<Millis>,
    /// When each subscription with a [`Msg::SubscriptionDue`] on its way is
    /// told.
    due_soon: HashMap<String, tokio::time::Instant>,
    /// Profiles a removed one's sign-in is being wiped from under now, for the
    /// triggers that wait for it ([`Worker::waits_for_wipe`]).
    wiping: HashSet<ProfileOnNode>,
    /// Routines removed, whose kept state is forgotten once who goes on from
    /// it is worked out.
    removed: Vec<RoutineId>,
    /// Those gone whose watcher's last lines may still come, under the id
    /// another took over.
    late: HashSet<RoutineId>,
    /// The record could not be read as the watchers were last worked out:
    /// they are again on the next tick.
    unsettled: bool,
}

/// The cursor epoch every View's refresh watch is planned under.
const VIEW_REFRESH_EPOCH: &str = "view-contract-refresh-v1";

/// A View's refresh watch's own id: the same for the same machine,
/// provider and trigger on every start (so two Views on one provider share
/// one), and none a routine is ever given (those begin with the time they
/// were made): `rtn_` and the first 16 bytes of
/// `SHA-256("view-contract-refresh-v1|<host>|<provider_ref>|<trigger>")` in
/// Crockford base 32.
pub(crate) fn view_watch_id(host: &NodeId, provider_ref: &str, trigger: &str) -> RoutineId {
    made_id(&format!("{VIEW_REFRESH_EPOCH}|{host}|{provider_ref}|{trigger}"))
}

/// The id a trigger runs under when it runs under no routine's or View's:
/// its own for each time one is made (`mark`, kept with its [`Seat`]), so its
/// node never takes a late word of one that ended for the next, and none a
/// routine is ever given, as [`view_watch_id`].
fn shared_watch_id(key: &str, mark: &str) -> RoutineId {
    made_id(&format!("integration-trigger-shared-v1|{key}|{mark}"))
}

/// `rtn_` and the first 16 bytes of `SHA-256(text)`.
fn made_id(text: &str) -> RoutineId {
    const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
    let digest = Sha256::digest(text.as_bytes());
    let mut first = [0u8; 16];
    first.copy_from_slice(&digest[..16]);
    let value = u128::from_be_bytes(first);
    let text: String = (0..26).map(|at| ALPHABET[((value >> (5 * (25 - at))) & 0x1f) as usize] as char).collect();
    RoutineId::parse(&format!("{}{text}", RoutineId::PREFIX)).expect("26 Crockford characters, the first of 3 bits, are a ULID")
}

/// A program's environment as read, or why it could not be.
type EnvRead = Result<BTreeMap<String, String>, String>;

/// A gate or script a stopped hub left running.
#[derive(Clone, Debug)]
struct Recovered {
    routine: RoutineId,
    stage: RunStage,
    mode: GateMode,
}

/// This hub's boot: when it started and this process's nonce
/// ([`crate::files::process_nonce`]), never its process id, which a hub
/// started again (as PID 1 in a container) would repeat.
fn boot_id(now: Millis) -> String {
    format!("{now:x}.{}", crate::files::process_nonce())
}

/// A command's id: what it is, this hub's boot ([`boot_id`]) and its count.
fn command_id(boot: &str, what: &str, n: u64) -> String {
    format!("routines:{what}:{boot}:{n}")
}

impl Worker {
    fn new(record: Record, nodes: Nodes, keys: Arc<Keys>, clock: Arc<dyn Clock>, start_rev: pill_proto::Revision) -> Worker {
        let boot = boot_id(clock.now());
        Worker {
            record,
            nodes,
            keys,
            clock,
            boot,
            n: 0,
            on: Vec::new(),
            watchers: HashMap::new(),
            last_node: HashMap::new(),
            synced: HashMap::new(),
            nonces: HashMap::new(),
            said_broken: HashMap::new(),
            said_waiting: HashMap::new(),
            said_unreadable: HashMap::new(),
            said_unreadable_subs: HashMap::new(),
            lines: HashMap::new(),
            states: HashMap::new(),
            in_flight: HashMap::new(),
            waiting: HashMap::new(),
            recovered: HashMap::new(),
            start_rev,
            started: 0,
            recovered_until: 0,
            envs: HashMap::new(),
            pending_finishes: HashMap::new(),
            tx: None,
            polling: HashMap::new(),
            polled: HashMap::new(),
            trigger_hosts: HashMap::new(),
            plugins: Arc::new(crate::custom_plugins::CustomPlugins::in_memory()),
            view_contracts: None,
            feed: None,
            fans: Fans::default(),
            tools: None,
            subscriptions: None,
            listening: Vec::new(),
            subscribed: HashSet::new(),
            next_look: None,
            due_soon: HashMap::new(),
            wiping: HashSet::new(),
            removed: Vec::new(),
            late: HashSet::new(),
            unsettled: false,
        }
    }

    async fn run(mut self, mut rx: mpsc::UnboundedReceiver<Msg>) {
        // What the record holds now: the `on` routines, the watchers to run
        // on the nodes already here, and runs a stopped hub left waiting on
        // a gate or a script.
        self.reload_on().await;
        self.recover().await;
        self.reconcile().await;
        // What a stopped hub had gathered and not told.
        let untold = self.subscriptions.as_ref().map(|subs| subs.untold()).transpose().unwrap_or_else(|err| {
            eprintln!("pill-hub: routines: {err}");
            None
        });
        for id in untold.unwrap_or_default() {
            self.tell_in(id, Duration::ZERO);
        }
        while let Some(msg) = rx.recv().await {
            match msg {
                Msg::Events(events) => self.events(events).await,
                Msg::NodeUp => self.node_up().await,
                Msg::NodeDown(node) => self.node_down(node).await,
                Msg::WatchEvent(node, frame) => self.watch_event(node, frame).await,
                Msg::WatchState(node, frame) => self.watch_state(node, frame).await,
                Msg::ScriptResult(node, frame) => self.script_result(node, frame).await,
                Msg::Tick => self.tick().await,
                Msg::SecretsChanged(name) => self.secrets_changed(name).await,
                Msg::Settle(done) => {
                    let _ = done.send(());
                }
                Msg::PollDone(run, end) => self.poll_done(run, end).await,
                Msg::ViewWatchesChanged | Msg::SubscriptionsChanged => self.reconcile().await,
                Msg::ProfileWiped(key) => {
                    self.wiping.remove(&key);
                    self.reconcile().await;
                }
                // One put off or brought forward since is told then.
                Msg::SubscriptionDue(id, at) => {
                    if self.due_soon.get(&id) == Some(&at) {
                        self.due_soon.remove(&id);
                        self.tell(vec![id]).await;
                    }
                }
            }
        }
    }

    fn id(&mut self, what: &str) -> String {
        self.n += 1;
        command_id(&self.boot, what, self.n)
    }

    /// Commits a command of the hub's. A refusal is said, never a secret:
    /// no command here carries one.
    async fn commit(&self, id: String, command: Command) -> Option<pill_proto::Applied> {
        let name = command.name();
        match self.record.hub(id, command).await {
            Ok(applied) => Some(applied),
            Err(refused) => {
                // Invariant 9 and an event out of a routine's reach are the
                // record's to refuse, quietly; so is a word on a watcher its
                // routine no longer runs.
                let quiet = match name {
                    "hub.routine_trigger_event" => matches!(refused, pill_proto::Rejected::NotAllowed { .. } | pill_proto::Rejected::Invalid { .. }),
                    // A late word on a watcher its routine no longer runs,
                    // or of a routine since removed.
                    "hub.routine_watch_state_changed" => matches!(refused, pill_proto::Rejected::Conflict { .. } | pill_proto::Rejected::NotFound { .. }),
                    _ => false,
                };
                if !quiet {
                    eprintln!("pill-hub: routines: {name} was refused: {refused}");
                }
                None
            }
        }
    }

    /// Commits a gate's or script's end. One refused only because the
    /// record is frozen for a hub move is kept and sent again once it thaws
    /// (its id is the run's own, so it ends the run once whoever says it);
    /// any other refusal is said, as [`Worker::commit`].
    async fn commit_finish(&mut self, id: String, command: Command) {
        let name = command.name();
        match self.record.hub(id.clone(), command.clone()).await {
            Ok(_) => {
                self.pending_finishes.remove(&id);
            }
            Err(refused) if crate::record::is_frozen_out(&refused) => {
                if self.pending_finishes.insert(id, command).is_none() {
                    eprintln!("pill-hub: routines: {name} waits for the record to thaw: {refused}");
                }
            }
            Err(refused) => {
                self.pending_finishes.remove(&id);
                eprintln!("pill-hub: routines: {name} was refused: {refused}");
            }
        }
    }

    /// Ends kept while the record was frozen, sent again now it is not.
    async fn retry_finishes(&mut self) {
        if self.pending_finishes.is_empty() || self.record.is_frozen() {
            return;
        }
        let pending: Vec<(String, Command)> = self.pending_finishes.drain().collect();
        for (id, command) in pending {
            self.commit_finish(id, command).await;
        }
    }

    async fn rows(&self) -> Option<(Vec<pill_proto::Routine>, Rows)> {
        let read = self
            .record
            .read(|store| {
                let routines = store.all::<pill_proto::Routine>()?;
                let projects = store.all::<Project>()?;
                let project_compartments = projects.iter().map(|p| (p.id.clone(), p.compartment.clone())).collect();
                Ok((
                    routines,
                    Rows { nodes: store.all::<Node>()?, places: store.all::<Place>()?, projects, compartments: store.all::<Compartment>()?, project_compartments },
                ))
            })
            .await;
        match read {
            Ok(rows) => Some(rows),
            Err(err) => {
                eprintln!("pill-hub: routines: the record could not be read: {err}");
                None
            }
        }
    }

    // ------------------------------------------------------------ events

    async fn events(&mut self, events: Vec<Event>) {
        let mut watchers_changed = false;
        let mut placement_changed = false;
        let mut bumped: HashSet<RoutineId> = HashSet::new();
        let mut due: Vec<(RunId, RunStage)> = Vec::new();
        let mut ended: Vec<RunId> = Vec::new();
        for ev in &events {
            // Only what changes the watchers wanted, or where they may run:
            // never a run's own comings and goings, nor a watcher's word.
            if changes_watchers(ev.kind) {
                watchers_changed = true;
            }
            if !self.subscribed.is_empty() && touches_subscriber(ev, &self.subscribed) {
                placement_changed = true;
            }
            if places_programs(ev.kind) || answers_secret(ev) {
                placement_changed = true;
                if reaches_secrets(ev.kind) || answers_secret(ev) {
                    self.envs.clear();
                }
            }
            match ev.kind {
                // Turned on again: a watcher its node gave up on starts
                // afresh.
                EventKind::RoutineTurnedOn => {
                    if let Some(routine) = routine_of(ev) {
                        bumped.insert(routine);
                    }
                }
                // Changed: whether it waits, and why, is said afresh.
                EventKind::RoutineUpdated => {
                    if let Some(routine) = routine_of(ev) {
                        self.said_waiting.remove(&routine);
                    }
                }
                EventKind::RoutineRemoved => self.removed.extend(routine_of(ev)),
                EventKind::RoutineGateDue | EventKind::RoutineScriptDue => {
                    let Some(run) = ev.detail.get("run").and_then(|r| r.as_str()).and_then(|r| RunId::parse(r).ok()) else { continue };
                    let stage = if ev.kind == EventKind::RoutineGateDue { RunStage::Gate } else { RunStage::Script };
                    due.push((run, stage));
                }
                // The record ended a run (cut, abandoned, ended at once): what
                // the hub still runs of it is no longer wanted.
                EventKind::RunEnded | EventKind::RunMissed | EventKind::RunSkipped if ev.row.kind == RowKind::Run => {
                    ended.extend(RunId::parse(&ev.row.id).ok());
                }
                _ => {}
            }
        }
        for run in ended {
            self.forget_run(&run);
        }
        for routine in bumped {
            *self.nonces.entry(routine.clone()).or_default() += 1;
            self.said_broken.remove(&routine);
            // Turned on again its health starts afresh (`Stopped`): a wait is
            // said again, even for the same reason.
            self.said_waiting.remove(&routine);
            self.envs.remove(&routine);
        }
        if watchers_changed {
            self.reload_on().await;
        }
        // Record events that set `on` routines off, before anything this
        // commits adds more.
        self.dispatch_on(&events).await;
        for (run, stage) in due {
            self.due(run, stage).await;
        }
        if watchers_changed || placement_changed {
            self.cancel_unwanted().await;
            self.reconcile().await;
        }
    }

    /// Lets go of routines removed, once the watchers are worked out without
    /// them ([`Worker::reconcile`]).
    fn forget_removed(&mut self) {
        for routine in std::mem::take(&mut self.removed) {
            if let Some(host) = self.trigger_hosts.remove(&routine) {
                // Handed on to those who still listen, or kept for those who
                // are to go on from it: nothing to forget.
                if !self.fans.handed_on(&routine) && !self.fans.keeps(&routine) {
                    self.clear_trigger_state(host, &routine);
                }
            }
            self.prune(&routine);
        }
    }

    /// A removed routine's integration trigger: its node forgets the cursor
    /// and the seen items it kept for it. Said once, off the task; a node
    /// away now forgets them itself once they have gone unused long enough.
    fn clear_trigger_state(&self, host: NodeId, routine: &RoutineId) {
        if runs_in_hub(&host) {
            if let Some(tools) = &self.tools {
                tools.forget(routine);
            }
            return;
        }
        let files = self.nodes.files();
        let op = IntegrationOp::TriggerStateClear { routine: routine.to_string() };
        tokio::spawn(async move {
            // Away, or older: it forgets them itself once unused long enough.
            let _ = files.integration(&host, op, Duration::from_secs(15)).await;
        });
    }

    /// A run the record ended: cancelled on the node that runs it, and
    /// tracked no more.
    fn forget_run(&mut self, run: &RunId) {
        if let Some(flight) = self.in_flight.remove(run) {
            self.nodes.outbox().send(&flight.node, &HubFrame::RoutineScriptCancel(RoutineScriptCancel { run: run.clone() }));
        }
        self.waiting.remove(run);
        self.recovered.remove(run);
        self.polling.remove(run);
        self.polled.remove(run);
        // Ended by the record already: an end still to be sent is moot.
        for stage in [RunStage::Gate, RunStage::Script] {
            self.pending_finishes.remove(&finished_id(run, stage));
        }
    }

    /// What was kept of a routine that is gone.
    fn prune(&mut self, routine: &RoutineId) {
        self.nonces.remove(routine);
        self.said_broken.remove(routine);
        self.said_waiting.remove(routine);
        self.said_unreadable.remove(routine);
        self.envs.remove(routine);
        // Its last lines may still come, for those who listen on: each is
        // still taken once ([`Fans::hearing`]).
        if self.fans.moved.contains_key(routine) {
            self.late.insert(routine.clone());
        } else {
            self.lines.retain(|(r, _), _| r != routine);
        }
        self.states.retain(|(r, _), _| r != routine);
        self.on.retain(|r| &r.id != routine);
        // Its stop is still taken, quietly, from the node it ran on.
    }

    /// Secrets changed: watchers given the one named (or any, for none)
    /// read theirs afresh and are said again where that changed it. A name
    /// no program may be given (one the hub keeps for itself, an account's
    /// sign-in) changes none; any other may be given under its own name or
    /// another's (`env_secrets`), so every one is read again.
    async fn secrets_changed(&mut self, name: Option<String>) {
        if let Some(name) = &name {
            if !pill_proto::ask::secret_name_ok(name) || crate::way_in::hub_keeps(&self.keys, name).unwrap_or(false) {
                return;
            }
        }
        self.envs.clear();
        self.reconcile().await;
    }

    async fn reload_on(&mut self) {
        let read = self.record.read(|store| store.all::<pill_proto::Routine>()).await;
        let Ok(routines) = read else { return };
        self.on = routines
            .into_iter()
            .filter(|r| matches!(r.state, RoutineState::On | RoutineState::Test) && r.does.runs_here())
            .filter_map(|r| match &r.when {
                RoutineWhen::On { event, filter, .. } => Some(OnRoutine { id: r.id.clone(), event: event.clone(), filter: filter.clone() }),
                _ => None,
            })
            .collect();
    }

    /// Sets off each `on` routine whose event this is and whose filter
    /// matches it. Never for an event about a run or a routine, nor one a
    /// routine made (invariant 9); the record checks that again, and
    /// everything else.
    async fn dispatch_on(&mut self, events: &[Event]) {
        if self.on.is_empty() {
            return;
        }
        for ev in events {
            let kind = ev.kind.as_str();
            if kind.starts_with("run.") || kind.starts_with("routine.") || rewalled(ev) || linked(ev) {
                continue;
            }
            let Some(actor) = actor_kind(&ev.actor) else { continue };
            let named: Vec<OnRoutine> = self.on.iter().filter(|r| same_name(&r.event, kind)).cloned().collect();
            if named.is_empty() {
                continue;
            }
            let (parts, extra) = self.parts_of(ev, actor).await;
            for routine in named {
                if !parts.matches(routine.filter.as_ref()) {
                    continue;
                }
                let payload = payload_of(&self.told(&routine.id, ev).await, &parts, extra.clone());
                let trigger = RoutineTriggerEvent {
                    routine: routine.id.clone(),
                    event: kind.to_owned(),
                    payload: Some(payload),
                    cause: Some(ev.seq),
                    origin_is_routine: false,
                    channel: parts.channel.clone(),
                    labels: parts.labels.clone(),
                    state: parts.state.clone(),
                    actor_kind: parts.actor_kind.clone(),
                };
                self.commit(format!("routine-on:{}:{}", routine.id, ev.seq), Command::HubRoutineTriggerEvent(trigger)).await;
            }
        }
    }

    /// An event as one routine is told it, before its payload is made and cut
    /// to size ([`payload_of`]): an item's names no thread or source that
    /// routine's work does not see
    /// (`SqliteStore::event_told_to_routine`). Worked out for each routine,
    /// as each has its own sight. Where that cannot be read, the detail is
    /// left out (it fails closed).
    async fn told(&self, routine: &RoutineId, ev: &Event) -> Event {
        let (of, event) = (routine.clone(), ev.clone());
        let detail = match self.record.read(move |store| store.event_told_to_routine(&of, &event)).await {
            Ok(detail) => detail,
            Err(why) => {
                eprintln!("pill-hub: what {routine} may be told of event {} could not be read, so its detail is left out: {why}", ev.seq);
                serde_json::Value::Null
            }
        };
        Event { detail, ..ev.clone() }
    }

    /// An event's parts a filter matches, and what the routine is given of
    /// its row beside them ([`payload_of`]'s `extra`): a board post's words
    /// or an item's title. The parts are the event's as the record keeps it:
    /// a filter matches what it did.
    async fn parts_of(&self, ev: &Event, actor: &str) -> (EventParts, serde_json::Map<String, serde_json::Value>) {
        let mut parts = EventParts { actor_kind: Some(actor.to_owned()), ..EventParts::default() };
        let detail = &ev.detail;
        let text = |key: &str| detail.get(key).and_then(|v| v.as_str()).map(str::to_owned);
        parts.channel = text("path").or_else(|| text("channel")).or_else(|| text("via"));
        parts.state = detail.get("state").and_then(state_words);
        match detail.get("labels").or_else(|| detail.get("set")) {
            Some(serde_json::Value::Object(map)) => {
                let labels: BTreeMap<String, String> = map.iter().map(|(k, v)| (k.clone(), v.as_str().unwrap_or_default().to_owned())).collect();
                parts.labels = labels_of(&labels);
            }
            Some(serde_json::Value::Array(list)) => parts.labels = list.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect(),
            _ => {}
        }
        let mut extra = serde_json::Map::new();
        let id = ev.row.id.clone();
        match ev.row.kind {
            RowKind::BoardPost => {
                if let Ok(Some(post)) = self.record.read(move |store| store.find::<pill_proto::BoardPost>(&id)).await {
                    parts.channel = Some(post.path.clone());
                    let mut labels = labels_of(&post.labels);
                    labels.append(&mut parts.labels);
                    labels.sort();
                    labels.dedup();
                    parts.labels = labels;
                    if let Some(task) = &post.task {
                        parts.state = serde_json::to_value(task.state).ok().as_ref().and_then(state_words).or(parts.state.take());
                    }
                    extra.insert("body".into(), serde_json::Value::String(truncate_utf8(&post.body, 16_384).0.to_owned()));
                    extra.insert("labels".into(), serde_json::to_value(&post.labels).unwrap_or_default());
                }
            }
            RowKind::Item => {
                if let Ok(Some(item)) = self.record.read(move |store| store.find::<pill_proto::Item>(&id)).await {
                    if parts.state.is_none() {
                        parts.state = serde_json::to_value(item.state).ok().as_ref().and_then(state_words);
                    }
                    extra.insert("title".into(), serde_json::Value::String(item.title.clone()));
                }
            }
            RowKind::Ask => {
                if let Ok(Some(ask)) = self.record.read(move |store| store.find::<pill_proto::Ask>(&id)).await {
                    if parts.state.is_none() {
                        parts.state = serde_json::to_value(ask.state).ok().as_ref().and_then(state_words);
                    }
                    extra.insert("title".into(), serde_json::Value::String(ask.title.clone()));
                }
            }
            _ => {}
        }
        (parts, extra)
    }

    // ----------------------------------------------------------- watchers

    async fn node_up(&mut self) {
        // A node back soon after the hub started may be the one that ran
        // what a stopped hub left running: its word is waited for a little
        // longer (never past the recovery window).
        let now = self.clock.now();
        if !self.recovered.is_empty() && now < self.started + RECOVERY_WINDOW_MS {
            self.recovered_until = self.recovered_until.max((now + RECOVERY_GRACE_MS).min(self.started + RECOVERY_WINDOW_MS));
        }
        // What waited for a node may go now.
        self.retry_waiting().await;
        // Its connection is told what it is to run unless a reconcile since
        // its welcome told it already (its `welcomes` is that of the one
        // told): `NodeUp` comes a moment after the node shows connected.
        self.reconcile().await;
    }

    async fn node_down(&mut self, node: NodeId) {
        let now = self.clock.now();
        for flight in self.in_flight.values_mut().filter(|f| f.node == node) {
            flight.down_since.get_or_insert(now);
        }
        self.synced.remove(&node);
        self.reconcile().await;
    }

    /// Tells every node that runs scripts the watchers it is to run, where
    /// that changed or its connection was welcomed since it was last told
    /// ([`sync_due`]), and keeps the record's word on watchers that run
    /// nowhere. Where the record cannot be read nothing changes, and it is
    /// tried again on the next tick.
    async fn reconcile(&mut self) {
        self.unsettled = !self.work_out().await;
        if !self.unsettled {
            self.forget_removed();
        }
    }

    /// [`Worker::reconcile`]'s work: false when the record could not be read,
    /// nothing done.
    async fn work_out(&mut self) -> bool {
        let Some((routines, rows)) = self.rows().await else { return false };
        let connected = self.nodes.connected_now();
        let mut want: BTreeMap<NodeId, Vec<RoutineWatchSpec>> = BTreeMap::new();
        let mut reached: Reached = HashMap::new();
        let mut assigned: HashMap<RoutineId, Assigned> = HashMap::new();
        let mut waits: Vec<(RoutineId, Option<NodeId>, String)> = Vec::new();
        let mut broken: Vec<(RoutineId, Option<NodeId>, String)> = Vec::new();
        // What each live integration trigger's place may do with its
        // profile now, read once: never sent where it is not given.
        let Some(uses) = self.trigger_uses(&routines, &rows).await else { return false };
        // Everyone whose integration trigger is to run now, and what those
        // who only wait listen to: its place is kept for them.
        let Some((mut listening, mut held)) = self.subscribers(&rows, &connected).await else { return false };
        for routine in &routines {
            if let RoutineWhen::IntegrationTrigger(trigger) = &routine.when {
                if routine.state != RoutineState::On || not_live(routine, &rows).is_some() {
                    // Not to run: no reason the hub holds for it stands.
                    self.said_waiting.remove(&routine.id);
                    self.said_broken.remove(&routine.id);
                    self.said_unreadable.remove(&routine.id);
                    continue;
                }
                let placed = self.place_trigger(routine, trigger, uses.get(&routine.id).unwrap_or(&TriggerUse::NotGiven), &rows, &connected).await;
                match placed {
                    TriggerPlaced::Sent(wanted) => {
                        self.said_waiting.remove(&routine.id);
                        self.said_broken.remove(&routine.id);
                        listening.push(*wanted);
                    }
                    TriggerPlaced::Wait(why, node, keys) => {
                        held.extend(keys);
                        // What was said of it before stands no more: said
                        // again, should it come back.
                        self.said_broken.remove(&routine.id);
                        if self.said_waiting.get(&routine.id) != Some(&why) {
                            self.said_waiting.insert(routine.id.clone(), why.clone());
                            waits.push((routine.id.clone(), node, why));
                        }
                    }
                    // Not given, not in the catalog, refused by its manifest:
                    // it waits, said once, and runs again once that changes.
                    TriggerPlaced::Refused(why) => {
                        self.said_waiting.remove(&routine.id);
                        broken.push((routine.id.clone(), None, format!("its integration trigger does not run: {why}")));
                    }
                }
                continue;
            }
            let RoutineWhen::Watch(watch) = &routine.when else { continue };
            // Only a routine that is on runs its watcher: one in test
            // changes nothing, and never starts a program.
            if routine.state != RoutineState::On || not_live(routine, &rows).is_some() {
                // Not to run: a wait said before is over.
                self.said_waiting.remove(&routine.id);
                continue;
            }
            let fingerprint = watch_fingerprint(watch);
            let sticky = self.watchers.get(&routine.id).map(|a| a.node.clone());
            match place(&watch.runs_on, &routine.scope, &rows, &connected, sticky.as_ref(), false) {
                Placed::Node(node) => {
                    let env = match self.envs.get(&routine.id).filter(|(fp, _)| fp == &fingerprint) {
                        Some((_, env)) => env.clone(),
                        None => {
                            let env = self.env_cached(routine, &watch.env_keys, &watch.env_secrets, &mut reached).await;
                            self.envs.insert(routine.id.clone(), (fingerprint.clone(), env.clone()));
                            env
                        }
                    };
                    let env = match env {
                        Ok(env) => env,
                        Err(why) => {
                            broken.push((routine.id.clone(), Some(node), format!("its watcher was not started: {why}")));
                            continue;
                        }
                    };
                    self.said_waiting.remove(&routine.id);
                    want.entry(node.clone()).or_default().push(RoutineWatchSpec {
                        routine: routine.id.clone(),
                        script: watch.script.clone(),
                        fingerprint: fingerprint.clone(),
                        content_sha256: watch.script.content_sha256(),
                        debounce_ms: debounce_or_default(watch.debounce_ms),
                        coalesce: watch.coalesce,
                        env,
                        restart_nonce: self.nonces.get(&routine.id).copied().unwrap_or_default(),
                        integration: None,
                    });
                    assigned.insert(routine.id.clone(), Assigned { node, fingerprint });
                }
                // Waiting for a node (once per why), whether it ran before
                // or never started: no failure, and nothing to back off. A
                // pinned node connected too old (or as a sandbox) is waited
                // for the same: it may come back updated.
                Placed::Wait(why, node) | Placed::Unsupported(why, node) => {
                    if self.said_waiting.get(&routine.id) != Some(&why) {
                        self.said_waiting.insert(routine.id.clone(), why.clone());
                        waits.push((routine.id.clone(), node, why));
                    }
                }
                Placed::Broken(why, node) => broken.push((routine.id.clone(), node, format!("its watcher can never run where it is pinned: {why}"))),
            }
        }
        // Views' refresh watches, beside the routines' own: one per
        // machine, provider and trigger, whatever leases read it.
        listening.extend(self.view_refresh(&rows, &connected).await);
        let existing: HashSet<RoutineId> = routines.iter().map(|routine| routine.id.clone()).collect();
        let resync: HashSet<RoutineId> = routines.iter().filter(|routine| said_stopped(routine)).map(|routine| routine.id.clone()).collect();
        let (sent, reports, forget) = self.seat(listening, &held, &existing, &resync, &connected);
        for (node, spec) in sent {
            want.entry(node).or_default().push(spec);
        }
        // What the hub runs by itself: hosted servers' triggers.
        let hosted = want.remove(&crate::integrations::hub_trigger_host()).unwrap_or_default();
        if let Some(tools) = &mut self.tools {
            tools.sync(hosted).await;
        }
        // Each node that runs scripts is told all it is to run, if that
        // changed (an empty list stops what it runs).
        for (node, now) in &connected {
            if !says(now, CAP_ROUTINE_SCRIPTS) {
                continue;
            }
            let mut watches = want.remove(node).unwrap_or_default();
            lower_for(&mut watches, now);
            watches.sort_by(|a, b| a.routine.cmp(&b.routine));
            let digest = sync_digest(&watches);
            if sync_due(&self.synced, node, now.welcomes, &digest) {
                if self.nodes.outbox().send(node, &HubFrame::RoutineWatchSync(RoutineWatchSync { watches })) {
                    self.synced.insert(node.clone(), (now.welcomes, digest));
                } else {
                    self.synced.remove(node);
                }
            }
        }
        // Only once those that kept it are told to stop: a poll that ended
        // after would keep it again.
        for (node, id) in forget {
            self.clear_trigger_state(node, &id);
        }
        let online: HashSet<&NodeId> = connected.iter().map(|(id, _)| id).collect();
        self.synced.retain(|node, _| online.contains(node));
        // A watcher no longer sent anywhere is still heard stopping from the
        // node it ran on.
        for (routine, was) in &self.watchers {
            if !assigned.contains_key(routine) {
                self.last_node.insert(routine.clone(), was.node.clone());
            }
        }
        for routine in assigned.keys() {
            self.last_node.remove(routine);
        }
        self.watchers = assigned;
        for (routine, node, reason) in waits {
            let id = self.id("watch-waiting");
            self.commit(id, Command::HubRoutineWatchStateChanged(RoutineWatchStateChanged { routine, report: RoutineWatchReport::Waiting { node, reason } })).await;
        }
        for (routine, node, why) in broken {
            // Said once, and again once its row no longer says it: it began
            // afresh as the routine changed.
            if self.said_broken.get(&routine) == Some(&why) && !resync.contains(&routine) {
                continue;
            }
            self.said_broken.insert(routine.clone(), why.clone());
            let report = match node {
                // It can never run as it is set up: taken as a crash at
                // once, so the routine turns off and the member is asked,
                // with why (never as though it had kept crashing).
                Some(node) => RoutineWatchReport::Failed { node, error: why, parked: true },
                None => RoutineWatchReport::Waiting { node: None, reason: why },
            };
            let id = self.id("watch-broken");
            self.commit(id, Command::HubRoutineWatchStateChanged(RoutineWatchStateChanged { routine, report })).await;
        }
        // What its node will not say of a routine that began, or stopped,
        // listening to a trigger that runs on for others, or that changed in
        // what its node is not told of.
        for (routine, report) in reports {
            if self.said_waiting.contains_key(&routine) || self.said_broken.contains_key(&routine) {
                continue;
            }
            let id = self.id("watch-shared");
            self.commit(id, Command::HubRoutineWatchStateChanged(RoutineWatchStateChanged { routine, report })).await;
        }
        true
    }

    /// Has the subscriptions, and the routines' triggers, looked at again by
    /// `at`.
    fn look_by(&mut self, at: Millis) {
        self.next_look = Some(self.next_look.map_or(at, |next| next.min(at)));
    }

    /// Threads' subscriptions to run now, and what those that only wait for
    /// their machine listen to; each looked at again by its thread's access
    /// now. One whose time is out is told what gathered for it, then ends;
    /// one whose thread is gone ends unsaid; one whose thread may no longer
    /// use its profile, or whose trigger can no longer run, ends and says
    /// so; one that can no longer be read ends alone. While the hub's file of
    /// them cannot be read, those last known go on. None when the record could
    /// not be (nothing changes this time).
    async fn subscribers(&mut self, rows: &Rows, connected: &[(NodeId, NodeNow)]) -> Option<(Vec<Wanted>, HashSet<String>)> {
        let (mut wanted, mut held) = (Vec::new(), HashSet::new());
        self.next_look = None;
        self.subscribed.clear();
        let Some(subs) = self.subscriptions.clone() else { return Some((wanted, held)) };
        let now = self.clock.now();
        match or_said(subs.active()) {
            Some((listening, unreadable)) => {
                for one in &unreadable {
                    or_said(subscriptions::end_unreadable(&self.record, &subs, one, now).await);
                }
                self.said_unreadable_subs.retain(|id, _| listening.iter().any(|sub| sub.id == *id));
                self.listening = listening;
            }
            None => {
                // No seat is let go for want of who sits in it.
                held.extend(self.fans.seats.keys().cloned());
                self.look_by(now + TELL_AGAIN_MS);
            }
        }
        let known = self.plugins.for_agents();
        let mut asked = Vec::new();
        for sub in self.listening.clone() {
            // Its time is out; or it has every event it was made for, and a
            // hub that stopped never said so.
            let (closing, reached) = (now >= sub.expires_at, sub.max_events.is_some_and(|most| sub.event_count >= most));
            if closing || reached {
                match or_said(subscriptions::tell(&self.record, &subs, &self.plugins, &sub.id, now, closing).await) {
                    Some(Told::Ended) => continue,
                    // The record would not take it now: tried again.
                    _ => self.look_by(now + TELL_AGAIN_MS),
                }
                if closing {
                    continue;
                }
            }
            self.look_by(sub.expires_at);
            self.subscribed.insert(sub.thread.to_string());
            let entry = known.get(&sub.integration).cloned();
            asked.push((sub, entry));
        }
        if asked.is_empty() {
            return Some((wanted, held));
        }
        let read = self
            .record
            .read(move |store| {
                Ok(asked
                    .into_iter()
                    .map(|(sub, entry)| {
                        let stands = subscriptions::standing(store, entry.as_ref(), &sub.thread, &sub.integration, sub.profile_id.as_deref(), now);
                        (sub, entry, stands.map_err(|err| err.to_string()))
                    })
                    .collect::<Vec<_>>())
            })
            .await;
        for (sub, entry, stands) in or_said(read.map_err(|err| err.to_string()))? {
            // One whose own rows cannot be read waits; the rest go on. Its
            // thread is told which integration, the hub's log why.
            let stands = match stands {
                Ok(stands) => {
                    self.said_unreadable_subs.remove(&sub.id);
                    stands
                }
                Err(err) => {
                    self.look_by(now + TELL_AGAIN_MS);
                    log_once(&mut self.said_unreadable_subs, &sub.id, format!("pill-hub: routines: the subscription {} waits: what its thread may use of {} could not be read: {err}", sub.id, sub.integration));
                    let name = entry.as_ref().map_or(sub.integration.as_str(), |entry| entry.name());
                    Standing::Waits(format!("what this thread may use of {name} could not be read from the record: the hub's log says why"))
                }
            };
            let ended = match (stands, entry) {
                (Standing::Given(used), Some(entry)) => {
                    let watch = subscriptions::watch_of(&sub);
                    match crate::integrations::plan_subscription_trigger(&entry, &watch, &used, "", |host| rows.nodes.iter().find(|n| n.id == *host).map(|n| n.os.as_str())) {
                        Err(why) => Some((SubscriptionStatus::Failed, why)),
                        Ok((host, _)) if !runs_in_hub(&host) && !rows.nodes.iter().any(|n| n.id == host && !n.revoked) => Some((SubscriptionStatus::AccessLost, "the machine that keeps its integration is no longer paired".to_owned())),
                        Ok((host, run)) => {
                            let key = watch_key(&host, &run, used.profile.as_ref());
                            let os = rows.nodes.iter().find(|n| n.id == host).map_or("", |n| n.os.as_str());
                            let mut stands = host_state(&host, connected.iter().find(|(id, _)| id == &host).map(|(_, now)| now), os, &run, true, self.tools.is_some());
                            if matches!(stands, HostState::Ready) {
                                if let Some(why) = self.waits_for_wipe(&host, &run, used.profile.as_ref()).await {
                                    stands = HostState::Unable(why.into());
                                }
                            }
                            match stands {
                                HostState::Ready => {
                                    // It runs from here: what it waited for is over.
                                    let listens = self.fans.running.values().any(|fan| fan.listeners.iter().any(|l| l.subscription() == Some(&sub.id)));
                                    or_said(subs.stands(&sub.id, &host, if listens { sub.waiting.as_deref() } else { None }));
                                    wanted.push(Wanted {
                                        listener: Listener::Subscription { id: sub.id.clone(), filter: sub.filter.clone() },
                                        alone: None,
                                        host,
                                        run,
                                        key,
                                        tier: used.access.capability_tier,
                                        filter_fields: filter_fields(&entry, &sub.trigger),
                                    });
                                }
                                HostState::Away(why) | HostState::Unable(why) => {
                                    held.insert(key);
                                    or_said(subs.stands(&sub.id, &host, Some(&why)));
                                }
                            }
                            None
                        }
                    }
                }
                (Standing::Waits(why), entry) => {
                    let confined = entry.as_ref().is_none_or(crate::integrations::trigger_confined);
                    held.insert(key_of(&sub.node, &sub.integration, sub.profile_id.as_deref(), &sub.trigger, &sub.params, confined));
                    or_said(subs.stands(&sub.id, &sub.node, Some(&why)));
                    None
                }
                (Standing::Closed, _) => {
                    or_said(subs.end(&sub.id, SubscriptionStatus::ThreadClosed, now));
                    None
                }
                (Standing::Lost(why), _) => Some((SubscriptionStatus::AccessLost, why)),
                // Never: one with no entry is lost.
                (Standing::Given(_), None) => None,
            };
            if let Some((status, why)) = ended {
                or_said(subscriptions::end_saying(&self.record, &subs, &sub.id, status, &why, now).await);
            }
        }
        Some((wanted, held))
    }

    /// Works out which trigger runs under which id ([`Fans::seat`]), as the
    /// nodes stood when this began, and keeps what came of it: what goes to
    /// each node, what is to be said of routines whose node will not, and
    /// what each is to forget once it has what goes to it.
    fn seat(&mut self, wanted: Vec<Wanted>, held: &HashSet<String>, existing: &HashSet<RoutineId>, resync: &HashSet<RoutineId>, connected: &[(NodeId, NodeNow)]) -> (Sent, Reports, Vec<(NodeId, RoutineId)>) {
        let offered = self.subscriptions.is_some();
        let shares = |node: &NodeId| offered && (runs_in_hub(node) || connected.iter().any(|(id, now)| id == node && says(now, INTEGRATION_TRIGGER_SHARED_FEATURE)));
        let (boot, n) = (self.boot.clone(), &mut self.n);
        let mark = || {
            *n += 1;
            format!("shared@{boot}.{n}")
        };
        let seated = self.fans.seat(wanted, held, existing, resync, shares, mark);
        for (node, spec) in &seated.sent {
            if self.fans.running.get(&spec.routine).is_some_and(|fan| fan.listens(&spec.routine)) {
                self.trigger_hosts.insert(spec.routine.clone(), node.clone());
            }
        }
        for (id, node) in seated.gone {
            self.last_node.insert(id, node);
        }
        for id in self.fans.running.keys() {
            self.last_node.remove(id);
        }
        if let Some(subs) = &self.subscriptions {
            // Together: a hub stopped in between would lose the place of a
            // routine whose seat moved.
            if !seated.seats.is_empty() {
                or_said(subs.keep_seats(&seated.seats));
            }
            for (id, node, why) in &seated.waits {
                or_said(subs.stands(id, node, Some(why)));
            }
        }
        let over: HashSet<RoutineId> = self.late.iter().filter(|id| !self.fans.moved.contains_key(*id)).cloned().collect();
        self.late.retain(|id| !over.contains(id));
        self.lines.retain(|(id, _), _| !over.contains(id));
        (seated.sent, seated.reports, seated.forget)
    }

    /// Has what gathered for a subscription told after `wait`; once, however
    /// often it is asked meanwhile, at the soonest it was asked for.
    fn tell_in(&mut self, id: String, wait: Duration) {
        let Some(tx) = self.tx.clone() else { return };
        let at = tokio::time::Instant::now() + wait;
        if self.due_soon.get(&id).is_some_and(|due| *due <= at) {
            return;
        }
        self.due_soon.insert(id.clone(), at);
        tokio::spawn(async move {
            tokio::time::sleep_until(at).await;
            let _ = tx.send(Msg::SubscriptionDue(id, at));
        });
    }

    /// Tells subscriptions' threads what gathered for them now. One that
    /// ended with it is let go of: its trigger stops if nobody else listens.
    async fn tell(&mut self, ids: Vec<String>) {
        let Some(subs) = self.subscriptions.clone() else { return };
        let mut ended = false;
        for id in ids {
            match subscriptions::tell(&self.record, &subs, &self.plugins, &id, self.clock.now(), false).await {
                Ok(Told::Done) => {}
                Ok(Told::Ended) => ended = true,
                Ok(Told::Later) => self.tell_in(id, Duration::from_millis(TELL_AGAIN_MS as u64)),
                Err(err) => {
                    eprintln!("pill-hub: routines: {err}");
                    self.tell_in(id, Duration::from_millis(TELL_AGAIN_MS as u64));
                }
            }
        }
        if ended {
            self.reconcile().await;
        }
    }

    /// Views' refresh watches to send now, by node: each integration
    /// binding a live lease reads whose adapter names a `refresh` trigger,
    /// held again to its adapter's approved digest and to its View's
    /// place's access now ([`crate::view_contracts::adapter::options_in`]),
    /// planned as a routine's trigger is ([`crate::integrations::plan_trigger`])
    /// but always held in its machine's sandbox (`proxied`, the path check
    /// passed), its `stream` where it has one and it runs, else its `poll`.
    /// One per machine, provider and trigger however many leases read it;
    /// none once the last lease reading it lets go.
    async fn view_refresh(&mut self, rows: &Rows, connected: &[(NodeId, NodeNow)]) -> Vec<Wanted> {
        let Some(contracts) = self.view_contracts.clone() else { return Vec::new() };
        // No lease reads an integration: no adapter is looked at, nor the
        // catalog they are in.
        let watched = contracts.refresh_watches();
        if watched.is_empty() {
            return Vec::new();
        }
        let catalog = contracts.adapter_catalog(&self.plugins);
        let refreshed = |lease: &crate::view_contracts::RefreshLease| {
            let integration = lease.provider_ref.split_once('|').map_or(lease.provider_ref.as_str(), |(i, _)| i);
            catalog.get(integration).and_then(|entry| entry.manifest.adapters.get(lease.contract)).is_some_and(|adapter| adapter.refresh.is_some())
        };
        let leases: Vec<crate::view_contracts::RefreshLease> = watched.into_iter().filter(refreshed).collect();
        if leases.is_empty() {
            return Vec::new();
        }
        let now = self.clock.now();
        // A hosted server's sign-in, where a View may be served from one.
        let tokens = self.tools.is_some().then(|| crate::remote_mcp::RemoteMcpTokenStore::new(self.keys.clone()));
        let found = {
            let catalog = catalog.clone();
            self.record
                .read(move |store| {
                    let mut found = Vec::new();
                    for lease in &leases {
                        let Some(spec) = pill_proto::view_contracts::contract_spec(lease.contract) else { continue };
                        let (options, _) = crate::view_contracts::adapter::options_in(store, &catalog, lease.project.as_ref(), spec, pill_proto::ViewContractMode::ReadOnly, now, tokens.as_ref())?;
                        found.extend(options.into_iter().find(|o| o.provider_ref() == lease.provider_ref && o.adapter.digest() == lease.digest));
                    }
                    Ok(found)
                })
                .await
        };
        let options = match found {
            Ok(options) => options,
            Err(err) => {
                eprintln!("pill-hub: routines: Views' refresh watches could not be read: {err}");
                return Vec::new();
            }
        };
        let mut planned: BTreeMap<(NodeId, String, String), Wanted> = BTreeMap::new();
        for option in options {
            // A hosted server, which no machine runs, is called from here.
            let (Some(refresh), host) = (option.adapter.refresh.clone(), option.host.clone().unwrap_or_else(crate::integrations::hub_trigger_host)) else { continue };
            let provider_ref = option.provider_ref();
            // Its machine paired, here, and able to run it: else it waits for
            // the next sync. This hub always is.
            let machine = match (runs_in_hub(&host), rows.nodes.iter().find(|n| n.id == host && !n.revoked), connected.iter().find(|(id, _)| id == &host)) {
                (true, ..) => None,
                (false, Some(hosting), Some((_, node_now))) => Some((hosting, node_now)),
                _ => continue,
            };
            // At the View's own level, as its reads run.
            let mut access = option.access.clone();
            access.capability_tier = option.tier;
            let used = crate::integrations::RoutineUse { profile: option.profile.clone(), access, owner_proxy: Some(option.proxy_allowed) };
            let profile_id = option.profile.as_ref().map_or_else(|| pill_proto::integrations_exec::DEFAULT_PROFILE.to_owned(), |p| p.slug.clone());
            for trigger_id in [refresh.stream.clone(), refresh.poll.clone()].into_iter().flatten() {
                let key = (host.clone(), provider_ref.clone(), trigger_id.clone());
                if planned.contains_key(&key) {
                    break;
                }
                let watch = pill_proto::IntegrationTriggerWatch { integration_id: option.entry.id.clone(), profile_id: profile_id.clone(), trigger_id, poll_interval_secs: None, debounce_ms: None, coalesce: true, params: BTreeMap::new(), match_filter: None };
                let Ok((at, mut run)) = crate::integrations::plan_trigger(&option.entry, &watch, &used, false, VIEW_REFRESH_EPOCH) else { continue };
                if at != host {
                    continue;
                }
                // A View's caller is elsewhere: a program is always held in
                // its machine's sandbox, its words held to its own folder. An
                // MCP server runs as its sessions do, with no words.
                if run.mcp.is_none() {
                    run.run.proxied = true;
                    // On its machine's own system: a drive-relative `C:x` or
                    // a bare `%NAME%` where it is Windows. Nor its standard
                    // input: it is given none. Said of the check's copy
                    // alone, as the run itself is in the watch's fingerprint.
                    let held = pill_proto::integrations_exec::IntegrationRunSpec { disallow_stdin: true, ..run.run.clone() };
                    if crate::integrations::proxied_path_check_for_os(&held, machine.map(|(hosting, _)| hosting.os.as_str())).is_err() {
                        continue;
                    }
                }
                let os = machine.map_or("", |(hosting, _)| hosting.os.as_str());
                if !matches!(host_state(&host, machine.map(|(_, node_now)| node_now), os, &run, false, self.tools.is_some()), HostState::Ready) || self.waits_for_wipe(&host, &run, used.profile.as_ref()).await.is_some() {
                    continue;
                }
                let spec = RoutineWatchSpec {
                    routine: view_watch_id(&host, &provider_ref, &watch.trigger_id),
                    script: RoutineWatchSpec::trigger_placeholder(),
                    fingerprint: trigger_fingerprint(&watch, &run),
                    content_sha256: None,
                    debounce_ms: debounce_or_default(None),
                    coalesce: true,
                    env: BTreeMap::new(),
                    restart_nonce: 0,
                    integration: Some(run.clone()),
                };
                let wanted = Wanted {
                    listener: Listener::View { provider_ref: provider_ref.clone() },
                    alone: Some(spec),
                    host: host.clone(),
                    key: watch_key(&host, &run, used.profile.as_ref()),
                    tier: used.access.capability_tier,
                    filter_fields: filter_fields(&option.entry, &watch.trigger_id),
                    run,
                };
                planned.insert(key, wanted);
                break;
            }
        }
        planned.into_values().collect()
    }

    /// Whether a node may speak of a routine's watcher: the node it is sent
    /// to, or, once it runs nowhere, the one it ran on last.
    fn speaks_for(&self, routine: &RoutineId, node: &NodeId) -> bool {
        match self.watchers.get(routine) {
            Some(assigned) => &assigned.node == node,
            None => self.last_node.get(routine) == Some(node),
        }
    }

    /// Whether a line of `routine`'s from `node` is new: each is taken once,
    /// in order; never by the state said last, which overtakes lines on the
    /// node's lane.
    fn new_line(&mut self, routine: &RoutineId, node: &NodeId, instance: u64, seq: u64) -> bool {
        let key = (routine.clone(), node.clone());
        if self.lines.get(&key).is_some_and(|taken| (instance, seq) <= *taken) {
            return false;
        }
        self.lines.insert(key, (instance, seq));
        true
    }

    async fn watch_event(&mut self, node: NodeId, frame: RoutineWatchEventFrame) {
        // An integration's trigger: under the id it runs under now, or one
        // it ran under before and still says its last of.
        if let Some(fan) = self.fans.hearing(&frame.routine, &node, &frame.fingerprint) {
            if self.new_line(&frame.routine, &node, frame.instance, frame.seq) {
                self.fan_out(&fan, node, frame).await;
            }
            return;
        }
        // Only from the node it runs on, and only for the watcher it has
        // now: a line of one since changed or moved is dropped.
        let Some(assigned) = self.watchers.get(&frame.routine) else { return };
        if assigned.node != node || assigned.fingerprint != frame.fingerprint {
            return;
        }
        if !self.new_line(&frame.routine, &node, frame.instance, frame.seq) {
            return;
        }
        let id = format!("routine-watch-line:{}:{}:{}:{}", frame.routine, node, frame.instance, frame.seq);
        self.trigger_routine(id, frame.routine, "watch".into(), watch_payload(&frame.payloads, frame.dropped)).await;
    }

    async fn trigger_routine(&self, id: String, routine: RoutineId, event: String, payload: Option<String>) {
        let trigger = RoutineTriggerEvent { routine, event, payload, cause: None, origin_is_routine: false, channel: None, labels: Vec::new(), state: None, actor_kind: None };
        self.commit(id, Command::HubRoutineTriggerEvent(trigger)).await;
    }

    /// Gives a trigger's events to everyone who listens, each by its own
    /// filter: a routine is set off by those that match, a View's leases are
    /// told to list again (nothing of an event reaches it), and a
    /// subscription keeps those that match to tell its thread.
    async fn fan_out(&mut self, fan: &RoutineId, node: NodeId, frame: RoutineWatchEventFrame) {
        let Some((listeners, trigger)) = self.fans.running.get(fan).map(|fan| (fan.listeners.clone(), fan.trigger.clone())) else { return };
        let events: Vec<(String, Option<NormalizedTriggerEvent>)> = frame.payloads.into_iter().map(|line| { let event = serde_json::from_str(&line).ok(); (line, event) }).collect();
        let mut now_due = Vec::new();
        for listener in listeners {
            let matching = events.iter().filter(|(_, event)| is_for(listener.filter(), event.as_ref()));
            match &listener {
                Listener::View { provider_ref } => {
                    if let Some(contracts) = &self.view_contracts {
                        contracts.refresh_triggered(self.feed.as_ref(), provider_ref);
                    }
                }
                Listener::Routine { id, profile, .. } => {
                    let lines: Vec<String> = matching
                        .map(|(line, event)| match event {
                            // Said as this routine names its profile.
                            Some(event) if event.profile_id != *profile => NormalizedTriggerEvent { profile_id: profile.clone(), ..event.clone() }.line(),
                            _ => line.clone(),
                        })
                        .collect();
                    if lines.is_empty() && frame.dropped == 0 {
                        continue;
                    }
                    let mut line = format!("routine-watch-line:{id}:{node}:{}:{}", frame.instance, frame.seq);
                    if *id != frame.routine {
                        line.push_str(&format!(":{}", frame.routine));
                    }
                    self.trigger_routine(line, id.clone(), trigger.clone(), watch_payload(&lines, frame.dropped)).await;
                }
                Listener::Subscription { id, .. } => {
                    let Some(subs) = self.subscriptions.clone() else { continue };
                    let mut gathers = false;
                    for (line, _) in matching {
                        match or_said(subs.take(id, line, self.clock.now())) {
                            Some(Taken::Kept { full: true, .. }) => now_due.push(id.clone()),
                            Some(Taken::Kept { .. }) => gathers = true,
                            Some(Taken::No) | None => {}
                        }
                    }
                    if gathers && !now_due.contains(id) {
                        let wait = or_said(subs.get(id)).flatten().map_or(0, |sub| sub.debounce_ms);
                        self.tell_in(id.clone(), Duration::from_millis(u64::from(wait)));
                    }
                }
            }
        }
        now_due.dedup();
        if !now_due.is_empty() {
            self.tell(now_due).await;
        }
    }

    async fn watch_state(&mut self, node: NodeId, frame: RoutineWatchStateFrame) {
        if let Some(fan) = self.fans.running.get(&frame.routine) {
            if fan.node == node && fan.fingerprint == frame.fingerprint {
                self.fan_state(node, frame).await;
            }
            return;
        }
        // Its own trigger's watcher stopped because it listens through
        // another's: it runs all the same.
        if self.fans.serves(&frame.routine) {
            return;
        }
        if !self.speaks_for(&frame.routine, &node) {
            return;
        }
        if let Some(assigned) = self.watchers.get(&frame.routine) {
            if assigned.fingerprint != frame.fingerprint {
                return;
            }
        }
        // Stopped by the node because the hub took it off while the routine
        // stays on (its profile no longer given, its machine away): the
        // reason the hub said stands, never overwritten by a bare stop.
        let held = self.said_broken.contains_key(&frame.routine) || self.said_waiting.contains_key(&frame.routine);
        if matches!(frame.report, RoutineWatchReport::Stopped { .. }) && !self.watchers.contains_key(&frame.routine) && held {
            return;
        }
        if !self.new_state(&frame.routine, &node, frame.instance) {
            return;
        }
        let routine = frame.routine.clone();
        self.say_state(routine, reported(&node, frame)).await;
    }

    /// Whether what `node` says of a watcher's start is not of an older one.
    fn new_state(&mut self, routine: &RoutineId, node: &NodeId, instance: u64) -> bool {
        let key = (routine.clone(), node.clone());
        if self.states.get(&key).is_some_and(|newest| instance < *newest) {
            return false;
        }
        self.states.insert(key, instance);
        true
    }

    async fn say_state(&mut self, routine: RoutineId, report: RoutineWatchReport) {
        if matches!(report, RoutineWatchReport::Waiting { .. }) {
            self.said_waiting.remove(&routine);
        }
        let id = self.id("watch-state");
        self.commit(id, Command::HubRoutineWatchStateChanged(RoutineWatchStateChanged { routine, report })).await;
    }

    /// How an integration's trigger stands, for everyone who listens: each
    /// routine's row says it ([`for_routine`]), and a subscription what it
    /// waits for. Given up on by its node, it ends the subscriptions, saying
    /// why, and is tried again for the routines without them.
    async fn fan_state(&mut self, node: NodeId, frame: RoutineWatchStateFrame) {
        if !self.new_state(&frame.routine, &node, frame.instance) {
            return;
        }
        let seat = frame.routine.clone();
        let report = reported(&node, frame);
        if let (Some((key, seat)), Some(subs)) = (self.fans.heard(&seat), &self.subscriptions) {
            or_said(subs.put_seat(&key, &seat));
        }
        let Some(fan) = self.fans.running.get_mut(&seat) else { return };
        fan.report = Some(report.clone());
        let (listeners, subscribed) = (fan.listeners.clone(), fan.subscribed());
        let mut ended = false;
        for listener in listeners {
            match listener {
                Listener::Routine { id, .. } => self.say_state(id, for_routine(&report, subscribed)).await,
                Listener::View { .. } => {}
                Listener::Subscription { id, .. } => {
                    let Some(subs) = self.subscriptions.clone() else { continue };
                    match &report {
                        RoutineWatchReport::Failed { error, parked: true, .. } => {
                            or_said(subscriptions::end_saying(&self.record, &subs, &id, SubscriptionStatus::Failed, error, self.clock.now()).await);
                            ended = true;
                        }
                        RoutineWatchReport::Failed { error: why, .. } | RoutineWatchReport::Waiting { reason: why, .. } => {
                            or_said(subs.stands(&id, &node, Some(why)));
                        }
                        RoutineWatchReport::Running { .. } => {
                            or_said(subs.stands(&id, &node, None));
                        }
                        RoutineWatchReport::Starting { .. } | RoutineWatchReport::Stopped { .. } => {}
                    }
                }
            }
        }
        if ended {
            self.reconcile().await;
        }
    }

    // ------------------------------------------------------ gates, scripts

    /// Gates and scripts a stopped hub left running. Each is never sent
    /// again (a script run twice would do twice what it does): the node
    /// that ran it says how it ended once it is back (it cancelled it when
    /// the hub went, and says so, or had finished it), and is waited for
    /// [`RECOVERY_GRACE_MS`]; else the run fails, saying the hub restarted.
    async fn recover(&mut self) {
        let now = self.clock.now();
        self.started = now;
        self.recovered_until = now + RECOVERY_GRACE_MS;
        // Each staged routine with its run, read together.
        let read = self
            .record
            .read(|store| {
                let mut staged = Vec::new();
                for routine in store.all::<pill_proto::Routine>()? {
                    let Some(open) = &routine.running else { continue };
                    if open.stage.is_none() {
                        continue;
                    }
                    let run = store.find::<Run>(open.run.as_str())?;
                    staged.push((routine, run));
                }
                Ok(staged)
            })
            .await;
        let staged = match read {
            Ok(staged) => staged,
            Err(err) => {
                eprintln!("pill-hub: routines: runs a stopped hub left running could not be read: {err}");
                return;
            }
        };
        self.recovered.extend(left_running(staged, self.start_rev));
    }

    /// A run's gate or script is due: sent to its node, kept until it
    /// answers.
    async fn due(&mut self, run: RunId, stage: RunStage) {
        if self.in_flight.contains_key(&run) || self.recovered.contains_key(&run) || self.polling.contains_key(&run) {
            return;
        }
        let of = run.clone();
        let read = self
            .record
            .read(move |store| {
                let Some(row) = store.find::<Run>(of.as_str())? else { return Ok(None) };
                let routine = store.find::<pill_proto::Routine>(row.routine.as_str())?;
                Ok(routine.map(|routine| (row, routine)))
            })
            .await;
        let (row, routine) = match read {
            Ok(Some(found)) => found,
            // Gone: nothing to send.
            Ok(None) => {
                self.waiting.remove(&run);
                return;
            }
            // Not read this time: tried again on the next tick, and failed
            // after the wait should the record stay unreadable.
            Err(err) => {
                eprintln!("pill-hub: routines: the run {run} could not be read: {err}");
                return self.unread(run, stage);
            }
        };
        // Only the run going, at this stage.
        let Some(open) = routine.running.as_ref().filter(|open| open.run == run && open.stage == Some(stage)) else {
            self.waiting.remove(&run);
            return;
        };
        if row.ended.is_some() {
            self.waiting.remove(&run);
            return;
        }
        // Never sent once it may not go on (the record ends it with nothing
        // done), nor once it has waited past what a node could still finish
        // in time (the record cuts it).
        let Some((_, rows)) = self.rows().await else { return self.unread(run, stage) };
        if let Some(why) = not_live(&routine, &rows) {
            return self.fail(&run, stage, GateMode::default(), format!("{} never ran: {why}", what(stage)), None, 0, false).await;
        }
        // A gate whose integration call has come back already waited on
        // that call, not for a node.
        let waited = self.clock.now() - open.stage_since.unwrap_or(open.started);
        if waited > DISPATCH_WAIT_MS + DISCONNECT_GRACE_MS && !self.polled.contains_key(&run) {
            return self.fail(&run, stage, GateMode::default(), format!("{} waited too long to start", what(stage)), None, 0, true).await;
        }
        let (runs_on, script, timeout_ms, (env_keys, env_secrets), mode, given) = match stage {
            RunStage::Gate => {
                let Some(gate) = &routine.gate else {
                    self.waiting.remove(&run);
                    return self.fail(&run, stage, GateMode::default(), "it has no gate to run".into(), None, 0, false).await;
                };
                (gate.runs_on.clone(), gate.script.clone(), gate.timeout(), (gate.env_keys.clone(), gate.env_secrets.clone()), gate.mode, row.trigger.as_ref().and_then(RunTrigger::given))
            }
            RunStage::Script => {
                let RoutineDoes::Script { script, runs_on, timeout_ms, env_keys, env_secrets, .. } = &routine.does else {
                    self.waiting.remove(&run);
                    return self.fail(&run, stage, GateMode::default(), "its script is not configured".into(), None, 0, false).await;
                };
                let given = row.gate_output.clone().or_else(|| row.trigger.as_ref().and_then(RunTrigger::given));
                (runs_on.clone(), script.clone(), timeout_ms.unwrap_or(pill_proto::SCRIPT_TIMEOUT_DEFAULT_MS), (env_keys.clone(), env_secrets.clone()), GateMode::default(), given)
            }
        };
        let connected = self.nodes.connected_now();
        let node = match place(&runs_on, &routine.scope, &rows, &connected, None, true) {
            Placed::Node(node) => node,
            Placed::Wait(why, _) => {
                let now = self.clock.now();
                let since = self.waiting.get(&run).map_or(now, |w| w.since);
                self.waiting.insert(run, Waiting { stage, since, why });
                return;
            }
            // Its node is here and says it cannot run it: waiting would
            // only end the same way, later.
            Placed::Unsupported(why, node) => {
                self.waiting.remove(&run);
                return self.fail(&run, stage, mode, format!("{} cannot run on that node: {why}", what(stage)), node, 0, false).await;
            }
            Placed::Broken(why, _) => {
                self.waiting.remove(&run);
                return self.fail(&run, stage, mode, format!("{} may not run there: {why}", what(stage)), None, 0, false).await;
            }
        };
        // A gate that calls an integration first: the call, then its
        // script with what the call printed, on the node placed for it.
        let mut given = given;
        let mut integration = None;
        if let Some(poll) = routine.gate.as_ref().and_then(|gate| gate.integration_poll.clone()).filter(|_| stage == RunStage::Gate) {
            match self.polled.get(&run).cloned() {
                None => return self.start_poll(run, &routine, poll, node, timeout_ms).await,
                Some(polled) if polled.gate_node != node => {
                    self.polled.remove(&run);
                    let why = "its gate's machine changed while its integration was called: it runs on the next run".to_owned();
                    return self.fail(&run, stage, mode, why, Some(node), 0, true).await;
                }
                Some(polled) => {
                    given = Some(polled.stdout);
                    integration = Some(polled.integration);
                }
            }
        }
        let env = match self.env_of(&routine, &env_keys, &env_secrets).await {
            Ok(env) => env,
            Err(why) => {
                self.waiting.remove(&run);
                self.polled.remove(&run);
                return self.fail(&run, stage, mode, format!("{} was not run: {why}", what(stage)), Some(node), 0, false).await;
            }
        };
        // What set it off, cut at a character so the node never cuts it.
        let given = given.map(|g| bounded_payload(&g).0);
        let frame = HubFrame::RoutineScriptRun(RoutineScriptRun {
            run: run.clone(),
            routine: routine.id.clone(),
            stage: match stage {
                RunStage::Gate => RoutineScriptStage::Gate { mode },
                RunStage::Script => RoutineScriptStage::Script,
            },
            content_sha256: script.content_sha256(),
            script,
            timeout_ms,
            given,
            env,
            integration,
        });
        if !self.nodes.outbox().send(&node, &frame) {
            let now = self.clock.now();
            let since = self.waiting.get(&run).map_or(now, |w| w.since);
            self.waiting.insert(run, Waiting { stage, since, why: "its node went away before it was sent".into() });
            return;
        }
        self.waiting.remove(&run);
        self.polled.remove(&run);
        let now = self.clock.now();
        self.in_flight.insert(
            run,
            InFlight {
                routine: routine.id.clone(),
                node,
                stage,
                mode,
                sent_at: now,
                deadline: now + timeout_ms as Millis + ANSWER_GRACE_MS,
                down_since: None,
                cancelled: None,
            },
        );
    }

    /// A due run the record could not be read for: kept waiting (since when
    /// it first waited), so the tick tries it again and fails it once it has
    /// waited [`DISPATCH_WAIT_MS`], never lost until the record cuts it.
    fn unread(&mut self, run: RunId, stage: RunStage) {
        let now = self.clock.now();
        let since = self.waiting.get(&run).map_or(now, |w| w.since);
        self.waiting.insert(run, Waiting { stage, since, why: "the record could not be read yet".into() });
    }

    async fn retry_waiting(&mut self) {
        let waiting: Vec<(RunId, RunStage)> = self.waiting.iter().map(|(run, w)| (run.clone(), w.stage)).collect();
        for (run, stage) in waiting {
            self.due(run, stage).await;
        }
    }

    /// Ends a run's gate or script as failed, saying why. `infra`: it failed
    /// for its node's or the hub's sake (updating, away, gone silent, a
    /// restart), never its own: the record keeps the run's failure but holds
    /// it against the routine in no way.
    #[allow(clippy::too_many_arguments)]
    async fn fail(&mut self, run: &RunId, stage: RunStage, _mode: GateMode, why: String, node: Option<NodeId>, ms: u64, infra: bool) {
        self.in_flight.remove(run);
        self.waiting.remove(run);
        let why = truncate_utf8(&why, ROUTINE_ERROR_MAX).0.to_owned();
        let command = match stage {
            RunStage::Gate => Command::HubRoutineGateFinished(RoutineGateFinished { run: run.clone(), evaluation: GateEvaluation::Error { message: why }, gate_ms: ms, node, infra }),
            RunStage::Script => Command::HubRoutineScriptFinished(RoutineScriptFinished {
                run: run.clone(),
                exit_code: None,
                timed_out: false,
                duration_ms: ms,
                summary: None,
                error: Some(why),
                node,
                infra,
            }),
        };
        self.commit_finish(finished_id(run, stage), command).await;
    }

    async fn script_result(&mut self, node: NodeId, frame: RoutineScriptResultFrame) {
        let stage = match frame.stage {
            RoutineScriptStage::Gate { .. } => RunStage::Gate,
            RoutineScriptStage::Script => RunStage::Script,
        };
        // One a stopped hub left running: what its node says of it from
        // before, taken from whichever node ran it (this hub never sent it);
        // cancelled, it was cut short by the restart, and is not run again.
        if let Some(left) = self.recovered.get(&frame.run) {
            if left.stage != stage || left.routine != frame.routine {
                return;
            }
            // Only from a node that may have run it: paired, not revoked,
            // and serving the routine's work.
            let Some((routines, rows)) = self.rows().await else { return };
            let Some(routine) = routines.iter().find(|r| r.id == frame.routine) else { return };
            let may_have_run = rows.nodes.iter().any(|n| n.id == node && !n.revoked)
                && connections::serving(&node, &work_of(&routine.scope), &rows.of()) != Serving::No;
            if !may_have_run {
                return;
            }
            let Some(left) = self.recovered.remove(&frame.run) else { return };
            let cancelled = format!("the hub restarted while {} was running: it is not run again", what(stage));
            let command = finished(&frame, node, left.mode, &cancelled);
            self.commit_finish(finished_id(&frame.run, stage), command).await;
            return;
        }
        // Only the node it was sent to answers it, at its stage.
        let Some(flight) = self.in_flight.get(&frame.run) else { return };
        if flight.node != node || flight.stage != stage || flight.routine != frame.routine {
            return;
        }
        let Some(flight) = self.in_flight.remove(&frame.run) else { return };
        // Cut short on its node: in its node's own words when it gave any
        // (`not run: the node is stopping`).
        let cancelled = match (&flight.cancelled, frame.error.as_deref().map(str::trim).filter(|e| !e.is_empty())) {
            (Some(why), _) => format!("cancelled: {why}"),
            (None, Some(said)) => format!("cancelled on its node: {said}"),
            (None, None) => "cancelled on its node: the node went away or stopped while it ran".to_owned(),
        };
        let command = finished(&frame, node, flight.mode, &cancelled);
        self.commit_finish(finished_id(&frame.run, stage), command).await;
    }

    /// Cancels the programs of routines that may no longer go on (turned
    /// off, their project paused or archived), and fails those still
    /// waiting for a node.
    async fn cancel_unwanted(&mut self) {
        if self.in_flight.is_empty() && self.waiting.is_empty() {
            return;
        }
        let Some((routines, rows)) = self.rows().await else { return };
        let why_not = |id: &RoutineId| -> Option<String> {
            match routines.iter().find(|r| &r.id == id) {
                Some(row) => not_live(row, &rows),
                None => Some("it was removed".into()),
            }
        };
        for (run, flight) in self.in_flight.iter_mut() {
            if flight.cancelled.is_some() {
                continue;
            }
            if let Some(why) = why_not(&flight.routine) {
                self.nodes.outbox().send(&flight.node, &HubFrame::RoutineScriptCancel(RoutineScriptCancel { run: run.clone() }));
                flight.cancelled = Some(why);
            }
        }
        let gone: Vec<(RunId, RunStage, String)> = self
            .waiting
            .iter()
            .filter_map(|(run, w)| {
                let routine = routines.iter().find(|r| r.running.as_ref().is_some_and(|open| &open.run == run))?;
                Some((run.clone(), w.stage, not_live(routine, &rows)?))
            })
            .collect();
        for (run, stage, why) in gone {
            self.fail(&run, stage, GateMode::default(), format!("{} never ran: {why}", what(stage)), None, 0, false).await;
        }
    }

    async fn tick(&mut self) {
        // Ends a frozen record refused, first: once it thaws they land
        // before anything else here could end the same run.
        self.retry_finishes().await;
        let now = self.clock.now();
        // What a stopped hub left running, unheard of: it fails, and is not
        // run again.
        if now >= self.recovered_until && !self.recovered.is_empty() {
            let left: Vec<(RunId, Recovered)> = self.recovered.drain().collect();
            for (run, left) in left {
                let why = format!("the hub restarted while {} was running, and its node never said how it ended: it is not run again", what(left.stage));
                self.fail(&run, left.stage, left.mode, why, None, 0, true).await;
            }
        }
        // Runs with nowhere to go: tried again, and failed once they have
        // waited long enough.
        let expired: Vec<(RunId, RunStage, String)> =
            self.waiting.iter().filter(|(_, w)| now - w.since >= DISPATCH_WAIT_MS).map(|(run, w)| (run.clone(), w.stage, w.why.clone())).collect();
        for (run, stage, why) in expired {
            self.fail(&run, stage, GateMode::default(), format!("{} had nowhere to run: {why}", what(stage)), None, 0, true).await;
        }
        if !self.waiting.is_empty() {
            self.retry_waiting().await;
        }
        // Runs a node never answered, or whose node went away.
        let mut late: Vec<(RunId, InFlight, String)> = Vec::new();
        for (run, flight) in &self.in_flight {
            if let Some(down) = flight.down_since {
                if now - down >= DISCONNECT_GRACE_MS {
                    late.push((run.clone(), flight.clone(), "its node disconnected while it was running".into()));
                    continue;
                }
            }
            if now >= flight.deadline {
                late.push((run.clone(), flight.clone(), format!("its node never said how it ended within {} seconds", (flight.deadline - flight.sent_at) / 1_000)));
            }
        }
        for (run, flight, why) in late {
            self.nodes.outbox().send(&flight.node, &HubFrame::RoutineScriptCancel(RoutineScriptCancel { run: run.clone() }));
            // Cancelled by the hub (the routine may not go on, and the record
            // ends it so), or its node went away or silent: no fault of its
            // own either way, as a node's own cancel is (`finished`), and the
            // record words it ("its gate failed: ...").
            let why = match &flight.cancelled {
                Some(cancelled) => format!("cancelled: {cancelled}"),
                None => why,
            };
            self.fail(&run, flight.stage, flight.mode, why, Some(flight.node.clone()), (now - flight.sent_at).max(0) as u64, true).await;
        }
        // A subscription's time is out; or what could not be read before is
        // read again.
        if self.unsettled || self.next_look.is_some_and(|at| now >= at) {
            self.reconcile().await;
        }
    }

    // ------------------------------------------------ integration triggers

    /// What each live integration trigger's place may do with its profile
    /// now, read at once ([`trigger_uses_of`]); none when the record could
    /// not be read (then nothing changes this time).
    async fn trigger_uses(&self, routines: &[pill_proto::Routine], rows: &Rows) -> Option<HashMap<RoutineId, TriggerUse>> {
        let asked: Vec<(RoutineId, Scope, String, String)> = routines
            .iter()
            .filter(|r| r.state == RoutineState::On && not_live(r, rows).is_none())
            .filter_map(|r| r.when.integration_trigger().map(|t| (r.id.clone(), r.scope.clone(), t.integration_id.clone(), t.profile_id.clone())))
            .collect();
        if asked.is_empty() {
            return Some(HashMap::new());
        }
        let now = self.clock.now();
        match self.record.read(move |store| trigger_uses_of(store, asked, now)).await {
            Ok(uses) => Some(uses),
            Err(err) => {
                eprintln!("pill-hub: routines: integration triggers' access could not be read: {err}");
                None
            }
        }
    }

    /// Where a live routine's integration trigger runs now: on the node
    /// that keeps its profile, as the catalog's manifest and its place's
    /// access plan it, while that node is here and runs triggers held in
    /// its own sandbox. Where what it may use could not be read it waits, its
    /// place in what it listens to kept, and is looked at again soon: its
    /// owner is told which integration, the hub's log why.
    async fn place_trigger(&mut self, routine: &pill_proto::Routine, trigger: &IntegrationTriggerWatch, used: &TriggerUse, rows: &Rows, connected: &[(NodeId, NodeNow)]) -> TriggerPlaced {
        if !matches!(used, TriggerUse::Unreadable(_)) {
            self.said_unreadable.remove(&routine.id);
        }
        let used = match used {
            TriggerUse::Given(used) => used,
            TriggerUse::NotGiven => return TriggerPlaced::Refused(crate::integrations::ROUTINE_NOT_GIVEN.to_owned()),
            TriggerUse::Unreadable(err) => {
                self.look_by(self.clock.now() + TELL_AGAIN_MS);
                log_once(&mut self.said_unreadable, &routine.id, format!("pill-hub: routines: {}'s integration trigger waits: what its place may use of {} could not be read: {err}", routine.id, trigger.integration_id));
                let known = self.plugins.for_agents();
                let name = known.get(&trigger.integration_id).map_or(trigger.integration_id.as_str(), |entry| entry.name());
                let why = format!("what its place may use of {name} could not be read from the record: the hub's log says why");
                return TriggerPlaced::Wait(why, None, self.fans.listened(&routine.id));
            }
        };
        // The built-ins and the owner's approved plugins: a routine is never
        // set off one in test.
        let known = self.plugins.for_agents();
        let Some(entry) = known.get(&trigger.integration_id) else {
            return TriggerPlaced::Refused(format!("no integration `{}` in the catalog", trigger.integration_id));
        };
        let epoch = routine.position.clone().unwrap_or_default();
        let (host, run) = match crate::integrations::plan_trigger(entry, trigger, used, routine.gate.is_some(), &epoch) {
            Ok(planned) => planned,
            Err(why) => return TriggerPlaced::Refused(why),
        };
        // This hub calls a hosted server itself: no machine of its own.
        let paired = rows.nodes.iter().find(|n| n.id == host && !n.revoked);
        if !runs_in_hub(&host) && paired.is_none() {
            return TriggerPlaced::Refused("the machine that keeps its integration is no longer paired".into());
        }
        let key = watch_key(&host, &run, used.profile.as_ref());
        match host_state(&host, connected.iter().find(|(id, _)| id == &host).map(|(_, now)| now), paired.map_or("", |n| n.os.as_str()), &run, false, self.tools.is_some()) {
            HostState::Ready => {}
            HostState::Away(why) | HostState::Unable(why) => return TriggerPlaced::Wait(why, Some(host), vec![key]),
        }
        if let Some(why) = self.waits_for_wipe(&host, &run, used.profile.as_ref()).await {
            return TriggerPlaced::Wait(why.into(), Some(host), vec![key]);
        }
        let fingerprint = trigger_fingerprint(trigger, &run);
        let spec = RoutineWatchSpec {
            routine: routine.id.clone(),
            script: RoutineWatchSpec::trigger_placeholder(),
            fingerprint,
            content_sha256: None,
            debounce_ms: debounce_or_default(trigger.debounce_ms),
            coalesce: trigger.coalesce,
            env: BTreeMap::new(),
            restart_nonce: self.nonces.get(&routine.id).copied().unwrap_or_default(),
            integration: Some(run.clone()),
        };
        TriggerPlaced::Sent(Box::new(Wanted {
            listener: Listener::Routine { id: routine.id.clone(), profile: trigger.profile_id.clone(), filter: trigger.match_filter.clone() },
            alone: Some(spec),
            host,
            run,
            key,
            tier: used.access.capability_tier,
            filter_fields: filter_fields(entry, &trigger.trigger_id),
        }))
    }

    /// Why a trigger is to wait, its machine here and able to run it: for
    /// what a removed profile left there under its profile's slug: a poll of
    /// the new one's would go under the old one's sign-in (its own files, or
    /// credentials minted from them). As an agent's call does, it has that
    /// wiped first, now where it was not yet ([`crate::files::Files::may_start`]);
    /// then triggers are worked out again. None where it may go: its machine is
    /// noted as one its `profile` is used on then, or only looked at by a poll
    /// of its program ([`crate::files::Files::starts`]).
    async fn waits_for_wipe(&mut self, host: &NodeId, run: &IntegrationTriggerRun, profile: Option<&pill_proto::IntegrationProfileRow>) -> Option<&'static str> {
        // A hosted server's sign-in is this hub's own.
        if runs_in_hub(host) {
            return None;
        }
        let key: ProfileOnNode = (host.clone(), run.run.integration_id.clone(), run.run.profile.clone());
        let profile = profile.map(|profile| profile.id.clone());
        let (files, what) = (self.nodes.files(), StartedThere::Trigger(run.kind));
        let of = [(key.clone(), profile.clone())];
        match crate::reads::built_on_heap(|| files.starts(&of, what)).await.map(|mut starts| starts.pop()) {
            Ok(Some(Starts::Clean)) => return None,
            Ok(Some(Starts::Gone) | None) => return Some(NOT_THERE),
            Ok(Some(Starts::Owed(_))) => {}
            Err(err) => eprintln!("pill-hub: routines: whether a removed profile's sign-in is still on {host} could not be read: {err}"),
        }
        if let Some(tx) = self.tx.clone().filter(|_| self.wiping.insert(key.clone())) {
            tokio::spawn(async move {
                if let Err(why) = crate::reads::built_on_heap(|| files.may_start(&key, profile.as_ref(), what)).await {
                    eprintln!("pill-hub: routines: {}'s triggers on profile {} wait: {}", key.1, key.2, why.into_message());
                    tokio::time::sleep(WIPE_AGAIN).await;
                }
                let _ = tx.send(Msg::ProfileWiped(key));
            });
        }
        Some(NOT_WIPED)
    }

    // ------------------------------------------- a gate's integration call

    /// A gate that calls an integration first (`integration_poll`): the
    /// call is planned for the routine's place and run on the node that
    /// keeps the profile, off this task; its end comes back as
    /// [`Msg::PollDone`].
    async fn start_poll(&mut self, run: RunId, routine: &pill_proto::Routine, poll: pill_proto::IntegrationPollSpec, gate_node: NodeId, timeout_ms: u64) {
        let (scope, now) = (routine.scope.clone(), self.clock.now());
        let (integration, profile) = (poll.integration_id.clone(), poll.profile_id.clone());
        let at = pill_proto::EffectiveRuntime::Node { node: gate_node.clone() };
        let read = self.record.read(move |store| poll_use(store, &scope, &integration, &profile, &at, now));
        let (used, planned) = match read.await {
            Ok(Some(found)) => found,
            Ok(None) => {
                let why = format!("its integration call may not run: {}", crate::integrations::ROUTINE_NOT_GIVEN);
                return self.fail(&run, RunStage::Gate, GateMode::Output, why, None, 0, false).await;
            }
            Err(err) => {
                eprintln!("pill-hub: routines: a gate's integration could not be read: {err}");
                return self.unread(run, RunStage::Gate);
            }
        };
        let known = self.plugins.for_agents();
        let Some(entry) = known.get(&poll.integration_id) else {
            let why = format!("its integration call may not run: no integration `{}` in the catalog", poll.integration_id);
            return self.fail(&run, RunStage::Gate, GateMode::Output, why, None, 0, false).await;
        };
        let (host, spec) = match crate::integrations::plan_routine_poll(entry, &poll, &used, &gate_node) {
            Ok(planned) => planned,
            Err(why) => return self.fail(&run, RunStage::Gate, GateMode::Output, format!("its integration call may not run: {why}"), None, 0, false).await,
        };
        // Held again on the hosting machine's own system (`#51068` N2): a
        // drive-relative `C:x` or a bare `%NAME%` where it is Windows. A
        // record not read leaves it to the node, which checks again.
        if spec.proxied {
            let asked = host.clone();
            let host_os = self.record.read(move |store| Ok(store.find::<pill_proto::Node>(asked.as_str())?.map(|node| node.os))).await.ok().flatten();
            if let Err(why) = crate::integrations::proxied_path_check_for_os(&spec, host_os.as_deref()) {
                return self.fail(&run, RunStage::Gate, GateMode::Output, format!("its integration call may not run: {why}"), None, 0, false).await;
            }
        }
        let Some(tx) = self.tx.clone() else {
            return self.fail(&run, RunStage::Gate, GateMode::Output, "its integration call may not run: the hub's routines are not running".into(), None, 0, false).await;
        };
        self.waiting.remove(&run);
        self.polling.insert(run.clone(), self.clock.now());
        let integration = RoutineScriptIntegration { integration_id: poll.integration_id.clone(), profile_id: poll.profile_id.clone() };
        let files = self.nodes.files();
        tokio::spawn(async move {
            let began = std::time::Instant::now();
            let op = IntegrationOp::Exec { run: spec, timeout_ms, max_output_bytes: ROUTINE_PAYLOAD_MAX, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default(), input_files: Vec::new(), input_spool: None };
            let answer = files.integration_checked_planned(&host, &planned, op, Duration::from_millis(timeout_ms) + crate::integrations::ANSWER_GRACE).await;
            let ms = u64::try_from(began.elapsed().as_millis()).unwrap_or(u64::MAX);
            let _ = tx.send(Msg::PollDone(run, PollEnd { host, gate_node, integration, ms, result: poll_result(answer) }));
        });
    }

    /// A gate's integration call ended: a failure fails the run's gate
    /// (loudly, as a gate's own failure does); nothing printed skips it
    /// with no script run and no agent woken; else what it printed goes to
    /// the gate's script, on the node it was placed on.
    async fn poll_done(&mut self, run: RunId, end: PollEnd) {
        // Ended by the record meanwhile: nothing more to do.
        if self.polling.remove(&run).is_none() {
            return;
        }
        let stdout = match end.result {
            Ok(stdout) => stdout,
            // Its machine away, gone or silent: no failure of the routine's.
            Err(PollFailed { why, infra }) => return self.fail(&run, RunStage::Gate, GateMode::Output, why, Some(end.host), end.ms, infra).await,
        };
        if stdout.trim().is_empty() {
            let command = Command::HubRoutineGateFinished(RoutineGateFinished {
                run: run.clone(),
                evaluation: GateEvaluation::Skipped { reason: Some("its integration call found nothing".into()) },
                gate_ms: end.ms,
                node: Some(end.host),
                infra: false,
            });
            return self.commit_finish(finished_id(&run, RunStage::Gate), command).await;
        }
        self.polled.insert(run.clone(), Polled { stdout, gate_node: end.gate_node, integration: end.integration });
        self.due(run, RunStage::Gate).await;
    }

    // ------------------------------------------------------------ secrets

    /// The environment a routine's program is given: each name's secret,
    /// read from the hub's keys now, under its own name (`env_keys`) or
    /// under a variable of another name (`env_secrets`). Refused, by name,
    /// for a name no program may have, a secret the hub keeps for itself,
    /// one the routine's work may not reach, or one not kept; never run
    /// without.
    async fn env_of(&self, routine: &pill_proto::Routine, names: &[String], aliased: &BTreeMap<String, String>) -> Result<BTreeMap<String, String>, String> {
        self.env_cached(routine, names, aliased, &mut HashMap::new()).await
    }

    /// As [`Worker::env_of`], what each work reaches read once per `seen`.
    async fn env_cached(&self, routine: &pill_proto::Routine, names: &[String], aliased: &BTreeMap<String, String>, seen: &mut Reached) -> Result<BTreeMap<String, String>, String> {
        if names.is_empty() && aliased.is_empty() {
            return Ok(BTreeMap::new());
        }
        let project = match &routine.scope {
            Scope::Project { project } => Some(project.clone()),
            Scope::Workspace => None,
        };
        if !seen.contains_key(&project) {
            let reached = crate::reads::secret_uses_of_work(&self.record, &self.keys, project.as_ref()).await?;
            seen.insert(project.clone(), reached);
        }
        let Some(reached) = seen.get(&project) else { return Err("its secrets could not be read".into()) };
        secret_env(&self.keys, reached, names, aliased, None)
    }
}

/// The environment kept secrets make for a work that reaches `reached`
/// (each secret's name with whether the work reaches it, and whether it
/// reaches the workspace's own: `reads::secret_uses_of_work` for a routine,
/// `reads::secret_uses_of_thread` for a job): each secret named in `names`
/// under its own name, and each in `aliased` under its variable's name,
/// read from the hub's keys now. A routine's programs and a job are given
/// theirs so, by the same rules: every variable's name one a program may
/// have ([`pill_proto::validate_env_secrets`]); never a secret the hub keeps
/// for itself (`way_in::hub_keeps`: by its name, a provider's, a channel's,
/// a Git account's or an MCP server's key it chose the name of, or a
/// sign-in it holds); each within the work's reach, kept and readable, with
/// no NUL, and all of them within [`ENV_MAX`]. Refused by the secret's name
/// alone, never with a value; one out of the work's reach is refused as one
/// not kept is, so no work learns a name a wall keeps from it.
///
/// With a Vault password on, each is given only as `unlocked` has it: what
/// the owner unlocked for this one job (`crate::vault_unlock`). What runs
/// with no owner's unlock of its own (a routine's programs, a View's
/// actions, a check) names none, and is given none.
pub(crate) fn secret_env(keys: &Keys, reached: &(HashMap<String, bool>, bool), names: &[String], aliased: &BTreeMap<String, String>, unlocked: Option<&crate::vault_unlock::JobUnlocks>) -> Result<BTreeMap<String, String>, String> {
    let mut env = BTreeMap::new();
    if names.is_empty() && aliased.is_empty() {
        return Ok(env);
    }
    pill_proto::validate_env_secrets(names, aliased)?;
    let pairs: Vec<(&str, &str)> = names.iter().map(|name| (name.as_str(), name.as_str())).chain(aliased.iter().map(|(var, name)| (var.as_str(), name.as_str()))).collect();
    let hub_own = |name: &str| format!("`{name}` is a secret the hub keeps for itself: it is never given to a job or a routine");
    let not_kept = |name: &str| format!("no secret `{name}` is kept");
    // The hub's own by name alone: refused whatever is kept.
    for (_, name) in &pairs {
        if crate::way_in::hub_reserved_name(name) {
            return Err(hub_own(name));
        }
    }
    let (uses, unowned) = reached;
    let vault_locked = keys.vault_lock_on();
    let mut size = 0;
    for (var, name) in pairs {
        // The store not read is so of any name: said before the reach is,
        // or it would tell one out of reach from one not kept.
        let unread = |_| format!("the secret `{name}` could not be read");
        let hubs = crate::way_in::hub_keeps(keys, name).map_err(unread)?;
        let refusal = keys.typed_refusal(name);
        if refusal.as_ref().is_err_and(|why| crate::keys::is_unread_err(why)) {
            return Err(unread(String::new()));
        }
        if !uses.get(name).copied().unwrap_or(*unowned) {
            return Err(not_kept(name));
        }
        // Kept by the hub for a provider, a channel, a Git account or an
        // MCP server, or a sign-in it holds: within reach, it is said so.
        if hubs {
            return Err(hub_own(name));
        }
        // A vaulted card, password, TOTP key or custom secret (VC-1) is
        // never a variable: it is used through the vault alone, which gives
        // a job a login's password itself
        // (`WayIn::vault_password_for_job`), and a routine none.
        // Its kind not read, it may be one of those: given to nothing.
        if let Some(why) = refusal.map_err(unread)? {
            return Err(why);
        }
        let value = match unlocked {
            _ if !vault_locked => match keys.try_secret(name) {
                Ok(Some((value, _))) => value,
                Ok(None) => return Err(not_kept(name)),
                Err(why) => return Err(unread(why)),
            },
            _ if keys.try_secret_typed(name).map_err(unread)?.is_none() => return Err(not_kept(name)),
            Some(unlocked) => unlocked.value(name).map(str::to_owned).ok_or_else(|| crate::keys::vault_lock::vault_locked_err(name))?,
            None => return Err(format!("{}: `{name}` is given only to the one job the owner unlocks it for, never to what runs by itself", crate::keys::vault_lock::VAULT_LOCKED)),
        };
        if value.contains('\0') {
            return Err(format!("the secret `{name}` holds a NUL, which no environment can"));
        }
        size += var.len() + value.len() + 2;
        if size > ENV_MAX {
            return Err(format!(
                "its secrets come to more than {} KiB: a job or a routine is given at most {} KiB of secrets in all, so a larger one (a secret may be kept up to {} KiB) cannot be given as a variable",
                ENV_MAX / 1024,
                ENV_MAX / 1024,
                pill_proto::ask::SECRET_VALUE_MOST / 1024
            ));
        }
        env.insert(var.to_owned(), value);
    }
    Ok(env)
}

/// Of the routines staged on a gate or script (each with its run, as read
/// together), those a stopped hub left running: the run still there and
/// open, and staged by the record as it stood when this hub started
/// (`start_rev`). One staged since is this hub's own, sent by its due
/// event. Told by the run's revision (written in the very commit that
/// makes its gate or script due), never the routine's: anything else
/// changing the routine since (an update, a trigger folded into it) leaves
/// its run as it was, and must not leave it to be cut.
fn left_running(staged: Vec<(pill_proto::Routine, Option<Run>)>, start_rev: pill_proto::Revision) -> Vec<(RunId, Recovered)> {
    let mut left = Vec::new();
    for (routine, run) in staged {
        let Some(open) = &routine.running else { continue };
        let Some(stage) = open.stage else { continue };
        let Some(run) = run.filter(|run| run.id == open.run && run.ended.is_none()) else { continue };
        if run.rev > start_rev {
            continue;
        }
        let mode = routine.gate.as_ref().map(|g| g.mode).unwrap_or_default();
        left.push((open.run.clone(), Recovered { routine: routine.id.clone(), stage, mode }));
    }
    left
}

/// Whether an event changes the watchers wanted: a routine made, changed,
/// turned on or off, put in test or removed.
fn changes_watchers(kind: EventKind) -> bool {
    use EventKind as K;
    matches!(kind, K::RoutineCreated | K::RoutineUpdated | K::RoutineTurnedOn | K::RoutineTurnedOff | K::RoutineInTest | K::RoutineRemoved | K::RoutinePositionReset)
}

/// Whether an event changes which secrets a routine's work reaches: a
/// project's credentials, a reach, a compartment, or a row that names a
/// secret (an account, a connection, a channel, a Git account).
fn reaches_secrets(kind: EventKind) -> bool {
    use EventKind as K;
    matches!(
        kind,
        K::ReachSet
            | K::CompartmentCreated
            | K::CompartmentUpdated
            | K::CompartmentRemoved
            | K::ProjectCompartmentSet
            | K::ProjectSentSet
            | K::AccountAdded
            | K::AccountUpdated
            | K::AccountRemoved
            | K::ConnectionMade
            | K::ConnectionUpdated
            | K::ConnectionRemoved
            | K::ChannelAdded
            | K::ChannelUpdated
            | K::ChannelRemoved
            | K::GitAccountAdded
            | K::GitAccountUpdated
            | K::GitAccountRemoved
    )
}

/// Whether an event is a `secret` part's answer, or its taking back, that
/// names a kept secret (B28; the record marks it `secret`): the project
/// that asked reaches that secret from then on, or no longer through it.
/// Any other answer changes no reach, so it re-reads nothing.
fn answers_secret(ev: &Event) -> bool {
    matches!(ev.kind, EventKind::AskPartAnswered | EventKind::AskTakenBack) && ev.detail.get("secret").and_then(serde_json::Value::as_bool) == Some(true)
}

/// Whether an event may change where a routine's programs run, whether
/// they may run at all, or the secrets they reach.
fn places_programs(kind: EventKind) -> bool {
    use EventKind as K;
    reaches_secrets(kind)
        || matches!(
            kind,
            K::NodePaired
                | K::NodeRenamed
                | K::NodeRevoked
                | K::NodeStateSet
                | K::NodeJoined
                | K::PlaceAdded
                | K::PlaceUpdated
                | K::PlaceRemoved
                | K::ProjectPaused
                | K::ProjectResumed
                | K::ProjectStopped
                | K::ProjectStarted
                | K::ProjectArchived
                // Who may use an integration's profile, and where it runs:
                // what an integration trigger is sent by.
                | K::IntegrationConnected
                | K::IntegrationUpdated
                | K::IntegrationDisconnected
                | K::IntegrationProfileAdded
                | K::IntegrationProfileUpdated
                | K::IntegrationProfileRemoved
                // A profile signed out (or back in): its triggers stop (or
                // start again) at once.
                | K::IntegrationProfileChecked
                | K::IntegrationAccessSet
        )
}

/// Whether an event may change what a thread's subscription may use, or
/// whether the thread is there at all: `threads` hold one.
fn touches_subscriber(ev: &Event, threads: &HashSet<String>) -> bool {
    use EventKind as K;
    match ev.kind {
        K::IntegrationAllowedOnce | K::IntegrationOnceEnded | K::ThreadsMovedOffHub => true,
        K::ThreadArchived | K::ThreadRemoved | K::ThreadMoved | K::ThreadReachMoved | K::ThreadHandedOff | K::ThreadPlacePinned | K::ThreadBound | K::ThreadTargetSet => threads.contains(&ev.row.id),
        _ => false,
    }
}

fn routine_of(ev: &Event) -> Option<RoutineId> {
    (ev.row.kind == RowKind::Routine).then(|| RoutineId::parse(&ev.row.id).ok()).flatten()
}

fn what(stage: RunStage) -> &'static str {
    match stage {
        RunStage::Gate => "its gate",
        RunStage::Script => "its script",
    }
}

/// The record's word on how a gate or script ended, from its node's
/// answer: `cancelled` says why, should the node have cut it short. One cut
/// short is `infra`: its node stopped or restarted under it, or the hub did
/// (a routine turned off or paused meanwhile is ended by the record so).
fn finished(frame: &RoutineScriptResultFrame, node: NodeId, mode: GateMode, cancelled: &str) -> Command {
    match frame.stage {
        RoutineScriptStage::Gate { .. } => {
            let evaluation = if frame.cancelled {
                GateEvaluation::Error { message: cancelled.to_owned() }
            } else if let (Some(error), None) = (&frame.error, &frame.gate) {
                GateEvaluation::Error { message: format!("its node did not run it: {error}") }
            } else {
                frame.gate.clone().unwrap_or_else(|| evaluate_gate_result(mode, frame.exit_code, frame.timed_out, &frame.stdout, &frame.stderr))
            };
            Command::HubRoutineGateFinished(RoutineGateFinished { run: frame.run.clone(), evaluation, gate_ms: frame.duration_ms, node: Some(node), infra: frame.cancelled })
        }
        RoutineScriptStage::Script => {
            let (exit_code, error) = if frame.cancelled {
                (None, Some(cancelled.to_owned()))
            } else if let Some(err) = frame.error.as_deref().map(str::trim).filter(|e| !e.is_empty() && frame.exit_code.is_none() && !frame.timed_out) {
                // Its node refused it or could not start it: no signal ended
                // it, so it is said as its node's words, never as a kill.
                let err = if err.starts_with("its script ") { err.to_owned() } else { format!("its script failed on its machine: {err}") };
                (None, Some(err))
            } else {
                let said = frame.error.as_deref().map(str::trim).filter(|e| !e.is_empty()).map(str::to_owned).or_else(|| {
                    let tail = if frame.stderr.trim().is_empty() { frame.stdout.trim() } else { frame.stderr.trim() };
                    (!tail.is_empty()).then(|| tail_of(tail, ROUTINE_ERROR_MAX))
                });
                (frame.exit_code, said)
            };
            let summary = frame.stdout.lines().map(str::trim).find(|l| !l.is_empty()).map(|l| truncate_utf8(l, 240).0.to_owned());
            Command::HubRoutineScriptFinished(RoutineScriptFinished {
                run: frame.run.clone(),
                exit_code,
                timed_out: frame.timed_out,
                duration_ms: frame.duration_ms,
                summary,
                error: if exit_code == Some(0) && !frame.timed_out { None } else { error },
                node: Some(node),
                infra: frame.cancelled,
            })
        }
    }
}

/// One id for a run's end at a stage, whoever says it first: a node's
/// answer and the hub's own deadline never both end it.
fn finished_id(run: &RunId, stage: RunStage) -> String {
    match stage {
        RunStage::Gate => format!("routine-gate-finished:{run}"),
        RunStage::Script => format!("routine-script-finished:{run}"),
    }
}

/// The last `max` bytes of a text, at a character.
fn tail_of(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_owned();
    }
    let mut at = text.len() - max;
    while !text.is_char_boundary(at) {
        at += 1;
    }
    format!("...{}", &text[at..])
}

/// Whether `node`, on the connection of its `welcomes`-th welcome, is to be
/// told `digest`: unless that same connection was told it already. Its line
/// is put in before `welcomes` is raised, so one told under an older count
/// was told on this line or the one before; either way it is told again
/// (once) under the newer, never left untold.
fn sync_due(synced: &HashMap<NodeId, (u64, String)>, node: &NodeId, welcomes: u64, digest: &str) -> bool {
    synced.get(node).is_none_or(|(told, said)| *told != welcomes || said != digest)
}

/// What `now`'s node is to run, as it can read it: one without Pill's own
/// secret helper
/// ([`pill_proto::integrations_exec::INTEGRATION_SECRET_ENV_HELPER_FEATURE`])
/// is told of the system's in its place, and could read none of its watchers
/// otherwise. The last thing before they are sent: their fingerprints stay
/// those of the trigger as it was planned, so a machine's update never takes
/// one for another trigger.
fn lower_for(watches: &mut [RoutineWatchSpec], now: &NodeNow) {
    if says(now, pill_proto::integrations_exec::INTEGRATION_SECRET_ENV_HELPER_FEATURE) {
        return;
    }
    for run in watches.iter_mut().filter_map(|watch| watch.integration.as_mut()) {
        run.lower_secret_env_helper();
    }
}

/// A digest of a node's watchers, values and all: kept in memory only, to
/// tell whether a sync is new.
fn sync_digest(watches: &[RoutineWatchSpec]) -> String {
    let mut hasher = Sha256::new();
    for spec in watches {
        hasher.update(spec.routine.as_str().as_bytes());
        hasher.update(spec.fingerprint.as_bytes());
        hasher.update(spec.restart_nonce.to_le_bytes());
        for (name, value) in &spec.env {
            hasher.update(name.as_bytes());
            hasher.update([0]);
            hasher.update(value.as_bytes());
            hasher.update([0]);
        }
        hasher.update([1]);
    }
    hasher.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// What the place of each routine `asked` (its scope, integration and
/// profile) may do with that profile now. One whose integration's own rows do
/// not read is told apart from one not given it: its trigger waits, and no
/// other routine's does for it. Any other error is the whole's.
fn trigger_uses_of(store: &pill_record::SqliteStore, asked: Vec<(RoutineId, Scope, String, String)>, now: Millis) -> Result<HashMap<RoutineId, TriggerUse>, pill_record::StoreError> {
    let mut out = HashMap::new();
    for (id, scope, integration, profile) in asked {
        let used = match crate::integrations::routine_use(store, &scope, &integration, &profile, None, now) {
            Ok(Some(used)) => TriggerUse::Given(Box::new(used)),
            Ok(None) => TriggerUse::NotGiven,
            Err(err) if crate::mcp_proxy::is_unreadable_row_error(&err) => TriggerUse::Unreadable(err.to_string()),
            Err(err) => return Err(err),
        };
        out.insert(id, used);
    }
    Ok(out)
}

/// What a gate's integration call runs as, made from `at`, and what that is
/// planned under: none where the routine's place is not given it. Read from
/// that integration's rows alone: another's that does not read is no error,
/// and its own is.
fn poll_use(store: &pill_record::SqliteStore, scope: &Scope, integration: &str, profile: &str, at: &pill_proto::EffectiveRuntime, now: Millis) -> Result<Option<(crate::integrations::RoutineUse, crate::integrations::Planned)>, pill_record::StoreError> {
    let Some(used) = crate::integrations::routine_use(store, scope, integration, profile, Some(at), now)? else { return Ok(None) };
    let connection = store.integration_connection_of(integration)?;
    let planned = crate::integrations::Planned::of(used.profile.as_ref(), connection.as_ref());
    Ok(Some((used, planned)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use pill_proto::{NodeState, RoutineScript};

    /// A connection is told its watchers once: a `NodeUp` that comes after
    /// a reconcile already told the same welcome the same digest sends
    /// nothing, while a newer welcome (a reconnect, or a connection that
    /// took the place of another without the node going away) or a new
    /// digest is told.
    #[test]
    fn a_sync_is_due_once_per_welcome_and_digest() {
        let node = NodeId::parse("nod_01M97EWDP5QCEZDEZM20FGYDE3").unwrap();
        let other = NodeId::parse("nod_01M97EWDP5QCEZDEZM20FGYDE4").unwrap();
        let mut synced: HashMap<NodeId, (u64, String)> = HashMap::new();
        assert!(sync_due(&synced, &node, 1, "a"), "never told: told");
        synced.insert(node.clone(), (1, "a".to_owned()));
        assert!(!sync_due(&synced, &node, 1, "a"), "the same welcome, told the same: never again");
        assert!(sync_due(&synced, &node, 1, "b"), "the same welcome, a new digest: told");
        assert!(sync_due(&synced, &node, 2, "a"), "a newer welcome, the same digest: told afresh");
        assert!(sync_due(&synced, &other, 1, "a"), "another node is its own");
    }

    /// VC-1 Review 1 P1-1: a vaulted card, password, TOTP key or custom
    /// secret is never a variable here, a routine's or a job's, whatever
    /// reaches it (a job's login password is the vault's own to give); a
    /// plain one (`generic`, `api_key`) is given as before.
    #[test]
    fn a_vaulted_typed_secret_is_never_a_variable() {
        use crate::keys::Typed;
        use pill_proto::vault::SecretKind;
        let dir = std::env::temp_dir().join(format!("pill-hub-routines-vault-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let keys = Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap();
        let typed = |kind| Typed { kind, label: None, meta: None };
        keys.put_typed_secret("CARD", r#"{"v":1,"kind":"card","number":"4242424242424242","cvv":"987"}"#, 1, None, &typed(SecretKind::Card), false).unwrap();
        keys.put_typed_secret("OTP", r#"{"v":1,"kind":"totp","secret":"GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ"}"#, 1, None, &typed(SecretKind::Totp), false).unwrap();
        keys.put_typed_secret("LOGIN", r#"{"v":2,"kind":"password","username":"me","password":"hunter2-correct"}"#, 1, None, &typed(SecretKind::Password), false).unwrap();
        keys.put_typed_secret("API", "sk-plain-0123456789", 1, None, &typed(SecretKind::ApiKey), false).unwrap();
        keys.put_secret("OLD", "old-plain-0123456789", 1).unwrap();
        let reached = (HashMap::new(), true);
        for (name, through) in [("CARD", "secret_card_fill"), ("OTP", "secret_card_fill"), ("LOGIN", "secret_login_fill")] {
            let refused = secret_env(&keys, &reached, &[name.to_owned()], &BTreeMap::new(), None).unwrap_err();
            assert!(refused.contains("vaulted") && refused.contains(through) && !refused.contains("hunter2") && !refused.contains("4242") && !refused.contains("GEZDG"), "{refused}");
            let aliased = BTreeMap::from([("C".to_owned(), name.to_owned())]);
            assert!(secret_env(&keys, &reached, &[], &aliased, None).is_err(), "{name} under another variable");
            assert!(keys.try_secret(name).is_err() && keys.secret(name).is_none(), "{name} is no consumer's value");
            assert!(keys.try_secret_raw(name).unwrap().is_some(), "the vault still reads {name}");
        }
        // A job is named for a login alone, and only where one is given it.
        let said = |name: &str| secret_env(&keys, &reached, &[name.to_owned()], &BTreeMap::new(), None).unwrap_err();
        assert!(!said("LOGIN").contains("job_start"), "{}", said("LOGIN"));
        keys.give_logins_anywhere(true);
        assert!(said("LOGIN").contains("job_start") && !said("CARD").contains("job_start"), "{}", said("LOGIN"));
        let env = secret_env(&keys, &reached, &["API".to_owned(), "OLD".to_owned()], &BTreeMap::new(), None).unwrap();
        assert_eq!(env.get("API").map(String::as_str), Some("sk-plain-0123456789"));
        assert_eq!(env.get("OLD").map(String::as_str), Some("old-plain-0123456789"));
        // A card written over by a plain value is plain again (M8).
        keys.put_secret("CARD", "now-plain-0123456789", 2).unwrap();
        assert_eq!(keys.secret_typed("CARD").map(|t| t.kind), Some(SecretKind::Generic));
        assert!(secret_env(&keys, &reached, &["CARD".to_owned()], &BTreeMap::new(), None).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A vaulted secret whose kind was not read may be a card: it is no
    /// variable, though its value would read a moment later.
    #[test]
    fn a_secret_whose_kind_is_not_read_is_never_a_variable() {
        use crate::keys::Typed;
        use pill_proto::vault::SecretKind;
        let dir = std::env::temp_dir().join(format!("pill-hub-routines-unread-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let keys = Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap();
        keys.put_typed_secret("CARD", r#"{"v":1,"kind":"card","number":"4242424242424242","cvv":"987"}"#, 1, None, &Typed { kind: SecretKind::Card, label: None, meta: None }, false).unwrap();
        keys.put_secret("OLD", "old-plain-0123456789", 1).unwrap();
        let given = |name: &str| secret_env(&keys, &(HashMap::new(), true), &[name.to_owned()], &BTreeMap::new(), None);
        for (unread, read_again) in [
            ("UPDATE secret_meta SET kind = x'ff' WHERE name = 'CARD'", "UPDATE secret_meta SET kind = 'card' WHERE name = 'CARD'"),
            // A kind this hub does not know (a newer hub's) is no plain one's.
            ("UPDATE secret_meta SET kind = 'passkey' WHERE name = 'CARD'", "UPDATE secret_meta SET kind = 'card' WHERE name = 'CARD'"),
            ("ALTER TABLE secret_meta RENAME COLUMN kind TO away", "ALTER TABLE secret_meta RENAME COLUMN away TO kind"),
        ] {
            keys.test_conn().execute_batch(unread).unwrap();
            assert!(keys.try_secret_raw("CARD").unwrap().is_some(), "the premise: its value reads");
            assert_eq!(given("CARD"), Err("the secret `CARD` could not be read".to_owned()), "{unread}");
            assert!(keys.try_secret("CARD").is_err() && keys.secret("CARD").is_none(), "nor any other consumer's: {unread}");
            keys.test_conn().execute_batch(read_again).unwrap();
        }
        // Whether it is the hub's own not read, it is given to nothing either;
        // and one out of reach is refused as one never kept, whatever is not
        // read.
        let walled = |name: &str| secret_env(&keys, &(HashMap::from([("OLD".to_owned(), false)]), true), &[name.to_owned()], &BTreeMap::new(), None).unwrap_err().replace(name, "X");
        assert_eq!(walled("OLD"), walled("NONE"));
        keys.test_conn().execute_batch("ALTER TABLE hub_secret RENAME TO away").unwrap();
        assert_eq!(given("OLD"), Err("the secret `OLD` could not be read".to_owned()));
        assert_eq!(walled("OLD"), walled("NONE"), "the hub's own not read");
        keys.test_conn().execute_batch("ALTER TABLE away RENAME TO hub_secret").unwrap();
        assert!(given("CARD").unwrap_err().contains("vaulted") && given("OLD").is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A trigger held in its machine's sandbox waits for one that runs its
    /// helper program and reaches its declared ports; one run as the
    /// machine's own waits for neither.
    #[test]
    fn a_held_trigger_waits_for_a_machine_that_knows_its_helpers_and_ports() {
        use pill_proto::integrations_exec::{EgressPort, EgressPortSecurity, IntegrationRunSpec, INTEGRATION_EGRESS_PORTS_FEATURE as PORTS, INTEGRATION_EXEC_HELPERS_FEATURE as HELPERS};
        let own = IntegrationRunSpec { exec_helpers: vec!["printenv".into()], egress_ports: vec![EgressPort { port: 993, security: EgressPortSecurity::Tls }], ..IntegrationRunSpec::default() };
        let held = IntegrationRunSpec { proxied: true, ..own.clone() };
        let wait = |run: &IntegrationRunSpec, features: &[&str]| trigger_update_wait(run, "Ubuntu 24.04", |feature| features.contains(&feature));
        assert!(wait(&held, &[PORTS]).unwrap().contains("helper programs"));
        assert!(wait(&held, &[HELPERS]).unwrap().contains("network ports"));
        assert_eq!(wait(&held, &[HELPERS, PORTS]), None);
        assert_eq!(wait(&own, &[]), None);
        // A port no call may name: said as that whatever the machine says,
        // never as an update; the machine's own run is not held to it.
        let on_25 = |proxied| IntegrationRunSpec { proxied, egress_ports: vec![EgressPort { port: 25, security: EgressPortSecurity::SmtpStarttls }], ..own.clone() };
        for says in [&[][..], &[HELPERS, PORTS]] {
            let why = wait(&on_25(true), says).expect("never sent");
            assert!(why.contains("port 25 is not one") && why.contains("its profile") && !why.contains("update"), "{why}");
        }
        assert_eq!(wait(&on_25(false), &[]), None);
    }

    /// A trigger held in its machine's sandbox that names a local socket
    /// waits for a Mac that can let it out to one: a Mac from before is told
    /// to update, any other system never; one run as the machine's own waits
    /// for nothing.
    #[test]
    fn a_held_trigger_waits_for_a_mac_that_reaches_its_local_sockets() {
        use pill_proto::integrations_exec::{IntegrationRunSpec, INTEGRATION_EGRESS_CONFINEMENT_FEATURE as EGRESS, INTEGRATION_EGRESS_SEATBELT_FEATURE as SEATBELT, INTEGRATION_EGRESS_USER_NETNS_FEATURE as NETNS, INTEGRATION_UNIX_SOCKETS_FEATURE as SOCKETS};
        let on = |proxied: bool, path: &str| IntegrationRunSpec { proxied, allowed_unix_sockets: vec![path.into()], ..IntegrationRunSpec::default() };
        let wait = |run: &IntegrationRunSpec, features: &[&str]| trigger_update_wait(run, "macOS 26", |feature| features.contains(&feature));
        let held = on(true, "~/.daemon/app.sock");
        assert_eq!(wait(&held, &[EGRESS, SEATBELT, SOCKETS]), None);
        assert!(wait(&held, &[EGRESS, SEATBELT]).unwrap().ends_with("local Unix sockets: update it"));
        // As a call is held to ([`crate::files::Files::note_features`]): never
        // on two tiers' word, nor without egress confinement.
        for other in [&[][..], &[EGRESS, NETNS], &[EGRESS, NETNS, SOCKETS], &[EGRESS, SEATBELT, NETNS, SOCKETS], &[SEATBELT, SOCKETS]] {
            let why = wait(&held, other).unwrap();
            assert!(why.contains("keep the integration on a Mac") && !why.contains("update"), "{why}");
        }
        for says in [&[][..], &[EGRESS, SEATBELT, SOCKETS]] {
            let why = wait(&on(true, "/run/../a.sock"), says).expect("never sent");
            assert!(why.contains("`/run/../a.sock`") && !why.contains("update"), "{why}");
            assert_eq!(wait(&on(false, "/run/../a.sock"), says), None, "the machine's own run is not held");
        }
    }

    /// A trigger that names Pill's own secret helper is told as it is to a
    /// machine that has it and as the system's to one from before it, which
    /// could read none of its watchers otherwise; under the same fingerprint,
    /// so a machine's update never starts it as another trigger.
    #[test]
    fn a_trigger_names_the_secret_helper_only_to_a_machine_that_has_it() {
        use pill_proto::integrations_exec::{INTEGRATION_EXEC_HELPERS_FEATURE as HELPERS, INTEGRATION_SECRET_ENV_HELPER_FEATURE as SECRET};
        let run = |part: serde_json::Value, helper: &str| -> IntegrationTriggerRun {
            serde_json::from_value(serde_json::json!({
                "run": { "integration_id": "emails", "profile": "me", "program": "himalaya", "proxied": true, "exec_helpers": [helper], "seed_files": [{ "path": "c.toml", "parts": [{ "text": "[\"" }, part, { "text": "\"]" }] }] },
                "integration_id": "emails", "profile_id": "me", "trigger_id": "messages.new", "kind": "poll"
            }))
            .unwrap()
        };
        let watch = |integration: Option<IntegrationTriggerRun>| RoutineWatchSpec {
            routine: "rtn_01J00000000000000000000001".parse().unwrap(),
            script: RoutineWatchSpec::trigger_placeholder(),
            fingerprint: "as planned".into(),
            content_sha256: None,
            debounce_ms: 1_000,
            coalesce: true,
            env: BTreeMap::new(),
            restart_nonce: 0,
            integration,
        };
        let planned = run(serde_json::json!("secret_env_helper"), "pill-printenv");
        let lowered = run(serde_json::json!({ "text": "printenv" }), "printenv");
        let told = |features: &[&str]| {
            let mut watches = vec![watch(None), watch(Some(planned.clone()))];
            let now = NodeNow { features: features.iter().map(|f| (*f).to_owned()).collect(), ..NodeNow::default() };
            lower_for(&mut watches, &now);
            watches
        };
        assert_eq!(told(&[HELPERS, SECRET]), [watch(None), watch(Some(planned.clone()))]);
        assert_eq!(told(&[HELPERS]), [watch(None), watch(Some(lowered))]);
    }

    /// Wave AMN-1b (Review 1 M5): a trigger whose run carries a secret
    /// config file waits for a machine that says
    /// `integration_secret_config_file`, a `runtime_v3` one included, and is
    /// placed on one that does; a run without one waits for nothing new.
    #[test]
    fn a_trigger_with_a_secret_config_file_waits_for_a_machine_that_writes_one() {
        use pill_proto::integrations_exec::{IntegrationRunSpec, SecretConfigFileSpec, SecretConfigValue, INTEGRATION_RUNTIME_V3_FEATURE, INTEGRATION_SECRET_CONFIG_FILE_FEATURE};
        let plain = IntegrationRunSpec { integration_id: "contabo".into(), profile: "work".into(), program: "cntb".into(), secret_envs: vec!["CNTB_OAUTH2_PASSWORD".into()], ..IntegrationRunSpec::default() };
        let config = SecretConfigFileSpec { flag: "--config".into(), entries: [("oauth2-password".to_owned(), SecretConfigValue::SecretEnv("CNTB_OAUTH2_PASSWORD".into()))].into(), ..SecretConfigFileSpec::default() };
        let filed = IntegrationRunSpec { secret_config_file: Some(config), ..plain.clone() };
        fn saying(features: &'static [&'static str]) -> impl Fn(&str) -> bool {
            move |feature| features.contains(&feature)
        }
        for older in [&[][..], &[INTEGRATION_RUNTIME_V3_FEATURE]] {
            let why = trigger_update_wait(&filed, "macOS 27", saying(older)).expect("it waits");
            assert!(why.contains("private config files") && why.ends_with("update it"), "{why}");
        }
        assert_eq!(trigger_update_wait(&filed, "macOS 27", saying(&[INTEGRATION_RUNTIME_V3_FEATURE, INTEGRATION_SECRET_CONFIG_FILE_FEATURE])), None, "placed");
        assert_eq!(trigger_update_wait(&filed, "macOS 27", saying(&[INTEGRATION_SECRET_CONFIG_FILE_FEATURE])), None, "it needs nothing of runtime_v3's");
        assert_eq!(trigger_update_wait(&plain, "macOS 27", saying(&[])), None, "a run with no file waits for nothing new");
    }

    /// `itm_01MA5TKEHPPHYTZ38Y4XRV0RAG`: so does one with a pinned config
    /// file, for a machine that says `integration_pinned_config_file`.
    #[test]
    fn a_trigger_with_a_pinned_config_file_waits_for_a_machine_that_writes_one() {
        use pill_proto::integrations_exec::{IntegrationRunSpec, PinnedConfigFileSpec, INTEGRATION_PINNED_CONFIG_FILE_FEATURE, INTEGRATION_SECRET_CONFIG_FILE_FEATURE};
        let plain = IntegrationRunSpec { integration_id: "conftest".into(), profile: "default".into(), program: "conftest".into(), ..IntegrationRunSpec::default() };
        let pinned = IntegrationRunSpec { pinned_config_file: Some(PinnedConfigFileSpec { flag: "--config-file".into(), extension: "toml".into(), content: String::new() }), ..plain.clone() };
        let why = trigger_update_wait(&pinned, "macOS 27", |feature| feature == INTEGRATION_SECRET_CONFIG_FILE_FEATURE).expect("it waits");
        assert!(why.contains("pinned config files") && why.ends_with("update it"), "{why}");
        assert_eq!(trigger_update_wait(&pinned, "macOS 27", |feature| feature == INTEGRATION_PINNED_CONFIG_FILE_FEATURE), None, "placed");
        assert_eq!(trigger_update_wait(&plain, "macOS 27", |_| false), None, "a run with no file waits for nothing new");
    }

    /// `itm_01MA17E4M7D0DXKKTVH85CTSAS`: a trigger whose run has a `HOME` of
    /// the profile's own waits for a machine that says
    /// `integration_isolate_home`, one that writes secret config files
    /// included, and is placed on one that does.
    #[test]
    fn trigger_update_wait_holds_an_isolate_home_run_for_a_machine_that_moves_it() {
        use pill_proto::integrations_exec::{IntegrationRunSpec, INTEGRATION_ISOLATE_HOME_FEATURE, INTEGRATION_RUNTIME_V3_FEATURE, INTEGRATION_SECRET_CONFIG_FILE_FEATURE};
        let plain = IntegrationRunSpec { integration_id: "contabo".into(), profile: "work".into(), program: "cntb".into(), ..IntegrationRunSpec::default() };
        let homed = IntegrationRunSpec { isolate_home: true, ..plain.clone() };
        fn saying(features: &'static [&'static str]) -> impl Fn(&str) -> bool {
            move |feature| features.contains(&feature)
        }
        for older in [&[][..], &[INTEGRATION_RUNTIME_V3_FEATURE, INTEGRATION_SECRET_CONFIG_FILE_FEATURE]] {
            let why = trigger_update_wait(&homed, "macOS 27", saying(older)).expect("it waits");
            assert!(why.contains("own home folders") && why.ends_with("update it"), "{why}");
        }
        assert_eq!(trigger_update_wait(&homed, "macOS 27", saying(&[INTEGRATION_ISOLATE_HOME_FEATURE])), None, "placed");
        assert_eq!(trigger_update_wait(&homed, "Ubuntu 24.04", saying(&[])), None, "an older Linux machine gives every run one");
        assert!(trigger_update_wait(&homed, "", saying(&[])).is_some(), "a machine of unknown system is never taken to");
        assert_eq!(trigger_update_wait(&plain, "macOS 27", saying(&[])), None, "a run that asks for none waits for nothing new");
    }

    /// `itm_01MASTNR3NB76FK9M3RH3V4EF9`: a trigger whose program reads its
    /// sign-in from the profile's own home waits for a machine that keeps one.
    #[test]
    fn trigger_update_wait_holds_a_home_secret_file_for_a_machine_that_keeps_one() {
        use pill_proto::integrations_exec::{IntegrationRunSpec, INTEGRATION_HOME_SECRET_FILES_FEATURE as HOMED};
        let run = IntegrationRunSpec { integration_id: "whoop".into(), profile: "default".into(), program: "whoop-ai-mcp".into(), secret_envs: vec!["WHOOP_TOKENS".into()], home_secret_files: [("WHOOP_TOKENS".to_owned(), ".whoop-mcp/tokens.json".to_owned())].into(), ..IntegrationRunSpec::default() };
        assert_eq!(trigger_update_wait(&run, "Ubuntu 24.04", |said| said == HOMED), None, "placed");
        assert!(trigger_update_wait(&run, "Ubuntu 24.04", |_| false).is_some(), "an older one");
        assert_eq!(trigger_update_wait(&run, "macOS 27", |said| said == HOMED), None, "a Mac that keeps one");
        assert!(trigger_update_wait(&run, "Windows 11", |said| said == HOMED).is_some(), "its program would not find it there");
    }

    /// A held trigger whose run names address ranges waits for a machine that
    /// says `integration_egress_cidrs`, and is placed on one that does; one
    /// that is not held, or names none, waits for nothing new.
    #[test]
    fn a_held_trigger_naming_address_ranges_waits_for_a_machine_that_reaches_them() {
        use pill_proto::integrations_exec::{IntegrationRunSpec, INTEGRATION_EGRESS_CIDRS_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_SANDBOX_FEATURE};
        let held = IntegrationRunSpec { integration_id: "telegram".into(), profile: "default".into(), program: "telegram-mcp".into(), proxied: true, allowed_cidrs: vec!["149.154.160.0/20".into()], ..IntegrationRunSpec::default() };
        fn saying(features: &'static [&'static str]) -> impl Fn(&str) -> bool {
            move |feature| features.contains(&feature)
        }
        let why = trigger_update_wait(&held, "Ubuntu 24.04", saying(&[INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE])).expect("it waits");
        assert!(why.contains("by its addresses") && why.ends_with("update it"), "{why}");
        assert_eq!(trigger_update_wait(&held, "Ubuntu 24.04", saying(&[INTEGRATION_EGRESS_CIDRS_FEATURE])), None, "placed");
        assert_eq!(trigger_update_wait(&IntegrationRunSpec { proxied: false, ..held.clone() }, "Ubuntu 24.04", saying(&[])), None, "its host's own run is not held");
        assert_eq!(trigger_update_wait(&IntegrationRunSpec { allowed_cidrs: Vec::new(), ..held }, "Ubuntu 24.04", saying(&[])), None, "it names none");
    }

    /// Its command ids carry this process's nonce, never its process id.
    #[test]
    fn command_ids_carry_this_processs_nonce_never_its_pid() {
        let nonce = crate::files::process_nonce();
        let boot = boot_id(0x2a);
        assert_eq!(boot, format!("2a.{nonce}"));
        let (first, second) = (command_id(&boot, "gate", 1), command_id(&boot, "gate", 2));
        assert_ne!(first, second);
        for id in [&first, &second] {
            assert!(id.starts_with(&format!("routines:gate:2a.{nonce}:")), "{id}");
            // By segment, not by substring: the nonce's own trailing count
            // may read like a PID and must not make this flake.
            let boot_seg = id.split(':').nth(2);
            assert_eq!(boot_seg, Some(boot.as_str()), "{id}");
            assert_eq!(boot_seg.and_then(|seg| seg.strip_prefix("2a.")), Some(nonce), "{id}");
        }
    }

    /// A thing's link moved to its wall by the record sets off no `on`
    /// routine; an ordinary link does.
    #[test]
    fn a_rewalled_event_sets_off_no_routine() {
        let event = |detail: serde_json::Value| Event {
            seq: 1,
            rev: pill_proto::Revision(1),
            at: 0,
            actor: Actor::Hub,
            cause: pill_proto::Cause::Tick,
            kind: EventKind::ThingLinked,
            row: pill_proto::RowRef::new(RowKind::ItemThing, "i:t"),
            detail,
        };
        assert!(rewalled(&event(serde_json::json!({ "item": "i", "thing": "t", "rewalled": true }))));
        assert!(!rewalled(&event(serde_json::json!({ "item": "i", "thing": "t" }))));
        assert!(!rewalled(&event(serde_json::json!({ "rewalled": "true" }))));
        assert!(!rewalled(&event(serde_json::Value::Null)));
    }

    /// A deliverable there already linked to an outcome sets off no `on`
    /// routine; a registration does, and so does a `linked` flag on any
    /// other kind (only a deliverable's registration is told that way).
    #[test]
    fn a_deliverable_linked_to_an_outcome_sets_off_no_routine() {
        let event = |kind: EventKind, detail: serde_json::Value| Event {
            seq: 1,
            rev: pill_proto::Revision(1),
            at: 0,
            actor: Actor::Hub,
            cause: pill_proto::Cause::Tick,
            kind,
            row: pill_proto::RowRef::new(RowKind::Deliverable, "del_1"),
            detail,
        };
        let registered = EventKind::DeliverableRegistered;
        assert!(linked(&event(registered, serde_json::json!({ "deliverable": "del_1", "outcome": "out_1", "linked": true }))));
        assert!(!linked(&event(registered, serde_json::json!({ "deliverable": "del_1", "source": "artifact" }))));
        assert!(!linked(&event(registered, serde_json::json!({ "linked": false }))));
        assert!(!linked(&event(registered, serde_json::json!({ "linked": "true" }))));
        assert!(!linked(&event(registered, serde_json::Value::Null)));
        assert!(!linked(&event(EventKind::ThingLinked, serde_json::json!({ "linked": true }))));
    }

    fn told(kind: EventKind, row: pill_proto::RowRef, parts: &EventParts, detail: serde_json::Value) -> String {
        let ev = Event { seq: 7, rev: pill_proto::Revision(1), at: 0, actor: Actor::Hub, cause: pill_proto::Cause::Tick, kind, row, detail };
        payload_of(&ev, parts, serde_json::Map::new())
    }

    /// What a routine is given of an event names no machine: a key that
    /// holds one goes, one that says where work runs goes when that is a
    /// machine, an id in any other words is said as a View reads it, and
    /// all else is as the event has it.
    #[test]
    fn what_a_routine_is_given_of_an_event_names_no_machine() {
        use serde_json::json;
        let thread = || pill_proto::RowRef::new(RowKind::Thread, "thr_1");
        let given = |detail: serde_json::Value| -> serde_json::Value {
            let payload = told(EventKind::ThreadTargetSet, thread(), &EventParts::default(), detail);
            assert!(!payload.contains(NodeId::PREFIX), "{payload}");
            serde_json::from_str::<serde_json::Value>(&payload).unwrap()["detail"].take()
        };
        let (on_node, in_vm) = (format!("node:{A}"), format!("vm:{A}"));
        for (detail, want) in [
            (json!({ "node": A, "turn_node": A, "turn_vm_host": { "on": A }, "runs_at": on_node, "node_paths": [{ "node": A, "path": "/srv" }], "folder_access_machines": [{ "node": A }], "state": "running" }), json!({ "state": "running" })),
            (json!({ "target": on_node, "path": "dev/ops" }), json!({ "path": "dev/ops" })),
            (json!({ "target": in_vm, "discussion_target": on_node, "runs_on": { "kind": "node", "node": A } }), json!({})),
            (json!({ "target": { "kind": "node_vm", "node": A }, "runs_on": { "kind": "node" } }), json!({})),
            // The machine it was on, and one under a key of its own.
            (json!({ "target": null, "was": on_node, "host_node": A }), json!({ "target": null, "was": "node:a machine", "host_node": "a machine" })),
            (json!({ "gate": format!("job.remote:{A}:{P}"), "gates": [format!("job.remote:{A}:-"), "outside"] }), json!({ "gate": format!("job.remote:machine:{P}"), "gates": ["job.remote:machine:-", "outside"] })),
            // Deeper, in words, and as a key.
            (json!({ "error": { "tries": [{ "said": format!("{A} is offline,\nnot {B}"), "node": A, "n": 1 }] }, "by_machine": { A: 2, "all": 3 } }), json!({ "error": { "tries": [{ "said": "a machine is offline,\nnot a machine", "n": 1 }] }, "by_machine": { "all": 3 } })),
        ] {
            assert_eq!(given(detail.clone()), want, "{detail}");
        }
        // What names no machine is given as it is.
        for kept in [
            json!({ "state": "running", "labels": { "kind": "bug" }, "path": "dev/ops", "target": "sandbox:auto", "count": 2, "on": true, "none": null }),
            json!({ "target": { "kind": "place", "place": "plc_1" }, "runs_on": { "kind": "kind", "node_kind": "any" }, "discussion_target": "sandbox:sbx_1,sbx_2" }),
            json!({ "target": { "kind": "thread", "thread": "thr_1" }, "gate": "outside", "note": "a nod to nodes", "node_count": 3 }),
            json!(null),
            json!("words"),
        ] {
            assert_eq!(given(kept.clone()), kept);
        }
    }

    /// A machine's own row is told by its kind alone, and the parts an
    /// event has are told with no machine in them; its other fields stay.
    #[test]
    fn a_machines_own_event_is_given_without_its_id() {
        use serde_json::json;
        let parts = EventParts { channel: Some("dev/ops".into()), labels: vec!["kind=bug".into(), format!("on={A}")], state: Some(format!("node:{A}")), actor_kind: Some("hub".into()) };
        let payload = told(EventKind::NodeRenamed, pill_proto::RowRef::new(RowKind::Node, A), &parts, json!({ "node": A, "name": "Studio" }));
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&payload).unwrap(),
            json!({
                "event": "node.renamed", "seq": 7, "row": { "kind": "node", "id": "a machine" }, "actor": "hub", "channel": "dev/ops",
                "labels": ["kind=bug", "on=a machine"], "state": "node:a machine", "detail": { "name": "Studio" },
            })
        );
        // Any other row by its id, but for a machine's in it.
        for (id, want) in [("thr_1", "thr_1".to_owned()), (&*format!("{A}:claude"), "a machine:claude".to_owned())] {
            let payload = told(EventKind::ThreadTargetSet, pill_proto::RowRef::new(RowKind::Thread, id), &parts, json!({}));
            assert_eq!(serde_json::from_str::<serde_json::Value>(&payload).unwrap()["row"]["id"], json!(want));
        }
        // The parts a filter reads are the event's own still.
        assert!(parts.matches(Some(&RoutineEventFilter { state: Some(format!("node:{A}")), ..RoutineEventFilter::default() })));
    }

    /// A detail cut to size is cut once no id is left in it: wherever the
    /// cut falls, none is left whole or in part.
    #[test]
    fn a_detail_cut_to_size_holds_no_part_of_a_machines_id() {
        use serde_json::json;
        // `{"a":"` and the padding, then an id over the cut's edge.
        for short in 0..=40 {
            let padding = "x".repeat(ROUTINE_DETAIL_MAX - 6 - short);
            let payload = told(EventKind::ThreadTargetSet, pill_proto::RowRef::new(RowKind::Thread, "thr_1"), &EventParts::default(), json!({ "a": format!("{padding} {A} after"), "node": A, "z": "z".repeat(64) }));
            assert!(!payload.contains(NodeId::PREFIX) && !payload.contains(&A[..8]), "{short}: {}", &payload[payload.len() - 160..]);
            let detail = serde_json::from_str::<serde_json::Value>(&payload).unwrap()["detail"].take();
            let detail = detail.as_str().expect("cut, it is text");
            assert!(detail.len() <= ROUTINE_DETAIL_MAX && detail.starts_with("{\"a\":\"xxx"), "{short}: {}", detail.len());
        }
    }

    /// B28: a `secret` part's answer, and its taking back, change the
    /// secrets a routine reaches (its cached env is read again); any other
    /// answer does not.
    #[test]
    fn a_secret_answer_or_its_taking_back_reaches_secrets_and_no_other_answer_does() {
        let event = |kind: EventKind, detail: serde_json::Value| Event {
            seq: 1,
            rev: pill_proto::Revision(1),
            at: 0,
            actor: Actor::Hub,
            cause: pill_proto::Cause::Tick,
            kind,
            row: pill_proto::RowRef::new(RowKind::Ask, "ask_1"),
            detail,
        };
        for kind in [EventKind::AskPartAnswered, EventKind::AskTakenBack] {
            assert!(answers_secret(&event(kind, serde_json::json!({ "part": "token", "secret": true }))), "{kind:?}");
            assert!(!answers_secret(&event(kind, serde_json::json!({ "part": "token" }))), "{kind:?}");
            assert!(!answers_secret(&event(kind, serde_json::json!({ "part": "token", "secret": "true" }))), "{kind:?}");
        }
        assert!(!answers_secret(&event(EventKind::AskAnswered, serde_json::json!({ "secret": true }))));
    }

    fn id<T: std::str::FromStr>(text: &str) -> T
    where
        T::Err: std::fmt::Debug,
    {
        text.parse().unwrap()
    }

    const A: &str = "nod_01J00000000000000000000001";
    const B: &str = "nod_01J00000000000000000000002";
    const C: &str = "nod_01J00000000000000000000003";
    const P: &str = "prj_01J00000000000000000000001";
    const Q: &str = "prj_01J00000000000000000000002";

    fn node(id_: &str, name: &str, os: &str) -> Node {
        serde_json::from_value(serde_json::json!({ "id": id_, "name": name, "public_key": "k", "os": os, "revoked": false, "rev": 1, "created_rev": 1 })).unwrap()
    }

    fn now(caps: &[&str]) -> NodeNow {
        NodeNow { connected: true, features: caps.iter().map(|c| (*c).to_owned()).collect(), ..NodeNow::default() }
    }

    /// `itm_01MAK4MANF513BJQ4D2WENRRNE`: what a node can do is read from the
    /// words this hub knows, as an order's and an MCP server's gates read it:
    /// one in its hello alone counts for nothing.
    #[test]
    fn what_a_node_says_counts_only_as_the_hub_knows_it() {
        use pill_proto::integrations_exec::{
            INTEGRATION_AWS_SSO_FEATURE, INTEGRATION_EGRESS_APPCONTAINER_PROXIED_FEATURE, INTEGRATION_EGRESS_CIDRS_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_EGRESS_PORTS_FEATURE,
            INTEGRATION_EGRESS_TIER_FEATURES, INTEGRATION_EXEC_HELPERS_FEATURE, INTEGRATION_HOME_SECRET_FILES_FEATURE, INTEGRATION_ISOLATE_HOME_FEATURE, INTEGRATION_PINNED_CONFIG_FILE_FEATURE, INTEGRATION_RUNTIME_V3_FEATURE,
            INTEGRATION_SANDBOX_FEATURE, INTEGRATION_SECRET_CONFIG_FILE_FEATURE, INTEGRATION_SECRET_ENV_HELPER_FEATURE, INTEGRATION_UNIX_SOCKETS_FEATURE,
        };
        let words = [CAP_ROUTINE_SCRIPTS, INTEGRATION_TRIGGERS_FEATURE];
        let raw = NodeNow { connected: true, capabilities: words.map(str::to_owned).to_vec(), ..NodeNow::default() };
        assert!(!runs_scripts(&raw) && !runs_triggers(&raw));
        assert!(runs_scripts(&now(&words)) && runs_triggers(&now(&words)));
        // Every word asked for here is one the hub keeps of a hello.
        let known = pill_proto::wire::known_features();
        let tiers = INTEGRATION_EGRESS_TIER_FEATURES.map(|(word, _)| word);
        for word in words.into_iter().chain(tiers).chain([
            INTEGRATION_TRIGGER_SHARED_FEATURE,
            INTEGRATION_TRIGGER_V2_FEATURE,
            INTEGRATION_TRIGGER_V3_FEATURE,
            INTEGRATION_MCP_TRIGGERS_FEATURE,
            INTEGRATION_RUNTIME_V3_FEATURE,
            INTEGRATION_SECRET_CONFIG_FILE_FEATURE,
            INTEGRATION_PINNED_CONFIG_FILE_FEATURE,
            INTEGRATION_ISOLATE_HOME_FEATURE,
            INTEGRATION_HOME_SECRET_FILES_FEATURE,
            INTEGRATION_EXEC_HELPERS_FEATURE,
            INTEGRATION_AWS_SSO_FEATURE,
            INTEGRATION_SECRET_ENV_HELPER_FEATURE,
            INTEGRATION_EGRESS_CIDRS_FEATURE,
            INTEGRATION_EGRESS_PORTS_FEATURE,
            INTEGRATION_UNIX_SOCKETS_FEATURE,
            // How it holds a call (`CallsHeld::said`), with its tiers above.
            INTEGRATION_SANDBOX_FEATURE,
            INTEGRATION_EGRESS_CONFINEMENT_FEATURE,
            INTEGRATION_EGRESS_APPCONTAINER_PROXIED_FEATURE,
            pill_proto::integrations_exec::INTEGRATION_EGRESS_APPCONTAINER_MCP_FEATURE,
        ]) {
            assert!(known.contains(&word), "{word}");
        }
    }

    /// A trigger of `kind`, run as `run` says.
    fn a_trigger_run(kind: pill_proto::TriggerRunKind, run: pill_proto::integrations_exec::IntegrationRunSpec) -> IntegrationTriggerRun {
        IntegrationTriggerRun {
            run,
            integration_id: "example".into(),
            profile_id: "work".into(),
            trigger_id: "new".into(),
            kind,
            poll_interval_secs: 60,
            cursor_field: None,
            dedupe_key: None,
            cursor_epoch: String::new(),
            items_path: None,
            order: Default::default(),
            empty_exit: None,
            params: Default::default(),
            param_specs: Default::default(),
            diff_fields: Vec::new(),
            match_filter: None,
            shared: false,
            require_jid_resolve: false,
            keep_fields: Vec::new(),
            adopt: Vec::new(),
            mcp: None,
            how: Default::default(),
        }
    }

    /// `#54761` n2: a trigger held in its host's sandbox goes to a Windows
    /// host only as a poll, and one that names hosts only once its
    /// administrator setup is whole; one that is not held goes anywhere.
    #[test]
    fn a_held_trigger_goes_to_a_windows_host_only_as_it_holds_one() {
        use pill_proto::integrations_exec::{
            IntegrationRunSpec, INTEGRATION_EGRESS_APPCONTAINER_FEATURE as CONTAINER, INTEGRATION_EGRESS_APPCONTAINER_MCP_FEATURE as SERVERS, INTEGRATION_EGRESS_APPCONTAINER_PROXIED_FEATURE as PROXIED,
            INTEGRATION_EGRESS_CONFINEMENT_FEATURE as EGRESS, INTEGRATION_EGRESS_SEATBELT_FEATURE as SEATBELT, INTEGRATION_SANDBOX_FEATURE as SANDBOX,
        };
        use pill_proto::TriggerRunKind::{Poll, Stream};
        let run = |kind: pill_proto::TriggerRunKind, hosts: &[&str], proxied: bool| {
            a_trigger_run(kind, IntegrationRunSpec { proxied, allowed_hosts: hosts.iter().map(|host| (*host).to_owned()).collect(), ..IntegrationRunSpec::default() })
        };
        // A poll and a stream that name a host, then each that names none.
        let all = |said: &[&str]| [(Poll, true), (Stream, true), (Poll, false), (Stream, false)].map(|(kind, hosts)| trigger_not_held(&now(said), &run(kind, if hosts { &["api.example.com"] } else { &[] }, true)));
        let (setup, once) = (Some(NotHeld::NeedsSetup), Some(NotHeld::RunsOnce));
        assert_eq!(all(&[CONTAINER]), [setup, once, None, once]);
        assert_eq!(all(&[SANDBOX, EGRESS, CONTAINER]), [setup, once, None, once], "one from before, which said too much");
        assert_eq!(all(&[SANDBOX, EGRESS, CONTAINER, PROXIED]), [None, once, None, once]);
        // One that holds an MCP server for its session's life still holds no
        // trigger's stream.
        assert_eq!(all(&[CONTAINER, SERVERS]), [setup, once, None, once]);
        assert_eq!(all(&[SANDBOX, EGRESS, CONTAINER, PROXIED, SERVERS]), [None, once, None, once]);
        assert_eq!(all(&[SANDBOX, EGRESS, SEATBELT]), [None; 4]);
        assert_eq!(all(&[SANDBOX, EGRESS]), [None; 4], "one that says no tier");
        assert_eq!(all(&[SANDBOX]), [Some(NotHeld::NoEgress); 4]);
        assert_eq!(all(&[]), [Some(NotHeld::NoSandbox); 4]);
        let mut signs_in = run(Poll, &[], true);
        signs_in.run.aws_sso = Some(pill_proto::integrations_exec::AwsSsoRun { start_url: "https://example.awsapps.com/start".into(), sso_region: "us-east-1".into(), account_id: "123456789012".into(), role_name: "ReadOnly".into(), registration_scopes: Vec::new() });
        assert_eq!(trigger_not_held(&now(&[CONTAINER]), &signs_in), setup, "its sign-in is renewed over the network");
        assert_eq!(trigger_not_held(&now(&[CONTAINER]), &run(Stream, &["api.example.com"], false)), None, "its host's own run");
        // A routine's and a subscription's alike; and a subscription asks
        // for a machine that shares a trigger besides.
        let host = id::<NodeId>(A);
        let (poll, stream) = (run(Poll, &["api.example.com"], true), run(Stream, &["api.example.com"], true));
        let windows = [CAP_ROUTINE_SCRIPTS, INTEGRATION_TRIGGERS_FEATURE, INTEGRATION_TRIGGER_SHARED_FEATURE, SANDBOX, EGRESS, CONTAINER, PROXIED];
        let unable = |said: &[&str], run: &IntegrationTriggerRun, subscribed: bool| match host_state(&host, Some(&now(said)), "Windows 11", run, subscribed, true) {
            HostState::Unable(why) => why,
            stands => panic!("{stands:?}"),
        };
        for subscribed in [false, true] {
            assert_eq!(host_state(&host, Some(&now(&windows)), "Windows 11", &poll, subscribed, true), HostState::Ready);
            assert!(unable(&windows, &stream, subscribed).contains("cannot hold a trigger that streams"));
            assert!(unable(&windows[..6], &poll, subscribed).contains("setup-windows-confinement"));
            assert!(unable(&windows[2..], &poll, subscribed).contains("from before integration triggers"));
            assert!(matches!(host_state(&host, None, "Windows 11", &poll, subscribed, true), HostState::Away(_)));
            // One with a home of its profile's own waits for a Mac that gives
            // it one: never run in its owner's.
            let homed = IntegrationTriggerRun { run: pill_proto::integrations_exec::IntegrationRunSpec { isolate_home: true, ..poll.run.clone() }, ..poll.clone() };
            assert!(matches!(host_state(&host, Some(&now(&windows)), "macOS 27", &homed, subscribed, true), HostState::Unable(why) if why.contains("own home folders")));
            assert_eq!(host_state(&host, Some(&now(&windows)), "Ubuntu 24.04", &homed, subscribed, true), HostState::Ready);
        }
        // `Wave 1D`: one from before would keep what it may not, and one that
        // signs in to nothing would ask AWS as nobody.
        let bound = IntegrationTriggerRun { how: pill_proto::integrations_exec::TriggerHow { field_allowlist: vec!["id".into()], ..Default::default() }, ..poll.clone() };
        assert!(unable(&windows, &bound, false).contains("what may be read and kept"));
        let knows: Vec<&str> = windows.into_iter().chain([INTEGRATION_TRIGGER_V3_FEATURE]).collect();
        assert_eq!(host_state(&host, Some(&now(&knows)), "Windows 11", &bound, true, true), HostState::Ready);
        assert!(unable(&windows, &signs_in, false).contains("AWS IAM Identity Center"));
        let mints: Vec<&str> = windows.into_iter().chain([pill_proto::integrations_exec::INTEGRATION_AWS_SSO_FEATURE]).collect();
        assert_eq!(host_state(&host, Some(&now(&mints)), "Windows 11", &signs_in, true, true), HostState::Ready);
        let unshared: Vec<&str> = windows.into_iter().filter(|said| *said != INTEGRATION_TRIGGER_SHARED_FEATURE).collect();
        assert_eq!(host_state(&host, Some(&now(&unshared)), "Windows 11", &poll, false, true), HostState::Ready);
        assert!(unable(&unshared, &poll, true).contains("from before live subscriptions"));
        // An MCP server a trigger polls stays up between its polls: no
        // Windows machine holds it, and no update is said to change that.
        let mut tool = run(pill_proto::TriggerRunKind::McpPoll, &["api.example.com"], true);
        tool.mcp = Some(Default::default());
        let says_all: Vec<&str> = windows.into_iter().chain([INTEGRATION_MCP_TRIGGERS_FEATURE, INTEGRATION_TRIGGER_V2_FEATURE]).collect();
        let servers: Vec<&str> = says_all.iter().copied().chain([SERVERS]).collect();
        for (said, whose) in [(&says_all, "one from before it held a server"), (&servers, "one that holds a thread's")] {
            let why = unable(said, &tool, false);
            assert!(why.contains("cannot hold an MCP server between a trigger's polls") && !why.contains("update"), "{whose}: {why}");
        }
        let linux: Vec<&str> = says_all.iter().copied().filter(|said| ![CONTAINER, PROXIED].contains(said)).collect();
        assert_eq!(host_state(&host, Some(&now(&linux)), "Ubuntu 24.04", &tool, true, true), HostState::Ready);
    }

    fn rows(nodes: Vec<Node>, places: Vec<Place>) -> Rows {
        Rows { nodes, places, projects: Vec::new(), compartments: Vec::new(), project_compartments: vec![(id(P), None), (id(Q), None)] }
    }

    fn in_p() -> Scope {
        Scope::Project { project: id(P) }
    }

    #[test]
    fn a_program_goes_to_the_lowest_node_that_fits_and_a_watcher_stays_put() {
        let rows = rows(vec![node(A, "Laptop", "macos"), node(B, "Server", "linux"), node(C, "Old", "linux")], Vec::new());
        let connected = vec![(id::<NodeId>(B), now(&[CAP_ROUTINE_SCRIPTS])), (id(A), now(&[CAP_ROUTINE_SCRIPTS])), (id(C), now(&[]))];
        assert_eq!(place(&RoutineRunsOn::ProjectDefault, &in_p(), &rows, &connected, None, false), Placed::Node(id(A)));
        assert_eq!(place(&RoutineRunsOn::ProjectDefault, &in_p(), &rows, &connected, Some(&id(B)), false), Placed::Node(id(B)), "kept where it runs");
        assert_eq!(place(&RoutineRunsOn::Kind { node_kind: "linux".into() }, &in_p(), &rows, &connected, None, false), Placed::Node(id(B)), "C runs no scripts");
        assert_eq!(
            place(&RoutineRunsOn::Kind { node_kind: "windows".into() }, &in_p(), &rows, &connected, None, false),
            Placed::Wait("no windows machine that serves its work is connected".into(), None),
            "a wait says machine, never node"
        );
        // Pinned to one connected too old: never moved, and said apart from
        // a wait (a gate fails at once; a watcher waits for an update).
        assert_eq!(
            place(&RoutineRunsOn::Node { node: id(C) }, &in_p(), &rows, &connected, None, false),
            Placed::Unsupported("Old runs a version of pill.dev that does not run routines' programs".into(), Some(id(C)))
        );
        // Pinned to one offline: it waits, never moves.
        let without_a = vec![(id::<NodeId>(B), now(&[CAP_ROUTINE_SCRIPTS]))];
        assert_eq!(place(&RoutineRunsOn::Node { node: id(A) }, &in_p(), &rows, &without_a, None, false), Placed::Wait("Laptop is not connected".into(), Some(id(A))));
        // Gone, a node pinned to is broken.
        let unknown: NodeId = id("nod_01J00000000000000000000009");
        assert!(matches!(place(&RoutineRunsOn::Node { node: unknown }, &in_p(), &rows, &connected, None, false), Placed::Broken(..)));
    }

    /// A node draining for, or swapping in, an update is given no gate or
    /// script: another that fits takes it, else it waits on that node. A
    /// watcher is left where it runs.
    #[test]
    fn a_gate_or_script_waits_out_a_nodes_update_and_a_watcher_stays_put() {
        let rows = rows(vec![node(A, "Laptop", "macos"), node(B, "Server", "linux")], Vec::new());
        let updating = |state: NodeUpdateState| {
            let report = pill_proto::fleet::UpdateReport { id: "upd_1".into(), version: "9.9.9".into(), state, error: None, code: None, progress: None };
            NodeNow { update_report: Some(report), ..now(&[CAP_ROUTINE_SCRIPTS]) }
        };
        for state in [NodeUpdateState::Draining, NodeUpdateState::Swapping] {
            let both = vec![(id::<NodeId>(A), updating(state)), (id(B), now(&[CAP_ROUTINE_SCRIPTS]))];
            assert_eq!(place(&RoutineRunsOn::ProjectDefault, &in_p(), &rows, &both, None, true), Placed::Node(id(B)), "{state:?}: another that fits");
            assert_eq!(place(&RoutineRunsOn::ProjectDefault, &in_p(), &rows, &both, None, false), Placed::Node(id(A)), "{state:?}: a watcher is not moved");
            assert_eq!(place(&RoutineRunsOn::Node { node: id(A) }, &in_p(), &rows, &both, None, true), Placed::Wait("Laptop is updating".into(), Some(id(A))), "{state:?}: pinned");
            assert_eq!(place(&RoutineRunsOn::Node { node: id(A) }, &in_p(), &rows, &both, None, false), Placed::Node(id(A)), "{state:?}");
            let alone = vec![(id::<NodeId>(A), updating(state))];
            assert_eq!(place(&RoutineRunsOn::ProjectDefault, &in_p(), &rows, &alone, None, true), Placed::Wait("Laptop is updating".into(), Some(id(A))), "{state:?}: alone");
            assert_eq!(place(&RoutineRunsOn::Kind { node_kind: "macos".into() }, &in_p(), &rows, &alone, None, true), Placed::Wait("Laptop is updating".into(), Some(id(A))));
        }
        // Staging, or done: it runs there as ever.
        for state in [NodeUpdateState::Staging, NodeUpdateState::Current, NodeUpdateState::Done] {
            let alone = vec![(id::<NodeId>(A), updating(state))];
            assert_eq!(place(&RoutineRunsOn::ProjectDefault, &in_p(), &rows, &alone, None, true), Placed::Node(id(A)), "{state:?}");
        }
    }

    /// An Agent-Managed server is never where a routine's program (and the
    /// secrets it runs with) goes: not as a kind it is named like, not as a
    /// project's default even as the only one connected, not pinned.
    #[test]
    fn an_agent_managed_server_never_runs_a_routines_program() {
        let mut vps = node(B, "linux", "linux");
        vps.agent_managed = Some(serde_json::from_value(serde_json::json!({
            "integration_id": "hetzner-cloud", "integration_name": "Hetzner Cloud", "profile_id": "ipf_01J00000000000000000000001",
            "label": "linux", "owner_project": P, "created_at": 1,
        })).unwrap());
        let rows = rows(vec![node(A, "Laptop", "macos"), vps], Vec::new());
        let both = vec![(id::<NodeId>(A), now(&[CAP_ROUTINE_SCRIPTS])), (id(B), now(&[CAP_ROUTINE_SCRIPTS]))];
        assert_eq!(place(&RoutineRunsOn::ProjectDefault, &in_p(), &rows, &both, None, false), Placed::Node(id(A)));
        assert_eq!(place(&RoutineRunsOn::ProjectDefault, &in_p(), &rows, &both, Some(&id(B)), false), Placed::Node(id(A)), "never kept there either");
        assert!(matches!(place(&RoutineRunsOn::Kind { node_kind: "linux".into() }, &in_p(), &rows, &both, None, false), Placed::Wait(..)), "named like its kind and its os, still never");
        let alone = vec![(id::<NodeId>(B), now(&[CAP_ROUTINE_SCRIPTS]))];
        assert!(matches!(place(&RoutineRunsOn::ProjectDefault, &in_p(), &rows, &alone, None, false), Placed::Wait(..)), "the only one connected");
        assert!(matches!(place(&RoutineRunsOn::ProjectDefault, &Scope::Workspace, &rows, &alone, None, false), Placed::Wait(..)), "nor the workspace's");
        assert!(matches!(place(&RoutineRunsOn::Node { node: id(B) }, &in_p(), &rows, &both, None, false), Placed::Broken(..)), "pinned");
    }

    #[test]
    fn a_revoked_paused_or_sandboxed_node_never_runs_a_program() {
        let mut revoked = node(A, "Laptop", "macos");
        revoked.revoked = true;
        let mut paused = node(B, "Server", "linux");
        paused.state = NodeState::Paused;
        let mut sandboxed = node(C, "Cloud", "linux");
        sandboxed.sandbox = Some(id("sbx_01J00000000000000000000001"));
        let rows = rows(vec![revoked, paused, sandboxed], Vec::new());
        let connected = vec![(id::<NodeId>(A), now(&[CAP_ROUTINE_SCRIPTS])), (id(B), now(&[CAP_ROUTINE_SCRIPTS])), (id(C), now(&[CAP_ROUTINE_SCRIPTS]))];
        assert_eq!(
            place(&RoutineRunsOn::ProjectDefault, &in_p(), &rows, &connected, None, false),
            Placed::Wait("no machine that serves its work is connected".into(), None),
            "a wait says machine, never node"
        );
        assert!(matches!(place(&RoutineRunsOn::Node { node: id(A) }, &in_p(), &rows, &connected, None, false), Placed::Broken(..)));
        assert!(matches!(place(&RoutineRunsOn::Node { node: id(B) }, &in_p(), &rows, &connected, None, false), Placed::Wait(..)));
        assert!(matches!(place(&RoutineRunsOn::Node { node: id(C) }, &in_p(), &rows, &connected, None, false), Placed::Broken(..)));
        // A thread's cloud sandbox, connected as a node: never one.
        let rows = super::tests::rows(vec![node(A, "Laptop", "macos")], Vec::new());
        let in_sandbox = vec![(id::<NodeId>(A), NodeNow { sandbox: Some("provider".into()), ..now(&[CAP_ROUTINE_SCRIPTS]) })];
        assert!(matches!(place(&RoutineRunsOn::ProjectDefault, &in_p(), &rows, &in_sandbox, None, false), Placed::Wait(..)));
        // Pinned to it while it is connected as one: it cannot run there now.
        assert!(matches!(place(&RoutineRunsOn::Node { node: id(A) }, &in_p(), &rows, &in_sandbox, None, false), Placed::Unsupported(_, Some(n)) if n == id::<NodeId>(A)));
    }

    /// A routine staged before the hub started, then changed by anything
    /// else (its revision past the start's), is still left over: told by
    /// its run's revision, never the routine's. One its run says was staged
    /// since is this hub's own; one ended or gone is nothing.
    #[test]
    fn a_run_left_running_is_told_by_its_own_revision_not_its_routines() {
        let routine = |n: u8, run: &str, stage: &str, rev: u64| -> pill_proto::Routine {
            serde_json::from_value(serde_json::json!({
                "id": format!("rtn_01J000000000000000000000{n:02}"),
                "scope": { "kind": "workspace" },
                "name": "r",
                "state": "on",
                "when": { "kind": "manual" },
                "does": { "kind": "turn", "text": "Go." },
                "running": { "run": run, "started": 1, "stage": stage, "stage_since": 1 },
                "rev": rev,
                "created_rev": 1,
            }))
            .unwrap_or_else(|err| panic!("a routine: {err}"))
        };
        let run = |n: u8, run: &str, rev: u64, ended: Option<i64>| -> Run {
            serde_json::from_value(serde_json::json!({
                "id": run,
                "routine": format!("rtn_01J000000000000000000000{n:02}"),
                "started": 1,
                "ended": ended,
                "rev": rev,
                "created_rev": rev,
            }))
            .unwrap_or_else(|err| panic!("a run: {err}"))
        };
        const R1: &str = "run_01J00000000000000000000001";
        const R2: &str = "run_01J00000000000000000000002";
        const R3: &str = "run_01J00000000000000000000003";
        const R4: &str = "run_01J00000000000000000000004";
        let start = pill_proto::Revision(10);
        let staged = vec![
            // Staged before the start; its routine updated since: left over.
            (routine(1, R1, "gate", 12), Some(run(1, R1, 8, None))),
            // Staged since the start by this hub's own tick: not.
            (routine(2, R2, "script", 12), Some(run(2, R2, 11, None))),
            // Ended already: not.
            (routine(3, R3, "gate", 5), Some(run(3, R3, 5, Some(2)))),
            // Its run gone: not.
            (routine(4, R4, "gate", 5), None),
        ];
        let left = left_running(staged, start);
        assert_eq!(left.iter().map(|(run, _)| run.as_str()).collect::<Vec<_>>(), vec![R1], "{left:?}");
        assert_eq!(left[0].1.stage, RunStage::Gate);
    }

    #[test]
    fn a_node_whose_places_serve_other_work_never_runs_this_routines_program() {
        let place_of = |node: &str, project: &str| -> Place {
            let mut place: Place = serde_json::from_value(serde_json::json!({
                "id": format!("plc_01J0000000000000000000000{}", &node[node.len() - 1..]),
                "name": "p", "where": "here", "at_once": 1, "when_full": { "then": "queue" }, "state": "on", "rev": 1, "created_rev": 1
            }))
            .unwrap_or_else(|err| panic!("a place: {err}"));
            place.node = Some(id(node));
            place.reach = Reach { projects: ProjectReach::Only { projects: vec![id(project)] }, threads: ThreadReach::None, lines: Vec::new(), except: Vec::new() };
            place
        };
        let rows = rows(vec![node(A, "Laptop", "macos"), node(B, "Server", "linux")], vec![place_of(A, Q), place_of(B, P)]);
        let connected = vec![(id::<NodeId>(A), now(&[CAP_ROUTINE_SCRIPTS])), (id(B), now(&[CAP_ROUTINE_SCRIPTS]))];
        assert_eq!(place(&RoutineRunsOn::ProjectDefault, &in_p(), &rows, &connected, None, false), Placed::Node(id(B)), "A serves only Q");
        assert!(matches!(place(&RoutineRunsOn::Node { node: id(A) }, &in_p(), &rows, &connected, None, false), Placed::Broken(..)));
        assert!(matches!(place(&RoutineRunsOn::ProjectDefault, &Scope::Workspace, &rows, &connected, None, false), Placed::Wait(..)), "neither serves work outside projects");
    }

    #[test]
    fn a_watchers_lines_are_given_together_within_bounds_with_what_was_left_out() {
        assert_eq!(watch_payload(&["a".into(), "b".into()], 0).as_deref(), Some("a\nb"));
        assert_eq!(watch_payload(&["a".into()], 3).as_deref(), Some("a\n[3 more lines left out]"));
        assert_eq!(watch_payload(&[], 0), None);
        let big = "x".repeat(ROUTINE_PAYLOAD_MAX - 10);
        let text = watch_payload(&[big, "y".into()], 0).unwrap();
        assert!(text.len() <= ROUTINE_PAYLOAD_MAX);
        assert!(text.ends_with("[2 more lines left out]") || text.ends_with("[1 more line left out]"), "{}", &text[text.len() - 40..]);
    }

    #[test]
    fn an_events_parts_match_a_filter_by_each_part_given() {
        let filter = RoutineEventFilter { channel: Some("dev/ops".into()), labels: vec!["kind=bug".into()], state: None, actor_kind: Some("thread".into()) };
        let parts = EventParts {
            channel: Some("dev/ops".into()),
            labels: labels_of(&BTreeMap::from([("kind".to_owned(), "bug".to_owned()), ("sev".to_owned(), "p1".to_owned())])),
            state: None,
            actor_kind: Some("thread".into()),
        };
        assert!(parts.matches(Some(&filter)));
        assert!(parts.matches(None));
        assert!(!EventParts { channel: Some("dev/other".into()), ..parts.clone() }.matches(Some(&filter)));
        assert!(!EventParts { labels: vec!["kind".into()], ..parts.clone() }.matches(Some(&filter)));
        assert_eq!(actor_kind(&Actor::Routine { routine: id("rtn_01J00000000000000000000001") }), None, "a routine never sets one off");
    }

    /// Track 3 (Review 1 P1-1, P2-5): the resolver jobs and routines share
    /// never gives a secret the hub keeps for itself (by its name, one it
    /// chose the name of, a sign-in it holds), and says one out of reach as
    /// it says one not kept.
    #[test]
    fn the_shared_resolver_never_gives_the_hubs_own_and_hides_what_is_walled() {
        let dir = std::env::temp_dir().join(format!("pill-routines-secret-env-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let keys = Keys::open_with_key(&dir.join("keys.db"), &dir.join("local.key"), crate::keys::Kek::random().unwrap()).unwrap();
        for name in ["sandbox:boat.dev", "channel:old-line:token", "git:github.com:octo", "mcp/srv_1/api-key"] {
            keys.put_hub_secret(name, "hub-owned-value-0123456789", 1).unwrap();
        }
        keys.put_secret("claude-max", &serde_json::json!({ "pill_sign_in": 1, "access": "ya29.held" }).to_string(), 1).unwrap();
        keys.put_secret("github-token", "ghp_given-0123456789", 1).unwrap();
        keys.put_secret("walled-token", "walled-value-0123456789", 1).unwrap();
        let reached: (HashMap<String, bool>, bool) = ([("walled-token".to_owned(), false)].into_iter().collect(), true);
        let one = |name: &str| secret_env(&keys, &reached, &[], &[("K".to_owned(), name.to_owned())].into_iter().collect(), None);
        for name in ["sandbox:boat.dev", "channel:old-line:token", "git:github.com:octo", "mcp/srv_1/api-key", "claude-max", "api:openrouter", "signin:claude", "dictation:openai", "tts:openai"] {
            let why = one(name).unwrap_err();
            assert!(why.contains(&format!("`{name}` is a secret the hub keeps for itself")), "{name}: {why}");
        }
        assert_eq!(one("walled-token").unwrap_err(), "no secret `walled-token` is kept", "out of reach reads as not kept");
        assert_eq!(one("never-kept").unwrap_err(), "no secret `never-kept` is kept");
        assert_eq!(one("github-token").unwrap().get("K").map(String::as_str), Some("ghp_given-0123456789"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ------------------------------------------------- who runs under what

    const R1: &str = "rtn_01J00000000000000000000001";
    const R2: &str = "rtn_01J00000000000000000000002";
    const R3: &str = "rtn_01J00000000000000000000003";

    /// Who listens to the one trigger of these tests.
    #[derive(Clone, Copy)]
    enum Who {
        /// A routine, under the mark of its last reset.
        Routine(&'static str, &'static str),
        View,
        /// A subscription, and whether its filter reads a WhatsApp address.
        Sub(&'static str, bool),
    }
    use Who::{Routine as Rtn, Sub, View};

    fn view_id() -> RoutineId {
        view_watch_id(&id(A), "wacli|me", "messages.new")
    }

    fn wants(who: Who) -> Wanted {
        let (listener, own, epoch) = match who {
            Rtn(routine, epoch) => (Listener::Routine { id: id(routine), profile: "me".into(), filter: None }, Some(id(routine)), epoch),
            View => (Listener::View { provider_ref: "wacli|me".into() }, Some(view_id()), VIEW_REFRESH_EPOCH),
            Sub(name, jid) => {
                let filter = serde_json::json!({ "clauses": [{ "field": if jid { "chat_jid" } else { "is_from_me" }, "op": "eq", "value": "x" }] });
                (Listener::Subscription { id: name.into(), filter: serde_json::from_value(filter).unwrap() }, None, "")
            }
        };
        let run: IntegrationTriggerRun = serde_json::from_value(serde_json::json!({
            "run": { "integration_id": "wacli", "profile": "me", "program": "wacli" },
            "integration_id": "wacli", "profile_id": "me", "trigger_id": "messages.new", "kind": "stream", "cursor_epoch": epoch
        }))
        .unwrap();
        let alone = own.map(|routine| RoutineWatchSpec {
            fingerprint: format!("{routine} alone, {epoch}"),
            routine,
            script: RoutineWatchSpec::trigger_placeholder(),
            content_sha256: None,
            debounce_ms: 1_000,
            coalesce: true,
            env: BTreeMap::new(),
            restart_nonce: 0,
            integration: Some(run.clone()),
        });
        Wanted { listener, alone, host: id(A), run, key: key_of(&id(A), "wacli", Some("me"), "messages.new", &BTreeMap::new(), false), tier: CapabilityTier::Standard, filter_fields: vec!["chat_jid".into()] }
    }

    struct Table {
        fans: Fans,
        n: u32,
        /// The routines there are, on or off.
        existing: HashSet<RoutineId>,
        /// Those that are on, whose rows say stopped.
        resync: HashSet<RoutineId>,
    }

    impl Default for Table {
        fn default() -> Self {
            Table { fans: Fans::default(), n: 0, existing: [R1, R2, R3].map(id).into(), resync: HashSet::new() }
        }
    }

    impl Table {
        /// These listen now: the one watcher sent, and what else came of it.
        fn listen(&mut self, who: &[Who]) -> (RoutineWatchSpec, Seated) {
            let (mut sent, out) = self.listen_apart(who.iter().map(|who| wants(*who)).collect());
            assert_eq!(sent.len(), 1, "one watcher");
            (sent.pop().unwrap(), out)
        }

        /// The same, whatever each listens to: every watcher sent, by its id.
        fn listen_apart(&mut self, wanted: Vec<Wanted>) -> (Vec<RoutineWatchSpec>, Seated) {
            let n = &mut self.n;
            let mark = || {
                *n += 1;
                format!("shared@{n}")
            };
            let mut out = self.fans.seat(wanted, &HashSet::new(), &self.existing, &self.resync, |_| true, mark);
            let ids: HashSet<&RoutineId> = out.sent.iter().map(|(_, spec)| &spec.routine).collect();
            assert_eq!(ids.len(), out.sent.len(), "no two under one id");
            // What is kept is under one id, once.
            let kept: Vec<&RoutineId> = self.fans.seats.values().map(|seat| &seat.id).collect();
            assert_eq!(kept.iter().collect::<HashSet<_>>().len(), kept.len(), "{kept:?}");
            let mut sent: Vec<RoutineWatchSpec> = std::mem::take(&mut out.sent).into_iter().map(|(_, spec)| spec).collect();
            sent.sort_by(|a, b| a.routine.cmp(&b.routine));
            (sent, out)
        }

        /// Who listens under `id`.
        fn under(&self, id: &RoutineId) -> Vec<String> {
            self.fans.running[id].listeners.iter().map(|one| one.routine().map(ToString::to_string).or(one.subscription().map(str::to_owned)).unwrap_or_else(|| "view".into())).collect()
        }

        fn nobody(&mut self) -> Seated {
            let out = self.fans.seat(Vec::new(), &HashSet::new(), &self.existing, &self.resync, |_| true, || unreachable!("nobody to run it for"));
            assert!(out.sent.is_empty() && self.fans.seats.values().all(|seat| seat.stopped && seat.routines.iter().any(|routine| self.existing.contains(routine))));
            out
        }

        /// Its node says how the one watcher stands.
        fn says(&mut self, report: RoutineWatchReport) {
            let running: Vec<RoutineId> = self.fans.running.keys().cloned().collect();
            for at in running {
                self.fans.heard(&at);
                self.fans.running.get_mut(&at).unwrap().report = Some(report.clone());
            }
        }
    }

    fn runs() -> RoutineWatchReport {
        RoutineWatchReport::Running { node: id(A), started_at: 1 }
    }

    fn gave_up() -> RoutineWatchReport {
        RoutineWatchReport::Failed { node: id(A), error: "store is locked".into(), parked: true }
    }

    fn from(spec: &RoutineWatchSpec) -> Vec<String> {
        spec.integration.as_ref().unwrap().adopt.iter().map(|from| from.routine.clone()).collect()
    }

    fn of(spec: &RoutineWatchSpec) -> &IntegrationTriggerRun {
        spec.integration.as_ref().unwrap()
    }

    /// `S2-P2-2`: a routine that listens has its own id back at once, and is
    /// by itself as it always was once the subscription leaves: its reset
    /// starts it afresh, and nothing the subscription asked stays.
    #[test]
    fn a_routine_has_its_own_id_back_however_it_came_to_share() {
        let mut t = Table::default();
        let (alone, _) = t.listen(&[Sub("isb_1", true)]);
        assert!(of(&alone).shared && of(&alone).require_jid_resolve && of(&alone).cursor_epoch == "shared@1");
        t.says(runs());
        // Made, or turned on again, beside a live subscription.
        let (both, _) = t.listen(&[Rtn(R1, ""), Sub("isb_1", true)]);
        assert_eq!((both.routine.as_str(), from(&both)), (R1, vec![alone.routine.to_string()]), "its own, from where the shared one was");
        t.says(runs());
        // Reset meanwhile: not the subscription's to miss an event over.
        let (same, _) = t.listen(&[Rtn(R1, "reset@5"), Sub("isb_1", true)]);
        assert_eq!(same, both);
        let (left, _) = t.listen(&[Rtn(R1, "reset@5")]);
        let run = of(&left);
        assert_eq!((left.routine.as_str(), run.cursor_epoch.as_str(), run.shared, run.require_jid_resolve), (R1, "reset@5", false, false), "and now it is reset");
        assert!(run.adopt.is_empty(), "from nothing");
        // Another reset, by itself: at once.
        assert_eq!(of(&t.listen(&[Rtn(R1, "reset@6")]).0).cursor_epoch, "reset@6");

        // Never reset, it goes on from where the shared one was; and signed
        // out by itself, what its node kept for it stays, to go on from.
        let mut t = Table::default();
        t.listen(&[Sub("isb_1", true)]);
        t.says(runs());
        t.listen(&[Rtn(R1, ""), Sub("isb_1", true)]);
        t.says(runs());
        let (left, _) = t.listen(&[Rtn(R1, "")]);
        assert_eq!((left.routine.as_str(), of(&left).cursor_epoch.as_str(), of(&left).shared, of(&left).require_jid_resolve), (R1, "", false, false));
        t.says(runs());
        assert!(t.nobody().forget.is_empty(), "its cursor is kept");
        let (back, out) = t.listen(&[Rtn(R1, "")]);
        assert_eq!((back.routine.as_str(), of(&back).cursor_epoch.as_str(), from(&back), out.forget.len()), (R1, "", Vec::new(), 0));

        // One that turned off beside a subscription, and on again.
        t.listen(&[Rtn(R1, ""), Sub("isb_1", false)]);
        t.says(runs());
        let (without, _) = t.listen(&[Sub("isb_1", false)]);
        assert_eq!(from(&without), [R1]);
        t.says(runs());
        t.listen(&[Rtn(R1, ""), Sub("isb_1", false)]);
        t.says(runs());
        assert_eq!(t.listen(&[Rtn(R1, "")]).0.routine.as_str(), R1);
    }

    /// The same for a View; and a subscription left alone runs under an id of
    /// the hub's own.
    #[test]
    fn a_view_shares_under_its_own_id_and_has_it_back() {
        let mut t = Table::default();
        let (view, _) = t.listen(&[View]);
        assert_eq!((&view.routine, of(&view).shared), (&view_id(), false));
        t.says(runs());
        let (both, _) = t.listen(&[View, Sub("isb_1", false)]);
        assert_eq!((&both.routine, of(&both).shared, from(&both).len()), (&view_id(), true, 0));
        t.says(runs());
        let (sub, _) = t.listen(&[Sub("isb_1", false)]);
        assert_eq!((from(&sub), sub.routine == view_id()), (vec![view_id().to_string()], false));
        t.says(runs());
        // A View that comes to it leaves it where it is; alone, it has its own.
        assert_eq!(t.listen(&[View, Sub("isb_1", false)]).0, sub);
        let (view, _) = t.listen(&[View]);
        assert_eq!((&view.routine, from(&view), of(&view).shared), (&view_id(), vec![sub.routine.to_string()], false));
    }

    /// `S3-P2-1`: handed on again before its node said a word of the first
    /// time, whoever had it first is still named; once it did, no more.
    #[test]
    fn a_trigger_handed_on_twice_before_its_node_said_a_word_names_them_both() {
        for heard in [false, true] {
            let mut t = Table::default();
            t.listen(&[Rtn(R1, ""), Rtn(R2, ""), Sub("isb_1", false)]);
            t.says(runs());
            let (second, _) = t.listen(&[Rtn(R2, ""), Sub("isb_1", false)]);
            assert_eq!((second.routine.as_str(), from(&second)), (R2, vec![R1.to_owned()]));
            assert!(t.fans.handed_on(&id(R1)), "not to be forgotten yet");
            if heard {
                t.says(runs());
                assert!(!t.fans.handed_on(&id(R1)), "it has it now");
                assert_eq!(t.listen(&[Rtn(R2, ""), Sub("isb_1", false)]).0, second, "nor started again for it");
            }
            let (third, _) = t.listen(&[Sub("isb_1", false)]);
            assert_eq!(from(&third), if heard { vec![R2] } else { vec![R1, R2] }, "oldest first");
            assert_eq!(t.fans.handed_on(&id(R1)), !heard);
            // The last words of each are still this trigger's.
            for (was, fingerprint) in [(R1, "R1's"), (R2, second.fingerprint.as_str())] {
                let hears = t.fans.hearing(&id(was), &id(A), fingerprint);
                assert_eq!(hears.is_some(), was == R2, "{was}: by what it ran as");
            }
        }
    }

    /// A routine whose row says stopped while its trigger runs on as it was is
    /// told how that stands: it alone, nothing forgotten for it, and never
    /// that it stopped.
    #[test]
    fn a_routine_that_changed_beside_others_is_told_again_how_its_trigger_stands() {
        let waits = || RoutineWatchReport::Waiting { node: Some(id(A)), reason: "store is locked".into() };
        let crashes = || RoutineWatchReport::Failed { node: id(A), error: "store is locked".into(), parked: false };
        let two: &[Who] = &[Rtn(R1, ""), Rtn(R2, "")];
        let three: &[Who] = &[Rtn(R1, ""), Rtn(R2, ""), Sub("isb_1", false)];
        for (who, says, told) in [
            (two, runs(), Some(runs())),
            (two, waits(), Some(waits())),
            (two, crashes(), Some(crashes())),
            // Beside a subscription a failure is no crash of the routine's.
            (three, crashes(), Some(waits())),
            (three, gave_up(), Some(waits())),
            (three, runs(), Some(runs())),
            (two, RoutineWatchReport::Stopped { reason: None }, None),
        ] {
            let mut t = Table::default();
            let (before, out) = t.listen(who);
            assert!(out.reports.is_empty(), "its node has said nothing yet");
            t.resync = [id(R2)].into();
            assert!(t.listen(who).1.reports.is_empty(), "nor since");
            t.says(says.clone());
            // Nobody's row says stopped: nobody is told anything.
            t.resync.clear();
            let (same, out) = t.listen(who);
            assert_eq!((&same, out.reports.len(), out.waits.len(), out.forget.len()), (&before, 0, 0, 0), "{says:?}");
            t.resync = [id(R2)].into();
            let (same, out) = t.listen(who);
            assert_eq!(same, before, "{says:?}: not started again for it");
            assert_eq!(out.reports, told.map(|report| (id(R2), report)).into_iter().collect::<Vec<_>>(), "{says:?}");
            assert!(out.waits.is_empty() && out.forget.is_empty() && out.seats.is_empty(), "{says:?}: nothing else comes of it");
        }

        // One that joins is told once, though its row says stopped too; and
        // never that what it joined had stopped.
        for (says, told) in [(runs(), vec![(id(R2), runs())]), (RoutineWatchReport::Stopped { reason: None }, Vec::new())] {
            let mut t = Table::default();
            t.listen(&[Rtn(R1, ""), Sub("isb_1", false)]);
            t.says(says);
            t.resync = [id(R2)].into();
            let (_, out) = t.listen(three);
            assert_eq!((out.reports, out.forget), (told, vec![(id(A), id(R2))]));
        }

        // By itself on a machine that shares none, the same.
        let mut fans = Fans::default();
        let mut alone = |says: Option<RoutineWatchReport>, resync: &[&str]| {
            if let Some(says) = says {
                fans.running.get_mut(&id(R1)).unwrap().report = Some(says);
            }
            let resync: HashSet<RoutineId> = resync.iter().map(|one| id(one)).collect();
            let out = fans.seat(vec![wants(Rtn(R1, ""))], &HashSet::new(), &[id(R1)].into(), &resync, |_| false, || unreachable!("it has an id"));
            assert!(out.sent.len() == 1 && out.forget.is_empty());
            out.reports
        };
        assert!(alone(None, &[R1]).is_empty(), "its node has said nothing yet");
        assert!(alone(Some(runs()), &[]).is_empty());
        assert_eq!(alone(None, &[R1]), [(id(R1), runs())]);
        assert_eq!(alone(Some(gave_up()), &[R1]), [(id(R1), gave_up())]);
        assert!(alone(Some(RoutineWatchReport::Stopped { reason: None }), &[R1]).is_empty());
    }

    /// Two routines on one trigger, the newer one's id kept since the older
    /// was off for a while; then both stop at once.
    fn both_stopped() -> Table {
        let mut t = Table::default();
        for who in [&[Rtn(R1, ""), Rtn(R2, "")][..], &[Rtn(R2, "")], &[Rtn(R1, ""), Rtn(R2, "")]] {
            t.listen(who);
            t.says(runs());
        }
        let out = t.nobody();
        assert!(out.forget.is_empty() && matches!(&out.seats[..], [(_, Some(seat))] if seat.id == id(R2) && seat.stopped));
        assert!(t.nobody().seats.is_empty(), "kept once");
        t
    }

    /// `R2-P2-1`: routines that stopped together go on from what their node
    /// kept for them all, whichever of them is back first.
    #[test]
    fn routines_that_stopped_together_go_on_from_where_they_were() {
        let mut t = both_stopped();
        let (back, out) = t.listen(&[Rtn(R1, ""), Rtn(R2, "")]);
        assert_eq!((back.routine.as_str(), from(&back)), (R2, Vec::new()), "under the id that has it");
        assert_eq!(out.forget, [(id(A), id(R1))]);

        // One of them alone; the other after its node said a word, or before.
        for heard in [false, true] {
            let mut t = both_stopped();
            let (back, out) = t.listen(&[Rtn(R1, "")]);
            assert_eq!((back.routine.as_str(), from(&back)), (R1, vec![R2.to_owned()]));
            assert!(out.forget.is_empty() && t.fans.handed_on(&id(R2)), "its node has yet to hand it over");
            if heard {
                t.says(runs());
            }
            let (both, out) = t.listen(&[Rtn(R1, ""), Rtn(R2, "")]);
            assert_eq!((both.routine.as_str(), from(&both)), (R1, vec![R2.to_owned()]));
            assert_eq!(out.forget.len(), usize::from(heard), "forgotten only once it is handed over");
        }

        // The one that has it, by itself: as it always was.
        let (back, _) = both_stopped().listen(&[Rtn(R2, "")]);
        assert_eq!((back.routine.as_str(), of(&back).cursor_epoch.as_str(), from(&back)), (R2, "", Vec::new()));
        // Reset meanwhile, it goes on from nothing, and what its id has is
        // the other's still.
        let mut t = both_stopped();
        let (reset, out) = t.listen(&[Rtn(R2, "reset@5")]);
        assert!(reset.routine != id(R2) && from(&reset).is_empty() && out.forget.is_empty());
        t.says(runs());
        let (sent, out) = t.listen_apart([Rtn(R1, ""), Rtn(R2, "reset@5")].map(wants).into());
        let back = sent.iter().find(|spec| spec.routine == id(R1)).unwrap();
        assert_eq!((from(back), t.under(&id(R1)), out.forget.len()), (vec![R2.to_owned()], vec![R1.to_owned()], 0));
    }

    /// `R4-M1`: a reset asked for while a routine was stopped, or beside
    /// others, is taken up as it is back by itself, whosever id has what it
    /// had read to.
    #[test]
    fn a_routine_reset_while_it_was_stopped_goes_on_from_nothing() {
        let (mut t, shared) = stopped_before(Sub("isb_1", false));
        let (back, out) = t.listen(&[Rtn(R1, "reset@5")]);
        assert_eq!((back.routine.as_str(), of(&back).cursor_epoch.as_str(), from(&back)), (R1, "reset@5", Vec::new()));
        assert_eq!(out.forget, [(id(A), shared)], "nobody is left to go on from that");
        // Reset while it listened under another's id; that one then left.
        let mut t = Table::default();
        t.listen(&[Rtn(R1, ""), Rtn(R2, "")]);
        t.says(runs());
        t.listen(&[Rtn(R1, ""), Rtn(R2, "reset@7")]);
        t.says(runs());
        let (left, _) = t.listen(&[Rtn(R2, "reset@7")]);
        assert_eq!((left.routine.as_str(), of(&left).cursor_epoch.as_str(), from(&left)), (R2, "reset@7", Vec::new()));
        // Taken up once: the next stop and start goes on.
        t.says(runs());
        t.nobody();
        let (again, _) = t.listen(&[Rtn(R2, "reset@7")]);
        assert_eq!((&again, from(&again)), (&left, Vec::new()));
    }

    /// `Gap 2`: whoever comes to a trigger while a routine that listened to it
    /// is stopped is told nothing from before, and the routine, once back,
    /// goes on from where it was: each by itself until one of them is over.
    #[test]
    fn a_routine_goes_on_from_where_it_was_though_another_came_while_it_was_stopped() {
        for newcomer in [Sub("isb_2", false), Rtn(R3, "")] {
            // Its own seat, one it shared, and one of the hub's own it went on in.
            let alone = || {
                let mut t = Table::default();
                t.listen(&[Rtn(R1, "")]);
                t.says(runs());
                t.nobody();
                (t, id(R1))
            };
            for (mut t, had) in [alone(), stopped_before(Sub("isb_1", false))] {
                let (new, out) = t.listen(&[newcomer]);
                assert!(from(&new).is_empty() && new.routine != had && out.forget.is_empty(), "nothing from before");
                assert!(t.fans.keeps(&had) && t.fans.seats.len() == 2);
                t.says(runs());
                assert!(t.listen(&[newcomer]).1.seats.is_empty(), "kept once");
                // A hub started again reads both back.
                let seats: HashMap<String, Seat> = serde_json::from_str(&serde_json::to_string(&t.fans.seats).unwrap()).unwrap();
                assert_eq!(seats, t.fans.seats);

                let (sent, out) = t.listen_apart([newcomer, Rtn(R1, "")].map(wants).into());
                assert_eq!(sent.len(), 2);
                let back = sent.iter().find(|spec| spec.routine == id(R1)).unwrap();
                let goes_on = if had == id(R1) { Vec::new() } else { vec![had.to_string()] };
                assert_eq!((from(back), t.under(&id(R1)), of(back).shared, out.forget.len()), (goes_on, vec![R1.to_owned()], false, 0));
                assert!(sent.contains(&new), "the one that came goes on as it was");
                t.says(runs());
                // The newcomer gone, the routine goes on as it is, and has the
                // trigger's own place again: whoever comes next shares it.
                let before = back.clone();
                t.listen(&[Rtn(R1, "")]);
                t.existing.remove(&id(R3));
                assert_eq!(t.listen(&[Rtn(R1, "")]).0, before, "not started again for it");
                assert_eq!(t.fans.seats.len(), 1);
                let (both, _) = t.listen(&[Rtn(R1, ""), Sub("isb_3", false)]);
                assert_eq!((both.routine.as_str(), t.under(&id(R1)).len()), (R1, 2));
            }
        }
        // All back at once: those who listened go on, who came since does not.
        let (mut t, had) = stopped_before(Sub("isb_1", false));
        let (sent, _) = t.listen_apart([Rtn(R1, ""), Sub("isb_2", false), View].map(wants).into());
        let new = sent.iter().find(|spec| spec.routine != id(R1)).unwrap();
        assert_eq!((sent.len(), from(new).len(), from(sent.iter().find(|spec| spec.routine == id(R1)).unwrap())), (2, 0, vec![had.to_string()]));
        // Removed while another runs: what was kept for it alone goes too.
        let (mut t, had) = stopped_before(Sub("isb_1", false));
        t.listen(&[Sub("isb_2", false)]);
        t.says(runs());
        t.existing.remove(&id(R1));
        assert_eq!(t.listen(&[Sub("isb_2", false)]).1.forget, [(id(A), had)]);
        assert_eq!(t.fans.seats.len(), 1);
    }

    /// A View, told only to list again, never makes a second watcher of a
    /// trigger a routine is back on.
    #[test]
    fn a_view_goes_with_the_routine_that_is_back() {
        let mut t = both_stopped();
        let (view, _) = t.listen(&[View]);
        assert_eq!((&view.routine, from(&view).len()), (&view_id(), 0));
        t.says(runs());
        let (back, _) = t.listen(&[View, Rtn(R1, "")]);
        assert_eq!((back.routine.as_str(), from(&back), t.under(&id(R1)).len()), (R1, vec![R2.to_owned()], 2));
        t.says(runs());
        assert_eq!(t.listen(&[View, Rtn(R1, "")]).0, back);
        assert_eq!(t.fans.seats.len(), 1);
    }

    /// `Gap 1`: the routine whose id has what several had read to is removed,
    /// or set on another trigger, while all are stopped: it stays there for
    /// the rest until they have gone on from it.
    #[test]
    fn what_stopped_routines_had_read_to_outlives_the_one_it_was_kept_under() {
        // Removed.
        let mut t = both_stopped();
        t.existing.remove(&id(R2));
        assert!(t.nobody().forget.is_empty() && t.fans.keeps(&id(R2)), "its node is not told to forget it");
        let (back, _) = t.listen(&[Rtn(R1, "")]);
        assert_eq!((back.routine.as_str(), from(&back)), (R1, vec![R2.to_owned()]));
        t.says(runs());
        assert!(!t.fans.keeps(&id(R2)) && !t.fans.handed_on(&id(R2)));
        // And the last of them too: nothing else would have it forgotten.
        let mut t = both_stopped();
        t.existing.remove(&id(R2));
        t.nobody();
        t.existing.remove(&id(R1));
        assert_eq!(t.nobody().forget, [(id(A), id(R2))]);

        // Set on another trigger: its node would let go of what an id kept for
        // one before, so it runs that under another until the rest have it.
        let elsewhere = |epoch: &'static str| {
            let mut one = wants(Rtn(R2, epoch));
            one.key = key_of(&id(A), "wacli", Some("me"), "chats.changed", &BTreeMap::new(), false);
            one.run.trigger_id = "chats.changed".into();
            if let Some(run) = one.alone.as_mut().and_then(|spec| spec.integration.as_mut()) {
                run.trigger_id = "chats.changed".into();
            }
            one
        };
        let mut t = both_stopped();
        let (sent, out) = t.listen_apart(vec![elsewhere("")]);
        assert!(sent.len() == 1 && sent[0].routine != id(R2) && of(&sent[0]).trigger_id == "chats.changed" && out.forget.is_empty());
        assert_eq!(t.under(&sent[0].routine), [R2]);
        t.says(runs());
        let (both, out) = t.listen_apart(vec![elsewhere(""), wants(Rtn(R1, ""))]);
        assert_eq!((from(both.iter().find(|spec| spec.routine == id(R1)).unwrap()), out.forget.len()), (vec![R2.to_owned()], 0));
        t.says(runs());
        // Now its own again, going on from where the other was.
        let (both, _) = t.listen_apart(vec![elsewhere(""), wants(Rtn(R1, ""))]);
        assert_eq!(from(both.iter().find(|spec| spec.routine == id(R2)).unwrap()), [sent[0].routine.to_string()]);
        // By itself on the trigger it left: nothing there is anyone's.
        let mut t = Table::default();
        t.listen(&[Rtn(R2, "")]);
        t.says(runs());
        t.nobody();
        let (sent, _) = t.listen_apart(vec![elsewhere("")]);
        assert_eq!((sent[0].routine.as_str(), t.fans.seats.len()), (R2, 1));
    }

    /// A routine that stopped beside `other`, which went on without it and
    /// then ended too; and the id that has what the routine goes on from.
    fn stopped_before(other: Who) -> (Table, RoutineId) {
        let mut t = Table::default();
        t.listen(&[Rtn(R1, ""), other]);
        t.says(runs());
        let (on, _) = t.listen(&[other]);
        assert_eq!((from(&on), on.routine == id(R1)), (vec![R1.to_owned()], false));
        t.says(runs());
        let out = t.nobody();
        assert!(out.forget.is_empty() && matches!(&out.seats[..], [(_, Some(seat))] if seat.id == on.routine && seat.stopped));
        assert!(t.nobody().seats.is_empty(), "kept once");
        (t, on.routine)
    }

    /// `R3-P2-1`: a routine that stopped beside a subscription goes on from
    /// where that one was, though it ended first; its node forgets that once
    /// nobody is there to.
    #[test]
    fn a_routine_goes_on_from_a_subscription_that_ended_while_it_was_stopped() {
        let (mut t, shared) = stopped_before(Sub("isb_1", true));
        let (back, out) = t.listen(&[Rtn(R1, "")]);
        assert_eq!((back.routine.as_str(), of(&back).cursor_epoch.as_str(), of(&back).shared, from(&back)), (R1, "", false, vec![shared.to_string()]));
        assert!(out.forget.is_empty() && t.fans.handed_on(&shared), "its node has yet to hand it over");
        t.says(runs());
        // By itself from then on: no more is kept than its own.
        assert!(t.nobody().forget.is_empty());
        assert_eq!(from(&t.listen(&[Rtn(R1, "")]).0), Vec::<String>::new());

        // The routine removed, or the trigger another's now.
        let (mut t, shared) = stopped_before(Sub("isb_1", false));
        t.existing.remove(&id(R1));
        assert_eq!(t.nobody().forget, [(id(A), shared)]);
        assert!(t.fans.seats.is_empty());
    }

    /// The same beside a View, which may come and go by itself meanwhile.
    #[test]
    fn a_routine_goes_on_from_a_view_that_ended_while_it_was_stopped() {
        for again in [false, true] {
            let (mut t, view) = stopped_before(View);
            assert_eq!(view, view_id());
            if again {
                // What is kept under its id is the routine's meanwhile.
                let (alone, out) = t.listen(&[View]);
                assert_eq!((alone.routine == view_id(), from(&alone), out.forget.len()), (false, Vec::new(), 0));
                t.says(runs());
                assert_eq!(t.nobody().forget, [(id(A), alone.routine)]);
            }
            let (back, out) = t.listen(&[Rtn(R1, "")]);
            assert_eq!((back.routine.as_str(), of(&back).shared, from(&back), out.forget.len()), (R1, false, vec![view_id().to_string()], 0));
        }
    }

    /// What stopped routines had read to is theirs: whoever asks for the same
    /// trigger later is not told what came before; and it goes with the last
    /// routine it was kept for.
    #[test]
    fn nobody_else_goes_on_from_what_stopped_routines_had_read_to() {
        for who in [Rtn(R3, ""), View, Sub("isb_1", false)] {
            let (new, out) = both_stopped().listen(&[who]);
            assert!(from(&new).is_empty() && new.routine != id(R2) && out.forget.is_empty());
        }
        let mut t = both_stopped();
        t.existing.remove(&id(R2));
        assert!(t.nobody().seats.is_empty(), "another that listened is there");
        t.existing.remove(&id(R1));
        assert!(matches!(&t.nobody().seats[..], [(_, None)]) && t.fans.seats.is_empty());
        // A View's is let go at once.
        let mut t = Table::default();
        t.listen(&[View]);
        assert!(t.nobody().forget.is_empty() && t.fans.seats.is_empty());
    }

    /// `S3-P2-2`: one that ended and one like it made at once never share an
    /// id, so a late word to forget the first is not the second's.
    #[test]
    fn each_watcher_of_the_hubs_own_has_an_id_of_its_own() {
        let mut t = Table::default();
        let (first, _) = t.listen(&[Sub("isb_1", false)]);
        assert_eq!(t.nobody().forget, [(id(A), first.routine.clone())]);
        let (second, _) = t.listen(&[Sub("isb_2", false)]);
        assert_ne!(first.routine, second.routine);
        assert!(from(&second).is_empty(), "nor reads on from what the first had read to");
    }

    /// `S3-P2-3`: one its node gave up on is tried again for whoever comes to
    /// it, whatever they are; and `S2-P2-1`: for those left once a
    /// subscription went, whose asking may be all that failed.
    #[test]
    fn a_watcher_given_up_on_is_tried_again_for_who_comes_and_once_a_subscription_left() {
        let mut t = Table::default();
        let (first, _) = t.listen(&[View, Sub("isb_1", false)]);
        t.says(gave_up());
        assert_eq!(t.listen(&[View, Sub("isb_1", false)]).0, first, "nobody new: it rests");
        t.says(gave_up());
        let (again, out) = t.listen(&[View, Sub("isb_1", false), Sub("isb_2", false)]);
        assert_eq!((again.fingerprint == first.fingerprint, again.restart_nonce), (true, first.restart_nonce + 1));
        assert!(out.waits.is_empty() && t.fans.running.values().all(|fan| fan.report.is_none()), "how it does is yet to be said");

        let mut t = Table::default();
        let (all, _) = t.listen(&[Rtn(R1, ""), Rtn(R2, ""), Sub("isb_1", false)]);
        t.says(gave_up());
        let (left, _) = t.listen(&[Rtn(R1, ""), Rtn(R2, "")]);
        assert_eq!((left.fingerprint == all.fingerprint, left.restart_nonce), (true, all.restart_nonce + 1));
        t.says(gave_up());
        assert_eq!(t.listen(&[Rtn(R1, ""), Rtn(R2, "")]).0, left, "failing by themselves, it rests");

        // Failing, not given up on: who comes waits for the same, said so.
        let mut t = Table::default();
        t.listen(&[View, Sub("isb_1", false)]);
        t.says(RoutineWatchReport::Failed { node: id(A), error: "no network".into(), parked: false });
        let (_, out) = t.listen(&[View, Sub("isb_1", false), Sub("isb_2", false)]);
        assert_eq!(out.waits, [("isb_2".to_owned(), id(A), "no network".to_owned())]);
    }

    #[test]
    fn a_failure_beside_a_subscription_is_no_crash_of_a_routines() {
        for parked in [false, true] {
            let failed = RoutineWatchReport::Failed { node: id(A), error: "store is locked".into(), parked };
            assert_eq!(for_routine(&failed, true), RoutineWatchReport::Waiting { node: Some(id(A)), reason: "store is locked".into() });
            assert_eq!(for_routine(&failed, false), failed, "its own, by itself");
        }
        assert_eq!(for_routine(&runs(), true), runs());
    }

    #[test]
    fn a_views_refresh_watch_id_is_stable_and_never_a_routines() {
        let host: NodeId = "nod_01JD0000000000000000000031".parse().unwrap();
        let other: NodeId = "nod_01JD0000000000000000000032".parse().unwrap();
        let id = view_watch_id(&host, "github|prf_1", "issues.created");
        assert_eq!(id, view_watch_id(&host, "github|prf_1", "issues.created"), "the same on every start");
        assert_eq!(RoutineId::parse(id.as_str()), Ok(id.clone()));
        for differs in [view_watch_id(&other, "github|prf_1", "issues.created"), view_watch_id(&host, "github|prf_2", "issues.created"), view_watch_id(&host, "github|prf_1", "prs.opened")] {
            assert_ne!(id, differs);
        }
    }

    /// A forge's profile found good or not at its last check is the same
    /// trigger, one's own or shared; its server changed is another.
    #[test]
    fn a_profiles_health_makes_no_other_trigger_of_it() {
        let trigger: pill_proto::IntegrationTriggerWatch = serde_json::from_value(serde_json::json!({ "integration_id": "forgejo", "profile_id": "work", "trigger_id": "issues.new" })).unwrap();
        let of = |host: &str, checked: bool| {
            let run = serde_json::json!({ "run": { "integration_id": "forgejo", "profile": "work", "program": "tea", "forge_token": { "host": host, "checked": checked } }, "integration_id": "forgejo", "profile_id": "work", "trigger_id": "issues.new", "kind": "poll" });
            trigger_fingerprint(&trigger, &serde_json::from_value(run).unwrap())
        };
        assert_eq!(of("codeberg.org", true), of("codeberg.org", false));
        assert_ne!(of("codeberg.org", true), of("git.example.org", true));
    }

    #[test]
    fn a_watchers_fingerprint_changes_with_what_it_runs() {
        let watch = RoutineWatch {
            script: RoutineScript::Argv { program: "/usr/bin/tail".into(), args: vec!["-F".into()], cwd: None },
            runs_on: RoutineRunsOn::ProjectDefault,
            debounce_ms: None,
            coalesce: true,
            env_keys: Vec::new(),
            env_secrets: BTreeMap::new(),
        };
        let again = watch.clone();
        assert_eq!(watch_fingerprint(&watch), watch_fingerprint(&again));
        assert_ne!(watch_fingerprint(&watch), watch_fingerprint(&RoutineWatch { env_keys: vec!["TOKEN".into()], ..again.clone() }));
        // Track 3: a secret given under another name changes it too, by the
        // variable and by the secret it names.
        let aliased = RoutineWatch { env_secrets: [("GH_TOKEN".to_owned(), "github-token".to_owned())].into_iter().collect(), ..again.clone() };
        assert_ne!(watch_fingerprint(&watch), watch_fingerprint(&aliased));
        let other = RoutineWatch { env_secrets: [("GH_TOKEN".to_owned(), "other-token".to_owned())].into_iter().collect(), ..again };
        assert_ne!(watch_fingerprint(&aliased), watch_fingerprint(&other));
    }

    /// A gate's integration call that exited 0 but was cut: only a stream
    /// at the cap is blamed for its length; a cut with neither at the cap
    /// (a reading that stopped short, a piece dropped at its end, scrubbing
    /// that shrank what ran over) is told as cut output, never as too long.
    #[test]
    fn a_cut_gate_call_blames_only_a_stream_at_the_cap() {
        let ran = |stdout: String, stderr: String, truncated: bool| {
            IntegrationResult::Ran(pill_proto::integrations_exec::IntegrationRunOutput { exit_code: Some(0), stdout, stdout_base64: None, stdout_spool: None, stdout_spool_error: None, stderr, truncated, duration_ms: 1, live_view_url: None })
        };
        assert_eq!(poll_output(ran("ok".into(), "warn".into(), false)), Ok("ok".to_owned()), "not cut: what it printed");
        let big = "x".repeat(ROUTINE_PAYLOAD_MAX);
        let why = poll_output(ran(big.clone(), "warn".into(), true)).unwrap_err();
        assert_eq!(why, format!("its integration call printed more than {ROUTINE_PAYLOAD_MAX} bytes: narrow what it asks for"));
        let mut err = "e".repeat(ROUTINE_PAYLOAD_MAX - 4);
        err.push_str("last");
        let why = poll_output(ran("partial".into(), err, true)).unwrap_err();
        assert!(why.starts_with(&format!("its integration call's error output ran past {ROUTINE_PAYLOAD_MAX} bytes, so what it printed may not be whole: ")), "{why}");
        assert!(why.ends_with("last") && why.len() < ROUTINE_ERROR_MAX, "{}", why.len());
        let why = poll_output(ran("partial".into(), "  \n".into(), true)).unwrap_err();
        assert_eq!(why, format!("its integration call's output was truncated or incomplete (limit {ROUTINE_PAYLOAD_MAX} bytes), so what it printed may not be whole"));
        let why = poll_output(ran("partial".into(), " token expired soon\n".into(), true)).unwrap_err();
        assert_eq!(why, format!("its integration call's output was truncated or incomplete (limit {ROUTINE_PAYLOAD_MAX} bytes), so what it printed may not be whole: token expired soon"));
        // Cut on a character's boundary just short of the cap: not at it.
        let why = poll_output(ran("x".repeat(ROUTINE_PAYLOAD_MAX - 1), String::new(), true)).unwrap_err();
        assert_eq!(why, format!("its integration call's output was truncated or incomplete (limit {ROUTINE_PAYLOAD_MAX} bytes), so what it printed may not be whole"));
        for why in [poll_output(ran("partial".into(), String::new(), true)).unwrap_err(), poll_output(ran("partial".into(), "w".into(), true)).unwrap_err()] {
            assert!(!why.contains("printed more than") && !why.contains("error output ran past"), "{why}");
        }
    }

    /// A gate's integration call that never ran because its machine was
    /// away, went away or did not answer is `infra`; one refused, from
    /// before, answered oddly or that failed on its own is the routine's.
    #[test]
    fn a_gate_calls_transport_failure_is_infra_and_the_rest_its_own() {
        for why in ["Studio is away", "the machine went away", "the machine did not answer"] {
            let failed = poll_result(Err(IntegrationCallError::Transport(why.into()))).unwrap_err();
            assert_eq!(failed, PollFailed { why: format!("its integration call did not run: {why}"), infra: true });
        }
        // So is one never sent for want of its machine: away before it was
        // queued, or as what a removed profile left was to be wiped first.
        // Never sent for anything else (that wipe refused), it is not.
        for transport in [true, false] {
            let failed = poll_result(Err(IntegrationCallError::NotSent { why: "Studio is away".into(), transport })).unwrap_err();
            assert_eq!(failed, PollFailed { why: "its integration call did not run: Studio is away".into(), infra: transport });
        }
        let older = "Studio runs a pill.dev from before integrations run for other machines: update this machine's pill.dev, then retry";
        let failed = poll_result(Err(IntegrationCallError::NotSent { why: older.into(), transport: false })).unwrap_err();
        assert_eq!(failed, PollFailed { why: format!("its integration call did not run: {older}"), infra: false });
        let oddly = "the machine answered something else";
        let failed = poll_result(Err(IntegrationCallError::Other(oddly.into()))).unwrap_err();
        assert_eq!(failed, PollFailed { why: format!("its integration call did not run: {oddly}"), infra: false });
        let refused = poll_result(Ok(IntegrationResult::Refused { reason: "not granted".into() })).unwrap_err();
        assert_eq!(refused, PollFailed { why: "its integration call was refused: not granted".into(), infra: false });
        let exit = IntegrationResult::Ran(pill_proto::integrations_exec::IntegrationRunOutput { exit_code: Some(2), stdout: String::new(), stdout_base64: None, stdout_spool: None, stdout_spool_error: None, stderr: "bad flag".into(), truncated: false, duration_ms: 1, live_view_url: None });
        let failed = poll_result(Ok(exit)).unwrap_err();
        assert_eq!(failed, PollFailed { why: "its integration call exited with code 2: bad flag".into(), infra: false });
        assert!(IntegrationCallError::Transport("x".into()).is_transport() && !IntegrationCallError::Other("x".into()).is_transport());
    }
    /// How a script's end is told to the record from its node's answer: one
    /// cut short is `infra`; one its node refused or could not start says so
    /// as its machine's words, never as a signal; a real signal keeps what
    /// the program printed; an empty error is no error.
    #[test]
    fn a_scripts_end_is_said_as_its_node_answered_it() {
        let frame = |cancelled: bool, error: Option<&str>, stderr: &str| RoutineScriptResultFrame {
            run: id("run_01J00000000000000000000001"),
            routine: id("rtn_01J00000000000000000000001"),
            stage: RoutineScriptStage::Script,
            duration_ms: 5,
            exit_code: None,
            timed_out: false,
            cancelled,
            stdout: String::new(),
            stderr: stderr.into(),
            gate: None,
            error: error.map(str::to_owned),
        };
        let said = |f: &RoutineScriptResultFrame| match finished(f, id(A), GateMode::default(), "cancelled on its node: it went away") {
            Command::HubRoutineScriptFinished(end) => (end.error, end.infra, end.exit_code),
            other => panic!("{other:?}"),
        };
        assert_eq!(said(&frame(true, Some("not run"), "")), (Some("cancelled on its node: it went away".into()), true, None), "cut short: infra");
        assert_eq!(
            said(&frame(false, Some("  could not start bash: No such file  "), "")),
            (Some("its script failed on its machine: could not start bash: No such file".into()), false, None),
            "refused on its node: its own failure"
        );
        assert_eq!(said(&frame(false, Some("its script cannot run here"), "")), (Some("its script cannot run here".into()), false, None), "never said twice");
        assert_eq!(said(&frame(false, None, "Killed\n")), (Some("Killed".into()), false, None), "a real signal keeps what it printed");
        assert_eq!(said(&frame(false, Some("  \n "), "Segmentation fault\n")), (Some("Segmentation fault".into()), false, None), "an empty error is no error");
    }

    /// Each routine's integration trigger is given what its place may use past
    /// another's whose integration does not read: that one alone is told
    /// apart as not read, never as not given. A gate's call is planned past another integration's connection
    /// too. A store that does not answer gives none of them.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_routines_trigger_and_its_gates_call_are_read_past_another_integrations_rows() {
        use crate::integrations::tests::{Unread, UnreadHub};
        let w = UnreadHub::new("trigger-uses-past", &["github", "wacli"]).await;
        let mut made: HashMap<&str, RoutineId> = HashMap::new();
        for (integration, trigger) in [("github", "prs.opened"), ("wacli", "messages.new")] {
            let routine = serde_json::json!({
                "scope": { "kind": "project", "project": w.project },
                "name": integration,
                "when": { "kind": "integration_trigger", "integration_id": integration, "profile_id": "work", "trigger_id": trigger },
                "does": { "kind": "turn", "text": "Look." },
            });
            made.insert(integration, w.owner(&format!("routine-{integration}"), "routine.create", routine).await.parse().unwrap());
        }
        let hub = &w.hub;
        let worker = Worker::new(hub.record.clone(), hub.nodes.clone(), hub.keys.clone(), hub.way.clock.clone(), hub.record.revision());
        let (routines, rows) = worker.rows().await.unwrap();
        // The profile each is given, by its integration.
        let given = async || {
            let uses = worker.trigger_uses(&routines, &rows).await?;
            assert_eq!(uses.len(), 2, "each is answered for");
            Some(["github", "wacli"].map(|of| match &uses[&made[of]] {
                TriggerUse::Given(used) => used.profile.as_ref().unwrap().slug.clone(),
                TriggerUse::NotGiven => "not given".to_owned(),
                TriggerUse::Unreadable(_) => "unreadable".to_owned(),
            }))
        };
        let (work, unreadable) = (|| "work".to_owned(), || "unreadable".to_owned());
        assert_eq!(given().await, Some([work(), work()]), "the premise");
        let polls = async || {
            let (scope, at) = (Scope::Project { project: w.project.clone() }, pill_proto::EffectiveRuntime::Node { node: w.node.clone() });
            let now = hub.way.clock.now();
            hub.record.read(move |store| Ok(poll_use(store, &scope, "github", "work", &at, now)?.map(|(used, planned)| planned == crate::integrations::Planned::Profile(used.profile.unwrap().id)))).await
        };
        assert_eq!(polls().await.unwrap(), Some(true), "the premise");
        for table in [Unread::CONNECTIONS, Unread::PROFILES, Unread::POLICIES] {
            let (uses, poll) = w.spoiled(table, "wacli", async { (given().await, polls().await) }).await;
            assert_eq!((uses, poll.unwrap()), (Some([work(), unreadable()]), Some(true)), "WhatsApp's {table}");
            let (uses, poll) = w.spoiled(table, "github", async { (given().await, polls().await) }).await;
            assert_eq!(uses, Some([unreadable(), work()]), "GitHub's {table}");
            assert!(poll.is_err(), "its own {table}");
            let (uses, poll) = w.without(table, async { (given().await, polls().await) }).await;
            assert!(uses.is_none() && poll.is_err(), "no {table}: {uses:?}");
            assert_eq!(given().await, Some([work(), work()]), "{table}: read again");
        }
        w.end().await;
    }

    /// A trigger that polls its integration's program only looks at its machine:
    /// one only looked at so far stays so. Any other may sign in there: one that
    /// polls its MCP server's tool, which starts that server, and one that
    /// streams.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_trigger_that_polls_a_program_only_looks_at_its_machine() {
        use crate::integrations::used_places::{Noting, Used};
        use pill_proto::integrations_exec::IntegrationRunSpec;
        use pill_proto::TriggerRunKind::{McpPoll, Poll, Stream};
        let w = crate::integrations::tests::UnreadHub::new("trigger-looks", &["github", "wacli"]).await;
        let hub = &w.hub;
        let mut worker = Worker::new(hub.record.clone(), hub.nodes.clone(), hub.keys.clone(), hub.way.clock.clone(), hub.record.revision());
        let files = hub.nodes.files();
        for (integration, starts) in [("github", McpPoll), ("wacli", Stream)] {
            let row = hub.record.read(move |store| store.integration_profiles_of(integration)).await.unwrap().remove(0);
            let used = Used::of(&(w.node.clone(), integration.to_owned(), row.slug.clone()), row.id.as_str());
            files.note_places(vec![used.clone()], Noting::Look { tested: false });
            for (kind, left) in [(Poll, false), (starts, true), (Poll, true)] {
                let mut run = a_trigger_run(kind, IntegrationRunSpec { integration_id: integration.into(), profile: row.slug.clone(), ..IntegrationRunSpec::default() });
                run.integration_id = integration.into();
                assert_eq!(worker.waits_for_wipe(&w.node, &run, Some(&row)).await, None, "{integration}, {kind:?}");
                assert_eq!(files.may_keep_sign_in(&used), Ok(left), "{integration}, {kind:?}");
            }
        }
        drop((worker, files));
        w.end().await;
    }

    /// A routine whose integration does not read waits, on still, and says so
    /// as that, never as one not given its profile; it is looked at again
    /// soon, and another's goes on as it was. Each reason is said again as
    /// what holds it changes back.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_routine_whose_integration_does_not_read_waits_and_is_never_said_not_given() {
        use crate::integrations::tests::{Unread, UnreadHub};
        use crate::integrations::ROUTINE_NOT_GIVEN;
        let w = UnreadHub::new("trigger-waits-unread", &["github", "wacli"]).await;
        let mut made: Vec<RoutineId> = Vec::new();
        for (integration, trigger) in [("github", "prs.opened"), ("wacli", "messages.new")] {
            let routine = serde_json::json!({
                "scope": { "kind": "project", "project": w.project },
                "name": integration,
                "when": { "kind": "integration_trigger", "integration_id": integration, "profile_id": "work", "trigger_id": trigger },
                "does": { "kind": "turn", "text": "Look." },
            });
            made.push(w.owner(&format!("routine-{integration}"), "routine.create", routine).await.parse().unwrap());
        }
        let hub = &w.hub;
        let mut worker = Worker::new(hub.record.clone(), hub.nodes.clone(), hub.keys.clone(), hub.way.clock.clone(), hub.record.revision());
        let now = hub.way.clock.now();
        let given = async |id: &str, all: bool| {
            let access = serde_json::json!({ "place": { "kind": "project", "project": w.project }, "integration_id": "github", "all_profiles": all, "max_capability_tier": "standard" });
            w.owner(id, "integration.set_access", access).await;
        };
        // What each waits for as this worker has it, by GitHub's then
        // WhatsApp's, and when it looks again.
        let looks = async |worker: &mut Worker| {
            assert!(worker.work_out().await, "the record is read");
            let why = [0, 1].map(|n| worker.said_waiting.get(&made[n]).or_else(|| worker.said_broken.get(&made[n])).cloned().unwrap_or_default());
            (why, worker.next_look)
        };
        // What its row says, and whether it is on.
        let row = async || {
            let id = made[0].clone();
            let row = hub.record.read(move |store| store.find::<pill_proto::Routine>(id.as_str())).await.unwrap().unwrap();
            let said = match row.watch.map(|watch| watch.status) {
                Some(pill_proto::RoutineWatchStatus::Waiting { reason, .. }) => reason,
                other => panic!("{other:?}"),
            };
            (row.state, said)
        };
        // Its machine is not here: what each waits for otherwise.
        let ([away, others], looked) = looks(&mut worker).await;
        assert!(!away.is_empty() && !others.is_empty() && looked.is_none(), "the premise: {away} {others}");
        assert_eq!(row().await, (RoutineState::On, away.clone()), "the premise");
        for table in [Unread::CONNECTIONS, Unread::PROFILES, Unread::POLICIES] {
            let ([why, other], looked) = w.spoiled(table, "github", looks(&mut worker)).await;
            // Its owner is told of it by its name, and the hub's log why.
            assert_eq!(why, "what its place may use of GitHub could not be read from the record: the hub's log says why", "{table}");
            assert!(!why.contains(ROUTINE_NOT_GIVEN) && worker.said_unreadable.keys().eq([&made[0]]), "{table}");
            let (_, err) = worker.said_unreadable[&made[0]].split_once("of github could not be read: ").expect("the log's line");
            assert!(!err.is_empty() && !why.contains(err), "{table}: {err}");
            assert_eq!((other, looked), (others.clone(), Some(now + TELL_AGAIN_MS)), "{table}: the other's as it was, and looked at again");
            assert_eq!(row().await, (RoutineState::On, why), "{table}");
            assert_eq!(looks(&mut worker).await, ([away.clone(), others.clone()], None), "{table}: read again");
            assert!(worker.said_unreadable.is_empty(), "{table}: said again, should it come back");
            assert_eq!(row().await, (RoutineState::On, away.clone()), "{table}: read again");
        }

        // Not given it, then not read, then not given it once more.
        given("access-none", false).await;
        for turn in 0..2 {
            let ([why, _], looked) = looks(&mut worker).await;
            assert!(why.contains(ROUTINE_NOT_GIVEN) && looked.is_none(), "{turn}: {why}");
            assert_eq!(row().await, (RoutineState::On, why), "{turn}");
            // Its profiles are read before what its place is given.
            let ([why, _], _) = w.spoiled(Unread::PROFILES, "github", looks(&mut worker)).await;
            assert!(why.contains("could not be read"), "{turn}: {why}");
            assert_eq!(row().await, (RoutineState::On, why), "{turn}");
        }
        w.end().await;
    }

    /// A routine whose trigger does not run says why again once it changed in
    /// what has no bearing on that, and only then: it never stays stopped.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_routine_whose_trigger_is_refused_says_why_again_once_it_changed() {
        use crate::integrations::tests::UnreadHub;
        use pill_proto::RoutineWatchStatus;
        let w = UnreadHub::new("trigger-refused-changed", &["github"]).await;
        let when = |debounce: u64| serde_json::json!({ "kind": "integration_trigger", "integration_id": "github", "profile_id": "work", "trigger_id": "prs.opened", "debounce_ms": debounce });
        let routine = serde_json::json!({
            "scope": { "kind": "project", "project": w.project },
            "name": "Refused",
            "when": when(1_000),
            "does": { "kind": "turn", "text": "Look." },
        });
        let id: RoutineId = w.owner("routine", "routine.create", routine).await.parse().unwrap();
        // Its profile is given still, so it may be changed: the machine that
        // keeps it is gone.
        w.owner("unpaired", "node.revoke", serde_json::json!({ "node": w.node })).await;
        let hub = &w.hub;
        // As the hub's own routines leave it, once they saw all there is.
        let row = async || {
            hub.routines.settle().await;
            let id = id.clone();
            hub.record.read(move |store| store.find::<pill_proto::Routine>(id.as_str())).await.unwrap().unwrap()
        };
        let refused = |row: &pill_proto::Routine| row.state == RoutineState::On && matches!(&row.watch.as_ref().expect("it watches").status, RoutineWatchStatus::Waiting { node: None, reason } if reason.contains("no longer paired"));
        let first = row().await;
        assert!(refused(&first), "the premise: {:?} {:?}", first.state, first.watch);
        for debounce in [5_000, 9_000] {
            w.owner(&format!("changed-{debounce}"), "routine.update", serde_json::json!({ "routine": id, "when": when(debounce) })).await;
            let changed = row().await;
            assert!(refused(&changed), "{debounce}: {:?} {:?}", changed.state, changed.watch);
            // Said, it is not said again.
            hub.routines.view_watches_changed();
            assert_eq!(row().await.rev, changed.rev, "{debounce}: said once");
        }
        w.end().await;
    }

    /// A routine moved from one integration that does not read to another that
    /// does not for the very same reason: the hub's log says so of the other
    /// too, and once.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_routine_moved_to_another_integration_that_does_not_read_is_said_of_that_one_too() {
        use crate::integrations::tests::{Unread, UnreadHub};
        let w = UnreadHub::new("trigger-moved-unread", &["github", "wacli"]).await;
        let when = |integration: &str, trigger: &str| serde_json::json!({ "kind": "integration_trigger", "integration_id": integration, "profile_id": "work", "trigger_id": trigger });
        let routine = serde_json::json!({
            "scope": { "kind": "project", "project": w.project },
            "name": "Moved",
            "when": when("github", "prs.opened"),
            "does": { "kind": "turn", "text": "Look." },
        });
        let id: RoutineId = w.owner("routine", "routine.create", routine).await.parse().unwrap();
        let hub = &w.hub;
        let mut worker = Worker::new(hub.record.clone(), hub.nodes.clone(), hub.keys.clone(), hub.way.clock.clone(), hub.record.revision());
        let line = async |worker: &mut Worker| {
            assert!(worker.work_out().await, "the record is read");
            worker.said_unreadable.get(&id).cloned().expect("said")
        };
        let github = w.spoiled(Unread::CONNECTIONS, "github", line(&mut worker)).await;
        // Never read in between by this worker: what it said of GitHub stands.
        w.owner("moved", "routine.update", serde_json::json!({ "routine": id, "when": when("wacli", "messages.new") })).await;
        let (wacli, again) = w.spoiled(Unread::CONNECTIONS, "wacli", async { (line(&mut worker).await, line(&mut worker).await) }).await;
        let why = |line: &str, of: &str| line.split_once(&format!("of {of} could not be read: ")).unwrap_or_else(|| panic!("{of}: {line}")).1.to_owned();
        assert_eq!(why(&github, "github"), why(&wacli, "wacli"), "the premise: the same reason");
        assert_eq!(wacli, again, "said once while it stands");
        assert!(worker.work_out().await && worker.said_unreadable.is_empty(), "read again");
        w.end().await;
    }

    /// A thread's subscription whose integration does not read waits, says so
    /// by the integration's name and never in the store's own words, which go
    /// to the hub's log once while it stands; another's goes on as it was.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_subscription_whose_integration_does_not_read_waits_by_its_name_and_the_log_says_why() {
        use crate::integrations::tests::{Unread, UnreadHub};
        let w = UnreadHub::new("subscription-unread", &["github", "wacli"]).await;
        let hub = &w.hub;
        // This worker's own, so the hub's changes none of them meanwhile.
        let subs = Arc::new(Subscriptions::in_memory());
        let now = hub.way.clock.now();
        let mut ids = Vec::new();
        for (integration, trigger) in [("github", "prs.opened"), ("wacli", "messages.new")] {
            let said = subscriptions::call(&hub.way, &w.thread, "integration_subscribe", &serde_json::json!({ "integration": integration, "trigger": trigger })).await.unwrap();
            let id = said["subscription_id"].as_str().unwrap().to_owned();
            subs.insert(&hub.way.subscriptions.get(&id).unwrap().unwrap(), now).unwrap();
            ids.push(id);
        }
        let mut worker = Worker::new(hub.record.clone(), hub.nodes.clone(), hub.keys.clone(), hub.way.clock.clone(), hub.record.revision());
        worker.subscriptions = Some(subs.clone());
        let looks = async |worker: &mut Worker| {
            assert!(worker.work_out().await, "the record is read");
            [0, 1].map(|n| subs.get(&ids[n]).unwrap().unwrap().waiting.unwrap_or_default())
        };
        let before = looks(&mut worker).await;
        assert!(before.iter().all(|why| !why.is_empty() && !why.contains("could not be read")), "the premise, its machine is away: {before:?}");
        assert!(worker.said_unreadable_subs.is_empty(), "the premise");
        for table in [Unread::CONNECTIONS, Unread::PROFILES, Unread::POLICIES] {
            let (first, line, second, still) = w
                .spoiled(table, "github", async {
                    let first = looks(&mut worker).await;
                    let line = worker.said_unreadable_subs.clone();
                    let second = looks(&mut worker).await;
                    (first, line, second, worker.said_unreadable_subs.clone())
                })
                .await;
            assert_eq!(first[0], "what this thread may use of GitHub could not be read from the record: the hub's log says why", "{table}");
            assert_eq!((&first[1], &second), (&before[1], &first), "{table}: the other's as it was, and both still");
            assert!(line.keys().eq([&ids[0]]) && still == line, "{table}: {line:?} {still:?}");
            let (_, err) = line[&ids[0]].split_once("of github could not be read: ").expect("the log's line");
            assert!(!err.is_empty() && !first[0].contains(err), "{table}: {err}");
            assert_eq!(looks(&mut worker).await, before, "{table}: read again");
            assert!(worker.said_unreadable_subs.is_empty(), "{table}: said again, should it come back");
        }
        // One that ends while it does not read leaves nothing behind.
        w.spoiled(Unread::PROFILES, "github", async {
            looks(&mut worker).await;
            assert_eq!(worker.said_unreadable_subs.len(), 1, "the premise");
            subs.end(&ids[0], SubscriptionStatus::Cancelled, now).unwrap();
            assert!(worker.work_out().await && worker.said_unreadable_subs.is_empty(), "ended");
        })
        .await;
        w.end().await;
    }

    /// A trigger that runs on its machine for two routines, whose integration
    /// then does not read: it is stopped there and both wait, their seat kept
    /// as it was, never as one nobody listens to. Read again, it is looked at
    /// by itself and goes on in that same seat, as the very watcher it was.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_running_trigger_keeps_its_seat_while_its_integration_does_not_read_and_goes_on_in_it() {
        use crate::integrations::tests::{Unread, UnreadHub};
        use futures_util::{SinkExt, StreamExt};
        use pill_proto::integrations_exec::{INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_EXEC_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_SANDBOX_FEATURE};
        use pill_proto::wire::{NodeFrame, WIRE_MIN_VERSION, WIRE_VERSION};
        use pill_proto::RoutineWatchStatus;
        use tokio_tungstenite::tungstenite::Message;
        const LONG: Duration = Duration::from_secs(20);
        const UNREAD: &str = "what its place may use of GitHub could not be read from the record: the hub's log says why";
        let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
        let w = UnreadHub::at("trigger-seat-unread", &["github"], clock.clone()).await;
        let hub = &w.hub;
        let mut made: Vec<RoutineId> = Vec::new();
        for name in ["first", "second"] {
            let routine = serde_json::json!({
                "scope": { "kind": "project", "project": w.project },
                "name": name,
                "when": { "kind": "integration_trigger", "integration_id": "github", "profile_id": "work", "trigger_id": "prs.opened" },
                "does": { "kind": "turn", "text": "Look." },
            });
            made.push(w.owner(&format!("routine-{name}"), "routine.create", routine).await.parse().unwrap());
        }

        // Its machine comes, once all that is written, and hands on what it is
        // told to run; why its line ended, should it. It was paired in the
        // record alone, so the hub is told of it here.
        hub.settle().await;
        crate::mirror(&hub.record, &hub.keys).await.unwrap();
        let (mut socket, _) = tokio_tungstenite::connect_async(format!("ws://{}/", hub.node_address())).await.unwrap();
        let hello = serde_json::json!({
            "frame": "hello", "wire": WIRE_VERSION, "min_version": WIRE_MIN_VERSION, "max_version": WIRE_VERSION,
            "node": w.node, "key": "a-studios-key", "engine": "stand-in", "version": crate::config::VERSION, "os": "Ubuntu 24.04",
            "features": [CAP_ROUTINE_SCRIPTS, INTEGRATION_TRIGGERS_FEATURE, INTEGRATION_TRIGGER_SHARED_FEATURE, INTEGRATION_EXEC_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE],
        });
        socket.send(Message::Text(hello.to_string())).await.unwrap();
        loop {
            match tokio::time::timeout(LONG, socket.next()).await.expect("answered") {
                Some(Ok(Message::Text(text))) if text.contains("\"welcome\"") => break,
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                other => panic!("its machine was not welcomed: {other:?}"),
            }
        }
        let (mut says, mut hears) = socket.split();
        let (told, mut syncs) = mpsc::unbounded_channel();
        let hearing = tokio::spawn(async move {
            let over = loop {
                match hears.next().await {
                    Some(Ok(Message::Text(text))) => {
                        if let Ok(HubFrame::RoutineWatchSync(sync)) = serde_json::from_str(&text) {
                            let _ = told.send(Ok(sync.watches));
                        }
                    }
                    Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                    other => break format!("{other:?}"),
                }
            };
            let _ = told.send(Err(over));
        });
        // The next it is told that runs something, or nothing.
        let mut next = async |runs: bool| {
            tokio::time::timeout(LONG, async {
                loop {
                    let watches = syncs.recv().await.expect("its line is up").unwrap_or_else(|why| panic!("its line ended: {why}"));
                    if watches.is_empty() != runs {
                        return watches;
                    }
                }
            })
            .await
            .unwrap_or_else(|_| panic!("never told to run {}", if runs { "it" } else { "nothing" }))
        };
        // Both routines' rows, once each stands as `wanted`.
        let stand = async |what: &str, wanted: fn(&RoutineWatchStatus) -> bool| {
            let until = std::time::Instant::now() + LONG;
            loop {
                let ids = made.clone();
                let rows = hub.record.read(move |store| ids.iter().map(|id| store.find::<pill_proto::Routine>(id.as_str())).collect::<Result<Vec<_>, _>>()).await.unwrap();
                let stands: Vec<(RoutineState, RoutineWatchStatus)> = rows.into_iter().flatten().map(|row| (row.state, row.watch.map(|watch| watch.status).unwrap_or_default())).collect();
                if stands.len() == 2 && stands.iter().all(|(state, status)| *state == RoutineState::On && wanted(status)) {
                    return;
                }
                assert!(std::time::Instant::now() < until, "{what}: {stands:?}");
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        };
        let look = async |msg: Msg| {
            assert!(hub.routines.tx.send(msg).is_ok());
            hub.routines.settle().await;
        };
        let seats = || hub.way.subscriptions.seats().unwrap();
        let running = |spec: &RoutineWatchSpec, instance: u64| {
            let report = RoutineWatchReport::Running { node: w.node.clone(), started_at: 1_900_000_000_000 };
            let frame = RoutineWatchStateFrame { routine: spec.routine.clone(), fingerprint: spec.fingerprint.clone(), instance, report, parked: false, capacity_limit: false, at: 1_900_000_000_000, pid: None };
            Message::Text(serde_json::to_string(&NodeFrame::RoutineWatchState(frame)).unwrap())
        };

        let ran = next(true).await;
        assert!(ran.len() == 1 && made.contains(&ran[0].routine), "the premise: one watcher for both: {ran:?}");
        says.send(running(&ran[0], 1)).await.unwrap();
        stand("it runs", |status| matches!(status, RoutineWatchStatus::Running { .. })).await;
        let seat = seats();
        assert!(seat.len() == 1 && seat.values().all(|seat| seat.id == ran[0].routine && !seat.stopped && seat.routines.len() == 2), "the premise: {seat:?}");

        for (turn, table) in [Unread::CONNECTIONS, Unread::PROFILES, Unread::POLICIES].into_iter().enumerate() {
            w.spoiled(table, "github", async {
                look(Msg::SubscriptionsChanged).await;
                assert!(next(false).await.is_empty());
                stand("both wait", |status| matches!(status, RoutineWatchStatus::Waiting { reason, .. } if reason == UNREAD)).await;
                assert_eq!(seats(), seat, "{table}: kept as it was");
                // However often it is looked at meanwhile.
                look(Msg::SubscriptionsChanged).await;
                assert_eq!(seats(), seat, "{table}: kept still");
            })
            .await;
            // It is looked at again by its own time alone.
            clock.advance(TELL_AGAIN_MS);
            look(Msg::Tick).await;
            assert_eq!(next(true).await, ran, "{table}: the very watcher it was");
            assert_eq!(seats(), seat, "{table}: in the same seat");
            says.send(running(&ran[0], turn as u64 + 2)).await.unwrap();
            stand("it runs again", |status| matches!(status, RoutineWatchStatus::Running { .. })).await;
            assert_eq!(seats(), seat, "{table}: as it runs again");
        }
        hearing.abort();
        w.end().await;
    }

    /// One that only waits keeps its place in what it listens to: a seat kept
    /// beside another's is named by its trigger's own key, as the rest are.
    #[test]
    fn what_a_routine_listens_in_is_named_by_its_triggers_own_key() {
        let mut t = Table::default();
        t.listen(&[Rtn(R1, ""), Rtn(R2, "")]);
        let key = t.fans.seats.keys().next().unwrap().clone();
        assert_eq!((t.fans.listened(&id(R1)), t.fans.listened(&id(R3))), (vec![trigger_key(&key)], Vec::new()));
        let seat = t.fans.seats.remove(&key).unwrap();
        t.fans.seats.insert(side_key(&key, &seat.id), seat);
        assert_eq!(t.fans.listened(&id(R2)), [trigger_key(&key)]);
    }
}
