//! A routine's run never taints a project's own Hive check-in.
//!
//! The project's check-in (its hidden worker whose scope is the whole
//! project) carries the project's unrelated work: its schedule's digest,
//! what is ready, a merge's drain, stalled claims. A turn of it that took a
//! routine's message is that routine's run (invariant 9), and so is every
//! thread it starts (`Thread::from_routine_turn`), which then may only push
//! `wip/` branches. So a routine's word never joins nor opens the
//! project's check-in:
//!
//! 1. A routine's event that finds no room for an item's own worker
//!    (`scoped_dispatch`) marks the project for a check-in of the hub's own
//!    instead of falling back to the project's check-in; that check-in, and
//!    every thread its turn starts, is no routine's. Only where the routine
//!    may delegate, as in 6: for one in test (or turned off from there),
//!    only proposed or gone the project is never marked. The item's own
//!    marked worker opens past the Hive's room
//!    (`ROUTINE_SCOPED_OVERFLOW`), and past that the project's check-in
//!    hears it in a turn of that run's apart.
//! 2. A routine's line told into a waiting check-in waits in a message of
//!    its own, with its own standing line, never joined into the clean one
//!    (nor a clean line into it): each turn runs as what it carries.
//! 3. A routine's word on an item (`tell_hive`, a message to an archived
//!    item worker) keeps the item's scope with no room for one more worker.
//! 4. A routine's close burst (`micro_dispatch`) marks the project and
//!    opens no micro check-in of the routine's.
//! 5. Invariant 9 still holds where it should: a routine's direct message
//!    makes the turn it starts, and what that turn starts, the routine's;
//!    and with room, a routine's event still opens an item's own worker
//!    marked as the routine's.
//! 6. An item a routine's run hands back to Hive or lets go of (or whose
//!    hand-on the loop guard stops) opens no item worker of that run's,
//!    which would hide it from the project's check-in: the project is
//!    marked, and the check-in that follows, no routine's, places it. Only
//!    for a live routine or one turned off since a run of its own: one in
//!    test (or turned off from there), only proposed or gone keeps its
//!    run's marked item worker. So does an item that check-in would not
//!    take: its project paused, or the role it is held for full.
//! 7. An item held for its project's own Hive and let go of wakes Hive
//!    whatever room Hive has.
//! 8. A worker started with its item (`thread.create` with `claim_item`)
//!    makes the item its starter's doing: a clean start of an item a run
//!    filed ends that run's mark on it, so a later lapse or failure is told
//!    as nobody's run's; a run's start marks it.
//!
//! Run with `cargo test -p pill-record --test check_in_sight routine_check_in_isolation::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::{RecordStore, SqliteStore, CHECK_IN_IDLE_GRACE, DISPATCH_LINE, REACT_LINE, ROUTINE_REACT_LINE, ROUTINE_SCOPED_OVERFLOW, SCOPED_FANOUT, TOLD};

// ------------------------------------------------------------- reading

fn thread_row(w: &World, id: &ThreadId) -> Thread {
    w.store.find::<Thread>(id.as_str()).unwrap().unwrap()
}

fn project_row(w: &World, id: &ProjectId) -> Project {
    w.store.find::<Project>(id.as_str()).unwrap().unwrap()
}

/// The project's live hidden workers, oldest first.
fn workers(w: &World, project: &ProjectId) -> Vec<Thread> {
    let mut all: Vec<Thread> = w
        .store
        .all::<Thread>()
        .unwrap()
        .into_iter()
        .filter(|t| t.project.as_ref() == Some(project) && t.origin.is_hidden_hub() && t.state != ThreadState::Archived)
        .collect();
    all.sort_by_key(|t| t.created_rev);
    all
}

/// The hub's told messages waiting in a thread's queue, in order.
fn told(thread: &Thread) -> Vec<&QueuedMessage> {
    thread.queued.iter().filter(|m| m.id.starts_with(TOLD) && matches!(m.by, Actor::Hub)).collect()
}

fn lines_of(message: &QueuedMessage) -> Vec<&str> {
    message.text.lines().filter_map(|l| l.strip_prefix("- ")).collect()
}

/// No message waiting in any of the project's hidden workers of the
/// project's own scope is a routine's run's.
fn check_in_clean(w: &World, project: &ProjectId, what: &str) {
    for worker in workers(w, project) {
        if matches!(worker.origin.hub_scope(), Some(ReactionScope::Project { .. }) | None) {
            for m in &worker.queued {
                assert!(m.from_routine.is_none(), "{what}: the project's check-in {} carries a routine's message: {:?}", worker.id, worker.queued);
            }
            assert!(worker.turn_routine.is_none(), "{what}: the project's check-in {} runs a routine's turn", worker.id);
        }
    }
}

fn item_scope(item: &ItemId) -> ReactionScope {
    ReactionScope::Item { item: item.clone() }
}

/// The live hidden worker for one item, if any.
fn item_worker(w: &World, project: &ProjectId, item: &ItemId) -> Option<Thread> {
    workers(w, project).into_iter().find(|t| t.origin.hub_scope() == Some(&item_scope(item)))
}

// ------------------------------------------------------------- doing

fn wants(thread: &ThreadId) -> Command {
    Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })
}

/// Starts a thread's turn on the message at the head of its queue alone,
/// its node handed that one: the turn as it stands.
fn start(w: &mut World, thread: &ThreadId) -> Thread {
    let started = w.hub(wants(thread)).unwrap();
    assert_eq!(started.output, Output::Started, "{thread}: {:?}", started.output);
    if let Some(took) = thread_row(w, thread).may_take().map(str::to_owned) {
        w.hub(Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: took })).unwrap();
    }
    thread_row(w, thread)
}

/// Starts a thread's turn and hands it everything waiting.
fn run_all(w: &mut World, thread: &ThreadId) {
    let started = w.hub(wants(thread)).unwrap();
    assert_eq!(started.output, Output::Started, "{thread}: {:?}", started.output);
    for message in thread_row(w, thread).queued {
        w.hub(Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: message.id })).unwrap();
    }
}

fn end(w: &mut World, thread: &ThreadId) -> Applied {
    let turn = thread_row(w, thread).turn;
    w.hub(Command::HubTurnEnd(TurnEnd { thread: thread.clone(), turn, how: HowEnded::Completed, reason: None })).unwrap()
}

fn held_for(outcome: &OutcomeId, title: &str, role: &RoleId) -> ItemFile {
    let mut file = item_under(outcome, title);
    file.holder = Some(Holder::Agent { role: Some(role.clone()) });
    // Hive places it: these are tests of Hive's dispatch.
    file.auto_dispatch = Some(false);
    file
}

/// An item nobody holds, for Hive to place.
fn for_nobody(outcome: &OutcomeId, title: &str) -> ItemFile {
    let mut file = item_under(outcome, title);
    file.auto_dispatch = Some(false);
    file
}

fn filed(applied: &Applied) -> ItemId {
    match &applied.output {
        Output::Filed { item, .. } => item.clone(),
        other => panic!("filing gave {other:?}"),
    }
}

/// The member fills the Hive's room for workers side by side: one item
/// each, each its own worker, none of them taken up.
fn fill_the_room(w: &mut World, project: &ProjectId, outcome: &OutcomeId, workhorse: &RoleId) -> Vec<ItemId> {
    let items: Vec<ItemId> = (1..=SCOPED_FANOUT)
        .map(|n| filed(&w.ok(w.member(), Command::ItemFile(held_for(outcome, &format!("Busy {n}"), workhorse)))))
        .collect();
    for item in &items {
        assert!(item_worker(w, project, item).is_some(), "the premise: {item} has its own worker");
    }
    items
}

/// A routine of `project` that turns in a thread of its own, run once:
/// the routine and its thread.
fn routine_in(w: &mut World, project: &ProjectId, name: &str) -> (RoutineId, ThreadId) {
    let create = RoutineCreate {
        id: None,
        scope: Scope::Project { project: project.clone() },
        name: name.into(),
        note: String::new(),
        reads: None,
        when: RoutineWhen::Manual,
        does: RoutineDoes::Turn { text: "Sweep.".into(), thread: None, role: None, to: RoutineTarget::SameThread, model: None, harness: None, effort: None, speed: None },
        settings: RoutineSettings::default(),
        gate: None,
    };
    let routine: RoutineId = made(&w.ok(w.member(), Command::RoutineCreate(create)));
    w.ok(w.member(), Command::RoutineRunNow(OnRoutine { routine: routine.clone() }));
    let thread = w
        .store
        .all::<Thread>()
        .unwrap()
        .into_iter()
        .find(|t| matches!(&t.origin, ThreadOrigin::Routine { routine: r, .. } if r == &routine))
        .expect("its thread")
        .id;
    (routine, thread)
}

/// `worker` on the turn a routine's thread's question to it started: what
/// it does now is the routine's run's.
fn on_a_routines_turn(w: &mut World, routine_thread: &ThreadId, routine: &RoutineId, worker: &ThreadId) {
    let ask = ThreadAskPeer { thread: worker.clone(), text: "Can you take a look?".into(), blocking: false, wait: None };
    w.ok(World::agent(routine_thread), Command::ThreadAskPeer(ask));
    let row = start(w, worker);
    assert_eq!(row.turn_routine.as_ref(), Some(routine), "the premise: the turn the routine's question started is its run's");
}

/// A thread its parent starts, in the workhorse role.
fn spawns(w: &mut World, parent: &ThreadId, project: &ProjectId, workhorse: &RoleId, title: &str) -> Thread {
    let mut create = new_thread(Some(project), title);
    create.role = Some(workhorse.clone());
    let child: ThreadId = made(&w.ok(World::agent(parent), Command::ThreadCreate(create)));
    thread_row(w, &child)
}

fn question(thread: &ThreadId, title: &str) -> Command {
    let mut part = PartKind::Text.example();
    part["id"] = "p1".into();
    Command::AskRaise(AskRaise {
        deliverables: Vec::new(),
        retention_sources: Default::default(),
        id: None,
        item: None,
        thread: Some(thread.clone()),
        to: None,
        title: title.into(),
        attachments: Vec::new(),
        kept_media: Vec::new(),
        project: None,
        blocking: false,
        gate: None,
        gates: Vec::new(),
        parts: vec![serde_json::from_value(part).unwrap()],
        together: false,
        brief: pill_proto::Brief { context: "A thread asks so its work can go on: this ask is a test fixture.".into(), ..Default::default() },
        blocks: Vec::new(),
    })
}

fn close(item: &ItemId) -> Command {
    Command::ItemClose(ItemClose { retention_sources: Default::default(), item: item.clone(), proof: ProofOf::Manual { note: "done".into() }, version: None, epoch: None, result: None, tags: Vec::new() })
}

/// A project with an outcome, its workhorse and its Hive discussion.
struct Launch {
    project: ProjectId,
    outcome: OutcomeId,
    workhorse: RoleId,
}

fn launch(w: &mut World, name: &str) -> Launch {
    let project = w.project(name);
    let outcome = w.outcome(&project, "The release");
    let workhorse = w.project_role(&project, ProjectRole::Workhorse);
    w.hive(&project);
    Launch { project, outcome, workhorse }
}

// ------------------------------------------------- 1. the live incident

/// Another project's routine files an item into a project whose Hive has
/// no room for one more worker side by side: the item never goes to the
/// project's check-in as the routine's. The project is marked, the hub's
/// own check-in opens for it, its turn is no routine's, and a coordinator
/// it starts is no routine's either (it may push anywhere).
#[test]
fn another_projects_routine_filing_with_no_room_leaves_the_check_in_clean() {
    let mut w = World::new();
    let pill = launch(&mut w, "Pill");
    let other = launch(&mut w, "Other");
    fill_the_room(&mut w, &pill.project, &pill.outcome, &pill.workhorse);
    assert!(project_row(&w, &pill.project).check_in.is_none(), "the premise: no check-in yet");
    let (_, sweeper) = routine_in(&mut w, &other.project, "Nightly sweep");

    let applied = w.ok(World::agent(&sweeper), Command::ItemFile(for_nobody(&pill.outcome, "A bug the sweep found")));
    let bug = filed(&applied);
    assert_eq!(w.item(&bug).project.as_ref(), Some(&pill.project), "the premise: filed into the other project");
    assert!(events_of(&applied.events, EventKind::ThreadCreated).is_empty(), "no worker opens for it: {:?}", applied.events);
    assert!(events_of(&applied.events, EventKind::HiveTold).is_empty(), "no Hive thread is told it as the routine's: {:?}", applied.events);
    let row = project_row(&w, &pill.project);
    assert!(row.check_in.is_none(), "the project's check-in is not opened for the routine");
    assert!(row.dispatch_pending, "the project is marked: a check-in of the hub's own follows");
    check_in_clean(&w, &pill.project, "after the routine filed");

    // The hub's sweep opens the project's check-in, no routine's.
    w.pass(10 * MINUTE);
    w.tick();
    let check_in = project_row(&w, &pill.project).check_in.expect("the hub opened the project's check-in");
    let row = thread_row(&w, &check_in);
    assert_eq!(row.origin.hub_scope(), Some(&ReactionScope::Project { project: pill.project.clone() }));
    assert!(!told(&row).is_empty(), "it was told something: {:?}", row.queued);
    check_in_clean(&w, &pill.project, "the hub's check-in");
    assert!(!project_row(&w, &pill.project).dispatch_pending, "the mark is taken up");

    // Its turn is no routine's, nor is what it starts.
    let running = start(&mut w, &check_in);
    assert!(running.turn_routine.is_none(), "the check-in's turn is no routine's run: {running:?}");
    let coordinator = spawns(&mut w, &check_in, &pill.project, &pill.workhorse, "Coordinator");
    assert!(coordinator.from_routine_turn.is_none(), "a coordinator the check-in starts is no routine's: {coordinator:?}");
    assert!(coordinator.turn_routine.is_none(), "{coordinator:?}");
}

// --------------------------------- 2. a waiting check-in keeps its own mark

/// A routine's run raises a question for Hive while the project's check-in
/// waits, told by the schedule: the question waits in a message of its own,
/// marked the routine's and told what to do with it, behind the clean one,
/// which stays clean. A clean question still joins the clean one. Each
/// turn runs as what it took: the first no routine's, the second the
/// routine's (invariant 9), and what each starts is so too.
#[test]
fn a_routines_line_never_taints_a_waiting_check_in() {
    let mut w = World::new();
    let pill = launch(&mut w, "Pill");
    let (routine, sweeper) = routine_in(&mut w, &pill.project, "Nightly sweep");
    let marked = w.thread_in(&pill.project, &pill.workhorse, "Marked worker");
    let plain = w.thread_in(&pill.project, &pill.workhorse, "Plain worker");
    w.file(w.member(), held_for(&pill.outcome, "Draft the notes", &pill.workhorse));
    w.pass(10 * MINUTE);
    w.tick();
    let check_in = project_row(&w, &pill.project).check_in.expect("the schedule opened a check-in");
    let row = thread_row(&w, &check_in);
    assert_eq!(told(&row).len(), 1, "the premise: one told message waits: {:?}", row.queued);
    assert!(told(&row)[0].from_routine.is_none(), "the premise: it is clean");
    check_in_clean(&w, &pill.project, "the schedule's");

    // A routine's run raises a question for Hive.
    on_a_routines_turn(&mut w, &sweeper, &routine, &marked);
    let ask = w.ok(World::agent(&marked), question(&marked, "Which vendor?"));
    let ask = match &ask.output {
        Output::Raised { ask } => (**ask).clone(),
        other => panic!("raising gave {other:?}"),
    };
    assert_eq!(ask.for_hive.as_ref(), Some(&check_in), "the premise: the project's check-in hears it");
    let row = thread_row(&w, &check_in);
    let waiting = told(&row);
    assert_eq!(waiting.len(), 2, "the routine's question waits apart: {:?}", row.queued);
    assert!(waiting[0].from_routine.is_none(), "the clean message stays clean: {:?}", waiting[0]);
    assert!(!waiting[0].text.contains("Marked worker"), "nothing of the routine's joins the clean one: {}", waiting[0].text);
    assert_eq!(waiting[1].from_routine.as_ref(), Some(&routine), "the routine's question is its run's");
    assert!(waiting[1].text.contains("Marked worker"), "{}", waiting[1].text);
    assert!(lines_of(waiting[1]).contains(&ROUTINE_REACT_LINE), "it says what to do with itself, as a routine's turn: {}", waiting[1].text);
    assert!(!lines_of(waiting[1]).contains(&REACT_LINE) && !lines_of(waiting[1]).contains(&DISPATCH_LINE), "never told to place the project's work: {}", waiting[1].text);

    // A clean question joins the clean message, and is no routine's.
    w.ok(World::agent(&plain), question(&plain, "Matte or gloss?"));
    let row = thread_row(&w, &check_in);
    let waiting = told(&row);
    assert_eq!(waiting.len(), 2, "{:?}", row.queued);
    assert!(waiting[0].from_routine.is_none(), "{:?}", waiting[0]);
    assert!(waiting[0].text.contains("Plain worker"), "the clean question joins the clean message: {}", waiting[0].text);
    assert!(!waiting[1].text.contains("Plain worker"), "never the routine's: {}", waiting[1].text);
    assert!(!lines_of(waiting[0]).contains(&REACT_LINE) || waiting[0].text.matches(REACT_LINE).count() == 1, "said once at most: {}", waiting[0].text);

    // The first turn is no routine's, nor what it starts.
    let first = start(&mut w, &check_in);
    assert!(first.turn_routine.is_none(), "the clean turn is no routine's run: {first:?}");
    let coordinator = spawns(&mut w, &check_in, &pill.project, &pill.workhorse, "Coordinator");
    assert!(coordinator.from_routine_turn.is_none(), "{coordinator:?}");
    end(&mut w, &check_in);

    // The second is the routine's, and so is what it starts.
    let second = start(&mut w, &check_in);
    assert_eq!(second.turn_routine.as_ref(), Some(&routine), "the routine's turn stays its run's: {second:?}");
    let helper = spawns(&mut w, &check_in, &pill.project, &pill.workhorse, "Helper");
    assert_eq!(helper.from_routine_turn.as_ref(), Some(&routine), "invariant 9: what a routine's turn starts is its run's");
}

// ------------------------------------------ 3. an item's word keeps its scope

/// With no room for one more worker side by side, a routine's run saying
/// an item is stuck, or writing to that item's archived worker, keeps the
/// item's scope: a worker of the item's own opens, marked the routine's,
/// and the project's check-in (clean, waiting) is never told it.
#[test]
fn a_routines_word_on_an_item_keeps_its_scope_with_no_room() {
    let mut w = World::new();
    let pill = launch(&mut w, "Pill");
    let (routine, sweeper) = routine_in(&mut w, &pill.project, "Nightly sweep");
    let marked = w.thread_in(&pill.project, &pill.workhorse, "Marked worker");

    // An item's worker, done and archived.
    let (old, _) = w.file(w.member(), held_for(&pill.outcome, "The old one", &pill.workhorse));
    let archived = item_worker(&w, &pill.project, &old).expect("its own worker").id;
    run_all(&mut w, &archived);
    end(&mut w, &archived);
    assert_eq!(thread_row(&w, &archived).state, ThreadState::Archived, "the premise: archived");

    // The room filled; one more item goes to the project's check-in.
    fill_the_room(&mut w, &pill.project, &pill.outcome, &pill.workhorse);
    let (stuck, _) = w.file(w.member(), held_for(&pill.outcome, "The stuck one", &pill.workhorse));
    let check_in = project_row(&w, &pill.project).check_in.expect("the premise: no room, the project's check-in took it");
    assert!(item_worker(&w, &pill.project, &stuck).is_none(), "the premise: no worker of its own");
    check_in_clean(&w, &pill.project, "the member's");

    // A routine's run says it is stuck.
    w.claim(&marked, &stuck, HOUR).unwrap();
    on_a_routines_turn(&mut w, &sweeper, &routine, &marked);
    let said = w.ok(World::agent(&marked), Command::ItemStuck(ItemStuck { retention_sources: Default::default(), item: stuck.clone(), reason: "The vendor is silent".into(), epoch: None }));
    let worker = item_worker(&w, &pill.project, &stuck).expect("the item's own worker opened");
    assert!(events_of(&said.events, EventKind::HiveTold).iter().any(|e| e.detail["thread"] == serde_json::json!(worker.id.to_string())), "{:?}", said.events);
    let waiting = told(&worker);
    assert!(!waiting.is_empty() && waiting.iter().all(|m| m.from_routine.as_ref() == Some(&routine)), "the item's worker carries the routine's mark: {:?}", worker.queued);
    assert!(waiting.iter().any(|m| m.text.contains("Stuck: The stuck one")), "{:?}", worker.queued);
    assert_eq!(project_row(&w, &pill.project).check_in, Some(check_in.clone()), "the project's check-in is still its own");
    assert!(!told(&thread_row(&w, &check_in)).iter().any(|m| m.text.contains("Stuck: The stuck one")), "never told to the project's check-in");
    check_in_clean(&w, &pill.project, "after the routine's stuck");

    // A routine's message to the old item's archived worker keeps that
    // item's scope too.
    w.ok(World::agent(&sweeper), Command::ThreadSend(ThreadText { thread: archived.clone(), text: "One more thing on the old one".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    let fresh = item_worker(&w, &pill.project, &old).expect("a worker of the old item's own opened for it");
    assert_ne!(fresh.id, archived);
    assert!(fresh.queued.iter().any(|m| m.text.contains("One more thing on the old one") && m.from_routine.as_ref() == Some(&routine)), "{:?}", fresh.queued);
    assert!(!thread_row(&w, &check_in).queued.iter().any(|m| m.text.contains("One more thing")), "never the project's check-in");
    check_in_clean(&w, &pill.project, "after the routine's message");
}

// ------------------------------------------------ 4. a routine's close burst

/// A routine's run closing a burst of items opens no micro check-in of its
/// own: the project is marked, and the check-in the hub opens later is no
/// routine's.
#[test]
fn a_routines_close_burst_defers_to_the_hubs_own_check_in() {
    let mut w = World::new();
    let pill = launch(&mut w, "Pill");
    let (routine, sweeper) = routine_in(&mut w, &pill.project, "Nightly sweep");
    let marked = w.thread_in(&pill.project, &pill.workhorse, "Marked worker");
    let closing: Vec<ItemId> = (0..3).map(|n| w.file(w.member(), held_for(&pill.outcome, &format!("Step {n}"), &pill.workhorse)).0).collect();
    let mut after = held_for(&pill.outcome, "Launch the site", &pill.workhorse);
    after.waits_on = vec![waits_on_item(&closing[2])];
    w.file(w.member(), after);
    for item in &closing {
        w.claim(&marked, item, 2 * HOUR).unwrap();
    }
    w.pass(HOUR);
    on_a_routines_turn(&mut w, &sweeper, &routine, &marked);
    let before = project_row(&w, &pill.project).check_in;

    for (n, item) in closing.iter().enumerate() {
        let closed = w.ok(World::agent(&marked), close(item));
        assert!(events_of(&closed.events, EventKind::ProjectMicroCheckIn).is_empty(), "close {n}: no micro check-in of the routine's: {:?}", closed.events);
        w.pass(MINUTE);
    }
    let row = project_row(&w, &pill.project);
    assert_eq!(row.check_in, before, "no check-in opened for the routine's burst");
    assert!(row.dispatch_pending, "the project is marked for the hub's own check-in");
    check_in_clean(&w, &pill.project, "after the routine's burst");

    w.pass(10 * MINUTE);
    w.tick();
    let check_in = project_row(&w, &pill.project).check_in.expect("the hub opened the project's check-in");
    assert_ne!(Some(check_in.clone()), before);
    check_in_clean(&w, &pill.project, "the hub's check-in");
    let running = start(&mut w, &check_in);
    assert!(running.turn_routine.is_none(), "{running:?}");
}

// ---------------------------------------------------- 5. invariant 9 stands

/// A routine's direct message makes the turn it starts the routine's run,
/// and what that turn starts is the run's too (its pushes stay `wip/`).
#[test]
fn a_routines_direct_message_still_marks_its_turn_and_what_it_starts() {
    let mut w = World::new();
    let pill = launch(&mut w, "Pill");
    let (routine, sweeper) = routine_in(&mut w, &pill.project, "Nightly sweep");
    let worker = w.thread_in(&pill.project, &pill.workhorse, "Worker");
    w.ok(World::agent(&sweeper), Command::ThreadSend(ThreadText { thread: worker.clone(), text: "Merge it".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    let row = thread_row(&w, &worker);
    assert!(row.queued.iter().any(|m| m.from_routine.as_ref() == Some(&routine)), "{:?}", row.queued);
    let running = start(&mut w, &worker);
    assert_eq!(running.turn_routine.as_ref(), Some(&routine));
    let helper = spawns(&mut w, &worker, &pill.project, &pill.workhorse, "Helper");
    assert_eq!(helper.from_routine_turn.as_ref(), Some(&routine), "what a routine's turn starts is its run's");
}

/// With room, a routine's run filing an item still opens the item's own
/// worker, marked the routine's; the project's check-in is left alone and
/// the project is not marked.
#[test]
fn with_room_a_routines_filing_still_opens_a_marked_item_worker() {
    let mut w = World::new();
    let pill = launch(&mut w, "Pill");
    let (routine, sweeper) = routine_in(&mut w, &pill.project, "Nightly sweep");
    let marked = w.thread_in(&pill.project, &pill.workhorse, "Marked worker");
    on_a_routines_turn(&mut w, &sweeper, &routine, &marked);
    let applied = w.ok(World::agent(&marked), Command::ItemFile(for_nobody(&pill.outcome, "A bug the sweep found")));
    let bug = filed(&applied);
    let worker = item_worker(&w, &pill.project, &bug).expect("the item's own worker");
    let waiting = told(&worker);
    assert!(!waiting.is_empty() && waiting.iter().all(|m| m.from_routine.as_ref() == Some(&routine)), "{:?}", worker.queued);
    let row = project_row(&w, &pill.project);
    assert!(row.check_in.is_none(), "the project's check-in is left alone");
    assert!(!row.dispatch_pending, "nothing waits for it");
    let running = start(&mut w, &worker.id);
    assert_eq!(running.turn_routine.as_ref(), Some(&routine), "invariant 9: the item worker's turn is the routine's run");
}

// ------------------------------------------------------- Step 4 helpers

/// What the hub's answer to an ask says: the member's words.
fn answer(ask: &AskId, words: &str) -> Command {
    Command::AskAnswer(AskAnswer {
        retention_sources: Default::default(),
        note_files: Vec::new(),
        note_stored: Vec::new(),
        note_refs: Vec::new(),
        kept_files: Vec::new(),
        ask: ask.clone(),
        part: "p1".into(),
        value: AnswerValue::Text { text: words.into() },
        through: "the thread".into(),
        note: String::new(),
        expect_rev: None,
    })
}

fn raised(applied: &Applied) -> Ask {
    match &applied.output {
        Output::Raised { ask } => (**ask).clone(),
        other => panic!("raising gave {other:?}"),
    }
}

/// A thread's turn on the message at the head of its queue fails, and the
/// runner puts that message back at the head, as it does.
fn fails_and_is_put_back(w: &mut World, thread: &ThreadId) -> Thread {
    let took = thread_row(w, thread).queued.first().expect("something to take").text.clone();
    start(w, thread);
    let turn = thread_row(w, thread).turn;
    w.hub(Command::HubTurnEnd(TurnEnd { thread: thread.clone(), turn, how: HowEnded::Failed, reason: Some("the provider is down".into()) })).unwrap();
    w.hub(Command::HubSteerFolded(SteerFolded { front: true, failed: true, ..SteerFolded::plain(thread.clone(), took, Actor::Hub, Vec::new(), None) })).unwrap();
    let row = thread_row(w, thread);
    assert_eq!(row.last_turn.as_ref().map(|t| t.how), Some(HowEnded::Failed), "the premise: its turn failed");
    row
}

/// The project's check-in now.
fn check_in_of(w: &World, project: &ProjectId) -> ThreadId {
    project_row(w, project).check_in.expect("the project has a check-in")
}

/// The told message marked `mark` in a thread's queue: there is one.
fn marked<'a>(thread: &'a Thread, mark: Option<&RoutineId>) -> &'a QueuedMessage {
    let found: Vec<&QueuedMessage> = told(thread).into_iter().filter(|m| m.from_routine.as_ref() == mark).collect();
    assert_eq!(found.len(), 1, "one told message marked {mark:?}: {:?}", thread.queued);
    found[0]
}

/// A routine's turn told on the project's check-in: its own standing
/// line, never one that places the project's work.
fn a_routines_turn_line(message: &QueuedMessage) {
    let lines = lines_of(message);
    assert!(lines.contains(&ROUTINE_REACT_LINE), "{}", message.text);
    assert!(!lines.contains(&REACT_LINE) && !lines.contains(&DISPATCH_LINE), "{}", message.text);
}

/// The turns a thread runs next, one message each: whose run each is.
fn next_turns(w: &mut World, thread: &ThreadId, turns: usize) -> Vec<Option<RoutineId>> {
    let mut whose = Vec::new();
    for n in 0..turns {
        let row = start(w, thread);
        whose.push(row.turn_routine.clone());
        if n + 1 < turns {
            end(w, thread);
        }
    }
    whose
}

fn no_heartbeat(w: &mut World, project: &ProjectId) {
    w.ok(w.member(), Command::ProjectSetHiveHeartbeat(ProjectSetHiveHeartbeat { project: project.clone(), minutes: Some(0), skip_when_inactive: None }));
}

// ------------------------------------- P1-1: what a retired worker carried

/// (a) The project's check-in failed holding clean work; a routine's run's
/// question opens the next one and retires it. What it carried waits in a
/// message of no routine's, with its own standing line, apart from the
/// routine's, and ahead of it, as it was told first: the carried turn runs as
/// none, the routine's as its run.
#[test]
fn a_routines_opener_never_takes_a_failed_check_ins_clean_work() {
    let mut w = World::new();
    let pill = launch(&mut w, "Pill");
    let (routine, sweeper) = routine_in(&mut w, &pill.project, "Nightly sweep");
    let marked_worker = w.thread_in(&pill.project, &pill.workhorse, "Marked worker");
    let plain = w.thread_in(&pill.project, &pill.workhorse, "Plain worker");
    w.file(w.member(), held_for(&pill.outcome, "Draft the notes", &pill.workhorse));
    w.pass(10 * MINUTE);
    w.tick();
    let failed = check_in_of(&w, &pill.project);
    // Clean work of its own, past its standing lines: a clean question.
    w.ok(World::agent(&plain), question(&plain, "Matte or gloss?"));
    let row = fails_and_is_put_back(&mut w, &failed);
    assert!(row.queued.iter().all(|m| m.from_routine.is_none()), "the premise: what failed is clean: {:?}", row.queued);
    assert!(row.queued.iter().any(|m| m.text.contains("Plain worker")), "the premise: {:?}", row.queued);

    on_a_routines_turn(&mut w, &sweeper, &routine, &marked_worker);
    w.ok(World::agent(&marked_worker), question(&marked_worker, "Which vendor?"));
    let fresh = check_in_of(&w, &pill.project);
    assert_ne!(fresh, failed, "a fresh check-in opened");
    let row = thread_row(&w, &fresh);
    let theirs = marked(&row, Some(&routine));
    assert!(theirs.text.contains("Marked worker") && !theirs.text.contains(failed.as_str()), "the routine's holds its own alone: {}", theirs.text);
    a_routines_turn_line(theirs);
    let carried = marked(&row, None);
    assert!(carried.text.contains(failed.as_str()) && carried.text.contains("Plain worker"), "what the failed one was told is carried as no routine's: {}", carried.text);
    assert!(lines_of(carried).contains(&REACT_LINE), "with its own standing line: {}", carried.text);
    assert_eq!(next_turns(&mut w, &fresh, 2), vec![None, Some(routine.clone())], "each turn runs as what it carries, the older first");
}

/// (b) A routine's turn of the project's check-in failed; a clean opener
/// retires it. What it carried stays the routine's run's, in a message of
/// its own told as a routine's turn, ahead of the opener's: never run as no
/// routine's.
#[test]
fn a_clean_opener_keeps_a_failed_routine_turns_mark() {
    let mut w = World::new();
    let pill = launch(&mut w, "Pill");
    let (routine, sweeper) = routine_in(&mut w, &pill.project, "Nightly sweep");
    let marked_worker = w.thread_in(&pill.project, &pill.workhorse, "Marked worker");
    let plain = w.thread_in(&pill.project, &pill.workhorse, "Plain worker");
    on_a_routines_turn(&mut w, &sweeper, &routine, &marked_worker);
    w.ok(World::agent(&marked_worker), question(&marked_worker, "Which vendor?"));
    let failed = check_in_of(&w, &pill.project);
    let row = fails_and_is_put_back(&mut w, &failed);
    assert!(row.queued.iter().any(|m| m.from_routine.as_ref() == Some(&routine)), "the premise: what failed is the routine's: {:?}", row.queued);

    w.ok(World::agent(&plain), question(&plain, "Matte or gloss?"));
    let fresh = check_in_of(&w, &pill.project);
    assert_ne!(fresh, failed);
    let row = thread_row(&w, &fresh);
    let clean = marked(&row, None);
    assert!(clean.text.contains("Plain worker") && !clean.text.contains(failed.as_str()), "{}", clean.text);
    let carried = marked(&row, Some(&routine));
    assert!(carried.text.contains(failed.as_str()), "what the failed routine's turn held is carried as its run's: {}", carried.text);
    a_routines_turn_line(carried);
    assert_eq!(next_turns(&mut w, &fresh, 2), vec![Some(routine.clone()), None], "the older first");
}

/// (c) An idle check-in whose routine's turn failed is archived by the
/// sweep: what it was told goes on as that routine's run, never into a
/// turn of no routine's.
#[test]
fn the_idle_sweep_carries_a_routines_lines_as_its_run() {
    let mut w = World::with(SqliteStore::in_memory().expect("an in-memory store opens").with_check_in_sweep_ms(0));
    let pill = launch(&mut w, "Pill");
    let hive = w.hive(&pill.project);
    no_heartbeat(&mut w, &pill.project);
    let (routine, sweeper) = routine_in(&mut w, &pill.project, "Nightly sweep");
    let marked_worker = w.thread_in(&pill.project, &pill.workhorse, "Marked worker");
    on_a_routines_turn(&mut w, &sweeper, &routine, &marked_worker);
    let ask = raised(&w.ok(World::agent(&marked_worker), question(&marked_worker, "Which vendor?")));
    let idle = check_in_of(&w, &pill.project);
    let row = fails_and_is_put_back(&mut w, &idle);
    assert!(row.queued.iter().any(|m| m.from_routine.as_ref() == Some(&routine)), "the premise: {:?}", row.queued);
    // Another Hive thread answers its ask: nothing holds it now.
    w.ok(World::agent(&hive), answer(&ask.id, "Acme"));

    w.pass(CHECK_IN_IDLE_GRACE + MINUTE);
    w.tick();
    assert_eq!(thread_row(&w, &idle).state, ThreadState::Archived, "the sweep archived it");
    let fresh = workers(&w, &pill.project)
        .into_iter()
        .find(|t| t.id != idle && matches!(t.origin.hub_scope(), Some(ReactionScope::Project { .. }) | None))
        .expect("what it was told went on to a fresh check-in");
    let waiting = told(&fresh);
    assert!(!waiting.is_empty() && waiting.iter().all(|m| m.from_routine.as_ref() == Some(&routine)), "carried as the routine's run: {:?}", fresh.queued);
    assert!(waiting.iter().any(|m| m.text.contains(idle.as_str())), "{:?}", fresh.queued);
    a_routines_turn_line(waiting[0]);
}

// ------------------------- P2-1: a clean dispatch never waits bare or marked

/// The project's check-in waits with a routine's message alone; a clean
/// event that would coalesce into it marks the project instead: no bare
/// message of no routine's waits in it, and the hub's own check-in follows.
#[test]
fn a_clean_dispatch_never_joins_a_routines_only_check_in() {
    let mut w = World::new();
    let pill = launch(&mut w, "Pill");
    let (routine, sweeper) = routine_in(&mut w, &pill.project, "Nightly sweep");
    let marked_worker = w.thread_in(&pill.project, &pill.workhorse, "Marked worker");
    fill_the_room(&mut w, &pill.project, &pill.outcome, &pill.workhorse);
    on_a_routines_turn(&mut w, &sweeper, &routine, &marked_worker);
    w.ok(World::agent(&marked_worker), question(&marked_worker, "Which vendor?"));
    let check_in = check_in_of(&w, &pill.project);
    assert!(told(&thread_row(&w, &check_in)).iter().all(|m| m.from_routine.as_ref() == Some(&routine)), "the premise: the routine's alone");
    assert!(!project_row(&w, &pill.project).dispatch_pending, "the premise: nothing pending");

    let applied = w.ok(w.member(), Command::ItemFile(for_nobody(&pill.outcome, "A bug the member found")));
    filed(&applied);
    assert!(events_of(&applied.events, EventKind::ThreadCreated).is_empty(), "{:?}", applied.events);
    let row = thread_row(&w, &check_in);
    assert!(told(&row).iter().all(|m| m.from_routine.as_ref() == Some(&routine)), "no bare clean message waits in it: {:?}", row.queued);
    assert!(!row.queued.iter().any(|m| m.text.contains("A bug the member found")), "{:?}", row.queued);
    assert!(project_row(&w, &pill.project).dispatch_pending, "the project is marked for its own check-in");
}

// ----------------------------- P2-2: a routine's turn is told its own line

/// A routine's run's question opens the project's check-in: told to act on
/// what it names alone, never to place the project's ready work; a second
/// question of the same run joins it without another standing line.
#[test]
fn a_routines_check_in_turn_is_told_to_act_on_its_own_alone() {
    let mut w = World::new();
    let pill = launch(&mut w, "Pill");
    let (routine, sweeper) = routine_in(&mut w, &pill.project, "Nightly sweep");
    let marked_worker = w.thread_in(&pill.project, &pill.workhorse, "Marked worker");
    on_a_routines_turn(&mut w, &sweeper, &routine, &marked_worker);
    w.ok(World::agent(&marked_worker), question(&marked_worker, "Which vendor?"));
    w.ok(World::agent(&marked_worker), question(&marked_worker, "Which date?"));
    let check_in = check_in_of(&w, &pill.project);
    let row = thread_row(&w, &check_in);
    let theirs = marked(&row, Some(&routine));
    a_routines_turn_line(theirs);
    assert_eq!(theirs.text.matches(ROUTINE_REACT_LINE).count(), 1, "said once: {}", theirs.text);
}

// ------------------------- P2-3: a routine's overflow past the room is bounded

/// With the Hive's room full, a routine's run saying items are stuck opens
/// at most [`ROUTINE_SCOPED_OVERFLOW`] more workers of their own; past
/// that, the project's check-in hears the rest in a turn of the run's
/// apart, told its own standing line, never in the clean one.
#[test]
fn a_routines_overflow_past_the_room_is_bounded() {
    let mut w = World::new();
    let pill = launch(&mut w, "Pill");
    let (routine, sweeper) = routine_in(&mut w, &pill.project, "Nightly sweep");
    let marked_worker = w.thread_in(&pill.project, &pill.workhorse, "Marked worker");
    fill_the_room(&mut w, &pill.project, &pill.outcome, &pill.workhorse);
    let extra = ROUTINE_SCOPED_OVERFLOW as usize + 3;
    let stuck: Vec<ItemId> = (1..=extra).map(|n| w.file(w.member(), held_for(&pill.outcome, &format!("Stuck {n}"), &pill.workhorse)).0).collect();
    let check_in = check_in_of(&w, &pill.project);
    check_in_clean(&w, &pill.project, "the member's");
    for item in &stuck {
        assert!(item_worker(&w, &pill.project, item).is_none(), "the premise: no room for {item}");
        w.claim(&marked_worker, item, 2 * HOUR).unwrap();
    }
    on_a_routines_turn(&mut w, &sweeper, &routine, &marked_worker);
    for item in &stuck {
        w.ok(World::agent(&marked_worker), Command::ItemStuck(ItemStuck { retention_sources: Default::default(), item: item.clone(), reason: "The vendor is silent".into(), epoch: None }));
    }
    let own: Vec<&ItemId> = stuck.iter().filter(|item| item_worker(&w, &pill.project, item).is_some()).collect();
    assert_eq!(own.len(), ROUTINE_SCOPED_OVERFLOW as usize, "bounded: {own:?}");
    for item in &own {
        let worker = item_worker(&w, &pill.project, item).unwrap();
        assert!(told(&worker).iter().all(|m| m.from_routine.as_ref() == Some(&routine)), "{:?}", worker.queued);
    }
    assert_eq!(project_row(&w, &pill.project).check_in, Some(check_in.clone()), "the project's check-in is still its own");
    let row = thread_row(&w, &check_in);
    let clean = marked(&row, None);
    let theirs = marked(&row, Some(&routine));
    a_routines_turn_line(theirs);
    for n in ROUTINE_SCOPED_OVERFLOW as usize + 1..=extra {
        let said = format!("Stuck: Stuck {n}");
        assert!(theirs.text.contains(&said), "{said}: {}", theirs.text);
        assert!(!clean.text.contains(&said), "never the clean turn's: {}", clean.text);
    }
}

// ------------------------------------------------------------- M2: reach

/// (a) A routine's run archiving a helper frees a slot with ready work
/// (`slot_freed`): the project-wide wake it brings marks the project and
/// opens no check-in as the routine's.
#[test]
fn a_routines_freed_slot_marks_the_project_and_opens_no_check_in() {
    let mut w = World::new();
    let pill = launch(&mut w, "Pill");
    let hive = w.hive(&pill.project);
    let (routine, sweeper) = routine_in(&mut w, &pill.project, "Nightly sweep");
    let marked_worker = w.thread_in(&pill.project, &pill.workhorse, "Marked worker");
    w.file(World::agent(&hive), held_for(&pill.outcome, "Shoot the photos", &pill.workhorse));
    assert!(project_row(&w, &pill.project).check_in.is_none(), "the premise: Hive's own filing woke nobody");
    on_a_routines_turn(&mut w, &sweeper, &routine, &marked_worker);
    let helper = spawns(&mut w, &marked_worker, &pill.project, &pill.workhorse, "Helper");
    assert_eq!(helper.from_routine_turn.as_ref(), Some(&routine), "the premise");

    let archived = w.ok(World::agent(&marked_worker), Command::ThreadArchive(OnThread { thread: helper.id.clone() }));
    assert_eq!(thread_row(&w, &helper.id).state, ThreadState::Archived, "the premise: archived");
    assert!(events_of(&archived.events, EventKind::HiveTold).is_empty(), "no Hive thread told as the routine's: {:?}", archived.events);
    let row = project_row(&w, &pill.project);
    assert!(row.check_in.is_none(), "no check-in opened for the routine's run");
    assert!(row.dispatch_pending, "the project is marked for its own check-in");
    check_in_clean(&w, &pill.project, "after the routine's freed slot");
}

/// (b) An answer given on a routine's turn (the owner's assistant
/// answering for him) for an archived project check-in opens a fresh one
/// as that run's turn, told its own standing line, never to place work.
#[test]
fn a_routines_answer_for_an_archived_check_in_is_a_turn_of_its_own() {
    let mut w = World::new();
    let pill = launch(&mut w, "Pill");
    w.file(w.member(), held_for(&pill.outcome, "Draft the notes", &pill.workhorse));
    w.pass(10 * MINUTE);
    w.tick();
    no_heartbeat(&mut w, &pill.project);
    let asked_by = check_in_of(&w, &pill.project);
    start(&mut w, &asked_by);
    let ask = raised(&w.ok(World::agent(&asked_by), question(&asked_by, "Which venue?")));
    end(&mut w, &asked_by);
    w.ok(w.member(), Command::ThreadArchive(OnThread { thread: asked_by.clone() }));
    assert_eq!(thread_row(&w, &asked_by).state, ThreadState::Archived, "the premise");

    let mine = his_assistant(&mut w);
    let brief = brief_into(&mut w, &mine);
    on_the_briefs_turn(&mut w, &brief, &mine);
    w.ok(World::agent(&mine), answer(&ask.id, "The town hall"));
    let fresh = workers(&w, &pill.project)
        .into_iter()
        .find(|t| matches!(t.origin.hub_scope(), Some(ReactionScope::Project { .. }) | None) && told(t).iter().any(|m| m.text.contains("The town hall")))
        .expect("the answer went on to a fresh check-in");
    let theirs: Vec<&QueuedMessage> = told(&fresh).into_iter().filter(|m| m.text.contains("The town hall")).collect();
    assert_eq!(theirs.len(), 1, "{:?}", fresh.queued);
    assert_eq!(theirs[0].from_routine.as_ref(), Some(&brief), "the routine's run's: {:?}", theirs[0]);
    a_routines_turn_line(theirs[0]);
}

/// (c) Two routines' runs tell one waiting check-in: each waits in a
/// message of its own, beside the clean one, and each turn runs as its run.
#[test]
fn two_routines_tell_one_check_in_each_apart() {
    let mut w = World::new();
    let pill = launch(&mut w, "Pill");
    let (first, first_sweeper) = routine_in(&mut w, &pill.project, "First sweep");
    let (second, second_sweeper) = routine_in(&mut w, &pill.project, "Second sweep");
    let one = w.thread_in(&pill.project, &pill.workhorse, "Worker one");
    let two = w.thread_in(&pill.project, &pill.workhorse, "Worker two");
    w.file(w.member(), held_for(&pill.outcome, "Draft the notes", &pill.workhorse));
    w.pass(10 * MINUTE);
    w.tick();
    let check_in = check_in_of(&w, &pill.project);
    on_a_routines_turn(&mut w, &first_sweeper, &first, &one);
    on_a_routines_turn(&mut w, &second_sweeper, &second, &two);
    w.ok(World::agent(&one), question(&one, "Which vendor?"));
    w.ok(World::agent(&two), question(&two, "Which date?"));
    w.ok(World::agent(&one), question(&one, "Which colour?"));
    let row = thread_row(&w, &check_in);
    assert_eq!(told(&row).len(), 3, "{:?}", row.queued);
    let clean = marked(&row, None);
    let firsts = marked(&row, Some(&first));
    let seconds = marked(&row, Some(&second));
    assert!(!clean.text.contains("Worker one") && !clean.text.contains("Worker two"), "{}", clean.text);
    assert!(firsts.text.contains("Worker one") && !firsts.text.contains("Worker two"), "{}", firsts.text);
    assert!(seconds.text.contains("Worker two") && !seconds.text.contains("Worker one"), "{}", seconds.text);
    a_routines_turn_line(firsts);
    a_routines_turn_line(seconds);
    assert_eq!(next_turns(&mut w, &check_in, 3), vec![None, Some(first.clone()), Some(second.clone())]);
}

// ---------------------------------- the owner's assistant thread, for M2b

const SENDBLUE: &str = "dev.pill.sendblue";
const OWNER_PHONE: &str = "+1 555 0100";

/// The member's iMessage line, his assistant's.
fn imessage(w: &mut World) {
    let at = ChannelAddress { kind: "phone".into(), address: OWNER_PHONE.into() };
    w.hub(Command::HubPluginBuiltIn(PluginInstall {
        id: SENDBLUE.into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: format!("sha256:{}", SENDBLUE.len()),
        source: PluginSource::BuiltIn,
        package: format!("/hub/plugins/{SENDBLUE}"),
        permissions: PluginPermissions { network: vec!["api.imessage.example".into()], public_webhook: true, files: Vec::new() },
        offers: PluginOffers { audience: Audience::Contacts, addresses: vec!["phone".into(), "email".into()], voices: false, ..PluginOffers::default() },
    }))
    .unwrap();
    w.ok(
        w.member(),
        Command::ChannelAdd(ChannelAdd {
            name: "iMessage".into(),
            plugin: Some(SENDBLUE.into()),
            assistant: true,
            member_address: Some(at),
            secrets: vec![
                SecretName { name: "api_key_id".into(), secret_ref: "sendblue/key-id".into(), value: None },
                SecretName { name: "api_secret".into(), secret_ref: "sendblue/secret".into(), value: None },
            ],
            ..ChannelAdd::default()
        }),
    );
}

/// The member writes on his line: to his assistant thread.
fn he_writes(w: &mut World, text: &str) -> ThreadId {
    let at = ChannelAddress { kind: "phone".into(), address: OWNER_PHONE.into() };
    w.hub(Command::HubChannelReceived(ChannelReceived::text("iMessage", at, text, 1))).unwrap();
    w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.expect("his assistant")
}

/// A turn of `thread` that takes everything waiting for it.
fn takes_all(w: &mut World, thread: &ThreadId) -> Thread {
    w.hub(wants(thread)).unwrap();
    let row = thread_row(w, thread);
    assert_eq!(row.state, ThreadState::Running, "{thread} runs: {row:?}");
    for message in &row.queued {
        w.hub(Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: message.id.clone() })).unwrap();
    }
    row
}

/// His assistant thread, after a first turn of his own.
fn his_assistant(w: &mut World) -> ThreadId {
    imessage(w);
    let mine = he_writes(w, "hi");
    takes_all(w, &mine);
    w.hub(Command::HubTurnEnded(OnThread { thread: mine.clone() })).unwrap();
    mine
}

/// A routine of the workspace that turns in the owner's assistant thread.
fn brief_into(w: &mut World, assistant: &ThreadId) -> RoutineId {
    let create = RoutineCreate {
        id: None,
        scope: Scope::Workspace,
        name: "Morning brief".into(),
        note: String::new(),
        reads: None,
        when: RoutineWhen::Manual,
        does: RoutineDoes::Turn { text: "Look over what came in overnight".into(), thread: None, role: None, to: RoutineTarget::Thread { thread: assistant.clone() }, model: None, harness: None, effort: None, speed: None },
        settings: RoutineSettings::default(),
        gate: None,
    };
    made(&w.ok(w.member(), Command::RoutineCreate(create)))
}

/// The owner's assistant thread, on a turn the brief's run started.
fn on_the_briefs_turn(w: &mut World, brief: &RoutineId, assistant: &ThreadId) {
    w.pass(61_000);
    w.ok(w.member(), Command::RoutineRunNow(OnRoutine { routine: brief.clone() }));
    assert_eq!(takes_all(w, assistant).turn_routine.as_ref(), Some(brief), "the premise: the routine's turn of his assistant thread");
}

// ------------------- Review 2 residuals: a routine's check-in leaves ready work

/// A routine's run's question opens the project's check-in, which waits
/// with that run's message alone, so its turn leaves ready work alone
/// (`ROUTINE_REACT_LINE`): the premise of the P2-A tests below. The
/// routine and the check-in.
fn a_routines_only_check_in(w: &mut World, pill: &Launch) -> (RoutineId, ThreadId) {
    let (routine, sweeper) = routine_in(w, &pill.project, "Nightly sweep");
    let marked_worker = w.thread_in(&pill.project, &pill.workhorse, "Marked worker");
    on_a_routines_turn(w, &sweeper, &routine, &marked_worker);
    w.ok(World::agent(&marked_worker), question(&marked_worker, "Which vendor?"));
    let check_in = check_in_of(w, &pill.project);
    let row = thread_row(w, &check_in);
    assert!(row.state != ThreadState::Running, "the premise: not taken up yet");
    assert!(!told(&row).is_empty() && told(&row).iter().all(|m| m.from_routine.as_ref() == Some(&routine)), "the premise: the routine's alone: {:?}", row.queued);
    a_routines_turn_line(marked(&row, Some(&routine)));
    (routine, check_in)
}

/// P2-A: a clean worker frees a slot with an item ready that only Hive
/// places, while the project's check-in waits with a routine's message
/// alone. That check-in will not place it, so the freed slot marks the
/// project for a check-in of its own, rather than leave the item for the
/// next beat.
#[test]
fn a_freed_slot_marks_the_project_past_a_routines_only_check_in() {
    let mut w = World::new();
    let pill = launch(&mut w, "Pill");
    let hive = w.hive(&pill.project);
    no_heartbeat(&mut w, &pill.project);
    let plain = w.thread_in(&pill.project, &pill.workhorse, "Plain worker");
    w.file(World::agent(&hive), held_for(&pill.outcome, "Shoot the photos", &pill.workhorse));
    let (routine, check_in) = a_routines_only_check_in(&mut w, &pill);
    assert!(!project_row(&w, &pill.project).dispatch_pending, "the premise: nothing pending");

    w.ok(w.member(), Command::ThreadArchive(OnThread { thread: plain.clone() }));
    assert_eq!(thread_row(&w, &plain).state, ThreadState::Archived, "the premise: the slot is freed");
    assert!(project_row(&w, &pill.project).dispatch_pending, "the project is marked for a check-in that places the item");
    let row = thread_row(&w, &check_in);
    assert!(told(&row).iter().all(|m| m.from_routine.as_ref() == Some(&routine)), "nothing clean joins the routine's turn: {:?}", row.queued);
    assert!(!row.queued.iter().any(|m| m.text.contains("Room in")), "{:?}", row.queued);
}

/// P2-A, no routine in it: the project's check-in waits with only a
/// message an agent sent to an archived one, rerouted to it, and was told
/// nothing. Its turn is that message, so a freed slot marks the project
/// here too, and adds nothing to what waits.
#[test]
fn a_freed_slot_marks_the_project_past_a_rerouted_only_check_in() {
    let mut w = World::new();
    let pill = launch(&mut w, "Pill");
    let hive = w.hive(&pill.project);
    let plain = w.thread_in(&pill.project, &pill.workhorse, "Plain worker");
    let reporter = w.thread_in(&pill.project, &pill.workhorse, "Reporter");
    let photos = w.file(World::agent(&hive), held_for(&pill.outcome, "Shoot the photos", &pill.workhorse)).0;
    w.pass(10 * MINUTE);
    w.tick();
    no_heartbeat(&mut w, &pill.project);
    let prior = check_in_of(&w, &pill.project);
    run_all(&mut w, &prior);
    end(&mut w, &prior);
    assert_eq!(thread_row(&w, &prior).state, ThreadState::Archived, "the premise: its turn done, the last check-in is archived");

    let report = ThreadText { thread: prior.clone(), text: "Notes drafted.".into(), mentions: Vec::new(), execution_target: None, draft: None };
    let sent = w.ok(World::agent(&reporter), Command::ThreadSend(report));
    let queued = events_of(&sent.events, EventKind::ThreadMessageQueued);
    assert_eq!(queued.len(), 1, "{:?}", sent.events);
    assert_eq!(queued[0].detail["rerouted_from"], serde_json::json!(prior.to_string()), "the premise: rerouted");
    let fresh: ThreadId = queued[0].row.id.parse().unwrap();
    assert_ne!(fresh, prior);
    assert_eq!(check_in_of(&w, &pill.project), fresh, "the premise: the project's check-in now");
    let row = thread_row(&w, &fresh);
    assert!(row.state != ThreadState::Running, "the premise: not taken up yet");
    assert!(told(&row).is_empty(), "the premise: told nothing: {:?}", row.queued);
    assert_eq!(row.queued.len(), 1, "the premise: the rerouted message alone: {:?}", row.queued);
    let message = row.queued[0].id.clone();
    let item = w.item(&photos);
    assert!(item.state == ItemState::Open && item.claim.is_none(), "the premise: still to place: {item:?}");
    assert!(!project_row(&w, &pill.project).dispatch_pending, "the premise: nothing pending");

    w.ok(w.member(), Command::ThreadArchive(OnThread { thread: plain.clone() }));
    assert_eq!(thread_row(&w, &plain).state, ThreadState::Archived, "the premise: the slot is freed");
    assert!(project_row(&w, &pill.project).dispatch_pending, "the project is marked for a check-in that places the item");
    assert_eq!(check_in_of(&w, &pill.project), fresh, "no other check-in opens beside it");
    let row = thread_row(&w, &fresh);
    assert!(told(&row).is_empty(), "nothing told joins the rerouted message: {:?}", row.queued);
    assert_eq!(row.queued.iter().map(|m| &m.id).collect::<Vec<_>>(), vec![&message], "it waits alone still: {:?}", row.queued);
}

/// P2-A, a Hive turn's end: a clean Hive turn leaves an item it filed
/// unplaced while the project's check-in waits with a routine's message
/// alone. That check-in will not place it: the project is marked.
#[test]
fn a_hive_turns_unplaced_item_marks_the_project_past_a_routines_only_check_in() {
    let mut w = World::new();
    let pill = launch(&mut w, "Pill");
    let hive = w.hive(&pill.project);
    no_heartbeat(&mut w, &pill.project);
    let (routine, check_in) = a_routines_only_check_in(&mut w, &pill);
    assert!(!project_row(&w, &pill.project).dispatch_pending, "the premise: nothing pending");

    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: hive.clone(), text: "File the shoot.".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    let row = start(&mut w, &hive);
    assert!(row.turn_routine.is_none(), "the premise: Hive's turn is no routine's");
    w.file(World::agent(&hive), held_for(&pill.outcome, "Shoot the photos", &pill.workhorse));
    end(&mut w, &hive);
    assert!(project_row(&w, &pill.project).dispatch_pending, "the project is marked for a check-in that places the item");
    let row = thread_row(&w, &check_in);
    assert!(told(&row).iter().all(|m| m.from_routine.as_ref() == Some(&routine)), "nothing clean joins the routine's turn: {:?}", row.queued);
}

/// A Hive turn for another agent calling on it, as the queue stands it.
const AGENT_CALL: u8 = 2;

/// P2-B: a routine's run's agent asking Hive opens the project's check-in
/// told its own standing line; waiting for Hive's room, that turn stands
/// as an agent calling on Hive, never as maintenance.
#[test]
fn a_routines_question_on_a_check_in_stands_as_an_agent_call() {
    let mut w = World::new();
    let pill = launch(&mut w, "Pill");
    let (routine, sweeper) = routine_in(&mut w, &pill.project, "Nightly sweep");
    let marked_worker = w.thread_in(&pill.project, &pill.workhorse, "Marked worker");
    on_a_routines_turn(&mut w, &sweeper, &routine, &marked_worker);
    let hive_role = w.project_role(&pill.project, ProjectRole::Hive);
    w.ok(
        w.member(),
        Command::RoleUpdate(RoleUpdate {
            stuck_if_silent: None,
            role: hive_role,
            name: None,
            model: None,
            harness: None,
            source: None,
            effort: None,
            fallbacks: None,
            picks_up: None,
            may_decide: None,
            may_use: None,
            drafts_outward: None,
            asks_first: None,
            at_once: Some(1),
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
        }),
    );
    let busy = w.discussion(&pill.project, "Weekly tidy");
    assert_eq!(w.hub(wants(&busy)).unwrap().output, Output::Started, "another discussion takes Hive's one room");

    w.ok(World::agent(&marked_worker), question(&marked_worker, "Which vendor?"));
    let check_in = check_in_of(&w, &pill.project);
    let row = thread_row(&w, &check_in);
    a_routines_turn_line(marked(&row, Some(&routine)));
    let wanted = w.hub(wants(&check_in)).unwrap();
    assert!(matches!(wanted.output, Output::Queued { .. }), "it waits for Hive's room: {:?}", wanted.output);
    let key = Runner::Thread { thread: check_in.clone() }.key();
    let entry = w.store.queue_order().unwrap().into_iter().find(|e| e.who.key() == key).expect("the check-in waits in the queue");
    assert_eq!(entry.priority, Some(AGENT_CALL), "a routine's agent calling on Hive: {}", row.queued[0].text);
}

// ------------------------------------------- readied by the hub's own tick

/// A hold that ends on a tick readies what a routine's run filed: the
/// project is marked for its own check-in, and neither its row nor an
/// item's is ever ahead of the record, then or on the ticks that take the
/// mark up.
#[test]
fn a_routines_items_readied_on_a_tick_keep_rows_within_the_record() {
    for many in [false, true] {
        let mut w = World::new();
        let pill = launch(&mut w, "Pill");
        no_heartbeat(&mut w, &pill.project);
        let (routine, sweeper) = routine_in(&mut w, &pill.project, "Nightly sweep");
        // Its worker files them: what its Hive thread files is that thread's
        // to place.
        let worker = w.thread_in(&pill.project, &pill.workhorse, "Marked worker");
        on_a_routines_turn(&mut w, &sweeper, &routine, &worker);
        let titles: &[&str] = if many { &["Deploy the gateway", "Print the invites"] } else { &["Deploy the gateway"] };
        let mut items = Vec::new();
        // A hold parks at least one item: the member's own, never Hive's to
        // place.
        let mut his = item_under(&pill.outcome, "Sign the lease");
        his.holder = Some(Holder::Member { member: w.owner.clone() });
        let his = w.file(w.member(), his).0;
        let until = Releases::Time { at: w.now + HOUR };
        let hold: HoldId = made(&w.ok(w.member(), Command::HoldSet(HoldSet { id: None, reason: "Not before noon.".into(), releases: until, items: vec![his], retention_sources: Vec::new() })));
        for title in titles {
            let mut file = for_nobody(&pill.outcome, title);
            file.waits_on = vec![NewWait { on: WaitOn::Hold { hold: hold.clone() }, stuck_after: None, when: None, on_skip: OnSkip::default() }];
            items.push(w.file(World::agent(&worker), file).0);
        }
        assert!(!project_row(&w, &pill.project).dispatch_pending, "many: {many}: the premise: nothing pending");
        for item in &items {
            let row = w.item(item);
            assert!(row.from_routine.as_ref() == Some(&routine) && row.placing.is_none(), "many: {many}: the premise: the run's, and nobody placing it: {row:?}");
        }
        let within = |w: &World, what: &str| {
            let record = w.store.revision();
            assert!(project_row(w, &pill.project).rev <= record, "many: {many}: {what}: the project's row is ahead of the record");
            for item in &items {
                assert!(w.item(item).rev <= record, "many: {many}: {what}: {item} is ahead of the record");
            }
        };

        w.pass(HOUR + MINUTE);
        let readied = w.tick();
        for item in &items {
            assert!(events_of(&readied, EventKind::ItemWaitResolved).iter().any(|e| e.row.id == item.as_str() && e.detail["ready"] == true), "many: {many}: the premise: {item} readied by the tick: {readied:?}");
        }
        // Hive is told of the member's own item alone, on nobody's behalf.
        for told in events_of(&readied, EventKind::HiveTold) {
            assert!(told.detail.get("routine").is_none() && !items.iter().any(|item| told.row.id == item.as_str()), "many: {many}: no turn of the run's, none told of its items: {told:?}");
        }
        assert!(project_row(&w, &pill.project).dispatch_pending, "many: {many}: the project is marked for its own check-in");
        within(&w, "readied");
        for _ in 0..3 {
            w.pass(10 * MINUTE);
            w.tick();
            within(&w, "a later tick");
        }
        let check_in = project_row(&w, &pill.project).check_in.expect("the hub's own check-in opened");
        check_in_clean(&w, &pill.project, "the hub's check-in");
        let text = told(&thread_row(&w, &check_in)).iter().map(|m| m.text.clone()).collect::<Vec<_>>().join("\n");
        for item in &items {
            assert!(text.contains(item.as_str()), "many: {many}: {item}: {text}");
        }
    }
}

// ------------------------------- 6. a routine's run's item handed back to Hive

/// How a routine's run's worker lets its item go for Hive to place.
#[derive(Debug, Clone, Copy, PartialEq)]
enum LetGo {
    /// `item_hold` to Hive's role, `auto_dispatch` off or left out.
    HandedBack(Option<bool>),
    /// `item_release`.
    Released,
    /// `item_hold` to its own role: the loop guard leaves it to Hive.
    SameRole,
    /// `item_hold` to another role once the hub has started it as often as
    /// it may: so too.
    StartedOut,
    /// `item_hold` to Hive's role once the hub has: the guard and the
    /// hand-back both, in one change.
    StartedOutToHive,
}

const EVERY_WAY: [LetGo; 6] = [LetGo::HandedBack(Some(false)), LetGo::HandedBack(None), LetGo::Released, LetGo::SameRole, LetGo::StartedOut, LetGo::StartedOutToHive];

/// A project whose routine's run filed an item the hub started a worker on.
struct Run {
    pill: Launch,
    hive_role: RoleId,
    routine: RoutineId,
    item: ItemId,
    /// The worker that holds its claim, the run's own.
    worker: ThreadId,
}

fn hand_on(item: &ItemId, to: &RoleId, auto: Option<bool>) -> Command {
    Command::ItemHold(ItemHold {
        retention_sources: Default::default(),
        item: item.clone(),
        holder: Holder::Agent { role: Some(to.clone()) },
        note: Some("Reviewed; push it".into()),
        epoch: None,
        auto_dispatch: auto,
        target: None,
        clear_target: false,
        handoff: None,
        handoff_post: None,
    })
}

/// Hive starts a worker of `role` on the item.
fn dispatches(project: &ProjectId, item: &ItemId, role: &RoleId) -> Command {
    Command::ItemBatch(ItemBatch {
        retention_sources: Default::default(),
        project: Some(project.clone()),
        action: BatchAction::Dispatch,
        items: vec![item.clone()],
        role: Some(role.clone()),
        lease_ms: None,
        reason: None,
        recheck_condition: None,
        auto_dispatch: None,
        note: None,
        prompt: None,
        target: None,
    })
}

fn claimer(w: &World, item: &ItemId) -> ThreadId {
    w.item(item).claim.unwrap_or_else(|| panic!("{item} is claimed")).thread
}

/// A project with no schedule of check-ins, and a worker of a routine's run
/// there the hub started on an item that run filed.
fn a_routines_worker(w: &mut World) -> Run {
    let pill = launch(w, "Pill");
    no_heartbeat(w, &pill.project);
    let hive_role = w.project_role(&pill.project, ProjectRole::Hive);
    let (routine, sweeper) = routine_in(w, &pill.project, "Nightly sweep");
    let filer = w.thread_in(&pill.project, &pill.workhorse, "Marked worker");
    on_a_routines_turn(w, &sweeper, &routine, &filer);
    let mut file = item_under(&pill.outcome, "Fix the bounds");
    file.holder = Some(Holder::Agent { role: Some(pill.workhorse.clone()) });
    file.auto_dispatch = Some(true);
    let item = w.file(World::agent(&filer), file).0;
    let worker = claimer(w, &item);
    assert_eq!(thread_row(w, &worker).from_routine_turn.as_ref(), Some(&routine), "the premise: the hub started it as the routine's run's");
    Run { pill, hive_role, routine, item, worker }
}

/// The run's worker lets the item go, `way`: what that change did.
fn lets_go(w: &mut World, run: &Run, way: LetGo) -> Applied {
    let (worker, command) = about_to_let_go(w, run, way);
    w.ok(World::agent(&worker), command)
}

/// All that comes before the run's worker lets the item go, `way`: the
/// worker that will (the hub's last start), and the command it sends.
fn about_to_let_go(w: &mut World, run: &Run, way: LetGo) -> (ThreadId, Command) {
    let mut worker = run.worker.clone();
    let mut to = run.hive_role.clone();
    if matches!(way, LetGo::StartedOut | LetGo::StartedOutToHive) {
        // Workhorse, reviewer, workhorse: the hub's three starts.
        let scope = Scope::Project { project: run.pill.project.clone() };
        let reviewer = w.role("Reviewer", |r| r.scope = scope);
        for role in [&reviewer, &run.pill.workhorse] {
            w.ok(World::agent(&worker), hand_on(&run.item, role, None));
            worker = claimer(w, &run.item);
        }
        assert_eq!(w.item(&run.item).auto_dispatches, MAX_AUTO_DISPATCHES, "{way:?}: the premise: started as often as it may");
        if way == LetGo::StartedOut {
            to = reviewer;
        }
    }
    assert!(!project_row(w, &run.pill.project).dispatch_pending, "{way:?}: the premise: nothing pending");
    assert!(item_worker(w, &run.pill.project, &run.item).is_none(), "{way:?}: the premise: no Hive worker for it yet");
    let command = match way {
        LetGo::HandedBack(auto) => hand_on(&run.item, &to, auto),
        LetGo::Released => Command::ItemRelease(ItemRelease { item: run.item.clone(), note: Some("Reviewed; push it".into()) }),
        LetGo::SameRole => hand_on(&run.item, &run.pill.workhorse, None),
        LetGo::StartedOut | LetGo::StartedOutToHive => hand_on(&run.item, &to, None),
    };
    (worker, command)
}

/// The item is left to the project's own check-in: no Hive thread opened or
/// told for the run, nobody placing the item, the project marked.
fn left_to_the_check_in(w: &World, run: &Run, applied: &Applied, what: &str) {
    assert!(events_of(&applied.events, EventKind::ThreadCreated).is_empty(), "{what}: no thread opens: {:?}", applied.events);
    assert!(events_of(&applied.events, EventKind::HiveTold).is_empty(), "{what}: no Hive thread is told: {:?}", applied.events);
    assert!(item_worker(w, &run.pill.project, &run.item).is_none(), "{what}: no worker of the item's own");
    let item = w.item(&run.item);
    assert!(item.claim.is_none() && item.placing.is_none(), "{what}: free for a check-in to place: {item:?}");
    assert!(!item.auto_dispatch || matches!(&item.holder, Holder::Agent { role: Some(role) } if *role == run.hive_role), "{what}: the hub starts it no more: {item:?}");
    let row = project_row(w, &run.pill.project);
    assert!(row.dispatch_pending, "{what}: the project is marked for a check-in of the hub's own");
    assert!(!row.check_in_shown.contains(&run.item), "{what}: it is news to that check-in");
    check_in_clean(w, &run.pill.project, what);
}

/// Hive is told of the item at once, in the item's own worker, as that
/// run's: the project's check-in is neither asked for nor opened, and the
/// turn that worker runs stays the run's (capped).
fn told_in_the_runs_own_worker(w: &World, run: &Run, applied: &Applied, what: &str) -> ThreadId {
    let project = project_row(w, &run.pill.project);
    assert!(!project.dispatch_pending, "{what}: the project's own check-in is not asked for");
    assert!(project.check_in.is_none(), "{what}: nor opened");
    let worker = item_worker(w, &run.pill.project, &run.item).unwrap_or_else(|| panic!("{what}: the item's own worker opened"));
    assert_eq!(events_of(&applied.events, EventKind::HiveTold).len(), 1, "{what}: told once: {:?}", applied.events);
    let waiting = told(&worker);
    assert!(waiting.iter().any(|m| m.text.contains(run.item.as_str())), "{what}: it names the item: {:?}", worker.queued);
    assert!(waiting.iter().all(|m| m.from_routine.as_ref() == Some(&run.routine)), "{what}: marked the run's: {:?}", worker.queued);
    worker.id
}

/// The project's check-in now names the item, and it and its turn are no
/// routine's: the mark is taken up.
fn a_clean_check_in_names_it(w: &mut World, run: &Run, what: &str) -> ThreadId {
    let row = project_row(w, &run.pill.project);
    assert!(!row.dispatch_pending, "{what}: the mark is taken up");
    let check_in = row.check_in.unwrap_or_else(|| panic!("{what}: the project's check-in opened"));
    let thread = thread_row(w, &check_in);
    assert_eq!(thread.origin.hub_scope(), Some(&ReactionScope::Project { project: run.pill.project.clone() }), "{what}");
    assert!(told(&thread).iter().any(|m| m.text.contains(run.item.as_str())), "{what}: it names the item: {:?}", thread.queued);
    check_in_clean(w, &run.pill.project, what);
    let running = start(w, &check_in);
    assert!(running.turn_routine.is_none(), "{what}: its turn is no routine's run: {running:?}");
    check_in
}

/// The live incident: a routine's run's worker hands its item back to Hive,
/// lets it go, or is stopped by the loop guard. No worker of that run's
/// opens for the item (it could push only `wip/`, and would hide the item
/// while it held it): the hub's own check-in places it, and what that
/// starts is no routine's.
#[test]
fn what_a_routines_worker_lets_go_of_is_the_projects_check_ins_to_place() {
    for way in EVERY_WAY {
        let what = format!("{way:?}");
        let mut w = World::new();
        let run = a_routines_worker(&mut w);
        let applied = lets_go(&mut w, &run, way);
        left_to_the_check_in(&w, &run, &applied, &what);

        w.pass(10 * MINUTE);
        w.tick();
        let check_in = a_clean_check_in_names_it(&mut w, &run, &what);
        let coordinator = spawns(&mut w, &check_in, &run.pill.project, &run.pill.workhorse, "Coordinator");
        assert!(coordinator.from_routine_turn.is_none(), "{what}: what the check-in starts is no routine's: {coordinator:?}");

        // It places that very item, in the role of its next step (never the
        // one whose run just handed it on): the worker it starts is no
        // routine's, nor is the turn that worker runs.
        let scope = Scope::Project { project: run.pill.project.clone() };
        let publisher = w.role("Publisher", |r| r.scope = scope);
        assert_eq!(w.item(&run.item).from_routine.as_ref(), Some(&run.routine), "{what}: the premise: the run's until it is placed");
        let placed = w.ok(World::agent(&check_in), dispatches(&run.pill.project, &run.item, &publisher));
        assert!(matches!(&placed.output, Output::Batched { succeeded: 1, .. }), "{what}: {:?}", placed.output);
        assert_eq!(w.item(&run.item).from_routine, None, "{what}: placed by the check-in, it is the run's no more");
        let next = claimer(&w, &run.item);
        assert_ne!(next, run.worker, "{what}: a worker of its own");
        assert!(thread_row(&w, &next).from_routine_turn.is_none(), "{what}: begun on no routine's turn");
        let running = start(&mut w, &next);
        assert!(running.turn_routine.is_none(), "{what}: its turn is no routine's run: {running:?}");
    }
}

/// Sub-case A: the schedule's check-in comes due just after the hand-back.
/// It opens as no routine's, its digest names the item, and it takes the
/// mark up, so no other opens for it.
#[test]
fn the_schedules_check_in_takes_in_a_routines_hand_back() {
    for auto in [Some(false), None] {
        let what = format!("{auto:?}");
        let mut w = World::new();
        let run = a_routines_worker(&mut w);
        w.ok(w.member(), Command::ProjectSetHiveHeartbeat(ProjectSetHiveHeartbeat { project: run.pill.project.clone(), minutes: Some(10), skip_when_inactive: None }));
        w.pass(9 * MINUTE);
        let applied = lets_go(&mut w, &run, LetGo::HandedBack(auto));
        left_to_the_check_in(&w, &run, &applied, &what);

        w.pass(MINUTE);
        w.tick();
        let check_in = a_clean_check_in_names_it(&mut w, &run, &what);
        let pending = project_row(&w, &run.pill.project).periodic_pending.expect("the schedule's check-in");
        assert_eq!(pending.thread, check_in, "{what}: the schedule opened it");
    }
}

/// Sub-case B: no schedule. A check-in was shown the item and left it; a
/// routine's worker then took it and handed it back. It is news again: no
/// check-in opens within the project's window of the last, and the first
/// tick past it opens one that names the item.
#[test]
fn an_events_check_in_takes_in_a_routines_hand_back_once_cooled() {
    for auto in [Some(false), None] {
        let what = format!("{auto:?}");
        let mut w = World::new();
        let pill = launch(&mut w, "Pill");
        let hive = w.hive(&pill.project);
        let hive_role = w.project_role(&pill.project, ProjectRole::Hive);
        let (routine, sweeper) = routine_in(&mut w, &pill.project, "Nightly sweep");
        let worker = w.thread_in(&pill.project, &pill.workhorse, "Marked worker");
        let item = w.file(World::agent(&hive), held_for(&pill.outcome, "Fix the bounds", &pill.workhorse)).0;
        w.pass(10 * MINUTE);
        w.tick();
        no_heartbeat(&mut w, &pill.project);
        let first = check_in_of(&w, &pill.project);
        run_all(&mut w, &first);
        end(&mut w, &first);
        on_a_routines_turn(&mut w, &sweeper, &routine, &worker);
        w.claim(&worker, &item, HOUR).unwrap();
        let row = project_row(&w, &pill.project);
        assert!(row.check_in_shown.contains(&item) && !row.dispatch_pending, "{what}: the premise: shown it and left it, nothing pending: {row:?}");

        let run = Run { pill, hive_role, routine, item, worker };
        let applied = lets_go(&mut w, &run, LetGo::HandedBack(auto));
        left_to_the_check_in(&w, &run, &applied, &what);
        let window = project_row(&w, &run.pill.project).check_in_policy.event_coalesce_ms();
        w.pass(window / 2);
        w.tick();
        let row = project_row(&w, &run.pill.project);
        assert!(row.dispatch_pending && row.check_in.as_ref() == Some(&first), "{what}: none opens within the window, and the mark stays: {row:?}");

        w.pass(window);
        w.tick();
        let check_in = a_clean_check_in_names_it(&mut w, &run, &what);
        assert_ne!(check_in, first, "{what}: a check-in of its own");
        assert!(project_row(&w, &run.pill.project).periodic_pending.is_none_or(|p| p.thread != check_in), "{what}: an event's, not the schedule's");
    }
}

/// With another discussion in Hive's one room, an item a routine's run
/// handed back to Hive is still ready: the mark is never dropped as
/// "nothing new", and the check-in that opens names it.
#[test]
fn a_full_hive_never_hides_what_a_routines_worker_handed_back() {
    let mut w = World::new();
    let run = a_routines_worker(&mut w);
    let one: Command = serde_json::from_value(serde_json::json!({ "name": "role.update", "args": { "role": run.hive_role, "at_once": 1 } })).unwrap();
    w.ok(w.member(), one);
    let busy = w.discussion(&run.pill.project, "Weekly tidy");
    assert_eq!(w.hub(wants(&busy)).unwrap().output, Output::Started, "the premise: another discussion takes Hive's one room");
    let applied = lets_go(&mut w, &run, LetGo::HandedBack(Some(false)));
    left_to_the_check_in(&w, &run, &applied, "handed back");

    w.pass(10 * MINUTE);
    let ticked = w.tick();
    let passed: Vec<&Event> = events_of(&ticked, EventKind::ProjectHiveCheckedIn).into_iter().filter(|e| e.detail["passed"] == "nothing new").collect();
    assert!(passed.is_empty(), "never dropped as nothing new: {passed:?}");
    let check_in = check_in_of(&w, &run.pill.project);
    let row = thread_row(&w, &check_in);
    assert!(told(&row).iter().any(|m| m.text.contains(run.item.as_str())), "it names the item: {:?}", row.queued);
    check_in_clean(&w, &run.pill.project, "the hub's check-in");
    let wanted = w.hub(wants(&check_in)).unwrap();
    assert!(matches!(wanted.output, Output::Queued { .. }), "the premise: Hive's room was full all along: {:?}", wanted.output);
}

/// A routine that made its last run is off while its worker is still at
/// work: what that worker lets go of is delegated all the same.
#[test]
fn a_finished_routines_worker_still_leaves_its_item_to_the_check_in() {
    for way in EVERY_WAY {
        let what = format!("{way:?}");
        let mut w = World::new();
        let run = a_routines_worker(&mut w);
        w.ok(w.member(), Command::RoutineTurnOff(OnRoutine { routine: run.routine.clone() }));
        let row = w.store.find::<Routine>(run.routine.as_str()).unwrap().unwrap();
        assert!(row.state == RoutineState::Off && row.since_on > 0, "{what}: the premise: it ran live, and is off since: {row:?}");
        let applied = lets_go(&mut w, &run, way);
        left_to_the_check_in(&w, &run, &applied, &what);
        w.pass(10 * MINUTE);
        w.tick();
        a_clean_check_in_names_it(&mut w, &run, &what);
    }
}

/// A scratch folder, removed as the test ends.
struct Scratch(std::path::PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A world whose record is a file of its own, so a test may write a row no
/// command leaves.
fn world_on_disk() -> (World, std::path::PathBuf, Scratch) {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("pill-routine-hand-back-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let db = dir.join("record.db");
    (World::with(SqliteStore::open(&db).unwrap()), db, Scratch(dir))
}

/// Where a routine stands that may not leave the placing of its run's work
/// to the project's own check-in.
#[derive(Debug, Clone, Copy)]
enum Routines {
    InTest,
    /// Never live: in test, then off.
    TestThenOff,
    /// It ran live, was put in test, then turned off.
    LiveThenTestThenOff,
    Proposed,
    Gone,
}

const NEVER_DELEGATES: [Routines; 5] = [Routines::InTest, Routines::TestThenOff, Routines::LiveThenTestThenOff, Routines::Proposed, Routines::Gone];

/// Puts the run's routine where `state` says, its worker still at work.
fn now_stands(w: &mut World, db: &std::path::Path, run: &Run, state: Routines, what: &str) {
    let raw = |sql: &str| {
        let raw = rusqlite::Connection::open(db).unwrap();
        assert_eq!(raw.execute(sql, [run.routine.as_str()]).unwrap(), 1, "{sql}");
    };
    let row = |w: &World| w.store.find::<Routine>(run.routine.as_str()).unwrap().map(|r| r.state);
    match state {
        Routines::InTest => {
            w.ok(w.member(), Command::RoutineTest(OnRoutine { routine: run.routine.clone() }));
            assert_eq!(row(w), Some(RoutineState::Test), "{what}: the premise");
        }
        Routines::TestThenOff => {
            // As a routine made and put straight in test stands: a
            // test run counts none.
            raw("UPDATE r_routine SET body = json_set(body, '$.state', 'test', '$.runs', 0, '$.since_on', 0) WHERE id = ?1");
            assert_eq!(row(w), Some(RoutineState::Test), "{what}: the premise");
            w.ok(w.member(), Command::RoutineTurnOff(OnRoutine { routine: run.routine.clone() }));
            assert_eq!(row(w), Some(RoutineState::Off), "{what}: the premise");
        }
        Routines::LiveThenTestThenOff => {
            let live = w.store.find::<Routine>(run.routine.as_str()).unwrap().unwrap();
            assert!(live.state == RoutineState::On && live.since_on > 0, "{what}: the premise: it ran live: {live:?}");
            w.ok(w.member(), Command::RoutineTest(OnRoutine { routine: run.routine.clone() }));
            w.ok(w.member(), Command::RoutineTurnOff(OnRoutine { routine: run.routine.clone() }));
            assert_eq!(row(w), Some(RoutineState::Off), "{what}: the premise");
        }
        Routines::Proposed => {
            raw("UPDATE r_routine SET body = json_set(body, '$.state', 'proposed') WHERE id = ?1");
            assert_eq!(row(w), Some(RoutineState::Proposed), "{what}: the premise");
        }
        Routines::Gone => {
            raw("DELETE FROM r_routine WHERE id = ?1");
            assert_eq!(row(w), None, "{what}: the premise");
        }
    }
}

/// Fail closed: a routine in test, turned off from there (whether or not it
/// ran live before the test), only proposed, or whose row is gone never
/// reaches the project's own check-in this way. Whichever way its
/// run's worker lets the item go, Hive is told in the item's own worker,
/// that run's (its turn stays capped), and the project is not marked.
#[test]
fn a_routine_in_test_proposed_or_gone_never_delegates_what_it_lets_go_of() {
    for state in NEVER_DELEGATES {
        for way in EVERY_WAY {
            let what = format!("{state:?}, {way:?}");
            let (mut w, db, _scratch) = world_on_disk();
            let run = a_routines_worker(&mut w);
            now_stands(&mut w, &db, &run, state, &what);

            let applied = lets_go(&mut w, &run, way);
            let worker = told_in_the_runs_own_worker(&w, &run, &applied, &what);
            assert_eq!(w.item(&run.item).placing.as_ref(), Some(&worker), "{what}: that worker's to place");
            let running = start(&mut w, &worker);
            assert_eq!(running.turn_routine.as_ref(), Some(&run.routine), "{what}: its turn stays that run's");
        }
    }
}

/// The loop guard stops a routine's run's hand-on in a paused project. No
/// check-in opens there, and resuming it asks for none: the guard has just
/// turned the hub off for the item, so Hive is told at once, and takes it up
/// once the project is resumed.
#[test]
fn what_the_loop_guard_stops_in_a_paused_project_is_told_and_kept_for_its_resume() {
    for way in [LetGo::SameRole, LetGo::StartedOut, LetGo::StartedOutToHive] {
        let what = format!("{way:?}");
        let mut w = World::new();
        let run = a_routines_worker(&mut w);
        let (worker, command) = about_to_let_go(&mut w, &run, way);
        w.ok(w.member(), Command::ProjectPause(ProjectPause { project: run.pill.project.clone(), reason: "On hold".into(), keep: Keep::default() }));
        let applied = w.ok(World::agent(&worker), command);
        assert!(!w.item(&run.item).auto_dispatch, "{what}: the premise: the guard stopped it");
        let hives = told_in_the_runs_own_worker(&w, &run, &applied, &what);

        w.pass(HOUR);
        w.tick();
        w.ok(w.member(), Command::ProjectResume(OnProject { project: run.pill.project.clone() }));
        let waiting = thread_row(&w, &hives);
        assert!(told(&waiting).iter().any(|m| m.text.contains(run.item.as_str())), "{what}: still told of it, resumed: {waiting:?}");
        let running = start(&mut w, &hives);
        assert_eq!(running.turn_routine.as_ref(), Some(&run.routine), "{what}: Hive takes it up, in that run's turn");
    }
}

/// The loop guard stops a routine's run's hand-on of an item a check-in
/// would not be shown, an open blocking ask about it or its outcome parked:
/// Hive is told at once, never left to a check-in that would pass it by.
#[test]
fn what_the_loop_guard_stops_and_a_check_in_would_pass_by_is_told_at_once() {
    for parked in [false, true] {
        let what = if parked { "its outcome parked" } else { "an open blocking ask" };
        let mut w = World::new();
        let run = a_routines_worker(&mut w);
        if parked {
            w.ok(w.member(), Command::OutcomePark(OutcomePark { outcome: run.pill.outcome.clone(), wake: None }));
        } else {
            let Command::AskRaise(mut ask) = question(&run.worker, "May it go out?") else { unreachable!() };
            ask.item = Some(run.item.clone());
            ask.blocking = true;
            // The member's alone to answer: Hive is not told of it.
            ask.to = Some(w.owner.clone());
            let ask = raised(&w.ok(World::agent(&run.worker), Command::AskRaise(ask)));
            assert!(ask.blocking && ask.item.as_ref() == Some(&run.item), "{what}: the premise: {ask:?}");
        }
        assert_eq!(claimer(&w, &run.item), run.worker, "{what}: the premise: its worker still holds it");
        let applied = lets_go(&mut w, &run, LetGo::SameRole);
        told_in_the_runs_own_worker(&w, &run, &applied, what);
    }
}

/// The loop guard stops a routine's run's hand-on to a worker role that is
/// full, by that worker's own turn: a check-in would be shown no such item
/// and drop the mark as nothing new. So Hive is told at once, and still is
/// however that turn ends, for an item with a gate too (which no freed slot
/// brings up again).
#[test]
fn what_the_loop_guard_stops_for_a_full_role_is_told_at_once() {
    for gated in [false, true] {
        for how in [HowEnded::Completed, HowEnded::Failed] {
            let what = format!("gated: {gated}, {how:?}");
            let mut w = World::new();
            let pill = launch(&mut w, "Pill");
            no_heartbeat(&mut w, &pill.project);
            let hive = w.hive(&pill.project);
            let hive_role = w.project_role(&pill.project, ProjectRole::Hive);
            let (routine, sweeper) = routine_in(&mut w, &pill.project, "Nightly sweep");
            let worker = w.thread_in(&pill.project, &pill.workhorse, "Marked worker");
            on_a_routines_turn(&mut w, &sweeper, &routine, &worker);
            let one: Command = serde_json::from_value(serde_json::json!({ "name": "role.update", "args": { "role": pill.workhorse, "at_once": 1 } })).unwrap();
            w.ok(w.member(), one);
            let mut file = held_for(&pill.outcome, "Fix the bounds", &pill.workhorse);
            file.auto_dispatch = Some(true);
            if gated {
                file.gate = vec!["outside".into()];
            }
            let item = w.file(World::agent(&hive), file).0;
            let row = w.item(&item);
            assert!(row.claim.is_none() && row.auto_dispatch, "{what}: the premise: no room to start it: {row:?}");
            let project = project_row(&w, &pill.project);
            assert!(!project.dispatch_pending && project.check_in.is_none(), "{what}: the premise: nothing pending: {project:?}");
            assert!(item_worker(&w, &pill.project, &item).is_none(), "{what}: the premise: Hive not told of it yet");

            let run = Run { pill, hive_role, routine, item, worker };
            let applied = w.ok(World::agent(&run.worker), hand_on(&run.item, &run.pill.workhorse, None));
            assert!(!w.item(&run.item).auto_dispatch, "{what}: the premise: the guard stopped it");
            let hives = told_in_the_runs_own_worker(&w, &run, &applied, &what);

            let turn = thread_row(&w, &run.worker).turn;
            let reason = (how == HowEnded::Failed).then(|| "the provider is down".to_owned());
            w.hub(Command::HubTurnEnd(TurnEnd { thread: run.worker.clone(), turn, how, reason })).unwrap();
            w.pass(MINUTE);
            w.tick();
            let waiting = thread_row(&w, &hives);
            assert!(told(&waiting).iter().any(|m| m.text.contains(run.item.as_str())), "{what}: still told of it: {waiting:?}");
            let running = start(&mut w, &hives);
            assert_eq!(running.turn_routine.as_ref(), Some(&run.routine), "{what}: Hive takes it up, in that run's turn");
        }
    }
}

/// The control: a worker of no routine's run hands its item back, and Hive
/// is woken at once in the item's own worker, the project not marked.
#[test]
fn a_plain_workers_hand_back_still_wakes_hive_in_the_items_worker() {
    let mut w = World::new();
    let pill = launch(&mut w, "Pill");
    let hive_role = w.project_role(&pill.project, ProjectRole::Hive);
    let mut file = held_for(&pill.outcome, "Fix the bounds", &pill.workhorse);
    file.auto_dispatch = Some(true);
    let item = w.file(w.member(), file).0;
    let worker = claimer(&w, &item);
    let applied = w.ok(World::agent(&worker), hand_on(&item, &hive_role, Some(false)));
    let hives = item_worker(&w, &pill.project, &item).expect("the item's own worker opened at once");
    assert_eq!(events_of(&applied.events, EventKind::HiveTold).len(), 1, "{:?}", applied.events);
    assert!(told(&hives).iter().all(|m| m.from_routine.is_none()), "no routine's: {:?}", hives.queued);
    assert_eq!(w.item(&item).placing.as_ref(), Some(&hives.id));
    assert!(!project_row(&w, &pill.project).dispatch_pending, "nothing waits for the project's check-in");
    let running = start(&mut w, &hives.id);
    assert!(running.turn_routine.is_none(), "{running:?}");
}

// ------------------- 1b. no room side by side, and a routine that may not delegate

/// The run's worker files an item nobody holds.
fn files(w: &mut World, run: &Run, title: &str) -> (ItemId, Applied) {
    let applied = w.ok(World::agent(&run.worker), Command::ItemFile(for_nobody(&run.pill.outcome, title)));
    (filed(&applied), applied)
}

/// With the Hive's room for workers side by side full, what the run of a
/// routine in test (or turned off from there), only proposed or gone lets
/// go of or files never marks the project: its next clean check-in would
/// place it as nobody's run's. The item's own worker opens in the run's room
/// past the Hive's, marked the run's, and the item is that worker's to
/// place.
#[test]
fn a_routine_that_may_not_delegate_never_marks_a_project_with_no_room() {
    for state in NEVER_DELEGATES {
        for way in [Some(LetGo::HandedBack(Some(false))), Some(LetGo::HandedBack(None)), Some(LetGo::Released), None] {
            let what = format!("{state:?}, {}", way.map_or("filed".to_owned(), |way| format!("{way:?}")));
            let (mut w, db, _scratch) = world_on_disk();
            let mut run = a_routines_worker(&mut w);
            fill_the_room(&mut w, &run.pill.project, &run.pill.outcome, &run.pill.workhorse);
            now_stands(&mut w, &db, &run, state, &what);
            let applied = match way {
                Some(way) => lets_go(&mut w, &run, way),
                None => {
                    let (item, applied) = files(&mut w, &run, "A bug the sweep found");
                    run.item = item;
                    applied
                }
            };
            let worker = told_in_the_runs_own_worker(&w, &run, &applied, &what);
            assert_eq!(w.item(&run.item).placing.as_ref(), Some(&worker), "{what}: that worker's to place");

            // No clean check-in takes it up later.
            w.pass(10 * MINUTE);
            w.tick();
            let project = project_row(&w, &run.pill.project);
            assert!(!project.dispatch_pending && project.check_in.is_none(), "{what}: no check-in of the hub's own follows: {project:?}");
            let running = start(&mut w, &worker);
            assert_eq!(running.turn_routine.as_ref(), Some(&run.routine), "{what}: its turn stays that run's");
        }
    }
}

/// The control: a live routine's, with no room, still marks the project and
/// leaves its check-in clean, opening no worker.
#[test]
fn a_live_routine_still_marks_a_project_with_no_room() {
    let mut w = World::new();
    let run = a_routines_worker(&mut w);
    fill_the_room(&mut w, &run.pill.project, &run.pill.outcome, &run.pill.workhorse);
    let (item, applied) = files(&mut w, &run, "A bug the sweep found");
    let run = Run { item, ..run };
    left_to_the_check_in(&w, &run, &applied, "filed");
    w.pass(10 * MINUTE);
    w.tick();
    a_clean_check_in_names_it(&mut w, &run, "filed");
}

/// `hive.told` said a worker of the project's own scope heard it, in
/// `applied` (its check-in, or a side worker beside it): the thread, and
/// whether it opened for it.
fn told_the_check_in(w: &World, run: &Run, applied: &Applied, what: &str) -> (ThreadId, bool) {
    let said = events_of(&applied.events, EventKind::HiveTold);
    assert_eq!(said.len(), 1, "{what}: told once: {:?}", applied.events);
    let scope: ReactionScope = serde_json::from_value(said[0].detail["scope"].clone()).unwrap();
    assert_eq!(scope, ReactionScope::Project { project: run.pill.project.clone() }, "{what}: said as the project's check-in's");
    let thread: ThreadId = said[0].detail["thread"].as_str().unwrap().parse().unwrap();
    assert_eq!(thread_row(w, &thread).origin.hub_scope(), Some(&scope), "{what}: a worker of the project's scope");
    (thread, said[0].detail["opened"].as_bool().unwrap())
}

/// Past the run's own room too, a routine in test's word goes to the
/// project's check-in in a turn of that run's apart: told into the one that
/// waits, whose clean message is untouched, or into one opened for it. Never
/// a mark, and nothing dropped: with that check-in full of lines, one side
/// worker opens for the run's word alone, and hears the rest of it; the
/// project's check-in under way keeps its place (#27655).
#[test]
fn past_a_test_routines_own_room_the_check_in_hears_it_in_a_turn_apart() {
    for waiting in [true, false] {
        let what = format!("a clean check-in waits: {waiting}");
        let (mut w, db, _scratch) = world_on_disk();
        let run = a_routines_worker(&mut w);
        fill_the_room(&mut w, &run.pill.project, &run.pill.outcome, &run.pill.workhorse);
        if waiting {
            w.file(w.member(), held_for(&run.pill.outcome, "The member's own", &run.pill.workhorse));
            check_in_clean(&w, &run.pill.project, &what);
        }
        let before = project_row(&w, &run.pill.project).check_in;
        assert_eq!(before.is_some(), waiting, "{what}: the premise");
        let clean = before.as_ref().map(|t| marked(&thread_row(&w, t), None).text.clone());
        now_stands(&mut w, &db, &run, Routines::InTest, &what);
        for n in 1..=ROUTINE_SCOPED_OVERFLOW {
            let (item, _) = files(&mut w, &run, &format!("Overflow {n}"));
            assert!(item_worker(&w, &run.pill.project, &item).is_some(), "{what}: the premise: a worker of its own in the run's room");
        }
        assert_eq!(project_row(&w, &run.pill.project).check_in, before, "{what}: the premise: the check-in not told yet");

        // The first past that room.
        let (first, applied) = files(&mut w, &run, "Past the room 0");
        let (check_in, opened) = told_the_check_in(&w, &run, &applied, &what);
        assert_eq!(opened, !waiting, "{what}");
        assert_eq!(check_in_of(&w, &run.pill.project), check_in, "{what}: the project's check-in");
        assert!(before.is_none_or(|t| t == check_in), "{what}: the one that waits hears it");
        assert!(item_worker(&w, &run.pill.project, &first).is_none() && w.item(&first).placing.is_none(), "{what}: no worker of its own");
        let row = thread_row(&w, &check_in);
        let theirs = marked(&row, Some(&run.routine));
        assert!(theirs.text.contains(first.as_str()), "{what}: {}", theirs.text);
        a_routines_turn_line(theirs);
        if let Some(clean) = &clean {
            assert_eq!(&marked(&row, None).text, clean, "{what}: the clean message is untouched");
        }

        // Many more: every one named to a turn of the run's, none dropped,
        // one side worker opened once the check-in is full, which stays the
        // project's.
        let mut all = vec![first];
        let mut opened_more = 0;
        for n in 1..=30 {
            let (item, applied) = files(&mut w, &run, &format!("Past the room {n}"));
            opened_more += usize::from(told_the_check_in(&w, &run, &applied, &format!("{what}, {n}")).1);
            assert!(!project_row(&w, &run.pill.project).dispatch_pending, "{what}, {n}: never marked");
            assert_eq!(check_in_of(&w, &run.pill.project), check_in, "{what}, {n}: the one under way keeps its place");
            all.push(item);
        }
        assert_eq!(opened_more, 1, "{what}: one more, once the first was full");
        let check_ins: Vec<Thread> = workers(&w, &run.pill.project).into_iter().filter(|t| matches!(t.origin.hub_scope(), Some(ReactionScope::Project { .. }))).collect();
        assert_eq!(check_ins.len(), 2, "{what}: {check_ins:?}");
        for check_in in &check_ins {
            let theirs = marked(check_in, Some(&run.routine));
            a_routines_turn_line(theirs);
            assert_eq!(theirs.text.matches(ROUTINE_REACT_LINE).count(), 1, "{what}: said once: {}", theirs.text);
        }
        for item in &all {
            let naming: Vec<&QueuedMessage> = check_ins.iter().flat_map(|t| told(t)).filter(|m| m.text.contains(item.as_str())).collect();
            assert_eq!(naming.len(), 1, "{what}: {item} is named once: {naming:?}");
            assert_eq!(naming[0].from_routine.as_ref(), Some(&run.routine), "{what}: in the run's turn");
        }
        if let Some(clean) = &clean {
            assert_eq!(&marked(&check_ins[0], None).text, clean, "{what}: the clean message is untouched still");
        }
        let turns = if waiting { vec![None, Some(run.routine.clone())] } else { vec![Some(run.routine.clone())] };
        assert_eq!(next_turns(&mut w, &check_in, turns.len()), turns, "{what}: each turn runs as what it carries");
    }
}

// ----------------------------------- 7. Hive's own item, let go of while Hive is full

/// Hive's role may run one thread at a time, and a discussion of its takes
/// that room holding an item of Hive's own. The member lets the item go:
/// Hive is woken for it at once, never dropped for want of Hive's room.
#[test]
fn hives_own_item_let_go_of_while_hive_is_full_wakes_hive() {
    let mut w = World::new();
    let pill = launch(&mut w, "Pill");
    no_heartbeat(&mut w, &pill.project);
    let hive_role = w.project_role(&pill.project, ProjectRole::Hive);
    let one: Command = serde_json::from_value(serde_json::json!({ "name": "role.update", "args": { "role": hive_role, "at_once": 1 } })).unwrap();
    w.ok(w.member(), one);
    let busy = w.discussion(&pill.project, "Weekly tidy");
    assert_eq!(w.hub(wants(&busy)).unwrap().output, Output::Started, "the premise: a discussion takes Hive's one room");
    let item = w.file(World::agent(&busy), held_for(&pill.outcome, "Settle the scope", &hive_role)).0;
    w.claim(&busy, &item, HOUR).unwrap();
    assert!(item_worker(&w, &pill.project, &item).is_none(), "the premise: Hive not told of it yet");

    let applied = w.ok(w.member(), Command::ItemRelease(ItemRelease { item: item.clone(), note: None }));
    let row = w.item(&item);
    assert!(row.claim.is_none() && row.holder == Holder::Agent { role: Some(hive_role.clone()) }, "the premise: let go of, Hive's still: {row:?}");
    let said = events_of(&applied.events, EventKind::HiveTold);
    assert_eq!(said.len(), 1, "Hive is woken once: {:?}", applied.events);
    let hives = item_worker(&w, &pill.project, &item).expect("the item's own worker opened");
    assert_eq!(said[0].detail["thread"], serde_json::json!(hives.id));
    assert!(told(&hives).iter().any(|m| m.text.contains(item.as_str())), "{:?}", hives.queued);
    let wanted = w.hub(wants(&hives.id)).unwrap();
    assert!(matches!(wanted.output, Output::Queued { .. }), "the premise: Hive's room was full all along: {:?}", wanted.output);
}

// ------------------------------ 8. a worker started with its item (`claim_item`)

/// `starter` starts a thread in `role` (none: a discussion with Hive, as
/// the member does) with `item`: the thread.
fn starts_with(w: &mut World, starter: Actor, project: &ProjectId, role: Option<&RoleId>, item: &ItemId) -> Thread {
    let mut create = new_thread(Some(project), "Fixer");
    create.role = role.cloned();
    create.claim_item = Some(item.clone());
    create.claim_lease_ms = Some(HOUR);
    let worker: ThreadId = made(&w.ok(starter, Command::ThreadCreate(create)));
    assert_eq!(claimer(w, item), worker, "the premise: it holds the claim");
    thread_row(w, &worker)
}

/// What Hive was told, `why` it starts with, is nobody's run's: each event
/// that says so, and the message that waits with it.
fn told_as_nobodys(w: &World, project: &ProjectId, events: &[Event], why: &str, what: &str) {
    let said: Vec<&Event> = events_of(events, EventKind::HiveTold).into_iter().filter(|e| e.detail["why"].as_str().is_some_and(|said| said.starts_with(why))).collect();
    assert_eq!(said.len(), 1, "{what}: Hive is told once: {events:?}");
    assert!(said[0].detail.get("routine").is_none(), "{what}: on nobody's behalf: {:?}", said[0]);
    let thread: ThreadId = said[0].detail["thread"].as_str().unwrap().parse().unwrap();
    let row = thread_row(w, &thread);
    assert_eq!(row.project.as_ref(), Some(project), "{what}");
    let waiting: Vec<&QueuedMessage> = told(&row).into_iter().filter(|m| m.text.contains(why)).collect();
    assert_eq!(waiting.len(), 1, "{what}: {:?}", row.queued);
    assert!(waiting[0].from_routine.is_none(), "{what}: never the old run's turn: {:?}", waiting[0]);
}

/// The project's clean check-in, or the member, starts a worker with an item
/// a routine's run filed and let go of: the item is that run's no more, as
/// the worker is none's. So neither its lease lapsing nor its turn failing
/// is told Hive as that run's.
#[test]
fn a_clean_start_with_a_routines_item_ends_the_runs_mark_on_it() {
    // What the member starts is a discussion with Hive, whose failed turn is
    // never told Hive as a worker's is: its lapse alone.
    for (by_member, lapses) in [(false, true), (false, false), (true, true)] {
        let what = format!("by the member: {by_member}, lapses: {lapses}");
        let mut w = World::new();
        let run = a_routines_worker(&mut w);
        let applied = lets_go(&mut w, &run, if by_member { LetGo::HandedBack(Some(false)) } else { LetGo::Released });
        left_to_the_check_in(&w, &run, &applied, &what);
        w.pass(10 * MINUTE);
        w.tick();
        let check_in = a_clean_check_in_names_it(&mut w, &run, &what);
        assert_eq!(w.item(&run.item).from_routine.as_ref(), Some(&run.routine), "{what}: the premise: the run's until it is placed");
        let (starter, role) = if by_member {
            end(&mut w, &check_in);
            (w.member(), None)
        } else {
            (World::agent(&check_in), Some(&run.pill.workhorse))
        };
        let worker = starts_with(&mut w, starter, &run.pill.project, role, &run.item);
        assert_eq!(w.item(&run.item).from_routine, None, "{what}: the run's no more");
        assert!(worker.from_routine_turn.is_none(), "{what}: nor is its worker: {worker:?}");
        if !by_member {
            end(&mut w, &check_in);
        }

        if lapses {
            w.pass(HOUR + MINUTE);
            let ticked = w.tick();
            let lapsed: Vec<&Event> = events_of(&ticked, EventKind::ItemLeaseLapsed).into_iter().filter(|e| e.row.id == run.item.as_str()).collect();
            assert_eq!(lapsed.len(), 1, "{what}: the premise: its lease lapsed: {ticked:?}");
            assert!(lapsed[0].detail.get("routine").is_none(), "{what}: {:?}", lapsed[0]);
            told_as_nobodys(&w, &run.pill.project, &ticked, "A lease lapsed: ", &what);
        } else {
            w.ok(w.member(), Command::ThreadSend(ThreadText { thread: worker.id.clone(), text: "Go on.".into(), mentions: Vec::new(), execution_target: None, draft: None }));
            start(&mut w, &worker.id);
            let turn = thread_row(&w, &worker.id).turn;
            let failed = w.hub(Command::HubTurnEnd(TurnEnd { thread: worker.id.clone(), turn, how: HowEnded::Failed, reason: Some("the provider is down".into()) })).unwrap();
            told_as_nobodys(&w, &run.pill.project, &failed.events, "A worker failed holding its claim", &what);
        }
    }
}

/// Invariant 9 stands: a routine's run's worker that starts one with a clean
/// item makes the item that run's, as the worker is; and a clean thread that
/// claims a run's item for itself leaves it the run's.
#[test]
fn a_routines_start_marks_a_clean_item_and_a_plain_claim_launders_none() {
    let mut w = World::new();
    let run = a_routines_worker(&mut w);
    let hive = w.hive(&run.pill.project);
    let clean = w.file(World::agent(&hive), held_for(&run.pill.outcome, "Print the invites", &run.pill.workhorse)).0;
    assert_eq!(w.item(&clean).from_routine, None, "the premise: nobody's run's");
    let worker = starts_with(&mut w, World::agent(&run.worker), &run.pill.project, Some(&run.pill.workhorse), &clean);
    assert_eq!(w.item(&clean).from_routine.as_ref(), Some(&run.routine), "the run's now");
    assert_eq!(worker.from_routine_turn.as_ref(), Some(&run.routine), "as its worker is");

    let applied = lets_go(&mut w, &run, LetGo::Released);
    left_to_the_check_in(&w, &run, &applied, "released");
    let plain = w.thread_in(&run.pill.project, &run.pill.workhorse, "Plain worker");
    w.claim(&plain, &run.item, HOUR).unwrap();
    assert_eq!(w.item(&run.item).from_routine.as_ref(), Some(&run.routine), "claimed for itself, it stays the run's");
}

/// A routine's run's lease lapses and frees the room a clean item waited
/// for: the hub starts that one as nobody's run's.
#[test]
fn a_clean_item_started_as_a_routines_lease_lapses_stays_clean() {
    let mut w = World::new();
    let run = a_routines_worker(&mut w);
    // The thread that filed it is done: the run's worker alone takes the
    // role's one room.
    let filer = w.store.all::<Thread>().unwrap().into_iter().find(|t| t.title == "Marked worker").expect("its filer").id;
    end(&mut w, &filer);
    let one: Command = serde_json::from_value(serde_json::json!({ "name": "role.update", "args": { "role": run.pill.workhorse, "at_once": 1 } })).unwrap();
    w.ok(w.member(), one);
    let mut file = held_for(&run.pill.outcome, "Print the invites", &run.pill.workhorse);
    file.auto_dispatch = Some(true);
    let clean = w.file(w.member(), file).0;
    let row = w.item(&clean);
    assert!(row.claim.is_none() && row.auto_dispatch && row.from_routine.is_none(), "the premise: it waits for room, nobody's: {row:?}");

    let until = w.item(&run.item).claim.expect("claimed").lease_until;
    w.now = until + MINUTE;
    let ticked = w.tick();
    let lapsed = events_of(&ticked, EventKind::ItemLeaseLapsed);
    assert_eq!(lapsed.len(), 1, "the premise: {ticked:?}");
    assert_eq!(lapsed[0].detail["routine"], serde_json::json!(run.routine), "the premise: told as the run's");
    let started: Vec<&Event> = events_of(&ticked, EventKind::ItemDispatched).into_iter().filter(|e| e.row.id == clean.as_str()).collect();
    assert_eq!(started.len(), 1, "the premise: the room it freed starts the clean one: {ticked:?}");
    assert!(started[0].detail.get("routine").is_none(), "{:?}", started[0]);
    assert_eq!(w.item(&clean).from_routine, None, "nobody's run's still");
    let next = thread_row(&w, &claimer(&w, &clean));
    assert!(next.from_routine_turn.is_none(), "nor is its worker: {next:?}");
    assert!(next.queued.iter().all(|m| m.from_routine.is_none()), "{:?}", next.queued);
}
