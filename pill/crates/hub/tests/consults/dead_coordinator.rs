//! A project's Hive thread that fails turn after turn on the same error,
//! calling no tool, is told of once: here when B69's runs again are spent
//! on it. The watchdog only watches: B69 runs the turn again as it would,
//! and the turn fails with why as it would. A thread that coordinates
//! nothing is never told of (B96 follow-up 5).
//!
//! Run with `cargo test -p pill-hub --test consults dead_coordinator::`.

use crate::common;

use std::time::Duration;

use common::*;
use pill_proto::wire::{HubFrame, NodeFrame, StartTurn, TurnEnd, TurnMark, TurnOutcome};
use pill_proto::ThreadId;
use serde_json::json;

const QUICK: Duration = Duration::from_secs(10);
const MOST: usize = pill_hub::runner::MAX_TRANSIENT_RESUMES as usize;
/// The hub's least wait, short here: the runs again after the first in a row
/// wait it, doubled, before they are handed over.
const LEAST: &[(&str, &str)] = &[("PILL_HUB_RETRY_LEAST_MS", "100")];
const KEY: &str = "dead-coordinator:";

/// A provider's 502, with a request id of its own each time, as Claude's
/// and Codex's errors carry.
fn bad_gateway(n: usize) -> TurnMark {
    let error = format!("502 Bad Gateway (request_id req_011CVa9Lr{n}xYqZ{n}mN8pT3wKd)");
    TurnMark::Ended { outcome: TurnOutcome::Failed, error: Some(error), how: Some(TurnEnd::Failed), grant: None, prompt_persisted: false, turn_id: None }
}

/// The next turn handed for `thread`; any other thread's (a Hive check-in
/// opened meanwhile) is passed over.
async fn a_turn(node: &mut StandIn, thread: &ThreadId) -> StartTurn {
    tokio::time::timeout(
        QUICK,
        node.until("a turn", |frame| match frame {
            HubFrame::StartTurn(turn) if &turn.thread == thread => Some(turn.clone()),
            _ => None,
        }),
    )
    .await
    .expect("a turn in time")
}

/// The node shows a turn from `seq` to `seq + 2` in which its harness wrote
/// words, and called no tool, before it ended with `end`.
async fn shown_writing(node: &mut StandIn, thread: &ThreadId, seq: u64, end: TurnMark) {
    node.send(&NodeFrame::Entry(mark_piece(thread, seq, started()))).await;
    node.send(&NodeFrame::Entry(text_piece(thread, seq + 1, 1, false, "Looking at the board"))).await;
    node.send(&NodeFrame::Entry(mark_piece(thread, seq + 2, end))).await;
    node.until("the end, acknowledged", |frame| acked(frame, thread, seq + 2)).await;
}

fn carries_on(turn: &StartTurn) -> bool {
    turn.message.text.contains("passing error") && turn.message.text.contains("Carry on")
}

fn at_rest(client: &mut Client, thread: &str) -> serde_json::Value {
    wait("the turn's end", QUICK, || {
        let (row, _) = client.thread(thread);
        (row["state"] != "running").then_some(row)
    })
}

/// The keys of the dead-coordinator notices posted so far.
fn dead_notices(client: &mut Client) -> Vec<String> {
    client
        .events()
        .iter()
        .filter(|e| e["kind"] == "notice.posted")
        .filter_map(|e| e["detail"]["key"].as_str().filter(|key| key.starts_with(KEY)).map(str::to_owned))
        .collect()
}

/// Runs the thread's message through B69's whole budget: the first try and
/// each run again fail alike, with a fresh request id each time; past the
/// budget the turn fails with why. Returns the next free piece.
async fn fails_through_its_budget(client: &mut Client, node: &mut StandIn, thread: &str, tid: &ThreadId) -> u64 {
    client.done("thread.send", json!({ "thread": thread, "text": "Plan the next wave" }));
    let mut turn = a_turn(node, tid).await;
    let mut seq = 1;
    for n in 0..MOST {
        node.applied(&turn.id).await;
        shown_writing(node, tid, seq, bad_gateway(n)).await;
        seq += 3;
        turn = a_turn(node, tid).await;
        assert!(carries_on(&turn), "run again {}: {:?}", n + 1, turn.message.text);
    }
    node.applied(&turn.id).await;
    shown_writing(node, tid, seq, bad_gateway(MOST)).await;
    seq += 3;
    let row = at_rest(client, thread);
    assert_eq!(row["last_turn"]["how"], "failed", "{row}");
    assert!(row["last_turn"].to_string().contains("502 Bad Gateway"), "{row}");
    seq
}

/// A Hive thread failing on the same 502 through B69's budget: B69 runs it
/// again [`MOST`] times and then fails it, as it would, and exactly one
/// notice names it. Failing alike again after that tells nobody again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hive_thread_failing_alike_through_its_runs_again_is_told_of_once() {
    let scratch = Scratch::new("dead-coordinator-hive");
    let hub = HubProcess::start(&scratch.dir, LEAST);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let project = client.created("project.create", json!({ "name": "Spring launch" }));
    let hive = client
        .get("rows", json!({ "kind": "role" }))
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["row"]["scope"]["project"] == project.as_str() && row["row"]["project_role"] == "hive")
        .and_then(|row| row["row"]["id"].as_str())
        .expect("the project's Hive role")
        .to_owned();
    let thread = client.created("thread.create", json!({ "title": "Coordinate the launch", "project": project, "harness": "a-harness" }));
    assert_eq!(client.thread(&thread).0["role"].as_str(), Some(hive.as_str()), "a Hive thread");
    let tid = thread_id(&thread);

    let seq = fails_through_its_budget(&mut client, &mut node, &thread, &tid).await;
    let told = wait("the notice", QUICK, || {
        let told = dead_notices(&mut client);
        (!told.is_empty()).then_some(told)
    });
    assert_eq!(told, vec![format!("{KEY}{tid}:3")], "one notice, keyed by the thread and the run's first end");
    let said = client.events().iter().find(|e| e["kind"] == "notice.posted" && e["detail"]["key"] == told[0].as_str()).cloned().expect("the notice");
    let id = said["row"]["id"].as_str().expect("the notice's id").to_owned();
    let text = client.get("rows", json!({ "kind": "notice" })).as_array().unwrap().iter().find(|row| row["row"]["id"] == id.as_str()).map(|row| row["row"]["text"].to_string()).expect("the notice's row");
    assert!(text.contains("its retries are used up"), "told as its runs again spent: {text}");

    // A new message failing alike again: B69 runs it again as before, the
    // run goes on, and nobody is told again.
    client.done("thread.send", json!({ "thread": thread, "text": "Try once more" }));
    let later = a_turn(&mut node, &tid).await;
    assert_eq!(later.message.text, "Try once more");
    node.applied(&later.id).await;
    shown_writing(&mut node, &tid, seq, bad_gateway(9)).await;
    let again = a_turn(&mut node, &tid).await;
    assert!(carries_on(&again), "{:?}", again.message.text);
    node.applied(&again.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, seq + 3, started()))).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, seq + 4, ended(TurnOutcome::Completed)))).await;
    node.until("the end, acknowledged", |frame| acked(frame, &tid, seq + 4)).await;
    assert_eq!(at_rest(&mut client, &thread)["last_turn"]["how"], "completed");
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(dead_notices(&mut client).len(), 1, "told once per run");
}

/// The same failures on a thread outside any project, which coordinates
/// nothing: B69 goes through its budget as ever, and nobody is told.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_that_coordinates_nothing_is_never_told_of() {
    let scratch = Scratch::new("dead-coordinator-plain");
    let hub = HubProcess::start(&scratch.dir, LEAST);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let thread = client.created("thread.create", json!({ "title": "Build the release", "harness": "a-harness" }));
    let tid = thread_id(&thread);

    fails_through_its_budget(&mut client, &mut node, &thread, &tid).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(dead_notices(&mut client).is_empty(), "{:?}", dead_notices(&mut client));
}
