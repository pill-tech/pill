//! A worker waiting out a usage limit, a passing overload, a job whose end
//! wakes it or its role's room keeps its live item claims: the hub renews
//! each one as its lease nears its end, through the hub's own wiring, for
//! the default lease, on the same claim (epoch kept), never as activity on
//! it (its idle marks stay).
//!
//! - A turn held at a limit (429, its limit watch holds it): renewed by the
//!   watch's periodic look.
//! - A turn held after an overload (529: no limit watch holds it): renewed
//!   by the orphaned-claim sweep's keepalive.
//! - A turn run again after a passing provider fault, waiting to be handed
//!   over: renewed by the same sweep.
//! - A thread stopped for good at a limit and watched: renewed by the
//!   watch's periodic look.
//! - A claim taken back (and taken again by another thread) or lapsed is
//!   never revived nor renewed for the parked thread.
//! - A held turn run again (`Runner::on_retry`), or woken as its model
//!   changes (`Runner::wake_gated`), has its live claim topped up to the
//!   default lease, as a limit watch's wake or resume does.
//! - A turn held again keeps alive the claims it took as it ran again.
//! - A thread at rest waiting on a job queued or running whose end wakes it
//!   (`notify_on_end`), its own or one it started on another thread: renewed
//!   by the sweep's keepalive until the job ends; never for a job whose end
//!   wakes nobody, for the thread a job runs in where its end wakes another,
//!   nor for an archived thread. A job row that names no thread in words
//!   keeps no other thread's claims from being renewed.
//! - A thread waiting in the queue for its role to have room (`at_once`):
//!   renewed by the sweep's keepalive until it is let in, then it runs on
//!   the same claim, whether its last turn completed or failed.
//!
//! Run with `cargo test -p pill-hub --test limits limit_claim_keepalive::`.

use crate::common;

use std::time::Duration;

use common::*;
use pill_proto::wire::{HubFrame, JobOut, JobOutKind, NodeFrame, StartTurn, TurnEnd, TurnMark, TurnOutcome};
use pill_proto::{JobId, ThreadId};
use serde_json::{json, Value};

const QUICK: Duration = Duration::from_secs(20);
/// The default lease a keepalive renews for (`DEFAULT_ITEM_LEASE_MS`).
const DEFAULT_LEASE: i64 = 30 * 60 * 1_000;
/// A short lease: inside the keepalive's margin from the start.
const SHORT_LEASE: i64 = 5 * 60 * 1_000;
/// A lease just past the keepalive's margin (`LIMIT_LEASE_RENEW_MARGIN_MS`,
/// 10 minutes, at least twice each period here): due for renewal 6 s after
/// it is claimed, so no keepalive renews it before its thread is seen
/// parked, and the renewal that follows is the parked path's own.
const DUE_SOON_LEASE: i64 = 10 * 60 * 1_000 + 6_000;
const LIMITED: &str = "429 Too Many Requests";
/// The limit watch's period where a thread is stopped at a limit: its
/// first look (and so the held path's keepalive) comes well after the
/// stop, so the stopped path is the one that renews.
const WATCH_LOOK_MS: &str = "3000";
const OVERLOADED: &str = r#"API Error: 529 {"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#;

fn failed(error: &str) -> TurnMark {
    TurnMark::Ended { outcome: TurnOutcome::Failed, error: Some(error.into()), how: Some(TurnEnd::Failed), grant: None, prompt_persisted: false, turn_id: None }
}

/// Runs one turn on the stand-in to its end: started at `seq`, ended at
/// `seq + 1` with `end`.
async fn run(node: &mut StandIn, thread: &ThreadId, turn: &StartTurn, seq: u64, end: TurnMark) {
    node.applied(&turn.id).await;
    node.send(&NodeFrame::Entry(mark_piece(thread, seq, started()))).await;
    node.send(&NodeFrame::Entry(mark_piece(thread, seq + 1, end))).await;
    node.until("the end, acknowledged", |frame| acked(frame, thread, seq + 1)).await;
}

/// The next turn of `thread`, any other thread's passed over.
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

fn item_row(client: &mut Client, item: &str) -> Value {
    let rows = client.get("rows", json!({ "kind": "item" }));
    rows.as_array()
        .and_then(|rows| rows.iter().find(|row| row["row"]["id"] == item))
        .map(|row| row["row"].clone())
        .unwrap_or_else(|| panic!("no item {item}: {rows}"))
}

fn claim_of(client: &mut Client, item: &str) -> Value {
    item_row(client, item)["claim"].clone()
}

/// Files an item claimed by `thread` for `lease` ms; its id.
fn claimed_by(client: &mut Client, thread: &str, title: &str, lease: i64) -> String {
    let filed = client.done("item.file", json!({ "thread": thread, "title": title, "claim": { "thread": thread, "lease": lease } }));
    filed["output"]["item"].as_str().expect("the item's id").to_owned()
}

/// Waits for `item`'s claim to be renewed past its first lease end
/// (`first`, as claimed), and checks it is the same claim, renewed for the
/// default lease, its idle marks as they were once its thread was parked
/// (`parked`: its turn's own start and end are no keepalive's). `parked`
/// must be taken before any renewal (its lease still the first one), or
/// the idle marks it holds would be the keepalive's own and prove nothing.
fn renewed(client: &mut Client, item: &str, first: &Value, parked: &Value, asked: i64, by: &str) -> Value {
    let first_until = first["lease_until"].as_i64().expect("its lease");
    assert_eq!(parked["lease_until"], first["lease_until"], "{by}: the premise: parked before any renewal: {parked}");
    assert_eq!(parked["epoch"], first["epoch"], "{by}: the premise: parked on the first claim: {parked}");
    let claim = wait(&format!("the claim renewed by {by}"), QUICK, || {
        let claim = claim_of(client, item);
        (claim["lease_until"].as_i64().unwrap_or_default() > first_until).then_some(claim)
    });
    assert_eq!(claim["thread"], first["thread"], "{by}: {claim}");
    assert_eq!(claim["epoch"], first["epoch"], "{by}: the same claim: {claim}");
    let until = claim["lease_until"].as_i64().unwrap_or_default();
    assert!(until >= asked + DEFAULT_LEASE - 1_000 && until <= now_ms() + DEFAULT_LEASE, "{by}: renewed for the default lease: {claim}");
    for mark in ["active_at", "nudged_at", "idle_check_ins"] {
        assert_eq!(claim[mark], parked[mark], "{by}: the hub's renewal is no activity ({mark}): {claim}");
    }
    claim
}

/// (a) A turn held at a usage limit (its limit watch holds it) keeps its
/// claim: the watch's periodic look renews it for the default lease.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_limit_held_workers_claim_is_kept_alive_by_the_limit_watch() {
    let scratch = Scratch::new("keepalive-limit-held");
    // Held a minute before it tries again; the orphan sweep out of the
    // way; the watch's first look seconds after the hold, so its claim is
    // seen parked before any renewal.
    let hub = HubProcess::start(
        &scratch.dir,
        &[("PILL_HUB_RETRY_MS", "60000"), ("PILL_HUB_RETRY_LEAST_MS", "50"), ("PILL_HUB_LIMIT_WATCH_MS", "3000"), ("PILL_ORPHAN_CLAIM_SWEEP_MS", "3600000")],
    );
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let worker = client.created("thread.create", json!({ "title": "Worker", "harness": "a-harness" }));
    let wid = thread_id(&worker);
    let item = claimed_by(&mut client, &worker, "Count the files", DUE_SOON_LEASE);
    let first = claim_of(&mut client, &item);
    client.done("thread.send", json!({ "thread": worker, "text": "Count the files" }));
    let turn = turn_of(&mut node, &wid).await;
    let asked = now_ms();
    run(&mut node, &wid, &turn, 1, failed(LIMITED)).await;
    assert_eq!(client.thread(&worker).0["state"], "running", "the premise: held at the limit");
    let parked = claim_of(&mut client, &item);
    renewed(&mut client, &item, &first, &parked, asked, "the limit watch");
    node.close().await;
}

/// (b) A turn held after an overload (529: no limit watch holds it) keeps
/// its claim: the orphaned-claim sweep's keepalive renews it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_overload_held_workers_claim_is_kept_alive_by_the_sweep() {
    let scratch = Scratch::new("keepalive-overload-held");
    // Held a minute before it tries again; the limit watch's looks far
    // off; the sweep a second and a half apart, so its claim is seen
    // parked before the sweep's keepalive renews it.
    let hub = HubProcess::start(
        &scratch.dir,
        &[("PILL_HUB_RETRY_MS", "60000"), ("PILL_HUB_RETRY_LEAST_MS", "50"), ("PILL_HUB_LIMIT_WATCH_MS", "600000"), ("PILL_ORPHAN_CLAIM_SWEEP_MS", "1500")],
    );
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let worker = client.created("thread.create", json!({ "title": "Worker", "harness": "a-harness" }));
    let wid = thread_id(&worker);
    let item = claimed_by(&mut client, &worker, "Count the files", DUE_SOON_LEASE);
    let first = claim_of(&mut client, &item);
    client.done("thread.send", json!({ "thread": worker, "text": "Count the files" }));
    let turn = turn_of(&mut node, &wid).await;
    let asked = now_ms();
    run(&mut node, &wid, &turn, 1, failed(OVERLOADED)).await;
    assert_eq!(client.thread(&worker).0["state"], "running", "the premise: held after the overload");
    let parked = claim_of(&mut client, &item);
    renewed(&mut client, &item, &first, &parked, asked, "the sweep");
    node.close().await;
}

/// (b2) A turn run again after a passing provider fault that waits to be
/// handed over (minutes, in an outage) keeps its claim: the same sweep
/// renews it, so it is not fenced for a lease that lapsed as it waited.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_claim_is_kept_alive_while_a_run_again_waits_out_a_provider_fault() {
    const RESET: &str = r#"harness protocol error: session/new: Internal error (code -32603): {"details":"Network connection failed to CCPA API: [Errno 104] Connection reset by peer"}"#;
    let scratch = Scratch::new("keepalive-run-again");
    let hub = HubProcess::start(
        &scratch.dir,
        &[("PILL_HUB_TRANSIENT_RESUME_MS", "60000"), ("PILL_HUB_LIMIT_WATCH_MS", "600000"), ("PILL_ORPHAN_CLAIM_SWEEP_MS", "1500")],
    );
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let worker = client.created("thread.create", json!({ "title": "Worker", "harness": "a-harness" }));
    let wid = thread_id(&worker);
    client.done("thread.send", json!({ "thread": worker, "text": "Count the files" }));
    let turn = turn_of(&mut node, &wid).await;
    run(&mut node, &wid, &turn, 1, failed(RESET)).await;
    // The first run again goes at once; the second waits a minute.
    let again = turn_of(&mut node, &wid).await;
    let item = claimed_by(&mut client, &worker, "Count the files", DUE_SOON_LEASE);
    let first = claim_of(&mut client, &item);
    let asked = now_ms();
    run(&mut node, &wid, &again, 3, failed(RESET)).await;
    // Its end is acknowledged before the record cuts its turn, which is
    // activity on its claim: seen parked only once the hub says it waits.
    wait("the run again waiting", QUICK, || hub.log_text().contains("(2 of ").then_some(()));
    assert_eq!(client.thread(&worker).0["state"], "running", "the premise: it waits to run again");
    let parked = claim_of(&mut client, &item);
    renewed(&mut client, &item, &first, &parked, asked, "the sweep");
    node.close().await;
}

/// (b3) The same for a turn held at a usage limit first, that then ran
/// again: its limit watch names it until its next look, minutes off here,
/// and that look only lets it go. The sweep renews its claim all the same.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_claim_is_kept_alive_while_a_run_again_waits_on_a_thread_its_limit_watch_still_names() {
    const RESET: &str = r#"harness protocol error: session/new: Internal error (code -32603): {"details":"Network connection failed to CCPA API: [Errno 104] Connection reset by peer"}"#;
    let scratch = Scratch::new("keepalive-run-again-watched");
    let hub = HubProcess::start(
        &scratch.dir,
        &[
            ("PILL_HUB_RETRY_MS", "500"),
            ("PILL_HUB_RETRY_LEAST_MS", "50"),
            ("PILL_HUB_TRANSIENT_RESUME_MS", "60000"),
            ("PILL_HUB_LIMIT_WATCH_MS", "600000"),
            ("PILL_ORPHAN_CLAIM_SWEEP_MS", "1500"),
        ],
    );
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let worker = client.created("thread.create", json!({ "title": "Worker", "harness": "a-harness" }));
    let wid = thread_id(&worker);
    client.done("thread.send", json!({ "thread": worker, "text": "Count the files" }));
    let turn = turn_of(&mut node, &wid).await;
    run(&mut node, &wid, &turn, 1, failed(LIMITED)).await;
    // Held at the limit, then run again: the watch still names it.
    let held = turn_of(&mut node, &wid).await;
    assert!(held.message.id.starts_with("again-"), "the premise: the held turn run again: {}", held.message.id);
    assert!(hub.log_text().contains("started the usage-limit watch of a-harness"), "the premise: its limit watch held it: {}", hub.log_text());
    run(&mut node, &wid, &held, 3, failed(RESET)).await;
    // The first run again goes at once; the second waits a minute.
    let again = turn_of(&mut node, &wid).await;
    let item = claimed_by(&mut client, &worker, "Count the files", DUE_SOON_LEASE);
    let first = claim_of(&mut client, &item);
    let asked = now_ms();
    run(&mut node, &wid, &again, 5, failed(RESET)).await;
    wait("the run again waiting", QUICK, || hub.log_text().contains("(2 of ").then_some(()));
    assert_eq!(client.thread(&worker).0["state"], "running", "the premise: it waits to run again");
    let parked = claim_of(&mut client, &item);
    renewed(&mut client, &item, &first, &parked, asked, "the sweep");
    node.close().await;
}

/// A limit naming a wait past the hub's long-wait handoff (5 minutes):
/// the turn is not held, its harness's watch resumes it once it passes.
const LIMITED_LONG: &str = "429 Too Many Requests: rate limit reached. Retry-After: 900";

/// A thread's turn that stops at a limit naming a long wait: handed to its
/// harness's watch at once, never run again (a run again tops its claims
/// up to the default lease, `Runner::on_retry`, which would leave them
/// outside the watch's margin): the thread waits on its watch. Never held,
/// its test needs none of the hub's retry knobs (`PILL_HUB_RETRY_*`).
async fn stopped_at_a_limit(client: &mut Client, node: &mut StandIn, thread: &str, text: &str) {
    let tid = thread_id(thread);
    client.done("thread.send", json!({ "thread": thread, "text": text }));
    let first = turn_of(node, &tid).await;
    run(node, &tid, &first, 1, failed(LIMITED_LONG)).await;
    let row = wait("the turn failed for good", QUICK, || {
        let (row, _) = client.thread(thread);
        (row["state"] != "running").then_some(row)
    });
    assert_eq!(row["last_turn"]["how"], "failed", "{row}");
}

/// (c) A thread stopped for good at a limit, watched, keeps its claim: the
/// watch's periodic look renews it for the default lease.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_watch_stopped_workers_claim_is_kept_alive_by_the_limit_watch() {
    let scratch = Scratch::new("keepalive-watch-stopped");
    let hub = HubProcess::start(
        &scratch.dir,
        &[("PILL_HUB_LIMIT_WATCH_MS", WATCH_LOOK_MS), ("PILL_ORPHAN_CLAIM_SWEEP_MS", "3600000")],
    );
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let worker = client.created("thread.create", json!({ "title": "Worker", "harness": "a-harness" }));
    let item = claimed_by(&mut client, &worker, "Count the files", DUE_SOON_LEASE);
    let first = claim_of(&mut client, &item);
    let asked = now_ms();
    stopped_at_a_limit(&mut client, &mut node, &worker, "Count the files").await;
    let parked = claim_of(&mut client, &item);
    renewed(&mut client, &item, &first, &parked, asked, "the limit watch");
    node.close().await;
}

/// (d) A claim taken back from a parked thread and taken again by another
/// thread is never renewed for it, nor one that lapsed revived; its live
/// claim is (the keepalive ran).
///
/// The hub's tick is out of the way. It ends a lapsed claim, and steers
/// word of it into its thread's turn where the record has one running. A
/// tick landing as the turn's end comes in, before the record has ended the
/// turn (a wider window on a loaded machine), has that word miss the turn
/// and queued as the thread's next message: the thread runs again, parked
/// no longer. With no tick, the lapsed claim stays on its item, one the
/// thread was parked with, and each look has it to pass over.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_taken_back_or_lapsed_claim_is_never_revived_by_the_keepalive() {
    let scratch = Scratch::new("keepalive-taken-back");
    let hub = HubProcess::start(
        &scratch.dir,
        &[("PILL_HUB_LIMIT_WATCH_MS", WATCH_LOOK_MS), ("PILL_ORPHAN_CLAIM_SWEEP_MS", "3600000"), ("PILL_HUB_TICK_MS", "3600000")],
    );
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let worker = client.created("thread.create", json!({ "title": "Worker", "harness": "a-harness" }));
    let other = client.created("thread.create", json!({ "title": "Other", "harness": "a-harness" }));
    // Three claims as it is parked: one kept, one taken back, one lapsing.
    let kept = claimed_by(&mut client, &worker, "Count the files", DUE_SOON_LEASE);
    let taken = claimed_by(&mut client, &worker, "Count the folders", SHORT_LEASE);
    let lapsing = claimed_by(&mut client, &worker, "Count the links", 1);
    let first_kept = claim_of(&mut client, &kept);
    let first_lapsing = claim_of(&mut client, &lapsing);
    let asked = now_ms();
    stopped_at_a_limit(&mut client, &mut node, &worker, "Count everything").await;
    let parked = claim_of(&mut client, &kept);
    assert_eq!(claim_of(&mut client, &lapsing), first_lapsing, "the premise: parked with the claim that lapses");
    assert!(first_lapsing["lease_until"].as_i64().expect("its lease") < now_ms(), "the premise: its lease is over: {first_lapsing}");

    // Taken back by the member, then claimed by another thread.
    client.done("item.release", json!({ "item": taken, "note": "over to someone else" }));
    client.done("item.claim", json!({ "item": taken, "thread": other, "lease": SHORT_LEASE }));
    let theirs = claim_of(&mut client, &taken);
    assert_eq!(theirs["thread"], other.as_str(), "the premise: the other thread holds it: {theirs}");

    // The keepalive ran: its live claim is renewed.
    renewed(&mut client, &kept, &first_kept, &parked, asked, "the limit watch");
    // A few more looks.
    std::thread::sleep(Duration::from_millis(7_000));
    assert_eq!(claim_of(&mut client, &taken), theirs, "another thread's claim is never renewed for the parked one");
    assert_eq!(claim_of(&mut client, &lapsing), first_lapsing, "a lapsed claim is never revived");
    node.close().await;
}

/// The gateway's no-room refusal for `model`, saying `said`.
fn no_room(model: &str, said: &str) -> TurnMark {
    failed(&format!(
        "API Error: 503 {{\"error\":{{\"type\":\"no_room\",\"origin\":\"gateway\",\"message\":\"pill.dev gateway: every account that serves `{model}` {said}\"}}}}"
    ))
}

/// Whether no turn at all reaches the stand-in `within`.
async fn no_turn(node: &mut StandIn, within: Duration) -> bool {
    tokio::time::timeout(
        within,
        node.until("no turn", |frame| match frame {
            HubFrame::StartTurn(turn) => Some(turn.clone()),
            _ => None,
        }),
    )
    .await
    .is_err()
}

/// Checks `item`'s claim was topped up past its first lease end (`first`)
/// to the default lease from no sooner than `asked`, on the same claim.
fn topped_up(client: &mut Client, item: &str, first: &Value, asked: i64, by: &str) -> Value {
    let first_until = first["lease_until"].as_i64().expect("its lease");
    let claim = wait(&format!("the claim topped up by {by}"), QUICK, || {
        let claim = claim_of(client, item);
        (claim["lease_until"].as_i64().unwrap_or_default() > first_until).then_some(claim)
    });
    assert_eq!(claim["thread"], first["thread"], "{by}: {claim}");
    assert_eq!(claim["epoch"], first["epoch"], "{by}: the same claim: {claim}");
    let until = claim["lease_until"].as_i64().unwrap_or_default();
    assert!(until >= asked + DEFAULT_LEASE - 1_000 && until <= now_ms() + DEFAULT_LEASE, "{by}: topped up to the default lease: {claim}");
    claim
}

/// (e) A turn held after an overload runs again (`Runner::on_retry`) with a
/// whole default lease ahead of its live claim: nothing else renews it
/// here (the sweep and the limit watch's looks far off), so a short lease
/// left as it was would start the run again minutes from lapsing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_held_turn_runs_again_with_its_claims_lease_topped_up() {
    let scratch = Scratch::new("keepalive-retry-resume");
    let hub = HubProcess::start(
        &scratch.dir,
        &[("PILL_HUB_RETRY_MS", "2000"), ("PILL_HUB_RETRY_LEAST_MS", "50"), ("PILL_HUB_LIMIT_WATCH_MS", "600000"), ("PILL_ORPHAN_CLAIM_SWEEP_MS", "3600000")],
    );
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let worker = client.created("thread.create", json!({ "title": "Worker", "harness": "a-harness" }));
    let wid = thread_id(&worker);
    let item = claimed_by(&mut client, &worker, "Count the files", SHORT_LEASE);
    let first = claim_of(&mut client, &item);
    client.done("thread.send", json!({ "thread": worker, "text": "Count the files" }));
    let turn = turn_of(&mut node, &wid).await;
    run(&mut node, &wid, &turn, 1, failed(OVERLOADED)).await;
    let asked = now_ms();
    assert_eq!(client.thread(&worker).0["state"], "running", "the premise: held after the overload");
    let parked = claim_of(&mut client, &item);
    assert_eq!(parked["lease_until"], first["lease_until"], "the premise: not renewed while it waits: {parked}");
    let again = turn_of(&mut node, &wid).await;
    assert!(again.message.id.starts_with("again-"), "the held turn run again: {}", again.message.id);
    topped_up(&mut client, &item, &first, asked, "the run again");
    node.close().await;
}

/// (f) A turn held on a model at a limit is topped up to the default lease
/// as the model's change wakes it (`Runner::wake_gated`), before its slot
/// comes: here its model stays at the limit, so it waits on, never run
/// again, and the renewal is the wake's own.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_gated_turn_woken_by_its_model_has_its_claims_lease_topped_up() {
    let scratch = Scratch::new("keepalive-gated-wake");
    let hub = HubProcess::start(
        &scratch.dir,
        &[("PILL_HUB_RETRY_MS", "300"), ("PILL_HUB_RETRY_LEAST_MS", "100"), ("PILL_HUB_LIMIT_WATCH_MS", "600000"), ("PILL_ORPHAN_CLAIM_SWEEP_MS", "3600000")],
    );
    let mut client = hub.client();
    client.harness("a-harness");
    client.done("model.add", json!({ "name": "a-model", "names": { "harnesses": [{ "harness": "a-harness", "name": "a-model" }] } }));
    client.done(
        "account.add",
        json!({
            "name": "a-pool", "provider": "a-provider", "kind": "key", "format": "messages",
            "address": "http://127.0.0.1:9", "credential": "the-pool-key", "models": { "a-model": "a-model" },
        }),
    );
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let first = client.created("thread.create", json!({ "title": "First", "harness": "a-harness", "model": "a-model" }));
    let worker = client.created("thread.create", json!({ "title": "Worker", "harness": "a-harness", "model": "a-model" }));
    let (first_id, wid) = (thread_id(&first), thread_id(&worker));
    let item = claimed_by(&mut client, &worker, "Count the folders", SHORT_LEASE);
    let claimed = claim_of(&mut client, &item);
    client.done("thread.send", json!({ "thread": first, "text": "Count the files" }));
    let a = turn_of(&mut node, &first_id).await;
    client.done("thread.send", json!({ "thread": worker, "text": "Count the folders" }));
    let b = turn_of(&mut node, &wid).await;

    // A provider's limit for four minutes limits the model.
    run(&mut node, &first_id, &a, 1, failed("429 Too Many Requests: rate limit reached. Retry-After: 240")).await;
    wait("the model limited in the record", QUICK, || {
        let events = client.events();
        events_of(&events, "model.state_set", "a-model").iter().any(|e| e["detail"]["to"]["state"] == "limited").then_some(())
    });
    // The worker stops on the gateway's no room; its own wait is short,
    // but its model is at a limit: it waits on it, its claim as it was.
    run(&mut node, &wid, &b, 1, no_room("a-model", "is at a limit, with no end known")).await;
    assert!(no_turn(&mut node, Duration::from_millis(2_000)).await, "the premise: run again while its model was at a limit");
    let parked = claim_of(&mut client, &item);
    assert_eq!(parked["lease_until"], claimed["lease_until"], "the premise: not renewed while it waits: {parked}");

    // The model changes, still at its limit: the worker is woken, its claim
    // topped up, and it waits on, never run again.
    let asked = now_ms();
    client.done("model.update", json!({ "model": "a-model", "efforts": ["high"] }));
    topped_up(&mut client, &item, &claimed, asked, "the gated wake");
    assert!(no_turn(&mut node, Duration::from_millis(1_500)).await, "run again while its model was at a limit");
    client.done("thread.interrupt", json!({ "thread": worker }));
    client.done("thread.interrupt", json!({ "thread": first }));
    node.close().await;
}

/// (g) A turn held again keeps alive the claims it took as it ran again,
/// not only those it held when it was first held: held after an overload,
/// run again, it takes a claim, then stops at a limit and is held again;
/// the keepalive (the limit watch's look, or the sweep's) renews that
/// claim for the default lease while it waits.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_claim_taken_as_a_held_turn_ran_again_is_kept_alive_when_it_is_held_again() {
    let scratch = Scratch::new("keepalive-held-again");
    // Run again moments after the overload; held again on a limit naming
    // two minutes (short of the long-wait handoff), the watch and the
    // sweep a few seconds apart.
    let hub = HubProcess::start(
        &scratch.dir,
        &[("PILL_HUB_RETRY_MS", "500"), ("PILL_HUB_RETRY_LEAST_MS", "50"), ("PILL_HUB_LIMIT_WATCH_MS", WATCH_LOOK_MS), ("PILL_ORPHAN_CLAIM_SWEEP_MS", "1500")],
    );
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let worker = client.created("thread.create", json!({ "title": "Worker", "harness": "a-harness" }));
    let wid = thread_id(&worker);
    client.done("thread.send", json!({ "thread": worker, "text": "Count the files" }));
    let turn = turn_of(&mut node, &wid).await;
    run(&mut node, &wid, &turn, 1, failed(OVERLOADED)).await;
    let again = turn_of(&mut node, &wid).await;
    assert!(again.message.id.starts_with("again-"), "the premise: the held turn run again: {}", again.message.id);

    // As it runs again, it takes a claim; then it stops at a limit.
    let item = claimed_by(&mut client, &worker, "Count the folders", DUE_SOON_LEASE);
    let first = claim_of(&mut client, &item);
    let asked = now_ms();
    run(&mut node, &wid, &again, 3, failed("429 Too Many Requests: rate limit reached. Retry-After: 120")).await;
    assert_eq!(client.thread(&worker).0["state"], "running", "the premise: held again at the limit");
    let parked = claim_of(&mut client, &item);
    renewed(&mut client, &item, &first, &parked, asked, "the keepalive of a turn held again");
    client.done("thread.interrupt", json!({ "thread": worker }));
    node.close().await;
}

/// The hub's environment where a thread at rest waits on a job: the sweep a
/// second and a half apart, the limit watch's looks far off, and a job's end
/// gathering past the test, so no turn it wakes runs meanwhile.
const ON_JOBS: [(&str, &str); 3] = [("PILL_HUB_LIMIT_WATCH_MS", "600000"), ("PILL_ORPHAN_CLAIM_SWEEP_MS", "1500"), ("PILL_HUB_GATHER_MS", "600000")];

/// A hub for the tests of a wait on a job, with its laptop connected.
async fn on_jobs(name: &str) -> (Scratch, HubProcess, Client, StandIn) {
    let scratch = Scratch::new(name);
    let hub = HubProcess::start(&scratch.dir, &ON_JOBS);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    (scratch, hub, client, node)
}

/// A thread that ran one turn to its end on the stand-in, at rest there.
async fn rested(client: &mut Client, node: &mut StandIn, title: &str) -> String {
    let thread = client.created("thread.create", json!({ "title": title, "harness": "a-harness" }));
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Build it" }));
    let turn = turn_of(node, &tid).await;
    run(node, &tid, &turn, 1, ended(TurnOutcome::Completed)).await;
    wait("its turn ended", QUICK, || (client.thread(&thread).0["state"] != "running").then_some(()));
    thread
}

fn job_state(client: &mut Client, job: &str) -> String {
    let rows = client.get("rows", json!({ "kind": "job" }));
    let state = rows.as_array().and_then(|rows| rows.iter().find(|row| row["row"]["id"] == job)).map(|row| row["row"]["state"].clone());
    state.as_ref().and_then(Value::as_str).unwrap_or_else(|| panic!("no job {job}: {rows}")).to_owned()
}

/// What the node says of `job`, and the state the record has it in then.
async fn job_says(client: &mut Client, node: &mut StandIn, job: &str, out: JobOutKind, state: &str) {
    node.send(&NodeFrame::JobOut(JobOut { job: JobId::parse(job).unwrap(), out })).await;
    wait(&format!("the job {state}"), QUICK, || (job_state(client, job) == state).then_some(()));
}

/// A job of `thread` sent to the node, queued still; its end wakes the
/// thread or not (`wakes`).
async fn job_queued(client: &mut Client, node: &mut StandIn, thread: &str, wakes: bool) -> String {
    let job = client.created("job.start", json!({ "thread": thread, "command": "cargo test", "notify_on_end": wakes }));
    let id = JobId::parse(&job).unwrap();
    tokio::time::timeout(QUICK, node.until("the job, sent", |frame| matches!(frame, HubFrame::RunJob(run) if run.job == id).then_some(()))).await.expect("the job sent in time");
    assert_eq!(job_state(client, &job), "queued", "the premise: sent, not started");
    job
}

async fn job_running(client: &mut Client, node: &mut StandIn, thread: &str, wakes: bool) -> String {
    let job = job_queued(client, node, thread, wakes).await;
    job_says(client, node, &job, JobOutKind::Started, "running").await;
    job
}

/// Waits for `item`'s claim, made no sooner than `asked`, to hold the
/// default lease.
fn kept_alive(client: &mut Client, item: &str, asked: i64) -> Value {
    wait("the claim renewed by the sweep", QUICK, || {
        let claim = claim_of(client, item);
        (claim["lease_until"].as_i64().unwrap_or_default() >= asked + DEFAULT_LEASE - 1_000).then_some(claim)
    })
}

/// The sweep renews the claim of a thread that waits on a running job
/// (`control`), made last, so due no sooner than any other here; and two
/// more sweeps pass. A claim due and not renewed by then never is.
async fn swept(client: &mut Client, control: &str, lease: i64) {
    let asked = now_ms();
    let item = claimed_by(client, control, "The control", lease);
    kept_alive(client, &item, asked);
    tokio::time::sleep(Duration::from_millis(3_500)).await;
}

/// (h) A thread at rest waiting on a job whose end wakes it, queued or
/// running, keeps its claim, the same one, its idle marks untouched, past
/// the end of the lease it was made with.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_claim_is_kept_alive_while_its_thread_waits_on_a_job_that_wakes_it() {
    const OUTLIVED: i64 = 10_000;
    let (_scratch, _hub, mut client, mut node) = on_jobs("keepalive-job").await;
    for state in ["queued", "running"] {
        let worker = rested(&mut client, &mut node, state).await;
        let job = match state {
            "queued" => job_queued(&mut client, &mut node, &worker, true).await,
            _ => job_running(&mut client, &mut node, &worker, true).await,
        };
        let asked = now_ms();
        let item = claimed_by(&mut client, &worker, "Count the files", DUE_SOON_LEASE);
        let first = claim_of(&mut client, &item);
        // A lease that would lapse within the test.
        let brief = claimed_by(&mut client, &worker, "Count the folders", OUTLIVED);
        let brief_epoch = claim_of(&mut client, &brief)["epoch"].clone();
        renewed(&mut client, &item, &first, &first, asked, &format!("the sweep, its job {state}"));
        kept_alive(&mut client, &brief, asked);
        // Past the lease it was made with, and a few of the hub's ticks.
        tokio::time::sleep(Duration::from_millis((asked + OUTLIVED + 3_000 - now_ms()).max(0) as u64)).await;
        let claim = claim_of(&mut client, &brief);
        assert_eq!((&claim["thread"], &claim["epoch"]), (&json!(worker), &brief_epoch), "{state}: the same claim still: {claim}");
        let events = client.events();
        for item in [&item, &brief] {
            assert!(events_of(&events, "item.lease_lapsed", item).is_empty(), "{state}: its lease never lapsed");
        }
        assert_eq!(job_state(&mut client, &job), state, "the premise: its job {state} throughout");
        assert_ne!(client.thread(&worker).0["state"], "running", "the premise: at rest throughout");
    }
    node.close().await;
}

/// (i) A job whose end wakes nobody (`notify_on_end: false`) keeps no claim
/// of its thread alive.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_claim_is_not_kept_alive_by_a_job_that_wakes_nobody() {
    let (_scratch, _hub, mut client, mut node) = on_jobs("keepalive-job-quiet").await;
    let control = rested(&mut client, &mut node, "Control").await;
    job_running(&mut client, &mut node, &control, true).await;
    let worker = rested(&mut client, &mut node, "Worker").await;
    let job = job_running(&mut client, &mut node, &worker, false).await;
    let item = claimed_by(&mut client, &worker, "Count the files", SHORT_LEASE);
    let first = claim_of(&mut client, &item);
    swept(&mut client, &control, SHORT_LEASE).await;
    assert_eq!(job_state(&mut client, &job), "running", "the premise: its job runs still");
    assert_eq!(claim_of(&mut client, &item), first, "its end wakes nobody: never renewed");
    node.close().await;
}

/// (j) Once the job ends (done, failed or stopped), its thread's claims are
/// renewed for it no more.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_claim_is_kept_alive_by_a_job_no_longer_once_it_ends() {
    let (_scratch, _hub, mut client, mut node) = on_jobs("keepalive-job-ended").await;
    let control = rested(&mut client, &mut node, "Control").await;
    job_running(&mut client, &mut node, &control, true).await;
    let mut after = Vec::new();
    for (state, exit_code, stopped) in [("done", Some(0), false), ("failed", Some(1), false), ("stopped", None, true)] {
        let worker = rested(&mut client, &mut node, state).await;
        let job = job_running(&mut client, &mut node, &worker, true).await;
        let asked = now_ms();
        let during = claimed_by(&mut client, &worker, "Count the files", SHORT_LEASE);
        kept_alive(&mut client, &during, asked);
        job_says(&mut client, &mut node, &job, JobOutKind::Ended { exit_code, stopped }, state).await;
        let item = claimed_by(&mut client, &worker, "Count the folders", SHORT_LEASE);
        let first = claim_of(&mut client, &item);
        after.push((state, worker, item, first));
    }
    swept(&mut client, &control, SHORT_LEASE).await;
    for (state, worker, item, first) in after {
        assert_ne!(client.thread(&worker).0["state"], "running", "the premise: {state}: at rest still");
        assert_eq!(claim_of(&mut client, &item), first, "its job {state}: never renewed");
    }
    node.close().await;
}

/// (j2) A job one thread started on another: its end wakes the one that
/// asked, whose claim is kept alive, and not the one it runs in, whose claim
/// is left to its lease. A live job's row whose `notify_thread` is no string
/// (`malformed`), read on every sweep here, stops neither.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_on_another_thread_keeps_alive_the_claim_of_the_thread_it_wakes() {
    let (_scratch, hub, mut client, mut node) = on_jobs("keepalive-job-cross").await;
    let broken = rested(&mut client, &mut node, "Malformed").await;
    let malformed = job_running(&mut client, &mut node, &broken, true).await;
    let asker = rested(&mut client, &mut node, "Asker").await;
    let runs_in = rested(&mut client, &mut node, "Runs in").await;
    let job = job_running(&mut client, &mut node, &runs_in, true).await;
    {
        let db = rusqlite::Connection::open(hub.data.join("record.db")).unwrap();
        db.busy_timeout(Duration::from_secs(10)).unwrap();
        let set = |job: &str, notify: &dyn rusqlite::ToSql| {
            assert_eq!(db.execute("UPDATE r_job SET body = json_set(body, '$.notify_thread', ?2) WHERE id = ?1", rusqlite::params![job, notify]).unwrap(), 1, "{job}");
        };
        set(&job, &asker);
        set(&malformed, &123);
    }
    let asked = now_ms();
    let theirs = claimed_by(&mut client, &runs_in, "Count the folders", SHORT_LEASE);
    let first_theirs = claim_of(&mut client, &theirs);
    let item = claimed_by(&mut client, &asker, "Count the files", DUE_SOON_LEASE);
    let first = claim_of(&mut client, &item);
    renewed(&mut client, &item, &first, &first, asked, "the sweep, its job on another thread");
    // The control waits on the same job: two more sweeps pass.
    swept(&mut client, &asker, SHORT_LEASE).await;
    assert_eq!(claim_of(&mut client, &theirs), first_theirs, "its end wakes another: never renewed for the thread it runs in");
    node.close().await;
}

/// Marks a thread archived in the record behind the hub's back, its claims
/// left on it: archiving it by the command lets go of them.
fn archived_with_its_claims(hub: &HubProcess, thread: &str) {
    let db = rusqlite::Connection::open(hub.data.join("record.db")).unwrap();
    db.busy_timeout(Duration::from_secs(10)).unwrap();
    let changed = db.execute("UPDATE r_thread SET state = 'archived', body = json_set(body, '$.state', 'archived') WHERE id = ?1", [thread]).unwrap();
    assert_eq!(changed, 1, "{thread}");
}

/// (k) An archived thread, which no job's end wakes, has no claim kept
/// alive, whatever job names it still.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_archived_threads_claim_is_not_kept_alive_by_its_job() {
    let (_scratch, hub, mut client, mut node) = on_jobs("keepalive-job-archived").await;
    let control = rested(&mut client, &mut node, "Control").await;
    job_running(&mut client, &mut node, &control, true).await;
    let worker = rested(&mut client, &mut node, "Worker").await;
    let job = job_running(&mut client, &mut node, &worker, true).await;
    // Not due before it is archived.
    let item = claimed_by(&mut client, &worker, "Count the files", DUE_SOON_LEASE);
    let first = claim_of(&mut client, &item);
    archived_with_its_claims(&hub, &worker);
    swept(&mut client, &control, DUE_SOON_LEASE).await;
    assert_eq!(client.thread(&worker).0["state"], "archived", "the premise: archived still");
    assert_eq!(job_state(&mut client, &job), "running", "the premise: its job runs still");
    assert_eq!(claim_of(&mut client, &item), first, "archived: never renewed");
    node.close().await;
}

/// The worker the hub started on `item`, and the turn it runs on it.
async fn started_on(client: &mut Client, node: &mut StandIn, item: &str) -> (String, StartTurn) {
    let worker = wait("a worker on the item", QUICK, || claim_of(client, item)["thread"].as_str().map(str::to_owned));
    let turn = turn_of(node, &thread_id(&worker)).await;
    (worker, turn)
}

/// (l) A thread waiting in the queue for its role to have room (`at_once`:
/// 1, another of the role's running) keeps its claims, the same ones, their
/// idle marks untouched, past the end of the leases they were made with; and
/// once the other's turn ends it runs, still holding them. Whether its own
/// last turn completed or failed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_claim_is_kept_alive_while_its_thread_waits_for_its_roles_room() {
    const OUTLIVED: i64 = 10_000;
    for how in ["completed", "failed"] {
        let scratch = Scratch::new(&format!("keepalive-role-room-{how}"));
        let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_LIMIT_WATCH_MS", "600000"), ("PILL_ORPHAN_CLAIM_SWEEP_MS", "1500")]);
        let mut client = hub.client();
        client.harness("a-harness");
        let (node_id, key) = hub.pair("the laptop");
        let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
        let project = client.created("project.create", json!({ "name": "Atlas" }));
        let role = client.created("role.create", json!({ "scope": { "kind": "project", "project": project }, "name": "Workers", "harness": "a-harness", "at_once": 2 }));
        let outcome = client.created("outcome.create", json!({ "project": project, "title": "The work" }));
        let filed = |client: &mut Client, title: &str| {
            let filed = client.done("item.file", json!({ "outcome": outcome, "title": title, "holder": { "kind": "agent", "role": role } }));
            filed["output"]["item"].as_str().expect("the item's id").to_owned()
        };
        // One after the other: [`turn_of`] passes over any other thread's turn.
        let one = filed(&mut client, "Count the files");
        let (worker, turn) = started_on(&mut client, &mut node, &one).await;
        let other = filed(&mut client, "Count the folders");
        let (busy, busy_turn) = started_on(&mut client, &mut node, &other).await;
        let (wid, bid) = (thread_id(&worker), thread_id(&busy));

        // The worker's turn is over; the other's runs, and takes the one
        // slot its role has from now on.
        node.applied(&busy_turn.id).await;
        node.send(&NodeFrame::Entry(mark_piece(&bid, 1, started()))).await;
        node.until("the start, acknowledged", |frame| acked(frame, &bid, 1)).await;
        let end = if how == "failed" { failed("the harness could not go on") } else { ended(TurnOutcome::Completed) };
        run(&mut node, &wid, &turn, 1, end).await;
        let row = wait("the worker's turn over", QUICK, || {
            let row = client.thread(&worker).0;
            (row["state"] != "running" && row["last_turn"]["how"].is_string()).then_some(row)
        });
        assert_eq!(row["last_turn"]["how"], how, "the premise: {row}");
        client.done("role.update", json!({ "role": role, "at_once": 1 }));
        client.done("thread.send", json!({ "thread": worker, "text": "Go on" }));
        wait("the worker, queued", QUICK, || (client.thread(&worker).0["state"] == "queued").then_some(()));

        let asked = now_ms();
        let item = claimed_by(&mut client, &worker, "Count the pages", DUE_SOON_LEASE);
        let first = claim_of(&mut client, &item);
        // A lease that would lapse within the test.
        let brief = claimed_by(&mut client, &worker, "Count the words", OUTLIVED);
        let brief_epoch = claim_of(&mut client, &brief)["epoch"].clone();
        renewed(&mut client, &item, &first, &first, asked, &format!("the sweep, its last turn {how}, queued"));
        kept_alive(&mut client, &brief, asked);
        // Past the lease it was made with, and a few of the hub's ticks.
        tokio::time::sleep(Duration::from_millis((asked + OUTLIVED + 3_000 - now_ms()).max(0) as u64)).await;
        assert_eq!(client.thread(&worker).0["state"], "queued", "the premise: {how}: queued throughout");
        let events = client.events();
        for item in [&item, &brief] {
            assert!(events_of(&events, "item.lease_lapsed", item).is_empty(), "{how}: its lease never lapsed");
        }

        // The slot is free: it runs, on the claims it had.
        node.send(&NodeFrame::Entry(mark_piece(&bid, 2, ended(TurnOutcome::Completed)))).await;
        turn_of(&mut node, &wid).await;
        for (item, epoch) in [(&item, &first["epoch"]), (&brief, &brief_epoch)] {
            let claim = claim_of(&mut client, item);
            assert_eq!((&claim["thread"], &claim["epoch"]), (&json!(worker), epoch), "{how}: the same claim still: {claim}");
        }
        node.close().await;
    }
}
