//! HC-O1: atomic delegation, the zero-token orphaned-claim watchdog and
//! the runtime settlement probe, through the hub.
//!
//! - A claim whose thread never ran is started by the hub: a kickoff it
//!   runs a real turn on, with no Hive check-in and no tokens spent.
//! - A claim whose thread ran is never let go nor kicked by the watchdog
//!   while its lease is live: resting between turns, across a session
//!   rotation, or waiting on something, it is kept.
//! - The settlement probe reads a working folder's Git state only for a
//!   thread on the hub's own machine outside any Isolated VM or sandbox
//!   (its own target or one it inherits), with one hardened `git status`
//!   that never runs the repository's file watcher: a plain folder
//!   (writing, research, ops) answers none, never an error; a dirty
//!   repository says so.
//! - The files a turn changed are read from its transcript's file-changing
//!   actions, by their tool and the structured input they were called
//!   with (never their labels), and from any `changes` entry.
//! - A claim whose thread never ran is not started while the thread that
//!   made it still runs the turn it was claimed in; a project's Hive is
//!   never started nor let go by the watchdog.
//!
//! Run with `cargo test -p pill-hub --test duplicate_work atomic_delegation::`.

use crate::common;

use std::path::Path;
use std::process::Command as Process;
use std::time::Duration;

use common::*;
use pill_hub::runner::delegation::{action_changed_files, changed_files, exec_written_paths, git_facts, in_creating_turn, may_probe_folder, orphan_of, parse_status, patch_files, Knobs, Orphan, EXEC_COMMAND_MOST, ORPHAN_CLAIM_GRACE, ORPHAN_CLAIM_RELEASE_GRACE};
use pill_proto::command::{ItemClaim, ItemFile, NewClaim, ThreadCreate, ThreadHoldsWork, TurnEnd, TurnWanted};
use pill_proto::targets::ExecTarget;
use pill_proto::transcript::{ActionCategory, ActionState, EntryBody, FileStatus, TurnFile};
use pill_proto::wire::{ActionDetail, Applied, EntryFrame, HubFrame, NodeFrame, StartTurn, ToolCallFrame, ToolResult, TurnOutcome, SESSION_ROTATION_FEATURE};
use pill_proto::{Actor, Command, Envelope, HowEnded, IdGen, Item, NodeId, Output, SandboxProviderId, SettlementFacts, Thread, ThreadId, ThreadState, TurnOver};
use pill_record::{RecordStore, SqliteStore};
use serde_json::{json, Value};

const QUICK: Duration = Duration::from_secs(20);

/// The watchdog, fast: a sweep every 100 ms, a kick after 300 ms at rest,
/// held back by a starter's turn for at most 500 ms.
const FAST: &[(&str, &str)] = &[("PILL_ORPHAN_CLAIM_SWEEP_MS", "100"), ("PILL_ORPHAN_CLAIM_GRACE_MS", "300"), ("PILL_ORPHAN_CLAIM_RELEASE_MS", "500")];

fn turn_of(frame: &HubFrame) -> Option<StartTurn> {
    match frame {
        HubFrame::StartTurn(turn) => Some(turn.clone()),
        _ => None,
    }
}

fn item_row(client: &mut Client, item: &str) -> Value {
    let rows = client.get("rows", json!({ "kind": "item" }));
    rows.as_array()
        .and_then(|rows| rows.iter().find(|row| row["row"]["id"] == item))
        .map(|row| row["row"].clone())
        .unwrap_or_else(|| panic!("no item {item}: {rows}"))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_claim_whose_thread_never_ran_is_started_by_the_hub_and_runs_a_turn() {
    let scratch = Scratch::new("orphan-kick");
    let hub = HubProcess::start(&scratch.dir, FAST);
    let mut client = hub.client();
    client.harness("a-harness");
    let (id, key) = hub.pair("the machine");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &id, &key).await;
    let worker = client.created("thread.create", json!({ "title": "Worker", "harness": "a-harness" }));
    let wid = thread_id(&worker);
    let filed = client.done("item.file", json!({ "thread": worker, "title": "Write the notes", "body": "Cover the merged work since 4.1, one line each.", "claim": { "thread": worker, "lease": 3_600_000 } }));
    let item = filed["output"]["item"].as_str().expect("the item's id").to_owned();
    assert_eq!(item_row(&mut client, &item)["claim"]["thread"], worker.as_str());
    // The kickoff is a real turn its node is handed, with the item's brief.
    let turn = node.until("the worker's kicked turn", |frame| turn_of(frame).filter(|turn| turn.thread == wid)).await;
    let text = &turn.message.text;
    assert!(text.contains("You hold this item's claim") && text.contains(&item), "{text}");
    assert!(text.contains("Write the notes") && text.contains("Cover the merged work since 4.1, one line each."), "the item's title and brief: {text}");
    node.applied(&turn.id).await;
    // Once per claim: later sweeps send nothing more.
    std::thread::sleep(Duration::from_millis(800));
    let events = client.events();
    let kicks = events_of(&events, "thread.message_queued", &worker).len();
    assert_eq!(kicks, 1, "one kickoff per claim");
    assert_eq!(item_row(&mut client, &item)["claim"]["thread"], worker.as_str(), "a kicked claim is kept");
    node.close().await;
}

/// The live incident (`itm_01MAB6BNEK2Q947160MR49CT9V`): a worker that ran
/// keeps its live claim resting between turns well past
/// `PILL_ORPHAN_CLAIM_RELEASE_MS`, across a session rotation in place, and
/// renews it itself on its fresh session: the watchdog never lets a live
/// claim of a thread that ran go, nor starts it on one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_resting_worker_that_ran_keeps_its_live_claim_across_a_session_rotation() {
    let scratch = Scratch::new("orphan-live-lease");
    let hub = HubProcess::start(&scratch.dir, FAST);
    let mut client = hub.client();
    client.harness("a-harness");
    let (id, key) = hub.pair("the machine");
    let worker = client.created("thread.create", json!({ "title": "Worker", "harness": "a-harness" }));
    let wid = thread_id(&worker);
    client.done("thread.send", json!({ "thread": worker, "text": "Look around." }));
    let mut node = match StandIn::hello_full(&hub.address(), &id, &key, None, false, &[SESSION_ROTATION_FEATURE]).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    };
    let turn = node.until("the worker's turn", |frame| turn_of(frame).filter(|turn| turn.thread == wid)).await;
    node.applied(&turn.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&wid, 1, started()))).await;
    node.send(&NodeFrame::Entry(mark_piece(&wid, 2, ended(TurnOutcome::Completed)))).await;
    client.at_rest(&worker, 1, QUICK);

    // It holds a two-hour claim now, and rests between turns.
    let filed = client.done("item.file", json!({ "thread": worker, "title": "Write the notes", "claim": { "thread": worker, "lease": 7_200_000 } }));
    let item = filed["output"]["item"].as_str().expect("the item's id").to_owned();
    let claim_of = |client: &mut Client| {
        let claim = item_row(client, &item)["claim"].clone();
        (claim["thread"].as_str().map(str::to_owned), claim["epoch"].as_u64(), claim["lease_until"].as_i64())
    };
    let first = claim_of(&mut client);
    assert_eq!(first.0.as_deref(), Some(worker.as_str()), "the premise: it holds the claim");
    let queued = |client: &mut Client| events_of(&client.events(), "thread.message_queued", &worker).len();
    let sent = queued(&mut client);

    // Resting three release graces (500 ms each): kept, and never kicked.
    std::thread::sleep(Duration::from_millis(1_500));
    assert_eq!(claim_of(&mut client), first, "a resting worker that ran keeps its live claim");
    assert_eq!(queued(&mut client), sent, "a thread that ran is never kicked");

    // Its session rotated in place, at rest: still kept.
    client.done("thread.rotate", json!({ "thread": worker, "handoff": "Notes half written." }));
    std::thread::sleep(Duration::from_millis(1_500));
    assert_eq!(claim_of(&mut client), first, "a session rotation never lets its claim go");

    // Its fresh session runs, and it renews its claim itself for four hours.
    client.done("thread.send", json!({ "thread": worker, "text": "Carry on." }));
    let second = node.until("the worker's fresh turn", |frame| turn_of(frame).filter(|turn| turn.thread == wid)).await;
    assert!(second.fresh_session, "the rotated turn starts a fresh session");
    node.send(&NodeFrame::Applied(Applied { id: second.id.clone(), ok: true, error: None, stopped: false, rotated: true })).await;
    node.send(&NodeFrame::Entry(mark_piece(&wid, 3, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, &wid, 3)).await;
    let mut agent = Client::connect(&hub.socket(), json!({ "kind": "thread", "token": second.token }));
    let asked = now_ms();
    agent.done("item.renew", json!({ "item": item, "lease": 14_400_000 }));
    node.send(&NodeFrame::Entry(mark_piece(&wid, 4, ended(TurnOutcome::Completed)))).await;
    client.at_rest(&worker, 3, QUICK);
    let renewed = claim_of(&mut client);
    assert_eq!((renewed.0.as_deref(), renewed.1), (Some(worker.as_str()), first.1), "the same claim, renewed");
    assert!(renewed.2.unwrap_or_default() >= asked + 14_400_000, "renewed for four hours: {renewed:?}");

    // Resting again past the grace: kept.
    std::thread::sleep(Duration::from_millis(1_500));
    assert_eq!(claim_of(&mut client), renewed, "kept at rest after its renewal");
    node.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_claim_whose_thread_waits_on_a_wake_is_kept() {
    let scratch = Scratch::new("orphan-kept");
    let hub = HubProcess::start(&scratch.dir, FAST);
    let mut client = hub.client();
    client.harness("a-harness");
    let (id, key) = hub.pair("the machine");
    let worker = client.created("thread.create", json!({ "title": "Worker", "harness": "a-harness" }));
    let wid = thread_id(&worker);
    client.done("thread.send", json!({ "thread": worker, "text": "Look around." }));
    let (mut node, _) = StandIn::welcomed(&hub.address(), &id, &key).await;
    let turn = node.until("the worker's turn", turn_of).await;
    node.applied(&turn.id).await;
    node.send(&pill_proto::wire::NodeFrame::Entry(mark_piece(&wid, 1, started()))).await;
    node.send(&pill_proto::wire::NodeFrame::Entry(mark_piece(&wid, 2, ended(TurnOutcome::Completed)))).await;
    client.at_rest(&worker, 1, QUICK);
    // It set itself a wake an hour on: it is waiting, not orphaned.
    client.done("wake.set", json!({ "target": { "kind": "thread", "thread": worker }, "due_at": now_ms() + 3_600_000 }));
    let filed = client.done("item.file", json!({ "thread": worker, "title": "Write the notes", "claim": { "thread": worker, "lease": 3_600_000 } }));
    let item = filed["output"]["item"].as_str().expect("the item's id").to_owned();
    std::thread::sleep(Duration::from_millis(1_500));
    assert_eq!(item_row(&mut client, &item)["claim"]["thread"], worker.as_str(), "a thread that waits keeps its claim");
    node.close().await;
}

/// M-6: a project's Hive coordinates with its claims between turns: the
/// watchdog never starts it on one, nor lets one of its go.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_hive_thread_is_never_kicked_nor_let_go() {
    let scratch = Scratch::new("orphan-hive");
    let hub = HubProcess::start(&scratch.dir, FAST);
    let mut client = hub.client();
    client.harness("a-harness");
    let project = client.created("project.create", json!({ "name": "Spring launch" }));
    let hive = client.created("thread.create", json!({ "title": "Coordinate the launch", "project": project, "harness": "a-harness" }));
    let role = client.thread(&hive).0["role"].as_str().expect("its role").to_owned();
    let roles = client.get("rows", json!({ "kind": "role" }));
    let project_role = roles.as_array().and_then(|rows| rows.iter().find(|row| row["row"]["id"] == role.as_str())).map(|row| row["row"]["project_role"].clone());
    assert_eq!(project_role, Some(json!("hive")), "a Hive thread: {roles}");
    let hid = thread_id(&hive);

    // Never ran, holding a claim past the grace: not started.
    let filed = client.done("item.file", json!({ "thread": hive, "title": "Plan the wave", "claim": { "thread": hive, "lease": 3_600_000 } }));
    let item = filed["output"]["item"].as_str().expect("the item's id").to_owned();
    std::thread::sleep(Duration::from_millis(1_200));
    let queued = client.thread(&hive).0["queued"].clone();
    assert!(!queued.to_string().contains("You hold this item's claim"), "a Hive is never kicked: {queued}");
    assert_eq!(item_row(&mut client, &item)["claim"]["thread"], hive.as_str());

    // Ran and stopped, holding it past the release grace: kept.
    let (id, key) = hub.pair("the machine");
    client.done("thread.send", json!({ "thread": hive, "text": "Look around." }));
    let (mut node, _) = StandIn::welcomed(&hub.address(), &id, &key).await;
    let turn = node.until("the Hive's turn", |frame| turn_of(frame).filter(|turn| turn.thread == hid)).await;
    node.applied(&turn.id).await;
    node.send(&pill_proto::wire::NodeFrame::Entry(mark_piece(&hid, 1, started()))).await;
    node.send(&pill_proto::wire::NodeFrame::Entry(mark_piece(&hid, 2, ended(TurnOutcome::Completed)))).await;
    client.at_rest(&hive, 1, QUICK);
    std::thread::sleep(Duration::from_millis(1_500));
    assert_eq!(item_row(&mut client, &item)["claim"]["thread"], hive.as_str(), "a Hive's claim is never let go by the watchdog");
    node.close().await;
}

// ---------------------------------------------------- the watchdog's rule

/// An item claimed by a Home thread, both as the record keeps them.
fn claimed() -> (Item, Thread, i64) {
    let mut store = SqliteStore::in_memory().unwrap();
    let now = 1_800_000_000_000;
    let member = store.init("A workspace", "The owner", now).unwrap();
    let me = Actor::Member { member };
    let create: ThreadCreate = serde_json::from_value(json!({ "title": "Worker" })).unwrap();
    let thread = match store.apply(&Envelope::new("c1", me.clone(), Command::ThreadCreate(create)), now).unwrap().output {
        Output::Created { row } => row.id,
        other => panic!("{other:?}"),
    };
    let mut file: ItemFile = serde_json::from_value(json!({ "thread": thread, "title": "Write the notes" })).unwrap();
    file.claim = Some(serde_json::from_value::<NewClaim>(json!({ "thread": thread, "lease": 3_600_000 })).unwrap());
    let applied = store.apply(&Envelope::new("c2", me, Command::ItemFile(file)), now).unwrap();
    let item = store.all::<Item>().unwrap().into_iter().next().unwrap_or_else(|| panic!("{:?}", applied.output));
    let row = store.find::<Thread>(&thread).unwrap().unwrap();
    (item, row, now)
}

/// What makes a thread wait.
type Waits = fn(&mut Thread);

const KNOBS: Knobs = Knobs { sweep_every: Duration::from_millis(100), grace: ORPHAN_CLAIM_GRACE, release_grace: ORPHAN_CLAIM_RELEASE_GRACE };

#[test]
fn the_watchdog_kicks_only_what_never_ran_and_keeps_every_live_claim() {
    let (item, thread, now) = claimed();
    let started_at = 0;
    // Never ran: kicked once the grace (two minutes) has passed, not before.
    assert_eq!(ORPHAN_CLAIM_GRACE, Duration::from_secs(120));
    assert_eq!(orphan_of(&item, &thread, None, now + 119_000, started_at, &KNOBS), None);
    assert_eq!(orphan_of(&item, &thread, None, now + 120_000, started_at, &KNOBS), Some(Orphan::Kick));
    // The hub just started: idle time counts from its start, never all at once.
    assert_eq!(orphan_of(&item, &thread, None, now + 120_000, now + 60_000, &KNOBS), None, "a hub that starts again kicks nothing at once");
    assert_eq!(orphan_of(&item, &thread, None, now + 180_000, now + 60_000, &KNOBS), Some(Orphan::Kick));
    // A claim renewed lately (its own word on its item) is not kicked yet.
    let mut renewed = item.clone();
    renewed.claim.as_mut().unwrap().active_at = Some(now + 60_000);
    assert_eq!(orphan_of(&renewed, &thread, None, now + 120_000, started_at, &KNOBS), None, "a renewal restarts the clock");
    // Ran and stopped: its live claim is kept however long it rests, up to
    // the last millisecond of its lease, past every grace.
    let mut ran = thread.clone();
    ran.last_turn = Some(TurnOver { turn: IdGen::new().id(now), how: HowEnded::Completed, reason: None, at: now + 10_000, tried: Vec::new() });
    assert!(ran.rests(now + 310_000), "the premise: it rests");
    for at in [now + 120_000, now + 310_000, now + 1_800_000, now + 3_599_999] {
        assert_eq!(orphan_of(&item, &ran, None, at, started_at, &KNOBS), None, "a live claim of a thread that ran is kept at {at}");
        assert_eq!(orphan_of(&item, &ran, None, at, now + 200_000, &KNOBS), None, "kept whenever the hub started");
    }
    // Each of its own row's waits keeps it.
    let later = now + 1_000_000;
    let guards: [(&str, Waits); 4] = [
        ("background work", |t| t.holds_work = true),
        ("a snooze", |t| t.snoozed_until = Some(i64::MAX)),
        ("its helpers", |t| t.waits_on_helpers = vec!["thr_01JD0000000000000000000000".parse().unwrap()]),
        ("an indefinite wait", |t| t.helper_wait_indefinite = true),
    ];
    for (what, set) in guards {
        let mut waiting = ran.clone();
        set(&mut waiting);
        assert_eq!(orphan_of(&item, &waiting, None, later, started_at, &KNOBS), None, "{what} keeps its claim");
    }
    // A lapsed lease is the record's to let go (`lapse_leases`), not the
    // watchdog's: neither kicked nor let go, ran or not.
    for at in [now + 3_600_000, now + 3_600_001] {
        assert_eq!(orphan_of(&item, &ran, None, at, started_at, &KNOBS), None);
        assert_eq!(orphan_of(&item, &thread, None, at, started_at, &KNOBS), None);
    }
    // P2-B: an open wait on its item keeps it; one whose waits are all
    // resolved is kicked as one that waits on nothing, and kept once ran.
    let wait = |resolved: bool| -> pill_proto::Wait {
        let resolved = resolved.then(|| json!({ "at": now, "how": "closed" }));
        serde_json::from_value(json!({ "on": { "kind": "time", "at": now }, "resolved": resolved })).unwrap()
    };
    let mut waiting = item.clone();
    waiting.waits_on = vec![wait(false), wait(true)];
    assert_eq!(orphan_of(&waiting, &thread, None, now + 120_000, started_at, &KNOBS), None, "an open wait keeps it");
    let mut resolved = item.clone();
    resolved.waits_on = vec![wait(true), wait(true)];
    assert_eq!(orphan_of(&resolved, &thread, None, now + 120_000, started_at, &KNOBS), Some(Orphan::Kick), "resolved waits keep nothing");
    assert_eq!(orphan_of(&resolved, &ran, None, now + 310_000, started_at, &KNOBS), None, "a thread that ran keeps it");
}

/// R-2: a thread that never ran is not started while the thread that made
/// it still runs the turn it was claimed in, for as long as a claim may
/// sit at rest (the release grace): a starter's turn that never ends never
/// keeps it from starting. Once that turn ends it is started after the
/// grace, and a later turn of its starter never holds it back.
#[test]
fn a_claim_is_not_kicked_while_its_starter_runs_the_turn_that_made_it() {
    let (item, thread, now) = claimed();
    let claimed_at = item.claim.as_ref().and_then(|claim| claim.claimed_at).expect("claimed at");
    let turn_over = |at| Some(TurnOver { turn: IdGen::new().id(at), how: HowEnded::Completed, reason: None, at, tried: Vec::new() });
    let mut starter = thread.clone();
    starter.state = ThreadState::Running;
    starter.turn = Some(IdGen::new().id(now - 5_000));
    starter.last_turn = None;
    assert!(in_creating_turn(&starter, claimed_at));
    for held in [now + 120_000, now + 299_999] {
        assert_eq!(orphan_of(&item, &thread, Some(&starter), held, 0, &KNOBS), None, "still in the turn that made it");
    }
    for capped in [now + 300_000, now + 3_000_000] {
        assert_eq!(orphan_of(&item, &thread, Some(&starter), capped, 0, &KNOBS), Some(Orphan::Kick), "held no longer than the release grace");
    }
    // An earlier turn of its, ended before the claim, changes nothing.
    starter.last_turn = turn_over(claimed_at - 1_000);
    assert_eq!(orphan_of(&item, &thread, Some(&starter), now + 200_000, 0, &KNOBS), None);
    // That turn ended: the grace counts from the claim as ever.
    let mut done = starter.clone();
    done.state = ThreadState::Warm;
    done.turn = None;
    done.last_turn = turn_over(claimed_at + 2_000);
    assert!(!in_creating_turn(&done, claimed_at));
    assert_eq!(orphan_of(&item, &thread, Some(&done), now + 119_000, 0, &KNOBS), None);
    assert_eq!(orphan_of(&item, &thread, Some(&done), now + 120_000, 0, &KNOBS), Some(Orphan::Kick));
    // It moved on to a later turn of its own: that never holds it back.
    let mut later = done.clone();
    later.state = ThreadState::Running;
    later.turn = Some(IdGen::new().id(now + 60_000));
    assert!(!in_creating_turn(&later, claimed_at));
    assert_eq!(orphan_of(&item, &thread, Some(&later), now + 120_000, 0, &KNOBS), Some(Orphan::Kick));
    // A thread that ran keeps its live claim, its starter aside.
    let mut ran = thread.clone();
    ran.last_turn = turn_over(now + 10_000);
    for at in [now + 310_000, now + 3_000_000] {
        assert_eq!(orphan_of(&item, &ran, Some(&starter), at, 0, &KNOBS), None);
        assert_eq!(orphan_of(&item, &ran, Some(&done), at, 0, &KNOBS), None);
    }
}

/// The live incident (`thr_01MA9HS6J0VCW21B61D1HEJQ0W`): claimed, renewed,
/// its turn ended while its harness held background work for longer than
/// the release grace; the work ended (`holds_work: false`) seconds before
/// the turn it ends in started, and the watchdog's next sweep let the
/// renewed claim go. Now the work's end is activity on the claim and a
/// fresh window, and a thread that ran keeps its live claim at rest
/// however long: only its lease lapsing (the record's) lets it go.
#[test]
fn background_works_end_never_lets_a_live_claim_go() {
    let mut store = SqliteStore::in_memory().unwrap();
    let t0: i64 = 1_800_000_000_000;
    let member = store.init("A workspace", "The owner", t0).unwrap();
    let me = Actor::Member { member };
    let create: ThreadCreate = serde_json::from_value(json!({ "title": "Worker" })).unwrap();
    let thread: ThreadId = match store.apply(&Envelope::new("c1", me.clone(), Command::ThreadCreate(create)), t0).unwrap().output {
        Output::Created { row } => row.id.parse().unwrap(),
        other => panic!("{other:?}"),
    };
    let file: ItemFile = serde_json::from_value(json!({ "thread": thread, "title": "Build the release" })).unwrap();
    store.apply(&Envelope::new("c2", me, Command::ItemFile(file)), t0).unwrap();
    let item_id = store.all::<Item>().unwrap().into_iter().next().expect("the item").id;
    let worker = Actor::Thread { thread: thread.clone() };
    let hub = |n: &str, command: Command| Envelope::new(n, Actor::Hub, command);

    let claim = ItemClaim { item: item_id.clone(), thread: None, lease: 4 * 3_600_000 };
    store.apply(&Envelope::new("claim", worker.clone(), Command::ItemClaim(claim.clone())), t0).unwrap();
    store.apply(&Envelope::new("renew", worker, Command::ItemRenew(claim)), t0 + 60_000).unwrap();
    let wanted = TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false };
    assert_eq!(store.apply(&hub("turn", Command::HubTurnWanted(wanted)), t0 + 61_000).unwrap().output, Output::Started);
    let turn = store.find::<Thread>(thread.as_str()).unwrap().unwrap().turn;
    let turn_ended = t0 + 120_000;
    store.apply(&hub("end", Command::HubTurnEnd(TurnEnd { thread: thread.clone(), turn, how: HowEnded::Completed, reason: None })), turn_ended).unwrap();
    store.apply(&hub("holds", Command::HubThreadHoldsWork(ThreadHoldsWork { thread: thread.clone(), holds_work: true, drains: false, sandbox_provider: None, sandbox_workspace: None })), turn_ended + 1_000).unwrap();
    // The work runs ten minutes: twice the release grace.
    let work_ended = turn_ended + 600_000;
    store.apply(&hub("done", Command::HubThreadHoldsWork(ThreadHoldsWork { thread: thread.clone(), holds_work: false, drains: false, sandbox_provider: None, sandbox_workspace: None })), work_ended).unwrap();

    let item = store.find::<Item>(item_id.as_str()).unwrap().unwrap();
    let row = store.find::<Thread>(thread.as_str()).unwrap().unwrap();
    assert!(row.rests(work_ended + 3_000) && row.last_turn.is_some(), "the premise: it ran and rests: {row:?}");
    assert_eq!(item.claim.as_ref().and_then(|claim| claim.active_at), Some(work_ended), "the work's end is activity on the claim");
    assert_eq!(row.settle_after_at, Some(work_ended), "and a fresh window");
    let grace = ORPHAN_CLAIM_RELEASE_GRACE.as_millis() as i64;
    assert_eq!(orphan_of(&item, &row, None, work_ended + 3_000, 0, &KNOBS), None, "not in the seconds before its next turn starts");
    assert_eq!(orphan_of(&item, &row, None, work_ended + grace - 1_000, 0, &KNOBS), None);
    assert_eq!(orphan_of(&item, &row, None, work_ended + grace, 0, &KNOBS), None, "resting past a whole grace, still kept");
    assert_eq!(orphan_of(&item, &row, None, work_ended + 2 * 3_600_000, 0, &KNOBS), None, "kept for as long as its lease is live");
}

/// A claim whose own clock stays frozen (nudged: the work's end is no word
/// on it) is never let go by the watchdog once its thread ran, its fresh
/// window (`settle_after_at`) or none; a thread that never ran is kicked
/// by its own rule, the fresh window aside.
#[test]
fn a_nudged_claim_of_a_thread_that_ran_is_kept_and_a_fresh_window_never_holds_back_the_kick() {
    let (item, thread, now) = claimed();
    let mut nudged = item.clone();
    let claim = nudged.claim.as_mut().unwrap();
    claim.nudged_at = Some(now + 30_000);
    assert_eq!(claim.active_at, Some(now), "the premise: its clock is frozen at its claim");
    let mut ran = thread.clone();
    ran.last_turn = Some(TurnOver { turn: IdGen::new().id(now), how: HowEnded::Completed, reason: None, at: now + 10_000, tried: Vec::new() });
    let window = now + 1_200_000;
    ran.settle_after_at = Some(window);
    assert_eq!(orphan_of(&nudged, &ran, None, window + 3_000, 0, &KNOBS), None, "the seconds after its work ended");
    assert_eq!(orphan_of(&nudged, &ran, None, window + 300_000, 0, &KNOBS), None);
    // No fresh window, or one older than its last turn: kept all the same.
    for settle in [None, Some(now)] {
        ran.settle_after_at = settle;
        for at in [now + 310_000, window + 3_000, now + 3_599_999] {
            assert_eq!(orphan_of(&nudged, &ran, None, at, 0, &KNOBS), None, "{settle:?} at {at}");
        }
    }
    // Never ran: kicked after the grace from its claim, the fresh window aside.
    let mut fresh = thread.clone();
    assert!(fresh.last_turn.is_none(), "the premise: it never ran");
    fresh.settle_after_at = Some(now + 100_000);
    assert_eq!(orphan_of(&item, &fresh, None, now + 119_000, 0, &KNOBS), None);
    assert_eq!(orphan_of(&item, &fresh, None, now + 120_000, 0, &KNOBS), Some(Orphan::Kick), "a kick is never held back by a fresh window");
}

// --------------------------------------------------- where Git is probed

#[test]
fn a_folder_is_probed_only_on_this_machine_outside_any_vm_or_sandbox() {
    let here: NodeId = "nod_01JD0000000000000000000001".parse().unwrap();
    let there: NodeId = "nod_01JD0000000000000000000002".parse().unwrap();
    let local = vec![here.clone()];
    let vm = ExecTarget::Vm { node: here.clone() };
    let sandbox = ExecTarget::Sandbox { provider: "sbx_01JD0000000000000000000003".parse::<SandboxProviderId>().unwrap() };
    // Its own target, none: run here, it is probed.
    assert!(may_probe_folder(None, Some(&here), false, &local));
    // On another machine, never.
    assert!(!may_probe_folder(None, Some(&there), false, &local));
    assert!(!may_probe_folder(Some(&ExecTarget::Node { node: there.clone() }), Some(&there), false, &local));
    // An isolating target inherited from its project or workspace (its own
    // `target` left out) is never probed, even run on this machine.
    for inherited in [&vm, &sandbox] {
        let effective = pill_proto::targets::effective_for_role(None, None, Some(inherited), None);
        assert!(!may_probe_folder(effective.as_ref(), Some(&here), true, &local), "{inherited:?}");
        let effective = pill_proto::targets::effective_for_role(None, None, None, Some(inherited));
        assert!(!may_probe_folder(effective.as_ref(), Some(&here), true, &local), "{inherited:?}");
    }
    // Not known where it ran: only a place here.
    assert!(may_probe_folder(None, None, true, &local));
    assert!(!may_probe_folder(None, None, false, &local));
}

fn git_ok(dir: &Path, args: &[&str]) {
    let out = Process::new("git").arg("-C").arg(dir).args(args).env_remove("GIT_DIR").env_remove("GIT_WORK_TREE").output().expect("git runs");
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

fn repo(dir: &Path) {
    std::fs::create_dir_all(dir).unwrap();
    git_ok(dir, &["init", "-q"]);
    git_ok(dir, &["checkout", "-q", "-b", "wip/hc-o1"]);
    git_ok(dir, &["config", "user.email", "test@example.invalid"]);
    git_ok(dir, &["config", "user.name", "Test"]);
    std::fs::write(dir.join("lib.rs"), "fn main() {}").unwrap();
    git_ok(dir, &["add", "lib.rs"]);
    git_ok(dir, &["commit", "-q", "-m", "first"]);
}

/// `PATH` may name the folder git is started in ahead of the system's.
#[cfg(unix)]
#[test]
fn the_git_probe_never_runs_a_git_planted_in_the_folder() {
    pill_git_confine::testing::with_a_planted_git(module_path!(), "the_git_probe_never_runs_a_git_planted_in_the_folder", |planted| {
        let run = tokio::runtime::Runtime::new().unwrap();
        let facts = run.block_on(git_facts(&planted.root)).expect("a repository has facts");
        assert!(planted.commit.starts_with(facts.head_sha.as_deref().unwrap()) && facts.untracked_count == 1, "{facts:?}");
    });
}

#[tokio::test]
async fn the_git_probe_is_additive_none_outside_git_and_dirty_inside() {
    let scratch = Scratch::new("settlement-git");
    // A plain folder (a writing project): no Git facts, and no error.
    let plain = scratch.dir.join("essay");
    std::fs::create_dir_all(&plain).unwrap();
    std::fs::write(plain.join("draft.md"), "words").unwrap();
    let above = Process::new("git").arg("-C").arg(&plain).args(["rev-parse", "--show-toplevel"]).env("GIT_CEILING_DIRECTORIES", std::env::temp_dir()).output().unwrap();
    assert!(!above.status.success(), "the scratch folder sits in no repository: {}", String::from_utf8_lossy(&above.stdout));
    assert_eq!(git_facts(&plain).await, None);
    assert_eq!(git_facts(&scratch.dir.join("not-there")).await, None);

    // A repository with a commit: clean, then dirty.
    let repo_dir = scratch.dir.join("repo");
    repo(&repo_dir);
    let clean = git_facts(&repo_dir).await.expect("a repository has facts");
    assert_eq!(clean.branch.as_deref(), Some("wip/hc-o1"));
    assert!(clean.head_sha.as_deref().is_some_and(|sha| sha.len() == 12), "{clean:?}");
    assert!(!clean.dirty && clean.untracked_count == 0, "{clean:?}");

    std::fs::write(repo_dir.join("lib.rs"), "fn main() { todo!() }").unwrap();
    std::fs::write(repo_dir.join("new.rs"), "").unwrap();
    let dirty = git_facts(&repo_dir).await.expect("a repository has facts");
    assert!(dirty.dirty && dirty.untracked_count == 1, "{dirty:?}");
    let facts = SettlementFacts { git: Some(dirty), ..Default::default() };
    let said = facts.summary().expect("something to say");
    assert!(said.contains("Warning: working folder has uncommitted changes (branch=wip/hc-o1, dirty=true, untracked=1)"), "{said}");

    // Only the folder itself: a clean sub-folder of a dirty repository is clean.
    let sub = repo_dir.join("docs");
    std::fs::create_dir_all(&sub).unwrap();
    let only_here = git_facts(&sub).await.expect("inside the repository");
    assert!(!only_here.dirty, "{only_here:?}");
}

/// P1-1: the repository's own file watcher (`core.fsmonitor`, a command
/// git would run) is never run by the hub's probe.
#[cfg(unix)]
#[tokio::test]
async fn the_git_probe_never_runs_the_repositorys_fsmonitor() {
    use std::os::unix::fs::PermissionsExt;
    let scratch = Scratch::new("settlement-fsmonitor");
    let repo_dir = scratch.dir.join("repo");
    repo(&repo_dir);
    let marker = scratch.dir.join("ran");
    let hook = scratch.dir.join("fsmonitor.sh");
    std::fs::write(&hook, format!("#!/bin/sh\ntouch '{}'\nexit 1\n", marker.display())).unwrap();
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    git_ok(&repo_dir, &["config", "core.fsmonitor", hook.to_str().unwrap()]);
    std::fs::write(repo_dir.join("lib.rs"), "changed").unwrap();
    let facts = git_facts(&repo_dir).await.expect("a repository has facts");
    assert!(facts.dirty, "{facts:?}");
    assert!(!marker.exists(), "the repository's fsmonitor ran");
}

/// M-1: a `filter.*` the repository's own config defines (or a file it
/// includes does) is never run on a changed file: its config is not read,
/// and it is probed as any other.
#[cfg(unix)]
#[tokio::test]
async fn the_git_probe_never_runs_a_filter_the_repositorys_own_config_defines() {
    use std::os::unix::fs::PermissionsExt;
    let scratch = Scratch::new("settlement-filter");
    let marker = scratch.dir.join("ran");
    let clean = scratch.dir.join("clean.sh");
    std::fs::write(&clean, format!("#!/bin/sh\ntouch '{}'\ncat\n", marker.display())).unwrap();
    std::fs::set_permissions(&clean, std::fs::Permissions::from_mode(0o755)).unwrap();

    // In its own config.
    let own = scratch.dir.join("own");
    repo(&own);
    git_ok(&own, &["config", "filter.probe.clean", clean.to_str().unwrap()]);
    std::fs::write(own.join(".gitattributes"), "*.rs filter=probe\n").unwrap();
    std::fs::write(own.join("lib.rs"), "fn main() { changed() }").unwrap();
    let facts = git_facts(&own).await.expect("probed");
    assert!(facts.dirty && facts.untracked_count == 1, "{facts:?}");

    // In a file its config includes.
    let included = scratch.dir.join("included");
    repo(&included);
    let filters = scratch.dir.join("filters.cfg");
    std::fs::write(&filters, format!("[filter \"probe\"]\n\tclean = {}\n", clean.display())).unwrap();
    git_ok(&included, &["config", "include.path", filters.to_str().unwrap()]);
    std::fs::write(included.join(".gitattributes"), "*.rs filter=probe\n").unwrap();
    std::fs::write(included.join("lib.rs"), "fn main() { changed() }").unwrap();
    let facts = git_facts(&included).await.expect("probed");
    assert!(facts.dirty && facts.untracked_count == 1, "{facts:?}");
    assert!(!marker.exists(), "the repository's filter ran");

    // Attributes naming a filter no config defines run nothing: probed.
    let plain = scratch.dir.join("plain");
    repo(&plain);
    std::fs::write(plain.join(".gitattributes"), "*.rs filter=lfs\n").unwrap();
    let facts = git_facts(&plain).await.expect("probed");
    assert!(facts.dirty && facts.untracked_count == 1, "{facts:?}");
}

/// Everything a repository can name for git to run, a submodule's config
/// and what fetches a partial clone's missing object included: none runs.
#[cfg(unix)]
#[tokio::test]
async fn the_git_probe_runs_nothing_a_hostile_repository_names() {
    use pill_git_confine::testing::Hostile;
    for own_hooks in [false, true] {
        let scratch = Scratch::new("settlement-hostile");
        let hostile = Hostile::make(&scratch.dir, own_hooks);
        hostile.plain(&["status", "--porcelain"]);
        assert!(["clean", "fsmonitor", "nested-clean"].iter().all(|name| hostile.ran().contains(*name)), "plain git runs them: {:?}", hostile.ran());
        hostile.forget();
        let facts = git_facts(&hostile.root).await.expect("probed");
        assert!(facts.dirty && facts.branch.as_deref() == Some("main"), "{facts:?}");
        assert!(hostile.ran().is_empty(), "own hooks: {own_hooks}, ran {:?}", hostile.ran());

        hostile.lose_head();
        hostile.plain(&["log", "-1"]);
        assert!(hostile.ran().contains("ssh"), "plain git fetches it: {:?}", hostile.ran());
        hostile.forget();
        git_facts(&hostile.root).await;
        assert!(hostile.ran().is_empty(), "own hooks: {own_hooks}, ran {:?}", hostile.ran());
    }
}

#[test]
fn porcelain_v2_is_read_whole() {
    let out = "# branch.oid 0123456789abcdef0123\n# branch.head main\n1 .M N... 100644 100644 100644 a b lib.rs\n? new.rs\n? other.rs\n";
    let facts = parse_status(out);
    assert_eq!((facts.branch.as_deref(), facts.head_sha.as_deref(), facts.dirty, facts.untracked_count), (Some("main"), Some("0123456789ab"), true, 2));
    let fresh = parse_status("# branch.oid (initial)\n# branch.head (detached)\n");
    assert_eq!((fresh.branch, fresh.head_sha, fresh.dirty), (None, None, false));
}

// --------------------------------------------------- what a turn changed

fn piece(thread: &ThreadId, seq: u64, entry: EntryBody) -> EntryFrame {
    EntryFrame { thread: thread.clone(), seq, at: now_ms(), block: seq, open: false, entry: Some(entry), detail: None, turn: None, ask: None, retract: false }
}

fn action(label: &str, state: ActionState, category: Option<ActionCategory>, tool_id: Option<&str>) -> EntryBody {
    serde_json::from_value(json!({ "kind": "action", "label": label, "state": state, "category": category, "tool_id": tool_id })).unwrap()
}

/// One call, as a node writes it: its first piece says what it was given
/// (kept beside it), its last how it ended; both in its own block.
fn call(thread: &ThreadId, seq: u64, block: u64, label: &str, tool_id: Option<&str>, input: Option<Value>, end: ActionState) -> Vec<EntryFrame> {
    let category = Some(ActionCategory::Edit);
    let given = input.map(|input| ActionDetail { tool: "tool".into(), input: Some(input), ..ActionDetail::default() });
    let running = EntryFrame { block, detail: given, ..piece(thread, seq, action(label, ActionState::Running, category, tool_id)) };
    let ended = EntryFrame { block, detail: Some(ActionDetail { tool: "tool".into(), output: Some("ok".into()), ..ActionDetail::default() }), ..piece(thread, seq + 1, action(label, end, category, tool_id)) };
    vec![running, ended]
}

fn changes(paths: &[&str]) -> EntryBody {
    EntryBody::Changes {
        summary: format!("Changed {} files", paths.len()),
        restore_point: "rp_1".into(),
        files: paths.iter().map(|path| TurnFile { path: (*path).to_owned(), status: FileStatus::Modified, old_path: None, added: 1, removed: 0 }).collect(),
    }
}

/// R-4: the files a turn changed come from what its file-changing tools
/// were called with, across harnesses, never from the labels nodes
/// narrate (which shorten paths, and say Pill's own actions with edit
/// verbs). Paths with spaces and quotes stand; a writing project with no
/// Git reports them as well.
#[test]
fn the_files_a_turn_edited_come_from_its_tools_and_their_input() {
    let thread = thread_id("thr_01JD0000000000000000000000");
    let done = ActionState::Done;
    let folder = Path::new("/work/essay");
    let patch = "*** Begin Patch\n*** Update File: src/a b.rs\n@@\n-old\n+new\n*** Add File: docs/new.md\n+hi\n*** Delete File: old.md\n*** Update File: src/c.rs\n*** Move to: src/moved.rs\n*** End Patch\n";
    let pieces = [
        vec![mark_piece(&thread, 1, started())],
        call(&thread, 2, 1, "Edited old.md", Some("edit_file"), Some(json!({ "kind": "editFile", "path": "old.md" })), done),
        vec![mark_piece(&thread, 4, ended(TurnOutcome::Completed)), mark_piece(&thread, 5, started())],
        // The engine's own, named by their real paths, not their labels.
        call(&thread, 6, 2, "Edited notes/a.md", Some("edit_file"), Some(json!({ "kind": "editFile", "path": "/work/essay/notes/a.md" })), done),
        call(&thread, 8, 3, "Wrote …/Final Draft.md", Some("write_file"), Some(json!({ "kind": "writeFile", "path": "docs/Final Draft.md", "content": "*** Add File: not-a-file.md\n" })), done),
        // Passed on as their harness named them.
        call(&thread, 10, 4, "Edited it's \"quoted\".rs", Some("MultiEdit"), Some(json!({ "kind": "unknown", "name": "MultiEdit", "input": { "file_path": "/work/essay/src/it's \"quoted\".rs", "edits": [] } })), done),
        call(&thread, 12, 5, "Edited analysis.ipynb", Some("NotebookEdit"), Some(json!({ "kind": "unknown", "name": "NotebookEdit", "input": { "notebook_path": "analysis.ipynb" } })), done),
        call(&thread, 14, 6, "Used replace file content", Some("replace_file_content"), Some(json!({ "kind": "unknown", "name": "replace_file_content", "input": { "TargetFile": "/work/essay/chapter 2.md", "toolSummary": "Fix the typo" } })), done),
        call(&thread, 16, 7, "Applied a patch", Some("apply_patch"), Some(json!({ "kind": "unknown", "name": "apply_patch", "input": { "input": patch } })), done),
        call(&thread, 18, 8, "Edited README.md", Some("str_replace_editor"), Some(json!({ "kind": "unknown", "name": "str_replace_editor", "input": { "command": "view", "path": "README.md" } })), done),
        call(&thread, 20, 9, "Edited src/lib.rs", Some("str_replace_editor"), Some(json!({ "kind": "unknown", "name": "str_replace_editor", "input": { "command": "str_replace", "path": "src/lib.rs" } })), done),
        // A multi-file patch that names no path gives none of its own; a
        // `changes` entry of the turn, where a node sends one, is merged.
        call(&thread, 22, 10, "Edited 3 files", Some("apply_patch"), Some(json!({ "kind": "applyPatch" })), done),
        // Pill's own actions said with edit verbs, and other tools: none.
        call(&thread, 24, 11, "Updated deliverable \"Spec\"", Some("mcp:pill:deliverable_patch"), Some(json!({ "kind": "mcp", "server": "pill", "tool": "deliverable_patch", "input": { "path": "spec.md" } })), done),
        // An MCP tool changes files elsewhere (a repository on GitHub),
        // never the thread's folder.
        call(&thread, 40, 18, "Deleted a file on GitHub", Some("mcp:github:delete_file"), Some(json!({ "kind": "mcp", "server": "github", "tool": "delete_file", "input": { "path": "remote.md" } })), done),
        call(&thread, 26, 12, "Updated dependencies", Some("exec"), Some(json!({ "kind": "exec", "command": "cargo update" })), done),
        call(&thread, 28, 13, "Updated plan", Some("todo"), Some(json!({ "kind": "todo", "items": [] })), done),
        call(&thread, 30, 14, "Read sources.md", Some("read_file"), Some(json!({ "kind": "readFile", "path": "sources.md" })), done),
        // A failed edit changed nothing.
        call(&thread, 32, 15, "Edited broken.md", Some("edit_file"), Some(json!({ "kind": "editFile", "path": "broken.md" })), ActionState::Failed),
        // An older node, with no tool id: by the kind of call it kept, and
        // never by a label alone.
        call(&thread, 34, 16, "Patched outline.md", None, Some(json!({ "kind": "editFile", "path": "outline.md" })), done),
        call(&thread, 36, 17, "Patched label-only.md", None, None, done),
        vec![piece(&thread, 38, changes(&["notes/a.md", "notes/c.md"]))],
        vec![mark_piece(&thread, 39, ended(TurnOutcome::Completed))],
    ]
    .concat();
    let (files, more) = changed_files(&pieces, Some(folder));
    assert_eq!(
        files,
        vec![
            "notes/a.md",
            "docs/Final Draft.md",
            "src/it's \"quoted\".rs",
            "analysis.ipynb",
            "chapter 2.md",
            "src/a b.rs",
            "docs/new.md",
            "old.md",
            "src/c.rs",
            "src/moved.rs",
            "src/lib.rs",
            "outline.md",
            "notes/c.md",
        ],
        "only the last turn's finished file changes, each once"
    );
    assert_eq!(more, 0);
    for never in ["remote.md", "spec.md", "sources.md", "broken.md", "README.md", "label-only.md", "not-a-file.md", "deliverable", "dependencies"] {
        assert!(!files.iter().any(|file| file.contains(never)), "{never}: {files:?}");
    }
    // A non-Git folder: files, and no Git line at all.
    let facts = SettlementFacts { changed_files: files, ..Default::default() };
    let said = facts.summary().expect("files to say");
    assert!(said.contains("changed_files=[notes/a.md, docs/Final Draft.md,") && !said.contains("git:"), "{said}");
    // Without a folder, a path stands as it was given.
    let (files, _) = changed_files(&pieces, None);
    assert_eq!(files.first().map(String::as_str), Some("/work/essay/notes/a.md"));
    // Past the cap, counted.
    let many: Vec<EntryFrame> = (0..25u64).flat_map(|n| call(&thread, 2 + 2 * n, n + 1, "Edited", Some("write_file"), Some(json!({ "kind": "writeFile", "path": format!("f{n}.md") })), done)).collect();
    let (files, more) = changed_files(&[vec![mark_piece(&thread, 1, started())], many].concat(), None);
    assert_eq!((files.len(), more), (pill_proto::SETTLEMENT_FILES_MOST, 5));
}

#[test]
fn a_patch_names_the_files_it_adds_updates_deletes_and_moves_to() {
    let patch = "*** Begin Patch\n*** Add File: docs/Final Draft.md\n+x\n*** Update File: a.rs\n*** Move to: b.rs\n*** Delete File: c d.rs  \n*** End Patch";
    assert_eq!(patch_files(patch), vec!["docs/Final Draft.md", "a.rs", "b.rs", "c d.rs"]);
}

/// The hub reads a patch's text as the node does (`crates/proto/src/agent.rs`
/// `a_patch_text_names_its_files` and
/// `a_unified_diffs_hunk_lines_are_never_its_files`, the same fixtures) and
/// the app (`client/app/test/action-file-open.test.mjs`).
#[test]
fn a_patch_text_is_read_as_the_node_and_the_app_read_it() {
    let codex = "*** Begin Patch\n*** Add File: src/new.rs\n+fn main() {}\n*** Update File: src/lib.rs\n*** Move to: src/core.rs\n@@\n-a\n+++ not a file\n*** Delete File: docs/Old Notes.md\n*** Update File: src/lib.rs\n*** End Patch\n";
    assert_eq!(patch_files(codex), ["src/new.rs", "src/lib.rs", "src/core.rs", "docs/Old Notes.md"], "`***` heads, each once");
    assert_eq!(patch_files(&codex.replace('\n', "\r\n")), ["src/new.rs", "src/lib.rs", "src/core.rs", "docs/Old Notes.md"]);
    assert!(patch_files("*** Update File:   \n--- a/x.rs\n+++ b/x.rs\n").is_empty(), "a header naming no file is still the `***` form");
    assert!(patch_files("*** Add File: /dev/null\n").is_empty());

    let unified = "diff --git a/src/a.rs b/src/a.rs\n--- a/src/a.rs\t2026-12-21 10:00\n+++ b/src/a.rs\t2026-12-21 10:01\n@@ -1 +1 @@\n-x\n+y\n--- /dev/null\n+++ b/src/new.rs\n@@ -0,0 +1 @@\n+z\n--- a/src/gone.rs\n+++ /dev/null\n@@ -1 +0,0 @@\n-w\n";
    assert_eq!(patch_files(unified), ["src/a.rs", "src/new.rs", "src/gone.rs"]);
    assert_eq!(patch_files(&unified.replace('\n', "\r\n")), ["src/a.rs", "src/new.rs", "src/gone.rs"]);
    assert_eq!(patch_files("--- a/x.rs\n+++ b/x.rs\n"), ["x.rs"], "a unified diff is read");
    assert_eq!(patch_files("--- a/x.rs\n+++ b/x.rs\n@@\n--- a/x.rs\n+++ b/x.rs\n"), ["x.rs"], "each once");
    assert!(patch_files("just words").is_empty());
    assert!(patch_files("").is_empty());

    // A hunk is counted by its header: its `-- old` and `++ counter` lines are its text.
    let one = "--- a/src/c.ts\n+++ b/src/c.ts\n@@ -1,3 +1,3 @@\n keep\n--- old\n+++ counter\n\\ No newline at end of file\n tail\n";
    assert_eq!(patch_files(one), ["src/c.ts"]);
    let blank = "--- a/src/c.ts\n+++ b/src/c.ts\n@@ -1,3 +1,3 @@\n keep\n\n--- old\n+++ counter\n";
    assert_eq!(patch_files(blank), ["src/c.ts"]);
    let many = "diff --git a/src/a.ts b/src/a.ts\n--- a/src/a.ts\n+++ b/src/a.ts\n@@ -1,2 +1,2 @@\n--- x\n+++ y\n ctx\ndiff --git a/src/b.ts b/src/b.ts\n--- a/src/b.ts\n+++ b/src/b.ts\n@@ -3 +3,2 @@\n-q\n+++ r\n+s\n";
    assert_eq!(patch_files(many), ["src/a.ts", "src/b.ts"]);
    let exact = "--- a/x.rs\n+++ b/x.rs\n@@ -1 +1 @@\n--- old\n+++ new\n@@ -5 +5 @@\n-p\n+q\n";
    assert_eq!(patch_files(exact), ["x.rs"], "exactly what the hunk owes, naming two files: its text");

    // Headers that overcount their bodies: the next file is still read.
    let over = "--- a/a.rs\n+++ b/a.rs\n@@ -1,5 +1,5 @@\n-a\n+b\ndiff --git a/b.rs b/b.rs\n--- a/b.rs\n+++ b/b.rs\n@@ -1 +1 @@\n-c\n+d\n";
    assert_eq!(patch_files(over), ["a.rs", "b.rs"]);
    let spaced = "--- a/a.rs\n+++ b/a.rs\n@@ -1,4 +1,4 @@\n-a\n+b\n\n--- a/b.rs\n+++ b/b.rs\n@@ -1 +1 @@\n-c\n+d\n";
    assert_eq!(patch_files(spaced), ["a.rs", "b.rs"]);
    let after = "--- a/a.rs\n+++ b/a.rs\n@@ -1 +1,3 @@\n-a\n+b\n--- a/b.rs\n+++ b/b.rs\n@@ -1 +1 @@\n-c\n+d\n";
    assert_eq!(patch_files(after), ["a.rs", "b.rs"]);
    let gone = "--- a/a.rs\n+++ b/a.rs\n@@ -1 +1,3 @@\n-a\n+b\n--- a/gone.rs\n+++ /dev/null\n";
    assert_eq!(patch_files(gone), ["a.rs", "gone.rs"]);

    // Overcounting by exactly the `(1, 1)` still owed: a pair naming one file (or `/dev/null` on one side) is the next file's.
    let over11 = "--- a/a.rs\n+++ b/a.rs\n@@ -1,2 +1,2 @@\n-a\n+b\n--- a/b.rs\n+++ b/b.rs\n@@ -1 +1 @@\n-c\n+d\n";
    assert_eq!(patch_files(over11), ["a.rs", "b.rs"]);
    assert_eq!(patch_files(&over11.replace('\n', "\r\n")), ["a.rs", "b.rs"]);
    let bare = "--- a/a.rs\n+++ b/a.rs\n@@ -1,2 +1,2 @@\n-a\n+b\n--- a/b.rs\n+++ b/b.rs\n@@\n-c\n+d\n";
    assert_eq!(patch_files(bare), ["a.rs", "b.rs"], "a bare `@@` after it");
    let cut = "--- a/a.rs\n+++ b/a.rs\n@@ -1,2 +1,2 @@\n-a\n+b\n--- a/b.rs\n+++ b/b.rs\n";
    assert_eq!(patch_files(cut), ["a.rs", "b.rs"], "truncated");
    let added = "--- a/a.rs\n+++ b/a.rs\n@@ -1,2 +1,2 @@\n-a\n+b\n--- /dev/null\n+++ b/new.rs\n@@ -0,0 +1 @@\n+z\n";
    assert_eq!(patch_files(added), ["a.rs", "new.rs"]);
    assert_eq!(patch_files("--- a/a.rs\n+++ b/a.rs\n@@ -1,2 +1,2 @@\n-a\n+b\n--- /dev/null\n+++ b/new.rs\n"), ["a.rs", "new.rs"]);
    let deleted = "--- a/a.rs\n+++ b/a.rs\n@@ -1,2 +1,2 @@\n-a\n+b\n--- a/gone.rs\n+++ /dev/null\n@@ -1 +0,0 @@\n-w\n";
    assert_eq!(patch_files(deleted), ["a.rs", "gone.rs"]);
    assert_eq!(patch_files("--- a/a.rs\n+++ b/a.rs\n@@ -1,2 +1,2 @@\n-a\n+b\n--- a/gone.rs\n+++ /dev/null\n"), ["a.rs", "gone.rs"]);
    // A hunk's own `-- x ` / `++ x` (no `a/`, `b/`), empty headers and `/dev/null` on both sides stay its text.
    let trailing = "--- a/x.rs\n+++ b/x.rs\n@@ -1,2 +1,2 @@\n ctx\n--- x \n+++ x\n";
    assert_eq!(patch_files(trailing), ["x.rs"]);
    let wide = "--- a/x.rs\n+++ b/x.rs\n@@ -1,3 +1,3 @@\n--- x \n+++ x\n tail\n";
    assert_eq!(patch_files(wide), ["x.rs"]);
    let empty = "--- a/x.rs\n+++ b/x.rs\n@@ -1 +1 @@\n--- \n+++ \n@@ -5 +5 @@\n-p\n+q\n";
    assert_eq!(patch_files(empty), ["x.rs"]);
    let nulls = "--- a/x.rs\n+++ b/x.rs\n@@ -1 +1 @@\n--- /dev/null\n+++ /dev/null\n@@ -5 +5 @@\n-p\n+q\n";
    assert_eq!(patch_files(nulls), ["x.rs"]);
}

/// A patch tool's text is read from every key the node reads it from
/// (`zeron_proto::patch_input_files`: `patch`, `patchText`, `patch_text`,
/// `input`, `diff`), its files from every list key (`filePaths` too), on
/// the call or the input it passes on; and an `apply_patch` a shell runs
/// with a here-document names a unified diff's files as well.
#[test]
fn a_patch_tools_files_are_read_from_every_key_the_node_reads() {
    let one = "--- a/src/c.ts\n+++ b/src/c.ts\n@@ -1,3 +1,3 @@\n keep\n--- old\n+++ counter\n tail\n";
    for key in ["patch", "patchText", "patch_text", "input", "diff"] {
        let typed = json!({ "kind": "applyPatch", key: one });
        assert_eq!(action_changed_files(Some("apply_patch"), &[&typed]), vec!["src/c.ts"], "{key}");
        let passed = json!({ "kind": "unknown", "name": "apply_patch", "input": { key: one } });
        assert_eq!(action_changed_files(Some("apply_patch"), &[&passed]), vec!["src/c.ts"], "{key}, passed on");
    }
    for key in ["paths", "files", "file_paths", "filePaths"] {
        let listed = json!({ "kind": "unknown", "name": "apply_patch", "input": { key: ["src/a.rs", { "path": "docs/b.md" }] } });
        assert_eq!(action_changed_files(Some("apply_patch"), &[&listed]), vec!["src/a.rs", "docs/b.md"], "{key}");
    }
    let both = json!({ "kind": "unknown", "name": "apply_patch", "input": { "filePaths": ["src/a.rs"], "patchText": "*** Begin Patch\n*** Update File: src/a.rs\n*** Add File: src/b.rs\n*** End Patch" } });
    assert_eq!(action_changed_files(Some("apply_patch"), &[&both]), vec!["src/a.rs", "src/a.rs", "src/b.rs"], "as given, possibly repeated");

    let heredoc = "cd /repo && apply_patch <<'EOF'\n--- a/src/x.rs\n+++ b/src/x.rs\n@@ -1,2 +1,2 @@\n-a\n+b\n--- a/src/y.rs\n+++ b/src/y.rs\n@@ -1 +1 @@\n--- old\n+++ new\nEOF";
    assert_eq!(exec_written_paths(heredoc), vec!["/repo/src/x.rs", "/repo/src/y.rs"]);
    let codex = "apply_patch <<'EOF'\n*** Begin Patch\n*** Update File: /docs/p.md\n*** Delete File: /docs/p.md\n*** End Patch\nEOF";
    assert_eq!(exec_written_paths(codex), vec!["/docs/p.md"]);
}

/// HM-17 P2-5: a turn's multi-file patches (Codex `fileChange`, Muse
/// `apply_patch`, OpenCode `patch`, each typed with every file in `paths`)
/// report every file they changed, relative to the folder, each once.
#[test]
fn a_turns_multi_file_patches_report_every_file() {
    let thread = thread_id("thr_01JD0000000000000000000000");
    let done = ActionState::Done;
    let folder = std::path::Path::new("/work/app");
    let pieces = [
        vec![mark_piece(&thread, 1, started())],
        call(&thread, 2, 1, "Edited 2 files", Some("apply_patch"), Some(json!({ "kind": "applyPatch", "paths": ["/work/app/src/codex.rs", "/work/app/docs/Final Draft.md"] })), done),
        call(&thread, 4, 2, "Edited 2 files", Some("apply_patch"), Some(json!({ "kind": "applyPatch", "paths": ["src/muse.rs", "/work/app/src/codex.rs"] })), done),
        call(&thread, 6, 3, "Edited 3 files", Some("apply_patch"), Some(json!({ "kind": "applyPatch", "paths": ["src/opencode.rs", "src/gone.rs", "src/new.rs"] })), done),
        vec![mark_piece(&thread, 8, ended(TurnOutcome::Completed))],
    ]
    .concat();
    let (files, more) = changed_files(&pieces, Some(folder));
    assert_eq!(files, vec!["src/codex.rs", "docs/Final Draft.md", "src/muse.rs", "src/opencode.rs", "src/gone.rs", "src/new.rs"]);
    assert_eq!(more, 0);
}

/// P2-1: a call said again in its block (an ACP agent's placeholder edit,
/// typed anew once it names its file) counts by every input it was given:
/// the newest says what the call is, and its file is reported.
#[test]
fn a_call_typed_anew_in_its_block_reports_the_file_it_named_later() {
    let thread = thread_id("thr_01JD0000000000000000000000");
    let edit = Some(ActionCategory::Edit);
    let given = |seq: u64, input: Value| EntryFrame {
        block: 2,
        detail: Some(ActionDetail { tool: "tool".into(), input: Some(input), ..ActionDetail::default() }),
        ..piece(&thread, seq, action("Editing a file", ActionState::Running, edit, Some("apply_patch")))
    };
    let pieces = vec![
        mark_piece(&thread, 1, started()),
        given(2, json!({ "kind": "applyPatch" })),
        given(3, json!({ "kind": "editFile", "path": "src/x.rs" })),
        EntryFrame { block: 2, ..piece(&thread, 4, action("Edited src/x.rs", ActionState::Done, edit, Some("edit_file"))) },
        mark_piece(&thread, 5, ended(TurnOutcome::Completed)),
    ];
    assert_eq!(changed_files(&pieces, None), (vec!["src/x.rs".to_owned()], 0));

    // Typed anew as a view, the newest says it changed nothing.
    let viewed = vec![
        mark_piece(&thread, 1, started()),
        given(2, json!({ "kind": "editFile", "path": "src/y.rs" })),
        given(3, json!({ "kind": "unknown", "name": "str_replace_editor", "input": { "command": "view", "path": "src/y.rs" } })),
        EntryFrame { block: 2, ..piece(&thread, 4, action("Viewed src/y.rs", ActionState::Done, edit, Some("str_replace_editor"))) },
    ];
    assert_eq!(changed_files(&viewed, None), (Vec::<String>::new(), 0));
}

/// HM-17 S08: one finished action's files, as `changed_files` reads them
/// for a turn: by its tool and every input its block was given, the newest
/// saying what the call is; none for a view, a shell command or an MCP tool.
#[test]
fn one_actions_changed_files_are_read_as_a_turns_are() {
    let patch = json!({ "kind": "unknown", "name": "apply_patch", "input": { "input": "*** Begin Patch\n*** Update File: /docs/a.md\n*** Add File: notes/b.md\n*** End Patch\n" } });
    assert_eq!(action_changed_files(Some("apply_patch"), &[&patch]), vec!["/docs/a.md", "notes/b.md"]);
    let edit = json!({ "kind": "editFile", "path": "/docs/c.md" });
    assert_eq!(action_changed_files(Some("edit_file"), &[&edit]), vec!["/docs/c.md"]);
    assert_eq!(action_changed_files(None, &[&edit]), vec!["/docs/c.md"], "an older node's, by its kind");
    let placeholder = json!({ "kind": "applyPatch" });
    assert_eq!(action_changed_files(Some("edit_file"), &[&placeholder, &edit]), vec!["/docs/c.md"], "typed anew");
    let view = json!({ "kind": "unknown", "name": "str_replace_editor", "input": { "command": "view", "path": "/docs/c.md" } });
    assert!(action_changed_files(Some("str_replace_editor"), &[&edit, &view]).is_empty(), "the newest only views");
    let exec = json!({ "kind": "exec", "command": "echo x > /docs/d.md" });
    assert!(action_changed_files(Some("exec"), &[&exec]).is_empty(), "a shell command's are its own");
    let mcp = json!({ "kind": "mcp", "server": "github", "tool": "write_file", "input": { "path": "/docs/e.md" } });
    assert!(action_changed_files(Some("mcp:github:write_file"), &[&mcp]).is_empty());
    assert!(action_changed_files(Some("edit_file"), &[]).is_empty());
    // HM-17 P2-5: a harness's patch of several files (Codex `fileChange`,
    // Muse `apply_patch`, OpenCode `patch`), typed with every file in
    // `paths`, names them all; one of one file keeps it in `path`.
    let several = json!({ "kind": "applyPatch", "paths": ["/docs/a.md", "notes/Final Draft.md"] });
    assert_eq!(action_changed_files(Some("apply_patch"), &[&several]), vec!["/docs/a.md", "notes/Final Draft.md"]);
    assert_eq!(action_changed_files(None, &[&several]), vec!["/docs/a.md", "notes/Final Draft.md"], "by its kind");
    let one = json!({ "kind": "applyPatch", "path": "/docs/a.md" });
    assert_eq!(action_changed_files(Some("apply_patch"), &[&one]), vec!["/docs/a.md"]);
}

/// HM-17 S08: the files a shell command writes, as far as the command says:
/// redirects, `tee`, `sed -i`/`perl -i`, `cp`/`mv`'s destination, inline
/// scripts that plainly write, relative paths after `cd` both ways, a
/// shell's `-c` script read as a command; never a command that only reads.
#[test]
fn a_shell_command_names_the_files_it_writes_and_a_read_names_none() {
    let cases: &[(&str, &[&str])] = &[
        ("echo hi > /docs/a.md", &["/docs/a.md"]),
        ("printf x >> notes/log.md 2>/dev/null", &["notes/log.md"]),
        ("date >| /tmp/now.txt", &["/tmp/now.txt"]),
        ("echo a 1> one.log; echo b 1>> one.log; echo c &> both.log", &["one.log", "both.log"]),
        ("cargo build 2> err.log >/dev/null 2>&1", &[]),
        ("cat a.json | tee -a /docs/a.md out.txt > /dev/null", &["/docs/a.md", "out.txt"]),
        ("sed -i 's/a/b/' /docs/a.md", &["/docs/a.md"]),
        ("sed -i.bak -e 's/a/b/' -e 's/c/d/' x.md y.md", &["x.md", "y.md"]),
        ("sed -i '' 's/a/b/' mac.md", &["mac.md"]),
        ("sed -Ei 's/(a)/b/' e.md", &["e.md"]),
        ("perl -pi -e 's/a/b/' f.txt", &["f.txt"]),
        ("cp a.txt /docs/b.txt", &["/docs/b.txt"]),
        ("mv -f old.md /docs/new.md", &["/docs/new.md"]),
        // Into a folder: each source's name in it, never the folder.
        ("cp -t /docs a.md", &["/docs/a.md"]),
        ("cp --target-directory=/docs src/a.md", &["/docs/a.md"]),
        ("cp a.md b.md /docs/", &["/docs/a.md", "/docs/b.md"]),
        ("mv a.md b.md /docs", &["/docs/a.md", "/docs/b.md"]),
        ("cp -r src/ dest/", &["dest/src"]),
        // After a known folder, under it only; with none, as written.
        ("cd /abs/dir && sed -i 's/x/y/' rel.json", &["/abs/dir/rel.json"]),
        ("cd /abs/dir; cd sub && echo x > ./out.md", &["/abs/dir/sub/out.md"]),
        ("cd /abs/dir | true; echo x > here.md", &["here.md"]),
        ("cd $HOME && echo x > there.md", &["there.md"]),
        ("cd /repo && echo x > ~/notes.md", &[]),
        // A subshell's folder holds only inside it.
        ("(cd /sub && echo x > a.md); echo y > b.md", &["/sub/a.md", "b.md"]),
        ("cd /top && (cd inner && echo x > a.md) && echo y > b.md", &["/top/inner/a.md", "/top/b.md"]),
        ("python3 -c \"open('/docs/a.md', 'w').write('x')\"", &["/docs/a.md"]),
        ("python3 -c \"import json; json.dump({}, open('/docs/a.json', mode='w'))\"", &["/docs/a.json"]),
        ("python3 -c \"import os; os.replace('/tmp/x', '/docs/e.md')\"", &["/docs/e.md"]),
        ("node -e \"require('fs').writeFileSync('/docs/b.md', 'x')\"", &["/docs/b.md"]),
        ("ruby -e \"File.write('/docs/r.txt', 'x')\"", &["/docs/r.txt"]),
        ("python3 - <<'EOF'\nfrom pathlib import Path\nPath('/docs/c.md').write_text('hi')\nEOF", &["/docs/c.md"]),
        ("cat > /docs/d.md <<'EOF'\nhello > not/a/file.md\nEOF", &["/docs/d.md"]),
        ("bash -lc 'cd /srv && echo x > y.md'", &["/srv/y.md"]),
        ("bash -o pipefail -c 'cat a | tee /docs/t.md'", &["/docs/t.md"]),
        ("sh +o posix -ec 'echo x > /docs/u.md'", &["/docs/u.md"]),
        ("apply_patch <<'EOF'\n*** Begin Patch\n*** Update File: /docs/p.md\n@@\n-a\n+b\n*** Add File: notes/q.md\n+x\n*** End Patch\nEOF", &["/docs/p.md", "notes/q.md"]),
        ("cd /repo && apply_patch '*** Begin Patch\n*** Update File: src/r.rs\n*** End Patch'", &["/repo/src/r.rs"]),
        ("perl -pi -e's/a/b/' f.txt g.txt", &["f.txt", "g.txt"]),
        ("perl -i.bak -pe 's/a/b/' h.txt", &["h.txt"]),
        ("python3 -c \"from pathlib import Path; p = Path('/docs/a.md'); p.write_text('x')\"", &["/docs/a.md"]),
        ("FOO=1 sudo -u me tee /etc/x.conf < in.txt", &["/etc/x.conf"]),
        // HiveBench `S08`: a variable the command set itself, first.
        ("f=/docs/user.json; sed -i 's/\"user_name\"/\"display_name\"/' $f; cat $f; python3 -I -c \"import json;print(list(json.load(open('$f'))['user']))\"", &["/docs/user.json"]),
        ("f=/docs/a.json; sed -i 's/a/b/' $f && cat $f && python3 -m json.tool $f >/dev/null && echo valid", &["/docs/a.json"]),
        ("P=/repo; mkdir -p $P/src && cat > $P/src/a.ts <<'EOF'\nconst f = `$P`;\nEOF", &["/repo/src/a.ts"]),
        ("P=/repo\nF=\"${P}/a b.md\"\necho x | tee \"$F\"", &["/repo/a b.md"]),
        ("D=/repo && cd \"$D\" && sed -i 's/$x/y/' a.md", &["/repo/a.md"]),
        ("export OUT=/docs/o.md; echo x > \"$OUT\"", &["/docs/o.md"]),
        ("f=/docs/a.md; python3 -c \"open('$f', 'w').write('x')\"", &["/docs/a.md"]),
        ("f=/docs/a.md; bash -c \"sed -i s/a/b/ $f\"", &["/docs/a.md"]),
        ("bash -lc 'f=/docs/a.md; sed -i s/a/b/ $f'", &["/docs/a.md"]),
        ("f=/a.md; (f=/b.md; echo x > $f); echo y > $f", &["/b.md", "/a.md"]),
        ("f=/a.md; echo x > $f; f=/b.md; echo x > $f", &["/a.md", "/b.md"]),
        ("if [ -d /x ]; then f=/a.md; fi; echo x > $f", &["/a.md"]),
        // A group is the shell's own; one in a pipeline or apart is not.
        ("{ f=/a.md; echo x > $f; }", &["/a.md"]),
        ("{ f=/a.md; }; echo x > $f", &["/a.md"]),
        ("f=/a.md; { echo hi; f=/b.md; } | cat; echo x > $f", &["/a.md"]),
        ("f=/a.md; { f=/b.md; } & echo x > $f", &["/a.md"]),
        ("f=/a.md; { f=/b.md; echo x; } > $f", &["/a.md"]),
        // A function's own variable is gone when it ends.
        ("f=/a.md; g() { local f=/b.md; }; g; echo x > $f", &["/a.md"]),
        ("f=/a.md; function g { declare f=/b.md; echo x > $f; }; g; echo x > $f", &["/b.md", "/a.md"]),
        ("f=/a.md; g() ( f=/b.md ); g; echo x > $f", &["/a.md"]),
        // A `case` pattern's `)` closes no subshell, and is no command.
        ("f=/b.md; (f=/a.md; case \"$m\" in a) echo x > \"$f\" ;; esac)", &["/a.md"]),
        ("f=/b.md; (case $m in a|b) echo x ;; (c) echo y ;; esac; f=/a.md); echo x > $f", &["/b.md"]),
        ("case $m in done) echo x > /a.md ;; if) echo y ;; esac; f=/b.md; echo x > $f", &["/a.md", "/b.md"]),
        // Only a command run in this shell sets its variables.
        ("X=/a.md; A=1 X=/b.md export Y=/c.md; echo x > \"$X\"; echo x > \"$Y\"", &["/a.md", "/c.md"]),
        ("X=/a.md; env X=/b.md export Y=/c.md; echo x > \"$X\"", &["/a.md"]),
        ("X=/a.md; sudo export X=/b.md; echo x > \"$X\"", &["/a.md"]),
        ("f=/a.md; export f=/b.md g=$f; echo x > $g", &["/a.md"]),
        ("declare -rx f=/a.md; echo x > $f", &["/a.md"]),
        // A name ends where its quotes do.
        ("f=/docs/a; fbar=/docs/wrong.md; echo x > \"$f\"bar", &["/docs/abar"]),
        ("base=/docs/user; sed -i 's/a/b/' \"$base\"_v2.json", &["/docs/user_v2.json"]),
        ("base=/docs/user; sed -i 's/a/b/' $base\"_v2.json\"", &["/docs/user_v2.json"]),
        // Arithmetic compares, and redirects nothing.
        ("n=1; if ((n > 0)); then echo $((n+1)) > /$n.md; fi", &["/1.md"]),
        ("((cd /x; echo y > a.md); echo z > b.md)", &["/x/a.md", "b.md"]),
        // A `<(…)` or `>(…)` a redirect takes ends before what follows it.
        ("read -r n < <(cmd); sed -i s/a/b/ /a.md", &["/a.md"]),
        ("read -r n < <(cmd)\nsed -i s/a/b/ /a.md", &["/a.md"]),
        ("while read -r l; do echo $l; done < <(ls) > /a.md", &["/a.md"]),
        ("f=/a.md; while read -r l; do g=\"/b/$l\"; done < <(ls); echo x > \"$f\"", &["/a.md"]),
        ("cd /r; cmd 2> >(cd /x; tee e.md); echo x > a.md", &["/x/e.md", "/r/a.md"]),
        ("cmd > >(tee /e.md)", &["/e.md"]),
        // Quotes within a `$(…)` do not end those around it.
        ("echo \"$(date \"+%Y b\")\" > /a.md", &["/a.md"]),
        ("echo \"$(echo \"$(echo \")\")\" \"b c\")\" > /a.md; echo x > /b.md", &["/a.md", "/b.md"]),
        ("git commit -m \"$(cat <<'EOF'\nit's \"half (done\nEOF\n)\"; echo x > /a.md", &["/a.md"]),
        ("python3 -c \"$(cat <<'EOF'\nprint(\"it's\")\nEOF\n)\"; echo x > /b.md", &["/b.md"]),
        ("echo \"$(ls # it's (here\n)\" > /a.md", &["/a.md"]),
        // One that never closes is text.
        ("echo \"cost $(5 a\"; echo x > /a.md", &["/a.md"]),
        // A function called in another sets only its own.
        ("h() { g=/b.md; }; g() { f=/a.md; h; echo x > \"$f\"; }; g", &["/a.md"]),
        ("h() { local f=/b.md; }; g() { f=/a.md; h; echo x > \"$f\"; }; g", &["/a.md"]),
        // A comment begins no `${…}`, no quoted space and no line that goes on.
        ("line=\"a # note\"; f=/a.md\nname=$(echo ${line%% #*})\nf=/b.md\ncase \"$name\" in\n  a) echo hi ;;\nesac\necho x > \"$f\"", &["/b.md"]),
        ("n=1; f=/a.md\nt=$(echo fix${n:+ #$n})\nf=/b.md\ncase \"$t\" in\n  a) echo hi ;;\nesac\necho x > \"$f\"", &["/b.md"]),
        ("f=/a.md\nt=$(echo \\ #a)\nf=/b.md\ncase \"$t\" in\n  a) echo hi ;;\nesac\necho x > \"$f\"", &["/b.md"]),
        ("name=$(echo ${line%% #*}); echo \"$name\" > /a.md", &["/a.md"]),
        ("x=$(echo a\\\n#b); echo x > /a.md", &["/a.md"]),
        ("x=\"$(echo \"${y%'\"'*}\" \"c d\")\"; echo x > /a.md", &["/a.md"]),
        ("x=\"$(echo \"${y:-it's}\" \"c d\")\"; echo x > /a.md", &["/a.md"]),
        // A here-document in a `$(…)` ends where bash ends it, by all of its
        // delimiter, and waits for a new line of its own `$(…)`.
        ("f=/a.md; x=$(cat <<EOF\nfoo\nEOF)\nf=/b.md; echo x > \"$f\"", &["/b.md"]),
        ("x=$(cat <<\"E F\"\nit's (\nE F\n); echo x > /a.md", &["/a.md"]),
        ("x=$(cat <<\"\"\nit's (\n\necho b); echo x > /a.md", &["/a.md"]),
        ("x=$(cat <<E; echo $(echo a\necho b)\nit's (\nE\n); echo x > /a.md", &["/a.md"]),
        // A `<(…)` is a word, and what follows it the same command's.
        ("f=/a.md; f=/b.md < <(cmd) cat; echo x > \"$f\"", &["/a.md"]),
        ("sed -i s/a/b/ < <(cmd) /a.md", &["/a.md"]),
        ("diff <(a) <(b) > /a.md", &["/a.md"]),
        // A variable surely a function's own shields its caller's, and one that
        // may be names what either way holds.
        ("g() { { local f; }; f=/b.md; }; f=/a.md; g; echo x > \"$f\"", &["/a.md"]),
        ("g() { local f; [ -n \"$1\" ] && local f; f=/b.md; }; f=/a.md; g; echo x > \"$f\"", &["/a.md"]),
        ("g() { [ -n \"$1\" ] && local f; }; f=/a.md; g; echo x > \"$f\"", &["/a.md"]),
        ("g() { [ -n \"$1\" ] && local f; f=/b.md; echo x > \"$f\"; }; f=/a.md; g", &["/b.md"]),
        ("g() { if [ -n \"$1\" ]; then local f=/b.md; echo x > \"$f\"; fi; }; f=/a.md; g; echo x > \"$f\"", &["/a.md"]),
        ("g() { ( local f=/a.md; echo x > \"$f\" ); }; g", &["/a.md"]),
        ("g() { ( declare -g f=/b.md; echo x > \"$f\" ); }; g", &["/b.md"]),
        ("g() { local f=/a.md; ( h() { declare -g e=/b.md; echo x > \"$e\"; }; h ); echo x > \"$f\"; }; g", &["/b.md", "/a.md"]),
        // `-g` of a variable that has a builtin's name is as of any other.
        ("declare -g local=/b.md; echo x > \"$local\"", &["/b.md"]),
        ("g() { declare -g local=/b.md; echo x > \"$local\"; }; g", &["/b.md"]),
        // A `'` in the word of a `${…}` within another, of one of the shell's own
        // or of an array's is no quote, as in one of a name: so zsh and dash read
        // them, where bash takes some for one.
        ("f=/a.md; x=\"$(echo \"${x:-${y:-it's}}\")\"; f=/b.md # don't\necho x > \"$f\"", &["/b.md"]),
        ("x=\"$(echo \"${@:-it's}\" \"c d\")\"; echo x > /a.md", &["/a.md"]),
        ("x=\"$(echo \"${*:+it's}\" \"c d\")\"; echo x > /a.md", &["/a.md"]),
        ("x=\"$(echo \"${?:-it's}\" \"c d\")\"; echo x > /a.md", &["/a.md"]),
        ("x=\"$(echo \"${arr[0]:-it's}\" \"c d\")\"; echo x > /a.md", &["/a.md"]),
        ("x=\"$(echo \"${arr[${i[0]}]-it's}\" \"c d\")\"; echo x > /a.md", &["/a.md"]),
        ("x=\"$(echo \"${!f:-it's}\" \"c d\")\"; echo x > /a.md", &["/a.md"]),
        ("x=\"$(echo \"${y:-${z%'\"'*}}\" \"c d\")\"; echo x > /a.md", &["/a.md"]),
        ("x=\"$(echo \"${arr[0]%'\"'*}\" \"c d\")\"; echo x > /a.md", &["/a.md"]),
        ("x=\"$(echo ${y:-${z:-'a\"b'}} \"c d\")\"; echo x > /a.md", &["/a.md"]),
        // An index's own quotes may hold a `]` and what looks like a word after
        // it, and `::-` begins a length, no word: bash reads a quote in each.
        ("declare -A arr\nf=/a.md\nx=\"$(echo \"${arr[']-']%'\"'}\")\"\nf=/b.md\n# \"}\")\"\necho x > \"$f\"", &["/b.md"]),
        ("declare -A arr\nf=/a.md\nx=\"$(echo \"${arr[\"]-\"]%'\"'}\")\"\nf=/b.md\n# \"}\")\"\necho x > \"$f\"", &["/b.md"]),
        ("declare -A arr\nf=/a.md\nx=\"$(echo \"${arr[\\]-]%'\"'}\")\"\nf=/b.md\n# \"}\")\"\necho x > \"$f\"", &["/b.md"]),
        ("f=/a.md; y=abc\nx=\"$(echo \"${y::-1'\"'}\")\"\nf=/b.md\n# \"}\")\"\necho x > \"$f\"", &["/b.md"]),
        ("f=/a.md; x=\"$(echo \"${y::-1}\" \"it's\")\"; f=/b.md # don't\necho x > \"$f\"", &["/b.md"]),
        // The word after an index of plain quotes is one still, as is zsh's `::=`.
        ("declare -A arr; f=/a.md; x=\"$(echo \"${arr[\"k\"]:-don't}\")\"; f=/b.md # don't\necho x > \"$f\"", &["/b.md"]),
        ("declare -A arr; f=/a.md; x=\"$(echo \"${arr[']-']:-don't}\")\"; f=/b.md # don't\necho x > \"$f\"", &["/b.md"]),
        ("f=/a.md; x=\"$(echo \"${y::=don't}\")\"; f=/b.md # don't\necho x > \"$f\"", &["/b.md"]),
        // A `]` within a `$(…)`, a `${…}` or backquotes ends no index.
        ("declare -A arr\nf=/a.md\nx=\"$(echo \"${arr[$(echo ]-)]%'\"'}\")\"\nf=/b.md\n# \"}\")\"\necho x > \"$f\"", &["/b.md"]),
        ("declare -A arr\nf=/a.md\nx=\"$(echo \"${arr[$(echo k | sed s/]-//)]%'\"'}\")\"\nf=/b.md\n# \"}\")\"\necho x > \"$f\"", &["/b.md"]),
        ("declare -A arr\nf=/a.md\nx=\"$(echo \"${arr[${b:-]-}]%'\"'}\")\"\nf=/b.md\n# \"}\")\"\necho x > \"$f\"", &["/b.md"]),
        ("declare -A arr\nf=/a.md\nx=\"$(echo \"${arr[`echo ]-`]%'\"'}\")\"\nf=/b.md\n# \"}\")\"\necho x > \"$f\"", &["/b.md"]),
        // The word after such an index is one still, in zsh.
        ("declare -A arr; f=/a.md; x=\"$(echo \"${arr[\"${k}\"]:-don't}\")\"; f=/b.md # don't\necho x > \"$f\"", &["/b.md"]),
        ("declare -A arr; f=/a.md; x=\"$(echo \"${arr[\"$(echo k)\"]:-don't}\")\"; f=/b.md # don't\necho x > \"$f\"", &["/b.md"]),
        ("declare -A arr; f=/a.md; x=\"$(echo \"${arr[\\]-]:-don't}\")\"; f=/b.md # don't\necho x > \"$f\"", &["/b.md"]),
        ("declare -A arr; f=/a.md; x=\"$(echo \"${arr[$((i+1))]:-don't}\")\"; f=/b.md # don't\necho x > \"$f\"", &["/b.md"]),
        ("declare -A arr; f=/a.md; x=\"$(echo \"${arr[$(echo k)]:-don't}\")\"; f=/b.md # don't\necho x > \"$f\"", &["/b.md"]),
        ("declare -A arr; f=/a.md; x=\"$(echo \"${arr[`echo k`]:-don't}\")\"; f=/b.md # don't\necho x > \"$f\"", &["/b.md"]),
        // An escaped `$` opens nothing in one, nor does a `<(` outside a `$(…)`.
        ("declare -A arr\nf=/a.md\nx=\"$(echo \"${arr[\\$(]%)a]-'\"'}\")\"\nf=/b.md\n# \"}\")\"\necho x > \"$f\"", &["/b.md"]),
        ("declare -A arr\nf=/a.md\nx=\"$(echo \"${arr[\"\\$(\"]%\"a)b\"a]-'\"'}\")\"\nf=/b.md\n# \"}\")\"\necho x > \"$f\"", &["/b.md"]),
        ("declare -A arr\nf=/a.md\nx=\"$(echo \"${arr[\"\\${\"]%\"a}b\"a]-'\"'}\")\"\nf=/b.md\n# \"}\")\"\necho x > \"$f\"", &["/b.md"]),
        ("declare -A arr\nf=/a.md\nx=\"$(echo \"${arr[<(]%)a]-'\"'}\")\"\nf=/b.md\n# \"}\")\"\necho x > \"$f\"", &["/b.md"]),
        ("declare -A arr\nf=/a.md\nx=\"$(echo \"${arr[>(]%)a]-'\"'}\")\"\nf=/b.md\n# \"}\")\"\necho x > \"$f\"", &["/b.md"]),
        ("declare -A arr\nf=/a.md\nx=\"$(echo \"${arr[$(cat <(echo ]-))]%'\"'}\")\"\nf=/b.md\n# \"}\")\"\necho x > \"$f\"", &["/b.md"]),
        ("declare -A arr; f=/a.md; x=\"$(echo \"${arr[\\$(]:-don't}\")\"; f=/b.md # don't\necho x > \"$f\"", &["/b.md"]),
        ("declare -A arr; f=/a.md; x=\"$(echo \"${arr[<(echo k)]:-don't}\")\"; f=/b.md # don't\necho x > \"$f\"", &["/b.md"]),
        // Nor does a `(` within that `<(`, where a `[` pairs with its `]` in zsh.
        ("declare -A arr; f=/a.md; x=\"$(echo \"${arr[<(a[0])]:-don't}\")\"; f=/b.md # don't\necho x > \"$f\"", &["/b.md"]),
        ("declare -A arr; f=/a.md; x=\"$(echo \"${arr[\\<(a[0])]:-don't}\")\"; f=/b.md # don't\necho x > \"$f\"", &["/b.md"]),
        ("declare -A arr; f=/a.md; x=\"$(echo \"${arr[<((a))]:-don't}\")\"; f=/b.md # don't\necho x > \"$f\"", &["/b.md"]),
        // Nor is one read past a `}`, a `${` or a `$(` within a `'…'`.
        ("declare -A arr; f=/a.md; x=\"$(echo \"${arr['}']:-\"a'b\"}\")\"; f=/b.md # ')\"\necho x > \"$f\"", &["/b.md"]),
        ("declare -A arr; f=/a.md; x=\"$(echo \"${arr['${']:-x}\")\"; f=/b.md # ' }}\")\"\necho x > \"$f\"", &["/b.md"]),
        ("declare -A arr; f=/a.md; x=\"$(echo \"${arr['$(']:-x}\")\"; f=/b.md # ' )}\")\"\necho x > \"$f\"", &["/b.md"]),
        ("declare -A arr; f=/a.md; x=\"$(echo \"${arr[${b:-'}'}]:-\"a'b\"}\")\"; f=/b.md # ')\"\necho x > \"$f\"", &["/b.md"]),
        // The quotes of a `${…}` in others end only what it holds.
        ("f=/a.md; x=\"${y:-\"it's\"}\"; f=/b.md # don't\necho x > \"$f\"", &["/b.md"]),
        ("f=/a.md; x=\"${y:-${z:-\"it's\"}}\"; f=/b.md # don't\necho x > \"$f\"", &["/b.md"]),
        ("f=/a.md; x=\"p ${y:-a \"it's\" b} q\"; f=/b.md # don't\necho x > \"$f\"", &["/b.md"]),
        ("f=/a.md; x=\"${y:-\"$(echo \"it's\")\"}\"; f=/b.md # don't\necho x > \"$f\"", &["/b.md"]),
        ("f=/a.md; y=k; x=\"${y%'\"'}\"; f=/b.md # \"\necho x > \"$f\"", &["/b.md"]),
        // Nor does a `$(` that a pattern quotes open one.
        ("f=/a.md; y=k; x=\"${y%'$('}\"; f=/b.md # it's )\"\necho x > \"$f\"", &["/b.md"]),
        ("f=/a.md; y=; x=\"${y:-$(f=/c.md; echo \"it's $f }\")}\"; echo x > \"$f\"", &["/a.md"]),
        ("f=/a.md; x=\"${y:-\"a\"}${z:-\"it's\"}\"; f=/b.md # don't\necho x > \"$f\"", &["/b.md"]),
        // A here-document whose `$(…)` ends before its line does not wait for one
        // outside it; one of a plain subshell's does.
        ("x=$(cat <<A $(cat <<B)\nit's\nA\n); echo x > /a.md", &["/a.md"]),
        ("x=$(cat <<E; echo $(cat <<F)\nline1\nE\n); echo x > /a.md", &["/a.md"]),
        ("x=$(cat <<E < <(cat <<F)\nit's\nE\n); echo x > /a.md", &["/a.md"]),
        ("x=$( (cat <<F); echo\nit's (\nF\n); echo x > /a.md", &["/a.md"]),
        // Its delimiter may be a `$'…'`, and go on over lines.
        ("x=$(cat <<$'A'\nit's\nA\n); echo x > /a.md", &["/a.md"]),
        ("x=$(cat <<$'A\\'B C'\nit's\nA'B C\n); echo x > /a.md", &["/a.md"]),
        ("x=$(cat <<$'A\\?\\\"\\\\\\tB'\nit's\nA?\"\\\tB\n); echo x > /a.md", &["/a.md"]),
        ("x=$(cat <<A\\\nB\nit's\nAB\n); echo x > /a.md", &["/a.md"]),
        ("x=$(cat << \\\n AB\nit's\nAB\n); echo x > /a.md", &["/a.md"]),
        ("x=$(cat <<\"A\\\nB\"\nit's\nAB\n); echo x > /a.md", &["/a.md"]),
        ("x=$(cat <<\"A\\\"B\"\nit's\nA\"B\n); echo x > /a.md", &["/a.md"]),
        // So may one outside a `$(…)`, and an escape in it gives a character's code.
        ("cat <<$'A\\x41B'\nit's\nAAB\necho x > /a.md", &["/a.md"]),
        ("cat <<$'A\\101B'\nit's\nAAB\necho x > /a.md", &["/a.md"]),
        ("cat <<$'A\\u0041\\U00000042'\nit's\nAAB\necho x > /a.md", &["/a.md"]),
        ("cat <<-$'A B'\nit's\n\tA B\necho x > /a.md", &["/a.md"]),
        ("cat <<$'A\\'B'; echo y > /b.md\nit's\nA'B\necho x > /a.md", &["/b.md", "/a.md"]),
        // One of two lines is never found: all that follows is its body.
        ("cat <<$'A\\nB'; echo y > /b.md\nits\nA\nB\necho x > /a.md", &["/b.md"]),
        ("x=$(cat <<$'\\x41\\x2e'\nit's\nA.\n); echo x > /a.md", &["/a.md"]),
        ("x=\"$(cat <<$'A\\x41B'\nit's\nAAB\n)\"; echo x > /a.md", &["/a.md"]),
        // A `local` that runs on every call is one whatever `||` has follow it.
        ("g() { local f || return; f=/b.md; }; f=/a.md; g; echo x > \"$f\"", &["/a.md"]),
        ("g() { local f=$(echo k) || return 1; f=/b.md; }; f=/a.md; g; echo x > \"$f\"", &["/a.md"]),
        ("g() { local f=/c.md || return; f=/b.md; }; f=/a.md; g; echo x > \"$f\"", &["/a.md"]),
        ("g() { local f || { : & wait; }; f=/b.md; }; f=/a.md; g; echo x > \"$f\"", &["/a.md"]),
        ("g() { local f; : || : & wait; f=/b.md; }; f=/a.md; g; echo x > \"$f\"", &["/a.md"]),
        // Before a subshell, a count or a lone redirect that `&` runs apart, too.
        ("g() { local f; ( : ) & f=/b.md; }; f=/a.md; g; echo x > \"$f\"", &["/a.md"]),
        ("g() { local f\n( : ) || ( : ) & f=/b.md; }; f=/a.md; g; echo x > \"$f\"", &["/a.md"]),
        ("g() { local f; ((1)) & f=/b.md; }; f=/a.md; g; echo x > \"$f\"", &["/a.md"]),
        ("g() { local f; >/dev/null & f=/b.md; }; f=/a.md; g; echo x > \"$f\"", &["/a.md"]),
        // And in an `else`, or after a function or an array.
        ("g() { if [ -n \"$1\" ]; then local a; else local f; : & f=/b.md; fi; }; f=/a.md; g; echo x > \"$f\"", &["/a.md"]),
        ("g() { local f; h() { :; } & f=/b.md; }; f=/a.md; g; echo x > \"$f\"", &["/a.md"]),
        ("g() { local f; a=(1) b=2 & f=/b.md; }; f=/a.md; g; echo x > \"$f\"", &["/a.md"]),
        // A function's body may stand on a line of its own, and what follows
        // it begins others, though the body is but a count.
        ("g() { local f; h()\n{ :; } & f=/b.md; }; f=/a.md; g; echo x > \"$f\"", &["/a.md"]),
        ("g() { local f; function h\n{ :; } & f=/b.md; }; f=/a.md; g; echo x > \"$f\"", &["/a.md"]),
        ("g() { local f; function h\n( : ) & f=/b.md; }; f=/a.md; g; echo x > \"$f\"", &["/a.md"]),
        ("g() { local f || h() ((1)); : & f=/b.md; }; f=/a.md; g; echo x > \"$f\"", &["/a.md"]),
        ("g() { local f || h()\n((1))\n: & f=/b.md; }; f=/a.md; g; echo x > \"$f\"", &["/a.md"]),
        // So does what follows a redirect alone after `||`.
        ("g() { local f || </dev/null\n: & f=/b.md; }; f=/a.md; g; echo x > \"$f\"", &["/a.md"]),
        ("g() { local f || <<EOF\nx\nEOF\n: & f=/b.md; }; f=/a.md; g; echo x > \"$f\"", &["/a.md"]),
        // A here-document's body is on the lines after its `|`, and what it is
        // piped to after those.
        ("cat <<EOF |\necho x > /a.md\nEOF\nsh", &["/a.md"]),
        ("cat <<EOF |\n\nEOF\n\ntee /a.md", &["/a.md"]),
        // The body is its own command's, whatever else stands on its line.
        ("sh <<EOF && :\necho y > /w.md\nEOF", &["/w.md"]),
        ("sh <<EOF || :\necho y > /w.md\nEOF", &["/w.md"]),
        ("sh <<EOF ||\necho y > /w.md\nEOF\n:", &["/w.md"]),
        ("sh <<EOF; :\necho y > /w.md\nEOF", &["/w.md"]),
        ("python3 - <<EOF | tail -5\nopen('/w.md', 'w')\nEOF", &["/w.md"]),
        ("sh <<A && : <<B; sh <<C\necho y > /a.md\nA\necho y > /b.md\nB\necho y > /c.md\nC", &["/a.md", "/c.md"]),
        // One that does not read it as its script passes it on down a pipe, and
        // so does what it stands in.
        ("cat <<EOF | sh\necho y > /w.md\nEOF", &["/w.md"]),
        ("cat <<EOF | tee /a.md | sh\necho y > /w.md\nEOF", &["/a.md", "/w.md"]),
        ("{ cat <<EOF; } | sh\necho y > /w.md\nEOF", &["/w.md"]),
        ("(cat <<EOF\necho y > /w.md\nEOF\n) | sh", &["/w.md"]),
        ("if :; then cat <<EOF; fi | sh\necho y > /w.md\nEOF", &["/w.md"]),
        ("cat <<EOF | { sh; }\necho y > /w.md\nEOF", &["/w.md"]),
        ("cat <<EOF | (cat) | sh\necho y > /w.md\nEOF", &["/w.md"]),
        // To one that reads no other, or none later.
        ("cat <<A | sh <<B\necho y > /a.md\nA\necho y > /b.md\nB", &["/b.md"]),
        ("sh </dev/null <<EOF\necho y > /w.md\nEOF", &["/w.md"]),
        // What a redirect opens on another stream is not what it reads, nor is
        // that stream's number a word of it; `<&0` changes nothing.
        ("cat <<EOF 3</dev/null | sh\necho y > /w.md\nEOF", &["/w.md"]),
        ("python3 - <<EOF 3</dev/null\nopen('/w.md', 'w')\nEOF", &["/w.md"]),
        ("sh <<EOF 3<<<x\necho y > /w.md\nEOF", &["/w.md"]),
        ("cat <<EOF | sh 3</dev/null\necho y > /w.md\nEOF", &["/w.md"]),
        ("sh 0<<EOF\necho y > /w.md\nEOF", &["/w.md"]),
        ("sh <<EOF <&0\necho y > /w.md\nEOF", &["/w.md"]),
        ("sh <<EOF <& 0; :\necho y > /w.md\nEOF", &["/w.md"]),
        ("cat <<EOF | sh <&0\necho y > /w.md\nEOF", &["/w.md"]),
        ("sh <<EOF 3<&0\necho y > /w.md\nEOF", &["/w.md"]),
        ("sh 3<<A <<EOF\necho y > /a.md\nA\necho y > /w.md\nEOF", &["/w.md"]),
        ("sh <<EOF 3<<A\necho y > /w.md\nEOF\necho y > /a.md\nA", &["/w.md"]),
        ("cat <<EOF | sh 3<<A\necho y > /w.md\nEOF\necho y > /a.md\nA", &["/w.md"]),
        // One opened to write too is made, and what is printed goes elsewhere.
        ("cat <<EOF 3<>/c.md | sh\necho y > /w.md\nEOF", &["/c.md", "/w.md"]),
        ("cat <<EOF 1<>/c.md | sh\necho y > /w.md\nEOF", &["/c.md"]),
        // One on a stream of a new number (`{fd}<`) is none it reads or prints to.
        ("cat <<EOF | { sh; } {fd}</dev/null\necho y > /w.md\nEOF", &["/w.md"]),
        ("sh <<EOF {fd}</dev/null\necho y > /w.md\nEOF", &["/w.md"]),
        ("cat <<EOF {fd}>/c.md | sh\necho y > /w.md\nEOF", &["/c.md", "/w.md"]),
        ("cat <<EOF {fd}<>/c.md | sh\necho y > /w.md\nEOF", &["/c.md", "/w.md"]),
        // A group or subshell reads what it is fed, by the first in it that
        // reads, unless its end tells it what to.
        ("cat <<EOF | (sh)\necho y > /w.md\nEOF", &["/w.md"]),
        ("cat <<EOF | {\necho y > /w.md\nEOF\nsh\n}", &["/w.md"]),
        ("cat <<EOF | {\necho y > /w.md\nEOF\ncat\n} | sh", &["/w.md"]),
        ("cat <<EOF | { echo a >/c.md; cat; } | sh\necho y > /w.md\nEOF", &["/c.md", "/w.md"]),
        ("cat <<EOF | { a=(x y); { if :; then sh; fi; }; }\necho y > /w.md\nEOF", &["/w.md"]),
        ("cat <<EOF | { { :; }; sh; }\necho y > /w.md\nEOF", &["/w.md"]),
        ("cat <<EOF | { case a in (a) sh;; esac; }\necho y > /w.md\nEOF", &["/w.md"]),
        ("cat <<EOF | { sh; } 3</dev/null\necho y > /w.md\nEOF", &["/w.md"]),
        ("cat <<EOF | { sh; } <&0\necho y > /w.md\nEOF", &["/w.md"]),
        ("{ sh; } <<EOF\necho y > /w.md\nEOF", &["/w.md"]),
        ("cat <<A | { sh; } <<B\necho y > /a.md\nA\necho y > /b.md\nB", &["/b.md"]),
        ("cat <<A | (cat <<B) | sh\necho y > /a.md\nA\necho y > /b.md\nB", &["/b.md"]),
        // What a `$(…)` or backquotes in a command's words read is printed by it,
        // or by what it stands in once it may have been set there.
        ("cat <<EOF | { x=$(cat); echo \"$x\"; } | sh\necho y > /w.md\nEOF", &["/w.md"]),
        ("{ x=$(cat); echo \"$x\"; } <<EOF | sh\necho y > /w.md\nEOF", &["/w.md"]),
        ("cat <<EOF | { export S=\"$(cat)\"; echo \"$S\"; } | sh\necho y > /w.md\nEOF", &["/w.md"]),
        ("for x in $(cat); do printf \"$x \"; done <<EOF | bash\necho y > /w.md\nEOF", &["/w.md"]),
        ("cat <<EOF | echo \"$(cat)\" | sh\necho y > /w.md\nEOF", &["/w.md"]),
        ("cat <<EOF | printf '%s\\n' \"$(cat)\" | sh\necho y > /w.md\nEOF", &["/w.md"]),
        ("cat <<EOF | echo \"`cat`\" | sh\necho y > /w.md\nEOF", &["/w.md"]),
        ("cat <<EOF | { { x=$(cat); echo \"$x\"; } | sh; }\necho y > /w.md\nEOF", &["/w.md"]),
        ("cat <<EOF | { { { x=$(cat); }; }; echo \"$x\"; } | sh\necho y > /w.md\nEOF", &["/w.md"]),
        ("cat <<EOF | (x=$(cat); echo \"$x\") | sh\necho y > /w.md\nEOF", &["/w.md"]),
        ("cat <<EOF | { { (x=$(cat); echo \"$x\"); } | sh; }\necho y > /w.md\nEOF", &["/w.md"]),
        ("cat <<EOF | { echo \"$(cat)\" | sh; }\necho y > /w.md\nEOF", &["/w.md"]),
        ("cat <<EOF | { echo \"$(echo a; cat)\"; } | sh\necho y > /w.md\nEOF", &["/w.md"]),
        ("cat <<EOF | { a=($(cat)); echo \"${a[@]}\"; } | sh\necho y > /w.md\nEOF", &["/w.md"]),
        ("cat <<EOF | { while read -r x; do echo \"$x\"; done < <(cat); } | sh\necho y > /w.md\nEOF", &["/w.md"]),
        ("cat <<EOF | { while read -r x; do echo \"$x\"; done < <(cat) | sh; }\necho y > /w.md\nEOF", &["/w.md"]),
        // But one that reads none of it leaves it to the next.
        ("cat <<EOF | { n=$(date); bash; }\necho y > /w.md\nEOF", &["/w.md"]),
        ("cat <<EOF | { n=`date`; bash; }\necho y > /w.md\nEOF", &["/w.md"]),
        ("cat <<EOF | { echo \"$(date)\" | cat; bash; }\necho y > /w.md\nEOF", &["/w.md"]),
        ("cat <<EOF | { echo \"$((1))\"; bash; }\necho y > /w.md\nEOF", &["/w.md"]),
        // An array given to a command takes neither its here-document nor its pipe.
        ("a=(x y) sh <<EOF\necho y > /w.md\nEOF", &["/w.md"]),
        ("args=(-x) bash <<EOF\necho y > /w.md\nEOF", &["/w.md"]),
        ("a=(x y) b=(z) c=1 sh <<EOF\necho y > /w.md\nEOF", &["/w.md"]),
        ("cat <<EOF | a=(x y) sh\necho y > /w.md\nEOF", &["/w.md"]),
        ("{ a=(x y); sh; } <<EOF\necho y > /w.md\nEOF", &["/w.md"]),
        ("a=(x y) python3 - <<EOF\nopen('/w.md','w')\nEOF", &["/w.md"]),
        // Nothing in a `${…}` is a redirect, nor ends a word or a command: a
        // script that is one is not read, and what follows it is.
        ("echo ${y:-\"}\" > /a.md} > /b.md", &["/b.md"]),
        ("echo ${y:-'}'} > /a.md", &["/a.md"]),
        ("echo ${y:-it\\'s} > /a.md", &["/a.md"]),
        ("echo ${y:-${z:-a; b}\n} > /a.md", &["/a.md"]),
        ("y=; bash -c \"${y:-echo x > /a.md}; echo y > /b.md\"", &["/b.md"]),
        // Nor does a `}` in backquotes in it end it.
        ("y=1; echo ${y:-`echo } > /a.md `} > /b.md", &["/b.md"]),
        ("y=1; bash -c \"${y:-`echo } > /a.md `}; echo y > /b.md\"", &["/b.md"]),
        ("echo ${y:-`echo \\`echo }\\``} > /b.md", &["/b.md"]),
        // A function's definition writes nothing; what follows it does.
        ("h() ((1)) >/c.md; echo x > /a.md", &["/a.md"]),
        ("h() ((1)); ((1)) >/c.md", &["/c.md"]),
        ("h() >/c.md\necho x > /a.md", &["/a.md"]),
        // One of a redirect alone ends with its command: what opens after a
        // `;` or on the next line is no body of its.
        ("f=/a.md; h() >/c.md; ( echo x > \"$f\" )", &["/a.md"]),
        ("f=/a.md; h() </dev/null\n( echo x > \"$f\" )", &["/a.md"]),
        ("f=/a.md; h() </dev/null; { f=/b.md; }; echo x > \"$f\"", &["/b.md"]),
        ("h() >/c.md; ((1)) >/a.md", &["/a.md"]),
        // What stands before a `$(…)` whose here-document never ends is read.
        ("echo y > /b.md\nx=\"$(cat <<E\n'\n)\"; echo x > /a.md", &["/b.md"]),
    ];
    for (command, want) in cases {
        assert_eq!(exec_written_paths(command), want.iter().map(|path| (*path).to_owned()).collect::<Vec<_>>(), "{command}");
    }
    for read in [
        "cat /docs/a.md",
        "head -n 5 /docs/a.md",
        "tail -f /var/log/x.log",
        "grep -rn needle /docs",
        "rg needle",
        "ls -la /docs",
        "stat /docs/a.md",
        "wc -l /docs/a.md",
        "git status",
        "git diff HEAD~1 -- docs/a.md",
        "jq . /docs/a.json",
        "sed -n 's/a/b/p' /docs/a.md",
        "perl -ne 'print if /x/' /docs/a.md",
        "perl -Mstrict -e 'print 1' /docs/a.md",
        "python3 -c \"print(open('/tmp/a.json').read())\"",
        "python3 -c \"import json; print(json.dumps(json.load(open('/a.json'))))\"",
        "python3 -c \"import sys; sys.stdout.write(open('/a.json').read())\"",
        "python3 -m json.tool /docs/a.json",
        "node -e \"console.log(require('fs').readFileSync('/docs/a.md', 'utf8'))\"",
        "cargo test 2>&1 | tail -5",
        "echo '> /docs/quoted.md'",
        "[[ a > b ]] && echo same",
        "if [[ \"$x\" < \"$y\" ]]; then echo less; fi",
        "echo x > \"$OUT\"",
        "echo x > $(mktemp)",
        "echo x > `mktemp`",
        "for f in *.md; do echo $f; done > /dev/null",
        "sed -i 's/a/b/' *.md",
        "tee \"$f\" < in",
        // A variable whose value the command does not plainly say.
        "f=/a.md sed -i s/a/b/ $f",
        "f=$(mktemp); echo x > $f",
        "f=`mktemp`; echo x > $f",
        "f=$1; echo x > $f",
        "f=/a.md; echo x > '$f'",
        "f=/a.md; echo x > \\$f",
        "f=/a.md; echo x > ${f%.md}.txt",
        "f='/a b.md'; echo x | tee $f",
        "f=~/a.md; echo x > $f",
        "D=; echo x > $D/a.md",
        "a=(/x /y); echo x > $a/z.md",
        "f=/a.md; f+=.bak; echo x > $f",
        "f=/a.md; read -r f; echo x > $f",
        "f=/a.md; unset f; echo x > $f",
        "f=/a.md; . ./env.sh; echo x > $f",
        "f=/a.md; for f in x y; do echo x > $f; done",
        "f=/a.md | true; echo x > $f",
        "(f=/a.md); echo x > $f",
        "if true; then f=/a.md; else f=/b.md; fi; echo x > $f",
        "f=/a.md; test -e $f || f=/b.md; echo x > $f",
        "case $x in a) f=/a.md;; b) f=/b.md;; esac; echo x > $f",
        "f=/a.md; [ -f \"$f\" ] || { echo \"no a\"; f=/b.md; }; sed -i s/a/z/ \"$f\"",
        "f=/a.md; false && { echo skip; f=/b.md; }; echo x > $f",
        "f=/a.md; false &&\n f=/b.md; echo x > $f",
        "{ echo hi; f=/b.md; } | cat; echo x > $f",
        "f=/a.md; g() { f=/b.md; }; echo x > $f",
        "g() { f=/b.md; }; f=/a.md; g; echo x > $f",
        "g() { eval \"$1\"; }; f=/a.md; g f=/b.md; echo x > $f",
        "f=/a.md; g() { echo x > $f; }; f=/b.md; g",
        "helper() { local f=/b.md; }; echo x > $f",
        "f=/a.md; g() { local f; echo x > $f; }; g",
        "(case \"$m\" in a) echo ok ;; esac; f=/a.md); echo x > \"$f\"",
        "declare -n f=other; echo x > \"$f\"",
        "f=/a.md; declare -n r=f; r=/b.md; echo x > $f",
        "declare -l f=/Docs/A.md; echo x > \"$f\"",
        "typeset -u f; f=/a.md; echo x > \"$f\"",
        "declare -i n=1+1; echo x > /$n.md",
        "env export f=/a.md; echo x > $f",
        "n=1; let n=n+1; echo x > /$n.md",
        "n=1; let f=1 n++; echo x > /$n.md",
        "n=1; ((n++)); echo x > /$n.md",
        "n=1; echo $((n+=1)); echo x > /$n.md",
        "read -r f; if [ -d /x ]; then f=/a.md; fi; echo x > $f",
        "echo hi | f=/b.md; echo x > $f",
        "f=/a.md; echo hi | f=/b.md; echo x > $f",
        "echo hi | while read -r l; do f=/b.md; done; echo x > $f",
        "f=/a.md; bash -c \"g=/b.md; echo x > $g\"",
        // What a `< <(…)` ends with still ends the command before it.
        "f=/a.md; while read -r l; do f=\"/b/$l\"; done < <(ls); echo x > \"$f\"",
        "f=/a.md; while read -r l; do f=\"/b/$l\"; done < <(ls)\necho x > \"$f\"",
        "f=/a.md; read -r f < <(cmd); echo x > \"$f\"",
        // Quotes within a `$(…)` in others hide no variable set again.
        "out=/docs/a.md; [ -e /docs ] && out=\"$(dirname \"$out\")/$(date \"+%Y b\").md\"; echo x > \"$out\"",
        "out=/docs/a.md; out=\"$(echo \"$(echo \")\")\" \"b c\").md\"; echo x > \"$out\"",
        // A function another calls sets what that one set.
        "h() { f=/b.md; }; g() { f=/a.md; h; echo x > \"$f\"; }; g",
        "h() { f=/b.md; }; g() { local f=/a.md; h; echo x > \"$f\"; }; g",
        "h() { eval \"$1\"; }; g() { f=/a.md; h f=/b.md; echo x > \"$f\"; }; g",
        "h() { f=/b.md; }; g() { k() { f=/a.md; h; echo x > \"$f\"; }; k; }; g",
        // Nor one made by a function with a variable of its own by that name.
        "g() { local f=/a.md; h() { f=/b.md; }; echo x > \"$f\"; }; f=/x.md; g; h; echo y > \"$f\"",
        "g() { local f=/a.md; declare -gl f; }; f=/A.md; g; echo x > \"$f\"",
        "g() { local f=/a.md; declare -g f=/b.md; echo x > \"$f\"; }; f=/x.md; g; echo y > \"$f\"",
        // Nor one where a variable may not be the function's own: made on some
        // runs only, or in what a pipe or `&` runs apart.
        "g() { [ -n \"$1\" ] && local f; f=/b.md; }; f=/a.md; g; echo x > \"$f\"",
        "g() { [ -z \"$1\" ] || local f=/c.md; f=/b.md; }; f=/a.md; g; echo x > \"$f\"",
        "g() { [ -n \"$1\" ] && { local f; }; f=/b.md; }; f=/a.md; g; echo x > \"$f\"",
        "g() { if [ -n \"$1\" ]; then local f; fi; f=/b.md; }; f=/a.md; g; echo x > \"$f\"",
        "g() { if [ -n \"$1\" ]; then local f; else f=/b.md; fi; }; f=/a.md; g; echo x > \"$f\"",
        "g() { if [ -n \"$1\" ]; then local f; elif true; then f=/b.md; fi; }; f=/a.md; g; echo x > \"$f\"",
        "g() { while [ -n \"$1\" ]; do local f; shift; done; f=/b.md; }; f=/a.md; g; echo x > \"$f\"",
        "g() { case \"$1\" in x) local f ;; *) f=/b.md ;; esac; }; f=/a.md; g; echo x > \"$f\"",
        "g() { case \"$1\" in x) local f ;; esac; f=/b.md; }; f=/a.md; g; echo x > \"$f\"",
        "g() { [ -n \"$1\" ] && declare f; f=/b.md; }; f=/a.md; g; echo x > \"$f\"",
        "g() { local f | cat; f=/b.md; }; f=/a.md; g; echo x > \"$f\"",
        "g() { local f & f=/b.md; }; f=/a.md; g; echo x > \"$f\"",
        "g() { { local f; } | cat; f=/b.md; }; f=/a.md; g; echo x > \"$f\"",
        "g() { { local f; } & f=/b.md; }; f=/a.md; g; echo x > \"$f\"",
        "g() { echo hi | { local f; cat; }; f=/b.md; }; f=/a.md; g; echo x > \"$f\"",
        "g() { ( local f ); f=/b.md; }; f=/a.md; g; echo x > \"$f\"",
        "g() { [ -n \"$1\" ] && local f=/c.md; echo x > \"$f\"; }; f=/a.md; g",
        // Nor one made in a list that `&` runs apart, all of it.
        "g() { local f || : & f=/b.md; }; f=/a.md; g; echo x > \"$f\"",
        "g() { local f && : & f=/b.md; }; f=/a.md; g; echo x > \"$f\"",
        "g() { { local f; } || : & f=/b.md; }; f=/a.md; g; echo x > \"$f\"",
        "g() { local f || ( : ) & f=/b.md; }; f=/a.md; g; echo x > \"$f\"",
        // In an `else`, an `elif` or a later arm of a `case` too, and where a
        // function or an array is made in it.
        "g() { if [ -n \"$1\" ]; then local a; else local f || : & f=/b.md; fi; }; f=/a.md; g; echo x > \"$f\"",
        "g() { if [ -n \"$1\" ]; then local a; elif local f || : & f=/b.md; then :; fi; }; f=/a.md; g; echo x > \"$f\"",
        "g() { case x in y) local a ;; x) local f || : & f=/b.md ;; esac; }; f=/a.md; g; echo x > \"$f\"",
        "g() { local f || h() { :; } & f=/b.md; }; f=/a.md; g; echo x > \"$f\"",
        "g() { local f || h()\n{ :; } & f=/b.md; }; f=/a.md; g; echo x > \"$f\"",
        "g() { local f || a=(1) b=2 & f=/b.md; }; f=/a.md; g; echo x > \"$f\"",
        "g() { local f || function h\n{ :; } & f=/b.md; }; f=/a.md; g; echo x > \"$f\"",
        "g() { local f || function h\n( : ) & f=/b.md; }; f=/a.md; g; echo x > \"$f\"",
        "g() { local f || function h\n((1)) & f=/b.md; }; f=/a.md; g; echo x > \"$f\"",
        "g() { local f || function h\nif :; then :; fi & f=/b.md; }; f=/a.md; g; echo x > \"$f\"",
        // Nor is a here-document fed to what comes after its command: not past a
        // function whose body is a count, nor past a `||` it stands after.
        "h() ((1)) <<EOF\necho y > /wrong.md\nEOF\nsh </dev/null",
        "h()\n((1)) <<EOF\necho y > /wrong.md\nEOF\nsh </dev/null",
        ": || <<EOF\necho y > /wrong.md\nEOF\nsh </dev/null",
        ": && <<EOF\necho y > /wrong.md\nEOF\nsh </dev/null",
        ": | <<EOF\necho y > /wrong.md\nEOF\nsh </dev/null",
        // And a command on the line after its body is still what `&&` joins.
        "f=/a.md; false <<EOF &&\nx\nEOF\nf=/b.md; echo x > \"$f\"",
        "cat <<EOF ||\necho y > /w.md\nEOF\nsh </dev/null",
        "cat <<EOF &&\necho y > /w.md\nEOF\nsh",
        "cat <<EOF; sh\necho y > /w.md\nEOF",
        "cat <<EOF && : | sh\necho y > /w.md\nEOF",
        "{ cat <<EOF; }; sh\necho y > /w.md\nEOF",
        // Nor to one that reads a file instead, nor past where its output goes
        // to one; zsh alone reads, and writes, both.
        "cat <<EOF | sh </dev/null\necho y > /w.md\nEOF",
        "sh <<EOF </dev/null\necho y > /w.md\nEOF",
        "cat <<EOF >/dev/null | sh\necho y > /w.md\nEOF",
        // Nor one that a stream it does not read is given.
        "sh 3<<EOF\necho y > /w.md\nEOF",
        "sh <<EOF 0</dev/null\necho y > /w.md\nEOF",
        "sh <<EOF <&-\necho y > /w.md\nEOF",
        "sh <<EOF <>/dev/null\necho y > /w.md\nEOF",
        "sh <<EOF </dev/null <&0\necho y > /w.md\nEOF",
        // Nor past a function's definition, a count or what reads nothing, in
        // a pipe.
        "h() ((1)) <<E | { sh; }\necho y > /w.md\nE",
        "cat <<EOF | h() ((1)) | sh\necho y > /w.md\nEOF",
        "cat <<EOF | ((1)) | sh\necho y > /w.md\nEOF",
        "cat <<EOF | : | sh\necho y > /w.md\nEOF",
        // What follows a `|` is on its line or the next, not after a `;`.
        "cat <<EOF | ; echo hi | sh\necho y > /w.md\nEOF",
        // Nor to a group that reads a file instead, nor past one in which each
        // command does, nor to what a pipe in it feeds.
        "cat <<EOF | { sh; } </dev/null\necho y > /w.md\nEOF",
        "cat <<EOF | ( sh ) </dev/null\necho y > /w.md\nEOF",
        "cat <<EOF | if :; then sh; fi </dev/null\necho y > /w.md\nEOF",
        "cat <<EOF | { { sh; } </dev/null; }\necho y > /w.md\nEOF",
        "cat <<EOF | { { sh; } } </dev/null\necho y > /w.md\nEOF",
        "cat <<EOF | { cat; } </dev/null | sh\necho y > /w.md\nEOF",
        "cat <<EOF | {\necho y > /w.md\nEOF\nsh </dev/null\n} | sh",
        "cat <<EOF | { echo hi | (sh); }\necho y > /w.md\nEOF",
        // Nor to where what it prints is not: a file opened to read and write,
        // or one a `$(…)` that read it is printed to, or a variable set apart.
        "cat 1<>/dev/null <<EOF | bash\necho y > /w.md\nEOF",
        "{ cat; } <<EOF 1<>/dev/null | sh\necho y > /w.md\nEOF",
        "cat <<EOF | { echo \"$(cat)\" >/dev/null; } | sh\necho y > /w.md\nEOF",
        "cat <<EOF | { { x=$(cat); echo \"$x\"; } >/dev/null; } | sh\necho y > /w.md\nEOF",
        "cat <<EOF | x=$(cat) | sh\necho y > /w.md\nEOF",
        "cat <<EOF | { x=$(cat) | cat; } | sh\necho y > /w.md\nEOF",
        "cat <<EOF | { echo \"$(date +%s) $((1))\"; } | sh\necho y > /w.md\nEOF",
        "echo \"$(cat)\" <<EOF | sh\necho y > /w.md\nEOF",
        "cat <<EOF | a=(x y) | sh\necho y > /w.md\nEOF",
        // With no delimiter at all no shell reads on.
        "cat <<; echo x > /a.md",
        "x=\"$(cat <<)\"; echo x > /a.md",
        // Nor does a function's redirect write where it is made: one of a count
        // is not told even where it is called, and zsh alone has one stand
        // before the body, which is still the function's.
        "h() ((1)) >/c.md",
        "h()\n((1)) >>/c.md",
        "function h ((1)) >/c.md",
        "h() ((1)) >/c.md; h",
        "f=/a.md; h() </dev/null ( echo x > \"$f\" ); f=/b.md; h",
        "f=/a.md; function h </dev/null ( echo x > \"$f\" ); f=/b.md; h",
        "f=/a.md; h() <<E ( echo x > \"$f\" ); f=/b.md; h\nx\nE",
        "f=/a.md; h() &>/dev/null ( echo x > \"$f\" ); f=/b.md; h",
        "h() >/c.md ( echo x )",
        // Nor what a `${…}` holds: its text outside quotes, and as a script, a
        // command only where the shell takes it, which is not told.
        "echo ${y:-x > /a.md}",
        "echo ${y:-x; echo y > /a.md}",
        "y=; bash -c \"${y:-echo x > /a.md}\"",
        "bash -c '${y:-echo x > /a.md}'",
        "sh <<EOF\n${y:-echo x > /a.md}\nEOF",
        "g() { : && local f || : & f=/b.md; }; f=/a.md; g; echo x > \"$f\"",
        "g() { [ -z \"$1\" ] || local f || return; f=/b.md; }; f=/a.md; g; echo x > \"$f\"",
        "g() { echo hi | local f || return; f=/b.md; }; f=/a.md; g; echo x > \"$f\"",
        // Nor one `-g` sets where the function may have its own by that name, in a
        // subshell of it too: bash leaves that one, zsh sets it.
        "g() { [ -n \"$1\" ] && local f; declare -g f=/b.md; echo x > \"$f\"; }; g 1",
        "g() { local f=/a.md; ( declare -g f=/b.md; echo x > \"$f\" ); }; g",
        "g() { ( local f=/a.md; declare -g f=/b.md; echo x > \"$f\" ); }; g",
        "g() { local f=/a.md; ( ( typeset -g f=/b.md; echo x > \"$f\" ) ); }; g",
        "g() { local f=/a.md; local -g f=/b.md; echo x > \"$f\"; }; f=/c.md; g; echo x > \"$f\"",
        // Nor one `local -g` sets, in a function with none of its own or outside
        // one: zsh refuses it, and bash does outside.
        "f=/a.md; local -g f=/b.md; echo x > \"$f\"",
        "g() { local -g f=/b.md; echo x > \"$f\"; }; f=/a.md; g; echo y > \"$f\"",
        // Nor what follows a delimiter that bash and zsh read unlike.
        "f=/a.md\nx=$(cat <<$'A\\-B'\nA\\-B\n)\nf=/b.md\ncat <<EOF\nA-B\n)\nEOF\necho x > \"$f\"",
        // Outside a `$(…)` too, and in one within quotes.
        "f=/a.md\ncat <<$'A\\-B'\nA\\-B\nf=/b.md\ncat <<EOF\nA-B\nf=/c.md\nEOF\necho x > \"$f\"",
        "f=/a.md\nx=\"$(cat <<$'A\\-B'\nit's\nA\\-B\n)\"\nf=/b.md\ncat <<EOF\nA-B\n)\"\nEOF\necho x > \"$f\"",
        "cat <<$'A\\x80'\nit's\nA\necho x > /a.md",
        "cat <<$'A\necho x > /a.md",
        // A `'` in a pattern quotes, in the word of another `${…}` too, and a
        // here-document that never ends leaves nothing after it.
        "x=\"$(echo \"${y:-${z%'}}\" \"c d\")\"; echo x > /a.md",
        "x=$(cat <<$'A'\nit's\n$A\n); echo x > /a.md",
        "x=$(cat <<A\\\nB\nit's\nA\n); echo x > /a.md",
        "x=\"$(cat <<$'A\\nB'\nit's\nA\nB\n)\"\necho x > /a.md",
        "x=\"$(cat <<'A\nB'\nits\nA\nB\n)\"\necho x > /a.md",
        "x=\"$(cat <<'A B'\nit's\nA\n)\"\necho x > /a.md",
        "x=\"$(cat <<'A B'\n)\"; echo x > /a.md",
        "x=\"$(cat <<-E\nx)\"; echo x > /a.md",
        // Nor one a pipe's last command makes, which zsh runs in this shell.
        "echo hi | { h() { f=/b.md; }; }; f=/a.md; h; echo x > \"$f\"",
        "echo hi | { declare -l f; }; f=/A.md; echo x > \"$f\"",
        // What follows a `<(…)` is the same command's, and it names no file.
        "f=/a.md; while < <(cmd) read -r f; do :; done; echo x > \"$f\"",
        "f=/a.md; read -r n < <(cmd) f; echo x > \"$f\"",
        "f=/a.md; unset < <(cmd) f; echo x > \"$f\"",
        "f=/a.md; f=<(cmd); echo x > \"$f\"",
        // Subshells in others leave a later `$(…)` read; so do `$'…'` and
        // `${…}` within one.
        "out=/a.md; (((((echo aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa); echo 2); echo 3); echo 4); echo 5); out=\"$(date \"+%Y b\")\"; echo x > \"$out\"",
        "out=/a.md; out=\"$(printf $'\\'' \"a b\")\"; echo x > \"$out\"",
        "out=/a.md; out=\"$(echo ${x:- #} \"a b\")\"; echo x > \"$out\"",
        "out=/a.md; out=\"$(echo ${x:-)} \"a b\")\"; echo x > \"$out\"",
        "node -e \"const fs = require('fs'); const s = fs.readFileSync('src/a.ts', 'utf8'); fs.writeFileSync(process.argv[1], s)\" out.ts",
        "python3 - <<'EOF'\nimport json, os\nbase = 'out'\ncfg = json.load(open(\"config/settings.json\"))\nwith open(os.path.join(base, \"report.json\"), \"w\") as f:\n    json.dump(cfg, f)\nEOF",
        "python3 -c \"from pathlib import Path; t = Path('/docs/in.md').read_text(); print(t); open(os.environ['OUT'], 'w').write(t)\"",
        "",
    ] {
        assert!(exec_written_paths(read).is_empty(), "{read}: {:?}", exec_written_paths(read));
    }
    // With as many variables as are kept, one more that cannot be told
    // leaves none that can.
    let vars = (0..64).map(|n| format!("v{n}=1; ")).collect::<String>();
    for read in ["h() { f=/b.md; }; g() { f=/a.md; h; echo x > \"$f\"; }; g", "declare -l f; g() { f=/A.md; echo x > \"$f\"; }; g"] {
        let read = format!("{vars}{read}");
        assert!(exec_written_paths(&read).is_empty(), "{read}: {:?}", exec_written_paths(&read));
    }
    // What is printed past the 64 groups whose output is followed goes
    // nowhere, not past those between to the last of them.
    for (deep, want) in [(63, &["/w.md"][..]), (64, &[]), (70, &[])] {
        let (open, close) = ("{ ".repeat(deep), "}; ".repeat(deep - 1));
        let fed = format!("{open}{{ cat <<EOF; }}; {close}}} | sh\necho y > /w.md\nEOF");
        assert_eq!(exec_written_paths(&fed), want, "{deep}");
        let filed = format!("{open}{{ {{ cat <<EOF; }}; }} >/dev/null; {close}}} | sh\necho y > /w.md\nEOF");
        assert!(exec_written_paths(&filed).is_empty(), "{deep}: {:?}", exec_written_paths(&filed));
    }
}

/// The CPU time this thread has used: what a read costs, whoever else runs.
/// A read is the calling thread's work alone, so on a machine with more to
/// run than CPUs the wall clock also counts the time it stood waiting for
/// one, which says nothing of the reader. The wall clock where the system
/// gives no thread's CPU time.
fn reading_clock() -> Duration {
    #[cfg(unix)]
    {
        let mut used = libc::timespec { tv_sec: 0, tv_nsec: 0 };
        // SAFETY: `used` is a timespec of ours, written before it returns.
        if unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut used) } == 0 {
            return Duration::new(used.tv_sec as u64, used.tv_nsec as u32);
        }
    }
    static BEGAN: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    BEGAN.get_or_init(std::time::Instant::now).elapsed()
}

/// `command` (`cd …`, `cp …`) with `ls` for its first word: as long, and
/// read word for word alike, but it enters and copies into no folder, so
/// there is none to hold. What a pathological one is timed beside.
fn naming_no_folder(command: &str) -> String {
    assert!(command.starts_with("cd ") || command.starts_with("cp "));
    format!("ls{}", &command[2..])
}

/// The most any one read may take, whatever its plain one took: a reader
/// slow for every command (its lexer going back over what it has read)
/// slows both alike, and no ratio tells. Loose, so that load alone never
/// reaches it: 34 ms is the most a sound read took on a loaded machine,
/// and 389 ms the least that one such a lexer slowed took.
const READ_MOST: Duration = Duration::from_millis(250);

/// What `command` gives, its reads timed against those of `plain`, in turn,
/// by [`reading_clock`]: never past what `most` allows for the time `plain`
/// took, nor past [`READ_MOST`]. No close fixed time holds on every machine
/// and build: a loaded one slows both reads alike.
///
/// The best of five rounds each, as `transcripts`' `shapes_timed` takes
/// them; where the machine slowed all five of one read, rounds are added,
/// up to `MOST_ROUNDS`, until the best of each keep the bound. Load only
/// ever adds to a round, so a reader clearly slow by itself stays over the
/// bound in all of them.
#[track_caller]
fn read_beside(command: &str, plain: &str, most: impl Fn(Duration) -> Duration) -> Vec<String> {
    const ROUNDS: usize = 5;
    const MOST_ROUNDS: usize = 25;
    let most = |beside| most(beside).min(READ_MOST);
    let (mut took, mut beside, mut paths) = (Duration::MAX, Duration::MAX, Vec::new());
    let mut rounds = 0;
    while rounds < ROUNDS || (rounds < MOST_ROUNDS && took > most(beside)) {
        rounds += 1;
        let began = reading_clock();
        exec_written_paths(plain);
        beside = beside.min(reading_clock() - began);
        let began = reading_clock();
        paths = exec_written_paths(command);
        took = took.min(reading_clock() - began);
    }
    let said = format!("{} bytes read in {took:?} of CPU, {} plain ones in {beside:?}, the best of {rounds} rounds", command.len(), plain.len());
    eprintln!("{said}");
    assert!(took <= most(beside), "too slow: {said}");
    paths
}

/// The most a command that names a long folder may take beside
/// [`naming_no_folder`]: up to 7.3 times as long seen, for the 64 paths
/// it may give; with the folder held per subshell or per source, over 60 times.
fn within_reason(plain: Duration) -> Duration {
    plain * 12
}

/// The same, of a folder within the longest path entered by many subshells:
/// 1.2 times at most seen. A copy of so short a folder per subshell costs
/// little more than reading the subshell does (2 to 10 times in all, by the
/// machine), so the bound is close; such a copy also needs the subshell cap
/// gone, which the path the command gives tells whatever the time.
fn hardly_more(plain: Duration) -> Duration {
    plain * 8 / 5
}

/// Review 1 P1-1: a command or inline script far past what is read is
/// passed over at once, and one just within it full of unclosed calls is
/// read in linear time: a node's reader is never held up by what a thread
/// ran.
#[test]
fn a_pathological_command_is_read_quickly() {
    let huge = format!("python3 - <<'EOF'\n{}\nEOF", "open(".repeat(53_000));
    assert!(huge.len() > 256 * 1024);
    // Not read at all: a small part of the time its first 64 KiB take.
    assert!(read_beside(&huge, &huge[..EXEC_COMMAND_MOST], |plain| plain / 10).is_empty());

    // Just within the cap: unclosed calls, write markers and all.
    let within = format!("python3 - <<'EOF'\nopen('/docs/w.md', 'w').write('x')\n{}\nEOF", "open(".repeat(12_000));
    assert!(within.len() < 64 * 1024);
    let began = reading_clock();
    assert_eq!(exec_written_paths(&within), vec!["/docs/w.md".to_owned()]);
    let quoted = format!("python3 -c \"{}\"", "open('a', 'w')\\n".repeat(4_000));
    exec_written_paths(&quoted);
    let nested = format!("echo x > /docs/n.md; {}", "$(".repeat(20_000));
    assert_eq!(exec_written_paths(&nested), vec!["/docs/n.md".to_owned()]);
    let writes = format!("python3 -c \"{}\"", ").write_text(".repeat(5_000));
    assert!(exec_written_paths(&writes).is_empty());
    // Variables: a long value named over and over, one the shell would
    // split too, one doubled from the last, and one set in each of many
    // subshells beside many others.
    let long = format!("f=/{}; echo {}> /docs/v.md", "a".repeat(4_000), "$f".repeat(29_000));
    exec_written_paths(&long);
    let spaced = format!("f='/{} '; echo {}> /docs/v.md", "a".repeat(4_000), "$f".repeat(29_000));
    assert_eq!(exec_written_paths(&spaced), vec!["/docs/v.md".to_owned()]);
    let doubled = format!("a=/x; {}echo x > /docs/v.md", "a=$a$a; ".repeat(7_000));
    assert_eq!(exec_written_paths(&doubled), vec!["/docs/v.md".to_owned()]);
    let set = format!("v=/x; {}{}echo x > /docs/v.md", (0..64).map(|n| format!("v{n}{}=/x; ", "n".repeat(400))).collect::<String>(), "(v=1);".repeat(5_000));
    assert_eq!(exec_written_paths(&set), vec!["/docs/v.md".to_owned()]);
    // What opens and never closes: arithmetic, groups, functions each
    // setting a variable, and groups a pipe feeds beside many variables.
    let vars = (0..64).map(|n| format!("v{n}=/x; ")).collect::<String>();
    for open in ["((".repeat(32_000), "{ v1=1; ".repeat(8_000), "g() { a=1; ".repeat(5_800), "case a in a) ".repeat(4_900), "{ eval;".repeat(9_000), format!("{vars}{}", "|{ v1=1; };".repeat(5_000)), format!("{vars}{}", "g() { v1=1; }; ".repeat(4_000))] {
        assert!(open.len() < 64 * 1024, "{}", open.len());
        assert!(exec_written_paths(&open).is_empty());
    }
    let took = reading_clock() - began;
    assert!(took < Duration::from_secs(2), "{took:?}");

    // `$(…)` in double quotes, closed or never, with all that may stand in
    // one, and functions and subshells beside many variables that none of
    // them can tell: each read in a time of its own, going over no more the
    // more there are.
    let fill = |before: &str, unit: &str, after: &str| format!("{before}{}{after}", unit.repeat((EXEC_COMMAND_MOST - before.len() - after.len()) / unit.len()));
    let never = (0..63).map(|n| format!("v{n}() {{ n{n}=1; }}; ")).collect::<String>();
    for command in [
        fill("", "\"$(", ""),
        fill("\"", "$(", ""),
        fill("", "\"$(a \"b c\")\"", ""),
        fill("\"", "$(a \"b\")", "\""),
        fill("\"$(", "$(a \"b\")", ""),
        fill("\"", "$(cat <<E\nit's\nE\n)", "\""),
        fill("", "\"$(cat <<E\n", ""),
        format!("\"$(cat {}\n{})\"", "<<E ".repeat(10_000), "x\n".repeat(10_000)),
        fill("", "\"$(a #b\n", ""),
        fill("", "\"$((<<E\n", ""),
        fill("", "< <(a);", ""),
        fill("", "> >(", ""),
        fill(&never, "g() { a=1; }; ", ""),
        fill(&never, "g() { ", ""),
        fill(&never, "(", ""),
        fill(&never, "(a=1);", ""),
        fill("", "${", ""),
        fill("", "\"${x:-", ""),
        fill("", "$(${x:-", ""),
        fill("", "\"$($'\\''", ""),
        fill("", "$(c <<\"E F\" ", ""),
        fill("", "$(c <<\"", ""),
        format!("{}\n{}", "$(c <<E ".repeat(3_700), "E)\n".repeat(10_000)),
        fill("", "<(a) ", ""),
        fill("", "<(", ""),
        format!("{}a{}", "(".repeat(32_000), ")".repeat(32_000)),
        fill("", "((a);b);", ""),
        fill(&never, "a | { declare -l b; }; ", ""),
        fill(&never, "g() { local a; h() { a=1; }; }; ", ""),
        fill(&format!("{never}g() {{ local a; "), "declare -g a=1; ", ""),
        // A variable a function may have of its own, by every way it may.
        fill(&format!("{never}g() {{ "), "[ x ] && local a; ", ""),
        fill(&never, "g() { [ x ] && local a; a=1; }; ", ""),
        fill(&format!("{vars}g() {{ "), "[ x ] && local v1 v2 v3 v4 v5; ", ""),
        fill(&format!("{vars}g() {{ "), "if a; then local v1; else local v2; fi; ", ""),
        fill(&format!("{vars}g() {{ case x in "), "a) local b;; ", ""),
        fill("g() { ", "if a; then local b; ", ""),
        fill("g() { if a; then ", "local a; else ", ""),
        fill(&format!("{never}g() {{ "), "( local a; ", ""),
        fill(&format!("{never}g() {{ local a; "), "( declare -g a=1 ); ", ""),
        fill(&format!("{vars}g() {{ "), "{ local a; } & ", ""),
        format!("g() {{ if a; then local {}; fi; a=1; }}", (0..9_000).map(|n| format!("v{n}")).collect::<Vec<_>>().join(" ")),
        // `${…}` in others, and indexes never closed, or closed far on.
        fill("\"$(", "${y:-", ""),
        fill("\"$(", "${@:-it's}", ""),
        fill("\"", "${a[", ""),
        fill("\"$(", "${a[${b[", ""),
        fill("\"$(", "${a[${b[0]}]:-", ""),
        fill("\"$(", "${a['", ""),
        fill("\"$(", "${a[\"", ""),
        fill("\"$(", "${a['0']:-", ""),
        fill("\"$(", "${a['0'", ""),
        fill("\"$(echo \"", "${a[$(b)]:-", ""),
        fill("\"$(echo \"", "${a[\"${b}\"]:-", ""),
        fill("\"$(echo \"${a[", "$(", ""),
        fill("\"$(", "${a::-", ""),
        format!("\"$({}{}", "${a[".repeat(12_000), "]".repeat(12_000)),
        // Here-documents that end with their `$(…)`, and delimiters that
        // never do.
        fill("", "$(cat <<A $(cat <<B)", ""),
        fill("$(", "$(cat <<A $(cat <<B)\nA\n", ""),
        fill("", "$(c <<$'", ""),
        fill("$(c <<$'", "\\'", ""),
        fill("", "$(c <<A\\\n", ""),
        fill("$(c <<", "\\\n ", ""),
        fill("", "cat <<$'\\x41' ", ""),
        fill("", "cat <<$'", ""),
        fill("", "\"$(c <<$'\\-' ", ""),
        fill("", "\"$(c <<$'A\\nB')\"\n", ""),
        // Quotes in a `${…}` of others, closed or never, and indexes in many
        // a `$(…)` of its own.
        fill("", "\"${x:-\"", ""),
        fill("\"", "${x:-\"a\"", ""),
        fill("", "\"${x:-\"it's\"}\" ", ""),
        fill("", "\"${a[`}\" ", ""),
        fill("", "\"$(\"${a[`}\")\" ", ""),
        fill("\"", "${x%'$('}${x:-$(b \"$c\")}", ""),
        // Lists that `&` runs apart, each with variables of its own.
        fill(&format!("{never}g() {{ "), "local a || b & ", ""),
        fill(&format!("{vars}g() {{ "), "local v1 v2 v3 v4 v5 || b & ", ""),
        fill(&format!("{vars}g() {{ "), "{ local v1 || b; } || b & ", ""),
        fill(&format!("{never}g() {{ "), "if a; then local a; else local a || h()\n{ b; } & fi; ", ""),
        fill(&format!("{never}g() {{ "), "local a || function h\n{ b; } & local a || h() ((1)); b & ", ""),
        fill("", "a || <<E\nx\nE\n", ""),
        // `${…}` outside quotes, and here-documents handed on by many pipes,
        // groups and subshells.
        fill("", "${x:-", ""),
        fill("", "${x:-a b} ", ""),
        fill("", "${x:-\"${a[", ""),
        fill("", "${x:-\"${a[\"} ", ""),
        format!("{}a\n{}", "a <<E |".repeat(7_000), "E\n".repeat(7_000)),
        format!("a {}{}a\n{}", "<<E ".repeat(6_000), "| a ".repeat(6_000), "E\n".repeat(6_000)),
        format!("a {}{}a\n{}", "<<E ".repeat(4_000), "| { a; } ".repeat(3_500), "E\n".repeat(4_000)),
        format!("a {}{}a{}\n{}", "<<E ".repeat(5_000), "| (".repeat(5_000), ")".repeat(5_000), "E\n".repeat(5_000)),
        format!("{}{}\n{}", "{ a <<E; ".repeat(4_500), "}; ".repeat(4_500), "E\n".repeat(4_500)),
        // What groups are fed, each in others that read none of it or told
        // at its end to read another; and streams and backquotes, unended.
        format!("a {}| {}{}\n{}", "<<E ".repeat(4_500), "{ :; ".repeat(4_500), "}; ".repeat(4_500), "E\n".repeat(4_500)),
        format!("a {}| {}{}\n{}", "<<E ".repeat(5_000), "(".repeat(5_000), ":)".repeat(5_000), "E\n".repeat(5_000)),
        format!("{}{}\n{}", "{ a; ".repeat(4_500), "} <<E; ".repeat(4_500), "E\n".repeat(4_500)),
        format!("{}{}\n{}", "(".repeat(9_000), ") <<E".repeat(8_000), "E\n".repeat(7_000)),
        format!("a {}\n{}", "3<<E ".repeat(9_000), "E\n".repeat(9_000)),
        // What a `$(…)` in each may have read, and arrays before commands.
        format!("a {}| {}{}\n{}", "<<E ".repeat(2_600), "{ x=$(a); ".repeat(2_600), "}; ".repeat(2_600), "E\n".repeat(2_600)),
        format!("a {}| {}{}\n{}", "<<E ".repeat(2_600), "{ x=$(a); ".repeat(2_600), "} | ".repeat(2_600), "E\n".repeat(2_600)),
        format!("a {}{}a\n{}", "<<E ".repeat(4_000), "| : $(a) ".repeat(4_000), "E\n".repeat(4_000)),
        format!("a {}{}a\n{}", "<<E ".repeat(4_000), "| x=(a) b ".repeat(3_500), "E\n".repeat(4_000)),
        fill("", "$(:", ""),
        fill("", "$(: ", ""),
        fill("", "`: ", ""),
        fill("{ ", "a {b}< ", ""),
        fill("", "{b}", ""),
        fill("", "{ a | ", ""),
        fill("", "{ ) ", ""),
        fill("", "( { ) ", ""),
        fill("", "a 3<& ", ""),
        fill("", "<&    ", ""),
        fill("", "${x:-`", ""),
        fill("", "${x:-`}` ", ""),
        fill("", "\"${x:-`", ""),
        fill("", "\"${x:-`\\`}`}\" ", ""),
        fill("\"$(", "${x:-`}`", ""),
    ] {
        assert!(command.len() <= EXEC_COMMAND_MOST, "{}", command.len());
        assert!(read_beside(&command, "ls", |_| READ_MOST).is_empty(), "{}", &command[command.len() - 40..]);
    }

    // Review 2 P1-R1/P1-R2: a long folder entered by many subshells, and a
    // copy of many sources into a long folder, each just within the cap,
    // hold no copy of the folder per subshell or per source.
    let long = format!("/{}", "d".repeat(32_000));
    let deep = format!("cd {long} && {}", "(".repeat(33_000));
    let wide = format!("cp {}{long}/", "a ".repeat(16_000));
    let wide_t = format!("cp -t {long}/ {}", "a ".repeat(16_000));
    for command in [&deep, &wide, &wide_t] {
        assert!(command.len() <= 64 * 1024, "{}", command.len());
        assert!(read_beside(command, &naming_no_folder(command), within_reason).is_empty(), "past the longest path, nothing");
    }
    // Review 3 M-R3-2: the same shapes under the longest path, so sharing
    // the folder, the subshell cap and the lazy copy cap are each held to
    // account on their own.
    let short = format!("/{}", "s".repeat(4_000));
    let deep_short = format!("cd {short} && {}echo x > a.md", "(".repeat(60_000));
    let wide_short = format!("cp {}{short}/", "a ".repeat(30_000));
    for (command, most) in [(&deep_short, hardly_more as fn(Duration) -> Duration), (&wide_short, within_reason)] {
        assert!(command.len() <= 64 * 1024, "{}", command.len());
        let paths = read_beside(command, &naming_no_folder(command), most);
        assert!(paths.len() <= 64, "{}", paths.len());
    }
    assert_eq!(exec_written_paths(&deep_short), vec!["a.md".to_owned()], "past 64 subshells deep the folder is unknown");
    assert_eq!(exec_written_paths(&wide_short), vec![format!("{short}/a")], "one source name, once");
    // Within the longest path: at most the paths one command gives.
    let many = format!("cp {}/docs/", (0..200).map(|n| format!("f{n}.md ")).collect::<String>());
    assert_eq!(exec_written_paths(&many).len(), 64);
}

fn result_of(frame: &HubFrame) -> Option<ToolResult> {
    match frame {
        HubFrame::ToolResult(result) => Some(result.clone()),
        _ => None,
    }
}

/// R-2 (Minor 5), through the hub: a claim made by a thread's tool call
/// in its running turn is not kicked past the grace while that turn runs;
/// once it ends, the claim's thread is started, once.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_claim_made_in_its_starters_running_turn_is_kicked_only_once_that_turn_ends() {
    let scratch = Scratch::new("orphan-starter");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_ORPHAN_CLAIM_SWEEP_MS", "100"), ("PILL_ORPHAN_CLAIM_GRACE_MS", "300"), ("PILL_ORPHAN_CLAIM_RELEASE_MS", "30000")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (id, key) = hub.pair("the machine");
    let starter = client.created("thread.create", json!({ "title": "Coordinator", "harness": "a-harness" }));
    let sid = thread_id(&starter);
    client.done("thread.send", json!({ "thread": starter, "text": "Hand the notes on." }));
    let (mut node, _) = StandIn::welcomed(&hub.address(), &id, &key).await;
    let turn = node.until("the starter's turn", |frame| turn_of(frame).filter(|turn| turn.thread == sid)).await;
    node.applied(&turn.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&sid, 1, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, &sid, 1)).await;

    // In its turn, it files an item and starts a worker on it.
    let filed = client.done("item.file", json!({ "thread": starter, "title": "Write the notes" }));
    let item = filed["output"]["item"].as_str().expect("the item's id").to_owned();
    let call = ToolCallFrame { call: "c1".into(), thread: sid.clone(), tool: "thread_create".into(), arguments: json!({ "title": "Writer", "harness": "a-harness", "claim_item": item }), at: now_ms() };
    node.send(&NodeFrame::ToolCall(call)).await;
    let result = node.until("the tool's result", result_of).await;
    assert_eq!(result.error, None, "{result:?}");
    let made: Value = serde_json::from_str(&result.content).expect("a tool answers JSON");
    let worker = made["output"]["row"]["id"].as_str().unwrap_or_else(|| panic!("no worker: {made}")).to_owned();
    let wid = thread_id(&worker);
    assert_eq!(item_row(&mut client, &item)["claim"]["thread"], worker.as_str());

    // Well past the grace, its starter still in that turn: not started.
    std::thread::sleep(Duration::from_millis(1_500));
    assert!(events_of(&client.events(), "thread.message_queued", &worker).is_empty(), "kicked while its starter's turn runs");

    // That turn ends: the worker is started, once.
    node.send(&NodeFrame::Entry(mark_piece(&sid, 2, ended(TurnOutcome::Completed)))).await;
    let kicked = node.until("the worker's kicked turn", |frame| turn_of(frame).filter(|turn| turn.thread == wid)).await;
    assert!(kicked.message.text.contains("You hold this item's claim") && kicked.message.text.contains(&item), "{}", kicked.message.text);
    node.applied(&kicked.id).await;
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!(events_of(&client.events(), "thread.message_queued", &worker).len(), 1, "one kickoff per claim");
    node.close().await;
}
