//! `op_wait` and `op_cancel`: one way for a thread to wait on, or stop,
//! work of its own that goes on past the call that started it.
//!
//! An operation is named by a handle whose prefix says its kind ([`Kind`]):
//! `cst_` a consult ([`crate::consult`]) that went on in the background
//! once its call's wait ran out, or was asked not to block; `job_` a job
//! (`job_start`, [`crate::jobs`]); `pa_` a question put to a peer thread
//! (`thread_ask_peer`, [`crate::peer_waits`]), its record's bare id behind
//! the prefix. More kinds plug in here without the tools' contract
//! changing.
//!
//! A thread waits on and stops only its own operations: one of another
//! thread reads exactly as none at all, and a contact's conversation is
//! refused both tools. Waiting never stops anything: when `wait_ms` runs
//! out each operation still running is said as it stands
//! (`still_running`), and a wait given up (its node cancels the call) only
//! lets go. A peer question its thread could not start on yet (its sandbox
//! not reached, its turn refused) is still open and said so, with why
//! ([`PeerTrouble`]). An operation that settles while waited on is answered to the
//! wait and never said into the thread too; one settled before is answered
//! with `already_delivered`. A job's end the wait answers is counted told
//! (`hub.job_observed`) only as the wait answers, never as it settles, so a
//! wait cut short leaves the end to wake the thread as it would have; a
//! peer's answer a wait took and never answered goes back to the runner,
//! which steers it as it would have. A peer's answer the record queued as
//! a message for its asker (its asking turn was over) that an `op_wait` or
//! `op_cancel` answers first has that message let go (`hub.peer_observed`)
//! as the call's last await, so the thread is never woken for it again.
//! One narrow window stays, shared with `hub.job_observed`: a node that
//! gives the call up after the record accepted the command, before the
//! call answers, leaves the thread told by neither
//! (`itm_01MA9JJHZ33TDWGEY2SABJDS5B`).

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use pill_proto::transcript::{EntryBody, PeerAskState, PeerDirection};
use pill_proto::wire::ToolSpec;
use pill_proto::{Actor, HowEnded, Job, JobId, JobState, Output, Rejected, Thread, ThreadId};
use serde_json::{json, Value};
use tokio::sync::watch;

use crate::consult::{Attached, Consults, Waiter};
use crate::jobs::{JobWatch, Jobs};
use crate::peer_waits::{PeerOpWatch, PeerOutcome, PeerWaits, TakenPeer};
use crate::tools::AssistantCaller;
use crate::transcripts::Transcripts;
use crate::way_in::WayIn;

/// The tools' names.
pub const WAIT: &str = "op_wait";
pub const CANCEL: &str = "op_cancel";
pub const TOOLS: &[&str] = &[WAIT, CANCEL];

/// How long `op_wait` waits when it does not say, and the least and most.
pub const WAIT_DEFAULT: Duration = Duration::from_secs(300);
pub const WAIT_LEAST: Duration = Duration::from_secs(5);
pub const WAIT_MOST: Duration = Duration::from_secs(600);
/// The most handles one `op_wait` waits on.
pub const IDS_MOST: usize = 16;
/// The most of a cancel's reason kept, in characters.
const REASON_MOST: usize = 500;

/// The tools as a thread is offered them: lean, the same for every thread.
pub fn specs() -> Vec<ToolSpec> {
    let id = json!({ "type": "string", "description": "An operation's handle, as a call said it (`cst_...`, `job_...`, `pa_...`)." });
    vec![
        ToolSpec {
            name: WAIT.to_owned(),
            description: "Wait for operations of this thread still running in the background (a consult past its wait, a job, a peer question): their results as they settle, or how each stands when `wait_ms` runs out. Never stops them.".to_owned(),
            input: crate::tools::compact_schema(json!({
                "type": "object",
                "properties": {
                    "id": id,
                    "ids": { "type": "array", "items": { "type": "string" }, "maxItems": 16, "description": "Several handles." },
                    "wait_ms": { "type": "integer", "description": "How long to wait: 5000 to 600000. Default 300000." },
                    "mode": { "type": "string", "enum": ["any", "all"], "description": "With several: back when any settles (default) or all do." },
                },
            })),
            label: Some("Wait for an operation".to_owned()),
            reads: true,
        },
        ToolSpec {
            name: CANCEL.to_owned(),
            description: "Stop an operation of this thread still running in the background (a consult, a job, a peer question), by its handle. One settled already is said as it ended.".to_owned(),
            input: crate::tools::compact_schema(json!({
                "type": "object",
                "properties": {
                    "id": id,
                    "reason": { "type": "string", "description": "Why, for the log." },
                    "close_session": { "type": "boolean", "description": "For a consult done or paused: false keeps its session for a follow-up. Default true." },
                },
                "required": ["id"],
            })),
            label: Some("Stop an operation".to_owned()),
            reads: false,
        },
    ]
}

/// The kinds of operation a handle names, by its prefix.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// `cst_`: a consult ([`crate::consult`]).
    Consult,
    /// `job_`: a job ([`crate::jobs`]), its id whole.
    Job,
    /// `pa_`: a question put to a peer thread, its record's bare id behind
    /// the prefix ([`PEER_PREFIX`]).
    PeerAsk,
}

/// What a peer question's handle puts before its record's id: the record
/// and `thread_answer_peer` keep the bare id, only handles wrap it.
pub const PEER_PREFIX: &str = "pa_";

impl Kind {
    /// The kind `id` names, if any.
    pub fn of(id: &str) -> Option<Kind> {
        let after = |prefix: &str| id.strip_prefix(prefix).is_some_and(|rest| !rest.is_empty());
        if after("cst_") {
            Some(Kind::Consult)
        } else if after("job_") {
            Some(Kind::Job)
        } else if after(PEER_PREFIX) {
            Some(Kind::PeerAsk)
        } else {
            None
        }
    }
}

/// Why a trusted contact's conversation is refused a handle that is not a
/// consult's.
pub const CONTACT_CONSULTS_ONLY: &str = "a contact's conversation waits on and stops its consults alone: name a `cst_` handle";

/// A trusted contact's conversation names a consult's handles alone
/// (`cst_`), never a job's or a peer question's: checked on the call's
/// arguments as each tool reads them, before anything is attached.
pub fn contact_consults_only(tool: &str, arguments: &Value) -> Result<(), String> {
    let ids = match tool {
        WAIT => parse_wait(arguments)?.ids,
        CANCEL => vec![parse_cancel_closing(arguments)?.0],
        _ => return Err(format!("`{tool}` is not one of this hub's tools")),
    };
    if ids.iter().all(|id| Kind::of(id) == Some(Kind::Consult)) {
        Ok(())
    } else {
        Err(CONTACT_CONSULTS_ONLY.to_owned())
    }
}

/// A peer question's handle, from its record's bare id.
pub fn peer_handle(question: &str) -> String {
    format!("{PEER_PREFIX}{question}")
}

/// When a wait on several is back.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// As soon as any settles.
    #[default]
    Any,
    /// Once all have, or the wait runs out.
    All,
}

/// An `op_wait`, checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WaitFor {
    /// The handles, each once, in the order given.
    pub ids: Vec<String>,
    /// Named by `id`: answered as that operation alone.
    pub single: bool,
    pub wait: Duration,
    pub mode: Mode,
}

fn object(arguments: &Value, tool: &str) -> Result<serde_json::Map<String, Value>, String> {
    match arguments {
        Value::Object(args) => Ok(args.clone()),
        Value::Null => Ok(serde_json::Map::new()),
        _ => Err(format!("`{tool}` takes an object of arguments")),
    }
}

fn handle(value: &Value, name: &str) -> Result<String, String> {
    let id = value.as_str().map(str::trim).filter(|id| !id.is_empty()).ok_or_else(|| format!("`{name}` is an operation's handle, as text"))?;
    Kind::of(id).ok_or_else(|| format!("{id} is no operation handle: a consult's starts `cst_`, a job's `job_`, a peer question's `pa_`"))?;
    Ok(id.to_owned())
}

/// How an `op_wait` is called, said where it named no operation.
const WAIT_EXPECTED: &str = "Expected: op_wait({id | ids, wait_ms})";
/// What `op_wait` reads: its schema's arguments, then the two names it
/// also takes and never advertises (`op`, as the calls that start an
/// operation answer its handle; `timeout_ms`, as `consult_model` takes it).
const WAIT_READS: &[&str] = &["id", "ids", "wait_ms", "mode", "op", "timeout_ms"];

/// The arguments of a call that `op_wait` does not read, as its refusal
/// says them: the first few, each cut short. Nothing where there are none.
fn unread_by_wait(args: &serde_json::Map<String, Value>) -> String {
    let unread: Vec<String> = args.keys().filter(|key| !WAIT_READS.contains(&key.as_str())).take(5).map(|key| crate::projection::truncate_utf8_chars(key, 40).0).collect();
    match unread.len() {
        0 => String::new(),
        1 => format!(" ({} is no argument of `{WAIT}`)", crate::projection::ticked(unread.iter().map(String::as_str))),
        _ => format!(" ({} are no arguments of `{WAIT}`)", crate::projection::ticked(unread.iter().map(String::as_str))),
    }
}

/// An `op_wait`'s arguments, or why they are refused. `op` is read as `id`
/// where neither `id` nor `ids` is there, and `timeout_ms` as `wait_ms`
/// where that is not: each held to the same checks as the name it stands
/// for, but for how long: a node gives an `op_wait` up a grace after its
/// `wait_ms` ([`WAIT_DEFAULT`] when not said) and knows nothing of a
/// `timeout_ms`, so a wait that says that alone is held no longer than one
/// that says nothing, and answered `still_running` before its node gives up.
pub fn parse_wait(arguments: &Value) -> Result<WaitFor, String> {
    let args = object(arguments, WAIT).map_err(|why| format!("{why}. {WAIT_EXPECTED}"))?;
    let given = |name: &str| args.get(name).filter(|value| !value.is_null());
    let (id, ids, op) = (given("id"), given("ids"), given("op"));
    let (ids, single) = match (id, ids) {
        (Some(_), Some(_)) => return Err("give `id` or `ids`, not both".to_owned()),
        (Some(_), None) | (None, Some(_)) if op.is_some() => return Err("give `id` or `ids` alone, not `op` beside it".to_owned()),
        (None, None) => match op {
            Some(op) => (vec![handle(op, "op")?], true),
            None => return Err(format!("`id` or `ids` is needed: the operations to wait for{}. {WAIT_EXPECTED}", unread_by_wait(&args))),
        },
        (Some(id), None) => (vec![handle(id, "id")?], true),
        (None, Some(ids)) => {
            let listed = ids.as_array().ok_or("`ids` is a list of operation handles")?;
            // Held to its most before anything is read of it.
            if listed.len() > IDS_MOST {
                return Err(format!("`ids` names at most {IDS_MOST} operations"));
            }
            let mut ids: Vec<String> = Vec::new();
            for id in listed {
                let id = handle(id, "ids")?;
                if !ids.contains(&id) {
                    ids.push(id);
                }
            }
            if ids.is_empty() {
                return Err("`ids` names no operation".to_owned());
            }
            (ids, false)
        }
    };
    let ms = |name: &str| given(name).map(|ms| ms.as_u64().ok_or_else(|| format!("`{name}` is a whole number of milliseconds"))).transpose();
    // `wait_ms` wins, as `consult_model` reads the two.
    let (wait_ms, timeout_ms) = (ms("wait_ms")?, ms("timeout_ms")?);
    let wait = match (wait_ms, timeout_ms) {
        (Some(ms), _) => Duration::from_millis(ms).clamp(WAIT_LEAST, WAIT_MOST),
        (None, Some(ms)) => Duration::from_millis(ms).clamp(WAIT_LEAST, WAIT_DEFAULT),
        (None, None) => WAIT_DEFAULT,
    };
    let mode = match args.get("mode") {
        None | Some(Value::Null) => Mode::Any,
        Some(Value::String(mode)) if mode.trim().eq_ignore_ascii_case("any") => Mode::Any,
        Some(Value::String(mode)) if mode.trim().eq_ignore_ascii_case("all") => Mode::All,
        Some(_) => return Err("`mode` is \"any\" or \"all\"".to_owned()),
    };
    Ok(WaitFor { ids, single, wait, mode })
}

/// An `op_cancel`'s handle and reason, or why they are refused.
pub fn parse_cancel(arguments: &Value) -> Result<(String, Option<String>), String> {
    parse_cancel_closing(arguments).map(|(id, reason, _)| (id, reason))
}

/// An `op_cancel`'s handle, reason, and whether a consult's warm session
/// is closed too (`close_session`, default true), or why they are refused.
pub fn parse_cancel_closing(arguments: &Value) -> Result<(String, Option<String>, bool), String> {
    let args = object(arguments, CANCEL)?;
    let id = args.get("id").filter(|id| !id.is_null());
    // It stops work: another name for `id` is never taken for it, only told.
    if id.is_none() && args.contains_key("op") {
        return Err(format!("`{CANCEL}` takes no `op`: name the operation to stop as `id`"));
    }
    let id = handle(id.ok_or("`id` is needed: the operation to stop")?, "id")?;
    let reason = match args.get("reason") {
        None | Some(Value::Null) => None,
        Some(Value::String(reason)) => Some(reason.trim().chars().take(REASON_MOST).collect::<String>()).filter(|reason| !reason.is_empty()),
        Some(_) => return Err("`reason` is text".to_owned()),
    };
    let close = match args.get("close_session") {
        None | Some(Value::Null) => true,
        Some(Value::Bool(close)) => *close,
        Some(_) => return Err("`close_session` is true or false".to_owned()),
    };
    Ok((id, reason, close))
}

/// How long `op_cancel` waits for what it stopped to settle.
const CANCEL_SETTLES: Duration = Duration::from_secs(5);

/// How long a wait gives a question the record no longer holds open, and
/// this hub has not settled, to settle here: what came back is on its way
/// from the record to the runner.
const SETTLE_GRACE: Duration = Duration::from_millis(250);

/// The most of a job's output a wait answers with its end.
pub const JOB_TAIL_MOST: usize = 4 * 1024;

/// What a job that runs is told to do next, as a consult's is.
const JOB_STILL_RUNNING: &str = "Still running in background. Its end will auto-deliver, or call op_wait to wait longer / op_cancel to stop it.";
const JOB_STILL_RUNNING_QUIET: &str = "Still running in background; its end is not told to this thread. Call op_wait to wait longer, job_output to read it, op_cancel to stop it.";
const PEER_STILL_OPEN: &str = "Not answered yet. The answer will auto-deliver, or call op_wait to wait longer / op_cancel to withdraw the question.";
/// The same, for a question whose thread's last turn ended without taking
/// it ([`PeerTrouble`]): nothing promises that thread runs again.
const PEER_NOT_STARTED: &str = "Not answered yet, and the thread asked has not started on it: see `why`. The question stays open and an answer will auto-deliver if it does; call op_wait to wait longer, or op_cancel to withdraw the question and go on another way.";
/// The most characters of a turn's reason said to the asker.
const PEER_WHY_MOST: usize = 400;
/// Why a question no longer open, with nothing kept of how it came back
/// (the hub restarted since, or it was let go long ago), is said so.
const PEER_SETTLED_BEFORE: &str = "It is no longer open: it came back earlier, into this thread";

fn no_such(id: &str) -> String {
    format!("there is no operation {id} of this thread")
}

/// `said`, saying whether its thread had it already.
fn with_delivered(mut said: Value, already: bool) -> Value {
    if let Some(said) = said.as_object_mut() {
        said.insert("already_delivered".into(), json!(already));
    }
    said
}

/// A job as one waiting on it holds it: its row as last read, the watch of
/// its end, and (once ended) whether its end still waits to reach the
/// thread.
struct JobOp {
    id: JobId,
    watch: Option<JobWatch>,
    row: Job,
    undelivered: bool,
    /// Read again, it is no operation of this thread's any more (a wall
    /// went up between it and the job's): said as one that never was.
    gone: bool,
}

impl JobOp {
    /// Takes what was `read` of it again for `thread`
    /// ([`HubOps::read_job_checked`]): how it stands now, or gone, once it
    /// is no operation of `thread`'s any more. A read that failed leaves
    /// `thread`'s own job as last read; of another thread's, told to it, it
    /// is an error, as a wall may be between them by now: nothing read
    /// before is said of it, nor that it never was.
    fn read_again(&mut self, thread: &ThreadId, read: Result<Option<(Job, bool)>, String>) -> Result<(), String> {
        match read {
            Ok(Some((row, undelivered))) => {
                self.row = row;
                self.undelivered = undelivered;
            }
            Ok(None) => self.gone = true,
            Err(err) if self.row.thread != *thread => {
                eprintln!("pill-hub: job {} could not be read again for a thread told of it: {err}", self.id);
                return Err(format!("operation {} could not be checked just now: try again", self.id));
            }
            Err(_) => {}
        }
        Ok(())
    }
}

/// A peer question still open, or settled lately on this hub: its watch,
/// and what is known of it for `still_running`.
struct PeerOp {
    question: String,
    watch: PeerOpWatch,
    peer: Option<ThreadId>,
    asked_at: Option<pill_proto::Millis>,
    /// What kept the asked thread from it, as last read ([`HubOps::refresh`]).
    trouble: Option<PeerTrouble>,
}

/// Why a question still open has not been started on: the asked thread's
/// last turn was interrupted or failed since it was asked (its sandbox not
/// reached, its node refusing the turn), the question still waiting in its
/// queue.
#[derive(Clone, Debug, PartialEq, Eq)]
struct PeerTrouble {
    /// The asked thread's state now: `running` while it is tried again.
    state: &'static str,
    why: String,
}

impl PeerTrouble {
    /// What keeps `peer` from `question`, if anything. Nothing once a node
    /// took the question (it leaves the queue then), nor for a turn that
    /// ended before it was asked or ended well: none of those is about it.
    fn of(peer: &Thread, question: &str) -> Option<PeerTrouble> {
        let asked = peer.peer_questions.iter().find(|q| q.id == question)?;
        if !peer.queued.iter().any(|message| message.id == question) {
            return None;
        }
        let last = peer.last_turn.as_ref().filter(|last| last.how != HowEnded::Completed && last.at >= asked.at)?;
        let mut why = format!("the asked thread's last turn {} before it took the question", if last.how == HowEnded::Failed { "failed" } else { "was interrupted" });
        if let Some(reason) = last.reason.as_deref().map(|reason| crate::entity_detail::clip(reason, PEER_WHY_MOST)).filter(|reason| !reason.is_empty()) {
            why.push_str(": ");
            why.push_str(&reason);
        }
        Some(PeerTrouble { state: peer.state.as_str(), why })
    }
}

/// One operation waited on.
enum Handle {
    /// A consult running, or settled lately on this hub.
    Consult(Waiter),
    /// One settled before, as its thread's transcript says it.
    Said(Value),
    /// A job, running or ended.
    Job(Box<JobOp>),
    /// A peer question.
    Peer(Box<PeerOp>),
}

impl Handle {
    fn settled(&self) -> bool {
        match self {
            Handle::Consult(waiter) => waiter.op().is_settled(),
            Handle::Said(_) => true,
            Handle::Job(job) => job.row.state.ended(),
            Handle::Peer(peer) => peer.watch.settled(),
        }
    }

    /// Settled with its outcome still nobody's: this wait would deliver it.
    fn undelivered(&self) -> bool {
        match self {
            Handle::Consult(waiter) => waiter.undelivered(),
            Handle::Said(_) => false,
            Handle::Job(job) => job.row.state.ended() && job.undelivered,
            Handle::Peer(peer) => peer.watch.undelivered(),
        }
    }

    /// Something to wake on when it settles, while it has not.
    fn pending(&self) -> Option<std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>>> {
        if self.settled() {
            return None;
        }
        let mut watch = match self {
            Handle::Consult(waiter) => waiter.watch(),
            Handle::Job(job) => match &job.watch {
                Some(watch) => watch.receiver(),
                // No jobs here to hear its end from: only the wait's end.
                None => return Some(Box::pin(std::future::pending())),
            },
            Handle::Peer(peer) => peer.watch.receiver(),
            Handle::Said(_) => return None,
        };
        Some(Box::pin(async move {
            let _ = watch.wait_for(|settled| *settled).await;
        }))
    }
}

/// How a question settled before, as its asker's transcript says it.
enum Earlier {
    Answered { by: ThreadId, answer: String },
    Unanswered { by: ThreadId, why: String },
    /// Asked, and said as open when it was last said.
    Open { by: ThreadId },
}

/// The calls of `HubOps` in flight, by thread and call: whether each was
/// given up (its node no longer waits for it, or its turn ended), and the
/// turn it was made in.
type Calls = HashMap<(ThreadId, String), Call>;

/// The turn a call of `HubOps` was made in, as its thread's row said when
/// it was held ([`HubOps::held`]), as consults and peer questions keep it.
#[derive(Clone, Debug, PartialEq, Eq)]
enum CallTurn {
    /// Not read yet (or no record to read it from): any turn of its thread
    /// ending gives it up, as one that may be that turn's.
    Unknown,
    /// None ran (a background sub-agent's, a call between turns): only its
    /// thread parked or stopped gives it up, never a turn it was not in.
    Between,
    /// This turn ran.
    In(String),
}

/// One call of `HubOps` kept while it is in flight.
struct Call {
    given_up: watch::Sender<bool>,
    turn: CallTurn,
}

impl Call {
    fn new() -> Call {
        Call { given_up: watch::channel(false).0, turn: CallTurn::Unknown }
    }

    /// Whether the end of `turn` (`None`: whichever its thread runs, as it
    /// parks or a member stops it) gives this call up.
    fn ends_with(&self, turn: Option<&str>) -> bool {
        match (turn, &self.turn) {
            (None, _) | (_, CallTurn::Unknown) => true,
            (Some(_), CallTurn::Between) => false,
            (Some(ended), CallTurn::In(made)) => made == ended,
        }
    }
}

/// One call of `HubOps` held while it runs ([`HubOps::held`]): whether it
/// was given up. Let go with the call.
struct Held<'a> {
    ops: &'a HubOps,
    key: (ThreadId, String),
    rx: watch::Receiver<bool>,
}

impl Held<'_> {
    /// Its node no longer waits for it: it commits nothing more.
    fn given_up(&self) -> bool {
        *self.rx.borrow()
    }

    /// Waits until it is given up (never, while it is not).
    async fn gone(&self) {
        let mut rx = self.rx.clone();
        if rx.wait_for(|given_up| *given_up).await.is_err() {
            std::future::pending::<()>().await;
        }
    }
}

impl Drop for Held<'_> {
    fn drop(&mut self) {
        let mut calls = self.ops.calls();
        if calls.get(&self.key).is_some_and(|call| call.given_up.receiver_count() <= 1) {
            calls.remove(&self.key);
        }
    }
}

/// The hub's operations, by kind: what `op_wait` and `op_cancel` reach.
pub struct HubOps {
    consults: Arc<Consults>,
    /// The hub's way in: its record, clock, and (once made) its jobs. None
    /// in tests of the tools' contract alone.
    way: Option<Arc<WayIn>>,
    peer_waits: Arc<PeerWaits>,
    transcripts: Option<Transcripts>,
    /// The jobs, where set apart from the way in's (tests).
    jobs: OnceLock<Arc<Jobs>>,
    /// Makes each `hub.job_observed` and `job.stop` this sends its own.
    sends: AtomicU64,
    /// The calls in flight that may wait, and those given up.
    calls: Mutex<Calls>,
}

impl HubOps {
    pub fn new(consults: Arc<Consults>) -> HubOps {
        HubOps { consults, way: None, peer_waits: Arc::default(), transcripts: None, jobs: OnceLock::new(), sends: AtomicU64::new(0), calls: Mutex::default() }
    }

    /// The operations of a hub: its consults, the way in (its record, and
    /// its jobs once made, `Places::jobs`), its peer questions' waits, and
    /// the transcripts that say what settled before.
    pub fn wired(consults: Arc<Consults>, way: Arc<WayIn>, peer_waits: Arc<PeerWaits>, transcripts: Transcripts) -> HubOps {
        HubOps { consults, way: Some(way), peer_waits, transcripts: Some(transcripts), jobs: OnceLock::new(), sends: AtomicU64::new(0), calls: Mutex::default() }
    }

    /// Reaches these jobs, not the way in's: tests alone.
    #[doc(hidden)]
    pub fn use_jobs(&self, jobs: Arc<Jobs>) {
        let _ = self.jobs.set(jobs);
    }

    fn jobs(&self) -> Option<Arc<Jobs>> {
        self.jobs.get().cloned().or_else(|| self.way.as_ref()?.places.jobs.get().cloned())
    }

    fn now(&self) -> pill_proto::Millis {
        self.way.as_ref().map_or_else(crate::job_output::now_ms, |way| way.clock.now())
    }

    fn calls(&self) -> std::sync::MutexGuard<'_, Calls> {
        self.calls.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// `thread`'s call `call` is held while it runs, with the turn it was
    /// made in (its thread's row read once, as consults read it): given up
    /// before (its node gave it up as it came in), it starts given up. Kept
    /// before the read, so a turn's end while it reads gives it up still.
    async fn held(&self, thread: &ThreadId, call: &str) -> Held<'_> {
        let held = self.hold(thread, call);
        let turn = self.turn_of(thread).await;
        if let Some(kept) = self.calls().get_mut(&held.key) {
            kept.turn = turn;
        }
        held
    }

    /// `thread`'s call `call` held, its turn not read yet.
    fn hold(&self, thread: &ThreadId, call: &str) -> Held<'_> {
        let key = (thread.clone(), call.to_owned());
        let rx = self.calls().entry(key.clone()).or_insert_with(Call::new).given_up.subscribe();
        Held { ops: self, key, rx }
    }

    /// The turn `thread` runs now, as its row says.
    async fn turn_of(&self, thread: &ThreadId) -> CallTurn {
        let Some(way) = &self.way else { return CallTurn::Unknown };
        let id = thread.clone();
        match way.record.read(move |store| store.find::<pill_proto::Thread>(id.as_str())).await {
            Ok(Some(row)) => match row.turn.filter(|_| row.state == pill_proto::ThreadState::Running) {
                Some(turn) => CallTurn::In(turn.to_string()),
                None => CallTurn::Between,
            },
            Ok(None) | Err(_) => CallTurn::Unknown,
        }
    }

    /// The node no longer waits for `thread`'s call `call` (a command, let
    /// finish: a `job_start` waiting on its job, an `op_cancel`): it stops
    /// waiting, and commits nothing more whose answer it would carry (a
    /// job's end counted told, a peer's answer taken), so the thread is
    /// told those as it would have been. Kept until the call is done
    /// ([`HubOps::call_done`]), so one given up before it is held starts
    /// given up.
    pub fn give_up(&self, thread: &ThreadId, call: &str) {
        self.calls().entry((thread.clone(), call.to_owned())).or_insert_with(Call::new).given_up.send_replace(true);
    }

    /// A turn of `thread`'s ended, as its node will not take the answers of
    /// that turn's calls. `Some(turn)`: only the calls made in that turn
    /// (or whose turn is not read yet) are given up; one made between
    /// turns, or in a turn after it (a late end of the turn before), goes
    /// on. `None` (the thread parked, or a member stopped it): every call
    /// of the thread in flight here is given up.
    pub fn turn_ended(&self, thread: &ThreadId, turn: Option<&str>) {
        for ((of, _), call) in self.calls().iter() {
            if of == thread && call.ends_with(turn) {
                call.given_up.send_replace(true);
            }
        }
    }

    /// `thread`'s call `call` is done: what was kept of it goes.
    pub fn call_done(&self, thread: &ThreadId, call: &str) {
        self.calls().remove(&(thread.clone(), call.to_owned()));
    }

    /// How many calls are kept now: tests alone.
    #[doc(hidden)]
    pub fn calls_kept(&self) -> usize {
        self.calls().len()
    }

    /// An id of its own for a command this sends.
    fn send_id(&self, what: &str, of: &str, thread: &ThreadId) -> String {
        let n = self.sends.fetch_add(1, Ordering::Relaxed);
        format!("{what}:{of}:{thread}:{}:{n}", crate::job_output::now_ms())
    }

    /// A call `call` of `tool` (one of [`TOOLS`]) by `thread`, a `caller`:
    /// what it answers, or why it is refused.
    pub async fn call(&self, thread: &ThreadId, call: &str, tool: &str, caller: &AssistantCaller, arguments: &Value) -> (String, Option<String>) {
        // A contact's conversation is refused both, but a trusted one's that
        // runs tools, as it reads now: its consults' handles alone.
        let refused = match caller {
            AssistantCaller::Contact(c) if !c.trusted_subagents() => Some(format!("`{tool}` is not one of this thread's tools")),
            AssistantCaller::Contact(_) => contact_consults_only(tool, arguments).err(),
            _ => None,
        };
        let done = match (refused, tool) {
            (Some(why), _) => Err(why),
            (None, WAIT) => self.wait(thread, &self.held(thread, call).await, arguments).await,
            (None, CANCEL) => self.cancel(thread, &self.held(thread, call).await, arguments).await,
            (None, _) => Err(format!("`{tool}` is not one of this hub's tools")),
        };
        match done {
            Ok(answer) => (answer.to_string(), None),
            Err(why) => (String::new(), Some(why)),
        }
    }

    async fn attach(&self, thread: &ThreadId, id: &str) -> Result<Handle, String> {
        match Kind::of(id) {
            Some(Kind::Consult) => Ok(match self.consults.attach(thread, id).await? {
                Attached::Op(waiter) => Handle::Consult(waiter),
                Attached::Said(said) => Handle::Said(said),
            }),
            Some(Kind::Job) => Ok(Handle::Job(Box::new(self.attach_job(thread, id).await?))),
            Some(Kind::PeerAsk) => self.attach_peer(thread, id).await,
            None => Err(format!("{id} is no operation handle")),
        }
    }

    // ------------------------------------------------------------------ jobs

    /// Job `id` of `thread`, watched before its row is read (an end after
    /// the read wakes the watch, one before is in the row). Its thread's
    /// own, or one whose end it is told, of a thread it sees: any other
    /// reads as none at all.
    async fn attach_job(&self, thread: &ThreadId, id: &str) -> Result<JobOp, String> {
        let job = JobId::parse(id).map_err(|_| no_such(id))?;
        let watch = self.jobs().map(|jobs| jobs.subscribe(&job));
        let (row, undelivered) = self.read_job(thread, &job).await.ok_or_else(|| no_such(id))?;
        Ok(JobOp { id: job, watch, row, undelivered, gone: false })
    }

    /// Whether `thread` may wait on job `job` (`job_start` names it `op`
    /// only then): its own, or one whose end is told to it, of a thread it
    /// sees. `Err` where the record could not be read just now: that says nothing of whose it is.
    pub async fn may_wait(&self, thread: &ThreadId, job: &str) -> Result<bool, String> {
        match JobId::parse(job) {
            Ok(job) => Ok(self.read_job_checked(thread, &job).await?.is_some()),
            Err(_) => Ok(false),
        }
    }

    /// Job `job` as the record has it, where `thread` may wait on it, and
    /// whether its end (once ended) still waits to reach `thread`. Another
    /// thread's, told to `thread`, only while `thread` sees that one
    /// (`SqliteStore::thread_sees`), queued, running or ended alike. None
    /// too where the record could not be read.
    async fn read_job(&self, thread: &ThreadId, job: &JobId) -> Option<(Job, bool)> {
        self.read_job_checked(thread, job).await.ok().flatten()
    }

    /// [`HubOps::read_job`], a record that could not be read said apart.
    async fn read_job_checked(&self, thread: &ThreadId, job: &JobId) -> Result<Option<(Job, bool)>, String> {
        let Some(way) = self.way.as_ref() else { return Ok(None) };
        let (of, id) = (thread.clone(), job.clone());
        way.record
            .read(move |store| {
                let Some(row) = store.find::<Job>(id.as_str())? else { return Ok(None) };
                if row.thread != of && (row.notify_thread.as_ref() != Some(&of) || !store.thread_sees(&of, &row.thread)?) {
                    return Ok(None);
                }
                let undelivered = row.state.ended() && store.job_end_waits(&row, &of)?;
                Ok(Some((row, undelivered)))
            })
            .await
            .map_err(|err| format!("{err}"))
    }

    /// Reads a job again: one that runs once the hub heard it ended; and
    /// (with `now`) any, ended ones too, before a wait answers, so how it
    /// stands is said as it is, and only where `thread` may still wait on
    /// it: a wall may have gone up since it ended. A peer question still
    /// open is read only before a wait answers. An error where a job told
    /// to `thread` could not be read ([`JobOp::read_again`]).
    async fn refresh(&self, thread: &ThreadId, handle: &mut Handle, now: bool) -> Result<(), String> {
        let job = match handle {
            Handle::Job(job) => job,
            Handle::Peer(peer) if now && !peer.watch.settled() => {
                peer.trouble = self.peer_trouble(thread, peer).await;
                return Ok(());
            }
            _ => return Ok(()),
        };
        if !now && (job.row.state.ended() || !job.watch.as_ref().is_some_and(JobWatch::ended)) {
            return Ok(());
        }
        self.read_again(thread, job).await
    }

    /// Reads `job` again as `thread` may wait on it now
    /// ([`JobOp::read_again`]).
    async fn read_again(&self, thread: &ThreadId, job: &mut JobOp) -> Result<(), String> {
        let read = self.read_job_checked(thread, &job.id).await;
        job.read_again(thread, read)
    }

    /// How a job that runs stands: the uniform `still_running`.
    fn job_still_running(&self, thread: &ThreadId, job: &JobOp) -> Value {
        let progress = self.jobs().and_then(|jobs| jobs.progress(&job.id)).unwrap_or_default();
        let since = job.row.started.unwrap_or(job.row.at);
        let tells = job.row.notify_on_end && job.row.notify_thread.as_ref() == Some(thread);
        json!({
            "status": "still_running",
            "op": job.id,
            "job_id": job.id,
            "kind": "job",
            "state": job.row.state,
            "elapsed_ms": u64::try_from(self.now().saturating_sub(since)).unwrap_or(0),
            "quiet_ms": progress.quiet_ms,
            "heard": progress.heard,
            "output_bytes": progress.output_bytes.max(job.row.output_bytes),
            "auto_deliver": tells,
            "can_wait": true,
            "can_cancel": true,
            "note": if tells { JOB_STILL_RUNNING } else { JOB_STILL_RUNNING_QUIET },
        })
    }

    /// How an ended job ended: its state, exit code, why, and the last of
    /// what it printed. Reads alone: nothing is told.
    async fn job_ended(&self, job: &JobOp) -> Value {
        let (bytes, tail) = match self.jobs() {
            Some(jobs) => jobs.output_tail(&job.id, JOB_TAIL_MOST).await,
            None => (job.row.output_bytes, None),
        };
        let error = match job.row.state {
            JobState::Done => None,
            _ => job.row.log.as_deref().map(pill_proto::link_tokens::redact),
        };
        json!({
            "status": job.row.state,
            "op": job.id,
            "job_id": job.id,
            "kind": "job",
            "state": job.row.state,
            "exit_code": job.row.exit_code,
            "error": error,
            "output_tail": tail.or_else(|| job.row.output_tail.as_deref().map(pill_proto::link_tokens::redact)),
            "output_bytes": bytes.max(job.row.output_bytes),
        })
    }

    /// An ended job's end, answered to `thread`, counted told
    /// (`hub.job_observed`): what still waits to tell it (a `job-ended:`
    /// message no turn took, a wake of its own) is let go in the same step,
    /// so it is told once. Whether it was told already. Done last of all a
    /// call does, and never for a call given up: a duplicate is better than
    /// a loss.
    async fn observe(&self, thread: &ThreadId, job: &JobOp) -> bool {
        let Some(way) = &self.way else { return !job.undelivered };
        let command = pill_proto::Command::HubJobObserved(pill_proto::command::JobObserved { job: job.id.clone(), thread: thread.clone() });
        match way.record.hub(self.send_id("op-observed", job.id.as_str(), thread), command).await {
            Ok(applied) => !matches!(applied.output, Output::Done),
            Err(err) => {
                eprintln!("pill-hub: job {}'s end, answered to a wait, could not be noted: {err:?}", job.id);
                !job.undelivered
            }
        }
    }

    /// What a call answers of an ended job: how it ended, and whether its
    /// end reached `thread` before; counted told only while `held` is not
    /// given up (the call still waited for).
    async fn job_answer(&self, thread: &ThreadId, job: &JobOp, held: &Held<'_>) -> Value {
        let said = self.job_ended(job).await;
        let already = if held.given_up() { !job.undelivered } else { self.observe(thread, job).await };
        with_delivered(said, already)
    }

    /// Stops job `id` of `thread` (`op_cancel`), as `job_stop` from the
    /// thread does: who may stop it, and a stop of its own never waking it.
    /// One ended already (or as it is stopped) is said as it ended, its end
    /// counted told as a wait's is.
    async fn cancel_job(&self, thread: &ThreadId, id: &str, held: &Held<'_>) -> Result<Value, String> {
        let mut job = self.attach_job(thread, id).await?;
        let Some(way) = self.way.clone() else { return Err(no_such(id)) };
        let ended = |said: Value, cancelled: bool| {
            let mut said = said;
            if let Some(said) = said.as_object_mut() {
                said.insert("cancelled".into(), json!(cancelled));
                if !cancelled {
                    said.insert("already_settled".into(), json!(true));
                }
            }
            said
        };
        if job.row.state.ended() {
            return Ok(ended(self.job_answer(thread, &job, held).await, false));
        }
        let actor = Actor::Thread { thread: thread.clone() };
        match Box::pin(way.send(actor, Some(self.send_id("op-cancel", id, thread)), "job.stop", json!({ "job": job.id }), Vec::new())).await {
            Ok(_) => {}
            Err(Rejected::NotFound { .. }) => return Err(no_such(id)),
            Err(rejected) => return Err(crate::tools::refusal(&rejected)),
        }
        if let Some(watch) = &job.watch {
            let mut ends = watch.receiver();
            tokio::select! {
                _ = tokio::time::timeout(CANCEL_SETTLES, ends.wait_for(|ended| *ended)) => {}
                () = held.gone() => {}
            }
        }
        self.read_again(thread, &mut job).await?;
        if job.gone {
            return Err(no_such(id));
        }
        if job.row.state.ended() {
            let stopped = job.row.state == JobState::Stopped;
            return Ok(ended(self.job_answer(thread, &job, held).await, stopped));
        }
        Ok(json!({ "status": "cancelling", "op": job.id, "job_id": job.id, "kind": "job", "cancelled": true }))
    }

    /// Waits on job `job` of `thread` for at most `wait` (its call `call`,
    /// a `job_start` with `wait_ms`, its record having just taken it): how
    /// it ended, or how it stands. Never stops it. Held no longer than what
    /// runs the thread waits on the call ([`Consults::job_wait_cap`]), and
    /// let go as soon as the call is given up.
    pub async fn wait_job(&self, thread: &ThreadId, call: &str, job: &str, wait: Duration) -> Result<Value, String> {
        let wait = job_wait_capped(wait, self.consults.op_wait_cap(thread), self.consults.job_wait_cap(thread));
        let asked = WaitFor { ids: vec![job.to_owned()], single: true, wait, mode: Mode::Any };
        self.wait_for(thread, asked, &self.held(thread, call).await).await
    }

    // ------------------------------------------------------- peer questions

    /// Peer question `id` (`pa_<question>`) asked by `thread`, watched
    /// before anything is read of it: settled lately on this hub; else open
    /// in the record; else as the asker's transcript says it came back
    /// (after a moment for one on its way to the runner), settled before.
    /// One this hub knows `thread` asked, closed in the record and not
    /// settled here yet, is given that moment whatever the transcript says
    /// of it (nothing, where its node keeps no such entries), and then
    /// watched as one still to come. Another thread's, or one never asked,
    /// reads as none at all, at once.
    async fn attach_peer(&self, thread: &ThreadId, id: &str) -> Result<Handle, String> {
        let question = id.strip_prefix(PEER_PREFIX).filter(|q| !q.is_empty()).ok_or_else(|| no_such(id))?.to_owned();
        let watch = self.peer_waits.watch_op(thread, &question);
        let live = |watch: PeerOpWatch, peer: Option<ThreadId>, asked_at: Option<pill_proto::Millis>| -> Result<Handle, String> { Ok(Handle::Peer(Box::new(PeerOp { question: question.clone(), watch, peer, asked_at, trouble: None }))) };
        if watch.settled() {
            return live(watch, None, None);
        }
        if let Some(way) = &self.way {
            let (asked, by) = (question.clone(), thread.clone());
            let open = way.record.read(move |store| store.open_peer_question(&asked, &by)).await.ok().flatten();
            if let Some((peer, asked)) = open {
                return live(watch, Some(peer), Some(asked.at));
            }
        }
        // Settled while the record was read: the runner had it first.
        if watch.settled() {
            return live(watch, None, None);
        }
        let asked_here = watch.asked();
        let mut earlier = self.earlier_peer(thread, &question).await;
        if matches!(earlier, Some(Earlier::Open { .. })) || (asked_here && earlier.is_none()) {
            // Said open (or known asked), and no longer open in the record:
            // what came back is on its way to the runner, or came back
            // before this hub could keep it (a restart, or let go long
            // since).
            let mut settles = watch.receiver();
            let _ = tokio::time::timeout(SETTLE_GRACE, settles.wait_for(|settled| *settled)).await;
            if watch.settled() {
                return live(watch, None, None);
            }
            earlier = self.earlier_peer(thread, &question).await;
        }
        // Settled while the transcript was read, or asked through this hub
        // and still on its way (a busy runner, a turn being prepared): its
        // watch has it, or will.
        if watch.settled() || (asked_here && !matches!(earlier, Some(Earlier::Answered { .. } | Earlier::Unanswered { .. }))) {
            return live(watch, None, None);
        }
        let said = |status: &str, by: ThreadId, more: Value| -> Result<Handle, String> {
            let mut said = json!({ "status": status, "op": id, "question": question, "kind": "peer_ask", "by": by });
            if let (Some(said), Value::Object(more)) = (said.as_object_mut(), more) {
                said.extend(more);
            }
            Ok(Handle::Said(said))
        };
        match earlier {
            Some(Earlier::Answered { by, answer }) => said("answered", by, json!({ "answer": answer })),
            Some(Earlier::Unanswered { by, why }) => said("unanswered", by, json!({ "why": why })),
            Some(Earlier::Open { by }) => said("unanswered", by, json!({ "why": PEER_SETTLED_BEFORE })),
            None => Err(no_such(id)),
        }
    }

    /// Question `question` asked by `thread`, as its transcript says it
    /// came back: an answer that came with no turn waiting (its own
    /// `PeerAnswer`), else the question's own entry as it was last said.
    async fn earlier_peer(&self, thread: &ThreadId, question: &str) -> Option<Earlier> {
        let transcripts = self.transcripts.clone()?;
        let (of, question) = (thread.clone(), question.to_owned());
        let (asked, answer) = tokio::task::spawn_blocking(move || {
            let asked = transcripts
                .peers_of(&of)
                .ok()
                .and_then(|all| all.into_iter().map(|(_, entry)| entry).find(|entry| matches!(entry, EntryBody::PeerAsk { ask_id, direction: PeerDirection::Outgoing, .. } if *ask_id == question)));
            let answer = transcripts.peer_answers_of(&of).ok().and_then(|all| all.into_iter().find(|entry| matches!(entry, EntryBody::PeerAnswer { ask_id, .. } if *ask_id == question)));
            (asked, answer)
        })
        .await
        .ok()?;
        if let Some(EntryBody::PeerAnswer { peer_thread, answer, .. }) = answer {
            return Some(Earlier::Answered { by: peer_thread, answer });
        }
        match asked? {
            EntryBody::PeerAsk { peer_thread, state: PeerAskState::Answered, answer, .. } => Some(Earlier::Answered { by: peer_thread, answer: answer.unwrap_or_default() }),
            EntryBody::PeerAsk { peer_thread, state: PeerAskState::Ended, answer, .. } => Some(Earlier::Unanswered { by: peer_thread, why: answer.unwrap_or_else(|| "no answer".to_owned()) }),
            EntryBody::PeerAsk { peer_thread, .. } => Some(Earlier::Open { by: peer_thread }),
            _ => None,
        }
    }

    /// What keeps the thread asked from `peer`'s question now
    /// ([`PeerTrouble`]). None where the record could not be read, or
    /// `thread` no longer sees the thread it asked (sealed off since): a
    /// turn's reason is told only to one that may read it.
    async fn peer_trouble(&self, thread: &ThreadId, peer: &PeerOp) -> Option<PeerTrouble> {
        let (way, asked) = (self.way.as_ref()?, peer.peer.clone()?);
        let (actor, question) = (Actor::Thread { thread: thread.clone() }, peer.question.clone());
        way.record
            .read(move |store| {
                let Some(trouble) = store.find::<Thread>(asked.as_str())?.and_then(|row| PeerTrouble::of(&row, &question)) else { return Ok(None) };
                let sees = store.sees_thread_ids(&actor, std::slice::from_ref(&asked)).is_ok_and(|seen| seen.contains(&asked));
                Ok(sees.then_some(trouble))
            })
            .await
            .ok()
            .flatten()
    }

    /// How a question still open stands: the uniform `still_running`, and,
    /// where the thread asked could not start on it, `why` and its
    /// `peer_state`.
    fn peer_still_open(&self, peer: &PeerOp) -> Value {
        let mut said = json!({
            "status": "still_running",
            "op": peer_handle(&peer.question),
            "question": peer.question,
            "kind": "peer_ask",
            "peer": peer.peer,
            "elapsed_ms": peer.asked_at.map(|at| u64::try_from(self.now().saturating_sub(at)).unwrap_or(0)),
            "auto_deliver": true,
            "can_wait": true,
            "can_cancel": true,
            "note": if peer.trouble.is_some() { PEER_NOT_STARTED } else { PEER_STILL_OPEN },
        });
        if let Some(trouble) = &peer.trouble {
            said["peer_state"] = json!(trouble.state);
            said["why"] = json!(trouble.why);
        }
        said
    }

    /// How a question settled, and whether its thread had it already.
    fn peer_settled(question: &str, outcome: PeerOutcome, already: bool) -> Value {
        let (status, by, more) = match outcome {
            PeerOutcome::Answered { by, text } => ("answered", by, json!({ "answer": text })),
            PeerOutcome::Unanswered { by, text } => ("unanswered", by, json!({ "why": text })),
            // Never settled for an `op_wait`: the question stays open.
            PeerOutcome::Waited { why } => ("still_running", String::new(), json!({ "why": why })),
        };
        let mut said = json!({ "status": status, "op": peer_handle(question), "question": question, "kind": "peer_ask", "by": by, "already_delivered": already });
        if let (Some(said), Value::Object(more)) = (said.as_object_mut(), more) {
            said.extend(more);
        }
        said
    }

    /// What came back for `question`, taken by a call of `thread` that
    /// answers with it: one the record queued as a message for the thread
    /// (its asking turn was over) has that message let go
    /// (`hub.peer_observed`), so it is told once. Whether the thread had it
    /// already: a turn took the message first, or it reached the thread
    /// another way. It is the call's last await, and never sent for a call
    /// given up: a duplicate is better than a loss. One narrow window
    /// stays, as with `hub.job_observed`: should the node give the call up
    /// after the record accepted the command, before the call answers, the
    /// message is gone and the answer unsaid
    /// (`itm_01MA9JJHZ33TDWGEY2SABJDS5B`). Once the record let it go
    /// (`Done`), the kept outcome is no longer marked queued, so a later
    /// call never sends the command again.
    async fn observe_peer(&self, thread: &ThreadId, question: &str, taken: &TakenPeer, held: &Held<'_>) -> bool {
        if !taken.queued || held.given_up() {
            return taken.already;
        }
        let Some(way) = &self.way else { return taken.already };
        let command = pill_proto::Command::HubPeerObserved(pill_proto::command::PeerObserved { asker: thread.clone(), question: question.to_owned() });
        match way.record.hub(self.send_id("op-peer-observed", question, thread), command).await {
            Ok(applied) if matches!(applied.output, Output::Done) => {
                self.peer_waits.mark_queued_observed(thread, question);
                false
            }
            Ok(_) => true,
            Err(err) => {
                eprintln!("pill-hub: the answer to question {question}, answered to a wait of thread {thread}, could not be noted: {err:?}");
                taken.already
            }
        }
    }

    /// Withdraws peer question `id` of `thread` (`op_cancel`): it leaves
    /// the peer's open questions and comes back unanswered, never steered
    /// into the asker. One settled already is said as it ended. A call
    /// given up takes nothing: an answer that came first goes to the
    /// thread as it would have.
    async fn cancel_peer(&self, thread: &ThreadId, id: &str, reason: Option<String>, held: &Held<'_>) -> Result<Value, String> {
        let settled = |said: Value, cancelled: bool| {
            let mut said = said;
            if let Some(said) = said.as_object_mut() {
                said.insert("cancelled".into(), json!(cancelled));
                if !cancelled {
                    said.insert("already_settled".into(), json!(true));
                }
            }
            said
        };
        let peer = match self.attach_peer(thread, id).await? {
            Handle::Said(said) => return Ok(settled(with_delivered(said, true), false)),
            Handle::Peer(peer) => peer,
            _ => return Err(no_such(id)),
        };
        let cancelling = json!({ "status": "cancelling", "op": id, "question": peer.question, "kind": "peer_ask", "cancelled": true });
        if !held.given_up() {
            if let Some(taken) = peer.watch.take() {
                let already = self.observe_peer(thread, &peer.question, &taken, held).await;
                let (outcome, _) = taken.delivered();
                return Ok(settled(Self::peer_settled(&peer.question, outcome, already), false));
            }
        }
        let Some(way) = self.way.clone() else { return Err(no_such(id)) };
        let command = pill_proto::Command::HubCancelPeer(pill_proto::command::CancelPeer { asker: thread.clone(), question: peer.question.clone(), reason });
        let withdrawn = match way.record.hub(self.send_id("op-cancel", &peer.question, thread), command).await {
            Ok(applied) => matches!(applied.output, Output::Done),
            Err(Rejected::NotFound { .. }) => false,
            Err(rejected) => return Err(crate::tools::refusal(&rejected)),
        };
        // Its outcome (the withdrawal, or what came back first) settles
        // here once the runner has it.
        let mut settles = peer.watch.receiver();
        tokio::select! {
            _ = tokio::time::timeout(CANCEL_SETTLES, settles.wait_for(|settled| *settled)) => {}
            () = held.gone() => {}
        }
        // Given up: nothing is taken (one that came first goes back to the
        // runner as its watch goes).
        if held.given_up() {
            return Ok(cancelling);
        }
        match peer.watch.take() {
            Some(taken) if withdrawn => {
                taken.delivered();
                Ok(json!({ "status": "cancelled", "op": id, "question": peer.question, "kind": "peer_ask", "cancelled": true }))
            }
            Some(taken) => {
                let already = self.observe_peer(thread, &peer.question, &taken, held).await;
                let (outcome, _) = taken.delivered();
                Ok(settled(Self::peer_settled(&peer.question, outcome, already), false))
            }
            None if withdrawn => Ok(json!({ "status": "cancelled", "op": id, "question": peer.question, "kind": "peer_ask", "cancelled": true })),
            None => Ok(json!({ "status": "settling", "op": id, "question": peer.question, "kind": "peer_ask", "cancelled": false })),
        }
    }

    // ------------------------------------------------------------- the tools

    /// Waits on every operation named, each attached first (so none
    /// settling meanwhile is said into the thread instead), until any or
    /// all of them settle as `mode` says, the wait runs out or its call is
    /// given up. `any` is back for an outcome nobody has had yet, or once
    /// all have settled: one delivered already never answers a wait at
    /// once on its own, so the same wait called again waits for the rest.
    /// Waits on each one's settling alone: no polling.
    async fn wait(&self, thread: &ThreadId, held: &Held<'_>, arguments: &Value) -> Result<Value, String> {
        let asked = parse_wait(arguments)?;
        // A node older than this waits on a call of a tool it does not
        // know no longer than any: answered first.
        let wait = self.consults.op_wait_cap(thread).map_or(asked.wait, |cap| asked.wait.min(cap));
        self.wait_for(thread, WaitFor { wait, ..asked }, held).await
    }

    async fn wait_for(&self, thread: &ThreadId, asked: WaitFor, held: &Held<'_>) -> Result<Value, String> {
        let mut handles = Vec::with_capacity(asked.ids.len());
        for id in &asked.ids {
            handles.push(self.attach(thread, id).await?);
        }
        let until = tokio::time::Instant::now() + asked.wait;
        loop {
            for handle in &mut handles {
                self.refresh(thread, handle, false).await?;
            }
            none_gone(&handles)?;
            let settled = handles.iter().filter(|handle| handle.settled()).count();
            let enough = settled == handles.len() || (asked.mode == Mode::Any && handles.iter().any(Handle::undelivered));
            if enough || held.given_up() {
                break;
            }
            let pending: Vec<_> = handles.iter().filter_map(Handle::pending).collect();
            if pending.is_empty() {
                break;
            }
            tokio::select! {
                _ = futures_util::future::select_all(pending) => {}
                () = tokio::time::sleep_until(until) => break,
                () = held.gone() => break,
            }
        }
        let answers = self.answers(thread, &mut handles, held).await?;
        if asked.single {
            return Ok(answers.into_iter().next().unwrap_or(Value::Null));
        }
        let settled = answers.iter().filter(|answer| answer["status"] != "still_running").count();
        Ok(json!({
            "mode": match asked.mode { Mode::Any => "any", Mode::All => "all" },
            "settled": settled,
            "running": answers.len() - settled,
            "ops": answers,
        }))
    }

    /// What a wait answers of each operation: its outcome, taken (and
    /// whether it was delivered already), or how it stands. Cut short
    /// anywhere (its node gave the call up), nothing is lost:
    /// 1. everything is read first (each job read again, then an ended
    ///    one's output), taking nothing;
    /// 2. peers' answers are taken, each held to go back to the runner
    ///    should the call be cut short before it answers;
    /// 3. ended jobs' ends are counted told (`hub.job_observed`), then
    ///    peers' answers the record queued for the thread are let go
    ///    (`hub.peer_observed`): the last of the call's awaits;
    /// 4. consults' outcomes are taken, with no await after.
    ///
    /// A call given up takes and tells nothing: the thread is told it all
    /// as it would have been (a duplicate is better than a loss). So does
    /// one a job of which, read again, is none of the thread's any more: it
    /// is refused whole, as a wait that names it now is; and one a job told
    /// to the thread of which could not be read again.
    async fn answers(&self, thread: &ThreadId, handles: &mut [Handle], held: &Held<'_>) -> Result<Vec<Value>, String> {
        for handle in handles.iter_mut() {
            self.refresh(thread, handle, true).await?;
        }
        none_gone(handles)?;
        let mut answers = vec![Value::Null; handles.len()];
        let mut ended = Vec::new();
        for (at, handle) in handles.iter().enumerate() {
            match handle {
                Handle::Said(said) => answers[at] = with_delivered(said.clone(), true),
                Handle::Job(job) if job.row.state.ended() => ended.push((at, self.job_ended(job).await)),
                Handle::Job(job) => answers[at] = self.job_still_running(thread, job),
                Handle::Consult(_) | Handle::Peer(_) => {}
            }
        }
        let mut peers = Vec::new();
        for (at, handle) in handles.iter().enumerate() {
            if let Handle::Peer(peer) = handle {
                // Given up: not taken, so its watch hands it back as it goes.
                let taken = if held.given_up() { None } else { peer.watch.take() };
                match taken {
                    Some(taken) => peers.push((at, peer.question.clone(), taken)),
                    None => answers[at] = self.peer_still_open(peer),
                }
            }
        }
        for (at, said) in ended {
            let Handle::Job(job) = &handles[at] else { continue };
            let already = if held.given_up() { !job.undelivered } else { self.observe(thread, job).await };
            answers[at] = with_delivered(said, already);
        }
        let mut observed = Vec::with_capacity(peers.len());
        for (at, question, taken) in peers {
            let already = self.observe_peer(thread, &question, &taken, held).await;
            observed.push((at, question, taken, already));
        }
        let given_up = held.given_up();
        for (at, handle) in handles.iter().enumerate() {
            if let Handle::Consult(waiter) = handle {
                // Given up: not taken, so the consult says it into its
                // thread itself as its waiter goes.
                let taken = if given_up { None } else { waiter.take() };
                answers[at] = match taken {
                    Some((said, already)) => with_delivered(said, already),
                    None => self.consults.still_running(waiter.op()),
                };
            }
        }
        self.answer_peers(handles, &mut answers, observed, given_up);
        Ok(answers)
    }

    /// The peers' answers a wait took ([`HubOps::answers`]), each with
    /// whether it was delivered already as the record said
    /// ([`HubOps::observe_peer`]), answered now unless its call was given up
    /// meanwhile (during the awaits after they were taken): then what was
    /// taken goes back to the runner as it is dropped, and each question is
    /// said as it stands, still open, never left as nothing (#25899 Minor 1).
    fn answer_peers(&self, handles: &[Handle], answers: &mut [Value], observed: Vec<(usize, String, TakenPeer, bool)>, given_up: bool) {
        for (at, question, taken, already) in observed {
            if given_up {
                drop(taken);
                if let Handle::Peer(peer) = &handles[at] {
                    answers[at] = self.peer_still_open(peer);
                }
            } else {
                let (outcome, _) = taken.delivered();
                answers[at] = Self::peer_settled(&question, outcome, already);
            }
        }
    }

    async fn cancel(&self, thread: &ThreadId, held: &Held<'_>, arguments: &Value) -> Result<Value, String> {
        let (id, reason, close) = parse_cancel_closing(arguments)?;
        match Kind::of(&id) {
            Some(Kind::Consult) => self.consults.cancel_op(thread, &id, reason.as_deref(), close).await,
            Some(Kind::Job) => self.cancel_job(thread, &id, held).await,
            Some(Kind::PeerAsk) => self.cancel_peer(thread, &id, reason, held).await,
            None => Err(format!("{id} is no operation handle")),
        }
    }
}

/// Refuses a wait one of whose jobs is no operation of its thread's any
/// more ([`JobOp::gone`]), word for word as one that never was.
fn none_gone(handles: &[Handle]) -> Result<(), String> {
    match handles.iter().find_map(|handle| if let Handle::Job(job) = handle { job.gone.then_some(&job.id) } else { None }) {
        Some(id) => Err(no_such(id.as_str())),
        None => Ok(()),
    }
}

/// How long a `job_start` waits on its job's end: `wait`, held to what an
/// `op_wait` may be (`op_cap`) and to what the thread's node waits on the
/// call (`job_cap`, [`crate::consult::job_wait_cap_for`]).
pub fn job_wait_capped(wait: Duration, op_cap: Option<Duration>, job_cap: Option<Duration>) -> Duration {
    [op_cap, job_cap].into_iter().flatten().fold(wait, Duration::min)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tools_are_lean_and_name_no_workspace_state() {
        for spec in specs() {
            let bytes = serde_json::to_vec(&spec).unwrap().len();
            assert!(bytes <= 1_024, "{}: {bytes} bytes", spec.name);
            assert_eq!(crate::tools::compact_schema(spec.input.clone()), spec.input, "already compact");
            let text = spec.input.to_string();
            for leak in ["claude", "gpt", "rol_", "thr_"] {
                assert!(!text.contains(leak), "{leak} in {text}");
            }
        }
        assert_eq!(specs().iter().map(|spec| (spec.name.as_str(), spec.reads)).collect::<Vec<_>>(), [(WAIT, true), (CANCEL, false)]);
        assert_eq!(specs()[0].input["properties"]["ids"]["maxItems"].as_u64(), Some(IDS_MOST as u64), "the schema says the most too");
    }

    /// A job read again says how it stands now, or is gone. Where it could
    /// not be read, a thread's own is as last read; another's, told to it,
    /// is an error saying neither how it stood nor that it never was.
    #[test]
    fn a_told_job_that_cannot_be_read_again_is_an_error_never_what_was_read_before() {
        let (own, other): (ThreadId, ThreadId) = ("thr_01JD0000000000000000000001".parse().unwrap(), "thr_01JD0000000000000000000002".parse().unwrap());
        let row = |state: &str| -> Job { serde_json::from_value(json!({ "id": "job_01JD0000000000000000000003", "thread": own, "command": "make", "state": state, "exit_code": 7, "notify_thread": other, "rev": 1, "created_rev": 1 })).unwrap() };
        let op = || JobOp { id: row("done").id, watch: None, row: row("done"), undelivered: true, gone: false };
        let failed = || Err("disk I/O error".to_owned());

        let mut told = op();
        let why = told.read_again(&other, failed()).unwrap_err();
        assert_eq!(why, "operation job_01JD0000000000000000000003 could not be checked just now: try again");
        assert!(!told.gone, "never said not to be there");
        let mut its = op();
        assert_eq!(its.read_again(&own, failed()), Ok(()));
        assert!(its.row == row("done") && its.undelivered && !its.gone, "its own, as last read");

        for thread in [&own, &other] {
            let mut job = op();
            assert_eq!(job.read_again(thread, Ok(Some((row("failed"), false)))), Ok(()));
            assert!(job.row == row("failed") && !job.undelivered && !job.gone);
            assert_eq!(job.read_again(thread, Ok(None)), Ok(()));
            assert!(job.gone);
        }
    }

    #[test]
    fn a_wait_names_one_or_several_handles_and_is_held_to_its_bounds() {
        let one = parse_wait(&json!({ "id": " cst_1 " })).unwrap();
        assert_eq!(one, WaitFor { ids: vec!["cst_1".into()], single: true, wait: WAIT_DEFAULT, mode: Mode::Any });
        let several = parse_wait(&json!({ "ids": ["cst_1", "cst_2", "cst_1"], "mode": "ALL", "wait_ms": 1 })).unwrap();
        assert_eq!(several, WaitFor { ids: vec!["cst_1".into(), "cst_2".into()], single: false, wait: WAIT_LEAST, mode: Mode::All }, "each once, in order");
        assert_eq!(parse_wait(&json!({ "ids": ["cst_1"], "wait_ms": 9_000_000 })).unwrap().wait, WAIT_MOST);
        assert_eq!(parse_wait(&json!({ "ids": ["cst_1", "cst_2"] })).unwrap().mode, Mode::Any, "any by default");
        let many: Vec<String> = (0..=IDS_MOST).map(|n| format!("cst_{n}")).collect();
        for (args, said) in [
            (json!({}), "`id` or `ids` is needed"),
            (Value::Null, "`id` or `ids` is needed"),
            (json!({ "id": "cst_1", "ids": ["cst_2"] }), "not both"),
            (json!({ "ids": [] }), "names no operation"),
            (json!({ "ids": "cst_1" }), "a list"),
            (json!({ "ids": many }), "at most 16"),
            (json!({ "ids": vec!["cst_1"; IDS_MOST + 1] }), "at most 16"),
            (json!({ "id": "" }), "as text"),
            (json!({ "id": 5 }), "as text"),
            (json!({ "id": "run_1" }), "no operation handle"),
            (json!({ "id": "pa_" }), "no operation handle"),
            (json!({ "id": "cst_1", "wait_ms": -5 }), "`wait_ms`"),
            (json!({ "id": "cst_1", "mode": "some" }), "\"any\" or \"all\""),
            (json!(["cst_1"]), "an object"),
        ] {
            let why = parse_wait(&args).unwrap_err();
            assert!(why.contains(said), "{args}: {why}");
        }
        assert_eq!(parse_cancel(&json!({ "id": "cst_1", "reason": "  done  " })).unwrap(), ("cst_1".into(), Some("done".into())));
        assert_eq!(parse_cancel(&json!({ "id": "cst_1", "reason": "" })).unwrap(), ("cst_1".into(), None));
        assert_eq!(parse_cancel(&json!({ "id": "cst_1", "reason": "x".repeat(900) })).unwrap().1.map(|r| r.len()), Some(REASON_MOST));
        assert!(parse_cancel(&json!({})).unwrap_err().contains("`id` is needed"));
        assert_eq!(parse_cancel(&json!({ "id": "pa_1" })).unwrap(), ("pa_1".into(), None), "a peer question's handle");
        assert!(parse_cancel(&json!({ "id": "q_1" })).unwrap_err().contains("no operation handle"));
        assert_eq!(parse_cancel_closing(&json!({ "id": "cst_1" })).unwrap(), ("cst_1".into(), None, true), "a consult's session closed by default");
        assert!(!parse_cancel_closing(&json!({ "id": "cst_1", "close_session": false })).unwrap().2);
        assert!(parse_cancel_closing(&json!({ "id": "cst_1", "close_session": "no" })).unwrap_err().contains("`close_session`"));
        assert_eq!(Kind::of("cst_abc"), Some(Kind::Consult));
        assert_eq!(Kind::of("job_01ARZ3NDEKTSV4RRFFQ69G5FAV"), Some(Kind::Job));
        assert_eq!(Kind::of("pa_01ARZ3NDEKTSV4RRFFQ69G5FAV"), Some(Kind::PeerAsk));
        assert_eq!((Kind::of("job_"), Kind::of("pa_"), Kind::of("cst_"), Kind::of("01ARZ3NDEKTSV4RRFFQ69G5FAV")), (None, None, None, None), "a prefix alone names nothing");
        assert_eq!(peer_handle("01ARZ3NDEKTSV4RRFFQ69G5FAV"), "pa_01ARZ3NDEKTSV4RRFFQ69G5FAV", "the record's bare id, wrapped");
        let mixed = parse_wait(&json!({ "ids": ["cst_1", "job_01ARZ3NDEKTSV4RRFFQ69G5FAV", "pa_01ARZ3NDEKTSV4RRFFQ69G5FAV"], "mode": "all" })).unwrap();
        assert_eq!(mixed.ids.len(), 3, "every kind in one wait");
    }

    /// `op` (what `job_start` and `consult_model` call the handle they
    /// answer) and `timeout_ms` (`consult_model`'s older name) are read by
    /// `op_wait` as `id` and `wait_ms`, held to the same checks, and never
    /// advertised; `op_cancel` takes neither.
    #[test]
    fn a_wait_reads_op_and_timeout_ms_as_its_own_names_and_a_cancel_never_does() {
        let job = "job_01ARZ3NDEKTSV4RRFFQ69G5FAV";
        let secs = Duration::from_secs;
        let one = |wait| WaitFor { ids: vec![job.into()], single: true, wait, mode: Mode::Any };
        for (args, read) in [
            (json!({ "op": job }), one(WAIT_DEFAULT)),
            (json!({ "op": format!(" {job} "), "id": null, "ids": null }), one(WAIT_DEFAULT)),
            (json!({ "id": job, "op": null }), one(WAIT_DEFAULT)),
            (json!({ "id": job, "timeout_ms": 45_000 }), one(secs(45))),
            (json!({ "op": job, "timeout_ms": 600_000 }), one(WAIT_DEFAULT)),
            (json!({ "op": job, "timeout_ms": 1 }), one(WAIT_LEAST)),
            (json!({ "op": job, "timeout_ms": 9_000_000 }), one(WAIT_DEFAULT)),
            (json!({ "id": job, "timeout_ms": 600_000 }), one(WAIT_DEFAULT)),
            (json!({ "op": job, "wait_ms": 600_000 }), one(WAIT_MOST)),
            (json!({ "op": job, "timeout_ms": 45_000, "wait_ms": 90_000 }), one(secs(90))),
            (json!({ "op": job, "timeout_ms": 45_000, "wait_ms": null }), one(secs(45))),
        ] {
            assert_eq!(parse_wait(&args).unwrap_or_else(|why| panic!("{args}: {why}")), read, "{args}");
        }
        for (args, said) in [
            (json!({ "op": job, "id": job }), "not `op` beside it"),
            (json!({ "op": job, "ids": [job] }), "not `op` beside it"),
            (json!({ "op": 5 }), "`op` is an operation's handle, as text"),
            (json!({ "op": [job] }), "`op` is an operation's handle, as text"),
            (json!({ "op": "" }), "`op` is an operation's handle, as text"),
            (json!({ "op": "run_1" }), "no operation handle"),
            (json!({ "op": job, "timeout_ms": -5 }), "`timeout_ms`"),
            (json!({ "op": job, "timeout_ms": "soon", "wait_ms": 9_000 }), "`timeout_ms`"),
        ] {
            let why = parse_wait(&args).unwrap_err();
            assert!(why.contains(said), "{args}: {why}");
        }
        // Naming nothing says how it is called, and what it did not read.
        let why = parse_wait(&json!({ "handle": job, "wait_ms": 9_000, "until": 1 })).unwrap_err();
        assert!(why.starts_with("`id` or `ids` is needed") && why.ends_with("Expected: op_wait({id | ids, wait_ms})"), "{why}");
        assert!(why.contains("`handle`, `until` are no arguments of `op_wait`") && !why.contains("`wait_ms`"), "{why}");
        assert!(parse_wait(&json!({ "job": job })).unwrap_err().contains("`job` is no argument of `op_wait`"));
        assert!(!parse_wait(&json!({ "timeout_ms": 9_000 })).unwrap_err().contains("no argument"));
        assert!(parse_wait(&json!([job])).unwrap_err().ends_with(WAIT_EXPECTED));
        // A contact is held to its consults by whichever name it used.
        assert_eq!(contact_consults_only(WAIT, &json!({ "op": job })).unwrap_err(), CONTACT_CONSULTS_ONLY);
        assert!(contact_consults_only(WAIT, &json!({ "op": "cst_1" })).is_ok());
        // What stops work is never guessed.
        for args in [json!({ "op": job }), json!({ "op": job, "id": null }), json!({ "op": 5 })] {
            assert_eq!(parse_cancel(&args).unwrap_err(), "`op_cancel` takes no `op`: name the operation to stop as `id`", "{args}");
        }
        // The schemas name the canonical arguments alone.
        let keys = |spec: &ToolSpec| spec.input["properties"].as_object().unwrap().keys().cloned().collect::<std::collections::BTreeSet<_>>();
        let named = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect::<std::collections::BTreeSet<_>>();
        assert_eq!(keys(&specs()[0]), named(&["id", "ids", "wait_ms", "mode"]));
        assert_eq!(keys(&specs()[1]), named(&["id", "reason", "close_session"]));
    }

    /// However it says how long, a wait is held no longer than its node
    /// waits for it: a node reads `wait_ms` alone, [`WAIT_DEFAULT`] when it
    /// is not there (`op_wait_within` of the node's `tools.rs`, whose test
    /// holds it to the same), and gives the call up a grace after that.
    #[test]
    fn a_wait_is_never_held_past_what_its_node_waits_for_it() {
        let node_waits = |args: &Value| Duration::from_millis(args.get("wait_ms").and_then(Value::as_u64).unwrap_or(300_000).clamp(5_000, 600_000));
        let said = [None, Some(Value::Null), Some(json!(0)), Some(json!(1)), Some(json!(60_000)), Some(json!(300_000)), Some(json!(300_001)), Some(json!(600_000)), Some(json!(9_000_000))];
        for name in ["id", "op"] {
            for wait_ms in &said {
                for timeout_ms in &said {
                    let mut args = json!({ name: "cst_1" });
                    for (key, ms) in [("wait_ms", wait_ms), ("timeout_ms", timeout_ms)] {
                        if let Some(ms) = ms {
                            args[key] = ms.clone();
                        }
                    }
                    let held = parse_wait(&args).unwrap_or_else(|why| panic!("{args}: {why}")).wait;
                    assert!(held <= node_waits(&args), "{args}: held {held:?}, its node waits {:?}", node_waits(&args));
                }
            }
        }
    }

    /// A contact's conversation is refused both, whatever it names.
    #[tokio::test]
    async fn a_contact_is_refused_and_a_thread_sees_only_its_own() {
        let ops = HubOps::new(Arc::default());
        let thread = ThreadId::parse("thr_01JD0000000000000000000041").unwrap();
        let contact = AssistantCaller::Contact(pill_proto::Capabilities::preset(pill_proto::Tier::Trusted).unwrap().into());
        for tool in TOOLS {
            let (content, error) = ops.call(&thread, "c1", tool, &contact, &json!({ "id": "cst_1" })).await;
            assert!(content.is_empty() && error.as_deref() == Some(format!("`{tool}` is not one of this thread's tools").as_str()), "{error:?}");
            assert!(!crate::tools::allowed(tool, &contact));
            assert!(crate::tools::allowed(tool, &AssistantCaller::Worker { drafts_outward: false }), "{tool}: a worker's");
        }
        // None of this thread's: refused plainly, nothing named of another,
        // whatever its kind.
        for id in ["cst_1", "job_01ARZ3NDEKTSV4RRFFQ69G5FAV", "job_not-an-id", "pa_01ARZ3NDEKTSV4RRFFQ69G5FAV"] {
            for tool in TOOLS {
                let (_, error) = ops.call(&thread, "c2", tool, &AssistantCaller::Work, &json!({ "id": id })).await;
                assert_eq!(error, Some(format!("there is no operation {id} of this thread")), "{tool}");
            }
        }
        assert_eq!(ops.calls_kept(), 0, "a call held while it runs is let go with it");
    }

    /// A trusted contact's conversation that runs tools, as it reads now,
    /// waits on and stops its consults alone: a job's or a peer question's
    /// handle is refused before anything is attached, among others too; a
    /// consult's goes on to the thread's own (here none, so none of its).
    /// A contact of any other tier is refused both whatever it names.
    #[tokio::test]
    async fn a_trusted_contact_waits_on_and_stops_its_consults_alone() {
        let ops = HubOps::new(Arc::default());
        let thread = ThreadId::parse("thr_01JD0000000000000000000041").unwrap();
        let contact: pill_proto::Contact = serde_json::from_value(json!({ "id": "ctc_01M9MV59ZFFCCHJWXQKRVXBGDK", "name": "Rina", "rev": 1, "created_rev": 1 })).unwrap();
        let mut trusted = crate::tools::ContactCaller::of(&contact, false);
        trusted.tier = pill_proto::Tier::Trusted;
        trusted.caps = pill_proto::Capabilities { wiki: trusted.caps.wiki, ..pill_proto::Capabilities::preset(pill_proto::Tier::Trusted).unwrap() };
        assert!(trusted.trusted_subagents(), "the premise");
        let caller = AssistantCaller::Contact(trusted);
        for tool in TOOLS {
            assert!(crate::tools::allowed(tool, &caller), "{tool}");
            for args in [json!({ "id": "job_01ARZ3NDEKTSV4RRFFQ69G5FAV" }), json!({ "id": "pa_01ARZ3NDEKTSV4RRFFQ69G5FAV" })] {
                let (content, error) = ops.call(&thread, "c1", tool, &caller, &args).await;
                assert!(content.is_empty() && error.as_deref() == Some(CONTACT_CONSULTS_ONLY), "{tool} {args}: {error:?}");
            }
            let (_, error) = ops.call(&thread, "c2", tool, &caller, &json!({ "id": "cst_1" })).await;
            assert_eq!(error, Some("there is no operation cst_1 of this thread".to_owned()), "{tool}: a consult's goes on to its own");
        }
        let (_, error) = ops.call(&thread, "c3", WAIT, &caller, &json!({ "ids": ["cst_1", "job_01ARZ3NDEKTSV4RRFFQ69G5FAV"] })).await;
        assert_eq!(error.as_deref(), Some(CONTACT_CONSULTS_ONLY), "one job among consults refuses the wait");
        // Downgraded, read only, fine-tuned or blocked: refused both.
        for tier in [pill_proto::Tier::ReadOnly, pill_proto::Tier::Custom, pill_proto::Tier::Blocked] {
            let other = AssistantCaller::Contact(crate::tools::ContactCaller { tier, ..trusted });
            for tool in TOOLS {
                let (_, error) = ops.call(&thread, "c4", tool, &other, &json!({ "id": "cst_1" })).await;
                assert_eq!(error, Some(format!("`{tool}` is not one of this thread's tools")), "{tier:?} {tool}");
                assert!(!crate::tools::allowed(tool, &other), "{tier:?} {tool}");
            }
        }
        let tools_off = AssistantCaller::Contact(crate::tools::ContactCaller { caps: pill_proto::Capabilities { run_tools: false, ..trusted.caps }, ..trusted });
        assert!(!crate::tools::allowed(WAIT, &tools_off) && !crate::tools::allowed(CANCEL, &tools_off));
        assert_eq!(ops.calls_kept(), 0);
    }

    /// #25677 P1-1: a call given up (its node no longer waits, or its turn
    /// ended) is held given up, also when the give-up came before it was
    /// held; what is kept of it goes once it is done.
    #[tokio::test]
    async fn a_call_given_up_is_held_given_up_until_it_is_done() {
        let ops = HubOps::new(Arc::default());
        let thread = ThreadId::parse("thr_01JD0000000000000000000041").unwrap();
        let other = ThreadId::parse("thr_01JD0000000000000000000042").unwrap();
        {
            let held = ops.held(&thread, "c1").await;
            let theirs = ops.held(&other, "c1").await;
            assert!(!held.given_up());
            let waiting = async {
                held.gone().await;
                "gone"
            };
            let giving = async {
                tokio::time::sleep(Duration::from_millis(20)).await;
                ops.give_up(&thread, "c1");
                std::future::pending::<&str>().await
            };
            let first = tokio::time::timeout(Duration::from_secs(5), async { tokio::select! { said = waiting => said, said = giving => said } }).await;
            assert_eq!(first, Ok("gone"), "woken by the give-up");
            assert!(held.given_up() && !theirs.given_up(), "only that call");
            ops.turn_ended(&other, Some("turn-1"));
            assert!(theirs.given_up(), "a call whose turn is not known is given up by any turn's end of its thread");
        }
        assert_eq!(ops.calls_kept(), 0, "let go with the calls");
        ops.give_up(&thread, "early");
        assert!(ops.held(&thread, "early").await.given_up(), "given up before it was held");
        ops.call_done(&thread, "early");
        assert_eq!(ops.calls_kept(), 0);
    }

    /// #25677 P1-2: a `job_start`'s wait is held to what the thread's node
    /// waits on the call: a node that does not say `job_wait` (Phase 2's,
    /// which says `consult_detach`) is held to [`crate::consult::OLDER_NODE_MOST`].
    #[test]
    fn a_job_wait_is_held_to_what_its_node_waits() {
        use crate::consult::{job_wait_cap_for, OLDER_NODE_MOST};
        let asked = Duration::from_secs(120);
        assert_eq!(job_wait_capped(asked, None, job_wait_cap_for(true)), asked, "a node that says job_wait: as asked");
        assert_eq!(job_wait_capped(asked, None, job_wait_cap_for(false)), OLDER_NODE_MOST, "Phase 2: consult_detach alone");
        assert_eq!(job_wait_capped(asked, Some(OLDER_NODE_MOST), job_wait_cap_for(false)), OLDER_NODE_MOST, "older still");
        assert_eq!(job_wait_capped(Duration::from_secs(10), None, job_wait_cap_for(false)), Duration::from_secs(10), "a wait under the cap stays");
        assert!(pill_proto::wire::WIRE_FEATURES.contains(&pill_proto::wire::JOB_WAIT_FEATURE), "today's node says it");
    }

    /// `op_wait` on a peer question waits on its settling alone (no
    /// polling), takes it as the first to (`already_delivered: false`), and
    /// one settled before it watched is answered at once as delivered.
    #[tokio::test]
    async fn a_peer_question_is_waited_on_and_taken_once() {
        let ops = HubOps::new(Arc::default());
        let thread = ThreadId::parse("thr_01JD0000000000000000000041").unwrap();
        let waits = ops.peer_waits.clone();
        let settling = waits.clone();
        let asker = thread.clone();
        let watch = waits.watch_op(&thread, "q1");
        let fallback = crate::peer_waits::PeerFallback { asker: thread.clone(), question: "q1".into(), by: "thr_peer".into(), answered: true, text: "yes".into(), seq: 1, turn: None, routine: None };
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(30)).await;
            assert!(settling.settle_op(&asker, "q1", PeerOutcome::Answered { by: "thr_peer".into(), text: "yes".into() }, Some(fallback)), "watched: taken");
        });
        let handle = Handle::Peer(Box::new(PeerOp { question: "q1".into(), watch, peer: None, asked_at: None, trouble: None }));
        let mut pending = handle.pending().expect("not settled yet");
        tokio::time::timeout(Duration::from_secs(5), &mut pending).await.expect("woken by the settling");
        assert!(handle.settled() && handle.undelivered());
        let mut handles = vec![handle];
        let said = ops.answers(&thread, &mut handles, &ops.held(&thread, "c1").await).await.unwrap().remove(0);
        assert_eq!((said["status"].as_str(), said["answer"].as_str(), said["already_delivered"].as_bool(), said["op"].as_str()), (Some("answered"), Some("yes"), Some(false), Some("pa_q1")), "{said}");
        assert!(!handles[0].undelivered(), "taken");
        let again = ops.answers(&thread, &mut handles, &ops.held(&thread, "c2").await).await.unwrap().remove(0);
        assert_eq!(again["already_delivered"], json!(true), "the second to ask has it as delivered: {again}");
        drop(handles);
        assert_eq!(waits.ops_watched(), (0, 1), "nothing left watching; its outcome kept a while");
    }

    fn yes() -> PeerOutcome {
        PeerOutcome::Answered { by: "thr_peer".into(), text: "yes".into() }
    }

    /// itm_01MAMYXYKMW19SANMJBV07116A: a question closed in the record and
    /// not settled here yet, with no transcript to say so (its node keeps no
    /// such entries): one this hub knows its thread asked is given a moment
    /// and answered as it settles, by `op_wait` and `op_cancel` alike, never
    /// said to be none.
    #[tokio::test]
    async fn a_question_just_answered_is_waited_for_with_no_transcript() {
        let ops = HubOps::new(Arc::default());
        let thread = ThreadId::parse("thr_01JD0000000000000000000041").unwrap();
        for (question, tool, arguments) in [("q1", WAIT, json!({ "id": "pa_q1" })), ("q2", CANCEL, json!({ "id": "pa_q2" }))] {
            ops.peer_waits.note_asked(&thread, question);
            let (settling, asker) = (ops.peer_waits.clone(), thread.clone());
            let settles = tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(30)).await;
                settling.settle_op(&asker, question, yes(), None);
            });
            let (said, error) = ops.call(&thread, "c1", tool, &AssistantCaller::Work, &arguments).await;
            assert_eq!(error, None, "{tool}");
            let said: Value = serde_json::from_str(&said).unwrap();
            assert_eq!((said["status"].as_str(), said["answer"].as_str()), (Some("answered"), Some("yes")), "{tool}: {said}");
            settles.await.unwrap();
        }
        assert_eq!((ops.peer_waits.asked_kept(), ops.peer_waits.ops_watched()), (0, (0, 2)), "let go as they settled; nothing left watching");
    }

    /// The same, its runner behind for longer than that moment: the wait
    /// goes on for the outcome, still to come, and takes it.
    #[tokio::test(start_paused = true)]
    async fn a_question_its_runner_is_slow_to_settle_is_still_waited_on() {
        let ops = HubOps::new(Arc::default());
        let thread = ThreadId::parse("thr_01JD0000000000000000000041").unwrap();
        ops.peer_waits.note_asked(&thread, "q1");
        let (said, error) = ops.call(&thread, "c1", WAIT, &AssistantCaller::Work, &json!({ "id": "pa_q1", "wait_ms": 5_000 })).await;
        assert_eq!(error, None);
        let said: Value = serde_json::from_str(&said).unwrap();
        assert_eq!((said["status"].as_str(), said["op"].as_str()), (Some("still_running"), Some("pa_q1")), "{said}");
        let (settling, asker) = (ops.peer_waits.clone(), thread.clone());
        tokio::spawn(async move {
            tokio::time::sleep(SETTLE_GRACE * 8).await;
            settling.settle_op(&asker, "q1", yes(), None);
        });
        let (said, error) = ops.call(&thread, "c2", WAIT, &AssistantCaller::Work, &json!({ "id": "pa_q1", "wait_ms": 60_000 })).await;
        assert_eq!(error, None);
        let said: Value = serde_json::from_str(&said).unwrap();
        assert_eq!((said["status"].as_str(), said["answer"].as_str()), (Some("answered"), Some("yes")), "{said}");
    }

    /// One never asked, or asked by another thread, is none at all at once:
    /// no moment is given it. Time is paused, so any wait would show.
    #[tokio::test(start_paused = true)]
    async fn a_question_not_this_threads_is_refused_at_once() {
        let ops = HubOps::new(Arc::default());
        let (thread, other) = (ThreadId::parse("thr_01JD0000000000000000000041").unwrap(), ThreadId::parse("thr_01JD0000000000000000000042").unwrap());
        ops.peer_waits.note_asked(&other, "q1");
        let asked = tokio::time::Instant::now();
        for id in ["pa_q1", "pa_unknown"] {
            for tool in TOOLS {
                let (_, error) = ops.call(&thread, "c1", tool, &AssistantCaller::Work, &json!({ "id": id })).await;
                assert_eq!(error, Some(format!("there is no operation {id} of this thread")), "{tool}");
            }
        }
        assert_eq!(asked.elapsed(), Duration::ZERO, "no wait");
        assert_eq!((ops.peer_waits.asked_kept(), ops.peer_waits.ops_watched()), (1, (0, 0)), "the other thread's is still kept; nothing left watching");
    }

    /// #25677 P2-2: a question that settled before this hub kept it (the
    /// hub restarted, or let it go long since) is read from its asker's
    /// transcript, settled, at once or after a moment: answered where an
    /// answer came with no turn waiting (its `PeerAnswer`; the question's
    /// own entry stays `Sent`), and said settled before where its entry was
    /// left open (`TimedOut`). Neither waits out `wait_ms`, and `op_cancel`
    /// says each as it ended; one never asked is none at all.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_question_settled_before_this_hub_kept_it_is_read_from_the_transcript() {
        use pill_proto::transcript::PeerArrival;
        use pill_proto::wire::EntryFrame;
        use pill_proto::{IdGen, NodeId};
        let dir = std::env::temp_dir().join(format!("pill-hub-ops-earlier-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut ids = IdGen::new();
        let node: NodeId = ids.id(1);
        let (asker, peer): (ThreadId, ThreadId) = (ids.id(1), ids.id(1));
        let outbox = crate::outbox::Outbox::with_bound(16);
        let (line, _out) = outbox.line();
        outbox.put(&node, 1, line);
        let (marks, _marks) = tokio::sync::mpsc::unbounded_channel();
        let grouping = crate::transcripts::Grouping { every: Duration::from_millis(5), most: 1_000, backlog: 10_000 };
        let transcripts = Transcripts::open(&dir.join("transcripts.db"), grouping, outbox, marks).unwrap();
        let ask = |id: &str, state: PeerAskState| EntryBody::PeerAsk {
            ask_id: id.into(),
            direction: PeerDirection::Outgoing,
            peer_thread: peer.clone(),
            peer_label: "Peer".into(),
            peer_role: None,
            question: format!("Question {id}?"),
            blocking: false,
            asked_at: Some(5),
            wait_ms: None,
            woke: false,
            state,
            answer: None,
            answered_at: None,
        };
        let answer = EntryBody::PeerAnswer { ask_id: "q1".into(), peer_thread: peer.clone(), peer_label: "Peer".into(), arrival: PeerArrival::Async, answer: "release/2.4".into() };
        for (seq, block, entry) in [(1, 20, ask("q1", PeerAskState::Sent)), (2, 21, answer), (3, 22, ask("q2", PeerAskState::TimedOut))] {
            let piece = EntryFrame { thread: asker.clone(), seq, at: 1_000 + seq as i64, block, open: false, entry: Some(entry), detail: None, turn: None, ask: None, retract: false };
            transcripts.take(&node, &piece);
            transcripts.write(&node, piece).await;
        }
        transcripts.flush().await;
        let ops = HubOps { transcripts: Some(transcripts), ..HubOps::new(Arc::default()) };
        let asked = std::time::Instant::now();
        let (said, error) = ops.call(&asker, "c1", WAIT, &AssistantCaller::Work, &json!({ "ids": ["pa_q1", "pa_q2"], "mode": "all", "wait_ms": 300_000 })).await;
        assert_eq!(error, None);
        assert!(asked.elapsed() < Duration::from_secs(5), "never waits out its wait: {:?}", asked.elapsed());
        let said: Value = serde_json::from_str(&said).unwrap();
        assert_eq!((said["settled"].as_u64(), said["running"].as_u64()), (Some(2), Some(0)), "{said}");
        let (one, two) = (&said["ops"][0], &said["ops"][1]);
        assert_eq!((one["status"].as_str(), one["answer"].as_str(), one["already_delivered"].as_bool(), one["by"].as_str()), (Some("answered"), Some("release/2.4"), Some(true), Some(peer.as_str())), "{said}");
        assert_eq!((two["status"].as_str(), two["why"].as_str(), two["already_delivered"].as_bool()), (Some("unanswered"), Some(PEER_SETTLED_BEFORE), Some(true)), "{said}");
        for id in ["pa_q1", "pa_q2"] {
            let (said, error) = ops.call(&asker, "c2", CANCEL, &AssistantCaller::Work, &json!({ "id": id })).await;
            assert_eq!(error, None, "{id}");
            let said: Value = serde_json::from_str(&said).unwrap();
            assert_eq!((said["cancelled"].as_bool(), said["already_settled"].as_bool()), (Some(false), Some(true)), "{id}: {said}");
        }
        let (_, error) = ops.call(&peer, "c3", WAIT, &AssistantCaller::Work, &json!({ "id": "pa_q1" })).await;
        assert_eq!(error.as_deref(), Some("there is no operation pa_q1 of this thread"), "the asker's alone");
        let (_, error) = ops.call(&asker, "c4", WAIT, &AssistantCaller::Work, &json!({ "id": "pa_q9" })).await;
        assert_eq!(error.as_deref(), Some("there is no operation pa_q9 of this thread"), "never asked");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// itm_01MAKYG3YXTHEA4PNWHCNDEAEQ: a question whose thread could not
    /// start on it is still open, and says why; one that thread took, or
    /// whose last turn is not about it, says nothing of it.
    #[tokio::test]
    async fn a_question_its_thread_could_not_start_on_says_why() {
        const UNREACHED: &str = "the sandbox at sbx-1.boat.dev did not open its WebSocket: HTTP error: 502 Bad Gateway";
        let (asker, id) = ("thr_01JD0000000000000000000041", "thr_01JD0000000000000000000042");
        let peer = |state: &str, queued: bool, last: Value| -> Thread {
            let waiting = if queued { json!([{ "id": "q1", "text": "Which port?", "by": { "kind": "thread", "thread": asker }, "at": 1_000 }]) } else { json!([]) };
            serde_json::from_value(json!({
                "id": id, "title": "Peer", "state": state, "origin": { "kind": "import", "from": "a test" }, "rev": 0, "created_rev": 0,
                "peer_questions": [{ "id": "q1", "from": asker, "text": "Which port?", "at": 1_000, "blocking": true }],
                "queued": waiting,
                "last_turn": last,
            }))
            .unwrap()
        };
        let over = |how: &str, at: i64, reason: Option<&str>| json!({ "turn": "trn_01JD0000000000000000000001", "how": how, "reason": reason, "at": at });

        let parked = PeerTrouble::of(&peer("warm", true, over("interrupted", 2_000, Some(UNREACHED))), "q1").expect("not started on");
        assert_eq!(parked, PeerTrouble { state: "warm", why: format!("the asked thread's last turn was interrupted before it took the question: {UNREACHED}") });
        let again = PeerTrouble::of(&peer("running", true, over("interrupted", 2_000, Some(UNREACHED))), "q1").expect("tried again, not taken yet");
        assert_eq!(again.state, "running");
        let failed = PeerTrouble::of(&peer("warm", true, over("failed", 1_000, None)), "q1").expect("failed");
        assert_eq!(failed.why, "the asked thread's last turn failed before it took the question");
        let long = PeerTrouble::of(&peer("warm", true, over("failed", 2_000, Some(&"x ".repeat(5_000)))), "q1").unwrap();
        assert!(long.why.chars().count() <= PEER_WHY_MOST + 100, "cut short: {}", long.why.len());

        for (what, row, question) in [
            ("its node took it", peer("running", false, over("interrupted", 2_000, Some(UNREACHED))), "q1"),
            ("ended before it was asked", peer("running", true, over("interrupted", 999, Some(UNREACHED))), "q1"),
            ("ended well", peer("queued", true, over("completed", 2_000, None)), "q1"),
            ("never ran", peer("running", true, Value::Null), "q1"),
            ("another question", peer("warm", true, over("failed", 2_000, None)), "q2"),
        ] {
            assert_eq!(PeerTrouble::of(&row, question), None, "{what}");
        }

        let ops = HubOps::new(Arc::default());
        let thread = ThreadId::parse(asker).unwrap();
        let mut op = PeerOp { question: "q1".into(), watch: ops.peer_waits.watch_op(&thread, "q1"), peer: ThreadId::parse(id).ok(), asked_at: Some(1_000), trouble: Some(parked.clone()) };
        let said = ops.peer_still_open(&op);
        assert_eq!((said["status"].as_str(), said["can_cancel"].as_bool(), said["peer_state"].as_str()), (Some("still_running"), Some(true), Some("warm")), "open all the same: {said}");
        assert_eq!((said["why"].as_str(), said["note"].as_str()), (Some(parked.why.as_str()), Some(PEER_NOT_STARTED)), "{said}");
        op.trouble = None;
        let said = ops.peer_still_open(&op);
        assert_eq!((said.get("why"), said.get("peer_state"), said["note"].as_str()), (None, None, Some(PEER_STILL_OPEN)), "{said}");
    }

    /// #25677 P2-1: a wait whose call was given up takes nothing: the
    /// peer's answer it held goes back to the runner as its watch goes.
    #[tokio::test]
    async fn a_wait_given_up_takes_nothing_and_hands_it_back() {
        let ops = HubOps::new(Arc::default());
        let thread = ThreadId::parse("thr_01JD0000000000000000000041").unwrap();
        let handed = Arc::new(std::sync::Mutex::new(Vec::new()));
        let into = handed.clone();
        ops.peer_waits.set_fallback(move |fallback| into.lock().unwrap().push(fallback));
        let watch = ops.peer_waits.watch_op(&thread, "q1");
        let fallback = crate::peer_waits::PeerFallback { asker: thread.clone(), question: "q1".into(), by: "thr_peer".into(), answered: true, text: "yes".into(), seq: 1, turn: None, routine: None };
        assert!(ops.peer_waits.settle_op(&thread, "q1", PeerOutcome::Answered { by: "thr_peer".into(), text: "yes".into() }, Some(fallback.clone())));
        let mut handles = vec![Handle::Peer(Box::new(PeerOp { question: "q1".into(), watch, peer: None, asked_at: None, trouble: None }))];
        ops.give_up(&thread, "c1");
        let said = ops.answers(&thread, &mut handles, &ops.held(&thread, "c1").await).await.unwrap().remove(0);
        assert_eq!(said["status"], "still_running", "nothing taken: {said}");
        assert!(handed.lock().unwrap().is_empty(), "still watched");
        drop(handles);
        assert_eq!(*handed.lock().unwrap(), vec![fallback], "handed back as the wait let go");
    }

    /// #25899 Minor 1: a give-up that lands after a wait took a peer's
    /// answer (during its `hub.job_observed` awaits) says the question
    /// still open, never `null` (which `settled` would count settled), and
    /// hands what it took back to the runner.
    #[tokio::test]
    async fn a_peer_taken_then_given_up_is_said_still_open_never_null() {
        let ops = HubOps::new(Arc::default());
        let thread = ThreadId::parse("thr_01JD0000000000000000000041").unwrap();
        let handed = Arc::new(std::sync::Mutex::new(Vec::new()));
        let into = handed.clone();
        ops.peer_waits.set_fallback(move |fallback| into.lock().unwrap().push(fallback));
        let watch = ops.peer_waits.watch_op(&thread, "q1");
        let fallback = crate::peer_waits::PeerFallback { asker: thread.clone(), question: "q1".into(), by: "thr_peer".into(), answered: true, text: "yes".into(), seq: 1, turn: None, routine: None };
        assert!(ops.peer_waits.settle_op(&thread, "q1", PeerOutcome::Answered { by: "thr_peer".into(), text: "yes".into() }, Some(fallback.clone())));
        let handles = vec![Handle::Peer(Box::new(PeerOp { question: "q1".into(), watch, peer: None, asked_at: None, trouble: None }))];
        let Handle::Peer(peer) = &handles[0] else { unreachable!() };
        let taken = peer.watch.take().expect("settled: taken");
        // As `observe_peer` says it with no record to tell: as taken.
        let already = taken.already;
        let mut answers = vec![Value::Null];
        ops.answer_peers(&handles, &mut answers, vec![(0, "q1".into(), taken, already)], true);
        assert_eq!((answers[0]["status"].as_str(), answers[0]["op"].as_str(), answers[0]["kind"].as_str()), (Some("still_running"), Some("pa_q1"), Some("peer_ask")), "{}", answers[0]);
        assert_eq!(*handed.lock().unwrap(), vec![fallback], "what it took goes back to the runner at once");

        // Not given up: answered as taken (one that reached the thread
        // another way, no fallback, as delivered already).
        let watch = ops.peer_waits.watch_op(&thread, "q2");
        assert!(!ops.peer_waits.settle_op(&thread, "q2", PeerOutcome::Answered { by: "thr_peer".into(), text: "no".into() }, None), "no fallback: nothing for a wait to take from the runner");
        let handles = vec![Handle::Peer(Box::new(PeerOp { question: "q2".into(), watch, peer: None, asked_at: None, trouble: None }))];
        let Handle::Peer(peer) = &handles[0] else { unreachable!() };
        let taken = peer.watch.take().expect("settled: taken");
        // As `observe_peer` says it with no record to tell: as taken.
        let already = taken.already;
        ops.answer_peers(&handles, &mut answers, vec![(0, "q2".into(), taken, already)], false);
        assert_eq!((answers[0]["status"].as_str(), answers[0]["answer"].as_str(), answers[0]["already_delivered"].as_bool()), (Some("answered"), Some("no"), Some(true)), "{}", answers[0]);
    }

    /// #25899 Minor 2: a turn's end gives up only the calls made in that
    /// turn (and those whose turn is not read yet); one made between turns
    /// or in the turn after (a late end of the turn before) goes on, until
    /// its thread parks or is stopped (`None`). Another thread's never.
    #[tokio::test]
    async fn a_turns_end_gives_up_only_that_turns_calls() {
        let ops = HubOps::new(Arc::default());
        let thread = ThreadId::parse("thr_01JD0000000000000000000041").unwrap();
        let other = ThreadId::parse("thr_01JD0000000000000000000042").unwrap();
        fn in_turn<'a>(ops: &'a HubOps, thread: &ThreadId, call: &str, turn: CallTurn) -> Held<'a> {
            let held = ops.hold(thread, call);
            ops.calls().get_mut(&held.key).expect("kept").turn = turn;
            held
        }
        let first = in_turn(&ops, &thread, "c1", CallTurn::In("turn-1".into()));
        let ran_ahead = in_turn(&ops, &thread, "c2", CallTurn::In("turn-2".into()));
        let between = in_turn(&ops, &thread, "c3", CallTurn::Between);
        let unread = in_turn(&ops, &thread, "c4", CallTurn::Unknown);
        let theirs = in_turn(&ops, &other, "c1", CallTurn::In("turn-1".into()));
        ops.turn_ended(&thread, Some("turn-1"));
        assert!(first.given_up() && unread.given_up(), "that turn's, and one not read yet");
        assert!(!ran_ahead.given_up(), "a late end of the turn before never ends the next turn's call");
        assert!(!between.given_up(), "one made between turns outlives a turn it was not in");
        assert!(!theirs.given_up(), "another thread's never");
        ops.turn_ended(&thread, Some("turn-2"));
        assert!(ran_ahead.given_up() && !between.given_up());
        ops.turn_ended(&thread, None);
        assert!(between.given_up(), "parked or stopped: every call of the thread");
        assert!(!theirs.given_up());
        drop((first, ran_ahead, between, unread, theirs));
        assert_eq!(ops.calls_kept(), 0, "let go with the calls");
    }
}
