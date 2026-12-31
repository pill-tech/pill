//! A parent woken as each of its helpers ends, end to end through the hub
//! and a stand-in node (`itm_01M98045TV9FYK56RZMQFP1FAQ`): the first
//! helper's answer reaches the parent's harness as a real turn while the
//! second still runs, never as an empty turn the hub ends at once; the
//! second's answer, come while that turn runs, is the parent's next turn.
//!
//! A queued helper stopped before it starts (`itm_01MA9EFKDDQANQZVBTVP4HY2J5`
//! R1): with its one task, the stop sticks (the freed slot never runs it)
//! and its parent waits on it no more; with a second task, only the first
//! goes, the second runs once there is room, and its end wakes the parent.
//!
//! An ask a helper raises wakes a parent waiting under `wake_on_blocked`
//! only when it holds the helper up: one that blocks it, or its harness's
//! own mid-turn (`itm_01MAZTME6EE1HXPD197DFJADJ4`).
//!
//! Run with `cargo test -p pill-hub --test consults helper_wake::`.

use crate::common;

use std::sync::Arc;
use std::time::Duration;

use common::*;
use pill_hub::{Config, Hub, SystemClock};
use pill_proto::transcript::EntryBody;
use pill_proto::wire::{AskDetail, AskKind, AskQuestion, AskState, EntryFrame, HelperFrame, HelperGrant, HubFrame, LiveState, NodeFrame, StartTurn, StateFrame, TurnEnd, TurnMark, TurnOutcome, HOLDS_BACKGROUND_FEATURE};
use pill_proto::{AskId, IdGen, NodeId, ThreadId};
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

/// A helper's whole turn, answered in words.
async fn answers(node: &mut StandIn, helper: &ThreadId, words: &str) {
    piece(node, mark_piece(helper, 1, started())).await;
    piece(node, text_piece(helper, 2, 1, false, words)).await;
    piece(node, mark_piece(helper, 3, ended(TurnOutcome::Completed))).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn each_helpers_answer_wakes_its_parent_as_a_real_turn() {
    let scratch = Scratch::new("helper-wake");
    let hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (id, key) = hub.pair("the machine");
    let (project, _) = client.project_with("Ships things", json!({ "harness": "a-harness" }));
    let roles = client.get("rows", json!({ "kind": "role" })).as_array().cloned().unwrap_or_default();
    let role = roles
        .iter()
        .find(|row| row["row"]["scope"]["project"] == project.as_str() && row["row"]["project_role"] == "workhorse")
        .and_then(|row| row["row"]["id"].as_str())
        .expect("the project's workhorse role")
        .to_owned();
    // Room for the parent and both its helpers at once.
    client.done("role.update", json!({ "role": role, "harness": "a-harness", "at_once": 3 }));
    let hive = client.created("thread.create", json!({ "title": "Hive", "harness": "a-harness", "project": project }));
    let hid = thread_id(&hive);
    client.done("thread.send", json!({ "thread": hive, "text": "Start the one that ships" }));
    let (mut node, _) = StandIn::welcomed(&hub.address(), &id, &key).await;
    let turn = node.until("Hive's turn", turn_of).await;
    node.applied(&turn.id).await;
    piece(&mut node, mark_piece(&hid, 1, started())).await;
    node.until("Hive's start, acknowledged", |frame| acked(frame, &hid, 1)).await;

    // The parent: a workhorse Hive starts.
    let mut ids = IdGen::new();
    let made = HelperFrame { thread: ids.id(now_ms()), parent: hid.clone(), title: "The one that ships".into(), harness: "a-harness".into(), model: None, at: 0, role: Some("workhorse".into()), in_vm: None };
    node.send(&NodeFrame::Helper(made)).await;
    let grant = node.until("the leave for the parent", grant_of).await;
    node.applied(&grant.id).await;
    let pid: ThreadId = grant.thread.clone();
    let parent = pid.to_string();
    piece(&mut node, mark_piece(&pid, 1, started())).await;
    node.until("the parent's start, acknowledged", |frame| acked(frame, &pid, 1)).await;

    // It hands work to two helpers and ends its turn, parked on both.
    let mut helpers = Vec::new();
    for (at, title) in [(1, "The audit"), (2, "The benchmark")] {
        let asked = HelperFrame { thread: ids.id(now_ms()), parent: pid.clone(), title: title.into(), harness: "a-harness".into(), model: None, at, role: None, in_vm: None };
        node.send(&NodeFrame::Helper(asked)).await;
        let leave = node.until(&format!("the leave for {title}"), grant_of).await;
        node.applied(&leave.id).await;
        helpers.push(leave.thread.clone());
    }
    let (one, two) = (helpers[0].clone(), helpers[1].clone());
    piece(&mut node, mark_piece(&pid, 2, ended(TurnOutcome::Completed))).await;
    client.at_rest(&parent, 1, QUICK);
    let row = client.thread(&parent).0;
    assert_eq!(row["waits_on_helpers"], json!([one.as_str(), two.as_str()]), "{row}");
    assert_eq!(row["helper_wait_armed"], true, "{row}");

    // The audit answers while the benchmark still runs: the parent's
    // harness is given a real turn with the answer.
    answers(&mut node, &one, "Audited: two findings.").await;
    let woken = node.until("the parent's turn with the first answer", |frame| turn_of(frame).filter(|turn| turn.thread == pid)).await;
    assert!(woken.message.text.contains(one.as_str()), "{}", woken.message.text);
    assert!(woken.message.text.contains("1 helper still running"), "{}", woken.message.text);
    node.applied(&woken.id).await;
    piece(&mut node, mark_piece(&pid, 3, started())).await;
    node.until("the woken turn's start, acknowledged", |frame| acked(frame, &pid, 3)).await;
    let events = client.events();
    assert_eq!(events_of(&events, "thread.turn_started", &parent).len(), 2);
    assert_eq!(events_of(&events, "thread.turn_ended", &parent).len(), 1, "the woken turn is not ended empty");
    let resumed = events_of(&events, "thread.resume_queued", &parent);
    assert_eq!(resumed.len(), 1);
    assert_eq!(resumed[0]["detail"]["remaining"], 1, "{}", resumed[0]);
    let row = client.thread(&parent).0;
    assert_eq!(row["state"], "running", "{row}");
    assert_eq!(row["waits_on_helpers"], json!([two.as_str()]), "{row}");

    // The benchmark answers while that turn runs: told, never dropped.
    answers(&mut node, &two, "Benchmarked: 12% faster.").await;
    wait("the second answer queued for the parent", QUICK, || {
        let row = client.thread(&parent).0;
        row["queued"].to_string().contains(two.as_str()).then_some(row)
    });
    let events = client.events();
    assert_eq!(events_of(&events, "thread.resume_queued", &parent).len(), 1, "no resume while it runs");

    // The woken turn ends: the second answer is the parent's next turn.
    piece(&mut node, mark_piece(&pid, 4, ended(TurnOutcome::Completed))).await;
    let next = node.until("the parent's turn with the second answer", |frame| turn_of(frame).filter(|turn| turn.thread == pid && turn.id != woken.id)).await;
    assert!(next.message.text.contains(two.as_str()), "{}", next.message.text);
    assert!(!next.message.text.contains("still running"), "{}", next.message.text);
    node.applied(&next.id).await;
    let events = client.events();
    assert_eq!(events_of(&events, "thread.turn_started", &parent).len(), 3);
    assert_eq!(events_of(&events, "thread.turn_ended", &parent).len(), 2, "neither woken turn is ended empty");
    let row = client.thread(&parent).0;
    assert_eq!(row["state"], "running", "{row}");
    assert!(row["waits_on_helpers"].as_array().is_none_or(|waits| waits.is_empty()), "{row}");
}

/// A machine whose place runs one thread at once; a parent at rest; a
/// busy helper of it taking that one room; and a second helper of it,
/// given `tasks`, waiting in the queue, that the parent waits on.
struct Full {
    hub: HubProcess,
    client: Client,
    node: StandIn,
    parent: String,
    busy: ThreadId,
    queued: String,
    _scratch: Scratch,
}

async fn full_with_queued(name: &str, tasks: &[&str]) -> Full {
    let scratch = Scratch::new(name);
    let hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (id, key) = hub.pair("the machine");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &id, &key).await;
    let places = client.get("rows", json!({ "kind": "place" }));
    let place = places
        .as_array()
        .unwrap()
        .iter()
        .map(|place| &place["row"])
        .find(|place| place["node"].as_str() == Some(id.as_str()))
        .unwrap_or_else(|| panic!("the machine's place: {places}"))["id"]
        .as_str()
        .unwrap()
        .to_owned();
    client.done("place.update", json!({ "place": place, "at_once": 1 }));
    let parent = client.created("thread.create", json!({ "title": "The coordinator", "harness": "a-harness" }));
    let helper = |client: &mut Client, title: &str| {
        client.created("thread.create", json!({ "title": title, "harness": "a-harness", "parent": { "thread": parent, "as": "helper" } }))
    };

    // The busy helper takes the place's one room.
    let busy = helper(&mut client, "The audit");
    let bid: ThreadId = busy.parse().unwrap();
    client.done("thread.send", json!({ "thread": busy, "text": "Audit it" }));
    let turn = node.until("the busy helper's turn", |frame| turn_of(frame).filter(|turn| turn.thread == bid)).await;
    node.applied(&turn.id).await;
    piece(&mut node, mark_piece(&bid, 1, started())).await;
    node.until("its start, acknowledged", |frame| acked(frame, &bid, 1)).await;

    // The second waits for room with its tasks; the parent waits on it.
    let queued = helper(&mut client, "The lookup");
    for task in tasks {
        client.done("thread.send", json!({ "thread": queued, "text": task }));
    }
    wait("the second helper, queued", QUICK, || (client.thread(&queued).0["state"] == "queued").then_some(()));
    client.done("thread.wait_helpers", json!({ "thread": parent, "mode": "each", "helpers": [queued] }));
    let row = client.thread(&parent).0;
    assert_eq!(row["waits_on_helpers"], json!([queued.as_str()]), "{row}");
    Full { hub, client, node, parent, busy: bid, queued, _scratch: scratch }
}

fn queued_texts(row: &serde_json::Value) -> Vec<String> {
    row["queued"].as_array().cloned().unwrap_or_default().iter().filter_map(|m| m["text"].as_str().map(str::to_owned)).collect()
}

/// R1: a queued helper with one task, stopped: its task goes, its parent
/// waits on it no more, and the slot freeing never starts it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_queued_helper_stopped_with_one_task_stays_stopped_and_lets_its_parent_go() {
    let Full { hub, mut client, mut node, parent, busy, queued, _scratch } = full_with_queued("helper-stop-one", &["Look it up"]).await;
    let qid: ThreadId = queued.parse().unwrap();

    client.done("thread.interrupt", json!({ "thread": queued }));
    let row = wait("the stopped helper, at rest with nothing queued", QUICK, || {
        let row = client.thread(&queued).0;
        (row["state"] != "queued" && queued_texts(&row).is_empty()).then_some(row)
    });
    assert_ne!(row["state"], "running", "{row}");
    let parent_row = client.thread(&parent).0;
    assert!(parent_row["waits_on_helpers"].as_array().is_none_or(|waits| waits.is_empty()), "{parent_row}");

    // The busy one ends: its room frees, and nothing starts the stopped one.
    answers_from(&mut node, &busy, 2, "Audited.").await;
    let seen = tokio::time::timeout(Duration::from_millis(1_500), node.until("no turn of the stopped helper", |frame| turn_of(frame).filter(|turn| turn.thread == qid))).await;
    assert!(seen.is_err(), "the stopped helper was started: {seen:?}");
    let row = client.thread(&queued).0;
    assert_ne!(row["state"], "running", "{row}");
    assert!(queued_texts(&row).is_empty(), "{row}");

    drop(client);
    node.close().await;
    drop(hub);
}

/// R1: a queued helper with two tasks, stopped: the first goes; the parent
/// stays joined; once there is room the second runs, and its end wakes
/// the parent as a real turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_queued_helper_stopped_with_two_tasks_runs_the_second_and_wakes_its_parent() {
    let Full { hub, mut client, mut node, parent, busy, queued, _scratch } = full_with_queued("helper-stop-two", &["Look up the first", "Then look up the second"]).await;
    let qid: ThreadId = queued.parse().unwrap();
    let pid: ThreadId = parent.parse().unwrap();

    client.done("thread.interrupt", json!({ "thread": queued }));
    let row = wait("the second task alone left", QUICK, || {
        let row = client.thread(&queued).0;
        let texts = queued_texts(&row);
        (texts.len() == 1 && texts[0].contains("second")).then_some(row)
    });
    assert_ne!(row["state"], "running", "{row}");
    let parent_row = client.thread(&parent).0;
    assert_eq!(parent_row["waits_on_helpers"], json!([queued.as_str()]), "still joined: {parent_row}");

    // The busy one ends: the second task runs in the room it frees.
    answers_from(&mut node, &busy, 2, "Audited.").await;
    let turn = node.until("the second task's turn", |frame| turn_of(frame).filter(|turn| turn.thread == qid)).await;
    assert!(turn.message.text.contains("second"), "{}", turn.message.text);
    assert!(!turn.message.text.contains("the first"), "the stopped task is gone: {}", turn.message.text);
    node.applied(&turn.id).await;
    answers(&mut node, &qid, "Looked up the second.").await;

    // Its end wakes the parent as a real turn.
    let woken = node.until("the parent's turn with the answer", |frame| turn_of(frame).filter(|turn| turn.thread == pid)).await;
    assert!(woken.message.text.contains(queued.as_str()), "{}", woken.message.text);
    node.applied(&woken.id).await;
    let parent_row = client.thread(&parent).0;
    assert!(parent_row["waits_on_helpers"].as_array().is_none_or(|waits| waits.is_empty()), "{parent_row}");

    drop(client);
    node.close().await;
    drop(hub);
}

/// The rest of a helper's turn already started at `from`: its words and
/// its end.
async fn answers_from(node: &mut StandIn, helper: &ThreadId, from: u64, words: &str) {
    piece(node, text_piece(helper, from, 1, false, words)).await;
    piece(node, mark_piece(helper, from + 1, ended(TurnOutcome::Completed))).await;
}

// ------------- Step 4 (#39011): P1-1, P2-1, P2-2(b)

/// What `thread`'s node says of it: `state`, and whether its harness holds
/// background work.
fn says(thread: &ThreadId, state: LiveState, last_seq: u64, holds_background: bool) -> NodeFrame {
    NodeFrame::State(StateFrame { thread: thread.clone(), state, at: now_ms(), last_seq, holds_work: holds_background, holds_background })
}

/// No turn of `thread` reaches the node for a while.
async fn no_turn_of(node: &mut StandIn, thread: &ThreadId, within: Duration) {
    let seen = tokio::time::timeout(within, node.until("no turn", |frame| turn_of(frame).filter(|turn| &turn.thread == thread).map(|turn| turn.message.text))).await;
    assert!(seen.is_err(), "a turn was started: {seen:?}");
}

/// A node that says whether a thread holds background work; a parent at
/// rest; its helper, waited on, whose first turn ended (at seq 3) with
/// work left in the background, so it stays joined.
struct Backgrounded {
    hub: HubProcess,
    client: Client,
    node: StandIn,
    parent: String,
    helper: String,
    hid: ThreadId,
    /// With `pause_probe`: the file that holds the probe of a turn's end
    /// while it is there (`PILL_HUB_TEST_PAUSE_PROBE`), not there yet.
    pause: Option<std::path::PathBuf>,
    _scratch: Scratch,
}

async fn backgrounded(name: &str) -> Backgrounded {
    let mut b = background_started(name, false).await;
    rests_holding(&mut b.client, &mut b.node, &b.parent, &b.helper, &b.hid).await;
    b
}

/// The helper's first turn ends (at seq 3) with its work left in the
/// background: at rest, its parent still joined to it.
async fn rests_holding(client: &mut Client, node: &mut StandIn, parent: &str, helper: &str, hid: &ThreadId) {
    piece(node, text_piece(hid, 2, 1, false, "Started the build in the background.")).await;
    piece(node, mark_piece(hid, 3, ended(TurnOutcome::Completed))).await;
    node.until("its end, acknowledged", |frame| acked(frame, hid, 3)).await;
    node.send(&says(hid, LiveState::Warm, 3, true)).await;
    client.at_rest(helper, 2, QUICK);
    let row = client.thread(parent).0;
    assert_eq!(row["waits_on_helpers"], json!([helper]), "work in the background: joined: {row}");
}

/// As [`backgrounded`], up to its helper's first turn, still running (from
/// seq 1), having started work in the background: its end is the test's.
async fn background_started(name: &str, pause_probe: bool) -> Backgrounded {
    let scratch = Scratch::new(name);
    let pause = pause_probe.then(|| {
        let dir = scratch.dir.join("hooks");
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("pause-probe")
    });
    let var = pause.as_ref().map(|path| path.to_str().expect("a path in words").to_owned());
    let env: Vec<(&str, &str)> = var.iter().map(|var| ("PILL_HUB_TEST_PAUSE_PROBE", var.as_str())).collect();
    let hub = HubProcess::start(&scratch.dir, &env);
    let mut client = hub.client();
    client.harness("a-harness");
    let (id, key) = hub.pair("the machine");
    let mut node = match StandIn::hello_full(&hub.address(), &id, &key, None, false, &["durable_steer", HOLDS_BACKGROUND_FEATURE]).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    };
    let (parent, helper, hid) = helper_working(&mut client, &mut node).await;
    Backgrounded { hub, client, node, parent, helper, hid, pause, _scratch: scratch }
}

/// A parent at rest, waiting on its helper, whose first turn runs (from
/// seq 1) and has started work in the background: the parent, the helper,
/// and the helper's id.
async fn helper_working(client: &mut Client, node: &mut StandIn) -> (String, String, ThreadId) {
    let parent = client.created("thread.create", json!({ "title": "The coordinator", "harness": "a-harness" }));
    let helper = client.created("thread.create", json!({ "title": "The build", "harness": "a-harness", "parent": { "thread": parent, "as": "helper" } }));
    let hid: ThreadId = helper.parse().unwrap();
    client.done("thread.send", json!({ "thread": helper, "text": "Build it" }));
    let turn = node.until("the helper's turn", |frame| turn_of(frame).filter(|turn| turn.thread == hid)).await;
    node.applied(&turn.id).await;
    piece(node, mark_piece(&hid, 1, started())).await;
    node.until("its start, acknowledged", |frame| acked(frame, &hid, 1)).await;
    client.done("thread.wait_helpers", json!({ "thread": parent, "mode": "each", "helpers": [helper] }));

    // Its harness starts work in the background.
    node.send(&says(&hid, LiveState::Running, 1, true)).await;
    wait("its background work, in the record", QUICK, || (client.thread(&helper).0["holds_work"] == true).then_some(()));
    (parent, helper, hid)
}

/// The woken turn (from seq 4) of a helper whose background work woke it:
/// its start, its words, its end, and its node at rest after it.
async fn woken_turn(node: &mut StandIn, hid: &ThreadId, words: &str) {
    piece(node, mark_piece(hid, 4, started())).await;
    piece(node, text_piece(hid, 5, 1, false, words)).await;
    piece(node, mark_piece(hid, 6, ended(TurnOutcome::Completed))).await;
    node.send(&says(hid, LiveState::Warm, 6, false)).await;
}

/// The parent was woken once, and by the woken turn: the helper's second
/// turn, which said `words`, had ended before the parent was woken.
fn woken_once_by_the_woken_turn(client: &mut Client, parent: &str, helper: &str, words: &str) {
    let events = client.events();
    let at = |kind: &str, id: &str| -> Vec<usize> { events.iter().enumerate().filter(|(_, e)| e["kind"] == kind && e["row"]["id"] == id).map(|(at, _)| at).collect() };
    let woke = at("thread.resume_queued", parent);
    assert_eq!(woke.len(), 1, "woken once");
    let ends = at("thread.turn_ended", helper);
    assert_eq!(ends.len(), 2, "its two turns ended");
    assert!(ends[1] < woke[0], "woken by the woken turn's end, never the first's");
    let said = joined(&client.list(helper));
    assert!(said.iter().any(|line| line.contains(words)), "{said:?}");
}

/// P1-1: the helper's background work wakes its harness, and its node says
/// it runs, holding nothing, before the turn's start reaches the record.
/// The record is not told the work is done until that turn starts, so the
/// helper is never taken as settled between its turns: its parent stays
/// joined, and is woken once, by the woken turn's answer.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn background_work_that_wakes_a_helper_never_settles_it_before_the_turn_it_wakes() {
    let Backgrounded { hub, mut client, mut node, parent, helper, hid, _scratch, .. } = backgrounded("helper-wake-woken").await;
    let pid: ThreadId = parent.parse().unwrap();

    node.send(&says(&hid, LiveState::Running, 3, false)).await;
    no_turn_of(&mut node, &pid, Duration::from_millis(1_500)).await;
    assert_eq!(client.thread(&helper).0["holds_work"], true, "not told before the turn starts");
    assert_eq!(client.thread(&parent).0["waits_on_helpers"], json!([helper.as_str()]), "still joined");

    // The woken turn starts on its node, and ends with its answer.
    piece(&mut node, mark_piece(&hid, 4, started())).await;
    node.until("the woken turn's start, acknowledged", |frame| acked(frame, &hid, 4)).await;
    wait("the woken turn, running", QUICK, || (client.thread(&helper).0["state"] == "running").then_some(()));
    wait("its work, told done as the turn started", QUICK, || (client.thread(&helper).0["holds_work"] != true).then_some(()));
    assert_eq!(client.thread(&parent).0["waits_on_helpers"], json!([helper.as_str()]), "joined while it runs");
    piece(&mut node, text_piece(&hid, 5, 1, false, "Built: all green.")).await;
    piece(&mut node, mark_piece(&hid, 6, ended(TurnOutcome::Completed))).await;
    node.send(&says(&hid, LiveState::Warm, 6, false)).await;

    let woken = node.until("the parent's turn with the answer", |frame| turn_of(frame).filter(|turn| turn.thread == pid)).await;
    assert!(woken.message.text.contains(helper.as_str()), "{}", woken.message.text);
    node.applied(&woken.id).await;
    // Its line names the helper and points to its thread for the answer:
    // the answer it is woken for is the woken turn's.
    woken_once_by_the_woken_turn(&mut client, &parent, &helper, "Built: all green.");
    let row = client.thread(&parent).0;
    assert!(row["waits_on_helpers"].as_array().is_none_or(|waits| waits.is_empty()), "{row}");

    drop(client);
    node.close().await;
    drop(hub);
}

/// P1-1, its other side: the background work done with no turn woken (its
/// node says it is at rest, holding nothing): the helper settles at once,
/// and its parent is woken with its last turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn background_work_done_at_rest_settles_the_helper_at_once() {
    let Backgrounded { hub, mut client, mut node, parent, helper, hid, _scratch, .. } = backgrounded("helper-wake-at-rest").await;
    let pid: ThreadId = parent.parse().unwrap();

    node.send(&says(&hid, LiveState::Warm, 3, false)).await;
    let woken = node.until("the parent's turn with the answer", |frame| turn_of(frame).filter(|turn| turn.thread == pid)).await;
    assert!(woken.message.text.contains(helper.as_str()), "{}", woken.message.text);
    node.applied(&woken.id).await;
    let row = client.thread(&parent).0;
    assert!(row["waits_on_helpers"].as_array().is_none_or(|waits| waits.is_empty()), "{row}");

    drop(client);
    node.close().await;
    drop(hub);
}

// ------------- itm_01MAAYBQVMADX7RQZ35X49AHTK: P1-1 residual gaps

/// Gap 1: the helper's first turn ends on its node, and while that end is
/// still probed (the record still runs that turn) its background work
/// wakes a second turn: its node says it runs, holding nothing. That is no
/// turn the record runs, so the record is not told the work is done: the
/// first turn's end leaves the helper joined, and its parent is woken
/// once, by the second turn's answer.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn background_work_that_wakes_a_helper_while_its_last_end_is_probed_never_settles_it_early() {
    let Backgrounded { hub, mut client, mut node, parent, helper, hid, pause, _scratch } = background_started("helper-wake-probed", true).await;
    let pause = pause.expect("a probe that can be held");
    let pid: ThreadId = parent.parse().unwrap();

    // Its first turn ends on its node; the end's probe is held.
    std::fs::write(&pause, b"").unwrap();
    piece(&mut node, text_piece(&hid, 2, 1, false, "Started the build in the background.")).await;
    piece(&mut node, mark_piece(&hid, 3, ended(TurnOutcome::Completed))).await;
    node.until("its end, acknowledged", |frame| acked(frame, &hid, 3)).await;
    // Its work wakes a second turn as that end is probed.
    node.send(&says(&hid, LiveState::Running, 3, false)).await;
    tokio::time::sleep(Duration::from_millis(1_000)).await;
    let row = client.thread(&helper).0;
    assert_eq!(row["state"], "running", "the premise: its first turn's end is still probed: {row}");
    assert_eq!(row["holds_work"], true, "not told while the record runs the turn before: {row}");

    // The probe is done: the first turn's end is told, and leaves it joined.
    std::fs::remove_file(&pause).unwrap();
    client.at_rest(&helper, 2, QUICK);
    no_turn_of(&mut node, &pid, Duration::from_millis(1_500)).await;
    assert_eq!(client.thread(&helper).0["holds_work"], true, "still not told");
    assert_eq!(client.thread(&parent).0["waits_on_helpers"], json!([helper.as_str()]), "still joined");

    woken_turn(&mut node, &hid, "Built: all green.").await;
    let woken = node.until("the parent's turn with the answer", |frame| turn_of(frame).filter(|turn| turn.thread == pid)).await;
    assert!(woken.message.text.contains(helper.as_str()), "{}", woken.message.text);
    node.applied(&woken.id).await;
    woken_once_by_the_woken_turn(&mut client, &parent, &helper, "Built: all green.");

    drop(client);
    node.close().await;
    drop(hub);
}

/// Gap 2: a woken turn shorter than its node's hold of a turn's first
/// piece: its node says it runs, then is at rest again, holding nothing,
/// before any piece of that turn reaches the hub. The record is not told
/// the work is done for a short grace, in which the turn's pieces come: it
/// runs, and its parent is woken once, by its answer.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_short_woken_turn_whose_pieces_trail_its_node_at_rest_still_wakes_the_parent_once() {
    let Backgrounded { hub, mut client, mut node, parent, helper, hid, _scratch, .. } = backgrounded("helper-wake-short").await;
    let pid: ThreadId = parent.parse().unwrap();

    node.send(&says(&hid, LiveState::Running, 3, false)).await;
    node.send(&says(&hid, LiveState::Warm, 3, false)).await;
    tokio::time::sleep(Duration::from_millis(120)).await;
    assert_eq!(client.thread(&helper).0["holds_work"], true, "not told within the grace");
    assert_eq!(client.thread(&parent).0["waits_on_helpers"], json!([helper.as_str()]), "still joined");

    woken_turn(&mut node, &hid, "Built: all green.").await;
    let woken = node.until("the parent's turn with the answer", |frame| turn_of(frame).filter(|turn| turn.thread == pid)).await;
    assert!(woken.message.text.contains(helper.as_str()), "{}", woken.message.text);
    node.applied(&woken.id).await;
    woken_once_by_the_woken_turn(&mut client, &parent, &helper, "Built: all green.");

    drop(client);
    node.close().await;
    drop(hub);
}

/// Gap 2, its other side: its node says it runs and is at rest again,
/// holding nothing, and no turn comes (a flicker). The work done is told
/// once the grace is out: the helper settles, never stuck joined, and its
/// parent is woken once, with its last turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_flicker_with_no_woken_turn_settles_the_helper_after_the_grace() {
    let Backgrounded { hub, mut client, mut node, parent, helper, hid, _scratch, .. } = backgrounded("helper-wake-flicker").await;
    let pid: ThreadId = parent.parse().unwrap();

    node.send(&says(&hid, LiveState::Running, 3, false)).await;
    node.send(&says(&hid, LiveState::Warm, 3, false)).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(client.thread(&helper).0["holds_work"], true, "not told within the grace");

    let woken = node.until("the parent's turn with the answer", |frame| turn_of(frame).filter(|turn| turn.thread == pid)).await;
    assert!(woken.message.text.contains(helper.as_str()), "{}", woken.message.text);
    node.applied(&woken.id).await;
    assert_ne!(client.thread(&helper).0["holds_work"], true, "told once the grace was out");
    let events = client.events();
    assert_eq!(events_of(&events, "thread.resume_queued", &parent).len(), 1, "woken once");
    assert_eq!(events_of(&events, "thread.turn_ended", &helper).len(), 1, "with its one turn");
    let row = client.thread(&parent).0;
    assert!(row["waits_on_helpers"].as_array().is_none_or(|waits| waits.is_empty()), "{row}");

    drop(client);
    node.close().await;
    drop(hub);
}

// ------------- itm_01MAAYBQVMADX7RQZ35X49AHTK Step 4: P1-1, P1-2 (#41503)

/// P1-1 (a): the first turn's end, and its node's word that it runs again
/// holding nothing, sent back to back: the word may reach the runner before
/// the end is written here, the hub's list still showing the first turn
/// open. It is deferred all the same: the first turn's end leaves the
/// helper joined, and its parent is woken once, by the woken turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_woken_turns_word_right_behind_the_last_end_never_settles_the_helper_early() {
    let Backgrounded { hub, mut client, mut node, parent, helper, hid, _scratch, .. } = background_started("helper-wake-back-to-back", false).await;
    let pid: ThreadId = parent.parse().unwrap();

    piece(&mut node, text_piece(&hid, 2, 1, false, "Started the build in the background.")).await;
    piece(&mut node, mark_piece(&hid, 3, ended(TurnOutcome::Completed))).await;
    node.send(&says(&hid, LiveState::Running, 3, false)).await;
    woken_after_its_last_end(&mut client, &mut node, &parent, &pid, &helper, &hid).await;

    drop(client);
    node.close().await;
    drop(hub);
}

/// P1-1 (b): the node's word that it runs again holding nothing comes
/// before the first turn's end (a node says its states before its pieces):
/// deferred, the helper stays joined, and its parent is woken once, by the
/// woken turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_woken_turns_word_ahead_of_the_last_end_never_settles_the_helper_early() {
    let Backgrounded { hub, mut client, mut node, parent, helper, hid, _scratch, .. } = background_started("helper-wake-state-first", false).await;
    let pid: ThreadId = parent.parse().unwrap();

    piece(&mut node, text_piece(&hid, 2, 1, false, "Started the build in the background.")).await;
    node.send(&says(&hid, LiveState::Running, 3, false)).await;
    piece(&mut node, mark_piece(&hid, 3, ended(TurnOutcome::Completed))).await;
    woken_after_its_last_end(&mut client, &mut node, &parent, &pid, &helper, &hid).await;

    drop(client);
    node.close().await;
    drop(hub);
}

/// The rest of (a) and (b): the first turn ends with the helper joined,
/// nothing wakes its parent, and the woken turn's answer does, once.
async fn woken_after_its_last_end(client: &mut Client, node: &mut StandIn, parent: &str, pid: &ThreadId, helper: &str, hid: &ThreadId) {
    node.until("its end, acknowledged", |frame| acked(frame, hid, 3)).await;
    client.at_rest(helper, 2, QUICK);
    no_turn_of(node, pid, Duration::from_millis(1_500)).await;
    assert_eq!(client.thread(helper).0["holds_work"], true, "not told before the woken turn starts");
    assert_eq!(client.thread(parent).0["waits_on_helpers"], json!([helper]), "still joined");

    woken_turn(node, hid, "Built: all green.").await;
    let woken = node.until("the parent's turn with the answer", |frame| turn_of(frame).filter(|turn| &turn.thread == pid)).await;
    assert!(woken.message.text.contains(helper), "{}", woken.message.text);
    node.applied(&woken.id).await;
    woken_once_by_the_woken_turn(client, parent, helper, "Built: all green.");
}

/// P1-1 (c): its node says it is at rest, holding nothing, at a piece the
/// hub has not written yet (a woken turn's, still on its way, as after a
/// reconnect): its list is behind its word, so the work done is told only
/// after a grace, in which the woken turn's pieces come, and its parent is
/// woken once, by that turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn at_rest_ahead_of_its_pieces_the_helper_is_held_for_the_woken_turn() {
    let Backgrounded { hub, mut client, mut node, parent, helper, hid, _scratch, .. } = backgrounded("helper-wake-at-rest-lag").await;
    let pid: ThreadId = parent.parse().unwrap();

    node.send(&says(&hid, LiveState::Warm, 4, false)).await;
    tokio::time::sleep(Duration::from_millis(120)).await;
    assert_eq!(client.thread(&helper).0["holds_work"], true, "not told while its pieces are behind");
    assert_eq!(client.thread(&parent).0["waits_on_helpers"], json!([helper.as_str()]), "still joined");

    woken_turn(&mut node, &hid, "Built: all green.").await;
    let woken = node.until("the parent's turn with the answer", |frame| turn_of(frame).filter(|turn| turn.thread == pid)).await;
    assert!(woken.message.text.contains(helper.as_str()), "{}", woken.message.text);
    node.applied(&woken.id).await;
    woken_once_by_the_woken_turn(&mut client, &parent, &helper, "Built: all green.");

    drop(client);
    node.close().await;
    drop(hub);
}

// ------------- itm_01MABSRGZT0VB7SS35ZZG37D2Q: Review 2 residuals (#42106)

/// The hub's grace before a word that the work is done is told
/// (`HOLD_CLEAR_GRACE`), and the longest it waits past that for pieces that
/// are behind (`HOLD_CLEAR_BEHIND_MAX`).
const GRACE: Duration = Duration::from_millis(600);
const BEHIND_MAX: Duration = Duration::from_secs(5);

/// A node at rest that keeps saying so, oftener than the grace is long,
/// never puts the grace off: the work done is told while it still says it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_node_that_keeps_saying_it_is_at_rest_never_puts_the_grace_off() {
    let Backgrounded { hub, mut client, mut node, parent, helper, hid, _scratch, .. } = backgrounded("helper-wake-repeated-rest").await;
    let pid: ThreadId = parent.parse().unwrap();

    node.send(&says(&hid, LiveState::Running, 3, false)).await;
    let armed = std::time::Instant::now();
    let mut told = None;
    for _ in 0..15 {
        node.send(&says(&hid, LiveState::Warm, 3, false)).await;
        tokio::time::sleep(Duration::from_millis(150)).await;
        if client.thread(&helper).0["holds_work"] != true {
            told = Some(armed.elapsed());
            break;
        }
    }
    let told = told.expect("told while its node still says it is at rest, never put off by each word");
    assert!(told >= GRACE, "only once the grace was out: {told:?}");

    let woken = node.until("the parent's turn with the answer", |frame| turn_of(frame).filter(|turn| turn.thread == pid)).await;
    assert!(woken.message.text.contains(helper.as_str()), "{}", woken.message.text);
    node.applied(&woken.id).await;
    assert_eq!(events_of(&client.events(), "thread.resume_queued", &parent).len(), 1, "woken once");

    drop(client);
    node.close().await;
    drop(hub);
}

/// A node's word that it is at rest comes ahead of a backlog that takes
/// longer than the grace (as after a reconnect): the work done is not told
/// while the pieces it said it wrote are behind, so the helper stays joined
/// until the woken turn comes, and its parent is woken once, by that turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_backlog_longer_than_the_grace_holds_the_helper_for_the_woken_turn() {
    let Backgrounded { hub, mut client, mut node, parent, helper, hid, _scratch, .. } = backgrounded("helper-wake-backlog").await;
    let pid: ThreadId = parent.parse().unwrap();

    node.send(&says(&hid, LiveState::Warm, 6, false)).await;
    no_turn_of(&mut node, &pid, Duration::from_millis(900)).await;
    assert_eq!(client.thread(&helper).0["holds_work"], true, "not told past the grace while its pieces are behind");
    assert_eq!(client.thread(&parent).0["waits_on_helpers"], json!([helper.as_str()]), "still joined");

    woken_turn(&mut node, &hid, "Built: all green.").await;
    let woken = node.until("the parent's turn with the answer", |frame| turn_of(frame).filter(|turn| turn.thread == pid)).await;
    assert!(woken.message.text.contains(helper.as_str()), "{}", woken.message.text);
    node.applied(&woken.id).await;
    woken_once_by_the_woken_turn(&mut client, &parent, &helper, "Built: all green.");

    drop(client);
    node.close().await;
    drop(hub);
}

/// P2-1 (#60445): the backlog is written while the runner is held up, its
/// next look at the grace already queued ahead of the woken turn's start.
/// That look finds every piece written, but tells nothing: the start is
/// handled before the look that would confirm it, so the helper stays
/// joined and its parent is woken once, by the woken turn.
#[test]
fn a_backlog_written_behind_a_queued_look_holds_the_helper_for_the_woken_turn() {
    on_hub_stacks(backlog_written_behind_a_queued_look);
}

async fn backlog_written_behind_a_queued_look() {
    let scratch = Scratch::new("helper-wake-queued-look");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let config = Config::at(&data);
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", &SystemClock).unwrap().to_string();
    let hub = Hub::start(config, Arc::new(SystemClock)).await.unwrap();
    let mut client = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    client.harness("a-harness");
    let id: NodeId = IdGen::new().id(1);
    let key = "the-key-the-machine-was-given";
    client.done("node.pair", json!({ "id": id, "name": "the machine", "public_key": pill_hub::keys::digest(key) }));
    let mut node = match StandIn::hello_full(&format!("ws://{}", hub.node_address()), id.as_str(), key, None, false, &["durable_steer", HOLDS_BACKGROUND_FEATURE]).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    };
    said_connected(&hub, &id).await;
    let (parent, helper, hid) = helper_working(&mut client, &mut node).await;
    let pid: ThreadId = parent.parse().unwrap();
    rests_holding(&mut client, &mut node, &parent, &helper, &hid).await;

    // At rest ahead of its pieces; past the grace, looked at every 100ms.
    node.send(&says(&hid, LiveState::Warm, 6, false)).await;
    no_turn_of(&mut node, &pid, Duration::from_millis(750)).await;
    // The runner is held until its next look is queued, and only then are
    // the pieces sent and written: the woken turn's start queues behind it.
    let release = hub.pause_runner().await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    woken_turn(&mut node, &hid, "Built: all green.").await;
    node.until("the woken turn's end, acknowledged", |frame| acked(frame, &hid, 6)).await;
    assert_eq!(client.thread(&helper).0["holds_work"], true, "the premise: not told before the runner is held");
    let _ = release.send(());

    let woken = node.until("the parent's turn with the answer", |frame| turn_of(frame).filter(|turn| turn.thread == pid)).await;
    assert!(woken.message.text.contains(helper.as_str()), "{}", woken.message.text);
    node.applied(&woken.id).await;
    woken_once_by_the_woken_turn(&mut client, &parent, &helper, "Built: all green.");
    assert_ne!(client.thread(&helper).0["holds_work"], true, "told as the woken turn started");

    drop(client);
    node.close().await;
    hub.stop().await;
}

/// A piece its node said it wrote that never comes holds the helper only so
/// long, however often its node says again that it is at rest: past the
/// grace, but once the wait for it is out the work done is told, the helper
/// settles, and its parent is woken with its last turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_piece_that_never_comes_holds_the_helper_only_so_long() {
    let Backgrounded { hub, mut client, mut node, parent, helper, hid, _scratch, .. } = backgrounded("helper-wake-gap").await;
    let pid: ThreadId = parent.parse().unwrap();

    let armed = std::time::Instant::now();
    for _ in 0..3 {
        node.send(&says(&hid, LiveState::Warm, 4, false)).await;
        no_turn_of(&mut node, &pid, Duration::from_millis(500)).await;
    }
    assert_eq!(client.thread(&helper).0["holds_work"], true, "held past the grace for the piece behind");

    // Said again every half second until it is told: a wait each word began
    // afresh would never be out.
    while client.thread(&helper).0["holds_work"] == true {
        assert!(armed.elapsed() < QUICK, "still held after {QUICK:?}: the wait for the piece is put off by each word");
        node.send(&says(&hid, LiveState::Warm, 4, false)).await;
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    let told = armed.elapsed();
    assert!(told >= BEHIND_MAX, "only once the wait for it was out: {told:?}");
    let woken = node.until("the parent's turn with the answer", |frame| turn_of(frame).filter(|turn| turn.thread == pid)).await;
    assert!(woken.message.text.contains(helper.as_str()), "{}", woken.message.text);
    node.applied(&woken.id).await;
    let events = client.events();
    assert_eq!(events_of(&events, "thread.resume_queued", &parent).len(), 1, "woken once");
    assert_eq!(events_of(&events, "thread.turn_ended", &helper).len(), 1, "with its one turn");
    let row = client.thread(&parent).0;
    assert!(row["waits_on_helpers"].as_array().is_none_or(|waits| waits.is_empty()), "{row}");

    drop(client);
    node.close().await;
    drop(hub);
}

/// What `thread`'s node says of it, at `at`: as [`says`], its time fixed.
fn says_at(thread: &ThreadId, state: LiveState, last_seq: u64, holds_background: bool, at: i64) -> NodeFrame {
    NodeFrame::State(StateFrame { thread: thread.clone(), state, at, last_seq, holds_work: holds_background, holds_background })
}

/// A node that says whether a thread holds background work, welcomed.
async fn holding_node(hub: &HubProcess, id: &str, key: &str) -> StandIn {
    match StandIn::hello_full(&hub.address(), id, key, None, false, &["durable_steer", HOLDS_BACKGROUND_FEATURE]).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    }
}

/// A thread at rest, its one turn ended (at seq 3), holding background work.
async fn at_rest_holding(client: &mut Client, node: &mut StandIn, title: &str) -> (String, ThreadId) {
    let thread = client.created("thread.create", json!({ "title": title, "harness": "a-harness" }));
    let tid: ThreadId = thread.parse().unwrap();
    client.done("thread.send", json!({ "thread": thread, "text": "Build it" }));
    let turn = node.until("its turn", |frame| turn_of(frame).filter(|turn| turn.thread == tid)).await;
    node.applied(&turn.id).await;
    piece(node, mark_piece(&tid, 1, started())).await;
    piece(node, text_piece(&tid, 2, 1, false, "Started the build in the background.")).await;
    piece(node, mark_piece(&tid, 3, ended(TurnOutcome::Completed))).await;
    node.until("its end, acknowledged", |frame| acked(frame, &tid, 3)).await;
    node.send(&says(&tid, LiveState::Warm, 3, true)).await;
    client.at_rest(&thread, 2, QUICK);
    wait("its background work, in the record", QUICK, || (client.thread(&thread).0["holds_work"] == true).then_some(()));
    (thread, tid)
}

/// P1-2: a grace's word that the work is done is told afresh in each run of
/// the hub: its first grace after a restart (the same token as the run
/// before's) is never answered as that earlier one, which would clear
/// nothing and leave the thread held for good.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_grace_clears_background_work_again_after_the_hub_restarts() {
    let scratch = Scratch::new("helper-wake-restart");
    let mut hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (id, key) = hub.pair("the machine");
    let mut node = holding_node(&hub, &id, &key).await;
    let (thread, tid) = at_rest_holding(&mut client, &mut node, "The build").await;

    // A flicker with no turn: the run's first grace clears it.
    node.send(&says(&tid, LiveState::Running, 3, false)).await;
    node.send(&says(&tid, LiveState::Warm, 3, false)).await;
    wait("its work, told done after the grace", QUICK, || (client.thread(&thread).0["holds_work"] != true).then_some(()));
    node.send(&says(&tid, LiveState::Warm, 3, true)).await;
    wait("its work again, in the record", QUICK, || (client.thread(&thread).0["holds_work"] == true).then_some(()));

    // The hub restarts on the same record: the same flicker's grace, the
    // first of this run, clears it again.
    node.close().await;
    drop(client);
    hub.stop();
    let hub = HubProcess::start_on(&scratch.dir, hub.data.clone(), &[]);
    let mut client = hub.client();
    let mut node = holding_node(&hub, &id, &key).await;
    assert_eq!(client.thread(&thread).0["holds_work"], true, "held across the restart");
    node.send(&says(&tid, LiveState::Running, 3, false)).await;
    node.send(&says(&tid, LiveState::Warm, 3, false)).await;
    wait("its work, told done after this run's grace", QUICK, || (client.thread(&thread).0["holds_work"] != true).then_some(()));

    drop(client);
    node.close().await;
    drop(hub);
}

/// P1-2: a word its node says again exactly (the same time, so the same
/// command id) after the thread held work since is answered as the first
/// time and changes nothing: the hub still knows the record holds it, so
/// its next word that the work is done is told, and clears it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_word_answered_as_before_never_loses_that_the_thread_holds_work() {
    let scratch = Scratch::new("helper-wake-replayed");
    let hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (id, key) = hub.pair("the machine");
    let mut node = holding_node(&hub, &id, &key).await;
    let (thread, tid) = at_rest_holding(&mut client, &mut node, "The build").await;

    let done_at = now_ms();
    node.send(&says_at(&tid, LiveState::Warm, 3, false, done_at)).await;
    wait("its work, told done", QUICK, || (client.thread(&thread).0["holds_work"] != true).then_some(()));
    node.send(&says(&tid, LiveState::Warm, 3, true)).await;
    wait("its work again, in the record", QUICK, || (client.thread(&thread).0["holds_work"] == true).then_some(()));
    // The first word again, to the letter: answered as before.
    node.send(&says_at(&tid, LiveState::Warm, 3, false, done_at)).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(client.thread(&thread).0["holds_work"], true, "a word answered as before changes nothing");
    // A new word that the work is done: told, and taken.
    node.send(&says(&tid, LiveState::Warm, 3, false)).await;
    wait("its work, told done again", QUICK, || (client.thread(&thread).0["holds_work"] != true).then_some(()));

    drop(client);
    node.close().await;
    drop(hub);
}

/// The place of the node `node_id`, cut to room for one thread.
fn room_for_one(client: &mut Client, node_id: &str) {
    let places = client.get("rows", json!({ "kind": "place" }));
    let place = places
        .as_array()
        .and_then(|rows| rows.iter().find(|row| row["row"]["node"] == node_id))
        .and_then(|row| row["row"]["id"].as_str())
        .unwrap_or_else(|| panic!("no place for the node {node_id}: {places}"))
        .to_owned();
    client.done("place.update", json!({ "place": place, "at_once": 1 }));
}

/// P2-1: a thread whose wake fired waits for room with the wake's notice
/// at the head of its queue. The member stops it: the notice stays, never
/// lost, but is held: room coming runs nothing for it. The member's next
/// message lifts the hold, and the notice is told.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stopped_turn_for_a_wakes_notice_holds_it_until_the_member_acts() {
    let scratch = Scratch::new("helper-wake-notice-held");
    let hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (id, key) = hub.pair("the machine");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &id, &key).await;
    room_for_one(&mut client, &id);
    let busy = client.created("thread.create", json!({ "title": "Busy", "harness": "a-harness" }));
    let bid: ThreadId = busy.parse().unwrap();
    client.done("thread.send", json!({ "thread": busy, "text": "Take a while" }));
    let turn = node.until("the busy thread's turn", |frame| turn_of(frame).filter(|turn| turn.thread == bid)).await;
    node.applied(&turn.id).await;
    piece(&mut node, mark_piece(&bid, 1, started())).await;
    node.until("its start, acknowledged", |frame| acked(frame, &bid, 1)).await;

    let thread = client.created("thread.create", json!({ "title": "The coordinator", "harness": "a-harness" }));
    let tid: ThreadId = thread.parse().unwrap();
    client.done("wake.set", json!({ "target": { "kind": "thread", "thread": thread }, "due_at": now_ms() + 300 }));
    let notice = wait("the wake's notice, waiting for room", QUICK, || {
        let row = client.thread(&thread).0;
        let head = row["queued"][0]["id"].as_str().unwrap_or_default().to_owned();
        (row["state"] == "queued" && head.starts_with("wake:")).then_some(head)
    });

    client.done("thread.interrupt", json!({ "thread": thread }));
    let row = wait("stopped, the notice kept", QUICK, || {
        let row = client.thread(&thread).0;
        (row["state"] != "queued" && row["state"] != "running").then_some(row)
    });
    assert_eq!(row["queued"][0]["id"], notice.as_str(), "never lost: {row}");

    // Room comes: nothing runs it by itself.
    piece(&mut node, mark_piece(&bid, 2, ended(TurnOutcome::Completed))).await;
    node.until("the busy turn's end, acknowledged", |frame| acked(frame, &bid, 2)).await;
    no_turn_of(&mut node, &tid, Duration::from_millis(1_500)).await;
    assert_eq!(client.thread(&thread).0["queued"][0]["id"], notice.as_str(), "still held");

    // The member acts: the hold lifts, and the notice is told.
    client.done("thread.send", json!({ "thread": thread, "text": "Carry on" }));
    let next = node.until("the thread's turn", |frame| turn_of(frame).filter(|turn| turn.thread == tid)).await;
    assert!(next.message.text.contains("Your wake"), "{}", next.message.text);
    node.applied(&next.id).await;

    drop(client);
    node.close().await;
    drop(hub);
}

fn failed_with(error: &str) -> TurnMark {
    TurnMark::Ended { outcome: TurnOutcome::Failed, error: Some(error.into()), how: Some(TurnEnd::Failed), grant: None, prompt_persisted: false, turn_id: None }
}

const INVALID: &str = "Request contains an invalid argument.";

/// The node shows a turn from `seq` to `seq + 2` in which its harness wrote
/// words before it ended with `end`.
async fn shown_writing(node: &mut StandIn, thread: &ThreadId, seq: u64, end: TurnMark) {
    piece(node, mark_piece(thread, seq, started())).await;
    piece(node, text_piece(thread, seq + 1, 1, false, "Working on it")).await;
    piece(node, mark_piece(thread, seq + 2, end)).await;
    node.until("the end, acknowledged", |frame| acked(frame, thread, seq + 2)).await;
}

fn carries_on(turn: &StartTurn) -> bool {
    turn.message.text.contains("passing error") && turn.message.text.contains("Carry on")
}

/// P2-2(b): a helper its parent waits on, whose run again's carry-on, with
/// a member's steer folded into it, was put back at the head of its queue
/// (`failed-`) and waits for room. The member stops it: the member's words
/// stay, held (a `kept` hold), and no turn of them comes by itself, so its
/// parent waits on it no more.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stopped_helpers_kept_words_let_its_parent_go() {
    let scratch = Scratch::new("helper-wake-kept-words");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_RETRY_LEAST_MS", "30000"), ("PILL_HUB_NODE_AWAY_MS", "800"), ("PILL_HUB_GATHER_MS", "50")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let parent = client.created("thread.create", json!({ "title": "The coordinator", "harness": "a-harness" }));
    let worker = client.created("thread.create", json!({ "title": "Build the release", "harness": "a-harness", "parent": { "thread": parent, "as": "helper" } }));
    let wid: ThreadId = worker.parse().unwrap();

    // Two passing faults in a row: the second run again waits its moment.
    client.done("thread.send", json!({ "thread": worker, "text": "Build the release" }));
    let first = node.until("its turn", |frame| turn_of(frame).filter(|turn| turn.thread == wid)).await;
    node.applied(&first.id).await;
    shown_writing(&mut node, &wid, 1, failed_with(INVALID)).await;
    let again = node.until("its run again", |frame| turn_of(frame).filter(|turn| turn.thread == wid)).await;
    assert!(carries_on(&again), "{:?}", again.message.text);
    node.applied(&again.id).await;
    shown_writing(&mut node, &wid, 4, failed_with(INVALID)).await;
    wait("the second run again, waiting", QUICK, || {
        let events = client.events();
        events_of(&events, "thread.turn_ended", &worker).iter().any(|end| end.to_string().contains(&format!("2 of {}", pill_hub::runner::MAX_TRANSIENT_RESUMES))).then_some(())
    });
    client.done("thread.steer", json!({ "thread": worker, "text": "Skip the docs" }));
    tokio::time::sleep(Duration::from_millis(300)).await;
    // Its node goes away: the carry-on, their words in it, parks in its queue.
    node.close().await;
    wait("the carry-on with their words, parked in its queue", QUICK, || {
        let row = client.thread(&worker).0;
        let head = row["queued"][0].to_string();
        (row["state"] != "running" && head.contains("passing error") && head.contains("Skip the docs")).then_some(())
    });

    // Its node back: the carry-on is handed; a passing fault before its
    // harness read it puts it back at the head, waiting for room.
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let carried = node.until("the carry-on", |frame| turn_of(frame).filter(|turn| turn.thread == wid)).await;
    assert!(carries_on(&carried) && carried.message.text.contains("Skip the docs"), "{:?}", carried.message.text);
    node.applied(&carried.id).await;
    let busy = client.created("thread.create", json!({ "title": "Count the files", "harness": "a-harness" }));
    let bid: ThreadId = busy.parse().unwrap();
    client.done("thread.send", json!({ "thread": busy, "text": "Count the files" }));
    let counting = node.until("the busy turn", |frame| turn_of(frame).filter(|turn| turn.thread == bid)).await;
    node.applied(&counting.id).await;
    piece(&mut node, mark_piece(&bid, 1, started())).await;
    piece(&mut node, text_piece(&bid, 2, 1, false, "Working on it")).await;
    node.until("the busy pieces, acknowledged", |frame| acked(frame, &bid, 2)).await;
    room_for_one(&mut client, &node_id);
    piece(&mut node, mark_piece(&wid, 7, started())).await;
    piece(&mut node, mark_piece(&wid, 8, failed_with(INVALID))).await;
    node.until("the end, acknowledged", |frame| acked(frame, &wid, 8)).await;
    wait("the carry-on, put back, waiting for room", QUICK, || {
        let row = client.thread(&worker).0;
        (row["state"] == "queued" && row["queued"][0]["id"].as_str().is_some_and(|id| id.starts_with("failed-"))).then_some(())
    });
    client.done("thread.wait_helpers", json!({ "thread": parent, "mode": "each", "helpers": [worker] }));
    assert_eq!(client.thread(&parent).0["waits_on_helpers"], json!([worker.as_str()]));

    client.done("thread.interrupt", json!({ "thread": worker }));
    let theirs = |row: &serde_json::Value| row["queued"].as_array().is_some_and(|queued| queued.iter().any(|m| m["text"].as_str().is_some_and(|text| text.contains("Skip the docs")) && m["by"]["kind"] == "member"));
    wait("stopped, their words kept as theirs", QUICK, || {
        let row = client.thread(&worker).0;
        (row["state"] != "queued" && row["state"] != "running" && theirs(&row)).then_some(())
    });
    let row = wait("its parent, let go", QUICK, || {
        let row = client.thread(&parent).0;
        row["waits_on_helpers"].as_array().is_none_or(|waits| waits.is_empty()).then_some(row)
    });
    assert_ne!(row["state"], "running", "its going wakes nothing: {row}");

    drop(client);
    node.close().await;
    drop(hub);
}

// ------------- `wake_on_blocked`: only an ask that holds the helper up

/// A helper at work raises an ask that does not block it, then one that
/// does. The runner takes the two in that order, so the first word its
/// parent hears would be of the first, were it told: it is of the blocking
/// one alone, and the other is never kept as a block told.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn delegation_only_a_blocking_ask_wakes_a_parent_waiting_on_blocks() {
    let scratch = Scratch::new("helper-wake-ask");
    let hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (id, key) = hub.pair("the machine");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &id, &key).await;
    let (parent, helper, _) = helper_working(&mut client, &mut node).await;
    let pid: ThreadId = parent.parse().unwrap();
    client.done("thread.wait_helpers", json!({ "thread": parent, "wake_on_blocked": true }));

    let mut raise = |title: &str, blocking: bool| {
        let part = json!({ "id": "p", "kind": "text", "question": "Which?" });
        let raised = client.done("ask.raise", json!({ "thread": helper, "title": title, "blocking": blocking, "parts": [part] }));
        raised["output"]["ask"]["id"].as_str().expect("the ask's id").to_owned()
    };
    let open = raise("Which name for later", false);
    let blocks = raise("Which branch to build", true);

    let woken = node.until("the parent's turn", |frame| turn_of(frame).filter(|turn| turn.thread == pid)).await;
    let text = &woken.message.text;
    assert!(text.contains("is blocked") && text.contains(&blocks), "{text}");
    assert!(!text.contains(&open), "told of an ask that blocks nothing: {text}");
    node.applied(&woken.id).await;
    let row = client.thread(&parent).0;
    assert_eq!(row["helper_blocks_told"], json!([format!("ask:{blocks}")]), "{row}");
    assert_eq!(row["waits_on_helpers"], json!([helper]), "still waited on: {row}");
    assert_eq!(events_of(&client.events(), "thread.resume_queued", &parent).len(), 1, "woken once");

    drop(client);
    node.close().await;
    drop(hub);
}

/// A helper's harness asks leave mid-turn, as its node tells it: an ask the
/// hub never marks blocking, though the turn stands still until a person
/// answers. Its parent is woken by it as blocked, once: told of the same
/// ask no more when it waits again. An ask raised for the helper just
/// before, not its harness's and not blocking, is never told.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn delegation_a_harnesss_ask_wakes_a_parent_waiting_on_blocks_once() {
    let scratch = Scratch::new("helper-wake-harness-ask");
    let hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (id, key) = hub.pair("the machine");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &id, &key).await;
    let (parent, helper, hid) = helper_working(&mut client, &mut node).await;
    let pid: ThreadId = parent.parse().unwrap();
    let waits = json!({ "thread": parent, "helpers": [helper], "wake_on_blocked": true });
    client.done("thread.wait_helpers", waits.clone());

    let part = json!({ "id": "p", "kind": "text", "question": "Which?" });
    let raised = client.done("ask.raise", json!({ "thread": helper, "title": "Which name for later", "blocking": false, "parts": [part] }));
    let open = raised["output"]["ask"]["id"].as_str().expect("the ask's id").to_owned();
    assert_ne!(client.ask_row(&open)["from"], "harness", "the premise: not its harness's");

    let asked: AskId = IdGen::new().id(now_ms());
    let question = AskQuestion {
        id: "the-engines-own-id".into(),
        header: "Approve command".into(),
        text: "It wants to run `make clean`. Allow it?".into(),
        options: vec!["Yes".into(), "No".into()],
        ..AskQuestion::default()
    };
    let detail = AskDetail { kind: AskKind::Approve, state: AskState::Open, questions: vec![question], answers: Vec::new() };
    let entry = Some(EntryBody::Ask { ask: asked.clone() });
    piece(&mut node, EntryFrame { open: true, entry, ask: Some(detail), ..text_piece(&hid, 2, 1, false, "") }).await;

    let woken = node.until("the parent's turn", |frame| turn_of(frame).filter(|turn| turn.thread == pid)).await;
    let text = &woken.message.text;
    assert!(text.contains("is blocked") && text.contains(asked.as_str()), "{text}");
    assert!(!text.contains(&open), "told of an ask that blocks nothing: {text}");
    node.applied(&woken.id).await;
    let ask = client.ask_row(asked.as_str());
    assert_eq!((&ask["from"], &ask["state"]), (&json!("harness"), &json!("open")), "{ask}");
    assert_ne!(ask["blocking"], true, "the premise: never marked blocking: {ask}");

    // Its turn has the word. It waits again while the ask is still open:
    // told nothing more.
    wait("the word, taken by its turn", QUICK, || queued_texts(&client.thread(&parent).0).is_empty().then_some(()));
    client.done("thread.wait_helpers", waits);
    let row = client.thread(&parent).0;
    assert_eq!(row["helper_blocks_told"], json!([format!("ask:{asked}")]), "{row}");
    assert_eq!(row["waits_on_helpers"], json!([helper]), "still waited on: {row}");
    assert!(queued_texts(&row).is_empty(), "told once: {row}");
    assert_eq!(events_of(&client.events(), "thread.resume_queued", &parent).len(), 1, "woken once");

    drop(client);
    node.close().await;
    drop(hub);
}
