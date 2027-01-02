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
//! ([`PeerTrouble`]). An operation that settles while waited on is answered
//! to the wait and never said into the thread too; one settled before is
//! answered with `already_delivered`. A peer's answer a wait took and never
//! answered goes back to the runner, which steers it as it would have; a
//! consult's outcome goes back to the consult, which says it into its thread.
//!
//! What would tell the thread the same again is let go only once the
//! thread's node has the answer: the node says of every `ToolResult`
//! whether a call still waited for it (`NodeFrame::Applied`). So the call
//! itself lets nothing go: it says what its answer tells
//! ([`HubOps::answers_with`]), kept until the node took the answer
//! ([`HubOps::answer_taken`]: let go then), or had nothing waiting for it
//! or the call's turn ended with no word of it ([`HubOps::answer_dropped`],
//! [`HubOps::turn_ended`]: the thread is told as it would have been). A call
//! made between turns has no turn to end: what it took goes back too once
//! its node is gone for good, or back with no word of the thread
//! ([`HubOps::node_gone`]), or the work that made it is done
//! ([`HubOps::work_done`]), so a thread at rest is told then, never only
//! with its next turn. That is so of
//! - a job's end, not told yet or waiting in the thread's queue
//!   (`hub.job_observed`);
//! - a peer's answer the record queued as a message for its asker (its
//!   asking turn over), also one this hub no longer keeps and reads back
//!   from the asker's transcript, [`Handle::SaidPeer`]
//!   (`hub.peer_observed`);
//! - a peer's answer taken from the runner while the asking turn runs: held
//!   ([`TakenPeer`]), and steered into that turn after all where the node
//!   has not the answer (into the thread's next message, that turn over);
//! - a consult's outcome: held ([`TakenConsult`]), and said into the thread
//!   by the consult after all where the node has not the answer.
//!
//! A queued peer answer of a routine's run's doing, or sent with the local
//! key alone, marks the turn that reads it (invariant 9). The two are apart:
//! the record marks the turn before the answer is given
//! ([`HubOps::marks_reader`], `hub.peer_reading`), the message still queued,
//! and lets the message go as any other, once the node has the answer. So no
//! turn reads it unmarked, and one the node gave up is still told, by a turn
//! of its own; the turn that never read it stays marked, held back more than
//! it had to be. Not where the calling turn carries that routine's mark
//! already (the local key's is always said again: a member's steer takes it
//! off a turn that runs).
//!
//! A node that never says leaves it all to be told again: a duplicate is
//! better than a loss. A queued message is never steered into a turn that
//! runs, so a call made in a turn has none told twice while the node's word
//! is on its way; one made between turns may. Each let-go names the turn
//! the call was made in, and the record skips it once that turn no longer
//! runs.
//!
//! What stays of the window between an answer and its node having it: the
//! node says it has the answer as it hands it to the waiting call. One whose
//! harness stops waiting in that very moment, or dies before it reads it, is
//! not seen here.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use pill_proto::transcript::{EntryBody, PeerAskState, PeerDirection};
use pill_proto::wire::ToolSpec;
use pill_proto::{Actor, Command, HowEnded, Job, JobId, JobState, Output, Rejected, Thread, ThreadId, TurnId};
use pill_record::PeerAnswerWaits;
use serde_json::{json, Value};
use tokio::sync::watch;

use crate::consult::{Attached, Consults, TakenConsult, Waiter};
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
    Kind::of(id).ok_or_else(|| format!("{} is no operation handle: a consult's starts `cst_`, a job's `job_`, a peer question's `pa_`", plain_handle(id)))?;
    Ok(id.to_owned())
}

/// The most characters of a handle a refusal says back: past any real one
/// (a prefix and an id of 26).
const HANDLE_CHARS: usize = 48;

/// `id` as a refusal says it back: the caller's own text, so cut to
/// [`HANDLE_CHARS`] and every character no handle holds made a `?`. A real
/// handle is said as it is.
fn plain_handle(id: &str) -> String {
    crate::tool_args::plain_token(id, HANDLE_CHARS)
}

/// How an `op_wait` is called, said where it named no operation.
const WAIT_EXPECTED: &str = "Expected: op_wait({id | ids, wait_ms})";
/// What `op_wait` reads: its schema's arguments, then the two names it
/// also takes and never advertises (`op`, as the calls that start an
/// operation answer its handle; `timeout_ms`, as `consult_model` takes it).
const WAIT_READS: &[&str] = &["id", "ids", "wait_ms", "mode", "op", "timeout_ms"];

/// The arguments of a call that `op_wait` does not read, as its refusal
/// says them ([`pill_proto::tool_run::keys_listed`]): sorted, the first few,
/// each cut and made plain, and how many more. Nothing where there are none.
fn unread_by_wait(args: &serde_json::Map<String, Value>) -> String {
    let unread: Vec<&str> = args.keys().map(String::as_str).filter(|key| !WAIT_READS.contains(key)).collect();
    let are = match unread.len() {
        0 => return String::new(),
        1 => "is no argument",
        _ => "are no arguments",
    };
    format!(" ({} {are} of `{WAIT}`)", pill_proto::tool_run::keys_listed(unread))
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

/// How long `op_cancel` waits for what it stopped to settle. Public for
/// tests alone.
#[doc(hidden)]
pub const CANCEL_SETTLES: Duration = Duration::from_secs(5);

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
/// Of an answer that came back and is not said to this call: read here it
/// would have to mark the turn ([`HubOps::may_answer`]), and could not.
const PEER_WAITS_ITS_TURN: &str = "It has come back, but cannot be read in this turn: it reaches this thread by itself, in a turn of its own once this one ends. Do not wait on it again in this turn.";
/// The same as [`PEER_STILL_OPEN`], for a question whose thread's last turn
/// ended without taking it ([`PeerTrouble`]): nothing promises that thread
/// runs again.
const PEER_NOT_STARTED: &str = "Not answered yet, and the thread asked has not started on it: see `why`. The question stays open and an answer will auto-deliver if it does; call op_wait to wait longer, or op_cancel to withdraw the question and go on another way.";
/// What a blocking `thread_ask_peer` call that ends with no answer says of
/// the same ([`PeerTrouble`]): its `why` is how the wait ended, so what kept
/// the thread asked from the question is in `peer_why`.
pub(crate) const PEER_NOT_STARTED_ASKING: &str = "The thread asked has not started on it: see `peer_why`. The question stays open and an answer still arrives if it does; call op_cancel with `op` to withdraw the question and go on another way.";
/// The most characters of a turn's reason said to the asker.
const PEER_WHY_MOST: usize = 400;
/// Why a question no longer open, with nothing kept of how it came back
/// (the hub restarted since, or it was let go long ago), is said so.
const PEER_SETTLED_BEFORE: &str = "It is no longer open: it came back earlier, into this thread";

/// What an `op_wait` or `op_cancel` is told of a handle that names no
/// operation of its thread: the same whether it is another thread's or none.
pub(crate) fn no_such(id: &str) -> String {
    format!("there is no operation {} of this thread", plain_handle(id))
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

/// What came back for a peer question, read from its asker's transcript.
struct SaidPeer {
    question: String,
    /// Who was asked.
    by: ThreadId,
    /// What a wait answers of it.
    said: Value,
    /// Not had whole, maybe: long enough to have been cut
    /// ([`may_be_clipped`]).
    clipped: bool,
}

/// Why a question still open has not been started on: the asked thread's
/// last turn was interrupted or failed since it was asked (its sandbox not
/// reached, its node refusing the turn), the question still waiting in its
/// queue. That turn, and one it runs now, need not be the question's own:
/// where the question waits behind other messages, either may be for one of
/// them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PeerTrouble {
    /// The asked thread's state now. `running`: it runs a turn that has not
    /// taken the question, either a new try at it or one for a message it
    /// waits behind.
    pub(crate) state: &'static str,
    /// How its last turn ended, whichever message that was for, and why.
    pub(crate) why: String,
}

impl PeerTrouble {
    /// What keeps `peer` from `question`, if anything. Nothing once a node
    /// took the question (it leaves the queue then), nor for a turn that
    /// ended before it was asked or ended well: none of those is about it.
    /// `told`: why that turn ended, as the asker may be told it.
    fn of(peer: &Thread, question: &str, told: impl FnOnce(&Thread) -> Option<String>) -> Option<PeerTrouble> {
        let asked = peer.peer_questions.iter().find(|q| q.id == question)?;
        if !peer.queued.iter().any(|message| message.id == question) {
            return None;
        }
        let last = peer.last_turn.as_ref().filter(|last| last.how != HowEnded::Completed && last.at >= asked.at)?;
        let mut why = format!("the asked thread's last turn {} before it took the question", if last.how == HowEnded::Failed { "failed" } else { "was interrupted" });
        if let Some(reason) = told(peer).as_deref().map(|reason| crate::entity_detail::clip(reason, PEER_WHY_MOST)).filter(|reason| !reason.is_empty()) {
            why.push_str(": ");
            why.push_str(&reason);
        }
        Some(PeerTrouble { state: peer.state.as_str(), why })
    }
}

/// Whether `asker` sees the thread it asked, `asked`, now: one that cannot
/// be weighed it does not.
fn sees_asked(store: &pill_record::SqliteStore, asker: &ThreadId, asked: &ThreadId) -> bool {
    store.sees_thread_ids(&Actor::Thread { thread: asker.clone() }, std::slice::from_ref(asked)).is_ok_and(|seen| seen.contains(asked))
}

/// One operation waited on.
enum Handle {
    /// A consult running, or settled lately on this hub.
    Consult(Waiter),
    /// One settled before, as its thread's transcript says it (a consult,
    /// or a peer question said open there: what came back is not had).
    Said(Value),
    /// A peer question that came back before, in the words its thread's
    /// transcript keeps: this hub keeps its outcome no more. The record may
    /// hold the message that tells it all the same ([`HubOps::said_again`]),
    /// let go once a call answered it.
    SaidPeer(Box<SaidPeer>),
    /// A job, running or ended.
    Job(Box<JobOp>),
    /// A peer question.
    Peer(Box<PeerOp>),
}

impl Handle {
    fn settled(&self) -> bool {
        match self {
            Handle::Consult(waiter) => waiter.op().is_settled(),
            Handle::Said(_) | Handle::SaidPeer(_) => true,
            Handle::Job(job) => job.row.state.ended(),
            Handle::Peer(peer) => peer.watch.settled(),
        }
    }

    /// Settled with its outcome still nobody's: this wait would deliver it.
    fn undelivered(&self) -> bool {
        match self {
            Handle::Consult(waiter) => waiter.undelivered(),
            Handle::Said(_) | Handle::SaidPeer(_) => false,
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
            Handle::Said(_) | Handle::SaidPeer(_) => return None,
        };
        Some(Box::pin(async move {
            let _ = watch.wait_for(|settled| *settled).await;
        }))
    }

    /// Something to wake on where a consult's outcome another answer holds
    /// comes back to be nobody's ([`Waiter::reopened`]): the consult waits
    /// for this wait to take it, or let go. A peer's goes to the runner.
    fn reopened(&self) -> Option<std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>>> {
        match self {
            Handle::Consult(waiter) => Some(Box::pin(waiter.reopened()?)),
            _ => None,
        }
    }
}

/// A peer's answer a wait took ([`HubOps::answers`]): where it is
/// answered, what was taken, and whether its thread had it already.
struct Observed {
    at: usize,
    question: String,
    taken: TakenPeer,
    already: bool,
}

/// What a call took to answer with, its thread's only once the call's node
/// has the answer: dropped before then, it goes back to who would have told
/// the thread.
enum Taken {
    /// Back to the runner, which steers it.
    Peer(TakenPeer),
    /// Back to the consult, which says it into its thread.
    Consult(TakenConsult),
}

impl Taken {
    /// Whether it is given back should its thread not have it after all.
    fn owed(&self) -> bool {
        match self {
            Taken::Peer(taken) => taken.owed(),
            Taken::Consult(taken) => taken.owed(),
        }
    }

    /// Its thread has it.
    fn delivered(self) {
        match self {
            Taken::Peer(taken) => drop(taken.delivered()),
            Taken::Consult(taken) => taken.delivered(),
        }
    }
}

/// What the record still holds to tell a thread something a call answers it
/// with: let go once the thread's node has that answer.
#[derive(Clone, Debug, PartialEq, Eq)]
enum LetGo {
    /// A job's end (`hub.job_observed`).
    Job(JobId),
    /// The message queued with what came back for a question, by its bare
    /// id (`hub.peer_observed`).
    Peer(String),
}

/// A call's answer on its way to its node ([`HubOps::answers_with`]): the
/// turn the call was made in, what is let go once the node has it, and what
/// it took from the runner or a consult, given back should the node not.
struct Answered {
    turn: CallTurn,
    lets_go: Vec<LetGo>,
    taken: Vec<Taken>,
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
    /// Could not be read (or no record to read it from): any turn of its
    /// thread ending gives it up, as one that may be that turn's. One still
    /// being read is this too, until it is ([`Reading`]).
    Unknown,
    /// None ran (a background sub-agent's, a call between turns): only its
    /// thread parked or stopped, or its node gone, gives it up, never a turn
    /// it was not in.
    Between,
    /// This turn ran.
    In(TurnId),
}

impl CallTurn {
    /// The turn as the record is told it, to check it still runs as what a
    /// call answers with is let go: `Some(None)` for a call made between
    /// turns, None where its turn was not read (nothing is let go for it:
    /// the record could not check it).
    fn named(&self) -> Option<Option<TurnId>> {
        match self {
            CallTurn::In(turn) => Some(Some(turn.clone())),
            CallTurn::Between => Some(None),
            CallTurn::Unknown => None,
        }
    }

    /// Whether this is the turn that ended (`None`: whichever its thread
    /// runs, as it parks or a member stops it), or may be: one not read is.
    fn ended_by(&self, turn: Option<&str>) -> bool {
        match (turn, self) {
            (None, _) | (_, CallTurn::Unknown) => true,
            (Some(_), CallTurn::Between) => false,
            (Some(ended), CallTurn::In(made)) => made.as_str() == ended,
        }
    }

    fn in_a_turn(&self) -> bool {
        matches!(self, CallTurn::In(_))
    }
}

/// What came for a call while the turn it was made in was being read
/// ([`HubOps::held`]), looked at once it is: the runner says a turn's end
/// some time after the record has it, so the end of the turn before may come
/// to a call made since.
#[derive(Default)]
struct Reading {
    /// The turns of its thread that ended.
    ended: Vec<String>,
    /// Its thread's node is gone ([`HubOps::node_gone`]).
    node_gone: bool,
}

/// One call of `HubOps` kept while it is in flight.
struct Call {
    /// Never taken back once true.
    given_up: watch::Sender<bool>,
    turn: CallTurn,
    /// Set while `turn` is being read.
    reading: Option<Reading>,
}

impl Call {
    fn new() -> Call {
        Call { given_up: watch::channel(false).0, turn: CallTurn::Unknown, reading: None }
    }

    fn give_up(&self) {
        self.given_up.send_replace(true);
    }

    /// A turn of its thread ended ([`HubOps::turn_ended`]).
    fn turn_ended(&mut self, turn: Option<&str>) {
        match (&mut self.reading, turn) {
            (Some(reading), Some(ended)) => reading.ended.push(ended.to_owned()),
            _ if self.turn.ended_by(turn) => self.give_up(),
            _ => {}
        }
    }

    /// Its thread's node is gone ([`HubOps::node_gone`]).
    fn node_gone(&mut self) {
        match &mut self.reading {
            Some(reading) => reading.node_gone = true,
            None if !self.turn.in_a_turn() => self.give_up(),
            None => {}
        }
    }

    /// The turn it was made in is read: what came meanwhile is looked at
    /// with it.
    fn turn_read(&mut self, turn: CallTurn) {
        self.turn = turn;
        let Some(Reading { ended, node_gone }) = self.reading.take() else { return };
        for ended in &ended {
            self.turn_ended(Some(ended));
        }
        if node_gone {
            self.node_gone();
        }
    }
}

/// One call of `HubOps` held while it runs ([`HubOps::held`]): whether it
/// was given up, and the turn it was made in. Let go with the call.
struct Held<'a> {
    ops: &'a HubOps,
    key: (ThreadId, String),
    rx: watch::Receiver<bool>,
    turn: CallTurn,
}

impl Held<'_> {
    /// Its node no longer waits for it: what it answers reaches nobody.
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
    /// Makes each command this sends its own.
    sends: AtomicU64,
    /// The calls in flight that may wait, and those given up.
    calls: Mutex<Calls>,
    /// The answers on their way to their nodes that let something go once
    /// there, by thread and call: kept no longer than the hub would send the
    /// answer again (`Tools`' kept answers).
    answered: Mutex<HashMap<(ThreadId, String), Answered>>,
    /// How long `op_cancel` waits for what it stopped to settle
    /// ([`CANCEL_SETTLES`] unless a test sets it).
    cancel_settles_ms: AtomicU64,
    /// In tests: run once, as a wait for any has just found nothing
    /// undelivered ([`HubOps::once_looked`]).
    #[cfg(test)]
    once_looked: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl HubOps {
    pub fn new(consults: Arc<Consults>) -> HubOps {
        HubOps {
            consults,
            way: None,
            peer_waits: Arc::default(),
            transcripts: None,
            jobs: OnceLock::new(),
            sends: AtomicU64::new(0),
            calls: Mutex::default(),
            answered: Mutex::default(),
            cancel_settles_ms: AtomicU64::new(CANCEL_SETTLES.as_millis() as u64),
            #[cfg(test)]
            once_looked: Mutex::default(),
        }
    }

    /// Runs `then` once, right after a wait for any next finds nothing
    /// undelivered, before it sleeps: tests alone.
    #[cfg(test)]
    pub(crate) fn once_looked(&self, then: impl FnOnce() + Send + 'static) {
        *self.once_looked.lock().unwrap() = Some(Box::new(then));
    }

    #[cfg(test)]
    fn looked(&self) {
        let then = self.once_looked.lock().unwrap().take();
        if let Some(then) = then {
            then();
        }
    }

    /// The operations of a hub: its consults, the way in (its record, and
    /// its jobs once made, `Places::jobs`), its peer questions' waits, and
    /// the transcripts that say what settled before.
    pub fn wired(consults: Arc<Consults>, way: Arc<WayIn>, peer_waits: Arc<PeerWaits>, transcripts: Transcripts) -> HubOps {
        HubOps { way: Some(way), peer_waits, transcripts: Some(transcripts), ..HubOps::new(consults) }
    }

    /// Waits this long for what an `op_cancel` stopped to settle, not
    /// [`CANCEL_SETTLES`]: tests alone.
    #[doc(hidden)]
    pub fn set_cancel_settles(&self, settles: Duration) {
        self.cancel_settles_ms.store(settles.as_millis() as u64, Ordering::Relaxed);
    }

    fn cancel_settles(&self) -> Duration {
        Duration::from_millis(self.cancel_settles_ms.load(Ordering::Relaxed))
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
    /// before the read, so the end of its turn while it reads gives it up
    /// still, and that of a turn it was not made in does not ([`Reading`]).
    async fn held(&self, thread: &ThreadId, call: &str) -> Held<'_> {
        self.held_in(thread, call, self.turn_of(thread)).await
    }

    /// [`HubOps::held`], `turn` being the read of the turn it was made in:
    /// begun once the call is kept.
    async fn held_in(&self, thread: &ThreadId, call: &str, turn: impl Future<Output = CallTurn>) -> Held<'_> {
        let key = (thread.clone(), call.to_owned());
        let rx = {
            // Kept and said to be reading at once: no end comes in between.
            let mut calls = self.calls();
            let kept = calls.entry(key.clone()).or_insert_with(Call::new);
            kept.reading.get_or_insert_with(Reading::default);
            kept.given_up.subscribe()
        };
        let mut held = Held { ops: self, key, rx, turn: CallTurn::Unknown };
        held.turn = turn.await;
        if let Some(kept) = self.calls().get_mut(&held.key) {
            kept.turn_read(held.turn.clone());
        }
        held
    }

    /// `thread`'s call `call` held, its turn not read. Tests alone.
    #[cfg(test)]
    fn hold(&self, thread: &ThreadId, call: &str) -> Held<'_> {
        let key = (thread.clone(), call.to_owned());
        let rx = self.calls().entry(key.clone()).or_insert_with(Call::new).given_up.subscribe();
        Held { ops: self, key, rx, turn: CallTurn::Unknown }
    }

    /// The turn `thread` runs now, as its row says.
    async fn turn_of(&self, thread: &ThreadId) -> CallTurn {
        let Some(way) = &self.way else { return CallTurn::Unknown };
        let id = thread.clone();
        match way.record.read(move |store| store.find::<pill_proto::Thread>(id.as_str())).await {
            Ok(Some(row)) => match row.turn.filter(|_| row.state == pill_proto::ThreadState::Running) {
                Some(turn) => CallTurn::In(turn),
                None => CallTurn::Between,
            },
            Ok(None) | Err(_) => CallTurn::Unknown,
        }
    }

    /// The node no longer waits for `thread`'s call `call` (a command, let
    /// finish: a `job_start` waiting on its job, an `op_cancel`): it stops
    /// waiting, takes nothing more, and lets nothing go with its answer, so
    /// the thread is told it all as it would have been. Kept until the call
    /// is done ([`HubOps::call_done`]), so one given up before it is held
    /// starts given up.
    pub fn give_up(&self, thread: &ThreadId, call: &str) {
        self.calls().entry((thread.clone(), call.to_owned())).or_insert_with(Call::new).give_up();
    }

    /// A turn of `thread`'s ended, as its node will not take the answers of
    /// that turn's calls. `Some(turn)`: only the calls made in that turn
    /// (or whose turn could not be read) are given up; one made between
    /// turns, or in a turn after it (a late end of the turn before), goes
    /// on. One whose turn is still being read is given up or goes on once
    /// it is ([`Reading`]). `None` (the thread parked, or a member stopped
    /// it): every call of the thread in flight here is given up.
    ///
    /// An answer of theirs on its way that the node has said nothing of by
    /// now (its word comes before its turn's end; its line dropped, then) is
    /// waited on no longer: nothing is let go for it, and what it took goes
    /// back ([`Taken`]), so it is never told long after. So does what
    /// one made between turns took, whichever turn ended.
    pub fn turn_ended(&self, thread: &ThreadId, turn: Option<&str>) {
        for (_, call) in self.calls().iter_mut().filter(|((of, _), _)| of == thread) {
            call.turn_ended(turn);
        }
        self.give_back(thread, |made| made.ended_by(turn), |made| *made == CallTurn::Between);
    }

    /// What `thread`'s node ran of it is gone with the node, away for as
    /// long as it may be: no call it made between turns is waited for there
    /// any more. Those in flight are given up, and what the answers on their
    /// way took goes back ([`Taken`]). A call made in a turn is left to that
    /// turn's end, which the runner says itself; one whose turn could not be
    /// read ([`CallTurn::Unknown`]) is not: whatever turn it was, its node is
    /// gone. One whose turn is still being read is either once it is
    /// ([`Reading`]).
    ///
    /// Said once the node has been away as long as it may, once it is back
    /// with no word of the thread (started again), and as the thread leaves
    /// a sandbox let go or a server for good.
    pub fn node_gone(&self, thread: &ThreadId) {
        for (_, call) in self.calls().iter_mut().filter(|((of, _), _)| of == thread) {
            call.node_gone();
        }
        self.give_back(thread, |_| false, |made| !made.in_a_turn());
    }

    /// The threads with something [`HubOps::node_gone`] would let go of: a
    /// call in flight not known to be a turn's, or what one's answer took.
    pub fn resting(&self) -> HashSet<ThreadId> {
        // Calls first: one that answers meanwhile is found by its answer.
        let mut resting: HashSet<ThreadId> = self.calls().iter().filter(|(_, call)| !call.turn.in_a_turn()).map(|((of, _), _)| of.clone()).collect();
        resting.extend(self.answered().iter().filter(|(_, answered)| !answered.turn.in_a_turn() && !answered.taken.is_empty()).map(|((of, _), _)| of.clone()));
        resting
    }

    /// The background work `thread` held is done, and with it whoever made
    /// its calls between turns: what an answer the node has said nothing of
    /// took goes back ([`Taken`]). A node says how its threads stand ahead
    /// of its word of the answers it took, so that word may still be on its
    /// way: the thread is then told what it had already, a duplicate being
    /// better than a loss.
    ///
    /// A call still in flight is left be: its node gives it up itself, and
    /// it may be the first of a turn the record has not started yet. So is
    /// what one whose turn could not be read ([`CallTurn::Unknown`]) took:
    /// it may be a running turn's, whose end gives it back.
    pub fn work_done(&self, thread: &ThreadId) {
        self.give_back(thread, |_| false, |made| *made == CallTurn::Between);
    }

    /// Looks through the answers of `thread` on their way: one whose call
    /// was made in a turn that is `over` is waited on no longer, and what it
    /// took goes back ([`Taken`]). So does what one `resting` took, which
    /// still lets go what the record holds should its node have it after all.
    fn give_back(&self, thread: &ThreadId, over: impl Fn(&CallTurn) -> bool, resting: impl Fn(&CallTurn) -> bool) {
        let mut back = Vec::new();
        self.answered().retain(|(of, _), answered| {
            if of != thread {
                return true;
            }
            let over = over(&answered.turn);
            if over || resting(&answered.turn) {
                back.append(&mut answered.taken);
            }
            !over && !(answered.lets_go.is_empty() && answered.taken.is_empty())
        });
        // Given back with the answers' lock let go of.
        drop(back);
    }

    /// `thread`'s call `call`, made between turns and in flight for as long
    /// as what this gives is kept: whether it was given up. Tests alone.
    #[cfg(test)]
    pub(crate) fn in_flight_between_turns(&self, thread: &ThreadId, call: &str) -> watch::Receiver<bool> {
        let held = self.hold(thread, call);
        self.calls().get_mut(&held.key).expect("kept").turn = CallTurn::Between;
        held.rx.clone()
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

    fn answered(&self) -> std::sync::MutexGuard<'_, HashMap<(ThreadId, String), Answered>> {
        self.answered.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// `held`'s call answers with what `lets_go` would tell its thread too,
    /// and with what it `taken`: kept until its node says whether it has
    /// the answer. For a call given up nothing is, and what it took goes
    /// back ([`Taken`]); for one whose turn was not read nothing is let go
    /// ([`CallTurn::named`]).
    fn answers_with(&self, held: &Held<'_>, mut lets_go: Vec<LetGo>, taken: Vec<Taken>) {
        let mut taken: Vec<Taken> = taken.into_iter().filter(Taken::owed).collect();
        if held.turn.named().is_none() {
            lets_go.clear();
        }
        if lets_go.is_empty() && taken.is_empty() {
            return;
        }
        // Looked at with the answers held, as a turn's end gives its calls
        // up before it looks through them ([`HubOps::turn_ended`]): one or
        // the other sees this call's.
        let mut answered = self.answered();
        if !held.given_up() {
            answered.insert(held.key.clone(), Answered { turn: held.turn.clone(), lets_go, taken: std::mem::take(&mut taken) });
        }
        drop(answered);
    }

    /// The node has the answer of `thread`'s call `call`, a call still
    /// waiting for it: what it took is its thread's, and what else would
    /// tell the thread the same is let go. Handed to the record's writer
    /// before this returns, so whatever the node says after (its turn's end,
    /// its next call) comes after it.
    pub fn answer_taken(&self, thread: &ThreadId, call: &str) {
        let Some(Answered { turn, lets_go, taken }) = self.answered().remove(&(thread.clone(), call.to_owned())) else { return };
        for taken in taken {
            taken.delivered();
        }
        let (Some(way), Some(turn)) = (&self.way, turn.named()) else { return };
        for let_go in lets_go {
            let (id, command, what) = match let_go {
                LetGo::Job(job) => (
                    self.send_id("op-observed", job.as_str(), thread),
                    Command::HubJobObserved(pill_proto::command::JobObserved { job: job.clone(), thread: thread.clone(), turn: turn.clone() }),
                    format!("job {job}'s end"),
                ),
                LetGo::Peer(question) => {
                    self.peer_waits.read_by_a_wait(thread, &question);
                    (
                        self.send_id("op-peer-observed", &question, thread),
                        Command::HubPeerObserved(pill_proto::command::PeerObserved { asker: thread.clone(), question: question.clone(), turn: turn.clone() }),
                        format!("the answer to question {question}"),
                    )
                }
            };
            way.record.hub_detached(id, command, format!("{what}, answered to thread {thread}'s call {call}, could not be noted"));
        }
    }

    /// The answer of `thread`'s call `call` reached nobody (its node waited
    /// for it no longer), or is never sent again: nothing is let go, and
    /// what it took goes back ([`Taken`]), as it is dropped here.
    pub fn answer_dropped(&self, thread: &ThreadId, call: &str) {
        let dropped = self.answered().remove(&(thread.clone(), call.to_owned()));
        drop(dropped);
    }

    /// How many answers are on their way with something to let go: tests
    /// alone.
    #[doc(hidden)]
    pub fn answers_on_their_way(&self) -> usize {
        self.answered().len()
    }

    /// Waits until the record has applied what was let go before now (or
    /// `held`'s call is given up), so what still waits for the thread is
    /// read as it is. In the lane those let-goes went in, in order after
    /// them, and never a [`crate::record::Record::barrier`]: that would hold
    /// back every member's command sent after it. A record that takes no
    /// writes (frozen, stopped) is not waited on: what it still holds is
    /// told again.
    async fn caught_up(&self, held: &Held<'_>) {
        let Some(way) = &self.way else { return };
        tokio::select! {
            _ = way.record.maintain(|_| Ok(())) => {}
            () = held.gone() => {}
        }
    }

    /// An id of its own for a command this sends.
    fn send_id(&self, what: &str, of: &str, thread: &ThreadId) -> String {
        let n = self.sends.fetch_add(1, Ordering::Relaxed);
        format!("{what}:{of}:{thread}:{}:{n}", crate::job_output::now_ms())
    }

    /// A call `call` of `tool` (one of [`TOOLS`]) by `thread`, a `caller`:
    /// what it answers, or why it is refused.
    pub async fn call(&self, thread: &ThreadId, call: &str, tool: &str, caller: &AssistantCaller, arguments: &Value) -> (String, Option<String>) {
        self.call_since(thread, call, tool, caller, arguments, tokio::time::Instant::now()).await
    }

    /// [`HubOps::call`] of a call the hub took at `started`: an `op_wait`'s
    /// `wait_ms` is counted from then, so time the hub spent before the
    /// wait began (reading whether it may call, attaching) is never waited
    /// again past what its node waits on the call.
    pub async fn call_since(&self, thread: &ThreadId, call: &str, tool: &str, caller: &AssistantCaller, arguments: &Value, started: tokio::time::Instant) -> (String, Option<String>) {
        // A contact's conversation is refused both, but a trusted one's that
        // runs tools, as it reads now: its consults' handles alone.
        let refused = match caller {
            AssistantCaller::Contact(c) if !c.trusted_subagents() => Some(format!("`{tool}` is not one of this thread's tools")),
            AssistantCaller::Contact(_) => contact_consults_only(tool, arguments).err(),
            _ => None,
        };
        let done = match (refused, tool) {
            (Some(why), _) => Err(why),
            (None, WAIT) => self.wait(thread, &self.held(thread, call).await, arguments, started).await,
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
            None => Err(format!("{} is no operation handle", plain_handle(id))),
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
        match &self.way {
            Some(way) => may_wait_in(&way.record, thread, job).await,
            None => Ok(false),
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
        read_job_in(&way.record, thread, job).await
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
                peer.trouble = self.peer_trouble(thread, &peer.question).await;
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

    /// Whether ended job `job`'s end still waits to reach `thread`, as the
    /// record has it now (as last read, where it cannot be read).
    async fn end_waits(&self, thread: &ThreadId, job: &JobOp) -> bool {
        self.read_job(thread, &job.id).await.map_or(job.undelivered, |(_, undelivered)| undelivered)
    }

    /// What a call answers of an ended job: how it ended, and whether its
    /// end reached `thread` before. One that did not is counted told once
    /// the call's node has the answer.
    async fn job_answer(&self, thread: &ThreadId, job: &JobOp, held: &Held<'_>) -> Value {
        let said = self.job_ended(job).await;
        self.caught_up(held).await;
        let waits = self.end_waits(thread, job).await;
        if waits {
            self.answers_with(held, vec![LetGo::Job(job.id.clone())], Vec::new());
        }
        with_delivered(said, !waits)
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
                _ = tokio::time::timeout(self.cancel_settles(), ends.wait_for(|ended| *ended)) => {}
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
        self.wait_job_since(thread, call, job, wait, tokio::time::Instant::now()).await
    }

    /// [`HubOps::wait_job`] of a `job_start` the hub took at `started`: the
    /// wait runs out `wait` (capped) after then, not after the record took
    /// the job, so a hub slow to take it never holds the call past its
    /// node's deadline and loses the job's handle. A wait already spent
    /// answers how the job stands at once.
    pub async fn wait_job_since(&self, thread: &ThreadId, call: &str, job: &str, wait: Duration, started: tokio::time::Instant) -> Result<Value, String> {
        let wait = job_wait_capped(wait, self.consults.op_wait_cap(thread), self.consults.job_wait_cap(thread));
        let asked = WaitFor { ids: vec![job.to_owned()], single: true, wait, mode: Mode::Any };
        self.wait_for(thread, asked, &self.held(thread, call).await, started).await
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
        // One held for a blocking call settles in a moment, delivered or not:
        // its asker's entry says it answered already, before anybody has it.
        if watch.settled_or_held() {
            return live(watch, None, None);
        }
        if let Some(way) = &self.way {
            let (asked, by) = (question.clone(), thread.clone());
            let open = way.record.read(move |store| store.open_peer_question(&asked, &by)).await.ok().flatten();
            if let Some((peer, asked)) = open {
                return live(watch, Some(peer), Some(asked.at));
            }
        }
        // Settled (or held) while the record was read: the runner had it first.
        if watch.settled_or_held() {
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
            if watch.settled_or_held() {
                return live(watch, None, None);
            }
            earlier = self.earlier_peer(thread, &question).await;
        }
        // Settled while the transcript was read, or asked through this hub
        // and still on its way (a busy runner, a turn being prepared): its
        // watch has it, or will.
        if watch.settled_or_held() || (asked_here && !matches!(earlier, Some(Earlier::Answered { .. } | Earlier::Unanswered { .. }))) {
            return live(watch, None, None);
        }
        let said = |status: &str, by: &ThreadId, more: Value| {
            let mut said = json!({ "status": status, "op": id, "question": question, "kind": "peer_ask", "by": by });
            if let (Some(said), Value::Object(more)) = (said.as_object_mut(), more) {
                said.extend(more);
            }
            said
        };
        // Its own words, with the message that may still wait to tell them.
        let came_back = |status: &str, by: ThreadId, clipped: bool, more: Value| Ok(Handle::SaidPeer(Box::new(SaidPeer { question: question.clone(), said: said(status, &by, more), by, clipped })));
        match earlier {
            Some(Earlier::Answered { by, answer }) => came_back("answered", by, may_be_clipped(&answer), json!({ "answer": answer })),
            Some(Earlier::Unanswered { by, why }) => came_back("unanswered", by, may_be_clipped(&why), json!({ "why": why })),
            // None of what came back is said, so nothing is let go for it.
            Some(Earlier::Open { by }) => Ok(Handle::Said(said("unanswered", &by, json!({ "why": PEER_SETTLED_BEFORE })))),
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

    /// What keeps the thread asked from `question`, which `thread` asked and
    /// is still open, now ([`PeerTrouble`]): for `op_wait`, and for a
    /// blocking `thread_ask_peer` that ends with no answer. None where the
    /// record could not be read, or `thread` no longer sees the thread it
    /// asked (sealed off since): a turn's reason is told only to one that may
    /// read it, and as a read of that thread's row tells it
    /// ([`crate::reads::last_turn_told`]).
    pub(crate) async fn peer_trouble(&self, thread: &ThreadId, question: &str) -> Option<PeerTrouble> {
        let (asker, question) = (thread.clone(), question.to_owned());
        self.way
            .as_ref()?
            .record
            .read(move |store| {
                let Some((asked, _)) = store.open_peer_question(&question, &asker)? else { return Ok(None) };
                if !sees_asked(store, &asker, &asked) {
                    return Ok(None);
                }
                Ok(store.find::<Thread>(asked.as_str())?.and_then(|row| PeerTrouble::of(&row, &question, |peer| crate::reads::last_turn_told(store, &asker, peer))))
            })
            .await
            .ok()
            .flatten()
    }

    /// The state of `asked`, which `thread` asked a question, now. None
    /// where it could not be read, or `thread` no longer sees it, as for
    /// [`HubOps::peer_trouble`].
    pub(crate) async fn peer_state(&self, thread: &ThreadId, asked: &ThreadId) -> Option<&'static str> {
        let (asker, asked) = (thread.clone(), asked.clone());
        self.way
            .as_ref()?
            .record
            .read_fast(move |store| {
                if !sees_asked(store, &asker, &asked) {
                    return Ok(None);
                }
                Ok(store.find::<Thread>(asked.as_str())?.map(|row| row.state.as_str()))
            })
            .await
            .ok()
            .flatten()
    }

    /// How a question still open stands: the uniform `still_running`, and,
    /// where the thread asked could not start on it, `why` and its
    /// `peer_state`.
    fn peer_still_open(&self, peer: &PeerOp) -> Value {
        self.peer_open_said(&peer.question, peer.peer.as_ref(), peer.asked_at, peer.trouble.as_ref())
    }

    /// [`HubOps::peer_still_open`], of what is known of the question.
    fn peer_open_said(&self, question: &str, peer: Option<&ThreadId>, asked_at: Option<pill_proto::Millis>, trouble: Option<&PeerTrouble>) -> Value {
        let mut said = json!({
            "status": "still_running",
            "op": peer_handle(question),
            "question": question,
            "kind": "peer_ask",
            "peer": peer,
            "elapsed_ms": asked_at.map(|at| u64::try_from(self.now().saturating_sub(at)).unwrap_or(0)),
            "auto_deliver": true,
            "can_wait": true,
            "can_cancel": true,
            "note": if trouble.is_some() { PEER_NOT_STARTED } else { PEER_STILL_OPEN },
        });
        if let Some(trouble) = trouble {
            said["peer_state"] = json!(trouble.state);
            said["why"] = json!(trouble.why);
        }
        said
    }

    /// How a question stands that came back and is not said to this call
    /// ([`HubOps::may_answer`]): nothing to wait for here, it is told by
    /// itself.
    fn peer_waits_its_turn(&self, question: &str, peer: Option<&ThreadId>) -> Value {
        let mut said = self.peer_open_said(question, peer, None, None);
        said["can_wait"] = json!(false);
        said["can_cancel"] = json!(false);
        said["note"] = json!(PEER_WAITS_ITS_TURN);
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

    /// What of `question`'s answer still waits in the record to tell
    /// `thread`, as `held`'s call would read it ([`waits_to_tell_in`]).
    async fn waits_to_tell(&self, thread: &ThreadId, question: &str, held: &Held<'_>) -> Option<PeerAnswerWaits> {
        match &self.way {
            Some(way) => waits_to_tell_in(&way.record, thread, question, held.turn.named().flatten()).await,
            None => Some(PeerAnswerWaits::No),
        }
    }

    /// Whether `held`'s call may answer with what came back for `question`,
    /// and whether `thread` had it already: not while the message the record
    /// queued to tell it waits for a turn to take it. That message is let go
    /// once the node has the answer (`lets_go`); where it marks the turn
    /// that reads it, that turn is marked first ([`HubOps::marks_reader`]).
    /// `already` is what is said with no record to ask.
    ///
    /// None when the call must not answer with it: it was given up, or the
    /// message could not be read, or its reader not marked where it had to
    /// be. It stays queued, for a turn of its own or a later wait.
    async fn may_answer(&self, thread: &ThreadId, question: &str, already: bool, held: &Held<'_>, lets_go: &mut Vec<LetGo>) -> Option<bool> {
        if held.given_up() {
            return None;
        }
        if self.way.is_none() {
            return Some(already);
        }
        let already = match self.waits_to_tell(thread, question, held).await? {
            PeerAnswerWaits::No => true,
            PeerAnswerWaits::Free => false,
            PeerAnswerWaits::Marks => self.marks_reader(thread, question, held).await?,
        };
        if !already {
            lets_go.push(LetGo::Peer(question.to_owned()));
        }
        Some(already)
    }

    /// Has the record mark the turn that reads what came back for `question`
    /// as the routine's run (or the local key's) whose doing the answer is
    /// (`hub.peer_reading`, invariant 9), before the call answers `thread`
    /// with it: never after, when a turn could read it unmarked. The message
    /// that tells it stays queued, let go as any other once the node has the
    /// answer. Whether the thread had it already (a turn took the message
    /// first).
    ///
    /// Sent with the call's give-up (`Record::hub_while`): a give-up while
    /// it waits in the record's queue keeps the turn from being marked at
    /// all; one after leaves it marked, and the message queued. It names the
    /// call's turn, which the record checks still runs (a call made between
    /// turns, naming none, needs its thread running or holding work).
    ///
    /// None when the call must not answer with it: the record could not
    /// write it down or refused it (no turn runs to read it, or the call's
    /// own is over), the call's turn was not read (the mark could fall on
    /// another), or the call was given up before the record took it.
    async fn marks_reader(&self, thread: &ThreadId, question: &str, held: &Held<'_>) -> Option<bool> {
        let (way, turn) = (self.way.as_ref()?, held.turn.named()?);
        let command = Command::HubPeerReading(pill_proto::command::PeerObserved { asker: thread.clone(), question: question.to_owned(), turn });
        match way.record.hub_while(self.send_id("op-peer-reading", question, thread), command, held.rx.clone()).await {
            Ok(Some(applied)) => Some(!matches!(applied.output, Output::Done)),
            Ok(None) => None,
            Err(err) => {
                eprintln!("pill-hub: the answer to question {question}, for a wait of thread {thread}, could not be noted, so it stays queued: {err:?}");
                None
            }
        }
    }

    /// Whether `thread` had what `back` says already, as a call answers with
    /// it; None when the call must not ([`HubOps::may_answer`]).
    ///
    /// One that may have been cut is said as far as the transcript has it,
    /// and its message, which has it whole, is never let go: the thread is
    /// still told all of it. While that message would mark the turn that
    /// reads it, not even that much is said: the turn would be marked for a
    /// part of what it is told whole in a turn of its own.
    async fn said_again(&self, thread: &ThreadId, back: &SaidPeer, held: &Held<'_>, lets_go: &mut Vec<LetGo>) -> Option<bool> {
        if !back.clipped {
            return self.may_answer(thread, &back.question, true, held, lets_go).await;
        }
        if held.given_up() {
            return None;
        }
        (self.waits_to_tell(thread, &back.question, held).await? != PeerAnswerWaits::Marks).then_some(true)
    }

    /// What `op_cancel` answers of what a peer sent back, `taken` from this
    /// hub: how it settled, and whether `thread` had it already. None when
    /// the call must not answer with it ([`HubOps::may_answer`]): what was
    /// taken goes back to the runner.
    async fn peer_answer(&self, thread: &ThreadId, question: &str, taken: TakenPeer, held: &Held<'_>) -> Option<Value> {
        let (mut already, mut lets_go) = (taken.already, Vec::new());
        if taken.queued {
            self.caught_up(held).await;
            already = self.may_answer(thread, question, already, held, &mut lets_go).await?;
        } else if held.given_up() {
            return None;
        }
        let said = Self::peer_settled(question, taken.outcome.clone(), already);
        self.answers_with(held, lets_go, vec![Taken::Peer(taken)]);
        Some(said)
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
            // Settled before this hub kept it: its message may still be
            // queued.
            Handle::SaidPeer(back) => {
                let mut lets_go = Vec::new();
                self.caught_up(held).await;
                let Some(already) = self.said_again(thread, &back, held, &mut lets_go).await else {
                    return Ok(json!({ "status": "settling", "op": id, "question": back.question, "kind": "peer_ask", "cancelled": false, "note": PEER_WAITS_ITS_TURN }));
                };
                self.answers_with(held, lets_go, Vec::new());
                return Ok(settled(with_delivered(back.said, already), false));
            }
            Handle::Peer(peer) => peer,
            _ => return Err(no_such(id)),
        };
        let cancelling = json!({ "status": "cancelling", "op": id, "question": peer.question, "kind": "peer_ask", "cancelled": true });
        let settling = json!({ "status": "settling", "op": id, "question": peer.question, "kind": "peer_ask", "cancelled": false });
        // It came back, and is not said to this call ([`HubOps::may_answer`]).
        let waits_its_turn = || json!({ "status": "settling", "op": id, "question": peer.question, "kind": "peer_ask", "cancelled": false, "note": PEER_WAITS_ITS_TURN });
        if !held.given_up() {
            if let Some(taken) = peer.watch.take() {
                return Ok(self.peer_answer(thread, &peer.question, taken, held).await.map_or_else(waits_its_turn, |said| settled(said, false)));
            }
        }
        let Some(way) = self.way.clone() else { return Err(no_such(id)) };
        let command = Command::HubCancelPeer(pill_proto::command::CancelPeer { asker: thread.clone(), question: peer.question.clone(), reason });
        let withdrawn = match way.record.hub(self.send_id("op-cancel", &peer.question, thread), command).await {
            Ok(applied) => matches!(applied.output, Output::Done),
            Err(Rejected::NotFound { .. }) => false,
            Err(rejected) => return Err(crate::tools::refusal(&rejected)),
        };
        // Its outcome (the withdrawal, or what came back first) settles
        // here once the runner has it.
        let mut settles = peer.watch.receiver();
        tokio::select! {
            _ = tokio::time::timeout(self.cancel_settles(), settles.wait_for(|settled| *settled)) => {}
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
            Some(taken) => Ok(self.peer_answer(thread, &peer.question, taken, held).await.map_or_else(waits_its_turn, |said| settled(said, false))),
            None if withdrawn => Ok(json!({ "status": "cancelled", "op": id, "question": peer.question, "kind": "peer_ask", "cancelled": true })),
            None => Ok(settling),
        }
    }

    // ------------------------------------------------------------- the tools

    /// Waits on every operation named, each attached first (so none
    /// settling meanwhile is said into the thread instead), until any or
    /// all of them settle as `mode` says, the wait runs out or its call is
    /// given up. `any` is back for an outcome nobody has had yet, or once
    /// all have settled: one delivered already never answers a wait at
    /// once on its own, so the same wait called again waits for the rest
    /// (nor one another answer on its way holds, unless it is given back).
    /// Waits on each one's settling alone: no polling.
    async fn wait(&self, thread: &ThreadId, held: &Held<'_>, arguments: &Value, started: tokio::time::Instant) -> Result<Value, String> {
        let asked = parse_wait(arguments)?;
        // A node older than this waits on a call of a tool it does not
        // know no longer than any: answered first.
        let wait = self.consults.op_wait_cap(thread).map_or(asked.wait, |cap| asked.wait.min(cap));
        self.wait_for(thread, WaitFor { wait, ..asked }, held, started).await
    }

    /// Waits as [`HubOps::wait`] says, until `asked.wait` after `started`
    /// (when the hub took the call, read on its own monotonic clock, never
    /// the node's): each operation is attached and read once however
    /// little is left, and a wait spent already answers that at once.
    async fn wait_for(&self, thread: &ThreadId, asked: WaitFor, held: &Held<'_>, started: tokio::time::Instant) -> Result<Value, String> {
        // Answered before the caller's harness gives up on the call.
        let until = crate::call_hold::until(started.checked_add(asked.wait).unwrap_or_else(tokio::time::Instant::now));
        let mut handles = Vec::with_capacity(asked.ids.len());
        for id in &asked.ids {
            handles.push(self.attach(thread, id).await?);
        }
        loop {
            for handle in &mut handles {
                self.refresh(thread, handle, false).await?;
            }
            none_gone(&handles)?;
            if handles.iter().all(Handle::settled) || held.given_up() || tokio::time::Instant::now() >= until {
                break;
            }
            // Watched before the undelivered are looked for, so one that
            // settles in between wakes this: watched after, it would be left
            // out as settled, and the wait go on for the others alone.
            let mut pending: Vec<_> = handles.iter().filter_map(Handle::pending).collect();
            if pending.is_empty() {
                break;
            }
            if asked.mode == Mode::Any {
                pending.extend(handles.iter().filter_map(Handle::reopened));
                if self.any_undelivered(thread, &mut handles, held).await? {
                    break;
                }
                #[cfg(test)]
                self.looked();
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

    /// Whether one of `handles` settled with its outcome still nobody's. A
    /// job's end reads so too while its let-go is still in the record's
    /// queue (a call just before this one answered it), so one that does is
    /// read again once the record has caught up: never the reason a wait on
    /// several is back at once, with nothing new to say. Only then, so a
    /// wait on what still runs never waits on the writer first.
    async fn any_undelivered(&self, thread: &ThreadId, handles: &mut [Handle], held: &Held<'_>) -> Result<bool, String> {
        if handles.iter().any(|handle| !matches!(handle, Handle::Job(_)) && handle.undelivered()) {
            return Ok(true);
        }
        if !handles.iter().any(Handle::undelivered) {
            return Ok(false);
        }
        self.caught_up(held).await;
        for handle in handles.iter_mut().filter(|handle| handle.undelivered()) {
            if let Handle::Job(job) = handle {
                self.read_again(thread, job).await?;
            }
        }
        none_gone(handles)?;
        Ok(held.given_up() || handles.iter().any(Handle::undelivered))
    }

    /// What a wait answers of each operation: its outcome, taken (and
    /// whether it was delivered already), or how it stands. Cut short
    /// anywhere (its node gave the call up), nothing is lost:
    /// 1. everything is read first (each job read again, then an ended
    ///    one's output), taking nothing;
    /// 2. peers' answers are taken, each held to go back to the runner
    ///    should the call be cut short before it answers;
    /// 3. what of it all still waits in the record to tell the thread
    ///    (ended jobs' ends, peers' answers queued for it, those this hub
    ///    took and those it read back from the transcript alike) is read,
    ///    the turn marked there and then for an answer that marks it
    ///    ([`HubOps::marks_reader`]): the last of the call's awaits;
    /// 4. consults' outcomes are taken, with no await after, and what step
    ///    3 found is let go, and what steps 2 and 4 took is the thread's,
    ///    once the node has the answer ([`HubOps::answers_with`]).
    ///
    /// A call given up takes and lets go nothing: the thread is told it all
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
                Handle::Consult(_) | Handle::Peer(_) | Handle::SaidPeer(_) => {}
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
        let mut lets_go = Vec::new();
        if !ended.is_empty() || peers.iter().any(|(_, _, taken)| taken.queued) || handles.iter().any(|handle| matches!(handle, Handle::SaidPeer(_))) {
            self.caught_up(held).await;
        }
        for (at, said) in ended {
            let Handle::Job(job) = &handles[at] else { continue };
            let waits = self.end_waits(thread, job).await;
            if waits {
                lets_go.push(LetGo::Job(job.id.clone()));
            }
            answers[at] = with_delivered(said, !waits);
        }
        let mut observed = Vec::with_capacity(peers.len());
        for (at, question, taken) in peers {
            let may = match taken.queued {
                true => self.may_answer(thread, &question, taken.already, held, &mut lets_go).await,
                false => Some(taken.already),
            };
            match may {
                Some(already) => observed.push(Observed { at, question, taken, already }),
                None => {
                    if let Handle::Peer(peer) = &handles[at] {
                        answers[at] = self.peer_waits_its_turn(&question, peer.peer.as_ref());
                    }
                }
            }
        }
        for (at, handle) in handles.iter().enumerate() {
            if let Handle::SaidPeer(back) = handle {
                answers[at] = match self.said_again(thread, back, held, &mut lets_go).await {
                    Some(already) => with_delivered(back.said.clone(), already),
                    None => self.peer_waits_its_turn(&back.question, Some(&back.by)),
                };
            }
        }
        let given_up = held.given_up();
        let mut taken: Vec<Taken> = self.answer_peers(handles, &mut answers, observed, given_up).into_iter().map(Taken::Peer).collect();
        for (at, handle) in handles.iter().enumerate() {
            if let Handle::Consult(waiter) = handle {
                // Given up: not taken, so the consult says it into its
                // thread itself as its waiter goes.
                answers[at] = match if given_up { None } else { waiter.take_held() } {
                    Some(outcome) => {
                        let said = with_delivered(outcome.outcome.clone(), outcome.already);
                        taken.push(Taken::Consult(outcome));
                        said
                    }
                    None => self.consults.still_running(waiter.op()),
                };
            }
        }
        self.answers_with(held, lets_go, taken);
        Ok(answers)
    }

    /// The peers' answers a wait took ([`HubOps::answers`]), each with
    /// whether it was delivered already as the record said
    /// ([`HubOps::may_answer`]), answered now unless its call was given up
    /// meanwhile (during the awaits after they were taken): then what was
    /// taken goes back to the runner as it is dropped, and each question is
    /// said as it stands, still open, never left as nothing (#25899 Minor 1).
    /// Those answered are given back, to be held until the node has the
    /// answer.
    fn answer_peers(&self, handles: &[Handle], answers: &mut [Value], observed: Vec<Observed>, given_up: bool) -> Vec<TakenPeer> {
        let mut answered = Vec::new();
        for Observed { at, question, taken, already } in observed {
            if given_up {
                drop(taken);
                if let Handle::Peer(peer) = &handles[at] {
                    answers[at] = self.peer_still_open(peer);
                }
            } else {
                answers[at] = Self::peer_settled(&question, taken.outcome.clone(), already);
                answered.push(taken);
            }
        }
        answered
    }

    async fn cancel(&self, thread: &ThreadId, held: &Held<'_>, arguments: &Value) -> Result<Value, String> {
        let (id, reason, close) = parse_cancel_closing(arguments)?;
        match Kind::of(&id) {
            Some(Kind::Consult) => {
                let (said, taken) = self.consults.cancel_op(thread, &id, reason.as_deref(), close).await?;
                self.answers_with(held, Vec::new(), taken.into_iter().map(Taken::Consult).collect());
                Ok(said)
            }
            Some(Kind::Job) => self.cancel_job(thread, &id, held).await,
            Some(Kind::PeerAsk) => self.cancel_peer(thread, &id, reason, held).await,
            None => Err(format!("{} is no operation handle", plain_handle(&id))),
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

/// Job `job` as `record` has it, where `thread` may wait on it (its own, or
/// one whose end is told to it, of a thread it sees), and whether its end
/// (once ended) still waits to reach `thread`. `Err` where the record could
/// not be read.
async fn read_job_in(record: &crate::record::Record, thread: &ThreadId, job: &JobId) -> Result<Option<(Job, bool)>, String> {
    let (of, id) = (thread.clone(), job.clone());
    record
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

/// [`HubOps::may_wait`] as `record` has it: `Ok(false)` for a handle that
/// names no job, `Err` where the record could not be read.
async fn may_wait_in(record: &crate::record::Record, thread: &ThreadId, job: &str) -> Result<bool, String> {
    match JobId::parse(job) {
        Ok(job) => Ok(read_job_in(record, thread, &job).await?.is_some()),
        Err(_) => Ok(false),
    }
}

/// What of `question`'s answer still waits in `record` to tell `thread`, for
/// a call made in `turn`. None where it could not be read: it may be one
/// that marks the turn that reads it (invariant 9), so it is not said.
async fn waits_to_tell_in(record: &crate::record::Record, thread: &ThreadId, question: &str, turn: Option<TurnId>) -> Option<PeerAnswerWaits> {
    let (asker, of) = (thread.clone(), question.to_owned());
    match record.read(move |store| store.peer_answer_waits(&asker, &of, turn.as_ref())).await {
        Ok(waits) => Some(waits),
        Err(err) => {
            eprintln!("pill-hub: what waits to tell thread {thread} of question {question} could not be read, so it is not said: {err}");
            None
        }
    }
}

/// Whether what a transcript keeps of what came back may be cut: an entry
/// keeps at most [`crate::peer_entries::ENTRY_TEXT_MOST`] characters, so one
/// that long may be the start of a longer one. The record's `peer-answer:`
/// message has it whole.
fn may_be_clipped(text: &str) -> bool {
    text.chars().count() >= crate::peer_entries::ENTRY_TEXT_MOST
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

    /// What an `op_wait` that names nothing did not read is the caller's own
    /// text: said sorted, at most six, each cut to 32 characters and made
    /// plain, as every other refusal says it.
    #[test]
    fn what_a_wait_did_not_read_is_said_at_most_six_each_cut_and_made_plain() {
        let refused = |keys: &[&str]| {
            let args = keys.iter().map(|key| ((*key).to_owned(), json!(1))).collect();
            parse_wait(&Value::Object(args)).unwrap_err()
        };
        let said = |unread: &str| format!("`id` or `ids` is needed: the operations to wait for ({unread} of `op_wait`). {WAIT_EXPECTED}");
        assert_eq!(refused(&["z6", "z5", "z4", "z3", "z2", "z1"]), said("`z1`, `z2`, `z3`, `z4`, `z5`, `z6` are no arguments"));
        // Those it reads are never counted.
        assert_eq!(refused(&["z8", "z7", "z6", "z5", "z4", "z3", "z2", "z1", "wait_ms"]), said("`z1`, `z2`, `z3`, `z4`, `z5`, `z6` +2 more are no arguments"));
        assert_eq!(refused(&[&"k".repeat(40)]), said(&format!("`{}` is no argument", "k".repeat(32))));
        assert_eq!(refused(&["a`b\nc\u{1b}d é"]), said("`a?b?c?d??` is no argument"));
    }

    /// A handle refused is the caller's own text: said back cut to
    /// [`HANDLE_CHARS`] and made plain, by a wait and a cancel alike.
    #[test]
    fn a_handle_that_is_none_is_said_back_cut_and_made_plain() {
        let kinds = "is no operation handle: a consult's starts `cst_`, a job's `job_`, a peer question's `pa_`";
        for (id, plain) in [
            ("run_1".to_owned(), "run_1".to_owned()),
            ("run\n1\u{1b}[0m`a b`é".to_owned(), "run?1??0m?a?b??".to_owned()),
            ("run\r\n\"x\"".to_owned(), "run???x?".to_owned()),
            ("r".repeat(HANDLE_CHARS), "r".repeat(HANDLE_CHARS)),
            ("r".repeat(HANDLE_CHARS + 1), format!("{}…", "r".repeat(HANDLE_CHARS))),
            ("é".repeat(5_000), format!("{}…", "?".repeat(HANDLE_CHARS))),
        ] {
            let said = format!("{plain} {kinds}");
            assert_eq!(parse_wait(&json!({ "id": id })).unwrap_err(), said, "{id:?}");
            assert_eq!(parse_wait(&json!({ "op": id })).unwrap_err(), said, "{id:?}");
            assert_eq!(parse_wait(&json!({ "ids": ["cst_1", id] })).unwrap_err(), said, "{id:?}");
            assert_eq!(parse_cancel(&json!({ "id": id })).unwrap_err(), said, "{id:?}");
        }
        // One that names a kind is kept whole, to be looked up as sent.
        let long = format!("job_{}", "x\n".repeat(100));
        assert_eq!(parse_wait(&json!({ "id": long })).unwrap().ids, [long.trim()]);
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

    /// A handle of any kind that names nothing of the thread's is said back
    /// cut and made plain, a consult's as a job's and a peer question's; a
    /// real one is said whole.
    #[tokio::test]
    async fn an_unknown_handle_is_said_back_cut_and_made_plain_whatever_its_kind() {
        let ops = HubOps::new(Arc::default());
        let thread = ThreadId::parse("thr_01JD0000000000000000000041").unwrap();
        for prefix in ["cst_", "job_", "pa_"] {
            let real = format!("{prefix}01ARZ3NDEKTSV4RRFFQ69G5FAV");
            for (id, plain) in [
                (real.clone(), real),
                (format!("{prefix}a\nb\u{1b}[1m`c` é"), format!("{prefix}a?b??1m?c???")),
                (format!("{prefix}{}", "x".repeat(5_000)), format!("{prefix}{}…", "x".repeat(HANDLE_CHARS - prefix.len()))),
            ] {
                for tool in TOOLS {
                    let (content, error) = ops.call(&thread, "c1", tool, &AssistantCaller::Work, &json!({ "id": id })).await;
                    assert_eq!((content.as_str(), error), ("", Some(format!("there is no operation {plain} of this thread"))), "{tool} {id:?}");
                }
            }
        }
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

    /// #35748 Minor 3: whether a thread may wait on a job, where the record
    /// cannot be read (`Record::stopped`), is `Err`, never said as another
    /// thread's (`Ok(false)`); a handle that names no job is `Ok(false)`
    /// without a read; with no record at all, nothing is waited on.
    #[tokio::test]
    async fn may_wait_says_a_record_that_could_not_be_read_apart() {
        let thread = ThreadId::parse("thr_01JD0000000000000000000041").unwrap();
        let stopped = crate::record::Record::stopped();
        let read = may_wait_in(&stopped, &thread, "job_01ARZ3NDEKTSV4RRFFQ69G5FAV").await;
        assert!(read.is_err(), "{read:?}");
        assert_eq!(crate::tools::job_wait_error(&read), crate::tools::JOB_NOT_CHECKED);
        assert_eq!(may_wait_in(&stopped, &thread, "job_not-an-id").await, Ok(false), "no job named: no read");
        assert_eq!(crate::tools::job_wait_error(&Ok(false)), crate::tools::JOB_NOT_WAITED);
        assert_eq!(HubOps::new(Arc::default()).may_wait(&thread, "job_01ARZ3NDEKTSV4RRFFQ69G5FAV").await, Ok(false), "no record: none");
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
        let fallback = crate::peer_waits::PeerFallback { asker: thread.clone(), question: "q1".into(), by: "thr_peer".into(), answered: true, text: "yes".into(), seq: 1, at: 5, turn: None, routine: None };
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

    /// #87110 Note 1: a wait for any of several is back at once for an answer
    /// that comes right after it looked for one, before it sleeps, never only
    /// once its time runs out on the question still open.
    #[tokio::test(start_paused = true)]
    async fn a_wait_for_any_is_back_for_an_answer_that_comes_as_it_looks() {
        let ops = HubOps::new(Arc::default());
        let thread = ThreadId::parse("thr_01JD0000000000000000000041").unwrap();
        for question in ["q1", "q2"] {
            ops.peer_waits.note_asked(&thread, question);
        }
        let (settling, asker) = (ops.peer_waits.clone(), thread.clone());
        ops.once_looked(move || {
            let back = crate::peer_waits::PeerFallback { asker: asker.clone(), question: "q1".into(), by: "thr_peer".into(), answered: true, text: "yes".into(), seq: 1, at: 5, turn: None, routine: None };
            assert!(settling.settle_op(&asker, "q1", yes(), Some(back)), "watched: taken");
        });
        let began = tokio::time::Instant::now();
        let (said, error) = ops.call(&thread, "c1", WAIT, &AssistantCaller::Work, &json!({ "ids": ["pa_q1", "pa_q2"], "mode": "any", "wait_ms": 60_000 })).await;
        assert_eq!(error, None);
        let said: Value = serde_json::from_str(&said).unwrap();
        let one = &said["ops"][0];
        assert_eq!((one["status"].as_str(), one["answer"].as_str(), one["already_delivered"].as_bool()), (Some("answered"), Some("yes"), Some(false)), "{said}");
        assert_eq!(said["ops"][1]["status"], "still_running", "{said}");
        assert!(began.elapsed() < Duration::from_secs(5), "woken by the answer, not its time running out: {:?}", began.elapsed());
    }

    /// #90476 F4: a wait for any of several, begun while one's answer is held for
    /// a blocking call: not back for it once that call has it, as delivered;
    /// but back at once, with it as news, when the call lets it go.
    #[tokio::test(start_paused = true)]
    async fn a_wait_for_any_is_back_for_a_held_answer_only_as_news() {
        let thread = ThreadId::parse("thr_01JD0000000000000000000041").unwrap();
        for claimed in [true, false] {
            let ops = HubOps::new(Arc::default());
            let steered = Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let count = steered.clone();
            ops.peer_waits.set_fallback(move |_| {
                count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            });
            ops.peer_waits.note_asked(&thread, "q2");
            let mut call = ops.peer_waits.watch(&thread, "ask");
            let back = crate::peer_waits::PeerFallback { asker: thread.clone(), question: "q1".into(), by: "thr_peer".into(), answered: true, text: "yes".into(), seq: 1, at: 5, turn: None, routine: None };
            assert_eq!(ops.peer_waits.settle_or_hold(&thread, "q1", yes(), back), crate::peer_waits::SettledFor::Held);
            let resolves = tokio::spawn(async move {
                // Past the moment `pa_q2` is given as it is attached.
                tokio::time::sleep(SETTLE_GRACE * 2).await;
                call.asked(if claimed { "q1" } else { "other" });
                call
            });
            let began = tokio::time::Instant::now();
            let (said, error) = ops.call(&thread, "c1", WAIT, &AssistantCaller::Work, &json!({ "ids": ["pa_q1", "pa_q2"], "mode": "any", "wait_ms": 60_000 })).await;
            assert_eq!(error, None);
            let said: Value = serde_json::from_str(&said).unwrap();
            let one = &said["ops"][0];
            assert_eq!((one["status"].as_str(), one["answer"].as_str(), one["already_delivered"].as_bool()), (Some("answered"), Some("yes"), Some(claimed)), "claimed {claimed}: {said}");
            assert_eq!(said["ops"][1]["status"], "still_running", "{said}");
            assert_eq!(began.elapsed() >= Duration::from_secs(60), claimed, "back early only for news");
            assert_eq!(steered.load(std::sync::atomic::Ordering::SeqCst), 0, "claimed {claimed}: never steered too");
            resolves.await.unwrap();
        }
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
        let (asker, peer) = asker_and_peer();
        let ask = |id: &str, state: PeerAskState| peer_ask(&peer, id, state, None);
        let ended = |id: &str, why: String| peer_ask(&peer, id, PeerAskState::Ended, Some(why));
        let most = crate::peer_entries::ENTRY_TEXT_MOST;
        let entries = vec![ask("q1", PeerAskState::Sent), peer_answer(&peer, "q1", "release/2.4"), ask("q2", PeerAskState::TimedOut), ended("q3", "é".repeat(most - 1)), ended("q4", "é".repeat(most))];
        let (ops, dir) = ops_reading("earlier", &asker, entries).await;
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
        // Phase 3a R1 P2-1: only one had whole may have its queued message
        // let go; one that may have been clipped (as long as an entry
        // keeps) never, though it came back unanswered.
        assert!(matches!(ops.attach_peer(&asker, "pa_q1").await, Ok(Handle::SaidPeer(back)) if !back.clipped), "answered, whole");
        assert!(matches!(ops.attach_peer(&asker, "pa_q2").await, Ok(Handle::Said(_))), "said open");
        assert!(matches!(ops.attach_peer(&asker, "pa_q3").await, Ok(Handle::SaidPeer(back)) if !back.clipped), "unanswered, whole");
        assert!(matches!(ops.attach_peer(&asker, "pa_q4").await, Ok(Handle::SaidPeer(back)) if back.clipped), "unanswered, maybe clipped");
        let (_, error) = ops.call(&peer, "c3", WAIT, &AssistantCaller::Work, &json!({ "id": "pa_q1" })).await;
        assert_eq!(error.as_deref(), Some("there is no operation pa_q1 of this thread"), "the asker's alone");
        let (_, error) = ops.call(&asker, "c4", WAIT, &AssistantCaller::Work, &json!({ "id": "pa_q9" })).await;
        assert_eq!(error.as_deref(), Some("there is no operation pa_q9 of this thread"), "never asked");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// itm_01MANPJ7DAHDJ5J4EZS9QHHM9S: a question this hub knows was asked,
    /// its transcript still saying it is open, is on its way: waited on past
    /// the moment it is given, and answered as it settles, never said settled
    /// before this hub kept it. Once its thread was archived nothing is on
    /// its way: said settled before, at once or after that moment, by
    /// `op_wait` and `op_cancel` alike; one with no entry is none at all.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_known_question_its_transcript_says_open_is_waited_on_until_its_thread_is_archived() {
        let (asker, peer) = asker_and_peer();
        let entries = ["q1", "q2"].map(|id| peer_ask(&peer, id, PeerAskState::Waiting, None)).to_vec();
        let (ops, dir) = ops_reading("known-open", &asker, entries).await;
        for question in ["q1", "q2", "q3"] {
            ops.peer_waits.note_asked(&asker, question);
        }
        assert!(matches!(ops.attach_peer(&asker, "pa_q1").await, Ok(Handle::Peer(_))), "still to come");
        let (settling, of) = (ops.peer_waits.clone(), asker.clone());
        let settles = tokio::spawn(async move {
            tokio::time::sleep(SETTLE_GRACE * 2).await;
            settling.settle_op(&of, "q1", yes(), None);
        });
        let (said, error) = ops.call(&asker, "c1", WAIT, &AssistantCaller::Work, &json!({ "id": "pa_q1", "wait_ms": 60_000 })).await;
        assert_eq!(error, None);
        let said: Value = serde_json::from_str(&said).unwrap();
        assert_eq!((said["status"].as_str(), said["answer"].as_str()), (Some("answered"), Some("yes")), "{said}");
        settles.await.unwrap();

        // Archived with both still asked, and restored: what came back
        // meanwhile was told nobody.
        ops.peer_waits.turn_ended(&asker, None);
        let asked = std::time::Instant::now();
        for (tool, arguments) in [(WAIT, json!({ "id": "pa_q2", "wait_ms": 300_000 })), (CANCEL, json!({ "id": "pa_q2" }))] {
            let (said, error) = ops.call(&asker, "c2", tool, &AssistantCaller::Work, &arguments).await;
            assert_eq!(error, None, "{tool}");
            let said: Value = serde_json::from_str(&said).unwrap();
            assert_eq!((said["status"].as_str(), said["why"].as_str()), (Some("unanswered"), Some(PEER_SETTLED_BEFORE)), "{tool}: {said}");
            let (_, error) = ops.call(&asker, "c3", tool, &AssistantCaller::Work, &json!({ "id": "pa_q3" })).await;
            assert_eq!(error.as_deref(), Some("there is no operation pa_q3 of this thread"), "{tool}: no entry of it");
        }
        assert!(asked.elapsed() < Duration::from_secs(60), "never waits out its wait: {:?}", asked.elapsed());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// itm_01MANPJ7DAHDJ5J4EZS9QHHM9S: a question this hub knows was asked
    /// and never settled here, whose transcript says how it came back, is
    /// said as the transcript has it: its outcome wins over one still to
    /// come.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_known_question_its_transcript_says_came_back_is_said_as_it_did() {
        let (asker, peer) = asker_and_peer();
        let entries = vec![
            peer_ask(&peer, "q1", PeerAskState::Sent, None),
            peer_answer(&peer, "q1", "release/2.4"),
            peer_ask(&peer, "q2", PeerAskState::Answered, Some("8443".into())),
            peer_ask(&peer, "q3", PeerAskState::Ended, Some("its turn ended".into())),
        ];
        let (ops, dir) = ops_reading("known-came-back", &asker, entries).await;
        let asked = std::time::Instant::now();
        for (question, status, key, text) in [("q1", "answered", "answer", "release/2.4"), ("q2", "answered", "answer", "8443"), ("q3", "unanswered", "why", "its turn ended")] {
            ops.peer_waits.note_asked(&asker, question);
            for (tool, arguments) in [(WAIT, json!({ "id": format!("pa_{question}"), "wait_ms": 300_000 })), (CANCEL, json!({ "id": format!("pa_{question}") }))] {
                let (said, error) = ops.call(&asker, "c1", tool, &AssistantCaller::Work, &arguments).await;
                assert_eq!(error, None, "{tool} {question}");
                let said: Value = serde_json::from_str(&said).unwrap();
                assert_eq!((said["status"].as_str(), said[key].as_str(), said["by"].as_str()), (Some(status), Some(text), Some(peer.as_str())), "{tool} {question}: {said}");
            }
        }
        assert_eq!(ops.peer_waits.asked_kept(), 3, "the premise: none settled here");
        assert!(asked.elapsed() < Duration::from_secs(60), "never waits out its wait: {:?}", asked.elapsed());
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn asker_and_peer() -> (ThreadId, ThreadId) {
        (ThreadId::parse("thr_01JD0000000000000000000041").unwrap(), ThreadId::parse("thr_01JD0000000000000000000042").unwrap())
    }

    /// The asker's own entry of question `id`, asked of `peer`.
    fn peer_ask(peer: &ThreadId, id: &str, state: PeerAskState, answer: Option<String>) -> EntryBody {
        EntryBody::PeerAsk {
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
            answer,
            answered_at: None,
        }
    }

    /// An answer of `peer`'s to question `id` that came with no turn waiting.
    fn peer_answer(peer: &ThreadId, id: &str, answer: &str) -> EntryBody {
        EntryBody::PeerAnswer { ask_id: id.into(), peer_thread: peer.clone(), peer_label: "Peer".into(), arrival: pill_proto::transcript::PeerArrival::Async, answer: answer.into() }
    }

    /// The tools over a transcript of `asker`'s that holds `entries`, and
    /// the folder it is in.
    async fn ops_reading(name: &str, asker: &ThreadId, entries: Vec<EntryBody>) -> (HubOps, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("pill-hub-ops-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let node: pill_proto::NodeId = pill_proto::IdGen::new().id(1);
        let outbox = crate::outbox::Outbox::with_bound(16);
        let (line, _out) = outbox.line();
        outbox.put(&node, 1, line);
        let (marks, _marks) = tokio::sync::mpsc::unbounded_channel();
        let grouping = crate::transcripts::Grouping { every: Duration::from_millis(5), most: 1_000, backlog: 10_000 };
        let transcripts = Transcripts::open(&dir.join("transcripts.db"), grouping, outbox, marks).unwrap();
        for ((seq, block), entry) in (1u64..).zip(20u64..).zip(entries) {
            let piece = pill_proto::wire::EntryFrame { thread: asker.clone(), seq, at: 1_000 + seq as i64, block, open: false, entry: Some(entry), detail: None, turn: None, ask: None, retract: false };
            transcripts.take(&node, &piece);
            transcripts.write(&node, piece).await;
        }
        transcripts.flush().await;
        (HubOps { transcripts: Some(transcripts), ..HubOps::new(Arc::default()) }, dir)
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

        let whole = |peer: &Thread| peer.last_turn.as_ref()?.reason.clone();
        let parked = PeerTrouble::of(&peer("warm", true, over("interrupted", 2_000, Some(UNREACHED))), "q1", whole).expect("not started on");
        assert_eq!(parked, PeerTrouble { state: "warm", why: format!("the asked thread's last turn was interrupted before it took the question: {UNREACHED}") });
        let again = PeerTrouble::of(&peer("running", true, over("interrupted", 2_000, Some(UNREACHED))), "q1", whole).expect("tried again, not taken yet");
        assert_eq!(again.state, "running");
        let failed = PeerTrouble::of(&peer("warm", true, over("failed", 1_000, None)), "q1", whole).expect("failed");
        assert_eq!(failed.why, "the asked thread's last turn failed before it took the question");
        // Cut by characters, never bytes: one over the bound is cut to it,
        // its ellipsis counted; one at it is whole.
        let why = |reason: String| PeerTrouble::of(&peer("warm", true, over("failed", 2_000, Some(&reason))), "q1", whole).unwrap().why;
        let said = |reason: String| format!("the asked thread's last turn failed before it took the question: {reason}");
        assert_eq!(PEER_WHY_MOST, 400);
        assert_eq!(why("é".repeat(400)), said("é".repeat(400)), "whole at the bound");
        assert_eq!(why("é".repeat(401)), said(format!("{}\u{2026}", "é".repeat(399))), "400 characters, the ellipsis one of them");

        for (what, row, question) in [
            ("its node took it", peer("running", false, over("interrupted", 2_000, Some(UNREACHED))), "q1"),
            ("ended before it was asked", peer("running", true, over("interrupted", 999, Some(UNREACHED))), "q1"),
            ("ended well", peer("queued", true, over("completed", 2_000, None)), "q1"),
            ("never ran", peer("running", true, Value::Null), "q1"),
            ("another question", peer("warm", true, over("failed", 2_000, None)), "q2"),
        ] {
            assert_eq!(PeerTrouble::of(&row, question, whole), None, "{what}");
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

    /// Why the asked thread could not start on a question is told the asker
    /// as a read of that thread's row tells it: never by the name of a machine
    /// it is not told of.
    #[test]
    fn why_a_question_was_not_started_on_names_no_machine_its_asker_is_not_told_of() {
        use crate::reads::turn_reasons::{Two, MAC};
        let mut two = Two::new();
        let office = two.office.clone();
        let peer = two.thread(&office, "Peer");
        let mut row = two.failed(&peer, &format!("{MAC} went away"));
        let waiting: Thread = serde_json::from_value(json!({
            "id": peer, "title": "Peer", "state": "warm", "origin": { "kind": "import", "from": "a test" }, "rev": 0, "created_rev": 0,
            "peer_questions": [{ "id": "q1", "from": two.outside, "text": "Which port?", "at": 1_000, "blocking": true }],
            "queued": [{ "id": "q1", "text": "Which port?", "by": { "kind": "thread", "thread": two.outside }, "at": 1_000 }],
        }))
        .unwrap();
        (row.peer_questions, row.queued) = (waiting.peer_questions, waiting.queued);
        let why = |asker: &ThreadId| PeerTrouble::of(&row, "q1", |peer| crate::reads::last_turn_told(&two.store, asker, peer)).expect("not started on").why;
        assert_eq!(why(&two.outside), format!("the asked thread's last turn failed before it took the question: {}", pill_record::UNTOLD_TURN));
        assert_eq!(why(&two.inside), format!("the asked thread's last turn failed before it took the question: {MAC} went away"));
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
        let fallback = crate::peer_waits::PeerFallback { asker: thread.clone(), question: "q1".into(), by: "thr_peer".into(), answered: true, text: "yes".into(), seq: 1, at: 5, turn: None, routine: None };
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
        let fallback = crate::peer_waits::PeerFallback { asker: thread.clone(), question: "q1".into(), by: "thr_peer".into(), answered: true, text: "yes".into(), seq: 1, at: 5, turn: None, routine: None };
        assert!(ops.peer_waits.settle_op(&thread, "q1", PeerOutcome::Answered { by: "thr_peer".into(), text: "yes".into() }, Some(fallback.clone())));
        let handles = vec![Handle::Peer(Box::new(PeerOp { question: "q1".into(), watch, peer: None, asked_at: None, trouble: None }))];
        let Handle::Peer(peer) = &handles[0] else { unreachable!() };
        let taken = peer.watch.take().expect("settled: taken");
        // Nothing of it queued in the record: as taken.
        let already = taken.already;
        let mut answers = vec![Value::Null];
        ops.answer_peers(&handles, &mut answers, vec![Observed { at: 0, question: "q1".into(), taken, already }], true);
        assert_eq!((answers[0]["status"].as_str(), answers[0]["op"].as_str(), answers[0]["kind"].as_str()), (Some("still_running"), Some("pa_q1"), Some("peer_ask")), "{}", answers[0]);
        assert_eq!(*handed.lock().unwrap(), vec![fallback], "what it took goes back to the runner at once");

        // Not given up: answered as taken (one that reached the thread
        // another way, no fallback, as delivered already).
        let watch = ops.peer_waits.watch_op(&thread, "q2");
        assert!(!ops.peer_waits.settle_op(&thread, "q2", PeerOutcome::Answered { by: "thr_peer".into(), text: "no".into() }, None), "no fallback: nothing for a wait to take from the runner");
        let handles = vec![Handle::Peer(Box::new(PeerOp { question: "q2".into(), watch, peer: None, asked_at: None, trouble: None }))];
        let Handle::Peer(peer) = &handles[0] else { unreachable!() };
        let taken = peer.watch.take().expect("settled: taken");
        // Nothing of it queued in the record: as taken.
        let already = taken.already;
        ops.answer_peers(&handles, &mut answers, vec![Observed { at: 0, question: "q2".into(), taken, already }], false);
        assert_eq!((answers[0]["status"].as_str(), answers[0]["answer"].as_str(), answers[0]["already_delivered"].as_bool()), (Some("answered"), Some("no"), Some(true)), "{}", answers[0]);
    }

    /// What a call's answer tells is kept to be let go only where its node
    /// may still take the answer and the record can check its turn: never
    /// for a call given up, or one whose turn could not be read (audit m2).
    /// It goes once, by the node's word either way.
    #[tokio::test]
    async fn an_answer_lets_go_only_what_a_call_still_waited_for_in_a_known_turn_told() {
        let ops = HubOps::new(Arc::default());
        let thread = ThreadId::parse("thr_01JD0000000000000000000041").unwrap();
        let turn = TurnId::parse("trn_01JD0000000000000000000001").unwrap();
        let told = || vec![LetGo::Peer("q1".into())];
        let mut held = ops.hold(&thread, "c1");
        assert_eq!(held.turn, CallTurn::Unknown);
        ops.answers_with(&held, told(), Vec::new());
        assert_eq!(ops.answers_on_their_way(), 0, "its turn not read: left to be told");
        for known in [CallTurn::In(turn), CallTurn::Between] {
            held.turn = known;
            ops.answers_with(&held, Vec::new(), Vec::new());
            assert_eq!(ops.answers_on_their_way(), 0, "nothing told");
            ops.answers_with(&held, told(), Vec::new());
            assert_eq!(ops.answers_on_their_way(), 1);
            ops.answer_taken(&ThreadId::parse("thr_01JD0000000000000000000042").unwrap(), "c1");
            ops.answer_dropped(&thread, "c2");
            assert_eq!(ops.answers_on_their_way(), 1, "that thread's call alone");
            ops.answer_dropped(&thread, "c1");
            assert_eq!(ops.answers_on_their_way(), 0);
        }
        ops.answers_with(&held, told(), Vec::new());
        ops.answer_taken(&thread, "c1");
        assert_eq!(ops.answers_on_their_way(), 0);
        ops.give_up(&thread, "c1");
        ops.answers_with(&held, told(), Vec::new());
        assert_eq!(ops.answers_on_their_way(), 0, "given up: left to be told");
    }

    /// P2-2: what an answer took from the runner is its thread's only once
    /// its node has it. Refused there, given up, never to be sent again, or
    /// its turn over with no word of it, it goes back to the runner, once.
    #[tokio::test]
    async fn a_peers_answer_taken_goes_back_unless_the_node_has_the_answer() {
        let ops = HubOps::new(Arc::default());
        let thread = ThreadId::parse("thr_01JD0000000000000000000041").unwrap();
        let handed = Arc::new(Mutex::new(Vec::new()));
        let into = handed.clone();
        ops.peer_waits.set_fallback(move |fallback| into.lock().unwrap().push(fallback.question));
        let take = |question: &str| {
            let watch = ops.peer_waits.watch_op(&thread, question);
            let fallback = crate::peer_waits::PeerFallback { asker: thread.clone(), question: question.into(), by: "thr_peer".into(), answered: true, text: "yes".into(), seq: 1, at: 5, turn: None, routine: None };
            assert!(ops.peer_waits.settle_op(&thread, question, PeerOutcome::Answered { by: "thr_peer".into(), text: "yes".into() }, Some(fallback)));
            watch.take().expect("settled: taken")
        };
        let back = || std::mem::take(&mut *handed.lock().unwrap());
        let turn = TurnId::parse("trn_01JD0000000000000000000001").unwrap();
        let mut held = ops.hold(&thread, "c1");

        held.turn = CallTurn::In(turn.clone());
        ops.answers_with(&held, Vec::new(), vec![Taken::Peer(take("had"))]);
        assert_eq!((ops.answers_on_their_way(), back()), (1, vec![]), "held while the answer is on its way");
        ops.answer_taken(&thread, "c1");
        assert_eq!((ops.answers_on_their_way(), back()), (0, vec![]), "its thread has it");

        ops.answers_with(&held, vec![LetGo::Peer("q".into())], vec![Taken::Peer(take("refused"))]);
        ops.answer_dropped(&thread, "c1");
        assert_eq!((ops.answers_on_their_way(), back()), (0, vec!["refused".to_owned()]));
        ops.answer_dropped(&thread, "c1");
        assert_eq!(back(), Vec::<String>::new(), "once");

        ops.answers_with(&held, Vec::new(), vec![Taken::Peer(take("unsaid"))]);
        ops.turn_ended(&thread, Some("trn_01JD0000000000000000000009"));
        assert_eq!((ops.answers_on_their_way(), back()), (1, vec![]), "another turn's end");
        ops.turn_ended(&thread, Some(turn.as_str()));
        assert_eq!((ops.answers_on_their_way(), back()), (0, vec!["unsaid".to_owned()]));

        // Given up by that turn's end: a call that answers after it.
        ops.answers_with(&held, Vec::new(), vec![Taken::Peer(take("late"))]);
        assert_eq!((ops.answers_on_their_way(), back()), (0, vec!["late".to_owned()]));

        // Made between turns: any turn's end gives back what it took, and
        // leaves what it lets go.
        let mut between = ops.hold(&thread, "c2");
        between.turn = CallTurn::Between;
        ops.answers_with(&between, vec![LetGo::Peer("q".into())], vec![Taken::Peer(take("between"))]);
        ops.turn_ended(&thread, Some(turn.as_str()));
        assert_eq!((ops.answers_on_their_way(), back()), (1, vec!["between".to_owned()]));

        // At rest, with no turn to end: its node gone for good, or the work
        // that made it done, gives it back all the same. Another thread's
        // stays, and so does one made in a turn, that turn's end's to give
        // back.
        let other = ThreadId::parse("thr_01JD0000000000000000000042").unwrap();
        let made = |call: &str, turn: CallTurn| {
            let mut held = ops.hold(&thread, call);
            ops.calls().get_mut(&held.key).expect("kept").turn = turn.clone();
            held.turn = turn;
            held
        };
        ops.answer_dropped(&thread, "c2");
        drop((held, between));
        for over in ["node gone", "work done"] {
            let ends = |of: &ThreadId| if over == "node gone" { ops.node_gone(of) } else { ops.work_done(of) };
            let question = |what: &str| format!("{over}, {what}");
            let had = made("had", CallTurn::Between);
            ops.answers_with(&had, Vec::new(), vec![Taken::Peer(take(&question("had")))]);
            ops.answer_taken(&thread, "had");
            let in_turn = made("in a turn", CallTurn::In(turn.clone()));
            ops.answers_with(&in_turn, Vec::new(), vec![Taken::Peer(take(&question("in a turn")))]);
            let unsaid = made("unsaid", CallTurn::Between);
            ops.answers_with(&unsaid, vec![LetGo::Peer("q".into())], vec![Taken::Peer(take(&question("unsaid")))]);
            drop((had, in_turn, unsaid));
            ends(&other);
            assert_eq!((ops.answers_on_their_way(), back()), (2, vec![]), "{over}: another thread's");
            assert_eq!(ops.resting(), HashSet::from([thread.clone()]), "an answer's of no turn, though its call is done");
            ends(&thread);
            assert_eq!((ops.answers_on_their_way(), back()), (2, vec![question("unsaid")]), "what the record holds may still be let go");
            assert_eq!(ops.resting(), HashSet::new(), "{over}: nothing more to give back, a turn's own aside");
            ends(&thread);
            assert_eq!(back(), Vec::<String>::new(), "{over}: once");
            ops.answer_taken(&thread, "in a turn");
            ops.answer_dropped(&thread, "unsaid");
            assert_eq!((ops.answers_on_their_way(), back()), (0, vec![]), "{over}: had in its turn");
        }

        // Its turn never read: nothing is let go, what it took is held.
        let unread = ops.hold(&thread, "c3");
        ops.answers_with(&unread, vec![LetGo::Peer("q".into())], vec![Taken::Peer(take("unread"))]);
        ops.answer_dropped(&thread, "c3");
        assert_eq!(back(), ["unread".to_owned()]);
    }

    /// Invariant 9: what waits to tell a thread of a question, not readable
    /// just now, may be an answer that marks the turn that reads it: it is
    /// never taken for one that does not.
    #[tokio::test]
    async fn an_answer_whose_marks_cannot_be_read_is_not_said() {
        let thread = ThreadId::parse("thr_01JD0000000000000000000041").unwrap();
        assert_eq!(waits_to_tell_in(&crate::record::Record::stopped(), &thread, "q1", None).await, None);
    }

    /// A call that catches up with the record waits for the hub's writes
    /// sent before it, and holds back no member's command sent after it: a
    /// person's still goes ahead of them all.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_call_catching_up_never_holds_back_a_members_command() {
        use pill_proto::Envelope;
        use std::sync::atomic::AtomicBool;
        let dir = std::env::temp_dir().join(format!("pill-hub-ops-catching-up-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
        let config = crate::Config::at(&dir);
        let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = crate::Hub::start(config, clock).await.unwrap();
        let ops = hub.tools.ops();
        let held = ops.hold(&ThreadId::parse("thr_01JD0000000000000000000041").unwrap(), "c1");

        let (inside, entered) = tokio::sync::oneshot::channel();
        let (go, gone) = std::sync::mpsc::channel::<()>();
        let record = hub.record.clone();
        let holding = tokio::spawn(async move {
            let hold = move |_: &pill_record::SqliteStore| {
                let _ = inside.send(());
                let _ = gone.recv();
                Ok(())
            };
            record.maintain(hold).await
        });
        entered.await.expect("the writer held");

        // Sent one after the other, each as it is first polled.
        let wrote = Arc::new(AtomicBool::new(false));
        let writes = wrote.clone();
        let mut hubs = Box::pin(hub.record.maintain(move |store| {
            writes.store(true, Ordering::SeqCst);
            Ok(store.all::<Thread>()?.iter().any(|row| json!(row).to_string().contains("Sent by a member")))
        }));
        let mut catching = Box::pin(async {
            ops.caught_up(&held).await;
            wrote.load(Ordering::SeqCst)
        });
        let create = Command::ThreadCreate(serde_json::from_value(json!({ "title": "Sent by a member" })).unwrap());
        let mut members = Box::pin(hub.record.apply(Envelope::new("a-members", Actor::Member { member: owner }, create)));
        let brief = Duration::from_millis(50);
        assert!(tokio::time::timeout(brief, &mut hubs).await.is_err());
        assert!(tokio::time::timeout(brief, &mut catching).await.is_err());
        assert!(tokio::time::timeout(brief, &mut members).await.is_err());
        go.send(()).unwrap();
        let (members_first, caught_up, applied) = tokio::join!(hubs, catching, members);
        applied.unwrap();
        assert!(members_first.unwrap(), "the member's command ran ahead of the hub's write sent before it");
        assert!(caught_up, "and the call waited for that write");
        holding.await.unwrap().unwrap();
        drop(held);
        hub.stop().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An answer that came back and is not said to a call says so: nothing
    /// to wait for there, whatever `still_running` says of the rest.
    #[test]
    fn an_answer_kept_from_a_call_tells_it_not_to_wait_again() {
        let ops = HubOps::new(Arc::default());
        let said = ops.peer_waits_its_turn("q1", None);
        assert_eq!((said["status"].as_str(), said["op"].as_str(), said["can_wait"].as_bool(), said["auto_deliver"].as_bool()), (Some("still_running"), Some("pa_q1"), Some(false), Some(true)), "{said}");
        assert_eq!(said["note"], PEER_WAITS_ITS_TURN);
    }

    /// #25899 Minor 2: a turn's end gives up only the calls made in that
    /// turn (and those whose turn could not be read); one made between turns
    /// or in the turn after (a late end of the turn before) goes on, until
    /// its thread parks or is stopped (`None`). Another thread's never.
    #[tokio::test]
    async fn a_turns_end_gives_up_only_that_turns_calls() {
        let ops = HubOps::new(Arc::default());
        let thread = ThreadId::parse("thr_01JD0000000000000000000041").unwrap();
        let other = ThreadId::parse("thr_01JD0000000000000000000042").unwrap();
        fn in_turn<'a>(ops: &'a HubOps, thread: &ThreadId, call: &str, turn: CallTurn) -> Held<'a> {
            let mut held = ops.hold(thread, call);
            ops.calls().get_mut(&held.key).expect("kept").turn = turn.clone();
            held.turn = turn;
            held
        }
        let (turn_1, turn_2) = (TurnId::parse("trn_01JD0000000000000000000001").unwrap(), TurnId::parse("trn_01JD0000000000000000000002").unwrap());
        let first = in_turn(&ops, &thread, "c1", CallTurn::In(turn_1.clone()));
        let ran_ahead = in_turn(&ops, &thread, "c2", CallTurn::In(turn_2.clone()));
        let between = in_turn(&ops, &thread, "c3", CallTurn::Between);
        let unread = in_turn(&ops, &thread, "c4", CallTurn::Unknown);
        let theirs = in_turn(&ops, &other, "c1", CallTurn::In(turn_1.clone()));
        assert_eq!((first.turn.named(), between.turn.named(), unread.turn.named()), (Some(Some(turn_1.clone())), Some(None), None), "the calling turn named only where it was read");
        ops.turn_ended(&thread, Some(turn_1.as_str()));
        assert!(first.given_up() && unread.given_up(), "that turn's, and one not read");
        assert!(!ran_ahead.given_up(), "a late end of the turn before never ends the next turn's call");
        assert!(!between.given_up(), "one made between turns outlives a turn it was not in");
        assert!(!theirs.given_up(), "another thread's never");
        ops.turn_ended(&thread, Some(turn_2.as_str()));
        assert!(ran_ahead.given_up() && !between.given_up());
        // The work done leaves a call in flight be; its node gone for good
        // gives up those of no turn alone.
        let in_next = in_turn(&ops, &thread, "c5", CallTurn::In(TurnId::parse("trn_01JD0000000000000000000003").unwrap()));
        ops.work_done(&thread);
        assert!(!between.given_up(), "its node gives it up itself");
        let left = in_turn(&ops, &thread, "c6", CallTurn::Between);
        ops.node_gone(&other);
        assert!(!left.given_up() && !between.given_up(), "another thread's node");
        assert_eq!(ops.resting(), HashSet::from([thread.clone()]), "a call in flight of no turn; {other}'s is its turn's");
        ops.node_gone(&thread);
        assert!(left.given_up() && between.given_up() && !in_next.given_up(), "nobody waits for them; a turn's own end is its own");
        ops.turn_ended(&thread, None);
        assert!(in_next.given_up(), "parked or stopped: every call of the thread");
        assert!(!theirs.given_up());
        drop((first, ran_ahead, between, unread, theirs, in_next, left));
        assert_eq!(ops.calls_kept(), 0, "let go with the calls");
    }

    /// itm_01MBAKAV75GZ7WYHA01HKKRW3Z: the runner says a turn's end some time
    /// after the record has it, so it may come while the turn of a call made
    /// since is being read. It gives up the call only if that was its turn,
    /// or its turn proves not to be readable; so does its node gone, of a
    /// call of no turn. Neither is acted on before the turn is read.
    #[tokio::test]
    async fn what_comes_while_a_calls_turn_is_read_is_looked_at_with_that_turn() {
        let ops = HubOps::new(Arc::default());
        let thread = ThreadId::parse("thr_01JD0000000000000000000041").unwrap();
        let other = ThreadId::parse("thr_01JD0000000000000000000042").unwrap();
        let (turn_1, turn_2) = (TurnId::parse("trn_01JD0000000000000000000001").unwrap(), TurnId::parse("trn_01JD0000000000000000000002").unwrap());
        let (in_1, in_2) = (CallTurn::In(turn_1.clone()), CallTurn::In(turn_2.clone()));
        let end_1 = || ops.turn_ended(&thread, Some(turn_1.as_str()));
        let both_end = || {
            end_1();
            ops.turn_ended(&thread, Some(turn_2.as_str()));
        };
        let gone = || ops.node_gone(&thread);
        let end_1_and_gone = || {
            end_1();
            gone();
        };
        let theirs = || {
            ops.turn_ended(&other, None);
            ops.node_gone(&other);
        };
        let cases: [(&str, &dyn Fn(), &CallTurn, bool); 16] = [
            ("its turn ended", &end_1, &in_1, true),
            ("the turn before ended late", &end_1, &in_2, false),
            ("the turn before it, made between turns, ended late", &end_1, &CallTurn::Between, false),
            ("a turn ended, its own not readable", &end_1, &CallTurn::Unknown, true),
            ("the turn before ended, then its own", &both_end, &in_2, true),
            ("its turn ended, then the next", &both_end, &in_1, true),
            ("two turns it was not in ended", &both_end, &CallTurn::Between, false),
            ("its node gone, a turn's", &gone, &in_1, false),
            ("its node gone, made between turns", &gone, &CallTurn::Between, true),
            ("its node gone, its turn not readable", &gone, &CallTurn::Unknown, true),
            ("its turn ended and its node gone", &end_1_and_gone, &in_1, true),
            ("the turn before ended and its node gone", &end_1_and_gone, &in_2, false),
            ("made between turns, a turn ended and its node gone", &end_1_and_gone, &CallTurn::Between, true),
            ("another thread's", &theirs, &in_1, false),
            ("another thread's, made between turns", &theirs, &CallTurn::Between, false),
            ("another thread's, its turn not readable", &theirs, &CallTurn::Unknown, false),
        ];
        let given_up = |call: &str| *ops.calls()[&(thread.clone(), call.to_owned())].given_up.borrow();
        for (what, comes, turn, gives_up) in cases {
            let held = ops
                .held_in(&thread, "c1", async {
                    assert_eq!(ops.resting(), HashSet::from([thread.clone()]), "{what}: not known to be a turn's yet");
                    comes();
                    tokio::task::yield_now().await;
                    assert!(!given_up("c1"), "{what}: not before its turn is read");
                    turn.clone()
                })
                .await;
            assert_eq!((held.given_up(), &held.turn), (gives_up, turn), "{what}");
            assert_eq!(ops.resting().is_empty(), turn.in_a_turn(), "{what}");
            // Read, a turn's end is acted on as it comes again.
            end_1();
            assert_eq!(held.given_up(), gives_up || turn.ended_by(Some(turn_1.as_str())), "{what}, then turn 1's end");
            drop(held);
            assert_eq!(ops.calls_kept(), 0, "{what}: let go with the call");
        }
    }

    /// Its node's own give-up, and its thread parked or stopped, give a call
    /// up at once while its turn is read, whatever that turn proves to be;
    /// so does a give-up that came before it was held.
    #[tokio::test]
    async fn a_call_given_up_while_its_turn_is_read_stays_given_up() {
        let ops = HubOps::new(Arc::default());
        let thread = ThreadId::parse("thr_01JD0000000000000000000041").unwrap();
        let turn = TurnId::parse("trn_01JD0000000000000000000001").unwrap();
        let given_up = || *ops.calls()[&(thread.clone(), "c1".to_owned())].given_up.borrow();
        for made in [CallTurn::In(turn), CallTurn::Between, CallTurn::Unknown] {
            for how in ["given up", "parked", "given up before"] {
                if how == "given up before" {
                    ops.give_up(&thread, "c1");
                }
                let held = ops
                    .held_in(&thread, "c1", async {
                        match how {
                            "given up" => ops.give_up(&thread, "c1"),
                            "parked" => ops.turn_ended(&thread, None),
                            _ => {}
                        }
                        assert!(given_up(), "{how}: at once");
                        ops.turn_ended(&thread, Some("trn_01JD0000000000000000000009"));
                        made.clone()
                    })
                    .await;
                assert!(held.given_up(), "{how}, made {made:?}");
            }
        }
        assert_eq!(ops.calls_kept(), 0, "let go with the calls");
    }

    /// A call stopped while its turn is read leaves nothing kept of it.
    #[tokio::test]
    async fn a_call_stopped_while_its_turn_is_read_is_let_go() {
        let ops = HubOps::new(Arc::default());
        let thread = ThreadId::parse("thr_01JD0000000000000000000041").unwrap();
        let reading = ops.held_in(&thread, "c1", std::future::pending());
        assert!(tokio::time::timeout(Duration::from_millis(5), reading).await.is_err());
        assert_eq!(ops.calls_kept(), 0);
    }
}
