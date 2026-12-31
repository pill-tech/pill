//! A parent that waits in the queue for a resource, end to end through the
//! hub and a stand-in node: a helper's answer that comes meanwhile reaches
//! the parent's harness as a turn once it has the resource, and never as an
//! empty turn the hub ends at once (B53 follow-up).

use crate::common;

use std::time::Duration;

use common::*;
use pill_proto::wire::{HelperFrame, HelperGrant, HubFrame, NodeFrame, StartTurn, ToolCallFrame, TurnEnd, TurnMark, TurnOutcome};
use pill_proto::{IdGen, ThreadId};
use serde_json::json;

const QUICK: Duration = Duration::from_secs(10);

fn turn_of(frame: &HubFrame) -> Option<StartTurn> {
    match frame {
        HubFrame::StartTurn(turn) => Some(turn.clone()),
        _ => None,
    }
}

fn grant_of(frame: &HubFrame) -> Option<HelperGrant> {
    match frame {
        HubFrame::HelperGranted(grant) => Some(grant.clone()),
        _ => None,
    }
}

async fn piece(node: &mut StandIn, piece: pill_proto::wire::EntryFrame) {
    node.send(&NodeFrame::Entry(piece)).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_helpers_answer_waits_for_its_parents_resource_and_then_runs_as_a_turn() {
    let scratch = Scratch::new("resource-wait");
    let hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (id, key) = hub.pair("the machine");
    let (project, _) = client.project_with("Prints things", json!({ "harness": "a-harness" }));
    let roles = client.get("rows", json!({ "kind": "role" })).as_array().cloned().unwrap_or_default();
    let role = roles
        .iter()
        .find(|row| row["row"]["scope"]["project"] == project.as_str() && row["row"]["project_role"] == "workhorse")
        .and_then(|row| row["row"]["id"].as_str())
        .expect("the project's workhorse role")
        .to_owned();
    client.done("role.update", json!({ "role": role, "harness": "a-harness", "at_once": 2 }));
    let hive = client.created("thread.create", json!({ "title": "Hive", "harness": "a-harness", "project": project }));
    let hid = thread_id(&hive);
    client.done("thread.send", json!({ "thread": hive, "text": "Start the one that prints" }));
    let (mut node, _) = StandIn::welcomed(&hub.address(), &id, &key).await;
    let turn = node.until("Hive's turn", turn_of).await;
    node.applied(&turn.id).await;
    piece(&mut node, mark_piece(&hid, 1, started())).await;
    node.until("Hive's start, acknowledged", |frame| acked(frame, &hid, 1)).await;

    // The parent: a workhorse Hive starts.
    let mut ids = IdGen::new();
    let made = HelperFrame { thread: ids.id(now_ms()), parent: hid.clone(), title: "The one that prints".into(), harness: "a-harness".into(), model: None, at: 0, role: Some("workhorse".into()), in_vm: None };
    node.send(&NodeFrame::Helper(made)).await;
    let grant = node.until("the leave for the parent", grant_of).await;
    node.applied(&grant.id).await;
    let pid: ThreadId = grant.thread.clone();
    let parent = pid.to_string();
    piece(&mut node, mark_piece(&pid, 1, started())).await;
    node.until("the parent's start, acknowledged", |frame| acked(frame, &pid, 1)).await;

    // Hive holds the printer; the parent asks for it and waits in the queue.
    let printer = client.created("resource.add", json!({ "name": "The printer", "at_once": 1 }));
    client.done("resource.take", json!({ "resource": printer, "by": { "kind": "thread", "thread": hive } }));
    // A worker takes one with its own tool (`resource_take`, Wave PB-4D),
    // on the socket as in its harness: with no room, it waits in the queue.
    let mut as_parent = Client::connect(&hub.socket(), json!({ "kind": "thread", "token": grant.token }));
    let took = as_parent.cmd("resource.take", json!({ "resource": printer })).unwrap_or_else(|refused| panic!("a worker's own take was refused: {refused}"));
    assert_eq!(took["output"]["kind"], "queued", "{took}");
    assert_eq!(took["output"]["who"]["thread"], parent.as_str(), "the parent itself waits: {took}");

    // It hands work to a helper and ends its turn, still waiting.
    let asked = HelperFrame { thread: ids.id(now_ms()), parent: pid.clone(), title: "The review".into(), harness: "a-harness".into(), model: None, at: 1, role: None, in_vm: None };
    node.send(&NodeFrame::Helper(asked.clone())).await;
    let review = node.until("the leave for the review", grant_of).await;
    node.applied(&review.id).await;
    let rid = review.thread.clone();
    piece(&mut node, mark_piece(&pid, 2, ended(TurnOutcome::Completed))).await;
    client.at_rest(&parent, 1, QUICK);

    // The helper answers while the parent waits for the printer: the parent
    // is told, and takes no turn yet.
    piece(&mut node, mark_piece(&rid, 1, started())).await;
    piece(&mut node, text_piece(&rid, 2, 1, false, "Reviewed: ship it.")).await;
    piece(&mut node, mark_piece(&rid, 3, ended(TurnOutcome::Completed))).await;
    client.at_rest(rid.as_str(), 0, QUICK);
    let row = wait("the parent told of the answer", QUICK, || {
        let row = client.thread(&parent).0;
        row["queued"].to_string().contains(rid.as_str()).then_some(row)
    });
    assert_eq!(row["state"], "warm", "{row}");
    assert!(row["waits_on_helpers"].as_array().is_none_or(|waits| waits.is_empty()), "{row}");
    let events = client.events();
    assert_eq!(events_of(&events, "thread.turn_started", &parent).len(), 1, "no turn while it waits");

    // Hive gives the printer back: the parent has it, and its turn takes
    // the answer it was told of.
    client.done("resource.give_back", json!({ "resource": printer, "by": { "kind": "thread", "thread": hive } }));
    let resumed = node.until("the parent's turn with the answer", |frame| turn_of(frame).filter(|turn| turn.thread == pid)).await;
    assert!(resumed.message.text.contains(rid.as_str()), "{}", resumed.message.text);
    assert!(resumed.message.text.contains("The printer"), "{}", resumed.message.text);
    node.applied(&resumed.id).await;
    let events = client.events();
    assert_eq!(events_of(&events, "thread.turn_started", &parent).len(), 2);
    assert_eq!(events_of(&events, "thread.turn_ended", &parent).len(), 1, "the turn it was given is not ended empty");
    assert_eq!(client.thread(&parent).0["state"], "running");
}

/// A running turn asks for a resource another holds, and its place in line
/// is cancelled before it ends: only that wait is over. What was queued
/// behind the turn runs once it ends, with nothing new said.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_is_queued_behind_a_turn_runs_though_its_wait_for_a_resource_was_cancelled() {
    let scratch = Scratch::new("resource-wait-cancelled");
    let hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (id, key) = hub.pair("the machine");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &id, &key).await;
    let holder = client.created("thread.create", json!({ "title": "Prints the report", "harness": "a-harness" }));
    let printer = client.created("resource.add", json!({ "name": "The printer", "at_once": 1 }));
    client.done("resource.take", json!({ "resource": printer, "by": { "kind": "thread", "thread": holder } }));

    let waiter = client.created("thread.create", json!({ "title": "Prints the plan", "harness": "a-harness" }));
    let wid = thread_id(&waiter);
    client.done("thread.send", json!({ "thread": waiter, "text": "Print the plan" }));
    let turn = node.until("its turn", turn_of).await;
    node.applied(&turn.id).await;
    piece(&mut node, mark_piece(&wid, 1, started())).await;
    node.until("its start, acknowledged", |frame| acked(frame, &wid, 1)).await;
    let who = json!({ "kind": "thread", "thread": waiter });
    let took = client.done("resource.take", json!({ "resource": printer, "by": who }));
    assert_eq!(took["output"]["kind"], "queued", "{took}");
    client.done("thread.send", json!({ "thread": waiter, "text": "Then bind it" }));

    client.done("queue.cancel", json!({ "who": who }));
    let (row, _) = client.thread(&waiter);
    assert_eq!((&row["state"], &row["queued"][0]["text"]), (&json!("running"), &json!("Then bind it")), "its turn goes on: {row}");
    piece(&mut node, mark_piece(&wid, 2, ended(TurnOutcome::Completed))).await;
    let next = tokio::time::timeout(QUICK, node.until("the turn for what was queued", turn_of)).await.expect("a turn in time");
    assert_eq!((next.thread.as_str(), next.message.text.as_str()), (waiter.as_str(), "Then bind it"));
}

/// The node shows a turn of `thread` from `seq` to `seq + 2` that wrote some
/// words, then failed on a passing fault of its provider.
async fn faults(node: &mut StandIn, thread: &ThreadId, seq: u64) {
    piece(node, mark_piece(thread, seq, started())).await;
    piece(node, text_piece(thread, seq + 1, 1, false, "Working on it")).await;
    let failed = TurnMark::Ended { outcome: TurnOutcome::Failed, error: Some("Request contains an invalid argument.".into()), how: Some(TurnEnd::Failed), grant: None, prompt_persisted: false, turn_id: None };
    piece(node, mark_piece(thread, seq + 2, failed)).await;
    node.until("the fault, acknowledged", |frame| acked(frame, thread, seq + 2)).await;
}

/// The next turn of `thread`, taken by its node: within `until`'s 30 s, past
/// the 10 s a run again waits its moment here.
async fn takes_a_turn(node: &mut StandIn, thread: &ThreadId) -> StartTurn {
    let turn = node.until("a turn of the thread", |frame| turn_of(frame).filter(|turn| &turn.thread == thread)).await;
    node.applied(&turn.id).await;
    turn
}

/// The same where the hub itself cancels that place in line: a worker's
/// turn, to be run again after a passing fault, waits its moment and in line
/// for a resource as its item is closed. Its run again is let go of, its
/// place in line with it, and its turn ends; what a peer sent it meanwhile
/// runs, with nothing new said and the resource still another's.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_is_queued_behind_a_fenced_run_again_runs_though_its_wait_for_a_resource_was_cancelled() {
    let scratch = Scratch::new("resource-wait-fenced");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_RETRY_LEAST_MS", "10000")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (id, key) = hub.pair("the machine");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &id, &key).await;
    // It holds the printer, and is the one to write to the worker: a
    // member's words would keep the run again from being let go of.
    let peer = client.created("thread.create", json!({ "title": "Prints the report", "harness": "a-harness" }));
    let peer_id = thread_id(&peer);
    client.done("thread.send", json!({ "thread": peer, "text": "Print the report" }));
    takes_a_turn(&mut node, &peer_id).await;
    piece(&mut node, mark_piece(&peer_id, 1, started())).await;
    node.until("its start, acknowledged", |frame| acked(frame, &peer_id, 1)).await;
    let printer = client.created("resource.add", json!({ "name": "The printer", "at_once": 1 }));
    client.done("resource.take", json!({ "resource": printer, "by": { "kind": "thread", "thread": peer } }));

    // The worker's first fault is run again at once, its second after a
    // wait: its turn goes on meanwhile.
    let worker = client.created("thread.create", json!({ "title": "Prints the plan", "harness": "a-harness" }));
    let worker_id = thread_id(&worker);
    let filed = client.done("item.file", json!({ "thread": worker, "title": "Print the plan", "claim": { "thread": worker, "lease": 3_600_000 } }));
    client.done("thread.send", json!({ "thread": worker, "text": "Print the plan" }));
    takes_a_turn(&mut node, &worker_id).await;
    faults(&mut node, &worker_id, 1).await;
    takes_a_turn(&mut node, &worker_id).await;
    faults(&mut node, &worker_id, 4).await;
    wait("its second run again, waiting", QUICK, || {
        let events = client.events();
        events_of(&events, "thread.turn_ended", &worker).iter().any(|end| end.to_string().contains(&format!("2 of {}", pill_hub::runner::MAX_TRANSIENT_RESUMES))).then_some(())
    });
    let took = client.done("resource.take", json!({ "resource": printer, "by": { "kind": "thread", "thread": worker } }));
    assert_eq!(took["output"]["kind"], "queued", "{took}");
    let sent = json!({ "thread": worker, "text": "Then bind it" });
    node.send(&NodeFrame::ToolCall(ToolCallFrame { call: "c-1".into(), thread: peer_id.clone(), tool: "thread_send".into(), arguments: sent, at: now_ms() })).await;
    let row = wait("the peer's message, queued", QUICK, || Some(client.thread(&worker).0).filter(|row| row["queued"].to_string().contains("Then bind it")));
    assert_eq!(row["state"], "running", "its turn goes on: {row}");

    client.done("item.close", json!({ "item": filed["output"]["item"], "proof": { "kind": "manual", "note": "Printed elsewhere." } }));
    let next = takes_a_turn(&mut node, &worker_id).await;
    assert!(next.message.text.contains("Then bind it") && !next.message.text.contains("passing error"), "{:?}", next.message.text);
    let (row, _) = client.thread(&worker);
    assert_eq!(row["last_turn"]["how"], "interrupted", "{row}");
    assert!(row["last_turn"]["reason"].as_str().is_some_and(|why| why.contains("claim")), "its run again was let go of: {row}");
    assert_eq!(client.get("queue", json!({})), json!([]), "in line for the printer no more");
}
