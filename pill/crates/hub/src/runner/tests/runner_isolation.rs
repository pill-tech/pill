//! The runner's heavy serial paths, bounded (P0-B, bugs/triage #44976): a
//! reconcile after the hub started and the stale sweep are taken a slice
//! at a time, the loop taking its other messages (a canary, a batch of
//! events) between slices, and `hub.settle()` waiting for both; two
//! reconciles asked at once are one, never narrower than either; the stale
//! sweep runs one at a time, the next armed only once it is done; and a
//! limit watch's drain reads only the projects of the check-ins it wakes.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use pill_proto::Revision;

use super::*;

fn node(tail: char) -> NodeId {
    NodeId::parse(&format!("nod_01M90GF409V5KE71TTKBFF69G{tail}")).unwrap()
}

fn thread_id(n: u8) -> ThreadId {
    ThreadId::parse(&format!("thr_01M90GF409V5KE71TTKBFF69{n:02}")).unwrap()
}

fn scope_of(all: bool, nodes: &[(NodeId, Option<u64>)]) -> ReconcileScope {
    ReconcileScope { all, nodes: nodes.iter().cloned().collect::<BTreeMap<_, _>>() }
}

// ------------------------------------------------------------- pure parts

/// Who a reconcile looks at, and as whose look: every thread as no node's;
/// a node's own threads (and those on no node) as its own, only while it
/// is on the connection it was welcomed on (or gone since); a node back on
/// a newer connection is its own `NodeUp`'s, never looked at as its own
/// before that has settled it.
#[test]
fn a_reconcile_looks_at_its_scope_as_its_own_node_only_on_that_nodes_connection() {
    let (a, b) = (node('A'), node('B'));
    let on = |conn: Option<u64>| move |_: &NodeId| conn;
    let all = scope_of(true, &[]);
    assert_eq!(reconcile_look(&all, None, on(None)), Some(false));
    assert_eq!(reconcile_look(&all, Some(&a), on(Some(1))), Some(false));

    let a1 = scope_of(false, &[(a.clone(), Some(1))]);
    assert_eq!(reconcile_look(&a1, Some(&a), on(Some(1))), Some(true), "its own, on its connection");
    assert_eq!(reconcile_look(&a1, None, on(Some(1))), Some(true), "a thread on no node, as a node's reconcile always looked at those");
    assert_eq!(reconcile_look(&a1, Some(&b), on(Some(1))), None, "another node's");
    assert_eq!(reconcile_look(&a1, Some(&a), on(Some(2))), None, "back on a newer connection: its own NodeUp's");
    assert_eq!(reconcile_look(&a1, Some(&a), on(None)), Some(true), "gone since: as a NodeUp taken after its node went");

    // Every thread and node A's: A's own as its own, the rest as every
    // thread's, A's threads too once A is on a newer connection.
    let wide = scope_of(true, &[(a.clone(), Some(1))]);
    assert_eq!(reconcile_look(&wide, Some(&a), on(Some(1))), Some(true));
    assert_eq!(reconcile_look(&wide, Some(&b), on(Some(1))), Some(false));
    assert_eq!(reconcile_look(&wide, Some(&a), on(Some(2))), Some(false));

    // The hub's start: no connection to hold to.
    let start = ReconcileScope::of(Some(a.clone()), None);
    assert_eq!(reconcile_look(&start, Some(&a), on(Some(7))), Some(true));
    assert_eq!(ReconcileScope::of(None, None), all);
}

/// Two reconciles asked at once are one: the wider of each, a node's newer
/// connection; a thread asked for twice is held once, and one looked at
/// already waits at the end to be looked at again. What a step took and did
/// not get to goes back at the head, in order. A node's tail is held once.
#[test]
fn reconciles_asked_at_once_coalesce_never_narrower_and_never_twice() {
    let (a, b) = (node('A'), node('B'));
    let mut merged = scope_of(false, &[(a.clone(), Some(1))]);
    merged.merge(&scope_of(true, &[]));
    assert_eq!(merged, scope_of(true, &[(a.clone(), Some(1))]), "every thread absorbs a node's, keeping its own look");
    merged.merge(&scope_of(false, &[(b.clone(), Some(3)), (a.clone(), Some(2))]));
    assert_eq!(merged, scope_of(true, &[(a.clone(), Some(2)), (b.clone(), Some(3))]), "another node widens it; a node's newer connection replaces its older");
    // A connection only moves on: an older one, or none, never takes back a
    // newer (a step's rest put back after a node came back again, say).
    merged.merge(&scope_of(false, &[(a.clone(), Some(1)), (b.clone(), None)]));
    assert_eq!(merged, scope_of(true, &[(a.clone(), Some(2)), (b.clone(), Some(3))]), "never back to an older connection");
    let mut unheld = scope_of(false, &[(a.clone(), None)]);
    unheld.merge(&scope_of(false, &[(a.clone(), Some(4))]));
    assert_eq!(unheld, scope_of(false, &[(a.clone(), Some(4))]), "a connection named over none held to");

    let ids: Vec<ThreadId> = (10..16).map(thread_id).collect();
    let mut work = ReconcileWork { generation: 4, ..Default::default() };
    work.add(ids.clone(), &scope_of(false, &[(a.clone(), Some(1))]));
    let first = work.take(2);
    assert_eq!(first.iter().map(|(id, _)| id.clone()).collect::<Vec<_>>(), ids[..2].to_vec());
    // A reconcile of every thread asked meanwhile: what waits is widened in
    // place, what was looked at waits at the end, nothing twice.
    work.add(ids.clone(), &scope_of(true, &[]));
    let pending: Vec<ThreadId> = work.pending.iter().cloned().collect();
    assert_eq!(pending, [&ids[2..], &ids[..2]].concat(), "waiting first, then those looked at already");
    assert_eq!(pending.iter().collect::<HashSet<_>>().len(), pending.len(), "never twice");
    assert_eq!(work.scopes[&ids[2]], scope_of(true, &[(a.clone(), Some(1))]), "widened in place");
    assert_eq!(work.scopes[&ids[0]], scope_of(true, &[]), "looked at again for what came after");
    // A step's rest goes back at the head, in order, merged with anything
    // that names it meanwhile.
    let mut slice = work.take(3);
    let rest = slice.split_off(1);
    work.put_back(rest);
    assert_eq!(work.pending.iter().cloned().collect::<Vec<_>>(), [&ids[3..], &ids[..2]].concat());
    assert_eq!(work.pending.len(), work.scopes.len());
    // Drains: bounded by what was asked for, never re-enqueued by itself.
    let mut taken = 0;
    while !work.take(8).is_empty() {
        taken += 1;
        assert!(taken < 10);
    }
    assert!(work.pending.is_empty() && work.scopes.is_empty());

    let tail = |node: &NodeId, conn: u64, cross_harness: bool| NodeUpTail { node: node.clone(), conn, cross_harness };
    work.add_tail(tail(&a, 1, false));
    work.add_tail(tail(&b, 2, true));
    work.add_tail(tail(&a, 3, true));
    work.add_tail(tail(&a, 1, false));
    assert_eq!(work.tails, vec![tail(&a, 3, true), tail(&b, 2, true)], "a node back again on a newer connection replaces its own tail, in the order first asked; never an older one");

    // A node's tail is ready once none of its threads waits: in the order
    // asked, one at a time; a thread of every node's holds none back.
    work.add([thread_id(30)], &scope_of(false, &[(b.clone(), Some(2))]));
    work.add([thread_id(31)], &scope_of(true, &[]));
    assert_eq!(work.ready_tail(), Some(tail(&a, 3, true)), "node A's threads are all looked at");
    assert_eq!(work.ready_tail(), None, "node B's thread still waits");
    assert!(!work.is_done());
    work.take(8);
    assert_eq!(work.ready_tail(), Some(tail(&b, 2, true)));
    assert!(work.is_done(), "nothing left: no thread, no tail");

    // A tail queued on a connection replaced since is passed over, as a
    // NodeUp taken after its connection was replaced is.
    assert!(superseded_node_up(Some(5), 3));
    assert!(!superseded_node_up(Some(3), 3));
    assert!(!superseded_node_up(None, 3), "gone since: as a NodeUp taken after its node went");
}

/// A step always looks at one thread, never more than its most, and hands
/// the loop back once past its budget; one thread past `SLOW_DISPATCH_MS`
/// is said, with the thread and how long.
#[test]
fn a_step_moves_at_least_one_and_stops_at_its_most_or_its_budget() {
    let now = Instant::now();
    assert!(!step_over(0, RECONCILE_STEP_MAX, now), "always one at least");
    assert!(!step_over(RECONCILE_STEP_MAX - 1, RECONCILE_STEP_MAX, now));
    assert!(step_over(RECONCILE_STEP_MAX, RECONCILE_STEP_MAX, now));
    let long_ago = now.checked_sub(STEP_BUDGET * 2).unwrap_or(now);
    if long_ago < now {
        assert!(!step_over(0, SWEEP_STEP_MAX, long_ago), "one at least, however long");
        assert!(step_over(1, SWEEP_STEP_MAX, long_ago), "past its budget");
    }
    let id = thread_id(20);
    assert_eq!(slow_step("reconcile step", &id, Duration::from_millis(5)), None);
    let line = slow_step("reconcile step", &id, Duration::from_millis(SLOW_DISPATCH_MS as u64 + 1)).expect("said");
    assert_eq!(line, format!("pill-hub: slow reconcile step: thread={id} elapsed_ms={}", SLOW_DISPATCH_MS + 1));
}

/// A limit watch's drain learns whether a check-in or a worker it wakes is
/// superseded from its own scope alone, read from the oldest it wakes on:
/// the same answer as a read of every thread, never a read of any other
/// scope or project, and no read at all where it wakes no such thread.
#[test]
fn a_drain_reads_only_the_scopes_of_the_check_ins_it_wakes() {
    use pill_proto::command::ProjectCreate;
    let mut w = HiveWorld::new();
    let hidden = || pill_proto::ThreadOrigin::Hub { why: pill_proto::HIVE_CHECK_IN.into(), hidden: true, scope: None };
    let project = |w: &mut HiveWorld, name: &str| -> pill_proto::ProjectId {
        let me = w.me.clone();
        w.made(me, Command::ProjectCreate(ProjectCreate { id: None, name: name.into(), icon: None, description: None, rank: None, hive: None, workhorse: None, metadata: None, setup_thread: None })).parse().unwrap()
    };
    let (ops, quiet) = (project(&mut w, "Operations"), project(&mut w, "Quiet"));
    let p = w.project.clone();
    let older = plain_thread(&mut w, Some(p.clone()), "Check-in", Some(hidden()));
    let newer = plain_thread(&mut w, Some(p.clone()), "Check-in", Some(hidden()));
    let worker = plain_thread(&mut w, Some(p.clone()), "Worker", None);
    // Hidden workers of two items: two woken of the first, one of the other.
    let item = |n: u32| pill_proto::ReactionScope::Item { item: pill_proto::ItemId::parse(&format!("itm_01JD000000000000000000{n:04}")).unwrap() };
    let on = |scope: pill_proto::ReactionScope| pill_proto::ThreadOrigin::Hub { why: pill_proto::HIVE_CHECK_IN.into(), hidden: true, scope: Some(scope) };
    let first_of_item = plain_thread(&mut w, Some(p.clone()), "Worker", Some(on(item(1))));
    let second_of_item = plain_thread(&mut w, Some(p.clone()), "Worker", Some(on(item(1))));
    let of_other = plain_thread(&mut w, Some(p.clone()), "Worker", Some(on(item(2))));
    let fresh_of_item = plain_thread(&mut w, Some(p.clone()), "Worker", Some(on(item(1))));
    let lone = plain_thread(&mut w, Some(ops.clone()), "Check-in", Some(hidden()));
    // Another project's check-ins, none of them woken: never read.
    plain_thread(&mut w, Some(quiet.clone()), "Check-in", Some(hidden()));
    plain_thread(&mut w, Some(quiet.clone()), "Check-in", Some(hidden()));
    // The newer check-in and the item's fresh worker ran and were archived:
    // they stand in all the same.
    for gone in [&newer, &fresh_of_item] {
        let me = w.me.clone();
        w.send(me, Command::ThreadArchive(serde_json::from_value(serde_json::json!({ "thread": gone })).unwrap())).unwrap();
        assert_eq!(w.row(gone).state, ThreadState::Archived);
    }

    let every = w.store.all::<Thread>().unwrap();
    let full = newest_check_ins(&every);
    // Each stopped before any newer one of its scope was opened.
    let woken = [&older, &worker, &lone, &second_of_item, &first_of_item, &of_other].map(|id| {
        let mut row = w.row(id);
        let turn = pill_proto::TurnId::parse("trn_01M97WB894DPXTHJX8MZNCYCZY").unwrap();
        row.last_turn = Some(pill_proto::TurnOver { turn, how: HowEnded::Failed, reason: Some("429 Too Many Requests".into()), at: id.made_at(), tried: Vec::new() });
        row
    });
    let mut read: Vec<(WorkerScope, ThreadId)> = Vec::new();
    let mut found: Vec<ThreadId> = Vec::new();
    let newest = newest_check_ins_among(woken.iter(), |project, scope, after| {
        read.push(((project.clone(), scope.clone()), after.clone()));
        let rows = w.store.threads_of_scope_after(project, scope, after)?;
        if !matches!(scope, pill_proto::ReactionScope::Project { .. }) {
            found.extend(rows.iter().map(|row| row.id.clone()));
        }
        Ok::<_, StoreError>(rows)
    })
    .unwrap();
    read.sort();
    let whole = |project: &pill_proto::ProjectId| (project.clone(), pill_proto::ReactionScope::Project { project: project.clone() });
    let mut wanted = vec![(whole(&p), older.clone()), (whole(&ops), lone.clone()), ((p.clone(), item(1)), first_of_item.clone()), ((p.clone(), item(2)), of_other.clone())];
    wanted.sort();
    assert_eq!(read, wanted, "each woken scope once, from its oldest woken, never another's");
    assert!(!read.iter().any(|((project, _), _)| project == &quiet));
    found.sort();
    let mut after_first = vec![second_of_item.clone(), fresh_of_item.clone()];
    after_first.sort();
    assert_eq!(found, after_first, "an item's own workers alone, none of the project's other threads");
    for row in &woken {
        assert_eq!(superseded_check_in(row, &newest), superseded_check_in(row, &full), "{} reads as a read of every thread does", row.id);
    }
    let of = |id: &ThreadId| worker_scope(&w.row(id)).expect("a check-in");
    assert_eq!(newest.get(&of(&older)), full.get(&of(&older)));
    assert_eq!(newest.get(&of(&lone)), Some(&lone));
    assert!(!superseded_check_in(&woken[2], &newest), "the only check-in of its project");
    assert!(newer > older && superseded_check_in(&woken[0], &newest));
    assert!(superseded_check_in(&woken[3], &newest) && superseded_check_in(&woken[4], &newest), "the fresh one of their item stands in for both");
    assert!(!superseded_check_in(&woken[5], &newest), "the only worker of its item");

    // Nothing a check-in: nothing read.
    let mut asked = 0;
    let none = newest_check_ins_among([w.row(&worker)].iter(), |_, _, _| {
        asked += 1;
        Ok::<_, StoreError>(Vec::new())
    })
    .unwrap();
    assert!(none.is_empty());
    assert_eq!(asked, 0);
}

// ------------------------------------------------------- on a real hub

fn folder(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("pill-hub-runner-isolation-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A hub with `threads` threads, each sent a message by the owner, settled:
/// the hub, the owner, its folder, and how many threads a reconcile looks
/// at (running, with a message waiting, or open on a node).
async fn hub_with_threads(name: &str, threads: usize) -> (crate::Hub, Actor, std::path::PathBuf, usize) {
    // The periodic stale sweep is this test's to start: its timer is far off.
    hub_with_threads_at(name, threads, 600_000).await
}

/// [`hub_with_threads`], its stale sweep every quarter of `ghost_turn_ms`.
async fn hub_with_threads_at(name: &str, threads: usize, ghost_turn_ms: u64) -> (crate::Hub, Actor, std::path::PathBuf, usize) {
    let dir = folder(name);
    let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
    let mut config = crate::Config::at(&dir);
    config.ghost_turn_ms = ghost_turn_ms;
    let member = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = crate::Hub::start(config, clock).await.unwrap();
    let owner = Actor::Member { member };
    for n in 0..threads {
        let create: pill_proto::command::ThreadCreate = serde_json::from_value(serde_json::json!({ "title": format!("Isolated {n}"), "first_message": format!("Look at piece {n}") })).unwrap();
        hub.record.apply(pill_proto::Envelope::new(format!("iso-{n}"), owner.clone(), Command::ThreadCreate(create))).await.unwrap();
    }
    hub.settle().await;
    let candidates = hub
        .record
        .read(|store| {
            let ids: HashSet<ThreadId> = store.running_threads()?.into_iter().chain(store.threads_with_queued()?).map(|row| row.id).collect();
            Ok(ids.len())
        })
        .await
        .unwrap();
    (hub, owner, dir, candidates)
}

/// Sends the runner `msg`, behind whatever waits.
fn tell(hub: &crate::Hub, msg: Msg) {
    hub.runner.send(msg).unwrap_or_else(|_| panic!("the runner takes messages"));
}

/// Asks what the runner has under way, behind whatever waits: answered once
/// the runner reaches it.
fn ask_probe(hub: &crate::Hub) -> oneshot::Receiver<ChunkedProbe> {
    let (answer, probe) = oneshot::channel();
    tell(hub, Msg::ChunkedProbe(answer));
    probe
}

async fn probe(hub: &crate::Hub) -> ChunkedProbe {
    tokio::time::timeout(Duration::from_secs(20), ask_probe(hub)).await.expect("answered in time").expect("answered")
}

fn pending_of(probe: &ChunkedProbe) -> Vec<(ThreadId, ReconcileScope)> {
    probe.reconcile.as_ref().map(|work| work.pending.clone()).unwrap_or_default()
}

fn unique(pending: &[(ThreadId, ReconcileScope)]) -> bool {
    pending.iter().map(|(id, _)| id).collect::<HashSet<_>>().len() == pending.len()
}

/// A reconcile of many threads asked after the hub started is taken a
/// slice at a time: a canary and an unrelated thread's batch of events
/// sent behind it are taken between its slices, never after all of it,
/// and `hub.settle()` answers only once every thread has been looked at.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reconcile_of_many_threads_lets_a_canary_and_other_events_in_between_its_slices() {
    let (hub, owner, dir, candidates) = hub_with_threads("interleave", 40).await;
    assert!(candidates > 3 * RECONCILE_STEP_MAX, "{candidates} threads for a reconcile to look at");
    let health = hub.runner_health();
    let before = probe(&hub).await;
    assert!(before.reconcile.is_none(), "{before:?}");

    let release = hub.pause_runner().await;
    // Behind the pause: the reconcile, then an unrelated thread's batch of
    // events, a canary, and a look at what is under way.
    tell(&hub, Msg::Reconcile { node: None, conn: None });
    // The record hands the runner a command's events before it answers it:
    // once applied, its batch waits behind the reconcile.
    let create: pill_proto::command::ThreadCreate = serde_json::from_value(serde_json::json!({ "title": "Unrelated" })).unwrap();
    hub.record.apply(pill_proto::Envelope::new("iso-unrelated", owner, Command::ThreadCreate(create))).await.unwrap();
    let unrelated_rev = hub.record.revision();
    let canary = health.snapshot().canary_sent + 1_000;
    tell(&hub, Msg::Canary(canary));
    let mid = ask_probe(&hub);
    let _ = release.send(());
    let mid = tokio::time::timeout(Duration::from_secs(20), mid).await.expect("answered in time").expect("answered");

    // Between slices: some looked at, more still waiting.
    let ReconcileProbe { generation, pending, .. } = mid.reconcile.clone().expect("the reconcile is still under way between its slices");
    assert!(generation > 0);
    let looked = mid.reconciled - before.reconciled;
    assert!((1..=RECONCILE_STEP_MAX as u64).contains(&looked), "one slice before the rest: {looked} looked at");
    assert!(!pending.is_empty() && unique(&pending), "{pending:?}");
    assert_eq!(looked as usize + pending.len(), candidates, "every candidate looked at or waiting, once");
    assert!(health.snapshot().canary_acked >= canary, "the canary was taken between slices: {:?}", health.snapshot());
    assert!(mid.seen_rev >= unrelated_rev, "the unrelated batch was taken between slices: seen {:?}, its revision {unrelated_rev:?}", mid.seen_rev);

    // Settled: every thread looked at, nothing under way.
    hub.settle().await;
    let after = probe(&hub).await;
    assert!(after.reconcile.is_none(), "settle waits for the whole reconcile: {after:?}");
    assert!(after.reconciled - before.reconciled >= candidates as u64, "every candidate looked at: {after:?}");
    assert!(after.reconcile_steps - before.reconcile_steps >= candidates.div_ceil(RECONCILE_STEP_MAX) as u64, "{after:?}");
    hub.stop().await;
    let _ = std::fs::remove_dir_all(&dir);
}

/// Reconciles asked while one is under way are one: a node's, every
/// thread's, another node's. Nothing is held twice, no scope is dropped,
/// it stays one generation, and it ends, bounded by what was asked.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn overlapping_reconciles_coalesce_into_one_without_dropping_a_scope() {
    let (hub, _owner, dir, candidates) = hub_with_threads("coalesce", 36).await;
    assert!(candidates > 3 * RECONCILE_STEP_MAX, "{candidates} threads for a reconcile to look at");
    let (a, b) = (node('A'), node('B'));
    let before = probe(&hub).await;

    let release = hub.pause_runner().await;
    tell(&hub, Msg::Reconcile { node: Some(a.clone()), conn: Some(1) });
    let p1 = ask_probe(&hub);
    tell(&hub, Msg::Reconcile { node: None, conn: None });
    let p2 = ask_probe(&hub);
    tell(&hub, Msg::Reconcile { node: Some(b.clone()), conn: Some(2) });
    let p3 = ask_probe(&hub);
    let _ = release.send(());
    let wait = |rx: oneshot::Receiver<ChunkedProbe>| async move { tokio::time::timeout(Duration::from_secs(20), rx).await.expect("answered in time").expect("answered") };
    let (p1, p2, p3) = (wait(p1).await, wait(p2).await, wait(p3).await);

    let generation = |p: &ChunkedProbe| p.reconcile.as_ref().map(|work| work.generation);
    assert!(generation(&p1).is_some(), "under way: {p1:?}");
    assert_eq!(generation(&p1), generation(&p2), "one reconcile, coalesced");
    assert_eq!(generation(&p2), generation(&p3), "one reconcile, coalesced");
    let (w1, w2, w3) = (pending_of(&p1), pending_of(&p2), pending_of(&p3));
    for pending in [&w1, &w2, &w3] {
        assert!(!pending.is_empty() && unique(pending), "{pending:?}");
        assert!(pending.len() <= candidates, "never more than there are threads: {}", pending.len());
    }
    assert!(w1.iter().all(|(_, scope)| *scope == scope_of(false, &[(a.clone(), Some(1))])), "node A's alone: {w1:?}");
    assert!(w2.iter().all(|(_, scope)| scope.all), "every thread's absorbs node A's: {w2:?}");
    let waited_for_a: HashSet<&ThreadId> = w1.iter().map(|(id, _)| id).collect();
    for (id, scope) in &w2 {
        if waited_for_a.contains(id) {
            assert_eq!(scope.nodes.get(&a), Some(&Some(1)), "node A's look is never dropped from {id}");
        }
    }
    for (id, scope) in &w3 {
        assert_eq!(scope.nodes.get(&b), Some(&Some(2)), "node B's look widens {id}");
        let had = w2.iter().find(|(held, _)| held == id).map(|(_, scope)| scope.clone());
        if let Some(had) = had {
            assert!((scope.all || !had.all) && had.nodes.keys().all(|node| scope.nodes.contains_key(node)), "never narrower: {id} {had:?} -> {scope:?}");
        }
    }

    // It ends, bounded by what the three asked for.
    hub.settle().await;
    let after = probe(&hub).await;
    assert!(after.reconcile.is_none(), "{after:?}");
    let looked = after.reconciled - before.reconciled;
    assert!(looked >= candidates as u64 && looked <= 3 * candidates as u64, "{looked} looked at for {candidates} threads asked three times");
    assert!(after.reconcile_steps - before.reconcile_steps <= 3 * candidates as u64 + 3, "{after:?}");
    hub.stop().await;
    let _ = std::fs::remove_dir_all(&dir);
}

/// The stale sweep over more threads than one step looks at is taken a
/// slice at a time and runs one at a time: one asked while it is under way
/// starts nothing; `hub.settle()` waits for it; and once it is done the
/// next is only armed, never started at once.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_stale_sweep_is_chunked_and_single_flight() {
    let (hub, _owner, dir, candidates) = hub_with_threads("sweep", 40).await;
    assert!(candidates > 2 * SWEEP_STEP_MAX, "{candidates} threads for the sweep");
    let before = probe(&hub).await;
    assert!(before.sweep.is_none(), "{before:?}");

    let release = hub.pause_runner().await;
    tell(&hub, Msg::StaleSweep);
    let p1 = ask_probe(&hub);
    tell(&hub, Msg::StaleSweep);
    tell(&hub, Msg::StaleSweep);
    let p2 = ask_probe(&hub);
    let _ = release.send(());
    let wait = |rx: oneshot::Receiver<ChunkedProbe>| async move { tokio::time::timeout(Duration::from_secs(20), rx).await.expect("answered in time").expect("answered") };
    let (p1, p2) = (wait(p1).await, wait(p2).await);

    let (generation, _, waiting) = p1.sweep.expect("under way between its slices");
    assert!(waiting > 0, "{p1:?}");
    let swept = p1.swept - before.swept;
    assert!((1..=SWEEP_STEP_MAX as u64).contains(&swept), "one slice before the rest: {swept}");
    assert_eq!(p1.sweeps - before.sweeps, 1);
    assert_eq!(p2.sweep.map(|(generation, _, _)| generation), Some(generation), "the same sweep, still under way");
    assert_eq!(p2.sweeps - before.sweeps, 1, "one asked while one is under way starts nothing");

    hub.settle().await;
    let after = probe(&hub).await;
    assert!(after.sweep.is_none(), "settle waits for the whole sweep: {after:?}");
    assert!(after.swept - before.swept >= candidates as u64, "every thread looked at: {after:?}");
    assert!(after.sweep_steps - before.sweep_steps >= candidates.div_ceil(SWEEP_STEP_MAX) as u64, "{after:?}");
    assert_eq!(after.sweeps - before.sweeps, 1);
    // Done: the next is armed a whole sweep away, never started at once.
    tokio::time::sleep(Duration::from_millis(300)).await;
    let later = probe(&hub).await;
    assert_eq!(later.sweeps - before.sweeps, 1, "{later:?}");
    assert!(later.sweep.is_none());
    hub.stop().await;
    let _ = std::fs::remove_dir_all(&dir);
}

/// A node said hello on `conn`, saying no turn of its is live, with the turns
/// `hub` has open there as it does.
fn node_up(hub: &crate::Hub, node: &NodeId, conn: u64) -> Msg {
    Msg::NodeUp {
        node: node.clone(),
        conn,
        live: Some(Vec::new()),
        open: hub.transcripts.may_be_open_on(node),
        speaks: Default::default(),
        await_word_conn: None,
    }
}

async fn answered(probe: oneshot::Receiver<ChunkedProbe>) -> ChunkedProbe {
    tokio::time::timeout(Duration::from_secs(20), probe).await.expect("answered in time").expect("answered")
}

/// Nodes back at once, more of their threads than a step looks at: each
/// `NodeUp` settles and sends what was kept before it asks for its look
/// (in its own message, as ever), its threads are looked at a slice at a
/// time as its own, and what it does after (its tail) waits until none of
/// its node's threads does (never for another node's), then runs once a
/// node, in the order asked, one a step, `hub.settle()` waiting for every one. A node back again on a
/// newer connection mid-reconcile takes over its threads (never looked at
/// for the older connection again) and its tail (the older one's never
/// runs).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nodes_back_at_once_are_looked_at_a_slice_at_a_time_and_their_tails_run_one_a_step() {
    let (hub, _owner, dir, candidates) = hub_with_threads("node-up", 20).await;
    assert!(candidates > RECONCILE_STEP_MAX, "{candidates} threads for a node's reconcile to look at");
    let (a, b) = (node('A'), node('B'));
    let tail = |node: &NodeId, conn: u64| NodeUpTail { node: node.clone(), conn, cross_harness: false };
    let before = probe(&hub).await;

    let release = hub.pause_runner().await;
    tell(&hub, node_up(&hub, &a, 1));
    let pa = ask_probe(&hub);
    tell(&hub, node_up(&hub, &a, 2));
    let pb = ask_probe(&hub);
    tell(&hub, node_up(&hub, &b, 3));
    let pc = ask_probe(&hub);
    let _ = release.send(());
    let (pa, pb, pc) = (answered(pa).await, answered(pb).await, answered(pc).await);

    // Node A on connection 1: its threads (on no node yet, so its own look)
    // a slice at a time, its tail after them.
    let ra = pa.reconcile.clone().expect("node A's reconcile is under way between its slices");
    assert!(!ra.pending.is_empty() && unique(&ra.pending), "{ra:?}");
    assert!(ra.pending.iter().all(|(_, scope)| !scope.all && scope.nodes.get(&a) == Some(&Some(1))), "node A's own look, on connection 1: {ra:?}");
    assert_eq!(ra.tails, vec![tail(&a, 1)], "its tail waits for its threads");
    assert_eq!(pa.tails_ran.len(), before.tails_ran.len(), "no tail runs before its node's threads are looked at");
    // Node A again, on connection 2: one reconcile, its threads now
    // connection 2's, its tail replaced.
    let rb = pb.reconcile.clone().expect("still under way");
    assert_eq!(rb.generation, ra.generation, "coalesced into one");
    assert!(rb.pending.iter().all(|(_, scope)| scope.nodes.get(&a) == Some(&Some(2))), "connection 2 takes over every thread of node A: {rb:?}");
    assert_eq!(rb.tails, vec![tail(&a, 2)], "connection 1's tail never runs");
    // Node B: widens it, its tail queued behind node A's. What still
    // waits for node A keeps its look; what node A's slices looked at
    // already waits again for node B's alone.
    let rc = pc.reconcile.clone().expect("still under way");
    assert_eq!(rc.generation, ra.generation);
    let waited_for_a: HashSet<&ThreadId> = rb.pending.iter().map(|(id, _)| id).collect();
    for (id, scope) in &rc.pending {
        assert_eq!(scope.nodes.get(&b), Some(&Some(3)), "node B's look on {id}: {rc:?}");
        let for_a = scope.nodes.get(&a);
        assert!(for_a == Some(&Some(2)) || (for_a.is_none() && !waited_for_a.contains(id)), "node A's look kept on {id} while it waits: {rc:?}");
    }
    assert_eq!(rc.tails, vec![tail(&a, 2), tail(&b, 3)]);
    assert!(unique(&rc.pending) && rc.pending.len() <= candidates);

    hub.settle().await;
    let after = probe(&hub).await;
    assert!(after.reconcile.is_none(), "settle waits for every thread and every tail: {after:?}");
    let ran = &after.tails_ran[before.tails_ran.len()..];
    assert_eq!(ran.iter().map(|(node, conn, _)| (node.clone(), *conn)).collect::<Vec<_>>(), vec![(a.clone(), 2), (b.clone(), 3)], "each node's tail once, in the order asked, only its newest connection's");
    assert!(ran[0].2 < ran[1].2, "one tail a step: {ran:?}");
    assert!(after.reconciled - before.reconciled >= candidates as u64, "{after:?}");
    hub.stop().await;
    let _ = std::fs::remove_dir_all(&dir);
}

/// A stale sweep that comes while a node's reconcile is under way leaves
/// the threads that reconcile still holds to it: read for nothing, never
/// watched as stale (a node's own look restores what it kept for them).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stale_sweep_leaves_the_threads_a_reconcile_under_way_holds_to_it() {
    let (hub, _owner, dir, candidates) = hub_with_threads("sweep-skips", 40).await;
    assert!(candidates > 3 * RECONCILE_STEP_MAX, "{candidates} threads");
    let a = node('A');
    let before = probe(&hub).await;

    let release = hub.pause_runner().await;
    tell(&hub, node_up(&hub, &a, 1));
    let pa = ask_probe(&hub);
    tell(&hub, Msg::StaleSweep);
    let pb = ask_probe(&hub);
    let _ = release.send(());
    let (pa, pb) = (answered(pa).await, answered(pb).await);

    let held: Vec<ThreadId> = pending_of(&pa).into_iter().map(|(id, _)| id).collect();
    assert!(!held.is_empty(), "node A's reconcile still holds threads: {pa:?}");
    assert_eq!(pb.sweeps - before.sweeps, 1, "the sweep ran");
    let skipped = pb.sweep_skipped - pa.sweep_skipped;
    assert!(skipped >= 1, "the sweep passed over what the reconcile holds: {pb:?}");
    if pb.sweep.is_none() {
        assert!(skipped >= held.len() as u64, "done, it passed over every thread the reconcile holds: {skipped} of {}", held.len());
    }
    let watched_before: HashSet<&ThreadId> = pa.handed_over.iter().collect();
    for id in &held {
        assert!(!pb.handed_over.contains(id) || watched_before.contains(id), "{id}, held by the reconcile, is never watched by the sweep");
    }
    let still: HashSet<ThreadId> = pending_of(&pb).into_iter().map(|(id, _)| id).collect();
    assert!(held.iter().all(|id| still.contains(id)), "left to the reconcile");

    hub.settle().await;
    let after = probe(&hub).await;
    assert!(after.reconcile.is_none() && after.sweep.is_none(), "{after:?}");
    hub.stop().await;
    let _ = std::fs::remove_dir_all(&dir);
}

/// With the stale sweep every 100ms, sweeps asked while one is under way
/// start nothing and arm nothing: one sweep at a time, the next armed only
/// as one ends, so sweeps come at the timer's pace and never faster.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sweeps_asked_while_one_is_under_way_never_stack_timers() {
    let (hub, _owner, dir, candidates) = hub_with_threads_at("sweep-pace", 40, 400).await;
    assert!(candidates > 2 * SWEEP_STEP_MAX, "{candidates} threads for the sweep");

    // What counts is read behind the pause, in the runner's own order: the
    // hub's 100ms timer may start (and end) a sweep of its own at any time
    // before the pause holds, so a look taken before it says nothing of
    // what is under way once it holds. Behind the pause nothing ends a
    // sweep before the last look: the next step of one under way is sent
    // only as the runner takes the one before it, after all of these.
    let mut tries = 0;
    loop {
        tries += 1;
        let release = hub.pause_runner().await;
        let before = ask_probe(&hub);
        for _ in 0..4 {
            tell(&hub, Msg::StaleSweep);
        }
        let mid = ask_probe(&hub);
        let _ = release.send(());
        let (before, mid) = (answered(before).await, answered(mid).await);
        assert!(mid.sweep.is_some(), "under way: {mid:?}");
        match before.sweep {
            // Idle as they came: one started (ours, or the hub's timer's
            // come in between), the rest asked while it was under way
            // started nothing.
            None => {
                assert_eq!(mid.sweeps - before.sweeps, 1, "one started; the rest asked while it was under way started nothing");
                break;
            }
            // The hub's own sweep under way as they came: every one asked
            // started nothing, and it is still the same one.
            Some((generation, ..)) => {
                assert_eq!(mid.sweeps, before.sweeps, "asked while one was under way, none started: {mid:?}");
                assert_eq!(mid.sweep.map(|(g, ..)| g), Some(generation), "still the one under way");
                assert!(tries < 50, "the hub's own sweep was under way each of {tries} times");
                hub.settle().await;
            }
        }
    }

    hub.settle().await;
    let from = probe(&hub).await;
    let began = Instant::now();
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    let mut to = probe(&hub).await;
    // Under load a sweep and its timer may take longer than their 100ms:
    // waited on (the bound below grows with the time it took) rather than
    // failed for a slow machine.
    while to.sweeps - from.sweeps < 3 && began.elapsed() < Duration::from_secs(20) {
        tokio::time::sleep(Duration::from_millis(100)).await;
        to = probe(&hub).await;
    }
    let (sweeps, ms) = (to.sweeps - from.sweeps, began.elapsed().as_millis() as u64);
    // The hub's own timer and, at most, the one the sweep this test asked
    // for armed as it ended (were the hub's idle as it came): two at most,
    // so at most two sweeps per 100ms. A timer armed for each sweep asked
    // while one was under way would make it five.
    assert!(sweeps >= 3, "the next is armed as each ends: {sweeps} in {ms}ms");
    assert!(sweeps <= 2 * (ms / 100) + 3, "no timer stacked for the sweeps passed over: {sweeps} sweeps in {ms}ms");
    hub.stop().await;
    let _ = std::fs::remove_dir_all(&dir);
}

/// Runs the stale sweep's second part for one thread as its snapshot read
/// it (`row`), behind whatever waits: the head the sweep counts as asked
/// for after (`swept_idle`).
async fn sweep_idle(hub: &crate::Hub, row: Thread) -> Option<String> {
    let (answer, swept) = oneshot::channel();
    tell(hub, Msg::SweepIdle { row: Box::new(row), answer });
    tokio::time::timeout(Duration::from_secs(20), swept).await.expect("answered in time").expect("answered")
}

async fn row_of(hub: &crate::Hub, id: &ThreadId) -> Thread {
    let id = id.clone();
    hub.record.read(move |store| store.find::<Thread>(id.as_str())).await.unwrap().expect("the thread is there")
}

/// #48820 M1 (N1's rollback, on a real runner): an idle thread stranded
/// with a line queued, whose row is written between the sweep's snapshot
/// and its ask (`want_as_read(.., Some(rev))`), is left to that write's
/// events. No turn is asked for, and its head is not counted as asked for
/// (`swept_idle` rolled back), so the next sweep, reading it afresh, still
/// rescues it. Kept, the mark would hold that head out of every later
/// sweep until something else moved it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sweep_whose_thread_moved_since_its_snapshot_asks_nothing_and_counts_no_head_asked_for() {
    use pill_proto::command::ProjectCreate;
    let dir = folder("sweep-moved");
    let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
    let mut config = crate::Config::at(&dir);
    // The periodic sweep is this test's to run, and a line the hub tells
    // a thread gathers far longer than the test runs (its timer is real
    // time): only the hub's clock moving past the window strands it.
    config.ghost_turn_ms = 600_000;
    config.gather_ms = 3_600_000;
    let gather_ms = config.gather_ms;
    let member = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = crate::Hub::start(config, clock.clone()).await.unwrap();
    let owner = Actor::Member { member };
    let apply = |id: &'static str, by: Actor, command: Command| {
        let record = hub.record.clone();
        async move { record.apply(pill_proto::Envelope::new(id, by, command)).await.unwrap_or_else(|why| panic!("{id} was refused: {why:?}")).output }
    };
    let project = match apply("project", owner.clone(), Command::ProjectCreate(ProjectCreate { id: None, name: "Sweeps".into(), icon: None, description: None, metadata: None, setup_thread: None, rank: None, hive: None, workhorse: None })).await {
        Output::Created { row } => row.id,
        other => panic!("{other:?}"),
    };
    let create: pill_proto::command::ThreadCreate = serde_json::from_value(serde_json::json!({ "title": "Stranded", "project": project })).unwrap();
    let id: ThreadId = match apply("thread", owner.clone(), Command::ThreadCreate(create)).await {
        Output::Created { row } => row.id.parse().unwrap(),
        other => panic!("{other:?}"),
    };
    // It asks; the owner's answer is told to it as the hub's line, which
    // gathers: no turn is asked for yet.
    let Command::AskRaise(mut raise) = text_ask("Which paper should it be?") else { unreachable!() };
    raise.thread = Some(id.clone());
    let ask = match apply("ask", Actor::Thread { thread: id.clone() }, Command::AskRaise(raise)).await {
        Output::Raised { ask } => ask.id,
        other => panic!("{other:?}"),
    };
    let answer = serde_json::from_value(serde_json::json!({ "ask": ask, "part": "p1", "value": { "kind": "text", "text": "The heavy one" } })).unwrap();
    apply("answer", owner.clone(), Command::AskAnswer(answer)).await;
    hub.settle().await;

    // The sweep's snapshot: idle, the told line its head.
    let snapshot = row_of(&hub, &id).await;
    assert!(matches!(snapshot.state, ThreadState::Warm | ThreadState::Asleep), "idle: {:?}", snapshot.state);
    let head = snapshot.queued.first().map(|message| message.id.clone()).expect("the answer is queued");
    assert!(head.starts_with(pill_record::TOLD) && matches!(snapshot.queued[0].by, Actor::Hub), "the hub's told line heads it: {head}");

    // Written after the snapshot (as a project's stop might be): renamed,
    // which the runner does nothing with.
    let rename = Command::ThreadRename(pill_proto::command::ThreadRename { thread: id.clone(), title: "Stranded, renamed".into() });
    apply("rename", owner.clone(), rename).await;
    hub.settle().await;
    let moved = row_of(&hub, &id).await;
    assert!(moved.rev > snapshot.rev, "written since the snapshot: {} after {}", moved.rev, snapshot.rev);
    assert!(matches!(moved.state, ThreadState::Warm | ThreadState::Asleep), "still idle: {:?}", moved.state);
    assert_eq!(moved.queued.iter().map(|message| &message.id).collect::<Vec<_>>(), vec![&head], "the same queue");

    // Its window is past on the hub's clock: stranded, the sweep's to rescue.
    clock.advance(i64::try_from(gather_ms).unwrap() + 1);

    // The sweep as its snapshot read it: rescue chosen and marked, the ask
    // left to the write's events, the mark rolled back.
    assert_eq!(sweep_idle(&hub, snapshot).await, None, "a head the sweep never asked for is not counted as asked for");
    hub.settle().await;
    let after = row_of(&hub, &id).await;
    assert_eq!(after.rev, moved.rev, "no turn asked for: its row is as the write left it");
    assert!(matches!(after.state, ThreadState::Warm | ThreadState::Asleep), "still idle: {:?}", after.state);

    // The next sweep reads it afresh: rescued, its head asked for once.
    assert_eq!(sweep_idle(&hub, after).await, Some(head.clone()), "the next sweep still rescues it");
    hub.settle().await;
    let rescued = row_of(&hub, &id).await;
    assert!(matches!(rescued.state, ThreadState::Queued | ThreadState::Running), "a turn asked for: {:?}", rescued.state);

    hub.stop().await;
    let _ = std::fs::remove_dir_all(&dir);
}

// ------------------------------------- turns prepared off the loop (P0-4)

/// How long a step that must not wait on anything held is given: far less
/// than what it would wait on is held for.
const SOON: Duration = Duration::from_secs(20);

/// A hub whose turns run in a harness that needs nothing, with no thread.
async fn hub_that_runs(name: &str) -> (crate::Hub, Actor, std::path::PathBuf) {
    hub_that_runs_in(name, "a-harness").await
}

/// [`hub_that_runs`], its turns in `harness`.
async fn hub_that_runs_in(name: &str, harness: &str) -> (crate::Hub, Actor, std::path::PathBuf) {
    let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
    hub_that_runs_with(name, harness, clock, |_| {}).await
}

/// [`hub_that_runs_in`], by `clock`, its config changed by `set`.
async fn hub_that_runs_with(name: &str, harness: &str, clock: Arc<crate::ManualClock>, set: impl FnOnce(&mut crate::Config)) -> (crate::Hub, Actor, std::path::PathBuf) {
    let dir = folder(name);
    let mut config = crate::Config::at(&dir);
    config.ghost_turn_ms = 600_000;
    config.harness = Some(harness.into());
    set(&mut config);
    let member = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = crate::Hub::start(config, clock).await.unwrap();
    (hub, Actor::Member { member }, dir)
}

/// A node's end of its line: what the hub sent it, in order.
struct StandIn {
    node: NodeId,
    frames: Arc<std::sync::Mutex<Vec<HubFrame>>>,
}

impl StandIn {
    /// A machine the owner paired, connected.
    async fn connect(hub: &crate::Hub, owner: &Actor, conn: u64) -> StandIn {
        let stand_in = StandIn::pair(hub, owner, "A machine", "02", conn).await;
        hub.settle().await;
        stand_in
    }

    /// The machine `name`, of the key `key` (two hex digits), paired by the
    /// owner and connected at once, what that starts not waited for.
    async fn pair(hub: &crate::Hub, owner: &Actor, name: &str, key: &str, conn: u64) -> StandIn {
        let pair = Command::NodePair(serde_json::from_value(serde_json::json!({ "name": name, "public_key": format!("sha256:{}", key.repeat(32)) })).unwrap());
        let node: NodeId = match hub.record.apply(pill_proto::Envelope::new(format!("pair-{key}"), owner.clone(), pair)).await.unwrap().output {
            Output::Created { row } => row.id.parse().unwrap(),
            other => panic!("{other:?}"),
        };
        // Known to the hub as its hello would have it known.
        let nodes = hub.record.read(|store| store.all::<pill_proto::Node>()).await.unwrap();
        hub.keys.mirror(&nodes, &[]);
        StandIn::attach(hub, node, conn)
    }

    /// `node` on connection `conn`, saying hello on it.
    fn attach(hub: &crate::Hub, node: NodeId, conn: u64) -> StandIn {
        let (line, mut rx) = hub.nodes.outbox().line();
        // It keeps a steer whose turn ended before it came, and runs a
        // compaction turn of the hub's own, as today's do.
        let line = line.speaking(Speaks { durable_steer: true, hub_compact: true, ..Speaks::default() });
        hub.nodes.outbox().put(&node, conn, line);
        let frames: Arc<std::sync::Mutex<Vec<HubFrame>>> = Arc::default();
        let kept = frames.clone();
        tokio::spawn(async move {
            while let Some(out) = rx.recv().await {
                if let crate::outbox::Out::Frame(text) = out {
                    if let Ok(frame) = serde_json::from_str::<HubFrame>(&text) {
                        kept.lock().unwrap().push(frame);
                    }
                }
            }
        });
        let stand_in = StandIn { node, frames };
        stand_in.says_hello(hub, conn);
        stand_in
    }

    /// Its hello on `conn`: back, or no longer closing.
    fn says_hello(&self, hub: &crate::Hub, conn: u64) {
        let mut hello = node_up(hub, &self.node, conn);
        if let Msg::NodeUp { speaks, .. } = &mut hello {
            *speaks = hub.nodes.outbox().speaks(&self.node);
        }
        tell(hub, hello);
    }

    /// The last turn of `thread` it was started.
    fn last_start(&self, thread: &ThreadId) -> Option<StartTurn> {
        self.frames.lock().unwrap().iter().rev().find_map(|frame| match frame {
            HubFrame::StartTurn(start) if start.thread == *thread => Some(start.clone()),
            _ => None,
        })
    }

    /// The turns of `thread` it was started, by their frames' ids: one it
    /// was sent twice is here twice.
    fn starts(&self, thread: &ThreadId) -> Vec<String> {
        self.frames.lock().unwrap().iter().filter_map(|frame| match frame {
            HubFrame::StartTurn(start) if start.thread == *thread => Some(start.id.clone()),
            _ => None,
        }).collect()
    }

    /// What it was told of `thread`'s turns, in order: each start by its
    /// message, each steer by its words, each stop.
    fn told(&self, thread: &ThreadId) -> Vec<String> {
        self.frames.lock().unwrap().iter().filter_map(|frame| match frame {
            HubFrame::StartTurn(start) if start.thread == *thread => Some(format!("start {}", start.message.text)),
            HubFrame::Steer(steer) if steer.thread == *thread => Some(format!("steer {}", steer.message.text)),
            HubFrame::Interrupt(order) if order.thread == *thread => Some("stop".to_owned()),
            _ => None,
        }).collect()
    }

    /// The orders it was sent to end `thread`, in order: to end what runs of
    /// it, to archive it, or to remove it.
    fn ended(&self, thread: &ThreadId) -> Vec<&'static str> {
        self.frames.lock().unwrap().iter().filter_map(|frame| match frame {
            HubFrame::EndThread(order) if order.thread == *thread => Some("end"),
            HubFrame::ArchiveThread(order) if order.thread == *thread => Some(if order.remove { "remove" } else { "archive" }),
            _ => None,
        }).collect()
    }

    /// The steer it was sent into `thread`'s turn, once it is: the last.
    async fn steered(&self, thread: &ThreadId) -> wire::Steer {
        within("it is steered in", || async {
            self.frames.lock().unwrap().iter().rev().find_map(|frame| match frame {
                HubFrame::Steer(steer) if steer.thread == *thread => Some(steer.clone()),
                _ => None,
            })
        })
        .await
    }

    async fn started(&self, thread: &ThreadId, count: usize) -> String {
        within(&format!("start {count} of {thread}"), || async { self.starts(thread).get(count - 1).cloned() }).await
    }

    /// Everything told of so far is dealt with, and everything it was sent
    /// is in `frames`: what is not there then was not sent.
    async fn caught_up(&self, hub: &crate::Hub) {
        hub.settle().await;
        static MARKS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let mark = format!("mark:{}", MARKS.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
        hub.transcripts.send_after(&self.node, &HubFrame::Interrupt(ThreadOrder { id: mark.clone(), thread: thread_id(99) }));
        within("its line is read to the mark", || async { self.frames.lock().unwrap().iter().any(|frame| matches!(frame, HubFrame::Interrupt(order) if order.id == mark)).then_some(()) }).await;
    }

    fn answers(&self, hub: &crate::Hub, frame: &str, error: Option<&str>) {
        let applied = wire::Applied { id: frame.to_owned(), ok: error.is_none(), error: error.map(str::to_owned), stopped: false, rotated: false };
        tell(hub, Msg::Applied { node: self.node.clone(), applied });
    }
}

/// Looks until `look` finds it, for [`SOON`] at most.
async fn within<T, F: std::future::Future<Output = Option<T>>>(what: &str, look: impl Fn() -> F) -> T {
    let began = Instant::now();
    loop {
        if let Some(found) = look().await {
            return found;
        }
        assert!(began.elapsed() < SOON, "not in time: {what}");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

async fn resting_thread(hub: &crate::Hub, owner: &Actor, title: &str) -> ThreadId {
    let create: pill_proto::command::ThreadCreate = serde_json::from_value(serde_json::json!({ "title": title })).unwrap();
    match hub.record.apply(pill_proto::Envelope::new(format!("make-{title}"), owner.clone(), Command::ThreadCreate(create))).await.unwrap().output {
        Output::Created { row } => row.id.parse().unwrap(),
        other => panic!("{other:?}"),
    }
}

/// The owner's words to `thread`, once the record has them.
async fn say(hub: &crate::Hub, owner: &Actor, thread: &ThreadId, text: &str) {
    let send = serde_json::from_value(serde_json::json!({ "thread": thread, "text": text })).unwrap();
    hub.record.apply(pill_proto::Envelope::new(format!("say-{thread}-{text}"), owner.clone(), Command::ThreadSend(send))).await.unwrap();
}

async fn preps(hub: &crate::Hub) -> (u64, Vec<ThreadId>) {
    let (answer, probe) = oneshot::channel();
    tell(hub, Msg::PrepProbe(answer));
    tokio::time::timeout(SOON, probe).await.expect("the loop takes messages").expect("answered")
}

/// Waits until `thread`'s turn is being read for, held on its reader.
async fn reading(gate: &dispatch::prep_gate::Held, reads: usize) {
    within("its turn is being read for", || async { (gate.reads() >= reads).then_some(()) }).await;
}

fn turn_of(row: &Thread) -> String {
    row.turn.as_ref().expect("a turn runs").to_string()
}

fn heads(row: &Thread) -> Vec<&str> {
    row.queued.iter().map(|message| message.text.as_str()).collect()
}

async fn stopped(hub: crate::Hub, dir: std::path::PathBuf) {
    hub.stop().await;
    let _ = std::fs::remove_dir_all(&dir);
}

/// Whether a helper may go ahead on its node ([`asks::pool_leave`], all of
/// the shared record [`Runner::may_leave`] waited on) is answered while
/// every shared reader is held and more wait in line: a pool sandbox still
/// refuses sealed work and lets open work go. A machine is asked nothing of
/// the thread; on a pool sandbox, a thread that cannot be read is refused.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_helpers_leave_is_judged_while_every_shared_reader_is_held() {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    let (hub, owner, dir) = hub_that_runs("pool-leave").await;
    let made = |name: &str, args: serde_json::Value| {
        let command: Command = serde_json::from_value(serde_json::json!({ "name": name, "args": args })).unwrap();
        let applied = hub.record.apply(pill_proto::Envelope::new(format!("{name}-{args}"), owner.clone(), command));
        async move {
            match applied.await.unwrap().output {
                Output::Created { row } => row.id,
                _ => String::new(),
            }
        }
    };
    let mac: NodeId = made("node.pair", serde_json::json!({ "name": "Mac", "public_key": format!("sha256:{}", "02".repeat(32)) })).await.parse().unwrap();
    let pooled: NodeId = made("node.pair", serde_json::json!({ "name": "pool-1", "public_key": format!("sha256:{}", "03".repeat(32)) })).await.parse().unwrap();
    made("sandbox_provider.add", serde_json::json!({ "kind": "custom", "plugin": "/opt/pool", "name": "Pool", "fields": {} })).await;
    let pool = hub.record.read(|store| store.find::<Workspace>(WORKSPACE_KEY)).await.unwrap().unwrap().sandbox_providers[0].id.clone();
    let reported = pill_proto::command::NodeReported { node: pooled.clone(), os: "Ubuntu 24.04".into(), sandbox: Some(pool), capacity: None, threads_dir: None, home: None };
    hub.record.hub("pool-1-reported".to_owned(), Command::HubNodeReported(reported)).await.unwrap();
    let vault = made("compartment.create", serde_json::json!({ "name": "Vault", "sealed": true })).await;
    let project = made("project.create", serde_json::json!({ "name": "Client" })).await;
    made("project.set_compartment", serde_json::json!({ "project": project, "compartment": vault })).await;
    let sealed: ThreadId = made("thread.create", serde_json::json!({ "title": "Sealed", "project": project })).await.parse().unwrap();
    let open = resting_thread(&hub, &owner, "Open").await;
    hub.settle().await;

    // Every shared reader held, and as many reads again waiting in line.
    let (held, inside) = (Arc::new(AtomicBool::new(true)), Arc::new(AtomicUsize::new(0)));
    let readers = hub.record.readers();
    let long: Vec<_> = (0..readers * 2)
        .map(|_| {
            let (record, held, inside) = (hub.record.clone(), held.clone(), inside.clone());
            tokio::spawn(async move {
                record
                    .read(move |_| {
                        inside.fetch_add(1, Ordering::SeqCst);
                        while held.load(Ordering::SeqCst) {
                            std::thread::sleep(Duration::from_millis(5));
                        }
                        Ok(())
                    })
                    .await
            })
        })
        .collect();
    within("every shared reader is held", || async { (inside.load(Ordering::SeqCst) == readers).then_some(()) }).await;
    assert!(tokio::time::timeout(Duration::from_millis(300), hub.record.read(|_| Ok(()))).await.is_err(), "the premise: a shared read waits");

    let leave = |node: &NodeId, thread: &ThreadId| {
        let (record, node, thread) = (hub.record.clone(), node.clone(), thread.clone());
        async move { tokio::time::timeout(SOON, asks::pool_leave(&record, &node, &thread, 1_900_000_000_000)).await.expect("it waits for no shared reader") }
    };
    assert_eq!(leave(&pooled, &sealed).await, Err(pill_record::POOL_SEALED.to_owned()), "sealed work, on a pool sandbox");
    assert_eq!(leave(&pooled, &open).await, Ok(()), "open work, on a pool sandbox");
    assert_eq!(leave(&mac, &sealed).await, Ok(()), "a machine is no pool sandbox: its own place judged it");
    held.store(false, Ordering::SeqCst);
    for read in long {
        read.await.unwrap().unwrap();
    }

    // Its row cannot be read: refused on the pool sandbox, never let go;
    // on a machine it is not read at all.
    let raw = rusqlite::Connection::open(crate::Config::at(&dir).record_path()).unwrap();
    raw.busy_timeout(SOON).unwrap();
    assert_eq!(raw.execute("UPDATE r_thread SET body = '{}' WHERE id = ?1", [open.as_str()]).unwrap(), 1);
    drop(raw);
    let why = leave(&pooled, &open).await.expect_err("a thread that cannot be read");
    assert!(why.starts_with("whether it may run there could not be read: "), "{why}");
    assert_eq!(leave(&mac, &open).await, Ok(()), "nothing of the thread is read for a machine");
    stopped(hub, dir).await;
}

/// Whether a helper given leave runs on the bare machine ([`asks::runs_bare`]):
/// one of the thread that asked, neither of them in an Isolated VM or left in
/// one. Any other, and one that cannot be read, is taken for one that does
/// not, so nothing lets go of the VM it last ran in.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_helper_runs_on_the_bare_machine_only_where_the_record_says_so() {
    let (hub, owner, dir) = hub_that_runs("runs-bare").await;
    let (helper, parent, other) = (resting_thread(&hub, &owner, "Helps").await, resting_thread(&hub, &owner, "Leads").await, resting_thread(&hub, &owner, "Another").await);
    hub.settle().await;
    let raw = rusqlite::Connection::open(crate::Config::at(&dir).record_path()).unwrap();
    raw.busy_timeout(SOON).unwrap();
    let patch = |thread: &ThreadId, with: serde_json::Value| assert_eq!(raw.execute("UPDATE r_thread SET body = json_patch(body, ?1) WHERE id = ?2", [with.to_string().as_str(), thread.as_str()]).unwrap(), 1);
    let bare = |under: &ThreadId| {
        let (record, helper, under) = (hub.record.clone(), helper.clone(), under.clone());
        async move { asks::runs_bare(&record, &helper, &under).await }
    };
    assert!(!bare(&parent).await, "no helper of its");
    patch(&helper, serde_json::json!({ "parent": { "thread": parent, "as": "helper" } }));
    assert!(bare(&parent).await, "its helper, both on the machine");
    assert!(!bare(&other).await, "another's");
    let turn = "trn_01JD0000000000000000000001";
    for (what, thread) in [("itself left in a VM", &helper), ("whom it helps left in one", &parent)] {
        patch(thread, serde_json::json!({ "turn_placed_in_vm": turn }));
        assert!(!bare(&parent).await, "{what}");
        patch(thread, serde_json::json!({ "turn_placed_in_vm": null }));
        assert!(bare(&parent).await, "{what}, and let go of");
    }
    assert_eq!(raw.execute("UPDATE r_thread SET body = '{}' WHERE id = ?1", [helper.as_str()]).unwrap(), 1);
    assert!(!bare(&parent).await, "a helper that cannot be read");
    drop(raw);
    stopped(hub, dir).await;
}

/// Whether a run may be given leave by whether the thread that asked is in an
/// Isolated VM ([`asks::vm_leave`]): a helper of its always; any other thread,
/// one forked or handed off from it, or one the record has not, only where
/// neither its machine, the hub nor the record has it in one, by whom it helps
/// too; and none where the row that says whose helper it is, or that of the one
/// that asked, cannot be read, nor where the record has not the one that asked.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn leave_from_a_vm_is_given_to_a_helper_of_the_one_that_asked_alone() {
    let (hub, owner, dir) = hub_that_runs("vm-leave").await;
    let (thread, parent, top) = (resting_thread(&hub, &owner, "Runs").await, resting_thread(&hub, &owner, "Asks").await, resting_thread(&hub, &owner, "Leads").await);
    hub.settle().await;
    let raw = rusqlite::Connection::open(crate::Config::at(&dir).record_path()).unwrap();
    raw.busy_timeout(SOON).unwrap();
    let patch = |thread: &ThreadId, with: serde_json::Value| assert_eq!(raw.execute("UPDATE r_thread SET body = json_patch(body, ?1) WHERE id = ?2", [with.to_string().as_str(), thread.as_str()]).unwrap(), 1);
    let mac: NodeId = pill_proto::IdGen::new().id(1);
    let leave_of = |thread: &ThreadId, parent: &ThreadId, caller_in_vm: Option<bool>, from_vm: bool| {
        let ask = HelperAsk {
            node: mac.clone(),
            thread: thread.clone(),
            parent: parent.clone(),
            title: "Runs".into(),
            harness: "a-harness".into(),
            model: None,
            role: None,
            at: 1,
            caller_in_vm,
            caller_node: Some(mac.clone()),
        };
        let record = hub.record.clone();
        async move { asks::vm_leave(&record, &ask.thread, &ask, from_vm).await }
    };
    let leave = |thread: &ThreadId, caller_in_vm: Option<bool>, from_vm: bool| leave_of(thread, &parent, caller_in_vm, from_vm);
    let refused = || Err(helper::VM_STARTS_ITS_OWN.to_owned());
    let missing: ThreadId = pill_proto::IdGen::new().id(2);
    patch(&parent, serde_json::json!({ "parent": { "thread": top, "as": "helper" } }));

    for link in [serde_json::Value::Null, serde_json::json!({ "thread": parent, "as": "fork" }), serde_json::json!({ "thread": parent, "as": "handoff" }), serde_json::json!({ "thread": top, "as": "helper" })] {
        patch(&thread, serde_json::json!({ "parent": link }));
        assert_eq!(leave(&thread, Some(false), false).await, Ok(()), "{link}: asked for on the machine");
        assert_eq!(leave(&thread, Some(true), true).await, refused(), "{link}: from the VM");
        assert_eq!(leave(&thread, Some(false), true).await, refused(), "{link}: the hub's word over the machine's");
        assert_eq!(leave(&thread, Some(true), false).await, refused(), "{link}: the machine's word alone");
    }
    assert_eq!(leave(&missing, Some(false), false).await, Ok(()), "not there, asked for on the machine");
    for from_vm in [true, false] {
        assert_eq!(leave(&missing, Some(true), from_vm).await, refused(), "{from_vm}: not there, from the VM");
    }

    // Whom the one that asked helps is in the VM: the record alone says so.
    patch(&top, serde_json::json!({ "turn_placed_in_vm": "trn_01JD0000000000000000000001" }));
    for says in [None, Some(false)] {
        assert_eq!(leave(&thread, says, false).await, refused(), "{says:?}: whom it helps in the VM");
        assert_eq!(leave(&missing, says, false).await, refused(), "{says:?}: not there, whom it helps in the VM");
    }
    patch(&thread, serde_json::json!({ "parent": { "thread": parent, "as": "helper" } }));
    let every = [(None, false), (Some(false), false), (Some(true), false), (Some(false), true), (Some(true), true)];
    for (says, from_vm) in every {
        assert_eq!(leave(&thread, says, from_vm).await, Ok(()), "{says:?}, {from_vm}: its helper");
    }

    // The record has not the one that asked, or its row cannot be read.
    for (says, from_vm) in every {
        assert_eq!(leave_of(&thread, &missing, says, from_vm).await, refused(), "{says:?}, {from_vm}: asked for by one not there");
    }
    assert_eq!(raw.execute("UPDATE r_thread SET body = '{}' WHERE id = ?1", [parent.as_str()]).unwrap(), 1);
    patch(&thread, serde_json::json!({ "parent": { "thread": parent, "as": "fork" } }));
    for (says, from_vm) in every {
        let why = leave(&thread, says, from_vm).await.expect_err("asked for by one that cannot be read");
        assert!(why.starts_with("whether the thread that asked runs in an Isolated VM could not be read: "), "{says:?}, {from_vm}: {why}");
    }

    assert_eq!(raw.execute("UPDATE r_thread SET body = '{}' WHERE id = ?1", [thread.as_str()]).unwrap(), 1);
    for from_vm in [false, true] {
        let why = leave(&thread, Some(from_vm), from_vm).await.expect_err("a thread that cannot be read");
        assert!(why.starts_with("whether the thread that asked runs in an Isolated VM could not be read: "), "{why}");
    }
    drop(raw);
    stopped(hub, dir).await;
}

/// What one thread's turn needs of the record, slow to be read, holds up
/// that turn alone: the loop takes its other messages, and other threads'
/// turns are prepared, handed and taken meanwhile. Read, it is handed once.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn slow_dispatch_preparation_does_not_block_other_threads() {
    let (hub, owner, dir) = hub_that_runs("slow-prep").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let slow = resting_thread(&hub, &owner, "Slow").await;
    let gate = dispatch::prep_gate::hold(&slow);
    say(&hub, &owner, &slow, "wait for it").await;
    reading(&gate, 1).await;

    for n in 0..6 {
        let quick = resting_thread(&hub, &owner, &format!("Quick {n}")).await;
        say(&hub, &owner, &quick, "go").await;
        let start = node.started(&quick, 1).await;
        node.answers(&hub, &start, None);
        within("its message is out of the queue", || async { row_of(&hub, &quick).await.queued.is_empty().then_some(()) }).await;
    }
    let canary = hub.runner_health().snapshot().canary_sent + 1_000;
    tell(&hub, Msg::Canary(canary));
    within("a canary is taken", || async { (hub.runner_health().snapshot().canary_acked >= canary).then_some(()) }).await;
    assert_eq!(preps(&hub).await.1, vec![slow.clone()], "still being read for, alone");
    assert!(node.starts(&slow).is_empty());

    gate.release();
    node.started(&slow, 1).await;
    node.caught_up(&hub).await;
    assert_eq!(node.starts(&slow).len(), 1);
    stopped(hub, dir).await;
}

/// A lease and a sandbox come, a reconcile and a stale sweep, while a turn
/// is being prepared, or once its node has it and has not answered: none
/// prepares or sends it a second time.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn lease_and_sandbox_callbacks_do_not_duplicate_turn() {
    let (hub, owner, dir) = hub_that_runs("callbacks").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let thread = resting_thread(&hub, &owner, "Leased").await;
    let gate = dispatch::prep_gate::hold(&thread);
    let before = preps(&hub).await.0;
    say(&hub, &owner, &thread, "once").await;
    reading(&gate, 1).await;
    let message = row_of(&hub, &thread).await.queued[0].id.clone();

    let callbacks = || {
        for _ in 0..5 {
            tell(&hub, Msg::SandboxReady { thread: thread.clone() });
            // A lease refused: the thread that asked first (gone since) is
            // told, and every other that waited on it is dispatched again.
            tell(&hub, Msg::LeaseWaits { node: node.node.clone(), threads: vec![(thread_id(77), "gone".into()), (thread.clone(), message.clone())] });
            let request = crate::grant_broker::LeaseRequest { model: None, session: crate::grant_broker::node_session(node.node.as_str()), exclude_accounts: Vec::new(), source: Default::default(), shared_exclusions: Vec::new(), confirm_only: false };
            tell(&hub, Msg::Leased { node: node.node.clone(), request, result: Err(crate::grant_broker::LeaseError::permanent("none to lease".to_owned())) });
        }
        tell(&hub, Msg::Reconcile { node: None, conn: None });
        tell(&hub, Msg::StaleSweep);
    };
    callbacks();
    assert_eq!(preps(&hub).await, (before + 1, vec![thread.clone()]), "one preparation answers for every one of them");
    assert_eq!(gate.reads(), 1);

    gate.release();
    let start = node.started(&thread, 1).await;
    // With its node, unanswered: nothing is read for it again.
    callbacks();
    node.caught_up(&hub).await;
    assert_eq!(preps(&hub).await.0, before + 1, "nothing prepared for a turn its node has");
    assert_eq!(gate.reads(), 1);
    assert_eq!(node.starts(&thread), vec![start.clone()], "sent once");

    node.answers(&hub, &start, None);
    callbacks();
    node.caught_up(&hub).await;
    assert_eq!(node.starts(&thread), vec![start]);
    assert!(row_of(&hub, &thread).await.queued.is_empty());
    stopped(hub, dir).await;
}

/// What a node says late of a turn that is over touches nothing of the turn
/// that runs now, being prepared or on its node: neither its word that it
/// took that turn nor that it refused it takes the newer message out of the
/// queue, refuses it, or ends its turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn late_applied_cannot_clear_newer_queue_head() {
    let (hub, owner, dir) = hub_that_runs("late-applied").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    for (n, late) in [None, Some("too late for it")].into_iter().enumerate() {
        let thread = resting_thread(&hub, &owner, &format!("Late {n}")).await;
        say(&hub, &owner, &thread, "first").await;
        let first = node.started(&thread, 1).await;
        // Its turn ends with its node's answer still to come.
        let turn = row_of(&hub, &thread).await.turn;
        let ended = turn_of(&row_of(&hub, &thread).await);
        let gate = dispatch::prep_gate::hold(&thread);
        say(&hub, &owner, &thread, "second").await;
        let end = Command::HubTurnEnd(TurnEnd { thread: thread.clone(), turn, how: HowEnded::Interrupted, reason: Some("cut".into()) });
        hub.record.hub(format!("cut-{thread}"), end).await.unwrap();
        reading(&gate, 1).await;
        let row = row_of(&hub, &thread).await;
        let running = turn_of(&row);
        assert_ne!(running, ended, "a turn of its own");
        assert_eq!(heads(&row), ["second"]);

        // Late, while the newer turn is being prepared.
        node.answers(&hub, &first, late);
        preps(&hub).await;
        let row = row_of(&hub, &thread).await;
        assert_eq!((turn_of(&row), heads(&row)), (running.clone(), vec!["second"]), "late ({late:?}) as it is prepared");

        // And again once it is on its node.
        gate.release();
        let second = node.started(&thread, 2).await;
        node.answers(&hub, &first, late);
        node.caught_up(&hub).await;
        let row = row_of(&hub, &thread).await;
        assert_eq!((turn_of(&row), heads(&row)), (running.clone(), vec!["second"]), "late ({late:?}) once it is sent");
        assert_eq!(node.starts(&thread), vec![first, second.clone()], "each turn sent once");

        // Its own answer is what takes its message out.
        node.answers(&hub, &second, None);
        node.caught_up(&hub).await;
        let row = row_of(&hub, &thread).await;
        assert_eq!((turn_of(&row), heads(&row)), (running, vec![]));
    }
    stopped(hub, dir).await;
}

/// With a reader's snapshot holding the record's log past the size the
/// writer would empty it at, and another thread's turn slow to be read for,
/// a member's message is still sent to its node and leaves the queue.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn member_turn_progresses_under_pinned_wal() {
    let (hub, owner, dir) = hub_that_runs("pinned-wal").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let (slow, thread) = (resting_thread(&hub, &owner, "Slow").await, resting_thread(&hub, &owner, "Asked").await);
    node.caught_up(&hub).await;

    let path = hub.config.record_path();
    let (pinned, is_pinned) = std::sync::mpsc::channel();
    let (unpin, held) = std::sync::mpsc::channel::<()>();
    let reader = {
        let path = path.clone();
        std::thread::spawn(move || {
            let store = SqliteStore::open_reader(&path).unwrap();
            store
                .snapshot(|store| {
                    store.find::<Workspace>(WORKSPACE_KEY).unwrap();
                    pinned.send(()).unwrap();
                    let _ = held.recv_timeout(Duration::from_secs(120));
                })
                .unwrap();
        })
    };
    is_pinned.recv_timeout(SOON).unwrap();
    // More than the 64 MiB the writer empties its log at, all of it behind
    // the reader's snapshot.
    {
        let filler = rusqlite::Connection::open(&path).unwrap();
        filler.busy_timeout(SOON).unwrap();
        filler.execute_batch("CREATE TABLE test_filler (bytes BLOB); INSERT INTO test_filler VALUES (zeroblob(75497472));").unwrap();
    }
    let log = || std::fs::metadata(format!("{}-wal", path.display())).map(|file| file.len()).unwrap_or(0);
    assert!(log() > 64 << 20, "the log is past its size: {} bytes", log());

    let gate = dispatch::prep_gate::hold(&slow);
    say(&hub, &owner, &slow, "wait for it").await;
    reading(&gate, 1).await;
    say(&hub, &owner, &thread, "are you there?").await;
    let start = node.started(&thread, 1).await;
    node.answers(&hub, &start, None);
    within("its message is out of the queue", || async { row_of(&hub, &thread).await.queued.is_empty().then_some(()) }).await;
    assert!(log() > 64 << 20, "pinned throughout: {} bytes", log());
    assert!(!reader.is_finished(), "the snapshot is still held");
    assert_eq!(node.starts(&thread).len(), 1);

    unpin.send(()).unwrap();
    reader.join().unwrap();
    gate.release();
    node.started(&slow, 1).await;
    stopped(hub, dir).await;
}

/// Two hundred batches of events and a commit's worth of wiki reviews wait
/// as a dozen members' messages come, more than their machine runs at once:
/// all of it is taken in, each turn is sent once, those that wait for room
/// as others end, and each message leaves its queue.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn runner_drains_after_wiki_and_thread_event_burst() {
    let (hub, owner, dir) = hub_that_runs("burst").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let mut asked = Vec::new();
    for n in 0..12 {
        asked.push(resting_thread(&hub, &owner, &format!("Asked {n}")).await);
    }
    let noisy = resting_thread(&hub, &owner, "Noisy").await;
    node.caught_up(&hub).await;

    let release = hub.pause_runner().await;
    let review = |n: usize| -> Event {
        serde_json::from_value(serde_json::json!({
            "seq": 1_000_000 + n, "rev": hub.record.revision(), "at": 1_900_000_000_000i64, "actor": Actor::Hub,
            "cause": Cause::Command { id: "wiki-review".into() }, "kind": EventKind::WikiNeedsReview,
            "row": { "kind": RowKind::WikiPage, "id": format!("wk_01M90GF409V5KE71TTKBFF{n:04}") },
            "detail": { "project": null, "slug": format!("page-{n}"), "paths": ["src/lib.rs"], "commit": "abc", "by": Actor::Hub },
        }))
        .unwrap()
    };
    tell(&hub, Msg::Events((0..474).map(review).collect()));
    for n in 0..200 {
        let rename = Command::ThreadRename(ThreadRename { thread: noisy.clone(), title: format!("Noisy {n}") });
        hub.record.apply(pill_proto::Envelope::new(format!("rename-{n}"), owner.clone(), rename)).await.unwrap();
        if let Some(thread) = (n % 16 == 0).then(|| asked.get(n / 16)).flatten() {
            say(&hub, &owner, thread, "go").await;
        }
    }
    let _ = release.send(());

    for thread in &asked {
        let start = within(&format!("{thread}'s turn is sent"), || async { node.starts(thread).first().cloned() }).await;
        node.answers(&hub, &start, None);
        within("its message is out of the queue", || async { row_of(&hub, thread).await.queued.is_empty().then_some(()) }).await;
        let end = Command::HubTurnEnd(TurnEnd { thread: thread.clone(), turn: row_of(&hub, thread).await.turn, how: HowEnded::Completed, reason: None });
        hub.record.hub(format!("done-{thread}"), end).await.unwrap();
    }
    tokio::time::timeout(Duration::from_secs(60), hub.settle()).await.expect("the backlog drains");
    let told = hub.record.revision();
    assert!(probe(&hub).await.seen_rev >= told, "every batch was taken in");
    assert!(preps(&hub).await.1.is_empty());
    for thread in &asked {
        assert_eq!(node.starts(thread).len(), 1, "{thread}: sent once");
        let row = row_of(&hub, thread).await;
        assert!(row.queued.is_empty() && row.turn.is_none(), "{thread}: {:?} {:?}", row.state, heads(&row));
    }
    stopped(hub, dir).await;
}

/// What comes for a turn as it is being prepared goes to its node behind
/// it, never into the thread's next message; a stop ends it there, nothing
/// of it sent, its message gone from the queue; and a message cancelled
/// leaves no turn running with nothing to run.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_steer_a_stop_and_a_cancel_are_kept_in_order_as_a_turn_is_prepared() {
    let (hub, owner, dir) = hub_that_runs("prep-order").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let command = |id: String, name: &str, args: serde_json::Value| {
        let command = match name {
            "steer" => Command::ThreadSteer(serde_json::from_value(args).unwrap()),
            "stop" => Command::ThreadInterrupt(serde_json::from_value(args).unwrap()),
            _ => Command::ThreadQueuedCancel(serde_json::from_value(args).unwrap()),
        };
        hub.record.apply(pill_proto::Envelope::new(id, owner.clone(), command))
    };

    let steered = resting_thread(&hub, &owner, "Steered").await;
    let gate = dispatch::prep_gate::hold(&steered);
    say(&hub, &owner, &steered, "begin").await;
    reading(&gate, 1).await;
    command("steer".into(), "steer", serde_json::json!({ "thread": steered, "text": "and this" })).await.unwrap();
    preps(&hub).await;
    assert!(node.told(&steered).is_empty());
    gate.release();
    node.caught_up(&hub).await;
    within("the steer is sent", || async { (node.told(&steered).len() == 2).then_some(()) }).await;
    assert_eq!(node.told(&steered), ["start begin", "steer and this"]);

    let halted = resting_thread(&hub, &owner, "Halted").await;
    let gate = dispatch::prep_gate::hold(&halted);
    say(&hub, &owner, &halted, "begin").await;
    reading(&gate, 1).await;
    command("stop".into(), "stop", serde_json::json!({ "thread": halted })).await.unwrap();
    within("its turn ends", || async { (row_of(&hub, &halted).await.state != ThreadState::Running).then_some(()) }).await;
    gate.release();
    node.caught_up(&hub).await;
    let row = row_of(&hub, &halted).await;
    assert!(row.turn.is_none() && row.queued.is_empty(), "stopped, never run again: {:?} {:?}", row.state, heads(&row));
    assert!(node.starts(&halted).is_empty(), "nothing of it was sent");

    let emptied = resting_thread(&hub, &owner, "Emptied").await;
    let gate = dispatch::prep_gate::hold(&emptied);
    say(&hub, &owner, &emptied, "begin").await;
    reading(&gate, 1).await;
    let message = row_of(&hub, &emptied).await.queued[0].id.clone();
    command("cancel".into(), "cancel", serde_json::json!({ "thread": emptied, "message": message })).await.unwrap();
    gate.release();
    node.caught_up(&hub).await;
    let row = row_of(&hub, &emptied).await;
    assert!(row.turn.is_none() && row.queued.is_empty(), "a turn with nothing to run is over: {:?} {:?}", row.state, heads(&row));
    assert!(node.starts(&emptied).is_empty());
    stopped(hub, dir).await;
}

/// A steer that came as its turn was being prepared is on disk by the time
/// the hub writes down that it took it: a hub that dies right then, with the
/// turn sent nowhere, starts again with the steer, and the thread is told it
/// once. Told into a turn, it leaves nothing more on disk than any steer.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_steer_held_as_a_turn_is_prepared_outlives_a_hub_that_dies() {
    let (hub, owner, dir) = hub_that_runs("prep-steer-dies").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let thread = resting_thread(&hub, &owner, "Steered").await;
    let gate = dispatch::prep_gate::hold(&thread);
    say(&hub, &owner, &thread, "begin").await;
    reading(&gate, 1).await;
    steer(&hub, &owner, &thread, "and this").await;
    assert_eq!(preps(&hub).await.1, vec![thread.clone()], "the premise: its turn is still being prepared");
    assert!(node.told(&thread).is_empty(), "the premise: nothing of it was sent");
    let steered = hub.record.read(|store| store.events_of_kind_after(EventKind::ThreadSteered, 0, 10)).await.unwrap().last().expect("steered").seq;
    let orders = |config: &crate::Config| crate::orders::PendingOrders::open(&config.transcripts_path()).unwrap();
    assert!(orders(&hub.config).steers_through().unwrap() >= Some(steered), "written down as taken");
    assert_eq!(orders(&hub.config).count(), 1, "and on disk");

    // What a hub that died here leaves: its databases as they are now.
    let left = as_it_died(&dir, "prep-steer-died");

    // The one that did not die tells its turn the steer, which is then as
    // any steer is: done with once its node answers.
    gate.release();
    within("the steer is sent", || async { (node.told(&thread) == ["start begin", "steer and this"]).then_some(()) }).await;
    let sent = node.steered(&thread).await;
    node.answers(&hub, &sent.id, None);
    hub.settle().await;
    assert_eq!(orders(&hub.config).count(), 0, "answered, it is on disk no more");
    stopped(hub, dir).await;

    let hub = started_again(&left).await;
    let node = StandIn::attach(&hub, node.node.clone(), 1);
    let first = node.started(&thread, 1).await;
    node.answers(&hub, &first, None);
    marks(&hub, &node, &thread, 1, begun()).await;
    marks(&hub, &node, &thread, 2, done()).await;
    let words = |told: &[String]| told.iter().map(|told| told.matches("and this").count()).sum::<usize>();
    within("the steer is told", || async { (words(&node.told(&thread)) > 0).then_some(()) }).await;
    node.caught_up(&hub).await;
    let told = node.told(&thread);
    assert_eq!(words(&told), 1, "once: {told:?}");
    stopped(hub, left).await;
}

/// What a hub that died now leaves of its folder `dir`: a copy of its
/// databases as they are, in a folder of its own.
fn as_it_died(dir: &std::path::Path, name: &str) -> std::path::PathBuf {
    let left = folder(name);
    for file in std::fs::read_dir(dir).unwrap().map(|file| file.unwrap()).filter(|file| file.file_type().unwrap().is_file()) {
        std::fs::copy(file.path(), left.join(file.file_name())).unwrap();
    }
    left
}

/// A hub started again on `left`, its machines known to it.
async fn started_again(left: &std::path::Path) -> crate::Hub {
    let mut config = crate::Config::at(left);
    config.ghost_turn_ms = 600_000;
    config.harness = Some("a-harness".into());
    let hub = crate::Hub::start(config, Arc::new(crate::ManualClock::at(1_900_000_000_000))).await.unwrap();
    let nodes = hub.record.read(|store| store.all::<pill_proto::Node>()).await.unwrap();
    hub.keys.mirror(&nodes, &[]);
    hub
}

/// A hub that dies with a steer held for a thread's first turn, as the turn
/// is prepared or as it waits for its machine, and that machine back only
/// once the hub has started: the steer goes right behind the turn's start,
/// ahead of what is steered in later, and a stop reaches the machine. No
/// word of it is told twice, then or once the turn is over.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_first_turn_a_hub_died_with_takes_its_steer_and_a_stop_once_it_runs() {
    for waits in [false, true] {
        let name = if waits { "first-turn-waits" } else { "first-turn-prepared" };
        let (hub, owner, dir) = hub_that_runs(name).await;
        let node = StandIn::connect(&hub, &owner, 1).await;
        let thread = resting_thread(&hub, &owner, "Steered").await;
        let gate = dispatch::prep_gate::hold(&thread);
        say(&hub, &owner, &thread, "begin").await;
        reading(&gate, 1).await;
        steer(&hub, &owner, &thread, "and this").await;
        preps(&hub).await;
        if waits {
            tell(&hub, Msg::NodeStopping { node: node.node.clone() });
            preps(&hub).await;
            gate.release();
            node.caught_up(&hub).await;
        }
        assert!(node.told(&thread).is_empty(), "{name}: the premise: nothing of it was sent");
        let left = as_it_died(&dir, &format!("{name}-left"));
        gate.release();
        stopped(hub, dir).await;

        let hub = started_again(&left).await;
        hub.settle().await;
        // Looked at with no machine there, its turn waits for one.
        within("its turn waits for a machine", || async { preps(&hub).await.1.is_empty().then_some(()) }).await;
        hub.settle().await;
        let node = StandIn::attach(&hub, node.node.clone(), 1);
        let first = node.started(&thread, 1).await;
        node.answers(&hub, &first, None);
        marks(&hub, &node, &thread, 1, begun()).await;
        node.caught_up(&hub).await;
        assert_eq!(node.told(&thread), ["start begin", "steer and this"], "{name}: the steer goes with its turn");
        steer(&hub, &owner, &thread, "then that").await;
        node.caught_up(&hub).await;
        stop(&hub, &owner, &thread).await;
        node.caught_up(&hub).await;
        let told = ["start begin", "steer and this", "steer then that", "stop"];
        assert_eq!(node.told(&thread), told, "{name}: each reaches the turn that runs, in order");

        // Taken, and the turn over: nothing of it is left to tell.
        let sent: Vec<String> = node.frames.lock().unwrap().iter().filter_map(|frame| match frame {
            HubFrame::Steer(steer) if steer.thread == thread => Some(steer.id.clone()),
            HubFrame::Interrupt(order) if order.thread == thread => Some(order.id.clone()),
            _ => None,
        }).collect();
        for id in &sent {
            node.answers(&hub, id, None);
        }
        let over = TurnMark::Ended { outcome: TurnOutcome::Interrupted, error: None, how: None, grant: None, prompt_persisted: false, turn_id: None };
        marks(&hub, &node, &thread, 2, over).await;
        within("its turn ends", || async { row_of(&hub, &thread).await.turn.is_none().then_some(()) }).await;
        node.caught_up(&hub).await;
        assert_eq!(node.told(&thread), told, "{name}: once each");
        assert!(row_of(&hub, &thread).await.queued.is_empty(), "{name}: and none waits for a turn of its own");
        assert_eq!(crate::orders::PendingOrders::open(&hub.config.transcripts_path()).unwrap().count(), 0, "{name}: nor on disk");
        stopped(hub, left).await;
    }
}

/// Where a slow start's time went is one line, each step from when the
/// runner took the turn up, then how long its parts took; a quick one says
/// nothing.
#[test]
fn a_slow_start_says_where_its_time_went() {
    let id = thread_id(9);
    let mut hops = TurnHops::new(Some("trn_1"), 300);
    hops.set(Hop::Prepared, 40);
    hops.set(Hop::Placed, 60);
    hops.set(Hop::Sent, 199);
    assert_eq!(hops.slow(&id), None, "under half a second in all");
    hops.set(Hop::Sent, 200);
    let steps = "thread=thr_id turn=trn_1 taken_up_ms=300 preps=0 prepared_ms=40 lease_asked_ms=- leased_ms=- placed_ms=60 sent_ms=200 applied_ms=- queued_sent_ms=-";
    let line = |steps: &str, parts: &str| format!("pill-hub: slow turn start: {} {parts}", steps.replace("thr_id", id.as_str()));
    assert_eq!(hops.slow(&id).unwrap(), line(steps, "context_ms=- boot_ms=- lease_ms=- skill_sync_ms=- reused=0"));
    hops.set(Hop::LeaseAsked, 45);
    hops.set(Hop::Leased, 55);
    hops.set(Hop::Applied, 900);
    hops.set(Hop::QueuedSent, 950);
    hops.set_parts(30, 700, 250);
    let steps = "thread=thr_id turn=trn_1 taken_up_ms=300 preps=0 prepared_ms=40 lease_asked_ms=45 leased_ms=55 placed_ms=60 sent_ms=200 applied_ms=900 queued_sent_ms=950";
    assert_eq!(hops.slow(&id).unwrap(), line(steps, "context_ms=30 boot_ms=700 lease_ms=10 skill_sync_ms=250 reused=0"));
}

/// Turns are prepared on all the short readers but one, whatever their
/// number, and on the only one where there is one.
#[test]
fn one_short_reader_is_left_to_the_loop() {
    assert_eq!([4, 3, 2, 1, 0].map(prepared_at_once), [3, 2, 1, 1, 1]);
}

// ------------------------ what a turn's preparation is judged by (Step 4)

/// The owner's `thread.<what>` of `args`, once the record has it.
async fn owner_does(hub: &crate::Hub, owner: &Actor, what: &str, args: serde_json::Value) {
    // Asked for again, it is done again, never answered with the last time's.
    static ASKED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let nth = ASKED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let command = serde_json::from_value(serde_json::json!({ "name": what, "args": args })).unwrap();
    hub.record.apply(pill_proto::Envelope::new(format!("{what}-{args}-{nth}"), owner.clone(), command)).await.unwrap_or_else(|why| panic!("{what} {args}: {why:?}"));
}

async fn steer(hub: &crate::Hub, owner: &Actor, thread: &ThreadId, text: &str) {
    owner_does(hub, owner, "thread.steer", serde_json::json!({ "thread": thread, "text": text })).await;
}

async fn stop(hub: &crate::Hub, owner: &Actor, thread: &ThreadId) {
    owner_does(hub, owner, "thread.interrupt", serde_json::json!({ "thread": thread })).await;
}

/// Ends the turn `thread` runs, as its node's end of it would.
async fn end_turn(hub: &crate::Hub, thread: &ThreadId, how: HowEnded) {
    let turn = row_of(hub, thread).await.turn;
    let id = format!("end-{thread}-{turn:?}");
    hub.record.hub(id, Command::HubTurnEnd(TurnEnd { thread: thread.clone(), turn, how, reason: Some("for the test".into()) })).await.unwrap();
}

/// A pulse still being read past its time is left out, and the turn goes:
/// and one given up on counts among those read at once until its reader is
/// done with it, so slow ones never take every shared reader.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_slow_pulse_is_left_out_of_a_turn_and_never_holds_every_reader() {
    let (hub, owner, dir) = hub_that_runs("slow-pulse").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let mut held = Vec::new();
    for n in 0..4 {
        let thread = resting_thread(&hub, &owner, &format!("Told {n}")).await;
        let gate = dispatch::prep_gate::hold_pulse(&thread);
        say(&hub, &owner, &thread, "go").await;
        node.started(&thread, 1).await;
        held.push((thread, gate));
    }
    let reads: usize = held.iter().map(|(_, gate)| gate.reads()).sum();
    assert_eq!(reads, 2, "two slow pulses at once, however many turns: the rest went without asking a reader");
    for (thread, _) in &held {
        assert_eq!(node.starts(thread).len(), 1);
    }
    let read = tokio::time::timeout(SOON, hub.record.read(|store| store.find::<Workspace>(WORKSPACE_KEY))).await;
    assert!(read.expect("a shared reader is free").unwrap().is_some());
    drop(held);
    stopped(hub, dir).await;
}

/// What a turn was prepared from changed as it was read: it is prepared
/// again, twice at most, then goes with what was read last; but what the
/// record says it runs on meanwhile is never passed over, that far along
/// either.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_is_prepared_again_for_what_changed_and_always_for_what_it_runs_on() {
    let (hub, owner, dir) = hub_that_runs("basis").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    for reasked in [false, true] {
        let thread = resting_thread(&hub, &owner, &format!("Changing {reasked}")).await;
        let gate = dispatch::prep_gate::hold(&thread);
        say(&hub, &owner, &thread, "go").await;
        for read in 1..=usize::from(PREP_AGAIN_MOST) + 1 {
            reading(&gate, read).await;
            assert!(node.starts(&thread).is_empty(), "read {read}: nothing sent of what changed");
            owner_does(&hub, &owner, "thread.rename", serde_json::json!({ "thread": thread, "title": format!("Changed {read}") })).await;
            if reasked && read == usize::from(PREP_AGAIN_MOST) + 1 {
                let turn = turn_of(&row_of(&hub, &thread).await);
                let started: Event = serde_json::from_value(serde_json::json!({
                    "seq": 2_000_000, "rev": hub.record.revision(), "at": 1_900_000_000_000i64, "actor": owner,
                    "cause": Cause::Command { id: "says-anew".into() }, "kind": EventKind::TurnStarted,
                    "row": { "kind": RowKind::Thread, "id": thread }, "detail": { "turn": turn, "harness": "b-harness" },
                }))
                .unwrap();
                tell(&hub, Msg::Events(vec![started]));
                preps(&hub).await;
            }
            gate.let_one_by();
        }
        if reasked {
            reading(&gate, usize::from(PREP_AGAIN_MOST) + 2).await;
            assert!(node.starts(&thread).is_empty(), "never what it was prepared with before");
            gate.let_one_by();
        }
        node.started(&thread, 1).await;
        node.caught_up(&hub).await;
        assert_eq!(gate.reads(), usize::from(PREP_AGAIN_MOST) + 1 + usize::from(reasked));
        assert_eq!(node.starts(&thread).len(), 1);
        let harness = node.last_start(&thread).and_then(|start| start.harness);
        assert_eq!(harness.as_deref(), Some(if reasked { "b-harness" } else { "a-harness" }));
    }

    // Unchanged, it is read once.
    let still = resting_thread(&hub, &owner, "Still").await;
    let gate = dispatch::prep_gate::hold(&still);
    gate.release();
    say(&hub, &owner, &still, "go").await;
    node.started(&still, 1).await;
    assert_eq!(gate.reads(), 1);
    stopped(hub, dir).await;
}

/// A machine paired to a place that is off, and connected, after a turn was
/// last read for: never sent that turn, though it was prepared again as
/// often as it may be for what changed, and knew nothing of the machine.
/// The turn waits, and a machine that takes work runs it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_machine_paired_to_a_place_that_is_off_is_never_sent_a_turn_prepared_before_it() {
    let (hub, owner, dir) = hub_that_runs("paired-off").await;
    // The turn runs at a place that is on and names no machine, so any
    // connected one may be picked for it: with every place off, the record
    // would hold it in its queue.
    for name in ["Anywhere", "Off machine"] {
        owner_does(&hub, &owner, "place.add", serde_json::json!({ "name": name, "where": "away", "at_once": 8, "when_full": { "then": "next" } })).await;
    }
    let places = hub.record.read(|store| store.all::<pill_proto::Place>()).await.unwrap();
    let place = places.into_iter().find(|place| place.name == "Off machine").unwrap().id;
    owner_does(&hub, &owner, "place.update", serde_json::json!({ "place": place, "state": "off" })).await;

    let thread = resting_thread(&hub, &owner, "Early").await;
    let gate = dispatch::prep_gate::hold(&thread);
    say(&hub, &owner, &thread, "go").await;
    let last = usize::from(PREP_AGAIN_MOST) + 1;
    for read in 1..last {
        reading(&gate, read).await;
        owner_does(&hub, &owner, "thread.rename", serde_json::json!({ "thread": thread, "title": format!("Changed {read}") })).await;
        gate.let_one_by();
    }
    reading(&gate, last).await;
    let off = StandIn::pair(&hub, &owner, "Off machine", "03", 1).await;
    let linked = hub.record.read(move |store| store.find::<pill_proto::Place>(place.as_str())).await.unwrap().unwrap();
    assert_eq!((linked.node.as_ref(), linked.state), (Some(&off.node), pill_proto::PlaceState::Off), "its place is off");
    gate.let_one_by();

    within("it is read for again, or sent", || async { (gate.reads() > last || !off.told(&thread).is_empty()).then_some(()) }).await;
    assert!(off.told(&thread).is_empty(), "sent to a machine whose place is off: {:?}", off.told(&thread));
    gate.release();
    off.caught_up(&hub).await;
    assert!(off.told(&thread).is_empty(), "nothing of it is sent there: {:?}", off.told(&thread));
    let row = row_of(&hub, &thread).await;
    assert_eq!((row.state, row.node.as_ref(), heads(&row)), (ThreadState::Running, None, vec!["go"]), "it waits, placed nowhere");

    let on = StandIn::pair(&hub, &owner, "On machine", "04", 2).await;
    on.started(&thread, 1).await;
    on.caught_up(&hub).await;
    assert_eq!(on.told(&thread), ["start go"]);
    assert!(off.told(&thread).is_empty());
    stopped(hub, dir).await;
}

/// The machine a turn was placed on paused, or its place switched off,
/// before the turn is handed: it is not sent there, but to the other
/// machine that takes work, once.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_placed_on_a_machine_paused_or_switched_off_since_goes_to_another() {
    for paused in [true, false] {
        let (hub, owner, dir) = hub_that_runs(&format!("placed-then-off-{paused}")).await;
        let (first, other) = two_machines(&hub, &owner).await;
        let thread = resting_thread(&hub, &owner, "Placed").await;
        let (reached, go) = hub.nodes.outbox().pause_at("dispatch:placed");
        say(&hub, &owner, &thread, "go").await;
        tokio::time::timeout(SOON, reached.notified()).await.expect("its turn is placed");
        if paused {
            owner_does(&hub, &owner, "node.pause", serde_json::json!({ "node": first.node })).await;
        } else {
            let places = hub.record.read(|store| store.all::<pill_proto::Place>()).await.unwrap();
            let place = places.into_iter().find(|place| place.node.as_ref() == Some(&first.node)).unwrap().id;
            owner_does(&hub, &owner, "place.update", serde_json::json!({ "place": place, "state": "off" })).await;
        }
        go.notify_one();
        other.started(&thread, 1).await;
        other.caught_up(&hub).await;
        first.caught_up(&hub).await;
        assert_eq!(other.told(&thread), ["start go"], "paused: {paused}");
        assert!(first.told(&thread).is_empty(), "paused: {paused}: {:?}", first.told(&thread));
        assert_eq!(row_of(&hub, &thread).await.node.as_ref(), Some(&other.node));
        stopped(hub, dir).await;
    }
}

/// A sandbox provider that answers no `create` until a file `refuse` is
/// beside its program, then takes that file and refuses it for good (its
/// key), the next `create` waiting for another: the target that names it,
/// and that file.
#[cfg(unix)]
async fn a_provider_that_refuses(hub: &crate::Hub, owner: &Actor, dir: &std::path::Path) -> (String, std::path::PathBuf) {
    a_provider_named(hub, owner, &dir.join("plugin"), "Mock Cloud").await
}

/// [`a_provider_that_refuses`], called `name`, its program in `here`.
#[cfg(unix)]
async fn a_provider_named(hub: &crate::Hub, owner: &Actor, here: &std::path::Path, name: &str) -> (String, std::path::PathBuf) {
    use std::os::unix::fs::PermissionsExt;
    const PROGRAM: &str = r#"#!/bin/sh
here=$(dirname "$0")
case "$1" in
describe) echo '{"api":1,"name":"Mock Cloud","create":["project","ttl","from","inbound","isolated"],"fields":{},"capabilities":{"endpoint":true,"resume":true}}' ;;
create) n=0; while [ ! -e "$here/refuse" ] && [ $n -lt 1200 ]; do sleep 0.05; n=$((n+1)); done; rm -f "$here/refuse"
  echo '{"error":{"code":"auth","message":"401 unauthorized: the key was refused"}}'; exit 1 ;;
list) echo '{"sandboxes":[],"next":null}' ;;
count) echo '{"active":0}' ;;
*) echo '{"error":{"code":"unsupported","message":"no"}}'; exit 3 ;;
esac
"#;
    std::fs::create_dir_all(here).unwrap();
    let program = here.join("pill-sandbox-mock");
    std::fs::write(&program, PROGRAM).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    owner_does(hub, owner, "sandbox_provider.add", serde_json::json!({ "kind": "custom", "plugin": program, "name": name, "fields": {}, "capabilities": { "endpoint": true, "resume": true } })).await;
    let provider = hub.record.read(|store| store.find::<Workspace>(WORKSPACE_KEY)).await.unwrap().unwrap().sandbox_providers.into_iter().find(|provider| provider.name == name).expect("the provider added").id;
    (format!("sandbox:{provider}"), here.join("refuse"))
}

/// What the member is told of turns of `thread` that could not start.
#[cfg(unix)]
async fn told_not_started(hub: &crate::Hub, thread: &ThreadId) -> Vec<String> {
    let of = thread.clone();
    let notices = hub.record.read(|store| store.all::<pill_proto::Notice>()).await.unwrap();
    notices.into_iter().filter(|notice| notice.thread.as_ref() == Some(&of) && notice.text.contains("could not start")).map(|notice| notice.text).collect()
}

/// `thread`, set to run in `target`'s cloud sandbox, that sandbox up: what
/// it is sent.
#[cfg(unix)]
async fn in_its_sandbox(hub: &crate::Hub, owner: &Actor, thread: &ThreadId, target: &str) -> StandIn {
    owner_does(hub, owner, "thread.set_target", serde_json::json!({ "thread": thread, "target": target })).await;
    its_sandbox_is_up(hub, thread, target)
}

/// `thread`'s cloud sandbox at `target`, up: what it is sent.
#[cfg(unix)]
fn its_sandbox_is_up(hub: &crate::Hub, thread: &ThreadId, target: &str) -> StandIn {
    use crate::sandbox_links::{Binding, BindingState};
    let link: NodeId = pill_proto::IdGen::new().id(70);
    hub.sandbox_links.put_live_for_tests(&Binding {
        thread: thread.clone(),
        provider: target.trim_start_matches("sandbox:").parse().unwrap(),
        sandbox_id: "sb-1".into(),
        link: link.clone(),
        state: BindingState::Running,
        isolated: true,
        closed: false,
        fresh: false,
        workspace: "/home/pill/work/thread".into(),
        inbound: "private".into(),
        last_active_at: 1,
        created_at: 1,
        secret_key: format!("sandbox_thread:{thread}"),
    });
    StandIn::attach(hub, link, 9)
}

/// A turn placed in its thread's cloud sandbox as the thread is set to run on
/// a machine: refused by the record, it is placed again by itself and runs on
/// that machine, never said to have failed, nothing of it sent to the sandbox.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_moved_off_its_sandbox_as_it_is_placed_runs_where_it_moved() {
    let (hub, owner, dir) = hub_that_runs("moved-off-sandbox").await;
    let desk = StandIn::connect(&hub, &owner, 1).await;
    let (target, _) = a_provider_that_refuses(&hub, &owner, &dir).await;
    let thread = resting_thread(&hub, &owner, "Moved").await;
    let boxed = in_its_sandbox(&hub, &owner, &thread, &target).await;
    let (reached, go) = hub.nodes.outbox().pause_at("dispatch:placed");
    say(&hub, &owner, &thread, "go").await;
    tokio::time::timeout(SOON, reached.notified()).await.expect("its turn is placed");
    let refused = turn_of(&row_of(&hub, &thread).await);
    owner_does(&hub, &owner, "thread.set_target", serde_json::json!({ "thread": thread, "target": format!("node:{}", desk.node) })).await;
    go.notify_one();

    desk.started(&thread, 1).await;
    desk.caught_up(&hub).await;
    assert_eq!(desk.told(&thread), ["start go"]);
    assert!(boxed.told(&thread).is_empty(), "{:?}", boxed.told(&thread));
    let row = row_of(&hub, &thread).await;
    assert_eq!((row.state, row.node.as_ref(), row.turn_in_sandbox), (ThreadState::Running, Some(&desk.node), false));
    let last = row.last_turn.as_ref().expect("the turn refused is over");
    assert_eq!((last.turn.to_string(), last.how, last.reason.as_deref()), (refused, HowEnded::Interrupted, Some(pill_record::MOVED_OFF_SANDBOX)));
    assert!(told_not_started(&hub, &thread).await.is_empty(), "nothing failed, so nothing is said");
    stopped(hub, dir).await;
}

/// A turn placed in one provider's sandbox as its thread is set to run in
/// another's: refused the same, and placed again by itself in that one, with
/// what it has there, never said to have failed. One set to `sandbox:auto`,
/// which allows the first still, goes on there, started once.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_set_to_another_providers_sandbox_as_it_is_placed_runs_there() {
    for moved in [true, false] {
        let (hub, owner, dir) = hub_that_runs(&format!("moved-sandboxes-{moved}")).await;
        let (first, _) = a_provider_named(&hub, &owner, &dir.join("first"), "First Cloud").await;
        let (second, _) = a_provider_named(&hub, &owner, &dir.join("second"), "Second Cloud").await;
        let thread = resting_thread(&hub, &owner, "Moved").await;
        let from = in_its_sandbox(&hub, &owner, &thread, &first).await;
        let (reached, go) = hub.nodes.outbox().pause_at("dispatch:placed");
        say(&hub, &owner, &thread, "go").await;
        tokio::time::timeout(SOON, reached.notified()).await.expect("its turn is placed");
        let placed = turn_of(&row_of(&hub, &thread).await);
        let to = if moved {
            in_its_sandbox(&hub, &owner, &thread, &second).await
        } else {
            owner_does(&hub, &owner, "thread.set_target", serde_json::json!({ "thread": thread, "target": "sandbox:auto" })).await;
            StandIn { node: from.node.clone(), frames: from.frames.clone() }
        };
        go.notify_one();

        to.started(&thread, 1).await;
        to.caught_up(&hub).await;
        assert_eq!(to.told(&thread), ["start go"], "moved: {moved}");
        let row = row_of(&hub, &thread).await;
        let runs_in = if moved { &second } else { &first };
        assert_eq!((row.state, row.turn_sandbox_provider.map(|provider| format!("sandbox:{provider}")).as_ref()), (ThreadState::Running, Some(runs_in)), "moved: {moved}");
        assert!(told_not_started(&hub, &thread).await.is_empty(), "moved: {moved}");
        if moved {
            assert!(from.told(&thread).is_empty(), "{:?}", from.told(&thread));
            let last = row.last_turn.as_ref().expect("the turn refused is over");
            assert_eq!((last.turn.to_string(), last.how, last.reason.as_deref()), (placed, HowEnded::Interrupted, Some(pill_record::MOVED_OFF_SANDBOX)));
        } else {
            assert_eq!(row.turn.as_ref().map(ToString::to_string), Some(placed), "the same turn");
        }
        stopped(hub, dir).await;
    }
}

/// A turn held after a limit and run again with its own message, which left
/// the queue on the first try, is not placed again quietly where its thread is
/// moved off the sandbox it was let into for that: it has tries of its own. It
/// fails, saying why, its message put back, never lost, and that runs where
/// the thread is now.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_held_turn_run_again_as_its_thread_is_moved_off_its_sandbox_is_refused() {
    let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
    let quick = |config: &mut crate::Config| (config.retry_ms, config.retry_least_ms, config.retry_most_ms) = (300, 200, 600);
    let (hub, owner, dir) = hub_that_runs_with("moved-off-held", "a-harness", clock, quick).await;
    let desk = StandIn::connect(&hub, &owner, 1).await;
    let (target, _) = a_provider_that_refuses(&hub, &owner, &dir).await;
    let thread = resting_thread(&hub, &owner, "Held").await;
    say(&hub, &owner, &thread, "go").await;
    let first = desk.started(&thread, 1).await;
    desk.answers(&hub, &first, None);
    marks(&hub, &desk, &thread, 1, begun()).await;
    // Set to run in a sandbox while its first try runs on the machine: its
    // run again is let into that one, and set back as it is placed there.
    let boxed = in_its_sandbox(&hub, &owner, &thread, &target).await;
    let (reached, go) = hub.nodes.outbox().pause_at("dispatch:placed");
    let limited = TurnMark::Ended { outcome: TurnOutcome::Failed, error: Some("429 Too Many Requests".into()), how: None, grant: None, prompt_persisted: false, turn_id: None };
    marks(&hub, &desk, &thread, 2, limited).await;
    tokio::time::timeout(SOON, reached.notified()).await.expect("it is run again, and placed");
    let again = turn_of(&row_of(&hub, &thread).await);
    owner_does(&hub, &owner, "thread.set_target", serde_json::json!({ "thread": thread, "target": format!("node:{}", desk.node) })).await;
    go.notify_one();

    let last = within("the run again is over", || async { row_of(&hub, &thread).await.last_turn.filter(|last| last.turn.to_string() == again) }).await;
    assert_eq!((last.how, last.reason.as_deref()), (HowEnded::Failed, Some(pill_record::MOVED_OFF_SANDBOX)), "never the quiet retry");
    within("the member is told", || async { told_not_started(&hub, &thread).await.pop() }).await;
    desk.started(&thread, 2).await;
    desk.caught_up(&hub).await;
    assert_eq!(desk.told(&thread), ["start go", "start go"], "its message, put back, runs there");
    assert!(boxed.told(&thread).is_empty(), "{:?}", boxed.told(&thread));
    stopped(hub, dir).await;
}

/// Refused so a second time for the same message (set back to its sandbox,
/// and off it again as it was placed there), the turn fails, saying why: it
/// is not placed again by itself without end. The member's move then lets it
/// go, as any refusal's, and it runs once.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_moved_off_its_sandbox_twice_is_refused() {
    let (hub, owner, dir) = hub_that_runs("moved-off-sandbox-twice").await;
    let desk = StandIn::connect(&hub, &owner, 1).await;
    let (target, _) = a_provider_that_refuses(&hub, &owner, &dir).await;
    let thread = resting_thread(&hub, &owner, "Moved twice").await;
    let boxed = in_its_sandbox(&hub, &owner, &thread, &target).await;
    let to = |target: String| owner_does(&hub, &owner, "thread.set_target", serde_json::json!({ "thread": thread, "target": target }));
    let on_desk = format!("node:{}", desk.node);
    let (reached, go) = hub.nodes.outbox().pause_at("dispatch:placed");
    say(&hub, &owner, &thread, "go").await;
    tokio::time::timeout(SOON, reached.notified()).await.expect("its turn is placed");
    to(on_desk.clone()).await;
    let gate = dispatch::prep_gate::hold(&thread);
    go.notify_one();

    // Tried again by itself: back in its sandbox by then, and moved off.
    reading(&gate, 1).await;
    let again = turn_of(&row_of(&hub, &thread).await);
    to(target).await;
    let (reached, go) = hub.nodes.outbox().pause_at("dispatch:placed");
    gate.release();
    tokio::time::timeout(SOON, reached.notified()).await.expect("it is placed again");
    assert_eq!(turn_of(&row_of(&hub, &thread).await), again, "the premise: the same try");
    to(on_desk).await;
    go.notify_one();

    desk.started(&thread, 1).await;
    desk.caught_up(&hub).await;
    assert_eq!(desk.told(&thread), ["start go"]);
    assert!(boxed.told(&thread).is_empty(), "{:?}", boxed.told(&thread));
    let row = row_of(&hub, &thread).await;
    let last = row.last_turn.as_ref().expect("the turn refused is over");
    assert_eq!((last.turn.to_string(), last.how, last.reason.as_deref()), (again, HowEnded::Failed, Some(pill_record::MOVED_OFF_SANDBOX)));
    stopped(hub, dir).await;
}

/// `thread`'s turn waits for its cloud sandbox to be made.
#[cfg(unix)]
async fn waits_for_its_sandbox(hub: &crate::Hub, thread: &ThreadId) {
    within("its sandbox is being made", || async { row_of(hub, thread).await.sandbox_status.map(drop) }).await;
}

/// A turn in a cloud sandbox has it made while its optional context is still
/// being read, and what was read for it is what it is handed with once that
/// sandbox is up: the hub's own word that it waits is no reason to read it
/// all again. Anything else that changed meanwhile is, a rule or another
/// project's wall among it, which move no row of the thread's own.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_was_read_for_a_turn_is_used_once_its_sandbox_is_up() {
    for (name, reads) in [("same", 1), ("renamed", 2), ("rule", 2), ("sealed", 2)] {
        let (hub, owner, dir) = hub_that_runs(&format!("sandbox-kept-prep-{name}")).await;
        let (target, refuse) = a_provider_that_refuses(&hub, &owner, &dir).await;
        let thread = resting_thread(&hub, &owner, "Boots").await;
        let (other, wall) = ("prj_01JD0000000000000000000002", "cmp_01JD0000000000000000000001");
        owner_does(&hub, &owner, "project.create", serde_json::json!({ "id": other, "name": "Another" })).await;
        owner_does(&hub, &owner, "compartment.create", serde_json::json!({ "id": wall, "name": "Walled", "sealed": true })).await;
        owner_does(&hub, &owner, "thread.set_target", serde_json::json!({ "thread": thread, "target": target })).await;
        let gate = dispatch::prep_gate::hold(&thread);
        gate.release();
        dispatch::prep_gate::wait_out(&thread);
        let pulse = dispatch::prep_gate::hold_pulse(&thread);

        say(&hub, &owner, &thread, "go").await;
        reading(&pulse, 1).await;
        within("its sandbox is being made", || async { hub.sandbox_links.wake_under_way(&thread) }).await;
        // Making the other project starts a thread of its own, which may
        // still be being prepared: this one alone, once that is done.
        within("it alone is still being prepared", || async { (preps(&hub).await.1 == std::slice::from_ref(&thread)).then_some(()) }).await;
        pulse.release();
        waits_for_its_sandbox(&hub, &thread).await;
        within("its provider is asked to make it", || async { hub.sandbox_links.binding(&thread).map(drop) }).await;
        hub.settle().await;
        assert_eq!(gate.reads(), 1, "{name}: read once");
        match name {
            "renamed" => owner_does(&hub, &owner, "thread.rename", serde_json::json!({ "thread": thread, "title": "Renamed" })).await,
            "rule" => owner_does(&hub, &owner, "rule.add", serde_json::json!({ "scope": { "kind": "workspace" }, "text": "Ship on Tuesdays only." })).await,
            "sealed" => owner_does(&hub, &owner, "project.set_compartment", serde_json::json!({ "project": other, "compartment": wall })).await,
            _ => {}
        }
        hub.settle().await;
        assert_eq!(gate.reads(), 1, "{name}: not read again before its sandbox is up");

        let boxed = its_sandbox_is_up(&hub, &thread, &target);
        tell(&hub, Msg::SandboxReady { thread: thread.clone() });
        boxed.started(&thread, 1).await;
        boxed.caught_up(&hub).await;
        assert_eq!(boxed.told(&thread), ["start go"], "{name}: sent once");
        assert_eq!(gate.reads(), reads, "{name}: read again only for what changed");
        assert_eq!(row_of(&hub, &thread).await.sandbox_status, None, "{name}: it waits no more");
        std::fs::write(&refuse, "").unwrap();
        stopped(hub, dir).await;
    }
}

/// What was read for a turn that waits for its sandbox is that turn's alone:
/// stopped, the thread's next message is read for anew.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_was_read_for_a_turn_stopped_as_its_sandbox_boots_is_never_the_nexts() {
    let (hub, owner, dir) = hub_that_runs("sandbox-kept-prep-stopped").await;
    let (target, refuse) = a_provider_that_refuses(&hub, &owner, &dir).await;
    let thread = resting_thread(&hub, &owner, "Stopped").await;
    owner_does(&hub, &owner, "thread.set_target", serde_json::json!({ "thread": thread, "target": target })).await;
    let gate = dispatch::prep_gate::hold(&thread);
    gate.release();
    say(&hub, &owner, &thread, "first").await;
    waits_for_its_sandbox(&hub, &thread).await;
    stop(&hub, &owner, &thread).await;
    within("its turn is over", || async { row_of(&hub, &thread).await.turn.is_none().then_some(()) }).await;
    let before = gate.reads();

    say(&hub, &owner, &thread, "second").await;
    waits_for_its_sandbox(&hub, &thread).await;
    let boxed = its_sandbox_is_up(&hub, &thread, &target);
    tell(&hub, Msg::SandboxReady { thread: thread.clone() });
    boxed.started(&thread, 1).await;
    boxed.caught_up(&hub).await;
    assert_eq!(boxed.told(&thread), ["start second"]);
    assert_eq!(gate.reads(), before + 1, "read for anew, once");
    std::fs::write(&refuse, "").unwrap();
    stopped(hub, dir).await;
}

/// Where a turn may run changes (a place added) while its sandbox is being
/// made, and its provider then refuses to make it, for good: that is said at
/// once. The turn was not placed again meanwhile, which would have said its
/// sandbox is being made ready over the refusal, and tried it once more.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sandbox_refused_for_good_as_places_change_is_said_at_once() {
    let (hub, owner, dir) = hub_that_runs("sandbox-refused-places-change").await;
    let (target, refuse) = a_provider_that_refuses(&hub, &owner, &dir).await;
    let thread = resting_thread(&hub, &owner, "Refused").await;
    let later = resting_thread(&hub, &owner, "Later").await;
    owner_does(&hub, &owner, "thread.set_target", serde_json::json!({ "thread": thread, "target": target })).await;
    let gate = dispatch::prep_gate::hold(&thread);
    say(&hub, &owner, &thread, "go").await;
    reading(&gate, 1).await;
    gate.let_one_by();
    waits_for_its_sandbox(&hub, &thread).await;

    // Taken up by the time what comes after it is: were the turn placed
    // again, it would be held on its reader as the refusal comes, and say
    // that its sandbox is being made ready once let by.
    let after = dispatch::prep_gate::hold(&later);
    owner_does(&hub, &owner, "place.add", serde_json::json!({ "name": "Anywhere", "where": "away", "at_once": 8, "when_full": { "then": "next" } })).await;
    say(&hub, &owner, &later, "go").await;
    reading(&after, 1).await;
    std::fs::write(&refuse, "").unwrap();
    within("its provider refuses", || async { (!refuse.exists() && hub.sandbox_links.binding(&thread).is_none()).then_some(()) }).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    preps(&hub).await;
    gate.release();

    let row = within("its turn ends, refused", || async { Some(row_of(&hub, &thread).await).filter(|row| row.turn.is_none()) }).await;
    let last = row.last_turn.as_ref().expect("a turn ended");
    assert_eq!(last.how, HowEnded::Failed, "{last:?}");
    assert!(last.reason.as_deref().is_some_and(|why| why.contains("401 unauthorized")), "{last:?}");
    assert_eq!(heads(&row), ["go"], "its message is still queued");
    assert!(hub.transcripts.view(&thread).is_none_or(|view| view.pending_recovery.is_none()), "never parked to be tried again");
    assert_eq!(gate.reads(), 1, "placed once");
    after.release();
    stopped(hub, dir).await;
}

/// A sandbox asked for as its turn is prepared, and refused for good before
/// that turn is placed to wait for it: that refusal is what the turn ends
/// by, once placed. Said as it came it would find no turn waiting, and be
/// lost: the provider would be asked a second time for the same message.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sandbox_refused_while_its_turn_is_prepared_is_said_as_it_is_placed() {
    let (hub, owner, dir) = hub_that_runs("sandbox-refused-in-prep").await;
    let (target, refuse) = a_provider_that_refuses(&hub, &owner, &dir).await;
    let thread = resting_thread(&hub, &owner, "Refused early").await;
    owner_does(&hub, &owner, "thread.set_target", serde_json::json!({ "thread": thread, "target": target })).await;
    dispatch::prep_gate::wait_out(&thread);
    let pulse = dispatch::prep_gate::hold_pulse(&thread);
    say(&hub, &owner, &thread, "go").await;
    reading(&pulse, 1).await;
    within("its sandbox is being made", || async { hub.sandbox_links.wake_under_way(&thread) }).await;

    // Refused, and over, as the turn is still being prepared.
    std::fs::write(&refuse, "").unwrap();
    within("its provider refuses", || async { (!refuse.exists() && hub.sandbox_links.wake_under_way(&thread).is_none()).then_some(()) }).await;
    // Behind that refusal, had the runner been told it. Never `settle`, which
    // waits for the turn held here to be prepared.
    assert!(preps(&hub).await.1.contains(&thread), "the premise: its turn is still being prepared");
    let row = row_of(&hub, &thread).await;
    assert!(row.turn.is_some() && row.last_turn.is_none(), "the premise: its turn is not over: {row:?}");
    pulse.release();

    let row = within("its turn ends, refused", || async { Some(row_of(&hub, &thread).await).filter(|row| row.turn.is_none()) }).await;
    let last = row.last_turn.as_ref().expect("a turn ended");
    assert_eq!(last.how, HowEnded::Failed, "{last:?}");
    assert!(last.reason.as_deref().is_some_and(|why| why.contains("401 unauthorized")), "{last:?}");
    assert_eq!(heads(&row), ["go"], "its message is still queued");
    assert!(hub.transcripts.view(&thread).is_none_or(|view| view.pending_recovery.is_none()), "never parked to be tried again");
    assert!(hub.sandbox_links.wake_under_way(&thread).is_none(), "its provider is asked no second time");
    stopped(hub, dir).await;
}

/// A message parked as the machine holding its repository's token was away,
/// whose next try finds that token refused (its machine back, not signed
/// in), or no reason for its want: let go and said then, once, its message
/// queued still, never parked again until its time to live.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_message_parked_for_an_away_token_is_let_go_as_that_token_is_refused() {
    let seeding = |note: &str| format!("https://github.com/acme/web.git could not be seeded: its clone failed{note}: fatal: could not read Username for 'https://github.com': terminal prompts disabled");
    for (name, note) in [("profile", " (github profile work is not given to this project where this runs, or is not signed in)"), ("bare", "")] {
        let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
        let quick = |config: &mut crate::Config| (config.sandbox_wake_retry_ms, config.crash_resume_ms) = (50, 50);
        let (hub, owner, dir) = hub_that_runs_with(&format!("parked-then-refused-{name}"), "a-harness", clock.clone(), quick).await;
        let (target, _) = a_provider_that_refuses(&hub, &owner, &dir).await;
        let thread = resting_thread(&hub, &owner, "Seeded").await;
        owner_does(&hub, &owner, "thread.set_target", serde_json::json!({ "thread": thread, "target": target })).await;
        let parked = || hub.transcripts.view(&thread).and_then(|view| view.pending_recovery).is_some_and(|pending| pending.parked && pending.unstarted);

        say(&hub, &owner, &thread, "go").await;
        waits_for_its_sandbox(&hub, &thread).await;
        let first = turn_of(&row_of(&hub, &thread).await);
        // Its next try waits from a later time, as any does: a turn's end is
        // recorded by when it began to wait. Its sandbox is said to be made
        // before that wait begins, so the runner is done with both first.
        hub.settle().await;
        clock.advance(1_000);
        // Its provider answers nothing, so each try waits for this one wake.
        let wake = hub.sandbox_links.wake_under_way(&thread).expect("its sandbox is being made");
        tell(&hub, Msg::SandboxFailed { thread: thread.clone(), wake, why: seeding(" (the laptop is away)") });
        within("its message is parked", || async { parked().then_some(()) }).await;
        assert!(told_not_started(&hub, &thread).await.is_empty(), "{name}: nothing is said while it waits");

        // Woken for again by itself: refused as that try waits for its
        // sandbox (told before it does, nothing takes it).
        let refused = seeding(note);
        within("it is let go", || async {
            tell(&hub, Msg::SandboxFailed { thread: thread.clone(), wake, why: refused.clone() });
            hub.settle().await;
            (!parked()).then_some(())
        })
        .await;
        let told = within("the member is told", || async { Some(told_not_started(&hub, &thread).await).filter(|told| !told.is_empty()) }).await;
        assert!(told.len() == 1 && told[0].contains(&refused), "{name}: {told:?}");
        // Several waits on: tried no more, and said no more.
        tokio::time::sleep(Duration::from_millis(400)).await;
        hub.settle().await;
        let row = row_of(&hub, &thread).await;
        let last = row.last_turn.as_ref().expect("a turn ended");
        assert_eq!((row.turn.as_ref(), last.how, heads(&row)), (None, HowEnded::Failed, vec!["go"]), "{name}");
        assert_ne!(last.turn.to_string(), first, "{name}: the premise: it was tried again");
        assert!(!parked() && told_not_started(&hub, &thread).await.len() == 1, "{name}");
        stopped(hub, dir).await;
    }
}

/// A sandbox said to be updating is said so of the turn that waits for it,
/// and of nothing else: not of a thread with no turn waiting for one, nor,
/// come late, once the turn waits for its sandbox no more.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sandbox_said_to_be_updating_is_said_of_the_turn_that_waits_for_it_alone() {
    let (hub, owner, dir) = hub_that_runs("sandbox-status-updating").await;
    let (target, refuse) = a_provider_that_refuses(&hub, &owner, &dir).await;
    let desk = StandIn::pair(&hub, &owner, "Desk", "03", 1).await;
    owner_does(&hub, &owner, "node.pause", serde_json::json!({ "node": desk.node })).await;
    let thread = resting_thread(&hub, &owner, "Updated").await;
    owner_does(&hub, &owner, "thread.set_target", serde_json::json!({ "thread": thread, "target": target })).await;
    let updating = || Msg::SandboxStatus { thread: thread.clone(), status: pill_proto::SandboxReadying::Updating };

    // At rest: woken for no turn.
    tell(&hub, updating());
    hub.settle().await;
    assert_eq!(row_of(&hub, &thread).await.sandbox_status, None, "no turn waits for it");

    say(&hub, &owner, &thread, "go").await;
    waits_for_its_sandbox(&hub, &thread).await;
    // The task that makes it says `Starting` once more, off the runner's
    // loop, before it keeps the binding: waited for and dealt with, so it
    // never comes after the `Updating` told here.
    within("its provider is asked to make it", || async { hub.sandbox_links.binding(&thread).map(drop) }).await;
    hub.settle().await;
    assert_eq!(row_of(&hub, &thread).await.sandbox_status, Some(pill_proto::SandboxReadying::Starting));
    tell(&hub, updating());
    hub.settle().await;
    let row = row_of(&hub, &thread).await;
    assert_eq!((row.state, row.sandbox_status), (ThreadState::Running, Some(pill_proto::SandboxReadying::Updating)));

    // Moved off its sandbox, which is still being updated: said late.
    owner_does(&hub, &owner, "thread.set_target", serde_json::json!({ "thread": thread, "target": format!("node:{}", desk.node) })).await;
    within("it waits for no sandbox", || async { Some(row_of(&hub, &thread).await).filter(|row| row.sandbox_status.is_none()) }).await;
    tell(&hub, updating());
    hub.settle().await;
    let row = row_of(&hub, &thread).await;
    assert_eq!((row.state, row.sandbox_status), (ThreadState::Running, None), "it waits for the machine");
    std::fs::write(&refuse, "").unwrap();
    stopped(hub, dir).await;
}

/// A turn whose sandbox is being made is moved to a machine that is paused:
/// it waits for that machine, no longer for a sandbox, and runs there as it
/// is resumed.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_moved_off_its_sandbox_to_a_paused_machine_runs_once_that_is_resumed() {
    let (hub, owner, dir) = hub_that_runs("sandbox-moved-to-paused").await;
    let (target, refuse) = a_provider_that_refuses(&hub, &owner, &dir).await;
    let desk = StandIn::pair(&hub, &owner, "Desk", "03", 1).await;
    owner_does(&hub, &owner, "node.pause", serde_json::json!({ "node": desk.node })).await;
    let thread = resting_thread(&hub, &owner, "Moved").await;
    owner_does(&hub, &owner, "thread.set_target", serde_json::json!({ "thread": thread, "target": target })).await;
    say(&hub, &owner, &thread, "go").await;
    waits_for_its_sandbox(&hub, &thread).await;

    owner_does(&hub, &owner, "thread.set_target", serde_json::json!({ "thread": thread, "target": format!("node:{}", desk.node) })).await;
    let row = within("it waits for no sandbox", || async { Some(row_of(&hub, &thread).await).filter(|row| row.sandbox_status.is_none()) }).await;
    assert_eq!((row.state, heads(&row)), (ThreadState::Running, vec!["go"]), "it waits for the machine");
    assert!(desk.told(&thread).is_empty(), "{:?}", desk.told(&thread));

    owner_does(&hub, &owner, "node.resume", serde_json::json!({ "node": desk.node })).await;
    desk.started(&thread, 1).await;
    std::fs::write(&refuse, "").unwrap();
    desk.caught_up(&hub).await;
    assert_eq!(desk.told(&thread), ["start go"]);
    stopped(hub, dir).await;
}

/// `thread`'s sandbox, being made, is refused by its provider for good
/// (`refuse`), and the runner has heard of it.
#[cfg(unix)]
async fn refused_late(hub: &crate::Hub, thread: &ThreadId, refuse: &std::path::Path) {
    let wake = hub.sandbox_links.wake_under_way(thread).expect("its sandbox is being made");
    std::fs::write(refuse, "").unwrap();
    within("its provider refuses", || async { (hub.sandbox_links.wake_under_way(thread) != Some(wake)).then_some(()) }).await;
    // Told right after that wake is over.
    tokio::time::sleep(Duration::from_millis(100)).await;
    preps(hub).await;
}

/// A turn whose sandbox is being made is moved to a machine that is paused,
/// and that sandbox then cannot be made, for want of room or refused for
/// good: neither is the turn's any more, which waits on for the machine and
/// runs there as it is resumed.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_late_failure_of_a_sandbox_its_turn_was_moved_off_ends_no_turn() {
    let (hub, owner, dir) = hub_that_runs("sandbox-refused-after-move").await;
    let (target, refuse) = a_provider_that_refuses(&hub, &owner, &dir).await;
    let desk = StandIn::pair(&hub, &owner, "Desk", "03", 1).await;
    owner_does(&hub, &owner, "node.pause", serde_json::json!({ "node": desk.node })).await;
    let thread = resting_thread(&hub, &owner, "Moved").await;
    owner_does(&hub, &owner, "thread.set_target", serde_json::json!({ "thread": thread, "target": target })).await;
    say(&hub, &owner, &thread, "go").await;
    waits_for_its_sandbox(&hub, &thread).await;
    let turn = turn_of(&row_of(&hub, &thread).await);
    owner_does(&hub, &owner, "thread.set_target", serde_json::json!({ "thread": thread, "target": format!("node:{}", desk.node) })).await;
    within("it waits for no sandbox", || async { Some(row_of(&hub, &thread).await).filter(|row| row.sandbox_status.is_none()) }).await;
    hub.settle().await;

    let wake = hub.sandbox_links.wake_under_way(&thread).expect("its sandbox is still being made");
    tell(&hub, Msg::SandboxFull { thread: thread.clone(), wake, provider: None, limits: vec![None], why: "no more may be awake".into() });
    preps(&hub).await;
    let row = row_of(&hub, &thread).await;
    assert_eq!((row.state, turn_of(&row)), (ThreadState::Running, turn.clone()), "no room for it is not waited for");

    refused_late(&hub, &thread, &refuse).await;
    let row = row_of(&hub, &thread).await;
    assert_eq!((row.state, turn_of(&row), heads(&row)), (ThreadState::Running, turn, vec!["go"]), "it waits for the machine");
    assert!(told_not_started(&hub, &thread).await.is_empty());

    owner_does(&hub, &owner, "node.resume", serde_json::json!({ "node": desk.node })).await;
    desk.started(&thread, 1).await;
    desk.caught_up(&hub).await;
    assert_eq!(desk.told(&thread), ["start go"]);
    stopped(hub, dir).await;
}

/// That refusal come while the moved turn is still being prepared for the
/// machine, not yet placed there: not its own either, then or a moment
/// later.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sandbox_refused_as_its_turn_is_prepared_to_move_off_it_ends_no_turn() {
    let (hub, owner, dir) = hub_that_runs("sandbox-refused-in-move").await;
    let (target, refuse) = a_provider_that_refuses(&hub, &owner, &dir).await;
    let desk = StandIn::pair(&hub, &owner, "Desk", "03", 1).await;
    owner_does(&hub, &owner, "node.pause", serde_json::json!({ "node": desk.node })).await;
    let thread = resting_thread(&hub, &owner, "Moving").await;
    owner_does(&hub, &owner, "thread.set_target", serde_json::json!({ "thread": thread, "target": target })).await;
    say(&hub, &owner, &thread, "go").await;
    waits_for_its_sandbox(&hub, &thread).await;
    let turn = turn_of(&row_of(&hub, &thread).await);

    let gate = dispatch::prep_gate::hold(&thread);
    owner_does(&hub, &owner, "thread.set_target", serde_json::json!({ "thread": thread, "target": format!("node:{}", desk.node) })).await;
    reading(&gate, 1).await;
    refused_late(&hub, &thread, &refuse).await;
    gate.release();
    within("it waits for no sandbox", || async { Some(row_of(&hub, &thread).await).filter(|row| row.sandbox_status.is_none()) }).await;
    // Past when a wait whose turn was being prepared is looked at again.
    tokio::time::sleep(Duration::from_millis(600)).await;
    hub.settle().await;
    let row = row_of(&hub, &thread).await;
    assert_eq!((row.state, turn_of(&row), heads(&row)), (ThreadState::Running, turn, vec!["go"]), "it waits for the machine");

    owner_does(&hub, &owner, "node.resume", serde_json::json!({ "node": desk.node })).await;
    desk.started(&thread, 1).await;
    desk.caught_up(&hub).await;
    assert_eq!(desk.told(&thread), ["start go"]);
    stopped(hub, dir).await;
}

/// A turn moved off its sandbox to a paused machine, then to another
/// provider's sandbox, all while the first is still being made: the first
/// one's refusal, or want of room, is not its own, and its sandbox is made at
/// the other then, whose refusal is.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_moved_on_to_another_providers_sandbox_fails_with_that_ones_refusal_alone() {
    let (hub, owner, dir) = hub_that_runs("sandbox-refused-moved-on").await;
    let (first, refuse_first) = a_provider_that_refuses(&hub, &owner, &dir).await;
    let (other, refuse_other) = a_provider_named(&hub, &owner, &dir.join("other"), "Other Cloud").await;
    let desk = StandIn::pair(&hub, &owner, "Desk", "03", 1).await;
    owner_does(&hub, &owner, "node.pause", serde_json::json!({ "node": desk.node })).await;
    let thread = resting_thread(&hub, &owner, "Moved on").await;
    let made_at = |target: &str| hub.sandbox_links.binding(&thread).filter(|made| format!("sandbox:{}", made.provider) == target).map(drop);
    owner_does(&hub, &owner, "thread.set_target", serde_json::json!({ "thread": thread, "target": first })).await;
    say(&hub, &owner, &thread, "go").await;
    waits_for_its_sandbox(&hub, &thread).await;
    within("the first is asked to make it", || async { made_at(&first) }).await;
    let turn = turn_of(&row_of(&hub, &thread).await);
    owner_does(&hub, &owner, "thread.set_target", serde_json::json!({ "thread": thread, "target": format!("node:{}", desk.node) })).await;
    within("it waits for no sandbox", || async { Some(row_of(&hub, &thread).await).filter(|row| row.sandbox_status.is_none()) }).await;
    owner_does(&hub, &owner, "thread.set_target", serde_json::json!({ "thread": thread, "target": other })).await;
    waits_for_its_sandbox(&hub, &thread).await;
    hub.settle().await;

    let wake = hub.sandbox_links.wake_under_way(&thread).expect("the first's is still being made");
    tell(&hub, Msg::SandboxFull { thread: thread.clone(), wake, provider: None, limits: vec![None], why: "no more may be awake".into() });
    preps(&hub).await;
    hub.settle().await;
    let row = row_of(&hub, &thread).await;
    assert_eq!((row.state, turn_of(&row)), (ThreadState::Running, turn.clone()), "no room at the first is not waited for");

    refused_late(&hub, &thread, &refuse_first).await;
    within("the other is asked to make it", || async { made_at(&other) }).await;
    let row = row_of(&hub, &thread).await;
    assert_eq!((row.state, turn_of(&row), heads(&row)), (ThreadState::Running, turn.clone(), vec!["go"]), "it waits for the other's");

    std::fs::write(&refuse_other, "").unwrap();
    let row = within("its turn ends, refused", || async { Some(row_of(&hub, &thread).await).filter(|row| row.turn.is_none()) }).await;
    let last = row.last_turn.as_ref().expect("a turn ended");
    assert_eq!((last.turn.to_string(), last.how), (turn, HowEnded::Failed));
    assert!(last.reason.as_deref().is_some_and(|why| why.contains("401 unauthorized")), "{last:?}");
    assert!(desk.told(&thread).is_empty(), "{:?}", desk.told(&thread));
    stopped(hub, dir).await;
}

/// The machines `One` and `Two`, connected: the one a turn that may run on
/// either is placed on, then the other. Of two as busy as each other, that
/// is the one whose id is first.
async fn two_machines(hub: &crate::Hub, owner: &Actor) -> (StandIn, StandIn) {
    let one = StandIn::pair(hub, owner, "One", "03", 1).await;
    let two = StandIn::pair(hub, owner, "Two", "04", 2).await;
    hub.settle().await;
    if one.node < two.node { (one, two) } else { (two, one) }
}

/// A machine that stops taking work from other places once a turn another
/// thread started was placed on it: the turn goes to the other machine,
/// once.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_a_thread_started_goes_past_a_machine_closed_to_other_places_since_it_was_placed() {
    let (hub, owner, dir) = hub_that_runs("placed-then-closed").await;
    let (first, other) = two_machines(&hub, &owner).await;
    let starter = resting_thread(&hub, &owner, "Starter").await;
    let thread = resting_thread(&hub, &Actor::Thread { thread: starter }, "Started").await;
    let (reached, go) = hub.nodes.outbox().pause_at("dispatch:placed");
    say(&hub, &owner, &thread, "go").await;
    tokio::time::timeout(SOON, reached.notified()).await.expect("its turn is placed");
    owner_does(&hub, &owner, "node.remote_commands_configure", serde_json::json!({ "node": first.node, "enabled": false })).await;
    go.notify_one();
    other.started(&thread, 1).await;
    other.caught_up(&hub).await;
    first.caught_up(&hub).await;
    assert_eq!(other.told(&thread), ["start go"]);
    assert!(first.told(&thread).is_empty(), "{:?}", first.told(&thread));
    stopped(hub, dir).await;
}

/// A turn another thread started, its only running machine closed to work
/// from other places and the other one paused: it waits for the paused one,
/// and says why the running one is not sent it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_kept_off_the_only_running_machine_says_it_takes_no_work_from_elsewhere() {
    for paused_first in [false, true] {
        let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
        let (hub, owner, dir) = hub_that_runs_with(&format!("closed-and-paused-{paused_first}"), "a-harness", clock, |config| config.no_node_ms = 300).await;
        let (first, other) = two_machines(&hub, &owner).await;
        let (closed, paused) = if paused_first { (other, first) } else { (first, other) };
        let starter = resting_thread(&hub, &owner, "Starter").await;
        let thread = resting_thread(&hub, &Actor::Thread { thread: starter }, "Started").await;
        owner_does(&hub, &owner, "node.remote_commands_configure", serde_json::json!({ "node": closed.node, "enabled": false })).await;
        owner_does(&hub, &owner, "node.pause", serde_json::json!({ "node": paused.node })).await;
        say(&hub, &owner, &thread, "go").await;
        let said = within("its wait is over, saying why", || async { hub.transcripts.view(&thread).and_then(|view| view.error) }).await;
        assert!(said.contains("work from other places"), "paused first {paused_first}: {said}");
        for machine in [&closed, &paused] {
            machine.caught_up(&hub).await;
            assert!(machine.told(&thread).is_empty(), "{:?}", machine.told(&thread));
        }
        assert_eq!(heads(&row_of(&hub, &thread).await), ["go"], "its message still queued");
        stopped(hub, dir).await;
    }
}

/// A machine switched off and on again each time a turn is placed on it: the
/// turn is prepared again so many times, a little later each time, never on
/// what was read while the machine was off, then waits as one with nowhere
/// to run. Its wait is the one it began with before the machine came.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_whose_machine_goes_off_each_time_it_is_placed_waits_in_the_end() {
    const BEGAN: Millis = 1_900_000_000_000;
    let clock = Arc::new(crate::ManualClock::at(BEGAN));
    let (hub, owner, dir) = hub_that_runs_with("flapping", "a-harness", clock.clone(), |_| {}).await;
    // Let in at a place that names no machine, so any connected one may be
    // picked for it: at no place, it is refused once a machine has one.
    owner_does(&hub, &owner, "place.add", serde_json::json!({ "name": "Anywhere", "where": "away", "at_once": 8, "when_full": { "then": "next" } })).await;
    let thread = resting_thread(&hub, &owner, "Flapping").await;
    let first = dispatch::prep_gate::hold(&thread);
    first.release();
    say(&hub, &owner, &thread, "go").await;
    // Read for, and no more being prepared: the runner has placed it nowhere,
    // so it waits from now. Only then does the clock move on.
    within("it waits for a machine", || async { (first.reads() > 0 && preps(&hub).await.1.is_empty()).then_some(()) }).await;
    drop(first);
    assert_eq!(row_of(&hub, &thread).await.state, ThreadState::Running);
    clock.advance(5_000);

    let gate = dispatch::prep_gate::hold(&thread);
    let mut let_by = 0;
    let (mut reached, mut go) = hub.nodes.outbox().pause_at("dispatch:placed");
    let node = StandIn::pair(&hub, &owner, "Flaps", "03", 1).await;
    let mut waits = Vec::new();
    for round in 0..=WITHHELD_MOST {
        // Read for until it is placed there, however often that takes.
        let placed = async {
            loop {
                tokio::select! {
                    () = reached.notified() => return,
                    () = tokio::time::sleep(Duration::from_millis(5)) => {}
                }
                if gate.reads() > let_by {
                    let_by += 1;
                    gate.let_one_by();
                }
            }
        };
        tokio::time::timeout(SOON, placed).await.unwrap_or_else(|_| panic!("round {round}: never placed on a machine that is on"));
        let next = (round < WITHHELD_MOST).then(|| hub.nodes.outbox().pause_at("dispatch:placed"));
        owner_does(&hub, &owner, "node.pause", serde_json::json!({ "node": node.node })).await;
        let began = Instant::now();
        go.notify_one();
        let Some(next) = next else { break };
        (reached, go) = next;
        // Read again, the machine off; on again before that read is used.
        reading(&gate, let_by + 1).await;
        waits.push(began.elapsed());
        owner_does(&hub, &owner, "node.resume", serde_json::json!({ "node": node.node })).await;
    }
    for (given_back, waited) in waits.iter().enumerate() {
        assert!(*waited >= dispatch::withheld_wait(given_back as u8 + 1), "given back {} times: read again after {waited:?}", given_back + 1);
    }
    node.caught_up(&hub).await;
    assert_eq!(gate.reads(), let_by, "given back no more");
    assert_eq!(preps(&hub).await.1, Vec::<ThreadId>::new(), "nor is it being prepared");
    assert!(node.told(&thread).is_empty(), "{:?}", node.told(&thread));
    let row = row_of(&hub, &thread).await;
    assert_eq!((row.state, row.node.as_ref(), heads(&row)), (ThreadState::Running, None, vec!["go"]), "it waits");

    // Its time runs out from when it first waited: a wait begun anew since
    // is another one, which this check says nothing of.
    tell(&hub, Msg::NoNodeCheck { thread: thread.clone(), since: BEGAN });
    within("its wait is over", || async { (row_of(&hub, &thread).await.state != ThreadState::Running).then_some(()) }).await;
    let row = row_of(&hub, &thread).await;
    assert_eq!(heads(&row), ["go"], "its message still queued");
    drop(gate);
    stopped(hub, dir).await;
}

#[test]
fn a_turn_given_back_is_prepared_again_at_once_then_later_each_time() {
    assert_eq!((1..=WITHHELD_MOST).map(|times| dispatch::withheld_wait(times).as_millis()).collect::<Vec<_>>(), [0, 250, 500, 1_000]);
}

/// A stand-in grant broker: the sessions leases are asked for, each given.
async fn a_broker() -> (String, Arc<std::sync::Mutex<Vec<String>>>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let asked: Arc<std::sync::Mutex<Vec<String>>> = Arc::default();
    let kept = asked.clone();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let kept = kept.clone();
            tokio::spawn(async move {
                let (mut read, mut chunk) = (Vec::new(), [0u8; 4096]);
                let (head, body) = loop {
                    let Ok(n @ 1..) = stream.read(&mut chunk).await else { return };
                    read.extend_from_slice(&chunk[..n]);
                    let text = String::from_utf8_lossy(&read).into_owned();
                    let Some((head, body)) = text.split_once("\r\n\r\n") else { continue };
                    let length: usize = head.lines().find_map(|line| line.to_ascii_lowercase().strip_prefix("content-length:").and_then(|n| n.trim().parse().ok())).unwrap_or(0);
                    if body.len() >= length {
                        break (head.to_owned(), body.to_owned());
                    }
                };
                let (status, answer) = if head.starts_with("POST /v1/grants/antigravity ") {
                    let body: serde_json::Value = serde_json::from_str(&body).unwrap();
                    kept.lock().unwrap().push(body["session"].as_str().unwrap().to_owned());
                    (200, serde_json::json!({ "account_id": "ag-1", "access_token": "ya29.one", "token_type": "Bearer", "expires_at_ms": 1_900_003_600_000i64, "project_id": "proj-1" }))
                } else {
                    (404, serde_json::json!({}))
                };
                let answer = answer.to_string();
                let _ = stream.write_all(format!("HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{answer}", answer.len()).as_bytes()).await;
            });
        }
    });
    (url, asked)
}

/// A turn of Antigravity placed on a machine paused since: no account is
/// leased for that machine, and what the record says of the turn waiting for
/// one stands until it is leased where it runs.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_account_is_leased_for_a_machine_paused_since_the_turn_was_placed() {
    let (url, asked) = a_broker().await;
    let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
    let (hub, owner, dir) = hub_that_runs_with("placed-then-leased", "antigravity", clock, |config| {
        config.antigravity_grant_broker = Some(crate::grant_broker::BrokerSettings { url, key: None });
    })
    .await;
    let (first, other) = two_machines(&hub, &owner).await;
    let thread = resting_thread(&hub, &owner, "Leased").await;
    let gate = dispatch::prep_gate::hold(&thread);
    say(&hub, &owner, &thread, "go").await;
    reading(&gate, 1).await;
    // As a hub that stopped while the turn waited for a lease left it.
    let wait = serde_json::json!({ "thread": thread, "turn": turn_of(&row_of(&hub, &thread).await), "wait": { "harness": "antigravity", "kind": "broker", "since": 1_900_000_000_000i64, "attempt": 1 } });
    hub.record.hub("a-lease-wait", Command::HubLeaseWait(serde_json::from_value(wait).unwrap())).await.unwrap();
    let (reached, go) = hub.nodes.outbox().pause_at("dispatch:placed");
    gate.let_one_by();
    // That it waits for a lease is nothing it is prepared from: placed with
    // what was read before it was said.
    tokio::time::timeout(SOON, reached.notified()).await.expect("its turn is placed");
    assert_eq!(gate.reads(), 1, "not read again for the hub's own note of its wait");
    owner_does(&hub, &owner, "node.pause", serde_json::json!({ "node": first.node })).await;
    go.notify_one();
    reading(&gate, 2).await;
    assert_eq!(*asked.lock().unwrap(), Vec::<String>::new(), "nothing leased for the machine that is paused");
    assert!(row_of(&hub, &thread).await.lease_wait.is_some(), "nor is the record told it waits for none");
    gate.release();

    other.started(&thread, 1).await;
    other.caught_up(&hub).await;
    first.caught_up(&hub).await;
    let asked = asked.lock().unwrap().clone();
    assert!(asked.len() == 1 && asked[0].contains(other.node.as_str()), "leased once, where it runs: {asked:?}");
    assert_eq!(other.told(&thread), ["start go"]);
    assert!(first.told(&thread).is_empty(), "{:?}", first.told(&thread));
    assert_eq!(row_of(&hub, &thread).await.lease_wait, None);
    stopped(hub, dir).await;
}

/// The message a turn was prepared for cancelled, and another heading its
/// queue: the turn is prepared for that one, and sent with it alone.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_whose_message_changed_is_prepared_for_the_one_it_has() {
    let (hub, owner, dir) = hub_that_runs("new-head").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let thread = resting_thread(&hub, &owner, "Reworded").await;
    let gate = dispatch::prep_gate::hold(&thread);
    say(&hub, &owner, &thread, "first").await;
    reading(&gate, 1).await;
    let first = row_of(&hub, &thread).await.queued[0].id.clone();
    say(&hub, &owner, &thread, "second").await;
    owner_does(&hub, &owner, "thread.queued_cancel", serde_json::json!({ "thread": thread, "message": first })).await;
    gate.let_one_by();
    reading(&gate, 2).await;
    assert!(node.starts(&thread).is_empty());
    gate.release();
    node.started(&thread, 1).await;
    node.caught_up(&hub).await;
    assert_eq!(node.told(&thread), ["start second"]);
    stopped(hub, dir).await;
}

/// A record that cannot be read for a moment, as a turn is taken up or as
/// it is handed, delays the turn: it is still sent, once, and what came for
/// it meanwhile behind it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_whose_row_cannot_be_read_for_a_moment_is_still_sent() {
    let (hub, owner, dir) = hub_that_runs("unread").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let taken_up = resting_thread(&hub, &owner, "Taken up").await;
    dispatch::prep_gate::unreadable(&taken_up, 1);
    say(&hub, &owner, &taken_up, "begin").await;
    node.started(&taken_up, 1).await;
    assert_eq!(dispatch::prep_gate::unreadable_left(&taken_up), 0);

    let handed = resting_thread(&hub, &owner, "Handed").await;
    let gate = dispatch::prep_gate::hold(&handed);
    say(&hub, &owner, &handed, "begin").await;
    reading(&gate, 1).await;
    steer(&hub, &owner, &handed, "and this").await;
    preps(&hub).await;
    dispatch::prep_gate::unreadable(&handed, 2);
    gate.release();
    within("the steer is sent", || async { (node.told(&handed).len() == 2).then_some(()) }).await;
    assert_eq!(dispatch::prep_gate::unreadable_left(&handed), 0);
    node.caught_up(&hub).await;
    assert_eq!(node.told(&handed), ["start begin", "steer and this"]);
    assert_eq!([1, 2, 3, 6, 9].map(|tries| unread_wait(tries).as_millis()), [250, 500, 1_000, 5_000, 5_000]);
    stopped(hub, dir).await;
}

/// One that cannot be read for longer than its looks last is not left for
/// good with its message queued: it is looked at afresh after a rest, as
/// often as it takes, and sent once, with what came for it meanwhile.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_that_ran_out_of_looks_is_looked_at_again_after_a_rest() {
    let (hub, owner, dir) = hub_that_runs("unread-long").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    // Every look of the first round, of the one after it, and one more.
    let twice_over = 2 * (usize::from(dispatch::UNREAD_MOST) + 1) + 1;
    let taken_up = resting_thread(&hub, &owner, "Taken up").await;
    dispatch::prep_gate::hurry(&taken_up);
    dispatch::prep_gate::unreadable(&taken_up, twice_over);
    say(&hub, &owner, &taken_up, "begin").await;
    node.started(&taken_up, 1).await;
    assert_eq!(dispatch::prep_gate::unreadable_left(&taken_up), 0);

    let handed = resting_thread(&hub, &owner, "Handed").await;
    dispatch::prep_gate::hurry(&handed);
    let gate = dispatch::prep_gate::hold(&handed);
    say(&hub, &owner, &handed, "begin").await;
    reading(&gate, 1).await;
    steer(&hub, &owner, &handed, "and this").await;
    preps(&hub).await;
    dispatch::prep_gate::unreadable(&handed, twice_over);
    gate.release();
    node.started(&handed, 1).await;
    within("the steer is sent", || async { (node.told(&handed).len() == 2).then_some(()) }).await;
    assert_eq!(dispatch::prep_gate::unreadable_left(&handed), 0);
    node.caught_up(&hub).await;
    assert_eq!(node.told(&handed), ["start begin", "steer and this"]);
    stopped(hub, dir).await;
}

/// So where its row could not be read from its first look on, so that what it
/// was to run was never known: a steer that came goes behind its start all
/// the same. Stopped meanwhile, it runs nothing, and the steer's words stay
/// held until someone acts.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_steer_of_a_turn_never_read_goes_behind_its_start_after_a_rest() {
    let (hub, owner, dir) = hub_that_runs("unread-first").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    for stopped_too in [false, true] {
        let thread = resting_thread(&hub, &owner, &format!("Never read {stopped_too}")).await;
        // Unhurried until what comes for it is held, so the first round of
        // looks never runs out before.
        dispatch::prep_gate::unreadable(&thread, usize::MAX);
        say(&hub, &owner, &thread, "begin").await;
        within("its turn begins", || async { row_of(&hub, &thread).await.turn.is_some().then_some(()) }).await;
        steer(&hub, &owner, &thread, "and this").await;
        if stopped_too {
            stop(&hub, &owner, &thread).await;
        }
        assert_eq!(preps(&hub).await.1, std::slice::from_ref(&thread), "the premise: held as it is looked at");
        dispatch::prep_gate::hurry(&thread);
        dispatch::prep_gate::unreadable(&thread, 2 * (usize::from(dispatch::UNREAD_MOST) + 1) + 1);
        if stopped_too {
            within("its turn is over", || async { row_of(&hub, &thread).await.turn.is_none().then_some(()) }).await;
            within("its words are held", || async { hub.transcripts.view(&thread).and_then(|view| view.pending_recovery).is_some_and(|pending| pending.kept).then_some(()) }).await;
            node.caught_up(&hub).await;
            assert_eq!(heads(&row_of(&hub, &thread).await), ["and this"]);
            assert!(node.starts(&thread).is_empty(), "nothing runs: {:?}", node.told(&thread));
            continue;
        }
        node.started(&thread, 1).await;
        within("the steer is sent", || async { (node.told(&thread).len() == 2).then_some(()) }).await;
        assert_eq!(dispatch::prep_gate::unreadable_left(&thread), 0);
        node.caught_up(&hub).await;
        assert_eq!(node.told(&thread), ["start begin", "steer and this"]);
        assert_eq!(heads(&row_of(&hub, &thread).await), ["begin"], "its words are queued for no other turn");
    }
    stopped(hub, dir).await;
}

/// Stopped as it rests, its looks run out and its row never read: its steer's
/// words stay held until someone acts, whatever comes first behind the stop.
/// The word of the turn's end; or a look, which finds nothing to send; or one
/// that cannot read the row, and the look after it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stop_in_the_rest_of_a_turn_never_read_holds_its_steer_whatever_looks_first() {
    let (hub, owner, dir) = hub_that_runs("unread-rest-stop").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    for first in ["its end", "a look", "a look that fails"] {
        let thread = resting_thread(&hub, &owner, &format!("Stopped at rest, then {first}")).await;
        dispatch::prep_gate::unreadable(&thread, usize::MAX);
        say(&hub, &owner, &thread, "begin").await;
        within("its turn begins", || async { row_of(&hub, &thread).await.turn.is_some().then_some(()) }).await;
        steer(&hub, &owner, &thread, "and this").await;
        assert_eq!(preps(&hub).await.1, std::slice::from_ref(&thread), "the premise: held as it is looked at");
        dispatch::prep_gate::hurry_to_rest(&thread);
        within("its looks run out", || async { preps(&hub).await.1.is_empty().then_some(()) }).await;
        assert!(row_of(&hub, &thread).await.turn.is_some(), "the premise: it rests, its turn not over");
        dispatch::prep_gate::unreadable(&thread, usize::from(first == "a look that fails"));

        // The runner is held as each is asked for, so the word of the end,
        // which the stop has the record say, comes behind them.
        let release = hub.pause_runner().await;
        stop(&hub, &owner, &thread).await;
        if first != "its end" {
            tell(&hub, Msg::LookAgain { thread: thread.clone() });
        }
        let (entered, reached) = oneshot::channel();
        let (go_on, held) = oneshot::channel();
        tell(&hub, Msg::Pause { entered, release: held });
        let _ = release.send(());
        tokio::time::timeout(SOON, reached).await.expect("held again").unwrap();
        assert!(row_of(&hub, &thread).await.turn.is_none(), "the premise: over in the record, and its end not heard of");
        assert_eq!(dispatch::prep_gate::unreadable_left(&thread), 0);
        // Time for the look after the one that failed to be due: it goes
        // ahead of the end.
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = go_on.send(());

        let kept = || hub.transcripts.view(&thread).and_then(|view| view.pending_recovery).is_some_and(|pending| pending.kept);
        within(&format!("its words are held, {first} first"), || async { kept().then_some(()) }).await;
        node.caught_up(&hub).await;
        assert!(kept(), "held still, {first} first");
        assert_eq!(heads(&row_of(&hub, &thread).await), ["and this"], "{first} first");
        assert!(node.starts(&thread).is_empty(), "nothing runs, {first} first: {:?}", node.told(&thread));

        say(&hub, &owner, &thread, "go on").await;
        node.started(&thread, 1).await;
        assert_eq!(node.told(&thread).last().map(String::as_str), Some("start and this"), "{first} first");
    }
    stopped(hub, dir).await;
}

/// Over with no stop, its message cancelled as it rested: its steer's words
/// run by themselves, held for no one to act.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_steer_of_a_turn_never_read_runs_where_its_turn_is_over_unstopped() {
    let (hub, owner, dir) = hub_that_runs("unread-rest-cancel").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let thread = resting_thread(&hub, &owner, "Cancelled at rest").await;
    dispatch::prep_gate::unreadable(&thread, usize::MAX);
    say(&hub, &owner, &thread, "begin").await;
    let row = within("its turn begins", || async { Some(row_of(&hub, &thread).await).filter(|row| row.turn.is_some()) }).await;
    steer(&hub, &owner, &thread, "and this").await;
    assert_eq!(preps(&hub).await.1, std::slice::from_ref(&thread), "the premise: held as it is looked at");
    dispatch::prep_gate::hurry_to_rest(&thread);
    within("its looks run out", || async { preps(&hub).await.1.is_empty().then_some(()) }).await;
    dispatch::prep_gate::unreadable(&thread, 0);

    owner_does(&hub, &owner, "thread.queued_cancel", serde_json::json!({ "thread": thread, "message": row.queued[0].id })).await;
    tell(&hub, Msg::LookAgain { thread: thread.clone() });
    node.started(&thread, 1).await;
    node.caught_up(&hub).await;
    assert_eq!(node.told(&thread), ["start and this"]);
    stopped(hub, dir).await;
}

/// Stopped as it is prepared to be sent again, and begun on its node
/// meanwhile: it is not over, so its steer and then its stop go there.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stop_of_a_turn_that_begins_as_it_is_sent_again_goes_to_its_node() {
    let (hub, owner, dir) = hub_that_runs("resent-begun-stop").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let thread = resting_thread(&hub, &owner, "Begun meanwhile").await;
    say(&hub, &owner, &thread, "begin").await;
    node.started(&thread, 1).await;
    let gate = dispatch::prep_gate::hold(&thread);
    let node = StandIn::attach(&hub, node.node.clone(), 2);
    reading(&gate, 1).await;
    let turn = row_of(&hub, &thread).await.turn.expect("its turn runs");
    steer(&hub, &owner, &thread, "and this").await;
    stop(&hub, &owner, &thread).await;
    assert_eq!(preps(&hub).await.1, std::slice::from_ref(&thread), "the premise: prepared to be sent again");
    marks(&hub, &node, &thread, 1, begun_of(&turn)).await;
    hub.settle().await;
    assert!(hub.transcripts.view(&thread).is_some_and(|view| view.turn_open), "the premise: begun on its node");
    assert_eq!(row_of(&hub, &thread).await.turn, Some(turn), "the premise: not over");
    gate.release();
    within("the stop reaches its node", || async { node.told(&thread).iter().any(|told| told == "stop").then_some(()) }).await;
    node.caught_up(&hub).await;
    assert_eq!(node.told(&thread), ["steer and this", "stop"]);
    stopped(hub, dir).await;
}

/// The record lets a thread in on words a stop kept, and its row then cannot
/// be read for longer than its looks last: the look after its rest still
/// knows the turn for one only then started, so the words stay held. So
/// where anything else looks first; and none of it is taken for the next
/// turn, which runs as ever once the owner writes.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn held_words_stay_held_when_their_turn_ran_out_of_looks() {
    let (hub, owner, dir) = hub_that_runs("unread-held").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    for looked_at in [false, true] {
        let thread = resting_thread(&hub, &owner, &format!("Held {looked_at}")).await;
        let gate = dispatch::prep_gate::hold(&thread);
        say(&hub, &owner, &thread, "begin").await;
        reading(&gate, 1).await;
        steer(&hub, &owner, &thread, "and this").await;
        stop(&hub, &owner, &thread).await;
        preps(&hub).await;
        gate.release();
        node.caught_up(&hub).await;
        let kept = || hub.transcripts.view(&thread).and_then(|view| view.pending_recovery).is_some_and(|pending| pending.kept);
        assert!(kept() && heads(&row_of(&hub, &thread).await) == ["and this"], "the premise: held until someone acts");

        dispatch::prep_gate::hurry(&thread);
        let looks = usize::from(dispatch::UNREAD_MOST) + 1;
        dispatch::prep_gate::unreadable(&thread, looks);
        let wanted = pill_proto::command::TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false };
        hub.record.hub(format!("let-in-{thread}"), Command::HubTurnWanted(wanted)).await.unwrap();
        assert!(row_of(&hub, &thread).await.turn.is_some(), "the premise: the record started it");
        if looked_at {
            within("its looks run out", || async { (dispatch::prep_gate::unreadable_left(&thread) == 0).then_some(()) }).await;
            tell(&hub, Msg::Reconcile { node: None, conn: None });
        }
        within("its turn is over", || async { row_of(&hub, &thread).await.turn.is_none().then_some(()) }).await;
        node.caught_up(&hub).await;
        assert_eq!(dispatch::prep_gate::unreadable_left(&thread), 0);
        assert!(kept(), "held still");
        assert_eq!(heads(&row_of(&hub, &thread).await), ["and this"]);
        assert!(node.starts(&thread).is_empty(), "nothing runs: {:?}", node.told(&thread));

        say(&hub, &owner, &thread, "go on").await;
        node.started(&thread, 1).await;
        assert_eq!(node.told(&thread).last().map(String::as_str), Some("start and this"));
    }
    stopped(hub, dir).await;
}

/// A stop as a turn is being prepared stops what the thread's earlier
/// harnesses still drain, as any stop does: their leases go, and its node
/// is told.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stop_as_a_turn_is_prepared_ends_what_earlier_harnesses_drain() {
    let (hub, owner, dir) = hub_that_runs("stop-drains").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let thread = resting_thread(&hub, &owner, "Drains").await;
    say(&hub, &owner, &thread, "first").await;
    let first = node.started(&thread, 1).await;
    node.answers(&hub, &first, None);
    node.caught_up(&hub).await;
    assert!(hub.tokens.restore_draining_lease(&thread, "old", "old-harness", 1, Duration::from_secs(600)));
    end_turn(&hub, &thread, HowEnded::Completed).await;
    node.caught_up(&hub).await;

    let gate = dispatch::prep_gate::hold(&thread);
    say(&hub, &owner, &thread, "second").await;
    reading(&gate, 1).await;
    assert!(hub.tokens.slot_is_draining(&thread, "old"));
    stop(&hub, &owner, &thread).await;
    within("its node is told", || async { (node.told(&thread).last().map(String::as_str) == Some("stop")).then_some(()) }).await;
    assert!(!hub.tokens.slot_is_draining(&thread, "old"), "its lease is gone");
    gate.release();
    node.caught_up(&hub).await;
    assert_eq!(node.told(&thread), ["start first", "stop"]);
    stopped(hub, dir).await;
}

/// A steer and then a stop as a turn is being prepared: the stop holds. The
/// steer's words wait in the queue, held, and start no turn by themselves;
/// the next thing the owner says runs them.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_steer_then_a_stop_as_a_turn_is_prepared_starts_nothing_until_someone_acts() {
    let (hub, owner, dir) = hub_that_runs("steer-stop").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let thread = resting_thread(&hub, &owner, "Stopped").await;
    let gate = dispatch::prep_gate::hold(&thread);
    say(&hub, &owner, &thread, "begin").await;
    reading(&gate, 1).await;
    steer(&hub, &owner, &thread, "and this").await;
    stop(&hub, &owner, &thread).await;
    preps(&hub).await;
    gate.release();
    node.caught_up(&hub).await;
    let held = |row: &Thread| row.turn.is_none() && !matches!(row.state, ThreadState::Running | ThreadState::Queued) && heads(row) == ["and this"];
    let row = row_of(&hub, &thread).await;
    assert!(held(&row), "stopped, its words kept: {:?} {:?}", row.state, heads(&row));
    // Nor does what looks at every thread again run them.
    node.says_hello(&hub, 1);
    tell(&hub, Msg::Reconcile { node: None, conn: None });
    tell(&hub, Msg::StaleSweep);
    node.caught_up(&hub).await;
    let row = row_of(&hub, &thread).await;
    assert!(held(&row), "still: {:?} {:?}", row.state, heads(&row));
    assert!(node.starts(&thread).is_empty());

    say(&hub, &owner, &thread, "go on").await;
    node.started(&thread, 1).await;
    assert_eq!(node.told(&thread).last().map(String::as_str), Some("start and this"));

    // A message that waited behind the stopped turn runs, as ever.
    let busy = resting_thread(&hub, &owner, "Busy").await;
    let gate = dispatch::prep_gate::hold(&busy);
    say(&hub, &owner, &busy, "begin").await;
    reading(&gate, 1).await;
    say(&hub, &owner, &busy, "next").await;
    steer(&hub, &owner, &busy, "and this").await;
    stop(&hub, &owner, &busy).await;
    preps(&hub).await;
    gate.release();
    node.started(&busy, 1).await;
    stopped(hub, dir).await;
}

/// The word that a file of [`his_file`]'s was opened.
const HIS_FILE_OPENED: &str = "[A file you sent before this handle was yours has been opened: list.png]";

/// The message `id`, with a picture, from a `handle` that is not the
/// owner's yet: held, by the request answered.
async fn held_from(hub: &crate::Hub, handle: &str, id: &str) -> pill_proto::RequestId {
    let mut from_before = pill_proto::command::ChannelReceived::text("iMessage", pill_proto::ChannelAddress { kind: "phone".into(), address: handle.into() }, "look at this", 1);
    from_before.id = Some(id.into());
    from_before.parts = serde_json::from_value(serde_json::json!([{ "kind": "image", "media_ref": "file/1", "mime": "image/png", "name": "list.png", "size": 3 }])).unwrap();
    hub.record.hub(format!("received-{id}"), Command::HubChannelReceived(from_before)).await.unwrap();
    let requests = hub.record.read(|store| store.all::<pill_proto::AssistantRequest>()).await.unwrap();
    requests.into_iter().find(|request| request.held.iter().any(|held| held.id == id)).expect("held").id
}

/// `handle` made the owner's: what it sent before is released to him.
async fn made_his(hub: &crate::Hub, owner: &Actor, handle: &str) {
    owner_does(hub, owner, "assistant.contact.add_owner_line", serde_json::json!({ "line": "iMessage", "handle": handle })).await;
}

/// The owner's assistant thread, at rest (its pieces 1 and 2 written) once
/// a turn read the message `t1` he sent from a handle before it was his, its
/// picture not opened yet; and the request that held it.
async fn his_file(hub: &crate::Hub, owner: &Actor, node: &StandIn) -> (ThreadId, pill_proto::RequestId) {
    owner_does(hub, owner, "channel.add", serde_json::json!({ "name": "iMessage", "kind": "imessage", "assistant": true })).await;
    let request = held_from(hub, "+15550142", "t1").await;
    made_his(hub, owner, "+15550142").await;
    let mine = hub.record.read(|store| store.find::<Workspace>(WORKSPACE_KEY)).await.unwrap().unwrap().assistant_thread.expect("his assistant thread");
    let first = node.started(&mine, 1).await;
    let made = node.frames.lock().unwrap().iter().find_map(|frame| match frame {
        HubFrame::CreateThread(create) if create.thread == mine => Some(create.id.clone()),
        _ => None,
    });
    node.answers(hub, &made.expect("made on its node first"), None);
    node.answers(hub, &first, None);
    marks(hub, node, &mine, 1, begun()).await;
    marks(hub, node, &mine, 2, done()).await;
    within("its first turn is over", || async { row_of(hub, &mine).await.last_turn }).await;
    node.caught_up(hub).await;
    assert!(row_of(hub, &mine).await.queued.is_empty(), "the premise: its message was taken");
    (mine, request)
}

/// The picture of the message `id`, fetched and opened.
async fn his_file_opens(hub: &crate::Hub, request: &pill_proto::RequestId, id: &str) {
    let attachment = serde_json::from_value(serde_json::json!({ "id": "att_01ARZ3NDEKTSV4RRFFQ69G5FAY", "sha256": "00", "size": 3, "mime": "image/png", "name": "list.png", "class": "image", "path": "uploads/list.png" })).unwrap();
    hub.record.hub(format!("attached-{id}"), Command::HubAssistantAttached(pill_proto::AssistantAttached { request: request.clone(), message: id.into(), part: 0, attachment })).await.unwrap();
}

/// A turn's end its node cut under its harness.
fn cut_short() -> TurnMark {
    TurnMark::Ended { outcome: TurnOutcome::Interrupted, error: None, how: Some(wire::TurnEnd::Cut), grant: None, prompt_persisted: false, turn_id: None }
}

/// A turn that failed so.
fn failed_on(error: &str) -> TurnMark {
    TurnMark::Ended { outcome: TurnOutcome::Failed, error: Some(error.into()), how: None, grant: None, prompt_persisted: false, turn_id: None }
}

/// What an Antigravity turn fails on whose leased token lapsed on its node.
const LAPSED: &str = "Antigravity ended the turn on a provider error: HTTP 410 UNAVAILABLE \u{2014} Antigravity leased token expired before renewal.";

/// [`failed_on`], the turn having run on the leased token `token`, as its
/// node says; none said by an older node.
fn failed_running_on(error: &str, token: Option<&str>) -> TurnMark {
    let grant = token.map(|token| wire::TurnGrant { account: "ag-1".into(), token_digest: wire::TurnGrant::token_digest_of(token), auth_rejected: false });
    TurnMark::Ended { outcome: TurnOutcome::Failed, error: Some(error.into()), how: None, grant, prompt_persisted: false, turn_id: None }
}

/// Words a stop kept wait for someone to act: a file of a message the
/// owner sent before a handle was his, fetched since, is nobody acting,
/// though its word is posted as his. It waits with them, and all of it runs
/// once he writes.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_file_opened_after_a_stop_never_runs_the_words_it_kept() {
    let (hub, owner, dir) = hub_that_runs("file-after-stop").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let (mine, request) = his_file(&hub, &owner, &node).await;

    // Stopped as a turn is prepared: the words steered into it are kept.
    let gate = dispatch::prep_gate::hold(&mine);
    say(&hub, &owner, &mine, "begin").await;
    reading(&gate, 1).await;
    steer(&hub, &owner, &mine, "and this").await;
    stop(&hub, &owner, &mine).await;
    preps(&hub).await;
    gate.release();
    node.caught_up(&hub).await;
    let began = node.starts(&mine).len();
    let kept = || hub.transcripts.view(&mine).and_then(|view| view.pending_recovery).is_some_and(|pending| pending.kept);
    assert_eq!(heads(&row_of(&hub, &mine).await), ["and this"]);
    assert!(kept(), "the premise: held until someone acts");

    his_file_opens(&hub, &request, "t1").await;
    node.caught_up(&hub).await;
    tell(&hub, Msg::Reconcile { node: None, conn: None });
    tell(&hub, Msg::StaleSweep);
    node.caught_up(&hub).await;
    let row = row_of(&hub, &mine).await;
    assert_eq!(heads(&row), ["and this", HIS_FILE_OPENED]);
    assert!(kept() && row.turn.is_none(), "still held: {:?}", row.state);
    assert_eq!(node.starts(&mine).len(), began, "nothing runs");

    say(&hub, &owner, &mine, "go on").await;
    node.started(&mine, began + 1).await;
    assert!(!kept(), "he acted");
    assert_eq!(node.told(&mine).last().map(String::as_str), Some("start and this"));
    stopped(hub, dir).await;
}

/// So is a file that joins its message, itself still waiting behind the
/// words a stop kept: the message is the owner's, its file coming is not.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_file_joining_its_waiting_message_after_a_stop_never_runs_the_words_it_kept() {
    let (hub, owner, dir) = hub_that_runs("file-joins-after-stop").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let (mine, _) = his_file(&hub, &owner, &node).await;

    // Behind one that waits for the turn that runs, a message from another
    // handle made his waits too.
    say(&hub, &owner, &mine, "begin").await;
    let begin = node.started(&mine, 2).await;
    node.answers(&hub, &begin, None);
    marks(&hub, &node, &mine, 3, begun()).await;
    node.caught_up(&hub).await;
    say(&hub, &owner, &mine, "next").await;
    let request = held_from(&hub, "+15550143", "t2").await;
    made_his(&hub, &owner, "+15550143").await;
    let row = row_of(&hub, &mine).await;
    assert_eq!(row.queued.len(), 2, "the premise: it waits: {:?}", heads(&row));
    let unopened = row.queued[1].clone();
    assert!(unopened.attachments.is_empty() && !unopened.opened_file, "{unopened:?}");

    // The turn cut before it took the words steered into it: its node hands
    // them back, into the carry-on. Stopped as that is prepared, they are
    // kept, held, ahead of all that waits.
    steer(&hub, &owner, &mine, "and this").await;
    let steered = node.steered(&mine).await;
    let gate = dispatch::prep_gate::hold(&mine);
    marks(&hub, &node, &mine, 4, cut_short()).await;
    reading(&gate, 1).await;
    node.answers(&hub, &steered.id, Some("its turn is over"));
    preps(&hub).await;
    stop(&hub, &owner, &mine).await;
    preps(&hub).await;
    gate.release();
    node.caught_up(&hub).await;
    let began = node.starts(&mine).len();
    let kept = || hub.transcripts.view(&mine).and_then(|view| view.pending_recovery).is_some_and(|pending| pending.kept);
    assert_eq!(heads(&row_of(&hub, &mine).await), ["and this", "next", unopened.text.as_str()]);
    assert!(kept(), "the premise: held until someone acts");

    his_file_opens(&hub, &request, "t2").await;
    node.caught_up(&hub).await;
    tell(&hub, Msg::Reconcile { node: None, conn: None });
    tell(&hub, Msg::StaleSweep);
    node.caught_up(&hub).await;
    let row = row_of(&hub, &mine).await;
    assert_eq!(row.queued.len(), 3, "{:?}", heads(&row));
    let joined = &row.queued[2];
    assert!(joined.id == unopened.id && joined.attachments.len() == 1 && joined.text != unopened.text, "its file joined it: {joined:?}");
    assert!(kept() && row.turn.is_none(), "still held: {:?}", row.state);
    assert_eq!(node.starts(&mine).len(), began, "nothing runs");

    say(&hub, &owner, &mine, "go on").await;
    node.started(&mine, began + 1).await;
    assert!(!kept(), "he acted");
    assert_eq!(node.told(&mine).last().map(String::as_str), Some("start and this"));
    stopped(hub, dir).await;
}

/// The last start of `thread` runs `words`, told to be several senders', the
/// owner's among them, only where his joined the word they open with
/// (`joined`).
fn told_whose(node: &StandIn, thread: &ThreadId, words: &str, joined: bool) {
    let said = node.last_start(thread).expect("started").message;
    assert!(said.text.starts_with(&format!("{words}\n\n[Attachment ")), "{}", said.text);
    let context = said.context.unwrap_or_default();
    let several = "[Multiple queued messages folded together \u{2014} includes words from the member and from another sender; not every part is from the member.]";
    assert_eq!(context.contains(several), joined, "{context}");
    assert_eq!(context.contains("Multiple queued messages folded together"), joined, "{context}");
}

/// A turn on the word that a file of the owner's was opened, held at a limit
/// with that word unread, and run again: words he steers in meanwhile join
/// it, and it is his message from then on, also for a hub restarted before
/// that run ends (it is kept on disk under the word's own id): held at the
/// limit again there, its next run is told it is the hub's words and his.
/// Put back, it carries his direct instruction. With none of his it stays
/// the hub's word.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_opened_files_word_held_at_a_limit_is_his_after_a_restart_only_where_his_words_joined_it() {
    for joined in [true, false] {
        let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
        // Run again only as the test says.
        let slow = |config: &mut crate::Config| (config.retry_ms, config.retry_least_ms, config.retry_most_ms) = (600_000, 600_000, 600_000);
        let (hub, owner, dir) = hub_that_runs_with(&format!("file-held-{joined}"), "a-harness", clock.clone(), slow).await;
        let node = StandIn::connect(&hub, &owner, 1).await;
        let (mine, request) = his_file(&hub, &owner, &node).await;
        his_file_opens(&hub, &request, "t1").await;
        let word = node.started(&mine, 2).await;
        node.answers(&hub, &word, None);
        marks(&hub, &node, &mine, 3, begun()).await;
        marks(&hub, &node, &mine, 4, failed_on("429 Too Many Requests")).await;
        let unread = |hub: &crate::Hub| hub.transcripts.view(&mine).and_then(|view| view.retry).and_then(|kept| kept.unread);
        let held = within("it is held, its word unread", || async { unread(&hub) }).await;
        assert!(held.id.starts_with(pill_proto::OPENED_FILE) && held.opened_file && held.by == owner, "{held:?}");

        // Its file goes with it, described after its words.
        let mut words = HIS_FILE_OPENED.to_owned();
        if joined {
            steer(&hub, &owner, &mine, "also the logs").await;
            words.push_str("\n\nalso the logs");
        }
        node.caught_up(&hub).await;
        tell(&hub, Msg::Retry { thread: mine.clone(), seq: 4 });
        let again = node.started(&mine, 3).await;
        let told = node.last_start(&mine).expect("started").message.text;
        assert!(told.starts_with(&format!("{words}\n\n[Attachment ")), "{told}");
        node.answers(&hub, &again, None);
        marks(&hub, &node, &mine, 5, begun()).await;
        node.caught_up(&hub).await;
        hub.transcripts.flush().await;
        let kept = unread(&hub).expect("kept until that run ends");
        assert!(kept.id == held.id && kept.text == words && kept.opened_file != joined, "{kept:?}");

        // The hub restarts, and that run stops unread at the limit too: held
        // again as kept on disk, and run again.
        let config = (*hub.config).clone();
        hub.stop().await;
        let hub = crate::Hub::start(config, clock).await.unwrap();
        hub.settle().await;
        marks(&hub, &node, &mine, 6, failed_on("429 Too Many Requests")).await;
        let held = || async { hub.transcripts.view(&mine).and_then(|view| view.retry).filter(|kept| kept.seq == 6)?.unread };
        assert_eq!(within("it is held again", held).await, kept);
        // Its node back only now: it says no turn is live on it.
        let node = StandIn::attach(&hub, node.node.clone(), 2);
        node.caught_up(&hub).await;
        tell(&hub, Msg::Retry { thread: mine.clone(), seq: 6 });
        let again = node.started(&mine, 1).await;
        told_whose(&node, &mine, &words, joined);

        // And that one fails unread for good.
        node.answers(&hub, &again, None);
        marks(&hub, &node, &mine, 7, begun()).await;
        node.caught_up(&hub).await;
        marks(&hub, &node, &mine, 8, failed_on("it broke")).await;
        let back = within("it is put back", || async { row_of(&hub, &mine).await.queued.first().cloned() }).await;
        assert!(back.id.starts_with("failed-") && back.text == words && back.by == owner, "{back:?}");
        assert_eq!((back.opened_file, back.directed_by.is_some()), (!joined, joined), "his only where his words joined it: {back:?}");
        assert_eq!(back.word().is_hub(), !joined);
        stopped(hub, dir).await;
    }
}

/// Such a turn, run again as the hub restarts, its thread then parked with
/// its project before that run ends: the message kept on disk goes back to
/// the queue, and once the project is started again its turn is told it is
/// the hub's words and his, only where his joined it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_opened_files_word_parked_after_a_restart_is_told_as_his_too_only_where_his_words_joined_it() {
    for joined in [true, false] {
        let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
        // Run again only as the test says.
        let slow = |config: &mut crate::Config| (config.retry_ms, config.retry_least_ms, config.retry_most_ms) = (600_000, 600_000, 600_000);
        let (hub, owner, dir) = hub_that_runs_with(&format!("file-parked-{joined}"), "a-harness", clock.clone(), slow).await;
        let node = StandIn::connect(&hub, &owner, 1).await;
        let (mine, request) = his_file(&hub, &owner, &node).await;
        // His assistant thread, moved into a project of his.
        let create = serde_json::from_value(serde_json::json!({ "name": "Launch" })).unwrap();
        let made = hub.record.apply(pill_proto::Envelope::new("make-launch", owner.clone(), Command::ProjectCreate(create))).await.unwrap().output;
        let Output::Created { row: project } = made else { panic!("{made:?}") };
        owner_does(&hub, &owner, "thread.move", serde_json::json!({ "thread": mine, "project": project.id })).await;

        his_file_opens(&hub, &request, "t1").await;
        let word = node.started(&mine, 2).await;
        node.answers(&hub, &word, None);
        marks(&hub, &node, &mine, 3, begun()).await;
        marks(&hub, &node, &mine, 4, failed_on("429 Too Many Requests")).await;
        let unread = |hub: &crate::Hub| hub.transcripts.view(&mine).and_then(|view| view.retry).and_then(|kept| kept.unread);
        within("it is held, its word unread", || async { unread(&hub) }).await;
        let mut words = HIS_FILE_OPENED.to_owned();
        if joined {
            steer(&hub, &owner, &mine, "also the logs").await;
            words.push_str("\n\nalso the logs");
        }
        node.caught_up(&hub).await;
        tell(&hub, Msg::Retry { thread: mine.clone(), seq: 4 });
        let again = node.started(&mine, 3).await;
        node.answers(&hub, &again, None);
        marks(&hub, &node, &mine, 5, begun()).await;
        node.caught_up(&hub).await;
        hub.transcripts.flush().await;
        let kept = unread(&hub).expect("kept until that run ends");
        assert!(kept.text == words && kept.opened_file != joined, "{kept:?}");

        // The hub restarts, and its project is stopped as that run goes on.
        let config = (*hub.config).clone();
        hub.stop().await;
        let hub = crate::Hub::start(config, clock).await.unwrap();
        hub.settle().await;
        assert_eq!(row_of(&hub, &mine).await.state, ThreadState::Running, "the premise: its turn runs on");
        assert!(unread(&hub).is_some(), "the premise: its message is on disk alone");
        owner_does(&hub, &owner, "project.stop", serde_json::json!({ "project": project.id, "reason": "for the night" })).await;
        let back = within("it is put back", || async { row_of(&hub, &mine).await.queued.first().cloned() }).await;
        assert!(back.text == words && back.by == owner, "{back:?}");
        assert_eq!((back.opened_file, back.directed_by.is_some()), (!joined, joined), "his only where his words joined it: {back:?}");
        assert_eq!(back.word().is_hub(), !joined);

        // Its node back, and the project started again: it runs.
        let node = StandIn::attach(&hub, node.node.clone(), 2);
        node.caught_up(&hub).await;
        assert!(node.starts(&mine).is_empty(), "nothing runs in a stopped project");
        owner_does(&hub, &owner, "project.start", serde_json::json!({ "project": project.id })).await;
        node.started(&mine, 1).await;
        told_whose(&node, &mine, &words, joined);
        stopped(hub, dir).await;
    }
}

/// A turn taken up again after faults and crashes has its whole budget again
/// once the owner steers it, never for the word that a file of his was
/// opened, steered in as his: nobody is back at it. The end it was last run
/// again from is kept either way.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_opened_files_word_steered_into_a_turn_never_gives_its_runs_again_back() {
    let (hub, owner, dir) = hub_that_runs("file-budget").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let (mine, request) = his_file(&hub, &owner, &node).await;
    say(&hub, &owner, &mine, "begin").await;
    let begin = node.started(&mine, 2).await;
    node.answers(&hub, &begin, None);
    marks(&hub, &node, &mine, 3, begun()).await;
    node.caught_up(&hub).await;
    let spent = KeptResume { count: 2, seq: 2, crash_count: 1, progress_seq: 1, last_crash_at: 7, total_crashes: 3, rotations: 1, total_rotations: 2, kind: None };
    hub.transcripts.set(&mine, Meta::Resumed(Some(spent)));
    let resumed = || hub.transcripts.view(&mine).and_then(|view| view.resumed);

    his_file_opens(&hub, &request, "t1").await;
    let word = node.steered(&mine).await;
    assert!(word.message.text.starts_with(HIS_FILE_OPENED), "{}", word.message.text);
    node.answers(&hub, &word.id, None);
    node.caught_up(&hub).await;
    assert_eq!(resumed(), Some(spent), "a file opened is nobody back");

    steer(&hub, &owner, &mine, "and the logs").await;
    node.caught_up(&hub).await;
    assert_eq!(node.told(&mine).last().map(String::as_str), Some("steer and the logs"));
    assert_eq!(resumed(), Some(KeptResume { count: 0, crash_count: 0, total_crashes: 0, rotations: 0, total_rotations: 0, ..spent }), "he is back: its whole budget again");
    stopped(hub, dir).await;
}

/// The word that a file of the owner's was opened, steered into a turn he
/// started in the app: he wrote nothing on that file's line, so the turn
/// taken up again after a cut does not answer there. Not taken by its node
/// before the cut, it waits behind the carry-on, still the hub's word. A
/// message he sends from the line does move the turn there.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_opened_files_word_steered_into_a_turn_never_moves_its_carry_on_to_the_files_line() {
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Came {
        Word,
        WordNotTaken,
        HisMessage,
    }
    for came in [Came::Word, Came::WordNotTaken, Came::HisMessage] {
        let (hub, owner, dir) = hub_that_runs(&format!("file-cut-{came:?}")).await;
        let node = StandIn::connect(&hub, &owner, 1).await;
        let (mine, request) = his_file(&hub, &owner, &node).await;
        say(&hub, &owner, &mine, "begin").await;
        let begin = node.started(&mine, 2).await;
        node.answers(&hub, &begin, None);
        marks(&hub, &node, &mine, 3, begun()).await;
        node.caught_up(&hub).await;

        match came {
            Came::HisMessage => {
                let mut wrote = pill_proto::command::ChannelReceived::text("iMessage", pill_proto::ChannelAddress { kind: "phone".into(), address: "+15550142".into() }, "and the logs", 2);
                wrote.id = Some("t9".into());
                hub.record.hub("received-t9".to_owned(), Command::HubChannelReceived(wrote)).await.unwrap();
            }
            _ => his_file_opens(&hub, &request, "t1").await,
        }
        let steered = node.steered(&mine).await;
        assert!(steered.message.text.starts_with(if came == Came::HisMessage { "and the logs" } else { HIS_FILE_OPENED }), "{came:?}: {}", steered.message.text);
        if came != Came::WordNotTaken {
            node.answers(&hub, &steered.id, None);
        }
        node.caught_up(&hub).await;

        // Handed back by its node, where it was not taken, as the carry-on
        // is prepared.
        let gate = dispatch::prep_gate::hold(&mine);
        marks(&hub, &node, &mine, 4, cut_short()).await;
        reading(&gate, 1).await;
        if came == Came::WordNotTaken {
            node.answers(&hub, &steered.id, Some("its turn is over"));
            preps(&hub).await;
        }
        gate.release();
        node.started(&mine, 3).await;
        let carry_on = node.last_start(&mine).expect("started").message;
        assert_eq!(carry_on.text, hub.config.carry_on, "{came:?}: the hub's own words alone");
        let on_the_line = carry_on.context.as_deref().unwrap_or_default().contains("iMessage");
        assert_eq!(on_the_line, came == Came::HisMessage, "{came:?}: {:?}", carry_on.context);
        node.caught_up(&hub).await;
        let row = row_of(&hub, &mine).await;
        match came {
            Came::WordNotTaken => {
                assert_eq!(heads(&row), [HIS_FILE_OPENED]);
                let word = &row.queued[0];
                assert!(word.opened_file && word.by == owner && word.directed_by.is_none() && word.attachments.len() == 1, "{word:?}");
            }
            _ => assert!(row.queued.is_empty(), "{:?}", heads(&row)),
        }
        stopped(hub, dir).await;
    }
}

/// A turn prepared, and then not to be sent yet (its node closing): what
/// came for it as it was prepared is kept with it, never folded into the
/// next message, and for one its node was sent before, a stop never goes
/// ahead of the start it is behind.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_came_for_a_turn_that_waits_is_kept_until_it_is_sent() {
    let (hub, owner, dir) = hub_that_runs("kept-waiting").await;
    let node = StandIn::connect(&hub, &owner, 1).await;

    // Never sent: its steer goes behind it once it is.
    let fresh = resting_thread(&hub, &owner, "Fresh").await;
    let gate = dispatch::prep_gate::hold(&fresh);
    say(&hub, &owner, &fresh, "begin").await;
    reading(&gate, 1).await;
    steer(&hub, &owner, &fresh, "and this").await;
    tell(&hub, Msg::NodeStopping { node: node.node.clone() });
    preps(&hub).await;
    gate.release();
    node.caught_up(&hub).await;
    assert!(node.told(&fresh).is_empty(), "nothing goes to a node that closes");
    assert_eq!(heads(&row_of(&hub, &fresh).await), ["begin"], "the steer is no message of its own");
    let written = || {
        let orders = crate::orders::PendingOrders::open(&hub.config.transcripts_path()).unwrap();
        orders.load().unwrap().remove(&fresh).unwrap_or_default().len()
    };
    assert_eq!(written(), 1, "a hub that stops now starts again with it");
    // One that comes as it waits goes behind the first, in order.
    steer(&hub, &owner, &fresh, "this too").await;
    node.caught_up(&hub).await;
    node.says_hello(&hub, 1);
    within("both steers are sent", || async { (node.told(&fresh).len() == 3).then_some(()) }).await;
    assert_eq!(node.told(&fresh), ["start begin", "steer and this", "steer this too"]);
    for id in node.frames.lock().unwrap().iter().filter_map(|frame| match frame {
        HubFrame::Steer(steer) if steer.thread == fresh => Some(steer.id.clone()),
        _ => None,
    }) {
        node.answers(&hub, &id, None);
    }
    node.caught_up(&hub).await;
    assert_eq!(written(), 0, "taken, it is written down no more");

    // Sent before, its connection dropped with no answer, and sent again.
    let resent = resting_thread(&hub, &owner, "Resent").await;
    say(&hub, &owner, &resent, "begin").await;
    node.started(&resent, 1).await;
    let gate = dispatch::prep_gate::hold(&resent);
    let node = StandIn::attach(&hub, node.node.clone(), 2);
    reading(&gate, 1).await;
    stop(&hub, &owner, &resent).await;
    tell(&hub, Msg::NodeStopping { node: node.node.clone() });
    preps(&hub).await;
    gate.release();
    node.caught_up(&hub).await;
    assert!(node.told(&resent).is_empty(), "the stop waits behind the start: {:?}", node.told(&resent));
    node.says_hello(&hub, 2);
    within("the stop is sent", || async { (node.told(&resent).len() == 2).then_some(()) }).await;
    assert_eq!(node.told(&resent), ["start begin", "stop"]);

    // Stopped as it waits, never sent: over at once, its steer held.
    let halted = resting_thread(&hub, &owner, "Halted").await;
    let gate = dispatch::prep_gate::hold(&halted);
    say(&hub, &owner, &halted, "begin").await;
    reading(&gate, 1).await;
    steer(&hub, &owner, &halted, "and this").await;
    tell(&hub, Msg::NodeStopping { node: node.node.clone() });
    preps(&hub).await;
    gate.release();
    node.caught_up(&hub).await;
    stop(&hub, &owner, &halted).await;
    node.caught_up(&hub).await;
    let row = row_of(&hub, &halted).await;
    assert!(row.turn.is_none(), "over: {:?}", row.state);
    assert_eq!(heads(&row), ["and this"]);
    node.says_hello(&hub, 2);
    node.caught_up(&hub).await;
    assert!(node.starts(&halted).is_empty());
    stopped(hub, dir).await;
}

/// Its node took the message of a turn being sent it again: what waits
/// behind that message is the next turn's, never started in this one.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_late_answer_as_a_turn_is_sent_again_never_starts_the_next_message_in_it() {
    let (hub, owner, dir) = hub_that_runs("resent-taken").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let thread = resting_thread(&hub, &owner, "Taken").await;
    say(&hub, &owner, &thread, "first").await;
    let first = node.started(&thread, 1).await;
    say(&hub, &owner, &thread, "second").await;
    let gate = dispatch::prep_gate::hold(&thread);
    let node = StandIn::attach(&hub, node.node.clone(), 2);
    reading(&gate, 1).await;
    let turn = turn_of(&row_of(&hub, &thread).await);
    node.answers(&hub, &first, None);
    within("the first is out of the queue", || async { (heads(&row_of(&hub, &thread).await) == ["second"]).then_some(()) }).await;
    gate.release();
    node.caught_up(&hub).await;
    let row = row_of(&hub, &thread).await;
    assert_eq!((turn_of(&row), heads(&row)), (turn.clone(), vec!["second"]));
    assert!(node.starts(&thread).is_empty(), "nothing more is sent for a turn its node has: {:?}", node.told(&thread));

    // That turn over, the next message runs in one of its own.
    end_turn(&hub, &thread, HowEnded::Completed).await;
    let second = node.started(&thread, 1).await;
    assert!(!second.contains(&turn), "{second} is of {turn}");
    assert_eq!(node.told(&thread), ["start second"]);
    stopped(hub, dir).await;
}

/// A turn over as it was being sent again takes its preparation with it: a
/// stop of the thread's next turn is that turn's at once, never held behind
/// one that is over.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_over_as_it_is_sent_again_never_holds_the_next_ones_stop() {
    let (hub, owner, dir) = hub_that_runs("resent-over").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let thread = resting_thread(&hub, &owner, "Over").await;
    say(&hub, &owner, &thread, "first").await;
    node.started(&thread, 1).await;
    say(&hub, &owner, &thread, "second").await;
    let gate = dispatch::prep_gate::hold(&thread);
    let node = StandIn::attach(&hub, node.node.clone(), 2);
    reading(&gate, 1).await;
    let over = turn_of(&row_of(&hub, &thread).await);
    end_turn(&hub, &thread, HowEnded::Interrupted).await;
    reading(&gate, 2).await;
    assert_ne!(turn_of(&row_of(&hub, &thread).await), over, "the next turn, prepared on its own");
    stop(&hub, &owner, &thread).await;
    // Both reads are still held: nothing waits for them.
    within("the next turn ends", || async { row_of(&hub, &thread).await.turn.is_none().then_some(()) }).await;
    gate.release();
    node.caught_up(&hub).await;
    assert!(node.starts(&thread).is_empty() && row_of(&hub, &thread).await.queued.is_empty());
    stopped(hub, dir).await;
}

/// A burst of turns done being prepared lets a message by after every few,
/// and none waits longer than it must where no message does.
#[tokio::test]
async fn prepared_turns_let_messages_by() {
    let (turns, mut prepared) = mpsc::unbounded_channel();
    let (messages, mut waiting) = mpsc::unbounded_channel();
    (0..10).for_each(|n| turns.send(n).unwrap());
    (0..3).for_each(|n| messages.send(n).unwrap());
    let mut in_a_row = 0;
    let mut took = String::new();
    for _ in 0..13 {
        took.push(match next_up(&mut prepared, &mut waiting, &mut in_a_row).await.expect("open") {
            NextUp::Prepared(_) => 't',
            NextUp::Message(_) => 'm',
        });
    }
    assert_eq!(took, "ttttmttttmttm");
    (0..6).for_each(|n| turns.send(n).unwrap());
    for _ in 0..6 {
        assert!(matches!(next_up(&mut prepared, &mut waiting, &mut in_a_row).await, Some(NextUp::Prepared(_))));
    }
    drop(messages);
    assert!(next_up(&mut prepared, &mut waiting, &mut in_a_row).await.is_none(), "no message can come any more");
}

/// A helper's turn is prepared again once the role of the thread it helps
/// only reads: its own row and role say nothing of it.
#[test]
fn a_helpers_turn_is_prepared_from_whether_the_thread_it_helps_only_reads() {
    let mut w = HiveWorld::new();
    let hidden = || pill_proto::ThreadOrigin::Hub { why: "a test".into(), hidden: false, scope: None };
    let helped = hive_role_thread(&mut w, "Helped", hidden(), None);
    // A role of its own, which stays as it is.
    let writer = serde_json::from_value(serde_json::json!({ "scope": { "kind": "project", "project": w.project }, "name": "Writer", "text": "When text goes outside." })).unwrap();
    let writer: pill_proto::RoleId = w.made(w.me.clone(), Command::RoleCreate(writer)).parse().unwrap();
    let create = serde_json::from_value(serde_json::json!({ "title": "Helper", "project": w.project, "role": writer, "origin": hidden(), "parent": { "thread": helped, "as": "helper" } })).unwrap();
    let helper: ThreadId = w.made(Actor::Hub, Command::ThreadCreate(create)).parse().unwrap();
    assert_eq!(w.row(&helper).role, Some(writer));
    let before = prep_basis(&w.store, &helper).unwrap();
    assert_eq!(before, prep_basis(&w.store, &helper).unwrap(), "the same while nothing changes");
    let (me, role) = (w.me.clone(), w.hive_role.clone());
    w.send(me, Command::RoleUpdate(serde_json::from_value(serde_json::json!({ "role": role, "reads_only": true })).unwrap())).unwrap();
    assert!(reads_only_of(&w.store, &w.row(&helper)).unwrap());
    assert_ne!(before, prep_basis(&w.store, &helper).unwrap());
}

/// A turn is prepared again once a machine says it can run an Isolated VM, or
/// no more, and once its VM is set otherwise: placed from what was so before,
/// it would wait for a VM that is there. Never for the VMs the machine has.
#[test]
fn a_turn_is_prepared_from_whether_a_machine_can_run_an_isolated_vm() {
    use pill_proto::command::NodeVmReported;
    use pill_proto::vm::{ActiveVm, VmReport, VmState};
    let mut w = HiveWorld::new();
    let thread = hive_role_thread(&mut w, "Placed", pill_proto::ThreadOrigin::Hub { why: "a test".into(), hidden: false, scope: None }, None);
    let pair = pill_proto::command::NodePair { id: None, name: "Studio".into(), public_key: format!("sha256:{}", "1a".repeat(32)) };
    let studio: NodeId = w.made(w.me.clone(), Command::NodePair(pair)).parse().unwrap();
    let basis = |w: &HiveWorld| prep_basis(&w.store, &thread).unwrap();
    let says = |w: &mut HiveWorld, report: VmReport| w.send(Actor::Hub, Command::HubNodeVmReported(NodeVmReported { node: studio.clone(), report })).unwrap();

    let silent = basis(&w);
    says(&mut w, VmReport::unavailable(pill_proto::VmDriverKind::None, "no KVM"));
    assert_eq!(silent, basis(&w), "it runs none, as one that said nothing");
    says(&mut w, VmReport { available: true, ..VmReport::default() });
    let able = basis(&w);
    assert_ne!(silent, able, "it can run one now");
    let running = ActiveVm { id: "vm-1".into(), compartment: None, thread: None, label: String::new(), started_at: 1, idle_since: None, state: VmState::Running, network: None };
    says(&mut w, VmReport { available: true, active: vec![running], ..VmReport::default() });
    assert_eq!(able, basis(&w), "the VMs it has are no part of it");

    // Its VM turned off, then kept off the network.
    let set = |w: &mut HiveWorld, args: serde_json::Value| w.send(w.me.clone(), serde_json::from_value(serde_json::json!({ "name": "node.vm_configure", "args": args })).unwrap()).unwrap();
    set(&mut w, serde_json::json!({ "node": studio, "enabled": false }));
    assert_ne!(able, basis(&w), "turned off");
    set(&mut w, serde_json::json!({ "node": studio, "enabled": true }));
    assert_eq!(able, basis(&w), "on again, as it was");
    set(&mut w, serde_json::json!({ "node": studio, "network": { "on": false, "lan": false, "tailnet": false } }));
    assert_ne!(able, basis(&w), "another network");
}

/// A turn prepared with no machine to run it: what was steered into it is a
/// message in the thread's queue at once, behind the turn's own (B67),
/// never kept out of sight for as long as no machine comes.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_steer_of_a_turn_with_nowhere_to_run_waits_in_the_queue() {
    let (hub, owner, dir) = hub_that_runs("nowhere").await;
    let thread = resting_thread(&hub, &owner, "Nowhere").await;
    let gate = dispatch::prep_gate::hold(&thread);
    say(&hub, &owner, &thread, "begin").await;
    reading(&gate, 1).await;
    steer(&hub, &owner, &thread, "and this").await;
    preps(&hub).await;
    assert_eq!(heads(&row_of(&hub, &thread).await), ["begin"], "held while it is prepared");
    gate.release();
    hub.settle().await;
    assert_eq!(heads(&row_of(&hub, &thread).await), ["begin", "and this"]);
    stopped(hub, dir).await;
}

/// A thread at rest on `node` after one turn, its node said to hold a
/// standalone compaction of it.
async fn resting_with_an_idle_compaction(hub: &crate::Hub, owner: &Actor, node: &StandIn, title: &str) -> ThreadId {
    let thread = resting_thread(hub, owner, title).await;
    say(hub, owner, &thread, "first").await;
    let first = node.started(&thread, 1).await;
    node.answers(hub, &first, None);
    node.caught_up(hub).await;
    end_turn(hub, &thread, HowEnded::Completed).await;
    node.caught_up(hub).await;
    hub.transcripts.set(&thread, Meta::Sent("compact-9-1".into()));
    thread
}

/// [`resting_with_an_idle_compaction`], its next turn being prepared.
async fn prepared_behind_an_idle_compaction(hub: &crate::Hub, owner: &Actor, node: &StandIn, title: &str) -> (ThreadId, dispatch::prep_gate::Held) {
    let thread = resting_with_an_idle_compaction(hub, owner, node, title).await;
    let gate = dispatch::prep_gate::hold(&thread);
    say(hub, owner, &thread, "second").await;
    reading(&gate, 1).await;
    (thread, gate)
}

fn sent_of(hub: &crate::Hub, thread: &ThreadId) -> String {
    hub.transcripts.view(thread).map(|view| view.sent).unwrap_or_default()
}

/// A stop as a turn is being prepared, its thread's node said to hold an
/// idle compaction it has not begun (away with it, say): the turn ends, its
/// message never run, and the compaction is still known for one, so its
/// start is never taken for a turn of the thread's.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stop_as_a_turn_is_prepared_keeps_what_its_node_holds_of_an_idle_compaction() {
    let (hub, owner, dir) = hub_that_runs("stop-idle-compaction").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let (thread, gate) = prepared_behind_an_idle_compaction(&hub, &owner, &node, "Idle").await;
    stop(&hub, &owner, &thread).await;
    within("its turn ends", || async { (row_of(&hub, &thread).await.state != ThreadState::Running).then_some(()) }).await;
    gate.release();
    node.caught_up(&hub).await;
    let row = row_of(&hub, &thread).await;
    assert!(row.turn.is_none() && row.queued.is_empty(), "stopped, never run again: {:?} {:?}", row.state, heads(&row));
    assert_eq!(node.starts(&thread).len(), 1, "nothing of it was sent");
    assert_eq!(sent_of(&hub, &thread), "compact-9-1", "what its node holds is still known for a compaction");
    stopped(hub, dir).await;
}

/// An idle compaction held again (its node back with it) as its thread's
/// next turn is being prepared: the turn waits behind it, never sent beside
/// it, and a stop then is the compaction's to carry out: its node is told,
/// and the turn ends once it says the compaction did, no turn after it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_prepared_as_an_idle_compaction_is_held_again_waits_and_stops_with_it() {
    let (hub, owner, dir) = hub_that_runs("prep-held-again").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let (thread, gate) = prepared_behind_an_idle_compaction(&hub, &owner, &node, "Held again").await;
    let turn = turn_of(&row_of(&hub, &thread).await);
    tell(&hub, Msg::Reconcile { node: None, conn: None });
    within("the compaction is held again, the turn behind it", || async { (sent_of(&hub, &thread) == format!("{turn}:compact-9-1")).then_some(()) }).await;

    stop(&hub, &owner, &thread).await;
    preps(&hub).await;
    gate.release();
    node.caught_up(&hub).await;
    assert_eq!(node.told(&thread), ["start first", "stop"], "never sent beside the compaction, which is stopped");
    let row = row_of(&hub, &thread).await;
    assert_eq!(row.turn.as_ref().map(ToString::to_string), Some(turn.clone()), "its turn ends with the compaction, not before");

    let piece = |seq: u64, mark: TurnMark| wire::EntryFrame { thread: thread.clone(), seq, at: 0, block: seq, open: false, entry: None, detail: None, turn: Some(mark), ask: None, retract: false };
    for piece in [
        piece(1, TurnMark::Started { harness: None, model: None, member: false, grant: None, turn_id: None }),
        piece(2, TurnMark::Ended { outcome: TurnOutcome::Interrupted, error: None, how: None, grant: None, prompt_persisted: false, turn_id: None }),
    ] {
        assert!(matches!(hub.transcripts.take(&node.node, &piece), crate::transcripts::Taken::Next), "piece {}", piece.seq);
        hub.transcripts.write(&node.node, piece).await;
    }
    within("its turn ends", || async { row_of(&hub, &thread).await.turn.is_none().then_some(()) }).await;
    node.caught_up(&hub).await;
    let row = row_of(&hub, &thread).await;
    assert!(row.turn.is_none() && row.queued.is_empty(), "stopped, never run again: {:?} {:?}", row.state, heads(&row));
    assert_eq!(row.last_turn.as_ref().map(|last| (last.turn.to_string(), last.how)), Some((turn, HowEnded::Interrupted)));
    assert_eq!(node.starts(&thread).len(), 1);
    stopped(hub, dir).await;
}

/// An idle compaction's start told as its node is back on a new connection
/// not yet taken up: no turn of the thread's begins for it. Taken up without
/// it, it is let go, and the next message runs.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_idle_compactions_start_told_before_its_node_is_taken_up_begins_no_turn() {
    let (hub, owner, dir) = hub_that_runs("late-idle-start").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let thread = resting_with_an_idle_compaction(&hub, &owner, &node, "Late").await;
    // Its line is put, its `NodeUp` still to come.
    let (line, _rx) = hub.nodes.outbox().line();
    hub.nodes.outbox().put(&node.node, 2, line);
    let mark = TurnMark::Started { harness: None, model: None, member: false, grant: None, turn_id: None };
    let start = wire::EntryFrame { thread: thread.clone(), seq: 1, at: 0, block: 1, open: false, entry: None, detail: None, turn: Some(mark), ask: None, retract: false };
    assert!(matches!(hub.transcripts.take(&node.node, &start), crate::transcripts::Taken::Next));
    hub.transcripts.write(&node.node, start).await;
    hub.settle().await;
    let row = row_of(&hub, &thread).await;
    assert!(row.turn.is_none() && matches!(row.state, ThreadState::Warm | ThreadState::Asleep), "no turn begun for it: {:?} {:?}", row.state, row.turn);

    let back = StandIn::attach(&hub, node.node.clone(), 3);
    back.caught_up(&hub).await;
    assert_eq!(sent_of(&hub, &thread), "", "let go once its node is taken up without it");
    say(&hub, &owner, &thread, "second").await;
    back.started(&thread, 1).await;
    assert_eq!(back.told(&thread).last().map(String::as_str), Some("start second"));
    stopped(hub, dir).await;
}

/// An idle compaction told what the member's `thread.compact` asks, a
/// message come behind it, is let go at its deadline and runs after all: its
/// end meets that ask, so the thread's turn after is never compacted again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_idle_compaction_let_go_that_runs_after_all_meets_the_ask_it_carried() {
    let (hub, owner, dir) = hub_that_runs_in("idle-compaction-late", "claude-code").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let thread = resting_thread(&hub, &owner, "Idle, late").await;
    say(&hub, &owner, &thread, "first").await;
    let first = node.started(&thread, 1).await;
    let made = node.frames.lock().unwrap().iter().find_map(|frame| match frame {
        HubFrame::CreateThread(create) if create.thread == thread => Some(create.id.clone()),
        _ => None,
    });
    node.answers(&hub, &made.expect("made on its node first"), None);
    node.answers(&hub, &first, None);
    marks(&hub, &node, &thread, 1, begun()).await;
    marks(&hub, &node, &thread, 2, done()).await;
    let last = within("its first turn is over", || async { row_of(&hub, &thread).await.last_turn }).await;
    hub.settle().await;

    owner_does(&hub, &owner, "thread.compact", serde_json::json!({ "thread": thread })).await;
    hub.settle().await;
    hub.compact_standalone(&thread, last.at, None);
    node.started(&thread, 2).await;
    let compact = node.last_start(&thread).unwrap();
    assert!(compact.compact.is_some(), "an idle compaction: {}", compact.message.text);
    node.answers(&hub, &compact.id, None);
    say(&hub, &owner, &thread, "Where were we?").await;
    within("its message waits behind it", || async { last_handed_turn(&hub, &thread) }).await;
    let turn = turn_of(&row_of(&hub, &thread).await);

    let gate = dispatch::prep_gate::hold(&thread);
    tell(&hub, Msg::CompactDue { thread: thread.clone(), message: compact.message.id.clone() });
    reading(&gate, 1).await;
    assert_eq!(last_handed(&hub, &thread), "", "let go at its deadline");
    marks(&hub, &node, &thread, 3, begun()).await;
    marks(&hub, &node, &thread, 4, done()).await;
    never_held_again(&hub, &node, &thread, &gate, &turn, 3).await;

    let start = node.last_start(&thread).unwrap();
    node.answers(&hub, &start.id, None);
    marks(&hub, &node, &thread, 5, begun()).await;
    marks(&hub, &node, &thread, 6, done()).await;
    within("its turn is over", || async { row_of(&hub, &thread).await.turn.is_none().then_some(()) }).await;
    say(&hub, &owner, &thread, "third").await;
    node.started(&thread, 4).await;
    let next = node.last_start(&thread).unwrap();
    assert!(next.compact.is_none() && next.message.text.contains("third"), "the ask was met, so no second compaction: {}", next.message.text);
    stopped(hub, dir).await;
}

/// The record's turn what `thread`'s node was handed last is of, if any.
fn last_handed_turn(hub: &crate::Hub, thread: &ThreadId) -> Option<String> {
    sent_parts(&hub.transcripts.view(thread)?.sent).0.map(str::to_owned)
}

// --------------------------------------------- behind a cut turn, on a real hub

/// A hub no node connects to, quick to say so: its stale sweep far off, so
/// a turn is asked for only by what the test does.
fn nodeless(name: &str) -> (crate::Config, Arc<crate::ManualClock>, Actor, std::path::PathBuf) {
    let dir = folder(name);
    let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
    let mut config = crate::Config::at(&dir);
    config.ghost_turn_ms = 600_000;
    config.no_node_ms = 50;
    let member = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    (config, clock, Actor::Member { member }, dir)
}

/// A thread of the hub's told `text`, its turn ended as no node was there:
/// at rest, `text` refused at the head of its queue. Then that turn is kept
/// as one cut mid-flight and still to be taken up.
async fn refused_behind_a_cut(hub: &crate::Hub, key: &str, text: &str, hidden: bool) -> Thread {
    let origin = pill_proto::ThreadOrigin::Hub { why: "a test".into(), hidden, scope: None };
    let create: pill_proto::command::ThreadCreate = serde_json::from_value(serde_json::json!({ "title": "Cut", "origin": origin, "first_message": text })).unwrap();
    let made = hub.record.apply(pill_proto::Envelope::new(format!("made-{key}"), Actor::Hub, Command::ThreadCreate(create))).await.unwrap_or_else(|why| panic!("refused: {why:?}")).output;
    let Output::Created { row } = made else { panic!("{made:?}") };
    let id: ThreadId = row.id.parse().unwrap();
    let row = turn_ended_since(hub, &id, None).await;
    let turn = row.last_turn.as_ref().unwrap().turn.to_string();
    let cut = crate::transcripts::PendingRecovery { turn, seq: 1, at: 1_900_000_000_000, why: "a test".into(), ..Default::default() };
    hub.transcripts.set_durable(&id, Meta::PendingRecovery(Some(Box::new(cut)))).await;
    row
}

/// Sends `thread` a line of the hub's own.
async fn hub_says(hub: &crate::Hub, thread: &ThreadId, text: &str) {
    let command = Command::ThreadSend(serde_json::from_value(serde_json::json!({ "thread": thread, "text": text })).unwrap());
    hub.record.apply(pill_proto::Envelope::new(format!("says-{text}"), Actor::Hub, command)).await.unwrap_or_else(|why| panic!("refused: {why:?}"));
}

/// No turn of the thread was asked for since `cut` was read. Its row now.
async fn no_turn_since(hub: &crate::Hub, cut: &Thread) -> Thread {
    hub.settle().await;
    let row = row_of(hub, &cut.id).await;
    assert!(matches!(row.state, ThreadState::Warm | ThreadState::Asleep), "no turn asked for: {:?}", row.state);
    assert_eq!(row.last_turn.as_ref().map(|last| &last.turn), cut.last_turn.as_ref().map(|last| &last.turn), "no turn since the cut one");
    row
}

/// The thread once at rest with a last turn other than `before`'s, and the
/// runner done with its end.
async fn turn_ended_since(hub: &crate::Hub, id: &ThreadId, before: Option<&Thread>) -> Thread {
    let seen = before.and_then(|row| row.last_turn.as_ref()).map(|last| last.turn.clone());
    let until = Instant::now() + Duration::from_secs(20);
    loop {
        let row = row_of(hub, id).await;
        let ended = row.last_turn.as_ref().is_some_and(|last| Some(&last.turn) != seen.as_ref());
        if ended && matches!(row.state, ThreadState::Warm | ThreadState::Asleep) {
            hub.settle().await;
            return row;
        }
        assert!(Instant::now() < until, "no turn of it ended: {row:?}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// itm_01MAGYV6SD4JS6JMZHR72BA256: a hidden check-in's refused head is
/// lifted as wedging it once a newer message waits behind it
/// (`wedged_lift`), but never while its cut turn is still to be taken up:
/// asked for a turn (`want_as_read`), it asks for none. Let go of, it does.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_check_ins_head_behind_a_cut_turn_is_never_lifted_as_wedging_it() {
    let (config, clock, _owner, dir) = nodeless("wedged-cut");
    let hub = crate::Hub::start(config, clock.clone()).await.unwrap();
    let cut = refused_behind_a_cut(&hub, "check-in", "Check in", true).await;
    hub_says(&hub, &cut.id, "Check in again").await;
    let row = no_turn_since(&hub, &cut).await;
    assert!(wedged_check_in(&row, false), "a newer message behind its refused head: {row:?}");

    hub.transcripts.set_durable(&cut.id, Meta::PendingRecovery(None)).await;
    // Each failed start told apart by when it was.
    clock.advance(1_000);
    hub_says(&hub, &cut.id, "Check in once more").await;
    hub.settle().await;
    // Asked for, whatever comes of it: with no node there, one failed start
    // follows another as each head is lifted.
    let after = row_of(&hub, &cut.id).await;
    let turn = |row: &Thread| (row.turn.clone(), row.last_turn.as_ref().map(|last| last.turn.clone()));
    assert_ne!(turn(&after), turn(&row), "a turn asked for once nothing is kept of the cut one: {after:?}");
    hub.stop().await;
    let _ = std::fs::remove_dir_all(&dir);
}

/// A turn asked for with the queue changed since the cut and the runner yet
/// to hear of it (as the end of the cut turn asks for the next, a moment
/// after): the message refused cancelled, or a line of the hub's come into
/// an empty queue, what heads it now waits for the carry-on all the same.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_head_the_runner_has_not_heard_of_waits_behind_a_cut_turn() {
    let (config, clock, owner, dir) = nodeless("unheard-head");
    let hub = crate::Hub::start(config, clock.clone()).await.unwrap();
    let cut = refused_behind_a_cut(&hub, "unheard", "First", false).await;
    let cancel = |message: String| {
        let command = Command::ThreadQueuedCancel(serde_json::from_value(serde_json::json!({ "thread": cut.id, "message": message })).unwrap());
        hub.record.apply(pill_proto::Envelope::new(format!("cancel-{message}"), owner.clone(), command))
    };
    let look = || tell(&hub, Msg::Reconcile { node: None, conn: None });

    hub_says(&hub, &cut.id, "Second").await;
    let row = no_turn_since(&hub, &cut).await;
    let (first, second) = (row.queued[0].id.clone(), row.queued[1].id.clone());
    // Looked at with the cancel committed, its event waiting behind.
    let release = hub.pause_runner().await;
    look();
    cancel(first).await.unwrap_or_else(|why| panic!("refused: {why:?}"));
    let _ = release.send(());
    let row = no_turn_since(&hub, &cut).await;
    assert_eq!(row.queued.iter().map(|message| &message.id).collect::<Vec<_>>(), vec![&second]);

    // Its queue emptied, then a line come into it, seen the same way.
    cancel(second).await.unwrap_or_else(|why| panic!("refused: {why:?}"));
    assert!(no_turn_since(&hub, &cut).await.queued.is_empty());
    let release = hub.pause_runner().await;
    look();
    hub_says(&hub, &cut.id, "Third").await;
    let _ = release.send(());
    let row = no_turn_since(&hub, &cut).await;
    assert_eq!(row.queued.len(), 1);

    // Someone's words run it, as ever.
    clock.advance(1_000);
    let command = Command::ThreadSend(serde_json::from_value(serde_json::json!({ "thread": cut.id, "text": "Go on" })).unwrap());
    hub.record.apply(pill_proto::Envelope::new("go-on", owner.clone(), command)).await.unwrap_or_else(|why| panic!("refused: {why:?}"));
    turn_ended_since(&hub, &cut.id, Some(&row)).await;
    hub.stop().await;
    let _ = std::fs::remove_dir_all(&dir);
}

/// A hub stopped after it queued a cut turn's carry-on, before it kept that
/// it had: started again, it runs the carry-on at once, never refusing it
/// behind the very turn it takes up. Any other message there waits.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_carry_on_queued_as_the_hub_stopped_is_run_at_its_start() {
    let (config, clock, _owner, dir) = nodeless("carry-on-start");
    let hub = crate::Hub::start(config.clone(), clock.clone()).await.unwrap();
    let carry_on = refused_behind_a_cut(&hub, "carry-on", &config.carry_on, false).await;
    let other = refused_behind_a_cut(&hub, "other", "Something else", false).await;
    hub.stop().await;

    // Each failed start told apart by when it was.
    clock.advance(1_000);
    let hub = crate::Hub::start(config, clock).await.unwrap();
    turn_ended_since(&hub, &carry_on.id, Some(&carry_on)).await;
    no_turn_since(&hub, &other).await;
    hub.stop().await;
    let _ = std::fs::remove_dir_all(&dir);
}

// -------- a stop as a turn is picked up (itm_01MAC0G2Z1G1C885W7JHTN0JJD)

impl StandIn {
    /// The last stop of `thread` it was sent.
    async fn stop_of(&self, thread: &ThreadId) -> String {
        within("the stop is sent", || async {
            self.frames.lock().unwrap().iter().rev().find_map(|frame| match frame {
                HubFrame::Interrupt(order) if order.thread == *thread => Some(order.id.clone()),
                _ => None,
            })
        })
        .await
    }

    /// Its line drops: gone, as the hub is told at `at`.
    async fn goes(&self, hub: &crate::Hub, at: Millis) {
        hub.nodes.outbox().drop_node(&self.node, "for the test");
        tell(hub, Msg::NodeDown { node: self.node.clone(), at });
        hub.settle().await;
    }

    /// `thread` made on it, a first turn of it run to its end there.
    async fn ran_once(&self, hub: &crate::Hub, owner: &Actor, title: &str) -> ThreadId {
        let thread = resting_thread(hub, owner, title).await;
        say(hub, owner, &thread, "before").await;
        let first = self.started(&thread, 1).await;
        self.answers(hub, &first, None);
        self.caught_up(hub).await;
        end_turn(hub, &thread, HowEnded::Completed).await;
        self.caught_up(hub).await;
        assert!(row_of(hub, &thread).await.queued.is_empty());
        thread
    }
}

/// `thread`'s stopped turn is over, with `queued` left in its queue.
async fn over_with(hub: &crate::Hub, thread: &ThreadId, turn: &str, queued: &[&str]) -> Thread {
    let row = within("the stopped turn ends", || async {
        let row = row_of(hub, thread).await;
        row.last_turn.as_ref().is_some_and(|last| last.turn.to_string() == turn).then_some(row)
    })
    .await;
    assert_eq!(row.last_turn.as_ref().map(|last| last.how), Some(HowEnded::Interrupted), "{:?}", row.last_turn);
    assert_eq!(heads(&row), queued, "{:?}", row.state);
    row
}

/// A turn that waits to be sent (its node closing), of a thread that ran on
/// that node before: the node was never sent it, so there is nothing for it
/// to stop. The stop ends the turn in the hub, its message with it; what was
/// queued behind it runs, and the stopped message never does.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stop_of_a_turn_never_sent_to_the_threads_node_takes_its_message_with_it() {
    let (hub, owner, dir) = hub_that_runs("stop-unsent").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let alone = node.ran_once(&hub, &owner, "Alone").await;
    let behind = node.ran_once(&hub, &owner, "Behind").await;
    tell(&hub, Msg::NodeStopping { node: node.node.clone() });
    for thread in [&alone, &behind] {
        say(&hub, &owner, thread, "stopped").await;
        node.caught_up(&hub).await;
        within("prepared, and waiting", || async { (!preps(&hub).await.1.contains(thread)).then_some(()) }).await;
    }
    say(&hub, &owner, &behind, "next").await;
    let (first, second) = (turn_of(&row_of(&hub, &alone).await), turn_of(&row_of(&hub, &behind).await));
    // The node says each stop is done, as it does of one with nothing to stop.
    for thread in [&alone, &behind] {
        stop(&hub, &owner, thread).await;
        let order = node.stop_of(thread).await;
        node.answers(&hub, &order, None);
    }
    let row = over_with(&hub, &alone, &first, &[]).await;
    assert!(row.turn.is_none(), "{:?}", row.state);
    over_with(&hub, &behind, &second, &["next"]).await;
    node.says_hello(&hub, 1);
    node.started(&behind, 2).await;
    node.caught_up(&hub).await;
    assert_eq!(node.starts(&alone).len(), 1, "never sent: {:?}", node.told(&alone));
    assert!(!node.told(&behind).contains(&"start stopped".to_owned()), "{:?}", node.told(&behind));
    assert_eq!(node.told(&behind).last().map(String::as_str), Some("start next"));
    stopped(hub, dir).await;
}

/// The same with the thread's node away: the stop is not kept for a node
/// that has nothing of the turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stop_of_a_turn_waiting_for_its_away_node_ends_it_at_once() {
    let (hub, owner, dir) = hub_that_runs("stop-unsent-away").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let thread = node.ran_once(&hub, &owner, "Away").await;
    node.goes(&hub, 1_900_000_000_000).await;
    say(&hub, &owner, &thread, "stopped").await;
    // The runner has it: stopped sooner, it would end as one still prepared.
    hub.settle().await;
    within("prepared, and waiting", || async {
        let row = row_of(&hub, &thread).await;
        (row.state == ThreadState::Running && preps(&hub).await.1.is_empty()).then_some(())
    })
    .await;
    let turn = turn_of(&row_of(&hub, &thread).await);
    stop(&hub, &owner, &thread).await;
    over_with(&hub, &thread, &turn, &[]).await;
    let node = StandIn::attach(&hub, node.node.clone(), 2);
    node.caught_up(&hub).await;
    assert!(node.starts(&thread).is_empty(), "{:?}", node.told(&thread));
    stopped(hub, dir).await;
}

/// Sent, and never answered: its node says the stop is done and shows no
/// turn. The look at the turn after that takes its message out too, and not
/// the one queued behind it, which runs.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stop_done_before_the_start_is_answered_takes_the_message_with_the_turn() {
    let (hub, owner, dir) = hub_that_runs("stop-check").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let thread = resting_thread(&hub, &owner, "Unanswered").await;
    say(&hub, &owner, &thread, "stopped").await;
    let start = node.started(&thread, 1).await;
    say(&hub, &owner, &thread, "next").await;
    let turn = turn_of(&row_of(&hub, &thread).await);
    stop(&hub, &owner, &thread).await;
    let order = node.stop_of(&thread).await;
    node.answers(&hub, &order, None);
    over_with(&hub, &thread, &turn, &["next"]).await;
    let next = node.started(&thread, 2).await;
    assert_eq!(node.told(&thread), ["start stopped", "stop", "start next"]);
    // Its answers, come late, touch nothing of the turn that runs now.
    for late in [None, Some("the run was refused")] {
        node.answers(&hub, &start, late);
        node.caught_up(&hub).await;
        let row = row_of(&hub, &thread).await;
        assert_eq!((row.state, heads(&row)), (ThreadState::Running, vec!["next"]), "late: {late:?}");
    }
    node.answers(&hub, &next, None);
    node.caught_up(&hub).await;
    assert!(row_of(&hub, &thread).await.queued.is_empty());
    stopped(hub, dir).await;
}

/// An engine stopped as it takes a run up refuses the run, and its node
/// answers the start as refused, not as stopped. Asked to stop, that is the
/// stop: its message is not refused, left in the queue for good behind an
/// interrupted turn, whichever the hub hears of first, the refusal or the
/// turn's end.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_start_refused_as_it_is_stopped_leaves_nothing_queued() {
    let (hub, owner, dir) = hub_that_runs("stop-refused").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    for ended_first in [false, true] {
        let thread = resting_thread(&hub, &owner, &format!("Refused {ended_first}")).await;
        say(&hub, &owner, &thread, "stopped").await;
        let start = node.started(&thread, 1).await;
        let turn = turn_of(&row_of(&hub, &thread).await);
        stop(&hub, &owner, &thread).await;
        node.stop_of(&thread).await;
        if ended_first {
            end_turn(&hub, &thread, HowEnded::Interrupted).await;
        }
        node.answers(&hub, &start, Some("the run was refused"));
        node.caught_up(&hub).await;
        let row = over_with(&hub, &thread, &turn, &[]).await;
        assert!(row.turn.is_none(), "{:?}", row.state);
        // Nothing is held back by a refusal: the next message runs.
        say(&hub, &owner, &thread, "next").await;
        node.started(&thread, 2).await;
        assert_eq!(node.told(&thread), ["start stopped", "stop", "start next"]);
    }
    stopped(hub, dir).await;
}

/// Its node goes for good with the stop still to reach it: the turn is over
/// as a stopped one, its message neither refused nor kept for that node.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stop_whose_node_never_comes_back_leaves_nothing_queued() {
    let (hub, owner, dir) = hub_that_runs("stop-away").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let thread = resting_thread(&hub, &owner, "Gone").await;
    say(&hub, &owner, &thread, "stopped").await;
    node.started(&thread, 1).await;
    let turn = turn_of(&row_of(&hub, &thread).await);
    let at = 1_900_000_000_000;
    node.goes(&hub, at).await;
    stop(&hub, &owner, &thread).await;
    hub.settle().await;
    assert_eq!(row_of(&hub, &thread).await.state, ThreadState::Running, "its node may still have it");
    tell(&hub, Msg::AwayCheck { node: node.node.clone(), since: at });
    let row = over_with(&hub, &thread, &turn, &[]).await;
    assert!(row.turn.is_none(), "{:?}", row.state);
    let node = StandIn::attach(&hub, node.node.clone(), 2);
    node.caught_up(&hub).await;
    assert!(node.starts(&thread).is_empty(), "{:?}", node.told(&thread));
    stopped(hub, dir).await;
}

/// The same for a turn that waited for its node, which was said to hold an
/// idle compaction of the thread as it went: with no node come to run it, the
/// turn is over with its message, and the compaction is still known for one,
/// so its start is never taken for a turn of the thread's.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stop_of_a_turn_no_node_came_for_keeps_what_its_node_holds_of_an_idle_compaction() {
    let (hub, owner, dir) = hub_that_runs("stop-no-node-idle").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let thread = resting_with_an_idle_compaction(&hub, &owner, &node, "Idle, away").await;
    let at = 1_900_000_000_000;
    node.goes(&hub, at).await;
    say(&hub, &owner, &thread, "stopped").await;
    // The runner has it: stopped sooner, it would end as one still prepared.
    hub.settle().await;
    within("prepared, and waiting", || async {
        let row = row_of(&hub, &thread).await;
        (row.state == ThreadState::Running && preps(&hub).await.1.is_empty()).then_some(())
    })
    .await;
    let turn = turn_of(&row_of(&hub, &thread).await);
    stop(&hub, &owner, &thread).await;
    hub.settle().await;
    assert_eq!(row_of(&hub, &thread).await.state, ThreadState::Running, "its node may run the compaction still");
    // Waiting since the clock's one time.
    tell(&hub, Msg::NoNodeCheck { thread: thread.clone(), since: at });
    let row = over_with(&hub, &thread, &turn, &[]).await;
    assert!(row.turn.is_none(), "{:?}", row.state);
    hub.settle().await;
    assert_eq!(sent_of(&hub, &thread), "compact-9-1", "what its node holds is still known for a compaction");
    stopped(hub, dir).await;
}

/// A compaction went ahead of the turn's message to a node away since. That
/// node's line is put, its `NodeUp` still to be taken: it may be running the
/// compaction yet, so a stop is kept for it, never settled as of a turn no
/// node has. Taken up without it, the stop ends the turn, its message with it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stop_behind_a_compaction_waits_for_its_nodes_return_to_be_taken_up() {
    let (hub, owner, dir) = hub_that_runs("stop-compaction-node-up").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let thread = node.ran_once(&hub, &owner, "Compacted, away").await;
    node.goes(&hub, 1_900_000_000_000).await;
    say(&hub, &owner, &thread, "stopped").await;
    // The runner has it: stopped sooner, it would end as one still prepared.
    hub.settle().await;
    within("prepared, and waiting", || async {
        let row = row_of(&hub, &thread).await;
        (row.state == ThreadState::Running && preps(&hub).await.1.is_empty()).then_some(())
    })
    .await;
    let turn = turn_of(&row_of(&hub, &thread).await);
    hub.transcripts.set(&thread, Meta::Sent(format!("{turn}:compact-9-1")));
    // Its line is put, its `NodeUp` still to come.
    let (line, _rx) = hub.nodes.outbox().line();
    hub.nodes.outbox().put(&node.node, 2, line);
    stop(&hub, &owner, &thread).await;
    hub.settle().await;
    let row = row_of(&hub, &thread).await;
    assert_eq!((row.state, heads(&row)), (ThreadState::Running, vec!["stopped"]), "its node may run the compaction still");

    let back = StandIn::attach(&hub, node.node.clone(), 3);
    back.caught_up(&hub).await;
    over_with(&hub, &thread, &turn, &[]).await;
    assert!(back.starts(&thread).is_empty(), "{:?}", back.told(&thread));
    stopped(hub, dir).await;
}

/// Its node took the message, so what waits in the queue is a later one: a
/// stop, whichever way its turn's end is told, leaves that one to run.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stop_after_its_node_took_the_message_keeps_what_waits_behind_it() {
    let (hub, owner, dir) = hub_that_runs("stop-taken").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    for by_node in [false, true] {
        let thread = resting_thread(&hub, &owner, &format!("Taken {by_node}")).await;
        say(&hub, &owner, &thread, "stopped").await;
        let start = node.started(&thread, 1).await;
        say(&hub, &owner, &thread, "next").await;
        node.answers(&hub, &start, None);
        node.caught_up(&hub).await;
        let row = row_of(&hub, &thread).await;
        assert_eq!(heads(&row), ["next"]);
        stop(&hub, &owner, &thread).await;
        let order = node.stop_of(&thread).await;
        match by_node {
            true => end_turn(&hub, &thread, HowEnded::Interrupted).await,
            false => node.answers(&hub, &order, None),
        }
        over_with(&hub, &thread, &turn_of(&row), &["next"]).await;
        node.started(&thread, 2).await;
        assert_eq!(node.told(&thread), ["start stopped", "stop", "start next"]);
    }
    stopped(hub, dir).await;
}

/// A project's stop is no stop of the message: a turn parked with it, sent
/// to its node or not, keeps its message in the queue.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_projects_stop_keeps_the_message_of_a_turn_never_begun() {
    let (hub, owner, dir) = hub_that_runs("stop-parks").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    for sent in [true, false] {
        let make = |id: String, name: &str, args: serde_json::Value| {
            let command = serde_json::from_value(serde_json::json!({ "name": name, "args": args })).unwrap();
            hub.record.apply(pill_proto::Envelope::new(id, owner.clone(), command))
        };
        let created = |output: Output| match output {
            Output::Created { row } => row.id,
            other => panic!("{other:?}"),
        };
        let project = created(make(format!("project-{sent}"), "project.create", serde_json::json!({ "name": format!("Launch {sent}") })).await.unwrap().output);
        let thread: ThreadId = created(make(format!("thread-{sent}"), "thread.create", serde_json::json!({ "title": "Parked", "project": project })).await.unwrap().output).parse().unwrap();
        if !sent {
            tell(&hub, Msg::NodeStopping { node: node.node.clone() });
        }
        say(&hub, &owner, &thread, "kept").await;
        let start = if sent { Some(node.started(&thread, 1).await) } else { None };
        node.caught_up(&hub).await;
        owner_does(&hub, &owner, "project.stop", serde_json::json!({ "project": project, "reason": "for the night" })).await;
        if let Some(start) = start {
            let applied = wire::Applied { id: start, ok: false, error: Some(wire::STOPPED_BEFORE_BEGAN.into()), stopped: true, rotated: false };
            tell(&hub, Msg::Applied { node: node.node.clone(), applied });
        }
        node.caught_up(&hub).await;
        let row = row_of(&hub, &thread).await;
        // Parked, or waiting in the queue for its project to go on.
        assert!(matches!(row.state, ThreadState::Parked | ThreadState::Queued), "sent: {sent}: {:?}", row.state);
        assert_eq!(heads(&row), ["kept"], "sent: {sent}");
        assert_eq!(row.last_turn.as_ref().and_then(|last| last.reason.as_deref()), Some(PROJECT_STOPPED), "sent: {sent}");
    }
    stopped(hub, dir).await;
}

/// The owner's words `text`, the first piece of `thread`'s transcript, as its
/// node wrote them: what `thread.edit` edits.
async fn wrote_first(hub: &crate::Hub, node: &StandIn, owner: &Actor, thread: &ThreadId, text: &str) {
    let Actor::Member { member } = owner else { panic!("{owner:?}") };
    let entry = pill_proto::transcript::EntryBody::Message { from: MessageFrom::Member { member: member.clone() }, text: text.into(), mentions: Vec::new(), files: Vec::new(), via: None, in_app: true, via_from: None, sender_name: None, attached: None };
    let piece = wire::EntryFrame { thread: thread.clone(), seq: 1, at: 1, block: 1, open: false, entry: Some(entry), detail: None, turn: None, ask: None, retract: false };
    assert_eq!(hub.transcripts.take(&node.node, &piece), crate::transcripts::Taken::Next);
    hub.transcripts.write(&node.node, piece).await;
    hub.transcripts.flush().await;
}

async fn edit(hub: &crate::Hub, owner: &Actor, thread: &ThreadId, text: &str) {
    owner_does(hub, owner, "thread.edit", serde_json::json!({ "thread": thread, "message": 1, "text": text })).await;
}

/// The turn `thread` runs, prepared and left waiting to be sent.
async fn waiting_turn(hub: &crate::Hub, thread: &ThreadId, but: &str) -> String {
    within("a turn, prepared and waiting", || async {
        let row = row_of(hub, thread).await;
        let turn = row.turn.as_ref().filter(|_| row.state == ThreadState::Running).map(ToString::to_string).filter(|turn| turn != but)?;
        hub.settle().await;
        preps(hub).await.1.is_empty().then_some(turn)
    })
    .await
}

/// Review 1 P1-1: an edit stops the turn that runs and puts the edited
/// message at the head of the queue at once. The stop takes out the message
/// that turn was being prepared with, never the edit, which runs next.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_edit_as_a_turn_is_prepared_runs_and_the_turn_it_stopped_does_not() {
    let (hub, owner, dir) = hub_that_runs("edit-prep").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let thread = node.ran_once(&hub, &owner, "Edited").await;
    wrote_first(&hub, &node, &owner, &thread, "before").await;
    let gate = dispatch::prep_gate::hold(&thread);
    say(&hub, &owner, &thread, "stopped").await;
    reading(&gate, 1).await;
    let turn = turn_of(&row_of(&hub, &thread).await);
    edit(&hub, &owner, &thread, "the edit").await;
    over_turn(&hub, &thread, &turn).await;
    assert_eq!(heads(&row_of(&hub, &thread).await), ["the edit"], "the stopped message alone is out");
    gate.release();
    let next = node.started(&thread, 2).await;
    node.answers(&hub, &next, None);
    node.caught_up(&hub).await;
    let told = node.told(&thread);
    assert!(told.last().is_some_and(|last| last.contains("the edit")), "{told:?}");
    assert!(!told.iter().any(|told| told.contains("start stopped")), "{told:?}");
    stopped(hub, dir).await;
}

/// `thread`'s turn `turn` is over, whatever runs since.
async fn over_turn(hub: &crate::Hub, thread: &ThreadId, turn: &str) {
    within("the turn is over", || async { row_of(hub, thread).await.last_turn.as_ref().is_some_and(|last| last.turn.to_string() == turn).then_some(()) }).await;
}

/// Review 1 P1-1: edited again while the first edit's turn waits to be sent,
/// the second edit replaces the first in the queue and stops its turn: the
/// last edit runs, and what waited behind it is still there.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_edit_edited_again_as_its_turn_waits_runs_as_last_edited() {
    let (hub, owner, dir) = hub_that_runs("edit-again").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let thread = node.ran_once(&hub, &owner, "Edited twice").await;
    wrote_first(&hub, &node, &owner, &thread, "before").await;
    tell(&hub, Msg::NodeStopping { node: node.node.clone() });
    edit(&hub, &owner, &thread, "the first edit").await;
    let first = waiting_turn(&hub, &thread, "").await;
    say(&hub, &owner, &thread, "behind").await;
    edit(&hub, &owner, &thread, "the last edit").await;
    over_turn(&hub, &thread, &first).await;
    waiting_turn(&hub, &thread, &first).await;
    assert_eq!(heads(&row_of(&hub, &thread).await), ["the last edit", "behind"]);
    node.says_hello(&hub, 1);
    node.started(&thread, 2).await;
    node.caught_up(&hub).await;
    let told = node.told(&thread);
    assert!(told.last().is_some_and(|last| last.contains("the last edit")), "{told:?}");
    assert!(!told.iter().any(|told| told.contains("the first edit")), "{told:?}");
    stopped(hub, dir).await;
}

/// Review 1 P1-1: another message moved ahead of the one a turn is being
/// prepared with, or waits with, is still the next turn's.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_message_moved_ahead_of_a_stopped_turns_own_runs() {
    let (hub, owner, dir) = hub_that_runs("moved-ahead").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    for waits in [false, true] {
        let thread = node.ran_once(&hub, &owner, &format!("Moved {waits}")).await;
        let gate = (!waits).then(|| dispatch::prep_gate::hold(&thread));
        if waits {
            tell(&hub, Msg::NodeStopping { node: node.node.clone() });
        }
        say(&hub, &owner, &thread, "stopped").await;
        match &gate {
            Some(gate) => reading(gate, 1).await,
            None => drop(waiting_turn(&hub, &thread, "").await),
        }
        let turn = turn_of(&row_of(&hub, &thread).await);
        say(&hub, &owner, &thread, "next").await;
        let next = row_of(&hub, &thread).await.queued[1].id.clone();
        owner_does(&hub, &owner, "thread.queued_move", serde_json::json!({ "thread": thread, "message": next, "to": 0 })).await;
        stop(&hub, &owner, &thread).await;
        over_turn(&hub, &thread, &turn).await;
        assert_eq!(heads(&row_of(&hub, &thread).await), ["next"], "waits: {waits}");
        if let Some(gate) = gate {
            gate.release();
        }
        node.says_hello(&hub, 1);
        node.started(&thread, 2).await;
        node.caught_up(&hub).await;
        let told = node.told(&thread);
        assert_eq!(told.last().map(String::as_str), Some("start next"), "waits: {waits}: {told:?}");
        assert!(!told.contains(&"start stopped".to_owned()), "waits: {waits}: {told:?}");
    }
    stopped(hub, dir).await;
}

/// Review 1 P2-1: a notice of the hub's own is never lost to a stop, however
/// its turn is stopped before it began: it stays at the head of the queue,
/// runs by nothing that looks at every thread, and runs once someone acts.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_hubs_notice_stopped_as_it_is_picked_up_is_held_until_someone_acts() {
    let (hub, owner, dir) = hub_that_runs("notice-held").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    for how in ["prepared", "waits", "refused", "unanswered"] {
        let thread = node.ran_once(&hub, &owner, &format!("Told {how}")).await;
        let gate = (how == "prepared").then(|| dispatch::prep_gate::hold(&thread));
        if how == "waits" {
            tell(&hub, Msg::NodeStopping { node: node.node.clone() });
        }
        let notice = format!("a job ended ({how})");
        hub_says(&hub, &thread, &notice).await;
        let start = match how {
            "prepared" => {
                reading(gate.as_ref().unwrap(), 1).await;
                None
            }
            "waits" => {
                waiting_turn(&hub, &thread, "").await;
                None
            }
            _ => Some(node.started(&thread, 2).await),
        };
        let turn = turn_of(&row_of(&hub, &thread).await);
        stop(&hub, &owner, &thread).await;
        if let Some(start) = start {
            let order = node.stop_of(&thread).await;
            match how {
                "refused" => node.answers(&hub, &start, Some("the run was refused")),
                _ => node.answers(&hub, &order, None),
            }
        }
        over_with(&hub, &thread, &turn, &[&notice]).await;
        if let Some(gate) = gate {
            gate.release();
        }
        let before = node.starts(&thread).len();
        node.says_hello(&hub, 1);
        tell(&hub, Msg::Reconcile { node: None, conn: None });
        tell(&hub, Msg::StaleSweep);
        node.caught_up(&hub).await;
        let row = row_of(&hub, &thread).await;
        assert!(row.turn.is_none() && heads(&row) == [notice.as_str()], "{how}: held: {:?} {:?}", row.state, heads(&row));
        assert_eq!(node.starts(&thread).len(), before, "{how}: {:?}", node.told(&thread));
        say(&hub, &owner, &thread, "go on").await;
        node.started(&thread, before + 1).await;
        let told = node.told(&thread);
        assert!(told.last().is_some_and(|last| last.contains(&notice)), "{how}: {told:?}");
    }
    stopped(hub, dir).await;
}

/// Review 2 P2-A: someone's message that waits behind the hub's notice as its
/// turn is stopped is not held back with it: that message runs, ahead of any
/// notice, and each notice after it, in order. None is lost.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_message_behind_a_stopped_notice_runs_and_the_notice_after_it() {
    let (hub, owner, dir) = hub_that_runs("notice-behind").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    for how in ["prepared", "waits", "refused", "unanswered"] {
        let thread = node.ran_once(&hub, &owner, &format!("Told {how}")).await;
        let gate = (how == "prepared").then(|| dispatch::prep_gate::hold(&thread));
        if how == "waits" {
            tell(&hub, Msg::NodeStopping { node: node.node.clone() });
        }
        let (first, second) = (format!("a job ended ({how})"), format!("another ended ({how})"));
        hub_says(&hub, &thread, &first).await;
        let start = match how {
            "prepared" => {
                reading(gate.as_ref().unwrap(), 1).await;
                None
            }
            "waits" => {
                waiting_turn(&hub, &thread, "").await;
                None
            }
            _ => Some(node.started(&thread, 2).await),
        };
        hub_says(&hub, &thread, &second).await;
        say(&hub, &owner, &thread, "mine").await;
        let turn = turn_of(&row_of(&hub, &thread).await);
        stop(&hub, &owner, &thread).await;
        if let Some(start) = &start {
            let order = node.stop_of(&thread).await;
            match how {
                "refused" => node.answers(&hub, start, Some("the run was refused")),
                _ => node.answers(&hub, &order, None),
            }
        }
        over_turn(&hub, &thread, &turn).await;
        assert_eq!(heads(&row_of(&hub, &thread).await), ["mine", first.as_str(), second.as_str()], "{how}");
        if let Some(gate) = gate {
            gate.release();
        }
        node.says_hello(&hub, 1);
        // Each in a turn of its own, nobody saying anything more.
        let before = 1 + usize::from(start.is_some());
        for (n, text) in ["mine", first.as_str(), second.as_str()].into_iter().enumerate() {
            let next = node.started(&thread, before + n + 1).await;
            let told = node.told(&thread);
            assert!(told.last().is_some_and(|last| last.contains(text)), "{how}: {text}: {told:?}");
            node.answers(&hub, &next, None);
            node.caught_up(&hub).await;
            end_turn(&hub, &thread, HowEnded::Completed).await;
        }
        node.caught_up(&hub).await;
        assert!(row_of(&hub, &thread).await.queued.is_empty(), "{how}");
    }
    stopped(hub, dir).await;
}

/// Review 2 P2-B: a machine turned off, and then the owner's Stop of the same
/// turn: the Stop holds for the message too, whether its machine never comes
/// back or refuses the start.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stop_after_its_machine_was_turned_off_takes_the_message() {
    for refused in [false, true] {
        let (hub, owner, dir) = hub_that_runs(&format!("off-then-stop-{refused}")).await;
        let node = StandIn::connect(&hub, &owner, 1).await;
        let thread = node.ran_once(&hub, &owner, "Off, then stopped").await;
        say(&hub, &owner, &thread, "stopped").await;
        let start = node.started(&thread, 2).await;
        let turn = turn_of(&row_of(&hub, &thread).await);
        let at = 1_900_000_000_000;
        if !refused {
            node.goes(&hub, at).await;
        }
        owner_does(&hub, &owner, "node.turn_off", serde_json::json!({ "node": node.node })).await;
        hub.settle().await;
        stop(&hub, &owner, &thread).await;
        hub.settle().await;
        assert_eq!(turn_of(&row_of(&hub, &thread).await), turn, "its node may still have it");
        match refused {
            true => node.answers(&hub, &start, Some("the run was refused")),
            false => tell(&hub, Msg::AwayCheck { node: node.node.clone(), since: at }),
        }
        let row = over_with(&hub, &thread, &turn, &[]).await;
        assert!(row.turn.is_none(), "refused: {refused}: {:?}", row.state);
        stopped(hub, dir).await;
    }
}

/// Step 3 P2-1: a machine turned off stops the turn on it alone. Its stop
/// confirmed with the turn never begun, the message is not taken for
/// delivered; and its start refused only once that turn is over, the thread
/// waiting for room, leaves it queued too, as nobody stopped it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_start_refused_after_its_machines_stop_is_over_keeps_the_message() {
    let (hub, owner, dir) = hub_that_runs("off-refused-late").await;
    owner_does(&hub, &owner, "place.add", serde_json::json!({ "name": "A machine", "where": "away", "at_once": 1, "when_full": { "then": "queue" } })).await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let thread = node.ran_once(&hub, &owner, "Off, refused late").await;
    say(&hub, &owner, &thread, "kept").await;
    let start = node.started(&thread, 2).await;
    let turn = turn_of(&row_of(&hub, &thread).await);
    // First in line for the room once that turn is over.
    let ahead = resting_thread(&hub, &owner, "Ahead of it").await;
    say(&hub, &owner, &ahead, "waits").await;
    node.caught_up(&hub).await;
    assert_eq!(row_of(&hub, &ahead).await.state, ThreadState::Queued);

    owner_does(&hub, &owner, "node.turn_off", serde_json::json!({ "node": node.node })).await;
    let order = node.stop_of(&thread).await;
    node.answers(&hub, &order, None);
    over_turn(&hub, &thread, &turn).await;
    node.caught_up(&hub).await;
    let row = row_of(&hub, &thread).await;
    assert_ne!(row.state, ThreadState::Running, "no newer turn runs: {:?}", row.turn);
    assert_eq!((row.last_turn.as_ref().map(|last| last.how), heads(&row)), (Some(HowEnded::Interrupted), vec!["kept"]));

    node.answers(&hub, &start, Some("the run was refused"));
    node.caught_up(&hub).await;
    assert_eq!(heads(&row_of(&hub, &thread).await), ["kept"], "nobody stopped the message");
    stopped(hub, dir).await;
}

/// A machine turned off stops the turns on it, not what they were to run: one
/// that waits there to be sent ends, and its message is still to run.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_machine_turned_off_keeps_the_message_of_a_turn_never_sent_to_it() {
    let (hub, owner, dir) = hub_that_runs("node-off").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let thread = node.ran_once(&hub, &owner, "Off").await;
    tell(&hub, Msg::NodeStopping { node: node.node.clone() });
    say(&hub, &owner, &thread, "kept").await;
    let turn = waiting_turn(&hub, &thread, "").await;
    owner_does(&hub, &owner, "node.turn_off", serde_json::json!({ "node": node.node })).await;
    over_turn(&hub, &thread, &turn).await;
    node.caught_up(&hub).await;
    assert_eq!(heads(&row_of(&hub, &thread).await), ["kept"]);
    assert_eq!(node.starts(&thread).len(), 1, "{:?}", node.told(&thread));
    stopped(hub, dir).await;
}

/// The same as the turn is still being prepared: its stop ends it there, and
/// its message is still to run once the machine takes work again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_machine_turned_off_as_a_turn_is_prepared_keeps_its_message() {
    let (hub, owner, dir) = hub_that_runs("node-off-prep").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let thread = node.ran_once(&hub, &owner, "Off as prepared").await;
    let gate = dispatch::prep_gate::hold(&thread);
    say(&hub, &owner, &thread, "kept").await;
    reading(&gate, 1).await;
    let turn = turn_of(&row_of(&hub, &thread).await);
    owner_does(&hub, &owner, "node.turn_off", serde_json::json!({ "node": node.node })).await;
    over_with(&hub, &thread, &turn, &["kept"]).await;
    gate.release();
    node.caught_up(&hub).await;
    assert_eq!(heads(&row_of(&hub, &thread).await), ["kept"]);
    assert_eq!(node.starts(&thread).len(), 1, "{:?}", node.told(&thread));

    owner_does(&hub, &owner, "node.resume", serde_json::json!({ "node": node.node })).await;
    node.started(&thread, 2).await;
    assert_eq!(node.told(&thread).last().map(String::as_str), Some("start kept"));
    stopped(hub, dir).await;
}

/// The same with the turn handed to the machine, which says it stopped it
/// before it began: the message is still to run.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_start_stopped_before_it_began_as_its_machine_is_turned_off_keeps_the_message() {
    let (hub, owner, dir) = hub_that_runs("node-off-unbegun").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let thread = node.ran_once(&hub, &owner, "Off before it began").await;
    say(&hub, &owner, &thread, "kept").await;
    let start = node.started(&thread, 2).await;
    let turn = turn_of(&row_of(&hub, &thread).await);
    owner_does(&hub, &owner, "node.turn_off", serde_json::json!({ "node": node.node })).await;
    let order = node.stop_of(&thread).await;
    let applied = wire::Applied { id: start, ok: false, error: Some(wire::STOPPED_BEFORE_BEGAN.into()), stopped: true, rotated: false };
    tell(&hub, Msg::Applied { node: node.node.clone(), applied });
    node.answers(&hub, &order, None);
    over_with(&hub, &thread, &turn, &["kept"]).await;
    node.caught_up(&hub).await;
    assert_eq!(heads(&row_of(&hub, &thread).await), ["kept"]);

    owner_does(&hub, &owner, "node.resume", serde_json::json!({ "node": node.node })).await;
    node.started(&thread, 3).await;
    assert_eq!(node.told(&thread).last().map(String::as_str), Some("start kept"));
    stopped(hub, dir).await;
}

/// A new project sealed as its setup turn's preparation is done, before the
/// runner is told of the stop (it is busy handing another thread's turn):
/// the opening is not held until someone acts, and runs once within the walls.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_seal_read_after_a_setup_turn_is_prepared_never_holds_its_opening() {
    let (hub, owner, dir) = hub_that_runs("prep-done-seal").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let busy = resting_thread(&hub, &owner, "Busy").await;
    let setup: ThreadId = pill_proto::IdGen::new().id(1);
    let vault: pill_proto::CompartmentId = pill_proto::IdGen::new().id(2);
    let project: pill_proto::ProjectId = pill_proto::IdGen::new().id(3);
    owner_does(&hub, &owner, "compartment.create", serde_json::json!({ "id": vault, "name": "Client", "sealed": true })).await;
    let gate = dispatch::prep_gate::hold(&setup);
    owner_does(&hub, &owner, "project.create", serde_json::json!({ "id": project, "name": "Client work", "setup_thread": setup })).await;
    reading(&gate, 1).await;
    let turn = turn_of(&row_of(&hub, &setup).await);

    let (reached, go) = hub.nodes.outbox().pause_at("dispatch:placed");
    say(&hub, &owner, &busy, "go").await;
    tokio::time::timeout(SOON, reached.notified()).await.expect("the runner is busy handing another turn");
    owner_does(&hub, &owner, "project.set_compartment", serde_json::json!({ "project": project, "compartment": vault })).await;
    gate.release();
    // The preparation finishes while the runner stands still.
    tokio::time::sleep(Duration::from_millis(500)).await;
    go.notify_one();

    let ended = || async { (row_of(&hub, &setup).await.last_turn.is_some_and(|last| last.turn.as_str() == turn)).then_some(()) };
    within("the setup turn ends", ended).await;
    node.caught_up(&hub).await;
    let kept = hub.transcripts.view(&setup).and_then(|view| view.pending_recovery).is_some_and(|pending| pending.kept);
    assert!(!kept, "the greeting is held until someone acts");
    assert!(node.starts(&setup).is_empty(), "nothing of it was sent outside the walls");

    // The other thread's turn is over first: a machine's reach is not
    // narrowed past a turn that runs there.
    let first = node.started(&busy, 1).await;
    node.answers(&hub, &first, None);
    node.caught_up(&hub).await;
    end_turn(&hub, &busy, HowEnded::Completed).await;
    node.caught_up(&hub).await;
    let places = hub.record.read(|store| store.all::<pill_proto::Place>()).await.unwrap();
    let place = places.iter().find(|place| place.node.as_ref() == Some(&node.node)).expect("the machine's place").id.clone();
    let within_walls = serde_json::json!({ "projects": { "kind": "compartments", "compartments": [vault] }, "threads": { "kind": "none" } });
    owner_does(&hub, &owner, "reach.set", serde_json::json!({ "target": { "kind": "place", "place": place }, "reach": within_walls, "force": true })).await;
    node.started(&setup, 1).await;
    assert_eq!(node.starts(&setup).len(), 1, "greeted once: {:?}", node.told(&setup));
    stopped(hub, dir).await;
}

/// A cloud sandbox gone with a stop still to reach it, its turn never begun
/// there: over as a stopped one, its message with it and no other.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sandbox_gone_with_a_stop_pending_takes_the_stopped_message_alone() {
    let (hub, owner, dir) = hub_that_runs("stop-sandbox-gone").await;
    let machine = StandIn::connect(&hub, &owner, 1).await;
    let thread = resting_thread(&hub, &owner, "Gone").await;
    say(&hub, &owner, &thread, "stopped").await;
    machine.started(&thread, 1).await;
    say(&hub, &owner, &thread, "next").await;
    let row = row_of(&hub, &thread).await;
    let turn = turn_of(&row);
    stop(&hub, &owner, &thread).await;
    machine.stop_of(&thread).await;
    tell(&hub, Msg::SandboxGone { thread: thread.clone(), turn: row.turn, link: node('7'), why: "its sandbox is gone".into() });
    over_with(&hub, &thread, &turn, &["next"]).await;
    machine.started(&thread, 2).await;
    assert_eq!(machine.told(&thread), ["start stopped", "stop", "start next"]);
    stopped(hub, dir).await;
}

/// Audit P2: a stop known from disk alone (the hub restarted since it was
/// asked) still covers a compaction its node refuses to begin: the message it
/// went ahead of leaves the queue with the turn, and is never handed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_compaction_refused_after_a_restart_never_runs_the_message_stopped_before_it() {
    let (hub, owner, dir) = hub_that_runs("stop-compaction-restart").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let thread = resting_thread(&hub, &owner, "Compacting").await;
    say(&hub, &owner, &thread, "stopped").await;
    node.started(&thread, 1).await;
    say(&hub, &owner, &thread, "next").await;
    let turn = turn_of(&row_of(&hub, &thread).await);
    // As a hub that restarted finds it: the compaction kept as handed, the
    // stop kept with the thread, neither in memory.
    hub.transcripts.set_durable(&thread, Meta::Sent(format!("{turn}:compact-1"))).await;
    hub.transcripts.set_durable(&thread, Meta::UserStopped(Some(turn.clone()))).await;
    tell(&hub, Msg::Reconcile { node: None, conn: None });
    node.caught_up(&hub).await;
    assert_eq!(row_of(&hub, &thread).await.state, ThreadState::Running, "the compaction is held again, its answer still to come");
    node.answers(&hub, &format!("turn:{thread}:{turn}:compact-1"), Some("the harness is not on this node"));
    over_with(&hub, &thread, &turn, &["next"]).await;
    node.started(&thread, 2).await;
    assert_eq!(node.told(&thread), ["start stopped", "start next"], "the stopped message is never handed again");
    stopped(hub, dir).await;
}

// -------------------- a reconcile and what the runner has yet to hear

/// Threads left to a write not heard of yet are still held: no tail of
/// their node's runs before them, the reconcile is not over, and one asked
/// for again meanwhile is not held twice. They wait again, heard to the
/// revision they were read at, only once the step queued behind what the
/// record told is here. Giving up what waits leaves them be.
#[test]
fn threads_left_to_a_write_not_heard_of_yet_wait_for_it_and_hold_their_nodes_tail() {
    let a = node('A');
    let of_a = scope_of(false, &[(a.clone(), Some(1))]);
    let (first, second) = (thread_id(10), thread_id(11));
    let mut work = ReconcileWork { generation: 1, ..Default::default() };
    work.add([first.clone(), second.clone()], &of_a);
    work.add_tail(NodeUpTail { node: a.clone(), conn: 1, cross_harness: false });
    let (id, scope) = work.take(1).remove(0);
    work.leave(id, scope, Revision(7));
    assert!(!work.waits_to_hear(), "another thread can be looked at now");

    // The rest given up, as the record cannot be read.
    work.give_up(Vec::new());
    assert_eq!(work.scopes.keys().collect::<Vec<_>>(), vec![&first]);
    assert!(work.ready_tail().is_none() && !work.is_done(), "held for the thread left");

    assert!(work.waits_to_hear());
    // One left after that step was queued is the next one's.
    work.leave(second.clone(), of_a.clone(), Revision(9));
    work.add([first.clone(), second.clone()], &scope_of(true, &[]));
    assert!(work.pending.is_empty(), "held already, each once");
    work.told();
    assert_eq!(work.pending, std::slice::from_ref(&first));
    assert_eq!(work.heard, HashMap::from([(first.clone(), Revision(7))]));
    let slice = work.take(8);
    assert_eq!(slice, vec![(first, scope_of(true, &[(a.clone(), Some(1))]))], "its scope widened meanwhile");
    // Unreadable, it is given up with what it was heard to.
    work.give_up(slice);
    assert!(work.heard.is_empty() && work.pending.is_empty());
    assert_eq!(work.scopes.keys().collect::<Vec<_>>(), vec![&second]);
    assert!(work.waits_to_hear());
    work.told();
    assert_eq!(work.take(8).len(), 1);
    assert!(work.ready_tail().is_some() && work.is_done());
}

/// How long the hub's lines gather in [`hub_that_gathers`]: far longer than
/// a test runs. Only its clock moving past it lets one run.
const GATHERS_MS: i64 = 3_600_000;

/// [`hub_that_runs`], what the hub tells a thread gathering for
/// [`GATHERS_MS`], its clock the test's to move.
async fn hub_that_gathers(name: &str) -> (crate::Hub, crate::Config, Arc<crate::ManualClock>, Actor, std::path::PathBuf) {
    let dir = folder(name);
    let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
    let mut config = crate::Config::at(&dir);
    config.ghost_turn_ms = 600_000;
    config.gather_ms = GATHERS_MS as u64;
    config.harness = Some("a-harness".into());
    let member = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = crate::Hub::start(config.clone(), clock.clone()).await.unwrap();
    (hub, config, clock, Actor::Member { member }, dir)
}

/// A thread at rest with an answer told to it queued, gathering: once the
/// clock is past its window, the next look at it asks for its turn.
async fn told_an_answer(hub: &crate::Hub, owner: &Actor, title: &str) -> ThreadId {
    let id = resting_thread(hub, owner, title).await;
    let Command::AskRaise(mut raise) = text_ask("Which paper should it be?") else { unreachable!() };
    raise.thread = Some(id.clone());
    let raised = hub.record.apply(pill_proto::Envelope::new(format!("ask-{title}"), Actor::Thread { thread: id.clone() }, Command::AskRaise(raise))).await.unwrap();
    let Output::Raised { ask } = raised.output else { panic!("{:?}", raised.output) };
    owner_does(hub, owner, "ask.answer", serde_json::json!({ "ask": ask.id, "part": "p1", "value": { "kind": "text", "text": "The heavy one" } })).await;
    hub.settle().await;
    let row = row_of(hub, &id).await;
    assert!(matches!(row.state, ThreadState::Warm | ThreadState::Asleep) && row.queued.len() == 1, "at rest, the answer queued: {row:?}");
    id
}

/// The thread is as `left` read it once everything told of so far is dealt
/// with: no turn asked for, none sent.
async fn stays_at_rest(hub: &crate::Hub, machine: &StandIn, left: &Thread) {
    machine.caught_up(hub).await;
    let row = row_of(hub, &left.id).await;
    assert_eq!((row.rev, row.state, heads(&row)), (left.rev, ThreadState::Asleep, heads(left)), "left at rest");
    assert_eq!(machine.starts(&left.id), Vec::<String>::new());
}

/// N4 (itm_01MAJ83182VJ7RTRPPP3SJW28V): a thread brought back from the
/// archive as its node's welcome is taken up, its restore committed and the
/// runner yet to hear of it: the reconcile never runs what it held queued
/// from before. Something new said to it still does.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_thread_restored_before_the_runner_hears_of_it_stays_at_rest_through_a_reconcile() {
    let (hub, _config, clock, owner, dir) = hub_that_gathers("restored-unheard").await;
    let machine = StandIn::connect(&hub, &owner, 1).await;
    let id = told_an_answer(&hub, &owner, "Restored").await;
    clock.advance(GATHERS_MS + 1);

    let release = hub.pause_runner().await;
    machine.says_hello(&hub, 1);
    owner_does(&hub, &owner, "thread.archive", serde_json::json!({ "thread": id })).await;
    owner_does(&hub, &owner, "thread.unarchive", serde_json::json!({ "thread": id })).await;
    let restored = row_of(&hub, &id).await;
    assert_eq!(restored.queued.len(), 1, "what it held from before: {restored:?}");
    let _ = release.send(());
    stays_at_rest(&hub, &machine, &restored).await;

    say(&hub, &owner, &id, "Go on").await;
    machine.started(&id, 1).await;
    stopped(hub, dir).await;
}

/// P1-1: as above, of a thread taken out of the queue as its node's welcome
/// is taken up.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_thread_taken_out_of_the_queue_before_the_runner_hears_of_it_stays_at_rest_through_a_reconcile() {
    let (hub, owner, dir) = hub_that_runs("cancelled-unheard").await;
    owner_does(&hub, &owner, "place.add", serde_json::json!({ "name": "A machine", "where": "away", "at_once": 1, "when_full": { "then": "queue" } })).await;
    let machine = StandIn::connect(&hub, &owner, 1).await;
    let holder = resting_thread(&hub, &owner, "Holds the room").await;
    say(&hub, &owner, &holder, "Hold the room").await;
    machine.started(&holder, 1).await;
    let id = resting_thread(&hub, &owner, "Waits for room").await;
    say(&hub, &owner, &id, "Plan the week").await;
    machine.caught_up(&hub).await;
    assert_eq!(row_of(&hub, &id).await.state, ThreadState::Queued);

    let release = hub.pause_runner().await;
    machine.says_hello(&hub, 1);
    owner_does(&hub, &owner, "queue.cancel", serde_json::json!({ "who": { "kind": "thread", "thread": id } })).await;
    let cancelled = row_of(&hub, &id).await;
    let _ = release.send(());
    stays_at_rest(&hub, &machine, &cancelled).await;
    stopped(hub, dir).await;
}

/// N1: as above, the thread archived and brought back between the
/// reconcile's read of it and its ask: it is asked for only as it was read,
/// so what it held queued from before is not run.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_thread_restored_between_a_reconciles_read_and_its_ask_stays_at_rest() {
    let (hub, _config, clock, owner, dir) = hub_that_gathers("restored-between").await;
    let machine = StandIn::connect(&hub, &owner, 1).await;
    let id = told_an_answer(&hub, &owner, "Restored between").await;
    clock.advance(GATHERS_MS + 1);

    let (reached, release) = lifecycle::ask_gate::hold(&id);
    machine.says_hello(&hub, 1);
    tokio::time::timeout(SOON, reached).await.expect("it is about to be asked for").unwrap();
    owner_does(&hub, &owner, "thread.archive", serde_json::json!({ "thread": id })).await;
    owner_does(&hub, &owner, "thread.unarchive", serde_json::json!({ "thread": id })).await;
    let restored = row_of(&hub, &id).await;
    let _ = release.send(());
    stays_at_rest(&hub, &machine, &restored).await;
    stopped(hub, dir).await;
}

/// A thread its project's stop parked, the runner yet to hear of it, is
/// left to that stop like any other: nothing is asked for it before then.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_thread_parked_before_the_runner_hears_of_it_is_not_asked_for_by_a_reconcile() {
    let (hub, owner, dir) = hub_that_runs("parked-unheard").await;
    owner_does(&hub, &owner, "place.add", serde_json::json!({ "name": "A machine", "where": "away", "at_once": 1, "when_full": { "then": "queue" } })).await;
    let machine = StandIn::connect(&hub, &owner, 1).await;
    let holder = resting_thread(&hub, &owner, "Holds the room").await;
    say(&hub, &owner, &holder, "Hold the room").await;
    machine.started(&holder, 1).await;
    let made = |command: serde_json::Value| {
        let (record, by) = (hub.record.clone(), owner.clone());
        async move {
            let made = record.apply(pill_proto::Envelope::new(format!("make-{command}"), by, serde_json::from_value(command).unwrap())).await.unwrap().output;
            let Output::Created { row } = made else { panic!("{made:?}") };
            row.id
        }
    };
    let project = made(serde_json::json!({ "name": "project.create", "args": { "name": "Stops" } })).await;
    let id: ThreadId = made(serde_json::json!({ "name": "thread.create", "args": { "title": "Waits for room", "project": project } })).await.parse().unwrap();
    say(&hub, &owner, &id, "Plan the week").await;
    machine.caught_up(&hub).await;
    assert_eq!(row_of(&hub, &id).await.state, ThreadState::Queued);

    let release = hub.pause_runner().await;
    machine.says_hello(&hub, 1);
    owner_does(&hub, &owner, "project.stop", serde_json::json!({ "project": project, "reason": "Enough for today" })).await;
    let parked = row_of(&hub, &id).await;
    assert_eq!((parked.state, parked.queued.len()), (ThreadState::Parked, 1), "{parked:?}");
    // Held again behind the first look and the stop's events, ahead of the
    // second look.
    let (entered, reached) = oneshot::channel();
    let (go_on, held) = oneshot::channel();
    tell(&hub, Msg::Pause { entered, release: held });
    let _ = release.send(());
    tokio::time::timeout(SOON, reached).await.expect("held again").unwrap();
    assert_eq!(row_of(&hub, &id).await.state, ThreadState::Parked, "nothing asked for before its stop is heard");
    let _ = go_on.send(());
    tokio::time::timeout(SOON, hub.settle()).await.expect("the reconcile ends");
    stopped(hub, dir).await;
}

/// A thread left to a write the runner had not heard of is looked at again,
/// never dropped: renamed as its node's welcome is taken up, which the
/// runner does nothing with, what waits in it still runs.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_thread_a_reconcile_left_to_an_unheard_write_is_still_asked_for_after_it() {
    let (hub, _config, clock, owner, dir) = hub_that_gathers("renamed-unheard").await;
    let machine = StandIn::connect(&hub, &owner, 1).await;
    let id = told_an_answer(&hub, &owner, "Stranded").await;
    clock.advance(GATHERS_MS + 1);

    let release = hub.pause_runner().await;
    machine.says_hello(&hub, 1);
    owner_does(&hub, &owner, "thread.rename", serde_json::json!({ "thread": id, "title": "Stranded, renamed" })).await;
    let _ = release.send(());
    machine.started(&id, 1).await;
    stopped(hub, dir).await;
}

/// A row whose write had no events is past what the runner heard of until
/// something else is written: the reconcile looks at it twice, then asks
/// for it, as its node comes back and as the hub starts. It never waits on
/// a word that is not coming.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_row_written_with_no_events_is_still_asked_for_by_a_reconcile() {
    let (hub, config, clock, owner, dir) = hub_that_gathers("no-events").await;
    let unheard = |id: &ThreadId, past: Revision| {
        let db = rusqlite::Connection::open(config.record_path()).unwrap();
        db.busy_timeout(Duration::from_secs(10)).unwrap();
        let rev = i64::try_from(past.0).unwrap() + 1;
        let changed = db.execute("UPDATE r_thread SET rev = ?1, body = json_set(body, '$.rev', ?1) WHERE id = ?2", rusqlite::params![rev, id.as_str()]).unwrap();
        assert_eq!(changed, 1);
    };
    let machine = StandIn::connect(&hub, &owner, 1).await;
    let id = told_an_answer(&hub, &owner, "Back").await;
    clock.advance(GATHERS_MS + 1);
    unheard(&id, hub.record.revision());
    machine.says_hello(&hub, 1);
    tokio::time::timeout(SOON, machine.caught_up(&hub)).await.expect("the reconcile ends");
    machine.started(&id, 1).await;

    let id = told_an_answer(&hub, &owner, "Started").await;
    let past = hub.record.revision();
    hub.stop().await;
    unheard(&id, past);
    clock.advance(GATHERS_MS + 1);
    let hub = crate::Hub::start(config.clone(), clock.clone()).await.unwrap();
    tokio::time::timeout(SOON, hub.settle()).await.expect("the start's reconcile ends");
    let row = row_of(&hub, &id).await;
    assert!(matches!(row.state, ThreadState::Queued | ThreadState::Running), "a turn asked for: {row:?}");
    stopped(hub, dir).await;
}

/// `itm_01MAGPJX00J6BJY9TABT2JWGJR`, `itm_01MAKRY48VDCHVW8H907YX5KS4`: a
/// move's event frees a thread of the server it lived on, where it last ran
/// noted first for one from before that was kept, and that server is told to
/// end it, once, as no archived thread. Taken up only after the thread was
/// placed again (its row names the machine it is noted on), or after it came
/// back to the server's project, it takes nothing back and the server is told
/// nothing; nor does one that let go of no machine (`node: false`), or one
/// whose thread the record could not be asked of. Freed, the calls it made
/// there between turns are waited for no longer.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_moves_let_go_frees_a_thread_unless_it_was_placed_again_since() {
    use crate::transcripts::Host;
    let (hub, owner, dir) = hub_that_runs("let-go").await;
    let (shop, other, server) = a_projects_server(&hub, &owner).await;
    let thread = resting_thread(&hub, &owner, "Let go").await;
    let lives = server.node.clone();
    hub.transcripts.set(&thread, Meta::Node(lives.clone()));
    let is = |project: &str, node: Option<&NodeId>| row_as(&hub, &thread, project, node);
    let moved = |node: bool| {
        let detail = serde_json::json!({ "let_go": [{ "thread": thread, "node": node, "target": true, "paths": 0 }] });
        let row = pill_proto::RowRef::new(RowKind::Thread, thread.as_str());
        tell(&hub, Msg::Events(vec![Event { seq: 1, rev: hub.record.revision(), at: 0, actor: Actor::Hub, cause: Cause::Tick, kind: EventKind::ThreadMoved, row, detail }]));
    };
    let view = || hub.transcripts.view(&thread).unwrap();
    assert_eq!((view().node, view().last_host), (Some(lives.clone()), None), "the premise: a thread from before `last_host`");
    let token = hub.tokens.for_thread(&thread, 1).unwrap();

    // A call it made there between turns still waits for its answer.
    let waits = hub.tools.ops().in_flight_between_turns(&thread, "c-wait");

    // Of which project it is by now, whether its row names the server,
    // whether its move let go of a machine, and whether the record is read.
    for (what, project, named, let_go, read) in [
        ("placed again since the move", &other, true, true, true),
        ("only a target or folders were let go of", &other, false, false, true),
        ("moved away and back before the hub heard", &shop, false, true, true),
        ("the record could not be asked", &other, false, true, false),
    ] {
        is(project, named.then_some(&lives));
        if !read {
            dispatch::prep_gate::unreadable(&thread, 1);
        }
        moved(let_go);
        server.caught_up(&hub).await;
        assert_eq!(dispatch::prep_gate::unreadable_left(&thread), 0, "{what}: it was asked");
        assert_eq!((view().node, view().last_host), (Some(lives.clone()), None), "{what}");
        assert_eq!(server.ended(&thread), Vec::<&str>::new(), "{what}");
        assert_eq!(hub.tokens.thread_of(&token), Some(thread.clone()), "{what}: its token stands");
        assert!(!*waits.borrow(), "{what}: its machine still waits for it");
    }

    // Said twice of it, it is let go of once.
    for _ in 0..2 {
        moved(true);
        server.caught_up(&hub).await;
        assert!(*waits.borrow(), "given up: that machine's word of it is taken no more");
        assert_eq!((view().node, view().last_host), (None, Some(Host::Node(lives.clone()))));
        assert_eq!(server.ended(&thread), ["end"], "told to end it, and never as one archived");
    }
    assert_eq!(hub.tokens.thread_of(&token), None, "the server's token is no thread's");
    assert!(view().host_changed(&Host::Node(node('B'))), "its next machine makes it, its conversation carried");
    stopped(hub, dir).await;
}

/// `thread`'s row as of `project`, naming `node` as the machine it lives on
/// or none, written with the hub told nothing of it.
fn row_as(hub: &crate::Hub, thread: &ThreadId, project: &str, node: Option<&NodeId>) {
    let raw = rusqlite::Connection::open(hub.config.record_path()).unwrap();
    raw.busy_timeout(Duration::from_secs(5)).unwrap();
    let changed = raw
        .execute(
            "UPDATE r_thread SET body = CASE WHEN ?2 IS NULL THEN json_remove(json_set(body, '$.project', ?1), '$.node') ELSE json_set(body, '$.project', ?1, '$.node', ?2) END WHERE id = ?3",
            rusqlite::params![project, node.map(NodeId::as_str), thread.as_str()],
        )
        .unwrap();
    assert_eq!(changed, 1);
}

/// `itm_01MAKRY48VDCHVW8H907YX5KS4`: a thread running on a server that by now
/// refuses it goes on there to the end of its turn, and lets go of the server
/// as that turn ends, so that its next one is placed elsewhere: the record
/// and the hub note it on no machine, and the server is told to end it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_thread_lets_go_of_a_server_that_refuses_it_as_its_turn_there_ends() {
    let (hub, owner, dir) = hub_that_runs("let-go-at-end").await;
    let (shop, other, server) = a_projects_server(&hub, &owner).await;
    for (project, leaves) in [(&other, true), (&shop, false)] {
        let (thread, _) = idle_on_a_server(&hub, &owner, &server, &shop, &format!("Runs on, leaves: {leaves}")).await;
        say(&hub, &owner, &thread, "second").await;
        let frame = server.started(&thread, 2).await;
        server.answers(&hub, &frame, None);
        marks(&hub, &server, &thread, 3, begun()).await;
        let turn = turn_of(&row_of(&hub, &thread).await);
        row_as(&hub, &thread, project, Some(&server.node));
        marks(&hub, &server, &thread, 4, done()).await;
        within("its turn is over", || async { row_of(&hub, &thread).await.last_turn.filter(|last| last.turn.to_string() == turn) }).await;
        server.caught_up(&hub).await;
        let on = (!leaves).then(|| server.node.clone());
        assert_eq!(row_of(&hub, &thread).await.node, on, "leaves: {leaves}");
        assert_eq!(hub.transcripts.view(&thread).unwrap().node, on, "leaves: {leaves}");
        assert_eq!(server.ended(&thread), if leaves { vec!["end"] } else { Vec::new() }, "leaves: {leaves}");
    }
    stopped(hub, dir).await;
}

/// `itm_01MAKRY48VDCHVW8H907YX5KS4`: a hub started again lets go, before it
/// does anything else, of every note of a thread on a server that refuses it
/// whose row names that server no more, its turn left open there closed and
/// its token taken from it. One still running there keeps its note, its turn
/// and its token, as does one of the server's own project.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_start_clears_the_notes_of_a_server_but_of_a_thread_still_running_there() {
    use crate::transcripts::Host;
    let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
    let (hub, owner, dir) = hub_that_runs_with("start-sweep", "a-harness", clock.clone(), |_| {}).await;
    let (shop, other, server) = a_projects_server(&hub, &owner).await;
    let server_id = server.node.clone();
    let studio = node('A');
    owner_does(&hub, &owner, "node.pair", serde_json::json!({ "id": studio, "name": "Studio", "public_key": crate::keys::digest("Studio") })).await;

    let (running, _) = idle_on_a_server(&hub, &owner, &server, &shop, "Running there").await;
    say(&hub, &owner, &running, "second").await;
    let frame = server.started(&running, 2).await;
    server.answers(&hub, &frame, None);
    marks(&hub, &server, &running, 3, begun()).await;
    let (turn_left, _) = idle_on_a_server(&hub, &owner, &server, &shop, "Its turn left open").await;
    marks(&hub, &server, &turn_left, 3, begun()).await;
    let (elsewhere, _) = idle_on_a_server(&hub, &owner, &server, &shop, "On a machine since").await;
    let (named, _) = idle_on_a_server(&hub, &owner, &server, &shop, "Named there still").await;
    let (ours, _) = idle_on_a_server(&hub, &owner, &server, &shop, "Its own project's").await;
    server.caught_up(&hub).await;
    let config = (*hub.config).clone();
    row_as(&hub, &running, &other, Some(&server_id));
    row_as(&hub, &turn_left, &other, None);
    row_as(&hub, &elsewhere, &other, Some(&studio));
    row_as(&hub, &named, &other, Some(&server_id));
    let open = |hub: &crate::Hub, thread: &ThreadId| hub.transcripts.view(thread).unwrap().turn_open;
    assert!(open(&hub, &running) && open(&hub, &turn_left), "the premise");
    let turn = turn_of(&row_of(&hub, &running).await);
    let tokens = [(&running, true), (&turn_left, false), (&elsewhere, false), (&named, false), (&ours, true)].map(|(thread, stays)| (thread, hub.tokens.for_thread(thread, 1).unwrap(), stays));
    hub.stop().await;

    let hub = crate::Hub::start(config, clock).await.unwrap();
    let noted = |thread: &ThreadId| hub.transcripts.view(thread).unwrap().node;
    for thread in [&turn_left, &elsewhere, &named] {
        let view = hub.transcripts.view(thread).unwrap();
        assert_eq!((view.node, view.last_host, view.turn_open), (None, Some(Host::Node(server_id.clone())), false), "{thread}");
    }
    for (thread, token, stays) in tokens {
        assert_eq!(hub.tokens.thread_of(&token), stays.then(|| thread.clone()), "{thread}: its token on the server");
    }
    assert_eq!((noted(&running), open(&hub, &running)), (Some(server_id.clone()), true), "it runs there to its end");
    assert_eq!(noted(&ours), Some(server_id.clone()));
    hub.settle().await;
    let row = row_of(&hub, &running).await;
    assert_eq!((row.state, row.node.clone(), turn_of(&row)), (ThreadState::Running, Some(server_id.clone()), turn));
    assert_eq!(row_of(&hub, &named).await.node, None, "let go of in the record too");
    assert_eq!(row_of(&hub, &elsewhere).await.node, Some(studio));
    assert_eq!((noted(&running), noted(&ours)), (Some(server_id.clone()), Some(server_id)));
    stopped(hub, dir).await;
}

/// `itm_01MAKRY48VDCHVW8H907YX5KS4`: a copy of a hub that runs no turns, one
/// a move left behind or a shadow, changes nothing as it starts of a thread a
/// server refuses: neither what is noted of it, a turn left open there with
/// it, nor its token. Started as the hub, it lets go of them. (The turn left
/// open is not asked about where a move left the copy: the runner goes on
/// there, and closes one by itself as it looks at the threads that run.)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_copy_that_runs_no_turns_lets_go_of_no_server_at_its_start() {
    let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
    let (hub, owner, dir) = hub_that_runs_with("start-sweep-demoted", "a-harness", clock.clone(), |_| {}).await;
    let (shop, other, server) = a_projects_server(&hub, &owner).await;
    // One whose row names the server still, and two whose rows left it: one
    // idle, and one with a turn open there.
    let (thread, _) = idle_on_a_server(&hub, &owner, &server, &shop, "Named there still").await;
    let (left, _) = idle_on_a_server(&hub, &owner, &server, &shop, "Left").await;
    let (turn_left, _) = idle_on_a_server(&hub, &owner, &server, &shop, "Its turn left open").await;
    marks(&hub, &server, &turn_left, 3, begun()).await;
    server.caught_up(&hub).await;
    let tokens = [&thread, &left].map(|of| (of.clone(), hub.tokens.for_thread(of, 1).unwrap()));
    row_as(&hub, &thread, &other, Some(&server.node));
    row_as(&hub, &left, &other, None);
    row_as(&hub, &turn_left, &other, None);
    assert!(hub.transcripts.view(&turn_left).unwrap().turn_open, "the premise");
    let config = (*hub.config).clone();
    hub.stop().await;

    let workspace = |change: &str| {
        let raw = rusqlite::Connection::open(config.record_path()).unwrap();
        assert_eq!(raw.execute(&format!("UPDATE r_workspace SET body = {change}"), []).unwrap(), 1);
    };
    // Every column kept of a thread, and every token, as they are on disk.
    let on_disk = |thread: &ThreadId| {
        let raw = rusqlite::Connection::open(config.transcripts_path()).unwrap();
        let mut look = raw.prepare("SELECT * FROM thread WHERE thread = ?1").unwrap();
        let columns = look.column_count();
        let noted: Vec<rusqlite::types::Value> = look.query_row([thread.as_str()], |row| (0..columns).map(|n| row.get(n)).collect()).unwrap();
        let keys = rusqlite::Connection::open(config.keys_path()).unwrap();
        let sealed: Vec<Vec<rusqlite::types::Value>> = keys
            .prepare("SELECT thread, digest, sealed, made_at FROM token ORDER BY thread")
            .unwrap()
            .query_map([], |row| (0..4).map(|n| row.get(n)).collect())
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        (noted, sealed)
    };
    let before = [&thread, &left, &turn_left].map(|of| (of.clone(), on_disk(of)));
    for (what, shadow, moved) in [("a shadow", true, false), ("demoted", false, true), ("the hub", false, false)] {
        workspace(if moved { "json_set(body, '$.moved_to', 'https://elsewhere.example')" } else { "json_remove(body, '$.moved_to')" });
        let mut config = config.clone();
        config.shadow = shadow;
        let hub = crate::Hub::start(config, clock.clone()).await.unwrap();
        assert_eq!(hub.record.is_demoted(), moved, "{what}: the premise");
        let stays = shadow || moved;
        for (of, token) in &tokens {
            assert_eq!(hub.transcripts.view(of).unwrap().node.is_some(), stays, "{what}: {of} noted there");
            assert_eq!(hub.keys.tokens().unwrap().contains(&(of.clone(), token.clone())), stays, "{what}: the token of {of}");
        }
        if !moved {
            let view = hub.transcripts.view(&turn_left).unwrap();
            assert_eq!((view.node.is_some(), view.turn_open), (stays, stays), "{what}: its turn left open");
        }
        assert_eq!(row_of(&hub, &thread).await.node.is_some(), stays, "{what}");
        hub.stop().await;
        for (of, before) in before.iter().filter(|(of, _)| !moved || *of != turn_left) {
            assert_eq!(on_disk(of) == *before, stays, "{what}: {of} on disk");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// `itm_01MAZWTR43YAXSGHNE8P51RYJ1`: tokens taken away as a move copied the
/// hub, whose drop `keys.db` refused, are not their threads' again on a hub
/// started on that folder, or on its copy: of a thread whose machine was
/// unpaired, of one that left an Agent-Managed server's project and is noted
/// there still (whether or not its row names the server yet, or another
/// machine since, and wherever it ran before: the start lets go of it first),
/// and of one let go of by it that lives nowhere. Every
/// other thread keeps the token it had: what runs with it goes on.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_hub_started_again_takes_back_no_token_left_from_a_machine_its_thread_left() {
    use crate::transcripts::Host;
    let (hub, owner, dir) = hub_that_runs("left-behind").await;
    let (shop, other, server) = a_projects_server(&hub, &owner).await;
    let apply = |id: String, name: &str, args: serde_json::Value| {
        let command: Command = serde_json::from_value(serde_json::json!({ "name": name, "args": args })).unwrap();
        let (record, envelope) = (hub.record.clone(), pill_proto::Envelope::new(id, owner.clone(), command));
        async move { record.apply(envelope).await.unwrap().output }
    };
    let (studio, attic) = (node('A'), node('B'));
    for (name, id) in [("Studio", &studio), ("Attic", &attic)] {
        apply(format!("pair-{name}"), "node.pair", serde_json::json!({ "id": id, "name": name, "public_key": crate::keys::digest(name) })).await;
    }
    let server = server.node.clone();
    let on = |node: &NodeId| vec![Meta::Node(node.clone()), Meta::LastHost(Host::Node(node.clone()))];
    let off = |node: &NodeId| vec![Meta::Node(node.clone()), Meta::LastHost(Host::Node(node.clone())), Meta::NoNode];
    let raw = rusqlite::Connection::open(hub.config.record_path()).unwrap();
    raw.busy_timeout(Duration::from_secs(5)).unwrap();
    let sandbox = "sbx_01M90GF409V5KE71TTKBFF69GA";
    let turn: pill_proto::TurnId = pill_proto::IdGen::new().id(7);
    // Of which project, where it is noted, what its row names, and whether
    // its token goes.
    let cases = [
        ("its machine unpaired", &shop, on(&attic), Some(("$.node", serde_json::json!(attic))), true),
        ("off the server's project, noted there still", &other, on(&server), None, true),
        ("let go of by the server, nowhere since", &other, off(&server), None, true),
        ("off the server's project, in a sandbox before it ran there", &other, vec![Meta::LastHost(Host::Sandbox(node('C'))), Meta::Node(server.clone())], None, true),
        ("off the server's project, on a machine since", &other, on(&server), Some(("$.node", serde_json::json!(studio))), true),
        ("on a machine", &shop, on(&studio), Some(("$.node", serde_json::json!(studio))), false),
        ("on its own project's server, its row naming none", &shop, on(&server), None, false),
        ("off the server's project, its row there still", &other, on(&server), Some(("$.node", serde_json::json!(server))), true),
        ("moved off a machine into a sandbox, its turn not taken yet", &shop, off(&attic), Some(("$.sandbox_provider", serde_json::json!(sandbox))), false),
        ("let go of by the server, run over its parent's sandbox link since", &other, off(&server), Some(("$.turn_off_machines", serde_json::json!(turn))), false),
        ("let go of by the server, its turn in a sandbox, its row from before it said whose", &other, off(&server), Some(("$.turn_in_sandbox", serde_json::json!(true))), false),
        ("let go of by the server, only its turn's sandbox said", &other, off(&server), Some(("$.turn_sandbox_provider", serde_json::json!(sandbox))), false),
        ("in a sandbox since before its row said so", &shop, vec![Meta::LastHost(Host::Sandbox(node('C')))], None, false),
        ("never run", &shop, vec![], None, false),
    ];
    let mut threads = Vec::new();
    for (n, (what, project, noted, names, goes)) in cases.into_iter().enumerate() {
        let thread: ThreadId = match apply(format!("thread-{n}"), "thread.create", serde_json::json!({ "title": format!("Token {n}"), "project": project })).await {
            Output::Created { row } => row.id.parse().unwrap(),
            made => panic!("{made:?}"),
        };
        for change in noted {
            hub.transcripts.set_durable(&thread, change).await;
        }
        if let Some((field, value)) = names {
            assert_eq!(raw.execute("UPDATE r_thread SET body = json_set(body, ?1, json(?2)) WHERE id = ?3", [field, value.to_string().as_str(), thread.as_str()]).unwrap(), 1);
        }
        let token = hub.tokens.for_thread(&thread, 1).unwrap();
        threads.push((what, thread, token, goes));
    }
    drop(raw);
    // As the record alone has it: the drops below are what a hub does next.
    apply("unpair".into(), "node.revoke", serde_json::json!({ "node": attic })).await;
    hub.settle().await;

    hub.record.freeze(true).await;
    hub.keys.closed_for_copy().await;
    for (what, thread, _, _) in threads.iter().filter(|(.., goes)| *goes) {
        hub.tokens.forget(thread).expect_err(what);
    }
    let kept = hub.keys.tokens().unwrap();
    assert!(threads.iter().all(|(_, thread, token, _)| kept.contains(&(thread.clone(), token.clone()))), "the premise: every one on disk still");
    let config = (*hub.config).clone();
    hub.stop().await;

    let hub = crate::Hub::start(config, Arc::new(crate::ManualClock::at(1_900_000_000_000))).await.unwrap();
    let kept = hub.keys.tokens().unwrap();
    for (what, thread, token, goes) in &threads {
        assert_eq!(hub.tokens.thread_of(token), (!goes).then(|| thread.clone()), "{what}");
        assert_eq!(kept.contains(&(thread.clone(), token.clone())), !goes, "{what}: on disk");
    }
    stopped(hub, dir).await;
}

/// A shadow hub, on a copy of a folder, takes no token from it: one left from
/// a machine unpaired since is there still, and goes as a hub that runs turns
/// starts on that folder.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_shadow_hub_drops_no_token_left_behind() {
    use crate::transcripts::Host;
    let (hub, owner, dir) = hub_that_runs("left-behind-shadow").await;
    let apply = |id: &str, name: &str, args: serde_json::Value| {
        let command: Command = serde_json::from_value(serde_json::json!({ "name": name, "args": args })).unwrap();
        let (record, envelope) = (hub.record.clone(), pill_proto::Envelope::new(id, owner.clone(), command));
        async move { record.apply(envelope).await.unwrap().output }
    };
    let attic = node('B');
    apply("pair", "node.pair", serde_json::json!({ "id": attic, "name": "Attic", "public_key": crate::keys::digest("Attic") })).await;
    let thread: ThreadId = match apply("thread", "thread.create", serde_json::json!({ "title": "Left" })).await {
        Output::Created { row } => row.id.parse().unwrap(),
        made => panic!("{made:?}"),
    };
    for change in [Meta::Node(attic.clone()), Meta::LastHost(Host::Node(attic.clone()))] {
        hub.transcripts.set_durable(&thread, change).await;
    }
    let token = hub.tokens.for_thread(&thread, 1).unwrap();
    // As the record alone has it: its token is not taken by this hub.
    apply("unpair", "node.revoke", serde_json::json!({ "node": attic })).await;
    hub.settle().await;
    let config = (*hub.config).clone();
    hub.stop().await;

    let row = (thread.clone(), token.clone());
    for shadow in [true, false] {
        let mut config = config.clone();
        config.shadow = shadow;
        let hub = crate::Hub::start(config, Arc::new(crate::ManualClock::at(1_900_000_000_000))).await.unwrap();
        assert_eq!(hub.keys.tokens().unwrap().contains(&row), shadow, "on disk, a shadow: {shadow}");
        assert_eq!(hub.tokens.thread_of(&token), shadow.then(|| thread.clone()), "a shadow: {shadow}");
        hub.stop().await;
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A turn stopped as it was being prepared, its thread noted on an
/// Agent-Managed server: the server is sent the stop only where it takes the
/// thread's work. It does not for one that moved out of its project (then
/// let go of, by the turn's end where the row still names the server), nor
/// where the record could not be read (then nothing is let go of).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_stopped_unsent_tells_no_server_that_does_not_take_its_work() {
    let (hub, owner, dir) = hub_that_runs("stop-server").await;
    let apply = |id: String, name: &str, args: serde_json::Value| {
        let command: Command = serde_json::from_value(serde_json::json!({ "name": name, "args": args })).unwrap();
        let (record, envelope) = (hub.record.clone(), pill_proto::Envelope::new(id, owner.clone(), command));
        async move { record.apply(envelope).await.unwrap().output }
    };
    let made = |output: Output| match output {
        Output::Created { row } => row.id,
        other => panic!("{other:?}"),
    };
    let shop = made(apply("shop".into(), "project.create", serde_json::json!({ "name": "Shop" })).await);
    let other = made(apply("other".into(), "project.create", serde_json::json!({ "name": "Other" })).await);
    let ops = made(apply("ops".into(), "thread.create", serde_json::json!({ "title": "Ops", "project": shop })).await);
    let digest = crate::keys::digest("a join token of its own");
    apply("connect".into(), "integration.connect", serde_json::json!({ "integration_id": "hetzner-cloud", "tier": "open_source_cli" })).await;
    apply("profile".into(), "integration.profile_add", serde_json::json!({ "integration_id": "hetzner-cloud", "name": "Work", "account_label": "ops", "capability_tier": "admin" })).await;
    let attach = serde_json::json!({
        "integration_id": "hetzner-cloud", "profile": "work", "label": "Staging web", "purpose": "Serve the staging site",
        "transport": "outbound_join", "thread": ops, "integration_name": "Hetzner Cloud", "digest": digest,
    });
    apply("attach".into(), "agent_node.attach", attach).await;
    let joined = pill_proto::command::NodeJoined { digest, id: None, name: "ubuntu-4gb".into(), os: "Ubuntu 24.04".into(), public_key: crate::keys::digest("the server's own key") };
    let server: NodeId = made(hub.record.hub("joined", Command::HubNodeJoined(joined)).await.unwrap().output).parse().unwrap();
    let nodes = hub.record.read(|store| store.all::<pill_proto::Node>()).await.unwrap();
    hub.keys.mirror(&nodes, &[]);
    let node = StandIn::attach(&hub, server.clone(), 1);
    hub.settle().await;

    // Of which project, whether its row still names the server, whether the
    // record is read, and then: whether it is told, and still noted there.
    for (n, (project, named, read, told, noted)) in [(&shop, false, true, true, true), (&other, false, true, false, false), (&other, true, true, false, false), (&shop, false, false, false, true)].into_iter().enumerate() {
        let thread: ThreadId = made(apply(format!("thread-{n}"), "thread.create", serde_json::json!({ "title": format!("Halted {n}"), "project": project })).await).parse().unwrap();
        hub.transcripts.set(&thread, Meta::Node(server.clone()));
        let gate = dispatch::prep_gate::hold(&thread);
        say(&hub, &owner, &thread, "begin").await;
        reading(&gate, 1).await;
        if named {
            let raw = rusqlite::Connection::open(hub.config.record_path()).unwrap();
            raw.busy_timeout(Duration::from_secs(5)).unwrap();
            assert_eq!(raw.execute("UPDATE r_thread SET body = json_set(body, '$.node', ?1) WHERE id = ?2", [server.as_str(), thread.as_str()]).unwrap(), 1);
        }
        if !read {
            dispatch::prep_gate::unreadable(&thread, 1);
        }
        apply(format!("stop-{n}"), "thread.interrupt", serde_json::json!({ "thread": thread })).await;
        within("its turn ends", || async { (row_of(&hub, &thread).await.state != ThreadState::Running).then_some(()) }).await;
        gate.release();
        node.caught_up(&hub).await;
        assert_eq!(dispatch::prep_gate::unreadable_left(&thread), 0, "case {n}: the look that failed was the stop's");
        assert_eq!(node.told(&thread), if told { vec!["stop"] } else { Vec::new() }, "case {n}");
        assert_eq!(hub.transcripts.view(&thread).and_then(|view| view.node).is_some(), noted, "case {n}");
    }
    stopped(hub, dir).await;
}

/// Two projects and the first one's Agent-Managed server, connected: the
/// projects, and the server's end of its line.
async fn a_projects_server(hub: &crate::Hub, owner: &Actor) -> (String, String, StandIn) {
    let apply = |id: &str, name: &str, args: serde_json::Value| {
        let command: Command = serde_json::from_value(serde_json::json!({ "name": name, "args": args })).unwrap();
        let (record, envelope) = (hub.record.clone(), pill_proto::Envelope::new(id, owner.clone(), command));
        async move {
            match record.apply(envelope).await.unwrap().output {
                Output::Created { row } => row.id,
                _ => String::new(),
            }
        }
    };
    let shop = apply("shop", "project.create", serde_json::json!({ "name": "Shop" })).await;
    let other = apply("other", "project.create", serde_json::json!({ "name": "Other" })).await;
    let ops = apply("ops", "thread.create", serde_json::json!({ "title": "Ops", "project": shop })).await;
    let digest = crate::keys::digest("a join token of its own");
    apply("connect", "integration.connect", serde_json::json!({ "integration_id": "hetzner-cloud", "tier": "open_source_cli" })).await;
    apply("profile", "integration.profile_add", serde_json::json!({ "integration_id": "hetzner-cloud", "name": "Work", "account_label": "ops", "capability_tier": "admin" })).await;
    let attach = serde_json::json!({
        "integration_id": "hetzner-cloud", "profile": "work", "label": "Staging web", "purpose": "Serve the staging site",
        "transport": "outbound_join", "thread": ops, "integration_name": "Hetzner Cloud", "digest": digest,
    });
    apply("attach", "agent_node.attach", attach).await;
    let joined = pill_proto::command::NodeJoined { digest, id: None, name: "ubuntu-4gb".into(), os: "Ubuntu 24.04".into(), public_key: crate::keys::digest("the server's own key") };
    let server: NodeId = match hub.record.hub("joined", Command::HubNodeJoined(joined)).await.unwrap().output {
        Output::Created { row } => row.id.parse().unwrap(),
        other => panic!("{other:?}"),
    };
    let nodes = hub.record.read(|store| store.all::<pill_proto::Node>()).await.unwrap();
    hub.keys.mirror(&nodes, &[]);
    let node = StandIn::attach(hub, server, 1);
    hub.settle().await;
    (shop, other, node)
}

/// A thread of `project` idle after a turn on its `server` (its pieces 1
/// and 2), and when that turn ended.
async fn idle_on_a_server(hub: &crate::Hub, owner: &Actor, server: &StandIn, project: &str, title: &str) -> (ThreadId, i64) {
    let create = serde_json::from_value(serde_json::json!({ "title": title, "project": project, "target": format!("node:{}", server.node) })).unwrap();
    let thread: ThreadId = match hub.record.apply(pill_proto::Envelope::new(format!("make-{title}"), owner.clone(), Command::ThreadCreate(create))).await.unwrap().output {
        Output::Created { row } => row.id.parse().unwrap(),
        other => panic!("{other:?}"),
    };
    say(hub, owner, &thread, "first").await;
    let first = server.started(&thread, 1).await;
    let made = server.frames.lock().unwrap().iter().find_map(|frame| match frame {
        HubFrame::CreateThread(create) if create.thread == thread => Some(create.id.clone()),
        _ => None,
    });
    server.answers(hub, &made.expect("made there first"), None);
    server.answers(hub, &first, None);
    marks(hub, server, &thread, 1, begun()).await;
    marks(hub, server, &thread, 2, done()).await;
    let last = within("its first turn is over", || async { row_of(hub, &thread).await.last_turn }).await;
    hub.settle().await;
    (thread, last.at)
}

/// The record as it is once `thread` left for `project`, the hub yet to hear
/// of it.
fn left_unheard(hub: &crate::Hub, thread: &ThreadId, project: &str) {
    let raw = rusqlite::Connection::open(hub.config.record_path()).unwrap();
    raw.busy_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(raw.execute("UPDATE r_thread SET body = json_remove(json_set(body, '$.project', ?1), '$.node', '$.target') WHERE id = ?2", [project, thread.as_str()]).unwrap(), 1);
}

/// `itm_01MAGPJX00J6BJY9TABT2JWGJR`: a thread that leaves its server's
/// project as an idle compaction is made ready for it, after it was let
/// through once, is not sent there; one that stays is.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_idle_compaction_made_as_its_thread_leaves_the_server_is_never_sent() {
    let (hub, owner, dir) = hub_that_runs_in("server-compaction-race", "claude-code").await;
    let (shop, other, server) = a_projects_server(&hub, &owner).await;
    for leaves in [true, false] {
        let (thread, at) = idle_on_a_server(&hub, &owner, &server, &shop, &format!("Leaves {leaves}")).await;
        let (made, go) = hub.nodes.outbox().pause_at("compaction:made");
        hub.compact_standalone(&thread, at, None);
        tokio::time::timeout(SOON, made.notified()).await.expect("it is made ready");
        // What it was made ready with, noted as given to it there.
        let mcp = hub.way.mcp().unwrap();
        let runtime = pill_proto::EffectiveRuntime::Node { node: server.node.clone() };
        let given = pill_proto::ResolvedMcpServer { id: "mcp_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap(), name: "docs".into(), local: false, integration: None, safety_notes: Vec::new() };
        mcp.give(&server.node, &thread, None, Some(&runtime), &[given]);
        if leaves {
            owner_does(&hub, &owner, "thread.move", serde_json::json!({ "thread": thread, "project": other })).await;
        }
        go.notify_one();
        server.caught_up(&hub).await;
        assert_eq!(server.starts(&thread).len(), if leaves { 1 } else { 2 }, "leaves: {leaves}");
        assert_eq!(hub.transcripts.view(&thread).unwrap().node.is_none(), leaves);
        assert_eq!(mcp.given(&server.node, &thread).is_none(), leaves, "leaves: {leaves}");
    }
    stopped(hub, dir).await;
}

/// `itm_01MAPKZZW4AQENSC8JSERWD7YV`: a thread archived, parked or removed
/// tells the server it is noted on to end it only where that server takes
/// its work: never one whose project it left, though the hub is yet to hear
/// of the move. A removed thread's own project's server still takes away
/// what it placed for it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_threads_end_tells_no_server_it_left() {
    let (hub, owner, dir) = hub_that_runs_in("server-teardown", "claude-code").await;
    let (shop, other, server) = a_projects_server(&hub, &owner).await;
    for (how, own) in [("archived", vec!["archive"]), ("parked", vec!["stop", "end"]), ("removed", vec!["stop", "remove"])] {
        for left in [true, false] {
            let (thread, _) = idle_on_a_server(&hub, &owner, &server, &shop, &format!("{how}, left: {left}")).await;
            server.caught_up(&hub).await;
            if left {
                left_unheard(&hub, &thread, &other);
            }
            let since = server.frames.lock().unwrap().len();
            match how {
                "archived" => owner_does(&hub, &owner, "thread.archive", serde_json::json!({ "thread": thread })).await,
                "removed" => owner_does(&hub, &owner, "thread.remove", serde_json::json!({ "thread": thread })).await,
                // As its project's stop parks one that waited for a turn.
                _ => {
                    let row = pill_proto::RowRef::new(RowKind::Thread, thread.as_str());
                    let detail = serde_json::json!({ "was": "queued", "why": "its project was stopped" });
                    tell(&hub, Msg::Events(vec![Event { seq: 1, rev: hub.record.revision(), at: 0, actor: Actor::Hub, cause: Cause::Tick, kind: EventKind::ThreadParked, row, detail }]));
                }
            }
            server.caught_up(&hub).await;
            let told: Vec<&str> = server.frames.lock().unwrap()[since..]
                .iter()
                .filter_map(|frame| match frame {
                    HubFrame::Interrupt(order) if order.thread == thread => Some("stop"),
                    HubFrame::EndThread(order) if order.thread == thread => Some("end"),
                    HubFrame::ArchiveThread(order) if order.thread == thread => Some(if order.remove { "remove" } else { "archive" }),
                    _ => None,
                })
                .collect();
            assert_eq!(told, if left { Vec::new() } else { own.clone() }, "{how}, left: {left}");
            if how != "removed" {
                assert_eq!(hub.transcripts.view(&thread).unwrap().node.is_none(), left, "{how}, left: {left}");
            }
        }
    }
    stopped(hub, dir).await;
}

/// `itm_01MAPKZZW4AQENSC8JSERWD7YV`: a turn its node took and never began is
/// ended, and only a server that takes the thread's work is told so.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_that_never_began_is_stopped_on_no_server_its_thread_left() {
    let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
    let (hub, owner, dir) = hub_that_runs_with("server-ghost", "claude-code", clock, |config| config.ghost_turn_ms = 1_500).await;
    let (shop, other, server) = a_projects_server(&hub, &owner).await;
    for left in [true, false] {
        let (thread, _) = idle_on_a_server(&hub, &owner, &server, &shop, &format!("Never begun, left: {left}")).await;
        say(&hub, &owner, &thread, "second").await;
        let frame = server.started(&thread, 2).await;
        let turn = row_of(&hub, &thread).await.turn.expect("it runs");
        if left {
            left_unheard(&hub, &thread, &other);
        }
        server.answers(&hub, &frame, None);
        within("its turn is ended", || async { row_of(&hub, &thread).await.last_turn.filter(|last| last.turn == turn) }).await;
        server.caught_up(&hub).await;
        let told = server.told(&thread).iter().filter(|told| *told == "stop").count();
        assert_eq!(told, usize::from(!left), "left: {left}");
    }
    stopped(hub, dir).await;
}

/// `itm_01MAPKZZW4AQENSC8JSERWD7YV`: a hub that stopped between writing an
/// idle compaction's end and handling it, its thread since moved off that
/// server and told something: started again, the compaction is let go of
/// with its end, which never ends the turn that waits. It runs.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_unhandled_end_of_a_compaction_left_on_a_server_ends_no_newer_turn() {
    let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
    let (hub, owner, dir) = hub_that_runs_with("server-compaction-untold", "claude-code", clock.clone(), |_| {}).await;
    let (shop, other, server) = a_projects_server(&hub, &owner).await;
    let (thread, at) = idle_on_a_server(&hub, &owner, &server, &shop, "Moved as it ended").await;
    hub.compact_standalone(&thread, at, None);
    server.started(&thread, 2).await;
    let compact = server.last_start(&thread).unwrap();
    server.answers(&hub, &compact.id, None);
    marks(&hub, &server, &thread, 3, begun()).await;
    marks(&hub, &server, &thread, 4, done()).await;
    server.caught_up(&hub).await;
    // The machine its next turn is let in at, away as that turn is asked for.
    let studio = StandIn::connect(&hub, &owner, 1).await;
    studio.goes(&hub, hub.record.now()).await;
    owner_does(&hub, &owner, "thread.move", serde_json::json!({ "thread": thread, "project": other })).await;
    say(&hub, &owner, &thread, "second").await;
    hub.settle().await;
    let waits = row_of(&hub, &thread).await;
    assert!(waits.state == ThreadState::Running && waits.turn.is_some() && waits.place.is_some() && waits.node.is_none(), "the premise: {waits:?}");
    let config = hub.config.clone();
    hub.stop().await;
    // The transcript as the hub that stopped too soon left it.
    {
        let raw = rusqlite::Connection::open(config.transcripts_path()).unwrap();
        let left = raw.execute("UPDATE thread SET node = ?1, sent = ?2, told_seq = 2 WHERE thread = ?3 AND ended_seq = 4", [server.node.as_str(), compact.message.id.as_str(), thread.as_str()]).unwrap();
        assert_eq!(left, 1);
    }

    let hub = crate::Hub::start((*config).clone(), clock).await.unwrap();
    hub.settle().await;
    let view = hub.transcripts.view(&thread).unwrap();
    assert_eq!((view.node, view.sent.as_str(), view.told_seq), (None, "", 4), "let go of, its end accounted for");
    let row = row_of(&hub, &thread).await;
    assert_eq!((row.state, &row.turn, heads(&row)), (waits.state, &waits.turn, heads(&waits)), "its turn still waits: {:?}", row.last_turn);
    let studio = StandIn::attach(&hub, studio.node.clone(), 1);
    studio.started(&thread, 1).await;
    assert_eq!(studio.last_start(&thread).unwrap().message.text, "second");
    stopped(hub, dir).await;
}

/// `itm_01MAGPJX00J6BJY9TABT2JWGJR`: nothing that ends an idle compaction
/// under way on a server (its deadline, its thread archived, the server back
/// without it) stops it on one its thread has left, though the hub is yet to
/// hear of the move. The server of its own project is told.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_compactions_end_tells_no_server_its_thread_left() {
    let (hub, owner, dir) = hub_that_runs_in("server-compaction-stops", "claude-code").await;
    let (shop, other, mut server) = a_projects_server(&hub, &owner).await;
    let mut conn = 1;
    for how in ["deadline", "archived", "back without it"] {
        for left in [true, false] {
            let (thread, at) = idle_on_a_server(&hub, &owner, &server, &shop, &format!("{how}, left: {left}")).await;
            hub.compact_standalone(&thread, at, None);
            server.started(&thread, 2).await;
            let compact = server.last_start(&thread).unwrap();
            assert!(compact.compact.is_some(), "the premise: {}", compact.message.text);
            server.answers(&hub, &compact.id, None);
            marks(&hub, &server, &thread, 3, begun()).await;
            server.caught_up(&hub).await;
            if left {
                left_unheard(&hub, &thread, &other);
            }
            let mut since = server.frames.lock().unwrap().len();
            match how {
                "deadline" => tell(&hub, Msg::CompactDue { thread: thread.clone(), message: compact.message.id.clone() }),
                "archived" => owner_does(&hub, &owner, "thread.archive", serde_json::json!({ "thread": thread })).await,
                _ => {
                    conn += 1;
                    server = StandIn::attach(&hub, server.node.clone(), conn);
                    since = 0;
                }
            }
            server.caught_up(&hub).await;
            let told: Vec<String> = server.frames.lock().unwrap()[since..]
                .iter()
                .filter(|frame| match frame {
                    HubFrame::Interrupt(order) => order.thread == thread,
                    HubFrame::StartTurn(start) => start.thread == thread,
                    _ => false,
                })
                .map(|frame| format!("{frame:?}"))
                .collect();
            assert_eq!(told.is_empty(), left, "{how}, left: {left}: {told:?}");
        }
    }
    stopped(hub, dir).await;
}

/// `itm_01MAGPJX00J6BJY9TABT2JWGJR`: a compaction still held on a server its
/// thread left holds no turn back, though the thread is noted on no machine:
/// its next one runs on another.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_compaction_held_on_a_server_its_thread_is_not_noted_on_holds_no_turn() {
    let (hub, owner, dir) = hub_that_runs_in("server-compaction-unnoted", "claude-code").await;
    let (shop, other, server) = a_projects_server(&hub, &owner).await;
    let (thread, at) = idle_on_a_server(&hub, &owner, &server, &shop, "Held, not noted").await;
    hub.compact_standalone(&thread, at, None);
    server.started(&thread, 2).await;
    left_unheard(&hub, &thread, &other);
    hub.transcripts.set(&thread, Meta::NoNode);
    let studio = StandIn::connect(&hub, &owner, 1).await;
    say(&hub, &owner, &thread, "second").await;
    studio.started(&thread, 1).await;
    assert!(studio.last_start(&thread).unwrap().compact.is_none(), "its own words");
    assert_eq!(server.starts(&thread).len(), 2, "nothing more is sent to the server");
    stopped(hub, dir).await;
}

/// `itm_01MAKRY48VDCHVW8H907YX5KS4`: nor does one where the row of the thread
/// names another machine by now, noted on the server still or on none: the
/// compaction is let go of with the server, and its next turn runs on that
/// machine.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_compaction_held_on_a_server_holds_no_turn_of_a_thread_on_another_machine_since() {
    let (hub, owner, dir) = hub_that_runs_in("server-compaction-elsewhere", "claude-code").await;
    let (shop, other, server) = a_projects_server(&hub, &owner).await;
    let studio = StandIn::connect(&hub, &owner, 1).await;
    for noted in [true, false] {
        let (thread, at) = idle_on_a_server(&hub, &owner, &server, &shop, &format!("Held, noted: {noted}")).await;
        hub.compact_standalone(&thread, at, None);
        server.started(&thread, 2).await;
        left_unheard(&hub, &thread, &other);
        row_as(&hub, &thread, &other, Some(&studio.node));
        if !noted {
            hub.transcripts.set(&thread, Meta::NoNode);
        }
        say(&hub, &owner, &thread, "second").await;
        studio.started(&thread, 1).await;
        assert!(studio.last_start(&thread).unwrap().compact.is_none(), "noted: {noted}: its own words");
        assert_eq!(server.starts(&thread).len(), 2, "noted: {noted}: nothing more is sent to the server");
        assert_eq!(hub.transcripts.view(&thread).unwrap().node.as_ref(), Some(&studio.node), "noted: {noted}");
    }
    stopped(hub, dir).await;
}

/// `itm_01MAGPJX00J6BJY9TABT2JWGJR`: an idle compaction a hub that stopped
/// too soon still notes on a server its thread left is never held again,
/// neither as its start is heard nor by a reconcile that comes before the
/// server is taken up: it is let go of, with the turn it shows open.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_compaction_noted_on_a_server_its_thread_left_is_never_held_again() {
    let (hub, owner, dir) = hub_that_runs_in("server-compaction-stale", "claude-code").await;
    let (shop, other, mut server) = a_projects_server(&hub, &owner).await;
    let mut conn = 1;
    for how in ["its start", "a reconcile"] {
        for left in [true, false] {
            let (thread, _) = idle_on_a_server(&hub, &owner, &server, &shop, &format!("{how}, left: {left}")).await;
            hub.transcripts.set(&thread, Meta::Sent("compact-9-1".into()));
            if how == "its start" {
                if left {
                    left_unheard(&hub, &thread, &other);
                }
                marks(&hub, &server, &thread, 3, begun()).await;
                server.caught_up(&hub).await;
            } else {
                // Back on a line it has not said hello on: its start, heard
                // before the thread left, settles nothing.
                conn += 1;
                let (line, _unread) = hub.nodes.outbox().line();
                hub.nodes.outbox().put(&server.node, conn, line);
                marks(&hub, &server, &thread, 3, begun()).await;
                hub.settle().await;
                let view = hub.transcripts.view(&thread).unwrap();
                assert!(view.node.is_some() && view.turn_open && !view.sent.is_empty(), "the premise: {view:?}");
                if left {
                    left_unheard(&hub, &thread, &other);
                }
                reconciled(&hub, || tell(&hub, Msg::Reconcile { node: None, conn: None })).await;
            }
            let view = hub.transcripts.view(&thread).unwrap();
            assert_eq!((view.node.is_none(), view.turn_open, view.sent.is_empty()), (left, !left, left), "{how}, left: {left}, {view:?}");
            if how == "a reconcile" {
                conn += 1;
                server = StandIn::attach(&hub, server.node.clone(), conn);
                server.caught_up(&hub).await;
            }
        }
    }
    stopped(hub, dir).await;
}

// ------------------ a copy of the hub a move left

/// Every row `transcripts.db` has, as it is on disk, by its table.
fn transcripts_on_disk(config: &crate::Config) -> BTreeMap<String, Vec<String>> {
    let raw = rusqlite::Connection::open(config.transcripts_path()).unwrap();
    raw.busy_timeout(Duration::from_secs(5)).unwrap();
    let mut tables = raw.prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name IN ('thread', 'piece')").unwrap();
    let names: Vec<String> = tables.query_map([], |row| row.get(0)).unwrap().map(Result::unwrap).collect();
    assert_eq!(names.len(), 2, "the tables looked at are there: {names:?}");
    let rows = |name: &String| {
        let mut all = raw.prepare(&format!("SELECT * FROM {name}")).unwrap();
        let columns = all.column_count();
        let mut rows: Vec<String> = all
            .query_map([], |row| Ok((0..columns).map(|n| format!("{:?}", row.get_ref(n).unwrap())).collect::<Vec<_>>().join("|")))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        rows.sort();
        rows
    };
    names.iter().map(|name| (name.clone(), rows(name))).collect()
}

/// `itm_01MB9KH117EEVYVSGRV8AGAZFX`: a copy of the hub a move left ends no
/// turn open there, one whose thread left its server among them: neither as
/// it is demoted nor started again so. Its transcripts and its tokens on
/// disk stay as they stood, and the token that is not taken away serves
/// nobody. The same hub, not demoted, lets go of that thread as it starts.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_demoted_copy_ends_no_turn_left_open_and_serves_its_token_to_nobody() {
    use pill_gateway::hub::Whose;
    for demoted in [true, false] {
        let what = format!("demoted: {demoted}");
        let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
        let (hub, owner, dir) = hub_that_runs_with(&format!("moved-away-{demoted}"), "claude-code", clock.clone(), |_| {}).await;
        let (shop, other, server) = a_projects_server(&hub, &owner).await;
        let (thread, _) = idle_on_a_server(&hub, &owner, &server, &shop, "Open as the hub moved").await;
        if demoted {
            // Its token's digest, as the hub fills it in for the owner.
            let digest = crate::keys::digest("the move's token");
            owner_does(&hub, &owner, "workspace.move_hub", serde_json::json!({ "dest": { "kind": "new", "mode": "standalone" }, "digest": digest })).await;
        }
        say(&hub, &owner, &thread, "second").await;
        let second = server.started(&thread, 2).await;
        server.answers(&hub, &second, None);
        marks(&hub, &server, &thread, 3, begun()).await;
        server.caught_up(&hub).await;
        let token = hub.tokens.for_thread(&thread, 1).unwrap();
        within("its turn is served", || async { matches!(hub.tokens.whose_asks(&token), Whose::Thread(_)).then_some(()) }).await;
        assert_eq!(hub.tokens.caller(&token), Some(thread.clone()), "{what}: the premise");
        let open = hub.transcripts.view(&thread).unwrap();
        assert!(open.node.as_ref() == Some(&server.node) && open.turn_open, "the premise: {open:?}");
        left_unheard(&hub, &thread, &other);

        let closed = |hub: &crate::Hub, when: &str| {
            assert!(matches!(hub.tokens.whose_asks(&token), Whose::Closed(of) if of == thread), "{when}: no model is asked with it");
            assert!(matches!(hub.tokens.whose_now(&token), Whose::Closed(of) if of == thread), "{when}: nor anything else");
            assert_eq!(hub.tokens.caller(&token), None, "{when}: nor is it a caller of the hub's tools");
            assert!(hub.keys.tokens().unwrap().contains(&(thread.clone(), token.clone())), "{when}: on disk as it was");
            let view = hub.transcripts.view(&thread).unwrap();
            assert_eq!((&view.node, view.turn_open, view.started_seq, &view.sent), (&open.node, true, open.started_seq, &open.sent), "{when}: {view:?}");
        };
        if demoted {
            let moved = pill_proto::command::HubDemoted { to: "a new machine".into(), export_id: "e1".into() };
            hub.record.hub("demoted:e1", Command::HubDemoted(moved)).await.unwrap();
            closed(&hub, "as it is demoted");
            tell(&hub, Msg::Reconcile { node: None, conn: None });
            // Answered still: whoever waits on the runner is not left there.
            tokio::time::timeout(SOON, hub.settle()).await.expect("it settles");
            closed(&hub, "a reconcile later");
            assert_eq!(server.starts(&thread).len(), 2, "nothing more is sent to the server");
        }
        let config = hub.config.clone();
        hub.stop().await;
        let (left, kept) = (transcripts_on_disk(&config), crate::keys::Keys::open(&config.keys_path(), &config.local_key_path()).unwrap().tokens().unwrap());

        let hub = crate::Hub::start((*config).clone(), clock).await.unwrap();
        assert_eq!(hub.record.is_demoted(), demoted);
        tell(&hub, Msg::Reconcile { node: None, conn: None });
        tokio::time::timeout(SOON, hub.settle()).await.expect("it settles");
        if demoted {
            closed(&hub, "started again");
            hub.stop().await;
            assert_eq!(transcripts_on_disk(&config), left, "its transcripts are as the move left them");
            assert_eq!(crate::keys::Keys::open(&config.keys_path(), &config.local_key_path()).unwrap().tokens().unwrap(), kept, "and its tokens");
        } else {
            let view = within("it is let go of", || async { hub.transcripts.view(&thread).filter(|view| view.node.is_none()) }).await;
            assert!(!view.turn_open, "its turn ended: {view:?}");
            assert_eq!(hub.tokens.thread_of(&token), None, "its token taken away");
            hub.stop().await;
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// What of a hub's upkeep goes on in `hub`, which has a gateway: its
/// sign-ins renewed, its accounts' limits read, dictation's and speech's
/// local models followed.
fn kept_up(hub: &crate::Hub) -> [bool; 4] {
    let feed = hub.gateway.as_ref().unwrap().feed();
    let (renewed, read) = (Arc::strong_count(&feed.renewer().looking) > 1, feed.discover_models(None));
    [renewed, read, Arc::strong_count(&hub.places.dictation.following) > 1, Arc::strong_count(&hub.places.tts.following) > 1]
}

/// `itm_01MB9KH117EEVYVSGRV8AGAZFX`: what a hub keeps up by itself stops as
/// a move demotes it, and a copy a move left begins none of it: no sign-in
/// is renewed or let go, no limits are read, no local model is followed, no
/// Agent-Managed node is looked after, and what an older hub left in its
/// folder stays. The same hub, not demoted, does each as it starts.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_demoted_copy_keeps_nothing_up_that_is_the_moved_hubs() {
    use std::sync::atomic::Ordering;
    for demoted in [true, false] {
        let what = format!("demoted: {demoted}");
        let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
        let (hub, owner, dir) = hub_that_runs_with(&format!("moved-away-upkeep-{demoted}"), "claude-code", clock.clone(), |config| config.gateway = Some(config.data.join("no-gateway-here"))).await;
        assert_eq!(kept_up(&hub), [true; 4], "{what}: the premise");
        within("the nodes are looked after", || async { (hub.places.agent_nodes.rounds.load(Ordering::Relaxed) > 0).then_some(()) }).await;
        // A sign-in begun, lapsed by the next start.
        let begun = crate::oauth::Flow {
            account: "old".into(),
            provider: "google-antigravity".into(),
            state: "s".into(),
            verifier: "v".into(),
            redirect_uri: "http://127.0.0.1:8085/".into(),
            lapses_at: 1_900_000_001_000,
            device_code: None,
            interval_s: None,
            sign_in_rev: None,
        };
        hub.keys.put_secret("signin:old", &serde_json::to_string(&begun).unwrap(), 1).unwrap();
        if demoted {
            let digest = crate::keys::digest("the move's token");
            owner_does(&hub, &owner, "workspace.move_hub", serde_json::json!({ "dest": { "kind": "new", "mode": "standalone" }, "digest": digest })).await;
            let moved = pill_proto::command::HubDemoted { to: "a new machine".into(), export_id: "e1".into() };
            hub.record.hub("demoted:e1", Command::HubDemoted(moved)).await.unwrap();
            hub.places.demote();
            within("its upkeep stops", || async { (kept_up(&hub) == [false; 4]).then_some(()) }).await;
        }
        let config = hub.config.clone();
        hub.stop().await;
        let replies = config.data.join("channel-replies.json");
        std::fs::write(&replies, "{}").unwrap();
        clock.advance(60_000);

        let hub = crate::Hub::start((*config).clone(), clock).await.unwrap();
        assert_eq!(hub.record.is_demoted(), demoted);
        tokio::time::timeout(SOON, hub.settle()).await.expect("it settles");
        let signing_in = |hub: &crate::Hub| hub.keys.secret("signin:old").is_some();
        let looked_after = |hub: &crate::Hub| hub.places.agent_nodes.rounds.load(Ordering::Relaxed) > 0;
        assert_eq!(kept_up(&hub), [!demoted; 4], "{what}: started again");
        assert_eq!(replies.exists(), demoted, "{what}: its folder");
        if demoted {
            // Long enough for a first round of any of it, begun at once.
            tokio::time::sleep(Duration::from_millis(500)).await;
            assert!(signing_in(&hub), "its keys are as the move left them");
            assert!(!looked_after(&hub), "no node is looked after");
        } else {
            within("each is done", || async { (!signing_in(&hub) && looked_after(&hub)).then_some(()) }).await;
        }
        hub.stop().await;
        let _ = std::fs::remove_dir_all(&dir);
    }
}

// ------------------ a compaction over, its message's turn being prepared

/// `node` writes piece `seq` of `thread`: a turn of it begun, or ended.
async fn marks(hub: &crate::Hub, node: &StandIn, thread: &ThreadId, seq: u64, mark: TurnMark) {
    let piece = wire::EntryFrame { thread: thread.clone(), seq, at: hub.record.now(), block: seq, open: false, entry: None, detail: None, turn: Some(mark), ask: None, retract: false };
    assert!(matches!(hub.transcripts.take(&node.node, &piece), crate::transcripts::Taken::Next), "piece {seq} is next");
    hub.transcripts.write(&node.node, piece).await;
    hub.transcripts.flush().await;
}

fn begun() -> TurnMark {
    TurnMark::Started { harness: None, model: None, member: false, grant: None, turn_id: None }
}

fn done() -> TurnMark {
    TurnMark::Ended { outcome: TurnOutcome::Completed, error: None, how: None, grant: None, prompt_persisted: false, turn_id: None }
}

/// What the hub keeps as last handed for `thread`, without its turn.
fn last_handed(hub: &crate::Hub, thread: &ThreadId) -> String {
    sent_parts(&hub.transcripts.view(thread).expect("known").sent).1.to_owned()
}

/// A thread that ran a turn (its pieces 1 and 2) and was asked to compact,
/// then told "Where were we?": the compaction turn its node was handed
/// ahead of it, not answered yet.
async fn compacting_thread(hub: &crate::Hub, owner: &Actor, node: &StandIn, title: &str) -> (ThreadId, StartTurn) {
    let thread = resting_thread(hub, owner, title).await;
    say(hub, owner, &thread, "first").await;
    let first = node.started(&thread, 1).await;
    let made = node.frames.lock().unwrap().iter().find_map(|frame| match frame {
        HubFrame::CreateThread(create) if create.thread == thread => Some(create.id.clone()),
        _ => None,
    });
    node.answers(hub, &made.expect("made on its node first"), None);
    node.answers(hub, &first, None);
    marks(hub, node, &thread, 1, begun()).await;
    marks(hub, node, &thread, 2, done()).await;
    within("its first turn is over", || async { row_of(hub, &thread).await.last_turn }).await;
    hub.settle().await;
    owner_does(hub, owner, "thread.compact", serde_json::json!({ "thread": thread })).await;
    hub.settle().await;
    say(hub, owner, &thread, "Where were we?").await;
    node.started(&thread, 2).await;
    let compact = node.last_start(&thread).unwrap();
    assert!(compact.compact.is_some() && compact.message.id.starts_with(COMPACT_MESSAGE), "a compaction first: {}", compact.message.text);
    assert_eq!(last_handed(hub, &thread), compact.message.id);
    (thread, compact)
}

/// Waits until the reconcile `ask` asks for has looked at its threads.
async fn reconciled(hub: &crate::Hub, ask: impl FnOnce()) {
    let before = probe(hub).await.reconciled;
    ask();
    within("the reconcile is done", || async {
        let now = probe(hub).await;
        (now.reconcile.is_none() && now.reconciled > before).then_some(())
    })
    .await;
}

/// `thread`'s compaction is over and its message's turn held as it is
/// prepared (`gate`): a reconcile of every thread's never holds the
/// compaction again, and let go, the message is handed, once, as the
/// `count`th turn `node` is started, in the record's same turn.
async fn never_held_again(hub: &crate::Hub, node: &StandIn, thread: &ThreadId, gate: &dispatch::prep_gate::Held, turn: &str, count: usize) {
    reading(gate, 1).await;
    reconciled(hub, || tell(hub, Msg::Reconcile { node: None, conn: None })).await;
    assert_eq!(preps(hub).await.1, vec![thread.clone()], "its message's turn is still being prepared");
    assert_eq!(node.starts(thread).len(), count - 1, "nothing handed meanwhile");
    // Checked past the hand-off, so that a compaction held again is seen
    // for what it does: the message never handed.
    let sent = last_handed(hub, thread);
    gate.release();
    node.started(thread, count).await;
    assert_eq!(sent, "", "the compaction was forgotten before its message was prepared");
    node.caught_up(hub).await;
    assert_eq!(node.starts(thread).len(), count, "handed once: {:?}", node.told(thread));
    let start = node.last_start(thread).unwrap();
    assert!(start.compact.is_none() && start.message.text.contains("Where were we?"), "its message: {}", start.message.text);
    let row = row_of(hub, thread).await;
    assert_eq!((row.state, turn_of(&row).as_str()), (ThreadState::Running, turn), "in the record's same turn");
    assert!(start.id.contains(turn), "{} is of {turn}", start.id);
}

/// A compaction ended, and a reconcile comes as its message's turn is
/// prepared off the loop: what the hub kept of the compaction as handed is
/// gone by then, so it is never held again (it has no end left to come, and
/// its message would wait for the compaction's deadline).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_compaction_over_is_never_held_again_by_a_reconcile_as_its_message_is_prepared() {
    let (hub, owner, dir) = hub_that_runs_in("compacted-reconcile", "claude-code").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let (thread, compact) = compacting_thread(&hub, &owner, &node, "Compacted").await;
    let turn = turn_of(&row_of(&hub, &thread).await);
    node.answers(&hub, &compact.id, None);
    marks(&hub, &node, &thread, 3, begun()).await;
    hub.settle().await;
    let gate = dispatch::prep_gate::hold(&thread);
    marks(&hub, &node, &thread, 4, done()).await;
    never_held_again(&hub, &node, &thread, &gate, &turn, 3).await;
    assert_eq!(hub.transcripts.view(&thread).unwrap().told_seq, 4, "its end is accounted for");
    stopped(hub, dir).await;
}

/// The same with its node back on a new connection as the message's turn is
/// prepared: its own look finds no compaction to hold or to call lost, and
/// the message goes to the connection it has now.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_compaction_over_is_never_held_again_as_its_node_comes_back() {
    let (hub, owner, dir) = hub_that_runs_in("compacted-node-back", "claude-code").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let (thread, compact) = compacting_thread(&hub, &owner, &node, "Back").await;
    let turn = turn_of(&row_of(&hub, &thread).await);
    node.answers(&hub, &compact.id, None);
    marks(&hub, &node, &thread, 3, begun()).await;
    hub.settle().await;
    let gate = dispatch::prep_gate::hold(&thread);
    marks(&hub, &node, &thread, 4, done()).await;
    reading(&gate, 1).await;
    let mut back = None;
    reconciled(&hub, || back = Some(StandIn::attach(&hub, node.node.clone(), 2))).await;
    let back = back.unwrap();
    never_held_again(&hub, &back, &thread, &gate, &turn, 1).await;
    assert_eq!(node.starts(&thread).len(), 2, "nothing more to the connection it left");
    stopped(hub, dir).await;
}

/// A compaction its node refused is as over as one that ended.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_compaction_refused_is_never_held_again_as_its_message_is_prepared() {
    let (hub, owner, dir) = hub_that_runs_in("compaction-refused", "claude-code").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let (thread, compact) = compacting_thread(&hub, &owner, &node, "Refused").await;
    let turn = turn_of(&row_of(&hub, &thread).await);
    let gate = dispatch::prep_gate::hold(&thread);
    node.answers(&hub, &compact.id, Some("the harness is not on this node"));
    never_held_again(&hub, &node, &thread, &gate, &turn, 3).await;
    stopped(hub, dir).await;
}

/// So is one its node took and never began, let go at its deadline.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_compaction_never_begun_is_never_held_again_as_its_message_is_prepared() {
    let (hub, owner, dir) = hub_that_runs_in("compaction-never-begun", "claude-code").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let (thread, compact) = compacting_thread(&hub, &owner, &node, "Never begun").await;
    let turn = turn_of(&row_of(&hub, &thread).await);
    node.answers(&hub, &compact.id, None);
    hub.settle().await;
    let gate = dispatch::prep_gate::hold(&thread);
    tell(&hub, Msg::CompactDue { thread: thread.clone(), message: compact.message.id.clone() });
    never_held_again(&hub, &node, &thread, &gate, &turn, 3).await;
    stopped(hub, dir).await;
}

/// So is one its node, back on a new connection, shows neither open nor
/// ended: lost there, by its own look. Until that look it is kept as
/// handed, which is what holds one that still runs again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_compaction_lost_on_its_node_is_never_held_again_as_its_message_is_prepared() {
    let (hub, owner, dir) = hub_that_runs_in("compaction-lost", "claude-code").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let (thread, _) = compacting_thread(&hub, &owner, &node, "Lost").await;
    let turn = turn_of(&row_of(&hub, &thread).await);
    let gate = dispatch::prep_gate::hold(&thread);
    let mut back = None;
    reconciled(&hub, || back = Some(StandIn::attach(&hub, node.node.clone(), 2))).await;
    never_held_again(&hub, &back.unwrap(), &thread, &gate, &turn, 1).await;
    stopped(hub, dir).await;
}

/// A compaction its node, back on a new connection, shows nothing of is let
/// go, but it ran there all along: what its node wrote meanwhile comes right
/// behind its welcome. Its start and its end are still the compaction's: the
/// record's turn never ends with its message unanswered.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_compaction_called_lost_that_ran_still_lets_its_message_run_in_the_same_turn() {
    let (hub, owner, dir) = hub_that_runs_in("compaction-not-lost", "claude-code").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let (thread, compact) = compacting_thread(&hub, &owner, &node, "Not lost").await;
    let turn = turn_of(&row_of(&hub, &thread).await);
    node.answers(&hub, &compact.id, None);
    hub.settle().await;
    let gate = dispatch::prep_gate::hold(&thread);
    let mut back = None;
    reconciled(&hub, || back = Some(StandIn::attach(&hub, node.node.clone(), 2))).await;
    let back = back.unwrap();
    reading(&gate, 1).await;
    assert_eq!(last_handed(&hub, &thread), "", "called lost by its node's look");
    marks(&hub, &back, &thread, 3, begun()).await;
    marks(&hub, &back, &thread, 4, done()).await;
    never_held_again(&hub, &back, &thread, &gate, &turn, 1).await;
    stopped(hub, dir).await;
}

/// A compaction that began and ended as its deadline came, its marks still
/// on their way behind it, was begun: they are its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_compaction_over_as_its_deadline_comes_lets_its_message_run_in_the_same_turn() {
    let (hub, owner, dir) = hub_that_runs_in("compaction-deadline-over", "claude-code").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let (thread, compact) = compacting_thread(&hub, &owner, &node, "Over at its deadline").await;
    let turn = turn_of(&row_of(&hub, &thread).await);
    node.answers(&hub, &compact.id, None);
    hub.settle().await;
    let gate = dispatch::prep_gate::hold(&thread);
    // The deadline's message first, its marks behind it, and both written by
    // the time the runner takes it.
    let release = hub.pause_runner().await;
    tell(&hub, Msg::CompactDue { thread: thread.clone(), message: compact.message.id.clone() });
    marks(&hub, &node, &thread, 3, begun()).await;
    marks(&hub, &node, &thread, 4, done()).await;
    let _ = release.send(());
    never_held_again(&hub, &node, &thread, &gate, &turn, 3).await;
    stopped(hub, dir).await;
}

/// A compaction let go at its deadline that begins just after, and ends, as
/// its message's turn is prepared: both are still its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_compaction_begun_just_past_its_deadline_lets_its_message_run_in_the_same_turn() {
    let (hub, owner, dir) = hub_that_runs_in("compaction-late", "claude-code").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let (thread, compact) = compacting_thread(&hub, &owner, &node, "Late").await;
    let turn = turn_of(&row_of(&hub, &thread).await);
    node.answers(&hub, &compact.id, None);
    hub.settle().await;
    let gate = dispatch::prep_gate::hold(&thread);
    tell(&hub, Msg::CompactDue { thread: thread.clone(), message: compact.message.id.clone() });
    reading(&gate, 1).await;
    assert_eq!(last_handed(&hub, &thread), "", "let go at its deadline");
    marks(&hub, &node, &thread, 3, begun()).await;
    marks(&hub, &node, &thread, 4, done()).await;
    never_held_again(&hub, &node, &thread, &gate, &turn, 3).await;
    stopped(hub, dir).await;
}

/// One begun so late holds its message back while it runs, as any does, and
/// is kept as handed again meanwhile (what a hub restarted then finds it
/// by): its message, prepared by then, is handed only once it ends.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_compaction_begun_past_its_deadline_holds_its_message_until_it_ends() {
    let (hub, owner, dir) = hub_that_runs_in("compaction-late-runs", "claude-code").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let (thread, compact) = compacting_thread(&hub, &owner, &node, "Late, and runs").await;
    let turn = turn_of(&row_of(&hub, &thread).await);
    node.answers(&hub, &compact.id, None);
    hub.settle().await;
    let gate = dispatch::prep_gate::hold(&thread);
    tell(&hub, Msg::CompactDue { thread: thread.clone(), message: compact.message.id.clone() });
    reading(&gate, 1).await;
    marks(&hub, &node, &thread, 3, begun()).await;
    gate.release();
    node.caught_up(&hub).await;
    assert_eq!(node.starts(&thread).len(), 2, "held back while it runs: {:?}", node.told(&thread));
    assert_eq!(last_handed(&hub, &thread), compact.message.id, "kept as handed while it runs");

    let gate = dispatch::prep_gate::hold(&thread);
    marks(&hub, &node, &thread, 4, done()).await;
    never_held_again(&hub, &node, &thread, &gate, &turn, 3).await;
    stopped(hub, dir).await;
}

/// A thread a rewind holds is not left to a write the runner has yet to
/// hear of: the reconcile is over without it, and what waits in it runs once
/// the rewind lets go.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reconcile_is_over_without_a_thread_a_rewind_holds() {
    let (hub, _config, clock, owner, dir) = hub_that_gathers("rewind-reconcile").await;
    let machine = StandIn::connect(&hub, &owner, 1).await;
    let id = told_an_answer(&hub, &owner, "Held by a rewind").await;
    clock.advance(GATHERS_MS + 1);
    let hold = crate::rewinds::RewindHold::take(&id, None).expect("held");
    machine.says_hello(&hub, 1);
    tokio::time::timeout(SOON, machine.caught_up(&hub)).await.expect("the reconcile ends");
    assert!(machine.starts(&id).is_empty(), "nothing is sent while the rewind holds the thread");
    drop(hold);
    tell(&hub, Msg::RewindEnded { thread: id.clone(), applied: false });
    machine.started(&id, 1).await;
    stopped(hub, dir).await;
}

/// A rewind that takes hold of a thread as its turn is prepared: read for,
/// the turn is put off, not sent, and sent once the rewind lets go without
/// being taken. A rewind's stop of a turn being prepared ends it here and
/// takes nothing out of the queue: what waits there is the rewound
/// version's, and runs in a turn of its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_rewind_as_a_turn_is_prepared_puts_it_off_and_its_stop_leaves_the_queue() {
    let (hub, owner, dir) = hub_that_runs("rewind-prep").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let thread = resting_thread(&hub, &owner, "Held").await;
    let gate = dispatch::prep_gate::hold(&thread);
    say(&hub, &owner, &thread, "go").await;
    reading(&gate, 1).await;
    let hold = crate::rewinds::RewindHold::take(&thread, None).expect("held");
    gate.release();
    within("its sending is put off", || async { crate::rewinds::deferred(&thread).then_some(()) }).await;
    node.caught_up(&hub).await;
    assert!(node.starts(&thread).is_empty(), "nothing is sent while the rewind holds the thread");
    drop(hold);
    tell(&hub, Msg::RewindEnded { thread: thread.clone(), applied: false });
    node.started(&thread, 1).await;
    node.caught_up(&hub).await;
    assert_eq!(node.starts(&thread).len(), 1);
    assert!(!crate::rewinds::deferred(&thread));

    let thread = resting_thread(&hub, &owner, "Rewound").await;
    let gate = dispatch::prep_gate::hold(&thread);
    say(&hub, &owner, &thread, "kept").await;
    reading(&gate, 1).await;
    let turn = turn_of(&row_of(&hub, &thread).await);
    tell(&hub, Msg::Events(vec![pill_proto::Event {
        seq: 900_010,
        rev: hub.record.revision(),
        at: 1_900_000_000_000,
        actor: owner.clone(),
        cause: Cause::Command { id: "rewound-as-prepared".into() },
        kind: pill_proto::EventKind::ThreadInterruptAsked,
        row: pill_proto::RowRef::new(RowKind::Thread, thread.as_str()),
        detail: serde_json::json!({ "turn": turn, "why": "rewound" }),
    }]));
    within("the turn ended", || async { row_of(&hub, &thread).await.last_turn.is_some_and(|last| last.turn.to_string() == turn && last.how == HowEnded::Interrupted).then_some(()) }).await;
    gate.release();
    node.started(&thread, 1).await;
    node.caught_up(&hub).await;
    assert_eq!(node.told(&thread), ["start kept"], "sent once, in a turn after the one stopped");
    assert_ne!(turn_of(&row_of(&hub, &thread).await), turn);
    stopped(hub, dir).await;
}

/// The record's word that `thread`'s `turn` is stopped by a rewind.
fn rewound_stop(hub: &crate::Hub, owner: &Actor, thread: &ThreadId, turn: &str, seq: u64) {
    tell(hub, Msg::Events(vec![pill_proto::Event {
        seq,
        rev: hub.record.revision(),
        at: 1_900_000_000_000,
        actor: owner.clone(),
        cause: Cause::Command { id: format!("rewound-{seq}") },
        kind: pill_proto::EventKind::ThreadInterruptAsked,
        row: pill_proto::RowRef::new(RowKind::Thread, thread.as_str()),
        detail: serde_json::json!({ "turn": turn, "why": "rewound" }),
    }]));
}

/// A thread idle after a turn on `node` (its pieces 1 and 2): when that
/// turn ended.
async fn idle_after_a_turn(hub: &crate::Hub, owner: &Actor, node: &StandIn, title: &str) -> (ThreadId, i64) {
    let thread = resting_thread(hub, owner, title).await;
    let at = idle_after_its_first(hub, owner, node, &thread).await;
    (thread, at)
}

/// [`idle_after_a_turn`], of `thread`, which has run none yet.
async fn idle_after_its_first(hub: &crate::Hub, owner: &Actor, node: &StandIn, thread: &ThreadId) -> i64 {
    say(hub, owner, thread, "first").await;
    let first = node.started(thread, 1).await;
    let made = node.frames.lock().unwrap().iter().find_map(|frame| match frame {
        HubFrame::CreateThread(create) if create.thread == *thread => Some(create.id.clone()),
        _ => None,
    });
    node.answers(hub, &made.expect("made on its node first"), None);
    node.answers(hub, &first, None);
    marks(hub, node, thread, 1, begun()).await;
    marks(hub, node, thread, 2, done()).await;
    let last = within("its first turn is over", || async { row_of(hub, thread).await.last_turn }).await;
    hub.settle().await;
    last.at
}

/// No idle compaction starts while a rewind holds the thread; and one that
/// ends under the hold, the rewind having stopped it on its node, puts no
/// sending off for a thread with no turn, which a stop of a later turn
/// would find.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_idle_compaction_never_starts_under_a_rewinds_hold_and_ends_under_one_quietly() {
    let (hub, owner, dir) = hub_that_runs_in("rewind-idle-compaction", "claude-code").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let (thread, at) = idle_after_a_turn(&hub, &owner, &node, "Held, idle").await;
    let hold = crate::rewinds::RewindHold::take(&thread, None).expect("held");
    hub.compact_standalone(&thread, at, None);
    node.caught_up(&hub).await;
    assert_eq!(node.starts(&thread).len(), 1, "nothing starts while the rewind holds it");
    drop(hold);
    tell(&hub, Msg::RewindEnded { thread: thread.clone(), applied: false });
    hub.compact_standalone(&thread, at, None);
    node.started(&thread, 2).await;
    let compact = node.last_start(&thread).unwrap();
    assert!(compact.compact.is_some(), "let go, it is compacted: {}", compact.message.text);

    node.answers(&hub, &compact.id, None);
    marks(&hub, &node, &thread, 3, begun()).await;
    let hold = crate::rewinds::RewindHold::take(&thread, None).expect("held");
    marks(&hub, &node, &thread, 4, done()).await;
    within("the compaction is over", || async { last_handed(&hub, &thread).is_empty().then_some(()) }).await;
    node.caught_up(&hub).await;
    assert!(!crate::rewinds::deferred(&thread), "no turn, so no sending put off");
    drop(hold);
    stopped(hub, dir).await;
}

/// A turn put off by a rewind's hold as an idle compaction runs on the
/// node: the rewind's stop ends that turn at once, as one never sent, not
/// once the compaction ends. The compaction goes on, and what waits runs
/// behind it in a turn of its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_rewinds_stop_ends_a_turn_put_off_beside_an_idle_compaction() {
    let (hub, owner, dir) = hub_that_runs_in("rewind-beside-compaction", "claude-code").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let (thread, at) = idle_after_a_turn(&hub, &owner, &node, "Beside").await;
    hub.compact_standalone(&thread, at, None);
    node.started(&thread, 2).await;
    let compact = node.last_start(&thread).unwrap();
    node.answers(&hub, &compact.id, None);
    marks(&hub, &node, &thread, 3, begun()).await;
    hub.settle().await;

    // Its turn asked for just before the rewind took hold, and started by
    // the record just after: its sending is put off.
    let hold = crate::rewinds::RewindHold::take(&thread, None).expect("held");
    say(&hub, &owner, &thread, "kept").await;
    let wanted = Command::HubTurnWanted(pill_proto::command::TurnWanted { thread: thread.clone(), person_waiting: true, move_up_only_if_queued: false });
    hub.record.hub(format!("wanted-{thread}"), wanted).await.unwrap();
    within("its sending is put off", || async { crate::rewinds::deferred(&thread).then_some(()) }).await;
    let turn = turn_of(&row_of(&hub, &thread).await);
    rewound_stop(&hub, &owner, &thread, &turn, 900_020);
    within("its turn ends at once", || async { row_of(&hub, &thread).await.last_turn.is_some_and(|last| last.turn.to_string() == turn && last.how == HowEnded::Interrupted).then_some(()) }).await;
    assert_eq!(sent_parts(&hub.transcripts.view(&thread).unwrap().sent).1, compact.message.id, "the compaction goes on");
    drop(hold);
    tell(&hub, Msg::RewindEnded { thread: thread.clone(), applied: true });
    node.caught_up(&hub).await;
    assert_eq!(node.starts(&thread).len(), 2, "nothing beside the compaction");
    marks(&hub, &node, &thread, 4, done()).await;
    node.started(&thread, 3).await;
    let next = node.last_start(&thread).unwrap();
    assert!(next.compact.is_none() && next.message.text.contains("kept"), "{}", next.message.text);
    assert_ne!(turn_of(&row_of(&hub, &thread).await), turn, "in a turn of its own");
    stopped(hub, dir).await;
}

/// A rewind's stop of a turn being prepared, its node said to hold an idle
/// compaction. Away with it: still known for one after. Held again since,
/// the turn behind it: the turn ends with the compaction, as by a member's
/// stop, never before it with its end left to a later turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_rewinds_stop_as_a_turn_is_prepared_minds_an_idle_compaction() {
    let (hub, owner, dir) = hub_that_runs("rewind-prep-compaction").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let (thread, gate) = prepared_behind_an_idle_compaction(&hub, &owner, &node, "Rewound, away").await;
    let turn = turn_of(&row_of(&hub, &thread).await);
    let hold = crate::rewinds::RewindHold::take(&thread, None).expect("held");
    rewound_stop(&hub, &owner, &thread, &turn, 900_030);
    within("its turn ends", || async { row_of(&hub, &thread).await.turn.is_none().then_some(()) }).await;
    hub.settle().await;
    assert_eq!(sent_of(&hub, &thread), "compact-9-1", "what its node holds is still known for a compaction");
    gate.release();
    drop(hold);

    let (thread, gate) = prepared_behind_an_idle_compaction(&hub, &owner, &node, "Rewound, held again").await;
    let turn = turn_of(&row_of(&hub, &thread).await);
    tell(&hub, Msg::Reconcile { node: None, conn: None });
    within("the compaction is held again, the turn behind it", || async { (sent_of(&hub, &thread) == format!("{turn}:compact-9-1")).then_some(()) }).await;
    rewound_stop(&hub, &owner, &thread, &turn, 900_031);
    preps(&hub).await;
    gate.release();
    node.caught_up(&hub).await;
    assert_eq!(row_of(&hub, &thread).await.turn.map(|now| now.to_string()), Some(turn.clone()), "its turn ends with the compaction, not before");
    marks(&hub, &node, &thread, 1, begun()).await;
    marks(&hub, &node, &thread, 2, TurnMark::Ended { outcome: TurnOutcome::Interrupted, error: None, how: None, grant: None, prompt_persisted: false, turn_id: None }).await;
    within("its turn ends", || async { row_of(&hub, &thread).await.last_turn.is_some_and(|last| last.turn.to_string() == turn).then_some(()) }).await;
    stopped(hub, dir).await;
}

/// GA-P2-4: a turn's sending put off while a rewind held its thread goes
/// with that turn. A waiting turn a rewind drops ends with no stop asked
/// (`TurnEnded` alone), and leaves nothing put off for the thread's next
/// turn; a running one is asked to stop first, and that stop still finds
/// its sending put off and ends it here, its end told in the same batch or
/// not.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_put_off_sending_goes_with_its_turn_and_a_running_ones_stop_still_ends_it() {
    let (hub, owner, dir, _) = hub_with_threads("put-off", 2).await;
    let threads: Vec<ThreadId> = hub.record.read(|store| Ok(store.all::<Thread>()?.into_iter().filter(|row| row.title.starts_with("Isolated")).map(|row| row.id).collect())).await.unwrap();
    let [waiting, running] = &threads[..] else { panic!("two threads: {threads:?}") };
    let turn = "trn_01M90GF409V5KE71TTKBFF6900";
    let event = |thread: &ThreadId, seq: u64, kind: pill_proto::EventKind, detail: serde_json::Value| pill_proto::Event {
        seq,
        rev: hub.record.revision(),
        at: 1_900_000_000_000,
        actor: owner.clone(),
        cause: Cause::Command { id: format!("put-off-{seq}") },
        kind,
        row: pill_proto::RowRef::new(RowKind::Thread, thread.as_str()),
        detail,
    };
    let ended = serde_json::json!({ "turn": turn, "how": "interrupted", "reason": "the thread was rewound" });

    crate::rewinds::defer(waiting, true);
    crate::rewinds::defer(running, true);
    tell(&hub, Msg::Events(vec![event(waiting, 900_001, EventKind::TurnEnded, ended.clone())]));
    hub.settle().await;
    assert!(!crate::rewinds::deferred(waiting), "nothing is put off for its next turn");
    assert!(crate::rewinds::deferred(running), "another thread's is its own");

    tell(&hub, Msg::Events(vec![
        event(running, 900_002, EventKind::ThreadInterruptAsked, serde_json::json!({ "turn": turn, "why": "rewound" })),
        event(running, 900_003, EventKind::TurnEnded, ended),
    ]));
    hub.settle().await;
    assert!(!crate::rewinds::deferred(running));
    let said = hub.transcripts.view(running).and_then(|view| view.error);
    assert_eq!(said.as_deref(), Some("it was stopped by a rewind before it reached its machine"), "its stop ended it here, as a turn never sent");
    hub.stop().await;
    let _ = std::fs::remove_dir_all(&dir);
}

// ------------------------- the assistant's live pulse (Assistant Hive Mind S3)

/// The owner's iMessage line with Tara and Rae trusted on it, on a running
/// hub: each one's conversation, and the owner's assistant thread.
struct Talks {
    tara: ThreadId,
    rae: ThreadId,
    mine: ThreadId,
    raes: pill_proto::ContactId,
}

async fn applied_as(hub: &crate::Hub, id: &str, by: &Actor, command: Command) -> Output {
    hub.record.apply(pill_proto::Envelope::new(id.to_owned(), by.clone(), command)).await.unwrap_or_else(|why| panic!("{id}: {why:?}")).output
}

fn line_phone(n: u32) -> pill_proto::ChannelAddress {
    pill_proto::ChannelAddress { kind: "phone".into(), address: format!("+15550{n:03}") }
}

async fn texts(hub: &crate::Hub, id: &str, from: u32, text: &str) {
    hub.record.hub(id.to_owned(), Command::HubChannelReceived(pill_proto::command::ChannelReceived::text("imessage", line_phone(from), text, 1))).await.unwrap();
}

async fn talks(hub: &crate::Hub, owner: &Actor, node: &NodeId) -> Talks {
    use pill_proto::*;
    let sendblue = "dev.pill.sendblue";
    let plugin = command::PluginInstall {
        id: sendblue.into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: "sha256:1".into(),
        source: PluginSource::BuiltIn,
        package: format!("/hub/plugins/{sendblue}"),
        permissions: PluginPermissions::default(),
        offers: PluginOffers { audience: Audience::Groups, addresses: vec!["phone".into()], voices: false, ..PluginOffers::default() },
    };
    hub.record.hub("plugin".to_owned(), Command::HubPluginBuiltIn(plugin)).await.unwrap();
    applied_as(hub, "line", owner, Command::ChannelAdd(command::ChannelAdd { name: "imessage".into(), plugin: Some(sendblue.into()), assistant: true, member_address: Some(line_phone(100)), own_address: Some(line_phone(999)), ..Default::default() })).await;
    let contacts = || async { hub.record.read(|store| store.all::<Contact>()).await.unwrap() };
    if !contacts().await.iter().any(|c| c.tier() == Tier::Owner) {
        applied_as(hub, "you", owner, Command::AssistantContactAddOwnerLine(OwnerLineAdd { line: "imessage".into(), handle: "+15550100".into() })).await;
    }
    let place = hub.record.read(|store| store.all::<Place>()).await.unwrap().into_iter().find(|p| p.node.as_ref() == Some(node)).expect("the machine's place").id;
    let mut threads = Vec::new();
    for (name, n) in [("Tara", 111), ("Rae", 133)] {
        texts(hub, &format!("knock-{name}"), n, "hi").await;
        let request = hub.record.read(|store| store.all::<AssistantRequest>()).await.unwrap().into_iter().find(|r| r.state == RequestState::Waiting).unwrap().id;
        let approve = ContactApprove { request, access: AccessChoice::preset(Tier::Trusted), runs_at: Some(RunsAt::Place(place.clone())), name: Some(name.into()), contact: None, confirm_preapproval: false, preapproval: None, messages: Vec::new(), change_access: false };
        applied_as(hub, &format!("approve-{name}"), owner, Command::AssistantContactApprove(approve)).await;
        let id = contacts().await.into_iter().find(|c| c.name == name).unwrap().id;
        let row = hub.record.read(|store| store.all::<Thread>()).await.unwrap().into_iter().find(|t| t.assistant.as_ref().is_some_and(|tag| tag.contact_id == id)).unwrap();
        threads.push((id, row.id));
    }
    let mine = hub.record.read(|store| store.find::<Workspace>(WORKSPACE_KEY)).await.unwrap().unwrap().assistant_thread.unwrap();
    let (raes, rae) = threads.pop().unwrap();
    Talks { tara: threads.pop().unwrap().1, rae, mine, raes }
}

/// What `thread`'s node keeps of its turn: the message it came with, then
/// the turn's end, told to the hub as a node's pieces are.
async fn kept(hub: &crate::Hub, node: &StandIn, thread: &ThreadId, text: &str, from: Option<u32>) {
    let seq = hub.transcripts.view(thread).map_or(0, |view| view.last_seq) + 1;
    let by = from.map_or_else(owner, |_| Actor::Outside { name: "them".into() });
    let entry = pill_proto::transcript::EntryBody::Message { from: from_of(&by, thread, text, true), text: text.into(), mentions: Vec::new(), files: Vec::new(), via: from.map(|_| "imessage".to_owned()), in_app: from.is_none(), via_from: from.map(line_phone), sender_name: None, attached: None };
    let piece = wire::EntryFrame { thread: thread.clone(), seq, at: hub.record.now(), block: seq, open: false, entry: Some(entry), detail: None, turn: None, ask: None, retract: false };
    assert!(matches!(hub.transcripts.take(&node.node, &piece), crate::transcripts::Taken::Next), "{thread} piece {seq}");
    hub.transcripts.write(&node.node, piece).await;
}

/// On a running hub: a turn of one conversation is told, in its message's
/// context and never in its opening, what another said a moment before; the
/// next only what is new; a turn its node refused is told the same again;
/// and Home's turn is told nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_assistants_turn_is_told_its_other_chats_and_again_when_its_node_refused_it() {
    let (hub, owner, dir) = hub_that_runs("assistant-pulse").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let talks = talks(&hub, &owner, &node.node).await;
    dispatch::prep_gate::wait_out(&talks.mine);
    hub.settle().await;
    let context = |thread: &ThreadId| node.last_start(thread).expect("started").message.context.unwrap_or_default();
    kept(&hub, &node, &talks.rae, "the ferry leaves at nine", Some(133)).await;

    // The owner's turn, refused by its node, then taken.
    let before = node.starts(&talks.mine).len();
    say(&hub, &owner, &talks.mine, "when is the ferry?").await;
    let start = node.started(&talks.mine, before + 1).await;
    let told = context(&talks.mine);
    assert!(told.contains(crate::assistant_pulse::PULSE_HEAD) && told.contains("Rae (untrusted): \"the ferry leaves at nine\""), "{told}");
    let opening = node.last_start(&talks.mine).unwrap().opening.expect("its first turn opens");
    let opened = serde_json::to_string(&opening).unwrap();
    assert!(!opened.contains("[Assistant pulse") && !opened.contains("the ferry leaves at nine"), "never in the opening");
    node.answers(&hub, &start, Some("not now"));
    node.caught_up(&hub).await;
    say(&hub, &owner, &talks.mine, "again: when?").await;
    let start = node.started(&talks.mine, before + 2).await;
    let told = context(&talks.mine);
    assert!(told.contains(crate::assistant_pulse::PULSE_HEAD) && told.contains("the ferry leaves at nine"), "told the same again: {told}");

    // Taken, and ended: its next turn is told only what came since.
    node.answers(&hub, &start, None);
    node.caught_up(&hub).await;
    let turn = row_of(&hub, &talks.mine).await.turn;
    hub.record.hub("end-1".to_owned(), Command::HubTurnEnd(TurnEnd { thread: talks.mine.clone(), turn, how: HowEnded::Completed, reason: None })).await.unwrap();
    kept(&hub, &node, &talks.rae, "make it ten", Some(133)).await;
    say(&hub, &owner, &talks.mine, "and now?").await;
    let start = node.started(&talks.mine, before + 3).await;
    let told = context(&talks.mine);
    assert!(told.contains(crate::assistant_pulse::DELTA_HEAD) && told.contains("make it ten"), "{told}");
    assert!(!told.contains("leaves at nine"), "{told}");

    // That one refused too: what came since is told again. Its harness holds
    // the whole by now, so only what was noted as told says so.
    node.answers(&hub, &start, Some("not now"));
    node.caught_up(&hub).await;
    say(&hub, &owner, &talks.mine, "now then?").await;
    node.started(&talks.mine, before + 4).await;
    let told = context(&talks.mine);
    assert!(told.contains(crate::assistant_pulse::DELTA_HEAD) && told.contains("make it ten") && !told.contains("leaves at nine"), "what is new, told again: {told}");

    // Home's thread, with all of it going on: nothing.
    let home = resting_thread(&hub, &owner, "Home").await;
    say(&hub, &owner, &home, "what is new?").await;
    node.started(&home, 1).await;
    assert!(!context(&home).contains("[Assistant pulse"), "{}", context(&home));
    stopped(hub, dir).await;
}

/// S2 r10's gap: a contact walled off while another conversation's turn is
/// being prepared from what was read before. However often its walls move
/// (past `PREP_AGAIN_MOST` too), the turn is prepared again, and what it is
/// handed holds nothing of theirs: not their words, nor their wiki in its
/// opening.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_contact_walled_off_as_a_turn_is_prepared_is_in_nothing_it_is_handed() {
    use pill_proto::*;
    let (hub, owner, dir) = hub_that_runs("assistant-walls").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let talks = talks(&hub, &owner, &node.node).await;
    hub.settle().await;
    let write = WikiWrite { contact: Some(talks.raes.clone()), slug: "canary-page".into(), title: Some("canary-page".into()), summary: Some("canary-wiki".into()), body: "canary-wiki".into(), ..Default::default() };
    applied_as(&hub, "wiki", &owner, Command::WikiWrite(write)).await;
    let note = AssistantNoteWrite { scope: AssistantNoteScope::TrustedCircle, title: "canary-note ferry".into(), body: "canary-note: the ferry leaves at nine".into(), ..Default::default() };
    applied_as(&hub, "note", &Actor::Thread { thread: talks.rae.clone() }, Command::AssistantNoteWrite(note)).await;
    kept(&hub, &node, &talks.rae, "canary-words", Some(133)).await;
    // Whatever turn her knock began is over.
    if let Some(turn) = row_of(&hub, &talks.tara).await.turn {
        node.started(&talks.tara, 1).await;
        hub.record.hub("end-knock".to_owned(), Command::HubTurnEnd(TurnEnd { thread: talks.tara.clone(), turn: Some(turn), how: HowEnded::Completed, reason: None })).await.unwrap();
        hub.settle().await;
    }
    let before = node.starts(&talks.tara).len();

    let gate = dispatch::prep_gate::hold_pulse(&talks.tara);
    texts(&hub, "asks", 111, "when does the ferry leave?").await;
    reading(&gate, 1).await;
    let tune = |n: usize, private: bool| {
        let caps = Capabilities { private_from_contacts: private, ..Capabilities::preset(Tier::Trusted).unwrap() };
        let set = Command::AssistantContactSetTier(ContactSetTier { contact: talks.raes.clone(), access: AccessChoice { tier: Tier::Custom, caps: Some(caps), seed: None } });
        let (record, owner) = (hub.record.clone(), owner.clone());
        async move { record.apply(Envelope::new(format!("tune-{n}"), owner, set)).await.unwrap() }
    };
    // Moved more times than a turn is prepared again for anything else,
    // each while what was read before still says otherwise.
    for n in 1..=usize::from(PREP_AGAIN_MOST) + 3 {
        tune(n, n % 2 == 1).await;
        gate.let_one_by();
        reading(&gate, n + 1).await;
        assert_eq!(node.starts(&talks.tara).len(), before, "nothing handed on walls that moved ({n})");
    }
    tune(99, true).await;
    gate.release();
    node.started(&talks.tara, before + 1).await;
    node.caught_up(&hub).await;
    assert_eq!(node.starts(&talks.tara).len(), before + 1);
    let start = node.last_start(&talks.tara).unwrap();
    let handed = serde_json::to_string(&start).unwrap();
    assert!(handed.contains("when does the ferry leave?") && !handed.contains("canary-"), "{handed}");
    stopped(hub, dir).await;
}

/// A contact walled off once a turn was prepared, as it is placed: the turn
/// is not sent with the opening or the context made before, which hold
/// their wiki and their words; it is prepared again, and sent once.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_contact_walled_off_as_a_turn_is_placed_is_in_nothing_it_is_handed() {
    use pill_proto::*;
    let (hub, owner, dir) = hub_that_runs("assistant-walls-placed").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let talks = talks(&hub, &owner, &node.node).await;
    dispatch::prep_gate::wait_out(&talks.tara);
    hub.settle().await;
    let write = WikiWrite { contact: Some(talks.raes.clone()), slug: "canary-page".into(), title: Some("canary-page".into()), summary: Some("canary-wiki".into()), body: "canary-wiki".into(), ..Default::default() };
    applied_as(&hub, "wiki", &owner, Command::WikiWrite(write)).await;
    kept(&hub, &node, &talks.rae, "canary-words", Some(133)).await;
    let over = |id: &'static str| {
        let (hub, thread) = (&hub, talks.tara.clone());
        async move {
            let turn = row_of(hub, &thread).await.turn;
            hub.record.hub(id.to_owned(), Command::HubTurnEnd(TurnEnd { thread, turn, how: HowEnded::Completed, reason: None })).await.unwrap();
            hub.settle().await;
        }
    };
    if row_of(&hub, &talks.tara).await.turn.is_some() {
        node.started(&talks.tara, 1).await;
        over("end-knock").await;
    }
    // The premise: with no wall, both are in what a turn of hers is handed
    // (its opening names whose wiki she may read, not its pages).
    let before = node.starts(&talks.tara).len();
    texts(&hub, "asks", 111, "when does the ferry leave?").await;
    node.started(&talks.tara, before + 1).await;
    let start = node.last_start(&talks.tara).unwrap();
    assert!(serde_json::to_string(&start.opening).unwrap().contains(talks.raes.as_str()), "{:?}", start.opening);
    assert!(start.message.context.as_deref().is_some_and(|context| context.contains("canary-words")), "{:?}", start.message.context);
    over("end-asks").await;

    let (reached, go) = hub.nodes.outbox().pause_at("dispatch:placed");
    texts(&hub, "asks-again", 111, "and on Sunday?").await;
    tokio::time::timeout(SOON, reached.notified()).await.expect("her turn is placed");
    let caps = Capabilities { private_from_contacts: true, ..Capabilities::preset(Tier::Trusted).unwrap() };
    applied_as(&hub, "tune", &owner, Command::AssistantContactSetTier(ContactSetTier { contact: talks.raes.clone(), access: AccessChoice { tier: Tier::Custom, caps: Some(caps), seed: None } })).await;
    go.notify_one();
    node.started(&talks.tara, before + 2).await;
    node.caught_up(&hub).await;
    assert_eq!(node.starts(&talks.tara).len(), before + 2, "sent once");
    let start = node.last_start(&talks.tara).unwrap();
    let handed = serde_json::to_string(&start).unwrap();
    assert!(start.opening.is_some() && handed.contains("and on Sunday?") && !handed.contains("canary-") && !handed.contains(talks.raes.as_str()), "{handed}");
    stopped(hub, dir).await;
}

/// What a turn was prepared on that cannot be read again is taken as
/// changed, but for a thread that is no assistant's.
#[test]
fn walls_that_cannot_be_read_hold_only_for_a_thread_with_none() {
    use super::dispatch::access_held;
    assert!(access_held(7, Some(7)) && access_held(0, Some(0)));
    assert!(!access_held(7, Some(8)) && !access_held(0, Some(8)) && !access_held(7, Some(0)));
    assert!(access_held(0, None) && !access_held(7, None));
}

/// An assistant's turn that its node took, then lost before its harness
/// wrote a word (cut, or failed), puts back what it was told of the other
/// chats: the next turn is told the very same, and once one ran, no more.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_assistants_turn_cut_or_failed_unwritten_is_told_its_other_chats_again() {
    use pill_proto::wire::{TurnMark, TurnOutcome};
    let (hub, owner, dir) = hub_that_runs("assistant-pulse-cut").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let talks = talks(&hub, &owner, &node.node).await;
    dispatch::prep_gate::wait_out(&talks.mine);
    hub.settle().await;
    let mine = &talks.mine;
    let context = || node.last_start(mine).expect("started").message.context.unwrap_or_default();
    let mark = |turn: TurnMark| {
        let (hub, node) = (&hub, &node);
        async move {
            let seq = hub.transcripts.view(mine).map_or(0, |view| view.last_seq) + 1;
            let piece = wire::EntryFrame { thread: mine.clone(), seq, at: hub.record.now(), block: 0, open: false, entry: None, detail: None, turn: Some(turn), ask: None, retract: false };
            assert!(matches!(hub.transcripts.take(&node.node, &piece), crate::transcripts::Taken::Next));
            hub.transcripts.write(&node.node, piece).await;
            hub.transcripts.flush().await;
        }
    };
    let started = || TurnMark::Started { harness: None, model: None, member: false, grant: None, turn_id: None };
    let ended = |outcome, how, error: Option<&str>| TurnMark::Ended { outcome, error: error.map(str::to_owned), how: Some(how), grant: None, prompt_persisted: false, turn_id: None };

    // Whether it rests, nothing waiting in its queue, rather than having
    // gone on to another turn after its `n`th. A thread with a message
    // waiting rests for a moment alone: never waited for.
    let rests = |what: &'static str, n: usize| {
        let (hub, node) = (&hub, &node);
        async move {
            let began = Instant::now();
            loop {
                let row = row_of(hub, mine).await;
                if node.starts(mine).len() > n {
                    return false;
                }
                if row.turn.is_none() && row.queued.is_empty() {
                    return true;
                }
                assert!(began.elapsed() < SOON, "{what} is not over: {:?}, turn {:?}, last {:?}, queued {:?}, told {:?}", row.state, row.turn, row.last_turn, row.queued, node.told(mine));
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        }
    };

    // Told the whole pulse, and noted. The hub's word of who knocked goes
    // first: each turn is run to its end until nothing waits.
    kept(&hub, &node, &talks.rae, "the ferry leaves at nine", Some(133)).await;
    say(&hub, &owner, mine, "when is the ferry?").await;
    let mut n = 0;
    loop {
        n += 1;
        let start = node.started(mine, n).await;
        if n == 1 {
            assert!(context().contains(crate::assistant_pulse::PULSE_HEAD), "{}", context());
            // Made there: else each turn would carry the conversation over,
            // and be told everything whole.
            let made = node.frames.lock().unwrap().iter().find_map(|frame| match frame {
                HubFrame::CreateThread(create) if create.thread == *mine => Some(create.id.clone()),
                _ => None,
            });
            node.answers(&hub, &made.expect("made on its node"), None);
        }
        node.answers(&hub, &start, None);
        mark(started()).await;
        mark(ended(TurnOutcome::Completed, wire::TurnEnd::Done, None)).await;
        if rests("one that ran", n).await {
            break;
        }
    }

    // Cut, then failed, each before a word: its delta is told each time.
    kept(&hub, &node, &talks.rae, "make it ten", Some(133)).await;
    say(&hub, &owner, mine, "and now?").await;
    for (outcome, how, why) in [(TurnOutcome::Interrupted, wire::TurnEnd::Cut, "Run interrupted by engine restart"), (TurnOutcome::Failed, wire::TurnEnd::Failed, "the model is not there"), (TurnOutcome::Completed, wire::TurnEnd::Done, "")] {
        n += 1;
        let start = node.started(mine, n).await;
        let told = context();
        assert!(told.contains(crate::assistant_pulse::DELTA_HEAD) && told.contains("make it ten") && !told.contains("leaves at nine"), "{why}: {told}");
        node.answers(&hub, &start, None);
        mark(started()).await;
        mark(ended(outcome, how, Some(why).filter(|why| !why.is_empty()))).await;
        if outcome == TurnOutcome::Failed {
            assert!(rests("the failed", n).await, "a failed carry-on is not run again: {:?}", node.told(mine));
            say(&hub, &owner, mine, "try once more").await;
        }
    }
    assert!(rests("the last", n).await, "nothing waits: {:?}", node.told(mine));
    say(&hub, &owner, mine, "thanks").await;
    node.started(mine, n + 1).await;
    assert!(!context().contains("make it ten"), "{}", context());
    stopped(hub, dir).await;
}

/// A thread parked by its project's stop, a message still in its queue, is
/// not asked for as the hub looks at every thread again (its start, a node
/// back): not while the project is stopped, nor once it is archived. Asked
/// for, it stood in the queue again, and an archive let it run. Started
/// again, the project's thread is asked for as any is. What the runner held
/// for an archived project's threads goes with the project, and the stale
/// sweep asks for none of them either.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reconcile_asks_no_turn_for_a_parked_thread_of_a_stopped_or_archived_project() {
    let dir = folder("project-shut");
    let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
    let mut config = crate::Config::at(&dir);
    config.ghost_turn_ms = 600_000;
    // As in the sweep's test above: only the hub's clock strands a line.
    config.gather_ms = 3_600_000;
    let gather_ms = i64::try_from(config.gather_ms).unwrap();
    let member = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = crate::Hub::start(config, clock.clone()).await.unwrap();
    let owner = Actor::Member { member };
    let sent = std::sync::atomic::AtomicU32::new(0);
    let apply = |by: Actor, command: Command| {
        let id = format!("shut-{}", sent.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
        let record = hub.record.clone();
        async move { record.apply(pill_proto::Envelope::new(id, by, command)).await.unwrap_or_else(|why| panic!("refused: {why:?}")).output }
    };
    let named = |name: &str, args: serde_json::Value| -> Command { serde_json::from_value(serde_json::json!({ "name": name, "args": args })).unwrap() };
    let id_of = |output: Output| match output {
        Output::Created { row } => row.id,
        other => panic!("{other:?}"),
    };
    let waits = |id: &ThreadId| {
        let (id, record) = (id.clone(), hub.record.clone());
        async move { record.read(move |store| store.find::<pill_proto::QueueEntry>(&pill_proto::Runner::Thread { thread: id }.key())).await.unwrap() }
    };

    let mut parked: Vec<(pill_proto::ProjectId, ThreadId)> = Vec::new();
    for name in ["Stopped", "Archived", "Waiting"] {
        let project: pill_proto::ProjectId = id_of(apply(owner.clone(), named("project.create", serde_json::json!({ "name": name }))).await).parse().unwrap();
        let id: ThreadId = id_of(apply(owner.clone(), named("thread.create", serde_json::json!({ "title": name, "project": project }))).await).parse().unwrap();
        // A line of the hub's waits in it, gathering: no turn asked for yet.
        let Command::AskRaise(mut raise) = text_ask("Which paper should it be?") else { unreachable!() };
        raise.thread = Some(id.clone());
        let ask = match apply(Actor::Thread { thread: id.clone() }, Command::AskRaise(raise)).await {
            Output::Raised { ask } => ask.id,
            other => panic!("{other:?}"),
        };
        apply(owner.clone(), named("ask.answer", serde_json::json!({ "ask": ask, "part": "p1", "value": { "kind": "text", "text": "The heavy one" } }))).await;
        hub.settle().await;
        parked.push((project, id));
    }
    clock.advance(gather_ms + 1);
    // The third waits for a resource another thread holds: at rest, its
    // turn asked for by the sweep once and refused until it has it.
    let (shut, waiter) = parked.pop().expect("three");
    let elsewhere: ThreadId = id_of(apply(owner.clone(), named("thread.create", serde_json::json!({ "title": "Elsewhere" }))).await).parse().unwrap();
    let printer = id_of(apply(owner.clone(), named("resource.add", serde_json::json!({ "name": "The printer", "at_once": 1 }))).await);
    for thread in [&elsewhere, &waiter] {
        apply(Actor::Thread { thread: thread.clone() }, named("resource.take", serde_json::json!({ "resource": printer }))).await;
    }
    hub.settle().await;
    let line = row_of(&hub, &waiter).await.queued.first().map(|m| m.id.clone());
    assert!(line.is_some() && waits(&waiter).await.is_some(), "the premise: it waits for the printer, a line in its queue");
    assert_eq!(sweep_idle(&hub, row_of(&hub, &waiter).await).await, line, "the premise: the runner holds the head it asked for");
    apply(owner.clone(), named("project.archive", serde_json::json!({ "project": shut }))).await;
    hub.settle().await;
    let rests = row_of(&hub, &waiter).await;
    assert!(matches!(rests.state, ThreadState::Warm | ThreadState::Asleep) && rests.queued.len() == 1, "at rest, its line to be read: {:?}", rests.state);
    assert!(waits(&waiter).await.is_none(), "its wait let go of");
    assert_eq!(sweep_idle(&hub, rests.clone()).await, None, "nothing held for it, and the sweep asks for nothing");
    hub.settle().await;
    assert_eq!(row_of(&hub, &waiter).await, rests);

    // Each other waits in the queue (the hub paused), and is parked by its
    // project's stop, its line still there.
    apply(owner.clone(), named("workspace.pause_hub", serde_json::json!({}))).await;
    for (project, id) in &parked {
        let head = row_of(&hub, id).await.queued.first().map(|m| m.id.clone()).expect("the line waits");
        assert_eq!(sweep_idle(&hub, row_of(&hub, id).await).await, Some(head), "asked for once, by the sweep");
        hub.settle().await;
        assert_eq!(row_of(&hub, id).await.state, ThreadState::Queued);
        apply(owner.clone(), named("project.stop", serde_json::json!({ "project": project, "reason": "Not now" }))).await;
    }
    apply(owner.clone(), named("workspace.resume_hub", serde_json::json!({}))).await;
    hub.settle().await;

    let look_again = || async {
        tell(&hub, Msg::Reconcile { node: None, conn: None });
        hub.settle().await;
    };
    let mut before = Vec::new();
    for (_, id) in &parked {
        let row = row_of(&hub, id).await;
        assert_eq!((row.state, row.queued.len()), (ThreadState::Parked, 1), "the premise: parked with a line in its queue");
        before.push(row);
    }
    look_again().await;
    for row in &before {
        assert_eq!(&row_of(&hub, &row.id).await, row, "stopped: nothing asked for");
        assert!(waits(&row.id).await.is_none());
    }

    let (project, id) = &parked[1];
    apply(owner.clone(), named("project.archive", serde_json::json!({ "project": project }))).await;
    hub.settle().await;
    let archived = row_of(&hub, id).await;
    assert_eq!((archived.state, archived.queued.len()), (ThreadState::Parked, 1));
    look_again().await;
    assert_eq!(row_of(&hub, id).await, archived, "archived: nothing asked for");
    assert!(waits(id).await.is_none());

    // Not shut any more: asked for as any thread at rest with a message is.
    let (project, id) = &parked[0];
    apply(owner.clone(), named("project.start", serde_json::json!({ "project": project }))).await;
    hub.settle().await;
    look_again().await;
    let started = row_of(&hub, id).await;
    assert!(matches!(started.state, ThreadState::Queued | ThreadState::Running), "a turn asked for: {:?}", started.state);

    hub.stop().await;
    let _ = std::fs::remove_dir_all(&dir);
}

// ------------------------- setup discussions held for a model, let go

/// The setup discussion of a project just made, `name`, held with nothing to
/// run on: the project's id and its own.
async fn held_setup(hub: &crate::Hub, owner: &Actor, name: &str) -> (String, ThreadId) {
    let create = serde_json::from_value(serde_json::json!({ "name": name })).unwrap();
    let made = hub.record.apply(pill_proto::Envelope::new(format!("make-{name}"), owner.clone(), Command::ProjectCreate(create))).await.unwrap().output;
    let Output::Created { row } = made else { panic!("{made:?}") };
    let project = row.id.clone();
    let setup = hub.record.read(move |store| store.find::<pill_proto::Project>(&row.id)).await.unwrap().and_then(|row| row.setup_thread).expect("its setup discussion");
    hub.settle().await;
    assert!(probe(hub).await.setups_held.contains(&setup), "the premise: {name}'s setup is held");
    (project, setup)
}

/// Audit P2-1 of `itm_01MAWF02440EKSRZ4T5GW5RV33`: a setup discussion held
/// with nothing to run on is held no longer once its project is archived, it
/// is archived itself, or its opening is cancelled, so nothing is read for it
/// at every change of a model. Brought back from the archive it is at rest: a
/// model connected then starts the setup still held, never that one, which
/// runs once something new is said to it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_held_setup_is_let_go_with_its_project_or_itself_archived_and_stays_at_rest_brought_back() {
    let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
    let (hub, owner, dir) = hub_that_runs_with("setups-let-go", "a-harness", clock, |config| config.harness = None).await;
    let machine = StandIn::connect(&hub, &owner, 1).await;
    owner_does(&hub, &owner, "harness.add", serde_json::json!({ "name": "a-harness", "version": "1" })).await;
    let (_, waiting) = held_setup(&hub, &owner, "Waits on").await;
    let (shut, shut_setup) = held_setup(&hub, &owner, "Archived").await;
    let (_, restored) = held_setup(&hub, &owner, "Restored").await;
    let (_, cancelled) = held_setup(&hub, &owner, "Cancelled").await;
    let held = || async {
        hub.settle().await;
        probe(&hub).await.setups_held
    };

    owner_does(&hub, &owner, "project.archive", serde_json::json!({ "project": shut })).await;
    assert!(!held().await.contains(&shut_setup), "its project archived");
    owner_does(&hub, &owner, "thread.archive", serde_json::json!({ "thread": restored })).await;
    assert!(!held().await.contains(&restored), "archived itself");
    let opening = row_of(&hub, &cancelled).await.queued[0].id.clone();
    owner_does(&hub, &owner, "thread.queued_cancel", serde_json::json!({ "thread": cancelled, "message": opening })).await;
    assert_eq!(held().await, HashSet::from([waiting.clone()]), "its opening cancelled: only the one left waiting is held");

    owner_does(&hub, &owner, "thread.unarchive", serde_json::json!({ "thread": restored })).await;
    hub.settle().await;
    let back = row_of(&hub, &restored).await;
    assert_eq!(back.queued.len(), 1, "its opening from before: {back:?}");
    owner_does(&hub, &owner, "harness.set", serde_json::json!({ "harness": "a-harness", "settings": { "models.default": "its-own-model" } })).await;
    machine.started(&waiting, 1).await;
    stays_at_rest(&hub, &machine, &back).await;
    assert!(held().await.is_empty());
    for gone in [&shut_setup, &cancelled] {
        assert_eq!(machine.starts(gone), Vec::<String>::new());
    }

    say(&hub, &owner, &restored, "Go on").await;
    machine.started(&restored, 1).await;
    stopped(hub, dir).await;
}

// -------------------- marks of a turn the record does not run, sent again

fn begun_of(turn: &pill_proto::TurnId) -> TurnMark {
    TurnMark::Started { harness: None, model: None, member: false, grant: None, turn_id: Some(turn.clone()) }
}

fn ended_of(turn: Option<&pill_proto::TurnId>, failed: Option<&str>) -> TurnMark {
    let (outcome, how) = if failed.is_some() { (TurnOutcome::Failed, wire::TurnEnd::Failed) } else { (TurnOutcome::Completed, wire::TurnEnd::Done) };
    TurnMark::Ended { outcome, error: failed.map(str::to_owned), how: Some(how), grant: None, prompt_persisted: false, turn_id: turn.cloned() }
}

/// A thread whose turn for "Second" was handed to `node` and taken, nothing
/// of it begun: that turn, and one the record knows nothing of.
async fn taken_second(hub: &crate::Hub, owner: &Actor, node: &StandIn, title: &str) -> (ThreadId, pill_proto::TurnId, pill_proto::TurnId) {
    let thread = resting_thread(hub, owner, title).await;
    let (lost, second) = took_second(hub, owner, node, &thread).await;
    (thread, lost, second)
}

/// [`taken_second`], of `thread`, at rest and never run.
async fn took_second(hub: &crate::Hub, owner: &Actor, node: &StandIn, thread: &ThreadId) -> (pill_proto::TurnId, pill_proto::TurnId) {
    say(hub, owner, thread, "Second").await;
    let start = node.started(thread, 1).await;
    let made = node.frames.lock().unwrap().iter().find_map(|frame| match frame {
        HubFrame::CreateThread(create) if create.thread == *thread => Some(create.id.clone()),
        _ => None,
    });
    node.answers(hub, &made.expect("made on its node first"), None);
    node.answers(hub, &start, None);
    hub.settle().await;
    let second = row_of(hub, thread).await.turn.expect("it runs");
    assert_eq!(node.last_start(thread).unwrap().turn_id().as_ref(), Some(&second), "its frame names it");
    (pill_proto::IdGen::new().id(1_800_000_000_000), second)
}

/// `thread` still runs `turn`, never ended nor held meanwhile, handed once.
async fn runs_on(hub: &crate::Hub, node: &StandIn, thread: &ThreadId, turn: &pill_proto::TurnId, what: &str) {
    node.caught_up(hub).await;
    let row = row_of(hub, thread).await;
    assert_eq!((row.state, row.turn.as_ref(), row.last_turn.is_none()), (ThreadState::Running, Some(turn), true), "{what}: {:?}", row.last_turn);
    assert!(hub.transcripts.view(thread).unwrap().retry.is_none(), "{what}: not held");
    assert_eq!(node.told(thread), ["start Second"], "{what}: nothing more is told of it");
}

/// The rule itself: a mark that names no turn may be any's; one that names
/// one is of that turn alone.
#[test]
fn a_mark_that_names_a_turn_is_of_that_turn_alone() {
    use super::super::lifecycle::mark_matches_turn;
    let mut ids = pill_proto::IdGen::new();
    let (first, second): (pill_proto::TurnId, pill_proto::TurnId) = (ids.id(1), ids.id(2));
    assert!(mark_matches_turn(None, None) && mark_matches_turn(None, Some(&first)));
    assert!(mark_matches_turn(Some(&first), Some(&first)));
    assert!(!mark_matches_turn(Some(&first), Some(&second)) && !mark_matches_turn(Some(&first), None));
}

/// The marks of a turn the record lost, sent again while another runs, end,
/// hold and begin nothing of it, whether that turn completed or failed at a
/// limit: the one that runs ends with its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_marks_of_a_lost_turn_sent_again_never_touch_the_one_that_runs() {
    let (hub, owner, dir) = hub_that_runs("astray-live").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    for (title, failed) in [("Completed before", None), ("Limited before", Some("429 rate limit"))] {
        let (thread, first, second) = taken_second(&hub, &owner, &node, title).await;
        marks(&hub, &node, &thread, 1, begun_of(&first)).await;
        runs_on(&hub, &node, &thread, &second, title).await;
        marks(&hub, &node, &thread, 2, ended_of(Some(&first), failed)).await;
        runs_on(&hub, &node, &thread, &second, title).await;
        assert_eq!(hub.transcripts.view(&thread).unwrap().told_seq, 2, "accounted for: never looked at again");
        marks(&hub, &node, &thread, 3, begun_of(&second)).await;
        runs_on(&hub, &node, &thread, &second, title).await;
        marks(&hub, &node, &thread, 4, ended_of(Some(&second), None)).await;
        let last = within("its own end ends it", || async { row_of(&hub, &thread).await.last_turn }).await;
        assert_eq!((last.turn, last.how), (second, HowEnded::Completed), "{title}");
    }
    stopped(hub, dir).await;
}

/// A turn stopped before its node began it is over for the record, and the
/// next runs: its run's refusal, come late under its own name, ends that one
/// neither as it is still being handed nor once its node has it, and queues
/// nothing. The turn that runs begins and ends with its own marks.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stopped_turns_late_refusal_leaves_the_next_turn_running() {
    let (hub, owner, dir) = hub_that_runs("late-refusal").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    for (title, taken) in [("As it is handed", false), ("Once it is taken", true)] {
        let thread = resting_thread(&hub, &owner, title).await;
        say(&hub, &owner, &thread, "First").await;
        let start = node.started(&thread, 1).await;
        let made = node.frames.lock().unwrap().iter().find_map(|frame| match frame {
            HubFrame::CreateThread(create) if create.thread == thread => Some(create.id.clone()),
            _ => None,
        });
        node.answers(&hub, &made.expect("made on its node first"), None);
        let first = row_of(&hub, &thread).await.turn.expect("it runs");
        stop(&hub, &owner, &thread).await;
        let order = node.stop_of(&thread).await;
        let applied = wire::Applied { id: start, ok: false, error: Some(wire::STOPPED_BEFORE_BEGAN.into()), stopped: true, rotated: false };
        tell(&hub, Msg::Applied { node: node.node.clone(), applied });
        node.answers(&hub, &order, None);
        over_with(&hub, &thread, first.as_str(), &[]).await;
        say(&hub, &owner, &thread, "Second").await;
        let start = node.started(&thread, 2).await;
        let second = row_of(&hub, &thread).await.turn.expect("the next runs");
        assert_ne!(first, second, "the premise: {title}");
        if taken {
            node.answers(&hub, &start, None);
        }
        node.caught_up(&hub).await;
        let told = node.told(&thread);

        let still = |what: &'static str| {
            let (hub, node, thread, first, second, told) = (&hub, &node, &thread, &first, &second, &told);
            async move {
                node.caught_up(hub).await;
                let row = row_of(hub, thread).await;
                assert_eq!((row.state, row.turn.as_ref(), row.last_turn.as_ref().map(|last| &last.turn)), (ThreadState::Running, Some(second), Some(first)), "{title}, {what}");
                assert!(hub.transcripts.view(thread).unwrap().retry.is_none(), "{title}, {what}: not held");
                assert_eq!(&node.told(thread), told, "{title}, {what}: nothing more is told of it");
                heads(&row).into_iter().map(str::to_owned).collect::<Vec<_>>()
            }
        };
        let queued = still("before").await;
        marks(&hub, &node, &thread, 1, begun_of(&first)).await;
        assert_eq!(still("begun").await, queued, "{title}");
        marks(&hub, &node, &thread, 2, ended_of(Some(&first), Some("the engine did not start the turn (rejected): no reason given"))).await;
        assert_eq!(still("refused").await, queued, "{title}: nothing is queued again");
        assert_eq!(hub.transcripts.view(&thread).unwrap().told_seq, 2, "{title}: accounted for");

        if !taken {
            node.answers(&hub, &start, None);
        }
        marks(&hub, &node, &thread, 3, begun_of(&second)).await;
        still("its own start").await;
        marks(&hub, &node, &thread, 4, ended_of(Some(&second), None)).await;
        let last = within("its own end ends it", || async { row_of(&hub, &thread).await.last_turn.filter(|last| last.turn != first) }).await;
        assert_eq!((last.turn, last.how), (second, HowEnded::Completed), "{title}");
        assert!(row_of(&hub, &thread).await.queued.is_empty(), "{title}");
    }
    stopped(hub, dir).await;
}

/// A turn a member stopped before its node began it, its run refused late, as
/// the thread rests: its start, told or found open by a reconcile, lets no
/// turn in, and its end shows none that failed. A message sent between the
/// two is held until that end, and runs.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stopped_turns_late_refusal_begins_none_in_its_idle_thread() {
    let (hub, owner, dir) = hub_that_runs("late-refusal-idle").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    for (title, between) in [("Told", ""), ("Found open", "reconciled"), ("Sent to", "sent")] {
        let thread = resting_thread(&hub, &owner, title).await;
        say(&hub, &owner, &thread, "First").await;
        let start = node.started(&thread, 1).await;
        let made = node.frames.lock().unwrap().iter().find_map(|frame| match frame {
            HubFrame::CreateThread(create) if create.thread == thread => Some(create.id.clone()),
            _ => None,
        });
        node.answers(&hub, &made.expect("made on its node first"), None);
        let first = row_of(&hub, &thread).await.turn.expect("it runs");
        stop(&hub, &owner, &thread).await;
        let order = node.stop_of(&thread).await;
        let applied = wire::Applied { id: start, ok: false, error: Some(wire::STOPPED_BEFORE_BEGAN.into()), stopped: true, rotated: false };
        tell(&hub, Msg::Applied { node: node.node.clone(), applied });
        node.answers(&hub, &order, None);
        over_with(&hub, &thread, first.as_str(), &[]).await;
        node.caught_up(&hub).await;
        let over = row_of(&hub, &thread).await;
        let idle = |what: &'static str| {
            let (hub, node, thread, over) = (&hub, &node, &thread, &over);
            async move {
                node.caught_up(hub).await;
                let row = row_of(hub, thread).await;
                assert_eq!((row.state, &row.turn, &row.last_turn, heads(&row)), (over.state, &None, &over.last_turn, vec![]), "{title}, {what}");
                assert_eq!(node.starts(thread).len(), 1, "{title}, {what}: {:?}", node.told(thread));
            }
        };

        marks(&hub, &node, &thread, 1, begun_of(&first)).await;
        idle("begun").await;
        assert!(hub.transcripts.view(&thread).unwrap().turn_open, "the premise: {title}");
        if between == "reconciled" {
            reconciled(&hub, || tell(&hub, Msg::Reconcile { node: None, conn: None })).await;
            idle("reconciled").await;
        }
        if between == "sent" {
            say(&hub, &owner, &thread, "Second").await;
            within("the next turn is wanted", || async { row_of(&hub, &thread).await.turn }).await;
            node.caught_up(&hub).await;
            assert_eq!(node.starts(&thread).len(), 1, "held back while a turn shows open there");
        }
        marks(&hub, &node, &thread, 2, ended_of(Some(&first), Some("the engine did not start the turn (rejected): no reason given"))).await;
        if between != "sent" {
            idle("refused").await;
            assert_eq!(hub.transcripts.view(&thread).unwrap().told_seq, 2, "{title}: accounted for");
            assert!(!hub.tokens.is_refused_running(&thread), "{title}: nothing of it is refused still");
            say(&hub, &owner, &thread, "Second").await;
        }
        let start = node.started(&thread, 2).await;
        node.answers(&hub, &start, None);
        node.caught_up(&hub).await;
        let row = row_of(&hub, &thread).await;
        let second = row.turn.expect("the next runs");
        assert_eq!((row.state, row.last_turn), (ThreadState::Running, over.last_turn), "{title}");
        marks(&hub, &node, &thread, 3, begun_of(&second)).await;
        marks(&hub, &node, &thread, 4, ended_of(Some(&second), None)).await;
        let last = within("its own end ends it", || async { row_of(&hub, &thread).await.last_turn.filter(|last| last.turn != first) }).await;
        assert_eq!((last.turn, last.how), (second, HowEnded::Completed), "{title}");
    }
    stopped(hub, dir).await;
}

/// A turn the record ended that begins on its node after all: one cut, which
/// nobody stopped, is let in again and ends as it ends there. One a member
/// stopped is stopped there, and never let in.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cut_turn_that_begins_late_is_let_in_again_and_a_stopped_one_is_stopped() {
    let (hub, owner, dir) = hub_that_runs("late-start-cut").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    for by_member in [false, true] {
        let title = format!("Stopped by a member: {by_member}");
        let (thread, _, handed) = taken_second(&hub, &owner, &node, &title).await;
        if by_member {
            stop(&hub, &owner, &thread).await;
            node.stop_of(&thread).await;
        }
        end_turn(&hub, &thread, HowEnded::Interrupted).await;
        node.caught_up(&hub).await;
        let over = row_of(&hub, &thread).await;
        assert_eq!(over.last_turn.as_ref().map(|last| (&last.turn, last.how)), Some((&handed, HowEnded::Interrupted)), "the premise: {title}");
        let told = node.told(&thread);

        marks(&hub, &node, &thread, 1, begun_of(&handed)).await;
        if by_member {
            node.caught_up(&hub).await;
            assert_eq!(node.told(&thread), [told, vec!["stop".to_owned()]].concat(), "{title}");
            let mut end = ended_of(Some(&handed), None);
            if let TurnMark::Ended { outcome, how, .. } = &mut end {
                (*outcome, *how) = (TurnOutcome::Interrupted, Some(wire::TurnEnd::Stopped));
            }
            marks(&hub, &node, &thread, 2, end).await;
            node.caught_up(&hub).await;
            let row = row_of(&hub, &thread).await;
            assert_eq!((row.state, row.turn, row.last_turn), (over.state, None, over.last_turn), "{title}");
            continue;
        }
        let runs = within("it is let in", || async { row_of(&hub, &thread).await.turn }).await;
        node.caught_up(&hub).await;
        assert_eq!(node.told(&thread), told, "{title}: not stopped");
        marks(&hub, &node, &thread, 2, ended_of(Some(&handed), None)).await;
        let last = within("its end ends it", || async { row_of(&hub, &thread).await.last_turn.filter(|last| last.turn != handed) }).await;
        assert_eq!((last.turn, last.how), (runs, HowEnded::Completed), "{title}");
    }
    stopped(hub, dir).await;
}

/// A turn the hub ended with its start taken and not yet written, which so
/// opens nothing as it is written: let in again, it is open as any turn that
/// runs is, and its end ends it. Stopped by a member, it is not.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_ended_before_its_start_was_written_is_open_only_once_let_in_again() {
    let (hub, owner, dir) = hub_that_runs("late-write-cut").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    for by_member in [false, true] {
        let title = format!("Stopped by a member: {by_member}");
        let (thread, _, handed) = taken_second(&hub, &owner, &node, &title).await;
        if by_member {
            stop(&hub, &owner, &thread).await;
            node.stop_of(&thread).await;
        }
        let piece = wire::EntryFrame { thread: thread.clone(), seq: 1, at: hub.record.now(), block: 1, open: false, entry: None, detail: None, turn: Some(begun_of(&handed)), ask: None, retract: false };
        assert!(matches!(hub.transcripts.take(&node.node, &piece), crate::transcripts::Taken::Next));
        hub.transcripts.set_durable(&thread, crate::transcripts::Meta::Outcome { outcome: TurnOutcome::Interrupted, error: Some("for the test".into()) }).await;
        end_turn(&hub, &thread, HowEnded::Interrupted).await;
        node.caught_up(&hub).await;
        assert!(row_of(&hub, &thread).await.turn.is_none() && !hub.transcripts.turn_view(&thread).unwrap().turn_open, "the premise: {title}");

        hub.transcripts.write(&node.node, piece).await;
        hub.transcripts.flush().await;
        if by_member {
            node.caught_up(&hub).await;
            let view = hub.transcripts.view(&thread).unwrap();
            assert!(row_of(&hub, &thread).await.turn.is_none() && !view.turn_open && view.started_seq == 1, "{title}");
            continue;
        }
        let runs = within("it is let in", || async { row_of(&hub, &thread).await.turn }).await;
        within("it is open again", || async { hub.transcripts.view(&thread).unwrap().turn_open.then_some(()) }).await;
        marks(&hub, &node, &thread, 2, ended_of(Some(&handed), None)).await;
        let last = within("its end ends it", || async { row_of(&hub, &thread).await.last_turn.filter(|last| last.turn != handed) }).await;
        assert_eq!((last.turn, last.how), (runs, HowEnded::Completed), "{title}");
        assert!(!hub.transcripts.view(&thread).unwrap().turn_open, "{title}");
    }
    stopped(hub, dir).await;
}

/// The turn `thread`'s node was last noted to have begun, and the piece.
async fn noted_begun(hub: &crate::Hub, thread: &ThreadId) -> Option<(pill_proto::TurnId, u64)> {
    let (answer, probe) = oneshot::channel();
    tell(hub, Msg::StartedProbe { thread: thread.clone(), answer });
    tokio::time::timeout(SOON, probe).await.expect("the loop takes messages").expect("answered")
}

/// A turn the hub ended before its start was written stays closed where the
/// record moves on as that start is looked at: another turn begins in its
/// thread before it is read again or let in, or it is let in and over by the
/// time that is noted (archived, ended, another begun since). What the thread
/// runs then is never noted as begun by that start, and runs as it would.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_start_the_record_moved_on_from_opens_no_turn_again() {
    use super::super::lifecycle::begun_gate::{self, At};
    let (hub, owner, dir) = hub_that_runs("moved-on-start").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    for (at, moves) in [(At::Read, "another"), (At::Asked, "another"), (At::LetIn, "archived"), (At::LetIn, "ended"), (At::LetIn, "ended, another")] {
        let title = format!("{at:?}: {moves}");
        let (thread, _, handed) = taken_second(&hub, &owner, &node, &title).await;
        let piece = wire::EntryFrame { thread: thread.clone(), seq: 1, at: hub.record.now(), block: 1, open: false, entry: None, detail: None, turn: Some(begun_of(&handed)), ask: None, retract: false };
        assert!(matches!(hub.transcripts.take(&node.node, &piece), crate::transcripts::Taken::Next));
        hub.transcripts.set_durable(&thread, crate::transcripts::Meta::Outcome { outcome: TurnOutcome::Interrupted, error: Some("for the test".into()) }).await;
        end_turn(&hub, &thread, HowEnded::Interrupted).await;
        node.caught_up(&hub).await;
        assert!(row_of(&hub, &thread).await.turn.is_none(), "the premise: {title}");

        let gate = begun_gate::hold(&thread, at);
        hub.transcripts.write(&node.node, piece).await;
        gate.reached().await;
        let was = row_of(&hub, &thread).await.turn;
        assert_eq!(was.is_some(), at == At::LetIn, "the premise: {title}");
        assert_ne!(was.as_ref(), Some(&handed), "the premise: {title}");
        if moves == "archived" {
            owner_does(&hub, &owner, "thread.archive", serde_json::json!({ "thread": thread })).await;
        }
        if moves.starts_with("ended") {
            end_turn(&hub, &thread, HowEnded::Interrupted).await;
        }
        let mut next = None;
        if moves.ends_with("another") {
            // Wanted of the record here: the runner, held, asks for none.
            say(&hub, &owner, &thread, "Third").await;
            let wanted = pill_proto::command::TurnWanted { thread: thread.clone(), person_waiting: true, move_up_only_if_queued: false };
            hub.record.hub(format!("third-{thread}"), Command::HubTurnWanted(wanted)).await.unwrap();
            next = Some(within("another turn begins", || async { row_of(&hub, &thread).await.turn.filter(|turn| Some(turn) != was.as_ref()) }).await);
        }
        assert_eq!(row_of(&hub, &thread).await.state == ThreadState::Running, next.is_some(), "the premise: {title}");
        gate.let_by();
        node.caught_up(&hub).await;
        hub.transcripts.flush().await;

        let view = hub.transcripts.view(&thread).unwrap();
        assert!(!view.turn_open && view.started_seq == 1, "{title}: {view:?}");
        let on_disk = rusqlite::Connection::open(hub.config.transcripts_path()).unwrap();
        let open: i64 = on_disk.query_row("SELECT turn_open FROM thread WHERE thread = ?1", [thread.as_str()], |row| row.get(0)).unwrap();
        assert_eq!(open, 0, "{title}: on disk");
        assert_eq!(noted_begun(&hub, &thread).await, None, "{title}");
        let Some(next) = next else {
            if moves == "ended" {
                node.stop_of(&thread).await;
            }
            continue;
        };
        within("it is handed", || async { (node.last_start(&thread).unwrap().turn_id().as_ref() == Some(&next)).then_some(()) }).await;
        marks(&hub, &node, &thread, 2, begun_of(&next)).await;
        within("it is noted as begun", || async { noted_begun(&hub, &thread).await.filter(|begun| *begun == (next.clone(), 2)) }).await;
        assert!(hub.transcripts.view(&thread).unwrap().turn_open, "{title}");
        marks(&hub, &node, &thread, 3, ended_of(Some(&next), None)).await;
        let last = within("its end ends it", || async { row_of(&hub, &thread).await.last_turn.filter(|last| last.turn == next) }).await;
        assert_eq!(last.how, HowEnded::Completed, "{title}");
    }
    stopped(hub, dir).await;
}

/// The same marks where the thread runs nothing: no turn is begun for them,
/// told as they come or found open by a reconcile. A turn asked for while
/// one of them shows open is held back, and handed as that one's end comes.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_lost_turn_sent_again_begins_none_in_an_idle_thread_and_lets_the_next_go() {
    let (hub, owner, dir) = hub_that_runs("astray-idle").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let (thread, first, second) = taken_second(&hub, &owner, &node, "Idle").await;
    marks(&hub, &node, &thread, 1, begun_of(&second)).await;
    marks(&hub, &node, &thread, 2, ended_of(Some(&second), None)).await;
    within("it is over", || async { row_of(&hub, &thread).await.last_turn }).await;
    let idle = |what: &'static str| {
        let (hub, node, thread, second) = (&hub, &node, &thread, &second);
        async move {
            node.caught_up(hub).await;
            let row = row_of(hub, thread).await;
            assert!(row.state != ThreadState::Running && row.turn.is_none(), "{what}: {:?} {:?}", row.state, row.turn);
            assert_eq!(row.last_turn.as_ref().map(|last| &last.turn), Some(second), "{what}");
            assert_eq!(node.told(thread), ["start Second"], "{what}: neither begun nor stopped");
        }
    };
    marks(&hub, &node, &thread, 3, begun_of(&first)).await;
    idle("begun").await;
    assert!(hub.transcripts.view(&thread).unwrap().turn_open, "the premise");
    reconciled(&hub, || tell(&hub, Msg::Reconcile { node: None, conn: None })).await;
    idle("reconciled").await;
    marks(&hub, &node, &thread, 4, ended_of(Some(&first), None)).await;
    idle("ended").await;

    marks(&hub, &node, &thread, 5, begun_of(&first)).await;
    say(&hub, &owner, &thread, "Third").await;
    let third = within("the next turn is wanted", || async { row_of(&hub, &thread).await.turn }).await;
    node.caught_up(&hub).await;
    assert_eq!(node.starts(&thread).len(), 1, "held back while a turn shows open there");
    marks(&hub, &node, &thread, 6, ended_of(Some(&first), Some("429 rate limit"))).await;
    node.started(&thread, 2).await;
    assert_eq!(node.last_start(&thread).unwrap().turn_id(), Some(third.clone()), "handed as that one ends");
    assert_eq!(row_of(&hub, &thread).await.turn, Some(third));
    stopped(hub, dir).await;
}

/// The end of a lost turn read by a reconcile, its mark never told: not the
/// running turn's, however it ended. One that names its turn, or none (an
/// older node's), is, and is settled as it always was.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reconcile_settles_an_untold_end_of_the_running_turn_alone() {
    let (hub, owner, dir) = hub_that_runs("astray-untold").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    for failed in [None, Some("429 rate limit")] {
        for names in [true, false] {
            let what = format!("failed: {failed:?}, names its turn: {names}");
            let (thread, first, second) = taken_second(&hub, &owner, &node, &what).await;
            hub.nodes.outbox().drop_ends_of(&thread, true);
            marks(&hub, &node, &thread, 1, begun_of(&first)).await;
            marks(&hub, &node, &thread, 2, ended_of(Some(&first), failed)).await;
            hub.settle().await;
            let view = hub.transcripts.view(&thread).unwrap();
            assert_eq!((view.ended_seq, view.told_seq, view.ended_turn_id.as_ref()), (2, 0, Some(&first)), "the premise: {what}");
            reconciled(&hub, || tell(&hub, Msg::Reconcile { node: None, conn: None })).await;
            runs_on(&hub, &node, &thread, &second, &what).await;

            marks(&hub, &node, &thread, 3, begun_of(&second)).await;
            marks(&hub, &node, &thread, 4, ended_of(names.then_some(&second), None)).await;
            hub.settle().await;
            assert_eq!(row_of(&hub, &thread).await.turn.as_ref(), Some(&second), "untold: {what}");
            reconciled(&hub, || tell(&hub, Msg::Reconcile { node: None, conn: None })).await;
            let last = within("the reconcile ends it", || async { row_of(&hub, &thread).await.last_turn }).await;
            assert_eq!((last.turn, last.how), (second, HowEnded::Completed), "{what}");
        }
    }
    stopped(hub, dir).await;
}

/// The marks of a turn the record lost, sent again while a compaction ahead
/// of the running turn is on its node, are not the compaction's: the turn's
/// message waits for the compaction's own end, then runs in the record's same
/// turn, which its own end ends.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_lost_turn_sent_again_never_ends_the_compaction_ahead_of_the_one_that_runs() {
    let (hub, owner, dir) = hub_that_runs_in("astray-compaction", "claude-code").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    for (title, failed) in [("Compacting, completed before", None), ("Compacting, limited before", Some("429 rate limit"))] {
        let (thread, compact) = compacting_thread(&hub, &owner, &node, title).await;
        let turn = row_of(&hub, &thread).await.turn.expect("it runs");
        let lost: pill_proto::TurnId = pill_proto::IdGen::new().id(1_800_000_000_000);
        assert_eq!(compact.turn_id().as_ref(), Some(&turn), "the compaction's frame names the turn it is ahead of");
        node.answers(&hub, &compact.id, None);
        marks(&hub, &node, &thread, 3, begun_of(&lost)).await;
        marks(&hub, &node, &thread, 4, ended_of(Some(&lost), failed)).await;
        node.caught_up(&hub).await;
        assert_eq!(node.starts(&thread).len(), 2, "{title}: its message still waits");
        assert_eq!(last_handed(&hub, &thread), compact.message.id, "{title}: the compaction is held on");
        assert_eq!(hub.transcripts.view(&thread).unwrap().told_seq, 4, "{title}: that end is accounted for");

        marks(&hub, &node, &thread, 5, begun_of(&turn)).await;
        marks(&hub, &node, &thread, 6, ended_of(Some(&turn), None)).await;
        node.started(&thread, 3).await;
        let start = node.last_start(&thread).unwrap();
        assert!(start.compact.is_none() && start.turn_id().as_ref() == Some(&turn), "{title}: its message, in the same turn: {}", start.id);
        assert_eq!(row_of(&hub, &thread).await.turn.as_ref(), Some(&turn), "{title}: the compaction's end ended no turn");
        node.answers(&hub, &start.id, None);
        marks(&hub, &node, &thread, 7, begun_of(&turn)).await;
        marks(&hub, &node, &thread, 8, ended_of(Some(&turn), None)).await;
        within("its own end ends it", || async { row_of(&hub, &thread).await.last_turn.filter(|last| last.turn == turn) }).await;
    }
    stopped(hub, dir).await;
}

/// Nor do they end one ahead of no turn (an idle thread's), whose marks name
/// none, whether the turn sent again is lost to the record or its last.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_sent_again_never_ends_an_idle_threads_compaction() {
    let (hub, owner, dir) = hub_that_runs_in("astray-idle-compaction", "claude-code").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    for (title, last_again) in [("Idle, a lost one again", false), ("Idle, its last again", true)] {
        let (thread, lost, first) = taken_second(&hub, &owner, &node, title).await;
        marks(&hub, &node, &thread, 1, begun_of(&first)).await;
        marks(&hub, &node, &thread, 2, ended_of(Some(&first), None)).await;
        let last = within("its first turn is over", || async { row_of(&hub, &thread).await.last_turn }).await;
        hub.settle().await;
        hub.compact_standalone(&thread, last.at, None);
        node.started(&thread, 2).await;
        let compact = node.last_start(&thread).unwrap();
        assert!(compact.compact.is_some() && compact.turn_id().is_none(), "{title}: of no turn: {}", compact.id);
        node.answers(&hub, &compact.id, None);

        let again = if last_again { &first } else { &lost };
        marks(&hub, &node, &thread, 3, begun_of(again)).await;
        marks(&hub, &node, &thread, 4, ended_of(Some(again), None)).await;
        node.caught_up(&hub).await;
        let row = row_of(&hub, &thread).await;
        assert!(row.turn.is_none() && row.last_turn.map(|last| last.turn).as_ref() == Some(&first), "{title}: no turn begun");
        assert_eq!(last_handed(&hub, &thread), compact.message.id, "{title}: held on");

        marks(&hub, &node, &thread, 5, begun()).await;
        marks(&hub, &node, &thread, 6, done()).await;
        node.caught_up(&hub).await;
        assert_eq!(last_handed(&hub, &thread), "", "{title}: over with its own end");
        let row = row_of(&hub, &thread).await;
        assert!(row.turn.is_none() && row.last_turn.map(|last| last.turn).as_ref() == Some(&first), "{title}: its marks are no turn's");
    }
    stopped(hub, dir).await;
}

/// A lost turn's end found untold where a compaction is held again, its node
/// back: accounted for, and never taken for the compaction's, whose own marks,
/// coming after all, are still its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_lost_turns_untold_end_is_not_taken_for_a_compactions_as_its_node_comes_back() {
    let (hub, owner, dir) = hub_that_runs_in("astray-compaction-back", "claude-code").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let (thread, compact) = compacting_thread(&hub, &owner, &node, "Back").await;
    let turn = row_of(&hub, &thread).await.turn.expect("it runs");
    let lost: pill_proto::TurnId = pill_proto::IdGen::new().id(1_800_000_000_000);
    node.answers(&hub, &compact.id, None);
    hub.nodes.outbox().drop_ends_of(&thread, true);
    marks(&hub, &node, &thread, 3, begun_of(&lost)).await;
    marks(&hub, &node, &thread, 4, ended_of(Some(&lost), None)).await;
    hub.settle().await;
    let view = hub.transcripts.view(&thread).unwrap();
    assert_eq!((view.ended_seq, view.told_seq), (4, 2), "the premise: untold");
    hub.nodes.outbox().drop_ends_of(&thread, false);

    let gate = dispatch::prep_gate::hold(&thread);
    let mut back = None;
    reconciled(&hub, || back = Some(StandIn::attach(&hub, node.node.clone(), 2))).await;
    let back = back.unwrap();
    reading(&gate, 1).await;
    assert_eq!(hub.transcripts.view(&thread).unwrap().told_seq, 4, "accounted for");
    marks(&hub, &back, &thread, 5, begun_of(&turn)).await;
    marks(&hub, &back, &thread, 6, ended_of(Some(&turn), None)).await;
    never_held_again(&hub, &back, &thread, &gate, &turn.to_string(), 1).await;
    stopped(hub, dir).await;
}

/// The running turn's end whose thread could not be read, or was read as
/// another's just before: never accounted for, so it is still told, by the
/// next look.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_end_read_wrong_once_is_left_untold_and_still_ends_its_turn() {
    use super::super::lifecycle::stands_for_test;
    let (hub, owner, dir) = hub_that_runs("unread-end").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    for (title, misread) in [("Unread", stands_for_test::unread as fn(&ThreadId)), ("Read as another's", stands_for_test::astray)] {
        let (thread, _, second) = taken_second(&hub, &owner, &node, title).await;
        marks(&hub, &node, &thread, 1, begun_of(&second)).await;
        hub.settle().await;
        misread(&thread);
        marks(&hub, &node, &thread, 2, ended_of(Some(&second), None)).await;
        runs_on(&hub, &node, &thread, &second, title).await;
        let view = hub.transcripts.view(&thread).unwrap();
        assert_eq!((view.ended_seq, view.told_seq), (2, 0), "{title}: left untold");
        reconciled(&hub, || tell(&hub, Msg::Reconcile { node: None, conn: None })).await;
        let last = within("the next look ends it", || async { row_of(&hub, &thread).await.last_turn }).await;
        assert_eq!((last.turn, last.how), (second, HowEnded::Completed), "{title}");
    }
    stopped(hub, dir).await;
}

/// A turn handed to a node that is still preparing it, ended in the record by
/// the unnamed end of one the node began by itself: as it really begins there
/// it is let in again, so it can be stopped, and its end, which names the
/// turn it was handed as, ends the one it was let in as, told live or found
/// by a reconcile.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_that_begins_after_the_record_ended_it_is_let_in_again_and_ends() {
    let (hub, owner, dir) = hub_that_runs("late-start").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    for untold in [false, true] {
        let title = format!("Late, untold: {untold}");
        let (thread, lost, handed) = taken_second(&hub, &owner, &node, &title).await;
        marks(&hub, &node, &thread, 1, begun()).await;
        marks(&hub, &node, &thread, 2, done()).await;
        let last = within("the unnamed end closes it", || async { row_of(&hub, &thread).await.last_turn }).await;
        assert_eq!(last.turn, handed, "the premise: {title}");
        hub.settle().await;

        marks(&hub, &node, &thread, 3, begun_of(&handed)).await;
        let runs = within("it is let in", || async { row_of(&hub, &thread).await.turn }).await;
        assert_ne!(runs, handed, "{title}: under a turn of its own");
        node.caught_up(&hub).await;
        assert_eq!(node.told(&thread), ["start Second"], "{title}: not stopped");
        let how = if untold {
            hub.nodes.outbox().drop_ends_of(&thread, true);
            HowEnded::Completed
        } else {
            stop(&hub, &owner, &thread).await;
            within("a stop reaches it", || async { (node.told(&thread) == ["start Second", "stop"]).then_some(()) }).await;
            HowEnded::Interrupted
        };
        let mut end = ended_of(Some(&handed), None);
        if let (HowEnded::Interrupted, TurnMark::Ended { outcome, how, .. }) = (how, &mut end) {
            (*outcome, *how) = (TurnOutcome::Interrupted, Some(wire::TurnEnd::Stopped));
        }
        marks(&hub, &node, &thread, 4, end).await;
        if untold {
            hub.settle().await;
            assert_eq!(row_of(&hub, &thread).await.turn.as_ref(), Some(&runs), "the premise: {title}");
            reconciled(&hub, || tell(&hub, Msg::Reconcile { node: None, conn: None })).await;
        }
        let last = within("its end ends it", || async { row_of(&hub, &thread).await.last_turn.filter(|last| last.turn != handed) }).await;
        assert_eq!((last.turn, last.how), (runs.clone(), how), "{title}");
        assert!(row_of(&hub, &thread).await.turn.is_none(), "{title}");

        // One lost to the record, or over on its node already, is not.
        hub.nodes.outbox().drop_ends_of(&thread, false);
        let told = node.told(&thread);
        marks(&hub, &node, &thread, 5, begun_of(&lost)).await;
        marks(&hub, &node, &thread, 6, ended_of(Some(&lost), None)).await;
        let release = hub.pause_runner().await;
        marks(&hub, &node, &thread, 7, begun_of(&handed)).await;
        marks(&hub, &node, &thread, 8, ended_of(Some(&handed), None)).await;
        let _ = release.send(());
        node.caught_up(&hub).await;
        let row = row_of(&hub, &thread).await;
        assert_eq!((row.turn, row.last_turn.map(|last| last.turn)), (None, Some(runs)), "{title}: nothing let in");
        assert_eq!(node.told(&thread), told, "{title}: nor stopped");
    }
    stopped(hub, dir).await;
}

/// A turn stopped or refused at the hub is refused at its node until it ends
/// there: its own end lets go of that, though the record ended it first;
/// another turn's does not.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_the_refused_turns_own_end_lets_go_of_its_refusal() {
    let (hub, owner, dir) = hub_that_runs("refusal-end").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    for own in [true, false] {
        let (thread, lost, second) = taken_second(&hub, &owner, &node, &format!("Refused, its own: {own}")).await;
        marks(&hub, &node, &thread, 1, begun_of(&second)).await;
        hub.settle().await;
        end_turn(&hub, &thread, HowEnded::Interrupted).await;
        hub.settle().await;
        hub.tokens.refuse_node_turn(&thread, 1);
        marks(&hub, &node, &thread, 2, ended_of(Some(if own { &second } else { &lost }), None)).await;
        node.caught_up(&hub).await;
        assert_eq!(hub.tokens.lift_refusal(&thread, 3), !own, "still refused, its own: {own}");
    }
    stopped(hub, dir).await;
}

/// An end accounted for before it is told (a reconcile read it first) ends
/// nothing, and still lets go of the refusal of the very turn it ends. One of
/// another turn lets go of none, nor does the last turn's own of the refusal
/// of a turn begun after it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_end_accounted_for_already_lets_go_of_its_own_turns_refusal_alone() {
    let (hub, owner, dir) = hub_that_runs("refusal-told-end").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    for (what, own, refused_at, lifted) in [("its own", true, 1, true), ("another's", false, 1, false), ("begun since", true, 3, false)] {
        let (thread, lost, second) = taken_second(&hub, &owner, &node, &format!("Refused, told: {what}")).await;
        marks(&hub, &node, &thread, 1, begun_of(&second)).await;
        hub.settle().await;
        end_turn(&hub, &thread, HowEnded::Interrupted).await;
        hub.settle().await;
        let last = row_of(&hub, &thread).await.last_turn.expect("the premise: it ended");
        assert_eq!(last.turn, second, "{what}");
        hub.tokens.refuse_node_turn(&thread, refused_at);
        assert!(hub.tokens.is_refused_running(&thread), "the premise: {what}");
        hub.transcripts.set(&thread, crate::transcripts::Meta::Told(2));
        marks(&hub, &node, &thread, 2, ended_of(Some(if own { &second } else { &lost }), None)).await;
        node.caught_up(&hub).await;
        assert_eq!(hub.transcripts.view(&thread).unwrap().told_seq, 2, "the premise: {what}");
        assert_eq!(!hub.tokens.is_refused_running(&thread), lifted, "{what}");
        let row = row_of(&hub, &thread).await;
        assert_eq!((row.turn, row.last_turn), (None, Some(last)), "{what}: nothing else of it changes");
    }
    stopped(hub, dir).await;
}

/// The last turn's own end, told late, once the next turn was let in, handed
/// and stopped before its node began it: that refusal, which still counts
/// from the last turn's start, is the next turn's and stands, whether a
/// reconcile accounted for the end first or not.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_last_turns_late_end_never_lets_go_of_the_running_turns_refusal() {
    let (hub, owner, dir) = hub_that_runs("refusal-late-end").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    for (what, accounted) in [("accounted for", true), ("not accounted for", false)] {
        let (thread, _, second) = taken_second(&hub, &owner, &node, &format!("Refused next, {what}")).await;
        marks(&hub, &node, &thread, 1, begun_of(&second)).await;
        hub.settle().await;
        end_turn(&hub, &thread, HowEnded::Interrupted).await;
        hub.settle().await;
        // Its end is written, its mark still on the way.
        hub.nodes.outbox().drop_ends_of(&thread, true);
        marks(&hub, &node, &thread, 2, ended_of(Some(&second), None)).await;
        hub.settle().await;
        hub.nodes.outbox().drop_ends_of(&thread, false);

        say(&hub, &owner, &thread, "Third").await;
        let start = node.started(&thread, 2).await;
        node.answers(&hub, &start, None);
        node.caught_up(&hub).await;
        let row = row_of(&hub, &thread).await;
        let third = row.turn.expect("the premise: the next turn runs");
        assert_eq!(row.last_turn.map(|last| last.turn), Some(second.clone()), "the premise: {what}");
        assert!(!hub.tokens.is_refused_running(&thread), "the premise: let in, nothing is refused: {what}");
        stop(&hub, &owner, &thread).await;
        within("the stop reaches its node", || async { node.told(&thread).contains(&"stop".to_owned()).then_some(()) }).await;
        node.caught_up(&hub).await;
        assert!(hub.tokens.is_refused_running(&thread), "the premise: {what}");
        if accounted {
            hub.transcripts.set(&thread, crate::transcripts::Meta::Told(2));
        }
        let view = hub.transcripts.view(&thread).unwrap();
        assert_eq!((view.started_seq, view.told_seq), (1, if accounted { 2 } else { 0 }), "the premise: {what}");

        tell(&hub, Msg::Mark { thread: thread.clone(), seq: 2, mark: ended_of(Some(&second), None) });
        node.caught_up(&hub).await;
        assert_eq!(hub.transcripts.view(&thread).unwrap().told_seq, 2, "it was read: {what}");
        let row = row_of(&hub, &thread).await;
        assert_eq!((row.state, row.turn), (ThreadState::Running, Some(third)), "{what}: the next turn is not ended");
        assert!(hub.tokens.is_refused_running(&thread), "{what}: still refused");
        assert!(hub.tokens.lift_refusal(&thread, 2), "{what}: by its turn alone, as that end is after what it counts from");
    }
    stopped(hub, dir).await;
}

// ------------- the late end of what the hub cut, and the refusal that stands

/// The rule itself ([`late_end_lifts`]): while the record runs a turn, only
/// that turn's own end lets go of the refusal, never a compaction's of the
/// same name, and one that names none only where that turn began. With none
/// running, the last turn's, or one that names none.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_late_end_lets_go_of_the_refusal_of_what_it_ends_alone() {
    let (hub, owner, dir) = hub_that_runs("late-end-rule").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let (thread, lost, second) = taken_second(&hub, &owner, &node, "The rule").await;
    let running = row_of(&hub, &thread).await;
    end_turn(&hub, &thread, HowEnded::Interrupted).await;
    let ended = row_of(&hub, &thread).await;
    assert_eq!((running.state, ended.last_turn.as_ref().map(|last| &last.turn)), (ThreadState::Running, Some(&second)), "the premise");
    for (row, of, began, compaction, lifts) in [
        (&running, Some(&second), false, false, true),
        (&running, Some(&second), true, true, false),
        (&running, Some(&lost), true, false, false),
        (&running, None, true, false, true),
        (&running, None, false, false, false),
        (&running, None, true, true, false),
        (&ended, Some(&second), false, false, true),
        (&ended, Some(&second), false, true, true),
        (&ended, Some(&lost), false, false, false),
        (&ended, None, false, false, true),
        (&ended, None, false, true, true),
    ] {
        assert_eq!(late_end_lifts(row, of, began, compaction), lifts, "{:?}, names {of:?}, began: {began}, a compaction's: {compaction}", row.state);
    }
    stopped(hub, dir).await;
}

/// `thread`'s turn begun at piece 1 is cut by the hub, its end still to come.
async fn cut_at_its_start(hub: &crate::Hub, thread: &ThreadId) {
    use crate::transcripts::Meta;
    hub.transcripts.set_durable(thread, Meta::Cut(1)).await;
    hub.transcripts.set_durable(thread, Meta::Outcome { outcome: TurnOutcome::Interrupted, error: Some("for the test".into()) }).await;
}

/// `thread`'s turn, handed to `node` and not begun there, is stopped: the
/// refusal that stands is its own.
async fn stopped_unbegun(hub: &crate::Hub, owner: &Actor, node: &StandIn, thread: &ThreadId, what: &str) {
    node.caught_up(hub).await;
    assert!(!hub.tokens.is_refused_running(thread), "the premise: let in, nothing is refused: {what}");
    stop(hub, owner, thread).await;
    within("the stop is taken", || async { hub.tokens.is_refused_running(thread).then_some(()) }).await;
    node.caught_up(hub).await;
}

/// The end of a turn the hub cut, come once the next turn was let in, handed
/// and stopped before its node began it: that refusal still counts from the
/// cut turn's start, and is the next turn's. Whether the end names its turn
/// or not, it stands.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cut_turns_late_end_never_lets_go_of_the_running_turns_refusal() {
    let (hub, owner, dir) = hub_that_runs("cut-end-next").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    for named in [true, false] {
        let what = format!("Cut, then the next, named: {named}");
        let (thread, _, second) = taken_second(&hub, &owner, &node, &what).await;
        marks(&hub, &node, &thread, 1, if named { begun_of(&second) } else { begun() }).await;
        hub.settle().await;
        cut_at_its_start(&hub, &thread).await;
        end_turn(&hub, &thread, HowEnded::Interrupted).await;
        hub.settle().await;

        say(&hub, &owner, &thread, "Third").await;
        let start = node.started(&thread, 2).await;
        node.answers(&hub, &start, None);
        stopped_unbegun(&hub, &owner, &node, &thread, &what).await;
        let row = row_of(&hub, &thread).await;
        let third = row.turn.expect("the premise: the next turn runs");
        assert_eq!(row.last_turn.map(|last| last.turn), Some(second.clone()), "the premise: {what}");
        let view = hub.transcripts.view(&thread).unwrap();
        assert_eq!((view.started_seq, view.cut_seq), (1, 1), "the premise: {what}");

        marks(&hub, &node, &thread, 2, ended_of(named.then_some(&second), None)).await;
        node.caught_up(&hub).await;
        let view = hub.transcripts.view(&thread).unwrap();
        assert_eq!((view.told_seq, view.cut_seq), (2, 0), "it came as a cut turn's: {what}");
        let row = row_of(&hub, &thread).await;
        assert_eq!((row.state, row.turn), (ThreadState::Running, Some(third)), "{what}: the next turn is not ended");
        assert!(hub.tokens.is_refused_running(&thread), "{what}: still refused");
        assert!(hub.tokens.lift_refusal(&thread, 2), "{what}: by its turn alone, as that end is after what it counts from");
    }
    stopped(hub, dir).await;
}

/// The end of a turn the hub cut lets go of its own refusal, whether the
/// record still runs that turn (it is marked cut before it is ended there) or
/// has ended it, and whether the end names it or not. Another turn's lets go
/// of none.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cut_turns_late_end_lets_go_of_its_own_refusal() {
    let (hub, owner, dir) = hub_that_runs("cut-end-own").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    for still_runs in [true, false] {
        for (names, lifted) in [("its own", true), ("none", true), ("another's", false)] {
            let what = format!("Cut, still runs: {still_runs}, names {names}");
            let (thread, lost, second) = taken_second(&hub, &owner, &node, &what).await;
            marks(&hub, &node, &thread, 1, if names == "none" { begun() } else { begun_of(&second) }).await;
            hub.settle().await;
            cut_at_its_start(&hub, &thread).await;
            if !still_runs {
                end_turn(&hub, &thread, HowEnded::Interrupted).await;
                hub.settle().await;
            }
            let row = row_of(&hub, &thread).await;
            assert_eq!(row.state == ThreadState::Running, still_runs, "the premise: {what}");
            assert_eq!(row.turn.or(row.last_turn.map(|last| last.turn)).as_ref(), Some(&second), "the premise: {what}");
            hub.tokens.refuse_node_turn(&thread, 1);
            assert!(hub.tokens.is_refused_running(&thread), "the premise: {what}");

            let of = match names {
                "its own" => Some(&second),
                "none" => None,
                _ => Some(&lost),
            };
            marks(&hub, &node, &thread, 2, ended_of(of, None)).await;
            node.caught_up(&hub).await;
            assert_eq!(hub.transcripts.view(&thread).unwrap().told_seq, 2, "it came: {what}");
            assert_eq!(!hub.tokens.is_refused_running(&thread), lifted, "{what}");
        }
    }
    stopped(hub, dir).await;
}

/// What its node is handed under the turn it began already is another
/// hand-off of that turn's. What it was handed as it began, nothing, and what
/// is another turn's or no turn's are not.
#[test]
fn a_turn_is_handed_anew_only_by_another_message_under_its_own_name() {
    use super::super::lifecycle::handed_anew;
    let mut ids = pill_proto::IdGen::new();
    let (turn, other): (pill_proto::TurnId, pill_proto::TurnId) = (ids.id(1), ids.id(2));
    let began = format!("{turn}:m1");
    for (sent, anew) in [(began.clone(), false), (String::new(), false), (format!("{turn}:again-2"), true), (format!("{other}:again-2"), false), ("compact-9-1".to_owned(), false)] {
        let view = crate::transcripts::ThreadView { sent: sent.clone(), ..Default::default() };
        assert_eq!(handed_anew(&began, &view, &turn), anew, "{sent:?}");
    }
    // One the node began by itself was handed nothing: what follows is.
    let view = crate::transcripts::ThreadView { sent: began, ..Default::default() };
    assert!(handed_anew("", &view, &turn));
}

/// A turn cut on its node and handed there again under the same id is
/// stopped before its node begins it: the end of its first run, come late,
/// lets go of none of that refusal, whether it names the turn or not. With
/// nothing handed since it began, what it was handed let go of or not, the
/// end is the refused run's own, and lets go of it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_handed_again_keeps_its_refusal_past_its_first_runs_late_end() {
    use crate::transcripts::Meta;
    let (hub, owner, dir) = hub_that_runs("cut-end-again").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    for since in ["handed again", "nothing", "let go"] {
        for named in [true, false] {
            let what = format!("Cut, since then {since}, named: {named}");
            let (thread, _, turn) = taken_second(&hub, &owner, &node, &what).await;
            marks(&hub, &node, &thread, 1, if named { begun_of(&turn) } else { begun() }).await;
            hub.settle().await;
            cut_at_its_start(&hub, &thread).await;
            match since {
                "handed again" => hub.transcripts.set(&thread, Meta::Sent(format!("{turn}:again-2"))),
                "let go" => hub.transcripts.set(&thread, Meta::Sent(String::new())),
                _ => {}
            }
            // It counts from the first run's start: its node began no other.
            hub.tokens.refuse_node_turn(&thread, 1);
            let row = row_of(&hub, &thread).await;
            assert_eq!((row.state, row.turn.as_ref()), (ThreadState::Running, Some(&turn)), "the premise: {what}");
            assert!(hub.tokens.is_refused_running(&thread), "the premise: {what}");

            marks(&hub, &node, &thread, 2, ended_of(named.then_some(&turn), None)).await;
            node.caught_up(&hub).await;
            let view = hub.transcripts.view(&thread).unwrap();
            assert_eq!((view.told_seq, view.cut_seq), (2, 0), "it came as a cut turn's: {what}");
            assert_eq!(hub.tokens.is_refused_running(&thread), since == "handed again", "{what}");
        }
    }
    stopped(hub, dir).await;
}

/// A thread at rest after its first turn, and the standalone compaction its
/// node was handed for it.
async fn standalone_compacting_thread(hub: &crate::Hub, owner: &Actor, node: &StandIn, title: &str) -> (ThreadId, StartTurn) {
    let (thread, _, first) = taken_second(hub, owner, node, title).await;
    let compact = standalone_compacting(hub, node, &thread, &first).await;
    (thread, compact)
}

/// `thread`'s turn `first`, taken by `node`, run to its end, and the
/// standalone compaction its node was handed after it.
async fn standalone_compacting(hub: &crate::Hub, node: &StandIn, thread: &ThreadId, first: &pill_proto::TurnId) -> StartTurn {
    marks(hub, node, thread, 1, begun_of(first)).await;
    marks(hub, node, thread, 2, ended_of(Some(first), None)).await;
    let last = within("its first turn is over", || async { row_of(hub, thread).await.last_turn }).await;
    hub.settle().await;
    hub.compact_standalone(thread, last.at, None);
    node.started(thread, 2).await;
    node.last_start(thread).unwrap()
}

/// Parked while its idle compaction runs, a message attached to it or not:
/// the runner holds that compaction no longer, nor is it kept as what its
/// node was last handed, which would hold it again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_park_lets_go_of_the_idle_compaction_its_thread_runs() {
    let (hub, owner, dir) = hub_that_runs_in("park-idle-compaction", "claude-code").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    for attached in [true, false] {
        let what = format!("attached: {attached}");
        let made = |output: Output| match output {
            Output::Created { row } => row.id,
            other => panic!("{other:?}"),
        };
        let make = |name: &str, args: serde_json::Value| {
            let command = serde_json::from_value(serde_json::json!({ "name": name, "args": args })).unwrap();
            hub.record.apply(pill_proto::Envelope::new(format!("{name}-{attached}"), owner.clone(), command))
        };
        let project = made(make("project.create", serde_json::json!({ "name": format!("Launch, {what}") })).await.unwrap().output);
        let thread: ThreadId = made(make("thread.create", serde_json::json!({ "title": "Parked", "project": project })).await.unwrap().output).parse().unwrap();
        let (_, first) = took_second(&hub, &owner, &node, &thread).await;
        let compact = standalone_compacting(&hub, &node, &thread, &first).await;
        let message = compact.message.id.clone();
        node.answers(&hub, &compact.id, None);
        marks(&hub, &node, &thread, 3, begun()).await;
        hub.settle().await;
        if attached {
            say(&hub, &owner, &thread, "Third").await;
            within("the record's turn, attached", || async { sent_parts(&sent_of(&hub, &thread)).0.is_some().then_some(()) }).await;
        }
        node.caught_up(&hub).await;
        assert!(probe(&hub).await.compacting.contains(&(thread.clone(), message.clone())), "the premise: {what}");
        assert_eq!(last_handed(&hub, &thread), message, "the premise: {what}");

        owner_does(&hub, &owner, "project.stop", serde_json::json!({ "project": project, "reason": "for the night" })).await;
        within("parked", || async { (row_of(&hub, &thread).await.state == ThreadState::Parked).then_some(()) }).await;
        node.caught_up(&hub).await;
        assert!(!probe(&hub).await.compacting.iter().any(|(held, _)| *held == thread), "{what}: held no longer");
        assert_eq!(sent_of(&hub, &thread), "", "{what}: nor kept as handed");
        assert!(node.told(&thread).contains(&"stop".to_owned()), "{what}: its node is told");
    }
    stopped(hub, dir).await;
}

/// The end of a compaction lost with its node, come once the turn behind it
/// was handed and stopped before its node began it: accounted for, and that
/// turn's refusal stands. So whether the compaction was handed ahead of that
/// very turn, whose name its end has, or of none, before that turn came; and
/// whether its end is told as a mark's or as a cut turn's.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_lost_compactions_late_end_never_lets_go_of_the_running_turns_refusal() {
    let (hub, owner, dir) = hub_that_runs_in("lost-compaction-end", "claude-code").await;
    let mut node = StandIn::connect(&hub, &owner, 1).await;
    // Each on a connection of its own, after the first.
    for (conn, (ahead, as_mark)) in (2..).zip([(true, true), (true, false), (false, true), (false, false)]) {
        let what = format!("Lost, ahead of the turn: {ahead}, as a mark: {as_mark}");
        let (thread, compact) = if ahead {
            compacting_thread(&hub, &owner, &node, &what).await
        } else {
            standalone_compacting_thread(&hub, &owner, &node, &what).await
        };
        let handed_for = compact.turn_id();
        assert_eq!((compact.compact.is_some(), handed_for.is_some()), (true, ahead), "the premise: {what}");
        node.answers(&hub, &compact.id, None);
        marks(&hub, &node, &thread, 3, handed_for.as_ref().map_or_else(begun, begun_of)).await;
        hub.settle().await;

        // Its node comes back without it.
        let mut back = None;
        reconciled(&hub, || back = Some(StandIn::attach(&hub, node.node.clone(), conn))).await;
        node = back.unwrap();
        if !ahead {
            say(&hub, &owner, &thread, "Third").await;
        }
        let start = node.started(&thread, 1).await;
        assert!(node.last_start(&thread).unwrap().compact.is_none(), "the premise: {what}");
        node.answers(&hub, &start, None);
        stopped_unbegun(&hub, &owner, &node, &thread, &what).await;
        let turn = row_of(&hub, &thread).await.turn.expect("the premise: a turn runs");
        assert!(handed_for.as_ref().is_none_or(|of| *of == turn), "the premise: {what}");
        assert!(probe(&hub).await.lost_compactions.contains(&thread), "the premise: {what}");
        let view = hub.transcripts.view(&thread).unwrap();
        assert_eq!((view.started_seq, view.cut_seq), (3, 3), "the premise: {what}");

        let end = ended_of(handed_for.as_ref(), None);
        if as_mark {
            tell(&hub, Msg::Mark { thread: thread.clone(), seq: 4, mark: end });
        } else {
            marks(&hub, &node, &thread, 4, end).await;
        }
        node.caught_up(&hub).await;
        assert!(!probe(&hub).await.lost_compactions.contains(&thread), "{what}: over");
        assert_eq!(hub.transcripts.view(&thread).unwrap().told_seq, 4, "{what}: accounted for");
        let row = row_of(&hub, &thread).await;
        assert_eq!((row.state, row.turn), (ThreadState::Running, Some(turn)), "{what}: the turn is not ended");
        assert!(hub.tokens.is_refused_running(&thread), "{what}: still refused");
        assert!(hub.tokens.lift_refusal(&thread, 4), "{what}: by its turn alone, as that end is after what it counts from");
    }
    stopped(hub, dir).await;
}

/// An MCP server every thread is given, hosted by `node`, which takes the
/// hub's on connection `conn`.
async fn hosts_a_server(hub: &crate::Hub, owner: &Actor, node: &StandIn, conn: u64) -> pill_proto::McpServerId {
    hub.way.mcp().unwrap().link_up(&node.node, conn, &[pill_proto::wire::HUB_MCP_PROXY_FEATURE.to_owned()], false).await;
    owner_does(hub, owner, "mcp_server.add", serde_json::json!({ "name": "docs", "host_node": node.node, "transport": { "kind": "stdio", "command": "docs-mcp" } })).await;
    let servers = hub.record.read(|store| store.all::<pill_proto::McpServerRow>()).await.unwrap();
    servers.into_iter().next().expect("added").id
}

/// A message of `thread`'s harness on `node`, one its turn must run for, to
/// `server`: none where it is passed on, or why it is refused.
async fn asks_server(hub: &crate::Hub, node: &StandIn, thread: &ThreadId, server: &pill_proto::McpServerId, call: &str) -> Option<String> {
    let message = serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": "resources/read", "params": { "uri": "docs://one" } });
    let ask = pill_proto::McpProxyReq { call_id: call.into(), thread: thread.clone(), server: server.clone(), session_id: Some(call.into()), message, expects_reply: true };
    hub.way.mcp().unwrap().take_req(&node.node, ask);
    within(&format!("{call} is answered or passed on"), || async {
        node.frames.lock().unwrap().iter().find_map(|frame| match frame {
            HubFrame::McpProxyReq(asked) if asked.session_id.as_deref() == Some(call) => Some(None),
            HubFrame::McpProxyReply(reply) if reply.call_id == call => Some(Some(reply.error.clone().unwrap_or_default())),
            _ => None,
        })
    })
    .await
}

/// `itm_01MB3N7YVCMDQZ7TJBFKA3WF7W`: the turn a compaction lost with its node
/// went ahead of is sent again under the id that compaction ran under. The
/// compaction's end, late, names that turn and is not its end: its harness's
/// calls go on. Its own end after it is, though its start was never written
/// and the record is not told.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_lost_compactions_late_end_never_stops_the_calls_of_the_turn_behind_it() {
    let (hub, owner, dir) = hub_that_runs_in("lost-compaction-calls", "claude-code").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let server = hosts_a_server(&hub, &owner, &node, 1).await;
    let (thread, compact) = compacting_thread(&hub, &owner, &node, "Lost, with calls").await;
    let turn = compact.turn_id().expect("the premise: handed for the turn behind it");
    node.answers(&hub, &compact.id, None);
    marks(&hub, &node, &thread, 3, begun_of(&turn)).await;
    hub.settle().await;

    // Its node comes back without it.
    let mut back = None;
    reconciled(&hub, || back = Some(StandIn::attach(&hub, node.node.clone(), 2))).await;
    let node = back.unwrap();
    hub.way.mcp().unwrap().link_up(&node.node, 2, &[pill_proto::wire::HUB_MCP_PROXY_FEATURE.to_owned()], false).await;
    let start = node.started(&thread, 1).await;
    let again = node.last_start(&thread).unwrap();
    assert!(again.compact.is_none() && again.turn_id().as_ref() == Some(&turn), "the premise: the same turn, its message now");
    assert!(again.mcp_servers.iter().any(|given| given.id == server), "the premise: given the server");
    node.answers(&hub, &start, None);
    node.caught_up(&hub).await;
    let view = hub.transcripts.view(&thread).unwrap();
    assert_eq!((view.started_seq, view.cut_seq, view.turn_open), (3, 3, false), "the premise: cut, its end owed");
    assert_eq!(asks_server(&hub, &node, &thread, &server, "ahead").await, None);

    marks(&hub, &node, &thread, 4, ended_of(Some(&turn), None)).await;
    node.caught_up(&hub).await;
    let view = hub.transcripts.view(&thread).unwrap();
    assert_eq!((view.ended_seq, view.told_seq, view.ended_turn_id.as_ref()), (4, 4, Some(&turn)), "the premise: it came, under the turn's name");
    assert_eq!(asks_server(&hub, &node, &thread, &server, "past-its-end").await, None);

    hub.nodes.outbox().drop_ends_of(&thread, true);
    marks(&hub, &node, &thread, 5, ended_of(Some(&turn), None)).await;
    assert_eq!(asks_server(&hub, &node, &thread, &server, "over").await.as_deref(), Some(crate::mcp_proxy::TURN_ENDED));
    let row = row_of(&hub, &thread).await;
    assert_eq!((row.state, row.turn), (ThreadState::Running, Some(turn)), "the record was never told of an end");
    stopped(hub, dir).await;
}

/// `itm_01MB3N7YVCMDQZ7TJBFKA3WF7W`: a turn that begins and ends on its node
/// (sent before, that node back) once it was judged to be sent, before what
/// it is given is noted, has no more calls passed on, though the record is
/// not told yet. One that has done neither has. So for a compaction handed
/// ahead of its message too.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_over_as_it_is_sent_has_no_calls_passed_on() {
    let (hub, owner, dir) = hub_that_runs_in("over-as-sent", "claude-code").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let server = hosts_a_server(&hub, &owner, &node, 1).await;
    for (n, (compacts, over)) in [(false, false), (false, true), (true, false), (true, true)].into_iter().enumerate() {
        let what = format!("Compacts first: {compacts}, over: {over}");
        let (thread, _, first) = taken_second(&hub, &owner, &node, &what).await;
        marks(&hub, &node, &thread, 1, begun_of(&first)).await;
        marks(&hub, &node, &thread, 2, ended_of(Some(&first), None)).await;
        within("its first turn is over", || async { row_of(&hub, &thread).await.last_turn }).await;
        hub.settle().await;
        if compacts {
            owner_does(&hub, &owner, "thread.compact", serde_json::json!({ "thread": thread })).await;
            hub.settle().await;
        }
        let (giving, give) = hub.nodes.outbox().pause_at("mcp:giving");
        let (given, go) = hub.nodes.outbox().pause_at("mcp:given");
        say(&hub, &owner, &thread, "Third").await;
        tokio::time::timeout(SOON, giving.notified()).await.expect("it is being sent");
        let turn = row_of(&hub, &thread).await.turn.expect("a turn runs");
        if over {
            marks(&hub, &node, &thread, 3, begun_of(&turn)).await;
            marks(&hub, &node, &thread, 4, ended_of(Some(&turn), None)).await;
        }
        give.notify_one();
        tokio::time::timeout(SOON, given.notified()).await.expect("what it is given is noted");
        let told = asks_server(&hub, &node, &thread, &server, &format!("call-{n}")).await;
        assert_eq!(told.as_deref(), over.then_some(crate::mcp_proxy::TURN_ENDED), "{what}");
        assert_eq!(row_of(&hub, &thread).await.state, ThreadState::Running, "the premise: {what}");
        go.notify_one();
        // The next one it is sent, by name: over, a compaction may have its
        // message sent behind it already.
        let sent = node.started(&thread, 2).await;
        assert_eq!(sent.contains(COMPACT_MESSAGE), compacts, "the premise: {what}: {sent}");
    }
    stopped(hub, dir).await;
}

/// An Integration's server a turn on `node` runs in place at Standard, set
/// up there, for every thread of no project. `node` holds calls itself, on
/// connection `conn`.
async fn runs_in_place(hub: &crate::Hub, owner: &Actor, node: &StandIn, conn: u64) {
    holds_calls(hub, node, conn).await;
    owner_does(hub, owner, "integration.connect", serde_json::json!({ "integration_id": "buildkite", "default_node": node.node })).await;
    owner_does(hub, owner, "integration.profile_add", serde_json::json!({ "integration_id": "buildkite", "name": "Work", "slug": "work", "node": node.node, "capability_tier": "standard" })).await;
    let profiles = hub.record.read(|store| store.all::<pill_proto::IntegrationProfileRow>()).await.unwrap();
    let found = pill_proto::IntegrationProfileChecked::found(profiles.into_iter().next().expect("added").id, pill_proto::ProfileAuthState::Ok, None);
    hub.record.hub("found-in-place", Command::HubIntegrationProfileChecked(found)).await.unwrap();
}

async fn holds_calls(hub: &crate::Hub, node: &StandIn, conn: u64) {
    use pill_proto::integrations_exec::{INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_SANDBOX_FEATURE};
    let says = [pill_proto::wire::HUB_MCP_PROXY_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE].map(str::to_owned);
    hub.way.mcp().unwrap().link_up(&node.node, conn, &says, false).await;
}

/// What threads of no project may do with that server from now on.
async fn in_place_at(hub: &crate::Hub, owner: &Actor, tier: &str) {
    owner_does(hub, owner, "integration.set_access", serde_json::json!({ "place": { "kind": "home" }, "integration_id": "buildkite", "all_profiles": true, "max_capability_tier": tier })).await;
}

/// `itm_01MAJW7NGCZFEYCWD19MHVDKM3`: a server a turn runs in place whose
/// level comes down as the turn is sent (before what it is given is noted,
/// before its start goes, before its node has answered that) is closed there
/// once more behind the start, as its node answers it: the close the hub sent
/// at once may have gone ahead of it. Its level as it was, nothing is closed.
/// So for a compaction handed ahead of its message, and for a start its node
/// came back without having answered, sent again under the same id.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_server_taken_away_as_its_turn_is_sent_is_closed_behind_its_start() {
    let (hub, owner, dir) = hub_that_runs_in("downgraded-as-sent", "claude-code").await;
    let mut node = StandIn::connect(&hub, &owner, 1).await;
    runs_in_place(&hub, &owner, &node, 1).await;
    let mut conn = 1;
    for (window, compacts, again) in [
        ("never", false, false),
        ("mcp:giving", false, false),
        ("mcp:given", false, false),
        ("sent", false, false),
        ("mcp:giving", true, false),
        ("mcp:given", true, false),
        ("sent", false, true),
    ] {
        let what = format!("{window}, compacts first: {compacts}, sent again: {again}");
        in_place_at(&hub, &owner, "standard").await;
        let (thread, _, first) = taken_second(&hub, &owner, &node, &what).await;
        marks(&hub, &node, &thread, 1, begun_of(&first)).await;
        marks(&hub, &node, &thread, 2, ended_of(Some(&first), None)).await;
        within("its first turn is over", || async { row_of(&hub, &thread).await.last_turn }).await;
        hub.settle().await;
        if compacts {
            owner_does(&hub, &owner, "thread.compact", serde_json::json!({ "thread": thread })).await;
            hub.settle().await;
        }
        // Every close of the thread's sessions of a server, by where it came
        // among what its node was sent.
        let closes = |node: &StandIn| -> Vec<usize> {
            let frames = node.frames.lock().unwrap();
            frames.iter().enumerate().filter(|(_, frame)| matches!(frame, HubFrame::McpProxyClose(close) if close.thread == thread && close.session_id.is_none())).map(|(at, _)| at).collect()
        };
        assert!(closes(&node).is_empty(), "the premise: {what}");

        if window.starts_with("mcp:") {
            let (reached, go) = hub.nodes.outbox().pause_at(window);
            say(&hub, &owner, &thread, "Third").await;
            tokio::time::timeout(SOON, reached.notified()).await.expect("it is being sent");
            in_place_at(&hub, &owner, "read_only").await;
            if window == "mcp:given" {
                // The close goes ahead of the start it is for.
                within(&format!("closed at once: {what}"), || async { (!closes(&node).is_empty()).then_some(()) }).await;
                assert_eq!(node.starts(&thread).len(), 1, "the premise: {what}");
            }
            go.notify_one();
        } else {
            say(&hub, &owner, &thread, "Third").await;
        }
        let frame = node.started(&thread, 2).await;
        assert_eq!(frame.contains(COMPACT_MESSAGE), compacts, "the premise: {what}: {frame}");
        let start = node.last_start(&thread).unwrap();
        let given = start.mcp_servers.iter().find(|server| server.integration.as_deref() == Some("buildkite")).unwrap_or_else(|| panic!("{what}: given: {:?}", start.mcp_servers));
        assert!(given.local, "the premise: {what}: {given:?}");
        if window == "sent" {
            in_place_at(&hub, &owner, "read_only").await;
        }
        if window != "never" {
            within(&format!("closed at once: {what}"), || async { (!closes(&node).is_empty()).then_some(()) }).await;
        }

        if again {
            conn += 1;
            let mut back = None;
            reconciled(&hub, || back = Some(StandIn::attach(&hub, node.node.clone(), conn))).await;
            node = back.unwrap();
            holds_calls(&hub, &node, conn).await;
            assert_eq!(node.started(&thread, 1).await, frame, "{what}: the same start");
            let start = node.last_start(&thread).unwrap();
            assert!(!start.mcp_servers.iter().any(|server| server.local), "the premise: {what}: {:?}", start.mcp_servers);
        }
        node.caught_up(&hub).await;
        let before = closes(&node).len();
        let sent = node.frames.lock().unwrap().len();
        node.answers(&hub, &frame, None);
        node.caught_up(&hub).await;
        let after = closes(&node);
        assert_eq!(after.len() - before, usize::from(window != "never"), "{what}: closed once more as it is answered: {after:?}");
        assert!(after[before..].iter().all(|at| *at >= sent), "{what}: behind the start");
    }
    stopped(hub, dir).await;
}

/// A node comes back to every thread it ever ran: only one last handed a
/// compaction is read from the record to be told lost, never each idle one.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_node_coming_back_has_no_thread_read_for_a_lost_compaction_but_one_that_had_it() {
    let (hub, owner, dir) = hub_that_runs_in("lost-compaction-reads", "claude-code").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let (idle, _, second) = taken_second(&hub, &owner, &node, "Idle").await;
    marks(&hub, &node, &idle, 1, begun_of(&second)).await;
    marks(&hub, &node, &idle, 2, ended_of(Some(&second), None)).await;
    within("its turn is over", || async { row_of(&hub, &idle).await.last_turn }).await;
    hub.settle().await;
    assert!(hub.transcripts.threads_on(&node.node).iter().any(|(thread, _)| *thread == idle), "the premise: looked at as its node comes back");

    let (read, go) = hub.nodes.outbox().pause_at("lost:read");
    // Let through whenever it comes there.
    go.notify_one();
    // Nothing here is a reconcile's to look at: its hello is waited for.
    let node = StandIn::attach(&hub, node.node.clone(), 2);
    hub.settle().await;
    assert!(tokio::time::timeout(Duration::ZERO, read.notified()).await.is_err(), "an idle thread is read");

    let (_, compact) = standalone_compacting_thread(&hub, &owner, &node, "Compacting").await;
    node.answers(&hub, &compact.id, None);
    hub.settle().await;
    StandIn::attach(&hub, node.node.clone(), 3);
    tokio::time::timeout(SOON, read.notified()).await.expect("one that had a compaction is read");
    stopped(hub, dir).await;
}

/// `node`, gone since `since`, has stayed away as long as it may, and the
/// record's threads cannot be read as that is looked at: from its start, or
/// (`let_go`) only once the compactions it ran are let go of. Unread from its
/// start, the threads running there are not asked for at all: a turn waiting
/// behind a compaction still open would be ended as one that ran. They can be
/// read again as this returns, before anything waiting there is dispatched.
async fn away_unread(hub: &crate::Hub, node: &StandIn, since: Millis, let_go: bool) {
    let (unread, go) = hub.nodes.outbox().pause_at("away:unread");
    let raw = rusqlite::Connection::open(hub.config.record_path()).unwrap();
    raw.busy_timeout(Duration::from_secs(5)).unwrap();
    let gone = "ALTER TABLE r_thread RENAME TO r_thread_away";
    let (reading, read) = hub.nodes.outbox().pause_at("away:read");
    if let_go {
        tell(hub, Msg::AwayCheck { node: node.node.clone(), since });
        tokio::time::timeout(SOON, reading.notified()).await.expect("its compactions are let go of");
        raw.execute_batch(gone).unwrap();
        read.notify_one();
    } else {
        raw.execute_batch(gone).unwrap();
        // Let through whenever it comes there: at the next look, if at all.
        read.notify_one();
        tell(hub, Msg::AwayCheck { node: node.node.clone(), since });
    }
    let failed = tokio::time::timeout(SOON, unread.notified()).await;
    raw.execute_batch("ALTER TABLE r_thread_away RENAME TO r_thread").unwrap();
    failed.expect("the threads could not be read");
    if !let_go {
        assert!(tokio::time::timeout(Duration::ZERO, reading.notified()).await.is_err(), "the running threads are asked for past a compaction left open");
    }
    go.notify_one();
}

/// A node that stayed away took with it the compaction a turn waited behind,
/// and the record does not answer as the threads running there are read: the
/// compaction is let go of by then, so the turn that waited behind it is
/// dispatched all the same, to wait for a node as any does.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_behind_a_lost_compaction_is_dispatched_though_the_running_threads_are_not_read() {
    let (hub, owner, dir) = hub_that_runs_in("away-unread", "claude-code").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let (thread, compact) = compacting_thread(&hub, &owner, &node, "Unread").await;
    node.answers(&hub, &compact.id, None);
    marks(&hub, &node, &thread, 3, compact.turn_id().as_ref().map_or_else(begun, begun_of)).await;
    let turn = turn_of(&row_of(&hub, &thread).await);
    // The clock's one time.
    let at = 1_900_000_000_000;
    node.goes(&hub, at).await;
    assert!(hub.transcripts.view(&thread).unwrap().turn_open, "the premise: its compaction is open there");

    away_unread(&hub, &node, at, true).await;
    hub.settle().await;
    within("prepared, and waiting", || async { preps(&hub).await.1.is_empty().then_some(()) }).await;

    // Only a turn that waits for a node is ended for want of one.
    tell(&hub, Msg::NoNodeCheck { thread: thread.clone(), since: at });
    let row = within("its turn ends with no node", || async {
        let row = row_of(&hub, &thread).await;
        row.last_turn.as_ref().is_some_and(|last| last.turn.to_string() == turn).then_some(row)
    })
    .await;
    assert_eq!(row.last_turn.as_ref().map(|last| last.how), Some(HowEnded::Failed), "{:?}", row.last_turn);
    assert_eq!(heads(&row), ["Where were we?"], "still to be run");
    stopped(hub, dir).await;
}

/// The record does not answer as a node that stayed away is given up, before
/// anything it ran is let go of: nothing is taken for settled, and it is
/// looked at again a little later. The compaction open there is let go of
/// then, and the turn waiting behind it dispatched, never ended as one that
/// ran there: whether the compaction was handed ahead of that very turn, or
/// was the thread's own while it was idle and the message came once the node
/// had gone.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_node_given_up_while_its_threads_are_not_read_is_looked_at_again() {
    let (hub, owner, dir) = hub_that_runs_in("away-unread-first", "claude-code").await;
    let at = 1_900_000_000_000;
    // Each on a connection of its own.
    let mut node = StandIn::connect(&hub, &owner, 1).await;
    for (conn, ahead) in (2..).zip([true, false]) {
        let what = format!("Unread first, ahead of the turn: {ahead}");
        let (thread, compact) = if ahead {
            compacting_thread(&hub, &owner, &node, &what).await
        } else {
            standalone_compacting_thread(&hub, &owner, &node, &what).await
        };
        node.answers(&hub, &compact.id, None);
        marks(&hub, &node, &thread, 3, compact.turn_id().as_ref().map_or_else(begun, begun_of)).await;
        hub.settle().await;
        node.goes(&hub, at).await;
        let message = if ahead { "Where were we?" } else { "Third" };
        if !ahead {
            say(&hub, &owner, &thread, message).await;
            hub.settle().await;
        }
        let turn = turn_of(&row_of(&hub, &thread).await);

        away_unread(&hub, &node, at, false).await;
        assert!(!probe(&hub).await.lost_compactions.contains(&thread), "{what}: not let go of unread");
        assert!(hub.transcripts.view(&thread).unwrap().turn_open, "{what}: still open");
        assert_eq!(turn_of(&row_of(&hub, &thread).await), turn, "{what}: its turn is not ended");

        // By its own timer, nothing else asking.
        within("looked at again", || async { probe(&hub).await.lost_compactions.contains(&thread).then_some(()) }).await;
        hub.settle().await;
        within("prepared, and waiting", || async { preps(&hub).await.1.is_empty().then_some(()) }).await;
        tell(&hub, Msg::NoNodeCheck { thread: thread.clone(), since: at });
        let row = within("its turn ends with no node", || async {
            let row = row_of(&hub, &thread).await;
            row.last_turn.as_ref().is_some_and(|last| last.turn.to_string() == turn).then_some(row)
        })
        .await;
        assert_eq!(row.last_turn.as_ref().map(|last| last.how), Some(HowEnded::Failed), "{what}: for want of a node, never cut: {:?}", row.last_turn);
        assert_eq!(heads(&row), [message], "{what}: still to be run");
        node = StandIn::attach(&hub, node.node.clone(), conn);
        hub.settle().await;
    }
    stopped(hub, dir).await;
}

/// The turn that waited behind a lost compaction is dispatched though the
/// running threads are not read, and is still being prepared as its node is
/// looked at again: it never ran there, so it is not ended with that node.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_dispatched_as_its_node_was_given_up_unread_is_never_ended_with_it() {
    let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
    let (hub, owner, dir) = hub_that_runs_with("away-unread-again", "claude-code", clock.clone(), |_| {}).await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let (thread, compact) = compacting_thread(&hub, &owner, &node, "Unread, then read").await;
    node.answers(&hub, &compact.id, None);
    marks(&hub, &node, &thread, 3, compact.turn_id().as_ref().map_or_else(begun, begun_of)).await;
    let turn = turn_of(&row_of(&hub, &thread).await);
    let at = clock.now();
    node.goes(&hub, at).await;

    let gate = dispatch::prep_gate::hold(&thread);
    away_unread(&hub, &node, at, true).await;
    reading(&gate, 1).await;
    // A whole away wait on, so that a turn its node had would be ended.
    clock.advance(hub.config.node_away_ms as Millis + 1_000);
    tell(&hub, Msg::AwayCheck { node: node.node.clone(), since: at });
    assert_eq!(preps(&hub).await.1, vec![thread.clone()], "still being prepared");
    let row = row_of(&hub, &thread).await;
    assert_eq!((row.state, turn_of(&row)), (ThreadState::Running, turn), "not ended: {:?}", row.last_turn);
    gate.release();
    stopped(hub, dir).await;
}

// ---------------- a turn its node began by itself ahead of one not handed

/// A thread idle after a turn, then told "Second": that turn let in, still
/// being prepared (held by the gate), and its node begun by itself (piece 3,
/// naming no turn). The turn, which nothing was handed for.
async fn woken_ahead(hub: &crate::Hub, owner: &Actor, node: &StandIn, title: &str) -> (ThreadId, pill_proto::TurnId, dispatch::prep_gate::Held) {
    let (thread, _) = idle_after_a_turn(hub, owner, node, title).await;
    let (turn, gate) = woken_as_told(hub, owner, node, &thread).await;
    (thread, turn, gate)
}

/// [`woken_ahead`], of `thread`, idle after a turn.
async fn woken_as_told(hub: &crate::Hub, owner: &Actor, node: &StandIn, thread: &ThreadId) -> (pill_proto::TurnId, dispatch::prep_gate::Held) {
    let gate = dispatch::prep_gate::hold(thread);
    say(hub, owner, thread, "Second").await;
    reading(&gate, 1).await;
    marks(hub, node, thread, 3, begun()).await;
    // Never settled while the gate is held: that waits for its preparation.
    preps(hub).await;
    let row = row_of(hub, thread).await;
    assert_eq!((row.state, heads(&row)), (ThreadState::Running, vec!["Second"]), "the premise: {thread}");
    (row.turn.expect("it runs"), gate)
}

/// "Second" is handed to `node` once, in the very turn it was let in for, and
/// that turn, which an older node's end of it names none, ends with it.
async fn runs_second(hub: &crate::Hub, node: &StandIn, thread: &ThreadId, turn: &pill_proto::TurnId, next: u64, what: &str) {
    let start = node.started(thread, 2).await;
    node.caught_up(hub).await;
    assert_eq!(node.told(thread), ["start first", "start Second"], "{what}");
    assert_eq!(node.last_start(thread).unwrap().turn_id().as_ref(), Some(turn), "{what}: in the turn it was let in for");
    let row = row_of(hub, thread).await;
    assert_eq!((row.state, row.turn.as_ref()), (ThreadState::Running, Some(turn)), "{what}");
    assert_eq!(row.turn_message.as_ref(), row.queued.first().map(|message| &message.id), "{what}: said to take it");
    assert!(row.last_turn.as_ref().is_some_and(|last| last.turn != *turn && last.how == HowEnded::Completed), "{what}: {:?}", row.last_turn);
    node.answers(hub, &start, None);
    marks(hub, node, thread, next, begun()).await;
    marks(hub, node, thread, next + 1, done()).await;
    let last = within("its own end ends it", || async { row_of(hub, thread).await.last_turn.filter(|last| last.turn == *turn) }).await;
    assert_eq!(last.how, HowEnded::Completed, "{what}");
    node.caught_up(hub).await;
    let row = row_of(hub, thread).await;
    assert!(row.turn.is_none() && row.queued.is_empty(), "{what}: {row:?}");
    assert_eq!(node.starts(thread).len(), 2, "{what}: handed once");
}

fn ended_unnamed(how: wire::TurnEnd) -> TurnMark {
    let (outcome, error) = match how {
        wire::TurnEnd::Done => (TurnOutcome::Completed, None),
        wire::TurnEnd::Failed => (TurnOutcome::Failed, Some("429 rate limit".to_owned())),
        wire::TurnEnd::Cut | wire::TurnEnd::Stopped => (TurnOutcome::Interrupted, Some("it was cut".to_owned())),
    };
    TurnMark::Ended { outcome, error, how: Some(how), grant: None, prompt_persisted: false, turn_id: None }
}

/// A harness that woke by itself as a message was let in ends its own turn
/// alone, however that ended: the message, never handed, is not run through
/// unrun, held nor carried on from, but handed then, in its own turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_wakes_end_never_ends_the_turn_let_in_behind_it() {
    let (hub, owner, dir) = hub_that_runs("wake-ahead").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    for how in [wire::TurnEnd::Done, wire::TurnEnd::Failed, wire::TurnEnd::Cut] {
        let what = format!("Woken, {how:?}");
        let (thread, turn, gate) = woken_ahead(&hub, &owner, &node, &what).await;
        gate.release();
        node.caught_up(&hub).await;
        assert_eq!(node.starts(&thread).len(), 1, "{what}: it waits while that one is open");
        marks(&hub, &node, &thread, 4, ended_unnamed(how)).await;
        runs_second(&hub, &node, &thread, &turn, 5, &what).await;
    }
    stopped(hub, dir).await;
}

/// The same where that end was never told: a reconcile that finds it hands
/// the message; and so does the message's own turn, prepared as it was
/// written, whose mark, come only once the message was handed, is over too.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_wakes_untold_end_never_ends_the_turn_let_in_behind_it() {
    let (hub, owner, dir) = hub_that_runs("wake-ahead-untold").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    for reconciles in [true, false] {
        let what = format!("Untold, found by a reconcile: {reconciles}");
        let (thread, turn, gate) = woken_ahead(&hub, &owner, &node, &what).await;
        hub.nodes.outbox().drop_ends_of(&thread, true);
        if reconciles {
            gate.release();
            node.caught_up(&hub).await;
        }
        marks(&hub, &node, &thread, 4, done()).await;
        preps(&hub).await;
        let view = hub.transcripts.view(&thread).unwrap();
        assert_eq!((view.ended_seq, view.told_seq), (4, 2), "the premise: {what}");
        assert_eq!((node.starts(&thread).len(), row_of(&hub, &thread).await.turn.as_ref()), (1, Some(&turn)), "the premise: {what}");
        if reconciles {
            reconciled(&hub, || tell(&hub, Msg::Reconcile { node: None, conn: None })).await;
        } else {
            gate.release();
        }
        node.started(&thread, 2).await;
        hub.nodes.outbox().drop_ends_of(&thread, false);
        assert_eq!(hub.transcripts.view(&thread).unwrap().told_seq, 4, "{what}: accounted for");
        tell(&hub, Msg::Mark { thread: thread.clone(), seq: 4, mark: done() });
        runs_second(&hub, &node, &thread, &turn, 5, &what).await;
    }
    stopped(hub, dir).await;
}

/// A member's stop of the turn let in goes to what runs there, and that one's
/// end is the stopped turn's: its message leaves with it, never run after.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_wakes_end_still_ends_the_turn_stopped_behind_it() {
    let (hub, owner, dir) = hub_that_runs("wake-ahead-stopped").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let (thread, turn, gate) = woken_ahead(&hub, &owner, &node, "Stopped").await;
    gate.release();
    node.caught_up(&hub).await;
    stop(&hub, &owner, &thread).await;
    let order = node.stop_of(&thread).await;
    node.answers(&hub, &order, None);
    marks(&hub, &node, &thread, 4, ended_unnamed(wire::TurnEnd::Stopped)).await;
    let row = over_with(&hub, &thread, turn.as_str(), &[]).await;
    assert!(row.turn.is_none(), "{:?}", row.state);
    node.caught_up(&hub).await;
    assert_eq!(node.starts(&thread).len(), 1, "never run: {:?}", node.told(&thread));
    stopped(hub, dir).await;
}

/// On a cloud sandbox's link the record is told, as the wake begins, that the
/// running turn takes no message: the one let in is handed in it all the
/// same, and said to be what it takes.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_wakes_end_in_a_sandbox_never_ends_the_turn_let_in_behind_it() {
    let (hub, owner, dir) = hub_that_runs("wake-ahead-sandbox").await;
    let (target, _) = a_provider_that_refuses(&hub, &owner, &dir).await;
    let thread = resting_thread(&hub, &owner, "Boxed").await;
    let boxed = in_its_sandbox(&hub, &owner, &thread, &target).await;
    say(&hub, &owner, &thread, "first").await;
    let first = boxed.started(&thread, 1).await;
    boxed.answers(&hub, &first, None);
    marks(&hub, &boxed, &thread, 1, begun()).await;
    marks(&hub, &boxed, &thread, 2, done()).await;
    within("its first turn is over", || async { row_of(&hub, &thread).await.last_turn }).await;
    hub.settle().await;

    let gate = dispatch::prep_gate::hold(&thread);
    say(&hub, &owner, &thread, "Second").await;
    reading(&gate, 1).await;
    marks(&hub, &boxed, &thread, 3, begun()).await;
    preps(&hub).await;
    let row = row_of(&hub, &thread).await;
    assert!(!row.turn_unsaid && row.turn_message.is_none() && row.turn_in_sandbox, "the premise: said to take none: {row:?}");
    let turn = row.turn.expect("it runs");
    gate.release();
    boxed.caught_up(&hub).await;
    marks(&hub, &boxed, &thread, 4, done()).await;
    runs_second(&hub, &boxed, &thread, &turn, 5, "in a sandbox").await;
    stopped(hub, dir).await;
}

/// The end of a turn its node began by itself, the record having let it in,
/// is that turn's though it names none, whatever waits in the queue behind.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_wake_the_record_let_in_still_ends_with_its_unnamed_end() {
    let (hub, owner, dir) = hub_that_runs("wake-let-in").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let (thread, _) = idle_after_a_turn(&hub, &owner, &node, "Let in").await;
    marks(&hub, &node, &thread, 3, begun()).await;
    let turn = within("it is let in", || async { row_of(&hub, &thread).await.turn }).await;
    hub.settle().await;
    marks(&hub, &node, &thread, 4, done()).await;
    let last = within("it ends", || async { row_of(&hub, &thread).await.last_turn.filter(|last| last.turn == turn) }).await;
    assert_eq!(last.how, HowEnded::Completed);
    node.caught_up(&hub).await;
    assert_eq!(node.starts(&thread).len(), 1);
    stopped(hub, dir).await;
}

/// An end accounted for as the turn behind it was handed, its mark come only
/// then, is never probed as that turn's: what the wake changed is not told as
/// what that turn did, and what that turn changed is.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_wakes_late_mark_never_settles_the_turn_handed_behind_it() {
    let (hub, owner, dir) = hub_that_runs("wake-ahead-settled").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let starter = resting_thread(&hub, &owner, "Starter").await;
    let create = serde_json::from_value(serde_json::json!({ "title": "Delegated", "origin": { "kind": "thread", "thread": starter } })).unwrap();
    let thread: ThreadId = match hub.record.apply(pill_proto::Envelope::new("make-delegated".to_owned(), owner.clone(), Command::ThreadCreate(create))).await.unwrap().output {
        Output::Created { row } => row.id.parse().unwrap(),
        other => panic!("{other:?}"),
    };
    assert!(pill_proto::waited_parent_of(&row_of(&hub, &thread).await).is_some_and(|(parent, _)| *parent == starter), "the premise: probed");
    idle_after_its_first(&hub, &owner, &node, &thread).await;
    let (turn, gate) = woken_as_told(&hub, &owner, &node, &thread).await;
    hub.nodes.outbox().drop_ends_of(&thread, true);
    changed(&hub, &node, &thread, 4, "the-wakes.md").await;
    marks(&hub, &node, &thread, 5, done()).await;
    preps(&hub).await;
    gate.release();
    let start = node.started(&thread, 2).await;
    hub.nodes.outbox().drop_ends_of(&thread, false);
    assert_eq!(hub.transcripts.view(&thread).unwrap().told_seq, 5, "accounted for as it was handed");
    tell(&hub, Msg::Mark { thread: thread.clone(), seq: 5, mark: done() });
    node.caught_up(&hub).await;
    let row = row_of(&hub, &thread).await;
    assert_eq!((row.turn.as_ref(), row.settlement.as_ref()), (Some(&turn), None), "it runs on, nothing told of it yet");

    node.answers(&hub, &start, None);
    marks(&hub, &node, &thread, 6, begun()).await;
    changed(&hub, &node, &thread, 7, "its-own.md").await;
    marks(&hub, &node, &thread, 8, done()).await;
    within("its own end ends it", || async { row_of(&hub, &thread).await.last_turn.filter(|last| last.turn == turn) }).await;
    let settled = row_of(&hub, &thread).await.settlement.expect("what it left behind is told");
    assert_eq!((settled.turn.as_ref(), settled.changed_files), (Some(&turn), vec!["its-own.md".to_owned()]));
    stopped(hub, dir).await;
}

/// Piece `seq` of `thread`: what its turn changed, the file `path`.
async fn changed(hub: &crate::Hub, node: &StandIn, thread: &ThreadId, seq: u64, path: &str) {
    let entry = serde_json::from_value(serde_json::json!({ "kind": "changes", "summary": "Changed 1 file", "restore_point": "rp_1", "files": [{ "path": path, "status": "M" }] })).unwrap();
    let piece = wire::EntryFrame { thread: thread.clone(), seq, at: hub.record.now(), block: seq, open: false, entry: Some(entry), detail: None, turn: None, ask: None, retract: false };
    assert!(matches!(hub.transcripts.take(&node.node, &piece), crate::transcripts::Taken::Next), "piece {seq} is next");
    hub.transcripts.write(&node.node, piece).await;
    hub.transcripts.flush().await;
}

/// An idle compaction given up for one that never began, a message let in
/// behind it, runs after all: its end, found by a reconcile before its marks
/// are taken, is no wake's. Taken for one, its start would hold it again with
/// no end left to come, and the message behind it until its deadline.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_compaction_let_go_that_ran_is_never_taken_for_a_wake_ahead() {
    let (hub, owner, dir) = hub_that_runs_in("let-go-idle", "claude-code").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let (thread, at) = idle_after_a_turn(&hub, &owner, &node, "Let go, idle").await;
    hub.compact_standalone(&thread, at, None);
    node.started(&thread, 2).await;
    let compact = node.last_start(&thread).unwrap();
    node.answers(&hub, &compact.id, None);
    node.caught_up(&hub).await;
    say(&hub, &owner, &thread, "Second").await;
    node.caught_up(&hub).await;
    let gate = dispatch::prep_gate::hold(&thread);
    tell(&hub, Msg::CompactDue { thread: thread.clone(), message: compact.message.id.clone() });
    reading(&gate, 1).await;
    assert_eq!(last_handed(&hub, &thread), "", "the premise: let go at its deadline");
    // The reconcile is taken between its pieces and their marks.
    let release = hub.pause_runner().await;
    tell(&hub, Msg::Reconcile { node: None, conn: None });
    marks(&hub, &node, &thread, 3, begun()).await;
    marks(&hub, &node, &thread, 4, done()).await;
    let _ = release.send(());
    preps(&hub).await;
    gate.release();
    node.started(&thread, 3).await;
    let start = node.last_start(&thread).unwrap();
    assert!(start.compact.is_none() && start.message.text.contains("Second"), "its message is handed: {}", start.message.text);
    stopped(hub, dir).await;
}

/// A message put back to run again after a passing fault waits as any other:
/// a wake's end never ends the turn it runs again in.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_wakes_end_never_ends_the_turn_a_message_put_back_runs_again_in() {
    let (hub, owner, dir) = hub_that_runs("wake-ahead-put-back").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let (thread, _) = idle_after_a_turn(&hub, &owner, &node, "Put back").await;
    say(&hub, &owner, &thread, "Second").await;
    let start = node.started(&thread, 2).await;
    node.answers(&hub, &start, None);
    marks(&hub, &node, &thread, 3, begun()).await;
    node.caught_up(&hub).await;
    let gate = dispatch::prep_gate::hold(&thread);
    marks(&hub, &node, &thread, 4, failed_on("502 Bad Gateway")).await;
    reading(&gate, 1).await;
    let row = row_of(&hub, &thread).await;
    assert_eq!((row.state, heads(&row)), (ThreadState::Running, vec!["Second"]), "the premise: put back");
    let turn = row.turn.expect("run again");
    marks(&hub, &node, &thread, 5, begun()).await;
    preps(&hub).await;
    gate.release();
    node.caught_up(&hub).await;
    assert_eq!(node.starts(&thread).len(), 2, "it waits while the wake is open");
    marks(&hub, &node, &thread, 6, done()).await;
    node.started(&thread, 3).await;
    let start = node.last_start(&thread).unwrap();
    assert_eq!((start.turn_id().as_ref(), start.message.text.as_str()), (Some(&turn), "Second"), "in the turn it runs again in");
    stopped(hub, dir).await;
}

/// The record is told what a turn takes before a compaction goes ahead of it:
/// a wake come between the two, as it ends, never ends that turn either.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_wakes_end_never_ends_the_turn_compacted_before_its_message() {
    let (hub, owner, dir) = hub_that_runs_in("wake-ahead-compacted", "claude-code").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let (thread, compact) = compacting_thread(&hub, &owner, &node, "Compacted first").await;
    node.answers(&hub, &compact.id, None);
    marks(&hub, &node, &thread, 3, begun()).await;
    node.caught_up(&hub).await;
    let row = row_of(&hub, &thread).await;
    assert!(row.turn_message.is_some() && row.turn_message.as_ref() == row.queued.first().map(|message| &message.id), "the premise: said to take what waits still: {row:?}");
    let turn = row.turn.expect("it runs");
    let gate = dispatch::prep_gate::hold(&thread);
    // The compaction's own end, then the wake.
    marks(&hub, &node, &thread, 4, done()).await;
    reading(&gate, 1).await;
    marks(&hub, &node, &thread, 5, begun()).await;
    preps(&hub).await;
    gate.release();
    node.caught_up(&hub).await;
    assert_eq!(node.starts(&thread).len(), 2, "it waits while the wake is open");
    marks(&hub, &node, &thread, 6, done()).await;
    node.started(&thread, 3).await;
    let start = node.last_start(&thread).unwrap();
    assert_eq!(start.turn_id().as_ref(), Some(&turn), "in the turn it was let in for");
    assert!(start.compact.is_none() && start.message.text.contains("Where were we?"), "{}", start.message.text);
    // The record was told it runs once, as the compaction went ahead of it:
    // it knew what the turn takes, so nothing was said beside that since.
    use pill_record::RecordStore as _;
    let row = pill_proto::RowRef::new(RowKind::Thread, thread.as_str());
    let told = hub.record.read(move |store| store.events_of(&row, EventKind::TurnRunning)).await.unwrap();
    let of_it: Vec<_> = told.iter().filter(|event| event.detail["turn"] == turn.as_str()).map(|event| &event.detail).collect();
    assert_eq!(of_it.len(), 1, "{of_it:?}");
    stopped(hub, dir).await;
}

/// A wake that failed as the lease it ran on lapsed on its node: that lease
/// is dropped before the message behind it is handed, which is leased one
/// afresh, never handed the lapsed one. However the hub learns of that end:
/// told of it, found by a reconcile, or as the message's own turn, prepared
/// as it was written, is about to be handed. One whose end names an older
/// token than its node holds now lapsed on that one: the newer lease stays.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_wake_failed_on_a_lapsed_lease_drops_it_before_the_turn_behind_it() {
    let (url, asked) = a_broker().await;
    let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
    let (hub, owner, dir) = hub_that_runs_with("wake-ahead-lapsed", "antigravity", clock, |config| {
        config.antigravity_grant_broker = Some(crate::grant_broker::BrokerSettings { url, key: None });
    })
    .await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let leases = || asked.lock().unwrap().len();
    let (held, older) = (Some("ya29.one"), Some("ya29.before"));
    for (how, error, ran_on, afresh) in [
        ("told", LAPSED, None, 1),
        ("reconciled", LAPSED, None, 1),
        ("handed", LAPSED, None, 1),
        ("reconciled", LAPSED, held, 1),
        ("handed", LAPSED, held, 1),
        ("told", LAPSED, older, 0),
        ("reconciled", LAPSED, older, 0),
        ("handed", LAPSED, older, 0),
        ("told", "400: This model requires adaptive thinking.", None, 0),
    ] {
        let what = format!("{how}, ran on {ran_on:?}: {error}");
        let (thread, turn, gate) = woken_ahead(&hub, &owner, &node, &what).await;
        let before = leases();
        assert!(before > 0, "the premise: {what}: its node holds a lease");
        let untold = matches!(how, "reconciled" | "handed");
        hub.nodes.outbox().drop_ends_of(&thread, untold);
        if how != "handed" {
            gate.release();
            node.caught_up(&hub).await;
        }
        marks(&hub, &node, &thread, 4, failed_running_on(error, ran_on)).await;
        match how {
            "reconciled" => reconciled(&hub, || tell(&hub, Msg::Reconcile { node: None, conn: None })).await,
            "handed" => {
                preps(&hub).await;
                gate.release();
            }
            _ => {}
        }
        node.started(&thread, 2).await;
        hub.nodes.outbox().drop_ends_of(&thread, false);
        assert_eq!(leases() - before, afresh, "{what}: leased afresh only where the lease its node holds lapsed");
        runs_second(&hub, &node, &thread, &turn, 5, &what).await;
    }
    stopped(hub, dir).await;
}

/// The running turn's own end, never told and found by a reconcile, says as
/// much of the lease it lapsed on: that one is dropped before the turn runs
/// again, a newer one its node holds by then is not.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_lapsed_on_its_lease_drops_it_though_its_end_was_missed() {
    let (url, asked) = a_broker().await;
    let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
    let (hub, owner, dir) = hub_that_runs_with("lapsed-untold", "antigravity", clock, |config| {
        config.antigravity_grant_broker = Some(crate::grant_broker::BrokerSettings { url, key: None });
    })
    .await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    for (ran_on, afresh) in [(None, 1), (Some("ya29.one"), 1), (Some("ya29.before"), 0)] {
        let what = format!("ran on {ran_on:?}");
        let (thread, _) = idle_after_a_turn(&hub, &owner, &node, &what).await;
        say(&hub, &owner, &thread, "Second").await;
        let start = node.started(&thread, 2).await;
        node.answers(&hub, &start, None);
        marks(&hub, &node, &thread, 3, begun()).await;
        node.caught_up(&hub).await;
        let before = asked.lock().unwrap().len();
        assert!(before > 0, "the premise: {what}: its node holds a lease");
        hub.nodes.outbox().drop_ends_of(&thread, true);
        marks(&hub, &node, &thread, 4, failed_running_on(LAPSED, ran_on)).await;
        reconciled(&hub, || tell(&hub, Msg::Reconcile { node: None, conn: None })).await;
        let again = node.started(&thread, 3).await;
        hub.nodes.outbox().drop_ends_of(&thread, false);
        assert_eq!(asked.lock().unwrap().len() - before, afresh, "{what}: leased afresh only where the lease its node holds lapsed");
        node.answers(&hub, &again, None);
        marks(&hub, &node, &thread, 5, begun()).await;
        marks(&hub, &node, &thread, 6, done()).await;
        within("it is over", || async { row_of(&hub, &thread).await.turn.is_none().then_some(()) }).await;
        assert_eq!(node.told(&thread), ["start first", "start Second", "start Second"], "{what}: run again with its message");
    }
    stopped(hub, dir).await;
}

/// A hub restarted while the wake runs, whose end is written before its node
/// is back, still hands the message in the turn it was let in for.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_wakes_end_over_a_restart_never_ends_the_turn_let_in_behind_it() {
    let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
    let (hub, owner, dir) = hub_that_runs_with("wake-ahead-restart", "a-harness", clock.clone(), |_| {}).await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let (thread, turn, gate) = woken_ahead(&hub, &owner, &node, "Restarted").await;
    gate.release();
    node.caught_up(&hub).await;
    let config = (*hub.config).clone();
    hub.stop().await;
    let hub = crate::Hub::start(config, clock).await.unwrap();
    hub.settle().await;
    marks(&hub, &node, &thread, 4, done()).await;
    let node = StandIn::attach(&hub, node.node.clone(), 2);
    node.started(&thread, 1).await;
    assert_eq!(node.told(&thread), ["start Second"]);
    assert_eq!(node.last_start(&thread).unwrap().turn_id().as_ref(), Some(&turn), "in the turn it was let in for");
    stopped(hub, dir).await;
}

/// A pickup kept on disk for an earlier turn says nothing of the one let in:
/// a wake's end ends that one no more than any other.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_wakes_end_minds_no_pickup_kept_for_an_earlier_turn() {
    let (hub, owner, dir) = hub_that_runs("wake-ahead-stale-pickup").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let (thread, turn, gate) = woken_ahead(&hub, &owner, &node, "An earlier pickup").await;
    gate.release();
    node.caught_up(&hub).await;
    let earlier = row_of(&hub, &thread).await.last_turn.expect("it ran one").turn;
    let pending = crate::transcripts::PendingRecovery { turn: earlier.to_string(), seq: 2, held: true, ..Default::default() };
    hub.transcripts.set_durable(&thread, Meta::PendingRecovery(Some(Box::new(pending)))).await;
    marks(&hub, &node, &thread, 4, done()).await;
    runs_second(&hub, &node, &thread, &turn, 5, "an earlier turn's pickup").await;
    stopped(hub, dir).await;
}

/// A refusal of the wake goes with its end though that is found by a
/// reconcile, its mark never told, before the message behind it is handed. One
/// of a turn begun after that end stands.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_wakes_untold_end_lets_go_of_its_own_refusal_alone() {
    let (hub, owner, dir) = hub_that_runs("wake-ahead-refused").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    for (from, own) in [(3, true), (4, false)] {
        let what = format!("Refused from {from}");
        let (thread, turn, gate) = woken_ahead(&hub, &owner, &node, &what).await;
        hub.nodes.outbox().drop_ends_of(&thread, true);
        gate.release();
        node.caught_up(&hub).await;
        marks(&hub, &node, &thread, 4, done()).await;
        preps(&hub).await;
        hub.tokens.refuse_node_turn(&thread, from);
        assert!(hub.tokens.is_refused_running(&thread), "the premise: {what}");
        let gate = dispatch::prep_gate::hold(&thread);
        reconciled(&hub, || tell(&hub, Msg::Reconcile { node: None, conn: None })).await;
        reading(&gate, 1).await;
        assert_eq!(hub.tokens.is_refused_running(&thread), !own, "{what}");
        gate.release();
        hub.nodes.outbox().drop_ends_of(&thread, false);
        runs_second(&hub, &node, &thread, &turn, 5, &what).await;
    }
    stopped(hub, dir).await;
}

/// The rule itself: a turn let in for a message that still waits, what was
/// last handed not saying it went, whether the record was told it takes that
/// one or not. Never one its node or its parent's harness began, which is no
/// one's, nor one an older hub handed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_a_turn_whose_message_still_waits_unsent_was_never_handed() {
    use super::super::lifecycle::never_handed;
    let (hub, owner, dir) = hub_that_runs("never-handed").await;
    let node = StandIn::connect(&hub, &owner, 1).await;
    let (thread, turn, gate) = woken_ahead(&hub, &owner, &node, "The rule").await;
    let (row, view) = (row_of(&hub, &thread).await, hub.transcripts.view(&thread).unwrap());
    let message = row.queued[0].id.clone();
    let sent = |sent: String| ThreadView { sent, ..view.clone() };
    assert!(sent_parts(&view.sent).0.is_some_and(|of| of != turn.as_str()), "the premise: an earlier turn's: {}", view.sent);
    assert!(never_handed(&row, &view));
    assert!(never_handed(&Thread { turn_unsaid: false, ..row.clone() }, &sent(String::new())), "said to take none, on a sandbox's link");
    assert!(never_handed(&Thread { turn_unsaid: false, turn_message: Some(message.clone()), ..row.clone() }, &sent(String::new())), "told to the record, a compaction gone ahead of it");
    for (what, row, view) in [
        ("handed", row.clone(), sent(sent_value(Some(&turn), &message))),
        ("handed by a hub that kept no turn with it", row.clone(), sent(message.clone())),
        ("a compaction handed ahead of it", row.clone(), sent(sent_value(Some(&turn), "compact-1"))),
        ("told to the record, and out of the queue", Thread { turn_message: Some("another".into()), ..row.clone() }, view.clone()),
        ("begun by its node, or its parent's harness", Thread { turn_by: None, ..row.clone() }, view.clone()),
        ("nothing waits", Thread { queued: Vec::new(), ..row.clone() }, view.clone()),
        ("not running", Thread { state: ThreadState::Queued, ..row.clone() }, view.clone()),
    ] {
        assert!(!never_handed(&row, &view), "{what}");
    }
    gate.release();
    stopped(hub, dir).await;
}
