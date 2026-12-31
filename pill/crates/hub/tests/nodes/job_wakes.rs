//! A job's end wakes the thread that asked for it, end to end (Token
//! Efficiency Fix 1): two jobs of a thread that end close together (here
//! both fail before they start: the thread is on no machine yet) are
//! folded by the record into one `job-ended:` message, and the hub gathers
//! it for a moment before asking for a turn, so the thread wakes in one
//! turn told of both, each with why it ended.
//!
//! The gathering runs from when the job's end was queued, not from when
//! the hub looks at it: one that waited out the window behind a running
//! turn wakes its thread as that turn ends, a member's message behind one
//! still gathering wakes the thread at once, and a gathering head taken off
//! the queue leaves what follows it a window of its own, never its timer.
//! An idle thread left with a message queued and no turn asked for is woken
//! by the hub's stale sweep; one an ask of its own blocks is left be.
//! A head whose turn the record turned away only because it was frozen for
//! a hub move's copy is asked for again once it thaws, never dropped.
//!
//! Run with `cargo test -p pill-hub --test nodes job_wakes::`.

use crate::common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::*;
use pill_proto::wire::{HubFrame, JobOut, JobOutKind, NodeFrame, StartTurn, ToolCallFrame, TurnOutcome};
use pill_hub::{Config, Hub, SystemClock};
use pill_proto::{JobId, ThreadId};
use serde_json::{json, Value};

const QUICK: Duration = Duration::from_secs(30);

async fn turn_of(node: &mut StandIn, thread: &ThreadId) -> StartTurn {
    turn_within(node, thread, QUICK).await.expect("a turn in time")
}

/// A turn of `thread` the node is sent within `within`, if any.
async fn turn_within(node: &mut StandIn, thread: &ThreadId, within: Duration) -> Option<StartTurn> {
    tokio::time::timeout(
        within,
        node.until("a turn of the thread", |frame| match frame {
            HubFrame::StartTurn(turn) if &turn.thread == thread => Some(turn.clone()),
            _ => None,
        }),
    )
    .await
    .ok()
}

/// The message of `thread`'s queue whose id starts with `stem`, once there.
fn queued_with(client: &mut Client, thread: &str, stem: &str) -> Value {
    wait(&format!("a {stem} message queued"), QUICK, || {
        let (row, _) = client.thread(thread);
        row["queued"].as_array().and_then(|queued| queued.iter().find(|m| m["id"].as_str().is_some_and(|id| id.starts_with(stem))).cloned())
    })
}

/// A hub with this gathering window, a node welcomed, and a thread.
async fn setup(name: &str, env: &[(&str, &str)]) -> (Scratch, HubProcess, Client, StandIn, String, ThreadId) {
    let scratch = Scratch::new(name);
    let hub = HubProcess::start(&scratch.dir, env);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, node_key) = hub.pair("the laptop");
    let (node, _) = StandIn::welcomed(&hub.address(), &node_id, &node_key).await;
    let thread = client.created("thread.create", json!({ "title": "Build", "harness": "a-harness" }));
    let id: ThreadId = thread.parse().unwrap();
    (scratch, hub, client, node, thread, id)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_job_ends_close_together_wake_their_thread_in_one_turn() {
    let scratch = Scratch::new("job-wakes");
    let hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, node_key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &node_key).await;

    let thread = client.created("thread.create", json!({ "title": "Build", "harness": "a-harness" }));
    let id: ThreadId = thread.parse().unwrap();
    let first = client.created("job.start", json!({ "thread": thread, "command": "cargo build", "notify_on_end": true }));
    let second = client.created("job.start", json!({ "thread": thread, "command": "cargo test", "notify_on_end": true }));

    let woke = turn_of(&mut node, &id).await;
    let said = &woke.message.text;
    assert!(said.contains(&first) && said.contains(&second), "both ends in the one turn: {said}");
    assert!(said.starts_with("Jobs ended."), "{said}");
    assert_eq!(said.matches("reason: ").count(), 2, "each says why it ended: {said}");
    assert!(said.contains("exit_code none") && said.contains("output_bytes 0"), "{said}");
}

/// A job's end queued while a turn runs waits out the gathering window
/// behind it: as that turn ends, the thread is woken at once, never made to
/// gather a second window from then.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_end_that_waited_out_the_window_behind_a_turn_wakes_its_thread_as_the_turn_ends() {
    const GATHER_MS: i64 = 6_000;
    let (_scratch, _hub, mut client, mut node, thread, id) = setup("job-wakes-aged", &[("PILL_HUB_GATHER_MS", "6000")]).await;

    // A turn runs on the node.
    client.done("thread.send", json!({ "thread": thread, "text": "Build it" }));
    let first = turn_of(&mut node, &id).await;
    node.applied(&first.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&id, 1, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, &id, 1)).await;

    // Its job ends while it runs: queued behind it, never steered in.
    let job = client.created("job.start", json!({ "thread": thread, "command": "cargo build", "notify_on_end": true }));
    let job_id = JobId::parse(&job).unwrap();
    node.until("the job, sent", |frame| matches!(frame, HubFrame::RunJob(run) if run.job == job_id).then_some(())).await;
    node.send(&NodeFrame::JobOut(JobOut { job: job_id.clone(), out: JobOutKind::Started })).await;
    node.send(&NodeFrame::JobOut(JobOut { job: job_id.clone(), out: JobOutKind::Ended { exit_code: Some(0), stopped: false } })).await;
    let head = queued_with(&mut client, &thread, pill_record::JOB_ENDED_MSG);
    let queued_at = head["at"].as_i64().expect("when it was queued");

    // The turn runs on past the window.
    let left = (queued_at + GATHER_MS + 500 - now_ms()).max(0);
    tokio::time::sleep(Duration::from_millis(left as u64)).await;
    node.send(&NodeFrame::Entry(mark_piece(&id, 2, ended(TurnOutcome::Completed)))).await;
    let ended_at = Instant::now();
    let next = turn_within(&mut node, &id, Duration::from_secs(4))
        .await
        .unwrap_or_else(|| panic!("the job's end, aged past the window, gathered again after the turn ended ({:?})", ended_at.elapsed()));
    assert!(next.message.text.contains(&job), "the job's end: {}", next.message.text);
}

/// A member's message behind a job's end still gathering wakes the thread
/// at once: a person never waits on the window.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_members_message_behind_a_gathering_job_end_wakes_its_thread_at_once() {
    let (_scratch, _hub, mut client, mut node, thread, id) = setup("job-wakes-member", &[("PILL_HUB_GATHER_MS", "10000")]).await;

    // Its job fails before it starts (the thread is on no machine yet): its
    // end is queued, and gathers for ten seconds.
    let job = client.created("job.start", json!({ "thread": thread, "command": "cargo build", "notify_on_end": true }));
    queued_with(&mut client, &thread, pill_record::JOB_ENDED_MSG);
    let sent = Instant::now();
    client.done("thread.send", json!({ "thread": thread, "text": "And look at the logs" }));
    let woke = turn_within(&mut node, &id, Duration::from_secs(5))
        .await
        .unwrap_or_else(|| panic!("the member's message waited on the job's end gathering ({:?})", sent.elapsed()));
    let said = serde_json::to_string(&woke.message).unwrap();
    assert!(said.contains(&job), "the job's end heads the turn: {said}");
}

/// A job's end gathering, taken off the queue with what the record told
/// the thread waiting behind it: what follows is asked for at once and
/// gathers a window of its own, from when it was queued; the timer of the
/// head taken off never starts it early.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_gathering_job_end_taken_off_the_queue_leaves_what_follows_a_window_of_its_own() {
    const GATHER_MS: i64 = 6_000;
    let (_scratch, _hub, mut client, mut node, thread, id) = setup("job-wakes-cancel", &[("PILL_HUB_GATHER_MS", "6000")]).await;
    let raised = client.done(
        "ask.raise",
        json!({
            "thread": thread,
            "title": "Which branch?",
            "blocking": false,
            "parts": [{
                "id": "branch", "kind": "choice", "question": "Which branch?", "required": true,
                "options": [{ "id": "a", "label": "Main", "consequence": "The first." }, { "id": "b", "label": "Next", "consequence": "The second." }]
            }]
        }),
    );
    let ask = raised["output"]["ask"]["id"].as_str().expect("the ask's id").to_owned();

    // Its job's end gathers; half a window on, the answer is told behind it.
    let job = client.created("job.start", json!({ "thread": thread, "command": "cargo build", "notify_on_end": true }));
    let head = queued_with(&mut client, &thread, pill_record::JOB_ENDED_MSG);
    let head_id = head["id"].as_str().unwrap().to_owned();
    let head_at = head["at"].as_i64().unwrap();
    tokio::time::sleep(Duration::from_millis(((head_at + GATHER_MS / 2 - now_ms()).max(0)) as u64)).await;
    client.done("ask.answer", json!({ "ask": ask, "part": "branch", "value": { "kind": "chosen", "options": ["a"] }, "through": "the app" }));
    let told = queued_with(&mut client, &thread, pill_record::TOLD);
    let told_at = told["at"].as_i64().unwrap();
    client.done("thread.queued_cancel", json!({ "thread": thread, "message": head_id }));

    // The head's timer is due about half a window before the told line's:
    // it starts nothing.
    let early = told_at + GATHER_MS - 1_500 - now_ms();
    assert!(early > 0, "the early window is already past ({early} ms): the check would prove nothing");
    if let Some(turn) = turn_within(&mut node, &id, Duration::from_millis(early as u64)).await {
        panic!("started {} ms after the told line was queued, before its own window: {}", now_ms() - told_at, turn.message.text);
    }
    let woke = turn_within(&mut node, &id, Duration::from_secs(6)).await.expect("what follows starts once its own window is up");
    let said = serde_json::to_string(&woke.message).unwrap();
    assert!(said.contains("answered your ask") && said.contains("Main"), "{said}");
    assert!(!said.contains(&job), "the job's end was taken off: {said}");
}

/// Writes a message into a thread's queue behind the hub's back, as an
/// admission missed or failed for good leaves it: nothing asks for a turn.
fn strand(hub: &HubProcess, thread: &str, message: &str, text: &str) {
    let db = rusqlite::Connection::open(hub.data.join("record.db")).unwrap();
    db.busy_timeout(Duration::from_secs(10)).unwrap();
    let queued = json!([{ "id": message, "text": text, "by": { "kind": "hub" }, "at": now_ms() - 60_000 }]);
    let changed = db
        .execute("UPDATE r_thread SET body = json_set(body, '$.queued', json(?1)) WHERE id = ?2", rusqlite::params![queued.to_string(), thread])
        .unwrap();
    assert_eq!(changed, 1, "{thread}");
}

/// The stale sweep wakes an idle thread left with a message queued and no
/// turn asked for, without a node coming back or the hub restarting; one
/// an open blocking ask of its own holds is asked for once, then left be.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_stale_sweep_wakes_an_idle_thread_left_with_a_message_queued() {
    // A sweep every half second.
    let (_scratch, hub, mut client, mut node, stranded, id) = setup("job-wakes-sweep", &[("PILL_HUB_GHOST_TURN_MS", "2000")]).await;
    let blocked = client.created("thread.create", json!({ "title": "Waits on its ask", "harness": "a-harness" }));
    let blocked_id: ThreadId = blocked.parse().unwrap();
    client.done(
        "ask.raise",
        json!({
            "thread": blocked,
            "title": "May I?",
            "blocking": true,
            "parts": [{
                "id": "go", "kind": "choice", "question": "May I?", "required": true,
                "options": [{ "id": "a", "label": "Yes", "consequence": "It goes." }, { "id": "b", "label": "No", "consequence": "It stops." }]
            }]
        }),
    );
    // What the node's welcome looks at again is over with.
    tokio::time::sleep(Duration::from_secs(1)).await;
    strand(&hub, &blocked, "wake:stranded-blocked", "Go on, when you may");
    strand(&hub, &stranded, "wake:stranded", "Pick up where you left off");
    for thread in [&stranded, &blocked] {
        let (row, _) = client.thread(thread);
        assert!(matches!(row["state"].as_str(), Some("warm" | "asleep")), "idle: {row}");
        assert_eq!(row["queued"].as_array().map(Vec::len), Some(1), "{row}");
    }

    let woke = turn_within(&mut node, &id, Duration::from_secs(10)).await.expect("the sweep wakes the stranded thread");
    assert_eq!(woke.message.text, "Pick up where you left off");
    assert!(rescued(&hub.log_text(), &stranded) >= 1, "woken by the sweep: {}", hub.log_tail());

    // Several sweeps on, the blocked thread was asked for once and is left
    // be: no turn, and its ask still open.
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert!(turn_within(&mut node, &blocked_id, Duration::from_millis(200)).await.is_none(), "an open blocking ask holds its turn");
    let log = hub.log_text();
    assert_eq!(rescued(&log, &blocked), 1, "asked for once, then left to its ask: {}", hub.log_tail());
    let (row, _) = client.thread(&blocked);
    assert!(matches!(row["state"].as_str(), Some("warm" | "asleep")), "never started: {row}");
    assert_eq!(row["queued"].as_array().map(Vec::len), Some(1), "{row}");
}

/// How many times the stale sweep said it rescued `thread`.
fn rescued(log: &str, thread: &str) -> usize {
    log.lines().filter(|line| line.contains("sweep_stale rescuing idle thread") && line.contains(thread)).count()
}

/// Adds a hub message at the end of a thread's queue behind the hub's back.
fn append_hub(hub: &HubProcess, thread: &str, message: &str, text: &str) {
    let db = rusqlite::Connection::open(hub.data.join("record.db")).unwrap();
    db.busy_timeout(Duration::from_secs(10)).unwrap();
    let queued = json!({ "id": message, "text": text, "by": { "kind": "hub" }, "at": now_ms() - 60_000 });
    let changed = db
        .execute("UPDATE r_thread SET body = json_insert(body, '$.queued[#]', json(?1)) WHERE id = ?2", rusqlite::params![queued.to_string(), thread])
        .unwrap();
    assert_eq!(changed, 1, "{thread}");
}

/// Reads what the node is sent for `quiet`: no turn of any of `threads`.
async fn no_turn_for(node: &mut StandIn, threads: &[&ThreadId], quiet: Duration) {
    let until = Instant::now() + quiet;
    while let Some(left) = until.checked_duration_since(Instant::now()) {
        match node.next(left).await {
            Ok(HubFrame::StartTurn(turn)) if threads.contains(&&turn.thread) => panic!("thread {} was started: {:?}", turn.thread, turn.message.text),
            Ok(_) => {}
            Err(_) => return,
        }
    }
}

/// A hub sweeping every half second, with one place of one room that
/// queues when full, its node welcomed, and a turn holding that room.
async fn one_room(name: &str) -> (Scratch, HubProcess, Client, StandIn, ThreadId) {
    let scratch = Scratch::new(name);
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_GHOST_TURN_MS", "2000")]);
    let mut client = hub.client();
    client.harness("a-harness");
    client.done("place.add", json!({ "name": "the laptop", "where": "away", "at_once": 1, "when_full": { "then": "queue" } }));
    let (node_id, node_key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &node_key).await;
    let holder = client.created("thread.create", json!({ "title": "Hold the room", "harness": "a-harness" }));
    let holder_id: ThreadId = holder.parse().unwrap();
    client.done("thread.send", json!({ "thread": holder, "text": "Hold the room" }));
    let first = turn_of(&mut node, &holder_id).await;
    node.applied(&first.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&holder_id, 1, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, &holder_id, 1)).await;
    (scratch, hub, client, node, holder_id)
}

/// The holder's turn ends: its room is free.
async fn free_the_room(client: &mut Client, node: &mut StandIn, holder: &ThreadId) {
    node.send(&NodeFrame::Entry(mark_piece(holder, 2, ended(TurnOutcome::Completed)))).await;
    node.until("the end, acknowledged", |frame| acked(frame, holder, 2)).await;
    wait("the room, free", QUICK, || (client.thread(holder.as_str()).0["state"] != "running").then_some(()));
}

/// A thread sent `text` while the only room is taken: it waits for room.
fn waiting_for_room(client: &mut Client, title: &str, fields: Value) -> (String, ThreadId) {
    let mut create = json!({ "title": title, "harness": "a-harness" });
    if let (Some(create), Some(more)) = (create.as_object_mut(), fields.as_object()) {
        create.extend(more.clone());
    }
    let thread = client.created("thread.create", create);
    client.done("thread.send", json!({ "thread": thread, "text": title }));
    wait("it to wait for room", QUICK, || (client.thread(&thread).0["state"] == "queued").then_some(()));
    let id = thread.parse().unwrap();
    (thread, id)
}

fn at_rest(client: &mut Client, thread: &str, state: &str, left: usize) -> Value {
    let (row, _) = client.thread(thread);
    assert_eq!(row["state"], state, "{row}");
    assert_eq!(row["queued"].as_array().map(Vec::len), Some(left), "{row}");
    row
}

/// P1-1: a thread taken out of the queue ("Take out of the queue"), and one
/// whose wait is cancelled as Cancel wait does it (its draft taken back, a
/// hub message left queued), stay at rest across the sweeps once room is
/// free: the sweep never asks for what someone chose to put to rest.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_taken_out_of_the_queue_stays_at_rest_through_the_sweep() {
    let (_scratch, hub, mut client, mut node, holder) = one_room("job-wakes-rest").await;
    let (cancelled, cancelled_id) = waiting_for_room(&mut client, "Plan the week", json!({}));
    let (drafted, drafted_id) = waiting_for_room(&mut client, "Draft the notes", json!({}));
    append_hub(&hub, &drafted, "wake:left-behind", "A wake left behind");

    client.done("queue.cancel", json!({ "who": { "kind": "thread", "thread": cancelled } }));
    client.done("queue.cancel", json!({ "who": { "kind": "thread", "thread": drafted } }));
    let (row, _) = client.thread(&drafted);
    let draft = row["queued"]
        .as_array()
        .and_then(|queued| queued.iter().find(|m| m["by"]["kind"] == "member"))
        .and_then(|m| m["id"].as_str())
        .unwrap_or_else(|| panic!("the member's draft: {row}"))
        .to_owned();
    client.done("thread.queued_cancel", json!({ "thread": drafted, "message": draft }));

    free_the_room(&mut client, &mut node, &holder).await;
    // Six sweeps or so.
    no_turn_for(&mut node, &[&cancelled_id, &drafted_id], Duration::from_secs(3)).await;
    at_rest(&mut client, &cancelled, "asleep", 1);
    let row = at_rest(&mut client, &drafted, "asleep", 1);
    assert_eq!(row["queued"][0]["id"], "wake:left-behind", "{row}");
    let log = hub.log_text();
    assert_eq!(rescued(&log, &cancelled) + rescued(&log, &drafted), 0, "{}", hub.log_tail());
}

/// P1-1: a thread brought back from the archive with messages it held
/// queued from before stays at rest: the sweep never runs them.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_brought_back_from_the_archive_stays_at_rest_through_the_sweep() {
    let (_scratch, hub, mut client, mut node, thread, id) = setup("job-wakes-restore", &[("PILL_HUB_GHOST_TURN_MS", "2000")]).await;
    client.done("thread.archive", json!({ "thread": thread }));
    strand(&hub, &thread, "wake:before-archive", "Left from before");
    client.done("thread.unarchive", json!({ "thread": thread }));
    no_turn_for(&mut node, &[&id], Duration::from_secs(3)).await;
    let (row, _) = client.thread(&thread);
    assert!(matches!(row["state"].as_str(), Some("warm" | "asleep")), "at rest: {row}");
    assert_eq!(row["queued"].as_array().map(Vec::len), Some(1), "{row}");
    assert_eq!(rescued(&hub.log_text(), &thread), 0, "{}", hub.log_tail());
}

/// N4: a thread put to rest on purpose (taken out of the queue, brought
/// back from the archive) stays at rest as its node comes back: the
/// reconcile its welcome runs never asks for what someone chose to put to
/// rest, just as the sweep never does. Something new queued for it ends
/// the rest.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_at_rest_stays_at_rest_as_its_node_comes_back() {
    let scratch = Scratch::new("job-wakes-rest-reconnect");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_GHOST_TURN_MS", "2000")]);
    let mut client = hub.client();
    client.harness("a-harness");
    client.done("place.add", json!({ "name": "the laptop", "where": "away", "at_once": 1, "when_full": { "then": "queue" } }));
    let (node_id, node_key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &node_key).await;
    // One turn holds the only room.
    let holder = client.created("thread.create", json!({ "title": "Hold the room", "harness": "a-harness" }));
    let holder_id: ThreadId = holder.parse().unwrap();
    client.done("thread.send", json!({ "thread": holder, "text": "Hold the room" }));
    let first = turn_of(&mut node, &holder_id).await;
    node.applied(&first.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&holder_id, 1, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, &holder_id, 1)).await;

    // Taken out of the queue, a hub message left queued behind it.
    let (cancelled, cancelled_id) = waiting_for_room(&mut client, "Plan the week", json!({}));
    append_hub(&hub, &cancelled, "wake:left-behind", "A wake left behind");
    client.done("queue.cancel", json!({ "who": { "kind": "thread", "thread": cancelled } }));
    // Brought back from the archive with a message from before.
    let restored = client.created("thread.create", json!({ "title": "From before", "harness": "a-harness" }));
    let restored_id: ThreadId = restored.parse().unwrap();
    client.done("thread.archive", json!({ "thread": restored }));
    strand(&hub, &restored, "wake:before-archive", "Left from before");
    client.done("thread.unarchive", json!({ "thread": restored }));

    free_the_room(&mut client, &mut node, &holder_id).await;
    no_turn_for(&mut node, &[&cancelled_id, &restored_id], Duration::from_secs(2)).await;

    // Its node goes and comes back: welcomed again, and reconciled.
    drop(node);
    tokio::time::sleep(Duration::from_millis(500)).await;
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &node_key).await;
    no_turn_for(&mut node, &[&cancelled_id, &restored_id], Duration::from_secs(3)).await;
    let row = at_rest(&mut client, &cancelled, "asleep", 2);
    assert!(row["queued"].as_array().is_some_and(|queued| queued.iter().any(|m| m["id"] == "wake:left-behind")), "{row}");
    let (row, _) = client.thread(&restored);
    assert!(matches!(row["state"].as_str(), Some("warm" | "asleep")), "at rest: {row}");
    assert_eq!(row["queued"].as_array().map(Vec::len), Some(1), "{row}");
    let log = hub.log_text();
    assert_eq!(rescued(&log, &cancelled) + rescued(&log, &restored), 0, "{}", hub.log_tail());

    // Something new for it ends the rest: it runs.
    client.done("thread.send", json!({ "thread": restored, "text": "Go on now" }));
    turn_of(&mut node, &restored_id).await;
}

/// B44 P2-1: a thread taken out of the queue stays at rest across a hub
/// restart, which starts with nothing in memory: neither its first
/// reconcile, nor its node coming back, nor its sweeps ask for what someone
/// took out. Something new queued for it ends the rest.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_taken_out_of_the_queue_stays_at_rest_through_a_hub_restart() {
    rests_through_a_restart("job-wakes-rest-restart", 0, false).await;
}

/// Nor where what it waited with says a time ahead of the hub's clock, as a
/// channel's message may: it was queued before the cancel all the same.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_ahead_of_the_hubs_clock_rests_through_a_hub_restart() {
    rests_through_a_restart("job-wakes-rest-ahead", 600_000, false).await;
}

/// Another thread's question is something new for it too.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_peers_question_ends_the_rest_after_a_hub_restart() {
    rests_through_a_restart("job-wakes-rest-peer", 0, true).await;
}

/// A thread waits for room with a message `ahead` ms ahead of the hub's
/// clock, is taken out of the queue and rests through a hub restart, until
/// it is sent a message, or `asked` something by another thread.
async fn rests_through_a_restart(name: &str, ahead: i64, asked: bool) {
    let scratch = Scratch::new(name);
    let mut hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_GHOST_TURN_MS", "2000")]);
    let mut client = hub.client();
    client.harness("a-harness");
    client.done("place.add", json!({ "name": "the laptop", "where": "away", "at_once": 1, "when_full": { "then": "queue" } }));
    let (node_id, node_key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &node_key).await;
    let holder = client.created("thread.create", json!({ "title": "Hold the room", "harness": "a-harness" }));
    let holder_id: ThreadId = holder.parse().unwrap();
    client.done("thread.send", json!({ "thread": holder, "text": "Hold the room" }));
    let first = turn_of(&mut node, &holder_id).await;
    node.applied(&first.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&holder_id, 1, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, &holder_id, 1)).await;

    let (cancelled, cancelled_id) = waiting_for_room(&mut client, "Plan the week", json!({}));
    if ahead > 0 {
        let db = rusqlite::Connection::open(hub.data.join("record.db")).unwrap();
        db.busy_timeout(Duration::from_secs(10)).unwrap();
        let changed = db.execute("UPDATE r_thread SET body = json_set(body, '$.queued[0].at', ?1) WHERE id = ?2", rusqlite::params![now_ms() + ahead, cancelled]).unwrap();
        assert_eq!(changed, 1, "{cancelled}");
    }
    client.done("queue.cancel", json!({ "who": { "kind": "thread", "thread": cancelled } }));
    at_rest(&mut client, &cancelled, "asleep", 1);
    free_the_room(&mut client, &mut node, &holder_id).await;

    // The hub stops and starts again on the same folder, its node back.
    drop(node);
    hub.stop();
    hub.start_again();
    let mut client = hub.client();
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &node_key).await;
    // Six sweeps or so.
    no_turn_for(&mut node, &[&cancelled_id], Duration::from_secs(3)).await;
    at_rest(&mut client, &cancelled, "asleep", 1);
    assert_eq!(rescued(&hub.log_text(), &cancelled), 0, "{}", hub.log_tail());

    // Something new for it ends the rest: it runs.
    if asked {
        client.done("thread.send", json!({ "thread": holder, "text": "Ask them the day" }));
        let asks = turn_of(&mut node, &holder_id).await;
        node.applied(&asks.id).await;
        node.send(&NodeFrame::Entry(mark_piece(&holder_id, 3, started()))).await;
        node.until("the start, acknowledged", |frame| acked(frame, &holder_id, 3)).await;
        let call = ToolCallFrame { call: "ask".into(), thread: holder_id.clone(), tool: "thread_ask_peer".into(), arguments: json!({ "thread": cancelled, "text": "Which day?" }), at: now_ms() };
        node.send(&NodeFrame::ToolCall(call)).await;
        let error = node.until("the question, asked", |frame| match frame {
            HubFrame::ToolResult(result) if result.call == "ask" => Some(result.error.clone()),
            _ => None,
        });
        assert_eq!(error.await, None);
        wait("it to wait for the asker's room", QUICK, || (client.thread(&cancelled).0["state"] == "queued").then_some(()));
        node.send(&NodeFrame::Entry(mark_piece(&holder_id, 4, ended(TurnOutcome::Completed)))).await;
    } else {
        client.done("thread.send", json!({ "thread": cancelled, "text": "Go on now" }));
    }
    turn_of(&mut node, &cancelled_id).await;
}

/// P2-1: a thread parked as its project stops, with its message still
/// queued, stays parked across the sweeps, and starting the project again
/// neither queues nor starts it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_parked_by_its_project_stopping_stays_parked_through_the_sweep() {
    let (_scratch, hub, mut client, mut node, holder) = one_room("job-wakes-parked").await;
    let (project, _) = client.project_with("Builds", json!({ "harness": "a-harness" }));
    let (parked, parked_id) = waiting_for_room(&mut client, "Build it", json!({ "project": project }));
    client.done("project.stop", json!({ "project": project, "reason": "for the night" }));
    wait("it to be parked", QUICK, || (client.thread(&parked).0["state"] == "parked").then_some(()));

    free_the_room(&mut client, &mut node, &holder).await;
    no_turn_for(&mut node, &[&parked_id], Duration::from_secs(3)).await;
    at_rest(&mut client, &parked, "parked", 1);
    client.done("project.start", json!({ "project": project }));
    no_turn_for(&mut node, &[&parked_id], Duration::from_secs(3)).await;
    at_rest(&mut client, &parked, "parked", 1);
    assert_eq!(rescued(&hub.log_text(), &parked), 0, "{}", hub.log_tail());
}

/// P2-2: an idle thread that waits for a resource, with a message queued,
/// cannot be let in until it has it: the sweep asks for it once for that
/// head, never again every sweep.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_sweep_asks_for_each_head_once() {
    let (_scratch, hub, mut client, mut node, waiting, waiting_id) = setup("job-wakes-once", &[("PILL_HUB_GHOST_TURN_MS", "2000")]).await;
    let holder = client.created("thread.create", json!({ "title": "Print the report", "harness": "a-harness" }));
    let printer = client.created("resource.add", json!({ "name": "The printer", "at_once": 1 }));
    client.done("resource.take", json!({ "resource": printer, "by": { "kind": "thread", "thread": holder } }));
    let took = client.done("resource.take", json!({ "resource": printer, "by": { "kind": "thread", "thread": waiting } }));
    assert_eq!(took["output"]["kind"], "queued", "it waits behind the holder: {took}");
    strand(&hub, &waiting, "wake:needs-the-printer", "Print it");

    // Six sweeps or so: asked for once, refused (it waits for the
    // printer), and left be.
    no_turn_for(&mut node, &[&waiting_id], Duration::from_secs(3)).await;
    assert_eq!(rescued(&hub.log_text(), &waiting), 1, "{}", hub.log_tail());
    let (row, _) = client.thread(&waiting);
    assert_eq!(row["queued"].as_array().map(Vec::len), Some(1), "{row}");
}

/// N2: a job's end gathering when the record is frozen for a hub move's
/// copy: its turn, asked for at the window's end, is turned away only for
/// the freeze. It is held, not dropped: nothing reaches the node while
/// frozen, and once the record thaws the turn is asked for again and starts
/// at once (well before any stale sweep), with nothing else sent to wake it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_asked_for_while_the_record_is_frozen_starts_once_it_thaws() {
    const GATHER_MS: i64 = 2_000;
    const KEY: &str = "the-key-of-the-laptop";
    let scratch = Scratch::new("job-wakes-frozen");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(SystemClock);
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    config.gather_ms = GATHER_MS as u64;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock).await.unwrap();
    let mut client = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    client.harness("a-harness");
    let node_id = pill_proto::IdGen::new().id::<pill_proto::NodeId>(1).to_string();
    client.done("node.pair", json!({ "id": node_id, "name": "the laptop", "public_key": pill_hub::keys::digest(KEY) }));
    let (mut node, _) = StandIn::welcomed(&format!("ws://{}", hub.node_address()), &node_id, KEY).await;
    let thread = client.created("thread.create", json!({ "title": "Build", "harness": "a-harness" }));
    let id: ThreadId = thread.parse().unwrap();

    // Its job fails before it starts (the thread is on no machine yet): its
    // end is queued, and gathers.
    let job = client.created("job.start", json!({ "thread": thread, "command": "cargo build", "notify_on_end": true }));
    let head = queued_with(&mut client, &thread, pill_record::JOB_ENDED_MSG);
    let queued_at = head["at"].as_i64().expect("when it was queued");

    // Frozen while it gathers, and kept frozen well past the window: the
    // ask at its end is turned away, and nothing reaches the node.
    hub.record.freeze(true).await;
    let left = (queued_at + GATHER_MS + 2_000 - now_ms()).max(500);
    assert!(turn_within(&mut node, &id, Duration::from_millis(left as u64)).await.is_none(), "a turn while the record was frozen");

    // Thawed, and nothing else: the held ask goes again.
    hub.record.freeze(false).await;
    let thawed = Instant::now();
    let next = turn_within(&mut node, &id, Duration::from_secs(8))
        .await
        .unwrap_or_else(|| panic!("the turn turned away for the freeze was never asked for again ({:?} after the thaw)", thawed.elapsed()));
    assert!(next.message.text.contains(&job), "the job's end: {}", next.message.text);
    hub.stop().await;
}
