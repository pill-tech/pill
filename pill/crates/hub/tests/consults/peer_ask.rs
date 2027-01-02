//! A thread asks another a question directly (`thread_ask_peer`) and the
//! answer comes back (`thread_answer_peer`), end to end through the hub's
//! runner and tools, with a stand-in node running both threads (B51):
//!
//! 1. A question to a thread at rest wakes it, told the question's id and
//!    who asked; its answer goes into the asking turn while it runs, or
//!    wakes the asker once that turn is over.
//! 2. A question to a running thread goes into its turn as a steer.
//! 3. A blocking question holds the asking call until the answer, which
//!    the call returns (never steered as well).
//! 4. A blocking question with no answer in time lets the call go, told
//!    there is no answer yet; the late answer still reaches the asker.
//! 5. A question whose thread's turn ends unanswered comes back with why:
//!    it wakes an asker at rest, and lets a waiting call go. An asking turn
//!    that ends lets its own waiting call go too.
//! 6. A blocking question whose node gives the call up: the call stops
//!    waiting, and the answer that comes after still reaches the asker.
//! 7. Questions queued behind a member's message, or behind each other,
//!    are each answered in a turn of their own (never given back early);
//!    one answered early leaves no stray copy to be delivered after.
//! 8. A thread whose turn has ended while its harness holds model work in
//!    the background (B119) calls the hub's tools between turns: a question
//!    that does not block and a job are answered (the job's ask holds no
//!    turn); a blocking question is still refused.
//! 9. That background work calls nothing while its thread is held from new
//!    work (its project paused, an open blocking ask of its own), directly
//!    or through `tool_run`, and no ask is raised for it; it calls again once
//!    the hold is gone. A parked thread (its project stopped) calls nothing.
//! 10. A wait longer than one call holds (here shortened to 3 s), or
//!     with no end: the call answers `waiting` with the asked thread's
//!     state while the turn still waits; the same question asked again
//!     waits on it again (never asked twice) and gets the answer. An answer
//!     between calls is steered into the turn.
//! 11. A call is held what is left of one call's most since its node made
//!     it; the same question asked again not blocking stops the wait
//!     (`stopped`), never asked twice, and a later answer still arrives.
//! 12. A `wait` with no `blocking` asks a blocking question; `blocking:
//!     false` beside a `wait` is still refused, and a `wait` of 0 never
//!     blocks: not said blocking, it asks a question that does not block.
//! 13. A question made blocking by its `wait` alone is held no longer than
//!     a read (here 1 s): past it the call answers `waiting`, and asked
//!     again with `blocking: true` it waits on the same question; a wait
//!     just under the bound never hangs for the record's margin. A question
//!     said blocking is never held to that bound.
//! 14. A blocking question whose thread could not start on it says why as
//!     its call ends with no answer, held its most (`waiting`) or its own
//!     time out (`waited`); once that thread takes the question, no longer.
//! 15. Nothing of it, nor that thread's state, where a sealed wall went up
//!     between the two while the call was held.
//!
//! Run with `cargo test -p pill-hub --test consults peer_ask::`.

use crate::common;

use std::collections::HashMap;
use std::time::{Duration, Instant};

use common::*;
use pill_proto::transcript::MessageFrom;
use pill_proto::wire::{Applied, CancelToolCall, HubFrame, LiveState, NodeFrame, StartTurn, StateFrame, Steer, ToolCallFrame, ToolResult, TurnOutcome};
use pill_proto::{Millis, ThreadId};
use serde_json::{json, Value};

const QUICK: Duration = Duration::from_secs(30);

/// The stand-in node, keeping every frame it was sent that a test did not
/// take yet: what comes in another order than it is looked for is never
/// lost.
struct Node {
    stand: StandIn,
    held: Vec<HubFrame>,
}

impl Node {
    /// The first frame `pick` takes, held or still to come, within `within`.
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
                _ => None,
            };
            if let Some(id) = id {
                self.stand.applied(&id).await;
            }
            self.held.push(frame);
        }
    }

    /// Nothing `pick` takes comes, held or within `within`.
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
}

/// A hub, its member's client, and one node running two threads: `asker`
/// and `peer`, outside any project.
struct Peers {
    _scratch: Scratch,
    _hub: HubProcess,
    client: Client,
    node: Node,
    asker: ThreadId,
    peer: ThreadId,
    /// The last piece each thread's node wrote.
    seqs: HashMap<ThreadId, u64>,
    calls: usize,
    node_id: String,
}

impl Peers {
    async fn open(name: &str) -> Peers {
        Peers::open_with(name, &[]).await
    }

    /// As [`Peers::open`], the hub started with `env`.
    async fn open_with(name: &str, env: &[(&str, &str)]) -> Peers {
        let scratch = Scratch::new(name);
        let hub = HubProcess::start(&scratch.dir, env);
        let mut client = hub.client();
        client.harness("a-harness");
        let (node_id, node_key) = hub.pair("the laptop");
        let (stand, _) = StandIn::welcomed(&hub.address(), &node_id, &node_key).await;
        let asker = thread_id(&client.created("thread.create", json!({ "title": "Asker", "harness": "a-harness" })));
        let peer = thread_id(&client.created("thread.create", json!({ "title": "Peer", "harness": "a-harness" })));
        Peers { _scratch: scratch, _hub: hub, client, node: Node { stand, held: Vec::new() }, asker, peer, seqs: HashMap::new(), calls: 0, node_id }
    }

    /// The member sends `thread` a message, and its turn runs on the node.
    async fn run(&mut self, thread: &ThreadId, text: &str) -> StartTurn {
        self.client.done("thread.send", json!({ "thread": thread, "text": text }));
        let turn = self.node.turn_of(thread).await;
        self.begin(thread, &turn).await;
        turn
    }

    /// The node takes a turn the hub handed it and it starts.
    async fn begin(&mut self, thread: &ThreadId, turn: &StartTurn) {
        self.node.stand.applied(&turn.id).await;
        let seq = self.next_seq(thread);
        self.node.stand.send(&NodeFrame::Entry(mark_piece(thread, seq, started()))).await;
        self.node.take("the start, acknowledged", QUICK, |frame| acked(frame, thread, seq)).await;
    }

    /// The turn `thread` runs ends, and the hub has it at rest.
    async fn end(&mut self, thread: &ThreadId) {
        let seq = self.next_seq(thread);
        self.node.stand.send(&NodeFrame::Entry(mark_piece(thread, seq, ended(TurnOutcome::Completed)))).await;
        self.client.at_rest(thread.as_str(), seq - 1, SOON);
    }

    /// The turn `thread` runs ends and the hub has the end, the thread going
    /// straight on to what waits in its queue.
    async fn end_into_next(&mut self, thread: &ThreadId) {
        let seq = self.next_seq(thread);
        self.node.stand.send(&NodeFrame::Entry(mark_piece(thread, seq, ended(TurnOutcome::Completed)))).await;
        self.node.take("the end, acknowledged", QUICK, |frame| acked(frame, thread, seq)).await;
    }

    fn next_seq(&mut self, thread: &ThreadId) -> u64 {
        let seq = self.seqs.entry(thread.clone()).or_insert(0);
        *seq += 1;
        *seq
    }

    /// `thread` calls one of the hub's tools; its result is read later.
    async fn call(&mut self, thread: &ThreadId, tool: &str, arguments: Value) -> String {
        self.call_at(thread, tool, arguments, now_ms()).await
    }

    /// As [`Peers::call`], the call made by its node `at` (one sent again
    /// after a reconnect keeps when it was made).
    async fn call_at(&mut self, thread: &ThreadId, tool: &str, arguments: Value, at: Millis) -> String {
        self.calls += 1;
        let call = format!("call-{}", self.calls);
        self.node.stand.send(&NodeFrame::ToolCall(ToolCallFrame { call: call.clone(), thread: thread.clone(), tool: tool.into(), arguments, at })).await;
        call
    }

    /// A call's result, as JSON; it fails the test if the call failed.
    async fn answer_of(&mut self, call: &str, within: Duration) -> Value {
        let result = self.node.result_of(call, within).await;
        assert_eq!(result.error, None, "{call} failed");
        serde_json::from_str(&result.content).expect("a tool's answer is JSON")
    }

    /// The asker asks the peer; the question's id.
    async fn ask(&mut self, arguments: Value) -> (String, String) {
        let (asker, peer) = (self.asker.clone(), self.peer.clone());
        let mut arguments = arguments;
        arguments["thread"] = json!(peer);
        let call = self.call(&asker, "thread_ask_peer", arguments.clone()).await;
        if arguments["blocking"] == json!(true) {
            return (call, String::new());
        }
        let answer = self.answer_of(&call, QUICK).await;
        assert_eq!(answer["output"]["kind"], "peer_asked", "{answer}");
        (call, answer["output"]["question"].as_str().expect("the question's id").to_owned())
    }

    /// The peer answers `question`.
    async fn answer(&mut self, question: &str, text: &str) {
        let peer = self.peer.clone();
        let call = self.call(&peer, "thread_answer_peer", json!({ "question": question, "text": text })).await;
        let answer = self.answer_of(&call, QUICK).await;
        assert_eq!(answer["output"]["kind"], "done", "{answer}");
    }

    /// The turn the hub hands the peer is refused by its node, for `why`:
    /// it fails, what it was for still in the peer's queue.
    async fn refused(&mut self, why: &str) {
        let peer = self.peer.clone();
        let turn = self.node.turn_of(&peer).await;
        self.node.stand.send(&NodeFrame::Applied(Applied { id: turn.id, ok: false, error: Some(why.into()), stopped: false, rotated: false })).await;
        wait("the peer's turn, failed", QUICK, || (self.client.thread(peer.as_str()).0["last_turn"]["how"] == "failed").then_some(()));
    }

    /// Whether `question` is still in the peer's queue.
    fn queued(&mut self, question: &str) -> bool {
        let (row, _) = self.client.thread(self.peer.as_str());
        row["queued"].as_array().is_some_and(|queued| queued.iter().any(|m| m["id"] == json!(question)))
    }

    /// The question open on the peer's row, by its text.
    fn open_question(&mut self, text: &str) -> String {
        let peer = self.peer.to_string();
        let found = wait("the question on the peer's row", QUICK, || {
            let (row, _) = self.client.thread(&peer);
            row["peer_questions"].as_array()?.iter().find(|q| q["text"] == text).and_then(|q| q["id"].as_str()).map(str::to_owned)
        });
        found
    }
}

fn said(message: &impl serde::Serialize) -> String {
    serde_json::to_string(message).unwrap()
}

/// What a turn's message or a steer from another agent's thread is told
/// of who wrote it, last in its context, right above its words: that
/// thread, by its title and id, and that it is not the member.
fn told_from_agent(context: Option<&str>, title: &str, sender: &ThreadId) {
    let context = context.expect("a context for the message");
    let tag = context.rsplit("\n\n").next().unwrap_or_default();
    assert!(tag.starts_with(&format!("[From agent thread \"{title}\" (")), "{context}");
    assert!(tag.contains(sender.as_str()) && tag.ends_with(" \u{2014} this message is from another agent, not the member.]"), "{context}");
}

/// What a turn is told of a question, in its context (not the message's
/// own id or sender): its id, who asked, and how to answer.
fn told_how_to_answer(context: Option<&str>, question: &str, asker: &ThreadId) {
    let context = context.expect("a context for the turn");
    assert!(context.contains(question), "the question's id: {context}");
    assert!(context.contains(asker.as_str()), "who asked: {context}");
    assert!(context.contains("thread_answer_peer"), "how to answer: {context}");
}

/// 1. A question to a thread at rest wakes it, told the question's id and
/// who asked. Its answer goes into the asking turn while that runs; asked
/// again after the asking turn ended, the answer wakes the asker.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_question_wakes_a_peer_at_rest_and_its_answer_reaches_the_asker_running_or_at_rest() {
    let mut p = Peers::open("peer-ask-wakes").await;
    let (asker, peer) = (p.asker.clone(), p.peer.clone());
    p.run(&asker, "Plan the release").await;

    // The asker still runs: the answer is steered into its turn.
    let (_, question) = p.ask(json!({ "text": "Which branch are you on?" })).await;
    let woke = p.node.turn_of(&peer).await;
    assert_eq!(woke.message.text, "Which branch are you on?");
    assert_eq!(woke.message.from, MessageFrom::Thread { thread: asker.clone() }, "from the asker");
    told_how_to_answer(woke.message.context.as_deref(), &question, &asker);
    told_from_agent(woke.message.context.as_deref(), "Asker", &asker);
    p.begin(&peer, &woke).await;
    p.answer(&question, "release/2.4").await;
    let back = p.node.steer_of(&asker, "release/2.4").await;
    assert_eq!(back.message.from, MessageFrom::Thread { thread: peer.clone() }, "from the peer");
    assert!(back.message.text.contains(&question), "which question it answers: {}", back.message.text);
    assert_eq!(back.ephemeral, Some(false), "an answer outlives the turn it was sent into");
    p.end(&peer).await;

    // Asked again, and the asking turn ends before the answer: the answer
    // wakes the asker, never left waiting in its queue.
    let (_, again) = p.ask(json!({ "text": "And the tag?" })).await;
    p.end(&asker).await;
    let woke = p.node.turn_of(&peer).await;
    told_how_to_answer(woke.message.context.as_deref(), &again, &asker);
    p.begin(&peer, &woke).await;
    p.answer(&again, "v2.4.0").await;
    let back = p.node.turn_of(&asker).await;
    assert!(back.message.text.contains("v2.4.0") && back.message.text.contains(&again), "framed with its question: {}", said(&back.message));
    assert_eq!(back.message.from, MessageFrom::Thread { thread: peer.clone() });
}

/// 2. A question to a running thread goes into its turn as a steer from
/// the asker, told the question's id and how to answer; the answer reaches
/// the asker.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_question_to_a_running_peer_is_steered_into_its_turn() {
    let mut p = Peers::open("peer-ask-running").await;
    let (asker, peer) = (p.asker.clone(), p.peer.clone());
    p.run(&peer, "Work on the parser").await;
    p.run(&asker, "Plan the release").await;

    let (_, question) = p.ask(json!({ "text": "Is the parser done?" })).await;
    let steer = p.node.steer_of(&peer, "Is the parser done?").await;
    assert_eq!(steer.message.from, MessageFrom::Thread { thread: asker.clone() });
    told_how_to_answer(steer.message.context.as_deref(), &question, &asker);
    told_from_agent(steer.message.context.as_deref(), "Asker", &asker);
    assert_eq!(steer.ephemeral, Some(true), "only for the turn it was asked in: the record gives it back if that turn ends");
    let (row, _) = p.client.thread(peer.as_str());
    assert_eq!(row["queued"], json!([]), "not queued behind the turn: {row}");

    p.answer(&question, "Yes, merged").await;
    let back = p.node.steer_of(&asker, "Yes, merged").await;
    assert_eq!(back.message.from, MessageFrom::Thread { thread: peer.clone() });
    // The answer steered back is the peer's, told as an agent's.
    told_from_agent(back.message.context.as_deref(), "Peer", &peer);
}

/// A message one agent's thread sends another wakes it told as that
/// agent's, never the member's; the member's own message is told as his.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_agents_message_is_told_as_the_agents_and_the_members_as_his() {
    let mut p = Peers::open("peer-sender-tags").await;
    let (asker, peer) = (p.asker.clone(), p.peer.clone());
    let first = p.run(&asker, "Plan the release").await;
    assert_eq!(first.message.context.as_deref(), Some("[From Its owner (member)]"), "the member's, by name");

    let call = p.call(&asker, "thread_send", json!({ "thread": peer, "text": "Ship the parser today" })).await;
    p.answer_of(&call, QUICK).await;
    let woke = p.node.turn_of(&peer).await;
    assert_eq!(woke.message.text, "Ship the parser today", "its words as written");
    assert_eq!(woke.message.from, MessageFrom::Thread { thread: asker.clone() });
    told_from_agent(woke.message.context.as_deref(), "Asker", &asker);
    assert!(!woke.message.context.as_deref().unwrap_or_default().contains("(member)]"), "never the member's");
}

impl Peers {
    /// `from` sends `to` a message with `thread_send`: what it is answered.
    async fn send(&mut self, from: &ThreadId, to: &ThreadId, text: &str) -> Value {
        let call = self.call(from, "thread_send", json!({ "thread": to, "text": text })).await;
        self.answer_of(&call, QUICK).await["output"].clone()
    }
}

/// The updates other threads send while a turn runs are the next turn's all
/// at once: in order, each with when it was sent, said to be several
/// threads'. The sender hears that they wait; a steer into the running turn
/// says what waits behind it, and so does another thread's question.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn updates_sent_to_a_busy_thread_are_one_turns_and_a_steer_says_they_wait() {
    let mut p = Peers::open("peer-queue-together").await;
    let (asker, peer) = (p.asker.clone(), p.peer.clone());
    let third = thread_id(&p.client.created("thread.create", json!({ "title": "Third", "harness": "a-harness" })));
    p.run(&peer, "Work on the parser").await;
    p.run(&asker, "Plan the release").await;
    p.run(&third, "Review it").await;

    // Nothing waits: a steer says nothing of a queue.
    p.client.done("thread.steer", json!({ "thread": peer, "text": "Mind the tests" }));
    let steer = p.node.steer_of(&peer, "Mind the tests").await;
    assert!(!steer.message.context.as_deref().unwrap_or_default().contains("unread queued"), "{:?}", steer.message.context);

    let first = p.send(&asker, &peer, "Start with the lexer").await;
    assert_eq!((&first["kind"], &first["thread_state"], &first["waiting"]), (&json!("message_queued"), &json!("running"), &json!(1)), "{first}");
    assert!(first["note"].as_str().unwrap().contains("`thread_steer`"), "{first}");
    p.send(&third, &peer, "The lexer is approved").await;
    let last = p.send(&asker, &peer, "Then stop there").await;
    assert_eq!(last["waiting"], json!(3), "{last}");

    // A steer jumps ahead of them, and says so; so does a question.
    p.client.done("thread.steer", json!({ "thread": peer, "text": "Use March" }));
    let steer = p.node.steer_of(&peer, "Use March").await;
    let context = steer.message.context.clone().unwrap();
    assert!(context.contains("[3 unread queued messages wait for this thread, sent ") && context.contains("- \"Asker\": Then stop there\n- \"Third\": The lexer is approved"), "{context}");
    assert!(context.ends_with("(member)]"), "who wrote it stays last: {context}");
    assert_eq!(steer.message.text, "Use March", "its words as written");
    let (_, question) = p.ask(json!({ "text": "Is it done?" })).await;
    let asked = p.node.steer_of(&peer, "Is it done?").await;
    let context = asked.message.context.clone().unwrap();
    assert!(context.contains("[3 unread queued messages"), "{context}");
    told_from_agent(Some(&context), "Asker", &asker);
    assert!(context.rsplit("\n\n").next().unwrap().contains(" \u{b7} sent 20"), "{context}");
    p.answer(&question, "Nearly").await;

    // It reads them itself, a page at a time.
    let call = p.call(&peer, "thread_queued_list", json!({ "limit": 2 })).await;
    let page = p.answer_of(&call, QUICK).await;
    assert_eq!((&page["thread"], &page["total"], &page["returned"], &page["next_offset"]), (&json!(peer), &json!(3), &json!(2), &json!(2)), "{page}");
    assert_eq!(page["messages"][0]["text_preview"], "Start with the lexer", "{page}");
    assert_eq!(page["messages"][0]["by"]["thread"], json!(asker), "{page}");

    p.end_into_next(&peer).await;
    let next = p.node.turn_of(&peer).await;
    let text = &next.message.text;
    assert!(text.starts_with("[Combined 3 queued updates from 2 agent threads "), "{text}");
    let at = |words: &str| text.find(words).unwrap_or_else(|| panic!("{words}: {text}"));
    assert!(at("Start with the lexer") < at("The lexer is approved") && at("The lexer is approved") < at("Then stop there"), "{text}");
    let context = next.message.context.clone().unwrap();
    assert!(context.ends_with("[Combined 3 queued updates from multiple agent threads \u{2014} none of these messages are from the member.]"), "{context}");
    assert!(!context.contains("unread queued"), "nothing is left waiting: {context}");
    p.begin(&peer, &next).await;
    p.end(&peer).await;
    let (row, _) = p.client.thread(peer.as_str());
    assert_eq!(row["queued"], json!([]), "none left to run again: {row}");
}

/// A turn that leaves messages waiting behind the one it takes says so; one
/// alone says when it was sent. A thread clears several at once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_says_what_waits_behind_it_and_a_thread_clears_it() {
    let mut p = Peers::open("peer-queue-behind").await;
    let (asker, peer) = (p.asker.clone(), p.peer.clone());
    p.run(&peer, "Work on the parser").await;
    p.run(&asker, "Plan the release").await;
    p.send(&asker, &peer, "Drop the old lexer").await;
    p.client.done("thread.send", json!({ "thread": peer, "text": "Then write the notes" }));
    p.send(&asker, &peer, "And tag it").await;
    p.end_into_next(&peer).await;

    let next = p.node.turn_of(&peer).await;
    assert_eq!(next.message.text, "Drop the old lexer", "alone, as written");
    let context = next.message.context.clone().unwrap();
    assert!(context.contains("[2 unread queued messages wait") && context.contains("- \"Asker\": And tag it\n- the member: Then write the notes"), "{context}");
    let tag = context.rsplit("\n\n").next().unwrap();
    assert!(tag.starts_with(&format!("[From agent thread \"Asker\" ({asker}) \u{b7} sent 20")), "{context}");
    p.begin(&peer, &next).await;

    // The sender takes back its own; the thread, all of its queue.
    let late = now_ms() + 60_000;
    let call = p.call(&asker, "thread_queued_clear", json!({ "thread": peer, "before_at": late })).await;
    let cleared = p.answer_of(&call, QUICK).await;
    assert_eq!((&cleared["output"]["kind"], &cleared["output"]["cleared"]), (&json!("queued_cleared"), &json!(2)), "a Home thread manages any it sees: {cleared}");
    let (row, _) = p.client.thread(peer.as_str());
    assert_eq!(row["queued"], json!([]), "{row}");
}

/// 3. A blocking question holds the asking call until the answer, which the
/// call returns; the answer is not steered into the turn as well.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_blocking_question_returns_the_answer_from_the_call() {
    let mut p = Peers::open("peer-ask-blocking").await;
    let (asker, peer) = (p.asker.clone(), p.peer.clone());
    p.run(&peer, "Work on the parser").await;
    p.run(&asker, "Plan the release").await;

    let (call, _) = p.ask(json!({ "text": "Which port does it use?", "blocking": true, "wait": 60_000 })).await;
    let steer = p.node.steer_of(&peer, "Which port does it use?").await;
    let question = p.open_question("Which port does it use?");
    told_how_to_answer(steer.message.context.as_deref(), &question, &asker);
    assert!(steer.message.context.as_deref().unwrap_or_default().contains("blocking answer"), "told it blocks");
    let (row, _) = p.client.thread(asker.as_str());
    assert_eq!(row["waiting_on"]["question"], json!(question), "the asking turn waits: {row}");
    p.node.none("the call's result before the answer", Duration::from_millis(1_500), |frame| match frame {
        HubFrame::ToolResult(result) if result.call == call => Some(result.content.clone()),
        _ => None,
    })
    .await;

    p.answer(&question, "8443").await;
    let answer = p.answer_of(&call, QUICK).await;
    assert_eq!(answer["status"], "answered", "{answer}");
    assert_eq!(answer["answer"], "8443", "{answer}");
    assert_eq!(answer["by"], json!(peer), "{answer}");
    assert_eq!(answer["question"], json!(question), "{answer}");
    assert_eq!(answer["output"]["kind"], "peer_asked", "what the record said is kept: {answer}");
    assert!(answer["revision"].is_number(), "{answer}");
    p.node.none("the answer steered as well", Duration::from_secs(2), |frame| match frame {
        HubFrame::Steer(steer) if steer.thread == asker && steer.message.text.contains("8443") => Some(steer.message.text.clone()),
        _ => None,
    })
    .await;
}

/// 4. A blocking question with no answer in time: the record's tick ends
/// the wait and the call returns, told there is no answer yet, well before
/// the call's own margin. The late answer still reaches the asker: into
/// its turn while it runs, or waking it once that turn is over.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_blocking_question_out_of_time_returns_and_the_late_answer_still_arrives() {
    let mut p = Peers::open("peer-ask-waited").await;
    let (asker, peer) = (p.asker.clone(), p.peer.clone());
    p.run(&peer, "Work on the parser").await;
    p.run(&asker, "Plan the release").await;

    let asked = Instant::now();
    let (call, _) = p.ask(json!({ "text": "Which port does it use?", "blocking": true, "wait": 1_500 })).await;
    p.node.steer_of(&peer, "Which port does it use?").await;
    let question = p.open_question("Which port does it use?");
    let answer = p.answer_of(&call, Duration::from_secs(8)).await;
    assert!(asked.elapsed() >= Duration::from_millis(1_400), "it waited its time: {:?}", asked.elapsed());
    assert!(asked.elapsed() < Duration::from_secs(8), "the record's tick ended it, not the call's margin: {:?}", asked.elapsed());
    assert_eq!(answer["status"], "waited", "{answer}");
    assert_eq!(answer["why"], "no answer yet", "{answer}");
    let (row, _) = p.client.thread(asker.as_str());
    assert_eq!(row["waiting_on"], Value::Null, "the turn no longer waits: {row}");

    // The late answer, while the asking turn runs: steered into it.
    p.answer(&question, "8443").await;
    let back = p.node.steer_of(&asker, "8443").await;
    assert_eq!(back.message.from, MessageFrom::Thread { thread: peer.clone() });

    // Again, and the asking turn ends before the late answer: it wakes the
    // asker.
    let (call, _) = p.ask(json!({ "text": "And the admin port?", "blocking": true, "wait": 1_500 })).await;
    p.node.steer_of(&peer, "And the admin port?").await;
    let question = p.open_question("And the admin port?");
    let answer = p.answer_of(&call, Duration::from_secs(8)).await;
    assert_eq!(answer["status"], "waited", "{answer}");
    p.end(&asker).await;
    p.answer(&question, "9443").await;
    let woke = p.node.turn_of(&asker).await;
    assert!(woke.message.text.contains("9443"), "{}", said(&woke.message));
}

/// 5. The peer's turn ends without an answer: the question comes back with
/// why. An asker at rest is woken by it; a waiting call returns it. A
/// waiting call whose own turn ends returns as well.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unanswered_question_wakes_the_asker_or_lets_its_call_go() {
    let mut p = Peers::open("peer-ask-unanswered").await;
    let (asker, peer) = (p.asker.clone(), p.peer.clone());

    // Not blocking, the asker at rest when the peer's turn ends.
    p.run(&peer, "Work on the parser").await;
    p.run(&asker, "Plan the release").await;
    p.ask(json!({ "text": "Is the parser done?" })).await;
    p.node.steer_of(&peer, "Is the parser done?").await;
    p.end(&asker).await;
    p.end(&peer).await;
    let woke = p.node.turn_of(&asker).await;
    assert!(woke.message.text.contains("No answer from") && woke.message.text.contains("its turn ended"), "{}", said(&woke.message));
    assert_eq!(woke.message.from, MessageFrom::Thread { thread: peer.clone() });
    p.begin(&asker, &woke).await;

    // Blocking: the call returns why, and nothing is steered as well.
    p.run(&peer, "Back to the parser").await;
    let (call, _) = p.ask(json!({ "text": "Which port does it use?", "blocking": true, "wait": 60_000 })).await;
    p.node.steer_of(&peer, "Which port does it use?").await;
    p.end(&peer).await;
    let answer = p.answer_of(&call, QUICK).await;
    assert_eq!(answer["status"], "unanswered", "{answer}");
    assert!(answer["why"].as_str().unwrap_or_default().contains("its turn ended"), "{answer}");
    assert_eq!(answer["by"], json!(peer), "{answer}");
    p.node.none("the unanswered notice steered as well", Duration::from_secs(2), |frame| match frame {
        HubFrame::Steer(steer) if steer.thread == asker && steer.message.text.contains("No answer from") => Some(steer.message.text.clone()),
        _ => None,
    })
    .await;
    let (row, _) = p.client.thread(asker.as_str());
    assert_eq!(row["queued"], json!([]), "nothing left waiting for the asker: {row}");

    // Blocking, and the asking turn itself ends: its call returns.
    p.run(&peer, "The parser again").await;
    let (call, _) = p.ask(json!({ "text": "Which host?", "blocking": true, "wait": 60_000 })).await;
    p.node.steer_of(&peer, "Which host?").await;
    p.end(&asker).await;
    let answer = p.answer_of(&call, QUICK).await;
    assert_eq!(answer["status"], "waited", "{answer}");
    assert_eq!(answer["why"], "the asking turn ended", "{answer}");
}

/// 6. (B51 P1-1, P1-2) A blocking question whose node gives the call up
/// (its harness's own time ran out): the call stops waiting at once, told
/// so, and the answer that comes after is not lost: it goes into the asking
/// turn, which still runs.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answer_after_the_node_gave_the_call_up_still_reaches_the_asker() {
    let mut p = Peers::open("peer-ask-given-up").await;
    let (asker, peer) = (p.asker.clone(), p.peer.clone());
    p.run(&peer, "Work on the parser").await;
    p.run(&asker, "Plan the release").await;

    let (call, _) = p.ask(json!({ "text": "Which port does it use?", "blocking": true, "wait": 600_000 })).await;
    p.node.steer_of(&peer, "Which port does it use?").await;
    let question = p.open_question("Which port does it use?");
    // The node gives up on the call, as it does when its wait runs out.
    p.node.stand.send(&NodeFrame::CancelToolCall(CancelToolCall { call: call.clone(), thread: asker.clone() })).await;
    let answer = p.answer_of(&call, Duration::from_secs(10)).await;
    assert_eq!(answer["status"], "waited", "{answer}");
    assert!(answer["why"].as_str().unwrap_or_default().contains("given up"), "{answer}");

    // The peer answers after: the record ends the wait with it (`waited`)
    // and no call takes it, so it is steered into the asking turn.
    p.answer(&question, "8443").await;
    let back = p.node.steer_of(&asker, "8443").await;
    assert!(back.message.text.contains(&question), "{}", back.message.text);
    assert_eq!(back.message.from, MessageFrom::Thread { thread: peer.clone() });
    assert_eq!(back.ephemeral, Some(false), "durable: if the turn ends first it goes into the next message");
}

/// 7. (B51 P2-3) A member's message and then a question wait for a thread
/// whose node is paused. Resumed, the member's message runs first, told
/// nothing of the question (it waits for a turn of its own), and that
/// turn's end does not give it back; the question's own turn is told how
/// to answer it. Two questions waiting: the second answered early, in the
/// first one's turn, leaves no copy to start another turn with.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn queued_questions_are_answered_in_their_own_turns_and_none_is_delivered_twice() {
    let mut p = Peers::open("peer-ask-queued").await;
    let (asker, peer) = (p.asker.clone(), p.peer.clone());
    p.run(&asker, "Plan the release").await;
    let node = p.node_id.clone();

    // Behind a member's message.
    p.client.done("node.pause", json!({ "node": node }));
    p.client.done("thread.send", json!({ "thread": peer, "text": "Review the draft" }));
    let (_, question) = p.ask(json!({ "text": "Which branch are you on?" })).await;
    wait("both waiting", QUICK, || {
        let (row, _) = p.client.thread(peer.as_str());
        (row["queued"].as_array().map(Vec::len) == Some(2)).then_some(())
    });
    p.client.done("node.resume", json!({ "node": node }));
    let first = p.node.turn_of(&peer).await;
    assert_eq!(first.message.text, "Review the draft");
    assert!(!first.message.context.as_deref().unwrap_or_default().contains(&question), "not this turn's to answer: {:?}", first.message.context);
    p.begin(&peer, &first).await;
    p.end_into_next(&peer).await;
    let own = p.node.turn_of(&peer).await;
    assert_eq!(own.message.text, "Which branch are you on?");
    told_how_to_answer(own.message.context.as_deref(), &question, &asker);
    assert!(!own.message.context.as_deref().unwrap_or_default().contains("\"Which branch are you on?\""), "the question is the message: not said again");
    p.begin(&peer, &own).await;
    p.answer(&question, "release/2.4").await;
    p.node.steer_of(&asker, "release/2.4").await;
    p.end(&peer).await;

    // Two questions waiting; the second is answered early.
    p.client.done("node.pause", json!({ "node": node }));
    let (_, one) = p.ask(json!({ "text": "Is the parser done?" })).await;
    let (_, two) = p.ask(json!({ "text": "Is the lexer done?" })).await;
    p.client.done("node.resume", json!({ "node": node }));
    let turn = p.node.turn_of(&peer).await;
    assert_eq!(turn.message.text, "Is the parser done?");
    let context = turn.message.context.clone().unwrap_or_default();
    assert!(context.contains(&one) && !context.contains(&two), "only its own question: {context}");
    p.begin(&peer, &turn).await;
    p.answer(&two, "The lexer is done.").await;
    p.answer(&one, "The parser is done.").await;
    p.node.steer_of(&asker, "The lexer is done.").await;
    p.node.steer_of(&asker, "The parser is done.").await;
    p.end(&peer).await;
    p.node
        .none("another turn of the peer", Duration::from_secs(3), |frame| match frame {
            HubFrame::StartTurn(turn) if turn.thread == peer => Some(turn.message.text.clone()),
            _ => None,
        })
        .await;
    let (row, _) = p.client.thread(peer.as_str());
    assert_eq!(row["queued"], json!([]), "no stray copy: {row}");
    assert_eq!(row["peer_questions"].as_array().map(Vec::len).unwrap_or(0), 0, "{row}");
    p.node
        .none("a question given back", Duration::from_millis(500), |frame| match frame {
            HubFrame::Steer(steer) if steer.thread == asker && steer.message.text.contains("No answer from") => Some(steer.message.text.clone()),
            _ => None,
        })
        .await;
}

/// B119: a thread whose turn has ended while its harness holds model work in
/// the background (a `Warm` thread whose node says `holds_work`: Claude
/// Code's background subagents) calls the hub's tools between turns, and the
/// hub answers them as it would in a turn: a command (`thread_ask_peer`, not
/// blocking) and a job (`job_start`). What only a running turn can do is
/// still refused cleanly: a blocking question has no turn to wait in.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_warm_thread_holding_background_work_calls_the_hubs_tools_between_turns() {
    let mut p = Peers::open("peer-ask-warm-background").await;
    let (asker, peer) = (p.asker.clone(), p.peer.clone());
    p.run(&asker, "Send a scout in the background").await;
    p.end(&asker).await;
    let last_seq = p.seqs[&asker];
    p.node.stand.send(&NodeFrame::State(StateFrame { thread: asker.clone(), state: LiveState::Warm, at: now_ms(), last_seq, holds_work: true, holds_background: true })).await;

    // A question that does not block: asked, and the peer is woken by it.
    let (_, question) = p.ask(json!({ "text": "Where are the fixtures?" })).await;
    let woke = p.node.turn_of(&peer).await;
    assert_eq!(woke.message.text, "Where are the fixtures?");
    assert_eq!(woke.message.from, MessageFrom::Thread { thread: asker.clone() }, "from the asker");
    told_how_to_answer(woke.message.context.as_deref(), &question, &asker);

    // A job: the hub takes it from the thread between turns as in a turn.
    // Outside any project it is the member's to approve, so the answer is
    // the ask raised for it (with no turn to hold), not a refusal.
    let call = p.call(&asker, "job_start", json!({ "thread": asker, "command": "echo warm" })).await;
    let started = p.answer_of(&call, QUICK).await;
    assert_eq!(started["output"]["kind"], "raised", "{started}");
    let ask = &started["output"]["ask"];
    assert_eq!((ask["state"].as_str(), ask["thread"].as_str()), (Some("open"), Some(asker.as_str())), "{started}");
    assert_eq!(ask["parts"][0]["spec"]["of"]["command"]["name"], "job.start", "{started}");
    assert!(ask["turn"].is_null(), "an ask raised between turns holds no turn: {started}");

    // A blocking question: only a running turn waits for an answer.
    let call = p.call(&asker, "thread_ask_peer", json!({ "thread": peer, "text": "Which port?", "blocking": true, "wait": 60_000 })).await;
    let refused = p.node.result_of(&call, QUICK).await;
    let why = refused.error.expect("a blocking question with no turn running is refused");
    assert!(why.contains("only a running turn waits for an answer"), "{why}");
}

/// A `job_start` with its `timeout_s` sent beside `sandbox`, not in it (four
/// `xlarge` jobs stopped at the default hour so), is refused at the call,
/// saying where the key goes: nothing is started or asked for it. (Through
/// `tool_run`, a thread not listed `job_start` reaches the same dispatch.)
/// The same call with the key in `sandbox` is not refused for it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_start_with_a_sandbox_key_at_its_top_is_refused_before_anything_is_done() {
    const MISPLACED: &str = "the arguments of `job_start`: `timeout_s` belongs inside `sandbox` (`sandbox: { timeout_s: ... }`), not at the top level of `job_start`";
    let mut p = Peers::open("peer-ask-job-start-misplaced").await;
    let asker = p.asker.clone();
    p.run(&asker, "Run the suite").await;
    let jobs = |p: &mut Peers| p.client.get("rows", json!({ "kind": "job" })).as_array().map_or(0, Vec::len);
    let (asks_before, jobs_before) = (p.client.asks_of(asker.as_str()).len(), jobs(&mut p));

    let misplaced = json!({ "thread": asker, "command": "cargo test", "sandbox": { "size": "xlarge", "ttl_s": 14400 }, "timeout_s": 14000 });
    let call = p.call(&asker, "job_start", misplaced).await;
    let why = p.node.result_of(&call, QUICK).await.error.expect("a misplaced `timeout_s` is refused");
    assert!(why.contains(MISPLACED), "{why}");
    let call = p.call(&asker, "job_start", json!({ "thread": asker, "command": "cargo test", "sandbox": { "timeoutt": 14000 } })).await;
    let why = p.node.result_of(&call, QUICK).await.error.expect("a key `sandbox` does not read is refused");
    assert!(why.contains("`sandbox` has no key `timeoutt`"), "{why}");
    assert_eq!((p.client.asks_of(asker.as_str()).len(), jobs(&mut p)), (asks_before, jobs_before), "nothing was asked or started for a refused call");

    // In `sandbox`, its arguments are taken, and it goes on to where it
    // would run: this hub has no sandbox provider to run it on.
    let call = p.call(&asker, "job_start", json!({ "thread": asker, "command": "cargo test", "sandbox": { "size": "xlarge", "ttl_s": 14400, "timeout_s": 14000 } })).await;
    let why = p.node.result_of(&call, QUICK).await.error.expect("no sandbox provider here");
    assert!(!why.contains("the arguments of `job_start`") && why.contains(pill_proto::sandbox_jobs::NO_HEAVY_PROVIDER_REACHES), "{why}");
    // And with no `sandbox`, its turn's job is started.
    let call = p.call(&asker, "job_start", json!({ "thread": asker, "command": "cargo test" })).await;
    let started = p.answer_of(&call, QUICK).await;
    assert_eq!(started["output"]["kind"], "created", "{started}");
    // The count tells a started call from a refused one: this one is there.
    assert_eq!(jobs(&mut p), jobs_before + 1, "the created job, and only it, is a job row");
}

/// B119: a held thread's background work calls nothing through the hub's
/// tools, as its token serves it nothing (`Seats::open`): while its project
/// is paused, or an ask of its own that blocks is open, a call between
/// turns (direct or through `tool_run`) is refused before anything is done
/// for it, and no ask is raised. Once the hold is gone it calls again. A
/// parked thread (its project stopped) calls nothing, whatever its node
/// says it holds.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_held_threads_background_work_calls_nothing_until_the_hold_is_gone() {
    const HELD: &str = "this thread is held from new work";
    let mut p = Peers::open("peer-ask-held-background").await;
    let project = p.client.created("project.create", json!({ "name": "Work" }));
    let worker = thread_id(&p.client.created("thread.create", json!({ "title": "Worker", "project": project, "harness": "a-harness" })));
    p.run(&worker, "Send a scout in the background").await;
    p.end(&worker).await;
    let last_seq = p.seqs[&worker];
    p.node.stand.send(&NodeFrame::State(StateFrame { thread: worker.clone(), state: LiveState::Warm, at: now_ms(), last_seq, holds_work: true, holds_background: true })).await;
    let asks = |p: &mut Peers| p.client.asks_of(worker.as_str()).len();

    // Its project paused: refused, directly and through `tool_run`, and
    // nothing is asked for it.
    p.client.done("project.pause", json!({ "project": project, "reason": "Holiday" }));
    let before = asks(&mut p);
    let call = p.call(&worker, "job_start", json!({ "thread": worker, "command": "echo held" })).await;
    let why = p.node.result_of(&call, QUICK).await.error.expect("a paused project's background work is refused");
    assert!(why.contains(HELD), "{why}");
    let call = p.call(&worker, "tool_run", json!({ "name": "job_start", "args": { "thread": worker, "command": "echo held" } })).await;
    let why = p.node.result_of(&call, QUICK).await.error.expect("through tool_run as well");
    assert!(why.contains(HELD), "{why}");
    assert_eq!(asks(&mut p), before, "no ask was raised for a refused call");

    // Resumed: the same call is answered (the member's to approve).
    p.client.done("project.resume", json!({ "project": project }));
    let call = p.call(&worker, "job_start", json!({ "thread": worker, "command": "echo resumed" })).await;
    let started = p.answer_of(&call, QUICK).await;
    assert_eq!(started["output"]["kind"], "raised", "{started}");
    assert_eq!(started["output"]["ask"]["parts"][0]["spec"]["of"]["command"]["name"], "job.start", "{started}");

    // An ask of its own that blocks holds it too, until it is withdrawn.
    let raised = p.client.done(
        "ask.raise",
        json!({
            "thread": worker,
            "title": "Which one?",
            "blocking": true,
            "parts": [{ "id": "which", "kind": "choice", "question": "Which one?", "required": true,
                "options": [{ "id": "a", "label": "This", "consequence": "This." }, { "id": "b", "label": "That", "consequence": "That." }] }]
        }),
    );
    let blocking = raised["output"]["ask"]["id"].as_str().unwrap_or_else(|| panic!("no ask: {raised}")).to_owned();
    let call = p.call(&worker, "board_read", json!({ "all": true })).await;
    let why = p.node.result_of(&call, QUICK).await.error.expect("blocked by its own ask");
    assert!(why.contains(HELD), "{why}");
    p.client.done("ask.withdraw", json!({ "ask": blocking }));
    let call = p.call(&worker, "board_read", json!({ "all": true })).await;
    let read = p.node.result_of(&call, QUICK).await;
    assert_eq!(read.error, None, "the ask withdrawn, it calls again");

    // Its project stopped: parked, it calls nothing.
    p.client.done("project.stop", json!({ "project": project, "reason": "Done for now" }));
    wait("the worker parked", QUICK, || (p.client.thread(worker.as_str()).0["state"] == "parked").then_some(()));
    let call = p.call(&worker, "board_read", json!({ "all": true })).await;
    let why = p.node.result_of(&call, QUICK).await.error.expect("a parked thread calls nothing");
    assert!(why.contains("this thread is parked"), "{why}");
}

/// 10. A blocking question with no end of its own, held past what one call
/// may hold (shortened here to 3 s): the call answers `waiting`, naming
/// the question, no end, and the asked thread running, and the asking turn
/// still waits on it in the record. Asked the same again, the call waits on
/// the same question (the peer is not asked twice) and returns its answer.
/// An answer that comes between two calls goes into the turn as a steer.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_wait_longer_than_one_call_spans_calls_on_the_same_question() {
    let mut p = Peers::open_with("peer-ask-spans-calls", &[("PILL_HUB_PEER_CALL_MOST_MS", "3000")]).await;
    let (asker, peer) = (p.asker.clone(), p.peer.clone());
    p.run(&peer, "Run the review").await;
    p.run(&asker, "Plan the release").await;

    let asked = Instant::now();
    let (call, _) = p.ask(json!({ "text": "Is the review through?", "blocking": true })).await;
    p.node.steer_of(&peer, "Is the review through?").await;
    let question = p.open_question("Is the review through?");
    let answer = p.answer_of(&call, Duration::from_secs(15)).await;
    assert!(asked.elapsed() >= Duration::from_millis(2_800), "held its most: {:?}", asked.elapsed());
    assert_eq!(answer["status"], "waiting", "{answer}");
    assert_eq!(answer["question"], json!(question), "{answer}");
    assert_eq!(answer["until"], Value::Null, "no end of its own: {answer}");
    assert_eq!(answer["left_ms"], Value::Null, "nothing left to count: {answer}");
    assert_eq!(answer["peer_state"], "running", "{answer}");
    assert!(answer["why"].as_str().unwrap_or_default().contains("same again"), "{answer}");
    let (row, _) = p.client.thread(asker.as_str());
    assert_eq!(row["waiting_on"]["question"], json!(question), "the turn still waits: {row}");

    // Asked the same again: the same question, not asked twice.
    let (again, _) = p.ask(json!({ "text": "Is the review through?", "blocking": true, "wait": 600_000 })).await;
    p.node.none("the question steered twice", Duration::from_millis(500), |frame| match frame {
        HubFrame::Steer(steer) if steer.thread == peer && steer.message.text.contains("Is the review through?") => Some(steer.message.text.clone()),
        _ => None,
    })
    .await;
    let (row, _) = p.client.thread(peer.as_str());
    assert_eq!(row["peer_questions"].as_array().map(Vec::len), Some(1), "one question: {row}");
    p.answer(&question, "Through, two nits.").await;
    let answer = p.answer_of(&again, QUICK).await;
    assert_eq!(answer["status"], "answered", "{answer}");
    assert_eq!(answer["question"], json!(question), "{answer}");
    assert_eq!(answer["answer"], "Through, two nits.", "{answer}");

    // An answer between calls: steered into the turn that still waits.
    let (call, _) = p.ask(json!({ "text": "And the docs?", "blocking": true, "wait": 86_400_000 })).await;
    p.node.steer_of(&peer, "And the docs?").await;
    let docs = p.open_question("And the docs?");
    let answer = p.answer_of(&call, Duration::from_secs(15)).await;
    assert_eq!(answer["status"], "waiting", "{answer}");
    assert!(answer["until"].as_i64().is_some(), "its own end: {answer}");
    assert!(answer["left_ms"].as_i64().is_some_and(|left| left > 0 && left <= 86_400_000), "what is left of it: {answer}");
    p.answer(&docs, "Docs too.").await;
    let back = p.node.steer_of(&asker, "Docs too.").await;
    assert!(back.message.text.contains(&docs), "{}", back.message.text);
    let (row, _) = p.client.thread(asker.as_str());
    assert_eq!(row["waiting_on"], Value::Null, "the answer ended the wait: {row}");
}

/// 11. A call its node made a while ago (one sent again after a reconnect
/// keeps when it was made) is held only what is left of one call's most
/// (3 s here): made that long ago, it answers `waiting` at once; made half
/// of it ago, it is held the other half. The turn then asks the same
/// again, not blocking (spaces around the words aside): it stops waiting
/// (`stopped`), nothing is asked twice, and the answer that comes later
/// still reaches the turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_call_made_a_while_ago_is_held_what_is_left_and_asked_again_not_blocking_stops() {
    let mut p = Peers::open_with("peer-ask-slice-stop", &[("PILL_HUB_PEER_CALL_MOST_MS", "3000")]).await;
    let (asker, peer) = (p.asker.clone(), p.peer.clone());
    p.run(&peer, "Run the review").await;
    p.run(&asker, "Plan the release").await;

    // Made a call's most ago: read and answered at once.
    let asked = Instant::now();
    let arguments = json!({ "thread": peer, "text": "Is the review through?", "blocking": true });
    let call = p.call_at(&asker, "thread_ask_peer", arguments, now_ms() - 3_000).await;
    let answer = p.answer_of(&call, QUICK).await;
    assert!(asked.elapsed() < Duration::from_millis(2_500), "not held its most again: {:?}", asked.elapsed());
    assert_eq!(answer["status"], "waiting", "{answer}");
    assert_eq!((&answer["until"], &answer["left_ms"]), (&Value::Null, &Value::Null), "no end of its own: {answer}");
    p.node.steer_of(&peer, "Is the review through?").await;
    let question = p.open_question("Is the review through?");
    assert_eq!(answer["question"], json!(question), "{answer}");

    // Made half of it ago: held the other half.
    let asked = Instant::now();
    let arguments = json!({ "thread": peer, "text": "Is the review through?", "blocking": true, "wait": 600_000 });
    let call = p.call_at(&asker, "thread_ask_peer", arguments, now_ms() - 1_500).await;
    let answer = p.answer_of(&call, QUICK).await;
    let held = asked.elapsed();
    assert!(held >= Duration::from_millis(1_200) && held < Duration::from_millis(2_900), "what was left of its most: {held:?}");
    assert_eq!(answer["status"], "waiting", "{answer}");
    assert_eq!(answer["question"], json!(question), "{answer}");
    assert!(answer["left_ms"].as_i64().is_some_and(|left| left > 590_000 && left <= 600_000), "what is left of the wait: {answer}");
    let (row, _) = p.client.thread(asker.as_str());
    assert_eq!(row["waiting_on"]["question"], json!(question), "the turn still waits: {row}");

    // Asked again, not blocking: it stops waiting.
    let call = p.call(&asker, "thread_ask_peer", json!({ "thread": peer, "text": "  Is the review through? " })).await;
    let answer = p.answer_of(&call, QUICK).await;
    assert_eq!(answer["output"]["kind"], "peer_asked", "{answer}");
    assert_eq!(answer["output"]["question"], json!(question), "the same question: {answer}");
    assert_eq!(answer["status"], "stopped", "{answer}");
    assert!(answer["why"].as_str().unwrap_or_default().contains("a later answer still arrives"), "{answer}");
    let (row, _) = p.client.thread(asker.as_str());
    assert_eq!(row["waiting_on"], Value::Null, "the turn no longer waits: {row}");
    p.node.none("the question steered twice", Duration::from_millis(500), |frame| match frame {
        HubFrame::Steer(steer) if steer.thread == peer && steer.message.text.contains("Is the review through?") => Some(steer.message.text.clone()),
        _ => None,
    })
    .await;
    let (row, _) = p.client.thread(peer.as_str());
    assert_eq!(row["peer_questions"].as_array().map(Vec::len), Some(1), "one question: {row}");

    // Its answer still reaches the turn.
    p.answer(&question, "Through, one nit.").await;
    let back = p.node.steer_of(&asker, "Through, one nit.").await;
    assert!(back.message.text.contains(&question), "{}", back.message.text);
}

/// 12. Hill-Climb Wave 6E: a `wait` sent with no `blocking` asks a blocking
/// question, and the call waits as one; a `blocking: false` said beside a
/// `wait` is still refused, and a `wait` of 0 asks for no block: a question
/// that does not block, asked at once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_wait_without_blocking_asks_a_blocking_question() {
    let mut p = Peers::open("peer-ask-wait-blocks").await;
    let (asker, peer) = (p.asker.clone(), p.peer.clone());
    p.run(&peer, "Work on the parser").await;
    p.run(&asker, "Plan the release").await;

    // Said outright not blocking, with a wait: refused as before.
    let call = p.call(&asker, "thread_ask_peer", json!({ "thread": peer, "text": "Which port?", "blocking": false, "wait": 1_500 })).await;
    let refused = p.node.result_of(&call, QUICK).await;
    assert!(refused.error.as_deref().is_some_and(|why| why.contains("only a blocking question waits")), "{refused:?}");

    // A wait of 0, `blocking` left out or said false: never made blocking,
    // asked as a question that does not block.
    for (n, arguments) in [json!({ "wait": 0 }), json!({ "wait": 0, "blocking": false })].into_iter().enumerate() {
        let mut arguments = arguments;
        arguments["thread"] = json!(peer);
        arguments["text"] = json!(format!("Which host, take {n}?"));
        let call = p.call(&asker, "thread_ask_peer", arguments).await;
        let answer = p.answer_of(&call, QUICK).await;
        assert_eq!(answer["output"]["kind"], "peer_asked", "{answer}");
        assert_eq!(answer["status"], Value::Null, "not held: {answer}");
        let (row, _) = p.client.thread(asker.as_str());
        assert_eq!(row["waiting_on"], Value::Null, "the turn does not wait: {row}");
    }

    // A wait, `blocking` left out (or null): a blocking question, waited out.
    for (n, arguments) in [json!({ "wait": 1_500 }), json!({ "wait": 1_500, "blocking": null })].into_iter().enumerate() {
        let mut arguments = arguments;
        arguments["thread"] = json!(peer);
        arguments["text"] = json!(format!("Which port, take {n}?"));
        let asked = Instant::now();
        let call = p.call(&asker, "thread_ask_peer", arguments).await;
        p.node.steer_of(&peer, &format!("Which port, take {n}?")).await;
        let answer = p.answer_of(&call, Duration::from_secs(8)).await;
        assert!(asked.elapsed() >= Duration::from_millis(1_400), "it waited its time: {:?}", asked.elapsed());
        assert_eq!(answer["status"], "waited", "{answer}");
        assert_eq!(answer["output"]["kind"], "peer_asked", "{answer}");
    }
}

/// 13. Hill-Climb Wave 6E: a question made blocking by its `wait` alone is
/// held no longer than a read (1 s here, the node's wait for a call being
/// 4 s), so a node that waits only on `blocking: true` never gives it up
/// first. Past the bound it answers `waiting`; asked again with `blocking:
/// true` it waits on the same question, never asked twice. A wait just
/// under the bound never hangs for the record's margin, and a question said
/// blocking is not held to the bound.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_wait_without_blocking_is_held_no_longer_than_a_read() {
    let mut p = Peers::open_with("peer-ask-wait-bounded", &[("PILL_HUB_TOOL_WAIT_MS", "4000")]).await;
    let (asker, peer) = (p.asker.clone(), p.peer.clone());
    p.run(&peer, "Run the build").await;
    p.run(&asker, "Plan the release").await;
    let not_waiting = |p: &mut Peers| {
        let asker = p.asker.to_string();
        wait("the turn no longer waiting", QUICK, || {
            let (row, _) = p.client.thread(&asker);
            row["waiting_on"].is_null().then_some(())
        })
    };

    // A wait past the bound: `waiting`, with the wait's end and the peer.
    let asked = Instant::now();
    let call = p.call(&asker, "thread_ask_peer", json!({ "thread": peer, "text": "Is it green?", "wait": 5_000 })).await;
    let answer = p.answer_of(&call, QUICK).await;
    let held = asked.elapsed();
    assert!(held >= Duration::from_millis(800) && held < Duration::from_millis(3_500), "held about a read: {held:?}");
    assert_eq!(answer["status"], "waiting", "{answer}");
    assert!(answer["until"].is_number(), "{answer}");
    assert!(answer["left_ms"].as_i64().is_some_and(|left| left > 0 && left < 5_000), "{answer}");
    assert!(answer["peer_state"].is_string(), "{answer}");
    p.node.steer_of(&peer, "Is it green?").await;
    let question = p.open_question("Is it green?");
    assert_eq!(answer["question"], json!(question), "{answer}");

    // Asked again, said blocking: the same question, waited on to its answer.
    let call = p.call(&asker, "thread_ask_peer", json!({ "thread": peer, "text": "Is it green?", "blocking": true, "wait": 60_000 })).await;
    p.node.none("the call's result before the answer", Duration::from_millis(1_500), |frame| match frame {
        HubFrame::ToolResult(result) if result.call == call => Some(result.content.clone()),
        _ => None,
    })
    .await;
    // Still open, and asked once: the peer's row lists open questions only.
    let (row, _) = p.client.thread(peer.as_str());
    assert_eq!(row["peer_questions"].as_array().map(|q| q.iter().filter(|q| q["text"] == "Is it green?").count()), Some(1), "asked once: {row}");
    p.answer(&question, "Green.").await;
    let answer = p.answer_of(&call, QUICK).await;
    assert_eq!((&answer["status"], &answer["answer"], &answer["question"]), (&json!("answered"), &json!("Green."), &json!(question)), "{answer}");
    not_waiting(&mut p);

    // A wait just under the bound: over well before the record's margin.
    let asked = Instant::now();
    let call = p.call(&asker, "thread_ask_peer", json!({ "thread": peer, "text": "Is the build done?", "wait": 900 })).await;
    let answer = p.answer_of(&call, QUICK).await;
    let held = asked.elapsed();
    assert!(held < Duration::from_secs(5), "never held for the margin: {held:?}");
    assert!(answer["status"] == "waited" || answer["status"] == "waiting", "{answer}");
    p.node.steer_of(&peer, "Is the build done?").await;
    not_waiting(&mut p);

    // Said blocking: not held to the bound, its whole wait waited out.
    let asked = Instant::now();
    let call = p.call(&asker, "thread_ask_peer", json!({ "thread": peer, "text": "And the docs?", "blocking": true, "wait": 1_500 })).await;
    p.node.steer_of(&peer, "And the docs?").await;
    let answer = p.answer_of(&call, Duration::from_secs(15)).await;
    let held = asked.elapsed();
    assert!(held >= Duration::from_millis(1_400), "its whole wait: {held:?}");
    assert_eq!(answer["status"], "waited", "{answer}");
    assert_eq!(answer["why"], "no answer yet", "{answer}");
}

/// 14. The thread asked is at rest, and the turn its question wakes it for
/// cannot start (itm_01MAM653CC4KRFP89SA7WR2JBN): the blocking call says why
/// beside how its wait ended, held its most (3 s here) or its own time out,
/// and that `op_cancel` withdraws the question. Once a turn of that thread
/// takes the question, nothing of it is said, and the answer comes as ever.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_blocking_question_its_thread_could_not_start_on_says_why_as_its_call_ends() {
    const WHY: &str = "the harness could not be started here";
    const TEXT: &str = "Which port does it use?";
    let mut p = Peers::open_with("peer-ask-not-started", &[("PILL_HUB_PEER_CALL_MOST_MS", "3000")]).await;
    let (asker, peer) = (p.asker.clone(), p.peer.clone());
    p.run(&asker, "Plan the release").await;
    let says_why = |answer: &Value| {
        assert_eq!(answer["peer_state"], "warm", "{answer}");
        assert!(answer["peer_why"].as_str().is_some_and(|why| why.contains("failed before it took the question") && why.contains(WHY)), "{answer}");
        assert!(answer["note"].as_str().is_some_and(|note| note.contains("op_cancel")), "{answer}");
    };

    // Held its most, the turn still waiting.
    let (call, _) = p.ask(json!({ "text": TEXT, "blocking": true })).await;
    p.refused(WHY).await;
    let question = p.open_question(TEXT);
    let answer = p.answer_of(&call, Duration::from_secs(15)).await;
    assert_eq!((&answer["status"], &answer["op"]), (&json!("waiting"), &json!(format!("pa_{question}"))), "{answer}");
    assert!(answer["why"].as_str().is_some_and(|why| why.contains("same again") && !why.contains(WHY)), "how to go on is said as ever: {answer}");
    says_why(&answer);

    // Asked the same again, its own wait over first.
    let (call, _) = p.ask(json!({ "text": TEXT, "blocking": true, "wait": 1_500 })).await;
    let answer = p.answer_of(&call, Duration::from_secs(15)).await;
    assert_eq!((&answer["status"], &answer["why"], &answer["question"]), (&json!("waited"), &json!("no answer yet"), &json!(question)), "{answer}");
    says_why(&answer);

    // Its thread runs again and takes the question: nothing is wrong now.
    p.run(&peer, "Try again").await;
    wait("the question, taken", QUICK, || (!p.queued(&question)).then_some(()));
    let (call, _) = p.ask(json!({ "text": TEXT, "blocking": true })).await;
    let answer = p.answer_of(&call, Duration::from_secs(15)).await;
    assert_eq!((&answer["status"], &answer["peer_state"]), (&json!("waiting"), &json!("running")), "{answer}");
    assert_eq!((answer.get("peer_why"), answer.get("note")), (None, None), "{answer}");
    p.answer(&question, "8443").await;
    assert!(p.node.steer_of(&asker, "8443").await.message.text.contains(&question));
}

/// 15. A wall goes up between the two threads while the call is held (the
/// peer's project is sealed): the question is as open and its turn as failed
/// as before, and the call says neither why nor the peer's state, held its
/// most or its own time out.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_blocking_question_says_nothing_of_a_thread_sealed_off_while_it_waits() {
    const WHY: &str = "the harness could not be started here";
    for (name, wait_ms, status) in [("peer-ask-sealed-most", None, "waiting"), ("peer-ask-sealed-wait", Some(3_500), "waited")] {
        let mut p = Peers::open_with(name, &[("PILL_HUB_PEER_CALL_MOST_MS", "4000")]).await;
        let web = p.client.created("project.create", json!({ "name": "Web" }));
        let clients = p.client.created("project.create", json!({ "name": "Client A" }));
        p.asker = thread_id(&p.client.created("thread.create", json!({ "project": web, "title": "Asker in Web", "harness": "a-harness" })));
        p.peer = thread_id(&p.client.created("thread.create", json!({ "project": clients, "title": "Peer of Client A", "harness": "a-harness" })));
        let asker = p.asker.clone();
        p.run(&asker, "Plan the release").await;

        let (call, _) = p.ask(json!({ "text": "Which port does it use?", "blocking": true, "wait": wait_ms })).await;
        p.refused(WHY).await;
        let question = p.open_question("Which port does it use?");
        let sealed = p.client.created("compartment.create", json!({ "name": "Clients", "sealed": true }));
        p.client.done("project.set_compartment", json!({ "project": clients, "compartment": sealed }));

        let answer = p.answer_of(&call, Duration::from_secs(15)).await;
        assert_eq!((answer["status"].as_str(), answer["question"].as_str()), (Some(status), Some(question.as_str())), "{answer}");
        assert!(answer["peer_state"].is_null() && !answer.to_string().contains(WHY), "{answer}");
        assert_eq!((answer.get("peer_why"), answer.get("note")), (None, None), "{answer}");
        assert!(p.queued(&question), "the premise: still waiting, its turn failed");
        assert_eq!(p.client.thread(p.peer.as_str()).0["last_turn"]["how"], "failed");
    }
}
