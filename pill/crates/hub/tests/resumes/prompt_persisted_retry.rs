//! A turn whose harness wrote its prompt into its own session before it
//! failed, with nothing else to show (`TurnMark::Ended { prompt_persisted }`):
//! Antigravity appends a `USER_INPUT` step to its transcript as it takes
//! `session/prompt`, then the model fails. That session HAS the message, so
//! every run again in that same session carries on, and the message is
//! never handed to it again nor put back in the queue: each would be one
//! more copy of it there (three identical `<USER_REQUEST>` blocks of one
//! iMessage, `itm_01MABF72RV9270D7B5F4Q2JMF0`). A turn that never said so
//! is run again with its own message, as before.
//!
//! So is a process that wedged on a prompt sent right after a cancel and was
//! retired for it (`post_cancel_stall_error`): picked up as after a crash,
//! told to carry on where the prompt went in, else with its own message.
//! Where its node begins the next turn by itself first (the engine runs a
//! steer it could not deliver), the pickup not handed yet waits for that
//! turn's end: let go once it ran to its end, handed after any other (a turn
//! the engine revived, stopped by the hub itself), and nothing folded into it
//! is lost, a refusal of the record's or a hub restart among it.
//!
//! Run with `cargo test -p pill-hub --test resumes prompt_persisted_retry::`.

use crate::common;

use std::time::Duration;

use common::*;
use pill_proto::transcript::MessageFrom;
use pill_proto::wire::{HubFrame, NodeFrame, StartTurn, TurnEnd, TurnMark, TurnOutcome};
use pill_proto::ThreadId;
use serde_json::json;

const QUICK: Duration = Duration::from_secs(10);
const INVALID: &str = "Request contains an invalid argument.";
const MOST: usize = pill_hub::runner::MAX_TRANSIENT_RESUMES as usize;
/// What Antigravity's ACP adapter ends a turn with when its process wedged
/// on a prompt sent right after a cancel (zeron-harness's
/// `post_cancel_stall_error`).
const STALLED: &str = "Antigravity didn't respond for 1 min after cancelling the earlier turn.";
const PICKUP: &str = pill_hub::config::RECOVERY_PICKUP_PROMPT;
const LEAST: &[(&str, &str)] = &[("PILL_HUB_RETRY_LEAST_MS", "100")];

fn failed(error: &str, prompt_persisted: bool) -> TurnMark {
    TurnMark::Ended { outcome: TurnOutcome::Failed, error: Some(error.into()), how: Some(TurnEnd::Failed), grant: None, prompt_persisted }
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

/// The node shows a turn from `seq` to `seq + 1`, ending with `end`, its
/// harness writing nothing.
async fn shown(node: &mut StandIn, thread: &ThreadId, seq: u64, end: TurnMark) {
    node.send(&NodeFrame::Entry(mark_piece(thread, seq, started()))).await;
    node.send(&NodeFrame::Entry(mark_piece(thread, seq + 1, end))).await;
    node.until("the end, acknowledged", |frame| acked(frame, thread, seq + 1)).await;
}

async fn a_thread(scratch: &Scratch, harness: &str, env: &[(&str, &str)]) -> (HubProcess, Client, StandIn, String, ThreadId) {
    let hub = HubProcess::start(&scratch.dir, env);
    let mut client = hub.client();
    client.harness(harness);
    let (node_id, key) = hub.pair("the laptop");
    let (node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let thread = client.created("thread.create", json!({ "title": "Allow it", "harness": harness }));
    let tid = thread_id(&thread);
    (hub, client, node, thread, tid)
}

fn at_rest(client: &mut Client, thread: &str) -> serde_json::Value {
    wait("the turn's end", QUICK, || {
        let (row, _) = client.thread(thread);
        (row["state"] != "running").then_some(row)
    })
}

fn queued_texts(row: &serde_json::Value) -> Vec<String> {
    row["queued"].as_array().cloned().unwrap_or_default().iter().map(|m| m["text"].as_str().unwrap_or_default().to_owned()).collect()
}

const MESSAGE: &str = "[id: 074FA8DA-1575-4D85-A072-D028D26B74E9] Allow it";

/// (a) A passing provider fault after the prompt was persisted: run again
/// told to carry on, never with the message, and never with a `failed-`
/// copy of it left waiting.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_passing_fault_after_the_prompt_was_persisted_carries_on() {
    let scratch = Scratch::new("persisted-transient");
    let (_hub, mut client, mut node, thread, tid) = a_thread(&scratch, "a-harness", LEAST).await;
    client.done("thread.send", json!({ "thread": thread, "text": MESSAGE }));
    let first = a_turn(&mut node).await;
    assert_eq!(first.message.text, MESSAGE);
    node.applied(&first.id).await;
    shown(&mut node, &tid, 1, failed(INVALID, true)).await;
    let again = a_turn(&mut node).await;
    assert!(again.message.text.contains("passing error") && again.message.text.contains("Carry on"), "{:?}", again.message.text);
    assert!(!again.message.text.contains("074FA8DA"), "never the message again: {:?}", again.message.text);
    assert!(!again.message.id.starts_with("failed-"), "{}", again.message.id);
    assert!(queued_texts(&client.thread(&thread).0).is_empty(), "nothing put back");
    node.applied(&again.id).await;
    shown(&mut node, &tid, 3, ended(TurnOutcome::Completed)).await;
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
    assert!(queued_texts(&row).is_empty(), "{row}");
    no_turn(&mut node).await;
}

/// The same fault with no word that the prompt was persisted: run again
/// with its own message, as before.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_passing_fault_with_the_prompt_not_persisted_runs_again_with_its_message() {
    let scratch = Scratch::new("persisted-not");
    let (_hub, mut client, mut node, thread, tid) = a_thread(&scratch, "a-harness", LEAST).await;
    client.done("thread.send", json!({ "thread": thread, "text": MESSAGE }));
    let first = a_turn(&mut node).await;
    node.applied(&first.id).await;
    shown(&mut node, &tid, 1, failed(INVALID, false)).await;
    let again = a_turn(&mut node).await;
    assert_eq!(again.message.text, MESSAGE);
    assert!(again.message.id.starts_with("failed-"), "{}", again.message.id);
}

/// (e) Past its budget of runs again, each with the prompt persisted: it
/// fails with why, and no `failed-` copy of the message waits.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn past_its_budget_a_persisted_prompt_leaves_nothing_waiting() {
    let scratch = Scratch::new("persisted-budget");
    let (_hub, mut client, mut node, thread, tid) = a_thread(&scratch, "a-harness", LEAST).await;
    client.done("thread.send", json!({ "thread": thread, "text": MESSAGE }));
    let mut turn = a_turn(&mut node).await;
    let mut seq = 1;
    for n in 0..MOST {
        node.applied(&turn.id).await;
        shown(&mut node, &tid, seq, failed(INVALID, true)).await;
        seq += 2;
        turn = a_turn(&mut node).await;
        assert!(!turn.message.text.contains("074FA8DA"), "run again {} carries on: {:?}", n + 1, turn.message.text);
    }
    node.applied(&turn.id).await;
    shown(&mut node, &tid, seq, failed(INVALID, true)).await;
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "failed", "{row}");
    assert!(queued_texts(&row).is_empty(), "no copy waits: {row}");
    no_turn(&mut node).await;
}

/// (e) Failed for good on an error no run again gets past, its prompt
/// persisted: nothing is put back at the head of the queue; with it not
/// persisted, its message waits there as before.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn failed_for_good_after_the_prompt_was_persisted_puts_nothing_back() {
    let key = "API key not valid. Please pass a valid API key. (INVALID_ARGUMENT)";
    let scratch = Scratch::new("persisted-for-good");
    let (_hub, mut client, mut node, thread, tid) = a_thread(&scratch, "a-harness", LEAST).await;
    client.done("thread.send", json!({ "thread": thread, "text": MESSAGE }));
    let first = a_turn(&mut node).await;
    node.applied(&first.id).await;
    shown(&mut node, &tid, 1, failed(key, true)).await;
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "failed", "{row}");
    assert!(queued_texts(&row).is_empty(), "nothing put back: {row}");
    no_turn(&mut node).await;

    let scratch = Scratch::new("persisted-for-good-not");
    let (_hub, mut client, mut node, thread, tid) = a_thread(&scratch, "a-harness", LEAST).await;
    client.done("thread.send", json!({ "thread": thread, "text": MESSAGE }));
    let first = a_turn(&mut node).await;
    node.applied(&first.id).await;
    shown(&mut node, &tid, 1, failed(key, false)).await;
    let row = at_rest(&mut client, &thread);
    assert_eq!(queued_texts(&row), [MESSAGE], "kept, as before: {row}");
    assert!(row["queued"][0]["id"].as_str().unwrap_or_default().starts_with("failed-"), "{row}");
}

/// (e) A PDF pill-router refused (`itm_01MARZHD775YD7NRXZNXRJRSDW`), its
/// prompt in Claude Code's session: nothing is put back, so the member's next
/// message is the next turn, alone, and the PDF's never runs a second time
/// ahead of it. In both refusals' words, as Claude Code prints them.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refused_file_already_in_the_session_never_runs_again_ahead_of_the_next_message() {
    for (name, refused) in [
        ("persisted-media-off", "API Error: 400 model claude-media-5 has no target switched on that can take pdf input: one that can is disabled or paused by a $0 spend cap"),
        ("persisted-media-unsupported", "API Error: 400 model claude-media-5 cannot take pdf input on this route"),
    ] {
        let scratch = Scratch::new(name);
        let (_hub, mut client, mut node, thread, tid) = a_thread(&scratch, "claude-code", LEAST).await;
        client.done("thread.send", json!({ "thread": thread, "text": MESSAGE }));
        let first = a_turn(&mut node).await;
        node.applied(&first.id).await;
        shown(&mut node, &tid, 1, failed(refused, true)).await;
        let row = at_rest(&mut client, &thread);
        assert_eq!(row["last_turn"]["how"], "failed", "{row}");
        assert_eq!(row["last_turn"]["reason"], refused, "{row}");
        assert!(queued_texts(&row).is_empty(), "nothing put back: {row}");
        no_turn(&mut node).await;

        client.done("thread.send", json!({ "thread": thread, "text": "What was the phrase?" }));
        let next = a_turn(&mut node).await;
        assert_eq!(next.message.text, "What was the phrase?", "{name}");
        node.applied(&next.id).await;
        shown(&mut node, &tid, 3, ended(TurnOutcome::Completed)).await;
        let row = at_rest(&mut client, &thread);
        assert_eq!(row["last_turn"]["how"], "completed", "{row}");
        assert!(queued_texts(&row).is_empty(), "{row}");
        no_turn(&mut node).await;
    }
}

/// (b) Held at a limit after the prompt was persisted: its run again is
/// told to carry on (`retry_text`), never handed the message again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_held_turn_whose_prompt_was_persisted_runs_again_told_to_carry_on() {
    let scratch = Scratch::new("persisted-held");
    let (_hub, mut client, mut node, thread, tid) = a_thread(&scratch, "a-harness", &[("PILL_HUB_RETRY_MS", "400")]).await;
    client.done("thread.send", json!({ "thread": thread, "text": MESSAGE }));
    let first = a_turn(&mut node).await;
    node.applied(&first.id).await;
    shown(&mut node, &tid, 1, failed("429 Too Many Requests: rate limit reached. Retry-After: 1", true)).await;
    assert_eq!(client.thread(&thread).0["state"], "running", "held");
    let again = a_turn(&mut node).await;
    assert!(again.message.text.contains("usage or rate limit") && again.message.text.contains("Carry on"), "{:?}", again.message.text);
    assert!(!again.message.text.contains("074FA8DA"), "{:?}", again.message.text);
    node.applied(&again.id).await;
    shown(&mut node, &tid, 3, ended(TurnOutcome::Completed)).await;
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
    assert!(queued_texts(&row).is_empty(), "{row}");
}

/// (c) Refused a sign-in after the prompt was persisted: run once more told
/// to carry on, never with the message.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refused_sign_in_after_the_prompt_was_persisted_carries_on() {
    let scratch = Scratch::new("persisted-signin");
    let (_hub, mut client, mut node, thread, tid) = a_thread(&scratch, "a-harness", &[]).await;
    client.done("thread.send", json!({ "thread": thread, "text": MESSAGE }));
    let first = a_turn(&mut node).await;
    node.applied(&first.id).await;
    shown(&mut node, &tid, 1, failed("The Claude API returned an error (401): invalid x-api-key", true)).await;
    let again = a_turn(&mut node).await;
    assert!(again.message.text.contains("refused a sign-in") && again.message.text.contains("Carry on"), "{:?}", again.message.text);
    assert!(!again.message.id.starts_with("failed-"), "{}", again.message.id);
    assert!(queued_texts(&client.thread(&thread).0).is_empty());
}

/// (d) An Antigravity file its provider could not decode, after the prompt
/// was persisted: run again told to carry on without that file.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_file_refused_after_the_prompt_was_persisted_carries_on_without_it() {
    let decode = "Antigravity ended the turn on a provider error: The provided file is malformed or corrupted and could not be decoded.";
    let scratch = Scratch::new("persisted-file-decode");
    let (_hub, mut client, mut node, thread, tid) = a_thread(&scratch, "antigravity", &[("PILL_HUB_RETRY_LEAST_MS", "5000")]).await;
    client.done("thread.send", json!({ "thread": thread, "text": MESSAGE }));
    let first = a_turn(&mut node).await;
    node.applied(&first.id).await;
    shown(&mut node, &tid, 1, failed(decode, true)).await;
    let again = a_turn(&mut node).await;
    let text = &again.message.text;
    assert!(text.starts_with("Your last turn failed before it finished:") && text.contains("could not decode a file or image"), "{text:?}");
    assert!(!text.contains("074FA8DA"), "{text:?}");
    assert!(queued_texts(&client.thread(&thread).0).is_empty());
}

/// A held turn's run again (its own message, sent once more) writes the
/// prompt, then stops at the limit again; that end never reaches the
/// runner (`PILL_HUB_TEST_DROP_END_MARKS`), and the node's line drops and
/// comes back, so a reconcile reads it first (`settle_untold_end`). Its
/// session has the message: the next run again is told to carry on, never
/// handed the message a third time.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_untold_end_with_the_prompt_persisted_carries_on_after_a_reconcile() {
    let scratch = Scratch::new("persisted-untold");
    let dropped = scratch.dir.join("dropped-ends");
    std::fs::create_dir_all(&dropped).unwrap();
    let dropped_env = dropped.display().to_string();
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_RETRY_MS", "400"), ("PILL_HUB_TEST_DROP_END_MARKS", dropped_env.as_str())]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let thread = client.created("thread.create", json!({ "title": "Allow it", "harness": "a-harness" }));
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": MESSAGE }));
    let first = a_turn(&mut node).await;
    node.applied(&first.id).await;
    // Stopped at a limit before the prompt went in: held, and run again
    // with its own message.
    shown(&mut node, &tid, 1, failed("429 Too Many Requests: rate limit reached. Retry-After: 1", false)).await;
    let second = a_turn(&mut node).await;
    assert_eq!(second.message.text, MESSAGE, "run again with its own message: it never went in");
    node.applied(&second.id).await;
    // This time the prompt went in, then the limit again: its end is kept
    // from the runner, and a reconcile reads it first.
    std::fs::write(dropped.join(tid.as_str()), b"").unwrap();
    shown(&mut node, &tid, 3, failed("429 Too Many Requests: rate limit reached. Retry-After: 1", true)).await;
    drop(node);
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let third = a_turn(&mut node).await;
    let _ = std::fs::remove_file(dropped.join(tid.as_str()));
    assert!(third.message.text.contains("usage or rate limit") && third.message.text.contains("Carry on"), "{:?}", third.message.text);
    assert!(!third.message.text.contains("074FA8DA"), "never the message a third time: {:?}", third.message.text);
    assert!(queued_texts(&client.thread(&thread).0).is_empty(), "nothing put back");
}

/// No turn is handed to `node` for `quiet`, whatever else it is sent.
async fn no_turn_within(node: &mut StandIn, quiet: Duration) {
    let until = tokio::time::Instant::now() + quiet;
    while let Some(left) = until.checked_duration_since(tokio::time::Instant::now()) {
        match node.next(left).await {
            Ok(frame) => assert!(!matches!(frame, HubFrame::StartTurn(_)), "handed: {frame:?}"),
            Err(why) => assert_eq!(why, "no frame in time"),
        }
    }
}

/// The node shows a turn from `seq` that writes words of its harness's own,
/// then ends with `end`, at `seq + 2`.
async fn shown_writing(node: &mut StandIn, thread: &ThreadId, seq: u64, end: TurnMark) {
    node.send(&NodeFrame::Entry(mark_piece(thread, seq, started()))).await;
    node.send(&NodeFrame::Entry(text_piece(thread, seq + 1, seq + 1, false, "Working on it"))).await;
    node.send(&NodeFrame::Entry(mark_piece(thread, seq + 2, end))).await;
    node.until("the end, acknowledged", |frame| acked(frame, thread, seq + 2)).await;
}

/// The turn the record runs once the one it ran, `before`, was cut.
fn cut_from(client: &mut Client, thread: &str, before: &serde_json::Value) -> serde_json::Value {
    wait("the cut", QUICK, || {
        let (row, _) = client.thread(thread);
        (row["state"] == "running" && row["turn"].is_string() && &row["turn"] != before).then(|| row["turn"].clone())
    })
}

/// A stall after the prompt went in: picked up by itself, told to carry on
/// and never handed the message again; and it runs to its end.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_post_cancel_stall_after_the_prompt_was_persisted_carries_on() {
    let scratch = Scratch::new("stall-persisted");
    let (_hub, mut client, mut node, thread, tid) = a_thread(&scratch, "a-harness", &[("PILL_HUB_CRASH_RESUME_MS", "50")]).await;
    client.done("thread.send", json!({ "thread": thread, "text": MESSAGE }));
    let first = a_turn(&mut node).await;
    assert_eq!(first.message.text, MESSAGE);
    node.applied(&first.id).await;
    shown(&mut node, &tid, 1, failed(STALLED, true)).await;
    let again = a_turn(&mut node).await;
    assert_eq!(again.message.text, PICKUP, "told to carry on, never the message again");
    assert_eq!(again.message.id, "again-2");
    assert!(queued_texts(&client.thread(&thread).0).is_empty(), "nothing put back");
    node.applied(&again.id).await;
    shown(&mut node, &tid, 3, ended(TurnOutcome::Completed)).await;
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
    assert!(queued_texts(&row).is_empty(), "{row}");
    no_turn(&mut node).await;
}

/// Stall after stall with no progress between: picked up as often as a
/// crash is, then it fails with why, no copy of the message waiting.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn post_cancel_stalls_in_a_row_stop_being_picked_up() {
    let scratch = Scratch::new("stall-budget");
    let (_hub, mut client, mut node, thread, tid) = a_thread(&scratch, "a-harness", &[("PILL_HUB_CRASH_RESUME_MS", "50"), ("PILL_HUB_MAX_CRASH_RESUMES", "2")]).await;
    client.done("thread.send", json!({ "thread": thread, "text": MESSAGE }));
    let mut turn = a_turn(&mut node).await;
    let mut seq = 1;
    for _ in 0..2 {
        node.applied(&turn.id).await;
        shown(&mut node, &tid, seq, failed(STALLED, true)).await;
        seq += 2;
        turn = a_turn(&mut node).await;
        assert_eq!(turn.message.text, PICKUP);
    }
    node.applied(&turn.id).await;
    shown(&mut node, &tid, seq, failed(STALLED, true)).await;
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "failed", "{row}");
    assert!(queued_texts(&row).is_empty(), "no copy waits: {row}");
    no_turn(&mut node).await;
}

/// A stall before the prompt went in, nothing steered: picked up with its
/// own message, never left refused at the head of its queue.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_post_cancel_stall_with_the_prompt_not_persisted_runs_again_with_its_message() {
    let scratch = Scratch::new("stall-not-persisted");
    let (_hub, mut client, mut node, thread, tid) = a_thread(&scratch, "a-harness", &[("PILL_HUB_CRASH_RESUME_MS", "50")]).await;
    client.done("thread.send", json!({ "thread": thread, "text": MESSAGE }));
    let first = a_turn(&mut node).await;
    node.applied(&first.id).await;
    shown(&mut node, &tid, 1, failed(STALLED, false)).await;
    let again = a_turn(&mut node).await;
    assert_eq!(again.message.text, MESSAGE);
    assert!(again.message.id.starts_with("failed-"), "{}", again.message.id);
    node.applied(&again.id).await;
    shown(&mut node, &tid, 3, ended(TurnOutcome::Completed)).await;
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
    assert!(queued_texts(&row).is_empty(), "{row}");
    no_turn(&mut node).await;
}

/// A turn that wrote, then stalled on a steer whose prompt never went in:
/// its node runs that steer as a turn of its own at once, inside the
/// pickup's backoff. The pickup is let go: neither handed once its wait
/// would be over, nor ahead of the next message.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_its_node_begins_first_takes_the_place_of_the_pickup() {
    let scratch = Scratch::new("stall-node-begun");
    let (_hub, mut client, mut node, thread, tid) = a_thread(&scratch, "a-harness", &[("PILL_HUB_CRASH_RESUME_MS", "2000")]).await;
    client.done("thread.send", json!({ "thread": thread, "text": MESSAGE }));
    let first = a_turn(&mut node).await;
    node.applied(&first.id).await;
    let turn = client.thread(&thread).0["turn"].clone();
    shown_writing(&mut node, &tid, 1, failed(STALLED, false)).await;
    let picked_up = cut_from(&mut client, &thread, &turn);
    shown(&mut node, &tid, 4, ended(TurnOutcome::Completed)).await;
    let row = at_rest(&mut client, &thread);
    assert_eq!((&row["last_turn"]["how"], &row["last_turn"]["turn"]), (&json!("completed"), &picked_up), "{row}");
    assert!(queued_texts(&row).is_empty(), "{row}");
    no_turn_within(&mut node, Duration::from_millis(3_000)).await;

    client.done("thread.send", json!({ "thread": thread, "text": "Now ship it" }));
    let next = a_turn(&mut node).await;
    assert_eq!(next.message.text, "Now ship it", "never the pickup of a turn long over: {}", next.message.id);
    node.applied(&next.id).await;
    shown(&mut node, &tid, 6, ended(TurnOutcome::Completed)).await;
    assert!(queued_texts(&at_rest(&mut client, &thread)).is_empty());
    no_turn(&mut node).await;
}

const STEER: &str = "And count the links too";

/// A thread whose turn wrote, then stalled with the prompt not in, at piece
/// 3; a member's steer folded into its pickup (`again-3`), not handed yet;
/// and a turn its node began by itself at piece 4, open.
async fn overtaken_with_a_steer(client: &mut Client, node: &mut StandIn, thread: &str, tid: &ThreadId) {
    client.done("thread.send", json!({ "thread": thread, "text": MESSAGE }));
    let first = a_turn(node).await;
    node.applied(&first.id).await;
    let turn = client.thread(thread).0["turn"].clone();
    shown_writing(node, tid, 1, failed(STALLED, false)).await;
    cut_from(client, thread, &turn);
    client.done("thread.steer", json!({ "thread": thread, "text": STEER }));
    // Said once it was folded: the pickup, not handed yet, holds it.
    wait("the steer, folded", QUICK, || client.get("rows", json!({ "kind": "notice" })).to_string().contains("did not reach it").then_some(()));
    node.send(&NodeFrame::Entry(mark_piece(tid, 4, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, tid, 4)).await;
    // Its start read by the runner, not only written.
    tokio::time::sleep(Duration::from_millis(500)).await;
}

/// The turn handed next runs the steer as its member's own message, alone.
async fn runs_the_steer(client: &mut Client, node: &mut StandIn, thread: &str, tid: &ThreadId, seq: u64) {
    let next = a_turn(node).await;
    assert_eq!(next.message.text, STEER, "without the hub's prompt");
    assert!(!next.message.id.starts_with("again-"), "{}", next.message.id);
    assert!(!matches!(next.message.from, MessageFrom::System { .. }), "theirs, never the hub's: {:?}", next.message.from);
    node.applied(&next.id).await;
    shown(node, tid, seq, ended(TurnOutcome::Completed)).await;
    assert!(queued_texts(&at_rest(client, thread)).is_empty(), "run once");
    no_turn(node).await;
}

/// The same, its turn still running on the node past the pickup's wait, with
/// a member's steer folded into the pickup first: nothing is handed into it,
/// and once it ran to its end their words run as theirs, without the hub's
/// prompt.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn words_folded_into_a_pickup_its_node_overtook_run_next_as_their_senders() {
    let scratch = Scratch::new("stall-node-begun-steer");
    let (_hub, mut client, mut node, thread, tid) = a_thread(&scratch, "a-harness", &[("PILL_HUB_CRASH_RESUME_MS", "4000")]).await;
    overtaken_with_a_steer(&mut client, &mut node, &thread, &tid).await;
    no_turn_within(&mut node, Duration::from_millis(5_000)).await;
    assert_eq!(client.thread(&thread).0["state"], "running");
    node.send(&NodeFrame::Entry(mark_piece(&tid, 5, ended(TurnOutcome::Completed)))).await;
    runs_the_steer(&mut client, &mut node, &thread, &tid, 6).await;
}

/// A turn its node began first that stalls too: one pickup holds what the
/// first did, once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pickup_overtaken_by_a_turn_that_crashes_goes_into_the_next_once() {
    let scratch = Scratch::new("stall-node-begun-crash");
    let (_hub, mut client, mut node, thread, tid) = a_thread(&scratch, "a-harness", &[("PILL_HUB_CRASH_RESUME_MS", "4000")]).await;
    overtaken_with_a_steer(&mut client, &mut node, &thread, &tid).await;
    node.send(&NodeFrame::Entry(text_piece(&tid, 5, 5, false, "Working on it"))).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 6, failed(STALLED, false)))).await;
    let next = a_turn(&mut node).await;
    assert_eq!(next.message.id, "again-6");
    assert!(next.message.text.starts_with(PICKUP), "{:?}", next.message.text);
    assert_eq!(next.message.text.matches(STEER).count(), 1, "{:?}", next.message.text);
    node.applied(&next.id).await;
    shown(&mut node, &tid, 7, ended(TurnOutcome::Completed)).await;
    assert!(queued_texts(&at_rest(&mut client, &thread)).is_empty());
    no_turn(&mut node).await;
}

/// A turn its node began first, run to its end with that end never told:
/// read by a reconcile, it ends the running turn, and the words folded into
/// the pickup run next.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_untold_end_of_the_turn_its_node_began_first_lets_the_pickup_go() {
    let scratch = Scratch::new("stall-node-begun-untold");
    let dropped = scratch.dir.join("dropped-ends");
    std::fs::create_dir_all(&dropped).unwrap();
    let dropped_env = dropped.display().to_string();
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_CRASH_RESUME_MS", "2000"), ("PILL_HUB_TEST_DROP_END_MARKS", dropped_env.as_str())]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let thread = client.created("thread.create", json!({ "title": "Allow it", "harness": "a-harness" }));
    let tid = thread_id(&thread);
    overtaken_with_a_steer(&mut client, &mut node, &thread, &tid).await;
    std::fs::write(dropped.join(tid.as_str()), b"").unwrap();
    node.send(&NodeFrame::Entry(mark_piece(&tid, 5, ended(TurnOutcome::Completed)))).await;
    node.until("the end, acknowledged", |frame| acked(frame, &tid, 5)).await;
    // Past its wait too: never handed on an end not read yet.
    no_turn_within(&mut node, Duration::from_millis(3_000)).await;
    std::fs::remove_file(dropped.join(tid.as_str())).unwrap();
    drop(node);
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    runs_the_steer(&mut client, &mut node, &thread, &tid, 6).await;
}

/// A member's stop of the turn its node began first, the pickup's wait not
/// over: it goes to the node, the pickup goes, and their words folded into
/// it wait for them.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_of_the_turn_its_node_began_first_reaches_the_node() {
    let scratch = Scratch::new("stall-node-begun-stop");
    let (_hub, mut client, mut node, thread, tid) = a_thread(&scratch, "a-harness", &[("PILL_HUB_CRASH_RESUME_MS", "20000")]).await;
    overtaken_with_a_steer(&mut client, &mut node, &thread, &tid).await;
    client.done("thread.interrupt", json!({ "thread": thread }));
    node.until("the stop", |frame| matches!(frame, HubFrame::Interrupt(order) if order.thread == tid).then_some(())).await;
    let stopped = TurnMark::Ended { outcome: TurnOutcome::Interrupted, error: None, how: Some(TurnEnd::Stopped), grant: None, prompt_persisted: false };
    node.send(&NodeFrame::Entry(mark_piece(&tid, 5, stopped))).await;
    let row = at_rest(&mut client, &thread);
    assert_eq!(queued_texts(&row), [STEER], "{row}");
    no_turn_within(&mut node, Duration::from_millis(2_000)).await;
}

/// The hub killed while the turn its node began first runs: what was folded
/// into the pickup is on disk, and taken into the cut its node's return makes.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn words_folded_into_an_overtaken_pickup_outlive_the_hub() {
    let scratch = Scratch::new("stall-node-begun-restart");
    let mut hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_CRASH_RESUME_MS", "20000"), ("PILL_HUB_RECOVERY_STAGGER_MS", "0")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let thread = client.created("thread.create", json!({ "title": "Allow it", "harness": "a-harness" }));
    let tid = thread_id(&thread);
    overtaken_with_a_steer(&mut client, &mut node, &thread, &tid).await;
    hub.kill();
    drop(node);
    hub.start_again();
    let mut client = hub.client();
    let (mut node, _) = StandIn::welcomed_live(&hub.address(), &node_id, &key, &[]).await;
    let next = a_turn(&mut node).await;
    assert_eq!(next.message.text.matches(STEER).count(), 1, "{:?}", next.message.text);
    node.applied(&next.id).await;
    shown(&mut node, &tid, 5, ended(TurnOutcome::Completed)).await;
    assert!(queued_texts(&at_rest(&mut client, &thread)).is_empty());
    no_turn(&mut node).await;
}

/// The hub killed while the turn its node began first runs, that turn live on
/// its node still as it is back: its end, told then, lets the pickup go, and
/// the words folded into it run next, never the hub's prompt.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_overtaking_turn_that_outlives_the_hub_lets_the_pickup_go_at_its_end() {
    let scratch = Scratch::new("stall-node-begun-live");
    let mut hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_CRASH_RESUME_MS", "20000")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let thread = client.created("thread.create", json!({ "title": "Allow it", "harness": "a-harness" }));
    let tid = thread_id(&thread);
    overtaken_with_a_steer(&mut client, &mut node, &thread, &tid).await;
    hub.kill();
    drop(node);
    hub.start_again();
    let mut client = hub.client();
    let (mut node, _) = StandIn::welcomed_live(&hub.address(), &node_id, &key, std::slice::from_ref(&tid)).await;
    no_turn_within(&mut node, Duration::from_millis(1_000)).await;
    assert_eq!(client.thread(&thread).0["state"], "running", "its turn goes on");
    node.send(&NodeFrame::Entry(mark_piece(&tid, 5, ended(TurnOutcome::Completed)))).await;
    runs_the_steer(&mut client, &mut node, &thread, &tid, 6).await;
}

fn stopped_by_the_hub() -> TurnMark {
    TurnMark::Ended { outcome: TurnOutcome::Interrupted, error: None, how: Some(TurnEnd::Stopped), grant: None, prompt_persisted: false }
}

/// The next turn handed is the pickup from piece 3, with the steer folded
/// into it, once.
async fn hands_the_pickup(client: &mut Client, node: &mut StandIn, thread: &str, tid: &ThreadId) {
    let next = a_turn(node).await;
    assert_eq!(next.message.id, "again-3");
    assert!(next.message.text.starts_with(PICKUP) && next.message.text.matches(STEER).count() == 1, "{:?}", next.message.text);
    node.applied(&next.id).await;
    shown(node, tid, 6, ended(TurnOutcome::Completed)).await;
    assert!(queued_texts(&at_rest(client, thread)).is_empty());
    no_turn(node).await;
}

/// The hub killed with the thread at rest, nothing queued, its pickup kept
/// past a turn its node began first, interrupted, and its next turn not asked
/// for yet: once its node is back, the pickup is handed at once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pickup_kept_at_rest_across_a_restart_is_handed_as_its_node_is_back() {
    let scratch = Scratch::new("stall-kept-at-rest");
    let pause = scratch.dir.join("pause-turn-ended");
    let pause_env = pause.display().to_string();
    let mut hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_CRASH_RESUME_MS", "20000"), ("PILL_HUB_RECOVERY_STAGGER_MS", "0"), ("PILL_HUB_TEST_PAUSE_TURN_ENDED", pause_env.as_str())]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let thread = client.created("thread.create", json!({ "title": "Allow it", "harness": "a-harness" }));
    let tid = thread_id(&thread);
    overtaken_with_a_steer(&mut client, &mut node, &thread, &tid).await;
    std::fs::write(&pause, b"").unwrap();
    node.send(&NodeFrame::Entry(mark_piece(&tid, 5, stopped_by_the_hub()))).await;
    let row = at_rest(&mut client, &thread);
    assert!(row["state"] == "warm" && queued_texts(&row).is_empty(), "at rest, nothing queued: {row}");
    tokio::time::sleep(Duration::from_millis(500)).await;
    hub.kill();
    drop(node);
    std::fs::remove_file(&pause).unwrap();
    hub.start_again();
    let mut client = hub.client();
    tokio::time::sleep(Duration::from_millis(500)).await;
    let row = client.thread(&thread).0;
    assert!(row["state"] == "warm" && queued_texts(&row).is_empty(), "nothing took it up yet: {row}");
    let (mut node, _) = StandIn::welcomed_live(&hub.address(), &node_id, &key, &[]).await;
    hands_the_pickup(&mut client, &mut node, &thread, &tid).await;
}

/// The same, its next turn asked for and held out by its paused project; the
/// project goes on after the restart, before its node is back: the turn let
/// in then is the pickup's still, never one with nothing to run.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pickup_whose_next_turn_starts_before_its_node_is_back_is_handed_then() {
    let scratch = Scratch::new("stall-kept-paused");
    let mut hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_CRASH_RESUME_MS", "20000"), ("PILL_HUB_RECOVERY_STAGGER_MS", "0"), ("PILL_HUB_NO_NODE_MS", "20000")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let project = client.created("project.create", json!({ "name": "Ship" }));
    let thread = client.created("thread.create", json!({ "title": "Allow it", "harness": "a-harness", "project": project }));
    let tid = thread_id(&thread);
    overtaken_with_a_steer(&mut client, &mut node, &thread, &tid).await;
    client.done("project.pause", json!({ "project": project, "reason": "Holiday" }));
    node.send(&NodeFrame::Entry(mark_piece(&tid, 5, stopped_by_the_hub()))).await;
    wait("its next turn, held out", QUICK, || (client.thread(&thread).0["state"] == "queued").then_some(()));
    tokio::time::sleep(Duration::from_millis(500)).await;
    hub.kill();
    drop(node);
    hub.start_again();
    let mut client = hub.client();
    client.done("project.resume", json!({ "project": project }));
    tokio::time::sleep(Duration::from_millis(1_000)).await;
    let (mut node, _) = StandIn::welcomed_live(&hub.address(), &node_id, &key, &[]).await;
    hands_the_pickup(&mut client, &mut node, &thread, &tid).await;
}

/// The pickup kept past a turn its node began first, refused by its node as
/// it is handed, a member's message waiting behind it: that message runs
/// next, never the refused pickup again, turn after turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_kept_pickup_its_node_refuses_never_holds_up_the_message_behind_it() {
    const NEXT: &str = "Now ship it";
    let scratch = Scratch::new("stall-kept-refused");
    let (_hub, mut client, mut node, thread, tid) = a_thread(&scratch, "a-harness", &[("PILL_HUB_CRASH_RESUME_MS", "20000")]).await;
    client.done("thread.send", json!({ "thread": thread, "text": MESSAGE }));
    let first = a_turn(&mut node).await;
    node.applied(&first.id).await;
    let turn = client.thread(&thread).0["turn"].clone();
    shown_writing(&mut node, &tid, 1, failed(STALLED, false)).await;
    cut_from(&mut client, &thread, &turn);
    node.send(&NodeFrame::Entry(mark_piece(&tid, 4, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, &tid, 4)).await;
    client.done("thread.send", json!({ "thread": thread, "text": NEXT }));
    assert_eq!(queued_texts(&client.thread(&thread).0), [NEXT], "it waits behind the running turn");
    tokio::time::sleep(Duration::from_millis(500)).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 5, stopped_by_the_hub()))).await;
    let pickup = a_turn(&mut node).await;
    assert_eq!(pickup.message.id, "again-3", "the pickup goes first");
    node.send(&NodeFrame::Applied(pill_proto::wire::Applied { id: pickup.id.clone(), ok: false, error: Some("its folder is not there".into()), stopped: false, rotated: false })).await;
    let next = a_turn(&mut node).await;
    assert_eq!(next.message.text, NEXT, "never the refused pickup again: {}", next.message.id);
    node.applied(&next.id).await;
    shown(&mut node, &tid, 6, ended(TurnOutcome::Completed)).await;
    assert!(queued_texts(&at_rest(&mut client, &thread)).is_empty());
    no_turn(&mut node).await;
}

/// A worker a peer handed its work, killed at rest with its pickup kept as
/// above, whose item closed before its node is back: nothing is left for it
/// to take up, and it is not handed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pickup_kept_at_rest_whose_item_closed_is_not_handed() {
    let scratch = Scratch::new("stall-kept-fenced");
    let pause = scratch.dir.join("pause-turn-ended");
    let pause_env = pause.display().to_string();
    let mut hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_CRASH_RESUME_MS", "20000"), ("PILL_HUB_RECOVERY_STAGGER_MS", "0"), ("PILL_HUB_TEST_PAUSE_TURN_ENDED", pause_env.as_str())]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let mut thread_named = |title: &str| client.created("thread.create", json!({ "title": title, "harness": "a-harness" }));
    let (peer, worker) = (thread_named("Peer"), thread_named("Build the release"));
    let (peer_id, tid) = (thread_id(&peer), thread_id(&worker));
    let filed = client.done("item.file", json!({ "thread": worker, "title": "Build the release", "claim": { "thread": worker, "lease": 3_600_000 } }));
    let item = filed["output"]["item"].as_str().expect("the item's id").to_owned();
    // Handed its work by a peer: no person's words wait on it.
    client.done("thread.send", json!({ "thread": peer, "text": "Hand the release over" }));
    let turn = a_turn(&mut node).await;
    node.applied(&turn.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&peer_id, 1, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, &peer_id, 1)).await;
    let call = pill_proto::wire::ToolCallFrame { call: "c-1".into(), thread: peer_id.clone(), tool: "thread_send".into(), arguments: json!({ "thread": worker, "text": "Build the release" }), at: now_ms() };
    node.send(&NodeFrame::ToolCall(call)).await;
    let turn = a_turn(&mut node).await;
    assert_eq!(turn.thread, tid);
    node.applied(&turn.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&peer_id, 2, ended(TurnOutcome::Completed)))).await;
    let running = client.thread(&worker).0["turn"].clone();
    shown_writing(&mut node, &tid, 1, failed(STALLED, false)).await;
    cut_from(&mut client, &worker, &running);
    node.send(&NodeFrame::Entry(mark_piece(&tid, 4, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, &tid, 4)).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    std::fs::write(&pause, b"").unwrap();
    node.send(&NodeFrame::Entry(mark_piece(&tid, 5, stopped_by_the_hub()))).await;
    let row = at_rest(&mut client, &worker);
    assert_eq!(row["state"], "warm", "{row}");
    hub.kill();
    drop(node);
    std::fs::remove_file(&pause).unwrap();
    hub.start_again();
    let mut client = hub.client();
    client.done("item.close", json!({ "item": item, "proof": { "kind": "manual", "note": "Released elsewhere." } }));
    let (mut node, _) = StandIn::welcomed_live(&hub.address(), &node_id, &key, &[]).await;
    no_turn_within(&mut node, Duration::from_millis(3_000)).await;
    let row = client.thread(&worker).0;
    assert!(row["state"] != "running" && !row["queued"].to_string().contains(PICKUP), "{row}");
}

/// A pickup overtaken by a turn that crashes while its thread waits in line
/// for a resource: the next pickup, holding it, waits in the queue alone. A
/// hub restarted meanwhile runs that one, never the first beside it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_overtaken_pickup_taken_into_one_that_waits_for_room_runs_once_across_a_restart() {
    let scratch = Scratch::new("stall-room-wait");
    let mut hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_CRASH_RESUME_MS", "4000"), ("PILL_HUB_RECOVERY_STAGGER_MS", "0")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let mut at_work = Vec::new();
    for text in ["Print the report", "Count the files"] {
        let thread = client.created("thread.create", json!({ "title": text, "harness": "a-harness" }));
        let tid = thread_id(&thread);
        client.done("thread.send", json!({ "thread": thread, "text": text }));
        let turn = a_turn(&mut node).await;
        node.applied(&turn.id).await;
        at_work.push((thread, tid));
    }
    let [(holder, holder_id), (thread, tid)] = <[_; 2]>::try_from(at_work).unwrap();
    node.send(&NodeFrame::Entry(mark_piece(&holder_id, 1, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, &holder_id, 1)).await;
    let printer = client.created("resource.add", json!({ "name": "The printer", "at_once": 1 }));
    client.done("resource.take", json!({ "resource": printer, "by": { "kind": "thread", "thread": holder } }));

    let turn = client.thread(&thread).0["turn"].clone();
    shown_writing(&mut node, &tid, 1, failed(STALLED, false)).await;
    cut_from(&mut client, &thread, &turn);
    node.send(&NodeFrame::Entry(mark_piece(&tid, 4, started()))).await;
    node.send(&NodeFrame::Entry(text_piece(&tid, 5, 5, false, "Working on it"))).await;
    node.until("the pieces, acknowledged", |frame| acked(frame, &tid, 5)).await;
    let took = client.done("resource.take", json!({ "resource": printer, "by": { "kind": "thread", "thread": thread } }));
    assert_eq!(took["output"]["kind"], "queued", "it waits behind the holder: {took}");
    node.send(&NodeFrame::Entry(mark_piece(&tid, 6, failed(STALLED, false)))).await;
    wait("the pickup, in its queue", QUICK, || {
        let (row, _) = client.thread(&thread);
        (row["state"] != "running" && row["queued"].to_string().contains(PICKUP)).then_some(())
    });
    tokio::time::sleep(Duration::from_millis(500)).await;
    hub.kill();
    drop(node);
    hub.start_again();
    let mut client = hub.client();
    let (mut node, _) = StandIn::welcomed_live(&hub.address(), &node_id, &key, std::slice::from_ref(&holder_id)).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    client.done("resource.give_back", json!({ "resource": printer, "by": { "kind": "thread", "thread": holder } }));
    let next = a_turn(&mut node).await;
    assert!(next.thread == tid && next.message.text.starts_with(PICKUP), "{:?}", next.message.text);
    node.applied(&next.id).await;
    shown(&mut node, &tid, 7, ended(TurnOutcome::Completed)).await;
    assert!(queued_texts(&at_rest(&mut client, &thread)).is_empty());
    no_turn_within(&mut node, Duration::from_millis(3_000)).await;
}

/// The record refusing to queue the words folded into a pickup overtaken by
/// a turn that ran to its end: the pickup is kept whole, in memory (it is
/// handed next) and on disk (the hub killed before its node takes it, it is
/// handed again).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn words_the_record_refuses_to_queue_stay_in_the_pickup_and_on_disk() {
    let scratch = Scratch::new("stall-requeue-refused");
    let refuse = scratch.dir.join("refuse-requeue");
    let refuse_env = refuse.display().to_string();
    let mut hub = HubProcess::start(
        &scratch.dir,
        &[("PILL_HUB_CRASH_RESUME_MS", "20000"), ("PILL_HUB_RECOVERY_STAGGER_MS", "0"), ("PILL_HUB_GHOST_TURN_MS", "4000"), ("PILL_HUB_TEST_REFUSE_REQUEUE", refuse_env.as_str())],
    );
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let thread = client.created("thread.create", json!({ "title": "Allow it", "harness": "a-harness" }));
    let tid = thread_id(&thread);
    overtaken_with_a_steer(&mut client, &mut node, &thread, &tid).await;
    std::fs::write(&refuse, b"").unwrap();
    node.send(&NodeFrame::Entry(mark_piece(&tid, 5, ended(TurnOutcome::Completed)))).await;
    let kept = a_turn(&mut node).await;
    assert_eq!(kept.message.id, "again-3");
    assert_eq!(kept.message.text.matches(STEER).count(), 1, "{:?}", kept.message.text);
    assert!(hub.log_text().contains("could not be queued; the pickup is kept with them"), "{}", hub.log_tail());
    // Handed, never taken: only what is on disk is left of it.
    hub.kill();
    drop(node);
    std::fs::remove_file(&refuse).unwrap();
    hub.start_again();
    let mut client = hub.client();
    let (mut node, _) = StandIn::welcomed_live(&hub.address(), &node_id, &key, &[]).await;
    let again = a_turn(&mut node).await;
    assert_eq!(again.message.text.matches(STEER).count(), 1, "{:?}", again.message.text);
    node.applied(&again.id).await;
    shown(&mut node, &tid, 6, ended(TurnOutcome::Completed)).await;
    assert!(queued_texts(&at_rest(&mut client, &thread)).is_empty());
    no_turn(&mut node).await;
}

/// HC-R2 C6: a node that died with two turns running is back without them,
/// its engine having revived the second by itself. The hub stops that one and
/// holds its pickup a stagger; the revived turn's start, inside it, never
/// costs the thread its pickup: stopped, it is taken up after.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_revived_turn_the_hub_stops_never_costs_a_staggered_pickup() {
    let scratch = Scratch::new("settle-revived");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_RECOVERY_STAGGER_MS", "3000"), ("PILL_HUB_NODE_AWAY_MS", "20000")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let mut threads = Vec::new();
    for text in ["Count the files", "Count the folders"] {
        let thread = client.created("thread.create", json!({ "title": text, "harness": "a-harness" }));
        let tid = thread_id(&thread);
        client.done("thread.send", json!({ "thread": thread, "text": text }));
        let turn = a_turn(&mut node).await;
        node.applied(&turn.id).await;
        node.send(&NodeFrame::Entry(mark_piece(&tid, 1, started()))).await;
        node.send(&NodeFrame::Entry(text_piece(&tid, 2, 2, false, "Working on it"))).await;
        node.until("the pieces, acknowledged", |frame| acked(frame, &tid, 2)).await;
        threads.push((thread, tid));
    }
    node.close().await;

    let (mut node, _) = StandIn::welcomed_live(&hub.address(), &node_id, &key, &[]).await;
    let first = a_turn(&mut node).await;
    assert_eq!(first.message.text, PICKUP);
    node.applied(&first.id).await;
    let (thread, tid) = threads.into_iter().find(|(_, tid)| *tid != first.thread).unwrap();
    let cut = TurnMark::Ended { outcome: TurnOutcome::Interrupted, error: Some("Run interrupted by engine restart".into()), how: Some(TurnEnd::Cut), grant: None, prompt_persisted: false };
    let stopped = TurnMark::Ended { outcome: TurnOutcome::Interrupted, error: None, how: Some(TurnEnd::Stopped), grant: None, prompt_persisted: false };
    node.send(&NodeFrame::Entry(mark_piece(&tid, 3, cut))).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 4, started()))).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 5, stopped))).await;
    let pickup = a_turn(&mut node).await;
    assert_eq!((&pickup.thread, pickup.message.id.as_str(), pickup.message.text.as_str()), (&tid, "again-3", PICKUP));
    node.applied(&pickup.id).await;
    shown_writing(&mut node, &tid, 6, ended(TurnOutcome::Completed)).await;
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
    assert!(queued_texts(&row).is_empty(), "{row}");
    no_turn(&mut node).await;
}

/// The same with its own message put back (nothing written, the prompt not
/// in): the node's turn goes first, and the message runs after it, once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_put_back_runs_after_the_turn_its_node_began_first() {
    let scratch = Scratch::new("stall-node-begun-opener");
    let (_hub, mut client, mut node, thread, tid) = a_thread(&scratch, "a-harness", &[("PILL_HUB_CRASH_RESUME_MS", "2000")]).await;
    client.done("thread.send", json!({ "thread": thread, "text": MESSAGE }));
    let first = a_turn(&mut node).await;
    node.applied(&first.id).await;
    let turn = client.thread(&thread).0["turn"].clone();
    shown(&mut node, &tid, 1, failed(STALLED, false)).await;
    cut_from(&mut client, &thread, &turn);
    shown_writing(&mut node, &tid, 3, ended(TurnOutcome::Completed)).await;
    let next = a_turn(&mut node).await;
    assert_eq!(next.message.text, MESSAGE, "never lost");
    node.applied(&next.id).await;
    shown(&mut node, &tid, 6, ended(TurnOutcome::Completed)).await;
    assert!(queued_texts(&at_rest(&mut client, &thread)).is_empty(), "run once");
    no_turn(&mut node).await;
}

/// A stall whose end never reaches the runner, its prompt in: read by a
/// reconcile as its node is back, it is picked up the same.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_untold_post_cancel_stall_is_picked_up_after_a_reconcile() {
    let scratch = Scratch::new("stall-untold");
    let dropped = scratch.dir.join("dropped-ends");
    std::fs::create_dir_all(&dropped).unwrap();
    let dropped_env = dropped.display().to_string();
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_CRASH_RESUME_MS", "50"), ("PILL_HUB_TEST_DROP_END_MARKS", dropped_env.as_str())]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let thread = client.created("thread.create", json!({ "title": "Allow it", "harness": "a-harness" }));
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": MESSAGE }));
    let first = a_turn(&mut node).await;
    node.applied(&first.id).await;
    std::fs::write(dropped.join(tid.as_str()), b"").unwrap();
    shown(&mut node, &tid, 1, failed(STALLED, true)).await;
    no_turn(&mut node).await;
    assert_eq!(client.thread(&thread).0["state"], "running", "its end was never told");
    drop(node);
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let again = a_turn(&mut node).await;
    let _ = std::fs::remove_file(dropped.join(tid.as_str()));
    assert_eq!(again.message.text, PICKUP, "told to carry on, never the message again");
    assert!(queued_texts(&client.thread(&thread).0).is_empty(), "nothing put back");
    node.applied(&again.id).await;
    shown(&mut node, &tid, 3, ended(TurnOutcome::Completed)).await;
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
    no_turn(&mut node).await;
}
