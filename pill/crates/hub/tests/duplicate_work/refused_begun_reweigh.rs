//! A turn a thread's node began by itself that the record kept out on that
//! node (its place off) while another place had room: the thread waits in
//! the queue, and the hub stops the turn on its node
//! (`interrupt:<thread>:unadmitted:<seq>`). Nothing let it in after: the
//! queue is weighed only on a change of room, and its node's turn ending
//! changes none (#48821 M1). Now, once that turn's end is in, the hub has
//! the record weigh the queue again for it:
//!
//! - while its node still runs the refused turn, it waits, and no turn of
//!   it starts anywhere;
//! - once that turn ends, it is let in at the place with room, with no
//!   other change of room;
//! - with no place that has room, it waits on, and nothing is asked again
//!   and again; a later change of room lets it in as any thread waiting;
//! - its node's word that it rests (warm or asleep), read before its end
//!   or after it, never lets it in before that end is in, nor keeps it out
//!   once it is (the token's latch it lets go of off the wire is not what
//!   says so); with no end to come, that word alone lets it in;
//! - an end followed at once by a newer turn of its node's lets nothing in
//!   while that turn runs: its own end does;
//! - an end (or a word that it rests) read while a piece its node gave is
//!   still missing lets nothing in until that piece is in, and then does,
//!   though the piece is no mark and its node says nothing more, across its
//!   node's going away too; where that piece begins a newer turn, nothing
//!   is let in until that one ends;
//! - its node's word that it runs a newer turn, said once the refused one
//!   ended, keeps everything out though that turn's start is not given yet,
//!   until the node says it rests or that turn ends;
//! - the end of a refused turn the hub cut (its node back without it), which
//!   is told as no end, lets it in the same; so does its node's word that
//!   it rests, with no end to come.
//! - its node's word that the thread's background work is done, on which the
//!   record weighs the queue too, is told the record only once that end is
//!   in, however long it takes, across its node's going away too; or once
//!   the thread waits no more.
//!
//! Run with `cargo test -p pill-hub --test duplicate_work refused_begun_reweigh::`.

use crate::common;

use std::time::Duration;

use common::*;
use pill_proto::wire::{HubFrame, LiveState, NodeFrame, StateFrame, TurnOutcome, HOLDS_BACKGROUND_FEATURE};
use pill_proto::ThreadId;
use serde_json::{json, Value};

const WITHIN: Duration = Duration::from_secs(20);
/// How long the hub is watched for what it must not do.
const QUIET: Duration = Duration::from_millis(1_500);

struct World {
    _scratch: Scratch,
    hub: HubProcess,
    client: Client,
    node: StandIn,
    /// The studio, as it says hello.
    studio: String,
    key: String,
    /// The studio's own place, off: a turn the studio begins is kept out.
    at_studio: String,
    /// A place that names no machine, with room for one.
    spare: String,
}

/// A hub with the studio's own place, turned off, and a spare place for
/// one at once, `spare_on` or off.
async fn world(name: &str, spare_on: bool) -> World {
    let scratch = Scratch::new(name);
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_GATHER_MS", "50"), ("PILL_HUB_NO_NODE_MS", "600000")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (studio, key) = hub.pair("Studio");
    let at_studio = place_of(&mut client, &studio);
    let spare = client.created("place.add", json!({ "name": "Spare room", "where": "away", "at_once": 1, "when_full": { "then": "queue" } }));
    client.done("place.update", json!({ "place": at_studio, "state": "off" }));
    if !spare_on {
        client.done("place.update", json!({ "place": spare, "state": "off" }));
    }
    // As a node of this build: it says itself whether a thread holds
    // background work (none here). Of one from before `holds_background`
    // the hub takes a thread that runs, or is warm, to hold some; its word
    // that it sleeps then ends that work in the record a moment later,
    // which weighs the queue again whatever the refused turn still does:
    // another change of room, not what these tests are about.
    let node = match StandIn::hello_full(&hub.address(), &studio, &key, None, false, &["durable_steer", HOLDS_BACKGROUND_FEATURE]).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    };
    World { _scratch: scratch, hub, client, node, studio, key, at_studio, spare }
}

fn place_of(client: &mut Client, node: &str) -> String {
    let places = client.get("rows", json!({ "kind": "place" }));
    let own: Vec<Value> = places.as_array().unwrap().iter().map(|row| row["row"].clone()).filter(|row| row["node"].as_str() == Some(node)).collect();
    assert_eq!(own.len(), 1, "a place of its own: {places}");
    own[0]["id"].as_str().unwrap().to_owned()
}

fn state_is(client: &mut Client, thread: &str, state: &str) -> Value {
    wait(&format!("thread {thread} {state}"), WITHIN, || {
        let (row, _) = client.thread(thread);
        (row["state"] == state).then_some(row)
    })
}

/// The turns the record started in `thread`, by the place each started at.
fn starts(client: &mut Client, thread: &str) -> Vec<Value> {
    let events = client.events();
    events_of(&events, "thread.turn_started", thread).into_iter().map(|event| event["detail"]["place"].clone()).collect()
}

/// `thread`'s node begins a turn of itself at `seq`, and the hub stops that
/// one there, the record having kept it out. A stop of an earlier turn, sent
/// again meanwhile, is not it.
async fn begins_and_is_stopped(w: &mut World, thread: &ThreadId, seq: u64) {
    let stop = format!("interrupt:{thread}:unadmitted:{seq}");
    w.node.send(&NodeFrame::Entry(mark_piece(thread, seq, started()))).await;
    let stopped = w.node.until("the turn, stopped", |frame| matches!(frame, HubFrame::Interrupt(order) if order.id == stop).then_some(()));
    tokio::time::timeout(WITHIN, stopped).await.unwrap_or_else(|_| panic!("no {stop} in time"));
}

/// For a while the hub starts no turn of `thread`, anywhere, and it waits
/// in the queue throughout.
async fn waits_on(w: &mut World, thread: &str, thread_id: &ThreadId) {
    let until = tokio::time::Instant::now() + QUIET;
    loop {
        let left = until.saturating_duration_since(tokio::time::Instant::now());
        if left.is_zero() {
            break;
        }
        let Ok(frame) = w.node.next(left).await else { break };
        match &frame {
            HubFrame::StartTurn(turn) if &turn.thread == thread_id => panic!("a turn was sent: {}", turn.id),
            HubFrame::CreateThread(create) => w.node.applied(&create.id).await,
            HubFrame::Settings(settings) => w.node.applied(&settings.id).await,
            HubFrame::Tools(tools) => w.node.applied(&tools.id).await,
            _ => {}
        }
    }
    let (row, _) = w.client.thread(thread);
    assert_eq!(row["state"], "queued", "{row}");
    assert_eq!(starts(&mut w.client, thread), Vec::<Value>::new(), "no turn of it started");
}

/// The refused turn's end, from its node, at `seq`.
async fn ends(w: &mut World, thread: &ThreadId, seq: u64) {
    w.node.send(&NodeFrame::Entry(mark_piece(thread, seq, ended(TurnOutcome::Failed)))).await;
    w.node.until("the end, acknowledged", |frame| acked(frame, thread, seq)).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn once_its_node_ends_the_refused_turn_the_thread_is_let_in_where_there_is_room() {
    let mut w = world("reweigh-room", true).await;
    let woken = w.client.created("thread.create", json!({ "title": "Woken", "harness": "a-harness" }));
    let woken_id = thread_id(&woken);

    // Kept out on the studio, whose place is off, though the spare room has
    // room: it waits, and the studio is told to stop the turn.
    begins_and_is_stopped(&mut w, &woken_id, 1).await;
    state_is(&mut w.client, &woken, "queued");

    // The studio still runs it (its end not in): never let in elsewhere,
    // beside it.
    waits_on(&mut w, &woken, &woken_id).await;

    // Its end is in: the queue is weighed again, with no other change of
    // room, and it is let in at the spare room.
    ends(&mut w, &woken_id, 2).await;
    let started = wait("its turn, let in", WITHIN, || {
        let started = starts(&mut w.client, &woken);
        (!started.is_empty()).then_some(started)
    });
    assert_eq!(started, vec![json!(w.spare)], "at the place with room, never the studio's ({})", w.at_studio);
    w.node.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn with_no_place_that_has_room_the_refused_turns_end_leaves_it_waiting_until_room_comes() {
    let mut w = world("reweigh-no-room", false).await;
    let woken = w.client.created("thread.create", json!({ "title": "Woken", "harness": "a-harness" }));
    let woken_id = thread_id(&woken);
    begins_and_is_stopped(&mut w, &woken_id, 1).await;
    state_is(&mut w.client, &woken, "queued");
    waits_on(&mut w, &woken, &woken_id).await;

    // Its end is in, and no place has room: it waits on, nothing started.
    ends(&mut w, &woken_id, 2).await;
    waits_on(&mut w, &woken, &woken_id).await;
    waits_on(&mut w, &woken, &woken_id).await;

    // Room comes (both places turned on): let in, as any thread waiting in
    // the queue, once. Which place takes it is the queue's to say: with
    // nowhere else to go, it may have waited for the studio's own.
    let (spare, at_studio) = (w.spare.clone(), w.at_studio.clone());
    w.client.done("place.update", json!({ "place": spare, "state": "on" }));
    w.client.done("place.update", json!({ "place": at_studio, "state": "on" }));
    let started = wait("its turn, let in", WITHIN, || {
        let started = starts(&mut w.client, &woken);
        (!started.is_empty()).then_some(started)
    });
    assert_eq!(started.len(), 1, "{started:?}");
    assert!(started[0] == json!(spare) || started[0] == json!(at_studio), "{started:?}");
    w.node.close().await;
}

/// Its node's word of what it runs in `thread`, having given pieces up to
/// `last_seq`.
async fn says(w: &mut World, thread: &ThreadId, state: LiveState, last_seq: u64) {
    w.node.send(&NodeFrame::State(StateFrame { thread: thread.clone(), state, at: now_ms(), last_seq, holds_work: false, holds_background: false })).await;
}

/// A turn of `thread` let in, at the spare room, once only.
async fn let_in_at_the_spare_room(w: &mut World, thread: &str) {
    let started = wait("its turn, let in", WITHIN, || {
        let started = starts(&mut w.client, thread);
        (!started.is_empty()).then_some(started)
    });
    assert_eq!(started, vec![json!(w.spare)], "at the place with room, never the studio's ({})", w.at_studio);
}

/// A thread whose node began a turn of it, saying it runs one as a node
/// does, kept out and stopped: waiting in the queue.
async fn kept_out(w: &mut World) -> (String, ThreadId) {
    let woken = w.client.created("thread.create", json!({ "title": "Woken", "harness": "a-harness" }));
    let woken_id = thread_id(&woken);
    says(w, &woken_id, LiveState::Running, 1).await;
    begins_and_is_stopped(w, &woken_id, 1).await;
    state_is(&mut w.client, &woken, "queued");
    (woken, woken_id)
}

/// Its node says it rests before its end (states go before pieces): the
/// latch is let go of off the wire, yet nothing is let in until the end is
/// in, and then it is.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_word_that_it_rests_read_before_the_refused_turns_end_lets_it_in_once_the_end_is_in() {
    for rest in [LiveState::Warm, LiveState::Asleep] {
        let mut w = world(&format!("reweigh-rest-first-{rest:?}"), true).await;
        let (woken, woken_id) = kept_out(&mut w).await;
        says(&mut w, &woken_id, rest, 2).await;
        waits_on(&mut w, &woken, &woken_id).await;
        ends(&mut w, &woken_id, 2).await;
        let_in_at_the_spare_room(&mut w, &woken).await;
        w.node.close().await;
    }
}

/// Its node says it rests after its end: the end lets it in.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_word_that_it_rests_read_after_the_refused_turns_end_still_lets_it_in() {
    for rest in [LiveState::Warm, LiveState::Asleep] {
        let mut w = world(&format!("reweigh-rest-after-{rest:?}"), true).await;
        let (woken, woken_id) = kept_out(&mut w).await;
        ends(&mut w, &woken_id, 2).await;
        says(&mut w, &woken_id, rest, 2).await;
        let_in_at_the_spare_room(&mut w, &woken).await;
        w.node.close().await;
    }
}

/// No end comes (its mark lost, or never sent once it was stopped): its
/// node's word that it rests, with all it gave written, lets it in.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn with_no_end_to_come_its_nodes_word_that_it_rests_lets_it_in() {
    let mut w = world("reweigh-rest-no-end", true).await;
    let (woken, woken_id) = kept_out(&mut w).await;
    waits_on(&mut w, &woken, &woken_id).await;
    says(&mut w, &woken_id, LiveState::Warm, 1).await;
    let_in_at_the_spare_room(&mut w, &woken).await;
    w.node.close().await;
}

/// Its node ends the refused turn and at once begins another (its word
/// that it runs it first, as a node says its states before its pieces):
/// nothing is let in while that turn runs. The hub keeps it out too, and
/// its end lets the thread in.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_end_followed_at_once_by_a_newer_turn_lets_nothing_in_while_that_turn_runs() {
    let mut w = world("reweigh-back-to-back", true).await;
    let (woken, woken_id) = kept_out(&mut w).await;
    says(&mut w, &woken_id, LiveState::Running, 3).await;
    w.node.send(&NodeFrame::Entry(mark_piece(&woken_id, 2, ended(TurnOutcome::Failed)))).await;
    begins_and_is_stopped(&mut w, &woken_id, 3).await;
    waits_on(&mut w, &woken, &woken_id).await;

    says(&mut w, &woken_id, LiveState::Warm, 4).await;
    ends(&mut w, &woken_id, 4).await;
    let_in_at_the_spare_room(&mut w, &woken).await;
    w.node.close().await;
}

/// A piece that marks no turn (a background agent's last words, say), given
/// after its turn's end.
async fn says_more(w: &mut World, thread: &ThreadId, seq: u64) {
    w.node.send(&NodeFrame::Entry(text_piece(thread, seq, 1, false, "The background agent is done."))).await;
    w.node.until("the piece, acknowledged", |frame| acked(frame, thread, seq)).await;
}

/// The studio goes away, for a while, and comes back saying it runs no turn.
async fn comes_back_running_none(w: World, away: Duration) -> World {
    w.node.close().await;
    tokio::time::sleep(away).await;
    let node = match StandIn::hello_full(&w.hub.address(), &w.studio, &w.key, Some(&[]), false, &["durable_steer", HOLDS_BACKGROUND_FEATURE]).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    };
    World { node, ..w }
}

/// Its node's word that it rests names a piece past the refused turn's end,
/// and that end is in before the piece is: nothing is let in while the piece
/// is missing (it may begin a turn). It comes and marks no turn, and its
/// node says nothing more: the thread is let in all the same.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_end_read_with_a_later_piece_missing_lets_it_in_once_that_piece_is_in() {
    let mut w = world("reweigh-piece-after-end", true).await;
    let (woken, woken_id) = kept_out(&mut w).await;
    says(&mut w, &woken_id, LiveState::Warm, 3).await;
    ends(&mut w, &woken_id, 2).await;
    waits_on(&mut w, &woken, &woken_id).await;
    says_more(&mut w, &woken_id, 3).await;
    let_in_at_the_spare_room(&mut w, &woken).await;
    w.node.close().await;
}

/// The same with no end to come: its node's word that it rests names a
/// piece still missing, which marks no turn once it is in.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn with_no_end_to_come_a_word_that_it_rests_lets_it_in_once_the_piece_it_names_is_in() {
    let mut w = world("reweigh-piece-no-end", true).await;
    let (woken, woken_id) = kept_out(&mut w).await;
    says(&mut w, &woken_id, LiveState::Warm, 2).await;
    waits_on(&mut w, &woken, &woken_id).await;
    says_more(&mut w, &woken_id, 2).await;
    let_in_at_the_spare_room(&mut w, &woken).await;
    w.node.close().await;
}

/// The missing piece begins a newer turn: nothing is let in while that one
/// runs (a look still on its way for the older turn weighs nothing for it,
/// though its node last said it rests), and its end lets the thread in.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_missing_piece_that_begins_a_newer_turn_lets_nothing_in_until_that_turn_ends() {
    let mut w = world("reweigh-piece-begins", true).await;
    let (woken, woken_id) = kept_out(&mut w).await;
    says(&mut w, &woken_id, LiveState::Warm, 3).await;
    ends(&mut w, &woken_id, 2).await;
    waits_on(&mut w, &woken, &woken_id).await;
    begins_and_is_stopped(&mut w, &woken_id, 3).await;
    waits_on(&mut w, &woken, &woken_id).await;
    waits_on(&mut w, &woken, &woken_id).await;

    ends(&mut w, &woken_id, 4).await;
    let_in_at_the_spare_room(&mut w, &woken).await;
    w.node.close().await;
}

/// Its node goes away with that piece still missing, long enough that
/// nothing looks at the thread any more, and comes back: it says its states
/// again before its pieces, as a node does, and the thread is let in once
/// the piece is in.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_node_back_with_the_missing_piece_lets_it_in() {
    let mut w = world("reweigh-piece-node-back", true).await;
    let (woken, woken_id) = kept_out(&mut w).await;
    says(&mut w, &woken_id, LiveState::Warm, 3).await;
    ends(&mut w, &woken_id, 2).await;
    // Longer than a look at it waits: the last one finds its node away.
    let mut w = comes_back_running_none(w, Duration::from_millis(2_500)).await;
    says(&mut w, &woken_id, LiveState::Warm, 3).await;
    waits_on(&mut w, &woken, &woken_id).await;
    says_more(&mut w, &woken_id, 3).await;
    let_in_at_the_spare_room(&mut w, &woken).await;
    w.node.close().await;
}

/// The hub's list of `thread` shows no turn open, and the turn begun at
/// piece `cut` as cut with no end of it in (0: none).
fn shows_cut(w: &World, thread: &ThreadId, cut: i64) {
    let db = rusqlite::Connection::open(w.hub.data.join("transcripts.db")).unwrap();
    wait(&format!("no turn open, cut: {cut}"), WITHIN, || {
        let now: (i64, i64) = db.query_row("SELECT cut_seq, turn_open FROM thread WHERE thread = ?1", [thread.as_str()], |row| Ok((row.get(0)?, row.get(1)?))).unwrap();
        (now == (cut, 0)).then_some(())
    });
}

/// The studio comes back without the refused turn it left open: the hub
/// cuts it, so its end, late, is told to the runner as no end
/// (`Msg::CutEnded`). The thread waits until then, and that end lets it in.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_late_end_of_a_refused_turn_the_hub_cut_lets_it_in() {
    let mut w = world("reweigh-cut-end", true).await;
    let (woken, woken_id) = kept_out(&mut w).await;
    let mut w = comes_back_running_none(w, Duration::ZERO).await;
    shows_cut(&w, &woken_id, 1);
    waits_on(&mut w, &woken, &woken_id).await;

    // No word that it rests: that end alone lets it in.
    ends(&mut w, &woken_id, 2).await;
    shows_cut(&w, &woken_id, 0);
    let_in_at_the_spare_room(&mut w, &woken).await;
    w.node.close().await;
}

/// The same, and no end of it ever comes: its node's word that it rests,
/// with all it gave written, lets the thread in.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_word_that_it_rests_lets_in_a_refused_turn_the_hub_cut_with_no_end_to_come() {
    let mut w = world("reweigh-cut-no-end", true).await;
    let (woken, woken_id) = kept_out(&mut w).await;
    let mut w = comes_back_running_none(w, Duration::ZERO).await;
    shows_cut(&w, &woken_id, 1);
    // Cut, and running there still for all its node said: it waits.
    says(&mut w, &woken_id, LiveState::Running, 1).await;
    waits_on(&mut w, &woken, &woken_id).await;
    says(&mut w, &woken_id, LiveState::Warm, 1).await;
    let_in_at_the_spare_room(&mut w, &woken).await;
    w.node.close().await;
}

/// A background agent's end wakes a newer turn: its node says it runs, past
/// the refused turn's end, and gives that turn's start only with its first
/// output. The agent's last words fill every piece it named, and still
/// nothing is let in beside that turn; its own end lets the thread in.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_newer_turn_whose_start_is_still_to_come_lets_nothing_in_until_it_ends() {
    let mut w = world("reweigh-wake-first", true).await;
    let (woken, woken_id) = kept_out(&mut w).await;
    says(&mut w, &woken_id, LiveState::Running, 3).await;
    ends(&mut w, &woken_id, 2).await;
    says_more(&mut w, &woken_id, 3).await;
    waits_on(&mut w, &woken, &woken_id).await;
    waits_on(&mut w, &woken, &woken_id).await;
    begins_and_is_stopped(&mut w, &woken_id, 4).await;
    waits_on(&mut w, &woken, &woken_id).await;
    ends(&mut w, &woken_id, 5).await;
    let_in_at_the_spare_room(&mut w, &woken).await;
    w.node.close().await;
}

/// The same with its node at rest first, so a look is on its way as the
/// newer turn begins: that look lets nothing in. The turn goes with no start
/// and no end given, and its node's word that it rests lets the thread in,
/// by the end taken before it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_look_on_its_way_as_a_newer_turn_begins_lets_nothing_in_until_its_node_rests() {
    let mut w = world("reweigh-wake-after-rest", true).await;
    let (woken, woken_id) = kept_out(&mut w).await;
    says(&mut w, &woken_id, LiveState::Warm, 3).await;
    ends(&mut w, &woken_id, 2).await;
    // The end is taken with the piece missing, and a look armed: were the
    // piece in as the end is taken, the thread would be let in, rightly.
    waits_on(&mut w, &woken, &woken_id).await;
    says_more(&mut w, &woken_id, 3).await;
    says(&mut w, &woken_id, LiveState::Running, 3).await;
    waits_on(&mut w, &woken, &woken_id).await;
    waits_on(&mut w, &woken, &woken_id).await;
    says(&mut w, &woken_id, LiveState::Warm, 3).await;
    let_in_at_the_spare_room(&mut w, &woken).await;
    w.node.close().await;
}

/// The end taken while its node already says it runs a newer turn is kept:
/// that turn goes with no start and no end given, and its node's word that
/// it rests lets the thread in.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_end_taken_as_a_newer_turn_runs_lets_it_in_once_its_node_rests() {
    let mut w = world("reweigh-wake-no-start", true).await;
    let (woken, woken_id) = kept_out(&mut w).await;
    says(&mut w, &woken_id, LiveState::Running, 3).await;
    ends(&mut w, &woken_id, 2).await;
    says_more(&mut w, &woken_id, 3).await;
    waits_on(&mut w, &woken, &woken_id).await;
    says(&mut w, &woken_id, LiveState::Warm, 3).await;
    let_in_at_the_spare_room(&mut w, &woken).await;
    w.node.close().await;
}

/// The longest a word that the work is done waits for pieces its node gave
/// and the hub does not hold (`HOLD_CLEAR_BEHIND_MAX`), with its grace and
/// its looks: past it, only the refused turn holds that word back.
const PAST_BEHIND_MAX: Duration = Duration::from_millis(6_500);

/// Whether the record holds `thread` as having background work.
fn holds(client: &mut Client, thread: &str) -> bool {
    client.thread(thread).0["holds_work"] == true
}

/// The record told that `thread`'s background work is done, in time.
fn told_done(client: &mut Client, thread: &str) {
    wait("its background work, done", WITHIN, || (!holds(client, thread)).then_some(()));
}

/// A thread kept out ([`kept_out`]) that the record holds as having
/// background work, as its node said.
async fn kept_out_holding_work(w: &mut World) -> (String, ThreadId) {
    let (woken, woken_id) = kept_out(w).await;
    w.node.send(&NodeFrame::State(StateFrame { thread: woken_id.clone(), state: LiveState::Running, at: now_ms(), last_seq: 1, holds_work: false, holds_background: true })).await;
    wait("its background work, held", WITHIN, || holds(&mut w.client, &woken).then_some(()));
    (woken, woken_id)
}

/// For `long` no turn of `thread` starts, it waits in the queue, and the
/// record is not told that its background work is done.
async fn waits_holding_work(w: &mut World, thread: &str, thread_id: &ThreadId, long: Duration) {
    let until = tokio::time::Instant::now() + long;
    while tokio::time::Instant::now() < until {
        waits_on(w, thread, thread_id).await;
        assert!(holds(&mut w.client, thread), "its work is not told done while the refused turn's end is out");
    }
}

/// Its node says its background work is done and that it rests, before the
/// refused turn's end: told of that, the record would weigh the queue. It is
/// not, past the grace and past the longest wait for pieces missing, until
/// that end is in; then the thread is let in and its work told done.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn its_background_work_done_lets_nothing_in_before_the_refused_turns_end() {
    for rest in [LiveState::Warm, LiveState::Asleep] {
        let mut w = world(&format!("reweigh-work-done-{rest:?}"), true).await;
        let (woken, woken_id) = kept_out_holding_work(&mut w).await;
        says(&mut w, &woken_id, rest, 2).await;
        waits_holding_work(&mut w, &woken, &woken_id, PAST_BEHIND_MAX).await;
        ends(&mut w, &woken_id, 2).await;
        let_in_at_the_spare_room(&mut w, &woken).await;
        told_done(&mut w.client, &woken);
        w.node.close().await;
    }
}

/// The same across its node's going away and coming back, that end still to
/// come.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn its_background_work_done_lets_nothing_in_while_its_node_is_away_with_that_end() {
    let mut w = world("reweigh-work-done-away", true).await;
    let (woken, woken_id) = kept_out_holding_work(&mut w).await;
    says(&mut w, &woken_id, LiveState::Warm, 2).await;
    let mut w = comes_back_running_none(w, PAST_BEHIND_MAX).await;
    says(&mut w, &woken_id, LiveState::Warm, 2).await;
    waits_holding_work(&mut w, &woken, &woken_id, QUIET).await;
    ends(&mut w, &woken_id, 2).await;
    let_in_at_the_spare_room(&mut w, &woken).await;
    told_done(&mut w.client, &woken);
    w.node.close().await;
}

/// With no place that has room, the refused turn's end lets nothing in, and
/// its background work is told done all the same.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn with_no_room_its_background_work_is_told_done_once_the_refused_turns_end_is_in() {
    let mut w = world("reweigh-work-done-no-room", false).await;
    let (woken, woken_id) = kept_out_holding_work(&mut w).await;
    says(&mut w, &woken_id, LiveState::Warm, 2).await;
    waits_holding_work(&mut w, &woken, &woken_id, QUIET).await;
    ends(&mut w, &woken_id, 2).await;
    told_done(&mut w.client, &woken);
    waits_on(&mut w, &woken, &woken_id).await;
    w.node.close().await;
}

/// No end to come: its node's word that it rests, its background work done,
/// lets the thread in and has that work told done.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn with_no_end_to_come_its_background_work_done_lets_it_in() {
    let mut w = world("reweigh-work-done-no-end", true).await;
    let (woken, woken_id) = kept_out_holding_work(&mut w).await;
    says(&mut w, &woken_id, LiveState::Warm, 1).await;
    let_in_at_the_spare_room(&mut w, &woken).await;
    told_done(&mut w.client, &woken);
    w.node.close().await;
}

/// Its wait dropped, the thread is let in nowhere, and its background work
/// is told done with the refused turn's end still out: never held for it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn its_background_work_is_told_done_without_that_end_once_it_waits_no_more() {
    let mut w = world("reweigh-work-done-dropped", true).await;
    let (woken, woken_id) = kept_out_holding_work(&mut w).await;
    says(&mut w, &woken_id, LiveState::Warm, 2).await;
    w.client.done("thread.interrupt", json!({ "thread": woken }));
    told_done(&mut w.client, &woken);
    assert_ne!(w.client.thread(&woken).0["state"], "queued");
    assert_eq!(starts(&mut w.client, &woken), Vec::<Value>::new(), "no turn of it started");
    w.node.close().await;
}
