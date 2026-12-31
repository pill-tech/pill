//! A turn that fails on a passing fault of its model's provider, or of the
//! stream to it, runs again on a fresh process and carries on, a bounded
//! number of times in a row; past them, it fails with why (B69). The case it
//! was seen in: Antigravity turns on Gemini failing with Google's `Request
//! contains an invalid argument` mid-turn, often enough that the owner kept
//! having to say "Please continue" by hand.
//!
//! B97: the same for an MCP server that failed to start for a passing
//! reason (Antigravity's `The MCP server '<name>' failed to initialize: …
//! Post "…": EOF`, streamed as its reply); a turn whose only words were
//! that error never read its message, and runs again with it.
//!
//! B96 follow-up 6: the same for Google's passing `404 NOT_FOUND`, which
//! Antigravity streams as `Requested entity was not found.`, at a turn's
//! start or right after a tool call; one naming a permanent cause beside
//! it is never run again.
//!
//! #4032 P2-1: the same for a provider refusing the session's own history
//! (Anthropic's `tool_use` ids without `tool_result`, a thinking signature
//! from another account, OpenAI's `invalid_encrypted_content`, Gemini's
//! missing `thought_signature`): each run again goes at once, as the node's
//! engine carries the conversation into a fresh session after two.
//!
//! bugs #55601: the same for a turn its harness never answered, ended by the
//! node's silence watchdog with nothing out of it.
//!
//! Run with `cargo test -p pill-hub --test resumes transient_resume::`.

use crate::common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::*;
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::transcript::{EntryBody, MessageFrom};
use pill_proto::wire::{AskDetail, AskKind, AskQuestion, AskState, EntryFrame, HubFrame, JobOut, JobOutKind, NodeFrame, QuietFrame, StartTurn, TurnEnd, TurnMark, TurnOutcome};
use pill_proto::{AskId, IdGen, JobId, NodeId, ThreadId};
use serde_json::json;

const QUICK: Duration = Duration::from_secs(10);
const INVALID: &str = "Request contains an invalid argument.";
const MOST: usize = pill_hub::runner::MAX_TRANSIENT_RESUMES as usize;
const REFUSED: &str = "Authentication failed — sign in to Claude again.";
/// The hub's least wait, short here, and so its wait after a passing
/// provider fault ([`HubProcess::start_again`]): the runs again in a row
/// after the first wait it, doubled each time, before they are handed over.
const LEAST: &[(&str, &str)] = &[("PILL_HUB_RETRY_LEAST_MS", "100")];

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
    node.send(&NodeFrame::Entry(text_piece(thread, seq + 1, 1, false, "Working on it"))).await;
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

/// Starts a hub, a stand-in node and a thread on it.
async fn a_thread(scratch: &Scratch) -> (HubProcess, Client, StandIn, String, ThreadId, String, String) {
    a_thread_with(scratch, LEAST).await
}

async fn a_thread_with(scratch: &Scratch, env: &[(&str, &str)]) -> (HubProcess, Client, StandIn, String, ThreadId, String, String) {
    let hub = HubProcess::start(&scratch.dir, env);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let thread = client.created("thread.create", json!({ "title": "Build the release", "harness": "a-harness" }));
    let tid = thread_id(&thread);
    (hub, client, node, thread, tid, node_id, key)
}

fn at_rest(client: &mut Client, thread: &str) -> serde_json::Value {
    wait("the turn's end", QUICK, || {
        let (row, _) = client.thread(thread);
        (row["state"] != "running").then_some(row)
    })
}

fn carries_on(turn: &StartTurn) -> bool {
    turn.message.text.contains("passing error") && turn.message.text.contains("Carry on")
}

/// A turn whose provider faults mid-turn runs again on a fresh process,
/// told to carry on, and ends well; why it ran again is said on the turn
/// that was cut.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_failing_on_a_passing_provider_fault_carries_on_and_ends_well() {
    let scratch = Scratch::new("transient-carry-on");
    let (_hub, mut client, mut node, thread, tid, _, _) = a_thread(&scratch).await;
    client.done("thread.send", json!({ "thread": thread, "text": "Build the release" }));
    let first = a_turn(&mut node).await;
    node.applied(&first.id).await;
    shown_writing(&mut node, &tid, 1, failed(INVALID)).await;

    let again = a_turn(&mut node).await;
    assert!(carries_on(&again), "{:?}", again.message.text);
    assert_ne!(again.message.id, first.message.id);
    assert_eq!(client.thread(&thread).0["state"], "running");
    let events = client.events();
    let ends = events_of(&events, "thread.turn_ended", &thread);
    assert!(ends.iter().any(|end| end.to_string().contains(INVALID) && end.to_string().contains(&format!("1 of {MOST}"))), "why is said: {ends:?}");

    node.applied(&again.id).await;
    shown(&mut node, &tid, 4, ended(TurnOutcome::Completed)).await;
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
    no_turn(&mut node).await;
}

/// Faulting every time, it runs again at most [`MOST`] times in a row, then
/// fails with the provider's words; a later turn has a budget of its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn past_its_budget_a_faulting_turn_fails_with_why_and_a_later_turn_starts_afresh() {
    let scratch = Scratch::new("transient-budget");
    let (_hub, mut client, mut node, thread, tid, _, _) = a_thread(&scratch).await;
    client.done("thread.send", json!({ "thread": thread, "text": "Build the release" }));
    let mut turn = a_turn(&mut node).await;
    let mut seq = 1;
    for n in 0..MOST {
        node.applied(&turn.id).await;
        shown_writing(&mut node, &tid, seq, failed("502 Bad Gateway")).await;
        seq += 3;
        turn = a_turn(&mut node).await;
        assert!(carries_on(&turn), "run again {}: {:?}", n + 1, turn.message.text);
    }
    node.applied(&turn.id).await;
    shown_writing(&mut node, &tid, seq, failed("502 Bad Gateway")).await;
    seq += 3;
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "failed", "{row}");
    assert!(row["last_turn"].to_string().contains("502 Bad Gateway"), "{row}");
    no_turn(&mut node).await;

    // A new message: the run of faults before it is over.
    client.done("thread.send", json!({ "thread": thread, "text": "Try once more" }));
    let later = a_turn(&mut node).await;
    assert_eq!(later.message.text, "Try once more");
    node.applied(&later.id).await;
    shown_writing(&mut node, &tid, seq, failed(INVALID)).await;
    let again = a_turn(&mut node).await;
    assert!(carries_on(&again), "{:?}", again.message.text);
}

/// A fault before its harness wrote anything runs again with the message it
/// was handed, as it came: its harness never read it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_fault_before_its_harness_wrote_runs_again_with_its_own_message() {
    let scratch = Scratch::new("transient-own-message");
    let (_hub, mut client, mut node, thread, tid, _, _) = a_thread(&scratch).await;
    client.done("thread.send", json!({ "thread": thread, "text": "Build the release" }));
    let first = a_turn(&mut node).await;
    node.applied(&first.id).await;
    shown(&mut node, &tid, 1, failed("stream error: unexpected EOF")).await;
    let again = a_turn(&mut node).await;
    assert_eq!(again.message.text, "Build the release");
    assert!(again.message.id.starts_with("failed-"), "never joined by what waits: {}", again.message.id);
    node.applied(&again.id).await;
    shown(&mut node, &tid, 3, ended(TurnOutcome::Completed)).await;
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
    assert_eq!(row["queued"].as_array().map(Vec::len).unwrap_or(0), 0, "taken once: {row}");
    no_turn(&mut node).await;
}

/// bugs #55601: a turn the silence watchdog ended with nothing out of it
/// runs again with its own message, a bounded number of times in a row,
/// then fails with why.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_never_answered_runs_again_with_its_own_message_up_to_its_budget() {
    let scratch = Scratch::new("transient-silence");
    let (_hub, mut client, mut node, thread, tid, _, _) = a_thread(&scratch).await;
    client.done("thread.send", json!({ "thread": thread, "text": "Continue" }));
    let mut turn = a_turn(&mut node).await;
    let mut seq = 1;
    for n in 0..MOST {
        node.applied(&turn.id).await;
        shown(&mut node, &tid, seq, failed(SILENT)).await;
        seq += 2;
        turn = a_turn(&mut node).await;
        assert_eq!(turn.message.text, "Continue", "run again {}", n + 1);
    }
    let events = client.events();
    let ends = events_of(&events, "thread.turn_ended", &thread);
    assert!(ends.iter().any(|end| end.to_string().contains("its harness never answered") && end.to_string().contains(&format!("1 of {MOST}"))), "why is said: {ends:?}");
    node.applied(&turn.id).await;
    shown(&mut node, &tid, seq, failed(SILENT)).await;
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "failed", "{row}");
    assert!(row["last_turn"].to_string().contains("didn't respond for 10 min"), "{row}");
    no_turn(&mut node).await;
}

/// bugs #55601: a turn that went silent after it had begun fails, as
/// before: what it started may still be running.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_silent_after_it_began_is_not_run_again() {
    let scratch = Scratch::new("transient-silence-midway");
    let (_hub, mut client, mut node, thread, tid, _, _) = a_thread(&scratch).await;
    client.done("thread.send", json!({ "thread": thread, "text": "Build the release" }));
    let first = a_turn(&mut node).await;
    node.applied(&first.id).await;
    shown_writing(&mut node, &tid, 1, failed("Antigravity stopped responding for 10 min, so the turn was ended.")).await;
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "failed", "{row}");
    no_turn(&mut node).await;
}

/// The watchdog's words for a prompt nothing came back on.
const SILENT: &str = "Antigravity didn't respond for 10 min, so the turn was ended.";

/// A [`SILENT`] end, its prompt written into its harness's session or not.
fn silent(prompt_persisted: bool) -> TurnMark {
    TurnMark::Ended { outcome: TurnOutcome::Failed, error: Some(SILENT.into()), how: Some(TurnEnd::Failed), grant: None, prompt_persisted, turn_id: None }
}

/// A message in the thread's list, as the node puts a turn's opener or a
/// steer it accepted.
fn message_piece(thread: &ThreadId, seq: u64, text: &str) -> EntryFrame {
    EntryFrame {
        entry: Some(EntryBody::Message { from: MessageFrom::System { summary: None }, text: text.into(), mentions: Vec::new(), files: Vec::new(), via: None, in_app: false, via_from: None, sender_name: None, attached: None }),
        ..text_piece(thread, seq, seq, false, "")
    }
}

/// Runs again after a silence, blaming no provider.
fn carries_on_after_silence(turn: &StartTurn) -> bool {
    turn.message.text.contains("nothing came back") && turn.message.text.contains("Carry on") && !turn.message.text.contains("provider")
}

/// The pieces of a turn from `seq`: its opener, its start, work of its own
/// where it `worked`, and the steer it was sent. Answers the next seq.
async fn begun_and_steered(node: &mut StandIn, tid: &ThreadId, seq: u64, worked: bool) -> u64 {
    let mut pieces = vec![message_piece(tid, seq, "opener"), mark_piece(tid, seq + 1, started())];
    if worked {
        pieces.push(text_piece(tid, seq + 2, seq + 2, false, "Working on it"));
    }
    let next = seq + pieces.len() as u64;
    pieces.push(message_piece(tid, next, "Skip the docs"));
    for piece in pieces {
        node.send(&NodeFrame::Entry(piece)).await;
    }
    next + 1
}

/// Review 1 P2-1 (a) (#55971): a steer starts the watchdog over, so a turn
/// steered and then silent ends on the same words, maybe with its first
/// prompt persisted. The node's engine sends that steer again itself: the
/// hub runs nothing beside it, whether the turn had worked, had only been
/// opened, or was the hub's own carry-on.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_silent_after_a_steer_is_left_to_the_engine() {
    for (name, worked, persisted) in [("worked-persisted", true, true), ("worked", true, false), ("idle-persisted", false, true)] {
        let scratch = Scratch::new(&format!("silence-steer-{name}"));
        let (_hub, mut client, mut node, thread, tid, _, _) = a_thread(&scratch).await;
        client.done("thread.send", json!({ "thread": thread, "text": "Build the release" }));
        let first = a_turn(&mut node).await;
        node.applied(&first.id).await;
        let end = begun_and_steered(&mut node, &tid, 1, worked).await;
        node.send(&NodeFrame::Entry(mark_piece(&tid, end, silent(persisted)))).await;
        node.until("the end, acknowledged", |frame| acked(frame, &tid, end)).await;
        let row = at_rest(&mut client, &thread);
        assert_eq!(row["last_turn"]["how"], "failed", "{name}: {row}");
        no_turn(&mut node).await;
    }
}

/// #56225 m4: steered with nothing done and its prompt never written into the
/// session, the hub does run it again, with the turn's own message alone: the
/// engine sends the steer again itself, so each goes once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_idle_turn_steered_and_never_read_runs_again_with_its_own_message_alone() {
    let scratch = Scratch::new("silence-steer-idle");
    let (_hub, mut client, mut node, thread, tid, _, _) = a_thread(&scratch).await;
    client.done("thread.send", json!({ "thread": thread, "text": "Build the release" }));
    let first = a_turn(&mut node).await;
    node.applied(&first.id).await;
    let end = begun_and_steered(&mut node, &tid, 1, false).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, end, silent(false)))).await;
    node.until("the end, acknowledged", |frame| acked(frame, &tid, end)).await;
    let again = a_turn(&mut node).await;
    assert_eq!(again.message.text, "Build the release");
    node.applied(&again.id).await;
    shown(&mut node, &tid, end + 1, ended(TurnOutcome::Completed)).await;
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
    no_turn(&mut node).await;
}

/// The steer `thread`'s running turn is sent next, taken by its node.
async fn a_steer(node: &mut StandIn, tid: &ThreadId) -> String {
    let (id, text) = tokio::time::timeout(
        QUICK,
        node.until("a steer", |frame| match frame {
            HubFrame::Steer(steer) if steer.thread == *tid => Some((steer.id.clone(), steer.message.text.clone())),
            _ => None,
        }),
    )
    .await
    .expect("a steer in time");
    node.applied(&id).await;
    text
}

/// #56225 m2: the hub's nudge is only for the turn it is sent into, and the
/// engine drops it. A turn nudged and then silent has nobody else to run it
/// again, so the hub does, told of its end or reading it as it starts again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_silent_turn_only_nudged_carries_on() {
    for restart in [false, true] {
        let scratch = Scratch::new(&format!("silence-nudged-{restart}"));
        let dropped = scratch.dir.join("dropped-ends");
        std::fs::create_dir_all(&dropped).unwrap();
        let dropped_env = dropped.display().to_string();
        let (mut hub, mut client, mut node, thread, tid, node_id, key) = a_thread_with(&scratch, &[LEAST[0], ("PILL_HUB_TEST_DROP_END_MARKS", dropped_env.as_str())]).await;
        client.done("thread.send", json!({ "thread": thread, "text": "Build the release" }));
        let first = a_turn(&mut node).await;
        node.applied(&first.id).await;
        node.send(&NodeFrame::Entry(message_piece(&tid, 1, "Build the release"))).await;
        node.send(&NodeFrame::Entry(mark_piece(&tid, 2, started()))).await;
        node.until("the start, acknowledged", |frame| acked(frame, &tid, 2)).await;
        node.send(&NodeFrame::Quiet(QuietFrame { thread: tid.clone(), since: now_ms(), quiet_ms: 600_000, last_seq: 2 })).await;
        let nudge = a_steer(&mut node, &tid).await;
        node.send(&NodeFrame::Entry(message_piece(&tid, 3, &nudge))).await;
        if restart {
            std::fs::write(dropped.join(tid.as_str()), b"").unwrap();
        }
        node.send(&NodeFrame::Entry(mark_piece(&tid, 4, silent(true)))).await;
        node.until("the end, acknowledged", |frame| acked(frame, &tid, 4)).await;
        if restart {
            drop(node);
            hub.stop();
            hub.start_again();
            (node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
        }
        let again = a_turn(&mut node).await;
        assert!(carries_on_after_silence(&again), "restart {restart}: {:?}", again.message.text);
    }
}

/// #56225 m1: a message its harness never wrote into its session, and that the
/// hub no longer has in hand, was read by nobody. Its turn is not told to carry
/// on from a message the agent never saw: it fails, for all to see.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_silent_turn_whose_unread_message_is_lost_is_never_told_to_carry_on() {
    let scratch = Scratch::new("silence-unread-lost");
    let dropped = scratch.dir.join("dropped-ends");
    std::fs::create_dir_all(&dropped).unwrap();
    let dropped_env = dropped.display().to_string();
    let (mut hub, mut client, mut node, thread, tid, node_id, key) = a_thread_with(&scratch, &[LEAST[0], ("PILL_HUB_TEST_DROP_END_MARKS", dropped_env.as_str())]).await;
    client.done("thread.send", json!({ "thread": thread, "text": "Build the release" }));
    let first = a_turn(&mut node).await;
    node.applied(&first.id).await;
    std::fs::write(dropped.join(tid.as_str()), b"").unwrap();
    shown(&mut node, &tid, 1, silent(false)).await;
    drop(node);
    hub.stop();
    // As a hub from before it kept the message on disk left it.
    let db = rusqlite::Connection::open(hub.data.join("transcripts.db")).unwrap();
    assert_eq!(db.execute("UPDATE thread SET in_flight = '' WHERE thread = ?1 AND in_flight != ''", [tid.as_str()]).unwrap(), 1);
    drop(db);
    hub.start_again();
    let mut client = hub.client();
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "failed", "{row}");
    no_turn(&mut node).await;
}

/// #56225: a member steers while a run again waits its moment, so their words
/// go into the hub's carry-on, and that run too is never answered. Its harness
/// never read them, and they are nowhere else: the next run has them, once,
/// whether the thread's list showed them or not, told of that end or reading
/// it as the hub starts again. Written into its session, they are the
/// session's, and the next run is only told to carry on.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_members_words_in_a_carry_on_never_read_go_into_the_next_run() {
    for (name, listed, restart, persisted) in [("unlisted", false, false, false), ("listed", true, false, false), ("restart", true, true, false), ("persisted", true, false, true)] {
        let scratch = Scratch::new(&format!("silence-folded-{name}"));
        let dropped = scratch.dir.join("dropped-ends");
        std::fs::create_dir_all(&dropped).unwrap();
        let dropped_env = dropped.display().to_string();
        let (mut hub, mut client, mut node, thread, tid, node_id, key) = a_thread_with(&scratch, &[("PILL_HUB_RETRY_LEAST_MS", "1500"), ("PILL_HUB_TEST_DROP_END_MARKS", dropped_env.as_str())]).await;
        faulted_twice(&mut client, &mut node, &thread, &tid).await;
        run_again_waits(&mut client, &thread);
        client.done("thread.steer", json!({ "thread": thread, "text": "Skip the docs" }));
        let carried = a_turn(&mut node).await;
        assert!(carried.message.id.starts_with("again-") && carries_on(&carried), "{name}: {:?}", carried.message);
        assert_eq!(carried.message.text.matches("Skip the docs").count(), 1, "{name}: {:?}", carried.message.text);
        node.applied(&carried.id).await;
        let mut seq = 7;
        if listed {
            node.send(&NodeFrame::Entry(message_piece(&tid, seq, &carried.message.text))).await;
            seq += 1;
        }
        if restart {
            std::fs::write(dropped.join(tid.as_str()), b"").unwrap();
        }
        shown(&mut node, &tid, seq, silent(persisted)).await;
        if restart {
            drop(node);
            hub.stop();
            std::fs::remove_file(dropped.join(tid.as_str())).unwrap();
            hub.start_again();
            client = hub.client();
            (node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
        }
        let next = a_turn(&mut node).await;
        if persisted {
            assert!(carries_on_after_silence(&next) && !next.message.text.contains("Skip the docs"), "{name}: {:?}", next.message.text);
        } else {
            assert_eq!(next.message.text.matches("Skip the docs").count(), 1, "{name}: {:?}", next.message.text);
        }
        node.applied(&next.id).await;
        shown(&mut node, &tid, seq + 2, ended(TurnOutcome::Completed)).await;
        let row = at_rest(&mut client, &thread);
        assert_eq!(row["last_turn"]["how"], "completed", "{name}: {row}");
        assert!(queued_texts(&row).is_empty(), "{name}: {row}");
        no_turn(&mut node).await;
    }
}

/// #56225 m3: a turn whose message was listed while the one before it ran
/// shows none of its own, so a lone steer in it is no opener: it is left to
/// the engine, as any steered turn is.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_lone_steer_is_never_read_as_the_message_that_opened_the_turn() {
    let scratch = Scratch::new("silence-lone-steer");
    let (_hub, mut client, mut node, thread, tid, _, _) = a_thread(&scratch).await;
    client.done("thread.send", json!({ "thread": thread, "text": "Build the release" }));
    let first = a_turn(&mut node).await;
    node.applied(&first.id).await;
    // The next turn's message, listed before this one's end.
    node.send(&NodeFrame::Entry(mark_piece(&tid, 1, started()))).await;
    node.send(&NodeFrame::Entry(message_piece(&tid, 2, "Then tag it"))).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 3, ended(TurnOutcome::Completed)))).await;
    node.until("the end, acknowledged", |frame| acked(frame, &tid, 3)).await;
    at_rest(&mut client, &thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Then tag it" }));
    let second = a_turn(&mut node).await;
    node.applied(&second.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 4, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, &tid, 4)).await;
    client.done("thread.steer", json!({ "thread": thread, "text": "Skip the docs" }));
    let steer = a_steer(&mut node, &tid).await;
    assert_eq!(steer, "Skip the docs");
    node.send(&NodeFrame::Entry(message_piece(&tid, 5, &steer))).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 6, silent(true)))).await;
    node.until("the end, acknowledged", |frame| acked(frame, &tid, 6)).await;
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "failed", "{row}");
    no_turn(&mut node).await;
}

/// A turn whose message was shown by the one that failed on it before writes
/// none of its own: the first one in it is a steer. Steered and then silent,
/// it is left to the engine as any other; never steered, it carries on.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_run_again_shown_before_and_silent_after_a_steer_is_left_to_the_engine() {
    for steered in [true, false] {
        let scratch = Scratch::new(&format!("silence-shown-before-{steered}"));
        let (_hub, mut client, mut node, thread, tid, _, _) = a_thread(&scratch).await;
        client.done("thread.send", json!({ "thread": thread, "text": "Build the release" }));
        let (again, seq) = run_again_shown_before(&mut node, &tid).await;
        node.applied(&again.id).await;
        silent_run_again(&mut node, &tid, seq, steered).await;
        if steered {
            let row = at_rest(&mut client, &thread);
            assert_eq!(row["last_turn"]["how"], "failed", "{row}");
            no_turn(&mut node).await;
        } else {
            let carry_on = a_turn(&mut node).await;
            assert!(carries_on_after_silence(&carry_on), "{:?}", carry_on.message.text);
        }
    }
}

/// The first turn shows its message and fails on a passing fault with
/// nothing else written. Answers its run again, told that the message is
/// shown, and the next seq.
async fn run_again_shown_before(node: &mut StandIn, tid: &ThreadId) -> (StartTurn, u64) {
    let first = a_turn(node).await;
    node.applied(&first.id).await;
    node.send(&NodeFrame::Entry(message_piece(tid, 1, "Build the release"))).await;
    shown(node, tid, 2, failed(INVALID)).await;
    let again = a_turn(node).await;
    assert_eq!((again.message.text.as_str(), again.message.silent), ("Build the release", true));
    (again, 4)
}

/// The pieces from `seq` of a run again that shows no message of its own:
/// its start, the steer it was sent where `steered`, and a silent end, its
/// prompt persisted.
async fn silent_run_again(node: &mut StandIn, tid: &ThreadId, seq: u64, steered: bool) {
    node.send(&NodeFrame::Entry(mark_piece(tid, seq, started()))).await;
    let mut end = seq + 1;
    if steered {
        node.send(&NodeFrame::Entry(message_piece(tid, end, "Skip the docs"))).await;
        end += 1;
    }
    node.send(&NodeFrame::Entry(mark_piece(tid, end, silent(true)))).await;
    node.until("the end, acknowledged", |frame| acked(frame, tid, end)).await;
}

/// Review 1 P2-1 (b): the hub's own carry-on, never answered, runs again;
/// one that worked and was steered first does not.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_carry_on_never_answered_runs_again_unless_it_was_steered() {
    let scratch = Scratch::new("silence-carry-on");
    let (_hub, mut client, mut node, thread, tid, _, _) = a_thread(&scratch).await;
    client.done("thread.send", json!({ "thread": thread, "text": "Build the release" }));
    let first = a_turn(&mut node).await;
    node.applied(&first.id).await;
    shown_writing(&mut node, &tid, 1, failed("502 Bad Gateway")).await;
    let carry_on = a_turn(&mut node).await;
    assert!(carries_on(&carry_on), "{:?}", carry_on.message.text);
    node.applied(&carry_on.id).await;
    shown(&mut node, &tid, 4, silent(false)).await;
    let again = a_turn(&mut node).await;
    assert!(carries_on_after_silence(&again), "{:?}", again.message.text);

    node.applied(&again.id).await;
    let end = begun_and_steered(&mut node, &tid, 6, true).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, end, silent(true)))).await;
    node.until("the end, acknowledged", |frame| acked(frame, &tid, end)).await;
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "failed", "{row}");
    no_turn(&mut node).await;
}

/// Review 1 P2-1 (c): a silent turn whose message its harness wrote into
/// its session runs again told to carry on, never with that message.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_silent_turn_with_its_prompt_persisted_carries_on() {
    let scratch = Scratch::new("silence-persisted");
    let (_hub, mut client, mut node, thread, tid, _, _) = a_thread(&scratch).await;
    client.done("thread.send", json!({ "thread": thread, "text": "Build the release" }));
    let first = a_turn(&mut node).await;
    node.applied(&first.id).await;
    node.send(&NodeFrame::Entry(message_piece(&tid, 1, "Build the release"))).await;
    shown(&mut node, &tid, 2, silent(true)).await;
    let again = a_turn(&mut node).await;
    assert!(carries_on_after_silence(&again), "{:?}", again.message.text);
    assert!(!again.message.text.contains("Build the release"), "{:?}", again.message.text);
    node.applied(&again.id).await;
    shown(&mut node, &tid, 4, ended(TurnOutcome::Completed)).await;
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
    no_turn(&mut node).await;
}

/// How the turn of [`untold_silence`] stood as it went silent.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Untold {
    Unanswered,
    Persisted,
    CarryOn,
    SteeredAfterWork,
    /// Run again with a message shown before, then steered or not.
    ShownBefore,
    ShownBeforeSteered,
}

const UNTOLD: [Untold; 6] = [Untold::Unanswered, Untold::Persisted, Untold::CarryOn, Untold::SteeredAfterWork, Untold::ShownBefore, Untold::ShownBeforeSteered];

/// A silent end that never reaches the runner
/// (`PILL_HUB_TEST_DROP_END_MARKS`), read first by a reconcile
/// (`settle_untold_end`) as its node comes back, or as the hub starts again.
async fn untold_silence(name: &str, how: Untold, restart: bool) {
    let scratch = Scratch::new(name);
    let dropped = scratch.dir.join("dropped-ends");
    std::fs::create_dir_all(&dropped).unwrap();
    let dropped_env = dropped.display().to_string();
    let (mut hub, mut client, mut node, thread, tid, node_id, key) = a_thread_with(&scratch, &[LEAST[0], ("PILL_HUB_TEST_DROP_END_MARKS", dropped_env.as_str())]).await;
    client.done("thread.send", json!({ "thread": thread, "text": "Build the release" }));
    let shown_before = matches!(how, Untold::ShownBefore | Untold::ShownBeforeSteered);
    let (mut turn, mut seq) = if shown_before { run_again_shown_before(&mut node, &tid).await } else { (a_turn(&mut node).await, 1) };
    node.applied(&turn.id).await;
    if how == Untold::CarryOn {
        shown_writing(&mut node, &tid, seq, failed("502 Bad Gateway")).await;
        seq += 3;
        turn = a_turn(&mut node).await;
        assert!(carries_on(&turn), "{:?}", turn.message.text);
        node.applied(&turn.id).await;
    }
    std::fs::write(dropped.join(tid.as_str()), b"").unwrap();
    if how == Untold::SteeredAfterWork {
        let end = begun_and_steered(&mut node, &tid, seq, true).await;
        node.send(&NodeFrame::Entry(mark_piece(&tid, end, silent(true)))).await;
        node.until("the end, acknowledged", |frame| acked(frame, &tid, end)).await;
    } else if shown_before {
        silent_run_again(&mut node, &tid, seq, how == Untold::ShownBeforeSteered).await;
    } else {
        shown(&mut node, &tid, seq, silent(how == Untold::Persisted)).await;
    }
    drop(node);
    if restart {
        hub.stop();
        hub.start_again();
        client = hub.client();
    }
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    if matches!(how, Untold::SteeredAfterWork | Untold::ShownBeforeSteered) {
        let row = at_rest(&mut client, &thread);
        assert_eq!(row["last_turn"]["how"], "failed", "{how:?} restart {restart}: {row}");
        no_turn(&mut node).await;
    } else {
        let again = a_turn(&mut node).await;
        if how == Untold::Unanswered {
            // Its harness never read the message: run again with it, as when
            // that end is told.
            assert_eq!(again.message.text, "Build the release", "{how:?} restart {restart}");
        } else {
            assert!(carries_on_after_silence(&again), "{how:?} restart {restart}: {:?}", again.message.text);
        }
        assert_eq!(client.thread(&thread).0["state"], "running", "{how:?} restart {restart}");
    }
}

/// Review 1 P2-1 (d), Step 3 M4 (#55987): a reconcile runs a silent turn
/// again on the same terms as when its end is told.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_untold_silence_runs_again_on_the_same_terms_as_a_told_one() {
    for how in UNTOLD {
        untold_silence(&format!("silence-untold-{how:?}"), how, false).await;
    }
}

/// The same read by a hub that started again, with nothing left in memory.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_silence_untold_as_the_hub_restarted_runs_again_on_the_same_terms() {
    for how in UNTOLD {
        untold_silence(&format!("silence-restart-{how:?}"), how, true).await;
    }
}

/// What no fresh process changes fails at once, as before; so does a
/// turn someone stopped, whatever its harness said last.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_permanent_error_or_a_stopped_turn_is_not_run_again() {
    let scratch = Scratch::new("transient-permanent");
    let (_hub, mut client, mut node, thread, tid, _, _) = a_thread(&scratch).await;
    client.done("thread.send", json!({ "thread": thread, "text": "Build the release" }));
    let first = a_turn(&mut node).await;
    node.applied(&first.id).await;
    let key = "API key not valid. Please pass a valid API key. (INVALID_ARGUMENT)";
    shown_writing(&mut node, &tid, 1, failed(key)).await;
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "failed", "{row}");
    no_turn(&mut node).await;

    client.done("thread.send", json!({ "thread": thread, "text": "And the notes" }));
    let next = a_turn(&mut node).await;
    node.applied(&next.id).await;
    shown_writing(&mut node, &tid, 4, failed("Request contains an invalid argument: the input context is too long")).await;
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "failed", "{row}");
    no_turn(&mut node).await;

    // Stopped: it stays stopped.
    client.done("thread.send", json!({ "thread": thread, "text": "And the changelog" }));
    let last = a_turn(&mut node).await;
    node.applied(&last.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 7, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, &tid, 7)).await;
    client.done("thread.interrupt", json!({ "thread": thread }));
    tokio::time::timeout(QUICK, node.until("the stop", |frame| matches!(frame, HubFrame::Interrupt(_)).then_some(())))
        .await
        .expect("the stop in time");
    node.send(&NodeFrame::Entry(mark_piece(&tid, 8, failed(INVALID)))).await;
    node.until("the end, acknowledged", |frame| acked(frame, &tid, 8)).await;
    let row = at_rest(&mut client, &thread);
    assert_ne!(row["last_turn"]["how"], "completed", "{row}");
    no_turn(&mut node).await;
}

/// A member steering a turn that was run again gives it the whole budget
/// again: the person is back at it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_members_steer_gives_the_whole_budget_again() {
    let scratch = Scratch::new("transient-steer");
    let (_hub, mut client, mut node, thread, tid, _, _) = a_thread(&scratch).await;
    client.done("thread.send", json!({ "thread": thread, "text": "Build the release" }));
    let mut turn = a_turn(&mut node).await;
    let mut seq = 1;
    for _ in 0..MOST {
        node.applied(&turn.id).await;
        shown_writing(&mut node, &tid, seq, failed(INVALID)).await;
        seq += 3;
        turn = a_turn(&mut node).await;
        assert!(carries_on(&turn), "{:?}", turn.message.text);
    }
    // The last run again, begun; the member steers it.
    node.applied(&turn.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, seq, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, &tid, seq)).await;
    client.done("thread.steer", json!({ "thread": thread, "text": "Skip the docs" }));
    let steer = node
        .until("the member's steer", |frame| match frame {
            HubFrame::Steer(steer) if steer.thread == tid => Some(steer.id.clone()),
            _ => None,
        })
        .await;
    node.applied(&steer).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, seq + 1, failed(INVALID)))).await;
    node.until("the end, acknowledged", |frame| acked(frame, &tid, seq + 1)).await;
    // Past its budget, and yet run again: the steer started the count over.
    let again = a_turn(&mut node).await;
    assert!(carries_on(&again), "{:?}", again.message.text);
}

/// B69 reconcile: the count is kept on disk. A hub restarted while a
/// faulting turn runs again goes on from it, never from nothing: past its
/// budget, it fails, however the restart fell.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restart_keeps_the_count_and_the_budget_holds() {
    let scratch = Scratch::new("transient-restart");
    let (mut hub, mut client, mut node, thread, tid, node_id, key) = a_thread(&scratch).await;
    client.done("thread.send", json!({ "thread": thread, "text": "Build the release" }));
    let mut turn = a_turn(&mut node).await;
    let mut seq = 1;
    for _ in 0..MOST - 1 {
        node.applied(&turn.id).await;
        shown_writing(&mut node, &tid, seq, failed(INVALID)).await;
        seq += 3;
        turn = a_turn(&mut node).await;
        assert!(carries_on(&turn), "{:?}", turn.message.text);
    }
    // The last run again but one, begun on the node: the hub restarts.
    node.applied(&turn.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, seq, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, &tid, seq)).await;
    drop(node);
    hub.stop();
    hub.start_again();
    let mut client = hub.client();
    let (mut node, _) = StandIn::welcomed_live(&hub.address(), &node_id, &key, std::slice::from_ref(&tid)).await;
    // It faults again: the last run again.
    node.send(&NodeFrame::Entry(mark_piece(&tid, seq + 1, failed(INVALID)))).await;
    node.until("the end, acknowledged", |frame| acked(frame, &tid, seq + 1)).await;
    seq += 2;
    let last = a_turn(&mut node).await;
    assert!(carries_on(&last), "{:?}", last.message.text);
    node.applied(&last.id).await;
    shown_writing(&mut node, &tid, seq, failed(INVALID)).await;
    // Past its budget, across the restart: it fails.
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "failed", "{row}");
    assert!(row["last_turn"].to_string().contains(INVALID), "{row}");
    no_turn(&mut node).await;
}

/// B69 reconcile: a hub restarted after a faulting turn was cut, before its
/// run again began, has lost the carry-on it held in memory. The turn is
/// neither ended for the fault it already ran again from, nor left with
/// nothing to say: it is told to carry on again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restart_before_the_run_again_began_carries_on_and_ends_nothing() {
    let scratch = Scratch::new("transient-restart-carry");
    let (mut hub, mut client, mut node, thread, tid, node_id, key) = a_thread(&scratch).await;
    client.done("thread.send", json!({ "thread": thread, "text": "Build the release" }));
    let first = a_turn(&mut node).await;
    node.applied(&first.id).await;
    shown_writing(&mut node, &tid, 1, failed(INVALID)).await;
    // The run again is sent; the node never takes it, and the hub restarts.
    let again = a_turn(&mut node).await;
    assert!(carries_on(&again), "{:?}", again.message.text);
    drop(node);
    hub.stop();
    hub.start_again();
    let mut client2 = hub.client();
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let carried = a_turn(&mut node).await;
    assert!(carries_on(&carried), "{:?}", carried.message.text);
    assert_eq!(carried.message.id, again.message.id, "the carry-on restored under its own id");
    assert_eq!(carried.id, again.id, "the same frame: a node that took it already does it once");
    assert_eq!(client2.thread(&thread).0["state"], "running", "not ended for the fault it ran again from");
    node.applied(&carried.id).await;
    shown(&mut node, &tid, 4, ended(TurnOutcome::Completed)).await;
    let row = at_rest(&mut client2, &thread);
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
    drop(client);
}

/// B69 reconcile: its node going away and coming back before the run again
/// began ends nothing either, and does not run it again twice.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_node_back_before_the_run_again_began_ends_nothing() {
    let scratch = Scratch::new("transient-node-back");
    let (hub, mut client, mut node, thread, tid, node_id, key) = a_thread(&scratch).await;
    client.done("thread.send", json!({ "thread": thread, "text": "Build the release" }));
    let first = a_turn(&mut node).await;
    node.applied(&first.id).await;
    shown_writing(&mut node, &tid, 1, failed(INVALID)).await;
    let again = a_turn(&mut node).await;
    assert!(carries_on(&again), "{:?}", again.message.text);
    drop(node);
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let resent = a_turn(&mut node).await;
    assert!(carries_on(&resent), "{:?}", resent.message.text);
    assert_eq!(client.thread(&thread).0["state"], "running", "not ended for the fault it ran again from");
    node.applied(&resent.id).await;
    shown(&mut node, &tid, 4, ended(TurnOutcome::Completed)).await;
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
    let events = client.events();
    let cuts = events_of(&events, "thread.turn_ended", &thread).iter().filter(|end| end.to_string().contains("passing error")).count();
    assert_eq!(cuts, 1, "run again once for the one fault");
}

fn queued_texts(row: &serde_json::Value) -> Vec<String> {
    row["queued"].as_array().cloned().unwrap_or_default().iter().map(|m| m["text"].as_str().unwrap_or_default().to_owned()).collect()
}

/// Review 1, P2-1 (a): a member steers after a fault was run again, before
/// the run again began on its node, and the node goes and comes back. The
/// steer starts the count over but keeps the end it was run again from:
/// the turn carries on, never ended for that end.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_steer_before_the_run_again_began_then_a_reconnect_ends_nothing() {
    let scratch = Scratch::new("transient-steer-reconnect");
    let (hub, mut client, mut node, thread, tid, node_id, key) = a_thread(&scratch).await;
    client.done("thread.send", json!({ "thread": thread, "text": "Build the release" }));
    let first = a_turn(&mut node).await;
    node.applied(&first.id).await;
    shown_writing(&mut node, &tid, 1, failed(INVALID)).await;
    let again = a_turn(&mut node).await;
    assert!(carries_on(&again), "{:?}", again.message.text);
    client.done("thread.steer", json!({ "thread": thread, "text": "Skip the docs" }));
    tokio::time::sleep(Duration::from_millis(300)).await;
    drop(node);
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let resent = a_turn(&mut node).await;
    assert!(carries_on(&resent), "{:?}", resent.message.text);
    let row = client.thread(&thread).0;
    assert_eq!(row["state"], "running", "not ended for the fault it ran again from: {row}");
    node.applied(&resent.id).await;
    shown(&mut node, &tid, 4, ended(TurnOutcome::Completed)).await;
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
    let events = client.events();
    let failed_ends: Vec<_> = events_of(&events, "thread.turn_ended", &thread).into_iter().filter(|end| end.to_string().contains("\"failed\"")).collect();
    assert!(failed_ends.is_empty(), "never ended as failed: {failed_ends:?}");
}

/// Review 1, P2-1 (b): a member steers the run again while it runs, and its
/// node restarts under it (its live turns gone). The node's cut carries the
/// turn on; the steer having started the count over, the end it was run
/// again from is still known, and nothing ends the turn for it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_steer_during_the_run_again_then_a_node_restart_ends_nothing() {
    let scratch = Scratch::new("transient-steer-node-restart");
    let (hub, mut client, mut node, thread, tid, node_id, key) = a_thread(&scratch).await;
    client.done("thread.send", json!({ "thread": thread, "text": "Build the release" }));
    let first = a_turn(&mut node).await;
    node.applied(&first.id).await;
    shown_writing(&mut node, &tid, 1, failed(INVALID)).await;
    let again = a_turn(&mut node).await;
    assert!(carries_on(&again), "{:?}", again.message.text);
    node.applied(&again.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 4, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, &tid, 4)).await;
    client.done("thread.steer", json!({ "thread": thread, "text": "Skip the docs" }));
    let steer = node
        .until("the member's steer", |frame| match frame {
            HubFrame::Steer(steer) if steer.thread == tid => Some(steer.id.clone()),
            _ => None,
        })
        .await;
    node.applied(&steer).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    // The node restarts: the turn is live there no longer.
    drop(node);
    let (mut node, _) = StandIn::welcomed_live(&hub.address(), &node_id, &key, &[]).await;
    let carried = a_turn(&mut node).await;
    let row = client.thread(&thread).0;
    assert_eq!(row["state"], "running", "carried on, not ended: {row}");
    node.applied(&carried.id).await;
    shown(&mut node, &tid, 5, ended(TurnOutcome::Completed)).await;
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
    // The fault's cut, the node's cut, and the carry-on's end: nothing
    // else ended a turn on the way (a stray end for the fault's own end
    // would be one more).
    let events = client.events();
    let ends = events_of(&events, "thread.turn_ended", &thread);
    assert_eq!(ends.len(), 3, "{ends:?}");
}

/// Review 1, P2-2: the first run again goes at once; the 2nd and 3rd wait
/// the hub's least wait, doubled, before they are handed over, the thread
/// running (keeping its room) meanwhile.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn runs_again_after_the_first_wait_a_moment_holding_the_room() {
    let scratch = Scratch::new("transient-wait");
    // A least wait long enough that "at once" has room on a loaded runner.
    let (_hub, mut client, mut node, thread, tid, _, _) = a_thread_with(&scratch, &[("PILL_HUB_RETRY_LEAST_MS", "2500")]).await;
    client.done("thread.send", json!({ "thread": thread, "text": "Build the release" }));
    let first = a_turn(&mut node).await;
    node.applied(&first.id).await;
    let faulted = Instant::now();
    shown_writing(&mut node, &tid, 1, failed(INVALID)).await;
    let again = a_turn(&mut node).await;
    assert!(faulted.elapsed() < Duration::from_millis(2_000), "the first at once: {:?}", faulted.elapsed());
    node.applied(&again.id).await;

    let faulted = Instant::now();
    shown_writing(&mut node, &tid, 4, failed(INVALID)).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let row = client.thread(&thread).0;
    assert_eq!(row["state"], "running", "it keeps its room while it waits: {row}");
    let second = a_turn(&mut node).await;
    let waited = faulted.elapsed();
    assert!(carries_on(&second), "{:?}", second.message.text);
    assert!(waited >= Duration::from_millis(2_500), "the second waits the least wait: {waited:?}");
    node.applied(&second.id).await;

    let faulted = Instant::now();
    shown_writing(&mut node, &tid, 7, failed(INVALID)).await;
    let third = a_turn(&mut node).await;
    let waited = faulted.elapsed();
    assert!(carries_on(&third), "{:?}", third.message.text);
    assert!(waited >= Duration::from_millis(5_000), "the third waits it doubled: {waited:?}");
    node.applied(&third.id).await;
    shown(&mut node, &tid, 10, ended(TurnOutcome::Completed)).await;
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
}

/// How Antigravity ends a turn whose session it could not open: its call to
/// Google's Cloud Code API cut on the way, as in an outage of its network.
const CCPA_RESET: &str = r#"harness protocol error: session/new: Internal error (code -32603): {"details":"Network connection failed to CCPA API: [Errno 104] Connection reset by peer"}"#;

/// A provider fault's runs again wait their own time
/// (`PILL_HUB_TRANSIENT_RESUME_MS`), never the hub's least wait, so an outage
/// of a few minutes does not spend them in seconds.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_provider_outage_is_waited_out_apart_from_the_least_wait() {
    let scratch = Scratch::new("transient-provider-wait");
    let (_hub, mut client, mut node, thread, tid, _, _) = a_thread_with(&scratch, &[("PILL_HUB_RETRY_LEAST_MS", "50"), ("PILL_HUB_TRANSIENT_RESUME_MS", "2500")]).await;
    client.done("thread.send", json!({ "thread": thread, "text": "Build the release" }));
    let first = a_turn(&mut node).await;
    node.applied(&first.id).await;
    let faulted = Instant::now();
    shown(&mut node, &tid, 1, failed(CCPA_RESET)).await;
    let again = a_turn(&mut node).await;
    assert!(faulted.elapsed() < Duration::from_millis(2_000), "the first at once: {:?}", faulted.elapsed());
    node.applied(&again.id).await;

    let faulted = Instant::now();
    shown(&mut node, &tid, 3, failed(CCPA_RESET)).await;
    let second = a_turn(&mut node).await;
    let waited = faulted.elapsed();
    assert!(waited >= Duration::from_millis(2_500), "the second waits the provider's wait: {waited:?}");
    assert_eq!(second.message.text, "Build the release", "with its own message");
    node.applied(&second.id).await;
    shown(&mut node, &tid, 5, ended(TurnOutcome::Completed)).await;
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
}

/// An MCP server that failed to start, and an agent's own process lost, are
/// no provider's outage: their runs again wait the hub's least wait alone,
/// however long a provider's fault waits.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_fault_that_is_no_providers_never_waits_as_long_as_an_outage() {
    const LOST: &str = "Antigravity ended the turn on a provider error: Agent connection was lost and could not be re-established: process exited";
    for (name, error) in [("mcp", mcp_said("EOF")), ("lost", LOST.to_owned())] {
        let scratch = Scratch::new(&format!("transient-no-outage-{name}"));
        let (_hub, mut client, mut node, thread, tid, _, _) = a_thread_with(&scratch, &[("PILL_HUB_RETRY_LEAST_MS", "50"), ("PILL_HUB_TRANSIENT_RESUME_MS", "60000")]).await;
        client.done("thread.send", json!({ "thread": thread, "text": "Build the release" }));
        let mut turn = a_turn(&mut node).await;
        let mut seq = 1;
        for n in 0..MOST {
            node.applied(&turn.id).await;
            let faulted = Instant::now();
            shown(&mut node, &tid, seq, failed(&error)).await;
            seq += 2;
            turn = a_turn(&mut node).await;
            assert!(faulted.elapsed() < Duration::from_secs(5), "{name}, run again {}: {:?}", n + 1, faulted.elapsed());
        }
        node.applied(&turn.id).await;
        shown(&mut node, &tid, seq, ended(TurnOutcome::Completed)).await;
        let row = at_rest(&mut client, &thread);
        assert_eq!(row["last_turn"]["how"], "completed", "{name}: {row}");
    }
}

/// Anthropic's refusal of a history with a tool call left without its
/// result, as Claude Code reports it.
const HISTORY_REFUSED: &str = r#"API Error: 400 {"type":"error","error":{"type":"invalid_request_error","message":"messages.4: `tool_use` ids were found without `tool_result` blocks immediately after: toolu_01A. Each `tool_use` block must have a corresponding `tool_result` block in the next message."}}"#;

/// #4032 P2-1: a refused history runs again on its first hit, and its 2nd
/// run again goes at once too, never after the hub's least wait: the wait
/// changes nothing, the engine's fresh session after two does. Why is said
/// as the history refused.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refused_history_runs_again_at_once_each_time_and_ends_well() {
    let scratch = Scratch::new("transient-history");
    let (_hub, mut client, mut node, thread, tid, _, _) = a_thread_with(&scratch, &[("PILL_HUB_RETRY_LEAST_MS", "5000")]).await;
    client.done("thread.send", json!({ "thread": thread, "text": "Build the release" }));
    let first = a_turn(&mut node).await;
    node.applied(&first.id).await;
    let refused = Instant::now();
    shown_writing(&mut node, &tid, 1, failed(HISTORY_REFUSED)).await;
    let again = a_turn(&mut node).await;
    assert!(refused.elapsed() < Duration::from_millis(4_000), "the first at once: {:?}", refused.elapsed());
    assert!(carries_on(&again), "{:?}", again.message.text);
    node.applied(&again.id).await;

    let refused = Instant::now();
    shown_writing(&mut node, &tid, 4, failed(HISTORY_REFUSED)).await;
    let second = a_turn(&mut node).await;
    assert!(refused.elapsed() < Duration::from_millis(4_000), "the second at once too: {:?}", refused.elapsed());
    assert!(carries_on(&second), "{:?}", second.message.text);
    let events = client.events();
    let ends = events_of(&events, "thread.turn_ended", &thread);
    assert!(
        ends.iter().any(|end| end.to_string().contains("refused this session's history") && end.to_string().contains(&format!("2 of {MOST}"))),
        "why is said: {ends:?}"
    );

    // The engine's fresh session gets past it.
    node.applied(&second.id).await;
    shown(&mut node, &tid, 7, ended(TurnOutcome::Completed)).await;
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
    no_turn(&mut node).await;
}

/// The node's own Cloud Code proxy refusing a process still on an account
/// its Antigravity lease was moved off, as agy streams it.
const ROTATED: &str = "Antigravity ended the turn on a provider error: \u{26a0} request failed (code 502): Antigravity leased grant rotated on node.";

/// Told to carry on after its node's lease moved, blaming no provider.
fn carries_on_after_rotation(turn: &StartTurn) -> bool {
    turn.message.text.contains("Antigravity lease moved to another account") && turn.message.text.contains("Carry on") && !turn.message.text.contains("provider")
}

/// A turn whose node's lease moved to another account under it runs again at
/// once, never after the hub's least wait: a fresh process reads the lease
/// held now. A long turn may meet one rotation after another; each run that
/// wrote first starts the count again, so they never spend it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_on_a_rotated_out_lease_runs_again_at_once_however_often_it_works_on() {
    let scratch = Scratch::new("transient-rotated");
    let (_hub, mut client, mut node, thread, tid, _, _) = a_thread_with(&scratch, &[("PILL_HUB_RETRY_LEAST_MS", "60000")]).await;
    client.done("thread.send", json!({ "thread": thread, "text": "Build the release" }));
    let mut turn = a_turn(&mut node).await;
    let mut seq = 1;
    for n in 0..MOST + 2 {
        node.applied(&turn.id).await;
        let rotated = Instant::now();
        shown_writing(&mut node, &tid, seq, failed(ROTATED)).await;
        seq += 3;
        turn = a_turn(&mut node).await;
        assert!(rotated.elapsed() < Duration::from_secs(5), "rotation {}: {:?}", n + 1, rotated.elapsed());
        assert!(carries_on_after_rotation(&turn), "rotation {}: {:?}", n + 1, turn.message.text);
    }
    let events = client.events();
    let ends = events_of(&events, "thread.turn_ended", &thread);
    assert!(ends.iter().any(|end| end.to_string().contains("lease moved to another account") && end.to_string().contains(&format!("1 of {MOST}"))), "why is said: {ends:?}");
    node.applied(&turn.id).await;
    shown(&mut node, &tid, seq, ended(TurnOutcome::Completed)).await;
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
    no_turn(&mut node).await;
}

/// Runs again that write nothing before the same refusal are bounded: at
/// once each time, and past the budget the turn fails with why.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_rotated_out_lease_met_again_with_nothing_written_is_bounded() {
    let scratch = Scratch::new("transient-rotated-loop");
    let (_hub, mut client, mut node, thread, tid, _, _) = a_thread_with(&scratch, &[("PILL_HUB_RETRY_LEAST_MS", "60000")]).await;
    client.done("thread.send", json!({ "thread": thread, "text": "Build the release" }));
    let first = a_turn(&mut node).await;
    node.applied(&first.id).await;
    shown_writing(&mut node, &tid, 1, failed(ROTATED)).await;
    let mut seq = 4;
    for n in 0..MOST {
        let turn = a_turn(&mut node).await;
        assert!(carries_on_after_rotation(&turn), "run again {}: {:?}", n + 1, turn.message.text);
        node.applied(&turn.id).await;
        shown(&mut node, &tid, seq, failed(ROTATED)).await;
        seq += 2;
    }
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "failed", "{row}");
    assert!(row["last_turn"].to_string().contains("rotated on node"), "{row}");
    no_turn(&mut node).await;
}

/// As agy really ends: the refusal streamed as its reply, the error saying
/// it in an envelope of its own. Those words are nothing written, so a run
/// again that only streams them is bounded all the same.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_streamed_refusal_of_a_rotated_out_lease_is_bounded_whatever_wraps_it() {
    const SAID: &str = "\u{26a0} request failed (code 502): Antigravity leased grant rotated on node.";
    let wrapped = format!("Antigravity ended the turn on a provider error: HTTP 410 UNAVAILABLE \u{2014} {SAID}\nError 410, Message: {SAID}, Status: UNAVAILABLE");
    let scratch = Scratch::new("transient-rotated-streamed");
    let (_hub, mut client, mut node, thread, tid, _, _) = a_thread_with(&scratch, &[("PILL_HUB_RETRY_LEAST_MS", "60000")]).await;
    client.done("thread.send", json!({ "thread": thread, "text": "Build the release" }));
    let first = a_turn(&mut node).await;
    node.applied(&first.id).await;
    shown_writing(&mut node, &tid, 1, failed(&wrapped)).await;
    let mut seq = 4;
    for n in 0..MOST {
        let turn = a_turn(&mut node).await;
        assert!(carries_on_after_rotation(&turn), "run again {}: {:?}", n + 1, turn.message.text);
        node.applied(&turn.id).await;
        node.send(&NodeFrame::Entry(mark_piece(&tid, seq, started()))).await;
        node.send(&NodeFrame::Entry(text_piece(&tid, seq + 1, seq, false, SAID))).await;
        node.send(&NodeFrame::Entry(mark_piece(&tid, seq + 2, failed(&wrapped)))).await;
        node.until("the end, acknowledged", |frame| acked(frame, &tid, seq + 2)).await;
        seq += 3;
    }
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "failed", "{row}");
    no_turn(&mut node).await;
}

/// A rotation between a provider's own faults, however much its run wrote,
/// gives them none of their runs again back, nor uses one up.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_rotation_leaves_the_budget_of_provider_faults_as_it_was() {
    let scratch = Scratch::new("transient-rotated-between");
    let (_hub, mut client, mut node, thread, tid, _, _) = a_thread(&scratch).await;
    client.done("thread.send", json!({ "thread": thread, "text": "Build the release" }));
    let mut turn = a_turn(&mut node).await;
    let mut seq = 1;
    for error in ["502 Bad Gateway", "502 Bad Gateway", ROTATED, "502 Bad Gateway", "502 Bad Gateway"] {
        node.applied(&turn.id).await;
        shown_writing(&mut node, &tid, seq, failed(error)).await;
        seq += 3;
        turn = a_turn(&mut node).await;
        let told = if error == ROTATED { carries_on_after_rotation(&turn) } else { carries_on(&turn) };
        assert!(told, "after {error} at {seq}: {:?}", turn.message.text);
    }
    node.applied(&turn.id).await;
    shown_writing(&mut node, &tid, seq, failed("502 Bad Gateway")).await;
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "failed", "past its provider's budget: {row}");
    no_turn(&mut node).await;
}

/// #4032 Step 4 (Review 1, M5): a refused history its harness never read
/// runs again with its own message each time, at once (never the hub's
/// least wait), and past the budget fails with the provider's words, its
/// message waiting at the head of the queue, never lost.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refused_history_never_read_runs_again_with_its_own_message_and_past_its_budget_waits() {
    let scratch = Scratch::new("transient-history-unread");
    let (_hub, mut client, mut node, thread, tid, _, _) = a_thread_with(&scratch, &[("PILL_HUB_RETRY_LEAST_MS", "5000")]).await;
    client.done("thread.send", json!({ "thread": thread, "text": "Build the release" }));
    let mut turn = a_turn(&mut node).await;
    let mut seq = 1;
    for n in 0..MOST {
        node.applied(&turn.id).await;
        let refused = Instant::now();
        shown(&mut node, &tid, seq, failed(HISTORY_REFUSED)).await;
        seq += 2;
        turn = a_turn(&mut node).await;
        assert!(refused.elapsed() < Duration::from_millis(4_000), "run again {} at once: {:?}", n + 1, refused.elapsed());
        assert_eq!(turn.message.text, "Build the release", "run again {} with its own message", n + 1);
        assert!(turn.message.id.starts_with("failed-"), "never joined by what waits: {}", turn.message.id);
    }
    node.applied(&turn.id).await;
    shown(&mut node, &tid, seq, failed(HISTORY_REFUSED)).await;
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "failed", "{row}");
    assert!(row["last_turn"].to_string().contains("were found without"), "the provider's words: {row}");
    assert_eq!(queued_texts(&row), ["Build the release"], "kept: {row}");
    no_turn(&mut node).await;
}

/// Review 1, P2-2: a stop while a run again waits ends the turn there and
/// then: nothing runs on the node, and the carry-on never goes out.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_while_a_run_again_waits_ends_it_and_sends_nothing() {
    let scratch = Scratch::new("transient-wait-stop");
    let (_hub, mut client, mut node, thread, tid, _, _) = a_thread_with(&scratch, &[("PILL_HUB_RETRY_LEAST_MS", "3000")]).await;
    client.done("thread.send", json!({ "thread": thread, "text": "Build the release" }));
    let first = a_turn(&mut node).await;
    node.applied(&first.id).await;
    shown_writing(&mut node, &tid, 1, failed(INVALID)).await;
    let again = a_turn(&mut node).await;
    node.applied(&again.id).await;
    shown_writing(&mut node, &tid, 4, failed(INVALID)).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    client.done("thread.interrupt", json!({ "thread": thread }));
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "interrupted", "{row}");
    tokio::time::sleep(Duration::from_millis(3_000)).await;
    no_turn(&mut node).await;
}

/// Review 1, M4: a run once more after a refused sign-in that then faults
/// and is run again stays a run once more: refused again before its
/// harness wrote anything, it fails, never runs once more a second time.
/// The fault's run again gives no fresh run once more of its own (B110:
/// only a run that wrote before it was refused again does).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_fault_between_two_refused_sign_ins_does_not_give_another_run_once_more() {
    let scratch = Scratch::new("transient-signin");
    let (_hub, mut client, mut node, thread, tid, _, _) = a_thread(&scratch).await;
    client.done("thread.send", json!({ "thread": thread, "text": "Build the release" }));
    let first = a_turn(&mut node).await;
    node.applied(&first.id).await;
    shown_writing(&mut node, &tid, 1, failed(REFUSED)).await;
    let once_more = a_turn(&mut node).await;
    assert!(once_more.message.text.contains("refused a sign-in"), "{:?}", once_more.message.text);
    node.applied(&once_more.id).await;
    shown_writing(&mut node, &tid, 4, failed(INVALID)).await;
    let again = a_turn(&mut node).await;
    assert!(carries_on(&again), "{:?}", again.message.text);
    node.applied(&again.id).await;
    shown(&mut node, &tid, 7, failed(REFUSED)).await;
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "failed", "{row}");
    assert!(row["last_turn"].to_string().contains("sign in"), "{row}");
    no_turn(&mut node).await;
}

/// B110: the same, but the fault's run again works before it is refused
/// again (a leased token that lapsed again in a long turn): it runs once
/// more again, told to carry on, never failed as a wrong sign-in.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_fault_then_progress_then_a_refused_sign_in_runs_once_more_again() {
    let scratch = Scratch::new("transient-signin-progress");
    let (_hub, mut client, mut node, thread, tid, _, _) = a_thread(&scratch).await;
    client.done("thread.send", json!({ "thread": thread, "text": "Build the release" }));
    let first = a_turn(&mut node).await;
    node.applied(&first.id).await;
    shown_writing(&mut node, &tid, 1, failed(REFUSED)).await;
    let once_more = a_turn(&mut node).await;
    node.applied(&once_more.id).await;
    shown_writing(&mut node, &tid, 4, failed(INVALID)).await;
    let again = a_turn(&mut node).await;
    assert!(carries_on(&again), "{:?}", again.message.text);
    node.applied(&again.id).await;
    shown_writing(&mut node, &tid, 7, failed(REFUSED)).await;
    let next = a_turn(&mut node).await;
    assert!(next.message.text.contains("refused a sign-in"), "{:?}", next.message.text);
    let (row, _) = client.thread(&thread);
    assert_eq!(row["state"], "running", "{row}");
    // Counted on from the first run once more, through the fault's run again.
    let events = client.events();
    let ends = events_of(&events, "thread.turn_ended", &thread);
    assert!(ends.iter().any(|end| end.to_string().contains("refused a sign-in") && end.to_string().contains("(2 of 8)")), "{ends:?}");
    node.applied(&next.id).await;
    shown_writing(&mut node, &tid, 10, ended(TurnOutcome::Completed)).await;
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
}

/// Review 1, M5: faulting every time before its harness wrote anything, the
/// message is run again with each time, and past the budget it waits at the
/// head of the queue, never lost.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn past_its_budget_a_message_never_read_waits_at_the_head_of_the_queue() {
    let scratch = Scratch::new("transient-unread-kept");
    let (_hub, mut client, mut node, thread, tid, _, _) = a_thread(&scratch).await;
    client.done("thread.send", json!({ "thread": thread, "text": "Build the release" }));
    let mut turn = a_turn(&mut node).await;
    let mut seq = 1;
    for n in 0..MOST {
        node.applied(&turn.id).await;
        shown(&mut node, &tid, seq, failed(INVALID)).await;
        seq += 2;
        turn = a_turn(&mut node).await;
        assert_eq!(turn.message.text, "Build the release", "run again {} with its own message", n + 1);
    }
    node.applied(&turn.id).await;
    shown(&mut node, &tid, seq, failed(INVALID)).await;
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "failed", "{row}");
    assert_eq!(queued_texts(&row), ["Build the release"], "kept: {row}");
    assert!(row["queued"][0]["id"].as_str().unwrap_or_default().starts_with("failed-"), "{row}");
    no_turn(&mut node).await;
}

/// Review 2, R1: a stop while a run again waits, of a turn whose harness
/// never read its message. The message put back at the head for it leaves
/// the queue for good, as a stop before a turn began takes it: nothing runs
/// it again by itself, not its node coming back, not the next message.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_while_a_never_read_message_waits_to_run_again_takes_it_off_the_queue() {
    let scratch = Scratch::new("transient-wait-stop-unread");
    let (hub, mut client, mut node, thread, tid, node_id, key) = a_thread_with(&scratch, &[("PILL_HUB_RETRY_LEAST_MS", "3000")]).await;
    client.done("thread.send", json!({ "thread": thread, "text": "Build the release" }));
    let first = a_turn(&mut node).await;
    node.applied(&first.id).await;
    shown(&mut node, &tid, 1, failed(INVALID)).await;
    let again = a_turn(&mut node).await;
    assert_eq!(again.message.text, "Build the release");
    assert!(again.message.id.starts_with("failed-"), "{}", again.message.id);
    node.applied(&again.id).await;
    // Faulting again before its harness wrote: put back, and waiting.
    shown(&mut node, &tid, 3, failed(INVALID)).await;
    wait("put back while it waits", QUICK, || (queued_texts(&client.thread(&thread).0) == ["Build the release"]).then_some(()));
    client.done("thread.interrupt", json!({ "thread": thread }));
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "interrupted", "{row}");
    assert!(queued_texts(&row).is_empty(), "the stopped message leaves the queue: {row}");

    // Its node goes and comes back: nothing runs.
    drop(node);
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    no_turn(&mut node).await;
    assert_ne!(client.thread(&thread).0["state"], "running");

    // The next message runs by itself, the stopped one never ahead of it.
    client.done("thread.send", json!({ "thread": thread, "text": "And the notes" }));
    let next = a_turn(&mut node).await;
    assert_eq!(next.message.text, "And the notes");
    node.applied(&next.id).await;
    shown(&mut node, &tid, 5, ended(TurnOutcome::Completed)).await;
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
    assert!(queued_texts(&row).is_empty(), "{row}");
    no_turn(&mut node).await;
}

/// B69 follow-up 2 (M1): R1 with a member's next message waiting behind
/// the message put back for the run again. The stop takes the put-back
/// one off the queue, and what waited behind it runs at once, on its own,
/// never after the run again's wait; the stopped message never comes back,
/// not after it either.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_while_a_never_read_message_waits_runs_what_waits_behind_it_at_once() {
    let scratch = Scratch::new("transient-wait-stop-behind");
    // A least wait far past what "at once" asks below, on a loaded runner.
    let (_hub, mut client, mut node, thread, tid, _, _) = a_thread_with(&scratch, &[("PILL_HUB_RETRY_LEAST_MS", "8000"), ("PILL_HUB_GATHER_MS", "50")]).await;
    client.done("thread.send", json!({ "thread": thread, "text": "Build the release" }));
    let first = a_turn(&mut node).await;
    node.applied(&first.id).await;
    shown(&mut node, &tid, 1, failed(INVALID)).await;
    let again = a_turn(&mut node).await;
    assert!(again.message.id.starts_with("failed-"), "{}", again.message.id);
    node.applied(&again.id).await;
    // Faulting again before its harness wrote: put back, and waiting its
    // moment (the least wait, and up to a tenth more of the thread's own);
    // the member's next message waits behind it.
    let faulted = Instant::now();
    shown(&mut node, &tid, 3, failed(INVALID)).await;
    wait("put back while it waits", QUICK, || (queued_texts(&client.thread(&thread).0) == ["Build the release"]).then_some(()));
    client.done("thread.send", json!({ "thread": thread, "text": "And the notes" }));
    wait("the next, behind it", QUICK, || (queued_texts(&client.thread(&thread).0) == ["Build the release", "And the notes"]).then_some(()));

    let stopped = Instant::now();
    client.done("thread.interrupt", json!({ "thread": thread }));
    let next = a_turn(&mut node).await;
    assert_eq!(next.message.text, "And the notes", "what waited behind it runs, on its own");
    assert!(!next.message.id.starts_with("failed-"), "{}", next.message.id);
    assert!(stopped.elapsed() < Duration::from_millis(2_000), "at once, never after the run again's wait: {:?}", stopped.elapsed());
    // What was handed stays queued until its node takes it; the stopped
    // message is gone already.
    let row = client.thread(&thread).0;
    assert!(!queued_texts(&row).iter().any(|text| text == "Build the release"), "the stopped message left the queue: {row}");
    node.applied(&next.id).await;
    shown(&mut node, &tid, 5, ended(TurnOutcome::Completed)).await;
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
    assert!(queued_texts(&row).is_empty(), "{row}");
    // Past the run again's wait too (8s from the fault, and up to a tenth
    // more): the stopped message never runs.
    if let Some(left) = (faulted + Duration::from_millis(9_500)).checked_duration_since(Instant::now()) {
        tokio::time::sleep(left).await;
    }
    no_turn(&mut node).await;
    let events = client.events();
    let ends = events_of(&events, "thread.turn_ended", &thread);
    assert_eq!(ends.iter().filter(|end| end.to_string().contains("stopped while it waited")).count(), 1, "{ends:?}");
}

/// B69 follow-up 2 (N1): the message put back for a run again, taken off
/// the queue by its member while the run again waits its moment. Nothing
/// is left to run: its turn ends, as empty, once the wait is over, never
/// holding its room until the hub's watch for turns nothing runs.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_run_again_whose_message_is_cancelled_while_it_waits_ends_when_its_wait_is_over() {
    let scratch = Scratch::new("transient-wait-cancelled");
    let (_hub, mut client, mut node, thread, tid, _, _) = a_thread_with(&scratch, &[("PILL_HUB_RETRY_LEAST_MS", "3000"), ("PILL_HUB_GHOST_TURN_MS", "120000")]).await;
    client.done("thread.send", json!({ "thread": thread, "text": "Build the release" }));
    let first = a_turn(&mut node).await;
    node.applied(&first.id).await;
    shown(&mut node, &tid, 1, failed(INVALID)).await;
    let again = a_turn(&mut node).await;
    node.applied(&again.id).await;
    shown(&mut node, &tid, 3, failed(INVALID)).await;
    let row = wait("put back while it waits", QUICK, || {
        let row = client.thread(&thread).0;
        (queued_texts(&row) == ["Build the release"]).then_some(row)
    });
    let head = row["queued"][0]["id"].as_str().expect("the put-back message's id").to_owned();
    assert!(head.starts_with("failed-"), "{row}");
    client.done("thread.queued_cancel", json!({ "thread": thread, "message": head }));
    assert_eq!(client.thread(&thread).0["state"], "running", "it waits its moment still");

    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "completed", "ended as empty, never failed nor left running: {row}");
    assert!(queued_texts(&row).is_empty(), "{row}");
    no_turn(&mut node).await;
}

/// The same with a wait longer than the hub's watch for turns nothing runs,
/// as the last wait of a provider's outage is by default: the watch leaves
/// the turn be, and it ends as empty when its wait is over, never failed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_run_again_whose_message_is_cancelled_is_never_failed_by_the_ghost_watch_while_it_waits() {
    let scratch = Scratch::new("transient-wait-cancelled-ghost");
    let env = [("PILL_HUB_RETRY_LEAST_MS", "50"), ("PILL_HUB_TRANSIENT_RESUME_MS", "9000"), ("PILL_HUB_GHOST_TURN_MS", "3000")];
    let (hub, mut client, mut node, thread, tid, _, _) = a_thread_with(&scratch, &env).await;
    client.done("thread.send", json!({ "thread": thread, "text": "Build the release" }));
    let first = a_turn(&mut node).await;
    node.applied(&first.id).await;
    shown(&mut node, &tid, 1, failed(CCPA_RESET)).await;
    let again = a_turn(&mut node).await;
    node.applied(&again.id).await;
    let faulted = Instant::now();
    shown(&mut node, &tid, 3, failed(CCPA_RESET)).await;
    let row = wait("put back while it waits", QUICK, || {
        let row = client.thread(&thread).0;
        (queued_texts(&row) == ["Build the release"]).then_some(row)
    });
    let head = row["queued"][0]["id"].as_str().expect("the put-back message's id").to_owned();
    client.done("thread.queued_cancel", json!({ "thread": thread, "message": head }));
    assert_eq!(client.thread(&thread).0["state"], "running", "it waits its moment still");

    let row = wait("the turn's end", QUICK * 2, || {
        let (row, _) = client.thread(&thread);
        (row["state"] != "running").then_some(row)
    });
    let waited = faulted.elapsed();
    assert_eq!(row["last_turn"]["how"], "completed", "ended as empty, never failed as a turn nothing runs: {row}");
    assert!(waited >= Duration::from_millis(9_000), "once its wait was over: {waited:?}");
    assert!(!hub.log_text().contains("its node shows no turn for it"), "{}", hub.log_text());
    assert!(queued_texts(&row).is_empty(), "{row}");
    no_turn(&mut node).await;
}

/// B69 follow-up 2 (N2): a run again the record could not start at once
/// (its machine's place full, the cut answered as its place in the queue),
/// and a stop meanwhile. The record ends the turn before it started; the
/// message put back at the head for it, its harness never having read it,
/// leaves the queue for good, as a stop while a run again waits to be
/// handed takes it (R1). Room coming runs nothing for it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_while_a_run_again_waits_for_room_takes_its_never_read_message_off_the_queue() {
    let scratch = Scratch::new("transient-room-stop-unread");
    let (_hub, mut client, mut node, thread, tid, node_id, _) = a_thread(&scratch).await;
    // Another thread runs beside it on the same machine.
    let busy = client.created("thread.create", json!({ "title": "Count the files", "harness": "a-harness" }));
    let busy_id = thread_id(&busy);
    client.done("thread.send", json!({ "thread": busy, "text": "Count the files" }));
    let counting = turn_of(&mut node, &busy_id).await;
    node.applied(&counting.id).await;
    client.done("thread.send", json!({ "thread": thread, "text": "Build the release" }));
    let first = turn_of(&mut node, &tid).await;
    node.applied(&first.id).await;
    // The machine's place runs one thread at once from now: the other has
    // the room.
    let place = place_of(&mut client, &node_id);
    client.done("place.update", json!({ "place": place, "at_once": 1 }));

    // Faulting before its harness wrote: its run again waits for room, its
    // message put back at the head.
    shown(&mut node, &tid, 1, failed(INVALID)).await;
    let waiting = wait("the run again, waiting for room", QUICK, || {
        let row = client.thread(&thread).0;
        (row["state"] == "queued").then_some(row)
    });
    assert_eq!(queued_texts(&waiting), ["Build the release"], "{waiting}");
    assert!(waiting["queued"][0]["id"].as_str().unwrap_or_default().starts_with("failed-"), "{waiting}");

    client.done("thread.interrupt", json!({ "thread": thread }));
    let row = wait("stopped, its message off the queue", QUICK, || {
        let row = client.thread(&thread).0;
        (row["state"] != "queued" && row["state"] != "running" && queued_texts(&row).is_empty()).then_some(row)
    });
    assert_eq!(row["last_turn"]["how"], "interrupted", "{row}");
    // Ended by the record before it started, at the stop: the cut's own
    // end says "interrupted" too, so the stop's end is told apart by why.
    ended_before_it_started(&mut client, &thread);

    // Room comes: nothing runs for it.
    shown(&mut node, &busy_id, 1, ended(TurnOutcome::Completed)).await;
    no_turn(&mut node).await;
    let row = client.thread(&thread).0;
    assert!(row["state"] != "running" && row["state"] != "queued", "{row}");
    assert!(queued_texts(&row).is_empty(), "never put back: {row}");
}

// --- a stop that lands as the runner is about to ask for a turn --------------

/// Stops `thread`, whose turn waits for room, while the runner is held just
/// before it reads the thread to ask for its turn
/// (`PILL_HUB_TEST_PAUSE_WANT`, the file `pause`): let go, it finds the
/// thread at rest with what the stop left queued, and asks for a turn that
/// waits for room, before it hears of the stop. That stray wait is given up
/// as it does.
fn stopped_as_a_turn_is_asked_for(hub: &HubProcess, client: &mut Client, thread: &str, pause: &std::path::Path) {
    client.done("thread.interrupt", json!({ "thread": thread }));
    ended_before_it_started(client, thread);
    std::fs::remove_file(pause).unwrap();
    // Said only where the thread waited for room again.
    let given_up = format!("thread {thread} waited for room with nothing to run after its stop; its place is given up");
    wait("the stray wait for room, given up", QUICK, || hub.log_text().contains(&given_up).then_some(()));
    let row = client.thread(thread).0;
    assert!(row["state"] != "queued" && row["state"] != "running", "at rest after its stop: {row}");
}

/// itm_01MAHJAHKENKACPGRNZ03KJM0H: a run again's carry-on, its harness
/// having read its message, waits for room at the head of its queue
/// (`folded-`, the hub's words alone). The runner, about to ask for the
/// next turn as it reads the cut turn's end, asks after a member's stop
/// landed: the thread is left at rest with nothing queued, and room coming
/// runs nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_as_a_plain_carry_ons_turn_is_asked_for_leaves_nothing_waiting_for_room() {
    let scratch = Scratch::new("transient-want-stop-plain");
    let pause = scratch.dir.join("pause-want");
    let pause_env = pause.display().to_string();
    let (hub, mut client, mut node, thread, tid, node_id, _) = a_thread_with(&scratch, &[("PILL_HUB_RETRY_LEAST_MS", "100"), ("PILL_HUB_TEST_PAUSE_WANT", pause_env.as_str())]).await;
    client.done("thread.send", json!({ "thread": thread, "text": "Build the release" }));
    let first = turn_of(&mut node, &tid).await;
    node.applied(&first.id).await;
    let busy_id = room_taken(&mut client, &mut node, &node_id).await;

    std::fs::write(&pause, b"").unwrap();
    shown_writing(&mut node, &tid, 1, failed(INVALID)).await;
    wait("the carry-on, heading its queue, waiting for room", QUICK, || {
        let row = client.thread(&thread).0;
        let head = &row["queued"][0];
        (row["state"] == "queued" && head["id"].as_str().is_some_and(|id| id.starts_with("folded-")) && head["text"].as_str().is_some_and(|text| text.contains("passing error"))).then_some(())
    });
    stopped_as_a_turn_is_asked_for(&hub, &mut client, &thread, &pause);
    assert!(queued_texts(&client.thread(&thread).0).is_empty(), "the hub's words went with the stop");

    room_freed(&mut node, &busy_id).await;
    no_turn_for(&mut node, &tid).await;
    let row = client.thread(&thread).0;
    assert!(row["state"] != "queued" && row["state"] != "running" && queued_texts(&row).is_empty(), "{row}");
}

/// The same with a member's words folded into the carry-on (they steered it
/// while its node was away, and the node came back without the turn): the
/// hub's words go, theirs stay, queued on their own and held, and neither
/// the stray wait nor room coming runs them.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_as_a_carry_on_with_a_members_words_is_asked_for_holds_them_waiting_for_no_room() {
    let scratch = Scratch::new("transient-want-stop-folded");
    let pause = scratch.dir.join("pause-want");
    let pause_env = pause.display().to_string();
    let (hub, mut client, mut node, thread, tid, node_id, key) = a_thread_with(&scratch, &[("PILL_HUB_RETRY_LEAST_MS", "100"), ("PILL_HUB_TEST_PAUSE_WANT", pause_env.as_str())]).await;
    client.done("thread.send", json!({ "thread": thread, "text": "Build the release" }));
    let first = turn_of(&mut node, &tid).await;
    node.applied(&first.id).await;
    running_on(&mut node, &tid, 1).await;
    let busy_id = room_taken(&mut client, &mut node, &node_id).await;
    node.close().await;
    client.done("thread.steer", json!({ "thread": thread, "text": "Skip the docs" }));
    tokio::time::sleep(Duration::from_millis(500)).await;

    std::fs::write(&pause, b"").unwrap();
    let (mut node, _) = StandIn::welcomed_live(&hub.address(), &node_id, &key, std::slice::from_ref(&busy_id)).await;
    wait("the carry-on with their words, heading its queue, waiting for room", QUICK, || {
        let row = client.thread(&thread).0;
        let head = &row["queued"][0];
        (row["state"] == "queued" && head["id"].as_str().is_some_and(|id| id.starts_with("folded-")) && head["by"]["kind"] == "hub" && head["text"].as_str().is_some_and(|text| text.contains("Skip the docs"))).then_some(())
    });
    stopped_as_a_turn_is_asked_for(&hub, &mut client, &thread, &pause);
    let theirs = |row: &serde_json::Value| queued_texts(row) == ["Skip the docs"] && row["queued"][0]["by"]["kind"] == "member";
    let row = client.thread(&thread).0;
    assert!(theirs(&row), "their words alone, as theirs: {row}");

    room_freed(&mut node, &busy_id).await;
    no_turn_for(&mut node, &tid).await;
    let row = client.thread(&thread).0;
    assert!(row["state"] != "queued" && row["state"] != "running" && theirs(&row), "held still: {row}");
}

/// The same with a notice of the hub's own at the head (a wake fired on the
/// thread at rest): the stop keeps it, held, and the turn asked for between
/// the stop and the runner hearing of it, as a second wake joined the
/// first, waits for no room. Room coming runs nothing; the member's next
/// message lets the queue run.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_as_a_kept_notices_turn_is_asked_for_holds_it_waiting_for_no_room() {
    let scratch = Scratch::new("transient-want-stop-notice");
    let pause = scratch.dir.join("pause-want");
    let pause_env = pause.display().to_string();
    let (hub, mut client, mut node, thread, tid, node_id, _) = a_thread_with(&scratch, &[("PILL_HUB_RETRY_LEAST_MS", "100"), ("PILL_HUB_TEST_PAUSE_WANT", pause_env.as_str())]).await;
    client.done("thread.send", json!({ "thread": thread, "text": "Build the release" }));
    let first = turn_of(&mut node, &tid).await;
    node.applied(&first.id).await;
    shown_writing(&mut node, &tid, 1, ended(TurnOutcome::Completed)).await;
    at_rest(&mut client, &thread);
    let busy_id = room_taken(&mut client, &mut node, &node_id).await;

    // How many wakes its queue's head, one message, tells of.
    let wakes = |row: &serde_json::Value| {
        let head = &row["queued"][0];
        head["id"].as_str().filter(|id| id.starts_with("wake:")).and(head["text"].as_str()).map_or(0, |text| text.lines().filter(|line| line.starts_with("Your wake ")).count())
    };
    let wake = json!({ "kind": "thread", "thread": thread });
    client.done("wake.set", json!({ "target": wake, "due_at": now_ms() + 200 }));
    let waiting = wait("the wake, waiting for room", QUICK, || {
        let row = client.thread(&thread).0;
        (row["state"] == "queued" && wakes(&row) == 1).then_some(row)
    });
    std::fs::write(&pause, b"").unwrap();
    client.done("wake.set", json!({ "target": wake, "due_at": now_ms() + 200 }));
    wait("the second wake, joined to the first", QUICK, || (wakes(&client.thread(&thread).0) == 2).then_some(()));
    stopped_as_a_turn_is_asked_for(&hub, &mut client, &thread, &pause);
    let kept = |row: &serde_json::Value| row["queued"].as_array().is_some_and(|queued| queued.len() == 1) && row["queued"][0]["id"] == waiting["queued"][0]["id"];
    let row = client.thread(&thread).0;
    assert!(kept(&row), "the notice stays, never lost: {row}");

    room_freed(&mut node, &busy_id).await;
    no_turn_for(&mut node, &tid).await;
    let row = client.thread(&thread).0;
    assert!(row["state"] != "queued" && row["state"] != "running" && kept(&row), "held still: {row}");

    client.done("thread.send", json!({ "thread": thread, "text": "Go on" }));
    turn_of(&mut node, &tid).await;
}

/// The record ended `thread`'s cut turn before it started, at a member's
/// stop while it waited for room: its `thread.turn_ended` says so.
fn ended_before_it_started(client: &mut Client, thread: &str) {
    wait("the end before it started", QUICK, || {
        let events = client.events();
        events_of(&events, "thread.turn_ended", thread).iter().any(|end| end.to_string().contains("interrupted before it started")).then_some(())
    });
}

/// B69 follow-up 2 (N2), its wait with it: the second passing fault in a
/// row, its harness never having read its message either time, comes as
/// its machine's place is cut to room for one, so the run again waits for
/// room and its moment both, the member's own message put back at the
/// head of its queue (`failed-`: no hub carry-on, which a stop's
/// `forget_pickup` would take itself). A stop meanwhile: the record ends
/// the turn before it started, and N2 alone takes that head off the queue
/// with the run again's wait. Past that wait, and with the room free,
/// nothing runs for it. B69 FU3: the stop ends its run of runs again too
/// (`clear_resumed`): the next turn's passing fault is its first again,
/// run again at once, never a third that waits its moment.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_while_a_second_run_again_waits_for_room_and_its_moment_ends_both() {
    let scratch = Scratch::new("transient-room-wait-stop");
    let (_hub, mut client, mut node, thread, tid, node_id, _) = a_thread_with(&scratch, &[("PILL_HUB_RETRY_LEAST_MS", "6000")]).await;
    let busy = client.created("thread.create", json!({ "title": "Count the files", "harness": "a-harness" }));
    let busy_id = thread_id(&busy);
    client.done("thread.send", json!({ "thread": busy, "text": "Count the files" }));
    let counting = turn_of(&mut node, &busy_id).await;
    node.applied(&counting.id).await;
    running_on(&mut node, &busy_id, 1).await;
    client.done("thread.send", json!({ "thread": thread, "text": "Build the release" }));
    let first = turn_of(&mut node, &tid).await;
    node.applied(&first.id).await;
    // The first fault, never read, runs again at once, with room, with its
    // own message.
    shown(&mut node, &tid, 1, failed(INVALID)).await;
    let again = turn_of(&mut node, &tid).await;
    assert_eq!(again.message.text, "Build the release");
    assert!(again.message.id.starts_with("failed-"), "{}", again.message.id);
    node.applied(&again.id).await;
    // Room for one from now on: the other thread keeps it. The second
    // fault, never read either, waits its moment (6s, and up to a tenth
    // more) and for room, its message put back at the head.
    let place = place_of(&mut client, &node_id);
    client.done("place.update", json!({ "place": place, "at_once": 1 }));
    let faulted = Instant::now();
    shown(&mut node, &tid, 3, failed(INVALID)).await;
    let waiting = wait("the run again, its message put back at the head of its queue, waiting for room", QUICK, || {
        let row = client.thread(&thread).0;
        (row["state"] == "queued" && queued_texts(&row) == ["Build the release"]).then_some(row)
    });
    assert!(waiting["queued"][0]["id"].as_str().unwrap_or_default().starts_with("failed-"), "{waiting}");
    assert!(!waiting["queued"].to_string().contains("passing error"), "no hub carry-on for a stop to take: {waiting}");

    client.done("thread.interrupt", json!({ "thread": thread }));
    let row = wait("stopped, its message off the queue", QUICK, || {
        let row = client.thread(&thread).0;
        (row["state"] != "queued" && row["state"] != "running" && queued_texts(&row).is_empty()).then_some(row)
    });
    assert_eq!(row["last_turn"]["how"], "interrupted", "{row}");
    assert!(faulted.elapsed() < Duration::from_millis(6_000), "stopped within its wait: {:?}", faulted.elapsed());
    ended_before_it_started(&mut client, &thread);

    // Past its moment (the wait it had would be due now), then room: no
    // late wake runs anything for it.
    if let Some(left) = (faulted + Duration::from_millis(7_500)).checked_duration_since(Instant::now()) {
        tokio::time::sleep(left).await;
    }
    no_turn_for(&mut node, &tid).await;
    room_freed(&mut node, &busy_id).await;
    no_turn_for(&mut node, &tid).await;
    let row = client.thread(&thread).0;
    assert!(row["state"] != "running" && row["state"] != "queued", "{row}");
    assert!(queued_texts(&row).is_empty(), "nothing left to run: {row}");
    let events = client.events();
    let ends = events_of(&events, "thread.turn_ended", &thread);
    assert_eq!(ends.iter().filter(|end| end.to_string().contains("interrupted before it started")).count(), 1, "one end for the stop: {ends:?}");

    // Its run of runs again ended with the stop (`clear_resumed`): kept,
    // the next passing fault would be a third, waiting its moment (6s at
    // least); cleared, it is a first, run again at once.
    client.done("thread.send", json!({ "thread": thread, "text": "Ship it" }));
    let next = turn_of(&mut node, &tid).await;
    assert_eq!(next.message.text, "Ship it");
    node.applied(&next.id).await;
    let faulted = Instant::now();
    shown_writing(&mut node, &tid, 5, failed(INVALID)).await;
    let carried = turn_of(&mut node, &tid).await;
    assert!(carries_on(&carried), "{:?}", carried.message.text);
    assert!(faulted.elapsed() < Duration::from_millis(5_000), "a first run again, at once: {:?}", faulted.elapsed());
}

/// `worker`'s run again, a member's steer folded into its carry-on (the
/// member steered while it waited its moment, and its node went away, so it
/// parked in its queue), handed from its queue once its node is back, and
/// taken. The node, back. What it shows next is at piece 7.
async fn handed_a_carry_on_with_a_members_words(hub: &HubProcess, client: &mut Client, mut node: StandIn, worker: &str, worker_id: &ThreadId, node_id: &str, key: &str) -> StandIn {
    faulted_twice(client, &mut node, worker, worker_id).await;
    run_again_waits(client, worker);
    client.done("thread.steer", json!({ "thread": worker, "text": "Skip the docs" }));
    tokio::time::sleep(Duration::from_millis(300)).await;
    // Its node goes away: the carry-on, their words in it, parks in its queue.
    node.close().await;
    wait("the carry-on with their words, parked in its queue", QUICK, || {
        let row = client.thread(worker).0;
        let head = row["queued"][0].to_string();
        (row["state"] != "running" && head.contains("passing error") && head.contains("Skip the docs")).then_some(())
    });

    // Its node back: the carry-on is handed from its queue.
    let (mut node, _) = StandIn::welcomed(&hub.address(), node_id, key).await;
    let carried = turn_of(&mut node, worker_id).await;
    assert!(carries_on(&carried) && carried.message.text.contains("Skip the docs"), "{:?}", carried.message.text);
    node.applied(&carried.id).await;
    node
}

/// Another thread runs on the node `node_id`, whose place runs one at once
/// from now: it has the room until [`room_freed`]. Its id.
async fn room_taken(client: &mut Client, node: &mut StandIn, node_id: &str) -> ThreadId {
    let busy = client.created("thread.create", json!({ "title": "Count the files", "harness": "a-harness" }));
    let busy_id = thread_id(&busy);
    client.done("thread.send", json!({ "thread": busy, "text": "Count the files" }));
    let counting = turn_of(node, &busy_id).await;
    node.applied(&counting.id).await;
    running_on(node, &busy_id, 1).await;
    let place = place_of(client, node_id);
    client.done("place.update", json!({ "place": place, "at_once": 1 }));
    busy_id
}

/// The message put back at the head of `row`'s queue (`failed-`), the hub's
/// carry-on with the member's words in it still: its id.
fn put_back_with_their_words(row: &serde_json::Value) -> Option<String> {
    let head = &row["queued"][0];
    let (id, text) = (head["id"].as_str()?, head["text"].as_str()?);
    (id.starts_with("failed-") && text.contains("passing error") && text.contains("Skip the docs")).then(|| id.to_owned())
}

/// After a stop, the record refusing the member's words folded into the
/// put-back carry-on `head`: it is all that is queued, and nothing runs.
fn still_put_back(client: &mut Client, worker: &str, head: &str) {
    let row = client.thread(worker).0;
    assert!(row["state"] != "running" && row["state"] != "queued", "nothing runs, nor waits to: {row}");
    assert_eq!(put_back_with_their_words(&row).as_deref(), Some(head), "the head stays, their words in it: {row}");
    assert_eq!(queued_texts(&row).len(), 1, "{row}");
}

/// The record takes messages put back again (`refuse` gone), and the
/// worker's node comes back: the member's words are queued once, as theirs,
/// with none of the hub's, and still wait for someone to act.
#[allow(clippy::too_many_arguments)]
async fn their_words_queued_once_node_is_back(hub: &HubProcess, client: &mut Client, node: StandIn, worker: &str, worker_id: &ThreadId, node_id: &str, key: &str, refuse: &std::path::Path) {
    std::fs::remove_file(refuse).unwrap();
    node.close().await;
    let (mut node, _) = StandIn::welcomed(&hub.address(), node_id, key).await;
    let theirs = |row: &serde_json::Value| queued_texts(row) == ["Skip the docs"] && row["queued"][0]["by"]["kind"] == "member";
    wait("their words, queued on their own as theirs", QUICK, || theirs(&client.thread(worker).0).then_some(()));
    no_turn_for(&mut node, worker_id).await;
    let row = client.thread(worker).0;
    assert!(theirs(&row), "queued once, held: {row}");
    assert!(row["state"] != "running" && row["state"] != "queued", "never run by itself: {row}");
}

/// B69 follow-up 2, Step 3 P2-1: a run again's carry-on with a member's
/// steer folded into it (the member steered while it waited its moment,
/// and its node went away, so it parked in its queue) is handed from its
/// queue once its node is back; a passing fault comes before its harness
/// read it, so it is put back at the head of its queue (`failed-`), and
/// the run again waits for room. The member stops it: the record ends the
/// turn before it started. The member's words stay, queued on their own as
/// theirs and held; the hub's carry-on wrapper goes. Room coming runs
/// nothing for it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_while_a_put_back_carry_on_waits_for_room_keeps_the_members_words() {
    let scratch = Scratch::new("transient-room-stop-folded");
    let (hub, mut client, node, worker, worker_id, node_id, key) = a_thread_with(&scratch, &[("PILL_HUB_RETRY_LEAST_MS", "30000"), ("PILL_HUB_NODE_AWAY_MS", "800"), ("PILL_HUB_GATHER_MS", "50")]).await;
    let mut node = handed_a_carry_on_with_a_members_words(&hub, &mut client, node, &worker, &worker_id, &node_id, &key).await;
    // Another thread runs beside it; room for one from now on, the other
    // keeping it. A passing fault before its harness read the carry-on: put
    // back at the head, waiting for room.
    let busy_id = room_taken(&mut client, &mut node, &node_id).await;
    shown(&mut node, &worker_id, 7, failed(INVALID)).await;
    let waiting = wait("the carry-on, put back, waiting for room", QUICK, || {
        let row = client.thread(&worker).0;
        (row["state"] == "queued" && row["queued"][0]["id"].as_str().is_some_and(|id| id.starts_with("failed-"))).then_some(row)
    });
    assert!(waiting["queued"][0]["text"].as_str().is_some_and(|text| text.contains("Skip the docs")), "{waiting}");

    client.done("thread.interrupt", json!({ "thread": worker }));
    let theirs = |row: &serde_json::Value| row["queued"].as_array().is_some_and(|queued| queued.iter().any(|m| m["text"].as_str().is_some_and(|text| text.contains("Skip the docs")) && m["by"]["kind"] == "member"));
    let row = wait("stopped, their words kept as theirs", QUICK, || {
        let row = client.thread(&worker).0;
        (row["state"] != "queued" && row["state"] != "running" && theirs(&row) && !row["queued"].to_string().contains("passing error")).then_some(row)
    });
    assert_eq!(row["last_turn"]["how"], "interrupted", "{row}");
    let kept: Vec<_> = row["queued"].as_array().into_iter().flatten().filter(|m| m["text"].as_str().is_some_and(|text| text.contains("Skip the docs"))).collect();
    assert_eq!(kept.len(), 1, "queued once: {row}");
    ended_before_it_started(&mut client, &worker);

    // Room comes: nothing runs them by themselves; they stay, held.
    room_freed(&mut node, &busy_id).await;
    no_turn_for(&mut node, &worker_id).await;
    let row = client.thread(&worker).0;
    assert!(row["state"] != "running" && row["state"] != "queued", "never run by itself: {row}");
    assert!(theirs(&row), "still theirs, held: {row}");
}

/// B69 FU3 at N2: the same stop, with the record refusing to queue the
/// member's words on their own. The carry-on they are folded into stays at
/// the head of the queue, never dropped with them in it, and held: room
/// coming runs nothing. Once the record takes them, they are queued on
/// their own, as theirs, and the hub's wrapper goes.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_while_a_put_back_carry_on_waits_for_room_never_drops_words_the_record_refuses() {
    let scratch = Scratch::new("transient-room-stop-refused");
    let refuse = scratch.dir.join("refuse-requeue");
    let refuse_env = refuse.display().to_string();
    let env = [("PILL_HUB_RETRY_LEAST_MS", "30000"), ("PILL_HUB_NODE_AWAY_MS", "800"), ("PILL_HUB_GATHER_MS", "50"), ("PILL_HUB_TEST_REFUSE_REQUEUE", refuse_env.as_str())];
    let (hub, mut client, node, worker, worker_id, node_id, key) = a_thread_with(&scratch, &env).await;
    let mut node = handed_a_carry_on_with_a_members_words(&hub, &mut client, node, &worker, &worker_id, &node_id, &key).await;
    let busy_id = room_taken(&mut client, &mut node, &node_id).await;
    shown(&mut node, &worker_id, 7, failed(INVALID)).await;
    let head = wait("the carry-on, put back, waiting for room", QUICK, || {
        let row = client.thread(&worker).0;
        put_back_with_their_words(&row).filter(|_| row["state"] == "queued")
    });

    std::fs::write(&refuse, b"").unwrap();
    client.done("thread.interrupt", json!({ "thread": worker }));
    ended_before_it_started(&mut client, &worker);
    wait("their words, refused", QUICK, || hub.log_text().contains("refused for a test").then_some(()));
    // Looked at once the hub is done with the stop: the record ends the
    // turn first, and only then does the hub let go of what it put back.
    no_turn_for(&mut node, &worker_id).await;
    still_put_back(&mut client, &worker, &head);

    room_freed(&mut node, &busy_id).await;
    no_turn_for(&mut node, &worker_id).await;
    still_put_back(&mut client, &worker, &head);

    their_words_queued_once_node_is_back(&hub, &mut client, node, &worker, &worker_id, &node_id, &key, &refuse).await;
}

/// As above, with the thread put to rest on purpose before the record takes
/// the words: a thread at rest is asked for no turn as its node comes back,
/// but the words a stop kept are queued on their own all the same. Brought
/// back from the archive, it is at rest every time; stopped while it waited
/// for room, it is so when the runner had asked for a turn for its head
/// again before it read the stop, and gave that place up (the test above,
/// one run in ten).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn words_the_record_refused_are_queued_as_the_node_is_back_for_a_thread_at_rest() {
    let scratch = Scratch::new("transient-rest-stop-refused");
    let refuse = scratch.dir.join("refuse-requeue");
    let refuse_env = refuse.display().to_string();
    let env = [("PILL_HUB_RETRY_LEAST_MS", "30000"), ("PILL_HUB_NODE_AWAY_MS", "800"), ("PILL_HUB_GATHER_MS", "50"), ("PILL_HUB_TEST_REFUSE_REQUEUE", refuse_env.as_str())];
    let (hub, mut client, node, worker, worker_id, node_id, key) = a_thread_with(&scratch, &env).await;
    let mut node = handed_a_carry_on_with_a_members_words(&hub, &mut client, node, &worker, &worker_id, &node_id, &key).await;
    let _busy_id = room_taken(&mut client, &mut node, &node_id).await;
    shown(&mut node, &worker_id, 7, failed(INVALID)).await;
    let head = wait("the carry-on, put back, waiting for room", QUICK, || {
        let row = client.thread(&worker).0;
        put_back_with_their_words(&row).filter(|_| row["state"] == "queued")
    });

    std::fs::write(&refuse, b"").unwrap();
    client.done("thread.interrupt", json!({ "thread": worker }));
    ended_before_it_started(&mut client, &worker);
    no_turn_for(&mut node, &worker_id).await;
    still_put_back(&mut client, &worker, &head);

    client.done("thread.archive", json!({ "thread": worker }));
    client.done("thread.unarchive", json!({ "thread": worker }));
    no_turn_for(&mut node, &worker_id).await;
    still_put_back(&mut client, &worker, &head);

    their_words_queued_once_node_is_back(&hub, &mut client, node, &worker, &worker_id, &node_id, &key, &refuse).await;
}

/// B69 FU3 at R1: as above, with room, the run again waiting its moment
/// (the member's steer started its count again: the first fault after it
/// runs again at once, the second waits).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_while_a_put_back_carry_on_waits_its_moment_never_drops_words_the_record_refuses() {
    let scratch = Scratch::new("transient-wait-stop-refused");
    let refuse = scratch.dir.join("refuse-requeue");
    let refuse_env = refuse.display().to_string();
    let env = [("PILL_HUB_RETRY_LEAST_MS", "30000"), ("PILL_HUB_NODE_AWAY_MS", "800"), ("PILL_HUB_GATHER_MS", "50"), ("PILL_HUB_TEST_REFUSE_REQUEUE", refuse_env.as_str())];
    let (hub, mut client, node, worker, worker_id, node_id, key) = a_thread_with(&scratch, &env).await;
    let mut node = handed_a_carry_on_with_a_members_words(&hub, &mut client, node, &worker, &worker_id, &node_id, &key).await;
    shown(&mut node, &worker_id, 7, failed(INVALID)).await;
    let again = turn_of(&mut node, &worker_id).await;
    assert!(again.message.id.starts_with("failed-") && again.message.text.contains("Skip the docs"), "{:?}", again.message);
    node.applied(&again.id).await;
    wait("taken by its node", QUICK, || queued_texts(&client.thread(&worker).0).is_empty().then_some(()));
    shown(&mut node, &worker_id, 9, failed(INVALID)).await;
    let head = wait("the carry-on, put back, waiting its moment", QUICK, || {
        let row = client.thread(&worker).0;
        put_back_with_their_words(&row).filter(|_| row["state"] == "running")
    });

    std::fs::write(&refuse, b"").unwrap();
    client.done("thread.interrupt", json!({ "thread": worker }));
    wait("the end of the turn that waited", QUICK, || {
        let events = client.events();
        events_of(&events, "thread.turn_ended", &worker).iter().any(|end| end.to_string().contains("stopped while it waited to run again")).then_some(())
    });
    assert!(hub.log_text().contains("refused for a test"), "{}", hub.log_tail());
    no_turn_for(&mut node, &worker_id).await;
    still_put_back(&mut client, &worker, &head);

    their_words_queued_once_node_is_back(&hub, &mut client, node, &worker, &worker_id, &node_id, &key, &refuse).await;
}

/// B69 FU3: a stop while a second run again waits for room and its moment
/// ends that wait too: the member's next message, sent well inside it, runs
/// as soon as there is room, never once the wait would have been over.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_after_a_stop_never_waits_the_stopped_run_agains_moment() {
    let scratch = Scratch::new("transient-room-stop-next");
    // A wait far past what `turn_of` waits below.
    let (_hub, mut client, mut node, _, _, node_id, _) = a_thread_with(&scratch, &[("PILL_HUB_RETRY_LEAST_MS", "60000"), ("PILL_HUB_GATHER_MS", "50")]).await;
    let (worker, worker_id, _, _, holder_id) = faulted_waiting_for_room(&mut client, &mut node, &node_id).await;
    client.done("thread.interrupt", json!({ "thread": worker }));
    ended_before_it_started(&mut client, &worker);
    room_freed(&mut node, &holder_id).await;
    client.done("thread.send", json!({ "thread": worker, "text": "Ship it" }));
    let next = turn_of(&mut node, &worker_id).await;
    assert!(next.message.text.contains("Ship it") && !carries_on(&next), "{:?}", next.message.text);
}

/// Review 2, R4: a stop while a run again waits ends the turn under the id a
/// reconcile ends the end it was run again from with. The member's next
/// turn, handed and not yet begun when its node comes back, is never ended
/// for that end: it is sent again and runs.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_reconcile_after_a_stop_while_a_run_again_waits_ends_nothing_more() {
    let scratch = Scratch::new("transient-wait-stop-reconcile");
    let (hub, mut client, mut node, thread, tid, node_id, key) = a_thread_with(&scratch, &[("PILL_HUB_RETRY_LEAST_MS", "3000")]).await;
    client.done("thread.send", json!({ "thread": thread, "text": "Build the release" }));
    let first = a_turn(&mut node).await;
    node.applied(&first.id).await;
    shown_writing(&mut node, &tid, 1, failed(INVALID)).await;
    let again = a_turn(&mut node).await;
    node.applied(&again.id).await;
    shown_writing(&mut node, &tid, 4, failed(INVALID)).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    client.done("thread.interrupt", json!({ "thread": thread }));
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "interrupted", "{row}");

    // The member's next turn is handed; its node goes and comes back
    // before it begins there.
    client.done("thread.send", json!({ "thread": thread, "text": "And the notes" }));
    let next = a_turn(&mut node).await;
    assert_eq!(next.message.text, "And the notes");
    drop(node);
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let resent = a_turn(&mut node).await;
    assert_eq!(resent.message.text, "And the notes");
    let row = client.thread(&thread).0;
    assert_eq!(row["state"], "running", "not ended for the stopped turn's end: {row}");
    node.applied(&resent.id).await;
    shown(&mut node, &tid, 7, ended(TurnOutcome::Completed)).await;
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
    let events = client.events();
    let ends = events_of(&events, "thread.turn_ended", &thread);
    let stops = ends.iter().filter(|end| end.to_string().contains("stopped while it waited")).count();
    assert_eq!(stops, 1, "the stop ended one turn: {ends:?}");
    // The fault's two cuts, the stop, and the member's turn completing:
    // nothing else ended a turn on the way.
    assert_eq!(ends.len(), 4, "{ends:?}");
}

/// Review 2, R2: a run again's wait is on the monotonic clock. The hub's
/// clock stepped back an hour (as NTP may) and then held still never leaves
/// the turn waiting, holding the room, past its wait.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hub_clock_stepped_back_never_strands_a_run_again_that_waits() {
    let scratch = Scratch::new("transient-clock-step");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let start = 1_900_000_000_000;
    let clock = Arc::new(ManualClock::at(start));
    let mut config = Config::at(&data);
    config.transient_resume_ms = 300;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let node_id: NodeId = IdGen::new().id(1);
    let key = "the-key-this-node-was-given";
    let mut client = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    client.done("node.pair", json!({ "id": node_id, "name": "the machine", "public_key": pill_hub::keys::digest(key) }));
    client.harness("a-harness");
    let thread = client.created("thread.create", json!({ "title": "Build the release", "harness": "a-harness" }));
    let tid = thread_id(&thread);
    let (mut node, _) = StandIn::welcomed(&format!("ws://{}", hub.node_address()), node_id.as_str(), key).await;
    client.done("thread.send", json!({ "thread": thread, "text": "Build the release" }));
    let first = a_turn(&mut node).await;
    node.applied(&first.id).await;
    shown_writing(&mut node, &tid, 1, failed(INVALID)).await;
    let again = a_turn(&mut node).await;
    assert!(carries_on(&again), "{:?}", again.message.text);
    node.applied(&again.id).await;
    // The second run again waits; meanwhile the clock steps back an hour.
    shown_writing(&mut node, &tid, 4, failed(INVALID)).await;
    clock.set(start - 3_600_000);
    let second = a_turn(&mut node).await;
    assert!(carries_on(&second), "{:?}", second.message.text);
    node.applied(&second.id).await;
    shown(&mut node, &tid, 7, ended(TurnOutcome::Completed)).await;
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
}

// ── B97: an MCP server that failed to start ───────────────────────────────

/// Antigravity's words for an MCP server whose transport failed as it
/// started, ending `cause`; the server's name and port made up.
fn mcp_said(cause: &str) -> String {
    format!("The MCP server 'acme-logs' failed to initialize: calling \"initialize\": sending \"initialize\": rejected by transport: Post \"http://127.0.0.1:40999/mcp/acme-logs\": {cause}. Fix the MCP server, or remove it from your configuration and start a new session, to continue.")
}

/// The error the ACP harness ends such a turn with: its words, streamed as
/// the reply.
fn streamed(said: &str) -> String {
    format!("Antigravity ended the turn on a provider error: {said}")
}

/// The node shows a turn from `seq` to `seq + 2` whose harness's only words
/// were `said`, the error it then ended the turn on.
async fn shown_streaming(node: &mut StandIn, thread: &ThreadId, seq: u64, said: &str) {
    node.send(&NodeFrame::Entry(mark_piece(thread, seq, started()))).await;
    node.send(&NodeFrame::Entry(text_piece(thread, seq + 1, seq + 1, false, said))).await;
    node.send(&NodeFrame::Entry(mark_piece(thread, seq + 2, failed(&streamed(said))))).await;
    node.until("the end, acknowledged", |frame| acked(frame, thread, seq + 2)).await;
}

/// Told to carry on after an MCP server failed to start, blaming no provider.
fn carries_on_after_mcp(turn: &StartTurn) -> bool {
    turn.message.text.contains("MCP server failed to start") && turn.message.text.contains("Carry on") && !turn.message.text.contains("provider")
}

/// An MCP server cut off as its harness started, before it did anything:
/// the turn runs again with the message it was handed, as it came, never
/// told to carry on with what it never read. For each passing cause.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_mcp_server_cut_off_before_any_work_runs_again_with_its_own_message() {
    for (n, cause) in ["EOF", "read tcp 127.0.0.1:52114->127.0.0.1:40999: read: connection reset by peer", "dial tcp 127.0.0.1:40999: connect: connection refused"]
        .into_iter()
        .enumerate()
    {
        let scratch = Scratch::new(&format!("transient-mcp-first-{n}"));
        let (_hub, mut client, mut node, thread, tid, _, _) = a_thread(&scratch).await;
        client.done("thread.send", json!({ "thread": thread, "text": "Build the release" }));
        let first = a_turn(&mut node).await;
        node.applied(&first.id).await;
        shown_streaming(&mut node, &tid, 1, &mcp_said(cause)).await;
        let again = a_turn(&mut node).await;
        assert_eq!(again.message.text, "Build the release", "{cause}");
        assert!(!carries_on(&again), "{cause}: {:?}", again.message.text);
        assert!(again.message.id.starts_with("failed-"), "never joined by what waits: {}", again.message.id);
        node.applied(&again.id).await;
        shown(&mut node, &tid, 4, ended(TurnOutcome::Completed)).await;
        let row = at_rest(&mut client, &thread);
        assert_eq!(row["last_turn"]["how"], "completed", "{row}");
        assert_eq!(row["queued"].as_array().map(Vec::len).unwrap_or(0), 0, "taken once: {row}");
        no_turn(&mut node).await;
    }
}

/// B96's refusal streamed as the whole reply, the same: its harness never
/// read its message.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refusal_streamed_before_any_work_runs_again_with_its_own_message() {
    let scratch = Scratch::new("transient-refusal-first");
    let (_hub, mut client, mut node, thread, tid, _, _) = a_thread(&scratch).await;
    client.done("thread.send", json!({ "thread": thread, "text": "Build the release" }));
    let first = a_turn(&mut node).await;
    node.applied(&first.id).await;
    shown_streaming(&mut node, &tid, 1, INVALID).await;
    let again = a_turn(&mut node).await;
    assert_eq!(again.message.text, "Build the release");
    assert!(again.message.id.starts_with("failed-"), "{}", again.message.id);
}

/// Cut off after real work (words and an action of its own before the
/// error): told to carry on.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_mcp_server_cut_off_after_real_work_carries_on() {
    use pill_proto::transcript::{ActionState, EntryBody};
    let scratch = Scratch::new("transient-mcp-mid");
    let (_hub, mut client, mut node, thread, tid, _, _) = a_thread(&scratch).await;
    client.done("thread.send", json!({ "thread": thread, "text": "Build the release" }));
    let first = a_turn(&mut node).await;
    node.applied(&first.id).await;
    let said = mcp_said("EOF");
    node.send(&NodeFrame::Entry(mark_piece(&tid, 1, started()))).await;
    node.send(&NodeFrame::Entry(text_piece(&tid, 2, 2, false, "Let me read the logs."))).await;
    let action = pill_proto::wire::EntryFrame {
        entry: Some(EntryBody::Action { label: "Read the logs".into(), state: ActionState::Done, output: None, job: None, subagent: None, category: None, tool_id: None, visibility: None, integration: None, row_hint: None, inner_tools: Vec::new(), inner_calls: Vec::new(), created_entities: Vec::new(), inner_past: 0, images: Vec::new() }),
        ..text_piece(&tid, 3, 3, false, "")
    };
    node.send(&NodeFrame::Entry(action)).await;
    node.send(&NodeFrame::Entry(text_piece(&tid, 4, 4, false, &said))).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 5, failed(&streamed(&said))))).await;
    node.until("the end, acknowledged", |frame| acked(frame, &tid, 5)).await;
    let again = a_turn(&mut node).await;
    assert!(carries_on_after_mcp(&again), "{:?}", again.message.text);
    // Why is said on the turn that was cut: the server's, whose own words
    // follow, never its provider's.
    let events = client.events();
    let ends = events_of(&events, "thread.turn_ended", &thread);
    assert!(ends.iter().any(|end| end.to_string().contains("an MCP server failed to start (") && end.to_string().contains(&format!("1 of {MOST}"))), "why is said: {ends:?}");
    assert!(!ends.iter().any(|end| end.to_string().contains("its model's provider")), "no provider blamed: {ends:?}");
    node.applied(&again.id).await;
    shown(&mut node, &tid, 6, ended(TurnOutcome::Completed)).await;
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
    no_turn(&mut node).await;

    // Words of its own alone, before the error: carries on too.
    client.done("thread.send", json!({ "thread": thread, "text": "And the notes" }));
    let next = a_turn(&mut node).await;
    node.applied(&next.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 8, started()))).await;
    node.send(&NodeFrame::Entry(text_piece(&tid, 9, 9, false, "Working on it. "))).await;
    node.send(&NodeFrame::Entry(text_piece(&tid, 10, 10, false, &said))).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 11, failed(&streamed(&said))))).await;
    node.until("the end, acknowledged", |frame| acked(frame, &tid, 11)).await;
    let again = a_turn(&mut node).await;
    assert!(carries_on_after_mcp(&again), "{:?}", again.message.text);
}

/// An MCP server that is not there, cannot be read or refuses the sign-in
/// fails the same way every time: the turn fails with why, never run again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_permanent_mcp_failure_is_not_run_again() {
    let scratch = Scratch::new("transient-mcp-permanent");
    let (_hub, mut client, mut node, thread, tid, _, _) = a_thread(&scratch).await;
    let mut seq = 1;
    for (n, cause) in [
        "401 Unauthorized",
        "404 page not found",
        "exec: \"acme-mcp\": executable file not found in $PATH",
        "fork/exec /opt/acme/mcp: no such file or directory",
        "permission denied",
    ]
    .into_iter()
    .enumerate()
    {
        client.done("thread.send", json!({ "thread": thread, "text": format!("Build the release, take {n}") }));
        let turn = a_turn(&mut node).await;
        node.applied(&turn.id).await;
        shown_writing(&mut node, &tid, seq, failed(&streamed(&mcp_said(cause)))).await;
        seq += 3;
        let row = at_rest(&mut client, &thread);
        assert_eq!(row["last_turn"]["how"], "failed", "{cause}: {row}");
        no_turn(&mut node).await;
    }
}

/// Failing to start its MCP server every time, before any work, it runs
/// again at most [`MOST`] times in a row with its own message, then fails
/// with why.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_mcp_server_failing_every_time_is_bounded() {
    let scratch = Scratch::new("transient-mcp-budget");
    let (_hub, mut client, mut node, thread, tid, _, _) = a_thread(&scratch).await;
    client.done("thread.send", json!({ "thread": thread, "text": "Build the release" }));
    let said = mcp_said("EOF");
    let mut turn = a_turn(&mut node).await;
    let mut seq = 1;
    for n in 0..MOST {
        node.applied(&turn.id).await;
        shown_streaming(&mut node, &tid, seq, &said).await;
        seq += 3;
        turn = a_turn(&mut node).await;
        assert_eq!(turn.message.text, "Build the release", "run again {}", n + 1);
    }
    node.applied(&turn.id).await;
    shown_streaming(&mut node, &tid, seq, &said).await;
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "failed", "{row}");
    assert!(row["last_turn"].to_string().contains("failed to initialize"), "{row}");
    // Review 1, M2: its harness never read it, so past the budget the
    // message waits at the head of the queue, put back once under a
    // `failed-` id, never lost and not run again by itself.
    assert_eq!(queued_texts(&row), ["Build the release"], "kept: {row}");
    assert!(row["queued"][0]["id"].as_str().unwrap_or_default().starts_with("failed-"), "{row}");
    no_turn(&mut node).await;
}

// ── B96 follow-up 6: Google's passing 404, streamed as the reply ─────────

/// Antigravity's whole reply for Google's passing `404 NOT_FOUND`.
const ENTITY: &str = "Requested entity was not found.";

/// The 404 streamed as the whole reply, before any work: its harness never
/// read its message, and it runs again with it as it came.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_entity_not_found_streamed_before_any_work_runs_again_with_its_own_message() {
    let scratch = Scratch::new("transient-entity-first");
    let (_hub, mut client, mut node, thread, tid, _, _) = a_thread(&scratch).await;
    client.done("thread.send", json!({ "thread": thread, "text": "Build the release" }));
    let first = a_turn(&mut node).await;
    node.applied(&first.id).await;
    shown_streaming(&mut node, &tid, 1, ENTITY).await;
    let again = a_turn(&mut node).await;
    assert_eq!(again.message.text, "Build the release");
    assert!(again.message.id.starts_with("failed-"), "{}", again.message.id);
    node.applied(&again.id).await;
    shown(&mut node, &tid, 4, ended(TurnOutcome::Completed)).await;
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
    no_turn(&mut node).await;
}

/// The incident's shape: words and a tool call of its own, then the 404 as
/// the turn's last words. It runs again on a fresh process, told to carry
/// on, and why is said on the turn that was cut.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_entity_not_found_after_a_tool_call_carries_on() {
    use pill_proto::transcript::{ActionState, EntryBody};
    let scratch = Scratch::new("transient-entity-mid");
    let (_hub, mut client, mut node, thread, tid, _, _) = a_thread(&scratch).await;
    client.done("thread.send", json!({ "thread": thread, "text": "Build the release" }));
    let first = a_turn(&mut node).await;
    node.applied(&first.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 1, started()))).await;
    node.send(&NodeFrame::Entry(text_piece(&tid, 2, 2, false, "Let me read the file."))).await;
    let action = pill_proto::wire::EntryFrame {
        entry: Some(EntryBody::Action { label: "Read the file".into(), state: ActionState::Done, output: None, job: None, subagent: None, category: None, tool_id: None, visibility: None, integration: None, row_hint: None, inner_tools: Vec::new(), inner_calls: Vec::new(), created_entities: Vec::new(), inner_past: 0, images: Vec::new() }),
        ..text_piece(&tid, 3, 3, false, "")
    };
    node.send(&NodeFrame::Entry(action)).await;
    node.send(&NodeFrame::Entry(text_piece(&tid, 4, 4, false, ENTITY))).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 5, failed(&streamed(ENTITY))))).await;
    node.until("the end, acknowledged", |frame| acked(frame, &tid, 5)).await;
    let again = a_turn(&mut node).await;
    assert!(carries_on(&again), "{:?}", again.message.text);
    let events = client.events();
    let ends = events_of(&events, "thread.turn_ended", &thread);
    assert!(ends.iter().any(|end| end.to_string().contains(ENTITY) && end.to_string().contains(&format!("1 of {MOST}"))), "why is said: {ends:?}");
    node.applied(&again.id).await;
    shown(&mut node, &tid, 6, ended(TurnOutcome::Completed)).await;
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
    no_turn(&mut node).await;
}

/// A 404 that names a permanent cause beside Google's words fails at once,
/// never run again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_permanent_entity_not_found_is_not_run_again() {
    let scratch = Scratch::new("transient-entity-permanent");
    let (_hub, mut client, mut node, thread, tid, _, _) = a_thread(&scratch).await;
    let mut seq = 1;
    for (n, said) in [
        "404 Not Found: Requested entity was not found.",
        "Agent execution error: model not found: Requested entity was not found.",
    ]
    .into_iter()
    .enumerate()
    {
        client.done("thread.send", json!({ "thread": thread, "text": format!("Build the release, take {n}") }));
        let turn = a_turn(&mut node).await;
        node.applied(&turn.id).await;
        shown_writing(&mut node, &tid, seq, failed(&streamed(said))).await;
        seq += 3;
        let row = at_rest(&mut client, &thread);
        assert_eq!(row["last_turn"]["how"], "failed", "{said}: {row}");
        no_turn(&mut node).await;
    }
}

// ------------------------------------------ Token Efficiency Fix 4 (P2-5)

/// Files an item owed by `thread` and claimed by it; its id.
fn claimed_by(client: &mut Client, thread: &str) -> String {
    let filed = client.done("item.file", json!({ "thread": thread, "title": "Build the release", "claim": { "thread": thread, "lease": 3_600_000 } }));
    filed["output"]["item"].as_str().expect("the item's id").to_owned()
}

/// A worker's turn faults twice in a row (its harness having read its
/// message each time): the second run again waits its moment.
async fn faulted_twice(client: &mut Client, node: &mut StandIn, thread: &str, tid: &ThreadId) {
    client.done("thread.send", json!({ "thread": thread, "text": "Build the release" }));
    let first = a_turn(node).await;
    node.applied(&first.id).await;
    shown_writing(node, tid, 1, failed(INVALID)).await;
    let again = a_turn(node).await;
    assert!(carries_on(&again), "{:?}", again.message.text);
    node.applied(&again.id).await;
    shown_writing(node, tid, 4, failed(INVALID)).await;
}

/// The hub has run `thread` again a second time, the run again waiting its
/// moment: its cut turn's end says so.
fn run_again_waits(client: &mut Client, thread: &str) {
    wait("the second run again, waiting", QUICK, || {
        let events = client.events();
        events_of(&events, "thread.turn_ended", thread).iter().any(|end| end.to_string().contains(&format!("2 of {MOST}"))).then_some(())
    });
}

/// Review 1 P2-5 (e), first half: a worker's item closed while its run
/// again waits its moment after a passing fault. Its turn ends,
/// interrupted, saying why, and nothing is handed to its node.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn fix4_a_fenced_run_again_ends_interrupted_and_is_never_handed() {
    let scratch = Scratch::new("transient-fix4-fenced");
    let (_hub, mut client, mut node, thread, tid, _, _) = a_thread_with(&scratch, &[("PILL_HUB_RETRY_LEAST_MS", "2500")]).await;
    let item = claimed_by(&mut client, &thread);
    faulted_twice(&mut client, &mut node, &thread, &tid).await;
    run_again_waits(&mut client, &thread);
    client.done("item.close", json!({ "item": item, "proof": { "kind": "manual", "note": "Released elsewhere." } }));
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "interrupted", "{row}");
    assert!(row["last_turn"]["reason"].as_str().is_some_and(|why| why.contains("claim")), "says why: {row}");
    no_turn(&mut node).await;
    let row = client.thread(&thread).0;
    assert!(row["queued"].as_array().is_none_or(|queued| queued.is_empty()), "nothing left to run it: {row}");
}

/// Step 6 r4 (with HC-R2's pickups kept on disk): a run again fenced as
/// its item closed leaves nothing held to take up. The hub restarted
/// after its turn ended, and its node back, hand it nothing; it stays
/// ended, interrupted, with nothing queued.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn fix4r4_a_fenced_run_again_is_never_taken_up_after_a_restart() {
    let scratch = Scratch::new("transient-fix4r4-restart");
    let (mut hub, mut client, mut node, thread, tid, node_id, key) = a_thread_with(&scratch, &[("PILL_HUB_RETRY_LEAST_MS", "2500")]).await;
    let item = claimed_by(&mut client, &thread);
    faulted_twice(&mut client, &mut node, &thread, &tid).await;
    run_again_waits(&mut client, &thread);
    client.done("item.close", json!({ "item": item, "proof": { "kind": "manual", "note": "Released elsewhere." } }));
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "interrupted", "{row}");
    drop(node);
    hub.stop();
    hub.start_again();
    let mut client = hub.client();
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    no_turn(&mut node).await;
    let row = client.thread(&thread).0;
    assert_ne!(row["state"], "running", "taken up again after a restart: {row}");
    assert_eq!(row["last_turn"]["how"], "interrupted", "{row}");
    assert!(row["queued"].as_array().is_none_or(|queued| queued.is_empty()), "nothing left to run it: {row}");
}

/// Review 1 P2-5 (e), second half: the same, but the member steers the
/// worker while its run again waits: a person's words bypass the fence,
/// so the run again is handed over when its moment is up, and the
/// member's words reach the node with it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn fix4_a_members_steer_keeps_a_run_again_whose_item_closed() {
    let scratch = Scratch::new("transient-fix4-steer");
    let (_hub, mut client, mut node, thread, tid, _, _) = a_thread_with(&scratch, &[("PILL_HUB_RETRY_LEAST_MS", "2500")]).await;
    let item = claimed_by(&mut client, &thread);
    faulted_twice(&mut client, &mut node, &thread, &tid).await;
    run_again_waits(&mut client, &thread);
    client.done("thread.steer", json!({ "thread": thread, "text": "Skip the docs" }));
    client.done("item.close", json!({ "item": item, "proof": { "kind": "manual", "note": "Released elsewhere." } }));
    let again = a_turn(&mut node).await;
    assert_eq!(again.thread, tid);
    // Never fenced: still the same run, not ended for its claim.
    let row = client.thread(&thread).0;
    assert_eq!(row["state"], "running", "{row}");
    assert!(!row["last_turn"]["reason"].as_str().is_some_and(|why| why.contains("claim")), "never fenced: {row}");
    // The member's words: in the run again's message, or steered into it.
    let mut said = again.message.text.contains("Skip the docs");
    node.applied(&again.id).await;
    while !said {
        let Ok(frame) = node.next(Duration::from_millis(3_000)).await else { break };
        if let HubFrame::Steer(steer) = frame {
            said |= steer.thread == tid && steer.message.text.contains("Skip the docs");
        }
    }
    assert!(said, "the member's steer reached the node: {:?}", again.message.text);
}

// ------------------------------- Token Efficiency HC-R2 claim fencing

/// Its pickup fenced on its node going away: a worker's item closed while
/// its run again waits its moment (long, here), and its node goes away
/// past its time before that moment is up. Its pickup is not parked for
/// the node: its turn ends at once, interrupted, saying why, with no
/// notice that its node could not be reached, and nothing is handed once
/// its node is back.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn hcr2_a_run_again_whose_item_closed_is_fenced_as_its_node_goes_away() {
    let scratch = Scratch::new("transient-hcr2-away-fenced");
    let (hub, mut client, mut node, thread, tid, node_id, key) = a_thread_with(&scratch, &[("PILL_HUB_RETRY_LEAST_MS", "30000"), ("PILL_HUB_NODE_AWAY_MS", "800")]).await;
    let item = claimed_by(&mut client, &thread);
    faulted_twice(&mut client, &mut node, &thread, &tid).await;
    run_again_waits(&mut client, &thread);
    client.done("item.close", json!({ "item": item, "proof": { "kind": "manual", "note": "Released elsewhere." } }));
    node.close().await;
    // Long before its run again's own moment (30 s): ended by its node's
    // going away, and fenced there.
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "interrupted", "{row}");
    assert!(row["last_turn"]["reason"].as_str().is_some_and(|why| why.contains("claim")), "says why: {row}");
    let notices = client.get("rows", json!({ "kind": "notice" })).to_string();
    assert!(!notices.contains("could not be reached"), "no node-away notice for a fenced pickup: {notices}");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    no_turn(&mut node).await;
    let row = client.thread(&thread).0;
    assert_ne!(row["state"], "running", "never taken up: {row}");
    assert!(row["queued"].as_array().is_none_or(|queued| queued.is_empty()), "nothing left to run it: {row}");
}

/// The control: the same, but the member steers it while its run again
/// waits. A person's words bypass the fence: its pickup parks for its
/// node, and is handed once the node is back.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn hcr2_a_members_steer_parks_a_run_again_whose_item_closed_as_its_node_goes_away() {
    let scratch = Scratch::new("transient-hcr2-away-steer");
    let (hub, mut client, mut node, thread, tid, node_id, key) = a_thread_with(&scratch, &[("PILL_HUB_RETRY_LEAST_MS", "30000"), ("PILL_HUB_NODE_AWAY_MS", "800")]).await;
    let item = claimed_by(&mut client, &thread);
    faulted_twice(&mut client, &mut node, &thread, &tid).await;
    run_again_waits(&mut client, &thread);
    client.done("thread.steer", json!({ "thread": thread, "text": "Skip the docs" }));
    client.done("item.close", json!({ "item": item, "proof": { "kind": "manual", "note": "Released elsewhere." } }));
    node.close().await;
    let row = at_rest(&mut client, &thread);
    assert!(!row["last_turn"]["reason"].as_str().is_some_and(|why| why.contains("claim")), "never fenced: {row}");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let again = a_turn(&mut node).await;
    assert_eq!(again.thread, tid, "picked up once its node is back");
}

/// A held thread's turn shown begun at `seq`, with words of its own, still
/// open.
async fn running_on(node: &mut StandIn, thread: &ThreadId, seq: u64) {
    node.send(&NodeFrame::Entry(mark_piece(thread, seq, started()))).await;
    node.send(&NodeFrame::Entry(text_piece(thread, seq + 1, 1, false, "Working on it"))).await;
    node.until("the pieces, acknowledged", |frame| acked(frame, thread, seq + 1)).await;
}

/// A worker whose second passing fault in a row comes while it waits in
/// the queue for a printer another thread holds: its cut waits for the
/// printer, its run again bound to the claim it holds, and the carry-on
/// folded into its queue. The worker, its id, its item, the holder and
/// the printer.
async fn faulted_waiting_on_a_printer(client: &mut Client, node: &mut StandIn) -> (String, ThreadId, String, String, String) {
    let holder = client.created("thread.create", json!({ "title": "Print the report", "harness": "a-harness" }));
    let holder_id = thread_id(&holder);
    client.done("thread.send", json!({ "thread": holder, "text": "Print the report" }));
    let turn = a_turn(node).await;
    node.applied(&turn.id).await;
    running_on(node, &holder_id, 1).await;
    let printer = client.created("resource.add", json!({ "name": "The printer", "at_once": 1 }));
    client.done("resource.take", json!({ "resource": printer, "by": { "kind": "thread", "thread": holder } }));

    let worker = client.created("thread.create", json!({ "title": "Build the release", "harness": "a-harness" }));
    let worker_id = thread_id(&worker);
    let item = claimed_by(client, &worker);
    client.done("thread.send", json!({ "thread": worker, "text": "Build the release" }));
    let first = a_turn(node).await;
    assert_eq!(first.thread, worker_id);
    node.applied(&first.id).await;
    // The first fault runs again at once, bound to nothing.
    shown_writing(node, &worker_id, 1, failed(INVALID)).await;
    let again = a_turn(node).await;
    assert!(carries_on(&again), "{:?}", again.message.text);
    node.applied(&again.id).await;
    let took = client.done("resource.take", json!({ "resource": printer, "by": { "kind": "thread", "thread": worker } }));
    assert_eq!(took["output"]["kind"], "queued", "it waits behind the holder: {took}");
    // The second waits its moment, bound to its claim, and its cut waits
    // for the printer.
    shown_writing(node, &worker_id, 4, failed(INVALID)).await;
    wait("the run again, folded into its queue, waiting for the printer", QUICK, || {
        let (row, _) = client.thread(&worker);
        (row["state"] != "running" && row["queued"].to_string().contains("passing error")).then_some(())
    });
    (worker, worker_id, item, holder, printer)
}

/// No turn of `thread` is handed to `node` for a few seconds.
async fn no_turn_for(node: &mut StandIn, thread: &ThreadId) {
    let until = Instant::now() + Duration::from_secs(3);
    while let Some(left) = until.checked_duration_since(Instant::now()) {
        match node.next(left).await {
            Ok(HubFrame::StartTurn(turn)) if &turn.thread == thread => panic!("a fenced pickup ran: {:?}", turn.message.text),
            Ok(_) => {}
            Err(_) => return,
        }
    }
}

/// Resource wait, Case A: its item closed before its run again's moment is
/// up, while its cut waits for the printer (a resource: the thread waits
/// at rest, its place in line for the printer). At that moment it is fenced: its carry-on
/// leaves its queue and it leaves the queue for the printer, so nothing
/// runs once the printer is given back.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn hcr2_a_run_again_waiting_for_a_resource_whose_item_closed_leaves_the_line_when_due() {
    let scratch = Scratch::new("transient-hcr2-resource-a");
    let (_hub, mut client, mut node, _thread, _tid, _, _) = a_thread_with(&scratch, &[("PILL_HUB_RETRY_LEAST_MS", "3000")]).await;
    let (worker, worker_id, item, holder, printer) = faulted_waiting_on_a_printer(&mut client, &mut node).await;
    client.done("item.close", json!({ "item": item, "proof": { "kind": "manual", "note": "Released elsewhere." } }));
    let row = wait("the fenced worker's carry-on, off its queue", Duration::from_secs(15), || {
        let (row, _) = client.thread(&worker);
        (!row["queued"].to_string().contains("passing error")).then_some(row)
    });
    assert_ne!(row["state"], "running", "{row}");
    client.done("resource.give_back", json!({ "resource": printer, "by": { "kind": "thread", "thread": holder } }));
    no_turn_for(&mut node, &worker_id).await;
    assert_ne!(client.thread(&worker).0["state"], "running");
}

/// Resource wait, Case B: its run again's moment comes while its cut still
/// waits for the printer, its claim still its own: its wait and epoch are kept. Its item
/// closes after, still waiting; once the printer is given back and its
/// turn starts, the dispatch fences it: the turn ends, interrupted, saying
/// why, and nothing is handed to its node.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn hcr2_a_run_again_let_in_by_the_resource_after_its_item_closed_is_fenced_at_dispatch() {
    let scratch = Scratch::new("transient-hcr2-resource-b");
    let (_hub, mut client, mut node, _thread, _tid, _, _) = a_thread_with(&scratch, &[("PILL_HUB_RETRY_LEAST_MS", "1000")]).await;
    let (worker, worker_id, item, holder, printer) = faulted_waiting_on_a_printer(&mut client, &mut node).await;
    // Past its moment, still waiting for the printer.
    tokio::time::sleep(Duration::from_millis(3_000)).await;
    let row = client.thread(&worker).0;
    assert!(row["state"] != "running" && row["queued"].to_string().contains("passing error"), "still waiting for the printer: {row}");
    client.done("item.close", json!({ "item": item, "proof": { "kind": "manual", "note": "Released elsewhere." } }));
    client.done("resource.give_back", json!({ "resource": printer, "by": { "kind": "thread", "thread": holder } }));
    let row = wait("the fenced worker's turn, ended", QUICK, || {
        let (row, _) = client.thread(&worker);
        (row["state"] != "running" && row["state"] != "queued" && row["last_turn"]["reason"].as_str().is_some_and(|why| why.contains("claim"))).then_some(row)
    });
    assert_eq!(row["last_turn"]["how"], "interrupted", "{row}");
    assert!(!row["queued"].to_string().contains("passing error"), "its carry-on left its queue: {row}");
    no_turn_for(&mut node, &worker_id).await;
    // R2b-2: the printer it was let in with is given back.
    wait("the printer, given back", QUICK, || (!holders_of(&mut client, &printer).contains(&worker)).then_some(()));
}

/// Resource wait, Case C, the control: its claim still its own, the
/// carry-on runs once the printer is given back.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn hcr2_a_run_again_waiting_for_a_resource_still_claimed_runs_when_it_comes() {
    let scratch = Scratch::new("transient-hcr2-resource-c");
    let (_hub, mut client, mut node, _thread, _tid, _, _) = a_thread_with(&scratch, &[("PILL_HUB_RETRY_LEAST_MS", "1000")]).await;
    let (worker, worker_id, _item, holder, printer) = faulted_waiting_on_a_printer(&mut client, &mut node).await;
    tokio::time::sleep(Duration::from_millis(3_000)).await;
    client.done("resource.give_back", json!({ "resource": printer, "by": { "kind": "thread", "thread": holder } }));
    let turn = node
        .until("the worker's run again", |frame| match frame {
            HubFrame::StartTurn(turn) if turn.thread == worker_id => Some(turn.clone()),
            _ => None,
        })
        .await;
    assert!(carries_on(&turn), "{:?}", turn.message.text);
    assert!(!client.thread(&worker).0["last_turn"]["reason"].as_str().is_some_and(|why| why.contains("claim")));
}

/// The next turn of `thread` handed to `node`, any other's passed over.
async fn turn_of(node: &mut StandIn, thread: &ThreadId) -> StartTurn {
    tokio::time::timeout(
        QUICK,
        node.until("a turn of the thread", |frame| match frame {
            HubFrame::StartTurn(turn) if &turn.thread == thread => Some(turn.clone()),
            _ => None,
        }),
    )
    .await
    .expect("a turn of the thread in time")
}

/// The place of the node `node_id`.
fn place_of(client: &mut Client, node_id: &str) -> String {
    let places = client.get("rows", json!({ "kind": "place" }));
    places
        .as_array()
        .and_then(|rows| rows.iter().find(|row| row["row"]["node"] == node_id))
        .and_then(|row| row["row"]["id"].as_str())
        .unwrap_or_else(|| panic!("no place for the node {node_id}: {places}"))
        .to_owned()
}

/// Room wait: a claimed worker whose second passing fault in a row comes
/// as its place, two running there, is cut to room for one: its cut turn
/// waits in the queue for room (`queued`), its run again bound to its
/// claim, the carry-on folded into its queue. The worker, its id, its item
/// and the thread that holds the room, with its id.
async fn faulted_waiting_for_room(client: &mut Client, node: &mut StandIn, node_id: &str) -> (String, ThreadId, String, String, ThreadId) {
    let holder = client.created("thread.create", json!({ "title": "Print the report", "harness": "a-harness" }));
    let holder_id = thread_id(&holder);
    client.done("thread.send", json!({ "thread": holder, "text": "Print the report" }));
    let turn = turn_of(node, &holder_id).await;
    node.applied(&turn.id).await;
    running_on(node, &holder_id, 1).await;
    let worker = client.created("thread.create", json!({ "title": "Build the release", "harness": "a-harness" }));
    let worker_id = thread_id(&worker);
    let item = claimed_by(client, &worker);
    client.done("thread.send", json!({ "thread": worker, "text": "Build the release" }));
    let first = turn_of(node, &worker_id).await;
    node.applied(&first.id).await;
    // The first fault runs again at once, bound to nothing, with room.
    shown_writing(node, &worker_id, 1, failed(INVALID)).await;
    let again = turn_of(node, &worker_id).await;
    assert!(carries_on(&again), "{:?}", again.message.text);
    node.applied(&again.id).await;
    // Room for one from now on: the holder keeps it.
    let place = place_of(client, node_id);
    client.done("place.update", json!({ "place": place, "at_once": 1 }));
    shown_writing(node, &worker_id, 4, failed(INVALID)).await;
    wait("the run again, folded into its queue, waiting for room", QUICK, || {
        let (row, _) = client.thread(&worker);
        (row["state"] == "queued" && row["queued"].to_string().contains("passing error")).then_some(())
    });
    (worker, worker_id, item, holder, holder_id)
}

/// The holder's turn ends: its room is free.
async fn room_freed(node: &mut StandIn, holder_id: &ThreadId) {
    node.send(&NodeFrame::Entry(mark_piece(holder_id, 3, ended(TurnOutcome::Completed)))).await;
    node.until("the holder's end, acknowledged", |frame| acked(frame, holder_id, 3)).await;
}

/// Room wait (`queued`), Case A: its item closed before its run again's
/// moment is up. At that moment it is fenced: its carry-on leaves its
/// queue and it leaves the queue for room, so nothing runs once the room
/// is free.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn hcr2_a_run_again_waiting_for_room_whose_item_closed_leaves_the_queue_when_due() {
    let scratch = Scratch::new("transient-hcr2-room-a");
    let (_hub, mut client, mut node, _thread, _tid, node_id, _) = a_thread_with(&scratch, &[("PILL_HUB_RETRY_LEAST_MS", "3000")]).await;
    let (worker, worker_id, item, _holder, holder_id) = faulted_waiting_for_room(&mut client, &mut node, &node_id).await;
    client.done("item.close", json!({ "item": item, "proof": { "kind": "manual", "note": "Released elsewhere." } }));
    let row = wait("the fenced worker, out of the queue", Duration::from_secs(15), || {
        let (row, _) = client.thread(&worker);
        (row["state"] != "queued").then_some(row)
    });
    assert_ne!(row["state"], "running", "{row}");
    assert!(!row["queued"].to_string().contains("passing error"), "its carry-on left its queue: {row}");
    room_freed(&mut node, &holder_id).await;
    no_turn_for(&mut node, &worker_id).await;
    assert_ne!(client.thread(&worker).0["state"], "running");
}

/// Room wait (`queued`), Case B: its run again's moment comes while it
/// still waits for room, its claim its own: its wait and epoch are kept.
/// Its item closes after; once the room is free and its turn starts, the
/// dispatch fences it: the turn ends, interrupted, saying why, and nothing
/// is handed to its node.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn hcr2_a_run_again_let_in_by_the_room_after_its_item_closed_is_fenced_at_dispatch() {
    let scratch = Scratch::new("transient-hcr2-room-b");
    let (_hub, mut client, mut node, _thread, _tid, node_id, _) = a_thread_with(&scratch, &[("PILL_HUB_RETRY_LEAST_MS", "1000")]).await;
    let (worker, worker_id, item, _holder, holder_id) = faulted_waiting_for_room(&mut client, &mut node, &node_id).await;
    tokio::time::sleep(Duration::from_millis(3_000)).await;
    assert_eq!(client.thread(&worker).0["state"], "queued", "still waiting for room");
    client.done("item.close", json!({ "item": item, "proof": { "kind": "manual", "note": "Released elsewhere." } }));
    room_freed(&mut node, &holder_id).await;
    let row = wait("the fenced worker's turn, ended", QUICK, || {
        let (row, _) = client.thread(&worker);
        (row["state"] != "running" && row["state"] != "queued" && row["last_turn"]["reason"].as_str().is_some_and(|why| why.contains("claim"))).then_some(row)
    });
    assert_eq!(row["last_turn"]["how"], "interrupted", "{row}");
    assert!(!row["queued"].to_string().contains("passing error"), "its carry-on left its queue: {row}");
    no_turn_for(&mut node, &worker_id).await;
}

/// P2-1: a peer hands a worker its work and, while the worker's run again
/// waits its moment after a passing fault, steers it: the peer's words are
/// folded into the hub's carry-on. The worker's item closes and its node
/// goes away: the pickup is fenced. The hub's "carry on" goes; the peer's
/// words stay in its queue, as the peer's, held: neither the node coming
/// back nor anything else runs them by themselves.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn hcr2_a_peers_steer_folded_into_a_fenced_carry_on_is_held_as_theirs() {
    let scratch = Scratch::new("transient-hcr2-peer-steer");
    let (hub, mut client, mut node, _thread, _tid, node_id, key) = a_thread_with(&scratch, &[("PILL_HUB_RETRY_LEAST_MS", "30000"), ("PILL_HUB_NODE_AWAY_MS", "800")]).await;
    let peer = client.created("thread.create", json!({ "title": "Peer", "harness": "a-harness" }));
    let peer_id = thread_id(&peer);
    let worker = client.created("thread.create", json!({ "title": "Worker", "harness": "a-harness" }));
    let worker_id = thread_id(&worker);
    let item = claimed_by(&mut client, &worker);
    client.done("thread.send", json!({ "thread": peer, "text": "Hand the release over" }));
    let turn = turn_of(&mut node, &peer_id).await;
    node.applied(&turn.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&peer_id, 1, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, &peer_id, 1)).await;
    node.send(&NodeFrame::ToolCall(pill_proto::wire::ToolCallFrame { call: "c-1".into(), thread: peer_id.clone(), tool: "thread_send".into(), arguments: json!({ "thread": worker, "text": "Build the release" }), at: now_ms() })).await;
    let first = turn_of(&mut node, &worker_id).await;
    node.applied(&first.id).await;
    shown_writing(&mut node, &worker_id, 1, failed(INVALID)).await;
    let again = turn_of(&mut node, &worker_id).await;
    node.applied(&again.id).await;
    shown_writing(&mut node, &worker_id, 4, failed(INVALID)).await;
    run_again_waits(&mut client, &worker);
    node.send(&NodeFrame::ToolCall(pill_proto::wire::ToolCallFrame { call: "c-2".into(), thread: peer_id.clone(), tool: "thread_steer".into(), arguments: json!({ "thread": worker, "text": "Skip the docs" }), at: now_ms() })).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    client.done("item.close", json!({ "item": item, "proof": { "kind": "manual", "note": "Released elsewhere." } }));
    node.close().await;
    let row = at_rest(&mut client, &worker);
    assert_eq!(row["last_turn"]["how"], "interrupted", "{row}");
    assert!(row["last_turn"]["reason"].as_str().is_some_and(|why| why.contains("claim")), "fenced: {row}");
    let held = |row: &serde_json::Value| row["queued"].as_array().is_some_and(|queued| queued.iter().any(|m| m["text"].as_str().is_some_and(|text| text.contains("Skip the docs")) && m["by"]["kind"] == "thread"));
    assert!(held(&row), "the peer's words stay, as the peer's: {row}");
    assert!(!row["queued"].to_string().contains("passing error"), "the hub's carry-on went: {row}");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    no_turn_for(&mut node, &worker_id).await;
    let row = client.thread(&worker).0;
    assert_ne!(row["state"], "running", "never run by itself: {row}");
    assert!(held(&row), "still held: {row}");
}

/// R2-P2-1 (a): a worker's run again waits its moment; meanwhile it takes
/// its place in line for a printer another thread holds, and a peer steers
/// it, the peer's words folded into the hub's carry-on. Its item closes:
/// at its moment the pickup is fenced, the hub's "carry on" goes and the
/// peer's words stay, held, as the peer's. When the printer is given back,
/// the record lets the worker in and starts a turn on those words: nothing
/// is handed to its node, and they stay held.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn hcr2_a_fenced_peers_words_are_never_run_when_the_resource_comes() {
    let scratch = Scratch::new("transient-hcr2-resource-held");
    let (_hub, mut client, mut node, _thread, _tid, _, _) = a_thread_with(&scratch, &[("PILL_HUB_RETRY_LEAST_MS", "5000")]).await;
    let holder = client.created("thread.create", json!({ "title": "Print the report", "harness": "a-harness" }));
    let holder_id = thread_id(&holder);
    client.done("thread.send", json!({ "thread": holder, "text": "Print the report" }));
    let turn = turn_of(&mut node, &holder_id).await;
    node.applied(&turn.id).await;
    running_on(&mut node, &holder_id, 1).await;
    let printer = client.created("resource.add", json!({ "name": "The printer", "at_once": 1 }));
    client.done("resource.take", json!({ "resource": printer, "by": { "kind": "thread", "thread": holder } }));
    let peer = client.created("thread.create", json!({ "title": "Peer", "harness": "a-harness" }));
    let peer_id = thread_id(&peer);
    client.done("thread.send", json!({ "thread": peer, "text": "Watch the release" }));
    let turn = turn_of(&mut node, &peer_id).await;
    node.applied(&turn.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&peer_id, 1, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, &peer_id, 1)).await;

    let worker = client.created("thread.create", json!({ "title": "Worker", "harness": "a-harness" }));
    let worker_id = thread_id(&worker);
    let item = claimed_by(&mut client, &worker);
    client.done("thread.send", json!({ "thread": worker, "text": "Build the release" }));
    let first = turn_of(&mut node, &worker_id).await;
    node.applied(&first.id).await;
    shown_writing(&mut node, &worker_id, 1, failed(INVALID)).await;
    let again = turn_of(&mut node, &worker_id).await;
    node.applied(&again.id).await;
    shown_writing(&mut node, &worker_id, 4, failed(INVALID)).await;
    run_again_waits(&mut client, &worker);
    let took = client.done("resource.take", json!({ "resource": printer, "by": { "kind": "thread", "thread": worker } }));
    assert_eq!(took["output"]["kind"], "queued", "in line behind the holder: {took}");
    node.send(&NodeFrame::ToolCall(pill_proto::wire::ToolCallFrame { call: "c-1".into(), thread: peer_id.clone(), tool: "thread_steer".into(), arguments: json!({ "thread": worker, "text": "Skip the docs" }), at: now_ms() })).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    client.done("item.close", json!({ "item": item, "proof": { "kind": "manual", "note": "Released elsewhere." } }));

    let held = |row: &serde_json::Value| row["queued"].as_array().is_some_and(|queued| queued.iter().any(|m| m["text"].as_str().is_some_and(|text| text.contains("Skip the docs")) && m["by"]["kind"] == "thread"));
    let row = wait("the fenced run again's end", Duration::from_secs(15), || {
        let (row, _) = client.thread(&worker);
        (row["state"] != "running" && row["last_turn"]["reason"].as_str().is_some_and(|why| why.contains("claim"))).then_some(row)
    });
    assert!(held(&row), "the peer's words stay, as the peer's: {row}");
    assert!(!row["queued"].to_string().contains("passing error"), "the hub's carry-on went: {row}");
    client.done("resource.give_back", json!({ "resource": printer, "by": { "kind": "thread", "thread": holder } }));
    no_turn_for(&mut node, &worker_id).await;
    let row = client.thread(&worker).0;
    assert_ne!(row["state"], "running", "never run by itself: {row}");
    assert!(held(&row), "still held: {row}");
    // R2b-2: the fenced worker left the line for it, and keeps nothing.
    wait("the printer, free", QUICK, || (holders_of(&mut client, &printer).is_empty()).then_some(()));
}

/// Who holds `resource` now, by their thread ids.
fn holders_of(client: &mut Client, resource: &str) -> Vec<String> {
    let rows = client.get("rows", json!({ "kind": "resource" }));
    rows.as_array()
        .and_then(|rows| rows.iter().find(|row| row["row"]["id"] == resource))
        .and_then(|row| row["row"]["holders"].as_array().cloned())
        .unwrap_or_default()
        .iter()
        .filter_map(|holder| holder["by"]["thread"].as_str().map(str::to_owned))
        .collect()
}

/// R2b-1: a peer sends a worker an ordinary message while its run again
/// waits its moment; the worker's item closes and its run again is fenced.
/// Only what the hub folded in or put back is held: the peer's message,
/// sent as any is, runs once the fenced turn has ended.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn hcr2_a_peers_message_sent_as_any_runs_after_a_fenced_run_again() {
    let scratch = Scratch::new("transient-hcr2-peer-send");
    let (_hub, mut client, mut node, _thread, _tid, _, _) = a_thread_with(&scratch, &[("PILL_HUB_RETRY_LEAST_MS", "5000")]).await;
    let peer = client.created("thread.create", json!({ "title": "Peer", "harness": "a-harness" }));
    let peer_id = thread_id(&peer);
    client.done("thread.send", json!({ "thread": peer, "text": "Watch the release" }));
    let turn = turn_of(&mut node, &peer_id).await;
    node.applied(&turn.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&peer_id, 1, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, &peer_id, 1)).await;
    let worker = client.created("thread.create", json!({ "title": "Worker", "harness": "a-harness" }));
    let worker_id = thread_id(&worker);
    let item = claimed_by(&mut client, &worker);
    client.done("thread.send", json!({ "thread": worker, "text": "Build the release" }));
    let first = turn_of(&mut node, &worker_id).await;
    node.applied(&first.id).await;
    shown_writing(&mut node, &worker_id, 1, failed(INVALID)).await;
    let again = turn_of(&mut node, &worker_id).await;
    node.applied(&again.id).await;
    shown_writing(&mut node, &worker_id, 4, failed(INVALID)).await;
    run_again_waits(&mut client, &worker);
    node.send(&NodeFrame::ToolCall(pill_proto::wire::ToolCallFrame { call: "c-1".into(), thread: peer_id.clone(), tool: "thread_send".into(), arguments: json!({ "thread": worker, "text": "Count the links instead" }), at: now_ms() })).await;
    wait("the peer's message, queued", QUICK, || client.thread(&worker).0["queued"].to_string().contains("Count the links instead").then_some(()));
    client.done("item.close", json!({ "item": item, "proof": { "kind": "manual", "note": "Released elsewhere." } }));
    let next = turn_of(&mut node, &worker_id).await;
    assert!(next.message.text.contains("Count the links instead"), "the peer's message runs: {:?}", next.message.text);
    assert!(!next.message.text.contains("passing error"), "never the fenced carry-on: {:?}", next.message.text);
    let row = client.thread(&worker).0;
    assert!(row["last_turn"]["reason"].as_str().is_some_and(|why| why.contains("claim")), "the run again was fenced first: {row}");
}

/// R2c-1: a claimed worker (its claim still its own) holds a lock and, while
/// its run again waits its moment, takes its place in line for a printer
/// another thread holds; its node goes away and its pickup parks in its
/// queue, refused until its node is back. When the printer is given to it,
/// the turn the record starts is no held turn: it waits for its node,
/// keeping the lock and the printer, and the carry-on runs once its node
/// is back, both still its.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn hcr2_a_parked_worker_let_in_by_a_resource_keeps_what_it_holds_for_its_node() {
    let scratch = Scratch::new("transient-hcr2-parked-resources");
    let (hub, mut client, mut node, _thread, _tid, node_id, key) = a_thread_with(&scratch, &[("PILL_HUB_RETRY_LEAST_MS", "30000"), ("PILL_HUB_NODE_AWAY_MS", "800")]).await;
    let holder = client.created("thread.create", json!({ "title": "Print the report", "harness": "a-harness" }));
    let holder_id = thread_id(&holder);
    client.done("thread.send", json!({ "thread": holder, "text": "Print the report" }));
    let turn = turn_of(&mut node, &holder_id).await;
    node.applied(&turn.id).await;
    running_on(&mut node, &holder_id, 1).await;
    let printer = client.created("resource.add", json!({ "name": "The printer", "at_once": 1 }));
    let lock = client.created("resource.add", json!({ "name": "The release lock", "at_once": 1 }));
    client.done("resource.take", json!({ "resource": printer, "by": { "kind": "thread", "thread": holder } }));

    let worker = client.created("thread.create", json!({ "title": "Worker", "harness": "a-harness" }));
    let worker_id = thread_id(&worker);
    claimed_by(&mut client, &worker);
    client.done("thread.send", json!({ "thread": worker, "text": "Build the release" }));
    let first = turn_of(&mut node, &worker_id).await;
    node.applied(&first.id).await;
    client.done("resource.take", json!({ "resource": lock, "by": { "kind": "thread", "thread": worker } }));
    shown_writing(&mut node, &worker_id, 1, failed(INVALID)).await;
    let again = turn_of(&mut node, &worker_id).await;
    node.applied(&again.id).await;
    shown_writing(&mut node, &worker_id, 4, failed(INVALID)).await;
    run_again_waits(&mut client, &worker);
    let took = client.done("resource.take", json!({ "resource": printer, "by": { "kind": "thread", "thread": worker } }));
    assert_eq!(took["output"]["kind"], "queued", "in line behind the holder: {took}");

    // Its node goes away: the pickup parks in its queue for it.
    node.close().await;
    let parked = wait("the pickup, parked", QUICK, || {
        let (row, _) = client.thread(&worker);
        (row["state"] != "running" && row["queued"].to_string().contains("passing error")).then_some(row)
    });
    // The printer is given to it: a turn of its starts, and waits for its
    // node, never ended as held, keeping both.
    client.done("resource.give_back", json!({ "resource": printer, "by": { "kind": "thread", "thread": holder } }));
    wait("the printer, the worker's", QUICK, || holders_of(&mut client, &printer).contains(&worker).then_some(()));
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    let row = client.thread(&worker).0;
    assert!(!row["last_turn"]["reason"].as_str().is_some_and(|why| why.contains("wait for someone to act")), "never ended as held: {row}");
    assert_ne!(row["last_turn"]["turn"], serde_json::Value::Null, "{parked}");
    assert!(holders_of(&mut client, &printer).contains(&worker), "keeps the printer: {row}");
    assert!(holders_of(&mut client, &lock).contains(&worker), "keeps the lock: {row}");

    // Its node back: the carry-on runs, both still its.
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let pickup = turn_of(&mut node, &worker_id).await;
    assert!(carries_on(&pickup), "the parked carry-on runs: {:?}", pickup.message.text);
    assert!(holders_of(&mut client, &printer).contains(&worker), "still the printer's holder");
    assert!(holders_of(&mut client, &lock).contains(&worker), "still the lock's holder");
}

// --- asks raised in a turn a passing fault cuts (#37195) -----------------------

/// What a carry-on says of the asks its cut withdrew.
const WITHDRAWN_SAID: &str = "withdrawn when it was cut short";

/// The thread's agent, speaking as its thread with the token `turn` gave it.
fn agent_of(hub: &HubProcess, turn: &StartTurn) -> Client {
    let mut agent = Client::connect(&hub.socket(), json!({ "kind": "thread", "token": turn.token }));
    wait_token_good(&mut agent);
    agent
}

/// The agent asks `title` of the member, blocking its thread or not: the
/// ask's id.
fn agent_asks(agent: &mut Client, title: &str, blocking: bool) -> String {
    let raised = agent.done(
        "ask.raise",
        json!({
            "title": title,
            "blocking": blocking,
            "context": "The release thread is building version 4 and needs the member to say which version goes out before it tags it.",
            "parts": [{ "id": "p1", "kind": "text", "question": "Which version goes out?" }]
        }),
    );
    raised["output"]["ask"]["id"].as_str().unwrap_or_else(|| panic!("no ask: {raised}")).to_owned()
}

/// `thread`'s first turn, begun on its node at piece 1: the turn.
async fn begun(client: &mut Client, node: &mut StandIn, thread: &str, tid: &ThreadId) -> StartTurn {
    client.done("thread.send", json!({ "thread": thread, "text": "Build the release" }));
    let first = turn_of(node, tid).await;
    node.applied(&first.id).await;
    node.send(&NodeFrame::Entry(mark_piece(tid, 1, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, tid, 1)).await;
    first
}

/// Its harness writes at `seq`, then the provider's passing fault ends the
/// turn at `seq + 1`.
async fn faults_after_writing(node: &mut StandIn, tid: &ThreadId, seq: u64) {
    node.send(&NodeFrame::Entry(text_piece(tid, seq, 1, false, "Working on it"))).await;
    node.send(&NodeFrame::Entry(mark_piece(tid, seq + 1, failed(INVALID)))).await;
    node.until("the fault, acknowledged", |frame| acked(frame, tid, seq + 1)).await;
}

/// Asks the thread does not wait on (its agent's non-blocking ask, a
/// routine it proposed) outlive a passing fault that cuts the turn they
/// were raised in: still open, and the run again is the plain carry-on.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn asks_a_cut_turn_does_not_wait_on_stay_open_and_its_carry_on_is_plain() {
    let scratch = Scratch::new("transient-asks-open");
    let (hub, mut client, mut node, thread, tid, _, _) = a_thread(&scratch).await;
    let first = begun(&mut client, &mut node, &thread, &tid).await;
    let mut agent = agent_of(&hub, &first);
    let question = agent_asks(&mut agent, "Which version goes out?", false);
    let proposed = agent.done(
        "routine.propose",
        json!({ "scope": { "kind": "workspace" }, "name": "Weekly digest", "when": { "kind": "manual" }, "does": { "kind": "turn", "text": "Sum up the week" } }),
    );
    let proposal = proposed["output"]["ask"]["id"].as_str().unwrap_or_else(|| panic!("no proposal: {proposed}")).to_owned();
    for ask in [&question, &proposal] {
        let row = client.ask_row(ask);
        // Pill's, the default, is not written out.
        assert_eq!((&row["state"], row["from"].as_str().unwrap_or("pill"), &row["blocking"]), (&json!("open"), "pill", &json!(false)), "{row}");
    }

    faults_after_writing(&mut node, &tid, 2).await;
    let again = turn_of(&mut node, &tid).await;
    assert!(carries_on(&again), "{:?}", again.message.text);
    assert!(!again.message.text.contains(WITHDRAWN_SAID), "nothing was withdrawn: {:?}", again.message.text);
    for ask in [&question, &proposal] {
        assert_eq!(client.ask_row(ask)["state"], "open", "{ask} outlives the cut");
    }
}

/// A blocking ask its agent raised in a turn a passing fault cuts is
/// withdrawn, so the turn can run again, saying so; the run again is told,
/// by the ask's id and title, so it re-raises it if it still needs to. The
/// hub's carry-on it still is: said as the provider's error.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_blocking_ask_a_cut_withdraws_is_said_in_the_carry_on() {
    let scratch = Scratch::new("transient-ask-blocking");
    let hub = HubProcess::start(&scratch.dir, LEAST);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    // A node that reads system messages: the hub's carry-on is told as the
    // system's, with its summary.
    let features = ["durable_steer", pill_proto::wire::SYSTEM_MESSAGE_FEATURE];
    let mut node = match StandIn::hello_full(&hub.address(), &node_id, &key, None, false, &features).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    };
    let thread = client.created("thread.create", json!({ "title": "Build the release", "harness": "a-harness" }));
    let tid = thread_id(&thread);
    let first = begun(&mut client, &mut node, &thread, &tid).await;
    let mut agent = agent_of(&hub, &first);
    let blocking = agent_asks(&mut agent, "May I tag the release?\n   It goes out to everyone.", true);
    assert_eq!(client.ask_row(&blocking)["state"], "open");

    faults_after_writing(&mut node, &tid, 2).await;
    let again = turn_of(&mut node, &tid).await;
    let text = &again.message.text;
    assert!(carries_on(&again), "{text:?}");
    assert!(text.contains(WITHDRAWN_SAID), "{text:?}");
    assert!(text.contains(&format!("- `{blocking}` — May I tag the release? It goes out to everyone.")), "by id and title, on one line: {text:?}");
    assert_eq!(again.message.from, MessageFrom::System { summary: Some("Thread was resumed after provider error".into()) });
    let row = client.ask_row(&blocking);
    assert_eq!(row["state"], "withdrawn", "{row}");
    assert_eq!(row["withdrawn"]["note"], "the turn it was asked in was cut short", "that it was cut, never why: {row}");
}

/// A Hive thread's blocking ask about an item the hub would start, cut by a
/// passing fault: the record holds the item for the carry-on, and the
/// carry-on is told so by the item's id, with what becomes of it if the ask
/// is not raised again. Its other blocking ask, about no item, is said as
/// before (#39162 Minor 7).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cut_held_items_ask_is_said_with_its_item_in_the_carry_on() {
    let scratch = Scratch::new("transient-ask-cut-held");
    let (hub, mut client, mut node, _, _, _, _) = a_thread(&scratch).await;
    let (project, _) = client.project_with("Spring launch", json!({ "harness": "a-harness" }));
    let thread = client.created("thread.create", json!({ "title": "Hive", "project": project, "harness": "a-harness" }));
    let tid = thread_id(&thread);
    let filed = client.done("item.file", json!({ "thread": thread, "title": "Release the kit" }));
    let item = filed["output"]["item"].as_str().unwrap_or_else(|| panic!("no item: {filed}")).to_owned();
    let first = begun(&mut client, &mut node, &thread, &tid).await;
    let mut agent = agent_of(&hub, &first);
    let raised = agent.done(
        "ask.raise",
        json!({
            "title": "May I release the kit?",
            "blocking": true,
            "item": item,
            "context": "The kit goes out to the press once the member says yes: a test fixture.",
            "parts": [{ "id": "p1", "kind": "text", "question": "May it go out?" }]
        }),
    );
    let about = raised["output"]["ask"]["id"].as_str().unwrap_or_else(|| panic!("no ask: {raised}")).to_owned();
    let plain = agent_asks(&mut agent, "May I tag the release?", true);

    faults_after_writing(&mut node, &tid, 2).await;
    let again = turn_of(&mut node, &tid).await;
    let text = &again.message.text;
    assert!(carries_on(&again), "{text:?}");
    assert!(
        text.contains(&format!(
            "- `{about}` — May I release the kit? (`{item}` stays held for this turn; the hub starts it when this turn ends unless you raise this ask again or hold the item)"
        )),
        "the held item named, with what becomes of it: {text:?}"
    );
    assert!(text.contains(&format!("- `{plain}` — May I tag the release?\n")) || text.ends_with(&format!("- `{plain}` — May I tag the release?")), "about no item: said as before: {text:?}");
    for ask in [&about, &plain] {
        assert_eq!(client.ask_row(ask)["state"], "withdrawn", "{ask}");
    }
}

/// Leave its harness asked in a turn a passing fault cuts is withdrawn
/// (the process that waited on it is gone), and never said to the run
/// again as an ask of its agent's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_harness_request_a_cut_withdraws_is_not_said_in_the_carry_on() {
    let scratch = Scratch::new("transient-ask-harness");
    let (_hub, mut client, mut node, thread, tid, _, _) = a_thread(&scratch).await;
    begun(&mut client, &mut node, &thread, &tid).await;
    let ask: AskId = IdGen::new().id(now_ms());
    let question = AskQuestion { id: "engine-2".into(), header: "Approve command".into(), text: "It wants to run `make release`. Allow it?".into(), options: vec!["Yes".into(), "No".into()], ..AskQuestion::default() };
    let detail = AskDetail { kind: AskKind::Approve, state: AskState::Open, questions: vec![question], answers: Vec::new() };
    let piece = EntryFrame { open: true, entry: Some(EntryBody::Ask { ask: ask.clone() }), ask: Some(detail), ..text_piece(&tid, 2, 2, false, "") };
    node.send(&NodeFrame::Entry(piece)).await;
    node.until("the ask, acknowledged", |frame| acked(frame, &tid, 2)).await;
    let held = client.open_ask(&thread, &[]);
    assert_eq!((&held["id"], &held["from"]), (&json!(ask.as_str()), &json!("harness")), "{held}");

    faults_after_writing(&mut node, &tid, 3).await;
    let again = turn_of(&mut node, &tid).await;
    assert!(carries_on(&again), "{:?}", again.message.text);
    assert!(!again.message.text.contains(WITHDRAWN_SAID) && !again.message.text.contains(ask.as_str()), "{:?}", again.message.text);
    let row = wait("the harness's ask, withdrawn", QUICK, || {
        let row = client.ask_row(ask.as_str());
        (row["state"] == "withdrawn").then_some(row)
    });
    assert!(row["withdrawn"]["note"].as_str().is_some_and(|note| note.starts_with("the turn it was asked in was cut short")), "{row}");
}

/// A cut whose run again waits for room keeps what it says of a blocking
/// ask it withdrew in the carry-on it folds into its queue, and the turn
/// that runs once the room is free is told it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_carry_on_waiting_for_room_keeps_the_withdrawn_ask_it_says() {
    let scratch = Scratch::new("transient-ask-room");
    let (hub, mut client, mut node, thread, tid, node_id, _) = a_thread(&scratch).await;
    // Another thread runs beside it on the same machine.
    let busy = client.created("thread.create", json!({ "title": "Count the files", "harness": "a-harness" }));
    let busy_id = thread_id(&busy);
    client.done("thread.send", json!({ "thread": busy, "text": "Count the files" }));
    let counting = turn_of(&mut node, &busy_id).await;
    node.applied(&counting.id).await;
    running_on(&mut node, &busy_id, 1).await;
    let first = begun(&mut client, &mut node, &thread, &tid).await;
    let mut agent = agent_of(&hub, &first);
    let blocking = agent_asks(&mut agent, "May I tag the release?", true);
    // Room for one from now on: the other thread keeps it.
    let place = place_of(&mut client, &node_id);
    client.done("place.update", json!({ "place": place, "at_once": 1 }));

    faults_after_writing(&mut node, &tid, 2).await;
    let waiting = wait("the carry-on, heading its queue, waiting for room", QUICK, || {
        let row = client.thread(&thread).0;
        (row["state"] == "queued" && row["queued"].to_string().contains("passing error")).then_some(row)
    });
    let head = queued_texts(&waiting).into_iter().next().unwrap_or_default();
    assert!(head.contains(WITHDRAWN_SAID) && head.contains(&format!("- `{blocking}` — May I tag the release?")), "kept in its queue: {waiting}");
    assert_eq!(client.ask_row(&blocking)["state"], "withdrawn");

    room_freed(&mut node, &busy_id).await;
    let pickup = turn_of(&mut node, &tid).await;
    assert!(carries_on(&pickup), "{:?}", pickup.message.text);
    assert!(pickup.message.text.contains(&format!("- `{blocking}` — May I tag the release?")), "{:?}", pickup.message.text);
}

// --- the jobs a cut turn's thread still has going -------------------------------

/// What a carry-on says of the jobs its thread still has going.
const JOBS_SAID: &str = "Jobs of this thread still queued or running from before the interruption";

/// A job of `thread` running `command`, sent to its node; begun there with
/// `begun`.
async fn job_of(client: &mut Client, node: &mut StandIn, thread: &str, command: &str, begun: bool) -> JobId {
    let job: JobId = client.created("job.start", json!({ "thread": thread, "command": command, "notify_on_end": false })).parse().expect("a job's id");
    node.until("the job, sent", |frame| matches!(frame, HubFrame::RunJob(run) if run.job == job).then_some(())).await;
    if begun {
        node.send(&NodeFrame::JobOut(JobOut { job: job.clone(), out: JobOutKind::Started })).await;
        job_is(client, &job, "running");
    }
    job
}

/// `job`, begun on `node`, ends well there.
async fn job_ends(client: &mut Client, node: &mut StandIn, job: &JobId) {
    node.send(&NodeFrame::JobOut(JobOut { job: job.clone(), out: JobOutKind::Ended { exit_code: Some(0), stopped: false } })).await;
    job_is(client, job, "done");
}

fn job_is(client: &mut Client, job: &JobId, state: &str) {
    wait("the job's state", QUICK, || {
        let rows = client.get("rows", json!({ "kind": "job" }));
        rows.as_array().into_iter().flatten().any(|row| row["row"]["id"] == job.as_str() && row["row"]["state"] == state).then_some(())
    });
}

/// A turn cut as its node restarted is told, right after the hub's prompt,
/// which jobs its thread still has going: each by its id, how it stands and
/// its command, so none is started twice. Never one that ended, nor
/// another thread's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cut_turns_carry_on_names_the_jobs_its_thread_still_has_going() {
    let scratch = Scratch::new("transient-jobs-cut");
    let (_hub, mut client, mut node, thread, tid, _, _) = a_thread(&scratch).await;
    let other = client.created("thread.create", json!({ "title": "Count the files", "harness": "a-harness" }));
    // Its jobs run where it did: on the node.
    begun(&mut client, &mut node, &other, &thread_id(&other)).await;
    begun(&mut client, &mut node, &thread, &tid).await;
    let over = job_of(&mut client, &mut node, &thread, "cargo fmt", true).await;
    job_ends(&mut client, &mut node, &over).await;
    let theirs = job_of(&mut client, &mut node, &other, "wc -l", true).await;
    let running = job_of(&mut client, &mut node, &thread, "cd app &&\n  cargo test --locked", true).await;
    let queued = job_of(&mut client, &mut node, &thread, "make docs", false).await;

    let cut = TurnMark::Ended { outcome: TurnOutcome::Interrupted, error: Some("Run interrupted by engine restart".into()), how: Some(TurnEnd::Cut), grant: None, prompt_persisted: false, turn_id: None };
    node.send(&NodeFrame::Entry(text_piece(&tid, 2, 1, false, "Working on it"))).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 3, cut))).await;
    node.until("the cut, acknowledged", |frame| acked(frame, &tid, 3)).await;
    let again = turn_of(&mut node, &tid).await;
    let text = &again.message.text;
    let (prompt, said) = text.split_once("\n\n").unwrap_or_else(|| panic!("no jobs said: {text:?}"));
    assert_eq!(prompt, pill_hub::config::RECOVERY_PICKUP_PROMPT);
    assert!(said.starts_with(JOBS_SAID) && said.contains("`op_wait`") && said.contains("`job_output`"), "{text:?}");
    let mut want = [format!("- `{running}` (running) — cd app && cargo test --locked"), format!("- `{queued}` (queued) — make docs")];
    want.sort();
    assert_eq!(said.lines().skip(1).collect::<Vec<_>>(), want, "by id: {text:?}");
    assert!(!text.contains(over.as_str()) && !text.contains(theirs.as_str()), "{text:?}");
}

/// The jobs are read as the carry-on is handed: one that ended while it
/// waited its moment is not named, and a carry-on cut twice says them once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_carry_on_cut_twice_names_only_the_jobs_going_as_it_is_handed() {
    let scratch = Scratch::new("transient-jobs-twice");
    let (_hub, mut client, mut node, thread, tid, _, _) = a_thread_with(&scratch, &[("PILL_HUB_RETRY_LEAST_MS", "3000")]).await;
    begun(&mut client, &mut node, &thread, &tid).await;
    let first = job_of(&mut client, &mut node, &thread, "cargo build", true).await;
    let second = job_of(&mut client, &mut node, &thread, "cargo test", true).await;
    faults_after_writing(&mut node, &tid, 2).await;
    let again = turn_of(&mut node, &tid).await;
    assert!(carries_on(&again), "{:?}", again.message.text);
    for job in [&first, &second] {
        assert!(again.message.text.contains(&format!("- `{job}` (running)")), "{:?}", again.message.text);
    }

    // Begun, and cut again: its run again waits its moment, and a job ends.
    node.applied(&again.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 4, started()))).await;
    node.until("the run again's start, acknowledged", |frame| acked(frame, &tid, 4)).await;
    faults_after_writing(&mut node, &tid, 5).await;
    run_again_waits(&mut client, &thread);
    job_ends(&mut client, &mut node, &first).await;
    let last = turn_of(&mut node, &tid).await;
    let text = &last.message.text;
    assert!(carries_on(&last), "{text:?}");
    assert_eq!(text.matches(JOBS_SAID).count(), 1, "said once: {text:?}");
    assert!(text.contains(&format!("- `{second}` (running) — cargo test")) && !text.contains(first.as_str()), "{text:?}");
}

/// The least a sandbox provider answers: each sandbox a folder beside the
/// plugin, its commands run there.
#[cfg(target_os = "linux")]
const MOCK_SANDBOX: &str = r#"#!/bin/sh
root="$(dirname "$0")/boxes"; mkdir -p "$root"
c="$1"; shift
case "$c" in
describe) echo '{"api":1,"name":"Mock","fields":{}}' ;;
create) n="sb-$$"; mkdir "$root/$n"; echo "{\"id\":\"$n\",\"state\":\"starting\"}" ;;
status) shift; if [ -d "$root/$1" ]; then echo "{\"id\":\"$1\",\"state\":\"running\"}"; else echo '{"error":{"code":"not_found"}}'; exit 1; fi ;;
exec) shift; id="$1"; shift; cd "$root/$id" || exit 1; exec "$@" ;;
destroy) shift; rm -rf "$root/$1"; echo "{\"id\":\"$1\",\"state\":\"destroyed\"}" ;;
*) echo '{"error":{"code":"unsupported"}}'; exit 3 ;;
esac
"#;

/// The paired machine `id`, running remote commands, connected.
#[cfg(target_os = "linux")]
async fn a_machine(hub: &HubProcess, id: &str, key: &str) -> StandIn {
    match StandIn::hello_full(&hub.address(), id, key, None, false, &[pill_proto::wire::REMOTE_JOB_FEATURE]).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    }
}

/// A command of `thread` on the machine `on`, begun there.
#[cfg(target_os = "linux")]
async fn remote_job_of(client: &mut Client, node: &mut StandIn, thread: &str, on: &str) -> JobId {
    let job: JobId = client.created("job.start", json!({ "thread": thread, "command": "cargo test", "node": on, "notify_on_end": false })).parse().expect("a job's id");
    node.until("the job, sent", |frame| matches!(frame, HubFrame::RunJob(run) if run.job == job).then_some(())).await;
    node.send(&NodeFrame::JobOut(JobOut { job: job.clone(), out: JobOutKind::Started })).await;
    job_is(client, &job, "running");
    job
}

/// A hub restarted before the run again began makes its carry-on anew, and
/// names the jobs as they stand then: a sandbox job the hub took up again
/// and a job whose machine is not back yet still (it may run there), a job
/// whose machine came back without it no more. Both are on machines other
/// than the thread's own: its machine's welcome sets off the carry-on and
/// the look at its jobs at once, in no order.
#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_carry_on_made_again_after_a_hub_restart_names_only_the_jobs_that_outlived_it() {
    use std::os::unix::fs::PermissionsExt;
    let scratch = Scratch::new("transient-jobs-restart");
    let (mut hub, mut client, mut node, thread, tid, node_id, key) = a_thread(&scratch).await;
    let plugin_dir = scratch.dir.join("plugin");
    std::fs::create_dir_all(&plugin_dir).unwrap();
    let plugin = plugin_dir.join("pill-sandbox-mock");
    std::fs::write(&plugin, MOCK_SANDBOX).unwrap();
    std::fs::set_permissions(&plugin, std::fs::Permissions::from_mode(0o755)).unwrap();
    client.done("sandbox_provider.add", json!({ "kind": "custom", "plugin": plugin, "name": "Mock", "fields": {}, "use_for_heavy_jobs": true }));
    begun(&mut client, &mut node, &thread, &tid).await;
    let (lost_id, lost_key) = hub.pair("the mini");
    let (away_id, away_key) = hub.pair("the studio");
    let mut lost_on = a_machine(&hub, &lost_id, &lost_key).await;
    let mut away_on = a_machine(&hub, &away_id, &away_key).await;
    let lost = remote_job_of(&mut client, &mut lost_on, &thread, &lost_id).await;
    let away = remote_job_of(&mut client, &mut away_on, &thread, &away_id).await;
    // Held open until the test lets it go.
    let gate = scratch.dir.join("gate");
    std::fs::write(&gate, "").unwrap();
    let held = format!("echo begun; while [ -e '{}' ]; do sleep 0.05; done", gate.display());
    let sandboxed: JobId = client.created("job.start", json!({ "thread": thread, "command": held, "sandbox": { "upload": false }, "notify_on_end": false })).parse().expect("a job's id");
    wait("the sandbox job's command, begun", Duration::from_secs(30), || {
        let read = client.ask(json!({ "do": "read", "name": "job.output", "args": { "job": sandboxed, "after": 0 } }));
        read["result"]["chunks"].as_array().into_iter().flatten().any(|chunk| chunk["stream"] == "stdout" && chunk["text"].as_str().is_some_and(|text| text.contains("begun"))).then_some(())
    });
    job_is(&mut client, &sandboxed, "running");

    faults_after_writing(&mut node, &tid, 2).await;
    let again = turn_of(&mut node, &tid).await;
    for job in [&lost, &away, &sandboxed] {
        assert!(again.message.text.contains(&format!("- `{job}` (running)")), "{:?}", again.message.text);
    }
    drop((node, lost_on, away_on));
    drop(client);
    hub.stop();
    hub.start_again();
    let mut client = hub.client();
    // Back without its job, before the thread's machine is back.
    job_is(&mut client, &lost, "running");
    let _lost_on = a_machine(&hub, &lost_id, &lost_key).await;
    job_is(&mut client, &lost, "failed");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let carried = turn_of(&mut node, &tid).await;
    for job in [&away, &sandboxed] {
        job_is(&mut client, job, "running");
    }
    let text = &carried.message.text;
    assert!(carries_on(&carried), "{text:?}");
    assert_eq!(carried.id, again.id, "the same frame: a node that took it already does it once");
    for job in [&away, &sandboxed] {
        assert!(text.contains(&format!("- `{job}` (running)")), "{text:?}");
    }
    assert!(!text.contains(lost.as_str()), "{text:?}");
    std::fs::remove_file(&gate).unwrap();
    job_is(&mut client, &sandboxed, "done");
}

/// The run again of a worker's turn faulting twice in a row, in the second
/// of which its agent raised a blocking ask: the run again, applied,
/// begins at piece 4, the ask is raised, and the provider's passing
/// fault cuts it. The ask's id.
async fn asked_then_faulted_again(hub: &HubProcess, client: &mut Client, node: &mut StandIn, tid: &ThreadId, again: &StartTurn) -> String {
    node.send(&NodeFrame::Entry(mark_piece(tid, 4, started()))).await;
    node.until("the run again's start, acknowledged", |frame| acked(frame, tid, 4)).await;
    let mut agent = agent_of(hub, again);
    let blocking = agent_asks(&mut agent, "May I tag the release?", true);
    assert_eq!(client.ask_row(&blocking)["state"], "open");
    faults_after_writing(node, tid, 5).await;
    blocking
}

/// The hub's words left in `row`'s queue, if any: none of a carry-on, of
/// what it says of withdrawn asks, or of words a stop or fence kept.
fn no_hub_words_queued(row: &serde_json::Value) {
    let queued = row["queued"].to_string();
    assert!(!queued.contains(WITHDRAWN_SAID), "what the cut withdrew is the hub's, never kept: {row}");
    assert!(!queued.contains("stop-kept"), "nothing kept as someone's words: {row}");
    assert!(!queued.contains("passing error"), "the carry-on left the queue: {row}");
}

/// P1-1: a member stops a thread whose run again, after a blocking ask was
/// withdrawn in the cut, waits its moment. What the carry-on says of the
/// withdrawn ask is the hub's: it goes with the carry-on, never kept as
/// someone's words, never queued nor held; the member's next message runs
/// as their own, told nothing of it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_before_the_pickup_drops_what_it_says_of_withdrawn_asks() {
    let scratch = Scratch::new("transient-ask-stop");
    let (hub, mut client, mut node, thread, tid, _, _) = a_thread_with(&scratch, &[("PILL_HUB_RETRY_LEAST_MS", "3000")]).await;
    client.done("thread.send", json!({ "thread": thread, "text": "Build the release" }));
    let first = a_turn(&mut node).await;
    node.applied(&first.id).await;
    shown_writing(&mut node, &tid, 1, failed(INVALID)).await;
    let again = a_turn(&mut node).await;
    assert!(carries_on(&again), "{:?}", again.message.text);
    node.applied(&again.id).await;
    let blocking = asked_then_faulted_again(&hub, &mut client, &mut node, &tid, &again).await;
    run_again_waits(&mut client, &thread);
    assert_eq!(client.ask_row(&blocking)["state"], "withdrawn");

    tokio::time::sleep(Duration::from_millis(300)).await;
    client.done("thread.interrupt", json!({ "thread": thread }));
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "interrupted", "{row}");
    tokio::time::sleep(Duration::from_millis(3_000)).await;
    no_turn(&mut node).await;
    no_hub_words_queued(&client.thread(&thread).0);

    client.done("thread.send", json!({ "thread": thread, "text": "Ship it" }));
    let next = turn_of(&mut node, &tid).await;
    let text = &next.message.text;
    assert!(text.contains("Ship it"), "{text:?}");
    assert!(!text.contains(WITHDRAWN_SAID) && !text.contains(&blocking) && !carries_on(&next), "the hub's words are never sent after a stop: {text:?}");
}

/// P1-1, fenced: a claimed worker's run again waits for room, its carry-on
/// saying the blocking ask its cut withdrew; its item closes. The fence
/// lets the carry-on go whole, with what it says: nothing of it is held or
/// queued again, nothing runs once the room is free, and the member's next
/// message runs as their own, told nothing of it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_fenced_carry_on_waiting_for_room_drops_what_it_says_of_withdrawn_asks() {
    let scratch = Scratch::new("transient-ask-fence");
    let (hub, mut client, mut node, _thread, _tid, node_id, _) = a_thread_with(&scratch, &[("PILL_HUB_RETRY_LEAST_MS", "3000")]).await;
    let holder = client.created("thread.create", json!({ "title": "Print the report", "harness": "a-harness" }));
    let holder_id = thread_id(&holder);
    client.done("thread.send", json!({ "thread": holder, "text": "Print the report" }));
    let turn = turn_of(&mut node, &holder_id).await;
    node.applied(&turn.id).await;
    running_on(&mut node, &holder_id, 1).await;
    let worker = client.created("thread.create", json!({ "title": "Build the release", "harness": "a-harness" }));
    let worker_id = thread_id(&worker);
    let item = claimed_by(&mut client, &worker);
    client.done("thread.send", json!({ "thread": worker, "text": "Build the release" }));
    let first = turn_of(&mut node, &worker_id).await;
    node.applied(&first.id).await;
    shown_writing(&mut node, &worker_id, 1, failed(INVALID)).await;
    let again = turn_of(&mut node, &worker_id).await;
    assert!(carries_on(&again), "{:?}", again.message.text);
    node.applied(&again.id).await;
    // Room for one from now on: the holder keeps it.
    let place = place_of(&mut client, &node_id);
    client.done("place.update", json!({ "place": place, "at_once": 1 }));
    let blocking = asked_then_faulted_again(&hub, &mut client, &mut node, &worker_id, &again).await;
    let waiting = wait("the run again, folded into its queue, waiting for room", QUICK, || {
        let (row, _) = client.thread(&worker);
        (row["state"] == "queued" && row["queued"].to_string().contains("passing error")).then_some(row)
    });
    assert!(waiting["queued"].to_string().contains(WITHDRAWN_SAID), "said in the carry-on it waits with: {waiting}");
    assert_eq!(client.ask_row(&blocking)["state"], "withdrawn");

    client.done("item.close", json!({ "item": item, "proof": { "kind": "manual", "note": "Released elsewhere." } }));
    let row = wait("the fenced worker, out of the queue", Duration::from_secs(15), || {
        let (row, _) = client.thread(&worker);
        (row["state"] != "queued").then_some(row)
    });
    assert_ne!(row["state"], "running", "{row}");
    no_hub_words_queued(&row);
    room_freed(&mut node, &holder_id).await;
    no_turn_for(&mut node, &worker_id).await;
    no_hub_words_queued(&client.thread(&worker).0);

    client.done("thread.send", json!({ "thread": worker, "text": "Ship it" }));
    let next = turn_of(&mut node, &worker_id).await;
    let text = &next.message.text;
    assert!(text.contains("Ship it"), "{text:?}");
    assert!(!text.contains(WITHDRAWN_SAID) && !text.contains(&blocking) && !carries_on(&next), "the hub's words are never sent after a fence: {text:?}");
}
