//! Invariant 9 for queue entries and jobs: what a routine's run made never
//! sets off a routine, whoever writes it down.
//!
//! The hub writes a thread's wait for a turn (`queue.entered`,
//! `queue.moved`, `queue.admitted`) and a job's start and end
//! (`job.started`, `job.ended`); the member's commands write the rest of a
//! wait (`queue.run_next`, `queue.moved`, `queue.cancelled`, and
//! `queue.admitted` when his hub resume lets a turn in). A routine's own
//! thread, its helper, a helper begun on a routine's turn, a shared thread
//! queued for a routine's turn and a job a routine's turn started are each
//! that run's doing, as their thread's own events are: none of them sets a
//! routine off, whoever wrote it.
//!
//! Judged as of the event: a routine's wait says so on its `thread.queued`,
//! and stays that run's once the entry is gone, cancelled before it
//! started, queued again for the member's turn, or taken over by the
//! member; a person's later turn never lets it through. A person's own work
//! still does, also when its wait follows a routine's turn, is written by
//! the member, or its running turn is later steered by a routine.
//!
//! Run with `cargo test -p pill-record --test causes invariant9_queue_job_cause::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;

// ------------------------------------------------------------- the world

struct Ops {
    ops: ProjectId,
    /// A thread of the project whose turn takes the office's one slot, so
    /// whoever wants a turn after it waits in the queue.
    holder: ThreadId,
}

/// A project whose threads run only at a place with room for one, and a
/// sandbox provider for its threads' own jobs.
fn world() -> (World, Ops) {
    let mut w = World::new();
    let ops = w.project("Ops");
    w.hive(&ops);
    let office = w.place("The office machine", 1);
    w.ok(
        w.member(),
        Command::ProjectSetPlaces(ProjectSetPlaces { project: ops.clone(), threads: Some(vec![PlaceSwitch { place: office, on: true }]), jobs: None, job_box: None }),
    );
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
            capabilities: Default::default(),
        }),
    );
    let holder = w.thread(Some(&ops), "Holds the office");
    (w, Ops { ops, holder })
}

fn in_project(project: &ProjectId) -> Scope {
    Scope::Project { project: project.clone() }
}

fn thread_row(w: &World, thread: &ThreadId) -> Thread {
    w.store.find::<Thread>(thread.as_str()).unwrap().unwrap()
}

/// A routine of the project that turns in a thread of its own, run once:
/// its thread, its message waiting.
fn routine_thread(w: &mut World, project: &ProjectId) -> (RoutineId, ThreadId) {
    let create = RoutineCreate {
        id: None,
        scope: in_project(project),
        name: "Maker".into(),
        note: String::new(),
        reads: None,
        when: RoutineWhen::Manual,
        does: RoutineDoes::Turn { text: "Post the summary.".into(), thread: None, role: None, to: RoutineTarget::SameThread, model: None, harness: None, effort: None, speed: None },
        settings: RoutineSettings::default(),
        gate: None,
    };
    let maker: RoutineId = made(&w.ok(w.member(), Command::RoutineCreate(create)));
    w.ok(w.member(), Command::RoutineRunNow(OnRoutine { routine: maker.clone() }));
    let thread = w
        .store
        .all::<Thread>()
        .unwrap()
        .into_iter()
        .find(|t| matches!(&t.origin, ThreadOrigin::Routine { routine, .. } if routine == &maker))
        .expect("its thread")
        .id;
    (maker, thread)
}

/// A routine of the project that posts into `shared`, a thread people
/// work in.
fn poster_into(w: &mut World, project: &ProjectId, shared: &ThreadId) -> RoutineId {
    let create = RoutineCreate {
        id: None,
        scope: in_project(project),
        name: "Morning post".into(),
        note: String::new(),
        reads: None,
        when: RoutineWhen::Manual,
        does: RoutineDoes::Turn { text: "Post the summary.".into(), thread: None, role: None, to: RoutineTarget::Thread { thread: shared.clone() }, model: None, harness: None, effort: None, speed: None },
        settings: RoutineSettings::default(),
        gate: None,
    };
    made(&w.ok(w.member(), Command::RoutineCreate(create)))
}

fn wants(thread: &ThreadId, person_waiting: bool) -> Command {
    Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting, move_up_only_if_queued: false })
}

/// The member writes to `thread`.
fn says(w: &mut World, thread: &ThreadId, text: &str) {
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: thread.clone(), text: text.into(), mentions: Vec::new(), execution_target: None, draft: None }));
}

/// A thread on a turn that took the member's own message.
fn on_his_turn(w: &mut World, thread: &ThreadId) {
    says(w, thread, "Keep going");
    assert_eq!(w.hub(wants(thread, true)).unwrap().output, Output::Started, "{thread} starts at once");
    let row = thread_row(w, thread);
    assert!(matches!((&row.state, &row.turn_by), (ThreadState::Running, Some(Actor::Member { .. }))), "{row:?}");
}

/// A thread's turn takes what waits for it: started at once.
fn its_turn(w: &mut World, thread: &ThreadId) -> Thread {
    assert_eq!(w.hub(wants(thread, false)).unwrap().output, Output::Started, "{thread} starts at once");
    thread_row(w, thread)
}

/// Ends the turn a thread runs, its message taken: what the hub wrote.
fn turn_over(w: &mut World, thread: &ThreadId) -> Applied {
    if let Some(took) = thread_row(w, thread).may_take().map(str::to_owned) {
        w.hub(Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: took })).unwrap();
    }
    w.hub(Command::HubTurnEnded(OnThread { thread: thread.clone() })).unwrap()
}

/// The one event of `kind` a command made about `row`: its seq.
fn one(applied: &Applied, kind: EventKind, row: &RowRef, what: &str) -> u64 {
    let found: Vec<&Event> = applied.events.iter().filter(|e| e.kind == kind && &e.row == row).collect();
    assert_eq!(found.len(), 1, "{what}: one {}: {:?}", kind.as_str(), applied.events);
    found[0].seq
}

fn entry_of(who: &Runner) -> RowRef {
    RowRef::new(RowKind::QueueEntry, who.key())
}

fn thread_runner(thread: &ThreadId) -> Runner {
    Runner::Thread { thread: thread.clone() }
}

/// `thread` wants a turn while the office is full: the seqs of its
/// `queue.entered` and `thread.queued`, both written by the hub.
fn waits_for_a_turn(w: &mut World, thread: &ThreadId, what: &str) -> (u64, u64) {
    let wanted = w.hub(wants(thread, false)).unwrap();
    assert!(matches!(wanted.output, Output::Queued { .. }), "{what}: it waits: {:?}", wanted.output);
    let entered = one(&wanted, EventKind::QueueEntered, &entry_of(&thread_runner(thread)), what);
    let queued = one(&wanted, EventKind::ThreadQueued, &RowRef::new(RowKind::Thread, thread.as_str()), what);
    assert!(wanted.events.iter().all(|e| matches!(e.actor, Actor::Hub)), "{what}: the hub wrote it");
    (entered, queued)
}

// ----------------------------------------------------------------- jobs

/// A job `thread`'s agent starts itself, in a sandbox: unasked, as its own.
fn own_job(w: &mut World, thread: &ThreadId) -> JobId {
    // Each its own command: the very same job started again while the
    // first is active is a retry of it (`job.start` gives the first back).
    static STARTED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = STARTED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let start = JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: thread.clone(), command: format!("make test-{n}"), place: None, sandbox: Some(JobSandbox::default()), notify_on_end: None, node: None, folder: None, if_allowed: false };
    let started = w.ok(World::agent(thread), Command::JobStart(start));
    assert!(matches!(started.output, Output::Created { .. }), "its own job runs unasked: {:?}", started.output);
    made(&started)
}

/// A job the member starts on `thread`: its `job.asked`.
fn members_job(w: &mut World, thread: &ThreadId) -> (JobId, u64) {
    let started = w.ok(w.member(), Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: thread.clone(), command: "make".into(), place: None, sandbox: None, notify_on_end: None, node: None, folder: None, if_allowed: false }));
    let job: JobId = made(&started);
    let asked = one(&started, EventKind::JobAsked, &RowRef::new(RowKind::Job, job.as_str()), "the member's job");
    (job, asked)
}

/// The hub says a job started and then ended: the seqs of `job.started`
/// and `job.ended`.
fn runs_and_ends(w: &mut World, job: &JobId) -> (u64, u64) {
    let row = RowRef::new(RowKind::Job, job.as_str());
    let set = |state, exit_code| Command::HubJobState(JobStateSet { job: job.clone(), state, exit_code, reason: None, placement: None, output_bytes: 0, output_tail: None, sandbox_id: None, sandbox_destroyed: false });
    let started = w.hub(set(JobState::Running, None)).unwrap();
    let started = one(&started, EventKind::JobStarted, &row, "job.started");
    let ended = w.hub(set(JobState::Done, Some(0))).unwrap();
    let ended = one(&ended, EventKind::JobEnded, &row, "job.ended");
    (started, ended)
}

// ------------------------------------------------- resources and queues

/// `who` waits for a printer the holder took first: the seq of its
/// `queue.entered`, written as the member, and the printer.
fn waits_for_a_printer(w: &mut World, holder: &ThreadId, who: &Runner, what: &str) -> (u64, ResourceId) {
    let n = w.store.all::<Resource>().unwrap().len();
    let printer = w.resource(&format!("Printer {n}"), 1);
    let take = |by: Runner| Command::ResourceTake(ResourceTake { resource: printer.clone(), by: Some(by), lease: None, amount: None });
    assert_eq!(w.ok(w.member(), take(thread_runner(holder))).output, Output::Started);
    let queued = w.ok(w.member(), take(who.clone()));
    assert!(matches!(queued.output, Output::Queued { .. }), "{what}: it waits: {:?}", queued.output);
    (one(&queued, EventKind::QueueEntered, &entry_of(who), what), printer)
}

/// What the member does to `who` waiting for a printer: runs it next and
/// moves it to a scanner that is held too, then has the scanner given back
/// (it is admitted) or cancels its wait. The seqs of `queue.run_next`,
/// `queue.moved`, and `queue.admitted` or `queue.cancelled`.
fn queue_moves(w: &mut World, holder: &ThreadId, who: &Runner, admit: bool, what: &str) -> [(EventKind, u64); 4] {
    let (entered, _) = waits_for_a_printer(w, holder, who, what);
    let next = w.ok(w.member(), Command::QueueRunNext(OnQueued { who: who.clone() }));
    let next = one(&next, EventKind::QueueRunNext, &entry_of(who), what);
    let n = w.store.all::<Resource>().unwrap().len();
    let scanner = w.resource(&format!("Scanner {n}"), 1);
    let hold = Command::ResourceTake(ResourceTake { resource: scanner.clone(), by: Some(thread_runner(holder)), lease: None, amount: None });
    assert_eq!(w.ok(w.member(), hold).output, Output::Started);
    let moved = w.ok(w.member(), Command::QueueMove(QueueMove { who: who.clone(), to: Capacity::Resource { resource: scanner.clone() } }));
    let moved = one(&moved, EventKind::QueueMoved, &entry_of(who), what);
    assert!(w.store.find::<QueueEntry>(&who.key()).unwrap().is_some(), "{what}: it still waits");
    let gone = if admit {
        let given = w.ok(w.member(), Command::ResourceGiveBack(ResourceGiveBack { resource: scanner, by: Some(thread_runner(holder)) }));
        (EventKind::QueueAdmitted, one(&given, EventKind::QueueAdmitted, &entry_of(who), what))
    } else {
        let cancelled = w.ok(w.member(), Command::QueueCancel(OnQueued { who: who.clone() }));
        (EventKind::QueueCancelled, one(&cancelled, EventKind::QueueCancelled, &entry_of(who), what))
    };
    assert!(w.store.find::<QueueEntry>(&who.key()).unwrap().is_none(), "{what}: it waits no more");
    [(EventKind::QueueEntered, entered), (EventKind::QueueRunNext, next), (EventKind::QueueMoved, moved), gone]
}

// ------------------------------------------------------------ the check

/// A new routine of the workspace on `event`, set off by event `seq`.
fn trigger(w: &mut World, event: EventKind, seq: u64) -> Result<Applied, Rejected> {
    let name = event.as_str();
    let n = w.store.all::<Routine>().unwrap().len();
    let when = RoutineWhen::On { event: name.into(), filter: None, debounce_ms: Some(1_000), coalesce: true };
    let create = RoutineCreate { id: None, scope: Scope::Workspace, name: format!("Watch {name} {n}"), note: String::new(), reads: None, when, does: RoutineDoes::turn("Look."), settings: RoutineSettings::default(), gate: None };
    let routine: RoutineId = made(&w.ok(w.member(), Command::RoutineCreate(create)));
    w.hub(Command::HubRoutineTriggerEvent(RoutineTriggerEvent {
        routine,
        event: name.into(),
        payload: None,
        cause: Some(seq),
        origin_is_routine: false,
        channel: None,
        labels: Vec::new(),
        state: None,
        actor_kind: None,
    }))
}

/// Event `seq` is a routine's run's doing: it sets off no routine, refused
/// as such (never as out of reach), nor starts a run as its cause.
fn never_sets_off(w: &mut World, event: EventKind, seq: u64, what: &str) {
    let refused = trigger(w, event, seq);
    assert!(matches!(refused, Err(Rejected::NotAllowed { .. })), "{what}: {} {seq} sets a routine off: {refused:?}", event.as_str());
    let n = w.store.all::<Routine>().unwrap().len();
    let create = RoutineCreate { id: None, scope: Scope::Workspace, name: format!("By hand {n}"), note: String::new(), reads: None, when: RoutineWhen::Manual, does: RoutineDoes::turn("Look."), settings: RoutineSettings::default(), gate: None };
    let routine: RoutineId = made(&w.ok(w.member(), Command::RoutineCreate(create)));
    let refused = w.hub(Command::HubRunStarted(RunStart { id: None, routine, asked: false, cause: Some(seq) }));
    assert!(matches!(refused, Err(Rejected::NotAllowed { .. })), "{what}: {} {seq} starts a run as its cause: {refused:?}", event.as_str());
}

/// Event `seq` is a person's doing: it sets a routine off.
fn sets_off(w: &mut World, event: EventKind, seq: u64, what: &str) {
    match trigger(w, event, seq) {
        Ok(ran) => assert!(matches!(ran.output, Output::Created { .. }), "{what}: {} {seq}: {:?}", event.as_str(), ran.output),
        Err(refused) => panic!("{what}: {} {seq} sets off no routine: {refused:?}", event.as_str()),
    }
}

/// Event `seq` is a person's doing: it starts a run as its cause. For an
/// entry that is gone, whose event no routine's reach sees any more.
fn starts_a_run(w: &mut World, event: EventKind, seq: u64, what: &str) {
    let n = w.store.all::<Routine>().unwrap().len();
    let create = RoutineCreate { id: None, scope: Scope::Workspace, name: format!("By hand {n}"), note: String::new(), reads: None, when: RoutineWhen::Manual, does: RoutineDoes::turn("Look."), settings: RoutineSettings::default(), gate: None };
    let routine: RoutineId = made(&w.ok(w.member(), Command::RoutineCreate(create)));
    match w.hub(Command::HubRunStarted(RunStart { id: None, routine, asked: false, cause: Some(seq) })) {
        Ok(ran) => assert!(matches!(ran.output, Output::Created { .. }), "{what}: {} {seq}: {:?}", event.as_str(), ran.output),
        Err(refused) => panic!("{what}: {} {seq} starts no run as its cause: {refused:?}", event.as_str()),
    }
}

// -------------------------------------------- a routine's own thread

#[test]
fn a_routines_own_thread_and_its_helper_waiting_for_a_turn_never_set_one_off() {
    let (mut w, o) = world();
    let (_, its_thread) = routine_thread(&mut w, &o.ops);
    on_his_turn(&mut w, &o.holder);
    let (entered, queued) = waits_for_a_turn(&mut w, &its_thread, "the routine's thread");
    never_sets_off(&mut w, EventKind::QueueEntered, entered, "the routine's thread");
    never_sets_off(&mut w, EventKind::ThreadQueued, queued, "the routine's thread");

    // A person waiting on it moves it up: the hub writes that too.
    let moved = w.hub(wants(&its_thread, true)).unwrap();
    let moved = one(&moved, EventKind::QueueMoved, &entry_of(&thread_runner(&its_thread)), "moved up");
    never_sets_off(&mut w, EventKind::QueueMoved, moved, "the routine's thread, moved up");

    // A helper it starts, waiting for its own turn on a member's message.
    let helper: ThreadId = made(&w.ok(World::agent(&its_thread), Command::ThreadCreate(new_thread(Some(&o.ops), "Helper"))));
    says(&mut w, &helper, "Do the part");
    let (entered, _) = waits_for_a_turn(&mut w, &helper, "the routine's helper");
    never_sets_off(&mut w, EventKind::QueueEntered, entered, "the routine's helper");

    // Its turn is let in once the office is free: the hub writes that it
    // was admitted, and it is gone from the queue.
    let freed = turn_over(&mut w, &o.holder);
    let admitted = one(&freed, EventKind::QueueAdmitted, &entry_of(&thread_runner(&its_thread)), "admitted");
    never_sets_off(&mut w, EventKind::QueueAdmitted, admitted, "the routine's thread, admitted");
}

#[test]
fn what_the_member_does_to_a_routines_thread_in_the_queue_never_sets_one_off() {
    let (mut w, o) = world();
    let (_, its_thread) = routine_thread(&mut w, &o.ops);
    let who = thread_runner(&its_thread);
    for (kind, seq) in queue_moves(&mut w, &o.holder, &who, false, "the routine's thread") {
        never_sets_off(&mut w, kind, seq, "the routine's thread");
    }
    let helper: ThreadId = made(&w.ok(World::agent(&its_thread), Command::ThreadCreate(new_thread(Some(&o.ops), "Helper"))));
    for (kind, seq) in queue_moves(&mut w, &o.holder, &thread_runner(&helper), true, "the routine's helper") {
        never_sets_off(&mut w, kind, seq, "the routine's helper");
    }
}

#[test]
fn a_routines_threads_jobs_never_set_one_off() {
    let (mut w, o) = world();
    let (_, its_thread) = routine_thread(&mut w, &o.ops);
    // Its agent's own job: the hub writes its start and end.
    let job = own_job(&mut w, &its_thread);
    let (started, ended) = runs_and_ends(&mut w, &job);
    never_sets_off(&mut w, EventKind::JobStarted, started, "the routine's thread's own job");
    never_sets_off(&mut w, EventKind::JobEnded, ended, "the routine's thread's own job");

    // A job the member starts on the routine's thread.
    let (job, asked) = members_job(&mut w, &its_thread);
    never_sets_off(&mut w, EventKind::JobAsked, asked, "the member's job on the routine's thread");
    let (started, ended) = runs_and_ends(&mut w, &job);
    never_sets_off(&mut w, EventKind::JobStarted, started, "the member's job on the routine's thread");
    never_sets_off(&mut w, EventKind::JobEnded, ended, "the member's job on the routine's thread");

    // Its jobs waiting for a resource, admitted or cancelled.
    let job = own_job(&mut w, &its_thread);
    for (kind, seq) in queue_moves(&mut w, &o.holder, &Runner::Job { job }, true, "the routine's thread's job") {
        never_sets_off(&mut w, kind, seq, "the routine's thread's job");
    }
    let (job, _) = members_job(&mut w, &its_thread);
    for (kind, seq) in queue_moves(&mut w, &o.holder, &Runner::Job { job }, false, "the member's job on the routine's thread") {
        never_sets_off(&mut w, kind, seq, "the member's job on the routine's thread");
    }
}

// -------------------------------------- a helper begun on a routine's turn

#[test]
fn a_helper_begun_on_a_routines_turn_waiting_or_running_a_job_never_sets_one_off() {
    let (mut w, o) = world();
    let shared = w.discussion(&o.ops, "Shared");
    let poster = poster_into(&mut w, &o.ops, &shared);
    w.ok(w.member(), Command::RoutineRunNow(OnRoutine { routine: poster.clone() }));
    // The routine's turn takes the office's one slot.
    assert_eq!(its_turn(&mut w, &shared).turn_routine.as_ref(), Some(&poster));
    let helper: ThreadId = made(&w.ok(World::agent(&shared), Command::ThreadCreate(new_thread(Some(&o.ops), "Its helper"))));
    assert_eq!(thread_row(&w, &helper).from_routine_turn.as_ref(), Some(&poster));

    // Its job, while the parent is still on the routine's turn.
    let job = own_job(&mut w, &helper);
    let (started, ended) = runs_and_ends(&mut w, &job);
    never_sets_off(&mut w, EventKind::JobStarted, started, "the helper's job");
    never_sets_off(&mut w, EventKind::JobEnded, ended, "the helper's job");

    // The parent moves on to the member's turn: the helper's later job
    // stays the routine's.
    let job = own_job(&mut w, &helper);
    turn_over(&mut w, &shared);
    on_his_turn(&mut w, &shared);
    let (started, ended) = runs_and_ends(&mut w, &job);
    never_sets_off(&mut w, EventKind::JobStarted, started, "the helper's later job");
    never_sets_off(&mut w, EventKind::JobEnded, ended, "the helper's later job");

    // Its own turn takes a member's message, and waits for the office the
    // parent's turn holds.
    says(&mut w, &helper, "Do the part");
    let (entered, queued) = waits_for_a_turn(&mut w, &helper, "the helper begun on a routine's turn");
    never_sets_off(&mut w, EventKind::QueueEntered, entered, "the helper begun on a routine's turn");
    never_sets_off(&mut w, EventKind::ThreadQueued, queued, "the helper begun on a routine's turn");
}

// -------------------- a shared thread queued for a routine's turn

#[test]
fn a_shared_thread_queued_for_a_routines_turn_after_a_members_never_sets_one_off() {
    let (mut w, o) = world();
    let shared = w.discussion(&o.ops, "Shared");
    let poster = poster_into(&mut w, &o.ops, &shared);
    // Turn 1, the member's, ends.
    on_his_turn(&mut w, &shared);
    turn_over(&mut w, &shared);

    // The routine posts while the office is full: its turn waits.
    on_his_turn(&mut w, &o.holder);
    w.ok(w.member(), Command::RoutineRunNow(OnRoutine { routine: poster.clone() }));
    let (entered, queued) = waits_for_a_turn(&mut w, &shared, "the routine's queued turn");
    assert_eq!(thread_row(&w, &shared).turn_routine.as_ref(), Some(&poster), "the turn that waits is the routine's");
    never_sets_off(&mut w, EventKind::QueueEntered, entered, "the routine's queued turn");
    never_sets_off(&mut w, EventKind::ThreadQueued, queued, "the routine's queued turn");
    let moved = w.hub(wants(&shared, true)).unwrap();
    let moved = one(&moved, EventKind::QueueMoved, &entry_of(&thread_runner(&shared)), "moved up");
    never_sets_off(&mut w, EventKind::QueueMoved, moved, "the routine's queued turn, moved up");

    // Turn 2, the routine's, is let in once the office is free.
    let freed = turn_over(&mut w, &o.holder);
    let admitted = one(&freed, EventKind::QueueAdmitted, &entry_of(&thread_runner(&shared)), "admitted");
    let started = one(&freed, EventKind::TurnStarted, &RowRef::new(RowKind::Thread, shared.as_str()), "turn 2");
    assert!(freed.events.iter().any(|e| e.seq == started && e.detail["routine"] == serde_json::json!(poster)), "turn 2 is the routine's");
    never_sets_off(&mut w, EventKind::QueueAdmitted, admitted, "the routine's turn, admitted");

    // Turn 3, the member's: what was written of the routine's turn is
    // judged as of then.
    turn_over(&mut w, &shared);
    on_his_turn(&mut w, &shared);
    w.pass(5_000);
    for (kind, seq) in [(EventKind::QueueEntered, entered), (EventKind::ThreadQueued, queued), (EventKind::QueueMoved, moved), (EventKind::QueueAdmitted, admitted)] {
        never_sets_off(&mut w, kind, seq, "the routine's turn, on the member's later turn");
    }

    // A member's turn queued after the routine's ended is the member's.
    turn_over(&mut w, &shared);
    on_his_turn(&mut w, &o.holder);
    says(&mut w, &shared, "Your own next step");
    let (entered, queued) = waits_for_a_turn(&mut w, &shared, "the member's queued turn");
    assert!(thread_row(&w, &shared).turn_routine.is_none(), "the turn that waits is the member's");
    sets_off(&mut w, EventKind::QueueEntered, entered, "the member's queued turn after the routine's");
    sets_off(&mut w, EventKind::ThreadQueued, queued, "the member's queued turn after the routine's");
}

/// The member resumes the hub, and a routine's turn that waited on it is
/// let in as the member writes it: still that run's doing.
#[test]
fn a_routines_queued_turn_the_member_lets_in_never_sets_one_off() {
    let (mut w, o) = world();
    let shared = w.discussion(&o.ops, "Shared");
    let poster = poster_into(&mut w, &o.ops, &shared);
    // Turn 1, the member's, ends.
    on_his_turn(&mut w, &shared);
    turn_over(&mut w, &shared);

    // The routine posts while the hub is paused: its turn is held.
    w.ok(w.member(), Command::RoutineRunNow(OnRoutine { routine: poster.clone() }));
    w.ok(w.member(), Command::WorkspacePauseHub(NoArgs {}));
    let (entered, queued) = waits_for_a_turn(&mut w, &shared, "the routine's held turn");
    assert_eq!(thread_row(&w, &shared).turn_routine.as_ref(), Some(&poster), "the turn that waits is the routine's");
    never_sets_off(&mut w, EventKind::QueueEntered, entered, "the routine's held turn");
    never_sets_off(&mut w, EventKind::ThreadQueued, queued, "the routine's held turn");

    // The member resumes the hub: the turn is let in, written as him.
    let resumed = w.ok(w.member(), Command::WorkspaceResumeHub(NoArgs {}));
    let admitted = one(&resumed, EventKind::QueueAdmitted, &entry_of(&thread_runner(&shared)), "admitted on resume");
    let event = resumed.events.iter().find(|e| e.seq == admitted).unwrap();
    assert!(matches!(event.actor, Actor::Member { .. }), "the member's resume lets it in: {:?}", event.actor);
    never_sets_off(&mut w, EventKind::QueueAdmitted, admitted, "the routine's turn, let in by the member");

    // And still so on the member's later turn.
    turn_over(&mut w, &shared);
    on_his_turn(&mut w, &shared);
    w.pass(5_000);
    never_sets_off(&mut w, EventKind::QueueAdmitted, admitted, "the routine's turn let in, on the member's later turn");
}

/// The same entry waits again, now for the member's turn: what was written
/// of the routine's earlier wait is judged by the turn that waited then,
/// never by the one that waits now.
#[test]
fn a_routines_earlier_wait_is_judged_as_of_then_when_the_entry_waits_again() {
    let (mut w, o) = world();
    let shared = w.discussion(&o.ops, "Shared");
    let poster = poster_into(&mut w, &o.ops, &shared);
    on_his_turn(&mut w, &shared);
    turn_over(&mut w, &shared);

    // The routine's turn waits, then runs and ends.
    on_his_turn(&mut w, &o.holder);
    w.ok(w.member(), Command::RoutineRunNow(OnRoutine { routine: poster.clone() }));
    let (routines_entered, routines_queued) = waits_for_a_turn(&mut w, &shared, "the routine's wait");
    let moved = w.hub(wants(&shared, true)).unwrap();
    let routines_moved = one(&moved, EventKind::QueueMoved, &entry_of(&thread_runner(&shared)), "moved up");
    turn_over(&mut w, &o.holder);
    assert_eq!(thread_row(&w, &shared).state, ThreadState::Running, "the routine's turn runs");
    turn_over(&mut w, &shared);

    // The member's turn waits in the same entry now.
    on_his_turn(&mut w, &o.holder);
    says(&mut w, &shared, "Your own next step");
    let (members_entered, members_queued) = waits_for_a_turn(&mut w, &shared, "the member's wait");
    let entry = w.store.find::<QueueEntry>(&thread_runner(&shared).key()).unwrap().expect("it waits again");
    assert_eq!(entry.turn, thread_row(&w, &shared).turn, "the entry waits with the member's turn");
    assert!(thread_row(&w, &shared).turn_routine.is_none(), "the turn that waits is the member's");
    w.pass(5_000);

    for (kind, seq) in [(EventKind::QueueEntered, routines_entered), (EventKind::ThreadQueued, routines_queued), (EventKind::QueueMoved, routines_moved)] {
        never_sets_off(&mut w, kind, seq, "the routine's earlier wait, while the member's waits");
    }
    sets_off(&mut w, EventKind::QueueEntered, members_entered, "the member's wait");
    sets_off(&mut w, EventKind::ThreadQueued, members_queued, "the member's wait");
}

// ----------------------------- a job a routine's turn started, run later

#[test]
fn a_job_started_on_a_routines_turn_never_sets_one_off_on_a_members_later_turn() {
    let (mut w, o) = world();
    let shared = w.discussion(&o.ops, "Shared");
    let poster = poster_into(&mut w, &o.ops, &shared);
    w.ok(w.member(), Command::RoutineRunNow(OnRoutine { routine: poster.clone() }));
    assert_eq!(its_turn(&mut w, &shared).turn_routine.as_ref(), Some(&poster));
    // Started on the routine's turn: one to run, one to wait.
    let runs = own_job(&mut w, &shared);
    let waits = own_job(&mut w, &shared);
    let waits_too = own_job(&mut w, &shared);
    turn_over(&mut w, &shared);
    on_his_turn(&mut w, &shared);
    w.pass(5_000);

    let (started, ended) = runs_and_ends(&mut w, &runs);
    never_sets_off(&mut w, EventKind::JobStarted, started, "a job of the routine's turn, on the member's");
    never_sets_off(&mut w, EventKind::JobEnded, ended, "a job of the routine's turn, on the member's");
    for (kind, seq) in queue_moves(&mut w, &o.holder, &Runner::Job { job: waits }, true, "a job of the routine's turn, waiting") {
        never_sets_off(&mut w, kind, seq, "a job of the routine's turn, waiting");
    }
    for (kind, seq) in queue_moves(&mut w, &o.holder, &Runner::Job { job: waits_too }, false, "a job of the routine's turn, cancelled") {
        never_sets_off(&mut w, kind, seq, "a job of the routine's turn, cancelled");
    }

    // A job the member starts on his own turn sets routines off.
    let (mine, asked) = members_job(&mut w, &shared);
    sets_off(&mut w, EventKind::JobAsked, asked, "a job of the member's turn");
    let (entered, _) = waits_for_a_printer(&mut w, &o.holder, &Runner::Job { job: mine.clone() }, "a job of the member's turn");
    sets_off(&mut w, EventKind::QueueEntered, entered, "a job of the member's turn, waiting");
    w.ok(w.member(), Command::QueueCancel(OnQueued { who: Runner::Job { job: mine.clone() } }));
    let (started, ended) = runs_and_ends(&mut w, &mine);
    sets_off(&mut w, EventKind::JobStarted, started, "a job of the member's turn");
    sets_off(&mut w, EventKind::JobEnded, ended, "a job of the member's turn");
}

// ------------------------- Step 4: a wait judged as of the event (P2-1)

/// A shared thread whose member's turn ended, the office held, and the
/// routine's turn queued on it: its `queue.entered` and `thread.queued`.
fn routines_turn_waits(w: &mut World, o: &Ops) -> (ThreadId, RoutineId, u64, u64) {
    let shared = w.discussion(&o.ops, "Shared");
    let poster = poster_into(w, &o.ops, &shared);
    on_his_turn(w, &shared);
    turn_over(w, &shared);
    on_his_turn(w, &o.holder);
    w.ok(w.member(), Command::RoutineRunNow(OnRoutine { routine: poster.clone() }));
    let (entered, queued) = waits_for_a_turn(w, &shared, "the routine's queued turn");
    assert_eq!(thread_row(w, &shared).turn_routine.as_ref(), Some(&poster), "the turn that waits is the routine's");
    (shared, poster, entered, queued)
}

/// The member cancels the wait: the seq of its `queue.cancelled`. The turn
/// never started.
fn cancelled(w: &mut World, thread: &ThreadId) -> u64 {
    let cancelled = w.ok(w.member(), Command::QueueCancel(OnQueued { who: thread_runner(thread) }));
    let seq = one(&cancelled, EventKind::QueueCancelled, &entry_of(&thread_runner(thread)), "cancelled");
    let row = thread_row(w, thread);
    assert!(row.turn.is_none() && row.state != ThreadState::Running, "the turn is gone, never started: {row:?}");
    seq
}

#[test]
fn a_routines_queued_turn_cancelled_before_it_starts_never_sets_one_off() {
    let (mut w, o) = world();
    let (shared, _, entered, queued) = routines_turn_waits(&mut w, &o);
    let cancelled = cancelled(&mut w, &shared);
    w.pass(5_000);
    for (kind, seq) in [(EventKind::ThreadQueued, queued), (EventKind::QueueEntered, entered), (EventKind::QueueCancelled, cancelled)] {
        never_sets_off(&mut w, kind, seq, "the routine's cancelled wait");
    }
}

#[test]
fn a_routines_cancelled_wait_stays_its_own_when_the_member_queues_his_turn() {
    let (mut w, o) = world();
    let (shared, poster, entered, queued) = routines_turn_waits(&mut w, &o);
    let cancelled = cancelled(&mut w, &shared);
    // The routine's message goes too; the member's own turn waits next.
    let message = thread_row(&w, &shared).queued.iter().find(|m| m.from_routine.as_ref() == Some(&poster)).expect("the routine's message still waits").id.clone();
    w.ok(w.member(), Command::ThreadQueuedCancel(QueuedOne { thread: shared.clone(), message }));
    says(&mut w, &shared, "Your own next step");
    let (members_entered, members_queued) = waits_for_a_turn(&mut w, &shared, "the member's wait");
    assert!(thread_row(&w, &shared).turn_routine.is_none(), "the turn that waits is the member's");
    w.pass(5_000);
    for (kind, seq) in [(EventKind::ThreadQueued, queued), (EventKind::QueueEntered, entered), (EventKind::QueueCancelled, cancelled)] {
        never_sets_off(&mut w, kind, seq, "the routine's cancelled wait, while the member's waits");
    }
    sets_off(&mut w, EventKind::ThreadQueued, members_queued, "the member's wait after the routine's was cancelled");
    sets_off(&mut w, EventKind::QueueEntered, members_entered, "the member's wait after the routine's was cancelled");
}

/// The member writes into a Hive discussion while a routine's turn waits
/// there: the waiting turn becomes his (`run::thread_send`), same id.
#[test]
fn a_routines_wait_the_member_takes_over_stays_its_own_and_his_turn_is_his() {
    let (mut w, o) = world();
    let (shared, _, entered, queued) = routines_turn_waits(&mut w, &o);
    let turn = thread_row(&w, &shared).turn.clone();
    let took = w.ok(w.member(), Command::ThreadSend(ThreadText { thread: shared.clone(), text: "Me first".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    let row = thread_row(&w, &shared);
    assert_eq!(row.turn, turn, "the same turn, taken over");
    assert!(row.turn_routine.is_none(), "now the member's: {row:?}");
    let shared_row = RowRef::new(RowKind::Thread, shared.as_str());
    let started = if row.state == ThreadState::Running {
        one(&took, EventKind::TurnStarted, &shared_row, "his turn")
    } else {
        let freed = turn_over(&mut w, &o.holder);
        one(&freed, EventKind::TurnStarted, &shared_row, "his turn")
    };
    w.pass(5_000);
    never_sets_off(&mut w, EventKind::ThreadQueued, queued, "the routine's wait, taken over");
    never_sets_off(&mut w, EventKind::QueueEntered, entered, "the routine's wait, taken over");
    sets_off(&mut w, EventKind::TurnStarted, started, "the member's turn it became");
}

/// A member's wait, let in, and then a routine's thread steers the turn
/// it runs: the rest of that turn is the routine's, never the wait it
/// began with.
#[test]
fn a_members_wait_stays_his_when_a_routine_later_steers_his_running_turn() {
    let (mut w, o) = world();
    let (_, its_thread) = routine_thread(&mut w, &o.ops);
    // A thread that works, not a discussion with Hive: a question for Hive
    // is an ask, never a peer's question.
    let shared = w.thread(Some(&o.ops), "Shared work");
    on_his_turn(&mut w, &o.holder);
    says(&mut w, &shared, "Your own step");
    let (entered, queued) = waits_for_a_turn(&mut w, &shared, "the member's wait");
    let freed = turn_over(&mut w, &o.holder);
    let admitted = one(&freed, EventKind::QueueAdmitted, &entry_of(&thread_runner(&shared)), "admitted");
    assert_eq!(thread_row(&w, &shared).state, ThreadState::Running, "his turn runs");
    w.ok(World::agent(&its_thread), Command::ThreadSteer(ThreadText { thread: shared.clone(), text: "File the follow-up too.".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    assert!(thread_row(&w, &shared).turn_routine.is_some(), "the routine's steer marks the rest of the running turn");
    for when in ["while the routine's steer is in his turn", "after that turn ended"] {
        w.pass(5_000);
        sets_off(&mut w, EventKind::ThreadQueued, queued, &format!("the member's wait, {when}"));
        starts_a_run(&mut w, EventKind::QueueEntered, entered, &format!("the member's wait, {when}"));
        starts_a_run(&mut w, EventKind::QueueAdmitted, admitted, &format!("the member's wait, {when}"));
        if thread_row(&w, &shared).state == ThreadState::Running {
            turn_over(&mut w, &shared);
        }
    }
}

// --------------- Step 4: the member writes a person's wait (P2-2)

/// A routine's turn ended on a shared thread; the member's turn waits
/// next, held while the hub is paused. What the member writes of that wait
/// (run next, moved, let in by his resume) sets routines off.
#[test]
fn what_the_member_writes_of_his_wait_after_a_routines_turn_sets_routines_off() {
    let (mut w, o) = world();
    let shared = w.discussion(&o.ops, "Shared");
    let poster = poster_into(&mut w, &o.ops, &shared);
    w.ok(w.member(), Command::RoutineRunNow(OnRoutine { routine: poster.clone() }));
    assert_eq!(its_turn(&mut w, &shared).turn_routine.as_ref(), Some(&poster), "the routine's turn");
    turn_over(&mut w, &shared);

    w.ok(w.member(), Command::WorkspacePauseHub(NoArgs {}));
    says(&mut w, &shared, "Your own next step");
    let (entered, queued) = waits_for_a_turn(&mut w, &shared, "the member's held wait");
    assert!(thread_row(&w, &shared).turn_routine.is_none(), "the turn that waits is the member's");
    sets_off(&mut w, EventKind::QueueEntered, entered, "the member's wait after the routine's turn");
    sets_off(&mut w, EventKind::ThreadQueued, queued, "the member's wait after the routine's turn");

    let who = thread_runner(&shared);
    let next = w.ok(w.member(), Command::QueueRunNext(OnQueued { who: who.clone() }));
    let next = one(&next, EventKind::QueueRunNext, &entry_of(&who), "run next");
    assert!(w.store.find::<QueueEntry>(&who.key()).unwrap().is_some(), "it still waits");
    sets_off(&mut w, EventKind::QueueRunNext, next, "the member runs his wait next");
    starts_a_run(&mut w, EventKind::QueueRunNext, next, "the member runs his wait next");

    let waits_for = w.store.find::<QueueEntry>(&who.key()).unwrap().expect("it waits").waits_for;
    let moved = w.ok(w.member(), Command::QueueMove(QueueMove { who: who.clone(), to: waits_for }));
    let moved = one(&moved, EventKind::QueueMoved, &entry_of(&who), "moved");
    sets_off(&mut w, EventKind::QueueMoved, moved, "the member moves his wait");
    starts_a_run(&mut w, EventKind::QueueMoved, moved, "the member moves his wait");

    let resumed = w.ok(w.member(), Command::WorkspaceResumeHub(NoArgs {}));
    let admitted = one(&resumed, EventKind::QueueAdmitted, &entry_of(&who), "admitted on resume");
    let event = resumed.events.iter().find(|e| e.seq == admitted).unwrap();
    assert!(matches!(event.actor, Actor::Member { .. }), "the member's resume lets it in: {:?}", event.actor);
    starts_a_run(&mut w, EventKind::QueueAdmitted, admitted, "the member's wait, let in by his resume");
}

// ------------------------------------------------------- a person's work

#[test]
fn a_persons_own_thread_and_jobs_still_set_routines_off() {
    let (mut w, o) = world();
    let errands = w.thread(Some(&o.ops), "Errands");
    on_his_turn(&mut w, &o.holder);
    says(&mut w, &errands, "Run the errands");
    let (entered, queued) = waits_for_a_turn(&mut w, &errands, "a person's thread");
    sets_off(&mut w, EventKind::QueueEntered, entered, "a person's thread");
    sets_off(&mut w, EventKind::ThreadQueued, queued, "a person's thread");

    // The member's job on it, waiting for a resource, then run.
    let (job, asked) = members_job(&mut w, &errands);
    sets_off(&mut w, EventKind::JobAsked, asked, "the member's job");
    let (entered, _) = waits_for_a_printer(&mut w, &o.holder, &Runner::Job { job: job.clone() }, "the member's job");
    sets_off(&mut w, EventKind::QueueEntered, entered, "the member's job, waiting");
    w.ok(w.member(), Command::QueueCancel(OnQueued { who: Runner::Job { job: job.clone() } }));
    let (started, ended) = runs_and_ends(&mut w, &job);
    sets_off(&mut w, EventKind::JobStarted, started, "the member's job");
    sets_off(&mut w, EventKind::JobEnded, ended, "the member's job");

    // A thread waiting for a resource.
    let other = w.thread(Some(&o.ops), "Other errands");
    let (entered, _) = waits_for_a_printer(&mut w, &o.holder, &thread_runner(&other), "a person's thread, for a printer");
    sets_off(&mut w, EventKind::QueueEntered, entered, "a person's thread, for a printer");
}

// ---------------------------------- a job a routine's turn stopped

/// The hub says `job` is now `state`: the seq of the one `kind` event it
/// wrote of it.
fn hub_says(w: &mut World, job: &JobId, state: JobState, exit_code: Option<i32>, kind: EventKind) -> u64 {
    let set = Command::HubJobState(JobStateSet { job: job.clone(), state, exit_code, reason: None, placement: None, output_bytes: 0, output_tail: None, sandbox_id: None, sandbox_destroyed: false });
    let applied = w.hub(set).unwrap();
    one(&applied, kind, &RowRef::new(RowKind::Job, job.as_str()), kind.as_str())
}

fn job_row(w: &World, job: &JobId) -> Job {
    w.store.find::<Job>(job.as_str()).unwrap().unwrap()
}

/// The project's Hive, and a routine that posts into it: its turns there
/// are that routine's run's.
fn hive_and_poster(w: &mut World, o: &Ops) -> (ThreadId, RoutineId) {
    let hive = w.hive(&o.ops);
    let poster = poster_into(w, &o.ops, &hive);
    (hive, poster)
}

/// Hive on the routine's turn in it.
fn on_the_routines_turn(w: &mut World, hive: &ThreadId, poster: &RoutineId) {
    w.ok(w.member(), Command::RoutineRunNow(OnRoutine { routine: poster.clone() }));
    assert_eq!(its_turn(w, hive).turn_routine.as_ref(), Some(poster), "the premise: Hive is on the routine's turn");
}

/// Hive stopping the member's running job on a routine's turn makes its
/// `Stopped` end that run's doing, settled as the stop is asked: it never
/// sets a routine off, also once Hive has moved on to the member's turn
/// before the hub says it stopped. What came before the stop (the job's
/// `job.asked` and `job.started`, the member's) still does.
#[test]
fn a_job_stopped_on_a_routines_turn_never_sets_one_off_by_its_end() {
    let (mut w, o) = world();
    let (hive, poster) = hive_and_poster(&mut w, &o);
    let (job, asked) = members_job(&mut w, &o.holder);
    let started = hub_says(&mut w, &job, JobState::Running, None, EventKind::JobStarted);

    on_the_routines_turn(&mut w, &hive, &poster);
    w.ok(World::agent(&hive), Command::JobStop(OnJob { job: job.clone() }));
    let row = job_row(&w, &job);
    assert_eq!((row.stopped_by.clone(), row.stopped_by_routine.clone()), (Some(World::agent(&hive)), Some(poster.clone())), "settled as it is asked");

    // A queued job stopped on that turn is marked alike, its end written
    // at once.
    let (queued, _) = members_job(&mut w, &o.holder);
    let stopped = w.ok(World::agent(&hive), Command::JobStop(OnJob { job: queued.clone() }));
    let queued_end = one(&stopped, EventKind::JobEnded, &RowRef::new(RowKind::Job, queued.as_str()), "the queued job's end");
    assert_eq!(job_row(&w, &queued).stopped_by_routine.as_ref(), Some(&poster));

    // Hive's routine turn ends and the member's begins before the node
    // says the job stopped.
    turn_over(&mut w, &hive);
    on_his_turn(&mut w, &hive);
    let ended = hub_says(&mut w, &job, JobState::Stopped, None, EventKind::JobEnded);
    assert_eq!(job_row(&w, &job).stopped_by_routine.as_ref(), Some(&poster), "kept with its `Stopped` end");
    never_sets_off(&mut w, EventKind::JobEnded, ended, "a job a routine's turn stopped");
    never_sets_off(&mut w, EventKind::JobEnded, queued_end, "a queued job a routine's turn stopped");

    // No retroactive taint: the member's ask and its start still do.
    sets_off(&mut w, EventKind::JobAsked, asked, "the member's job, later stopped by a routine's turn");
    sets_off(&mut w, EventKind::JobStarted, started, "the member's job, later stopped by a routine's turn");
}

/// Hive stopping the member's job on the member's turn, then taking a
/// routine's turn before the hub says it stopped: its end is the member's
/// doing still, and sets a routine off.
#[test]
fn a_job_stopped_on_the_members_turn_sets_one_off_whatever_turn_follows() {
    let (mut w, o) = world();
    let (hive, poster) = hive_and_poster(&mut w, &o);
    let (job, _) = members_job(&mut w, &o.holder);
    hub_says(&mut w, &job, JobState::Running, None, EventKind::JobStarted);

    on_his_turn(&mut w, &hive);
    w.ok(World::agent(&hive), Command::JobStop(OnJob { job: job.clone() }));
    let row = job_row(&w, &job);
    assert_eq!((row.stopped_by.clone(), row.stopped_by_routine.clone()), (Some(World::agent(&hive)), None), "a person's stop");

    turn_over(&mut w, &hive);
    on_the_routines_turn(&mut w, &hive, &poster);
    let ended = hub_says(&mut w, &job, JobState::Stopped, None, EventKind::JobEnded);
    sets_off(&mut w, EventKind::JobEnded, ended, "a job the member's turn stopped");
}

/// A stop asked on a routine's turn that the job's own end beat (`Done`,
/// `Failed`) was not that stop: the stopper and its routine are cleared,
/// and the end, the member's job's, sets a routine off.
#[test]
fn an_end_that_beat_a_routines_stop_sets_one_off() {
    let (mut w, o) = world();
    let (hive, poster) = hive_and_poster(&mut w, &o);
    on_the_routines_turn(&mut w, &hive, &poster);
    for (state, exit_code) in [(JobState::Done, Some(0)), (JobState::Failed, Some(1))] {
        let (job, _) = members_job(&mut w, &o.holder);
        hub_says(&mut w, &job, JobState::Running, None, EventKind::JobStarted);
        w.ok(World::agent(&hive), Command::JobStop(OnJob { job: job.clone() }));
        assert_eq!(job_row(&w, &job).stopped_by_routine.as_ref(), Some(&poster), "the premise: a routine's stop was asked");
        let ended = hub_says(&mut w, &job, state, exit_code, EventKind::JobEnded);
        let row = job_row(&w, &job);
        assert_eq!((row.stopped_by, row.stopped_by_routine), (None, None), "{state:?}: cleared");
        sets_off(&mut w, EventKind::JobEnded, ended, "a job that ended before a routine's stop reached it");
    }
}
