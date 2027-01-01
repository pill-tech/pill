//! Phase 3a: jobs (`job_...`) and peer questions (`pa_...`) waited on and
//! stopped through `op_wait` and `op_cancel`, end to end through the hub's
//! runner and tools, with a stand-in node running two threads:
//!
//! 1. A question that does not block names its handle (`op`); an `op_wait`
//!    on it takes the answer as it comes (`already_delivered: false`), and
//!    the answer is never steered into the asking turn as well.
//! 2. An answer steered before any wait is answered to a later `op_wait`
//!    at once, as delivered already.
//! 3. A wait on several cut short (its node gives the call up) after it
//!    took an answer hands that answer back: it is steered into the asking
//!    turn, never lost.
//! 4. `op_cancel` withdraws an open question: it leaves the peer's row, the
//!    asker is never steered about it, and a later wait has it settled.
//! 5. A job's end is waited on: `still_running` (with what was heard of it)
//!    while it runs, its end and the last of its output once it ends, the
//!    end counted told (its `job-ended:` message let go, so the thread
//!    never wakes for it), and a second wait has it as delivered.
//! 6. `op_cancel` of a job that runs stops it on its node; one ended is
//!    said as it ended, not cancelled.
//! 7. One `op_wait` over a job and a question at once (`any`).
//! 8. Another thread's job or question reads as none at all.
//! 9. A `job_start` waiting on its job whose call is given up (its node
//!    cancels it) stops waiting and counts nothing told: the job's end,
//!    after, still waits in the thread's queue to wake it.
//! 10. Wiring (#25899 Minor 4): an `op_cancel` held waiting for the job it
//!     stopped to end is let go at once when its node cancels the call
//!     (`Tools::cancel` -> `HubOps::give_up`), and
//! 11. when its turn ends (the runner's `TurnEnded` -> `HubOps::turn_ended`,
//!     scoped to the turn the call was made in), never held its full
//!     settle time.
//! 12. An answer the record queued for the asker (asked in a turn that is
//!     over, answered while a later one runs) is taken by an `op_wait` in
//!     that later turn as nobody's yet, and its queued message is let go
//!     (`hub.peer_observed`) once the node has the answer: the asker is
//!     never woken for it again.
//! 13. `op_cancel` of such a queued answer says it as it ended, as nobody's
//!     yet (`already_delivered: false`), and lets its queued message go the
//!     same way; cancelled again, it is delivered already.
//! 14. A question whose thread's turn could not start is still open to an
//!     `op_wait`, which says why; once that thread takes it, no longer.
//! 15. Another thread's job whose end this one is told of is no operation
//!     of it once a sealed wall is between them, and
//! 16. nor is one that ended before the wall, to a wait on several under
//!     way as it went up.
//! 17. A routine's answer to a clean turn that asked and runs on is queued,
//!     not steered: a wait of that turn over it and a job (`any`) is back
//!     with it at once, and the turn is the run's from there.
//! 18. Read from the asker's transcript, the hub keeping its outcome no
//!     more, such an answer marks the turn the same, to `op_wait` and to
//!     `op_cancel`.
//! 19. M4: such a queued answer this hub no longer keeps (it restarted, or
//!     let it go past its most kept), read back from the asker's
//!     transcript, still has its queued message let go by the `op_wait`
//!     (or `op_cancel`) that answers it first; asked again, delivered.
//!     One as long as a transcript's entry keeps may be cut there: its
//!     queued message, which has it whole, stays.
//! 20. `op_cancel`'s race: the answer lands after the cancel attached the
//!     open question, before its withdrawal reached the record; the cancel
//!     loses, says the answer as nobody's yet and lets its message go.
//! 21. #35748 Minor 2: an `op_cancel` made between turns reads its turn as
//!     `Between` (never `Unknown`): a later turn's end never gives it up.
//! 22. #35748 Minor 3: a thread's own `job_start` names its job's handle.
//! 23. An `op_wait` that began (called directly, or through `tool_run`) is
//!     let finish when its node cancels it, never aborted: it takes what
//!     it answers with.
//! 24. A routine's answer that the transcript may have cut is not said to a
//!     clean turn at all while its message waits: nothing would mark that
//!     turn. It says so, and that the answer comes by itself; a turn that
//!     carries the routine's mark already has it said.
//! 25. An answer its node waited for no longer when it came (given up while
//!     the answer was on its way: `Applied { ok: false }`) lets nothing go:
//!     a later wait has it all as nobody's yet, and what no wait answers
//!     wakes the thread as its turn ends.
//! 26. An answer lost on its way (the node says nothing of it) lets nothing
//!     go either, until the same call, sent again, has it.
//! 27. A peer's answer taken from the runner while the asking turn runs is
//!     the wait's only once its node has the answer: refused there, it is
//!     steered into that turn; the turn over with no word of it, it goes
//!     into the thread's next message.
//! 28. The node's line drops while an `op_wait` holds on a job, and the job
//!     ends meanwhile: its end still waits to wake the thread, once the
//!     node is back.
//! 29. An `any` wait sent right after one that answered a job's end waits
//!     for the rest, though the record has yet to write that end down as
//!     told.
//! 30. A routine's queued answer marks the turn before a call's answer with
//!     it goes out, and leaves the queue only once the node has it: refused
//!     there, or the turn over with no word of it, a turn of the run's own
//!     tells it, once.
//! 31. Refused and asked again in the same turn, it is nobody's yet still,
//!     and told once: had then, the asker is never woken for it.
//! 32. The same of an answer sent on the local key's word alone.
//! 33. A wait is counted from when the hub took the call (`*_since`), on
//!     its own monotonic clock: one spent already answers how the job stands
//!     at once (its handle, or its end), one partly spent waits only what is
//!     left, and `op_wait` the same.
//! 34. A thread on a harness with a ceiling for a tool (Antigravity) is
//!     answered under it, on a line with nothing wrong, by each call that
//!     waits on purpose, as when its wait runs out; one on any other
//!     harness waits as long as it asks.
//! 35. So is its `job_start` with a longer `wait_ms`, the job going on.
//! 36. A wait is counted from when the call came in: one that waited for
//!     its turn at the hub first never waits that time again.
//! 37. A `job_start` its node sends again, its `at` as it was and its
//!     `wait_ms` what is left (node `tools::replayed`), waits all of that:
//!     what went by is never taken off twice. Sent again with none left, it
//!     names its job at once,
//! 38. an `op_wait` the same (never asked for less than its least), and
//! 39. a `job_start` through a real kill and start of the hub names the same
//!     job, and makes no second one.
//! 40. Why a question's thread could not start on it (14) is said no more,
//!     nor its state, once a sealed wall is between it and the asker.
//!
//! Run with `cargo test -p pill-hub --test link ops::`.

use crate::common;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::*;
use pill_hub::ops::CANCEL_SETTLES;
use pill_hub::peer_entries::{answer_key, ENTRY_TEXT_MOST};
use pill_proto::transcript::{EntryBody, PeerArrival};
use pill_proto::wire::{Applied, CancelToolCall, EntryFrame, HubFrame, JobOut, JobOutKind, JobStream, NodeFrame, StartTurn, ToolCallFrame, ToolResult, TurnOutcome, THREAD_ENTRY_FEATURE};
use pill_proto::{JobId, ThreadId};
use serde_json::{json, Value};

/// The key the in-process hub's node is paired with.
const NODE_KEY: &str = "the-key-this-node-was-given";

const QUICK: Duration = Duration::from_secs(30);

/// The stand-in node, keeping every frame it was sent that a test did not
/// take yet.
struct Node {
    stand: StandIn,
    held: Vec<HubFrame>,
}

impl Node {
    async fn take<T>(&mut self, what: &str, within: Duration, mut pick: impl FnMut(&HubFrame) -> Option<T>) -> T {
        if let Some(at) = self.held.iter().position(|frame| pick(frame).is_some()) {
            let frame = self.held.remove(at);
            return pick(&frame).expect("picked once already");
        }
        let deadline = Instant::now() + within;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let frame = self.stand.next(left).await.unwrap_or_else(|why| panic!("waiting for {what}: {why}"));
            if let Some(found) = pick(&frame) {
                return found;
            }
            let id = match &frame {
                HubFrame::CreateThread(create) => Some(create.id.clone()),
                HubFrame::Settings(settings) => Some(settings.id.clone()),
                HubFrame::Tools(tools) => Some(tools.id.clone()),
                HubFrame::ThreadEntry(entry) => Some(entry.id.clone()),
                _ => None,
            };
            if let Some(id) = id {
                self.stand.applied(&id).await;
            }
            self.held.push(frame);
        }
    }

    async fn none<T: std::fmt::Debug>(&mut self, what: &str, within: Duration, mut pick: impl FnMut(&HubFrame) -> Option<T>) {
        if let Some(found) = self.held.iter().find_map(&mut pick) {
            panic!("{what} came: {found:?}");
        }
        let deadline = Instant::now() + within;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let Ok(frame) = self.stand.next(left).await else { return };
            if let Some(found) = pick(&frame) {
                panic!("{what} came: {found:?}");
            }
            self.held.push(frame);
        }
    }

    async fn turn_of(&mut self, thread: &ThreadId) -> StartTurn {
        self.take("a turn", QUICK, |frame| match frame {
            HubFrame::StartTurn(turn) if &turn.thread == thread => Some(turn.clone()),
            _ => None,
        })
        .await
    }

    /// The answer to `call`, which still waited for it: said so to the hub,
    /// as a node does ([`Node::result_unsaid`] leaves that out).
    async fn result_of(&mut self, call: &str, within: Duration) -> ToolResult {
        let result = self.result_unsaid(call, within).await;
        self.stand.applied(&result.id).await;
        result
    }

    /// The answer to `call`, nothing said of it to the hub.
    async fn result_unsaid(&mut self, call: &str, within: Duration) -> ToolResult {
        self.take("a tool's result", within, |frame| match frame {
            HubFrame::ToolResult(result) if result.call == call => Some(result.clone()),
            _ => None,
        })
        .await
    }
}

/// The message the record queued for a thread with a peer's answer, if its
/// row holds one.
fn peer_answer(row: &Value) -> Option<Value> {
    row["queued"].as_array()?.iter().find(|m| m["id"].as_str().is_some_and(|id| id.starts_with("peer-answer:"))).cloned()
}

/// The hub an [`Ops`] runs on: its own process, or one in this test's
/// process, whose parts a test reaches.
enum Backing {
    Process(#[allow(dead_code)] HubProcess),
    InProcess(Box<pill_hub::Hub>),
}

/// A hub, its member's client, and one node running `asker` and `peer`.
struct Ops {
    _scratch: Scratch,
    hub: Backing,
    client: Client,
    node: Node,
    asker: ThreadId,
    peer: ThreadId,
    seqs: HashMap<ThreadId, u64>,
    calls: usize,
}

impl Ops {
    async fn open(name: &str) -> Ops {
        Self::open_saying(name, &["durable_steer"]).await
    }

    /// [`Ops::open`], on a node the hub also tells of what is said into its
    /// threads' transcripts (`thread_entry`), as a real one is.
    async fn open_told_of_entries(name: &str) -> Ops {
        Self::open_saying(name, &["durable_steer", THREAD_ENTRY_FEATURE]).await
    }

    async fn open_saying(name: &str, features: &[&str]) -> Ops {
        Self::open_as(name, features, "a-harness", &[]).await
    }

    /// [`Ops::open_saying`], the asker on `harness`, the hub run with `env`.
    async fn open_as(name: &str, features: &[&str], harness: &str, env: &[(&str, &str)]) -> Ops {
        let scratch = Scratch::new(name);
        let hub = HubProcess::start(&scratch.dir, env);
        let mut client = hub.client();
        client.harness("a-harness");
        if harness != "a-harness" {
            client.harness(harness);
        }
        let (node_id, node_key) = hub.pair("the laptop");
        let stand = match StandIn::hello_full(&hub.address(), &node_id, &node_key, None, false, features).await {
            Greeted::Welcomed(stand, _) => stand,
            Greeted::Refused(why) => panic!("not welcomed: {why}"),
        };
        let asker = thread_id(&client.created("thread.create", json!({ "title": "Asker", "harness": harness })));
        let peer = thread_id(&client.created("thread.create", json!({ "title": "Peer", "harness": "a-harness" })));
        Ops { _scratch: scratch, hub: Backing::Process(hub), client, node: Node { stand, held: Vec::new() }, asker, peer, seqs: HashMap::new(), calls: 0 }
    }

    /// As [`Ops::open`], the hub in this process, so a test reaches its
    /// record and its peer questions' waits.
    async fn open_in_process(name: &str) -> Ops {
        use pill_hub::{Config, Hub, SystemClock};
        use pill_proto::{IdGen, NodeId};
        let scratch = Scratch::new(name);
        let data = scratch.dir.join("hub");
        std::fs::create_dir_all(&data).unwrap();
        let clock: Arc<dyn pill_hub::Clock> = Arc::new(SystemClock);
        let config = Config::at(&data);
        let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
        let hub = Hub::start(config, clock).await.unwrap();
        let node_id: NodeId = IdGen::new().id(1);
        let mut client = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
        client.done("node.pair", json!({ "id": node_id, "name": "the laptop", "public_key": pill_hub::keys::digest(NODE_KEY) }));
        client.harness("a-harness");
        let (stand, _) = StandIn::welcomed(&format!("ws://{}", hub.node_address()), node_id.as_str(), NODE_KEY).await;
        let asker = thread_id(&client.created("thread.create", json!({ "title": "Asker", "harness": "a-harness" })));
        let peer = thread_id(&client.created("thread.create", json!({ "title": "Peer", "harness": "a-harness" })));
        Ops { _scratch: scratch, hub: Backing::InProcess(Box::new(hub)), client, node: Node { stand, held: Vec::new() }, asker, peer, seqs: HashMap::new(), calls: 0 }
    }

    /// The hub in this process ([`Ops::open_in_process`]).
    fn hub(&self) -> &pill_hub::Hub {
        match &self.hub {
            Backing::InProcess(hub) => hub,
            Backing::Process(_) => panic!("the hub runs in its own process"),
        }
    }

    /// Stops a hub in this process, its node and client first.
    async fn stop(self) {
        let Ops { hub, client, node, .. } = self;
        node.stand.close().await;
        drop(client);
        if let Backing::InProcess(hub) = hub {
            (*hub).stop().await;
        }
    }

    async fn run(&mut self, thread: &ThreadId, text: &str) -> StartTurn {
        self.client.done("thread.send", json!({ "thread": thread, "text": text }));
        let turn = self.node.turn_of(thread).await;
        self.node.stand.applied(&turn.id).await;
        let seq = self.next_seq(thread);
        self.node.stand.send(&NodeFrame::Entry(mark_piece(thread, seq, started()))).await;
        self.node.take("the start, acknowledged", QUICK, |frame| acked(frame, thread, seq)).await;
        turn
    }

    async fn end(&mut self, thread: &ThreadId) {
        let seq = self.next_seq(thread);
        self.node.stand.send(&NodeFrame::Entry(mark_piece(thread, seq, ended(TurnOutcome::Completed)))).await;
        self.client.at_rest(thread.as_str(), seq - 1, SOON);
    }

    fn next_seq(&mut self, thread: &ThreadId) -> u64 {
        let seq = self.seqs.entry(thread.clone()).or_insert(0);
        *seq += 1;
        *seq
    }

    async fn call(&mut self, thread: &ThreadId, tool: &str, arguments: Value) -> String {
        self.call_made(thread, tool, arguments, now_ms()).await
    }

    /// A call its node first made at `at`.
    async fn call_made(&mut self, thread: &ThreadId, tool: &str, arguments: Value, at: i64) -> String {
        self.calls += 1;
        let call = format!("call-{}", self.calls);
        self.node.stand.send(&NodeFrame::ToolCall(ToolCallFrame { call: call.clone(), thread: thread.clone(), tool: tool.into(), arguments, at })).await;
        call
    }

    async fn answer_of(&mut self, call: &str, within: Duration) -> Value {
        let result = self.node.result_of(call, within).await;
        assert_eq!(result.error, None, "{call} failed");
        serde_json::from_str(&result.content).expect("a tool's answer is JSON")
    }

    async fn error_of(&mut self, call: &str) -> String {
        let result = self.node.result_of(call, QUICK).await;
        result.error.unwrap_or_else(|| panic!("{call} answered: {}", result.content))
    }

    /// The asker asks the peer, not blocking: the question's handle and its
    /// bare id.
    async fn ask(&mut self, text: &str) -> (String, String) {
        let (asker, peer) = (self.asker.clone(), self.peer.clone());
        let call = self.call(&asker, "thread_ask_peer", json!({ "thread": peer, "text": text })).await;
        let answer = self.answer_of(&call, QUICK).await;
        let question = answer["output"]["question"].as_str().expect("the question's id").to_owned();
        assert_eq!(answer["op"], json!(format!("pa_{question}")), "its handle, beside its id: {answer}");
        (format!("pa_{question}"), question)
    }

    async fn answer(&mut self, question: &str, text: &str) {
        let peer = self.peer.clone();
        let call = self.call(&peer, "thread_answer_peer", json!({ "question": question, "text": text })).await;
        let answer = self.answer_of(&call, QUICK).await;
        assert_eq!(answer["output"]["kind"], "done", "{answer}");
    }

    /// The answer to `question` the record queued for the asker, once the
    /// hub's runner has taken it too: only then does an `op_wait` or
    /// `op_cancel` know how the question came back. The row says it queued
    /// as soon as the record has it, before the runner hears of it; the
    /// answer's own entry in the asker's transcript is said after the runner
    /// settled it.
    async fn queued_answer(&mut self, question: &str) -> Value {
        let asker = self.asker.clone();
        let queued = wait("the answer, queued for the asker", QUICK, || peer_answer(&self.client.thread(asker.as_str()).0));
        let key = answer_key(question);
        self.node
            .take("the answer, said into the asker's transcript", QUICK, |frame| match frame {
                HubFrame::ThreadEntry(order) if order.thread == asker && order.key == key => Some(()),
                _ => None,
            })
            .await;
        queued
    }

    /// Peer and asker both running, the question steered into the peer.
    async fn both_running(&mut self) {
        let (asker, peer) = (self.asker.clone(), self.peer.clone());
        self.run(&peer, "Work on the parser").await;
        self.run(&asker, "Plan the release").await;
    }

    /// No steer holding `holding` reaches the asker within a while.
    async fn never_steered(&mut self, holding: &str) {
        let asker = self.asker.clone();
        self.node
            .none("the answer steered into the asker", Duration::from_secs(2), |frame| match frame {
                HubFrame::Steer(steer) if steer.thread == asker && steer.message.text.contains(holding) => Some(steer.message.text.clone()),
                _ => None,
            })
            .await;
    }

    /// A job of `thread` the member starts, told to it when it ends, sent
    /// to the node.
    async fn job(&mut self, thread: &ThreadId, command: &str) -> JobId {
        let job = JobId::parse(&self.client.created("job.start", json!({ "thread": thread, "command": command, "notify_on_end": true }))).unwrap();
        self.node.take("the job, sent", QUICK, |frame| matches!(frame, HubFrame::RunJob(run) if run.job == job).then_some(())).await;
        job
    }

    async fn says(&mut self, job: &JobId, outs: Vec<JobOutKind>) {
        for out in outs {
            self.node.stand.send(&NodeFrame::JobOut(JobOut { job: job.clone(), out })).await;
        }
    }

    /// The record has the job running, as its node said: a stop that comes
    /// before ends it where it waits, never sent to the node.
    fn wait_job_running(&mut self, job: &JobId) {
        wait("the job, running in the record", QUICK, || {
            let rows = self.client.get("rows", json!({ "kind": "job" }));
            rows.as_array()?.iter().map(|r| &r["row"]).any(|row| row["id"] == job.as_str() && row["state"] == "running").then_some(())
        });
    }
}

/// 1. A question that does not block, waited on: the answer comes back
/// through the wait, taken first, and is never steered too.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_op_wait_takes_a_peer_answer_and_it_is_never_steered_too() {
    let mut o = Ops::open("ops-peer-take").await;
    o.both_running().await;
    let asker = o.asker.clone();
    let (op, question) = o.ask("Which port does it use?").await;
    let wait = o.call(&asker, "op_wait", json!({ "id": op, "wait_ms": 60_000 })).await;
    o.node
        .none("the wait answered before the peer did", Duration::from_millis(1_500), |frame| match frame {
            HubFrame::ToolResult(result) if result.call == wait => Some(result.content.clone()),
            _ => None,
        })
        .await;
    o.answer(&question, "8443").await;
    let said = o.answer_of(&wait, QUICK).await;
    assert_eq!((said["status"].as_str(), said["answer"].as_str(), said["kind"].as_str()), (Some("answered"), Some("8443"), Some("peer_ask")), "{said}");
    assert_eq!((said["op"].as_str(), said["question"].as_str(), said["already_delivered"].as_bool()), (Some(op.as_str()), Some(question.as_str()), Some(false)), "{said}");
    assert_eq!(said["by"], json!(o.peer), "{said}");
    o.never_steered("8443").await;

    // Waited on again: settled, delivered already, answered at once.
    let again = o.call(&asker, "op_wait", json!({ "id": op })).await;
    let said = o.answer_of(&again, Duration::from_secs(5)).await;
    assert_eq!((said["status"].as_str(), said["already_delivered"].as_bool()), (Some("answered"), Some(true)), "{said}");
}

/// 2. An answer steered into the asking turn before any wait: a later
/// `op_wait` is answered at once, as delivered.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answer_steered_first_is_answered_to_a_later_wait_as_delivered() {
    let mut o = Ops::open("ops-peer-replay").await;
    o.both_running().await;
    let asker = o.asker.clone();
    let (op, question) = o.ask("Is the parser done?").await;
    o.answer(&question, "Yes, merged").await;
    o.node
        .take("the answer, steered", QUICK, |frame| match frame {
            HubFrame::Steer(steer) if steer.thread == asker && steer.message.text.contains("Yes, merged") => Some(()),
            _ => None,
        })
        .await;
    let asked = Instant::now();
    let wait = o.call(&asker, "op_wait", json!({ "id": op, "wait_ms": 60_000 })).await;
    let said = o.answer_of(&wait, QUICK).await;
    assert!(asked.elapsed() < Duration::from_secs(10), "answered at once: {:?}", asked.elapsed());
    assert_eq!((said["status"].as_str(), said["answer"].as_str(), said["already_delivered"].as_bool()), (Some("answered"), Some("Yes, merged"), Some(true)), "{said}");
}

/// 3. Zero loss: a wait on several (`all`) took an answer, then its node
/// gave the call up before the rest settled. The answer is steered into
/// the asking turn as it would have been.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_wait_given_up_after_it_took_an_answer_hands_it_back_as_a_steer() {
    let mut o = Ops::open("ops-peer-abort").await;
    o.both_running().await;
    let asker = o.asker.clone();
    let (first, first_question) = o.ask("Which port?").await;
    let (second, _) = o.ask("Which host?").await;
    let wait = o.call(&asker, "op_wait", json!({ "ids": [first, second], "mode": "all", "wait_ms": 120_000 })).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    o.answer(&first_question, "8443").await;
    o.never_steered("8443").await;
    o.node.stand.send(&NodeFrame::CancelToolCall(CancelToolCall { call: wait.clone(), thread: asker.clone() })).await;
    let steer = o
        .node
        .take("the answer handed back, steered", QUICK, |frame| match frame {
            HubFrame::Steer(steer) if steer.thread == asker && steer.message.text.contains("8443") => Some(steer.clone()),
            _ => None,
        })
        .await;
    assert!(steer.message.text.contains(&first_question), "framed with its question: {}", steer.message.text);
    assert_eq!(steer.ephemeral, Some(false), "durable: it outlives the turn");
}

/// 4. `op_cancel` withdraws an open question: it leaves the peer's open
/// questions, nothing is steered into the asker about it, the peer can no
/// longer answer it, and a wait after has it settled.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn op_cancel_withdraws_an_open_question_without_telling_the_asker() {
    let mut o = Ops::open("ops-peer-cancel").await;
    o.both_running().await;
    let (asker, peer) = (o.asker.clone(), o.peer.clone());
    let (op, question) = o.ask("Which branch?").await;
    let cancel = o.call(&asker, "op_cancel", json!({ "id": op, "reason": "found it myself" })).await;
    let said = o.answer_of(&cancel, QUICK).await;
    assert_eq!((said["status"].as_str(), said["cancelled"].as_bool(), said["op"].as_str()), (Some("cancelled"), Some(true), Some(op.as_str())), "{said}");
    let (row, _) = o.client.thread(peer.as_str());
    assert!(row["peer_questions"].as_array().is_none_or(|open| open.iter().all(|q| q["id"] != json!(question))), "left the peer's row: {row}");
    o.never_steered("Withdrawn").await;
    let late = o.call(&peer, "thread_answer_peer", json!({ "question": question, "text": "main" })).await;
    let late = o.node.result_of(&late, QUICK).await;
    assert!(late.error.is_some() || !late.content.contains("\"done\""), "no open question to answer: {late:?}");
    o.never_steered("main").await;

    // Settled: cancelled again, it is said as it ended.
    let again = o.call(&asker, "op_cancel", json!({ "id": op })).await;
    let said = o.answer_of(&again, QUICK).await;
    assert_eq!((said["status"].as_str(), said["cancelled"].as_bool(), said["already_settled"].as_bool()), (Some("unanswered"), Some(false), Some(true)), "{said}");
}

/// 5. A job's end, waited on: how it stands while it runs, then how it
/// ended; the end is counted told, so the thread never wakes for it, and
/// a second wait has it as delivered.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_op_wait_on_a_job_takes_its_end_and_the_thread_never_wakes_for_it() {
    let mut o = Ops::open("ops-job-wait").await;
    let asker = o.asker.clone();
    o.run(&asker, "Build it").await;
    let job = o.job(&asker, "cargo build").await;
    o.says(&job, vec![JobOutKind::Started, JobOutKind::Printed { stream: JobStream::Stdout, text: "Compiling pill\n".into() }]).await;

    // Still running: as it stands once the wait runs out, never stopped.
    let short = o.call(&asker, "op_wait", json!({ "id": job, "wait_ms": 5_000 })).await;
    let said = o.answer_of(&short, QUICK).await;
    assert_eq!((said["status"].as_str(), said["kind"].as_str(), said["op"].as_str(), said["job_id"].as_str()), (Some("still_running"), Some("job"), Some(job.as_str()), Some(job.as_str())), "{said}");
    assert_eq!((said["heard"].as_bool(), said["output_bytes"].as_u64(), said["auto_deliver"].as_bool(), said["can_cancel"].as_bool()), (Some(true), Some(15), Some(true), Some(true)), "{said}");
    assert!(said["quiet_ms"].is_u64() && said["elapsed_ms"].is_u64(), "{said}");

    // Its end, as the wait takes it.
    let taking = o.call(&asker, "op_wait", json!({ "id": job, "wait_ms": 60_000 })).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    o.says(&job, vec![JobOutKind::Printed { stream: JobStream::Stdout, text: "Finished\n".into() }, JobOutKind::Ended { exit_code: Some(0), stopped: false }]).await;
    let said = o.answer_of(&taking, QUICK).await;
    assert_eq!((said["status"].as_str(), said["state"].as_str(), said["exit_code"].as_i64(), said["already_delivered"].as_bool()), (Some("done"), Some("done"), Some(0), Some(false)), "{said}");
    assert_eq!((said["output_tail"].as_str(), said["output_bytes"].as_u64()), (Some("Compiling pill\nFinished\n"), Some(24)), "{said}");
    wait("its end let go", QUICK, || queued_as(&o.client.thread(asker.as_str()).0, "job-ended:").is_none().then_some(()));

    // Asked again: delivered already, answered at once.
    let again = o.call(&asker, "op_wait", json!({ "id": job })).await;
    let said = o.answer_of(&again, Duration::from_secs(10)).await;
    assert_eq!((said["status"].as_str(), said["already_delivered"].as_bool()), (Some("done"), Some(true)), "{said}");

    // The turn ends: no turn wakes for the end the wait answered.
    o.end(&asker).await;
    o.node
        .none("a turn woken by the job's end", Duration::from_secs(4), |frame| match frame {
            HubFrame::StartTurn(turn) if turn.thread == asker => Some(turn.message.text.clone()),
            _ => None,
        })
        .await;
}

/// 6. `op_cancel` of a job that runs stops it on its node, said cancelled
/// once it ends; one ended already is said as it ended.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn op_cancel_stops_a_running_job_and_says_an_ended_one_as_it_ended() {
    let mut o = Ops::open("ops-job-cancel").await;
    let asker = o.asker.clone();
    o.run(&asker, "Build it").await;
    let job = o.job(&asker, "sleep 1000").await;
    o.says(&job, vec![JobOutKind::Started]).await;
    o.wait_job_running(&job);
    let cancel = o.call(&asker, "op_cancel", json!({ "id": job, "reason": "not needed" })).await;
    o.node.take("the stop, sent to the node", QUICK, |frame| matches!(frame, HubFrame::StopJob(stop) if stop.job == job).then_some(())).await;
    o.says(&job, vec![JobOutKind::Ended { exit_code: None, stopped: true }]).await;
    let said = o.answer_of(&cancel, QUICK).await;
    assert_eq!((said["status"].as_str(), said["cancelled"].as_bool(), said["kind"].as_str()), (Some("stopped"), Some(true), Some("job")), "{said}");

    let again = o.call(&asker, "op_cancel", json!({ "id": job })).await;
    let said = o.answer_of(&again, QUICK).await;
    assert_eq!((said["status"].as_str(), said["cancelled"].as_bool(), said["already_settled"].as_bool()), (Some("stopped"), Some(false), Some(true)), "{said}");
}

/// 7. One wait over a job and a question (`any`): back as the first
/// settles, the other said as it stands.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_wait_over_a_job_and_a_question_is_back_as_either_settles() {
    let mut o = Ops::open("ops-mixed").await;
    o.both_running().await;
    let asker = o.asker.clone();
    let job = o.job(&asker, "cargo test").await;
    o.says(&job, vec![JobOutKind::Started]).await;
    let (op, question) = o.ask("Which branch?").await;
    let wait = o.call(&asker, "op_wait", json!({ "ids": [job, op], "wait_ms": 60_000 })).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    o.answer(&question, "main").await;
    let said = o.answer_of(&wait, QUICK).await;
    assert_eq!((said["mode"].as_str(), said["settled"].as_u64(), said["running"].as_u64()), (Some("any"), Some(1), Some(1)), "{said}");
    assert_eq!((said["ops"][0]["status"].as_str(), said["ops"][1]["status"].as_str()), (Some("still_running"), Some("answered")), "{said}");
    o.never_steered("main").await;
}

/// 8. Another thread's job and question read as none at all, to wait on
/// or to stop.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn another_threads_job_or_question_is_no_operation_of_this_thread() {
    let mut o = Ops::open("ops-not-yours").await;
    o.both_running().await;
    let (asker, peer) = (o.asker.clone(), o.peer.clone());
    let job = o.job(&asker, "cargo build").await;
    let (op, _) = o.ask("Which branch?").await;
    for (tool, id) in [("op_wait", job.to_string()), ("op_cancel", job.to_string()), ("op_wait", op.clone()), ("op_cancel", op.clone())] {
        let call = o.call(&peer, tool, json!({ "id": id, "wait_ms": 5_000 })).await;
        assert_eq!(o.error_of(&call).await, format!("there is no operation {id} of this thread"), "{tool}");
    }
}

/// 9. #25677 P1-1: a `job_start` with `wait_ms` is a command, let finish
/// when its node gives the call up; it stops waiting at once and never
/// counts the job's end told (`hub.job_observed`), so the end, when it
/// comes, waits in the thread's queue as `job-ended:` all the same. The
/// call's give-up is let go once the call is done.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_wait_given_up_counts_nothing_told_and_the_end_still_wakes_its_thread() {
    use pill_hub::{Config, Hub, ManualClock};
    use pill_proto::{IdGen, NodeId};
    let scratch = Scratch::new("ops-job-wait-given-up");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(now_ms()));
    let config = Config::at(&data);
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock).await.unwrap();
    let node_id: NodeId = IdGen::new().id(1);
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    member.done("node.pair", json!({ "id": node_id, "name": "the machine", "public_key": pill_hub::keys::digest(NODE_KEY) }));
    member.harness("a-harness");
    let (mut node, _) = StandIn::welcomed(&format!("ws://{}", hub.node_address()), node_id.as_str(), NODE_KEY).await;
    let thread = thread_id(&member.created("thread.create", json!({ "title": "Builder", "harness": "a-harness" })));
    member.done("thread.send", json!({ "thread": thread, "text": "Build it" }));
    let turn: StartTurn = node
        .until("a turn", |frame| match frame {
            HubFrame::StartTurn(turn) if turn.thread == thread => Some(turn.clone()),
            _ => None,
        })
        .await;
    node.applied(&turn.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&thread, 1, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, &thread, 1)).await;
    let job = JobId::parse(&member.created("job.start", json!({ "thread": thread, "command": "cargo build", "notify_on_end": true }))).unwrap();
    node.until("the job, sent", |frame| matches!(frame, HubFrame::RunJob(run) if run.job == job).then_some(())).await;
    node.send(&NodeFrame::JobOut(JobOut { job: job.clone(), out: JobOutKind::Started })).await;

    let waiting = {
        let (tools, thread, job) = (hub.tools.clone(), thread.clone(), job.to_string());
        tokio::spawn(async move { tools.ops().wait_job(&thread, "call-given-up", &job, Duration::from_secs(120)).await })
    };
    tokio::time::sleep(Duration::from_millis(300)).await;
    let asked = Instant::now();
    hub.tools.ops().give_up(&thread, "call-given-up");
    let said = tokio::time::timeout(Duration::from_secs(5), waiting).await.expect("it stops waiting at once").unwrap().unwrap();
    assert!(asked.elapsed() < Duration::from_secs(5));
    assert_eq!(said["status"], "still_running", "{said}");

    // The job ends: its end waits for the thread, never counted told.
    node.send(&NodeFrame::JobOut(JobOut { job: job.clone(), out: JobOutKind::Ended { exit_code: Some(0), stopped: false } })).await;
    let held = wait("the end, waiting in the thread's queue", QUICK, || {
        let (row, _) = member.thread(thread.as_str());
        row["queued"].as_array()?.iter().find(|m| m["id"].as_str().is_some_and(|id| id.starts_with("job-ended:"))).cloned()
    });
    assert!(held["text"].as_str().unwrap_or_default().contains(job.as_str()), "{held}");
    hub.tools.ops().call_done(&thread, "call-given-up");
    assert_eq!(hub.tools.ops().calls_kept(), 0, "let go once the call is done");
    node.close().await;
    drop(member);
    hub.stop().await;
}

/// A hub, and a node running `asker`, of an open project, and `worker`, its
/// helper of another project, which [`Told::seal`] seals.
struct Told {
    _scratch: Scratch,
    hub: pill_hub::Hub,
    member: Client,
    of_asker: Client,
    node: StandIn,
    asker: ThreadId,
    worker: ThreadId,
    client: String,
}

impl Told {
    async fn open(name: &str) -> Told {
        use std::sync::Arc;
        use pill_hub::{Config, Hub, ManualClock};
        const NODE_KEY: &str = "the-key-this-node-was-given";
        let scratch = Scratch::new(name);
        let data = scratch.dir.join("hub");
        std::fs::create_dir_all(&data).unwrap();
        let clock = Arc::new(ManualClock::at(now_ms()));
        let config = Config::at(&data);
        let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
        let hub = Hub::start(config, clock).await.unwrap();
        let node_id: pill_proto::NodeId = pill_proto::IdGen::new().id(1);
        let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
        member.done("node.pair", json!({ "id": node_id, "name": "the machine", "public_key": pill_hub::keys::digest(NODE_KEY) }));
        member.harness("a-harness");
        let (mut node, _) = StandIn::welcomed(&format!("ws://{}", hub.node_address()), node_id.as_str(), NODE_KEY).await;
        let web = member.created("project.create", json!({ "name": "Web" }));
        let client = member.created("project.create", json!({ "name": "Client A" }));
        let asker = thread_id(&member.created("thread.create", json!({ "project": web, "title": "Asker", "harness": "a-harness" })));
        let worker = thread_id(&member.created("thread.create", json!({ "project": client, "title": "Worker", "harness": "a-harness", "parent": { "thread": asker, "as": "helper" } })));
        // Each one's machine: it runs a turn there, over before anything else.
        for thread in [&asker, &worker] {
            member.done("thread.send", json!({ "thread": thread, "text": "Build it" }));
            let turn: StartTurn = node
                .until("a turn", |frame| match frame {
                    HubFrame::StartTurn(turn) if turn.thread == *thread => Some(turn.clone()),
                    _ => None,
                })
                .await;
            node.applied(&turn.id).await;
            node.send(&NodeFrame::Entry(mark_piece(thread, 1, started()))).await;
            node.send(&NodeFrame::Entry(mark_piece(thread, 2, ended(TurnOutcome::Completed)))).await;
            member.at_rest(thread.as_str(), 1, SOON);
        }
        let of_asker = connect_thread(&hub, &asker, now_ms());
        Told { _scratch: scratch, hub, member, of_asker, node, asker, worker, client }
    }

    /// A job the asker asks of the member for its worker, told to it, sent
    /// to the node.
    async fn told_job(&mut self, command: &str) -> JobId {
        let out = self.of_asker.cmd("job.start", json!({ "thread": self.worker, "command": command })).unwrap_or_else(|why| panic!("{why}"));
        let ask = &out["output"]["ask"];
        let job = if ask.is_object() {
            let part = &ask["parts"][0];
            self.member.done("ask.answer", json!({ "ask": ask["id"], "part": part["id"], "value": { "kind": "yes" }, "through": "the app" }));
            part["spec"]["of"]["command"]["args"]["id"].as_str().unwrap_or_else(|| panic!("no job asked: {ask}")).to_owned()
        } else {
            out["output"]["row"]["id"].as_str().unwrap_or_else(|| panic!("no job: {out}")).to_owned()
        };
        let job = JobId::parse(&job).unwrap();
        self.sent(&job).await;
        let is = self.row(&job).await;
        assert_eq!((&is.thread, is.notify_thread.as_ref()), (&self.worker, Some(&self.asker)), "the premise: its worker's, told to it");
        job
    }

    /// A job of the asker's own the member starts, sent to the node.
    async fn own_job(&mut self, command: &str) -> JobId {
        let job = JobId::parse(&self.member.created("job.start", json!({ "thread": self.asker, "command": command, "notify_on_end": true }))).unwrap();
        self.sent(&job).await;
        job
    }

    async fn sent(&mut self, job: &JobId) {
        self.node.until("the job, sent", |frame| matches!(frame, HubFrame::RunJob(run) if run.job == *job).then_some(())).await;
    }

    /// `job` runs, having printed a line.
    async fn runs(&mut self, job: &JobId) {
        self.node.send(&NodeFrame::JobOut(JobOut { job: job.clone(), out: JobOutKind::Started })).await;
        self.node.send(&NodeFrame::JobOut(JobOut { job: job.clone(), out: JobOutKind::Printed { stream: JobStream::Stdout, text: "canary\n".into() } })).await;
    }

    async fn ends(&mut self, job: &JobId) {
        self.node.send(&NodeFrame::JobOut(JobOut { job: job.clone(), out: JobOutKind::Ended { exit_code: Some(0), stopped: false } })).await;
    }

    async fn row(&self, job: &JobId) -> pill_proto::Job {
        let job = job.clone();
        self.hub.record.read(move |store| store.find::<pill_proto::Job>(job.as_str())).await.unwrap().unwrap()
    }

    async fn is(&self, job: &JobId, state: pill_proto::JobState) {
        let deadline = Instant::now() + QUICK;
        while self.row(job).await.state != state {
            assert!(Instant::now() < deadline, "{job} never {state:?}: {:?}", self.row(job).await);
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }

    /// The asker's call of `tool`, its answer had by its node: said so, as
    /// `Tools` does on the node's word.
    async fn call(&self, tool: &str, arguments: Value) -> (String, Option<String>) {
        let said = self.hub.tools.ops().call(&self.asker, "a-call", tool, &pill_hub::tools::AssistantCaller::Work, &arguments).await;
        self.hub.tools.ops().answer_taken(&self.asker, "a-call");
        said
    }

    /// The asker's `op_wait`, under way.
    async fn waiting(&self, call: &'static str, arguments: Value) -> tokio::task::JoinHandle<(String, Option<String>)> {
        let (tools, asker) = (self.hub.tools.clone(), self.asker.clone());
        let waiting = tokio::spawn(async move { tools.ops().call(&asker, call, "op_wait", &pill_hub::tools::AssistantCaller::Work, &arguments).await });
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(!waiting.is_finished(), "the premise: {call} waits");
        waiting
    }

    /// The worker's project is sealed: a wall between it and the asker.
    fn seal(&mut self) {
        let sealed = self.member.created("compartment.create", json!({ "name": "Clients", "sealed": true }));
        self.member.done("project.set_compartment", json!({ "project": self.client, "compartment": sealed }));
    }

    async fn close(self) {
        self.node.close().await;
        drop((self.member, self.of_asker));
        self.hub.stop().await;
    }
}

/// What a call naming `id`, no operation of its thread, is told.
fn none_such(id: &JobId) -> (String, Option<String>) {
    (String::new(), Some(format!("there is no operation {id} of this thread")))
}

/// 15. A job of another thread's whose end `asker` is told of is an
/// operation of `asker`'s only while it sees that thread: once a wall is
/// between them, each of its jobs (queued, running, ended) reads to
/// `op_wait`, `op_cancel` and `may_wait` word for word as one that never
/// was, none is stopped, and a wait already on one is refused the same,
/// saying nothing of how it stands.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_told_across_a_new_wall_is_no_operation_of_the_thread_it_was_told_to() {
    use pill_proto::JobState;
    let mut t = Told::open("ops-walled-job").await;
    let mut jobs = Vec::new();
    for command in ["sleep 1", "sleep 2", "sleep 3", "sleep 4"] {
        jobs.push(t.told_job(command).await);
    }
    let [queued, running, over, waited] = &jobs[..] else { unreachable!() };
    for job in [running, over, waited] {
        t.runs(job).await;
    }
    t.ends(over).await;
    for (job, state) in [(queued, JobState::Queued), (running, JobState::Running), (over, JobState::Done), (waited, JobState::Running)] {
        t.is(job, state).await;
        assert_eq!(t.hub.tools.ops().may_wait(&t.asker, job.as_str()).await, Ok(true), "{state:?}: no wall yet");
    }
    let waiting = t.waiting("waiting", json!({ "id": waited, "wait_ms": 120_000 })).await;

    t.seal();
    let missing = JobId::parse("job_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();
    assert_eq!(t.hub.tools.ops().may_wait(&t.asker, missing.as_str()).await, Ok(false));
    for tool in ["op_wait", "op_cancel"] {
        assert_eq!(t.call(tool, json!({ "id": missing })).await, none_such(&missing), "{tool}");
        for job in [queued, running, over] {
            let before = t.row(job).await;
            assert_eq!(t.call(tool, json!({ "id": job })).await, none_such(job), "{tool} of {:?}", before.state);
            assert_eq!(t.row(job).await, before, "{tool}: left as it was");
            assert_eq!(t.hub.tools.ops().may_wait(&t.asker, job.as_str()).await, Ok(false), "{:?}", before.state);
            // Its own thread's still.
            assert_eq!(t.hub.tools.ops().may_wait(&t.worker, job.as_str()).await, Ok(true), "{:?}", before.state);
        }
    }
    // The wait already on one: its end wakes it, to be told nothing.
    t.ends(waited).await;
    let said = tokio::time::timeout(QUICK, waiting).await.expect("the end wakes it").unwrap();
    assert_eq!(said, none_such(waited));
    t.close().await;
}

/// 16. A wait on several, one of them another thread's job that ended
/// before a wall went up between them, is refused whole once it would
/// answer, saying nothing of how that job ended or what it printed: with
/// `all`, and with `any` where that job's end was delivered already, woken
/// by the asker's own job or out of time. The asker's own is still its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_wait_on_several_says_nothing_of_a_told_job_that_ended_before_the_wall() {
    use pill_proto::JobState;
    let mut t = Told::open("ops-walled-several").await;
    let (own, later) = (t.own_job("sleep 1").await, t.own_job("sleep 2").await);
    let (over, had) = (t.told_job("sleep 3").await, t.told_job("sleep 4").await);
    for job in [&own, &later, &over, &had] {
        t.runs(job).await;
        t.is(job, JobState::Running).await;
    }
    for job in [&over, &had] {
        t.ends(job).await;
        t.is(job, JobState::Done).await;
    }
    // With no wall it is answered: how it ended, and what it printed.
    let (said, refused) = t.call("op_wait", json!({ "id": had })).await;
    assert!(refused.is_none() && said.contains("canary"), "{said} {refused:?}");

    let all = t.waiting("all", json!({ "ids": [over, own], "mode": "all", "wait_ms": 120_000 })).await;
    let any = t.waiting("any", json!({ "ids": [had, own], "mode": "any", "wait_ms": 120_000 })).await;
    let out_of_time = t.waiting("out of time", json!({ "ids": [had, later], "mode": "any", "wait_ms": 6_000 })).await;
    t.seal();
    assert!(!all.is_finished() && !any.is_finished() && !out_of_time.is_finished(), "the premise: the wall goes up while each waits");
    t.ends(&own).await;
    for (which, waiting, walled) in [("all", all, &over), ("any", any, &had), ("out of time", out_of_time, &had)] {
        let said = tokio::time::timeout(QUICK, waiting).await.unwrap_or_else(|_| panic!("{which} never answered")).unwrap();
        assert_eq!(said, none_such(walled), "{which}");
    }
    let (said, refused) = t.call("op_wait", json!({ "id": own })).await;
    assert!(refused.is_none() && said.contains("canary"), "its own: {said} {refused:?}");
    t.close().await;
}

/// 40. What kept the thread asked from a question is told only while the
/// asker sees that thread: once its project is sealed, the question is as
/// open and that turn as failed as before, and an `op_wait` says neither why
/// nor in what state that thread is.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_op_wait_says_nothing_of_why_a_thread_sealed_off_since_could_not_start() {
    const WHY: &str = "the harness could not be started here";
    let mut t = Told::open("ops-walled-question").await;
    let worker = t.worker.clone();
    let asked = t.of_asker.cmd("thread.ask_peer", json!({ "thread": worker, "text": "Which port does it use?" })).unwrap_or_else(|why| panic!("{why}"));
    let question = asked["output"]["question"].as_str().unwrap_or_else(|| panic!("no question: {asked}")).to_owned();
    let turn = t
        .node
        .until("the worker's turn", |frame| match frame {
            HubFrame::StartTurn(turn) if turn.thread == worker => Some(turn.id.clone()),
            _ => None,
        })
        .await;
    t.node.send(&NodeFrame::Applied(Applied { id: turn, ok: false, error: Some(WHY.into()), stopped: false, rotated: false })).await;
    let not_started = |member: &mut Client| {
        wait("the worker's turn failed, the question still in its queue", QUICK, || {
            let (row, _) = member.thread(worker.as_str());
            (row["last_turn"]["how"] == "failed" && row["queued"][0]["id"] == json!(question) && row["peer_questions"][0]["id"] == json!(question)).then_some(())
        })
    };
    not_started(&mut t.member);
    let arguments = json!({ "id": format!("pa_{question}"), "wait_ms": 5_000 });

    let (said, refused) = t.call("op_wait", arguments.clone()).await;
    assert_eq!(refused, None);
    let said: Value = serde_json::from_str(&said).unwrap();
    assert_eq!((said["status"].as_str(), said["peer_state"].as_str()), (Some("still_running"), Some("warm")), "the premise: no wall yet: {said}");
    assert!(said["why"].as_str().is_some_and(|why| why.contains(WHY)), "{said}");

    t.seal();
    not_started(&mut t.member);
    let (said, refused) = t.call("op_wait", arguments).await;
    assert_eq!(refused, None);
    assert!(!said.contains(WHY), "{said}");
    let said: Value = serde_json::from_str(&said).unwrap();
    assert_eq!((said["status"].as_str(), said.get("why"), said.get("peer_state")), (Some("still_running"), None, None), "{said}");
    t.close().await;
}

/// An `op_cancel` of a job the node never ends, past its start (the stop
/// reached the node): it waits for the end, up to [`CANCEL_SETTLES`]
/// (`pill_hub::ops::CANCEL_SETTLES`): a call let go answers well before it.
async fn cancel_held(o: &mut Ops) -> (ThreadId, JobId, String) {
    let asker = o.asker.clone();
    o.run(&asker, "Build it").await;
    let job = o.job(&asker, "sleep 1000").await;
    o.says(&job, vec![JobOutKind::Started]).await;
    o.wait_job_running(&job);
    let cancel = o.call(&asker, "op_cancel", json!({ "id": job, "reason": "not needed" })).await;
    o.node.take("the stop, sent to the node", QUICK, |frame| matches!(frame, HubFrame::StopJob(stop) if stop.job == job).then_some(())).await;
    (asker, job, cancel)
}

/// 10. #25899 Minor 4: the node gives up an `op_cancel` (a command, let
/// finish) that waits for its job to end: `Tools::cancel` gives it up in
/// `HubOps`, so it answers at once as it stands, never after its settle
/// time.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_node_giving_up_an_op_cancel_lets_it_go_at_once() {
    let mut o = Ops::open("ops-cancel-given-up").await;
    let (asker, job, cancel) = cancel_held(&mut o).await;
    let asked = Instant::now();
    o.node.stand.send(&NodeFrame::CancelToolCall(CancelToolCall { call: cancel.clone(), thread: asker.clone() })).await;
    let said = o.answer_of(&cancel, QUICK).await;
    assert!(asked.elapsed() < CANCEL_SETTLES - Duration::from_secs(1), "let go at once, not held to its settle time: {:?}", asked.elapsed());
    assert_eq!((said["status"].as_str(), said["cancelled"].as_bool(), said["op"].as_str()), (Some("cancelling"), Some(true), Some(job.as_str())), "{said}");
}

/// 11. #25899 Minor 2 + 4: the turn an `op_cancel` was made in ends while
/// it waits for its job to end (the node never cancels the call): the
/// runner's `TurnEnded` gives it up in `HubOps` (scoped to that turn, as
/// its thread's row said when the call was held), so it answers at once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_turn_of_an_op_cancel_ending_lets_it_go_at_once() {
    let mut o = Ops::open("ops-cancel-turn-ended").await;
    let (asker, job, cancel) = cancel_held(&mut o).await;
    let asked = Instant::now();
    o.end(&asker).await;
    let said = o.answer_of(&cancel, QUICK).await;
    assert!(asked.elapsed() < CANCEL_SETTLES - Duration::from_secs(1), "let go as its turn ended, not held to its settle time: {:?}", asked.elapsed());
    assert_eq!((said["status"].as_str(), said["cancelled"].as_bool(), said["op"].as_str()), (Some("cancelling"), Some(true), Some(job.as_str())), "{said}");
}

/// 12. An answer the record queued for the asker (asked in a turn that is
/// over, answered while a later turn runs) is taken by an `op_wait` in that
/// later turn as nobody's yet (`already_delivered: false`), and its queued
/// message is let go (`hub.peer_observed`) once the node has it: when
/// that turn ends the asker is at rest, never woken for it a second time.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_queued_answer_an_op_wait_takes_never_wakes_the_asker_again() {
    let mut o = Ops::open_told_of_entries("ops-peer-queued").await;
    o.both_running().await;
    let asker = o.asker.clone();
    let (op, question) = o.ask("Which port does it use?").await;
    o.end(&asker).await;
    o.run(&asker, "Draft the release notes").await;
    o.answer(&question, "8443").await;
    let queued = o.queued_answer(&question).await;
    assert!(queued["text"].as_str().is_some_and(|text| text.contains("8443") && text.contains(&question)), "{queued}");

    let taking = o.call(&asker, "op_wait", json!({ "id": op, "wait_ms": 60_000 })).await;
    let said = o.answer_of(&taking, QUICK).await;
    assert_eq!((said["status"].as_str(), said["answer"].as_str(), said["already_delivered"].as_bool()), (Some("answered"), Some("8443"), Some(false)), "the wait is the first to tell it: {said}");
    peer_answer_goes(&mut o);
    o.never_steered("8443").await;

    // Waited on again: delivered already.
    let again = o.call(&asker, "op_wait", json!({ "id": op })).await;
    let said = o.answer_of(&again, Duration::from_secs(5)).await;
    assert_eq!((said["status"].as_str(), said["already_delivered"].as_bool()), (Some("answered"), Some(true)), "{said}");

    // The turn ends: at rest, and no turn is woken for the answer.
    o.end(&asker).await;
    o.node
        .none("a turn woken for the answer again", Duration::from_secs(2), |frame| match frame {
            HubFrame::StartTurn(turn) if turn.thread == asker => Some(turn.id.clone()),
            _ => None,
        })
        .await;
}

/// 13. `op_cancel` of an answer the record queued for the asker (asked in a
/// turn that is over, answered while a later turn runs) says it as it
/// ended, as nobody's yet (`already_delivered: false`), and lets its queued
/// message go (`hub.peer_observed`): when that turn ends the asker is at
/// rest, never woken for it. Cancelled again, it is delivered already.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn op_cancel_of_a_queued_answer_lets_its_message_go() {
    let mut o = Ops::open_told_of_entries("ops-peer-queued-cancel").await;
    o.both_running().await;
    let asker = o.asker.clone();
    let (op, question) = o.ask("Which region is it in?").await;
    o.end(&asker).await;
    o.run(&asker, "Write the changelog").await;
    o.answer(&question, "eu-west").await;
    let queued = o.queued_answer(&question).await;
    assert!(queued["text"].as_str().is_some_and(|text| text.contains("eu-west") && text.contains(&question)), "{queued}");

    let cancel = o.call(&asker, "op_cancel", json!({ "id": op, "reason": "no longer needed" })).await;
    let said = o.answer_of(&cancel, QUICK).await;
    assert_eq!(
        (said["status"].as_str(), said["cancelled"].as_bool(), said["already_settled"].as_bool(), said["already_delivered"].as_bool()),
        (Some("answered"), Some(false), Some(true), Some(false)),
        "said as it ended, the first to tell it: {said}"
    );
    peer_answer_goes(&mut o);
    o.never_steered("eu-west").await;

    // Cancelled again: delivered already.
    let again = o.call(&asker, "op_cancel", json!({ "id": op })).await;
    let said = o.answer_of(&again, QUICK).await;
    assert_eq!(
        (said["status"].as_str(), said["cancelled"].as_bool(), said["already_settled"].as_bool(), said["already_delivered"].as_bool()),
        (Some("answered"), Some(false), Some(true), Some(true)),
        "{said}"
    );

    // The turn ends: at rest, and no turn is woken for the answer.
    o.end(&asker).await;
    o.node
        .none("a turn woken for the answer", Duration::from_secs(2), |frame| match frame {
            HubFrame::StartTurn(turn) if turn.thread == asker => Some(turn.id.clone()),
            _ => None,
        })
        .await;
}

/// 14. The thread asked is at rest, and the turn its question wakes it for
/// cannot start: an `op_wait` says the question still open, and why
/// (itm_01MAKYG3YXTHEA4PNWHCNDEAEQ), never a bare "not answered yet". Once
/// a turn of that thread takes the question, nothing of it is said, and the
/// answer comes as ever.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_op_wait_says_why_the_thread_asked_could_not_start() {
    const WHY: &str = "the harness could not be started here";
    let mut o = Ops::open("ops-peer-not-started").await;
    let (asker, peer) = (o.asker.clone(), o.peer.clone());
    o.run(&asker, "Plan the release").await;
    let (op, question) = o.ask("Which port does it use?").await;
    let turn = o.node.turn_of(&peer).await;
    o.node.stand.send(&NodeFrame::Applied(Applied { id: turn.id.clone(), ok: false, error: Some(WHY.into()), stopped: false, rotated: false })).await;
    let row = wait("the peer's turn, failed", QUICK, || {
        let (row, _) = o.client.thread(peer.as_str());
        (row["last_turn"]["how"] == "failed").then_some(row)
    });
    assert_eq!(row["queued"][0]["id"], json!(question), "its question still waits: {row}");

    let waiting = o.call(&asker, "op_wait", json!({ "id": op, "wait_ms": 5_000 })).await;
    let said = o.answer_of(&waiting, SOON).await;
    assert_eq!((said["status"].as_str(), said["peer"].as_str(), said["peer_state"].as_str()), (Some("still_running"), Some(peer.as_str()), Some("warm")), "{said}");
    assert!(said["why"].as_str().is_some_and(|why| why.contains("failed before it took the question") && why.contains(WHY)), "{said}");
    assert!(said["note"].as_str().is_some_and(|note| note.contains("op_cancel")), "{said}");

    // Its thread runs again and takes the question: nothing is wrong now.
    o.run(&peer, "Try again").await;
    wait("the question, taken", QUICK, || o.client.thread(peer.as_str()).0["queued"].as_array().is_none_or(|queued| queued.iter().all(|m| m["id"] != json!(question))).then_some(()));
    let waiting = o.call(&asker, "op_wait", json!({ "id": op, "wait_ms": 5_000 })).await;
    let said = o.answer_of(&waiting, SOON).await;
    assert_eq!((said["status"].as_str(), said.get("why"), said.get("peer_state")), (Some("still_running"), None, None), "{said}");
    o.answer(&question, "8443").await;
    let taking = o.call(&asker, "op_wait", json!({ "id": op })).await;
    let said = o.answer_of(&taking, QUICK).await;
    assert_eq!((said["status"].as_str(), said["answer"].as_str()), (Some("answered"), Some("8443")), "{said}");
}

/// A hub in this process with one node, where a routine's run's thread is
/// asked by `asker`, a person's, each on a turn of its own.
struct Asked {
    _scratch: Scratch,
    hub: pill_hub::Hub,
    member: Client,
    node: Node,
    asker: ThreadId,
    run: ThreadId,
    routine: String,
    seq: u64,
    calls: usize,
}

impl Asked {
    async fn open(name: &str) -> Asked {
        use pill_hub::{Config, Hub, ManualClock};
        const NODE_KEY: &str = "the-key-this-node-was-given";
        let scratch = Scratch::new(name);
        let data = scratch.dir.join("hub");
        std::fs::create_dir_all(&data).unwrap();
        let clock = std::sync::Arc::new(ManualClock::at(now_ms()));
        let config = Config::at(&data);
        let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
        let hub = Hub::start(config, clock).await.unwrap();
        let node_id: pill_proto::NodeId = pill_proto::IdGen::new().id(1);
        let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
        member.done("node.pair", json!({ "id": node_id, "name": "the machine", "public_key": pill_hub::keys::digest(NODE_KEY) }));
        member.harness("a-harness");
        let (stand, _) = StandIn::welcomed(&format!("ws://{}", hub.node_address()), node_id.as_str(), NODE_KEY).await;
        let mut node = Node { stand, held: Vec::new() };
        let (ops, _) = member.project_with("Ops", json!({ "harness": "a-harness" }));
        let does = json!({ "kind": "turn", "text": "Post the summary", "to": { "kind": "same_thread" } });
        let routine = member.created("routine.create", json!({ "scope": { "kind": "project", "project": ops }, "name": "Morning post", "when": { "kind": "manual" }, "does": does }));
        member.done("routine.run_now", json!({ "routine": routine }));
        let threads = hub.record.read(move |store| store.all::<pill_proto::Thread>()).await.unwrap();
        let run = threads.into_iter().find(|t| matches!(&t.origin, pill_proto::ThreadOrigin::Routine { .. })).expect("the thread its run opened").id;
        // Outside projects, the owner's own: it asks a project's Hive directly.
        let asker = thread_id(&member.created("thread.create", json!({ "title": "By hand", "harness": "a-harness" })));
        member.done("thread.send", json!({ "thread": asker, "text": "Plan the release" }));
        for thread in [&run, &asker] {
            let turn = node.turn_of(thread).await;
            node.stand.applied(&turn.id).await;
            node.stand.send(&NodeFrame::Entry(mark_piece(thread, 1, started()))).await;
            node.take("the start, acknowledged", QUICK, |frame| acked(frame, thread, 1)).await;
        }
        let asked = Asked { _scratch: scratch, hub, member, node, asker, run, routine, seq: 1, calls: 0 };
        let row = asked.row().await;
        assert!(row.state == pill_proto::ThreadState::Running && row.turn_routine.is_none(), "the premise: a clean turn: {row:?}");
        asked
    }

    async fn row(&self) -> pill_proto::Thread {
        let asker = self.asker.clone();
        self.hub.record.read(move |store| store.find::<pill_proto::Thread>(asker.as_str())).await.unwrap().unwrap()
    }

    async fn call(&mut self, tool: &str, arguments: Value) -> String {
        self.calls += 1;
        let call = format!("call-{}", self.calls);
        self.node.stand.send(&NodeFrame::ToolCall(ToolCallFrame { call: call.clone(), thread: self.asker.clone(), tool: tool.into(), arguments, at: now_ms() })).await;
        call
    }

    async fn said(&mut self, call: &str) -> Value {
        let result = self.node.result_of(call, QUICK).await;
        assert_eq!(result.error, None, "{call} failed");
        serde_json::from_str(&result.content).expect("a tool's answer is JSON")
    }

    /// The asker asks, not blocking: the question's id.
    async fn ask(&mut self, text: &str) -> String {
        let call = self.call("thread_ask_peer", json!({ "thread": self.run, "text": text })).await;
        self.said(&call).await["output"]["question"].as_str().expect("the question's id").to_owned()
    }

    /// The run's thread answers.
    async fn answers(&self, question: &str, text: &str) {
        use pill_proto::command::{Command, ThreadAnswerPeer};
        let answer = Command::ThreadAnswerPeer(ThreadAnswerPeer { question: question.into(), text: text.into() });
        self.hub.record.apply(pill_proto::Envelope::new(format!("answer-{question}"), pill_proto::Actor::Thread { thread: self.run.clone() }, answer)).await.unwrap();
    }

    /// The answer waits, marked, and the turn that asked is clean still.
    async fn waits_marked(&self) {
        let row = self.row().await;
        assert_eq!(row.turn_routine, None, "the turn runs on clean");
        let marks: Vec<_> = row.queued.iter().filter(|m| m.id.starts_with("peer-answer:")).map(|m| m.from_routine.as_ref().map(|r| r.to_string())).collect();
        assert_eq!(marks, [Some(self.routine.clone())]);
    }

    /// A wait read it: the turn is the run's, and it is gone from the queue
    /// (once the hub has the node's word that it has the answer).
    async fn read_as_the_runs(&self) {
        assert_eq!(self.row().await.turn_routine.map(|r| r.to_string()), Some(self.routine.clone()));
        let deadline = Instant::now() + QUICK;
        while self.answers_queued().await != 0 {
            assert!(Instant::now() < deadline, "told once: its message stays queued");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    /// How many peers' answers wait in the asker's queue.
    async fn answers_queued(&self) -> usize {
        self.row().await.queued.iter().filter(|m| m.id.starts_with("peer-answer:")).count()
    }

    /// A call's answer with it is on its way: the turn is the run's already,
    /// and the message waits still.
    async fn marked_and_queued(&self, what: &str) {
        let row = self.row().await;
        assert_eq!(row.turn_routine.as_ref().map(|r| r.to_string()), Some(self.routine.clone()), "{what}: marked");
        assert_eq!(self.answers_queued().await, 1, "{what}: queued still: {:?}", row.queued);
    }

    /// The asker asks, and the run's answer waits for it, kept by this hub:
    /// the question's id.
    async fn answered(&mut self, text: &str, answer: &str) -> String {
        let question = self.ask(text).await;
        self.answers(&question, answer).await;
        self.waits_marked().await;
        let waits = self.hub.tools.peer_waits().clone();
        wait("the answer, kept by this hub", QUICK, || (waits.ops_watched() == (0, 1)).then_some(()));
        question
    }

    /// The asker's turn ends.
    async fn ends(&mut self) {
        self.seq += 1;
        self.node.stand.send(&NodeFrame::Entry(mark_piece(&self.asker, self.seq, ended(TurnOutcome::Completed)))).await;
    }

    /// The asker is woken by no turn for a while.
    async fn unwoken(&mut self, what: &str) {
        let asker = self.asker.clone();
        self.node.none(what, Duration::from_secs(2), |frame| matches!(frame, HubFrame::StartTurn(turn) if turn.thread == asker).then_some(())).await;
    }

    async fn close(self) {
        self.node.stand.close().await;
        drop(self.member);
        self.hub.stop().await;
    }
}

/// 17. As 7, the answer a routine's run's and the turn that asked nobody's:
/// the record queues it past that turn, and a wait of the turn over it and a
/// job that runs is back with it all the same.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_wait_over_a_job_and_a_question_is_back_with_a_routines_answer() {
    let mut o = Asked::open("ops-mixed-routine").await;
    let job = JobId::parse(&o.member.created("job.start", json!({ "thread": o.asker, "command": "cargo test", "notify_on_end": true }))).unwrap();
    o.node.take("the job, sent", QUICK, |frame| matches!(frame, HubFrame::RunJob(run) if run.job == job).then_some(())).await;
    o.node.stand.send(&NodeFrame::JobOut(JobOut { job: job.clone(), out: JobOutKind::Started })).await;
    let question = o.ask("Which branch?").await;
    let wait = o.call("op_wait", json!({ "ids": [job, format!("pa_{question}")], "wait_ms": 300_000 })).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    o.answers(&question, "main").await;
    let said = o.said(&wait).await;
    assert_eq!((said["ops"][0]["status"].as_str(), said["ops"][1]["status"].as_str(), said["ops"][1]["answer"].as_str()), (Some("still_running"), Some("answered"), Some("main")), "{said}");
    assert_eq!(said["ops"][1]["already_delivered"], false, "the wait is the first to tell it: {said}");
    o.read_as_the_runs().await;
    o.close().await;
}

/// 18. The hub lets go of old outcomes (and of all as it restarts): the
/// answer is then read from the asker's transcript, while the message that
/// tells it still waits, marked. Read by `op_wait` or `op_cancel`, it marks
/// the turn and that message goes, as where the hub kept it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_routines_answer_read_from_the_transcript_marks_the_turn() {
    use pill_hub::peer_waits::{PeerOutcome, SETTLED_KEPT};
    use pill_proto::transcript::{EntryBody, PeerArrival};
    use pill_proto::wire::EntryFrame;
    for tool in ["op_wait", "op_cancel"] {
        let mut o = Asked::open(&format!("ops-routine-transcript-{tool}")).await;
        let question = o.ask("Which port?").await;
        o.answers(&question, "8443").await;
        o.waits_marked().await;
        let waits = o.hub.tools.peer_waits().clone();
        let watch = waits.watch_op(&o.asker, &question);
        let deadline = Instant::now() + QUICK;
        while !watch.settled() {
            assert!(Instant::now() < deadline, "the runner never heard of the answer");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        drop(watch);
        o.seq += 1;
        let entry = EntryBody::PeerAnswer { ask_id: question.clone(), peer_thread: o.run.clone(), peer_label: "Morning post".into(), arrival: PeerArrival::Async, answer: "8443".into() };
        let (asker, seq) = (o.asker.clone(), o.seq);
        let piece = EntryFrame { thread: asker.clone(), seq, at: now_ms(), block: 900, open: false, entry: Some(entry), detail: None, turn: None, ask: None, retract: false };
        o.node.stand.send(&NodeFrame::Entry(piece)).await;
        o.node.take("the answer's entry, acknowledged", QUICK, |frame| acked(frame, &asker, seq)).await;
        for n in 0..=SETTLED_KEPT {
            waits.settle_op(&o.run, &format!("filler-{n}"), PeerOutcome::Answered { by: o.asker.to_string(), text: String::new() }, None);
        }
        assert!(!waits.watch_op(&o.asker, &question).settled(), "{tool}: the premise: the hub keeps it no more");

        let call = o.call(tool, json!({ "id": format!("pa_{question}") })).await;
        let said = o.said(&call).await;
        assert_eq!((said["status"].as_str(), said["answer"].as_str(), said["already_delivered"].as_bool()), (Some("answered"), Some("8443"), Some(false)), "{tool}: {said}");
        o.read_as_the_runs().await;
        // Again: told already, and nothing is left to let go.
        let call = o.call(tool, json!({ "id": format!("pa_{question}") })).await;
        assert_eq!(o.said(&call).await["already_delivered"], true, "{tool}");
        o.close().await;
    }
}

/// The message waiting in a thread's queue whose id begins `stem`, if any.
fn queued_as(row: &Value, stem: &str) -> Option<Value> {
    row["queued"].as_array().and_then(|queued| queued.iter().find(|m| m["id"].as_str().is_some_and(|id| id.starts_with(stem))).cloned())
}

/// The asker's queued `peer-answer:` message goes: the node said it has the
/// answer a call gave with it.
fn peer_answer_goes(o: &mut Ops) {
    let asker = o.asker.clone();
    wait("its queued message let go", QUICK, || peer_answer(&o.client.thread(asker.as_str()).0).is_none().then_some(()));
}

/// The whole text of the `peer-answer:` message the record holds queued for
/// the asker, if any.
async fn queued_answer(o: &Ops) -> Option<String> {
    let asker = o.asker.clone();
    let row = o.hub().record.read(move |store| store.find::<pill_proto::Thread>(asker.as_str())).await.unwrap().expect("the asker");
    row.queued.into_iter().find(|m| m.id.starts_with("peer-answer:")).map(|m| m.text)
}

/// A question the asker asked in a turn now over, answered while a later
/// turn runs (its answer queued for the asker as a message), which this
/// hub no longer keeps (as after a restart, or 512 answers after it): what
/// came back is read from the asker's transcript, as its node keeps it
/// (cut to [`ENTRY_TEXT_MOST`], as the hub says it).
async fn queued_then_forgotten(o: &mut Ops, text: &str, answer: &str) -> (String, String) {
    o.both_running().await;
    let (asker, peer) = (o.asker.clone(), o.peer.clone());
    let (op, question) = o.ask(text).await;
    o.end(&asker).await;
    o.run(&asker, "Draft the release notes").await;
    o.answer(&question, answer).await;
    wait("the answer, queued for the asker", QUICK, || peer_answer(&o.client.thread(asker.as_str()).0));
    assert!(queued_answer(o).await.is_some_and(|said| said.contains(answer) && said.contains(&question)), "queued whole");
    // Kept by the runner first (it hears of the answer after the record has
    // it queued), so nothing is kept again once it is forgotten.
    wait("the answer, kept by this hub", QUICK, || (o.hub().tools.peer_waits().ops_watched() == (0, 1)).then_some(()));
    o.hub().tools.peer_waits().clear_settled_for_tests();
    assert_eq!(o.hub().tools.peer_waits().ops_watched(), (0, 0), "nothing kept of it here");
    let seq = o.next_seq(&asker);
    let entry = EntryBody::PeerAnswer { ask_id: question.clone(), peer_thread: peer, peer_label: "Peer".into(), arrival: PeerArrival::Late, answer: answer.chars().take(ENTRY_TEXT_MOST).collect() };
    o.node.stand.send(&NodeFrame::Entry(EntryFrame { thread: asker.clone(), seq, at: now_ms(), block: seq, open: false, entry: Some(entry), detail: None, turn: None, ask: None, retract: false })).await;
    o.node.take("the answer's entry, acknowledged", QUICK, |frame| acked(frame, &asker, seq)).await;
    let transcripts = o.hub().transcripts.clone();
    wait("the answer's entry, kept", QUICK, || {
        transcripts.peer_answers_of(&asker).ok()?.into_iter().any(|entry| matches!(entry, EntryBody::PeerAnswer { ref ask_id, .. } if *ask_id == question)).then_some(())
    });
    (op, question)
}

/// The asker's turn ends: at rest, and no turn is woken for `what`.
async fn ends_unwoken(o: &mut Ops, what: &str) {
    let asker = o.asker.clone();
    o.end(&asker).await;
    o.node
        .none(what, Duration::from_secs(2), |frame| match frame {
            HubFrame::StartTurn(turn) if turn.thread == asker => Some(turn.id.clone()),
            _ => None,
        })
        .await;
}

/// 19. M4: a queued answer this hub no longer keeps, read back from the
/// asker's transcript, has its queued message let go by the `op_wait` that
/// answers it first (`already_delivered: false`): the turn ends at rest,
/// never woken for it. Asked again, it is delivered already.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_queued_answer_this_hub_forgot_is_let_go_by_the_op_wait_that_answers_it() {
    let mut o = Ops::open_in_process("ops-peer-forgotten-wait").await;
    let asker = o.asker.clone();
    let (op, _) = queued_then_forgotten(&mut o, "Which port does it use?", "8443").await;
    let taking = o.call(&asker, "op_wait", json!({ "id": op, "wait_ms": 60_000 })).await;
    let said = o.answer_of(&taking, QUICK).await;
    assert_eq!((said["status"].as_str(), said["answer"].as_str(), said["already_delivered"].as_bool()), (Some("answered"), Some("8443"), Some(false)), "the wait is the first to tell it: {said}");
    peer_answer_goes(&mut o);
    o.never_steered("8443").await;

    // Asked again in the same turn: none of its messages wait any more.
    let again = o.call(&asker, "op_wait", json!({ "id": op })).await;
    let said = o.answer_of(&again, QUICK).await;
    assert_eq!((said["status"].as_str(), said["already_delivered"].as_bool()), (Some("answered"), Some(true)), "{said}");
    ends_unwoken(&mut o, "a turn woken for the answer again").await;
    o.stop().await;
}

/// 19. M4, R1 P2-1: an answer as long as a transcript's entry keeps, or
/// longer, is cut there, and only its queued message has it whole. Read
/// back by an `op_wait` or an `op_cancel` once this hub forgot it, it is
/// said as far as the transcript has it (`already_delivered: true`), and
/// its queued message stays, whole, to wake the asker.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_long_answer_this_hub_forgot_keeps_its_queued_message() {
    let mut o = Ops::open_in_process("ops-peer-forgotten-long").await;
    let asker = o.asker.clone();
    let long = format!("{}the-tail", "é".repeat(ENTRY_TEXT_MOST + 10));
    let (op, _) = queued_then_forgotten(&mut o, "What does the log say?", &long).await;
    let queued = queued_answer(&o).await;
    for tool in ["op_wait", "op_cancel"] {
        let call = o.call(&asker, tool, json!({ "id": op })).await;
        let said = o.answer_of(&call, QUICK).await;
        assert_eq!((said["status"].as_str(), said["already_delivered"].as_bool()), (Some("answered"), Some(true)), "{tool}");
        assert_eq!(said["answer"].as_str().map(|answer| answer.chars().count()), Some(ENTRY_TEXT_MOST), "{tool}: as the transcript has it");
        let kept = queued_answer(&o).await;
        assert!(kept.as_ref().is_some_and(|text| text.contains(&long)), "{tool}: its message stays, whole");
        assert!(kept == queued, "{tool}: untouched");
    }
    o.stop().await;
}

/// 19. M4, `op_cancel`: a queued answer this hub no longer keeps is said as
/// it ended, nobody's yet, and its queued message let go; cancelled again,
/// it is delivered already.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_queued_answer_this_hub_forgot_is_let_go_by_the_op_cancel_that_answers_it() {
    let mut o = Ops::open_in_process("ops-peer-forgotten-cancel").await;
    let asker = o.asker.clone();
    let (op, _) = queued_then_forgotten(&mut o, "Which region is it in?", "eu-west").await;
    let cancel = o.call(&asker, "op_cancel", json!({ "id": op })).await;
    let said = o.answer_of(&cancel, QUICK).await;
    assert_eq!(
        (said["status"].as_str(), said["cancelled"].as_bool(), said["already_settled"].as_bool(), said["already_delivered"].as_bool()),
        (Some("answered"), Some(false), Some(true), Some(false)),
        "said as it ended, the first to tell it: {said}"
    );
    assert_eq!(said["answer"].as_str(), Some("eu-west"), "{said}");
    peer_answer_goes(&mut o);
    o.never_steered("eu-west").await;

    // Cancelled again in the same turn: none of its messages wait any more.
    let again = o.call(&asker, "op_cancel", json!({ "id": op })).await;
    let said = o.answer_of(&again, QUICK).await;
    assert_eq!((said["cancelled"].as_bool(), said["already_settled"].as_bool(), said["already_delivered"].as_bool()), (Some(false), Some(true), Some(true)), "{said}");
    ends_unwoken(&mut o, "a turn woken for the answer").await;
    o.stop().await;
}

/// 20. `op_cancel`'s race (Review 2 Note): it attached the question while
/// still open, and its withdrawal reached the record only after the answer
/// did (queued for the asker, its asking turn over). The withdrawal loses
/// (`withdrawn == false`); the cancel says the answer as it ended, nobody's
/// yet, and lets its queued message go. Cancelled again, delivered.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_op_cancel_that_loses_to_the_answer_says_it_and_lets_its_message_go() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let mut o = Ops::open_in_process("ops-peer-cancel-race").await;
    o.both_running().await;
    let (asker, peer) = (o.asker.clone(), o.peer.clone());
    let (op, question) = o.ask("Which region is it in?").await;
    o.end(&asker).await;
    o.run(&asker, "Write the changelog").await;

    // The record's writer held: what is sent now waits, in the order sent.
    let record = o.hub().record.clone();
    let (held, inside) = (Arc::new(AtomicBool::new(true)), Arc::new(AtomicBool::new(false)));
    let blocker = {
        let (record, held, inside) = (record.clone(), held.clone(), inside.clone());
        tokio::spawn(async move {
            record
                .maintain(move |_| {
                    inside.store(true, Ordering::SeqCst);
                    while held.load(Ordering::SeqCst) {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Ok(())
                })
                .await
        })
    };
    wait("the writer held", QUICK, || inside.load(Ordering::SeqCst).then_some(()));
    let base = record.write_queue_depth();
    let answering = o.call(&peer, "thread_answer_peer", json!({ "question": question, "text": "eu-west" })).await;
    wait("the answer, waiting for the writer", QUICK, || (record.write_queue_depth() > base).then_some(()));
    let cancel = o.call(&asker, "op_cancel", json!({ "id": op })).await;
    wait("the withdrawal, behind it", QUICK, || (record.write_queue_depth() > base + 1).then_some(()));
    held.store(false, Ordering::SeqCst);
    blocker.await.unwrap().unwrap();

    let answered = o.answer_of(&answering, QUICK).await;
    assert_eq!(answered["output"]["kind"], "done", "the answer came first: {answered}");
    let said = o.answer_of(&cancel, QUICK).await;
    assert_eq!(
        (said["status"].as_str(), said["cancelled"].as_bool(), said["already_settled"].as_bool(), said["already_delivered"].as_bool()),
        (Some("answered"), Some(false), Some(true), Some(false)),
        "the withdrawal lost; said as it ended, the first to tell it: {said}"
    );
    assert_eq!(said["answer"].as_str(), Some("eu-west"), "{said}");
    peer_answer_goes(&mut o);
    o.never_steered("eu-west").await;

    // Cancelled again in the same turn: none of its messages wait any more.
    let again = o.call(&asker, "op_cancel", json!({ "id": op })).await;
    let said = o.answer_of(&again, QUICK).await;
    assert_eq!((said["cancelled"].as_bool(), said["already_settled"].as_bool(), said["already_delivered"].as_bool()), (Some(false), Some(true), Some(true)), "{said}");
    ends_unwoken(&mut o, "a turn woken for the answer").await;
    o.stop().await;
}

/// 21. #35748 Minor 2: an `op_cancel` made between turns (after T1 ended)
/// reads its turn from the real record as `Between`, never `Unknown`: T2
/// running and ending gives nothing up, so it waits on for the job it
/// stopped, and says it stopped once it ends. Its settle time is set far
/// past what T2 takes here, however slow the machine: only a give-up could
/// answer it sooner.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_op_cancel_made_between_turns_outlives_a_later_turns_end() {
    let mut o = Ops::open_in_process("ops-cancel-between-turns").await;
    o.hub().tools.ops().set_cancel_settles(Duration::from_secs(600));
    let asker = o.asker.clone();
    o.run(&asker, "Build it").await;
    let job = o.job(&asker, "sleep 1000").await;
    o.says(&job, vec![JobOutKind::Started]).await;
    o.end(&asker).await;
    let cancel = o.call(&asker, "op_cancel", json!({ "id": job, "reason": "not needed" })).await;
    o.node.take("the stop, sent to the node", QUICK, |frame| matches!(frame, HubFrame::StopJob(stop) if stop.job == job).then_some(())).await;
    o.run(&asker, "Something else").await;
    o.end(&asker).await;
    o.node
        .none("the cancel answered as T2 ended", Duration::from_millis(250), |frame| match frame {
            HubFrame::ToolResult(result) if result.call == cancel => Some(result.content.clone()),
            _ => None,
        })
        .await;
    o.says(&job, vec![JobOutKind::Ended { exit_code: None, stopped: true }]).await;
    let said = o.answer_of(&cancel, QUICK).await;
    assert_eq!((said["status"].as_str(), said["cancelled"].as_bool(), said["op"].as_str()), (Some("stopped"), Some(true), Some(job.as_str())), "{said}");
    o.stop().await;
}

/// 22. #35748 Minor 3: a thread's own `job_start` names its job's handle
/// (`op`), the job's id, to wait on or stop.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_threads_own_job_start_names_its_handle() {
    let mut o = Ops::open("ops-job-start-op").await;
    let asker = o.asker.clone();
    o.run(&asker, "Run the suite").await;
    let call = o.call(&asker, "job_start", json!({ "thread": asker, "command": "cargo test" })).await;
    let started = o.answer_of(&call, QUICK).await;
    assert_eq!(started["output"]["kind"], "created", "{started}");
    let job = started["output"]["row"]["id"].as_str().unwrap_or_else(|| panic!("the job's id: {started}"));
    assert!(job.starts_with("job_"), "{started}");
    assert_eq!(started["op"].as_str(), Some(job), "its handle, the job's id: {started}");
}

/// 23. R1 P2-2: an `op_wait` that began is a command to its node's cancel,
/// never a read stopped where it stands: it takes what it answers with, so
/// it is given up and let finish, answering how things stand. Called
/// directly or through `tool_run`, which is the call it names.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_op_wait_that_began_is_let_finish_when_its_node_cancels_it() {
    let mut o = Ops::open_in_process("ops-wait-let-finish").await;
    let asker = o.asker.clone();
    o.run(&asker, "Build it").await;
    let job = o.job(&asker, "sleep 1000").await;
    o.says(&job, vec![JobOutKind::Started]).await;
    let waits = json!({ "id": job, "wait_ms": 120_000 });
    for (tool, arguments) in [("op_wait", waits.clone()), ("tool_run", json!({ "name": "op_wait", "args": waits }))] {
        let call = o.call(&asker, tool, arguments).await;
        wait("the wait, begun", QUICK, || (o.hub().tools.started_for_tests(&asker, &call) == Some(true)).then_some(()));
        let asked = Instant::now();
        o.node.stand.send(&NodeFrame::CancelToolCall(CancelToolCall { call: call.clone(), thread: asker.clone() })).await;
        let let_finish = format!("call {call} is no longer waited for by its node: a command, it is let finish (tool=op_wait");
        wait("the cancel, logged as let finish", QUICK, || o.hub().tools.call_log_for_tests().iter().any(|line| line.contains(&let_finish)).then_some(()));
        let said = o.answer_of(&call, QUICK).await;
        assert!(asked.elapsed() < Duration::from_secs(60), "{tool}: given up, not waited out: {:?}", asked.elapsed());
        assert_eq!((said["status"].as_str(), said["op"].as_str()), (Some("still_running"), Some(job.as_str())), "{tool}: {said}");
    }
    o.says(&job, vec![JobOutKind::Ended { exit_code: Some(0), stopped: false }]).await;
    o.stop().await;
}

/// 24. As 18, the answer as long as a transcript's entry keeps: its message
/// has it whole, so no wait lets it go (19), and with it left there nothing
/// marks the turn that reads. So `op_wait` says the question still open and
/// `op_cancel` that it settles, neither with a word of the answer, and the
/// turn stays nobody's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_routines_long_answer_read_from_the_transcript_is_never_said_unmarked() {
    let mut o = Asked::open("ops-routine-transcript-long").await;
    let long = "é".repeat(ENTRY_TEXT_MOST + 10);
    let question = o.ask("What does the log say?").await;
    o.answers(&question, &long).await;
    o.waits_marked().await;
    let waits = o.hub.tools.peer_waits().clone();
    wait("the answer, kept by this hub", QUICK, || (waits.ops_watched() == (0, 1)).then_some(()));
    waits.clear_settled_for_tests();
    o.seq += 1;
    let (asker, seq) = (o.asker.clone(), o.seq);
    let entry = EntryBody::PeerAnswer { ask_id: question.clone(), peer_thread: o.run.clone(), peer_label: "Morning post".into(), arrival: PeerArrival::Async, answer: long.chars().take(ENTRY_TEXT_MOST).collect() };
    let piece = EntryFrame { thread: asker.clone(), seq, at: now_ms(), block: 900, open: false, entry: Some(entry), detail: None, turn: None, ask: None, retract: false };
    o.node.stand.send(&NodeFrame::Entry(piece)).await;
    o.node.take("the answer's entry, acknowledged", QUICK, |frame| acked(frame, &asker, seq)).await;
    for (tool, status) in [("op_wait", "still_running"), ("op_cancel", "settling")] {
        let call = o.call(tool, json!({ "id": format!("pa_{question}") })).await;
        let said = o.said(&call).await;
        assert_eq!((said["status"].as_str(), said.get("answer")), (Some(status), None), "{tool}");
        assert!(!said.to_string().contains('é'), "{tool}: not a word of it");
        assert!(said["note"].as_str().is_some_and(|note| note.contains("by itself")), "{tool}: it says it comes, and not to wait on it: {said}");
        o.waits_marked().await;
    }

    // Once the turn is that run's, it has the mark already: said as far as
    // the transcript has it, its message left to tell it whole.
    let (asker, routine) = (o.asker.clone(), o.routine.clone());
    let other = o.ask("Which port?").await;
    o.answers(&other, "8443").await;
    let call = o.call("op_wait", json!({ "id": format!("pa_{other}") })).await;
    assert_eq!(o.said(&call).await["answer"], "8443");
    let row = o.hub.record.read(move |store| store.find::<pill_proto::Thread>(asker.as_str())).await.unwrap().unwrap();
    assert_eq!(row.turn_routine.map(|r| r.to_string()), Some(routine), "the premise: the turn is the run's now");
    let call = o.call("op_wait", json!({ "id": format!("pa_{question}") })).await;
    let said = o.said(&call).await;
    assert_eq!((said["status"].as_str(), said["already_delivered"].as_bool()), (Some("answered"), Some(true)));
    assert_eq!(said["answer"].as_str().map(|answer| answer.chars().count()), Some(ENTRY_TEXT_MOST), "as the transcript has it");
    assert!(o.row().await.queued.iter().any(|m| m.id.starts_with(&format!("peer-answer:{question}:")) && m.text.contains(&long)), "its message stays, whole");
    o.close().await;
}

/// A job of the asker's that ended, and a question's answer, both waiting in
/// its queue while its second turn runs: the job, and the question's handle.
async fn both_queued(o: &mut Ops) -> (JobId, String) {
    o.both_running().await;
    let asker = o.asker.clone();
    let (op, question) = o.ask("Which port does it use?").await;
    o.end(&asker).await;
    o.run(&asker, "Draft the release notes").await;
    o.answer(&question, "8443").await;
    let job = o.job(&asker, "cargo build").await;
    o.says(&job, vec![JobOutKind::Started, JobOutKind::Ended { exit_code: Some(0), stopped: false }]).await;
    wait("both, waiting to tell the asker", QUICK, || {
        let (row, _) = o.client.thread(asker.as_str());
        (peer_answer(&row).is_some() && queued_as(&row, "job-ended:").is_some()).then_some(())
    });
    (job, op)
}

/// What an `op_wait` said of both: each settled, and nobody's yet.
fn both_nobodys_yet(said: &Value) {
    for (at, status) in [(0, "done"), (1, "answered")] {
        assert_eq!((said["ops"][at]["status"].as_str(), said["ops"][at]["already_delivered"].as_bool()), (Some(status), Some(false)), "{said}");
    }
}

/// Both still wait in the asker's queue, `why`.
fn both_still_wait(o: &mut Ops, why: &str) {
    let (row, _) = o.client.thread(o.asker.as_str());
    assert!(peer_answer(&row).is_some() && queued_as(&row, "job-ended:").is_some(), "{why}: {row}");
}

/// 25. #53037 residual: the node gave the call up while its answer was on
/// its way, so it dropped the answer as it came and says nothing waited for
/// it. Nothing is let go: asked again in the same turn, both are nobody's
/// yet; and dropped again, the turn's end wakes the asker for them.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answer_its_node_dropped_lets_nothing_go() {
    let mut o = Ops::open_in_process("ops-answer-dropped").await;
    let asker = o.asker.clone();
    let (job, op) = both_queued(&mut o).await;
    for (round, cancelled) in [("first", false), ("again", true)] {
        let call = o.call(&asker, "op_wait", json!({ "ids": [job, op], "mode": "all", "wait_ms": 60_000 })).await;
        let result = o.node.result_unsaid(&call, QUICK).await;
        both_nobodys_yet(&serde_json::from_str(&result.content).unwrap());
        assert_eq!(o.hub().tools.ops().answers_on_their_way(), 1, "{round}: kept until the node says");
        both_still_wait(&mut o, "nothing goes before the node has the answer");
        if cancelled {
            // Its node's word that it gave the call up is enough.
            o.node.stand.send(&NodeFrame::CancelToolCall(CancelToolCall { call: call.clone(), thread: asker.clone() })).await;
            wait("the answer to a call given up, let go of", QUICK, || (o.hub().tools.ops().answers_on_their_way() == 0).then_some(()));
        }
        let refused = Applied { id: result.id, ok: false, error: Some(format!("nothing waits for call {call}: it was answered before, or not in time")), stopped: false, rotated: false };
        o.node.stand.send(&NodeFrame::Applied(refused)).await;
        wait("the dropped answer, let go of", QUICK, || (o.hub().tools.ops().answers_on_their_way() == 0).then_some(()));
        both_still_wait(&mut o, "nothing goes for an answer nobody has");
    }

    // The turn ends: the asker is woken, both still there to tell it.
    let seq = o.next_seq(&asker);
    o.node.stand.send(&NodeFrame::Entry(mark_piece(&asker, seq, ended(TurnOutcome::Completed)))).await;
    let woken = o.node.turn_of(&asker).await;
    let (row, _) = o.client.thread(asker.as_str());
    let told = format!("{} {}", woken.message.text, row["queued"]);
    assert!(told.contains("8443") && told.contains(job.as_str()), "{told}");
    o.stop().await;
}

/// 26. The answer was lost on its way (its line dropped): the node says
/// nothing of it, and nothing is let go. It sends the same call again, is
/// given the same answer, and says it has it: both go, and the asker is
/// never woken for them.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answer_lost_on_its_way_lets_go_once_the_call_sent_again_has_it() {
    let mut o = Ops::open_in_process("ops-answer-lost").await;
    let asker = o.asker.clone();
    let (job, op) = both_queued(&mut o).await;
    let arguments = json!({ "ids": [job, op], "mode": "all", "wait_ms": 60_000 });
    let call = o.call(&asker, "op_wait", arguments.clone()).await;
    let lost = o.node.result_unsaid(&call, QUICK).await;
    both_still_wait(&mut o, "nothing goes before the node has the answer");

    o.node.stand.send(&NodeFrame::ToolCall(ToolCallFrame { call: call.clone(), thread: asker.clone(), tool: "op_wait".into(), arguments, at: now_ms() })).await;
    let result = o.node.result_of(&call, QUICK).await;
    assert_eq!((&result.id, &result.content), (&lost.id, &lost.content), "the same answer, under the same id");
    both_nobodys_yet(&serde_json::from_str(&result.content).unwrap());
    peer_answer_goes(&mut o);
    wait("the job's end let go too", QUICK, || queued_as(&o.client.thread(asker.as_str()).0, "job-ended:").is_none().then_some(()));
    ends_unwoken(&mut o, "a turn woken for what the wait answered").await;
    o.stop().await;
}

/// The node's word that nothing waited for the answer `result` any more.
fn nothing_waited(result: &ToolResult) -> NodeFrame {
    NodeFrame::Applied(Applied { id: result.id.clone(), ok: false, error: Some(format!("nothing waits for call {}: it was answered before, or not in time", result.call)), stopped: false, rotated: false })
}

/// 27. P2-2: an answer an `op_wait` took in place of the runner's steer,
/// the turn that asked still running, is that wait's only once its node has
/// it. Refused there, it is steered into the turn; said to be had, never;
/// the turn over with no word of it, the thread's next turn is told.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_live_answer_its_node_dropped_is_steered_into_the_turn_that_asked() {
    let mut o = Ops::open_in_process("ops-live-answer-dropped").await;
    o.both_running().await;
    let asker = o.asker.clone();
    let takes = async |o: &mut Ops, text: &str, answer: &str| {
        let (op, question) = o.ask(text).await;
        let taking = o.call(&asker, "op_wait", json!({ "id": op, "wait_ms": 60_000 })).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        o.answer(&question, answer).await;
        let result = o.node.result_unsaid(&taking, QUICK).await;
        let said: Value = serde_json::from_str(&result.content).unwrap();
        assert_eq!((said["status"].as_str(), said["answer"].as_str(), said["already_delivered"].as_bool()), (Some("answered"), Some(answer), Some(false)), "{said}");
        o.never_steered(answer).await;
        assert_eq!(o.hub().tools.ops().answers_on_their_way(), 1, "held until the node says");
        result
    };

    let refused = takes(&mut o, "Which port?", "8443").await;
    o.node.stand.send(&nothing_waited(&refused)).await;
    let steer = o
        .node
        .take("the answer nobody had, steered", QUICK, |frame| match frame {
            HubFrame::Steer(steer) if steer.thread == asker && steer.message.text.contains("8443") => Some(steer.clone()),
            _ => None,
        })
        .await;
    assert_eq!(steer.ephemeral, Some(false), "durable: it outlives the turn");
    o.node.stand.applied(&steer.id).await;

    let had = takes(&mut o, "Which host?", "db-7").await;
    o.node.stand.applied(&had.id).await;
    wait("the answer, had", QUICK, || (o.hub().tools.ops().answers_on_their_way() == 0).then_some(()));
    o.never_steered("db-7").await;

    // Its turn over, the answer is a message of its own, which wakes the
    // thread: never at rest in between for sure, so not [`Ops::end`].
    takes(&mut o, "Which region?", "eu-west").await;
    let seq = o.next_seq(&asker);
    o.node.stand.send(&NodeFrame::Entry(mark_piece(&asker, seq, ended(TurnOutcome::Completed)))).await;
    let woken = o.node.turn_of(&asker).await.message.text;
    assert!(woken.contains("eu-west"), "{woken}");
    assert!(!woken.contains("8443") && !woken.contains("db-7"), "what the turn had is not told again: {woken}");
    assert_eq!(o.hub().tools.ops().answers_on_their_way(), 0, "waited on no longer");
    o.stop().await;
}

/// 28. #81843: the node's line drops while an `op_wait` holds on a job, and
/// the job ends meanwhile. The answer goes nowhere, so the end is not
/// counted told: it still waits in the thread's queue once the node is
/// back, and wakes the thread as its turn ends.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_that_ends_while_its_waits_node_is_away_still_wakes_the_thread() {
    use pill_proto::command::{Command, JobStateSet};
    let mut o = Ops::open_in_process("ops-node-away").await;
    let asker = o.asker.clone();
    o.run(&asker, "Build it").await;
    let job = o.job(&asker, "cargo build").await;
    o.says(&job, vec![JobOutKind::Started]).await;
    let call = o.call(&asker, "op_wait", json!({ "id": job, "wait_ms": 300_000 })).await;
    wait("the wait, begun", QUICK, || (o.hub().tools.started_for_tests(&asker, &call) == Some(true)).then_some(()));

    let (node, _) = o.hub().nodes.connected_now().into_iter().next().expect("the node");
    let Node { stand, held } = o.node;
    stand.close().await;
    let hub = match &o.hub {
        Backing::InProcess(hub) => hub,
        Backing::Process(_) => unreachable!(),
    };
    wait("the node, away", QUICK, || hub.nodes.connected_now().is_empty().then_some(()));
    let done = JobStateSet { job: job.clone(), state: pill_proto::JobState::Done, exit_code: Some(0), reason: None, placement: None, output_bytes: 0, output_tail: None, sandbox_id: None, sandbox_destroyed: false };
    hub.record.apply(pill_proto::Envelope::new("the-job-ends", pill_proto::Actor::Hub, Command::HubJobState(done))).await.unwrap();
    wait("the wait, answered to nobody", QUICK, || (hub.tools.in_flight_for_tests() == 0).then_some(()));
    let row = |client: &mut Client| client.thread(asker.as_str()).0;
    assert!(queued_as(&row(&mut o.client), "job-ended:").is_some(), "the end still waits to tell it");

    let (stand, _) = StandIn::welcomed_live(&format!("ws://{}", hub.node_address()), node.as_str(), NODE_KEY, std::slice::from_ref(&asker)).await;
    o.node = Node { stand, held };
    assert!(queued_as(&row(&mut o.client), "job-ended:").is_some(), "and once the node is back");
    let seq = o.next_seq(&asker);
    o.node.stand.send(&NodeFrame::Entry(mark_piece(&asker, seq, ended(TurnOutcome::Completed)))).await;
    let woken = o.node.turn_of(&asker).await;
    assert!(woken.message.text.contains(job.as_str()), "{}", woken.message.text);
    o.stop().await;
}

/// 29. A job's end is let go in the record after its node has the answer,
/// so an `any` wait sent right after may read that end as nobody's yet: it
/// is no reason to be back at once. Held here with the writer, it waits for
/// the other job all the same.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_any_wait_right_after_one_that_told_a_jobs_end_waits_for_the_rest() {
    let mut o = Ops::open_in_process("ops-any-again").await;
    let asker = o.asker.clone();
    o.run(&asker, "Build it and test it").await;
    let (built, tested) = (o.job(&asker, "cargo build").await, o.job(&asker, "cargo test").await);
    let ended = || JobOutKind::Ended { exit_code: Some(0), stopped: false };
    o.says(&built, vec![JobOutKind::Started, ended()]).await;
    o.says(&tested, vec![JobOutKind::Started]).await;
    wait("the build's end, waiting to tell the asker", QUICK, || queued_as(&o.client.thread(asker.as_str()).0, "job-ended:").map(|_| ()));
    let any = json!({ "ids": [built, tested], "mode": "any", "wait_ms": 120_000 });
    let call = o.call(&asker, "op_wait", any.clone()).await;
    let first = o.node.result_unsaid(&call, QUICK).await;
    let said: Value = serde_json::from_str(&first.content).unwrap();
    assert_eq!((said["ops"][0]["already_delivered"].as_bool(), said["ops"][1]["status"].as_str()), (Some(false), Some("still_running")), "{said}");

    let (inside, entered) = tokio::sync::oneshot::channel();
    let (go, gone) = std::sync::mpsc::channel::<()>();
    let record = o.hub().record.clone();
    let holding = tokio::spawn(async move {
        let hold = move |_: &pill_record::SqliteStore| {
            let _ = inside.send(());
            let _ = gone.recv();
            Ok(())
        };
        record.maintain(hold).await
    });
    entered.await.expect("the writer held");
    o.node.stand.applied(&first.id).await;
    let call = o.call(&asker, "op_wait", any).await;
    let back = |frame: &HubFrame| match frame {
        HubFrame::ToolResult(result) if result.call == call => Some(result.content.clone()),
        _ => None,
    };
    o.node.none("the wait, back with the writer held", Duration::from_secs(1), back).await;
    assert!(queued_as(&o.client.thread(asker.as_str()).0, "job-ended:").is_some(), "the premise: the end is not written down as told yet");
    go.send(()).unwrap();
    holding.await.unwrap().unwrap();
    o.node.none("the wait, back with nothing new", Duration::from_secs(2), back).await;

    o.says(&tested, vec![ended()]).await;
    let said = o.answer_of(&call, QUICK).await;
    let of = |at: usize| (said["ops"][at]["status"].as_str(), said["ops"][at]["already_delivered"].as_bool());
    assert_eq!((of(0), of(1)), ((Some("done"), Some(true)), (Some("done"), Some(false))), "{said}");
    o.stop().await;
}

/// 30. Invariant 9 across the window between a call's answer and its node
/// having it: the turn is the run's before the answer goes out, and the
/// message that tells it stays queued until it is had. Refused there, or the
/// turn over with no word of it, the thread is told by a turn of its own,
/// the run's, exactly once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_routines_answer_its_node_dropped_is_told_once_by_a_turn_of_its_own() {
    for (tool, refused) in [("op_wait", true), ("op_wait", false), ("op_cancel", true), ("op_cancel", false)] {
        let what = format!("{tool}, {}", if refused { "refused" } else { "no word" });
        let mut o = Asked::open(&format!("ops-routine-dropped-{tool}-{refused}")).await;
        let question = o.answered("Which port?", "8443").await;
        let call = o.call(tool, json!({ "id": format!("pa_{question}") })).await;
        let result = o.node.result_unsaid(&call, QUICK).await;
        let said: Value = serde_json::from_str(&result.content).unwrap();
        assert_eq!((said["status"].as_str(), said["answer"].as_str(), said["already_delivered"].as_bool()), (Some("answered"), Some("8443"), Some(false)), "{what}: {said}");
        o.marked_and_queued(&what).await;
        assert_eq!(o.hub.tools.ops().answers_on_their_way(), 1, "{what}: kept until the node says");
        if refused {
            o.node.stand.send(&nothing_waited(&result)).await;
            wait("the dropped answer, let go of", QUICK, || (o.hub.tools.ops().answers_on_their_way() == 0).then_some(()));
            o.marked_and_queued(&what).await;
        }

        o.ends().await;
        let asker = o.asker.clone();
        let woken = o.node.turn_of(&asker).await;
        assert!(woken.message.text.contains("8443"), "{what}: {}", woken.message.text);
        assert_eq!(o.hub.tools.ops().answers_on_their_way(), 0, "{what}: waited on no longer");
        assert_eq!(o.row().await.turn_routine.map(|r| r.to_string()), Some(o.routine.clone()), "{what}: the turn that takes it is the run's");
        o.node.stand.applied(&woken.id).await;
        o.seq += 1;
        o.node.stand.send(&NodeFrame::Entry(mark_piece(&asker, o.seq, started()))).await;
        let seq = o.seq;
        o.node.take("the start, acknowledged", QUICK, |frame| acked(frame, &asker, seq)).await;
        o.read_as_the_runs().await;
        o.ends().await;
        o.unwoken(&format!("{what}: a turn woken for the answer again")).await;
        o.close().await;
    }
}

/// 31. Refused, and asked again by the turn it marked: nobody's yet still,
/// answered again, and had this time. Its message goes and the turn's end
/// wakes the asker for nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_routines_answer_refused_once_is_answered_again_and_told_once() {
    let mut o = Asked::open("ops-routine-dropped-again").await;
    let question = o.answered("Which port?", "8443").await;
    let arguments = json!({ "id": format!("pa_{question}") });
    let call = o.call("op_wait", arguments.clone()).await;
    let result = o.node.result_unsaid(&call, QUICK).await;
    o.node.stand.send(&nothing_waited(&result)).await;
    wait("the dropped answer, let go of", QUICK, || (o.hub.tools.ops().answers_on_their_way() == 0).then_some(()));
    o.marked_and_queued("refused").await;

    for already in [false, true] {
        let call = o.call("op_wait", arguments.clone()).await;
        let said = o.said(&call).await;
        assert_eq!((said["answer"].as_str(), said["already_delivered"].as_bool()), (Some("8443"), Some(already)), "{said}");
        o.read_as_the_runs().await;
    }
    o.ends().await;
    o.unwoken("a turn woken for the answer again").await;
    o.close().await;
}

/// 32. An answer from a thread on the local key's word, once a device is
/// paired, marks the turn on the owner's own word that reads it before it
/// goes out; refused, or never said of, it stays queued and wakes the asker
/// once, on a turn that is the key's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answer_on_the_local_keys_word_its_node_dropped_is_told_once_and_marks_its_reader() {
    use pill_proto::command::{Command, ThreadText};
    use pill_proto::{Actor, DeviceId, Envelope, Member, Shown, Thread};
    // The owner's message to `thread`, its turn begun, with what showed it
    // said here: the socket takes no client for the local key's once another
    // test of this process has opened the demo's seats (`DEMO_SEATS`).
    let says = async |o: &mut Ops, thread: &ThreadId, text: &str, shown: Shown| {
        let owner = o.hub().record.read(|store| store.all::<Member>()).await.unwrap().remove(0).id;
        let send = ThreadText { thread: thread.clone(), text: text.into(), mentions: Vec::new(), execution_target: None, draft: None };
        let mut envelope = Envelope::new(format!("says-{text}"), Actor::Member { member: owner }, Command::ThreadSend(send));
        envelope.shown = shown;
        o.hub().record.apply(envelope).await.unwrap();
        let turn = o.node.turn_of(thread).await;
        o.node.stand.applied(&turn.id).await;
        let seq = o.next_seq(thread);
        o.node.stand.send(&NodeFrame::Entry(mark_piece(thread, seq, started()))).await;
        o.node.take("the start, acknowledged", QUICK, |frame| acked(frame, thread, seq)).await;
    };
    for refused in [true, false] {
        let mut o = Ops::open_in_process(&format!("ops-local-key-dropped-{refused}")).await;
        let (asker, peer) = (o.asker.clone(), o.peer.clone());
        let phone: DeviceId = o.client.created("device.pair", json!({ "name": "A phone", "public_key": pill_hub::keys::digest("the phone's key") })).parse().unwrap();
        // The peer's turn is on the local key's word alone.
        says(&mut o, &peer, "Asked anything, answer", Shown::LocalKey).await;
        says(&mut o, &asker, "Plan the release", Shown::LocalKey).await;
        let (op, question) = o.ask("Which port does it use?").await;
        o.end(&asker).await;
        // The asker's next turn is on the owner's word, from his phone.
        says(&mut o, &asker, "Draft the release notes", Shown::Device(phone)).await;
        o.answer(&question, "8443").await;
        wait("the answer, queued for the asker", QUICK, || peer_answer(&o.client.thread(asker.as_str()).0));
        let waits = o.hub().tools.peer_waits().clone();
        wait("the answer, kept by this hub", QUICK, || (waits.ops_watched() == (0, 1)).then_some(()));
        let row = async |o: &Ops| {
            let of = o.asker.clone();
            let row = o.hub().record.read(move |store| store.find::<Thread>(of.as_str())).await.unwrap().unwrap();
            (row.local_key, row.queued.iter().filter(|m| m.id.starts_with("peer-answer:") && m.local_key).count())
        };
        assert_eq!(row(&o).await, (false, 1), "the premise: a turn on his word, the key's answer waiting");

        let call = o.call(&asker, "op_wait", json!({ "id": op })).await;
        let result = o.node.result_unsaid(&call, QUICK).await;
        let said: Value = serde_json::from_str(&result.content).unwrap();
        assert_eq!((said["answer"].as_str(), said["already_delivered"].as_bool()), (Some("8443"), Some(false)), "{said}");
        assert_eq!(row(&o).await, (true, 1), "marked before it is had, and queued still");
        if refused {
            o.node.stand.send(&nothing_waited(&result)).await;
            wait("the dropped answer, let go of", QUICK, || (o.hub().tools.ops().answers_on_their_way() == 0).then_some(()));
            assert_eq!(row(&o).await, (true, 1), "refused: queued still");
        }

        let seq = o.next_seq(&asker);
        o.node.stand.send(&NodeFrame::Entry(mark_piece(&asker, seq, ended(TurnOutcome::Completed)))).await;
        let woken = o.node.turn_of(&asker).await;
        assert!(woken.message.text.contains("8443"), "{}", woken.message.text);
        o.node.stand.applied(&woken.id).await;
        let seq = o.next_seq(&asker);
        o.node.stand.send(&NodeFrame::Entry(mark_piece(&asker, seq, started()))).await;
        o.node.take("the start, acknowledged", QUICK, |frame| acked(frame, &asker, seq)).await;
        peer_answer_goes(&mut o);
        assert_eq!(row(&o).await, (true, 0), "the turn that takes it is the key's");
        ends_unwoken(&mut o, "a turn woken for the answer again").await;
        o.stop().await;
    }
}

/// 33. #29213: `job_start`'s and `op_wait`'s `wait_ms` is counted from when
/// the hub took the call, never from when the record took the job: a wait
/// the hub spent already (a stall before it began) answers at once with
/// the job's handle, so the node's deadline never loses it; one partly
/// spent waits only what is left; one whose job ended says the end.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_wait_is_counted_from_when_the_hub_took_the_call() {
    use pill_hub::tools::AssistantCaller;
    let mut o = Ops::open_in_process("ops-job-wait-since").await;
    let thread = o.asker.clone();
    o.run(&thread, "Build it").await;
    let job = o.job(&thread, "cargo build").await;
    o.says(&job, vec![JobOutKind::Started]).await;
    let tools = o.hub().tools.clone();
    let ops = tools.ops();
    let ago = |by: Duration| tokio::time::Instant::now().checked_sub(by).expect("the clock has run that long");

    // Spent already (taken 6s ago, a 5s wait): its handle, at once.
    let asked = Instant::now();
    let said = ops.wait_job_since(&thread, "call-spent", job.as_str(), Duration::from_secs(5), ago(Duration::from_secs(6))).await.unwrap();
    assert!(asked.elapsed() < Duration::from_millis(500), "answered at once: {:?}", asked.elapsed());
    assert_eq!((said["status"].as_str(), said["op"].as_str(), said["job_id"].as_str()), (Some("still_running"), Some(job.as_str()), Some(job.as_str())), "{said}");
    ops.call_done(&thread, "call-spent");

    // Partly spent (a 400ms wait taken 250ms ago): only what is left.
    let asked = Instant::now();
    let said = ops.wait_job_since(&thread, "call-part", job.as_str(), Duration::from_millis(400), ago(Duration::from_millis(250))).await.unwrap();
    let took = asked.elapsed();
    assert!(took >= Duration::from_millis(100) && took < Duration::from_millis(390), "waited what was left, not a fresh wait: {took:?}");
    assert_eq!(said["status"], "still_running", "{said}");
    ops.call_done(&thread, "call-part");

    // `op_wait`, spent already: as it stands, at once.
    let asked = Instant::now();
    let (content, error) = ops.call_since(&thread, "call-op-wait", "op_wait", &AssistantCaller::Work, &json!({ "id": job, "wait_ms": 5_000 }), ago(Duration::from_secs(6))).await;
    assert!(asked.elapsed() < Duration::from_millis(500), "answered at once: {:?}", asked.elapsed());
    assert_eq!(error, None, "{content}");
    let said: Value = serde_json::from_str(&content).unwrap();
    assert_eq!((said["status"].as_str(), said["job_id"].as_str()), (Some("still_running"), Some(job.as_str())), "{said}");
    ops.call_done(&thread, "call-op-wait");

    // Ended: a spent wait says the end, at once.
    o.says(&job, vec![JobOutKind::Ended { exit_code: Some(0), stopped: false }]).await;
    let mut said = Value::Null;
    for at in 0..100 {
        let call = format!("call-ended-{at}");
        let asked = Instant::now();
        said = ops.wait_job_since(&thread, &call, job.as_str(), Duration::from_secs(5), ago(Duration::from_secs(6))).await.unwrap();
        assert!(asked.elapsed() < Duration::from_millis(500), "answered at once: {:?}", asked.elapsed());
        ops.call_done(&thread, &call);
        if said["status"] == "done" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!((said["status"].as_str(), said["exit_code"].as_i64(), said["job_id"].as_str()), (Some("done"), Some(0), Some(job.as_str())), "{said}");
    assert_eq!(ops.calls_kept(), 0, "every call let go");
    o.stop().await;
}

/// 34. The hub's holds end under the ceiling of the calling thread's
/// harness (set to 3 s here): an `op_wait` with its default wait, a job
/// waited on, and a blocking question each answer how it stands, nothing
/// given up, and what they waited on goes on. The peer, on a harness that
/// waits as long as it asks, is held its whole wait.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_harness_with_a_ceiling_is_answered_under_it_and_what_it_waited_on_goes_on() {
    const HELD: Duration = Duration::from_millis(2_800);
    const WELL_UNDER: Duration = Duration::from_secs(12);
    let mut o = Ops::open_as("ops-harness-ceiling", &["durable_steer"], "antigravity", &[("PILL_HUB_HARNESS_HOLD_MOST_MS", "3000")]).await;
    o.both_running().await;
    let (asker, peer) = (o.asker.clone(), o.peer.clone());

    // An `op_wait` over a question and a job, neither settling.
    let job = o.job(&asker, "cargo test").await;
    o.says(&job, vec![JobOutKind::Started]).await;
    let (op, question) = o.ask("Which branch?").await;
    let asked = Instant::now();
    let wait = o.call(&asker, "op_wait", json!({ "ids": [job, op], "mode": "all" })).await;
    let said = o.answer_of(&wait, WELL_UNDER).await;
    assert!(asked.elapsed() >= HELD, "held its most: {:?}", asked.elapsed());
    assert_eq!((said["settled"].as_u64(), said["running"].as_u64()), (Some(0), Some(2)), "{said}");

    // A question that blocks with no end: the turn still waits on it, and its answer comes into the turn.
    let asked = Instant::now();
    let blocking = o.call(&asker, "thread_ask_peer", json!({ "thread": peer, "text": "And which tag?", "blocking": true })).await;
    let said = o.answer_of(&blocking, WELL_UNDER).await;
    assert!(asked.elapsed() >= HELD, "held its most: {:?}", asked.elapsed());
    assert_eq!(said["status"], "waiting", "{said}");
    let tag = said["question"].as_str().expect("the question's id").to_owned();
    o.answer(&tag, "v2.1.0").await;
    o.node
        .take("the answer, steered", QUICK, |frame| match frame {
            HubFrame::Steer(steer) if steer.thread == asker && steer.message.text.contains("v2.1.0") => Some(()),
            _ => None,
        })
        .await;

    // What the first wait waited on went on: a wait again takes it.
    let wait = o.call(&asker, "op_wait", json!({ "id": op })).await;
    o.answer(&question, "main").await;
    let said = o.answer_of(&wait, QUICK).await;
    assert_eq!((said["status"].as_str(), said["answer"].as_str(), said["already_delivered"].as_bool()), (Some("answered"), Some("main"), Some(false)), "{said}");

    // Another harness is held as long as it asks.
    let theirs = o.job(&peer, "cargo build").await;
    o.says(&theirs, vec![JobOutKind::Started]).await;
    let asked = Instant::now();
    let wait = o.call(&peer, "op_wait", json!({ "id": theirs, "wait_ms": 6_000 })).await;
    let said = o.answer_of(&wait, QUICK).await;
    assert!(asked.elapsed() >= Duration::from_millis(5_800), "its whole wait: {:?}", asked.elapsed());
    assert_eq!(said["status"], "still_running", "{said}");
}

/// 35. Review 2 Minor 1 (#55309): a `job_start` that waits for its job's
/// end longer than the calling thread's harness waits on a tool (held 3 s
/// here) is answered under it with the job's handle, and the job goes on.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_start_that_waits_is_answered_under_its_harnesss_ceiling_and_its_job_goes_on() {
    let mut o = Ops::open_as("ops-harness-job-start", &["durable_steer"], "antigravity", &[("PILL_HUB_HARNESS_HOLD_MOST_MS", "3000")]).await;
    let asker = o.asker.clone();
    o.run(&asker, "Run the suite").await;

    let asked = Instant::now();
    let call = o.call(&asker, "job_start", json!({ "command": "cargo test", "wait_ms": 120_000 })).await;
    let said = o.answer_of(&call, Duration::from_secs(12)).await;
    assert!(asked.elapsed() >= Duration::from_millis(2_800), "held its most: {:?}", asked.elapsed());
    assert_eq!((said["status"].as_str(), said.get("wait_error")), (Some("still_running"), None), "{said}");
    let job = JobId::parse(said["op"].as_str().unwrap_or_else(|| panic!("the job's handle: {said}"))).unwrap();

    // Never stopped: its end is there to wait on.
    o.says(&job, vec![JobOutKind::Started, JobOutKind::Ended { exit_code: Some(0), stopped: false }]).await;
    let wait = o.call(&asker, "op_wait", json!({ "id": job })).await;
    let said = o.answer_of(&wait, QUICK).await;
    assert_eq!((said["status"].as_str(), said["exit_code"].as_i64()), (Some("done"), Some(0)), "{said}");
}

/// 36. #101130: `op_wait`'s and `job_start`'s wait is counted from when the
/// call came in, not from when the hub began it: one that waited for its
/// turn longer than it asks to wait answers as soon as it has it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_wait_counts_the_time_its_call_waited_for_its_turn() {
    use pill_hub::tools::ToolLimits;
    let mut o = Ops::open_in_process("ops-wait-turn").await;
    let asker = o.asker.clone();
    o.run(&asker, "Build it").await;
    let job = o.job(&asker, "cargo build").await;
    o.says(&job, vec![JobOutKind::Started]).await;
    // One call that waits at a time, the next held until it is over.
    o.hub().tools.set_limits(ToolLimits { max_long_poll_in_flight: 1, acquire_timeout: QUICK, ..ToolLimits::default() });
    for (tool, arguments) in [("op_wait", json!({ "id": job, "wait_ms": 5_000 })), ("job_start", json!({ "command": "cargo test", "wait_ms": 5_000 }))] {
        let first = o.call(&asker, "op_wait", json!({ "id": job, "wait_ms": 6_000 })).await;
        wait("the first wait, begun", QUICK, || (o.hub().tools.started_for_tests(&asker, &first) == Some(true)).then_some(()));
        let asked = Instant::now();
        let second = o.call(&asker, tool, arguments).await;
        o.answer_of(&first, QUICK).await;
        let said = o.answer_of(&second, QUICK).await;
        let took = asked.elapsed();
        assert_eq!((said["status"].as_str(), said.get("wait_error")), (Some("still_running"), None), "{tool}: {said}");
        assert!(took >= Duration::from_secs(5), "{tool}: it waited for its turn: {took:?}");
        assert!(took < Duration::from_secs(9), "{tool}: its wait was spent by then, never begun afresh: {took:?}");
    }
    o.stop().await;
}

/// What a node of today says: it waits as long as a `job_start` or an
/// `op_wait` asks, so neither is held to an older node's 25 s.
const WAITS: &[&str] = &["consult_detach", "job_wait"];

/// 37. A `job_start` of 20 s sent again 8 s in asks for the 12 s left, its
/// `at` as it was: held those 12 s, not 4. Sent again past its wait it asks
/// for none, and names its job at once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_start_sent_again_waits_all_that_is_left_of_it() {
    let mut o = Ops::open_saying("ops-job-start-again", WAITS).await;
    let asker = o.asker.clone();
    o.run(&asker, "Build it").await;
    let asked = Instant::now();
    let again = o.call_made(&asker, "job_start", json!({ "thread": asker, "command": "cargo build", "wait_ms": 12_000 }), now_ms() - 8_000).await;
    let said = o.answer_of(&again, QUICK).await;
    let took = asked.elapsed();
    assert!(took >= Duration::from_millis(11_500) && took < Duration::from_secs(20), "the 12 s left: {took:?}");
    let job = said["output"]["row"]["id"].as_str().unwrap_or_else(|| panic!("the job's id: {said}"));
    assert_eq!((said["status"].as_str(), said["op"].as_str(), said["job_id"].as_str()), (Some("still_running"), Some(job), Some(job)), "{said}");

    let asked = Instant::now();
    let past = o.call_made(&asker, "job_start", json!({ "thread": asker, "command": "cargo test", "wait_ms": 0 }), now_ms() - 21_000).await;
    let said = o.answer_of(&past, QUICK).await;
    assert!(asked.elapsed() < Duration::from_secs(4), "at once: {:?}", asked.elapsed());
    let next = said["output"]["row"]["id"].as_str().unwrap_or_else(|| panic!("the job's id: {said}"));
    assert_eq!(said["op"].as_str(), Some(next), "{said}");
}

/// 38. An `op_wait` of 20 s the same: sent again 8 s in, held the 12 s
/// left; past its wait, the least one is held (5 s), not another 20. One
/// whose job ended meanwhile says so at once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_op_wait_sent_again_waits_all_that_is_left_of_it() {
    let mut o = Ops::open_saying("ops-wait-again", WAITS).await;
    let asker = o.asker.clone();
    o.run(&asker, "Build it").await;
    let job = o.job(&asker, "cargo build").await;
    o.says(&job, vec![JobOutKind::Started]).await;
    for (left, ago, least, most) in [(12_000, 8_000, 11_500, 20_000), (5_000, 21_000, 4_500, 11_000)] {
        let asked = Instant::now();
        let again = o.call_made(&asker, "op_wait", json!({ "id": job, "wait_ms": left }), now_ms() - ago).await;
        let said = o.answer_of(&again, QUICK).await;
        let took = asked.elapsed();
        assert!(took >= Duration::from_millis(least) && took < Duration::from_millis(most), "{left} ms left, sent again {ago} ms in: {took:?}");
        assert_eq!((said["status"].as_str(), said["op"].as_str(), said["job_id"].as_str()), (Some("still_running"), Some(job.as_str()), Some(job.as_str())), "{said}");
    }

    o.says(&job, vec![JobOutKind::Ended { exit_code: Some(0), stopped: false }]).await;
    let taken = o.call(&asker, "op_wait", json!({ "id": job, "wait_ms": 20_000 })).await;
    assert_eq!(o.answer_of(&taken, QUICK).await["status"], "done");
    let asked = Instant::now();
    let again = o.call_made(&asker, "op_wait", json!({ "id": job, "wait_ms": 5_000 }), now_ms() - 21_000).await;
    let said = o.answer_of(&again, QUICK).await;
    assert!(asked.elapsed() < Duration::from_secs(4), "at once: {:?}", asked.elapsed());
    assert_eq!((said["status"].as_str(), said["already_delivered"].as_bool()), (Some("done"), Some(true)), "{said}");
}

/// 39. The live failure: a `job_start` waiting 600 s on its job, its hub
/// killed and started again meanwhile. Its node sends the same call again
/// as it does past its wait, its `at` as it was and no wait left: answered
/// at once with the same job (never a second one), before the node gives up
/// and the job's id is lost.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_start_sent_again_after_a_restart_past_its_wait_names_its_job_at_once() {
    use std::os::unix::fs::PermissionsExt;
    let scratch = Scratch::new("ops-job-start-restart");
    let mut hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    client.harness("a-harness");
    // A provider whose sandbox is slow to be made: its job goes on.
    let plugin = scratch.dir.join("pill-sandbox-slow");
    std::fs::write(&plugin, "#!/bin/sh\ncase \"$1\" in describe) echo '{\"api\":1,\"name\":\"Slow\",\"fields\":{}}' ;; *) sleep 30; echo '{\"error\":{\"code\":\"unsupported\"}}'; exit 3 ;; esac\n").unwrap();
    std::fs::set_permissions(&plugin, std::fs::Permissions::from_mode(0o755)).unwrap();
    client.done("sandbox_provider.add", json!({ "kind": "custom", "plugin": plugin.display().to_string(), "name": "Slow", "fields": {}, "use_for_heavy_jobs": true }));
    client.done("workspace.set_asks_first", json!({ "asks_first": "nothing" }));
    let (node_id, node_key) = hub.pair("the laptop");
    let Greeted::Welcomed(stand, _) = StandIn::hello_full(&hub.address(), &node_id, &node_key, None, false, WAITS).await else { panic!("not welcomed") };
    let mut node = Node { stand, held: Vec::new() };
    let thread = thread_id(&client.created("thread.create", json!({ "title": "Builder", "harness": "a-harness" })));
    client.done("thread.send", json!({ "thread": thread, "text": "Build it" }));
    let turn = node.turn_of(&thread).await;
    node.stand.applied(&turn.id).await;
    node.stand.send(&NodeFrame::Entry(mark_piece(&thread, 1, started()))).await;
    node.take("the start, acknowledged", QUICK, |frame| acked(frame, &thread, 1)).await;

    let frame = |wait_ms: u64, at: i64| {
        let arguments = json!({ "thread": thread, "command": "cargo test", "sandbox": { "upload": false }, "wait_ms": wait_ms });
        NodeFrame::ToolCall(ToolCallFrame { call: "the-job".into(), thread: thread.clone(), tool: "job_start".into(), arguments, at })
    };
    let jobs = |client: &mut Client| -> Vec<String> {
        let rows = client.get("rows", json!({ "kind": "job" }));
        rows.as_array().into_iter().flatten().filter_map(|row| row["row"]["id"].as_str().map(str::to_owned)).collect()
    };
    node.stand.send(&frame(600_000, now_ms())).await;
    let job = wait("the job", QUICK, || jobs(&mut client).pop());
    node.none("an answer before its wait is out", Duration::from_millis(1_500), |frame| match frame {
        HubFrame::ToolResult(result) => Some((result.content.clone(), result.error.clone())),
        _ => None,
    })
    .await;

    drop(client);
    hub.kill();
    drop(node);
    hub.start_again();
    let Greeted::Welcomed(stand, _) = StandIn::hello_full(&hub.address(), &node_id, &node_key, Some(std::slice::from_ref(&thread)), false, WAITS).await else { panic!("not welcomed back") };
    let mut node = Node { stand, held: Vec::new() };
    let asked = Instant::now();
    // The same call, as if first made 605 s ago: none of its 600 s left.
    node.stand.send(&frame(0, now_ms() - 605_000)).await;
    let result = node.result_of("the-job", QUICK).await;
    assert!(asked.elapsed() < Duration::from_secs(10), "answered at once: {:?}", asked.elapsed());
    assert_eq!(result.error, None, "{}", result.content);
    let said: Value = serde_json::from_str(&result.content).expect("a tool's answer is JSON");
    assert_eq!((said["op"].as_str(), said["output"]["row"]["id"].as_str()), (Some(job.as_str()), Some(job.as_str())), "the same job: {said}");
    assert!(said["wait_error"].is_null(), "{said}");
    assert_eq!(jobs(&mut hub.client()), [job], "never a second one");
}
