//! A hidden Hive coordinator stays reachable while the work it started is
//! under way, and a word for one archived since is never lost.
//!
//! - **Kept while its work is under way.** A hidden check-in (an item's
//!   worker, say) that starts a worker with `thread.create` and ends its
//!   turn cleanly is kept while that worker (or one it started in turn) is
//!   running, waiting to, has a message waiting, holds a claim, or has a job
//!   under way; once all of them are at rest it is archived ("hidden
//!   check-in completed"). A worker whose turn failed never archives it at
//!   once: the sweep's grace does.
//! - **Rerouted once archived.** A thread writing to a hidden check-in
//!   archived since (`thread.send`, `thread.send_attached`) reaches a live
//!   Hive worker of the same scope instead, its own (the project's check-in
//!   when the Hive has no room for another), marked as sent to the earlier
//!   one. The member, a routine, someone outside, the hub and the live
//!   worker itself are refused as before, as is any thread writing to an
//!   archived thread that is no hidden worker. Nothing crosses a sealed
//!   compartment's wall either way (refused word for word as a missing
//!   id), and a project with no Hive role opens nothing: refused as
//!   archived.
//! - **Told once, held to the room.** A project's check-in opened by a
//!   reroute takes the message as its one turn, and leaves a dispatch
//!   still pending (and what the last check-in was shown) as it was: the
//!   trailing dispatch fires once that turn ends. A burst of reroutes opens
//!   no more scoped workers than the Hive's room, fresh ones counted before
//!   they ever run.
//!
//! Run with `cargo test -p pill-record --test hive coordinator_reachability::`.

use crate::common;

use common::*;
use pill_proto::attach::SendAttached;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::{CheckInRetention, SqliteStore, CHECK_IN, CHECK_IN_IDLE_GRACE, EVENT_COALESCE_MS};

fn thread_row(w: &World, id: &ThreadId) -> Thread {
    w.store.find::<Thread>(id.as_str()).unwrap().unwrap()
}

fn wants(thread: &ThreadId) -> Command {
    Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })
}

/// Starts a thread's turn (one given its task as it was made runs already)
/// and hands it what waits in its queue.
fn run(w: &mut World, thread: &ThreadId) {
    if thread_row(w, thread).state != ThreadState::Running {
        let started = w.hub(wants(thread)).unwrap();
        assert_eq!(started.output, Output::Started, "{:?}", started.output);
    }
    for message in thread_row(w, thread).queued {
        w.hub(Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: message.id })).unwrap();
    }
}

fn end(w: &mut World, thread: &ThreadId, how: HowEnded) -> Applied {
    let turn = thread_row(w, thread).turn;
    w.hub(Command::HubTurnEnd(TurnEnd {
        thread: thread.clone(),
        turn,
        how,
        reason: (how != HowEnded::Completed).then(|| "it went wrong".to_owned()),
    }))
    .unwrap()
}

fn held_for(outcome: &OutcomeId, title: &str, role: &RoleId) -> ItemFile {
    let mut file = item_under(outcome, title);
    file.holder = Some(Holder::Agent { role: Some(role.clone()) });
    // Hive places it: hub-direct dispatch is not what is tested here.
    file.auto_dispatch = Some(false);
    file
}

/// The member files an item: the item, and the hidden worker it told.
fn member_files(w: &mut World, file: ItemFile) -> (ItemId, ThreadId) {
    let applied = w.ok(w.member(), Command::ItemFile(file));
    let Output::Filed { item, .. } = &applied.output else { panic!("filing gave {:?}", applied.output) };
    let told = events_of(&applied.events, EventKind::HiveTold);
    assert_eq!(told.len(), 1, "{:?}", applied.events);
    (item.clone(), told[0].detail["thread"].as_str().unwrap().parse().unwrap())
}

fn say(to: &ThreadId, text: &str) -> Command {
    Command::ThreadSend(ThreadText { thread: to.clone(), text: text.into(), mentions: Vec::new(), execution_target: None, draft: None })
}

fn say_attached(to: &ThreadId, text: &str) -> Command {
    Command::ThreadSendAttached(SendAttached {
        thread: to.clone(),
        text: text.into(),
        notes: Vec::new(),
        refs: Vec::new(),
        events: Vec::new(),
        steer: false,
        mentions: Vec::new(),
        attachments: Vec::new(),
        files: Vec::new(),
        stored: Vec::new(),
        promoted_files: Vec::new(),
        execution_target: None,
        draft: None,
    })
}

fn archived_why(events: &[Event], thread: &ThreadId) -> Option<String> {
    events_of(events, EventKind::ThreadArchived)
        .into_iter()
        .find(|e| e.row.id == thread.as_str())
        .map(|e| e.detail["reason"].as_str().unwrap_or_default().to_owned())
}

const DONE: &str = "hidden check-in completed";

struct Launch {
    project: ProjectId,
    outcome: OutcomeId,
    workhorse: RoleId,
    item: ItemId,
    /// The item's hidden Hive worker: the coordinator.
    coord: ThreadId,
}

/// A project with its Hive, an item held for its workhorse, and the item's
/// hidden Hive worker running its first turn.
fn launch(w: &mut World) -> Launch {
    let project = w.project("Spring launch");
    let outcome = w.outcome(&project, "The press kit");
    let workhorse = w.project_role(&project, ProjectRole::Workhorse);
    w.hive(&project);
    let (item, coord) = member_files(w, held_for(&outcome, "Draft the release notes", &workhorse));
    let row = thread_row(w, &coord);
    assert!(row.origin.is_hidden_hub(), "the premise: a hidden worker");
    assert_eq!(row.origin.hub_scope(), Some(&ReactionScope::Item { item: item.clone() }));
    run(w, &coord);
    Launch { project, outcome, workhorse, item, coord }
}

/// The coordinator starts a worker with its task, in its own turn.
fn dispatch(w: &mut World, l: &Launch, title: &str, claim: bool) -> ThreadId {
    let mut start = new_thread(Some(&l.project), title);
    start.role = Some(l.workhorse.clone());
    start.first_message = Some(format!("{title}: go."));
    if claim {
        start.claim_item = Some(l.item.clone());
    }
    let worker: ThreadId = made(&w.ok(World::agent(&l.coord), Command::ThreadCreate(start)));
    assert_eq!(thread_row(w, &worker).origin, ThreadOrigin::Thread { thread: l.coord.clone() }, "the premise: delegated by it");
    worker
}

// ------------------------------------------------------------ layer 1

/// The coordinator that dispatched a worker and ended its turn cleanly is
/// kept while the worker runs; the worker's word reaches it directly, and
/// once every worker it started is at rest it is archived.
#[test]
fn a_coordinator_is_kept_while_its_worker_runs_and_archived_once_all_rest() {
    let mut w = World::new();
    let l = launch(&mut w);
    let worker = dispatch(&mut w, &l, "Notes", false);
    let ended = end(&mut w, &l.coord, HowEnded::Completed);
    assert!(archived_why(&ended.events, &l.coord).is_none(), "{:?}", ended.events);
    assert_eq!(thread_row(&w, &l.coord).state, ThreadState::Warm);

    // The worker runs and reports back, straight to the coordinator.
    run(&mut w, &worker);
    let sent = w.ok(World::agent(&worker), say(&l.coord, "Notes drafted; ready for review."));
    let queued = events_of(&sent.events, EventKind::ThreadMessageQueued);
    assert_eq!(queued.len(), 1);
    assert_eq!(queued[0].row.id, l.coord.as_str());
    assert!(queued[0].detail.get("rerouted_from").is_none());
    let ended = end(&mut w, &worker, HowEnded::Completed);
    assert!(archived_why(&ended.events, &l.coord).is_none(), "a message waits for it");

    // It wakes, dispatches a reviewer, and is kept while that one runs.
    run(&mut w, &l.coord);
    let reviewer = dispatch(&mut w, &l, "Review", false);
    end(&mut w, &l.coord, HowEnded::Completed);
    assert_eq!(thread_row(&w, &l.coord).state, ThreadState::Warm, "its reviewer is to run");
    run(&mut w, &reviewer);
    assert_eq!(thread_row(&w, &l.coord).state, ThreadState::Warm, "its reviewer runs");

    // The reviewer's turn completes, nothing held anywhere: archived.
    let ended = end(&mut w, &reviewer, HowEnded::Completed);
    assert_eq!(archived_why(&ended.events, &l.coord).as_deref(), Some(DONE), "{:?}", ended.events);
    assert_eq!(thread_row(&w, &l.coord).state, ThreadState::Archived);
    // The workers are not hidden, and stay as they were.
    for t in [&worker, &reviewer] {
        assert_ne!(thread_row(&w, t).state, ThreadState::Archived);
    }
}

/// A worker that holds the item it was dispatched with keeps its
/// coordinator, at rest or not; releasing it lets the coordinator go once
/// the worker's turn completes.
#[test]
fn a_worker_holding_its_claim_keeps_the_coordinator() {
    let mut w = World::new();
    let l = launch(&mut w);
    let worker = dispatch(&mut w, &l, "Notes", true);
    end(&mut w, &l.coord, HowEnded::Completed);
    run(&mut w, &worker);
    end(&mut w, &worker, HowEnded::Completed);
    assert_eq!(thread_row(&w, &worker).state, ThreadState::Warm);
    assert_eq!(thread_row(&w, &l.coord).state, ThreadState::Warm, "its worker holds the item");

    let released = w.ok(World::agent(&worker), Command::ItemRelease(ItemRelease { item: l.item.clone(), note: None }));
    // Let go of and held by nobody, the item's Hive (the coordinator, its
    // scope's live worker) is told to place it: a turn takes that first.
    let told = events_of(&released.events, EventKind::HiveTold);
    assert_eq!(told.len(), 1, "{:?}", released.events);
    assert_eq!(told[0].detail["thread"], serde_json::json!(l.coord.to_string()));
    assert!(!thread_row(&w, &l.coord).queued.is_empty(), "told, for its next turn");
    assert_eq!(thread_row(&w, &l.coord).state, ThreadState::Warm);
    run(&mut w, &l.coord);
    // Its worker holds nothing now: the turn completing lets it go.
    let ended = end(&mut w, &l.coord, HowEnded::Completed);
    assert_eq!(archived_why(&ended.events, &l.coord).as_deref(), Some(DONE), "{:?}", ended.events);
    assert_eq!(thread_row(&w, &l.coord).state, ThreadState::Archived);
}

/// A worker between turns, waiting on a job of its own that runs, keeps the
/// coordinator; so does the coordinator's own job.
#[test]
fn a_job_under_way_keeps_the_coordinator() {
    let mut w = World::new();
    let l = launch(&mut w);
    let worker = dispatch(&mut w, &l, "Notes", false);
    end(&mut w, &l.coord, HowEnded::Completed);
    run(&mut w, &worker);
    let job: JobId = made(&w.ok(
        w.member(),
        Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: worker.clone(), command: "make test".into(), place: None, sandbox: None, notify_on_end: Some(false), node: None, folder: None, if_allowed: false }),
    ));
    let set = |state, exit_code| Command::HubJobState(JobStateSet { job: job.clone(), state, exit_code, reason: None, placement: None, output_bytes: 0, output_tail: None, sandbox_id: None, sandbox_destroyed: false });
    w.hub(set(JobState::Running, None)).unwrap();
    let ended = end(&mut w, &worker, HowEnded::Completed);
    assert!(archived_why(&ended.events, &l.coord).is_none(), "its worker's job runs: {:?}", ended.events);
    assert_eq!(thread_row(&w, &l.coord).state, ThreadState::Warm);

    // The job ends; the worker's next turn completes and lets it go.
    w.hub(set(JobState::Done, Some(0))).unwrap();
    assert_eq!(thread_row(&w, &l.coord).state, ThreadState::Warm, "nothing told it yet");
    assert!(thread_row(&w, &worker).queued.is_empty(), "the job was started told of no end");
    w.ok(w.member(), say(&worker, "Wrap it up."));
    run(&mut w, &worker);
    let ended = end(&mut w, &worker, HowEnded::Completed);
    assert_eq!(archived_why(&ended.events, &l.coord).as_deref(), Some(DONE), "{:?}", ended.events);
}

/// A coordinator's own job keeps it after its turn completes.
#[test]
fn a_coordinators_own_job_keeps_it() {
    let mut w = World::new();
    let l = launch(&mut w);
    w.ok(
        w.member(),
        Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: l.coord.clone(), command: "make test".into(), place: None, sandbox: None, notify_on_end: Some(false), node: None, folder: None, if_allowed: false }),
    );
    let ended = end(&mut w, &l.coord, HowEnded::Completed);
    assert!(archived_why(&ended.events, &l.coord).is_none(), "{:?}", ended.events);
    assert_eq!(thread_row(&w, &l.coord).state, ThreadState::Warm);
}

/// A worker's turn that fails never archives its coordinator at once (it
/// may be tried again); once nothing holds it, the sweep archives the
/// coordinator after its grace.
#[test]
fn a_failed_worker_leaves_its_coordinator_to_the_sweep() {
    let keep = CheckInRetention { idle_grace: Some(CHECK_IN_IDLE_GRACE), kept_for: None, kept_most: None, at_most: 25 };
    let mut w = World::with(SqliteStore::in_memory().unwrap().with_check_in_sweep_ms(0).with_check_in_retention(keep));
    let l = launch(&mut w);
    let worker = dispatch(&mut w, &l, "Notes", false);
    end(&mut w, &l.coord, HowEnded::Completed);
    run(&mut w, &worker);
    let ended = end(&mut w, &worker, HowEnded::Failed);
    assert!(archived_why(&ended.events, &l.coord).is_none(), "{:?}", ended.events);
    assert_eq!(thread_row(&w, &l.coord).state, ThreadState::Warm);
    // What the failed turn put back is cancelled: the worker holds nothing.
    for message in thread_row(&w, &worker).queued {
        w.ok(w.member(), Command::ThreadQueuedCancel(QueuedOne { thread: worker.clone(), message: message.id }));
    }
    let events = w.tick();
    assert!(archived_why(&events, &l.coord).is_none(), "within its grace");
    w.pass(CHECK_IN_IDLE_GRACE);
    let events = w.tick();
    assert!(archived_why(&events, &l.coord).is_some(), "{events:?}");
}

/// The sweep keeps a coordinator past its grace while a worker it
/// delegated (not a helper) is still at work; once that worker rests, the
/// coordinator, whose own turn failed, is the sweep's again: never archived
/// at once by the worker's end, archived past its grace.
#[test]
fn the_sweep_keeps_a_coordinator_whose_delegated_worker_is_at_work() {
    let keep = CheckInRetention { idle_grace: Some(CHECK_IN_IDLE_GRACE), kept_for: None, kept_most: None, at_most: 25 };
    let mut w = World::with(SqliteStore::in_memory().unwrap().with_check_in_sweep_ms(0).with_check_in_retention(keep));
    let l = launch(&mut w);
    let worker = dispatch(&mut w, &l, "Notes", false);
    end(&mut w, &l.coord, HowEnded::Failed);
    for message in thread_row(&w, &l.coord).queued {
        w.ok(w.member(), Command::ThreadQueuedCancel(QueuedOne { thread: l.coord.clone(), message: message.id }));
    }
    w.pass(CHECK_IN_IDLE_GRACE);
    let events = w.tick();
    assert!(archived_why(&events, &l.coord).is_none(), "its worker is to run: {events:?}");
    assert_eq!(thread_row(&w, &l.coord).state, ThreadState::Warm);
    run(&mut w, &worker);
    let ended = end(&mut w, &worker, HowEnded::Completed);
    assert!(archived_why(&ended.events, &l.coord).is_none(), "its own turn failed: the sweep's");
    w.pass(CHECK_IN_IDLE_GRACE);
    let events = w.tick();
    assert!(archived_why(&events, &l.coord).is_some(), "{events:?}");
}

// ------------------------------------------------------------ layer 2

/// The coordinator archived by the member while its worker is out: the
/// worker's report, by `thread.send` or `thread.send_attached`, reaches a
/// fresh Hive worker of the same item, said to be for the earlier one and
/// still the worker's; the next one reaches that same fresh worker.
#[test]
fn a_report_to_an_archived_coordinator_reaches_a_live_worker_of_its_scope() {
    for attached in [false, true] {
        let mut w = World::new();
        let l = launch(&mut w);
        let worker = dispatch(&mut w, &l, "Notes", false);
        end(&mut w, &l.coord, HowEnded::Completed);
        w.ok(w.member(), Command::ThreadArchive(OnThread { thread: l.coord.clone() }));
        assert_eq!(thread_row(&w, &l.coord).state, ThreadState::Archived);
        run(&mut w, &worker);

        let report = |to: &ThreadId, text: &str| if attached { say_attached(to, text) } else { say(to, text) };
        let sent = w.ok(World::agent(&worker), report(&l.coord, "Notes drafted."));
        assert!(matches!(sent.output, Output::MessageQueued { .. }), "{:?}", sent.output);
        let queued = events_of(&sent.events, EventKind::ThreadMessageQueued);
        assert_eq!(queued.len(), 1, "{:?}", sent.events);
        assert_eq!(queued[0].detail["rerouted_from"], serde_json::json!(l.coord.to_string()));
        let fresh: ThreadId = queued[0].row.id.parse().unwrap();
        assert_ne!(fresh, l.coord);
        let row = thread_row(&w, &fresh);
        assert!(row.origin.is_hidden_hub());
        assert_eq!(row.origin.hub_scope(), Some(&ReactionScope::Item { item: l.item.clone() }), "the item's own");
        assert_ne!(row.state, ThreadState::Archived);
        let message = row.queued.last().unwrap();
        assert_eq!(message.by, World::agent(&worker), "still the worker's");
        assert!(
            message.text.starts_with(&format!("Sent to an earlier check-in ({}) that was archived:\n\n", l.coord)) && message.text.contains("Notes drafted."),
            "{}",
            message.text
        );
        // The archived one is left as it was.
        assert_eq!(thread_row(&w, &l.coord).state, ThreadState::Archived);
        assert!(thread_row(&w, &l.coord).queued.is_empty());

        // The next report reaches that live worker, not another.
        let again = w.ok(World::agent(&worker), report(&l.coord, "Notes proofread."));
        let queued = events_of(&again.events, EventKind::ThreadMessageQueued);
        assert_eq!(queued[0].row.id, fresh.as_str());
        assert!(events_of(&again.events, EventKind::ThreadCreated).is_empty());
    }
}

/// A live worker of the scope already there takes the report.
#[test]
fn a_live_worker_of_the_scope_takes_the_report() {
    let mut w = World::new();
    let l = launch(&mut w);
    let worker = dispatch(&mut w, &l, "Notes", true);
    end(&mut w, &l.coord, HowEnded::Completed);
    w.ok(w.member(), Command::ThreadArchive(OnThread { thread: l.coord.clone() }));
    // Something about the item opens a fresh worker for it.
    let raised = w.ok(
        World::agent(&worker),
        Command::ItemStuck(ItemStuck { retention_sources: Default::default(), item: l.item.clone(), reason: "The tone is unclear".into(), epoch: None }),
    );
    let told = events_of(&raised.events, EventKind::HiveTold);
    let live: ThreadId = told.first().expect("the item's Hive is told it is stuck").detail["thread"].as_str().unwrap().parse().unwrap();
    assert_ne!(live, l.coord);
    assert_eq!(thread_row(&w, &live).origin.hub_scope(), Some(&ReactionScope::Item { item: l.item.clone() }), "the premise: a live worker of its scope");
    let sent = w.ok(World::agent(&worker), say(&l.coord, "Notes drafted."));
    let queued = events_of(&sent.events, EventKind::ThreadMessageQueued);
    assert_eq!(queued.len(), 1, "{:?}", sent.events);
    let to: ThreadId = queued[0].row.id.parse().unwrap();
    assert_eq!(to, live, "the live worker of its scope");
    assert_eq!(queued[0].detail["rerouted_from"], serde_json::json!(l.coord.to_string()));
    assert!(events_of(&sent.events, EventKind::ThreadCreated).is_empty());
}

/// With no room for another scoped worker, the report goes to the
/// project's check-in instead.
#[test]
fn with_no_room_for_a_scoped_worker_the_report_goes_to_the_projects_check_in() {
    let mut w = World::new();
    let l = launch(&mut w);
    let worker = dispatch(&mut w, &l, "Notes", false);
    end(&mut w, &l.coord, HowEnded::Completed);
    w.ok(w.member(), Command::ThreadArchive(OnThread { thread: l.coord.clone() }));
    // The Hive runs one scoped worker at once, and another item has it.
    let hive = w.project_role(&l.project, ProjectRole::Hive);
    w.ok(
        w.member(),
        Command::RoleUpdate(RoleUpdate {
            stuck_if_silent: None,
            role: hive,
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
            at_once: Some(1),
            compact: None,
            context_window: None,
            auto_compact_cold_over: None,
            auto_rotate_over: None,
            prompt_cache_ttl: None,
            text: None,
            clear: Vec::new(),
            auto_dispatch: None,
            reads_only: None,
            target: None,
            speed: None,
            source: None,
        }),
    );
    let (_, other) = member_files(&mut w, held_for(&l.outcome, "Book the venue", &l.workhorse));
    assert!(thread_row(&w, &other).origin.hub_scope().is_some_and(|s| matches!(s, ReactionScope::Item { .. })), "the premise: the room is taken");

    let sent = w.ok(World::agent(&worker), say(&l.coord, "Notes drafted."));
    let queued = events_of(&sent.events, EventKind::ThreadMessageQueued);
    assert_eq!(queued[0].detail["rerouted_from"], serde_json::json!(l.coord.to_string()));
    let to: ThreadId = queued[0].row.id.parse().unwrap();
    assert_eq!(thread_row(&w, &to).origin.hub_scope(), Some(&ReactionScope::Project { project: l.project.clone() }));
}

/// Only another thread is rerouted: the member brings the check-in back
/// as before; a routine, someone outside, the hub and the check-in itself
/// are refused as archived; so is the live worker that took its place, and
/// any thread writing to an archived thread that is no hidden worker.
#[test]
fn everyone_else_is_held_as_before() {
    let mut w = World::new();
    let l = launch(&mut w);
    let worker = dispatch(&mut w, &l, "Notes", false);
    end(&mut w, &l.coord, HowEnded::Completed);
    w.ok(w.member(), Command::ThreadArchive(OnThread { thread: l.coord.clone() }));
    let before = thread_row(&w, &l.coord);
    let routine: RoutineId = made(&w.ok(
        w.member(),
        Command::RoutineCreate(RoutineCreate {
            id: None,
            scope: Scope::Workspace,
            name: "Morning brief".into(),
            note: String::new(),
            reads: None,
            when: RoutineWhen::Manual,
            does: RoutineDoes::Turn { text: "Sum up the night.".into(), thread: None, role: None, to: RoutineTarget::SameThread, model: None, harness: None, effort: None, speed: None },
            settings: RoutineSettings::default(),
            gate: None,
        }),
    ));
    w.hub(Command::HubRunStarted(RunStart { id: None, routine: routine.clone(), asked: true, cause: None })).unwrap();
    for (who, by) in [
        ("itself", World::agent(&l.coord)),
        ("a routine", Actor::Routine { routine }),
        ("outside", Actor::Outside { name: "ci".into() }),
        ("the hub", Actor::Hub),
    ] {
        let refused = match w.send(by, say(&l.coord, "Wake up")) {
            Ok(applied) => panic!("{who}: accepted, {:?}", applied.output),
            Err(rejected) => rejected,
        };
        assert!(matches!(refused, Rejected::Conflict { .. }) && refused.to_string().contains("the thread is archived"), "{who}: {refused}");
        assert_eq!(thread_row(&w, &l.coord), before, "{who}");
    }

    // The live worker that took its place writes to it: refused.
    let sent = w.ok(World::agent(&worker), say(&l.coord, "Notes drafted."));
    let fresh: ThreadId = events_of(&sent.events, EventKind::ThreadMessageQueued)[0].row.id.parse().unwrap();
    let refused = w.refused(World::agent(&fresh), say(&l.coord, "Hello, me"));
    assert!(matches!(refused, Rejected::Conflict { .. }), "{refused}");

    // An archived worker that is no hidden one: refused.
    let other = dispatch_from(&mut w, &l.project, &fresh, "Archive me");
    w.ok(w.member(), Command::ThreadArchive(OnThread { thread: other.clone() }));
    let refused = w.refused(World::agent(&worker), say(&other, "Still there?"));
    assert!(matches!(refused, Rejected::Conflict { .. }) && refused.to_string().contains("the thread is archived"), "{refused}");

    // The member brings the check-in itself back.
    w.ok(w.member(), say(&l.coord, "Back to it"));
    assert_ne!(thread_row(&w, &l.coord).state, ThreadState::Archived);
}

fn dispatch_from(w: &mut World, project: &ProjectId, by: &ThreadId, title: &str) -> ThreadId {
    let start = new_thread(Some(project), title);
    made(&w.ok(World::agent(by), Command::ThreadCreate(start)))
}

/// A check-in of an archived project is never rerouted: refused as
/// archived, and nothing is opened.
#[test]
fn an_archived_projects_check_in_is_not_rerouted() {
    let mut w = World::new();
    let l = launch(&mut w);
    let worker = dispatch(&mut w, &l, "Notes", false);
    end(&mut w, &l.coord, HowEnded::Completed);
    w.ok(w.member(), Command::ThreadArchive(OnThread { thread: l.coord.clone() }));
    // A project with a turn running is stopped first: the worker's ends.
    run(&mut w, &worker);
    end(&mut w, &worker, HowEnded::Completed);
    w.ok(w.member(), Command::ProjectArchive(OnProject { project: l.project.clone() }));
    let threads = w.store.all::<Thread>().unwrap().len();
    let refused = w.refused(World::agent(&worker), say(&l.coord, "Notes drafted."));
    assert!(matches!(refused, Rejected::Conflict { .. }), "{refused}");
    assert_eq!(w.store.all::<Thread>().unwrap().len(), threads, "nothing opened");
}

// ------------------------------------------------------------ walls

const GHOST: &str = "thr_01JD0000000000000000000000";

fn command(name: &str, args: serde_json::Value) -> Command {
    serde_json::from_value(serde_json::json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}"))
}

/// Puts a project in a sealed compartment of its own.
fn seal(w: &mut World, project: &ProjectId, name: &str) {
    let compartment: CompartmentId = made(&w.ok(w.member(), command("compartment.create", serde_json::json!({ "name": name, "sealed": true }))));
    w.ok(w.member(), command("project.set_compartment", serde_json::json!({ "project": project, "compartment": compartment })));
}

/// The coordinator archived by the member, its worker's turn over: what
/// is left to write to.
fn archived_coordinator(w: &mut World) -> Launch {
    let l = launch(w);
    let worker = dispatch(w, &l, "Notes", false);
    end(w, &l.coord, HowEnded::Completed);
    w.ok(w.member(), Command::ThreadArchive(OnThread { thread: l.coord.clone() }));
    // A project with a turn running is settled as it moves: none runs.
    run(w, &worker);
    end(w, &worker, HowEnded::Completed);
    assert_eq!(thread_row(w, &l.coord).state, ThreadState::Archived);
    l
}

/// Refused as no thread at all, word for word as an id that names none,
/// and nothing opened nor changed.
fn kept_out(w: &mut World, by: &ThreadId, coord: &ThreadId, what: &str) {
    let before = thread_row(w, coord);
    let threads = w.store.all::<Thread>().unwrap().len();
    let refused = w.refused(World::agent(by), say(coord, "Notes drafted."));
    assert!(matches!(refused, Rejected::NotFound { .. }), "{what}: {refused}");
    let missing = w.refused(World::agent(by), say(&GHOST.parse().unwrap(), "Notes drafted."));
    assert_eq!(refused.to_string().replace(coord.as_str(), GHOST), missing.to_string(), "{what}: as a missing id");
    assert_eq!(w.store.all::<Thread>().unwrap().len(), threads, "{what}: nothing opened");
    assert_eq!(thread_row(w, coord), before, "{what}");
    let refused = w.refused(World::agent(by), say_attached(coord, "Notes drafted."));
    assert!(matches!(refused, Rejected::NotFound { .. }), "{what} (attached): {refused}");
    assert_eq!(w.store.all::<Thread>().unwrap().len(), threads, "{what} (attached): nothing opened");
}

/// An open project's thread writing to an archived hidden check-in of a
/// sealed project is refused as a missing thread, and nothing is opened.
#[test]
fn an_open_thread_never_reaches_a_sealed_projects_archived_check_in() {
    let mut w = World::new();
    let l = archived_coordinator(&mut w);
    seal(&mut w, &l.project, "Clients");
    let office = w.project("The office move");
    let outside = w.thread(Some(&office), "Pack the desks");
    kept_out(&mut w, &outside, &l.coord, "an open project's thread");
}

/// A sealed project's thread writing to an archived hidden check-in of an
/// open project is refused as a missing thread, and nothing is opened.
#[test]
fn a_sealed_thread_never_reaches_an_open_projects_archived_check_in() {
    let mut w = World::new();
    let l = archived_coordinator(&mut w);
    let client = w.project("Client A");
    seal(&mut w, &client, "Clients");
    let inside = w.thread(Some(&client), "Their brief");
    kept_out(&mut w, &inside, &l.coord, "a sealed project's thread");
}

/// A project whose Hive role is gone has no Hive to run a worker: a
/// thread writing to its archived check-in is refused as archived, and
/// nothing is opened.
#[test]
fn with_no_hive_role_nothing_is_rerouted() {
    let dir = std::env::temp_dir().join(format!("pill-coord-reach-{}-{}", std::process::id(), ulid::Ulid::new()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let mut w = World::with(SqliteStore::open(&path).unwrap());
    let l = launch(&mut w);
    let worker = dispatch(&mut w, &l, "Notes", false);
    end(&mut w, &l.coord, HowEnded::Completed);
    w.ok(w.member(), Command::ThreadArchive(OnThread { thread: l.coord.clone() }));
    run(&mut w, &worker);
    // The Hive role removed, as no command does it (a project keeps its
    // Hive while it lasts): a record whose role went all the same.
    let hive = w.project_role(&l.project, ProjectRole::Hive);
    let raw = rusqlite::Connection::open(&path).unwrap();
    raw.execute("UPDATE r_role SET gone = 1 WHERE id = ?1", [hive.as_str()]).unwrap();
    drop(raw);
    assert!(w.store.find::<Role>(hive.as_str()).unwrap().is_none(), "the premise: no Hive role");

    let before = thread_row(&w, &l.coord);
    let threads = w.store.all::<Thread>().unwrap().len();
    for attached in [false, true] {
        let write = if attached { say_attached(&l.coord, "Notes drafted.") } else { say(&l.coord, "Notes drafted.") };
        let refused = w.refused(World::agent(&worker), write);
        assert!(matches!(refused, Rejected::Conflict { .. }) && refused.to_string().contains("the thread is archived"), "attached {attached}: {refused}");
        assert_eq!(w.store.all::<Thread>().unwrap().len(), threads, "attached {attached}: nothing opened");
        assert_eq!(thread_row(&w, &l.coord), before, "attached {attached}");
    }
}

// ------------------------------------------------------------ told once

fn project_row(w: &World, id: &ProjectId) -> Project {
    w.store.find::<Project>(id.as_str()).unwrap().unwrap()
}

fn at_once(role: &RoleId, at_once: u32) -> Command {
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
        context_window: None,
        auto_compact_cold_over: None,
        auto_rotate_over: None,
        prompt_cache_ttl: None,
        text: None,
        clear: Vec::new(),
        auto_dispatch: None,
        reads_only: None,
        target: None,
        speed: None,
        source: None,
    })
}

/// The lines the hub told a thread that no turn has taken yet.
fn told_lines(thread: &Thread) -> Vec<String> {
    thread
        .queued
        .iter()
        .filter(|m| m.id.starts_with(pill_record::TOLD) && matches!(m.by, Actor::Hub))
        .flat_map(|m| m.text.lines().filter_map(|l| l.strip_prefix("- ")).map(str::to_owned).collect::<Vec<_>>())
        .collect()
}

/// A project's check-in, archived while a worker it started is out, a
/// dispatch is pending and what it was shown is kept: the worker's report
/// opens the project's next check-in with that report as its one message
/// (no blind turn before it), and leaves the pending mark and what the last
/// check-in was shown as they were. Once that turn ends and the cooldown is
/// past, the trailing dispatch still opens one, for the ready work no
/// check-in took in.
#[test]
fn a_reroute_into_a_fresh_project_check_in_keeps_a_pending_dispatch() {
    let mut w = World::new();
    let project = w.project("Spring launch");
    let outcome = w.outcome(&project, "The press kit");
    let workhorse = w.project_role(&project, ProjectRole::Workhorse);
    let hive = w.hive(&project);
    w.file(World::agent(&hive), held_for(&outcome, "Draft the release notes", &workhorse));
    for thread in w.store.all::<Thread>().unwrap().into_iter().filter(|t| t.project.as_ref() == Some(&project)) {
        for message in &thread.queued {
            w.ok(w.member(), Command::ThreadQueuedCancel(QueuedOne { thread: thread.id.clone(), message: message.id.clone() }));
        }
    }
    // A limit where there was none is no more room: it wakes nobody.
    w.ok(w.member(), at_once(&workhorse, 4));
    w.pass(10 * 60_000);
    w.tick();
    let first = project_row(&w, &project).check_in.expect("a scheduled check-in");
    assert_eq!(thread_row(&w, &first).origin.hub_scope(), Some(&ReactionScope::Project { project: project.clone() }));
    assert!(!project_row(&w, &project).check_in_shown.is_empty(), "the premise: it was shown the ready item");
    run(&mut w, &first);

    // While it runs: a task filed (its own worker; ready, and never shown
    // to this check-in), and a slot freed in a role with ready work (the
    // project's: marked). Not more room in the role: that would clear what
    // the check-in was shown, and what was shown standing would prove
    // nothing.
    let (_, _) = member_files(&mut w, held_for(&outcome, "Shoot the photos", &workhorse));
    let mut prep = new_thread(Some(&project), "Prep");
    prep.role = Some(workhorse.clone());
    prep.first_message = Some("Prep: go.".into());
    let prep: ThreadId = made(&w.ok(World::agent(&first), Command::ThreadCreate(prep)));
    end(&mut w, &prep, HowEnded::Completed);
    assert!(project_row(&w, &project).dispatch_pending, "the premise: a dispatch pending");
    // It starts a worker, ends, and is archived by the member.
    let mut start = new_thread(Some(&project), "Notes");
    start.role = Some(workhorse.clone());
    start.first_message = Some("Notes: go.".into());
    let worker: ThreadId = made(&w.ok(World::agent(&first), Command::ThreadCreate(start)));
    end(&mut w, &first, HowEnded::Completed);
    w.ok(w.member(), Command::ThreadArchive(OnThread { thread: first.clone() }));
    assert_eq!(thread_row(&w, &first).state, ThreadState::Archived);
    let shown = project_row(&w, &project).check_in_shown;
    // Kept as its turn completed (still ready, with room): what a reroute
    // that cleared it would lose.
    assert!(!shown.is_empty(), "the premise: what it was shown is kept");
    assert!(project_row(&w, &project).dispatch_pending, "the premise: still pending");

    // Within the cooldown, the worker reports to the archived check-in.
    run(&mut w, &worker);
    let sent = w.ok(World::agent(&worker), say(&first, "Notes drafted."));
    let queued = events_of(&sent.events, EventKind::ThreadMessageQueued);
    assert_eq!(queued.len(), 1, "{:?}", sent.events);
    assert_eq!(queued[0].detail["rerouted_from"], serde_json::json!(first.to_string()));
    let fresh: ThreadId = queued[0].row.id.parse().unwrap();
    assert_ne!(fresh, first);
    let row = thread_row(&w, &fresh);
    assert_eq!(row.origin.hub_scope(), Some(&ReactionScope::Project { project: project.clone() }));
    assert!(matches!(&row.origin, ThreadOrigin::Hub { why, .. } if why == CHECK_IN));
    assert_eq!(row.queued.len(), 1, "one message, one turn: {:?}", row.queued);
    assert_eq!(row.queued[0].by, World::agent(&worker));
    assert!(told_lines(&row).is_empty(), "nothing told before it: {:?}", row.queued);
    let after = project_row(&w, &project);
    assert_eq!(after.check_in.as_ref(), Some(&fresh), "the project's check-in now");
    assert!(after.dispatch_pending, "the pending dispatch stands");
    assert_eq!(after.check_in_shown, shown, "what was shown stands");

    // Its turn under way holds the trailing dispatch off.
    let tick = w.tick();
    assert!(events_of(&tick, EventKind::ThreadCreated).is_empty(), "{tick:?}");
    run(&mut w, &fresh);
    let ended = end(&mut w, &fresh, HowEnded::Completed);
    assert_eq!(archived_why(&ended.events, &fresh).as_deref(), Some(DONE), "{:?}", ended.events);
    assert!(project_row(&w, &project).dispatch_pending);

    // Past the cooldown: the trailing dispatch, once.
    w.pass(EVENT_COALESCE_MS);
    let tick = w.tick();
    let opened: Vec<&Event> = events_of(&tick, EventKind::HiveTold).into_iter().filter(|e| e.detail["check_in"] == true).collect();
    assert_eq!(opened.len(), 1, "{tick:?}");
    let trailing = thread_row(&w, &project_row(&w, &project).check_in.unwrap());
    assert!(trailing.id != first && trailing.id != fresh);
    assert!(told_lines(&trailing).contains(&"Work came while a check-in ran or just after one".to_owned()), "{:?}", told_lines(&trailing));
    assert!(!project_row(&w, &project).dispatch_pending);
}

/// C0 (the scheduled check-in) starts a worker and is archived. Past the
/// cooldown, more room in a role opens an event-driven check-in C1 that
/// runs; more room again while it runs marks a dispatch pending. C1's turn
/// fails and the runner puts back what it took (`put_back`), or nothing.
/// Within the cooldown, the worker reports to the archived C0: the report
/// opens a fresh project check-in, retiring C1 (its last turn failed) and
/// carrying what C1 was told into it. Gives the project, C1 and the fresh
/// check-in.
fn carried_reroute(put_back: bool) -> (World, ProjectId, ThreadId, ThreadId) {
    let mut w = World::new();
    let project = w.project("Spring launch");
    let outcome = w.outcome(&project, "The press kit");
    let workhorse = w.project_role(&project, ProjectRole::Workhorse);
    let hive = w.hive(&project);
    w.file(World::agent(&hive), held_for(&outcome, "Draft the release notes", &workhorse));
    for thread in w.store.all::<Thread>().unwrap().into_iter().filter(|t| t.project.as_ref() == Some(&project)) {
        for message in &thread.queued {
            w.ok(w.member(), Command::ThreadQueuedCancel(QueuedOne { thread: thread.id.clone(), message: message.id.clone() }));
        }
    }
    w.ok(w.member(), at_once(&workhorse, 1));
    w.pass(10 * 60_000);
    w.tick();
    let c0 = project_row(&w, &project).check_in.expect("a scheduled check-in");
    run(&mut w, &c0);
    let mut start = new_thread(Some(&project), "Notes");
    start.role = Some(workhorse.clone());
    start.first_message = Some("Notes: go.".into());
    let worker: ThreadId = made(&w.ok(World::agent(&c0), Command::ThreadCreate(start)));
    end(&mut w, &c0, HowEnded::Completed);
    w.ok(w.member(), Command::ThreadArchive(OnThread { thread: c0.clone() }));
    assert_eq!(thread_row(&w, &c0).state, ThreadState::Archived);

    // Past the cooldown, more room in the role wakes Hive: C1, opened for it.
    w.pass(EVENT_COALESCE_MS + 1_000);
    let raised = w.ok(w.member(), at_once(&workhorse, 2));
    let c1 = project_row(&w, &project).check_in.expect("a check-in");
    assert_ne!(c1, c0, "an event-driven check-in opened: {:?}", raised.events);
    let took = thread_row(&w, &c1).queued;
    run(&mut w, &c1);
    // While it runs: more room again, marked to follow it.
    w.ok(w.member(), at_once(&workhorse, 4));
    assert!(project_row(&w, &project).dispatch_pending, "the premise: a dispatch pending");
    // Its turn fails; the runner puts back what it took, at the head.
    end(&mut w, &c1, HowEnded::Failed);
    if put_back {
        for m in took.iter().rev() {
            w.hub(Command::HubSteerFolded(SteerFolded { front: true, failed: true, ..SteerFolded::plain(c1.clone(), m.text.clone(), m.by.clone(), Vec::new(), None) }))
                .unwrap();
        }
    }
    let row = thread_row(&w, &c1);
    assert!(matches!(row.state, ThreadState::Warm | ThreadState::Asleep), "{:?}", row.state);
    assert_eq!(row.last_turn.as_ref().map(|t| t.how), Some(HowEnded::Failed));
    assert!(project_row(&w, &project).dispatch_pending, "the premise: still pending");

    // Within the cooldown, the worker reports to the archived C0.
    run(&mut w, &worker);
    let sent = w.ok(World::agent(&worker), say(&c0, "Notes drafted."));
    let queued = events_of(&sent.events, EventKind::ThreadMessageQueued);
    // A carried line is told into the fresh one first: pick the reroute's own.
    let rerouted: Vec<&Event> = queued.iter().copied().filter(|e| e.detail["rerouted_from"] == serde_json::json!(c0.to_string())).collect();
    assert_eq!(rerouted.len(), 1, "{:?}", sent.events);
    let fresh: ThreadId = rerouted[0].row.id.parse().unwrap();
    assert_ne!(fresh, c1);
    let row = thread_row(&w, &fresh);
    assert!(matches!(&row.origin, ThreadOrigin::Hub { why, .. } if why == CHECK_IN));
    assert_eq!(project_row(&w, &project).check_in.as_ref(), Some(&fresh), "the project's check-in now");
    if put_back {
        assert!(!told_lines(&row).is_empty(), "the premise: a line carried from C1 comes first: {:?}", row.queued);
    }
    (w, project, c1, fresh)
}

/// The fresh check-in's turn ends; past the cooldown, how many check-ins
/// the trailing dispatch opens on the next tick.
fn trailing_after(w: &mut World, fresh: &ThreadId) -> usize {
    run(w, fresh);
    end(w, fresh, HowEnded::Completed);
    w.pass(EVENT_COALESCE_MS + 1_000);
    let tick = w.tick();
    events_of(&tick, EventKind::HiveTold).into_iter().filter(|e| e.detail["check_in"] == true).count()
}

/// Control: C1 failed with nothing put back, so nothing is carried into the
/// fresh check-in the reroute opens: the pending dispatch stands, and the
/// trailing dispatch opens one check-in once its turn ends.
#[test]
fn control_nothing_carried_keeps_the_pending_dispatch() {
    let (mut w, project, _, fresh) = carried_reroute(false);
    let pending = project_row(&w, &project).dispatch_pending;
    let opened = trailing_after(&mut w, &fresh);
    assert!(pending && opened == 1, "pending {pending}, trailing opened {opened}");
}

/// C1 failed with what it took put back: retired by the reroute, what it
/// was told is carried into the fresh check-in ahead of the report. That
/// line is no opener's word on ready work: the pending dispatch still
/// stands, and the trailing dispatch opens one check-in once its turn ends.
#[test]
fn repro_carried_line_keeps_the_pending_dispatch() {
    let (mut w, project, _, fresh) = carried_reroute(true);
    let pending = project_row(&w, &project).dispatch_pending;
    let opened = trailing_after(&mut w, &fresh);
    assert!(pending && opened == 1, "the pending dispatch was dropped: pending {pending}, trailing opened {opened}");
}

/// A burst of reports to archived item coordinators opens no more scoped
/// workers than the Hive's room: a fresh worker a reroute opened counts as
/// under way while its message waits, before it ever runs; past the room,
/// the report goes to the project's check-in.
#[test]
fn a_burst_of_reroutes_keeps_to_the_hives_room() {
    let mut w = World::new();
    let project = w.project("Spring launch");
    let outcome = w.outcome(&project, "The press kit");
    let workhorse = w.project_role(&project, ProjectRole::Workhorse);
    w.hive(&project);
    let mut out = Vec::new();
    for title in ["Draft the release notes", "Book the venue", "Shoot the photos"] {
        let (item, coord) = member_files(&mut w, held_for(&outcome, title, &workhorse));
        run(&mut w, &coord);
        let l = Launch { project: project.clone(), outcome: outcome.clone(), workhorse: workhorse.clone(), item: item.clone(), coord: coord.clone() };
        let worker = dispatch(&mut w, &l, title, false);
        end(&mut w, &coord, HowEnded::Completed);
        w.ok(w.member(), Command::ThreadArchive(OnThread { thread: coord.clone() }));
        run(&mut w, &worker);
        out.push((item, coord, worker));
    }
    let hive = w.project_role(&project, ProjectRole::Hive);
    w.ok(w.member(), at_once(&hive, 2));
    let scoped_live = |w: &World| {
        w.store
            .all::<Thread>()
            .unwrap()
            .into_iter()
            .filter(|t| t.origin.is_hidden_hub() && t.state != ThreadState::Archived && matches!(t.origin.hub_scope(), Some(ReactionScope::Item { .. } | ReactionScope::Outcome { .. })))
            .count()
    };
    assert_eq!(scoped_live(&w), 0, "the premise: every coordinator archived");

    let mut to = Vec::new();
    for (item, coord, worker) in &out {
        let sent = w.ok(World::agent(worker), say(coord, "Done."));
        let queued = events_of(&sent.events, EventKind::ThreadMessageQueued);
        assert_eq!(queued.len(), 1, "{:?}", sent.events);
        assert_eq!(queued[0].detail["rerouted_from"], serde_json::json!(coord.to_string()));
        let target: ThreadId = queued[0].row.id.parse().unwrap();
        to.push((item.clone(), thread_row(&w, &target)));
    }
    for (item, row) in &to[..2] {
        assert_eq!(row.origin.hub_scope(), Some(&ReactionScope::Item { item: item.clone() }), "room for it");
        assert!(matches!(row.state, ThreadState::Asleep | ThreadState::Warm), "never run yet: {:?}", row.state);
        assert_eq!(row.queued.len(), 1);
    }
    assert_eq!(to[2].1.origin.hub_scope(), Some(&ReactionScope::Project { project: project.clone() }), "no room: the project's check-in");
    assert_eq!(scoped_live(&w), 2, "no more than the room");
}
