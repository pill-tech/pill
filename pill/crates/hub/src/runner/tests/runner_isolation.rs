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
        row.last_turn = Some(pill_proto::TurnOver { turn, how: HowEnded::Failed, reason: Some("429 Too Many Requests".into()), at: id.made_at() });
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

/// A node said hello on `conn`, saying no turn of its is live.
fn node_up(node: &NodeId, conn: u64) -> Msg {
    Msg::NodeUp {
        node: node.clone(),
        conn,
        live: Some(Vec::new()),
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
    tell(&hub, node_up(&a, 1));
    let pa = ask_probe(&hub);
    tell(&hub, node_up(&a, 2));
    let pb = ask_probe(&hub);
    tell(&hub, node_up(&b, 3));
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
    tell(&hub, node_up(&a, 1));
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
        let mut hello = node_up(&self.node, conn);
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
/// the shared record [`Runner::given_leave`] waited on) is answered while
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
    let reported = pill_proto::command::NodeReported { node: pooled.clone(), os: "Ubuntu 24.04".into(), sandbox: Some(pool), capacity: None, threads_dir: None };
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

/// Where a slow start's time went is one line, each step from when the
/// runner took the turn up; a quick one says nothing.
#[test]
fn a_slow_start_says_where_its_time_went() {
    let id = thread_id(9);
    let mut hops = TurnHops::new(Some("trn_1"), 700);
    hops.set(Hop::Prepared, 40);
    hops.set(Hop::Placed, 60);
    hops.set(Hop::Sent, 70);
    assert_eq!(hops.slow(&id), None, "under a second in all");
    hops.set(Hop::Applied, 900);
    hops.set(Hop::QueuedSent, 950);
    assert_eq!(hops.slow(&id).unwrap(), format!("pill-hub: slow turn start: thread={id} turn=trn_1 taken_up_ms=700 preps=0 prepared_ms=40 lease_asked_ms=- leased_ms=- placed_ms=60 sent_ms=70 applied_ms=900 queued_sent_ms=950"));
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
    let here = dir.join("plugin");
    std::fs::create_dir_all(&here).unwrap();
    let program = here.join("pill-sandbox-mock");
    std::fs::write(&program, PROGRAM).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    owner_does(hub, owner, "sandbox_provider.add", serde_json::json!({ "kind": "custom", "plugin": program, "name": "Mock Cloud", "fields": {}, "capabilities": { "endpoint": true, "resume": true } })).await;
    let provider = hub.record.read(|store| store.find::<Workspace>(WORKSPACE_KEY)).await.unwrap().unwrap().sandbox_providers[0].id.clone();
    (format!("sandbox:{provider}"), here.join("refuse"))
}

/// `thread`'s turn waits for its cloud sandbox to be made.
#[cfg(unix)]
async fn waits_for_its_sandbox(hub: &crate::Hub, thread: &ThreadId) {
    within("its sandbox is being made", || async { row_of(hub, thread).await.sandbox_status.map(drop) }).await;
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
    // The row moved under it: read again, then placed.
    reading(&gate, 2).await;
    gate.let_one_by();
    tokio::time::timeout(SOON, reached.notified()).await.expect("its turn is placed");
    owner_does(&hub, &owner, "node.pause", serde_json::json!({ "node": first.node })).await;
    go.notify_one();
    reading(&gate, 3).await;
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
        piece(1, TurnMark::Started { harness: None, model: None, member: false, grant: None }),
        piece(2, TurnMark::Ended { outcome: TurnOutcome::Interrupted, error: None, how: None, grant: None, prompt_persisted: false }),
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
    let mark = TurnMark::Started { harness: None, model: None, member: false, grant: None };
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

/// `itm_01MAGPJX00J6BJY9TABT2JWGJR`: a move's event frees a thread of the
/// machine it lived on, where it last ran noted first for one from before
/// that was kept. Taken up only after the thread was placed again (its row
/// names the machine it is noted on), it takes nothing back; nor does one
/// that let go of no machine (`node: false`).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_moves_let_go_frees_a_thread_unless_it_was_placed_again_since() {
    use crate::transcripts::Host;
    let (hub, _owner, dir, _) = hub_with_threads("let-go", 1).await;
    let thread = hub.record.read(|store| Ok(store.all::<Thread>()?.into_iter().find(|row| row.title == "Isolated 0").expect("its thread").id)).await.unwrap();
    let lives = node('A');
    hub.transcripts.set(&thread, Meta::Node(lives.clone()));
    let names = |node: Option<&NodeId>| {
        let raw = rusqlite::Connection::open(hub.config.record_path()).unwrap();
        raw.busy_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(raw.execute("UPDATE r_thread SET body = json_set(body, '$.node', ?1) WHERE id = ?2", rusqlite::params![node.map(NodeId::as_str), thread.as_str()]).unwrap(), 1);
    };
    let moved = |node: bool| {
        let detail = serde_json::json!({ "let_go": [{ "thread": thread, "node": node, "target": true, "paths": 0 }] });
        let row = pill_proto::RowRef::new(RowKind::Thread, thread.as_str());
        tell(&hub, Msg::Events(vec![Event { seq: 1, rev: hub.record.revision(), at: 0, actor: Actor::Hub, cause: Cause::Tick, kind: EventKind::ThreadMoved, row, detail }]));
    };
    let view = || hub.transcripts.view(&thread).unwrap();
    assert_eq!((view().node, view().last_host), (Some(lives.clone()), None), "the premise: a thread from before `last_host`");

    // Placed again since: its row names the machine too.
    names(Some(&lives));
    moved(true);
    hub.settle().await;
    assert_eq!(view().node, Some(lives.clone()), "placed again since the move");
    // No machine let go of.
    names(None);
    moved(false);
    hub.settle().await;
    assert_eq!(view().node, Some(lives.clone()), "only a target or folders were let go of");

    moved(true);
    hub.settle().await;
    assert_eq!((view().node, view().last_host), (None, Some(Host::Node(lives.clone()))));
    assert!(view().host_changed(&Host::Node(node('B'))), "its next machine makes it, its conversation carried");
    hub.stop().await;
    let _ = std::fs::remove_dir_all(&dir);
}

/// A turn stopped as it was being prepared, its thread noted on an
/// Agent-Managed server: the server is sent the stop only where it takes the
/// thread's work. It does not for one that moved out of its project (then
/// let go of, once the row names no machine), nor where the record could not
/// be read (then nothing is let go of).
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
    for (n, (project, named, read, told, noted)) in [(&shop, false, true, true, true), (&other, false, true, false, false), (&other, true, true, false, true), (&shop, false, false, false, true)].into_iter().enumerate() {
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
        if leaves {
            owner_does(&hub, &owner, "thread.move", serde_json::json!({ "thread": thread, "project": other })).await;
        }
        go.notify_one();
        server.caught_up(&hub).await;
        assert_eq!(server.starts(&thread).len(), if leaves { 1 } else { 2 }, "leaves: {leaves}");
        assert_eq!(hub.transcripts.view(&thread).unwrap().node.is_none(), leaves);
    }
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

// ------------------ a compaction over, its message's turn being prepared

/// `node` writes piece `seq` of `thread`: a turn of it begun, or ended.
async fn marks(hub: &crate::Hub, node: &StandIn, thread: &ThreadId, seq: u64, mark: TurnMark) {
    let piece = wire::EntryFrame { thread: thread.clone(), seq, at: hub.record.now(), block: seq, open: false, entry: None, detail: None, turn: Some(mark), ask: None, retract: false };
    assert!(matches!(hub.transcripts.take(&node.node, &piece), crate::transcripts::Taken::Next), "piece {seq} is next");
    hub.transcripts.write(&node.node, piece).await;
    hub.transcripts.flush().await;
}

fn begun() -> TurnMark {
    TurnMark::Started { harness: None, model: None, member: false, grant: None }
}

fn done() -> TurnMark {
    TurnMark::Ended { outcome: TurnOutcome::Completed, error: None, how: None, grant: None, prompt_persisted: false }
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
    let last = within("its first turn is over", || async { row_of(hub, &thread).await.last_turn }).await;
    hub.settle().await;
    (thread, last.at)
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
    marks(&hub, &node, &thread, 2, TurnMark::Ended { outcome: TurnOutcome::Interrupted, error: None, how: None, grant: None, prompt_persisted: false }).await;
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
        let approve = ContactApprove { request, access: AccessChoice::preset(Tier::Trusted), runs_at: Some(RunsAt::Place(place.clone())), name: Some(name.into()), contact: None, confirm_preapproval: false, messages: Vec::new(), change_access: false };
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
    node.started(&talks.mine, before + 3).await;
    let told = context(&talks.mine);
    assert!(told.contains(crate::assistant_pulse::DELTA_HEAD) && told.contains("make it ten"), "{told}");
    assert!(!told.contains("leaves at nine"), "{told}");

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
    let started = || TurnMark::Started { harness: None, model: None, member: false, grant: None };
    let ended = |outcome, how, error: Option<&str>| TurnMark::Ended { outcome, error: error.map(str::to_owned), how: Some(how), grant: None, prompt_persisted: false };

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
