//! System jobs asked of the harness the member chose.
//!
//! Memory's answer (`recall`), a thread's name (`titles`) and a dictation's
//! cleanup are model work the hub does for itself. Pill is not a harness:
//! each runs through the harness the member picked the model through, on a
//! connected node, exactly as a thread's turn of that model would run. The
//! same model naming ([`crate::harness_route::model_named_for`], with
//! Antigravity's effort slug), the same sign-in ([`crate::grants::Grants::for_turn`]:
//! a grant of the harness's own account, or the gateway with a token held to
//! the job's reach), the same `api_models`, and the member's effort verbatim.
//!
//! The node runs the job as one turn in an empty, ephemeral chat of its own
//! with no tool server at all, refuses anything the harness asks before
//! doing, and answers with [`HarnessAnswer`]. A model that can run in a
//! thread can run as a system job; one that cannot fails with why, never
//! with nothing said.
//!
//! Memory's answer is waited for as long as it takes: until the node
//! answers, or its connection ends. Naming is given [`NAMING_WITHIN`] a
//! try, enough for a harness's cold start; a cleanup, which someone is
//! waiting on, [`CLEANUP_WITHIN`], its raw words kept past that. A cleanup
//! waits its turn on the node in a lane of its own
//! ([`AskLane::Interactive`]), never behind a burst of Naming or Memory.
//!
//! A try that fails (the harness's own error, the node gone, its time up),
//! stalls (its node has said nothing at all for [`NODE_SILENT`], scaled to
//! how often the node beats) or hangs (its node's heartbeat says nothing has
//! come from the job's run for [`JOB_QUIET`]) is stopped on its node. Where
//! the node was the trouble (gone, stalled, hung), the same harness is tried
//! next on another connected node that has it; then, or after the harness's
//! own failure, the job goes to the next candidate harness
//! ([`Choice::candidates`]). Each harness is tried once on each node, in
//! order; every failure is said. A try is never cut off while its node is
//! heard from and its run is making progress: Memory has no total deadline
//! (the owner's rule), only no progress at all is given up on.
//!
//! A node's trouble is told apart from its harness's however it shows: its
//! connection ending, its own answer that it is stopping or its engine went
//! away ([`HarnessAnswer::node_trouble`]), silence past its limit, or a hung
//! run. A connected node already silent past its limit when a try is sent
//! is passed over at once, with no wait, until it is heard from again.
//!
//! What that buys each job: a node already silent costs no job anything; a
//! node that goes away or stops mid-try is retried elsewhere at once, inside
//! the time a cleanup's caller gives it (`dictation::CLEANUP_WITHIN`) and
//! the 130 s each model of Naming is given ([`window`]); a node that falls silent mid-try is given
//! its full silence limit first, so retrying after that is mostly Memory's,
//! which has no total deadline. A Naming try whose time runs out
//! on a node silent for its full limit counts as stalled, not as its
//! harness's.
//!
//! Memory and Naming fall back on their role's fallbacks
//! ([`choices_for`], [`HarnessAsker::ask_in_turn`]): the role's own model
//! first (last where it is not up), then each fallback that can run, in
//! order, each at the effort the member set for it. Any failure of a model
//! (its harness's error, its time up, its node's trouble, a refusal) moves
//! on to the next. Memory gives each as long as it takes; Naming gives each
//! its own window of 130 s, [`IN_TURN_WINDOWS`] of them at the most
//! ([`NAMING_IN_TURN_MOST`], what the runner waits for a name).

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use pill_proto::api::{harness_auth, harness_id, EffectiveAuth};
use pill_proto::wire::{is_lost_warm_resume, AskHarness, AskLane, CancelAsk, CloseAskSession, HarnessAnswer, Heartbeat, HubFrame, JobProgress, TurnAuth, WarmHarness, ASK_PAUSED, CONSULT_WARM_SESSION_FEATURE, HARNESS_WARM_FEATURE, READ_ONLY_CONSULT_FEATURE, WARM_SESSION_GONE};
use pill_proto::{Account, NodeId, ProjectId, Reaching, RoleId, SystemJob, ThreadId, Workspace, WORKSPACE_KEY};
use tokio::sync::oneshot;

use crate::clock::Clock;
use crate::decisions::JobSetting;
use crate::grants::{Grants, TurnOf};
use crate::harness_route::{api_models_for, model_named_checked, model_named_for};
use crate::keys::Keys;
use crate::nodes::{NodeNow, Nodes};
use crate::reach::SeatReach;
use crate::record::Record;
use crate::tokens::Tokens;

/// The feature a node says when it runs system jobs ([`HubFrame::AskHarness`]).
pub const HARNESS_ASK: &str = "harness_ask_bare";

/// How long a thread's name may take, a harness's cold start included.
pub const NAMING_WITHIN: Duration = Duration::from_secs(120);
/// How long a dictation's cleanup may take, a harness's cold start included:
/// someone is waiting on it, so past this their words are kept as spoken
/// rather than held for minutes.
pub const CLEANUP_WITHIN: Duration = Duration::from_secs(25);
/// How long a gateway seat opened for a warm ([`HarnessAsker::warm`]) is
/// kept for the cleanup it was opened for: as long as the node keeps the
/// standby that carries its token. Let go then, if no cleanup took it.
pub const WARM_SEAT_FOR: Duration = Duration::from_secs(75);
/// The most seats kept for warms at once: a new one lets the oldest go.
pub const WARM_SEATS_MOST: usize = 4;
/// How many models of a system job with a time of its own (Naming) are
/// given their full window ([`window`]) in turn: the role's own model and
/// its first two fallbacks. One that fails at once costs nothing; past
/// this many windows, no later fallback is started.
pub const IN_TURN_WINDOWS: u32 = 3;
/// The most a Naming asked in turn may take, every model's window used up:
/// what the runner waits for a thread's name, at the most.
pub const NAMING_IN_TURN_MOST: Duration = Duration::from_secs((NAMING_WITHIN.as_secs() + NAMING_WITHIN.as_secs() / 12) * IN_TURN_WINDOWS as u64);

/// One model's window in a system job asked in turn: its try's time
/// (`within`), and a twelfth over (10 s of Naming's 120 s) for a try on
/// another node or harness after a node's trouble, and so that the
/// harness's own error is the one said.
pub fn window(within: Duration) -> Duration {
    within + within / 12
}
/// How long the node running a job may say nothing at all (no frame, ping
/// or pong; a node beats every 15 s by default when it has nothing else to
/// send) before the job counts as stalled: its line is dead though not yet
/// closed. Counted from the last message read from it, or from when the job
/// was sent where that is later. A node still heard from is never stalled,
/// however long its harness takes. This is for a node that has not said how
/// often it beats; one that has is given [`SILENT_BEATS`] of its beats
/// ([`node_silent`]).
pub const NODE_SILENT: Duration = Duration::from_secs(120);
/// How many of its own heartbeats a node may miss before a job on it counts
/// as stalled: 8 of the default 15 s is [`NODE_SILENT`].
pub const SILENT_BEATS: u32 = 8;
/// The least a node that beats often is given before it counts as silent:
/// a slow line or a long frame never stalls it.
pub const NODE_SILENT_LEAST: Duration = Duration::from_secs(60);
/// How long a job's run on a live node may go with nothing at all coming
/// from its harness (no event of its run since it began, or since the last
/// one), as its node's heartbeat says, before the try counts as hung: a
/// provider stream that stopped, a start stuck for good. A run that says
/// anything, its thinking included, is never hung; this is far past any
/// harness's cold start, and well inside the asking node's own ceiling.
pub const JOB_QUIET: Duration = Duration::from_secs(600);
/// The least time a heartbeat is taken as the node's word now; else three of
/// its beats. A job is judged hung only from a heartbeat this fresh.
pub const BEAT_FRESH_LEAST: Duration = Duration::from_secs(45);
/// How often a job waiting is looked at for a silent node or a hung run.
const STALL_EVERY: Duration = Duration::from_secs(5);
/// The most a node's own word on how often it beats is taken as: a node set
/// to beat seldom is never let fall silent for ever.
pub const NODE_EVERY_MOST: Duration = Duration::from_secs(5 * 60);

/// How often a node says it beats, as the hub takes it: none for nonsense
/// (zero), never more than [`NODE_EVERY_MOST`].
fn beats_every(every_ms: Option<u64>) -> Option<Duration> {
    every_ms.filter(|ms| *ms > 0).map(|ms| Duration::from_millis(ms).min(NODE_EVERY_MOST))
}

/// How long a node that beats every `every` may say nothing at all before a
/// job on it counts as stalled: [`SILENT_BEATS`] of its beats (taken as at
/// most [`NODE_EVERY_MOST`]), never less than [`NODE_SILENT_LEAST`];
/// [`NODE_SILENT`] where it has not said.
pub fn node_silent(every: Option<Duration>) -> Duration {
    match every.filter(|every| !every.is_zero()) {
        Some(every) => every.min(NODE_EVERY_MOST).saturating_mul(SILENT_BEATS).max(NODE_SILENT_LEAST),
        None => NODE_SILENT,
    }
}

/// Whether job `id` hung on its node, from the node's last heartbeat
/// `beat`, read at `read` (the hub's clock), judged at `now`: the beat must
/// be fresh (three of the node's beats, at least [`BEAT_FRESH_LEAST`]), and
/// say the job's run has had nothing from its harness for `limit` or more.
/// How long it was quiet, where it hung. A job the beat does not list (not
/// begun, done, or a node too old to say) never hung. The quiet is the
/// node's own word, never stretched by the hub's clock: an old heartbeat
/// can only say less than is so.
pub fn job_hung(beat: &Heartbeat, read: pill_proto::Millis, now: pill_proto::Millis, id: &str, limit: Duration) -> Option<Duration> {
    let every = beats_every(beat.every_ms);
    let fresh = every.map(|every| every.saturating_mul(3)).unwrap_or_default().max(BEAT_FRESH_LEAST);
    let age = Duration::from_millis(u64::try_from(now.saturating_sub(read)).unwrap_or(0));
    if age > fresh {
        return None;
    }
    let job = beat.jobs.iter().find(|job| job.id == id)?;
    let quiet = Duration::from_millis(job.quiet_ms);
    (quiet >= limit).then_some(quiet)
}

// ---------------------------------------------------------------------------
// What waits for nodes' answers
// ---------------------------------------------------------------------------

struct Pending {
    node: NodeId,
    conn: u64,
    reply: oneshot::Sender<Result<String, NotAnswered>>,
    /// Whoever asked's view of the try: told the warm session its answer
    /// names, and what a paused turn said so far.
    track: Option<AskTrack>,
}

/// Why a node's answer to a job has no text: what it said, and whether the
/// node (stopping, its engine gone), not the harness, is why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotAnswered {
    pub why: String,
    pub node_trouble: bool,
}

/// Why a system job's answer that was Google's Terms of Service ban notice
/// is no answer.
pub const TOS_NOTICE_ANSWER: &str = "answered with Google's Terms of Service ban notice for its account, not an answer";

/// Google's Terms of Service ban, where a harness's answer to a system job
/// says it: its whole answer is the notice
/// ([`crate::grant_broker::is_tos_notice`], read by whole lines, as the
/// harness's banner gate reads a turn's reply), or its harness's error
/// holds the notice's words ([`crate::grant_broker::tos_banned`], as a
/// thread's failed turn is read). Never the node's own trouble, nor an
/// answer that only quotes or explains the notice.
pub fn ban_said(said: &Result<String, NotAnswered>) -> Option<&str> {
    match said {
        Ok(text) if crate::grant_broker::is_tos_notice(text) => Some(text),
        Err(NotAnswered { why, node_trouble: false }) if crate::grant_broker::tos_banned(&why.to_ascii_lowercase()) => Some(why),
        _ => None,
    }
}

/// A harness's answer to a system job, screened: one that is Google's Terms
/// of Service ban notice whole (a banned account on a node whose banner
/// gate let it through, older or not) is the harness's failure
/// ([`TOS_NOTICE_ANSWER`]), so it is never kept as a title, a summary or a
/// cleanup, and the job goes on to its next harness. Anything else as it is.
pub fn screened(said: Result<String, NotAnswered>) -> Result<String, NotAnswered> {
    match said {
        Ok(text) if crate::grant_broker::is_tos_notice(&text) => Err(NotAnswered { why: TOS_NOTICE_ANSWER.to_owned(), node_trouble: false }),
        said => said,
    }
}

/// The system jobs sent to nodes, waiting for their answers, by id. An
/// answer is taken only from the node it was sent to; a job whose node's
/// connection ends is told so at once.
#[derive(Default)]
pub struct Asks {
    waiting: Mutex<HashMap<String, Pending>>,
}

impl Asks {
    fn locked(&self) -> std::sync::MutexGuard<'_, HashMap<String, Pending>> {
        self.waiting.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Waits for the answer to job `id`, sent to `node` on its connection
    /// `conn`.
    pub fn wait(&self, id: &str, node: &NodeId, conn: u64) -> oneshot::Receiver<Result<String, NotAnswered>> {
        self.wait_tracked(id, node, conn, None)
    }

    /// [`Asks::wait`], its answer's warm session and paused words told to
    /// `track` ([`AskTrack::session`], [`AskTrack::take_paused`]).
    pub fn wait_tracked(&self, id: &str, node: &NodeId, conn: u64, track: Option<AskTrack>) -> oneshot::Receiver<Result<String, NotAnswered>> {
        let (reply, answer) = oneshot::channel();
        self.locked().insert(id.to_owned(), Pending { node: node.clone(), conn, reply, track });
        answer
    }

    /// Nobody waits for job `id` any longer.
    pub fn forget(&self, id: &str) {
        self.locked().remove(id);
    }

    /// A node's answer: to whoever waits for it, where it is that node's.
    pub fn answered(&self, node: &NodeId, answer: HarnessAnswer) {
        let mut waiting = self.locked();
        if !waiting.get(&answer.id).is_some_and(|pending| &pending.node == node) {
            return;
        }
        let Some(pending) = waiting.remove(&answer.id) else { return };
        drop(waiting);
        if let Some(track) = &pending.track {
            track.answered(node, answer.session_id.clone(), (answer.error.as_deref() == Some(ASK_PAUSED)).then(|| answer.partial_text.clone().unwrap_or_default()));
        }
        let node_trouble = answer.node_trouble;
        let result = match (answer.text, answer.error) {
            (_, Some(error)) if !error.trim().is_empty() => Err(NotAnswered { why: error, node_trouble }),
            (Some(text), _) if !text.trim().is_empty() => Ok(text),
            _ => Err(NotAnswered { why: "the harness gave no answer and said no reason".to_owned(), node_trouble }),
        };
        let _ = pending.reply.send(result);
    }

    /// A node's connection `conn` ended: every job sent on it is told so
    /// at once. Its wait ends with nobody to answer it (never as if the
    /// harness had said an error): the node was the trouble, so the same
    /// harness may be tried on another.
    pub fn connection_ended(&self, node: &NodeId, conn: u64) {
        let gone: Vec<Pending> = {
            let mut waiting = self.locked();
            let ids: Vec<String> = waiting.iter().filter(|(_, p)| &p.node == node && p.conn == conn).map(|(id, _)| id.clone()).collect();
            ids.into_iter().filter_map(|id| waiting.remove(&id)).collect()
        };
        // Dropped unanswered: each waiter hears its answer will never come.
        drop(gone);
    }

    /// How many jobs wait for an answer.
    pub fn len(&self) -> usize {
        self.locked().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

// ---------------------------------------------------------------------------
// Which harness, model and effort a job runs on
// ---------------------------------------------------------------------------

/// The kind of system job, as its errors and answers name it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobKind {
    Memory,
    Naming,
    Cleanup,
    /// A question an agent put to another model (`consult_model`): waited
    /// for as long as its call says ([`AskExtra::timeout`]).
    Consult,
}

impl JobKind {
    fn name(self) -> &'static str {
        match self {
            JobKind::Memory => "Memory",
            JobKind::Naming => "Naming",
            JobKind::Cleanup => "Dictation cleanup",
            JobKind::Consult => "Consult",
        }
    }

    /// How long a try may take: Memory as long as it takes, until the node
    /// answers, goes away, falls silent or its run hangs (never cut off
    /// while its run makes progress).
    fn within(self) -> Option<Duration> {
        match self {
            JobKind::Memory => None,
            JobKind::Naming => Some(NAMING_WITHIN),
            JobKind::Cleanup => Some(CLEANUP_WITHIN),
            // Its own call says how long ([`AskExtra::timeout`]).
            JobKind::Consult => None,
        }
    }

    /// The node's lane a try waits its turn in: a cleanup, which someone
    /// is waiting on, its own; a consult its own on a node that has one
    /// (`warm_lanes`: it says [`CONSULT_WARM_SESSION_FEATURE`]); every
    /// other job the node's shared one (none said, as before lanes).
    fn lane(self, warm_lanes: bool) -> Option<AskLane> {
        match self {
            JobKind::Cleanup => Some(AskLane::Interactive),
            JobKind::Consult if warm_lanes => Some(AskLane::Consult),
            JobKind::Memory | JobKind::Naming | JobKind::Consult => None,
        }
    }
}

/// The harness, model (the record's name) and effort a system job runs on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    /// The first harness to try ([`Choice::candidates`]'s first).
    pub harness: String,
    pub model: String,
    /// The member's, verbatim; the job's default only where none is set.
    pub effort: Option<String>,
    /// Whether the member set the effort (else it is the job's default):
    /// an effort the member set is run as set or refused with why, never
    /// moved to another.
    pub effort_set: bool,
    /// The harnesses to try, in order: the member's alone where they named
    /// one; else each added harness that runs the model, the likeliest
    /// first, the job going to the first that can run it now.
    pub candidates: Vec<String>,
}

impl Choice {
    /// A job on the harness the member named, alone.
    pub fn named(harness: &str, model: &str, effort: Option<&str>) -> Choice {
        let effort = effort.map(str::trim).filter(|e| !e.is_empty()).map(str::to_owned);
        Choice { harness: harness.to_owned(), model: model.to_owned(), effort_set: effort.is_some(), effort, candidates: vec![harness.to_owned()] }
    }
}

/// The harnesses on this hub (added, not only offered), earliest first.
fn added_harnesses(setting: &JobSetting) -> Vec<&pill_proto::rows::Harness> {
    let mut added: Vec<&pill_proto::rows::Harness> = setting.harnesses.iter().filter(|h| h.state != pill_proto::rows::HarnessStatus::Available).collect();
    added.sort_by_key(|h| h.created_rev);
    added
}

/// The harnesses that may run `model`, in the order to try them: the one
/// named alone (`named`, the member's), where it may run a model the
/// record knows (never another maker's model in a maker's harness, nor
/// one whose names leave it out: a pairing saved before the record held
/// it to that is refused here too); else `first` (the hub's own pick of
/// a harness for the job), then the workspace default model's harness where
/// it names this model, then every added harness that runs it
/// ([`pill_proto::api::model_runs_in`]; a model the record does not have,
/// by the family its name says, and a name of no maker's family, none),
/// but for one that runs on an API provider that does not serve it (as the
/// record holds it, `could_run`): its maker's own harness first, then one
/// on an API provider that serves it, then the rest, then any on an API
/// provider switched off, each earliest added first. Only harnesses on this
/// hub, each once. One whose source gives it the model runs it too, whatever
/// maker's ([`pill_proto::api::source_grants`]), as the record has it.
pub fn harnesses_for(model: &str, named: Option<&str>, first: Option<&str>, setting: &JobSetting) -> Result<Vec<String>, String> {
    let added = added_harnesses(setting);
    let on_hub = |name: &str| added.iter().find(|h| harness_id(&h.name) == harness_id(name)).map(|h| h.name.clone());
    let routing = setting.workspace.as_ref().map(|w| w.routing.clone()).unwrap_or_default();
    let pill_router = setting.workspace.as_ref().and_then(|w| w.pill_router.as_ref());
    let row = setting.models.iter().find(|m| m.name == model);
    if let Some(named) = named.map(str::trim).filter(|h| !h.is_empty()) {
        if let Some(why) = pill_proto::api::bare_refusal(named) {
            return Err(why);
        }
        let on = on_hub(named).ok_or_else(|| format!("the harness {named} is not added on this hub: add it in Settings → Harnesses, or choose another"))?;
        if let Some(row) = row {
            // Its own sign-in known not to serve it is said as that first:
            // a sign-in's refusal also leaves the model off there for it.
            if pill_proto::api::off_own_sign_in(named, row, &routing, &setting.accounts, pill_router) {
                return Err(format!("the harness {named}'s sign-in does not serve the model {model}: choose another harness for it in Settings"));
            }
            if !pill_proto::api::model_runs_in_on(row, named, &routing, &setting.accounts, pill_router) {
                return Err(format!("the harness {named} does not run the model {model} (another maker's model, one its names leave out, or one turned off for it): choose another harness for it in Settings"));
            }
        } else if !pill_proto::api::harness_allows_model_on_source(named, model, &routing, &setting.accounts, pill_router) {
            return Err(format!("the harness {named} has the model {model} turned off: turn it on for it in Settings → Harnesses, or choose another"));
        }
        return Ok(vec![on]);
    }
    // Where the record has the model: the harnesses that have names for
    // it, else any but another maker's, and one its source gives it
    // ([`pill_proto::api::model_runs_in_on`]). Where it has none: by the
    // family its name says, never a guess for a name of no maker's family;
    // one its source gives it, too.
    let family = match row {
        Some(row) => pill_proto::api::family_of(row, &setting.accounts),
        None => pill_proto::catalog::model_family(model),
    };
    let runs = |harness: &str| match row {
        Some(row) => pill_proto::api::model_runs_in_on(row, harness, &routing, &setting.accounts, pill_router),
        None => {
            ((family.is_some() && pill_proto::api::runs_family(&harness_id(harness), family)) || pill_proto::api::source_grants(harness, model, &routing, &setting.accounts, pill_router))
                && pill_proto::api::harness_allows_model_on_source(harness, model, &routing, &setting.accounts, pill_router)
        }
    };
    // A harness on an API provider runs only what that provider serves
    // (the record's `on_other_provider`): Some(whether it serves the
    // model); None for one on a sign-in, or not set up, kept as it is. One
    // on pill-router runs only what pill-router serves it
    // ([`pill_proto::api::pill_router_refuses`]): Some(false) where it does
    // not, else None, kept in its place. While pill-router is not connected
    // or switched off ([`pill_proto::api::pill_router_refusal`]) it is kept
    // too, so its turn is refused in pill-router's own words, never as one
    // no harness runs. So is one on an API provider that serves the model
    // but is switched off: tried after every other, and refused naming it.
    let off = |account: &Account| account.state == pill_proto::rows::AccountState::Off;
    let serves = |account: &Account| row.is_some_and(|row| row.accounts.contains(&account.name)) || account.models.contains_key(model);
    // A harness that turned the model off for itself on what it runs on
    // (`harness.set_model`) is as one its provider does not serve.
    let linked = |account: &str| row.is_some_and(|row| row.accounts.iter().any(|a| a == account));
    let allowed = |harness: &str| pill_proto::api::harness_allows_model_linked(harness, model, &linked, &routing, &setting.accounts, pill_router);
    // A multi-source harness on the source that serves the model.
    // An AI lab's harness off its own account runs only what the harness
    // itself lists, as the record and the gateway's views have it.
    let listed = |harness: &str, auth: &EffectiveAuth| {
        if !pill_proto::api::native_bound_applies(harness, auth) {
            return true;
        }
        let id = auth.api().and_then(|p| setting.accounts.iter().find(|a| a.name == p)).and_then(|a| a.models.get(model).cloned());
        pill_proto::api::harness_native_allows(harness, model, id.as_deref(), &setting.models, &setting.accounts)
            || pill_router.and_then(|pr| pill_proto::api::pill_router_model(pr, model)).is_some_and(|m| {
                matches!(auth, EffectiveAuth::PillRouter)
                    && pill_proto::api::harness_native_models(harness, &setting.models, &setting.accounts).is_some_and(|native| pill_proto::api::pill_router_native_allows(harness, &native, m, &setting.models))
            })
    };
    let turn_auth = |harness: &str| pill_proto::api::resolve_turn_auth_of(harness, row, Some(model), None, &routing, &setting.accounts, pill_router);
    let on_serving = |harness: &str| match turn_auth(harness) {
        ref auth if !listed(harness, auth) => Some(false),
        EffectiveAuth::PillRouter => (pill_proto::api::pill_router_refusal(pill_router).is_none() && pill_proto::api::pill_router_refuses_for(harness, model, pill_router, &routing)).then_some(false),
        _ if !allowed(harness) => Some(false),
        auth => auth.api().and_then(|provider| {
            let serving = setting.accounts.iter().find(|a| a.name == provider && serves(a));
            (!serving.is_some_and(off)).then_some(serving.is_some())
        }),
    };
    let on_off_provider = |harness: &str| turn_auth(harness).api().is_some_and(|provider| setting.accounts.iter().any(|a| a.name == provider && off(a)));
    // The model's maker's own harness (Claude Code for Claude, Codex for
    // GPT, Antigravity for Gemini) ahead of one on an API provider that
    // serves it, ahead of the rest (OpenCode, Pi on a sign-in or none),
    // ahead of any on an API provider switched off, which would only be
    // refused; each earliest added first.
    let native = |harness: &str| family.is_some() && pill_proto::catalog::vendor_of_harness(&harness_id(harness)) == family;
    let tier = |harness: &str| match (native(harness), on_serving(harness)) {
        _ if on_off_provider(harness) => 3,
        (true, _) => 0,
        (false, Some(true)) => 1,
        (false, _) => 2,
    };
    // A harness on a sign-in of its own known not to serve the model (a
    // Codex ChatGPT account its provider refused it to,
    // [`pill_proto::api::off_own_sign_in`]) is never tried, though it is
    // the hub's pick or the workspace default's: the model runs elsewhere,
    // on pill-router or another account, as the record has it.
    let off_own = |harness: &str| row.is_some_and(|row| pill_proto::api::off_own_sign_in(harness, row, &routing, &setting.accounts, pill_router));
    let fits = |harness: &str| runs(harness) && on_serving(harness) != Some(false);
    // Those that would run it but for that sign-in: said by name when
    // nothing else does, never as though no harness runs it.
    let skipped: Vec<String> = added.iter().filter(|h| fits(&h.name) && off_own(&h.name)).map(|h| h.name.clone()).collect();
    let mut running: Vec<&&pill_proto::rows::Harness> = added.iter().filter(|h| fits(&h.name) && !off_own(&h.name)).collect();
    running.sort_by_key(|h| tier(&h.name));
    let mut candidates: Vec<String> = Vec::new();
    let mut push = |name: Option<String>| {
        if let Some(name) = name.filter(|name| !off_own(name)) {
            if !candidates.iter().any(|c| harness_id(c) == harness_id(&name)) {
                candidates.push(name);
            }
        }
    };
    // The hub's own pick, then the default model's harness, ahead of the
    // rest, but only where it runs the model as any other would (`fits`):
    // one that does not (another maker's, a provider that does not serve
    // it, or one that turned it off for itself) is never tried first.
    push(first.and_then(on_hub).filter(|h| fits(h)));
    if let Some(default) = setting.workspace.as_ref().and_then(|w| w.default_model.as_ref()) {
        if default.model == model {
            push(default.harness.as_deref().and_then(on_hub).filter(|h| fits(h)));
        }
    }
    for harness in running {
        push(Some(harness.name.clone()));
    }
    if candidates.is_empty() {
        return Err(match skipped.as_slice() {
            [] => format!("no harness added on this hub runs the model {model}: choose the harness for it in Settings"),
            [one] => format!("the harness {one}'s sign-in does not serve the model {model}: choose another harness for it in Settings"),
            many => format!("the harnesses ({}) have sign-ins that do not serve the model {model}: choose another harness for it in Settings", many.join(", ")),
        });
    }
    // Only a harness that runs a job bare is ever tried; the rest are said.
    let (bare, refused): (Vec<String>, Vec<String>) = candidates.into_iter().partition(|h| pill_proto::api::runs_bare(h));
    if bare.is_empty() {
        return Err(format!(
            "the harnesses that run the model {model} ({}) cannot run system jobs: they keep tools they cannot turn off. Choose Claude, ChatGPT, OpenCode, Pi or Antigravity for this job in Settings",
            refused.join(", ")
        ));
    }
    Ok(bare)
}

/// The first harness [`harnesses_for`] gives.
pub fn harness_for(model: &str, named: Option<&str>, setting: &JobSetting) -> Result<String, String> {
    harnesses_for(model, named, None, setting).map(|mut all| all.remove(0))
}

/// What a system job (Memory, `recall`; Naming, `titles`) runs on: its
/// role's model, harness and effort, as Settings shows them
/// (`settings::system_job_model_on`); a model left to Auto, the hub's pick. The
/// effort the member set is kept as set, never moved to one the catalog
/// lists; with none set, the job's own (`medium` for Memory, `low` for
/// Naming). A harness the member named is the job's alone; with none named,
/// every added harness that runs the model is a candidate.
pub fn choice_for(job: SystemJob, setting: &JobSetting) -> Result<Choice, String> {
    let kind = if matches!(job, SystemJob::Recall) { JobKind::Memory } else { JobKind::Naming };
    let role = setting.roles.iter().find(|r| r.built_in == Some(job));
    // Auto passes over a small model its harness turned off for itself.
    let routing = setting.workspace.as_ref().map(|w| w.routing.clone()).unwrap_or_default();
    let pill_router = setting.workspace.as_ref().and_then(|w| w.pill_router.as_ref());
    let allowed = |harness: &str, model: &str| pill_proto::api::harness_allows_model_on_source(harness, model, &routing, &setting.accounts, pill_router);
    // Auto falls back on the default of what runs now, as Settings does
    // (`settings.defaults`), never one no added harness runs.
    let Some(chosen) = pill_proto::settings::system_job_model_on(job, role, || setting.workspace_default(), &setting.harnesses, &setting.models, &allowed) else {
        // The member's default, where there is one, is one that does not run:
        // in the harness it names, else in any.
        let default = match setting.workspace.as_ref().and_then(|w| w.default_model.as_ref()) {
            Some(default) => {
                let harness = default.harness.as_deref().map(str::trim).filter(|h| !h.is_empty()).unwrap_or("any harness added");
                format!("the workspace's default model, {}, does not run in {harness}", default.model)
            }
            None => "the workspace has no default model".to_owned(),
        };
        return Err(format!("{} has no model: none is chosen for it in Settings and {default}", kind.name()));
    };
    // The member named a harness only with a model they chose themselves;
    // Auto's harness is the hub's pick, tried first.
    let auto = pill_proto::settings::is_auto_model(role.and_then(|r| r.model.as_deref()));
    let named = role.filter(|_| !auto).and_then(|r| r.harness.as_deref()).map(str::trim).filter(|h| !h.is_empty());
    let first = if auto { chosen.harness.as_deref() } else { None };
    let candidates = harnesses_for(&chosen.model, named, first, setting).map_err(|why| format!("{} cannot run on {}: {why}", kind.name(), chosen.model))?;
    let effort_set = role.and_then(|r| r.effort.as_deref()).is_some_and(|e| !e.trim().is_empty());
    let effort = chosen.effort.map(|e| e.trim().to_owned()).filter(|e| !e.is_empty());
    Ok(Choice { harness: candidates[0].clone(), model: chosen.model, effort, effort_set, candidates })
}

/// What a system job runs on, in turn: its role's own ([`choice_for`]),
/// then the role's fallbacks (`settings::system_job_fallbacks`), each in
/// the harness it names (else every added harness that runs it) at the
/// effort the member set for it, else the job's. A fallback whose model is
/// not up, or that no added harness can run, is passed over; where the
/// role's own model is not up, its fallbacks come first and it is tried
/// last. With no fallbacks, the role's own alone, as before; with no own
/// model but a fallback that can run, the fallbacks alone. Why the own
/// model or a fallback was passed over is kept ([`InTurn::passed`]), to be
/// said if none of the rest answers.
pub fn choices_for(job: SystemJob, setting: &JobSetting) -> Result<InTurn, String> {
    let role = setting.roles.iter().find(|r| r.built_in == Some(job));
    let own = choice_for(job, setting);
    let up = |name: &str| setting.models.iter().find(|m| m.name == name).is_none_or(|m| m.state == pill_proto::rows::ModelState::Up);
    let mut fallbacks: Vec<Choice> = Vec::new();
    let mut passed: Vec<String> = Vec::new();
    for fallback in pill_proto::settings::system_job_fallbacks(role, &setting.models) {
        if own.as_ref().is_ok_and(|own| own.model == fallback.model) {
            continue;
        }
        if !up(&fallback.model) {
            passed.push(format!("{} is not up", fallback.model));
            continue;
        }
        match harnesses_for(&fallback.model, fallback.harness.as_deref(), None, setting) {
            Ok(candidates) => {
                let offered = setting.models.iter().find(|m| m.name == fallback.model).map(|m| m.efforts.clone()).unwrap_or_default();
                let effort_set = fallback.effort.is_some();
                let effort = pill_proto::settings::effort_on(job, fallback.effort.as_deref(), &offered);
                fallbacks.push(Choice { harness: candidates[0].clone(), model: fallback.model, effort, effort_set, candidates });
            }
            Err(why) => passed.push(format!("{}: {why}", fallback.model)),
        }
    }
    match own {
        Ok(own) if fallbacks.is_empty() || up(&own.model) => Ok(InTurn { choices: std::iter::once(own).chain(fallbacks).collect(), passed }),
        Ok(own) => Ok(InTurn { choices: fallbacks.into_iter().chain(std::iter::once(own)).collect(), passed }),
        Err(why) if !fallbacks.is_empty() => Ok(InTurn { choices: fallbacks, passed: std::iter::once(why).chain(passed).collect() }),
        Err(why) if passed.is_empty() => Err(why),
        Err(why) => Err(format!("{why}; no fallback can run either: {}", passed.join("; "))),
    }
}

/// The models a system job is asked on in turn ([`choices_for`]), and why
/// any other it would have been asked on was passed over: the role's own
/// model that cannot run, a fallback not up or that no added harness runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InTurn {
    pub choices: Vec<Choice>,
    pub passed: Vec<String>,
}

impl InTurn {
    /// These choices, none passed over.
    pub fn of(choices: Vec<Choice>) -> InTurn {
        InTurn { choices, passed: Vec::new() }
    }
}

/// What the record says of the nodes a job may be sent to.
#[derive(Default)]
pub struct NodeRows {
    pub nodes: Vec<pill_proto::Node>,
    pub places: Vec<pill_proto::Place>,
    /// The one Agent-Managed server the job may run on: the one its own
    /// thread runs on, for a read-only consult of that thread's folder
    /// ([`HarnessAsker::server_pin`]). None: no server takes it.
    pub server: Option<NodeId>,
}

impl NodeRows {
    /// Why `node` takes no work now, where it takes none: paused or off, its
    /// place switched off or taking no threads, or a sandbox (a provider's
    /// run, not a machine of the member's).
    fn withheld(&self, node: &NodeId, now: &NodeNow) -> Option<&'static str> {
        let row = self.nodes.iter().find(|n| &n.id == node);
        match row.map(|row| row.state) {
            Some(pill_proto::NodeState::Paused) => return Some("paused"),
            Some(state) if !state.takes_work() => return Some("off"),
            _ => {}
        }
        if row.is_some_and(|row| row.sandbox.is_some()) || now.sandbox.is_some() {
            return Some("a sandbox");
        }
        if crate::runner::withheld_nodes(&self.places).contains(node) {
            return Some("its place is switched off or takes no threads");
        }
        None
    }

    /// Whether `node` is an Agent-Managed server this job is not for: it is
    /// no machine of the workspace's, so it runs no system job and no
    /// consult but one reading the folder of its own thread
    /// ([`NodeRows::server`]).
    fn not_for_server(&self, node: &NodeId) -> bool {
        self.server.as_ref() != Some(node) && self.nodes.iter().any(|n| &n.id == node && n.agent_managed.is_some())
    }
}

/// Of the connected nodes, the one to run `harness` on: one that takes
/// work (not paused or off, not withheld by its place, not a sandbox), says
/// [`HARNESS_ASK`], has the harness installed, and is not `set_aside` for
/// this job (a node it stalled on, or one this harness was already tried
/// on; each with why). Where the harness signs in on its node's own account
/// (`own_sign_in`), a node where it says it is signed in (`signed_in`) is
/// chosen before one where it is not known, and one where it says it is
/// not, last. Why none can, where none can: a node set aside is said as
/// such, never as one without the harness. An Agent-Managed server the job
/// is not for is passed over as if it were not connected, and never named:
/// whoever asked may be of another project than the server's.
pub fn node_for(
    harness: &str,
    connected: &[(NodeId, NodeNow)],
    rows: &NodeRows,
    own_sign_in: bool,
    signed_in: &dyn Fn(&NodeId, &str) -> Option<bool>,
    name_of: &dyn Fn(&NodeId) -> String,
    set_aside: &[(NodeId, String)],
) -> Result<NodeId, String> {
    let connected: Vec<&(NodeId, NodeNow)> = connected.iter().filter(|(id, _)| !rows.not_for_server(id)).collect();
    if connected.is_empty() {
        return Err(format!("no node is connected to run {harness}: start pill on a machine that has {harness}"));
    }
    let mut withheld: Vec<String> = Vec::new();
    let working: Vec<&(NodeId, NodeNow)> = connected
        .iter()
        .copied()
        .filter(|(id, now)| match rows.withheld(id, now) {
            Some(why) => {
                withheld.push(format!("{} ({why})", name_of(id)));
                false
            }
            None => true,
        })
        .collect();
    if working.is_empty() {
        return Err(format!("no connected node takes work now: {}. Resume one, or switch its place on", withheld.join(", ")));
    }
    let able: Vec<&(NodeId, NodeNow)> = working.into_iter().filter(|(_, now)| now.features.iter().any(|f| f == HARNESS_ASK)).collect();
    if able.is_empty() {
        let names: Vec<String> = connected.iter().map(|(id, _)| name_of(id)).filter(|name| !withheld.iter().any(|w| w.starts_with(name.as_str()))).collect();
        return Err(format!("the connected nodes ({}) run a version of pill that cannot run system jobs through a harness: update pill there", names.join(", ")));
    }
    let id = harness_id(harness);
    let mut having: Vec<&NodeId> = able.iter().filter(|(_, now)| now.carries.harnesses.iter().any(|h| h.installed && harness_id(&h.name) == id)).map(|(node, _)| node).collect();
    if having.is_empty() {
        let names: Vec<String> = able.iter().map(|(id, _)| name_of(id)).collect();
        return Err(format!("{harness} is not installed on any connected node that takes work ({}): install it there in Settings → Harnesses", names.join(", ")));
    }
    if own_sign_in {
        // Signed in first, not known next, said not signed in last; the
        // order they connected in otherwise (a stable sort).
        having.sort_by_key(|node| match signed_in(node, harness) {
            Some(true) => 0,
            None => 1,
            Some(false) => 2,
        });
    }
    let why_aside = |node: &NodeId| set_aside.iter().find(|(aside, _)| aside == node).map(|(_, why)| why.as_str());
    match having.iter().find(|node| why_aside(node).is_none()) {
        Some(node) => Ok((*node).clone()),
        None => Err(match having.as_slice() {
            [only] => format!("the only connected node that has {harness}, {}, was set aside for this job: {}", name_of(only), why_aside(only).unwrap_or_default()),
            all => format!(
                "every connected node that has {harness} was set aside for this job: {}",
                all.iter().map(|node| format!("{} ({})", name_of(node), why_aside(node).unwrap_or_default())).collect::<Vec<_>>().join(", ")
            ),
        }),
    }
}

/// The accounts that reach every one of `required` (and the gateway's views
/// of the workspace's pill-router, where they do), by name, sorted, and the
/// sealed compartment the job's work is kept under, if any: what a thread
/// of that reach is seated with.
pub fn seat_reach_of(required: &[Reaching], accounts: &[Account], pill_router: Option<&pill_proto::PillRouter>) -> SeatReach {
    let mut eligible: Vec<String> = accounts.iter().filter(|a| required.iter().all(|r| r.covers(&a.reach))).map(|a| a.name.clone()).collect();
    // The workspace's pill-router, connected and on, reaches work in no
    // sealed compartment.
    eligible.extend(crate::reach::pill_router_reaches(required, pill_router));
    eligible.sort();
    eligible.dedup();
    let compartment = required.iter().find_map(|r| r.compartment().cloned());
    SeatReach { root: None, compartment, eligible, held: false, prefer: Vec::new() }
}

/// Whether the harness's own account may be sent work of `required`: the
/// account the hub keeps for it must reach all of it; a sign-in of the
/// node's own (none kept) is sent no work of a sealed compartment.
fn account_reaches(harness: &str, auth: &EffectiveAuth, required: &[Reaching], accounts: &[Account]) -> Result<(), String> {
    match auth {
        EffectiveAuth::Account { account: Some(name) } => match accounts.iter().find(|a| &a.name == name) {
            Some(account) if required.iter().all(|r| r.covers(&account.reach)) => Ok(()),
            Some(_) => Err(format!("{harness}'s account {name} does not reach this work (its compartment): give the account that reach, or choose another model")),
            None => Err(format!("{harness}'s account {name} is gone: choose its account again in Settings → Harnesses")),
        },
        _ if required.iter().any(Reaching::sealed) => {
            Err(format!("this work is in a sealed compartment, and {harness} runs on its node's own sign-in, which no compartment reaches: give it an account or an API provider that reaches it"))
        }
        _ => Ok(()),
    }
}

// ---------------------------------------------------------------------------
// The asker
// ---------------------------------------------------------------------------

/// One system job to ask.
pub struct AskJob<'a> {
    pub kind: JobKind,
    pub choice: Choice,
    pub system: &'a str,
    pub prompt: &'a str,
    /// Every reach the work must stay within (the asking thread's, each
    /// piece of evidence's).
    pub required: &'a [Reaching],
}

/// What one job asks beyond its kind's: how long a try may take (in place
/// of its kind's), the one node it must run on (none other is tried), the
/// work its usage is counted to through the gateway (the asking thread's
/// project and role: its seat stays the job's own, with no row), and, for
/// a read-only consult, the asking thread whose folder it reads on that
/// node ([`AskHarness::read_only_thread`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AskExtra {
    pub timeout: Option<Duration>,
    pub pin_node: Option<NodeId>,
    pub project: Option<ProjectId>,
    pub role: Option<RoleId>,
    pub read_only_thread: Option<ThreadId>,
    /// Where the job's try runs now, kept for whoever asked
    /// ([`HarnessAsker::progress`]): a consult's liveness.
    pub track: Option<AskTrack>,
    /// A consult's turn whose session its node keeps warm after it
    /// ([`AskHarness::keep_session`]), where that node says
    /// [`CONSULT_WARM_SESSION_FEATURE`]; anywhere else it runs once, as
    /// before. Never for Naming, Memory or a cleanup.
    pub keep_session: bool,
    /// With `keep_session`: the warm session this turn goes on in, on the
    /// node it is pinned to ([`AskExtra::pin_node`]). None: a new one.
    pub session_id: Option<String>,
    /// With `keep_session`: the asking thread, for its node's bounds.
    pub session_thread: Option<ThreadId>,
}

/// Where one job's try runs now: its node and its id there, set while a try
/// is sent and not answered, cleared however it ends. Shared with whoever
/// asked, so it can say how the run stands from its node's heartbeat
/// ([`HarnessAsker::progress`]) without ever stopping it, pause it where it
/// keeps its session ([`HarnessAsker::pause`]), and learn the warm session
/// its answer named and what a paused turn said. Two are equal only when
/// they are the same handle.
#[derive(Clone, Default)]
pub struct AskTrack(Arc<Mutex<Tracked>>);

#[derive(Default)]
struct Tracked {
    /// The try running now: its node, its id there, and whether it keeps
    /// its session (so it may be paused).
    running: Option<(NodeId, String, bool)>,
    /// The warm session the last answer named, on its node.
    session: Option<(NodeId, String)>,
    /// What the last try, paused, had said so far.
    paused: Option<String>,
}

impl AskTrack {
    fn lock(&self) -> std::sync::MutexGuard<'_, Tracked> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn set(&self, node: NodeId, id: String) {
        self.lock().running = Some((node, id, false));
    }

    /// The try running now keeps its session: it may be paused.
    fn keeps_session(&self) {
        if let Some((_, _, warm)) = self.lock().running.as_mut() {
            *warm = true;
        }
    }

    /// Cleared, where it still holds try `id`.
    fn clear(&self, id: &str) {
        let mut held = self.lock();
        if held.running.as_ref().is_some_and(|(_, held, _)| held == id) {
            held.running = None;
        }
    }

    /// A try's answer came from `node`: the warm session it names (none:
    /// none is kept), and what it said so far where it was paused.
    fn answered(&self, node: &NodeId, session: Option<String>, paused: Option<String>) {
        let mut held = self.lock();
        held.session = session.map(|session| (node.clone(), session));
        held.paused = paused;
    }

    /// The node and the job's id there of the try running now, if one is.
    pub fn running(&self) -> Option<(NodeId, String)> {
        self.lock().running.as_ref().map(|(node, id, _)| (node.clone(), id.clone()))
    }

    /// The try running now, where it keeps its session and so may be
    /// paused.
    pub fn running_warm(&self) -> Option<(NodeId, String)> {
        self.lock().running.as_ref().filter(|(_, _, warm)| *warm).map(|(node, id, _)| (node.clone(), id.clone()))
    }

    /// The warm session the last answer named, on its node.
    pub fn session(&self) -> Option<(NodeId, String)> {
        self.lock().session.clone()
    }

    /// What the last try, paused, had said so far: taken once.
    pub fn take_paused(&self) -> Option<String> {
        self.lock().paused.take()
    }
}

impl PartialEq for AskTrack {
    fn eq(&self, other: &AskTrack) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for AskTrack {}

impl std::fmt::Debug for AskTrack {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("AskTrack").field(&self.running()).finish()
    }
}

/// What a harness answered, and who answered it.
#[derive(Clone, Debug, PartialEq)]
pub struct Asked {
    pub text: String,
    pub harness: String,
    /// The model as the harness was given it.
    pub model: String,
    pub node: NodeId,
}

impl Asked {
    /// `harness:<harness>/<model>`, as an answer says who wrote it.
    pub fn by(&self) -> String {
        format!("harness:{}/{}", self.harness, self.model)
    }
}

type Gone = Arc<dyn Fn(&ThreadId) + Send + Sync>;

/// Asks system jobs of connected nodes' harnesses.
pub struct HarnessAsker {
    record: Record,
    nodes: Nodes,
    grants: Arc<Grants>,
    tokens: Arc<Tokens>,
    /// The keys API providers are asked with
    /// ([`crate::codex_security::provider_key`]).
    keys: Arc<Keys>,
    clock: Arc<dyn Clock>,
    /// The gateway's feed, where the hub runs one: the sign-ins it keeps.
    feed: Option<Arc<crate::gateway::Feed>>,
    /// Told when an ephemeral seat goes: the gateway lets go of it.
    gone: Option<Gone>,
    next: AtomicU64,
    /// The waits for Naming and a cleanup: only tests shorten them.
    within: Mutex<HashMap<&'static str, Duration>>,
    /// [`NODE_SILENT`] and how often it is looked at: only tests shorten them.
    stall: Mutex<Option<(Duration, Duration)>>,
    /// [`JOB_QUIET`]: only tests shorten it.
    quiet: Mutex<Option<Duration>>,
    /// Seats opened for warms, kept for the cleanup each was opened for.
    warm_seats: Arc<WarmSeats<crate::tokens::EphemeralSeat>>,
}

/// What a gateway seat opened for a warm ([`HarnessAsker::warm`]) was opened
/// for: its token rides the standby the node started, so the cleanup that
/// follows must carry the same token to run on it. Taken by the first
/// cleanup of the same harness, node, reach and work.
#[derive(Clone, Debug, PartialEq)]
pub struct WarmFor {
    pub harness: String,
    pub node: NodeId,
    pub required: Vec<Reaching>,
    /// The seat's reach as the record says it now ([`seat_reach_of`]): an
    /// account's reach narrowed (or one switched off) since the warm is
    /// another, and its seat is never reused.
    pub reach: SeatReach,
    pub project: Option<ProjectId>,
    pub role: Option<RoleId>,
}

/// Seats kept for warms ([`WarmFor`]): each taken once, or let go (dropped,
/// so the gateway lets go of its token) once [`WARM_SEAT_FOR`] is up, or
/// when [`WARM_SEATS_MOST`] newer ones are kept, or when a newer warm for
/// the same job comes. None ever outlives its time.
pub struct WarmSeats<S> {
    kept: Mutex<Vec<(WarmFor, S, tokio::time::Instant)>>,
}

impl<S> Default for WarmSeats<S> {
    fn default() -> Self {
        WarmSeats { kept: Mutex::new(Vec::new()) }
    }
}

impl<S: Send + 'static> WarmSeats<S> {
    fn locked(&self) -> std::sync::MutexGuard<'_, Vec<(WarmFor, S, tokio::time::Instant)>> {
        self.kept.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Every seat whose time is up at `now`, taken out.
    fn late(kept: &mut Vec<(WarmFor, S, tokio::time::Instant)>, now: tokio::time::Instant) -> Vec<S> {
        let mut late = Vec::new();
        let mut at = 0;
        while at < kept.len() {
            if kept[at].2 <= now {
                late.push(kept.remove(at).1);
            } else {
                at += 1;
            }
        }
        late
    }

    /// The seat kept for `warm`, taken out: single use.
    pub fn take(&self, warm: &WarmFor, now: tokio::time::Instant) -> Option<S> {
        let (taken, late) = {
            let mut kept = self.locked();
            let late = Self::late(&mut kept, now);
            let at = kept.iter().position(|(kept, _, _)| kept == warm);
            (at.map(|at| kept.remove(at).1), late)
        };
        drop(late);
        taken
    }

    /// Keeps `seat` for `warm` until [`WARM_SEAT_FOR`] after `now`, in
    /// place of one kept for the same; let go then, if nothing took it.
    pub fn keep(this: &Arc<Self>, warm: WarmFor, seat: S, now: tokio::time::Instant) {
        let until = now + WARM_SEAT_FOR;
        let gone = {
            let mut kept = this.locked();
            let mut gone = Self::late(&mut kept, now);
            if let Some(at) = kept.iter().position(|(kept, _, _)| kept == &warm) {
                gone.push(kept.remove(at).1);
            }
            kept.push((warm, seat, until));
            while kept.len() > WARM_SEATS_MOST {
                gone.push(kept.remove(0).1);
            }
            gone
        };
        drop(gone);
        // Let go once its time is up, if nobody took it.
        let seats = this.clone();
        tokio::spawn(async move {
            tokio::time::sleep_until(until).await;
            let late = Self::late(&mut seats.locked(), tokio::time::Instant::now());
            drop(late);
        });
    }

    /// How many are kept, none past its time at `now`.
    pub fn len(&self, now: tokio::time::Instant) -> usize {
        let (len, late) = {
            let mut kept = self.locked();
            let late = Self::late(&mut kept, now);
            (kept.len(), late)
        };
        drop(late);
        len
    }
}

/// What the record says that a job is picked and readied by, read in one
/// go ([`AskSnapshot::read`]): the workspace (its routing and pill-router),
/// the accounts, the models, and the nodes and places. A dictation reads it
/// with the rest of what it needs, before its words are written down
/// ([`HarnessAsker::ask_on`]), so its cleanup reads nothing more.
pub struct AskSnapshot {
    /// The record's revision it was read at: one read again where the
    /// record has moved on since ([`AskSnapshot::is_current`]).
    pub rev: pill_proto::Revision,
    pub workspace: Option<Workspace>,
    pub accounts: Vec<Account>,
    pub models: Vec<pill_proto::Model>,
    pub rows: NodeRows,
}

impl AskSnapshot {
    /// Read from the record's store, inside one read.
    pub fn read(store: &pill_record::SqliteStore) -> Result<AskSnapshot, pill_record::StoreError> {
        use pill_record::RecordStore as _;
        Ok(AskSnapshot {
            rev: store.revision(),
            workspace: store.find::<Workspace>(WORKSPACE_KEY)?,
            accounts: store.all::<Account>()?,
            models: store.all::<pill_proto::Model>()?,
            rows: NodeRows { nodes: store.all::<pill_proto::Node>()?, places: store.all::<pill_proto::Place>()?, server: None },
        })
    }

    /// Whether nothing was written to the record since it was read (`now`,
    /// the record's revision now): then it is still what a read now would
    /// give, and is used as it is.
    pub fn is_current(&self, now: pill_proto::Revision) -> bool {
        self.rev == now
    }
}

impl HarnessAsker {
    pub fn new(record: Record, nodes: Nodes, grants: Arc<Grants>, tokens: Arc<Tokens>, keys: Arc<Keys>, clock: Arc<dyn Clock>, gateway: Option<Arc<crate::gateway::Kept>>) -> Arc<HarnessAsker> {
        let feed = gateway.as_ref().map(|kept| kept.feed().clone());
        let gone: Option<Gone> = gateway.map(|kept| Arc::new(move |thread: &ThreadId| kept.ephemeral_gone(thread)) as Gone);
        Arc::new(HarnessAsker { record, nodes, grants, tokens, keys, clock, feed, gone, next: AtomicU64::new(1), within: Mutex::new(HashMap::new()), stall: Mutex::new(None), quiet: Mutex::new(None), warm_seats: Arc::new(WarmSeats::default()) })
    }

    /// How many seats are kept for warms now: tests read it.
    pub fn warm_seats_kept(&self) -> usize {
        self.warm_seats.len(tokio::time::Instant::now())
    }

    /// The seat kept for a warm of this job, taken: the cleanup runs with its
    /// token, the one its node's standby carries.
    fn take_warm_seat(&self, harness: &str, node: &NodeId, required: &[Reaching], reach: &SeatReach, extra: &AskExtra) -> Option<crate::tokens::EphemeralSeat> {
        self.warm_seats.take(&WarmFor { harness: harness.to_owned(), node: node.clone(), required: required.to_vec(), reach: reach.clone(), project: extra.project.clone(), role: extra.role.clone() }, tokio::time::Instant::now())
    }

    /// Keeps `seat`, opened for a warm, for [`WARM_SEAT_FOR`].
    fn keep_warm_seat(&self, harness: &str, node: &NodeId, required: &[Reaching], reach: SeatReach, seat: crate::tokens::EphemeralSeat) {
        let warm = WarmFor { harness: harness.to_owned(), node: node.clone(), required: required.to_vec(), reach, project: None, role: None };
        WarmSeats::keep(&self.warm_seats, warm, seat, tokio::time::Instant::now());
    }

    /// How the try `track` follows stands on its node, from the node's last
    /// heartbeat: how long it has run and been quiet (each grown by how
    /// long ago that beat was read), and whether anything came from it.
    /// None when no try runs now, its node has not beaten since, or the
    /// beat does not list it (not begun, or a node too old to say). Reads
    /// alone: never stops or changes the job.
    pub fn progress(&self, track: &AskTrack) -> Option<JobProgress> {
        let (node, id) = track.running()?;
        let (read, beat) = self.nodes.beat(&node)?;
        let age = u64::try_from(self.clock.now().saturating_sub(read)).unwrap_or(0);
        let job = beat.jobs.into_iter().find(|job| job.id == id)?;
        Some(JobProgress { running_ms: job.running_ms.saturating_add(age), quiet_ms: job.quiet_ms.saturating_add(age), ..job })
    }

    /// Pauses the try `track` follows, where it keeps its session
    /// ([`AskTrack::running_warm`]): its node stops its turn where it stands,
    /// keeps its session, and answers [`ASK_PAUSED`] with what it said so
    /// far, which ends the ask with that. Whether it was told.
    pub fn pause(&self, track: &AskTrack) -> bool {
        let Some((node, id)) = track.running_warm() else { return false };
        eprintln!("pill-hub: system job {id} is paused: node {node} is told to stop its turn and keep its session");
        self.nodes.outbox().send(&node, &HubFrame::CancelAsk(CancelAsk { id, keep_session: true }))
    }

    /// Warm session `session` on `node` is done with: its node puts away
    /// what it holds of it. Only to a node that says
    /// [`CONSULT_WARM_SESSION_FEATURE`]; one away ends it in its own time.
    pub fn close_session(&self, node: &NodeId, session: &str) -> bool {
        if !self.nodes.says(node, CONSULT_WARM_SESSION_FEATURE) {
            return false;
        }
        self.nodes.outbox().send(node, &HubFrame::CloseAskSession(CloseAskSession { session_id: session.to_owned() }))
    }

    /// Shortens how long a job's node may be silent before the job counts
    /// as stalled, and how often that is looked at: tests alone.
    pub fn stall_for_tests(&self, silent: Duration, every: Duration) {
        *self.stall.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some((silent, every));
    }

    /// How long `node` may be silent before a job on it stalls (scaled to
    /// how often it says it beats), and how often that is looked at.
    fn stall(&self, node: &NodeId) -> (Duration, Duration) {
        if let Some(set) = *self.stall.lock().unwrap_or_else(std::sync::PoisonError::into_inner) {
            return set;
        }
        let every = self.nodes.beat(node).and_then(|(_, beat)| beats_every(beat.every_ms));
        (node_silent(every), STALL_EVERY)
    }

    /// Shortens how long a job's run may have nothing from its harness
    /// before it counts as hung: tests alone.
    pub fn job_quiet_for_tests(&self, quiet: Duration) {
        *self.quiet.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(quiet);
    }

    fn job_quiet(&self) -> Duration {
        self.quiet.lock().unwrap_or_else(std::sync::PoisonError::into_inner).unwrap_or(JOB_QUIET)
    }

    /// Shortens how long a job of `kind` is waited for: tests alone.
    pub fn within_for_tests(&self, kind: JobKind, within: Duration) {
        self.within.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(kind.name(), within);
    }

    fn within(&self, kind: JobKind) -> Option<Duration> {
        let set = self.within.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(kind.name()).copied();
        set.or(kind.within())
    }

    /// The system job's settings as the record has them now.
    pub async fn setting(&self) -> Result<JobSetting, String> {
        self.record.read(JobSetting::read).await.map_err(|err| err.to_string())
    }

    /// Asks Memory (`recall`) or Naming (`titles`) on the harness, model and
    /// effort the member chose for its role, then on each of the role's
    /// fallbacks in turn until one answers ([`choices_for`],
    /// [`HarnessAsker::ask_in_turn`]).
    pub async fn ask_job(&self, job: SystemJob, system: &str, prompt: &str, required: &[Reaching]) -> Result<Asked, String> {
        let setting = self.setting().await?;
        let turn = choices_for(job, &setting)?;
        let kind = if matches!(job, SystemJob::Recall) { JobKind::Memory } else { JobKind::Naming };
        self.ask_in_turn(kind, turn, system, prompt, required).await
    }

    /// Asks each of `turn`'s choices in turn ([`choices_for`]: the role's
    /// own model, then its fallbacks), each as [`HarnessAsker::ask`] does,
    /// until one answers.
    ///
    /// A job with a time of its own (Naming) gives each model its own
    /// [`window`], never more than [`IN_TURN_WINDOWS`] windows in all: a
    /// model that runs out its window leaves the next one a whole window of
    /// its own, and no model is started once the windows are used up. One
    /// choice alone is given one window, as a single try always was.
    /// Memory gives each as long as it takes.
    ///
    /// One choice alone, none passed over, fails as it would by itself.
    /// Otherwise `Err` says why each model gave no answer, in the order
    /// tried, and why any other was passed over ([`InTurn::passed`]).
    pub async fn ask_in_turn(&self, kind: JobKind, turn: InTurn, system: &str, prompt: &str, required: &[Reaching]) -> Result<Asked, String> {
        let InTurn { choices, passed } = turn;
        let alone = choices.len() == 1 && passed.is_empty();
        let window = self.within(kind).map(window);
        let deadline = window.map(|w| tokio::time::Instant::now() + w * IN_TURN_WINDOWS.min(choices.len().max(1) as u32));
        let mut failed: Vec<String> = Vec::new();
        let mut left = choices.len();
        for choice in choices {
            left -= 1;
            let model = choice.model.clone();
            let asked = self.ask(AskJob { kind, choice, system, prompt, required });
            let answer = match (window, deadline) {
                (Some(window), Some(deadline)) => {
                    let now = tokio::time::Instant::now();
                    if now >= deadline {
                        failed.push(format!("on {model}: not asked, {}'s {IN_TURN_WINDOWS} windows of {} s used up", kind.name(), window.as_secs().max(1)));
                        continue;
                    }
                    let within = window.min(deadline - now);
                    tokio::time::timeout(within, asked).await.unwrap_or_else(|_| Err(format!("{} gave no answer within {} s", kind.name(), within.as_secs().max(1))))
                }
                _ => asked.await,
            };
            match answer {
                Ok(asked) => return Ok(asked),
                Err(why) if alone => return Err(why),
                Err(why) => {
                    if left > 0 {
                        eprintln!("pill-hub: {} gave no answer on {model}: {why}: its next fallback is tried", kind.name());
                    }
                    failed.push(format!("on {model}: {why}"));
                }
            }
        }
        let mut why = format!("{} gave no answer on its model or any fallback: {}", kind.name(), failed.join("; then "));
        if !passed.is_empty() {
            why.push_str(&format!("; passed over: {}", passed.join("; ")));
        }
        Err(why)
    }

    /// Runs one system job on a connected node's harness, signed in as a
    /// thread's turn of that model would be, and waits for its answer:
    /// Memory's until the node answers, goes away, falls silent or its run
    /// hangs, the others also within their time. The candidate harnesses
    /// ([`Choice::candidates`]) are tried in order, each on a connected node
    /// that takes work and has it, with a sign-in or provider that reaches
    /// the work. A node already silent past its limit is passed over at
    /// once. A try whose node was the trouble (gone or stopping, stalled,
    /// hung) is tried again on the next node that has the same harness, each
    /// harness once on each node, and a node that stalled is sent none of
    /// the job's tries again; a harness that cannot run it now, failed of
    /// its own, or has no node left gives way to the next. `Err` says why each gave no
    /// answer. A try no longer waited for (failed, stalled, hung, its time
    /// up, or whoever asked gone) is stopped on its node
    /// ([`HubFrame::CancelAsk`]).
    pub async fn ask(&self, job: AskJob<'_>) -> Result<Asked, String> {
        self.ask_with(job, AskExtra::default()).await
    }

    /// [`HarnessAsker::ask`], with what this one job asks beyond its kind's
    /// ([`AskExtra`]): a try's time, a node it is held to (no other is
    /// tried, and none is said where that one cannot run it), a read-only
    /// consult's folder on it.
    pub async fn ask_with(&self, job: AskJob<'_>, extra: AskExtra) -> Result<Asked, String> {
        let snapshot = self.snapshot().await?;
        Box::pin(self.ask_on(job, extra, snapshot)).await
    }

    /// What a job is picked and readied by, as the record has it now.
    pub async fn snapshot(&self) -> Result<AskSnapshot, String> {
        self.record.read(AskSnapshot::read).await.map_err(|err| err.to_string())
    }

    /// [`HarnessAsker::ask_with`], from what the caller already read of the
    /// record ([`AskSnapshot`]): nothing more is read for it.
    pub async fn ask_on(&self, job: AskJob<'_>, extra: AskExtra, snapshot: AskSnapshot) -> Result<Asked, String> {
        let AskJob { kind, choice, system, prompt, required } = job;
        let AskSnapshot { workspace, accounts, models, mut rows, .. } = snapshot;
        let row = models.iter().find(|model| model.name == choice.model).cloned();
        let pill_router = workspace.as_ref().and_then(|w| w.pill_router.clone());
        let routing = workspace.map(|w| w.routing).unwrap_or_default();
        let listed = self.nodes.list();
        let name_of = |id: &NodeId| listed.iter().find(|n| &n.id == id).map(|n| n.name.clone()).filter(|n| !n.trim().is_empty()).unwrap_or_else(|| id.to_string());
        let setup = self.nodes.setup();
        let signed_in = |node: &NodeId, harness: &str| {
            let id = harness_id(harness);
            setup.last(node).and_then(|found| found.harnesses.into_iter().find(|h| harness_id(&h.harness) == id)).and_then(|h| h.signed_in)
        };
        let mut failed: Vec<Failed> = Vec::new();
        // Nodes a try stalled on, with why: never sent another of this
        // job's tries, whatever the harness.
        let mut stalled: Vec<(NodeId, String)> = Vec::new();
        for (n, harness) in choice.candidates.iter().enumerate() {
            // The nodes this harness was tried on for this job, with why it
            // gave no answer there: each tried once.
            let mut tried_on: Vec<(NodeId, String)> = Vec::new();
            loop {
                // Looked at again for each try: a node gone since is not chosen.
                rows.server = self.server_pin(&extra).await;
                let mut connected = self.connected_for(rows.server.as_ref());
                if let Some(pin) = &extra.pin_node {
                    connected.retain(|(node, _)| node == pin);
                }
                // A read-only consult of a thread a cloud sandbox runs: on
                // that sandbox's link alone, which holds its folder. Never
                // one of the nodes, so never a job not pinned to it.
                let link = self.sandbox_pin(&extra);
                let mut set_aside: Vec<(NodeId, String)> = stalled.clone();
                set_aside.extend(tried_on.iter().filter(|(node, _)| !stalled.iter().any(|(s, _)| s == node)).cloned());
                // A node already silent past its limit is passed over now,
                // with no wait: it is looked at again for each try, so one
                // heard from since is chosen again.
                for node in connected.iter().map(|(node, _)| node).chain(link.as_ref()) {
                    if !set_aside.iter().any(|(aside, _)| aside == node) {
                        if let Some(silent) = self.already_silent(node) {
                            set_aside.push((node.clone(), format!("stalled: said nothing for {} s", silent.as_secs())));
                        }
                    }
                }
                let on = Context { routing: &routing, accounts: &accounts, pill_router: pill_router.as_ref(), row: row.as_ref(), models: &models, rows: &rows, connected: &connected, set_aside: &set_aside, signed_in: &signed_in, name_of: &name_of };
                let picked = match &link {
                    Some(link) => self.pick_link(harness, link, &set_aside),
                    None => self.pick(harness, &on),
                };
                let node = match picked {
                    Ok(node) => node,
                    Err(why) if tried_on.is_empty() => {
                        eprintln!("pill-hub: {} cannot run {} on {harness} now: {why}", kind.name(), choice.model);
                        failed.push(Failed::NotReady(harness.clone(), why));
                        break;
                    }
                    // Tried on a node already, and said: no other can now.
                    Err(why) => {
                        eprintln!("pill-hub: {} has no other node to run {} on {harness}: {why}", kind.name(), choice.model);
                        break;
                    }
                };
                let ready = match self.ready_on(harness, node.clone(), &choice, required, &on, &extra, kind).await {
                    Ok(ready) => ready,
                    Err(why) => {
                        eprintln!("pill-hub: {} cannot run {} on {harness} on {} now: {why}", kind.name(), choice.model, name_of(&node));
                        // On a retry, the node picked is said with why: a
                        // failure of that node's (its grant, its seat) is
                        // never lost. Either way, the next harness.
                        let why = if tried_on.is_empty() { why } else { format!("on {}: {why}", name_of(&node)) };
                        failed.push(Failed::NotReady(harness.clone(), why));
                        break;
                    }
                };
                match self.try_on(kind, &choice, system, prompt, ready, &name_of, &extra).await {
                    Ok(asked) => return Ok(asked),
                    // Paused, or its warm session gone: said as it is, and
                    // never tried again anywhere.
                    Err(Tried { end: End::Final(why), .. }) => return Err(why),
                    Err(tried) => {
                        let elsewhere = tried.end.node_was_the_trouble();
                        let next = if elsewhere {
                            ": the next node that has it is tried"
                        } else if n + 1 < choice.candidates.len() {
                            ": the next harness is tried"
                        } else {
                            ""
                        };
                        eprintln!("pill-hub: {} failed on {harness}: {}{next}", kind.name(), tried.why);
                        if let End::Stalled(why) = &tried.end {
                            stalled.push((node.clone(), why.clone()));
                        }
                        tried_on.push((node, tried.end.aside()));
                        failed.push(Failed::Tried(harness.clone(), tried.why));
                        if !elsewhere {
                            break;
                        }
                    }
                }
            }
        }
        Err(said(kind, &choice.model, &failed))
    }

    /// Someone began to dictate: the cleanup that will follow is readied on
    /// the node it will run on ([`HubFrame::WarmHarness`]): the same harness,
    /// node, sign-in, model and instructions the ask will have, all but its
    /// input, from `snapshot` as the ask will read it. Its first candidate
    /// harness that can run it now, on the node the ask would pick; nothing
    /// where that node does not say [`HARNESS_WARM_FEATURE`]. Never a model
    /// request. Through the gateway, the seat it opens is kept for the ask
    /// ([`WARM_SEAT_FOR`]). `Ok(false)`: nothing was warmed, and why does
    /// not matter (the ask runs cold, as always).
    pub async fn warm(&self, choice: &Choice, system: &str, required: &[Reaching], snapshot: AskSnapshot) -> Result<bool, String> {
        let AskSnapshot { workspace, accounts, models, rows, .. } = snapshot;
        let row = models.iter().find(|model| model.name == choice.model).cloned();
        let pill_router = workspace.as_ref().and_then(|w| w.pill_router.clone());
        let routing = workspace.map(|w| w.routing).unwrap_or_default();
        let listed = self.nodes.list();
        let name_of = |id: &NodeId| listed.iter().find(|n| &n.id == id).map(|n| n.name.clone()).filter(|n| !n.trim().is_empty()).unwrap_or_else(|| id.to_string());
        let setup = self.nodes.setup();
        let signed_in = |node: &NodeId, harness: &str| {
            let id = harness_id(harness);
            setup.last(node).and_then(|found| found.harnesses.into_iter().find(|h| harness_id(&h.harness) == id)).and_then(|h| h.signed_in)
        };
        let connected = self.connected_for(None);
        let set_aside: Vec<(NodeId, String)> = connected.iter().filter_map(|(node, _)| self.already_silent(node).map(|silent| (node.clone(), format!("stalled: said nothing for {} s", silent.as_secs())))).collect();
        let on = Context { routing: &routing, accounts: &accounts, pill_router: pill_router.as_ref(), row: row.as_ref(), models: &models, rows: &rows, connected: &connected, set_aside: &set_aside, signed_in: &signed_in, name_of: &name_of };
        for harness in &choice.candidates {
            // The node the ask would be sent to, as it would pick it.
            let Ok(node) = self.pick(harness, &on) else { continue };
            // The ask runs on this harness first: one that keeps no standby
            // is warmed for nothing, and nothing is readied for it (no grant
            // leased, no seat opened).
            if !pill_proto::api::keeps_bare_standby(harness) {
                return Ok(false);
            }
            if !connected.iter().any(|(id, now)| id == &node && now.features.iter().any(|f| f == HARNESS_WARM_FEATURE)) {
                return Ok(false);
            }
            // One the ask could not run on now gives way to the next, as the
            // ask's own tries do.
            let Ready { harness, node, auth, seat, given, api_models } = match self.ready_on(harness, node, choice, required, &on, &AskExtra::default(), JobKind::Cleanup).await {
                Ok(ready) => ready,
                Err(why) => {
                    eprintln!("pill-hub: a cleanup warm passes over {harness}: {why}");
                    continue;
                }
            };
            let id = format!("warm:{}:{}:{}", JobKind::Cleanup.name().to_ascii_lowercase().replace(' ', "-"), self.clock.now(), self.next.fetch_add(1, Ordering::Relaxed));
            let frame = HubFrame::WarmHarness(WarmHarness {
                id,
                harness: harness.clone(),
                model: Some(given),
                effort: choice.effort.clone(),
                system: system.to_owned(),
                auth,
                api_models,
                token: seat.as_ref().map(|seat| seat.token().to_owned()),
                lane: JobKind::Cleanup.lane(false),
            });
            if !self.nodes.outbox().send(&node, &frame) {
                return Ok(false);
            }
            if let Some(seat) = seat {
                self.keep_warm_seat(&harness, &node, required, seat_reach_of(required, &accounts, pill_router.as_ref()), seat);
            }
            return Ok(true);
        }
        Ok(false)
    }

    /// One try of a job on a harness [`HarnessAsker::ready_on`] found:
    /// sent to its node and waited for until the node answers (its harness's
    /// text, its error, or the node's own trouble), goes away, falls silent
    /// ([`node_silent`]) or its run hangs ([`JOB_QUIET`]), or (Naming, a
    /// cleanup) its time is up. However it ends unanswered, the job is
    /// stopped on its node.
    #[allow(clippy::too_many_arguments)]
    async fn try_on(&self, kind: JobKind, choice: &Choice, system: &str, prompt: &str, ready: Ready, name_of: &(dyn Fn(&NodeId) -> String + Sync), extra: &AskExtra) -> Result<Asked, Tried> {
        let Ready { harness, node, auth, seat, given, api_models } = ready;
        // A lease of the grant broker's, kept to blame Google's ban on
        // ([`screened`]): what the frame hands the node.
        let leased = match &auth {
            TurnAuth::Account { grant: Some(grant) } => crate::grant_broker::turn_grant_of(grant).map(|_| grant.clone()),
            _ => None,
        };
        let now = self.clock.now();
        let id = format!("ask:{}:{now}:{}", kind.name().to_ascii_lowercase().replace(' ', "-"), self.next.fetch_add(1, Ordering::Relaxed));
        // A consult's session is kept warm only on a node that says so; a
        // later turn of one can go on nowhere else.
        let warm_lanes = kind == JobKind::Consult && self.nodes.says(&node, CONSULT_WARM_SESSION_FEATURE);
        if extra.session_id.is_some() && !warm_lanes {
            return Err(Tried { why: WARM_SESSION_GONE.to_owned(), end: End::Final(WARM_SESSION_GONE.to_owned()) });
        }
        let keep_session = extra.keep_session && warm_lanes;
        let frame = HubFrame::AskHarness(AskHarness {
            id: id.clone(),
            harness: harness.clone(),
            model: Some(given.clone()),
            effort: choice.effort.clone(),
            system: system.to_owned(),
            prompt: prompt.to_owned(),
            auth,
            api_models,
            token: seat.as_ref().map(|seat| seat.token().to_owned()),
            read_only_thread: extra.read_only_thread.clone(),
            lane: kind.lane(warm_lanes),
            keep_session,
            session_id: extra.session_id.clone().filter(|_| keep_session),
            session_thread: extra.session_thread.clone().filter(|_| keep_session),
        });
        let asks = self.nodes.asks();
        let outbox = self.nodes.outbox();
        let gone = || Tried { why: format!("{} cannot run on {harness}: the node {} went away", kind.name(), name_of(&node)), end: End::Gone("went away".to_owned()) };
        let Some(conn) = outbox.connection(&node) else { return Err(gone()) };
        let answer = asks.wait_tracked(&id, &node, conn, extra.track.clone());
        // From here, however this ends (an answer, its time up, its node
        // silent, or this future dropped by whoever asked), the wait is
        // forgotten, and a job not answered is stopped on its node.
        let mut waiting = Waiting { asks: asks.clone(), outbox: outbox.clone(), node: node.clone(), id: id.clone(), armed: false, track: extra.track.clone() };
        // The connection may have ended between the look and the wait:
        // then nobody would ever tell this wait so.
        if outbox.connection(&node) != Some(conn) || !outbox.send(&node, &frame) {
            return Err(gone());
        }
        waiting.armed = true;
        if let Some(track) = &extra.track {
            track.set(node.clone(), id.clone());
            if keep_session {
                track.keeps_session();
            }
        }
        let within = extra.timeout.or_else(|| self.within(kind));
        let got = self.wait_answer(within, &node, &id, now, answer).await;
        if matches!(got, Waited::Said(_)) {
            // Answered: nothing left to stop.
            waiting.armed = false;
        }
        drop(waiting);
        // The job's seat goes only once its answer is in.
        drop(seat);
        let said = match got {
            Waited::Said(said) => said,
            Waited::Late(within) => return Err(Tried { why: format!("{harness} ({given}) gave no answer within {} s", within.as_secs()), end: End::Harness }),
            Waited::Gone => return Err(Tried { why: format!("{} on {harness}: the node {} went away before it answered", kind.name(), name_of(&node)), end: End::Gone("went away".to_owned()) }),
            Waited::Stalled(silent) => {
                let why = format!("{harness} ({given}) on {} stalled: its node said nothing for {} s", name_of(&node), silent.as_secs());
                return Err(Tried { why, end: End::Stalled(format!("stalled: said nothing for {} s", silent.as_secs())) });
            }
            Waited::Hung(quiet) => {
                let why = format!("{harness} ({given}) on {} hung: nothing came from its run for {} s, though its node was heard from", name_of(&node), quiet.as_secs());
                return Err(Tried { why, end: End::Hung(quiet) });
            }
        };
        // Google's ban said, by a node of any age on a leased Antigravity
        // account (M7): told to the broker, the node's lease let go; and a
        // notice as the answer is never kept as one.
        if let (Some(ban), Some(grant)) = (ban_said(&said), leased.as_ref()) {
            if self.grants.report_banned_job(&id, &node, grant, ban, self.clock.now()).is_some() {
                eprintln!("pill-hub: {} on {harness} ({given}) on {}: Google's Terms of Service ban; told the grant broker of `{}`", kind.name(), name_of(&node), grant.account);
            }
        }
        drop(leased);
        match screened(said) {
            Ok(text) => Ok(Asked { text: text.trim().to_owned(), harness, model: given, node }),
            Err(not) => Err(unanswered(kind, &harness, &given, &name_of(&node), extra.session_id.is_some(), not)),
        }
    }

    /// Waits for job `id`'s answer from `node`, sent at `sent` (the hub's
    /// clock): Memory's for as long as the node is heard from and its run
    /// is not hung, the others also within their time. An answer that comes
    /// with a look or the time's end is always taken; a time that ends on a
    /// node silent for its full limit is the node's stall, not the harness's
    /// lateness.
    async fn wait_answer(&self, within: Option<Duration>, node: &NodeId, id: &str, sent: pill_proto::Millis, mut answer: oneshot::Receiver<Result<String, NotAnswered>>) -> Waited {
        let (_, every) = self.stall(node);
        let up = async {
            match within {
                Some(within) => tokio::time::sleep(within).await,
                None => std::future::pending().await,
            }
        };
        tokio::pin!(up);
        let mut look = tokio::time::interval_at(tokio::time::Instant::now() + every, every);
        look.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                // The answer first: one that came is never dropped for a
                // look or the time's end that came with it.
                biased;
                got = &mut answer => return match got {
                    Ok(said) => Waited::Said(said),
                    Err(_) => Waited::Gone,
                },
                () = &mut up => {
                    let (silent, _) = self.stall(node);
                    if self.silent_for(node, sent) >= silent {
                        return Waited::Stalled(silent);
                    }
                    return Waited::Late(within.unwrap_or_default());
                }
                _ = look.tick() => {
                    // Looked at each time: how often the node beats is
                    // known only from its heartbeats.
                    let (silent, _) = self.stall(node);
                    if self.silent_for(node, sent) >= silent {
                        return Waited::Stalled(silent);
                    }
                    if let Some(quiet) = self.nodes.beat(node).and_then(|(read, beat)| job_hung(&beat, read, self.clock.now(), id, self.job_quiet())) {
                        return Waited::Hung(quiet);
                    }
                }
            }
        }
    }

    /// How long `node` has said nothing at all, by the hub's clock: since
    /// the last message of any kind read from it (a frame, a ping, a pong;
    /// [`Nodes::heard`]), or since `sent` where that is later.
    fn silent_for(&self, node: &NodeId, sent: pill_proto::Millis) -> Duration {
        let heard = self.nodes.heard(node).unwrap_or(sent).max(sent);
        Duration::from_millis(u64::try_from(self.clock.now().saturating_sub(heard)).unwrap_or(0))
    }

    /// How long `node` has said nothing at all, where that already reaches
    /// its limit ([`HarnessAsker::stall`]) before any try is sent to it:
    /// a machine asleep but still connected. None for a node heard from
    /// within its limit, or never welcomed since the hub started.
    fn already_silent(&self, node: &NodeId) -> Option<Duration> {
        let heard = self.nodes.heard(node)?;
        let silent = Duration::from_millis(u64::try_from(self.clock.now().saturating_sub(heard)).unwrap_or(0));
        (silent >= self.stall(node).0).then_some(silent)
    }

    /// The cloud sandbox's link `extra` pins a read-only consult to, where
    /// it is one connected now ([`Nodes::is_sandbox_link`]): only for a job
    /// that reads a thread's folder (`read_only_thread`), never another.
    fn sandbox_pin(&self, extra: &AskExtra) -> Option<NodeId> {
        extra.pin_node.clone().filter(|pin| extra.read_only_thread.is_some() && self.nodes.is_sandbox_link(pin))
    }

    /// The node `extra` pins a read-only consult to, where the thread whose
    /// folder it reads may run there: the one job an Agent-Managed server is
    /// sent, and only for a thread of its own project, as the record has both
    /// now ([`crate::runner::server_refuses`]). None for any other job.
    async fn server_pin(&self, extra: &AskExtra) -> Option<NodeId> {
        let (pin, thread) = (extra.pin_node.as_ref()?, extra.read_only_thread.as_ref()?);
        (!crate::runner::server_refuses(&self.record, thread, pin).await).then(|| pin.clone())
    }

    /// The nodes connected now, without the Agent-Managed servers but
    /// `server` ([`HarnessAsker::server_pin`]). Judged by what the hub noted
    /// of each before its line was routable, so a server that joined after
    /// the job's rows were read, and is in none of them, is left out too.
    fn connected_for(&self, server: Option<&NodeId>) -> Vec<(NodeId, NodeNow)> {
        let mut connected = self.nodes.connected_now();
        connected.retain(|(node, _)| server == Some(node) || !self.nodes.is_agent_managed(node));
        connected
    }

    /// Whether a read-only consult can run on `harness` on the cloud
    /// sandbox's `link` ([`HarnessAsker::sandbox_pin`]) now, as
    /// [`node_for`] judges a node, but for what a sandbox is: it says it
    /// runs system jobs ([`HARNESS_ASK`]) and reads a thread's folder for
    /// one ([`READ_ONLY_CONSULT_FEATURE`]), and it is not set aside. It has
    /// no machine's row to be withheld by, and installs the harness a job
    /// needs as that job starts. A warm turn there is held to its keeping
    /// sessions as on a node ([`HarnessAsker::try_on`]). Why not, where not.
    fn pick_link(&self, harness: &str, link: &NodeId, set_aside: &[(NodeId, String)]) -> Result<NodeId, String> {
        if let Some(why) = pill_proto::api::bare_refusal(harness) {
            return Err(why);
        }
        if !self.nodes.says(link, HARNESS_ASK) || !self.nodes.says(link, READ_ONLY_CONSULT_FEATURE) {
            return Err("this thread's cloud sandbox runs a version of pill that cannot read its folder for a consult: it is updated at its next turn".to_owned());
        }
        if let Some((_, why)) = set_aside.iter().find(|(aside, _)| aside == link) {
            return Err(format!("this thread's cloud sandbox was set aside for this job: {why}"));
        }
        Ok(link.clone())
    }

    /// The node to run `harness` on now ([`node_for`]), or why none.
    fn pick(&self, harness: &str, on: &Context<'_>) -> Result<NodeId, String> {
        if let Some(why) = pill_proto::api::bare_refusal(harness) {
            return Err(why);
        }
        let own_sign_in = matches!(harness_auth(harness, on.routing, on.accounts), EffectiveAuth::Account { account: None });
        node_for(harness, on.connected, on.rows, own_sign_in, on.signed_in, on.name_of, on.set_aside)
    }

    /// Whether the job can run on `harness` on `node` ([`HarnessAsker::pick`]'s)
    /// now, and how: its sign-in, its seat at the gateway, the model as the
    /// harness is given it. Why not, where not.
    #[allow(clippy::too_many_arguments)]
    async fn ready_on(&self, harness: &str, node: NodeId, choice: &Choice, required: &[Reaching], on: &Context<'_>, extra: &AskExtra, kind: JobKind) -> Result<Ready, String> {
        let (model, effort) = (&choice.model, choice.effort.as_deref());
        // A multi-source harness (OpenCode, Pi) runs the job on the one of
        // its sources that serves its model: everything below reads that.
        let narrowed = pill_proto::api::routing_for_turn_of(harness, on.row, Some(model.as_str()), None, on.routing, on.accounts, on.pill_router);
        // A job off OpenCode's account, while its account is still one of
        // its sources, leaves the account's grant on the node.
        let keeps_grant = pill_proto::api::keeps_account_grant(harness, on.routing, &narrowed, on.accounts);
        let on = &Context { routing: &narrowed, ..*on };
        let effective = harness_auth(harness, on.routing, on.accounts);
        let on_account = effective.account().and_then(|name| on.accounts.iter().find(|a| a.name == name));
        // What can be judged from how it signs in is judged before a grant
        // is leased for it: a harness the job cannot run on never takes one.
        match &effective {
            EffectiveAuth::Account { .. } => {
                model_named_checked(Some(model), effort, choice.effort_set, harness, &TurnAuth::Account { grant: None }, on.row, on_account)?;
                account_reaches(harness, &effective, required, on.accounts)?;
                // Nothing downstream of a sign-in refuses what the harness
                // turned off for itself: it is refused here.
                let linked = |account: &str| on.row.is_some_and(|row| row.accounts.iter().any(|a| a == account));
                if !pill_proto::api::harness_allows_model_linked(harness, model, &linked, on.routing, on.accounts, on.pill_router) {
                    return Err(format!("{harness} has {model} turned off for it: turn it on in Settings → Harnesses, or choose another"));
                }
            }
            EffectiveAuth::Api { provider } => {
                let reach = seat_reach_of(required, on.accounts, on.pill_router);
                if provider.as_ref().is_some_and(|p| !reach.eligible.contains(p)) {
                    return Err(format!("its API provider {} does not reach this work (its compartment)", provider.clone().unwrap_or_default()));
                }
            }
            // The workspace's pill-router: no compartment reaches it yet.
            EffectiveAuth::PillRouter if required.iter().any(Reaching::sealed) => {
                return Err(format!("this work is in a sealed compartment, and {harness} runs on pill-router, which no compartment reaches: choose another harness for it"));
            }
            EffectiveAuth::PillRouter | EffectiveAuth::NotSetUp => {}
        }
        let now = self.clock.now();
        // As a thread's turn: the harness's own name for the model, what a
        // lease is asked for; then how it is signed in.
        let lease_model = model_named_for(Some(model), effort, harness, &TurnAuth::Account { grant: None }, on.row, on_account);
        let turn = TurnOf { thread: None, message: None, turn: None, model: lease_model.as_deref(), keeps_grant };
        let (auth, back) = self.grants.for_turn(self.feed.as_deref(), &node, harness, on.routing, on.accounts, turn, now).await;
        if let Some(back) = back {
            self.nodes.outbox().send(&node, &HubFrame::Grant(back));
        }
        let auth = auth?;
        // The model as the harness is given it: an effort the member chose
        // that Antigravity has no slug of is said, never run at another.
        let given = model_named_checked(Some(model), effort, choice.effort_set, harness, &auth, on.row, on_account)?.unwrap_or_else(|| model.clone());
        // Held to the job's reach as a thread is: on its own account, the
        // account must reach the work; through the gateway, only accounts
        // that reach it serve the job's token.
        let seat = match &auth {
            TurnAuth::Account { .. } => {
                account_reaches(harness, &effective, required, on.accounts)?;
                None
            }
            TurnAuth::Api => {
                let reach = seat_reach_of(required, on.accounts, on.pill_router);
                let provider = effective.api().map(str::to_owned);
                if provider.as_ref().is_some_and(|p| !reach.eligible.contains(p)) {
                    return Err(format!("its API provider {} does not reach this work (its compartment)", provider.unwrap_or_default()));
                }
                // A cleanup warmed for runs with the seat its warm opened:
                // its token is the one its node's standby carries.
                // Its reach as the record says it now: a seat opened when the
                // reach was other is never reused.
                if let Some(seat) = (kind == JobKind::Cleanup).then(|| self.take_warm_seat(harness, &node, required, &reach, extra)).flatten() {
                    Some(seat)
                } else {
                    let seat = self.tokens.open_ephemeral_seat_for(harness, reach, now, extra.project.clone(), extra.role.clone())?;
                    Some(match self.gone.clone() {
                        Some(gone) => seat.on_gone(move |thread| gone(thread)),
                        None => seat,
                    })
                }
            }
        };
        let api_models = api_models_for(harness, &auth, on.routing, on.accounts, on.models, on.pill_router, Some(model.as_str()), |provider| crate::codex_security::provider_key(&self.keys, provider));
        Ok(Ready { harness: harness.to_owned(), node, auth, seat, given, api_models })
    }
}

/// What a job's harnesses are each looked at against.
struct Context<'a> {
    routing: &'a pill_proto::Routing,
    accounts: &'a [Account],
    /// The workspace's pill-router, where it is connected.
    pill_router: Option<&'a pill_proto::PillRouter>,
    row: Option<&'a pill_proto::Model>,
    /// Every model the record has, for the models a harness on an API
    /// provider is told it may run.
    models: &'a [pill_proto::Model],
    rows: &'a NodeRows,
    connected: &'a [(NodeId, NodeNow)],
    /// Nodes not to send this try to, each with why ([`node_for`]).
    set_aside: &'a [(NodeId, String)],
    signed_in: &'a (dyn Fn(&NodeId, &str) -> Option<bool> + Sync),
    name_of: &'a (dyn Fn(&NodeId) -> String + Sync),
}

/// A harness the job can run on now, and how.
struct Ready {
    harness: String,
    node: NodeId,
    auth: TurnAuth,
    seat: Option<crate::tokens::EphemeralSeat>,
    given: String,
    api_models: Vec<String>,
}

/// Why one candidate harness gave no answer.
enum Failed {
    /// It could not be sent the job: the harness, and why.
    NotReady(String, String),
    /// It was sent the job on a node and gave no answer: the harness, and
    /// why, naming it and the node.
    Tried(String, String),
}

/// A node's answer to a try with no text, as the try's end: `harness`
/// (`given`) ran on the node named `node`, `resuming` a warm session's
/// harness session or not. Its words are read as the node said them,
/// before its name joins them, so a name of the member's choosing never
/// changes what they say.
fn unanswered(kind: JobKind, harness: &str, given: &str, node: &str, resuming: bool, not: NotAnswered) -> Tried {
    match not {
        // Paused, or a turn of a warm session it no longer keeps: as it
        // is, never tried again.
        NotAnswered { why, .. } if why == ASK_PAUSED || why == WARM_SESSION_GONE => Tried { why: why.clone(), end: End::Final(why) },
        // A node before it said so itself: a resumed turn whose harness
        // session is gone ends the warm session the same way, never tried
        // again elsewhere.
        NotAnswered { why, node_trouble: false } if resuming && is_lost_warm_resume(&why) => {
            eprintln!("pill-hub: {} on {harness} ({given}) on {node}: its warm session's harness session is gone: {why}", kind.name());
            Tried { why: WARM_SESSION_GONE.to_owned(), end: End::Final(WARM_SESSION_GONE.to_owned()) }
        }
        // The node's own trouble (stopping, its engine gone): as if it
        // went away, so the same harness is tried on another node.
        NotAnswered { why, node_trouble: true } => Tried { why: format!("{harness} ({given}) on {node}: {why}"), end: End::Gone(why) },
        NotAnswered { why, node_trouble: false } => Tried { why: format!("{harness} ({given}) on {node}: {why}"), end: End::Harness },
    }
}

/// What a failed try says: why, and how it ended.
struct Tried {
    why: String,
    end: End,
}

/// How a try that gave no answer ended.
enum End {
    /// The harness's own failure, or its time up: the next harness.
    Harness,
    /// Its node went away, or said it is stopping or its engine went
    /// away: why, said short.
    Gone(String),
    /// Its node said nothing at all for too long: why, said short. That
    /// node is sent none of the job's tries again.
    Stalled(String),
    /// Its node was heard from, but its run had nothing from its harness
    /// for this long.
    Hung(Duration),
    /// Paused, or a warm session's turn whose session is gone: the ask
    /// ends with this, said as it is, never tried again.
    Final(String),
}

impl End {
    /// Whether the node, not the harness, was the trouble: then the same
    /// harness is tried on another node that has it.
    fn node_was_the_trouble(&self) -> bool {
        !matches!(self, End::Harness)
    }

    /// Why its node is set aside for this harness, said short.
    fn aside(&self) -> String {
        match self {
            End::Harness => "it failed there".to_owned(),
            End::Gone(why) => why.clone(),
            End::Stalled(why) => why.clone(),
            End::Hung(quiet) => format!("its run hung: nothing from it for {} s", quiet.as_secs()),
            End::Final(why) => why.clone(),
        }
    }
}

/// How waiting for one try's answer ended.
enum Waited {
    /// The node answered: the harness's text, or why there is none.
    Said(Result<String, NotAnswered>),
    /// Nobody will answer: the wait was forgotten.
    Gone,
    /// Its time (Naming, a cleanup) was up.
    Late(Duration),
    /// Its node said nothing for this long.
    Stalled(Duration),
    /// Its node's heartbeat said nothing came from its run for this long.
    Hung(Duration),
}

/// Why a job has no answer, from every candidate's failure in order: one
/// alone as it was said, one harness tried on several nodes as that,
/// several harnesses each after the other.
fn said(kind: JobKind, model: &str, failed: &[Failed]) -> String {
    let harness_of = |failed: &Failed| match failed {
        Failed::NotReady(harness, _) | Failed::Tried(harness, _) => harness.clone(),
    };
    let each = |all: &[Failed]| {
        all.iter()
            .map(|failed| match failed {
                Failed::NotReady(harness, why) => format!("{harness}: {why}"),
                Failed::Tried(_, why) => why.clone(),
            })
            .collect::<Vec<_>>()
            .join("; ")
    };
    match failed {
        [] => format!("{} has no harness to run {model} on", kind.name()),
        [Failed::NotReady(harness, why)] => format!("{} cannot run on {harness}: {why}", kind.name()),
        [Failed::Tried(_, why)] => why.clone(),
        [first, rest @ ..] if rest.iter().all(|failed| harness_of(failed) == harness_of(first)) => {
            format!("{} cannot run {model} on {} on any node that has it: {}", kind.name(), harness_of(first), each(failed))
        }
        all => format!("{} cannot run {model} on any harness that runs it: {}", kind.name(), each(all)),
    }
}

/// A job sent to a node and waited for. Dropped however the wait ends, it
/// forgets the wait; `armed` (sent, not answered) it also tells the node to
/// stop the job, so no harness runs on for nobody.
struct Waiting {
    asks: Arc<Asks>,
    outbox: crate::outbox::Outbox,
    node: NodeId,
    id: String,
    armed: bool,
    /// Whoever asked's view of where the try runs: cleared with it.
    track: Option<AskTrack>,
}

impl Drop for Waiting {
    fn drop(&mut self) {
        self.asks.forget(&self.id);
        if let Some(track) = &self.track {
            track.clear(&self.id);
        }
        if self.armed {
            eprintln!("pill-hub: system job {} is no longer waited for: node {} is told to stop it", self.id, self.node);
            self.outbox.send(&self.node, &HubFrame::CancelAsk(CancelAsk { id: self.id.clone(), keep_session: false }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pill_proto::wire::{Carries, HarnessState};
    use serde_json::json;

    /// Itm 01MACK59 M1: a pre-fix node's raw words for a resumed session
    /// that is gone end the warm session, read before the node's name joins
    /// them (a name with a passing word in it never vetoes them); a first
    /// turn, the node's own trouble, or a passing word in the words
    /// themselves never do.
    #[test]
    fn a_lost_resume_is_read_before_the_node_name() {
        let lost = "Claude exited unexpectedly (exit code 1): No conversation found with session ID: s-1";
        let said = |why: &str, node_trouble: bool| NotAnswered { why: why.to_owned(), node_trouble };
        let ended = unanswered(JobKind::Consult, "claude-code", "opus", "Unlocked MacBook", true, said(lost, false));
        assert_eq!(ended.why, WARM_SESSION_GONE);
        assert!(matches!(&ended.end, End::Final(why) if why == WARM_SESSION_GONE));
        for node in ["Blocked Build Box", "Connection Relay", "Timeout Lab"] {
            let ended = unanswered(JobKind::Consult, "claude-code", "opus", node, true, said(lost, false));
            assert!(matches!(&ended.end, End::Final(why) if why == WARM_SESSION_GONE), "{node}");
        }

        let first = unanswered(JobKind::Consult, "claude-code", "opus", "Unlocked MacBook", false, said(lost, false));
        assert!(matches!(first.end, End::Harness));
        assert_eq!(first.why, format!("claude-code (opus) on Unlocked MacBook: {lost}"));

        let trouble = unanswered(JobKind::Consult, "claude-code", "opus", "Unlocked MacBook", true, said(lost, true));
        assert!(matches!(&trouble.end, End::Gone(why) if why == lost));
        assert_ne!(trouble.why, WARM_SESSION_GONE);

        let passing = "No conversation found: connection reset";
        let kept = unanswered(JobKind::Consult, "claude-code", "opus", "Unlocked MacBook", true, said(passing, false));
        assert!(matches!(kept.end, End::Harness));
        assert_eq!(kept.why, format!("claude-code (opus) on Unlocked MacBook: {passing}"));

        // A node that says so itself, or pauses: as it is.
        for word in [WARM_SESSION_GONE, ASK_PAUSED] {
            let ended = unanswered(JobKind::Consult, "claude-code", "opus", "Unlocked MacBook", false, said(word, false));
            assert!(matches!(&ended.end, End::Final(why) if why == word));
        }
    }

    fn node(n: u8) -> NodeId {
        NodeId::parse(&format!("nod_01JD00000000000000000000{n:02}")).unwrap()
    }

    fn now_of(features: &[&str], installed: &[&str]) -> NodeNow {
        NodeNow {
            connected: true,
            features: features.iter().map(|f| (*f).to_owned()).collect(),
            carries: Carries { harnesses: installed.iter().map(|h| HarnessState { name: (*h).to_owned(), installed: true, version: None }).collect(), ..Carries::default() },
            ..NodeNow::default()
        }
    }

    fn harness(name: &str, rev: u64) -> pill_proto::rows::Harness {
        serde_json::from_value(json!({ "name": name, "version": "1", "rev": rev, "created_rev": rev })).unwrap()
    }

    fn model(name: &str, runs_in: &[&str], efforts: &[&str]) -> pill_proto::rows::Model {
        let names: Vec<_> = runs_in.iter().map(|h| json!({ "harness": h, "name": format!("{name}@{h}") })).collect();
        serde_json::from_value(json!({ "name": name, "names": { "harnesses": names }, "efforts": efforts, "state": { "state": "up" }, "rev": 1, "created_rev": 1 })).unwrap()
    }

    fn role(job: SystemJob, model: Option<&str>, harness: Option<&str>, effort: Option<&str>) -> pill_proto::rows::Role {
        serde_json::from_value(json!({
            "id": "rol_01ARZ3NDEKTSV4RRFFQ69G5FAV",
            "scope": { "kind": "workspace" },
            "name": job.as_str(),
            "built_in": job,
            "model": model,
            "harness": harness,
            "effort": effort,
            "rev": 1,
            "created_rev": 1,
        }))
        .unwrap()
    }

    fn account(name: &str, reach: serde_json::Value) -> Account {
        serde_json::from_value(json!({ "name": name, "kind": "key", "provider": "custom", "format": "chat", "address": "https://x", "credential": "k", "state": "ok", "reach": reach, "rev": 1, "created_rev": 1 })).unwrap()
    }

    fn open_work() -> Reaching {
        Reaching::work(pill_proto::ReachCtx { project: Some(pill_proto::ProjectId::parse("prj_01JD0000000000000000000021").unwrap()), ..Default::default() })
    }

    fn sealed() -> Reaching {
        Reaching::work(pill_proto::ReachCtx {
            project: Some(pill_proto::ProjectId::parse("prj_01JD0000000000000000000011").unwrap()),
            compartment: Some(pill_proto::CompartmentId::parse("cmp_01JD0000000000000000000012").unwrap()),
            sealed: true,
            ..Default::default()
        })
    }

    /// M7: a system job's answer that is Google's Terms of Service ban
    /// notice whole (a banned lease whose node's banner gate let it through)
    /// is the harness's failure, never kept as a title or summary, and it
    /// says the ban; so does the harness's error holding the notice's
    /// words. An answer that only quotes or explains the notice, the node's
    /// own trouble, and any other answer or error go as they are.
    #[test]
    fn a_tos_ban_notice_answer_is_no_answer_and_says_the_ban() {
        let notice = crate::grant_broker::tests::TOS_NOTICE_LIVE;
        for text in [
            notice.to_owned(),
            format!("\n  {notice}  \n"),
            "This service has been disabled in this account for violation of Terms of Service.".to_owned(),
            "THIS SERVICE HAS BEEN DISABLED IN THIS ACCOUNT FOR VIOLATION OF TERMS OF SERVICE.\r\n\r\nSubmit Appeal:  https://antigravity.google.com/appeal?hl=en".to_owned(),
        ] {
            let said = Ok(text.clone());
            assert_eq!(ban_said(&said), Some(text.as_str()), "{text:?}");
            assert_eq!(screened(said), Err(NotAnswered { why: TOS_NOTICE_ANSWER.to_owned(), node_trouble: false }), "{text:?}");
        }
        // The harness's error naming the ban says it; the answer is its
        // failure already.
        let error = format!("Antigravity ended the turn: {notice}");
        let said = Err(NotAnswered { why: error.clone(), node_trouble: false });
        assert_eq!(ban_said(&said), Some(error.as_str()));
        assert_eq!(screened(said.clone()), said);
        // The node's own trouble says nothing of the account.
        let said = Err(NotAnswered { why: error, node_trouble: true });
        assert_eq!(ban_said(&said), None);
        // Prose that quotes, explains or goes on past it, and any other
        // answer or error, go as they are.
        for text in [
            "Milo".to_owned(),
            "Fix Antigravity ToS ban notice in replay".to_owned(),
            format!("Antigravity said:\n{notice}"),
            format!("{notice}\nSwitched to another account."),
            "Submit Appeal: https://antigravity.google.com/appeal".to_owned(),
            "Account disabled for violation of Terms of Service: appeal filed".to_owned(),
        ] {
            let said = Ok(text.clone());
            assert_eq!(ban_said(&said), None, "{text:?}");
            assert_eq!(screened(said), Ok(text.clone()), "{text:?}");
        }
        let said = Err(NotAnswered { why: "429 Too Many Requests".into(), node_trouble: false });
        assert_eq!(ban_said(&said), None);
        assert_eq!(screened(said.clone()), said);
    }

    /// M7, through [`HarnessAsker::try_on`]: a job on a leased account whose
    /// answer is the ban notice whole tells the broker of the ban, in the
    /// notice's own words, before the answer is screened out (read after,
    /// the ban would be gone from it); and the try ends as the harness's
    /// failure, never with the notice as its answer.
    #[tokio::test]
    async fn a_try_answered_with_the_ban_notice_reports_it_and_then_screens_it_out() {
        use crate::grants::tests::{feedback_told, granted_on_lease, leased_answer, spoiled_out, Router, HOUR};
        let at = 1_800_000_000_000;
        let notice = crate::grant_broker::tests::TOS_NOTICE_LIVE;
        let dir = std::env::temp_dir().join(format!("pill-hub-asker-ban-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::ManualClock::at(at));
        let config = crate::Config::at(&dir);
        crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = crate::Hub::start(config, clock.clone()).await.unwrap();
        let router = Router::start(vec![leased_answer("ag-banned", "ya29.banned", at + HOUR), (200, json!({ "ok": true, "locked": true }))]).await;
        let grants = Arc::new(router.grants(None, None));
        let asker = HarnessAsker::new(hub.record.clone(), hub.nodes.clone(), grants.clone(), hub.tokens.clone(), hub.keys.clone(), clock, None);
        let n = node(1);
        let (line, mut lines) = hub.nodes.outbox().line();
        hub.nodes.outbox().put(&n, 1, line);
        let given = "gemini-4-neon-high";
        let grant = granted_on_lease(&grants, &n, TurnOf { model: Some(given), ..TurnOf::default() }, at).await;
        let ready = Ready { harness: "antigravity".into(), node: n.clone(), auth: TurnAuth::Account { grant: Some(grant) }, seat: None, given: given.into(), api_models: Vec::new() };
        let choice = Choice::named("antigravity", "gemini-4-neon", None);
        let name_of = |_: &NodeId| "Studio".to_owned();
        let extra = AskExtra::default();
        let answers = async {
            loop {
                let crate::outbox::Out::Frame(sent) = lines.recv().await.expect("the node's line stays open") else { continue };
                if let HubFrame::AskHarness(ask) = serde_json::from_str(&sent).unwrap() {
                    hub.nodes.asks().answered(&n, HarnessAnswer { id: ask.id, text: Some(notice.to_owned()), ..HarnessAnswer::default() });
                    return;
                }
            }
        };
        let tried = async { tokio::join!(asker.try_on(JobKind::Naming, &choice, "Name it.", "A thread", ready, &name_of, &extra), answers).0 };
        let tried = tokio::time::timeout(Duration::from_secs(20), tried).await.expect("the try ends");
        // Screened: the harness's failure, never the notice as an answer.
        let Err(Tried { why, end: End::Harness }) = tried else { panic!("the notice is no answer") };
        assert_eq!(why, format!("antigravity ({given}) on Studio: {TOS_NOTICE_ANSWER}"));
        // And reported first: the lease is let go, the broker told why.
        assert_eq!(spoiled_out(&grants, &n), Some(("ag-banned".to_owned(), "ya29.banned".to_owned(), true)));
        crate::grants::tests::told_at_least(&router, 1).await;
        let told = feedback_told(&router);
        assert_eq!((told.len(), told[0].body["account_id"].as_str(), told[0].body["reason"].as_str()), (1, Some("ag-banned"), Some(notice)));
        hub.stop().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn an_answer_reaches_its_waiter_only_from_its_own_node() {
        let asks = Asks::default();
        let rx = asks.wait("j1", &node(1), 7);
        // Another node's word for the same id is not taken.
        asks.answered(&node(2), HarnessAnswer { id: "j1".into(), text: Some("forged".into()), error: None, node_trouble: false, ..HarnessAnswer::default() });
        assert_eq!(asks.len(), 1);
        asks.answered(&node(1), HarnessAnswer { id: "j1".into(), text: Some(" Milo ".into()), error: None, node_trouble: false, ..HarnessAnswer::default() });
        assert_eq!(rx.await.unwrap(), Ok(" Milo ".into()));
        assert!(asks.is_empty());
        // An error, and an answer of nothing, each say why.
        let rx = asks.wait("j2", &node(1), 7);
        asks.answered(&node(1), HarnessAnswer { id: "j2".into(), text: None, error: Some("401 from the provider".into()), node_trouble: false, ..HarnessAnswer::default() });
        assert_eq!(rx.await.unwrap(), Err(NotAnswered { why: "401 from the provider".into(), node_trouble: false }));
        let rx = asks.wait("j3", &node(1), 7);
        asks.answered(&node(1), HarnessAnswer { id: "j3".into(), text: Some("  ".into()), error: None, node_trouble: false, ..HarnessAnswer::default() });
        assert!(rx.await.unwrap().unwrap_err().why.contains("no answer"));
        // The node's own trouble is told apart from the harness's error.
        let rx = asks.wait("j4", &node(1), 7);
        asks.answered(&node(1), HarnessAnswer { id: "j4".into(), error: Some("this machine's node is stopping".into()), node_trouble: true, ..HarnessAnswer::default() });
        assert_eq!(rx.await.unwrap(), Err(NotAnswered { why: "this machine's node is stopping".into(), node_trouble: true }));
    }

    #[tokio::test]
    async fn a_node_that_goes_away_fails_only_the_jobs_sent_on_that_connection() {
        let asks = Asks::default();
        let old = asks.wait("old", &node(1), 1);
        let new = asks.wait("new", &node(1), 2);
        let other = asks.wait("other", &node(2), 1);
        asks.connection_ended(&node(1), 1);
        assert!(old.await.is_err(), "told at once that no answer will come, never as the harness's own error");
        assert_eq!(asks.len(), 2, "the newer connection's job and the other node's still wait");
        asks.answered(&node(1), HarnessAnswer { id: "new".into(), text: Some("ok".into()), error: None, node_trouble: false, ..HarnessAnswer::default() });
        assert_eq!(new.await.unwrap(), Ok("ok".into()));
        asks.forget("other");
        assert!(other.await.is_err(), "forgotten: nobody answers");
        assert!(asks.is_empty());
    }

    fn pick(harness: &str, connected: &[(NodeId, NodeNow)]) -> Result<NodeId, String> {
        node_for(harness, connected, &NodeRows::default(), false, &|_, _| None, &|id| id.to_string(), &[])
    }

    #[test]
    fn the_node_is_one_that_runs_system_jobs_and_has_the_harness() {
        let why = pick("claude-code", &[]).unwrap_err();
        assert!(why.contains("no node is connected"), "{why}");
        let old = [(node(1), now_of(&[], &["claude-code"]))];
        let why = pick("claude-code", &old).unwrap_err();
        assert!(why.contains("update pill"), "{why}");
        let without = [(node(1), now_of(&[HARNESS_ASK], &["codex"]))];
        let why = pick("claude-code", &without).unwrap_err();
        assert!(why.contains("not installed"), "{why}");
        let both = [(node(1), now_of(&[], &["claude-code"])), (node(2), now_of(&[HARNESS_ASK], &["codex"])), (node(3), now_of(&[HARNESS_ASK], &["claude-code"]))];
        assert_eq!(pick("claude-code", &both), Ok(node(3)));
        assert_eq!(pick("Codex", &both), Ok(node(2)), "harness names as harness_id reads them");
    }

    fn node_row(n: u8, state: &str, sandbox: Option<&str>) -> pill_proto::Node {
        serde_json::from_value(json!({ "id": node(n), "name": format!("n{n}"), "public_key": "k", "state": state, "sandbox": sandbox, "rev": 1, "created_rev": 1 })).unwrap()
    }

    #[test]
    fn a_paused_off_withheld_or_sandbox_node_is_never_sent_a_job() {
        let all = |n: u8| (node(n), now_of(&[HARNESS_ASK], &["claude-code"]));
        let connected = [all(1), all(2), all(3), all(4), all(5)];
        let place: pill_proto::Place = serde_json::from_value(json!({
            "id": "plc_01JD0000000000000000000031", "name": "Studio", "where": "here", "at_once": 1, "when_full": { "then": "queue" }, "state": "off", "node": node(4), "rev": 1, "created_rev": 1,
        }))
        .unwrap();
        let rows = NodeRows { nodes: vec![node_row(1, "paused", None), node_row(2, "off", None), node_row(3, "running", Some("sbx_01JD0000000000000000000003")), node_row(4, "running", None)], places: vec![place], server: None };
        let name = |id: &NodeId| id.to_string();
        assert_eq!(node_for("claude-code", &connected, &rows, false, &|_, _| None, &name, &[]), Ok(node(5)), "the one that takes work");
        let why = node_for("claude-code", &connected[..4], &rows, false, &|_, _| None, &name, &[]).unwrap_err();
        assert!(why.contains("no connected node takes work"), "{why}");
        for said in ["(paused)", "(off)", "(a sandbox)", "(its place is switched off"] {
            assert!(why.contains(said), "{said} in {why}");
        }
        // The node's own word that it runs in a sandbox, row or not.
        let mut sandboxed = now_of(&[HARNESS_ASK], &["claude-code"]);
        sandboxed.sandbox = Some("e2b".into());
        assert!(node_for("claude-code", &[(node(6), sandboxed)], &NodeRows::default(), false, &|_, _| None, &name, &[]).unwrap_err().contains("a sandbox"));
    }

    /// An Agent-Managed server takes no system job and no consult, alone or
    /// beside a machine, and is never named: but the one reading its own
    /// thread's folder, and that only while it takes work.
    #[test]
    fn an_agent_managed_server_is_passed_over_unnamed_but_for_its_own_threads_folder() {
        let all = |n: u8| (node(n), now_of(&[HARNESS_ASK], &["claude-code"]));
        let server = |n: u8, state: &str| {
            let mut row = node_row(n, state, None);
            row.agent_managed = Some(
                serde_json::from_value(json!({
                    "integration_id": "hetzner-cloud", "integration_name": "Hetzner Cloud", "profile_id": "ipf_01M9A5T4XQ0S44Q5BAK8ENDVZC", "label": "Staging",
                    "owner_project": "prj_01JD0000000000000000000021", "created_at": 1,
                }))
                .unwrap(),
            );
            row
        };
        let name = |id: &NodeId| id.to_string();
        let pick = |connected: &[(NodeId, NodeNow)], rows: &NodeRows| node_for("claude-code", connected, rows, false, &|_, _| None, &name, &[]);
        let mut rows = NodeRows { nodes: vec![server(1, "running"), server(2, "paused"), node_row(3, "running", None), node_row(4, "paused", None)], ..NodeRows::default() };
        assert_eq!(pick(&[all(1), all(2), all(3)], &rows), Ok(node(3)), "the machine, though the server connected first");
        // Alone, it is as if nothing were connected.
        let why = pick(&[all(1)], &rows).unwrap_err();
        assert!(why.contains("no node is connected"), "{why}");
        // Beside machines that cannot run it, only those are named.
        for beside in [all(4), (node(3), now_of(&[], &["claude-code"])), (node(3), now_of(&[HARNESS_ASK], &["codex"]))] {
            let named = beside.0.to_string();
            let why = pick(&[all(1), all(2), beside], &rows).unwrap_err();
            assert!(why.contains(&named) && !why.contains(node(1).as_str()) && !why.contains(node(2).as_str()), "{why}");
        }
        // The one the job is for, and no other server.
        rows.server = Some(node(1));
        assert_eq!(pick(&[all(2), all(1)], &rows), Ok(node(1)));
        rows.server = Some(node(2));
        assert!(pick(&[all(1), all(2)], &rows).unwrap_err().contains("(paused)"), "its own rest still holds");
    }

    #[test]
    fn on_its_nodes_own_sign_in_a_node_signed_in_is_chosen_first() {
        let all = |n: u8| (node(n), now_of(&[HARNESS_ASK], &["claude-code"]));
        let connected = [all(1), all(2), all(3)];
        let signed = |id: &NodeId, _: &str| match id {
            id if *id == node(1) => Some(false),
            id if *id == node(3) => Some(true),
            _ => None,
        };
        let name = |id: &NodeId| id.to_string();
        assert_eq!(node_for("claude-code", &connected, &NodeRows::default(), true, &signed, &name, &[]), Ok(node(3)));
        let no_word = |id: &NodeId, _: &str| if *id == node(1) { Some(false) } else { None };
        assert_eq!(node_for("claude-code", &connected, &NodeRows::default(), true, &no_word, &name, &[]), Ok(node(2)), "not known before said not");
        assert_eq!(node_for("claude-code", &connected, &NodeRows::default(), false, &signed, &name, &[]), Ok(node(1)), "a grant or the gateway signs it in anywhere");
    }

    #[test]
    fn the_job_runs_on_the_members_harness_model_and_effort_verbatim() {
        let mut setting = JobSetting {
            harnesses: vec![harness("codex", 1), harness("claude-code", 2), harness("opencode", 3)],
            models: vec![model("claude-opus-5-5", &["claude-code", "opencode"], &["low", "medium", "high"])],
            ..JobSetting::default()
        };
        // Chosen through OpenCode, at an effort the catalog does not list:
        // that harness alone, that effort, as set.
        setting.roles = vec![role(SystemJob::Recall, Some("claude-opus-5-5"), Some("opencode"), Some("ultrathink"))];
        let choice = choice_for(SystemJob::Recall, &setting).unwrap();
        assert_eq!((choice.harness.as_str(), choice.model.as_str(), choice.effort.as_deref(), choice.effort_set), ("opencode", "claude-opus-5-5", Some("ultrathink"), true));
        assert_eq!(choice.candidates, ["opencode"], "the member's harness alone");
        // No harness named: every added harness that runs it, earliest first.
        setting.roles = vec![role(SystemJob::Titles, Some("claude-opus-5-5"), None, Some("max"))];
        let choice = choice_for(SystemJob::Titles, &setting).unwrap();
        assert_eq!(choice.harness, "claude-code");
        assert_eq!(choice.candidates, ["claude-code", "opencode"]);
        assert_eq!(choice.effort.as_deref(), Some("max"));
        // No effort set: the job's own default, not the member's.
        setting.roles = vec![role(SystemJob::Recall, Some("claude-opus-5-5"), Some("claude-code"), None)];
        let choice = choice_for(SystemJob::Recall, &setting).unwrap();
        assert_eq!((choice.effort.as_deref(), choice.effort_set), (Some("medium"), false));
        // A harness not added, or no harness that runs it: why, never a guess.
        setting.roles = vec![role(SystemJob::Recall, Some("claude-opus-5-5"), Some("pi"), None)];
        let why = choice_for(SystemJob::Recall, &setting).unwrap_err();
        assert!(why.starts_with("Memory cannot run on claude-opus-5-5") && why.contains("pi is not added"), "{why}");
        setting.roles = vec![role(SystemJob::Recall, Some("unheard-of"), None, None)];
        let why = choice_for(SystemJob::Recall, &setting).unwrap_err();
        assert!(why.contains("no harness added on this hub runs the model unheard-of"), "{why}");
        // Only offered, never added: not a candidate.
        let mut offered = harness("pi", 4);
        offered.state = pill_proto::rows::HarnessStatus::Available;
        setting.harnesses.push(offered);
        setting.models.push(model("pi-model", &["pi"], &[]));
        setting.roles = vec![role(SystemJob::Titles, Some("pi-model"), None, None)];
        assert!(choice_for(SystemJob::Titles, &setting).unwrap_err().contains("no harness added"));
    }

    /// Wave D2 follow-up (N1): a system job reads its role's fallbacks. Its
    /// own model first, then each fallback in order, in the harness it
    /// names, at its own effort (set: run as set), else the role's where
    /// that model lists it, else the job's. A fallback not up, or that no
    /// added harness runs, is passed over; the role's own model down goes
    /// last; no own model, the fallbacks alone.
    #[test]
    fn a_system_job_falls_back_on_its_roles_fallbacks_in_order_each_at_its_effort() {
        let fallback = |model: &str, harness: Option<&str>, effort: Option<&str>| pill_proto::rows::Fallback { model: model.into(), harness: harness.map(str::to_owned), effort: effort.map(str::to_owned), speed: None };
        let mut setting = JobSetting {
            harnesses: vec![harness("claude-code", 1), harness("codex", 2), harness("opencode", 3)],
            models: vec![
                model("claude-opus-5-5", &["claude-code"], &["low", "medium", "high"]),
                model("gpt-6-luna", &["codex", "opencode"], &["low", "medium", "high", "xhigh"]),
                model("claude-haiku-5-5", &["claude-code", "opencode"], &["low", "high"]),
                model("down-model", &["claude-code"], &[]),
                model("nowhere", &["pi"], &[]),
            ],
            ..JobSetting::default()
        };
        setting.models[3].state = pill_proto::rows::ModelState::Down { since: 1 };
        let summary = |choices: &[Choice]| choices.iter().map(|c| (c.model.clone(), c.candidates.clone(), c.effort.clone(), c.effort_set)).collect::<Vec<_>>();
        let s = |v: &str| v.to_owned();
        let mut naming = role(SystemJob::Titles, Some("claude-opus-5-5"), Some("claude-code"), Some("medium"));
        // None set: the role's own alone, as before.
        setting.roles = vec![naming.clone()];
        assert_eq!(choices_for(SystemJob::Titles, &setting).unwrap(), InTurn::of(vec![choice_for(SystemJob::Titles, &setting).unwrap()]));
        naming.fallbacks = vec![
            fallback("gpt-6-luna", Some("opencode"), Some("xhigh")),
            fallback("down-model", None, Some("high")),
            fallback("nowhere", None, None),
            fallback("claude-haiku-5-5", None, None),
        ];
        setting.roles = vec![naming.clone()];
        assert_eq!(
            summary(&choices_for(SystemJob::Titles, &setting).unwrap().choices),
            vec![
                (s("claude-opus-5-5"), vec![s("claude-code")], Some(s("medium")), true),
                (s("gpt-6-luna"), vec![s("opencode")], Some(s("xhigh")), true),
                // No effort of its own; the role's `medium` is not one it lists: Naming's `low`.
                (s("claude-haiku-5-5"), vec![s("claude-code"), s("opencode")], Some(s("low")), false),
            ],
            "own first; then each fallback that is up and runs, in its harness, at its effort"
        );
        // The role's effort, on a fallback that lists it: set, as the member's.
        naming.effort = Some("high".into());
        setting.roles = vec![naming.clone()];
        let turn = choices_for(SystemJob::Titles, &setting).unwrap();
        assert_eq!((turn.choices[2].effort.as_deref(), turn.choices[2].effort_set), (Some("high"), true));
        // Why the others were passed over is kept, to be said if none answers.
        assert_eq!(turn.passed.len(), 2, "{:?}", turn.passed);
        assert!(turn.passed[0] == "down-model is not up" && turn.passed[1].starts_with("nowhere: no harness added"), "{:?}", turn.passed);
        // Memory's own default effort where neither is set.
        let mut memory = role(SystemJob::Recall, Some("claude-opus-5-5"), None, None);
        memory.fallbacks = vec![fallback("gpt-6-luna", None, None)];
        setting.roles = vec![memory.clone()];
        let choices = choices_for(SystemJob::Recall, &setting).unwrap().choices;
        assert_eq!(summary(&choices)[1], (s("gpt-6-luna"), vec![s("codex"), s("opencode")], Some(s("medium")), false));
        // The role's own model down: its fallbacks first, it last.
        setting.models[0].state = pill_proto::rows::ModelState::Limited { until: None };
        let order: Vec<String> = choices_for(SystemJob::Recall, &setting).unwrap().choices.into_iter().map(|c| c.model).collect();
        assert_eq!(order, ["gpt-6-luna", "claude-opus-5-5"]);
        // No own model that can run: the fallbacks alone.
        memory.model = Some("unheard-of".into());
        setting.roles = vec![memory.clone()];
        let turn = choices_for(SystemJob::Recall, &setting).unwrap();
        let order: Vec<String> = turn.choices.into_iter().map(|c| c.model).collect();
        assert_eq!(order, ["gpt-6-luna"]);
        assert_eq!(turn.passed.len(), 1, "{:?}", turn.passed);
        assert!(turn.passed[0].starts_with("Memory cannot run on unheard-of"), "the own model's why is kept: {:?}", turn.passed);
        // Neither: the own model's why, and each fallback's.
        memory.fallbacks = vec![fallback("down-model", None, None), fallback("nowhere", None, None)];
        setting.roles = vec![memory];
        let why = choices_for(SystemJob::Recall, &setting).unwrap_err();
        assert!(why.starts_with("Memory cannot run on unheard-of") && why.contains("down-model is not up") && why.contains("nowhere: no harness added"), "{why}");
    }

    #[tokio::test]
    async fn a_wait_dropped_unanswered_forgets_and_stops_the_job_and_an_answered_one_only_forgets() {
        let asks = Arc::new(Asks::default());
        let _rx = asks.wait("j", &node(1), 1);
        let outbox = crate::outbox::Outbox::default();
        let (line, mut lines) = outbox.line();
        outbox.put(&node(1), 1, line);
        // Whoever asked follows the try while it runs, and no longer once
        // its wait is dropped.
        let track = AskTrack::default();
        track.set(node(1), "j".into());
        assert_eq!(track.running(), Some((node(1), "j".to_owned())));
        assert_eq!(track.clone(), track, "a clone is the same handle");
        assert_ne!(AskTrack::default(), track, "another handle is not");
        drop(Waiting { asks: asks.clone(), outbox: outbox.clone(), node: node(1), id: "j".into(), armed: true, track: Some(track.clone()) });
        assert_eq!(track.running(), None, "cleared with its wait");
        assert!(asks.is_empty(), "forgotten");
        let Ok(crate::outbox::Out::Frame(sent)) = lines.try_recv() else { panic!("the node is told") };
        let frame: HubFrame = serde_json::from_str(&sent).unwrap();
        assert_eq!(frame, HubFrame::CancelAsk(CancelAsk { id: "j".into(), keep_session: false }));
        let _rx = asks.wait("k", &node(1), 1);
        // A later try's track is never cleared by an earlier one's wait.
        track.set(node(1), "k2".into());
        drop(Waiting { asks: asks.clone(), outbox: outbox.clone(), node: node(1), id: "k".into(), armed: false, track: Some(track.clone()) });
        assert_eq!(track.running(), Some((node(1), "k2".to_owned())));
        assert!(asks.is_empty());
        assert!(lines.try_recv().is_err(), "an answered job is not stopped");
    }

    /// Detachable Ops Phase 2: an answer's warm session, and a paused
    /// turn's words, reach whoever follows the try, from its own node
    /// alone; a try that keeps its session may be paused, one that does not
    /// never.
    #[tokio::test]
    async fn an_answers_warm_session_and_a_paused_turns_words_reach_whoever_follows_it() {
        let asks = Asks::default();
        let track = AskTrack::default();
        let rx = asks.wait_tracked("w1", &node(1), 1, Some(track.clone()));
        asks.answered(&node(2), HarnessAnswer { id: "w1".into(), text: Some("forged".into()), session_id: Some("ws-x".into()), ..HarnessAnswer::default() });
        assert_eq!(track.session(), None, "another node's answer is nobody's");
        asks.answered(&node(1), HarnessAnswer { id: "w1".into(), text: Some("Milo".into()), session_id: Some("ws-1".into()), ..HarnessAnswer::default() });
        assert_eq!(rx.await.unwrap(), Ok("Milo".to_owned()));
        assert_eq!((track.session(), track.take_paused()), (Some((node(1), "ws-1".to_owned())), None));
        let rx = asks.wait_tracked("w2", &node(1), 1, Some(track.clone()));
        asks.answered(&node(1), HarnessAnswer { id: "w2".into(), error: Some(ASK_PAUSED.into()), session_id: Some("ws-1".into()), partial_text: Some("Half.".into()), ..HarnessAnswer::default() });
        assert_eq!(rx.await.unwrap().unwrap_err().why, ASK_PAUSED);
        assert_eq!(track.take_paused().as_deref(), Some("Half."));
        assert_eq!(track.take_paused(), None, "taken once");
        // Only a try that keeps its session may be paused.
        track.set(node(1), "w3".into());
        assert_eq!(track.running_warm(), None);
        track.keeps_session();
        assert_eq!(track.running_warm(), Some((node(1), "w3".to_owned())));
        track.clear("w3");
        assert_eq!(track.running_warm(), None);
    }

    /// A seat for a warm's tests: counted when let go.
    struct Seat(&'static str, Arc<std::sync::atomic::AtomicUsize>);

    impl Drop for Seat {
        fn drop(&mut self) {
            self.1.fetch_add(1, Ordering::SeqCst);
        }
    }

    fn warm_for(harness: &str, n: u8, required: Vec<Reaching>) -> WarmFor {
        WarmFor { harness: harness.into(), node: node(n), required, reach: SeatReach { eligible: vec!["Open Key".into()], ..SeatReach::default() }, project: None, role: None }
    }

    /// Wave 2A: a seat opened for a warm is taken once, by the cleanup of
    /// the very harness, node, reach and work it was opened for; any other
    /// opens its own. Never leaked: let go when its time is up (by its own
    /// timer, nobody asking), when a newer warm for the same job replaces
    /// it, and past the most kept.
    #[tokio::test(start_paused = true)]
    async fn a_warms_seat_is_taken_once_by_its_own_job_and_never_outlives_its_time() {
        let gone = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let seats: Arc<WarmSeats<Seat>> = Arc::new(WarmSeats::default());
        let now = tokio::time::Instant::now();
        let mine = warm_for("claude-code", 1, vec![open_work()]);
        WarmSeats::keep(&seats, mine.clone(), Seat("one", gone.clone()), now);
        assert!(seats.take(&warm_for("claude-code", 2, vec![open_work()]), now).is_none(), "another node");
        assert!(seats.take(&warm_for("codex", 1, vec![open_work()]), now).is_none(), "another harness");
        assert!(seats.take(&warm_for("claude-code", 1, vec![sealed()]), now).is_none(), "another reach: never a sealed job on an open one's seat");
        assert!(seats.take(&WarmFor { project: Some(ProjectId::parse("prj_01JD0000000000000000000002").unwrap()), ..mine.clone() }, now).is_none(), "another project's work");
        assert!(seats.take(&WarmFor { reach: SeatReach::default(), ..mine.clone() }, now).is_none(), "a reach narrowed since the warm: never its seat");
        let taken = seats.take(&mine, now).expect("its own job takes it");
        assert_eq!(taken.0, "one");
        assert!(seats.take(&mine, now).is_none(), "once");
        drop(taken);
        assert_eq!(gone.load(Ordering::SeqCst), 1);

        // Nobody asks: let go by its own timer once its time is up.
        WarmSeats::keep(&seats, mine.clone(), Seat("idle", gone.clone()), tokio::time::Instant::now());
        tokio::time::sleep(WARM_SEAT_FOR - Duration::from_secs(1)).await;
        assert_eq!(seats.len(tokio::time::Instant::now()), 1);
        assert_eq!(gone.load(Ordering::SeqCst), 1);
        tokio::time::sleep(Duration::from_secs(2)).await;
        tokio::task::yield_now().await;
        assert_eq!(gone.load(Ordering::SeqCst), 2, "let go with nobody asking");
        assert_eq!(seats.len(tokio::time::Instant::now()), 0);

        // A newer warm for the same job replaces it; past the most, the oldest goes.
        let now = tokio::time::Instant::now();
        WarmSeats::keep(&seats, mine.clone(), Seat("first", gone.clone()), now);
        WarmSeats::keep(&seats, mine.clone(), Seat("again", gone.clone()), now);
        assert_eq!(gone.load(Ordering::SeqCst), 3, "the replaced one is let go");
        for n in 2..=(WARM_SEATS_MOST as u8 + 1) {
            WarmSeats::keep(&seats, warm_for("claude-code", n, vec![open_work()]), Seat("more", gone.clone()), now);
        }
        assert_eq!(seats.len(now), WARM_SEATS_MOST);
        assert_eq!(gone.load(Ordering::SeqCst), 4, "the oldest past the most is let go");
        assert!(seats.take(&mine, now).is_none(), "it was the oldest");
        // A late take finds nothing, and lets go of whatever is late.
        assert!(seats.take(&warm_for("claude-code", 2, vec![open_work()]), now + WARM_SEAT_FOR).is_none());
        assert_eq!(seats.len(now + WARM_SEAT_FOR), 0);
        assert_eq!(gone.load(Ordering::SeqCst), 4 + WARM_SEATS_MOST);
    }

    #[test]
    fn a_harness_that_cannot_run_bare_is_never_tried_and_says_why() {
        let mut setting = JobSetting {
            harnesses: vec![harness("cursor", 1), harness("grok", 2), harness("claude-code", 3), harness("muse", 4)],
            models: vec![model("m", &["cursor", "grok", "claude-code"], &[]), model("tools-only", &["cursor", "muse"], &[])],
            ..JobSetting::default()
        };
        // Named by the member: refused at once, naming why.
        for named in ["cursor", "grok", "muse", "devin", "hermes", "fx", "acp.gemini"] {
            setting.roles = vec![role(SystemJob::Recall, Some("m"), Some(named), None)];
            let why = choice_for(SystemJob::Recall, &setting).unwrap_err();
            assert!(why.contains("cannot run system jobs") && why.contains("tools it cannot turn off"), "{named}: {why}");
        }
        // Not named: only the ones that run bare are candidates.
        setting.roles = vec![role(SystemJob::Recall, Some("m"), None, None)];
        assert_eq!(choice_for(SystemJob::Recall, &setting).unwrap().candidates, ["claude-code"]);
        // None that runs bare: said, with the ones refused.
        setting.roles = vec![role(SystemJob::Recall, Some("tools-only"), None, None)];
        let why = choice_for(SystemJob::Recall, &setting).unwrap_err();
        assert!(why.contains("cannot run system jobs") && why.contains("cursor") && why.contains("muse"), "{why}");
        for ok in ["claude-code", "codex", "opencode", "pi", "antigravity", "Claude Code", "agy"] {
            assert!(pill_proto::api::runs_bare(ok), "{ok}");
        }
    }

    /// A pairing saved before the record held built-in roles to the family
    /// rule (Antigravity named for Claude) is refused when the job runs, as
    /// the record now refuses it when saved; by its name, or by the id an
    /// account serves it as. Unknown models and Auto are as before.
    #[test]
    fn a_named_harness_never_runs_another_makers_model() {
        let mut setting = JobSetting {
            harnesses: vec![harness("antigravity", 1), harness("claude-code", 2), harness("opencode", 3)],
            models: vec![model("claude-sonnet-5-5", &[], &[]), model("house-large", &[], &[])],
            ..JobSetting::default()
        };
        let served: Account = serde_json::from_value(json!({
            "name": "router", "kind": "key", "provider": "custom", "format": "chat", "address": "https://x", "credential": "k",
            "models": { "house-large": "anthropic/claude-opus-5.5" }, "state": "ok", "rev": 1, "created_rev": 1,
        }))
        .unwrap();
        setting.accounts = vec![served];
        for model in ["claude-sonnet-5-5", "house-large"] {
            setting.roles = vec![role(SystemJob::Recall, Some(model), Some("antigravity"), None)];
            let why = choice_for(SystemJob::Recall, &setting).unwrap_err();
            assert!(why.starts_with(&format!("Memory cannot run on {model}")) && why.contains("does not run the model"), "{why}");
            for ok in ["claude-code", "opencode"] {
                setting.roles = vec![role(SystemJob::Titles, Some(model), Some(ok), None)];
                assert_eq!(choice_for(SystemJob::Titles, &setting).unwrap().candidates, [ok], "{model} in {ok}");
            }
        }
        // A model the record does not know: as named.
        setting.roles = vec![role(SystemJob::Recall, Some("unheard-of"), Some("antigravity"), None)];
        assert_eq!(choice_for(SystemJob::Recall, &setting).unwrap().candidates, ["antigravity"]);
        // The harness's own name for a model wins.
        setting.models.push(model("claude-for-agy", &["antigravity"], &[]));
        setting.roles = vec![role(SystemJob::Recall, Some("claude-for-agy"), Some("antigravity"), None)];
        assert_eq!(choice_for(SystemJob::Recall, &setting).unwrap().candidates, ["antigravity"]);
    }

    /// P0-C: a catalog model with no harness-specific names (every standard
    /// Claude, GPT and Gemini row) and no harness named was refused as run
    /// by none ("Naming cannot run on claude-haiku-5-5: no harness added on
    /// this hub runs the model"). It runs in every added harness its family
    /// may run in, its maker's own first.
    #[test]
    fn a_catalog_model_with_no_harness_names_runs_in_its_makers_harness_first() {
        let all = |extra: &[(&str, u64)]| {
            let mut harnesses = vec![harness("pi", 1), harness("opencode", 2)];
            harnesses.extend(extra.iter().map(|(name, rev)| harness(name, *rev)));
            harnesses
        };
        let mut setting = JobSetting {
            // The maker's harnesses added last: their preference is not the order added.
            harnesses: all(&[("antigravity", 3), ("codex", 4), ("claude-code", 5)]),
            models: vec![model("claude-haiku-5-5", &[], &["low"]), model("gpt-6-luna", &[], &[]), model("gemini-4-neon", &[], &[])],
            ..JobSetting::default()
        };
        let of = |model: &str, setting: &JobSetting| harnesses_for(model, None, None, setting);
        assert_eq!(of("claude-haiku-5-5", &setting).unwrap(), ["claude-code", "pi", "opencode"]);
        assert_eq!(of("gpt-6-luna", &setting).unwrap(), ["codex", "pi", "opencode"]);
        assert_eq!(of("gemini-4-neon", &setting).unwrap(), ["antigravity", "pi", "opencode"]);
        assert_eq!(harness_for("claude-haiku-5-5", None, &setting).unwrap(), "claude-code");
        // Naming, as the live hub runs it, with no harness named.
        setting.roles = vec![role(SystemJob::Titles, Some("claude-haiku-5-5"), None, None)];
        let choice = choice_for(SystemJob::Titles, &setting).unwrap();
        assert_eq!((choice.harness.as_str(), choice.candidates.as_slice()), ("claude-code", &["claude-code".to_owned(), "pi".to_owned(), "opencode".to_owned()][..]));

        // The maker's harness not added (or only offered): the harnesses of every maker's.
        setting.harnesses = all(&[("antigravity", 3), ("codex", 4)]);
        assert_eq!(of("claude-haiku-5-5", &setting).unwrap(), ["pi", "opencode"]);
        let mut offered = harness("claude-code", 5);
        offered.state = pill_proto::rows::HarnessStatus::Available;
        setting.harnesses.push(offered);
        assert_eq!(of("claude-haiku-5-5", &setting).unwrap(), ["pi", "opencode"]);
        assert_eq!(of("gpt-6-luna", &setting).unwrap(), ["codex", "pi", "opencode"]);

        // A harness's own name for the model is the member's word, and wins.
        setting.harnesses = all(&[("claude-code", 3)]);
        setting.models[0] = model("claude-haiku-5-5", &["opencode"], &[]);
        assert_eq!(of("claude-haiku-5-5", &setting).unwrap(), ["opencode"]);
        setting.models[0] = model("claude-haiku-5-5", &["opencode", "claude-code"], &[]);
        assert_eq!(of("claude-haiku-5-5", &setting).unwrap(), ["claude-code", "opencode"], "its maker's own first among the named");

        // Only other makers' harnesses added: said, never a guess.
        setting.harnesses = vec![harness("codex", 1), harness("antigravity", 2)];
        setting.models[0] = model("claude-haiku-5-5", &[], &[]);
        let why = of("claude-haiku-5-5", &setting).unwrap_err();
        assert!(why.contains("no harness added on this hub runs the model claude-haiku-5-5"), "{why}");
        setting.roles = vec![role(SystemJob::Titles, Some("claude-haiku-5-5"), None, None)];
        let why = choice_for(SystemJob::Titles, &setting).unwrap_err();
        assert!(why.starts_with("Naming cannot run on claude-haiku-5-5: no harness added"), "{why}");

        // A model the record has no row for: by the family its name says.
        setting.harnesses = all(&[("antigravity", 3), ("codex", 4), ("claude-code", 5)]);
        setting.models.clear();
        assert_eq!(of("claude-haiku-5-5", &setting).unwrap(), ["claude-code", "pi", "opencode"]);
        assert_eq!(of("gpt-6-sol", &setting).unwrap(), ["codex", "pi", "opencode"]);
        assert_eq!(of("gemini-4-neon", &setting).unwrap(), ["antigravity", "pi", "opencode"]);
        setting.harnesses = all(&[("codex", 3)]);
        assert_eq!(of("claude-haiku-5-5", &setting).unwrap(), ["pi", "opencode"]);
        // ...and a name of no maker's family, no row: no harness is guessed.
        assert!(of("unheard-of", &setting).unwrap_err().contains("no harness added on this hub runs the model unheard-of"));
    }

    /// An API provider for a harness: a key account speaking `format`
    /// (`messages`, `responses`), serving `models` (each by its name there).
    fn provider(name: &str, format: &str, models: &[(&str, &str)]) -> Account {
        let models: serde_json::Map<String, serde_json::Value> = models.iter().map(|(m, id)| ((*m).to_owned(), json!(id))).collect();
        serde_json::from_value(json!({ "name": name, "kind": "key", "provider": "custom", "format": format, "address": "https://x", "credential": "k", "models": models, "state": "ok", "rev": 1, "created_rev": 1 })).unwrap()
    }

    /// A workspace whose harnesses run on the API providers given, and its
    /// default model where one is given.
    fn workspace(on: &[(&str, &str)], default: Option<(&str, &str)>) -> Workspace {
        let harnesses: serde_json::Map<String, serde_json::Value> = on.iter().map(|(h, p)| ((*h).to_owned(), json!({ "mode": "api", "provider": p }))).collect();
        let default = default.map(|(model, harness)| json!({ "model": model, "harness": harness }));
        serde_json::from_value(json!({ "name": "W", "rev": 1, "created_rev": 1, "routing": { "harnesses": harnesses }, "default_model": default })).unwrap()
    }

    /// P0-C audit P2-1: with no harness named, a harness on an API provider
    /// that does not serve the model is never a candidate (the gateway would
    /// send its turn there alone), as the record holds it (`could_run`'s
    /// `on_other_provider`); one on a provider that serves it comes after
    /// the maker's own harness and ahead of the rest. A harness on a sign-in,
    /// or none, is kept.
    #[test]
    fn a_harness_on_an_api_provider_that_does_not_serve_the_model_is_never_a_candidate() {
        let claude = provider("router-claude", "messages", &[("claude-haiku-5-5", "claude-haiku-5-5")]);
        let openai = provider("router-openai", "responses", &[("gpt-6-luna", "gpt-6-luna")]);
        let mut setting = JobSetting {
            harnesses: vec![harness("pi", 1), harness("opencode", 2), harness("claude-code", 3)],
            models: vec![model("claude-haiku-5-5", &[], &[])],
            accounts: vec![claude, openai],
            workspace: Some(workspace(&[("claude-code", "router-claude"), ("pi", "router-openai"), ("opencode", "router-openai")], None)),
            ..JobSetting::default()
        };
        let of = |model: &str, setting: &JobSetting| harnesses_for(model, None, None, setting);
        // (a) Pi and OpenCode on a provider that does not serve it: Claude Code alone.
        assert_eq!(of("claude-haiku-5-5", &setting).unwrap(), ["claude-code"]);
        setting.roles = vec![role(SystemJob::Titles, Some("claude-haiku-5-5"), None, None)];
        assert_eq!(choice_for(SystemJob::Titles, &setting).unwrap().candidates, ["claude-code"]);
        // ...the same with Claude Code on its sign-in (no provider chosen).
        setting.workspace = Some(workspace(&[("pi", "router-openai"), ("opencode", "router-openai")], None));
        assert_eq!(of("claude-haiku-5-5", &setting).unwrap(), ["claude-code"]);
        // Pi on a provider that serves it: after the maker's own, ahead of the rest.
        setting.workspace = Some(workspace(&[("pi", "router-claude")], None));
        assert_eq!(of("claude-haiku-5-5", &setting).unwrap(), ["claude-code", "pi", "opencode"], "OpenCode on no provider is kept, last");
        setting.workspace = Some(workspace(&[("pi", "router-openai"), ("opencode", "router-claude")], None));
        assert_eq!(of("claude-haiku-5-5", &setting).unwrap(), ["claude-code", "opencode"]);
        // Served as the row says (its `accounts`), not only by the provider's `models`.
        setting.models[0].accounts = vec!["router-openai".into()];
        assert_eq!(of("claude-haiku-5-5", &setting).unwrap(), ["claude-code", "pi", "opencode"]);
        setting.models[0].accounts.clear();
        // Every harness that runs it on a provider that does not serve it: said.
        setting.harnesses = vec![harness("pi", 1), harness("opencode", 2)];
        setting.workspace = Some(workspace(&[("pi", "router-openai"), ("opencode", "router-openai")], None));
        let why = of("claude-haiku-5-5", &setting).unwrap_err();
        assert!(why.contains("no harness added on this hub runs the model claude-haiku-5-5"), "{why}");
        // No row in the record: served as the provider's `models` name it.
        setting.models.clear();
        setting.harnesses = vec![harness("pi", 1), harness("opencode", 2), harness("claude-code", 3)];
        setting.workspace = Some(workspace(&[("pi", "router-openai"), ("opencode", "router-claude")], None));
        assert_eq!(of("claude-haiku-5-5", &setting).unwrap(), ["claude-code", "opencode"]);
        setting.workspace = Some(workspace(&[("pi", "router-openai"), ("opencode", "router-openai")], None));
        assert_eq!(of("claude-haiku-5-5", &setting).unwrap(), ["claude-code"]);
    }

    /// (b) A model of no maker's family (a router's own, GLM) runs in any
    /// harness by what it is: the one on an API provider that serves it
    /// first, a harness on a sign-in or none after, and never one on a
    /// provider that does not serve it.
    #[test]
    fn a_model_of_no_makers_family_runs_first_on_the_provider_that_serves_it() {
        let glm = provider("router-glm", "responses", &[("glm-5", "z-ai/glm-5")]);
        let openai = provider("router-openai", "responses", &[("gpt-6-luna", "gpt-6-luna")]);
        let mut setting = JobSetting {
            harnesses: vec![harness("opencode", 1), harness("claude-code", 2), harness("pi", 3)],
            models: vec![model("glm-5", &[], &[])],
            accounts: vec![glm, openai],
            workspace: Some(workspace(&[("opencode", "router-openai"), ("pi", "router-glm")], None)),
            ..JobSetting::default()
        };
        assert_eq!(pill_proto::api::family_of(&setting.models[0], &setting.accounts), None, "of no maker's family");
        let of = |setting: &JobSetting| harnesses_for("glm-5", None, None, setting);
        assert_eq!(of(&setting).unwrap(), ["pi", "claude-code"], "serving first; a sign-in kept; non-serving dropped");
        // Both on a provider that serves it: earliest added first, the sign-in last.
        setting.workspace = Some(workspace(&[("opencode", "router-glm"), ("pi", "router-glm")], None));
        assert_eq!(of(&setting).unwrap(), ["opencode", "pi", "claude-code"]);
        // Neither: only the harness on its sign-in.
        setting.workspace = Some(workspace(&[("opencode", "router-openai"), ("pi", "router-openai")], None));
        assert_eq!(of(&setting).unwrap(), ["claude-code"]);
    }

    /// A harness on an API provider that serves the model but is switched
    /// off is tried after every other, its maker's own too: its turn would
    /// only be refused. It stays a candidate, so that refusal is said where
    /// no other harness runs the model; one on a provider that does not
    /// serve it is dropped as ever, on or off.
    #[test]
    fn a_harness_on_a_provider_switched_off_is_tried_last() {
        let off = |mut account: Account| {
            account.state = pill_proto::rows::AccountState::Off;
            account
        };
        let glm = provider("router-glm", "responses", &[("glm-5", "z-ai/glm-5")]);
        let openai = provider("router-openai", "responses", &[("gpt-6-luna", "gpt-6-luna")]);
        let mut setting = JobSetting {
            harnesses: vec![harness("pi", 1), harness("claude-code", 2)],
            models: vec![model("glm-5", &[], &[])],
            accounts: vec![off(glm.clone()), openai.clone()],
            workspace: Some(workspace(&[("pi", "router-glm")], None)),
            ..JobSetting::default()
        };
        let of = |model: &str, setting: &JobSetting| harnesses_for(model, None, None, setting);
        assert_eq!(of("glm-5", &setting).unwrap(), ["claude-code", "pi"], "its own sign-in first");
        setting.harnesses = vec![harness("pi", 1)];
        assert_eq!(of("glm-5", &setting).unwrap(), ["pi"], "alone: kept, its refusal said");
        setting.workspace = Some(workspace(&[("pi", "router-openai")], None));
        setting.accounts = vec![glm, off(openai)];
        assert!(of("glm-5", &setting).is_err(), "off and not serving it: dropped");

        // The maker's own harness on a provider switched off, after one on a
        // provider that is on.
        let claude = |name: &str| provider(name, "messages", &[("claude-haiku-5-5", "claude-haiku-5-5")]);
        setting.models = vec![model("claude-haiku-5-5", &["claude-code", "opencode"], &[])];
        setting.harnesses = vec![harness("claude-code", 1), harness("opencode", 2)];
        setting.accounts = vec![claude("router-a"), claude("router-b")];
        setting.workspace = Some(workspace(&[("claude-code", "router-a"), ("opencode", "router-b")], None));
        assert_eq!(of("claude-haiku-5-5", &setting).unwrap(), ["claude-code", "opencode"], "both on: its maker's first");
        setting.accounts = vec![off(claude("router-a")), claude("router-b")];
        assert_eq!(of("claude-haiku-5-5", &setting).unwrap(), ["opencode", "claude-code"]);
    }

    /// A workspace with every harness given on pill-router or its own
    /// account, and a pill-router routing these models (id, wires).
    fn on_pill_router(modes: &[(&str, &str)], routed: &[(&str, &[&str])]) -> Workspace {
        let harnesses: serde_json::Map<String, serde_json::Value> = modes.iter().map(|(h, mode)| ((*h).to_owned(), json!({ "mode": mode }))).collect();
        let models: serde_json::Map<String, serde_json::Value> = routed.iter().map(|(id, wires)| ((*id).to_owned(), json!({ "id": id, "wires": wires }))).collect();
        serde_json::from_value(json!({ "name": "W", "rev": 1, "created_rev": 1, "routing": { "harnesses": harnesses }, "pill_router": { "url": "http://127.0.0.1:8317", "models": models } })).unwrap()
    }

    /// Antigravity on pill-router runs a model the grant broker leases it
    /// whatever maker's (`api::pill_router_grants`), as the record's
    /// `could_run` has it; on its own account it is held to its family as
    /// before; a model pill-router serves it over HTTP alone (none leased)
    /// it never runs there; and every other harness keeps its family gate.
    #[test]
    fn harnesses_for_lifts_the_family_gate_for_antigravity_on_a_pill_router_grant() {
        let all_on = [("antigravity", "pill_router"), ("claude-code", "pill_router"), ("codex", "pill_router"), ("opencode", "pill_router")];
        let routed: &[(&str, &[&str])] = &[("claude-sonnet-4-6", &["antigravity_grant"]), ("gpt-oss-120b-medium", &["antigravity_grant"]), ("glm-5", &["openai_chat"]), ("gpt-6-sol", &["openai_responses"])];
        let mut setting = JobSetting {
            harnesses: vec![harness("antigravity", 1), harness("claude-code", 2), harness("codex", 3), harness("opencode", 4)],
            models: ["claude-sonnet-4-6", "gpt-oss-120b-medium", "glm-5", "gpt-6-sol"].iter().map(|m| model(m, &[], &[])).collect(),
            workspace: Some(on_pill_router(&all_on, routed)),
            ..JobSetting::default()
        };
        let of = |model: &str, named: Option<&str>, setting: &JobSetting| harnesses_for(model, named, None, setting);
        // Leased Claude: Antigravity's on pill-router; never Codex's.
        assert_eq!(of("claude-sonnet-4-6", Some("antigravity"), &setting).unwrap(), ["antigravity"]);
        let leased = of("claude-sonnet-4-6", None, &setting).unwrap();
        assert!(leased.contains(&"antigravity".to_owned()) && !leased.contains(&"codex".to_owned()), "{leased:?}");
        assert!(of("claude-sonnet-4-6", Some("codex"), &setting).is_err(), "Codex keeps its family gate");
        assert!(of("gpt-oss-120b-medium", None, &setting).unwrap().contains(&"antigravity".to_owned()));
        // HTTP alone, nothing leased: never Antigravity's on pill-router.
        assert_eq!(of("glm-5", None, &setting).unwrap(), ["opencode"]);
        assert_eq!(of("gpt-6-sol", None, &setting).unwrap(), ["codex", "opencode"]);
        // Antigravity on its own account: held to its family as before.
        let native = [("antigravity", "account"), ("claude-code", "account"), ("codex", "pill_router"), ("opencode", "pill_router")];
        setting.workspace = Some(on_pill_router(&native, routed));
        assert!(of("claude-sonnet-4-6", Some("antigravity"), &setting).is_err());
        assert_eq!(of("claude-sonnet-4-6", None, &setting).unwrap(), ["claude-code"]);
    }

    /// Muse Code is weighed for another maker's model where its source gives
    /// it that ([`pill_proto::api::source_grants`]), with a row in the record
    /// or none, and held to Meta's on its own account. It runs no system job
    /// itself (`runs_bare`), so it is refused as that, not as a model it
    /// does not run.
    #[test]
    fn harnesses_for_weighs_muse_code_for_what_its_source_gives_it() {
        let responses: &[&str] = &["openai_responses"];
        let mut on_router = on_pill_router(&[("muse", "pill_router")], &[("gpt-6-sol", responses), ("glm-5", responses)]);
        for m in on_router.pill_router.as_mut().unwrap().models.values_mut() {
            m.harnesses = vec![if m.id == "gpt-6-sol" { "muse".into() } else { "opencode".into() }];
        }
        let mut setting = JobSetting { harnesses: vec![harness("muse", 1)], models: vec![model("gpt-6-sol", &[], &[]), model("glm-5", &[], &[])], workspace: Some(on_router), ..JobSetting::default() };
        let why = |model: &str, setting: &JobSetting| harnesses_for(model, None, None, setting).unwrap_err();
        let (weighed, none) = ("cannot run system jobs", "no harness added on this hub runs the model");
        for rows in [setting.models.clone(), Vec::new()] {
            setting.models = rows;
            assert!(why("gpt-6-sol", &setting).contains(weighed), "{}", why("gpt-6-sol", &setting));
            assert!(why("glm-5", &setting).contains(none), "not named for it: {}", why("glm-5", &setting));
        }
        // On an API provider: what it serves, whatever maker's.
        setting.accounts = vec![provider("router", "responses", &[("claude-opus-5-5", "")])];
        setting.workspace = Some(workspace(&[("muse", "router")], None));
        assert!(why("claude-opus-5-5", &setting).contains(weighed), "{}", why("claude-opus-5-5", &setting));
        assert!(why("gpt-6-sol", &setting).contains(none), "one it does not serve");
        // Its own account: Meta's alone.
        setting.workspace = Some(on_pill_router(&[("muse", "account")], &[("gpt-6-sol", responses)]));
        assert!(why("gpt-6-sol", &setting).contains(none));
    }

    /// The owner's report at the hub: Muse Code on its own sign-in at the hub,
    /// pill-router connected, is never given a job on a model only
    /// pill-router routes (pill-router's own rows, and one it carries that no
    /// account serves); OpenCode and Pi on pill-router are. Its own models
    /// stay its. The same for Claude Code, Codex, Antigravity and OpenCode on
    /// theirs.
    #[test]
    fn harnesses_for_keeps_a_harness_on_its_hub_sign_in_to_what_that_sign_in_serves() {
        const ROUTED: [&str; 7] = ["deepseek-v4.1-flash", "ergo-abliterated", "fable", "glm-5.3", "kimi-k3", "surplus-muse-spark-1.3-contributor", "glm-carried"];
        let sign_in = |name: &str, provider: &str, own: &str| -> Account {
            serde_json::from_value(json!({
                "name": name, "kind": "sign_in", "provider": provider, "format": "responses", "address": "https://x", "credential": "sign-ins/x", "state": "ok",
                "models": { own: "" },
                "catalog": {
                    "models": { own: { "id": own, "source": "discovered", "enabled": true, "caps": { "supports_tools": true, "supports_reasoning": true, "supports_vision": false } } },
                    "discovery": { "at": 1, "ok": true, "found": 1 }
                },
                "rev": 1, "created_rev": 1,
            }))
            .unwrap()
        };
        let row = |name: &str, accounts: &[&str], from_pill_router: bool| -> pill_proto::rows::Model {
            serde_json::from_value(json!({ "name": name, "accounts": accounts, "from_pill_router": from_pill_router, "state": { "state": "up" }, "rev": 1, "created_rev": 1 })).unwrap()
        };
        let wires: &[&str] = &["openai_chat", "openai_responses", "anthropic"];
        let routed: Vec<(&str, &[&str])> = ROUTED.iter().map(|id| (*id, wires)).collect();
        for (harness, provider, own) in [("muse", "muse", "muse-spark-1.3"), ("claude-code", "claude", "claude-opus-5-5"), ("codex", "codex", "gpt-6-sol"), ("antigravity", "google-antigravity", "gemini-4-neon"), ("opencode", "opencode", "opencode-zen-1")] {
            let others: Vec<&str> = ["opencode", "pi"].into_iter().filter(|h| *h != harness).collect();
            let mut modes = vec![(harness, "account")];
            modes.extend(others.iter().map(|h| (*h, "pill_router")));
            let mut harnesses = vec![harness_row(harness, 1)];
            harnesses.extend(others.iter().enumerate().map(|(n, h)| harness_row(h, n as u64 + 2)));
            let mut models = vec![row(own, &[provider], false)];
            models.extend(ROUTED.iter().map(|m| row(m, &[], *m != "glm-carried")));
            let setting = JobSetting { harnesses, models, accounts: vec![sign_in(provider, provider, own)], workspace: Some(on_pill_router(&modes, &routed)), ..JobSetting::default() };
            let pill_router = setting.workspace.as_ref().and_then(|w| w.pill_router.as_ref());
            let routing = &setting.workspace.as_ref().unwrap().routing;
            assert_eq!(harness_auth(harness, routing, &setting.accounts), EffectiveAuth::Account { account: Some(provider.to_owned()) }, "{harness}");
            let own_row = setting.models.iter().find(|m| m.name == own).unwrap();
            assert!(!pill_proto::api::off_own_sign_in(harness, own_row, routing, &setting.accounts, pill_router), "{harness} keeps its own {own}");
            // Muse Code runs no system job bare (it keeps tools it cannot turn off): the rest are given their own.
            if harness != "muse" {
                assert_eq!(harnesses_for(own, None, None, &setting).unwrap(), [harness], "{harness} runs its own {own}");
            }
            for model in ROUTED {
                let row = setting.models.iter().find(|m| m.name == model).unwrap();
                assert!(pill_proto::api::off_own_sign_in(harness, row, routing, &setting.accounts, pill_router), "{harness}: {model}");
                let ran = harnesses_for(model, None, None, &setting).unwrap();
                assert!(!ran.iter().any(|h| h == harness), "{harness} given {model}: {ran:?}");
                assert!(ran.iter().any(|h| h == "pi"), "{harness}: Pi on pill-router runs {model}: {ran:?}");
                assert!(harnesses_for(model, Some(harness), None, &setting).is_err(), "{harness} named for {model}");
            }
        }
    }

    fn harness_row(name: &str, rev: u64) -> pill_proto::rows::Harness {
        harness(name, rev)
    }

    /// P2-1: with pill-router switched off (or gone), a harness on it is kept
    /// among the candidates, so its turn is refused in pill-router's own
    /// words ("pill-router is switched off: turn it on in Settings →
    /// Harnesses"), never as one no harness runs. While it is on, one it does
    /// not serve the model to is dropped as before.
    #[test]
    fn harnesses_for_keeps_a_harness_on_a_switched_off_pill_router_so_its_refusal_is_said() {
        let routed: &[(&str, &[&str])] = &[("gpt-6-sol", &["openai_responses"])];
        let mut setting = JobSetting {
            harnesses: vec![harness("codex", 1)],
            models: vec![model("gpt-6-sol", &[], &[]), model("claude-haiku-5-5", &[], &[])],
            workspace: Some(on_pill_router(&[("codex", "pill_router")], routed)),
            ..JobSetting::default()
        };
        assert_eq!(harnesses_for("gpt-6-sol", None, None, &setting).unwrap(), ["codex"]);
        // On, but not serving it: dropped, as the record's `could_run` has it.
        setting.models.push(model("gpt-6-luna", &[], &[]));
        assert!(harnesses_for("gpt-6-luna", None, None, &setting).unwrap_err().contains("no harness added on this hub runs the model gpt-6-luna"));
        // Switched off: kept, so the grant says why.
        setting.workspace.as_mut().unwrap().pill_router.as_mut().unwrap().enabled = false;
        assert_eq!(harnesses_for("gpt-6-luna", None, None, &setting).unwrap(), ["codex"]);
        assert_eq!(harnesses_for("gpt-6-sol", None, None, &setting).unwrap(), ["codex"]);
        let pill_router = setting.workspace.as_ref().unwrap().pill_router.as_ref();
        assert_eq!(pill_proto::api::pill_router_refusal(pill_router).as_deref(), Some("pill-router is switched off: turn it on in Settings → Harnesses"));
        // Disconnected: kept too.
        setting.workspace.as_mut().unwrap().pill_router = None;
        assert_eq!(harnesses_for("gpt-6-luna", None, None, &setting).unwrap(), ["codex"]);
    }

    /// Audit M1: the family read from the id an account serves the model as
    /// (`house-large` as `anthropic/claude-opus-5.5`) puts it in Claude's
    /// harness first and never in another maker's.
    #[test]
    fn a_family_read_from_a_served_id_puts_the_model_in_its_makers_harness_first() {
        let router: Account = serde_json::from_value(json!({
            "name": "router", "kind": "key", "provider": "custom", "format": "chat", "address": "https://x", "credential": "k",
            "models": { "house-large": "anthropic/claude-opus-5.5" }, "state": "ok", "rev": 1, "created_rev": 1,
        }))
        .unwrap();
        let setting = JobSetting {
            harnesses: vec![harness("antigravity", 1), harness("pi", 2), harness("codex", 3), harness("opencode", 4), harness("claude-code", 5)],
            models: vec![model("house-large", &[], &[])],
            accounts: vec![router],
            ..JobSetting::default()
        };
        assert_eq!(pill_proto::api::family_of(&setting.models[0], &setting.accounts), Some("claude"));
        assert_eq!(harnesses_for("house-large", None, None, &setting).unwrap(), ["claude-code", "pi", "opencode"]);
    }

    /// Audit M2: Auto's own pick (`first`) and the workspace default's
    /// harness stay ahead of the maker-first order.
    #[test]
    fn autos_pick_and_the_default_models_harness_stay_ahead_of_the_makers_harness() {
        let mut setting = JobSetting {
            harnesses: vec![harness("pi", 1), harness("opencode", 2), harness("claude-code", 3)],
            models: vec![model("claude-haiku-5-5", &[], &[])],
            ..JobSetting::default()
        };
        assert_eq!(harnesses_for("claude-haiku-5-5", None, Some("opencode"), &setting).unwrap(), ["opencode", "claude-code", "pi"]);
        setting.workspace = Some(workspace(&[], Some(("claude-haiku-5-5", "pi"))));
        assert_eq!(harnesses_for("claude-haiku-5-5", None, None, &setting).unwrap(), ["pi", "claude-code", "opencode"]);
        assert_eq!(harnesses_for("claude-haiku-5-5", None, Some("opencode"), &setting).unwrap(), ["opencode", "pi", "claude-code"]);
        // The default's harness only where it is this model's.
        assert_eq!(harnesses_for("claude-opus-5-5", None, None, &setting).unwrap(), ["claude-code", "pi", "opencode"]);
    }

    /// Review 1 P2-5: a harness that turned a model off for itself is never
    /// tried for a system job, neither as Auto's pick (`first`) nor as the
    /// default model's harness; a map that names only other harnesses
    /// leaves them as they were. Auto passes over a small model so turned
    /// off for the next harness's.
    #[test]
    fn a_model_turned_off_for_a_harness_never_runs_a_system_job_there() {
        let mut setting = JobSetting {
            harnesses: vec![harness("claude-code", 1), harness("pi", 2), harness("codex", 3)],
            models: vec![model("claude-haiku-5-5", &[], &[]), model(pill_proto::catalog::CODEX_SMALL_MODEL, &[], &[])],
            ..JobSetting::default()
        };
        let mut ws = workspace(&[], Some(("claude-haiku-5-5", "claude-code")));
        // A choice of another harness's, about another model: nothing moves.
        ws.routing.harness_models.entry("pi".into()).or_default().entry("account".into()).or_default().insert("something-else".into(), false);
        setting.workspace = Some(ws.clone());
        assert_eq!(harnesses_for("claude-haiku-5-5", None, Some("claude-code"), &setting).unwrap(), ["claude-code", "pi"]);
        // Claude Code turns it off for itself.
        ws.routing.harness_models.entry("claude-code".into()).or_default().entry("account".into()).or_default().insert("claude-haiku-5-5".into(), false);
        setting.workspace = Some(ws);
        assert_eq!(harnesses_for("claude-haiku-5-5", None, Some("claude-code"), &setting).unwrap(), ["pi"], "neither first nor the default's harness");
        let why = harnesses_for("claude-haiku-5-5", Some("claude-code"), None, &setting).unwrap_err();
        assert!(why.contains("turned off"), "{why}");
        // Auto: Claude Code's small model is off for it, so Codex's is taken.
        setting.roles = vec![role(SystemJob::Titles, Some(pill_proto::settings::AUTO_MODEL), None, None)];
        let choice = choice_for(SystemJob::Titles, &setting).unwrap();
        assert_eq!((choice.model.as_str(), choice.harness.as_str()), (pill_proto::catalog::CODEX_SMALL_MODEL, "codex"));
    }

    #[test]
    fn no_model_at_all_is_said() {
        let why = choice_for(SystemJob::Recall, &JobSetting::default()).unwrap_err();
        assert!(why.starts_with("Memory has no model"), "{why}");
        let why = choice_for(SystemJob::Titles, &JobSetting::default()).unwrap_err();
        assert!(why.starts_with("Naming has no model") && why.ends_with("the workspace has no default model"), "{why}");
        // A default the member chose that does not run is named, never said
        // to be missing; with its harness, where the member named one.
        for (default, says) in [
            (json!({ "model": "gpt-own" }), "the workspace's default model, gpt-own, does not run in any harness added"),
            (json!({ "model": "gpt-own", "harness": "codex" }), "the workspace's default model, gpt-own, does not run in codex"),
        ] {
            let setting = JobSetting {
                workspace: Some(serde_json::from_value(json!({ "name": "W", "default_model": default, "rev": 1, "created_rev": 1 })).unwrap()),
                runnable_default: Some(None),
                ..JobSetting::default()
            };
            for job in [SystemJob::Recall, SystemJob::Titles] {
                let why = choice_for(job, &setting).unwrap_err();
                assert!(why.ends_with(says), "{why}");
            }
        }
    }

    #[test]
    fn a_jobs_seat_is_served_by_the_accounts_that_reach_its_work_alone() {
        let compartment = "cmp_01JD0000000000000000000012";
        let accounts = vec![account("Broad", json!({})), account("Sealed", json!({ "projects": { "kind": "compartments", "compartments": [compartment] } }))];
        let open = [open_work()];
        let reach = seat_reach_of(&open, &accounts, None);
        assert_eq!(reach.eligible, ["Broad"], "an account of other compartments only does not reach open work");
        assert_eq!(reach.compartment, None);
        let reach = seat_reach_of(&[sealed()], &accounts, None);
        assert_eq!(reach.eligible, ["Sealed"]);
        assert_eq!(reach.compartment.map(|c| c.to_string()).as_deref(), Some(compartment));
        let reach = seat_reach_of(&[open[0].clone(), sealed()], &accounts, None);
        assert!(reach.eligible.is_empty(), "every piece must be reached: {:?}", reach.eligible);
    }

    /// A system job outside every sealed compartment runs on the workspace's
    /// pill-router while it is connected and on: its seat is served by
    /// pill-router's views. Work in a sealed compartment never is.
    #[test]
    fn a_jobs_seat_reaches_pill_router_only_outside_sealed_work() {
        let accounts = vec![account("Broad", json!({}))];
        let mut pr = pill_proto::PillRouter { url: "http://127.0.0.1:8317".into(), enabled: true, has_key: false, status: None, models: Default::default() };
        let reach = seat_reach_of(&[open_work()], &accounts, Some(&pr));
        assert_eq!(reach.eligible, ["Broad", "pill-router:anthropic", "pill-router:openai-chat", "pill-router:openai-responses"]);
        let reach = seat_reach_of(&[sealed()], &accounts, Some(&pr));
        assert!(reach.eligible.is_empty(), "{:?}", reach.eligible);
        let reach = seat_reach_of(&[open_work(), sealed()], &accounts, Some(&pr));
        assert!(reach.eligible.is_empty(), "{:?}", reach.eligible);
        pr.enabled = false;
        assert_eq!(seat_reach_of(&[open_work()], &accounts, Some(&pr)).eligible, ["Broad"]);
    }

    #[test]
    fn a_harness_on_its_own_account_is_held_to_the_works_reach() {
        let accounts = vec![account("Broad", json!({}))];
        let open = [open_work()];
        let on = |name: &str| EffectiveAuth::Account { account: Some(name.to_owned()) };
        assert_eq!(account_reaches("claude-code", &on("Broad"), &open, &accounts), Ok(()));
        let why = account_reaches("claude-code", &on("Broad"), &[sealed()], &accounts).unwrap_err();
        assert!(why.contains("does not reach this work"), "{why}");
        let why = account_reaches("claude-code", &on("Gone"), &open, &accounts).unwrap_err();
        assert!(why.contains("is gone"), "{why}");
        // The node's own sign-in: open work only.
        let own = EffectiveAuth::Account { account: None };
        assert_eq!(account_reaches("claude-code", &own, &open, &accounts), Ok(()));
        assert!(account_reaches("claude-code", &own, &[sealed()], &accounts).unwrap_err().contains("sealed compartment"));
    }

    /// #1870 P2-B: a node set aside for the job (stalled, or the harness
    /// already tried there) is passed over for the next that has the
    /// harness; with none left, that is said, never that no node has it.
    #[test]
    fn a_node_set_aside_is_passed_over_and_said_as_such() {
        let all = |n: u8| (node(n), now_of(&[HARNESS_ASK], &["claude-code"]));
        let connected = [all(1), all(2), (node(3), now_of(&[HARNESS_ASK], &["codex"]))];
        let name = |id: &NodeId| format!("m{}", &id.as_str()[id.as_str().len() - 1..]);
        let pick = |aside: &[(NodeId, String)]| node_for("claude-code", &connected, &NodeRows::default(), false, &|_, _| None, &name, aside);
        assert_eq!(pick(&[]), Ok(node(1)));
        let stalled = (node(1), "stalled: said nothing for 120 s".to_owned());
        assert_eq!(pick(std::slice::from_ref(&stalled)), Ok(node(2)), "the next that has it");
        let why = pick(&[stalled.clone(), (node(2), "went away".into())]).unwrap_err();
        assert_eq!(why, "every connected node that has claude-code was set aside for this job: m1 (stalled: said nothing for 120 s), m2 (went away)");
        let why = node_for("claude-code", &connected[..1], &NodeRows::default(), false, &|_, _| None, &name, std::slice::from_ref(&stalled)).unwrap_err();
        assert_eq!(why, "the only connected node that has claude-code, m1, was set aside for this job: stalled: said nothing for 120 s");
        assert!(!why.contains("not installed"), "{why}");
        // A node set aside that does not have the harness changes nothing.
        assert_eq!(node_for("codex", &connected, &NodeRows::default(), false, &|_, _| None, &name, std::slice::from_ref(&stalled)), Ok(node(3)));
        // Signed in first still holds among the nodes not set aside.
        let signed = |id: &NodeId, _: &str| (*id == node(1)).then_some(true);
        assert_eq!(node_for("claude-code", &connected, &NodeRows::default(), true, &signed, &name, std::slice::from_ref(&stalled)), Ok(node(2)));
    }

    #[test]
    fn one_harness_failing_on_every_node_is_said_as_that() {
        let tried = |harness: &str, why: &str| Failed::Tried(harness.to_owned(), why.to_owned());
        let one = [tried("claude-code", "claude-code (m) on n1 stalled: its node said nothing for 120 s")];
        assert_eq!(said(JobKind::Memory, "m", &one), "claude-code (m) on n1 stalled: its node said nothing for 120 s", "one alone, as it was");
        let nodes = [tried("claude-code", "on n1 stalled"), tried("claude-code", "on n2 hung")];
        assert_eq!(said(JobKind::Memory, "m", &nodes), "Memory cannot run m on claude-code on any node that has it: on n1 stalled; on n2 hung");
        let harnesses = [tried("claude-code", "on n1 stalled"), Failed::NotReady("codex".into(), "not installed".into())];
        assert_eq!(said(JobKind::Memory, "m", &harnesses), "Memory cannot run m on any harness that runs it: on n1 stalled; codex: not installed");
    }

    /// #1870 Minor 4: how long a node may be silent follows how often it
    /// says it beats; the default beat keeps [`NODE_SILENT`].
    #[test]
    fn a_nodes_silence_is_measured_in_its_own_beats() {
        assert_eq!(node_silent(None), NODE_SILENT);
        assert_eq!(node_silent(Some(Duration::from_secs(15))), NODE_SILENT, "the default beat");
        assert_eq!(node_silent(Some(Duration::from_secs(60))), Duration::from_secs(480), "a slow beat is given longer");
        assert_eq!(node_silent(Some(Duration::from_millis(50))), NODE_SILENT_LEAST, "a fast beat, never less than the least");
        assert_eq!(node_silent(Some(Duration::ZERO)), NODE_SILENT, "nonsense is not taken");
        // #2172 Minor 3: a node set to beat seldom is never let fall silent for ever.
        assert_eq!(node_silent(Some(Duration::from_secs(24 * 3600))), NODE_EVERY_MOST * SILENT_BEATS);
        assert_eq!(node_silent(Some(Duration::MAX)), NODE_EVERY_MOST * SILENT_BEATS);
        assert_eq!(beats_every(Some(u64::MAX)), Some(NODE_EVERY_MOST));
        assert_eq!(beats_every(Some(0)), None);
    }

    /// #1870 P2-C: a job hangs only by a fresh heartbeat's own word that
    /// nothing came from its run for the limit; a job making progress, one
    /// not listed, or a stale heartbeat never makes it hang.
    #[test]
    fn a_job_hangs_only_by_a_fresh_heartbeats_word_of_no_progress() {
        use pill_proto::wire::JobProgress;
        let limit = Duration::from_secs(600);
        let beat = |quiet_s: u64| Heartbeat {
            at: 1,
            every_ms: Some(15_000),
            jobs: vec![JobProgress { id: "j".into(), running_ms: 3_000_000, quiet_ms: quiet_s * 1000, heard: true }],
            ..Heartbeat::default()
        };
        let read = 1_000_000;
        assert_eq!(job_hung(&beat(601), read, read + 1_000, "j", limit), Some(Duration::from_secs(601)));
        assert_eq!(job_hung(&beat(599), read, read + 1_000, "j", limit), None, "still inside the limit");
        assert_eq!(job_hung(&beat(2), read, read + 1_000, "j", limit), None, "running long, and still saying things: never hung");
        assert_eq!(job_hung(&beat(601), read, read + 1_000, "other", limit), None, "a job the beat does not list");
        assert_eq!(job_hung(&Heartbeat { at: 1, ..Heartbeat::default() }, read, read, "j", limit), None, "an older node says no jobs");
        // Stale: three beats (45 s) and more since it was read.
        assert_eq!(job_hung(&beat(601), read, read + 45_000, "j", limit), Some(Duration::from_secs(601)));
        assert_eq!(job_hung(&beat(601), read, read + 45_001, "j", limit), None, "an old beat is never acted on");
        let slow = Heartbeat { every_ms: Some(60_000), ..beat(601) };
        assert!(job_hung(&slow, read, read + 170_000, "j", limit).is_some(), "three of a slow node's beats");
        // A node's beat is taken as at most five minutes: a beat older than
        // three of those is stale, however seldom it says it beats.
        let seldom = Heartbeat { every_ms: Some(u64::MAX), ..beat(601) };
        assert!(job_hung(&seldom, read, read + 900_000, "j", limit).is_some());
        assert_eq!(job_hung(&seldom, read, read + 900_001, "j", limit), None);
        // Its quiet is the node's word, never stretched by the hub's clock.
        assert_eq!(job_hung(&beat(590), read, read + 20_000, "j", limit), None);
    }

    #[test]
    fn memory_is_waited_for_as_long_as_it_takes_and_the_others_have_a_cold_start_of_time() {
        assert_eq!(JobKind::Memory.within(), None);
        assert_eq!(JobKind::Naming.within(), Some(NAMING_WITHIN));
        assert_eq!(JobKind::Cleanup.within(), Some(CLEANUP_WITHIN));
        assert!(NAMING_WITHIN >= Duration::from_secs(60), "Naming keeps a cold start's time");
        // A cleanup someone waits on: a cold CLI start's time, never minutes.
        assert!(CLEANUP_WITHIN >= Duration::from_secs(20) && CLEANUP_WITHIN <= Duration::from_secs(30), "{CLEANUP_WITHIN:?}");
        assert_eq!(CLEANUP_WITHIN, Duration::from_secs(25));
        // Only a cleanup waits in the interactive lane.
        assert_eq!(JobKind::Cleanup.lane(false), Some(AskLane::Interactive));
        for kind in [JobKind::Memory, JobKind::Naming, JobKind::Consult] {
            assert_eq!(kind.lane(false), None, "{kind:?}");
        }
        // A consult waits in its own lane on a node that has one; nothing
        // else ever does.
        assert_eq!(JobKind::Consult.lane(true), Some(AskLane::Consult));
        for kind in [JobKind::Memory, JobKind::Naming] {
            assert_eq!(kind.lane(true), None, "{kind:?}");
        }
        assert_eq!(JobKind::Cleanup.lane(true), Some(AskLane::Interactive));
        // A consult is waited for as long as its own call says.
        assert_eq!(JobKind::Consult.within(), None);
        assert_eq!(JobKind::Consult.name(), "Consult");
        assert_eq!(AskExtra::default(), AskExtra { timeout: None, pin_node: None, project: None, role: None, read_only_thread: None, track: None, keep_session: false, session_id: None, session_thread: None });
    }
}
