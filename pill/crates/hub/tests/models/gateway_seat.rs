//! A thread's token is served for what its node says it runs or holds of
//! itself (B50) only while the hub would let the thread start that work,
//! with a stand-in node at a place that runs one turn at a time:
//!
//! - a wake turn its node runs before the record hears of it is served in an
//!   active project, and so is background work that asks the model; in a
//!   paused project (not kept through the pause) neither is, until it is
//!   resumed;
//! - a turn the hub refused, or the member stopped, opens nothing for what
//!   its node says it runs (a frame said again, background work flipping),
//!   until the node says it runs none, or that turn ends: a member's stop, a
//!   turn cut as stuck, alike (B50 R8);
//! - a stop that races the node's own end, or an "over" end of a turn its
//!   node shows none of, never closes the background work the node said it
//!   holds, nor refuses the wake it runs next (B50 R2);
//! - a turn its node began with its place full is let in over room and
//!   served as the record's own; stopped, what its node still runs is not;
//! - only the node that holds a thread is heard; one that goes for good
//!   (away as long as it may be) lets go of what it said;
//! - a link that drops for a moment lets go of nothing: back, a thread its
//!   node says still holds work is served throughout, and one it says
//!   nothing of is let go a little after;
//! - the record's own turn is served the moment the node is sent it;
//! - a thread removed from the record ends, whatever it was running;
//! - what a node says opens or closes its thread's seat as it is read, while
//!   the hub's runner still waits on a slow write to `record.db`: a burst it
//!   says meanwhile is never undone when the runner catches up, nor is its
//!   word said straight after coming back.
//!
//! Run with `cargo test -p pill-hub --test models gateway_seat::`.

use crate::common;

use std::time::Duration;

use common::*;
use pill_proto::wire::{HubFrame, LiveState, NodeFrame, QuietFrame, StartTurn, StateFrame, TurnOutcome};
use pill_proto::ThreadId;
use serde_json::json;

const WITHIN: Duration = Duration::from_secs(20);
/// How long a token is watched for a change it must not make.
const QUIET: Duration = Duration::from_millis(1_500);
/// How soon what a node says opens or closes its thread's seat, whatever
/// the runner is doing.
const AT_ONCE: Duration = Duration::from_millis(250);
/// The longest the record is held from the hub's writes: under the 5 s its
/// writer waits for the lock before it gives up on a write.
const HELD_MOST: Duration = Duration::from_millis(4_000);

struct World {
    _scratch: Scratch,
    hub: HubProcess,
    client: Client,
    node: StandIn,
}

/// A hub with one place, the node's, that runs one turn at a time and
/// queues the rest.
async fn world(name: &str) -> World {
    world_away(name, "120000").await
}

/// [`world`], its node let be away `away_ms` before what it held is let go.
async fn world_away(name: &str, away_ms: &str) -> World {
    let (world, _, _) = world_with_key(name, away_ms).await;
    world
}

/// [`world_away`], with the node's id and key, to come back with.
async fn world_with_key(name: &str, away_ms: &str) -> (World, String, String) {
    world_with(name, away_ms, &[]).await
}

/// [`world_with_key`], the hub started with `more` beside.
async fn world_with(name: &str, away_ms: &str, more: &[(&str, &str)]) -> (World, String, String) {
    let scratch = Scratch::new(name);
    let mut env = vec![("PILL_HUB_GATHER_MS", "50"), ("PILL_HUB_NO_NODE_MS", "600000"), ("PILL_HUB_NODE_AWAY_MS", away_ms)];
    env.extend_from_slice(more);
    let hub = HubProcess::start(&scratch.dir, &env);
    let mut client = hub.client();
    client.harness("a-harness");
    client.done("place.add", json!({ "name": "the laptop", "where": "away", "at_once": 1, "when_full": { "then": "queue" } }));
    let (node_id, key) = hub.pair("the laptop");
    let (node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    (World { _scratch: scratch, hub, client, node }, node_id, key)
}

fn created(client: &mut Client, args: serde_json::Value) -> (String, ThreadId) {
    let thread = client.created("thread.create", args);
    let id = thread_id(&thread);
    (thread, id)
}

fn good(client: &mut Client, thread: &str) -> bool {
    client.get("thread", json!({ "thread": thread }))["token_good"] == true
}

/// Waits for the thread's token to be good, or not.
fn token_is(client: &mut Client, thread: &str, wanted: bool, what: &str) {
    wait(what, WITHIN, || (good(client, thread) == wanted).then_some(()));
}

/// The thread's token stays as it is for a while.
fn token_stays(client: &mut Client, thread: &str, wanted: bool, what: &str) {
    let until = std::time::Instant::now() + QUIET;
    while std::time::Instant::now() < until {
        assert_eq!(good(client, thread), wanted, "{what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn said(thread: &ThreadId, state: LiveState, holds_work: bool) -> NodeFrame {
    NodeFrame::State(StateFrame { thread: thread.clone(), state, at: now_ms(), last_seq: 0, holds_work, holds_background: false })
}

async fn turn_for(node: &mut StandIn, thread: &ThreadId) -> StartTurn {
    tokio::time::timeout(
        WITHIN,
        node.until("a turn", |frame| match frame {
            HubFrame::StartTurn(turn) if &turn.thread == thread => Some(turn.clone()),
            _ => None,
        }),
    )
    .await
    .expect("a turn in time")
}

async fn stopped(node: &mut StandIn, thread: &ThreadId) -> String {
    tokio::time::timeout(
        WITHIN,
        node.until("the turn, stopped", |frame| match frame {
            HubFrame::Interrupt(order) if &order.thread == thread => Some(order.id.clone()),
            _ => None,
        }),
    )
    .await
    .expect("a stop in time")
}

/// The thread runs one turn of the record's on the node, from `seq`, and
/// ends it: the node holds it from then on, warm and idle.
async fn one_turn(w: &mut World, thread: &str, id: &ThreadId, seq: u64) {
    w.client.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    let turn = turn_for(&mut w.node, id).await;
    w.node.applied(&turn.id).await;
    w.node.send(&NodeFrame::Entry(mark_piece(id, seq, started()))).await;
    w.node.send(&NodeFrame::Entry(mark_piece(id, seq + 1, ended(TurnOutcome::Completed)))).await;
    w.node.until("the end, acknowledged", |frame| acked(frame, id, seq + 1)).await;
    w.node.send(&said(id, LiveState::Warm, false)).await;
    token_is(&mut w.client, thread, false, "idle between turns, the token is closed");
}

/// The node begins a turn of itself, at `seq`.
async fn begins(w: &mut World, thread: &ThreadId, seq: u64) {
    w.node.send(&NodeFrame::Entry(mark_piece(thread, seq, started()))).await;
    w.node.until("the start, acknowledged", |frame| acked(frame, thread, seq)).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_wake_and_background_work_are_served_in_an_active_project_and_not_in_a_paused_one() {
    let mut w = world("seat-paused").await;
    let project = w.client.created("project.create", json!({ "name": "Work" }));
    let (thread, id) = created(&mut w.client, json!({ "title": "Wakes", "project": project, "harness": "a-harness" }));
    one_turn(&mut w, &thread, &id, 1).await;

    // Active: the wake its node runs, before the record hears of it, is
    // served; so is an agent of its own in the background.
    w.node.send(&said(&id, LiveState::Running, false)).await;
    token_is(&mut w.client, &thread, true, "the wake is served");
    w.node.send(&said(&id, LiveState::Warm, false)).await;
    token_is(&mut w.client, &thread, false, "idle again");
    w.node.send(&said(&id, LiveState::Warm, true)).await;
    token_is(&mut w.client, &thread, true, "background work is served");

    // Paused (nothing kept through it): no new spend. What the node holds,
    // and a wake it runs, are refused.
    w.client.done("project.pause", json!({ "project": project, "reason": "Holiday" }));
    token_is(&mut w.client, &thread, false, "paused: its background work is closed");
    w.node.send(&said(&id, LiveState::Running, false)).await;
    token_stays(&mut w.client, &thread, false, "paused: a wake is not served");
    w.node.send(&said(&id, LiveState::Warm, true)).await;
    token_stays(&mut w.client, &thread, false, "paused: background work is not served");

    // Resumed: what its node still holds is served again.
    w.client.done("project.resume", json!({ "project": project }));
    token_is(&mut w.client, &thread, true, "resumed: background work is served again");

    // The hub paused: held as well.
    w.client.done("workspace.pause_hub", json!({}));
    token_is(&mut w.client, &thread, false, "the hub paused: closed");
    w.client.done("workspace.resume_hub", json!({}));
    token_is(&mut w.client, &thread, true, "the hub runs again: served");
    w.node.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_blocking_ask_holds_its_threads_background_work_until_it_is_answered() {
    let mut w = world("seat-blocked").await;
    let (thread, id) = created(&mut w.client, json!({ "title": "Asks", "harness": "a-harness" }));
    one_turn(&mut w, &thread, &id, 1).await;
    w.node.send(&said(&id, LiveState::Warm, true)).await;
    token_is(&mut w.client, &thread, true, "background work is served");
    let ask = w.client.done(
        "ask.raise",
        json!({
            "thread": thread,
            "title": "Which one?",
            "blocking": true,
            "parts": [{ "id": "which", "kind": "choice", "question": "Which one?", "required": true,
                "options": [{ "id": "a", "label": "This", "consequence": "This." }, { "id": "b", "label": "That", "consequence": "That." }] }]
        }),
    );
    token_is(&mut w.client, &thread, false, "blocked by its own ask: closed");
    let ask = ask["output"]["ask"]["id"].as_str().unwrap_or_else(|| panic!("no ask: {ask}")).to_owned();
    w.client.done("ask.withdraw", json!({ "ask": ask }));
    token_is(&mut w.client, &thread, true, "the ask withdrawn: served again");
    w.node.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refused_turn_stays_closed_until_its_node_runs_none() {
    let mut w = world("seat-refused").await;
    // One that waits for a resource is refused a turn (no project pause,
    // no hub pause, no ask: nothing holds it but the refusal).
    let (_, holder_id) = created(&mut w.client, json!({ "title": "Holds the lab", "harness": "a-harness" }));
    let (waiter, waiter_id) = created(&mut w.client, json!({ "title": "Waits for the lab", "harness": "a-harness" }));
    let lab = w.client.created("resource.add", json!({ "name": "The lab", "at_once": 1 }));
    w.client.done("resource.take", json!({ "resource": lab, "by": { "kind": "thread", "thread": holder_id } }));
    w.client.done("resource.take", json!({ "resource": lab, "by": { "kind": "thread", "thread": waiter } }));
    begins(&mut w, &waiter_id, 1).await;
    let id = stopped(&mut w.node, &waiter_id).await;
    assert!(id.contains(":unadmitted:"), "{id}");

    // Its node still says it runs the turn, and holds work: nothing opens.
    w.node.send(&said(&waiter_id, LiveState::Running, true)).await;
    token_stays(&mut w.client, &waiter, false, "a refused turn is never served");
    w.node.send(&said(&waiter_id, LiveState::Running, false)).await;
    token_stays(&mut w.client, &waiter, false, "said again, still refused");

    // The node stopped it: it runs none. From then on its word counts.
    w.node.send(&NodeFrame::Entry(mark_piece(&waiter_id, 2, ended(TurnOutcome::Interrupted)))).await;
    w.node.until("the end, acknowledged", |frame| acked(frame, &waiter_id, 2)).await;
    w.node.send(&said(&waiter_id, LiveState::Warm, false)).await;
    token_stays(&mut w.client, &waiter, false, "idle: closed");
    w.node.send(&said(&waiter_id, LiveState::Warm, true)).await;
    token_is(&mut w.client, &waiter, true, "the refusal over, background work is served");
    w.node.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_let_in_over_room_is_served_and_a_stop_of_it_closes_it_for_good() {
    let mut w = world("seat-ahead").await;
    let (busy, busy_id) = created(&mut w.client, json!({ "title": "Busy", "harness": "a-harness" }));
    let (woken, woken_id) = created(&mut w.client, json!({ "title": "Woken", "harness": "a-harness" }));
    w.client.done("thread.send", json!({ "thread": busy, "text": "Take a while" }));
    let turn = turn_for(&mut w.node, &busy_id).await;
    w.node.applied(&turn.id).await;
    w.node.send(&NodeFrame::Entry(mark_piece(&busy_id, 1, started()))).await;
    w.node.until("the start, acknowledged", |frame| acked(frame, &busy_id, 1)).await;

    // Its node begins a turn of itself with no room: the record lets it in
    // over room, and it is served as the record's own turn.
    begins(&mut w, &woken_id, 1).await;
    wait("woken running", WITHIN, || (w.client.thread(&woken).0["state"] == "running").then_some(()));
    token_is(&mut w.client, &woken, true, "a turn let in over room is served");

    // The member stops it, as the record's own turn: its node, slow to stop,
    // says again it runs it, and once its node has ended it that opens
    // nothing (B50 R8).
    w.client.done("thread.interrupt", json!({ "thread": woken }));
    let id = stopped(&mut w.node, &woken_id).await;
    assert!(!id.contains(":unadmitted:"), "{id}");
    w.node.send(&said(&woken_id, LiveState::Running, true)).await;
    w.node.send(&NodeFrame::Entry(mark_piece(&woken_id, 2, ended(TurnOutcome::Interrupted)))).await;
    w.node.until("the end, acknowledged", |frame| acked(frame, &woken_id, 2)).await;
    token_is(&mut w.client, &woken, false, "stopped: closed");
    token_stays(&mut w.client, &woken, false, "a stopped turn its node still runs is not served");
    w.node.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn only_the_holding_node_is_heard_and_one_that_goes_lets_go_of_what_it_said() {
    let mut w = world_away("seat-holder", "4000").await;
    let (thread, id) = created(&mut w.client, json!({ "title": "Held", "harness": "a-harness" }));
    one_turn(&mut w, &thread, &id, 1).await;

    // Another node says it holds work for the thread: not heard.
    let (other_id, other_key) = w.hub.pair("another machine");
    let (mut other, _) = StandIn::welcomed(&w.hub.address(), &other_id, &other_key).await;
    other.send(&said(&id, LiveState::Warm, true)).await;
    other.send(&said(&id, LiveState::Running, true)).await;
    token_stays(&mut w.client, &thread, false, "a node that does not hold the thread is not heard");
    other.close().await;

    // The node that holds it is; and when it goes for good, what it said
    // goes too. Gone a moment only, it is still served: its harness may be
    // working there.
    w.node.send(&said(&id, LiveState::Warm, true)).await;
    token_is(&mut w.client, &thread, true, "its own node is heard");
    let World { node, .. } = w;
    node.close().await;
    token_stays(&mut w.client, &thread, true, "a moment after its node went: still served");
    token_is(&mut w.client, &thread, false, "its node away as long as it may be: closed");
}

/// P0 (HTTP 401 across a link flap): a node whose link drops for a moment
/// leaves its harness working, asking the model with its threads' tokens.
/// What it said they hold is kept served while it is gone; back, a thread
/// it says still holds work is served throughout, and one it says nothing
/// of (its harness went with a restart) is let go a little after.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_moments_drop_keeps_what_the_node_holds_served_until_it_says_again() {
    let (mut w, node_id, key) = world_with_key("seat-flap", "600000").await;
    let (working, working_id) = created(&mut w.client, json!({ "title": "Working", "harness": "a-harness" }));
    let (silent, silent_id) = created(&mut w.client, json!({ "title": "Silent", "harness": "a-harness" }));
    one_turn(&mut w, &working, &working_id, 1).await;
    one_turn(&mut w, &silent, &silent_id, 1).await;
    w.node.send(&said(&working_id, LiveState::Warm, true)).await;
    w.node.send(&said(&silent_id, LiveState::Warm, true)).await;
    token_is(&mut w.client, &working, true, "background work: served");
    token_is(&mut w.client, &silent, true, "background work: served");

    // The link drops: nothing is closed.
    let World { node, .. } = w;
    node.close().await;
    token_stays(&mut w.client, &working, true, "its node gone a moment: still served");
    assert!(good(&mut w.client, &silent), "its node gone a moment: still served");

    // Back, it says the one still holds work, and nothing of the other.
    let (mut node, _) = StandIn::welcomed(&w.hub.address(), &node_id, &key).await;
    node.send(&said(&working_id, LiveState::Warm, true)).await;
    token_is(&mut w.client, &silent, false, "said nothing of since it came back: let go");
    token_stays(&mut w.client, &working, true, "said again to hold work: served throughout");
    // What it says from now on counts as before.
    node.send(&said(&working_id, LiveState::Warm, false)).await;
    token_is(&mut w.client, &working, false, "its work over: closed");
    node.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_records_turn_is_served_the_moment_its_node_is_sent_it() {
    let mut w = world("seat-dispatch").await;
    let (thread, id) = created(&mut w.client, json!({ "title": "Sent", "harness": "a-harness" }));
    for seq in [1, 3, 5] {
        w.client.done("thread.send", json!({ "thread": thread, "text": format!("Turn at {seq}") }));
        let turn = turn_for(&mut w.node, &id).await;
        // Asked the moment the node has it, before anything it sends back.
        assert!(good(&mut w.client, &thread), "the token is good before the node hears of the turn");
        w.node.applied(&turn.id).await;
        w.node.send(&NodeFrame::Entry(mark_piece(&id, seq, started()))).await;
        w.node.send(&NodeFrame::Entry(mark_piece(&id, seq + 1, ended(TurnOutcome::Completed)))).await;
        w.node.until("the end, acknowledged", |frame| acked(frame, &id, seq + 1)).await;
        token_is(&mut w.client, &thread, false, "between turns, closed");
    }
    w.node.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_removed_thread_ends_whatever_it_was_running() {
    let mut w = world("seat-removed").await;
    let (thread, id) = created(&mut w.client, json!({ "title": "Removed", "harness": "a-harness" }));
    w.client.done("thread.send", json!({ "thread": thread, "text": "Work" }));
    let turn = turn_for(&mut w.node, &id).await;
    w.node.applied(&turn.id).await;
    w.node.send(&NodeFrame::Entry(mark_piece(&id, 1, started()))).await;
    w.node.until("the start, acknowledged", |frame| acked(frame, &id, 1)).await;
    w.node.send(&said(&id, LiveState::Running, true)).await;
    token_is(&mut w.client, &thread, true, "running: served");

    w.client.done("thread.remove", json!({ "thread": thread }));
    token_is(&mut w.client, &thread, false, "removed: closed");
    // What its node says after opens nothing.
    w.node.send(&said(&id, LiveState::Warm, true)).await;
    w.node.send(&said(&id, LiveState::Running, true)).await;
    token_stays(&mut w.client, &thread, false, "a removed thread is never served again");
    w.node.close().await;
}

/// What the hub last took the node to say the thread is doing (`Meta::Live`,
/// set by the runner as it takes the node's state).
fn live(client: &mut Client, thread: &str) -> serde_json::Value {
    client.get("thread", json!({ "thread": thread }))["hub"]["live"].clone()
}

fn live_is(client: &mut Client, thread: &str, wanted: &str, what: &str) {
    wait(what, WITHIN, || (live(client, thread) == wanted).then_some(()));
}

/// Waits, at most [`AT_ONCE`], for the thread's token to be good or not;
/// gives how long it took.
fn token_at_once(client: &mut Client, thread: &str, wanted: bool, what: &str) -> Duration {
    let since = std::time::Instant::now();
    loop {
        if good(client, thread) == wanted {
            return since.elapsed();
        }
        assert!(since.elapsed() < AT_ONCE, "{what}: not within {AT_ONCE:?}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The record's write lock, held from outside as a long write would hold
/// it: every write the hub makes, the runner's among them, waits until it
/// is let go. Reads go on.
struct RecordHeld {
    db: rusqlite::Connection,
    since: std::time::Instant,
}

impl RecordHeld {
    fn take(hub: &HubProcess) -> RecordHeld {
        let db = rusqlite::Connection::open(hub.data.join("record.db")).unwrap();
        db.busy_timeout(Duration::from_secs(10)).unwrap();
        db.execute_batch("BEGIN IMMEDIATE").unwrap();
        RecordHeld { db, since: std::time::Instant::now() }
    }

    /// Lets it go, having held it no longer than the hub's writer waits.
    fn release(self) {
        let held = self.since.elapsed();
        self.db.execute_batch("ROLLBACK").unwrap();
        assert!(held < HELD_MOST, "the record was held {held:?}: the hub's writes may have given up");
    }
}

/// P1 (HTTP 401 `turn_closed` on a wake): a node's state was taken into its thread's
/// seat only by the runner, behind whatever it awaited of `record.db`, so a
/// wake its node resumed was refused for seconds. Now it is taken as it is
/// read: with the runner stalled on the record, a wake opens the seat at
/// once, and a warm-then-running burst said meanwhile is not undone when
/// the runner, let go, takes the older frames late.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_nodes_state_opens_its_seat_while_the_runner_waits_on_the_record() {
    let mut w = world("seat-hol").await;
    let (woken, woken_id) = created(&mut w.client, json!({ "title": "Woken", "harness": "a-harness" }));
    let (staller, staller_id) = created(&mut w.client, json!({ "title": "Stalls the runner", "harness": "a-harness" }));
    one_turn(&mut w, &woken, &woken_id, 1).await;
    one_turn(&mut w, &staller, &staller_id, 1).await;
    live_is(&mut w.client, &woken, "warm", "the runner took the woken thread's idle state");
    live_is(&mut w.client, &staller, "warm", "the runner took the staller's idle state");
    // What the runner writes of those states, written.
    std::thread::sleep(Duration::from_millis(500));

    // The runner takes a state whose background work it must tell the
    // record of (a node from before `holds_background`: asleep holds none),
    // and waits on the record held.
    let held = RecordHeld::take(&w.hub);
    w.node.send(&said(&staller_id, LiveState::Asleep, false)).await;
    live_is(&mut w.client, &staller, "asleep", "the runner took the staller's state, and now waits on the record");

    // A wake: served at once, the runner still stalled.
    w.node.send(&said(&woken_id, LiveState::Running, false)).await;
    let took = token_at_once(&mut w.client, &woken, true, "the wake is served while the runner waits");
    eprintln!("the wake was served in {took:?} with the runner stalled");
    assert_eq!(live(&mut w.client, &woken), "warm", "the runner has not taken the wake: it is still stalled");

    // A burst: idle, then woken again.
    w.node.send(&said(&woken_id, LiveState::Warm, false)).await;
    token_at_once(&mut w.client, &woken, false, "idle: closed at once");
    w.node.send(&said(&woken_id, LiveState::Running, false)).await;
    token_at_once(&mut w.client, &woken, true, "woken again: served at once");
    assert_eq!(live(&mut w.client, &woken), "warm", "the runner is still stalled");
    // Behind them in the runner's queue: a state of another thread, seen
    // taken only once every frame before it was.
    w.node.send(&said(&staller_id, LiveState::Warm, false)).await;
    std::thread::sleep(Duration::from_millis(100));
    held.release();

    // The runner takes the burst late: the seat stays open throughout.
    wait("the runner drained its queue", WITHIN, || {
        assert!(good(&mut w.client, &woken), "a late frame of the burst closed the seat");
        (live(&mut w.client, &staller) == "warm").then_some(())
    });
    assert_eq!(live(&mut w.client, &woken), "running", "the runner took the burst's last frame");
    token_stays(&mut w.client, &woken, true, "the runner caught up: still served");
    w.node.close().await;
}

/// A node that comes back says what it holds straight away, before the
/// runner, stalled on the record, hears it is back: that word is kept. Its
/// threads were set waiting on it as it was welcomed, before its frames were
/// read, so the runner, let go, never sets them waiting again: when the
/// reconnection settles, only what it said nothing of is let go.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_word_said_on_coming_back_is_kept_while_the_runner_waits_on_the_record() {
    let (mut w, node_id, key) = world_with_key("seat-hol-back", "600000").await;
    let (working, working_id) = created(&mut w.client, json!({ "title": "Working", "harness": "a-harness" }));
    let (silent, silent_id) = created(&mut w.client, json!({ "title": "Silent", "harness": "a-harness" }));
    let (staller, staller_id) = created(&mut w.client, json!({ "title": "Stalls the runner", "harness": "a-harness" }));
    one_turn(&mut w, &working, &working_id, 1).await;
    one_turn(&mut w, &silent, &silent_id, 1).await;
    one_turn(&mut w, &staller, &staller_id, 1).await;
    w.node.send(&said(&working_id, LiveState::Warm, true)).await;
    w.node.send(&said(&silent_id, LiveState::Warm, true)).await;
    token_is(&mut w.client, &working, true, "background work: served");
    token_is(&mut w.client, &silent, true, "background work: served");
    live_is(&mut w.client, &staller, "warm", "the runner took the staller's idle state");
    std::thread::sleep(Duration::from_millis(500));

    let held = RecordHeld::take(&w.hub);
    w.node.send(&said(&staller_id, LiveState::Asleep, false)).await;
    live_is(&mut w.client, &staller, "asleep", "the runner took the staller's state, and now waits on the record");

    // The link drops and comes back; the node says at once that one thread
    // still holds work, and nothing of the other.
    let World { node, .. } = w;
    node.close().await;
    let (mut node, _) = StandIn::welcomed(&w.hub.address(), &node_id, &key).await;
    node.send(&said(&working_id, LiveState::Warm, true)).await;
    std::thread::sleep(Duration::from_millis(200));
    assert!(good(&mut w.client, &working), "said again: served");
    assert!(good(&mut w.client, &silent), "waiting on its word: still served");
    assert_eq!(live(&mut w.client, &staller), "asleep", "the runner is still stalled");
    held.release();

    // The runner hears the node is back and, a little after, lets go of
    // what it said nothing of: the one it spoke for stays served throughout.
    wait("the reconnection settled", WITHIN, || {
        assert!(good(&mut w.client, &working), "the word said on coming back was lost");
        (!good(&mut w.client, &silent)).then_some(())
    });
    token_stays(&mut w.client, &working, true, "said again to hold work: served after it settled");
    node.close().await;
}

/// The record's turn of the thread, sent and begun on the node at `seq`.
async fn begun_turn(w: &mut World, thread: &str, id: &ThreadId, seq: u64) {
    w.client.done("thread.send", json!({ "thread": thread, "text": "Work on it" }));
    let turn = turn_for(&mut w.node, id).await;
    w.node.applied(&turn.id).await;
    begins(w, id, seq).await;
}

/// The node ends the thread's turn at `seq`, as `outcome`, and the record has it.
async fn node_ends(w: &mut World, thread: &str, id: &ThreadId, seq: u64, outcome: TurnOutcome) {
    w.node.send(&NodeFrame::Entry(mark_piece(id, seq, ended(outcome)))).await;
    w.node.until("the end, acknowledged", |frame| acked(frame, id, seq)).await;
    wait("the turn, over in the record", WITHIN, || (w.client.thread(thread).0["state"] != "running").then_some(()));
}

/// B50 R8: the member stops a turn its node is running. While the record's
/// turn lasts it is served as the record's; what the node says it still
/// runs meanwhile opens nothing once the record ends it, and only its word
/// that it runs none (here: warm, its agents at work) serves it again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_member_stop_of_a_running_turn_opens_nothing_its_node_says_it_runs() {
    let mut w = world("seat-member-stop").await;
    let (thread, id) = created(&mut w.client, json!({ "title": "Stopped", "harness": "a-harness" }));
    begun_turn(&mut w, &thread, &id, 1).await;
    w.node.send(&said(&id, LiveState::Running, true)).await;
    token_is(&mut w.client, &thread, true, "running: served");

    w.client.done("thread.interrupt", json!({ "thread": thread }));
    stopped(&mut w.node, &id).await;
    // Its node, slow to stop, says again it runs the turn: latched.
    w.node.send(&said(&id, LiveState::Running, true)).await;
    node_ends(&mut w, &thread, &id, 2, TurnOutcome::Interrupted).await;
    // The seat closes a moment after the record ends the turn, as the runner
    // takes that up. What the node said would keep it open for good, had it
    // counted: only the node's next word lets go of it.
    token_is(&mut w.client, &thread, false, "stopped: closed");
    token_stays(&mut w.client, &thread, false, "stopped: what its node said it ran opens nothing");

    // The stopped turn's own end let go of the latch (it re-marks nothing,
    // so the token stays closed until the node says again): a wake its
    // node runs next, with no word between that it runs none, is served.
    w.node.send(&said(&id, LiveState::Running, false)).await;
    token_is(&mut w.client, &thread, true, "the stopped turn over: the wake its node runs next is served");

    // It says it runs none, and holds its agents: served.
    w.node.send(&said(&id, LiveState::Warm, true)).await;
    token_is(&mut w.client, &thread, true, "its background agents are served after the stop");
    w.node.send(&said(&id, LiveState::Warm, false)).await;
    token_is(&mut w.client, &thread, false, "idle: closed");
    w.node.close().await;
}

/// B50 R2: the member's stop reaches the hub after the node already said
/// its turn is over and its background agents work on: nothing is latched,
/// so those agents stay served once the record ends the turn, and the wake
/// they bring is served too.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_racing_the_nodes_own_end_keeps_its_background_work_served() {
    let mut w = world("seat-stop-race").await;
    let (thread, id) = created(&mut w.client, json!({ "title": "Raced", "harness": "a-harness" }));
    begun_turn(&mut w, &thread, &id, 1).await;
    // The node's turn is over; its agents work on in the background. Its
    // word is in before the member's stop is (taken as it is read, so in
    // once the runner has it too).
    w.node.send(&said(&id, LiveState::Warm, true)).await;
    live_is(&mut w.client, &thread, "warm", "the node's word, taken");
    w.client.done("thread.interrupt", json!({ "thread": thread }));
    stopped(&mut w.node, &id).await;
    node_ends(&mut w, &thread, &id, 2, TurnOutcome::Interrupted).await;
    token_stays(&mut w.client, &thread, true, "a stop that raced its end closes none of its background agents");

    // The agents report back: the wake they bring is served.
    w.node.send(&said(&id, LiveState::Running, false)).await;
    token_stays(&mut w.client, &thread, true, "the wake after a raced stop is served");
    w.node.send(&said(&id, LiveState::Warm, false)).await;
    token_is(&mut w.client, &thread, false, "idle: closed");
    w.node.close().await;
}

/// B50 R2/R8: a turn the record ends as over (its node took the message
/// and never began it) while the node says it runs none and holds
/// background agents: nothing is latched, so they stay served, and a wake
/// it runs next is served.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_over_end_of_a_turn_its_node_runs_none_of_latches_nothing() {
    let (mut w, _, _) = world_with("seat-over", "120000", &[("PILL_HUB_GHOST_TURN_MS", "1000")]).await;
    let (thread, id) = created(&mut w.client, json!({ "title": "Over", "harness": "a-harness" }));
    one_turn(&mut w, &thread, &id, 1).await;
    w.node.send(&said(&id, LiveState::Warm, true)).await;
    token_is(&mut w.client, &thread, true, "background agents: served");

    // A message its node takes and never begins: ended as over.
    w.client.done("thread.send", json!({ "thread": thread, "text": "Lost on the way" }));
    let turn = turn_for(&mut w.node, &id).await;
    w.node.applied(&turn.id).await;
    let over = stopped(&mut w.node, &id).await;
    assert!(over.contains(":over:"), "{over}");
    w.node.applied(&over).await;
    wait("the turn, over in the record", WITHIN, || (w.client.thread(&thread).0["state"] != "running").then_some(()));
    token_stays(&mut w.client, &thread, true, "an over end closes none of the background agents its node holds");
    w.node.send(&said(&id, LiveState::Running, false)).await;
    token_stays(&mut w.client, &thread, true, "the wake after it is served");
    w.node.close().await;
}

/// A stand-in chat model that judges every turn it is asked of stuck, for
/// the hub's decisions (`PILL_HUB_DECIDE_CHAT`).
fn a_model_that_judges_stuck() -> String {
    use std::io::{BufRead, Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a port for the stand-in model");
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            std::thread::spawn(move || {
                let Ok(read) = stream.try_clone() else { return };
                let mut reader = std::io::BufReader::new(read);
                let mut length = 0usize;
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 {
                        return;
                    }
                    let line = line.trim_end();
                    if line.is_empty() {
                        break;
                    }
                    if let Some((name, value)) = line.split_once(':') {
                        if name.trim().eq_ignore_ascii_case("content-length") {
                            length = value.trim().parse().unwrap_or(0);
                        }
                    }
                }
                let mut body = vec![0u8; length];
                let _ = reader.read_exact(&mut body);
                let answer = json!({ "choices": [{ "message": { "role": "assistant", "content": "{\"stuck\": 1.0}" } }] }).to_string();
                let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}", answer.len());
            });
        }
    });
    json!({ "base_url": format!("http://{addr}/v1"), "model": "judges-stuck", "key_ref": "the-chat-key" }).to_string()
}

/// B50 R8: a turn the hub cuts as stuck, its node still saying it runs it:
/// what the node says it runs opens nothing once the record ended it, until
/// that turn's own (cut) end comes, or the node says it runs none. The cut
/// end is told nobody as an end, yet lets go of the latch (Review 1 P2-1).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_cut_as_stuck_opens_nothing_its_node_says_it_runs() {
    let judge = a_model_that_judges_stuck();
    let (mut w, _, _) = world_with("seat-stuck", "120000", &[("PILL_HUB_TICK_MS", "100"), ("PILL_HUB_PROGRESS_MS", "100"), ("PILL_HUB_DECIDE_CHAT", &judge)]).await;
    w.client.get("secret", json!({ "name": "the-chat-key", "value": "a key for the stand-in model" }));
    let (thread, id) = created(&mut w.client, json!({ "title": "Goes quiet", "harness": "a-harness" }));
    begun_turn(&mut w, &thread, &id, 1).await;
    w.node.send(&NodeFrame::Entry(text_piece(&id, 2, 1, false, "Starting the build.\n"))).await;
    wait("the turn's progress, in the record", WITHIN, || {
        w.client.events().iter().any(|e| e["kind"] == "thread.progress" && e["row"]["id"] == thread.as_str() && e["detail"]["last_seq"] == 2).then_some(())
    });
    w.node.send(&said(&id, LiveState::Running, true)).await;
    token_is(&mut w.client, &thread, true, "running: served");

    // Quiet: nudged. Quiet again: judged stuck, cut, and its node told to stop.
    let quiet = NodeFrame::Quiet(QuietFrame { thread: id.clone(), since: now_ms(), quiet_ms: 600_000, last_seq: 2 });
    w.node.send(&quiet).await;
    w.node.until("the nudge", |frame| matches!(frame, HubFrame::Steer(_)).then_some(())).await;
    w.node.send(&quiet).await;
    let cut = stopped(&mut w.node, &id).await;
    assert!(cut.contains(":stuck:"), "{cut}");
    w.node.applied(&cut).await;
    wait("the stuck turn, ended in the record", WITHIN, || (w.client.thread(&thread).0["state"] != "running").then_some(()));
    // A moment after the record ends it, as the runner takes that up.
    token_is(&mut w.client, &thread, false, "cut as stuck: closed");

    // Its node, hung, says again it runs the turn: nothing opens.
    w.node.send(&said(&id, LiveState::Running, true)).await;
    token_stays(&mut w.client, &thread, false, "a turn cut as stuck is never served for what its node still runs");

    // The stuck turn's own end comes, past the cut: the record keeps it as
    // it ended it, and the latch is let go of. Settled, so the runner has
    // taken the end before the node says again (its word is taken as it is
    // read).
    w.node.send(&NodeFrame::Entry(mark_piece(&id, 3, ended(TurnOutcome::Interrupted)))).await;
    w.node.until("the end, acknowledged", |frame| acked(frame, &id, 3)).await;
    w.client.get("settle", json!({}));
    // A wake its node runs next, with no word between that it runs none:
    // served.
    w.node.send(&said(&id, LiveState::Running, false)).await;
    token_is(&mut w.client, &thread, true, "the stuck turn's own end lifted the latch: the next wake is served");
    // It runs none, and holds its agents: served; idle: closed.
    w.node.send(&said(&id, LiveState::Warm, true)).await;
    token_stays(&mut w.client, &thread, true, "the stuck turn over: its background agents are served");
    w.node.send(&said(&id, LiveState::Warm, false)).await;
    token_is(&mut w.client, &thread, false, "idle: closed");
    w.node.close().await;
}
