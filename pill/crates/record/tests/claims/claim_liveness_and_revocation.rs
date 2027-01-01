//! A claim's thread at work is never taken for idle, a claim is never
//! handed on out from under it, a thread whose claim is taken while it
//! works hears of it at once, and a burst of closes wakes one Hive thread.
//!
//! 1. Liveness (`check_in_ops::thread_active_work`): beside a turn running
//!    or waiting for room and background work, a queued or running job of
//!    the thread's own (or one whose end wakes it), a helper at work under
//!    it or a wait on its helpers, and a wait on a peer keep a claim from
//!    the idle sweep, `item.batch`'s reclaim (`thread_busy`) and the
//!    digest's stalled claims. A job's end is activity on its claims. A
//!    helper idle with none of these keeps nothing at work, nor does a
//!    message queued alone. Something set to wake the thread at rest (a
//!    wake of its own or on its item, a board watch, a live board schedule)
//!    keeps its claim the same way (`check_in_ops::claim_kept_by`), but for
//!    a dead one or one nudged and not renewed, and the wake that fires
//!    starts its idle clock afresh. So does a wait of the item's own on a
//!    time or an event; a watch or schedule on the board of a project that
//!    is not active keeps nothing.
//!    (`itm_01MAC8QK3DBVMHA63H8S45WNY3`, `waves/active #43802`.)
//! 2. `item.hold`: the project's Hive never hands on another thread's
//!    claim while that thread is at work, nor one its check-in does not
//!    govern, nor one a dispatch just started, its first turn still to come
//!    (reclaim refuses that too); an idle one it may. The member's word
//!    stands over any claim.
//!    Another thread's claim handed on fences that thread; a thread's own
//!    (or its helper's) hand-on fences nothing.
//! 3. Revocation (`hub::notify_claim_revoked`): a thread at work whose
//!    claim is taken (handed on, reclaimed, its lease lapsed, or taken over)
//!    is told at once to stop; an idle one is never woken for it, and one
//!    across a sealed wall from the item hears nothing of it. An opening
//!    whose turn failed before it was handed over leaves the queue with
//!    the thread's last claim.
//! 4. A close that opens (or folds into) a close-burst micro check-in wakes
//!    that one Hive thread alone, never an item worker beside it, and the
//!    close it fires for is always named.
//!
//! `itm_01MABMAX4KHPVWGZD73P0SDV31` (`waves/active #51274`).
//!
//! Run with `cargo test -p pill-record --test claims claim_liveness_and_revocation::`.

use crate::common;

use std::path::{Path, PathBuf};

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::{SqliteStore, MICRO_DIGEST_HEAD, MICRO_DIGEST_MOST_BYTES, TOLD};
use serde_json::{json, Value};

const SECOND: Millis = 1_000;
const REVOKED: &str = "Claim revoked: ";
const LAPSED: &str = "Lease lapsed: ";
const UNGOVERNED: &str = "held from another project or across a wall";

// ----------------------------------------------------------------- setup

fn command(name: &str, args: Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// A world kept in a file, so a test may write a row as the hub would.
fn file_world(tag: &str) -> (World, PathBuf) {
    let dir = std::env::temp_dir().join(format!("pill-claim-liveness-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    (World::with(SqliteStore::open(&path).unwrap()), path)
}

fn heavy_provider(w: &mut World) {
    w.ok(
        w.member(),
        Command::SandboxProviderAdd(SandboxProviderAdd {
            kind: SandboxKind::Integrated,
            plugin: "boat.dev".into(),
            name: None,
            credential: Some("boat-api-key".into()),
            fields: None,
            key: None,
            setup_url: None,
            tier: None,
            use_for_heavy_jobs: true,
            capabilities: None,
        }),
    );
}

/// A launch project: its Hive discussion, an outcome and its workhorse,
/// with the heavy-jobs sandbox.
fn launch(w: &mut World, name: &str) -> (ProjectId, ThreadId, OutcomeId, RoleId) {
    if w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().is_none_or(|ws| ws.sandbox_providers.is_empty()) {
        heavy_provider(w);
    }
    let project = w.project(name);
    let outcome = w.outcome(&project, "The work");
    let workhorse = w.project_role(&project, ProjectRole::Workhorse);
    let hive = w.hive(&project);
    (project, hive, outcome, workhorse)
}

/// An item under `outcome` held for `role`, never started by the hub.
fn task(w: &mut World, outcome: &OutcomeId, role: &RoleId, title: &str) -> ItemId {
    let mut file = item_under(outcome, title);
    file.holder = Some(Holder::Agent { role: Some(role.clone()) });
    file.auto_dispatch = Some(false);
    w.file(w.member(), file).0
}

fn claim_for(w: &mut World, by: &ThreadId, item: &ItemId, lease: Millis) {
    w.ok(World::agent(by), Command::ItemClaim(ItemClaim { item: item.clone(), thread: None, lease }));
}

/// A worker of `role` that claims `item` for fifty hours.
fn worker_claims(w: &mut World, project: &ProjectId, role: &RoleId, item: &ItemId) -> ThreadId {
    let worker = w.thread_in(project, role, "Worker");
    claim_for(w, &worker, item, 50 * HOUR);
    worker
}

fn thread_row(w: &World, id: &ThreadId) -> Thread {
    w.store.find::<Thread>(id.as_str()).unwrap().unwrap()
}

/// A job `thread`'s agent starts itself in a new sandbox: queued, live.
fn own_job(w: &mut World, thread: &ThreadId) -> JobId {
    let start = Command::JobStart(JobStart {
        secret_ask: None,
        secrets: Default::default(),
        id: None,
        thread: thread.clone(),
        command: "cargo test --locked".into(),
        place: None,
        sandbox: Some(JobSandbox::default()),
        notify_on_end: None,
        node: None,
        folder: None,
        if_allowed: false,
    });
    let job: JobId = made(&w.ok(World::agent(thread), start));
    assert!(!w.store.find::<Job>(job.as_str()).unwrap().unwrap().state.ended(), "the premise: the job is live");
    assert!(!thread_row(w, thread).holds_work, "the premise: a live job alone, no background work");
    job
}

fn end_job(w: &mut World, job: &JobId) -> Applied {
    w.hub(Command::HubJobState(JobStateSet {
        job: job.clone(),
        state: JobState::Done,
        exit_code: Some(0),
        reason: None,
        placement: None,
        output_bytes: 1,
        output_tail: None,
        sandbox_id: None,
        sandbox_destroyed: false,
    }))
    .unwrap()
}

fn holds_work(w: &mut World, thread: &ThreadId, on: bool) {
    w.hub(Command::HubThreadHoldsWork(ThreadHoldsWork { thread: thread.clone(), holds_work: on, drains: false, sandbox_provider: None, sandbox_workspace: None })).unwrap();
    assert_eq!(thread_row(w, thread).holds_work, on, "the premise");
}

/// A helper under `parent`, started by `parent` itself, idle.
fn helper_of(w: &mut World, parent: &ThreadId, project: &ProjectId) -> ThreadId {
    let mut create = new_thread(Some(project), "Look it up");
    create.parent = Some(ThreadParent { thread: parent.clone(), parent_as: ParentAs::Helper });
    made(&w.ok(World::agent(parent), Command::ThreadCreate(create)))
}

/// What the hub told `thread`, waiting in its queue.
fn told(w: &World, thread: &ThreadId) -> String {
    thread_row(w, thread).queued.iter().filter(|m| m.id.starts_with(TOLD) && matches!(m.by, Actor::Hub)).map(|m| m.text.clone()).collect::<Vec<_>>().join("\n")
}

fn revoked_told(w: &World, thread: &ThreadId) -> bool {
    told(w, thread).contains(REVOKED)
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

fn hold(item: &ItemId, holder: Holder, note: Option<&str>) -> Command {
    Command::ItemHold(ItemHold {
        retention_sources: Default::default(),
        clear_target: false,
        target: None,
        item: item.clone(),
        holder,
        note: note.map(str::to_owned),
        epoch: None,
        auto_dispatch: None,
        handoff: None,
        handoff_post: None,
    })
}

fn close_by(item: &ItemId) -> Command {
    Command::ItemClose(ItemClose {
        retention_sources: Default::default(),
        item: item.clone(),
        proof: ProofOf::Manual { note: "done".into() },
        version: None,
        epoch: None,
        result: None,
        tags: Vec::new(),
    })
}

fn reclaim(w: &mut World, by: Actor, project: &ProjectId, items: &[&ItemId]) -> Vec<BatchResult> {
    match w.ok(by, command("item.batch", json!({ "project": project, "action": "reclaim", "items": items }))).output {
        Output::Batched { results, .. } => results,
        other => panic!("a batch answered {other:?}"),
    }
}

fn result_of<'a>(results: &'a [BatchResult], item: &ItemId) -> &'a BatchResult {
    results.iter().find(|r| r.item == *item).unwrap_or_else(|| panic!("{item} not in {results:?}"))
}

fn stalled_named(w: &World, project: &ProjectId, item: &ItemId) -> bool {
    let (digest, _) = w.store.check_in_digest(project, w.now, None, Some(&pill_record::ReadGate::open())).unwrap();
    digest.stalled.iter().any(|s| s.item == *item)
}

/// The member moves `item` under `outcome`, its claim kept.
fn move_to(w: &mut World, item: &ItemId, outcome: &OutcomeId) {
    let claimed = w.item(item).claim.map(|c| c.thread);
    w.ok(w.member(), command("item.move", json!({ "item": item, "outcome": outcome })));
    let moved = w.item(item);
    assert_eq!(moved.outcome.as_ref(), Some(outcome), "moved");
    assert_eq!(moved.claim.map(|c| c.thread), claimed, "the claim is kept");
}

fn seal(w: &mut World, project: &ProjectId) {
    let vault: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Vault".into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: project.clone(), compartment: Some(vault) }));
}

/// A thread row's field written as the hub would keep it.
fn write_thread(path: &Path, thread: &ThreadId, field: &str, value: Value) {
    let raw = rusqlite::Connection::open(path).unwrap();
    let written = raw
        .execute(&format!("UPDATE r_thread SET body = json_set(body, '$.{field}', json(?1)) WHERE id = ?2"), [value.to_string(), thread.as_str().to_owned()])
        .unwrap();
    assert_eq!(written, 1);
}

fn clear_thread(path: &Path, thread: &ThreadId, field: &str) {
    let raw = rusqlite::Connection::open(path).unwrap();
    let written = raw.execute(&format!("UPDATE r_thread SET body = json_remove(body, '$.{field}') WHERE id = ?1"), [thread.as_str()]).unwrap();
    assert_eq!(written, 1);
}

// ------------------------------------------------------------ 1. liveness

/// A worker whose job runs is at work: never nudged or taken back by the
/// sweep, never reclaimed by a batch (`thread_busy`, saying the job), never
/// named a stalled claim. The job's end is activity on its claim.
#[test]
fn a_live_job_keeps_its_threads_claim_alive() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w, "Spring launch");
    let item = task(&mut w, &outcome, &workhorse, "Run the suite");
    let worker = worker_claims(&mut w, &project, &workhorse, &item);
    assert!(stalled_named(&w, &project, &item), "the premise: an idle claim is named");
    let job = own_job(&mut w, &worker);
    assert!(!stalled_named(&w, &project, &item), "a live job is moving");

    let results = reclaim(&mut w, World::agent(&hive), &project, &[&item]);
    let found = result_of(&results, &item);
    assert_eq!(found.code.as_deref(), Some("thread_busy"), "{found:?}");
    let said = found.error.clone().unwrap_or_default();
    assert!(said.contains(worker.as_str()) && said.contains("job"), "{said}");
    assert!(w.item(&item).claim.is_some_and(|c| c.thread == worker));

    // A day and more on: neither nudged nor taken back.
    w.pass(30 * HOUR);
    let ticked = w.tick();
    assert!(events_of(&ticked, EventKind::ItemClaimNudged).is_empty() && events_of(&ticked, EventKind::ItemClaimReclaimed).is_empty());
    assert!(w.item(&item).claim.is_some_and(|c| c.thread == worker && c.nudged_at.is_none()));

    // The job's end starts the idle clock afresh.
    end_job(&mut w, &job);
    let claim = w.item(&item).claim.unwrap();
    assert_eq!(claim.active_at, Some(w.now), "a job's end is activity on its claim: {claim:?}");
    assert!(stalled_named(&w, &project, &item), "idle again once the job ended");
    w.pass(MINUTE);
    assert!(events_of(&w.tick(), EventKind::ItemClaimReclaimed).is_empty(), "idle from the job's end, not from its claim");
}

/// A helper at work under a worker keeps the worker's claim alive; an
/// idle helper keeps nothing, so the claim is reclaimed as before.
#[test]
fn a_helper_at_work_keeps_its_parents_claim_and_an_idle_one_does_not() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w, "Spring launch");
    let item = task(&mut w, &outcome, &workhorse, "Gather the quotes");
    let worker = worker_claims(&mut w, &project, &workhorse, &item);
    let helper = helper_of(&mut w, &worker, &project);
    assert!(stalled_named(&w, &project, &item), "an idle helper keeps nothing at work");

    // A helper of the helper holding background work: two deep.
    let deeper = helper_of(&mut w, &helper, &project);
    holds_work(&mut w, &deeper, true);
    assert!(!stalled_named(&w, &project, &item), "a helper at work, however deep, is moving");
    let results = reclaim(&mut w, World::agent(&hive), &project, &[&item]);
    let found = result_of(&results, &item);
    assert_eq!(found.code.as_deref(), Some("thread_busy"), "{found:?}");
    assert!(found.error.as_deref().unwrap_or_default().contains("helper"), "{found:?}");

    // Its work done, the claim is idle and taken back.
    holds_work(&mut w, &deeper, false);
    let results = reclaim(&mut w, World::agent(&hive), &project, &[&item]);
    assert!(result_of(&results, &item).ok, "{results:?}");
    assert!(w.item(&item).fenced.as_ref().is_some_and(|f| f.thread == worker));
}

/// A wait on helpers or on a peer's answer is work under way; a queued
/// message alone is not (a nudge waits in an idle thread's queue).
#[test]
fn waiting_on_helpers_or_a_peer_is_at_work_and_a_queued_message_is_not() {
    let (mut w, path) = file_world("waits");
    let (project, hive, outcome, workhorse) = launch(&mut w, "Spring launch");
    let item = task(&mut w, &outcome, &workhorse, "Wait on others");
    let worker = worker_claims(&mut w, &project, &workhorse, &item);
    let helper = helper_of(&mut w, &worker, &project);

    write_thread(&path, &worker, "waits_on_helpers", json!([helper]));
    let results = reclaim(&mut w, World::agent(&hive), &project, &[&item]);
    assert_eq!(result_of(&results, &item).code.as_deref(), Some("thread_busy"), "{results:?}");
    assert!(!stalled_named(&w, &project, &item));
    clear_thread(&path, &worker, "waits_on_helpers");

    let peer = w.thread_in(&project, &workhorse, "Peer");
    write_thread(&path, &worker, "waiting_on", json!({ "question": "q1", "thread": peer, "until": w.now + 100 * DAY }));
    let results = reclaim(&mut w, World::agent(&hive), &project, &[&item]);
    let found = result_of(&results, &item);
    assert_eq!(found.code.as_deref(), Some("thread_busy"), "{found:?}");
    assert!(found.error.as_deref().unwrap_or_default().contains("peer"), "{found:?}");
    w.pass(30 * HOUR);
    assert!(events_of(&w.tick(), EventKind::ItemClaimReclaimed).is_empty(), "a peer wait is never idle");
    clear_thread(&path, &worker, "waiting_on");
    // The sweep runs at most once a minute.
    w.pass(MINUTE);
    let ticked = w.tick();
    assert_eq!(events_of(&ticked, EventKind::ItemClaimReclaimed).len(), 1, "idle again once it waits on nothing");

    // Nudged, the nudge waits in its queue untaken: still idle, taken back.
    w.ok(w.member(), command("project.set_check_in_policy", json!({ "project": project, "nudge_idle_mins": 30, "reclaim_idle_mins": 120 })));
    let item2 = task(&mut w, &outcome, &workhorse, "Nudged");
    let sleeper = worker_claims(&mut w, &project, &workhorse, &item2);
    w.pass(31 * MINUTE);
    assert_eq!(events_of(&w.tick(), EventKind::ItemClaimNudged).len(), 1);
    assert!(!thread_row(&w, &sleeper).queued.is_empty(), "the premise: the nudge waits in its queue");
    w.pass(2 * HOUR);
    assert_eq!(events_of(&w.tick(), EventKind::ItemClaimReclaimed).len(), 1, "a queued nudge alone is no work");
    assert!(w.item(&item2).claim.is_none());
}

/// A wake set by `by` for `target`, due at `due_at`.
fn wake(w: &mut World, by: Actor, target: WakeTarget, due_at: Millis) -> WakeId {
    made(&w.ok(by, Command::WakeSet(WakeSet { id: None, target, due_at: Some(due_at), event: None })))
}

/// The id of the row a board command made.
fn board_row<T: std::str::FromStr>(applied: &Applied) -> T
where
    T::Err: std::fmt::Debug,
{
    match &applied.output {
        Output::Board { board } => board.row.as_deref().expect("a row made").parse().expect("the id is of the kind asked for"),
        other => panic!("not a board result: {other:?}"),
    }
}

/// The worker's claim on `item` is its own ([`not_hives_to_take`]), and no
/// check-in names it stalled.
fn kept_for_its_wake(w: &mut World, project: &ProjectId, hive: &ThreadId, item: &ItemId, worker: &ThreadId, what: &str) {
    assert!(!stalled_named(w, project, item), "{what}: not stalled");
    not_hives_to_take(w, project, hive, item, worker, what);
}

/// Hive neither hands the worker's claim on `item` on nor reclaims it, both
/// told what the thread waits on.
fn not_hives_to_take(w: &mut World, project: &ProjectId, hive: &ThreadId, item: &ItemId, worker: &ThreadId, what: &str) {
    let refused = w.refused(World::agent(hive), hold(item, Holder::Agent { role: None }, Some("take over")));
    assert!(matches!(refused, Rejected::Conflict { .. }), "{what}: {refused:?}");
    let said = refused.to_string();
    assert!(said.contains(worker.as_str()) && said.contains("set to wake it") && said.contains("thread_send"), "{what}: {said}");
    let results = reclaim(w, World::agent(hive), project, &[item]);
    let found = result_of(&results, item);
    assert_eq!(found.code.as_deref(), Some("thread_busy"), "{what}: {found:?}");
    assert!(found.error.as_deref().unwrap_or_default().contains("set to wake it"), "{what}: {found:?}");
    let kept = w.item(item);
    assert!(kept.claim.as_ref().is_some_and(|c| c.thread == *worker) && kept.fenced.is_none(), "{what}: {kept:?}");
}

/// A worker at rest until something set to wake it does (a wake of its own,
/// one on its item, a board watch, a live board schedule) waits, and is not
/// stranded: its claim is never handed on or reclaimed by Hive, named or
/// counted stalled, nudged or swept, until that is gone.
#[test]
fn something_set_to_wake_a_thread_keeps_its_claim() {
    type Set = fn(&mut World, &ThreadId, &ItemId) -> Command;
    let cases: [(&str, Set); 4] = [
        ("a wake of its own", |w, worker, _| {
            let at = w.now + 10 * DAY;
            let wake = wake(w, World::agent(worker), WakeTarget::Thread { thread: worker.clone() }, at);
            Command::WakeCancel(OnWake { wake })
        }),
        ("a wake on its item", |w, worker, item| {
            let at = w.now + 10 * DAY;
            let wake = wake(w, World::agent(worker), WakeTarget::Item { item: item.clone() }, at);
            Command::WakeCancel(OnWake { wake })
        }),
        ("a board watch", |w, worker, _| {
            let args = BoardWatchArgs { scope: Some("*".into()), on: vec![WatchOn::Reply], ..BoardWatchArgs::default() };
            Command::BoardUnwatch(OnBoardWatch { watch: board_row(&w.ok(World::agent(worker), Command::BoardWatch(args))) })
        }),
        ("a board schedule", |w, worker, _| {
            let args = BoardScheduleArgs { body: "Look at the deploy".into(), in_secs: Some(10 * 24 * 3600), wake_only: true, ..BoardScheduleArgs::default() };
            Command::BoardScheduleCancel(OnBoardSchedule { schedule: board_row(&w.ok(World::agent(worker), Command::BoardSchedule(args))) })
        }),
    ];
    for (what, set) in cases {
        let mut w = World::new();
        let (project, hive, outcome, workhorse) = launch(&mut w, "Spring launch");
        let item = task(&mut w, &outcome, &workhorse, "Swap the build in");
        let worker = worker_claims(&mut w, &project, &workhorse, &item);
        assert!(stalled_named(&w, &project, &item), "the premise: an idle claim is named");
        let undo = set(&mut w, &worker, &item);
        kept_for_its_wake(&mut w, &project, &hive, &item, &worker, what);

        // Past the nudge, the reclaim and the check-ins that count: untouched.
        for _ in 0..30 {
            w.pass(HOUR);
            let ticked = w.tick();
            assert!(events_of(&ticked, EventKind::ItemClaimNudged).is_empty() && events_of(&ticked, EventKind::ItemClaimReclaimed).is_empty(), "{what}");
        }
        let claim = w.item(&item).claim.unwrap_or_else(|| panic!("{what}: its claim is kept"));
        assert!(claim.thread == worker && claim.nudged_at.is_none() && claim.idle_check_ins == 0, "{what}: {claim:?}");
        kept_for_its_wake(&mut w, &project, &hive, &item, &worker, what);

        // Gone, the claim is an idle one again, Hive's to take.
        w.ok(World::agent(&worker), undo);
        assert!(stalled_named(&w, &project, &item), "{what}, gone");
        w.ok(World::agent(&hive), hold(&item, Holder::Agent { role: None }, None));
        assert!(w.item(&item).fenced.is_some_and(|f| f.thread == worker), "{what}, gone");
    }
}

/// The member's word stands over a claim kept for a wake, as over any.
#[test]
fn the_member_hands_on_a_claim_kept_for_a_wake() {
    let mut w = World::new();
    let (project, _, outcome, workhorse) = launch(&mut w, "Spring launch");
    let item = task(&mut w, &outcome, &workhorse, "Swap the build in");
    let worker = worker_claims(&mut w, &project, &workhorse, &item);
    let at = w.now + DAY;
    wake(&mut w, World::agent(&worker), WakeTarget::Thread { thread: worker.clone() }, at);
    w.ok(w.member(), hold(&item, Holder::Agent { role: None }, None));
    let taken = w.item(&item);
    assert!(taken.claim.is_none() && taken.fenced.is_some_and(|f| f.thread == worker));
}

/// The wake a claim was kept for fires on the tick that also sweeps: the
/// claim is not taken then, in the moment before the turn it brings, but
/// idle from that wake on. So for one on the thread and one on its item.
#[test]
fn a_wake_that_fires_starts_the_idle_clock_afresh() {
    for on_item in [false, true] {
        let mut w = World::new();
        let (project, _, outcome, workhorse) = launch(&mut w, "Spring launch");
        w.ok(w.member(), command("project.set_check_in_policy", json!({ "project": project, "nudge_idle_mins": 30, "reclaim_idle_mins": 120 })));
        let item = task(&mut w, &outcome, &workhorse, "Swap the build in");
        let worker = worker_claims(&mut w, &project, &workhorse, &item);
        let target = if on_item { WakeTarget::Item { item: item.clone() } } else { WakeTarget::Thread { thread: worker.clone() } };
        let at = w.now + 5 * HOUR;
        wake(&mut w, World::agent(&worker), target, at);
        w.pass(5 * HOUR);
        let ticked = w.tick();
        assert_eq!(events_of(&ticked, EventKind::WakeFired).len(), 1, "the premise: it fired");
        assert!(events_of(&ticked, EventKind::ItemClaimNudged).is_empty() && events_of(&ticked, EventKind::ItemClaimReclaimed).is_empty(), "on the item: {on_item}");
        assert!(w.item(&item).claim.is_some_and(|c| c.thread == worker), "on the item: {on_item}");
        // Nothing else to wake it and no turn came: idle since that wake.
        w.pass(119 * MINUTE);
        assert!(events_of(&w.tick(), EventKind::ItemClaimReclaimed).is_empty(), "on the item: {on_item}");
        w.pass(24 * HOUR);
        w.tick();
        assert!(w.item(&item).claim.is_none(), "taken back once idle long enough: on the item: {on_item}");
    }
}

/// An item that waits on a time or an event, by its worker's own word, keeps
/// that worker's claim: the wake its wait set is told to it. Hive neither
/// hands it on nor reclaims it, the check-in names it as waiting, the sweep
/// leaves it, and the wait's end starts its idle clock afresh.
#[test]
fn an_items_own_wait_on_a_time_or_an_event_keeps_its_claim() {
    for on_time in [true, false] {
        let mut w = World::new();
        let (project, hive, outcome, workhorse) = launch(&mut w, "Spring launch");
        w.ok(w.member(), command("project.set_check_in_policy", json!({ "project": project, "nudge_idle_mins": 30, "reclaim_idle_mins": 120 })));
        let item = task(&mut w, &outcome, &workhorse, "Swap the build in");
        let worker = worker_claims(&mut w, &project, &workhorse, &item);
        let on = if on_time { WaitOn::Time { at: w.now + 5 * HOUR } } else { WaitOn::Event { pattern: "deploy.done".into() } };
        let what = format!("{on:?}");
        let wait = |on: Vec<WaitOn>| {
            let on = on.into_iter().map(|on| NewWait { on, stuck_after: None, when: None, on_skip: Default::default() }).collect();
            Command::ItemWait(ItemWait { item: item.clone(), on, replace: true })
        };
        let named_waiting = |w: &World| {
            let (digest, _) = w.store.check_in_digest(&project, w.now, None, Some(&pill_record::ReadGate::open())).unwrap();
            digest.stalled.iter().any(|s| s.item == item && s.waiting && !s.sweep_eligible)
        };
        w.ok(World::agent(&worker), wait(vec![on.clone()]));
        for _ in 0..4 {
            not_hives_to_take(&mut w, &project, &hive, &item, &worker, &what);
            assert!(named_waiting(&w), "{what}: named, as waiting");
            w.pass(HOUR);
            let ticked = w.tick();
            assert!(events_of(&ticked, EventKind::ItemClaimNudged).is_empty() && events_of(&ticked, EventKind::ItemClaimReclaimed).is_empty(), "{what}");
        }
        if on_time {
            // Its time comes, on the tick that also sweeps.
            w.pass(HOUR);
            let ticked = w.tick();
            assert_eq!(events_of(&ticked, EventKind::WakeFired).len(), 1, "the premise: it fired");
            assert!(events_of(&ticked, EventKind::ItemClaimNudged).is_empty() && events_of(&ticked, EventKind::ItemClaimReclaimed).is_empty(), "{what}");
            assert!(w.item(&item).claim.is_some_and(|c| c.thread == worker), "{what}");
        } else {
            w.ok(World::agent(&worker), wait(Vec::new()));
        }
        // It waits on nothing now: an idle claim again, Hive's to take.
        let results = reclaim(&mut w, World::agent(&hive), &project, &[&item]);
        assert!(result_of(&results, &item).ok, "{what}, over: {results:?}");
        assert!(w.item(&item).fenced.is_some_and(|f| f.thread == worker), "{what}, over");
    }
}

/// A claim nudged and not renewed is kept by no wake set since: it stays
/// named, Hive's to take, and is swept on time, never held until that wake
/// only to be taken back as it fires. Renewed, it is kept, and the tick its
/// wake fires on leaves it to the turn that brings.
#[test]
fn a_nudged_claim_is_kept_for_a_wake_only_once_renewed() {
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Then {
        Swept,
        Reclaimed,
        HandedOn,
        Renewed,
    }
    for on_item in [false, true] {
        for then in [Then::Swept, Then::Reclaimed, Then::HandedOn, Then::Renewed] {
            let what = format!("{then:?}, on the item: {on_item}");
            let mut w = World::new();
            let (project, hive, outcome, workhorse) = launch(&mut w, "Spring launch");
            w.ok(w.member(), command("project.set_check_in_policy", json!({ "project": project, "nudge_idle_mins": 30, "reclaim_idle_mins": 120 })));
            let item = task(&mut w, &outcome, &workhorse, "Swap the build in");
            let worker = worker_claims(&mut w, &project, &workhorse, &item);
            w.pass(31 * MINUTE);
            w.tick();
            assert!(w.item(&item).claim.is_some_and(|c| c.nudged_at.is_some()), "the premise: nudged");
            let target = if on_item { WakeTarget::Item { item: item.clone() } } else { WakeTarget::Thread { thread: worker.clone() } };
            let at = w.now + 5 * HOUR;
            wake(&mut w, World::agent(&worker), target, at);
            assert!(stalled_named(&w, &project, &item), "{what}: a wake alone clears no nudge");
            match then {
                Then::Swept => {
                    w.pass(90 * MINUTE);
                    let ticked = w.tick();
                    assert!(events_of(&ticked, EventKind::WakeFired).is_empty(), "the premise: long before its wake");
                    assert_eq!(events_of(&ticked, EventKind::ItemClaimReclaimed).len(), 1, "{what}: on time");
                }
                Then::Reclaimed => {
                    let results = reclaim(&mut w, World::agent(&hive), &project, &[&item]);
                    assert!(result_of(&results, &item).ok, "{what}: {results:?}");
                }
                Then::HandedOn => {
                    w.ok(World::agent(&hive), hold(&item, Holder::Agent { role: None }, None));
                }
                Then::Renewed => {
                    w.ok(World::agent(&worker), Command::ItemRenew(ItemClaim { item: item.clone(), thread: None, lease: 50 * HOUR }));
                    kept_for_its_wake(&mut w, &project, &hive, &item, &worker, &what);
                    w.pass(5 * HOUR);
                    let ticked = w.tick();
                    assert_eq!(events_of(&ticked, EventKind::WakeFired).len(), 1, "the premise: it fired");
                    assert!(events_of(&ticked, EventKind::ItemClaimReclaimed).is_empty(), "{what}");
                }
            }
            let row = w.item(&item);
            if then == Then::Renewed {
                assert!(row.claim.is_some_and(|c| c.thread == worker) && row.fenced.is_none(), "{what}");
            } else {
                assert!(row.claim.is_none() && row.fenced.is_some_and(|f| f.thread == worker), "{what}");
            }
        }
    }
}

/// A thread at Home that watches another project's board, or has a schedule
/// on it, is woken by neither while that project is paused: neither keeps
/// its claim here until that project resumes.
#[test]
fn a_paused_projects_board_keeps_no_claim() {
    for schedule in [false, true] {
        let mut w = World::new();
        let (project, hive, outcome, workhorse) = launch(&mut w, "Spring launch");
        let (other, ..) = launch(&mut w, "Autumn fair");
        let item = task(&mut w, &outcome, &workhorse, "Swap the build in");
        let home: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(new_thread(None, "At Home"))));
        claim_for(&mut w, &home, &item, 50 * HOUR);
        assert!(stalled_named(&w, &project, &item), "the premise: governed, and idle");
        let set = if schedule {
            Command::BoardSchedule(BoardScheduleArgs { project: Some(other.clone()), body: "Look at the fair".into(), in_secs: Some(10 * 24 * 3600), wake_only: true, ..BoardScheduleArgs::default() })
        } else {
            Command::BoardWatch(BoardWatchArgs { project: Some(other.clone()), scope: Some("*".into()), on: vec![WatchOn::Reply], ..BoardWatchArgs::default() })
        };
        w.ok(World::agent(&home), set);
        let what = format!("a schedule: {schedule}");
        kept_for_its_wake(&mut w, &project, &hive, &item, &home, &what);
        w.ok(w.member(), Command::ProjectPause(ProjectPause { project: other.clone(), reason: "On hold".into(), keep: Keep::default() }));
        assert!(stalled_named(&w, &project, &item), "{what}: paused");
        w.ok(w.member(), Command::ProjectResume(OnProject { project: other.clone() }));
        kept_for_its_wake(&mut w, &project, &hive, &item, &home, &what);
        w.ok(w.member(), Command::ProjectPause(ProjectPause { project: other, reason: "On hold".into(), keep: Keep::default() }));
        w.ok(World::agent(&hive), hold(&item, Holder::Agent { role: None }, None));
        assert!(w.item(&item).fenced.is_some_and(|f| f.thread == home), "{what}: paused, Hive's to take");
    }
}

/// A claim whose thread's last turn failed is a dead one, a wake to come or
/// not: named failed, Hive's to take, and taken back on time by the sweep.
#[test]
fn a_dead_claim_is_kept_by_no_wake() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w, "Spring launch");
    let by_hive = task(&mut w, &outcome, &workhorse, "Hive takes it");
    let swept = task(&mut w, &outcome, &workhorse, "The sweep takes it");
    for item in [&by_hive, &swept] {
        let worker = worker_claims(&mut w, &project, &workhorse, item);
        let at = w.now + 10 * DAY;
        wake(&mut w, World::agent(&worker), WakeTarget::Thread { thread: worker.clone() }, at);
        assert!(!stalled_named(&w, &project, item), "the premise: kept while its thread is well");
        takes_a_turn(&mut w, &worker, HowEnded::Failed);
        assert!(stalled_named(&w, &project, item), "a dead claim is named");
    }
    let results = reclaim(&mut w, World::agent(&hive), &project, &[&by_hive]);
    assert!(result_of(&results, &by_hive).ok, "{results:?}");
    w.pass(DAY);
    w.tick();
    assert!(w.item(&swept).claim.is_none(), "the sweep takes it back");
}

/// The wake that stands for the event an item closes on comes to close it,
/// never to wake its worker: it keeps no claim.
#[test]
fn the_event_an_item_closes_on_keeps_no_claim() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w, "Spring launch");
    let mut file = item_under(&outcome, "Closes on the release");
    file.holder = Some(Holder::Agent { role: Some(workhorse.clone()) });
    file.auto_dispatch = Some(false);
    file.closes_on = ClosesOn::Event { pattern: "release.published".into() };
    let item = w.file(w.member(), file).0;
    let worker = worker_claims(&mut w, &project, &workhorse, &item);
    assert!(stalled_named(&w, &project, &item));
    w.ok(World::agent(&hive), hold(&item, Holder::Agent { role: None }, None));
    assert!(w.item(&item).fenced.is_some_and(|f| f.thread == worker));
}

// ------------------------------------------------------------ 2. item.hold

/// Hive's hand-on of a claim whose thread runs a job is refused, naming
/// that thread; the claim is kept.
#[test]
fn hive_never_hands_on_a_claim_whose_thread_is_at_work() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w, "Spring launch");
    let item = task(&mut w, &outcome, &workhorse, "Build it");
    let worker = worker_claims(&mut w, &project, &workhorse, &item);
    own_job(&mut w, &worker);
    let refused = w.refused(World::agent(&hive), hold(&item, Holder::Agent { role: Some(workhorse.clone()) }, Some("re-dispatch")));
    assert!(matches!(refused, Rejected::Conflict { .. }), "{refused:?}");
    let said = refused.to_string();
    assert!(said.contains(worker.as_str()) && said.contains("live claim"), "{said}");
    let kept = w.item(&item);
    assert!(kept.claim.as_ref().is_some_and(|c| c.thread == worker) && kept.fenced.is_none(), "{kept:?}");
    assert!(!revoked_told(&w, &worker));

    // Running a turn, too.
    let item2 = task(&mut w, &outcome, &workhorse, "Build that");
    let runner = worker_claims(&mut w, &project, &workhorse, &item2);
    let started = w.hub(Command::HubTurnWanted(TurnWanted { thread: runner.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    assert_eq!(started.output, Output::Started);
    let refused = w.refused(World::agent(&hive), hold(&item2, Holder::Agent { role: None }, None));
    assert!(matches!(refused, Rejected::Conflict { .. }) && refused.to_string().contains(runner.as_str()), "{refused:?}");
}

/// The worker Hive's `item.batch` starts on `item`: its claim made, its
/// opening waiting in its queue, no turn of it wanted yet.
fn dispatched(w: &mut World, hive: &ThreadId, project: &ProjectId, role: &RoleId, item: &ItemId) -> ThreadId {
    let results = match w.ok(World::agent(hive), command("item.batch", json!({ "project": project, "action": "dispatch", "items": [item], "role": role }))).output {
        Output::Batched { results, .. } => results,
        other => panic!("a batch answered {other:?}"),
    };
    let worker = result_of(&results, item).thread.clone().unwrap_or_else(|| panic!("not started: {results:?}"));
    let row = thread_row(w, &worker);
    assert!(row.state == ThreadState::Asleep && row.queued.len() == 1, "the premise: its first turn still to come: {:?} {:?}", row.state, row.queued);
    assert!(w.item(item).claim.is_some_and(|c| c.thread == worker), "the premise: it claims the item");
    worker
}

/// `thread` runs a turn on what waits in its queue, which ends as `how`.
fn takes_a_turn(w: &mut World, thread: &ThreadId, how: HowEnded) {
    let started = w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    assert_eq!(started.output, Output::Started);
    let row = thread_row(w, thread);
    for message in row.queued {
        w.hub(Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: message.id })).unwrap();
    }
    let reason = (how != HowEnded::Completed).then(|| "the provider is down".to_owned());
    w.hub(Command::HubTurnEnd(TurnEnd { thread: thread.clone(), turn: row.turn, how, reason })).unwrap();
}

/// Two Hive threads place one item seconds apart: the worker the first
/// started keeps its claim from the second's hand-on and reclaim, though
/// its first turn is still to come (`itm_01MA8X33EYAZGHMRA1BRWPZSJX`). Once
/// that turn is over the claim is an idle one, Hive's to take.
#[test]
fn hive_never_takes_a_claim_a_dispatch_just_started() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w, "Spring launch");
    let second = w.discussion(&project, "Hive, second desk");
    let item = task(&mut w, &outcome, &workhorse, "Review the notes");
    let worker = dispatched(&mut w, &hive, &project, &workhorse, &item);
    let before = w.item(&item);
    let opening = thread_row(&w, &worker).queued[0].id.clone();

    for by in [&second, &hive] {
        let refused = w.refused(World::agent(by), hold(&item, Holder::Agent { role: Some(workhorse.clone()) }, Some("to the warm one")));
        assert!(matches!(refused, Rejected::Conflict { .. }), "{refused:?}");
        let said = refused.to_string();
        assert!(said.contains(worker.as_str()) && said.contains("just started") && said.contains(&opening) && said.contains("thread.queued_cancel"), "{said}");
        let results = reclaim(&mut w, World::agent(by), &project, &[&item]);
        let found = result_of(&results, &item);
        assert!(!found.ok && found.code.as_deref() == Some("thread_running"), "{found:?}");
    }
    let kept = w.item(&item);
    assert_eq!(kept.claim.map(|c| (c.thread, c.epoch)), before.claim.map(|c| (c.thread, c.epoch)), "the claim is kept");
    assert!(kept.fenced.is_none() && kept.past_claims.len() == before.past_claims.len(), "no claim ended");
    assert_eq!(thread_row(&w, &worker).queued.len(), 1, "its opening alone waits: it is told nothing");

    takes_a_turn(&mut w, &worker, HowEnded::Completed);
    w.ok(World::agent(&second), hold(&item, Holder::Agent { role: None }, None));
    assert!(w.item(&item).fenced.is_some_and(|f| f.thread == worker), "idle now: handed on, its thread fenced");
}

/// An opening that will not run keeps no claim: taken off the queue, or put
/// back as its turn failed, the claim is Hive's to take. The member's
/// hand-on never waits for any of it.
#[test]
fn an_opening_that_will_not_run_keeps_no_claim() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w, "Spring launch");

    let cancelled = task(&mut w, &outcome, &workhorse, "Called off");
    let worker = dispatched(&mut w, &hive, &project, &workhorse, &cancelled);
    let opening = thread_row(&w, &worker).queued[0].id.clone();
    w.ok(World::agent(&hive), Command::ThreadQueuedCancel(QueuedOne { thread: worker.clone(), message: opening }));
    w.ok(World::agent(&hive), hold(&cancelled, Holder::Agent { role: None }, None));
    assert!(w.item(&cancelled).claim.is_none(), "as its refusal says, cancelled first");

    let failed = task(&mut w, &outcome, &workhorse, "Provider down");
    let worker = dispatched(&mut w, &hive, &project, &workhorse, &failed);
    let text = thread_row(&w, &worker).queued[0].text.clone();
    takes_a_turn(&mut w, &worker, HowEnded::Failed);
    w.hub(Command::HubSteerFolded(SteerFolded { front: true, failed: true, ..SteerFolded::plain(worker.clone(), text, Actor::Hub, Vec::new(), None) })).unwrap();
    assert_eq!(thread_row(&w, &worker).queued.len(), 1, "the premise: put back");
    let results = reclaim(&mut w, World::agent(&hive), &project, &[&failed]);
    assert!(result_of(&results, &failed).ok, "a failed claim is Hive's to take back: {results:?}");

    let overridden = task(&mut w, &outcome, &workhorse, "Mine now");
    let worker = dispatched(&mut w, &hive, &project, &workhorse, &overridden);
    w.ok(w.member(), hold(&overridden, Holder::Outside { who: "Reviewer".into() }, None));
    assert!(w.item(&overridden).fenced.is_some_and(|f| f.thread == worker));
}

/// A worker Hive dispatched on a new task `title`, whose first turn failed
/// before its opening was handed over (its provider refused, no room lent):
/// that opening is in its queue still, under its own id, and `beside` it
/// what the member wrote before the turn failed. With its task and opening.
fn could_not_start(w: &mut World, of: &(ProjectId, ThreadId, OutcomeId, RoleId), title: &str, beside: Option<&str>) -> (ItemId, ThreadId, String) {
    let (project, hive, outcome, workhorse) = of;
    let item = task(w, outcome, workhorse, title);
    let worker = dispatched(w, hive, project, workhorse, &item);
    let opening = thread_row(w, &worker).queued[0].id.clone();
    if let Some(text) = beside {
        write(w, &worker, text);
    }
    let started = w.hub(Command::HubTurnWanted(TurnWanted { thread: worker.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    assert_eq!(started.output, Output::Started);
    let turn = thread_row(w, &worker).turn;
    w.pass(SECOND);
    w.hub(Command::HubTurnEnd(TurnEnd { thread: worker.clone(), turn, how: HowEnded::Failed, reason: Some("the provider is down".into()) })).unwrap();
    w.pass(SECOND);
    let row = thread_row(w, &worker);
    assert!(row.state == ThreadState::Warm && row.last_turn.as_ref().is_some_and(|t| t.how == HowEnded::Failed), "the premise: {:?} {:?}", row.state, row.last_turn);
    assert!(opening.starts_with("dispatch:") && row.queued[0].id == opening, "the premise: never handed over: {:?}", row.queued);
    assert_eq!(row.queued.len(), 1 + usize::from(beside.is_some()), "the premise: {:?}", row.queued);
    assert!(w.item(&item).claim.is_some_and(|c| c.thread == worker), "the premise: it claims the item still");
    (item, worker, opening)
}

/// The member writes `text` to `thread`.
fn write(w: &mut World, thread: &ThreadId, text: &str) {
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: thread.clone(), text: text.into(), mentions: Vec::new(), execution_target: None, draft: None }));
}

/// Hive takes `item` from `worker`: handed on, or taken back by a batch.
/// Either way the claim ends and the worker is fenced. What it did.
fn taken_from(w: &mut World, of: &(ProjectId, ThreadId, OutcomeId, RoleId), item: &ItemId, worker: &ThreadId, by_hold: bool) -> Vec<Event> {
    let (project, hive, ..) = of;
    let done = if by_hold {
        w.ok(World::agent(hive), hold(item, Holder::Agent { role: None }, None))
    } else {
        w.ok(World::agent(hive), command("item.batch", json!({ "project": project, "action": "reclaim", "items": [item] })))
    };
    if let Output::Batched { results, .. } = &done.output {
        assert!(result_of(results, item).ok, "{results:?}");
    }
    let row = w.item(item);
    assert!(row.claim.is_none_or(|c| c.thread != *worker) && row.fenced.is_some_and(|f| f.thread == *worker), "taken, its thread fenced");
    done.events
}

/// The messages of `thread` the events say were cancelled, and queued.
fn cancelled_and_queued(events: &[Event], thread: &ThreadId) -> (Vec<String>, usize) {
    let of = |kind: EventKind| events.iter().filter(move |e| e.kind == kind && e.row.id == thread.as_str());
    (of(EventKind::ThreadQueuedCancelled).map(|e| e.detail["message"].as_str().unwrap().to_owned()).collect(), of(EventKind::ThreadMessageQueued).count())
}

/// A worker whose first turn failed before its opening was handed over has a
/// failed claim, as the digest says, so Hive's hand-on and reclaim each take
/// it. The opening goes with the claim, so no later turn runs the task taken
/// from it, and nothing is queued that would ask for one.
#[test]
fn a_first_turn_that_could_not_start_keeps_no_claim() {
    let mut w = World::new();
    let of = launch(&mut w, "Spring launch");
    for by_hold in [true, false] {
        let (item, worker, opening) = could_not_start(&mut w, &of, if by_hold { "Handed on" } else { "Taken back" }, None);
        let events = taken_from(&mut w, &of, &item, &worker, by_hold);
        assert!(!revoked_told(&w, &worker), "nothing of it is to come: never woken to be told: {}", told(&w, &worker));
        assert!(thread_row(&w, &worker).queued.is_empty(), "no turn finds its opening: {:?}", thread_row(&w, &worker).queued);
        assert_eq!(cancelled_and_queued(&events, &worker), (vec![opening], 0), "said to be cancelled, so the runner lets go of it");
    }
}

/// What the member wrote to such a worker is kept, whether before its turn
/// failed or since: it is what the next turn takes, never the task taken
/// from it, and the worker is told of that behind it.
#[test]
fn words_beside_a_failed_opening_outlive_it_and_the_worker_is_told() {
    let mut w = World::new();
    let of = launch(&mut w, "Spring launch");
    for (since, by_hold) in [(true, true), (true, false), (false, true), (false, false)] {
        let title = format!("Since {since}, held {by_hold}");
        let (item, worker, opening) = could_not_start(&mut w, &of, &title, (!since).then_some("Mind the margins"));
        if since {
            write(&mut w, &worker, "Mind the margins");
        }
        let before = thread_row(&w, &worker).queued;
        assert!(before.len() == 2 && before[0].id == opening, "the premise: {before:?}");
        let events = taken_from(&mut w, &of, &item, &worker, by_hold);
        let row = thread_row(&w, &worker);
        assert!(row.queued.len() == 2 && row.queued[0] == before[1], "{title}: his words are kept as they were, at the head: {:?}", row.queued);
        assert!(row.queued[1].id.starts_with(TOLD) && revoked_told(&w, &worker), "{title}: told behind them: {:?}", row.queued);
        assert_eq!(cancelled_and_queued(&events, &worker).0, vec![opening], "{title}");
        let started = w.hub(Command::HubTurnWanted(TurnWanted { thread: worker.clone(), person_waiting: true, move_up_only_if_queued: false })).unwrap();
        assert_eq!(started.output, Output::Started);
        assert_eq!(thread_row(&w, &worker).may_take(), Some(before[1].id.as_str()), "{title}: his words are what runs");
    }
}

/// One that holds another open claim keeps its opening as it is, and is not
/// woken by being told; as the last claim is taken the opening goes.
#[test]
fn a_failed_opening_stays_while_its_worker_claims_anything_else() {
    let mut w = World::new();
    let of = launch(&mut w, "Spring launch");
    let (item, worker, opening) = could_not_start(&mut w, &of, "First", None);
    let other = task(&mut w, &of.2, &of.3, "Second");
    claim_for(&mut w, &worker, &other, HOUR);
    let before = thread_row(&w, &worker).queued;
    let events = taken_from(&mut w, &of, &item, &worker, true);
    assert_eq!(thread_row(&w, &worker).queued, before, "untouched");
    assert_eq!(cancelled_and_queued(&events, &worker), (vec![], 0));
    let events = taken_from(&mut w, &of, &other, &worker, false);
    assert_eq!(cancelled_and_queued(&events, &worker), (vec![opening], 0), "its last claim");
}

/// A turn that failed on an opening it was handed leaves what waited behind
/// it to run next: that worker still hears its claim was taken.
#[test]
fn words_behind_an_opening_that_ran_still_bring_the_word() {
    let mut w = World::new();
    let of = launch(&mut w, "Spring launch");
    let item = task(&mut w, &of.2, &of.3, "Ran and failed");
    let worker = dispatched(&mut w, &of.1, &of.0, &of.3, &item);
    write(&mut w, &worker, "Mind the margins");
    let opening = thread_row(&w, &worker).queued[0].id.clone();
    w.hub(Command::HubTurnWanted(TurnWanted { thread: worker.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    w.hub(Command::HubQueuedSent(QueuedOne { thread: worker.clone(), message: opening })).unwrap();
    let turn = thread_row(&w, &worker).turn;
    w.pass(SECOND);
    w.hub(Command::HubTurnEnd(TurnEnd { thread: worker.clone(), turn, how: HowEnded::Failed, reason: Some("the harness refused".into()) })).unwrap();
    assert_eq!(thread_row(&w, &worker).queued.len(), 1, "the premise: his words alone wait");
    let events = taken_from(&mut w, &of, &item, &worker, true);
    assert_eq!(cancelled_and_queued(&events, &worker).0, Vec::<String>::new());
    assert!(revoked_told(&w, &worker), "{:?}", thread_row(&w, &worker).queued);
}

/// Hive may hand on an idle thread's claim: cleared, the thread fenced off
/// (its late close refused), and never woken to be told.
#[test]
fn hive_hands_on_an_idle_claim_and_fences_its_thread() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w, "Spring launch");
    let item = task(&mut w, &outcome, &workhorse, "Idle task");
    let worker = worker_claims(&mut w, &project, &workhorse, &item);
    let epoch = w.item(&item).claim.unwrap().epoch;
    w.ok(World::agent(&hive), hold(&item, Holder::Agent { role: None }, Some("taking it back")));
    let held = w.item(&item);
    assert!(held.claim.is_none(), "{held:?}");
    let fenced = held.fenced.expect("fenced");
    assert_eq!((fenced.thread, fenced.epoch), (worker.clone(), epoch));
    assert!(fenced.why.contains("item_hold") && fenced.why.contains("taking it back"), "{}", fenced.why);
    assert!(!revoked_told(&w, &worker), "an idle thread is never woken for it");
    let late = w.refused(World::agent(&worker), close_by(&item));
    assert!(matches!(late, Rejected::Conflict { .. }), "{late:?}");
}

/// The member's hand-on stands over a thread at work: cleared, fenced, and
/// the thread told at once to stop.
#[test]
fn the_members_hand_on_stands_and_tells_the_thread_at_work() {
    let mut w = World::new();
    let (project, _, outcome, workhorse) = launch(&mut w, "Spring launch");
    let item = task(&mut w, &outcome, &workhorse, "Ship the build");
    let worker = worker_claims(&mut w, &project, &workhorse, &item);
    own_job(&mut w, &worker);
    w.ok(w.member(), hold(&item, Holder::Outside { who: "Reviewer".into() }, Some("I'll take it from here")));
    let held = w.item(&item);
    assert!(held.claim.is_none() && held.fenced.as_ref().is_some_and(|f| f.thread == worker), "{held:?}");
    let said = told(&w, &worker);
    assert!(said.contains(REVOKED) && said.contains(item.as_str()) && said.contains("Ship the build"), "{said}");
    assert!(said.contains("Stop your work on it") && said.contains("I'll take it from here"), "{said}");
}

/// A thread handing on its own claim (or its helper doing so) is never
/// fenced nor told.
#[test]
fn a_threads_own_hand_on_fences_nothing() {
    let mut w = World::new();
    let (project, _, outcome, workhorse) = launch(&mut w, "Spring launch");
    let item = task(&mut w, &outcome, &workhorse, "Mine");
    let worker = worker_claims(&mut w, &project, &workhorse, &item);
    own_job(&mut w, &worker);
    w.ok(World::agent(&worker), hold(&item, Holder::Outside { who: "Reviewer".into() }, None));
    let held = w.item(&item);
    assert!(held.claim.is_none() && held.fenced.is_none(), "{held:?}");
    assert!(!revoked_told(&w, &worker));

    let item2 = task(&mut w, &outcome, &workhorse, "Mine too");
    let lead = worker_claims(&mut w, &project, &workhorse, &item2);
    let helper = helper_of(&mut w, &lead, &project);
    own_job(&mut w, &lead);
    w.ok(World::agent(&helper), hold(&item2, Holder::Outside { who: "Reviewer".into() }, None));
    let held = w.item(&item2);
    assert!(held.claim.is_none() && held.fenced.is_none(), "{held:?}");
    assert!(!revoked_told(&w, &lead));
}

/// A claim the project's check-in does not govern (its thread another
/// project's) is never Hive's to hand on, whatever its thread does; the
/// member's hand-on goes.
#[test]
fn hive_never_hands_on_an_ungoverned_claim() {
    let mut w = World::new();
    let (a, _, a_work, a_role) = launch(&mut w, "Spring launch");
    let (_, hive_b, b_work, _) = launch(&mut w, "Autumn fair");
    let item = task(&mut w, &a_work, &a_role, "Far task");
    let worker = worker_claims(&mut w, &a, &a_role, &item);
    // Nor is it told that a wake is set for that thread.
    let at = w.now + DAY;
    wake(&mut w, World::agent(&worker), WakeTarget::Thread { thread: worker.clone() }, at);
    move_to(&mut w, &item, &b_work);
    let refused = w.refused(World::agent(&hive_b), hold(&item, Holder::Agent { role: None }, None));
    assert!(matches!(refused, Rejected::Conflict { .. }), "{refused:?}");
    let said = refused.to_string();
    assert!(said.contains(UNGOVERNED) && !said.contains(worker.as_str()), "{said}");
    assert!(w.item(&item).claim.is_some_and(|c| c.thread == worker));
    w.ok(w.member(), hold(&item, Holder::Agent { role: None }, None));
    assert!(w.item(&item).fenced.is_some_and(|f| f.thread == worker));
}

// ---------------------------------------------------------- 3. revocation

/// A lapsed lease is no claim taken: only a turn running now is steered,
/// told to claim it again if it is still at work on it or else stop (never
/// to cancel its work). A warm thread waiting on its own job, or an idle
/// one, is never woken for it, and a lapse fences neither.
#[test]
fn a_lapsed_lease_steers_only_a_running_turn() {
    let mut w = World::new();
    let (project, _, outcome, workhorse) = launch(&mut w, "Spring launch");
    let running = task(&mut w, &outcome, &workhorse, "Running");
    let busy = task(&mut w, &outcome, &workhorse, "Busy");
    let idle = task(&mut w, &outcome, &workhorse, "Idle");
    let runner = w.thread_in(&project, &workhorse, "Running worker");
    claim_for(&mut w, &runner, &running, 30 * MINUTE);
    let worker = w.thread_in(&project, &workhorse, "Busy worker");
    claim_for(&mut w, &worker, &busy, 30 * MINUTE);
    own_job(&mut w, &worker);
    let sleeper = w.thread_in(&project, &workhorse, "Idle worker");
    claim_for(&mut w, &sleeper, &idle, 30 * MINUTE);
    let started = w.hub(Command::HubTurnWanted(TurnWanted { thread: runner.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    assert_eq!(started.output, Output::Started);
    w.pass(31 * MINUTE);
    let ticked = w.tick();
    assert_eq!(events_of(&ticked, EventKind::ItemLeaseLapsed).len(), 3);

    // The running turn: steered (or told, behind a told message) the lapse.
    let steered: Vec<String> = events_of(&ticked, EventKind::ThreadSteered)
        .into_iter()
        .filter(|e| e.row.id == runner.as_str())
        .map(|e| e.detail["text"].as_str().unwrap_or_default().to_owned())
        .collect();
    let said = format!("{}\n{}", steered.join("\n"), told(&w, &runner));
    assert!(said.contains(LAPSED) && said.contains(running.as_str()) && said.contains("claim it again"), "{said}");
    assert!(!said.contains(REVOKED) && !said.contains("was taken") && !said.contains("cancel"), "{said}");

    // Neither the warm thread waiting on its job nor the idle one is woken.
    assert!(thread_row(&w, &worker).queued.is_empty(), "{:?}", thread_row(&w, &worker).queued);
    assert!(thread_row(&w, &sleeper).queued.is_empty(), "{:?}", thread_row(&w, &sleeper).queued);
    assert!(events_of(&ticked, EventKind::ThreadSteered).iter().all(|e| e.row.id != worker.as_str() && e.row.id != sleeper.as_str()));
    for item in [&running, &busy, &idle] {
        assert!(w.item(item).fenced.is_none(), "a lapse fences nothing: {item}");
    }
}

/// Another thread taking over a lapsed lease tells the thread still at
/// work on it, which is fenced off.
#[test]
fn a_lapsed_claim_taken_over_tells_the_thread_at_work() {
    let mut w = World::new();
    let (project, _, outcome, workhorse) = launch(&mut w, "Spring launch");
    let item = task(&mut w, &outcome, &workhorse, "Contested");
    let first = w.thread_in(&project, &workhorse, "First");
    claim_for(&mut w, &first, &item, 30 * MINUTE);
    own_job(&mut w, &first);
    w.pass(31 * MINUTE);
    let second = w.thread_in(&project, &workhorse, "Second");
    claim_for(&mut w, &second, &item, HOUR);
    let it = w.item(&item);
    assert!(it.claim.is_some_and(|c| c.thread == second) && it.fenced.is_some_and(|f| f.thread == first));
    let said = told(&w, &first);
    assert!(said.contains(REVOKED) && said.contains(item.as_str()) && said.contains("another thread took the item"), "{said}");
}

/// A reclaim of a thread with a blocking ask open tells it, since the
/// ask's answer resumes it; an idle thread with nothing in flight is never
/// woken for it.
#[test]
fn a_reclaim_tells_a_thread_an_open_blocking_ask_resumes() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w, "Spring launch");
    let item = task(&mut w, &outcome, &workhorse, "Asked");
    let worker = worker_claims(&mut w, &project, &workhorse, &item);
    let ask = json!({
        "thread": worker,
        "title": "Ship the release notes?",
        "context": "The release notes for version 4 are written; publishing them puts them on the site before Friday's launch.",
        "parts": [{ "kind": "approve", "action": "Publish the notes", "does": "Puts them live.", "where": "The site", "undo": "Take them down." }],
        "blocking": true,
    });
    w.ok(World::agent(&worker), Command::AskRaise(serde_json::from_value(ask).expect("an ask")));
    let member = w.member();
    let results = reclaim(&mut w, member, &project, &[&item]);
    assert!(result_of(&results, &item).ok, "{results:?}");
    let said = told(&w, &worker);
    assert!(said.contains(REVOKED) && said.contains(item.as_str()), "{said}");

    // An idle thread with nothing in flight is never woken for it.
    let item2 = task(&mut w, &outcome, &workhorse, "Quiet");
    let sleeper = worker_claims(&mut w, &project, &workhorse, &item2);
    let results = reclaim(&mut w, World::agent(&hive), &project, &[&item2]);
    assert!(result_of(&results, &item2).ok, "{results:?}");
    assert!(!revoked_told(&w, &sleeper), "{}", told(&w, &sleeper));
}

/// A thread across a sealed wall from the item hears nothing of its
/// claim taken, however busy.
#[test]
fn a_thread_across_a_sealed_wall_is_never_told() {
    let mut w = World::new();
    let (a, _, a_work, a_role) = launch(&mut w, "Spring launch");
    let (s, _, s_work, _) = launch(&mut w, "Client A");
    seal(&mut w, &s);
    let item = task(&mut w, &a_work, &a_role, "Walled task");
    let worker = worker_claims(&mut w, &a, &a_role, &item);
    own_job(&mut w, &worker);
    move_to(&mut w, &item, &s_work);
    w.ok(w.member(), hold(&item, Holder::Agent { role: None }, None));
    assert!(w.item(&item).claim.is_none());
    let said = told(&w, &worker);
    assert!(!said.contains(REVOKED) && !said.contains(item.as_str()) && !said.contains("Walled task"), "{said}");
}

// ---------------------------------------------------------- 4. close burst

/// The project's hidden workers of `item`'s own scope.
fn item_workers(w: &World, item: &ItemId) -> Vec<ThreadId> {
    w.store
        .all::<Thread>()
        .unwrap()
        .into_iter()
        .filter(|t| matches!(t.origin.hub_scope(), Some(ReactionScope::Item { item: scoped }) if scoped == item))
        .map(|t| t.id)
        .collect()
}

/// Each worker of `item`'s own scope with what the hub told it: a close
/// that wakes one opens one or tells it a line.
fn item_wakes(w: &World, item: &ItemId) -> Vec<(ThreadId, String)> {
    item_workers(w, item).into_iter().map(|t| (t.clone(), told(w, &t))).collect()
}

/// The newest micro digest a thread was told, whole.
fn newest_micro_digest(w: &World, thread: &ThreadId) -> String {
    let text = told(w, thread);
    let at = text.rfind(MICRO_DIGEST_HEAD).unwrap_or_else(|| panic!("no micro digest in {text}"));
    let digest = &text[at..];
    let end = digest.find("\n- ").unwrap_or(digest.len());
    digest[..end].to_owned()
}

/// The third close in a burst wakes the one check-in its micro digest
/// opens: no worker of the closed item's own beside it.
#[test]
fn a_close_burst_wakes_one_hive_thread() {
    let mut w = World::new();
    let (project, _, outcome, workhorse) = launch(&mut w, "Spring launch");
    let closing: Vec<ItemId> = (0..3).map(|n| task(&mut w, &outcome, &workhorse, &format!("Step {n}"))).collect();
    drain(&mut w, &project);
    w.pass(HOUR);
    for (n, item) in closing.iter().enumerate() {
        let before = item_wakes(&w, item);
        let closed = w.close(item, "done");
        let micro = events_of(&closed.events, EventKind::ProjectMicroCheckIn);
        assert_eq!(micro.len(), usize::from(n == 2), "close {n}");
        if n == 2 {
            assert_eq!(micro[0].detail["trigger"], "close_burst");
            let thread: ThreadId = micro[0].detail["thread"].as_str().unwrap().parse().unwrap();
            assert!(newest_micro_digest(&w, &thread).contains(item.as_str()));
            assert_eq!(item_wakes(&w, item), before, "no item worker woken beside the micro check-in");
        }
        w.pass(MINUTE);
    }
}

/// When more closes wait than a line names, the newest are named, the one
/// the burst fires for among them.
#[test]
fn a_close_burst_always_names_the_close_it_fires_for() {
    let mut w = World::new();
    let (project, _, outcome, workhorse) = launch(&mut w, "Spring launch");
    let items: Vec<ItemId> = (0..11).map(|n| task(&mut w, &outcome, &workhorse, &format!("Step {n}"))).collect();
    drain(&mut w, &project);
    w.pass(HOUR);
    // The first burst fires on the third close; seven more within the
    // cool-down are counted, not fired.
    for item in &items[..10] {
        w.close(item, "done");
    }
    w.pass(pill_record::EVENT_COALESCE_MS);
    let last = &items[10];
    let before = item_wakes(&w, last);
    let closed = w.close(last, "done");
    let micro = events_of(&closed.events, EventKind::ProjectMicroCheckIn);
    assert_eq!(micro.len(), 1, "{:?}", closed.events.iter().map(|e| e.kind).collect::<Vec<_>>());
    let thread: ThreadId = micro[0].detail["thread"].as_str().unwrap().parse().unwrap();
    let digest = newest_micro_digest(&w, &thread);
    assert!(digest.contains(last.as_str()), "the close it fires for is named: {digest}");
    // The newest six of the eight counted (items 3..=10), newest first:
    // 10 down to 5, the close it fires for leading.
    let at: Vec<usize> = items[5..].iter().rev().map(|item| digest.find(item.as_str()).unwrap_or_else(|| panic!("{item} named: {digest}"))).collect();
    assert!(at.windows(2).all(|pair| pair[0] < pair[1]), "newest first: {digest}");
    for item in &items[3..5] {
        assert!(!digest.contains(item.as_str()), "{item} older, not named: {digest}");
    }
    assert!(digest.contains("+2 more"), "{digest}");
    assert_eq!(item_wakes(&w, last), before, "no item worker woken beside the micro check-in");
}

/// A burst whose digest is over its bytes gives up its oldest closes
/// first: the close it fires for, named first, is never cut.
#[test]
fn a_close_burst_over_its_bytes_keeps_the_close_it_fires_for() {
    let mut w = World::new();
    let (project, _, outcome, workhorse) = launch(&mut w, "Spring launch");
    let long = |n: usize| format!("{} {n}", "\u{1F680}".repeat(70));
    let items: Vec<ItemId> = (0..11).map(|n| task(&mut w, &outcome, &workhorse, &long(n))).collect();
    for n in 0..2 {
        let mut file = item_under(&outcome, &long(20 + n));
        file.holder = Some(Holder::Agent { role: Some(workhorse.clone()) });
        file.auto_dispatch = Some(false);
        file.waits_on = vec![waits_on_item(&items[10])];
        w.file(w.member(), file);
    }
    drain(&mut w, &project);
    w.pass(HOUR);
    // The first burst fires on the third close; seven more within the
    // cool-down are counted, not fired.
    for item in &items[..10] {
        w.close(item, "done");
    }
    w.pass(pill_record::EVENT_COALESCE_MS);
    let closed = w.close(&items[10], "done");
    let micro = events_of(&closed.events, EventKind::ProjectMicroCheckIn);
    assert_eq!(micro.len(), 1);
    let thread: ThreadId = micro[0].detail["thread"].as_str().unwrap().parse().unwrap();
    let digest = newest_micro_digest(&w, &thread);
    assert!(digest.len() <= MICRO_DIGEST_MOST_BYTES, "{}", digest.len());
    let line = digest.lines().find(|l| l.trim_start().starts_with("Closed:")).unwrap_or_else(|| panic!("a Closed line: {digest}"));
    // Eight counted, six at most named: cut further to fit.
    let named = items.iter().filter(|item| line.contains(item.as_str())).count();
    assert!(named < 6, "the premise: cut to fit its bytes: {line}");
    assert!(line.contains(items[10].as_str()), "the close it fires for is kept: {line}");
}

/// A wait on helpers with no end keeps a claim at work only while a helper
/// under it is: with none at work it blocks neither a reclaim, the idle
/// sweep, nor the fast reclaim of a dead claim.
#[test]
fn an_endless_helper_wait_is_work_only_while_a_helper_is() {
    let (mut w, path) = file_world("endless");
    let (project, hive, outcome, workhorse) = launch(&mut w, "Spring launch");
    let quiet = task(&mut w, &outcome, &workhorse, "Quiet helpers");
    let quiet_by = worker_claims(&mut w, &project, &workhorse, &quiet);
    helper_of(&mut w, &quiet_by, &project);
    write_thread(&path, &quiet_by, "helper_wait_indefinite", json!(true));
    let busy = task(&mut w, &outcome, &workhorse, "Busy helper");
    let busy_by = worker_claims(&mut w, &project, &workhorse, &busy);
    let helper = helper_of(&mut w, &busy_by, &project);
    write_thread(&path, &busy_by, "helper_wait_indefinite", json!(true));
    holds_work(&mut w, &helper, true);

    assert!(stalled_named(&w, &project, &quiet), "no helper at work: idle");
    assert!(!stalled_named(&w, &project, &busy), "a helper at work: moving");
    let results = reclaim(&mut w, World::agent(&hive), &project, &[&quiet, &busy]);
    assert!(result_of(&results, &quiet).ok, "{results:?}");
    assert_eq!(result_of(&results, &busy).code.as_deref(), Some("thread_busy"), "{results:?}");

    // A dead claim: its thread's last turn failed, waiting on helpers with
    // no end and none at work. Taken back on time.
    let dead = task(&mut w, &outcome, &workhorse, "Dead claim");
    let dead_by = worker_claims(&mut w, &project, &workhorse, &dead);
    helper_of(&mut w, &dead_by, &project);
    let started = w.hub(Command::HubTurnWanted(TurnWanted { thread: dead_by.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    assert_eq!(started.output, Output::Started);
    let turn = thread_row(&w, &dead_by).turn;
    w.hub(Command::HubTurnEnd(TurnEnd { thread: dead_by.clone(), turn, how: HowEnded::Failed, reason: Some("provider down".into()) })).unwrap();
    assert!(!matches!(thread_row(&w, &dead_by).state, ThreadState::Running | ThreadState::Queued), "the premise: the turn ended");
    write_thread(&path, &dead_by, "helper_wait_indefinite", json!(true));
    w.pass(31 * MINUTE);
    let ticked = w.tick();
    let reclaimed: Vec<&Event> = events_of(&ticked, EventKind::ItemClaimReclaimed).into_iter().filter(|e| e.row.id == dead.as_str()).collect();
    assert_eq!(reclaimed.len(), 1, "{:?}", ticked.iter().map(|e| e.kind).collect::<Vec<_>>());
    assert!(w.item(&busy).claim.is_some_and(|c| c.thread == busy_by), "a helper at work keeps it");
}

/// A close that opens no micro check-in wakes Hive for the item as before.
#[test]
fn a_lone_close_still_tells_hive_of_its_item() {
    let mut w = World::new();
    let (project, _, outcome, workhorse) = launch(&mut w, "Spring launch");
    let item = task(&mut w, &outcome, &workhorse, "Alone");
    drain(&mut w, &project);
    w.pass(HOUR);
    let closed = w.close(&item, "done");
    assert!(events_of(&closed.events, EventKind::ProjectMicroCheckIn).is_empty());
    let woken = w.store.all::<Thread>().unwrap().into_iter().filter(|t| told(&w, &t.id).contains("Closed: Alone")).count();
    assert_eq!(woken, 1, "Hive hears of the close, once");
}
