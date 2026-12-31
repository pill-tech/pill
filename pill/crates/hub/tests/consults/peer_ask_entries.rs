//! What a question between two threads shows in each transcript (Slice 2):
//! the hub says an [`EntryBody::PeerAsk`] on the asker (outgoing) and on
//! the thread asked (incoming), in place under `peer_ask:<question>`, and
//! on the asker an [`EntryBody::PeerAnswer`] under `peer_answer:<question>`
//! for an answer nobody waited for, end to end through the hub's runner and
//! tools with a stand-in node (saying `thread_entry`) running both threads:
//!
//! 1. A blocking question answered in time: waiting, then answered in
//!    place, on both threads; no answer of its own.
//! 2. A blocking question out of time: timed out, and the late answer shows
//!    as an answer of its own (`late`).
//! 3. A question that does not block: sent, and its answer into the
//!    running turn shows as an answer of its own (`async`).
//! 4. A question that wakes a peer at rest says so on both threads; an
//!    answer that wakes the asker at rest shows as `woke`.
//! 5. A peer that ends without answering: the asker's entry ends with why
//!    (never the peer's id), blocking or not, and so does the peer's own.
//! 6. What could not be said while the node was away is said when it is
//!    back; no entry goes to a thread not in the question; a node that does
//!    not say `thread_entry` is sent none. A thread that never ran gets its
//!    entry only once it is made on the node.
//! 7. The asker archived mid-question: the peer's entry is settled, closed,
//!    as no longer waited for.
//! 8. A peer that answers by the asking thread's id (its one open
//!    question from that thread): both entries settle as answered.
//! 9. A wait longer than one call: the asker's entry stays waiting across
//!    the call that held its most, and settles answered in place once the
//!    same question asked again is answered, counting the whole wait.
//!    Asked again not blocking, the wait stops: the entry times out and
//!    the later answer arrives late.
//! 10. An answer between two calls of one wait (the call that held its
//!     most came back `waiting`, the next not made yet): it goes into the
//!     running turn, and the asker's entry settles answered in place, never
//!     timed out, with no answer of its own.
//! 11. A blocking question that spans a hub restart (#4323 P2-3, Review 1
//!     P2-1): the asker's waiting entry left by the hub before is taken up
//!     while the record still waits on it (the node sent the call again),
//!     and answered in place, whether the answer comes after the new hub
//!     looks for what was left or before, and told once even as it crosses
//!     the call sent again; one whose entry never reached the transcript
//!     shows its answer as `late`; with nothing waiting on it any more, it
//!     closes as no longer waited for. With a wait longer than one call (#12652
//!     P2-1): an answer between two calls of the wait taken up settles it
//!     answered in place, with no answer of its own; and one timed out after
//!     it was taken up, asked again by its turn, waits again and settles
//!     answered in place.
//!
//! Run with `cargo test -p pill-hub --test consults peer_ask_entries::`.

use crate::common;

use std::collections::HashMap;
use std::time::{Duration, Instant};

use common::*;
use pill_proto::transcript::{EntryBody, PeerArrival, PeerAskState, PeerDirection};
use pill_proto::wire::{EntryFrame, HubFrame, NodeFrame, StartTurn, Steer, ThreadEntryOrder, ToolCallFrame, ToolResult, TurnOutcome};
use pill_proto::{Millis, ThreadId};
use serde_json::{json, Value};

const QUICK: Duration = Duration::from_secs(30);
const ENTRIES: &[&str] = &["durable_steer", "thread_entry"];
const OLDER: &[&str] = &["durable_steer"];

/// The stand-in node, keeping every frame it was sent that a test did not
/// take yet.
struct Node {
    line: Option<StandIn>,
    held: Vec<HubFrame>,
    /// Each thread's `CreateThread` and `ThreadEntry`, in the order the
    /// node was sent them.
    seen: Vec<(&'static str, ThreadId)>,
}

impl Node {
    fn new(stand: StandIn) -> Node {
        Node { line: Some(stand), held: Vec::new(), seen: Vec::new() }
    }

    fn stand(&mut self) -> &mut StandIn {
        self.line.as_mut().expect("the node is connected")
    }

    /// Notes the frames whose order a test asks after.
    fn saw(&mut self, frame: &HubFrame) {
        match frame {
            HubFrame::CreateThread(create) => self.seen.push(("create", create.thread.clone())),
            HubFrame::ThreadEntry(order) => self.seen.push(("entry", order.thread.clone())),
            _ => {}
        }
    }

    /// Where the first of `kind` for `thread` came, in what the node was
    /// sent.
    fn first(&self, kind: &str, thread: &ThreadId) -> Option<usize> {
        self.seen.iter().position(|(k, of)| *k == kind && of == thread)
    }

    async fn take<T>(&mut self, what: &str, within: Duration, mut pick: impl FnMut(&HubFrame) -> Option<T>) -> T {
        if let Some(at) = self.held.iter().position(|frame| pick(frame).is_some()) {
            let frame = self.held.remove(at);
            return pick(&frame).expect("picked once already");
        }
        let deadline = Instant::now() + within;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let frame = self.stand().next(left).await.unwrap_or_else(|why| panic!("waiting for {what}: {why}"));
            self.saw(&frame);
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
                self.stand().applied(&id).await;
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
            let Ok(frame) = self.stand().next(left).await else { return };
            self.saw(&frame);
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

    async fn steer_of(&mut self, thread: &ThreadId, holding: &str) -> Steer {
        self.take("a steer", QUICK, |frame| match frame {
            HubFrame::Steer(steer) if &steer.thread == thread && steer.message.text.contains(holding) => Some(steer.clone()),
            _ => None,
        })
        .await
    }

    async fn result_of(&mut self, call: &str, within: Duration) -> ToolResult {
        self.take("a tool's result", within, |frame| match frame {
            HubFrame::ToolResult(result) if result.call == call => Some(result.clone()),
            _ => None,
        })
        .await
    }

    /// The question entry said on `thread` in `state`.
    async fn ask_entry(&mut self, thread: &ThreadId, state: PeerAskState) -> (ThreadEntryOrder, Ask) {
        let what = format!("a question's entry, {state:?}");
        self.take(&what, QUICK, |frame| match frame {
            HubFrame::ThreadEntry(order) if &order.thread == thread && order.key.starts_with("peer_ask:") => {
                let ask = Ask::of(&order.entry)?;
                (ask.state == state).then(|| (order.clone(), ask))
            }
            _ => None,
        })
        .await
    }

    /// The question entry said on `thread` for `question` (its words) in
    /// `state`.
    async fn ask_entry_of(&mut self, thread: &ThreadId, question: &str, state: PeerAskState) -> (ThreadEntryOrder, Ask) {
        let what = format!("{question:?}'s entry, {state:?}");
        self.take(&what, QUICK, |frame| match frame {
            HubFrame::ThreadEntry(order) if &order.thread == thread && order.key.starts_with("peer_ask:") => {
                let ask = Ask::of(&order.entry)?;
                (ask.state == state && ask.question == question).then(|| (order.clone(), ask))
            }
            _ => None,
        })
        .await
    }

    /// The answer entry said on `thread`.
    async fn answer_entry(&mut self, thread: &ThreadId) -> (ThreadEntryOrder, Answer) {
        self.take("an answer's entry", QUICK, |frame| match frame {
            HubFrame::ThreadEntry(order) if &order.thread == thread && order.key.starts_with("peer_answer:") => Some((order.clone(), Answer::of(&order.entry)?)),
            _ => None,
        })
        .await
    }

    /// No answer entry is said on `thread` within `within`.
    async fn no_answer_entry(&mut self, thread: &ThreadId, within: Duration) {
        let thread = thread.clone();
        self.none("an answer's entry", within, |frame| match frame {
            HubFrame::ThreadEntry(order) if order.thread == thread && order.key.starts_with("peer_answer:") => Some(order.clone()),
            _ => None,
        })
        .await;
    }
}

/// A [`EntryBody::PeerAsk`], read out.
#[derive(Clone, Debug)]
struct Ask {
    ask_id: String,
    direction: PeerDirection,
    peer_thread: ThreadId,
    peer_label: String,
    question: String,
    blocking: bool,
    asked_at: Option<Millis>,
    wait_ms: Option<u64>,
    woke: bool,
    state: PeerAskState,
    answer: Option<String>,
    answered_at: Option<Millis>,
}

impl Ask {
    fn of(entry: &EntryBody) -> Option<Ask> {
        let EntryBody::PeerAsk { ask_id, direction, peer_thread, peer_label, question, blocking, asked_at, wait_ms, woke, state, answer, answered_at, .. } = entry else { return None };
        Some(Ask {
            ask_id: ask_id.clone(),
            direction: *direction,
            peer_thread: peer_thread.clone(),
            peer_label: peer_label.clone(),
            question: question.clone(),
            blocking: *blocking,
            asked_at: *asked_at,
            wait_ms: *wait_ms,
            woke: *woke,
            state: *state,
            answer: answer.clone(),
            answered_at: *answered_at,
        })
    }
}

/// A [`EntryBody::PeerAnswer`], read out.
#[derive(Clone, Debug)]
struct Answer {
    ask_id: String,
    peer_thread: ThreadId,
    peer_label: String,
    arrival: PeerArrival,
    answer: String,
}

impl Answer {
    fn of(entry: &EntryBody) -> Option<Answer> {
        let EntryBody::PeerAnswer { ask_id, peer_thread, peer_label, arrival, answer } = entry else { return None };
        Some(Answer { ask_id: ask_id.clone(), peer_thread: peer_thread.clone(), peer_label: peer_label.clone(), arrival: *arrival, answer: answer.clone() })
    }
}

/// A hub, its member's client, and one node running `Asker` and `Peer`.
struct Peers {
    _scratch: Scratch,
    hub: HubProcess,
    client: Client,
    node: Node,
    asker: ThreadId,
    peer: ThreadId,
    seqs: HashMap<ThreadId, u64>,
    calls: usize,
    node_id: String,
    node_key: String,
    features: &'static [&'static str],
}

impl Peers {
    async fn open(name: &str, features: &'static [&'static str]) -> Peers {
        Peers::open_with(name, features, &[]).await
    }

    /// As [`Peers::open`], the hub started with `env`.
    async fn open_with(name: &str, features: &'static [&'static str], env: &[(&str, &str)]) -> Peers {
        let scratch = Scratch::new(name);
        let hub = HubProcess::start(&scratch.dir, env);
        let mut client = hub.client();
        client.harness("a-harness");
        let (node_id, node_key) = hub.pair("the laptop");
        let stand = hello(&hub, &node_id, &node_key, features).await;
        let asker = thread_id(&client.created("thread.create", json!({ "title": "Asker", "harness": "a-harness" })));
        let peer = thread_id(&client.created("thread.create", json!({ "title": "Peer", "harness": "a-harness" })));
        Peers { _scratch: scratch, hub, client, node: Node::new(stand), asker, peer, seqs: HashMap::new(), calls: 0, node_id, node_key, features }
    }

    /// The node's line goes.
    async fn away(&mut self) {
        if let Some(line) = self.node.line.take() {
            line.close().await;
        }
        self.node.held.clear();
    }

    /// The node's line comes back, saying which threads' turns still run
    /// on it.
    async fn back_live(&mut self, live: &[ThreadId]) {
        let stand = match StandIn::hello_full(&self.hub.address(), &self.node_id, &self.node_key, Some(live), false, self.features).await {
            Greeted::Welcomed(node, _) => node,
            Greeted::Refused(why) => panic!("not welcomed: {why}"),
        };
        self.node = Node::new(stand);
    }

    /// The node writes an entry the hub said into its thread's transcript,
    /// under `block`, as a real node does, and the hub has it.
    async fn echo(&mut self, order: &ThreadEntryOrder, block: u64) {
        let thread = order.thread.clone();
        let seq = self.next_seq(&thread);
        let piece = EntryFrame { thread: thread.clone(), seq, at: now_ms(), block, open: order.open, entry: Some(order.entry.clone()), detail: None, turn: None, ask: None, retract: false };
        self.node.stand().send(&NodeFrame::Entry(piece)).await;
        self.node.take("the entry, acknowledged", QUICK, |frame| acked(frame, &thread, seq)).await;
    }

    /// The node sends a call again, as it does for every call it still
    /// waits on when it is back.
    async fn call_again(&mut self, thread: &ThreadId, call: &str, tool: &str, arguments: Value) {
        self.node.stand().send(&NodeFrame::ToolCall(ToolCallFrame { call: call.to_owned(), thread: thread.clone(), tool: tool.into(), arguments, at: now_ms() })).await;
    }

    /// The node's line comes back.
    async fn back(&mut self) {
        let stand = hello(&self.hub, &self.node_id, &self.node_key, self.features).await;
        self.node = Node::new(stand);
    }

    async fn run(&mut self, thread: &ThreadId, text: &str) -> StartTurn {
        self.client.done("thread.send", json!({ "thread": thread, "text": text }));
        let turn = self.node.turn_of(thread).await;
        self.begin(thread, &turn).await;
        turn
    }

    async fn begin(&mut self, thread: &ThreadId, turn: &StartTurn) {
        self.node.stand().applied(&turn.id).await;
        let seq = self.next_seq(thread);
        self.node.stand().send(&NodeFrame::Entry(mark_piece(thread, seq, started()))).await;
        self.node.take("the start, acknowledged", QUICK, |frame| acked(frame, thread, seq)).await;
    }

    async fn end(&mut self, thread: &ThreadId) {
        let seq = self.next_seq(thread);
        self.node.stand().send(&NodeFrame::Entry(mark_piece(thread, seq, ended(TurnOutcome::Completed)))).await;
        self.client.at_rest(thread.as_str(), seq - 1, SOON);
    }

    fn next_seq(&mut self, thread: &ThreadId) -> u64 {
        let seq = self.seqs.entry(thread.clone()).or_insert(0);
        *seq += 1;
        *seq
    }

    async fn call(&mut self, thread: &ThreadId, tool: &str, arguments: Value) -> String {
        self.calls += 1;
        let call = format!("call-{}", self.calls);
        self.node.stand().send(&NodeFrame::ToolCall(ToolCallFrame { call: call.clone(), thread: thread.clone(), tool: tool.into(), arguments, at: now_ms() })).await;
        call
    }

    async fn answer_of(&mut self, call: &str, within: Duration) -> Value {
        let result = self.node.result_of(call, within).await;
        assert_eq!(result.error, None, "{call} failed");
        serde_json::from_str(&result.content).expect("a tool's answer is JSON")
    }

    /// The asker asks the peer: the call's id.
    async fn ask(&mut self, arguments: Value) -> String {
        let (asker, peer) = (self.asker.clone(), self.peer.clone());
        let mut arguments = arguments;
        arguments["thread"] = json!(peer);
        self.call(&asker, "thread_ask_peer", arguments).await
    }

    /// The peer answers `question`.
    async fn answer(&mut self, question: &str, text: &str) {
        let peer = self.peer.clone();
        let call = self.call(&peer, "thread_answer_peer", json!({ "question": question, "text": text })).await;
        let answer = self.answer_of(&call, QUICK).await;
        assert_eq!(answer["output"]["kind"], "done", "{answer}");
    }
}

async fn hello(hub: &HubProcess, id: &str, key: &str, features: &[&str]) -> StandIn {
    match StandIn::hello_full(&hub.address(), id, key, None, false, features).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    }
}

/// Both threads' entries begin as they should: the asker's names the peer,
/// the peer's names the asker; the question, its start and whether it
/// blocks are the same on both.
fn both_begun(out: &Ask, inc: &Ask, asker: &ThreadId, peer: &ThreadId, question: &str, blocking: bool) {
    assert_eq!((out.direction, &out.peer_thread, out.peer_label.as_str()), (PeerDirection::Outgoing, peer, "Peer"), "{out:?}");
    assert_eq!((inc.direction, &inc.peer_thread, inc.peer_label.as_str()), (PeerDirection::Incoming, asker, "Asker"), "{inc:?}");
    assert_eq!(out.ask_id, inc.ask_id, "one question, one id");
    assert!(out.ask_id.len() > 4, "the record's question id: {out:?}");
    assert_eq!((out.question.as_str(), inc.question.as_str()), (question, question));
    assert_eq!((out.blocking, inc.blocking), (blocking, blocking));
    assert!(out.asked_at.is_some() && out.asked_at == inc.asked_at, "its start on both: {out:?} {inc:?}");
    assert_eq!(inc.wait_ms, None, "the peer is not told how long the asker waits");
    assert_eq!((out.answer.as_ref(), out.answered_at, inc.answer.as_ref(), inc.answered_at), (None, None, None, None));
}

/// 1. A blocking question answered in time: waiting on both threads, then
/// answered in place on both, its start kept; no answer of its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_blocking_question_answered_in_time_is_answered_in_place_on_both_threads() {
    let mut p = Peers::open("peer-entries-sync", ENTRIES).await;
    let (asker, peer) = (p.asker.clone(), p.peer.clone());
    p.run(&peer, "Work on the parser").await;
    p.run(&asker, "Plan the release").await;

    let call = p.ask(json!({ "text": "Which port does it use?", "blocking": true, "wait": 60_000 })).await;
    let (out_order, out) = p.node.ask_entry(&asker, PeerAskState::Waiting).await;
    let (in_order, inc) = p.node.ask_entry(&peer, PeerAskState::Waiting).await;
    both_begun(&out, &inc, &asker, &peer, "Which port does it use?", true);
    assert_eq!(out.wait_ms, Some(60_000), "how long the asker waits");
    assert!(!out.woke && !inc.woke, "the peer was running: nobody woken");
    assert!(out_order.open && in_order.open, "both still to change");
    assert_eq!(out_order.key, format!("peer_ask:{}", out.ask_id));
    assert_eq!(in_order.key, out_order.key, "the same key, each on its own thread");
    p.node.steer_of(&peer, "Which port does it use?").await;

    p.answer(&out.ask_id, "8443").await;
    let answer = p.answer_of(&call, QUICK).await;
    assert_eq!(answer["status"], "answered", "the call is as it was: {answer}");
    let (done_order, done) = p.node.ask_entry(&asker, PeerAskState::Answered).await;
    assert_eq!((done.answer.as_deref(), done.asked_at, done.wait_ms), (Some("8443"), out.asked_at, Some(60_000)), "in place, its start kept: {done:?}");
    assert!(done.answered_at.is_some() && !done_order.open, "settled: {done:?}");
    assert_eq!(done_order.key, out_order.key);
    let (in_done_order, in_done) = p.node.ask_entry(&peer, PeerAskState::Answered).await;
    assert_eq!((in_done.answer.as_deref(), in_done.asked_at), (Some("8443"), inc.asked_at));
    assert!(!in_done_order.open);
    p.node.no_answer_entry(&asker, Duration::from_millis(1_500)).await;
}

/// 2. A blocking question out of time: the asker's entry times out, and
/// the late answer shows as an answer of its own, `late`; the peer's entry
/// is answered.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_blocking_question_out_of_time_times_out_and_its_late_answer_arrives_late() {
    let mut p = Peers::open("peer-entries-late", ENTRIES).await;
    let (asker, peer) = (p.asker.clone(), p.peer.clone());
    p.run(&peer, "Work on the parser").await;
    p.run(&asker, "Plan the release").await;

    let call = p.ask(json!({ "text": "Which port does it use?", "blocking": true, "wait": 1_500 })).await;
    let (_, out) = p.node.ask_entry(&asker, PeerAskState::Waiting).await;
    let answer = p.answer_of(&call, Duration::from_secs(8)).await;
    assert_eq!(answer["status"], "waited", "{answer}");
    let (timed_order, timed) = p.node.ask_entry(&asker, PeerAskState::TimedOut).await;
    assert_eq!((timed.ask_id.as_str(), timed.asked_at, timed.answer.as_ref()), (out.ask_id.as_str(), out.asked_at, None));
    assert!(timed_order.open, "an answer may still come");

    p.answer(&out.ask_id, "8443").await;
    p.node.steer_of(&asker, "8443").await;
    let (late_order, late) = p.node.answer_entry(&asker).await;
    assert_eq!((late.ask_id.as_str(), late.arrival, late.answer.as_str()), (out.ask_id.as_str(), PeerArrival::Late, "8443"), "{late:?}");
    assert_eq!((&late.peer_thread, late.peer_label.as_str()), (&peer, "Peer"));
    assert_eq!(late_order.key, format!("peer_answer:{}", out.ask_id));
    // The question itself stays as it was, no longer open.
    let closed = p
        .node
        .take("the asker's entry, closed", QUICK, |frame| match frame {
            HubFrame::ThreadEntry(order) if order.thread == asker && order.key == timed_order.key && !order.open => Ask::of(&order.entry),
            _ => None,
        })
        .await;
    assert_eq!(closed.state, PeerAskState::TimedOut);
    let (_, inc) = p.node.ask_entry(&peer, PeerAskState::Answered).await;
    assert_eq!(inc.answer.as_deref(), Some("8443"));
}

/// 3. A question that does not block: sent, and its answer into the
/// running turn shows as an answer of its own, `async`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_question_sent_without_waiting_has_its_answer_arrive_at_the_next_step() {
    let mut p = Peers::open("peer-entries-async", ENTRIES).await;
    let (asker, peer) = (p.asker.clone(), p.peer.clone());
    p.run(&peer, "Work on the parser").await;
    p.run(&asker, "Plan the release").await;

    let call = p.ask(json!({ "text": "Is the parser done?" })).await;
    let sent = p.answer_of(&call, QUICK).await;
    assert_eq!(sent["output"]["kind"], "peer_asked", "the call is as it was: {sent}");
    let (out_order, out) = p.node.ask_entry(&asker, PeerAskState::Sent).await;
    let (_, inc) = p.node.ask_entry(&peer, PeerAskState::Waiting).await;
    both_begun(&out, &inc, &asker, &peer, "Is the parser done?", false);
    assert_eq!(out.wait_ms, None, "nobody waits");
    assert!(out_order.open);
    assert_eq!(sent["output"]["question"], json!(out.ask_id));

    p.answer(&out.ask_id, "Yes, merged").await;
    p.node.steer_of(&asker, "Yes, merged").await;
    let (_, back) = p.node.answer_entry(&asker).await;
    assert_eq!((back.arrival, back.answer.as_str()), (PeerArrival::Async, "Yes, merged"));
    let (_, inc) = p.node.ask_entry(&peer, PeerAskState::Answered).await;
    assert_eq!(inc.answer.as_deref(), Some("Yes, merged"));
}

/// 4. A question to a peer at rest wakes it, said on both threads; its
/// answer, once the asking turn is over, wakes the asker and shows as
/// `woke`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn waking_a_peer_and_waking_the_asker_are_both_said() {
    let mut p = Peers::open("peer-entries-woke", ENTRIES).await;
    let (asker, peer) = (p.asker.clone(), p.peer.clone());
    p.run(&asker, "Plan the release").await;

    let call = p.ask(json!({ "text": "Which branch are you on?" })).await;
    let _ = p.answer_of(&call, QUICK).await;
    let (_, out) = p.node.ask_entry(&asker, PeerAskState::Sent).await;
    let (_, inc) = p.node.ask_entry(&peer, PeerAskState::Waiting).await;
    both_begun(&out, &inc, &asker, &peer, "Which branch are you on?", false);
    assert!(out.woke && inc.woke, "the peer was at rest: woken to answer");
    let woke = p.node.turn_of(&peer).await;
    // The peer had never run: its entry was kept until it was made on the
    // node, and reaches the node behind what makes it there, which a real
    // node needs to write it.
    let made = p.node.first("create", &peer).expect("the peer made on the node");
    let entry = p.node.first("entry", &peer).expect("the peer's entry");
    assert!(made < entry, "CreateThread before the peer's first entry: {:?}", p.node.seen);
    p.begin(&peer, &woke).await;

    // The asking turn ends first: the answer wakes the asker.
    p.end(&asker).await;
    p.answer(&out.ask_id, "release/2.4").await;
    let back = p.node.turn_of(&asker).await;
    assert!(back.message.text.contains("release/2.4"), "the asker is woken as before");
    let (_, answer) = p.node.answer_entry(&asker).await;
    assert_eq!((answer.ask_id.as_str(), answer.arrival, answer.answer.as_str()), (out.ask_id.as_str(), PeerArrival::Woke, "release/2.4"));
    let (_, inc) = p.node.ask_entry(&peer, PeerAskState::Answered).await;
    assert!(inc.woke);
}

/// 5. A peer whose turn ends without answering: the asker's entry ends
/// with why, blocking (waiting) or not (sent), and so does the peer's own;
/// why never names the peer by its id.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_peer_that_ends_without_answering_ends_both_entries() {
    let mut p = Peers::open("peer-entries-ended", ENTRIES).await;
    let (asker, peer) = (p.asker.clone(), p.peer.clone());
    p.run(&asker, "Plan the release").await;

    // Blocking.
    p.run(&peer, "Work on the parser").await;
    let call = p.ask(json!({ "text": "Which port does it use?", "blocking": true, "wait": 60_000 })).await;
    let (_, out) = p.node.ask_entry(&asker, PeerAskState::Waiting).await;
    p.node.steer_of(&peer, "Which port does it use?").await;
    p.end(&peer).await;
    let answer = p.answer_of(&call, QUICK).await;
    assert_eq!(answer["status"], "unanswered", "the call is as it was: {answer}");
    let (order, ended) = p.node.ask_entry(&asker, PeerAskState::Ended).await;
    assert_eq!(ended.ask_id, out.ask_id);
    let why = ended.answer.clone().expect("why it came back");
    assert!(why.contains("its turn ended"), "{why}");
    assert!(!why.contains(peer.as_str()), "never the peer's id: {why}");
    assert!(ended.answered_at.is_some() && !order.open, "{ended:?}");
    let (in_order, inc) = p.node.ask_entry(&peer, PeerAskState::Ended).await;
    assert_eq!((inc.ask_id.as_str(), inc.answer.as_deref()), (out.ask_id.as_str(), Some(why.as_str())));
    assert!(!in_order.open);

    // Not blocking.
    p.run(&peer, "Back to the parser").await;
    let call = p.ask(json!({ "text": "Is the lexer done?" })).await;
    let _ = p.answer_of(&call, QUICK).await;
    let (_, out) = p.node.ask_entry(&asker, PeerAskState::Sent).await;
    p.node.steer_of(&peer, "Is the lexer done?").await;
    p.end(&peer).await;
    p.node.steer_of(&asker, "No answer from").await;
    let (_, ended) = p.node.ask_entry(&asker, PeerAskState::Ended).await;
    assert_eq!(ended.ask_id, out.ask_id, "never left sent");
    assert!(ended.answer.as_deref().unwrap_or_default().contains("its turn ended"), "{ended:?}");
    let (_, inc) = p.node.ask_entry(&peer, PeerAskState::Ended).await;
    assert_eq!(inc.ask_id, out.ask_id);
    p.node.no_answer_entry(&asker, Duration::from_millis(1_500)).await;
}

/// 6. The node goes away while a blocking question runs out of time: the
/// asker's timed-out entry is kept, and said when the node is back. No
/// entry ever goes to a thread not in the question.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_entry_settled_while_the_node_was_away_is_said_when_it_is_back_and_none_leaks() {
    let mut p = Peers::open("peer-entries-away", ENTRIES).await;
    let (asker, peer) = (p.asker.clone(), p.peer.clone());
    let bystander = thread_id(&p.client.created("thread.create", json!({ "title": "Bystander", "harness": "a-harness" })));
    p.run(&bystander, "Mind your own work").await;
    p.run(&peer, "Work on the parser").await;
    p.run(&asker, "Plan the release").await;

    let _call = p.ask(json!({ "text": "Which port does it use?", "blocking": true, "wait": 3_000 })).await;
    let (_, out) = p.node.ask_entry(&asker, PeerAskState::Waiting).await;
    let _ = p.node.ask_entry(&peer, PeerAskState::Waiting).await;
    p.node.none("an entry on the bystander", Duration::from_millis(500), |frame| match frame {
        HubFrame::ThreadEntry(order) if order.thread == bystander => Some(order.clone()),
        _ => None,
    })
    .await;

    // Away past the question's time: what changed is kept, then said. The
    // record's tick ends the wait however long it takes to come, and the
    // runner reads it a moment after.
    p.away().await;
    wait("the record's tick ending the wait", QUICK, || {
        let (row, _) = p.client.thread(asker.as_str());
        row["waiting_on"].is_null().then_some(())
    });
    tokio::time::sleep(Duration::from_secs(1)).await;
    p.back().await;
    let (_, timed) = p.node.ask_entry(&asker, PeerAskState::TimedOut).await;
    assert_eq!((timed.ask_id.as_str(), timed.asked_at), (out.ask_id.as_str(), out.asked_at), "said when the node is back");
    p.node.none("an entry on the bystander", Duration::from_secs(1), |frame| match frame {
        HubFrame::ThreadEntry(order) if order.thread == bystander => Some(order.clone()),
        _ => None,
    })
    .await;
}

/// 6. A node that does not say `thread_entry` is sent no entry of either
/// thread, and the questions go on as they did.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_node_that_does_not_take_entries_is_sent_none() {
    let mut p = Peers::open("peer-entries-older", OLDER).await;
    let (asker, peer) = (p.asker.clone(), p.peer.clone());
    p.run(&peer, "Work on the parser").await;
    p.run(&asker, "Plan the release").await;

    let call = p.ask(json!({ "text": "Which port does it use?", "blocking": true, "wait": 60_000 })).await;
    p.node.steer_of(&peer, "Which port does it use?").await;
    let question = wait("the question on the peer's row", QUICK, || {
        let (row, _) = p.client.thread(peer.as_str());
        row["peer_questions"].as_array()?.first().and_then(|q| q["id"].as_str()).map(str::to_owned)
    });
    p.answer(&question, "8443").await;
    let answer = p.answer_of(&call, QUICK).await;
    assert_eq!(answer["status"], "answered", "{answer}");
    p.node.none("an entry", Duration::from_secs(2), |frame| matches!(frame, HubFrame::ThreadEntry(_)).then_some(())).await;
}

/// 7. The asker archived mid-question: nothing comes back to it any more
/// (the record tells nobody), so the peer's waiting entry is settled at
/// once, closed, as no longer waited for: never as its own session ending,
/// and nothing more when its turn then ends.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_asker_archived_mid_question_settles_the_peers_entry() {
    let mut p = Peers::open("peer-entries-asker-gone", ENTRIES).await;
    let (asker, peer) = (p.asker.clone(), p.peer.clone());
    p.run(&peer, "Work on the parser").await;
    p.run(&asker, "Plan the release").await;

    let call = p.ask(json!({ "text": "Is the parser done?" })).await;
    let _ = p.answer_of(&call, QUICK).await;
    let (_, out) = p.node.ask_entry(&asker, PeerAskState::Sent).await;
    let (_, inc) = p.node.ask_entry(&peer, PeerAskState::Waiting).await;
    p.node.steer_of(&peer, "Is the parser done?").await;
    p.end(&asker).await;

    p.client.done("thread.archive", json!({ "thread": asker }));
    let (order, gone) = p.node.ask_entry(&peer, PeerAskState::TimedOut).await;
    assert_eq!((gone.ask_id.as_str(), gone.direction, gone.asked_at), (out.ask_id.as_str(), PeerDirection::Incoming, inc.asked_at));
    assert!(!order.open, "closed: it changes no more");
    assert!(gone.answered_at.is_some() && gone.answer.is_none(), "{gone:?}");

    // The peer's turn ends: the record gives nothing back, and nothing more
    // is said of it.
    p.end(&peer).await;
    p.node
        .none("the peer's entry said again", Duration::from_millis(1_500), |frame| match frame {
            HubFrame::ThreadEntry(entry) if entry.thread == peer && entry.key == order.key => Some(entry.clone()),
            _ => None,
        })
        .await;
}

/// 8. The peer names the asking thread's id for `question` (the record
/// answers that thread's one open question): the hub settles the entries
/// under the question's own id, on both threads.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answer_by_the_asking_threads_id_settles_both_entries() {
    let mut p = Peers::open("peer-entries-by-thread", ENTRIES).await;
    let (asker, peer) = (p.asker.clone(), p.peer.clone());
    p.run(&peer, "Work on the parser").await;
    p.run(&asker, "Plan the release").await;

    let call = p.ask(json!({ "text": "Is the parser done?" })).await;
    let sent = p.answer_of(&call, QUICK).await;
    let (_, out) = p.node.ask_entry(&asker, PeerAskState::Sent).await;
    let (in_order, _) = p.node.ask_entry(&peer, PeerAskState::Waiting).await;
    assert_eq!(sent["output"]["question"], json!(out.ask_id));
    assert!(!out.ask_id.starts_with("thr_"), "{out:?}");

    p.answer(asker.as_str(), "Yes, merged").await;
    p.node.steer_of(&asker, "Yes, merged").await;
    let (_, back) = p.node.answer_entry(&asker).await;
    assert_eq!((back.ask_id.as_str(), back.answer.as_str()), (out.ask_id.as_str(), "Yes, merged"));
    let (done_order, inc) = p.node.ask_entry(&peer, PeerAskState::Answered).await;
    assert_eq!((inc.ask_id.as_str(), inc.answer.as_deref()), (out.ask_id.as_str(), Some("Yes, merged")));
    assert_eq!(done_order.key, in_order.key, "in place, under the question's own key");
    assert!(!done_order.open);
}

/// 9. A wait longer than one call (shortened to 1.5 s here): the asker's
/// entry stays waiting across the call that held its most, then settles
/// answered in place once the same question, asked again, is answered;
/// its wait counts from the question. Another question, asked again not
/// blocking, stops its wait: its entry times out, still open, and the
/// later answer arrives late.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_wait_spanning_calls_stays_waiting_and_settles_in_place_or_stops() {
    let mut p = Peers::open_with("peer-entries-spans", ENTRIES, &[("PILL_HUB_PEER_CALL_MOST_MS", "1500")]).await;
    let (asker, peer) = (p.asker.clone(), p.peer.clone());
    p.run(&peer, "Run the review").await;
    p.run(&asker, "Plan the release").await;

    let review = "Is the review through?";
    let call = p.ask(json!({ "text": review, "blocking": true })).await;
    let (out_order, out) = p.node.ask_entry_of(&asker, review, PeerAskState::Waiting).await;
    assert_eq!(out.wait_ms, None, "no end of its own");
    let answer = p.answer_of(&call, Duration::from_secs(15)).await;
    assert_eq!(answer["status"], "waiting", "{answer}");
    let key = out_order.key.clone();
    p.node
        .none("the asker's entry stopped", Duration::from_millis(500), |frame| match frame {
            HubFrame::ThreadEntry(order) if order.thread == asker && order.key == key => Ask::of(&order.entry).filter(|ask| ask.state != PeerAskState::Waiting),
            _ => None,
        })
        .await;

    // Asked again for a minute more, and answered: in place.
    let again = p.ask(json!({ "text": review, "blocking": true, "wait": 60_000 })).await;
    let (_, waits) = p.node.take("the entry waiting again", QUICK, |frame| match frame {
        HubFrame::ThreadEntry(order) if order.thread == asker && order.key == out_order.key && order.open => Ask::of(&order.entry).filter(|ask| ask.wait_ms.is_some()).map(|ask| (order.clone(), ask)),
        _ => None,
    })
    .await;
    assert_eq!((waits.state, waits.asked_at), (PeerAskState::Waiting, out.asked_at), "{waits:?}");
    assert!(waits.wait_ms.is_some_and(|ms| ms >= 61_000), "the whole wait, from the question: {waits:?}");
    p.answer(&out.ask_id, "Through.").await;
    let answer = p.answer_of(&again, QUICK).await;
    assert_eq!(answer["status"], "answered", "{answer}");
    let (done_order, done) = p.node.ask_entry_of(&asker, review, PeerAskState::Answered).await;
    assert_eq!((done_order.key.as_str(), done.answer.as_deref(), done.asked_at), (out_order.key.as_str(), Some("Through."), out.asked_at), "in place: {done:?}");
    assert!(!done_order.open);
    p.node.no_answer_entry(&asker, Duration::from_millis(500)).await;

    // Another question, asked again not blocking: its wait stops.
    let docs = "And the docs?";
    let call = p.ask(json!({ "text": docs, "blocking": true })).await;
    let (docs_order, docs_out) = p.node.ask_entry_of(&asker, docs, PeerAskState::Waiting).await;
    let answer = p.answer_of(&call, Duration::from_secs(15)).await;
    assert_eq!(answer["status"], "waiting", "{answer}");
    let call = p.ask(json!({ "text": docs })).await;
    let answer = p.answer_of(&call, QUICK).await;
    assert_eq!(answer["status"], "stopped", "{answer}");
    let (stopped_order, stopped) = p.node.ask_entry_of(&asker, docs, PeerAskState::TimedOut).await;
    assert_eq!((stopped_order.key.as_str(), stopped.asked_at), (docs_order.key.as_str(), docs_out.asked_at), "in place: {stopped:?}");
    assert!(stopped_order.open && stopped.answered_at.is_some(), "an answer may still come: {stopped:?}");
    p.answer(&docs_out.ask_id, "Docs too.").await;
    let (_, late) = p.node.answer_entry(&asker).await;
    assert_eq!((late.ask_id.as_str(), late.arrival, late.answer.as_str()), (docs_out.ask_id.as_str(), PeerArrival::Late, "Docs too."), "{late:?}");
}

/// 10. An answer between two calls of one wait (shortened to 1.5 s here):
/// the call that held its most came back `waiting`, and the peer answers
/// before the asker calls again. The record still waits on it, though no
/// call is parked: the answer goes into the running turn, and the asker's
/// entry settles answered in place (never timed out), with no answer of its
/// own.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answer_between_the_calls_of_one_wait_settles_in_place() {
    let mut p = Peers::open_with("peer-entries-between", ENTRIES, &[("PILL_HUB_PEER_CALL_MOST_MS", "1500")]).await;
    let (asker, peer) = (p.asker.clone(), p.peer.clone());
    p.run(&peer, "Run the review").await;
    p.run(&asker, "Plan the release").await;

    let review = "Is the review through?";
    let call = p.ask(json!({ "text": review, "blocking": true })).await;
    let (out_order, out) = p.node.ask_entry_of(&asker, review, PeerAskState::Waiting).await;
    let answer = p.answer_of(&call, Duration::from_secs(15)).await;
    assert_eq!(answer["status"], "waiting", "{answer}");
    let key = out_order.key.clone();
    p.node
        .none("the asker's entry stopped", Duration::from_millis(500), |frame| match frame {
            HubFrame::ThreadEntry(order) if order.thread == asker && order.key == key => Ask::of(&order.entry).filter(|ask| ask.state != PeerAskState::Waiting),
            _ => None,
        })
        .await;

    // Answered between the calls: no second call is made.
    p.answer(&out.ask_id, "Through.").await;
    p.node.steer_of(&asker, "Through.").await;
    let (done_order, done) = p
        .node
        .take("the asker's entry, settled", QUICK, |frame| match frame {
            HubFrame::ThreadEntry(order) if order.thread == asker && order.key == key && !order.open => Ask::of(&order.entry).map(|ask| (order.clone(), ask)),
            _ => None,
        })
        .await;
    assert_eq!((done.state, done.answer.as_deref(), done.asked_at), (PeerAskState::Answered, Some("Through."), out.asked_at), "in place: {done:?}");
    assert!(done.answered_at.is_some(), "{done:?}");
    assert_eq!(done_order.key, out_order.key);
    p.node
        .none("the asker's entry timed out", Duration::from_millis(500), |frame| match frame {
            HubFrame::ThreadEntry(order) if order.thread == asker && order.key == key => Ask::of(&order.entry).filter(|ask| ask.state == PeerAskState::TimedOut),
            _ => None,
        })
        .await;
    p.node.no_answer_entry(&asker, Duration::from_millis(1_500)).await;
    let (_, inc) = p.node.ask_entry(&peer, PeerAskState::Answered).await;
    assert_eq!(inc.answer.as_deref(), Some("Through."));
}

/// The hub's wait for what it left open, and a little more (`ORPHAN_GRACE`
/// is 5 s).
const PAST_GRACE: Duration = Duration::from_secs(8);

/// For 11: a hub with a blocking question out, the asker waiting on it and
/// its waiting entry written into its transcript. Then the hub stops at
/// once, as a crash or an update does, and starts again: the call, the
/// question's id, the asker's own entry, and the arguments to send it again.
async fn left_waiting(name: &str) -> (Peers, String, String, Ask, Value) {
    left_waiting_with(name, &[], 120_000).await
}

/// As [`left_waiting`], the hub (and the one after it) started with `env`,
/// the question waited on for `wait_ms`.
async fn left_waiting_with(name: &str, env: &[(&str, &str)], wait_ms: u64) -> (Peers, String, String, Ask, Value) {
    let (mut p, call, question, out, arguments) = left_by_a_killed_hub(name, env, wait_ms).await;
    p.hub.start_again();
    (p, call, question, out, arguments)
}

/// As [`left_waiting_with`], the hub killed and none started after it.
async fn left_by_a_killed_hub(name: &str, env: &[(&str, &str)], wait_ms: u64) -> (Peers, String, String, Ask, Value) {
    killed_with_a_question_out(name, env, wait_ms, true).await
}

/// As [`left_by_a_killed_hub`]; the asker's entry `written` into its
/// transcript before the hub was killed, or not.
async fn killed_with_a_question_out(name: &str, env: &[(&str, &str)], wait_ms: u64, written: bool) -> (Peers, String, String, Ask, Value) {
    let mut p = Peers::open_with(name, ENTRIES, env).await;
    let (asker, peer) = (p.asker.clone(), p.peer.clone());
    p.run(&peer, "Work on the parser").await;
    p.run(&asker, "Plan the release").await;
    let arguments = json!({ "thread": peer, "text": "Which port does it use?", "blocking": true, "wait": wait_ms });
    let call = p.call(&asker, "thread_ask_peer", arguments.clone()).await;
    let (order, out) = p.node.ask_entry(&asker, PeerAskState::Waiting).await;
    assert!(order.open);
    if written {
        p.echo(&order, 70).await;
    }
    p.hub.kill();
    (p, call, out.ask_id.clone(), out, arguments)
}

/// Nothing closes the asker's entry within `within`.
async fn stays_waiting(p: &mut Peers, within: Duration) {
    let asker = p.asker.clone();
    p.node
        .none("the asker's entry closed", within, |frame| match frame {
            HubFrame::ThreadEntry(order) if order.thread == asker && order.key.starts_with("peer_ask:") => Ask::of(&order.entry).filter(|ask| ask.state != PeerAskState::Waiting).map(|ask| (ask, order.open)),
            _ => None,
        })
        .await;
}

/// 11a. The node sends the waiting call again; the new hub looks for what
/// was left, finds the record still waiting on it, and takes the entry up.
/// The answer that comes after reaches the call, and the entry is answered
/// in place, its start kept: never "went on without it".
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_blocking_question_across_a_restart_is_answered_in_place_when_the_answer_comes_after() {
    let (mut p, call, question, out, arguments) = left_waiting("peer-entries-restart-after").await;
    let (asker, peer) = (p.asker.clone(), p.peer.clone());
    p.back_live(&[asker.clone(), peer.clone()]).await;
    p.call_again(&asker, &call, "thread_ask_peer", arguments).await;
    stays_waiting(&mut p, PAST_GRACE).await;

    p.answer(&question, "8443").await;
    let (order, done) = p.node.ask_entry(&asker, PeerAskState::Answered).await;
    assert_eq!((done.ask_id.as_str(), done.answer.as_deref(), done.asked_at), (question.as_str(), Some("8443"), out.asked_at));
    assert!(!order.open && done.answered_at.is_some(), "closed: it changes no more");
    let answer = p.answer_of(&call, QUICK).await;
    assert_eq!(answer["status"], "answered", "{answer}");
    p.node.no_answer_entry(&asker, Duration::from_secs(1)).await;
}

/// 11b. The same, with the answer in before the new hub looks for what was
/// left: the entry closes as the wait ended, answered, never timed out. The
/// peer answers once the call sent again waits on the question: one that
/// answers before is steered instead
/// ([`an_answer_before_the_call_is_sent_again_after_a_restart_settles_in_place`]).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_blocking_question_across_a_restart_is_answered_in_place_when_the_answer_comes_first() {
    let (mut p, call, question, out, arguments) = left_by_a_killed_hub("peer-entries-restart-before", &[], 120_000).await;
    let asker = p.asker.clone();
    let hub = started_here(&mut p).await;
    p.call_again(&asker, &call, "thread_ask_peer", arguments).await;
    // Kept as asked once the record named the call's question, its watch
    // begun before that.
    let by = Instant::now() + QUICK;
    while hub.tools.peer_waits().asked_kept() == 0 {
        assert!(Instant::now() < by, "the call sent again never waited on its question");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    p.answer(&question, "8443").await;
    let answer = p.answer_of(&call, QUICK).await;
    assert_eq!(answer["status"], "answered", "{answer}");

    let (order, done) = p.node.ask_entry(&asker, PeerAskState::Answered).await;
    assert_eq!((done.answer.as_deref(), done.asked_at), (Some("8443"), out.asked_at));
    assert!(!order.open);
    p.node
        .none("the asker's entry timed out", Duration::from_secs(1), |frame| match frame {
            HubFrame::ThreadEntry(order) if order.thread == asker && order.key.starts_with("peer_ask:") => Ask::of(&order.entry).filter(|ask| ask.state == PeerAskState::TimedOut),
            _ => None,
        })
        .await;
    p.node.no_answer_entry(&asker, Duration::from_millis(500)).await;
    p.away().await;
    hub.stop().await;
}

/// 11b, where no call watches it yet: the answer settles before the node has
/// sent the call again and before the new hub looks for what was left. It is
/// steered into the turn that waits on it, and the asker's entry closes
/// answered in place all the same, with no answer of its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answer_before_the_call_is_sent_again_after_a_restart_settles_in_place() {
    let (mut p, _call, question, out, _arguments) = left_waiting("peer-entries-restart-unwatched").await;
    let (asker, peer) = (p.asker.clone(), p.peer.clone());
    p.back_live(&[asker.clone(), peer]).await;
    p.answer(&question, "8443").await;
    p.node.steer_of(&asker, "8443").await;

    let (order, done) = settled(&mut p, &question).await;
    assert_eq!((done.state, done.answer.as_deref(), done.asked_at), (PeerAskState::Answered, Some("8443"), out.asked_at));
    assert!(!order.open);
    p.node.no_answer_entry(&asker, Duration::from_millis(500)).await;
}

/// 11b, where the asker's entry never reached its transcript before the hub
/// was killed: there is none to answer in place, whether the answer comes
/// before the new hub looks for it or after. It is steered into the turn, and
/// shows as an answer of its own, late.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answer_after_a_restart_with_no_entry_left_to_settle_arrives_late() {
    for looked in [false, true] {
        let (mut p, _call, question, _out, _arguments) = killed_with_a_question_out("peer-entries-restart-unwritten", &[], 120_000, false).await;
        p.hub.start_again();
        let (asker, peer) = (p.asker.clone(), p.peer.clone());
        p.back_live(&[asker.clone(), peer.clone()]).await;
        if looked {
            stays_waiting(&mut p, PAST_GRACE).await;
        }
        p.answer(&question, "8443").await;
        p.node.steer_of(&asker, "8443").await;
        let (_, late) = p.node.answer_entry(&asker).await;
        assert_eq!((late.ask_id.as_str(), late.arrival, late.answer.as_str(), &late.peer_thread), (question.as_str(), PeerArrival::Late, "8443", &peer), "looked: {looked}");
        stays_waiting(&mut p, Duration::from_millis(500)).await;
    }
}

/// 11b, held where the two cross: the answer settles once the call sent
/// again has begun to watch and before the record has named its question.
/// It is told once. Where the question proves to be the call's, the call
/// takes it: never steered into the turn too, nor shown as an answer of its
/// own. Where the call goes without one (its command refused), it is steered
/// into the turn that waits on it instead. Either way the asker's entry
/// closes answered in place.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answer_that_crosses_the_call_sent_again_after_a_restart_is_told_once() {
    for named in [true, false] {
        let Crossed { mut p, hub, mut again, question, out } = crossed("peer-entries-restart-crossed").await;
        let (asker, peer) = (p.asker.clone(), p.peer.clone());
        let steered = steers_into(&asker);
        p.node.none("a steer of what the call may yet take", Duration::from_millis(500), &steered).await;
        if named {
            again.asked(&question);
            let over = again.until(&question, None, QUICK).await;
            assert_eq!(over, pill_hub::peer_waits::WaitOver::Settled(pill_hub::peer_waits::PeerOutcome::Answered { by: peer.to_string(), text: "8443".into() }));
        }
        drop(again);
        if !named {
            p.node.steer_of(&asker, "8443").await;
        }

        let (order, done) = settled(&mut p, &question).await;
        assert_eq!((done.state, done.answer.as_deref(), done.asked_at), (PeerAskState::Answered, Some("8443"), out.asked_at), "named: {named}");
        assert!(!order.open);
        p.node.none("a steer more", Duration::from_millis(500), &steered).await;
        p.node.no_answer_entry(&asker, Duration::from_millis(100)).await;
        p.away().await;
        hub.stop().await;
    }
}

/// The same, with an `op_wait` or an `op_cancel` on the question come while
/// its answer is held, the asker's entry closed answered already: it waits
/// to know whose the answer is. The call takes it: said as delivered. The
/// call goes without it: said as news, and never steered too.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_op_beside_an_answer_held_for_the_call_sent_again_says_who_had_it() {
    for (tool, named) in [("op_wait", true), ("op_wait", false), ("op_cancel", true), ("op_cancel", false)] {
        let Crossed { mut p, hub, mut again, question, .. } = crossed("peer-entries-restart-crossed-op").await;
        let asker = p.asker.clone();
        settled(&mut p, &question).await;
        let op = p.call(&asker, tool, json!({ "id": format!("pa_{question}") })).await;
        let by = Instant::now() + QUICK;
        while hub.tools.peer_waits().ops_watched().0 == 0 {
            assert!(Instant::now() < by, "{tool} never watched it");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let answers = |frame: &HubFrame| match frame {
            HubFrame::ToolResult(result) if result.call == op => Some(result.content.clone()),
            _ => None,
        };
        p.node.none("an answer before it is known whose it is", Duration::from_millis(500), answers).await;
        if named {
            again.asked(&question);
        }
        drop(again);
        let said = p.answer_of(&op, QUICK).await;
        assert_eq!((said["status"].as_str(), said["answer"].as_str(), said["already_delivered"].as_bool()), (Some("answered"), Some("8443"), Some(named)), "{tool}, named {named}: {said}");
        p.node.none("a steer too", Duration::from_millis(500), steers_into(&asker)).await;
        p.away().await;
        hub.stop().await;
    }
}

/// A question left by a killed hub and answered as it crosses the call sent
/// again to the new one, held there: `again`, that call's watch, begun
/// before the answer settled and its question not named yet. The new hub
/// runs in this process, so the call is held by its watch.
struct Crossed {
    p: Peers,
    hub: pill_hub::Hub,
    again: pill_hub::peer_waits::PeerWatch,
    question: String,
    out: Ask,
}

/// The hub after the one killed, started in this process, with the node
/// back on it and both threads' turns still running there.
async fn started_here(p: &mut Peers) -> pill_hub::Hub {
    let (asker, peer) = (p.asker.clone(), p.peer.clone());
    let hub = pill_hub::Hub::start(pill_hub::Config::at(&p.hub.data), std::sync::Arc::new(pill_hub::SystemClock)).await.unwrap();
    let line = StandIn::hello_full(&format!("ws://{}", hub.node_address()), &p.node_id, &p.node_key, Some(&[asker, peer]), false, ENTRIES).await;
    p.node = match line {
        Greeted::Welcomed(node, _) => Node::new(node),
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    };
    hub
}

async fn crossed(name: &str) -> Crossed {
    let (mut p, call, question, out, _arguments) = left_by_a_killed_hub(name, &[], 120_000).await;
    let asker = p.asker.clone();
    let hub = started_here(&mut p).await;
    let again = hub.tools.peer_waits().watch(&asker, &call);
    p.answer(&question, "8443").await;
    // Read off what is held: an `op_wait` on it would take it itself.
    let by = Instant::now() + QUICK;
    while hub.tools.peer_waits().held() == 0 {
        assert!(Instant::now() < by, "the runner never held it for the call");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(hub.tools.peer_waits().ops_watched().1, 0, "not settled for an `op_wait` before it is known whose it is");
    Crossed { p, hub, again, question, out }
}

/// The text of each steer into `thread`.
fn steers_into(thread: &ThreadId) -> impl Fn(&HubFrame) -> Option<String> {
    let thread = thread.clone();
    move |frame| match frame {
        HubFrame::Steer(steer) if steer.thread == thread => Some(steer.message.text.clone()),
        _ => None,
    }
}

/// 11c. Nothing waits on it any more: the asker's turn did not come back
/// with its node (cut, so the record waits on nothing), and no call was
/// sent again. The entry closes as no longer waited for.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_blocking_question_across_a_restart_nobody_waits_on_any_more_times_out() {
    let (mut p, _call, question, out, _arguments) = left_waiting("peer-entries-restart-gone").await;
    let peer = p.peer.clone();
    let asker = p.asker.clone();
    p.back_live(&[peer]).await;
    let (order, gone) = p.node.ask_entry(&asker, PeerAskState::TimedOut).await;
    assert_eq!((gone.ask_id.as_str(), gone.asked_at, gone.answer.as_ref()), (question.as_str(), out.asked_at, None));
    assert!(!order.open && gone.answered_at.is_some(), "{gone:?}");
}

/// A call held at most 1.5 s, so a wait spans calls.
const SHORT_CALLS: &[(&str, &str)] = &[("PILL_HUB_PEER_CALL_MOST_MS", "1500")];

/// The asker's entry for `question` said again, closed, as it settled.
async fn settled(p: &mut Peers, question: &str) -> (ThreadEntryOrder, Ask) {
    settled_within(p, question, QUICK).await
}

/// [`settled`], waited on for at most `within`.
async fn settled_within(p: &mut Peers, question: &str, within: Duration) -> (ThreadEntryOrder, Ask) {
    let (asker, question) = (p.asker.clone(), question.to_owned());
    p.node
        .take("the asker's entry, settled", within, |frame| match frame {
            HubFrame::ThreadEntry(order) if order.thread == asker && order.key.starts_with("peer_ask:") && !order.open => {
                Ask::of(&order.entry).filter(|ask| ask.ask_id == question).map(|ask| (order.clone(), ask))
            }
            _ => None,
        })
        .await
}

/// 11d. A wait longer than one call across a restart: the call the node
/// sends again holds its most and comes back `waiting`, and the entry,
/// still waiting, is taken up. The peer answers before the next call: the
/// answer goes into the running turn, and the entry settles answered in
/// place, its start kept, never timed out, with no answer of its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restart_spanning_wait_answered_between_its_calls_settles_in_place() {
    let (mut p, call, question, out, arguments) = left_waiting_with("peer-entries-restart-between", SHORT_CALLS, 120_000).await;
    let (asker, peer) = (p.asker.clone(), p.peer.clone());
    p.back_live(&[asker.clone(), peer.clone()]).await;
    p.call_again(&asker, &call, "thread_ask_peer", arguments).await;
    let answer = p.answer_of(&call, Duration::from_secs(15)).await;
    assert_eq!(answer["status"], "waiting", "{answer}");
    // Past the new hub's look for what was left: taken up, still waiting.
    stays_waiting(&mut p, PAST_GRACE).await;

    p.answer(&question, "8443").await;
    p.node.steer_of(&asker, "8443").await;
    let (order, done) = settled(&mut p, &question).await;
    assert_eq!((done.state, done.answer.as_deref(), done.asked_at), (PeerAskState::Answered, Some("8443"), out.asked_at), "in place: {done:?}");
    assert!(!order.open && done.answered_at.is_some(), "{done:?}");
    p.node.no_answer_entry(&asker, Duration::from_millis(1_500)).await;
}

/// 11e. A wait taken up across a restart that times out (the record's time
/// for it runs out), then its turn asks the same again: the entry waits
/// again in place, for the whole wait from the question, and the answer
/// settles it answered in place, never left timed out, with no answer of
/// its own.
///
/// The wait (`RESTART_WAIT_MS`) must outlast the hub's restart and the call
/// sent again, so that call still comes back `waiting`: 30 s leaves a
/// restart under load ~28 s, where 12 s left it ~10 s and flaked.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restart_spanning_wait_that_timed_out_and_is_asked_again_settles_in_place() {
    const RESTART_WAIT_MS: u64 = 30_000;
    let (mut p, call, question, out, arguments) = left_waiting_with("peer-entries-restart-again", SHORT_CALLS, RESTART_WAIT_MS).await;
    let (asker, peer) = (p.asker.clone(), p.peer.clone());
    p.back_live(&[asker.clone(), peer.clone()]).await;
    p.call_again(&asker, &call, "thread_ask_peer", arguments.clone()).await;
    let answer = p.answer_of(&call, Duration::from_secs(15)).await;
    assert_eq!(answer["status"], "waiting", "{answer}");

    // The record's time for it runs out: no longer waited for. Waited on for
    // the whole wait and more, however long the restart took of it.
    let (stopped_order, stopped) = settled_within(&mut p, &question, Duration::from_millis(RESTART_WAIT_MS) + QUICK).await;
    assert_eq!((stopped.state, stopped.asked_at, stopped.answer.as_ref()), (PeerAskState::TimedOut, out.asked_at, None), "{stopped:?}");

    // Asked again by the turn, for a minute more: waiting again, in place.
    let mut again = arguments;
    again["wait"] = json!(60_000);
    let call = p.call(&asker, "thread_ask_peer", again).await;
    let key = stopped_order.key.clone();
    let (order, waits) = p
        .node
        .take("the entry waiting again", QUICK, |frame| match frame {
            HubFrame::ThreadEntry(order) if order.thread == asker && order.key == key && order.open => Ask::of(&order.entry).filter(|ask| ask.state == PeerAskState::Waiting).map(|ask| (order.clone(), ask)),
            _ => None,
        })
        .await;
    assert_eq!((waits.asked_at, waits.answer.as_ref(), waits.answered_at), (out.asked_at, None, None), "{waits:?}");
    assert!(waits.wait_ms.is_some_and(|ms| ms >= RESTART_WAIT_MS + 60_000), "the whole wait, from the question: {waits:?}");
    assert_eq!(order.key, stopped_order.key);
    let answer = p.answer_of(&call, Duration::from_secs(15)).await;
    assert_eq!(answer["status"], "waiting", "{answer}");

    p.answer(&question, "8443").await;
    p.node.steer_of(&asker, "8443").await;
    let (order, done) = settled(&mut p, &question).await;
    assert_eq!((done.state, done.answer.as_deref(), done.asked_at), (PeerAskState::Answered, Some("8443"), out.asked_at), "answered, never left timed out: {done:?}");
    assert_eq!(order.key, stopped_order.key);
    p.node.no_answer_entry(&asker, Duration::from_millis(1_500)).await;
}
