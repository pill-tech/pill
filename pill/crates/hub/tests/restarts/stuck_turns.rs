//! A thread never stays running for good once its node has nothing running
//! for it (B40), with a stand-in node:
//!
//! - one board watch that fires twice hands its thread two messages under
//!   ids of their own, and both turns run to their end (a node does a frame
//!   id once: a second wake under the first one's id was taken and never
//!   run, and the thread stayed "thinking");
//! - a turn whose message the node took and never began is ended after the
//!   hub's wait, and what is queued behind it runs;
//! - a stop of such a turn ends it at once, though its node has nothing to
//!   stop;
//! - a hub that restarts finds such a turn, whose node's last end was
//!   already told for an earlier turn, and ends it all the same;
//! - and neither watch ends a turn its node is still busy with: one it says
//!   is running, sends pieces of, has begun, or is away with, nor one whose
//!   pieces the hub does not hold yet;
//! - a watch a hub restart cut short goes on from what is left of its wait,
//!   never a whole one anew, so a turn already overdue frees its place's
//!   room moments after its node is back;
//! - and a turn the hub cut when its node came back without it, whose
//!   carry-on a restart lost before it was handed, is ended after a short
//!   grace rather than holding its place's room for good;
//! - and a node already gone when the hub restarts, and never back, has its
//!   running turn let go once it has been away as long as it may, its
//!   place's room freed; one back in time keeps its turn.
//!
//! Run with `cargo test -p pill-hub --test restarts stuck_turns::`.

use crate::common;

use std::time::Duration;

use common::*;
use pill_proto::wire::{HubFrame, LiveState, NodeFrame, StartTurn, StateFrame, ToolCallFrame, ToolResult, TurnEnd, TurnMark, TurnOutcome};
use pill_proto::ThreadId;
use serde_json::{json, Value};

const WITHIN: Duration = Duration::from_secs(20);

fn call(call: &str, thread: &ThreadId, tool: &str, arguments: Value) -> NodeFrame {
    NodeFrame::ToolCall(ToolCallFrame { call: call.into(), thread: thread.clone(), tool: tool.into(), arguments, at: now_ms() })
}

/// The next turn the hub hands `thread`.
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

/// Sends a tool call and reads on until both its result and the turn it
/// wakes in `woken` have come, in whatever order.
async fn call_and_wake(node: &mut StandIn, frame: NodeFrame, call_id: &str, woken: &ThreadId) -> (ToolResult, StartTurn) {
    node.send(&frame).await;
    let mut result: Option<ToolResult> = None;
    let mut turn: Option<StartTurn> = None;
    while result.is_none() || turn.is_none() {
        let frame = node.next(WITHIN).await.expect("a frame in time");
        match frame {
            HubFrame::ToolResult(r) if r.call == call_id => result = Some(r),
            HubFrame::StartTurn(t) if &t.thread == woken => turn = Some(t),
            HubFrame::CreateThread(create) => node.applied(&create.id).await,
            HubFrame::Settings(settings) => node.applied(&settings.id).await,
            HubFrame::Tools(tools) => node.applied(&tools.id).await,
            _ => {}
        }
    }
    (result.unwrap(), turn.unwrap())
}

async fn tool(node: &mut StandIn, frame: NodeFrame, call_id: &str) -> ToolResult {
    node.send(&frame).await;
    node.until("the tool's result", |frame| match frame {
        HubFrame::ToolResult(r) if r.call == call_id => Some(r.clone()),
        _ => None,
    })
    .await
}

/// Runs a turn the node was handed to its end: started at `seq`, ended at
/// `seq + 1`.
async fn run(node: &mut StandIn, thread: &ThreadId, turn: &StartTurn, seq: u64) {
    node.applied(&turn.id).await;
    node.send(&NodeFrame::Entry(mark_piece(thread, seq, started()))).await;
    node.send(&NodeFrame::Entry(mark_piece(thread, seq + 1, ended(TurnOutcome::Completed)))).await;
    node.until("the end, acknowledged", |frame| acked(frame, thread, seq + 1)).await;
}

fn not_running(client: &mut Client, thread: &str) -> Value {
    wait(&format!("thread {thread} no longer running"), WITHIN, || {
        let (row, _) = client.thread(thread);
        (row["state"] != "running").then_some(row)
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_watch_firing_twice_runs_two_turns_under_ids_of_their_own() {
    let scratch = Scratch::new("stuck-watch");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_GATHER_MS", "50")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let project = client.created("project.create", json!({ "name": "Spring launch" }));
    let lead = client.created("thread.create", json!({ "title": "Lead", "project": project, "harness": "a-harness" }));
    let chatty = client.created("thread.create", json!({ "title": "Chatty", "project": project, "harness": "a-harness" }));
    let (lid, cid) = (thread_id(&lead), thread_id(&chatty));

    // The lead watches dev/.
    client.done("thread.send", json!({ "thread": lead, "text": "Watch dev" }));
    let first = turn_for(&mut node, &lid).await;
    node.applied(&first.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&lid, 1, started()))).await;
    let watched = tool(&mut node, call("w1", &lid, "board_watch", json!({ "scope": "dev/" })), "w1").await;
    assert_eq!(watched.error, None, "{watched:?}");
    node.send(&NodeFrame::Entry(mark_piece(&lid, 2, ended(TurnOutcome::Completed)))).await;
    node.until("the end, acknowledged", |frame| acked(frame, &lid, 2)).await;
    not_running(&mut client, &lead);

    // Chatty's turn posts twice, a while apart.
    client.done("thread.send", json!({ "thread": chatty, "text": "Post twice" }));
    let posting = turn_for(&mut node, &cid).await;
    node.applied(&posting.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&cid, 1, started()))).await;

    let (posted, woke1) = call_and_wake(&mut node, call("p1", &cid, "board_post", json!({ "channel": "dev/hub", "body": "first" })), "p1", &lid).await;
    assert_eq!(posted.error, None, "{posted:?}");
    assert!(woke1.message.id.starts_with("board:"), "{}", woke1.message.id);
    // The frame names the turn as well as the message.
    assert!(woke1.id.starts_with(&format!("turn:{lid}:trn_")), "{}", woke1.id);
    assert!(woke1.id.ends_with(&woke1.message.id), "{}", woke1.id);
    run(&mut node, &lid, &woke1, 3).await;
    not_running(&mut client, &lead);

    let (posted, woke2) = call_and_wake(&mut node, call("p2", &cid, "board_post", json!({ "channel": "dev/hub", "body": "second" })), "p2", &lid).await;
    assert_eq!(posted.error, None, "{posted:?}");
    assert_ne!(woke2.message.id, woke1.message.id, "a second wake under the first one's id");
    assert_ne!(woke2.id, woke1.id, "a frame the node has done already");
    run(&mut node, &lid, &woke2, 5).await;
    let row = not_running(&mut client, &lead);
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
    assert!(row["queued"].as_array().is_none_or(|q| q.is_empty()), "{row}");
    let events = client.events();
    assert_eq!(events_of(&events, "thread.turn_started", &lead).len(), events_of(&events, "thread.turn_ended", &lead).len());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_its_node_took_and_never_began_is_ended_and_the_queue_goes_on() {
    let scratch = Scratch::new("stuck-ghost");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_GHOST_TURN_MS", "1000")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let thread = client.created("thread.create", json!({ "title": "Count the files", "harness": "a-harness" }));
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Count the files" }));
    let ghost = turn_for(&mut node, &tid).await;
    // Taken, as a node that had done the frame before answers, and nothing
    // more ever comes of it.
    node.applied(&ghost.id).await;
    client.done("thread.send", json!({ "thread": thread, "text": "And the folders" }));

    // The hub ends it: its node is told the turn is over before the
    // message behind it is handed over.
    let over = tokio::time::timeout(
        WITHIN,
        node.until("the turn, over", |frame| match frame {
            HubFrame::Interrupt(order) if order.thread == tid => Some(order.id.clone()),
            HubFrame::StartTurn(turn) if turn.thread == tid => panic!("the next turn came before the node was told: {}", turn.id),
            _ => None,
        }),
    )
    .await
    .expect("the stop in time");
    assert!(over.starts_with(&format!("interrupt:{tid}:over:trn_")), "{over}");
    node.applied(&over).await;
    let next = turn_for(&mut node, &tid).await;
    assert_eq!(next.message.text, "And the folders");
    let events = client.events();
    let ends = events_of(&events, "thread.turn_ended", &thread);
    assert_eq!(ends.len(), 1, "{ends:?}");
    assert!(
        events.iter().any(|e| e["kind"] == "notice.posted" && e.to_string().contains(thread.as_str())),
        "the member is told the turn never started"
    );
    // Never begun on its node, it is said so still (#26999): the turn
    // ends as one that never started, under its own notice.
    assert_eq!(never_began(&mut client, &thread), 1, "a message its node never began is still said to have never started");
    assert!(ends[0].to_string().contains("never started"), "{:?}", ends[0]);
    run(&mut node, &tid, &next, 1).await;
    let row = not_running(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_ends_a_turn_its_node_has_nothing_running_for() {
    let scratch = Scratch::new("stuck-stop");
    // The hub's own wait is far off: the stop alone must end it.
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_GHOST_TURN_MS", "600000")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let thread = client.created("thread.create", json!({ "title": "Count the files", "harness": "a-harness" }));
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Count the files" }));
    let ghost = turn_for(&mut node, &tid).await;
    node.applied(&ghost.id).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(client.thread(&thread).0["state"], "running");

    client.done("thread.interrupt", json!({ "thread": thread }));
    // The node carries the stop out: it had no turn to stop.
    let stop = tokio::time::timeout(
        WITHIN,
        node.until("the stop", |frame| match frame {
            HubFrame::Interrupt(order) if order.thread == tid => Some(order.id.clone()),
            _ => None,
        }),
    )
    .await
    .expect("the stop in time");
    node.applied(&stop).await;
    let row = not_running(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "interrupted", "{row}");

    // The thread takes the next message.
    client.done("thread.send", json!({ "thread": thread, "text": "Are you there" }));
    let next = turn_for(&mut node, &tid).await;
    run(&mut node, &tid, &next, 1).await;
    assert_eq!(not_running(&mut client, &thread)["last_turn"]["how"], "completed");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hub_that_restarts_ends_a_turn_whose_last_end_was_an_earlier_turns() {
    let scratch = Scratch::new("stuck-restart");
    let mut hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_GHOST_TURN_MS", "4000")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let thread = client.created("thread.create", json!({ "title": "Count the files", "harness": "a-harness" }));
    let tid = thread_id(&thread);

    // A first turn runs and ends at piece 2: the record is told.
    client.done("thread.send", json!({ "thread": thread, "text": "Count the files" }));
    let first = turn_for(&mut node, &tid).await;
    run(&mut node, &tid, &first, 1).await;
    not_running(&mut client, &thread);

    // The second is taken and never begins; the hub stops before its wait
    // is out.
    client.done("thread.send", json!({ "thread": thread, "text": "And the folders" }));
    let ghost = turn_for(&mut node, &tid).await;
    node.applied(&ghost.id).await;
    wait("the message, taken", WITHIN, || {
        let (row, _) = client.thread(&thread);
        row["queued"].as_array().is_none_or(|q| q.is_empty()).then_some(())
    });
    hub.kill();
    node.close().await;
    hub.start_again();
    let mut client = hub.client();
    let (_node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    // Still running after the restart: the node's last end (piece 2) was
    // the first turn's, told before.
    assert_eq!(client.thread(&thread).0["state"], "running");
    let row = not_running(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "failed", "{row}");
    assert!(row["last_turn"]["reason"].as_str().is_some_and(|why| why.contains("never started")), "{row}");
}

/// A hub whose ghost watch waits `ghost_ms`, a stand-in node, and a thread
/// whose first turn's message the node has taken and not begun.
struct Taken {
    _scratch: Scratch,
    hub: HubProcess,
    client: Client,
    node: StandIn,
    node_id: String,
    key: String,
    thread: String,
    tid: ThreadId,
}

async fn taken(name: &str, ghost_ms: &str) -> Taken {
    let scratch = Scratch::new(name);
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_GHOST_TURN_MS", ghost_ms)]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let thread = client.created("thread.create", json!({ "title": "Count the files", "harness": "a-harness" }));
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Count the files" }));
    let turn = turn_for(&mut node, &tid).await;
    node.applied(&turn.id).await;
    Taken { _scratch: scratch, hub, client, node, node_id, key, thread, tid }
}

fn state(thread: &ThreadId, state: LiveState, last_seq: u64) -> NodeFrame {
    NodeFrame::State(StateFrame { thread: thread.clone(), state, at: now_ms(), last_seq, holds_work: false, holds_background: false })
}

fn stopped() -> TurnMark {
    TurnMark::Ended { outcome: TurnOutcome::Interrupted, error: None, how: Some(TurnEnd::Stopped), grant: None, prompt_persisted: false, turn_id: None }
}

/// Still running, and no turn of it ended.
fn still_running(client: &mut Client, thread: &str) {
    let (row, _) = client.thread(thread);
    assert_eq!(row["state"], "running", "{row}");
    assert!(events_of(&client.events(), "thread.turn_ended", thread).is_empty(), "a turn was ended");
}

/// Ends the turn as the node would, from piece `seq`, and waits for the
/// record to have it.
async fn ends_well(node: &mut StandIn, client: &mut Client, thread: &str, tid: &ThreadId, seq: u64) {
    node.send(&NodeFrame::Entry(mark_piece(tid, seq, started()))).await;
    node.send(&NodeFrame::Entry(mark_piece(tid, seq + 1, ended(TurnOutcome::Completed)))).await;
    let row = not_running(client, thread);
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
}

async fn the_stop(node: &mut StandIn, tid: &ThreadId) -> String {
    node.until("the stop", |frame| match frame {
        HubFrame::Interrupt(order) if &order.thread == tid => Some(order.id.clone()),
        _ => None,
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_ghost_watch_spares_a_turn_its_node_says_is_running() {
    let Taken { _scratch, hub: _hub, mut client, mut node, thread, tid, .. } = taken("ghost-running", "800").await;
    node.send(&state(&tid, LiveState::Running, 0)).await;
    tokio::time::sleep(Duration::from_millis(2_500)).await;
    still_running(&mut client, &thread);
    ends_well(&mut node, &mut client, &thread, &tid, 1).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_ghost_watch_spares_a_turn_its_node_sends_pieces_of() {
    let Taken { _scratch, hub: _hub, mut client, mut node, thread, tid, .. } = taken("ghost-pieces", "2000").await;
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    node.send(&NodeFrame::Entry(text_piece(&tid, 1, 1, true, "thinking it over"))).await;
    // Past the first look: something came since the message was taken.
    tokio::time::sleep(Duration::from_millis(1_800)).await;
    still_running(&mut client, &thread);
    ends_well(&mut node, &mut client, &thread, &tid, 2).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_ghost_watch_spares_a_turn_whose_node_is_away() {
    let Taken { _scratch, hub, mut client, node, node_id, key, thread, tid } = taken("ghost-away", "3000").await;
    // Away for longer than the watch waits.
    node.close().await;
    tokio::time::sleep(Duration::from_millis(3_500)).await;
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    still_running(&mut client, &thread);
    ends_well(&mut node, &mut client, &thread, &tid, 1).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_ghost_watch_waits_for_every_piece_its_node_has_written() {
    let Taken { _scratch, hub: _hub, mut client, mut node, thread, tid, .. } = taken("ghost-behind", "800").await;
    // The node has written five pieces the hub has not had yet.
    node.send(&state(&tid, LiveState::Warm, 5)).await;
    tokio::time::sleep(Duration::from_millis(2_500)).await;
    still_running(&mut client, &thread);
    // They come: the turn began and ended among them.
    for seq in 1..=3 {
        node.send(&NodeFrame::Entry(text_piece(&tid, seq, seq, false, "earlier"))).await;
    }
    ends_well(&mut node, &mut client, &thread, &tid, 4).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_leaves_alone_a_turn_its_node_began_until_its_own_end() {
    let Taken { _scratch, hub: _hub, mut client, mut node, thread, tid, .. } = taken("stop-begun", "600000").await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 1, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, &tid, 1)).await;
    client.done("thread.interrupt", json!({ "thread": thread }));
    let stop = the_stop(&mut node, &tid).await;
    node.applied(&stop).await;
    tokio::time::sleep(Duration::from_millis(4_500)).await;
    still_running(&mut client, &thread);
    // Its own end, as the node says it.
    node.send(&NodeFrame::Entry(mark_piece(&tid, 2, stopped()))).await;
    let row = not_running(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "interrupted", "{row}");
    assert_eq!(events_of(&client.events(), "thread.turn_ended", &thread).len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_waits_for_a_node_that_went_away_and_ends_the_turn_once_it_is_back() {
    let Taken { _scratch, hub, mut client, mut node, node_id, key, thread, tid } = taken("stop-away", "600000").await;
    client.done("thread.interrupt", json!({ "thread": thread }));
    let stop = the_stop(&mut node, &tid).await;
    // Carried out, and the line drops before anything else of it comes.
    node.applied(&stop).await;
    node.close().await;
    tokio::time::sleep(Duration::from_millis(4_500)).await;
    still_running(&mut client, &thread);
    let (_node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let row = not_running(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "interrupted", "{row}");
}

/// A turn the record holds running whose node, connected, shows nothing of
/// it, and whose message the hub has no word of handing over (a zombie:
/// here the hub's word of it is lost across a restart), is found by the
/// hub's own sweep while the node stays connected. It is ended with a
/// reason that says what happened, and the thread takes its next message.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_running_turn_its_connected_node_shows_nothing_of_is_ended() {
    let scratch = Scratch::new("stuck-stale");
    let mut hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_GHOST_TURN_MS", "1500")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let thread = client.created("thread.create", json!({ "title": "Count the files", "harness": "a-harness" }));
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Count the files" }));
    let turn = turn_for(&mut node, &tid).await;
    node.applied(&turn.id).await;
    wait("the message, taken", WITHIN, || {
        let (row, _) = client.thread(&thread);
        row["queued"].as_array().is_none_or(|q| q.is_empty()).then_some(())
    });
    // The hub goes down and its word of the message it handed is lost.
    hub.kill();
    node.close().await;
    let db = rusqlite::Connection::open(hub.data.join("transcripts.db")).unwrap();
    let lost = db.execute("UPDATE thread SET sent = '' WHERE thread = ?1", [tid.as_str()]).unwrap();
    assert_eq!(lost, 1, "the hub's word of the message it handed is gone");
    drop(db);
    hub.start_again();
    let mut client = hub.client();
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    assert_eq!(client.thread(&thread).0["state"], "running");

    let row = not_running(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "failed", "{row}");
    assert!(row["last_turn"]["reason"].as_str().is_some_and(|why| why.contains("no running turn")), "{row}");
    // The member is told what happened, a moment after the end.
    wait("the notice", WITHIN, || {
        client
            .events()
            .iter()
            .any(|e| e["kind"] == "notice.posted" && e["detail"]["key"].as_str().is_some_and(|k| k.starts_with("stale-running:")))
            .then_some(())
    });

    // The thread takes the next message.
    client.done("thread.send", json!({ "thread": thread, "text": "Count them again" }));
    let next = turn_for(&mut node, &tid).await;
    run(&mut node, &tid, &next, 1).await;
    assert_eq!(not_running(&mut client, &thread)["last_turn"]["how"], "completed");
}

/// A hub with one place that runs one turn at a time, whose ghost watch
/// waits `ghost_ms`, and a stand-in node paired to it.
struct OneRoom {
    _scratch: Scratch,
    hub: HubProcess,
    client: Client,
    node: StandIn,
    node_id: String,
    key: String,
}

async fn one_room(name: &str, ghost_ms: &str) -> OneRoom {
    let scratch = Scratch::new(name);
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_GHOST_TURN_MS", ghost_ms), ("PILL_HUB_GATHER_MS", "50"), ("PILL_HUB_NO_NODE_MS", "600000"), ("PILL_HUB_NODE_AWAY_MS", "600000")]);
    let mut client = hub.client();
    client.harness("a-harness");
    client.done("place.add", json!({ "name": "the laptop", "where": "away", "at_once": 1, "when_full": { "then": "queue" } }));
    let (node_id, key) = hub.pair("the laptop");
    let (node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    OneRoom { _scratch: scratch, hub, client, node, node_id, key }
}

/// Waits for `thread` to leave running, and says how long that took.
fn ended_within(client: &mut Client, thread: &str, within: Duration) -> (Value, Duration) {
    let since = std::time::Instant::now();
    let row = wait(&format!("thread {thread} no longer running"), within, || {
        let (row, _) = client.thread(thread);
        (row["state"] != "running").then_some(row)
    });
    (row, since.elapsed())
}

/// A turn whose message its node took and never began, its watch already
/// past the ghost-turn wait when the hub restarts, is ended a short grace
/// after its node is back, not a whole wait later (each restart used to
/// start it over, and the place's one room stayed taken). The thread that
/// waited for that room runs next.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_overdue_watch_cut_short_by_a_restart_frees_its_room_at_once() {
    let ghost = Duration::from_millis(4_000);
    let OneRoom { _scratch, mut hub, mut client, mut node, node_id, key } = one_room("stuck-overdue-restart", "4000").await;
    let first = client.created("thread.create", json!({ "title": "Count the files", "harness": "a-harness" }));
    let second = client.created("thread.create", json!({ "title": "Count the folders", "harness": "a-harness" }));
    let (fid, sid) = (thread_id(&first), thread_id(&second));
    client.done("thread.send", json!({ "thread": first, "text": "Count the files" }));
    let ghost_turn = turn_for(&mut node, &fid).await;
    node.applied(&ghost_turn.id).await;
    wait("the message, taken", WITHIN, || {
        let (row, _) = client.thread(&first);
        row["queued"].as_array().is_none_or(|q| q.is_empty()).then_some(())
    });
    // The second waits for the place's one room.
    client.done("thread.send", json!({ "thread": second, "text": "Count the folders" }));
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_ne!(client.thread(&second).0["state"], "running", "the place runs one turn at a time");

    // The hub is down for longer than the whole wait.
    hub.kill();
    node.close().await;
    tokio::time::sleep(ghost + Duration::from_millis(500)).await;
    hub.start_again();
    let mut client = hub.client();
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let (row, took) = ended_within(&mut client, &first, WITHIN);
    assert!(took < Duration::from_millis(2_000), "ended {took:?} after its node was back, not a short grace (the whole wait is {ghost:?})");
    assert_eq!(row["last_turn"]["how"], "failed", "{row}");
    assert!(row["last_turn"]["reason"].as_str().is_some_and(|why| why.contains("never started")), "{row}");

    // Its room is free: the second thread runs.
    let next = turn_for(&mut node, &sid).await;
    assert_eq!(next.message.text, "Count the folders");
    run(&mut node, &sid, &next, 1).await;
    assert_eq!(not_running(&mut client, &second)["last_turn"]["how"], "completed");
}

/// A node already gone when the hub restarts, and never back, has its
/// running turn let go once it has been away as long as it may, as a node
/// that goes while the hub runs has: none of the ghost watches looks at a
/// turn whose node is not connected, so it used to hold its place's one
/// room for good. The thread that waited for that room is let in.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_node_gone_across_a_restart_and_never_back_frees_its_room() {
    let scratch = Scratch::new("stuck-away-restart");
    let mut hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_GHOST_TURN_MS", "600000"), ("PILL_HUB_GATHER_MS", "50"), ("PILL_HUB_NO_NODE_MS", "600000"), ("PILL_HUB_NODE_AWAY_MS", "3000")]);
    let mut client = hub.client();
    client.harness("a-harness");
    client.done("place.add", json!({ "name": "the laptop", "where": "away", "at_once": 1, "when_full": { "then": "queue" } }));
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let first = client.created("thread.create", json!({ "title": "Count the files", "harness": "a-harness" }));
    let second = client.created("thread.create", json!({ "title": "Count the folders", "harness": "a-harness" }));
    let fid = thread_id(&first);
    client.done("thread.send", json!({ "thread": first, "text": "Count the files" }));
    let turn = turn_for(&mut node, &fid).await;
    node.applied(&turn.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&fid, 1, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, &fid, 1)).await;
    // The second waits for the place's one room.
    client.done("thread.send", json!({ "thread": second, "text": "Count the folders" }));
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_ne!(client.thread(&second).0["state"], "running", "the place runs one turn at a time");

    // The hub restarts; the node is gone, and never comes back.
    hub.kill();
    node.close().await;
    hub.start_again();
    let restarted = std::time::Instant::now();
    let mut client = hub.client();
    assert_eq!(client.thread(&first).0["state"], "running", "a node only just found gone has ended nothing");
    let (row, _) = ended_within(&mut client, &first, WITHIN);
    assert!(restarted.elapsed() >= Duration::from_millis(1_500), "let go once away as long as it may, not at once: {:?}", restarted.elapsed());
    assert_eq!(row["last_turn"]["how"], "interrupted", "{row}");
    assert!(row["last_turn"]["reason"].as_str().is_some_and(|why| why.contains("could not be reached")), "{row}");

    // Its room is free: the second thread is let in, to wait for a node.
    wait("the second thread, let in", WITHIN, || (client.thread(&second).0["state"] == "running").then_some(()));
}

/// A node gone across a restart that is back within its away wait, its
/// turn still live, keeps that turn: the check set as the hub started finds
/// it back and does nothing, the turn runs on past the wait, and it ends as
/// its node says.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_node_back_in_time_after_a_restart_keeps_its_running_turn() {
    let away = Duration::from_millis(3_000);
    let scratch = Scratch::new("stuck-away-restart-back");
    let mut hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_GHOST_TURN_MS", "600000"), ("PILL_HUB_GATHER_MS", "50"), ("PILL_HUB_NO_NODE_MS", "600000"), ("PILL_HUB_NODE_AWAY_MS", "3000")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let thread = client.created("thread.create", json!({ "title": "Count the files", "harness": "a-harness" }));
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Count the files" }));
    let turn = turn_for(&mut node, &tid).await;
    node.applied(&turn.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 1, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, &tid, 1)).await;

    // The hub restarts; the node is back at once, its turn live there.
    hub.kill();
    node.close().await;
    hub.start_again();
    let mut client = hub.client();
    let (mut node, _) = StandIn::welcomed_live(&hub.address(), &node_id, &key, std::slice::from_ref(&tid)).await;
    tokio::time::sleep(away + Duration::from_millis(1_500)).await;
    still_running(&mut client, &thread);

    // Its own end, as the node says it.
    node.send(&NodeFrame::Entry(mark_piece(&tid, 2, ended(TurnOutcome::Completed)))).await;
    let row = not_running(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
}

/// A turn the hub cut when its node came back without it keeps the thread
/// running for the carry-on that follows. A hub that restarts before that
/// carry-on is handed loses it: the turn is picked up again with a fresh
/// carry-on, the hub's recovery prompt, once its node is back (HC-R2 C6),
/// never left for the whole ghost-turn wait nor ended; it runs to its end,
/// and then the thread that waited for its room runs.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cut_turn_whose_carry_on_a_restart_lost_is_picked_up_again() {
    // A ghost-turn wait far longer than the test.
    let OneRoom { _scratch, mut hub, mut client, mut node, node_id, key } = one_room("stuck-cut-orphan", "20000").await;
    let first = client.created("thread.create", json!({ "title": "Count the files", "harness": "a-harness" }));
    let second = client.created("thread.create", json!({ "title": "Count the folders", "harness": "a-harness" }));
    let (fid, sid) = (thread_id(&first), thread_id(&second));
    client.done("thread.send", json!({ "thread": first, "text": "Count the files" }));
    let turn = turn_for(&mut node, &fid).await;
    node.applied(&turn.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&fid, 1, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, &fid, 1)).await;
    // What the hub keeps as handed for the cut turn: what a crash before
    // the carry-on is kept as handed leaves on disk.
    let db = rusqlite::Connection::open(hub.data.join("transcripts.db")).unwrap();
    let before_cut: String = wait("the message, kept as handed", WITHIN, || {
        let sent: String = db.query_row("SELECT sent FROM thread WHERE thread = ?1", [fid.as_str()], |row| row.get(0)).unwrap();
        (!sent.is_empty()).then_some(sent)
    });
    drop(db);
    client.done("thread.send", json!({ "thread": second, "text": "Count the folders" }));
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_ne!(client.thread(&second).0["state"], "running", "the place runs one turn at a time");

    // Its node comes back without the turn: the hub cuts it, and hands the
    // node the carry-on.
    node.close().await;
    let (mut node, _) = StandIn::welcomed_live(&hub.address(), &node_id, &key, &[]).await;
    let carry_on = turn_for(&mut node, &fid).await;
    assert_ne!(carry_on.id, turn.id, "the carry-on is a turn of its own");
    let db = rusqlite::Connection::open(hub.data.join("transcripts.db")).unwrap();
    wait("the cut, and the carry-on kept as handed", WITHIN, || {
        let (cut, open, sent): (i64, i64, String) =
            db.query_row("SELECT cut_seq, turn_open, sent FROM thread WHERE thread = ?1", [fid.as_str()], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?))).unwrap();
        (cut == 1 && open == 0 && sent != before_cut).then_some(())
    });
    drop(db);

    // The hub goes down before the carry-on is kept as handed: on disk,
    // what it handed last is still the cut turn's message. The thread is
    // running in the record, its last turn cut, and nothing kept to start
    // the next.
    hub.kill();
    node.close().await;
    let db = rusqlite::Connection::open(hub.data.join("transcripts.db")).unwrap();
    let (cut, started_seq, sent): (i64, i64, String) =
        db.query_row("SELECT cut_seq, started_seq, sent FROM thread WHERE thread = ?1", [fid.as_str()], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?))).unwrap();
    assert_eq!((cut, started_seq), (1, 1), "the cut is of the last turn begun");
    assert_ne!(sent, before_cut, "the carry-on was kept as handed");
    let lost = db.execute("UPDATE thread SET sent = ?1 WHERE thread = ?2", [before_cut.as_str(), fid.as_str()]).unwrap();
    assert_eq!(lost, 1, "the hub's word of the carry-on it handed is gone");
    drop(db);
    hub.start_again();
    let mut client = hub.client();
    assert_eq!(client.thread(&first).0["state"], "running");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let pickup = turn_for(&mut node, &fid).await;
    assert!(pickup.message.text.contains("Continue where you left off"), "the recovery prompt: {:?}", pickup.message.text);
    assert_eq!(client.thread(&first).0["state"], "running", "never ended");
    run(&mut node, &fid, &pickup, 2).await;
    assert_eq!(not_running(&mut client, &first)["last_turn"]["how"], "completed");
    assert!(
        !client.events().iter().any(|e| e["kind"] == "notice.posted" && e["detail"]["key"].as_str().is_some_and(|k| k.starts_with(&format!("stale-running:{fid}")))),
        "nobody is told to send their message again"
    );

    // Its room is free: the second thread runs.
    let next = turn_for(&mut node, &sid).await;
    assert_eq!(next.message.text, "Count the folders");
    run(&mut node, &sid, &next, 1).await;
    assert_eq!(not_running(&mut client, &second)["last_turn"]["how"], "completed");
}

fn failed_at_a_limit() -> TurnMark {
    TurnMark::Ended { outcome: TurnOutcome::Failed, error: Some("429 Too Many Requests".into()), how: Some(TurnEnd::Failed), grant: None, prompt_persisted: false, turn_id: None }
}

/// A message its node took and never began, whose node then goes away for
/// longer than the ghost-turn wait: the watch is let go while it is away
/// and armed again once it is back without the turn, which then ends a
/// short grace later and frees its place's one room.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_watch_let_go_while_its_node_was_away_is_armed_again_once_it_is_back() {
    let ghost = Duration::from_millis(4_000);
    let OneRoom { _scratch, hub, mut client, mut node, node_id, key } = one_room("stuck-away-rearm", "4000").await;
    let first = client.created("thread.create", json!({ "title": "Count the files", "harness": "a-harness" }));
    let second = client.created("thread.create", json!({ "title": "Count the folders", "harness": "a-harness" }));
    let (fid, sid) = (thread_id(&first), thread_id(&second));
    client.done("thread.send", json!({ "thread": first, "text": "Count the files" }));
    let ghost_turn = turn_for(&mut node, &fid).await;
    node.applied(&ghost_turn.id).await;
    wait("the message, taken", WITHIN, || {
        let (row, _) = client.thread(&first);
        row["queued"].as_array().is_none_or(|q| q.is_empty()).then_some(())
    });
    client.done("thread.send", json!({ "thread": second, "text": "Count the folders" }));

    // Away past the wait: the watch looks while it is away, and lets go.
    node.close().await;
    tokio::time::sleep(ghost + Duration::from_millis(500)).await;
    still_running(&mut client, &first);
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let (row, took) = ended_within(&mut client, &first, WITHIN);
    assert!(took < Duration::from_millis(2_500), "ended {took:?} after its node was back (the whole wait is {ghost:?})");
    assert_eq!(row["last_turn"]["how"], "failed", "{row}");
    assert!(row["last_turn"]["reason"].as_str().is_some_and(|why| why.contains("never started")), "{row}");

    let next = turn_for(&mut node, &sid).await;
    assert_eq!(next.message.text, "Count the folders");
    run(&mut node, &sid, &next, 1).await;
    assert_eq!(not_running(&mut client, &second)["last_turn"]["how"], "completed");
}

/// The same for a turn run again after a limit: its run again taken by its
/// node and never begun, its node away past the wait. The hub's look at a
/// turn run again once its node is back watches it again too, so it ends
/// rather than hold its place's one room for good.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_run_again_after_a_limit_its_node_took_and_never_began_is_watched_again_once_its_node_is_back() {
    let ghost = Duration::from_millis(4_000);
    let scratch = Scratch::new("stuck-retry-rearm");
    let hub = HubProcess::start(
        &scratch.dir,
        &[
            ("PILL_HUB_GHOST_TURN_MS", "4000"),
            ("PILL_HUB_RETRY_MS", "400"),
            ("PILL_HUB_RETRY_LEAST_MS", "100"),
            ("PILL_HUB_GATHER_MS", "50"),
            ("PILL_HUB_NO_NODE_MS", "600000"),
            ("PILL_HUB_NODE_AWAY_MS", "600000"),
        ],
    );
    let mut client = hub.client();
    client.harness("a-harness");
    client.done("place.add", json!({ "name": "the laptop", "where": "away", "at_once": 1, "when_full": { "then": "queue" } }));
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let first = client.created("thread.create", json!({ "title": "Count the files", "harness": "a-harness" }));
    let second = client.created("thread.create", json!({ "title": "Count the folders", "harness": "a-harness" }));
    let (fid, sid) = (thread_id(&first), thread_id(&second));
    client.done("thread.send", json!({ "thread": first, "text": "Count the files" }));
    let limited = turn_for(&mut node, &fid).await;
    node.applied(&limited.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&fid, 1, started()))).await;
    node.send(&NodeFrame::Entry(mark_piece(&fid, 2, failed_at_a_limit()))).await;
    node.until("the end, acknowledged", |frame| acked(frame, &fid, 2)).await;

    // Run again a moment later: taken by its node, never begun.
    let again = turn_for(&mut node, &fid).await;
    assert_ne!(again.id, limited.id, "a frame of its own");
    node.applied(&again.id).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(client.thread(&first).0["state"], "running");
    client.done("thread.send", json!({ "thread": second, "text": "Count the folders" }));

    // Away past the wait: the watch looks while it is away, and lets go.
    node.close().await;
    tokio::time::sleep(ghost + Duration::from_millis(500)).await;
    assert_eq!(client.thread(&first).0["state"], "running");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let (row, took) = ended_within(&mut client, &first, WITHIN);
    assert!(took < Duration::from_millis(2_500), "ended {took:?} after its node was back (the whole wait is {ghost:?})");
    assert_eq!(row["last_turn"]["how"], "failed", "{row}");
    assert!(row["last_turn"]["reason"].as_str().is_some_and(|why| why.contains("never started")), "{row}");

    let next = turn_for(&mut node, &sid).await;
    assert_eq!(next.message.text, "Count the folders");
    run(&mut node, &sid, &next, 1).await;
    assert_eq!(not_running(&mut client, &second)["last_turn"]["how"], "completed");
}

/// The notices that say a thread's last message never ran (`never-began:`).
fn never_began(client: &mut Client, thread: &str) -> usize {
    client
        .events()
        .iter()
        .filter(|e| e["kind"] == "notice.posted" && e["detail"]["key"].as_str().is_some_and(|key| key.starts_with(&format!("never-began:{thread}"))))
        .count()
}

/// A file a test hook of the hub watches (`PILL_HUB_TEST_*`), there from
/// the start, and its path as the variable gives it.
fn hook(scratch: &Scratch, name: &str) -> (std::path::PathBuf, String) {
    let dir = scratch.dir.join("hooks");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, b"").unwrap();
    let var = path.to_str().expect("a path in words").to_owned();
    (path, var)
}

/// #26999 (a): a turn that began and ran to its end, whose end the record
/// could not take at first, is never taken by the stale sweep for a
/// message its node never began (the message it was handed is still noted
/// as handed): the sweep settles the end its node wrote, as completed,
/// once the record takes it, and nobody is told it never ran.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_that_ran_to_its_end_untold_is_settled_completed_by_the_sweep_never_as_unstarted() {
    let scratch = Scratch::new("stuck-untold-sweep");
    let (refuse, refuse_var) = hook(&scratch, "refuse-turn-end");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_GHOST_TURN_MS", "1000"), ("PILL_HUB_TEST_REFUSE_TURN_END", &refuse_var)]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let thread = client.created("thread.create", json!({ "title": "Count the files", "harness": "a-harness" }));
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Count the files" }));
    let turn = turn_for(&mut node, &tid).await;
    // Taken, begun, and ended well; the record refuses that end for now.
    run(&mut node, &tid, &turn, 1).await;

    // Past the ghost-turn wait twice over, its sweeps every quarter of it:
    // the turn is not ended as one that never began.
    tokio::time::sleep(Duration::from_millis(2_500)).await;
    still_running(&mut client, &thread);
    assert_eq!(never_began(&mut client, &thread), 0);

    // The record takes ends again: the sweep tells the one its node wrote.
    std::fs::remove_file(&refuse).unwrap();
    let row = not_running(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
    assert_eq!(events_of(&client.events(), "thread.turn_ended", &thread).len(), 1);
    assert_eq!(never_began(&mut client, &thread), 0, "nobody is told a turn that ran never started");

    // The thread takes the next message.
    client.done("thread.send", json!({ "thread": thread, "text": "And the folders" }));
    let next = turn_for(&mut node, &tid).await;
    run(&mut node, &tid, &next, 3).await;
    assert_eq!(not_running(&mut client, &thread)["last_turn"]["how"], "completed");
}

/// #26999 (c): its node's word that it took a turn's frame, come again
/// after the turn ran to its end (the record not told of that end yet),
/// arms no ghost watch (`taken`): the message is taken, and the end its
/// node wrote is settled as completed once the record takes it, never
/// ended as one that never started.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_ghost_watch_settles_an_untold_end_completed_never_as_unstarted() {
    let scratch = Scratch::new("stuck-untold-ghost");
    let (refuse, refuse_var) = hook(&scratch, "refuse-turn-end");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_GHOST_TURN_MS", "1500"), ("PILL_HUB_TEST_REFUSE_TURN_END", &refuse_var)]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let thread = client.created("thread.create", json!({ "title": "Count the files", "harness": "a-harness" }));
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Count the files" }));
    let turn = turn_for(&mut node, &tid).await;
    run(&mut node, &tid, &turn, 1).await;
    // Its word that it took the frame, again and late: watched as a
    // message taken, while the sweep leaves a watched thread be.
    node.applied(&turn.id).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    still_running(&mut client, &thread);
    std::fs::remove_file(&refuse).unwrap();

    let row = not_running(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
    assert_eq!(events_of(&client.events(), "thread.turn_ended", &thread).len(), 1);
    assert_eq!(never_began(&mut client, &thread), 0, "nobody is told a turn that ran never started");
    assert!(!hub.log_text().contains("never began a turn for it"), "{}", hub.log_tail());
}

/// #26999 (b): a helper's turn whose end is being probed for its waiting
/// parent (its settlement facts) is left be meanwhile: neither the stale
/// sweep, the ghost watch nor its node's reconcile takes it for a message
/// its node never began, however long the probe runs within its deadline;
/// once probed, it ends as its node said. Its node's word that it took the
/// frame comes before the end (its start never written), so the ghost
/// watch is armed and looks while the probe runs (Review 1 M4).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_whose_end_is_being_probed_is_never_taken_for_one_that_never_began() {
    let scratch = Scratch::new("stuck-probing");
    let (pause, pause_var) = hook(&scratch, "pause-probe");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_GHOST_TURN_MS", "1000"), ("PILL_HUB_TEST_PAUSE_PROBE", &pause_var)]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    // A coordinator, in its turn, starts a worker.
    let starter = client.created("thread.create", json!({ "title": "Coordinator", "harness": "a-harness" }));
    let sid = thread_id(&starter);
    client.done("thread.send", json!({ "thread": starter, "text": "Start a worker." }));
    let first = turn_for(&mut node, &sid).await;
    node.applied(&first.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&sid, 1, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, &sid, 1)).await;
    let result = tool(&mut node, call("c1", &sid, "thread_create", json!({ "title": "Worker", "harness": "a-harness" })), "c1").await;
    assert_eq!(result.error, None, "{result:?}");
    let made: Value = serde_json::from_str(&result.content).expect("a tool answers JSON");
    let worker = made["output"]["row"]["id"].as_str().unwrap_or_else(|| panic!("no worker: {made}")).to_owned();
    let wid = thread_id(&worker);

    // The worker's frame is taken (its ghost watch armed), then its end
    // written: the end is probed, and the probe is held well past the
    // ghost-turn wait (within its deadline).
    client.done("thread.send", json!({ "thread": worker, "text": "Count the files" }));
    let turn = turn_for(&mut node, &wid).await;
    node.applied(&turn.id).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    node.send(&NodeFrame::Entry(mark_piece(&wid, 1, ended(TurnOutcome::Completed)))).await;
    node.until("the end, acknowledged", |frame| acked(frame, &wid, 1)).await;
    tokio::time::sleep(Duration::from_millis(3_000)).await;
    still_running(&mut client, &worker);
    assert_eq!(never_began(&mut client, &worker), 0);
    let let_go = format!("thread {worker}: its turn's end is being probed; its watch is let go");
    assert!(hub.log_text().contains(&let_go), "the ghost watch looked while the probe ran: {}", hub.log_tail());

    // Its node comes back while the probe still runs: its reconcile leaves
    // the worker be.
    node.close().await;
    let (_node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let left = format!("thread {worker}: its turn's end is being probed; the reconcile leaves it be");
    wait("the reconcile to leave the probed turn be", WITHIN, || hub.log_text().contains(&left).then_some(()));
    still_running(&mut client, &worker);

    // The probe is done: the end is told as its node said.
    std::fs::remove_file(&pause).unwrap();
    let row = not_running(&mut client, &worker);
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
    assert_eq!(events_of(&client.events(), "thread.turn_ended", &worker).len(), 1);
    assert_eq!(never_began(&mut client, &worker), 0, "nobody is told a turn that ran never started");
}

/// The notices that say a thread's turn ran here and was ended as its
/// node showed nothing running for it (`stale-running:`).
fn stale_running_notices(client: &mut Client, thread: &str) -> usize {
    client
        .events()
        .iter()
        .filter(|e| e["kind"] == "notice.posted" && e["detail"]["key"].as_str().is_some_and(|key| key.starts_with(&format!("stale-running:{thread}"))))
        .count()
}

/// #26999 (d), end to end (Review 1 P2-1): a turn that began on its node
/// and was closed there with no end (its node away past its time, and the
/// record refusing the end the hub told it then), with a member's message
/// waiting behind it (held back as its node went), is watched as a stale
/// turn once its node is back, nothing else handing that message: it ends
/// as one that ran and dropped, never as one that never started, and the
/// message waiting runs next.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_begun_and_closed_with_no_end_ends_stale_and_the_queue_goes_on() {
    let scratch = Scratch::new("stuck-begun-closed");
    let (refuse, refuse_var) = hook(&scratch, "refuse-turn-end");
    std::fs::write(&refuse, b"interrupted").unwrap();
    let hub = HubProcess::start(
        &scratch.dir,
        &[("PILL_HUB_GHOST_TURN_MS", "1500"), ("PILL_HUB_NODE_AWAY_MS", "800"), ("PILL_HUB_GATHER_MS", "50"), ("PILL_HUB_TEST_REFUSE_TURN_END", &refuse_var)],
    );
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let thread = client.created("thread.create", json!({ "title": "Count the files", "harness": "a-harness" }));
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Count the files" }));
    let turn = turn_for(&mut node, &tid).await;
    // Taken and begun, never ended; a member's next message waits behind it.
    node.applied(&turn.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 1, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, &tid, 1)).await;
    client.done("thread.send", json!({ "thread": thread, "text": "And the folders" }));
    wait("the next message queued", WITHIN, || {
        let (row, _) = client.thread(&thread);
        row["queued"].as_array().is_some_and(|queued| queued.len() == 1).then_some(())
    });

    // Its node goes away past its time: the hub closes the turn there, and
    // the record refuses the end it is told, so the turn runs on in it.
    node.close().await;
    wait("the record to refuse the away turn's end", WITHIN, || hub.log_text().contains(&format!("thread {thread}: the record refused its turn's end")).then_some(()));
    still_running(&mut client, &thread);
    std::fs::remove_file(&refuse).unwrap();

    // Its node is back, and takes and runs whatever it is handed for the
    // message that waited, as a node does (under the stale turn, handed as
    // it came back, or as a turn of its own once that one is ended).
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let deadline = std::time::Instant::now() + WITHIN;
    let mut seen = Vec::new();
    let next = loop {
        match node.next(Duration::from_millis(200)).await {
            Ok(HubFrame::StartTurn(start)) if start.thread == tid => {
                seen.push(format!("{} {:?}", start.id, start.message.text));
                if start.message.text == "And the folders" {
                    break start;
                }
            }
            Ok(_) => {}
            Err(why) => assert!(why == "no frame in time", "{why}"),
        }
        if std::time::Instant::now() >= deadline {
            let (row, _) = client.thread(&thread);
            let events = client.events();
            let ends: Vec<String> = events_of(&events, "thread.turn_ended", &thread).iter().map(|end| end.to_string()).collect();
            panic!("the message that waited was never handed; handed: {seen:?}\nends: {ends:?}\nrow: {row}\n{}", hub.log_text());
        }
    };
    run(&mut node, &tid, &next, 2).await;
    let row = not_running(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "completed", "{row}\nhanded: {seen:?}\n{}", hub.log_text());

    // Nothing of it was ever said to have never started: a turn ended
    // before the message that waited ran was ended as a stale one.
    let events = client.events();
    let ends = events_of(&events, "thread.turn_ended", &thread);
    for end in ends.iter().take(ends.len().saturating_sub(1)) {
        assert!(end.to_string().contains("its node showed no running turn for it"), "ended as stale: {end}");
    }
    assert!(ends.iter().all(|end| !end.to_string().contains("never started")), "{ends:?}");
    let stale = ends.len().saturating_sub(1);
    wait("the member told of each stale end", WITHIN, || (stale_running_notices(&mut client, &thread) == stale).then_some(()));
    assert_eq!(never_began(&mut client, &thread), 0, "nobody is told a turn that began never started");
    assert!(!hub.log_text().contains("never began a turn for it"), "{}", hub.log_tail());
}
