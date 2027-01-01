//! A lease that lapses, or a claim that is taken, just as its thread's turn
//! ends never starts that thread again, with a stand-in node.
//!
//! The record reads a turn as running until its end reaches it from the
//! node. A tick in between lapses the thread's lease and steers "Lease
//! lapsed: ..." into the turn; the node has no turn to give it to. The steer
//! is only for that turn, so it is dropped: never folded into the thread's
//! queue, where it would start a worker stopped at a usage limit straight
//! back into the limit and off its limit watch. So is "Claim revoked: ..."
//! where nothing of the thread but that turn is in flight; with anything
//! else in flight it is durable, and waits for the thread's next turn.
//!
//! - A live turn is still told, word for word.
//! - A turn stopped at a limit as its lease lapses or its claim is taken,
//!   the steer handed back before its end reaches the hub or after: nothing
//!   queued, nothing run again before the limit's reset, then resumed once
//!   by its limit watch.
//! - A claim taken as the turn of a thread its own ask blocks fails: the
//!   word is kept, and its next turn reads it.
//! - A claim taken before its thread's turn reaches any node: told durably,
//!   in that turn's context and in a turn after it.
//! - A turn held at a limit (still running to the record) is run again with
//!   its own message alone as a lease lapses; as one of its claims is taken,
//!   told so too, though its node came back or the hub restarted meanwhile;
//!   as its only claim is taken, it ends, and nothing runs again.
//! - A claim taken once that run again is made, its node away: told in it,
//!   and a stop of it still reaches the node.
//! - A claim taken while its turn's node is away, the node back without the
//!   turn: told in its carry-on; so while a run again waits its moment after
//!   a passing fault, though the hub restarts, but as its only claim is
//!   taken, when nothing runs and nothing is queued.
//! - That carry-on failing before its harness read it: told again in the run
//!   after a passing fault, a limit, or its limit watch's resume. Failing for
//!   good, the word goes with it where it was only for that turn, and reaches
//!   the next turn where it was durable, though the hub restarted meanwhile.
//!   Held at a limit and its run again refused by its node, stopped before it
//!   began or told why: the word goes with it too, in no queue.
//! - A peer's words and a member's folded into a run again waiting its
//!   moment, the hub restarted: the worker's only claim taken as that run is
//!   held at a limit, unread, it runs again all the same, with both.
//! - That run again let go by its project's stop, or by the fence of a worker
//!   left with no claim: a durable word waits in the queue as a line of its
//!   own, held by nothing, and is read once the project starts again or the
//!   worker's ask is answered.
//! - Its only claim taken once that run again is handed and unanswered, and
//!   the hub restarted: the same turn goes on and is told, none is started.
//! - The lapse aimed at the turn's end, 120 times with a 5 ms tick: no
//!   thread runs again.
//!
//! `itm_01MAHFNB61B9JMZGFBWV3JJ7N3`, `itm_01MAHHF0SB36AW5ACT13XH45QC`. Run with
//! `cargo test -p pill-hub --test limits lease_lapse_no_wake::`.

use crate::common;

use std::collections::HashMap;
use std::time::{Duration, Instant};

use common::*;
use pill_proto::wire::{Applied, HubFrame, NodeFrame, StartTurn, Steer, ToolCallFrame, TurnEnd, TurnMark, TurnOutcome, STOPPED_BEFORE_BEGAN};
use pill_proto::ThreadId;
use serde_json::{json, Value};

const QUICK: Duration = Duration::from_secs(20);
const LAPSED: &str = "Lease lapsed: ";
const REVOKED: &str = "Claim revoked: ";
/// What the id of the command that folds a missed steer holds.
const STEER_FOLDED: &str = "steer-folded:";
const CARRY_ON: &str = "Carry on from where it stopped";
/// A lease that has lapsed by the hub's next tick.
const LAPSES_NOW: i64 = 1;
const AN_HOUR: i64 = 3_600_000;
const LIMITED: &str = "429 Too Many Requests";
/// A limit naming a wait past the hub's long-wait handoff (5 minutes): the
/// turn fails for good at once, never held, and waits on its limit watch.
const LIMITED_LONG: &str = "429 Too Many Requests: rate limit reached. Retry-After: 900";
/// How often the stress below aims a lapse at a turn's end.
const AIMED: usize = 120;

fn failed(error: &str) -> TurnMark {
    TurnMark::Ended { outcome: TurnOutcome::Failed, error: Some(error.into()), how: Some(TurnEnd::Failed), grant: None, prompt_persisted: false, turn_id: None }
}

/// The next turn of `thread`, any other frame passed over.
async fn turn_of(node: &mut StandIn, thread: &ThreadId, within: Duration) -> StartTurn {
    tokio::time::timeout(
        within,
        node.until("a turn of the thread", |frame| match frame {
            HubFrame::StartTurn(turn) if &turn.thread == thread => Some(turn.clone()),
            _ => None,
        }),
    )
    .await
    .expect("a turn of the thread in time")
}

/// The next steer into `thread`'s turn.
async fn steer_of(node: &mut StandIn, thread: &ThreadId) -> Steer {
    node.until("a steer into the thread's turn", |frame| match frame {
        HubFrame::Steer(steer) if &steer.thread == thread => Some(steer.clone()),
        _ => None,
    })
    .await
}

/// The next steer into `thread`'s turn, the frame `taken` before answered
/// again each time it is sent again, as a node's inbox does.
async fn steer_answering(node: &mut StandIn, thread: &ThreadId, taken: &str) -> Steer {
    loop {
        let steer = node
            .until("a steer into the thread's turn", |frame| match frame {
                HubFrame::Steer(steer) if &steer.thread == thread => Some(Some(steer.clone())),
                HubFrame::StartTurn(turn) if turn.id == taken => Some(None),
                _ => None,
            })
            .await;
        match steer {
            Some(steer) => return steer,
            None => node.applied(taken).await,
        }
    }
}

/// Neither a turn nor a steer of any thread within `within`.
async fn nothing_sent(node: &mut StandIn, within: Duration) {
    let sent = node.until("nothing", |frame| match frame {
        HubFrame::StartTurn(turn) => Some(format!("a turn: {}", turn.message.text)),
        HubFrame::Steer(steer) => Some(format!("a steer: {}", steer.message.text)),
        _ => None,
    });
    if let Ok(sent) = tokio::time::timeout(within, sent).await {
        panic!("sent {sent}");
    }
}

/// The node takes `turn` and says it started (`seq`).
async fn starts(node: &mut StandIn, turn: &StartTurn, seq: u64) {
    node.applied(&turn.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&turn.thread, seq, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, &turn.thread, seq)).await;
}

/// The node's answer to a steer whose turn is not running there any more.
fn missed(steer: &Steer) -> NodeFrame {
    NodeFrame::Applied(Applied { id: steer.id.clone(), ok: false, error: Some("the turn it was sent into is not running".into()), stopped: false, rotated: false })
}

/// Files an item claimed by `thread` for `lease` ms; its id.
fn claimed_by(client: &mut Client, thread: &str, title: &str, lease: i64) -> String {
    let filed = client.done("item.file", json!({ "thread": thread, "title": title, "claim": { "thread": thread, "lease": lease } }));
    filed["output"]["item"].as_str().expect("the item's id").to_owned()
}

/// What a turn is told of its lease on `item` lapsing, whole.
fn lapse_text(item: &str, title: &str) -> String {
    format!(
        "What happened:\n- {LAPSED}your lease on `{item}` ({title}) lapsed and nobody holds it now. If you are still working on it, claim it again (`item_claim`) and keep renewing it; otherwise stop."
    )
}

/// The member takes `item` from the thread that claims it.
fn takes(client: &mut Client, item: &str) {
    client.done("item.hold", json!({ "item": item, "holder": { "kind": "outside", "who": "Reviewer" } }));
}

/// What a turn is told of its claim on `item` taken by [`takes`], up to why.
fn revoked_text(item: &str, title: &str) -> String {
    format!("What happened:\n- {REVOKED}your claim on `{item}` ({title}) was taken: ")
}

/// How many turns of `thread` the record started, and how many steers that
/// missed their turn were folded into its queue. By the command that queued
/// each (`Runner::fold_as`): a failed turn's own message put back and a
/// limit watch's resume are said `folded` too, under commands of their own.
fn runs_and_folds(events: &[Value], thread: &str) -> (usize, usize) {
    let folds = events_of(events, "thread.message_queued", thread).iter().filter(|e| e["cause"]["id"].as_str().is_some_and(|id| id.contains(STEER_FOLDED))).count();
    (events_of(events, "thread.turn_started", thread).len(), folds)
}

/// A live turn is told its lease lapsed, word for word and for itself
/// alone, and goes on to its end; nothing runs after it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_live_turn_is_told_its_lease_lapsed() {
    let scratch = Scratch::new("lease-lapse-live");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_TICK_MS", "50")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let worker = client.created("thread.create", json!({ "title": "Worker", "harness": "a-harness" }));
    let wid = thread_id(&worker);
    client.done("thread.send", json!({ "thread": worker, "text": "Count the files" }));
    let turn = turn_of(&mut node, &wid, QUICK).await;
    starts(&mut node, &turn, 1).await;

    let item = claimed_by(&mut client, &worker, "Count the files", LAPSES_NOW);
    let steer = steer_of(&mut node, &wid).await;
    assert_eq!(steer.message.text, lapse_text(&item, "Count the files"));
    assert_eq!(steer.ephemeral, Some(true), "only for the turn that runs");
    node.applied(&steer.id).await;

    node.send(&NodeFrame::Entry(mark_piece(&wid, 2, ended(TurnOutcome::Completed)))).await;
    node.until("the end, acknowledged", |frame| acked(frame, &wid, 2)).await;
    client.at_rest(&worker, 0, QUICK);
    nothing_sent(&mut node, Duration::from_millis(1_000)).await;
    assert_eq!(runs_and_folds(&client.events(), &worker), (1, 0));
    node.close().await;
}

/// A live turn with nothing else in flight is told its claim was taken, for
/// itself alone, and goes on to its end; nothing runs after it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_live_turn_is_told_its_claim_was_taken() {
    let scratch = Scratch::new("claim-taken-live");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_TICK_MS", "50")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let worker = client.created("thread.create", json!({ "title": "Worker", "harness": "a-harness" }));
    let wid = thread_id(&worker);
    client.done("thread.send", json!({ "thread": worker, "text": "Count the files" }));
    let turn = turn_of(&mut node, &wid, QUICK).await;
    starts(&mut node, &turn, 1).await;

    let item = claimed_by(&mut client, &worker, "Count the files", AN_HOUR);
    takes(&mut client, &item);
    let steer = steer_of(&mut node, &wid).await;
    assert!(steer.message.text.starts_with(&revoked_text(&item, "Count the files")), "{}", steer.message.text);
    assert_eq!(steer.ephemeral, Some(true), "only for the turn that runs");
    node.applied(&steer.id).await;

    node.send(&NodeFrame::Entry(mark_piece(&wid, 2, ended(TurnOutcome::Completed)))).await;
    node.until("the end, acknowledged", |frame| acked(frame, &wid, 2)).await;
    client.at_rest(&worker, 0, QUICK);
    nothing_sent(&mut node, Duration::from_millis(1_000)).await;
    assert_eq!(runs_and_folds(&client.events(), &worker), (1, 0));
    node.close().await;
}

/// How a worker loses an item as its turn ends.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Lost {
    /// Its lease on it lapses.
    Lapsed,
    /// The member takes its claim on it.
    Taken,
}

/// A worker's turn stops for good at a limit as it loses one of its items
/// (`lost`): the record still has the turn running, so it steers the word,
/// and the node hands it back. Nothing is queued and nothing runs before the
/// limit's reset; the limit watch, which its other claim keeps it on, then
/// resumes it once, told nothing of it.
///
/// `answered_first`: the node's answer to the steer reaches the hub before
/// the turn's end, else after it.
async fn stops_at_a_limit_as_it_loses_an_item(name: &str, lost: Lost, answered_first: bool) {
    let scratch = Scratch::new(name);
    let hub = HubProcess::start(
        &scratch.dir,
        &[("PILL_HUB_TICK_MS", "50"), ("PILL_HUB_RETRY_MS", "100"), ("PILL_HUB_RETRY_LEAST_MS", "50"), ("PILL_HUB_RETRY_TRIES", "1"), ("PILL_HUB_LIMIT_WATCH_MS", "1000")],
    );
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let worker = client.created("thread.create", json!({ "title": "Worker", "harness": "a-harness" }));
    let wid = thread_id(&worker);
    claimed_by(&mut client, &worker, "Count the folders", AN_HOUR);
    client.done("thread.send", json!({ "thread": worker, "text": "Count the files" }));
    // Held once at the limit, then run again: the next stop is for good.
    let first = turn_of(&mut node, &wid, QUICK).await;
    starts(&mut node, &first, 1).await;
    node.send(&NodeFrame::Entry(mark_piece(&wid, 2, failed(LIMITED)))).await;
    let again = turn_of(&mut node, &wid, QUICK).await;
    starts(&mut node, &again, 3).await;
    // Its harness read its message: nothing of it is queued again.
    node.send(&NodeFrame::Entry(text_piece(&wid, 4, 1, false, "Counting the files now."))).await;
    node.until("the words, acknowledged", |frame| acked(frame, &wid, 4)).await;

    // The turn is over on the node; the hub has yet to hear so.
    let head = match lost {
        Lost::Lapsed => {
            claimed_by(&mut client, &worker, "Count the files", LAPSES_NOW);
            LAPSED
        }
        Lost::Taken => {
            let item = claimed_by(&mut client, &worker, "Count the files", AN_HOUR);
            takes(&mut client, &item);
            REVOKED
        }
    };
    let steer = steer_of(&mut node, &wid).await;
    assert!(steer.message.text.contains(head), "{}", steer.message.text);
    assert_eq!(steer.ephemeral, Some(true), "only for the turn that runs");
    let end = NodeFrame::Entry(mark_piece(&wid, 5, failed("Usage Limit Reached\n\nYou have reached your current quota for this period. Your limit will reset in 12 seconds.")));
    let frames = if answered_first { [missed(&steer), end] } else { [end, missed(&steer)] };
    for frame in &frames {
        node.send(frame).await;
    }
    node.until("the end, acknowledged", |frame| acked(frame, &wid, 5)).await;

    // Before the reset: it stays stopped, with nothing waiting to run it.
    nothing_sent(&mut node, Duration::from_millis(3_000)).await;
    let (row, _) = client.thread(&worker);
    assert_eq!(row["last_turn"]["how"], "failed", "{row}");
    assert_ne!(row["state"], "running", "{row}");
    assert!(row["queued"].as_array().is_none_or(Vec::is_empty), "nothing queued to start it: {row}");
    let events = client.events();
    assert_eq!(runs_and_folds(&events, &worker), (1, 0), "never folded, never run again");
    let steered = events_of(&events, "thread.steered", &worker);
    let ended = events_of(&events, "thread.turn_ended", &worker);
    assert!(steered.len() == 1 && ended.len() == 1, "{steered:?} {ended:?}");
    assert!(steered[0]["seq"].as_u64() < ended[0]["seq"].as_u64(), "the premise: steered while the record had the turn running: {steered:?} {ended:?}");

    // Its limit watch still has it: resumed once the reset is past.
    let resumed = turn_of(&mut node, &wid, Duration::from_secs(30)).await;
    assert!(resumed.message.text.contains(CARRY_ON), "resumed by its limit watch: {}", resumed.message.text);
    assert!(!resumed.message.text.contains(head), "{}", resumed.message.text);
    starts(&mut node, &resumed, 6).await;
    node.send(&NodeFrame::Entry(mark_piece(&wid, 7, ended_well()))).await;
    node.until("the end, acknowledged", |frame| acked(frame, &wid, 7)).await;
    nothing_sent(&mut node, Duration::from_millis(1_500)).await;
    assert_eq!(runs_and_folds(&client.events(), &worker), (2, 0), "resumed once");
    node.close().await;
}

fn ended_well() -> TurnMark {
    ended(TurnOutcome::Completed)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_lapse_handed_back_before_the_turns_end_never_restarts_a_limited_worker() {
    stops_at_a_limit_as_it_loses_an_item("lease-lapse-answer-first", Lost::Lapsed, true).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_lapse_handed_back_after_the_turns_end_never_restarts_a_limited_worker() {
    stops_at_a_limit_as_it_loses_an_item("lease-lapse-end-first", Lost::Lapsed, false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_taken_claim_handed_back_before_the_turns_end_never_restarts_a_limited_worker() {
    stops_at_a_limit_as_it_loses_an_item("claim-taken-answer-first", Lost::Taken, true).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_taken_claim_handed_back_after_the_turns_end_never_restarts_a_limited_worker() {
    stops_at_a_limit_as_it_loses_an_item("claim-taken-end-first", Lost::Taken, false).await;
}

/// A thread its own blocking ask will resume has more to come than the turn
/// it runs: a claim taken as that turn fails is told durably. The steer that
/// missed the turn waits in its queue, starts nothing while the ask is open,
/// and is read once it is answered.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_claim_taken_as_a_blocked_threads_turn_fails_is_kept_for_its_next() {
    for answered_first in [true, false] {
        let scratch = Scratch::new(&format!("claim-taken-asked-{answered_first}"));
        let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_TICK_MS", "50")]);
        let mut client = hub.client();
        client.harness("a-harness");
        let (node_id, key) = hub.pair("the laptop");
        let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
        let worker = client.created("thread.create", json!({ "title": "Worker", "harness": "a-harness" }));
        let wid = thread_id(&worker);
        client.done("thread.send", json!({ "thread": worker, "text": "Count the files" }));
        let turn = turn_of(&mut node, &wid, QUICK).await;
        starts(&mut node, &turn, 1).await;
        node.send(&NodeFrame::Entry(text_piece(&wid, 2, 1, false, "Counting the files now."))).await;
        node.until("the words, acknowledged", |frame| acked(frame, &wid, 2)).await;
        let part = json!({ "id": "keep", "kind": "choice", "question": "Which to keep?", "required": true, "options": [{ "id": "a", "label": "Keep both", "consequence": "Both stay." }, { "id": "b", "label": "Drop the old one", "consequence": "It goes." }] });
        let raised = client.done("ask.raise", json!({ "thread": worker, "title": "Which branch stays?", "blocking": true, "parts": [part] }));
        let ask = raised["output"]["ask"]["id"].as_str().expect("the ask's id").to_owned();

        let item = claimed_by(&mut client, &worker, "Count the files", AN_HOUR);
        takes(&mut client, &item);
        let steer = steer_of(&mut node, &wid).await;
        assert!(steer.message.text.starts_with(&revoked_text(&item, "Count the files")), "{}", steer.message.text);
        assert_eq!(steer.ephemeral, Some(false), "it outlives the turn");
        let end = NodeFrame::Entry(mark_piece(&wid, 3, failed("the harness refused")));
        let frames = if answered_first { [missed(&steer), end] } else { [end, missed(&steer)] };
        for frame in &frames {
            node.send(frame).await;
        }
        node.until("the end, acknowledged", |frame| acked(frame, &wid, 3)).await;
        wait("the word kept in its queue", QUICK, || client.thread(&worker).0["queued"].to_string().contains(REVOKED).then_some(()));
        nothing_sent(&mut node, Duration::from_millis(1_000)).await;
        assert_eq!(runs_and_folds(&client.events(), &worker), (1, 1), "kept, and nothing run while it is blocked");

        client.done("ask.answer", json!({ "ask": ask, "part": "keep", "value": { "kind": "chosen", "options": ["a"] }, "through": "the app" }));
        let mut seq = 4;
        loop {
            let next = turn_of(&mut node, &wid, QUICK).await;
            if next.message.text.contains(REVOKED) {
                break;
            }
            starts(&mut node, &next, seq).await;
            node.send(&NodeFrame::Entry(mark_piece(&wid, seq + 1, ended_well()))).await;
            seq += 2;
        }
        node.close().await;
    }
}

/// A turn no node has yet (its machine is away) runs once one is there: a
/// claim taken meanwhile is told durably, in that turn's context and in a turn
/// of its own after it. So for a thread the member writes to and for a worker
/// the hub started on the item.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_claim_taken_before_its_turn_reaches_a_node_is_told_once_it_does() {
    for dispatched in [false, true] {
        let scratch = Scratch::new(&format!("claim-taken-no-node-{dispatched}"));
        let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_TICK_MS", "50"), ("PILL_HUB_NO_NODE_MS", "60000")]);
        let mut client = hub.client();
        client.harness("a-harness");
        let (node_id, key) = hub.pair("the laptop");
        let (worker, item) = if dispatched {
            let (project, _) = client.project_with("Launch", json!({ "harness": "a-harness" }));
            let role = client.created("role.create", json!({ "scope": { "kind": "project", "project": project }, "name": "Builder", "harness": "a-harness" }));
            let filed = client.done("item.file", json!({ "project": project, "title": "Count the files", "body": "Count every file, then push.", "holder": { "kind": "agent", "role": role }, "auto_dispatch": true }));
            let item = filed["output"]["item"].as_str().expect("the item's id").to_owned();
            let worker = wait("a worker started on it", QUICK, || client.get("row", json!({ "kind": "item", "id": item }))["row"]["claim"]["thread"].as_str().map(str::to_owned));
            (worker, item)
        } else {
            let worker = client.created("thread.create", json!({ "title": "Worker", "harness": "a-harness" }));
            let item = claimed_by(&mut client, &worker, "Count the files", AN_HOUR);
            client.done("thread.send", json!({ "thread": worker, "text": "Count the files" }));
            (worker, item)
        };
        let wid = thread_id(&worker);
        wait("its turn running to the record", QUICK, || (client.thread(&worker).0["state"] == "running").then_some(()));
        takes(&mut client, &item);
        wait("the word kept in its queue", QUICK, || client.thread(&worker).0["queued"].to_string().contains(REVOKED).then_some(()));

        let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
        let first = turn_of(&mut node, &wid, QUICK).await;
        assert!(!first.message.text.contains(REVOKED), "dispatched {dispatched}: its own message first: {}", first.message.text);
        assert!(first.message.context.as_deref().is_some_and(|context| context.contains(REVOKED)), "dispatched {dispatched}: told in its context: {:?}", first.message.context);
        starts(&mut node, &first, 1).await;
        node.send(&NodeFrame::Entry(mark_piece(&wid, 2, ended_well()))).await;
        let next = turn_of(&mut node, &wid, QUICK).await;
        assert!(next.message.text.contains(&revoked_text(&item, "Count the files")), "dispatched {dispatched}: {}", next.message.text);
        node.close().await;
    }
}

/// What comes between a held turn's claim being taken and its run again.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Meanwhile {
    Nothing,
    /// Its node's line drops and is back.
    NodeBack,
    /// The hub restarts, and its node is back.
    HubRestarts,
}

/// A worker's turn is held at a limit and one of its two claims is taken: it
/// is run again on the one it has left, told once that the other is gone, in
/// that run's own message. Nothing is folded into its queue and nothing runs
/// after it. `read`: its harness had read its message before the limit, so it
/// is told to carry on; else it runs again with that message, and a run that
/// fails unread at the limit again keeps the word for the next.
async fn held_as_one_of_its_claims_is_taken(name: &str, read: bool, meanwhile: Meanwhile) {
    let scratch = Scratch::new(name);
    let mut hub = HubProcess::start(
        &scratch.dir,
        &[("PILL_HUB_TICK_MS", "50"), ("PILL_HUB_RETRY_MS", "4000"), ("PILL_HUB_RETRY_LEAST_MS", "3000"), ("PILL_HUB_LIMIT_WATCH_MS", "600000")],
    );
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let worker = client.created("thread.create", json!({ "title": "Worker", "harness": "a-harness" }));
    let wid = thread_id(&worker);
    claimed_by(&mut client, &worker, "Count the folders", AN_HOUR);
    let item = claimed_by(&mut client, &worker, "Count the files", AN_HOUR);
    client.done("thread.send", json!({ "thread": worker, "text": "Count them all" }));
    let first = turn_of(&mut node, &wid, QUICK).await;
    starts(&mut node, &first, 1).await;
    let mut seq = 1;
    if read {
        seq += 1;
        node.send(&NodeFrame::Entry(text_piece(&wid, seq, 1, false, "Counting them now."))).await;
        node.until("the words, acknowledged", |frame| acked(frame, &wid, seq)).await;
    }
    seq += 1;
    node.send(&NodeFrame::Entry(mark_piece(&wid, seq, failed(LIMITED)))).await;
    wait("the turn held at its end", QUICK, || (client.thread(&worker).1["retry"]["seq"] == seq).then_some(()));

    takes(&mut client, &item);
    let steered = wait("the word steered", QUICK, || events_of(&client.events(), "thread.steered", &worker).first().map(|e| (*e).clone()));
    assert_eq!(steered["detail"]["ephemeral"], true, "only for the turn: {steered}");
    assert_eq!(client.thread(&worker).0["state"], "running", "the premise: still held");
    match meanwhile {
        Meanwhile::Nothing => {}
        Meanwhile::NodeBack => {
            node.close().await;
            node = StandIn::welcomed(&hub.address(), &node_id, &key).await.0;
        }
        Meanwhile::HubRestarts => {
            node.close().await;
            hub.stop();
            hub.start_again();
            client = hub.client();
            node = StandIn::welcomed(&hub.address(), &node_id, &key).await.0;
        }
    }

    let own = if read { CARRY_ON } else { "Count them all" };
    let told_once = |turn: &StartTurn| {
        let text = &turn.message.text;
        assert!(text.contains(own), "{meanwhile:?}: {text}");
        assert!(text.contains(&revoked_text(&item, "Count the files")) && text.matches(REVOKED).count() == 1, "{meanwhile:?}: told once: {text}");
    };
    let mut again = turn_of(&mut node, &wid, QUICK).await;
    told_once(&again);
    if !read {
        starts(&mut node, &again, seq + 1).await;
        node.send(&NodeFrame::Entry(mark_piece(&wid, seq + 2, failed(LIMITED)))).await;
        seq += 2;
        again = turn_of(&mut node, &wid, Duration::from_secs(30)).await;
        told_once(&again);
    }
    starts(&mut node, &again, seq + 1).await;
    node.send(&NodeFrame::Entry(mark_piece(&wid, seq + 2, ended_well()))).await;
    node.until("the end, acknowledged", |frame| acked(frame, &wid, seq + 2)).await;
    nothing_sent(&mut node, Duration::from_millis(1_500)).await;
    assert_eq!(runs_and_folds(&client.events(), &worker), (1, 0), "{meanwhile:?}: the one turn, nothing folded");
    let (row, _) = client.thread(&worker);
    assert!(row["queued"].as_array().is_none_or(Vec::is_empty), "{meanwhile:?}: {row}");
    node.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_held_turn_is_run_again_told_of_the_claim_it_lost() {
    held_as_one_of_its_claims_is_taken("claim-taken-held-unread", false, Meanwhile::Nothing).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_held_turn_told_to_carry_on_is_told_of_the_claim_it_lost() {
    held_as_one_of_its_claims_is_taken("claim-taken-held-read", true, Meanwhile::Nothing).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_held_turn_is_told_of_the_claim_it_lost_though_its_node_came_back() {
    held_as_one_of_its_claims_is_taken("claim-taken-held-node-back", true, Meanwhile::NodeBack).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_held_turn_is_told_of_the_claim_it_lost_though_the_hub_restarted() {
    held_as_one_of_its_claims_is_taken("claim-taken-held-restart", false, Meanwhile::HubRestarts).await;
}

/// How the run again of a held turn misses its node.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Missed {
    /// Due while its node is away.
    DueWhileAway,
    /// Handed, its node's line dropped before it answered.
    Unanswered,
}

/// A turn held at a limit is run again as its node is away (`missed`), and
/// one of its two claims is taken before the node is back (`taken`). The run
/// it then begins says so, once, with nothing folded into its queue; and the
/// member's stop of it reaches the node, never held back behind the word.
async fn a_run_again_that_missed_its_node_is_stopped(name: &str, missed: Missed, taken: bool) {
    let scratch = Scratch::new(name);
    let hub = HubProcess::start(
        &scratch.dir,
        &[("PILL_HUB_TICK_MS", "50"), ("PILL_HUB_RETRY_MS", "1500"), ("PILL_HUB_RETRY_LEAST_MS", "1200"), ("PILL_HUB_LIMIT_WATCH_MS", "600000")],
    );
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let worker = client.created("thread.create", json!({ "title": "Worker", "harness": "a-harness" }));
    let wid = thread_id(&worker);
    claimed_by(&mut client, &worker, "Count the folders", AN_HOUR);
    let item = claimed_by(&mut client, &worker, "Count the files", AN_HOUR);
    client.done("thread.send", json!({ "thread": worker, "text": "Count them all" }));
    let first = turn_of(&mut node, &wid, QUICK).await;
    starts(&mut node, &first, 1).await;
    node.send(&NodeFrame::Entry(text_piece(&wid, 2, 1, false, "Counting them now."))).await;
    node.send(&NodeFrame::Entry(mark_piece(&wid, 3, failed(LIMITED)))).await;
    wait("the turn held at its end", QUICK, || (client.thread(&worker).1["retry"]["seq"] == 3).then_some(()));
    if missed == Missed::Unanswered {
        turn_of(&mut node, &wid, QUICK).await;
    }
    node.close().await;
    // Past its hold, so its run again is made, and the line known dropped.
    tokio::time::sleep(Duration::from_millis(if missed == Missed::Unanswered { 700 } else { 4_000 })).await;
    if taken {
        takes(&mut client, &item);
        let steered = wait("the word steered", QUICK, || events_of(&client.events(), "thread.steered", &worker).first().map(|e| (*e).clone()));
        assert_eq!(steered["detail"]["ephemeral"], true, "only for the turn: {steered}");
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    assert_eq!(client.thread(&worker).0["state"], "running", "the premise");

    let (mut node, _) = StandIn::welcomed_live(&hub.address(), &node_id, &key, &[]).await;
    let again = turn_of(&mut node, &wid, QUICK).await;
    let text = &again.message.text;
    assert!(text.contains(CARRY_ON), "{missed:?}: {text}");
    assert_eq!(text.matches(REVOKED).count(), usize::from(taken), "{missed:?}: told once, if at all: {text}");
    assert!(!taken || text.contains(&revoked_text(&item, "Count the files")), "{missed:?}: {text}");
    starts(&mut node, &again, 4).await;
    node.send(&NodeFrame::Entry(text_piece(&wid, 5, 1, false, "On with it."))).await;
    node.until("the words, acknowledged", |frame| acked(frame, &wid, 5)).await;

    client.done("thread.interrupt", json!({ "thread": worker }));
    let stop = node.until("the stop", |frame| matches!(frame, HubFrame::Interrupt(order) if order.thread == wid && !order.id.contains(":away:")).then_some(()));
    tokio::time::timeout(Duration::from_secs(8), stop).await.unwrap_or_else(|_| panic!("{missed:?}, taken {taken}: the member's stop never reached the node"));
    let (row, _) = client.thread(&worker);
    assert!(row["queued"].as_array().is_none_or(Vec::is_empty), "{missed:?}: {row}");
    assert_eq!(runs_and_folds(&client.events(), &worker), (1, 0), "{missed:?}: the one turn, nothing folded");
    node.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_run_again_due_while_its_node_is_away_is_told_of_the_claim_it_lost_and_stopped() {
    a_run_again_that_missed_its_node_is_stopped("claim-taken-due-away", Missed::DueWhileAway, true).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_run_again_its_node_never_answered_is_told_of_the_claim_it_lost_and_stopped() {
    a_run_again_that_missed_its_node_is_stopped("claim-taken-unanswered", Missed::Unanswered, true).await;
}

/// The same with no claim taken.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_run_again_that_missed_its_node_with_its_claims_kept_is_stopped() {
    a_run_again_that_missed_its_node_is_stopped("claims-kept-due-away", Missed::DueWhileAway, false).await;
    a_run_again_that_missed_its_node_is_stopped("claims-kept-unanswered", Missed::Unanswered, false).await;
}

/// A turn whose node goes away has its claim taken (its only one, or one of
/// two), and the node is back without it: its carry-on, which runs whatever
/// it says, says so once. Nothing is folded into its queue, and nothing runs
/// after it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cut_turns_carry_on_is_told_of_the_claim_it_lost() {
    for other in [false, true] {
        let scratch = Scratch::new(&format!("claim-taken-cut-{other}"));
        let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_TICK_MS", "50")]);
        let mut client = hub.client();
        client.harness("a-harness");
        let (node_id, key) = hub.pair("the laptop");
        let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
        let worker = client.created("thread.create", json!({ "title": "Worker", "harness": "a-harness" }));
        let wid = thread_id(&worker);
        if other {
            claimed_by(&mut client, &worker, "Count the folders", AN_HOUR);
        }
        let item = claimed_by(&mut client, &worker, "Count the files", AN_HOUR);
        client.done("thread.send", json!({ "thread": worker, "text": "Count them all" }));
        let first = turn_of(&mut node, &wid, QUICK).await;
        starts(&mut node, &first, 1).await;
        node.send(&NodeFrame::Entry(text_piece(&wid, 2, 1, false, "Counting them now."))).await;
        node.until("the words, acknowledged", |frame| acked(frame, &wid, 2)).await;
        node.close().await;
        tokio::time::sleep(Duration::from_millis(700)).await;
        takes(&mut client, &item);
        wait("the word steered", QUICK, || (!events_of(&client.events(), "thread.steered", &worker).is_empty()).then_some(()));
        tokio::time::sleep(Duration::from_millis(500)).await;

        let (mut node, _) = StandIn::welcomed_live(&hub.address(), &node_id, &key, &[]).await;
        let next = turn_of(&mut node, &wid, Duration::from_secs(25)).await;
        let text = &next.message.text;
        assert!(next.message.id.starts_with("again-"), "other {other}: the cut turn's carry-on: {}", next.message.id);
        assert!(text.contains(&revoked_text(&item, "Count the files")) && text.matches(REVOKED).count() == 1, "other {other}: told once: {text}");
        starts(&mut node, &next, 3).await;
        node.send(&NodeFrame::Entry(mark_piece(&wid, 4, ended_well()))).await;
        node.until("the end, acknowledged", |frame| acked(frame, &wid, 4)).await;
        nothing_sent(&mut node, Duration::from_millis(1_500)).await;
        assert_eq!(runs_and_folds(&client.events(), &worker), (2, 0), "other {other}: the turn cut and its carry-on, nothing folded");
        let (row, _) = client.thread(&worker);
        assert!(row["queued"].as_array().is_none_or(Vec::is_empty), "other {other}: {row}");
        node.close().await;
    }
}

/// A worker whose turn was cut as one of its claims was taken, its node away,
/// and the carry-on that says so handed to its node, back without the turn.
struct CarryOnTold {
    _scratch: Scratch,
    hub: HubProcess,
    client: Client,
    node: StandIn,
    node_id: String,
    key: String,
    worker: String,
    wid: ThreadId,
    item: String,
    next: StartTurn,
}

/// [`CarryOnTold`], told only for its turn; with a message of the member's
/// waiting behind that turn (`queued`), told durably. Its hub runs with `env`.
async fn carry_on_told_of_a_taken_claim(name: &str, queued: bool, env: &[(&str, &str)]) -> CarryOnTold {
    let scratch = Scratch::new(name);
    let hub = HubProcess::start(&scratch.dir, &[&[("PILL_HUB_TICK_MS", "50")][..], env].concat());
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let worker = client.created("thread.create", json!({ "title": "Worker", "harness": "a-harness" }));
    let wid = thread_id(&worker);
    claimed_by(&mut client, &worker, "Count the folders", AN_HOUR);
    let item = claimed_by(&mut client, &worker, "Count the files", AN_HOUR);
    client.done("thread.send", json!({ "thread": worker, "text": "Count them all" }));
    let first = turn_of(&mut node, &wid, QUICK).await;
    starts(&mut node, &first, 1).await;
    node.send(&NodeFrame::Entry(text_piece(&wid, 2, 1, false, "Counting them now."))).await;
    node.until("the words, acknowledged", |frame| acked(frame, &wid, 2)).await;
    if queued {
        client.done("thread.send", json!({ "thread": worker, "text": "Then the docs" }));
        let (row, _) = client.thread(&worker);
        assert!(row["queued"].to_string().contains("Then the docs"), "the premise: it waits in the queue: {row}");
    }
    node.close().await;
    tokio::time::sleep(Duration::from_millis(700)).await;
    takes(&mut client, &item);
    let steered = wait("the word steered", QUICK, || events_of(&client.events(), "thread.steered", &worker).first().map(|event| (*event).clone()));
    assert_eq!(steered["detail"]["ephemeral"], !queued, "the premise: durable only with something else in flight: {steered}");
    tokio::time::sleep(Duration::from_millis(500)).await;

    let (mut node, _) = StandIn::welcomed_live(&hub.address(), &node_id, &key, &[]).await;
    let next = turn_of(&mut node, &wid, Duration::from_secs(25)).await;
    assert!(next.message.id.starts_with("again-") && next.message.text.contains(&revoked_text(&item, "Count the files")), "the premise: its carry-on says so: {:?}", next.message);
    CarryOnTold { _scratch: scratch, hub, client, node, node_id, key, worker, wid, item, next }
}

impl CarryOnTold {
    /// The hub restarted as its node runs the carry-on, the node back
    /// running it still.
    async fn hub_restarts(&mut self) {
        self.hub.stop();
        self.hub.start_again();
        self.client = self.hub.client();
        self.node = StandIn::welcomed_live(&self.hub.address(), &self.node_id, &self.key, std::slice::from_ref(&self.wid)).await.0;
    }

    /// The carry-on, started as `seq`, fails at `seq + 1` with `error`, its
    /// harness having read nothing of it; the record's row once it is over.
    async fn fails_for_good(&mut self, seq: u64, error: &str) -> Value {
        self.node.send(&NodeFrame::Entry(mark_piece(&self.wid, seq + 1, failed(error)))).await;
        self.node.until("the end, acknowledged", |frame| acked(frame, &self.wid, seq + 1)).await;
        wait("its turn ended", QUICK, || {
            let (row, _) = self.client.thread(&self.worker);
            (row["last_turn"]["how"] == "failed").then_some(row)
        })
    }
}

/// What fails a turn for good at once: no limit, and no passing fault.
const FOR_GOOD: &str = "This model is not offered to your organization.";

/// A cut turn's carry-on says one of its worker's claims was taken, only for
/// that turn, and fails for good before its harness read it. It is never
/// queued as someone's words would be, so nothing starts the worker again, a
/// harness newly there least of all; nor once the hub restarted as it ran
/// (`restarts`).
async fn a_word_only_for_its_turn_goes_with_it(name: &str, restarts: bool) {
    let mut told = carry_on_told_of_a_taken_claim(name, false, &[]).await;
    let next = told.next.clone();
    starts(&mut told.node, &next, 3).await;
    if restarts {
        told.hub_restarts().await;
    }
    let row = told.fails_for_good(3, FOR_GOOD).await;
    assert!(row["queued"].as_array().is_none_or(Vec::is_empty), "nothing queued: {row}");
    told.client.harness("b-harness");
    nothing_sent(&mut told.node, Duration::from_millis(3_000)).await;
    assert_eq!(runs_and_folds(&told.client.events(), &told.worker), (2, 0), "the turn cut and its carry-on, nothing folded");
    told.node.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_carry_on_never_read_is_not_queued_for_the_claim_it_lost() {
    a_word_only_for_its_turn_goes_with_it("claim-taken-cut-unread", false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_carry_on_never_read_is_not_queued_for_the_claim_it_lost_after_a_restart() {
    a_word_only_for_its_turn_goes_with_it("claim-taken-cut-unread-restart", true).await;
}

/// Why a node did not start a turn it was handed.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Refused {
    /// Stopped before it began, by a stop nobody asked for: no one is told.
    Quiet,
    /// It could not, and says why: the member is told.
    Told,
}

/// A cut turn's carry-on says one of its worker's claims was taken, only for
/// that turn, and is held at a limit before its harness read it. Its run
/// again, which says so too, is refused by its node (`refused`): it goes with
/// that turn, in no queue, and nothing starts the worker again, a harness
/// newly there least of all.
async fn a_word_only_for_its_turn_goes_with_its_refused_run_again(name: &str, refused: Refused) {
    const WHY: &str = "its folder is not there";
    let env = [("PILL_HUB_RETRY_MS", "1000"), ("PILL_HUB_RETRY_LEAST_MS", "500"), ("PILL_HUB_LIMIT_WATCH_MS", "600000")];
    let mut told = carry_on_told_of_a_taken_claim(name, false, &env).await;
    let next = told.next.clone();
    starts(&mut told.node, &next, 3).await;
    told.node.send(&NodeFrame::Entry(mark_piece(&told.wid, 4, failed(LIMITED)))).await;
    let again = turn_of(&mut told.node, &told.wid, QUICK).await;
    assert!(again.message.id.starts_with("again-retry-") && again.message.text.contains(REVOKED), "the premise: held, and told again: {:?}", again.message);
    let queued = |client: &mut Client, worker: &str| events_of(&client.events(), "thread.message_queued", worker).len();
    let before = queued(&mut told.client, &told.worker);
    let started = events_of(&told.client.events(), "thread.turn_started", &told.worker).len();

    let (error, how) = match refused {
        Refused::Quiet => (STOPPED_BEFORE_BEGAN, "interrupted"),
        Refused::Told => (WHY, "failed"),
    };
    told.node.send(&NodeFrame::Applied(Applied { id: again.id.clone(), ok: false, error: Some(error.into()), stopped: refused == Refused::Quiet, rotated: false })).await;
    let row = wait("its turn ended", QUICK, || {
        let (row, _) = told.client.thread(&told.worker);
        (row["state"] != "running" && row["last_turn"]["how"] == how).then_some(row)
    });
    assert!(row["queued"].as_array().is_none_or(Vec::is_empty), "{refused:?}: nothing queued: {row}");
    told.client.harness("b-harness");
    nothing_sent(&mut told.node, Duration::from_millis(3_000)).await;
    assert_eq!(queued(&mut told.client, &told.worker), before, "{refused:?}: never put back");
    assert_eq!(events_of(&told.client.events(), "thread.turn_started", &told.worker).len(), started, "{refused:?}: never run again");
    let (row, _) = told.client.thread(&told.worker);
    assert!(row["queued"].as_array().is_none_or(Vec::is_empty), "{refused:?}: {row}");
    // The member is told why it could not start, and of nothing that waits.
    let notices = told.client.get("rows", json!({ "kind": "notice" }));
    let said: Vec<&str> = notices.as_array().unwrap().iter().filter_map(|notice| notice["row"]["text"].as_str()).filter(|text| text.contains("could not start")).collect();
    match refused {
        Refused::Quiet => assert!(said.is_empty(), "{said:?}"),
        Refused::Told => assert!(said.len() == 1 && said[0].ends_with(&format!("could not start: {WHY}.")), "{said:?}"),
    }
    told.node.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_run_again_stopped_before_it_began_is_not_queued_for_the_claim_it_lost() {
    a_word_only_for_its_turn_goes_with_its_refused_run_again("claim-taken-again-stopped", Refused::Quiet).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_run_again_its_node_refuses_is_not_queued_for_the_claim_it_lost() {
    a_word_only_for_its_turn_goes_with_its_refused_run_again("claim-taken-again-refused", Refused::Told).await;
}

/// A member's message waits behind the turn cut, so the word of the claim
/// taken is durable. The carry-on it went into fails for good, unread: the
/// word still reaches the worker by its next turn, though the hub restarted
/// as the carry-on ran (`restarts`).
async fn a_durable_word_outlives_its_carry_on(name: &str, restarts: bool) {
    let mut told = carry_on_told_of_a_taken_claim(name, true, &[]).await;
    let next = told.next.clone();
    starts(&mut told.node, &next, 3).await;
    if restarts {
        told.hub_restarts().await;
    }
    told.node.send(&NodeFrame::Entry(mark_piece(&told.wid, 4, failed(FOR_GOOD)))).await;
    told.node.until("the end, acknowledged", |frame| acked(frame, &told.wid, 4)).await;
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    let (row, _) = told.client.thread(&told.worker);
    let waits = row["queued"].to_string().contains(REVOKED);
    told.client.harness("b-harness");
    let after = turn_of(&mut told.node, &told.wid, QUICK).await;
    let said = after.message.text.contains(REVOKED) || after.message.context.as_deref().is_some_and(|context| context.contains(REVOKED));
    assert!(waits || said, "the durable word is lost: queue {}, next turn {:?}", row["queued"], after.message);
    told.node.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_durable_word_of_a_claim_taken_outlives_a_carry_on_that_fails_for_good() {
    a_durable_word_outlives_its_carry_on("claim-taken-durable-unread", false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_durable_word_of_a_claim_taken_outlives_a_carry_on_that_fails_for_good_after_a_restart() {
    a_durable_word_outlives_its_carry_on("claim-taken-durable-unread-restart", true).await;
}

/// Told only for its turn that one of its claims was taken, a carry-on fails
/// unread on a passing fault: the run after it is told so too, once. That one
/// fails for good, unread as well: nothing is queued, and nothing runs again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_passing_fault_before_a_carry_on_is_read_keeps_the_word_of_the_claim_it_lost() {
    let mut told = carry_on_told_of_a_taken_claim("claim-taken-unread-passing", false, &[("PILL_HUB_RETRY_LEAST_MS", "500"), ("PILL_HUB_TRANSIENT_RESUME_MS", "500")]).await;
    let next = told.next.clone();
    starts(&mut told.node, &next, 3).await;
    told.node.send(&NodeFrame::Entry(mark_piece(&told.wid, 4, failed("Request contains an invalid argument.")))).await;
    told.node.until("the end, acknowledged", |frame| acked(frame, &told.wid, 4)).await;
    let after = turn_of(&mut told.node, &told.wid, Duration::from_secs(60)).await;
    let text = &after.message.text;
    assert!(text.contains(&revoked_text(&told.item, "Count the files")) && text.matches(REVOKED).count() == 1, "told once: {text}");

    starts(&mut told.node, &after, 5).await;
    let started = events_of(&told.client.events(), "thread.turn_started", &told.worker).len();
    told.node.send(&NodeFrame::Entry(mark_piece(&told.wid, 6, failed(FOR_GOOD)))).await;
    told.node.until("the end, acknowledged", |frame| acked(frame, &told.wid, 6)).await;
    let row = wait("its turn ended", QUICK, || {
        let (row, _) = told.client.thread(&told.worker);
        (row["state"] != "running").then_some(row)
    });
    assert!(row["queued"].as_array().is_none_or(Vec::is_empty), "nothing queued: {row}");
    told.client.harness("b-harness");
    nothing_sent(&mut told.node, Duration::from_millis(3_000)).await;
    assert_eq!(events_of(&told.client.events(), "thread.turn_started", &told.worker).len(), started, "never run again");
    told.node.close().await;
}

/// Held at a limit after its harness wrote, one of its two claims taken: run
/// again told so, it stops at the limit again, unread, and the try after it
/// is told so too, once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_limit_again_before_a_run_again_is_read_keeps_the_word_of_the_claim_it_lost() {
    let scratch = Scratch::new("claim-taken-unread-limit");
    let hub = HubProcess::start(
        &scratch.dir,
        &[("PILL_HUB_TICK_MS", "50"), ("PILL_HUB_RETRY_MS", "3000"), ("PILL_HUB_RETRY_LEAST_MS", "2000"), ("PILL_HUB_LIMIT_WATCH_MS", "600000")],
    );
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let worker = client.created("thread.create", json!({ "title": "Worker", "harness": "a-harness" }));
    let wid = thread_id(&worker);
    claimed_by(&mut client, &worker, "Count the folders", AN_HOUR);
    let item = claimed_by(&mut client, &worker, "Count the files", AN_HOUR);
    client.done("thread.send", json!({ "thread": worker, "text": "Count them all" }));
    let first = turn_of(&mut node, &wid, QUICK).await;
    starts(&mut node, &first, 1).await;
    node.send(&NodeFrame::Entry(text_piece(&wid, 2, 1, false, "Counting them now."))).await;
    node.send(&NodeFrame::Entry(mark_piece(&wid, 3, failed(LIMITED)))).await;
    wait("the turn held at its end", QUICK, || (client.thread(&worker).1["retry"]["seq"] == 3).then_some(()));
    takes(&mut client, &item);
    let again = turn_of(&mut node, &wid, Duration::from_secs(30)).await;
    assert!(again.message.text.contains(REVOKED), "the premise: the first try says so: {:?}", again.message);
    starts(&mut node, &again, 4).await;
    node.send(&NodeFrame::Entry(mark_piece(&wid, 5, failed(LIMITED)))).await;
    let after = turn_of(&mut node, &wid, Duration::from_secs(60)).await;
    let text = &after.message.text;
    assert!(text.contains(&revoked_text(&item, "Count the files")) && text.matches(REVOKED).count() == 1, "the next try, told once: {text}");
    node.close().await;
}

/// Told only for its turn that one of its claims was taken, a carry-on stops
/// for good at a limit, unread, and its limit watch has the worker: nothing
/// runs before the reset, and the turn the watch resumes it with is told.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_carry_on_never_read_at_a_limit_is_resumed_by_its_watch_told_of_the_claim_it_lost() {
    let env = [("PILL_HUB_RETRY_MS", "100"), ("PILL_HUB_RETRY_LEAST_MS", "50"), ("PILL_HUB_RETRY_TRIES", "1"), ("PILL_HUB_LIMIT_WATCH_MS", "1000")];
    let mut told = carry_on_told_of_a_taken_claim("claim-taken-unread-watched", false, &env).await;
    // Held once at the limit, then run again: the next stop is for good.
    let next = told.next.clone();
    starts(&mut told.node, &next, 3).await;
    told.node.send(&NodeFrame::Entry(mark_piece(&told.wid, 4, failed(LIMITED)))).await;
    let again = turn_of(&mut told.node, &told.wid, QUICK).await;
    assert!(again.message.text.contains(REVOKED), "the premise: held, and told again: {:?}", again.message);
    starts(&mut told.node, &again, 5).await;
    told.fails_for_good(5, "Usage Limit Reached\n\nYou have reached your current quota for this period. Your limit will reset in 12 seconds.").await;
    nothing_sent(&mut told.node, Duration::from_millis(3_000)).await;

    let resumed = turn_of(&mut told.node, &told.wid, Duration::from_secs(30)).await;
    let text = &resumed.message.text;
    assert!(text.contains(&revoked_text(&told.item, "Count the files")) && text.matches(REVOKED).count() == 1, "told once: {text}");
    told.node.close().await;
}

/// A turn cut by a passing fault waits its moment to run again, its carry-on
/// made and on no node, as a claim of its is taken. With another claim left
/// (`other`) it says so, once; with none, its turn ends by its fence, with
/// nothing queued and nothing run. So though the hub restarts meanwhile
/// (`restarts`), what was added to it kept on disk. Told so, it goes on to
/// its end, or fails for good `unread`: either way nothing runs after it.
async fn waits_to_run_again_as_a_claim_is_taken(name: &str, other: bool, restarts: bool, unread: bool) {
    let case = format!("other {other}, restarts {restarts}, unread {unread}");
    let scratch = Scratch::new(name);
    let mut hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_TICK_MS", "50"), ("PILL_HUB_RETRY_LEAST_MS", "4000")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let worker = client.created("thread.create", json!({ "title": "Worker", "harness": "a-harness" }));
    let wid = thread_id(&worker);
    if other {
        claimed_by(&mut client, &worker, "Count the folders", AN_HOUR);
    }
    let item = claimed_by(&mut client, &worker, "Count the files", AN_HOUR);
    client.done("thread.send", json!({ "thread": worker, "text": "Count them all" }));
    // The first run again goes at once; the second waits.
    for seq in [1, 4] {
        let turn = turn_of(&mut node, &wid, QUICK).await;
        starts(&mut node, &turn, seq).await;
        node.send(&NodeFrame::Entry(text_piece(&wid, seq + 1, seq, false, "Counting them now."))).await;
        node.send(&NodeFrame::Entry(mark_piece(&wid, seq + 2, failed("Request contains an invalid argument.")))).await;
        node.until("the end, acknowledged", |frame| acked(frame, &wid, seq + 2)).await;
    }
    wait("the second run again, waiting", QUICK, || events_of(&client.events(), "thread.turn_ended", &worker).iter().any(|end| end.to_string().contains("2 of 4")).then_some(()));
    let queued = |client: &mut Client| events_of(&client.events(), "thread.message_queued", &worker).len();
    let before = queued(&mut client);
    takes(&mut client, &item);
    wait("the word steered", QUICK, || (!events_of(&client.events(), "thread.steered", &worker).is_empty()).then_some(()));
    if restarts {
        // Read by the runner, not only written.
        tokio::time::sleep(Duration::from_millis(500)).await;
        node.close().await;
        hub.stop();
        hub.start_again();
        client = hub.client();
        node = StandIn::welcomed_live(&hub.address(), &node_id, &key, &[]).await.0;
    }

    if other {
        let again = turn_of(&mut node, &wid, Duration::from_secs(30)).await;
        let text = &again.message.text;
        assert!(text.contains("Carry on"), "{case}: {text}");
        assert!(text.contains(&revoked_text(&item, "Count the files")) && text.matches(REVOKED).count() == 1, "{case}: told once: {text}");
        starts(&mut node, &again, 7).await;
        let end = if unread { failed(FOR_GOOD) } else { ended_well() };
        node.send(&NodeFrame::Entry(mark_piece(&wid, 8, end))).await;
        node.until("the end, acknowledged", |frame| acked(frame, &wid, 8)).await;
        if unread {
            wait("its turn ended", QUICK, || (client.thread(&worker).0["state"] != "running").then_some(()));
            client.harness("b-harness");
        }
    } else {
        let row = wait("its turn ended", QUICK, || {
            let (row, _) = client.thread(&worker);
            (row["state"] != "running").then_some(row)
        });
        assert_eq!(row["last_turn"]["how"], "interrupted", "{case}: ended by its fence: {row}");
        client.harness("b-harness");
    }
    nothing_sent(&mut node, Duration::from_millis(3_000)).await;
    assert_eq!(queued(&mut client), before, "{case}: nothing queued");
    let (row, _) = client.thread(&worker);
    assert!(row["queued"].as_array().is_none_or(Vec::is_empty), "{case}: {row}");
    node.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_run_again_waiting_its_moment_is_told_of_the_claim_it_lost() {
    waits_to_run_again_as_a_claim_is_taken("claim-taken-waits", true, false, false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_run_again_waiting_its_moment_is_told_of_the_claim_it_lost_though_the_hub_restarted() {
    waits_to_run_again_as_a_claim_is_taken("claim-taken-waits-restart", true, true, false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_run_again_waiting_its_moment_never_read_after_a_restart_is_not_queued() {
    waits_to_run_again_as_a_claim_is_taken("claim-taken-waits-restart-unread", true, true, true).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_run_again_waiting_its_moment_that_lost_its_only_claim_never_runs() {
    waits_to_run_again_as_a_claim_is_taken("claim-taken-waits-only", false, false, false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_run_again_waiting_its_moment_that_lost_its_only_claim_never_runs_after_a_restart() {
    waits_to_run_again_as_a_claim_is_taken("claim-taken-waits-only-restart", false, true, false).await;
}

/// A worker's run again waits its moment after a passing fault as a peer,
/// then the member, steer it: both their words are folded into it, and kept
/// on disk as the hub restarts. That run stops at a limit before its harness
/// read it, and the worker's only claim is taken as it is held. The member's
/// words wait on it, whoever wrote before them: it is never fenced, and runs
/// again with all of them.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_members_words_folded_after_a_peers_are_never_fenced_after_a_restart() {
    const PEERS: &str = "Count the tables too";
    const MEMBERS: &str = "Skip the docs";
    let scratch = Scratch::new("claim-taken-peer-and-member");
    let mut hub = HubProcess::start(
        &scratch.dir,
        &[("PILL_HUB_TICK_MS", "50"), ("PILL_HUB_RETRY_MS", "5000"), ("PILL_HUB_RETRY_LEAST_MS", "4000"), ("PILL_HUB_LIMIT_WATCH_MS", "600000")],
    );
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    // The peer, in a turn of its own.
    let peer = client.created("thread.create", json!({ "title": "Peer", "harness": "a-harness" }));
    let pid = thread_id(&peer);
    client.done("thread.send", json!({ "thread": peer, "text": "Watch the count" }));
    let peers = turn_of(&mut node, &pid, QUICK).await;
    starts(&mut node, &peers, 1).await;

    let worker = client.created("thread.create", json!({ "title": "Worker", "harness": "a-harness" }));
    let wid = thread_id(&worker);
    let item = claimed_by(&mut client, &worker, "Count the files", AN_HOUR);
    client.done("thread.send", json!({ "thread": worker, "text": "Count them all" }));
    // The first run again goes at once; the second waits.
    for seq in [1, 4] {
        let turn = turn_of(&mut node, &wid, QUICK).await;
        starts(&mut node, &turn, seq).await;
        node.send(&NodeFrame::Entry(text_piece(&wid, seq + 1, seq, false, "Counting them now."))).await;
        node.send(&NodeFrame::Entry(mark_piece(&wid, seq + 2, failed("Request contains an invalid argument.")))).await;
        node.until("the end, acknowledged", |frame| acked(frame, &wid, seq + 2)).await;
    }
    wait("the second run again, waiting", QUICK, || events_of(&client.events(), "thread.turn_ended", &worker).iter().any(|end| end.to_string().contains("2 of 4")).then_some(()));
    node.send(&NodeFrame::ToolCall(ToolCallFrame { call: "c-1".into(), thread: pid.clone(), tool: "thread_steer".into(), arguments: json!({ "thread": worker, "text": PEERS }), at: now_ms() })).await;
    wait("the peer's steer", QUICK, || (events_of(&client.events(), "thread.steered", &worker).len() == 1).then_some(()));
    client.done("thread.steer", json!({ "thread": worker, "text": MEMBERS }));
    let steered = events_of(&client.events(), "thread.steered", &worker).iter().map(|event| event.to_string()).collect::<Vec<_>>();
    assert!(steered.len() == 2 && steered[0].contains(PEERS) && steered[1].contains(MEMBERS), "the premise: the peer's first: {steered:?}");
    node.send(&NodeFrame::Entry(mark_piece(&pid, 2, ended_well()))).await;
    node.until("the peer's end, acknowledged", |frame| acked(frame, &pid, 2)).await;
    // Read by the runner, not only written.
    tokio::time::sleep(Duration::from_millis(500)).await;
    node.close().await;
    hub.stop();
    hub.start_again();
    client = hub.client();
    node = StandIn::welcomed_live(&hub.address(), &node_id, &key, &[]).await.0;

    let again = turn_of(&mut node, &wid, Duration::from_secs(30)).await;
    let text = &again.message.text;
    assert!(text.contains("Carry on") && text.contains(PEERS) && text.contains(MEMBERS), "the premise: both kept on disk, in the run again: {text}");
    starts(&mut node, &again, 7).await;
    node.send(&NodeFrame::Entry(mark_piece(&wid, 8, failed(LIMITED)))).await;
    wait("the turn held, unread", QUICK, || (client.thread(&worker).1["retry"]["seq"] == 8).then_some(()));
    takes(&mut client, &item);

    let after = turn_of(&mut node, &wid, Duration::from_secs(60)).await;
    let text = &after.message.text;
    assert!(text.contains(PEERS) && text.contains(MEMBERS), "run again with both: {text}");
    let ends = events_of(&client.events(), "thread.turn_ended", &worker).iter().map(|event| event.to_string()).collect::<Vec<_>>();
    assert!(!ends.iter().any(|end| end.contains("held-fenced")), "never fenced: {ends:?}");
    starts(&mut node, &after, 9).await;
    node.send(&NodeFrame::Entry(mark_piece(&wid, 10, ended_well()))).await;
    node.until("the end, acknowledged", |frame| acked(frame, &wid, 10)).await;
    node.close().await;
}

/// Raises a blocking ask as `worker`; its id. While it is open no turn of the
/// worker starts, and a claim taken from it is told durably.
fn asks(client: &mut Client, worker: &str) -> String {
    let part = json!({ "id": "keep", "kind": "choice", "question": "Which to keep?", "required": true, "options": [{ "id": "a", "label": "Keep both", "consequence": "Both stay." }, { "id": "b", "label": "Drop the old one", "consequence": "It goes." }] });
    let raised = client.done("ask.raise", json!({ "thread": worker, "title": "Which branch stays?", "blocking": true, "parts": [part] }));
    raised["output"]["ask"]["id"].as_str().expect("the ask's id").to_owned()
}

/// Answers the ask of [`asks`].
fn answers(client: &mut Client, ask: &str) {
    client.done("ask.answer", json!({ "ask": ask, "part": "keep", "value": { "kind": "chosen", "options": ["a"] }, "through": "the app" }));
}

/// The `nth` steer into `worker`, durable: the premise of each test below.
fn told_durably(client: &mut Client, worker: &str, nth: usize) {
    let steered = wait("the word steered", QUICK, || events_of(&client.events(), "thread.steered", worker).get(nth).map(|event| (*event).clone()));
    assert_eq!(steered["detail"]["ephemeral"], false, "the premise: durable: {steered}");
}

/// `worker`'s next turns, each run to its end from `seq` on, until nothing
/// waits in its queue: what they were given, text and context. Each of
/// `once` is in exactly one of them.
async fn reads_once(client: &mut Client, node: &mut StandIn, worker: &str, mut seq: u64, once: &[&str]) -> Vec<String> {
    let wid = thread_id(worker);
    let mut read = Vec::new();
    loop {
        let next = turn_of(node, &wid, QUICK).await;
        read.push(format!("{}\n\n{}", next.message.context.as_deref().unwrap_or_default(), next.message.text));
        starts(node, &next, seq).await;
        node.send(&NodeFrame::Entry(text_piece(&wid, seq + 1, seq, false, "On it."))).await;
        node.send(&NodeFrame::Entry(mark_piece(&wid, seq + 2, ended_well()))).await;
        node.until("the end, acknowledged", |frame| acked(frame, &wid, seq + 2)).await;
        seq += 3;
        if client.thread(worker).0["queued"].as_array().is_none_or(Vec::is_empty) {
            break;
        }
    }
    nothing_sent(node, Duration::from_millis(1_500)).await;
    for said in once {
        assert_eq!(read.iter().filter(|read| read.contains(said)).count(), 1, "read in one turn: {said}: {read:#?}");
    }
    let (row, _) = client.thread(worker);
    assert!(row["queued"].as_array().is_none_or(Vec::is_empty), "nothing left waiting: {row}");
    read
}

/// A member's message waits behind the turn cut, so the word of the claim
/// taken is durable. The carry-on it went into stops unread at a limit and is
/// held as its project is stopped: once the project is started again, the
/// worker reads the word, and the member's message after it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_durable_word_of_a_claim_taken_outlives_its_projects_stop() {
    let scratch = Scratch::new("claim-taken-durable-stopped");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_TICK_MS", "50"), ("PILL_HUB_RETRY_MS", "60000"), ("PILL_HUB_RETRY_LEAST_MS", "50000"), ("PILL_HUB_LIMIT_WATCH_MS", "600000")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let project = client.created("project.create", json!({ "name": "Files" }));
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let worker = client.created("thread.create", json!({ "title": "Worker", "harness": "a-harness", "project": project }));
    let wid = thread_id(&worker);
    claimed_by(&mut client, &worker, "Count the folders", AN_HOUR);
    let item = claimed_by(&mut client, &worker, "Count the files", AN_HOUR);
    client.done("thread.send", json!({ "thread": worker, "text": "Count them all" }));
    let first = turn_of(&mut node, &wid, QUICK).await;
    starts(&mut node, &first, 1).await;
    node.send(&NodeFrame::Entry(text_piece(&wid, 2, 1, false, "Counting them now."))).await;
    node.until("the words, acknowledged", |frame| acked(frame, &wid, 2)).await;
    client.done("thread.send", json!({ "thread": worker, "text": "Then the docs" }));
    node.close().await;
    tokio::time::sleep(Duration::from_millis(700)).await;
    takes(&mut client, &item);
    told_durably(&mut client, &worker, 0);
    tokio::time::sleep(Duration::from_millis(500)).await;

    let (mut node, _) = StandIn::welcomed_live(&hub.address(), &node_id, &key, &[]).await;
    let next = turn_of(&mut node, &wid, Duration::from_secs(25)).await;
    assert!(next.message.text.contains(REVOKED), "the premise: its carry-on says so: {:?}", next.message);
    starts(&mut node, &next, 3).await;
    node.send(&NodeFrame::Entry(mark_piece(&wid, 4, failed(LIMITED)))).await;
    wait("the turn held at its end", QUICK, || (client.thread(&worker).1["retry"]["seq"] == 4).then_some(()));
    client.done("project.stop", json!({ "project": project, "reason": "for the night" }));
    nothing_sent(&mut node, Duration::from_millis(1_500)).await;
    client.done("project.start", json!({ "project": project }));
    reads_once(&mut client, &mut node, &worker, 5, &[&revoked_text(&item, "Count the files"), "]\n\nThen the docs"]).await;
    node.close().await;
}

/// A worker with its own blocking ask open, `claims` its own, its second run
/// again in a row waiting its moment after a passing fault.
struct WaitsAsking {
    _scratch: Scratch,
    hub: HubProcess,
    client: Client,
    node: StandIn,
    node_id: String,
    key: String,
    worker: String,
    project: String,
    items: Vec<String>,
    ask: String,
}

async fn waits_to_run_again_with_an_ask_open(name: &str, claims: &[&str]) -> WaitsAsking {
    let scratch = Scratch::new(name);
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_TICK_MS", "50"), ("PILL_HUB_RETRY_LEAST_MS", "4000")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let project = client.created("project.create", json!({ "name": "Files" }));
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let worker = client.created("thread.create", json!({ "title": "Worker", "harness": "a-harness", "project": project }));
    let wid = thread_id(&worker);
    let items = claims.iter().map(|title| claimed_by(&mut client, &worker, title, AN_HOUR)).collect();
    client.done("thread.send", json!({ "thread": worker, "text": "Count them all" }));
    for seq in [1, 4] {
        let turn = turn_of(&mut node, &wid, QUICK).await;
        starts(&mut node, &turn, seq).await;
        node.send(&NodeFrame::Entry(text_piece(&wid, seq + 1, seq, false, "Counting them now."))).await;
        node.send(&NodeFrame::Entry(mark_piece(&wid, seq + 2, failed("Request contains an invalid argument.")))).await;
        node.until("the end, acknowledged", |frame| acked(frame, &wid, seq + 2)).await;
    }
    wait("the second run again, waiting", QUICK, || events_of(&client.events(), "thread.turn_ended", &worker).iter().any(|end| end.to_string().contains("2 of 4")).then_some(()));
    let ask = asks(&mut client, &worker);
    WaitsAsking { _scratch: scratch, hub, client, node, node_id, key, worker, project, items, ask }
}

/// Its own blocking ask is open, so the word is durable. Its only claim is
/// taken as its run again waits its moment: the fence ends that run, though
/// the hub restarted meanwhile (`restarts`), and the word waits, starting
/// nothing. The ask answered, the worker reads both.
async fn a_durable_word_outlives_a_fence(name: &str, restarts: bool) {
    let mut w = waits_to_run_again_with_an_ask_open(name, &["Count the files"]).await;
    takes(&mut w.client, &w.items[0]);
    told_durably(&mut w.client, &w.worker, 0);
    if restarts {
        // Read by the runner, not only written.
        tokio::time::sleep(Duration::from_millis(500)).await;
        w.node.close().await;
        w.hub.stop();
        w.hub.start_again();
        w.client = w.hub.client();
        w.node = StandIn::welcomed_live(&w.hub.address(), &w.node_id, &w.key, &[]).await.0;
    }
    let row = wait("its turn ended", QUICK, || {
        let (row, _) = w.client.thread(&w.worker);
        (row["state"] != "running").then_some(row)
    });
    assert_eq!(row["last_turn"]["how"], "interrupted", "ended by its fence: {row}");
    nothing_sent(&mut w.node, Duration::from_millis(1_500)).await;
    let (row, _) = w.client.thread(&w.worker);
    let queued = row["queued"].to_string();
    assert!(queued.matches(REVOKED).count() == 1 && !queued.contains("Carry on"), "the word waits alone, once: {queued}");

    answers(&mut w.client, &w.ask);
    let read = reads_once(&mut w.client, &mut w.node, &w.worker, 7, &[&revoked_text(&w.items[0], "Count the files")]).await;
    assert!(read.iter().any(|read| read.contains("Keep both")), "its answer too: {read:#?}");
    w.node.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_durable_word_of_a_claim_taken_outlives_a_fence() {
    a_durable_word_outlives_a_fence("claim-taken-durable-fenced", false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_durable_word_of_a_claim_taken_outlives_a_fence_after_a_restart() {
    a_durable_word_outlives_a_fence("claim-taken-durable-fenced-restart", true).await;
}

/// One of its two claims is taken with its own blocking ask open, then its
/// project is stopped as its run again waits its moment: the run goes, and
/// the word is no one's to hold. Started again and its ask answered, the
/// worker reads both.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_durable_word_in_a_run_again_waiting_its_moment_outlives_its_projects_stop() {
    let mut w = waits_to_run_again_with_an_ask_open("claim-taken-durable-waits-stopped", &["Count the files", "Count the folders"]).await;
    takes(&mut w.client, &w.items[0]);
    told_durably(&mut w.client, &w.worker, 0);
    tokio::time::sleep(Duration::from_millis(500)).await;
    w.client.done("project.stop", json!({ "project": w.project, "reason": "for the night" }));
    nothing_sent(&mut w.node, Duration::from_millis(1_500)).await;
    w.client.done("project.start", json!({ "project": w.project }));
    answers(&mut w.client, &w.ask);
    let read = reads_once(&mut w.client, &mut w.node, &w.worker, 7, &[&revoked_text(&w.items[0], "Count the files")]).await;
    assert!(read.iter().any(|read| read.contains("Keep both")), "its answer too: {read:#?}");
    w.node.close().await;
}

/// Its own blocking ask open, a worker held at a limit is run again told
/// durably of one claim taken, and stops there again, unread. Its other claim
/// is taken as it is held, or, stopped for good (`for_good`), as its limit
/// watch has it: the fence lets that run go. The ask answered, the worker
/// reads that both were taken.
async fn durable_words_outlive_a_fence_at_a_limit(name: &str, for_good: bool) {
    let scratch = Scratch::new(name);
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_TICK_MS", "50"), ("PILL_HUB_RETRY_MS", "3000"), ("PILL_HUB_RETRY_LEAST_MS", "2500"), ("PILL_HUB_LIMIT_WATCH_MS", "600000")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let worker = client.created("thread.create", json!({ "title": "Worker", "harness": "a-harness" }));
    let wid = thread_id(&worker);
    let files = claimed_by(&mut client, &worker, "Count the files", AN_HOUR);
    let folders = claimed_by(&mut client, &worker, "Count the folders", AN_HOUR);
    client.done("thread.send", json!({ "thread": worker, "text": "Count them all" }));
    let first = turn_of(&mut node, &wid, QUICK).await;
    starts(&mut node, &first, 1).await;
    node.send(&NodeFrame::Entry(text_piece(&wid, 2, 1, false, "Counting them now."))).await;
    node.send(&NodeFrame::Entry(mark_piece(&wid, 3, failed(LIMITED)))).await;
    wait("the turn held at its end", QUICK, || (client.thread(&worker).1["retry"]["seq"] == 3).then_some(()));
    let ask = asks(&mut client, &worker);
    takes(&mut client, &files);
    told_durably(&mut client, &worker, 0);
    let again = turn_of(&mut node, &wid, Duration::from_secs(30)).await;
    assert!(again.message.text.contains(REVOKED), "the premise: run again, told so: {:?}", again.message);
    starts(&mut node, &again, 4).await;
    node.send(&NodeFrame::Entry(mark_piece(&wid, 5, failed(if for_good { LIMITED_LONG } else { LIMITED })))).await;
    node.until("the end, acknowledged", |frame| acked(frame, &wid, 5)).await;
    if for_good {
        wait("its message put back", QUICK, || {
            let (row, _) = client.thread(&worker);
            (row["state"] != "running" && row["queued"][0]["id"].as_str().is_some_and(|id| id.starts_with("failed-"))).then_some(())
        });
    } else {
        wait("the turn held again", QUICK, || (client.thread(&worker).1["retry"]["seq"] == 5).then_some(()));
    }
    takes(&mut client, &folders);
    wait("its run again let go", QUICK, || {
        let (row, _) = client.thread(&worker);
        let queued = row["queued"].to_string();
        (row["state"] != "running" && queued.matches(REVOKED).count() == 2 && !queued.contains("\"failed-")).then_some(())
    });
    nothing_sent(&mut node, Duration::from_millis(1_500)).await;

    answers(&mut client, &ask);
    let read = reads_once(&mut client, &mut node, &worker, 6, &[&revoked_text(&files, "Count the files"), &format!("your claim on `{folders}`")]).await;
    assert!(read.iter().any(|read| read.contains("Keep both")), "its answer too: {read:#?}");
    node.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn durable_words_of_claims_taken_outlive_the_fence_of_a_held_turn() {
    durable_words_outlive_a_fence_at_a_limit("claim-taken-durable-held-fenced", false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn durable_words_of_claims_taken_outlive_the_fence_of_a_watched_worker() {
    durable_words_outlive_a_fence_at_a_limit("claim-taken-durable-watched-fenced", true).await;
}

/// A turn cut by a passing fault has its carry-on handed to its node, whose
/// line drops before it answers. Its only claim is taken, and the hub
/// restarts. The node may run that carry-on already, so its turn is never
/// ended by its fence, and no other is started: the node back without it
/// (`runs` false) is handed it again, told once; the node back running it is
/// told in the turn it runs, which goes on to its end.
async fn a_handed_run_again_lost_its_only_claim_as_the_hub_restarts(name: &str, runs: bool) {
    let scratch = Scratch::new(name);
    let mut hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_TICK_MS", "50")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let worker = client.created("thread.create", json!({ "title": "Worker", "harness": "a-harness" }));
    let wid = thread_id(&worker);
    let item = claimed_by(&mut client, &worker, "Count the files", AN_HOUR);
    client.done("thread.send", json!({ "thread": worker, "text": "Count them all" }));
    let first = turn_of(&mut node, &wid, QUICK).await;
    starts(&mut node, &first, 1).await;
    node.send(&NodeFrame::Entry(text_piece(&wid, 2, 1, false, "Counting them now."))).await;
    node.send(&NodeFrame::Entry(mark_piece(&wid, 3, failed("Request contains an invalid argument.")))).await;
    let handed = turn_of(&mut node, &wid, QUICK).await;
    assert!(handed.message.id.starts_with("again-"), "runs {runs}: the premise, its carry-on: {}", handed.message.id);
    assert!(!handed.message.text.contains(REVOKED), "runs {runs}: {}", handed.message.text);
    node.close().await;
    // The line known dropped, then the word read by the runner.
    tokio::time::sleep(Duration::from_millis(700)).await;
    takes(&mut client, &item);
    wait("the word steered", QUICK, || (!events_of(&client.events(), "thread.steered", &worker).is_empty()).then_some(()));
    tokio::time::sleep(Duration::from_millis(500)).await;
    let (row, _) = client.thread(&worker);
    assert_eq!(row["state"], "running", "runs {runs}: the premise: {row}");
    let turns = |client: &mut Client| events_of(&client.events(), "thread.turn_started", &worker).len();
    let ends = |client: &mut Client| events_of(&client.events(), "thread.turn_ended", &worker).len();
    let before = (turns(&mut client), ends(&mut client));

    hub.stop();
    hub.start_again();
    client = hub.client();
    let live = if runs { vec![wid.clone()] } else { Vec::new() };
    let (mut node, _) = StandIn::welcomed_live(&hub.address(), &node_id, &key, &live).await;
    if runs {
        // As a node does: the answer it kept while its line was down goes
        // first, then what its turn wrote.
        node.applied(&handed.id).await;
        node.send(&NodeFrame::Entry(mark_piece(&wid, 4, started()))).await;
        let steer = tokio::time::timeout(QUICK, steer_answering(&mut node, &wid, &handed.id)).await.expect("the running turn told in time");
        assert!(steer.message.text.starts_with(&revoked_text(&item, "Count the files")), "{}", steer.message.text);
        node.applied(&steer.id).await;
    } else {
        let again = turn_of(&mut node, &wid, Duration::from_secs(30)).await;
        let text = &again.message.text;
        assert_eq!(again.message.id, handed.message.id, "the carry-on handed before");
        assert!(text.contains(&revoked_text(&item, "Count the files")) && text.matches(REVOKED).count() == 1, "told once: {text}");
        starts(&mut node, &again, 4).await;
    }
    assert_eq!((turns(&mut client), ends(&mut client)), before, "runs {runs}: the same turn goes on");
    node.send(&NodeFrame::Entry(mark_piece(&wid, 5, ended_well()))).await;
    node.until("the end, acknowledged", |frame| acked(frame, &wid, 5)).await;
    nothing_sent(&mut node, Duration::from_millis(1_500)).await;
    assert_eq!(turns(&mut client), before.0, "runs {runs}: no other turn started");
    let (row, _) = client.thread(&worker);
    assert_eq!(row["last_turn"]["how"], "completed", "runs {runs}: {row}");
    assert!(row["queued"].as_array().is_none_or(Vec::is_empty), "runs {runs}: {row}");
    node.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_run_again_handed_and_unanswered_is_told_of_its_only_claim_lost_after_a_restart() {
    a_handed_run_again_lost_its_only_claim_as_the_hub_restarts("claim-taken-handed-restart", false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_run_again_its_node_runs_already_is_told_of_its_only_claim_lost_after_a_restart() {
    a_handed_run_again_lost_its_only_claim_as_the_hub_restarts("claim-taken-running-restart", true).await;
}

/// A worker's turn is held at a limit and its only claim is taken: the turn
/// ends, and the word kept for its run again goes with it. Nothing is queued,
/// and nothing runs, nor once a harness is added and its node is back.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_held_turn_that_lost_its_only_claim_ends_and_never_runs_again() {
    let scratch = Scratch::new("claim-taken-held-only");
    let hub = HubProcess::start(
        &scratch.dir,
        &[("PILL_HUB_TICK_MS", "50"), ("PILL_HUB_RETRY_MS", "3000"), ("PILL_HUB_RETRY_LEAST_MS", "2500"), ("PILL_HUB_LIMIT_WATCH_MS", "600000")],
    );
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let worker = client.created("thread.create", json!({ "title": "Worker", "harness": "a-harness" }));
    let wid = thread_id(&worker);
    let item = claimed_by(&mut client, &worker, "Count the files", AN_HOUR);
    client.done("thread.send", json!({ "thread": worker, "text": "Count the files" }));
    let first = turn_of(&mut node, &wid, QUICK).await;
    starts(&mut node, &first, 1).await;
    node.send(&NodeFrame::Entry(text_piece(&wid, 2, 1, false, "Counting the files now."))).await;
    node.send(&NodeFrame::Entry(mark_piece(&wid, 3, failed(LIMITED)))).await;
    wait("the turn held at its end", QUICK, || (client.thread(&worker).1["retry"]["seq"] == 3).then_some(()));
    let queued = |client: &mut Client| events_of(&client.events(), "thread.message_queued", &worker).len();
    let before = queued(&mut client);

    takes(&mut client, &item);
    wait("the word steered", QUICK, || (!events_of(&client.events(), "thread.steered", &worker).is_empty()).then_some(()));
    let row = wait("the held turn ended", QUICK, || {
        let (row, _) = client.thread(&worker);
        (row["state"] != "running").then_some(row)
    });
    assert_eq!(row["last_turn"]["how"], "interrupted", "ended by its fence: {row}");
    nothing_sent(&mut node, Duration::from_millis(2_000)).await;
    client.harness("b-harness");
    node.close().await;
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    nothing_sent(&mut node, Duration::from_millis(3_000)).await;
    assert_eq!(runs_and_folds(&client.events(), &worker), (1, 0), "never folded, never run again");
    assert_eq!(queued(&mut client), before, "nothing queued");
    let (row, _) = client.thread(&worker);
    assert!(row["queued"].as_array().is_none_or(Vec::is_empty), "{row}");
    node.close().await;
}

/// A turn held at a limit runs nowhere, though the record has it running: a
/// lease lapsing meanwhile is not kept for it, so it is run again when its
/// hold is over, with its own message alone.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_lapse_while_a_turn_is_held_at_a_limit_is_not_carried_into_it() {
    let scratch = Scratch::new("lease-lapse-held");
    let hub = HubProcess::start(
        &scratch.dir,
        &[("PILL_HUB_TICK_MS", "50"), ("PILL_HUB_RETRY_MS", "3000"), ("PILL_HUB_RETRY_LEAST_MS", "2500"), ("PILL_HUB_LIMIT_WATCH_MS", "600000")],
    );
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let worker = client.created("thread.create", json!({ "title": "Worker", "harness": "a-harness" }));
    let wid = thread_id(&worker);
    client.done("thread.send", json!({ "thread": worker, "text": "Count the files" }));
    let first = turn_of(&mut node, &wid, QUICK).await;
    starts(&mut node, &first, 1).await;
    node.send(&NodeFrame::Entry(mark_piece(&wid, 2, failed(LIMITED)))).await;
    wait("the turn held at its end", QUICK, || (client.thread(&worker).1["retry"]["seq"] == 2).then_some(()));

    claimed_by(&mut client, &worker, "Count the files", LAPSES_NOW);
    wait("the lapse steered", QUICK, || (!events_of(&client.events(), "thread.steered", &worker).is_empty()).then_some(()));
    assert_eq!(client.thread(&worker).0["state"], "running", "the premise: still held");
    // No steer goes out before it is run again.
    let again = tokio::time::timeout(
        QUICK,
        node.until("the turn run again", |frame| match frame {
            HubFrame::StartTurn(turn) if turn.thread == wid => Some(Ok(turn.clone())),
            HubFrame::Steer(steer) if steer.thread == wid => Some(Err(steer.message.text.clone())),
            _ => None,
        }),
    )
    .await
    .expect("the turn run again in time")
    .unwrap_or_else(|steer| panic!("steered into a turn that runs nowhere: {steer}"));
    assert_eq!(again.message.text, "Count the files", "its own message alone");
    starts(&mut node, &again, 3).await;
    node.send(&NodeFrame::Entry(mark_piece(&wid, 4, ended_well()))).await;
    node.until("the end, acknowledged", |frame| acked(frame, &wid, 4)).await;
    nothing_sent(&mut node, Duration::from_millis(1_000)).await;
    assert_eq!(runs_and_folds(&client.events(), &worker), (1, 0));
    node.close().await;
}

/// Answers what the hub sends for `within`, as a node whose turns are all
/// over: a steer missed its turn (one only for its turn is dropped and said
/// done, as `pill-node` does; any other is handed back). A thread run again
/// is let through to its end each time, so it holds no room from the ones
/// after it: the record counts it. `said`: how far each such thread's
/// transcript has come, past the two entries of its first turn.
async fn answer_all(node: &mut StandIn, said: &mut HashMap<ThreadId, u64>, within: Duration) {
    let until = Instant::now() + within;
    loop {
        let Some(left) = until.checked_duration_since(Instant::now()).filter(|left| !left.is_zero()) else { return };
        match node.next(left).await {
            Ok(HubFrame::Steer(steer)) if steer.ephemeral == Some(true) => node.applied(&steer.id).await,
            Ok(HubFrame::Steer(steer)) => node.send(&missed(&steer)).await,
            Ok(HubFrame::StartTurn(turn)) => {
                node.applied(&turn.id).await;
                let seq = said.entry(turn.thread.clone()).or_insert(2);
                node.send(&NodeFrame::Entry(mark_piece(&turn.thread, *seq + 1, started()))).await;
                node.send(&NodeFrame::Entry(mark_piece(&turn.thread, *seq + 2, ended_well()))).await;
                *seq += 2;
            }
            Ok(HubFrame::CreateThread(create)) => node.applied(&create.id).await,
            Ok(HubFrame::Settings(settings)) => node.applied(&settings.id).await,
            Ok(HubFrame::Tools(tools)) => node.applied(&tools.id).await,
            Ok(_) => {}
            Err(why) if why == "no frame in time" => return,
            Err(why) => panic!("the line to the hub: {why}"),
        }
    }
}

/// The lapse aimed at the turn's end, [`AIMED`] times with a 5 ms tick:
/// each turn fails at a limit from 3 ms before its lease is over to 9 ms
/// after. No thread runs again, and nothing is folded into any queue.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_lapse_aimed_at_a_turns_end_never_restarts_its_thread() {
    let scratch = Scratch::new("lease-lapse-aimed");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_TICK_MS", "5"), ("PILL_HUB_LIMIT_WATCH_MS", "600000"), ("PILL_ORPHAN_CLAIM_SWEEP_MS", "3600000")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let mut workers = Vec::new();
    let mut said = HashMap::new();
    for n in 0..AIMED {
        let worker = client.created("thread.create", json!({ "title": format!("Worker {n}"), "harness": "a-harness" }));
        let wid = thread_id(&worker);
        client.done("thread.send", json!({ "thread": worker, "text": "Count the files" }));
        let turn = turn_of(&mut node, &wid, QUICK).await;
        starts(&mut node, &turn, 1).await;
        let item = claimed_by(&mut client, &worker, "Count the files", 60);
        let lease_until = client.get("row", json!({ "kind": "item", "id": item }))["row"]["claim"]["lease_until"].as_i64().unwrap_or_else(now_ms);
        let ends_at = lease_until + (n % 13) as i64 - 3;
        tokio::time::sleep(Duration::from_millis((ends_at - now_ms()).max(0) as u64)).await;
        node.send(&NodeFrame::Entry(mark_piece(&wid, 2, failed(LIMITED_LONG)))).await;
        answer_all(&mut node, &mut said, Duration::from_millis(60)).await;
        workers.push(worker);
    }
    // Whatever would still start has.
    answer_all(&mut node, &mut said, Duration::from_millis(3_000)).await;

    let events = client.events();
    let seq = |kind: &str, worker: &str| events_of(&events, kind, worker).first().and_then(|e| e["seq"].as_u64());
    let hit = workers.iter().filter(|worker| matches!((seq("thread.steered", worker), seq("thread.turn_ended", worker)), (Some(steered), Some(ended)) if steered < ended)).count();
    let ended = workers.iter().filter(|worker| seq("thread.turn_ended", worker).is_some()).count();
    let again: Vec<(&String, (usize, usize))> = workers.iter().map(|worker| (worker, runs_and_folds(&events, worker))).filter(|(_, counts)| *counts != (1, 0)).collect();
    println!("lapse aimed at a turn's end: {AIMED} turns, {hit} steered before their end was recorded, {} ran again or were folded into", again.len());
    assert_eq!(ended, AIMED, "the premise: every turn ended");
    assert!(hit >= AIMED / 10, "the premise: the lapse came before the turn's recorded end in only {hit} of {AIMED}");
    assert!(again.is_empty(), "{} of {AIMED} ran again or were folded into (turns started, steers folded): {again:?}", again.len());
    // Each waits on its limit with its own unread message put back, alone.
    for worker in &workers {
        let (row, _) = client.thread(worker);
        assert_eq!(row["last_turn"]["how"], "failed", "{row}");
        let queued: Vec<(bool, &str)> = row["queued"].as_array().map(|queued| queued.iter().map(|m| (m["id"].as_str().unwrap_or_default().starts_with("failed-"), m["text"].as_str().unwrap_or_default())).collect()).unwrap_or_default();
        assert_eq!(queued, [(true, "Count the files")], "{row}");
    }
    node.close().await;
}
