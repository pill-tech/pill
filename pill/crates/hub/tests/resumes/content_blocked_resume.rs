//! An Antigravity turn whose reply Google's content safety filters blocked
//! (`The response was blocked by content safety filters.`, streamed as the
//! whole reply) is no finished turn: it runs again once, at once, on a fresh
//! process, told to word its reply differently where it read its message;
//! blocked again it fails with why and how to get past it. A blocked prompt
//! (`…: The prompt is blocked due to safety.`) is not run again, nor is
//! either on any other harness.
//!
//! Run with `cargo test -p pill-hub --test resumes content_blocked_resume::`.

use crate::common;

use std::time::{Duration, Instant};

use common::*;
use pill_proto::wire::{HubFrame, NodeFrame, StartTurn, TurnEnd, TurnMark, TurnOutcome};
use pill_proto::ThreadId;
use serde_json::json;

const QUICK: Duration = Duration::from_secs(10);
/// The runs again in a row a passing fault is given.
const MOST: usize = pill_hub::runner::MAX_TRANSIENT_RESUMES as usize;
/// Antigravity's end as its harness words it, and agy's words as streamed.
const BLOCKED: &str = "content_blocked: Antigravity ended the turn on a provider error: The response was blocked by content safety filters.";
const STREAMED: &str = "The response was blocked by content safety filters.";
/// agy's two-line words for a block, with no reason and for the prompt.
const NO_REASON: &str = "Agent execution error: model output error: response blocked by content safety filters.\nPlease provide a response that complies with content policies, or briefly explain to the user why you cannot help with this request.";
const PROMPT: &str = "Agent execution error: model output error: response blocked by content safety filters: The prompt is blocked due to safety.\nPlease provide a response that complies with content policies, or briefly explain to the user why you cannot help with this request.";
/// A passing fault of the provider's, its headers below its status.
const STREAM_502: &str = "Antigravity ended the turn on a provider error: Agent execution error: iterateResponseStream: invalid stream chunk: HTTP/1.0 502 Bad Gateway\r\nServer: BaseHTTP/0.6 Python/3.14.8\r\nContent-Length: 404";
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

/// The node shows a turn from `seq` to `seq + 2` in which its harness
/// streamed `words` before it ended with `end`.
async fn shown_saying(node: &mut StandIn, thread: &ThreadId, seq: u64, words: &str, end: TurnMark) {
    node.send(&NodeFrame::Entry(mark_piece(thread, seq, started()))).await;
    node.send(&NodeFrame::Entry(text_piece(thread, seq + 1, 1, false, words))).await;
    node.send(&NodeFrame::Entry(mark_piece(thread, seq + 2, end))).await;
    node.until("the end, acknowledged", |frame| acked(frame, thread, seq + 2)).await;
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

/// Told its reply was blocked, never that it hit a passing error.
fn told_of_the_block(turn: &StartTurn) -> bool {
    let text = &turn.message.text;
    text.starts_with("Your last turn failed before it finished:") && text.contains("content safety filters blocked its last reply") && text.contains("word it differently") && !text.contains("passing error")
}

fn block(said: &str) -> TurnMark {
    failed(&format!("content_blocked: Antigravity ended the turn on a provider error: {said}"))
}

fn at_rest(client: &mut Client, thread: &str) -> serde_json::Value {
    wait("the turn's end", QUICK, || {
        let (row, _) = client.thread(thread);
        (row["state"] != "running").then_some(row)
    })
}

/// Blocked with nothing else written, it runs again at once with its own
/// message, and ends well.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_blocked_reply_runs_again_at_once_with_its_own_message_and_ends_well() {
    let scratch = Scratch::new("content-blocked-again");
    let (_hub, mut client, mut node, thread, tid, _, _) = a_thread(&scratch, "antigravity").await;
    client.done("thread.send", json!({ "thread": thread, "text": "Merge the hotkey fix" }));
    let first = a_turn(&mut node).await;
    node.applied(&first.id).await;
    let blocked = Instant::now();
    shown_saying(&mut node, &tid, 1, STREAMED, failed(BLOCKED)).await;
    let again = a_turn(&mut node).await;
    assert!(blocked.elapsed() < AT_ONCE, "at once: {:?}", blocked.elapsed());
    assert_eq!(again.message.text, "Merge the hotkey fix");
    assert_eq!(client.thread(&thread).0["state"], "running");
    node.applied(&again.id).await;
    shown_saying(&mut node, &tid, 4, "Merged.", ended(TurnOutcome::Completed)).await;
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
    no_turn(&mut node).await;
}

/// Blocked again, it fails with its code and how to get past it, and is not
/// run a third time. A later turn has its one run again afresh.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn blocked_again_it_fails_with_why_and_the_next_turn_starts_afresh() {
    let scratch = Scratch::new("content-blocked-twice");
    let (_hub, mut client, mut node, thread, tid, _, _) = a_thread(&scratch, "antigravity").await;
    let mut seq = 1;
    for (n, guidance) in ["This context was rejected upstream", "Repeated rejection on the same context (attempt 2)"].into_iter().enumerate() {
        client.done("thread.send", json!({ "thread": thread, "text": format!("Merge fix {n}") }));
        let first = a_turn(&mut node).await;
        node.applied(&first.id).await;
        shown_saying(&mut node, &tid, seq, "Checking the queue.", failed(BLOCKED)).await;
        let again = a_turn(&mut node).await;
        assert!(told_of_the_block(&again), "told to carry on: {:?}", again.message.text);
        node.applied(&again.id).await;
        shown_saying(&mut node, &tid, seq + 3, "Checking the queue.", failed(BLOCKED)).await;
        seq += 6;
        let row = at_rest(&mut client, &thread);
        assert_eq!(row["last_turn"]["how"], "failed", "{row}");
        let reason = row["last_turn"]["reason"].as_str().unwrap_or_default();
        assert!(reason.starts_with(BLOCKED) && reason.contains(guidance), "{reason}");
        no_turn(&mut node).await;
    }
}

/// A hub restarted before the one run again began sends that same one, and
/// blocked again it fails: the restart gives it no second.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restart_gives_a_blocked_turn_no_second_run_again() {
    let scratch = Scratch::new("content-blocked-restart");
    let (mut hub, mut client, mut node, thread, tid, node_id, key) = a_thread(&scratch, "antigravity").await;
    client.done("thread.send", json!({ "thread": thread, "text": "Merge the hotkey fix" }));
    let first = a_turn(&mut node).await;
    node.applied(&first.id).await;
    shown_saying(&mut node, &tid, 1, "Checking the queue.", failed(BLOCKED)).await;
    // The run again is sent; the node never takes it, and the hub restarts.
    let again = a_turn(&mut node).await;
    drop(node);
    hub.stop();
    hub.start_again();
    let mut client = hub.client();
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let carried = a_turn(&mut node).await;
    assert_eq!(carried.id, again.id, "the same run again, never another");
    assert!(told_of_the_block(&carried), "told of the block again: {:?}", carried.message.text);
    node.applied(&carried.id).await;
    shown_saying(&mut node, &tid, 4, "Checking the queue.", failed(BLOCKED)).await;
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "failed", "{row}");
    no_turn(&mut node).await;
}

/// On any other harness it fails at once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn on_another_harness_a_blocked_reply_is_not_run_again() {
    let scratch = Scratch::new("content-blocked-other");
    let (_hub, mut client, mut node, thread, tid, _, _) = a_thread(&scratch, "a-harness").await;
    client.done("thread.send", json!({ "thread": thread, "text": "Merge the hotkey fix" }));
    let first = a_turn(&mut node).await;
    node.applied(&first.id).await;
    shown_saying(&mut node, &tid, 1, "Checking the queue.", failed(BLOCKED)).await;
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "failed", "{row}");
    no_turn(&mut node).await;
}

/// Blocked in agy's own two lines with no reason, after work of its own, it
/// runs again once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_two_line_block_with_no_reason_runs_again_once() {
    let scratch = Scratch::new("content-blocked-no-reason");
    let (_hub, mut client, mut node, thread, tid, _, _) = a_thread(&scratch, "antigravity").await;
    client.done("thread.send", json!({ "thread": thread, "text": "Merge the hotkey fix" }));
    let first = a_turn(&mut node).await;
    node.applied(&first.id).await;
    shown_saying(&mut node, &tid, 1, "Checking the queue.", block(NO_REASON)).await;
    let again = a_turn(&mut node).await;
    assert!(told_of_the_block(&again), "{:?}", again.message.text);
    node.applied(&again.id).await;
    shown_saying(&mut node, &tid, 4, "Checking the queue.", block(NO_REASON)).await;
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "failed", "{row}");
    no_turn(&mut node).await;
}

/// Its prompt blocked, it fails at once with why and how to get past it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_blocked_prompt_fails_at_once_with_how_to_get_past_it() {
    let scratch = Scratch::new("content-blocked-prompt");
    let (_hub, mut client, mut node, thread, tid, _, _) = a_thread(&scratch, "antigravity").await;
    client.done("thread.send", json!({ "thread": thread, "text": "Merge the hotkey fix" }));
    let first = a_turn(&mut node).await;
    node.applied(&first.id).await;
    shown_saying(&mut node, &tid, 1, "Checking the queue.", block(PROMPT)).await;
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "failed", "{row}");
    let reason = row["last_turn"]["reason"].as_str().unwrap_or_default();
    assert!(reason.starts_with("content_blocked:") && reason.contains("The prompt is blocked due to safety.") && reason.contains("This context was rejected upstream"), "{reason}");
    no_turn(&mut node).await;
}

/// The end of a blocked turn never reaches the runner
/// (`PILL_HUB_TEST_DROP_END_MARKS`), and its node's line drops and comes
/// back: a reconcile reads it first (`settle_untold_end`). A blocked reply
/// runs again once from there, a blocked prompt not at all.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_blocked_end_a_reconcile_reads_first_runs_again_once_and_a_blocked_prompt_does_not() {
    for (said, runs_again) in [(NO_REASON, true), (PROMPT, false)] {
        let scratch = Scratch::new(if runs_again { "content-blocked-untold" } else { "content-blocked-untold-prompt" });
        let dropped = scratch.dir.join("dropped-ends");
        std::fs::create_dir_all(&dropped).unwrap();
        let dropped_env = dropped.display().to_string();
        let hub = HubProcess::start(&scratch.dir, &[LEAST[0], ("PILL_HUB_TEST_DROP_END_MARKS", dropped_env.as_str())]);
        let mut client = hub.client();
        client.harness("antigravity");
        let (node_id, key) = hub.pair("the laptop");
        let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
        let thread = client.created("thread.create", json!({ "title": "Pick a concept", "harness": "antigravity" }));
        let tid = thread_id(&thread);
        client.done("thread.send", json!({ "thread": thread, "text": "Merge the hotkey fix" }));
        let first = a_turn(&mut node).await;
        node.applied(&first.id).await;
        std::fs::write(dropped.join(tid.as_str()), b"").unwrap();
        shown_saying(&mut node, &tid, 1, "Checking the queue.", block(said)).await;
        drop(node);
        let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
        if runs_again {
            let again = a_turn(&mut node).await;
            std::fs::remove_file(dropped.join(tid.as_str())).unwrap();
            assert!(told_of_the_block(&again), "{:?}", again.message.text);
            node.applied(&again.id).await;
            shown_saying(&mut node, &tid, 4, "Checking the queue.", block(said)).await;
        }
        let row = at_rest(&mut client, &thread);
        assert_eq!(row["last_turn"]["how"], "failed", "{row}");
        no_turn(&mut node).await;
    }
}

/// A passing provider fault and a blocked reply share one count of runs
/// again: blocked after a `502`, the turn has had its one and fails; a
/// `502` after a blocked reply's run again has what is left of [`MOST`].
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_passing_fault_and_a_blocked_reply_share_one_count() {
    let scratch = Scratch::new("content-blocked-mixed");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_RETRY_LEAST_MS", "100")]);
    let mut client = hub.client();
    client.harness("antigravity");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let thread = client.created("thread.create", json!({ "title": "Pick a concept", "harness": "antigravity" }));
    let tid = thread_id(&thread);
    let mut seq = 1;
    for (n, ends) in [
        vec![failed(STREAM_502), block(NO_REASON)],
        std::iter::once(block(NO_REASON)).chain((0..MOST).map(|_| failed(STREAM_502))).collect(),
    ]
    .into_iter()
    .enumerate()
    {
        client.done("thread.send", json!({ "thread": thread, "text": format!("Merge fix {n}") }));
        let most = ends.len();
        for (at, end) in ends.into_iter().enumerate() {
            let turn = a_turn(&mut node).await;
            node.applied(&turn.id).await;
            shown_saying(&mut node, &tid, seq, "Checking the queue.", end).await;
            seq += 3;
            assert!(at + 1 == most || client.thread(&thread).0["state"] == "running", "run {at} of {n} runs again");
        }
        let row = at_rest(&mut client, &thread);
        assert_eq!(row["last_turn"]["how"], "failed", "{row}");
        no_turn(&mut node).await;
    }
}
