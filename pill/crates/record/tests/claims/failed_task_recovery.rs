//! Failed-task and stuck-item recovery (Slice 1): a check-in whose turn
//! failed never holds the next one back, a failed turn is no claim
//! activity, a dead claim (its thread's last turn failed) is taken back
//! soon after, a worker failing with claims is news for Hive, and the
//! digest names failed claims, stuck items and items needing recovery
//! ahead of everything they could be buried behind.
//!
//! Run with `cargo nextest run -p pill-record --test claims failed_task_recovery::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::{CheckInRetention, RecordStore, SqliteStore, CHECK_IN, CHECK_IN_IDLE_GRACE, DIGEST_HEAD, EVENT_COALESCE_MS, TOLD};

const OVERLOADED: &str = "the provider answered 529: overloaded";

fn thread_row(w: &World, id: &ThreadId) -> Thread {
    w.store.find::<Thread>(id.as_str()).unwrap().unwrap()
}

fn project_row(w: &World, project: &ProjectId) -> Project {
    w.store.find::<Project>(project.as_str()).unwrap().unwrap()
}

/// A launch project: an outcome, its workhorse and its Hive.
fn launch(w: &mut World) -> (ProjectId, OutcomeId, RoleId, ThreadId) {
    let project = w.project("Spring launch");
    let outcome = w.outcome(&project, "The press kit");
    let workhorse = w.project_role(&project, ProjectRole::Workhorse);
    let hive = w.hive(&project);
    (project, outcome, workhorse, hive)
}

/// An item held for `role` that the hub never starts on its own.
fn held_for(outcome: &OutcomeId, title: &str, role: &RoleId) -> ItemFile {
    let mut file = item_under(outcome, title);
    file.holder = Some(Holder::Agent { role: Some(role.clone()) });
    file.auto_dispatch = Some(false);
    file
}

/// Every message waiting in the project's threads taken, as a turn would.
fn drain(w: &mut World, project: &ProjectId) {
    let threads: Vec<Thread> = w.store.all::<Thread>().unwrap().into_iter().filter(|t| t.project.as_ref() == Some(project)).collect();
    for thread in threads {
        for message in &thread.queued {
            w.ok(w.member(), Command::ThreadQueuedCancel(QueuedOne { thread: thread.id.clone(), message: message.id.clone() }));
        }
    }
}

/// The project's hidden check-ins, oldest first.
fn check_ins(w: &World, project: &ProjectId) -> Vec<Thread> {
    let mut all: Vec<Thread> = w
        .store
        .all::<Thread>()
        .unwrap()
        .into_iter()
        .filter(|t| t.project.as_ref() == Some(project) && matches!(&t.origin, ThreadOrigin::Hub { why, .. } if why == CHECK_IN))
        .collect();
    all.sort_by_key(|t| t.created_rev);
    all
}

/// Starts a thread's turn and hands it what waits in its queue.
fn run(w: &mut World, thread: &ThreadId) {
    let started = w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    assert_eq!(started.output, Output::Started, "{:?}", started.output);
    for message in thread_row(w, thread).queued {
        w.hub(Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: message.id })).unwrap();
    }
}

/// Ends a thread's running turn `how`, failed ones for [`OVERLOADED`].
fn end(w: &mut World, thread: &ThreadId, how: HowEnded) -> Applied {
    let turn = thread_row(w, thread).turn;
    let reason = (how != HowEnded::Completed).then(|| OVERLOADED.to_owned());
    w.hub(Command::HubTurnEnd(TurnEnd { thread: thread.clone(), turn, how, reason })).unwrap()
}

/// What the runner puts back at the head of a thread's queue as its turn
/// fails (`failed`), as lines the hub told it.
fn put_back(w: &mut World, thread: &ThreadId, lines: &[&str]) {
    let text: String = lines.iter().map(|l| format!("\n- {l}")).collect();
    w.hub(Command::HubSteerFolded(SteerFolded { front: true, failed: true, ..SteerFolded::plain(thread.clone(), format!("What happened:{text}"), Actor::Hub, Vec::new(), None) }))
        .unwrap();
}

/// A worker thread of `role` that claims `item` for two days.
fn worker_claims(w: &mut World, project: &ProjectId, role: &RoleId, item: &ItemId) -> ThreadId {
    let worker = w.thread_in(project, role, "Worker");
    w.ok(World::agent(&worker), Command::ItemClaim(ItemClaim { item: item.clone(), thread: None, lease: 50 * HOUR }));
    worker
}

/// A worker's turn that fails, as an outage fails it.
fn fails(w: &mut World, worker: &ThreadId) -> Applied {
    run(w, worker);
    end(w, worker, HowEnded::Failed)
}

/// The digest's line of one section, its label taken off.
fn section<'a>(text: &'a str, label: &str) -> &'a str {
    text.lines().find_map(|l| l.strip_prefix(&format!("  {label}: "))).unwrap_or_else(|| panic!("no `{label}` in {text}"))
}

// ------------------------------------------------------ (1) check-in deadlock

/// A check-in whose turn failed with what it was told put back in its
/// queue is no check-in under way: the schedule's next one opens fresh
/// beside it rather than coalescing into it for ever, and what Hive is told
/// meanwhile goes to a fresh check-in, never into a failed one.
#[test]
fn a_failed_check_in_never_holds_the_next_one_back() {
    let mut w = World::new();
    let (project, outcome, workhorse, _) = launch(&mut w);
    // Work in the project, so the schedule checks in with it.
    let (item, _) = w.file(w.member(), held_for(&outcome, "Shoot the photos", &workhorse));
    drain(&mut w, &project);
    w.pass(10 * MINUTE);
    w.tick();
    let failed = project_row(&w, &project).check_in.expect("a periodic check-in opened");
    run(&mut w, &failed);
    end(&mut w, &failed, HowEnded::Failed);
    put_back(&mut w, &failed, &["The venue cancelled the launch night"]);
    let row = thread_row(&w, &failed);
    assert!(matches!(row.state, ThreadState::Warm | ThreadState::Asleep) && !row.queued.is_empty(), "{row:?}");

    // The schedule's next check-in opens afresh, never coalesced into the
    // failed one, and with its digest.
    w.pass(10 * MINUTE);
    w.tick();
    let next = project_row(&w, &project).check_in.unwrap();
    assert_ne!(next, failed, "a fresh periodic check-in opened");
    let digest = thread_row(&w, &next).queued.iter().find(|m| m.id.starts_with(TOLD)).map(|m| m.text.clone()).unwrap_or_default();
    assert!(digest.contains(DIGEST_HEAD), "{digest}");
    // The failed one is retired as the next opens: archived, its queue
    // emptied, so nothing reruns its stale digest once capacity returns;
    // what it was told goes on in the fresh one.
    let retired = thread_row(&w, &failed);
    assert_eq!(retired.state, ThreadState::Archived, "{retired:?}");
    assert!(retired.queued.is_empty(), "{:?}", retired.queued);
    assert!(digest.contains("The venue cancelled the launch night"), "carried on: {digest}");

    // That one fails in turn: a worker failing with a claim is told to
    // Hive in a fresh check-in, never folded into the failed one.
    run(&mut w, &next);
    end(&mut w, &next, HowEnded::Failed);
    put_back(&mut w, &next, &["The caterer wants a deposit"]);
    let worker = worker_claims(&mut w, &project, &workhorse, &item);
    let told = fails(&mut w, &worker);
    let hive_told = events_of(&told.events, EventKind::HiveTold);
    assert_eq!(hive_told.len(), 1, "{:?}", told.events);
    let fresh = project_row(&w, &project).check_in.unwrap();
    assert!(fresh != failed && fresh != next, "a fresh check-in");
    assert_eq!(hive_told[0].detail["thread"], fresh.as_str(), "never into a failed check-in");
    assert_eq!(thread_row(&w, &next).state, ThreadState::Archived, "superseded in the same command");
    let told: String = thread_row(&w, &fresh).queued.iter().map(|m| m.text.clone()).collect::<Vec<_>>().join("\n");
    assert!(told.contains("The caterer wants a deposit"), "{told}");
    // Three at least: the two failed and the fresh one (ready work may open
    // its own beside them).
    assert!(check_ins(&w, &project).len() >= 3);
}

/// A failed check-in told more since ages from its failed turn, not from
/// what was put in its queue after: archived once its grace is past, and
/// what it waited with goes on to a fresh check-in.
#[test]
fn a_failed_check_in_ages_from_its_failure_not_from_what_it_is_told() {
    let mut w = World::with(SqliteStore::in_memory().expect("an in-memory store opens").with_check_in_sweep_ms(0).with_check_in_retention(CheckInRetention::default()));
    let (project, outcome, workhorse, _) = launch(&mut w);
    // Work in the project, so the schedule checks in with it.
    w.file(w.member(), held_for(&outcome, "Shoot the photos", &workhorse));
    drain(&mut w, &project);
    w.pass(10 * MINUTE);
    w.tick();
    let failed = project_row(&w, &project).check_in.expect("a periodic check-in opened");
    // No more scheduled check-ins: only the sweep acts from here.
    w.ok(w.member(), Command::ProjectSetHiveHeartbeat(ProjectSetHiveHeartbeat { project: project.clone(), minutes: Some(0), skip_when_inactive: None }));
    run(&mut w, &failed);
    end(&mut w, &failed, HowEnded::Failed);
    put_back(&mut w, &failed, &["The venue cancelled the launch night"]);
    w.pass(CHECK_IN_IDLE_GRACE / 2);
    w.tick();
    // Told again halfway through its grace.
    put_back(&mut w, &failed, &["The caterer wants a deposit"]);
    w.pass(CHECK_IN_IDLE_GRACE / 2);
    let events = w.tick();
    let archived: Vec<&Event> = events_of(&events, EventKind::ThreadArchived).into_iter().filter(|e| e.row.id == failed.as_str()).collect();
    assert_eq!(archived.len(), 1, "archived a grace after its failure: {events:?}");
    assert_eq!(thread_row(&w, &failed).state, ThreadState::Archived);
    let live = check_ins(&w, &project).into_iter().rev().find(|t| t.state != ThreadState::Archived).expect("a fresh check-in is told what waited");
    let told: String = live.queued.iter().map(|m| m.text.clone()).collect::<Vec<_>>().join("\n");
    assert!(told.contains("The venue cancelled the launch night") && told.contains("The caterer wants a deposit"), "{told}");
}

// --------------------------------------------- (2) a failed turn is no activity

/// A worker's turn that failed is no word on its claim: the claim's idle
/// clock runs on from its last real activity, and the digest says so.
#[test]
fn a_failed_turn_never_resets_the_idle_clock() {
    let mut w = World::new();
    let (project, outcome, workhorse, _) = launch(&mut w);
    let (item, _) = w.file(w.member(), held_for(&outcome, "Slow task", &workhorse));
    let worker = worker_claims(&mut w, &project, &workhorse, &item);
    let claimed = w.item(&item).claim.unwrap().claimed_at;
    w.pass(3 * HOUR);
    fails(&mut w, &worker);
    let claim = w.item(&item).claim.unwrap();
    assert!(claim.active_at.is_none_or(|at| Some(at) <= claimed), "a failed turn is no activity: {claim:?}");
    let (digest, _) = w.store.check_in_digest(&project, w.now, None, Some(&pill_record::ReadGate::open())).unwrap();
    let stalled = digest.stalled.iter().find(|s| s.item == item).expect("named");
    assert!(stalled.failed && stalled.idle_ms.is_some_and(|ms| ms >= 3 * HOUR), "{stalled:?}");

    // A turn that completes is activity again.
    run(&mut w, &worker);
    end(&mut w, &worker, HowEnded::Completed);
    let claim = w.item(&item).claim.unwrap();
    assert_eq!(claim.active_at, Some(w.now), "{claim:?}");
}

// ------------------------------------------------ (3) a dead claim taken back

/// A claim whose thread's last turn failed is taken back
/// `failed_reclaim_mins` (30 by default) after the failure, however fresh
/// the claim; Hive is told why, the item and its event only that it failed,
/// and the hub does not start it again. A
/// healthy claim beside it keeps the idle timers.
#[test]
fn a_dead_claim_is_taken_back_soon_after_its_thread_failed() {
    let mut w = World::new();
    let (project, outcome, workhorse, _) = launch(&mut w);
    assert_eq!(project_row(&w, &project).check_in_policy.failed_reclaim_mins(), DEFAULT_FAILED_RECLAIM_MINS);
    let (dead, _) = w.file(w.member(), held_for(&outcome, "Dead task", &workhorse));
    let (alive, _) = w.file(w.member(), held_for(&outcome, "Live task", &workhorse));
    let worker = worker_claims(&mut w, &project, &workhorse, &dead);
    let healthy = worker_claims(&mut w, &project, &workhorse, &alive);
    run(&mut w, &healthy);
    end(&mut w, &healthy, HowEnded::Completed);
    w.pass(MINUTE);
    fails(&mut w, &worker);

    w.pass(29 * MINUTE);
    let ticked = w.tick();
    assert!(events_of(&ticked, EventKind::ItemClaimReclaimed).is_empty(), "not yet");
    assert!(w.item(&dead).claim.is_some());

    w.pass(2 * MINUTE);
    let ticked = w.tick();
    let reclaimed = events_of(&ticked, EventKind::ItemClaimReclaimed);
    assert_eq!(reclaimed.len(), 1, "{:?}", ticked.iter().map(|e| e.kind).collect::<Vec<_>>());
    assert_eq!(reclaimed[0].row.id, dead.as_str());
    assert!(reclaimed[0].detail["failed_ms"].as_i64().is_some_and(|ms| ms >= 30 * MINUTE), "{}", reclaimed[0].detail);
    assert!(!reclaimed[0].detail.to_string().contains(OVERLOADED), "that it failed and which turn, never why: {}", reclaimed[0].detail);
    assert_eq!(reclaimed[0].detail["auto_dispatch"], false);
    let it = w.item(&dead);
    assert!(it.claim.is_none() && it.fenced.as_ref().is_some_and(|f| f.thread == worker && f.why.starts_with("reclaimed by the hub: its thread failed ") && !f.why.contains(OVERLOADED)) && !it.auto_dispatch, "{it:?}");
    assert_eq!(it.past_claims.last().map(|p| p.ended_how), Some(ClaimEndReason::TimedOut));
    let told = events_of(&ticked, EventKind::HiveTold);
    assert!(told.iter().any(|e| e.detail["why"].as_str().is_some_and(|why| why.contains("A dead claim was taken back") && why.contains(dead.as_str()) && why.contains(OVERLOADED))), "{told:?}");
    assert!(w.item(&alive).claim.is_some(), "a healthy claim keeps the idle timers");

    // Nudged and taken back as before for the healthy one: four hours
    // idle, a nudge, never a fast reclaim.
    w.pass(4 * HOUR);
    let ticked = w.tick();
    assert!(events_of(&ticked, EventKind::ItemClaimReclaimed).is_empty());
    assert_eq!(events_of(&ticked, EventKind::ItemClaimNudged).len(), 1);
}

/// A thread that failed and then ran again (its next turn completed) holds
/// a live claim: never taken back as dead.
#[test]
fn a_thread_that_recovered_keeps_its_claim() {
    let mut w = World::new();
    let (project, outcome, workhorse, _) = launch(&mut w);
    let (item, _) = w.file(w.member(), held_for(&outcome, "Task", &workhorse));
    let worker = worker_claims(&mut w, &project, &workhorse, &item);
    fails(&mut w, &worker);
    w.pass(10 * MINUTE);
    run(&mut w, &worker);
    end(&mut w, &worker, HowEnded::Completed);
    w.pass(40 * MINUTE);
    let ticked = w.tick();
    assert!(events_of(&ticked, EventKind::ItemClaimReclaimed).is_empty());
    assert!(w.item(&item).claim.is_some());
}

// --------------------------------------- (4) failed claims first in the digest

/// Failed claims sort ahead of every healthy one, the longest failed
/// first, and are named in a section of their own past the healthy
/// claims' cap: never buried behind warm claims.
#[test]
fn failed_claims_lead_the_digest_past_the_stalled_cap() {
    let mut w = World::new();
    let (project, outcome, workhorse, _) = launch(&mut w);
    let mut healthy = Vec::new();
    for n in 0..12 {
        let (item, _) = w.file(w.member(), held_for(&outcome, &format!("Warm task {n}"), &workhorse));
        worker_claims(&mut w, &project, &workhorse, &item);
        healthy.push(item);
    }
    w.pass(2 * HOUR);
    let (older, _) = w.file(w.member(), held_for(&outcome, "Failed first", &workhorse));
    let older_by = worker_claims(&mut w, &project, &workhorse, &older);
    fails(&mut w, &older_by);
    w.pass(5 * MINUTE);
    let (newer, _) = w.file(w.member(), held_for(&outcome, "Failed second", &workhorse));
    let newer_by = worker_claims(&mut w, &project, &workhorse, &newer);
    fails(&mut w, &newer_by);
    w.pass(5 * MINUTE);

    let (digest, text) = w.store.check_in_digest(&project, w.now, None, Some(&pill_record::ReadGate::open())).unwrap();
    assert_eq!((digest.stalled_count, digest.failed_count), (14, 2), "{text}");
    assert_eq!(digest.stalled.len(), 12, "both failed, then the healthy cap: {text}");
    assert_eq!(digest.stalled[0].item, older, "the longest failed first: {text}");
    assert_eq!(digest.stalled[1].item, newer);
    assert!(digest.stalled[0].failed && digest.stalled[0].failed_ms == Some(10 * MINUTE), "{:?}", digest.stalled[0]);
    assert_eq!(digest.stalled[0].failure_reason.as_deref(), Some(OVERLOADED));
    assert!(digest.stalled[2..].iter().all(|s| !s.failed));
    let failed = section(&text, "Failed claims, longest failed first (resume, or reclaim and re-place)");
    assert!(failed.contains(older.as_str()) && failed.contains(newer.as_str()), "{failed}");
    assert!(failed.contains(&format!("[FAILED 10m00s ago: {OVERLOADED}]")), "{failed}");
    let warm = section(&text, "Stalled or warm claims, oldest idle first");
    assert!(!warm.contains(older.as_str()) && warm.contains("+2 more"), "{warm}");
    let at = |label: &str| text.find(label).unwrap_or_else(|| panic!("no {label} in {text}"));
    assert!(at("Failed claims") < at("Stalled or warm claims"), "{text}");
}

// ------------------------- (5) stuck, needs recovery and the delta, past ready

/// Items said stuck, and items whose claim lapsed or was taken back that
/// the hub will not start again, each have a section of their own, named
/// whatever the length of the ready list; the delta since the last
/// check-in counts failed turns, lapses, reclaims and items said stuck.
#[test]
fn stuck_and_lapsed_or_reclaimed_items_are_named_past_the_ready_list() {
    let mut w = World::new();
    let (project, outcome, workhorse, hive) = launch(&mut w);
    for n in 0..30 {
        w.file(w.member(), held_for(&outcome, &format!("Backlog {n}"), &workhorse));
    }
    let (lapsing, _) = w.file(w.member(), held_for(&outcome, "Lapses", &workhorse));
    let (dying, _) = w.file(w.member(), held_for(&outcome, "Its worker dies", &workhorse));
    let (stuck, _) = w.file(w.member(), held_for(&outcome, "Waits on the venue", &workhorse));
    let (held, _) = w.file(w.member(), held_for(&outcome, "Held on purpose", &workhorse));
    // The schedule's check-in opens (the delta counts from here) and is
    // never taken up, so no later one moves it on.
    drain(&mut w, &project);
    w.pass(10 * MINUTE);
    w.tick();
    let since = project_row(&w, &project).last_check_in_rev.expect("a periodic check-in opened");

    let lapser = w.thread_in(&project, &workhorse, "Lapser");
    w.ok(World::agent(&lapser), Command::ItemClaim(ItemClaim { item: lapsing.clone(), thread: None, lease: 5 * MINUTE }));
    let holder = w.thread_in(&project, &workhorse, "Holder");
    w.ok(World::agent(&holder), Command::ItemClaim(ItemClaim { item: held.clone(), thread: None, lease: 5 * MINUTE }));
    let dier = worker_claims(&mut w, &project, &workhorse, &dying);
    let stuck_by = worker_claims(&mut w, &project, &workhorse, &stuck);
    w.ok(World::agent(&stuck_by), Command::ItemStuck(ItemStuck { retention_sources: Default::default(), item: stuck.clone(), reason: "The venue has not answered".into(), epoch: None }));
    fails(&mut w, &dier);
    w.pass(31 * MINUTE);
    w.tick();
    assert!(w.item(&lapsing).claim.is_none() && w.item(&dying).claim.is_none() && w.item(&held).claim.is_none());
    // Hive holds one of them in the ledger: no recovery to name for it.
    w.ok(
        World::agent(&hive),
        Command::ProjectSetCheckInLedger(ProjectSetCheckInLedger {
            upsert_holds: Some(vec![CheckInHoldInput { item: held.clone(), reason: "Waits for the print run".into(), recheck_condition: "The printer confirms".into(), release_item: None, remaining_check_ins: (), updated_at: () }]),
            ..Default::default()
        }),
    );
    assert_eq!(project_row(&w, &project).last_check_in_rev, Some(since), "no check-in moved the delta on");
    // Past the grace in which the workers Hive was opened with for the
    // lapse and the reclaim place them (`Placers::being_placed`).
    w.pass(EVENT_COALESCE_MS);

    let (digest, text) = w.store.check_in_digest(&project, w.now, None, Some(&pill_record::ReadGate::open())).unwrap();
    assert!(text.len() <= pill_record::DIGEST_MOST_BYTES, "{} bytes", text.len());
    assert!(digest.ready_count > 24, "{text}");
    assert!(digest.ready.iter().all(|r| r.item != lapsing && r.item != dying), "past the ready list's cap: {text}");

    let recovery: Vec<(ItemId, &str)> = digest.needs_recovery.iter().map(|r| (r.item.clone(), r.how)).collect();
    assert_eq!(recovery, vec![(lapsing.clone(), "lapsed"), (dying.clone(), "reclaimed")], "{text}");
    assert_eq!(digest.needs_recovery_count, 2);
    let line = section(&text, "Needs recovery, lapsed or reclaimed (re-dispatch, or hold with a reason)");
    assert!(line.contains(lapsing.as_str()) && line.contains(dying.as_str()) && !line.contains(held.as_str()), "{line}");

    assert_eq!(digest.stuck_count, 1, "{text}");
    assert_eq!(digest.stuck[0].item, stuck);
    assert_eq!(digest.stuck[0].reason, "The venue has not answered");
    assert!(section(&text, "Stuck (unblock or escalate)").contains("The venue has not answered"), "{text}");

    let delta = digest.delta.as_ref().expect("a delta since the last check-in");
    assert_eq!((delta.claims_lapsed, delta.claims_reclaimed, delta.items_stuck), (2, 1, 1), "{delta:?}");
    assert_eq!(delta.failed_turns, 1, "{delta:?}");
    let since_line = section(&text, "Since the last check-in");
    for said in ["1 failed turn;", "2 claims lapsed", "1 claim reclaimed", "1 item said stuck"] {
        assert!(since_line.contains(said), "{said}: {since_line}");
    }
}

// --------------------------------------- (6) a failed worker is news for Hive

/// A worker whose turn fails holding a claim tells Hive which and why, yet
/// the hub starts nothing in its place; a burst of failures folds into one
/// check-in. One failing holding nothing tells nobody.
#[test]
fn a_worker_failing_with_claims_tells_hive_and_starts_nothing() {
    let mut w = World::new();
    let (project, outcome, workhorse, _) = launch(&mut w);
    let (first, _) = w.file(w.member(), held_for(&outcome, "First task", &workhorse));
    let (second, _) = w.file(w.member(), held_for(&outcome, "Second task", &workhorse));
    let a = worker_claims(&mut w, &project, &workhorse, &first);
    let b = worker_claims(&mut w, &project, &workhorse, &second);
    drain(&mut w, &project);

    let failed = fails(&mut w, &a);
    assert!(events_of(&failed.events, EventKind::ItemDispatched).is_empty(), "nothing started on a failure");
    let told = events_of(&failed.events, EventKind::HiveTold);
    assert_eq!(told.len(), 1, "{:?}", failed.events);
    let why = told[0].detail["why"].as_str().unwrap();
    assert!(why.starts_with("A worker failed holding its claim") && why.contains(first.as_str()) && why.contains(a.as_str()) && why.contains(OVERLOADED), "{why}");
    let check_in = told[0].detail["thread"].as_str().unwrap().to_owned();

    let failed = fails(&mut w, &b);
    let told = events_of(&failed.events, EventKind::HiveTold);
    assert_eq!(told.len(), 1, "{:?}", failed.events);
    assert_eq!(told[0].detail["thread"], check_in.as_str(), "the burst folds into one check-in");

    // A worker holding nothing that fails tells nobody.
    let idle = w.thread_in(&project, &workhorse, "Idle worker");
    let failed = fails(&mut w, &idle);
    assert!(events_of(&failed.events, EventKind::HiveTold).is_empty(), "{:?}", failed.events);
}

/// A policy from before reads with the fast reclaim on, at its default; it
/// writes nothing for it, and `0` turns it off.
#[test]
fn a_policy_from_before_reclaims_dead_claims_at_the_default() {
    let policy: CheckInPolicy = serde_json::from_value(serde_json::json!({})).unwrap();
    assert_eq!(policy.failed_reclaim_mins(), DEFAULT_FAILED_RECLAIM_MINS);
    assert_eq!(serde_json::to_value(CheckInPolicy::default()).unwrap(), serde_json::json!({}));
    let off: CheckInPolicy = serde_json::from_value(serde_json::json!({ "failed_reclaim_mins": 0 })).unwrap();
    assert_eq!(off.failed_reclaim_mins(), 0);
    assert!(!off.is_default());
}

// ------------------------------------------------------- fix round (Step 4)

/// What the hub told a thread and its turn will take, all of it.
fn waiting_text(w: &World, thread: &ThreadId) -> String {
    thread_row(w, thread).queued.iter().map(|m| m.text.clone()).collect::<Vec<_>>().join("\n")
}

/// A check-in's turn fails as an outage fails it: it takes what waits, the
/// turn fails, and the runner puts what it took back at the head.
fn fails_like_runner(w: &mut World, thread: &ThreadId) {
    let took = waiting_text(w, thread);
    run(w, thread);
    end(w, thread, HowEnded::Failed);
    w.hub(Command::HubSteerFolded(SteerFolded { front: true, failed: true, ..SteerFolded::plain(thread.clone(), took, Actor::Hub, Vec::new(), None) })).unwrap();
}

/// The project's check-ins not archived whose last turn failed.
fn live_failed(w: &World, project: &ProjectId) -> Vec<Thread> {
    check_ins(w, project)
        .into_iter()
        .filter(|t| t.state != ThreadState::Archived && t.last_turn.as_ref().is_some_and(|turn| turn.how == HowEnded::Failed))
        .collect()
}

/// P1-1: an outage across three heartbeats and a burst of tells leaves at
/// most one failed check-in standing, no stale digest waiting in any that
/// is not the live one, and what each was told carried into the live one.
#[test]
fn an_outage_leaves_at_most_one_failed_check_in_standing() {
    let mut w = World::new();
    let (project, outcome, workhorse, _) = launch(&mut w);
    w.file(w.member(), held_for(&outcome, "Shoot the photos", &workhorse));
    drain(&mut w, &project);
    for n in 0..3 {
        w.pass(10 * MINUTE);
        w.tick();
        let current = project_row(&w, &project).check_in.expect("a check-in opened");
        w.hub(Command::HubSteerFolded(SteerFolded {
            front: false,
            failed: false,
            ..SteerFolded::plain(current.clone(), format!("What happened:\n- Outage event {n}"), Actor::Hub, Vec::new(), None)
        }))
        .unwrap();
        fails_like_runner(&mut w, &current);
        // A worker fails meanwhile: Hive is told, past the failed check-in.
        let (item, _) = w.file(w.member(), held_for(&outcome, &format!("Burst {n}"), &workhorse));
        let worker = worker_claims(&mut w, &project, &workhorse, &item);
        fails(&mut w, &worker);
        let told = project_row(&w, &project).check_in.unwrap();
        assert_ne!(told, current);
        assert!(live_failed(&w, &project).is_empty(), "the failed one was retired as the next opened");
        fails_like_runner(&mut w, &told);
        assert!(live_failed(&w, &project).len() <= 1);
    }
    w.pass(10 * MINUTE);
    w.tick();
    let live = project_row(&w, &project).check_in.unwrap();
    assert!(live_failed(&w, &project).is_empty(), "{:?}", live_failed(&w, &project).iter().map(|t| &t.id).collect::<Vec<_>>());
    for other in check_ins(&w, &project).into_iter().filter(|t| t.id != live) {
        assert!(!other.queued.iter().any(|m| m.text.contains(DIGEST_HEAD)), "a stale digest waits in {}: {:?}", other.id, other.queued);
    }
    let told = waiting_text(&w, &live);
    for n in 0..3 {
        assert!(told.contains(&format!("Outage event {n}")), "{n}: {told}");
        assert!(told.contains(&format!("Burst {n}")), "{n}: {told}");
    }
    assert!(told.matches(DIGEST_HEAD).count() <= 1, "no stale digest carried on: {told}");
}

/// P1-2: periodic check-ins that fail before Hive sees them count nothing
/// down: a hold stays held, a stalled claim's count stays, and the next
/// digest's delta runs from the last periodic check-in that was seen,
/// so what happened during the outage is in it.
#[test]
fn failed_periodic_check_ins_keep_holds_stalls_and_the_delta_baseline() {
    let mut w = World::new();
    let (project, outcome, workhorse, hive) = launch(&mut w);
    let (held, _) = w.file(w.member(), held_for(&outcome, "Print the kit", &workhorse));
    let (closing, _) = w.file(w.member(), held_for(&outcome, "Book the venue", &workhorse));
    let (stalled, _) = w.file(w.member(), held_for(&outcome, "Write the release", &workhorse));
    worker_claims(&mut w, &project, &workhorse, &stalled);
    // A periodic check-in Hive sees: the baseline.
    drain(&mut w, &project);
    w.pass(10 * MINUTE);
    w.tick();
    let seen = project_row(&w, &project).check_in.unwrap();
    run(&mut w, &seen);
    end(&mut w, &seen, HowEnded::Completed);
    assert!(project_row(&w, &project).periodic_pending.is_none(), "a completed periodic check-in is done");

    w.pass(5 * HOUR);
    w.ok(
        World::agent(&hive),
        Command::ProjectSetCheckInLedger(ProjectSetCheckInLedger {
            upsert_holds: Some(vec![CheckInHoldInput { item: held.clone(), reason: "Waits for the owner's yes".into(), recheck_condition: "The owner answers".into(), release_item: None, remaining_check_ins: (), updated_at: () }]),
            ..Default::default()
        }),
    );
    w.close(&closing, "booked");
    drain(&mut w, &project);
    // The first of the outage: holds and stalls count one down, as ever.
    w.tick();
    let first = project_row(&w, &project).check_in.unwrap();
    assert_ne!(first, seen);
    let hold_left = |w: &World| project_row(w, &project).check_in_ledger.holds.iter().find(|h| h.item == held).map(|h| h.remaining_check_ins);
    assert_eq!(hold_left(&w), Some(1));
    assert_eq!(w.item(&stalled).claim.unwrap().idle_check_ins, 1);
    fails_like_runner(&mut w, &first);
    assert!(project_row(&w, &project).periodic_pending.as_ref().is_some_and(|p| p.thread == first && p.failed));
    // Three more, each failing in turn: nothing counted down for them.
    let mut last = first.clone();
    for _ in 0..2 {
        w.pass(10 * MINUTE);
        w.tick();
        let next = project_row(&w, &project).check_in.unwrap();
        assert_ne!(next, last, "a fresh periodic check-in");
        assert_eq!(hold_left(&w), Some(1), "the hold stays held");
        assert_eq!(w.item(&stalled).claim.as_ref().map(|c| c.idle_check_ins), Some(1), "no stall counted for a check-in nobody saw");
        fails_like_runner(&mut w, &next);
        last = next;
    }
    w.pass(10 * MINUTE);
    w.tick();
    let after = project_row(&w, &project).check_in.unwrap();
    assert_ne!(after, last);
    assert_eq!(hold_left(&w), Some(1));
    let digest = thread_row(&w, &after).queued.iter().find(|m| m.text.contains(DIGEST_HEAD)).map(|m| m.text.clone()).expect("its digest");
    let held_line = digest.lines().find(|l| l.contains("Held:")).unwrap_or_else(|| panic!("no hold in {digest}"));
    assert!(held_line.contains(held.as_str()) && held_line.contains("1 check-in left"), "{held_line}");
    let since = digest.lines().find(|l| l.contains("Since the last check-in:")).unwrap_or_else(|| panic!("no delta in {digest}"));
    assert!(since.contains(closing.as_str()), "the close during the outage: {since}");
    assert!(since.contains("3 failed turns"), "{since}");
    assert!(w.item(&stalled).claim.is_some(), "never reclaimed for check-ins nobody saw");
}

/// P2-1: a dead claim taken back starts no other worker in its role in
/// its place: the hub leaves the next ready item for later.
#[test]
fn a_dead_claim_taken_back_starts_nothing_in_its_place() {
    let mut w = World::new();
    let (project, outcome, workhorse, _) = launch(&mut w);
    // Only the reclaim's own reaction could start anything here.
    w.ok(w.member(), Command::ProjectSetHiveHeartbeat(ProjectSetHiveHeartbeat { project: project.clone(), minutes: Some(0), skip_when_inactive: None }));
    set_at_once(&mut w, &workhorse, 1);
    // Taken back well before the hub worker's own lease lapses (a lapse
    // starts the next one, as it always has).
    w.ok(w.member(), Command::ProjectSetCheckInPolicy(ProjectSetCheckInPolicy { project: Some(project.clone()), failed_reclaim_mins: Some(10), ..Default::default() }));
    let mut first = item_under(&outcome, "First task");
    first.holder = Some(Holder::Agent { role: Some(workhorse.clone()) });
    let (first, _) = w.file(w.member(), first);
    let worker = w.item(&first).claim.expect("the hub started a worker on it").thread;
    let mut next = item_under(&outcome, "Next task");
    next.holder = Some(Holder::Agent { role: Some(workhorse.clone()) });
    let (next, _) = w.file(w.member(), next);
    assert!(w.item(&next).claim.is_none(), "the role is full");
    assert!(w.item(&next).auto_dispatch);
    fails(&mut w, &worker);
    w.pass(11 * MINUTE);
    let ticked = w.tick();
    assert_eq!(events_of(&ticked, EventKind::ItemClaimReclaimed).len(), 1, "{:?}", ticked.iter().map(|e| e.kind).collect::<Vec<_>>());
    assert!(events_of(&ticked, EventKind::ItemLeaseLapsed).is_empty(), "the fast reclaim came first");
    assert!(events_of(&ticked, EventKind::ItemDispatched).is_empty(), "nothing started in its place");
    assert!(w.item(&next).claim.is_none());
}

/// P2-2: `failed_reclaim_mins` is set as the policy's other timers are,
/// bounded; `0` turns the fast reclaim off, the idle timers still apply.
#[test]
fn the_fast_reclaim_is_set_by_policy_and_zero_turns_it_off() {
    let mut w = World::new();
    let (project, outcome, workhorse, hive) = launch(&mut w);
    let policy = |mins: u32| Command::ProjectSetCheckInPolicy(ProjectSetCheckInPolicy { project: Some(project.clone()), failed_reclaim_mins: Some(mins), ..Default::default() });
    assert!(w.send(World::agent(&hive), policy(600_000)).is_err(), "bounded");
    w.ok(World::agent(&hive), policy(0));
    assert_eq!(project_row(&w, &project).check_in_policy.failed_reclaim_mins(), 0);
    let (item, _) = w.file(w.member(), held_for(&outcome, "Task", &workhorse));
    let worker = worker_claims(&mut w, &project, &workhorse, &item);
    fails(&mut w, &worker);
    w.pass(2 * HOUR);
    let ticked = w.tick();
    assert!(events_of(&ticked, EventKind::ItemClaimReclaimed).is_empty(), "off");
    assert!(w.item(&item).claim.is_some());
    w.ok(World::agent(&hive), policy(90));
    w.pass(MINUTE);
    let ticked = w.tick();
    assert_eq!(events_of(&ticked, EventKind::ItemClaimReclaimed).len(), 1, "on again: the failure was 2h ago");
}

/// The delta says one of a thing in the singular.
#[test]
fn the_delta_says_one_thing_in_the_singular() {
    let mut w = World::new();
    let (project, outcome, workhorse, _) = launch(&mut w);
    let (item, _) = w.file(w.member(), held_for(&outcome, "Task", &workhorse));
    drain(&mut w, &project);
    w.pass(10 * MINUTE);
    w.tick();
    let worker = worker_claims(&mut w, &project, &workhorse, &item);
    w.ok(World::agent(&worker), Command::ItemStuck(ItemStuck { retention_sources: Default::default(), item: item.clone(), reason: "The venue has not answered".into(), epoch: None }));
    fails(&mut w, &worker);
    let (_, text) = w.store.check_in_digest(&project, w.now, None, Some(&pill_record::ReadGate::open())).unwrap();
    let since = section(&text, "Since the last check-in");
    assert!(since.contains("1 failed turn;") || since.ends_with("1 failed turn"), "{since}");
    assert!(since.contains("1 item said stuck") && !since.contains("1 items"), "{since}");
}

fn set_at_once(w: &mut World, role: &RoleId, at_once: u32) {
    w.ok(
        w.member(),
        Command::RoleUpdate(RoleUpdate {
            stuck_if_silent: None,
            role: role.clone(),
            name: None,
            model: None,
            harness: None,
            effort: None,
            fallbacks: None,
            picks_up: None,
            may_decide: None,
            may_use: None,
            drafts_outward: None,
            asks_first: None,
            at_once: Some(at_once),
            compact: None,
            text: None,
            clear: Vec::new(),
            auto_dispatch: None,
            reads_only: None,
            target: None,
            context_window: None,
            auto_compact_cold_over: None,
            auto_rotate_over: None,
            prompt_cache_ttl: None,
            speed: None,
            source: None,
        }),
    );
}

// -------------------- (6) a lapse its own worker places, or that is over

/// What Hive is told of [`lapsed`]'s item lapsing.
const LAPSED: &str = "A lease lapsed: Print the flyers";

/// A launch whose item for the workhorse lapsed, and the hidden worker the
/// hub opened for that item with it, which no turn took up yet.
struct Lapsed {
    project: ProjectId,
    outcome: OutcomeId,
    workhorse: RoleId,
    hive: RoleId,
    item: ItemId,
    worker: ThreadId,
}

fn lapsed(w: &mut World) -> Lapsed {
    let (project, outcome, workhorse, _) = launch(w);
    let hive = w.project_role(&project, ProjectRole::Hive);
    let (item, _) = w.file(w.member(), held_for(&outcome, "Print the flyers", &workhorse));
    drain(w, &project);
    let lapser = w.thread_in(&project, &workhorse, "Lapser");
    w.ok(World::agent(&lapser), Command::ItemClaim(ItemClaim { item: item.clone(), thread: None, lease: 5 * MINUTE }));
    w.pass(6 * MINUTE);
    let ticked = w.tick();
    let told = events_of(&ticked, EventKind::HiveTold);
    let told = told.iter().find(|e| e.detail["why"] == LAPSED).unwrap_or_else(|| panic!("the premise: Hive told of the lapse: {told:?}"));
    let worker: ThreadId = told.detail["thread"].as_str().unwrap().parse().unwrap();
    let row = thread_row(w, &worker);
    assert_eq!(row.origin.hub_scope(), Some(&ReactionScope::Item { item: item.clone() }), "the premise: the item's own worker: {row:?}");
    assert!(row.turn.is_none() && row.last_turn.is_none() && matches!(row.state, ThreadState::Warm | ThreadState::Asleep), "the premise: it never ran: {row:?}");
    assert!(waiting_text(w, &worker).contains(LAPSED), "the premise: told of the lapse");
    assert_eq!(w.item(&item).placing.as_ref(), Some(&worker), "the premise: its worker places it");
    Lapsed { project, outcome, workhorse, hive, item, worker }
}

/// Whether the digest names the item as needing recovery.
fn needs_recovery(w: &World, project: &ProjectId, item: &ItemId) -> bool {
    let (digest, text) = w.store.check_in_digest(project, w.now, None, Some(&pill_record::ReadGate::open())).unwrap();
    assert_eq!(digest.needs_recovery_count, digest.needs_recovery.len(), "{text}");
    digest.needs_recovery.iter().any(|r| &r.item == item)
}

/// The project's live threads that still wait to be told `words`.
fn told_still(w: &World, project: &ProjectId, words: &str) -> Vec<ThreadId> {
    w.store
        .all::<Thread>()
        .unwrap()
        .into_iter()
        .filter(|t| t.project.as_ref() == Some(project) && t.state != ThreadState::Archived && t.queued.iter().any(|m| m.text.contains(words)))
        .map(|t| t.id)
        .collect()
}

/// Fix A: an item a lapse opened its own worker for is that worker's to
/// place while the worker is about to start (within the grace) or runs:
/// the digest's recovery list leaves it out then, as the ready list and
/// the role rooms do, and names it once the worker places it no more.
#[test]
fn needs_recovery_leaves_out_an_item_its_own_worker_places() {
    let mut w = World::new();
    let l = lapsed(&mut w);
    assert!(!needs_recovery(&w, &l.project, &l.item), "within the grace: its worker is about to place it");
    w.pass(EVENT_COALESCE_MS);
    assert!(needs_recovery(&w, &l.project, &l.item), "past the grace: named");
    let started = w.hub(Command::HubTurnWanted(TurnWanted { thread: l.worker.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    assert_eq!(started.output, Output::Started);
    w.pass(10 * MINUTE);
    assert!(!needs_recovery(&w, &l.project, &l.item), "its worker running a turn places it");
}

/// Fix A: an item under an outcome that is not open (parked) is never
/// named as needing recovery, as the ready list leaves it out; resumed,
/// it is.
#[test]
fn needs_recovery_leaves_out_items_under_a_parked_outcome() {
    let mut w = World::new();
    let l = lapsed(&mut w);
    w.pass(EVENT_COALESCE_MS);
    assert!(needs_recovery(&w, &l.project, &l.item), "the premise: named");
    w.ok(w.member(), Command::OutcomePark(OutcomePark { outcome: l.outcome.clone(), wake: None }));
    w.pass(EVENT_COALESCE_MS);
    assert!(!needs_recovery(&w, &l.project, &l.item), "parked: not named");
    w.ok(w.member(), Command::OutcomeResume(OnOutcome { outcome: l.outcome.clone() }));
    w.pass(EVENT_COALESCE_MS);
    assert!(needs_recovery(&w, &l.project, &l.item), "resumed: named again");
}

/// `item.hold` with `auto_dispatch` off, as a review handed on by hand is.
fn hand_on(item: &ItemId, to: &RoleId) -> Command {
    Command::ItemHold(ItemHold {
        retention_sources: Default::default(),
        clear_target: false,
        target: None,
        item: item.clone(),
        holder: Holder::Agent { role: Some(to.clone()) },
        note: Some("Review posted: next step is the fix round".into()),
        epoch: None,
        auto_dispatch: Some(false),
        handoff: None,
        handoff_post: None,
    })
}

/// Whether the digest names the item as ready, with the note it was handed
/// on with.
fn ready_with_its_note(w: &World, project: &ProjectId, item: &ItemId) -> bool {
    let (digest, _) = w.store.check_in_digest(project, w.now, None, Some(&pill_record::ReadGate::open())).unwrap();
    digest.ready.iter().any(|r| &r.item == item && r.hold_note.as_deref().is_some_and(|n| n.contains("Review posted")))
}

/// A launch whose item for the workhorse a worker claimed for five minutes
/// and let lapse, past the grace of whatever the lapse opened.
fn lapsed_for_good(w: &mut World) -> (Lapsed, ThreadId) {
    let l = lapsed(w);
    w.pass(EVENT_COALESCE_MS);
    let lapser = w.item(&l.item).past_claims.last().expect("the premise: a claim that lapsed").thread.clone();
    assert!(needs_recovery(w, &l.project, &l.item), "the premise: a lapse is named");
    (l, lapser)
}

/// A worker whose lease lapsed as it finished hands the item back all the
/// same, and Hive hands it on by hand: whose it is has been said, so no
/// check-in calls it lapsed and starts that worker's run again. It is in
/// the ready list, with its note (`itm_01MACB6BY9G5YMH62AYZSE7MP1`).
#[test]
fn an_item_handed_on_after_its_lapse_needs_no_recovery() {
    let mut w = World::new();
    let (l, lapser) = lapsed_for_good(&mut w);
    w.ok(World::agent(&lapser), hand_on(&l.item, &l.hive));
    w.pass(EVENT_COALESCE_MS);
    assert_eq!(w.item(&l.item).past_claims.last().map(|c| c.ended_how), Some(ClaimEndReason::TimedOut), "the premise: its last claim still reads as lapsed");
    assert!(!needs_recovery(&w, &l.project, &l.item), "handed back");
    assert!(ready_with_its_note(&w, &l.project, &l.item), "never hidden: ready, with its note");

    w.ok(w.member(), hand_on(&l.item, &l.workhorse));
    w.pass(EVENT_COALESCE_MS);
    assert!(!needs_recovery(&w, &l.project, &l.item), "handed on to the next role");

    // Claimed and lapsed again: news again.
    let next = w.thread_in(&l.project, &l.workhorse, "Next");
    w.ok(World::agent(&next), Command::ItemClaim(ItemClaim { item: l.item.clone(), thread: None, lease: 5 * MINUTE }));
    w.pass(6 * MINUTE);
    w.tick();
    w.pass(EVENT_COALESCE_MS);
    assert!(needs_recovery(&w, &l.project, &l.item), "a lapse since the hand-on");
}

/// A claim taken back (its thread fenced) and then handed on to another
/// role by hand needs no recovery either.
#[test]
fn an_item_handed_on_after_its_reclaim_needs_no_recovery() {
    let mut w = World::new();
    let (project, outcome, workhorse, hive) = launch(&mut w);
    let hive_role = w.project_role(&project, ProjectRole::Hive);
    let (item, _) = w.file(w.member(), held_for(&outcome, "Print the flyers", &workhorse));
    drain(&mut w, &project);
    let worker = worker_claims(&mut w, &project, &workhorse, &item);
    let args = serde_json::json!({ "name": "item.batch", "args": { "project": project, "action": "reclaim", "items": [item], "auto_dispatch": false } });
    w.ok(World::agent(&hive), serde_json::from_value(args).unwrap());
    assert!(w.item(&item).fenced.is_some_and(|f| f.thread == worker), "the premise: reclaimed");
    w.pass(EVENT_COALESCE_MS);
    assert!(needs_recovery(&w, &project, &item), "the premise: a reclaim is named");
    w.ok(w.member(), hand_on(&item, &hive_role));
    w.pass(EVENT_COALESCE_MS);
    assert!(!needs_recovery(&w, &project, &item), "handed on");
}

/// Two periodic check-ins Hive sees, each ending well: what the ledger
/// holds for check-ins runs out.
fn two_check_ins(w: &mut World, project: &ProjectId) {
    for _ in 0..2 {
        drain(w, project);
        w.pass(5 * HOUR);
        w.tick();
        let seen = project_row(w, project).check_in.expect("a periodic check-in");
        run(w, &seen);
        end(w, &seen, HowEnded::Completed);
    }
}

/// An `item.batch` hold with why and until when is kept in the check-in's
/// ledger, for two check-ins: it hands the item on to no one, so once it
/// runs out the item needs recovery again, however many ready items would
/// hide it. One that hands it to a role, or says no such words, hands it on;
/// and an earlier hand-on still counts under a ledger hold.
#[test]
fn a_batch_hold_in_the_ledger_alone_hands_nothing_on() {
    for (what, extra, handed_on_first, named) in [
        ("in the ledger alone", serde_json::json!({ "reason": "Waits for the printer", "recheck_condition": "The printer answers" }), false, true),
        ("in the ledger, handed on before", serde_json::json!({ "reason": "Waits for the printer", "recheck_condition": "The printer answers" }), true, false),
        ("in the ledger, for a role", serde_json::json!({ "reason": "Waits for the printer", "recheck_condition": "The printer answers", "role": "workhorse" }), false, false),
        ("not in the ledger", serde_json::json!({ "note": "Next step is the fix round" }), false, false),
    ] {
        let mut w = World::new();
        let (l, _) = lapsed_for_good(&mut w);
        // More ready items than a digest names.
        for n in 0..30 {
            w.file(w.member(), held_for(&l.outcome, &format!("Fold flyer {n}"), &l.workhorse));
        }
        if handed_on_first {
            w.ok(w.member(), hand_on(&l.item, &l.workhorse));
        }
        let mut args = serde_json::json!({ "project": l.project, "action": "hold", "items": [l.item] });
        args.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        if args["role"].is_string() {
            args["role"] = serde_json::json!(l.workhorse);
        }
        let hive = w.hive(&l.project);
        let held = w.ok(World::agent(&hive), serde_json::from_value(serde_json::json!({ "name": "item.batch", "args": args })).unwrap());
        let said = events_of(&held.events, EventKind::ItemHeld);
        assert_eq!(said.len(), 1, "the premise: {what}");
        assert_eq!(said[0].detail["ledger_hold"].as_bool() == Some(true), what.starts_with("in the ledger") && !what.ends_with("role"), "{what}: {:?}", said[0].detail);
        assert!(!needs_recovery(&w, &l.project, &l.item), "{what}: held");
        two_check_ins(&mut w, &l.project);
        assert!(project_row(&w, &l.project).check_in_ledger.holds.iter().all(|h| h.item != l.item || h.remaining_check_ins == 0), "the premise: run out: {what}");
        assert_eq!(needs_recovery(&w, &l.project, &l.item), named, "{what}: run out");
    }
}

/// A hand-on from before an item was claimed and lost says nothing of it
/// once the item's long history is compacted: what the hand-on is weighed
/// against is kept with it, and, in a record compacted before that was so,
/// one from before the loss counts for nothing.
#[test]
fn a_hand_on_before_the_loss_never_comes_back_as_history_is_compacted() {
    let dir = std::env::temp_dir().join(format!("pill-handed-on-compacted-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let mut w = World::with(SqliteStore::open(&path).unwrap());
    let (l, _) = lapsed_for_good(&mut w);
    w.ok(w.member(), hand_on(&l.item, &l.workhorse));
    let next = w.thread_in(&l.project, &l.workhorse, "Next");
    w.pass(MINUTE);
    w.ok(World::agent(&next), Command::ItemClaim(ItemClaim { item: l.item.clone(), thread: None, lease: 5 * MINUTE }));
    w.pass(6 * MINUTE);
    w.tick();
    w.pass(EVENT_COALESCE_MS);
    assert!(needs_recovery(&w, &l.project, &l.item), "the premise: lapsed since the hand-on");
    for n in 0..80 {
        w.pass(MINUTE);
        w.ok(w.member(), serde_json::from_value(serde_json::json!({ "name": "item.update", "args": { "item": l.item, "title": format!("Print {n} flyers") } })).unwrap());
    }
    w.pass(40 * DAY);
    let retention = pill_record::Retention { history_for: Some(14 * DAY), history_per_row: 64, ..Default::default() };
    let mut compacted = 0;
    loop {
        let pruned = w.store.prune(&retention, w.now).unwrap();
        compacted += pruned.compacted;
        if !pruned.full(retention.at_most) {
            break;
        }
    }
    assert!(compacted > 0, "the premise: compacted");
    let row = RowRef::new(RowKind::Item, l.item.as_str());
    let left = |w: &World, kind: EventKind| w.store.events_of(&row, kind).unwrap().len();
    assert_eq!((left(&w, EventKind::ItemHeld), left(&w, EventKind::ItemClaimed), left(&w, EventKind::ItemLeaseLapsed)), (1, 2, 2), "kept with the hand-on");
    assert!(needs_recovery(&w, &l.project, &l.item), "still lost since");
    // As an older hub left it: the claim and its lapse gone, the hand-on kept.
    let raw = rusqlite::Connection::open(&path).unwrap();
    assert_eq!(raw.execute("DELETE FROM events WHERE row_kind = 'item' AND row_id = ?1 AND kind IN ('item.claimed', 'item.lease_lapsed')", [l.item.as_str()]).unwrap(), 4);
    drop(raw);
    assert!(needs_recovery(&w, &l.project, &l.item), "a hand-on from before the loss");
    drop(w);
    let _ = std::fs::remove_dir_all(&dir);
}

/// What came last is told by the order of an item's events, not their
/// times: handed on, claimed and lapsed in one millisecond is a lapse;
/// handed on again in that same millisecond, it is not.
#[test]
fn a_hand_on_and_a_lapse_in_one_millisecond_are_told_apart() {
    let dir = std::env::temp_dir().join(format!("pill-handed-on-since-lost-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let mut w = World::with(SqliteStore::open(&path).unwrap());
    let (l, _) = lapsed_for_good(&mut w);
    w.ok(w.member(), hand_on(&l.item, &l.workhorse));
    assert!(!needs_recovery(&w, &l.project, &l.item));
    let next = w.thread_in(&l.project, &l.workhorse, "Next");
    w.ok(World::agent(&next), Command::ItemClaim(ItemClaim { item: l.item.clone(), thread: None, lease: 5 * MINUTE }));
    w.pass(6 * MINUTE);
    w.tick();
    w.pass(EVENT_COALESCE_MS);
    assert!(w.item(&l.item).claim.is_none(), "the premise: lapsed");
    let at = w.item(&l.item).past_claims.last().expect("the premise: a claim that lapsed").ended_at;
    assert!(needs_recovery(&w, &l.project, &l.item), "a lapse after the hand-on");
    // Each moved to the lapse's own time, their order kept.
    let one_time = || {
        let raw = rusqlite::Connection::open(&path).unwrap();
        let moved = "UPDATE events SET at = ?1 WHERE row_kind = 'item' AND row_id = ?2 AND kind IN ('item.held', 'item.claimed', 'item.lease_lapsed')";
        assert!(raw.execute(moved, rusqlite::params![at, l.item.as_str()]).unwrap() >= 3);
    };
    one_time();
    assert!(needs_recovery(&w, &l.project, &l.item), "at one time: still a lapse");
    w.ok(w.member(), hand_on(&l.item, &l.workhorse));
    one_time();
    assert!(!needs_recovery(&w, &l.project, &l.item), "handed on last");
    drop(w);
    let _ = std::fs::remove_dir_all(&dir);
}

/// An item closed after a lapse and reopened is a new round: the lapse was
/// of work since over.
#[test]
fn a_reopened_item_needs_no_recovery_from_an_earlier_round() {
    let mut w = World::new();
    let (l, _) = lapsed_for_good(&mut w);
    w.close(&l.item, "printed after all");
    w.ok(w.member(), Command::ItemReopen(ItemNote { retention_sources: Default::default(), item: l.item.clone(), note: "once more".into() }));
    w.pass(EVENT_COALESCE_MS);
    let row = w.item(&l.item);
    assert!(row.state == ItemState::Open && !row.auto_dispatch, "the premise: open, not the hub's to start: {row:?}");
    assert!(row.past_claims.last().is_some_and(|c| c.ended_how == ClaimEndReason::TimedOut && c.round < row.round), "the premise: {:?}", row.past_claims);
    assert!(!needs_recovery(&w, &l.project, &l.item));
}

/// Fix C: claimed again before its worker took the lapse up, the lapse is
/// news no more: taken out of what the worker waits on, and the worker,
/// which never ran and holds nothing, archived; nothing places the item.
#[test]
fn a_lapse_claimed_again_before_its_worker_starts_is_taken_back() {
    let mut w = World::new();
    let l = lapsed(&mut w);
    let again = w.thread_in(&l.project, &l.workhorse, "Again");
    w.ok(World::agent(&again), Command::ItemClaim(ItemClaim { item: l.item.clone(), thread: None, lease: 50 * HOUR }));
    let row = thread_row(&w, &l.worker);
    assert_eq!(row.state, ThreadState::Archived, "{row:?}");
    assert!(row.queued.is_empty(), "{:?}", row.queued);
    assert_eq!(w.item(&l.item).placing, None);
    assert!(told_still(&w, &l.project, LAPSED).is_empty(), "no stale lapse waits anywhere");
}

/// Fix C: handed back to Hive before its worker took the lapse up, the
/// lapse is taken back and its worker archived: what Hive is told of the
/// hand-back comes alone, never with the stale lapse in it.
#[test]
fn a_lapse_handed_back_before_its_worker_starts_never_joins_the_hand_back() {
    let mut w = World::new();
    let l = lapsed(&mut w);
    w.ok(
        w.member(),
        Command::ItemHold(ItemHold { retention_sources: Default::default(), item: l.item.clone(), holder: Holder::Agent { role: Some(l.hive.clone()) }, note: None, epoch: None, auto_dispatch: None, target: None, clear_target: false, handoff: None, handoff_post: None }),
    );
    let row = thread_row(&w, &l.worker);
    assert_eq!(row.state, ThreadState::Archived, "{row:?}");
    assert!(told_still(&w, &l.project, LAPSED).is_empty(), "no stale lapse waits anywhere");
    let handed = told_still(&w, &l.project, "Handed back to Hive: Print the flyers");
    assert_eq!(handed.len(), 1, "Hive is told of the hand-back once: {handed:?}");
    assert!(!waiting_text(&w, &handed[0]).contains(LAPSED));
}

/// Fix C: closed before its worker took the lapse up, the lapse is taken
/// back but what the worker was told of the close stays, in order; it is
/// not archived, holding that.
#[test]
fn a_lapse_closed_before_its_worker_starts_keeps_the_close() {
    let mut w = World::new();
    let l = lapsed(&mut w);
    w.close(&l.item, "Printed");
    let row = thread_row(&w, &l.worker);
    let text = waiting_text(&w, &l.worker);
    assert_ne!(row.state, ThreadState::Archived, "{row:?}");
    assert!(!text.contains(LAPSED), "{text}");
    assert!(text.starts_with("What happened:\n- "), "{text}");
    assert!(text.contains("- Closed: Print the flyers"), "{text}");
    assert!(told_still(&w, &l.project, LAPSED).is_empty(), "no stale lapse waits anywhere");
}

/// Fix C: dropped before its worker took the lapse up, the lapse is taken
/// back and its worker archived: nothing is left to tell it.
#[test]
fn a_lapse_dropped_before_its_worker_starts_is_taken_back() {
    let mut w = World::new();
    let l = lapsed(&mut w);
    w.ok(w.member(), Command::ItemDrop(ItemNote { retention_sources: Default::default(), item: l.item.clone(), note: "Not needed after all".into() }));
    let row = thread_row(&w, &l.worker);
    assert_eq!(row.state, ThreadState::Archived, "{row:?}");
    assert!(row.queued.is_empty(), "{:?}", row.queued);
    assert!(told_still(&w, &l.project, LAPSED).is_empty(), "no stale lapse waits anywhere");
}

/// Fix C: a worker already running a turn on the lapse is never touched:
/// what its turn takes stays, and it is not archived.
#[test]
fn a_lapse_its_worker_already_runs_on_is_left_alone() {
    let mut w = World::new();
    let l = lapsed(&mut w);
    let started = w.hub(Command::HubTurnWanted(TurnWanted { thread: l.worker.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    assert_eq!(started.output, Output::Started);
    let again = w.thread_in(&l.project, &l.workhorse, "Again");
    w.ok(World::agent(&again), Command::ItemClaim(ItemClaim { item: l.item.clone(), thread: None, lease: 50 * HOUR }));
    let row = thread_row(&w, &l.worker);
    assert_eq!(row.state, ThreadState::Running, "{row:?}");
    assert!(waiting_text(&w, &l.worker).contains(LAPSED), "what its turn takes stays");
}

/// Fix A (M7): no open item stays under a finished outcome to be named:
/// moved under one, it reopens it (`hub::owed_under`), and the item is named
/// as any under an open outcome is. (The outcome guard is what leaves out
/// those under a parked one, above.)
#[test]
fn an_item_needing_recovery_moved_under_a_finished_outcome_reopens_it() {
    let mut w = World::new();
    let l = lapsed(&mut w);
    let done = w.outcome(&l.project, "Last year's kit");
    let (old, _) = w.file(w.member(), held_for(&done, "Last year's flyers", &l.workhorse));
    w.close(&old, "Printed last year");
    w.ok(w.member(), Command::OutcomeClose(OnOutcome { outcome: done.clone() }));
    assert_eq!(w.store.find::<Outcome>(done.as_str()).unwrap().unwrap().state, OutcomeState::Done, "the premise: finished");
    w.ok(w.member(), Command::ItemMove(ItemMove { item: l.item.clone(), outcome: Some(done.clone()), project: None, rank: None }));
    assert_eq!(w.item(&l.item).outcome.as_ref(), Some(&done), "the premise: under it");
    assert_eq!(w.store.find::<Outcome>(done.as_str()).unwrap().unwrap().state, OutcomeState::Open, "owed under it again: reopened");
    w.pass(EVENT_COALESCE_MS);
    assert!(needs_recovery(&w, &l.project, &l.item), "named, under an open outcome");
}

// ------------------- (7) a lapse whose worker waits in the queue, or runs

fn queue_entry(w: &World, thread: &ThreadId) -> bool {
    w.store.find::<QueueEntry>(&Runner::Thread { thread: thread.clone() }.key()).unwrap().is_some()
}

/// The `queue.cancelled` events of `thread`'s wait for a turn.
fn queue_cancelled<'a>(events: &'a [Event], thread: &ThreadId) -> Vec<&'a Event> {
    let key = Runner::Thread { thread: thread.clone() }.key();
    events_of(events, EventKind::QueueCancelled).into_iter().filter(|e| e.row.id == key).collect()
}

/// `thread`'s turn wanted while the Hive role has room for one, which the
/// project's periodic check-in takes (opened by the schedule, running): it
/// waits in the queue, its turn wanted.
fn waits_in_queue(w: &mut World, l: &Lapsed, thread: &ThreadId) {
    w.pass(10 * MINUTE);
    w.tick();
    let check_in = project_row(w, &l.project).check_in.expect("the premise: a periodic check-in");
    assert_ne!(&check_in, thread);
    assert!(!thread_row(w, &check_in).queued.is_empty(), "the premise: the check-in is told its digest");
    run(w, &check_in);
    set_at_once(w, &l.hive, 1);
    let wanted = w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    assert!(matches!(wanted.output, Output::Queued { .. }), "the premise: it waits for room: {:?}", wanted.output);
    let row = thread_row(w, thread);
    assert!(row.state == ThreadState::Queued && row.turn.is_some() && queue_entry(w, thread), "the premise: waiting in the queue: {row:?}");
}

/// The item claimed for five minutes by a fresh workhorse thread and let
/// lapse again on the tick: the Hive is told of it again.
fn lapses_again(w: &mut World, l: &Lapsed) {
    let lapser = w.thread_in(&l.project, &l.workhorse, "Lapser again");
    w.ok(World::agent(&lapser), Command::ItemClaim(ItemClaim { item: l.item.clone(), thread: None, lease: 5 * MINUTE }));
    w.pass(6 * MINUTE);
    let ticked = w.tick();
    assert!(events_of(&ticked, EventKind::HiveTold).iter().any(|e| e.detail["why"] == LAPSED), "the premise: told of the lapse again");
}

/// Fix C (P1-1): claimed again while the worker that never ran waits in the
/// queue for room, the lapse is taken back and the worker archived: its
/// wait goes, once, and nothing is left in the queue for it.
#[test]
fn a_lapse_claimed_again_while_its_worker_waits_in_the_queue_is_taken_back() {
    let mut w = World::new();
    let l = lapsed(&mut w);
    waits_in_queue(&mut w, &l, &l.worker);
    let again = w.thread_in(&l.project, &l.workhorse, "Again");
    let claimed = w.ok(World::agent(&again), Command::ItemClaim(ItemClaim { item: l.item.clone(), thread: None, lease: 50 * HOUR }));
    let row = thread_row(&w, &l.worker);
    assert_eq!(row.state, ThreadState::Archived, "{row:?}");
    assert!(row.queued.is_empty() && !queue_entry(&w, &l.worker), "no wait left dangling: {row:?}");
    assert_eq!(queue_cancelled(&claimed.events, &l.worker).len(), 1, "its wait cancelled once");
    assert_eq!(w.item(&l.item).placing, None);
    assert!(told_still(&w, &l.project, LAPSED).is_empty(), "no stale lapse waits anywhere");
}

/// Fix C (P1-1): handed back to Hive while the worker that never ran waits
/// in the queue, the lapse is taken back, the worker archived and its wait
/// gone; the hand-back is told alone, and nothing places the item meanwhile
/// but the worker told of the hand-back.
#[test]
fn a_lapse_handed_back_while_its_worker_waits_in_the_queue_never_joins_the_hand_back() {
    let mut w = World::new();
    let l = lapsed(&mut w);
    waits_in_queue(&mut w, &l, &l.worker);
    let held = w.ok(
        w.member(),
        Command::ItemHold(ItemHold { retention_sources: Default::default(), item: l.item.clone(), holder: Holder::Agent { role: Some(l.hive.clone()) }, note: None, epoch: None, auto_dispatch: None, target: None, clear_target: false, handoff: None, handoff_post: None }),
    );
    let row = thread_row(&w, &l.worker);
    assert_eq!(row.state, ThreadState::Archived, "{row:?}");
    assert!(!queue_entry(&w, &l.worker), "no wait left dangling");
    assert_eq!(queue_cancelled(&held.events, &l.worker).len(), 1, "its wait cancelled once");
    assert_ne!(w.item(&l.item).placing.as_ref(), Some(&l.worker), "the archived worker places nothing");
    assert!(told_still(&w, &l.project, LAPSED).is_empty(), "no stale lapse waits anywhere");
    let handed = told_still(&w, &l.project, "Handed back to Hive: Print the flyers");
    assert_eq!(handed.len(), 1, "Hive is told of the hand-back once: {handed:?}");
    assert!(!waiting_text(&w, &handed[0]).contains(LAPSED));
}

/// Fix C (P1-1): closed while the worker waits in the queue, the lapse is
/// taken back and what it was told of the close stays: it still waits, for
/// that, and is not archived.
#[test]
fn a_lapse_closed_while_its_worker_waits_in_the_queue_keeps_the_close() {
    let mut w = World::new();
    let l = lapsed(&mut w);
    waits_in_queue(&mut w, &l, &l.worker);
    w.close(&l.item, "Printed");
    let row = thread_row(&w, &l.worker);
    let text = waiting_text(&w, &l.worker);
    assert_eq!(row.state, ThreadState::Queued, "{row:?}");
    assert!(queue_entry(&w, &l.worker) && !row.queued.is_empty(), "it waits, for the close");
    assert!(!text.contains(LAPSED) && text.contains("- Closed: Print the flyers"), "{text}");
    assert!(told_still(&w, &l.project, LAPSED).is_empty(), "no stale lapse waits anywhere");
}

/// Fix C (P1-1): a worker that already ran a turn (kept by a wake set on
/// it) and waits in the queue on a fresh lapse alone stops waiting once the
/// item is handed back: its wait is cancelled, it is at rest again, never
/// archived, and no longer places the item.
#[test]
fn a_lapse_on_a_worker_that_ran_before_cancels_its_wait_without_archiving_it() {
    let mut w = World::new();
    let l = lapsed(&mut w);
    // Its first turn takes the first lapse; a wake on it keeps it after.
    run(&mut w, &l.worker);
    w.ok(w.member(), Command::WakeSet(WakeSet { id: None, target: WakeTarget::Thread { thread: l.worker.clone() }, due_at: Some(w.now + 10 * HOUR), event: None }));
    end(&mut w, &l.worker, HowEnded::Completed);
    let row = thread_row(&w, &l.worker);
    assert!(row.state == ThreadState::Warm && row.last_turn.is_some() && row.queued.is_empty(), "the premise: kept, at rest: {row:?}");
    lapses_again(&mut w, &l);
    assert!(waiting_text(&w, &l.worker).contains(LAPSED), "the premise: the same worker is told of the lapse again");
    assert_eq!(w.item(&l.item).placing.as_ref(), Some(&l.worker), "the premise: it places the item");
    waits_in_queue(&mut w, &l, &l.worker);
    let held = w.ok(
        w.member(),
        Command::ItemHold(ItemHold { retention_sources: Default::default(), item: l.item.clone(), holder: Holder::Agent { role: Some(l.workhorse.clone()) }, note: None, epoch: None, auto_dispatch: None, target: None, clear_target: false, handoff: None, handoff_post: None }),
    );
    let row = thread_row(&w, &l.worker);
    assert_eq!(row.state, ThreadState::Warm, "at rest, never archived: {row:?}");
    assert!(row.turn.is_none() && row.queued.is_empty() && !queue_entry(&w, &l.worker), "its wait is gone: {row:?}");
    assert_eq!(queue_cancelled(&held.events, &l.worker).len(), 1, "its wait cancelled once");
    assert_ne!(w.item(&l.item).placing.as_ref(), Some(&l.worker), "it places the item no more");
    assert!(told_still(&w, &l.project, LAPSED).is_empty(), "no stale lapse waits anywhere");
}

/// Fix C (P2-1): a worker running a turn on the first lapse, told of a
/// second behind that turn: claimed again, the lapse waiting behind it is
/// taken back, while the message its turn takes, its turn and the worker
/// stay.
#[test]
fn a_lapse_waiting_behind_a_running_turn_is_taken_back_and_the_turn_left_alone() {
    let mut w = World::new();
    let l = lapsed(&mut w);
    let started = w.hub(Command::HubTurnWanted(TurnWanted { thread: l.worker.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    assert_eq!(started.output, Output::Started);
    let taking = thread_row(&w, &l.worker).may_take().map(str::to_owned).expect("the premise: its turn takes the first lapse");
    lapses_again(&mut w, &l);
    let row = thread_row(&w, &l.worker);
    let behind: Vec<String> = row.queued.iter().filter(|m| m.id != taking && m.text.contains(LAPSED)).map(|m| m.id.clone()).collect();
    assert_eq!(behind.len(), 1, "the premise: the second lapse waits behind the turn: {:?}", row.queued);
    let again = w.thread_in(&l.project, &l.workhorse, "Again");
    let claimed = w.ok(World::agent(&again), Command::ItemClaim(ItemClaim { item: l.item.clone(), thread: None, lease: 50 * HOUR }));
    let row = thread_row(&w, &l.worker);
    assert_eq!(row.state, ThreadState::Running, "{row:?}");
    assert!(row.turn.is_some(), "its turn stays");
    assert_eq!(row.queued.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), [taking.as_str()], "only what its turn takes is left");
    let cancelled: Vec<&str> = events_of(&claimed.events, EventKind::ThreadQueuedCancelled).iter().filter(|e| e.row.id == l.worker.as_str()).filter_map(|e| e.detail["message"].as_str()).collect();
    assert_eq!(cancelled, [behind[0].as_str()], "the lapse behind it taken back");
    assert!(queue_cancelled(&claimed.events, &l.worker).is_empty());
}
