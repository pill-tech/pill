//! A turn that signs in through Pill's own gateway (an API provider, or
//! pill-router through the gateway) is never started while the gateway is
//! not connected to the hub (it, or the hub, just restarted): it waits, and
//! goes once the gateway is back. One that was refused a sign-in all the
//! same in that window (Claude Code's `Not logged in · Please run /login`)
//! runs again from the thread's count of passing faults, each after a
//! wait, rather than once more at once and then failing for good. On its
//! own account, a refused sign-in is as it always was: once more, then it
//! fails.
//!
//! The hub keeps a stand-in for the gateway's program that never connects;
//! the test connects the gateway's end of the link itself, when it says.
//!
//! Run with `cargo test -p pill-hub --test restarts gateway_restart_auth::`.
//!
//! Unix only: its stand-in gateway is a `/bin/sh` script.
#![cfg(unix)]

use crate::common;

use std::os::unix::fs::PermissionsExt;
use std::time::Duration;

use common::*;
use pill_gateway::link::{GatewayLink, LinkSettings};
use pill_proto::wire::{HubFrame, NodeFrame, StartTurn, TurnEnd, TurnMark, TurnOutcome};
use pill_proto::ThreadId;
use serde_json::json;

const QUICK: Duration = Duration::from_secs(10);
/// Claude Code's own words, as the hub hears them, for a run whose gateway
/// was away (`claude/normalize.rs`).
const NOT_LOGGED_IN: &str = "Authentication failed — sign in to Claude again. Not logged in · Please run /login";
const MOST: usize = pill_hub::runner::MAX_TRANSIENT_RESUMES as usize;
/// The hub's least and most waits, short here.
const WAITS: &[(&str, &str)] = &[("PILL_HUB_RETRY_LEAST_MS", "100"), ("PILL_HUB_RETRY_MS", "400")];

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

/// Nothing of a turn (no thread made, no turn started) reaches the node
/// within `within`.
async fn nothing_sent(node: &mut StandIn, within: Duration) {
    let sent = tokio::time::timeout(
        within,
        node.until("nothing of a turn", |frame| match frame {
            HubFrame::StartTurn(_) | HubFrame::CreateThread(_) => Some(format!("{frame:?}")),
            _ => None,
        }),
    )
    .await;
    assert!(sent.is_err(), "sent while the gateway was away: {sent:?}");
}

async fn no_turn(node: &mut StandIn) {
    while let Ok(frame) = node.next(Duration::from_millis(1_500)).await {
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

/// The node shows a turn from `seq` to `seq + 2` in which its harness wrote
/// words before it ended with `end`.
async fn shown_writing(node: &mut StandIn, thread: &ThreadId, seq: u64, end: TurnMark) {
    node.send(&NodeFrame::Entry(mark_piece(thread, seq, started()))).await;
    node.send(&NodeFrame::Entry(text_piece(thread, seq + 1, 1, false, "Working on it"))).await;
    node.send(&NodeFrame::Entry(mark_piece(thread, seq + 2, end))).await;
    node.until("the end, acknowledged", |frame| acked(frame, thread, seq + 2)).await;
}

/// Waits until the hub holds the thread's turn for the gateway, as it logs:
/// until then the turn is still being prepared, which takes longer than any
/// set time on a busy machine.
fn held_for_the_gateway(hub: &HubProcess, thread: &ThreadId) {
    let said = format!("thread {thread}'s turn was not started: Pill's gateway is not connected to the hub yet");
    wait("the turn, held for the gateway", Duration::from_secs(20), || hub.log_text().contains(&said).then_some(()));
}

fn at_rest(client: &mut Client, thread: &str) -> serde_json::Value {
    wait("the turn's end", QUICK, || {
        let (row, _) = client.thread(thread);
        (row["state"] != "running").then_some(row)
    })
}

/// A program the hub keeps as its gateway that never connects to it.
fn stand_in_gateway(scratch: &Scratch) -> String {
    let path = scratch.dir.join("stand-in-gateway");
    std::fs::write(&path, "#!/bin/sh\nexec sleep 120\n").expect("the stand-in gateway is written");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("it runs");
    path.display().to_string()
}

/// The gateway's end of the link, connected to `hub` and welcomed.
async fn gateway_back(hub: &HubProcess) -> GatewayLink {
    let path = hub.data.join("gateway.sock");
    tokio::task::spawn_blocking(move || GatewayLink::connect(LinkSettings { path, ..LinkSettings::default() }))
        .await
        .expect("the link's task")
        .expect("the gateway is welcomed")
}

/// The harness through the gateway: a member-added one, put on an API
/// provider (as `tests/gateway.rs` does). On a sign-in of its own it would
/// never be.
const ON_API: &str = "a-harness";
/// A harness on its own account: Claude Code with no sign-in set up at the
/// hub (the node's own).
const OWN_ACCOUNT: &str = "claude-code";

/// Starts a hub keeping a gateway that never connects, a stand-in node and
/// a thread on `harness` there: [`ON_API`] on an API provider.
async fn a_thread(scratch: &Scratch, harness: &str) -> (HubProcess, Client, StandIn, String, ThreadId, String, String) {
    a_thread_with(scratch, harness, WAITS).await
}

/// [`a_thread`], with the hub's least and most waits `waits`.
async fn a_thread_with(scratch: &Scratch, harness: &str, waits: &[(&str, &str)]) -> (HubProcess, Client, StandIn, String, ThreadId, String, String) {
    let gateway = stand_in_gateway(scratch);
    let mut env = vec![("PILL_HUB_GATEWAY", gateway.as_str())];
    env.extend_from_slice(waits);
    let hub = HubProcess::start(&scratch.dir, &env);
    let mut client = hub.client();
    client.harness(harness);
    if harness == ON_API {
        let put = hub.cli_with(&["secret", "the-account-key"], "sk-not-a-real-key");
        assert_eq!(put["ok"], json!(true), "{put}");
        client.done("model.add", json!({ "name": "a-model" }));
        client.done(
            "account.add",
            json!({
                "name": "an-account", "provider": "a-provider", "kind": "key", "format": "messages",
                "address": "http://127.0.0.1:9", "credential": "the-account-key",
                "models": { "a-model": "a-model-there" },
            }),
        );
        client.done("harness.set_auth", json!({ "harness": harness, "mode": "api", "provider": "an-account" }));
    }
    let (node_id, key) = hub.pair("the laptop");
    let (node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let thread = client.created("thread.create", json!({ "title": "Build the release", "harness": harness }));
    let tid = thread_id(&thread);
    (hub, client, node, thread, tid, node_id, key)
}

/// Told to carry on after Pill's gateway was away, blaming no provider.
fn carries_on(turn: &StartTurn) -> bool {
    turn.message.text.contains("Pill's gateway auth was briefly unavailable") && turn.message.text.contains("Carry on") && !turn.message.text.contains("provider")
}

fn gateway_auth_said(ends: &[&serde_json::Value], attempt: usize) -> bool {
    let said = format!("{attempt} of {MOST}");
    ends.iter().any(|end| end.to_string().contains("Pill's gateway auth was briefly unavailable") && end.to_string().contains(&said))
}

/// R2: a turn through the gateway is not started while the gateway is
/// away: nothing is sent to its node, no turn starts in the record, and it
/// is not failed. Once the gateway is back, it goes.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_gateway_turn_waits_for_the_gateway_and_goes_once_it_is_back() {
    let scratch = Scratch::new("gateway-link-wait");
    let (hub, mut client, mut node, thread, _tid, _, _) = a_thread(&scratch, ON_API).await;
    client.done("thread.send", json!({ "thread": thread, "text": "Build the release" }));
    nothing_sent(&mut node, Duration::from_secs(3)).await;
    let (row, _) = client.thread(&thread);
    assert_ne!(row["last_turn"]["how"], "failed", "never failed for waiting: {row}");
    let events = client.events();
    // Admitted by the record, never started by the hub (`HubTurnStarted`,
    // `thread.turn_running`), nor ended.
    assert_eq!(events_of(&events, "thread.turn_started", &thread).len(), 1, "admitted once");
    assert!(events_of(&events, "thread.turn_running", &thread).is_empty(), "never started by the hub while it waits");
    assert!(events_of(&events, "thread.turn_ended", &thread).is_empty(), "nor ended");

    let _gateway = gateway_back(&hub).await;
    let turn = a_turn(&mut node).await;
    assert_eq!(turn.message.text, "Build the release");
    let events = client.events();
    assert_eq!(events_of(&events, "thread.turn_running", &thread).len(), 1, "started by the hub once the gateway is back");
}

/// R3: a turn through the gateway refused a sign-in twice in the window a
/// restart leaves runs again each time, after a wait, from the count of
/// passing faults, and ends well when the gateway lets it in.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_gateway_turn_refused_while_the_gateway_was_away_runs_again_and_ends_well() {
    let scratch = Scratch::new("gateway-auth-recovers");
    let (hub, mut client, mut node, thread, tid, _, _) = a_thread(&scratch, ON_API).await;
    let _gateway = gateway_back(&hub).await;
    client.done("thread.send", json!({ "thread": thread, "text": "Build the release" }));
    let first = a_turn(&mut node).await;
    node.applied(&first.id).await;
    shown_writing(&mut node, &tid, 1, failed(NOT_LOGGED_IN)).await;

    let again = a_turn(&mut node).await;
    assert!(carries_on(&again), "{:?}", again.message.text);
    assert!(gateway_auth_said(&events_of(&client.events(), "thread.turn_ended", &thread), 1), "said as the gateway's");
    node.applied(&again.id).await;
    shown_writing(&mut node, &tid, 4, failed(NOT_LOGGED_IN)).await;

    // Refused again: never failed as a sign-in that is wrong. Run again,
    // the second of three.
    let third = a_turn(&mut node).await;
    assert!(carries_on(&third), "{:?}", third.message.text);
    assert!(gateway_auth_said(&events_of(&client.events(), "thread.turn_ended", &thread), 2));
    assert_eq!(client.thread(&thread).0["state"], "running");
    node.applied(&third.id).await;
    shown(&mut node, &tid, 7, ended(TurnOutcome::Completed)).await;
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
    no_turn(&mut node).await;
}

/// R3: refused every time, it runs again at most three times in a row and
/// then fails with why; never once more after that.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn past_its_budget_a_gateway_turn_refused_every_time_fails_with_why() {
    let scratch = Scratch::new("gateway-auth-budget");
    let (hub, mut client, mut node, thread, tid, _, _) = a_thread(&scratch, ON_API).await;
    let _gateway = gateway_back(&hub).await;
    client.done("thread.send", json!({ "thread": thread, "text": "Build the release" }));
    let mut turn = a_turn(&mut node).await;
    let mut seq = 1;
    for n in 0..MOST {
        node.applied(&turn.id).await;
        shown_writing(&mut node, &tid, seq, failed(NOT_LOGGED_IN)).await;
        seq += 3;
        turn = a_turn(&mut node).await;
        assert!(carries_on(&turn), "run again {}: {:?}", n + 1, turn.message.text);
    }
    node.applied(&turn.id).await;
    shown_writing(&mut node, &tid, seq, failed(NOT_LOGGED_IN)).await;
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "failed", "{row}");
    assert!(row["last_turn"].to_string().contains("Not logged in"), "{row}");
    no_turn(&mut node).await;
}

/// R3 across a restart: the count is the thread's, kept on disk, so a hub
/// restarted between the runs again gives it no fresh budget. Back, the
/// turn waits for the gateway (R2) before it goes again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restart_keeps_the_gateway_turns_count_and_waits_for_the_gateway() {
    let scratch = Scratch::new("gateway-auth-restart");
    let (mut hub, mut client, mut node, thread, tid, node_id, key) = a_thread(&scratch, ON_API).await;
    let gateway = gateway_back(&hub).await;
    client.done("thread.send", json!({ "thread": thread, "text": "Build the release" }));
    let mut turn = a_turn(&mut node).await;
    let mut seq = 1;
    for _ in 0..2 {
        node.applied(&turn.id).await;
        shown_writing(&mut node, &tid, seq, failed(NOT_LOGGED_IN)).await;
        seq += 3;
        turn = a_turn(&mut node).await;
    }
    // The second run again, begun on the node: the hub restarts.
    node.applied(&turn.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, seq, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, &tid, seq)).await;
    drop(node);
    drop(gateway);
    hub.stop();
    hub.start_again();
    let mut client = hub.client();
    let (mut node, _) = StandIn::welcomed_live(&hub.address(), &node_id, &key, std::slice::from_ref(&tid)).await;
    // Refused in the window the restart left: the third and last run again,
    // which waits for the gateway to be back.
    node.send(&NodeFrame::Entry(mark_piece(&tid, seq + 1, failed(NOT_LOGGED_IN)))).await;
    node.until("the end, acknowledged", |frame| acked(frame, &tid, seq + 1)).await;
    seq += 2;
    nothing_sent(&mut node, Duration::from_secs(2)).await;
    assert_eq!(client.thread(&thread).0["state"], "running", "never failed for waiting");
    let _gateway = gateway_back(&hub).await;
    let third = a_turn(&mut node).await;
    assert!(carries_on(&third), "{:?}", third.message.text);
    node.applied(&third.id).await;
    shown_writing(&mut node, &tid, seq, failed(NOT_LOGGED_IN)).await;
    // Past three in a row, across the restart: it fails.
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "failed", "{row}");
    no_turn(&mut node).await;
}

/// A hub restarted before the run again began has lost the carry-on it
/// held in memory: told again under the same id, still as the gateway's
/// fault, never its provider's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restart_before_the_gateway_turns_run_again_began_still_blames_no_provider() {
    let scratch = Scratch::new("gateway-auth-restart-carry");
    let (mut hub, mut client, mut node, thread, tid, node_id, key) = a_thread(&scratch, ON_API).await;
    let gateway = gateway_back(&hub).await;
    client.done("thread.send", json!({ "thread": thread, "text": "Build the release" }));
    let first = a_turn(&mut node).await;
    node.applied(&first.id).await;
    shown_writing(&mut node, &tid, 1, failed(NOT_LOGGED_IN)).await;
    // The run again is sent; the node never takes it, and the hub restarts.
    let again = a_turn(&mut node).await;
    assert!(carries_on(&again), "{:?}", again.message.text);
    drop(node);
    drop(gateway);
    hub.stop();
    hub.start_again();
    let mut client = hub.client();
    let _gateway = gateway_back(&hub).await;
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let carried = a_turn(&mut node).await;
    assert!(carries_on(&carried), "{:?}", carried.message.text);
    assert_eq!(carried.message.id, again.message.id, "the carry-on restored under its own id");
    node.applied(&carried.id).await;
    shown(&mut node, &tid, 4, ended(TurnOutcome::Completed)).await;
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
}

/// On its own account (Claude Code with no sign-in set up at the hub: the
/// node's own), a refused sign-in is as it always was, gateway or not: run
/// once more at once, then, refused again before its harness wrote
/// anything, it fails (B110: one that wrote first runs once more again).
/// Never held for the gateway either.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_on_its_own_account_refused_twice_fails_as_before() {
    let scratch = Scratch::new("gateway-auth-own-account");
    let (_hub, mut client, mut node, thread, tid, _, _) = a_thread(&scratch, OWN_ACCOUNT).await;
    // The gateway never connects: an account's turn does not wait for it.
    client.done("thread.send", json!({ "thread": thread, "text": "Count the files" }));
    let first = a_turn(&mut node).await;
    node.applied(&first.id).await;
    shown_writing(&mut node, &tid, 1, failed(NOT_LOGGED_IN)).await;
    let again = a_turn(&mut node).await;
    assert!(again.message.text.contains("refused a sign-in"), "the run once more: {:?}", again.message.text);
    node.applied(&again.id).await;
    shown(&mut node, &tid, 4, failed(NOT_LOGGED_IN)).await;
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "failed", "{row}");
    assert!(row["last_turn"].to_string().contains("Not logged in"), "{row}");
    let events = client.events();
    assert!(!gateway_auth_said(&events_of(&events, "thread.turn_ended", &thread), 1), "never the gateway's");
    no_turn(&mut node).await;
}

/// The case seen after a restart: refused before its harness wrote
/// anything, so its harness never read its message. It runs again with
/// that message, as it came, never a bare carry-on, and ends well.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_gateway_turn_refused_before_its_harness_wrote_runs_again_with_its_own_message() {
    let scratch = Scratch::new("gateway-auth-unanswered");
    let (hub, mut client, mut node, thread, tid, _, _) = a_thread(&scratch, ON_API).await;
    let _gateway = gateway_back(&hub).await;
    client.done("thread.send", json!({ "thread": thread, "text": "Build the release" }));
    let first = a_turn(&mut node).await;
    node.applied(&first.id).await;
    shown(&mut node, &tid, 1, failed(NOT_LOGGED_IN)).await;
    let again = a_turn(&mut node).await;
    assert_eq!(again.message.text, "Build the release", "its own message, run again");
    assert!(again.message.id.starts_with("failed-"), "never joined by what waits: {}", again.message.id);
    assert!(gateway_auth_said(&events_of(&client.events(), "thread.turn_ended", &thread), 1), "said as the gateway's");
    node.applied(&again.id).await;
    shown(&mut node, &tid, 3, ended(TurnOutcome::Completed)).await;
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
    assert_eq!(row["queued"].as_array().map(Vec::len).unwrap_or(0), 0, "taken once: {row}");
    no_turn(&mut node).await;
}

/// A stop while a turn waits for the gateway ends it there, saying so, and
/// it never runs once the gateway is back.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_while_a_turn_waits_for_the_gateway_ends_it_and_it_never_runs() {
    let scratch = Scratch::new("gateway-link-stop");
    let (hub, mut client, mut node, thread, tid, _, _) = a_thread(&scratch, ON_API).await;
    client.done("thread.send", json!({ "thread": thread, "text": "Build the release" }));
    held_for_the_gateway(&hub, &tid);
    nothing_sent(&mut node, Duration::from_millis(1_500)).await;
    client.done("thread.interrupt", json!({ "thread": thread }));
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "interrupted", "{row}");
    assert!(row["last_turn"].to_string().contains("waited for Pill's gateway to connect"), "{row}");
    assert!(!row["last_turn"].to_string().contains("the record to say how it starts"), "{row}");
    assert_eq!(row["queued"].as_array().map(Vec::len).unwrap_or(0), 0, "its message left the queue: {row}");
    let _gateway = gateway_back(&hub).await;
    nothing_sent(&mut node, Duration::from_secs(3)).await;
}

/// The gateway back, a turn that waits for it goes at the hub's next tick,
/// not at the end of its wait: here the first wait alone is 8 s.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_waiting_for_the_gateway_goes_as_soon_as_it_is_back() {
    let scratch = Scratch::new("gateway-link-wake");
    let long = [("PILL_HUB_RETRY_LEAST_MS", "8000"), ("PILL_HUB_RETRY_MS", "60000")];
    let (hub, mut client, mut node, thread, _tid, _, _) = a_thread_with(&scratch, ON_API, &long).await;
    client.done("thread.send", json!({ "thread": thread, "text": "Build the release" }));
    nothing_sent(&mut node, Duration::from_millis(1_000)).await;
    let _gateway = gateway_back(&hub).await;
    let back = std::time::Instant::now();
    let turn = tokio::time::timeout(
        Duration::from_secs(4),
        node.until("a turn", |frame| match frame {
            HubFrame::StartTurn(turn) => Some(turn.clone()),
            _ => None,
        }),
    )
    .await
    .expect("dispatched within a tick or two of the gateway's return, never after its 8 s wait");
    assert_eq!(turn.message.text, "Build the release");
    eprintln!("dispatched {:?} after the gateway was back", back.elapsed());
}
