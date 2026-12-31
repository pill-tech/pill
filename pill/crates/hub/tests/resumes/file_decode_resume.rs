//! B96 follow-up 9 (hub): an Antigravity turn that fails on Google refusing
//! a file or image it could not decode (`The provided file is malformed or
//! corrupted and could not be decoded.`, or `Unable to process input: the
//! file or media data is empty, corrupted, or malformed.`, streamed after
//! agy's own `view_file` read a bad thumbnail) runs again at once: the
//! node's engine retired the session on that first refusal and replays the
//! conversation into a fresh one as text alone. It is told what happened
//! and to carry on without that file, a bounded number of times in a row;
//! past them it fails with the provider's words. The same words on any
//! other harness run nothing again.
//!
//! Run with `cargo test -p pill-hub --test resumes file_decode_resume::`.

use crate::common;

use std::time::{Duration, Instant};

use common::*;
use pill_proto::wire::{HubFrame, NodeFrame, StartTurn, TurnEnd, TurnMark, TurnOutcome};
use pill_proto::ThreadId;
use serde_json::json;

const QUICK: Duration = Duration::from_secs(10);
const MOST: usize = pill_hub::runner::MAX_TRANSIENT_RESUMES as usize;
/// Antigravity's end as seen live (thread `thr_01MAA61G7G0Z9Q1KBVQS8T4VA8`).
const DECODE: &str = "Antigravity ended the turn on a provider error: The provided file is malformed or corrupted and could not be decoded.";
/// The same refusal behind agy's internal-error envelope, the other phrasing.
const MEDIA: &str = "Antigravity hit an internal error and ended the turn: Agent execution error: Unable to process input: the file or media data is empty, corrupted, or malformed.";
/// The hub's least wait, long here: a run again that waits it is late.
const LEAST: &[(&str, &str)] = &[("PILL_HUB_RETRY_LEAST_MS", "5000")];
/// Under the hub's least wait: a run again sooner went at once.
const AT_ONCE: Duration = Duration::from_millis(4_000);

fn failed(error: &str) -> TurnMark {
    TurnMark::Ended { outcome: TurnOutcome::Failed, error: Some(error.into()), how: Some(TurnEnd::Failed), grant: None, prompt_persisted: false, turn_id: None }
}

async fn a_turn(node: &mut StandIn) -> StartTurn {
    tokio::time::timeout(
        QUICK,
        node.until("a turn", |frame| match frame {
            HubFrame::StartTurn(turn) => Some(turn.clone()),
            _ => None,
        }),
    )
    .await
    .expect("a turn in time")
}

async fn no_turn(node: &mut StandIn) {
    while let Ok(frame) = node.next(Duration::from_millis(1_000)).await {
        assert!(!matches!(frame, HubFrame::StartTurn(_)), "run again: {frame:?}");
    }
}

/// The node shows a turn from `seq` to `seq + 2` in which its harness wrote
/// words before it ended with `end`.
async fn shown_writing(node: &mut StandIn, thread: &ThreadId, seq: u64, end: TurnMark) {
    node.send(&NodeFrame::Entry(mark_piece(thread, seq, started()))).await;
    node.send(&NodeFrame::Entry(text_piece(thread, seq + 1, 1, false, "Reading the thumbnails"))).await;
    node.send(&NodeFrame::Entry(mark_piece(thread, seq + 2, end))).await;
    node.until("the end, acknowledged", |frame| acked(frame, thread, seq + 2)).await;
}

/// The node shows a turn from `seq` to `seq + 1`, ending with `end`, its
/// harness writing nothing.
async fn shown(node: &mut StandIn, thread: &ThreadId, seq: u64, end: TurnMark) {
    node.send(&NodeFrame::Entry(mark_piece(thread, seq, started()))).await;
    node.send(&NodeFrame::Entry(mark_piece(thread, seq + 1, end))).await;
    node.until("the end, acknowledged", |frame| acked(frame, thread, seq + 1)).await;
}

/// Starts a hub, a stand-in node and a thread on `harness`.
async fn a_thread(scratch: &Scratch, harness: &str) -> (HubProcess, Client, StandIn, String, ThreadId, String, String) {
    let hub = HubProcess::start(&scratch.dir, LEAST);
    let mut client = hub.client();
    client.harness(harness);
    let (node_id, key) = hub.pair("the laptop");
    let (node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let thread = client.created("thread.create", json!({ "title": "Pick a concept", "harness": harness }));
    let tid = thread_id(&thread);
    (hub, client, node, thread, tid, node_id, key)
}

fn at_rest(client: &mut Client, thread: &str) -> serde_json::Value {
    wait("the turn's end", QUICK, || {
        let (row, _) = client.thread(thread);
        (row["state"] != "running").then_some(row)
    })
}

/// The hub's own run-again prompt after a file its provider could not decode.
fn told_of_the_file(turn: &StartTurn) -> bool {
    let text = &turn.message.text;
    text.starts_with("Your last turn failed before it finished:") && text.contains("could not decode a file or image") && text.contains("fresh session")
}

/// An Antigravity turn refused a file it opened runs again at once, told
/// to carry on without that file, on either phrasing; why is said on the
/// turn that was cut; it ends well.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_antigravity_turn_refused_a_file_runs_again_at_once_and_ends_well() {
    let scratch = Scratch::new("file-decode-carry-on");
    let (_hub, mut client, mut node, thread, tid, _, _) = a_thread(&scratch, "antigravity").await;
    client.done("thread.send", json!({ "thread": thread, "text": "Pick the best concept" }));
    let first = a_turn(&mut node).await;
    node.applied(&first.id).await;
    let refused = Instant::now();
    shown_writing(&mut node, &tid, 1, failed(DECODE)).await;
    let again = a_turn(&mut node).await;
    assert!(refused.elapsed() < AT_ONCE, "at once: {:?}", refused.elapsed());
    assert!(told_of_the_file(&again), "{:?}", again.message.text);
    assert_ne!(again.message.id, first.message.id);
    assert_eq!(client.thread(&thread).0["state"], "running");
    let events = client.events();
    let ends = events_of(&events, "thread.turn_ended", &thread);
    assert!(
        ends.iter().any(|end| end.to_string().contains("could not decode a file or image it opened") && end.to_string().contains(&format!("1 of {MOST}"))),
        "why is said: {ends:?}"
    );

    node.applied(&again.id).await;
    let refused = Instant::now();
    shown_writing(&mut node, &tid, 4, failed(MEDIA)).await;
    let second = a_turn(&mut node).await;
    assert!(refused.elapsed() < AT_ONCE, "the second at once too: {:?}", refused.elapsed());
    assert!(told_of_the_file(&second), "{:?}", second.message.text);
    assert!(!second.message.text.contains("\n\n"), "never stacked: {:?}", second.message.text);

    node.applied(&second.id).await;
    shown(&mut node, &tid, 7, ended(TurnOutcome::Completed)).await;
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
    no_turn(&mut node).await;
}

/// Step 4 P2-1: a hub restarted after the turn was cut for a file its
/// provider could not decode, before its run again began, has lost the
/// carry-on it held in memory. The turn is neither ended for the refusal
/// it already ran again from, nor told it hit a passing provider error: it
/// is told again what happened to the file, under the same id and frame.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restart_before_the_run_again_began_is_told_of_the_file_again_and_ends_nothing() {
    let scratch = Scratch::new("file-decode-restart-carry");
    let (mut hub, mut client, mut node, thread, tid, node_id, key) = a_thread(&scratch, "antigravity").await;
    client.done("thread.send", json!({ "thread": thread, "text": "Pick the best concept" }));
    let first = a_turn(&mut node).await;
    node.applied(&first.id).await;
    shown_writing(&mut node, &tid, 1, failed(DECODE)).await;
    // The run again is sent; the node never takes it, and the hub restarts.
    let again = a_turn(&mut node).await;
    assert!(told_of_the_file(&again), "{:?}", again.message.text);
    drop(node);
    hub.stop();
    hub.start_again();
    let mut client2 = hub.client();
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let carried = a_turn(&mut node).await;
    assert!(told_of_the_file(&carried), "told of the file again, never a passing error: {:?}", carried.message.text);
    assert_eq!(carried.message.id, again.message.id, "the carry-on restored under its own id");
    assert_eq!(carried.id, again.id, "the same frame: a node that took it already does it once");
    assert_eq!(client2.thread(&thread).0["state"], "running", "not ended for the refusal it ran again from");
    node.applied(&carried.id).await;
    shown(&mut node, &tid, 4, ended(TurnOutcome::Completed)).await;
    let row = at_rest(&mut client2, &thread);
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
    drop(client);
}

/// Refused every time, it runs again at most [`MOST`] times in a row, each at
/// once, then fails with the provider's words.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn past_its_budget_a_turn_refused_a_file_every_time_fails_with_why() {
    let scratch = Scratch::new("file-decode-budget");
    let (_hub, mut client, mut node, thread, tid, _, _) = a_thread(&scratch, "antigravity").await;
    client.done("thread.send", json!({ "thread": thread, "text": "Pick the best concept" }));
    let mut turn = a_turn(&mut node).await;
    let mut seq = 1;
    for n in 0..MOST {
        node.applied(&turn.id).await;
        let refused = Instant::now();
        shown_writing(&mut node, &tid, seq, failed(DECODE)).await;
        seq += 3;
        turn = a_turn(&mut node).await;
        assert!(refused.elapsed() < AT_ONCE, "run again {} at once: {:?}", n + 1, refused.elapsed());
        assert!(told_of_the_file(&turn), "run again {}: {:?}", n + 1, turn.message.text);
    }
    node.applied(&turn.id).await;
    shown_writing(&mut node, &tid, seq, failed(DECODE)).await;
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "failed", "{row}");
    assert!(row["last_turn"].to_string().contains("could not be decoded"), "the provider's words: {row}");
    no_turn(&mut node).await;
}

/// Refused before its harness wrote anything, it runs again at once with
/// the message it was handed, as it came: its harness never read it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_file_refused_before_its_harness_wrote_runs_again_with_its_own_message() {
    let scratch = Scratch::new("file-decode-own-message");
    let (_hub, mut client, mut node, thread, tid, _, _) = a_thread(&scratch, "antigravity").await;
    client.done("thread.send", json!({ "thread": thread, "text": "Pick the best concept" }));
    let first = a_turn(&mut node).await;
    node.applied(&first.id).await;
    let refused = Instant::now();
    shown(&mut node, &tid, 1, failed(DECODE)).await;
    let again = a_turn(&mut node).await;
    assert!(refused.elapsed() < AT_ONCE, "at once: {:?}", refused.elapsed());
    assert_eq!(again.message.text, "Pick the best concept");
    assert!(again.message.id.starts_with("failed-"), "never joined by what waits: {}", again.message.id);
    node.applied(&again.id).await;
    shown(&mut node, &tid, 3, ended(TurnOutcome::Completed)).await;
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
    no_turn(&mut node).await;
}

/// On any other harness the same words run nothing again: its engine keeps
/// no fresh session for them, so the turn fails with why at once. (Each
/// named harness, Claude Code, Codex and Pi among them, is read so by
/// `a_file_decode_refusal_runs_again_on_antigravity_alone`.)
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn on_another_harness_a_file_refused_is_not_run_again() {
    let harness = "a-harness";
    let scratch = Scratch::new(&format!("file-decode-{harness}"));
    let (_hub, mut client, mut node, thread, tid, _, _) = a_thread(&scratch, harness).await;
    client.done("thread.send", json!({ "thread": thread, "text": "Pick the best concept" }));
    let first = a_turn(&mut node).await;
    node.applied(&first.id).await;
    shown_writing(&mut node, &tid, 1, failed(MEDIA)).await;
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "failed", "{harness}: {row}");
    assert!(row["last_turn"].to_string().contains("corrupted, or malformed"), "{harness}: {row}");
    no_turn(&mut node).await;
}
